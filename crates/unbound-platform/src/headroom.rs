//! Runtime frame headroom monitoring, pressure classification, and GPU quality hysteresis.
//!
//! This module evaluates CPU and hardware GPU frame timings against the active frame budget
//! using a zero-allocation fixed-size ring buffer. It classifies whether recent stalls are
//! CPU-bound, GPU-bound, or both, and produces a hysteretic [`BlurQualityTier`] recommendation
//! without mutating renderer or layout state directly.

use unbound_gpu::BlurQualityTier;

/// Fixed capacity of the sliding stutter window ring buffer (zero heap allocation).
const MAX_WINDOW_CAPACITY: usize = 30;

/// Pressure level for a single execution domain (CPU or GPU).
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum FramePressureLevel {
    /// Hardware measurements are unavailable for this domain (for example, no `TIMESTAMP_QUERY`).
    Unavailable,
    /// Timing is comfortably within budget.
    #[default]
    Healthy,
    /// Timing is approaching budget limits or running under a reduced quality tier.
    Tight,
    /// Timing exceeded budget limits or triggered a stutter/downgrade condition.
    Overloaded,
}

/// Attribution of the primary bottleneck observed across the recent frame window.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum FrameBottleneck {
    /// No active overload or recent stutter recorded.
    #[default]
    None,
    /// Recent pressure or stutters are dominated by CPU frame time.
    CpuBound,
    /// Recent pressure or stutters are dominated by GPU frame time.
    GpuBound,
    /// Both CPU and GPU show active overload or recent stutters.
    Both,
}

/// Configuration thresholds and hysteresis timings for [`FrameHeadroomMonitor`].
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct FrameHeadroomConfig {
    /// Ratio of the frame budget above which a GPU-dominant frame counts toward downgrade.
    pub gpu_downgrade_budget_ratio: f32,
    /// Ratio of the frame budget below which a GPU frame counts as stable for upgrade.
    pub gpu_upgrade_budget_ratio: f32,
    /// Minimum `gpu_frame_ms / cpu_frame_ms` ratio required to classify a frame as GPU-dominant.
    pub gpu_dominant_cpu_ratio: f32,
    /// Ratio of the frame budget at or above which blur pass GPU time alone marks GPU-dominant.
    pub gpu_blur_pass_budget_ratio: f32,
    /// Consecutive GPU-dominant over-budget samples required before stepping down one tier.
    pub gpu_downgrade_consecutive_samples: u32,
    /// Consecutive under-budget GPU samples required before stepping up one tier.
    pub gpu_upgrade_consecutive_samples: u32,
    /// Minimum dwell time (milliseconds) between any two tier transitions.
    pub gpu_min_dwell_ms: u64,
    /// Minimum cooldown time (milliseconds) after a downgrade before an upgrade is permitted.
    pub gpu_upgrade_cooldown_ms: u64,
    /// Ratio of the frame budget at or above which CPU pressure becomes [`FramePressureLevel::Tight`].
    pub cpu_tight_budget_ratio: f32,
    /// Ratio of the frame budget at or above which CPU pressure becomes [`FramePressureLevel::Overloaded`].
    pub cpu_overloaded_budget_ratio: f32,
    /// Duration of the sliding stutter window in milliseconds.
    pub stutter_window_ms: u64,
    /// Maximum number of recent active frames inspected within the sliding stutter window.
    pub stutter_window_max_frames: usize,
}

impl FrameHeadroomConfig {
    /// Returns the default configuration as a `const` value.
    #[must_use]
    pub const fn default_const() -> Self {
        Self {
            gpu_downgrade_budget_ratio: 0.85,
            gpu_upgrade_budget_ratio: 0.60,
            gpu_dominant_cpu_ratio: 0.80,
            gpu_blur_pass_budget_ratio: 0.25,
            gpu_downgrade_consecutive_samples: 3,
            gpu_upgrade_consecutive_samples: 10,
            gpu_min_dwell_ms: 1_000,
            gpu_upgrade_cooldown_ms: 4_000,
            cpu_tight_budget_ratio: 0.80,
            cpu_overloaded_budget_ratio: 1.00,
            stutter_window_ms: 5_000,
            stutter_window_max_frames: 30,
        }
    }
}

impl Default for FrameHeadroomConfig {
    fn default() -> Self {
        Self::default_const()
    }
}

/// Input timing sample for a single frame recorded into [`FrameHeadroomMonitor`].
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct FrameHeadroomSample {
    /// CPU render duration for the active frame in milliseconds.
    pub cpu_frame_ms: f32,
    /// Retired GPU frame duration in milliseconds when hardware timestamps are available.
    pub gpu_frame_ms: Option<f32>,
    /// Retired GPU blur pass duration in milliseconds when measured.
    pub gpu_blur_pass_ms: Option<f32>,
    /// Whether the active graphics queue supports hardware `TIMESTAMP_QUERY`.
    pub gpu_timestamp_supported: bool,
    /// Monotonic retired GPU sample sequence number.
    pub gpu_sample_seq: u64,
    /// Active frame rate cap in Hz (`None` means uncapped; non-positive values fall back).
    pub effective_cap_hz: Option<f32>,
    /// Probed refresh rate of the window's display in Hz.
    pub display_refresh_hz: f32,
    /// Whether the frame is exempt due to throttling or suspension.
    pub throttled_exempt: bool,
    /// Monotonic timestamp in milliseconds since monitor origin.
    pub now_ms: u64,
}

impl FrameHeadroomSample {
    /// Computes the active frame budget in milliseconds.
    ///
    /// Uses `effective_cap_hz` when finite and positive, otherwise `display_refresh_hz` when
    /// finite and positive, falling back to `60.0 Hz`. The divisor is clamped to at least `1.0 Hz`.
    #[must_use]
    pub fn effective_budget_ms(&self) -> f32 {
        let hz = match self.effective_cap_hz {
            Some(cap) if cap.is_finite() && cap > 0.0 => cap,
            _ if self.display_refresh_hz.is_finite() && self.display_refresh_hz > 0.0 => {
                self.display_refresh_hz
            }
            _ => 60.0,
        };
        1000.0 / hz.max(1.0)
    }
}

/// Read-only snapshot of frame headroom, stutter counts, and recommended blur quality tier.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct FrameHeadroomSnapshot {
    /// Active frame budget in milliseconds used to classify pressure.
    pub budget_ms: f32,
    /// Monotonic count of non-exempt active frames processed by the monitor.
    pub active_frame_seq: u64,
    /// Latest accepted monotonic GPU sample sequence number.
    pub gpu_sample_seq: u64,
    /// Current CPU pressure classification.
    pub cpu_pressure: FramePressureLevel,
    /// Current GPU pressure classification.
    pub gpu_pressure: FramePressureLevel,
    /// Primary bottleneck attribution over the recent window.
    pub bottleneck: FrameBottleneck,
    /// Number of CPU stutter frames within the active sliding window.
    pub recent_cpu_stutter_count: u32,
    /// Number of GPU-dominant stutter samples within the active sliding window.
    pub recent_gpu_stutter_count: u32,
    /// Number of frames with either a CPU or GPU stutter within the active sliding window.
    pub recent_budget_stutter_count: u32,
    /// Hysteretic recommended zero-copy blur quality tier.
    pub recommended_gpu_quality_tier: BlurQualityTier,
    /// Whether the most recent observation was exempt due to throttling or suspension.
    pub throttled_exempt: bool,
}

impl FrameHeadroomSnapshot {
    /// Returns a safe `const` default snapshot suitable for static or `const` initialization.
    #[must_use]
    pub const fn default_const() -> Self {
        Self {
            budget_ms: 1000.0 / 60.0,
            active_frame_seq: 0,
            gpu_sample_seq: 0,
            cpu_pressure: FramePressureLevel::Healthy,
            gpu_pressure: FramePressureLevel::Unavailable,
            bottleneck: FrameBottleneck::None,
            recent_cpu_stutter_count: 0,
            recent_gpu_stutter_count: 0,
            recent_budget_stutter_count: 0,
            recommended_gpu_quality_tier: BlurQualityTier::High,
            throttled_exempt: false,
        }
    }
}

impl Default for FrameHeadroomSnapshot {
    fn default() -> Self {
        Self::default_const()
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
struct WindowEntry {
    now_ms: u64,
    cpu_stutter: bool,
    gpu_stutter: bool,
}

#[inline]
const fn step_down_tier(tier: BlurQualityTier) -> BlurQualityTier {
    match tier {
        BlurQualityTier::High => BlurQualityTier::Medium,
        BlurQualityTier::Medium => BlurQualityTier::Low,
        BlurQualityTier::Low | BlurQualityTier::UltraLow => BlurQualityTier::UltraLow,
    }
}

#[inline]
const fn step_up_tier(tier: BlurQualityTier) -> BlurQualityTier {
    match tier {
        BlurQualityTier::UltraLow => BlurQualityTier::Low,
        BlurQualityTier::Low => BlurQualityTier::Medium,
        BlurQualityTier::Medium | BlurQualityTier::High => BlurQualityTier::High,
    }
}

/// Zero-allocation monitor tracking recent CPU/GPU stutters and blur quality tier hysteresis.
#[derive(Copy, Clone, Debug)]
pub struct FrameHeadroomMonitor {
    config: FrameHeadroomConfig,
    window: [Option<WindowEntry>; MAX_WINDOW_CAPACITY],
    window_head: usize,
    window_len: usize,
    active_frame_seq: u64,
    last_gpu_sample_seq: u64,
    cpu_pressure: FramePressureLevel,
    gpu_pressure: FramePressureLevel,
    current_tier: BlurQualityTier,
    gpu_drop_streak: u32,
    gpu_stable_streak: u32,
    last_tier_change_ms: Option<u64>,
    last_downgrade_ms: Option<u64>,
}

impl FrameHeadroomMonitor {
    /// Creates a new monitor with default configuration.
    #[must_use]
    pub const fn new() -> Self {
        Self::with_config(FrameHeadroomConfig::default_const())
    }

    /// Creates a new monitor with the provided configuration.
    #[must_use]
    pub const fn with_config(config: FrameHeadroomConfig) -> Self {
        Self {
            config,
            window: [None; MAX_WINDOW_CAPACITY],
            window_head: 0,
            window_len: 0,
            active_frame_seq: 0,
            last_gpu_sample_seq: 0,
            cpu_pressure: FramePressureLevel::Healthy,
            gpu_pressure: FramePressureLevel::Unavailable,
            current_tier: BlurQualityTier::High,
            gpu_drop_streak: 0,
            gpu_stable_streak: 0,
            last_tier_change_ms: None,
            last_downgrade_ms: None,
        }
    }

    /// Clears all recorded window history, streaks, and sequence counters.
    pub fn reset(&mut self) {
        self.window = [None; MAX_WINDOW_CAPACITY];
        self.window_head = 0;
        self.window_len = 0;
        self.active_frame_seq = 0;
        self.last_gpu_sample_seq = 0;
        self.cpu_pressure = FramePressureLevel::Healthy;
        self.gpu_pressure = FramePressureLevel::Unavailable;
        self.current_tier = BlurQualityTier::High;
        self.gpu_drop_streak = 0;
        self.gpu_stable_streak = 0;
        self.last_tier_change_ms = None;
        self.last_downgrade_ms = None;
    }

    /// Records a frame sample and returns the updated headroom snapshot.
    ///
    /// When `sample.throttled_exempt` is `true`, no active frame sequence numbers, stutter window
    /// entries, pressure levels, or hysteresis counters are modified. If hardware GPU timestamps
    /// are supported and `gpu_sample_seq` is newer, the sequence high-water mark is advanced so
    /// samples retired while throttled cannot leak into the first post-resume active frame.
    pub fn record_active_frame(&mut self, sample: FrameHeadroomSample) -> FrameHeadroomSnapshot {
        let budget_ms = sample.effective_budget_ms();
        if sample.throttled_exempt {
            if sample.gpu_timestamp_supported && sample.gpu_sample_seq > self.last_gpu_sample_seq {
                self.last_gpu_sample_seq = sample.gpu_sample_seq;
            }
            return self.snapshot_at(sample.now_ms, budget_ms, true);
        }

        self.active_frame_seq = self.active_frame_seq.saturating_add(1);

        let cpu_ms = if sample.cpu_frame_ms.is_finite() {
            sample.cpu_frame_ms.max(0.0)
        } else {
            0.0
        };
        let cpu_stutter = cpu_ms >= budget_ms * self.config.cpu_overloaded_budget_ratio;
        self.cpu_pressure = if cpu_stutter {
            FramePressureLevel::Overloaded
        } else if cpu_ms >= budget_ms * self.config.cpu_tight_budget_ratio {
            FramePressureLevel::Tight
        } else {
            FramePressureLevel::Healthy
        };

        let mut gpu_stutter = false;
        if !sample.gpu_timestamp_supported {
            self.gpu_pressure = FramePressureLevel::Unavailable;
            self.gpu_drop_streak = 0;
            self.gpu_stable_streak = 0;
            self.current_tier = BlurQualityTier::High;
        } else if let Some(gpu_ms) = sample.gpu_frame_ms
            && gpu_ms.is_finite()
            && gpu_ms >= 0.0
            && sample.gpu_sample_seq > self.last_gpu_sample_seq
        {
            self.last_gpu_sample_seq = sample.gpu_sample_seq;

            let gpu_over_budget = gpu_ms > budget_ms * self.config.gpu_downgrade_budget_ratio;
            let blur_heavy = sample.gpu_blur_pass_ms.is_some_and(|blur_ms| {
                blur_ms.is_finite() && blur_ms >= budget_ms * self.config.gpu_blur_pass_budget_ratio
            });
            let gpu_dominant = gpu_ms >= cpu_ms * self.config.gpu_dominant_cpu_ratio || blur_heavy;
            gpu_stutter = gpu_over_budget && gpu_dominant;

            if gpu_stutter {
                self.gpu_drop_streak = self.gpu_drop_streak.saturating_add(1);
                self.gpu_stable_streak = 0;

                let dwell_ok = self.last_tier_change_ms.is_none_or(|last| {
                    sample.now_ms.saturating_sub(last) >= self.config.gpu_min_dwell_ms
                });
                let reached_threshold =
                    self.gpu_drop_streak >= self.config.gpu_downgrade_consecutive_samples;
                if reached_threshold && dwell_ok {
                    let next = step_down_tier(self.current_tier);
                    if next != self.current_tier {
                        self.current_tier = next;
                        self.last_tier_change_ms = Some(sample.now_ms);
                        self.last_downgrade_ms = Some(sample.now_ms);
                    }
                    self.gpu_drop_streak = 0;
                }

                self.gpu_pressure =
                    if self.current_tier < BlurQualityTier::High || reached_threshold {
                        FramePressureLevel::Overloaded
                    } else {
                        FramePressureLevel::Tight
                    };
            } else {
                self.gpu_drop_streak = 0;
                if gpu_ms < budget_ms * self.config.gpu_upgrade_budget_ratio {
                    self.gpu_stable_streak = self.gpu_stable_streak.saturating_add(1);
                    let cooldown_ok = self.last_downgrade_ms.is_none_or(|last| {
                        sample.now_ms.saturating_sub(last) >= self.config.gpu_upgrade_cooldown_ms
                    });
                    let dwell_ok = self.last_tier_change_ms.is_none_or(|last| {
                        sample.now_ms.saturating_sub(last) >= self.config.gpu_min_dwell_ms
                    });
                    if self.current_tier < BlurQualityTier::High
                        && self.gpu_stable_streak >= self.config.gpu_upgrade_consecutive_samples
                        && cooldown_ok
                        && dwell_ok
                    {
                        self.current_tier = step_up_tier(self.current_tier);
                        self.last_tier_change_ms = Some(sample.now_ms);
                        self.gpu_stable_streak = 0;
                    }
                } else {
                    self.gpu_stable_streak = 0;
                }

                self.gpu_pressure = if self.current_tier < BlurQualityTier::High {
                    FramePressureLevel::Tight
                } else {
                    FramePressureLevel::Healthy
                };
            }
        }

        self.push_entry(WindowEntry {
            now_ms: sample.now_ms,
            cpu_stutter,
            gpu_stutter,
        });

        self.snapshot_at(sample.now_ms, budget_ms, false)
    }

    /// Computes a read-only snapshot at timestamp `now_ms` without mutating internal state.
    #[must_use]
    pub fn snapshot_at(
        &self,
        now_ms: u64,
        budget_ms: f32,
        throttled_exempt: bool,
    ) -> FrameHeadroomSnapshot {
        let min_ms = now_ms.saturating_sub(self.config.stutter_window_ms);
        let max_frames = self
            .config
            .stutter_window_max_frames
            .min(MAX_WINDOW_CAPACITY)
            .min(self.window_len);

        let mut recent_sample_count: u32 = 0;
        let mut recent_cpu_stutter_count: u32 = 0;
        let mut recent_gpu_stutter_count: u32 = 0;
        let mut recent_budget_stutter_count: u32 = 0;

        for offset in 0..max_frames {
            let idx = (self.window_head + MAX_WINDOW_CAPACITY - 1 - offset) % MAX_WINDOW_CAPACITY;
            if let Some(entry) = self.window[idx]
                && entry.now_ms >= min_ms
                && entry.now_ms <= now_ms
            {
                recent_sample_count = recent_sample_count.saturating_add(1);
                if entry.cpu_stutter {
                    recent_cpu_stutter_count = recent_cpu_stutter_count.saturating_add(1);
                }
                if entry.gpu_stutter {
                    recent_gpu_stutter_count = recent_gpu_stutter_count.saturating_add(1);
                }
                if entry.cpu_stutter || entry.gpu_stutter {
                    recent_budget_stutter_count = recent_budget_stutter_count.saturating_add(1);
                }
            }
        }

        let cpu_hot = recent_cpu_stutter_count > 0;
        let gpu_hot = recent_gpu_stutter_count > 0;
        let cpu_pressure = if (self.cpu_pressure == FramePressureLevel::Overloaded
            && recent_cpu_stutter_count == 0)
            || (self.cpu_pressure == FramePressureLevel::Tight && recent_sample_count == 0)
        {
            FramePressureLevel::Healthy
        } else {
            self.cpu_pressure
        };
        let gpu_pressure = if (self.gpu_pressure == FramePressureLevel::Overloaded
            && recent_gpu_stutter_count == 0)
            || (self.gpu_pressure == FramePressureLevel::Tight && recent_sample_count == 0)
        {
            if self.current_tier < BlurQualityTier::High {
                FramePressureLevel::Tight
            } else {
                FramePressureLevel::Healthy
            }
        } else {
            self.gpu_pressure
        };
        let bottleneck = match (cpu_hot, gpu_hot) {
            (true, true) => FrameBottleneck::Both,
            (true, false) => FrameBottleneck::CpuBound,
            (false, true) => FrameBottleneck::GpuBound,
            (false, false) => FrameBottleneck::None,
        };

        FrameHeadroomSnapshot {
            budget_ms,
            active_frame_seq: self.active_frame_seq,
            gpu_sample_seq: self.last_gpu_sample_seq,
            cpu_pressure,
            gpu_pressure,
            bottleneck,
            recent_cpu_stutter_count,
            recent_gpu_stutter_count,
            recent_budget_stutter_count,
            recommended_gpu_quality_tier: self.current_tier,
            throttled_exempt,
        }
    }

    fn push_entry(&mut self, entry: WindowEntry) {
        self.window[self.window_head] = Some(entry);
        self.window_head = (self.window_head + 1) % MAX_WINDOW_CAPACITY;
        if self.window_len < MAX_WINDOW_CAPACITY {
            self.window_len += 1;
        }
    }
}

impl Default for FrameHeadroomMonitor {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(
        now_ms: u64,
        cpu_frame_ms: f32,
        gpu_frame_ms: Option<f32>,
        gpu_blur_pass_ms: Option<f32>,
        gpu_sample_seq: u64,
    ) -> FrameHeadroomSample {
        FrameHeadroomSample {
            cpu_frame_ms,
            gpu_frame_ms,
            gpu_blur_pass_ms,
            gpu_timestamp_supported: true,
            gpu_sample_seq,
            effective_cap_hz: Some(60.0),
            display_refresh_hz: 60.0,
            throttled_exempt: false,
            now_ms,
        }
    }

    #[test]
    fn default_snapshot_is_safe_and_const_compatible() {
        const _: FrameHeadroomSnapshot = FrameHeadroomSnapshot::default_const();
        let snap = FrameHeadroomSnapshot::default_const();
        assert!((snap.budget_ms - (1000.0 / 60.0)).abs() < 1e-4);
        assert_eq!(snap.active_frame_seq, 0);
        assert_eq!(snap.gpu_sample_seq, 0);
        assert_eq!(snap.cpu_pressure, FramePressureLevel::Healthy);
        assert_eq!(snap.gpu_pressure, FramePressureLevel::Unavailable);
        assert_eq!(snap.bottleneck, FrameBottleneck::None);
        assert_eq!(snap.recent_cpu_stutter_count, 0);
        assert_eq!(snap.recent_gpu_stutter_count, 0);
        assert_eq!(snap.recent_budget_stutter_count, 0);
        assert_eq!(snap.recommended_gpu_quality_tier, BlurQualityTier::High);
        assert!(!snap.throttled_exempt);
        assert_eq!(FrameHeadroomSnapshot::default(), snap);
    }

    #[test]
    fn effective_budget_ms_prefers_cap_then_display_then_60hz() {
        let mut s = sample(0, 1.0, None, None, 0);
        s.effective_cap_hz = Some(120.0);
        s.display_refresh_hz = 60.0;
        assert!((s.effective_budget_ms() - (1000.0 / 120.0)).abs() < 1e-4);

        s.effective_cap_hz = Some(0.0);
        s.display_refresh_hz = 144.0;
        assert!((s.effective_budget_ms() - (1000.0 / 144.0)).abs() < 1e-4);

        s.effective_cap_hz = None;
        s.display_refresh_hz = f32::NAN;
        assert!((s.effective_budget_ms() - (1000.0 / 60.0)).abs() < 1e-4);

        s.effective_cap_hz = Some(0.2);
        assert!((s.effective_budget_ms() - 1000.0).abs() < 1e-4);
    }

    #[test]
    fn unsupported_gpu_timestamps_never_downgrade() {
        let mut monitor = FrameHeadroomMonitor::new();
        for i in 1..=5 {
            let mut s = sample(i * 100, 3.0, Some(30.0), Some(12.0), i);
            s.gpu_timestamp_supported = false;
            let snap = monitor.record_active_frame(s);
            assert_eq!(snap.gpu_pressure, FramePressureLevel::Unavailable);
            assert_eq!(snap.recommended_gpu_quality_tier, BlurQualityTier::High);
            assert_eq!(snap.recent_gpu_stutter_count, 0);
            assert_eq!(snap.bottleneck, FrameBottleneck::None);
        }
    }

    #[test]
    fn throttled_exempt_frames_do_not_advance_counters_or_leak_gpu_spikes() {
        let mut monitor = FrameHeadroomMonitor::new();
        let first = monitor.record_active_frame(sample(100, 4.0, Some(5.0), None, 1));
        assert_eq!(first.active_frame_seq, 1);
        assert_eq!(first.gpu_sample_seq, 1);

        // A heavy GPU sample retired while throttled advances only the sequence high-water mark.
        let mut exempt = sample(200, 50.0, Some(50.0), Some(20.0), 2);
        exempt.throttled_exempt = true;
        let snap = monitor.record_active_frame(exempt);
        assert!(snap.throttled_exempt);
        assert_eq!(snap.active_frame_seq, 1);
        assert_eq!(snap.gpu_sample_seq, 2);
        assert_eq!(snap.recent_cpu_stutter_count, 0);
        assert_eq!(snap.recent_gpu_stutter_count, 0);
        assert_eq!(snap.recommended_gpu_quality_tier, BlurQualityTier::High);

        // First post-resume active frame carrying the already-retired sample seq=2 must NOT leak.
        let resumed = monitor.record_active_frame(sample(300, 2.0, Some(50.0), Some(20.0), 2));
        assert_eq!(resumed.active_frame_seq, 2);
        assert_eq!(resumed.gpu_sample_seq, 2);
        assert_eq!(resumed.recent_gpu_stutter_count, 0);
        assert_eq!(resumed.bottleneck, FrameBottleneck::None);
        assert_eq!(resumed.recommended_gpu_quality_tier, BlurQualityTier::High);

        // Unsupported GPU timestamps during throttle must not advance high-water mark.
        let mut exempt_unsupported = sample(400, 2.0, Some(50.0), Some(20.0), 9);
        exempt_unsupported.throttled_exempt = true;
        exempt_unsupported.gpu_timestamp_supported = false;
        let snap_unsup = monitor.record_active_frame(exempt_unsupported);
        assert_eq!(snap_unsup.gpu_sample_seq, 2);
    }

    #[test]
    fn pure_cpu_stutters_do_not_downgrade_gpu_tier() {
        let mut monitor = FrameHeadroomMonitor::new();
        for i in 1..=5 {
            let snap = monitor.record_active_frame(sample(i * 100, 25.0, Some(15.0), None, i));
            assert_eq!(snap.cpu_pressure, FramePressureLevel::Overloaded);
            assert_eq!(snap.bottleneck, FrameBottleneck::CpuBound);
            assert_eq!(snap.recent_cpu_stutter_count, i as u32);
            assert_eq!(snap.recent_gpu_stutter_count, 0);
            assert_eq!(snap.recommended_gpu_quality_tier, BlurQualityTier::High);
        }
    }

    #[test]
    fn stale_gpu_sample_seq_does_not_retrigger_streaks() {
        let mut monitor = FrameHeadroomMonitor::new();
        let s1 = monitor.record_active_frame(sample(100, 2.0, Some(16.0), None, 1));
        assert_eq!(s1.gpu_sample_seq, 1);
        assert_eq!(s1.recent_gpu_stutter_count, 1);
        assert_eq!(s1.recommended_gpu_quality_tier, BlurQualityTier::High);

        let s2 = monitor.record_active_frame(sample(200, 2.0, Some(16.0), None, 1));
        let s3 = monitor.record_active_frame(sample(300, 2.0, Some(16.0), None, 1));
        assert_eq!(s2.gpu_sample_seq, 1);
        assert_eq!(s3.gpu_sample_seq, 1);
        assert_eq!(s3.recent_gpu_stutter_count, 1);
        assert_eq!(s3.recommended_gpu_quality_tier, BlurQualityTier::High);
    }

    #[test]
    fn gpu_blur_pass_alone_marks_gpu_dominant_and_downgrades() {
        let mut monitor = FrameHeadroomMonitor::new();
        // CPU is very high (25 ms), so gpu_ms (15 ms) < cpu * 0.80 (20 ms),
        // but blur_pass_ms (5 ms) >= budget * 0.25 (4.17 ms) triggers GPU dominance.
        let s1 = monitor.record_active_frame(sample(100, 25.0, Some(15.0), Some(5.0), 1));
        assert_eq!(s1.bottleneck, FrameBottleneck::Both);
        assert_eq!(s1.recent_gpu_stutter_count, 1);
        assert_eq!(s1.recommended_gpu_quality_tier, BlurQualityTier::High);

        let s2 = monitor.record_active_frame(sample(200, 25.0, Some(15.0), Some(5.0), 2));
        assert_eq!(s2.recommended_gpu_quality_tier, BlurQualityTier::High);

        let s3 = monitor.record_active_frame(sample(300, 25.0, Some(15.0), Some(5.0), 3));
        assert_eq!(s3.recommended_gpu_quality_tier, BlurQualityTier::Medium);
        assert_eq!(s3.gpu_pressure, FramePressureLevel::Overloaded);
        assert_eq!(s3.bottleneck, FrameBottleneck::Both);
    }

    #[test]
    fn tier_downgrade_respects_dwell_and_upgrade_respects_cooldown_and_streak() {
        let mut monitor = FrameHeadroomMonitor::new();

        // Trigger initial downgrade High -> Medium at t=300 ms.
        for i in 1..=3 {
            monitor.record_active_frame(sample(i * 100, 2.0, Some(16.0), None, i));
        }
        let after_first_drop = monitor.snapshot_at(300, 1000.0 / 60.0, false);
        assert_eq!(
            after_first_drop.recommended_gpu_quality_tier,
            BlurQualityTier::Medium
        );
        assert_eq!(after_first_drop.bottleneck, FrameBottleneck::GpuBound);

        // Next 3 bad samples before 1000 ms dwell expires must NOT downgrade to Low.
        for i in 4..=6 {
            let snap =
                monitor.record_active_frame(sample(300 + (i - 3) * 100, 2.0, Some(16.0), None, i));
            assert_eq!(snap.recommended_gpu_quality_tier, BlurQualityTier::Medium);
        }

        // After dwell expires (t >= 1300 ms), 3 consecutive bad samples step down to Low.
        let mut seq = 7;
        for t in [1_300, 1_400, 1_500] {
            monitor.record_active_frame(sample(t, 2.0, Some(16.0), None, seq));
            seq += 1;
        }
        assert_eq!(
            monitor
                .snapshot_at(1_500, 1000.0 / 60.0, false)
                .recommended_gpu_quality_tier,
            BlurQualityTier::Low
        );

        // 10 stable frames before cooldown (1500 + 4000 = 5500 ms) must NOT upgrade.
        for offset in 0..10 {
            let snap = monitor.record_active_frame(sample(
                2_000 + offset * 100,
                2.0,
                Some(4.0),
                None,
                seq,
            ));
            seq += 1;
            assert_eq!(snap.recommended_gpu_quality_tier, BlurQualityTier::Low);
        }

        // Once cooldown has elapsed, the next stable frame steps up one tier (Low -> Medium).
        let upgraded = monitor.record_active_frame(sample(5_600, 2.0, Some(4.0), None, seq));
        assert_eq!(
            upgraded.recommended_gpu_quality_tier,
            BlurQualityTier::Medium
        );
        assert_eq!(upgraded.gpu_pressure, FramePressureLevel::Tight);
    }

    #[test]
    fn sliding_window_expires_old_stutters_and_clears_bottleneck() {
        let mut monitor = FrameHeadroomMonitor::new();
        let s1 = monitor.record_active_frame(sample(100, 25.0, Some(4.0), None, 1));
        assert_eq!(s1.recent_cpu_stutter_count, 1);
        assert_eq!(s1.recent_budget_stutter_count, 1);
        assert_eq!(s1.bottleneck, FrameBottleneck::CpuBound);

        // Healthy frame after stutter_window_ms (5000 ms) expires the old CPU stutter.
        let s2 = monitor.record_active_frame(sample(5_200, 2.0, Some(4.0), None, 2));
        assert_eq!(s2.cpu_pressure, FramePressureLevel::Healthy);
        assert_eq!(s2.gpu_pressure, FramePressureLevel::Healthy);
        assert_eq!(s2.recent_cpu_stutter_count, 0);
        assert_eq!(s2.recent_gpu_stutter_count, 0);
        assert_eq!(s2.recent_budget_stutter_count, 0);
        assert_eq!(s2.bottleneck, FrameBottleneck::None);
    }

    #[test]
    fn reset_restores_initial_state() {
        let mut monitor = FrameHeadroomMonitor::new();
        for i in 1..=3 {
            monitor.record_active_frame(sample(i * 100, 25.0, Some(20.0), None, i));
        }
        monitor.reset();
        let snap = monitor.snapshot_at(1_000, 1000.0 / 60.0, false);
        assert_eq!(snap.active_frame_seq, 0);
        assert_eq!(snap.gpu_sample_seq, 0);
        assert_eq!(snap.cpu_pressure, FramePressureLevel::Healthy);
        assert_eq!(snap.gpu_pressure, FramePressureLevel::Unavailable);
        assert_eq!(snap.bottleneck, FrameBottleneck::None);
        assert_eq!(snap.recent_cpu_stutter_count, 0);
        assert_eq!(snap.recent_gpu_stutter_count, 0);
        assert_eq!(snap.recent_budget_stutter_count, 0);
        assert_eq!(snap.recommended_gpu_quality_tier, BlurQualityTier::High);
    }

    #[test]
    fn retained_mode_idle_decays_overloaded_pressure_and_bottleneck() {
        let mut monitor = FrameHeadroomMonitor::new();
        // Record 3 GPU-dominated + CPU-overloaded frames -> Both Overloaded, tier Medium.
        for i in 1..=3 {
            monitor.record_active_frame(sample(i * 100, 25.0, Some(20.0), None, i));
        }
        let hot = monitor.snapshot_at(300, 1000.0 / 60.0, false);
        assert_eq!(hot.cpu_pressure, FramePressureLevel::Overloaded);
        assert_eq!(hot.gpu_pressure, FramePressureLevel::Overloaded);
        assert_eq!(hot.bottleneck, FrameBottleneck::Both);
        assert_eq!(hot.recommended_gpu_quality_tier, BlurQualityTier::Medium);

        // No new active frames arrive (retained-mode idle past stutter_window_ms = 5000 ms).
        let idle = monitor.snapshot_at(5_400, 1000.0 / 60.0, false);
        assert_eq!(idle.recent_cpu_stutter_count, 0);
        assert_eq!(idle.recent_gpu_stutter_count, 0);
        assert_eq!(idle.recent_budget_stutter_count, 0);
        assert_eq!(idle.cpu_pressure, FramePressureLevel::Healthy);
        // GPU tier is still reduced (< High), so decayed pressure settles at Tight (not Overloaded).
        assert_eq!(idle.gpu_pressure, FramePressureLevel::Tight);
        assert_eq!(idle.bottleneck, FrameBottleneck::None);
        assert_eq!(idle.recommended_gpu_quality_tier, BlurQualityTier::Medium);

        // When GPU is still at High tier (single stutter before downgrade), Overloaded decays to Healthy.
        let mut single = FrameHeadroomMonitor::new();
        let first = single.record_active_frame(sample(100, 2.0, Some(16.0), None, 1));
        assert_eq!(first.recommended_gpu_quality_tier, BlurQualityTier::High);
        let decayed = single.snapshot_at(5_200, 1000.0 / 60.0, false);
        assert_eq!(decayed.gpu_pressure, FramePressureLevel::Healthy);
        assert_eq!(decayed.bottleneck, FrameBottleneck::None);
    }

    #[test]
    fn ring_buffer_wraparound_and_max_frames_clamping() {
        let mut config = FrameHeadroomConfig::default_const();
        config.stutter_window_max_frames = 100; // Exceeds MAX_WINDOW_CAPACITY (30).
        let mut monitor = FrameHeadroomMonitor::with_config(config);

        // Push 10 CPU stutter frames followed by 30 healthy frames (40 total > 30 capacity).
        for i in 1..=10 {
            monitor.record_active_frame(sample(i * 10, 25.0, Some(4.0), None, i));
        }
        let mid = monitor.snapshot_at(100, 1000.0 / 60.0, false);
        assert_eq!(mid.recent_cpu_stutter_count, 10);

        for i in 11..=40 {
            monitor.record_active_frame(sample(i * 10, 2.0, Some(4.0), None, i));
        }
        // All 10 old stutter entries must have been overwritten by wraparound within the 5000 ms window.
        let after = monitor.snapshot_at(400, 1000.0 / 60.0, false);
        assert_eq!(after.active_frame_seq, 40);
        assert_eq!(after.recent_cpu_stutter_count, 0);
        assert_eq!(after.recent_gpu_stutter_count, 0);
        assert_eq!(after.recent_budget_stutter_count, 0);
        assert_eq!(after.cpu_pressure, FramePressureLevel::Healthy);
        assert_eq!(after.bottleneck, FrameBottleneck::None);
    }

    #[test]
    fn non_monotonic_and_equal_timestamps_are_safe() {
        let mut monitor = FrameHeadroomMonitor::new();
        let s1 = monitor.record_active_frame(sample(1_000, 25.0, Some(4.0), None, 1));
        assert_eq!(s1.recent_cpu_stutter_count, 1);

        // Equal timestamp is included safely.
        let s2 = monitor.record_active_frame(sample(1_000, 25.0, Some(4.0), None, 2));
        assert_eq!(s2.recent_cpu_stutter_count, 2);

        // Earlier timestamp must not panic or underflow; future entry (t=1000) is excluded at now=500.
        let s3 = monitor.record_active_frame(sample(500, 2.0, Some(4.0), None, 3));
        assert_eq!(s3.active_frame_seq, 3);
        assert_eq!(s3.recent_cpu_stutter_count, 0);
        assert_eq!(s3.bottleneck, FrameBottleneck::None);
    }

    #[test]
    fn full_four_tier_hysteresis_down_and_up() {
        let mut monitor = FrameHeadroomMonitor::new();
        let mut seq = 1u64;

        // High -> Medium at t=300.
        for t in [100, 200, 300] {
            monitor.record_active_frame(sample(t, 2.0, Some(16.0), None, seq));
            seq += 1;
        }
        assert_eq!(
            monitor
                .snapshot_at(300, 1000.0 / 60.0, false)
                .recommended_gpu_quality_tier,
            BlurQualityTier::Medium
        );

        // Medium -> Low at t=1500 (after 1000 ms dwell).
        for t in [1_300, 1_400, 1_500] {
            monitor.record_active_frame(sample(t, 2.0, Some(16.0), None, seq));
            seq += 1;
        }
        assert_eq!(
            monitor
                .snapshot_at(1_500, 1000.0 / 60.0, false)
                .recommended_gpu_quality_tier,
            BlurQualityTier::Low
        );

        // Low -> UltraLow at t=2700 (after 1000 ms dwell).
        for t in [2_500, 2_600, 2_700] {
            monitor.record_active_frame(sample(t, 2.0, Some(16.0), None, seq));
            seq += 1;
        }
        assert_eq!(
            monitor
                .snapshot_at(2_700, 1000.0 / 60.0, false)
                .recommended_gpu_quality_tier,
            BlurQualityTier::UltraLow
        );

        // Additional bad samples while already at UltraLow must NOT extend last_downgrade_ms past 2700.
        for t in [4_000, 4_100, 4_200] {
            let snap = monitor.record_active_frame(sample(t, 2.0, Some(16.0), None, seq));
            seq += 1;
            assert_eq!(snap.recommended_gpu_quality_tier, BlurQualityTier::UltraLow);
        }

        // 10 stable frames ending at t=6800 (2700 + 4000 cooldown = 6700 ms elapsed) step up UltraLow -> Low.
        for i in 0..10 {
            let t = 5_900 + i * 100;
            monitor.record_active_frame(sample(t, 2.0, Some(4.0), None, seq));
            seq += 1;
        }
        assert_eq!(
            monitor
                .snapshot_at(6_800, 1000.0 / 60.0, false)
                .recommended_gpu_quality_tier,
            BlurQualityTier::Low
        );

        // 10 stable frames ending at t=7800 (1000 ms dwell satisfied) step up Low -> Medium.
        for i in 0..10 {
            let t = 6_900 + i * 100;
            monitor.record_active_frame(sample(t, 2.0, Some(4.0), None, seq));
            seq += 1;
        }
        assert_eq!(
            monitor
                .snapshot_at(7_800, 1000.0 / 60.0, false)
                .recommended_gpu_quality_tier,
            BlurQualityTier::Medium
        );

        // 10 stable frames ending at t=8800 (1000 ms dwell satisfied) step up Medium -> High.
        for i in 0..10 {
            let t = 7_900 + i * 100;
            monitor.record_active_frame(sample(t, 2.0, Some(4.0), None, seq));
            seq += 1;
        }
        let final_snap = monitor.snapshot_at(8_800, 1000.0 / 60.0, false);
        assert_eq!(
            final_snap.recommended_gpu_quality_tier,
            BlurQualityTier::High
        );
        assert_eq!(final_snap.gpu_pressure, FramePressureLevel::Healthy);
        assert_eq!(final_snap.bottleneck, FrameBottleneck::None);
    }
}
