//! 持久化 Staging 缓冲区低水位弹性缩容与大包一次性直通策略。
//!
//! 本模块提供纯 CPU 可测的状态机 [`AdaptiveStagingTracker`]，供各 Vulkan Staging 上传环
//! （`TileAtlasManager`、`Bc7AtlasManager`、`AtlasSet`、`Renderer::ring_buffer`、`VideoAsyncStagingRing`）
//! 统一复用：
//!
//! * 单次上传达到或超过 `oneshot_threshold_bytes`（默认 32 MiB）且超出当前常驻容量时，
//!   决策为 [`StagingDecision::OneShot`]，使用一次性临时缓冲并在提交后延迟销毁，防止峰值把
//!   常驻水位永久推高；
//! * 正常上传超出当前容量时，按 2 的幂次扩容至不低于 `min_resident_bytes` 的目标容量；
//! * 连续处于低水位（用量 `<= capacity / shrink_divisor`）或连续空闲达到 `shrink_after_frames` 帧后，
//!   按窗口峰值保护下的减半策略触发缩容，避免峰值过后长期滞留闲置宿主显存；
//! * 支持外部主动调用 [`AdaptiveStagingTracker::force_trim_target`] 立即将超水位缓冲裁剪至保底容量。

/// 默认一次性直通大包阈值（32 MiB）。
pub const DEFAULT_ONESHOT_THRESHOLD_BYTES: u64 = 32 << 20;

/// 默认低水位判定除数（用量 `<= capacity / 4` 视为低水位）。
pub const DEFAULT_SHRINK_DIVISOR: u64 = 4;

/// 默认触发弹性缩容所需的连续低水位或空闲帧数（120 帧）。
pub const DEFAULT_SHRINK_AFTER_FRAMES: u64 = 120;

/// 默认常驻 Staging 最小保底容量（256 KiB）。
pub const DEFAULT_MIN_RESIDENT_BYTES: u64 = 256 << 10;

/// 持久化 Staging 缓冲区弹性缩容与一次性大包直通策略配置。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct StagingShrinkPolicy {
    /// 常驻 Staging 缓冲区的最小保底容量（字节）。
    pub min_resident_bytes: u64,
    /// 单次上传达到或超过此字节数且超出当前容量时，走一次性临时缓冲（`OneShot`）。
    pub oneshot_threshold_bytes: u64,
    /// 低水位判定除数（至少为 2；用量 `<= capacity / shrink_divisor` 记为一次低水位）。
    pub shrink_divisor: u64,
    /// 连续低水位或空闲达到该帧数后触发缩容（至少为 1）。
    pub shrink_after_frames: u64,
}

impl Default for StagingShrinkPolicy {
    fn default() -> Self {
        Self::with_min_resident(DEFAULT_MIN_RESIDENT_BYTES)
    }
}

impl StagingShrinkPolicy {
    /// 以指定最小常驻保底容量构造默认弹性策略（32 MiB 一次性直通、1/4 低水位、120 帧缩容）。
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

/// 单次 Staging 缓冲区容量评估结果。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum StagingDecision {
    /// 复用当前常驻 Staging 缓冲区。
    Reuse,
    /// 首次分配或扩容常驻 Staging 缓冲区至 `target_bytes`。
    Grow {
        /// 目标常驻容量（字节）。
        target_bytes: u64,
    },
    /// 本次上传走一次性临时缓冲区，提交后延迟销毁，不改变常驻容量。
    OneShot {
        /// 本次临时缓冲区所需容量（字节）。
        bytes: u64,
    },
    /// 连续低水位触发缩容，将常驻缓冲区重建为 `target_bytes`。
    Shrink {
        /// 缩容后的目标常驻容量（字节）。
        target_bytes: u64,
    },
}

/// 单个 Staging 槽位的自适应水位追踪器。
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
    /// 使用指定策略创建追踪器。
    #[inline]
    #[must_use]
    pub const fn new(policy: StagingShrinkPolicy) -> Self {
        Self {
            policy,
            low_water_streak: 0,
            peak_during_window: 0,
        }
    }

    /// 返回当前生效的策略配置。
    #[inline]
    #[must_use]
    pub const fn policy(&self) -> StagingShrinkPolicy {
        self.policy
    }

    /// 返回当前累计的连续低水位或空闲帧计数。
    #[inline]
    #[must_use]
    pub const fn low_water_streak(&self) -> u64 {
        self.low_water_streak
    }

    /// 重置连续低水位计数与窗口峰值记录。
    #[inline]
    pub fn reset(&mut self) {
        self.low_water_streak = 0;
        self.peak_during_window = 0;
    }

    /// 根据当前常驻容量与本次上传所需字节数给出分配、复用、一次性直通或缩容决策。
    pub fn evaluate(&mut self, current_capacity: u64, needed_bytes: u64) -> StagingDecision {
        if needed_bytes == 0 {
            return StagingDecision::Reuse;
        }

        // 超大单帧上传直接走一次性临时缓冲，避免把常驻水位永久推高。
        if needed_bytes >= self.policy.oneshot_threshold_bytes && needed_bytes > current_capacity {
            return StagingDecision::OneShot {
                bytes: needed_bytes,
            };
        }

        // 容量不足或尚未分配：按 2 的幂次扩容并重置低水位窗口。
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

        // 常驻容量高于保底线时统计低水位连续帧数。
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

    /// 记录一次无上传的空闲帧；若连续空闲达到阈值且当前容量高于保底线，返回缩容目标容量。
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

    /// 主动裁剪当前常驻容量：若当前容量高于 `min_resident_bytes`，重置计数并返回保底目标容量。
    ///
    /// 当 `min_resident_bytes == 0` 且当前容量大于 `0` 时返回 `Some(0)`，表示释放该 Staging 槽位
    /// （置为 `None` 并延迟销毁旧缓冲），而非创建 0 字节 `VkBuffer`。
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

        // 首次小上传按保底容量分配。
        assert_eq!(
            tracker.evaluate(0, 512 << 10),
            StagingDecision::Grow {
                target_bytes: 2 << 20
            }
        );

        // 在当前容量内且高于低水位：直接复用。
        assert_eq!(tracker.evaluate(2 << 20, 1 << 20), StagingDecision::Reuse);

        // 超出当前容量但小于 32 MiB：按 2 的幂次扩容。
        assert_eq!(
            tracker.evaluate(2 << 20, 5 << 20),
            StagingDecision::Grow {
                target_bytes: 8 << 20
            }
        );

        // 达到 32 MiB 阈值且超出常驻容量：走一次性直通，不抬高常驻水位。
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

        // 连续 2 帧低水位（<= 4 MiB），尚未达到 3 帧阈值。
        assert_eq!(tracker.evaluate(cap, 1 << 20), StagingDecision::Reuse);
        assert_eq!(tracker.evaluate(cap, 1 << 20), StagingDecision::Reuse);
        assert_eq!(tracker.low_water_streak(), 2);

        // 中途出现高水位上传（> 4 MiB），重置连续低水位计数。
        assert_eq!(tracker.evaluate(cap, 6 << 20), StagingDecision::Reuse);
        assert_eq!(tracker.low_water_streak(), 0);

        // 重新累计 3 帧低水位后触发减半缩容（16 MiB -> 8 MiB）。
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

        // 8 MiB 空闲 2 帧 -> 4 MiB。
        assert_eq!(tracker.record_idle_frame(8 << 20), None);
        assert_eq!(tracker.record_idle_frame(8 << 20), Some(4 << 20));

        // 4 MiB 空闲 2 帧 -> 2 MiB。
        assert_eq!(tracker.record_idle_frame(4 << 20), None);
        assert_eq!(tracker.record_idle_frame(4 << 20), Some(2 << 20));

        // 已达保底容量后不再继续缩容。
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

        // 连续 2 帧无上传且窗口峰值为 0 时直接返回 0（允许释放槽位为 None 而非缩到 1 字节）。
        assert_eq!(tracker.record_idle_frame(4 << 20), None);
        assert_eq!(tracker.record_idle_frame(4 << 20), Some(0));
        assert_eq!(tracker.record_idle_frame(0), None);

        // 主动裁剪同样返回 Some(0) 表示释放槽位。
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
        // 已降至默认 256 KiB 保底水位后不再继续缩容。
        for _ in 0..DEFAULT_SHRINK_AFTER_FRAMES {
            assert_eq!(tracker.record_idle_frame(cap), None);
        }
    }
}
