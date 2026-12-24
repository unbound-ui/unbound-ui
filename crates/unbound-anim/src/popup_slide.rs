//! 弹层与下拉菜单滑出动效的纯数据状态机（[`PopupSlideMotion`]）。
//!
//! 遵循 ADR-0123 与 ADR-0126 契约：
//! - 纯数值、零渲染与操作系统句柄依赖、零堆分配（定长 `Copy`）；
//! - 视觉模型为「锚点侧单边裁剪揭示 + 轻位移 + 淡入」：
//!   - 基准位移距离 [`POPUP_SLIDE_BASE_OFFSET_DP`]（`12.0 dp`），小高度面板自动钳制为
//!     `min(12.0, panel_height * 0.25)`；
//!   - 透明度按 [`EasingToken::Decelerate`] 曲线从 `0.0` 淡入至 `1.0`；
//!   - 阴影保护裁剪框仅接入边紧贴面板边缘，其余三边统一外扩 [`POPUP_SLIDE_SHADOW_BLEED_DP`]
//!     （`32.0 dp`），避免动画期间截断浮层外扩阴影或收敛末帧出现阴影跳闪；
//! - 全部构造与步进接口显式接收 [`MotionCategory`] 与 [`MotionPolicy`]，在总开关关闭、
//!   目标分类关闭或 `reduced_motion == true` 时首帧即 `t = 1.0` 瞬切，收敛后精确停表。

use unbound_math::{Rect, Vec2};

use crate::presence::{PresencePhase, PresenceStepOutcome, PresenceSuppressionReason};
use crate::tokens::{EasingToken, MotionCategory, MotionPolicy, MotionToken};

/// 弹层滑出动画的基准位移距离（dp）。
pub const POPUP_SLIDE_BASE_OFFSET_DP: f32 = 12.0;

/// 小高度面板的位移上限占面板高度的比例（`min(12.0, panel_height * 0.25)`）。
pub const POPUP_SLIDE_MAX_HEIGHT_RATIO: f32 = 0.25;

/// 阴影保护裁剪框在非接入三边统一外扩的边距（dp）。
pub const POPUP_SLIDE_SHADOW_BLEED_DP: f32 = 32.0;

/// 弹层滑出动画的接入锚点边方向。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum SlideEdge {
    /// 面板紧贴顶边向下滑出（常规向下展开的下拉菜单与右键级联子菜单）。
    #[default]
    FromTop,
    /// 面板紧贴底边向上滑出（贴近视口底部自适应翻转至锚点上方时的空间镜像）。
    FromBottom,
}

/// 弹层滑出状态机在当前帧的采样结果（定长 `Copy`）。
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct PopupSlideSample {
    /// 经缓动曲线采样后的归一化可见进度（范围 `[0.0, 1.0]`，入场收敛为 `1.0`，退场收敛为 `0.0`）。
    pub progress: f32,
    /// 当前帧应施加给面板与毛玻璃背板的视觉平移偏移（dp，入场收敛后精确为 `Vec2::ZERO`）。
    pub offset: Vec2,
    /// 当前帧应施加给面板与毛玻璃背板的透明度（范围 `[0.0, 1.0]`，入场收敛为 `1.0`，退场收敛为 `0.0`）。
    pub opacity: f32,
    /// 当前帧的锚点侧单边裁剪框（其余三边外扩 `32.0 dp` 保护阴影）；收敛后为 `None`。
    pub clip_rect: Option<Rect>,
}

/// 计算给定面板高度下的有效滑出位移距离（dp）：`min(12.0, max(0.0, panel_height) * 0.25)`。
///
/// 非有限值或非正高度安全返回 `0.0`。
#[inline]
#[must_use]
pub fn clamped_slide_distance(panel_height: f32) -> f32 {
    if !panel_height.is_finite() || panel_height <= 0.0 {
        return 0.0;
    }
    POPUP_SLIDE_BASE_OFFSET_DP.min(panel_height * POPUP_SLIDE_MAX_HEIGHT_RATIO)
}

/// 根据面板终态矩形与接入方向推导三边 `+32.0 dp` 阴影保护裁剪矩形。
///
/// - [`SlideEdge::FromTop`]：顶边紧贴 `panel_rect.origin.y`，左、右、底三边各外扩 `32.0 dp`；
/// - [`SlideEdge::FromBottom`]：底边紧贴 `panel_rect.max().y`，左、右、顶三边各外扩 `32.0 dp`。
#[inline]
#[must_use]
pub fn shadow_safe_clip_rect(panel_rect: Rect, edge: SlideEdge) -> Rect {
    let bleed = POPUP_SLIDE_SHADOW_BLEED_DP;
    let ox = if panel_rect.origin.x.is_finite() {
        panel_rect.origin.x
    } else {
        0.0
    };
    let oy = if panel_rect.origin.y.is_finite() {
        panel_rect.origin.y
    } else {
        0.0
    };
    let width = if panel_rect.size.x.is_finite() {
        panel_rect.size.x.max(0.0)
    } else {
        0.0
    };
    let height = if panel_rect.size.y.is_finite() {
        panel_rect.size.y.max(0.0)
    } else {
        0.0
    };
    match edge {
        SlideEdge::FromTop => Rect::new(ox - bleed, oy, width + bleed * 2.0, height + bleed),
        SlideEdge::FromBottom => {
            Rect::new(ox - bleed, oy - bleed, width + bleed * 2.0, height + bleed)
        }
    }
}

/// 纯数据双向弹层滑出动画状态机（定长 `Copy`，零堆分配）。
///
/// 支持 `Entering | Settled | Exiting` 三态切换与中途无跳变反相（[`Self::reverse_to_exit`] /
/// [`Self::reverse_to_enter`]），仅负责时间轴步进与几何/透明度/阴影保护裁剪采样，
/// 不耦合布局、命中测试或渲染管线。
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct PopupSlideMotion {
    /// 滑出接入边方向。
    edge: SlideEdge,
    /// 绑定的动效分类（常规为 [`MotionCategory::Movement`]）。
    category: MotionCategory,
    /// 双向 Presence 生命周期阶段。
    phase: PresencePhase,
    /// 目标可见态（`true` 为展开呈现，`false` 为收起隐藏）。
    target_present: bool,
    /// 当前过渡起始归一化可见进度（反相时锁定为实时进度，保证零跳变）。
    from_progress: f32,
    /// 已推进的基准时间（秒，范围 `[0.0, duration]`）。
    elapsed: f32,
    /// 基准总时长（秒）。
    duration: f32,
    /// 缓动曲线令牌。
    easing: EasingToken,
    /// 入场语义令牌（默认 [`MotionToken::PopupSlideEnter`]）。
    enter_token: MotionToken,
    /// 退场语义令牌（默认 [`MotionToken::PopupSlideExit`]）。
    exit_token: MotionToken,
    /// 当前是否处于活跃过渡中；收敛后严格为 `false`。
    active: bool,
}

impl PopupSlideMotion {
    /// 以默认 [`MotionToken::PopupSlideEnter`]（150 ms / `Decelerate`）启动入场滑出动画。
    ///
    /// 显式接收 `category` 与 `policy`：若 `policy.should_snap_for(category, false)` 为 `true`，
    /// 则首帧即处于已收敛终态（`t = 1.0`、零位移、零裁剪、`is_active() == false`）。
    #[must_use]
    pub fn start(edge: SlideEdge, category: MotionCategory, policy: MotionPolicy) -> Self {
        Self::with_token(edge, MotionToken::PopupSlideEnter, category, policy)
    }

    /// 以默认 [`MotionToken::PopupSlideExit`]（120 ms / `Accelerate`）从可见终态启动退场动画。
    #[must_use]
    pub fn start_exit(edge: SlideEdge, category: MotionCategory, policy: MotionPolicy) -> Self {
        let mut motion = Self::settled(edge, true, category);
        let _ = motion.reverse_to_exit(category, policy);
        motion
    }

    /// 构造处于指定静息可见态的状态机（`present = true` 为 `1.0`，`false` 为 `0.0`）。
    #[must_use]
    pub fn settled(edge: SlideEdge, present: bool, category: MotionCategory) -> Self {
        let p = if present { 1.0 } else { 0.0 };
        Self {
            edge,
            category,
            phase: PresencePhase::Settled,
            target_present: present,
            from_progress: p,
            elapsed: 0.0,
            duration: 0.0,
            easing: if present {
                MotionToken::PopupSlideEnter.easing()
            } else {
                MotionToken::PopupSlideExit.easing()
            },
            enter_token: MotionToken::PopupSlideEnter,
            exit_token: MotionToken::PopupSlideExit,
            active: false,
        }
    }

    /// 使用指定语义 [`MotionToken`] 启动入场滑出动画，显式接收 `category` 与 `policy`。
    #[must_use]
    pub fn with_token(
        edge: SlideEdge,
        token: MotionToken,
        category: MotionCategory,
        policy: MotionPolicy,
    ) -> Self {
        let duration = token.duration().secs();
        let snap =
            policy.should_snap_for(category, false) || !duration.is_finite() || duration <= 0.0;
        let clean_duration = if duration.is_finite() && duration > 0.0 {
            duration
        } else {
            0.0
        };
        Self {
            edge,
            category,
            phase: if snap {
                PresencePhase::Settled
            } else {
                PresencePhase::Entering
            },
            target_present: true,
            from_progress: if snap { 1.0 } else { 0.0 },
            elapsed: if snap { clean_duration } else { 0.0 },
            duration: clean_duration,
            easing: token.easing(),
            enter_token: token,
            exit_token: MotionToken::PopupSlideExit,
            active: !snap,
        }
    }

    /// 从当前实时进度平滑反相至退场（[`PresencePhase::Exiting`]）。
    ///
    /// - 以 [`MotionToken::PopupSlideExit`]（120 ms / `Accelerate`）为基准，按剩余行程 `p` 等比缩放时长；
    /// - 反相瞬间可见进度精确保持连续（零跳变）；
    /// - 若策略要求瞬切或当前已隐藏，则立即落入 `Settled(false)` 并返回 `false`。
    pub fn reverse_to_exit(&mut self, category: MotionCategory, policy: MotionPolicy) -> bool {
        self.category = category;
        if policy.should_snap_for(category, false) {
            self.snap_to_hidden();
            return false;
        }
        if !self.target_present && !self.phase.is_entering() {
            return self.active;
        }

        let current = self.eased_progress();
        let base_duration = self.exit_token.duration().secs();
        let scaled_duration = if base_duration.is_finite() && base_duration > 0.0 {
            base_duration * current.clamp(0.0, 1.0)
        } else {
            0.0
        };
        if current <= f32::EPSILON || scaled_duration <= 0.0 {
            self.snap_to_hidden();
            return false;
        }

        self.phase = PresencePhase::Exiting;
        self.target_present = false;
        self.from_progress = current.clamp(0.0, 1.0);
        self.elapsed = 0.0;
        self.duration = scaled_duration;
        self.easing = self.exit_token.easing();
        self.active = true;
        true
    }

    /// 从当前实时进度平滑反相至入场（[`PresencePhase::Entering`]）。
    ///
    /// - 以 `enter_token`（默认 [`MotionToken::PopupSlideEnter`]，150 ms / `Decelerate`）为基准，
    ///   按剩余行程 `1.0 - p` 等比缩放时长；
    /// - 反相瞬间可见进度精确保持连续（零跳变）；
    /// - 若策略要求瞬切或当前已完全可见，则立即落入 `Settled(true)` 并返回 `false`。
    pub fn reverse_to_enter(&mut self, category: MotionCategory, policy: MotionPolicy) -> bool {
        self.category = category;
        if policy.should_snap_for(category, false) {
            self.snap_to_end();
            return false;
        }
        if self.target_present && !self.phase.is_exiting() {
            return self.active;
        }

        let current = self.eased_progress();
        let remaining = (1.0 - current).clamp(0.0, 1.0);
        let base_duration = self.enter_token.duration().secs();
        let scaled_duration = if base_duration.is_finite() && base_duration > 0.0 {
            base_duration * remaining
        } else {
            0.0
        };
        if remaining <= f32::EPSILON || scaled_duration <= 0.0 {
            self.snap_to_end();
            return false;
        }

        self.phase = PresencePhase::Entering;
        self.target_present = true;
        self.from_progress = current.clamp(0.0, 1.0);
        self.elapsed = 0.0;
        self.duration = scaled_duration;
        self.easing = self.enter_token.easing();
        self.active = true;
        true
    }

    /// 在显式 [`MotionCategory`] 与 [`MotionPolicy`] 约束下推进 `dt` 秒。
    ///
    /// 返回推进后动画是否仍处于活跃状态：
    /// - 仍在过渡中返回 `true`；
    /// - 到达终态（含策略触发 `should_snap_for` 瞬切）时精确吸附终态并停表，返回 `false`；
    /// - 已收敛状态下的后续调用恒返回 `false`，确保静息零唤醒。
    pub fn step(&mut self, dt: f32, category: MotionCategory, policy: MotionPolicy) -> bool {
        self.step_with_suppression(dt, category, policy, PresenceSuppressionReason::NONE)
            .keep_animating
    }

    /// 在显式 [`MotionCategory`]、[`MotionPolicy`] 与 [`PresenceSuppressionReason`] 下推进 `dt` 秒。
    pub fn step_with_suppression(
        &mut self,
        dt: f32,
        category: MotionCategory,
        policy: MotionPolicy,
        suppression: PresenceSuppressionReason,
    ) -> PresenceStepOutcome {
        self.category = category;
        let mut effective_suppression = suppression;
        if policy.should_snap_for(category, false) {
            effective_suppression |= PresenceSuppressionReason::POLICY_DISABLED;
        }
        if effective_suppression.should_snap_for_target(self.target_present) {
            let was_exiting = self.phase.is_exiting();
            self.snap_to_target();
            return PresenceStepOutcome {
                keep_animating: false,
                clear_ghost: effective_suppression.should_clear_ghost() || was_exiting,
                suppression: effective_suppression,
                phase: PresencePhase::Settled,
            };
        }

        if !self.active {
            return PresenceStepOutcome {
                keep_animating: false,
                clear_ghost: false,
                suppression: PresenceSuppressionReason::NONE,
                phase: PresencePhase::Settled,
            };
        }
        if !self.duration.is_finite() || self.duration <= 0.0 {
            let was_exiting = self.phase.is_exiting();
            self.snap_to_target();
            return PresenceStepOutcome {
                keep_animating: false,
                clear_ghost: was_exiting,
                suppression: PresenceSuppressionReason::NONE,
                phase: PresencePhase::Settled,
            };
        }

        let scaled_dt = policy.effective_dt_for(category, dt);
        if scaled_dt <= 0.0 {
            return PresenceStepOutcome {
                keep_animating: true,
                clear_ghost: false,
                suppression: PresenceSuppressionReason::NONE,
                phase: self.phase,
            };
        }

        self.elapsed = (self.elapsed + scaled_dt).min(self.duration);
        // 吸收 IEEE 754 浮点累计误差（例如 0.5x / 2.0x 速率或定长帧步累计导致的 1 ULP 偏差），
        // 确保收敛帧精确停表、不额外多出一帧幽灵帧。
        if self.elapsed >= self.duration || (self.duration - self.elapsed) <= self.duration * 1e-5 {
            let was_exiting = self.phase.is_exiting();
            self.snap_to_target();
            PresenceStepOutcome {
                keep_animating: false,
                clear_ghost: was_exiting,
                suppression: PresenceSuppressionReason::NONE,
                phase: PresencePhase::Settled,
            }
        } else {
            PresenceStepOutcome {
                keep_animating: true,
                clear_ghost: false,
                suppression: PresenceSuppressionReason::NONE,
                phase: self.phase,
            }
        }
    }

    /// 立即吸附至可见终态（`1.0`）并停止活跃状态。
    pub fn snap_to_end(&mut self) {
        self.target_present = true;
        self.from_progress = 1.0;
        self.elapsed = self.duration.max(0.0);
        self.phase = PresencePhase::Settled;
        self.active = false;
    }

    /// 立即吸附至隐藏终态（`0.0`）并停止活跃状态。
    pub fn snap_to_hidden(&mut self) {
        self.target_present = false;
        self.from_progress = 0.0;
        self.elapsed = self.duration.max(0.0);
        self.phase = PresencePhase::Settled;
        self.active = false;
    }

    fn snap_to_target(&mut self) {
        if self.target_present {
            self.snap_to_end();
        } else {
            self.snap_to_hidden();
        }
    }

    /// 更新接入边方向而不重置当前时间轴进度（用于面板打开期间位置翻转但不重播动画）。
    pub fn set_edge(&mut self, edge: SlideEdge) {
        self.edge = edge;
    }

    /// 当前原始线性时间进度 `t ∈ [0.0, 1.0]`；收敛后精确返回 `1.0`。
    #[must_use]
    pub fn linear_progress(&self) -> f32 {
        if !self.active || !self.duration.is_finite() || self.duration <= 0.0 {
            return 1.0;
        }
        (self.elapsed / self.duration).clamp(0.0, 1.0)
    }

    /// 经缓动曲线映射后的归一化可见进度（`[0.0, 1.0]`）。
    ///
    /// 入场收敛为 `1.0`，退场收敛为 `0.0`；反相瞬间与前帧值精确连续。
    #[must_use]
    pub fn eased_progress(&self) -> f32 {
        if !self.active {
            return if self.target_present { 1.0 } else { 0.0 };
        }
        let target = if self.target_present { 1.0 } else { 0.0 };
        let t = self.linear_progress();
        if t <= 0.0 {
            return self.from_progress;
        }
        if t >= 1.0 {
            return target;
        }
        let eased = self.easing.sample(t);
        (self.from_progress + (target - self.from_progress) * eased).clamp(0.0, 1.0)
    }

    /// 当前帧透明度（范围 `[0.0, 1.0]`）。
    #[must_use]
    pub fn opacity(&self) -> f32 {
        self.eased_progress()
    }

    /// 根据面板高度计算当前帧视觉平移偏移（dp）；入场收敛后精确返回 `Vec2::ZERO`。
    #[must_use]
    pub fn offset(&self, panel_height: f32) -> Vec2 {
        if !self.active && self.target_present {
            return Vec2::ZERO;
        }
        let distance = clamped_slide_distance(panel_height);
        let remaining = 1.0 - self.eased_progress();
        let dy = match self.edge {
            SlideEdge::FromTop => -distance * remaining,
            SlideEdge::FromBottom => distance * remaining,
        };
        // 避免产生 -0.0，保证终点比较与渲染矩阵洁净。
        let clean_dy = if dy == 0.0 { 0.0 } else { dy };
        Vec2::new(0.0, clean_dy)
    }

    /// 根据面板终态矩形返回当前帧的阴影保护裁剪框；收敛后返回 `None`。
    #[must_use]
    pub fn clip_rect(&self, panel_rect: Rect) -> Option<Rect> {
        if !self.active {
            return None;
        }
        Some(shadow_safe_clip_rect(panel_rect, self.edge))
    }

    /// 一次性采样当前帧的完整渲染参数（进度、位移、透明度与阴影保护裁剪框）。
    #[must_use]
    pub fn sample(&self, panel_rect: Rect) -> PopupSlideSample {
        if !self.active {
            let target = if self.target_present { 1.0 } else { 0.0 };
            let distance = clamped_slide_distance(panel_rect.height());
            let dy = if self.target_present {
                0.0
            } else {
                match self.edge {
                    SlideEdge::FromTop => -distance,
                    SlideEdge::FromBottom => distance,
                }
            };
            return PopupSlideSample {
                progress: target,
                offset: Vec2::new(0.0, if dy == 0.0 { 0.0 } else { dy }),
                opacity: target,
                clip_rect: None,
            };
        }
        let progress = self.eased_progress();
        let distance = clamped_slide_distance(panel_rect.height());
        let remaining = 1.0 - progress;
        let dy = match self.edge {
            SlideEdge::FromTop => -distance * remaining,
            SlideEdge::FromBottom => distance * remaining,
        };
        let clean_dy = if dy == 0.0 { 0.0 } else { dy };
        PopupSlideSample {
            progress,
            offset: Vec2::new(0.0, clean_dy),
            opacity: progress,
            clip_rect: Some(shadow_safe_clip_rect(panel_rect, self.edge)),
        }
    }

    /// 按显式双分类（位移与淡变）正交门控采样当前帧参数。
    #[must_use]
    pub fn sample_with_categories(
        &self,
        panel_rect: Rect,
        movement_category: MotionCategory,
        fade_category: MotionCategory,
        policy: MotionPolicy,
    ) -> PopupSlideSample {
        let base = self.sample(panel_rect);
        let target = if self.target_present { 1.0 } else { 0.0 };
        let movement_enabled = !policy.should_snap_for(movement_category, false);
        let fade_enabled = !policy.should_snap_for(fade_category, false);
        let distance = clamped_slide_distance(panel_rect.height());
        let target_offset_y = if self.target_present {
            0.0
        } else {
            match self.edge {
                SlideEdge::FromTop => -distance,
                SlideEdge::FromBottom => distance,
            }
        };
        PopupSlideSample {
            progress: base.progress,
            offset: if movement_enabled {
                base.offset
            } else {
                Vec2::new(
                    0.0,
                    if target_offset_y == 0.0 {
                        0.0
                    } else {
                        target_offset_y
                    },
                )
            },
            opacity: if fade_enabled { base.opacity } else { target },
            clip_rect: if movement_enabled {
                base.clip_rect
            } else {
                None
            },
        }
    }

    /// 当前是否仍在活跃滑出动画中。
    #[must_use]
    pub const fn is_active(&self) -> bool {
        self.active
    }

    /// 当前是否已收敛至终态。
    #[must_use]
    pub const fn is_settled(&self) -> bool {
        !self.active
    }

    /// 当前双向 Presence 生命周期阶段。
    #[must_use]
    pub const fn phase(&self) -> PresencePhase {
        self.phase
    }

    /// 当前目标是否为可见态。
    #[must_use]
    pub const fn target_present(&self) -> bool {
        self.target_present
    }

    /// 当前滑出接入边方向。
    #[must_use]
    pub const fn edge(&self) -> SlideEdge {
        self.edge
    }

    /// 当前绑定的动效分类。
    #[must_use]
    pub const fn category(&self) -> MotionCategory {
        self.category
    }

    /// 基准总时长（秒）。
    #[must_use]
    pub const fn duration_secs(&self) -> f32 {
        self.duration
    }

    /// 缓动曲线令牌。
    #[must_use]
    pub const fn easing(&self) -> EasingToken {
        self.easing
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tokens::{CategoryMotionPolicy, DurationToken};

    #[test]
    fn from_top_samples_t0_mid_and_settled_correctly() {
        let policy = MotionPolicy::normal();
        let panel_rect = Rect::new(100.0, 200.0, 240.0, 180.0);
        let mut motion =
            PopupSlideMotion::start(SlideEdge::FromTop, MotionCategory::Movement, policy);

        assert!(motion.is_active());
        assert!(!motion.is_settled());
        assert_eq!(motion.duration_secs(), DurationToken::PopupSlide.secs());
        assert_eq!(motion.easing(), EasingToken::Decelerate);

        // t = 0.0：满额向上偏移 -12dp、透明度 0.0、带顶边紧贴 + 三边 +32dp 阴影保护裁剪。
        let s0 = motion.sample(panel_rect);
        assert_eq!(s0.progress, 0.0);
        assert_eq!(s0.opacity, 0.0);
        assert_eq!(s0.offset, Vec2::new(0.0, -12.0));
        assert_eq!(s0.clip_rect, Some(Rect::new(68.0, 200.0, 304.0, 212.0)));

        // t = 0.5（75ms）：减速曲线进度严格高于线性 0.5，位移介于 (-12, 0)，裁剪框维持不变。
        assert!(motion.step(0.075, MotionCategory::Movement, policy));
        assert!(motion.is_active());
        let s_mid = motion.sample(panel_rect);
        let expected_eased = EasingToken::Decelerate.sample(0.5);
        assert!((motion.linear_progress() - 0.5).abs() < 1e-5);
        assert!((s_mid.progress - expected_eased).abs() < 1e-5);
        assert!(s_mid.progress > 0.5 && s_mid.progress < 1.0);
        assert!((s_mid.opacity - expected_eased).abs() < 1e-5);
        assert!(s_mid.offset.y > -12.0 && s_mid.offset.y < 0.0);
        assert!((s_mid.offset.y - (-12.0 * (1.0 - expected_eased))).abs() < 1e-4);
        assert_eq!(s_mid.clip_rect, Some(Rect::new(68.0, 200.0, 304.0, 212.0)));

        // t = 1.0（再推进 75ms，累计 150ms）：精确收敛并停表，零位移、满透明度、取消裁剪。
        assert!(!motion.step(0.075, MotionCategory::Movement, policy));
        assert!(!motion.is_active());
        assert!(motion.is_settled());
        let s1 = motion.sample(panel_rect);
        assert_eq!(s1.progress, 1.0);
        assert_eq!(s1.opacity, 1.0);
        assert_eq!(s1.offset, Vec2::ZERO);
        assert_eq!(s1.clip_rect, None);

        // 停表后继续 step 恒返回 false，零唤醒。
        assert!(!motion.step(0.016, MotionCategory::Movement, policy));
    }

    #[test]
    fn from_bottom_mirrors_offset_and_anchors_bottom_clip_edge() {
        let policy = MotionPolicy::normal();
        let panel_rect = Rect::new(50.0, 120.0, 200.0, 100.0);
        let mut motion =
            PopupSlideMotion::start(SlideEdge::FromBottom, MotionCategory::Movement, policy);

        // t = 0.0：向下偏移 +12dp；底边紧贴 y = 220.0，左/右/顶三边各外扩 32dp。
        let s0 = motion.sample(panel_rect);
        assert_eq!(s0.offset, Vec2::new(0.0, 12.0));
        assert_eq!(s0.opacity, 0.0);
        let clip = s0.clip_rect.expect("active motion must produce clip rect");
        assert_eq!(clip, Rect::new(18.0, 88.0, 264.0, 132.0));
        assert_eq!(clip.max().y, panel_rect.max().y);
        assert_eq!(clip.origin.y, panel_rect.origin.y - 32.0);
        assert_eq!(clip.origin.x, panel_rect.origin.x - 32.0);
        assert_eq!(clip.max().x, panel_rect.max().x + 32.0);

        // 中间帧位移严格在 (0, 12) 区间。
        assert!(motion.step(0.075, MotionCategory::Movement, policy));
        let s_mid = motion.sample(panel_rect);
        assert!(s_mid.offset.y > 0.0 && s_mid.offset.y < 12.0);
        assert_eq!(s_mid.clip_rect, Some(clip));

        // 收敛后清零并取消裁剪。
        assert!(!motion.step(0.075, MotionCategory::Movement, policy));
        let s1 = motion.sample(panel_rect);
        assert_eq!(s1.offset, Vec2::ZERO);
        assert_eq!(s1.opacity, 1.0);
        assert_eq!(s1.clip_rect, None);
    }

    #[test]
    fn small_panel_height_clamps_slide_distance_to_quarter_height() {
        assert_eq!(clamped_slide_distance(200.0), 12.0);
        assert_eq!(clamped_slide_distance(48.0), 12.0);
        assert_eq!(clamped_slide_distance(32.0), 8.0);
        assert_eq!(clamped_slide_distance(20.0), 5.0);
        assert_eq!(clamped_slide_distance(0.0), 0.0);
        assert_eq!(clamped_slide_distance(-16.0), 0.0);
        assert_eq!(clamped_slide_distance(f32::NAN), 0.0);
        assert_eq!(clamped_slide_distance(f32::INFINITY), 0.0);

        let policy = MotionPolicy::normal();
        let small_rect = Rect::new(10.0, 20.0, 120.0, 24.0);

        let top = PopupSlideMotion::start(SlideEdge::FromTop, MotionCategory::Movement, policy);
        assert_eq!(top.sample(small_rect).offset, Vec2::new(0.0, -6.0));

        let bottom =
            PopupSlideMotion::start(SlideEdge::FromBottom, MotionCategory::Movement, policy);
        assert_eq!(bottom.sample(small_rect).offset, Vec2::new(0.0, 6.0));
    }

    #[test]
    fn motion_policy_snap_rules_collapse_to_settled_on_first_frame() {
        let panel_rect = Rect::new(40.0, 60.0, 180.0, 140.0);

        // 1. 全局动画总开关关闭 -> 首帧即 t = 1.0、零位移、零裁剪。
        let disabled = MotionPolicy::disabled();
        let m_disabled =
            PopupSlideMotion::start(SlideEdge::FromTop, MotionCategory::Movement, disabled);
        assert!(!m_disabled.is_active());
        assert!(m_disabled.is_settled());
        let s_disabled = m_disabled.sample(panel_rect);
        assert_eq!(s_disabled.progress, 1.0);
        assert_eq!(s_disabled.offset, Vec2::ZERO);
        assert_eq!(s_disabled.opacity, 1.0);
        assert_eq!(s_disabled.clip_rect, None);

        // 2. reduced_motion == true -> 首帧即 t = 1.0 瞬切。
        let reduced = MotionPolicy::reduced();
        let m_reduced =
            PopupSlideMotion::start(SlideEdge::FromBottom, MotionCategory::Movement, reduced);
        assert!(!m_reduced.is_active());
        assert_eq!(m_reduced.sample(panel_rect), s_disabled);

        // 3. 仅 Movement 分类关闭 -> 首帧即 t = 1.0 瞬切。
        let no_movement = MotionPolicy::normal().with_category(
            MotionCategory::Movement,
            CategoryMotionPolicy::new(false, 1.0),
        );
        let m_no_move =
            PopupSlideMotion::start(SlideEdge::FromTop, MotionCategory::Movement, no_movement);
        assert!(!m_no_move.is_active());
        assert_eq!(m_no_move.sample(panel_rect), s_disabled);

        // 4. 仅 SurfaceFade 分类关闭但 Movement 开启 -> 正常执行 150ms 滑出动画。
        let no_fade = MotionPolicy::normal().with_category(
            MotionCategory::SurfaceFade,
            CategoryMotionPolicy::new(false, 1.0),
        );
        let mut m_move =
            PopupSlideMotion::start(SlideEdge::FromTop, MotionCategory::Movement, no_fade);
        assert!(m_move.is_active());
        assert_eq!(m_move.sample(panel_rect).offset, Vec2::new(0.0, -12.0));
        assert!(m_move.step(0.075, MotionCategory::Movement, no_fade));
        assert!(!m_move.step(0.075, MotionCategory::Movement, no_fade));
        assert!(m_move.is_settled());

        // 5. 运行中途策略切为 reduced_motion -> 一步瞬切并停表。
        let mut mid_snap = PopupSlideMotion::start(
            SlideEdge::FromTop,
            MotionCategory::Movement,
            MotionPolicy::normal(),
        );
        assert!(mid_snap.step(0.05, MotionCategory::Movement, MotionPolicy::normal()));
        assert!(!mid_snap.step(0.016, MotionCategory::Movement, MotionPolicy::reduced()));
        assert!(mid_snap.is_settled());
        assert_eq!(mid_snap.sample(panel_rect), s_disabled);
    }

    #[test]
    fn speed_scale_half_and_double_adjust_convergence_duration() {
        // 0.5x 半速：150ms 基准时长需 300ms 收敛。
        let half_speed = MotionPolicy::new(false, 0.5);
        let mut slow =
            PopupSlideMotion::start(SlideEdge::FromTop, MotionCategory::Movement, half_speed);
        assert!(slow.step(0.15, MotionCategory::Movement, half_speed));
        assert!((slow.linear_progress() - 0.5).abs() < 1e-5);
        assert!(slow.is_active());
        assert!(!slow.step(0.15, MotionCategory::Movement, half_speed));
        assert!(slow.is_settled());
        assert_eq!(slow.linear_progress(), 1.0);

        // 2.0x 倍速：150ms 基准时长仅需 75ms 收敛。
        let double_speed = MotionPolicy::new(false, 2.0);
        let mut fast = PopupSlideMotion::start(
            SlideEdge::FromBottom,
            MotionCategory::Movement,
            double_speed,
        );
        assert!(fast.step(0.0375, MotionCategory::Movement, double_speed));
        assert!((fast.linear_progress() - 0.5).abs() < 1e-5);
        assert!(fast.is_active());
        assert!(!fast.step(0.0375, MotionCategory::Movement, double_speed));
        assert!(fast.is_settled());
        assert_eq!(fast.linear_progress(), 1.0);
    }

    #[test]
    fn non_positive_or_non_finite_dt_does_not_advance_or_corrupt_state() {
        let policy = MotionPolicy::normal();
        let mut motion =
            PopupSlideMotion::start(SlideEdge::FromTop, MotionCategory::Movement, policy);
        assert!(motion.step(0.0, MotionCategory::Movement, policy));
        assert!(motion.step(-0.05, MotionCategory::Movement, policy));
        assert!(motion.step(f32::NAN, MotionCategory::Movement, policy));
        assert_eq!(motion.linear_progress(), 0.0);
        assert!(motion.is_active());
    }

    #[test]
    fn exit_uses_popup_slide_exit_token_and_reaches_hidden_settled_state() {
        let policy = MotionPolicy::normal();
        let panel_rect = Rect::new(100.0, 200.0, 240.0, 180.0);
        let mut motion =
            PopupSlideMotion::start_exit(SlideEdge::FromTop, MotionCategory::Movement, policy);

        assert!(motion.is_active());
        assert_eq!(motion.phase(), PresencePhase::Exiting);
        assert!(!motion.target_present());
        assert_eq!(
            motion.duration_secs(),
            MotionToken::PopupSlideExit.duration().secs()
        );
        assert_eq!(motion.easing(), EasingToken::Accelerate);

        let s0 = motion.sample(panel_rect);
        assert_eq!(s0.progress, 1.0);
        assert_eq!(s0.opacity, 1.0);
        assert_eq!(s0.offset, Vec2::ZERO);
        assert!(s0.clip_rect.is_some());

        assert!(motion.step(0.06, MotionCategory::Movement, policy));
        let s_mid = motion.sample(panel_rect);
        assert!(s_mid.progress > 0.0 && s_mid.progress < 1.0);
        assert!(s_mid.offset.y < 0.0 && s_mid.offset.y > -12.0);

        let outcome = motion.step_with_suppression(
            0.06,
            MotionCategory::Movement,
            policy,
            PresenceSuppressionReason::NONE,
        );
        assert!(!outcome.keep_animating);
        assert!(outcome.clear_ghost);
        assert_eq!(outcome.phase, PresencePhase::Settled);
        let s1 = motion.sample(panel_rect);
        assert_eq!(s1.progress, 0.0);
        assert_eq!(s1.opacity, 0.0);
        assert_eq!(s1.offset, Vec2::new(0.0, -12.0));
        assert_eq!(s1.clip_rect, None);
    }

    #[test]
    fn mid_flight_reverse_to_exit_and_reenter_has_zero_jump() {
        let policy = MotionPolicy::normal();
        let panel_rect = Rect::new(20.0, 40.0, 160.0, 120.0);
        let mut motion =
            PopupSlideMotion::start(SlideEdge::FromBottom, MotionCategory::Movement, policy);

        assert!(motion.step(0.03, MotionCategory::Movement, policy));
        let before_exit = motion.sample(panel_rect).progress;
        assert!(motion.reverse_to_exit(MotionCategory::Movement, policy));
        assert_eq!(motion.phase(), PresencePhase::Exiting);
        let after_exit = motion.sample(panel_rect).progress;
        assert!((before_exit - after_exit).abs() < 1e-6);

        assert!(motion.step(0.02, MotionCategory::Movement, policy));
        let before_reenter = motion.sample(panel_rect).progress;
        assert!(motion.reverse_to_enter(MotionCategory::Movement, policy));
        assert_eq!(motion.phase(), PresencePhase::Entering);
        let after_reenter = motion.sample(panel_rect).progress;
        assert!((before_reenter - after_reenter).abs() < 1e-6);

        assert!(!motion.step(0.3, MotionCategory::Movement, policy));
        assert_eq!(motion.phase(), PresencePhase::Settled);
        assert!(motion.target_present());
        assert_eq!(motion.sample(panel_rect).progress, 1.0);
    }

    #[test]
    fn suppression_and_orthogonal_category_sampling() {
        let panel_rect = Rect::new(0.0, 0.0, 180.0, 120.0);
        let mut motion = PopupSlideMotion::start(
            SlideEdge::FromTop,
            MotionCategory::Movement,
            MotionPolicy::normal(),
        );
        let outcome = motion.step_with_suppression(
            0.016,
            MotionCategory::Movement,
            MotionPolicy::normal(),
            PresenceSuppressionReason::RESIZE,
        );
        assert!(!outcome.keep_animating);
        assert!(outcome.clear_ghost);
        assert_eq!(outcome.phase, PresencePhase::Settled);
        assert_eq!(outcome.suppression, PresenceSuppressionReason::RESIZE);

        // 仅关闭 SurfaceFade：位移与裁剪仍保留过渡，透明度瞬切至目标态 1.0。
        let no_fade = MotionPolicy::normal().with_category(
            MotionCategory::SurfaceFade,
            CategoryMotionPolicy::new(false, 1.0),
        );
        let active = PopupSlideMotion::start(SlideEdge::FromTop, MotionCategory::Movement, no_fade);
        let sample = active.sample_with_categories(
            panel_rect,
            MotionCategory::Movement,
            MotionCategory::SurfaceFade,
            no_fade,
        );
        assert_eq!(sample.offset, Vec2::new(0.0, -12.0));
        assert!(sample.clip_rect.is_some());
        assert_eq!(sample.opacity, 1.0);
    }

    #[test]
    fn shadow_safe_clip_rect_sanitizes_non_finite_panel_geometry() {
        let bad = Rect::new(f32::NAN, f32::INFINITY, f32::INFINITY, f32::NEG_INFINITY);
        let clip = shadow_safe_clip_rect(bad, SlideEdge::FromTop);
        assert!(clip.origin.x.is_finite());
        assert!(clip.origin.y.is_finite());
        assert!(clip.size.x.is_finite());
        assert!(clip.size.y.is_finite());
        assert_eq!(
            clip,
            Rect::new(
                -POPUP_SLIDE_SHADOW_BLEED_DP,
                0.0,
                POPUP_SLIDE_SHADOW_BLEED_DP * 2.0,
                POPUP_SLIDE_SHADOW_BLEED_DP,
            )
        );
    }
}
