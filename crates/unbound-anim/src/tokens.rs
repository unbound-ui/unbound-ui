//! 两级动效令牌、五分类动效策略（[`MotionCategory`] / [`MotionPolicy`]）与时间轴缓动状态机（[`Tween`]）。
//!
//! 遵循 ADR 0037 与 ADR 0123：
//! - 基础层定义 [`DurationToken`] 与 [`EasingToken`]，提供单一事实源的时长档位与 Fluent 缓动曲线；
//! - 语义层定义 [`MotionToken`]，将业务动效意图映射为基础令牌组合与所属 [`MotionCategory`]；
//! - [`MotionPolicy`] 以定长 `Copy` 纯值统一治理总开关、减弱动画瞬切与五分类独立开关/速率倍率，
//!   使 `unbound-anim` 保持零操作系统句柄依赖与零堆分配。

use crate::CubicBezier;

/// 允许的全局动画速率倍率下限（20 倍慢放，便于视觉核验与调试）。
pub const MIN_SPEED_SCALE: f32 = 0.05;

/// 允许的全局动画速率倍率上限（2 倍速）。
pub const MAX_SPEED_SCALE: f32 = 2.0;

/// 将速率倍率钳制至合法区间 `[MIN_SPEED_SCALE, MAX_SPEED_SCALE]`；非有限值安全回退为 `1.0`。
#[inline]
fn clamp_speed_scale(speed_scale: f32) -> f32 {
    if speed_scale.is_finite() {
        speed_scale.clamp(MIN_SPEED_SCALE, MAX_SPEED_SCALE)
    } else {
        1.0
    }
}

/// 五分类正交动效类别（ADR-0123）。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum MotionCategory {
    /// 空间位移与转场：页面滑动/下钻/入场转场、面板展开/折叠、导航轨与标签页指示条弹簧、
    /// 设置折叠卡、树形箭头旋转、手风琴/折叠容器、避让矩形位移、跨窗停靠幽灵预览等。
    Movement,
    /// 显隐与材质过渡：Toast/缩放 OSD/闲置自动隐藏 HUD/透明图层淡变、启动页淡出、
    /// 主题 Oklab LUT 颜色过渡与后景材质叠化等。
    SurfaceFade,
    /// 平滑滚动与惯性：平滑滚动、惯性甩动、滚动条显隐过渡等。
    Scrolling,
    /// 装饰与循环动效：骨架屏扫光、加载环与不确定态进度条连续动画、矢量动态图标等。
    Decorative,
    /// 集合布局过渡：列表、网格、表格与树在排序、过滤、搜索及条目增删时的重排位移/尺寸插值与进退场淡变。
    LayoutTransition,
}

impl MotionCategory {
    /// 全部五分类的稳定顺序数组（与 [`Self::index`] 一一对应）。
    pub const ALL: [Self; 5] = [
        Self::Movement,
        Self::SurfaceFade,
        Self::Scrolling,
        Self::Decorative,
        Self::LayoutTransition,
    ];

    /// 返回该分类在固定长度数组中的索引（`0..5`）。
    #[must_use]
    pub const fn index(self) -> usize {
        match self {
            Self::Movement => 0,
            Self::SurfaceFade => 1,
            Self::Scrolling => 2,
            Self::Decorative => 3,
            Self::LayoutTransition => 4,
        }
    }
}

/// 单个动效分类的运行时策略（定长 `Copy`、零堆分配）。
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct CategoryMotionPolicy {
    /// 该分类是否启用动画；为 `false` 时该分类恒瞬切（不豁免 `essential`）。
    pub enabled: bool,
    /// 该分类生效的动画速率倍率，合法区间为 `[MIN_SPEED_SCALE, MAX_SPEED_SCALE]`。
    pub speed_scale: f32,
}

impl Default for CategoryMotionPolicy {
    fn default() -> Self {
        Self::normal()
    }
}

impl CategoryMotionPolicy {
    /// 默认常速开启策略（`enabled = true, speed_scale = 1.0`）。
    #[must_use]
    pub const fn normal() -> Self {
        Self {
            enabled: true,
            speed_scale: 1.0,
        }
    }

    /// 构造并钳制速率倍率至 `[MIN_SPEED_SCALE, MAX_SPEED_SCALE]`；非有限值回退为 `1.0`。
    #[must_use]
    pub fn new(enabled: bool, speed_scale: f32) -> Self {
        Self {
            enabled,
            speed_scale: clamp_speed_scale(speed_scale),
        }
    }

    /// 返回经过合法区间 `[MIN_SPEED_SCALE, MAX_SPEED_SCALE]` 钳制的速率倍率。
    #[must_use]
    pub fn clamped_speed_scale(self) -> f32 {
        clamp_speed_scale(self.speed_scale)
    }
}

/// 基础时长令牌（毫秒级语义档位）。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum DurationToken {
    /// 0 ms：瞬切，不产生插值帧。
    Instant,
    /// 90 ms：微交互与快速退出。
    Quick,
    /// 120 ms：停靠预览叠加层与轻浮层进入。
    Short,
    /// 150 ms：下拉菜单与右键级联子菜单滑出入场。
    PopupSlide,
    /// 160 ms：可折叠面板收起过渡。
    PanelCollapse,
    /// 180 ms：面板尺寸调整、展开器展开与中等区域过渡。
    Medium,
    /// 200 ms：Win11 同级页面滑动转场。
    PageSlide,
    /// 220 ms：Win11 页面入场渐显滑入。
    PageEntrance,
    /// 250 ms：Win11 层级下钻页面转场。
    PageDrillIn,
    /// 280 ms：主题切换与全局大面积平滑过渡。
    Slow,
    /// 240 ms：M2 图标微交互与轻柔单程回落（ADR-0134）。
    Gentle,
    /// 320 ms：M3 常规语义 Rig 与表现力状态形变（ADR-0134）。
    Moderate,
    /// 400 ms：M3 整圈旋转与多段关键帧自定义 Rig 基线（ADR-0134）。
    Expressive,
    /// 480 ms：M3/M4 复杂多段或摇摆图标微动效上限（ADR-0134）。
    Long,
}

impl DurationToken {
    /// 基准时长（毫秒）。
    #[must_use]
    pub const fn millis(self) -> u32 {
        match self {
            Self::Instant => 0,
            Self::Quick => 90,
            Self::Short => 120,
            Self::PopupSlide => 150,
            Self::PanelCollapse => 160,
            Self::Medium => 180,
            Self::PageSlide => 200,
            Self::PageEntrance => 220,
            Self::PageDrillIn => 250,
            Self::Slow => 280,
            Self::Gentle => 240,
            Self::Moderate => 320,
            Self::Expressive => 400,
            Self::Long => 480,
        }
    }

    /// 基准时长（秒）。
    #[must_use]
    pub const fn secs(self) -> f32 {
        match self {
            Self::Instant => 0.0,
            Self::Quick => 0.09,
            Self::Short => 0.12,
            Self::PopupSlide => 0.15,
            Self::PanelCollapse => 0.16,
            Self::Medium => 0.18,
            Self::PageSlide => 0.20,
            Self::PageEntrance => 0.22,
            Self::PageDrillIn => 0.25,
            Self::Slow => 0.28,
            Self::Gentle => 0.24,
            Self::Moderate => 0.32,
            Self::Expressive => 0.40,
            Self::Long => 0.48,
        }
    }

    /// 在给定 [`MotionPolicy`] 与指定 [`MotionCategory`] 下的生效时长（秒）。
    #[must_use]
    pub fn effective_secs_for(self, policy: MotionPolicy, category: MotionCategory) -> f32 {
        policy.effective_duration_for(category, self)
    }
}

/// 持续循环动画周期令牌（秒级语义档位，专供 `AmbientLoop`，与离散 [`DurationToken`] 类型隔离）。
///
/// 在编译期阻止 `OneShot` 离散微动效误绑秒级循环周期，同时受 [`MotionPolicy::speed_scale`] 等比缩放。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum LoopCycleToken {
    /// 1200 ms：标准持续加载/同步旋转周期（对齐 ADR-0134 1.0–1.5s，用于 `ActiveSpin`）。
    Standard,
    /// 1500 ms：舒缓驻留呼吸周期（用于 `HoverDwellPulse`）。
    Gentle,
    /// 1800 ms：缓速呼吸或减弱动效降速循环周期。
    SlowBreath,
}

impl LoopCycleToken {
    /// 基准循环周期（毫秒）。
    #[must_use]
    pub const fn millis(self) -> u32 {
        match self {
            Self::Standard => 1200,
            Self::Gentle => 1500,
            Self::SlowBreath => 1800,
        }
    }

    /// 基准循环周期（秒）。
    #[must_use]
    pub const fn secs(self) -> f32 {
        match self {
            Self::Standard => 1.2,
            Self::Gentle => 1.5,
            Self::SlowBreath => 1.8,
        }
    }

    /// 在给定 [`MotionPolicy`] 与指定 [`MotionCategory`] 下的生效循环周期（秒）。
    #[must_use]
    pub fn effective_secs_for(self, policy: MotionPolicy, category: MotionCategory) -> f32 {
        policy.effective_loop_cycle_for(category, self)
    }
}

/// 对齐 Fluent 规范的基础缓动令牌。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum EasingToken {
    /// 标准快出慢入曲线：适合就地状态变化与微交互。
    FastOutSlowIn,
    /// 加速退场曲线：适合浮层或元素离开视口。
    Accelerate,
    /// 减速入场曲线：适合停靠预览与浮层进入视口。
    Decelerate,
    /// 线性曲线：适合进度或恒速渐变。
    Linear,
}

impl EasingToken {
    /// Fluent 标准快出慢入贝塞尔控制点。
    pub const FAST_OUT_SLOW_IN: CubicBezier = CubicBezier {
        x1: 0.4,
        y1: 0.0,
        x2: 0.2,
        y2: 1.0,
    };

    /// Fluent 加速退场贝塞尔控制点。
    pub const ACCELERATE: CubicBezier = CubicBezier {
        x1: 0.7,
        y1: 0.0,
        x2: 1.0,
        y2: 0.5,
    };

    /// Fluent 减速入场贝塞尔控制点。
    pub const DECELERATE: CubicBezier = CubicBezier {
        x1: 0.1,
        y1: 0.9,
        x2: 0.2,
        y2: 1.0,
    };

    /// 返回对应的三次贝塞尔曲线。
    #[must_use]
    pub const fn bezier(self) -> CubicBezier {
        match self {
            Self::FastOutSlowIn => Self::FAST_OUT_SLOW_IN,
            Self::Accelerate => Self::ACCELERATE,
            Self::Decelerate => Self::DECELERATE,
            Self::Linear => CubicBezier::LINEAR,
        }
    }

    /// 在归一化时间 `t ∈ [0.0, 1.0]` 处采样缓动值。
    #[must_use]
    pub fn sample(self, t: f32) -> f32 {
        if !t.is_finite() || t <= 0.0 {
            return 0.0;
        }
        if t >= 1.0 {
            return 1.0;
        }
        if matches!(self, Self::Linear) {
            return t;
        }
        self.bezier().sample(t)
    }
}

/// 语义动效令牌：将业务动效角色映射为 `(DurationToken, EasingToken, MotionCategory)` 组合。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum MotionToken {
    /// 按钮、开关、悬停高亮等微交互（90 ms / FastOutSlowIn / SurfaceFade）。
    MicroInteraction,
    /// 跨窗停靠预览矩形显隐与切换（120 ms / Decelerate / Movement）。
    OverlayPreview,
    /// 浮层、菜单、气泡入场（120 ms / Decelerate / SurfaceFade）。
    OverlayEnter,
    /// 浮层、菜单、气泡退场（90 ms / Accelerate / SurfaceFade）。
    OverlayExit,
    /// 下拉菜单与右键级联子菜单滑出入场（150 ms / Decelerate / Movement）。
    PopupSlideEnter,
    /// 下拉菜单与右键级联子菜单滑出退场（120 ms / Accelerate / Movement）。
    PopupSlideExit,
    /// 分割面板或抽屉尺寸调整（180 ms / FastOutSlowIn / Movement）。
    PanelResize,
    /// 可折叠面板收起过渡（160 ms / FastOutSlowIn / Movement）。
    PanelCollapse,
    /// 主题明暗或强调色全局过渡（280 ms / Decelerate / SurfaceFade）。
    ThemeTransition,
    /// Win11 同级页面横向/纵向滑动转场（200 ms / Decelerate / Movement）。
    PageSlide,
    /// Win11 层级下钻页面进入转场（250 ms / Decelerate / Movement）。
    PageDrillIn,
    /// Win11 页面入场渐显与轻微位移（220 ms / Decelerate / Movement）。
    PageEntrance,
    /// Win11 展开器（Expander）内容区展开/收起（180 ms / FastOutSlowIn / Movement）。
    ExpanderExpand,
    /// 集合布局重排 FLIP 位移/尺寸插值（180 ms / FastOutSlowIn / LayoutTransition）。
    LayoutReorder,
    /// 集合布局新增/视口外滑入入场过渡（180 ms / Decelerate / LayoutTransition）。
    LayoutEnter,
    /// 集合布局只读 Ghost 退场淡出缩放过渡（120 ms / Accelerate / LayoutTransition）。
    LayoutExit,
}

impl MotionToken {
    /// 该语义令牌对应的基础时长档位。
    #[must_use]
    pub const fn duration(self) -> DurationToken {
        match self {
            Self::MicroInteraction | Self::OverlayExit => DurationToken::Quick,
            Self::OverlayPreview | Self::OverlayEnter | Self::PopupSlideExit | Self::LayoutExit => {
                DurationToken::Short
            }
            Self::PopupSlideEnter => DurationToken::PopupSlide,
            Self::PanelCollapse => DurationToken::PanelCollapse,
            Self::PanelResize | Self::ExpanderExpand | Self::LayoutReorder | Self::LayoutEnter => {
                DurationToken::Medium
            }
            Self::PageSlide => DurationToken::PageSlide,
            Self::PageEntrance => DurationToken::PageEntrance,
            Self::PageDrillIn => DurationToken::PageDrillIn,
            Self::ThemeTransition => DurationToken::Slow,
        }
    }

    /// 该语义令牌对应的基准时长（毫秒）。
    #[must_use]
    pub const fn duration_ms(self) -> u32 {
        self.duration().millis()
    }

    /// 该语义令牌对应的缓动曲线档位。
    #[must_use]
    pub const fn easing(self) -> EasingToken {
        match self {
            Self::MicroInteraction
            | Self::PanelResize
            | Self::PanelCollapse
            | Self::ExpanderExpand
            | Self::LayoutReorder => EasingToken::FastOutSlowIn,
            Self::OverlayPreview
            | Self::OverlayEnter
            | Self::PopupSlideEnter
            | Self::ThemeTransition
            | Self::PageSlide
            | Self::PageDrillIn
            | Self::PageEntrance
            | Self::LayoutEnter => EasingToken::Decelerate,
            Self::OverlayExit | Self::PopupSlideExit | Self::LayoutExit => EasingToken::Accelerate,
        }
    }

    /// 该语义令牌归属的五分类动效类别。
    #[must_use]
    pub const fn category(self) -> MotionCategory {
        match self {
            Self::OverlayPreview
            | Self::PopupSlideEnter
            | Self::PopupSlideExit
            | Self::PanelResize
            | Self::PanelCollapse
            | Self::PageSlide
            | Self::PageDrillIn
            | Self::PageEntrance
            | Self::ExpanderExpand => MotionCategory::Movement,
            Self::MicroInteraction
            | Self::OverlayEnter
            | Self::OverlayExit
            | Self::ThemeTransition => MotionCategory::SurfaceFade,
            Self::LayoutReorder | Self::LayoutEnter | Self::LayoutExit => {
                MotionCategory::LayoutTransition
            }
        }
    }

    /// 在给定 [`MotionPolicy`] 下的生效时长（秒，自动按 [`Self::category`] 解析）。
    #[must_use]
    pub fn effective_secs(self, policy: MotionPolicy) -> f32 {
        policy.effective_duration_for(self.category(), self.duration())
    }

    /// 基于该语义令牌构建从 `from` 到 `to` 的 [`Tween`] 实例（自动绑定所属分类）。
    #[must_use]
    pub fn tween(self, from: f32, to: f32) -> Tween {
        Tween::new(from, to, self)
    }
}

/// 无平台依赖的全局五分类动效治理策略（定长 `Copy`、零堆分配）。
///
/// 由应用运行时或宿主在每帧注入，统一控制 [`Tween`]、[`crate::Spring`]、[`crate::Animator`]
/// 及全部控件/主题状态机的总开关、减弱动画瞬切与五分类独立速率倍率。
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct MotionPolicy {
    /// 动画总开关；为 `false` 时所有分类恒瞬切（不豁免 `essential`）。
    pub enabled: bool,
    /// 是否开启系统/用户减弱动画偏好；开启时非必要动画强制瞬切至终态。
    pub reduced_motion: bool,
    /// 全局默认动画速率倍率，合法区间为 `[0.05, 2.0]`（`1.0` 为常速，`2.0` 为 2 倍速，`0.5` 为半速）。
    pub speed_scale: f32,
    /// 五分类独立策略数组，按 [`MotionCategory::index`] 索引。
    pub categories: [CategoryMotionPolicy; 5],
}

impl MotionPolicy {
    /// 默认常速策略（总开关开启、未开启减弱动画、全部五分类 `enabled = true, speed_scale = 1.0`）。
    #[must_use]
    pub const fn normal() -> Self {
        Self {
            enabled: true,
            reduced_motion: false,
            speed_scale: 1.0,
            categories: [CategoryMotionPolicy::normal(); 5],
        }
    }

    /// 开启减弱动画的策略（所有非必要过渡坍缩为 0 ms 瞬切；`essential == true` 仍可保留必要淡变）。
    #[must_use]
    pub const fn reduced() -> Self {
        Self {
            enabled: true,
            reduced_motion: true,
            speed_scale: 1.0,
            categories: [CategoryMotionPolicy::normal(); 5],
        }
    }

    /// 关闭动画总开关的策略（全部五分类 100% 瞬切，不豁免 `essential`）。
    #[must_use]
    pub const fn disabled() -> Self {
        Self {
            enabled: false,
            reduced_motion: false,
            speed_scale: 1.0,
            categories: [CategoryMotionPolicy::normal(); 5],
        }
    }

    /// 构造并钳制速率倍率至 `[MIN_SPEED_SCALE, MAX_SPEED_SCALE]`；非有限值回退为 `1.0`。
    ///
    /// 总开关默认开启，五个分类均继承钳制后的 `speed_scale` 且处于开启态。
    #[must_use]
    pub fn new(reduced_motion: bool, speed_scale: f32) -> Self {
        let clamped = clamp_speed_scale(speed_scale);
        let cat = CategoryMotionPolicy {
            enabled: true,
            speed_scale: clamped,
        };
        Self {
            enabled: true,
            reduced_motion,
            speed_scale: clamped,
            categories: [cat; 5],
        }
    }

    /// 使用完整五分类配置构造策略，自动钳制全局与各分类的 `speed_scale`。
    #[must_use]
    pub fn with_categories(
        enabled: bool,
        reduced_motion: bool,
        speed_scale: f32,
        mut categories: [CategoryMotionPolicy; 5],
    ) -> Self {
        for cat in &mut categories {
            cat.speed_scale = clamp_speed_scale(cat.speed_scale);
        }
        Self {
            enabled,
            reduced_motion,
            speed_scale: clamp_speed_scale(speed_scale),
            categories,
        }
    }

    /// 读取指定动效分类的策略快照。
    #[must_use]
    pub const fn category(self, category: MotionCategory) -> CategoryMotionPolicy {
        self.categories[category.index()]
    }

    /// 返回覆写了指定动效分类策略的新 [`MotionPolicy`]。
    #[must_use]
    pub fn with_category(mut self, category: MotionCategory, policy: CategoryMotionPolicy) -> Self {
        self.categories[category.index()] =
            CategoryMotionPolicy::new(policy.enabled, policy.speed_scale);
        self
    }

    /// 返回经过合法区间 `[0.05, 2.0]` 钳制的全局默认速率倍率。
    #[must_use]
    pub fn clamped_speed_scale(self) -> f32 {
        clamp_speed_scale(self.speed_scale)
    }

    /// 判断指定动效分类当前是否实际启用动画：
    /// `!self.reduced_motion && self.enabled && self.category(category).enabled`。
    #[must_use]
    pub const fn effective_enabled(self, category: MotionCategory) -> bool {
        !self.reduced_motion && self.enabled && self.category(category).enabled
    }

    /// 判断指定动效分类在当前策略下是否应直接瞬切至终态。
    ///
    /// - 当 `self.enabled == false` 或 `self.category(category).enabled == false` 时恒返回 `true`
    ///   （用户显式关闭总开关或分类开关时 100% 瞬切，不豁免 `essential`）；
    /// - 仅当总开关与分类开关均开启且 `self.reduced_motion == true` 时，`essential == true` 允许保留必要非空间淡变。
    #[must_use]
    pub const fn should_snap_for(self, category: MotionCategory, essential: bool) -> bool {
        if !self.enabled || !self.category(category).enabled {
            return true;
        }
        self.reduced_motion && !essential
    }

    /// 返回指定动效分类的生效速率倍率；若该分类处于瞬切态（`should_snap_for(category, false)`）返回 `0.0`，
    /// 否则返回钳制至 `[MIN_SPEED_SCALE, MAX_SPEED_SCALE]` 的分类速率倍率。
    #[must_use]
    pub fn effective_speed_for(self, category: MotionCategory) -> f32 {
        if self.should_snap_for(category, false) {
            return 0.0;
        }
        self.category(category).clamped_speed_scale()
    }

    /// 按指定分类策略折算单步时间增量 `dt`（秒）；瞬切态或非法 `dt` 返回 `0.0`。
    #[must_use]
    pub fn effective_dt_for(self, category: MotionCategory, dt: f32) -> f32 {
        self.effective_dt_for_with_essential(category, dt, false)
    }

    /// 按指定分类策略（含 `essential` 标记）折算单步时间增量 `dt`（秒）。
    #[must_use]
    pub fn effective_dt_for_with_essential(
        self,
        category: MotionCategory,
        dt: f32,
        essential: bool,
    ) -> f32 {
        if !dt.is_finite() || dt <= 0.0 || self.should_snap_for(category, essential) {
            return 0.0;
        }
        let scaled = dt * self.category(category).clamped_speed_scale();
        if scaled.is_finite() { scaled } else { f32::MAX }
    }

    /// 计算基础时长令牌在指定动效分类下的生效时长（秒）。
    #[must_use]
    pub fn effective_duration_for(self, category: MotionCategory, duration: DurationToken) -> f32 {
        self.effective_duration_for_with_essential(category, duration, false)
    }

    /// 计算基础时长令牌在指定动效分类（含 `essential` 标记）下的生效时长（秒）。
    #[must_use]
    pub fn effective_duration_for_with_essential(
        self,
        category: MotionCategory,
        duration: DurationToken,
        essential: bool,
    ) -> f32 {
        if self.should_snap_for(category, essential) {
            return 0.0;
        }
        duration.secs() / self.category(category).clamped_speed_scale()
    }

    /// 计算持续循环周期令牌在指定动效分类下的生效周期（秒）。
    #[must_use]
    pub fn effective_loop_cycle_for(self, category: MotionCategory, cycle: LoopCycleToken) -> f32 {
        self.effective_loop_cycle_for_with_essential(category, cycle, false)
    }

    /// 计算持续循环周期令牌在指定动效分类（含 `essential` 标记）下的生效周期（秒）。
    #[must_use]
    pub fn effective_loop_cycle_for_with_essential(
        self,
        category: MotionCategory,
        cycle: LoopCycleToken,
        essential: bool,
    ) -> f32 {
        if self.should_snap_for(category, essential) {
            return 0.0;
        }
        cycle.secs() / self.category(category).clamped_speed_scale()
    }
}

/// 基于单调 `dt` 采样的时间轴缓动状态机。
///
/// 在 60 Hz / 120 Hz / 240 Hz 等不同刷新率下按精确累计时间采样三次贝塞尔曲线，
/// 到达终点时精确吸附至 `to` 且零残留，并支持中途调用 [`Tween::set_target`] 平滑转向。
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct Tween {
    /// 当前过渡起点。
    pub from: f32,
    /// 当前过渡目标。
    pub to: f32,
    /// 已推进的基准时间（秒，范围 `[0.0, duration]`）。
    pub elapsed: f32,
    /// 基准总时长（秒）。
    pub duration: f32,
    /// 缓动曲线令牌。
    pub easing: EasingToken,
    /// 归属的五分类动效类别。
    pub category: MotionCategory,
    /// 是否为必要非空间淡变（`true` 时在总开关与分类开关均开启的前提下，即使 `reduced_motion == true` 仍执行过渡）。
    pub essential: bool,
}

impl Tween {
    /// 使用语义 [`MotionToken`] 创建从 `from` 到 `to` 的缓动状态机（自动继承令牌所属 [`MotionCategory`]）。
    #[must_use]
    pub fn new(from: f32, to: f32, token: MotionToken) -> Self {
        Self::with_duration(from, to, token.duration(), token.easing(), token.category())
    }

    /// 使用基础 [`DurationToken`]、[`EasingToken`] 与显式 [`MotionCategory`] 创建缓动状态机。
    #[must_use]
    pub fn with_duration(
        from: f32,
        to: f32,
        duration: DurationToken,
        easing: EasingToken,
        category: MotionCategory,
    ) -> Self {
        let secs = duration.secs();
        let settled = !from.is_finite() || !to.is_finite() || secs <= 0.0 || from == to;
        let clean_to = if to.is_finite() { to } else { 0.0 };
        let clean_from = if from.is_finite() { from } else { clean_to };
        Self {
            from: if settled { clean_to } else { clean_from },
            to: clean_to,
            elapsed: if settled { secs } else { 0.0 },
            duration: secs,
            easing,
            category,
            essential: false,
        }
    }

    /// 创建初始即静止在 `value` 的缓动状态机，后续可通过 [`Self::set_target`] 触发过渡。
    #[must_use]
    pub fn settled(value: f32, token: MotionToken) -> Self {
        let secs = token.duration().secs();
        let clean = if value.is_finite() { value } else { 0.0 };
        Self {
            from: clean,
            to: clean,
            elapsed: secs,
            duration: secs,
            easing: token.easing(),
            category: token.category(),
            essential: false,
        }
    }

    /// 显式指定该缓动所属的 [`MotionCategory`]。
    #[must_use]
    pub const fn with_category(mut self, category: MotionCategory) -> Self {
        self.category = category;
        self
    }

    /// 标记是否为必要非空间淡变（用于减弱动画模式下仍需保留的关键状态反馈）。
    #[must_use]
    pub const fn with_essential(mut self, essential: bool) -> Self {
        self.essential = essential;
        self
    }

    /// 原始线性进度（`[0.0, 1.0]`）。
    #[must_use]
    pub fn progress(&self) -> f32 {
        if !self.duration.is_finite() || self.duration <= 0.0 || !self.elapsed.is_finite() {
            return 1.0;
        }
        (self.elapsed / self.duration).clamp(0.0, 1.0)
    }

    /// 经缓动曲线映射后的进度（`[0.0, 1.0]`）。
    #[must_use]
    pub fn eased_progress(&self) -> f32 {
        let p = self.progress();
        if p <= 0.0 {
            0.0
        } else if p >= 1.0 {
            1.0
        } else {
            self.easing.sample(p)
        }
    }

    /// 当前插值结果；收敛后精确返回 `self.to`，零浮点残留。
    #[must_use]
    pub fn value(&self) -> f32 {
        if self.is_settled() {
            return if self.to.is_finite() { self.to } else { 0.0 };
        }
        let p = self.eased_progress();
        self.from + (self.to - self.from) * p
    }

    /// 判断是否已到达终态。
    #[must_use]
    pub fn is_settled(&self) -> bool {
        if !self.from.is_finite()
            || !self.to.is_finite()
            || !self.duration.is_finite()
            || !self.elapsed.is_finite()
        {
            return true;
        }
        self.duration <= 0.0 || self.elapsed >= self.duration || self.from == self.to
    }

    /// 立即瞬切至指定值并标记为已收敛。
    pub fn snap_to(&mut self, value: f32) {
        let clean = if value.is_finite() { value } else { 0.0 };
        let clean_dur = if self.duration.is_finite() {
            self.duration.max(0.0)
        } else {
            0.0
        };
        self.from = clean;
        self.to = clean;
        self.duration = clean_dur;
        self.elapsed = clean_dur;
    }

    /// 中途平滑重设目标值：以当前插值作为新起点并重置时间轴。
    ///
    /// 若新目标与当前 `to` 完全一致则保持原进度不打断；若输入非有限值则安全归零收敛。
    pub fn set_target(&mut self, target: f32) {
        if !target.is_finite() {
            self.snap_to(0.0);
            return;
        }
        if self.to.is_finite() && (self.to - target).abs() <= f32::EPSILON {
            return;
        }
        let current = self.value();
        self.from = current;
        self.to = target;
        if !self.duration.is_finite()
            || self.duration <= 0.0
            || (current - target).abs() <= f32::EPSILON
        {
            self.snap_to(target);
        } else {
            self.elapsed = 0.0;
        }
    }

    /// 在给定 [`MotionPolicy`] 下按所属 [`Self::category`] 推进 `dt` 秒；仍在过渡中返回 `true`，已收敛返回 `false`。
    pub fn step(&mut self, dt: f32, policy: MotionPolicy) -> bool {
        if !self.to.is_finite() || !self.from.is_finite() {
            self.snap_to(0.0);
            return false;
        }
        if !self.duration.is_finite() || !self.elapsed.is_finite() {
            self.snap_to(self.to);
            return false;
        }
        if policy.should_snap_for(self.category, self.essential) || self.duration <= 0.0 {
            self.snap_to(self.to);
            return false;
        }
        if self.is_settled() {
            self.from = self.to;
            self.elapsed = self.duration;
            return false;
        }
        let scaled_dt = policy.effective_dt_for_with_essential(self.category, dt, self.essential);
        if scaled_dt <= 0.0 {
            return true;
        }
        self.elapsed = (self.elapsed + scaled_dt).min(self.duration);
        if self.elapsed >= self.duration {
            // 终点精确吸附，消除浮点误差残留。
            self.elapsed = self.duration;
            self.from = self.to;
            false
        } else {
            true
        }
    }

    /// 以非缩放时间步 `unscaled_dt` 推进缓动过渡（不受游戏暂停 `time_scale = 0` 影响）。
    pub fn step_unscaled(&mut self, unscaled_dt: f32) -> bool {
        self.step(unscaled_dt, MotionPolicy::normal())
    }

    /// 在显式 [`MotionPolicy`] 下以非缩放时间步 `unscaled_dt` 推进缓动过渡。
    pub fn step_unscaled_with_policy(&mut self, unscaled_dt: f32, policy: MotionPolicy) -> bool {
        self.step(unscaled_dt, policy)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn duration_tokens_match_spec_baselines() {
        assert_eq!(DurationToken::Instant.millis(), 0);
        assert_eq!(DurationToken::Quick.millis(), 90);
        assert_eq!(DurationToken::Short.millis(), 120);
        assert_eq!(DurationToken::PopupSlide.millis(), 150);
        assert_eq!(DurationToken::PanelCollapse.millis(), 160);
        assert_eq!(DurationToken::Medium.millis(), 180);
        assert_eq!(DurationToken::PageSlide.millis(), 200);
        assert_eq!(DurationToken::PageEntrance.millis(), 220);
        assert_eq!(DurationToken::PageDrillIn.millis(), 250);
        assert_eq!(DurationToken::Slow.millis(), 280);

        assert!((DurationToken::Instant.secs() - 0.0).abs() < 1e-6);
        assert!((DurationToken::Quick.secs() - 0.09).abs() < 1e-6);
        assert!((DurationToken::Short.secs() - 0.12).abs() < 1e-6);
        assert!((DurationToken::PopupSlide.secs() - 0.15).abs() < 1e-6);
        assert!((DurationToken::PanelCollapse.secs() - 0.16).abs() < 1e-6);
        assert!((DurationToken::Medium.secs() - 0.18).abs() < 1e-6);
        assert!((DurationToken::PageSlide.secs() - 0.20).abs() < 1e-6);
        assert!((DurationToken::PageEntrance.secs() - 0.22).abs() < 1e-6);
        assert!((DurationToken::PageDrillIn.secs() - 0.25).abs() < 1e-6);
        assert!((DurationToken::Slow.secs() - 0.28).abs() < 1e-6);

        assert_eq!(MotionToken::PageSlide.duration_ms(), 200);
        assert_eq!(MotionToken::PageSlide.easing(), EasingToken::Decelerate);
        assert_eq!(MotionToken::PageDrillIn.duration_ms(), 250);
        assert_eq!(MotionToken::PageDrillIn.easing(), EasingToken::Decelerate);
        assert_eq!(MotionToken::PageEntrance.duration_ms(), 220);
        assert_eq!(MotionToken::PageEntrance.easing(), EasingToken::Decelerate);
        assert_eq!(MotionToken::PanelCollapse.duration_ms(), 160);
        assert_eq!(
            MotionToken::PanelCollapse.easing(),
            EasingToken::FastOutSlowIn
        );
        assert_eq!(MotionToken::PopupSlideEnter.duration_ms(), 150);
        assert_eq!(
            MotionToken::PopupSlideEnter.easing(),
            EasingToken::Decelerate
        );
        assert_eq!(
            MotionToken::PopupSlideEnter.category(),
            MotionCategory::Movement
        );
        assert_eq!(MotionToken::PopupSlideExit.duration_ms(), 120);
        assert_eq!(
            MotionToken::PopupSlideExit.easing(),
            EasingToken::Accelerate
        );
        assert_eq!(
            MotionToken::PopupSlideExit.category(),
            MotionCategory::Movement
        );
        assert_eq!(MotionToken::ExpanderExpand.duration_ms(), 180);
        assert_eq!(
            MotionToken::ExpanderExpand.easing(),
            EasingToken::FastOutSlowIn
        );
    }

    #[test]
    fn motion_category_all_and_index_are_bijective_and_policy_is_compact_copy() {
        assert_eq!(MotionCategory::ALL.len(), 5);
        assert_eq!(MotionCategory::LayoutTransition.index(), 4);
        for (i, cat) in MotionCategory::ALL.iter().enumerate() {
            assert_eq!(cat.index(), i);
        }
        assert!(
            std::mem::size_of::<MotionPolicy>() <= 48,
            "MotionPolicy must remain compact Copy without heap allocation, got {} bytes",
            std::mem::size_of::<MotionPolicy>()
        );
    }

    #[test]
    fn layout_transition_category_defaults_enabled_and_snaps_on_disable_or_reduced_motion() {
        let normal = MotionPolicy::normal();
        assert!(normal.category(MotionCategory::LayoutTransition).enabled);
        assert!(normal.effective_enabled(MotionCategory::LayoutTransition));
        assert!(!normal.should_snap_for(MotionCategory::LayoutTransition, false));
        assert!((normal.effective_speed_for(MotionCategory::LayoutTransition) - 1.0).abs() < 1e-6);

        // 仅关闭 LayoutTransition：该分类强制 0ms 瞬切，不影响 Movement/SurfaceFade 等其他分类。
        let cat_off = normal.with_category(
            MotionCategory::LayoutTransition,
            CategoryMotionPolicy::new(false, 1.5),
        );
        assert!(!cat_off.effective_enabled(MotionCategory::LayoutTransition));
        assert!(cat_off.should_snap_for(MotionCategory::LayoutTransition, false));
        assert!(cat_off.should_snap_for(MotionCategory::LayoutTransition, true));
        assert_eq!(
            cat_off.effective_duration_for(MotionCategory::LayoutTransition, DurationToken::Medium),
            0.0
        );
        assert!(cat_off.effective_enabled(MotionCategory::Movement));
        assert!(cat_off.effective_enabled(MotionCategory::SurfaceFade));

        // 总开关关闭或 reduced_motion 开启时，LayoutTransition 强制 0ms 瞬切。
        let master_off = MotionPolicy::disabled();
        assert!(!master_off.effective_enabled(MotionCategory::LayoutTransition));
        assert!(master_off.should_snap_for(MotionCategory::LayoutTransition, false));
        assert_eq!(
            master_off
                .effective_duration_for(MotionCategory::LayoutTransition, DurationToken::Medium),
            0.0
        );

        let reduced = MotionPolicy::reduced();
        assert!(!reduced.effective_enabled(MotionCategory::LayoutTransition));
        assert!(reduced.should_snap_for(MotionCategory::LayoutTransition, false));
        assert_eq!(
            reduced.effective_duration_for(MotionCategory::LayoutTransition, DurationToken::Medium),
            0.0
        );

        // Tween 绑定 LayoutTransition 分类时遵循独立开关与速率倍率。
        let fast = normal.with_category(
            MotionCategory::LayoutTransition,
            CategoryMotionPolicy::new(true, 2.0),
        );
        let mut tween = Tween::with_duration(
            0.0,
            100.0,
            DurationToken::Short,
            EasingToken::FastOutSlowIn,
            MotionCategory::LayoutTransition,
        );
        assert!(tween.step(0.03, fast));
        assert!(tween.value() > 0.0 && tween.value() < 100.0);
        assert!(!tween.step(0.03, fast));
        assert_eq!(tween.value(), 100.0);
    }

    #[test]
    fn all_eleven_motion_tokens_map_to_expected_categories() {
        let movement_tokens = [
            MotionToken::OverlayPreview,
            MotionToken::PopupSlideEnter,
            MotionToken::PopupSlideExit,
            MotionToken::PanelResize,
            MotionToken::PanelCollapse,
            MotionToken::PageSlide,
            MotionToken::PageDrillIn,
            MotionToken::PageEntrance,
            MotionToken::ExpanderExpand,
        ];
        for token in movement_tokens {
            assert_eq!(token.category(), MotionCategory::Movement, "{token:?}");
        }

        let fade_tokens = [
            MotionToken::MicroInteraction,
            MotionToken::OverlayEnter,
            MotionToken::OverlayExit,
            MotionToken::ThemeTransition,
        ];
        for token in fade_tokens {
            assert_eq!(token.category(), MotionCategory::SurfaceFade, "{token:?}");
        }

        let layout_tokens = [
            MotionToken::LayoutReorder,
            MotionToken::LayoutEnter,
            MotionToken::LayoutExit,
        ];
        for token in layout_tokens {
            assert_eq!(
                token.category(),
                MotionCategory::LayoutTransition,
                "{token:?}"
            );
        }
        assert_eq!(MotionToken::LayoutReorder.duration_ms(), 180);
        assert_eq!(
            MotionToken::LayoutReorder.easing(),
            EasingToken::FastOutSlowIn
        );
        assert_eq!(MotionToken::LayoutEnter.duration_ms(), 180);
        assert_eq!(MotionToken::LayoutEnter.easing(), EasingToken::Decelerate);
        assert_eq!(MotionToken::LayoutExit.duration_ms(), 120);
        assert_eq!(MotionToken::LayoutExit.easing(), EasingToken::Accelerate);
    }

    #[test]
    fn motion_policy_synthesis_enforces_master_and_category_priority_and_essential_exemption() {
        // 1. 总开关关闭：所有分类恒瞬切，即使 essential == true 也不豁免。
        let disabled = MotionPolicy::disabled();
        for cat in MotionCategory::ALL {
            assert!(!disabled.effective_enabled(cat));
            assert!(disabled.should_snap_for(cat, false));
            assert!(disabled.should_snap_for(cat, true));
            assert_eq!(disabled.effective_speed_for(cat), 0.0);
            assert_eq!(disabled.effective_dt_for(cat, 0.016), 0.0);
        }

        // 2. 单分类关闭：仅该分类恒瞬切（不豁免 essential），其余分类不受影响。
        let no_movement = MotionPolicy::normal()
            .with_category(
                MotionCategory::Movement,
                CategoryMotionPolicy::new(false, 1.5),
            )
            .with_category(
                MotionCategory::SurfaceFade,
                CategoryMotionPolicy::new(true, 1.5),
            );
        assert!(!no_movement.effective_enabled(MotionCategory::Movement));
        assert!(no_movement.should_snap_for(MotionCategory::Movement, false));
        assert!(no_movement.should_snap_for(MotionCategory::Movement, true));
        assert_eq!(
            no_movement.effective_speed_for(MotionCategory::Movement),
            0.0
        );
        assert!(no_movement.effective_enabled(MotionCategory::SurfaceFade));
        assert!(!no_movement.should_snap_for(MotionCategory::SurfaceFade, false));
        assert!((no_movement.effective_speed_for(MotionCategory::SurfaceFade) - 1.5).abs() < 1e-6);

        // 3. 仅 reduced_motion == true 且总开关与分类开关均开启时，essential == true 允许保留过渡。
        let reduced = MotionPolicy::reduced();
        for cat in MotionCategory::ALL {
            assert!(!reduced.effective_enabled(cat));
            assert!(reduced.should_snap_for(cat, false));
            assert!(!reduced.should_snap_for(cat, true));
            assert_eq!(reduced.effective_speed_for(cat), 0.0);
        }

        // 4. reduced_motion == true 且单分类显式关闭：即使 essential == true 也必须瞬切。
        let reduced_and_cat_off = MotionPolicy::reduced().with_category(
            MotionCategory::SurfaceFade,
            CategoryMotionPolicy::new(false, 1.0),
        );
        assert!(reduced_and_cat_off.should_snap_for(MotionCategory::SurfaceFade, true));
        assert!(!reduced_and_cat_off.should_snap_for(MotionCategory::Movement, true));
    }

    #[test]
    fn tween_respects_category_isolation_and_master_disable() {
        let policy = MotionPolicy::normal()
            .with_category(
                MotionCategory::Movement,
                CategoryMotionPolicy::new(false, 1.0),
            )
            .with_category(
                MotionCategory::SurfaceFade,
                CategoryMotionPolicy::new(true, 2.0),
            );

        // Movement 令牌（PageSlide）在 Movement 禁用时一步瞬切，即使标记 essential。
        let mut move_tween = Tween::new(0.0, 100.0, MotionToken::PageSlide).with_essential(true);
        assert!(!move_tween.step(0.016, policy));
        assert_eq!(move_tween.value(), 100.0);

        // SurfaceFade 令牌（OverlayEnter，120ms）在 2x 分类速度下 60ms 收敛。
        let mut fade_tween = Tween::new(0.0, 1.0, MotionToken::OverlayEnter);
        assert!(fade_tween.step(0.03, policy));
        assert!(fade_tween.value() > 0.0 && fade_tween.value() < 1.0);
        assert!(!fade_tween.step(0.03, policy));
        assert_eq!(fade_tween.value(), 1.0);
    }

    #[test]
    fn tween_with_duration_uses_explicit_category() {
        let no_decorative = MotionPolicy::normal().with_category(
            MotionCategory::Decorative,
            CategoryMotionPolicy::new(false, 1.0),
        );
        let mut dec_tween = Tween::with_duration(
            0.0,
            1.0,
            DurationToken::Short,
            EasingToken::Linear,
            MotionCategory::Decorative,
        );
        assert_eq!(dec_tween.category, MotionCategory::Decorative);
        assert!(!dec_tween.step(0.016, no_decorative));
        assert_eq!(dec_tween.value(), 1.0);

        let mut move_tween = Tween::with_duration(
            0.0,
            1.0,
            DurationToken::Short,
            EasingToken::Linear,
            MotionCategory::Movement,
        );
        assert_eq!(move_tween.category, MotionCategory::Movement);
        assert!(move_tween.step(0.016, no_decorative));
        assert!(move_tween.value() > 0.0 && move_tween.value() < 1.0);
    }

    #[test]
    fn motion_policy_clamps_speed_scale_and_scales_durations() {
        let too_slow = MotionPolicy::new(false, 0.001);
        assert!((too_slow.clamped_speed_scale() - MIN_SPEED_SCALE).abs() < 1e-6);
        assert!(
            (DurationToken::Short.effective_secs_for(too_slow, MotionCategory::Movement)
                - 0.12 / 0.05)
                .abs()
                < 1e-4
        );

        let too_fast = MotionPolicy::new(false, 9.0);
        assert!((too_fast.clamped_speed_scale() - MAX_SPEED_SCALE).abs() < 1e-6);
        assert!(
            (DurationToken::Short.effective_secs_for(too_fast, MotionCategory::Movement) - 0.06)
                .abs()
                < 1e-6
        );

        let nan_policy = MotionPolicy::new(false, f32::NAN);
        assert!((nan_policy.clamped_speed_scale() - 1.0).abs() < 1e-6);
    }

    #[test]
    fn reduced_motion_collapses_duration_and_snaps_tween_immediately() {
        let reduced = MotionPolicy::reduced();
        for token in [
            DurationToken::Instant,
            DurationToken::Quick,
            DurationToken::Short,
            DurationToken::PopupSlide,
            DurationToken::PanelCollapse,
            DurationToken::Medium,
            DurationToken::Slow,
        ] {
            for category in MotionCategory::ALL {
                assert_eq!(token.effective_secs_for(reduced, category), 0.0);
            }
        }

        let mut tween = Tween::new(0.0, 1.0, MotionToken::OverlayPreview);
        assert!(!tween.is_settled());
        let moving = tween.step(1.0 / 240.0, reduced);
        assert!(!moving, "reduced motion must settle in one step");
        assert!(tween.is_settled());
        assert_eq!(tween.value(), 1.0);
    }

    #[test]
    fn essential_tween_still_animates_under_reduced_motion() {
        let reduced = MotionPolicy::reduced();
        let mut tween = Tween::new(0.0, 1.0, MotionToken::OverlayPreview).with_essential(true);
        assert!(tween.step(0.06, reduced));
        assert!(tween.value() > 0.0 && tween.value() < 1.0);
        assert!(!tween.step(0.06, reduced));
        assert_eq!(tween.value(), 1.0);
    }

    #[test]
    fn tween_converges_consistently_across_60_120_240_hz() {
        let policy = MotionPolicy::normal();
        let sample_at_half = |hz: usize| -> (f32, f32) {
            let dt = 1.0 / hz as f32;
            let mut tween = Tween::new(10.0, 110.0, MotionToken::OverlayPreview);
            // OverlayPreview 为 120ms；推进 60ms 观测中点。
            let half_steps = (0.06 * hz as f32).round() as usize;
            for _ in 0..half_steps {
                tween.step(dt, policy);
            }
            let mid = tween.value();
            // 继续推进直至收敛。
            let mut steps = 0;
            while tween.step(dt, policy) {
                steps += 1;
                assert!(steps < hz * 2, "tween failed to settle at {hz}Hz");
            }
            (mid, tween.value())
        };

        let (mid_60, end_60) = sample_at_half(60);
        let (mid_120, end_120) = sample_at_half(120);
        let (mid_240, end_240) = sample_at_half(240);

        // 60Hz 3.6 帧取整 4 帧（66.7ms），120Hz/240Hz 精确 60ms，误差受控在单帧内。
        assert!(
            (mid_120 - mid_240).abs() < 1e-3,
            "120Hz={mid_120} vs 240Hz={mid_240}"
        );
        assert!(
            (mid_60 - mid_120).abs() < 12.0,
            "60Hz={mid_60} vs 120Hz={mid_120}"
        );
        assert_eq!(end_60, 110.0);
        assert_eq!(end_120, 110.0);
        assert_eq!(end_240, 110.0);
    }

    #[test]
    fn tween_retargets_smoothly_mid_flight() {
        let policy = MotionPolicy::normal();
        let mut tween = Tween::new(0.0, 100.0, MotionToken::PanelResize);
        assert!(tween.step(0.09, policy));
        let mid = tween.value();
        assert!(mid > 10.0 && mid < 95.0);

        tween.set_target(20.0);
        assert!(
            (tween.value() - mid).abs() < 1e-4,
            "retarget must start from current value"
        );
        assert!(!tween.is_settled());

        assert!(!tween.step(0.20, policy));
        assert_eq!(tween.value(), 20.0);
        assert!(tween.is_settled());
    }

    #[test]
    fn easing_tokens_have_exact_endpoints_and_monotonic_progression() {
        for easing in [
            EasingToken::FastOutSlowIn,
            EasingToken::Accelerate,
            EasingToken::Decelerate,
            EasingToken::Linear,
        ] {
            assert_eq!(easing.sample(0.0), 0.0);
            assert_eq!(easing.sample(1.0), 1.0);
            let mut prev = 0.0;
            for i in 1..=100 {
                let v = easing.sample(i as f32 / 100.0);
                assert!(
                    v >= prev - 1e-4,
                    "{easing:?} not monotonic at {i}: {v} < {prev}"
                );
                prev = v;
            }
        }
    }

    #[test]
    fn duration_token_preserves_existing_values_and_adds_icon_long_tiers() {
        // 既有 ADR-0037 档位数值零改动
        assert_eq!(DurationToken::Instant.millis(), 0);
        assert_eq!(DurationToken::Quick.millis(), 90);
        assert_eq!(DurationToken::Short.millis(), 120);
        assert_eq!(DurationToken::PopupSlide.millis(), 150);
        assert_eq!(DurationToken::PanelCollapse.millis(), 160);
        assert_eq!(DurationToken::Medium.millis(), 180);
        assert_eq!(DurationToken::PageSlide.millis(), 200);
        assert_eq!(DurationToken::PageEntrance.millis(), 220);
        assert_eq!(DurationToken::PageDrillIn.millis(), 250);
        assert_eq!(DurationToken::Slow.millis(), 280);

        // 新增离散长档位
        assert_eq!(DurationToken::Gentle.millis(), 240);
        assert_eq!(DurationToken::Moderate.millis(), 320);
        assert_eq!(DurationToken::Expressive.millis(), 400);
        assert_eq!(DurationToken::Long.millis(), 480);
        assert!((DurationToken::Gentle.secs() - 0.24).abs() < 1e-6);
        assert!((DurationToken::Moderate.secs() - 0.32).abs() < 1e-6);
        assert!((DurationToken::Expressive.secs() - 0.40).abs() < 1e-6);
        assert!((DurationToken::Long.secs() - 0.48).abs() < 1e-6);
    }

    #[test]
    fn loop_cycle_token_scales_with_motion_policy_speed_scale() {
        assert_eq!(LoopCycleToken::Standard.millis(), 1200);
        assert_eq!(LoopCycleToken::Gentle.millis(), 1500);
        assert_eq!(LoopCycleToken::SlowBreath.millis(), 1800);

        let normal = MotionPolicy::normal();
        assert!(
            (LoopCycleToken::Standard.effective_secs_for(normal, MotionCategory::Decorative) - 1.2)
                .abs()
                < 1e-6
        );
        assert!(
            (LoopCycleToken::Gentle.effective_secs_for(normal, MotionCategory::Decorative) - 1.5)
                .abs()
                < 1e-6
        );
        assert!(
            (LoopCycleToken::SlowBreath.effective_secs_for(normal, MotionCategory::Decorative)
                - 1.8)
                .abs()
                < 1e-6
        );

        // 0.05x 慢放等比展开为 24s，2.0x 倍速压缩为 0.6s
        let slow = MotionPolicy::new(false, 0.05);
        assert!(
            (LoopCycleToken::Standard.effective_secs_for(slow, MotionCategory::Decorative) - 24.0)
                .abs()
                < 1e-4
        );
        let fast = MotionPolicy::new(false, 2.0);
        assert!(
            (LoopCycleToken::Standard.effective_secs_for(fast, MotionCategory::Decorative) - 0.6)
                .abs()
                < 1e-5
        );

        // 关闭或减弱动效下归零
        assert_eq!(
            LoopCycleToken::Standard
                .effective_secs_for(MotionPolicy::disabled(), MotionCategory::Decorative),
            0.0
        );
        assert_eq!(
            LoopCycleToken::Standard
                .effective_secs_for(MotionPolicy::reduced(), MotionCategory::Decorative),
            0.0
        );
    }

    #[test]
    fn tween_guards_corrupted_elapsed_duration_and_invalid_dt() {
        let mut tween = MotionToken::PanelResize.tween(0.0, 100.0);
        tween.elapsed = f32::NAN;
        assert!(tween.is_settled());
        assert_eq!(tween.progress(), 1.0);
        assert_eq!(tween.value(), 100.0);
        assert!(!tween.step(0.016, MotionPolicy::normal()));
        assert_eq!(tween.value(), 100.0);
        assert!(tween.elapsed.is_finite());

        let mut bad_dur = MotionToken::PanelResize.tween(0.0, 50.0);
        bad_dur.duration = f32::NAN;
        assert!(bad_dur.is_settled());
        assert!(!bad_dur.step(0.016, MotionPolicy::normal()));
        assert_eq!(bad_dur.value(), 50.0);
        assert_eq!(bad_dur.duration, 0.0);

        let mut normal = MotionToken::PanelResize.tween(0.0, 100.0);
        assert!(normal.step(-0.05, MotionPolicy::normal()));
        assert!(normal.step(f32::NAN, MotionPolicy::normal()));
        assert!(normal.step(f32::INFINITY, MotionPolicy::normal()));
        assert_eq!(normal.elapsed, 0.0);
    }

    #[test]
    fn effective_dt_clamps_finite_overflow_when_speed_scale_gt_one() {
        let fast = MotionPolicy::new(false, 2.0);
        let dt = fast.effective_dt_for(MotionCategory::Movement, f32::MAX);
        assert!(dt.is_finite());
        assert_eq!(dt, f32::MAX);
    }

    #[test]
    fn tween_step_unscaled_converges_independently_of_gameplay_pause() {
        let mut tween = MotionToken::PanelResize.tween(0.0, 1.0);
        let mut frames = 0u32;
        while tween.step_unscaled(1.0 / 60.0) {
            frames += 1;
            assert!(frames < 120, "unscaled tween must converge within 2s");
        }
        assert!(tween.is_settled());
        assert_eq!(tween.value(), 1.0);

        // 减弱动画策略下仍遵循无障碍瞬切。
        let mut reduced = MotionToken::PanelResize.tween(0.0, 1.0);
        assert!(!reduced.step_unscaled_with_policy(1.0 / 60.0, MotionPolicy::reduced()));
        assert_eq!(reduced.value(), 1.0);
    }
}
