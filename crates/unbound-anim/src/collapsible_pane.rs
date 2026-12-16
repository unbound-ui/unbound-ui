//! 可折叠面板三态动效状态机（[`CollapsiblePaneAnimator`]）。
//!
//! 遵循 ADR 0037 与 ADR 0107 动画保活协议：
//! - 区分入场（`Appear`，220 ms `Decelerate`，复用 [`MotionToken::PageEntrance`]）、
//!   展开（`Expand`，180 ms `FastOutSlowIn`，复用 [`MotionToken::PanelResize`]）与
//!   折叠（`Collapse`，160 ms `FastOutSlowIn`，使用 [`MotionToken::PanelCollapse`]）三态语义；
//! - 中途反相以当前插值 `progress()` 为新起点，并按剩余行程 `base_duration * |target - current|`
//!   等比缩放时长，消除位置跳变与粘滞感；
//! - 拖拽抢占或外部中断时通过 [`CollapsiblePaneAnimator::snap_to`] 立即吸附终态；
//! - 完整消费 [`MotionPolicy`]（`reduced_motion` 0 ms 瞬切与 `speed_scale ∈ [0.05, 2.0]`），
//!   在到达终态的精确收敛帧返回 `true` 以便宿主完成最后一次布局/卸载切换，随后帧严格返回 `false`。

use crate::tokens::{EasingToken, MotionCategory, MotionPolicy, MotionToken};

/// 可折叠面板的过渡语义类型。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum CollapsiblePaneTransition {
    /// 面板首次入场显现（220 ms / `Decelerate`，复用 [`MotionToken::PageEntrance`]）。
    Appear,
    /// 面板从折叠态展开（180 ms / `FastOutSlowIn`，复用 [`MotionToken::PanelResize`]）。
    Expand,
    /// 面板从展开态折叠收起（160 ms / `FastOutSlowIn`，使用 [`MotionToken::PanelCollapse`]）。
    Collapse,
}

impl CollapsiblePaneTransition {
    /// 返回该过渡类型对应的语义动效令牌。
    #[must_use]
    pub const fn motion_token(self) -> MotionToken {
        match self {
            Self::Appear => MotionToken::PageEntrance,
            Self::Expand => MotionToken::PanelResize,
            Self::Collapse => MotionToken::PanelCollapse,
        }
    }

    /// 返回该过渡类型归属的四分类动效类别（均归属 [`MotionCategory::Movement`]）。
    #[must_use]
    pub const fn category(self) -> MotionCategory {
        self.motion_token().category()
    }

    /// 返回该过渡类型的目标归一化进度（`Appear` / `Expand` 为 `1.0`，`Collapse` 为 `0.0`）。
    #[must_use]
    pub const fn target_progress(self) -> f32 {
        match self {
            Self::Appear | Self::Expand => 1.0,
            Self::Collapse => 0.0,
        }
    }
}

/// 纯值可折叠面板动效状态机。
///
/// 维护归一化展开进度 `progress ∈ [0.0, 1.0]`，无平台依赖且无堆分配，
/// 供分栏容器在过渡期间驱动外层裁切槽位、内层位移与延迟卸载。
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct CollapsiblePaneAnimator {
    /// 当前过渡起点（范围 `[0.0, 1.0]`）。
    from: f32,
    /// 当前目标进度（范围 `[0.0, 1.0]`）。
    to: f32,
    /// 当前过渡已推进的基准时间（秒，范围 `[0.0, duration]`）。
    elapsed: f32,
    /// 当前过渡经剩余行程缩放后的基准总时长（秒）。
    duration: f32,
    /// 当前过渡采用的缓动曲线。
    easing: EasingToken,
    /// 当前是否处于活跃过渡中。
    animating: bool,
    /// 当前活跃过渡的语义类型；静息时为 `None`。
    active_transition: Option<CollapsiblePaneTransition>,
}

impl Default for CollapsiblePaneAnimator {
    /// 默认构造为静息折叠态（`progress = 0.0`）。
    fn default() -> Self {
        Self::settled(0.0)
    }
}

impl CollapsiblePaneAnimator {
    /// 构造处于指定归一化进度 `progress ∈ [0.0, 1.0]` 的静息态状态机。
    ///
    /// 适用于会话恢复、后台页签切换或无动画初始化；超出 `[0.0, 1.0]` 的值会被钳制，
    /// 非有限值安全回退为 `0.0`。
    #[must_use]
    pub fn settled(progress: f32) -> Self {
        let clean = sanitize_unit(progress);
        Self {
            from: clean,
            to: clean,
            elapsed: 0.0,
            duration: 0.0,
            easing: EasingToken::FastOutSlowIn,
            animating: false,
            active_transition: None,
        }
    }

    /// 触发面板入场过渡（目标 `1.0`，220 ms `Decelerate`）。
    pub fn appear(&mut self) {
        self.trigger(CollapsiblePaneTransition::Appear);
    }

    /// 触发面板展开过渡（目标 `1.0`，180 ms `FastOutSlowIn`）。
    pub fn expand(&mut self) {
        self.trigger(CollapsiblePaneTransition::Expand);
    }

    /// 触发面板折叠过渡（目标 `0.0`，160 ms `FastOutSlowIn`）。
    pub fn collapse(&mut self) {
        self.trigger(CollapsiblePaneTransition::Collapse);
    }

    /// 按布尔目标切换展开或折叠过渡（`true` 调用 [`Self::expand`]，`false` 调用 [`Self::collapse`]）。
    pub fn set_expanded(&mut self, expanded: bool) {
        if expanded {
            self.expand();
        } else {
            self.collapse();
        }
    }

    /// 显式触发指定三态过渡。
    ///
    /// - 若已处于相同过渡类型且目标一致，则保持原时间轴不重复重置；
    /// - 若当前进度已等于目标，则保持静息态不启动冗余动画；
    /// - 否则以当前插值 `progress()` 为新起点，并按 `base_duration * |target - current|`
    ///   等比缩放本次过渡时长。
    pub fn trigger(&mut self, transition: CollapsiblePaneTransition) {
        let target = transition.target_progress();
        if self.animating
            && self.active_transition == Some(transition)
            && (self.to - target).abs() <= f32::EPSILON
        {
            return;
        }

        let current = self.progress();
        let distance = (target - current).abs();
        let token = transition.motion_token();
        let scaled_duration = token.duration().secs() * distance;

        if distance <= f32::EPSILON || scaled_duration <= 0.0 {
            self.from = target;
            self.to = target;
            self.elapsed = 0.0;
            self.duration = 0.0;
            self.easing = token.easing();
            self.animating = false;
            self.active_transition = None;
            return;
        }

        self.from = current;
        self.to = target;
        self.elapsed = 0.0;
        self.duration = scaled_duration;
        self.easing = token.easing();
        self.animating = true;
        self.active_transition = Some(transition);
    }

    /// 立即吸附至指定归一化进度 `value ∈ [0.0, 1.0]` 并结束活跃状态。
    ///
    /// 用于分隔条拖拽抢占或外部中断；调用后 `is_animating()` 立即为 `false`，
    /// 后续 `step` 严格返回 `false`。
    pub fn snap_to(&mut self, value: f32) {
        let clean = sanitize_unit(value);
        self.from = clean;
        self.to = clean;
        self.elapsed = 0.0;
        self.duration = 0.0;
        self.animating = false;
        self.active_transition = None;
    }

    /// 在给定 [`MotionPolicy`] 下推进 `dt` 秒。
    ///
    /// 返回本帧是否产生可见状态变化或仍需继续驱动帧循环：
    /// - 活跃过渡期间返回 `true`；
    /// - 在到达终态的**精确收敛帧**（含 `reduced_motion == true` 瞬切帧）将内部切换为静息态
    ///   并最后一次返回 `true`，以便宿主完成静态分栏交还或折叠内容卸载；
    /// - 收敛帧之后的任意静息帧严格返回 `false`，确保静息零唤醒。
    pub fn step(&mut self, dt: f32, policy: MotionPolicy) -> bool {
        if !self.animating {
            return false;
        }

        let Some(transition) = self.active_transition else {
            self.animating = false;
            return false;
        };
        let category = transition.category();

        if policy.should_snap_for(category, false)
            || !self.duration.is_finite()
            || self.duration <= 0.0
        {
            self.settle_at_target();
            return true;
        }

        let scaled_dt = policy.effective_dt_for(category, dt);
        if scaled_dt <= 0.0 {
            return true;
        }

        self.elapsed = (self.elapsed + scaled_dt).min(self.duration);
        // 吸收 IEEE 754 浮点累计误差（如 1.8 * 0.05 * 2 与 0.18 间的 1 ULP 偏差），避免多出一帧幽灵帧。
        if self.elapsed >= self.duration || (self.duration - self.elapsed) <= self.duration * 1e-5 {
            self.settle_at_target();
        }
        true
    }

    /// 返回当前归一化展开进度（范围 `[0.0, 1.0]`）；收敛后精确等于目标值，零浮点残留。
    #[must_use]
    pub fn progress(&self) -> f32 {
        if !self.animating || !self.duration.is_finite() || self.duration <= 0.0 {
            return self.to;
        }
        let t = (self.elapsed / self.duration).clamp(0.0, 1.0);
        if t <= 0.0 {
            return self.from;
        }
        if t >= 1.0 {
            return self.to;
        }
        let eased = self.easing.sample(t);
        (self.from + (self.to - self.from) * eased).clamp(0.0, 1.0)
    }

    /// 当前是否仍在活跃过渡中。
    #[must_use]
    pub const fn is_animating(&self) -> bool {
        self.animating
    }

    /// 当前目标是否为展开态（`target >= 0.5`）。
    #[must_use]
    pub fn is_expanded_target(&self) -> bool {
        self.to >= 0.5
    }

    /// 宿主是否应挂载面板内容。
    ///
    /// 过渡期间及展开态返回 `true`；仅当已收敛至 `0.0` 折叠态时返回 `false`，
    /// 以支持宿主在折叠动画结束后延迟卸载面板子树。
    #[must_use]
    pub fn should_mount_content(&self) -> bool {
        self.animating || self.progress() > 0.0
    }

    /// 返回当前目标归一化进度（`[0.0, 1.0]`）。
    #[must_use]
    pub const fn target(&self) -> f32 {
        self.to
    }

    /// 返回当前活跃过渡的语义类型；静息时为 `None`。
    #[must_use]
    pub const fn active_transition(&self) -> Option<CollapsiblePaneTransition> {
        self.active_transition
    }

    /// 返回当前过渡经剩余行程缩放后的基准总时长（秒）；静息时为 `0.0`。
    #[must_use]
    pub const fn duration_secs(&self) -> f32 {
        self.duration
    }

    /// 返回当前或最近一次过渡使用的缓动曲线令牌。
    #[must_use]
    pub const fn easing(&self) -> EasingToken {
        self.easing
    }

    fn settle_at_target(&mut self) {
        let clean_target = sanitize_unit(self.to);
        self.from = clean_target;
        self.to = clean_target;
        self.elapsed = 0.0;
        self.duration = 0.0;
        self.animating = false;
        self.active_transition = None;
    }
}

/// 将任意浮点输入安全归整至 `[0.0, 1.0]`；非有限值回退为 `0.0`。
#[inline]
fn sanitize_unit(value: f32) -> f32 {
    if value.is_finite() {
        value.clamp(0.0, 1.0)
    } else {
        0.0
    }
}
