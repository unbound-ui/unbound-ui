//! 统一声明式 `Flyout` 浮层控件、槽位构建器与非重叠同级 `split_z` 合批算法。
//!
//! 收敛分散在应用侧的浮层构造路径，将以下能力统一为单一声明式入口：
//! 1. **宽/高独立自适应尺寸（[`FlyoutSizing`] / [`FlyoutExtent`]）**：支持 `Auto { min }`、
//!    `Capped { min, max }` 与 `Fixed(f32)` 自由组合，默认无显式像素上限，仅受视口与跨层安全区自动钳制；
//! 2. **双模式落位（[`FlyoutPlacement`]）**：支持触发器锚定自动翻转/压缩（`Anchored`）与
//!    视口自由停靠（`Floating`），配合 `layout_pending` 单帧零闪烁自适应管线；
//! 3. **标准槽位布局（[`FlyoutSlot`] / [`FlyoutSlots`]）**：按需启用固定不滚走的 `Header`
//!    （主标题栏 + 可选 `sticky_subheader` 吸顶区，自动带细分隔线）与固定 `Footer`
//!    （自动带细分隔线），中间 `Body` 自动接入贴最右缘滚动条（默认 `ScrollPersistence::Ephemeral`，
//!    支持 `Persist(PersistKey)` 与 `VirtualFixedRow` 固定行高虚拟化窗口）；
//! 4. **统一材质与自动降级**：底板直连 `SurfaceChrome::overlay(...)`，仅当真正脱离主窗由独立 OS 原生子窗独立绘制、
//!    超 `MAX_BACKDROP_TIERS (4)` 或处于拖拽/缩放过渡帧时自动经 `SurfaceOverride` 降级跳过模糊 Pass，
//!    禁止仅凭 `prefer_native_popup` 声明位对主窗内联绘制浮层做静态降级（ADR-0069）；
//! 5. **一等生命周期与编排透传**：`prefer_native_popup`、`exclusive_group`、`lifecycle_anchor`、
//!    `parent_overlay` 与 `avoidance`。

use rustc_hash::FxHashMap;
use unbound_abi::{Dim, Edges, NodeFlags, RawNodeDesc};
use unbound_math::{Rect, Vec2};
use unbound_theme::{OverlayElevationTier, SurfaceOverride, SurfaceStyle, Token};
use unbound_widgets::avoidance::{
    AvoidanceDirection, AvoidanceItem, AvoidanceLayerId, AvoidanceRole, AvoidanceShrinkAxes,
    DEFAULT_AVOIDANCE_DIRECTIONS, OverflowPolicy,
};
use unbound_widgets::overlay::{
    FixedRowVirtualWindow, OverlayEntry, OverlayGroupId, OverlayKind, OverlayMotionKind,
    OverlayPaddingPreset, POPUP_GAP, ResolvedOverlayMotion,
};
use unbound_widgets::{
    ACRYLIC_OVERLAY_RADIUS, Placement, ScrollAxis, ScrollBarStyle, ScrollBarVisibility,
    ScrollPersistence, ScrollState, ScrollableArea, SurfaceChrome,
};
use unbound_world::{NodeDebugMeta, NodeId};

use crate::resizable_popup::{ResizableSpec, ResolvedResizeBounds};
use crate::{PendingWidget, ViewBuilder, WidgetSpec};

/// GPU 管线单帧允许的最大后景模糊切分层数（与 `unbound_gpu::MAX_BACKDROP_TIERS` 对齐）。
pub const MAX_FLYOUT_BACKDROP_TIERS: usize = 4;

/// 默认 `Flyout` 距离视口边缘的安全边距（逻辑像素）。
pub const DEFAULT_FLYOUT_SAFE_MARGIN: f32 = 8.0;

/// `GlobalIsland` / `FloatingChrome` 同级堆叠与相对 `ImmersiveStage` 的最小步进跨度（`>= 128`，覆盖 `[z_base, z_base + 63]` 原子包络）。
pub(crate) const WINDOW_OVERLAY_LAYER_STRIDE: u16 = unbound_abi::LayerTier::GLOBAL_ISLAND_STRIDE;
/// `GlobalIsland` 子带内浮层基线允许的最大起点。
pub(crate) const WINDOW_OVERLAY_SUBBAND_MAX: u16 =
    unbound_abi::LayerTier::GLOBAL_ISLAND_MAX.saturating_sub(WINDOW_OVERLAY_LAYER_STRIDE - 1);
/// `ImmersiveStage` / `WindowContentOverlay` 允许的最大基准 Z（确保低于 `GlobalIsland`）。
pub(crate) const WINDOW_CONTENT_OVERLAY_Z_MAX: u16 = unbound_abi::LayerTier::IMMERSIVE_STAGE_MAX;

/// 单个维度（宽度或高度）的自适应或固定尺寸规格。
#[derive(Copy, Clone, Debug, PartialEq)]
pub enum FlyoutExtent {
    /// 按内容固有尺寸自动伸缩，默认无显式像素上限，仅受父容器或视口安全区钳制。
    Auto {
        /// 最小允许尺寸（逻辑像素）。
        min: f32,
    },
    /// 显式封顶的自适应尺寸，仅用于极少数有明确比例或美学上限的特例。
    Capped {
        /// 最小允许尺寸（逻辑像素）。
        min: f32,
        /// 显式最大允许尺寸（逻辑像素；仍受安全区上限钳制）。
        max: f32,
    },
    /// 固定尺寸（逻辑像素；仍受安全区上限保护）。
    Fixed(f32),
}

impl FlyoutExtent {
    /// 构造无显式像素上限（仅受安全区钳制）的自适应尺寸。
    #[must_use]
    pub const fn auto(min: f32) -> Self {
        Self::Auto { min }
    }

    /// 构造显式封顶的自适应尺寸（仅限有明确上限语义的特例）。
    #[must_use]
    pub const fn capped(min: f32, max: f32) -> Self {
        Self::Capped { min, max }
    }

    /// 构造固定逻辑像素尺寸。
    #[must_use]
    pub const fn fixed(px: f32) -> Self {
        Self::Fixed(px)
    }

    /// 计算在给定安全区最大可用尺寸下的最小允许值。
    #[must_use]
    pub fn resolved_min(self, safe_limit: f32) -> f32 {
        let limit = safe_limit.max(1.0);
        match self {
            Self::Auto { min } => min.max(0.0).min(limit),
            Self::Capped { min, max } => {
                let hi = if max.is_finite() {
                    max.max(1.0).min(limit)
                } else {
                    limit
                };
                min.max(0.0).min(hi)
            }
            Self::Fixed(px) => px.max(1.0).min(limit),
        }
    }

    /// 计算在给定安全区最大可用尺寸下的最大允许值。
    #[must_use]
    pub fn resolved_max(self, safe_limit: f32) -> f32 {
        let limit = safe_limit.max(1.0);
        match self {
            Self::Auto { .. } => limit,
            Self::Capped { min, max } => {
                let raw = if max.is_finite() {
                    max.max(min).min(limit)
                } else {
                    limit
                };
                raw.max(1.0)
            }
            Self::Fixed(px) => px.max(1.0).min(limit),
        }
    }
}

/// `Flyout` 宽、高独立尺寸描述。
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct FlyoutSizing {
    /// 宽度尺寸策略。
    pub width: FlyoutExtent,
    /// 高度尺寸策略。
    pub height: FlyoutExtent,
}

impl Default for FlyoutSizing {
    fn default() -> Self {
        Self {
            width: FlyoutExtent::Capped {
                min: 180.0,
                max: 480.0,
            },
            height: FlyoutExtent::Auto { min: 48.0 },
        }
    }
}

impl FlyoutSizing {
    /// 构造固定宽高的 `FlyoutSizing`。
    #[must_use]
    pub const fn fixed(width: f32, height: f32) -> Self {
        Self {
            width: FlyoutExtent::Fixed(width),
            height: FlyoutExtent::Fixed(height),
        }
    }

    /// 构造固定宽度、无显式像素上限自适应高度的 `FlyoutSizing`。
    #[must_use]
    pub const fn fixed_width_auto_height(width: f32, min_height: f32) -> Self {
        Self {
            width: FlyoutExtent::Fixed(width),
            height: FlyoutExtent::Auto { min: min_height },
        }
    }

    /// 设置宽度策略。
    #[must_use]
    pub const fn with_width(mut self, width: FlyoutExtent) -> Self {
        self.width = width;
        self
    }

    /// 设置高度策略。
    #[must_use]
    pub const fn with_height(mut self, height: FlyoutExtent) -> Self {
        self.height = height;
        self
    }

    /// 在给定安全区尺寸下解析最小尺寸向量。
    #[must_use]
    pub fn min_size(self, safe_size: Vec2) -> Vec2 {
        Vec2::new(
            self.width.resolved_min(safe_size.x),
            self.height.resolved_min(safe_size.y),
        )
    }

    /// 在给定安全区尺寸下解析最大尺寸向量。
    #[must_use]
    pub fn max_size(self, safe_size: Vec2) -> Vec2 {
        Vec2::new(
            self.width.resolved_max(safe_size.x),
            self.height.resolved_max(safe_size.y),
        )
    }
}

/// `Flyout` 定位方式：锚定触发器或视口内自由停靠。
#[derive(Copy, Clone, Debug, PartialEq)]
pub enum FlyoutPlacement {
    /// 锚定到指定触发器节点键，单帧按本帧最新锚点矩形自动翻转与空间压缩。
    Anchored {
        /// 几何定位锚点节点键。
        anchor_key: u64,
        /// 首选弹出方位。
        placement: Placement,
        /// 浮层与触发器之间的间距（逻辑像素，默认 [`POPUP_GAP`]）。
        gap: f32,
    },
    /// 视口/父容器内停靠或自由定位（宽高由 [`FlyoutSizing`] 控制）。
    Floating {
        /// 期望左上角位置（逻辑像素坐标）。
        origin: Vec2,
    },
}

impl FlyoutPlacement {
    /// 构造默认间距的触发器锚定定位。
    #[must_use]
    pub const fn anchored(anchor_key: u64, placement: Placement) -> Self {
        Self::Anchored {
            anchor_key,
            placement,
            gap: POPUP_GAP,
        }
    }

    /// 构造自定义间距的触发器锚定定位。
    #[must_use]
    pub const fn anchored_with_gap(anchor_key: u64, placement: Placement, gap: f32) -> Self {
        Self::Anchored {
            anchor_key,
            placement,
            gap,
        }
    }

    /// 构造视口自由定位。
    #[must_use]
    pub const fn floating(origin: Vec2) -> Self {
        Self::Floating { origin }
    }
}

/// `Flyout` 内容区内边距预设档位。
#[derive(Copy, Clone, Debug, Default, PartialEq)]
pub enum FlyoutPadding {
    /// 紧凑内边距（四周 `4dp`，适合菜单与紧凑选项列表）。
    Compact,
    /// 舒适内边距（左 `16dp` / 右 `14dp` / 上 `12dp` / 下 `12dp`，适合信息浮板与设置面板）。
    #[default]
    Comfortable,
    /// 零内边距（`0dp`）。
    None,
}

impl FlyoutPadding {
    /// 从统一三档语义内边距 [`OverlayPaddingPreset`] 构造 `FlyoutPadding`。
    #[must_use]
    pub const fn from_preset(preset: OverlayPaddingPreset) -> Self {
        match preset {
            OverlayPaddingPreset::None => Self::None,
            OverlayPaddingPreset::Compact => Self::Compact,
            OverlayPaddingPreset::Comfortable => Self::Comfortable,
        }
    }

    /// 若当前内边距属于标准三档预设，返回对应的 [`OverlayPaddingPreset`]。
    #[must_use]
    pub const fn as_preset(self) -> Option<OverlayPaddingPreset> {
        match self {
            Self::None => Some(OverlayPaddingPreset::None),
            Self::Compact => Some(OverlayPaddingPreset::Compact),
            Self::Comfortable => Some(OverlayPaddingPreset::Comfortable),
        }
    }

    /// 解析为布局引擎使用的 [`Edges`]。
    #[must_use]
    pub const fn to_edges(self) -> Edges {
        match self {
            Self::Compact => OverlayPaddingPreset::Compact.to_edges(),
            Self::Comfortable => OverlayPaddingPreset::Comfortable.to_edges(),
            Self::None => OverlayPaddingPreset::None.to_edges(),
        }
    }
}

impl From<OverlayPaddingPreset> for FlyoutPadding {
    fn from(preset: OverlayPaddingPreset) -> Self {
        Self::from_preset(preset)
    }
}

/// `Flyout` 标准结构插槽枚举。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum FlyoutSlot {
    /// 顶部固定标题栏（不随主体滚走，底部自动带细分隔线）。
    Header,
    /// 位于标题栏之下的固定吸顶副区（如搜索框，不随主体滚走，底部自动带细分隔线）。
    StickySubheader,
    /// 中间内容主体区（自动接入贴最右缘滚动条或固定行高虚拟化窗口）。
    Body,
    /// 底部固定操作区（不随主体滚走，顶部自动带细分隔线）。
    Footer,
}

/// `Flyout` 主体区滚动与虚拟化策略。
#[derive(Clone, Debug, PartialEq)]
pub enum FlyoutScrollBody {
    /// 禁用内部滚动（内容直接作为普通列布局）。
    None,
    /// 声明式滚动容器（默认 [`ScrollAxis::Vertical`]、[`ScrollPersistence::Ephemeral`]，
    /// 支持显式 `Persist` 及 `Horizontal` / `Both` 滚动轴）。
    Scrollable {
        /// 滚动轴方向（默认 [`ScrollAxis::Vertical`] 保持向后兼容）。
        axis: ScrollAxis,
        /// 滚动位置持久化策略。
        persistence: ScrollPersistence,
        /// 滚动条显示策略。
        scrollbar_visibility: ScrollBarVisibility,
        /// 滚动条厚度与轨道交互样式。
        scrollbar_style: ScrollBarStyle,
    },
    /// 大列表固定行高虚拟化窗口（$O(1)$ 可见切片，动态继承当前 `overlay_z`）。
    VirtualFixedRow {
        /// 单行固定高度（逻辑像素）。
        row_height: f32,
        /// 列表总行数。
        total_rows: usize,
        /// 滚动位置持久化策略。
        persistence: ScrollPersistence,
        /// 滚动条显示策略。
        scrollbar_visibility: ScrollBarVisibility,
        /// 滚动条厚度与轨道交互样式。
        scrollbar_style: ScrollBarStyle,
    },
}

impl Default for FlyoutScrollBody {
    fn default() -> Self {
        Self::Scrollable {
            axis: ScrollAxis::Vertical,
            persistence: ScrollPersistence::Ephemeral,
            scrollbar_visibility: ScrollBarVisibility::Auto,
            scrollbar_style: ScrollBarStyle::DEFAULT,
        }
    }
}

impl FlyoutScrollBody {
    /// 使用指定持久化策略构造声明式滚动主体（默认 [`ScrollAxis::Vertical`]）。
    #[must_use]
    pub fn scrollable(persistence: ScrollPersistence) -> Self {
        Self::Scrollable {
            axis: ScrollAxis::Vertical,
            persistence,
            scrollbar_visibility: ScrollBarVisibility::Auto,
            scrollbar_style: ScrollBarStyle::DEFAULT,
        }
    }

    /// 配置声明式滚动主体的滚动轴方向（仅对 [`Self::Scrollable`] 生效）。
    #[must_use]
    pub fn with_axis(mut self, axis: ScrollAxis) -> Self {
        if let Self::Scrollable {
            axis: ref mut target,
            ..
        } = self
        {
            *target = axis;
        }
        self
    }

    /// 构造固定行高虚拟化主体（默认 `Ephemeral` 持久化）。
    #[must_use]
    pub fn virtual_fixed_row(
        row_height: f32,
        total_rows: usize,
        persistence: ScrollPersistence,
    ) -> Self {
        Self::VirtualFixedRow {
            row_height,
            total_rows,
            persistence,
            scrollbar_visibility: ScrollBarVisibility::Auto,
            scrollbar_style: ScrollBarStyle::DEFAULT,
        }
    }
}

/// `Flyout` 接入分层避让会话的配置参数。
#[derive(Clone, Debug, PartialEq)]
pub struct FlyoutAvoidanceConfig {
    /// 所属避让层（默认 [`AvoidanceLayerId::POPUP`]）。
    pub layer: AvoidanceLayerId,
    /// 优先级（数值越大越先落位）。
    pub priority: i32,
    /// 避让角色（默认 [`AvoidanceRole::Movable`]）。
    pub role: AvoidanceRole,
    /// 避让方向偏好顺序。
    pub preferred_directions: [AvoidanceDirection; 4],
    /// 可选节点专属最小间距。
    pub min_gap: Option<f32>,
    /// 第 2 级弹性压缩允许收缩轴。
    pub shrink_axes: AvoidanceShrinkAxes,
    /// 第 3 级降级形态尺寸表。
    pub degraded_variants: Vec<Vec2>,
    /// 第 4 级溢出回退策略。
    pub overflow_policy: OverflowPolicy,
    /// 最近交互活跃序号（用于同优先级 LRU 淘汰）。
    pub last_active_seq: u64,
}

impl Default for FlyoutAvoidanceConfig {
    fn default() -> Self {
        Self {
            layer: AvoidanceLayerId::POPUP,
            priority: 50,
            role: AvoidanceRole::Movable,
            preferred_directions: DEFAULT_AVOIDANCE_DIRECTIONS,
            min_gap: None,
            shrink_axes: AvoidanceShrinkAxes::Both,
            degraded_variants: Vec::new(),
            overflow_policy: OverflowPolicy::OverlapFallback,
            last_active_seq: 0,
        }
    }
}

impl FlyoutAvoidanceConfig {
    /// 构造对应 `AvoidanceItem` 以提交至 [`crate::avoidance_session::AvoidanceSession`]。
    #[must_use]
    pub fn to_avoidance_item(
        &self,
        id: u64,
        desired_rect: Rect,
        min_size: Option<Vec2>,
    ) -> AvoidanceItem {
        let mut item = match self.role {
            AvoidanceRole::Fixed => {
                AvoidanceItem::fixed(id, self.layer, self.priority, desired_rect)
            }
            AvoidanceRole::Dragging => AvoidanceItem::dragging(id, self.layer, desired_rect),
            AvoidanceRole::Movable => {
                AvoidanceItem::movable(id, self.layer, self.priority, desired_rect)
            }
        }
        .with_preferred_directions(self.preferred_directions)
        .with_shrink_axes(self.shrink_axes)
        .with_degraded_variants(self.degraded_variants.iter().copied())
        .with_overflow_policy(self.overflow_policy)
        .with_last_active_seq(self.last_active_seq);
        if let Some(gap) = self.min_gap {
            item = item.with_min_gap(gap);
        }
        if let Some(min_sz) = min_size {
            item = item.with_min_size(min_sz);
        }
        item
    }
}

/// 统一声明式 `Flyout` 浮层描述符。
#[derive(Clone, Debug, PartialEq)]
pub struct FlyoutDesc {
    /// 定位模式（触发器锚定或视口自由定位）。
    pub placement: FlyoutPlacement,
    /// 宽、高独立尺寸策略（`Auto { min }` / `Capped { min, max }` / `Fixed(f32)`）。
    pub sizing: FlyoutSizing,
    /// 内容区内边距档位。
    pub padding: FlyoutPadding,
    /// 主体内容纵向子项间距（逻辑像素）。
    pub gap: f32,
    /// 锁定浮层圆角半径（`8.0dp`，私有字段禁止外部裸覆写）。
    radius: f32,
    /// 五档浮层阴影语义层级（默认 [`OverlayElevationTier::Flyout`] = `24.0dp`）。
    elevation: OverlayElevationTier,
    /// 浮层语义类别（默认 [`OverlayKind::Popover`]）。
    pub kind: OverlayKind,
    /// 主体滚动与持久化配置（默认 `Scrollable` + `ScrollPersistence::Ephemeral`）。
    pub scroll: FlyoutScrollBody,
    /// 可选显式表面材质覆写（未设置时遵循全局风格，并在超限/原生弹出/拖拽过渡帧自动降级）。
    pub surface_override: Option<SurfaceOverride>,
    /// 是否显式请求使用原生弹出窗宿主（透传至 `OverlayEntry::prefer_native_popup`）。
    pub prefer_native_popup: bool,
    /// 可选瞬态弹层互斥组标识（透传至 `OverlayEntry::exclusive_group`）。
    pub exclusive_group: Option<OverlayGroupId>,
    /// 可选生命周期裁剪锚点（默认锚定模式下跟随 `anchor_key`，可显式设为 `None` 禁止锚点裁剪）。
    pub lifecycle_anchor: Option<u64>,
    /// 可选父级浮层节点键（用于嵌套浮层层级保证与多层级联关闭）。
    pub parent_overlay: Option<u64>,
    /// 可选分层避让配置（用于视口级 `AvoidanceSession` 协同）。
    pub avoidance: Option<FlyoutAvoidanceConfig>,
    /// 相对视口安全区的边缘留白（逻辑像素，默认 `8.0dp`）。
    pub safe_margin: f32,
    /// 是否处于拖拽或缩放过渡帧（为 `true` 时自动通过 `SurfaceOverride` 跳过模糊 Pass）。
    pub is_dragging_or_resizing: bool,
    /// 是否允许按 `Escape` 键关闭（默认 `true`）。
    pub escape_dismissible: bool,
    /// 浮层打开首帧是否自动将焦点移入浮层 `FocusScope`（`Popover` / `Modal` 默认 `true`，
    /// `Tooltip` / `WindowOverlay` 默认 `false`；输入附着型下拉应显式关闭以避免抢占输入焦点）。
    pub auto_focus_on_open: bool,
    /// 可选可拖拽调尺寸规格（`None` 表示不可拖拽调整尺寸；启用后自动挂载热区并按作用域管理期望尺寸）。
    pub resizable: Option<ResizableSpec>,
    /// 入退场语义动效类型（默认随 `kind` 自动推导，供 `reduced_motion` 退化与动效管线挂接）。
    pub motion: OverlayMotionKind,
    /// 浮层整体可见不透明度（`0.0..=1.0`，默认 `1.0`；非有限值在运行期回落为 `1.0`）。
    ///
    /// 供 [`OverlayKind::WindowOverlay`] 等常驻浮层由宿主按指针移入/移出平滑淡出。
    pub opacity: f32,
    /// 记录是否因锚定模式误传 `WindowOverlay`/`FloatingChrome` 而被运行期强制钳制回 `Popover`（供调试告警）。
    pub(crate) anchored_window_overlay_clamped: bool,
}

impl FlyoutDesc {
    /// 创建锚定到触发器的 `Flyout` 描述符（默认 `lifecycle_anchor = Some(anchor_key)`）。
    #[must_use]
    pub fn anchored(anchor_key: u64, placement: Placement) -> Self {
        Self {
            placement: FlyoutPlacement::anchored(anchor_key, placement),
            sizing: FlyoutSizing::default(),
            padding: FlyoutPadding::Comfortable,
            gap: 8.0,
            radius: ACRYLIC_OVERLAY_RADIUS,
            elevation: OverlayElevationTier::Flyout,
            kind: OverlayKind::Popover,
            scroll: FlyoutScrollBody::default(),
            surface_override: None,
            prefer_native_popup: false,
            exclusive_group: None,
            lifecycle_anchor: Some(anchor_key),
            parent_overlay: None,
            avoidance: None,
            safe_margin: DEFAULT_FLYOUT_SAFE_MARGIN,
            is_dragging_or_resizing: false,
            escape_dismissible: true,
            auto_focus_on_open: true,
            resizable: None,
            motion: OverlayMotionKind::PopupSlide,
            opacity: 1.0,
            anchored_window_overlay_clamped: false,
        }
    }

    /// 创建按位置与固定宽度驱动的自由定位 `Flyout` 描述符（高度默认自适应无显式上限，默认无生命周期裁剪锚点）。
    #[must_use]
    pub fn floating(origin: Vec2, width: f32) -> Self {
        let sizing = if width.is_finite() && width > 0.0 {
            FlyoutSizing::fixed_width_auto_height(width, 48.0)
        } else {
            FlyoutSizing::default()
        };
        Self::floating_at(origin).with_sizing(sizing)
    }

    /// 创建按位置驱动、宽高均采用默认自适应策略的自由定位 `Flyout` 描述符（默认无生命周期裁剪锚点）。
    #[must_use]
    pub fn floating_at(origin: Vec2) -> Self {
        Self {
            placement: FlyoutPlacement::floating(origin),
            sizing: FlyoutSizing::default(),
            padding: FlyoutPadding::Comfortable,
            gap: 8.0,
            radius: ACRYLIC_OVERLAY_RADIUS,
            elevation: OverlayElevationTier::Flyout,
            kind: OverlayKind::Popover,
            scroll: FlyoutScrollBody::default(),
            surface_override: None,
            prefer_native_popup: false,
            exclusive_group: None,
            lifecycle_anchor: None,
            parent_overlay: None,
            avoidance: None,
            safe_margin: DEFAULT_FLYOUT_SAFE_MARGIN,
            is_dragging_or_resizing: false,
            escape_dismissible: true,
            auto_focus_on_open: true,
            resizable: None,
            motion: OverlayMotionKind::PopupSlide,
            opacity: 1.0,
            anchored_window_overlay_clamped: false,
        }
    }

    /// 根据浮层语义类别返回默认的打开自动入焦策略（`Popover | Modal` 为 `true`，其余为 `false`）。
    #[must_use]
    pub const fn default_auto_focus_for_kind(kind: OverlayKind) -> bool {
        matches!(kind, OverlayKind::Popover | OverlayKind::Modal)
    }

    /// 设置锚定触发器间距（仅对 `Anchored` 生效）。
    #[must_use]
    pub const fn with_anchor_gap(mut self, gap: f32) -> Self {
        if let FlyoutPlacement::Anchored {
            anchor_key,
            placement,
            ..
        } = self.placement
        {
            self.placement = FlyoutPlacement::Anchored {
                anchor_key,
                placement,
                gap,
            };
        }
        self
    }

    /// 设置宽、高尺寸策略。
    #[must_use]
    pub const fn with_sizing(mut self, sizing: FlyoutSizing) -> Self {
        self.sizing = sizing;
        self
    }

    /// 设置宽度尺寸策略。
    #[must_use]
    pub const fn with_width(mut self, width: FlyoutExtent) -> Self {
        self.sizing.width = width;
        self
    }

    /// 设置高度尺寸策略。
    #[must_use]
    pub const fn with_height(mut self, height: FlyoutExtent) -> Self {
        self.sizing.height = height;
        self
    }

    /// 设置内边距档位。
    #[must_use]
    pub const fn with_padding(mut self, padding: FlyoutPadding) -> Self {
        self.padding = padding;
        self
    }

    /// 使用统一三档语义内边距 [`OverlayPaddingPreset`] 配置内容区内边距。
    #[must_use]
    pub const fn with_padding_preset(mut self, preset: OverlayPaddingPreset) -> Self {
        self.padding = FlyoutPadding::from_preset(preset);
        self
    }

    /// 设置入退场语义动效类型。
    #[must_use]
    pub const fn with_motion(mut self, motion: OverlayMotionKind) -> Self {
        self.motion = motion;
        self
    }

    /// 结合全局减弱动效偏好解析生效动效契约。
    #[must_use]
    pub const fn resolved_motion(&self, reduced_motion: bool) -> ResolvedOverlayMotion {
        self.motion.resolve(reduced_motion)
    }

    /// 设置主体纵向间距。
    #[must_use]
    pub const fn with_gap(mut self, gap: f32) -> Self {
        self.gap = gap;
        self
    }

    /// 按五档浮层阴影阶梯设置海拔阴影（默认 [`OverlayElevationTier::Flyout`] = `24.0dp`）。
    #[must_use]
    pub const fn with_elevation(mut self, elevation: OverlayElevationTier) -> Self {
        self.elevation = elevation;
        self
    }

    /// 只读返回锁定的浮层圆角半径（固定 `8.0dp`）。
    #[must_use]
    pub const fn radius(&self) -> f32 {
        self.radius
    }

    /// 只读返回当前五档阴影语义层级。
    #[must_use]
    pub const fn elevation(&self) -> OverlayElevationTier {
        self.elevation
    }

    /// 只读返回由 [`OverlayElevationTier`] 推导的海拔阴影模糊半径。
    #[must_use]
    pub const fn elevation_shadow(&self) -> f32 {
        self.elevation.shadow_radius()
    }

    /// 设置浮层语义类别（`Popover` / `Menu` / `WindowOverlay` 等）。
    ///
    /// 若 `auto_focus_on_open` 仍保持旧类别默认值，则自动切换为新类别的默认入焦策略；
    /// 显式通过 [`Self::with_auto_focus_on_open`] 覆写的值将被保留。
    #[must_use]
    pub const fn with_kind(mut self, kind: OverlayKind) -> Self {
        // 锚定弹层禁止降档至主窗浮层带（`WindowOverlay`/`FloatingChrome`），运行期强制钳制回 `Popover`。
        let effective_kind = if matches!(self.placement, FlyoutPlacement::Anchored { .. })
            && matches!(
                kind,
                OverlayKind::WindowOverlay | OverlayKind::FloatingChrome
            ) {
            self.anchored_window_overlay_clamped = true;
            OverlayKind::Popover
        } else {
            kind
        };
        if self.auto_focus_on_open == Self::default_auto_focus_for_kind(self.kind) {
            self.auto_focus_on_open = Self::default_auto_focus_for_kind(effective_kind);
        }
        if matches!(
            (self.motion, OverlayMotionKind::default_for_kind(self.kind)),
            (OverlayMotionKind::None, OverlayMotionKind::None)
                | (OverlayMotionKind::Fade, OverlayMotionKind::Fade)
                | (OverlayMotionKind::PopupSlide, OverlayMotionKind::PopupSlide)
                | (OverlayMotionKind::ModalScale, OverlayMotionKind::ModalScale)
                | (
                    OverlayMotionKind::DrawerSlide,
                    OverlayMotionKind::DrawerSlide
                )
        ) {
            self.motion = OverlayMotionKind::default_for_kind(effective_kind);
        }
        self.kind = effective_kind;
        self
    }

    /// 显式控制浮层打开首帧是否自动将焦点移入浮层 `FocusScope`。
    #[must_use]
    pub const fn with_auto_focus_on_open(mut self, auto_focus: bool) -> Self {
        self.auto_focus_on_open = auto_focus;
        self
    }

    /// 设置主体滚动策略（`None` / `Scrollable` / `VirtualFixedRow`）。
    #[must_use]
    pub fn with_scroll(mut self, scroll: FlyoutScrollBody) -> Self {
        self.scroll = scroll;
        self
    }

    /// 设置显式表面材质覆写。
    #[must_use]
    pub const fn with_surface_override(mut self, surface_override: SurfaceOverride) -> Self {
        self.surface_override = Some(surface_override);
        self
    }

    /// 设置是否显式请求原生弹出窗宿主。
    #[must_use]
    pub const fn with_prefer_native_popup(mut self, prefer: bool) -> Self {
        self.prefer_native_popup = prefer;
        self
    }

    /// 绑定瞬态弹层互斥组。
    #[must_use]
    pub const fn with_exclusive_group(mut self, group: OverlayGroupId) -> Self {
        self.exclusive_group = Some(group);
        self
    }

    /// 显式覆写生命周期裁剪锚点（`None` 表示不随触发器卸载裁剪）。
    #[must_use]
    pub const fn with_lifecycle_anchor(mut self, anchor: Option<u64>) -> Self {
        self.lifecycle_anchor = anchor;
        self
    }

    /// 绑定父级浮层节点键。
    #[must_use]
    pub const fn with_parent_overlay(mut self, parent: u64) -> Self {
        self.parent_overlay = Some(parent);
        self
    }

    /// 绑定分层避让配置。
    #[must_use]
    pub fn with_avoidance(mut self, avoidance: FlyoutAvoidanceConfig) -> Self {
        self.avoidance = Some(avoidance);
        self
    }

    /// 设置视口安全边距。
    #[must_use]
    pub const fn with_safe_margin(mut self, margin: f32) -> Self {
        self.safe_margin = margin;
        self
    }

    /// 标记是否处于拖拽/缩放过渡帧（自动跳过模糊 Pass）。
    #[must_use]
    pub const fn with_dragging_or_resizing(mut self, active: bool) -> Self {
        self.is_dragging_or_resizing = active;
        self
    }

    /// 控制是否允许按 `Escape` 键关闭。
    #[must_use]
    pub const fn with_escape_dismissible(mut self, dismissible: bool) -> Self {
        self.escape_dismissible = dismissible;
        self
    }

    /// 启用可拖拽调尺寸能力（显式传入 [`ResizableSpec`]，包含状态生命周期作用域与边界约束）。
    #[must_use]
    pub fn with_resizable(mut self, spec: ResizableSpec) -> Self {
        self.resizable = Some(spec);
        self
    }

    /// 设置浮层整体不透明度（钳制至 `0.0..=1.0`，非有限值回落为 `1.0`）。
    #[must_use]
    pub fn with_opacity(mut self, opacity: f32) -> Self {
        self.opacity = if opacity.is_finite() {
            opacity.clamp(0.0, 1.0)
        } else {
            1.0
        };
        self
    }

    /// 返回钳制至 `0.0..=1.0` 的有效不透明度（非有限值回落为 `1.0`）。
    #[must_use]
    pub fn effective_opacity(&self) -> f32 {
        if self.opacity.is_finite() {
            self.opacity.clamp(0.0, 1.0)
        } else {
            1.0
        }
    }

    /// 解析最终生效的 `SurfaceOverride`（主窗内联绘制路径：仅对拖拽/缩放过渡帧或超 `MAX_FLYOUT_BACKDROP_TIERS` 降级，
    /// 不再仅凭 `prefer_native_popup` 声明位静态降级）。
    #[must_use]
    pub const fn resolve_surface_override(
        &self,
        tier_rank: usize,
        runtime_resizing: bool,
    ) -> Option<SurfaceOverride> {
        self.resolve_surface_override_for_host(tier_rank, runtime_resizing, false)
    }

    /// 按真实渲染宿主解析最终生效的 `SurfaceOverride`：
    /// - 显式 `surface_override` 始终保有最高优先级；
    /// - 仅当真正脱离主窗由独立 OS 原生子窗独立绘制（`rendered_in_native_popup == true`）、
    ///   后景分层秩达到 `MAX_FLYOUT_BACKDROP_TIERS` 上限、或处于拖拽/缩放过渡帧时自动降级为 `Translucent`；
    /// - 留在主窗 GPU 管线内联绘制的浮层即使声明了 `prefer_native_popup`，未设显式覆盖时亦返回 `None` 以继承全局材质。
    #[must_use]
    pub const fn resolve_surface_override_for_host(
        &self,
        tier_rank: usize,
        runtime_resizing: bool,
        rendered_in_native_popup: bool,
    ) -> Option<SurfaceOverride> {
        resolve_flyout_surface_override(
            self.surface_override,
            tier_rank,
            self.is_dragging_or_resizing,
            runtime_resizing,
            rendered_in_native_popup,
        )
    }
}

/// 单帧声明式避让排除区声明（支持直接矩形或绑定 `NodeKey` 在 Taffy 布局后实时解析）。
#[derive(Copy, Clone, Debug, PartialEq)]
pub enum FrameExclusionZoneDecl {
    /// 直接提供静态逻辑像素排除区矩形。
    Static(unbound_widgets::avoidance::ExclusionZone),
    /// 绑定节点键，在 Taffy 布局求解完成后实时读取其 `world_rect`，消除 1 帧滞后。
    NodeKey {
        /// 目标节点键。
        node_key: u64,
        /// 可选专属最小安全间距（`None` 时采用默认间距）。
        gap: Option<f32>,
    },
}

/// 统一解析 `Flyout` 最终生效的 `SurfaceOverride`（单一真源，供声明期与合批阶段复用）。
///
/// 显式 `explicit_surface_override` 始终最高优先级；其余场景仅当真正脱离主窗进入独立原生子窗渲染、
/// 后景分层秩达到 [`MAX_FLYOUT_BACKDROP_TIERS`] 或处于拖拽/缩放过渡帧时自动降级为 `Translucent`。
#[must_use]
pub(crate) const fn resolve_flyout_surface_override(
    explicit_surface_override: Option<SurfaceOverride>,
    tier_rank: usize,
    is_dragging_or_resizing: bool,
    runtime_resizing: bool,
    rendered_in_native_popup: bool,
) -> Option<SurfaceOverride> {
    if let Some(explicit) = explicit_surface_override {
        return Some(explicit);
    }
    if rendered_in_native_popup
        || tier_rank >= MAX_FLYOUT_BACKDROP_TIERS
        || is_dragging_or_resizing
        || runtime_resizing
    {
        return Some(SurfaceOverride::Style(SurfaceStyle::Translucent));
    }
    None
}

/// 延迟至 `layout_pending` 首趟 Taffy 求解后执行的 `Flyout` 落位与合批元数据。
#[derive(Clone, Debug)]
pub(crate) struct PendingFlyoutPlacement {
    pub(crate) overlay_key: u64,
    pub(crate) overlay_node: NodeId,
    pub(crate) placement: FlyoutPlacement,
    pub(crate) sizing: FlyoutSizing,
    pub(crate) safe_margin: f32,
    pub(crate) kind: OverlayKind,
    pub(crate) parent_overlay: Option<u64>,
    pub(crate) explicit_surface_override: Option<SurfaceOverride>,
    pub(crate) is_dragging_or_resizing: bool,
    pub(crate) avoidance: Option<FlyoutAvoidanceConfig>,
    pub(crate) auto_focus_scope: Option<unbound_input::ScopeId>,
    pub(crate) resizable: Option<ResizableSpec>,
    pub(crate) z_band_override: Option<unbound_abi::LayerTier>,
    pub(crate) motion: OverlayMotionKind,
    pub(crate) pending_range: (usize, usize),
    pub(crate) virtual_content_height: Option<f32>,
    pub(crate) virtual_body_node: Option<NodeId>,
}

impl PendingFlyoutPlacement {
    /// 解析在给定安全视口尺寸下的最小允许尺寸（启用 `resizable` 时尊重 `spec.min_size`）。
    #[must_use]
    pub(crate) fn resolved_min_size(&self, safe_size: Vec2) -> Vec2 {
        if let Some(ref spec) = self.resizable {
            let safe_w = safe_size.x.max(1.0);
            let safe_h = safe_size.y.max(1.0);
            let min_w = if spec.min_size.x.is_finite() {
                spec.min_size.x.max(1.0).min(safe_w)
            } else {
                1.0
            };
            let min_h = if spec.min_size.y.is_finite() {
                spec.min_size.y.max(1.0).min(safe_h)
            } else {
                1.0
            };
            Vec2::new(min_w, min_h)
        } else {
            self.sizing.min_size(safe_size)
        }
    }
}

/// 当帧活跃的可拖拽调尺寸 `Flyout` 运行时元数据（供指针派发与双击复位反解）。
#[derive(Clone, Debug)]
pub(crate) struct ActiveResizableFlyout {
    pub(crate) overlay_key: u64,
    pub(crate) spec: ResizableSpec,
    pub(crate) rect: Rect,
    pub(crate) handle_mask: u8,
    pub(crate) bounds: ResolvedResizeBounds,
}

/// 非重叠同级 `Flyout` `split_z` 合批计算输入项。
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct FlyoutBatchInput {
    /// 浮层节点键。
    pub key: u64,
    /// 本帧落位后的屏幕空间 AABB。
    pub bounds: Rect,
    /// 浮层类别。
    pub kind: OverlayKind,
    /// 可选父级浮层节点键（有父级时禁止与父级合并至同一 `split_z`）。
    pub parent_overlay: Option<u64>,
    /// 可选锚点宿主最高有效 Z（带锚点弹层必须至少落入 `POPUP_BASE` 且严格高于 `anchor_effective_z + 128`）。
    pub anchor_effective_z: Option<u16>,
}

/// 非重叠同级 `Flyout` `split_z` 合批分配结果。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct FlyoutTierAssignment {
    /// 浮层节点键。
    pub key: u64,
    /// 合批后分配的最终 `split_z` / `z_base`。
    pub batched_z: u16,
    /// 该浮层所属的层级序号（`0..`；`>= MAX_FLYOUT_BACKDROP_TIERS` 时触发自动降级）。
    pub tier_rank: usize,
}

/// 为一组活跃浮层计算非重叠同级 `split_z` 合批分配方案：
/// - 无 `parent_overlay` 嵌套且同属 `Popover | Menu` 或同属 `FloatingChrome | WindowOverlay`
///   的同级浮层，若屏幕 AABB 互不相交，通过贪心着色共享同一 `tier_rank` 与同一 `split_z`；
/// - 屏幕 AABB 相交或存在 `parent_overlay` 嵌套关系时，递增至更高的 `tier_rank` 与 `split_z`，
///   确保视觉遮挡顺序与嵌套模糊语义完全正确。
#[must_use]
pub fn assign_non_overlapping_flyout_tiers(
    inputs: &[FlyoutBatchInput],
) -> Vec<FlyoutTierAssignment> {
    assign_non_overlapping_flyout_tiers_with_floor(inputs, None)
}

/// 为一组活跃浮层计算非重叠同级 `split_z` 合批分配方案，并在存在激活态 `WindowContentOverlay`
/// 时将 `FloatingChrome` / `WindowOverlay` 悬浮面的起始基线抬升至 `window_content_overlay_z + 128` 以上。
#[must_use]
pub fn assign_non_overlapping_flyout_tiers_with_floor(
    inputs: &[FlyoutBatchInput],
    window_content_overlay_z: Option<u16>,
) -> Vec<FlyoutTierAssignment> {
    use unbound_abi::LayerTier;

    let popup_stride = LayerTier::TRANSIENT_POPUP_STRIDE;
    let popup_subband_max = LayerTier::TRANSIENT_POPUP_MAX.saturating_sub(popup_stride - 1);
    let modal_subband_max =
        LayerTier::MODAL_STACK_MAX.saturating_sub(LayerTier::MODAL_STACK_STRIDE);
    let topmost_subband_max = LayerTier::TOP_MOST_MAX;

    // 每个同级 popup / window_overlay tier 占用的屏幕矩形列表，用于 O(M) 贪心不相交合批。
    let mut popup_tier_rects: Vec<Vec<Rect>> = Vec::new();
    let mut window_overlay_tier_rects: Vec<Vec<Rect>> = Vec::new();
    let mut assigned_by_key: FxHashMap<u64, FlyoutTierAssignment> = FxHashMap::default();
    let mut result = Vec::with_capacity(inputs.len());

    for (idx, item) in inputs.iter().enumerate() {
        let anchor_floor = item.anchor_effective_z.map(|anchor_z| {
            LayerTier::TRANSIENT_POPUP_BASE.max(anchor_z.saturating_add(popup_stride))
        });
        let mut assignment = if let Some(parent_key) = item.parent_overlay {
            // 有父级浮层：严格位于父级之上至少一个步进，不与父级合批。
            let (parent_z, parent_rank) = assigned_by_key
                .get(&parent_key)
                .map_or((LayerTier::TRANSIENT_POPUP_BASE, 0usize), |p| {
                    (p.batched_z, p.tier_rank)
                });
            let next_rank = parent_rank.saturating_add(1);
            let max_z = match item.kind {
                OverlayKind::Tooltip => topmost_subband_max,
                OverlayKind::Toast | OverlayKind::HoverPreview => LayerTier::GLOBAL_NOTICE_MAX,
                OverlayKind::Modal => modal_subband_max,
                OverlayKind::Popover | OverlayKind::Menu => popup_subband_max,
                OverlayKind::FloatingChrome | OverlayKind::WindowOverlay => {
                    WINDOW_OVERLAY_SUBBAND_MAX
                }
            };
            let batched_z = parent_z
                .saturating_add(popup_stride)
                .min(max_z.max(parent_z));
            FlyoutTierAssignment {
                key: item.key,
                batched_z,
                tier_rank: next_rank,
            }
        } else if matches!(item.kind, OverlayKind::Popover | OverlayKind::Menu) {
            // 无父级嵌套的同级浮层：寻找首个与当前 AABB 互不相交的 tier 共享 split_z。
            let mut chosen_tier = None;
            for (tier_idx, rects) in popup_tier_rects.iter().enumerate() {
                if !rects
                    .iter()
                    .any(|existing| existing.intersects(&item.bounds))
                {
                    chosen_tier = Some(tier_idx);
                    break;
                }
            }
            let tier_rank = match chosen_tier {
                Some(t) => {
                    popup_tier_rects[t].push(item.bounds);
                    t
                }
                None => {
                    let t = popup_tier_rects.len();
                    popup_tier_rects.push(vec![item.bounds]);
                    t
                }
            };
            let tier_u16 = u16::try_from(tier_rank).unwrap_or(40).min(40);
            let base = anchor_floor.unwrap_or(LayerTier::TRANSIENT_POPUP_BASE);
            let max_z = if base > LayerTier::TRANSIENT_POPUP_BASE {
                topmost_subband_max
            } else {
                popup_subband_max
            };
            let batched_z = base
                .saturating_add(tier_u16.saturating_mul(popup_stride))
                .min(max_z);
            FlyoutTierAssignment {
                key: item.key,
                batched_z,
                tier_rank,
            }
        } else if matches!(
            item.kind,
            OverlayKind::FloatingChrome | OverlayKind::WindowOverlay
        ) {
            // 无父级嵌套的同级悬浮面：屏幕 AABB 互不相交时共享同一 `split_z` 分段，
            // 避免多枚互不遮挡的 HUD 悬浮岛各自占用一个 GPU 后景切分层而触发 `MAX_BACKDROP_TIERS` 降级。
            let mut chosen_tier = None;
            for (tier_idx, rects) in window_overlay_tier_rects.iter().enumerate() {
                if !rects
                    .iter()
                    .any(|existing| existing.intersects(&item.bounds))
                {
                    chosen_tier = Some(tier_idx);
                    break;
                }
            }
            let tier_rank = match chosen_tier {
                Some(t) => {
                    window_overlay_tier_rects[t].push(item.bounds);
                    t
                }
                None => {
                    let t = window_overlay_tier_rects.len();
                    window_overlay_tier_rects.push(vec![item.bounds]);
                    t
                }
            };
            let step = u16::try_from(tier_rank).unwrap_or(u16::MAX);
            let floor_base =
                window_content_overlay_z.map_or(LayerTier::GLOBAL_ISLAND_BASE, |wco_z| {
                    LayerTier::GLOBAL_ISLAND_BASE
                        .max(wco_z.saturating_add(WINDOW_OVERLAY_LAYER_STRIDE))
                });
            let effective_cap = WINDOW_OVERLAY_SUBBAND_MAX
                .max(floor_base)
                .min(topmost_subband_max);
            let batched_z = floor_base
                .saturating_add(step.saturating_mul(WINDOW_OVERLAY_LAYER_STRIDE))
                .min(effective_cap);
            FlyoutTierAssignment {
                key: item.key,
                batched_z,
                tier_rank,
            }
        } else {
            let batched_z = ViewBuilder::resolve_layer_tier_z(item.kind, idx);
            FlyoutTierAssignment {
                key: item.key,
                batched_z,
                tier_rank: 0,
            }
        };

        // 带锚点弹层强制满足 `batched_z >= max(TRANSIENT_POPUP_BASE, anchor_effective_z + stride)`。
        if let Some(floor) = anchor_floor {
            assignment.batched_z = assignment.batched_z.max(floor).min(topmost_subband_max);
        }

        assigned_by_key.insert(item.key, assignment);
        result.push(assignment);
    }

    result
}

/// 统一 `Flyout` 槽位构建器，在 `ViewBuilder::flyout` 闭包内按需声明固定头、吸顶副区、
/// 可滚动/虚拟化主体与固定底栏。
pub struct FlyoutSlots<'a, 'b> {
    ui: &'a mut ViewBuilder<'b>,
    flyout_key: u64,
    flyout_node: NodeId,
    flyout_z: u16,
    desc: &'a FlyoutDesc,
    header_built: bool,
    sticky_built: bool,
    body_built: bool,
    footer_built: bool,
    virtual_body_node: Option<NodeId>,
}

impl<'a, 'b> FlyoutSlots<'a, 'b> {
    /// 获取当前 `Flyout` 的浮层基准深度键（供虚拟列表或自定义子控件动态继承 `overlay_z`）。
    #[must_use]
    pub const fn overlay_z(&self) -> u16 {
        self.flyout_z
    }

    /// 声明固定不滚走的顶部主标题栏（自动在底部插入 1px 细分隔线）。
    #[track_caller]
    pub fn header(&mut self, build: impl FnOnce(&mut ViewBuilder<'b>)) {
        if self.header_built {
            return;
        }
        self.header_built = true;
        let pad = self.desc.padding.to_edges();
        let header_pad = Edges::ltrb(
            pad.left.max(12.0),
            pad.top.max(10.0),
            pad.right.max(12.0),
            pad.bottom.clamp(8.0, 10.0),
        );
        let mut header_desc = RawNodeDesc::container()
            .row()
            .width(Dim::percent(100.0))
            .padding(header_pad)
            .gap(8.0)
            .align(unbound_abi::Align::Center);
        header_desc.flex_shrink = 0.0;
        let header_key = mix_flyout_key(self.flyout_key, 0x464C_5948);
        self.ui.container(header_key, header_desc, build);
        self.emit_slot_divider(0x464C_5944);
    }

    /// 声明带标准 `×` 关闭图标按钮的顶部主标题栏（复用 [`Self::header`] 布局与底部细分隔线）。
    ///
    /// 左侧渲染标题文本，右侧统一渲染与 [`crate::StandardModal`] 同源的
    /// `IconButtonDesc::new(FluentIcon::Close, "Close").size(28.0).radius(4.0)`
    /// （仅展示 `×` 图标，无可见关闭文字，保留无障碍标签与 tooltip 语义）；
    /// 点击关闭按钮时以 `close_action` 作为节点键派发 `AppEvent::Click`。
    #[track_caller]
    pub fn header_with_close(&mut self, title: impl Into<String>, close_action: u64) {
        let title = title.into();
        let title_col_key = mix_flyout_key(self.flyout_key, 0x464C_5954);
        let title_text_key = mix_flyout_key(self.flyout_key, 0x464C_5955);
        self.header_bar_with_close(
            |left| {
                left.col_grow(title_col_key, 0.0, |title_col| {
                    title_col.text_wrapped(title_text_key, title, 14.0, 600);
                });
            },
            close_action,
        );
    }

    /// 声明自定义左侧内容与标准 `×` 关闭图标按钮的顶部主标题栏（复用 [`Self::header`] 布局与底部细分隔线）。
    ///
    /// 左侧弹性容器容纳 `build_left` 构建的任意标题或操作内容，右侧统一渲染与
    /// [`crate::StandardModal`] 同源的 `IconButtonDesc::new(FluentIcon::Close, "Close").size(28.0).radius(4.0)`
    /// （仅展示 `×` 图标，无可见关闭文字，保留无障碍标签与 tooltip 语义）；
    /// 点击关闭按钮时以 `close_action` 作为节点键派发 `AppEvent::Click`。
    #[track_caller]
    pub fn header_bar_with_close(
        &mut self,
        build_left: impl FnOnce(&mut ViewBuilder<'b>),
        close_action: u64,
    ) {
        let left_key = mix_flyout_key(self.flyout_key, 0x464C_594C);
        self.header(|hdr| {
            let mut left_desc = RawNodeDesc::container()
                .row()
                .align(unbound_abi::Align::Center)
                .gap(8.0);
            left_desc.flex_grow = 1.0;
            left_desc.flex_shrink = 1.0;
            left_desc.min_width = Dim::px(0.0);
            hdr.container(left_key, left_desc, build_left);

            let close_label =
                unbound_widgets::BuiltinWidgetLabels::for_locale(hdr.ctx.locale).close;
            let mut close_btn =
                unbound_widgets::IconButtonDesc::new(unbound_icons::FluentIcon::Close, close_label)
                    .size(28.0)
                    .radius(4.0);
            close_btn.background = Token::NONE;
            hdr.icon_button(close_action, close_btn);
        });
    }

    /// 声明位于主标题栏之下、不随主体滚走的吸顶副区（例如搜索框，自动在底部插入 1px 细分隔线）。
    #[track_caller]
    pub fn sticky_subheader(&mut self, build: impl FnOnce(&mut ViewBuilder<'b>)) {
        if self.sticky_built {
            return;
        }
        self.sticky_built = true;
        let pad = self.desc.padding.to_edges();
        let sticky_pad = Edges::ltrb(pad.left.max(8.0), 8.0, pad.right.max(8.0), 8.0);
        let mut sticky_desc = RawNodeDesc::container()
            .column()
            .width(Dim::percent(100.0))
            .padding(sticky_pad)
            .gap(6.0);
        sticky_desc.flex_shrink = 0.0;
        let sticky_key = mix_flyout_key(self.flyout_key, 0x464C_5953);
        self.ui.container(sticky_key, sticky_desc, build);
        self.emit_slot_divider(0x464C_5945);
    }

    /// 声明中间主体内容区：
    /// - `FlyoutScrollBody::Scrollable`：按 `axis`（`Vertical` / `Horizontal` / `Both`）自动接入滚动容器，
    ///   并将按需叠加滚动条贴齐 `Flyout` 外框边缘（纵向贴最右缘、横向贴底缘且均限在固定 Header/Footer 之间）；
    /// - `FlyoutScrollBody::None`：作为普通弹性列容器布局；
    /// - `FlyoutScrollBody::VirtualFixedRow`：退化为普通列容器（如需可见切片回调请调用 [`Self::body_virtual`]）。
    #[track_caller]
    pub fn body(&mut self, build: impl FnOnce(&mut ViewBuilder<'b>)) {
        if self.body_built {
            return;
        }
        self.body_built = true;
        let pad = self.desc.padding.to_edges();
        let body_key = mix_flyout_key(self.flyout_key, 0x464C_5942);
        match &self.desc.scroll {
            FlyoutScrollBody::Scrollable {
                axis,
                persistence,
                scrollbar_visibility,
                scrollbar_style,
            } => {
                // 滚动视口本身保持横向零内边距，并透传 `scrollbar_host_node = Some(flyout_node)`，
                // 使滚动条纵向严格限在固定 Header/Footer 之间、横向严格贴紧 Flyout 外框边缘。
                let mut scroll_flags = NodeFlags::CLIP;
                if axis.horizontal() {
                    scroll_flags |= NodeFlags::SCROLL_X;
                }
                if axis.vertical() {
                    scroll_flags |= NodeFlags::SCROLL_Y;
                }
                let mut scroll_desc = RawNodeDesc::container()
                    .column()
                    .width(Dim::percent(100.0))
                    .flags(scroll_flags);
                if axis.horizontal() {
                    // 启用横向滚动时关闭交叉轴默认 Stretch，避免 Taffy 将内层内容容器强行压回视口宽度。
                    scroll_desc = scroll_desc.align(unbound_abi::Align::FlexStart);
                }
                scroll_desc.flex_grow = 1.0;
                scroll_desc.flex_shrink = 1.0;
                scroll_desc.min_width = Dim::px(0.0);
                scroll_desc.min_height = Dim::px(0.0);

                let (effective_scroll_key, scroll_node) =
                    self.ui
                        .reconcile_node(body_key, scroll_desc, core::panic::Location::caller());
                self.ui.world.set_debug_meta_if_absent(
                    scroll_node,
                    NodeDebugMeta::new("FlyoutBodyScroll").with_role_name("ScrollView"),
                );

                let parent_saved = core::mem::replace(&mut self.ui.parent, scroll_node);
                let mut inner_desc = RawNodeDesc::container()
                    .column()
                    .padding(pad)
                    .gap(self.desc.gap);
                if axis.horizontal() {
                    // 启用横向滚动时允许内层内容容器按超宽子项自然撑开以触发横向溢出与水平滚动条，
                    // 同时在内容较窄时至少填满视口宽度。
                    inner_desc.min_width = Dim::percent(100.0);
                } else {
                    inner_desc = inner_desc.width(Dim::percent(100.0));
                }
                inner_desc.flex_shrink = 0.0;
                let content_key = mix_flyout_key(effective_scroll_key, 0x464C_5943);
                let (_, content_node) = self.ui.reconcile_node(
                    content_key,
                    inner_desc,
                    core::panic::Location::caller(),
                );

                let viewport_depth_z =
                    crate::container_depth_z_offset(self.flyout_z, self.ui.depth);
                self.ui.pending.push(PendingWidget {
                    key: effective_scroll_key,
                    node: scroll_node,
                    spec: WidgetSpec::ScrollScopeBegin(Box::new(crate::ScrollScopeBeginSpec {
                        scroll_key: effective_scroll_key,
                        content_node,
                        axis: *axis,
                        scrollbar_visibility: *scrollbar_visibility,
                        scrollbar_style: *scrollbar_style,
                        persistence: persistence.clone(),
                        viewport_depth_z,
                        scrollbar_host_rect: None,
                        scrollbar_host_node: Some(self.flyout_node),
                    })),
                    z_base: self.flyout_z,
                    depth_z: crate::container_depth_z_offset(
                        self.flyout_z,
                        self.ui.depth.saturating_sub(1),
                    ),
                });

                self.ui.parent = content_node;
                let prev_depth = self.ui.depth;
                self.ui.depth = self.ui.depth.saturating_add(1);
                build(self.ui);
                self.ui.depth = prev_depth;

                self.ui.pending.push(PendingWidget {
                    key: mix_flyout_key(effective_scroll_key, 0x464C_5946),
                    node: scroll_node,
                    spec: WidgetSpec::ScrollScopeEnd,
                    z_base: self.flyout_z,
                    depth_z: crate::container_depth_z_offset(
                        self.flyout_z,
                        self.ui.depth.saturating_sub(1),
                    ),
                });
                self.ui.parent = parent_saved;
            }
            FlyoutScrollBody::None | FlyoutScrollBody::VirtualFixedRow { .. } => {
                let mut body_desc = RawNodeDesc::container()
                    .column()
                    .width(Dim::percent(100.0))
                    .padding(pad)
                    .gap(self.desc.gap);
                body_desc.flex_grow = 1.0;
                body_desc.flex_shrink = 1.0;
                body_desc.min_height = Dim::px(0.0);
                self.ui.container(body_key, body_desc, build);
            }
        }
    }

    /// 声明固定行高虚拟化主体内容区（对应 [`FlyoutScrollBody::VirtualFixedRow`]）。
    ///
    /// 自动读取并本地钳制滚动偏移、计算 `FixedRowVirtualWindow` 可见切片、注册动态继承
    /// `overlay_z` 且贴齐 `Flyout` 最右缘的 [`ScrollableArea`]，避免硬编码 `POPUP_BASE + 100`
    /// 在多层浮层叠加时被底板遮挡。
    #[track_caller]
    pub fn body_virtual(
        &mut self,
        build: impl FnOnce(&mut ViewBuilder<'b>, FixedRowVirtualWindow),
    ) {
        if self.body_built {
            return;
        }
        self.body_built = true;

        let (row_height, total_rows, persistence, scrollbar_visibility, scrollbar_style) =
            match &self.desc.scroll {
                FlyoutScrollBody::VirtualFixedRow {
                    row_height,
                    total_rows,
                    persistence,
                    scrollbar_visibility,
                    scrollbar_style,
                } => (
                    row_height.max(1.0),
                    *total_rows,
                    persistence.clone(),
                    *scrollbar_visibility,
                    *scrollbar_style,
                ),
                _ => (
                    32.0,
                    0,
                    ScrollPersistence::Ephemeral,
                    ScrollBarVisibility::Auto,
                    ScrollBarStyle::DEFAULT,
                ),
            };

        let body_key = mix_flyout_key(self.flyout_key, 0x464C_5956);
        let effective_scroll_key = self.ui.scoped_key(body_key);
        let pad = self.desc.padding.to_edges();

        // 估算当前视口矩形（优先取上帧已布局矩形，首帧按当前视口安全区可用上限估算，避免硬编码 360dp 截断）。
        let prev_rect = self
            .ui
            .world
            .get(self.flyout_node)
            .map(|n| n.world_rect)
            .filter(|r| !r.is_empty())
            .unwrap_or_else(|| {
                let margin = self.desc.safe_margin.max(0.0);
                let safe_size = Vec2::new(
                    (self.ui.ctx.viewport.x - margin * 2.0).max(1.0),
                    (self.ui.ctx.viewport.y - margin * 2.0).max(1.0),
                );
                let max_sz = self.desc.sizing.max_size(safe_size);
                Rect::new(0.0, 0.0, max_sz.x, max_sz.y)
            });

        // 读取并本地钳制 scroll_y，消除高频过滤骤缩时触发额外 `force_rebuild` 帧。
        let content_h = (total_rows as f32) * row_height;
        let max_scroll = (content_h - prev_rect.height()).max(0.0);
        let scroll_y = {
            let mut store = self.ui.widget_state.borrow_mut();
            let st = store.use_state_or_init::<ScrollState>(effective_scroll_key, ScrollState::new);
            let clamped_y = st.offset().y.clamp(0.0, max_scroll);
            if (clamped_y - st.offset().y).abs() > 0.01 {
                let desc = unbound_widgets::ScrollViewDesc::new(
                    prev_rect,
                    Vec2::new(prev_rect.width(), content_h),
                );
                st.jump_to(&desc, Vec2::new(0.0, clamped_y));
            }
            clamped_y
        };

        let window = FixedRowVirtualWindow::new(prev_rect, row_height, total_rows, scroll_y);
        let scroll_z = self.flyout_z.saturating_add(56);
        let area = ScrollableArea::vertical(
            effective_scroll_key,
            prev_rect,
            window.total_content_height,
            persistence,
        )
        .with_visibility(scrollbar_visibility)
        .with_scrollbar_style(scrollbar_style)
        .with_scrollbar_host_rect(prev_rect)
        .with_z(scroll_z)
        .with_layer(unbound_input::HitLayer::TransientPopup);
        self.ui.collector.scroll_areas.push(area);

        let mut body_desc = RawNodeDesc::container()
            .column()
            .width(Dim::percent(100.0))
            .padding(pad)
            .flags(NodeFlags::CLIP);
        body_desc.flex_grow = 1.0;
        body_desc.flex_shrink = 1.0;
        body_desc.min_height = Dim::px(0.0);
        let body_node = self.ui.container(body_key, body_desc, |ui| {
            build(ui, window);
        });
        self.virtual_body_node = Some(body_node);
    }

    /// 声明固定不滚走的底部操作区（自动在顶部插入 1px 细分隔线）。
    #[track_caller]
    pub fn footer(&mut self, build: impl FnOnce(&mut ViewBuilder<'b>)) {
        if self.footer_built {
            return;
        }
        self.footer_built = true;
        self.emit_slot_divider(0x464C_5947);
        let pad = self.desc.padding.to_edges();
        let footer_pad = Edges::ltrb(
            pad.left.max(12.0),
            pad.top.clamp(8.0, 10.0),
            pad.right.max(12.0),
            pad.bottom.max(10.0),
        );
        let mut footer_desc = RawNodeDesc::container()
            .row()
            .width(Dim::percent(100.0))
            .padding(footer_pad)
            .gap(8.0)
            .align(unbound_abi::Align::Center)
            .justify(unbound_abi::Justify::FlexEnd);
        footer_desc.flex_shrink = 0.0;
        let footer_key = mix_flyout_key(self.flyout_key, 0x464C_594F);
        self.ui.container(footer_key, footer_desc, build);
    }

    fn emit_slot_divider(&mut self, salt: u64) {
        let mut div_desc = RawNodeDesc::container()
            .width(Dim::percent(100.0))
            .height(Dim::px(1.0))
            .fill_token(u32::from(Token::DIVIDER.raw()));
        div_desc.flex_shrink = 0.0;
        self.ui
            .container(mix_flyout_key(self.flyout_key, salt), div_desc, |_| {});
    }
}

impl<'a> ViewBuilder<'a> {
    /// 声明统一 `Flyout` 浮层（支持 Header / StickySubheader / Body / Footer 槽位、
    /// 单帧零闪烁自适应测量、互斥组、`SurfaceChrome::overlay` 自动降级与同级非重叠 `split_z` 合批）。
    #[track_caller]
    pub fn flyout(
        &mut self,
        key: u64,
        mut desc: FlyoutDesc,
        build: impl FnOnce(&mut FlyoutSlots<'_, 'a>),
    ) -> NodeId {
        let effective_key = self.scoped_key(key);
        // 防御直接改写公开字段 `desc.kind` 的锚定浮层，确保运行期统一钳制回 `Popover` 并在调试期告警。
        if matches!(desc.placement, FlyoutPlacement::Anchored { .. }) {
            if matches!(
                desc.kind,
                OverlayKind::WindowOverlay | OverlayKind::FloatingChrome
            ) {
                desc.kind = OverlayKind::Popover;
                desc.anchored_window_overlay_clamped = true;
            }
            if desc.anchored_window_overlay_clamped {
                #[cfg(debug_assertions)]
                tracing::warn!(
                    overlay_key = effective_key,
                    "Anchored flyout requested WindowOverlay/FloatingChrome kind; clamped to OverlayKind::Popover"
                );
            }
        }
        self.declared_overlays.insert(effective_key);
        if self.overlays.is_dismissed(effective_key) {
            return self.world.root();
        }

        // 解析父级浮层键（兼容未带作用域前缀的父键）。
        let resolved_parent = desc.parent_overlay.map(|parent_node| {
            let existing = self.overlays.stack().entries();
            if existing.iter().any(|e| e.node == parent_node) {
                parent_node
            } else {
                let scoped_parent = self.scoped_key(parent_node);
                if existing.iter().any(|e| e.node == scoped_parent) {
                    scoped_parent
                } else {
                    parent_node
                }
            }
        });

        let geometry_anchor = match desc.placement {
            FlyoutPlacement::Anchored { anchor_key, .. } => {
                Some(self.resolve_anchor_key(anchor_key))
            }
            FlyoutPlacement::Floating { .. } => None,
        };
        let lifecycle_anchor = desc
            .lifecycle_anchor
            .map(|anchor| self.resolve_anchor_key(anchor));

        // 首帧初始边界仅作为占位，真正精确边界由 `layout_pending` 首趟 Taffy 测量后回写。
        let initial_bounds = match desc.placement {
            FlyoutPlacement::Floating { origin } => Rect::new(origin.x, origin.y, 1.0, 1.0),
            FlyoutPlacement::Anchored { .. } => Rect::new(0.0, 0.0, 1.0, 1.0),
        };

        let was_open = self.overlays.stack().contains(effective_key);
        let overlay_scope_id = match desc.kind {
            OverlayKind::Modal
            | OverlayKind::Menu
            | OverlayKind::Popover
            | OverlayKind::WindowOverlay => Some(unbound_input::ScopeId::from_raw(effective_key)),
            OverlayKind::FloatingChrome
            | OverlayKind::HoverPreview
            | OverlayKind::Tooltip
            | OverlayKind::Toast => None,
        };

        let mut entry = match desc.kind {
            OverlayKind::Menu => {
                OverlayEntry::menu(effective_key, geometry_anchor.unwrap_or(0), initial_bounds)
            }
            OverlayKind::HoverPreview => OverlayEntry::hover_preview(
                effective_key,
                geometry_anchor.unwrap_or(0),
                initial_bounds,
            ),
            OverlayKind::Tooltip => {
                OverlayEntry::tooltip(effective_key, geometry_anchor.unwrap_or(0), initial_bounds)
            }
            OverlayKind::Toast => OverlayEntry::toast(effective_key, initial_bounds),
            OverlayKind::FloatingChrome => {
                OverlayEntry::floating_chrome(effective_key, initial_bounds)
            }
            OverlayKind::WindowOverlay => {
                OverlayEntry::window_overlay(effective_key, initial_bounds)
            }
            OverlayKind::Modal => OverlayEntry::modal(
                effective_key,
                initial_bounds,
                unbound_input::ScopeId::from_raw(effective_key),
            ),
            OverlayKind::Popover => {
                let anchor =
                    geometry_anchor.map_or(unbound_widgets::overlay::OverlayAnchor::SelfKey, |k| {
                        unbound_widgets::overlay::OverlayAnchor::Mounted(
                            unbound_widgets::overlay::MountedKey::from_raw(k),
                        )
                    });
                OverlayEntry::popover(effective_key, anchor, initial_bounds)
            }
        }
        .with_geometry_anchor(geometry_anchor)
        .with_lifecycle_anchor(lifecycle_anchor)
        .with_prefer_native_popup(desc.prefer_native_popup);
        entry.focus_scope = overlay_scope_id;

        if let Some(group) = desc.exclusive_group {
            entry = entry.with_exclusive_group(group);
        }
        if let Some(parent) = resolved_parent {
            entry = entry.with_parent_overlay(parent);
        }

        let _ = self
            .overlays
            .open_declared_with_escape(entry, desc.escape_dismissible, self.focus);

        let entries = self.overlays.stack().entries();
        let stack_idx = entries
            .iter()
            .position(|e| e.node == effective_key)
            .unwrap_or(0);
        let initial_z = Self::effective_overlay_z(entries, stack_idx);

        // 基于视口安全区计算 Taffy 测量上下界（宽/高各自独立支持 Auto 与 Fixed）。
        let margin = desc.safe_margin.max(0.0);
        let safe_size = Vec2::new(
            (self.ctx.viewport.x - margin * 2.0).max(1.0),
            (self.ctx.viewport.y - margin * 2.0).max(1.0),
        );
        let opacity = desc.effective_opacity();
        let mut container_desc = RawNodeDesc::container()
            .column()
            .absolute()
            .radius(desc.radius)
            .opacity(opacity)
            .flags(NodeFlags::CLIP)
            .z_index(unbound_abi::LayerDepth::from_packed(unbound_abi::PackedZ(
                initial_z,
            )))
            .portal_root();
        container_desc.flex_shrink = 0.0;

        // 构建期始终按默认自适应结构输出，保留 `retain_key` 维持 Ephemeral 生命周期，
        // 统一交由 `layout_pending` 首趟测量 `content_fit` 后结合跨层 `ExclusionZone` 求解单一边界并逐轴重排。
        if desc.resizable.is_some() {
            self.widget_state.borrow_mut().retain_key(effective_key);
        }
        let is_popup_resizing = self.popup_resize_session.is_dragging_popup(effective_key);
        let effective_dragging = desc.is_dragging_or_resizing || is_popup_resizing;

        match desc.sizing.width {
            FlyoutExtent::Fixed(w) => {
                container_desc = container_desc.width(Dim::px(w.max(1.0).min(safe_size.x)));
            }
            FlyoutExtent::Auto { .. } | FlyoutExtent::Capped { .. } => {
                container_desc = container_desc.width(Dim::AUTO);
                container_desc.min_width = Dim::px(desc.sizing.width.resolved_min(safe_size.x));
                container_desc.max_width = Dim::px(desc.sizing.width.resolved_max(safe_size.x));
            }
        }
        match desc.sizing.height {
            FlyoutExtent::Fixed(h) => {
                container_desc = container_desc.height(Dim::px(h.max(1.0).min(safe_size.y)));
            }
            FlyoutExtent::Auto { .. } | FlyoutExtent::Capped { .. } => {
                container_desc = container_desc.height(Dim::AUTO);
                container_desc.min_height = Dim::px(desc.sizing.height.resolved_min(safe_size.y));
                container_desc.max_height = Dim::px(desc.sizing.height.resolved_max(safe_size.y));
            }
        }
        if let FlyoutPlacement::Floating { origin } = desc.placement {
            container_desc.inset = Edges::trbl(origin.x, origin.y, 0.0, 0.0);
        }

        let is_tooltip = desc.kind == OverlayKind::Tooltip;
        let parent_saved = core::mem::replace(&mut self.parent, self.world.root());
        let z_saved = core::mem::replace(&mut self.z_base, initial_z);
        let next_in_tooltip = self.in_tooltip_overlay || is_tooltip;
        let in_tooltip_saved = core::mem::replace(&mut self.in_tooltip_overlay, next_in_tooltip);
        let depth_saved = self.depth;
        self.depth = self.depth.saturating_add(1);

        let (_, overlay_node) =
            self.reconcile_node(key, container_desc, core::panic::Location::caller());
        self.world.set_debug_meta_if_absent(
            overlay_node,
            NodeDebugMeta::new("Flyout").with_role_name("Flyout"),
        );

        let pending_start = self.pending.len();
        let use_popup_slide = desc.motion == OverlayMotionKind::PopupSlide;
        if use_popup_slide {
            self.pending.push(PendingWidget {
                key: mix_flyout_key(
                    effective_key,
                    crate::overlay_motion::POPUP_SLIDE_SCOPE_BEGIN_SALT,
                ),
                node: overlay_node,
                spec: WidgetSpec::PopupSlideScopeBegin {
                    panel_key: effective_key,
                    panel_rect: Rect::ZERO,
                    edge: unbound_anim::SlideEdge::FromTop,
                },
                z_base: initial_z,
                depth_z: crate::container_depth_z_offset(initial_z, self.depth.saturating_sub(1)),
            });
        }
        // 先插入 `SurfaceChrome::overlay` 底板，确保其位于全部子内容之前发射。
        let initial_override = desc.resolve_surface_override(0, is_popup_resizing);
        let chrome = SurfaceChrome::overlay(Rect::ZERO, initial_z)
            .with_node(effective_key)
            .with_radius(desc.radius)
            .with_elevation(desc.elevation)
            .with_opacity(opacity)
            .with_override_opt(initial_override);
        self.pending.push(PendingWidget {
            key: effective_key,
            node: overlay_node,
            spec: WidgetSpec::SurfaceChrome(chrome),
            z_base: initial_z,
            depth_z: crate::container_depth_z_offset(initial_z, self.depth.saturating_sub(1)),
        });

        self.parent = overlay_node;
        let apply_child_opacity = opacity < 0.9999;
        if apply_child_opacity {
            self.pending.push(PendingWidget {
                key: 0,
                node: overlay_node,
                spec: WidgetSpec::OpacityScopeBegin { opacity },
                z_base: initial_z,
                depth_z: crate::container_depth_z_offset(initial_z, self.depth.saturating_sub(1)),
            });
        }
        if let Some(scope_id) = overlay_scope_id {
            let mut scope = unbound_input::FocusScope::new(scope_id);
            if desc.kind == OverlayKind::Modal {
                scope = scope.with_navigation(unbound_input::TabNavigationMode::Cycle);
            } else if desc.kind == OverlayKind::WindowOverlay {
                scope = scope.with_landmark(true);
            }
            if desc.auto_focus_on_open {
                scope = scope.with_self_focusable(true);
            }
            self.pending.push(PendingWidget {
                key: mix_flyout_key(effective_key, 0x464C_594B),
                node: overlay_node,
                spec: WidgetSpec::FocusScopeBegin(scope),
                z_base: initial_z,
                depth_z: crate::container_depth_z_offset(initial_z, self.depth.saturating_sub(1)),
            });
        }
        let cta_scope_saved = self
            .overlay_primary_cta_scope
            .replace((effective_key, false));
        let virtual_body_node = self.with_owner_scope(effective_key, |ui| {
            let mut slots = FlyoutSlots {
                ui,
                flyout_key: effective_key,
                flyout_node: overlay_node,
                flyout_z: initial_z,
                desc: &desc,
                header_built: false,
                sticky_built: false,
                body_built: false,
                footer_built: false,
                virtual_body_node: None,
            };
            build(&mut slots);
            slots.virtual_body_node
        });
        self.overlay_primary_cta_scope = cta_scope_saved;
        if overlay_scope_id.is_some() {
            self.pending.push(PendingWidget {
                key: mix_flyout_key(effective_key, 0x464C_594D),
                node: overlay_node,
                spec: WidgetSpec::FocusScopeEnd,
                z_base: initial_z,
                depth_z: crate::container_depth_z_offset(initial_z, self.depth.saturating_sub(1)),
            });
        }
        if apply_child_opacity {
            self.pending.push(PendingWidget {
                key: 0,
                node: overlay_node,
                spec: WidgetSpec::OpacityScopeEnd,
                z_base: initial_z,
                depth_z: crate::container_depth_z_offset(initial_z, self.depth.saturating_sub(1)),
            });
        }
        if use_popup_slide {
            self.pending.push(PendingWidget {
                key: mix_flyout_key(
                    effective_key,
                    crate::overlay_motion::POPUP_SLIDE_SCOPE_END_SALT,
                ),
                node: overlay_node,
                spec: WidgetSpec::PopupSlideScopeEnd,
                z_base: initial_z,
                depth_z: crate::container_depth_z_offset(initial_z, self.depth.saturating_sub(1)),
            });
        }
        let pending_end = self.pending.len();

        self.depth = depth_saved;
        self.in_tooltip_overlay = in_tooltip_saved;
        self.z_base = z_saved;
        self.parent = parent_saved;

        self.overlay_pending_ranges
            .push((effective_key, overlay_node, pending_start, pending_end));

        let normalized_placement = match desc.placement {
            FlyoutPlacement::Anchored { placement, gap, .. } => FlyoutPlacement::Anchored {
                anchor_key: geometry_anchor.unwrap_or(0),
                placement,
                gap,
            },
            FlyoutPlacement::Floating { origin } => FlyoutPlacement::Floating { origin },
        };
        let virtual_content_height = match desc.scroll {
            FlyoutScrollBody::VirtualFixedRow {
                row_height,
                total_rows,
                ..
            } => Some((total_rows as f32) * row_height.max(1.0)),
            _ => None,
        };
        self.pending_flyout_placements.push(PendingFlyoutPlacement {
            overlay_key: effective_key,
            overlay_node,
            placement: normalized_placement,
            sizing: desc.sizing,
            safe_margin: desc.safe_margin,
            kind: desc.kind,
            parent_overlay: resolved_parent,
            explicit_surface_override: desc.surface_override,
            is_dragging_or_resizing: effective_dragging,
            avoidance: desc.avoidance,
            auto_focus_scope: (!was_open && desc.auto_focus_on_open)
                .then_some(overlay_scope_id)
                .flatten(),
            resizable: desc.resizable,
            z_band_override: None,
            motion: desc.motion,
            pending_range: (pending_start, pending_end),
            virtual_content_height,
            virtual_body_node,
        });

        overlay_node
    }

    /// 快捷声明仅含主体内容的 `Flyout` 浮层。
    #[track_caller]
    pub fn flyout_simple(
        &mut self,
        key: u64,
        desc: FlyoutDesc,
        build_body: impl FnOnce(&mut Self),
    ) -> NodeId {
        self.flyout(key, desc, |slots| {
            slots.body(build_body);
        })
    }

    /// 将单向跨层排除区上报至本帧视口级 [`crate::avoidance_session::AvoidanceSession`]。
    ///
    /// 该排除区属于帧级声明式存储：仅在当前帧生效，若下一帧不再声明会自动清空，
    /// 不影响通过 `avoidance_session_mut().register_exclusion_zone(...)` 注册的持久排除区。
    pub fn register_avoidance_exclusion_zone(
        &mut self,
        zone: unbound_widgets::avoidance::ExclusionZone,
    ) {
        if !zone.rect.is_empty() && zone.rect.is_finite() {
            self.avoidance_exclusion_zones
                .push(FrameExclusionZoneDecl::Static(zone));
        }
    }

    /// 绑定布局节点键（`node_key`）声明本帧单向跨层排除区。
    ///
    /// 在 Taffy 首趟布局完成后实时解析该节点的最新 `world_rect`，
    /// 彻底消除窗口缩放或工具条显隐首帧的 1 帧滞后闪烁。
    pub fn register_avoidance_exclusion_node(&mut self, node_key: u64, gap: Option<f32>) {
        let resolved = self.resolve_anchor_key(node_key);
        self.avoidance_exclusion_zones
            .push(FrameExclusionZoneDecl::NodeKey {
                node_key: resolved,
                gap,
            });
    }

    /// 解析锚点键（若原始键已挂载或已在本帧出现则原样返回，否则尝试加上当前作用域前缀）。
    fn resolve_anchor_key(&self, raw_anchor: u64) -> u64 {
        if self.seen_keys.contains(&raw_anchor)
            || self.node_keys.contains_key(&raw_anchor)
            || crate::live_sub_widget_rect(self.sub_widget_rects, self.layout_revision, raw_anchor)
                .is_some()
        {
            raw_anchor
        } else {
            let scoped = self.scoped_key(raw_anchor);
            if self.seen_keys.contains(&scoped)
                || self.node_keys.contains_key(&scoped)
                || crate::live_sub_widget_rect(self.sub_widget_rects, self.layout_revision, scoped)
                    .is_some()
            {
                scoped
            } else {
                raw_anchor
            }
        }
    }
}

/// 确定性混合派生子插槽节点键。
#[inline]
const fn mix_flyout_key(base: u64, salt: u64) -> u64 {
    base.wrapping_mul(0x9E37_79B9_7F4A_7C15).wrapping_add(salt)
}

#[cfg(test)]
mod tests {
    use super::*;
    use unbound_abi::LayerTier;

    #[test]
    fn non_overlapping_sibling_flyouts_share_same_split_z() {
        let inputs = [
            FlyoutBatchInput {
                key: 1,
                bounds: Rect::new(20.0, 20.0, 240.0, 200.0),
                kind: OverlayKind::Popover,
                parent_overlay: None,
                anchor_effective_z: None,
            },
            FlyoutBatchInput {
                key: 2,
                bounds: Rect::new(400.0, 20.0, 240.0, 200.0),
                kind: OverlayKind::Popover,
                parent_overlay: None,
                anchor_effective_z: None,
            },
            FlyoutBatchInput {
                key: 3,
                bounds: Rect::new(800.0, 20.0, 240.0, 200.0),
                kind: OverlayKind::Menu,
                parent_overlay: None,
                anchor_effective_z: None,
            },
        ];

        let assigned = assign_non_overlapping_flyout_tiers(&inputs);
        assert_eq!(assigned.len(), 3);
        assert_eq!(assigned[0].batched_z, LayerTier::TRANSIENT_POPUP_BASE);
        assert_eq!(assigned[1].batched_z, LayerTier::TRANSIENT_POPUP_BASE);
        assert_eq!(assigned[2].batched_z, LayerTier::TRANSIENT_POPUP_BASE);
        assert!(assigned.iter().all(|a| a.tier_rank == 0));
    }

    #[test]
    fn overlapping_or_nested_flyouts_escalate_split_z() {
        let inputs = [
            FlyoutBatchInput {
                key: 10,
                bounds: Rect::new(100.0, 100.0, 260.0, 220.0),
                kind: OverlayKind::Popover,
                parent_overlay: None,
                anchor_effective_z: None,
            },
            // 与 key=10 重叠 -> 必须递增至 tier 1。
            FlyoutBatchInput {
                key: 11,
                bounds: Rect::new(200.0, 150.0, 260.0, 220.0),
                kind: OverlayKind::Popover,
                parent_overlay: None,
                anchor_effective_z: None,
            },
            // 嵌套在 key=10 之下，即使几何不重叠也必须位于父级之上。
            FlyoutBatchInput {
                key: 12,
                bounds: Rect::new(700.0, 100.0, 180.0, 140.0),
                kind: OverlayKind::Menu,
                parent_overlay: Some(10),
                anchor_effective_z: None,
            },
        ];

        let assigned = assign_non_overlapping_flyout_tiers(&inputs);
        assert_eq!(assigned[0].tier_rank, 0);
        assert_eq!(assigned[1].tier_rank, 1);
        assert!(assigned[1].batched_z > assigned[0].batched_z);
        assert!(assigned[2].batched_z > assigned[0].batched_z);
        assert_eq!(assigned[2].tier_rank, 1);
    }

    #[test]
    fn flyout_surface_override_auto_degrades_on_tier_limit_native_popup_or_resize() {
        let base = FlyoutDesc::anchored(1, Placement::BottomStart);
        assert_eq!(base.resolve_surface_override(0, false), None);
        assert_eq!(base.resolve_surface_override(3, false), None);
        // 超过 MAX_FLYOUT_BACKDROP_TIERS (4) 自动降级为 Translucent 跳过模糊 Pass。
        assert_eq!(
            base.resolve_surface_override(4, false),
            Some(SurfaceOverride::Style(SurfaceStyle::Translucent))
        );
        // 运行时活跃 resize 期间自动降级。
        assert_eq!(
            base.resolve_surface_override(0, true),
            Some(SurfaceOverride::Style(SurfaceStyle::Translucent))
        );

        // 仅声明 `prefer_native_popup(true)` 但仍在主窗内联绘制时，禁止静态降级，保持继承全局材质。
        let native = base.clone().with_prefer_native_popup(true);
        assert_eq!(native.resolve_surface_override(0, false), None);
        assert_eq!(
            native.resolve_surface_override_for_host(0, false, false),
            None
        );
        // 仅当真正脱离主窗由独立原生子窗独立绘制时，才自动降级为 Translucent。
        assert_eq!(
            native.resolve_surface_override_for_host(0, false, true),
            Some(SurfaceOverride::Style(SurfaceStyle::Translucent))
        );

        let dragging = base.clone().with_dragging_or_resizing(true);
        assert_eq!(
            dragging.resolve_surface_override(0, false),
            Some(SurfaceOverride::Style(SurfaceStyle::Translucent))
        );

        // 用户显式覆写始终优先（即使同时命中超限、拖拽缩放与独立原生子窗）。
        let explicit = base.with_surface_override(SurfaceOverride::Style(SurfaceStyle::Solid));
        assert_eq!(
            explicit.resolve_surface_override(5, true),
            Some(SurfaceOverride::Style(SurfaceStyle::Solid))
        );
        assert_eq!(
            explicit.resolve_surface_override_for_host(5, true, true),
            Some(SurfaceOverride::Style(SurfaceStyle::Solid))
        );
    }

    #[test]
    fn flyout_scroll_body_defaults_to_vertical_and_supports_with_axis() {
        assert!(matches!(
            FlyoutScrollBody::default(),
            FlyoutScrollBody::Scrollable {
                axis: ScrollAxis::Vertical,
                ..
            }
        ));
        assert!(matches!(
            FlyoutScrollBody::scrollable(ScrollPersistence::Ephemeral),
            FlyoutScrollBody::Scrollable {
                axis: ScrollAxis::Vertical,
                ..
            }
        ));
        assert!(matches!(
            FlyoutScrollBody::scrollable(ScrollPersistence::Ephemeral)
                .with_axis(ScrollAxis::Horizontal),
            FlyoutScrollBody::Scrollable {
                axis: ScrollAxis::Horizontal,
                ..
            }
        ));
        assert!(matches!(
            FlyoutScrollBody::scrollable(ScrollPersistence::Ephemeral).with_axis(ScrollAxis::Both),
            FlyoutScrollBody::Scrollable {
                axis: ScrollAxis::Both,
                ..
            }
        ));
        assert_eq!(
            FlyoutScrollBody::None.with_axis(ScrollAxis::Both),
            FlyoutScrollBody::None
        );
    }

    #[test]
    fn flyout_extent_variants_and_sizing_prevent_accidental_height_caps() {
        // Auto 变体默认无显式像素上限，始终跟随安全区上限。
        let auto = FlyoutExtent::auto(64.0);
        assert_eq!(auto, FlyoutExtent::Auto { min: 64.0 });
        assert_eq!(auto.resolved_min(1064.0), 64.0);
        assert_eq!(auto.resolved_max(1064.0), 1064.0);
        assert_eq!(auto.resolved_min(40.0), 40.0);
        assert_eq!(auto.resolved_max(40.0), 40.0);

        // Capped 变体按显式上限与安全区二者取小。
        let capped = FlyoutExtent::capped(120.0, 420.0);
        assert_eq!(
            capped,
            FlyoutExtent::Capped {
                min: 120.0,
                max: 420.0
            }
        );
        assert_eq!(capped.resolved_min(1064.0), 120.0);
        assert_eq!(capped.resolved_max(1064.0), 420.0);
        assert_eq!(capped.resolved_max(300.0), 300.0);

        // Fixed 变体在安全区内保持固定，超限时受安全区保护。
        let fixed = FlyoutExtent::fixed(320.0);
        assert_eq!(fixed.resolved_min(1064.0), 320.0);
        assert_eq!(fixed.resolved_max(1064.0), 320.0);
        assert_eq!(fixed.resolved_max(200.0), 200.0);

        // fixed_width_auto_height 不再接收 max_height，高度始终为无上限 Auto。
        let sizing = FlyoutSizing::fixed_width_auto_height(280.0, 72.0);
        assert_eq!(sizing.width, FlyoutExtent::Fixed(280.0));
        assert_eq!(sizing.height, FlyoutExtent::Auto { min: 72.0 });

        // FlyoutDesc::floating(origin, width) 不得静默降级为固定高度。
        let floating = FlyoutDesc::floating(Vec2::new(24.0, 32.0), 300.0);
        assert_eq!(
            floating.placement,
            FlyoutPlacement::Floating {
                origin: Vec2::new(24.0, 32.0)
            }
        );
        assert_eq!(floating.sizing.width, FlyoutExtent::Fixed(300.0));
        assert_eq!(floating.sizing.height, FlyoutExtent::Auto { min: 48.0 });

        // FlyoutDesc::floating_at(origin) 保持默认宽封顶 + 高自适应。
        let floating_at = FlyoutDesc::floating_at(Vec2::new(16.0, 20.0));
        assert_eq!(floating_at.sizing, FlyoutSizing::default());
    }

    #[test]
    fn anchored_flyout_with_window_overlay_or_floating_chrome_clamps_to_popover() {
        let clamped_win =
            FlyoutDesc::anchored(42, Placement::BottomStart).with_kind(OverlayKind::WindowOverlay);
        assert_eq!(clamped_win.kind, OverlayKind::Popover);
        assert!(clamped_win.anchored_window_overlay_clamped);
        assert!(clamped_win.auto_focus_on_open);

        let clamped_chrome =
            FlyoutDesc::anchored(42, Placement::BottomStart).with_kind(OverlayKind::FloatingChrome);
        assert_eq!(clamped_chrome.kind, OverlayKind::Popover);
        assert!(clamped_chrome.anchored_window_overlay_clamped);

        // 自由定位浮层允许保留 WindowOverlay / FloatingChrome。
        let floating_win =
            FlyoutDesc::floating_at(Vec2::new(20.0, 20.0)).with_kind(OverlayKind::WindowOverlay);
        assert_eq!(floating_win.kind, OverlayKind::WindowOverlay);
        assert!(!floating_win.anchored_window_overlay_clamped);
    }

    #[test]
    fn assign_tiers_lifts_anchored_flyouts_above_high_z_host_and_steps_window_overlays() {
        let inputs = [
            FlyoutBatchInput {
                key: 100,
                bounds: Rect::new(10.0, 10.0, 200.0, 120.0),
                kind: OverlayKind::WindowOverlay,
                parent_overlay: None,
                anchor_effective_z: None,
            },
            FlyoutBatchInput {
                key: 101,
                bounds: Rect::new(30.0, 30.0, 200.0, 120.0),
                kind: OverlayKind::FloatingChrome,
                parent_overlay: None,
                anchor_effective_z: None,
            },
            // 锚定在高 Z 宿主（z=2_980）内的弹层：最低落入 POPUP_BASE (10_000)。
            FlyoutBatchInput {
                key: 102,
                bounds: Rect::new(50.0, 50.0, 180.0, 100.0),
                kind: OverlayKind::Popover,
                parent_overlay: None,
                anchor_effective_z: Some(2_980),
            },
            // 锚定在 Modal (z=50_000) 内的弹层：自动抬升至 >= 50_128。
            FlyoutBatchInput {
                key: 103,
                bounds: Rect::new(60.0, 60.0, 180.0, 100.0),
                kind: OverlayKind::Popover,
                parent_overlay: None,
                anchor_effective_z: Some(50_000),
            },
        ];

        let assigned = assign_non_overlapping_flyout_tiers(&inputs);
        assert_eq!(assigned[0].batched_z, LayerTier::GLOBAL_ISLAND_BASE);
        assert_eq!(
            assigned[1].batched_z,
            LayerTier::GLOBAL_ISLAND_BASE + WINDOW_OVERLAY_LAYER_STRIDE
        );
        assert!(assigned[2].batched_z >= LayerTier::TRANSIENT_POPUP_BASE);
        assert!(assigned[2].batched_z >= 2_980 + 128);
        assert!(assigned[3].batched_z >= 50_000 + 128);
        assert!(assigned[3].batched_z > assigned[2].batched_z);
    }

    #[test]
    fn assign_tiers_with_window_content_overlay_lifts_floating_chrome_baseline() {
        let inputs = [
            FlyoutBatchInput {
                key: 200,
                bounds: Rect::new(10.0, 10.0, 220.0, 140.0),
                kind: OverlayKind::FloatingChrome,
                parent_overlay: None,
                anchor_effective_z: None,
            },
            FlyoutBatchInput {
                key: 201,
                bounds: Rect::new(40.0, 40.0, 220.0, 140.0),
                kind: OverlayKind::FloatingChrome,
                parent_overlay: None,
                anchor_effective_z: None,
            },
            FlyoutBatchInput {
                key: 202,
                bounds: Rect::new(300.0, 10.0, 180.0, 100.0),
                kind: OverlayKind::Popover,
                parent_overlay: None,
                anchor_effective_z: None,
            },
        ];

        // 存在位于 GlobalIsland 内的覆盖层 (z=12_300) 时，FloatingChrome 起始基线抬升至 >= 12_300 + 128。
        let lifted = assign_non_overlapping_flyout_tiers_with_floor(&inputs, Some(12_300));
        assert_eq!(lifted[0].batched_z, 12_300 + WINDOW_OVERLAY_LAYER_STRIDE);
        assert_eq!(
            lifted[1].batched_z,
            12_300 + WINDOW_OVERLAY_LAYER_STRIDE * 2
        );
        assert_eq!(lifted[2].batched_z, LayerTier::TRANSIENT_POPUP_BASE);

        // 无 WindowContentOverlay 时保持原始 GLOBAL_ISLAND_BASE (12_288)。
        let default_assigned = assign_non_overlapping_flyout_tiers_with_floor(&inputs, None);
        assert_eq!(default_assigned[0].batched_z, LayerTier::GLOBAL_ISLAND_BASE);
        assert_eq!(
            default_assigned[1].batched_z,
            LayerTier::GLOBAL_ISLAND_BASE + WINDOW_OVERLAY_LAYER_STRIDE
        );
    }

    #[test]
    fn assign_tiers_with_high_wco_z_never_truncates_floating_chrome_below_floor() {
        let inputs = [FlyoutBatchInput {
            key: 210,
            bounds: Rect::new(10.0, 10.0, 220.0, 140.0),
            kind: OverlayKind::FloatingChrome,
            parent_overlay: None,
            anchor_effective_z: None,
        }];

        for wco_z in [8_900u16, WINDOW_CONTENT_OVERLAY_Z_MAX] {
            let assigned = assign_non_overlapping_flyout_tiers_with_floor(&inputs, Some(wco_z));
            assert!(
                assigned[0].batched_z >= wco_z + WINDOW_OVERLAY_LAYER_STRIDE,
                "wco_z={wco_z} must keep FloatingChrome >= {}, got {}",
                wco_z + WINDOW_OVERLAY_LAYER_STRIDE,
                assigned[0].batched_z
            );
            assert!(assigned[0].batched_z <= WINDOW_OVERLAY_SUBBAND_MAX);
        }

        // 即使直接传入超过 WINDOW_CONTENT_OVERLAY_Z_MAX 的极端值，也不反向截断至 <= wco_z。
        let extreme = assign_non_overlapping_flyout_tiers_with_floor(&inputs, Some(16_300));
        assert!(extreme[0].batched_z >= 16_300 + WINDOW_OVERLAY_LAYER_STRIDE);
    }

    #[test]
    fn five_disjoint_floating_chrome_islands_share_single_backdrop_tier() {
        let inputs = [
            FlyoutBatchInput {
                key: 300,
                bounds: Rect::new(16.0, 16.0, 220.0, 48.0),
                kind: OverlayKind::FloatingChrome,
                parent_overlay: None,
                anchor_effective_z: None,
            },
            FlyoutBatchInput {
                key: 301,
                bounds: Rect::new(500.0, 16.0, 240.0, 44.0),
                kind: OverlayKind::FloatingChrome,
                parent_overlay: None,
                anchor_effective_z: None,
            },
            FlyoutBatchInput {
                key: 302,
                bounds: Rect::new(1020.0, 16.0, 220.0, 48.0),
                kind: OverlayKind::FloatingChrome,
                parent_overlay: None,
                anchor_effective_z: None,
            },
            FlyoutBatchInput {
                key: 303,
                bounds: Rect::new(16.0, 620.0, 260.0, 64.0),
                kind: OverlayKind::FloatingChrome,
                parent_overlay: None,
                anchor_effective_z: None,
            },
            FlyoutBatchInput {
                key: 304,
                bounds: Rect::new(1000.0, 600.0, 240.0, 84.0),
                kind: OverlayKind::WindowOverlay,
                parent_overlay: None,
                anchor_effective_z: None,
            },
        ];

        let assigned = assign_non_overlapping_flyout_tiers_with_floor(&inputs, None);
        assert_eq!(assigned.len(), 5);
        for item in &assigned {
            assert_eq!(item.batched_z, LayerTier::GLOBAL_ISLAND_BASE);
            assert_eq!(item.tier_rank, 0);
        }

        // 与第 1 个悬浮岛重叠的第 6 个悬浮岛必须递增至 tier 1。
        let mut with_overlap = inputs.to_vec();
        with_overlap.push(FlyoutBatchInput {
            key: 305,
            bounds: Rect::new(32.0, 24.0, 200.0, 60.0),
            kind: OverlayKind::FloatingChrome,
            parent_overlay: None,
            anchor_effective_z: None,
        });
        let assigned_overlap = assign_non_overlapping_flyout_tiers_with_floor(&with_overlap, None);
        assert_eq!(assigned_overlap[5].tier_rank, 1);
        assert_eq!(
            assigned_overlap[5].batched_z,
            LayerTier::GLOBAL_ISLAND_BASE + WINDOW_OVERLAY_LAYER_STRIDE
        );
    }

    #[test]
    fn flyout_opacity_defaults_to_one_and_clamps_invalid_values() {
        let anchored = FlyoutDesc::anchored(1, Placement::BottomStart);
        assert_eq!(anchored.opacity, 1.0);
        assert_eq!(anchored.effective_opacity(), 1.0);
        assert_eq!(anchored.radius(), ACRYLIC_OVERLAY_RADIUS);

        let floating = FlyoutDesc::floating_at(Vec2::new(10.0, 20.0));
        assert_eq!(floating.opacity, 1.0);
        assert_eq!(floating.effective_opacity(), 1.0);

        assert_eq!(
            floating.clone().with_opacity(0.35).effective_opacity(),
            0.35
        );
        assert_eq!(floating.clone().with_opacity(-0.5).effective_opacity(), 0.0);
        assert_eq!(floating.clone().with_opacity(1.8).effective_opacity(), 1.0);
        assert_eq!(
            floating.clone().with_opacity(f32::NAN).effective_opacity(),
            1.0
        );
        assert_eq!(
            floating
                .clone()
                .with_opacity(f32::INFINITY)
                .effective_opacity(),
            1.0
        );

        let mut mutated = floating;
        mutated.opacity = -2.0;
        assert_eq!(mutated.effective_opacity(), 0.0);
        mutated.opacity = f32::NAN;
        assert_eq!(mutated.effective_opacity(), 1.0);
    }
}
