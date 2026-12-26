pub const DEFAULT_ONESHOT_THRESHOLD_BYTES: u64 = 32 << 20;

pub const DEFAULT_SHRINK_DIVISOR: u64 = 4;

pub const DEFAULT_SHRINK_AFTER_FRAMES: u64 = 120;

pub const DEFAULT_MIN_RESIDENT_BYTES: u64 = 256 << 10;

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct StagingShrinkPolicy {
    pub min_resident_bytes: u64,
    pub oneshot_threshold_bytes: u64,
    pub shrink_divisor: u64,
    pub shrink_after_frames: u64,
}

impl Default for StagingShrinkPolicy {
    fn default() -> Self {
        Self::with_min_resident(DEFAULT_MIN_RESIDENT_BYTES)
    }
}

impl StagingShrinkPolicy {
    #[inline]
    #[must_use]
    pub const fn with_min_resident(min_resident_bytes: u64) -> Self {
        Self {
            min_resident_bytes,
            oneshot_threshold_bytes: DEFAULT_ONESHOT_THRESHOLD_BYTES,
            shrink_divisor: DEFAULT_SHRINK_DIVISOR,
            shrink_after_frames: DEFAULT_SHRINK_AFTER_FRAMES,
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum StagingDecision {
    Reuse,
    Grow { target_bytes: u64 },
    OneShot { bytes: u64 },
    Shrink { target_bytes: u64 },
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct AdaptiveStagingTracker {
    policy: StagingShrinkPolicy,
    low_water_streak: u64,
    peak_during_window: u64,
}

impl Default for AdaptiveStagingTracker {
    fn default() -> Self {
        Self::new(StagingShrinkPolicy::default())
    }
}

impl AdaptiveStagingTracker {
    #[inline]
    #[must_use]
    pub const fn new(policy: StagingShrinkPolicy) -> Self {
        Self {
            policy,
            low_water_streak: 0,
            peak_during_window: 0,
        }
    }

    #[inline]
    #[must_use]
    pub const fn policy(&self) -> StagingShrinkPolicy {
        self.policy
    }

    #[inline]
    #[must_use]
    pub const fn low_water_streak(&self) -> u64 {
        self.low_water_streak
    }

    #[inline]
    pub fn reset(&mut self) {
        self.low_water_streak = 0;
        self.peak_during_window = 0;
    }

    pub fn evaluate(&mut self, current_capacity: u64, needed_bytes: u64) -> StagingDecision {
        if needed_bytes == 0 {
            return StagingDecision::Reuse;
        }

        if needed_bytes >= self.policy.oneshot_threshold_bytes && needed_bytes > current_capacity {
            return StagingDecision::OneShot {
                bytes: needed_bytes,
            };
        }

        if current_capacity < needed_bytes {
            let min_cap = self.policy.min_resident_bytes.max(1);
            let doubled = current_capacity.saturating_mul(2);
            let base = needed_bytes.max(min_cap).max(doubled);
            let rounded = base.checked_next_power_of_two().unwrap_or(base);
            let target_bytes = if needed_bytes < self.policy.oneshot_threshold_bytes
                && self.policy.oneshot_threshold_bytes >= min_cap
            {
                rounded.min(self.policy.oneshot_threshold_bytes)
            } else {
                rounded
            };
            self.low_water_streak = 0;
            self.peak_during_window = needed_bytes;
            return StagingDecision::Grow { target_bytes };
        }

        if current_capacity > self.policy.min_resident_bytes {
            let divisor = self.policy.shrink_divisor.max(2);
            let low_threshold = current_capacity / divisor;
            if needed_bytes <= low_threshold {
                self.low_water_streak = self.low_water_streak.saturating_add(1);
                self.peak_during_window = self.peak_during_window.max(needed_bytes);
                let threshold_frames = self.policy.shrink_after_frames.max(1);
                if self.low_water_streak >= threshold_frames {
                    let target_bytes = self.compute_shrink_target(current_capacity, needed_bytes);
                    self.low_water_streak = 0;
                    self.peak_during_window = 0;
                    if target_bytes < current_capacity {
                        return StagingDecision::Shrink { target_bytes };
                    }
                }
            } else {
                self.low_water_streak = 0;
                self.peak_during_window = 0;
            }
        } else {
            self.low_water_streak = 0;
            self.peak_during_window = 0;
        }

        StagingDecision::Reuse
    }

    pub fn record_idle_frame(&mut self, current_capacity: u64) -> Option<u64> {
        if current_capacity <= self.policy.min_resident_bytes {
            self.low_water_streak = 0;
            self.peak_during_window = 0;
            return None;
        }
        self.low_water_streak = self.low_water_streak.saturating_add(1);
        let threshold_frames = self.policy.shrink_after_frames.max(1);
        if self.low_water_streak >= threshold_frames {
            let target = self.compute_shrink_target(current_capacity, 0);
            self.low_water_streak = 0;
            self.peak_during_window = 0;
            if target < current_capacity {
                return Some(target);
            }
        }
        None
    }

    pub fn force_trim_target(&mut self, current_capacity: u64) -> Option<u64> {
        self.low_water_streak = 0;
        self.peak_during_window = 0;
        if current_capacity > self.policy.min_resident_bytes {
            Some(self.policy.min_resident_bytes)
        } else {
            None
        }
    }

    fn compute_shrink_target(&self, current_capacity: u64, current_needed: u64) -> u64 {
        let floor = self.policy.min_resident_bytes;
        if floor == 0 && self.peak_during_window == 0 && current_needed == 0 {
            return 0;
        }
        let peak_guard = self
            .peak_during_window
            .max(current_needed)
            .saturating_mul(2)
            .max(floor);
        let peak_rounded = peak_guard.checked_next_power_of_two().unwrap_or(peak_guard);
        let halved = (current_capacity / 2).max(floor);
        halved.max(peak_rounded).min(current_capacity)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn evaluate_handles_grow_reuse_and_oneshot_threshold() {
        let policy = StagingShrinkPolicy {
            min_resident_bytes: 2 << 20,
            oneshot_threshold_bytes: 32 << 20,
            shrink_divisor: 4,
            shrink_after_frames: 4,
        };
        let mut tracker = AdaptiveStagingTracker::new(policy);

        assert_eq!(
            tracker.evaluate(0, 512 << 10),
            StagingDecision::Grow {
                target_bytes: 2 << 20
            }
        );

        assert_eq!(tracker.evaluate(2 << 20, 1 << 20), StagingDecision::Reuse);

        assert_eq!(
            tracker.evaluate(2 << 20, 5 << 20),
            StagingDecision::Grow {
                target_bytes: 8 << 20
            }
        );

        assert_eq!(
            tracker.evaluate(8 << 20, 32 << 20),
            StagingDecision::OneShot { bytes: 32 << 20 }
        );
        assert_eq!(
            tracker.evaluate(0, 48 << 20),
            StagingDecision::OneShot { bytes: 48 << 20 }
        );
    }

    #[test]
    fn evaluate_shrinks_after_consecutive_low_water_frames_and_resets_on_spike() {
        let policy = StagingShrinkPolicy {
            min_resident_bytes: 2 << 20,
            oneshot_threshold_bytes: 32 << 20,
            shrink_divisor: 4,
            shrink_after_frames: 3,
        };
        let mut tracker = AdaptiveStagingTracker::new(policy);
        let cap = 16 << 20;

        assert_eq!(tracker.evaluate(cap, 1 << 20), StagingDecision::Reuse);
        assert_eq!(tracker.evaluate(cap, 1 << 20), StagingDecision::Reuse);
        assert_eq!(tracker.low_water_streak(), 2);

        assert_eq!(tracker.evaluate(cap, 6 << 20), StagingDecision::Reuse);
        assert_eq!(tracker.low_water_streak(), 0);

        assert_eq!(tracker.evaluate(cap, 512 << 10), StagingDecision::Reuse);
        assert_eq!(tracker.evaluate(cap, 512 << 10), StagingDecision::Reuse);
        assert_eq!(
            tracker.evaluate(cap, 512 << 10),
            StagingDecision::Shrink {
                target_bytes: 8 << 20
            }
        );
        assert_eq!(tracker.low_water_streak(), 0);
    }

    #[test]
    fn record_idle_frame_shrinks_down_to_min_resident_floor() {
        let policy = StagingShrinkPolicy {
            min_resident_bytes: 2 << 20,
            oneshot_threshold_bytes: 32 << 20,
            shrink_divisor: 4,
            shrink_after_frames: 2,
        };
        let mut tracker = AdaptiveStagingTracker::new(policy);

        assert_eq!(tracker.record_idle_frame(8 << 20), None);
        assert_eq!(tracker.record_idle_frame(8 << 20), Some(4 << 20));

        assert_eq!(tracker.record_idle_frame(4 << 20), None);
        assert_eq!(tracker.record_idle_frame(4 << 20), Some(2 << 20));

        assert_eq!(tracker.record_idle_frame(2 << 20), None);
        assert_eq!(tracker.record_idle_frame(2 << 20), None);
    }

    #[test]
    fn force_trim_target_trims_only_above_min_resident_and_resets_streak() {
        let policy = StagingShrinkPolicy {
            min_resident_bytes: 2 << 20,
            oneshot_threshold_bytes: 32 << 20,
            shrink_divisor: 4,
            shrink_after_frames: 10,
        };
        let mut tracker = AdaptiveStagingTracker::new(policy);

        assert_eq!(tracker.record_idle_frame(16 << 20), None);
        assert_eq!(tracker.low_water_streak(), 1);

        assert_eq!(tracker.force_trim_target(16 << 20), Some(2 << 20));
        assert_eq!(tracker.low_water_streak(), 0);
        assert_eq!(tracker.force_trim_target(2 << 20), None);
        assert_eq!(tracker.force_trim_target(1 << 20), None);
    }

    #[test]
    fn zero_min_resident_shrinks_idle_slot_directly_to_zero() {
        let policy = StagingShrinkPolicy {
            min_resident_bytes: 0,
            oneshot_threshold_bytes: 32 << 20,
            shrink_divisor: 4,
            shrink_after_frames: 2,
        };
        let mut tracker = AdaptiveStagingTracker::new(policy);

        assert_eq!(tracker.record_idle_frame(4 << 20), None);
        assert_eq!(tracker.record_idle_frame(4 << 20), Some(0));
        assert_eq!(tracker.record_idle_frame(0), None);

        assert_eq!(tracker.force_trim_target(4 << 20), Some(0));
        assert_eq!(tracker.force_trim_target(0), None);
    }

    #[test]
    fn default_min_resident_is_256_kib_and_shrinks_idle_capacity_to_floor() {
        assert_eq!(DEFAULT_MIN_RESIDENT_BYTES, 256 << 10);
        let default_policy = StagingShrinkPolicy::default();
        assert_eq!(default_policy.min_resident_bytes, 256 << 10);

        let mut tracker = AdaptiveStagingTracker::new(default_policy);
        let mut cap = 2 << 20;
        let expected_steps = [1 << 20, 512 << 10, 256 << 10];
        for expected in expected_steps {
            for _ in 0..(DEFAULT_SHRINK_AFTER_FRAMES - 1) {
                assert_eq!(tracker.record_idle_frame(cap), None);
            }
            assert_eq!(tracker.record_idle_frame(cap), Some(expected));
            cap = expected;
        }
        for _ in 0..DEFAULT_SHRINK_AFTER_FRAMES {
            assert_eq!(tracker.record_idle_frame(cap), None);
        }
    }
}
