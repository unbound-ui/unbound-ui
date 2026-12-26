use std::time::{Duration, Instant};

pub const REFRESH_120: Duration = Duration::from_nanos(8_333_333);

pub const REFRESH_60: Duration = Duration::from_nanos(16_666_667);

pub const DEFAULT_DISPLAY_REFRESH_HZ: f32 = 60.0;

pub const MIN_DISPLAY_REFRESH_HZ: f32 = 24.0;

pub const MAX_DISPLAY_REFRESH_HZ: f32 = 1000.0;

pub const MIN_FPS_LIMIT: u32 = 10;

pub const IDLE_FPS_LIMIT: u32 = 10;

pub const DEFAULT_INTERACTIVE_FPS_CAP: u32 = 240;

const MAX_MEASURED_PRESENT_FPS: f32 = 8000.0;

pub const DEFAULT_INTERACTIVE_TAIL_MS: u64 = 150;

pub const HIGH_RES_SPIN_LEAD_MAX: Duration = Duration::from_micros(400);

pub const SPIN_LEAD: Duration = Duration::from_micros(1200);

const MIN_SPIN_INTERVAL: Duration = Duration::from_millis(2);

const IDLE_WAKE_GAP_SECS: f32 = 0.25;

#[must_use]
pub fn clamp_display_refresh_hz(raw_hz: f32) -> Option<f32> {
    if !raw_hz.is_finite() || raw_hz <= 1.0 {
        return None;
    }
    Some(raw_hz.clamp(MIN_DISPLAY_REFRESH_HZ, MAX_DISPLAY_REFRESH_HZ))
}

#[must_use]
pub fn resolve_display_refresh_hz(raw_hz: Option<f32>) -> f32 {
    raw_hz
        .and_then(clamp_display_refresh_hz)
        .unwrap_or(DEFAULT_DISPLAY_REFRESH_HZ)
}

#[must_use]
pub fn initial_refresh_hz_from_interval(refresh: Duration) -> f32 {
    if refresh.is_zero() {
        DEFAULT_DISPLAY_REFRESH_HZ
    } else {
        let hz = (1_000_000_000.0_f64 / (refresh.as_nanos().max(1) as f64)) as f32;
        resolve_display_refresh_hz(Some(hz))
    }
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum FrameRateCap {
    #[default]
    MatchDisplay,
    Fixed(u32),
    Unlimited,
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum InteractiveFrameRateCap {
    MatchDisplay,
    FollowInputWithCap(u32),
    #[default]
    Unlimited,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct FramePacingConfig {
    pub base_cap: FrameRateCap,
    pub low_latency_interaction: bool,
    pub interactive_cap: InteractiveFrameRateCap,
    pub interactive_tail_ms: u64,
    pub present_sync_mode: unbound_gpu::PresentSyncMode,
    pub unfocused_idle_fps: Option<u32>,
    pub idle_grace_ms: u64,
    pub suspend_when_occluded: bool,
    pub suspend_when_minimized: bool,
}

impl Default for FramePacingConfig {
    fn default() -> Self {
        Self {
            base_cap: FrameRateCap::MatchDisplay,
            low_latency_interaction: true,
            interactive_cap: InteractiveFrameRateCap::default(),
            interactive_tail_ms: DEFAULT_INTERACTIVE_TAIL_MS,
            present_sync_mode: unbound_gpu::PresentSyncMode::Auto,
            unfocused_idle_fps: None,
            idle_grace_ms: 500,
            suspend_when_occluded: true,
            suspend_when_minimized: true,
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub struct FramePacingTelemetry {
    pub display_refresh_hz: f32,
    pub effective_cap_hz: Option<f32>,
    pub throttle_state: RenderThrottleState,
    pub present_sync_mode: unbound_gpu::PresentSyncMode,
    pub actual_present_mode: Option<unbound_gpu::PresentMode>,
    pub interactive_boost_active: bool,
    pub measured_present_fps: f32,
    pub gpu_frame_ms: Option<f32>,
    pub gpu_blur_pass_ms: Option<f32>,
    pub gpu_timestamp_supported: bool,
    pub gpu_sample_seq: u64,
    pub cpu_frame_ms: f32,
}

impl Default for FramePacingTelemetry {
    fn default() -> Self {
        Self {
            display_refresh_hz: DEFAULT_DISPLAY_REFRESH_HZ,
            effective_cap_hz: Some(DEFAULT_DISPLAY_REFRESH_HZ),
            throttle_state: RenderThrottleState::Active,
            present_sync_mode: unbound_gpu::PresentSyncMode::Auto,
            actual_present_mode: None,
            interactive_boost_active: false,
            measured_present_fps: 0.0,
            gpu_frame_ms: None,
            gpu_blur_pass_ms: None,
            gpu_timestamp_supported: false,
            gpu_sample_seq: 0,
            cpu_frame_ms: 0.0,
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum PresentSync {
    WaitForPresent,
    Immediate,
    Suspended,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Default)]
pub struct PresentWaitPolicy {
    pub has_present_wait: bool,
    pub has_maintenance1: bool,
}

impl PresentWaitPolicy {
    #[must_use]
    pub fn from_extensions(extensions: &[String]) -> Self {
        let has = |name: &str| extensions.iter().any(|e| e == name);
        Self {
            has_present_wait: has("VK_KHR_present_wait"),
            has_maintenance1: has("VK_EXT_swapchain_maintenance1"),
        }
    }

    #[must_use]
    pub const fn sync(&self) -> PresentSync {
        if self.has_present_wait {
            PresentSync::WaitForPresent
        } else {
            PresentSync::Immediate
        }
    }

    #[must_use]
    pub const fn can_wait_for_present(&self) -> bool {
        self.has_present_wait
    }
}

#[must_use]
#[expect(deprecated)]
pub fn renderer_present_config(
    extensions: &[String],
    allow_tearing: bool,
) -> unbound_gpu::PresentConfig {
    unbound_gpu::PresentConfig::from_capabilities(extensions, allow_tearing)
}

#[must_use]
pub fn renderer_present_config_for_sync(
    extensions: &[String],
    sync_mode: unbound_gpu::PresentSyncMode,
) -> unbound_gpu::PresentConfig {
    unbound_gpu::PresentConfig::from_sync_mode(extensions, sync_mode)
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum RenderThrottleState {
    Active,
    ThrottledFps(u32),
    Suspended,
}

impl RenderThrottleState {
    #[allow(non_upper_case_globals)]
    pub const FullSpeed: Self = Self::Active;
    #[allow(non_upper_case_globals)]
    pub const PausedZeroCost: Self = Self::Suspended;
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct RenderThrottlePolicy {
    pub active_fps: u32,
    pub unfocused_idle_fps: Option<u32>,
    pub idle_grace_ms: u64,
    pub suspend_when_occluded: bool,
    pub suspend_when_minimized: bool,
}

impl Default for RenderThrottlePolicy {
    fn default() -> Self {
        Self {
            active_fps: 60,
            unfocused_idle_fps: None,
            idle_grace_ms: 500,
            suspend_when_occluded: true,
            suspend_when_minimized: true,
        }
    }
}

#[inline]
const fn interval_from_fps(fps: u32) -> Duration {
    if fps == 0 {
        Duration::ZERO
    } else {
        let nanos = 1_000_000_000u64 / (fps as u64);
        Duration::from_nanos(if nanos == 0 { 1 } else { nanos })
    }
}

#[inline]
fn interval_from_hz(hz: f32) -> Duration {
    if !hz.is_finite() || hz <= 0.0 {
        return Duration::ZERO;
    }
    let nanos = (1_000_000_000.0_f64 / f64::from(hz)).round().max(1.0) as u64;
    Duration::from_nanos(nanos)
}

#[inline]
fn fps_from_interval(interval: Duration) -> u32 {
    if interval.is_zero() {
        return 0;
    }
    let nanos = interval.as_nanos().max(1) as u64;
    ((1_000_000_000u64 + nanos / 2) / nanos).max(1) as u32
}

#[inline]
fn hz_from_interval(interval: Duration) -> Option<f32> {
    if interval.is_zero() {
        return None;
    }
    let nanos = interval.as_nanos().max(1) as f64;
    clamp_display_refresh_hz((1_000_000_000.0_f64 / nanos) as f32)
}

#[inline]
fn max_cap_hz(a: Option<f32>, b: Option<f32>) -> Option<f32> {
    match (a, b) {
        (Some(lhs), Some(rhs)) => Some(lhs.max(rhs)),
        _ => None,
    }
}

#[derive(Copy, Clone, Debug)]
pub struct FramePacer {
    config: FramePacingConfig,
    display_refresh_hz: f32,
    last_present: Option<Instant>,
    last_effective_interval: Option<Duration>,
    pending_frame: bool,
    visible: bool,
    animating: bool,
    focused: bool,
    occluded: bool,
    minimized: bool,
    last_activity: Option<Instant>,
    last_interaction: Option<Instant>,
    high_res_timer_available: bool,
    actual_present_mode: Option<unbound_gpu::PresentMode>,
    last_real_present: Option<Instant>,
    measured_present_fps: f32,
    gpu_frame_ms: Option<f32>,
    gpu_blur_pass_ms: Option<f32>,
    gpu_timestamp_supported: bool,
    gpu_sample_seq: u64,
    cpu_frame_ms: f32,
    headroom_origin: Instant,
    headroom: crate::headroom::FrameHeadroomMonitor,
}

impl FramePacer {
    #[must_use]
    pub fn with_config(config: FramePacingConfig, display_refresh_hz: f32) -> Self {
        Self {
            config,
            display_refresh_hz: resolve_display_refresh_hz(Some(display_refresh_hz)),
            last_present: None,
            last_effective_interval: None,
            pending_frame: false,
            visible: true,
            animating: true,
            focused: true,
            occluded: false,
            minimized: false,
            last_activity: None,
            last_interaction: None,
            high_res_timer_available: false,
            actual_present_mode: None,
            last_real_present: None,
            measured_present_fps: 0.0,
            gpu_frame_ms: None,
            gpu_blur_pass_ms: None,
            gpu_timestamp_supported: false,
            gpu_sample_seq: 0,
            cpu_frame_ms: 0.0,
            headroom_origin: Instant::now(),
            headroom: crate::headroom::FrameHeadroomMonitor::new(),
        }
    }

    #[must_use]
    pub fn new(interval: Duration) -> Self {
        let display_hz = hz_from_interval(interval).unwrap_or(DEFAULT_DISPLAY_REFRESH_HZ);
        let base_cap = if interval.is_zero() {
            FrameRateCap::Unlimited
        } else {
            FrameRateCap::Fixed(fps_from_interval(interval).max(MIN_FPS_LIMIT))
        };
        Self::with_config(
            FramePacingConfig {
                base_cap,
                ..FramePacingConfig::default()
            },
            display_hz,
        )
    }

    #[must_use]
    pub fn at_120_hz() -> Self {
        Self::new(REFRESH_120)
    }

    #[must_use]
    pub fn at_60_hz() -> Self {
        Self::new(REFRESH_60)
    }

    pub fn set_pacing_config(&mut self, config: FramePacingConfig) {
        self.config = config;
    }

    #[must_use]
    pub const fn pacing_config(&self) -> FramePacingConfig {
        self.config
    }

    pub fn set_display_refresh_hz(&mut self, refresh_hz: f32) {
        self.display_refresh_hz = resolve_display_refresh_hz(Some(refresh_hz));
    }

    #[must_use]
    pub const fn display_refresh_hz(&self) -> f32 {
        self.display_refresh_hz
    }

    pub fn set_high_res_timer_available(&mut self, available: bool) {
        self.high_res_timer_available = available;
    }

    #[must_use]
    pub const fn high_res_timer_available(&self) -> bool {
        self.high_res_timer_available
    }

    pub fn set_actual_present_mode(&mut self, mode: Option<unbound_gpu::PresentMode>) {
        self.actual_present_mode = mode;
    }

    #[must_use]
    pub fn base_cap_hz(&self) -> Option<f32> {
        let raw = match self.config.base_cap {
            FrameRateCap::MatchDisplay => Some(self.display_refresh_hz),
            FrameRateCap::Fixed(fps) => Some(fps.max(MIN_FPS_LIMIT) as f32),
            FrameRateCap::Unlimited => None,
        };
        if self.config.present_sync_mode.is_strict_vsync() {
            Some(raw.map_or(self.display_refresh_hz, |hz| {
                hz.min(self.display_refresh_hz)
            }))
        } else {
            raw
        }
    }

    #[must_use]
    pub fn interval(&self) -> Duration {
        match self.base_cap_hz() {
            Some(hz) => interval_from_hz(hz),
            None => Duration::ZERO,
        }
    }

    pub fn set_fps_limit(&mut self, fps: u32) {
        self.config.base_cap = if fps == 0 {
            FrameRateCap::Unlimited
        } else {
            FrameRateCap::Fixed(fps.max(MIN_FPS_LIMIT))
        };
    }

    pub fn set_throttle_policy(&mut self, policy: RenderThrottlePolicy) {
        self.set_fps_limit(policy.active_fps);
        self.config.unfocused_idle_fps = policy.unfocused_idle_fps;
        self.config.idle_grace_ms = policy.idle_grace_ms;
        self.config.suspend_when_occluded = policy.suspend_when_occluded;
        self.config.suspend_when_minimized = policy.suspend_when_minimized;
    }

    #[must_use]
    pub fn throttle_policy(&self) -> RenderThrottlePolicy {
        RenderThrottlePolicy {
            active_fps: self.fps_limit(),
            unfocused_idle_fps: self.config.unfocused_idle_fps,
            idle_grace_ms: self.config.idle_grace_ms,
            suspend_when_occluded: self.config.suspend_when_occluded,
            suspend_when_minimized: self.config.suspend_when_minimized,
        }
    }

    pub fn set_focused(&mut self, focused: bool) {
        let regained = !self.focused && focused;
        self.focused = focused;
        if regained {
            self.last_present = None;
        }
    }

    #[must_use]
    pub const fn is_focused(&self) -> bool {
        self.focused
    }

    pub fn set_occluded(&mut self, occluded: bool) {
        let changed = self.occluded != occluded;
        self.occluded = occluded;
        if changed && (occluded || self.config.suspend_when_occluded) {
            self.last_present = None;
        }
    }

    #[must_use]
    pub const fn is_occluded(&self) -> bool {
        self.occluded
    }

    pub fn set_minimized(&mut self, minimized: bool) {
        let changed = self.minimized != minimized;
        self.minimized = minimized;
        if changed && (minimized || self.config.suspend_when_minimized) {
            self.last_present = None;
        }
    }

    #[must_use]
    pub const fn is_minimized(&self) -> bool {
        self.minimized
    }

    pub fn note_activity(&mut self, now: Instant) {
        self.last_activity = Some(now);
    }

    pub fn note_dirty(&mut self) {
        self.pending_frame = true;
    }

    pub fn note_interaction(&mut self, now: Instant) {
        self.pending_frame = true;
        self.last_activity = Some(now);
        self.last_interaction = Some(now);
    }

    pub fn request_frame(&mut self, now: Instant) {
        self.pending_frame = true;
        self.last_activity = Some(now);
    }

    pub fn clear_pending_frame(&mut self) {
        self.pending_frame = false;
    }

    #[must_use]
    pub const fn pending_frame(&self) -> bool {
        self.pending_frame
    }

    #[must_use]
    pub const fn has_scheduled_work(&self) -> bool {
        self.animating || self.pending_frame
    }

    #[must_use]
    pub const fn last_present(&self) -> Option<Instant> {
        self.last_present
    }

    #[must_use]
    pub fn is_interactive_boost_active(&self, now: Instant) -> bool {
        if !self.config.low_latency_interaction
            || self.throttle_state(now) != RenderThrottleState::Active
        {
            return false;
        }
        let tail = Duration::from_millis(self.config.interactive_tail_ms);
        self.last_interaction
            .is_some_and(|last| now.saturating_duration_since(last) < tail)
    }

    #[must_use]
    pub const fn is_suspended(&self) -> bool {
        !self.visible
            || (self.minimized && self.config.suspend_when_minimized)
            || (self.occluded && self.config.suspend_when_occluded)
    }

    #[must_use]
    pub fn throttle_state(&self, now: Instant) -> RenderThrottleState {
        if self.is_suspended() {
            return RenderThrottleState::Suspended;
        }
        if self.focused {
            return RenderThrottleState::Active;
        }
        let Some(idle_fps) = self.config.unfocused_idle_fps else {
            return RenderThrottleState::Active;
        };
        let grace = Duration::from_millis(self.config.idle_grace_ms);
        let in_grace = self
            .last_activity
            .is_some_and(|last| now.saturating_duration_since(last) < grace);
        if in_grace {
            RenderThrottleState::Active
        } else {
            RenderThrottleState::ThrottledFps(idle_fps.max(1))
        }
    }

    #[must_use]
    pub fn effective_cap_hz(&self, now: Instant) -> Option<f32> {
        match self.throttle_state(now) {
            RenderThrottleState::Suspended => Some(0.0),
            RenderThrottleState::ThrottledFps(fps) => {
                let hz = fps.max(1) as f32;
                if self.config.present_sync_mode.is_strict_vsync() {
                    Some(hz.min(self.display_refresh_hz))
                } else {
                    Some(hz)
                }
            }
            RenderThrottleState::Active => {
                let raw_base = match self.config.base_cap {
                    FrameRateCap::MatchDisplay => Some(self.display_refresh_hz),
                    FrameRateCap::Fixed(fps) => Some(fps.max(MIN_FPS_LIMIT) as f32),
                    FrameRateCap::Unlimited => None,
                };
                let active = if self.is_interactive_boost_active(now) {
                    let interactive_target = match self.config.interactive_cap {
                        InteractiveFrameRateCap::MatchDisplay => Some(self.display_refresh_hz),
                        InteractiveFrameRateCap::FollowInputWithCap(cap) => {
                            Some(cap.max(MIN_FPS_LIMIT) as f32)
                        }
                        InteractiveFrameRateCap::Unlimited => None,
                    };
                    max_cap_hz(raw_base, interactive_target)
                } else {
                    raw_base
                };
                if self.config.present_sync_mode.is_strict_vsync() {
                    Some(active.map_or(self.display_refresh_hz, |hz| {
                        hz.min(self.display_refresh_hz)
                    }))
                } else {
                    active
                }
            }
        }
    }

    #[must_use]
    pub fn effective_interval(&self, now: Instant) -> Option<Duration> {
        match self.throttle_state(now) {
            RenderThrottleState::Suspended => None,
            RenderThrottleState::ThrottledFps(fps) => {
                if self.config.present_sync_mode.is_strict_vsync() {
                    let hz = (fps.max(1) as f32).min(self.display_refresh_hz);
                    Some(interval_from_hz(hz))
                } else {
                    Some(interval_from_fps(fps.max(1)))
                }
            }
            RenderThrottleState::Active => match self.effective_cap_hz(now) {
                None => Some(Duration::ZERO),
                Some(hz) => Some(interval_from_hz(hz)),
            },
        }
    }

    #[must_use]
    pub fn telemetry(&self, now: Instant) -> FramePacingTelemetry {
        FramePacingTelemetry {
            display_refresh_hz: self.display_refresh_hz,
            effective_cap_hz: self.effective_cap_hz(now),
            throttle_state: self.throttle_state(now),
            present_sync_mode: self.config.present_sync_mode,
            actual_present_mode: self.actual_present_mode,
            interactive_boost_active: self.is_interactive_boost_active(now),
            measured_present_fps: self.measured_present_fps,
            gpu_frame_ms: self.gpu_frame_ms,
            gpu_blur_pass_ms: self.gpu_blur_pass_ms,
            gpu_timestamp_supported: self.gpu_timestamp_supported,
            gpu_sample_seq: self.gpu_sample_seq,
            cpu_frame_ms: self.cpu_frame_ms,
        }
    }

    pub fn set_gpu_timestamp_supported(&mut self, supported: bool) {
        self.gpu_timestamp_supported = supported;
        if !supported {
            self.gpu_frame_ms = None;
            self.gpu_blur_pass_ms = None;
        }
    }

    pub fn record_active_frame_timing_at(
        &mut self,
        now: Instant,
        cpu_frame_ms: f32,
        gpu_timing: Option<unbound_gpu::LightweightGpuTiming>,
        timestamp_supported: bool,
    ) {
        self.cpu_frame_ms = if cpu_frame_ms.is_finite() {
            cpu_frame_ms.max(0.0)
        } else {
            0.0
        };
        self.gpu_timestamp_supported = timestamp_supported;
        if !timestamp_supported {
            self.gpu_frame_ms = None;
            self.gpu_blur_pass_ms = None;
        } else if let Some(sample) = gpu_timing
            && sample.timestamp_query_supported
            && sample.sample_seq > self.gpu_sample_seq
        {
            self.gpu_frame_ms = Some(sample.frame_ms);
            self.gpu_blur_pass_ms = sample.blur_pass_ms;
            self.gpu_sample_seq = sample.sample_seq;
        }

        let throttled_exempt = matches!(
            self.throttle_state(now),
            RenderThrottleState::Suspended | RenderThrottleState::ThrottledFps(_)
        );
        let now_ms = now
            .saturating_duration_since(self.headroom_origin)
            .as_millis()
            .min(u128::from(u64::MAX)) as u64;
        self.headroom
            .record_active_frame(crate::headroom::FrameHeadroomSample {
                cpu_frame_ms: self.cpu_frame_ms,
                gpu_frame_ms: self.gpu_frame_ms,
                gpu_blur_pass_ms: self.gpu_blur_pass_ms,
                gpu_timestamp_supported: self.gpu_timestamp_supported,
                gpu_sample_seq: self.gpu_sample_seq,
                effective_cap_hz: self.effective_cap_hz(now),
                display_refresh_hz: self.display_refresh_hz,
                throttled_exempt,
                now_ms,
            });
    }

    pub fn record_active_frame_timing(
        &mut self,
        cpu_frame_ms: f32,
        gpu_timing: Option<unbound_gpu::LightweightGpuTiming>,
        timestamp_supported: bool,
    ) {
        self.record_active_frame_timing_at(
            Instant::now(),
            cpu_frame_ms,
            gpu_timing,
            timestamp_supported,
        );
    }

    #[must_use]
    pub fn frame_headroom(&self, now: Instant) -> crate::headroom::FrameHeadroomSnapshot {
        let throttled_exempt = matches!(
            self.throttle_state(now),
            RenderThrottleState::Suspended | RenderThrottleState::ThrottledFps(_)
        );
        let now_ms = now
            .saturating_duration_since(self.headroom_origin)
            .as_millis()
            .min(u128::from(u64::MAX)) as u64;
        let budget_ms = crate::headroom::FrameHeadroomSample {
            cpu_frame_ms: self.cpu_frame_ms,
            gpu_frame_ms: self.gpu_frame_ms,
            gpu_blur_pass_ms: self.gpu_blur_pass_ms,
            gpu_timestamp_supported: self.gpu_timestamp_supported,
            gpu_sample_seq: self.gpu_sample_seq,
            effective_cap_hz: self.effective_cap_hz(now),
            display_refresh_hz: self.display_refresh_hz,
            throttled_exempt,
            now_ms,
        }
        .effective_budget_ms();
        self.headroom
            .snapshot_at(now_ms, budget_ms, throttled_exempt)
    }

    #[must_use]
    pub fn fps_limit(&self) -> u32 {
        match self.base_cap_hz() {
            None => 0,
            Some(hz) => (hz.round() as u32).max(MIN_FPS_LIMIT),
        }
    }

    pub fn set_animating(&mut self, animating: bool) {
        self.animating = animating;
    }

    #[must_use]
    pub const fn animating(&self) -> bool {
        self.animating
    }

    pub fn set_visible(&mut self, visible: bool) {
        self.visible = visible;
        if !visible {
            self.last_present = None;
        }
    }

    #[must_use]
    pub const fn is_visible(&self) -> bool {
        self.visible
    }

    #[must_use]
    pub fn spin_lead_for_interval(&self, interval: Duration) -> Duration {
        if interval <= MIN_SPIN_INTERVAL {
            return Duration::ZERO;
        }
        if self.high_res_timer_available {
            HIGH_RES_SPIN_LEAD_MAX.min(interval / 10)
        } else {
            SPIN_LEAD
        }
    }

    fn advance_phase(&mut self, now: Instant) {
        let interval = self
            .effective_interval(now)
            .unwrap_or_else(|| self.interval());
        let interval_jumped = self
            .last_effective_interval
            .is_some_and(|prev| prev != interval);
        self.last_effective_interval = Some(interval);

        self.last_present = Some(match self.last_present {
            Some(previous) if !interval.is_zero() && !interval_jumped => {
                let next = previous + interval;
                if now > next + interval { now } else { next }
            }
            _ => now,
        });
    }

    pub fn on_present(&mut self, now: Instant) {
        self.pending_frame = false;

        if let Some(prev_real) = self.last_real_present {
            let dt_secs = now.saturating_duration_since(prev_real).as_secs_f32();
            if dt_secs > 0.000_05 && dt_secs <= IDLE_WAKE_GAP_SECS {
                let instant_fps = (1.0 / dt_secs).min(MAX_MEASURED_PRESENT_FPS);
                if self.measured_present_fps <= 0.0 {
                    self.measured_present_fps = instant_fps;
                } else {
                    const ALPHA: f32 = 0.18;
                    self.measured_present_fps += (instant_fps - self.measured_present_fps) * ALPHA;
                }
            }
        }
        self.last_real_present = Some(now);
        self.advance_phase(now);
    }

    pub fn on_skipped_present(&mut self, now: Instant) {
        self.pending_frame = false;
        self.advance_phase(now);
    }

    #[must_use]
    pub fn next_deadline(&self, now: Instant) -> Option<Instant> {
        if !self.has_scheduled_work() {
            return None;
        }
        let interval = self.effective_interval(now)?;
        let Some(last) = self.last_present else {
            return Some(now);
        };
        Some((last + interval).max(now))
    }

    #[must_use]
    pub fn next_wake(&self, now: Instant) -> Option<Instant> {
        let interval = self.effective_interval(now)?;
        let deadline = self.next_deadline(now)?;
        let lead = self.spin_lead_for_interval(interval);
        if lead.is_zero() {
            return Some(deadline);
        }
        Some(deadline.checked_sub(lead).unwrap_or(now))
    }

    #[must_use]
    pub fn within_spin_lead(&self, now: Instant) -> bool {
        if !self.has_scheduled_work() {
            return false;
        }
        let Some(interval) = self.effective_interval(now) else {
            return false;
        };
        let Some(last) = self.last_present else {
            return false;
        };
        let lead = self.spin_lead_for_interval(interval);
        if lead.is_zero() {
            return false;
        }
        let deadline = last + interval;
        now < deadline && deadline.saturating_duration_since(now) <= lead
    }

    #[must_use]
    pub fn spin_to_deadline(&self) -> Instant {
        let Some(last) = self.last_present else {
            return Instant::now();
        };
        let mut now = Instant::now();
        let Some(interval) = self.effective_interval(now) else {
            return now;
        };
        let deadline = last + interval;
        while now < deadline {
            std::hint::spin_loop();
            now = Instant::now();
        }
        now
    }

    #[must_use]
    pub fn should_render(&self, now: Instant) -> bool {
        if !self.has_scheduled_work() {
            return false;
        }
        let Some(interval) = self.effective_interval(now) else {
            return false;
        };
        match self.last_present {
            None => true,
            Some(last) => now.saturating_duration_since(last) >= interval,
        }
    }

    pub fn request_immediate(&mut self, now: Instant) {
        self.pending_frame = true;
        self.last_activity = Some(now);
        let interval = self
            .effective_interval(now)
            .unwrap_or_else(|| self.interval());
        self.last_present = if interval.is_zero() {
            Some(now)
        } else {
            now.checked_sub(interval)
        };
    }
}

#[must_use]
pub fn evaluate_window_render_gate(
    pacer: &mut FramePacer,
    redraw_requested: bool,
    app_wake_due: bool,
    now: Instant,
) -> bool {
    if redraw_requested {
        pacer.request_frame(now);
    }
    if app_wake_due {
        pacer.note_dirty();
    }
    pacer.should_render(now)
}

#[must_use]
pub fn apply_frame_pacing_context_sync(
    pacer: &mut FramePacer,
    pending_config: Option<FramePacingConfig>,
    interactive_notified: bool,
    actual_present_mode: Option<unbound_gpu::PresentMode>,
    now: Instant,
) -> bool {
    let mut needs_swapchain_recreate = false;
    if let Some(new_cfg) = pending_config {
        let prev_sync = pacer.pacing_config().present_sync_mode;
        pacer.set_pacing_config(new_cfg);
        if prev_sync.needs_swapchain_recreate(new_cfg.present_sync_mode) {
            pacer.note_dirty();
            needs_swapchain_recreate = true;
        }
    }
    if interactive_notified {
        pacer.note_interaction(now);
    }
    pacer.set_actual_present_mode(actual_present_mode);
    needs_swapchain_recreate
}

#[must_use]
pub fn compute_global_next_wake<'a>(
    pacers: impl IntoIterator<Item = &'a FramePacer>,
    app_next_wake: Option<Instant>,
    now: Instant,
) -> Option<Instant> {
    let mut has_unsuspended = false;
    let mut platform_deadline: Option<Instant> = None;
    for p in pacers {
        if !p.is_suspended() {
            has_unsuspended = true;
            if let Some(wake) = p.next_wake(now) {
                platform_deadline = Some(platform_deadline.map_or(wake, |cur| cur.min(wake)));
            }
        }
    }
    let effective_app_wake = app_next_wake.filter(|&timer| {
        if timer > now {
            has_unsuspended
        } else {
            has_unsuspended && platform_deadline.is_none()
        }
    });
    match (platform_deadline, effective_app_wake) {
        (Some(frame), Some(timer)) => Some(frame.min(timer)),
        (frame, timer) => frame.or(timer),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use unbound_gpu::{PresentMode, PresentSyncMode};

    #[test]
    fn present_wait_is_preferred_when_the_extension_exists() {
        let policy = PresentWaitPolicy {
            has_present_wait: true,
            has_maintenance1: true,
        };
        assert_eq!(policy.sync(), PresentSync::WaitForPresent);
        assert!(policy.can_wait_for_present());
    }

    #[test]
    fn the_policy_is_derived_from_the_extension_list() {
        let extensions = vec![
            "VK_KHR_swapchain".to_string(),
            "VK_KHR_present_wait".to_string(),
        ];
        let policy = PresentWaitPolicy::from_extensions(&extensions);
        assert!(policy.has_present_wait);
        assert!(!policy.has_maintenance1);
        assert_eq!(policy.sync(), PresentSync::WaitForPresent);
    }

    #[test]
    fn the_platform_and_the_renderer_agree_on_the_present_mode() {
        let extensions = vec![
            "VK_KHR_swapchain".to_string(),
            "VK_EXT_swapchain_maintenance1".to_string(),
            "VK_KHR_present_wait".to_string(),
        ];
        let policy = PresentWaitPolicy::from_extensions(&extensions);
        let config = renderer_present_config(&extensions, false);
        assert_eq!(policy.sync(), PresentSync::WaitForPresent);
        assert_eq!(config.mode, PresentMode::FifoLatestReady);
        assert!(config.present_fence);
        assert!(config.wait_for_present);

        let sync_cfg = renderer_present_config_for_sync(&extensions, PresentSyncMode::StrictVSync);
        assert_eq!(sync_cfg.mode, PresentMode::Fifo);
        assert!(sync_cfg.wait_for_present);
    }

    #[test]
    fn without_any_extension_the_policy_falls_back_to_immediate() {
        let policy = PresentWaitPolicy::from_extensions(&[]);
        assert_eq!(policy.sync(), PresentSync::Immediate);
        assert!(!policy.can_wait_for_present());
    }

    #[test]
    fn fps_limits_are_clamped_and_zero_means_unlimited() {
        let mut pacer = FramePacer::at_120_hz();
        pacer.set_fps_limit(5);
        assert_eq!(pacer.fps_limit(), MIN_FPS_LIMIT, "5 must clamp to 10");
        pacer.set_fps_limit(IDLE_FPS_LIMIT);
        assert_eq!(pacer.fps_limit(), IDLE_FPS_LIMIT);
        pacer.set_fps_limit(144);
        assert_eq!(pacer.fps_limit(), 144);
        pacer.set_fps_limit(0);
        assert_eq!(pacer.fps_limit(), 0);
        let now = Instant::now();
        pacer.on_present(now);
        assert!(pacer.should_render(now), "unlimited renders immediately");
        assert_eq!(pacer.next_deadline(now), Some(now));
    }

    #[test]
    fn the_pacer_waits_for_the_refresh_interval() {
        let mut pacer = FramePacer::at_120_hz();
        let now = Instant::now();
        assert!(
            pacer.should_render(now),
            "the first frame is due immediately"
        );
        pacer.on_present(now);
        assert!(!pacer.should_render(now + Duration::from_millis(2)));
        assert!(pacer.should_render(now + Duration::from_millis(9)));
    }

    #[test]
    fn a_hidden_window_never_renders() {
        let mut pacer = FramePacer::at_120_hz();
        pacer.set_visible(false);
        assert!(!pacer.should_render(Instant::now()));
        assert!(pacer.next_deadline(Instant::now()).is_none());
    }

    #[test]
    fn hard_sync_request_immediate_bypasses_cadence() {
        let mut pacer = FramePacer::at_120_hz();
        let now = Instant::now();
        pacer.on_present(now);
        assert!(!pacer.should_render(now + Duration::from_millis(1)));
        pacer.request_immediate(now + Duration::from_millis(1));
        assert!(pacer.should_render(now + Duration::from_millis(1)));
    }

    #[test]
    fn the_next_deadline_follows_the_refresh_rate() {
        let mut pacer = FramePacer::new(REFRESH_60);
        let now = Instant::now();
        pacer.on_present(now);
        let deadline = pacer.next_deadline(now).expect("deadline");
        let delta = deadline.duration_since(now);
        assert!(
            delta > REFRESH_60 - Duration::from_micros(1)
                && delta < REFRESH_60 + Duration::from_micros(1),
            "deadline drifted by {delta:?}"
        );
    }

    #[test]
    fn a_late_wake_up_does_not_accumulate_into_a_frame_rate_deficit() {
        let mut pacer = FramePacer::new(REFRESH_120);
        let start = Instant::now();
        pacer.on_present(start);
        pacer.on_present(start + REFRESH_120 + Duration::from_micros(500));
        assert_eq!(
            pacer.next_deadline(start).expect("deadline"),
            start + REFRESH_120 * 2
        );
    }

    #[test]
    fn a_hitch_restarts_the_phase_instead_of_catching_up() {
        let mut pacer = FramePacer::new(REFRESH_120);
        let start = Instant::now();
        pacer.on_present(start);
        let late = start + REFRESH_120 * 3;
        pacer.on_present(late);
        assert_eq!(pacer.next_deadline(late), Some(late + REFRESH_120));
    }

    #[test]
    fn the_event_loop_wakes_early_enough_to_spin() {
        let mut pacer = FramePacer::new(REFRESH_60);
        let now = Instant::now();
        pacer.on_present(now);
        let deadline = pacer.next_deadline(now).expect("deadline");
        let wake = pacer.next_wake(now).expect("wake");
        assert_eq!(wake + SPIN_LEAD, deadline);
        assert!(!pacer.within_spin_lead(now));
        assert!(pacer.within_spin_lead(wake));
    }

    #[test]
    fn adaptive_spin_lead_respects_high_res_timer_and_high_refresh_cutoff() {
        let mut pacer = FramePacer::with_config(FramePacingConfig::default(), 60.0);
        assert_eq!(pacer.spin_lead_for_interval(REFRESH_60), SPIN_LEAD);
        pacer.set_high_res_timer_available(true);
        assert_eq!(
            pacer.spin_lead_for_interval(REFRESH_60),
            HIGH_RES_SPIN_LEAD_MAX
        );
        let interval_400hz = Duration::from_micros(2500);
        assert_eq!(
            pacer.spin_lead_for_interval(interval_400hz),
            Duration::from_micros(250)
        );
        assert_eq!(
            pacer.spin_lead_for_interval(Duration::from_millis(2)),
            Duration::ZERO
        );
        assert_eq!(pacer.spin_lead_for_interval(Duration::ZERO), Duration::ZERO);

        let now = Instant::now();
        pacer.on_present(now);
        let deadline = pacer.next_deadline(now).expect("deadline");
        let wake = pacer.next_wake(now).expect("wake");
        assert_eq!(wake + HIGH_RES_SPIN_LEAD_MAX, deadline);
    }

    #[test]
    fn dual_budget_switches_between_base_and_interactive_with_150ms_tail() {
        assert_eq!(
            InteractiveFrameRateCap::default(),
            InteractiveFrameRateCap::Unlimited
        );
        assert_eq!(
            FramePacingConfig::default().interactive_cap,
            InteractiveFrameRateCap::Unlimited
        );
        let mut pacer = FramePacer::with_config(FramePacingConfig::default(), 60.0);
        let t0 = Instant::now();
        assert_eq!(pacer.effective_cap_hz(t0), Some(60.0));
        assert!(!pacer.is_interactive_boost_active(t0));

        pacer.note_interaction(t0);
        assert!(pacer.is_interactive_boost_active(t0));
        assert_eq!(pacer.effective_cap_hz(t0), None);
        assert_eq!(pacer.effective_interval(t0), Some(Duration::ZERO));

        let t_tail = t0 + Duration::from_millis(149);
        assert!(pacer.is_interactive_boost_active(t_tail));
        assert_eq!(pacer.effective_cap_hz(t_tail), None);

        let t_after = t0 + Duration::from_millis(150);
        assert!(!pacer.is_interactive_boost_active(t_after));
        assert_eq!(pacer.effective_cap_hz(t_after), Some(60.0));

        let mut cfg = pacer.pacing_config();
        cfg.low_latency_interaction = false;
        pacer.set_pacing_config(cfg);
        pacer.note_interaction(t_after);
        assert!(!pacer.is_interactive_boost_active(t_after));
        assert_eq!(pacer.effective_cap_hz(t_after), Some(60.0));
    }

    #[test]
    fn priority_matrix_enforces_suspended_unfocused_interactive_floor_and_strict_vsync() {
        let t0 = Instant::now();

        let mut pacer = FramePacer::with_config(
            FramePacingConfig {
                base_cap: FrameRateCap::Fixed(300),
                interactive_cap: InteractiveFrameRateCap::FollowInputWithCap(240),
                unfocused_idle_fps: Some(15),
                idle_grace_ms: 500,
                ..FramePacingConfig::default()
            },
            120.0,
        );
        pacer.note_interaction(t0);
        assert_eq!(pacer.effective_cap_hz(t0), Some(300.0));

        let mut cfg = pacer.pacing_config();
        cfg.base_cap = FrameRateCap::Unlimited;
        pacer.set_pacing_config(cfg);
        assert_eq!(pacer.effective_cap_hz(t0), None);

        cfg.present_sync_mode = PresentSyncMode::StrictVSync;
        pacer.set_pacing_config(cfg);
        assert_eq!(pacer.effective_cap_hz(t0), Some(120.0));

        cfg.present_sync_mode = PresentSyncMode::Auto;
        cfg.base_cap = FrameRateCap::MatchDisplay;
        pacer.set_pacing_config(cfg);
        pacer.set_focused(false);
        let t_idle = t0 + Duration::from_millis(500);
        assert_eq!(
            pacer.throttle_state(t_idle),
            RenderThrottleState::ThrottledFps(15)
        );
        assert_eq!(pacer.effective_cap_hz(t_idle), Some(15.0));
        assert!(!pacer.is_interactive_boost_active(t_idle));

        pacer.set_occluded(true);
        assert_eq!(pacer.throttle_state(t_idle), RenderThrottleState::Suspended);
        assert_eq!(pacer.effective_cap_hz(t_idle), Some(0.0));
        assert!(pacer.effective_interval(t_idle).is_none());
    }

    #[test]
    fn pending_frame_guarantees_tail_frame_and_coalesces_1000hz_input() {
        let mut pacer = FramePacer::with_config(
            FramePacingConfig {
                interactive_cap: InteractiveFrameRateCap::FollowInputWithCap(240),
                ..FramePacingConfig::default()
            },
            60.0,
        );
        pacer.set_animating(false);
        let t0 = Instant::now();

        assert!(!pacer.should_render(t0));
        assert!(pacer.next_deadline(t0).is_none());
        assert!(pacer.next_wake(t0).is_none());

        pacer.note_interaction(t0);
        assert!(pacer.pending_frame());
        assert!(pacer.should_render(t0));
        pacer.on_present(t0);
        assert!(!pacer.pending_frame());

        let mut rendered_frames = 1u32;
        for ms in 1..=100u64 {
            let now = t0 + Duration::from_millis(ms);
            pacer.note_interaction(now);
            if pacer.should_render(now) {
                pacer.on_present(now);
                rendered_frames += 1;
            }
        }
        assert!(
            rendered_frames <= 26,
            "expected coalesced <= 26 frames in 100ms at 240Hz, got {rendered_frames}"
        );

        let mut t_last_input = t0 + Duration::from_millis(101);
        pacer.note_interaction(t_last_input);
        if pacer.should_render(t_last_input) {
            pacer.on_present(t_last_input);
            t_last_input += Duration::from_millis(1);
            pacer.note_interaction(t_last_input);
        }
        assert!(!pacer.should_render(t_last_input));
        let tail_deadline = pacer
            .next_deadline(t_last_input)
            .expect("tail frame must schedule a wake deadline");
        assert!(pacer.should_render(tail_deadline));
        pacer.on_present(tail_deadline);
        assert!(!pacer.pending_frame());
        assert!(
            pacer
                .next_deadline(t0 + Duration::from_millis(120))
                .is_none()
        );
    }

    #[test]
    fn interval_jump_resets_phase_smoothly_without_accumulating_old_cadence() {
        let mut pacer = FramePacer::with_config(
            FramePacingConfig {
                interactive_cap: InteractiveFrameRateCap::FollowInputWithCap(240),
                ..FramePacingConfig::default()
            },
            60.0,
        );
        let t0 = Instant::now();
        pacer.on_present(t0);

        let t_boost = t0 + Duration::from_millis(5);
        pacer.note_interaction(t_boost);
        assert!(pacer.should_render(t_boost));
        pacer.on_present(t_boost);

        let next = pacer.next_deadline(t_boost).expect("boost deadline");
        let delta = next.duration_since(t_boost);
        let expected_240 = interval_from_hz(240.0);
        assert!(
            delta >= expected_240 - Duration::from_micros(5)
                && delta <= expected_240 + Duration::from_micros(5),
            "expected phase reset to ~{expected_240:?}, got {delta:?}"
        );
    }

    #[test]
    fn abnormal_display_refresh_rates_are_clamped_or_fall_back_to_60hz() {
        assert_eq!(clamp_display_refresh_hz(0.0), None);
        assert_eq!(clamp_display_refresh_hz(1.0), None);
        assert_eq!(clamp_display_refresh_hz(-60.0), None);
        assert_eq!(clamp_display_refresh_hz(f32::NAN), None);
        assert_eq!(clamp_display_refresh_hz(f32::INFINITY), None);
        assert_eq!(clamp_display_refresh_hz(12.0), Some(MIN_DISPLAY_REFRESH_HZ));
        assert_eq!(
            clamp_display_refresh_hz(2400.0),
            Some(MAX_DISPLAY_REFRESH_HZ)
        );
        assert_eq!(clamp_display_refresh_hz(144.0), Some(144.0));

        assert_eq!(resolve_display_refresh_hz(None), DEFAULT_DISPLAY_REFRESH_HZ);
        assert_eq!(
            resolve_display_refresh_hz(Some(0.0)),
            DEFAULT_DISPLAY_REFRESH_HZ
        );
        assert_eq!(
            resolve_display_refresh_hz(Some(1.0)),
            DEFAULT_DISPLAY_REFRESH_HZ
        );
        assert_eq!(resolve_display_refresh_hz(Some(240.0)), 240.0);
    }

    #[test]
    fn telemetry_snapshot_reports_refresh_cap_mode_boost_and_measured_fps() {
        let mut pacer = FramePacer::with_config(FramePacingConfig::default(), 144.0);
        pacer.set_actual_present_mode(Some(PresentMode::Mailbox));
        let t0 = Instant::now();
        pacer.on_present(t0);
        let t1 = t0 + Duration::from_micros(6_944);
        pacer.on_present(t1);
        pacer.note_interaction(t1);

        let snap = pacer.telemetry(t1);
        assert_eq!(snap.display_refresh_hz, 144.0);
        assert_eq!(snap.effective_cap_hz, None);
        assert_eq!(snap.throttle_state, RenderThrottleState::Active);
        assert_eq!(snap.present_sync_mode, PresentSyncMode::Auto);
        assert_eq!(snap.actual_present_mode, Some(PresentMode::Mailbox));
        assert!(snap.interactive_boost_active);
        assert!(
            snap.measured_present_fps > 130.0 && snap.measured_present_fps < 160.0,
            "expected ~144 FPS, got {}",
            snap.measured_present_fps
        );
    }

    #[test]
    fn event_loop_gate_blocks_redraw_and_app_wake_bypass_and_coordinates_multi_window() {
        let t0 = Instant::now();
        let mut win_60 = FramePacer::with_config(FramePacingConfig::default(), 60.0);
        let mut win_144 = FramePacer::with_config(FramePacingConfig::default(), 144.0);
        win_60.set_high_res_timer_available(true);
        win_144.set_high_res_timer_available(true);
        win_60.on_present(t0);
        win_144.on_present(t0);

        let t_early = t0 + Duration::from_millis(2);
        assert!(!evaluate_window_render_gate(
            &mut win_60,
            true,
            true,
            t_early
        ));
        assert!(!evaluate_window_render_gate(
            &mut win_144,
            true,
            true,
            t_early
        ));
        assert!(win_60.pending_frame());
        assert!(win_144.pending_frame());

        let global_wake =
            compute_global_next_wake([&win_60, &win_144], None, t_early).expect("global wake");
        assert_eq!(global_wake, win_144.next_wake(t_early).expect("144 wake"));

        let t_mid = t0 + Duration::from_millis(7);
        assert!(!evaluate_window_render_gate(
            &mut win_60,
            false,
            false,
            t_mid
        ));
        assert!(evaluate_window_render_gate(
            &mut win_144,
            false,
            false,
            t_mid
        ));
    }

    #[test]
    fn throttle_lifecycle_transitions_from_active_to_idle_to_suspended_and_recovers() {
        let mut pacer = FramePacer::at_120_hz();
        pacer.set_throttle_policy(RenderThrottlePolicy {
            active_fps: 120,
            unfocused_idle_fps: Some(10),
            idle_grace_ms: 500,
            suspend_when_occluded: true,
            suspend_when_minimized: true,
        });
        let t0 = Instant::now();
        pacer.note_activity(t0);
        pacer.on_present(t0);

        assert_eq!(pacer.throttle_state(t0), RenderThrottleState::Active);
        let active_deadline = pacer.next_deadline(t0).expect("active deadline");
        assert!(active_deadline.duration_since(t0) <= Duration::from_millis(9));

        pacer.set_focused(false);
        let t_grace = t0 + Duration::from_millis(250);
        assert_eq!(pacer.throttle_state(t_grace), RenderThrottleState::Active);

        let t_idle = t0 + Duration::from_millis(500);
        assert_eq!(
            pacer.throttle_state(t_idle),
            RenderThrottleState::ThrottledFps(10)
        );
        pacer.on_present(t_idle);
        assert!(!pacer.should_render(t_idle + Duration::from_millis(50)));
        assert!(pacer.should_render(t_idle + Duration::from_millis(100)));
        let idle_deadline = pacer.next_deadline(t_idle).expect("idle deadline");
        assert_eq!(
            idle_deadline.duration_since(t_idle),
            Duration::from_millis(100)
        );

        let t_occ = t_idle + Duration::from_millis(20);
        pacer.set_occluded(true);
        assert_eq!(pacer.throttle_state(t_occ), RenderThrottleState::Suspended);
        assert!(!pacer.should_render(t_occ + Duration::from_secs(10)));
        assert!(pacer.next_deadline(t_occ).is_none());
        assert!(pacer.next_wake(t_occ).is_none());

        let t_recover = t_occ + Duration::from_millis(10);
        pacer.set_occluded(false);
        pacer.set_focused(true);
        assert_eq!(pacer.throttle_state(t_recover), RenderThrottleState::Active);
        assert!(
            pacer.should_render(t_recover),
            "first frame after recovery must render immediately"
        );
    }

    #[test]
    fn minimized_window_suspends_only_when_policy_enables_it() {
        let mut pacer = FramePacer::at_60_hz();
        let now = Instant::now();
        pacer.on_present(now);

        pacer.set_minimized(true);
        assert_eq!(pacer.throttle_state(now), RenderThrottleState::Suspended);
        assert!(!pacer.should_render(now + Duration::from_secs(1)));
        assert!(pacer.next_wake(now).is_none());

        let mut policy = pacer.throttle_policy();
        policy.suspend_when_minimized = false;
        pacer.set_throttle_policy(policy);
        assert_eq!(pacer.throttle_state(now), RenderThrottleState::Active);
        assert!(pacer.should_render(now));

        policy.suspend_when_minimized = true;
        pacer.set_throttle_policy(policy);
        pacer.set_minimized(false);
        assert_eq!(pacer.throttle_state(now), RenderThrottleState::Active);
        assert!(pacer.should_render(now));
    }

    #[test]
    fn default_policy_keeps_unfocused_visible_window_active_and_suspends_when_hidden_or_occluded() {
        let policy = RenderThrottlePolicy::default();
        assert_eq!(policy.unfocused_idle_fps, None);

        let mut pacer = FramePacer::at_120_hz();
        let t0 = Instant::now();
        pacer.note_activity(t0);
        pacer.on_present(t0);

        pacer.set_focused(false);
        let t_later = t0 + Duration::from_secs(10);
        assert_eq!(pacer.throttle_state(t_later), RenderThrottleState::Active);
        assert_eq!(pacer.effective_interval(t_later), Some(REFRESH_120));

        pacer.set_occluded(true);
        assert!(pacer.is_suspended());
        assert_eq!(
            pacer.throttle_state(t_later),
            RenderThrottleState::Suspended
        );
        assert!(!pacer.should_render(t_later));
        assert!(pacer.next_deadline(t_later).is_none());
        assert!(pacer.next_wake(t_later).is_none());

        pacer.set_occluded(false);
        assert!(!pacer.is_suspended());
        assert_eq!(pacer.throttle_state(t_later), RenderThrottleState::Active);
        assert!(pacer.should_render(t_later));

        pacer.set_visible(false);
        assert!(pacer.is_suspended());
        assert_eq!(
            pacer.throttle_state(t_later),
            RenderThrottleState::Suspended
        );
        pacer.set_visible(true);
        pacer.set_minimized(true);
        assert!(pacer.is_suspended());
        assert_eq!(
            pacer.throttle_state(t_later),
            RenderThrottleState::Suspended
        );
    }

    #[test]
    fn expired_app_wake_due_gated_by_pacer_does_not_busy_spin() {
        let mut pacer = FramePacer::with_config(FramePacingConfig::default(), 60.0);
        let t0 = Instant::now();
        pacer.on_present(t0);
        pacer.set_animating(false);

        let t_early = t0 + Duration::from_millis(2);
        assert!(!evaluate_window_render_gate(
            &mut pacer, false, true, t_early
        ));
        assert!(pacer.pending_frame());

        let t_expired = t0 + Duration::from_millis(1);
        let wake = compute_global_next_wake([&pacer], Some(t_expired), t_early)
            .expect("unsuspended window with pending_frame must schedule future frame wake");
        assert!(
            wake > t_early,
            "compute_global_next_wake must not return expired app_next_wake (0ms busy spin)"
        );
        assert_eq!(wake, pacer.next_wake(t_early).expect("pacer wake"));
    }

    #[test]
    fn suspended_windows_with_expired_app_wake_sleep_instead_of_infinite_spin() {
        let mut pacer = FramePacer::with_config(FramePacingConfig::default(), 60.0);
        let t0 = Instant::now();
        pacer.on_present(t0);
        pacer.set_minimized(true);
        assert!(pacer.is_suspended());

        let t_now = t0 + Duration::from_millis(20);
        let t_expired = t0 + Duration::from_millis(5);
        assert_eq!(
            compute_global_next_wake([&pacer], Some(t_expired), t_now),
            None,
            "all-suspended windows must return None even when app_next_wake is already expired"
        );
        assert_eq!(
            compute_global_next_wake([&pacer], Some(t_now + Duration::from_millis(10)), t_now),
            None
        );
    }

    #[test]
    fn on_skipped_present_advances_phase_without_polluting_measured_fps() {
        let mut pacer = FramePacer::with_config(FramePacingConfig::default(), 60.0);
        pacer.set_animating(true);
        let t0 = Instant::now();
        pacer.on_present(t0);
        let t1 = t0 + Duration::from_micros(16_667);
        pacer.on_present(t1);
        let baseline_fps = pacer.telemetry(t1).measured_present_fps;
        assert!(
            (baseline_fps - 60.0).abs() < 2.0,
            "expected ~60 FPS baseline, got {baseline_fps}"
        );

        let t2 = t1 + Duration::from_micros(16_667);
        assert!(pacer.should_render(t2));
        pacer.on_skipped_present(t2);

        assert!(
            !pacer.should_render(t2),
            "on_skipped_present must advance phase so animating loop does not tight-spin"
        );
        let next_wake = pacer
            .next_wake(t2)
            .expect("animating pacer schedules next tick");
        assert!(next_wake > t2);

        assert_eq!(
            pacer.telemetry(t2).measured_present_fps,
            baseline_fps,
            "on_skipped_present must not pollute measured_present_fps"
        );
    }

    #[test]
    fn measured_present_fps_clamps_at_8000_and_default_unlimited_respects_strict_vsync() {
        let mut pacer = FramePacer::with_config(FramePacingConfig::default(), 60.0);
        let t0 = Instant::now();
        pacer.on_present(t0);
        let t1 = t0 + Duration::from_micros(250);
        pacer.on_present(t1);
        let fps_4k = pacer.telemetry(t1).measured_present_fps;
        assert!(
            (fps_4k - 4000.0).abs() < 10.0,
            "expected ~4000 FPS without 2000 clamp, got {fps_4k}"
        );

        let mut fast = FramePacer::with_config(FramePacingConfig::default(), 60.0);
        fast.on_present(t0);
        let t_fast = t0 + Duration::from_micros(100);
        fast.on_present(t_fast);
        let fps_clamped = fast.telemetry(t_fast).measured_present_fps;
        assert!(
            (fps_clamped - 8000.0).abs() < 1.0,
            "expected clamp at 8000.0 FPS, got {fps_clamped}"
        );

        let mut vsync = FramePacer::with_config(
            FramePacingConfig {
                present_sync_mode: PresentSyncMode::StrictVSync,
                ..FramePacingConfig::default()
            },
            60.0,
        );
        vsync.note_interaction(t0);
        assert!(vsync.is_interactive_boost_active(t0));
        assert_eq!(vsync.effective_cap_hz(t0), Some(60.0));
    }

    #[test]
    fn frame_pacing_telemetry_defaults_gpu_fields_safely() {
        let snap = FramePacingTelemetry::default();
        assert_eq!(snap.gpu_frame_ms, None);
        assert_eq!(snap.gpu_blur_pass_ms, None);
        assert!(!snap.gpu_timestamp_supported);
        assert_eq!(snap.gpu_sample_seq, 0);
        assert_eq!(snap.cpu_frame_ms, 0.0);
    }

    #[test]
    fn active_frame_timing_advances_gpu_sample_seq_only_on_fresh_samples() {
        let mut pacer = FramePacer::with_config(FramePacingConfig::default(), 60.0);
        let t0 = Instant::now();

        let s1 = unbound_gpu::LightweightGpuTiming {
            frame_ms: 4.5,
            blur_pass_ms: Some(1.2),
            timestamp_query_supported: true,
            sample_seq: 1,
        };
        pacer.record_active_frame_timing(2.3, Some(s1), true);
        let snap1 = pacer.telemetry(t0);
        assert_eq!(snap1.gpu_frame_ms, Some(4.5));
        assert_eq!(snap1.gpu_blur_pass_ms, Some(1.2));
        assert!(snap1.gpu_timestamp_supported);
        assert_eq!(snap1.gpu_sample_seq, 1);
        assert!((snap1.cpu_frame_ms - 2.3).abs() < 1e-4);

        let stale = unbound_gpu::LightweightGpuTiming {
            frame_ms: 9.9,
            blur_pass_ms: None,
            timestamp_query_supported: true,
            sample_seq: 1,
        };
        pacer.record_active_frame_timing(3.1, Some(stale), true);
        let snap2 = pacer.telemetry(t0);
        assert_eq!(snap2.gpu_frame_ms, Some(4.5));
        assert_eq!(snap2.gpu_blur_pass_ms, Some(1.2));
        assert_eq!(snap2.gpu_sample_seq, 1);
        assert!((snap2.cpu_frame_ms - 3.1).abs() < 1e-4);

        pacer.on_skipped_present(t0 + Duration::from_millis(16));
        let snap_idle = pacer.telemetry(t0 + Duration::from_millis(16));
        assert_eq!(snap_idle.gpu_sample_seq, 1);

        pacer.record_active_frame_timing(8.0, Some(s1), false);
        let snap_unsupported = pacer.telemetry(t0 + Duration::from_millis(32));
        assert!(!snap_unsupported.gpu_timestamp_supported);
        assert_eq!(snap_unsupported.gpu_frame_ms, None);
        assert_eq!(snap_unsupported.gpu_blur_pass_ms, None);
        assert_eq!(snap_unsupported.gpu_sample_seq, 1);
        assert!((snap_unsupported.cpu_frame_ms - 8.0).abs() < 1e-4);
    }

    #[test]
    fn frame_pacer_exposes_frame_headroom_and_exempts_throttled_frames() {
        let mut pacer = FramePacer::with_config(FramePacingConfig::default(), 60.0);
        let t0 = pacer.headroom_origin + Duration::from_millis(100);

        let initial = pacer.frame_headroom(t0);
        assert_eq!(initial.active_frame_seq, 0);
        assert_eq!(
            initial.gpu_pressure,
            crate::headroom::FramePressureLevel::Unavailable
        );
        assert_eq!(initial.bottleneck, crate::headroom::FrameBottleneck::None);
        assert!(!initial.throttled_exempt);

        for i in 1..=3 {
            let now = t0 + Duration::from_millis(i * 100);
            let sample = unbound_gpu::LightweightGpuTiming {
                frame_ms: 16.0,
                blur_pass_ms: Some(5.0),
                timestamp_query_supported: true,
                sample_seq: i,
            };
            pacer.record_active_frame_timing_at(now, 2.0, Some(sample), true);
        }

        let after_drop = pacer.frame_headroom(t0 + Duration::from_millis(300));
        assert_eq!(after_drop.active_frame_seq, 3);
        assert_eq!(after_drop.gpu_sample_seq, 3);
        assert_eq!(
            after_drop.bottleneck,
            crate::headroom::FrameBottleneck::GpuBound
        );
        assert_eq!(
            after_drop.recommended_gpu_quality_tier,
            unbound_gpu::BlurQualityTier::Medium
        );
        assert_eq!(after_drop.recent_gpu_stutter_count, 3);

        pacer.set_visible(false);
        let exempt_at = t0 + Duration::from_millis(400);
        pacer.record_active_frame_timing_at(exempt_at, 50.0, None, false);
        let exempt_snap = pacer.frame_headroom(exempt_at);
        assert!(exempt_snap.throttled_exempt);
        assert_eq!(exempt_snap.active_frame_seq, 3);
    }
}
