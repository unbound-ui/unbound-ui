//! 统一自动显隐 Presence 状态机、抑制位掩码与退场策略契约（ADR-0161）。
//!
//! 为浮层只读 Ghost 退场、可折叠分栏与动态多栏原语提供单一真理源：
//! - [`PresencePhase`]：三态双向生命周期（`Entering | Settled | Exiting`）；
//! - [`PresenceSuppressionReason`]：单一可组合位掩码，覆盖全部确定性 0ms 瞬切抑制条件；
//! - [`GhostPolicy`]：显式退场快照策略（标准快照、安全壳层占位淡出、`Suppress`）；
//! - [`PresenceMotion`] / [`PresenceMotionOptions`]：纯数值、定长 `Copy`、零堆分配双向状态机，
//!   所有步进与采样接口强制显式传入 [`MotionCategory`] 与 [`MotionPolicy`]，
//!   禁无分类接口与隐式回退。

use std::ops::{BitAnd, BitAndAssign, BitOr, BitOrAssign, Not};

use crate::tokens::{EasingToken, MotionCategory, MotionPolicy, MotionToken};

/// 自动显隐 Presence 生命周期三态阶段。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum PresencePhase {
    /// 正在入场过渡（目标为可见终态 `1.0`）。
    Entering,
    /// 已收敛静息态（可见 `1.0` 或隐藏 `0.0`，零唤醒）。
    #[default]
    Settled,
    /// 正在退场过渡（目标为隐藏终态 `0.0`）。
    Exiting,
}

impl PresencePhase {
    /// 是否处于入场阶段。
    #[inline]
    #[must_use]
    pub const fn is_entering(self) -> bool {
        matches!(self, Self::Entering)
    }

    /// 是否已收敛静息。
    #[inline]
    #[must_use]
    pub const fn is_settled(self) -> bool {
        matches!(self, Self::Settled)
    }

    /// 是否处于退场阶段。
    #[inline]
    #[must_use]
    pub const fn is_exiting(self) -> bool {
        matches!(self, Self::Exiting)
    }

    /// 是否处于活跃过渡中（非静息态）。
    #[inline]
    #[must_use]
    pub const fn is_transitioning(self) -> bool {
        !self.is_settled()
    }
}

/// 校验无双影不变量：`!(live_mounted && ghost_active)`。
#[inline]
#[must_use]
pub const fn satisfies_no_double_image(live_mounted: bool, ghost_active: bool) -> bool {
    !(live_mounted && ghost_active)
}

/// 单一可组合 Presence 抑制位掩码。
///
/// 任意一位命中时，对应过渡必须 0ms 瞬切、立即清空活跃 Ghost 快照且不请求连续帧唤醒。
/// 其中 [`Self::COLD_START`] 仅抑制入场动画，不误伤运行期退场。
#[repr(transparent)]
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct PresenceSuppressionReason(u16);

impl PresenceSuppressionReason {
    /// 无抑制条件。
    pub const NONE: Self = Self(0);
    /// 冷启动首帧（仅抑入场）。
    pub const COLD_START: Self = Self(1 << 0);
    /// 后台切页或作用域冻结（解冻不补播）。
    pub const SCOPED_FREEZE: Self = Self(1 << 1);
    /// 窗口或交叉轴尺寸变化（Resize）。
    pub const RESIZE: Self = Self(1 << 2);
    /// 虚拟滚动槽位复用。
    pub const VIRTUAL_REUSE: Self = Self(1 << 3);
    /// 数据集整批换代（`dataset_epoch` 变更）。
    pub const DATASET_EPOCH_CHANGE: Self = Self(1 << 4);
    /// 拖拽重排抢占。
    pub const DRAG_PREEMPT: Self = Self(1 << 5);
    /// 动效策略禁用（`reduced_motion`、总开关关闭或目标分类关闭）。
    pub const POLICY_DISABLED: Self = Self(1 << 6);
    /// 父级过渡活跃，自动抑制下游次级 FLIP。
    pub const PARENT_TRANSITION_ACTIVE: Self = Self(1 << 7);

    /// 返回底层位值。
    #[inline]
    #[must_use]
    pub const fn bits(self) -> u16 {
        self.0
    }

    /// 是否未命中任何抑制位。
    #[inline]
    #[must_use]
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    /// 是否命中任意抑制位。
    #[inline]
    #[must_use]
    pub const fn any(self) -> bool {
        self.0 != 0
    }

    /// 是否包含指定位掩码中的全部位。
    #[inline]
    #[must_use]
    pub const fn contains(self, other: Self) -> bool {
        (self.0 & other.0) == other.0
    }

    /// 并入指定抑制位。
    #[inline]
    pub fn insert(&mut self, other: Self) {
        self.0 |= other.0;
    }

    /// 移除指定抑制位。
    #[inline]
    pub fn remove(&mut self, other: Self) {
        self.0 &= !other.0;
    }

    /// 返回并入指定抑制位后的新掩码。
    #[inline]
    #[must_use]
    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    /// 返回与指定抑制位的交集。
    #[inline]
    #[must_use]
    pub const fn intersection(self, other: Self) -> Self {
        Self(self.0 & other.0)
    }

    /// 命中任意抑制位时都必须立即清空活跃 Ghost 快照。
    #[inline]
    #[must_use]
    pub const fn should_clear_ghost(self) -> bool {
        self.any()
    }

    /// 是否抑制入场过渡（任意一位命中即抑制）。
    #[inline]
    #[must_use]
    pub const fn suppresses_enter(self) -> bool {
        self.any()
    }

    /// 是否抑制退场过渡（`COLD_START` 仅抑入场，其余任意一位命中均抑制退场）。
    #[inline]
    #[must_use]
    pub const fn suppresses_exit(self) -> bool {
        (self.0 & !Self::COLD_START.0) != 0
    }

    /// 按目标显隐态判断是否应当瞬切。
    #[inline]
    #[must_use]
    pub const fn should_snap_for_target(self, target_present: bool) -> bool {
        if target_present {
            self.suppresses_enter()
        } else {
            self.suppresses_exit()
        }
    }
}

impl BitOr for PresenceSuppressionReason {
    type Output = Self;

    #[inline]
    fn bitor(self, rhs: Self) -> Self::Output {
        Self(self.0 | rhs.0)
    }
}

impl BitOrAssign for PresenceSuppressionReason {
    #[inline]
    fn bitor_assign(&mut self, rhs: Self) {
        self.0 |= rhs.0;
    }
}

impl BitAnd for PresenceSuppressionReason {
    type Output = Self;

    #[inline]
    fn bitand(self, rhs: Self) -> Self::Output {
        Self(self.0 & rhs.0)
    }
}

impl BitAndAssign for PresenceSuppressionReason {
    #[inline]
    fn bitand_assign(&mut self, rhs: Self) {
        self.0 &= rhs.0;
    }
}

impl Not for PresenceSuppressionReason {
    type Output = Self;

    #[inline]
    fn not(self) -> Self::Output {
        Self(!self.0)
    }
}

/// 退场只读 Ghost 快照策略。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum GhostPolicy {
    /// 标准只读图元快照退场。
    #[default]
    Snapshot,
    /// 安全壳层占位淡出（外部纹理/媒体/3D/自定义绘制视口默认，不保活外部纹理句柄）。
    ShellPlaceholder,
    /// 显式禁用退场 Ghost（关闭当帧 0ms 瞬切）。
    Suppress,
}

impl GhostPolicy {
    /// 当前策略是否允许执行退场 Ghost 动画。
    #[inline]
    #[must_use]
    pub const fn allows_ghost(self) -> bool {
        !matches!(self, Self::Suppress)
    }

    /// 当前策略是否允许捕获原始图元切片（仅 [`Self::Snapshot`] 为 `true`）。
    #[inline]
    #[must_use]
    pub const fn captures_primitives(self) -> bool {
        matches!(self, Self::Snapshot)
    }
}

/// [`PresenceMotion`] 构造配置（定长 `Copy`）。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct PresenceMotionOptions {
    /// 入场语义令牌。
    pub enter_token: MotionToken,
    /// 退场语义令牌。
    pub exit_token: MotionToken,
    /// 位移/裁剪通道绑定的显式动效分类。
    pub movement_category: MotionCategory,
    /// 透明度淡变通道绑定的显式动效分类。
    pub fade_category: MotionCategory,
    /// 退场 Ghost 快照策略。
    pub ghost_policy: GhostPolicy,
}

impl PresenceMotionOptions {
    /// 构造默认浮层 Presence 配置（`PopupSlideEnter` / `PopupSlideExit`、`Movement` + `SurfaceFade`）。
    #[must_use]
    pub const fn popup_slide(ghost_policy: GhostPolicy) -> Self {
        Self {
            enter_token: MotionToken::PopupSlideEnter,
            exit_token: MotionToken::PopupSlideExit,
            movement_category: MotionCategory::Movement,
            fade_category: MotionCategory::SurfaceFade,
            ghost_policy,
        }
    }

    /// 使用自定义入场/退场令牌与显式双分类构建配置。
    #[must_use]
    pub const fn new(
        enter_token: MotionToken,
        exit_token: MotionToken,
        movement_category: MotionCategory,
        fade_category: MotionCategory,
        ghost_policy: GhostPolicy,
    ) -> Self {
        Self {
            enter_token,
            exit_token,
            movement_category,
            fade_category,
            ghost_policy,
        }
    }
}

impl Default for PresenceMotionOptions {
    fn default() -> Self {
        Self::popup_slide(GhostPolicy::Snapshot)
    }
}

/// Presence 状态机单步或反相操作返回值。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct PresenceStepOutcome {
    /// 是否仍需请求连续帧唤醒。
    pub keep_animating: bool,
    /// 宿主是否应立即清空活跃 Ghost 快照。
    pub clear_ghost: bool,
    /// 触发瞬切的抑制位；未命中时为 [`PresenceSuppressionReason::NONE`]。
    pub suppression: PresenceSuppressionReason,
    /// 操作后的生命周期阶段。
    pub phase: PresencePhase,
}

/// Presence 当前帧采样输出（定长 `Copy`）。
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct PresenceSample {
    /// 当前阶段。
    pub phase: PresencePhase,
    /// 主时间轴归一化可见进度（`0.0` 隐藏、`1.0` 可见）。
    pub progress: f32,
    /// 经位移分类门控后的归一化进度（分类关闭时直接落到目标终态）。
    pub movement_progress: f32,
    /// 经淡变分类门控后的透明度（分类关闭时直接落到目标终态）。
    pub opacity: f32,
    /// 当前是否仍在过渡中。
    pub active: bool,
}

/// 统一双向 Presence 纯数据状态机（定长 `Copy`，零堆分配）。
///
/// 支持 `Entering | Settled | Exiting` 三态切换与任意进度中途反相（`jump = 0.0`），
/// 所有推进与采样接口强制显式消费 [`MotionCategory`] 与 [`MotionPolicy`]。
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct PresenceMotion {
    phase: PresencePhase,
    target_present: bool,
    from_progress: f32,
    elapsed: f32,
    duration: f32,
    easing: EasingToken,
    enter_token: MotionToken,
    exit_token: MotionToken,
    ghost_policy: GhostPolicy,
}

impl PresenceMotion {
    /// 构造处于指定静息态的 Presence 状态机。
    #[must_use]
    pub const fn settled(present: bool, options: PresenceMotionOptions) -> Self {
        let p = if present { 1.0 } else { 0.0 };
        Self {
            phase: PresencePhase::Settled,
            target_present: present,
            from_progress: p,
            elapsed: 0.0,
            duration: 0.0,
            easing: options.enter_token.easing(),
            enter_token: options.enter_token,
            exit_token: options.exit_token,
            ghost_policy: options.ghost_policy,
        }
    }

    /// 显式切换目标显隐态并在必要时从当前进度平滑反相。
    pub fn set_present(
        &mut self,
        present: bool,
        movement_category: MotionCategory,
        fade_category: MotionCategory,
        policy: MotionPolicy,
        suppression: PresenceSuppressionReason,
    ) -> PresenceStepOutcome {
        if present {
            self.reverse_to_enter(movement_category, fade_category, policy, suppression)
        } else {
            self.reverse_to_exit(movement_category, fade_category, policy, suppression)
        }
    }

    /// 从当前进度平滑反相至 [`PresencePhase::Entering`]。
    ///
    /// - 若已以可见为目标且处于入场或静息态，则保持现状不重置时间轴；
    /// - 若命中抑制位，或 `movement_category` 与 `fade_category` 均被策略关闭 / `reduced_motion == true`，
    ///   则 0ms 瞬切至可见终态并标记 `clear_ghost = true`；
    /// - 否则以当前实时进度 `p` 为起点，按剩余行程 `1.0 - p` 等比缩放时长，保证反相瞬间零跳变。
    pub fn reverse_to_enter(
        &mut self,
        movement_category: MotionCategory,
        fade_category: MotionCategory,
        policy: MotionPolicy,
        suppression: PresenceSuppressionReason,
    ) -> PresenceStepOutcome {
        let mut effective_suppression = suppression;
        if policy.should_snap_for(movement_category, false)
            && policy.should_snap_for(fade_category, false)
        {
            effective_suppression |= PresenceSuppressionReason::POLICY_DISABLED;
        }
        if effective_suppression.suppresses_enter() {
            self.snap_to(true);
            return PresenceStepOutcome {
                keep_animating: false,
                clear_ghost: true,
                suppression: effective_suppression,
                phase: PresencePhase::Settled,
            };
        }

        if self.target_present && !self.phase.is_exiting() {
            return PresenceStepOutcome {
                keep_animating: self.phase.is_transitioning(),
                clear_ghost: false,
                suppression: PresenceSuppressionReason::NONE,
                phase: self.phase,
            };
        }

        let current = self.raw_progress();
        let remaining = (1.0 - current).clamp(0.0, 1.0);
        let base_duration = self.enter_token.duration().secs();
        let scaled_duration = if base_duration.is_finite() && base_duration > 0.0 {
            base_duration * remaining
        } else {
            0.0
        };

        if remaining <= f32::EPSILON || scaled_duration <= 0.0 {
            self.snap_to(true);
            return PresenceStepOutcome {
                keep_animating: false,
                clear_ghost: true,
                suppression: PresenceSuppressionReason::NONE,
                phase: PresencePhase::Settled,
            };
        }

        self.phase = PresencePhase::Entering;
        self.target_present = true;
        self.from_progress = current;
        self.elapsed = 0.0;
        self.duration = scaled_duration;
        self.easing = self.enter_token.easing();
        // 同键重开反相入场时，宿主必须立即撤销活跃退场 Ghost 以满足无双影不变量。
        PresenceStepOutcome {
            keep_animating: true,
            clear_ghost: true,
            suppression: PresenceSuppressionReason::NONE,
            phase: PresencePhase::Entering,
        }
    }

    /// 从当前进度平滑反相至 [`PresencePhase::Exiting`]。
    ///
    /// - 若已以隐藏为目标且处于退场或静息态，则保持现状不重置时间轴；
    /// - 若 [`GhostPolicy::Suppress`]、命中退场抑制位，或双分类均关闭 / `reduced_motion == true`，
    ///   则 0ms 瞬切至隐藏终态并标记 `clear_ghost = true`；
    /// - 否则以当前实时进度 `p` 为起点，按剩余行程 `p` 等比缩放退场时长，保证反相瞬间零跳变。
    pub fn reverse_to_exit(
        &mut self,
        movement_category: MotionCategory,
        fade_category: MotionCategory,
        policy: MotionPolicy,
        suppression: PresenceSuppressionReason,
    ) -> PresenceStepOutcome {
        let mut effective_suppression = suppression;
        if policy.should_snap_for(movement_category, false)
            && policy.should_snap_for(fade_category, false)
        {
            effective_suppression |= PresenceSuppressionReason::POLICY_DISABLED;
        }
        if effective_suppression.suppresses_exit() || !self.ghost_policy.allows_ghost() {
            self.snap_to(false);
            return PresenceStepOutcome {
                keep_animating: false,
                clear_ghost: true,
                suppression: effective_suppression,
                phase: PresencePhase::Settled,
            };
        }

        if !self.target_present && !self.phase.is_entering() {
            return PresenceStepOutcome {
                keep_animating: self.phase.is_transitioning(),
                clear_ghost: self.phase.is_settled(),
                suppression: PresenceSuppressionReason::NONE,
                phase: self.phase,
            };
        }

        let current = self.raw_progress();
        let remaining = current.clamp(0.0, 1.0);
        let base_duration = self.exit_token.duration().secs();
        let scaled_duration = if base_duration.is_finite() && base_duration > 0.0 {
            base_duration * remaining
        } else {
            0.0
        };

        if remaining <= f32::EPSILON || scaled_duration <= 0.0 {
            self.snap_to(false);
            return PresenceStepOutcome {
                keep_animating: false,
                clear_ghost: true,
                suppression: PresenceSuppressionReason::NONE,
                phase: PresencePhase::Settled,
            };
        }

        self.phase = PresencePhase::Exiting;
        self.target_present = false;
        self.from_progress = current;
        self.elapsed = 0.0;
        self.duration = scaled_duration;
        self.easing = self.exit_token.easing();
        PresenceStepOutcome {
            keep_animating: true,
            clear_ghost: false,
            suppression: PresenceSuppressionReason::NONE,
            phase: PresencePhase::Exiting,
        }
    }

    /// 在显式双分类、[`MotionPolicy`] 与 [`PresenceSuppressionReason`] 约束下推进 `dt` 秒。
    pub fn step(
        &mut self,
        dt: f32,
        movement_category: MotionCategory,
        fade_category: MotionCategory,
        policy: MotionPolicy,
        suppression: PresenceSuppressionReason,
    ) -> PresenceStepOutcome {
        let mut effective_suppression = suppression;
        if policy.should_snap_for(movement_category, false)
            && policy.should_snap_for(fade_category, false)
        {
            effective_suppression |= PresenceSuppressionReason::POLICY_DISABLED;
        }

        if effective_suppression.should_snap_for_target(self.target_present) {
            let was_exiting = self.phase.is_exiting();
            self.snap_to(self.target_present);
            return PresenceStepOutcome {
                keep_animating: false,
                clear_ghost: effective_suppression.should_clear_ghost() || was_exiting,
                suppression: effective_suppression,
                phase: PresencePhase::Settled,
            };
        }

        if !self.phase.is_transitioning() {
            return PresenceStepOutcome {
                keep_animating: false,
                clear_ghost: false,
                suppression: PresenceSuppressionReason::NONE,
                phase: PresencePhase::Settled,
            };
        }

        if !self.duration.is_finite() || self.duration <= 0.0 {
            let was_exiting = self.phase.is_exiting();
            self.snap_to(self.target_present);
            return PresenceStepOutcome {
                keep_animating: false,
                clear_ghost: was_exiting,
                suppression: PresenceSuppressionReason::NONE,
                phase: PresencePhase::Settled,
            };
        }

        let driver_category = if !policy.should_snap_for(movement_category, false) {
            movement_category
        } else {
            fade_category
        };
        let scaled_dt = policy.effective_dt_for(driver_category, dt);
        if scaled_dt <= 0.0 {
            return PresenceStepOutcome {
                keep_animating: true,
                clear_ghost: false,
                suppression: PresenceSuppressionReason::NONE,
                phase: self.phase,
            };
        }

        self.elapsed = (self.elapsed + scaled_dt).min(self.duration);
        if self.elapsed >= self.duration || (self.duration - self.elapsed) <= self.duration * 1e-5 {
            let was_exiting = self.phase.is_exiting();
            self.snap_to(self.target_present);
            return PresenceStepOutcome {
                keep_animating: false,
                clear_ghost: was_exiting,
                suppression: PresenceSuppressionReason::NONE,
                phase: PresencePhase::Settled,
            };
        }

        PresenceStepOutcome {
            keep_animating: true,
            clear_ghost: false,
            suppression: PresenceSuppressionReason::NONE,
            phase: self.phase,
        }
    }

    /// 立即吸附至指定静息态（可见 `true` 或隐藏 `false`）。
    pub fn snap_to(&mut self, present: bool) {
        let p = if present { 1.0 } else { 0.0 };
        self.phase = PresencePhase::Settled;
        self.target_present = present;
        self.from_progress = p;
        self.elapsed = 0.0;
        self.duration = 0.0;
    }

    /// 采样当前帧在显式双分类与策略门控下的输出。
    #[must_use]
    pub fn sample(
        &self,
        movement_category: MotionCategory,
        fade_category: MotionCategory,
        policy: MotionPolicy,
    ) -> PresenceSample {
        let target = if self.target_present { 1.0 } else { 0.0 };
        let progress = self.raw_progress();
        let movement_enabled = !policy.should_snap_for(movement_category, false);
        let fade_enabled = !policy.should_snap_for(fade_category, false);
        PresenceSample {
            phase: self.phase,
            progress,
            movement_progress: if movement_enabled { progress } else { target },
            opacity: if fade_enabled { progress } else { target },
            active: self.phase.is_transitioning(),
        }
    }

    /// 返回当前未经过分类覆盖的实时进度（`[0.0, 1.0]`）。
    #[must_use]
    pub fn raw_progress(&self) -> f32 {
        if !self.phase.is_transitioning() || !self.duration.is_finite() || self.duration <= 0.0 {
            return if self.target_present { 1.0 } else { 0.0 };
        }
        let target = if self.target_present { 1.0 } else { 0.0 };
        let t = (self.elapsed / self.duration).clamp(0.0, 1.0);
        if t <= 0.0 {
            return self.from_progress;
        }
        if t >= 1.0 {
            return target;
        }
        let eased = self.easing.sample(t);
        (self.from_progress + (target - self.from_progress) * eased).clamp(0.0, 1.0)
    }

    /// 当前生命周期阶段。
    #[inline]
    #[must_use]
    pub const fn phase(&self) -> PresencePhase {
        self.phase
    }

    /// 当前是否仍在活跃过渡中。
    #[inline]
    #[must_use]
    pub const fn is_active(&self) -> bool {
        self.phase.is_transitioning()
    }

    /// 当前是否已收敛静息。
    #[inline]
    #[must_use]
    pub const fn is_settled(&self) -> bool {
        self.phase.is_settled()
    }

    /// 目标是否为可见态。
    #[inline]
    #[must_use]
    pub const fn target_present(&self) -> bool {
        self.target_present
    }

    /// 退场 Ghost 快照策略。
    #[inline]
    #[must_use]
    pub const fn ghost_policy(&self) -> GhostPolicy {
        self.ghost_policy
    }

    /// 当前或最近一次过渡的总时长（秒）。
    #[inline]
    #[must_use]
    pub const fn duration_secs(&self) -> f32 {
        self.duration
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tokens::CategoryMotionPolicy;

    #[test]
    fn phase_helpers_and_no_double_image_invariant() {
        assert!(PresencePhase::Entering.is_entering());
        assert!(PresencePhase::Entering.is_transitioning());
        assert!(!PresencePhase::Entering.is_settled());

        assert!(PresencePhase::Settled.is_settled());
        assert!(!PresencePhase::Settled.is_transitioning());

        assert!(PresencePhase::Exiting.is_exiting());
        assert!(PresencePhase::Exiting.is_transitioning());

        assert!(satisfies_no_double_image(false, false));
        assert!(satisfies_no_double_image(true, false));
        assert!(satisfies_no_double_image(false, true));
        assert!(!satisfies_no_double_image(true, true));
    }

    #[test]
    fn suppression_bitmask_covers_all_reasons_and_clears_ghost() {
        let all_reasons = [
            PresenceSuppressionReason::COLD_START,
            PresenceSuppressionReason::SCOPED_FREEZE,
            PresenceSuppressionReason::RESIZE,
            PresenceSuppressionReason::VIRTUAL_REUSE,
            PresenceSuppressionReason::DATASET_EPOCH_CHANGE,
            PresenceSuppressionReason::DRAG_PREEMPT,
            PresenceSuppressionReason::POLICY_DISABLED,
            PresenceSuppressionReason::PARENT_TRANSITION_ACTIVE,
        ];

        assert!(PresenceSuppressionReason::NONE.is_empty());
        assert!(!PresenceSuppressionReason::NONE.should_clear_ghost());
        assert!(!PresenceSuppressionReason::NONE.suppresses_enter());
        assert!(!PresenceSuppressionReason::NONE.suppresses_exit());

        // COLD_START 仅抑制入场，不抑制运行期退场。
        assert!(PresenceSuppressionReason::COLD_START.suppresses_enter());
        assert!(!PresenceSuppressionReason::COLD_START.suppresses_exit());
        assert!(PresenceSuppressionReason::COLD_START.should_clear_ghost());

        let policy = MotionPolicy::normal();
        for reason in all_reasons {
            assert!(reason.any());
            assert!(reason.should_clear_ghost());
            assert!(reason.suppresses_enter());

            let mut motion = PresenceMotion::settled(false, PresenceMotionOptions::default());
            let enter = motion.reverse_to_enter(
                MotionCategory::Movement,
                MotionCategory::SurfaceFade,
                policy,
                reason,
            );
            assert!(!enter.keep_animating);
            assert!(enter.clear_ghost);
            assert_eq!(enter.phase, PresencePhase::Settled);
            assert!(motion.target_present());
            assert_eq!(motion.raw_progress(), 1.0);
        }

        // 组合掩码与位运算。
        let mut combined = PresenceSuppressionReason::RESIZE;
        combined |= PresenceSuppressionReason::PARENT_TRANSITION_ACTIVE;
        assert!(combined.contains(PresenceSuppressionReason::RESIZE));
        assert!(combined.contains(PresenceSuppressionReason::PARENT_TRANSITION_ACTIVE));
        assert!(!combined.contains(PresenceSuppressionReason::DRAG_PREEMPT));
        assert_eq!(
            (combined & PresenceSuppressionReason::RESIZE),
            PresenceSuppressionReason::RESIZE
        );
        combined.remove(PresenceSuppressionReason::RESIZE);
        assert!(!combined.contains(PresenceSuppressionReason::RESIZE));
    }

    #[test]
    fn ghost_policy_variants_match_contract() {
        assert!(GhostPolicy::Snapshot.allows_ghost());
        assert!(GhostPolicy::Snapshot.captures_primitives());

        assert!(GhostPolicy::ShellPlaceholder.allows_ghost());
        assert!(!GhostPolicy::ShellPlaceholder.captures_primitives());

        assert!(!GhostPolicy::Suppress.allows_ghost());
        assert!(!GhostPolicy::Suppress.captures_primitives());

        let policy = MotionPolicy::normal();
        let mut suppressed = PresenceMotion::settled(
            true,
            PresenceMotionOptions::popup_slide(GhostPolicy::Suppress),
        );
        let outcome = suppressed.reverse_to_exit(
            MotionCategory::Movement,
            MotionCategory::SurfaceFade,
            policy,
            PresenceSuppressionReason::NONE,
        );
        assert!(!outcome.keep_animating);
        assert!(outcome.clear_ghost);
        assert_eq!(outcome.phase, PresencePhase::Settled);
        assert!(!suppressed.target_present());
        assert_eq!(suppressed.raw_progress(), 0.0);
    }

    #[test]
    fn mid_flight_reversal_is_continuous_with_zero_jump() {
        let policy = MotionPolicy::normal();
        let options = PresenceMotionOptions::popup_slide(GhostPolicy::Snapshot);
        let mut motion = PresenceMotion::settled(false, options);

        // 开始入场并在约 40% 进度反相退场。
        let enter = motion.reverse_to_enter(
            MotionCategory::Movement,
            MotionCategory::SurfaceFade,
            policy,
            PresenceSuppressionReason::NONE,
        );
        assert!(enter.keep_animating);
        assert!(enter.clear_ghost);
        assert_eq!(enter.phase, PresencePhase::Entering);

        let step_in = motion.step(
            0.04,
            MotionCategory::Movement,
            MotionCategory::SurfaceFade,
            policy,
            PresenceSuppressionReason::NONE,
        );
        assert!(step_in.keep_animating);
        let before_exit = motion.raw_progress();
        assert!(before_exit > 0.2 && before_exit < 0.95);

        let exit = motion.reverse_to_exit(
            MotionCategory::Movement,
            MotionCategory::SurfaceFade,
            policy,
            PresenceSuppressionReason::NONE,
        );
        assert!(exit.keep_animating);
        assert_eq!(exit.phase, PresencePhase::Exiting);
        let after_exit = motion.raw_progress();
        assert!((before_exit - after_exit).abs() < 1e-6);

        // 退场途中再次反相入场（同键快速重开），进度连续无跳变且必须通知清除 Ghost。
        let step_out = motion.step(
            0.03,
            MotionCategory::Movement,
            MotionCategory::SurfaceFade,
            policy,
            PresenceSuppressionReason::NONE,
        );
        assert!(step_out.keep_animating);
        let before_reenter = motion.raw_progress();
        assert!(before_reenter > 0.0 && before_reenter < before_exit);

        let reenter = motion.reverse_to_enter(
            MotionCategory::Movement,
            MotionCategory::SurfaceFade,
            policy,
            PresenceSuppressionReason::NONE,
        );
        assert!(reenter.keep_animating);
        assert!(reenter.clear_ghost);
        assert_eq!(reenter.phase, PresencePhase::Entering);
        let after_reenter = motion.raw_progress();
        assert!((before_reenter - after_reenter).abs() < 1e-6);

        // 推进至收敛，精确落入 Settled + 1.0。
        let settled = motion.step(
            0.5,
            MotionCategory::Movement,
            MotionCategory::SurfaceFade,
            policy,
            PresenceSuppressionReason::NONE,
        );
        assert!(!settled.keep_animating);
        assert_eq!(settled.phase, PresencePhase::Settled);
        assert_eq!(motion.raw_progress(), 1.0);
    }

    #[test]
    fn orthogonal_movement_and_fade_category_gating() {
        let options = PresenceMotionOptions::popup_slide(GhostPolicy::Snapshot);

        // 1. 仅关闭 Movement：位移通道瞬切至 1.0，淡变通道仍平滑推进。
        let no_movement = MotionPolicy::normal().with_category(
            MotionCategory::Movement,
            CategoryMotionPolicy::new(false, 1.0),
        );
        let mut m1 = PresenceMotion::settled(false, options);
        let o1 = m1.reverse_to_enter(
            MotionCategory::Movement,
            MotionCategory::SurfaceFade,
            no_movement,
            PresenceSuppressionReason::NONE,
        );
        assert!(o1.keep_animating);
        let s1 = m1.sample(
            MotionCategory::Movement,
            MotionCategory::SurfaceFade,
            no_movement,
        );
        assert_eq!(s1.movement_progress, 1.0);
        assert_eq!(s1.opacity, 0.0);

        // 2. 仅关闭 SurfaceFade：淡变通道瞬切至 1.0，位移通道仍平滑推进。
        let no_fade = MotionPolicy::normal().with_category(
            MotionCategory::SurfaceFade,
            CategoryMotionPolicy::new(false, 1.0),
        );
        let mut m2 = PresenceMotion::settled(false, options);
        let o2 = m2.reverse_to_enter(
            MotionCategory::Movement,
            MotionCategory::SurfaceFade,
            no_fade,
            PresenceSuppressionReason::NONE,
        );
        assert!(o2.keep_animating);
        let s2 = m2.sample(
            MotionCategory::Movement,
            MotionCategory::SurfaceFade,
            no_fade,
        );
        assert_eq!(s2.movement_progress, 0.0);
        assert_eq!(s2.opacity, 1.0);

        // 3. 双关或 reduced_motion == true：0ms 瞬切且零唤醒。
        let both_off = no_movement.with_category(
            MotionCategory::SurfaceFade,
            CategoryMotionPolicy::new(false, 1.0),
        );
        let mut m3 = PresenceMotion::settled(false, options);
        let o3 = m3.reverse_to_enter(
            MotionCategory::Movement,
            MotionCategory::SurfaceFade,
            both_off,
            PresenceSuppressionReason::NONE,
        );
        assert!(!o3.keep_animating);
        assert!(o3.clear_ghost);
        assert_eq!(o3.suppression, PresenceSuppressionReason::POLICY_DISABLED);
        assert_eq!(m3.raw_progress(), 1.0);

        let mut m4 = PresenceMotion::settled(false, options);
        let o4 = m4.reverse_to_enter(
            MotionCategory::Movement,
            MotionCategory::SurfaceFade,
            MotionPolicy::reduced(),
            PresenceSuppressionReason::NONE,
        );
        assert!(!o4.keep_animating);
        assert!(o4.clear_ghost);
        assert_eq!(o4.suppression, PresenceSuppressionReason::POLICY_DISABLED);
        assert_eq!(m4.raw_progress(), 1.0);
    }
}
