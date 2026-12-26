use std::fmt;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use unbound_gpu::capture::{
    CAPTURE_STORE_MAX_BYTES, CaptureMode, DualLayerEpoch, FrameCaptureResult,
    GpuMetricAvailability, RenderFrameCapture,
};
use unbound_gpu::device::Gpu;

pub const MAX_CAPTURES: usize = 4;

pub const MAX_BYTES: u64 = CAPTURE_STORE_MAX_BYTES;

pub const DEFAULT_TTL_SECS: u64 = 300;

pub const MAX_CAPTURE_TIMEOUT_MS: u64 = 5_000;

pub const DEFAULT_CAPTURE_TIMEOUT_MS: u64 = 3_000;

pub const READBACK_POLL_INTERVAL_MS: u64 = 6;

static NEXT_CAPTURE_ID: AtomicU64 = AtomicU64::new(1);

#[must_use]
pub fn allocate_capture_id() -> u64 {
    NEXT_CAPTURE_ID.fetch_add(1, Ordering::Relaxed)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RenderCaptureError {
    WindowNotRenderable {
        reason: String,
    },
    CaptureExpired {
        capture_id: u64,
        active_capture_ids: Vec<u64>,
    },
    CaptureWindowMismatch {
        capture_id: u64,
        expected_window: String,
        actual_window: String,
    },
    CaptureAbortedResize,
    CaptureAbortedDeviceLost,
    CaptureTimeout {
        timeout_ms: u64,
    },
    IncludeDevtoolsForbidden,
    InvalidExportPath {
        reason: String,
    },
    Io {
        detail: String,
    },
}

impl RenderCaptureError {
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::WindowNotRenderable { .. } => "WINDOW_NOT_RENDERABLE",
            Self::CaptureExpired { .. } => "CAPTURE_EXPIRED",
            Self::CaptureWindowMismatch { .. } => "CAPTURE_WINDOW_MISMATCH",
            Self::CaptureAbortedResize => "CAPTURE_ABORTED_RESIZE",
            Self::CaptureAbortedDeviceLost => "CAPTURE_ABORTED_DEVICE_LOST",
            Self::CaptureTimeout { .. } => "CAPTURE_TIMEOUT",
            Self::IncludeDevtoolsForbidden => "INCLUDE_DEVTOOLS_FORBIDDEN",
            Self::InvalidExportPath { .. } => "INVALID_EXPORT_PATH",
            Self::Io { .. } => "CAPTURE_IO_ERROR",
        }
    }
}

impl fmt::Display for RenderCaptureError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::WindowNotRenderable { reason } => {
                write!(f, "WINDOW_NOT_RENDERABLE: {reason}")
            }
            Self::CaptureExpired {
                capture_id,
                active_capture_ids,
            } => {
                write!(
                    f,
                    "CAPTURE_EXPIRED: capture_id={capture_id} is no longer available (active={active_capture_ids:?})"
                )
            }
            Self::CaptureWindowMismatch {
                capture_id,
                expected_window,
                actual_window,
            } => {
                write!(
                    f,
                    "CAPTURE_WINDOW_MISMATCH: capture_id={capture_id} belongs to window {expected_window}, not {actual_window}"
                )
            }
            Self::CaptureAbortedResize => {
                f.write_str("CAPTURE_ABORTED_RESIZE: capture aborted due to surface resize")
            }
            Self::CaptureAbortedDeviceLost => {
                f.write_str("CAPTURE_ABORTED_DEVICE_LOST: capture aborted due to device lost or window closed")
            }
            Self::CaptureTimeout { timeout_ms } => {
                write!(f, "CAPTURE_TIMEOUT: capture timed out after {timeout_ms}ms")
            }
            Self::IncludeDevtoolsForbidden => {
                f.write_str("INCLUDE_DEVTOOLS_FORBIDDEN: includeDevtools requires debug build or test_injectors_enabled")
            }
            Self::InvalidExportPath { reason } => {
                write!(f, "INVALID_EXPORT_PATH: {reason}")
            }
            Self::Io { detail } => {
                write!(f, "CAPTURE_IO_ERROR: {detail}")
            }
        }
    }
}

impl std::error::Error for RenderCaptureError {}

#[must_use]
pub const fn is_include_devtools_allowed(test_injectors_enabled: bool) -> bool {
    cfg!(debug_assertions) || test_injectors_enabled
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct WindowRenderability {
    pub minimized: bool,
    pub physical_extent: (u32, u32),
    pub suspended: bool,
    pub offscreen: bool,
}

impl WindowRenderability {
    #[must_use]
    pub const fn renderable(width: u32, height: u32) -> Self {
        Self {
            minimized: false,
            physical_extent: (width, height),
            suspended: false,
            offscreen: false,
        }
    }

    pub fn check_renderable(&self) -> Result<(), RenderCaptureError> {
        if self.offscreen {
            return Ok(());
        }
        if self.minimized {
            return Err(RenderCaptureError::WindowNotRenderable {
                reason: "window is minimized".to_owned(),
            });
        }
        if self.physical_extent.0 == 0 || self.physical_extent.1 == 0 {
            return Err(RenderCaptureError::WindowNotRenderable {
                reason: format!(
                    "window physical extent is {}x{}",
                    self.physical_extent.0, self.physical_extent.1
                ),
            });
        }
        if self.suspended {
            return Err(RenderCaptureError::WindowNotRenderable {
                reason: "window is suspended".to_owned(),
            });
        }
        Ok(())
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct RenderCaptureRequest {
    pub mode: CaptureMode,
    pub include_devtools: bool,
    pub timeout_ms: u64,
}

impl Default for RenderCaptureRequest {
    fn default() -> Self {
        Self {
            mode: CaptureMode::Inspect,
            include_devtools: false,
            timeout_ms: DEFAULT_CAPTURE_TIMEOUT_MS,
        }
    }
}

impl RenderCaptureRequest {
    #[must_use]
    pub const fn normalized_mode(self) -> CaptureMode {
        match self.mode {
            CaptureMode::Off | CaptureMode::TimingOnly => CaptureMode::TimingOnly,
            CaptureMode::Inspect => CaptureMode::Inspect,
        }
    }

    #[must_use]
    pub const fn effective_timeout_ms(self) -> u64 {
        let raw = if self.timeout_ms == 0 {
            DEFAULT_CAPTURE_TIMEOUT_MS
        } else {
            self.timeout_ms
        };
        if raw > MAX_CAPTURE_TIMEOUT_MS {
            MAX_CAPTURE_TIMEOUT_MS
        } else {
            raw
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct CaptureArmOutcome {
    pub needs_redraw: bool,
    pub coalesced: bool,
    pub upgraded_to_inspect: bool,
    pub effective_mode: CaptureMode,
    pub effective_timeout_ms: u64,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct ActiveCapturePlan {
    pub mode: CaptureMode,
    pub include_devtools: bool,
    pub epoch: DualLayerEpoch,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum CaptureStatePhase {
    Idle,
    Armed,
    Capturing,
    WaitingReadback,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CaptureEntrySummary {
    pub capture_id: u64,
    pub mode: CaptureMode,
    pub frame_index: u64,
    pub viewport_extent: (u32, u32),
    pub gpu_timing_availability: GpuMetricAvailability,
    pub rt_snapshot_bytes: u64,
    pub event_count: usize,
    pub pinned: bool,
    pub viewport_resized_since_capture: bool,
    pub include_devtools: bool,
    pub ttl_remaining_secs: u64,
    pub epoch: DualLayerEpoch,
}

#[derive(Debug)]
pub struct StoredRenderCapture {
    pub capture_id: u64,
    pub result: FrameCaptureResult,
    pub created_at: Instant,
    pub last_accessed_at: Instant,
    pub pinned: bool,
    pub include_devtools: bool,
    pub host_primitive_count: usize,
    pub host_offset: [f32; 2],
    pub node_spans: Vec<unbound_gpu::NodePrimitiveSpan>,
    pub custom_viewports: Vec<unbound_gpu::CustomViewportPlacement>,
    pub exported_files: Vec<PathBuf>,
}

impl StoredRenderCapture {
    #[must_use]
    pub const fn tracked_bytes(&self) -> u64 {
        self.result.capture.rt_snapshot_bytes
    }

    fn remove_exported_files(&mut self) {
        for path in self.exported_files.drain(..) {
            let _ = std::fs::remove_file(&path);
        }
    }
}

#[derive(Debug)]
struct WaitingReadbackState {
    mode: CaptureMode,
    include_devtools: bool,
    target_timeline: u64,
    last_poll_at: Instant,
    deadline: Instant,
    timeout_ms: u64,
    host_primitive_count: usize,
    host_offset: [f32; 2],
    node_spans: Vec<unbound_gpu::NodePrimitiveSpan>,
    custom_viewports: Vec<unbound_gpu::CustomViewportPlacement>,
    waiters: Vec<mpsc::Sender<Result<u64, RenderCaptureError>>>,
}

#[derive(Debug)]
enum MachineState {
    Idle,
    Armed {
        mode: CaptureMode,
        include_devtools: bool,
        armed_at: Instant,
        deadline: Instant,
        timeout_ms: u64,
        armed_epoch: DualLayerEpoch,
        redraw_dispatched: bool,
        waiters: Vec<mpsc::Sender<Result<u64, RenderCaptureError>>>,
    },
    Capturing {
        mode: CaptureMode,
        include_devtools: bool,
        deadline: Instant,
        timeout_ms: u64,
        waiters: Vec<mpsc::Sender<Result<u64, RenderCaptureError>>>,
    },
    WaitingReadback(WaitingReadbackState),
}

#[derive(Debug)]
struct QueuedNextCapture {
    mode: CaptureMode,
    include_devtools: bool,
    timeout_ms: u64,
    waiters: Vec<mpsc::Sender<Result<u64, RenderCaptureError>>>,
}

#[derive(Debug)]
pub struct RenderCaptureStore {
    epoch: DualLayerEpoch,
    entries: Vec<StoredRenderCapture>,
    pending_gpu_destroy: Vec<FrameCaptureResult>,
    last_cleared_entries: Vec<StoredRenderCapture>,
    max_captures: usize,
    max_bytes: u64,
    ttl: Duration,
    poll_interval: Duration,
    private_export_dir: Option<PathBuf>,
    machine: MachineState,
    queued_next: Option<QueuedNextCapture>,
}

impl Default for RenderCaptureStore {
    fn default() -> Self {
        Self::new()
    }
}

impl RenderCaptureStore {
    #[must_use]
    pub fn new() -> Self {
        Self {
            epoch: DualLayerEpoch::new(0, 0),
            entries: Vec::new(),
            pending_gpu_destroy: Vec::new(),
            last_cleared_entries: Vec::new(),
            max_captures: MAX_CAPTURES,
            max_bytes: MAX_BYTES,
            ttl: Duration::from_secs(DEFAULT_TTL_SECS),
            poll_interval: Duration::from_millis(READBACK_POLL_INTERVAL_MS),
            private_export_dir: None,
            machine: MachineState::Idle,
            queued_next: None,
        }
    }

    #[must_use]
    pub fn with_limits(max_captures: usize, max_bytes: u64, ttl: Duration) -> Self {
        let mut store = Self::new();
        store.max_captures = max_captures.max(1);
        store.max_bytes = max_bytes;
        store.ttl = ttl;
        store
    }

    #[must_use]
    pub const fn epoch(&self) -> DualLayerEpoch {
        self.epoch
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn clear_history(&mut self) -> usize {
        if self.entries.is_empty() {
            return 0;
        }
        for evicted in self.last_cleared_entries.drain(..) {
            self.pending_gpu_destroy.push(evicted.result);
        }
        let count = self.entries.len();
        self.last_cleared_entries = std::mem::take(&mut self.entries);
        count
    }

    pub fn restore_cleared_history(&mut self) -> usize {
        if self.last_cleared_entries.is_empty() {
            return 0;
        }
        let mut restored = std::mem::take(&mut self.last_cleared_entries);
        let count = restored.len();
        restored.append(&mut self.entries);
        self.entries = restored;
        count
    }

    pub fn remove_capture(&mut self, capture_id: u64) -> bool {
        if let Some(pos) = self
            .entries
            .iter()
            .position(|entry| entry.capture_id == capture_id)
        {
            let removed = self.entries.remove(pos);
            self.pending_gpu_destroy.push(removed.result);
            true
        } else {
            false
        }
    }

    #[must_use]
    pub fn total_bytes(&self) -> u64 {
        self.entries
            .iter()
            .fold(0u64, |acc, entry| acc.saturating_add(entry.tracked_bytes()))
    }

    #[must_use]
    pub const fn phase(&self) -> CaptureStatePhase {
        match self.machine {
            MachineState::Idle => CaptureStatePhase::Idle,
            MachineState::Armed { .. } => CaptureStatePhase::Armed,
            MachineState::Capturing { .. } => CaptureStatePhase::Capturing,
            MachineState::WaitingReadback(_) => CaptureStatePhase::WaitingReadback,
        }
    }

    #[must_use]
    pub fn latest_capture_id(&self) -> Option<u64> {
        self.entries.last().map(|e| e.capture_id)
    }

    #[must_use]
    pub fn latest_indirect_draw_count(&self) -> Option<u32> {
        self.entries
            .last()
            .and_then(|e| e.result.capture.total_indirect_draw_count())
    }

    #[must_use]
    pub fn active_capture_ids(&self) -> Vec<u64> {
        self.entries.iter().map(|e| e.capture_id).collect()
    }

    pub fn set_private_export_dir(&mut self, dir: Option<PathBuf>) {
        self.private_export_dir = dir;
    }

    #[must_use]
    pub fn private_export_dir(&self) -> PathBuf {
        self.private_export_dir
            .clone()
            .unwrap_or_else(default_private_capture_dir)
    }

    #[must_use]
    pub fn default_vram_export_dir(&self) -> PathBuf {
        self.private_export_dir().join("vram-exports")
    }

    pub fn write_private_export_for_capture(
        &mut self,
        capture_id: u64,
        file_name: &str,
        bytes: &[u8],
        now: Instant,
        gpu: Option<&Gpu>,
    ) -> Result<PathBuf, RenderCaptureError> {
        validate_safe_export_filename(file_name)?;
        self.purge_expired(now, gpu);
        let Some(idx) = self.entries.iter().position(|e| e.capture_id == capture_id) else {
            return Err(RenderCaptureError::CaptureExpired {
                capture_id,
                active_capture_ids: self.active_capture_ids(),
            });
        };
        let dir = self.private_export_dir();
        ensure_private_dir(&dir)?;
        let path = dir.join(file_name);
        write_private_file(&path, bytes)?;
        let entry = &mut self.entries[idx];
        entry.last_accessed_at = now;
        if !entry.exported_files.contains(&path) {
            entry.exported_files.push(path.clone());
        }
        Ok(path)
    }

    fn defer_gpu_destroy(&mut self, result: FrameCaptureResult) {
        if !result.rt_textures.is_empty() {
            self.pending_gpu_destroy.push(result);
        }
    }

    #[must_use]
    pub fn is_armed(&self) -> bool {
        matches!(self.machine, MachineState::Armed { .. })
    }

    #[must_use]
    pub fn is_armed_with_devtools(&self) -> bool {
        matches!(
            self.machine,
            MachineState::Armed {
                include_devtools: true,
                ..
            }
        )
    }

    #[must_use]
    pub fn has_pending_gpu_destroy(&self) -> bool {
        !self.pending_gpu_destroy.is_empty()
    }

    #[must_use]
    pub fn pending_gpu_destroy_count(&self) -> usize {
        self.pending_gpu_destroy.len()
    }

    pub fn drain_pending_gpu_destroy(&mut self) -> Vec<FrameCaptureResult> {
        core::mem::take(&mut self.pending_gpu_destroy)
    }

    pub fn flush_pending_gpu_destroy(&mut self, gpu: &Gpu) -> usize {
        let mut destroyed = 0usize;
        for mut result in self.pending_gpu_destroy.drain(..) {
            // SAFETY: 调用方已在宿主与 Undocked DevTools 侧执行 `wait_all_in_flight_and_unbind_preview`。
            unsafe { result.destroy_textures(gpu) };
            destroyed += 1;
        }
        destroyed
    }

    pub fn purge_expired(&mut self, now: Instant, _gpu: Option<&Gpu>) -> Vec<u64> {
        let mut evicted_ids = Vec::new();
        let mut idx = 0usize;
        while idx < self.entries.len() {
            let expired = !self.entries[idx].pinned
                && now.saturating_duration_since(self.entries[idx].last_accessed_at) >= self.ttl;
            if expired {
                let mut entry = self.entries.remove(idx);
                evicted_ids.push(entry.capture_id);
                entry.remove_exported_files();
                self.defer_gpu_destroy(entry.result);
            } else {
                idx += 1;
            }
        }
        evicted_ids
    }

    pub fn get_and_touch(
        &mut self,
        capture_id: u64,
        now: Instant,
        gpu: Option<&Gpu>,
    ) -> Result<&StoredRenderCapture, RenderCaptureError> {
        self.purge_expired(now, gpu);
        if let Some(idx) = self.entries.iter().position(|e| e.capture_id == capture_id) {
            self.entries[idx].last_accessed_at = now;
            return Ok(&self.entries[idx]);
        }
        Err(RenderCaptureError::CaptureExpired {
            capture_id,
            active_capture_ids: self.active_capture_ids(),
        })
    }

    #[must_use]
    pub fn peek(&self, capture_id: u64) -> Option<&StoredRenderCapture> {
        self.entries.iter().find(|e| e.capture_id == capture_id)
    }

    pub fn set_pinned(
        &mut self,
        capture_id: u64,
        pinned: bool,
        now: Instant,
        gpu: Option<&Gpu>,
    ) -> Result<(), RenderCaptureError> {
        self.purge_expired(now, gpu);
        if let Some(entry) = self.entries.iter_mut().find(|e| e.capture_id == capture_id) {
            entry.pinned = pinned;
            entry.last_accessed_at = now;
            return Ok(());
        }
        Err(RenderCaptureError::CaptureExpired {
            capture_id,
            active_capture_ids: self.active_capture_ids(),
        })
    }

    pub fn list_captures(&mut self, now: Instant, gpu: Option<&Gpu>) -> Vec<CaptureEntrySummary> {
        self.purge_expired(now, gpu);
        self.entries
            .iter()
            .map(|entry| {
                let elapsed = now.saturating_duration_since(entry.last_accessed_at);
                let remaining = self.ttl.saturating_sub(elapsed).as_secs();
                CaptureEntrySummary {
                    capture_id: entry.capture_id,
                    mode: entry.result.capture.mode,
                    frame_index: entry.result.capture.frame_index,
                    viewport_extent: entry.result.capture.viewport_extent,
                    gpu_timing_availability: entry.result.capture.gpu_timing_availability,
                    rt_snapshot_bytes: entry.result.capture.rt_snapshot_bytes,
                    event_count: entry.result.capture.events.len(),
                    pinned: entry.pinned,
                    viewport_resized_since_capture: entry
                        .result
                        .capture
                        .viewport_resized_since_capture,
                    include_devtools: entry.include_devtools,
                    ttl_remaining_secs: remaining,
                    epoch: entry.result.capture.epoch,
                }
            })
            .collect()
    }

    pub fn insert_capture(
        &mut self,
        result: FrameCaptureResult,
        include_devtools: bool,
        host_primitive_count: usize,
        host_offset: [f32; 2],
        now: Instant,
        gpu: Option<&Gpu>,
    ) -> u64 {
        self.insert_capture_with_metadata(
            result,
            include_devtools,
            host_primitive_count,
            host_offset,
            Vec::new(),
            Vec::new(),
            now,
            gpu,
        )
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "Capture commit writes capture payload, host isolation metadata, pixel history map, and timestamp atomically"
    )]
    pub fn insert_capture_with_metadata(
        &mut self,
        result: FrameCaptureResult,
        include_devtools: bool,
        host_primitive_count: usize,
        host_offset: [f32; 2],
        node_spans: Vec<unbound_gpu::NodePrimitiveSpan>,
        custom_viewports: Vec<unbound_gpu::CustomViewportPlacement>,
        now: Instant,
        _gpu: Option<&Gpu>,
    ) -> u64 {
        self.purge_expired(now, None);
        let incoming_bytes = result.capture.rt_snapshot_bytes;

        while !self.entries.is_empty()
            && (self.entries.len() >= self.max_captures
                || self.total_bytes().saturating_add(incoming_bytes) > self.max_bytes)
        {
            let evict_idx = self
                .entries
                .iter()
                .position(|entry| !entry.pinned)
                .unwrap_or(0);
            let mut evicted = self.entries.remove(evict_idx);
            evicted.remove_exported_files();
            self.defer_gpu_destroy(evicted.result);
        }

        let capture_id = allocate_capture_id();
        self.entries.push(StoredRenderCapture {
            capture_id,
            result,
            created_at: now,
            last_accessed_at: now,
            pinned: false,
            include_devtools,
            host_primitive_count,
            host_offset,
            node_spans,
            custom_viewports,
            exported_files: Vec::new(),
        });
        capture_id
    }

    pub fn request_capture(
        &mut self,
        request: RenderCaptureRequest,
        renderability: WindowRenderability,
        test_injectors_enabled: bool,
        now: Instant,
        waiter: Option<mpsc::Sender<Result<u64, RenderCaptureError>>>,
    ) -> Result<CaptureArmOutcome, RenderCaptureError> {
        renderability.check_renderable()?;
        if request.include_devtools && !is_include_devtools_allowed(test_injectors_enabled) {
            return Err(RenderCaptureError::IncludeDevtoolsForbidden);
        }

        let req_mode = request.normalized_mode();
        let req_timeout_ms = request.effective_timeout_ms();
        let req_deadline = now + Duration::from_millis(req_timeout_ms);

        match &mut self.machine {
            MachineState::Idle => {
                let mut waiters = Vec::new();
                if let Some(tx) = waiter {
                    waiters.push(tx);
                }
                self.machine = MachineState::Armed {
                    mode: req_mode,
                    include_devtools: request.include_devtools,
                    armed_at: now,
                    deadline: req_deadline,
                    timeout_ms: req_timeout_ms,
                    armed_epoch: self.epoch,
                    redraw_dispatched: false,
                    waiters,
                };
                Ok(CaptureArmOutcome {
                    needs_redraw: true,
                    coalesced: false,
                    upgraded_to_inspect: false,
                    effective_mode: req_mode,
                    effective_timeout_ms: req_timeout_ms,
                })
            }
            MachineState::Armed {
                mode,
                include_devtools,
                armed_at,
                deadline,
                timeout_ms,
                waiters,
                ..
            } => {
                let upgraded = *mode == CaptureMode::TimingOnly && req_mode == CaptureMode::Inspect;
                if upgraded {
                    *mode = CaptureMode::Inspect;
                }
                *include_devtools |= request.include_devtools;
                let hard_cap = *armed_at + Duration::from_millis(MAX_CAPTURE_TIMEOUT_MS);
                let candidate = req_deadline.min(hard_cap);
                if candidate > *deadline {
                    *deadline = candidate;
                    *timeout_ms = candidate
                        .saturating_duration_since(*armed_at)
                        .as_millis()
                        .clamp(1, u128::from(MAX_CAPTURE_TIMEOUT_MS))
                        as u64;
                }
                if let Some(tx) = waiter {
                    waiters.push(tx);
                }
                Ok(CaptureArmOutcome {
                    needs_redraw: false,
                    coalesced: true,
                    upgraded_to_inspect: upgraded,
                    effective_mode: *mode,
                    effective_timeout_ms: *timeout_ms,
                })
            }
            MachineState::Capturing {
                mode,
                include_devtools,
                timeout_ms,
                waiters,
                ..
            } => {
                let compatible = (*mode == CaptureMode::Inspect
                    || req_mode == CaptureMode::TimingOnly)
                    && (*include_devtools == request.include_devtools || !request.include_devtools);
                if compatible {
                    if let Some(tx) = waiter {
                        waiters.push(tx);
                    }
                    Ok(CaptureArmOutcome {
                        needs_redraw: false,
                        coalesced: true,
                        upgraded_to_inspect: false,
                        effective_mode: *mode,
                        effective_timeout_ms: *timeout_ms,
                    })
                } else {
                    self.enqueue_next(req_mode, request.include_devtools, req_timeout_ms, waiter);
                    Ok(CaptureArmOutcome {
                        needs_redraw: false,
                        coalesced: false,
                        upgraded_to_inspect: req_mode == CaptureMode::Inspect,
                        effective_mode: req_mode,
                        effective_timeout_ms: req_timeout_ms,
                    })
                }
            }
            MachineState::WaitingReadback(waiting) => {
                let compatible = (waiting.mode == CaptureMode::Inspect
                    || req_mode == CaptureMode::TimingOnly)
                    && (waiting.include_devtools == request.include_devtools
                        || !request.include_devtools);
                if compatible {
                    if let Some(tx) = waiter {
                        waiting.waiters.push(tx);
                    }
                    Ok(CaptureArmOutcome {
                        needs_redraw: false,
                        coalesced: true,
                        upgraded_to_inspect: false,
                        effective_mode: waiting.mode,
                        effective_timeout_ms: waiting.timeout_ms,
                    })
                } else {
                    self.enqueue_next(req_mode, request.include_devtools, req_timeout_ms, waiter);
                    Ok(CaptureArmOutcome {
                        needs_redraw: false,
                        coalesced: false,
                        upgraded_to_inspect: req_mode == CaptureMode::Inspect,
                        effective_mode: req_mode,
                        effective_timeout_ms: req_timeout_ms,
                    })
                }
            }
        }
    }

    fn enqueue_next(
        &mut self,
        mode: CaptureMode,
        include_devtools: bool,
        timeout_ms: u64,
        waiter: Option<mpsc::Sender<Result<u64, RenderCaptureError>>>,
    ) {
        if let Some(queued) = self.queued_next.as_mut() {
            if queued.mode == CaptureMode::TimingOnly && mode == CaptureMode::Inspect {
                queued.mode = CaptureMode::Inspect;
            }
            queued.include_devtools |= include_devtools;
            queued.timeout_ms = queued
                .timeout_ms
                .max(timeout_ms)
                .min(MAX_CAPTURE_TIMEOUT_MS);
            if let Some(tx) = waiter {
                queued.waiters.push(tx);
            }
        } else {
            let mut waiters = Vec::new();
            if let Some(tx) = waiter {
                waiters.push(tx);
            }
            self.queued_next = Some(QueuedNextCapture {
                mode,
                include_devtools,
                timeout_ms,
                waiters,
            });
        }
    }

    pub fn take_pending_redraw_request(&mut self) -> bool {
        if let MachineState::Armed {
            redraw_dispatched, ..
        } = &mut self.machine
            && !*redraw_dispatched
        {
            *redraw_dispatched = true;
            return true;
        }
        false
    }

    pub fn begin_capturing(&mut self, now: Instant) -> Option<ActiveCapturePlan> {
        let should_timeout = match &self.machine {
            MachineState::Armed { deadline, .. } => now >= *deadline,
            _ => false,
        };
        if should_timeout {
            self.abort_timeout_internal();
            return None;
        }

        let prev = core::mem::replace(&mut self.machine, MachineState::Idle);
        match prev {
            MachineState::Armed {
                mode,
                include_devtools,
                deadline,
                timeout_ms,
                armed_epoch,
                waiters,
                ..
            } => {
                self.machine = MachineState::Capturing {
                    mode,
                    include_devtools,
                    deadline,
                    timeout_ms,
                    waiters,
                };
                Some(ActiveCapturePlan {
                    mode,
                    include_devtools,
                    epoch: armed_epoch,
                })
            }
            other => {
                self.machine = other;
                None
            }
        }
    }

    pub fn mark_submitted(
        &mut self,
        target_timeline: u64,
        host_primitive_count: usize,
        host_offset: [f32; 2],
        now: Instant,
    ) {
        self.mark_submitted_with_metadata(
            target_timeline,
            host_primitive_count,
            host_offset,
            Vec::new(),
            Vec::new(),
            now,
        );
    }

    pub fn mark_submitted_with_metadata(
        &mut self,
        target_timeline: u64,
        host_primitive_count: usize,
        host_offset: [f32; 2],
        node_spans: Vec<unbound_gpu::NodePrimitiveSpan>,
        custom_viewports: Vec<unbound_gpu::CustomViewportPlacement>,
        now: Instant,
    ) {
        let prev = core::mem::replace(&mut self.machine, MachineState::Idle);
        match prev {
            MachineState::Capturing {
                mode,
                include_devtools,
                deadline,
                timeout_ms,
                waiters,
                ..
            } => {
                self.machine = MachineState::WaitingReadback(WaitingReadbackState {
                    mode,
                    include_devtools,
                    target_timeline,
                    last_poll_at: now,
                    deadline,
                    timeout_ms,
                    host_primitive_count,
                    host_offset,
                    node_spans,
                    custom_viewports,
                    waiters,
                });
            }
            other => {
                self.machine = other;
            }
        }
    }

    pub fn finish_capturing_immediately(
        &mut self,
        result: FrameCaptureResult,
        host_primitive_count: usize,
        host_offset: [f32; 2],
        now: Instant,
        gpu: Option<&Gpu>,
    ) -> Option<u64> {
        self.finish_capturing_immediately_with_metadata(
            result,
            host_primitive_count,
            host_offset,
            Vec::new(),
            Vec::new(),
            now,
            gpu,
        )
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "Direct commit path forwards capture payload, host bounds, and pixel history metadata together"
    )]
    pub fn finish_capturing_immediately_with_metadata(
        &mut self,
        result: FrameCaptureResult,
        host_primitive_count: usize,
        host_offset: [f32; 2],
        node_spans: Vec<unbound_gpu::NodePrimitiveSpan>,
        custom_viewports: Vec<unbound_gpu::CustomViewportPlacement>,
        now: Instant,
        gpu: Option<&Gpu>,
    ) -> Option<u64> {
        let prev = core::mem::replace(&mut self.machine, MachineState::Idle);
        match prev {
            MachineState::Capturing {
                include_devtools,
                waiters,
                ..
            } => {
                let capture_id = self.insert_capture_with_metadata(
                    result,
                    include_devtools,
                    host_primitive_count,
                    host_offset,
                    node_spans,
                    custom_viewports,
                    now,
                    gpu,
                );
                notify_waiters(waiters, Ok(capture_id));
                self.promote_queued_next(now);
                Some(capture_id)
            }
            other => {
                self.machine = other;
                None
            }
        }
    }

    pub fn complete_unavailable_capture(
        &mut self,
        frame_index: u64,
        viewport_extent: (u32, u32),
        host_primitive_count: usize,
        host_offset: [f32; 2],
        now: Instant,
    ) -> Option<u64> {
        if matches!(self.machine, MachineState::Armed { .. }) {
            let _ = self.begin_capturing(now);
        }
        let mode = match &self.machine {
            MachineState::Capturing { mode, .. } => *mode,
            _ => return None,
        };
        let capture =
            RenderFrameCapture::unavailable(mode, frame_index, self.epoch, viewport_extent);
        let result = FrameCaptureResult {
            capture,
            rt_textures: Vec::new(),
        };
        self.finish_capturing_immediately(result, host_primitive_count, host_offset, now, None)
    }

    #[must_use]
    pub fn next_poll_deadline(&self) -> Option<Instant> {
        match &self.machine {
            MachineState::Idle | MachineState::Capturing { .. } => None,
            MachineState::Armed { deadline, .. } => Some(*deadline),
            MachineState::WaitingReadback(waiting) => {
                Some((waiting.last_poll_at + self.poll_interval).min(waiting.deadline))
            }
        }
    }

    #[must_use]
    pub const fn waiting_target_timeline(&self) -> Option<u64> {
        match &self.machine {
            MachineState::WaitingReadback(waiting) => Some(waiting.target_timeline),
            _ => None,
        }
    }

    pub fn poll_readback<F>(
        &mut self,
        now: Instant,
        observed_timeline: Option<u64>,
        gpu: Option<&Gpu>,
        fetch_result: F,
    ) -> Option<Result<u64, RenderCaptureError>>
    where
        F: FnOnce() -> Option<FrameCaptureResult>,
    {
        match &mut self.machine {
            MachineState::Idle | MachineState::Capturing { .. } => None,
            MachineState::Armed { deadline, .. } => {
                if now >= *deadline {
                    let err = self.abort_timeout_internal();
                    return err.map(Err);
                }
                None
            }
            MachineState::WaitingReadback(waiting) => {
                waiting.last_poll_at = now;
                if now >= waiting.deadline {
                    let err = self.abort_timeout_internal();
                    return err.map(Err);
                }
                let ready =
                    observed_timeline.is_some_and(|counter| counter >= waiting.target_timeline);
                if !ready {
                    return None;
                }
                let result = fetch_result()?;
                let prev = core::mem::replace(&mut self.machine, MachineState::Idle);
                let MachineState::WaitingReadback(done) = prev else {
                    return None;
                };
                let capture_id = self.insert_capture_with_metadata(
                    result,
                    done.include_devtools,
                    done.host_primitive_count,
                    done.host_offset,
                    done.node_spans,
                    done.custom_viewports,
                    now,
                    gpu,
                );
                notify_waiters(done.waiters, Ok(capture_id));
                self.promote_queued_next(now);
                Some(Ok(capture_id))
            }
        }
    }

    pub fn on_surface_resized(&mut self) -> bool {
        self.epoch.surface_epoch = self.epoch.surface_epoch.saturating_add(1);
        for entry in &mut self.entries {
            entry.result.capture.viewport_resized_since_capture = true;
        }
        let had_in_flight = self.abort_in_flight(RenderCaptureError::CaptureAbortedResize);
        if let Some(queued) = self.queued_next.take() {
            notify_waiters(
                queued.waiters,
                Err(RenderCaptureError::CaptureAbortedResize),
            );
            return true;
        }
        had_in_flight
    }

    pub fn on_device_lost(&mut self, gpu: Option<&Gpu>) -> usize {
        self.epoch.device_epoch = self.epoch.device_epoch.saturating_add(1);
        let _ = self.abort_in_flight(RenderCaptureError::CaptureAbortedDeviceLost);
        if let Some(queued) = self.queued_next.take() {
            notify_waiters(
                queued.waiters,
                Err(RenderCaptureError::CaptureAbortedDeviceLost),
            );
        }
        self.clear_all_entries(gpu)
    }

    pub fn on_window_closed(&mut self, gpu: Option<&Gpu>) -> usize {
        let _ = self.abort_in_flight(RenderCaptureError::CaptureAbortedDeviceLost);
        if let Some(queued) = self.queued_next.take() {
            notify_waiters(
                queued.waiters,
                Err(RenderCaptureError::CaptureAbortedDeviceLost),
            );
        }
        self.clear_all_entries(gpu)
    }

    fn clear_all_entries(&mut self, gpu: Option<&Gpu>) -> usize {
        let count = self.entries.len();
        for mut entry in self.entries.drain(..) {
            entry.remove_exported_files();
            if let Some(gpu_ref) = gpu {
                // SAFETY: 调用方已确保解绑全部预览槽位并等待在飞围栏完成。
                unsafe { entry.result.destroy_textures(gpu_ref) };
            } else if !entry.result.rt_textures.is_empty() {
                self.pending_gpu_destroy.push(entry.result);
            }
        }
        if let Some(gpu_ref) = gpu {
            let _ = self.flush_pending_gpu_destroy(gpu_ref);
        } else {
            self.pending_gpu_destroy.clear();
        }
        count
    }

    pub fn abort_in_flight(&mut self, err: RenderCaptureError) -> bool {
        let prev = core::mem::replace(&mut self.machine, MachineState::Idle);
        match prev {
            MachineState::Idle => false,
            MachineState::Armed { waiters, .. } | MachineState::Capturing { waiters, .. } => {
                notify_waiters(waiters, Err(err));
                true
            }
            MachineState::WaitingReadback(waiting) => {
                notify_waiters(waiting.waiters, Err(err));
                true
            }
        }
    }

    fn abort_timeout_internal(&mut self) -> Option<RenderCaptureError> {
        let prev = core::mem::replace(&mut self.machine, MachineState::Idle);
        let (timeout_ms, waiters) = match prev {
            MachineState::Idle | MachineState::Capturing { .. } => {
                self.machine = prev;
                return None;
            }
            MachineState::Armed {
                timeout_ms,
                waiters,
                ..
            } => (timeout_ms, waiters),
            MachineState::WaitingReadback(waiting) => (waiting.timeout_ms, waiting.waiters),
        };
        let err = RenderCaptureError::CaptureTimeout { timeout_ms };
        notify_waiters(waiters, Err(err.clone()));
        Some(err)
    }

    fn promote_queued_next(&mut self, now: Instant) {
        if !matches!(self.machine, MachineState::Idle) {
            return;
        }
        if let Some(queued) = self.queued_next.take() {
            let timeout_ms = queued.timeout_ms.clamp(1, MAX_CAPTURE_TIMEOUT_MS);
            self.machine = MachineState::Armed {
                mode: queued.mode,
                include_devtools: queued.include_devtools,
                armed_at: now,
                deadline: now + Duration::from_millis(timeout_ms),
                timeout_ms,
                armed_epoch: self.epoch,
                redraw_dispatched: false,
                waiters: queued.waiters,
            };
        }
    }
}

impl Drop for RenderCaptureStore {
    fn drop(&mut self) {
        let _ = self.abort_in_flight(RenderCaptureError::CaptureAbortedDeviceLost);
        if let Some(queued) = self.queued_next.take() {
            notify_waiters(
                queued.waiters,
                Err(RenderCaptureError::CaptureAbortedDeviceLost),
            );
        }
        for mut entry in self.entries.drain(..) {
            entry.remove_exported_files();
        }
        self.pending_gpu_destroy.clear();
    }
}

fn notify_waiters(
    waiters: Vec<mpsc::Sender<Result<u64, RenderCaptureError>>>,
    outcome: Result<u64, RenderCaptureError>,
) {
    for tx in waiters {
        let _ = tx.send(outcome.clone());
    }
}

#[must_use]
pub fn default_private_capture_dir() -> PathBuf {
    let runtime_base = resolve_private_runtime_base();
    let pid = std::process::id();
    runtime_base
        .join("unbound-ui")
        .join("render-captures")
        .join(pid.to_string())
}

#[must_use]
pub fn default_private_vram_export_dir() -> PathBuf {
    default_private_capture_dir().join("vram-exports")
}

fn resolve_private_runtime_base() -> PathBuf {
    #[cfg(target_os = "windows")]
    {
        if let Ok(local) = std::env::var("LOCALAPPDATA")
            && !local.trim().is_empty()
        {
            return PathBuf::from(local);
        }
        if let Ok(profile) = std::env::var("USERPROFILE")
            && !profile.trim().is_empty()
        {
            return PathBuf::from(profile).join("AppData").join("Local");
        }
        std::env::temp_dir()
    }
    #[cfg(target_os = "macos")]
    {
        if let Ok(home) = std::env::var("HOME")
            && !home.trim().is_empty()
        {
            return PathBuf::from(home).join("Library").join("Caches");
        }
        std::env::temp_dir()
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        if let Ok(xdg_runtime) = std::env::var("XDG_RUNTIME_DIR")
            && !xdg_runtime.trim().is_empty()
        {
            return PathBuf::from(xdg_runtime);
        }
        if let Ok(xdg_cache) = std::env::var("XDG_CACHE_HOME")
            && !xdg_cache.trim().is_empty()
        {
            return PathBuf::from(xdg_cache);
        }
        if let Ok(home) = std::env::var("HOME")
            && !home.trim().is_empty()
        {
            return PathBuf::from(home).join(".cache");
        }
        std::env::temp_dir()
    }
}

pub fn validate_safe_export_filename(file_name: &str) -> Result<(), RenderCaptureError> {
    if file_name.is_empty() || file_name.starts_with('.') {
        return Err(RenderCaptureError::InvalidExportPath {
            reason: "export filename must be a non-empty relative file name".to_owned(),
        });
    }
    if file_name.contains('/') || file_name.contains('\\') || file_name.contains('\0') {
        return Err(RenderCaptureError::InvalidExportPath {
            reason: "export filename must not contain path separators or NUL bytes".to_owned(),
        });
    }
    let mut components = Path::new(file_name).components();
    match (components.next(), components.next()) {
        (Some(Component::Normal(_)), None) => Ok(()),
        _ => Err(RenderCaptureError::InvalidExportPath {
            reason: "export filename must be a single normal path component".to_owned(),
        }),
    }
}

static CAPTURE_TMP_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

fn reject_symlink_path(path: &Path) -> Result<(), RenderCaptureError> {
    match std::fs::symlink_metadata(path) {
        Ok(meta) if meta.file_type().is_symlink() => Err(RenderCaptureError::Io {
            detail: format!(
                "refusing to follow symlink capture path: {}",
                path.display()
            ),
        }),
        Ok(_) => Ok(()),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(err) => Err(RenderCaptureError::Io {
            detail: format!("failed to inspect capture path: {err}"),
        }),
    }
}

pub fn ensure_private_dir(dir: &Path) -> Result<(), RenderCaptureError> {
    reject_symlink_path(dir)?;
    std::fs::create_dir_all(dir).map_err(|err| RenderCaptureError::Io {
        detail: format!("failed to create private capture dir: {err}"),
    })?;
    reject_symlink_path(dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700)).map_err(|err| {
            RenderCaptureError::Io {
                detail: format!("failed to chmod 0700 on private capture dir: {err}"),
            }
        })?;
    }
    Ok(())
}

pub fn write_private_file(path: &Path, bytes: &[u8]) -> Result<(), RenderCaptureError> {
    reject_symlink_path(path)?;
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let seq = CAPTURE_TMP_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let tmp_path = parent.join(format!(".tmp-capture-{}-{seq}", std::process::id()));
    {
        use std::io::Write;
        let mut opts = std::fs::OpenOptions::new();
        opts.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        let mut file = opts.open(&tmp_path).map_err(|err| RenderCaptureError::Io {
            detail: format!("failed to create private capture temp file: {err}"),
        })?;
        if let Err(err) = file.write_all(bytes).and_then(|()| file.sync_all()) {
            let _ = std::fs::remove_file(&tmp_path);
            return Err(RenderCaptureError::Io {
                detail: format!("failed to write private capture file: {err}"),
            });
        }
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if let Err(err) =
            std::fs::set_permissions(&tmp_path, std::fs::Permissions::from_mode(0o600))
        {
            let _ = std::fs::remove_file(&tmp_path);
            return Err(RenderCaptureError::Io {
                detail: format!("failed to chmod 0600 on private capture file: {err}"),
            });
        }
    }
    if let Err(err) = std::fs::rename(&tmp_path, path) {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(RenderCaptureError::Io {
            detail: format!("failed to commit private capture file: {err}"),
        });
    }
    Ok(())
}

#[must_use]
pub fn snapshot_node_spans(
    node_spans: &rustc_hash::FxHashMap<u64, (u32, u32)>,
    max_primitives: usize,
) -> Vec<unbound_gpu::NodePrimitiveSpan> {
    let limit = u32::try_from(max_primitives).unwrap_or(u32::MAX);
    let mut out: Vec<unbound_gpu::NodePrimitiveSpan> = node_spans
        .iter()
        .filter_map(|(&node_id, &(start, end))| {
            if start >= limit || start >= end {
                return None;
            }
            Some(unbound_gpu::NodePrimitiveSpan {
                node_id,
                start_primitive: start,
                end_primitive: end.min(limit),
            })
        })
        .collect();
    out.sort_unstable_by_key(|s| (s.start_primitive, s.end_primitive, s.node_id));
    out
}

#[must_use]
pub fn snapshot_custom_viewports(
    entries: &[crate::CustomViewportFrameEntry],
) -> Vec<unbound_gpu::CustomViewportPlacement> {
    entries
        .iter()
        .enumerate()
        .filter_map(|(idx, entry)| {
            let scale = entry.effective_scale.max(0.0);
            let rw = entry.logical_rect.width() * scale;
            let rh = entry.logical_rect.height() * scale;
            if rw <= 0.0 || rh <= 0.0 {
                return None;
            }
            Some(unbound_gpu::CustomViewportPlacement {
                event_id: u32::try_from(idx + 1).unwrap_or(u32::MAX),
                viewport_id: entry.viewport_id,
                debug_label: format!("CustomViewport#{}", entry.viewport_id.0),
                screen_rect: [
                    entry.logical_rect.origin.x * scale,
                    entry.logical_rect.origin.y * scale,
                    rw,
                    rh,
                ],
            })
        })
        .collect()
}

pub fn poll_gpu_capture_readback(
    store: &mut RenderCaptureStore,
    renderer: &mut unbound_gpu::Renderer,
    now: Instant,
) -> Option<Result<u64, RenderCaptureError>> {
    if !matches!(
        store.phase(),
        CaptureStatePhase::WaitingReadback | CaptureStatePhase::Armed
    ) {
        return None;
    }
    let observed_timeline = if store.waiting_target_timeline().is_some() {
        // SAFETY: `renderer.gpu.timeline.semaphore` 在渲染器生命周期内始终有效，本调用非阻塞。
        unsafe {
            renderer
                .gpu
                .device
                .get_semaphore_counter_value(renderer.gpu.timeline.semaphore)
                .ok()
        }
    } else {
        None
    };
    store.poll_readback(now, observed_timeline, None, || {
        renderer.try_take_completed_capture()
    })
}

fn map_gpu_error_to_capture_abort(err: &unbound_gpu::GpuError) -> RenderCaptureError {
    match err {
        unbound_gpu::GpuError::Vulkan(unbound_gpu::vk::Result::ERROR_DEVICE_LOST) => {
            RenderCaptureError::CaptureAbortedDeviceLost
        }
        unbound_gpu::GpuError::Vulkan(
            unbound_gpu::vk::Result::ERROR_OUT_OF_DATE_KHR
            | unbound_gpu::vk::Result::SUBOPTIMAL_KHR,
        ) => RenderCaptureError::CaptureAbortedResize,
        other => RenderCaptureError::Io {
            detail: format!("render capture submission failed: {other}"),
        },
    }
}

#[must_use]
pub fn compute_host_capture_extent(
    swapchain_extent: (u32, u32),
    content_size: (f32, f32),
    dpi_scale: f32,
) -> (u32, u32) {
    let scale = if dpi_scale.is_finite() && dpi_scale > 0.0 {
        dpi_scale
    } else {
        1.0
    };
    let max_w = swapchain_extent.0.max(1);
    let max_h = swapchain_extent.1.max(1);
    let host_w = if content_size.0.is_finite() && content_size.0 > 0.0 {
        ((content_size.0 * scale).round().max(1.0) as u32).min(max_w)
    } else {
        max_w
    };
    let host_h = if content_size.1.is_finite() && content_size.1 > 0.0 {
        ((content_size.1 * scale).round().max(1.0) as u32).min(max_h)
    } else {
        max_h
    };
    (host_w, host_h)
}

#[must_use]
pub fn adjust_host_capture_camera(
    mut camera: unbound_gpu::Camera,
    crop_extent: (u32, u32),
    host_offset: [f32; 2],
) -> unbound_gpu::Camera {
    let scale = if camera.dpi_scale.is_finite() && camera.dpi_scale > 0.0 {
        camera.dpi_scale
    } else {
        1.0
    };
    let ox = if host_offset[0].is_finite() {
        host_offset[0]
    } else {
        0.0
    };
    let oy = if host_offset[1].is_finite() {
        host_offset[1]
    } else {
        0.0
    };
    camera.local = [
        ox + (crop_extent.0.max(1) as f32 * 0.5) / scale,
        oy + (crop_extent.1.max(1) as f32 * 0.5) / scale,
    ];
    camera
}

#[expect(
    clippy::too_many_arguments,
    reason = "Unified single/multi-window submit entry forwards swapchain, host bounds, pixel history snapshot, and frame timestamp"
)]
pub fn render_frame_with_capture_isolation(
    store: &mut RenderCaptureStore,
    renderer: &mut unbound_gpu::Renderer,
    full_scene: &unbound_gpu::SceneUpload<'_>,
    swapchain: &mut unbound_gpu::surface::Swapchain,
    acquired: &unbound_gpu::surface::AcquiredImage,
    frame_damage: Option<unbound_gpu::damage::DamageRect>,
    host_primitive_count: usize,
    host_backdrop_count: usize,
    host_offset: [f32; 2],
    host_extent: (u32, u32),
    node_spans: Vec<unbound_gpu::NodePrimitiveSpan>,
    custom_viewports: Vec<unbound_gpu::CustomViewportPlacement>,
    now: Instant,
) -> Result<
    (
        unbound_gpu::FrameStats,
        Option<unbound_gpu::damage::DamageRect>,
    ),
    unbound_gpu::GpuError,
> {
    renderer.set_capture_epoch(store.epoch());
    let Some(plan) = store.begin_capturing(now) else {
        return renderer.render_into_swapchain_ring(full_scene, swapchain, acquired, frame_damage);
    };

    let (actual_w, actual_h) = swapchain.extent();
    let clamped_prims = host_primitive_count.min(full_scene.primitives.len());
    let clamped_backdrops = host_backdrop_count.min(full_scene.backdrops.len());
    let has_overlays = clamped_prims < full_scene.primitives.len()
        || clamped_backdrops < full_scene.backdrops.len();

    let isolated_host_crop = !plan.include_devtools && has_overlays;
    let crop_extent = (
        host_extent.0.clamp(1, actual_w.max(1)),
        host_extent.1.clamp(1, actual_h.max(1)),
    );
    let submit_result: Result<
        (
            unbound_gpu::FrameStats,
            Option<unbound_gpu::damage::DamageRect>,
            u64,
        ),
        unbound_gpu::GpuError,
    > = if isolated_host_crop {
        (|| {
            let host_camera = if crop_extent != (actual_w, actual_h)
                || host_offset[0].abs() > 1e-4
                || host_offset[1].abs() > 1e-4
            {
                adjust_host_capture_camera(full_scene.camera, crop_extent, host_offset)
            } else {
                full_scene.camera
            };
            let host_scene = unbound_gpu::SceneUpload {
                primitives: &full_scene.primitives[..clamped_prims],
                transforms: full_scene.transforms,
                clips: full_scene.clips,
                payloads: full_scene.payloads,
                generation: full_scene.generation.wrapping_add(0x4000_0000_0000_0000),
                camera: host_camera,
                key_prefix: full_scene.key_prefix,
                dirty_ranges: &[],
                aux_changed: true,
                backdrops: &full_scene.backdrops[..clamped_backdrops],
                canvas_camera: full_scene.canvas_camera,
                canvas_primitive_count: full_scene
                    .canvas_primitive_count
                    .min(u32::try_from(clamped_prims).unwrap_or(u32::MAX)),
            };
            renderer.resize(crop_extent.0, crop_extent.1)?;
            renderer.arm_one_shot_capture(plan.mode)?;
            let _ = renderer.render(&host_scene)?;
            let capture_timeline = renderer.gpu.timeline.value();
            renderer.resize(actual_w, actual_h)?;
            let present_scene = unbound_gpu::SceneUpload {
                dirty_ranges: &[],
                aux_changed: true,
                ..*full_scene
            };
            let (stats, dmg) =
                renderer.render_into_swapchain_ring(&present_scene, swapchain, acquired, None)?;
            Ok((stats, dmg, capture_timeline))
        })()
    } else {
        (|| {
            renderer.arm_one_shot_capture(plan.mode)?;
            let (stats, dmg) =
                renderer.render_into_swapchain_ring(full_scene, swapchain, acquired, None)?;
            let target_timeline = renderer.gpu.timeline.value();
            Ok((stats, dmg, target_timeline))
        })()
    };

    match submit_result {
        Ok((stats, dmg, target_timeline)) => {
            let (recorded_offset, recorded_viewports) = if isolated_host_crop {
                let scale = if full_scene.camera.dpi_scale > 0.0 {
                    full_scene.camera.dpi_scale
                } else {
                    1.0
                };
                let off_px_x = host_offset[0].max(0.0) * scale;
                let off_px_y = host_offset[1].max(0.0) * scale;
                let shifted_vps = custom_viewports
                    .into_iter()
                    .map(|mut vp| {
                        vp.screen_rect[0] -= off_px_x;
                        vp.screen_rect[1] -= off_px_y;
                        vp
                    })
                    .collect();
                ([0.0, 0.0], shifted_vps)
            } else {
                (host_offset, custom_viewports)
            };
            store.mark_submitted_with_metadata(
                target_timeline,
                clamped_prims,
                recorded_offset,
                node_spans,
                recorded_viewports,
                now,
            );
            Ok((stats, dmg))
        }
        Err(err) => {
            let _ = store.abort_in_flight(map_gpu_error_to_capture_abort(&err));
            Err(err)
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;
    use std::time::{Duration, Instant};

    use unbound_gpu::capture::{
        CaptureMode, DualLayerEpoch, FrameCaptureResult, GpuMetricAvailability, RenderFrameCapture,
    };

    use super::{
        CaptureStatePhase, DEFAULT_TTL_SECS, MAX_BYTES, MAX_CAPTURE_TIMEOUT_MS, MAX_CAPTURES,
        RenderCaptureError, RenderCaptureRequest, RenderCaptureStore, WindowRenderability,
        default_private_capture_dir, default_private_vram_export_dir, is_include_devtools_allowed,
        validate_safe_export_filename,
    };

    fn synthetic_result(frame_index: u64, mode: CaptureMode, rt_bytes: u64) -> FrameCaptureResult {
        let mut capture = RenderFrameCapture::unavailable(
            mode,
            frame_index,
            DualLayerEpoch::new(0, 0),
            (1920, 1080),
        );
        capture.rt_snapshot_bytes = rt_bytes;
        FrameCaptureResult {
            capture,
            rt_textures: Vec::new(),
        }
    }

    #[test]
    fn store_enforces_max_captures_4_and_returns_capture_expired_with_active_ids() {
        let mut store = RenderCaptureStore::new();
        let now = Instant::now();
        let mut ids = Vec::new();
        for i in 0..5u64 {
            let id = store.insert_capture(
                synthetic_result(i, CaptureMode::TimingOnly, 0),
                false,
                10,
                [0.0, 0.0],
                now + Duration::from_secs(i),
                None,
            );
            ids.push(id);
        }
        assert_eq!(store.len(), MAX_CAPTURES);
        assert_eq!(store.active_capture_ids(), ids[1..].to_vec());

        let err = store
            .get_and_touch(ids[0], now + Duration::from_secs(10), None)
            .expect_err("evicted capture id must fail with CAPTURE_EXPIRED");
        assert_eq!(err.code(), "CAPTURE_EXPIRED");
        assert_eq!(
            err,
            RenderCaptureError::CaptureExpired {
                capture_id: ids[0],
                active_capture_ids: ids[1..].to_vec(),
            }
        );
    }

    #[test]
    fn store_ttl_touch_renews_and_pin_exempts_ttl_only_not_128mib_hard_cap() {
        let mut store = RenderCaptureStore::new();
        let t0 = Instant::now();
        let mib = 1024 * 1024;

        let id1 = store.insert_capture(
            synthetic_result(1, CaptureMode::Inspect, 64 * mib),
            false,
            10,
            [0.0, 0.0],
            t0,
            None,
        );
        let id2 = store.insert_capture(
            synthetic_result(2, CaptureMode::Inspect, 32 * mib),
            false,
            10,
            [0.0, 0.0],
            t0,
            None,
        );
        store
            .set_pinned(id1, true, t0, None)
            .expect("pinning id1 should succeed");

        let t200 = t0 + Duration::from_secs(200);
        assert!(store.get_and_touch(id2, t200, None).is_ok());
        let t310 = t0 + Duration::from_secs(DEFAULT_TTL_SECS + 10);
        assert_eq!(store.list_captures(t310, None).len(), 2);

        let t520 = t200 + Duration::from_secs(DEFAULT_TTL_SECS + 20);
        let surviving = store.list_captures(t520, None);
        assert_eq!(surviving.len(), 1);
        assert_eq!(surviving[0].capture_id, id1);
        assert!(surviving[0].pinned);

        let id3 = store.insert_capture(
            synthetic_result(3, CaptureMode::Inspect, 96 * mib),
            false,
            10,
            [0.0, 0.0],
            t520,
            None,
        );
        assert!(store.total_bytes() <= MAX_BYTES);
        assert_eq!(store.active_capture_ids(), vec![id3]);
    }

    #[test]
    fn store_evicts_oldest_unpinned_before_pinned_under_byte_pressure() {
        let mut store = RenderCaptureStore::new();
        let t0 = Instant::now();
        let mib = 1024 * 1024;

        let id_pinned = store.insert_capture(
            synthetic_result(1, CaptureMode::Inspect, 40 * mib),
            false,
            10,
            [0.0, 0.0],
            t0,
            None,
        );
        let id_unpinned = store.insert_capture(
            synthetic_result(2, CaptureMode::Inspect, 40 * mib),
            false,
            10,
            [0.0, 0.0],
            t0 + Duration::from_secs(1),
            None,
        );
        store
            .set_pinned(id_pinned, true, t0 + Duration::from_secs(1), None)
            .expect("pin should succeed");

        let id_new = store.insert_capture(
            synthetic_result(3, CaptureMode::Inspect, 64 * mib),
            false,
            10,
            [0.0, 0.0],
            t0 + Duration::from_secs(2),
            None,
        );
        assert_eq!(store.active_capture_ids(), vec![id_pinned, id_new]);
        assert!(store.peek(id_unpinned).is_none());
        assert_eq!(store.total_bytes(), 104 * mib);
    }

    #[test]
    fn state_machine_coalesces_concurrent_requests_and_upgrades_timing_only_to_inspect() {
        let mut store = RenderCaptureStore::new();
        let t0 = Instant::now();
        let renderable = WindowRenderability::renderable(1280, 720);

        let (tx1, rx1) = mpsc::channel();
        let out1 = store
            .request_capture(
                RenderCaptureRequest {
                    mode: CaptureMode::TimingOnly,
                    include_devtools: false,
                    timeout_ms: 9_999,
                },
                renderable,
                false,
                t0,
                Some(tx1),
            )
            .expect("first request should arm");
        assert!(out1.needs_redraw);
        assert!(!out1.coalesced);
        assert_eq!(out1.effective_mode, CaptureMode::TimingOnly);
        assert_eq!(out1.effective_timeout_ms, MAX_CAPTURE_TIMEOUT_MS);
        assert_eq!(store.phase(), CaptureStatePhase::Armed);
        assert!(store.take_pending_redraw_request());
        assert!(!store.take_pending_redraw_request());

        let (tx2, rx2) = mpsc::channel();
        let out2 = store
            .request_capture(
                RenderCaptureRequest {
                    mode: CaptureMode::Inspect,
                    include_devtools: false,
                    timeout_ms: 2_000,
                },
                renderable,
                false,
                t0 + Duration::from_millis(1),
                Some(tx2),
            )
            .expect("second request should coalesce and upgrade");
        assert!(!out2.needs_redraw);
        assert!(out2.coalesced);
        assert!(out2.upgraded_to_inspect);
        assert_eq!(out2.effective_mode, CaptureMode::Inspect);

        let plan = store
            .begin_capturing(t0 + Duration::from_millis(2))
            .expect("must transition to Capturing");
        assert_eq!(plan.mode, CaptureMode::Inspect);
        assert_eq!(store.phase(), CaptureStatePhase::Capturing);

        store.mark_submitted(42, 128, [0.0, 0.0], t0 + Duration::from_millis(3));
        assert_eq!(store.phase(), CaptureStatePhase::WaitingReadback);
        assert!(store.next_poll_deadline().is_some());

        assert!(
            store
                .poll_readback(t0 + Duration::from_millis(9), Some(41), None, || None)
                .is_none()
        );

        let res = store
            .poll_readback(t0 + Duration::from_millis(15), Some(42), None, || {
                Some(synthetic_result(10, CaptureMode::Inspect, 4096))
            })
            .expect("readback must complete")
            .expect("readback must succeed");
        assert_eq!(store.phase(), CaptureStatePhase::Idle);
        assert!(store.next_poll_deadline().is_none());
        assert_eq!(rx1.try_recv().expect("waiter 1 notified"), Ok(res));
        assert_eq!(rx2.try_recv().expect("waiter 2 notified"), Ok(res));
    }

    #[test]
    fn non_renderable_windows_fail_fast_unless_offscreen() {
        let mut store = RenderCaptureStore::new();
        let now = Instant::now();

        for bad in [
            WindowRenderability {
                minimized: true,
                physical_extent: (1280, 720),
                suspended: false,
                offscreen: false,
            },
            WindowRenderability {
                minimized: false,
                physical_extent: (0, 720),
                suspended: false,
                offscreen: false,
            },
            WindowRenderability {
                minimized: false,
                physical_extent: (1280, 720),
                suspended: true,
                offscreen: false,
            },
        ] {
            let err = store
                .request_capture(RenderCaptureRequest::default(), bad, false, now, None)
                .expect_err("non-renderable window must fail fast");
            assert_eq!(err.code(), "WINDOW_NOT_RENDERABLE");
            assert_eq!(store.phase(), CaptureStatePhase::Idle);
        }

        let offscreen = WindowRenderability {
            minimized: true,
            physical_extent: (0, 0),
            suspended: true,
            offscreen: true,
        };
        assert!(
            store
                .request_capture(RenderCaptureRequest::default(), offscreen, false, now, None)
                .is_ok()
        );
    }

    #[test]
    fn dual_layer_epoch_invalidation_preserves_history_on_resize_and_clears_on_device_lost() {
        let mut store = RenderCaptureStore::new();
        let t0 = Instant::now();

        let id1 = store.insert_capture(
            synthetic_result(1, CaptureMode::Inspect, 1024),
            false,
            20,
            [0.0, 0.0],
            t0,
            None,
        );
        let (tx_resize, rx_resize) = mpsc::channel();
        let _ = store
            .request_capture(
                RenderCaptureRequest::default(),
                WindowRenderability::renderable(1280, 720),
                false,
                t0,
                Some(tx_resize),
            )
            .expect("arm should succeed");

        assert!(store.on_surface_resized());
        assert_eq!(store.epoch(), DualLayerEpoch::new(0, 1));
        assert_eq!(store.phase(), CaptureStatePhase::Idle);
        assert_eq!(
            rx_resize
                .try_recv()
                .expect("waiter must receive resize abort"),
            Err(RenderCaptureError::CaptureAbortedResize)
        );
        let preserved = store
            .peek(id1)
            .expect("historical capture must survive resize");
        assert!(preserved.result.capture.viewport_resized_since_capture);

        let (tx_lost, rx_lost) = mpsc::channel();
        let _ = store
            .request_capture(
                RenderCaptureRequest::default(),
                WindowRenderability::renderable(1280, 720),
                false,
                t0,
                Some(tx_lost),
            )
            .expect("arm should succeed");
        let cleared = store.on_device_lost(None);
        assert_eq!(cleared, 1);
        assert_eq!(store.epoch(), DualLayerEpoch::new(1, 1));
        assert!(store.is_empty());
        assert_eq!(store.phase(), CaptureStatePhase::Idle);
        assert_eq!(
            rx_lost
                .try_recv()
                .expect("waiter must receive device lost abort"),
            Err(RenderCaptureError::CaptureAbortedDeviceLost)
        );
    }

    #[test]
    fn unavailable_l2_capture_reports_honest_unavailable_metric() {
        let mut store = RenderCaptureStore::new();
        let t0 = Instant::now();
        let _ = store
            .request_capture(
                RenderCaptureRequest::default(),
                WindowRenderability::renderable(800, 600),
                false,
                t0,
                None,
            )
            .expect("arm should succeed");
        let id = store
            .complete_unavailable_capture(7, (800, 600), 12, [0.0, 0.0], t0)
            .expect("L2 capture should complete");
        let entry = store.peek(id).expect("entry must exist");
        assert_eq!(
            entry.result.capture.gpu_timing_availability,
            GpuMetricAvailability::Unavailable
        );
        assert!(entry.result.capture.total_gpu_ms.is_none());
        assert_eq!(store.phase(), CaptureStatePhase::Idle);
    }

    #[test]
    fn private_export_dir_enforces_safe_filename_permissions_and_eviction_cleanup() {
        for bad in [
            "",
            "../escape.png",
            "/etc/passwd",
            "sub/a.png",
            "a\\b.png",
            ".hidden.png",
        ] {
            let err = validate_safe_export_filename(bad).expect_err("must reject unsafe filename");
            assert_eq!(err.code(), "INVALID_EXPORT_PATH");
        }
        assert!(validate_safe_export_filename("capture-1-final.png").is_ok());

        let default_dir = default_private_capture_dir();
        let default_vram = default_private_vram_export_dir();
        assert!(default_vram.starts_with(&default_dir));
        assert!(default_dir.to_string_lossy().contains(&format!(
            "render-captures{}{}",
            std::path::MAIN_SEPARATOR,
            std::process::id()
        )));

        let unique_root = std::env::temp_dir().join(format!(
            "unbound-ui-test-render-capture-{}-{}",
            std::process::id(),
            super::allocate_capture_id()
        ));
        let mut store = RenderCaptureStore::with_limits(1, MAX_BYTES, Duration::from_secs(300));
        store.set_private_export_dir(Some(unique_root.clone()));

        let t0 = Instant::now();
        let id1 = store.insert_capture(
            synthetic_result(1, CaptureMode::Inspect, 1024),
            false,
            5,
            [0.0, 0.0],
            t0,
            None,
        );
        let path = store
            .write_private_export_for_capture(id1, "capture-1.png", b"png-bytes", t0, None)
            .expect("private export write must succeed");
        assert!(path.exists());

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let dir_mode = std::fs::metadata(&unique_root)
                .expect("dir metadata")
                .permissions()
                .mode()
                & 0o777;
            let file_mode = std::fs::metadata(&path)
                .expect("file metadata")
                .permissions()
                .mode()
                & 0o777;
            assert_eq!(dir_mode, 0o700);
            assert_eq!(file_mode, 0o600);
        }

        let _id2 = store.insert_capture(
            synthetic_result(2, CaptureMode::Inspect, 1024),
            false,
            5,
            [0.0, 0.0],
            t0 + Duration::from_secs(1),
            None,
        );
        assert!(
            !path.exists(),
            "evicted capture export file must be removed"
        );
        let _ = std::fs::remove_dir_all(&unique_root);
        assert!(is_include_devtools_allowed(true));
    }

    #[test]
    fn docked_host_capture_crop_computes_extent_and_centers_camera_in_host_space() {
        let crop_right = super::compute_host_capture_extent((1920, 1080), (600.0, 540.0), 2.0);
        assert_eq!(crop_right, (1200, 1080));

        let crop_clamped = super::compute_host_capture_extent((1280, 720), (2000.0, 1000.0), 1.0);
        assert_eq!(crop_clamped, (1280, 720));

        let cam = unbound_gpu::Camera::ui((1920.0, 1080.0), 2.0);
        let adjusted = super::adjust_host_capture_camera(cam, (1200, 1080), [360.0, 0.0]);
        assert!((adjusted.local[0] - 660.0).abs() < 1e-3);
        assert!((adjusted.local[1] - 270.0).abs() < 1e-3);
    }

    #[cfg(unix)]
    #[test]
    fn write_private_file_and_ensure_private_dir_reject_symlinks() {
        use std::os::unix::fs::symlink;

        let dir =
            std::env::temp_dir().join(format!("unbound-capture-symlink-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create dir");
        let victim = dir.join("victim.bin");
        std::fs::write(&victim, b"orig").expect("write victim");
        let file_link = dir.join("out.png");
        symlink(&victim, &file_link).expect("create file symlink");
        assert!(super::write_private_file(&file_link, b"new").is_err());
        assert_eq!(std::fs::read(&victim).expect("victim intact"), b"orig");

        let real_sub = dir.join("real_sub");
        std::fs::create_dir_all(&real_sub).expect("create sub");
        let dir_link = dir.join("dir_link");
        symlink(&real_sub, &dir_link).expect("create dir symlink");
        assert!(super::ensure_private_dir(&dir_link).is_err());

        let _ = std::fs::remove_dir_all(&dir);
    }
}
