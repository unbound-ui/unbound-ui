use std::cell::Cell;
use std::collections::VecDeque;
use std::fmt;
use std::io;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock, Weak};
use std::time::Instant;

pub use unbound_devtools::{
    ConsoleLevel, ConsoleSource, ConsoleSourceFilter, DevToolsConsoleEntry, DevToolsConsoleStats,
};
use unbound_platform::stdio_capture::{StdioCaptureConfig, StdioPipeRedirector, StdioStream};
use unbound_text::ansi::{AnsiSpan, parse_ansi_single_line, strip_ansi};

pub const DEFAULT_CONSOLE_MAX_ENTRIES: usize = 10_000;
pub const DEFAULT_CONSOLE_MAX_BYTES: usize = 16 * 1024 * 1024;
pub const DEFAULT_WAKE_COALESCE_MS: u64 = 16;

pub type ConsoleEntry = DevToolsConsoleEntry;

pub type ConsoleEntryCallback = Arc<dyn Fn(&DevToolsConsoleEntry) + Send + Sync>;

type PendingEntryCallback = (ConsoleEntryCallback, Arc<DevToolsConsoleEntry>);

#[derive(Clone)]
pub struct ConsoleCaptureConfig {
    pub max_entries: usize,
    pub max_bytes: usize,
    pub capture_stdout: bool,
    pub capture_stderr: bool,
    pub tee_to_original_stdio: bool,
    pub install_log_bridge: bool,
    pub log_level: log::LevelFilter,
    pub install_tracing_subscriber: bool,
    pub tracing_level: tracing::Level,
    pub on_entry: Option<ConsoleEntryCallback>,
}

impl fmt::Debug for ConsoleCaptureConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ConsoleCaptureConfig")
            .field("max_entries", &self.max_entries)
            .field("max_bytes", &self.max_bytes)
            .field("capture_stdout", &self.capture_stdout)
            .field("capture_stderr", &self.capture_stderr)
            .field("tee_to_original_stdio", &self.tee_to_original_stdio)
            .field("install_log_bridge", &self.install_log_bridge)
            .field("log_level", &self.log_level)
            .field(
                "install_tracing_subscriber",
                &self.install_tracing_subscriber,
            )
            .field("tracing_level", &self.tracing_level)
            .field("has_on_entry", &self.on_entry.is_some())
            .finish()
    }
}

impl Default for ConsoleCaptureConfig {
    fn default() -> Self {
        Self {
            max_entries: DEFAULT_CONSOLE_MAX_ENTRIES,
            max_bytes: DEFAULT_CONSOLE_MAX_BYTES,
            capture_stdout: true,
            capture_stderr: true,
            tee_to_original_stdio: true,
            install_log_bridge: true,
            log_level: log::LevelFilter::Debug,
            install_tracing_subscriber: false,
            tracing_level: tracing::Level::DEBUG,
            on_entry: None,
        }
    }
}

pub struct ConsoleSubscriptionGuard {
    store: Arc<ConsoleLogStore>,
}

impl Drop for ConsoleSubscriptionGuard {
    fn drop(&mut self) {
        self.store.subscribers.fetch_sub(1, Ordering::AcqRel);
    }
}

#[derive(Default)]
struct LineAccumulator {
    current_line: String,
    last_was_cr: bool,
    overflowed: bool,
}

struct ConsoleRingBuffer {
    entries: VecDeque<Arc<DevToolsConsoleEntry>>,
    max_entries: usize,
    max_bytes: usize,
    total_bytes: usize,
    next_seq: u64,
    dropped_entries: u64,
    error_count: u32,
    warn_count: u32,
    active_cr_seq: [Option<u64>; 4],
    stdio_accum: [LineAccumulator; 2],
    on_entry: Option<ConsoleEntryCallback>,
}

impl ConsoleRingBuffer {
    fn new(max_entries: usize, max_bytes: usize) -> Self {
        Self {
            entries: VecDeque::new(),
            max_entries: max_entries.max(1),
            max_bytes: max_bytes.max(4096),
            total_bytes: 0,
            next_seq: 1,
            dropped_entries: 0,
            error_count: 0,
            warn_count: 0,
            active_cr_seq: [None; 4],
            stdio_accum: [LineAccumulator::default(), LineAccumulator::default()],
            on_entry: None,
        }
    }

    #[inline]
    fn single_line_limit(&self) -> usize {
        (self.max_bytes / 16).max(1024)
    }

    fn entry_byte_cost(entry: &DevToolsConsoleEntry) -> usize {
        entry.raw_text.len()
            + entry.plain_text.len()
            + entry.target.len()
            + entry.spans.len() * std::mem::size_of::<AnsiSpan>()
            + std::mem::size_of::<DevToolsConsoleEntry>()
    }

    fn dec_level_count(&mut self, level: ConsoleLevel) {
        match level {
            ConsoleLevel::Error => self.error_count = self.error_count.saturating_sub(1),
            ConsoleLevel::Warn => self.warn_count = self.warn_count.saturating_sub(1),
            _ => {}
        }
    }

    fn inc_level_count(&mut self, level: ConsoleLevel) {
        match level {
            ConsoleLevel::Error => self.error_count = self.error_count.saturating_add(1),
            ConsoleLevel::Warn => self.warn_count = self.warn_count.saturating_add(1),
            _ => {}
        }
    }

    #[expect(clippy::too_many_arguments, reason = "internal ring push helper")]
    fn push_internal(
        &mut self,
        timestamp_ms: u64,
        source: ConsoleSource,
        level: ConsoleLevel,
        target: String,
        raw_text: String,
        replace_last_for_stream: bool,
        finalize_line: bool,
    ) -> (u64, Option<PendingEntryCallback>) {
        let single_line_limit = self.single_line_limit();
        let safe_raw = truncate_utf8_with_suffix(raw_text, single_line_limit);
        let parsed = parse_ansi_single_line(&safe_raw);

        let src_idx = source.index();
        let seq = self.next_seq;
        self.next_seq = self.next_seq.saturating_add(1);

        let entry = Arc::new(DevToolsConsoleEntry {
            seq,
            timestamp_ms,
            source,
            level,
            target,
            raw_text: safe_raw,
            plain_text: parsed.plain,
            spans: parsed.spans,
        });
        let new_cost = Self::entry_byte_cost(&entry);

        if replace_last_for_stream {
            if let Some(prev_seq) = self.active_cr_seq[src_idx] {
                if let Some(existing) = self.entries.iter_mut().rev().find(|e| e.seq == prev_seq) {
                    let old_cost = Self::entry_byte_cost(existing);
                    let old_level = existing.level;
                    *existing = Arc::clone(&entry);
                    self.total_bytes = self.total_bytes.saturating_sub(old_cost) + new_cost;
                    if old_level != level {
                        self.dec_level_count(old_level);
                        self.inc_level_count(level);
                    }
                    self.active_cr_seq[src_idx] = if finalize_line { None } else { Some(seq) };
                    while self.entries.len() > 1 && self.total_bytes > self.max_bytes {
                        if let Some(evicted) = self.entries.pop_front() {
                            let evicted_cost = Self::entry_byte_cost(&evicted);
                            self.total_bytes = self.total_bytes.saturating_sub(evicted_cost);
                            self.dec_level_count(evicted.level);
                            self.dropped_entries = self.dropped_entries.saturating_add(1);
                            for slot in &mut self.active_cr_seq {
                                if *slot == Some(evicted.seq) {
                                    *slot = None;
                                }
                            }
                        } else {
                            break;
                        }
                    }
                    let cb = self.on_entry.as_ref().map(|f| (Arc::clone(f), entry));
                    return (seq, cb);
                }
            }
        }

        while self.entries.len() >= self.max_entries
            || (!self.entries.is_empty() && self.total_bytes + new_cost > self.max_bytes)
        {
            if let Some(evicted) = self.entries.pop_front() {
                let evicted_cost = Self::entry_byte_cost(&evicted);
                self.total_bytes = self.total_bytes.saturating_sub(evicted_cost);
                self.dec_level_count(evicted.level);
                self.dropped_entries = self.dropped_entries.saturating_add(1);
                for slot in &mut self.active_cr_seq {
                    if *slot == Some(evicted.seq) {
                        *slot = None;
                    }
                }
            } else {
                break;
            }
        }

        self.total_bytes = self.total_bytes.saturating_add(new_cost);
        self.inc_level_count(level);
        self.entries.push_back(Arc::clone(&entry));
        self.active_cr_seq[src_idx] = if replace_last_for_stream && !finalize_line {
            Some(seq)
        } else {
            None
        };

        let cb = self.on_entry.as_ref().map(|f| (Arc::clone(f), entry));
        (seq, cb)
    }
}

pub struct ConsoleLogStore {
    epoch: Instant,
    ring: Mutex<ConsoleRingBuffer>,
    latest_seq: AtomicU64,
    revision: AtomicU64,
    subscribers: AtomicUsize,
    last_wake_epoch_ms: AtomicU64,
    wakers: Mutex<Vec<Weak<dyn Fn() + Send + Sync>>>,
    capture_active: AtomicBool,
    last_cleared: Mutex<Option<Vec<Arc<DevToolsConsoleEntry>>>>,
}

impl ConsoleLogStore {
    #[must_use]
    pub fn global() -> Arc<Self> {
        static GLOBAL: OnceLock<Arc<ConsoleLogStore>> = OnceLock::new();
        Arc::clone(GLOBAL.get_or_init(|| {
            Arc::new(Self::with_capacity(
                DEFAULT_CONSOLE_MAX_ENTRIES,
                DEFAULT_CONSOLE_MAX_BYTES,
            ))
        }))
    }

    #[must_use]
    pub fn with_capacity(max_entries: usize, max_bytes: usize) -> Self {
        Self {
            epoch: Instant::now(),
            ring: Mutex::new(ConsoleRingBuffer::new(max_entries, max_bytes)),
            latest_seq: AtomicU64::new(0),
            revision: AtomicU64::new(0),
            subscribers: AtomicUsize::new(0),
            last_wake_epoch_ms: AtomicU64::new(0),
            wakers: Mutex::new(Vec::new()),
            capture_active: AtomicBool::new(false),
            last_cleared: Mutex::new(None),
        }
    }

    pub fn configure(&self, config: &ConsoleCaptureConfig) {
        if let Ok(mut guard) = self.ring.lock() {
            guard.max_entries = config.max_entries.max(1);
            guard.max_bytes = config.max_bytes.max(4096);
            guard.on_entry = config.on_entry.clone();
        }
    }

    pub fn set_capture_active(&self, active: bool) {
        self.capture_active.store(active, Ordering::Release);
    }

    #[must_use]
    pub fn capture_active(&self) -> bool {
        self.capture_active.load(Ordering::Acquire)
    }

    #[must_use]
    pub fn latest_seq(&self) -> u64 {
        self.latest_seq.load(Ordering::Acquire)
    }

    #[must_use]
    pub fn revision(&self) -> u64 {
        self.revision.load(Ordering::Acquire)
    }

    #[must_use]
    pub(crate) fn single_line_limit(&self) -> usize {
        self.ring
            .lock()
            .map(|g| g.single_line_limit())
            .unwrap_or((DEFAULT_CONSOLE_MAX_BYTES / 16).max(1024))
    }

    #[must_use]
    pub fn subscribe(self: &Arc<Self>) -> ConsoleSubscriptionGuard {
        self.subscribers.fetch_add(1, Ordering::AcqRel);
        ConsoleSubscriptionGuard {
            store: Arc::clone(self),
        }
    }

    #[must_use]
    pub fn subscriber_count(&self) -> usize {
        self.subscribers.load(Ordering::Acquire)
    }

    pub fn register_waker(&self, waker: Weak<dyn Fn() + Send + Sync>) {
        if let Ok(mut guard) = self.wakers.lock() {
            guard.retain(|w| w.strong_count() > 0);
            guard.push(waker);
        }
    }

    pub fn push_entry(
        &self,
        source: ConsoleSource,
        level: ConsoleLevel,
        target: impl Into<String>,
        raw_text: impl Into<String>,
    ) -> u64 {
        let now_ms = self.elapsed_ms();
        let (seq, callback) = {
            let Ok(mut guard) = self.ring.lock() else {
                return self.latest_seq();
            };
            guard.push_internal(
                now_ms,
                source,
                level,
                target.into(),
                raw_text.into(),
                false,
                true,
            )
        };
        self.latest_seq.store(seq, Ordering::Release);
        self.revision.fetch_add(1, Ordering::AcqRel);
        if let Some((cb, entry)) = callback {
            cb(entry.as_ref());
        }
        self.maybe_wake_subscribers(now_ms);
        seq
    }

    pub fn push_stdio_chunk(&self, stream: StdioStream, chunk: &str) {
        if chunk.is_empty() {
            return;
        }
        let now_ms = self.elapsed_ms();
        let (source, default_level, accum_idx) = match stream {
            StdioStream::Stdout => (ConsoleSource::Stdout, ConsoleLevel::Info, 0usize),
            StdioStream::Stderr => (ConsoleSource::Stderr, ConsoleLevel::Error, 1usize),
        };

        let mut callbacks: Vec<PendingEntryCallback> = Vec::new();
        let mut last_seq = None;

        {
            let Ok(mut guard) = self.ring.lock() else {
                return;
            };
            let line_limit = guard.single_line_limit();
            for ch in chunk.chars() {
                match ch {
                    '\n' => {
                        let accum = &mut guard.stdio_accum[accum_idx];
                        let was_cr = accum.last_was_cr;
                        accum.last_was_cr = false;
                        let overflowed = std::mem::take(&mut accum.overflowed);
                        if was_cr && accum.current_line.is_empty() && !overflowed {
                            guard.active_cr_seq[source.index()] = None;
                            continue;
                        }
                        let mut line = std::mem::take(&mut accum.current_line);
                        if overflowed {
                            line = force_truncate_utf8_with_suffix(line, line_limit);
                        }
                        let has_active_cr = guard.active_cr_seq[source.index()].is_some();
                        let level = infer_stdio_level(&line, default_level);
                        let (seq, cb) = guard.push_internal(
                            now_ms,
                            source,
                            level,
                            String::new(),
                            line,
                            was_cr || has_active_cr,
                            true,
                        );
                        last_seq = Some(seq);
                        if let Some(c) = cb {
                            callbacks.push(c);
                        }
                    }
                    '\r' => {
                        let accum = &mut guard.stdio_accum[accum_idx];
                        let overflowed = std::mem::take(&mut accum.overflowed);
                        let mut line = std::mem::take(&mut accum.current_line);
                        accum.last_was_cr = true;
                        if overflowed {
                            line = force_truncate_utf8_with_suffix(line, line_limit);
                        }
                        if !line.is_empty() {
                            let level = infer_stdio_level(&line, default_level);
                            let (seq, cb) = guard.push_internal(
                                now_ms,
                                source,
                                level,
                                String::new(),
                                line,
                                true,
                                false,
                            );
                            last_seq = Some(seq);
                            if let Some(c) = cb {
                                callbacks.push(c);
                            }
                        }
                    }
                    other => {
                        let accum = &mut guard.stdio_accum[accum_idx];
                        accum.last_was_cr = false;
                        if !accum.overflowed {
                            if accum.current_line.len() + other.len_utf8() <= line_limit {
                                accum.current_line.push(other);
                            } else {
                                accum.overflowed = true;
                            }
                        }
                    }
                }
            }
        }

        if let Some(seq) = last_seq {
            self.latest_seq.store(seq, Ordering::Release);
            self.revision.fetch_add(1, Ordering::AcqRel);
            for (cb, entry) in callbacks {
                cb(entry.as_ref());
            }
            self.maybe_wake_subscribers(now_ms);
        }
    }

    pub fn clear(&self) {
        let snapshot = if let Ok(mut guard) = self.ring.lock() {
            let saved = (!guard.entries.is_empty())
                .then(|| guard.entries.iter().cloned().collect::<Vec<_>>());
            guard.entries.clear();
            guard.total_bytes = 0;
            guard.error_count = 0;
            guard.warn_count = 0;
            guard.active_cr_seq = [None; 4];
            for acc in &mut guard.stdio_accum {
                acc.current_line.clear();
                acc.last_was_cr = false;
                acc.overflowed = false;
            }
            saved
        } else {
            None
        };
        if let Some(entries) = snapshot
            && let Ok(mut last) = self.last_cleared.lock()
        {
            *last = Some(entries);
        }
        self.revision.fetch_add(1, Ordering::AcqRel);
        let now_ms = self.elapsed_ms();
        self.maybe_wake_subscribers(now_ms);
    }

    pub fn restore_last_cleared(&self) -> usize {
        let Some(entries) = self
            .last_cleared
            .lock()
            .ok()
            .and_then(|mut last| last.take())
        else {
            return 0;
        };
        let restored = entries.len();
        if restored == 0 {
            return 0;
        }
        let mut latest_seq = self.latest_seq.load(Ordering::Acquire);
        if let Ok(mut guard) = self.ring.lock() {
            let existing: Vec<Arc<DevToolsConsoleEntry>> = guard.entries.drain(..).collect();
            guard.total_bytes = 0;
            guard.error_count = 0;
            guard.warn_count = 0;
            for entry in entries.into_iter().chain(existing) {
                if entry.seq > latest_seq {
                    latest_seq = entry.seq;
                }
                guard.total_bytes = guard
                    .total_bytes
                    .saturating_add(ConsoleRingBuffer::entry_byte_cost(&entry));
                guard.inc_level_count(entry.level);
                guard.entries.push_back(entry);
            }
        }
        self.latest_seq.store(latest_seq, Ordering::Release);
        self.revision.fetch_add(1, Ordering::AcqRel);
        let now_ms = self.elapsed_ms();
        self.maybe_wake_subscribers(now_ms);
        restored
    }

    fn build_stats(&self, guard: &ConsoleRingBuffer, last_seen_seq: u64) -> DevToolsConsoleStats {
        let capture_active = self.capture_active();
        let latest_seq = self.latest_seq();
        let mut unread_error_count = 0u32;
        let mut unread_warn_count = 0u32;
        if latest_seq > last_seen_seq {
            for entry in guard.entries.iter().rev() {
                if entry.seq <= last_seen_seq {
                    break;
                }
                match entry.level {
                    ConsoleLevel::Error => {
                        unread_error_count = unread_error_count.saturating_add(1)
                    }
                    ConsoleLevel::Warn => unread_warn_count = unread_warn_count.saturating_add(1),
                    _ => {}
                }
            }
        }

        DevToolsConsoleStats {
            total_entries: guard.entries.len(),
            dropped_entries: guard.dropped_entries,
            latest_seq,
            error_count: guard.error_count,
            warn_count: guard.warn_count,
            unread_error_count,
            unread_warn_count,
            capture_active,
        }
    }

    #[must_use]
    pub fn stats(&self, last_seen_seq: u64) -> DevToolsConsoleStats {
        let Ok(guard) = self.ring.lock() else {
            return DevToolsConsoleStats {
                capture_active: self.capture_active(),
                latest_seq: self.latest_seq(),
                ..DevToolsConsoleStats::default()
            };
        };
        self.build_stats(&guard, last_seen_seq)
    }

    #[must_use]
    pub fn snapshot_entries(&self) -> Vec<Arc<DevToolsConsoleEntry>> {
        let Ok(guard) = self.ring.lock() else {
            return Vec::new();
        };
        guard.entries.iter().cloned().collect()
    }

    #[must_use]
    pub fn query_entries(
        &self,
        since_seq: Option<u64>,
        limit: Option<usize>,
        min_level: Option<ConsoleLevel>,
        source: Option<ConsoleSource>,
        search: Option<&str>,
    ) -> (Vec<Arc<DevToolsConsoleEntry>>, DevToolsConsoleStats) {
        let Ok(guard) = self.ring.lock() else {
            return (
                Vec::new(),
                DevToolsConsoleStats {
                    capture_active: self.capture_active(),
                    latest_seq: self.latest_seq(),
                    ..DevToolsConsoleStats::default()
                },
            );
        };
        let stats = self.build_stats(&guard, 0);
        let search_lower = search
            .map(str::trim)
            .filter(|q| !q.is_empty())
            .map(str::to_ascii_lowercase);

        let mut matched: Vec<Arc<DevToolsConsoleEntry>> = guard
            .entries
            .iter()
            .filter(|e| {
                if let Some(since) = since_seq {
                    if e.seq <= since {
                        return false;
                    }
                }
                if let Some(min_lv) = min_level {
                    if e.level < min_lv {
                        return false;
                    }
                }
                if let Some(src) = source {
                    if e.source != src {
                        return false;
                    }
                }
                if let Some(ref q) = search_lower {
                    if !e.plain_text.to_ascii_lowercase().contains(q)
                        && !e.target.to_ascii_lowercase().contains(q)
                    {
                        return false;
                    }
                }
                true
            })
            .cloned()
            .collect();

        if let Some(lim) = limit {
            if matched.len() > lim {
                let start = matched.len() - lim;
                matched.drain(0..start);
            }
        }

        (matched, stats)
    }

    #[inline]
    fn elapsed_ms(&self) -> u64 {
        self.epoch.elapsed().as_millis().min(u128::from(u64::MAX)) as u64
    }

    fn maybe_wake_subscribers(&self, now_ms: u64) {
        if self.subscribers.load(Ordering::Acquire) == 0 {
            return;
        }
        let prev = self.last_wake_epoch_ms.load(Ordering::Relaxed);
        if now_ms.saturating_sub(prev) < DEFAULT_WAKE_COALESCE_MS && prev != 0 {
            return;
        }
        if self
            .last_wake_epoch_ms
            .compare_exchange(prev, now_ms.max(1), Ordering::AcqRel, Ordering::Relaxed)
            .is_err()
        {
            return;
        }

        let live_wakers: Vec<Arc<dyn Fn() + Send + Sync>> = {
            let Ok(mut guard) = self.wakers.lock() else {
                return;
            };
            let mut live = Vec::with_capacity(guard.len());
            guard.retain(|weak| {
                if let Some(arc) = weak.upgrade() {
                    live.push(arc);
                    true
                } else {
                    false
                }
            });
            live
        };

        for waker in live_wakers {
            waker();
        }
    }
}

struct InstalledCapture {
    _redirector: Option<StdioPipeRedirector>,
}

static INSTALLED_CAPTURE: OnceLock<InstalledCapture> = OnceLock::new();

#[must_use]
pub fn install_console_capture(config: ConsoleCaptureConfig) -> Arc<ConsoleLogStore> {
    let store = ConsoleLogStore::global();
    store.configure(&config);

    let _ = INSTALLED_CAPTURE.get_or_init(|| {
        let redirector = if config.capture_stdout || config.capture_stderr {
            let store_cb = Arc::clone(&store);
            let stdio_cfg = StdioCaptureConfig {
                capture_stdout: config.capture_stdout,
                capture_stderr: config.capture_stderr,
                tee_to_original: config.tee_to_original_stdio,
            };
            StdioPipeRedirector::install(stdio_cfg, move |stream, chunk| {
                store_cb.push_stdio_chunk(stream, chunk);
            })
            .ok()
        } else {
            None
        };

        if config.install_log_bridge {
            let _ = ConsoleLogBridge::install_standalone(Arc::clone(&store), config.log_level);
        }

        if config.install_tracing_subscriber {
            let _ =
                ConsoleTracingSubscriber::install_global(Arc::clone(&store), config.tracing_level);
        }

        store.set_capture_active(true);
        InstalledCapture {
            _redirector: redirector,
        }
    });

    store
}

thread_local! {
    static IN_CONSOLE_LOG: Cell<bool> = const { Cell::new(false) };
}

struct ReentrancyGuard;

impl ReentrancyGuard {
    fn try_enter() -> Option<Self> {
        IN_CONSOLE_LOG.with(|flag| {
            if flag.get() {
                None
            } else {
                flag.set(true);
                Some(Self)
            }
        })
    }
}

impl Drop for ReentrancyGuard {
    fn drop(&mut self) {
        IN_CONSOLE_LOG.with(|flag| flag.set(false));
    }
}

pub struct ConsoleLogBridge {
    store: Arc<ConsoleLogStore>,
    inner: Option<Box<dyn log::Log>>,
    max_level: log::LevelFilter,
}

impl ConsoleLogBridge {
    pub fn install_standalone(
        store: Arc<ConsoleLogStore>,
        max_level: log::LevelFilter,
    ) -> Result<(), log::SetLoggerError> {
        let bridge = Box::new(Self {
            store,
            inner: None,
            max_level,
        });
        log::set_boxed_logger(bridge)?;
        log::set_max_level(max_level);
        Ok(())
    }

    pub fn install_tee(
        store: Arc<ConsoleLogStore>,
        inner: Box<dyn log::Log>,
        max_level: log::LevelFilter,
    ) -> Result<(), log::SetLoggerError> {
        let bridge = Box::new(Self {
            store,
            inner: Some(inner),
            max_level,
        });
        log::set_boxed_logger(bridge)?;
        log::set_max_level(max_level);
        Ok(())
    }
}

impl log::Log for ConsoleLogBridge {
    fn enabled(&self, metadata: &log::Metadata<'_>) -> bool {
        metadata.level() <= self.max_level
            || self.inner.as_ref().is_some_and(|i| i.enabled(metadata))
    }

    fn log(&self, record: &log::Record<'_>) {
        if !self.enabled(record.metadata()) {
            return;
        }
        let Some(_reentrancy) = ReentrancyGuard::try_enter() else {
            return;
        };

        let level = match record.level() {
            log::Level::Error => ConsoleLevel::Error,
            log::Level::Warn => ConsoleLevel::Warn,
            log::Level::Info => ConsoleLevel::Info,
            log::Level::Debug => ConsoleLevel::Debug,
            log::Level::Trace => ConsoleLevel::Trace,
        };
        let target = record.target().to_owned();
        let message = format!("{}", record.args());
        self.store
            .push_entry(ConsoleSource::Log, level, target, message);

        if let Some(ref inner) = self.inner {
            inner.log(record);
        }
    }

    fn flush(&self) {
        if let Some(ref inner) = self.inner {
            inner.flush();
        }
    }
}

#[derive(Clone)]
pub struct ConsoleTracingWriter {
    store: Arc<ConsoleLogStore>,
    buffer: Vec<u8>,
    max_line_bytes: usize,
    overflowed: bool,
}

impl ConsoleTracingWriter {
    #[must_use]
    pub fn new(store: Arc<ConsoleLogStore>) -> Self {
        let max_line_bytes = store.single_line_limit();
        Self {
            store,
            buffer: Vec::with_capacity(256),
            max_line_bytes,
            overflowed: false,
        }
    }

    fn flush_line(&mut self, line_bytes: &[u8], overflowed: bool) {
        if line_bytes.is_empty() && !overflowed {
            return;
        }
        let text = String::from_utf8_lossy(line_bytes).into_owned();
        let trimmed = text.trim_end_matches('\r');
        if trimmed.is_empty() && !overflowed {
            return;
        }
        let owned = if overflowed {
            force_truncate_utf8_with_suffix(trimmed.to_owned(), self.max_line_bytes)
        } else {
            trimmed.to_owned()
        };
        let level = infer_stdio_level(&owned, ConsoleLevel::Info);
        self.store
            .push_entry(ConsoleSource::Tracing, level, String::new(), owned);
    }
}

impl io::Write for ConsoleTracingWriter {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let mut rest = buf;
        while let Some(pos) = rest.iter().position(|&b| b == b'\n') {
            let seg = &rest[..pos];
            if !self.overflowed {
                let avail = self.max_line_bytes.saturating_sub(self.buffer.len());
                if seg.len() <= avail {
                    self.buffer.extend_from_slice(seg);
                } else {
                    self.buffer.extend_from_slice(&seg[..avail]);
                    self.overflowed = true;
                }
            }
            let line = std::mem::take(&mut self.buffer);
            let was_overflowed = std::mem::take(&mut self.overflowed);
            self.flush_line(&line, was_overflowed);
            rest = &rest[pos + 1..];
        }
        if !rest.is_empty() && !self.overflowed {
            let avail = self.max_line_bytes.saturating_sub(self.buffer.len());
            if rest.len() <= avail {
                self.buffer.extend_from_slice(rest);
            } else {
                self.buffer.extend_from_slice(&rest[..avail]);
                self.overflowed = true;
            }
        }
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        if !self.buffer.is_empty() || self.overflowed {
            let remaining = std::mem::take(&mut self.buffer);
            let was_overflowed = std::mem::take(&mut self.overflowed);
            self.flush_line(&remaining, was_overflowed);
        }
        Ok(())
    }
}

impl Drop for ConsoleTracingWriter {
    fn drop(&mut self) {
        let _ = io::Write::flush(self);
    }
}

pub fn tracing_make_writer() -> impl Fn() -> ConsoleTracingWriter + Clone + Send + Sync + 'static {
    let store = ConsoleLogStore::global();
    move || ConsoleTracingWriter::new(Arc::clone(&store))
}

pub struct ConsoleTracingSubscriber {
    store: Arc<ConsoleLogStore>,
    max_level: tracing::Level,
    next_span_id: AtomicU64,
}

impl ConsoleTracingSubscriber {
    #[must_use]
    pub fn new(store: Arc<ConsoleLogStore>, max_level: tracing::Level) -> Self {
        Self {
            store,
            max_level,
            next_span_id: AtomicU64::new(1),
        }
    }

    pub fn install_global(
        store: Arc<ConsoleLogStore>,
        max_level: tracing::Level,
    ) -> Result<(), tracing::subscriber::SetGlobalDefaultError> {
        let sub = Self::new(store, max_level);
        tracing::subscriber::set_global_default(sub)
    }
}

struct FieldStringVisitor {
    message: String,
    fields: Vec<String>,
}

impl tracing::field::Visit for FieldStringVisitor {
    fn record_str(&mut self, field: &tracing::field::Field, value: &str) {
        if field.name() == "message" {
            self.message = value.to_owned();
        } else {
            self.fields.push(format!("{}={value}", field.name()));
        }
    }

    fn record_debug(&mut self, field: &tracing::field::Field, value: &dyn fmt::Debug) {
        if field.name() == "message" {
            self.message = format!("{value:?}");
        } else {
            self.fields.push(format!("{}={value:?}", field.name()));
        }
    }
}

impl tracing::Subscriber for ConsoleTracingSubscriber {
    fn enabled(&self, metadata: &tracing::Metadata<'_>) -> bool {
        *metadata.level() <= self.max_level
    }

    fn new_span(&self, _span: &tracing::span::Attributes<'_>) -> tracing::span::Id {
        let id = self.next_span_id.fetch_add(1, Ordering::Relaxed).max(1);
        tracing::span::Id::from_u64(id)
    }

    fn record(&self, _span: &tracing::span::Id, _values: &tracing::span::Record<'_>) {}

    fn record_follows_from(&self, _span: &tracing::span::Id, _follows: &tracing::span::Id) {}

    fn event(&self, event: &tracing::Event<'_>) {
        let meta = event.metadata();
        if !self.enabled(meta) {
            return;
        }
        let Some(_reentrancy) = ReentrancyGuard::try_enter() else {
            return;
        };
        let mut visitor = FieldStringVisitor {
            message: String::new(),
            fields: Vec::new(),
        };
        event.record(&mut visitor);

        let mut text = visitor.message;
        if !visitor.fields.is_empty() {
            if !text.is_empty() {
                text.push(' ');
            }
            text.push_str(&visitor.fields.join(" "));
        }

        let level = match *meta.level() {
            tracing::Level::ERROR => ConsoleLevel::Error,
            tracing::Level::WARN => ConsoleLevel::Warn,
            tracing::Level::INFO => ConsoleLevel::Info,
            tracing::Level::DEBUG => ConsoleLevel::Debug,
            tracing::Level::TRACE => ConsoleLevel::Trace,
        };
        self.store.push_entry(
            ConsoleSource::Tracing,
            level,
            meta.target().to_owned(),
            text,
        );
    }

    fn enter(&self, _span: &tracing::span::Id) {}

    fn exit(&self, _span: &tracing::span::Id) {}
}

pub fn install_tracing_subscriber(
    max_level: tracing::Level,
) -> Result<(), tracing::subscriber::SetGlobalDefaultError> {
    ConsoleTracingSubscriber::install_global(ConsoleLogStore::global(), max_level)
}

fn infer_stdio_level(raw: &str, fallback: ConsoleLevel) -> ConsoleLevel {
    let plain = strip_ansi(raw);
    let upper = plain.trim_start();
    if upper.starts_with("ERROR") || upper.starts_with("[ERROR]") || upper.contains(" ERROR ") {
        ConsoleLevel::Error
    } else if upper.starts_with("WARN") || upper.starts_with("[WARN]") || upper.contains(" WARN ") {
        ConsoleLevel::Warn
    } else if upper.starts_with("DEBUG")
        || upper.starts_with("[DEBUG]")
        || upper.contains(" DEBUG ")
    {
        ConsoleLevel::Debug
    } else if upper.starts_with("TRACE")
        || upper.starts_with("[TRACE]")
        || upper.contains(" TRACE ")
    {
        ConsoleLevel::Trace
    } else {
        fallback
    }
}

fn truncate_utf8_with_suffix(s: String, max_bytes: usize) -> String {
    if s.len() <= max_bytes {
        return s;
    }
    force_truncate_utf8_with_suffix(s, max_bytes)
}

fn force_truncate_utf8_with_suffix(mut s: String, max_bytes: usize) -> String {
    let suffix = "... [truncated]";
    let keep = max_bytes.saturating_sub(suffix.len());
    let mut end = keep.min(s.len());
    while end > 0 && !s.is_char_boundary(end) {
        end -= 1;
    }
    s.truncate(end);
    s.push_str(suffix);
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ring_buffer_evicts_by_count_and_tracks_dropped() {
        let store = Arc::new(ConsoleLogStore::with_capacity(3, 64 * 1024));
        for i in 0..5 {
            store.push_entry(
                ConsoleSource::Stdout,
                ConsoleLevel::Info,
                "test",
                format!("line {i}"),
            );
        }
        let entries = store.snapshot_entries();
        assert_eq!(entries.len(), 3);
        assert_eq!(entries[0].plain_text, "line 2");
        assert_eq!(entries[2].plain_text, "line 4");
        let stats = store.stats(0);
        assert_eq!(stats.dropped_entries, 2);
    }

    #[test]
    fn cr_overwrite_replaces_in_place_until_newline() {
        let store = Arc::new(ConsoleLogStore::with_capacity(64, 64 * 1024));
        store.push_stdio_chunk(
            StdioStream::Stdout,
            "progress 10%\rprogress 50%\rprogress 100%\n",
        );
        let entries = store.snapshot_entries();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].plain_text, "progress 100%");
    }

    #[test]
    fn zero_power_wake_only_fires_with_active_subscriber() {
        let store = Arc::new(ConsoleLogStore::with_capacity(64, 64 * 1024));
        let wakes = Arc::new(AtomicUsize::new(0));
        let wakes_cb = Arc::clone(&wakes);
        let waker: Arc<dyn Fn() + Send + Sync> = Arc::new(move || {
            wakes_cb.fetch_add(1, Ordering::SeqCst);
        });
        store.register_waker(Arc::downgrade(&waker));

        store.push_entry(ConsoleSource::Log, ConsoleLevel::Info, "t", "quiet");
        assert_eq!(wakes.load(Ordering::SeqCst), 0);

        let _guard = store.subscribe();
        store.push_entry(ConsoleSource::Log, ConsoleLevel::Warn, "t", "loud");
        assert_eq!(wakes.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn clear_and_restore_last_cleared_round_trips_entries() {
        let store = ConsoleLogStore::with_capacity(64, 64 * 1024);
        store.push_entry(ConsoleSource::Log, ConsoleLevel::Info, "app", "first");
        store.push_entry(ConsoleSource::Log, ConsoleLevel::Error, "app", "second");
        assert_eq!(store.snapshot_entries().len(), 2);

        store.clear();
        assert!(store.snapshot_entries().is_empty());

        assert_eq!(store.restore_last_cleared(), 2);
        let restored = store.snapshot_entries();
        assert_eq!(restored.len(), 2);
        assert_eq!(restored[0].plain_text, "first");
        assert_eq!(restored[1].plain_text, "second");
        assert_eq!(store.restore_last_cleared(), 0);
    }
}
