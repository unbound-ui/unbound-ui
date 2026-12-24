//! 弹簧物理、缓动函数与响应式帧调度。
//!
//! 动画通道刻意**独立于布局**：弹簧驱动的是 `GpuTransform`，
//! 而非 Taffy 样式。因此卡片可以在 120 Hz 下流畅移动，而布局引擎完全无需重算。
//!
//!
//! 实际体验中，两个细节决定了弹簧动画的手感：
//!
//! * **子步进（Substepping）。** 一次 100 ms 的卡顿若用单步欧拉积分会注入能量，
//!   导致弹簧发散爆炸。因此每帧步进都会切分为不超过 [`MAX_SUBSTEP`] 秒的子步，
//!   从而保证积分器在任意帧耗时下都保持稳定。
//!
//! * **收敛判定（Settling）。** 当位移与速度均低于感知阈值时即判定弹簧静止，
//!   而非等待数学意义上的绝对收敛。这使调度器能够将 CPU/GPU 占用降至 0%。
//!

#![forbid(unsafe_op_in_unsafe_fn)]

use unbound_math::Vec2;

pub mod collapsible_pane;
pub mod icon_motion;
pub mod layout_transition;
pub mod popup_slide;
pub mod presence;
pub mod tokens;

pub use collapsible_pane::{CollapsiblePaneAnimator, CollapsiblePaneTransition};
pub use icon_motion::{
    ASYMMETRIC_ENVELOPE_PEAK, AmbientLoopKind, COOLDOWN_LONG_MS, COOLDOWN_STANDARD_MS,
    CooldownToken, DWELL_SHORT_MS, DWELL_STANDARD_MS, DwellToken, ENTER_DELAY_INTENT_MS,
    ENTER_DELAY_MICRO_MS, EnterDelayToken, FlipAxis, IconHoverBudgetManager, IconMotionEvent,
    IconMotionLimits, IconMotionOverride, IconMotionPhase, IconMotionProfile, IconMotionSample,
    IconMotionSlot, IconMotionSlotKey, IconMotionSpec, IconMotionState, IconMotionStepOutcome,
    IconMotionTier, IconSpringProfile, InterruptPolicy, LoopCapToken, MAX_CONCURRENT_HOVER_ICONS,
    MAX_HOVER_LOOP_CYCLES, MAX_HOVER_LOOP_SECS, MorphTrigger, NudgeDirection, OneShotTrigger,
    RotationDirection, RotationExemption, SemanticIconMotion, TriggerPriority,
    asymmetric_one_shot_envelope, effective_exit_duration,
};
pub use layout_transition::{
    ENTER_INITIAL_SCALE, EXIT_TARGET_SCALE, ExitingLayoutItem, LayoutEnterHint, LayoutItemSnapshot,
    LayoutItemTransform, LayoutTransitionAxis, LayoutTransitionKind, LayoutTransitionOptions,
    LayoutTransitionState, LayoutTransitionStepResult, MAX_ANIMATED_ITEMS, MAX_STAGGER_SECS,
    OFFSCREEN_SLIDE_DISTANCE_DP,
};
pub use popup_slide::{
    POPUP_SLIDE_BASE_OFFSET_DP, POPUP_SLIDE_MAX_HEIGHT_RATIO, POPUP_SLIDE_SHADOW_BLEED_DP,
    PopupSlideMotion, PopupSlideSample, SlideEdge, clamped_slide_distance, shadow_safe_clip_rect,
};
pub use presence::{
    GhostPolicy, PresenceMotion, PresenceMotionOptions, PresencePhase, PresenceSample,
    PresenceStepOutcome, PresenceSuppressionReason, satisfies_no_double_image,
};
pub use tokens::{
    CategoryMotionPolicy, DurationToken, EasingToken, LoopCycleToken, MAX_SPEED_SCALE,
    MIN_SPEED_SCALE, MotionCategory, MotionPolicy, MotionToken, Tween,
};

/// 最大积分时间步长；4 ms 可确保半隐式欧拉法即使面对高刚度弹簧也保持稳定。
///
pub const MAX_SUBSTEP: f32 = 0.004;

/// 一维阻尼谐振子。
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct Spring {
    pub stiffness: f32,
    pub damping: f32,
    pub mass: f32,
    pub value: f32,
    pub target: f32,
    pub velocity: f32,
    /// 判定弹簧已静止的位移阈值。
    pub rest_threshold: f32,
    /// 判定弹簧已静止的速度阈值。
    pub rest_velocity: f32,
}

impl Default for Spring {
    fn default() -> Self {
        Self {
            stiffness: 320.0,
            damping: 32.0,
            mass: 1.0,
            value: 0.0,
            target: 0.0,
            velocity: 0.0,
            rest_threshold: 0.001,
            rest_velocity: 0.001,
        }
    }
}

/// 预设弹簧手感参数，针对 UI 动效调优而非追求物理精确。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum SpringPreset {
    /// 轻快且略带回弹：按钮、开关。
    Snappy,
    /// 平滑无过冲：面板、抽屉。
    Gentle,
    /// 沉稳且缓慢：大画布。
    Heavy,
    /// 接近临界阻尼：进度条。
    Precise,
}

impl SpringPreset {
    #[must_use]
    pub const fn config(self) -> (f32, f32) {
        // (刚度, 阻尼)
        match self {
            Self::Snappy => (520.0, 26.0),
            Self::Gentle => (220.0, 30.0),
            Self::Heavy => (120.0, 26.0),
            Self::Precise => (400.0, 40.0),
        }
    }

    #[must_use]
    pub fn spring(self, initial: f32) -> Spring {
        let (stiffness, damping) = self.config();
        Spring {
            stiffness,
            damping,
            value: initial,
            target: initial,
            ..Default::default()
        }
    }
}

impl Spring {
    #[must_use]
    pub fn new(preset: SpringPreset, initial: f32) -> Self {
        preset.spring(initial)
    }

    /// 临界阻尼弹簧：无过冲地到达目标。
    #[must_use]
    pub fn critically_damped(stiffness: f32, initial: f32) -> Self {
        let clean_stiffness = if stiffness.is_finite() && stiffness > 0.0 {
            stiffness
        } else {
            0.0
        };
        Self {
            stiffness: clean_stiffness,
            // 单位质量的临界阻尼：c = 2·sqrt(k)。
            damping: 2.0 * clean_stiffness.sqrt(),
            value: initial,
            target: initial,
            ..Default::default()
        }
    }

    pub fn set_target(&mut self, target: f32) {
        self.target = target;
    }

    /// 立即跳转到位（用于初始布局，无动画）。
    pub fn snap_to(&mut self, value: f32) {
        self.value = value;
        self.target = value;
        self.velocity = 0.0;
    }

    #[inline]
    fn has_valid_physics(&self) -> bool {
        self.stiffness.is_finite()
            && self.stiffness > 0.0
            && self.damping.is_finite()
            && self.damping >= 0.0
            && self.mass.is_finite()
            && self.mass > 0.0
    }

    #[inline]
    fn sanitized_rest_threshold(&self) -> f32 {
        if self.rest_threshold.is_finite() {
            self.rest_threshold.max(0.0)
        } else {
            0.0
        }
    }

    #[inline]
    fn sanitized_rest_velocity(&self) -> f32 {
        if self.rest_velocity.is_finite() {
            self.rest_velocity.max(0.0)
        } else {
            0.0
        }
    }

    #[must_use]
    pub fn is_settled(&self) -> bool {
        // 非有限状态或非法物理参数（非正刚度/质量、负阻尼）永远无法可靠收敛，
        // 若返回 false 会导致帧调度器永不休眠。损坏的弹簧直接视为已静止。
        if !self.value.is_finite()
            || !self.target.is_finite()
            || !self.velocity.is_finite()
            || !self.has_valid_physics()
        {
            return true;
        }
        (self.target - self.value).abs() <= self.sanitized_rest_threshold()
            && self.velocity.abs() <= self.sanitized_rest_velocity()
    }

    /// 内部裸积分原语：推进 `dt` 秒。若仍在运动则返回 `true`。
    pub(crate) fn step(&mut self, dt: f32) -> bool {
        // 非有限目标（如布局输出的 NaN 或调用方除零）会永久污染状态：
        // `is_settled` 中的比较对 NaN 均为 false，导致弹簧永不收敛、
        // 动画器永不移除它、帧调度器无限空转。此处直接将异常弹簧归零静止。
        if !self.target.is_finite() {
            self.value = 0.0;
            self.target = 0.0;
            self.velocity = 0.0;
            return false;
        }
        if !self.value.is_finite() || !self.velocity.is_finite() || !self.has_valid_physics() {
            self.value = self.target;
            self.velocity = 0.0;
            return false;
        }
        if !dt.is_finite() || dt <= 0.0 {
            return !self.is_settled();
        }
        let prev_value = self.value;
        let mut val = f64::from(self.value);
        let mut vel = f64::from(self.velocity);
        let target = f64::from(self.target);
        let stiffness = f64::from(self.stiffness);
        let damping = f64::from(self.damping);
        let inv_mass = 1.0 / f64::from(self.mass.max(1e-3));
        let mut remaining = f64::from(dt.min(0.25));
        while remaining > 0.0 {
            let h = remaining.min(f64::from(MAX_SUBSTEP));
            // 半隐式欧拉法：先积分速度，再用*新*速度积分位置。以 f64 子步积分避免大坐标下 f32 ULP 舍入吞噬步进。
            let force = -stiffness * (val - target) - damping * vel;
            let accel = force * inv_mass;
            vel += accel * h;
            val += vel * h;
            if !val.is_finite() || !vel.is_finite() {
                break;
            }
            remaining -= h;
        }
        self.value = val as f32;
        self.velocity = vel as f32;
        if !self.value.is_finite() || !self.velocity.is_finite() {
            // 积分发散（如刚度过大或数值溢出）。直接静止，避免在损坏状态上空转。
            self.value = self.target;
            self.velocity = 0.0;
            return false;
        }
        let stalled_within_threshold = (self.target - self.value).abs()
            <= self.sanitized_rest_threshold()
            && self.value == prev_value;
        if self.is_settled() || stalled_within_threshold {
            // 吸附消除残余误差，使最后一帧与静止状态像素完全一致，并防止大坐标下 f32 ULP 下溢导致永不休眠。
            self.value = self.target;
            self.velocity = 0.0;
            false
        } else {
            true
        }
    }

    /// 在四分类 [`MotionPolicy`] 约束下按指定 [`MotionCategory`] 推进 `dt` 秒。
    ///
    /// 当 `policy.should_snap_for(category, false)` 为 `true` 时立即瞬切至终态并返回 `false`；
    /// 否则按 `policy.effective_dt_for(category, dt)` 进行 `f64` 子步积分以保持轨迹与临界阻尼过冲不变。
    pub fn step_with_category(
        &mut self,
        dt: f32,
        policy: MotionPolicy,
        category: MotionCategory,
    ) -> bool {
        if !self.target.is_finite() {
            self.value = 0.0;
            self.target = 0.0;
            self.velocity = 0.0;
            return false;
        }
        if policy.should_snap_for(category, false) {
            self.value = self.target;
            self.velocity = 0.0;
            return false;
        }
        self.step(policy.effective_dt_for(category, dt))
    }

    /// 以非缩放时间步 `unscaled_dt` 推进弹簧（忽略游戏暂停 `time_scale = 0` 或慢动作缩放）。
    ///
    /// 适用于暂停菜单、HUD 覆盖层与系统提示等在游戏时间暂停时仍须流畅过渡的弹簧。
    pub fn step_unscaled(&mut self, unscaled_dt: f32) -> bool {
        self.step(unscaled_dt)
    }

    /// 在 [`MotionPolicy`] 可访问性约束下，以显式非缩放时间步 `unscaled_dt` 推进弹簧。
    pub fn step_unscaled_with_category(
        &mut self,
        unscaled_dt: f32,
        policy: MotionPolicy,
        category: MotionCategory,
    ) -> bool {
        self.step_with_category(unscaled_dt, policy, category)
    }

    /// 上一步的过冲量（占总行程的比例）。供测试验证预设确实为临界阻尼。
    ///
    #[must_use]
    pub fn overshoot(&self, from: f32) -> f32 {
        if !from.is_finite() || !self.value.is_finite() || !self.target.is_finite() {
            return 0.0;
        }
        let travel = self.target - from;
        if travel.abs() < 1e-6 {
            return 0.0;
        }
        ((self.value - self.target) / travel).abs()
    }
}

/// 二维弹簧，用于驱动变换平移。
#[derive(Copy, Clone, Debug, Default, PartialEq)]
pub struct Spring2 {
    pub x: Spring,
    pub y: Spring,
}

impl Spring2 {
    #[must_use]
    pub fn new(preset: SpringPreset, initial: Vec2) -> Self {
        Self {
            x: Spring::new(preset, initial.x),
            y: Spring::new(preset, initial.y),
        }
    }

    pub fn set_target(&mut self, target: Vec2) {
        self.x.set_target(target.x);
        self.y.set_target(target.y);
    }

    pub fn snap_to(&mut self, value: Vec2) {
        self.x.snap_to(value.x);
        self.y.snap_to(value.y);
    }

    #[must_use]
    pub fn value(&self) -> Vec2 {
        Vec2::new(self.x.value, self.y.value)
    }

    #[must_use]
    pub fn velocity(&self) -> Vec2 {
        Vec2::new(self.x.velocity, self.y.velocity)
    }

    /// 内部裸积分原语：推进双轴；任一轴仍在运动则返回 `true`。
    #[cfg(test)]
    pub(crate) fn step(&mut self, dt: f32) -> bool {
        let a = self.x.step(dt);
        let b = self.y.step(dt);
        a || b
    }

    /// 在四分类 [`MotionPolicy`] 约束下按指定 [`MotionCategory`] 推进双轴；任一轴仍在运动则返回 `true`。
    pub fn step_with_category(
        &mut self,
        dt: f32,
        policy: MotionPolicy,
        category: MotionCategory,
    ) -> bool {
        let a = self.x.step_with_category(dt, policy, category);
        let b = self.y.step_with_category(dt, policy, category);
        a || b
    }

    /// 以非缩放时间步 `unscaled_dt` 推进双轴弹簧（不受游戏暂停或慢动作影响）。
    pub fn step_unscaled(&mut self, unscaled_dt: f32) -> bool {
        let a = self.x.step_unscaled(unscaled_dt);
        let b = self.y.step_unscaled(unscaled_dt);
        a || b
    }

    /// 在 [`MotionPolicy`] 约束下，以非缩放时间步 `unscaled_dt` 推进双轴弹簧。
    pub fn step_unscaled_with_category(
        &mut self,
        unscaled_dt: f32,
        policy: MotionPolicy,
        category: MotionCategory,
    ) -> bool {
        let a = self
            .x
            .step_unscaled_with_category(unscaled_dt, policy, category);
        let b = self
            .y
            .step_unscaled_with_category(unscaled_dt, policy, category);
        a || b
    }

    #[must_use]
    pub fn is_settled(&self) -> bool {
        self.x.is_settled() && self.y.is_settled()
    }
}

/// 用于一次性过渡的三次贝塞尔缓动（如主题渐变、向导步骤）。
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct CubicBezier {
    pub x1: f32,
    pub y1: f32,
    pub x2: f32,
    pub y2: f32,
}

impl CubicBezier {
    pub const EASE: Self = Self {
        x1: 0.25,
        y1: 0.1,
        x2: 0.25,
        y2: 1.0,
    };
    pub const EASE_OUT: Self = Self {
        x1: 0.0,
        y1: 0.0,
        x2: 0.58,
        y2: 1.0,
    };
    pub const LINEAR: Self = Self {
        x1: 0.0,
        y1: 0.0,
        x2: 1.0,
        y2: 1.0,
    };

    #[must_use]
    pub fn sample(&self, t: f32) -> f32 {
        if !t.is_finite() || t <= 0.0 {
            return 0.0;
        }
        if t >= 1.0 {
            return 1.0;
        }
        // 非有限控制点或纯线性曲线直接返回归一化时间 u，避免 NaN 污染与无效迭代。
        if !self.x1.is_finite()
            || !self.y1.is_finite()
            || !self.x2.is_finite()
            || !self.y2.is_finite()
            || (self.x1 == self.y1 && self.x2 == self.y2)
        {
            return t;
        }
        // 对 x(t) = u 执行牛顿迭代，随后求值 y(t)。满足精度即早退，上限 8 次迭代。
        let mut guess = t;
        for _ in 0..8 {
            let x = Self::bezier(guess, self.x1, self.x2) - t;
            if x.abs() < 1e-6 {
                break;
            }
            let dx = Self::bezier_derivative(guess, self.x1, self.x2);
            if dx.abs() < 1e-6 {
                break;
            }
            guess = (guess - x / dx).clamp(0.0, 1.0);
        }
        let y = Self::bezier(guess, self.y1, self.y2);
        if y.is_finite() { y } else { t }
    }

    fn bezier(t: f32, p1: f32, p2: f32) -> f32 {
        let mt = 1.0 - t;
        3.0 * mt * mt * t * p1 + 3.0 * mt * t * t * p2 + t * t * t
    }

    fn bezier_derivative(t: f32, p1: f32, p2: f32) -> f32 {
        let mt = 1.0 - t;
        3.0 * mt * mt * p1 + 6.0 * mt * t * (p2 - p1) + 3.0 * t * t * (1.0 - p2)
    }
}

/// 动画时钟源类型：区分跟随游戏缩放时间与独立非缩放真实时间。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum AnimClockKind {
    /// 跟随缩放时间步 `scaled_dt`（随游戏暂停 `time_scale = 0` 或慢动作同步冻结/减速）。
    #[default]
    Scaled,
    /// 跟随非缩放时间步 `unscaled_dt`（游戏暂停或慢动作期间暂停菜单与 HUD 仍流畅播放）。
    Unscaled,
}

/// 单帧双时钟时间增量（缩放时间 + 非缩放时间）。
#[derive(Copy, Clone, Debug, Default, PartialEq)]
pub struct AnimDelta {
    /// 经游戏 `time_scale` 缩放后的时间步（秒）。
    pub scaled_dt: f32,
    /// 未经游戏时间倍率缩放的真实/无头步进时间步（秒）。
    pub unscaled_dt: f32,
}

impl AnimDelta {
    /// 构造双时钟增量，自动将非有限或负值清洗为 `0.0`。
    #[inline]
    #[must_use]
    pub fn new(scaled_dt: f32, unscaled_dt: f32) -> Self {
        Self {
            scaled_dt: if scaled_dt.is_finite() && scaled_dt > 0.0 {
                scaled_dt
            } else {
                0.0
            },
            unscaled_dt: if unscaled_dt.is_finite() && unscaled_dt > 0.0 {
                unscaled_dt
            } else {
                0.0
            },
        }
    }

    /// 由非缩放步长与 `time_scale` 派生双时钟增量（`time_scale = 0.0` 即游戏暂停态）。
    #[inline]
    #[must_use]
    pub fn from_time_scale(unscaled_dt: f32, time_scale: f32) -> Self {
        let clean_unscaled = if unscaled_dt.is_finite() && unscaled_dt > 0.0 {
            unscaled_dt
        } else {
            0.0
        };
        let clean_scale = if time_scale.is_finite() && time_scale > 0.0 {
            time_scale
        } else {
            0.0
        };
        Self::new(clean_unscaled * clean_scale, clean_unscaled)
    }

    /// 构造游戏暂停态增量（`scaled_dt = 0.0`，`unscaled_dt` 正常推进）。
    #[inline]
    #[must_use]
    pub fn paused(unscaled_dt: f32) -> Self {
        Self::new(0.0, unscaled_dt)
    }

    /// 构造常速增量（`scaled_dt == unscaled_dt`）。
    #[inline]
    #[must_use]
    pub fn uniform(dt: f32) -> Self {
        Self::new(dt, dt)
    }

    /// 返回指定时钟源对应的时间步（秒）。
    #[inline]
    #[must_use]
    pub const fn dt_for(self, clock: AnimClockKind) -> f32 {
        match clock {
            AnimClockKind::Scaled => self.scaled_dt,
            AnimClockKind::Unscaled => self.unscaled_dt,
        }
    }
}

/// 弹簧驱动的属性通道。以纯数据形式表示，使动画器可存储为扁平数组
/// （视图树中不使用闭包）。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum Channel {
    TranslateX,
    TranslateY,
    Scale,
    Rotate,
    Opacity,
}

/// 单个运行中的动画实例。
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct Animation {
    /// 所属节点的不透明句柄。
    pub node: u64,
    pub channel: Channel,
    /// 该动画实例归属的四分类动效类别。
    pub category: MotionCategory,
    /// 该动画实例绑定的时钟源（缩放时间或非缩放时间）。
    pub clock: AnimClockKind,
    pub spring: Spring,
    /// 可无分配复用的空闲槽位。
    pub generation: u32,
}

/// Upper bound on concurrently tracked springs inside [`Animator`] to guard
/// against unbounded growth from runaway callers.
const MAX_ANIMATOR_SPRINGS: usize = 16_384;

/// 动画器：原地压缩的扁平弹簧数组。
#[derive(Debug)]
pub struct Animator {
    animations: Vec<Animation>,
    /// O(1) index mapping `(node, channel)` to its slot in `animations`.
    index: std::collections::HashMap<(u64, Channel), usize>,
    /// 上一步仍在运动的弹簧数量（用于驱动帧调度）。
    active_count: u32,
    /// 统一治理所有弹簧的全局动效策略（减弱动画瞬切与速率倍率）。
    policy: MotionPolicy,
    /// 实际发生运动的帧数。
    pub moving_frames: u64,
    /// 无任何运动的帧数（调度器可进入休眠）。
    pub idle_frames: u64,
}

impl Default for Animator {
    fn default() -> Self {
        Self::new()
    }
}

impl Animator {
    #[must_use]
    pub fn new() -> Self {
        Self {
            animations: Vec::new(),
            index: std::collections::HashMap::new(),
            active_count: 0,
            policy: MotionPolicy::normal(),
            moving_frames: 0,
            idle_frames: 0,
        }
    }

    /// 返回当前生效的全局动效策略。
    #[must_use]
    pub const fn policy(&self) -> MotionPolicy {
        self.policy
    }

    /// 更新全局四分类动效策略。
    ///
    /// 对策略下处于瞬切态的分类，立即将其在途弹簧吸附到各自终态，
    /// 避免在关闭动画、关闭对应分类或开启减弱动画后继续产生过渡帧。
    pub fn set_policy(&mut self, policy: MotionPolicy) {
        self.policy = MotionPolicy::with_categories(
            policy.enabled,
            policy.reduced_motion,
            policy.speed_scale,
            policy.categories,
        );
        let mut active = 0u32;
        for anim in &mut self.animations {
            if self.policy.should_snap_for(anim.category, false) {
                let target = if anim.spring.target.is_finite() {
                    anim.spring.target
                } else {
                    0.0
                };
                anim.spring.snap_to(target);
            }
            if !anim.spring.is_settled() {
                active += 1;
            }
        }
        self.active_count = active;
        self.assert_active_count_sync();
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.animations.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.animations.is_empty()
    }

    #[cfg(debug_assertions)]
    #[inline]
    fn recompute_active_count(&self) -> u32 {
        self.animations
            .iter()
            .filter(|a| !a.spring.is_settled())
            .count() as u32
    }

    #[inline]
    fn assert_active_count_sync(&self) {
        #[cfg(debug_assertions)]
        {
            debug_assert_eq!(
                self.active_count,
                self.recompute_active_count(),
                "Animator active_count out of sync with live springs"
            );
            debug_assert_eq!(
                self.index.len(),
                self.animations.len(),
                "Animator index out of sync with animations vec"
            );
        }
    }

    /// 仍在运动的弹簧数（O(1) 读取维护中的活跃计数，新动画首次 `step` 前同样准确）。
    #[inline]
    #[must_use]
    pub fn active_animations(&self) -> u32 {
        self.assert_active_count_sync();
        self.active_count
    }

    /// 单次查找并更新或新增 `(node, channel)` 弹簧动画，同时精确同步 `active_count`。
    #[expect(
        clippy::too_many_arguments,
        reason = "internal helper unifies clock and endpoint variants"
    )]
    fn upsert_animation(
        &mut self,
        node: u64,
        channel: Channel,
        category: MotionCategory,
        clock: AnimClockKind,
        preset: SpringPreset,
        from: Option<f32>,
        to: f32,
    ) {
        let should_snap = self.policy.should_snap_for(category, false);
        let (stiffness, damping) = preset.config();
        let clean_to = if to.is_finite() { to } else { 0.0 };

        if let Some(&slot) = self.index.get(&(node, channel)) {
            let existing = &mut self.animations[slot];
            let was_active = !existing.spring.is_settled();
            existing.category = category;
            existing.clock = clock;
            existing.spring.stiffness = stiffness;
            existing.spring.damping = damping;
            if let Some(from_val) = from {
                if should_snap || !to.is_finite() {
                    existing.spring.snap_to(clean_to);
                } else {
                    let clean_from = if from_val.is_finite() {
                        from_val
                    } else {
                        clean_to
                    };
                    existing.spring.value = clean_from;
                    existing.spring.target = to;
                    existing.spring.velocity = 0.0;
                }
            } else if should_snap || !to.is_finite() {
                existing.spring.snap_to(clean_to);
            } else {
                existing.spring.set_target(to);
            }
            let is_active = !existing.spring.is_settled();
            match (was_active, is_active) {
                (false, true) => self.active_count += 1,
                (true, false) => self.active_count -= 1,
                _ => {}
            }
            self.assert_active_count_sync();
            return;
        }

        if self.animations.len() >= MAX_ANIMATOR_SPRINGS {
            return;
        }

        let mut spring = Spring {
            stiffness,
            damping,
            ..Default::default()
        };
        if let Some(from_val) = from {
            if should_snap || !to.is_finite() {
                spring.snap_to(clean_to);
            } else {
                let clean_from = if from_val.is_finite() {
                    from_val
                } else {
                    clean_to
                };
                spring.value = clean_from;
                spring.target = to;
                spring.velocity = 0.0;
            }
        } else if should_snap || !to.is_finite() {
            spring.snap_to(clean_to);
        } else {
            spring.set_target(to);
        }
        if !spring.is_settled() {
            self.active_count += 1;
        }
        let idx = self.animations.len();
        self.animations.push(Animation {
            node,
            channel,
            category,
            clock,
            spring,
            generation: 0,
        });
        self.index.insert((node, channel), idx);
        self.assert_active_count_sync();
    }

    /// 以显式指定的 [`MotionCategory`] 启动或重设 `(node, channel)` 的动画目标。
    ///
    /// 重设现有动画目标时会保留其当前速度，使打断弹簧运动时手感自然而非生硬跳变。
    pub fn animate(
        &mut self,
        node: u64,
        channel: Channel,
        category: MotionCategory,
        preset: SpringPreset,
        target: f32,
    ) {
        self.upsert_animation(
            node,
            channel,
            category,
            AnimClockKind::Scaled,
            preset,
            None,
            target,
        );
    }

    /// 以显式指定的 [`MotionCategory`] 启动从 `from` 运动到 `to` 的动画。
    pub fn animate_from(
        &mut self,
        node: u64,
        channel: Channel,
        category: MotionCategory,
        preset: SpringPreset,
        from: f32,
        to: f32,
    ) {
        self.upsert_animation(
            node,
            channel,
            category,
            AnimClockKind::Scaled,
            preset,
            Some(from),
            to,
        );
    }

    /// 启动绑定非缩放时钟（[`AnimClockKind::Unscaled`]）的弹簧动画。
    ///
    /// 即使游戏处于暂停（`time_scale = 0`）或慢动作状态，只要调用方传入 `unscaled_dt`，
    /// 该动画仍会按真实时间流畅推进。
    pub fn animate_unscaled(
        &mut self,
        node: u64,
        channel: Channel,
        category: MotionCategory,
        preset: SpringPreset,
        target: f32,
    ) {
        self.upsert_animation(
            node,
            channel,
            category,
            AnimClockKind::Unscaled,
            preset,
            None,
            target,
        );
    }

    /// 启动从 `from` 到 `to` 且绑定非缩放时钟（[`AnimClockKind::Unscaled`]）的弹簧动画。
    pub fn animate_from_unscaled(
        &mut self,
        node: u64,
        channel: Channel,
        category: MotionCategory,
        preset: SpringPreset,
        from: f32,
        to: f32,
    ) {
        self.upsert_animation(
            node,
            channel,
            category,
            AnimClockKind::Unscaled,
            preset,
            Some(from),
            to,
        );
    }

    /// 以显式时钟源（[`AnimClockKind`]）启动或重设弹簧动画。
    pub fn animate_with_clock(
        &mut self,
        node: u64,
        channel: Channel,
        category: MotionCategory,
        clock: AnimClockKind,
        preset: SpringPreset,
        target: f32,
    ) {
        self.upsert_animation(node, channel, category, clock, preset, None, target);
    }

    /// 以显式时钟源（[`AnimClockKind`]）启动从 `from` 到 `to` 的弹簧动画。
    #[expect(
        clippy::too_many_arguments,
        reason = "explicitly configures node, channel, category, clock, preset, and endpoints"
    )]
    pub fn animate_from_with_clock(
        &mut self,
        node: u64,
        channel: Channel,
        category: MotionCategory,
        clock: AnimClockKind,
        preset: SpringPreset,
        from: f32,
        to: f32,
    ) {
        self.upsert_animation(node, channel, category, clock, preset, Some(from), to);
    }

    /// 获取通道当前值（若正在动画中）。
    #[must_use]
    pub fn value(&self, node: u64, channel: Channel) -> Option<f32> {
        self.index
            .get(&(node, channel))
            .map(|&slot| self.animations[slot].spring.value)
    }

    /// 推进所有弹簧。已静止的动画会被移除，使数组长度仅与*运动中*节点数成正比，
    /// 而非总节点数。
    pub fn step(&mut self, dt: f32) {
        self.step_with_policy(dt, self.policy);
    }

    /// 在显式传入的 [`MotionPolicy`] 下推进所有弹簧并压缩已静止条目。
    pub fn step_with_policy(&mut self, dt: f32, policy: MotionPolicy) {
        self.step_split_with_policy(dt, dt, policy);
    }

    /// 以分离的缩放时间 `scaled_dt` 与非缩放时间 `unscaled_dt` 推进全部弹簧。
    pub fn step_split(&mut self, scaled_dt: f32, unscaled_dt: f32) {
        self.step_split_with_policy(scaled_dt, unscaled_dt, self.policy);
    }

    /// 以 [`AnimDelta`] 推进全部弹簧。
    pub fn step_delta(&mut self, delta: AnimDelta) {
        self.step_split_with_policy(delta.scaled_dt, delta.unscaled_dt, self.policy);
    }

    /// 仅推进非缩放时钟动画（等效于游戏暂停 `scaled_dt = 0.0`）。
    pub fn step_unscaled(&mut self, unscaled_dt: f32) {
        self.step_split_with_policy(0.0, unscaled_dt, self.policy);
    }

    /// 在显式 [`MotionPolicy`] 下仅推进非缩放时钟动画（`scaled_dt = 0.0`）。
    pub fn step_unscaled_with_policy(&mut self, unscaled_dt: f32, policy: MotionPolicy) {
        self.step_split_with_policy(0.0, unscaled_dt, policy);
    }

    /// 在显式 [`MotionPolicy`] 下分别按 `scaled_dt` 与 `unscaled_dt` 推进所有弹簧并压缩已静止条目。
    pub fn step_split_with_policy(
        &mut self,
        scaled_dt: f32,
        unscaled_dt: f32,
        policy: MotionPolicy,
    ) {
        let delta = AnimDelta::new(scaled_dt, unscaled_dt);
        let mut active = 0u32;
        let mut i = 0;
        while i < self.animations.len() {
            let category = self.animations[i].category;
            let clock = self.animations[i].clock;
            let dt = delta.dt_for(clock);
            let still_moving = self.animations[i]
                .spring
                .step_with_category(dt, policy, category);
            if still_moving {
                active += 1;
                i += 1;
            } else {
                let removed = self.animations.swap_remove(i);
                self.index.remove(&(removed.node, removed.channel));
                if i < self.animations.len() {
                    let swapped = &self.animations[i];
                    self.index.insert((swapped.node, swapped.channel), i);
                }
            }
        }
        self.active_count = active;
        self.assert_active_count_sync();
        if active > 0 {
            self.moving_frames += 1;
        } else {
            self.idle_frames += 1;
        }
    }

    /// 获取变换通道的当前快照，随后丢弃已完成的条目。
    #[must_use]
    pub fn snapshot(&self) -> Vec<Animation> {
        self.animations.clone()
    }

    pub fn clear(&mut self) {
        self.animations.clear();
        self.index.clear();
        self.active_count = 0;
        self.assert_active_count_sync();
    }
}

/// 主循环唤醒原因。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum WakeReason {
    /// 有动画正在运行：立即渲染。
    Animating,
    /// 收到输入事件。
    Input,
    /// 无事可做：阻塞等待下一事件或直至超时。
    Idle,
}

/// 响应式帧调度器。
///
/// 主循环向其询问是否需要渲染下一帧。当无动画运行且无输入排队时，
/// 应用将无限期阻塞而非空转，这正是“静止时 0.0% CPU”的保障。
///
#[derive(Debug, Default)]
pub struct FrameScheduler {
    input_pending: bool,
    redraw_requested: bool,
    /// 自上次空闲期以来已渲染的帧数。
    pub frame_count: u64,
    /// 连续无事可做的帧数。
    pub idle_streak: u32,
}

impl FrameScheduler {
    #[must_use]
    pub fn new() -> Self {
        Self {
            redraw_requested: true,
            ..Default::default()
        }
    }

    pub fn request_redraw(&mut self) {
        self.redraw_requested = true;
    }

    pub fn notify_input(&mut self) {
        self.input_pending = true;
        self.redraw_requested = true;
    }

    /// 决定本 tick 是否需要渲染。
    #[must_use]
    pub fn poll(&mut self, animator: &Animator) -> WakeReason {
        let animating = animator.active_animations() > 0;
        let reason = if animating {
            WakeReason::Animating
        } else if self.input_pending || self.redraw_requested {
            WakeReason::Input
        } else {
            WakeReason::Idle
        };

        if reason == WakeReason::Idle {
            self.idle_streak = self.idle_streak.saturating_add(1);
        } else {
            self.idle_streak = 0;
            self.frame_count += 1;
            self.input_pending = false;
            self.redraw_requested = false;
        }
        reason
    }

    /// 当主循环可在操作系统事件队列上阻塞等待时返回 true。
    #[must_use]
    pub fn should_sleep(&self) -> bool {
        self.idle_streak > 0
    }
}

/// 单节点的像素对齐策略。
///
/// 静态几何体吸附到物理像素网格以保持 1px 边框锐利；
/// 动画中的几何体不得吸附，否则弹簧在缓慢收尾阶段会出现肉眼可见的“爬行”抖动。
///
#[must_use]
pub fn should_snap(animating: bool, transform_is_identity: bool) -> bool {
    !animating && transform_is_identity
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spring_converges_to_its_target() {
        let mut s = Spring::new(SpringPreset::Gentle, 0.0);
        s.set_target(100.0);
        let mut frames = 0;
        while s.step(1.0 / 120.0) {
            frames += 1;
            assert!(frames < 1200, "spring did not settle: {s:?}");
        }
        assert_eq!(s.value, 100.0);
        assert_eq!(s.velocity, 0.0);
        assert!(frames > 5, "settled suspiciously fast: {frames}");
    }

    #[test]
    fn critically_damped_spring_does_not_overshoot() {
        let mut s = Spring::critically_damped(300.0, 0.0);
        s.set_target(1.0);
        let mut peak: f32 = 0.0;
        for _ in 0..600 {
            s.step(1.0 / 120.0);
            peak = peak.max(s.value);
        }
        assert!(peak <= 1.02, "overshoot to {peak}");
        assert!((s.value - 1.0).abs() < 1e-3);
    }

    #[test]
    fn a_bouncy_preset_does_overshoot() {
        let mut s = Spring::new(SpringPreset::Snappy, 0.0);
        s.set_target(1.0);
        let mut peak: f32 = 0.0;
        for _ in 0..600 {
            s.step(1.0 / 120.0);
            peak = peak.max(s.value);
        }
        assert!(peak > 1.01, "snappy should overshoot, peaked at {peak}");
    }

    #[test]
    fn a_long_hitch_does_not_explode_the_spring() {
        // 250 ms 帧间隔：若不进行子步进，此处会发散至无穷大。
        let mut s = Spring::new(SpringPreset::Snappy, 0.0);
        s.set_target(1.0);
        for _ in 0..40 {
            s.step(0.25);
            assert!(s.value.is_finite(), "diverged to {}", s.value);
            assert!(s.value.abs() < 10.0, "overshot wildly: {}", s.value);
        }
        assert!((s.value - 1.0).abs() < 0.01, "final {}", s.value);
    }

    #[test]
    fn zero_or_invalid_dt_is_ignored() {
        let mut s = Spring::new(SpringPreset::Gentle, 0.0);
        s.set_target(1.0);
        assert!(s.step(0.0));
        assert_eq!(s.value, 0.0);
        assert!(s.step(f32::NAN));
        assert_eq!(s.value, 0.0);
    }

    #[test]
    fn retargeting_keeps_velocity() {
        let mut a = Animator::new();
        a.animate(
            1,
            Channel::TranslateX,
            MotionCategory::Movement,
            SpringPreset::Snappy,
            100.0,
        );
        for _ in 0..10 {
            a.step(1.0 / 120.0);
        }
        let velocity_before = a.snapshot()[0].spring.velocity;
        assert!(velocity_before.abs() > 1.0);
        a.animate(
            1,
            Channel::TranslateX,
            MotionCategory::Movement,
            SpringPreset::Snappy,
            -100.0,
        );
        let velocity_after = a.snapshot()[0].spring.velocity;
        assert_eq!(
            velocity_before, velocity_after,
            "retarget must not reset velocity"
        );
        assert_eq!(a.len(), 1, "retarget must not add a second animation");
    }

    #[test]
    fn settled_animations_are_removed() {
        let mut a = Animator::new();
        a.animate(
            1,
            Channel::Opacity,
            MotionCategory::SurfaceFade,
            SpringPreset::Precise,
            1.0,
        );
        for _ in 0..600 {
            a.step(1.0 / 120.0);
        }
        assert!(a.is_empty(), "settled animation should be dropped");
        assert_eq!(a.active_animations(), 0);
        assert!(a.idle_frames > 0);
    }

    #[test]
    fn many_animations_track_the_active_count() {
        let mut a = Animator::new();
        for i in 0..50u64 {
            a.animate(
                i,
                Channel::TranslateY,
                MotionCategory::Movement,
                SpringPreset::Gentle,
                10.0 + i as f32,
            );
        }
        a.step(1.0 / 120.0);
        assert_eq!(a.active_animations(), 50);
        assert_eq!(a.len(), 50);
    }

    #[test]
    fn spring2_settles_both_axes() {
        let mut s = Spring2::new(SpringPreset::Gentle, Vec2::ZERO);
        s.set_target(Vec2::new(120.0, -80.0));
        for _ in 0..1200 {
            if !s.step(1.0 / 120.0) {
                break;
            }
        }
        assert!(s.is_settled());
        assert_eq!(s.value(), Vec2::new(120.0, -80.0));
    }

    #[test]
    fn bezier_endpoints_are_exact() {
        for curve in [
            CubicBezier::EASE,
            CubicBezier::EASE_OUT,
            CubicBezier::LINEAR,
        ] {
            assert!((curve.sample(0.0)).abs() < 1e-4);
            assert!((curve.sample(1.0) - 1.0).abs() < 1e-4);
        }
    }

    #[test]
    fn bezier_is_monotonic_for_ease_out() {
        let mut prev = -1.0;
        for i in 0..=100 {
            let v = CubicBezier::EASE_OUT.sample(i as f32 / 100.0);
            assert!(v >= prev - 1e-4, "not monotonic at {i}");
            prev = v;
        }
    }

    #[test]
    fn scheduler_sleeps_when_nothing_moves() {
        let mut animator = Animator::new();
        let mut scheduler = FrameScheduler::new();
        // 首次轮询会消耗初始重绘请求。
        assert_eq!(scheduler.poll(&animator), WakeReason::Input);
        assert_eq!(scheduler.poll(&animator), WakeReason::Idle);
        assert!(scheduler.should_sleep());

        animator.animate(
            1,
            Channel::Scale,
            MotionCategory::Movement,
            SpringPreset::Gentle,
            1.2,
        );
        assert_eq!(scheduler.poll(&animator), WakeReason::Animating);
        assert!(!scheduler.should_sleep());

        animator.step(1.0 / 120.0);
        scheduler.notify_input();
        assert_eq!(scheduler.poll(&animator), WakeReason::Animating);
    }

    #[test]
    fn snapping_policy_follows_animation_state() {
        assert!(should_snap(false, true));
        assert!(!should_snap(true, true), "animating nodes must not snap");
        assert!(
            !should_snap(false, false),
            "a static transform needs subpixel"
        );
    }

    #[test]
    fn animation_values_are_queryable_per_channel() {
        let mut a = Animator::new();
        a.animate_from(
            7,
            Channel::Opacity,
            MotionCategory::SurfaceFade,
            SpringPreset::Precise,
            0.0,
            1.0,
        );
        assert_eq!(a.value(7, Channel::Opacity), Some(0.0));
        assert_eq!(a.value(7, Channel::Scale), None);
        a.step(1.0 / 120.0);
        let v = a.value(7, Channel::Opacity).unwrap();
        assert!(v > 0.0 && v < 1.0);
    }

    /// NaN 目标绝不能让动画器永久保持唤醒。
    ///
    /// 与 NaN 的任何比较均为 false，因此目标为 NaN 的弹簧永不收敛：
    /// 动画器永不移除它，调度器永不返回 `Idle`，导致应用以 100% CPU 空转
    /// 并在屏幕上出现 NaN 变换。
    ///
    #[test]
    fn large_coordinate_spring_settles_without_f32_ulp_stall() {
        for &target in &[500.0_f32, 1920.0_f32] {
            let mut s = Spring::new(SpringPreset::Precise, 0.0);
            s.set_target(target);
            for _ in 0..90 {
                if !s.step(1.0 / 60.0) {
                    break;
                }
            }
            assert!(
                s.is_settled(),
                "spring for large target {target} must settle within frame budget, got value={}, velocity={}",
                s.value,
                s.velocity
            );
            assert_eq!(s.value, target);
            assert_eq!(s.velocity, 0.0);
        }
    }

    #[test]
    fn a_nan_target_settles_instead_of_spinning_forever() {
        let mut spring = Spring::default();
        spring.set_target(f32::NAN);
        assert!(spring.is_settled(), "a broken spring counts as settled");
        assert!(!spring.step(1.0 / 60.0), "it must not keep moving");
        assert!(spring.value.is_finite());
    }

    #[test]
    fn a_nan_target_does_not_wake_the_scheduler_forever() {
        let mut animator = Animator::new();
        // 布局输出了一个 NaN。
        animator.animate(
            1,
            Channel::Scale,
            MotionCategory::Movement,
            SpringPreset::Gentle,
            f32::NAN,
        );
        for _ in 0..600 {
            animator.step(1.0 / 60.0);
        }
        assert_eq!(
            animator.active_animations(),
            0,
            "the broken animation must be dropped, not kept alive"
        );
        // 损坏的动画已被移除，因此不再报告其值。
        assert!(
            animator.value(1, Channel::Scale).is_none(),
            "the dropped animation must not report a value"
        );
    }

    /// 发散的积分也不得导致空转。
    #[test]
    fn a_diverging_spring_settles() {
        let mut spring = Spring {
            stiffness: 1.0e9,
            damping: 0.0,
            mass: 1.0,
            value: 0.0,
            target: 1.0,
            velocity: 0.0,
            ..Default::default()
        };
        // 步长大到足以使速度溢出。
        let _ = spring.step(0.25);
        assert!(
            spring.value.is_finite() && spring.velocity.is_finite(),
            "the spring must stay finite"
        );
        assert!(spring.is_settled());
    }

    #[test]
    fn retargeting_updates_spring_preset_and_animate_from_resets_velocity() {
        let mut animator = Animator::new();
        animator.animate_from(
            9,
            Channel::TranslateX,
            MotionCategory::Movement,
            SpringPreset::Gentle,
            0.0,
            100.0,
        );
        animator.step(1.0 / 60.0);
        // 切换为 Heavy 预设并调用 animate_from 重置起点，必须清零残留速度并更新刚度。
        animator.animate_from(
            9,
            Channel::TranslateX,
            MotionCategory::Movement,
            SpringPreset::Heavy,
            50.0,
            50.0,
        );
        animator.step(1.0 / 60.0);
        assert_eq!(animator.active_animations(), 0);
    }

    #[test]
    fn animator_reduced_motion_snaps_springs_immediately() {
        let mut animator = Animator::new();
        animator.set_policy(MotionPolicy::reduced());
        animator.animate_from(
            42,
            Channel::TranslateX,
            MotionCategory::Movement,
            SpringPreset::Gentle,
            0.0,
            240.0,
        );
        assert_eq!(animator.value(42, Channel::TranslateX), Some(240.0));
        assert_eq!(animator.active_animations(), 0);

        animator.step(1.0 / 120.0);
        assert!(animator.is_empty());
        assert_eq!(animator.active_animations(), 0);
    }

    #[test]
    fn animator_toggling_reduced_motion_mid_flight_snaps_existing_springs() {
        let mut animator = Animator::new();
        animator.animate_from(
            7,
            Channel::Opacity,
            MotionCategory::SurfaceFade,
            SpringPreset::Gentle,
            0.0,
            1.0,
        );
        animator.step(1.0 / 120.0);
        assert_eq!(animator.active_animations(), 1);

        animator.set_policy(MotionPolicy::reduced());
        assert_eq!(animator.value(7, Channel::Opacity), Some(1.0));
        assert_eq!(animator.active_animations(), 0);

        animator.step(1.0 / 120.0);
        assert!(animator.is_empty());
    }

    #[test]
    fn active_count_and_scheduler_stay_in_sync_without_false_sleep() {
        let mut animator = Animator::new();
        let mut scheduler = FrameScheduler::new();
        assert_eq!(scheduler.poll(&animator), WakeReason::Input);
        assert_eq!(scheduler.poll(&animator), WakeReason::Idle);

        // `animate` 启动后在首次 `step` 前即须立即唤醒调度器（防假休眠）。
        animator.animate(
            10,
            Channel::TranslateX,
            MotionCategory::Movement,
            SpringPreset::Gentle,
            80.0,
        );
        assert_eq!(animator.active_animations(), 1);
        assert_eq!(scheduler.poll(&animator), WakeReason::Animating);

        // `animate_from` 写入已收敛值（from == to）须将活跃计数减回 0，调度器立即休眠。
        animator.animate_from(
            10,
            Channel::TranslateX,
            MotionCategory::Movement,
            SpringPreset::Gentle,
            80.0,
            80.0,
        );
        assert_eq!(animator.active_animations(), 0);
        assert_eq!(scheduler.poll(&animator), WakeReason::Idle);

        // `animate_from` 启动新运动须立即唤醒，收敛后回到 Idle。
        animator.animate_from(
            11,
            Channel::Opacity,
            MotionCategory::SurfaceFade,
            SpringPreset::Precise,
            0.0,
            1.0,
        );
        assert_eq!(animator.active_animations(), 1);
        assert_eq!(scheduler.poll(&animator), WakeReason::Animating);

        for _ in 0..600 {
            animator.step(1.0 / 120.0);
            if animator.active_animations() == 0 {
                break;
            }
        }
        assert_eq!(animator.active_animations(), 0);
        assert_eq!(scheduler.poll(&animator), WakeReason::Idle);

        // 批量启动后 `clear()` 须归零并回到 Idle。
        animator.animate(
            12,
            Channel::Scale,
            MotionCategory::Movement,
            SpringPreset::Snappy,
            1.5,
        );
        assert_eq!(animator.active_animations(), 1);
        animator.clear();
        assert_eq!(animator.active_animations(), 0);
        assert_eq!(scheduler.poll(&animator), WakeReason::Idle);
    }

    #[test]
    fn animator_speed_scale_accelerates_spring_convergence() {
        let mut normal = Animator::new();
        normal.animate_from(
            1,
            Channel::TranslateY,
            MotionCategory::Movement,
            SpringPreset::Gentle,
            0.0,
            100.0,
        );

        let mut fast = Animator::new();
        fast.set_policy(MotionPolicy::new(false, 2.0));
        fast.animate_from(
            1,
            Channel::TranslateY,
            MotionCategory::Movement,
            SpringPreset::Gentle,
            0.0,
            100.0,
        );

        for _ in 0..8 {
            normal.step(1.0 / 120.0);
            fast.step(1.0 / 120.0);
        }
        let normal_val = normal.value(1, Channel::TranslateY).unwrap_or(100.0);
        let fast_val = fast.value(1, Channel::TranslateY).unwrap_or(100.0);
        assert!(
            fast_val > normal_val,
            "2x speed_scale should advance further: fast={fast_val} vs normal={normal_val}"
        );
    }

    #[test]
    fn spring_step_with_category_preserves_f64_substep_trajectory_and_critical_damping() {
        // 临界阻尼弹簧在 2x 分类速率下仍须保持零过冲，且推进 0.05s 与常速推进 0.10s 轨迹完全一致。
        let fast_scrolling = MotionPolicy::normal().with_category(
            MotionCategory::Scrolling,
            CategoryMotionPolicy::new(true, 2.0),
        );
        let mut scaled = Spring::critically_damped(300.0, 0.0);
        scaled.set_target(100.0);
        let mut baseline = Spring::critically_damped(300.0, 0.0);
        baseline.set_target(100.0);

        let mut peak_scaled: f32 = 0.0;
        for _ in 0..20 {
            scaled.step_with_category(0.01, fast_scrolling, MotionCategory::Scrolling);
            baseline.step(0.02);
            peak_scaled = peak_scaled.max(scaled.value);
            assert!(
                (scaled.value - baseline.value).abs() < 1e-4,
                "scaled trajectory diverged from baseline: scaled={} vs baseline={}",
                scaled.value,
                baseline.value
            );
        }
        assert!(
            peak_scaled <= 100.5,
            "critically damped spring must not overshoot under category speed scaling: peak={peak_scaled}"
        );
    }

    #[test]
    fn spring2_and_animator_isolate_categories_independently() {
        let policy = MotionPolicy::normal()
            .with_category(
                MotionCategory::Movement,
                CategoryMotionPolicy::new(false, 1.0),
            )
            .with_category(
                MotionCategory::SurfaceFade,
                CategoryMotionPolicy::new(true, 1.5),
            )
            .with_category(
                MotionCategory::Scrolling,
                CategoryMotionPolicy::new(true, 2.0),
            );

        // Spring2：Movement 关闭时一步瞬切，Scrolling 开启时按 2x 步进。
        let mut move_s2 = Spring2::new(SpringPreset::Gentle, Vec2::ZERO);
        move_s2.set_target(Vec2::new(80.0, 40.0));
        assert!(!move_s2.step_with_category(1.0 / 60.0, policy, MotionCategory::Movement));
        assert_eq!(move_s2.value(), Vec2::new(80.0, 40.0));

        let mut scroll_s2 = Spring2::new(SpringPreset::Gentle, Vec2::ZERO);
        scroll_s2.set_target(Vec2::new(80.0, 40.0));
        assert!(scroll_s2.step_with_category(1.0 / 60.0, policy, MotionCategory::Scrolling));
        assert!(scroll_s2.value().x > 0.0 && scroll_s2.value().x < 80.0);

        // Animator：TranslateX（Movement）瞬切，Opacity（SurfaceFade）正常步进。
        let mut animator = Animator::new();
        animator.set_policy(policy);
        animator.animate_from(
            1,
            Channel::TranslateX,
            MotionCategory::Movement,
            SpringPreset::Gentle,
            0.0,
            200.0,
        );
        animator.animate_from(
            1,
            Channel::Opacity,
            MotionCategory::SurfaceFade,
            SpringPreset::Gentle,
            0.0,
            1.0,
        );
        assert_eq!(animator.value(1, Channel::TranslateX), Some(200.0));
        assert_eq!(animator.value(1, Channel::Opacity), Some(0.0));
        assert_eq!(animator.active_animations(), 1);

        animator.step(1.0 / 120.0);
        assert_eq!(animator.value(1, Channel::TranslateX), None);
        let opacity = animator.value(1, Channel::Opacity).unwrap_or(0.0);
        assert!(opacity > 0.0 && opacity < 1.0);
    }

    #[test]
    fn spring_extreme_and_non_finite_physics_parameters_settle_cleanly() {
        // 负刚度/非有限刚度构造临界阻尼弹簧不得产生 NaN
        let neg_crit = Spring::critically_damped(-250.0, 10.0);
        assert!(neg_crit.stiffness.is_finite() && neg_crit.damping.is_finite());
        assert!(neg_crit.is_settled());

        let nan_crit = Spring::critically_damped(f32::NAN, 10.0);
        assert!(nan_crit.stiffness.is_finite() && nan_crit.damping.is_finite());

        // 零刚度、负阻尼、负/无穷质量、非有限初值/速度均应立即收敛至目标，绝不空转
        let broken_cases = [
            Spring {
                stiffness: 0.0,
                value: 0.0,
                target: 10.0,
                ..Default::default()
            },
            Spring {
                stiffness: -100.0,
                value: 0.0,
                target: 10.0,
                ..Default::default()
            },
            Spring {
                damping: -5.0,
                value: 0.0,
                target: 10.0,
                ..Default::default()
            },
            Spring {
                mass: f32::INFINITY,
                value: 0.0,
                target: 10.0,
                ..Default::default()
            },
            Spring {
                mass: 0.0,
                value: 0.0,
                target: 10.0,
                ..Default::default()
            },
            Spring {
                value: f32::NAN,
                target: 10.0,
                ..Default::default()
            },
            Spring {
                velocity: f32::INFINITY,
                value: 0.0,
                target: 10.0,
                ..Default::default()
            },
        ];
        for mut s in broken_cases {
            assert!(s.is_settled(), "broken spring must report settled: {s:?}");
            assert!(
                !s.step(1.0 / 60.0),
                "broken spring must not keep moving: {s:?}"
            );
            assert_eq!(s.value, 10.0);
            assert_eq!(s.velocity, 0.0);
        }

        // 负/NaN 静止阈值也不得阻止收敛
        let mut bad_thresh = Spring {
            value: 5.0,
            target: 5.0,
            velocity: 0.0,
            rest_threshold: f32::NAN,
            rest_velocity: -1.0,
            ..Default::default()
        };
        assert!(bad_thresh.is_settled());
        assert!(!bad_thresh.step(1.0 / 60.0));

        // overshoot 对非有限输入返回 0.0
        let s = Spring::new(SpringPreset::Gentle, 1.0);
        assert_eq!(s.overshoot(f32::NAN), 0.0);
        assert_eq!(s.overshoot(f32::INFINITY), 0.0);
    }

    #[test]
    fn cubic_bezier_guards_nan_inf_endpoints_and_bad_control_points() {
        assert_eq!(CubicBezier::EASE.sample(f32::NAN), 0.0);
        assert_eq!(CubicBezier::EASE.sample(f32::NEG_INFINITY), 0.0);
        assert_eq!(CubicBezier::EASE.sample(-0.5), 0.0);
        assert_eq!(CubicBezier::EASE.sample(0.0), 0.0);
        assert_eq!(CubicBezier::EASE.sample(1.0), 1.0);
        assert_eq!(CubicBezier::EASE.sample(1.5), 1.0);
        assert_eq!(CubicBezier::EASE.sample(f32::INFINITY), 0.0);
        assert_eq!(CubicBezier::LINEAR.sample(0.375), 0.375);

        let broken = CubicBezier {
            x1: f32::NAN,
            y1: 0.0,
            x2: 1.0,
            y2: f32::INFINITY,
        };
        assert_eq!(broken.sample(0.4), 0.4);
    }

    #[test]
    fn animate_from_sanitizes_non_finite_from_and_to() {
        let mut animator = Animator::new();
        animator.animate_from(
            1,
            Channel::TranslateX,
            MotionCategory::Movement,
            SpringPreset::Gentle,
            f32::NAN,
            40.0,
        );
        assert_eq!(animator.value(1, Channel::TranslateX), Some(40.0));
        animator.step(1.0 / 60.0);
        assert!(animator.is_empty());
    }

    #[test]
    fn animate_sanitizes_non_finite_target_and_maintains_o1_index_across_compaction() {
        let mut animator = Animator::new();
        animator.animate(
            10,
            Channel::Opacity,
            MotionCategory::SurfaceFade,
            SpringPreset::Gentle,
            f32::NAN,
        );
        assert_eq!(animator.value(10, Channel::Opacity), Some(0.0));
        assert_eq!(animator.active_animations(), 0);

        animator.animate(
            20,
            Channel::TranslateX,
            MotionCategory::Movement,
            SpringPreset::Gentle,
            100.0,
        );
        animator.animate(
            30,
            Channel::TranslateY,
            MotionCategory::Movement,
            SpringPreset::Gentle,
            200.0,
        );
        // Updating an active spring with an infinite target snaps cleanly to 0.0.
        animator.animate(
            20,
            Channel::TranslateX,
            MotionCategory::Movement,
            SpringPreset::Gentle,
            f32::INFINITY,
        );
        assert_eq!(animator.value(20, Channel::TranslateX), Some(0.0));

        // Step compacts settled entries (10 & 20) while keeping 30 indexed and active.
        animator.step(1.0 / 60.0);
        assert_eq!(animator.value(10, Channel::Opacity), None);
        assert_eq!(animator.value(20, Channel::TranslateX), None);
        assert!(animator.value(30, Channel::TranslateY).is_some());
        assert_eq!(animator.len(), 1);
    }

    #[test]
    fn animator_enforces_capacity_cap_while_updating_existing_entries() {
        let mut animator = Animator::new();
        for id in 0..(MAX_ANIMATOR_SPRINGS as u64 + 32) {
            animator.animate(
                id,
                Channel::TranslateX,
                MotionCategory::Movement,
                SpringPreset::Gentle,
                10.0,
            );
        }
        assert_eq!(animator.len(), MAX_ANIMATOR_SPRINGS);
        assert_eq!(
            animator.value(MAX_ANIMATOR_SPRINGS as u64 + 1, Channel::TranslateX),
            None
        );
        // Updating an already-tracked key still succeeds at capacity.
        animator.animate(
            0,
            Channel::TranslateX,
            MotionCategory::Movement,
            SpringPreset::Gentle,
            f32::NAN,
        );
        assert_eq!(animator.value(0, Channel::TranslateX), Some(0.0));
    }

    #[test]
    fn unscaled_clock_advances_pause_menu_while_scaled_freezes_at_zero_time_scale() {
        let mut animator = Animator::new();
        // 节点 101 为游戏内缩放动画，节点 202 为暂停菜单非缩放动画。
        animator.animate_from(
            101,
            Channel::TranslateY,
            MotionCategory::Movement,
            SpringPreset::Snappy,
            0.0,
            100.0,
        );
        animator.animate_from_unscaled(
            202,
            Channel::Opacity,
            MotionCategory::SurfaceFade,
            SpringPreset::Snappy,
            0.0,
            1.0,
        );

        let paused_delta = AnimDelta::from_time_scale(1.0 / 60.0, 0.0);
        assert_eq!(paused_delta.scaled_dt, 0.0);
        assert!((paused_delta.unscaled_dt - 1.0 / 60.0).abs() < 1e-6);

        // 游戏暂停期间推进 120 帧：暂停菜单动画完全收敛并被压缩移除，游戏内动画保持在 0.0 冻结。
        for _ in 0..120 {
            animator.step_delta(paused_delta);
        }
        assert_eq!(
            animator.value(202, Channel::Opacity),
            None,
            "unscaled pause-menu animation must settle while game is paused"
        );
        assert_eq!(
            animator.value(101, Channel::TranslateY),
            Some(0.0),
            "scaled gameplay animation must remain frozen at time_scale = 0"
        );
        assert_eq!(animator.active_animations(), 1);

        // 恢复游戏时间后，游戏内缩放动画正常推进并收敛。
        let resumed_delta = AnimDelta::from_time_scale(1.0 / 60.0, 1.0);
        for _ in 0..120 {
            animator.step_delta(resumed_delta);
        }
        assert_eq!(animator.active_animations(), 0);
        assert!(animator.is_empty());
    }

    #[test]
    fn spring_and_spring2_step_unscaled_converge_deterministically() {
        let mut s1 = Spring::new(SpringPreset::Gentle, 0.0);
        s1.set_target(1.0);
        let mut s2 = Spring2::new(SpringPreset::Snappy, Vec2::ZERO);
        s2.set_target(Vec2::new(50.0, -30.0));

        for _ in 0..180 {
            s1.step_unscaled(1.0 / 60.0);
            s2.step_unscaled(1.0 / 60.0);
        }
        assert!(s1.is_settled());
        assert_eq!(s1.value, 1.0);
        assert!(s2.is_settled());
        assert_eq!(s2.value(), Vec2::new(50.0, -30.0));
    }
}
