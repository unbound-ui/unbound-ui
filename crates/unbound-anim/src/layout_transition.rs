//! 零平台/渲染依赖的纯数据 FLIP 集合布局过渡状态机（ADR-0037 / ADR-0123）。
//!
//! 职责：
//! - 消费 [`MotionCategory::LayoutTransition`] 与 [`MotionToken`]（[`MotionToken::LayoutReorder`]、
//!   [`MotionToken::LayoutEnter`]、[`MotionToken::LayoutExit`]）；
//! - 支持位置 + 非等比尺寸 FLIP 插值、中途重设目标保留速度（Cubic Hermite 连续导数衔接）；
//! - 区分真实新增（`0.94 → 1.0` 缩放 + `0.0 → 1.0` 淡入）、视口外滑入（主轴 `±28dp` 短距滑入 + 淡入）
//!   与退场（`120ms Accelerate`、`1.0 → 0.94` 缩放 + `1.0 → 0.0` 淡出）；
//! - 批量错峰上限严格 `<= 30ms`（默认零错峰），单容器活跃过渡上限 `MAX_ANIMATED_ITEMS = 96`
//!   （视口可见条目优先，超额条目直接瞬切落位）；
//! - `step()` 热路径零堆分配，收敛帧精确返回 `converged_this_frame == true` 后彻底静止，
//!   配合 `snap_baseline()` 支持滚动、数据集换代、手动拖拽与 `reduced_motion` 0ms 瞬切。

use std::collections::HashMap;

use unbound_math::{Affine2, Rect, Vec2};

use crate::tokens::{EasingToken, MotionCategory, MotionPolicy, MotionToken};

/// 单容器最大并发 FLIP 过渡条目数（视口可见优先，超额直接瞬切落位）。
pub const MAX_ANIMATED_ITEMS: usize = 96;

/// 批量错峰总延迟硬上限（30 ms），防止大批量重排拖沓。
pub const MAX_STAGGER_SECS: f32 = 0.030;

/// 真实新增条目的入场初始缩放比例（`0.94 → 1.0`）。
pub const ENTER_INITIAL_SCALE: f32 = 0.94;

/// 退场条目的目标缩放比例（`1.0 → 0.94`）。
pub const EXIT_TARGET_SCALE: f32 = 0.94;

/// 视口外条目因重排进入可视区时沿主轴滑入的默认距离（dp）。
pub const OFFSCREEN_SLIDE_DISTANCE_DP: f32 = 28.0;

/// 触发位置/尺寸 FLIP 补间的最小几何变化阈值（dp）。
const GEOMETRY_EPSILON_DP: f32 = 0.5;

/// 判定缩放非等比差异的最小比例阈值。
const SCALE_EPSILON: f32 = 1e-3;

/// 判定速度非零的最小阈值。
const VELOCITY_EPSILON: f32 = 1e-3;

/// 防止极端卡顿或异常输入导致速度发散的限幅上限。
const MAX_CHANNEL_VELOCITY: f32 = 12_000.0;

/// 布局主轴方向（决定视口外条目滑入 `±28dp` 的方向）。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum LayoutTransitionAxis {
    /// 纵向主轴（列表、表格、树、纵向网格默认）。
    #[default]
    Vertical,
    /// 横向主轴（横向卡片条、标签栏、横向网格）。
    Horizontal,
}

/// 新出现条目的入场来源提示。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum LayoutEnterHint {
    /// 自动推导：若上一帧基线中存在且不可见，按原位置相对当前位置推导视口外滑入方向；
    /// 否则视为真实新增项执行轻缩放淡入（`0.94 → 1.0`）。
    #[default]
    Auto,
    /// 强制视为真实新增项（`0.94 → 1.0` 轻缩放 + 淡入）。
    New,
    /// 强制视为从主轴起点侧（上方/左侧）视口外滑入（`-28dp → 0` + 淡入）。
    OffscreenFromStart,
    /// 强制视为从主轴终点侧（下方/右侧）视口外滑入（`+28dp → 0` + 淡入）。
    OffscreenFromEnd,
}

/// FLIP 布局过渡配置参数（定长 `Copy`）。
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct LayoutTransitionOptions {
    /// 布局主轴方向（默认 [`LayoutTransitionAxis::Vertical`]）。
    pub axis: LayoutTransitionAxis,
    /// 单容器最大活跃过渡条目数（硬钳制至 `<= MAX_ANIMATED_ITEMS`）。
    pub max_animated_items: usize,
    /// 相邻条目的错峰步进时长（秒；默认 `0.0` 即零错峰）。
    pub stagger_step_secs: f32,
    /// 批量错峰最大总延迟（秒；硬钳制至 `0.0..=MAX_STAGGER_SECS`）。
    pub max_stagger_secs: f32,
    /// 视口外条目滑入距离（dp，默认 `28.0`）。
    pub offscreen_slide_dp: f32,
    /// 是否启用新进条目入场过渡（默认 `true`）。
    pub enable_enter: bool,
    /// 是否启用退场条目 Ghost 过渡（默认 `true`）。
    pub enable_exit: bool,
    /// 是否启用非等比尺寸插值（默认 `false`：仅执行纯位移 Translate FLIP，避免卡片/文本拉伸变形；
    /// 需显式 opt-in 开启）。
    pub enable_size_interpolation: bool,
}

impl Default for LayoutTransitionOptions {
    fn default() -> Self {
        Self {
            axis: LayoutTransitionAxis::Vertical,
            max_animated_items: MAX_ANIMATED_ITEMS,
            stagger_step_secs: 0.0,
            max_stagger_secs: 0.0,
            offscreen_slide_dp: OFFSCREEN_SLIDE_DISTANCE_DP,
            enable_enter: true,
            enable_exit: true,
            enable_size_interpolation: false,
        }
    }
}

impl LayoutTransitionOptions {
    /// 钳制后的有效最大并发过渡条目数（`0..=MAX_ANIMATED_ITEMS`）。
    #[must_use]
    pub const fn effective_max_items(self) -> usize {
        if self.max_animated_items > MAX_ANIMATED_ITEMS {
            MAX_ANIMATED_ITEMS
        } else {
            self.max_animated_items
        }
    }

    /// 钳制后的有效错峰上限（秒，`0.0..=MAX_STAGGER_SECS`）。
    #[must_use]
    pub fn effective_max_stagger_secs(self) -> f32 {
        if self.max_stagger_secs.is_finite() {
            self.max_stagger_secs.clamp(0.0, MAX_STAGGER_SECS)
        } else {
            0.0
        }
    }

    /// 钳制后的单步错峰时长（秒，`>= 0.0`）。
    #[must_use]
    pub fn effective_stagger_step_secs(self) -> f32 {
        if self.stagger_step_secs.is_finite() && self.stagger_step_secs > 0.0 {
            self.stagger_step_secs
        } else {
            0.0
        }
    }

    /// 钳制后的视口外滑入距离（dp，`>= 0.0`）。
    #[must_use]
    pub fn effective_offscreen_slide_dp(self) -> f32 {
        if self.offscreen_slide_dp.is_finite() && self.offscreen_slide_dp > 0.0 {
            self.offscreen_slide_dp
        } else {
            0.0
        }
    }

    /// 计算第 `rank` 个并发过渡条目的错峰延迟（秒，严格 `<= MAX_STAGGER_SECS`）。
    #[must_use]
    pub fn stagger_delay_for_rank(self, rank: usize) -> f32 {
        let step = self.effective_stagger_step_secs();
        let max_stagger = self.effective_max_stagger_secs();
        if step <= 0.0 || max_stagger <= 0.0 {
            return 0.0;
        }
        (rank as f32 * step).min(max_stagger)
    }
}

/// 单帧输入给状态机的条目布局快照（容器局部坐标，已扣除滚动偏移）。
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct LayoutItemSnapshot {
    /// 跨帧稳定的业务键（严禁使用裸 `NodeId` 或虚拟化槽位下标）。
    pub key: u64,
    /// 容器局部坐标系下的终态矩形（`Last`）。
    pub rect: Rect,
    /// 该条目当前是否处于可视视口内（用于超 96 项时视口可见优先截断与视口外滑入判定）。
    pub visible: bool,
    /// 可选的新进入场来源提示（默认 [`LayoutEnterHint::Auto`]）。
    pub enter_hint: LayoutEnterHint,
}

impl LayoutItemSnapshot {
    /// 构造默认自动入场提示的条目快照。
    #[must_use]
    pub const fn new(key: u64, rect: Rect, visible: bool) -> Self {
        Self {
            key,
            rect,
            visible,
            enter_hint: LayoutEnterHint::Auto,
        }
    }

    /// 附加显式入场来源提示。
    #[must_use]
    pub const fn with_enter_hint(mut self, enter_hint: LayoutEnterHint) -> Self {
        self.enter_hint = enter_hint;
        self
    }
}

/// 过渡条目当前的过渡类型。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum LayoutTransitionKind {
    /// 位置和/或尺寸重排 FLIP 插值。
    Reorder,
    /// 真实新增项入场（`0.94 → 1.0` 缩放 + `0.0 → 1.0` 淡入）。
    EnterNew,
    /// 视口外条目因重排滑入可视区（主轴 `±28dp` + `0.0 → 1.0` 淡入）。
    EnterOffscreen,
    /// 消失条目只读 Ghost 退场（`120ms Accelerate`、`1.0 → 0.94` 缩放 + `1.0 → 0.0` 淡出）。
    Exit,
}

/// 单个条目当前帧的视觉逆变换与不透明度（锚定在目标矩形左上角 `target_rect.origin`）。
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct LayoutItemTransform {
    /// 相对目标矩形左上角的 X 视觉偏移（dp）。
    pub offset_x: f32,
    /// 相对目标矩形左上角的 Y 视觉偏移（dp）。
    pub offset_y: f32,
    /// 相对目标矩形宽度的 X 缩放系数。
    pub scale_x: f32,
    /// 相对目标矩形高度的 Y 缩放系数。
    pub scale_y: f32,
    /// 当前不透明度（`0.0..=1.0`）。
    pub opacity: f32,
}

impl Default for LayoutItemTransform {
    fn default() -> Self {
        Self::IDENTITY
    }
}

impl LayoutItemTransform {
    /// 恒等变换（无位移、无缩放、完全不透明）。
    pub const IDENTITY: Self = Self {
        offset_x: 0.0,
        offset_y: 0.0,
        scale_x: 1.0,
        scale_y: 1.0,
        opacity: 1.0,
    };

    /// 返回该变换是否已处于视觉恒等态（无需向渲染管线注入额外 Transform/Opacity）。
    #[must_use]
    pub fn is_identity(self) -> bool {
        self.offset_x.abs() <= 1e-3
            && self.offset_y.abs() <= 1e-3
            && (self.scale_x - 1.0).abs() <= 1e-4
            && (self.scale_y - 1.0).abs() <= 1e-4
            && (self.opacity - 1.0).abs() <= 1e-4
    }

    /// 仅包含恒等空间变换（允许非 1.0 不透明度）。
    #[must_use]
    pub fn is_spatial_identity(self) -> bool {
        self.offset_x.abs() <= 1e-3
            && self.offset_y.abs() <= 1e-3
            && (self.scale_x - 1.0).abs() <= 1e-4
            && (self.scale_y - 1.0).abs() <= 1e-4
    }

    /// 围绕 `target_rect.origin` 构建用于 GPU 提交的 2D 仿射变换。
    ///
    /// 将 `target_rect` 映射为：
    /// - 左上角 `target_rect.origin + (offset_x, offset_y)`
    /// - 尺寸 `(target_rect.width() * scale_x, target_rect.height() * scale_y)`
    #[must_use]
    pub fn to_affine_around_rect(self, target_rect: Rect) -> Affine2 {
        Affine2::around(
            target_rect.origin,
            Vec2::new(self.scale_x, self.scale_y),
            0.0,
            Vec2::new(self.offset_x, self.offset_y),
        )
    }

    /// 计算将此变换作用于 `target_rect` 后的当前视觉矩形。
    #[must_use]
    pub fn visual_rect(self, target_rect: Rect) -> Rect {
        Rect::new(
            target_rect.origin.x + self.offset_x,
            target_rect.origin.y + self.offset_y,
            (target_rect.size.x * self.scale_x).max(0.0),
            (target_rect.size.y * self.scale_y).max(0.0),
        )
    }
}

/// 单个正在退场的 Ghost 条目视图。
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct ExitingLayoutItem {
    /// 业务键。
    pub key: u64,
    /// 退场前最后一次采样的容器局部矩形。
    pub local_rect: Rect,
    /// 当前帧退场视觉变换与不透明度。
    pub transform: LayoutItemTransform,
}

/// 单帧步进结果（供运行时驱动 Tier 1 `DirtyFlags::PAINT` 与 ADR-0107 收敛停表）。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct LayoutTransitionStepResult {
    /// 步进完成后是否仍有未收敛的活跃过渡或退场 Ghost。
    pub active: bool,
    /// 本帧是否恰好完成全部过渡并收敛至静止（宿主应渲染最后一帧以落位并释放 Ghost，随后停表）。
    pub converged_this_frame: bool,
    /// 本帧是否有任意条目的视觉值发生推进或落位。
    pub any_changed: bool,
}

/// 单个 1D 通道的缓动 / 保速 Hermite 曲线（目标恒为 `0.0`）。
#[derive(Copy, Clone, Debug, PartialEq)]
struct ScalarChannel {
    /// 初始偏移量（`t = 0` 时的值，终点为 `0.0`）。
    start: f32,
    /// 初始瞬时速度（单位/秒；为 `0.0` 时走精确 Fluent `EasingToken`，非零时走 Cubic Hermite 连续导数衔接）。
    start_vel: f32,
}

#[inline]
fn is_finite_rect(rect: Rect) -> bool {
    rect.origin.x.is_finite()
        && rect.origin.y.is_finite()
        && rect.size.x.is_finite()
        && rect.size.y.is_finite()
}

impl ScalarChannel {
    #[inline]
    fn needs_easing_derivative(self) -> bool {
        self.start.is_finite()
            && self.start_vel.is_finite()
            && self.start != 0.0
            && self.start_vel.abs() <= VELOCITY_EPSILON
    }

    #[inline]
    fn sample_with_cached_easing(
        self,
        s: f32,
        duration: f32,
        eased: f32,
        de_ds: f32,
    ) -> (f32, f32) {
        if !self.start.is_finite()
            || !self.start_vel.is_finite()
            || !duration.is_finite()
            || duration <= 1e-6
            || (self.start == 0.0 && self.start_vel == 0.0)
        {
            return (0.0, 0.0);
        }
        if self.start_vel.abs() <= VELOCITY_EPSILON {
            let value = self.start * (1.0 - eased);
            let vel =
                (-self.start * de_ds / duration).clamp(-MAX_CHANNEL_VELOCITY, MAX_CHANNEL_VELOCITY);
            (value, vel)
        } else {
            // Cubic Hermite: H(0) = start, H'(0) = start_vel, H(1) = 0, H'(1) = 0.
            let s2 = s * s;
            let s3 = s2 * s;
            let h00 = 2.0 * s3 - 3.0 * s2 + 1.0;
            let h10 = s3 - 2.0 * s2 + s;
            let value = h00 * self.start + h10 * (self.start_vel * duration);
            let dh00_ds = 6.0 * s2 - 6.0 * s;
            let dh10_ds = 3.0 * s2 - 4.0 * s + 1.0;
            let vel = ((dh00_ds * self.start) / duration + dh10_ds * self.start_vel)
                .clamp(-MAX_CHANNEL_VELOCITY, MAX_CHANNEL_VELOCITY);
            (value, vel)
        }
    }
}

/// 单条活跃 FLIP / 入场 / 退场动画记录（纯 `Copy` 数据）。
#[derive(Copy, Clone, Debug)]
struct ActiveItemAnim {
    key: u64,
    kind: LayoutTransitionKind,
    /// 对应基线矩形（对 `Exit` 为退场前最后矩形，对其余为当前 `Last` 矩形）。
    target_rect: Rect,
    dx: ScalarChannel,
    dy: ScalarChannel,
    /// `scale_x - target_scale_x` 偏移通道（对非退场项 `target_scale_x == 1.0`，对退场项为 `EXIT_TARGET_SCALE`）。
    dsx: ScalarChannel,
    dsy: ScalarChannel,
    target_scale: f32,
    start_opacity: f32,
    target_opacity: f32,
    easing: EasingToken,
    delay: f32,
    duration: f32,
    elapsed: f32,
    /// 当前缓存的视觉变换与各通道瞬时速度（供 `transform()` O(1) 读取及中途重设目标保速）。
    current: LayoutItemTransform,
    vel_x: f32,
    vel_y: f32,
    vel_sx: f32,
    vel_sy: f32,
}

impl ActiveItemAnim {
    fn sample_at(&mut self) {
        let local_t = self.elapsed - self.delay;
        if local_t <= 0.0 {
            let sx = (self.target_scale + self.dsx.start).clamp(0.05, 8.0);
            let sy = (self.target_scale + self.dsy.start).clamp(0.05, 8.0);
            self.current = LayoutItemTransform {
                offset_x: self.dx.start,
                offset_y: self.dy.start,
                scale_x: sx,
                scale_y: sy,
                opacity: self.start_opacity.clamp(0.0, 1.0),
            };
            self.vel_x = self.dx.start_vel;
            self.vel_y = self.dy.start_vel;
            self.vel_sx = self.dsx.start_vel;
            self.vel_sy = self.dsy.start_vel;
            return;
        }
        if self.duration <= 1e-6 || local_t >= self.duration {
            let final_offset_x = if self.kind == LayoutTransitionKind::Exit {
                self.target_rect.size.x * (1.0 - self.target_scale) * 0.5
            } else {
                0.0
            };
            let final_offset_y = if self.kind == LayoutTransitionKind::Exit {
                self.target_rect.size.y * (1.0 - self.target_scale) * 0.5
            } else {
                0.0
            };
            self.current = LayoutItemTransform {
                offset_x: final_offset_x,
                offset_y: final_offset_y,
                scale_x: self.target_scale,
                scale_y: self.target_scale,
                opacity: self.target_opacity.clamp(0.0, 1.0),
            };
            self.vel_x = 0.0;
            self.vel_y = 0.0;
            self.vel_sx = 0.0;
            self.vel_sy = 0.0;
            return;
        }

        let u = (local_t / self.duration).clamp(0.0, 1.0);
        let e = self.easing.sample(u);
        let opacity =
            (self.start_opacity + (self.target_opacity - self.start_opacity) * e).clamp(0.0, 1.0);

        if self.kind == LayoutTransitionKind::Exit {
            // 退场项绕自身中心从 1.0 缩至 EXIT_TARGET_SCALE（0.94）并淡出至 0.0。
            let s = (1.0 + (self.target_scale - 1.0) * e).clamp(0.05, 8.0);
            let ox = self.target_rect.size.x * (1.0 - s) * 0.5;
            let oy = self.target_rect.size.y * (1.0 - s) * 0.5;
            self.current = LayoutItemTransform {
                offset_x: ox,
                offset_y: oy,
                scale_x: s,
                scale_y: s,
                opacity,
            };
            self.vel_x = 0.0;
            self.vel_y = 0.0;
            self.vel_sx = 0.0;
            self.vel_sy = 0.0;
            return;
        }

        // 共享本帧已求值的 eased，并在至少存在一个零初速非零通道时仅计算一次数值导数。
        let de_ds = if self.dx.needs_easing_derivative()
            || self.dy.needs_easing_derivative()
            || self.dsx.needs_easing_derivative()
            || self.dsy.needs_easing_derivative()
        {
            let du = 0.001_f32;
            let u0 = (u - du).max(0.0);
            let u1 = (u + du).min(1.0);
            (self.easing.sample(u1) - self.easing.sample(u0)) / (u1 - u0).max(1e-5)
        } else {
            0.0
        };
        let (ox, vx) = self
            .dx
            .sample_with_cached_easing(u, self.duration, e, de_ds);
        let (oy, vy) = self
            .dy
            .sample_with_cached_easing(u, self.duration, e, de_ds);
        let (dsx, vsx) = self
            .dsx
            .sample_with_cached_easing(u, self.duration, e, de_ds);
        let (dsy, vsy) = self
            .dsy
            .sample_with_cached_easing(u, self.duration, e, de_ds);
        self.current = LayoutItemTransform {
            offset_x: ox,
            offset_y: oy,
            scale_x: (self.target_scale + dsx).clamp(0.05, 8.0),
            scale_y: (self.target_scale + dsy).clamp(0.05, 8.0),
            opacity,
        };
        self.vel_x = vx;
        self.vel_y = vy;
        self.vel_sx = vsx;
        self.vel_sy = vsy;
    }

    #[inline]
    fn is_finished(&self) -> bool {
        self.duration <= 1e-6 || self.elapsed >= self.delay + self.duration
    }
}

/// 基线记录（上一帧容器局部坐标与可视状态）。
#[derive(Copy, Clone, Debug, PartialEq)]
struct BaselineEntry {
    rect: Rect,
    visible: bool,
}

/// 候选过渡分类（用于 reconcile 阶段收集并按视口可见优先截断至 96 项）。
#[derive(Copy, Clone, Debug)]
struct CandidateTransition {
    key: u64,
    visible: bool,
    kind: LayoutTransitionKind,
    target_rect: Rect,
    start_dx: f32,
    start_dy: f32,
    start_dsx: f32,
    start_dsy: f32,
    vel_x: f32,
    vel_y: f32,
    vel_sx: f32,
    vel_sy: f32,
    start_opacity: f32,
    target_opacity: f32,
    target_scale: f32,
    token: MotionToken,
}

/// 单容器纯数据 FLIP 布局过渡状态机。
///
/// 零平台依赖、零渲染依赖；`step()` 热路径零堆分配。
#[derive(Clone, Debug, Default)]
pub struct LayoutTransitionState {
    initialized: bool,
    baselines: HashMap<u64, BaselineEntry>,
    active_items: Vec<ActiveItemAnim>,
    exiting_items: Vec<ActiveItemAnim>,
    /// 复用暂存缓冲，避免 `reconcile` 稳态帧重复堆分配。
    seen_scratch: HashMap<u64, usize>,
    candidates_scratch: Vec<CandidateTransition>,
}

impl LayoutTransitionState {
    /// 创建尚未建立基线的空状态机（首帧自动 `snap_baseline` 不触发动画）。
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// 返回当前是否存在任意未收敛的活跃重排/入场/退场过渡。
    #[must_use]
    pub fn is_animating(&self) -> bool {
        !self.active_items.is_empty() || !self.exiting_items.is_empty()
    }

    /// 返回当前活跃的在场过渡条目数（重排 + 入场）。
    #[must_use]
    pub fn active_item_count(&self) -> usize {
        self.active_items.len()
    }

    /// 返回当前活跃的退场 Ghost 条目数。
    #[must_use]
    pub fn exiting_item_count(&self) -> usize {
        self.exiting_items.len()
    }

    /// 返回当前活跃过渡总数（在场 + 退场，恒 `<= MAX_ANIMATED_ITEMS`）。
    #[must_use]
    pub fn total_animated_count(&self) -> usize {
        self.active_items.len() + self.exiting_items.len()
    }

    /// 查询指定业务键当前帧的 FLIP 变换与不透明度（未在动画中时返回 `None`）。
    #[must_use]
    pub fn item_transform(&self, key: u64) -> Option<LayoutItemTransform> {
        self.active_items
            .iter()
            .find(|anim| anim.key == key)
            .map(|anim| anim.current)
    }

    /// 查询指定业务键当前的过渡类型（用于调试与单测验证）。
    #[must_use]
    pub fn item_transition_kind(&self, key: u64) -> Option<LayoutTransitionKind> {
        self.active_items
            .iter()
            .find(|anim| anim.key == key)
            .map(|anim| anim.kind)
    }

    /// 查询指定业务键当前的瞬时像素速度 `(vx, vy)`（用于单测验证中途重设目标保速）。
    #[must_use]
    pub fn item_velocity(&self, key: u64) -> Option<Vec2> {
        self.active_items
            .iter()
            .find(|anim| anim.key == key)
            .map(|anim| Vec2::new(anim.vel_x, anim.vel_y))
    }

    /// 查询指定业务键当前的错峰延迟（秒）。
    #[must_use]
    pub fn item_delay(&self, key: u64) -> Option<f32> {
        self.active_items
            .iter()
            .find(|anim| anim.key == key)
            .map(|anim| anim.delay)
    }

    /// 判断指定业务键当前是否位于基线在场集合中。
    #[must_use]
    pub fn contains_baseline_key(&self, key: u64) -> bool {
        self.baselines.contains_key(&key)
    }

    /// 判断指定业务键当前是否正处于退场 Ghost 动画中。
    #[must_use]
    pub fn is_exiting_key(&self, key: u64) -> bool {
        self.exiting_items.iter().any(|anim| anim.key == key)
    }

    /// 遍历当前正在退场的 Ghost 条目。
    pub fn exiting_items(&self) -> impl Iterator<Item = ExitingLayoutItem> + '_ {
        self.exiting_items.iter().map(|anim| ExitingLayoutItem {
            key: anim.key,
            local_rect: anim.target_rect,
            transform: anim.current,
        })
    }

    /// 0ms 瞬切同步最新基线并立即清空全部活跃过渡与退场 Ghost。
    ///
    /// 用于首帧挂载、滚动偏移变更、`dataset_epoch` 换代、`suppressed == true`、
    /// 容器 Resize、手动拖拽提交帧及 `reduced_motion` / 分类关闭。
    pub fn snap_baseline(&mut self, items: &[LayoutItemSnapshot]) {
        self.initialized = true;
        self.active_items.clear();
        self.exiting_items.clear();
        self.baselines.clear();
        self.baselines.reserve(items.len());
        for item in items {
            self.baselines.insert(
                item.key,
                BaselineEntry {
                    rect: item.rect,
                    visible: item.visible,
                },
            );
        }
    }

    /// 仅清空活跃动画与退场 Ghost（保留已初始化标记与基线）。
    pub fn clear_active(&mut self) {
        self.active_items.clear();
        self.exiting_items.clear();
    }

    /// 对账本帧容器局部坐标快照，计算 `First / Last / Invert` 并启动/重设 FLIP 过渡。
    ///
    /// - 首次调用、`!policy.effective_enabled(MotionCategory::LayoutTransition)` 时 0ms 瞬切同步基线；
    /// - 若本帧条目集合与几何相对基线均未变化，则不扰动正在进行的过渡；
    /// - 若单帧需过渡条目超过 `options.effective_max_items()`（上限 `MAX_ANIMATED_ITEMS = 96`），
    ///   按**视口可见优先**截断，超额条目直接 0ms 瞬切落位。
    pub fn reconcile(
        &mut self,
        items: &[LayoutItemSnapshot],
        options: LayoutTransitionOptions,
        policy: MotionPolicy,
    ) {
        if !self.initialized || !policy.effective_enabled(MotionCategory::LayoutTransition) {
            self.snap_baseline(items);
            return;
        }

        let max_items = options.effective_max_items();
        if max_items == 0 {
            self.snap_baseline(items);
            return;
        }

        let reorder_secs = MotionToken::LayoutReorder.effective_secs(policy);
        let enter_secs = MotionToken::LayoutEnter.effective_secs(policy);
        let exit_secs = MotionToken::LayoutExit.effective_secs(policy);
        if reorder_secs <= 1e-6 && enter_secs <= 1e-6 && exit_secs <= 1e-6 {
            self.snap_baseline(items);
            return;
        }

        self.seen_scratch.clear();
        self.seen_scratch.reserve(items.len());
        for (idx, item) in items.iter().enumerate() {
            self.seen_scratch.insert(item.key, idx);
        }

        self.candidates_scratch.clear();
        let mut any_reconcile_change = false;

        // 1. 检视本帧在场条目：位移/尺寸变更、新增或从视口外滑入。
        for item in items {
            if !is_finite_rect(item.rect) {
                any_reconcile_change = true;
                continue;
            }
            if let Some(&prev) = self.baselines.get(&item.key) {
                if !is_finite_rect(prev.rect) {
                    any_reconcile_change = true;
                    continue;
                }
                let dx_base = prev.rect.origin.x - item.rect.origin.x;
                let dy_base = prev.rect.origin.y - item.rect.origin.y;
                let dw_base = (prev.rect.size.x - item.rect.size.x).abs();
                let dh_base = (prev.rect.size.y - item.rect.size.y).abs();
                let geom_changed = dx_base.abs() > GEOMETRY_EPSILON_DP
                    || dy_base.abs() > GEOMETRY_EPSILON_DP
                    || (options.enable_size_interpolation
                        && (dw_base > GEOMETRY_EPSILON_DP || dh_base > GEOMETRY_EPSILON_DP));

                // 从视口外变为视口内且几何发生重排：按主轴 ±28dp 短距滑入 + 淡入。
                if !prev.visible && item.visible && geom_changed && options.enable_enter {
                    any_reconcile_change = true;
                    let slide = options.effective_offscreen_slide_dp();
                    let (start_dx, start_dy) = match options.axis {
                        LayoutTransitionAxis::Vertical => {
                            let dir = if prev.rect.origin.y >= item.rect.origin.y {
                                1.0
                            } else {
                                -1.0
                            };
                            (0.0, dir * slide)
                        }
                        LayoutTransitionAxis::Horizontal => {
                            let dir = if prev.rect.origin.x >= item.rect.origin.x {
                                1.0
                            } else {
                                -1.0
                            };
                            (dir * slide, 0.0)
                        }
                    };
                    self.candidates_scratch.push(CandidateTransition {
                        key: item.key,
                        visible: true,
                        kind: LayoutTransitionKind::EnterOffscreen,
                        target_rect: item.rect,
                        start_dx,
                        start_dy,
                        start_dsx: 0.0,
                        start_dsy: 0.0,
                        vel_x: 0.0,
                        vel_y: 0.0,
                        vel_sx: 0.0,
                        vel_sy: 0.0,
                        start_opacity: 0.0,
                        target_opacity: 1.0,
                        target_scale: 1.0,
                        token: MotionToken::LayoutEnter,
                    });
                    continue;
                }

                if geom_changed && reorder_secs > 1e-6 {
                    any_reconcile_change = true;
                    // 若该条目正处于中途动画，基于当前视觉矩形与瞬时速度重设目标（保速不跳变）。
                    let (visual_rect, vx, vy, vsx, vsy, cur_opacity) = if let Some(existing) =
                        self.active_items.iter().find(|a| a.key == item.key)
                    {
                        (
                            existing.current.visual_rect(existing.target_rect),
                            existing.vel_x,
                            existing.vel_y,
                            existing.vel_sx,
                            existing.vel_sy,
                            existing.current.opacity,
                        )
                    } else {
                        (prev.rect, 0.0, 0.0, 0.0, 0.0, 1.0)
                    };

                    let start_dx = visual_rect.origin.x - item.rect.origin.x;
                    let start_dy = visual_rect.origin.y - item.rect.origin.y;
                    let (start_dsx, start_dsy) = if options.enable_size_interpolation {
                        let sx = if item.rect.size.x > 1e-3 && visual_rect.size.x > 1e-3 {
                            (visual_rect.size.x / item.rect.size.x).clamp(0.1, 8.0)
                        } else {
                            1.0
                        };
                        let sy = if item.rect.size.y > 1e-3 && visual_rect.size.y > 1e-3 {
                            (visual_rect.size.y / item.rect.size.y).clamp(0.1, 8.0)
                        } else {
                            1.0
                        };
                        (
                            if (sx - 1.0).abs() > SCALE_EPSILON {
                                sx - 1.0
                            } else {
                                0.0
                            },
                            if (sy - 1.0).abs() > SCALE_EPSILON {
                                sy - 1.0
                            } else {
                                0.0
                            },
                        )
                    } else {
                        (0.0, 0.0)
                    };

                    self.candidates_scratch.push(CandidateTransition {
                        key: item.key,
                        visible: item.visible || prev.visible,
                        kind: LayoutTransitionKind::Reorder,
                        target_rect: item.rect,
                        start_dx,
                        start_dy,
                        start_dsx,
                        start_dsy,
                        vel_x: vx,
                        vel_y: vy,
                        vel_sx: vsx,
                        vel_sy: vsy,
                        start_opacity: cur_opacity,
                        target_opacity: 1.0,
                        target_scale: 1.0,
                        token: MotionToken::LayoutReorder,
                    });
                }
            } else {
                // 本帧新出现的条目：检查是否正在退场中重现，或按 enter_hint 区分新增/视口外滑入。
                any_reconcile_change = true;
                if let Some(exit_pos) = self.exiting_items.iter().position(|e| e.key == item.key) {
                    let exiting = self.exiting_items.swap_remove(exit_pos);
                    if reorder_secs > 1e-6 {
                        let vis = exiting.current.visual_rect(exiting.target_rect);
                        let sx = if options.enable_size_interpolation
                            && item.rect.size.x > 1e-3
                            && vis.size.x > 1e-3
                        {
                            (vis.size.x / item.rect.size.x).clamp(0.1, 8.0)
                        } else {
                            1.0
                        };
                        let sy = if options.enable_size_interpolation
                            && item.rect.size.y > 1e-3
                            && vis.size.y > 1e-3
                        {
                            (vis.size.y / item.rect.size.y).clamp(0.1, 8.0)
                        } else {
                            1.0
                        };
                        self.candidates_scratch.push(CandidateTransition {
                            key: item.key,
                            visible: item.visible,
                            kind: LayoutTransitionKind::Reorder,
                            target_rect: item.rect,
                            start_dx: vis.origin.x - item.rect.origin.x,
                            start_dy: vis.origin.y - item.rect.origin.y,
                            start_dsx: sx - 1.0,
                            start_dsy: sy - 1.0,
                            vel_x: 0.0,
                            vel_y: 0.0,
                            vel_sx: 0.0,
                            vel_sy: 0.0,
                            start_opacity: exiting.current.opacity,
                            target_opacity: 1.0,
                            target_scale: 1.0,
                            token: MotionToken::LayoutReorder,
                        });
                    }
                } else if options.enable_enter && enter_secs > 1e-6 {
                    let slide = options.effective_offscreen_slide_dp();
                    let (kind, start_dx, start_dy, start_ds) = match item.enter_hint {
                        LayoutEnterHint::OffscreenFromStart => {
                            let (dx, dy) = match options.axis {
                                LayoutTransitionAxis::Vertical => (0.0, -slide),
                                LayoutTransitionAxis::Horizontal => (-slide, 0.0),
                            };
                            (LayoutTransitionKind::EnterOffscreen, dx, dy, 0.0)
                        }
                        LayoutEnterHint::OffscreenFromEnd => {
                            let (dx, dy) = match options.axis {
                                LayoutTransitionAxis::Vertical => (0.0, slide),
                                LayoutTransitionAxis::Horizontal => (slide, 0.0),
                            };
                            (LayoutTransitionKind::EnterOffscreen, dx, dy, 0.0)
                        }
                        LayoutEnterHint::Auto | LayoutEnterHint::New => {
                            let ds = ENTER_INITIAL_SCALE - 1.0;
                            let ox = item.rect.size.x * (1.0 - ENTER_INITIAL_SCALE) * 0.5;
                            let oy = item.rect.size.y * (1.0 - ENTER_INITIAL_SCALE) * 0.5;
                            (LayoutTransitionKind::EnterNew, ox, oy, ds)
                        }
                    };
                    self.candidates_scratch.push(CandidateTransition {
                        key: item.key,
                        visible: item.visible,
                        kind,
                        target_rect: item.rect,
                        start_dx,
                        start_dy,
                        start_dsx: start_ds,
                        start_dsy: start_ds,
                        vel_x: 0.0,
                        vel_y: 0.0,
                        vel_sx: 0.0,
                        vel_sy: 0.0,
                        start_opacity: 0.0,
                        target_opacity: 1.0,
                        target_scale: 1.0,
                        token: MotionToken::LayoutEnter,
                    });
                }
            }
        }

        // 2. 检视本帧消失的条目：转为只读 Ghost 退场（120ms Accelerate，1.0 → 0.94，opacity 1.0 → 0.0）。
        for (&old_key, &old_entry) in &self.baselines {
            if !self.seen_scratch.contains_key(&old_key) {
                any_reconcile_change = true;
                // 若正在场内动画中消失，移除其活跃条目。
                if let Some(pos) = self.active_items.iter().position(|a| a.key == old_key) {
                    self.active_items.swap_remove(pos);
                }
                if options.enable_exit
                    && exit_secs > 1e-6
                    && old_entry.visible
                    && !self.exiting_items.iter().any(|e| e.key == old_key)
                {
                    self.candidates_scratch.push(CandidateTransition {
                        key: old_key,
                        visible: true,
                        kind: LayoutTransitionKind::Exit,
                        target_rect: old_entry.rect,
                        start_dx: 0.0,
                        start_dy: 0.0,
                        start_dsx: 1.0 - EXIT_TARGET_SCALE,
                        start_dsy: 1.0 - EXIT_TARGET_SCALE,
                        vel_x: 0.0,
                        vel_y: 0.0,
                        vel_sx: 0.0,
                        vel_sy: 0.0,
                        start_opacity: 1.0,
                        target_opacity: 0.0,
                        target_scale: EXIT_TARGET_SCALE,
                        token: MotionToken::LayoutExit,
                    });
                }
            }
        }

        // 3. 更新基线表为本帧快照。
        if any_reconcile_change {
            self.baselines.clear();
            for item in items {
                self.baselines.insert(
                    item.key,
                    BaselineEntry {
                        rect: item.rect,
                        visible: item.visible,
                    },
                );
            }
        } else {
            // 仅刷新可见性标记（不触碰正在进行的动画）。
            for item in items {
                if let Some(entry) = self.baselines.get_mut(&item.key) {
                    entry.visible = item.visible;
                }
            }
            return;
        }

        if self.candidates_scratch.is_empty() {
            return;
        }

        // 4. 视口可见优先稳定排序，并按 `max_items <= MAX_ANIMATED_ITEMS (96)` 截断。
        self.candidates_scratch
            .sort_by_key(|c| if c.visible { 0u8 } else { 1u8 });

        // 移除与新候选重复键的旧活跃动画，避免重复占用预算。
        if !self.active_items.is_empty() {
            for cand in &self.candidates_scratch {
                if let Some(pos) = self.active_items.iter().position(|a| a.key == cand.key) {
                    self.active_items.swap_remove(pos);
                }
            }
        }

        let remaining_budget = max_items.saturating_sub(self.total_animated_count());
        let batch_count = self.candidates_scratch.len().min(remaining_budget);

        for (rank, cand) in self.candidates_scratch.iter().take(batch_count).enumerate() {
            let duration = cand.token.effective_secs(policy);
            if duration <= 1e-6 {
                continue;
            }
            let delay = if cand.kind == LayoutTransitionKind::Exit {
                0.0
            } else {
                options.stagger_delay_for_rank(rank)
            };
            let mut anim = ActiveItemAnim {
                key: cand.key,
                kind: cand.kind,
                target_rect: cand.target_rect,
                dx: ScalarChannel {
                    start: cand.start_dx,
                    start_vel: cand.vel_x,
                },
                dy: ScalarChannel {
                    start: cand.start_dy,
                    start_vel: cand.vel_y,
                },
                dsx: ScalarChannel {
                    start: cand.start_dsx,
                    start_vel: cand.vel_sx,
                },
                dsy: ScalarChannel {
                    start: cand.start_dsy,
                    start_vel: cand.vel_sy,
                },
                target_scale: cand.target_scale,
                start_opacity: cand.start_opacity,
                target_opacity: cand.target_opacity,
                easing: cand.token.easing(),
                delay,
                duration,
                elapsed: 0.0,
                current: LayoutItemTransform::IDENTITY,
                vel_x: cand.vel_x,
                vel_y: cand.vel_y,
                vel_sx: cand.vel_sx,
                vel_sy: cand.vel_sy,
            };
            anim.sample_at();
            if cand.kind == LayoutTransitionKind::Exit {
                self.exiting_items.push(anim);
            } else {
                self.active_items.push(anim);
            }
        }
    }

    /// 推进所有活跃 FLIP 与退场 Ghost 动画（热路径零堆分配）。
    ///
    /// - 若 `policy` 关闭了动画总开关、`reduced_motion == true` 或 `LayoutTransition` 分类关闭，
    ///   立即瞬切收敛并清空全部活跃条目与 Ghost；
    /// - 在精确收敛帧返回 `active == false, converged_this_frame == true, any_changed == true`，
    ///   后续静息帧严格返回 `active == false, converged_this_frame == false, any_changed == false`。
    pub fn step(&mut self, dt_secs: f32, policy: MotionPolicy) -> LayoutTransitionStepResult {
        let was_active = self.is_animating();
        if !was_active {
            return LayoutTransitionStepResult::default();
        }

        if !policy.effective_enabled(MotionCategory::LayoutTransition) {
            self.active_items.clear();
            self.exiting_items.clear();
            return LayoutTransitionStepResult {
                active: false,
                converged_this_frame: true,
                any_changed: true,
            };
        }

        let dt = if dt_secs.is_finite() && dt_secs > 0.0 {
            dt_secs
        } else {
            return LayoutTransitionStepResult {
                active: true,
                converged_this_frame: false,
                any_changed: false,
            };
        };

        let mut i = 0;
        while i < self.active_items.len() {
            let anim = &mut self.active_items[i];
            anim.elapsed += dt;
            anim.sample_at();
            if anim.is_finished() {
                self.active_items.swap_remove(i);
            } else {
                i += 1;
            }
        }

        let mut j = 0;
        while j < self.exiting_items.len() {
            let anim = &mut self.exiting_items[j];
            anim.elapsed += dt;
            anim.sample_at();
            if anim.is_finished() {
                self.exiting_items.swap_remove(j);
            } else {
                j += 1;
            }
        }

        let still_active = self.is_animating();
        LayoutTransitionStepResult {
            active: still_active,
            converged_this_frame: !still_active,
            any_changed: true,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tokens::CategoryMotionPolicy;

    fn rect(x: f32, y: f32, w: f32, h: f32) -> Rect {
        Rect::new(x, y, w, h)
    }

    #[test]
    fn first_mount_snaps_without_animating() {
        let mut st = LayoutTransitionState::new();
        let items = [
            LayoutItemSnapshot::new(1, rect(0.0, 0.0, 100.0, 40.0), true),
            LayoutItemSnapshot::new(2, rect(0.0, 48.0, 100.0, 40.0), true),
        ];
        st.reconcile(
            &items,
            LayoutTransitionOptions::default(),
            MotionPolicy::normal(),
        );
        assert!(!st.is_animating());
        assert_eq!(st.active_item_count(), 0);
        assert_eq!(st.exiting_item_count(), 0);
    }

    #[test]
    fn default_options_disable_size_interpolation_and_avoid_scale_distortion() {
        let default_opts = LayoutTransitionOptions::default();
        assert!(
            !default_opts.enable_size_interpolation,
            "LayoutTransitionOptions::default() must disable non-uniform size interpolation by default"
        );

        let mut st = LayoutTransitionState::new();
        let policy = MotionPolicy::normal();

        // 1. 纯尺寸变化（位置未变）：默认不触发 FLIP 缩放变形。
        st.reconcile(
            &[LayoutItemSnapshot::new(
                1,
                rect(0.0, 0.0, 320.0, 64.0),
                true,
            )],
            default_opts,
            policy,
        );
        st.reconcile(
            &[LayoutItemSnapshot::new(
                1,
                rect(0.0, 0.0, 320.0, 220.0),
                true,
            )],
            default_opts,
            policy,
        );
        assert!(
            !st.is_animating(),
            "pure size growth must not trigger FLIP scale distortion under default options"
        );

        // 2. 位置与尺寸同时变化：默认仅执行纯位移 Translate FLIP，scale_x/scale_y 恒为 1.0。
        st.reconcile(
            &[LayoutItemSnapshot::new(
                1,
                rect(0.0, 120.0, 320.0, 96.0),
                true,
            )],
            default_opts,
            policy,
        );
        assert!(st.is_animating());
        let t0 = st
            .item_transform(1)
            .expect("position change should animate");
        assert!((t0.offset_y - (-120.0)).abs() < 1e-3);
        assert!((t0.scale_x - 1.0).abs() < 1e-4);
        assert!((t0.scale_y - 1.0).abs() < 1e-4);
    }

    #[test]
    fn position_and_non_uniform_size_flip_interpolates_and_settles() {
        let mut st = LayoutTransitionState::new();
        let policy = MotionPolicy::normal();
        let opts = LayoutTransitionOptions {
            enable_size_interpolation: true,
            ..LayoutTransitionOptions::default()
        };

        // First: (0, 0, 100, 40)
        st.reconcile(
            &[LayoutItemSnapshot::new(
                1,
                rect(0.0, 0.0, 100.0, 40.0),
                true,
            )],
            opts,
            policy,
        );
        // Last: (120, 80, 200, 80) -> non-uniform/size change + position change
        let last = rect(120.0, 80.0, 200.0, 80.0);
        st.reconcile(&[LayoutItemSnapshot::new(1, last, true)], opts, policy);
        assert!(st.is_animating());
        assert_eq!(
            st.item_transition_kind(1),
            Some(LayoutTransitionKind::Reorder)
        );

        // t = 0: visual rect matches First exactly
        let t0 = st.item_transform(1).expect("item 1 should animate");
        assert!((t0.offset_x - (-120.0)).abs() < 1e-3);
        assert!((t0.offset_y - (-80.0)).abs() < 1e-3);
        assert!((t0.scale_x - 0.5).abs() < 1e-3);
        assert!((t0.scale_y - 0.5).abs() < 1e-3);
        let vis0 = t0.visual_rect(last);
        assert!((vis0.origin.x - 0.0).abs() < 1e-3);
        assert!((vis0.origin.y - 0.0).abs() < 1e-3);
        assert!((vis0.size.x - 100.0).abs() < 1e-3);
        assert!((vis0.size.y - 40.0).abs() < 1e-3);

        // Affine2 maps Last corners back to First corners at t = 0
        let affine0 = t0.to_affine_around_rect(last);
        let mapped_tl = affine0.apply(last.origin);
        let mapped_br = affine0.apply(last.origin + last.size);
        assert!((mapped_tl.x - 0.0).abs() < 1e-3);
        assert!((mapped_tl.y - 0.0).abs() < 1e-3);
        assert!((mapped_br.x - 100.0).abs() < 1e-3);
        assert!((mapped_br.y - 40.0).abs() < 1e-3);

        // Mid-flight (90ms of 180ms)
        let mid = st.step(0.09, policy);
        assert!(mid.active);
        assert!(!mid.converged_this_frame);
        assert!(mid.any_changed);
        let tm = st.item_transform(1).expect("mid-flight");
        assert!(tm.offset_x > -120.0 && tm.offset_x < 0.0);
        assert!(tm.scale_x > 0.5 && tm.scale_x < 1.0);

        // Exact convergence frame
        let done = st.step(0.10, policy);
        assert!(!done.active);
        assert!(done.converged_this_frame);
        assert!(done.any_changed);
        assert!(!st.is_animating());

        // Subsequent idle frame
        let idle = st.step(0.016, policy);
        assert!(!idle.active);
        assert!(!idle.converged_this_frame);
        assert!(!idle.any_changed);
    }

    #[test]
    fn mid_flight_retarget_preserves_velocity_and_converges() {
        let mut st = LayoutTransitionState::new();
        let policy = MotionPolicy::normal();
        let opts = LayoutTransitionOptions::default();

        // Start at y = 0, move to y = 200
        st.reconcile(
            &[LayoutItemSnapshot::new(
                7,
                rect(0.0, 0.0, 100.0, 40.0),
                true,
            )],
            opts,
            policy,
        );
        st.reconcile(
            &[LayoutItemSnapshot::new(
                7,
                rect(0.0, 200.0, 100.0, 40.0),
                true,
            )],
            opts,
            policy,
        );
        // Step 60ms so item is moving downwards (positive velocity)
        let _ = st.step(0.06, policy);
        let vis_before = st
            .item_transform(7)
            .expect("active")
            .visual_rect(rect(0.0, 200.0, 100.0, 40.0));
        let vel_before = st.item_velocity(7).expect("velocity");
        assert!(
            vel_before.y > 50.0,
            "expected positive downward velocity, got {}",
            vel_before.y
        );

        // Retarget mid-flight back to y = 0!
        st.reconcile(
            &[LayoutItemSnapshot::new(
                7,
                rect(0.0, 0.0, 100.0, 40.0),
                true,
            )],
            opts,
            policy,
        );
        let t_retarget = st.item_transform(7).expect("retargeted");
        let vel_after = st.item_velocity(7).expect("retargeted velocity");
        // Visual position must be continuous (no jump)
        assert!(
            (t_retarget.offset_y - vis_before.origin.y).abs() < 1e-2,
            "visual position jumped on retarget: {} vs {}",
            t_retarget.offset_y,
            vis_before.origin.y
        );
        // Velocity must be preserved continuously!
        assert!(
            (vel_after.y - vel_before.y).abs() < 1e-2,
            "velocity was not preserved on retarget: {} vs {}",
            vel_after.y,
            vel_before.y
        );

        // Must still converge deterministically within duration
        let mut converged = false;
        for _ in 0..20 {
            let res = st.step(0.016, policy);
            if res.converged_this_frame {
                converged = true;
                break;
            }
        }
        assert!(converged, "retargeted animation must converge cleanly");
        assert!(!st.is_animating());
    }

    #[test]
    fn enter_new_offscreen_and_exit_ghost_curves_match_contract() {
        let mut st = LayoutTransitionState::new();
        let policy = MotionPolicy::normal();
        let opts = LayoutTransitionOptions::default();

        // Baseline: item 1 visible, item 2 offscreen below viewport
        st.reconcile(
            &[
                LayoutItemSnapshot::new(1, rect(0.0, 0.0, 100.0, 40.0), true),
                LayoutItemSnapshot::new(2, rect(0.0, 400.0, 100.0, 40.0), false),
            ],
            opts,
            policy,
        );

        // Frame 2:
        // - item 1 removed -> Exit Ghost (120ms Accelerate, 1.0 -> 0.94, opacity 1.0 -> 0.0)
        // - item 2 moved into viewport -> EnterOffscreen (+28dp slide + fade-in)
        // - item 3 brand new -> EnterNew (0.94 -> 1.0 scale + fade-in)
        st.reconcile(
            &[
                LayoutItemSnapshot::new(2, rect(0.0, 0.0, 100.0, 40.0), true),
                LayoutItemSnapshot::new(3, rect(0.0, 48.0, 100.0, 40.0), true),
            ],
            opts,
            policy,
        );

        assert_eq!(
            st.item_transition_kind(2),
            Some(LayoutTransitionKind::EnterOffscreen)
        );
        let t2 = st.item_transform(2).expect("offscreen enter");
        assert!((t2.offset_y - OFFSCREEN_SLIDE_DISTANCE_DP).abs() < 1e-3);
        assert!((t2.opacity - 0.0).abs() < 1e-3);

        assert_eq!(
            st.item_transition_kind(3),
            Some(LayoutTransitionKind::EnterNew)
        );
        let t3 = st.item_transform(3).expect("new enter");
        assert!((t3.scale_x - ENTER_INITIAL_SCALE).abs() < 1e-3);
        assert!((t3.scale_y - ENTER_INITIAL_SCALE).abs() < 1e-3);
        assert!((t3.opacity - 0.0).abs() < 1e-3);

        let ghosts: Vec<_> = st.exiting_items().collect();
        assert_eq!(ghosts.len(), 1);
        assert_eq!(ghosts[0].key, 1);
        assert!((ghosts[0].transform.opacity - 1.0).abs() < 1e-3);
        assert!((ghosts[0].transform.scale_x - 1.0).abs() < 1e-3);

        // After 60ms (half of 120ms exit): ghost is shrinking toward 0.94 and fading out
        let _ = st.step(0.06, policy);
        let ghosts_mid: Vec<_> = st.exiting_items().collect();
        assert_eq!(ghosts_mid.len(), 1);
        assert!(
            ghosts_mid[0].transform.scale_x < 1.0
                && ghosts_mid[0].transform.scale_x > EXIT_TARGET_SCALE
        );
        assert!(ghosts_mid[0].transform.opacity < 1.0 && ghosts_mid[0].transform.opacity > 0.0);

        // After another 70ms (total 130ms > 120ms): exit ghost is finished and dropped,
        // while 180ms enter items are still finishing
        let _ = st.step(0.07, policy);
        assert_eq!(st.exiting_item_count(), 0);
        assert!(st.is_animating());

        // After another 60ms (total 190ms > 180ms): everything settled
        let done = st.step(0.06, policy);
        assert!(!done.active);
        assert!(done.converged_this_frame);
    }

    #[test]
    fn stagger_is_capped_at_30ms_and_defaults_to_zero() {
        let default_opts = LayoutTransitionOptions::default();
        assert_eq!(default_opts.stagger_delay_for_rank(0), 0.0);
        assert_eq!(default_opts.stagger_delay_for_rank(50), 0.0);

        let capped_opts = LayoutTransitionOptions {
            stagger_step_secs: 0.010,
            max_stagger_secs: 0.200, // intentionally above 30ms cap
            ..LayoutTransitionOptions::default()
        };
        assert!((capped_opts.effective_max_stagger_secs() - MAX_STAGGER_SECS).abs() < 1e-6);
        assert!((capped_opts.stagger_delay_for_rank(0) - 0.0).abs() < 1e-6);
        assert!((capped_opts.stagger_delay_for_rank(1) - 0.010).abs() < 1e-6);
        assert!((capped_opts.stagger_delay_for_rank(2) - 0.020).abs() < 1e-6);
        assert!((capped_opts.stagger_delay_for_rank(10) - MAX_STAGGER_SECS).abs() < 1e-6);
    }

    #[test]
    fn max_animated_items_96_prioritizes_viewport_visible_and_snaps_excess() {
        let mut st = LayoutTransitionState::new();
        let policy = MotionPolicy::normal();
        let opts = LayoutTransitionOptions::default();

        // 140 items: first 60 offscreen (visible = false), next 80 visible (visible = true)
        let first: Vec<_> = (0u64..140)
            .map(|i| LayoutItemSnapshot::new(i, rect(0.0, i as f32 * 40.0, 200.0, 36.0), i >= 60))
            .collect();
        st.reconcile(&first, opts, policy);

        // Shift all 140 items
        let second: Vec<_> = (0u64..140)
            .map(|i| {
                LayoutItemSnapshot::new(i, rect(0.0, (139 - i) as f32 * 40.0, 200.0, 36.0), i >= 60)
            })
            .collect();
        st.reconcile(&second, opts, policy);

        assert_eq!(st.total_animated_count(), MAX_ANIMATED_ITEMS);
        // All 80 visible items (keys 60..140) MUST be animated
        for k in 60u64..140 {
            assert!(
                st.item_transform(k).is_some(),
                "visible item {k} must be prioritized within 96 budget"
            );
        }
        // Only 16 offscreen items should be animated; the remaining 44 snapped immediately
        let animated_offscreen = (0u64..60)
            .filter(|&k| st.item_transform(k).is_some())
            .count();
        assert_eq!(animated_offscreen, MAX_ANIMATED_ITEMS - 80);
    }

    #[test]
    fn reduced_motion_and_disabled_category_snap_in_0ms() {
        let opts = LayoutTransitionOptions::default();
        let first = [LayoutItemSnapshot::new(
            1,
            rect(0.0, 0.0, 100.0, 40.0),
            true,
        )];
        let second = [LayoutItemSnapshot::new(
            1,
            rect(0.0, 100.0, 100.0, 40.0),
            true,
        )];

        // 1. reduced_motion == true
        let mut st_reduced = LayoutTransitionState::new();
        st_reduced.reconcile(&first, opts, MotionPolicy::reduced());
        st_reduced.reconcile(&second, opts, MotionPolicy::reduced());
        assert!(!st_reduced.is_animating());

        // 2. LayoutTransition category disabled
        let mut cats = [CategoryMotionPolicy::normal(); 5];
        cats[MotionCategory::LayoutTransition.index()].enabled = false;
        let cat_disabled = MotionPolicy::with_categories(true, false, 1.0, cats);
        let mut st_cat = LayoutTransitionState::new();
        st_cat.reconcile(&first, opts, cat_disabled);
        st_cat.reconcile(&second, opts, cat_disabled);
        assert!(!st_cat.is_animating());

        // 3. Turning off mid-flight immediately snaps on step()
        let mut st_mid = LayoutTransitionState::new();
        st_mid.reconcile(&first, opts, MotionPolicy::normal());
        st_mid.reconcile(&second, opts, MotionPolicy::normal());
        assert!(st_mid.is_animating());
        let res = st_mid.step(0.016, cat_disabled);
        assert!(!res.active);
        assert!(res.converged_this_frame);
        assert!(!st_mid.is_animating());
    }

    #[test]
    fn snap_baseline_clears_active_and_ghosts() {
        let mut st = LayoutTransitionState::new();
        let policy = MotionPolicy::normal();
        let opts = LayoutTransitionOptions::default();

        st.reconcile(
            &[
                LayoutItemSnapshot::new(1, rect(0.0, 0.0, 100.0, 40.0), true),
                LayoutItemSnapshot::new(2, rect(0.0, 48.0, 100.0, 40.0), true),
            ],
            opts,
            policy,
        );
        st.reconcile(
            &[LayoutItemSnapshot::new(
                1,
                rect(0.0, 80.0, 100.0, 40.0),
                true,
            )],
            opts,
            policy,
        );
        assert!(st.is_animating());
        assert_eq!(st.exiting_item_count(), 1);

        st.snap_baseline(&[LayoutItemSnapshot::new(
            1,
            rect(0.0, 80.0, 100.0, 40.0),
            true,
        )]);
        assert!(!st.is_animating());
        assert_eq!(st.active_item_count(), 0);
        assert_eq!(st.exiting_item_count(), 0);
    }

    #[test]
    fn non_finite_rects_and_invalid_dt_do_not_corrupt_layout_transition() {
        let mut st = LayoutTransitionState::new();
        let opts = LayoutTransitionOptions::default();
        let policy = MotionPolicy::normal();

        st.reconcile(
            &[LayoutItemSnapshot::new(
                1,
                rect(0.0, 0.0, 100.0, 40.0),
                true,
            )],
            opts,
            policy,
        );
        // 含 NaN/Inf 的矩形不得产生非有限过渡状态
        st.reconcile(
            &[
                LayoutItemSnapshot::new(1, rect(0.0, 80.0, 100.0, 40.0), true),
                LayoutItemSnapshot::new(2, rect(f32::NAN, 0.0, 100.0, 40.0), true),
                LayoutItemSnapshot::new(3, rect(0.0, f32::INFINITY, 100.0, 40.0), true),
            ],
            opts,
            policy,
        );
        assert!(st.item_transform(1).is_some());
        assert!(st.item_transform(2).is_none());
        assert!(st.item_transform(3).is_none());

        // 非法 dt（负值/NaN/Inf）不得破坏或推进活跃动画
        for bad_dt in [-0.016_f32, 0.0, f32::NAN, f32::INFINITY] {
            let res = st.step(bad_dt, policy);
            assert!(res.active);
            assert!(!res.any_changed);
        }
        let tf = st.item_transform(1).expect("item 1 still active");
        assert!(tf.offset_x.is_finite() && tf.offset_y.is_finite());
    }
}
