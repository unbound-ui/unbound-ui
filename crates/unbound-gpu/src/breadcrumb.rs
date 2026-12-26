use core::fmt;
use std::sync::atomic::{AtomicU8, AtomicU32, AtomicU64, Ordering};

#[repr(u8)]
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum GpuPhaseBreadcrumb {
    #[default]
    Idle = 0,
    SwapchainRecreateBegin = 1,
    SwapchainRecreateEnd = 2,
    AtlasUploadBegin = 3,
    AtlasUploadEnd = 4,
    CommandBufferSubmitBegin = 5,
    CommandBufferSubmitEnd = 6,
    SwapchainAcquireBegin = 7,
    SwapchainAcquireEnd = 8,
    SwapchainPresentBegin = 9,
    SwapchainPresentEnd = 10,
}

impl GpuPhaseBreadcrumb {
    #[must_use]
    pub const fn as_u8(self) -> u8 {
        self as u8
    }

    #[must_use]
    pub const fn from_u8(raw: u8) -> Self {
        match raw {
            1 => Self::SwapchainRecreateBegin,
            2 => Self::SwapchainRecreateEnd,
            3 => Self::AtlasUploadBegin,
            4 => Self::AtlasUploadEnd,
            5 => Self::CommandBufferSubmitBegin,
            6 => Self::CommandBufferSubmitEnd,
            7 => Self::SwapchainAcquireBegin,
            8 => Self::SwapchainAcquireEnd,
            9 => Self::SwapchainPresentBegin,
            10 => Self::SwapchainPresentEnd,
            _ => Self::Idle,
        }
    }

    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Idle => "Idle",
            Self::SwapchainRecreateBegin => "SwapchainRecreateBegin",
            Self::SwapchainRecreateEnd => "SwapchainRecreateEnd",
            Self::AtlasUploadBegin => "AtlasUploadBegin",
            Self::AtlasUploadEnd => "AtlasUploadEnd",
            Self::CommandBufferSubmitBegin => "CommandBufferSubmitBegin",
            Self::CommandBufferSubmitEnd => "CommandBufferSubmitEnd",
            Self::SwapchainAcquireBegin => "SwapchainAcquireBegin",
            Self::SwapchainAcquireEnd => "SwapchainAcquireEnd",
            Self::SwapchainPresentBegin => "SwapchainPresentBegin",
            Self::SwapchainPresentEnd => "SwapchainPresentEnd",
        }
    }

    #[inline]
    pub fn record(phase: Self) -> u64 {
        GLOBAL_GPU_PHASE_TRACKER.record(phase)
    }

    #[inline]
    #[must_use]
    pub fn current() -> Self {
        GLOBAL_GPU_PHASE_TRACKER.current()
    }

    #[inline]
    #[must_use]
    pub fn previous() -> Self {
        GLOBAL_GPU_PHASE_TRACKER.previous()
    }

    #[inline]
    #[must_use]
    pub fn sequence() -> u64 {
        GLOBAL_GPU_PHASE_TRACKER.sequence()
    }

    #[inline]
    pub fn set_extent(width: u32, height: u32) {
        GLOBAL_GPU_PHASE_TRACKER.set_extent(width, height);
    }

    #[inline]
    #[must_use]
    pub fn extent() -> (u32, u32) {
        GLOBAL_GPU_PHASE_TRACKER.extent()
    }

    #[inline]
    pub fn set_effective_scale(scale: f32) {
        GLOBAL_GPU_PHASE_TRACKER.set_effective_scale(scale);
    }

    #[inline]
    #[must_use]
    pub fn effective_scale() -> f32 {
        GLOBAL_GPU_PHASE_TRACKER.effective_scale()
    }

    #[inline]
    pub fn set_devtools_window_state(state: DevToolsWindowState) {
        GLOBAL_GPU_PHASE_TRACKER.set_devtools_window_state(state);
    }

    #[inline]
    #[must_use]
    pub fn devtools_window_state() -> DevToolsWindowState {
        GLOBAL_GPU_PHASE_TRACKER.devtools_window_state()
    }

    #[inline]
    #[must_use]
    pub fn snapshot() -> DeviceLostReport {
        GLOBAL_GPU_PHASE_TRACKER.snapshot()
    }

    #[inline]
    pub fn reset() {
        GLOBAL_GPU_PHASE_TRACKER.reset();
    }
}

impl fmt::Display for GpuPhaseBreadcrumb {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

#[repr(u8)]
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum DevToolsWindowState {
    #[default]
    Closed = 0,
    Docked = 1,
    Undocked = 2,
}

impl DevToolsWindowState {
    #[must_use]
    pub const fn as_u8(self) -> u8 {
        self as u8
    }

    #[must_use]
    pub const fn from_u8(raw: u8) -> Self {
        match raw {
            1 => Self::Docked,
            2 => Self::Undocked,
            _ => Self::Closed,
        }
    }

    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Closed => "closed",
            Self::Docked => "docked",
            Self::Undocked => "undocked",
        }
    }
}

impl fmt::Display for DevToolsWindowState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

#[repr(C)]
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct DeviceLostReport {
    pub phase: GpuPhaseBreadcrumb,
    pub previous_phase: GpuPhaseBreadcrumb,
    pub devtools_window_state: DevToolsWindowState,
    pub transition_seq: u64,
    pub extent_width: u32,
    pub extent_height: u32,
    pub effective_scale: f32,
}

impl DeviceLostReport {
    #[inline]
    #[must_use]
    pub fn capture() -> Self {
        GLOBAL_GPU_PHASE_TRACKER.snapshot()
    }

    #[inline]
    #[must_use]
    pub fn from_tracker(tracker: &AtomicGpuPhaseTracker) -> Self {
        tracker.snapshot()
    }

    #[inline]
    #[must_use]
    pub const fn extent(&self) -> (u32, u32) {
        (self.extent_width, self.extent_height)
    }
}

impl fmt::Display for DeviceLostReport {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(
            f,
            "GPU phase breadcrumb: {} (previous={}, seq={})",
            self.phase.as_str(),
            self.previous_phase.as_str(),
            self.transition_seq,
        )?;
        writeln!(
            f,
            "Swapchain extent: {}x{}",
            self.extent_width, self.extent_height,
        )?;
        writeln!(f, "Effective scale: {:.2}", self.effective_scale)?;
        write!(
            f,
            "DevTools window state: {}",
            self.devtools_window_state.as_str()
        )
    }
}

#[inline]
const fn pack_extent(width: u32, height: u32) -> u64 {
    ((width as u64) << 32) | (height as u64)
}

#[inline]
const fn unpack_extent(packed: u64) -> (u32, u32) {
    ((packed >> 32) as u32, packed as u32)
}

const DEFAULT_EFFECTIVE_SCALE_BITS: u32 = 1.0_f32.to_bits();

#[derive(Debug)]
pub struct AtomicGpuPhaseTracker {
    phase: AtomicU8,
    previous_phase: AtomicU8,
    transition_seq: AtomicU64,
    packed_extent: AtomicU64,
    effective_scale_bits: AtomicU32,
    devtools_window_state: AtomicU8,
}

impl Default for AtomicGpuPhaseTracker {
    fn default() -> Self {
        Self::new()
    }
}

impl AtomicGpuPhaseTracker {
    #[must_use]
    pub const fn new() -> Self {
        Self {
            phase: AtomicU8::new(GpuPhaseBreadcrumb::Idle.as_u8()),
            previous_phase: AtomicU8::new(GpuPhaseBreadcrumb::Idle.as_u8()),
            transition_seq: AtomicU64::new(0),
            packed_extent: AtomicU64::new(pack_extent(0, 0)),
            effective_scale_bits: AtomicU32::new(DEFAULT_EFFECTIVE_SCALE_BITS),
            devtools_window_state: AtomicU8::new(DevToolsWindowState::Closed.as_u8()),
        }
    }

    #[inline]
    pub fn record(&self, next: GpuPhaseBreadcrumb) -> u64 {
        let prev = self.phase.swap(next.as_u8(), Ordering::AcqRel);
        self.previous_phase.store(prev, Ordering::Release);
        self.transition_seq
            .fetch_add(1, Ordering::AcqRel)
            .saturating_add(1)
    }

    #[inline]
    #[must_use]
    pub fn current(&self) -> GpuPhaseBreadcrumb {
        GpuPhaseBreadcrumb::from_u8(self.phase.load(Ordering::Acquire))
    }

    #[inline]
    #[must_use]
    pub fn previous(&self) -> GpuPhaseBreadcrumb {
        GpuPhaseBreadcrumb::from_u8(self.previous_phase.load(Ordering::Acquire))
    }

    #[inline]
    #[must_use]
    pub fn sequence(&self) -> u64 {
        self.transition_seq.load(Ordering::Acquire)
    }

    #[inline]
    pub fn set_extent(&self, width: u32, height: u32) {
        self.packed_extent
            .store(pack_extent(width, height), Ordering::Release);
    }

    #[inline]
    #[must_use]
    pub fn extent(&self) -> (u32, u32) {
        unpack_extent(self.packed_extent.load(Ordering::Acquire))
    }

    #[inline]
    pub fn set_effective_scale(&self, scale: f32) {
        let sanitized = if scale.is_finite() && scale > 0.0 {
            scale
        } else {
            1.0
        };
        self.effective_scale_bits
            .store(sanitized.to_bits(), Ordering::Release);
    }

    #[inline]
    #[must_use]
    pub fn effective_scale(&self) -> f32 {
        f32::from_bits(self.effective_scale_bits.load(Ordering::Acquire))
    }

    #[inline]
    pub fn set_devtools_window_state(&self, state: DevToolsWindowState) {
        self.devtools_window_state
            .store(state.as_u8(), Ordering::Release);
    }

    #[inline]
    #[must_use]
    pub fn devtools_window_state(&self) -> DevToolsWindowState {
        DevToolsWindowState::from_u8(self.devtools_window_state.load(Ordering::Acquire))
    }

    #[inline]
    #[must_use]
    pub fn snapshot(&self) -> DeviceLostReport {
        let (extent_width, extent_height) = self.extent();
        DeviceLostReport {
            phase: self.current(),
            previous_phase: self.previous(),
            devtools_window_state: self.devtools_window_state(),
            transition_seq: self.sequence(),
            extent_width,
            extent_height,
            effective_scale: self.effective_scale(),
        }
    }

    #[inline]
    pub fn reset(&self) {
        self.phase
            .store(GpuPhaseBreadcrumb::Idle.as_u8(), Ordering::Release);
        self.previous_phase
            .store(GpuPhaseBreadcrumb::Idle.as_u8(), Ordering::Release);
        self.transition_seq.store(0, Ordering::Release);
        self.packed_extent
            .store(pack_extent(0, 0), Ordering::Release);
        self.effective_scale_bits
            .store(DEFAULT_EFFECTIVE_SCALE_BITS, Ordering::Release);
        self.devtools_window_state
            .store(DevToolsWindowState::Closed.as_u8(), Ordering::Release);
    }
}

pub static GLOBAL_GPU_PHASE_TRACKER: AtomicGpuPhaseTracker = AtomicGpuPhaseTracker::new();

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    static GLOBAL_BREADCRUMB_TEST_LOCK: Mutex<()> = Mutex::new(());

    #[test]
    fn gpu_phase_breadcrumb_u8_roundtrip_and_unknown_fallback() {
        let all = [
            GpuPhaseBreadcrumb::Idle,
            GpuPhaseBreadcrumb::SwapchainRecreateBegin,
            GpuPhaseBreadcrumb::SwapchainRecreateEnd,
            GpuPhaseBreadcrumb::AtlasUploadBegin,
            GpuPhaseBreadcrumb::AtlasUploadEnd,
            GpuPhaseBreadcrumb::CommandBufferSubmitBegin,
            GpuPhaseBreadcrumb::CommandBufferSubmitEnd,
            GpuPhaseBreadcrumb::SwapchainAcquireBegin,
            GpuPhaseBreadcrumb::SwapchainAcquireEnd,
            GpuPhaseBreadcrumb::SwapchainPresentBegin,
            GpuPhaseBreadcrumb::SwapchainPresentEnd,
        ];
        for phase in all {
            assert_eq!(GpuPhaseBreadcrumb::from_u8(phase.as_u8()), phase);
            assert!(!phase.as_str().is_empty());
            assert_eq!(phase.to_string(), phase.as_str());
        }
        assert_eq!(GpuPhaseBreadcrumb::from_u8(255), GpuPhaseBreadcrumb::Idle);
    }

    #[test]
    fn devtools_window_state_u8_roundtrip_and_unknown_fallback() {
        let all = [
            DevToolsWindowState::Closed,
            DevToolsWindowState::Docked,
            DevToolsWindowState::Undocked,
        ];
        for state in all {
            assert_eq!(DevToolsWindowState::from_u8(state.as_u8()), state);
            assert_eq!(state.to_string(), state.as_str());
        }
        assert_eq!(
            DevToolsWindowState::from_u8(99),
            DevToolsWindowState::Closed
        );
    }

    #[test]
    fn tracker_records_phase_transitions_and_context_fields() {
        let tracker = AtomicGpuPhaseTracker::new();
        assert_eq!(tracker.current(), GpuPhaseBreadcrumb::Idle);
        assert_eq!(tracker.previous(), GpuPhaseBreadcrumb::Idle);
        assert_eq!(tracker.sequence(), 0);
        assert_eq!(tracker.extent(), (0, 0));
        assert!((tracker.effective_scale() - 1.0).abs() < f32::EPSILON);
        assert_eq!(tracker.devtools_window_state(), DevToolsWindowState::Closed);

        tracker.set_extent(1920, 1080);
        tracker.set_effective_scale(3.5);
        tracker.set_devtools_window_state(DevToolsWindowState::Docked);

        let seq1 = tracker.record(GpuPhaseBreadcrumb::SwapchainRecreateBegin);
        assert_eq!(seq1, 1);
        assert_eq!(
            tracker.current(),
            GpuPhaseBreadcrumb::SwapchainRecreateBegin
        );
        assert_eq!(tracker.previous(), GpuPhaseBreadcrumb::Idle);

        let seq2 = tracker.record(GpuPhaseBreadcrumb::SwapchainRecreateEnd);
        assert_eq!(seq2, 2);
        assert_eq!(tracker.current(), GpuPhaseBreadcrumb::SwapchainRecreateEnd);
        assert_eq!(
            tracker.previous(),
            GpuPhaseBreadcrumb::SwapchainRecreateBegin
        );

        let seq3 = tracker.record(GpuPhaseBreadcrumb::AtlasUploadBegin);
        assert_eq!(seq3, 3);
        let seq4 = tracker.record(GpuPhaseBreadcrumb::AtlasUploadEnd);
        assert_eq!(seq4, 4);
        let seq5 = tracker.record(GpuPhaseBreadcrumb::CommandBufferSubmitBegin);
        assert_eq!(seq5, 5);

        let report = DeviceLostReport::from_tracker(&tracker);
        assert_eq!(report.phase, GpuPhaseBreadcrumb::CommandBufferSubmitBegin);
        assert_eq!(report.previous_phase, GpuPhaseBreadcrumb::AtlasUploadEnd);
        assert_eq!(report.transition_seq, 5);
        assert_eq!(report.extent(), (1920, 1080));
        assert!((report.effective_scale - 3.5).abs() < f32::EPSILON);
        assert_eq!(report.devtools_window_state, DevToolsWindowState::Docked);

        let formatted = report.to_string();
        assert!(formatted.contains("CommandBufferSubmitBegin"));
        assert!(formatted.contains("previous=AtlasUploadEnd"));
        assert!(formatted.contains("seq=5"));
        assert!(formatted.contains("1920x1080"));
        assert!(formatted.contains("3.50"));
        assert!(formatted.contains("docked"));
    }

    #[test]
    fn tracker_sanitizes_non_finite_or_non_positive_effective_scale() {
        let tracker = AtomicGpuPhaseTracker::new();
        tracker.set_effective_scale(2.25);
        assert!((tracker.effective_scale() - 2.25).abs() < f32::EPSILON);

        for invalid in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, 0.0, -2.0] {
            tracker.set_effective_scale(invalid);
            assert!((tracker.effective_scale() - 1.0).abs() < f32::EPSILON);
        }
    }

    #[test]
    fn tracker_is_lock_free_under_concurrent_updates() {
        let tracker = Arc::new(AtomicGpuPhaseTracker::new());
        let mut handles = Vec::new();
        for tid in 0..4u32 {
            let shared = Arc::clone(&tracker);
            handles.push(std::thread::spawn(move || {
                for step in 0..200u32 {
                    let phase = match (tid + step) % 6 {
                        0 => GpuPhaseBreadcrumb::SwapchainRecreateBegin,
                        1 => GpuPhaseBreadcrumb::SwapchainRecreateEnd,
                        2 => GpuPhaseBreadcrumb::AtlasUploadBegin,
                        3 => GpuPhaseBreadcrumb::AtlasUploadEnd,
                        4 => GpuPhaseBreadcrumb::CommandBufferSubmitBegin,
                        _ => GpuPhaseBreadcrumb::CommandBufferSubmitEnd,
                    };
                    shared.record(phase);
                    shared.set_extent(640 + step, 360 + tid);
                    shared.set_effective_scale(1.0 + f32::from((step % 4) as u8));
                    shared.set_devtools_window_state(match step % 3 {
                        0 => DevToolsWindowState::Closed,
                        1 => DevToolsWindowState::Docked,
                        _ => DevToolsWindowState::Undocked,
                    });
                    let snap = shared.snapshot();
                    assert!(snap.effective_scale.is_finite() && snap.effective_scale > 0.0);
                }
            }));
        }
        for handle in handles {
            handle.join().expect("worker thread completed");
        }
        assert_eq!(tracker.sequence(), 800);
    }

    #[test]
    fn device_lost_error_formats_global_breadcrumb_context() {
        let _guard = GLOBAL_BREADCRUMB_TEST_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        GpuPhaseBreadcrumb::reset();
        GpuPhaseBreadcrumb::set_extent(1280, 720);
        GpuPhaseBreadcrumb::set_effective_scale(4.0);
        GpuPhaseBreadcrumb::set_devtools_window_state(DevToolsWindowState::Undocked);
        GpuPhaseBreadcrumb::record(GpuPhaseBreadcrumb::SwapchainRecreateBegin);

        let err = crate::device::GpuError::DeviceLost;
        let structured = err
            .device_lost_report()
            .expect("DeviceLost yields structured report");
        assert_eq!(structured.phase, GpuPhaseBreadcrumb::SwapchainRecreateBegin);
        assert_eq!(structured.extent(), (1280, 720));
        assert!((structured.effective_scale - 4.0).abs() < f32::EPSILON);
        assert_eq!(
            structured.devtools_window_state,
            DevToolsWindowState::Undocked
        );

        let display = err.to_string();
        assert!(display.contains("VK_ERROR_DEVICE_LOST"));
        assert!(display.contains("SwapchainRecreateBegin"));
        assert!(display.contains("1280x720"));
        assert!(display.contains("4.00"));
        assert!(display.contains("undocked"));

        let diag = err.diagnostic_report();
        assert!(diag.contains("GPU phase breadcrumb: SwapchainRecreateBegin"));
        assert!(diag.contains("Swapchain extent: 1280x720"));
        assert!(diag.contains("Effective scale: 4.00"));
        assert!(diag.contains("DevTools window state: undocked"));

        assert!(
            crate::device::GpuError::Allocation("oom".into())
                .device_lost_report()
                .is_none()
        );
        GpuPhaseBreadcrumb::reset();
    }
}
