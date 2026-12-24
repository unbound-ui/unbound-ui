//! 滚动容器、独立按需叠加滚动条内核与虚拟列表回放。
//!
//! [`ScrollBarDesc`] 与 [`emit_scrollbar`] 提供不依赖 [`ScrollViewDesc`] 裁剪与变换的
//! 独立 Win11 按需叠加滚动条内核，可供自带虚拟化或自定义裁剪区的复合组件直接挂载。
//!
//! [`ScrollViewDesc`] 描述视口；[`ScrollState`] 持有滚动偏移量及其弹簧状态。
//! 两者均不持有子控件：子元素由调用方输出，并由 [`ScrollViewOutput::clip`] 裁剪、
//! 由 [`ScrollViewOutput::transform`] 平移。这正是亚像素滚动零开销的原因——
//! 滚动仅修改单个 `GpuTransform`，而不会修改任何子图元。
//!
//! 虚拟列表通过 [`update_virtual_list`] 接入：每帧重算一次可见窗口，
//! 当仅亚行偏移发生变化时返回 `WindowUpdate::offset_only`，实现**零**重新绑定。

use std::fmt;

use serde::{Deserialize, Serialize};
use unbound_abi::Edges;
use unbound_anim::{MotionCategory, MotionPolicy, Spring2, SpringPreset};
use unbound_gpu::data::{GpuClipNode, GpuPrimitiveInstance, GpuTransform, PrimType, SubElement};
use unbound_input::{CursorKind, HitRegion};
use unbound_math::{Rect, Vec2};
use unbound_theme::Token;
use unbound_world::virtualize::VirtualList;

use crate::primitive::surface;
use crate::{ControlState, PointerPhase, SceneCollector, WidgetDesc, WidgetOutput};

/// 滚动视图所在的界面层。
pub const SCROLL_LAYER: unbound_input::HitLayer = unbound_input::HitLayer::Flow;
/// 滚动条占据的带宽（逻辑像素）。
///
/// WinUI 3 的 `ScrollBarSize` = 12：它既是滚动条的命中带宽度，
/// 也是悬停展开后滑块矩形（含透明描边）与轨道胶囊的宽度。
pub const SCROLLBAR_WIDTH: f32 = 12.0;
/// 滚动条滑块的最小长度（逻辑像素）。
///
/// WinUI `ScrollBarVerticalThumbMinHeight` / `ScrollBarHorizontalThumbMinWidth` = 30。
pub const MIN_THUMB: f32 = 30.0;
/// 悬停 / 拖拽时滑块实际可见的宽度（逻辑像素）。
///
/// WinUI：`ScrollBarSize`(12) − `ScrollBarThumbStrokeThickness`(6) = 6；
/// 配合 `ScrollBarCornerRadius` 3，圆角正好是宽度的一半。
pub const SCROLLBAR_THUMB_WIDTH: f32 = 6.0;
/// 静止（收起）态滑块实际可见的宽度（逻辑像素）。
///
/// WinUI：`ScrollBarVerticalThumbMinWidth`(8) − `ScrollBarThumbStrokeThickness`(6) = 2，
/// 即 Windows 11 那条 2px 细线；轨道透明、无箭头按钮。
pub const SCROLLBAR_THUMB_IDLE_WIDTH: f32 = 2.0;
/// 轨道距视口边缘的内缩距离（逻辑像素，对应 WinUI `ScrollBarThumbOffset` = 2）。
pub const SCROLLBAR_EDGE_INSET: f32 = 2.0;
/// 静止态 2px 细指示条的半透明度（溢出时一眼可见，不依赖非零滚动历史）。
pub const SCROLLBAR_IDLE_OPACITY: f32 = 0.55;
/// 展开态（悬停 / 拖拽 / `AlwaysExpanded`）滑块不透明度。
pub const SCROLLBAR_EXPANDED_OPACITY: f32 = 1.0;
/// 展开态半透明轨道胶囊不透明度。
pub const SCROLLBAR_TRACK_CAPSULE_OPACITY: f32 = 0.78;
/// 垂直滚动条滑块子命中位掩码（与 `ScrollView` 历史位域兼容）。
pub const SCROLLBAR_VERTICAL_THUMB_HIT_MASK: u64 = 1 << 63;
/// 水平滚动条滑块子命中位掩码（与 `ScrollView` 历史位域兼容）。
pub const SCROLLBAR_HORIZONTAL_THUMB_HIT_MASK: u64 = 1 << 62;
/// 垂直滚动条轨道子命中位掩码（用于点击轨道翻页与悬停热区识别）。
pub const SCROLLBAR_VERTICAL_TRACK_HIT_MASK: u64 = 1 << 61;
/// 水平滚动条轨道子命中位掩码（用于点击轨道翻页与悬停热区识别）。
pub const SCROLLBAR_HORIZONTAL_TRACK_HIT_MASK: u64 = 1 << 60;
/// 最后一次滚动后滚动条保持可见的时长（秒）。
pub const SCROLLBAR_HOLD: f32 = 1.0;
/// 保持时间到期后的淡出时长。
pub const SCROLLBAR_FADE: f32 = 0.25;
/// 惯性甩动将释放速度投射到弹簧目标的时长系数。
pub const FLING_PROJECTION: f32 = 0.25;

/// 滚动视图允许滚动的坐标轴。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum ScrollAxis {
    #[default]
    Vertical,
    Horizontal,
    Both,
}

impl ScrollAxis {
    pub fn vertical(self) -> bool {
        matches!(self, Self::Vertical | Self::Both)
    }

    pub fn horizontal(self) -> bool {
        matches!(self, Self::Horizontal | Self::Both)
    }
}

/// 正在交互或发射的单轴滚动条方向。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum ScrollbarAxis {
    Horizontal,
    #[default]
    Vertical,
}

impl ScrollbarAxis {
    /// 当前滚动轴是否为水平方向。
    #[must_use]
    pub const fn horizontal(self) -> bool {
        matches!(self, Self::Horizontal)
    }
}

/// 生成滚动条滑块子命中节点标识。
#[must_use]
pub const fn scrollbar_thumb_node(owner: u64, axis: ScrollbarAxis) -> u64 {
    match axis {
        ScrollbarAxis::Vertical => owner ^ SCROLLBAR_VERTICAL_THUMB_HIT_MASK,
        ScrollbarAxis::Horizontal => owner ^ SCROLLBAR_HORIZONTAL_THUMB_HIT_MASK,
    }
}

/// 生成滚动条轨道子命中节点标识。
#[must_use]
pub const fn scrollbar_track_node(owner: u64, axis: ScrollbarAxis) -> u64 {
    match axis {
        ScrollbarAxis::Vertical => owner ^ SCROLLBAR_VERTICAL_TRACK_HIT_MASK,
        ScrollbarAxis::Horizontal => owner ^ SCROLLBAR_HORIZONTAL_TRACK_HIT_MASK,
    }
}

/// 按需叠加滚动条的可见性策略。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum ScrollBarVisibility {
    /// 默认 Win11 按需策略：未溢出不发射任何图元与命中区；溢出静止态渲染 2px 半透明细指示条，
    /// 悬停滚动条热区或拖拽滑块时展开为 6px 粗滑块 + 半透明轨道胶囊。
    #[default]
    Auto,
    /// 溢出时始终以 6px 粗滑块 + 半透明轨道胶囊的展开态呈现；未溢出仍不发射。
    AlwaysExpanded,
    /// 始终隐藏：无论是否溢出均不发射任何图元与命中区。
    Hidden,
}

/// 叠加滚动条的人机厚度与轨道交互配置。
///
/// 默认值与 Win11 既有规格完全一致（命中带 `12.0`、静止滑块 `2.0`、展开滑块 `6.0`、
/// 空白滑道点击执行原生翻页 `intercept_track_click = false`），保持 100% 向后兼容。
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct ScrollBarStyle {
    /// 滚动条命中带宽（逻辑像素，默认 [`SCROLLBAR_WIDTH`] = 12.0）。
    pub hit_width: f32,
    /// 静止（收起）态滑块可见厚度（逻辑像素，默认 [`SCROLLBAR_THUMB_IDLE_WIDTH`] = 2.0）。
    pub idle_thumb_thickness: f32,
    /// 展开（悬停 / 拖拽 / `AlwaysExpanded`）态滑块可见厚度（逻辑像素，默认 [`SCROLLBAR_THUMB_WIDTH`] = 6.0）。
    pub expanded_thumb_thickness: f32,
    /// 是否由宿主拦截空白滑道左键按压（默认 `false` 保持原有翻页行为；
    /// 为 `true` 时空白滑道按压不触发 `page_offset_for_track_click`，交由宿主处理精准跳转或擦洗拖拽，
    /// 而滑块原生拖拽依然照常工作）。
    pub intercept_track_click: bool,
}

impl Default for ScrollBarStyle {
    fn default() -> Self {
        Self::DEFAULT
    }
}

impl ScrollBarStyle {
    /// 与既有 Win11 默认参数完全一致的常量配置（`12.0 / 2.0 / 6.0 / false`）。
    pub const DEFAULT: Self = Self {
        hit_width: SCROLLBAR_WIDTH,
        idle_thumb_thickness: SCROLLBAR_THUMB_IDLE_WIDTH,
        expanded_thumb_thickness: SCROLLBAR_THUMB_WIDTH,
        intercept_track_click: false,
    };

    /// 创建默认滚动条样式配置。
    #[must_use]
    pub const fn new() -> Self {
        Self::DEFAULT
    }

    /// 设置滚动条命中带宽（逻辑像素）。
    #[must_use]
    pub const fn with_hit_width(mut self, hit_width: f32) -> Self {
        self.hit_width = hit_width;
        self
    }

    /// 设置静止态滑块可见厚度（逻辑像素）。
    #[must_use]
    pub const fn with_idle_thumb_thickness(mut self, thickness: f32) -> Self {
        self.idle_thumb_thickness = thickness;
        self
    }

    /// 设置展开态滑块可见厚度（逻辑像素）。
    #[must_use]
    pub const fn with_expanded_thumb_thickness(mut self, thickness: f32) -> Self {
        self.expanded_thumb_thickness = thickness;
        self
    }

    /// 设置是否由宿主拦截空白滑道左键按压。
    #[must_use]
    pub const fn with_intercept_track_click(mut self, intercept: bool) -> Self {
        self.intercept_track_click = intercept;
        self
    }
}

/// 轨道上的滑块长度；由绘制与拖拽共用，确保两条路径下的滑块行程计算完全一致。
fn thumb_length(track_length: f32, viewport: f32, content: f32) -> f32 {
    if !track_length.is_finite() || track_length <= 0.0 {
        return 0.0;
    }
    if !viewport.is_finite() || !content.is_finite() || content <= 0.0 || viewport <= 0.0 {
        return track_length;
    }
    let ratio = (viewport / content).clamp(0.0, 1.0);
    (track_length * ratio).max(MIN_THUMB).min(track_length)
}

/// 把命中带内的滑块收窄成 WinUI 的可见宽度。
///
/// 命中带保持 [`SCROLLBAR_WIDTH`] 全宽且贴齐容器边缘；
/// 静止态（2px 细条）与展开态（6px 粗条）统一仅扣一次 [`SCROLLBAR_EDGE_INSET`]（2px），
/// 垂直滚动条靠右对齐至 `track.max().x - SCROLLBAR_EDGE_INSET - visible`，
/// 水平滚动条靠底对齐至 `track.max().y - SCROLLBAR_EDGE_INSET - height`。
fn visible_thumb_rect(thumb: Rect, width: f32, horizontal: bool) -> Rect {
    if horizontal {
        let height = width.min(thumb.size.y);
        let y = (thumb.max().y - SCROLLBAR_EDGE_INSET - height).max(thumb.origin.y);
        Rect::new(thumb.origin.x, y, thumb.size.x, height)
    } else {
        let visible = width.min(thumb.size.x);
        let x = (thumb.max().x - SCROLLBAR_EDGE_INSET - visible).max(thumb.origin.x);
        Rect::new(x, thumb.origin.y, visible, thumb.size.y)
    }
}

/// 嵌套可滚动区域触及边界时的滚轮链策略（对齐 CSS `overscroll-behavior` 与 Chromium Blink）。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum OverscrollBehavior {
    /// 默认行为：当前区域已触及边界或该轴不可滚时，将未消费的滚轮增量冒泡给外层 `ScrollableArea`。
    #[default]
    Auto,
    /// 阻断滚轮链：即使已触及边界也不向外层 `ScrollableArea` 冒泡。
    Contain,
}

/// 框架级统一可滚动区域描述（参照 Chromium Blink `ScrollableArea` / ADR-0056）。
///
/// 任意复合控件（经 `WidgetOutput.scroll_areas`）或应用壳层（经 `SceneCollector::register_scroll_area`）
/// 声明此结构后，运行时即自动接管其滚动偏移单一事实源、Win11 叠加滚动条合成、滑块拖拽、
/// 轨道翻页/跳转、平滑滚轮链与全仓中键自动滚动。
/// 与单次运行期 `NodeId` 解耦的稳定持久化语义键（ADR-0062）。
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct PersistKey(String);

impl PersistKey {
    /// 从稳定语义字符串构造持久化键。
    #[must_use]
    pub fn new(key: impl Into<String>) -> Self {
        Self(key.into())
    }

    /// 返回底层只读字符串切片。
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl From<&str> for PersistKey {
    fn from(value: &str) -> Self {
        Self(value.to_owned())
    }
}

impl From<String> for PersistKey {
    fn from(value: String) -> Self {
        Self(value)
    }
}

impl fmt::Display for PersistKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// `ScrollableArea` 必须显式声明的持久化归类策略（ADR-0062）。
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ScrollPersistence {
    /// 显式瞬态：绝不导出到跨重启持久化快照。
    Ephemeral,
    /// 跨重启持久化：按稳定语义键导出与延迟水合。
    Persist(PersistKey),
}

impl ScrollPersistence {
    /// 快捷构造持久化策略。
    #[must_use]
    pub fn persist(key: impl Into<String>) -> Self {
        Self::Persist(PersistKey::new(key))
    }

    /// 快捷构造显式瞬态策略。
    #[must_use]
    pub const fn ephemeral() -> Self {
        Self::Ephemeral
    }

    /// 若属于持久化策略则返回对应的稳定语义键。
    #[must_use]
    pub fn persist_key(&self) -> Option<&PersistKey> {
        match self {
            Self::Ephemeral => None,
            Self::Persist(key) => Some(key),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ScrollableArea {
    /// 稳定区域键（同时作为运行时 `ScrollState` 存储键与滚动条命中所有者键）。
    pub id: u64,
    /// 显式持久化归类策略（强制声明为 `Persist(PersistKey)` 或 `Ephemeral`）。
    pub persistence: ScrollPersistence,
    /// 可滚动视口矩形（不含固定表头或页脚）。
    pub viewport: Rect,
    /// 完整可滚动内容尺寸。
    pub content_size: Vec2,
    /// 允许滚动的坐标轴。
    pub axis: ScrollAxis,
    /// 叠加滚动条显示策略。
    pub scrollbar_visibility: ScrollBarVisibility,
    /// 叠加滚动条人机厚度与轨道点击拦截配置。
    pub scrollbar_style: ScrollBarStyle,
    /// 是否允许中键自动滚动（默认 `true`）。
    pub auto_scroll: bool,
    /// 嵌套滚轮链策略（默认 `OverscrollBehavior::Auto`）。
    pub overscroll_behavior: OverscrollBehavior,
    /// 叠加滚动条合成层级（绘制于视口内容之上）。
    pub z: u16,
    /// 叠加滚动条命中层（默认 `SCROLL_LAYER`）。
    pub layer: unbound_input::HitLayer,
    /// 可选外层裁剪节点索引（`CLIP_NONE` 表示不额外裁剪）。
    pub clip_idx: u32,
    /// 是否由运行时自动合成叠加滚动条图元与热区（离线路径已自行发射滚动条的控件设为 `false`）。
    pub synthesize_scrollbar: bool,
    /// 可选滚动条锚定宿主外框矩形（如浮层外框；设置后垂直条右缘锚定至 `host.max().x`，水平条底缘锚定至 `host.max().y`）。
    pub scrollbar_host_rect: Option<Rect>,
    /// 固定吸顶、吸底或侧栏遮挡内边距（逻辑像素，默认 [`Edges::ZERO`]，供自动 `BringIntoView` 计算安全可见区）。
    pub sticky_insets: Edges,
    /// 可选宿主世界节点（双键分离：保留 `id` 为稳定状态/持久化键，当 `id` 未挂载为独立世界树节点时经 `host_node` 沿父链追溯浮层归属、键盘翻页与 `BringIntoView`）。
    pub host_node: Option<unbound_world::NodeId>,
}

impl ScrollableArea {
    /// 创建垂直可滚动区域描述（强制显式声明 `persistence`，默认开启按需叠加滚动条与中键自动滚动）。
    #[must_use]
    pub const fn vertical(
        id: u64,
        viewport: Rect,
        content_height: f32,
        persistence: ScrollPersistence,
    ) -> Self {
        Self {
            id,
            persistence,
            viewport,
            content_size: Vec2::new(viewport.size.x, content_height),
            axis: ScrollAxis::Vertical,
            scrollbar_visibility: ScrollBarVisibility::Auto,
            scrollbar_style: ScrollBarStyle::DEFAULT,
            auto_scroll: true,
            overscroll_behavior: OverscrollBehavior::Auto,
            z: 0,
            layer: SCROLL_LAYER,
            clip_idx: unbound_gpu::CLIP_NONE,
            synthesize_scrollbar: true,
            scrollbar_host_rect: None,
            sticky_insets: Edges::ZERO,
            host_node: None,
        }
    }

    /// 创建水平可滚动区域描述（强制显式声明 `persistence`）。
    #[must_use]
    pub const fn horizontal(
        id: u64,
        viewport: Rect,
        content_width: f32,
        persistence: ScrollPersistence,
    ) -> Self {
        Self {
            id,
            persistence,
            viewport,
            content_size: Vec2::new(content_width, viewport.size.y),
            axis: ScrollAxis::Horizontal,
            scrollbar_visibility: ScrollBarVisibility::Auto,
            scrollbar_style: ScrollBarStyle::DEFAULT,
            auto_scroll: true,
            overscroll_behavior: OverscrollBehavior::Auto,
            z: 0,
            layer: SCROLL_LAYER,
            clip_idx: unbound_gpu::CLIP_NONE,
            synthesize_scrollbar: true,
            scrollbar_host_rect: None,
            sticky_insets: Edges::ZERO,
            host_node: None,
        }
    }

    /// 创建双轴可滚动区域描述（强制显式声明 `persistence`）。
    #[must_use]
    pub fn both(
        id: u64,
        viewport: Rect,
        content_size: Vec2,
        persistence: ScrollPersistence,
    ) -> Self {
        Self {
            id,
            persistence,
            viewport,
            content_size,
            axis: ScrollAxis::Both,
            scrollbar_visibility: ScrollBarVisibility::Auto,
            scrollbar_style: ScrollBarStyle::DEFAULT,
            auto_scroll: true,
            overscroll_behavior: OverscrollBehavior::Auto,
            z: 0,
            layer: SCROLL_LAYER,
            clip_idx: unbound_gpu::CLIP_NONE,
            synthesize_scrollbar: true,
            scrollbar_host_rect: None,
            sticky_insets: Edges::ZERO,
            host_node: None,
        }
    }

    /// 覆盖持久化策略（常用于复合控件输出在宿主侧绑定业务语义键）。
    #[must_use]
    pub fn with_persistence(mut self, persistence: ScrollPersistence) -> Self {
        self.persistence = persistence;
        self
    }

    /// 设置滚动条可见策略。
    #[must_use]
    pub const fn with_visibility(mut self, visibility: ScrollBarVisibility) -> Self {
        self.scrollbar_visibility = visibility;
        self
    }

    /// 设置滚动条人机厚度与轨道交互样式。
    #[must_use]
    pub const fn with_scrollbar_style(mut self, style: ScrollBarStyle) -> Self {
        self.scrollbar_style = style;
        self
    }

    /// 设置是否由宿主拦截空白滑道左键按压。
    #[must_use]
    pub const fn with_intercept_track_click(mut self, intercept: bool) -> Self {
        self.scrollbar_style.intercept_track_click = intercept;
        self
    }

    /// 设置是否允许中键自动滚动。
    #[must_use]
    pub const fn with_auto_scroll(mut self, enabled: bool) -> Self {
        self.auto_scroll = enabled;
        self
    }

    /// 设置嵌套滚轮链策略。
    #[must_use]
    pub const fn with_overscroll_behavior(mut self, behavior: OverscrollBehavior) -> Self {
        self.overscroll_behavior = behavior;
        self
    }

    /// 设置滚动条绘制深度。
    #[must_use]
    pub const fn with_z(mut self, z: u16) -> Self {
        self.z = z;
        self
    }

    /// 设置命中层。
    #[must_use]
    pub const fn with_layer(mut self, layer: unbound_input::HitLayer) -> Self {
        self.layer = layer;
        self
    }

    /// 设置外层裁剪索引。
    #[must_use]
    pub const fn with_clip_idx(mut self, clip_idx: u32) -> Self {
        self.clip_idx = clip_idx;
        self
    }

    /// 设置是否由运行时自动合成叠加滚动条。
    #[must_use]
    pub const fn with_synthesize_scrollbar(mut self, synthesize: bool) -> Self {
        self.synthesize_scrollbar = synthesize;
        self
    }

    /// 设置滚动条视觉与命中锚定的宿主外框矩形（如浮层面板外框）。
    #[must_use]
    pub const fn with_scrollbar_host_rect(mut self, rect: Rect) -> Self {
        self.scrollbar_host_rect = Some(rect);
        self
    }

    /// 设置固定吸顶、吸底或侧栏遮挡内边距（供自动 `BringIntoView` 扣除安全可见区余量）。
    #[must_use]
    pub const fn with_sticky_insets(mut self, insets: Edges) -> Self {
        self.sticky_insets = insets;
        self
    }

    /// 设置滚动区挂载的宿主世界节点（双键分离：保留 `id` 为稳定状态/持久化键，经 `host_node` 关联世界树父链）。
    #[must_use]
    pub const fn with_host_node(mut self, host_node: unbound_world::NodeId) -> Self {
        self.host_node = Some(host_node);
        self
    }

    /// 从既有 [`ScrollBarDesc`] 推导可滚动区域描述（默认 `synthesize_scrollbar = false`，供离线自绘滚动条的复合控件注册运行时交互）。
    #[must_use]
    pub fn from_scrollbar_desc(
        id: u64,
        bar: &ScrollBarDesc,
        persistence: ScrollPersistence,
    ) -> Self {
        let (axis, content_size) = match bar.axis {
            ScrollbarAxis::Vertical => (
                ScrollAxis::Vertical,
                Vec2::new(bar.viewport_rect.size.x, bar.content_extent),
            ),
            ScrollbarAxis::Horizontal => (
                ScrollAxis::Horizontal,
                Vec2::new(bar.content_extent, bar.viewport_rect.size.y),
            ),
        };
        Self {
            id,
            persistence,
            viewport: bar.viewport_rect,
            content_size,
            axis,
            scrollbar_visibility: bar.visibility,
            scrollbar_style: ScrollBarStyle {
                hit_width: bar.width,
                idle_thumb_thickness: bar.idle_thumb_thickness,
                expanded_thumb_thickness: bar.expanded_thumb_thickness,
                intercept_track_click: bar.intercept_track_click,
            },
            auto_scroll: !bar.disabled,
            overscroll_behavior: OverscrollBehavior::Auto,
            z: bar.z,
            layer: bar.layer,
            clip_idx: unbound_gpu::CLIP_NONE,
            synthesize_scrollbar: false,
            scrollbar_host_rect: None,
            sticky_insets: Edges::ZERO,
            host_node: None,
        }
    }

    /// 转换为等效的 [`ScrollViewDesc`]，用于复用边界计算、滚动条几何与拖拽数学。
    #[must_use]
    pub fn to_scroll_view_desc(&self) -> ScrollViewDesc {
        let mut desc = ScrollViewDesc::new(self.viewport, self.content_size);
        desc.axis = self.axis;
        desc.z = self.z;
        desc.scrollbar_visibility = self.scrollbar_visibility;
        desc.scrollbar_style = self.scrollbar_style;
        desc.scrollbar_width = self.scrollbar_style.hit_width.max(1.0);
        desc.scrollbar_host_rect = self.scrollbar_host_rect;
        desc
    }
}

/// 独立于 [`ScrollViewDesc`] 的 Win11 按需叠加滚动条描述符。
///
/// 该描述符不接管宿主的 `clip` 与 `transform`，供自带虚拟化或自定义裁剪区的复合组件一键复用。
#[derive(Clone, Debug, PartialEq)]
pub struct ScrollBarDesc {
    /// 宿主可滚动内容视口矩形（逻辑像素）。
    pub viewport_rect: Rect,
    /// 沿滚动轴的完整内容长度（逻辑像素）。
    pub content_extent: f32,
    /// 沿滚动轴的当前滚动偏移量（逻辑像素）。
    pub scroll_offset: f32,
    /// 滚动轴方向。
    pub axis: ScrollbarAxis,
    /// 可见性策略（默认 [`ScrollBarVisibility::Auto`]）。
    pub visibility: ScrollBarVisibility,
    /// 绘制顺序键（展开态轨道胶囊位于 `z`，滑块位于 `z + 1`）。
    pub z: u16,
    /// 命中层（默认 [`SCROLL_LAYER`]）。
    pub layer: unbound_input::HitLayer,
    /// 滚动条占据的命中带宽（逻辑像素，默认 [`SCROLLBAR_WIDTH`] = 12）。
    pub width: f32,
    /// 静止（收起）态滑块可见厚度（逻辑像素，默认 [`SCROLLBAR_THUMB_IDLE_WIDTH`] = 2）。
    pub idle_thumb_thickness: f32,
    /// 展开（悬停 / 拖拽 / `AlwaysExpanded`）态滑块可见厚度（逻辑像素，默认 [`SCROLLBAR_THUMB_WIDTH`] = 6）。
    pub expanded_thumb_thickness: f32,
    /// 是否由宿主拦截空白滑道左键按压（默认 `false`）。
    pub intercept_track_click: bool,
    /// 沿滚动轴末端预留的避让长度（双轴并存时避免角落交叠；默认 `0.0`）。
    pub end_inset: f32,
    /// 指针是否悬停在滚动条热区（轨道或滑块）上。
    pub hovered: bool,
    /// 滑块是否正在被拖拽或按压。
    pub dragging: bool,
    /// 滚动条是否处于禁用态。
    pub disabled: bool,
    /// 可选的外部不透明度覆盖；为 `None` 时按 Win11 策略自动取静止 0.55 / 展开 1.0。
    pub opacity_override: Option<f32>,
}

impl ScrollBarDesc {
    /// 构造指定坐标轴的按需叠加滚动条描述符。
    #[must_use]
    pub fn new(
        viewport_rect: Rect,
        content_extent: f32,
        scroll_offset: f32,
        axis: ScrollbarAxis,
    ) -> Self {
        Self {
            viewport_rect,
            content_extent,
            scroll_offset,
            axis,
            visibility: ScrollBarVisibility::Auto,
            z: 700,
            layer: SCROLL_LAYER,
            width: SCROLLBAR_WIDTH,
            idle_thumb_thickness: SCROLLBAR_THUMB_IDLE_WIDTH,
            expanded_thumb_thickness: SCROLLBAR_THUMB_WIDTH,
            intercept_track_click: false,
            end_inset: 0.0,
            hovered: false,
            dragging: false,
            disabled: false,
            opacity_override: None,
        }
    }

    /// 构造垂直按需叠加滚动条描述符。
    #[must_use]
    pub fn vertical(viewport_rect: Rect, content_extent: f32, scroll_offset: f32) -> Self {
        Self::new(
            viewport_rect,
            content_extent,
            scroll_offset,
            ScrollbarAxis::Vertical,
        )
    }

    /// 构造水平按需叠加滚动条描述符。
    #[must_use]
    pub fn horizontal(viewport_rect: Rect, content_extent: f32, scroll_offset: f32) -> Self {
        Self::new(
            viewport_rect,
            content_extent,
            scroll_offset,
            ScrollbarAxis::Horizontal,
        )
    }

    /// 应用 [`ScrollBarStyle`] 人机厚度与轨道交互配置。
    #[must_use]
    pub fn with_style(mut self, style: ScrollBarStyle) -> Self {
        self.width = style.hit_width.max(1.0);
        self.idle_thumb_thickness = style.idle_thumb_thickness.max(1.0);
        self.expanded_thumb_thickness = style.expanded_thumb_thickness.max(1.0);
        self.intercept_track_click = style.intercept_track_click;
        self
    }

    /// 提取当前描述符等效的 [`ScrollBarStyle`]。
    #[must_use]
    pub const fn style(&self) -> ScrollBarStyle {
        ScrollBarStyle {
            hit_width: self.width,
            idle_thumb_thickness: self.idle_thumb_thickness,
            expanded_thumb_thickness: self.expanded_thumb_thickness,
            intercept_track_click: self.intercept_track_click,
        }
    }

    /// 沿当前滚动轴的视口长度。
    #[must_use]
    pub fn viewport_extent(&self) -> f32 {
        if self.axis.horizontal() {
            self.viewport_rect.width()
        } else {
            self.viewport_rect.height()
        }
    }

    /// 沿当前滚动轴允许的最大滚动偏移量。
    #[must_use]
    pub fn max_offset(&self) -> f32 {
        let viewport = self.viewport_extent();
        if !self.content_extent.is_finite() || !viewport.is_finite() {
            return 0.0;
        }
        let max_off = self.content_extent - viewport.max(0.0);
        if max_off.is_finite() {
            max_off.max(0.0)
        } else {
            0.0
        }
    }

    /// 内容是否溢出视口。
    #[must_use]
    pub fn is_overflowing(&self) -> bool {
        let viewport = self.viewport_extent();
        viewport.is_finite()
            && self.content_extent.is_finite()
            && viewport > 0.0
            && self.content_extent > viewport
    }

    /// 在当前可见性策略与溢出状态下，是否应当发射滚动条图元与命中区。
    #[must_use]
    pub fn is_visible(&self) -> bool {
        self.visibility != ScrollBarVisibility::Hidden && self.is_overflowing()
    }

    /// 当前是否处于展开态（6px 粗滑块 + 半透明轨道胶囊）。
    #[must_use]
    pub fn is_expanded(&self) -> bool {
        self.visibility == ScrollBarVisibility::AlwaysExpanded || self.hovered || self.dragging
    }

    /// 滚动条轨道矩形（命中带与展开态轨道胶囊共用）。
    ///
    /// 轨道贴齐视口右边缘（垂直）与底边缘（水平），不额外内缩，
    /// 保证鼠标甩到容器最边缘即可直接悬停或拖拽。
    #[must_use]
    pub fn track_rect(&self) -> Rect {
        match self.axis {
            ScrollbarAxis::Horizontal => {
                let len = (self.viewport_rect.width() - self.end_inset).max(0.0);
                Rect::new(
                    self.viewport_rect.origin.x,
                    self.viewport_rect.max().y - self.width,
                    len,
                    self.width,
                )
            }
            ScrollbarAxis::Vertical => {
                let len = (self.viewport_rect.height() - self.end_inset).max(0.0);
                Rect::new(
                    self.viewport_rect.max().x - self.width,
                    self.viewport_rect.origin.y,
                    self.width,
                    len,
                )
            }
        }
    }

    /// 当前滚动偏移量对应的滑块命中矩形（保持 [`Self::width`] 全宽）。
    #[must_use]
    pub fn thumb_rect(&self) -> Rect {
        let track = self.track_rect();
        let horizontal = self.axis.horizontal();
        let viewport = self.viewport_extent();
        let track_length = if horizontal {
            track.width()
        } else {
            track.height()
        };
        if !self.is_overflowing() || !track_length.is_finite() || track_length <= 0.0 {
            return track;
        }
        let thumb = thumb_length(track_length, viewport, self.content_extent);
        let max_scroll = self.max_offset();
        let progress = if max_scroll > 0.0 && self.scroll_offset.is_finite() {
            (self.scroll_offset / max_scroll).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let travel = track_length - thumb;
        if horizontal {
            Rect::new(
                track.origin.x + travel * progress,
                track.origin.y,
                thumb,
                track.height(),
            )
        } else {
            Rect::new(
                track.origin.x,
                track.origin.y + travel * progress,
                track.width(),
                thumb,
            )
        }
    }

    /// 由拖拽滑块的新指针坐标计算夹紧后的滚动偏移量。
    ///
    /// 与 [`Self::thumb_rect`] 共享同一滑块行程公式，确保绘制与拖拽路径完全一致。
    #[must_use]
    pub fn offset_for_drag(&self, start_offset: f32, start_pointer: f32, pointer: f32) -> f32 {
        let max_scroll = self.max_offset();
        let safe_start = if start_offset.is_finite() {
            start_offset.clamp(0.0, max_scroll)
        } else {
            0.0
        };
        let track = self.track_rect();
        let track_length = if self.axis.horizontal() {
            track.width()
        } else {
            track.height()
        };
        if !self.is_overflowing()
            || !track_length.is_finite()
            || track_length <= 0.0
            || max_scroll <= 0.0
            || !start_pointer.is_finite()
            || !pointer.is_finite()
        {
            return safe_start;
        }
        // 滑块实际行程仅为 `track_length - thumb_length` 而非整条轨道：
        // 若除以整条轨道长度会导致滑块滞后于指针且无法拉到底部。
        let thumb_len = thumb_length(track_length, self.viewport_extent(), self.content_extent);
        let travel = (track_length - thumb_len).max(1.0);
        let ratio = max_scroll / travel;
        let delta = (pointer - start_pointer) * ratio;
        let next = safe_start + delta;
        if next.is_finite() {
            next.clamp(0.0, max_scroll)
        } else if next.is_sign_positive() {
            max_scroll
        } else {
            0.0
        }
    }

    /// 计算沿滚动轴指针位置相对当前滑块起点的抓取偏移量（夹紧至 `[0.0, thumb_len]`）。
    #[must_use]
    pub fn grab_offset_in_thumb(&self, pointer: f32) -> f32 {
        let thumb = self.thumb_rect();
        let (thumb_origin, thumb_len) = if self.axis.horizontal() {
            (thumb.origin.x, thumb.width())
        } else {
            (thumb.origin.y, thumb.height())
        };
        if !pointer.is_finite() || thumb_len <= 0.0 {
            return (thumb_len * 0.5).max(0.0);
        }
        (pointer - thumb_origin).clamp(0.0, thumb_len)
    }

    /// 基于起拖点相对滑块起点的抓取偏移 `grab_offset_in_thumb`，按当前帧有效轨道绝对比例映射目标滚动偏移。
    ///
    /// 相比基于历史 `start_offset` 的相对增量算法，该映射在拖拽途中 `content_extent` 或视口尺寸动态变化时
    /// 不会产生累计漂移或贴底回弹，且拖至轨道底端恒定收敛至 `max_offset()`。
    #[must_use]
    pub fn offset_for_drag_with_grab(&self, grab_offset_in_thumb: f32, pointer: f32) -> f32 {
        let max_scroll = self.max_offset();
        let track = self.track_rect();
        let (track_origin, track_length) = if self.axis.horizontal() {
            (track.origin.x, track.width())
        } else {
            (track.origin.y, track.height())
        };
        if !self.is_overflowing() || track_length <= 0.0 || max_scroll <= 0.0 {
            return 0.0;
        }
        if !pointer.is_finite() {
            return if pointer.is_sign_positive() && pointer.is_infinite() {
                max_scroll
            } else {
                0.0
            };
        }
        let thumb_len = thumb_length(track_length, self.viewport_extent(), self.content_extent);
        let usable = (track_length - thumb_len).max(0.0);
        if usable <= 0.0 {
            return 0.0;
        }
        let grab = if grab_offset_in_thumb.is_finite() {
            grab_offset_in_thumb.clamp(0.0, thumb_len)
        } else {
            thumb_len * 0.5
        };
        let ratio = ((pointer - grab - track_origin) / usable).clamp(0.0, 1.0);
        (ratio * max_scroll).clamp(0.0, max_scroll)
    }

    /// 点击滑块之外的轨道区域时，直接计算将滑块中心跳转至点击位置的目标偏移量。
    ///
    /// 若未溢出、点击落在滑块内或轨道外则返回 `None`。
    #[must_use]
    pub fn jump_offset_for_track_click(&self, click_pos: Vec2) -> Option<f32> {
        if !self.is_overflowing() || !click_pos.x.is_finite() || !click_pos.y.is_finite() {
            return None;
        }
        let track = self.track_rect();
        if !track.contains_point(click_pos) {
            return None;
        }
        let thumb = self.thumb_rect();
        if thumb.contains_point(click_pos) {
            return None;
        }
        let (track_origin, track_len, thumb_len, cursor) = if self.axis.horizontal() {
            (track.origin.x, track.width(), thumb.width(), click_pos.x)
        } else {
            (track.origin.y, track.height(), thumb.height(), click_pos.y)
        };
        let travel = (track_len - thumb_len).max(1.0);
        let ratio = ((cursor - track_origin - thumb_len * 0.5) / travel).clamp(0.0, 1.0);
        Some((ratio * self.max_offset()).clamp(0.0, self.max_offset()))
    }

    /// 点击滑块之外的轨道区域时，按一页视口长度计算翻页后的目标偏移量。
    ///
    /// 若未溢出、点击落在滑块内或轨道外则返回 `None`。
    #[must_use]
    pub fn page_offset_for_track_click(&self, click_pos: Vec2) -> Option<f32> {
        if !self.is_overflowing() || !click_pos.x.is_finite() || !click_pos.y.is_finite() {
            return None;
        }
        let track = self.track_rect();
        if !track.contains_point(click_pos) {
            return None;
        }
        let thumb = self.thumb_rect();
        if thumb.contains_point(click_pos) {
            return None;
        }
        let direction = if self.axis.horizontal() {
            if click_pos.x < thumb.origin.x {
                -1.0
            } else {
                1.0
            }
        } else if click_pos.y < thumb.origin.y {
            -1.0
        } else {
            1.0
        };
        let max_scroll = self.max_offset();
        let current = if self.scroll_offset.is_finite() {
            self.scroll_offset
        } else {
            0.0
        };
        Some((current + direction * self.viewport_extent()).clamp(0.0, max_scroll))
    }
}

/// 独立按需叠加滚动条的输出结果。
///
/// 不包含裁剪与变换；调用方可通过 [`Self::push_into`] 直接推入 [`SceneCollector`]，
/// 或通过 [`Self::append_to`] 将图元与独立命中区合并至宿主输出。
#[derive(Clone, Debug, Default)]
pub struct ScrollBarOutput {
    /// 滚动条图元（未溢出或 `Hidden` 时为空；溢出时固定 2 个图元槽位：
    /// 索引 0 为轨道胶囊（静止透明、展开半透明），索引 1 为滑块（静止 2px、展开 6px））。
    pub output: WidgetOutput,
    /// 滚动条轨道矩形（未发射时为 `None`）。
    pub track_rect: Option<Rect>,
    /// 滚动条滑块命中矩形（全带宽，未发射时为 `None`）。
    pub thumb_rect: Option<Rect>,
    /// 滚动条可见滑块矩形（静止 2px / 展开 6px，未发射时为 `None`）。
    pub visible_thumb_rect: Option<Rect>,
    /// 滚动条独立命中区：包含滑块命中区（高 z，支持拖拽）与轨道命中区（低 z，支持点击翻页）。
    pub hits: Vec<HitRegion>,
    /// 轨道命中节点标识（未发射时为 `None`）。
    pub track_node: Option<u64>,
    /// 滑块命中节点标识（未发射时为 `None`）。
    pub thumb_node: Option<u64>,
}

impl ScrollBarOutput {
    /// 是否未发射任何图元与命中区。
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.output.primitives.is_empty() && self.hits.is_empty()
    }

    /// 将所有滚动条命中区注册到 [`SceneCollector`]。
    pub fn register_hits(&self, collector: &mut SceneCollector) {
        for hit in &self.hits {
            collector.push_hit(hit.clone());
        }
    }

    /// 一次性向 [`SceneCollector`] 推入滚动条图元与全部独立命中区。
    pub fn push_into(self, collector: &mut SceneCollector, owner_key: u64) {
        if self.is_empty() {
            return;
        }
        for hit in &self.hits {
            collector.hit_owners.push((hit.node, owner_key));
        }
        self.register_hits(collector);
        collector.push(owner_key, self.output);
    }

    /// 将图元与独立命中区追加到宿主缓冲区（便于复合组件或 `ScrollView` 内联复用）。
    pub fn append_to(&self, primitives: &mut Vec<GpuPrimitiveInstance>, hits: &mut Vec<HitRegion>) {
        primitives.extend_from_slice(&self.output.primitives);
        hits.extend(self.hits.iter().cloned());
    }
}

/// 清洗非负 `f64` 长度参数，防止 `NaN` 或负值破坏轨道与滑块几何。
fn sanitize_non_negative_f64(value: f64) -> f64 {
    if value.is_finite() {
        value.max(0.0)
    } else {
        0.0
    }
}

/// 清洗归一化比例至 `[0.0, 1.0]`，`NaN` 回退至 `0.0`，`+inf` 收敛至 `1.0`，`-inf` 收敛至 `0.0`。
fn sanitize_unit_f64(value: f64) -> f64 {
    if value.is_nan() {
        0.0
    } else if value == f64::INFINITY {
        1.0
    } else if value == f64::NEG_INFINITY {
        0.0
    } else {
        value.clamp(0.0, 1.0)
    }
}

/// 清洗视口占比至 `[0.0, 1.0]`，`NaN` 或 `+inf` 安全回退至 `1.0`（视为未溢出）。
fn sanitize_viewport_fraction_f64(value: f64) -> f64 {
    if value.is_nan() || value == f64::INFINITY {
        1.0
    } else if value == f64::NEG_INFINITY {
        0.0
    } else {
        value.clamp(0.0, 1.0)
    }
}

/// 清洗最小滑块长度参数，`NaN` 或非有限值回退至默认 [`MIN_THUMB`]。
fn sanitize_min_thumb_f64(value: f64) -> f64 {
    if value.is_finite() {
        value.max(1.0)
    } else {
        f64::from(MIN_THUMB)
    }
}

/// 物理滚动条与 `f64` 逻辑滚动条共用的内部视觉发射参数。
struct ScrollbarVisualParams {
    axis: ScrollbarAxis,
    track: Rect,
    thumb: Rect,
    expanded: bool,
    disabled: bool,
    width: f32,
    idle_thumb_thickness: f32,
    expanded_thumb_thickness: f32,
    z: u16,
    layer: unbound_input::HitLayer,
    opacity_override: Option<f32>,
}

/// 复用 Win11 按需叠加滚动条视觉与命中区契约的公共发射内核。
fn emit_scrollbar_visual(owner_node: u64, params: ScrollbarVisualParams) -> ScrollBarOutput {
    if params.track.width() <= 0.0 || params.track.height() <= 0.0 {
        return ScrollBarOutput::default();
    }
    let horizontal = params.axis.horizontal();
    let visible_width = if params.expanded {
        params.expanded_thumb_thickness.max(1.0)
    } else {
        params.idle_thumb_thickness.max(1.0)
    };
    let visible_thumb = visible_thumb_rect(params.thumb, visible_width, horizontal);

    let thumb_token = if params.disabled {
        // WinUI `ScrollBarThumbFillDisabled` = `ControlStrongFillColorDisabledBrush`。
        Token::CONTROL_DISABLED_THUMB
    } else {
        // WinUI `ScrollBarThumbFill` = `ControlStrongFillColorDefaultBrush`，
        // 悬停与静止态同色，视觉变化由宽度（2 → 6）、不透明度与轨道胶囊体现。
        Token::SCROLLBAR_THUMB
    };
    let thumb_opacity = params
        .opacity_override
        .unwrap_or(if params.expanded {
            SCROLLBAR_EXPANDED_OPACITY
        } else {
            SCROLLBAR_IDLE_OPACITY
        })
        .clamp(0.0, 1.0);

    // 保持固定 2 个图元槽位（索引 0 轨道胶囊、索引 1 滑块），确保悬停/按压态切换时
    // 不改变图元计数，满足 `stable_shape` 零重建差分契约：静止态轨道胶囊不透明度为 0.0，
    // 展开态显现为半透明轨道胶囊。
    let mut primitives = Vec::with_capacity(2);
    let track_radius = params.width * 0.5;
    let mut track_primitive = surface(params.track, track_radius, Token::OVERLAY_BG, params.z);
    let track_opacity = if params.expanded {
        (SCROLLBAR_TRACK_CAPSULE_OPACITY * thumb_opacity).clamp(0.0, 1.0)
    } else {
        0.0
    };
    set_opacity(&mut track_primitive, track_opacity);
    primitives.push(track_primitive);

    let thumb_z = params.z.saturating_add(1);
    let mut thumb_primitive = surface(visible_thumb, visible_width * 0.5, thumb_token, thumb_z);
    set_opacity(&mut thumb_primitive, thumb_opacity);
    primitives.push(thumb_primitive);

    let thumb_node = scrollbar_thumb_node(owner_node, params.axis);
    let track_node = scrollbar_track_node(owner_node, params.axis);
    // 滑块命中区位于更高 z，确保点击滑块优先触发拖拽；轨道命中区覆盖整条轨道，支持点击翻页与热区悬停。
    let hits = vec![
        HitRegion::new(thumb_node, params.layer, u32::from(params.z) + 2, params.thumb)
            .with_cursor(CursorKind::Pointer),
        HitRegion::new(track_node, params.layer, u32::from(params.z) + 1, params.track)
            .with_cursor(CursorKind::Pointer),
    ];

    ScrollBarOutput {
        output: WidgetOutput {
            primitives,
            payloads: Vec::new(),
            hit: None,
            a11y: None,
            focusable: false,
            ..Default::default()
        },
        track_rect: Some(params.track),
        thumb_rect: Some(params.thumb),
        visible_thumb_rect: Some(visible_thumb),
        hits,
        track_node: Some(track_node),
        thumb_node: Some(thumb_node),
    }
}

/// 发射独立的 Win11 按需叠加滚动条图元与独立命中区（不接管宿主 `clip` / `transform`）。
#[must_use]
pub fn emit_scrollbar(owner_node: u64, desc: &ScrollBarDesc) -> ScrollBarOutput {
    if !desc.is_visible() {
        return ScrollBarOutput::default();
    }
    emit_scrollbar_visual(
        owner_node,
        ScrollbarVisualParams {
            axis: desc.axis,
            track: desc.track_rect(),
            thumb: desc.thumb_rect(),
            expanded: desc.is_expanded(),
            disabled: desc.disabled,
            width: desc.width,
            idle_thumb_thickness: desc.idle_thumb_thickness,
            expanded_thumb_thickness: desc.expanded_thumb_thickness,
            z: desc.z,
            layer: desc.layer,
            opacity_override: desc.opacity_override,
        },
    )
}

/// 基于 `f64` 归一化比例的逻辑滚动条轨道映射与拖拽交互原语。
///
/// 以起拖点相对滑块起点的偏移 `grab_offset_in_thumb` 做有效轨道绝对比例映射，
/// 拖拽过程中 `viewport_fraction` 或 `track_length_px` 动态变化时零累计漂移、零贴底回弹。
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct LogicalScrollbar {
    /// 轨道总长度（逻辑像素，`>= 0.0`）。
    pub track_length_px: f64,
    /// 滑块最小长度下限（逻辑像素，默认 [`MIN_THUMB`] = 30.0）。
    pub min_thumb_px: f64,
    /// 当前归一化滚动比例（`[0.0, 1.0]`）。
    pub scroll_ratio: f64,
    /// 当前视口占逻辑总空间的比例（`[0.0, 1.0]`；`>= 1.0` 表示未溢出）。
    pub viewport_fraction: f64,
    /// 拖拽中记录的指针相对滑块起点的像素偏移。
    grab_offset_in_thumb: Option<f64>,
}

impl Default for LogicalScrollbar {
    fn default() -> Self {
        Self::new(0.0, f64::from(MIN_THUMB), 1.0)
    }
}

impl LogicalScrollbar {
    /// 构造指定轨道长度、最小滑块长度与视口占比的 `f64` 逻辑滚动条状态。
    #[must_use]
    pub fn new(track_length_px: f64, min_thumb_px: f64, viewport_fraction: f64) -> Self {
        Self {
            track_length_px: sanitize_non_negative_f64(track_length_px),
            min_thumb_px: sanitize_min_thumb_f64(min_thumb_px),
            scroll_ratio: 0.0,
            viewport_fraction: sanitize_viewport_fraction_f64(viewport_fraction),
            grab_offset_in_thumb: None,
        }
    }

    /// 从 [`LogicalScrollBarDesc`] 构造同步的逻辑滚动条交互状态。
    #[must_use]
    pub fn from_desc(desc: &LogicalScrollBarDesc) -> Self {
        Self::new(
            desc.track_length_px(),
            desc.min_thumb_px,
            desc.viewport_fraction,
        )
        .with_scroll_ratio(desc.scroll_ratio)
    }

    /// 以链式风格设置初始归一化滚动比例（夹紧至 `[0.0, 1.0]`）。
    #[must_use]
    pub fn with_scroll_ratio(mut self, ratio: f64) -> Self {
        self.set_scroll_ratio(ratio);
        self
    }

    /// 从最新帧的 [`LogicalScrollBarDesc`] 同步轨道长度、最小滑块长度、视口占比与滚动比例。
    pub fn sync_from_desc(&mut self, desc: &LogicalScrollBarDesc) {
        self.set_metrics(desc.track_length_px(), desc.viewport_fraction);
        self.set_min_thumb_px(desc.min_thumb_px);
        self.set_scroll_ratio(desc.scroll_ratio);
    }

    /// 内容是否溢出视口（存在可滚动轨道空间）。
    #[must_use]
    pub fn is_overflowing(&self) -> bool {
        sanitize_non_negative_f64(self.track_length_px) > 0.0
            && sanitize_viewport_fraction_f64(self.viewport_fraction) < 1.0
    }

    /// 计算经 `min_thumb_px` 与 `track_length_px` 双端钳制后的滑块长度（逻辑像素）。
    #[must_use]
    pub fn thumb_size_px(&self) -> f64 {
        let track = sanitize_non_negative_f64(self.track_length_px);
        if track <= 0.0 {
            return 0.0;
        }
        let min_t = sanitize_min_thumb_f64(self.min_thumb_px).min(track);
        let frac = sanitize_viewport_fraction_f64(self.viewport_fraction);
        (track * frac).clamp(min_t, track)
    }

    /// 计算滑块沿轨道可移动的有效行程 `track_usable = (track_length - thumb_size).max(0.0)`。
    #[must_use]
    pub fn track_usable_px(&self) -> f64 {
        let track = sanitize_non_negative_f64(self.track_length_px);
        (track - self.thumb_size_px()).max(0.0)
    }

    /// 计算当前 `scroll_ratio` 对应的滑块起点相对轨道起点的像素偏移。
    #[must_use]
    pub fn thumb_top_px(&self) -> f64 {
        sanitize_unit_f64(self.scroll_ratio) * self.track_usable_px()
    }

    /// 更新当前帧的轨道总长度与视口占比（保留拖拽中的 `grab_offset_in_thumb`）。
    pub fn set_metrics(&mut self, track_length_px: f64, viewport_fraction: f64) {
        self.track_length_px = sanitize_non_negative_f64(track_length_px);
        self.viewport_fraction = sanitize_viewport_fraction_f64(viewport_fraction);
    }

    /// 更新最小滑块长度下限。
    pub fn set_min_thumb_px(&mut self, min_thumb_px: f64) {
        self.min_thumb_px = sanitize_min_thumb_f64(min_thumb_px);
    }

    /// 设置归一化滚动比例（安全清洗至 `[0.0, 1.0]`）。
    pub fn set_scroll_ratio(&mut self, ratio: f64) {
        self.scroll_ratio = sanitize_unit_f64(ratio);
    }

    /// 返回当前拖拽会话锁定的滑块内抓取偏移量（未拖拽时为 `None`）。
    #[must_use]
    pub const fn grab_offset_in_thumb(&self) -> Option<f64> {
        self.grab_offset_in_thumb
    }

    /// 在相对轨道起点的像素坐标 `pointer_px` 处开始拖拽。
    ///
    /// 若指针命中滑块内部，则锁定精确 `grab_offset_in_thumb` 且保持当前 `scroll_ratio` 不跳变；
    /// 若点击滑块外轨道空白区，则以滑块中心为抓点并立即跳转至对应比例。
    pub fn begin_drag(&mut self, pointer_px: f64) -> f64 {
        let usable = self.track_usable_px();
        let size = self.thumb_size_px();
        if usable <= 0.0 {
            self.scroll_ratio = 0.0;
            self.grab_offset_in_thumb = Some(size * 0.5);
            return 0.0;
        }
        if !pointer_px.is_finite() {
            self.scroll_ratio = if pointer_px == f64::INFINITY {
                1.0
            } else if pointer_px == f64::NEG_INFINITY {
                0.0
            } else {
                sanitize_unit_f64(self.scroll_ratio)
            };
            self.grab_offset_in_thumb = Some(size * 0.5);
            return self.scroll_ratio;
        }
        let top = self.thumb_top_px();
        if pointer_px >= top && pointer_px <= top + size {
            self.grab_offset_in_thumb = Some(pointer_px - top);
            self.scroll_ratio = sanitize_unit_f64(self.scroll_ratio);
            self.scroll_ratio
        } else {
            self.grab_offset_in_thumb = Some(size * 0.5);
            self.drag_to(pointer_px)
        }
    }

    /// 将相对轨道起点的指针位置 `pointer_px` 直接映射为归一化比例 `scroll_ratio ∈ [0.0, 1.0]`。
    pub fn drag_to(&mut self, pointer_px: f64) -> f64 {
        let usable = self.track_usable_px();
        if usable <= 0.0 {
            self.scroll_ratio = 0.0;
            return 0.0;
        }
        if !pointer_px.is_finite() {
            self.scroll_ratio = if pointer_px == f64::INFINITY {
                1.0
            } else if pointer_px == f64::NEG_INFINITY {
                0.0
            } else {
                sanitize_unit_f64(self.scroll_ratio)
            };
            return self.scroll_ratio;
        }
        let thumb_size = self.thumb_size_px();
        let grab = self
            .grab_offset_in_thumb
            .filter(|g| g.is_finite())
            .unwrap_or(thumb_size * 0.5)
            .clamp(0.0, thumb_size);
        let desired_thumb_top = pointer_px - grab;
        self.scroll_ratio = (desired_thumb_top / usable).clamp(0.0, 1.0);
        self.scroll_ratio
    }

    /// 使用屏幕坐标与 [`LogicalScrollBarDesc`] 发起拖拽（命中轨道外或未溢出时返回 `None`）。
    pub fn begin_drag_at(&mut self, desc: &LogicalScrollBarDesc, point: Vec2) -> Option<f64> {
        if !desc.is_overflowing() || !desc.track_rect().contains_point(point) {
            return None;
        }
        self.sync_from_desc(desc);
        Some(self.begin_drag(desc.pointer_along_track(point)))
    }

    /// 在活跃拖拽会话中，结合当前帧 [`LogicalScrollBarDesc`] 与屏幕坐标更新归一化比例。
    pub fn drag_to_point(&mut self, desc: &LogicalScrollBarDesc, point: Vec2) -> Option<f64> {
        if !self.is_dragging() {
            return None;
        }
        self.set_metrics(desc.track_length_px(), desc.viewport_fraction);
        self.set_min_thumb_px(desc.min_thumb_px);
        Some(self.drag_to(desc.pointer_along_track(point)))
    }

    /// 结束当前拖拽会话并清空抓取偏移。
    pub fn end_drag(&mut self) {
        self.grab_offset_in_thumb = None;
    }

    /// 当前是否处于拖拽会话中。
    #[must_use]
    pub const fn is_dragging(&self) -> bool {
        self.grab_offset_in_thumb.is_some()
    }
}

/// 由外部 `f64` 归一化比例与视口占比驱动的逻辑叠加滚动条描述符。
///
/// 复用 Win11 按需叠加滚动条的视觉呈现、命中带与动效契约，但不依赖物理 `f32` 内容总尺寸，
/// 支持垂直与水平双轴以及任意规模的逻辑虚拟空间。
#[derive(Clone, Debug, PartialEq)]
pub struct LogicalScrollBarDesc {
    /// 宿主可滚动内容视口矩形（逻辑像素）。
    pub viewport_rect: Rect,
    /// 沿滚动轴的归一化滚动比例（`[0.0, 1.0]`）。
    pub scroll_ratio: f64,
    /// 当前视口占逻辑总空间的比例（`[0.0, 1.0]`；`>= 1.0` 视为未溢出）。
    pub viewport_fraction: f64,
    /// 滑块最小长度下限（逻辑像素，默认 [`MIN_THUMB`] = 30.0）。
    pub min_thumb_px: f64,
    /// 滚动轴方向。
    pub axis: ScrollbarAxis,
    /// 可见性策略（默认 [`ScrollBarVisibility::Auto`]）。
    pub visibility: ScrollBarVisibility,
    /// 绘制顺序键（展开态轨道胶囊位于 `z`，滑块位于 `z + 1`）。
    pub z: u16,
    /// 命中层（默认 [`SCROLL_LAYER`]）。
    pub layer: unbound_input::HitLayer,
    /// 滚动条占据的命中带宽（逻辑像素，默认 [`SCROLLBAR_WIDTH`] = 12）。
    pub width: f32,
    /// 静止（收起）态滑块可见厚度（逻辑像素，默认 [`SCROLLBAR_THUMB_IDLE_WIDTH`] = 2）。
    pub idle_thumb_thickness: f32,
    /// 展开（悬停 / 拖拽 / `AlwaysExpanded`）态滑块可见厚度（逻辑像素，默认 [`SCROLLBAR_THUMB_WIDTH`] = 6）。
    pub expanded_thumb_thickness: f32,
    /// 是否由宿主拦截空白滑道左键按压（默认 `false`）。
    pub intercept_track_click: bool,
    /// 沿滚动轴末端预留的避让长度（双轴并存时避免角落交叠；默认 `0.0`）。
    pub end_inset: f32,
    /// 指针是否悬停在滚动条热区（轨道或滑块）上。
    pub hovered: bool,
    /// 滑块是否正在被拖拽或按压。
    pub dragging: bool,
    /// 滚动条是否处于禁用态。
    pub disabled: bool,
    /// 可选的外部不透明度覆盖；为 `None` 时按 Win11 策略自动取静止 0.55 / 展开 1.0。
    pub opacity_override: Option<f32>,
}

impl LogicalScrollBarDesc {
    /// 构造指定坐标轴的 `f64` 逻辑叠加滚动条描述符。
    #[must_use]
    pub fn new(
        viewport_rect: Rect,
        scroll_ratio: f64,
        viewport_fraction: f64,
        axis: ScrollbarAxis,
    ) -> Self {
        Self {
            viewport_rect,
            scroll_ratio: sanitize_unit_f64(scroll_ratio),
            viewport_fraction: sanitize_viewport_fraction_f64(viewport_fraction),
            min_thumb_px: f64::from(MIN_THUMB),
            axis,
            visibility: ScrollBarVisibility::Auto,
            z: 700,
            layer: SCROLL_LAYER,
            width: SCROLLBAR_WIDTH,
            idle_thumb_thickness: SCROLLBAR_THUMB_IDLE_WIDTH,
            expanded_thumb_thickness: SCROLLBAR_THUMB_WIDTH,
            intercept_track_click: false,
            end_inset: 0.0,
            hovered: false,
            dragging: false,
            disabled: false,
            opacity_override: None,
        }
    }

    /// 构造垂直 `f64` 逻辑叠加滚动条描述符。
    #[must_use]
    pub fn vertical(viewport_rect: Rect, scroll_ratio: f64, viewport_fraction: f64) -> Self {
        Self::new(
            viewport_rect,
            scroll_ratio,
            viewport_fraction,
            ScrollbarAxis::Vertical,
        )
    }

    /// 构造水平 `f64` 逻辑叠加滚动条描述符。
    #[must_use]
    pub fn horizontal(viewport_rect: Rect, scroll_ratio: f64, viewport_fraction: f64) -> Self {
        Self::new(
            viewport_rect,
            scroll_ratio,
            viewport_fraction,
            ScrollbarAxis::Horizontal,
        )
    }

    /// 设置滑块最小长度下限（逻辑像素）。
    #[must_use]
    pub fn with_min_thumb_px(mut self, min_thumb_px: f64) -> Self {
        self.min_thumb_px = sanitize_min_thumb_f64(min_thumb_px);
        self
    }

    /// 设置滚动条可见性策略。
    #[must_use]
    pub const fn with_visibility(mut self, visibility: ScrollBarVisibility) -> Self {
        self.visibility = visibility;
        self
    }

    /// 应用 [`ScrollBarStyle`] 人机厚度与轨道交互配置。
    #[must_use]
    pub fn with_style(mut self, style: ScrollBarStyle) -> Self {
        self.width = style.hit_width.max(1.0);
        self.idle_thumb_thickness = style.idle_thumb_thickness.max(1.0);
        self.expanded_thumb_thickness = style.expanded_thumb_thickness.max(1.0);
        self.intercept_track_click = style.intercept_track_click;
        self
    }

    /// 提取当前描述符等效的 [`ScrollBarStyle`]。
    #[must_use]
    pub const fn style(&self) -> ScrollBarStyle {
        ScrollBarStyle {
            hit_width: self.width,
            idle_thumb_thickness: self.idle_thumb_thickness,
            expanded_thumb_thickness: self.expanded_thumb_thickness,
            intercept_track_click: self.intercept_track_click,
        }
    }

    /// 滚动条轨道矩形（命中带与展开态轨道胶囊共用）。
    #[must_use]
    pub fn track_rect(&self) -> Rect {
        match self.axis {
            ScrollbarAxis::Horizontal => {
                let len = (self.viewport_rect.width() - self.end_inset).max(0.0);
                Rect::new(
                    self.viewport_rect.origin.x,
                    self.viewport_rect.max().y - self.width,
                    len,
                    self.width,
                )
            }
            ScrollbarAxis::Vertical => {
                let len = (self.viewport_rect.height() - self.end_inset).max(0.0);
                Rect::new(
                    self.viewport_rect.max().x - self.width,
                    self.viewport_rect.origin.y,
                    self.width,
                    len,
                )
            }
        }
    }

    /// 沿当前滚动轴的轨道起点坐标（`f64`）。
    #[must_use]
    pub fn track_origin_px(&self) -> f64 {
        let track = self.track_rect();
        if self.axis.horizontal() {
            f64::from(track.origin.x)
        } else {
            f64::from(track.origin.y)
        }
    }

    /// 沿当前滚动轴的轨道总长度（`f64`）。
    #[must_use]
    pub fn track_length_px(&self) -> f64 {
        let track = self.track_rect();
        let len = if self.axis.horizontal() {
            f64::from(track.width())
        } else {
            f64::from(track.height())
        };
        sanitize_non_negative_f64(len)
    }

    /// 内容是否溢出视口。
    #[must_use]
    pub fn is_overflowing(&self) -> bool {
        self.track_length_px() > 0.0 && sanitize_viewport_fraction_f64(self.viewport_fraction) < 1.0
    }

    /// 在当前可见性策略与溢出状态下，是否应当发射滚动条图元与命中区。
    #[must_use]
    pub fn is_visible(&self) -> bool {
        self.visibility != ScrollBarVisibility::Hidden && self.is_overflowing()
    }

    /// 当前是否处于展开态（6px 粗滑块 + 半透明轨道胶囊）。
    #[must_use]
    pub fn is_expanded(&self) -> bool {
        self.visibility == ScrollBarVisibility::AlwaysExpanded || self.hovered || self.dragging
    }

    /// 构造与当前描述符几何参数一致的 [`LogicalScrollbar`] 内核快照。
    #[must_use]
    pub fn logical_scrollbar(&self) -> LogicalScrollbar {
        LogicalScrollbar::from_desc(self)
    }

    /// 当前归一化滚动比例对应的滑块命中矩形（保持 [`Self::width`] 全宽）。
    #[must_use]
    pub fn thumb_rect(&self) -> Rect {
        let track = self.track_rect();
        if !self.is_overflowing() {
            return track;
        }
        let logical = self.logical_scrollbar();
        let thumb_len = logical.thumb_size_px() as f32;
        let thumb_offset = logical.thumb_top_px() as f32;
        if self.axis.horizontal() {
            Rect::new(
                track.origin.x + thumb_offset,
                track.origin.y,
                thumb_len,
                track.height(),
            )
        } else {
            Rect::new(
                track.origin.x,
                track.origin.y + thumb_offset,
                track.width(),
                thumb_len,
            )
        }
    }

    /// 将屏幕坐标转换为沿当前滚动轴相对轨道起点的 `f64` 像素坐标。
    #[must_use]
    pub fn pointer_along_track(&self, point: Vec2) -> f64 {
        let coord = if self.axis.horizontal() {
            f64::from(point.x)
        } else {
            f64::from(point.y)
        };
        coord - self.track_origin_px()
    }

    /// 点击滑块之外的轨道空白区时，计算将滑块中心跳转至点击位置的归一化目标比例。
    ///
    /// 若未溢出、点击落在滑块内或轨道外则返回 `None`。
    #[must_use]
    pub fn jump_ratio_for_track_click(&self, click_pos: Vec2) -> Option<f64> {
        if !self.is_overflowing() {
            return None;
        }
        let track = self.track_rect();
        if !track.contains_point(click_pos) {
            return None;
        }
        let thumb = self.thumb_rect();
        if thumb.contains_point(click_pos) {
            return None;
        }
        let mut logical = self.logical_scrollbar();
        Some(logical.begin_drag(self.pointer_along_track(click_pos)))
    }
}

/// 发射基于 `f64` 归一化比例的 Win11 按需叠加逻辑滚动条图元与独立命中区。
///
/// 视觉呈现、两槽位 `stable_shape` 契约与命中区层级完全复用 [`emit_scrollbar`]。
#[must_use]
pub fn emit_logical_scrollbar(owner_node: u64, desc: &LogicalScrollBarDesc) -> ScrollBarOutput {
    if !desc.is_visible() {
        return ScrollBarOutput::default();
    }
    emit_scrollbar_visual(
        owner_node,
        ScrollbarVisualParams {
            axis: desc.axis,
            track: desc.track_rect(),
            thumb: desc.thumb_rect(),
            expanded: desc.is_expanded(),
            disabled: desc.disabled,
            width: desc.width,
            idle_thumb_thickness: desc.idle_thumb_thickness,
            expanded_thumb_thickness: desc.expanded_thumb_thickness,
            z: desc.z,
            layer: desc.layer,
            opacity_override: desc.opacity_override,
        },
    )
}

/// 滚动视口的纯数据描述符。
#[derive(Clone, Debug, PartialEq)]
pub struct ScrollViewDesc {
    /// 视口矩形。
    pub rect: Rect,
    /// 完整内容尺寸。
    pub content_size: Vec2,
    /// 允许滚动的坐标轴。
    pub axis: ScrollAxis,
    /// 绘制顺序键。
    pub z: u16,
    /// 视口裁剪的圆角半径。
    pub radius: f32,
    /// 滚动条占据的带宽（逻辑像素，WinUI `ScrollBarSize` = 12）。
    pub scrollbar_width: f32,
    /// 滚动条可见性策略（默认 [`ScrollBarVisibility::Auto`]）。
    pub scrollbar_visibility: ScrollBarVisibility,
    /// 滚动条人机厚度与轨道交互样式配置。
    pub scrollbar_style: ScrollBarStyle,
    /// 可选滚动条锚定宿主外框矩形（垂直条右缘锚定至 `host.max().x`，水平条底缘锚定至 `host.max().y`）。
    pub scrollbar_host_rect: Option<Rect>,
}

impl ScrollViewDesc {
    #[must_use]
    pub fn new(rect: Rect, content_size: Vec2) -> Self {
        Self {
            rect,
            content_size,
            axis: ScrollAxis::Vertical,
            z: 700,
            radius: 0.0,
            scrollbar_width: SCROLLBAR_WIDTH,
            scrollbar_visibility: ScrollBarVisibility::Auto,
            scrollbar_style: ScrollBarStyle::DEFAULT,
            scrollbar_host_rect: None,
        }
    }

    /// 设置滚动条可见性策略。
    #[must_use]
    pub const fn with_scrollbar_visibility(mut self, visibility: ScrollBarVisibility) -> Self {
        self.scrollbar_visibility = visibility;
        self
    }

    /// 设置滚动条人机厚度与轨道交互样式配置（同步更新 [`Self::scrollbar_width`]）。
    #[must_use]
    pub fn with_scrollbar_style(mut self, style: ScrollBarStyle) -> Self {
        self.scrollbar_style = style;
        self.scrollbar_width = style.hit_width.max(1.0);
        self
    }

    /// 仍能使内容覆盖视口的最大偏移量。
    #[must_use]
    pub fn max_offset(&self) -> Vec2 {
        Vec2::new(
            (self.content_size.x - self.rect.width()).max(0.0),
            (self.content_size.y - self.rect.height()).max(0.0),
        )
    }

    /// 将提议值夹紧后的合法偏移量。
    #[must_use]
    pub fn clamp_offset(&self, offset: Vec2) -> Vec2 {
        let max = self.max_offset();
        Vec2::new(
            if self.axis.horizontal() {
                offset.x.clamp(0.0, max.x)
            } else {
                0.0
            },
            if self.axis.vertical() {
                offset.y.clamp(0.0, max.y)
            } else {
                0.0
            },
        )
    }

    /// 构造指定坐标轴对应的独立叠加滚动条描述符。
    #[must_use]
    pub fn scrollbar_desc(&self, offset: Vec2, axis: ScrollbarAxis) -> ScrollBarDesc {
        let (content_extent, scroll_offset) = match axis {
            ScrollbarAxis::Horizontal => (self.content_size.x, offset.x),
            ScrollbarAxis::Vertical => (self.content_size.y, offset.y),
        };
        let effective_width = if (self.scrollbar_width - SCROLLBAR_WIDTH).abs() > f32::EPSILON
            && (self.scrollbar_style.hit_width - SCROLLBAR_WIDTH).abs() <= f32::EPSILON
        {
            self.scrollbar_width
        } else {
            self.scrollbar_style.hit_width
        }
        .max(1.0);
        let viewport_rect = match (self.scrollbar_host_rect, axis) {
            (Some(host), ScrollbarAxis::Vertical) => {
                let origin_x = self.rect.origin.x.min(host.max().x);
                let width = (host.max().x - origin_x).max(0.0);
                Rect::new(origin_x, self.rect.origin.y, width, self.rect.size.y)
            }
            (Some(host), ScrollbarAxis::Horizontal) => {
                let origin_y = self.rect.origin.y.min(host.max().y);
                let height = (host.max().y - origin_y).max(0.0);
                Rect::new(self.rect.origin.x, origin_y, self.rect.size.x, height)
            }
            (None, _) => self.rect,
        };
        ScrollBarDesc {
            viewport_rect,
            content_extent,
            scroll_offset,
            axis,
            visibility: self.scrollbar_visibility,
            z: self.z,
            layer: SCROLL_LAYER,
            width: effective_width,
            idle_thumb_thickness: self.scrollbar_style.idle_thumb_thickness.max(1.0),
            expanded_thumb_thickness: self.scrollbar_style.expanded_thumb_thickness.max(1.0),
            intercept_track_click: self.scrollbar_style.intercept_track_click,
            end_inset: effective_width + 4.0,
            hovered: false,
            dragging: false,
            disabled: false,
            opacity_override: None,
        }
    }

    /// 单轴上的滚动条轨道矩形。
    ///
    /// 轨道贴齐视口（或 `scrollbar_host_rect`）右边缘 / 底边缘。
    #[must_use]
    pub fn track_rect(&self, horizontal: bool) -> Rect {
        let axis = if horizontal {
            ScrollbarAxis::Horizontal
        } else {
            ScrollbarAxis::Vertical
        };
        self.scrollbar_desc(Vec2::ZERO, axis).track_rect()
    }

    /// 给定偏移量对应的滚动条滑块矩形。
    #[must_use]
    pub fn thumb_rect(&self, offset: Vec2, horizontal: bool) -> Rect {
        let axis = if horizontal {
            ScrollbarAxis::Horizontal
        } else {
            ScrollbarAxis::Vertical
        };
        self.scrollbar_desc(offset, axis).thumb_rect()
    }
}

/// 路由至滚动视图滚动条的指针手势。
#[derive(Copy, Clone, Debug, PartialEq)]
pub enum ScrollPointerEvent {
    /// 在屏幕空间点处按下。
    Press(Vec2),
    /// 捕获滑块后指针移动。
    Drag(Vec2),
    /// 指针释放。
    Release,
}

/// 单次滚动条拖拽状态。
#[derive(Copy, Clone, Debug)]
struct Drag {
    axis: ScrollbarAxis,
    start_pointer: f32,
    start_offset: Vec2,
    grab_offset_in_thumb: Option<f32>,
}

/// 实时滚动偏移量及其弹簧状态。
#[derive(Clone, Debug)]
pub struct ScrollState {
    spring: Spring2,
    offset: Vec2,
    drag: Option<Drag>,
    bar_opacity: f32,
    idle: f32,
}

impl Default for ScrollState {
    fn default() -> Self {
        Self::new()
    }
}

impl ScrollState {
    #[must_use]
    pub fn new() -> Self {
        Self {
            spring: Spring2::new(SpringPreset::Precise, Vec2::ZERO),
            offset: Vec2::ZERO,
            drag: None,
            bar_opacity: 0.0,
            idle: 0.0,
        }
    }

    /// 当前视觉偏移量。
    #[must_use]
    pub fn offset(&self) -> Vec2 {
        self.offset
    }

    /// 弹簧正在趋向的目标偏移量。
    #[must_use]
    pub fn target(&self) -> Vec2 {
        Vec2::new(self.spring.x.target, self.spring.y.target)
    }

    /// 弹簧是否仍在运动。
    #[must_use]
    pub fn is_animating(&self) -> bool {
        !self.spring.is_settled()
    }

    /// 无动画直接跳转到指定偏移量。
    pub fn jump_to(&mut self, desc: &ScrollViewDesc, offset: Vec2) {
        let offset = desc.clamp_offset(offset);
        self.spring.snap_to(offset);
        self.offset = offset;
        self.reveal_scrollbar();
    }

    /// 程序化写入非负目标偏移量（不依赖当前帧布局描述符，下一帧渲染时由容器按内容边界钳制）。
    pub fn set_offset_unclamped(&mut self, offset: Vec2) {
        let clamped = Vec2::new(
            if offset.x.is_finite() {
                offset.x.max(0.0)
            } else {
                0.0
            },
            if offset.y.is_finite() {
                offset.y.max(0.0)
            } else {
                0.0
            },
        );
        self.drag = None;
        self.spring.snap_to(clamped);
        self.offset = clamped;
        self.reveal_scrollbar();
    }

    /// 累加增量（滚轮格数或拖拽）并夹紧。
    pub fn scroll_by(&mut self, desc: &ScrollViewDesc, delta: Vec2) {
        let target = desc.clamp_offset(self.target() + delta);
        self.spring.set_target(target);
        self.reveal_scrollbar();
    }

    /// 无弹簧过冲地即时推进连续滚动偏移量（用于中键自动滚动）。
    ///
    /// 返回偏移量是否实际发生改变。
    pub fn scroll_by_immediate(&mut self, desc: &ScrollViewDesc, delta: Vec2) -> bool {
        let next = desc.clamp_offset(self.offset + delta);
        if (next - self.offset).length_squared() <= 1e-6 {
            return false;
        }
        self.jump_to(desc, next);
        true
    }

    /// 滚动到绝对偏移量并夹紧。
    pub fn scroll_to(&mut self, desc: &ScrollViewDesc, offset: Vec2) {
        let target = desc.clamp_offset(offset);
        self.spring.set_target(target);
        self.reveal_scrollbar();
    }

    /// 将当前偏移量与弹簧目标夹紧至最新视口与内容边界（窗口缩放或内容收缩后调用）。
    ///
    /// 返回视觉偏移是否发生实质变化。
    pub fn clamp_to(&mut self, desc: &ScrollViewDesc) -> bool {
        let clamped_offset = desc.clamp_offset(self.offset);
        let clamped_target = desc.clamp_offset(self.target());
        let changed = (clamped_offset - self.offset).length_squared() > 1e-6;
        if changed || (clamped_target - self.target()).length_squared() > 1e-6 {
            self.offset = clamped_offset;
            self.spring.x.value = clamped_offset.x;
            self.spring.y.value = clamped_offset.y;
            self.spring.x.target = clamped_target.x;
            self.spring.y.target = clamped_target.y;
            if changed {
                self.spring.x.velocity = 0.0;
                self.spring.y.velocity = 0.0;
            }
        }
        changed
    }

    /// 中键或 `Shift + 左键` 点击滚动条轨道时，直接将滑块中心跳转至点击位置（对齐 Chrome 滚动条）。
    ///
    /// 返回是否命中滚动条轨道并处理了跳转。
    pub fn jump_to_track_position(&mut self, desc: &ScrollViewDesc, point: Vec2) -> bool {
        if desc.scrollbar_visibility == ScrollBarVisibility::Hidden {
            return false;
        }
        let max = desc.max_offset();
        let axes = [
            (ScrollbarAxis::Vertical, desc.axis.vertical() && max.y > 0.0),
            (
                ScrollbarAxis::Horizontal,
                desc.axis.horizontal() && max.x > 0.0,
            ),
        ];
        for (axis, enabled) in axes {
            if !enabled {
                continue;
            }
            let bar = desc.scrollbar_desc(self.offset, axis);
            let track = bar.track_rect();
            if !track.contains_point(point) {
                continue;
            }
            let thumb = bar.thumb_rect();
            let (track_origin, track_len, thumb_len, cursor, max_axis) = if axis.horizontal() {
                (track.origin.x, track.width(), thumb.width(), point.x, max.x)
            } else {
                (
                    track.origin.y,
                    track.height(),
                    thumb.height(),
                    point.y,
                    max.y,
                )
            };
            let travel = (track_len - thumb_len).max(1.0);
            let ratio = ((cursor - track_origin - thumb_len * 0.5) / travel).clamp(0.0, 1.0);
            let mut next = self.offset;
            if axis.horizontal() {
                next.x = ratio * max_axis;
            } else {
                next.y = ratio * max_axis;
            }
            self.jump_to(desc, next);
            return true;
        }
        false
    }

    /// 滚动条不透明度（`0..=1`）。
    #[must_use]
    pub fn scrollbar_opacity(&self) -> f32 {
        self.bar_opacity
    }

    /// 立即显示滚动条（用于滚轮、悬停或拖拽事件）。
    pub fn reveal_scrollbar(&mut self) {
        self.bar_opacity = 1.0;
        self.idle = 0.0;
    }

    /// 推进滚动条淡出动画。
    ///
    /// 在给定 [`MotionPolicy`] 下推进滚动条淡出动画（按 `MotionCategory::Scrolling` 控制不透明度淡出）。
    pub fn tick_scrollbar_with_policy(
        &mut self,
        dt: f32,
        hovering: bool,
        policy: MotionPolicy,
    ) -> bool {
        let before = self.bar_opacity;
        let active = hovering || self.drag.is_some() || self.is_animating();
        if active {
            self.reveal_scrollbar();
        } else {
            self.idle += dt.max(0.0);
            if self.idle > SCROLLBAR_HOLD {
                if policy.should_snap_for(MotionCategory::Scrolling, false) {
                    self.bar_opacity = 0.0;
                } else {
                    let fade_dt = policy.effective_dt_for(MotionCategory::Scrolling, dt);
                    self.bar_opacity = (self.bar_opacity - fade_dt / SCROLLBAR_FADE).max(0.0);
                }
            }
        }
        (self.bar_opacity - before).abs() > f32::EPSILON
    }

    /// 在给定 [`MotionPolicy`] 下按 `MotionCategory::Scrolling` 推进弹簧物理步进；仍在运动时返回 `true`。
    pub fn step_with_policy(
        &mut self,
        desc: &ScrollViewDesc,
        dt: f32,
        policy: MotionPolicy,
    ) -> bool {
        let moving = self
            .spring
            .step_with_category(dt, policy, MotionCategory::Scrolling);
        self.offset = desc.clamp_offset(self.spring.value());
        moving
    }

    /// 开始拖拽滚动条滑块。
    ///
    /// 若起拖时尚未提供布局描述符，将在首次 [`Self::drag_to`] 时按起拖偏移解析并锁定
    /// `grab_offset_in_thumb`；若已持有 [`ScrollViewDesc`]，推荐直接调用 [`Self::begin_drag_with_desc`]。
    pub fn begin_drag(&mut self, axis: ScrollbarAxis, pointer: f32) {
        self.drag = Some(Drag {
            axis,
            start_pointer: pointer,
            start_offset: self.offset,
            grab_offset_in_thumb: None,
        });
        self.reveal_scrollbar();
    }

    /// 结合当前帧 [`ScrollViewDesc`] 开始拖拽滚动条滑块，立即锁定指针相对滑块起点的 `grab_offset_in_thumb`。
    ///
    /// 即使在起拖后、首次移动前 `content_size` 即发生动态变化，仍可保证零跳动与零漂移。
    pub fn begin_drag_with_desc(
        &mut self,
        desc: &ScrollViewDesc,
        axis: ScrollbarAxis,
        pointer: f32,
    ) {
        let bar = desc.scrollbar_desc(self.offset, axis);
        let grab = bar.grab_offset_in_thumb(pointer);
        self.drag = Some(Drag {
            axis,
            start_pointer: pointer,
            start_offset: self.offset,
            grab_offset_in_thumb: Some(grab),
        });
        self.reveal_scrollbar();
    }

    /// 更新滚动条拖拽。
    ///
    /// 基于起拖点锁定的 `grab_offset_in_thumb`，按当前帧有效轨道长度做绝对比例映射，
    /// 确保拖拽途中 `content_size` 或视口尺寸动态变化时滑块始终紧跟指针、零漂移且贴底无回弹。
    pub fn drag_to(&mut self, desc: &ScrollViewDesc, pointer: f32) {
        let Some(mut drag) = self.drag else {
            return;
        };
        let bar = desc.scrollbar_desc(self.offset, drag.axis);
        if !bar.is_overflowing() {
            let mut offset = self.offset;
            if drag.axis.horizontal() {
                offset.x = 0.0;
            } else {
                offset.y = 0.0;
            }
            self.jump_to(desc, offset);
            return;
        }
        let grab = match drag.grab_offset_in_thumb {
            Some(grab) => grab,
            None => {
                let start_bar = desc.scrollbar_desc(drag.start_offset, drag.axis);
                let resolved = start_bar.grab_offset_in_thumb(drag.start_pointer);
                drag.grab_offset_in_thumb = Some(resolved);
                self.drag = Some(drag);
                resolved
            }
        };
        let next = bar.offset_for_drag_with_grab(grab, pointer);
        let mut offset = self.offset;
        if drag.axis.horizontal() {
            offset.x = next;
        } else {
            offset.y = next;
        }
        self.jump_to(desc, offset);
    }

    /// 结束滚动条拖拽。
    pub fn end_drag(&mut self) {
        self.drag = None;
    }

    /// 是否正在拖拽滚动条。
    #[must_use]
    pub fn dragging(&self) -> Option<ScrollbarAxis> {
        self.drag.map(|drag| drag.axis)
    }

    /// 滚动条按下点隐含的目标偏移量（点击轨道将跳转）。
    pub fn jump_from_track(&mut self, desc: &ScrollViewDesc, pointer: Vec2) {
        let horizontal = desc.axis.horizontal()
            && pointer.x >= desc.rect.origin.x
            && pointer.x <= desc.rect.max().x;
        let vertical = desc.axis.vertical()
            && pointer.y >= desc.rect.origin.y
            && pointer.y <= desc.rect.max().y;
        if horizontal {
            let track = desc.track_rect(true);
            if track.contains_point(pointer) {
                let max_scroll = (desc.content_size.x - desc.rect.width()).max(0.0);
                let progress =
                    ((pointer.x - track.origin.x) / track.width().max(1.0)).clamp(0.0, 1.0);
                self.scroll_to(desc, Vec2::new(max_scroll * progress, self.target().y));
                return;
            }
        }
        if vertical {
            let track = desc.track_rect(false);
            if track.contains_point(pointer) {
                let max_scroll = (desc.content_size.y - desc.rect.height()).max(0.0);
                let progress =
                    ((pointer.y - track.origin.y) / track.height().max(1.0)).clamp(0.0, 1.0);
                self.scroll_to(desc, Vec2::new(self.target().x, max_scroll * progress));
            }
        }
    }

    /// 当点击滑块外部的滚动条**轨道**时，按一页视口大小翻页。
    ///
    /// 点击滑块上方/左侧向前翻页，点击下方/右侧向后翻页。返回是否触发了翻页。
    pub fn page_at_track_click(&mut self, desc: &ScrollViewDesc, click_pos: Vec2) -> bool {
        let current = self.offset();
        let mut target = self.target();
        if desc.axis.horizontal() {
            let bar = desc.scrollbar_desc(current, ScrollbarAxis::Horizontal);
            if let Some(next_x) = bar.page_offset_for_track_click(click_pos) {
                let delta = next_x - current.x;
                target.x += delta;
                self.scroll_to(desc, target);
                return true;
            }
        }
        if desc.axis.vertical() {
            let bar = desc.scrollbar_desc(current, ScrollbarAxis::Vertical);
            if let Some(next_y) = bar.page_offset_for_track_click(click_pos) {
                let delta = next_y - current.y;
                target.y += delta;
                self.scroll_to(desc, target);
                return true;
            }
        }
        false
    }

    /// 滚动最小距离以使 `child_rect` 可见。
    ///
    /// `child_rect` 处于内容坐标系：原点在内容左上角，偏移 `o` 对应显示窗口 `[o, o + viewport]`。
    /// 此处调整弹簧目标而非直接修改视觉偏移，使视口外获焦的子元素平滑动画滚入。
    /// 返回目标是否发生移动。
    pub fn scroll_into_view(&mut self, desc: &ScrollViewDesc, child_rect: Rect) -> bool {
        let before = self.target();
        let mut target = before;
        if desc.axis.vertical() {
            let height = desc.rect.height();
            if child_rect.origin.y < target.y {
                target.y = child_rect.origin.y;
            } else if child_rect.max().y > target.y + height {
                target.y = child_rect.max().y - height;
            }
        }
        if desc.axis.horizontal() {
            let width = desc.rect.width();
            if child_rect.origin.x < target.x {
                target.x = child_rect.origin.x;
            } else if child_rect.max().x > target.x + width {
                target.x = child_rect.max().x - width;
            }
        }
        if target == before {
            return false;
        }
        self.scroll_to(desc, target);
        true
    }

    /// 将释放时的惯性速度投射到弹簧目标。
    ///
    /// `velocity` 单位为逻辑像素/秒；按 [`FLING_PROJECTION`] 秒外推并夹紧到内容边界，
    /// 使快速轻扫先滑行一段距离，随后精确停在内容末尾而不会越界。
    pub fn fling(&mut self, desc: &ScrollViewDesc, velocity: Vec2) {
        self.scroll_to(desc, self.offset() + velocity * FLING_PROJECTION);
    }

    /// 将指针手势归约为滚动条状态变化。
    ///
    /// 按下滑块将其就地捕获；按下轨道翻动一页；拖拽移动已捕获的滑块；释放结束拖拽。
    /// 返回偏移量或捕获状态是否变化。这是宿主接入指针事件的唯一入口，
    /// 确保滑块抓取、轨道点击与释放清理不会各自漂移。
    pub fn reduce_pointer(&mut self, desc: &ScrollViewDesc, event: ScrollPointerEvent) -> bool {
        match event {
            ScrollPointerEvent::Press(pos) => {
                if desc.axis.vertical() && desc.content_size.y > desc.rect.height() {
                    let thumb = desc.thumb_rect(self.offset(), false);
                    if thumb.contains_point(pos) {
                        self.begin_drag_with_desc(desc, ScrollbarAxis::Vertical, pos.y);
                        return true;
                    }
                }
                if desc.axis.horizontal() && desc.content_size.x > desc.rect.width() {
                    let thumb = desc.thumb_rect(self.offset(), true);
                    if thumb.contains_point(pos) {
                        self.begin_drag_with_desc(desc, ScrollbarAxis::Horizontal, pos.x);
                        return true;
                    }
                }
                if desc.scrollbar_style.intercept_track_click {
                    return false;
                }
                self.jump_to_track_position(desc, pos)
            }
            ScrollPointerEvent::Drag(pos) => {
                let Some(axis) = self.dragging() else {
                    return false;
                };
                let pointer = if axis.horizontal() { pos.x } else { pos.y };
                self.drag_to(desc, pointer);
                true
            }
            ScrollPointerEvent::Release => {
                let was_dragging = self.drag.is_some();
                self.end_drag();
                was_dragging
            }
        }
    }
}

impl ScrollViewOutput {
    /// 在视口裁剪与滚动平移作用域内收集子元素。
    ///
    /// 这是 [`emit_scroll_view`] 与 [`SceneCollector::push_clip`] / [`SceneCollector::push_transform`] 的桥梁：
    /// 闭包推入的每个图元都会继承这两者，且即使闭包未输出任何图元也会正确弹出作用域。
    pub fn collect_children<F>(&self, collector: &mut SceneCollector, viewport: Rect, children: F)
    where
        F: FnOnce(&mut SceneCollector),
    {
        collector.push_clip(self.clip, viewport);
        collector.push_transform(self.transform);
        children(collector);
        collector.pop_transform();
        collector.pop_clip();
    }

    /// 向收集器注册所有滚动条滑块与轨道的命中区域。
    ///
    /// [`SceneCollector::push`] 仅收集控件自身的单个 `hit`，
    /// 因此位于 [`WidgetOutput`] 之外的滚动条命中区若不注册，每帧都会被静默丢弃而无法交互。
    pub fn register_hits(&self, collector: &mut SceneCollector) {
        for hit in &self.hits {
            collector.push_hit(hit.clone());
        }
    }

    /// 一次性推入滚动视图自身输出**以及**滚动条命中区域，防止调用方遗漏。
    pub fn push_into(self, collector: &mut SceneCollector, key: u64) {
        self.push_into_with_owner(collector, key, key);
    }

    /// 一次性推入滚动视图自身输出以及滚动条命中区域，以 `span_key` 索引图元范围并将热区归属至 `owner_key`。
    pub fn push_into_with_owner(
        self,
        collector: &mut SceneCollector,
        span_key: u64,
        owner_key: u64,
    ) {
        for hit in &self.hits {
            collector.hit_owners.push((hit.node, owner_key));
        }
        self.register_hits(collector);
        collector.push_with_owner(span_key, owner_key, self.output);
    }
}

/// 滚动视图的输出结果。
///
/// 裁剪与变换与 [`WidgetOutput`] 分离，因为它们作用于**子元素**；
/// 滚动视图自身仅绘制滚动条。
#[derive(Clone, Debug)]
pub struct ScrollViewOutput {
    /// 滚动条及滚轮命中区域。
    pub output: WidgetOutput,
    /// 所有子图元必须引用的裁剪区域。
    pub clip: GpuClipNode,
    /// 所有子图元必须引用的平移变换。
    pub transform: GpuTransform,
    /// 滚动条命中区域（先垂直后水平，每个可见滚动条包含滑块与轨道两个命中区）。
    /// 请通过 [`Self::register_hits`] 注册，以便路由器拾取滑块拖拽与轨道翻页。
    pub hits: Vec<HitRegion>,
}

/// 绑定了节点标识的滚动视图描述符。
#[derive(Clone, Debug)]
pub struct ScrollViewWidget {
    /// 控件标识。
    pub node: u64,
    /// 描述符。
    pub desc: ScrollViewDesc,
    /// 实时偏移量。
    pub state: ScrollState,
}

impl WidgetDesc for ScrollViewWidget {
    fn rect(&self) -> Rect {
        self.desc.rect
    }

    fn key(&self) -> u64 {
        self.node
    }

    fn emit(&self, state: ControlState, _glyphs: &mut [unbound_text::GlyphQuad]) -> WidgetOutput {
        emit_scroll_view(self.node, &self.desc, &self.state, state).output
    }
}

/// 输出滚动条、裁剪区域与子元素变换。
///
/// 内部复用独立叠加滚动条内核 [`emit_scrollbar`]，同时严格保持未溢出时不发射任何滚动条图元与命中区。
#[must_use]
pub fn emit_scroll_view(
    node: u64,
    desc: &ScrollViewDesc,
    scroll: &ScrollState,
    state: ControlState,
) -> ScrollViewOutput {
    let rect = desc.rect;
    let offset = scroll.offset();
    let mut primitives: Vec<GpuPrimitiveInstance> = Vec::with_capacity(4);
    let mut hits: Vec<HitRegion> = Vec::with_capacity(4);

    let pointer_hot = matches!(state.phase, PointerPhase::Hovered | PointerPhase::Pressed);
    let idle_opacity = scroll.scrollbar_opacity().max(SCROLLBAR_IDLE_OPACITY);

    let mut emit_axis = |axis: ScrollbarAxis| {
        let mut bar = desc.scrollbar_desc(offset, axis);
        bar.hovered = pointer_hot;
        bar.dragging = scroll.dragging() == Some(axis);
        bar.disabled = state.disabled;
        if !bar.is_expanded() {
            bar.opacity_override = Some(idle_opacity);
        }
        let bar_out = emit_scrollbar(node, &bar);
        bar_out.append_to(&mut primitives, &mut hits);
    };

    if desc.axis.vertical() {
        emit_axis(ScrollbarAxis::Vertical);
    }
    if desc.axis.horizontal() {
        emit_axis(ScrollbarAxis::Horizontal);
    }

    let viewport_z = desc.z.saturating_sub(740);
    let hit = Some(HitRegion::new(
        node,
        SCROLL_LAYER,
        u32::from(viewport_z),
        rect,
    ));
    let mut a11y =
        unbound_a11y::A11yNode::new(accesskit::Role::ScrollView, "", rect).disabled(state.disabled);
    a11y.actions
        .insert(unbound_a11y::A11yAction::ScrollIntoView);
    a11y.actions.insert(unbound_a11y::A11yAction::Focus);

    let clip = GpuClipNode::from_aabb([rect.min().x, rect.min().y, rect.max().x, rect.max().y]);
    let mut transform = GpuTransform::IDENTITY;
    transform.translation = [-offset.x, -offset.y];
    if offset != Vec2::ZERO {
        transform.flags = unbound_gpu::data::TransformFlags::ANIMATED.bits();
    }

    let mut scroll_areas = smallvec::SmallVec::new();
    scroll_areas.push(ScrollableArea {
        id: node,
        persistence: ScrollPersistence::Ephemeral,
        viewport: desc.rect,
        content_size: desc.content_size,
        axis: desc.axis,
        scrollbar_visibility: desc.scrollbar_visibility,
        scrollbar_style: desc.scrollbar_style,
        auto_scroll: true,
        overscroll_behavior: OverscrollBehavior::Auto,
        z: desc.z.saturating_add(1),
        layer: SCROLL_LAYER,
        clip_idx: unbound_gpu::CLIP_NONE,
        synthesize_scrollbar: false,
        scrollbar_host_rect: desc.scrollbar_host_rect,
        sticky_insets: Edges::ZERO,
        host_node: None,
    });
    ScrollViewOutput {
        output: WidgetOutput {
            primitives,
            payloads: Vec::new(),
            hit,
            scroll_areas,
            a11y: Some(a11y),
            focusable: false,
            ..Default::default()
        },
        clip,
        transform,
        hits,
    }
}

/// 为任意 [`ScrollableArea`] 统一合成 Win11 叠加滚动条（垂直、水平或双轴）。
///
/// 供 `AppRuntime` 场景收尾阶段与离线单测 / WinUI 3 Parity 共同复用，确保全仓滚动条视觉与命中区唯一同源。
#[must_use]
pub fn synthesize_scrollable_area_scrollbars(
    desc: &ScrollableArea,
    state: &ScrollState,
    hovered: Option<u64>,
    pressed: Option<u64>,
    pointer: Vec2,
) -> Vec<ScrollBarOutput> {
    if desc.scrollbar_visibility == ScrollBarVisibility::Hidden {
        return Vec::new();
    }
    let view_desc = desc.to_scroll_view_desc();
    let max = view_desc.max_offset();
    let mut outputs = Vec::new();
    let axes = [
        (ScrollbarAxis::Vertical, desc.axis.vertical() && max.y > 0.0),
        (
            ScrollbarAxis::Horizontal,
            desc.axis.horizontal() && max.x > 0.0,
        ),
    ];
    for (axis, enabled) in axes {
        if !enabled {
            continue;
        }
        let thumb_node = scrollbar_thumb_node(desc.id, axis);
        let track_node = scrollbar_track_node(desc.id, axis);
        let mut bar = view_desc.scrollbar_desc(state.offset(), axis);
        bar.layer = desc.layer;
        let pointer_on_bar = bar.track_rect().contains_point(pointer);
        let axis_dragging = state.dragging() == Some(axis);
        let is_hovered =
            hovered == Some(thumb_node) || hovered == Some(track_node) || pointer_on_bar;
        let is_pressed = pressed == Some(thumb_node) || axis_dragging;
        bar.hovered = is_hovered;
        bar.dragging = is_pressed;
        if desc.scrollbar_visibility == ScrollBarVisibility::Auto {
            let idle_or_revealed = if is_hovered || is_pressed {
                SCROLLBAR_EXPANDED_OPACITY
            } else {
                SCROLLBAR_IDLE_OPACITY.max(state.scrollbar_opacity())
            };
            bar.opacity_override = Some(idle_or_revealed);
        }
        let mut bar_out = emit_scrollbar(desc.id, &bar);
        if desc.clip_idx != unbound_gpu::CLIP_NONE {
            for primitive in &mut bar_out.output.primitives {
                primitive.clip_idx = desc.clip_idx;
            }
        }
        if !bar_out.is_empty() {
            outputs.push(bar_out);
        }
    }
    outputs
}

/// 单帧之后虚拟列表窗口的状态。
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct VirtualWindow {
    /// 来自 [`VirtualList::update`] 的槽位/绑定统计。
    pub update: unbound_world::virtualize::WindowUpdate,
    /// **整个**列表的变换（含亚行偏移）。
    pub transform: GpuTransform,
    /// 当前已实例化的首个条目索引。
    pub first_item: usize,
    /// 当前存活的槽位数量。
    pub slots: usize,
}

/// 根据滚动视图更新虚拟列表。
///
/// 亚行滚动仅修改 `transform`：`update.rebound == 0` 且不重新绑定数据，
/// 这正是实现“10 万行 @ 120 FPS”的关键路径。
#[must_use]
pub fn update_virtual_list(
    list: &mut VirtualList,
    desc: &ScrollViewDesc,
    scroll: &ScrollState,
) -> VirtualWindow {
    let offset = scroll.offset();
    let update = list.update(offset.y, desc.rect.height(), list_total(list, desc));
    let mut transform = GpuTransform::IDENTITY;
    // `VirtualList` 将亚行余量报告为 `offset`，但调用方定位槽位时还需要整行偏移。
    transform.translation = [-offset.x, -offset.y];
    VirtualWindow {
        update,
        transform,
        first_item: list.first_item(),
        slots: list.slot_count(),
    }
}

/// 列表当前报告的总行数。
///
/// `VirtualList` 维护自身的 `total`，而滚动描述符持有内容总高度。
/// 通过行高反向换算可保持单一数据源（描述符），无需重复维护条目数。
fn list_total(list: &VirtualList, desc: &ScrollViewDesc) -> usize {
    let rows = (desc.content_size.y / list.row_height()).round();
    if rows.is_finite() && rows >= 0.0 {
        rows as usize
    } else {
        0
    }
}

fn set_opacity(primitive: &mut GpuPrimitiveInstance, opacity: f32) {
    primitive.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(primitive.depth_u16(), opacity);
}

/// 虚拟列表中单行在视口空间的位置。
#[must_use]
pub fn virtual_row_rect(
    desc: &ScrollViewDesc,
    scroll: &ScrollState,
    row_index: usize,
    row_height: f32,
) -> Rect {
    Rect::new(
        desc.rect.origin.x,
        desc.rect.origin.y + row_index as f32 * row_height - scroll.offset().y,
        desc.rect.width(),
        row_height,
    )
}

/// 将滚动条滑块绘制为独立图元（供测试与工具使用）。
///
/// 与 [`emit_scroll_view`] 一致：按展开态宽度 [`SCROLLBAR_THUMB_WIDTH`] 绘制，
/// 颜色取 WinUI `ScrollBarThumbFill`（`ControlStrongFillColorDefault`）。
#[must_use]
pub fn scrollbar_thumb_primitive(
    desc: &ScrollViewDesc,
    offset: Vec2,
    horizontal: bool,
) -> GpuPrimitiveInstance {
    let thumb = visible_thumb_rect(
        desc.thumb_rect(offset, horizontal),
        SCROLLBAR_THUMB_WIDTH,
        horizontal,
    );
    let mut primitive = surface(
        thumb,
        SCROLLBAR_THUMB_WIDTH * 0.5,
        Token::SCROLLBAR_THUMB,
        desc.z,
    );
    primitive.prim_type_and_flags = GpuPrimitiveInstance::pack_type(
        PrimType::RoundedRect,
        Default::default(),
        SubElement::Background as u16,
    );
    primitive
}

/// 默认临界阻尼平滑滚轮角频率（rad/s）。
pub const DEFAULT_SMOOTH_WHEEL_OMEGA: f32 = 22.0;

/// 默认临界阻尼平滑滚轮收敛阈值（像素 / 单位）。
pub const DEFAULT_SMOOTH_WHEEL_EPSILON: f32 = 0.05;

/// 平滑滚轮动力学配置。
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct SmoothWheelConfig {
    /// 临界阻尼弹簧自然角频率（越大收敛越快，默认 `22.0`）。
    pub omega: f32,
    /// 位置与速度收敛阈值（默认 `0.05`）。
    pub settle_epsilon: f32,
    /// 是否遵循系统减少动态效果偏好（为 `true` 时直接瞬时吸附，不执行惯性插值）。
    pub reduced_motion: bool,
    /// 四分类动效策略（按 `MotionCategory::Scrolling` 控制瞬切与速度缩放）。
    pub motion_policy: MotionPolicy,
}

impl Default for SmoothWheelConfig {
    fn default() -> Self {
        Self {
            omega: DEFAULT_SMOOTH_WHEEL_OMEGA,
            settle_epsilon: DEFAULT_SMOOTH_WHEEL_EPSILON,
            reduced_motion: false,
            motion_policy: MotionPolicy::normal(),
        }
    }
}

impl SmoothWheelConfig {
    /// 构造开启 `reduced_motion` 的配置。
    #[must_use]
    pub const fn reduced_motion() -> Self {
        Self {
            omega: DEFAULT_SMOOTH_WHEEL_OMEGA,
            settle_epsilon: DEFAULT_SMOOTH_WHEEL_EPSILON,
            reduced_motion: true,
            motion_policy: MotionPolicy::reduced(),
        }
    }

    /// 绑定四分类 [`MotionPolicy`]。
    #[must_use]
    pub const fn with_motion_policy(mut self, policy: MotionPolicy) -> Self {
        self.motion_policy = policy;
        self.reduced_motion = policy.reduced_motion;
        self
    }

    #[must_use]
    fn should_snap(&self) -> bool {
        self.reduced_motion
            || self
                .motion_policy
                .should_snap_for(MotionCategory::Scrolling, false)
    }
}

/// 临界阻尼平滑滚轮插值器（单轴）。
#[derive(Copy, Clone, Debug, Default, PartialEq)]
pub struct SmoothWheelHandler {
    pub current: f32,
    pub target: f32,
    pub velocity: f32,
}

impl SmoothWheelHandler {
    #[must_use]
    pub const fn new(initial: f32) -> Self {
        Self {
            current: initial,
            target: initial,
            velocity: 0.0,
        }
    }

    /// 注入滚轮脉冲并钳制在 `[min, max]` 范围内。
    pub fn push_wheel_delta(&mut self, delta: f32, min: f32, max: f32) {
        let lo = min.min(max);
        let hi = min.max(max);
        self.target = (self.target + delta).clamp(lo, hi);
    }

    /// 注入滚轮脉冲并根据 `reduced_motion` 决定是否瞬时吸附到位。
    pub fn push_wheel_delta_with_motion(
        &mut self,
        delta: f32,
        min: f32,
        max: f32,
        reduced_motion: bool,
    ) {
        self.push_wheel_delta(delta, min, max);
        if reduced_motion {
            self.current = self.target;
            self.velocity = 0.0;
        }
    }

    /// 注入滚轮脉冲并根据 [`MotionPolicy`] 的 `Scrolling` 分类决定是否瞬时吸附到位。
    pub fn push_wheel_delta_with_policy(
        &mut self,
        delta: f32,
        min: f32,
        max: f32,
        policy: MotionPolicy,
    ) {
        self.push_wheel_delta(delta, min, max);
        if policy.should_snap_for(MotionCategory::Scrolling, false) {
            self.current = self.target;
            self.velocity = 0.0;
        }
    }

    /// 无动画瞬时定位到 `value` 并清零速度。
    pub fn snap_to(&mut self, value: f32) {
        self.current = value;
        self.target = value;
        self.velocity = 0.0;
    }

    /// 当前是否仍在逼近目标位置。
    #[must_use]
    pub fn is_moving(&self) -> bool {
        (self.target - self.current).abs() >= DEFAULT_SMOOTH_WHEEL_EPSILON
            || self.velocity.abs() >= DEFAULT_SMOOTH_WHEEL_EPSILON
    }

    /// 按 [`MotionPolicy`] 的 `Scrolling` 分类推进单帧步进。
    pub fn tick_with_policy(&mut self, dt: f32, policy: MotionPolicy) -> bool {
        self.tick_with_config(dt, SmoothWheelConfig::default().with_motion_policy(policy))
    }

    /// 按给定 [`SmoothWheelConfig`] 推进单帧临界阻尼步进。
    pub fn tick_with_config(&mut self, dt: f32, config: SmoothWheelConfig) -> bool {
        if !self.target.is_finite() {
            self.target = 0.0;
        }
        if !self.current.is_finite() || !self.velocity.is_finite() {
            self.current = self.target;
            self.velocity = 0.0;
            return false;
        }
        if config.should_snap() {
            self.current = self.target;
            self.velocity = 0.0;
            return false;
        }
        let eps = config.settle_epsilon.max(1e-4);
        let diff = self.target - self.current;
        if diff.abs() < eps && self.velocity.abs() < eps {
            self.current = self.target;
            self.velocity = 0.0;
            return false;
        }
        // 使用临界阻尼弹簧解析闭式解：对任意 dt > 0 无条件稳定，杜绝低帧率（如 dt=0.05s）下显式欧拉发散至 NaN。
        let omega = config.omega.max(1.0);
        let scaled_dt = config
            .motion_policy
            .effective_dt_for(MotionCategory::Scrolling, dt);
        let step = if scaled_dt.is_finite() && scaled_dt > 0.0 {
            scaled_dt.clamp(0.001, 0.25)
        } else {
            return true;
        };
        let d = self.current - self.target;
        let e = (-omega * step).exp();
        let coeff = self.velocity + omega * d;
        let new_d = (d + coeff * step) * e;
        let new_v = (self.velocity - omega * coeff * step) * e;
        self.current = self.target + new_d;
        self.velocity = new_v;
        if (self.target - self.current).abs() < eps && self.velocity.abs() < eps {
            self.current = self.target;
            self.velocity = 0.0;
            return false;
        }
        true
    }
}

/// 光标锚点缩放步进计算结果。
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct AnchoredZoomStep {
    /// 钳制后的新缩放倍率。
    pub scale: f32,
    /// 保持光标下内容点不变所需的新偏移量（滚动偏移或平移偏移，视调用函数约定而定）。
    pub offset: Vec2,
}

/// 在滚动偏移坐标系（内容坐标 `content = (cursor + scroll_offset) / scale`）下，
/// 计算以 `cursor_in_viewport` 为锚点的缩放步进结果。
#[must_use]
#[allow(clippy::too_many_arguments)]
pub fn compute_anchored_zoom_scroll_offset(
    current_scale: f32,
    target_scale: f32,
    current_offset: Vec2,
    cursor_in_viewport: Vec2,
    min_scale: f32,
    max_scale: f32,
) -> AnchoredZoomStep {
    let lo = min_scale.min(max_scale).max(1e-4);
    let hi = min_scale.max(max_scale).max(lo);
    let safe_old = current_scale.max(1e-4);
    let next_scale = target_scale.clamp(lo, hi);
    let ratio = next_scale / safe_old;
    let next_offset = (current_offset + cursor_in_viewport) * ratio - cursor_in_viewport;
    AnchoredZoomStep {
        scale: next_scale,
        offset: next_offset,
    }
}

/// 在画布平移坐标系（屏幕坐标 `screen = content * scale + pan`）下，
/// 计算以 `cursor_in_viewport` 为锚点的缩放步进结果。
#[must_use]
#[allow(clippy::too_many_arguments)]
pub fn compute_anchored_zoom_pan(
    current_scale: f32,
    target_scale: f32,
    current_pan: Vec2,
    cursor_in_viewport: Vec2,
    min_scale: f32,
    max_scale: f32,
) -> AnchoredZoomStep {
    let lo = min_scale.min(max_scale).max(1e-4);
    let hi = min_scale.max(max_scale).max(lo);
    let safe_old = current_scale.max(1e-4);
    let next_scale = target_scale.clamp(lo, hi);
    let ratio = next_scale / safe_old;
    let next_pan = cursor_in_viewport - (cursor_in_viewport - current_pan) * ratio;
    AnchoredZoomStep {
        scale: next_scale,
        offset: next_pan,
    }
}

/// 横纵双轴临界阻尼平滑滚轮插值器，内置 `reduced_motion` 尊重与光标锚点缩放步进辅助。
#[derive(Copy, Clone, Debug, Default, PartialEq)]
pub struct SmoothWheel2D {
    /// 水平轴插值器。
    pub x: SmoothWheelHandler,
    /// 垂直轴插值器。
    pub y: SmoothWheelHandler,
    /// 动力学与减少动态效果配置。
    pub config: SmoothWheelConfig,
}

impl SmoothWheel2D {
    /// 以默认配置创建双轴插值器。
    #[must_use]
    pub fn new(initial: Vec2) -> Self {
        Self::with_config(initial, SmoothWheelConfig::default())
    }

    /// 以指定配置创建双轴插值器。
    #[must_use]
    pub const fn with_config(initial: Vec2, config: SmoothWheelConfig) -> Self {
        Self {
            x: SmoothWheelHandler::new(initial.x),
            y: SmoothWheelHandler::new(initial.y),
            config,
        }
    }

    /// 动态切换是否遵循 `reduced_motion`。
    pub fn set_reduced_motion(&mut self, reduced: bool) {
        self.config.reduced_motion = reduced;
        self.config.motion_policy.reduced_motion = reduced;
        if self.config.should_snap() {
            self.x.current = self.x.target;
            self.x.velocity = 0.0;
            self.y.current = self.y.target;
            self.y.velocity = 0.0;
        }
    }

    /// 设置四分类 [`MotionPolicy`]（按 `MotionCategory::Scrolling` 控制瞬切与速度缩放）。
    pub fn set_motion_policy(&mut self, policy: MotionPolicy) {
        self.config.motion_policy = policy;
        self.config.reduced_motion = policy.reduced_motion;
        if self.config.should_snap() {
            self.x.current = self.x.target;
            self.x.velocity = 0.0;
            self.y.current = self.y.target;
            self.y.velocity = 0.0;
        }
    }

    /// 当前双轴插值位置。
    #[must_use]
    pub const fn current(&self) -> Vec2 {
        Vec2::new(self.x.current, self.y.current)
    }

    /// 当前双轴目标位置。
    #[must_use]
    pub const fn target(&self) -> Vec2 {
        Vec2::new(self.x.target, self.y.target)
    }

    /// 当前双轴速度向量。
    #[must_use]
    pub const fn velocity(&self) -> Vec2 {
        Vec2::new(self.x.velocity, self.y.velocity)
    }

    /// 任一轴是否仍在运动。
    #[must_use]
    pub fn is_moving(&self) -> bool {
        if self.config.should_snap() {
            return false;
        }
        self.x.is_moving() || self.y.is_moving()
    }

    /// 无动画瞬时定位双轴位置并清零速度。
    pub fn snap_to(&mut self, pos: Vec2) {
        self.x.snap_to(pos.x);
        self.y.snap_to(pos.y);
    }

    /// 同时向横纵双轴注入滚轮脉冲并按 `[min, max]` 钳制。
    pub fn push_wheel_delta(&mut self, delta: Vec2, min: Vec2, max: Vec2) {
        let snap = self.config.should_snap();
        self.x
            .push_wheel_delta_with_motion(delta.x, min.x, max.x, snap);
        self.y
            .push_wheel_delta_with_motion(delta.y, min.y, max.y, snap);
    }

    /// 按光标锚点缩放一步并更新双轴目标偏移（滚动偏移坐标系），返回钳制后的新缩放比。
    #[allow(clippy::too_many_arguments)]
    pub fn push_anchored_zoom_step(
        &mut self,
        current_scale: f32,
        target_scale: f32,
        cursor_in_viewport: Vec2,
        min_scale: f32,
        max_scale: f32,
        min_offset: Vec2,
        max_offset: Vec2,
    ) -> AnchoredZoomStep {
        let step = compute_anchored_zoom_scroll_offset(
            current_scale,
            target_scale,
            self.target(),
            cursor_in_viewport,
            min_scale,
            max_scale,
        );
        let lo_x = min_offset.x.min(max_offset.x);
        let hi_x = min_offset.x.max(max_offset.x);
        let lo_y = min_offset.y.min(max_offset.y);
        let hi_y = min_offset.y.max(max_offset.y);
        let clamped = Vec2::new(
            step.offset.x.clamp(lo_x, hi_x),
            step.offset.y.clamp(lo_y, hi_y),
        );
        self.x.target = clamped.x;
        self.y.target = clamped.y;
        if self.config.should_snap() {
            self.x.current = clamped.x;
            self.x.velocity = 0.0;
            self.y.current = clamped.y;
            self.y.velocity = 0.0;
        }
        AnchoredZoomStep {
            scale: step.scale,
            offset: clamped,
        }
    }

    /// 推进单帧横纵双轴阻尼步进（返回是否仍有任一轴在运动）。
    pub fn tick(&mut self, dt: f32) -> bool {
        let moving_x = self.x.tick_with_config(dt, self.config);
        let moving_y = self.y.tick_with_config(dt, self.config);
        moving_x || moving_y
    }
}

// ---------------------------------------------------------------------------
// 浏览器风格鼠标中键自动滚动（Middle-Mouse Auto-Scroll）
// ---------------------------------------------------------------------------

/// 中键按下后判定为“按住拖拽”模式的最小移动距离阈值（逻辑像素）。
pub const AUTO_SCROLL_DRAG_THRESHOLD: f32 = 6.0;

/// 自动滚动锚点周围的按轴独立静止死区半宽（逻辑像素）。
pub const AUTO_SCROLL_DEADZONE_RADIUS: f32 = 12.0;

/// 自动滚动速度曲线起步缩放基准速度（逻辑像素/秒）。
pub const AUTO_SCROLL_BASE_SPEED: f32 = 25.0;

/// 自动滚动连续归一化幂函数指数。
pub const AUTO_SCROLL_POWER_EXPONENT: f32 = 1.8;

/// 自动滚动单轴防溢出安全速度上限（逻辑像素/秒）。
pub const AUTO_SCROLL_SAFETY_MAX_SPEED: f32 = 100_000.0;

/// 自动滚动锚点圆形指示器半径（逻辑像素，直径 30px）。
pub const AUTO_SCROLL_ANCHOR_RADIUS: f32 = 15.0;

/// 当前视口允许自动滚动的有效坐标轴。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AutoScrollAxes {
    /// 是否允许水平自动滚动。
    pub horizontal: bool,
    /// 是否允许垂直自动滚动。
    pub vertical: bool,
}

impl AutoScrollAxes {
    /// 根据视口描述符的实际内容溢出情况推导可滚动轴向。
    #[must_use]
    pub fn from_desc(desc: &ScrollViewDesc) -> Self {
        let max = desc.max_offset();
        Self {
            horizontal: desc.axis.horizontal() && max.x > 0.5,
            vertical: desc.axis.vertical() && max.y > 0.5,
        }
    }

    /// 是否至少存在一个可滚动轴向。
    #[must_use]
    pub const fn any(self) -> bool {
        self.horizontal || self.vertical
    }
}

/// 自动滚动指针相对锚点的离散方向（用于动态切换方向光标）。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AutoScrollDirection {
    /// 位于死区内或尚无有效方向。
    Center,
    North,
    NorthEast,
    East,
    SouthEast,
    South,
    SouthWest,
    West,
    NorthWest,
}

/// 计算单个已启用轴向的自动滚动速度分量（逻辑像素/秒）。
fn auto_scroll_axis_velocity(offset: f32) -> f32 {
    let abs = offset.abs();
    if abs <= AUTO_SCROLL_DEADZONE_RADIUS {
        return 0.0;
    }
    let ratio = abs / AUTO_SCROLL_DEADZONE_RADIUS;
    let raw = AUTO_SCROLL_BASE_SPEED * (ratio.powf(AUTO_SCROLL_POWER_EXPONENT) - 1.0);
    // `clamp` 同时避免死区边界极小负向舍入误差以及超大有限输入幂运算溢出为无穷大。
    let mag = raw.clamp(0.0, AUTO_SCROLL_SAFETY_MAX_SPEED);
    mag.copysign(offset)
}

/// 根据指针相对锚点的偏移量与可滚动轴向计算自动滚动速度（逻辑像素/秒）与方向。
///
/// 采用浏览器风格按轴独立方形死区（[`AUTO_SCROLL_DEADZONE_RADIUS`]）与连续归一化幂函数：
/// `|v(d)| = AUTO_SCROLL_BASE_SPEED * ((|d| / AUTO_SCROLL_DEADZONE_RADIUS)^AUTO_SCROLL_POWER_EXPONENT - 1.0)`。
/// 任一输入轴非有限时安全返回零速度与 [`AutoScrollDirection::Center`]；单轴输出幅度
/// 钳位在 [`AUTO_SCROLL_SAFETY_MAX_SPEED`] 内，并基于最终有效速度向量判定八向方向。
#[must_use]
pub fn compute_auto_scroll_velocity(
    delta: Vec2,
    axes: AutoScrollAxes,
) -> (Vec2, AutoScrollDirection) {
    if !axes.any() || !delta.x.is_finite() || !delta.y.is_finite() {
        return (Vec2::ZERO, AutoScrollDirection::Center);
    }
    let vx = if axes.horizontal {
        auto_scroll_axis_velocity(delta.x)
    } else {
        0.0
    };
    let vy = if axes.vertical {
        auto_scroll_axis_velocity(delta.y)
    } else {
        0.0
    };
    let vel = Vec2::new(vx, vy);

    let dir = if vel.x == 0.0 && vel.y == 0.0 {
        return (Vec2::ZERO, AutoScrollDirection::Center);
    } else if vel.y == 0.0 {
        if vel.x > 0.0 {
            AutoScrollDirection::East
        } else {
            AutoScrollDirection::West
        }
    } else if vel.x == 0.0 {
        if vel.y > 0.0 {
            AutoScrollDirection::South
        } else {
            AutoScrollDirection::North
        }
    } else {
        // 屏幕坐标系 Y 向下为正：`atan2(y, x)` 角度按 45° 扇区量化为八向方位。
        let angle = vel.y.atan2(vel.x);
        let sector = ((angle + std::f32::consts::PI) / std::f32::consts::FRAC_PI_4 + 0.5).floor()
            as i32
            % 8;
        match sector {
            0 => AutoScrollDirection::West,
            1 => AutoScrollDirection::NorthWest,
            2 => AutoScrollDirection::North,
            3 => AutoScrollDirection::NorthEast,
            4 => AutoScrollDirection::East,
            5 => AutoScrollDirection::SouthEast,
            6 => AutoScrollDirection::South,
            7 => AutoScrollDirection::SouthWest,
            _ => AutoScrollDirection::Center,
        }
    };

    (vel, dir)
}

/// 发射 Fluent 风格的自动滚动锚点指示器浮层（纯视觉，不参与命中测试）。
#[must_use]
pub fn build_auto_scroll_anchor_output(anchor: Vec2, axes: AutoScrollAxes, z: u16) -> WidgetOutput {
    let r = AUTO_SCROLL_ANCHOR_RADIUS;
    let rect = Rect::new(anchor.x - r, anchor.y - r, r * 2.0, r * 2.0);
    let dot_r = 2.5;
    let dot_rect = Rect::new(anchor.x - dot_r, anchor.y - dot_r, dot_r * 2.0, dot_r * 2.0);

    let mut primitives = Vec::with_capacity(12);
    let mut payloads = Vec::with_capacity(8);

    // 外层半透明圆环背景与边框阴影
    primitives.push(crate::primitive::outlined(
        rect,
        r,
        Token::OVERLAY_BG,
        Token::CARD_BORDER,
        1.0,
        8.0,
        z,
    ));
    // 中心原点圆点
    primitives.push(crate::primitive::surface(
        dot_rect,
        dot_r,
        Token::TEXT_PRIMARY,
        z.saturating_add(1),
    ));

    let arrow_z = z.saturating_add(2);
    let stroke = 1.8;
    let tip_dist = 10.5;
    let wing_back = 7.0;
    let wing_span = 3.5;

    if axes.vertical {
        // 北向箭头
        crate::primitive::curve_stroke(
            [anchor.x - wing_span, anchor.y - wing_back],
            [anchor.x, anchor.y - tip_dist],
            stroke,
            Token::TEXT_PRIMARY,
            arrow_z,
            &mut primitives,
            &mut payloads,
        );
        crate::primitive::curve_stroke(
            [anchor.x, anchor.y - tip_dist],
            [anchor.x + wing_span, anchor.y - wing_back],
            stroke,
            Token::TEXT_PRIMARY,
            arrow_z,
            &mut primitives,
            &mut payloads,
        );
        // 南向箭头
        crate::primitive::curve_stroke(
            [anchor.x - wing_span, anchor.y + wing_back],
            [anchor.x, anchor.y + tip_dist],
            stroke,
            Token::TEXT_PRIMARY,
            arrow_z,
            &mut primitives,
            &mut payloads,
        );
        crate::primitive::curve_stroke(
            [anchor.x, anchor.y + tip_dist],
            [anchor.x + wing_span, anchor.y + wing_back],
            stroke,
            Token::TEXT_PRIMARY,
            arrow_z,
            &mut primitives,
            &mut payloads,
        );
    }

    if axes.horizontal {
        // 西向箭头
        crate::primitive::curve_stroke(
            [anchor.x - wing_back, anchor.y - wing_span],
            [anchor.x - tip_dist, anchor.y],
            stroke,
            Token::TEXT_PRIMARY,
            arrow_z,
            &mut primitives,
            &mut payloads,
        );
        crate::primitive::curve_stroke(
            [anchor.x - tip_dist, anchor.y],
            [anchor.x - wing_back, anchor.y + wing_span],
            stroke,
            Token::TEXT_PRIMARY,
            arrow_z,
            &mut primitives,
            &mut payloads,
        );
        // 东向箭头
        crate::primitive::curve_stroke(
            [anchor.x + wing_back, anchor.y - wing_span],
            [anchor.x + tip_dist, anchor.y],
            stroke,
            Token::TEXT_PRIMARY,
            arrow_z,
            &mut primitives,
            &mut payloads,
        );
        crate::primitive::curve_stroke(
            [anchor.x + tip_dist, anchor.y],
            [anchor.x + wing_back, anchor.y + wing_span],
            stroke,
            Token::TEXT_PRIMARY,
            arrow_z,
            &mut primitives,
            &mut payloads,
        );
    }

    WidgetOutput {
        primitives,
        payloads,
        ..Default::default()
    }
}

/// 四向边缘自动滚动默认内热区边距（单位：dp）。
pub const DEFAULT_EDGE_AUTOSCROLL_MARGIN_DP: f32 = 36.0;

/// 四向边缘自动滚动内热区起步速度（单位：dp/s）。
pub const DEFAULT_EDGE_AUTOSCROLL_MIN_SPEED_DP_S: f32 = 120.0;

/// 四向边缘自动滚动内热区贴边峰值速度（单位：dp/s）。
pub const DEFAULT_EDGE_AUTOSCROLL_INNER_MAX_SPEED_DP_S: f32 = 1600.0;

/// 四向边缘自动滚动指针越界渐进峰值速度（单位：dp/s）。
pub const DEFAULT_EDGE_AUTOSCROLL_OUTER_MAX_SPEED_DP_S: f32 = 3200.0;

/// 四向 2D 边缘自动滚动曲线配置（ADR-0061）。
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct EdgeAutoScrollConfig {
    /// 视口四条内边缘触发热区宽度（默认 `36.0dp`）。
    pub edge_margin_dp: f32,
    /// 内热区起始速度（默认 `120.0dp/s`）。
    pub min_speed_dp_s: f32,
    /// 指针抵达视口边界时的内热区最大速度（默认 `1600.0dp/s`）。
    pub inner_max_speed_dp_s: f32,
    /// 指针越出视口边界后渐进加速的上限速度（默认 `3200.0dp/s`）。
    pub outer_max_speed_dp_s: f32,
}

impl Default for EdgeAutoScrollConfig {
    fn default() -> Self {
        Self {
            edge_margin_dp: DEFAULT_EDGE_AUTOSCROLL_MARGIN_DP,
            min_speed_dp_s: DEFAULT_EDGE_AUTOSCROLL_MIN_SPEED_DP_S,
            inner_max_speed_dp_s: DEFAULT_EDGE_AUTOSCROLL_INNER_MAX_SPEED_DP_S,
            outer_max_speed_dp_s: DEFAULT_EDGE_AUTOSCROLL_OUTER_MAX_SPEED_DP_S,
        }
    }
}

/// 允许触发四向边缘自动滚动的可滚动坐标轴掩码。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct EdgeScrollAxes {
    /// 是否允许水平方向边缘自动滚动。
    pub horizontal: bool,
    /// 是否允许垂直方向边缘自动滚动。
    pub vertical: bool,
}

impl EdgeScrollAxes {
    /// 双轴均禁用。
    pub const NONE: Self = Self {
        horizontal: false,
        vertical: false,
    };
    /// 仅水平轴启用。
    pub const HORIZONTAL: Self = Self {
        horizontal: true,
        vertical: false,
    };
    /// 仅垂直轴启用。
    pub const VERTICAL: Self = Self {
        horizontal: false,
        vertical: true,
    };
    /// 水平与垂直双轴均启用。
    pub const BOTH: Self = Self {
        horizontal: true,
        vertical: true,
    };

    /// 根据视口描述符的实际内容溢出情况推导可滚动轴向。
    #[must_use]
    pub fn from_desc(desc: &ScrollViewDesc) -> Self {
        let max = desc.max_offset();
        Self {
            horizontal: desc.axis.horizontal() && max.x > 0.5,
            vertical: desc.axis.vertical() && max.y > 0.5,
        }
    }

    /// 是否至少启用了一个可滚动轴。
    #[inline]
    #[must_use]
    pub const fn any(self) -> bool {
        self.horizontal || self.vertical
    }
}

#[inline]
fn compute_edge_axis_speed(
    min_edge: f32,
    max_edge: f32,
    pointer: f32,
    config: &EdgeAutoScrollConfig,
) -> f32 {
    let extent = max_edge - min_edge;
    let margin = config.edge_margin_dp.max(0.0);
    if extent <= 0.0 || margin <= 0.0 {
        return 0.0;
    }
    let effective_margin = margin.min(extent * 0.5);
    let min_speed = config.min_speed_dp_s.max(0.0);
    let inner_max = config.inner_max_speed_dp_s.max(min_speed);
    let outer_max = config.outer_max_speed_dp_s.max(inner_max);

    let low_inner = min_edge + effective_margin;
    let high_inner = max_edge - effective_margin;

    if pointer < low_inner {
        let speed = if pointer >= min_edge {
            let ratio = ((low_inner - pointer) / effective_margin).clamp(0.0, 1.0);
            min_speed + (inner_max - min_speed) * ratio * ratio
        } else {
            let overshoot = min_edge - pointer;
            let outer_ratio = (overshoot / margin).clamp(0.0, 1.0);
            inner_max + (outer_max - inner_max) * outer_ratio
        };
        -speed
    } else if pointer > high_inner {
        if pointer <= max_edge {
            let ratio = ((pointer - high_inner) / effective_margin).clamp(0.0, 1.0);
            min_speed + (inner_max - min_speed) * ratio * ratio
        } else {
            let overshoot = pointer - max_edge;
            let outer_ratio = (overshoot / margin).clamp(0.0, 1.0);
            inner_max + (outer_max - inner_max) * outer_ratio
        }
    } else {
        0.0
    }
}

/// 计算四向 2D 边缘自动滚动瞬时速度（单位：dp/s）。
///
/// 仅对 `axes` 启用的可滚动轴计算速度，非可滚动轴恒为 `0.0`；边界钳制由滚动容器负责。
#[must_use]
pub fn compute_edge_autoscroll_velocity_2d(
    viewport: Rect,
    pointer_viewport: Vec2,
    axes: EdgeScrollAxes,
    config: &EdgeAutoScrollConfig,
) -> Vec2 {
    let vx = if axes.horizontal {
        compute_edge_axis_speed(
            viewport.origin.x,
            viewport.max().x,
            pointer_viewport.x,
            config,
        )
    } else {
        0.0
    };
    let vy = if axes.vertical {
        compute_edge_axis_speed(
            viewport.origin.y,
            viewport.max().y,
            pointer_viewport.y,
            config,
        )
    } else {
        0.0
    };
    Vec2::new(vx, vy)
}

/// 计算四向 2D 边缘自动滚动在 `dt_secs` 时间步内的偏移增量（单位：dp）。
///
/// 仅对 `axes` 启用的可滚动轴计算增量，非可滚动轴恒为 `0.0`；`dt_secs <= 0.0` 时返回 `Vec2::ZERO`。
#[must_use]
pub fn compute_edge_autoscroll_2d(
    viewport: Rect,
    pointer_viewport: Vec2,
    axes: EdgeScrollAxes,
    config: &EdgeAutoScrollConfig,
    dt_secs: f32,
) -> Vec2 {
    if dt_secs <= 0.0 || !axes.any() {
        return Vec2::ZERO;
    }
    compute_edge_autoscroll_velocity_2d(viewport, pointer_viewport, axes, config) * dt_secs
}

#[cfg(test)]
mod tests {
    use super::*;

    fn desc() -> ScrollViewDesc {
        ScrollViewDesc::new(Rect::new(0.0, 0.0, 400.0, 300.0), Vec2::new(400.0, 3000.0))
    }

    #[test]
    fn wheel_scrolling_is_clamped_to_the_content() {
        let desc = desc();
        let mut state = ScrollState::new();
        state.scroll_by(&desc, Vec2::new(0.0, 120.0));
        let policy = MotionPolicy::normal();
        state.step_with_policy(&desc, 1.0 / 60.0, policy);
        assert!(state.offset().y > 0.0);

        state.scroll_by(&desc, Vec2::new(0.0, 1_000_000.0));
        assert_eq!(state.target().y, 2700.0);
        for _ in 0..240 {
            if !state.step_with_policy(&desc, 1.0 / 60.0, policy) {
                break;
            }
        }
        assert!(
            (state.offset().y - 2700.0).abs() < 0.5,
            "{}",
            state.offset().y
        );

        state.scroll_by(&desc, Vec2::new(0.0, -1_000_000.0));
        for _ in 0..240 {
            if !state.step_with_policy(&desc, 1.0 / 60.0, policy) {
                break;
            }
        }
        assert_eq!(state.offset().y, 0.0);
    }

    #[test]
    fn a_vertical_only_view_never_scrolls_horizontally() {
        let desc = ScrollViewDesc::new(Rect::new(0.0, 0.0, 400.0, 300.0), Vec2::new(800.0, 3000.0));
        let mut state = ScrollState::new();
        state.scroll_by(&desc, Vec2::new(200.0, 100.0));
        state.step_with_policy(&desc, 1.0 / 60.0, MotionPolicy::normal());
        assert_eq!(state.offset().x, 0.0);
        assert!(state.offset().y > 0.0);
    }

    #[test]
    fn the_thumb_ratio_tracks_the_viewport() {
        let desc = ScrollViewDesc::new(Rect::new(0.0, 0.0, 400.0, 300.0), Vec2::new(400.0, 600.0));
        let track = desc.track_rect(false);
        let thumb = desc.thumb_rect(Vec2::ZERO, false);
        assert!((thumb.height() - track.height() * 0.5).abs() < 1e-3);

        assert_eq!(
            desc.thumb_rect(Vec2::new(0.0, 300.0), false).max().y,
            track.max().y
        );
        assert_eq!(
            desc.thumb_rect(Vec2::new(0.0, 300.0), false).height(),
            thumb.height()
        );
    }

    #[test]
    fn the_thumb_is_never_smaller_than_the_minimum() {
        let desc = ScrollViewDesc::new(
            Rect::new(0.0, 0.0, 400.0, 300.0),
            Vec2::new(400.0, 100_000.0),
        );
        assert!(desc.thumb_rect(Vec2::ZERO, false).height() >= MIN_THUMB);
    }

    #[test]
    fn dragging_the_thumb_moves_the_content_by_the_track_ratio() {
        let desc = desc();
        let mut state = ScrollState::new();
        state.begin_drag(ScrollbarAxis::Vertical, 10.0);
        assert_eq!(state.dragging(), Some(ScrollbarAxis::Vertical));
        state.drag_to(&desc, 110.0);
        assert!(state.offset().y > 0.0);
        state.end_drag();
        assert!(state.dragging().is_none());
    }

    #[test]
    fn a_thumb_drag_is_clamped_at_both_ends() {
        let desc = desc();
        let mut state = ScrollState::new();
        state.begin_drag(ScrollbarAxis::Vertical, 100.0);
        state.drag_to(&desc, 100_000.0);
        assert_eq!(state.offset().y, 2700.0);
        state.drag_to(&desc, -100_000.0);
        assert_eq!(state.offset().y, 0.0);
    }

    #[test]
    fn clicking_the_track_jumps_towards_the_click() {
        let desc = desc();
        let mut state = ScrollState::new();
        let track = desc.track_rect(false);
        state.jump_from_track(
            &desc,
            Vec2::new(track.center().x, track.origin.y + track.height() * 0.5),
        );
        assert!(state.target().y > 1000.0);
    }

    #[test]
    fn the_scrollbar_fades_after_the_hold_expires() {
        let desc = desc();
        let mut state = ScrollState::new();
        assert_eq!(state.scrollbar_opacity(), 0.0);

        state.scroll_by(&desc, Vec2::new(0.0, 60.0));
        assert_eq!(state.scrollbar_opacity(), 1.0);

        // 弹簧仍在运动，因此滚动条保持可见。
        state.tick_scrollbar_with_policy(0.016, false, MotionPolicy::normal());
        assert_eq!(state.scrollbar_opacity(), 1.0);

        // 立即跳转稳定，随后保持一秒。
        state.jump_to(&desc, Vec2::new(0.0, 120.0));
        assert_eq!(state.scrollbar_opacity(), 1.0);
        state.tick_scrollbar_with_policy(SCROLLBAR_HOLD + 0.01, false, MotionPolicy::normal());
        assert!(state.scrollbar_opacity() < 1.0);
        state.tick_scrollbar_with_policy(SCROLLBAR_FADE, false, MotionPolicy::normal());
        assert_eq!(state.scrollbar_opacity(), 0.0);
    }

    #[test]
    fn hovering_reveals_the_scrollbar_without_scrolling() {
        let mut state = ScrollState::new();
        assert_eq!(state.scrollbar_opacity(), 0.0);
        assert!(state.tick_scrollbar_with_policy(0.016, true, MotionPolicy::normal()));
        assert_eq!(state.scrollbar_opacity(), 1.0);
    }

    #[test]
    fn scrolling_reveals_the_bar_and_the_emitter_writes_its_opacity() {
        let desc = desc();
        let mut state = ScrollState::new();
        state.jump_to(&desc, Vec2::new(0.0, 60.0));
        let output = emit_scroll_view(9, &desc, &state, ControlState::default());
        // 静止态保持稳定双槽位：索引 0 轨道胶囊全透明，索引 1 为 2px 细指示条。
        assert_eq!(
            output.output.primitives.len(),
            2,
            "stable two-slot output: track capsule + thumb"
        );
        assert_eq!(output.output.primitives[0].opacity(), 0.0);
        assert_eq!(
            output.output.primitives[1].size[0],
            SCROLLBAR_THUMB_IDLE_WIDTH
        );
        assert!(output.output.primitives[1].opacity() > 0.99);

        // 悬停展开为半透明轨道胶囊 + 6px 粗滑块。
        let hovered = emit_scroll_view(
            9,
            &desc,
            &state,
            ControlState {
                phase: PointerPhase::Hovered,
                ..ControlState::default()
            },
        );
        assert_eq!(
            hovered.output.primitives.len(),
            2,
            "expanded state paints track capsule and thumb"
        );
        assert_eq!(hovered.output.primitives[0].size[0], SCROLLBAR_WIDTH);
        assert_eq!(hovered.output.primitives[1].size[0], SCROLLBAR_THUMB_WIDTH);
    }

    #[test]
    fn the_clip_covers_the_viewport_and_the_transform_owns_the_offset() {
        let desc = desc();
        let mut state = ScrollState::new();
        state.jump_to(&desc, Vec2::new(0.0, 120.0));
        let output = emit_scroll_view(7, &desc, &state, ControlState::default());
        assert_eq!(output.clip.aabb_clip, [0.0, 0.0, 400.0, 300.0]);
        assert_eq!(output.transform.translation, [0.0, -120.0]);
        assert!(
            output
                .output
                .hit
                .as_ref()
                .is_some_and(|hit| hit.bounds.contains_rect(&desc.rect))
        );
    }

    #[test]
    fn a_sub_row_scroll_rebinds_nothing() {
        let desc = desc();
        let mut state = ScrollState::new();
        let mut list = VirtualList::new(28.0, 1.0);
        let first = update_virtual_list(&mut list, &desc, &state);
        assert!(first.slots > 0);

        state.jump_to(&desc, Vec2::new(0.0, 7.5));
        let second = update_virtual_list(&mut list, &desc, &state);
        assert!(second.update.offset_only, "{:?}", second.update);
        assert_eq!(second.update.rebound, 0);
        assert_eq!(second.update.offset, -7.5);
        assert_eq!(second.transform.translation, [0.0, -7.5]);
    }

    #[test]
    fn a_virtual_list_keeps_its_entity_budget_across_a_long_scroll() {
        let desc = ScrollViewDesc::new(
            Rect::new(0.0, 0.0, 400.0, 800.0),
            Vec2::new(400.0, 28.0 * 100_000.0),
        );
        let mut state = ScrollState::new();
        let mut list = VirtualList::new(28.0, 1.0);
        let _ = update_virtual_list(&mut list, &desc, &state);
        let budget = list.slot_count();
        for offset in [28.0, 2_800.0, 280_000.0, 2_800_000.0] {
            state.jump_to(&desc, Vec2::new(0.0, offset));
            let _ = update_virtual_list(&mut list, &desc, &state);
            assert_eq!(list.slot_count(), budget);
        }
        assert!((28..=120).contains(&budget), "{budget}");
    }

    #[test]
    fn dragging_thumb_across_travel_reaches_exact_max_scroll() {
        let desc = desc();
        let track = desc.track_rect(false);
        let thumb = desc.thumb_rect(Vec2::ZERO, false);
        let travel = track.height() - thumb.height();
        let mut state = ScrollState::new();
        let start = track.origin.y + thumb.height() * 0.5;
        state.begin_drag(ScrollbarAxis::Vertical, start);
        state.drag_to(&desc, start + travel);
        assert!(
            (state.offset().y - desc.max_offset().y).abs() < 1e-3,
            "{} should equal {}",
            state.offset().y,
            desc.max_offset().y
        );
    }

    #[test]
    fn both_scrollbar_thumbs_and_tracks_are_pickable_and_registered() {
        let mut desc =
            ScrollViewDesc::new(Rect::new(0.0, 0.0, 400.0, 300.0), Vec2::new(800.0, 3000.0));
        desc.axis = ScrollAxis::Both;
        let state = ScrollState::new();
        let output = emit_scroll_view(90, &desc, &state, ControlState::default());
        assert_eq!(
            output.hits.len(),
            4,
            "vertical and horizontal thumb + track hits"
        );

        let mut collector = SceneCollector::new(1);
        output.push_into(&mut collector, 90);
        assert_eq!(
            collector.regions.len(),
            5,
            "viewport hit plus two thumbs and two tracks"
        );
        assert!(
            collector
                .regions
                .iter()
                .any(|r| r.node == scrollbar_thumb_node(90, ScrollbarAxis::Vertical))
        );
        assert!(
            collector
                .regions
                .iter()
                .any(|r| r.node == scrollbar_track_node(90, ScrollbarAxis::Vertical))
        );
        assert!(
            collector
                .regions
                .iter()
                .any(|r| r.node == scrollbar_thumb_node(90, ScrollbarAxis::Horizontal))
        );
        assert!(
            collector
                .regions
                .iter()
                .any(|r| r.node == scrollbar_track_node(90, ScrollbarAxis::Horizontal))
        );
    }

    #[test]
    fn reduce_pointer_grabs_the_thumb_and_drags_to_the_end() {
        let desc = desc();
        let mut state = ScrollState::new();
        let thumb = desc.thumb_rect(Vec2::ZERO, false);
        let press = thumb.center();
        assert!(state.reduce_pointer(&desc, ScrollPointerEvent::Press(press)));
        assert_eq!(state.dragging(), Some(ScrollbarAxis::Vertical));

        let track = desc.track_rect(false);
        let travel = track.height() - thumb.height();
        assert!(state.reduce_pointer(
            &desc,
            ScrollPointerEvent::Drag(Vec2::new(press.x, press.y + travel))
        ));
        assert!((state.offset().y - desc.max_offset().y).abs() < 1e-3);
        assert!(state.reduce_pointer(&desc, ScrollPointerEvent::Release));
        assert!(state.dragging().is_none());
    }

    #[test]
    fn reduce_pointer_jumps_directly_on_a_track_click() {
        let desc = desc();
        let mut state = ScrollState::new();
        let track = desc.track_rect(false);
        let near_bottom = Vec2::new(track.center().x, track.max().y - 2.0);
        assert!(state.reduce_pointer(&desc, ScrollPointerEvent::Press(near_bottom)));
        assert!(
            (state.offset().y - desc.max_offset().y).abs() < 1e-3,
            "clicking near bottom of track must jump directly to max_offset, got {}",
            state.offset().y
        );
        assert!(state.dragging().is_none(), "a track click does not capture");

        // 点击轨道中点应直接跳转到中段位置。
        let mid = Vec2::new(track.center().x, track.center().y);
        assert!(state.reduce_pointer(&desc, ScrollPointerEvent::Press(mid)));
        let expected_mid = desc.max_offset().y * 0.5;
        assert!(
            (state.offset().y - expected_mid).abs() < 2.0,
            "clicking track center must jump to midpoint ({expected_mid}), got {}",
            state.offset().y
        );
    }

    #[test]
    fn overlay_scrollbar_emits_nothing_when_content_fits_viewport() {
        let viewport = Rect::new(10.0, 20.0, 320.0, 240.0);
        let exact = ScrollBarDesc::vertical(viewport, 240.0, 0.0);
        let shorter = ScrollBarDesc::vertical(viewport, 120.0, 0.0);

        for bar in [exact, shorter] {
            let out = emit_scrollbar(42, &bar);
            assert!(out.is_empty());
            assert!(out.output.primitives.is_empty());
            assert!(out.hits.is_empty());
            assert!(out.track_rect.is_none());
            assert!(out.thumb_rect.is_none());
            assert!(out.visible_thumb_rect.is_none());
            assert!(out.track_node.is_none());
            assert!(out.thumb_node.is_none());
        }
    }

    #[test]
    fn overlay_scrollbar_auto_idle_emits_2px_translucent_indicator_and_both_hits() {
        let viewport = Rect::new(0.0, 0.0, 320.0, 240.0);
        let bar = ScrollBarDesc::vertical(viewport, 960.0, 0.0);
        let out = emit_scrollbar(42, &bar);

        assert!(!out.is_empty());
        assert_eq!(out.output.primitives.len(), 2);
        assert_eq!(out.output.primitives[0].opacity(), 0.0);
        let track = out.track_rect.expect("overflowing track rect");
        let thumb_prim = &out.output.primitives[1];
        assert_eq!(thumb_prim.size[0], SCROLLBAR_THUMB_IDLE_WIDTH);
        let expected_idle_x = track.max().x - SCROLLBAR_EDGE_INSET - SCROLLBAR_THUMB_IDLE_WIDTH;
        assert!(
            (thumb_prim.local_pos[0] - expected_idle_x).abs() < 1e-3,
            "idle 2px vertical thumb must hug outer right edge: got {}, expected {expected_idle_x}",
            thumb_prim.local_pos[0]
        );
        assert!((thumb_prim.opacity() - SCROLLBAR_IDLE_OPACITY).abs() < 0.02);

        assert_eq!(out.hits.len(), 2);
        assert_eq!(
            out.hits[0].node,
            scrollbar_thumb_node(42, ScrollbarAxis::Vertical)
        );
        assert_eq!(
            out.hits[1].node,
            scrollbar_track_node(42, ScrollbarAxis::Vertical)
        );
        assert!(
            out.hits[0].z > out.hits[1].z,
            "thumb hit must sit above track hit"
        );
        assert_eq!(Some(out.hits[0].bounds), out.thumb_rect);
        assert_eq!(Some(out.hits[1].bounds), out.track_rect);
    }

    #[test]
    fn overlay_scrollbar_hovered_and_dragging_expand_to_6px_thumb_and_track_capsule() {
        let viewport = Rect::new(0.0, 0.0, 320.0, 240.0);

        let mut hovered = ScrollBarDesc::vertical(viewport, 960.0, 120.0);
        hovered.hovered = true;
        let mut dragging = ScrollBarDesc::vertical(viewport, 960.0, 120.0);
        dragging.dragging = true;

        for bar in [hovered, dragging] {
            let out = emit_scrollbar(77, &bar);
            assert_eq!(out.output.primitives.len(), 2);
            let track_capsule = &out.output.primitives[0];
            let thumb_prim = &out.output.primitives[1];

            let track = out.track_rect.expect("expanded track rect");
            assert_eq!(track_capsule.size[0], SCROLLBAR_WIDTH);
            assert!((track_capsule.opacity() - SCROLLBAR_TRACK_CAPSULE_OPACITY).abs() < 0.02);
            assert_eq!(thumb_prim.size[0], SCROLLBAR_THUMB_WIDTH);
            let expected_expanded_x = track.max().x - SCROLLBAR_EDGE_INSET - SCROLLBAR_THUMB_WIDTH;
            assert!(
                (thumb_prim.local_pos[0] - expected_expanded_x).abs() < 1e-3,
                "expanded 6px thumb must align flush right with single SCROLLBAR_EDGE_INSET"
            );
            assert!(thumb_prim.opacity() > 0.99);
            assert!(
                thumb_prim.depth_u16() > track_capsule.depth_u16(),
                "thumb must render above track capsule"
            );
            assert_eq!(out.hits.len(), 2);
        }
    }

    #[test]
    fn overlay_scrollbar_visibility_modes_hidden_and_always_expanded() {
        let viewport = Rect::new(0.0, 0.0, 320.0, 240.0);

        // Hidden 模式即使溢出也不发射任何图元与命中区。
        let mut hidden = ScrollBarDesc::vertical(viewport, 1200.0, 100.0);
        hidden.visibility = ScrollBarVisibility::Hidden;
        hidden.hovered = true;
        let hidden_out = emit_scrollbar(10, &hidden);
        assert!(hidden_out.is_empty());

        // AlwaysExpanded 在溢出时无需悬停即展开为 6px 滑块 + 半透明轨道胶囊。
        let mut always = ScrollBarDesc::vertical(viewport, 1200.0, 100.0);
        always.visibility = ScrollBarVisibility::AlwaysExpanded;
        let always_out = emit_scrollbar(10, &always);
        assert_eq!(always_out.output.primitives.len(), 2);
        assert_eq!(always_out.output.primitives[0].size[0], SCROLLBAR_WIDTH);
        assert_eq!(
            always_out.output.primitives[1].size[0],
            SCROLLBAR_THUMB_WIDTH
        );

        // AlwaysExpanded 未溢出时仍保持 0 图元、0 命中区。
        let mut always_fit = ScrollBarDesc::vertical(viewport, 200.0, 0.0);
        always_fit.visibility = ScrollBarVisibility::AlwaysExpanded;
        assert!(emit_scrollbar(10, &always_fit).is_empty());
    }

    #[test]
    fn overlay_scrollbar_horizontal_geometry_and_sub_hit_ids() {
        let viewport = Rect::new(0.0, 0.0, 400.0, 200.0);
        let mut bar = ScrollBarDesc::horizontal(viewport, 1200.0, 200.0);
        let idle = emit_scrollbar(55, &bar);
        assert_eq!(idle.output.primitives.len(), 2);
        assert_eq!(idle.output.primitives[0].opacity(), 0.0);
        let h_track = idle.track_rect.expect("horizontal track rect");
        assert_eq!(
            idle.output.primitives[1].size[1],
            SCROLLBAR_THUMB_IDLE_WIDTH
        );
        let expected_idle_y = h_track.max().y - SCROLLBAR_EDGE_INSET - SCROLLBAR_THUMB_IDLE_WIDTH;
        assert!(
            (idle.output.primitives[1].local_pos[1] - expected_idle_y).abs() < 1e-3,
            "idle 2px horizontal thumb must hug outer bottom edge: got {}, expected {expected_idle_y}",
            idle.output.primitives[1].local_pos[1]
        );
        assert_eq!(
            idle.thumb_node,
            Some(scrollbar_thumb_node(55, ScrollbarAxis::Horizontal))
        );
        assert_eq!(
            idle.track_node,
            Some(scrollbar_track_node(55, ScrollbarAxis::Horizontal))
        );

        bar.hovered = true;
        let expanded = emit_scrollbar(55, &bar);
        assert_eq!(expanded.output.primitives.len(), 2);
        assert_eq!(expanded.output.primitives[0].size[1], SCROLLBAR_WIDTH);
        assert_eq!(expanded.output.primitives[1].size[1], SCROLLBAR_THUMB_WIDTH);
    }

    #[test]
    fn overlay_scrollbar_drag_and_track_page_math_match_thumb_geometry() {
        let viewport = Rect::new(0.0, 0.0, 400.0, 300.0);
        let bar = ScrollBarDesc::vertical(viewport, 3000.0, 0.0);
        let track = bar.track_rect();
        let thumb = bar.thumb_rect();
        let travel = track.height() - thumb.height();

        let end_offset = bar.offset_for_drag(0.0, thumb.center().y, thumb.center().y + travel);
        assert!((end_offset - bar.max_offset()).abs() < 1e-3);

        // 点击滑块下方轨道向后翻一页。
        let below = Vec2::new(track.center().x, track.max().y - 4.0);
        assert_eq!(bar.page_offset_for_track_click(below), Some(300.0));

        // 位于中间偏移时，点击滑块上方轨道向前翻一页；点击滑块本身不翻页。
        let mid_bar = ScrollBarDesc::vertical(viewport, 3000.0, 600.0);
        let mid_thumb = mid_bar.thumb_rect();
        let above = Vec2::new(track.center().x, track.origin.y + 2.0);
        assert_eq!(mid_bar.page_offset_for_track_click(above), Some(300.0));
        assert_eq!(
            mid_bar.page_offset_for_track_click(mid_thumb.center()),
            None
        );
        assert_eq!(
            mid_bar.page_offset_for_track_click(Vec2::new(10.0, 10.0)),
            None
        );
    }

    #[test]
    fn scroll_view_idle_overflow_shows_2px_indicator_and_hidden_hides_bar() {
        let mut desc = desc();
        let fresh = ScrollState::new();
        // 即使尚未滚动（bar_opacity == 0.0），溢出时仍显示克制的 2px 半透明指示条。
        let idle = emit_scroll_view(90, &desc, &fresh, ControlState::default());
        assert_eq!(idle.output.primitives.len(), 2);
        assert_eq!(idle.output.primitives[0].opacity(), 0.0);
        assert_eq!(
            idle.output.primitives[1].size[0],
            SCROLLBAR_THUMB_IDLE_WIDTH
        );
        assert!((idle.output.primitives[1].opacity() - SCROLLBAR_IDLE_OPACITY).abs() < 0.02);
        assert_eq!(idle.hits.len(), 2);

        // Hidden 模式不发射滚动条图元与命中区，仅保留视口滚轮命中区。
        desc.scrollbar_visibility = ScrollBarVisibility::Hidden;
        let hidden = emit_scroll_view(90, &desc, &fresh, ControlState::default());
        assert!(hidden.output.primitives.is_empty());
        assert!(hidden.hits.is_empty());
        assert!(hidden.output.hit.is_some());
    }

    #[test]
    fn smooth_wheel_2d_damps_both_axes_and_converges_without_overshoot() {
        let mut wheel = SmoothWheel2D::new(Vec2::ZERO);
        wheel.push_wheel_delta(
            Vec2::new(180.0, 320.0),
            Vec2::ZERO,
            Vec2::new(1000.0, 2000.0),
        );
        assert!(wheel.is_moving());
        assert_eq!(wheel.target(), Vec2::new(180.0, 320.0));

        let mut prev = Vec2::ZERO;
        let mut settled = false;
        for _ in 0..180 {
            let moving = wheel.tick(1.0 / 60.0);
            let cur = wheel.current();
            assert!(cur.x >= prev.x - 1e-3 && cur.x <= 180.5);
            assert!(cur.y >= prev.y - 1e-3 && cur.y <= 320.5);
            prev = cur;
            if !moving {
                settled = true;
                break;
            }
        }
        assert!(settled, "SmoothWheel2D failed to converge within 3 seconds");
        assert_eq!(wheel.current(), Vec2::new(180.0, 320.0));
        assert_eq!(wheel.velocity(), Vec2::ZERO);
    }

    #[test]
    fn smooth_wheel_respects_reduced_motion_on_single_and_dual_axis() {
        let mut single = SmoothWheelHandler::new(0.0);
        single.push_wheel_delta_with_motion(240.0, 0.0, 1000.0, true);
        assert_eq!(single.current, 240.0);
        assert_eq!(single.velocity, 0.0);
        assert!(!single.tick_with_policy(1.0 / 60.0, MotionPolicy::reduced()));

        let mut dual = SmoothWheel2D::with_config(Vec2::ZERO, SmoothWheelConfig::reduced_motion());
        dual.push_wheel_delta(Vec2::new(150.0, 280.0), Vec2::ZERO, Vec2::new(500.0, 500.0));
        assert_eq!(dual.current(), Vec2::new(150.0, 280.0));
        assert!(!dual.is_moving());
        assert!(!dual.tick(1.0 / 60.0));
    }

    #[test]
    fn anchored_zoom_keeps_content_point_under_cursor_invariant() {
        // 滚动偏移坐标系：content = (cursor + offset) / scale
        let cursor = Vec2::new(320.0, 180.0);
        let old_scale = 1.0;
        let old_offset = Vec2::new(100.0, 60.0);
        let content_before = (cursor + old_offset) / old_scale;

        let step =
            compute_anchored_zoom_scroll_offset(old_scale, 2.0, old_offset, cursor, 0.25, 8.0);
        assert_eq!(step.scale, 2.0);
        let content_after = (cursor + step.offset) / step.scale;
        assert!((content_after - content_before).length() < 1e-4);

        // 平移坐标系：content = (cursor - pan) / scale
        let old_pan = Vec2::new(-40.0, 25.0);
        let pan_content_before = (cursor - old_pan) / old_scale;
        let pan_step = compute_anchored_zoom_pan(old_scale, 2.5, old_pan, cursor, 0.25, 8.0);
        assert_eq!(pan_step.scale, 2.5);
        let pan_content_after = (cursor - pan_step.offset) / pan_step.scale;
        assert!((pan_content_after - pan_content_before).length() < 1e-4);

        // SmoothWheel2D 光标锚点缩放步进集成
        let mut wheel = SmoothWheel2D::new(old_offset);
        let integrated = wheel.push_anchored_zoom_step(
            old_scale,
            2.0,
            cursor,
            0.25,
            8.0,
            Vec2::ZERO,
            Vec2::new(4000.0, 4000.0),
        );
        assert_eq!(integrated.scale, 2.0);
        assert_eq!(wheel.target(), integrated.offset);
        assert!(wheel.is_moving());
    }

    #[test]
    fn auto_scroll_velocity_respects_deadzone_axes_and_cap() {
        let both = AutoScrollAxes {
            horizontal: true,
            vertical: true,
        };
        let vertical_only = AutoScrollAxes {
            horizontal: false,
            vertical: true,
        };

        // 1. 死区 C0 连续性：边界处严格为零，越界 0.01 DIP 后为极小正值。
        let (v_zero, d_zero) = compute_auto_scroll_velocity(Vec2::new(12.0, -12.0), both);
        assert_eq!(v_zero, Vec2::ZERO);
        assert_eq!(d_zero, AutoScrollDirection::Center);

        let (v_eps, d_eps) = compute_auto_scroll_velocity(Vec2::new(0.0, 12.01), both);
        assert_eq!(v_eps.x, 0.0);
        assert!(v_eps.y > 0.0 && v_eps.y < 0.1, "unexpected eps speed: {}", v_eps.y);
        assert_eq!(d_eps, AutoScrollDirection::South);

        // 2. 按轴独立方形死区与轴向掩码：未越界或未启用轴严格为 0，方向基于有效速度向量判定。
        let (v_sq, d_sq) = compute_auto_scroll_velocity(Vec2::new(8.0, 20.0), both);
        assert_eq!(v_sq.x, 0.0);
        assert!((v_sq.y - 37.7).abs() < 0.5, "unexpected 20px speed: {}", v_sq.y);
        assert_eq!(d_sq, AutoScrollDirection::South);

        let (v_masked, d_masked) = compute_auto_scroll_velocity(Vec2::new(50.0, 40.0), vertical_only);
        assert_eq!(v_masked.x, 0.0);
        assert!(v_masked.y > 0.0);
        assert_eq!(d_masked, AutoScrollDirection::South);

        // 3. 微调 / 中速 / 高速量级与符号保留（独立手算参考值）。
        let (v_100, d_100) = compute_auto_scroll_velocity(Vec2::new(-100.0, 0.0), both);
        assert!((v_100.x + 1111.09).abs() < 2.0, "unexpected -100px speed: {}", v_100.x);
        assert_eq!(v_100.y, 0.0);
        assert_eq!(d_100, AutoScrollDirection::West);

        let (v_400, d_400) = compute_auto_scroll_velocity(Vec2::new(0.0, -400.0), both);
        assert_eq!(v_400.x, 0.0);
        assert!((v_400.y + 13_750.96).abs() < 5.0, "unexpected -400px speed: {}", v_400.y);
        assert_eq!(d_400, AutoScrollDirection::North);

        let (v_800, d_800) = compute_auto_scroll_velocity(Vec2::new(800.0, 800.0), both);
        assert!((v_800.x - 47_945.67).abs() < 15.0, "unexpected 800px x speed: {}", v_800.x);
        assert!((v_800.y - 47_945.67).abs() < 15.0, "unexpected 800px y speed: {}", v_800.y);
        assert_eq!(d_800, AutoScrollDirection::SouthEast);

        // 4. 防溢出安全钳位与非有限输入护栏。
        let (v_cap, d_ne) = compute_auto_scroll_velocity(Vec2::new(2500.0, -2500.0), both);
        assert!((v_cap.x - AUTO_SCROLL_SAFETY_MAX_SPEED).abs() < 1e-2);
        assert!((v_cap.y + AUTO_SCROLL_SAFETY_MAX_SPEED).abs() < 1e-2);
        assert_eq!(d_ne, AutoScrollDirection::NorthEast);

        let (v_huge, d_huge) = compute_auto_scroll_velocity(Vec2::new(f32::MAX, 0.0), both);
        assert_eq!(v_huge, Vec2::new(AUTO_SCROLL_SAFETY_MAX_SPEED, 0.0));
        assert_eq!(d_huge, AutoScrollDirection::East);

        for bad in [
            Vec2::new(f32::NAN, 20.0),
            Vec2::new(20.0, f32::NAN),
            Vec2::new(f32::INFINITY, 0.0),
            Vec2::new(0.0, f32::NEG_INFINITY),
        ] {
            let (v_bad, d_bad) = compute_auto_scroll_velocity(bad, both);
            assert_eq!(v_bad, Vec2::ZERO);
            assert_eq!(d_bad, AutoScrollDirection::Center);
        }
    }

    #[test]
    fn scroll_by_immediate_clamps_without_spring_lag() {
        let desc = ScrollViewDesc::new(Rect::new(0.0, 0.0, 200.0, 200.0), Vec2::new(200.0, 600.0));
        let mut st = ScrollState::new();
        assert!(st.scroll_by_immediate(&desc, Vec2::new(0.0, 120.0)));
        assert!((st.offset().y - 120.0).abs() < 1e-4);
        assert!(!st.is_animating());
        assert!(st.scroll_by_immediate(&desc, Vec2::new(0.0, 500.0)));
        assert!((st.offset().y - 400.0).abs() < 1e-4);
        assert!(!st.scroll_by_immediate(&desc, Vec2::new(0.0, 50.0)));
    }

    #[test]
    fn build_auto_scroll_anchor_output_produces_visual_only_primitives() {
        let out = build_auto_scroll_anchor_output(
            Vec2::new(100.0, 150.0),
            AutoScrollAxes {
                horizontal: true,
                vertical: true,
            },
            60000,
        );
        assert!(out.hit.is_none());
        assert!(out.primitives.len() >= 10);
        assert_eq!(out.payloads.len(), 8);
    }

    #[test]
    fn smooth_wheel_analytical_spring_stays_stable_at_large_dt() {
        let mut h = SmoothWheelHandler::new(0.0);
        h.target = 500.0;
        for _ in 0..40 {
            let _ = h.tick_with_policy(0.05, MotionPolicy::normal());
            assert!(h.current.is_finite() && h.velocity.is_finite());
            assert!(
                h.current >= -1e-3 && h.current <= 500.5,
                "analytical critically damped spring must not diverge or overshoot: {}",
                h.current
            );
        }
        assert!((h.current - 500.0).abs() < 0.5, "got {}", h.current);
    }

    #[test]
    fn scrollbar_track_is_flush_to_viewport_edge_and_thumb_uses_single_inset() {
        let viewport = Rect::new(10.0, 20.0, 300.0, 200.0);

        let mut vbar = ScrollBarDesc::vertical(viewport, 800.0, 0.0);
        let v_track = vbar.track_rect();
        assert!((v_track.max().x - viewport.max().x).abs() < 1e-3);
        let v_idle = emit_scrollbar(101, &vbar)
            .visible_thumb_rect
            .expect("vertical idle thumb");
        assert!((v_idle.max().x - (viewport.max().x - SCROLLBAR_EDGE_INSET)).abs() < 1e-3);
        vbar.hovered = true;
        let v_exp = emit_scrollbar(101, &vbar)
            .visible_thumb_rect
            .expect("vertical expanded thumb");
        assert!((v_exp.max().x - (viewport.max().x - SCROLLBAR_EDGE_INSET)).abs() < 1e-3);
        assert!((v_exp.width() - SCROLLBAR_THUMB_WIDTH).abs() < 1e-3);

        let mut hbar = ScrollBarDesc::horizontal(viewport, 900.0, 0.0);
        let h_track = hbar.track_rect();
        assert!((h_track.max().y - viewport.max().y).abs() < 1e-3);
        let h_idle = emit_scrollbar(102, &hbar)
            .visible_thumb_rect
            .expect("horizontal idle thumb");
        assert!((h_idle.max().y - (viewport.max().y - SCROLLBAR_EDGE_INSET)).abs() < 1e-3);
        hbar.hovered = true;
        let h_exp = emit_scrollbar(102, &hbar)
            .visible_thumb_rect
            .expect("horizontal expanded thumb");
        assert!((h_exp.max().y - (viewport.max().y - SCROLLBAR_EDGE_INSET)).abs() < 1e-3);
    }

    #[test]
    fn synthesize_scrollable_area_scrollbars_anchors_to_scrollbar_host_rect() {
        let host = Rect::new(40.0, 50.0, 260.0, 300.0);
        let viewport = Rect::new(48.0, 86.0, 244.0, 250.0);
        let area = ScrollableArea::both(
            9001,
            viewport,
            Vec2::new(600.0, 800.0),
            ScrollPersistence::Ephemeral,
        )
        .with_scrollbar_host_rect(host);
        let state = ScrollState::new();
        let bars = synthesize_scrollable_area_scrollbars(&area, &state, None, None, Vec2::ZERO);
        assert_eq!(bars.len(), 2);

        let v_track = bars[0].track_rect.expect("vertical track");
        assert!((v_track.max().x - host.max().x).abs() < 1e-3);
        assert!((v_track.origin.y - viewport.origin.y).abs() < 1e-3);
        let v_thumb = bars[0].visible_thumb_rect.expect("vertical thumb");
        assert!((v_thumb.max().x - (host.max().x - SCROLLBAR_EDGE_INSET)).abs() < 1e-3);

        let h_track = bars[1].track_rect.expect("horizontal track");
        assert!((h_track.max().y - host.max().y).abs() < 1e-3);
        assert!((h_track.origin.x - viewport.origin.x).abs() < 1e-3);
        let h_thumb = bars[1].visible_thumb_rect.expect("horizontal thumb");
        assert!((h_thumb.max().y - (host.max().y - SCROLLBAR_EDGE_INSET)).abs() < 1e-3);
    }

    #[test]
    fn scrollbar_emit_and_primitive_use_scrollbar_thumb_and_disabled_tokens() {
        assert_eq!(
            crate::remap_token_to_disabled(Token::SCROLLBAR_THUMB),
            Token::CONTROL_DISABLED_THUMB
        );

        let viewport = Rect::new(0.0, 0.0, 240.0, 160.0);
        let mut bar = ScrollBarDesc::vertical(viewport, 640.0, 40.0);

        let enabled = emit_scrollbar(77, &bar);
        assert_eq!(enabled.output.primitives.len(), 2);
        assert_eq!(
            enabled.output.primitives[1].fill_token_or_uv,
            u32::from(Token::SCROLLBAR_THUMB.raw())
        );

        bar.disabled = true;
        let disabled = emit_scrollbar(77, &bar);
        assert_eq!(disabled.output.primitives.len(), 2);
        assert_eq!(
            disabled.output.primitives[1].fill_token_or_uv,
            u32::from(Token::CONTROL_DISABLED_THUMB.raw())
        );

        let mut logical = LogicalScrollBarDesc::vertical(viewport, 0.25, 0.25);
        let logical_enabled = emit_logical_scrollbar(78, &logical);
        assert_eq!(logical_enabled.output.primitives.len(), 2);
        assert_eq!(
            logical_enabled.output.primitives[1].fill_token_or_uv,
            u32::from(Token::SCROLLBAR_THUMB.raw())
        );

        logical.disabled = true;
        let logical_disabled = emit_logical_scrollbar(78, &logical);
        assert_eq!(logical_disabled.output.primitives.len(), 2);
        assert_eq!(
            logical_disabled.output.primitives[1].fill_token_or_uv,
            u32::from(Token::CONTROL_DISABLED_THUMB.raw())
        );

        let view_desc = ScrollViewDesc::new(viewport, Vec2::new(640.0, 640.0));
        let v_thumb = scrollbar_thumb_primitive(&view_desc, Vec2::ZERO, false);
        assert_eq!(
            v_thumb.fill_token_or_uv,
            u32::from(Token::SCROLLBAR_THUMB.raw())
        );
        let h_thumb = scrollbar_thumb_primitive(&view_desc, Vec2::ZERO, true);
        assert_eq!(
            h_thumb.fill_token_or_uv,
            u32::from(Token::SCROLLBAR_THUMB.raw())
        );
    }
}
