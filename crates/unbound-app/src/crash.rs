use std::backtrace::Backtrace;
use std::collections::VecDeque;
use std::fmt::Write as _;
use std::panic::PanicHookInfo;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU16, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, Once, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use unbound_platform::{ClipboardProvider, SystemClipboard, show_native_crash_dialog};

pub use unbound_platform::crash_guard::{
    CrashContextSnapshot, CrashDiagnosticSummaryFn, CrashGuardConfig, CrashGuardStatus,
    CrashNotifyFn, CrashReentrancyGate, CrashSignalSource, DEFAULT_DUMP_THREAD_STACK_BYTES,
    DEFAULT_THREAD_STACK_GUARANTEE_BYTES, crash_guard_status,
    ensure_default_thread_stack_guarantee, ensure_thread_stack_guarantee, install_crash_guard,
    last_crash_snapshot, posix_signal_name, set_crash_diagnostic_writer,
};

pub const MAX_CRASH_BREADCRUMBS: usize = 32;

const MAX_DIALOG_MESSAGE_CHARS: usize = 360;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CrashBreadcrumb {
    pub frame: u64,
    pub phase: &'static str,
    pub detail: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CrashBreadcrumbRing {
    capacity: usize,
    entries: VecDeque<CrashBreadcrumb>,
}

impl CrashBreadcrumbRing {
    #[must_use]
    pub fn with_capacity(capacity: usize) -> Self {
        let cap = capacity.max(1);
        Self {
            capacity: cap,
            entries: VecDeque::with_capacity(cap),
        }
    }

    pub fn push(&mut self, entry: CrashBreadcrumb) {
        if self.entries.len() >= self.capacity {
            self.entries.pop_front();
        }
        self.entries.push_back(entry);
    }

    #[must_use]
    pub fn snapshot(&self) -> Vec<CrashBreadcrumb> {
        self.entries.iter().cloned().collect()
    }

    pub fn clear(&mut self) {
        self.entries.clear();
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RuntimeMetadata {
    pub gpu_backend: Option<String>,
    pub gpu_adapter: Option<String>,
    pub extra: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PanicReport {
    pub app_name: String,
    pub app_version: String,
    pub framework_version: String,
    pub os: String,
    pub arch: String,
    pub thread_name: String,
    pub location: String,
    pub message: String,
    pub timestamp_unix_secs: u64,
    pub runtime: RuntimeMetadata,
    pub breadcrumbs: Vec<CrashBreadcrumb>,
    pub backtrace: String,
    pub issue_url: Option<String>,
}

impl PanicReport {
    #[must_use]
    pub fn to_markdown(&self) -> String {
        let mut out = String::with_capacity(2048);
        let _ = writeln!(out, "# Crash Diagnostic Report");
        let _ = writeln!(out);
        let _ = writeln!(out, "- **App**: {} ({})", self.app_name, self.app_version);
        let _ = writeln!(
            out,
            "- **Framework**: unbound-ui {}",
            self.framework_version
        );
        let _ = writeln!(out, "- **Platform**: {} / {}", self.os, self.arch);
        let _ = writeln!(out, "- **Thread**: {}", self.thread_name);
        let _ = writeln!(out, "- **Location**: `{}`", self.location);
        let _ = writeln!(
            out,
            "- **Timestamp (Unix UTC)**: {}",
            self.timestamp_unix_secs
        );
        if let Some(backend) = self.runtime.gpu_backend.as_deref() {
            let _ = writeln!(out, "- **GPU Backend**: {backend}");
        }
        if let Some(adapter) = self.runtime.gpu_adapter.as_deref() {
            let _ = writeln!(out, "- **GPU Adapter**: {adapter}");
        }
        if let Some(extra) = self.runtime.extra.as_deref() {
            let _ = writeln!(out, "- **Runtime Tag**: {extra}");
        }
        if let Some(url) = self.issue_url.as_deref() {
            let _ = writeln!(out, "- **Report Issue**: {url}");
        }

        let _ = writeln!(out);
        let _ = writeln!(out, "## Panic Message");
        let _ = writeln!(out);
        let _ = writeln!(out, "```text");
        let _ = writeln!(out, "{}", self.message);
        let _ = writeln!(out, "```");

        if !self.breadcrumbs.is_empty() {
            let _ = writeln!(out);
            let _ = writeln!(out, "## Recent Breadcrumbs ({})", self.breadcrumbs.len());
            let _ = writeln!(out);
            for crumb in &self.breadcrumbs {
                let _ = writeln!(
                    out,
                    "- frame={} phase={} {}",
                    crumb.frame, crumb.phase, crumb.detail
                );
            }
        }

        let _ = writeln!(out);
        let _ = writeln!(out, "## Backtrace");
        let _ = writeln!(out);
        let _ = writeln!(out, "```text");
        let _ = writeln!(out, "{}", self.backtrace.trim_end());
        let _ = writeln!(out, "```");
        out
    }

    #[must_use]
    pub fn dialog_summary(&self) -> String {
        let truncated_msg = truncate_chars(&self.message, MAX_DIALOG_MESSAGE_CHARS);
        let mut out = String::with_capacity(512);
        let _ = writeln!(
            out,
            "{} ({}) encountered an unexpected error and needs to close.",
            self.app_name, self.app_version
        );
        let _ = writeln!(out);
        let _ = writeln!(out, "Location: {}", self.location);
        let _ = writeln!(out, "Reason: {truncated_msg}");
        let _ = writeln!(out);
        let _ = write!(
            out,
            "Copy the full diagnostic report (including backtrace and recent UI breadcrumbs) to the clipboard so you can paste it into a bug report?"
        );
        if let Some(url) = self.issue_url.as_deref() {
            let _ = write!(out, "\n\nIssue tracker: {url}");
        }
        out
    }
}

pub type CrashReportCallback = Arc<dyn Fn(&PanicReport) + Send + Sync>;

#[derive(Clone)]
pub struct CrashReportConfig {
    pub app_name: String,
    pub app_version: String,
    pub interactive_dialog: bool,
    pub copy_to_clipboard: bool,
    pub issue_url: Option<String>,
    pub on_report: Option<CrashReportCallback>,
}

impl CrashReportConfig {
    #[must_use]
    pub fn new(app_name: impl Into<String>, app_version: impl Into<String>) -> Self {
        Self {
            app_name: app_name.into(),
            app_version: app_version.into(),
            interactive_dialog: true,
            copy_to_clipboard: true,
            issue_url: None,
            on_report: None,
        }
    }

    #[must_use]
    pub fn with_interactive_dialog(mut self, enabled: bool) -> Self {
        self.interactive_dialog = enabled;
        self
    }

    #[must_use]
    pub fn with_copy_to_clipboard(mut self, enabled: bool) -> Self {
        self.copy_to_clipboard = enabled;
        self
    }

    #[must_use]
    pub fn with_issue_url(mut self, url: impl Into<String>) -> Self {
        self.issue_url = Some(url.into());
        self
    }

    #[must_use]
    pub fn with_on_report(mut self, callback: CrashReportCallback) -> Self {
        self.on_report = Some(callback);
        self
    }
}

static BREADCRUMBS: OnceLock<Mutex<CrashBreadcrumbRing>> = OnceLock::new();
static RUNTIME_META: OnceLock<Mutex<RuntimeMetadata>> = OnceLock::new();
static IN_PANIC_HOOK: AtomicBool = AtomicBool::new(false);

fn breadcrumb_store() -> &'static Mutex<CrashBreadcrumbRing> {
    BREADCRUMBS
        .get_or_init(|| Mutex::new(CrashBreadcrumbRing::with_capacity(MAX_CRASH_BREADCRUMBS)))
}

fn runtime_meta_store() -> &'static Mutex<RuntimeMetadata> {
    RUNTIME_META.get_or_init(|| Mutex::new(RuntimeMetadata::default()))
}

pub fn record_breadcrumb(frame: u64, phase: &'static str, detail: impl Into<String>) {
    let mut ring = breadcrumb_store()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    ring.push(CrashBreadcrumb {
        frame,
        phase,
        detail: detail.into(),
    });
}

#[must_use]
pub fn recent_breadcrumbs() -> Vec<CrashBreadcrumb> {
    let ring = breadcrumb_store()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    ring.snapshot()
}

pub fn clear_breadcrumbs() {
    let mut ring = breadcrumb_store()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    ring.clear();
}

#[must_use]
pub fn build_gpu_runtime_metadata(
    gpu_backend: impl Into<String>,
    gpu_adapter: impl Into<String>,
    rtss_layer_loaded: bool,
) -> RuntimeMetadata {
    RuntimeMetadata {
        gpu_backend: Some(gpu_backend.into()),
        gpu_adapter: Some(gpu_adapter.into()),
        extra: Some(format!("rtss_layer_loaded={rtss_layer_loaded}")),
    }
}

pub fn set_runtime_metadata(metadata: RuntimeMetadata) {
    GLOBAL_FLIGHT_RECORDER.set_gpu_metadata(
        metadata.gpu_backend.as_deref().unwrap_or(""),
        metadata.gpu_adapter.as_deref().unwrap_or(""),
    );
    let mut guard = runtime_meta_store()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    *guard = metadata;
}

#[must_use]
pub fn runtime_metadata() -> RuntimeMetadata {
    runtime_meta_store()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone()
}

#[must_use]
pub fn is_headless_or_ci_env() -> bool {
    if cfg!(test) {
        return true;
    }
    env_flag_set("CI") || env_flag_set("NEXTEST") || crate::launch::is_headless_requested()
}

#[must_use]
pub const fn should_show_dialog(interactive_dialog: bool, headless_or_ci: bool) -> bool {
    interactive_dialog && !headless_or_ci
}

fn env_flag_set(name: &str) -> bool {
    std::env::var_os(name).is_some_and(|val| !val.is_empty() && val != "0" && val != "false")
}

pub const DEFAULT_GPU_RECOVERY_MAX_FAILURES: u32 = 3;

pub const DEFAULT_GPU_RECOVERY_WINDOW_SECS: u64 = 15;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RuntimeFaultKind {
    GpuDeviceLostCircuitBreaker { consecutive_failures: u32 },
    ViewPanic { boundary_key: u64 },
    Custom { kind: &'static str },
}

impl RuntimeFaultKind {
    #[must_use]
    pub const fn label(&self) -> &'static str {
        match self {
            Self::GpuDeviceLostCircuitBreaker { .. } => "GpuDeviceLostCircuitBreaker",
            Self::ViewPanic { .. } => "ViewPanic",
            Self::Custom { kind } => kind,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RuntimeFaultReport {
    pub app_name: String,
    pub app_version: String,
    pub framework_version: String,
    pub os: String,
    pub arch: String,
    pub thread_name: String,
    pub fault_kind: RuntimeFaultKind,
    pub summary: String,
    pub detail: String,
    pub timestamp_unix_secs: u64,
    pub runtime: RuntimeMetadata,
    pub breadcrumbs: Vec<CrashBreadcrumb>,
    pub issue_url: Option<String>,
}

impl RuntimeFaultReport {
    #[must_use]
    pub fn to_markdown(&self) -> String {
        let mut out = String::new();
        let _ = writeln!(out, "# Runtime Fault Diagnostic Report");
        let _ = writeln!(out);
        let _ = writeln!(out, "- **App**: {} ({})", self.app_name, self.app_version);
        let _ = writeln!(
            out,
            "- **Framework**: unbound-ui {}",
            self.framework_version
        );
        let _ = writeln!(out, "- **OS / Arch**: {} / {}", self.os, self.arch);
        let _ = writeln!(out, "- **Thread**: {}", self.thread_name);
        let _ = writeln!(out, "- **Timestamp (UTC)**: {}", self.timestamp_unix_secs);
        let _ = writeln!(out, "- **Fault Kind**: `{}`", self.fault_kind.label());
        if let Some(ref url) = self.issue_url {
            let _ = writeln!(out, "- **Issue Tracker**: {url}");
        }

        let _ = writeln!(out);
        let _ = writeln!(out, "## Fault Summary");
        let _ = writeln!(out, "```text");
        let _ = writeln!(out, "{}", self.summary);
        if !self.detail.is_empty() {
            let _ = writeln!(out, "Detail: {}", self.detail);
        }
        let _ = writeln!(out, "```");

        let _ = writeln!(out);
        let _ = writeln!(out, "## Runtime Environment");
        let _ = writeln!(
            out,
            "- **GPU Backend**: {}",
            self.runtime.gpu_backend.as_deref().unwrap_or("unknown")
        );
        let _ = writeln!(
            out,
            "- **GPU Adapter**: {}",
            self.runtime.gpu_adapter.as_deref().unwrap_or("unknown")
        );
        if let Some(ref extra) = self.runtime.extra {
            let _ = writeln!(out, "- **Mode**: {extra}");
        }

        let _ = writeln!(out);
        let _ = writeln!(
            out,
            "## Recent Breadcrumbs (last {})",
            self.breadcrumbs.len()
        );
        if self.breadcrumbs.is_empty() {
            let _ = writeln!(out, "_No breadcrumbs recorded._");
        } else {
            for crumb in &self.breadcrumbs {
                let _ = writeln!(
                    out,
                    "- frame `{}` [{}]: {}",
                    crumb.frame, crumb.phase, crumb.detail
                );
            }
        }
        out
    }

    #[must_use]
    pub fn dialog_summary(&self) -> String {
        let summary_preview = truncate_chars(&self.summary, MAX_DIALOG_MESSAGE_CHARS);
        let mut text = format!(
            "{} encountered a non-recoverable runtime fault and needs to close.\n\nFault: {} ({})\nSummary: {}",
            self.app_name,
            self.fault_kind.label(),
            self.detail,
            summary_preview
        );
        if let Some(ref url) = self.issue_url {
            let _ = write!(text, "\n\nReport to: {url}");
        }
        text.push_str(
            "\n\nClick OK to copy the diagnostic report (no personal files included) to your clipboard.",
        );
        text
    }
}

pub type RuntimeFaultCallback = Arc<dyn Fn(&RuntimeFaultReport) + Send + Sync + 'static>;

#[derive(Clone)]
pub struct RuntimeFaultConfig {
    pub app_name: String,
    pub app_version: String,
    pub interactive_dialog: bool,
    pub copy_to_clipboard: bool,
    pub issue_url: Option<String>,
    pub on_fault: Option<RuntimeFaultCallback>,
}

impl std::fmt::Debug for RuntimeFaultConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RuntimeFaultConfig")
            .field("app_name", &self.app_name)
            .field("app_version", &self.app_version)
            .field("interactive_dialog", &self.interactive_dialog)
            .field("copy_to_clipboard", &self.copy_to_clipboard)
            .field("issue_url", &self.issue_url)
            .field("on_fault", &self.on_fault.as_ref().map(|_| "<callback>"))
            .finish()
    }
}

impl RuntimeFaultConfig {
    #[must_use]
    pub fn new(app_name: impl Into<String>, app_version: impl Into<String>) -> Self {
        Self {
            app_name: app_name.into(),
            app_version: app_version.into(),
            interactive_dialog: true,
            copy_to_clipboard: true,
            issue_url: None,
            on_fault: None,
        }
    }

    #[must_use]
    pub fn with_interactive_dialog(mut self, enabled: bool) -> Self {
        self.interactive_dialog = enabled;
        self
    }

    #[must_use]
    pub fn with_copy_to_clipboard(mut self, enabled: bool) -> Self {
        self.copy_to_clipboard = enabled;
        self
    }

    #[must_use]
    pub fn with_issue_url(mut self, url: impl Into<String>) -> Self {
        self.issue_url = Some(url.into());
        self
    }

    #[must_use]
    pub fn with_on_fault(mut self, callback: RuntimeFaultCallback) -> Self {
        self.on_fault = Some(callback);
        self
    }
}

static RUNTIME_FAULT_CONFIG: OnceLock<Mutex<Option<RuntimeFaultConfig>>> = OnceLock::new();
static IN_RUNTIME_FAULT_HANDLER: AtomicBool = AtomicBool::new(false);

fn runtime_fault_slot() -> &'static Mutex<Option<RuntimeFaultConfig>> {
    RUNTIME_FAULT_CONFIG.get_or_init(|| Mutex::new(None))
}

pub fn install_runtime_fault_handler(config: RuntimeFaultConfig) {
    if let Ok(mut guard) = runtime_fault_slot().lock() {
        *guard = Some(config);
    }
}

pub fn report_runtime_fault(
    fault_kind: RuntimeFaultKind,
    summary: impl Into<String>,
    detail: impl Into<String>,
) -> RuntimeFaultReport {
    let config = runtime_fault_slot()
        .lock()
        .ok()
        .and_then(|guard| guard.clone());
    let (app_name, app_version, interactive_dialog, copy_to_clipboard, issue_url, on_fault) =
        match config {
            Some(cfg) => (
                cfg.app_name,
                cfg.app_version,
                cfg.interactive_dialog,
                cfg.copy_to_clipboard,
                cfg.issue_url,
                cfg.on_fault,
            ),
            None => (
                "unbound-app".to_string(),
                env!("CARGO_PKG_VERSION").to_string(),
                false,
                false,
                None,
                None,
            ),
        };

    let thread_name = std::thread::current()
        .name()
        .unwrap_or("unnamed")
        .to_string();
    let timestamp_unix_secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |dur| dur.as_secs());

    let report = RuntimeFaultReport {
        app_name: app_name.clone(),
        app_version,
        framework_version: env!("CARGO_PKG_VERSION").to_string(),
        os: std::env::consts::OS.to_string(),
        arch: std::env::consts::ARCH.to_string(),
        thread_name,
        fault_kind,
        summary: summary.into(),
        detail: detail.into(),
        timestamp_unix_secs,
        runtime: runtime_metadata(),
        breadcrumbs: recent_breadcrumbs(),
        issue_url,
    };

    if IN_RUNTIME_FAULT_HANDLER
        .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
        .is_err()
    {
        eprintln!("nested runtime fault detected; skipping secondary handler");
        return report;
    }
    let _reset = ReentrancyReset(&IN_RUNTIME_FAULT_HANDLER);

    let markdown = report.to_markdown();
    eprintln!("{markdown}");

    if let Some(callback) = on_fault.as_ref() {
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            callback(&report);
        }));
    }

    let headless_or_ci = is_headless_or_ci_env();
    let is_isolated_view_panic = matches!(report.fault_kind, RuntimeFaultKind::ViewPanic { .. });
    if !is_isolated_view_panic && should_show_dialog(interactive_dialog, headless_or_ci) {
        let title = format!("{app_name} - Graphics Recovery Failed");
        let msg = report.dialog_summary();
        let accepted = show_native_crash_dialog(&title, &msg);
        if accepted && copy_to_clipboard {
            let mut clipboard = SystemClipboard::default();
            let _ = clipboard.write_text(&markdown);
        }
    }

    report
}

pub const DEFAULT_GPU_RECOVERY_HEALTHY_FRAMES_TO_RESET: u32 = 60;

#[derive(Clone, Debug)]
pub struct GpuRecoveryBreaker {
    max_failures: u32,
    window: Duration,
    healthy_frames_to_reset: u32,
    window_start: Option<Instant>,
    consecutive_failures: u32,
    consecutive_healthy_frames: u32,
}

impl Default for GpuRecoveryBreaker {
    fn default() -> Self {
        Self::new(
            DEFAULT_GPU_RECOVERY_MAX_FAILURES,
            Duration::from_secs(DEFAULT_GPU_RECOVERY_WINDOW_SECS),
        )
    }
}

impl GpuRecoveryBreaker {
    #[must_use]
    pub fn new(max_failures: u32, window: Duration) -> Self {
        Self {
            max_failures: max_failures.max(1),
            window,
            healthy_frames_to_reset: DEFAULT_GPU_RECOVERY_HEALTHY_FRAMES_TO_RESET,
            window_start: None,
            consecutive_failures: 0,
            consecutive_healthy_frames: 0,
        }
    }

    #[must_use]
    pub fn with_healthy_frames_to_reset(mut self, frames: u32) -> Self {
        self.healthy_frames_to_reset = frames.max(1);
        self
    }

    pub fn record_failure(&mut self, now: Instant) -> bool {
        self.consecutive_healthy_frames = 0;
        let expired = self
            .window_start
            .is_none_or(|start| now.saturating_duration_since(start) > self.window);
        if expired {
            self.window_start = Some(now);
            self.consecutive_failures = 1;
        } else {
            self.consecutive_failures = self.consecutive_failures.saturating_add(1);
        }
        self.consecutive_failures >= self.max_failures
    }

    pub fn record_healthy_frame(&mut self) {
        if self.consecutive_failures == 0 {
            self.consecutive_healthy_frames = 0;
            return;
        }
        self.consecutive_healthy_frames = self.consecutive_healthy_frames.saturating_add(1);
        if self.consecutive_healthy_frames >= self.healthy_frames_to_reset {
            self.window_start = None;
            self.consecutive_failures = 0;
            self.consecutive_healthy_frames = 0;
        }
    }

    #[must_use]
    pub const fn consecutive_failures(&self) -> u32 {
        self.consecutive_failures
    }
}

pub fn install_panic_hook(config: CrashReportConfig) {
    install_ffi_panic_flight_observer();
    let config = Arc::new(config);
    std::panic::set_hook(Box::new(move |info| {
        handle_panic_with_guard(info, &config);
    }));
}

struct ReentrancyReset<'a>(&'a AtomicBool);

impl Drop for ReentrancyReset<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

fn handle_panic_with_guard(info: &PanicHookInfo<'_>, config: &CrashReportConfig) {
    if IN_PANIC_HOOK
        .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
        .is_err()
    {
        eprintln!("nested panic detected inside crash reporter; aborting secondary handling");
        return;
    }
    let _reset = ReentrancyReset(&IN_PANIC_HOOK);

    let report = build_report(info, config);
    let markdown = report.to_markdown();
    eprintln!("{markdown}");

    if let Some(callback) = config.on_report.as_ref() {
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            callback(&report);
        }));
    }

    let headless_or_ci = is_headless_or_ci_env();
    if should_show_dialog(config.interactive_dialog, headless_or_ci) {
        let title = format!("{} - Unexpected Error", config.app_name);
        let summary = report.dialog_summary();
        let accepted = show_native_crash_dialog(&title, &summary);
        if accepted && config.copy_to_clipboard {
            let mut clipboard = SystemClipboard::default();
            let _ = clipboard.write_text(&markdown);
        }
    } else if !headless_or_ci && config.copy_to_clipboard {
        let mut clipboard = SystemClipboard::default();
        let _ = clipboard.write_text(&markdown);
    }
}

fn build_report(info: &PanicHookInfo<'_>, config: &CrashReportConfig) -> PanicReport {
    let message = extract_panic_message(info);
    let location = info.location().map_or_else(
        || "unknown location".to_string(),
        |loc| format!("{}:{}:{}", loc.file(), loc.line(), loc.column()),
    );
    let thread_name = std::thread::current()
        .name()
        .unwrap_or("unnamed")
        .to_string();
    let timestamp_unix_secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |dur| dur.as_secs());
    let backtrace = Backtrace::force_capture().to_string();

    PanicReport {
        app_name: config.app_name.clone(),
        app_version: config.app_version.clone(),
        framework_version: env!("CARGO_PKG_VERSION").to_string(),
        os: std::env::consts::OS.to_string(),
        arch: std::env::consts::ARCH.to_string(),
        thread_name,
        location,
        message,
        timestamp_unix_secs,
        runtime: runtime_metadata(),
        breadcrumbs: recent_breadcrumbs(),
        backtrace,
        issue_url: config.issue_url.clone(),
    }
}

fn extract_panic_message(info: &PanicHookInfo<'_>) -> String {
    if let Some(s) = info.payload().downcast_ref::<&str>() {
        (*s).to_string()
    } else if let Some(s) = info.payload().downcast_ref::<String>() {
        s.clone()
    } else {
        "non-string panic payload".to_string()
    }
}

fn truncate_chars(text: &str, max_chars: usize) -> String {
    let mut iter = text.chars();
    let prefix: String = iter.by_ref().take(max_chars).collect();
    if iter.next().is_some() {
        format!("{prefix}...")
    } else {
        prefix
    }
}

pub const FLIGHT_RECORDER_MAGIC: u32 = 0x5246_4255;

pub const FLIGHT_RECORDER_VERSION: u32 = 1;

pub const FLIGHT_GPU_BACKEND_CAP: usize = 32;

pub const FLIGHT_GPU_ADAPTER_CAP: usize = 128;

pub const FLIGHT_FFI_CALLBACK_CAP: usize = 64;

pub const FRAME_FLIGHT_SNAPSHOT_BYTES: usize = 320;

const MAX_FLIGHT_SNAPSHOT_RETRIES: usize = 32;

#[repr(u8)]
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum FlightFramePhase {
    #[default]
    Idle = 0,
    Event = 1,
    View = 2,
    Layout = 3,
    Paint = 4,
    DevTools = 5,
    Swapchain = 6,
    Present = 7,
}

impl FlightFramePhase {
    #[must_use]
    pub const fn as_u8(self) -> u8 {
        self as u8
    }

    #[must_use]
    pub const fn from_u8(raw: u8) -> Self {
        match raw {
            1 => Self::Event,
            2 => Self::View,
            3 => Self::Layout,
            4 => Self::Paint,
            5 => Self::DevTools,
            6 => Self::Swapchain,
            7 => Self::Present,
            _ => Self::Idle,
        }
    }

    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Idle => "idle",
            Self::Event => "event",
            Self::View => "view",
            Self::Layout => "layout",
            Self::Paint => "paint",
            Self::DevTools => "devtools",
            Self::Swapchain => "swapchain",
            Self::Present => "present",
        }
    }
}

impl core::fmt::Display for FlightFramePhase {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(self.as_str())
    }
}

#[repr(C)]
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct FrameFlightSnapshot {
    pub magic: u32,
    pub version: u32,
    pub seq: u64,
    pub frame_number: u64,
    pub gpu_transition_seq: u64,
    pub ffi_panic_count: u64,
    pub os_scale: f32,
    pub ui_scale: f32,
    pub effective_scale: f32,
    pub logical_width: f32,
    pub logical_height: f32,
    pub physical_width: u32,
    pub physical_height: u32,
    pub gpu_extent_width: u32,
    pub gpu_extent_height: u32,
    pub reserved_pad: u32,
    pub frame_phase: u8,
    pub devtools_open: u8,
    pub devtools_window_state: u8,
    pub gpu_phase: u8,
    pub gpu_previous_phase: u8,
    pub reserved0: [u8; 3],
    pub gpu_backend_len: u16,
    pub gpu_adapter_len: u16,
    pub last_ffi_callback_len: u16,
    pub reserved1: u16,
    pub gpu_backend: [u8; FLIGHT_GPU_BACKEND_CAP],
    pub gpu_adapter: [u8; FLIGHT_GPU_ADAPTER_CAP],
    pub last_ffi_callback: [u8; FLIGHT_FFI_CALLBACK_CAP],
}

const _: () = assert!(core::mem::size_of::<FrameFlightSnapshot>() == FRAME_FLIGHT_SNAPSHOT_BYTES);

impl Default for FrameFlightSnapshot {
    fn default() -> Self {
        Self {
            magic: FLIGHT_RECORDER_MAGIC,
            version: FLIGHT_RECORDER_VERSION,
            seq: 0,
            frame_number: 0,
            gpu_transition_seq: 0,
            ffi_panic_count: 0,
            os_scale: 1.0,
            ui_scale: 1.0,
            effective_scale: 1.0,
            logical_width: 0.0,
            logical_height: 0.0,
            physical_width: 0,
            physical_height: 0,
            gpu_extent_width: 0,
            gpu_extent_height: 0,
            reserved_pad: 0,
            frame_phase: FlightFramePhase::Idle.as_u8(),
            devtools_open: 0,
            devtools_window_state: unbound_gpu::DevToolsWindowState::Closed.as_u8(),
            gpu_phase: unbound_gpu::GpuPhaseBreadcrumb::Idle.as_u8(),
            gpu_previous_phase: unbound_gpu::GpuPhaseBreadcrumb::Idle.as_u8(),
            reserved0: [0; 3],
            gpu_backend_len: 0,
            gpu_adapter_len: 0,
            last_ffi_callback_len: 0,
            reserved1: 0,
            gpu_backend: [0; FLIGHT_GPU_BACKEND_CAP],
            gpu_adapter: [0; FLIGHT_GPU_ADAPTER_CAP],
            last_ffi_callback: [0; FLIGHT_FFI_CALLBACK_CAP],
        }
    }
}

impl FrameFlightSnapshot {
    #[must_use]
    pub const fn is_valid(&self) -> bool {
        self.magic == FLIGHT_RECORDER_MAGIC
            && self.version == FLIGHT_RECORDER_VERSION
            && (self.gpu_backend_len as usize) <= FLIGHT_GPU_BACKEND_CAP
            && (self.gpu_adapter_len as usize) <= FLIGHT_GPU_ADAPTER_CAP
            && (self.last_ffi_callback_len as usize) <= FLIGHT_FFI_CALLBACK_CAP
    }

    #[must_use]
    pub const fn is_consistent(&self) -> bool {
        self.is_valid() && (self.seq & 1) == 0
    }

    #[must_use]
    pub const fn phase(&self) -> FlightFramePhase {
        FlightFramePhase::from_u8(self.frame_phase)
    }

    #[must_use]
    pub const fn gpu_phase(&self) -> unbound_gpu::GpuPhaseBreadcrumb {
        unbound_gpu::GpuPhaseBreadcrumb::from_u8(self.gpu_phase)
    }

    #[must_use]
    pub const fn gpu_previous_phase(&self) -> unbound_gpu::GpuPhaseBreadcrumb {
        unbound_gpu::GpuPhaseBreadcrumb::from_u8(self.gpu_previous_phase)
    }

    #[must_use]
    pub const fn devtools_state(&self) -> unbound_gpu::DevToolsWindowState {
        unbound_gpu::DevToolsWindowState::from_u8(self.devtools_window_state)
    }

    #[must_use]
    pub const fn is_devtools_open(&self) -> bool {
        self.devtools_open != 0
    }

    #[must_use]
    pub fn gpu_backend_str(&self) -> &str {
        let len = (self.gpu_backend_len as usize).min(FLIGHT_GPU_BACKEND_CAP);
        core::str::from_utf8(&self.gpu_backend[..len]).unwrap_or("")
    }

    #[must_use]
    pub fn gpu_adapter_str(&self) -> &str {
        let len = (self.gpu_adapter_len as usize).min(FLIGHT_GPU_ADAPTER_CAP);
        core::str::from_utf8(&self.gpu_adapter[..len]).unwrap_or("")
    }

    #[must_use]
    pub fn last_ffi_callback_str(&self) -> &str {
        let len = (self.last_ffi_callback_len as usize).min(FLIGHT_FFI_CALLBACK_CAP);
        core::str::from_utf8(&self.last_ffi_callback[..len]).unwrap_or("")
    }

    #[must_use]
    pub fn to_le_bytes(&self) -> [u8; FRAME_FLIGHT_SNAPSHOT_BYTES] {
        let mut buf = [0u8; FRAME_FLIGHT_SNAPSHOT_BYTES];
        let mut cursor = 0usize;
        let write_slice = |dst: &mut [u8], pos: &mut usize, src: &[u8]| {
            let end = *pos + src.len();
            dst[*pos..end].copy_from_slice(src);
            *pos = end;
        };
        write_slice(&mut buf, &mut cursor, &self.magic.to_le_bytes());
        write_slice(&mut buf, &mut cursor, &self.version.to_le_bytes());
        write_slice(&mut buf, &mut cursor, &self.seq.to_le_bytes());
        write_slice(&mut buf, &mut cursor, &self.frame_number.to_le_bytes());
        write_slice(
            &mut buf,
            &mut cursor,
            &self.gpu_transition_seq.to_le_bytes(),
        );
        write_slice(&mut buf, &mut cursor, &self.ffi_panic_count.to_le_bytes());
        write_slice(&mut buf, &mut cursor, &self.os_scale.to_le_bytes());
        write_slice(&mut buf, &mut cursor, &self.ui_scale.to_le_bytes());
        write_slice(&mut buf, &mut cursor, &self.effective_scale.to_le_bytes());
        write_slice(&mut buf, &mut cursor, &self.logical_width.to_le_bytes());
        write_slice(&mut buf, &mut cursor, &self.logical_height.to_le_bytes());
        write_slice(&mut buf, &mut cursor, &self.physical_width.to_le_bytes());
        write_slice(&mut buf, &mut cursor, &self.physical_height.to_le_bytes());
        write_slice(&mut buf, &mut cursor, &self.gpu_extent_width.to_le_bytes());
        write_slice(&mut buf, &mut cursor, &self.gpu_extent_height.to_le_bytes());
        write_slice(&mut buf, &mut cursor, &self.reserved_pad.to_le_bytes());
        write_slice(&mut buf, &mut cursor, &[self.frame_phase]);
        write_slice(&mut buf, &mut cursor, &[self.devtools_open]);
        write_slice(&mut buf, &mut cursor, &[self.devtools_window_state]);
        write_slice(&mut buf, &mut cursor, &[self.gpu_phase]);
        write_slice(&mut buf, &mut cursor, &[self.gpu_previous_phase]);
        write_slice(&mut buf, &mut cursor, &self.reserved0);
        write_slice(&mut buf, &mut cursor, &self.gpu_backend_len.to_le_bytes());
        write_slice(&mut buf, &mut cursor, &self.gpu_adapter_len.to_le_bytes());
        write_slice(
            &mut buf,
            &mut cursor,
            &self.last_ffi_callback_len.to_le_bytes(),
        );
        write_slice(&mut buf, &mut cursor, &self.reserved1.to_le_bytes());
        write_slice(&mut buf, &mut cursor, &self.gpu_backend);
        write_slice(&mut buf, &mut cursor, &self.gpu_adapter);
        write_slice(&mut buf, &mut cursor, &self.last_ffi_callback);
        debug_assert_eq!(cursor, FRAME_FLIGHT_SNAPSHOT_BYTES);
        buf
    }

    #[must_use]
    pub fn from_le_bytes(bytes: &[u8]) -> Option<Self> {
        if bytes.len() < FRAME_FLIGHT_SNAPSHOT_BYTES {
            return None;
        }
        let read_u32 = |offset: usize| -> u32 {
            u32::from_le_bytes([
                bytes[offset],
                bytes[offset + 1],
                bytes[offset + 2],
                bytes[offset + 3],
            ])
        };
        let read_u64 = |offset: usize| -> u64 {
            u64::from_le_bytes([
                bytes[offset],
                bytes[offset + 1],
                bytes[offset + 2],
                bytes[offset + 3],
                bytes[offset + 4],
                bytes[offset + 5],
                bytes[offset + 6],
                bytes[offset + 7],
            ])
        };
        let read_u16 =
            |offset: usize| -> u16 { u16::from_le_bytes([bytes[offset], bytes[offset + 1]]) };
        let read_f32 = |offset: usize| -> f32 { f32::from_bits(read_u32(offset)) };

        let mut gpu_backend = [0u8; FLIGHT_GPU_BACKEND_CAP];
        gpu_backend.copy_from_slice(&bytes[96..128]);
        let mut gpu_adapter = [0u8; FLIGHT_GPU_ADAPTER_CAP];
        gpu_adapter.copy_from_slice(&bytes[128..256]);
        let mut last_ffi_callback = [0u8; FLIGHT_FFI_CALLBACK_CAP];
        last_ffi_callback.copy_from_slice(&bytes[256..320]);

        let snap = Self {
            magic: read_u32(0),
            version: read_u32(4),
            seq: read_u64(8),
            frame_number: read_u64(16),
            gpu_transition_seq: read_u64(24),
            ffi_panic_count: read_u64(32),
            os_scale: read_f32(40),
            ui_scale: read_f32(44),
            effective_scale: read_f32(48),
            logical_width: read_f32(52),
            logical_height: read_f32(56),
            physical_width: read_u32(60),
            physical_height: read_u32(64),
            gpu_extent_width: read_u32(68),
            gpu_extent_height: read_u32(72),
            reserved_pad: read_u32(76),
            frame_phase: bytes[80],
            devtools_open: bytes[81],
            devtools_window_state: bytes[82],
            gpu_phase: bytes[83],
            gpu_previous_phase: bytes[84],
            reserved0: [bytes[85], bytes[86], bytes[87]],
            gpu_backend_len: read_u16(88),
            gpu_adapter_len: read_u16(90),
            last_ffi_callback_len: read_u16(92),
            reserved1: read_u16(94),
            gpu_backend,
            gpu_adapter,
            last_ffi_callback,
        };
        if snap.is_valid() { Some(snap) } else { None }
    }
}

impl core::fmt::Display for FrameFlightSnapshot {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(
            f,
            "frame={} phase={} scale=(os={:.2}, ui={:.2}, eff={:.2}) logical={}x{} physical={}x{} devtools=(open={}, state={}) gpu=(phase={}, prev={}, extent={}x{}, seq={}, backend={}, adapter={}) ffi_panics={}",
            self.frame_number,
            self.phase(),
            self.os_scale,
            self.ui_scale,
            self.effective_scale,
            self.logical_width.round() as i64,
            self.logical_height.round() as i64,
            self.physical_width,
            self.physical_height,
            self.is_devtools_open(),
            self.devtools_state(),
            self.gpu_phase(),
            self.gpu_previous_phase(),
            self.gpu_extent_width,
            self.gpu_extent_height,
            self.gpu_transition_seq,
            if self.gpu_backend_str().is_empty() {
                "unknown"
            } else {
                self.gpu_backend_str()
            },
            if self.gpu_adapter_str().is_empty() {
                "unknown"
            } else {
                self.gpu_adapter_str()
            },
            self.ffi_panic_count,
        )?;
        let cb = self.last_ffi_callback_str();
        if !cb.is_empty() {
            write!(f, " last_ffi_callback={cb}")?;
        }
        Ok(())
    }
}

const fn zero_atomic_u8_array<const N: usize>() -> [AtomicU8; N] {
    [const { AtomicU8::new(0) }; N]
}

fn sanitize_scale_bits(val: f32) -> u32 {
    if val.is_finite() && val > 0.0 {
        val.to_bits()
    } else {
        1.0_f32.to_bits()
    }
}

fn sanitize_dim_bits(val: f32) -> u32 {
    if val.is_finite() && val >= 0.0 {
        val.to_bits()
    } else {
        0.0_f32.to_bits()
    }
}

fn store_utf8_prefix(src: &str, dst: &[AtomicU8], len_slot: &AtomicU16) {
    let mut n = src.len().min(dst.len());
    while n > 0 && !src.is_char_boundary(n) {
        n -= 1;
    }
    let raw = src.as_bytes();
    for (slot, byte) in dst.iter().take(n).zip(raw.iter().copied()) {
        slot.store(byte, Ordering::Relaxed);
    }
    for slot in dst.iter().skip(n) {
        slot.store(0, Ordering::Relaxed);
    }
    len_slot.store(n as u16, Ordering::Relaxed);
}

fn load_bytes<const N: usize>(src: &[AtomicU8; N]) -> [u8; N] {
    let mut out = [0u8; N];
    for (dst, atom) in out.iter_mut().zip(src.iter()) {
        *dst = atom.load(Ordering::Relaxed);
    }
    out
}

pub struct FrameFlightRecorder {
    seq: AtomicU64,
    frame_number: AtomicU64,
    gpu_transition_seq: AtomicU64,
    ffi_panic_count: AtomicU64,
    os_scale_bits: AtomicU32,
    ui_scale_bits: AtomicU32,
    effective_scale_bits: AtomicU32,
    logical_width_bits: AtomicU32,
    logical_height_bits: AtomicU32,
    physical_width: AtomicU32,
    physical_height: AtomicU32,
    gpu_extent_width: AtomicU32,
    gpu_extent_height: AtomicU32,
    frame_phase: AtomicU8,
    devtools_open: AtomicU8,
    devtools_window_state: AtomicU8,
    gpu_phase: AtomicU8,
    gpu_previous_phase: AtomicU8,
    gpu_backend_len: AtomicU16,
    gpu_adapter_len: AtomicU16,
    last_ffi_callback_len: AtomicU16,
    gpu_backend: [AtomicU8; FLIGHT_GPU_BACKEND_CAP],
    gpu_adapter: [AtomicU8; FLIGHT_GPU_ADAPTER_CAP],
    last_ffi_callback: [AtomicU8; FLIGHT_FFI_CALLBACK_CAP],
}

pub static GLOBAL_FLIGHT_RECORDER: FrameFlightRecorder = FrameFlightRecorder::new();

impl Default for FrameFlightRecorder {
    fn default() -> Self {
        Self::new()
    }
}

impl FrameFlightRecorder {
    #[must_use]
    pub const fn new() -> Self {
        Self {
            seq: AtomicU64::new(0),
            frame_number: AtomicU64::new(0),
            gpu_transition_seq: AtomicU64::new(0),
            ffi_panic_count: AtomicU64::new(0),
            os_scale_bits: AtomicU32::new(1.0_f32.to_bits()),
            ui_scale_bits: AtomicU32::new(1.0_f32.to_bits()),
            effective_scale_bits: AtomicU32::new(1.0_f32.to_bits()),
            logical_width_bits: AtomicU32::new(0.0_f32.to_bits()),
            logical_height_bits: AtomicU32::new(0.0_f32.to_bits()),
            physical_width: AtomicU32::new(0),
            physical_height: AtomicU32::new(0),
            gpu_extent_width: AtomicU32::new(0),
            gpu_extent_height: AtomicU32::new(0),
            frame_phase: AtomicU8::new(FlightFramePhase::Idle.as_u8()),
            devtools_open: AtomicU8::new(0),
            devtools_window_state: AtomicU8::new(unbound_gpu::DevToolsWindowState::Closed.as_u8()),
            gpu_phase: AtomicU8::new(unbound_gpu::GpuPhaseBreadcrumb::Idle.as_u8()),
            gpu_previous_phase: AtomicU8::new(unbound_gpu::GpuPhaseBreadcrumb::Idle.as_u8()),
            gpu_backend_len: AtomicU16::new(0),
            gpu_adapter_len: AtomicU16::new(0),
            last_ffi_callback_len: AtomicU16::new(0),
            gpu_backend: zero_atomic_u8_array(),
            gpu_adapter: zero_atomic_u8_array(),
            last_ffi_callback: zero_atomic_u8_array(),
        }
    }

    fn with_seqlock(&self, update: impl FnOnce(&Self)) {
        loop {
            let cur = self.seq.load(Ordering::Relaxed);
            if (cur & 1) != 0 {
                core::hint::spin_loop();
                continue;
            }
            if self
                .seq
                .compare_exchange_weak(
                    cur,
                    cur.wrapping_add(1),
                    Ordering::Acquire,
                    Ordering::Relaxed,
                )
                .is_ok()
            {
                break;
            }
        }
        core::sync::atomic::fence(Ordering::Release);
        update(self);
        self.seq.fetch_add(1, Ordering::Release);
    }

    fn try_with_seqlock(&self, max_spins: usize, update: impl FnOnce(&Self)) -> bool {
        for _ in 0..max_spins {
            let cur = self.seq.load(Ordering::Relaxed);
            if (cur & 1) != 0 {
                core::hint::spin_loop();
                continue;
            }
            if self
                .seq
                .compare_exchange_weak(
                    cur,
                    cur.wrapping_add(1),
                    Ordering::Acquire,
                    Ordering::Relaxed,
                )
                .is_ok()
            {
                core::sync::atomic::fence(Ordering::Release);
                update(self);
                self.seq.fetch_add(1, Ordering::Release);
                return true;
            }
        }
        false
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "flat primitive arguments keep the hot frame-loop flight update zero-overhead"
    )]
    pub fn record_frame_state(
        &self,
        frame_number: u64,
        phase: FlightFramePhase,
        os_scale: f32,
        ui_scale: f32,
        effective_scale: f32,
        logical_viewport: [f32; 2],
        physical_viewport: [u32; 2],
        devtools_open: bool,
        devtools_window_state: unbound_gpu::DevToolsWindowState,
    ) {
        self.with_seqlock(|rec| {
            rec.frame_number.store(frame_number, Ordering::Relaxed);
            rec.frame_phase.store(phase.as_u8(), Ordering::Relaxed);
            rec.os_scale_bits
                .store(sanitize_scale_bits(os_scale), Ordering::Relaxed);
            rec.ui_scale_bits
                .store(sanitize_scale_bits(ui_scale), Ordering::Relaxed);
            rec.effective_scale_bits
                .store(sanitize_scale_bits(effective_scale), Ordering::Relaxed);
            rec.logical_width_bits
                .store(sanitize_dim_bits(logical_viewport[0]), Ordering::Relaxed);
            rec.logical_height_bits
                .store(sanitize_dim_bits(logical_viewport[1]), Ordering::Relaxed);
            rec.physical_width
                .store(physical_viewport[0], Ordering::Relaxed);
            rec.physical_height
                .store(physical_viewport[1], Ordering::Relaxed);
            rec.devtools_open
                .store(u8::from(devtools_open), Ordering::Relaxed);
            rec.devtools_window_state
                .store(devtools_window_state.as_u8(), Ordering::Relaxed);
        });
    }

    pub fn set_phase(&self, phase: FlightFramePhase) {
        self.with_seqlock(|rec| {
            rec.frame_phase.store(phase.as_u8(), Ordering::Relaxed);
        });
    }

    pub fn sync_gpu_report(&self, report: unbound_gpu::DeviceLostReport) {
        self.with_seqlock(|rec| {
            rec.gpu_phase.store(report.phase.as_u8(), Ordering::Relaxed);
            rec.gpu_previous_phase
                .store(report.previous_phase.as_u8(), Ordering::Relaxed);
            rec.gpu_transition_seq
                .store(report.transition_seq, Ordering::Relaxed);
            rec.gpu_extent_width
                .store(report.extent_width, Ordering::Relaxed);
            rec.gpu_extent_height
                .store(report.extent_height, Ordering::Relaxed);
        });
    }

    pub fn set_gpu_metadata(&self, backend: &str, adapter: &str) {
        self.with_seqlock(|rec| {
            store_utf8_prefix(backend, &rec.gpu_backend, &rec.gpu_backend_len);
            store_utf8_prefix(adapter, &rec.gpu_adapter, &rec.gpu_adapter_len);
        });
    }

    pub fn record_ffi_panic(&self, callback_name: &str, total_count: u64) {
        const MAX_FFI_PANIC_WRITE_SPINS: usize = 64;
        if !self.try_with_seqlock(MAX_FFI_PANIC_WRITE_SPINS, |rec| {
            rec.ffi_panic_count.store(total_count, Ordering::Relaxed);
            store_utf8_prefix(
                callback_name,
                &rec.last_ffi_callback,
                &rec.last_ffi_callback_len,
            );
        }) {
            self.ffi_panic_count.store(total_count, Ordering::Relaxed);
            store_utf8_prefix(
                callback_name,
                &self.last_ffi_callback,
                &self.last_ffi_callback_len,
            );
        }
    }

    #[must_use]
    pub fn frame_number(&self) -> u64 {
        self.frame_number.load(Ordering::Relaxed)
    }

    #[must_use]
    pub fn sequence(&self) -> u64 {
        self.seq.load(Ordering::Acquire)
    }

    pub fn reset(&self) {
        self.with_seqlock(|rec| {
            rec.frame_number.store(0, Ordering::Relaxed);
            rec.gpu_transition_seq.store(0, Ordering::Relaxed);
            rec.ffi_panic_count.store(0, Ordering::Relaxed);
            rec.os_scale_bits
                .store(1.0_f32.to_bits(), Ordering::Relaxed);
            rec.ui_scale_bits
                .store(1.0_f32.to_bits(), Ordering::Relaxed);
            rec.effective_scale_bits
                .store(1.0_f32.to_bits(), Ordering::Relaxed);
            rec.logical_width_bits
                .store(0.0_f32.to_bits(), Ordering::Relaxed);
            rec.logical_height_bits
                .store(0.0_f32.to_bits(), Ordering::Relaxed);
            rec.physical_width.store(0, Ordering::Relaxed);
            rec.physical_height.store(0, Ordering::Relaxed);
            rec.gpu_extent_width.store(0, Ordering::Relaxed);
            rec.gpu_extent_height.store(0, Ordering::Relaxed);
            rec.frame_phase
                .store(FlightFramePhase::Idle.as_u8(), Ordering::Relaxed);
            rec.devtools_open.store(0, Ordering::Relaxed);
            rec.devtools_window_state.store(
                unbound_gpu::DevToolsWindowState::Closed.as_u8(),
                Ordering::Relaxed,
            );
            rec.gpu_phase.store(
                unbound_gpu::GpuPhaseBreadcrumb::Idle.as_u8(),
                Ordering::Relaxed,
            );
            rec.gpu_previous_phase.store(
                unbound_gpu::GpuPhaseBreadcrumb::Idle.as_u8(),
                Ordering::Relaxed,
            );
            store_utf8_prefix("", &rec.gpu_backend, &rec.gpu_backend_len);
            store_utf8_prefix("", &rec.gpu_adapter, &rec.gpu_adapter_len);
            store_utf8_prefix("", &rec.last_ffi_callback, &rec.last_ffi_callback_len);
        });
    }

    fn read_raw(&self, seq: u64) -> FrameFlightSnapshot {
        FrameFlightSnapshot {
            magic: FLIGHT_RECORDER_MAGIC,
            version: FLIGHT_RECORDER_VERSION,
            seq,
            frame_number: self.frame_number.load(Ordering::Relaxed),
            gpu_transition_seq: self.gpu_transition_seq.load(Ordering::Relaxed),
            ffi_panic_count: self.ffi_panic_count.load(Ordering::Relaxed),
            os_scale: f32::from_bits(self.os_scale_bits.load(Ordering::Relaxed)),
            ui_scale: f32::from_bits(self.ui_scale_bits.load(Ordering::Relaxed)),
            effective_scale: f32::from_bits(self.effective_scale_bits.load(Ordering::Relaxed)),
            logical_width: f32::from_bits(self.logical_width_bits.load(Ordering::Relaxed)),
            logical_height: f32::from_bits(self.logical_height_bits.load(Ordering::Relaxed)),
            physical_width: self.physical_width.load(Ordering::Relaxed),
            physical_height: self.physical_height.load(Ordering::Relaxed),
            gpu_extent_width: self.gpu_extent_width.load(Ordering::Relaxed),
            gpu_extent_height: self.gpu_extent_height.load(Ordering::Relaxed),
            reserved_pad: 0,
            frame_phase: self.frame_phase.load(Ordering::Relaxed),
            devtools_open: self.devtools_open.load(Ordering::Relaxed),
            devtools_window_state: self.devtools_window_state.load(Ordering::Relaxed),
            gpu_phase: self.gpu_phase.load(Ordering::Relaxed),
            gpu_previous_phase: self.gpu_previous_phase.load(Ordering::Relaxed),
            reserved0: [0; 3],
            gpu_backend_len: self.gpu_backend_len.load(Ordering::Relaxed),
            gpu_adapter_len: self.gpu_adapter_len.load(Ordering::Relaxed),
            last_ffi_callback_len: self.last_ffi_callback_len.load(Ordering::Relaxed),
            reserved1: 0,
            gpu_backend: load_bytes(&self.gpu_backend),
            gpu_adapter: load_bytes(&self.gpu_adapter),
            last_ffi_callback: load_bytes(&self.last_ffi_callback),
        }
    }

    #[must_use]
    pub fn snapshot(&self) -> FrameFlightSnapshot {
        for _ in 0..MAX_FLIGHT_SNAPSHOT_RETRIES {
            let seq1 = self.seq.load(Ordering::Acquire);
            if (seq1 & 1) != 0 {
                core::hint::spin_loop();
                continue;
            }
            let snap = self.read_raw(seq1);
            core::sync::atomic::fence(Ordering::Acquire);
            let seq2 = self.seq.load(Ordering::Relaxed);
            if seq1 == seq2 {
                return snap;
            }
            core::hint::spin_loop();
        }
        let seq1 = self.seq.load(Ordering::Acquire);
        let mut snap = self.read_raw(seq1);
        core::sync::atomic::fence(Ordering::Acquire);
        let seq2 = self.seq.load(Ordering::Relaxed);
        if (seq1 & 1) != 0 || seq1 != seq2 {
            snap.seq = seq2 | 1;
        }
        snap
    }
}

#[must_use]
pub const fn flight_recorder() -> &'static FrameFlightRecorder {
    &GLOBAL_FLIGHT_RECORDER
}

#[must_use]
pub fn capture_flight_snapshot() -> FrameFlightSnapshot {
    let mut snap = GLOBAL_FLIGHT_RECORDER.snapshot();
    let gpu = unbound_gpu::GLOBAL_GPU_PHASE_TRACKER.snapshot();
    if gpu.transition_seq >= snap.gpu_transition_seq {
        snap.gpu_phase = gpu.phase.as_u8();
        snap.gpu_previous_phase = gpu.previous_phase.as_u8();
        snap.gpu_transition_seq = gpu.transition_seq;
        if gpu.extent_width > 0 || gpu.extent_height > 0 {
            snap.gpu_extent_width = gpu.extent_width;
            snap.gpu_extent_height = gpu.extent_height;
        }
    }
    let live_ffi_panics = unbound_platform::crash_guard::ffi_panic_count();
    if live_ffi_panics > snap.ffi_panic_count {
        snap.ffi_panic_count = live_ffi_panics;
    }
    snap
}

#[derive(Clone, Debug, PartialEq)]
pub struct HostBreadcrumbExport {
    pub flight: FrameFlightSnapshot,
    pub gpu: unbound_gpu::DeviceLostReport,
    pub runtime: RuntimeMetadata,
    pub breadcrumbs: Vec<CrashBreadcrumb>,
    pub ffi_panic_count: u64,
}

impl HostBreadcrumbExport {
    #[must_use]
    pub fn to_markdown(&self) -> String {
        let mut out = String::with_capacity(1024);
        let _ = writeln!(out, "## Framework Flight Recorder");
        let _ = writeln!(out, "- {}", self.flight);
        let _ = writeln!(out, "- **GPU Phase Snapshot**: {}", self.gpu);
        let _ = writeln!(
            out,
            "- **FFI Panics Intercepted**: {}",
            self.ffi_panic_count
        );
        if let Some(backend) = self.runtime.gpu_backend.as_deref() {
            let _ = writeln!(out, "- **GPU Backend**: {backend}");
        }
        if let Some(adapter) = self.runtime.gpu_adapter.as_deref() {
            let _ = writeln!(out, "- **GPU Adapter**: {adapter}");
        }
        if let Some(extra) = self.runtime.extra.as_deref() {
            let _ = writeln!(out, "- **Runtime Tag**: {extra}");
        }
        if !self.breadcrumbs.is_empty() {
            let _ = writeln!(
                out,
                "\n### Framework Breadcrumbs ({})",
                self.breadcrumbs.len()
            );
            for crumb in &self.breadcrumbs {
                let _ = writeln!(
                    out,
                    "- frame={} phase={} {}",
                    crumb.frame, crumb.phase, crumb.detail
                );
            }
        }
        out
    }
}

#[must_use]
pub fn export_breadcrumbs_for_host() -> HostBreadcrumbExport {
    let flight = capture_flight_snapshot();
    let gpu = unbound_gpu::DeviceLostReport::capture();
    let runtime = runtime_metadata();
    let breadcrumbs = recent_breadcrumbs();
    let ffi_panic_count = unbound_platform::crash_guard::ffi_panic_count();
    HostBreadcrumbExport {
        flight,
        gpu,
        runtime,
        breadcrumbs,
        ffi_panic_count,
    }
}

static FFI_PANIC_OBSERVER_INIT: Once = Once::new();

pub fn install_ffi_panic_flight_observer() {
    FFI_PANIC_OBSERVER_INIT.call_once(|| {
        unbound_platform::crash_guard::set_ffi_panic_observer(Some(Arc::new(|report| {
            let count = unbound_platform::crash_guard::ffi_panic_count();
            GLOBAL_FLIGHT_RECORDER.record_ffi_panic(report.callback_name, count);
            record_breadcrumb(
                GLOBAL_FLIGHT_RECORDER.frame_number(),
                "ffi_panic",
                format!(
                    "callback={} ctx={} msg={}",
                    report.callback_name, report.context, report.message
                ),
            );
        })));
    });
}

pub const STATUS_CONTROL_C_EXIT: i32 = -1_073_741_510;

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum CrashSource {
    Panic,
    RuntimeFault,
    WatchdogHang,
    External { provider: String },
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum ExitClassification {
    NormalExit,
    ExternalOrUnknownAbruptExit,
    ConfirmedCrash,
}

#[must_use]
pub const fn classify_exit(
    exit_code: Option<i32>,
    had_clean_shutdown_marker: bool,
    has_crash_evidence: bool,
) -> ExitClassification {
    if has_crash_evidence {
        return ExitClassification::ConfirmedCrash;
    }
    if had_clean_shutdown_marker || matches!(exit_code, Some(0)) {
        return ExitClassification::NormalExit;
    }
    if matches!(exit_code, Some(STATUS_CONTROL_C_EXIT)) {
        return ExitClassification::ExternalOrUnknownAbruptExit;
    }
    ExitClassification::ExternalOrUnknownAbruptExit
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct CrashRecord {
    pub id: String,
    pub timestamp_unix_secs: u64,
    pub app_name: String,
    pub app_version: String,
    pub source: CrashSource,
    pub summary: String,
    pub detail: String,
    pub attachment_paths: Vec<String>,
    pub silent: bool,
}

pub trait ExternalCrashProvider: Send + Sync {
    fn provider_name(&self) -> &str;
    fn load_records(&self) -> Vec<CrashRecord>;
}

#[derive(Clone, Debug)]
pub struct CrashRecordStore {
    dir: std::path::PathBuf,
    max_records: usize,
}

impl CrashRecordStore {
    #[must_use]
    pub fn new(dir: impl Into<std::path::PathBuf>) -> Self {
        Self {
            dir: dir.into(),
            max_records: 64,
        }
    }

    #[must_use]
    pub const fn with_max_records(mut self, max_records: usize) -> Self {
        self.max_records = max_records;
        self
    }

    #[must_use]
    pub fn dir(&self) -> &std::path::Path {
        &self.dir
    }

    fn index_path(&self) -> std::path::PathBuf {
        self.dir.join("crash-records.json")
    }
}

const MAX_CRASH_INDEX_BYTES: u64 = 16 * 1024 * 1024;
static CRASH_TMP_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

fn reject_crash_symlink(path: &std::path::Path) -> std::io::Result<()> {
    match std::fs::symlink_metadata(path) {
        Ok(meta) if meta.file_type().is_symlink() => Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            format!("refusing to follow symlink crash path: {}", path.display()),
        )),
        Ok(_) => Ok(()),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(err) => Err(err),
    }
}

fn write_crash_file_atomic(path: &std::path::Path, bytes: &[u8]) -> std::io::Result<()> {
    reject_crash_symlink(path)?;
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        reject_crash_symlink(parent)?;
        std::fs::create_dir_all(parent)?;
        reject_crash_symlink(parent)?;
    }
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| std::path::Path::new("."));
    let seq = CRASH_TMP_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let tmp = parent.join(format!(".tmp-crash-{}-{seq}", std::process::id()));
    {
        use std::io::Write;
        let mut opts = std::fs::OpenOptions::new();
        opts.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        let mut file = opts.open(&tmp)?;
        if let Err(err) = file.write_all(bytes).and_then(|()| file.sync_all()) {
            let _ = std::fs::remove_file(&tmp);
            return Err(err);
        }
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if let Err(err) = std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600)) {
            let _ = std::fs::remove_file(&tmp);
            return Err(err);
        }
    }
    if let Err(err) = std::fs::rename(&tmp, path) {
        let _ = std::fs::remove_file(&tmp);
        return Err(err);
    }
    Ok(())
}

fn sanitize_markdown_inline(input: &str) -> String {
    input.replace(['\r', '\n', '`'], " ")
}

fn safe_markdown_fence(content: &str) -> String {
    let mut max_run = 2usize;
    let mut run = 0usize;
    for b in content.bytes() {
        if b == b'`' {
            run += 1;
            max_run = max_run.max(run);
        } else {
            run = 0;
        }
    }
    "`".repeat(max_run + 1)
}

fn redact_home_path_prefix(line: &str, prefix: &str, sep: char) -> String {
    let mut out = String::with_capacity(line.len());
    let mut rest = line;
    while let Some(idx) = rest.find(prefix) {
        let Some((head, after_head)) = rest.split_at_checked(idx) else {
            break;
        };
        out.push_str(head);
        let after_prefix = after_head.strip_prefix(prefix).unwrap_or("");
        if let Some(sep_idx) = after_prefix.find(sep)
            && let Some((user_seg, tail)) = after_prefix.split_at_checked(sep_idx)
            && !user_seg.is_empty()
            && !user_seg.chars().any(char::is_whitespace)
        {
            out.push_str(prefix);
            out.push_str("<user>");
            rest = tail;
            continue;
        }
        out.push_str(prefix);
        rest = after_prefix;
    }
    out.push_str(rest);
    out
}

fn redact_token_value(token: &str) -> Option<&'static str> {
    let trimmed =
        token.trim_matches(|c: char| matches!(c, '"' | '\'' | ',' | ';' | ')' | ']' | '}'));
    if trimmed.starts_with("ghp_")
        || trimmed.starts_with("gho_")
        || trimmed.starts_with("ghs_")
        || trimmed.starts_with("github_pat_")
        || (trimmed.starts_with("sk-") && trimmed.len() >= 12)
    {
        return Some("<redacted>");
    }
    None
}

#[must_use]
pub fn redact_sensitive_text(input: &str) -> String {
    let mut lines_out = Vec::new();
    for raw_line in input.split('\n') {
        let mut line = redact_home_path_prefix(raw_line, "/Users/", '/');
        line = redact_home_path_prefix(&line, "/home/", '/');
        line = redact_home_path_prefix(&line, "C:\\Users\\", '\\');

        let mut tokens_out: Vec<String> = Vec::new();
        let mut redact_next = false;
        for word in line.split_whitespace() {
            if redact_next {
                tokens_out.push("<redacted>".to_owned());
                redact_next = false;
                continue;
            }
            let lower = word.to_ascii_lowercase();
            if lower == "bearer" || lower == "authorization:" {
                tokens_out.push(word.to_owned());
                redact_next = true;
                continue;
            }
            if let Some(redacted) = redact_token_value(word) {
                tokens_out.push(redacted.to_owned());
                continue;
            }
            if let Some((k, v)) = word.split_once('=') {
                let kl = k.to_ascii_lowercase();
                if !v.is_empty()
                    && (kl.contains("token")
                        || kl.contains("secret")
                        || kl.contains("password")
                        || kl.contains("api_key")
                        || kl.contains("apikey"))
                {
                    tokens_out.push(format!("{k}=<redacted>"));
                    continue;
                }
            }
            tokens_out.push(word.to_owned());
        }
        lines_out.push(tokens_out.join(" "));
    }
    lines_out.join("\n")
}

impl CrashRecordStore {
    pub fn append(&self, record: CrashRecord) -> std::io::Result<()> {
        reject_crash_symlink(&self.dir)?;
        std::fs::create_dir_all(&self.dir)?;
        let mut records = self.load_local();
        records.retain(|r| r.id != record.id);
        records.push(record);
        records.sort_by_key(|r| std::cmp::Reverse(r.timestamp_unix_secs));
        if records.len() > self.max_records {
            records.truncate(self.max_records);
        }
        let json = serde_json::to_string_pretty(&records)
            .map_err(|err| std::io::Error::new(std::io::ErrorKind::InvalidData, err))?;
        write_crash_file_atomic(&self.index_path(), json.as_bytes())
    }

    #[must_use]
    pub fn load_local(&self) -> Vec<CrashRecord> {
        let path = self.index_path();
        let Ok(meta) = std::fs::symlink_metadata(&path) else {
            return Vec::new();
        };
        if meta.file_type().is_symlink()
            || !meta.file_type().is_file()
            || meta.len() > MAX_CRASH_INDEX_BYTES
        {
            return Vec::new();
        }
        let Ok(raw) = std::fs::read_to_string(&path) else {
            return Vec::new();
        };
        let mut records: Vec<CrashRecord> = serde_json::from_str(&raw).unwrap_or_default();
        records.sort_by_key(|r| std::cmp::Reverse(r.timestamp_unix_secs));
        records
    }

    #[must_use]
    pub fn load_merged(&self, providers: &[&dyn ExternalCrashProvider]) -> Vec<CrashRecord> {
        let mut merged = self.load_local();
        for provider in providers {
            for rec in provider.load_records() {
                if !merged.iter().any(|existing| existing.id == rec.id) {
                    merged.push(rec);
                }
            }
        }
        merged.sort_by_key(|r| std::cmp::Reverse(r.timestamp_unix_secs));
        merged
    }

    pub fn export_record_markdown(
        record: &CrashRecord,
        dest: impl AsRef<std::path::Path>,
    ) -> std::io::Result<()> {
        use std::fmt::Write as _;

        let safe_summary = sanitize_markdown_inline(&redact_sensitive_text(&record.summary));
        let safe_id = sanitize_markdown_inline(&record.id);
        let safe_app = sanitize_markdown_inline(&record.app_name);
        let safe_ver = sanitize_markdown_inline(&record.app_version);
        let safe_detail = redact_sensitive_text(&record.detail);
        let fence = safe_markdown_fence(&safe_detail);

        let copy = crate::i18n::AppDialogStrings::for_locale(crate::i18n::global_locale());
        let title = copy.fmt_crash_export_title(&safe_summary);
        let mut md = String::with_capacity(safe_detail.len() + 256);
        let _ = writeln!(md, "# {title}\n");
        let _ = writeln!(md, "- **ID**: `{safe_id}`");
        let _ = writeln!(
            md,
            "- **{}**: {safe_app} {safe_ver}",
            copy.crash_export_app_label
        );
        let _ = writeln!(
            md,
            "- **{}**: {}",
            copy.crash_export_time_unix_label, record.timestamp_unix_secs
        );
        let _ = writeln!(
            md,
            "- **{}**: `{:?}`\n",
            copy.crash_export_source_label, record.source
        );
        let _ = writeln!(
            md,
            "## {}\n\n{fence}text",
            copy.crash_export_details_heading
        );
        md.push_str(&safe_detail);
        let _ = writeln!(md, "\n{fence}");
        if !record.attachment_paths.is_empty() {
            let _ = writeln!(md, "\n## {}\n", copy.crash_export_attachments_heading);
            for p in &record.attachment_paths {
                let safe_path = sanitize_markdown_inline(&redact_sensitive_text(p));
                let _ = writeln!(md, "- `{safe_path}`");
            }
        }
        write_crash_file_atomic(dest.as_ref(), md.as_bytes())
    }
}

#[derive(Debug)]
pub struct MainThreadWatchdog {
    last_beat_ms: std::sync::atomic::AtomicU64,
    epoch: std::time::Instant,
    hang_threshold_ms: u64,
}

impl MainThreadWatchdog {
    #[must_use]
    pub fn new(hang_threshold: std::time::Duration) -> Self {
        Self {
            last_beat_ms: std::sync::atomic::AtomicU64::new(0),
            epoch: std::time::Instant::now(),
            hang_threshold_ms: hang_threshold.as_millis().min(u64::MAX as u128) as u64,
        }
    }

    pub fn beat(&self) {
        let ms = self.epoch.elapsed().as_millis().min(u64::MAX as u128) as u64;
        self.last_beat_ms
            .store(ms, std::sync::atomic::Ordering::Release);
    }

    #[must_use]
    pub fn stalled_ms(&self) -> u64 {
        let now_ms = self.epoch.elapsed().as_millis().min(u64::MAX as u128) as u64;
        let last = self.last_beat_ms.load(std::sync::atomic::Ordering::Acquire);
        now_ms.saturating_sub(last)
    }

    #[must_use]
    pub fn is_hung(&self) -> bool {
        self.stalled_ms() >= self.hang_threshold_ms
    }
}

pub const DEFAULT_DESKTOP_WATCHDOG_SECS: u64 = 10;

pub const DEFAULT_DEBUGGER_WATCHDOG_SECS: u64 = 15;

struct FixedBufWriter<'a> {
    buf: &'a mut [u8],
    pos: usize,
}

impl<'a> FixedBufWriter<'a> {
    fn new(buf: &'a mut [u8]) -> Self {
        Self { buf, pos: 0 }
    }

    fn written(&self) -> usize {
        self.pos
    }
}

impl core::fmt::Write for FixedBufWriter<'_> {
    fn write_str(&mut self, s: &str) -> core::fmt::Result {
        let mut remaining = self.buf.len().saturating_sub(self.pos);
        if remaining == 0 {
            return Ok(());
        }
        let mut bytes_to_copy = 0usize;
        for ch in s.chars() {
            let len = ch.len_utf8();
            if len > remaining {
                break;
            }
            bytes_to_copy += len;
            remaining -= len;
        }
        if bytes_to_copy > 0 {
            let src = &s.as_bytes()[..bytes_to_copy];
            self.buf[self.pos..self.pos + bytes_to_copy].copy_from_slice(src);
            self.pos += bytes_to_copy;
        }
        Ok(())
    }
}

pub fn write_flight_snapshot_summary_zero_alloc(buf: &mut [u8]) -> usize {
    let snap = capture_flight_snapshot();
    let mut writer = FixedBufWriter::new(buf);
    let _ = writeln!(writer, "flight: {snap}");
    writer.written()
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum CrashPreset {
    DesktopApp,
    SilentTool,
    DebuggerHost,
    BareSurface,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct CrashPresetPolicy {
    pub interactive_dialog: bool,
    pub copy_to_clipboard: bool,
    pub include_full_memory_dump: bool,
    pub native_guard: bool,
    pub watchdog_threshold: Option<Duration>,
}

impl CrashPreset {
    #[must_use]
    pub const fn default_policy(self) -> CrashPresetPolicy {
        match self {
            Self::DesktopApp => CrashPresetPolicy {
                interactive_dialog: true,
                copy_to_clipboard: true,
                include_full_memory_dump: false,
                native_guard: true,
                watchdog_threshold: Some(Duration::from_secs(DEFAULT_DESKTOP_WATCHDOG_SECS)),
            },
            Self::SilentTool | Self::BareSurface => CrashPresetPolicy {
                interactive_dialog: false,
                copy_to_clipboard: false,
                include_full_memory_dump: false,
                native_guard: true,
                watchdog_threshold: None,
            },
            Self::DebuggerHost => CrashPresetPolicy {
                interactive_dialog: true,
                copy_to_clipboard: true,
                include_full_memory_dump: true,
                native_guard: true,
                watchdog_threshold: Some(Duration::from_secs(DEFAULT_DEBUGGER_WATCHDOG_SECS)),
            },
        }
    }
}

pub struct CrashRuntimeBuilder {
    app_name: String,
    app_version: String,
    crash_dir: Option<std::path::PathBuf>,
    preset: CrashPreset,
    file_prefix: Option<String>,
    issue_url: Option<String>,
    interactive_dialog: Option<bool>,
    copy_to_clipboard: Option<bool>,
    include_full_memory_dump: Option<bool>,
    native_guard: Option<bool>,
    watchdog_threshold: Option<Option<Duration>>,
    max_records: usize,
    external_providers: Vec<Arc<dyn ExternalCrashProvider>>,
    on_panic: Option<CrashReportCallback>,
    on_runtime_fault: Option<RuntimeFaultCallback>,
    on_fatal_crash: Option<CrashNotifyFn>,
}

impl std::fmt::Debug for CrashRuntimeBuilder {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CrashRuntimeBuilder")
            .field("app_name", &self.app_name)
            .field("app_version", &self.app_version)
            .field("crash_dir", &self.crash_dir)
            .field("preset", &self.preset)
            .field("file_prefix", &self.file_prefix)
            .field("issue_url", &self.issue_url)
            .field("max_records", &self.max_records)
            .field("external_providers", &self.external_providers.len())
            .finish()
    }
}

impl CrashRuntimeBuilder {
    fn new(app_name: impl Into<String>, crash_dir: Option<std::path::PathBuf>) -> Self {
        Self {
            app_name: app_name.into(),
            app_version: env!("CARGO_PKG_VERSION").to_owned(),
            crash_dir,
            preset: CrashPreset::DesktopApp,
            file_prefix: None,
            issue_url: None,
            interactive_dialog: None,
            copy_to_clipboard: None,
            include_full_memory_dump: None,
            native_guard: None,
            watchdog_threshold: None,
            max_records: 64,
            external_providers: Vec::new(),
            on_panic: None,
            on_runtime_fault: None,
            on_fatal_crash: None,
        }
    }

    #[must_use]
    pub fn app_version(mut self, version: impl Into<String>) -> Self {
        self.app_version = version.into();
        self
    }

    #[must_use]
    pub fn preset(mut self, preset: CrashPreset) -> Self {
        self.preset = preset;
        self
    }

    #[must_use]
    pub fn file_prefix(mut self, prefix: impl Into<String>) -> Self {
        self.file_prefix = Some(prefix.into());
        self
    }

    #[must_use]
    pub fn issue_url(mut self, url: impl Into<String>) -> Self {
        self.issue_url = Some(url.into());
        self
    }

    #[must_use]
    pub fn interactive_dialog(mut self, enabled: bool) -> Self {
        self.interactive_dialog = Some(enabled);
        self
    }

    #[must_use]
    pub fn copy_to_clipboard(mut self, enabled: bool) -> Self {
        self.copy_to_clipboard = Some(enabled);
        self
    }

    #[must_use]
    pub fn include_full_memory_dump(mut self, enabled: bool) -> Self {
        self.include_full_memory_dump = Some(enabled);
        self
    }

    #[must_use]
    pub fn native_guard(mut self, enabled: bool) -> Self {
        self.native_guard = Some(enabled);
        self
    }

    #[must_use]
    pub fn watchdog_threshold(mut self, threshold: Duration) -> Self {
        self.watchdog_threshold = Some(Some(threshold));
        self
    }

    #[must_use]
    pub fn disable_watchdog(mut self) -> Self {
        self.watchdog_threshold = Some(None);
        self
    }

    #[must_use]
    pub fn max_records(mut self, max_records: usize) -> Self {
        self.max_records = max_records.max(1);
        self
    }

    #[must_use]
    pub fn external_provider(mut self, provider: Arc<dyn ExternalCrashProvider>) -> Self {
        self.external_providers.push(provider);
        self
    }

    #[must_use]
    pub fn on_panic(mut self, callback: CrashReportCallback) -> Self {
        self.on_panic = Some(callback);
        self
    }

    #[must_use]
    pub fn on_runtime_fault(mut self, callback: RuntimeFaultCallback) -> Self {
        self.on_runtime_fault = Some(callback);
        self
    }

    #[must_use]
    pub fn on_fatal_crash(mut self, callback: CrashNotifyFn) -> Self {
        self.on_fatal_crash = Some(callback);
        self
    }

    #[must_use]
    pub fn resolve_policy(&self) -> CrashPresetPolicy {
        let defaults = self.preset.default_policy();
        CrashPresetPolicy {
            interactive_dialog: self
                .interactive_dialog
                .unwrap_or(defaults.interactive_dialog),
            copy_to_clipboard: self.copy_to_clipboard.unwrap_or(defaults.copy_to_clipboard),
            include_full_memory_dump: self
                .include_full_memory_dump
                .unwrap_or(defaults.include_full_memory_dump),
            native_guard: self.native_guard.unwrap_or(defaults.native_guard),
            watchdog_threshold: self
                .watchdog_threshold
                .unwrap_or(defaults.watchdog_threshold),
        }
    }

    #[must_use]
    pub fn install(self) -> CrashRuntime {
        let policy = self.resolve_policy();
        let interactive_dialog = policy.interactive_dialog;
        let copy_to_clipboard = policy.copy_to_clipboard;
        let include_full_memory_dump = policy.include_full_memory_dump;
        let enable_native_guard = policy.native_guard;
        let watchdog_duration = policy.watchdog_threshold;

        let store = self
            .crash_dir
            .as_ref()
            .map(|dir| CrashRecordStore::new(dir).with_max_records(self.max_records));

        install_ffi_panic_flight_observer();
        set_crash_diagnostic_writer(Some(write_flight_snapshot_summary_zero_alloc));

        let mut panic_cfg = CrashReportConfig::new(&self.app_name, &self.app_version)
            .with_interactive_dialog(interactive_dialog)
            .with_copy_to_clipboard(copy_to_clipboard);
        if let Some(ref url) = self.issue_url {
            panic_cfg = panic_cfg.with_issue_url(url.clone());
        }
        let panic_store = store.clone();
        let user_on_panic = self.on_panic;
        if panic_store.is_some() || user_on_panic.is_some() {
            panic_cfg = panic_cfg.with_on_report(Arc::new(move |report| {
                if let Some(ref s) = panic_store {
                    let record = CrashRecord {
                        id: format!(
                            "panic-{}-{}",
                            report.timestamp_unix_secs,
                            std::process::id()
                        ),
                        timestamp_unix_secs: report.timestamp_unix_secs,
                        app_name: report.app_name.clone(),
                        app_version: report.app_version.clone(),
                        source: CrashSource::Panic,
                        summary: format!("{}: {}", report.location, report.message),
                        detail: report.to_markdown(),
                        attachment_paths: Vec::new(),
                        silent: !interactive_dialog,
                    };
                    let _ = s.append(record);
                }
                if let Some(ref cb) = user_on_panic {
                    cb(report);
                }
            }));
        }
        install_panic_hook(panic_cfg);

        let mut fault_cfg = RuntimeFaultConfig::new(&self.app_name, &self.app_version)
            .with_interactive_dialog(interactive_dialog)
            .with_copy_to_clipboard(copy_to_clipboard);
        if let Some(ref url) = self.issue_url {
            fault_cfg = fault_cfg.with_issue_url(url.clone());
        }
        let fault_store = store.clone();
        let user_on_fault = self.on_runtime_fault;
        if fault_store.is_some() || user_on_fault.is_some() {
            fault_cfg = fault_cfg.with_on_fault(Arc::new(move |report| {
                if let Some(ref s) = fault_store {
                    let record = CrashRecord {
                        id: format!(
                            "fault-{}-{}-{}",
                            report.fault_kind.label(),
                            report.timestamp_unix_secs,
                            std::process::id()
                        ),
                        timestamp_unix_secs: report.timestamp_unix_secs,
                        app_name: report.app_name.clone(),
                        app_version: report.app_version.clone(),
                        source: CrashSource::RuntimeFault,
                        summary: format!("{}: {}", report.fault_kind.label(), report.summary),
                        detail: report.to_markdown(),
                        attachment_paths: Vec::new(),
                        silent: !interactive_dialog,
                    };
                    let _ = s.append(record);
                }
                if let Some(ref cb) = user_on_fault {
                    cb(report);
                }
            }));
        }
        install_runtime_fault_handler(fault_cfg);

        let guard_status = if enable_native_guard {
            let prefix = self.file_prefix.unwrap_or(self.app_name);
            let guard_cfg = CrashGuardConfig {
                dump_dir: self.crash_dir,
                file_prefix: prefix,
                include_full_memory: include_full_memory_dump,
                on_fatal_crash: self.on_fatal_crash,
                ..CrashGuardConfig::default()
            };
            install_crash_guard(guard_cfg)
        } else {
            crash_guard_status()
        };

        let watchdog = watchdog_duration.map(|d| Arc::new(MainThreadWatchdog::new(d)));

        CrashRuntime {
            preset: self.preset,
            policy,
            guard_status,
            store,
            watchdog,
            external_providers: self.external_providers,
        }
    }
}

pub struct CrashRuntime {
    preset: CrashPreset,
    policy: CrashPresetPolicy,
    guard_status: CrashGuardStatus,
    store: Option<CrashRecordStore>,
    watchdog: Option<Arc<MainThreadWatchdog>>,
    external_providers: Vec<Arc<dyn ExternalCrashProvider>>,
}

impl std::fmt::Debug for CrashRuntime {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CrashRuntime")
            .field("preset", &self.preset)
            .field("policy", &self.policy)
            .field("guard_status", &self.guard_status)
            .field("has_store", &self.store.is_some())
            .field("has_watchdog", &self.watchdog.is_some())
            .field("external_providers", &self.external_providers.len())
            .finish()
    }
}

impl CrashRuntime {
    #[must_use]
    pub fn builder(
        app_name: impl Into<String>,
        crash_dir: impl Into<std::path::PathBuf>,
    ) -> CrashRuntimeBuilder {
        CrashRuntimeBuilder::new(app_name, Some(crash_dir.into()))
    }

    #[must_use]
    pub fn memory_only(app_name: impl Into<String>) -> CrashRuntimeBuilder {
        CrashRuntimeBuilder::new(app_name, None)
    }

    #[must_use]
    pub const fn preset(&self) -> CrashPreset {
        self.preset
    }

    #[must_use]
    pub const fn policy(&self) -> CrashPresetPolicy {
        self.policy
    }

    #[must_use]
    pub const fn guard_status(&self) -> CrashGuardStatus {
        self.guard_status
    }

    #[must_use]
    pub const fn store(&self) -> Option<&CrashRecordStore> {
        self.store.as_ref()
    }

    #[must_use]
    pub const fn watchdog(&self) -> Option<&Arc<MainThreadWatchdog>> {
        self.watchdog.as_ref()
    }

    pub fn beat_watchdog(&self) {
        if let Some(ref wd) = self.watchdog {
            wd.beat();
        }
    }

    #[must_use]
    pub fn is_main_thread_hung(&self) -> bool {
        self.watchdog.as_ref().is_some_and(|wd| wd.is_hung())
    }

    #[must_use]
    pub fn load_all_records(&self) -> Vec<CrashRecord> {
        if let Some(ref store) = self.store {
            let refs: Vec<&dyn ExternalCrashProvider> =
                self.external_providers.iter().map(Arc::as_ref).collect();
            return store.load_merged(&refs);
        }
        let mut all = Vec::new();
        for provider in &self.external_providers {
            all.extend(provider.load_records());
        }
        all.sort_by_key(|a| std::cmp::Reverse(a.timestamp_unix_secs));
        all
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn breadcrumb_ring_caps_at_capacity_and_evicts_oldest() {
        let mut ring = CrashBreadcrumbRing::with_capacity(3);
        for frame in 1..=5 {
            ring.push(CrashBreadcrumb {
                frame,
                phase: "view",
                detail: format!("step={frame}"),
            });
        }
        let snap = ring.snapshot();
        assert_eq!(snap.len(), 3);
        assert_eq!(snap[0].frame, 3);
        assert_eq!(snap[1].frame, 4);
        assert_eq!(snap[2].frame, 5);
    }

    #[test]
    fn panic_report_markdown_contains_all_structured_sections() {
        let report = PanicReport {
            app_name: "unbound-showcase".to_string(),
            app_version: "0.1.0".to_string(),
            framework_version: "0.1.0".to_string(),
            os: "windows".to_string(),
            arch: "x86_64".to_string(),
            thread_name: "main".to_string(),
            location: "apps/showcase/src/layout_tree.rs:970:24".to_string(),
            message: "invalid NodeId".to_string(),
            timestamp_unix_secs: 1_700_000_000,
            runtime: RuntimeMetadata {
                gpu_backend: Some("Vulkan".to_string()),
                gpu_adapter: Some("Test GPU".to_string()),
                extra: Some("mode=gallery".to_string()),
            },
            breadcrumbs: vec![CrashBreadcrumb {
                frame: 42,
                phase: "layout",
                detail: "nodes=128".to_string(),
            }],
            backtrace: "0: test_frame\n1: main".to_string(),
            issue_url: Some("https://github.com/unbound-ui/unbound-ui/issues/new".to_string()),
        };

        let md = report.to_markdown();
        assert!(md.contains("# Crash Diagnostic Report"));
        assert!(md.contains("unbound-showcase (0.1.0)"));
        assert!(md.contains("`apps/showcase/src/layout_tree.rs:970:24`"));
        assert!(md.contains("GPU Backend**: Vulkan"));
        assert!(md.contains("GPU Adapter**: Test GPU"));
        assert!(md.contains("frame=42 phase=layout nodes=128"));
        assert!(md.contains("## Backtrace"));
        assert!(md.contains("0: test_frame"));
        assert!(md.contains("https://github.com/unbound-ui/unbound-ui/issues/new"));
    }

    #[test]
    fn dialog_summary_truncates_overlong_messages() {
        let long_msg = "x".repeat(MAX_DIALOG_MESSAGE_CHARS + 50);
        let report = PanicReport {
            app_name: "demo".to_string(),
            app_version: "1.0.0".to_string(),
            framework_version: "0.1.0".to_string(),
            os: "windows".to_string(),
            arch: "x86_64".to_string(),
            thread_name: "main".to_string(),
            location: "src/main.rs:10:5".to_string(),
            message: long_msg,
            timestamp_unix_secs: 0,
            runtime: RuntimeMetadata::default(),
            breadcrumbs: Vec::new(),
            backtrace: String::new(),
            issue_url: None,
        };
        let summary = report.dialog_summary();
        assert!(summary.contains("src/main.rs:10:5"));
        assert!(summary.contains("..."));
    }

    #[test]
    fn dialog_guard_disables_native_popup_when_headless_or_disabled() {
        assert!(should_show_dialog(true, false));
        assert!(!should_show_dialog(false, false));
        assert!(!should_show_dialog(true, true));
        assert!(!should_show_dialog(false, true));
    }

    #[test]
    fn reentrancy_guard_blocks_nested_entry_and_restores_on_drop() {
        let flag = AtomicBool::new(false);
        assert!(
            flag.compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
                .is_ok()
        );
        {
            let _guard = ReentrancyReset(&flag);
            assert!(
                flag.compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
                    .is_err()
            );
        }
        assert!(!flag.load(Ordering::SeqCst));
    }

    #[test]
    fn runtime_fault_report_markdown_contains_structured_sections() {
        let report = RuntimeFaultReport {
            app_name: "unbound-showcase".to_string(),
            app_version: "0.1.0".to_string(),
            framework_version: "0.1.0".to_string(),
            os: "windows".to_string(),
            arch: "x86_64".to_string(),
            thread_name: "main".to_string(),
            fault_kind: RuntimeFaultKind::GpuDeviceLostCircuitBreaker {
                consecutive_failures: 3,
            },
            summary: "Shared GPU device lost 3 times in a row".to_string(),
            detail: "VK_ERROR_DEVICE_LOST".to_string(),
            timestamp_unix_secs: 1_700_000_000,
            runtime: RuntimeMetadata {
                gpu_backend: Some("Vulkan".to_string()),
                gpu_adapter: Some("Test GPU".to_string()),
                extra: None,
            },
            breadcrumbs: vec![CrashBreadcrumb {
                frame: 99,
                phase: "gpu_recovery",
                detail: "multi_window_device_lost".to_string(),
            }],
            issue_url: Some("https://github.com/unbound-ui/unbound-ui/issues/new".to_string()),
        };

        let md = report.to_markdown();
        assert!(md.contains("# Runtime Fault Diagnostic Report"));
        assert!(md.contains("`GpuDeviceLostCircuitBreaker`"));
        assert!(md.contains("VK_ERROR_DEVICE_LOST"));
        assert!(md.contains("multi_window_device_lost"));
    }

    #[test]
    fn gpu_recovery_breaker_trips_at_threshold_and_requires_sustained_healthy_frames() {
        let mut breaker =
            GpuRecoveryBreaker::new(3, Duration::from_secs(15)).with_healthy_frames_to_reset(4);
        let t0 = Instant::now();
        assert!(!breaker.record_failure(t0));
        assert_eq!(breaker.consecutive_failures(), 1);
        breaker.record_healthy_frame();
        breaker.record_healthy_frame();
        assert_eq!(breaker.consecutive_failures(), 1);

        assert!(!breaker.record_failure(t0 + Duration::from_secs(1)));
        assert_eq!(breaker.consecutive_failures(), 2);
        breaker.record_healthy_frame();
        assert_eq!(breaker.consecutive_failures(), 2);

        assert!(breaker.record_failure(t0 + Duration::from_secs(2)));
        assert_eq!(breaker.consecutive_failures(), 3);

        for _ in 0..3 {
            breaker.record_healthy_frame();
            assert_eq!(breaker.consecutive_failures(), 3);
        }
        breaker.record_healthy_frame();
        assert_eq!(breaker.consecutive_failures(), 0);
        assert!(!breaker.record_failure(t0 + Duration::from_secs(3)));
    }

    #[test]
    fn view_panic_fault_kind_reports_expected_label() {
        let kind = RuntimeFaultKind::ViewPanic {
            boundary_key: 0xDEAD_BEEF,
        };
        assert_eq!(kind.label(), "ViewPanic");
    }

    #[test]
    fn build_gpu_runtime_metadata_populates_backend_adapter_and_rtss_flag() {
        let meta = build_gpu_runtime_metadata("Vulkan", "NVIDIA GeForce RTX 5070", true);
        assert_eq!(meta.gpu_backend.as_deref(), Some("Vulkan"));
        assert_eq!(meta.gpu_adapter.as_deref(), Some("NVIDIA GeForce RTX 5070"));
        assert_eq!(meta.extra.as_deref(), Some("rtss_layer_loaded=true"));

        let report = RuntimeFaultReport {
            app_name: "unbound-showcase".to_string(),
            app_version: "0.1.0".to_string(),
            framework_version: "0.1.0".to_string(),
            os: "windows".to_string(),
            arch: "x86_64".to_string(),
            thread_name: "main".to_string(),
            fault_kind: RuntimeFaultKind::GpuDeviceLostCircuitBreaker {
                consecutive_failures: 1,
            },
            summary: "RTSS conflict".to_string(),
            detail: "VK_ERROR_DEVICE_LOST".to_string(),
            timestamp_unix_secs: 1_700_000_000,
            runtime: meta,
            breadcrumbs: Vec::new(),
            issue_url: None,
        };
        let md = report.to_markdown();
        assert!(md.contains("- **GPU Backend**: Vulkan"));
        assert!(md.contains("- **GPU Adapter**: NVIDIA GeForce RTX 5070"));
        assert!(md.contains("- **Mode**: rtss_layer_loaded=true"));
        assert!(!md.contains("- **GPU Backend**: unknown"));
        assert!(!md.contains("- **GPU Adapter**: unknown"));

        let clean = build_gpu_runtime_metadata("Vulkan", "AMD Radeon RX 7900", false);
        assert_eq!(clean.extra.as_deref(), Some("rtss_layer_loaded=false"));
    }

    #[test]
    fn exit_classification_distinguishes_external_kill_from_confirmed_crash() {
        assert_eq!(
            classify_exit(Some(0), false, false),
            ExitClassification::NormalExit
        );
        assert_eq!(
            classify_exit(Some(STATUS_CONTROL_C_EXIT), false, false),
            ExitClassification::ExternalOrUnknownAbruptExit
        );
        assert_eq!(
            classify_exit(Some(1), false, false),
            ExitClassification::ExternalOrUnknownAbruptExit
        );
        assert_eq!(
            classify_exit(Some(1), false, true),
            ExitClassification::ConfirmedCrash
        );
    }

    #[test]
    fn crash_record_store_persists_merges_and_exports() {
        struct DummyProvider;
        impl ExternalCrashProvider for DummyProvider {
            fn provider_name(&self) -> &str {
                "crd-dll"
            }
            fn load_records(&self) -> Vec<CrashRecord> {
                vec![CrashRecord {
                    id: "ext-1".to_owned(),
                    timestamp_unix_secs: 200,
                    app_name: "CRD".to_owned(),
                    app_version: "1.0.0".to_owned(),
                    source: CrashSource::External {
                        provider: "crd-dll".to_owned(),
                    },
                    summary: "DLL UEF".to_owned(),
                    detail: "access violation".to_owned(),
                    attachment_paths: vec!["a.dmp".to_owned()],
                    silent: true,
                }]
            }
        }

        let dir =
            std::env::temp_dir().join(format!("unbound_crash_store_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let store = CrashRecordStore::new(&dir);
        let local_rec = CrashRecord {
            id: "local-1".to_owned(),
            timestamp_unix_secs: 100,
            app_name: "Dunting".to_owned(),
            app_version: "0.9.0".to_owned(),
            source: CrashSource::Panic,
            summary: "Panic in worker".to_owned(),
            detail: "stack".to_owned(),
            attachment_paths: Vec::new(),
            silent: true,
        };
        store.append(local_rec.clone()).expect("append");
        let provider = DummyProvider;
        let merged = store.load_merged(&[&provider]);
        assert_eq!(merged.len(), 2);
        assert_eq!(merged[0].id, "ext-1");
        assert_eq!(merged[1].id, "local-1");

        let export_path = dir.join("export.md");
        CrashRecordStore::export_record_markdown(&local_rec, &export_path).expect("export");
        let content = std::fs::read_to_string(&export_path).expect("read");
        assert!(content.contains("Panic in worker"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn watchdog_heartbeat_is_zero_lock_and_tracks_stall() {
        let wd = MainThreadWatchdog::new(std::time::Duration::from_millis(50));
        wd.beat();
        assert!(!wd.is_hung());
    }

    #[test]
    fn crash_export_redacts_secrets_home_paths_and_neutralizes_markdown_fences() {
        let dir = std::env::temp_dir().join(format!("unbound-crash-redact-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let dest = dir.join("export.md");
        let record = CrashRecord {
            id: "rec-1".to_owned(),
            timestamp_unix_secs: 1_700_000_000,
            app_name: "demo".to_owned(),
            app_version: "1.0.0".to_owned(),
            source: CrashSource::RuntimeFault,
            summary: "panic\n# injected".to_owned(),
            detail: "Authorization: secret123 Bearer tok_abc ghp_1234567890abcdef api_key=mysecret\npath=/home/alice/work\n```injected\nend".to_owned(),
            attachment_paths: vec!["/Users/bob/secret.log".to_owned()],
            silent: false,
        };
        CrashRecordStore::export_record_markdown(&record, &dest).expect("export succeeds");
        let content = std::fs::read_to_string(&dest).expect("read exported md");
        assert!(!content.contains("secret123"));
        assert!(!content.contains("tok_abc"));
        assert!(!content.contains("ghp_1234567890abcdef"));
        assert!(!content.contains("mysecret"));
        assert!(!content.contains("/home/alice/"));
        assert!(!content.contains("/Users/bob/"));
        assert!(content.contains("/home/<user>/work"));
        assert!(content.contains("/Users/<user>/secret.log"));
        assert!(content.contains("````text"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn crash_store_and_export_reject_symlinks() {
        use std::os::unix::fs::symlink;

        let dir =
            std::env::temp_dir().join(format!("unbound-crash-symlink-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create dir");
        let victim = dir.join("victim.txt");
        std::fs::write(&victim, b"safe").expect("write victim");
        let link = dir.join("export.md");
        symlink(&victim, &link).expect("create symlink");

        let record = CrashRecord {
            id: "rec-2".to_owned(),
            timestamp_unix_secs: 1_700_000_001,
            app_name: "demo".to_owned(),
            app_version: "1.0.0".to_owned(),
            source: CrashSource::RuntimeFault,
            summary: "test".to_owned(),
            detail: "detail".to_owned(),
            attachment_paths: Vec::new(),
            silent: false,
        };
        assert!(CrashRecordStore::export_record_markdown(&record, &link).is_err());
        assert_eq!(std::fs::read(&victim).expect("victim intact"), b"safe");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn crash_export_markdown_localizes_headings_via_typed_catalog() {
        let dir = std::env::temp_dir().join(format!("unbound-crash-i18n-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let record = CrashRecord {
            id: "rec-i18n".to_owned(),
            timestamp_unix_secs: 1_700_000_002,
            app_name: "demo".to_owned(),
            app_version: "1.0.0".to_owned(),
            source: CrashSource::RuntimeFault,
            summary: "panic summary".to_owned(),
            detail: "stack frame".to_owned(),
            attachment_paths: vec!["/tmp/a.log".to_owned()],
            silent: false,
        };

        {
            let _guard = crate::i18n::test_support::GlobalLocaleGuard::with_locale(
                unbound_i18n::Locale::EnUs,
            );
            let en_path = dir.join("en.md");
            CrashRecordStore::export_record_markdown(&record, &en_path).expect("export en");
            let en = std::fs::read_to_string(&en_path).expect("read en");
            let copy = crate::i18n::AppDialogStrings::for_locale(unbound_i18n::Locale::EnUs);
            assert!(en.contains(&copy.fmt_crash_export_title("panic summary")));
            assert!(en.contains(copy.crash_export_details_heading));
            assert!(en.contains(copy.crash_export_attachments_heading));
        }

        {
            let _guard = crate::i18n::test_support::GlobalLocaleGuard::with_locale(
                unbound_i18n::Locale::ZhCn,
            );
            let zh_path = dir.join("zh.md");
            CrashRecordStore::export_record_markdown(&record, &zh_path).expect("export zh");
            let zh = std::fs::read_to_string(&zh_path).expect("read zh");
            let copy = crate::i18n::AppDialogStrings::for_locale(unbound_i18n::Locale::ZhCn);
            assert!(zh.contains(&copy.fmt_crash_export_title("panic summary")));
            assert!(zh.contains(copy.crash_export_details_heading));
            assert!(zh.contains(copy.crash_export_attachments_heading));
        }

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn flight_snapshot_summary_zero_alloc_writes_structured_line() {
        let mut buf = [0u8; 512];
        let written = write_flight_snapshot_summary_zero_alloc(&mut buf);
        assert!(written > 0);
        let text = std::str::from_utf8(&buf[..written]).expect("valid utf8 summary");
        assert!(text.starts_with("flight: "));
        assert!(text.contains("frame="));

        let mut tiny = [0u8; 12];
        let tiny_written = write_flight_snapshot_summary_zero_alloc(&mut tiny);
        assert!(tiny_written <= tiny.len());
        assert!(std::str::from_utf8(&tiny[..tiny_written]).is_ok());
    }

    #[test]
    fn crash_runtime_memory_only_and_presets_work_without_disk_io() {
        struct MockExternalProvider;
        impl ExternalCrashProvider for MockExternalProvider {
            fn provider_name(&self) -> &str {
                "mock-ext"
            }

            fn load_records(&self) -> Vec<CrashRecord> {
                vec![CrashRecord {
                    id: "mock-ext-1".to_owned(),
                    timestamp_unix_secs: 42,
                    app_name: "MockHost".to_owned(),
                    app_version: "1.0.0".to_owned(),
                    source: CrashSource::External {
                        provider: "mock-ext".to_owned(),
                    },
                    summary: "external record".to_owned(),
                    detail: "details".to_owned(),
                    attachment_paths: Vec::new(),
                    silent: true,
                }]
            }
        }

        let silent_rt = CrashRuntime::memory_only("test-silent")
            .preset(CrashPreset::SilentTool)
            .native_guard(false)
            .external_provider(Arc::new(MockExternalProvider))
            .install();
        assert_eq!(silent_rt.preset(), CrashPreset::SilentTool);
        assert!(silent_rt.store().is_none());
        assert!(silent_rt.watchdog().is_none());
        assert!(!silent_rt.is_main_thread_hung());
        silent_rt.beat_watchdog();
        let records = silent_rt.load_all_records();
        assert_eq!(records.len(), 1);
        assert_eq!(records[0].id, "mock-ext-1");

        let desktop_rt = CrashRuntime::memory_only("test-desktop")
            .preset(CrashPreset::DesktopApp)
            .native_guard(false)
            .install();
        assert_eq!(desktop_rt.preset(), CrashPreset::DesktopApp);
        assert!(desktop_rt.watchdog().is_some());
        desktop_rt.beat_watchdog();
        assert!(!desktop_rt.is_main_thread_hung());

        let debugger_rt = CrashRuntime::memory_only("test-debugger")
            .preset(CrashPreset::DebuggerHost)
            .native_guard(false)
            .disable_watchdog()
            .install();
        assert_eq!(debugger_rt.preset(), CrashPreset::DebuggerHost);
        assert!(debugger_rt.watchdog().is_none());
    }

    #[test]
    fn crash_preset_bare_surface_policy_and_memory_only_runtime() {
        let bare_defaults = CrashPreset::BareSurface.default_policy();
        assert!(!bare_defaults.interactive_dialog);
        assert!(!bare_defaults.copy_to_clipboard);
        assert!(!bare_defaults.include_full_memory_dump);
        assert!(bare_defaults.native_guard);
        assert!(bare_defaults.watchdog_threshold.is_none());

        let builder =
            CrashRuntime::memory_only("test-bare-surface").preset(CrashPreset::BareSurface);
        assert_eq!(builder.resolve_policy(), bare_defaults);

        let bare_rt = builder.native_guard(false).install();
        assert_eq!(bare_rt.preset(), CrashPreset::BareSurface);
        assert_eq!(
            bare_rt.policy(),
            CrashPresetPolicy {
                native_guard: false,
                ..bare_defaults
            }
        );
        assert!(bare_rt.store().is_none());
        assert!(bare_rt.watchdog().is_none());
        assert!(!bare_rt.is_main_thread_hung());
        bare_rt.beat_watchdog();

        let mut summary_buf = [0u8; 256];
        let written = write_flight_snapshot_summary_zero_alloc(&mut summary_buf);
        assert!(written > 0);
        let summary = std::str::from_utf8(&summary_buf[..written]).expect("valid utf8 summary");
        assert!(summary.starts_with("flight: "));

        let custom_watchdog = Duration::from_secs(30);
        let overridden_rt = CrashRuntime::memory_only("test-bare-surface-override")
            .preset(CrashPreset::BareSurface)
            .native_guard(false)
            .watchdog_threshold(custom_watchdog)
            .install();
        assert_eq!(overridden_rt.preset(), CrashPreset::BareSurface);
        assert_eq!(
            overridden_rt.policy().watchdog_threshold,
            Some(custom_watchdog)
        );
        assert!(overridden_rt.watchdog().is_some());

        assert_eq!(
            CrashPreset::DesktopApp.default_policy(),
            CrashPresetPolicy {
                interactive_dialog: true,
                copy_to_clipboard: true,
                include_full_memory_dump: false,
                native_guard: true,
                watchdog_threshold: Some(Duration::from_secs(DEFAULT_DESKTOP_WATCHDOG_SECS)),
            }
        );
        assert_eq!(
            CrashPreset::SilentTool.default_policy(),
            CrashPresetPolicy {
                interactive_dialog: false,
                copy_to_clipboard: false,
                include_full_memory_dump: false,
                native_guard: true,
                watchdog_threshold: None,
            }
        );
        assert_eq!(
            CrashPreset::DebuggerHost.default_policy(),
            CrashPresetPolicy {
                interactive_dialog: true,
                copy_to_clipboard: true,
                include_full_memory_dump: true,
                native_guard: true,
                watchdog_threshold: Some(Duration::from_secs(DEFAULT_DEBUGGER_WATCHDOG_SECS)),
            }
        );
    }
}
