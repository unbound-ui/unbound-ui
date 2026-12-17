//! 由 guest 生成、host 消费的扁平 POD 视图树描述符。
//!
//! 架构约束禁止深层泛型 typestate 树：guest
//! 通过 C 函数指针为每个节点发出**扁平具体描述符**，host 再将其
//! 转换为 `LayoutNode` 实体。这也正是 LLM 无需臆测 API 即可生成
//! 的结构——接口表面仅有一个结构体和一次调用。
//!
//!
//! 枚举字段有意存储为 `u8`：在 `Pod` 结构体中使用 `#[repr(u8)]` 枚举
//! 会导致 `bytemuck::from_bytes` 对任意 guest 字节流产生未定义行为。
//! 每个读取端都会经过 `from_u8` 归一化函数，将未知判别值（来自新版本
//! ABI 编译的 guest）映射为安全默认值。

use bytemuck::{Pod, Zeroable};

/// 单次构建过程中的稳定节点标识符。
#[repr(transparent)]
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Pod, Zeroable)]
pub struct RawNodeId(pub u32);

impl RawNodeId {
    pub const ROOT: Self = Self(0);

    #[inline]
    #[must_use]
    pub const fn index(self) -> usize {
        self.0 as usize
    }

    #[inline]
    #[must_use]
    pub const fn is_none(self) -> bool {
        self.0 == NO_NODE
    }
}

/// 表示“无节点”的哨兵值。`u32::MAX` 永不为合法 arena 索引。
pub const NO_NODE: u32 = u32::MAX;

#[repr(u8)]
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum DimUnit {
    #[default]
    Auto = 0,
    Px = 1,
    Percent = 2,
    Fr = 3,
}

impl DimUnit {
    #[must_use]
    pub const fn from_u8(v: u8) -> Self {
        match v {
            1 => Self::Px,
            2 => Self::Percent,
            3 => Self::Fr,
            _ => Self::Auto,
        }
    }
}

/// 单个布局维度：`{unit, value}`。
#[repr(C)]
#[derive(Copy, Clone, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct Dim {
    pub unit: u8,
    pub _pad: [u8; 3],
    pub value: f32,
}

impl Dim {
    pub const AUTO: Self = Self {
        unit: DimUnit::Auto as u8,
        _pad: [0; 3],
        value: 0.0,
    };

    #[inline]
    #[must_use]
    pub const fn px(v: f32) -> Self {
        Self {
            unit: DimUnit::Px as u8,
            _pad: [0; 3],
            value: v,
        }
    }

    #[inline]
    #[must_use]
    pub const fn percent(v: f32) -> Self {
        Self {
            unit: DimUnit::Percent as u8,
            _pad: [0; 3],
            value: v,
        }
    }

    #[inline]
    #[must_use]
    pub const fn fr(v: f32) -> Self {
        Self {
            unit: DimUnit::Fr as u8,
            _pad: [0; 3],
            value: v,
        }
    }

    #[inline]
    #[must_use]
    pub const fn kind(self) -> DimUnit {
        DimUnit::from_u8(self.unit)
    }

    /// 若可解析，则基于确定的容器尺寸进行解析。
    #[must_use]
    pub fn resolve(self, basis: Option<f32>) -> Option<f32> {
        match self.kind() {
            DimUnit::Px => Some(self.value),
            DimUnit::Percent => basis.map(|b| b * self.value / 100.0),
            DimUnit::Fr => match basis {
                Some(b) if self.value > 0.0 => Some(b / self.value),
                _ => None,
            },
            DimUnit::Auto => None,
        }
    }
}

/// 左/上/右/下四元组（内边距、外边距、边框、内嵌偏移）。
#[repr(C)]
#[derive(Copy, Clone, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct Edges {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
}

impl Edges {
    pub const ZERO: Self = Self {
        left: 0.0,
        top: 0.0,
        right: 0.0,
        bottom: 0.0,
    };

    #[inline]
    #[must_use]
    pub const fn all(v: f32) -> Self {
        Self {
            left: v,
            top: v,
            right: v,
            bottom: v,
        }
    }

    #[inline]
    #[must_use]
    pub const fn xy(x: f32, y: f32) -> Self {
        Self {
            left: x,
            top: y,
            right: x,
            bottom: y,
        }
    }

    #[inline]
    #[must_use]
    pub const fn trbl(left: f32, top: f32, right: f32, bottom: f32) -> Self {
        Self {
            left,
            top,
            right,
            bottom,
        }
    }

    /// 按“左、上、右、下”（LTRB）显式命名构造四边间距，消除与 CSS `trbl` 顺序混淆的隐患。
    #[inline]
    #[must_use]
    pub const fn ltrb(left: f32, top: f32, right: f32, bottom: f32) -> Self {
        Self {
            left,
            top,
            right,
            bottom,
        }
    }
}

#[repr(u8)]
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum NodeTag {
    #[default]
    Container = 0,
    Text = 1,
    Image = 2,
    /// 承载无限画布的 host 视口叶节点。
    Canvas = 3,
    Scroll = 4,
    /// 逃逸所有祖先裁剪并在覆盖层（overlay）绘制。
    Portal = 5,
    Separator = 6,
}

impl NodeTag {
    #[must_use]
    pub const fn from_u8(v: u8) -> Self {
        match v {
            1 => Self::Text,
            2 => Self::Image,
            3 => Self::Canvas,
            4 => Self::Scroll,
            5 => Self::Portal,
            6 => Self::Separator,
            _ => Self::Container,
        }
    }
}

#[repr(u8)]
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum Display {
    #[default]
    Flex = 0,
    Grid = 1,
    Block = 2,
    None = 3,
}

impl Display {
    #[must_use]
    pub const fn from_u8(v: u8) -> Self {
        match v {
            1 => Self::Grid,
            2 => Self::Block,
            3 => Self::None,
            _ => Self::Flex,
        }
    }
}

#[repr(u8)]
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum FlexDirection {
    #[default]
    Row = 0,
    Column = 1,
    RowReverse = 2,
    ColumnReverse = 3,
}

impl FlexDirection {
    #[must_use]
    pub const fn from_u8(v: u8) -> Self {
        match v {
            1 => Self::Column,
            2 => Self::RowReverse,
            3 => Self::ColumnReverse,
            _ => Self::Row,
        }
    }

    #[must_use]
    pub const fn is_row(self) -> bool {
        matches!(self, Self::Row | Self::RowReverse)
    }
}

#[repr(u8)]
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum Align {
    #[default]
    Stretch = 0,
    FlexStart = 1,
    FlexEnd = 2,
    Center = 3,
    Baseline = 4,
}

impl Align {
    #[must_use]
    pub const fn from_u8(v: u8) -> Self {
        match v {
            1 => Self::FlexStart,
            2 => Self::FlexEnd,
            3 => Self::Center,
            4 => Self::Baseline,
            _ => Self::Stretch,
        }
    }
}

#[repr(u8)]
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum Justify {
    #[default]
    FlexStart = 0,
    FlexEnd = 1,
    Center = 2,
    SpaceBetween = 3,
    SpaceAround = 4,
    SpaceEvenly = 5,
}

impl Justify {
    #[must_use]
    pub const fn from_u8(v: u8) -> Self {
        match v {
            1 => Self::FlexEnd,
            2 => Self::Center,
            3 => Self::SpaceBetween,
            4 => Self::SpaceAround,
            5 => Self::SpaceEvenly,
            _ => Self::FlexStart,
        }
    }
}

#[repr(u8)]
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum Position {
    #[default]
    Relative = 0,
    Absolute = 1,
}

impl Position {
    #[must_use]
    pub const fn from_u8(v: u8) -> Self {
        if v == 1 {
            Self::Absolute
        } else {
            Self::Relative
        }
    }
}

/// 浮层绘制基准深度：只决定 GPU 图元与命中区的层内 `z`。
///
/// **不得**用作事件冒泡边界的判据——冒泡边界由 [`NodeFlags::PORTAL_ROOT`] 显式声明，
/// 否则任何为了绘制层级而提高 `z_index` 的普通容器都会被误判成浮层。
pub const PORTAL_Z_BASE: i32 = 1000;

/// Flow-band foreground Z offset for normal/hover layout-independent outlines (ADR-0084).
/// Strictly above `ImageDesc`/`ExternalTextureDesc` (`z = 690`) so adjacent thumbnails never occlude outset outlines.
pub const OUTLINE_Z_NORMAL: u16 = 692;
/// Flow-band foreground Z offset for elevated/selected/focused outlines (ADR-0084).
pub const OUTLINE_Z_ELEVATED: u16 = 696;
/// Upper bound of the Flow-band outline sub-band, strictly below controls (+700..=720) and scrollbars (+740).
pub const OUTLINE_Z_MAX: u16 = 699;

/// 全框架五段式绘制深度分区（ADR-0060 单一真相源）。
///
/// 将整帧 `u16` 绘制深度硬划分为互不重叠的五个区间，从根源上防止普通常规流控件
/// 遮挡浮层、弹窗或顶层提示：
/// - [`ZBand::Flow`]（`0..=999`）：常规流控件（按钮、图片、地址栏本体、滚动条、标题栏等）；
/// - [`ZBand::WindowOverlay`]（`1_000..=9_999`）：窗口级内容覆盖层（可容纳多层复合界面子层，同时严禁越过弹出浮层边界）；
/// - [`ZBand::Popup`]（`10_000..=49_999`）：锚定下拉菜单、溢出菜单、右键菜单、日期弹板、`Popover` 等；
/// - [`ZBand::Modal`]（`50_000..=59_999`）：模态遮罩、对话框与抽屉；
/// - [`ZBand::TopMost`]（`60_000..=64_999`）：`Tooltip`、`Toast` 与拖拽幽灵代理等顶层非阻塞反馈。
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ZBand {
    /// 常规流层（`0..=999`）。
    Flow,
    /// 窗口内容覆盖层（`1_000..=9_999`）。
    WindowOverlay,
    /// 锚定浮层 / 菜单 / 弹板层（`10_000..=49_999`）。
    Popup,
    /// 模态对话框与抽屉层（`50_000..=59_999`）。
    Modal,
    /// 全局顶层提示与拖拽反馈层（`60_000..=64_999`）。
    TopMost,
}

impl ZBand {
    /// 常规流层允许的最高绘制深度（严格低于 [`PORTAL_Z_BASE`]）。
    pub const FLOW_MAX: u16 = 999;
    /// 窗口内容覆盖层起始深度（与 [`PORTAL_Z_BASE`] 对齐）。
    pub const WINDOW_OVERLAY_BASE: u16 = 1_000;
    /// 窗口内容覆盖层最高深度。
    pub const WINDOW_OVERLAY_MAX: u16 = 9_999;
    /// 锚定浮层 / 菜单层起始深度。
    pub const POPUP_BASE: u16 = 10_000;
    /// 同层嵌套锚定浮层的默认步进。
    pub const POPUP_STRIDE: u16 = 200;
    /// 锚定浮层 / 菜单层最高深度。
    pub const POPUP_MAX: u16 = 49_999;
    /// 模态对话框层起始深度。
    pub const MODAL_BASE: u16 = 50_000;
    /// 嵌套模态层的默认步进。
    pub const MODAL_STRIDE: u16 = 500;
    /// 模态对话框层最高深度。
    pub const MODAL_MAX: u16 = 59_999;
    /// 全局顶层非阻断低子段起始深度（`60_000..=61_999`，供 `Toast`、`HoverPreview` 与拖拽反馈使用）。
    pub const TOP_MOST_BASE: u16 = 60_000;
    /// 全局顶层低子段最高深度（严格低于 [`Self::TOP_MOST_TOOLTIP_BASE`]）。
    pub const TOP_MOST_LOW_MAX: u16 = 61_999;
    /// 全局顶层 `Tooltip` 高子段起始深度（`62_000..=64_899`，严格高于 `Toast` / `HoverPreview`）。
    pub const TOP_MOST_TOOLTIP_BASE: u16 = 62_000;
    /// 顶层提示之间的默认步进。
    pub const TOP_MOST_STRIDE: u16 = 100;
    /// 全局顶层 `Tooltip` 高子段最高深度（为 `INSPECTOR_Z` 预留顶部 100 深度槽位）。
    pub const TOP_MOST_TOOLTIP_MAX: u16 = Self::TOP_MOST_MAX - Self::TOP_MOST_STRIDE;
    /// 全局顶层提示层最高深度。
    pub const TOP_MOST_MAX: u16 = 64_999;

    /// 返回当前分段的起始深度。
    #[must_use]
    pub const fn base(self) -> u16 {
        match self {
            Self::Flow => 0,
            Self::WindowOverlay => Self::WINDOW_OVERLAY_BASE,
            Self::Popup => Self::POPUP_BASE,
            Self::Modal => Self::MODAL_BASE,
            Self::TopMost => Self::TOP_MOST_BASE,
        }
    }

    /// 返回当前分段允许的最高深度（含边界）。
    #[must_use]
    pub const fn max(self) -> u16 {
        match self {
            Self::Flow => Self::FLOW_MAX,
            Self::WindowOverlay => Self::WINDOW_OVERLAY_MAX,
            Self::Popup => Self::POPUP_MAX,
            Self::Modal => Self::MODAL_MAX,
            Self::TopMost => Self::TOP_MOST_MAX,
        }
    }

    /// 返回当前分段内多实例叠放时的推荐步进。
    #[must_use]
    pub const fn stride(self) -> u16 {
        match self {
            Self::Flow => 1,
            Self::WindowOverlay => 50,
            Self::Popup => Self::POPUP_STRIDE,
            Self::Modal => Self::MODAL_STRIDE,
            Self::TopMost => Self::TOP_MOST_STRIDE,
        }
    }

    /// 将任意绘制深度归类到对应的 [`ZBand`]。
    #[must_use]
    pub const fn classify(z: u16) -> Self {
        if z <= Self::FLOW_MAX {
            Self::Flow
        } else if z <= Self::WINDOW_OVERLAY_MAX {
            Self::WindowOverlay
        } else if z <= Self::POPUP_MAX {
            Self::Popup
        } else if z <= Self::MODAL_MAX {
            Self::Modal
        } else {
            Self::TopMost
        }
    }

    /// 深度是否位于普通常规流区间（严格低于 [`PORTAL_Z_BASE`]）。
    #[must_use]
    pub const fn is_flow(z: u16) -> bool {
        z <= Self::FLOW_MAX
    }

    /// 深度是否已抬升至 Portal / 浮层区间（`>= PORTAL_Z_BASE`）。
    #[must_use]
    pub const fn is_portal(z: u16) -> bool {
        z >= Self::WINDOW_OVERLAY_BASE
    }
}

bitflags_like! {
    /// 节点标志位。保留为 `u32` 以维持 POD 特性并降低跨 C-ABI 边界传输开销。
    ///
    pub struct NodeFlags: u32 {
        const CLIP              = 1 << 0;
        const SCROLL_X          = 1 << 1;
        const SCROLL_Y          = 1 << 2;
        const INTERACTIVE       = 1 << 3;
        const FOCUSABLE         = 1 << 4;
        const HIDDEN            = 1 << 5;
        const TEXT_ELLIPSIS     = 1 << 6;
        const WRAP              = 1 << 7;
        const ANIMATED          = 1 << 8;
        /// 永久跳过像素对齐（例如光标覆盖层）。
        const SUBPIXEL          = 1 << 9;
        /// 即使启发式规则未触发，也强制设为 `RelayoutBoundary`。
        const RELAYOUT_BOUNDARY = 1 << 10;
        const MEASURE_TEXT      = 1 << 11;
        const DRAG_HANDLE       = 1 << 12;
        /// 内容由引擎的虚拟化容器提供。
        const VIRTUALIZED       = 1 << 13;
        /// 浮层根：离散事件冒泡到该节点即截断，绝不渗透到背景页面。
        ///
        /// 事件边界与绘制 `z_index` 完全解耦；高 `z_index` 只影响绘制顺序与命中层，
        /// 不再隐含「浮层」语义。
        const PORTAL_ROOT       = 1 << 14;
        /// `RawNodeDesc::fill` 携带小端打包的直接 sRGB RGBA8 颜色，而非主题令牌。
        const FILL_RGBA         = 1 << 15;
        /// `RawNodeDesc::border_color` 携带小端打包的直接 sRGB RGBA8 颜色，而非主题令牌。
        const BORDER_RGBA       = 1 << 16;
        /// 显式声明该容器允许指针事件穿透（opt-out）：即使具备可见背景表面也不自动注册命中拦截。
        const POINTER_THROUGH   = 1 << 17;
        /// 轻量级指针事件冒泡边界：指针按下/抬起/点击/双击与右键事件沿逻辑父链上浮到此即截断，
        /// 不会阻断同层内祖先 `ScrollView` / `VirtualList` 的滚轮路由。
        const STOP_POINTER_BUBBLE = 1 << 18;
        /// 轻量级滚轮事件冒泡边界：滚轮滚动与 `AppEvent::Wheel` 沿逻辑父链上浮到此即截断，
        /// 防止悬浮工具条或浮层内的滚轮穿透到底层舞台或外层滚动区。
        const STOP_WHEEL_BUBBLE   = 1 << 19;
        /// `RawNodeDesc::outline_color` carries a little-endian packed direct sRGB RGBA8 color instead of a theme token.
        const OUTLINE_RGBA        = 1 << 20;
        /// 声明式祖先悬停冒泡接收标志：当指针悬停于同层同 ZBand 内位于本节点上方的子控件时，
        /// 输入路由器将本节点同步纳入祖先悬停集合，使其保持父容器悬停高亮（如可点击设置卡片与折叠卡片头）；
        /// 若指针被更高 `layer`、更高 `ZBand` 或显式遮挡屏障拦截，则严格阻断，绝不穿透。
        const RECEIVE_ANCESTOR_HOVER = 1 << 21;
    }
}

/// 将 RGBA8 四字节按小端打包为 `u32`（与 GPU 侧 `unpackUnorm4x8` 字节序一致）。
#[inline]
#[must_use]
pub const fn pack_rgba8(rgba: [u8; 4]) -> u32 {
    (rgba[0] as u32) | ((rgba[1] as u32) << 8) | ((rgba[2] as u32) << 16) | ((rgba[3] as u32) << 24)
}

/// 将小端打包的 `u32` 解包回 RGBA8 四字节数组。
#[inline]
#[must_use]
pub const fn unpack_rgba8(packed: u32) -> [u8; 4] {
    [
        (packed & 0xFF) as u8,
        ((packed >> 8) & 0xFF) as u8,
        ((packed >> 16) & 0xFF) as u8,
        ((packed >> 24) & 0xFF) as u8,
    ]
}

/// 节点表面颜色规格：支持语义主题令牌或直接 sRGB RGBA8 颜色共存。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum FillColor {
    /// 主题 LUT 语义令牌索引（`0` 表示透明无填充）。
    Token(u16),
    /// 直接 sRGB RGBA8 颜色值 `[r, g, b, a]`。
    Rgba([u8; 4]),
}

impl Default for FillColor {
    fn default() -> Self {
        Self::NONE
    }
}

impl FillColor {
    /// 透明无颜色常量（等价于 `Token(0)`）。
    pub const NONE: Self = Self::Token(0);

    /// 以 RGBA8 分量构造直接颜色。
    #[inline]
    #[must_use]
    pub const fn from_rgba(r: u8, g: u8, b: u8, a: u8) -> Self {
        Self::Rgba([r, g, b, a])
    }

    /// 以不透明 RGB8 分量构造直接颜色（`a = 255`）。
    #[inline]
    #[must_use]
    pub const fn from_rgb(r: u8, g: u8, b: u8) -> Self {
        Self::Rgba([r, g, b, 255])
    }

    /// 颜色是否具有可见绘制贡献（非零令牌或非零 Alpha 的 RGBA8）。
    #[inline]
    #[must_use]
    pub const fn is_visible(self) -> bool {
        match self {
            Self::Token(tok) => tok != 0,
            Self::Rgba([_, _, _, a]) => a != 0,
        }
    }

    /// 是否为直接 RGBA8 颜色变体。
    #[inline]
    #[must_use]
    pub const fn is_rgba(self) -> bool {
        matches!(self, Self::Rgba(_))
    }

    /// 若为主题令牌则返回其原始 `u16` 索引。
    #[inline]
    #[must_use]
    pub const fn as_token(self) -> Option<u16> {
        match self {
            Self::Token(tok) => Some(tok),
            Self::Rgba(_) => None,
        }
    }

    /// 若为直接 RGBA8 颜色则返回 `[r, g, b, a]`。
    #[inline]
    #[must_use]
    pub const fn as_rgba(self) -> Option<[u8; 4]> {
        match self {
            Self::Rgba(rgba) => Some(rgba),
            Self::Token(_) => None,
        }
    }
}

/// 单个显式网格轨道：与盒维度采用相同的 `Dim` 编码，因此
/// `px`、`%`、`fr` 和 `auto` 在 flex 与 grid 间行为一致。
#[repr(C)]
#[derive(Copy, Clone, Debug, PartialEq, Pod, Zeroable)]
pub struct GridTrack {
    pub unit: u8,
    pub _pad: [u8; 3],
    pub value: f32,
}

impl GridTrack {
    #[must_use]
    pub fn from_dim(dim: Dim) -> Self {
        Self {
            unit: dim.unit,
            _pad: [0; 3],
            value: dim.value,
        }
    }

    #[must_use]
    pub fn unit(&self) -> DimUnit {
        DimUnit::from_u8(self.unit)
    }
}

/// 节点声明的悬停光标形态（存放在 [`RawNodeDesc::cursor_icon`] 中）。
///
/// `0`（[`Self::Inherit`]）表示未声明自定义光标，命中测试时沿用节点或控件的默认行为。
#[repr(u8)]
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum NodeCursorIcon {
    /// 未声明，沿用运行时或控件默认光标。
    #[default]
    Inherit = 0,
    /// 系统默认箭头光标。
    Default = 1,
    /// 手型可点击光标。
    Pointer = 2,
    /// 文本输入工字光标。
    Text = 3,
    /// 张开手掌（可平移/抓取）。
    Grab = 4,
    /// 握紧手掌（正在平移/拖拽）。
    Grabbing = 5,
    /// 十字准星。
    Crosshair = 6,
    /// 四向移动光标。
    Move = 7,
    /// 垂直双向调整光标（`NsResize`）。
    NsResize = 8,
    /// 水平双向调整光标（`EwResize`）。
    EwResize = 9,
    /// 主对角线双向调整光标（`NwseResize`）。
    NwseResize = 10,
    /// 副对角线双向调整光标（`NeswResize`）。
    NeswResize = 11,
    /// 禁止操作光标。
    NotAllowed = 12,
    /// 隐藏光标（沉浸式视口空闲自动隐藏使用）。
    Hidden = 13,
}

impl NodeCursorIcon {
    /// 将原始字节安全归一化为 [`NodeCursorIcon`]；未知字节回退至 [`Self::Inherit`]。
    #[inline]
    #[must_use]
    pub const fn from_u8(v: u8) -> Self {
        match v {
            1 => Self::Default,
            2 => Self::Pointer,
            3 => Self::Text,
            4 => Self::Grab,
            5 => Self::Grabbing,
            6 => Self::Crosshair,
            7 => Self::Move,
            8 => Self::NsResize,
            9 => Self::EwResize,
            10 => Self::NwseResize,
            11 => Self::NeswResize,
            12 => Self::NotAllowed,
            13 => Self::Hidden,
            _ => Self::Inherit,
        }
    }

    /// 节点是否显式声明了悬停光标（非 [`Self::Inherit`]）。
    #[inline]
    #[must_use]
    pub const fn is_declared(self) -> bool {
        !matches!(self, Self::Inherit)
    }
}

/// 扁平 POD 节点描述符。
///
/// 字段顺序按访问频率分组：几何字段最前（每次布局都会读取），
/// 其次是绘制字段（仅脏绘制时读取），最后是标识字段。
#[repr(C)]
#[derive(Copy, Clone, Debug, PartialEq, Pod, Zeroable)]
pub struct RawNodeDesc {
    // ---- 几何 / 布局（高频热路径） ----
    pub width: Dim,
    pub height: Dim,
    pub min_width: Dim,
    pub min_height: Dim,
    pub max_width: Dim,
    pub max_height: Dim,
    pub padding: Edges,
    pub margin: Edges,
    pub inset: Edges,
    pub gap_row: f32,
    pub gap_column: f32,
    pub flex_grow: f32,
    pub flex_shrink: f32,
    pub flex_basis: Dim,
    pub aspect_ratio: f32,

    // ---- 绘制 ----
    pub fill: u32,
    pub border_color: u32,
    pub text_color: u32,
    pub shadow_color: u32,
    pub radius: [f32; 4],
    pub border_width: f32,
    pub shadow_blur: f32,
    pub shadow_offset: [f32; 2],
    pub opacity: f32,
    pub transform: [f32; 6],
    pub font_size: f32,
    pub line_height: f32,
    pub z_index: i32,
    /// Layout-independent outset outline color (theme token or packed RGBA8 when `NodeFlags::OUTLINE_RGBA` is set).
    pub outline_color: u32,
    /// Layout-independent outset outline stroke width in logical pixels (`0.0` disables outline).
    pub outline_width: f32,
    /// Gap between the node outer edge and the outline inner edge in logical pixels (`0.0` = flush outset).
    pub outline_offset: f32,
    /// Flow-band foreground Z elevation offset (`0` = normal `+692`, `> 0` = elevated `+696`, clamped `< 700`).
    pub outline_z_offset: u16,
    /// Explicit zero-initialized padding preserving `bytemuck::Pod` alignment.
    pub _outline_pad: u16,

    // ---- 标识 / 行为 ----
    pub tag: u8,
    pub display: u8,
    pub direction: u8,
    pub align_items: u8,
    pub align_self: u8,
    pub justify: u8,
    pub position: u8,
    /// 可选节点级悬停光标图标（[`NodeCursorIcon`] 编码，`0` 表示未声明并沿用默认行为）。
    pub cursor_icon: u8,
    pub flags: u32,
    /// 跨重建的稳定键——用于 diff 与记忆化（memoization）的句柄。
    pub key: u64,
    /// 不透明的按 tag 负载（虚拟列表项索引、图集槽位等）。
    pub payload: u64,

    // ---- 网格 ----
    /// 显式列轨道尺寸（仅前 `grid_col_count` 项生效）。
    pub grid_cols: [Dim; 8],
    /// 显式行轨道尺寸（仅前 `grid_row_count` 项生效）。
    pub grid_rows: [Dim; 8],
    pub grid_col_count: u8,
    pub grid_row_count: u8,
    pub grid_col_span: u8,
    pub grid_row_span: u8,
    /// 从 1 开始的网格线索引，`0` 表示自动放置。
    pub grid_col_start: i16,
    /// 从 1 开始的网格线索引，`0` 表示自动放置。
    pub grid_row_start: i16,
}

impl Default for RawNodeDesc {
    fn default() -> Self {
        Self {
            width: Dim::AUTO,
            height: Dim::AUTO,
            min_width: Dim::AUTO,
            min_height: Dim::AUTO,
            max_width: Dim::AUTO,
            max_height: Dim::AUTO,
            padding: Edges::ZERO,
            margin: Edges::ZERO,
            inset: Edges::ZERO,
            gap_row: 0.0,
            gap_column: 0.0,
            flex_grow: 0.0,
            flex_shrink: 1.0,
            flex_basis: Dim::AUTO,
            aspect_ratio: 0.0,
            fill: 0,
            border_color: 0,
            text_color: 0,
            shadow_color: 0,
            radius: [0.0; 4],
            border_width: 0.0,
            shadow_blur: 0.0,
            shadow_offset: [0.0; 2],
            opacity: 1.0,
            transform: [1.0, 0.0, 0.0, 1.0, 0.0, 0.0],
            font_size: 14.0,
            line_height: 0.0,
            z_index: 0,
            outline_color: 0,
            outline_width: 0.0,
            outline_offset: 0.0,
            outline_z_offset: 0,
            _outline_pad: 0,
            tag: NodeTag::Container as u8,
            display: Display::Flex as u8,
            direction: FlexDirection::Column as u8,
            align_items: Align::Stretch as u8,
            align_self: Align::Stretch as u8,
            justify: Justify::FlexStart as u8,
            position: Position::Relative as u8,
            cursor_icon: NodeCursorIcon::Inherit as u8,
            flags: 0,
            key: 0,
            payload: 0,
            grid_cols: [Dim::AUTO; 8],
            grid_rows: [Dim::AUTO; 8],
            grid_col_count: 0,
            grid_row_count: 0,
            grid_col_start: 0,
            grid_col_span: 0,
            grid_row_start: 0,
            grid_row_span: 0,
        }
    }
}

impl RawNodeDesc {
    /// 无装饰的纵向流式容器。
    #[must_use]
    pub fn container() -> Self {
        Self::default()
    }

    /// 文本节点（内容通过 host 上下文单独附加）。
    #[must_use]
    pub fn text() -> Self {
        Self::default().tag(NodeTag::Text)
    }

    /// 逻辑像素表示的固定尺寸。
    #[must_use]
    pub fn size(mut self, w: f32, h: f32) -> Self {
        self.width = Dim::px(w);
        self.height = Dim::px(h);
        self
    }

    #[must_use]
    pub fn width(mut self, d: Dim) -> Self {
        self.width = d;
        self
    }

    #[must_use]
    pub fn height(mut self, d: Dim) -> Self {
        self.height = d;
        self
    }

    /// 声明最多 8 条显式列轨道。
    ///
    /// 超出的轨道会被丢弃：描述符为固定大小的 POD 结构体。
    #[must_use]
    pub fn grid_columns(mut self, tracks: &[Dim]) -> Self {
        let count = tracks.len().min(self.grid_cols.len());
        self.grid_cols[..count].copy_from_slice(&tracks[..count]);
        self.grid_col_count = u8::try_from(count).unwrap_or(u8::MAX);
        self
    }

    /// 声明最多 8 条显式行轨道。
    #[must_use]
    pub fn grid_rows(mut self, tracks: &[Dim]) -> Self {
        let count = tracks.len().min(self.grid_rows.len());
        self.grid_rows[..count].copy_from_slice(&tracks[..count]);
        self.grid_row_count = u8::try_from(count).unwrap_or(u8::MAX);
        self
    }

    /// 将此项放置在从 1 开始的网格线与跨度上（`0`/`0` = 自动）。
    #[must_use]
    pub fn grid_area(mut self, col: i16, col_span: u8, row: i16, row_span: u8) -> Self {
        self.grid_col_start = col;
        self.grid_col_span = col_span;
        self.grid_row_start = row;
        self.grid_row_span = row_span;
        self
    }

    #[must_use]
    pub fn fill_token(mut self, token: u32) -> Self {
        self.fill = token;
        self.flags &= !NodeFlags::FILL_RGBA.bits();
        self
    }

    #[must_use]
    pub fn text_token(mut self, token: u32) -> Self {
        self.text_color = token;
        self
    }

    /// 设置背景填充颜色令牌（兼容 `Token::raw()` 的 u16 与裸 u32 值）。
    #[must_use]
    pub fn fill(mut self, token: impl Into<u32>) -> Self {
        self.fill = token.into();
        self.flags &= !NodeFlags::FILL_RGBA.bits();
        self
    }

    /// 直接设置任意 sRGB RGBA8 背景填充颜色（与主题令牌共存）。
    #[must_use]
    pub fn fill_rgba(mut self, rgba: [u8; 4]) -> Self {
        self.fill = pack_rgba8(rgba);
        self.flags |= NodeFlags::FILL_RGBA.bits();
        self
    }

    /// 使用 [`FillColor`] 设置背景填充颜色。
    #[must_use]
    pub fn fill_color(self, color: FillColor) -> Self {
        match color {
            FillColor::Token(tok) => self.fill_token(u32::from(tok)),
            FillColor::Rgba(rgba) => self.fill_rgba(rgba),
        }
    }

    /// 解析当前节点的背景填充颜色规格（自动区分主题令牌与直接 RGBA8）。
    #[must_use]
    pub const fn resolved_fill_color(&self) -> FillColor {
        if (self.flags & NodeFlags::FILL_RGBA.bits()) != 0 {
            FillColor::Rgba(unpack_rgba8(self.fill))
        } else {
            let tok = if self.fill > u16::MAX as u32 {
                u16::MAX
            } else {
                self.fill as u16
            };
            FillColor::Token(tok)
        }
    }

    /// 设置弹性增长系数。
    #[must_use]
    pub fn flex_grow(mut self, grow: f32) -> Self {
        self.flex_grow = grow;
        self
    }

    /// 设置内嵌偏移（绝对定位浮层的边距）。
    #[must_use]
    pub fn inset(mut self, i: Edges) -> Self {
        self.inset = i;
        self
    }

    #[must_use]
    pub fn border(mut self, color: impl Into<u32>, width: f32) -> Self {
        self.border_color = color.into();
        self.border_width = width;
        self.flags &= !NodeFlags::BORDER_RGBA.bits();
        self
    }

    /// 直接设置任意 sRGB RGBA8 边框颜色与线宽。
    #[must_use]
    pub fn border_rgba(mut self, rgba: [u8; 4], width: f32) -> Self {
        self.border_color = pack_rgba8(rgba);
        self.border_width = width;
        self.flags |= NodeFlags::BORDER_RGBA.bits();
        self
    }

    /// 使用 [`FillColor`] 设置边框颜色与线宽。
    #[must_use]
    pub fn border_color_value(self, color: FillColor, width: f32) -> Self {
        match color {
            FillColor::Token(tok) => self.border(u32::from(tok), width),
            FillColor::Rgba(rgba) => self.border_rgba(rgba, width),
        }
    }

    /// 解析当前节点的边框颜色规格（自动区分主题令牌与直接 RGBA8）。
    #[must_use]
    pub const fn resolved_border_color(&self) -> FillColor {
        if (self.flags & NodeFlags::BORDER_RGBA.bits()) != 0 {
            FillColor::Rgba(unpack_rgba8(self.border_color))
        } else {
            let tok = if self.border_color > u16::MAX as u32 {
                u16::MAX
            } else {
                self.border_color as u16
            };
            FillColor::Token(tok)
        }
    }

    /// Sets a layout-independent outset outline using a theme token and logical stroke width.
    #[must_use]
    pub fn outline(mut self, color: impl Into<u32>, width: f32) -> Self {
        self.outline_color = color.into();
        self.outline_width = width;
        self.flags &= !NodeFlags::OUTLINE_RGBA.bits();
        self
    }

    /// Sets a layout-independent outset outline using a direct sRGB RGBA8 color and logical stroke width.
    #[must_use]
    pub fn outline_rgba(mut self, rgba: [u8; 4], width: f32) -> Self {
        self.outline_color = pack_rgba8(rgba);
        self.outline_width = width;
        self.flags |= NodeFlags::OUTLINE_RGBA.bits();
        self
    }

    /// Sets a layout-independent outset outline using [`FillColor`] and logical stroke width.
    #[must_use]
    pub fn outline_color_value(self, color: FillColor, width: f32) -> Self {
        match color {
            FillColor::Token(tok) => self.outline(u32::from(tok), width),
            FillColor::Rgba(rgba) => self.outline_rgba(rgba, width),
        }
    }

    /// Sets the gap between the node outer edge and the outline inner edge in logical pixels.
    #[must_use]
    pub fn outline_offset(mut self, offset: f32) -> Self {
        self.outline_offset = offset;
        self
    }

    /// Marks the outline as elevated (selected/focused `+696`) or normal (default/hover `+692`).
    #[must_use]
    pub fn outline_elevated(mut self, elevated: bool) -> Self {
        self.outline_z_offset = if elevated {
            OUTLINE_Z_ELEVATED - OUTLINE_Z_NORMAL
        } else {
            0
        };
        self
    }

    /// Resolves the outline color specification (distinguishing theme tokens from direct RGBA8).
    #[must_use]
    pub const fn resolved_outline_color(&self) -> FillColor {
        if (self.flags & NodeFlags::OUTLINE_RGBA.bits()) != 0 {
            FillColor::Rgba(unpack_rgba8(self.outline_color))
        } else {
            let tok = if self.outline_color > u16::MAX as u32 {
                u16::MAX
            } else {
                self.outline_color as u16
            };
            FillColor::Token(tok)
        }
    }

    /// Resolves the Flow-band foreground Z offset (`692` normal, `696` elevated, clamped `<= 699`).
    #[inline]
    #[must_use]
    pub const fn resolved_outline_z_offset(&self) -> u16 {
        let base = if self.outline_z_offset == 0 {
            OUTLINE_Z_NORMAL
        } else if self.outline_z_offset >= OUTLINE_Z_NORMAL {
            self.outline_z_offset
        } else {
            let min_elevated_delta = OUTLINE_Z_ELEVATED - OUTLINE_Z_NORMAL;
            let delta = if self.outline_z_offset < min_elevated_delta {
                min_elevated_delta
            } else {
                self.outline_z_offset
            };
            OUTLINE_Z_NORMAL.saturating_add(delta)
        };
        if base > OUTLINE_Z_MAX {
            OUTLINE_Z_MAX
        } else {
            base
        }
    }

    /// 设置绘制层级（>= [`PORTAL_Z_BASE`] 时按 Portal 层抬升表面与命中区域深度）。
    ///
    /// 仅影响绘制/拾取，**不**声明事件边界；浮层根另用 [`Self::portal_root`] 标记。
    #[must_use]
    pub fn z_index(mut self, z: i32) -> Self {
        self.z_index = z;
        self
    }

    /// 声明该节点为浮层根（事件冒泡边界）。
    ///
    /// 离散指针、滚轮与键盘事件沿逻辑父链上浮到此处即停止，不透传到背景页面。
    /// 绘制深度仍由 [`Self::z_index`] 控制，两者互不耦合。
    #[must_use]
    pub fn portal_root(mut self) -> Self {
        self.flags |= NodeFlags::PORTAL_ROOT.bits();
        self
    }

    /// 显式允许指针事件穿透该容器（opt-out），关闭可见表面容器的默认命中拦截。
    #[must_use]
    pub fn pointer_through(mut self) -> Self {
        self.flags |= NodeFlags::POINTER_THROUGH.bits();
        self
    }

    /// 声明轻量级指针事件冒泡边界（用于列表项、卡片、悬浮按钮槽等）。
    ///
    /// 指针按下/抬起/点击/双击与右键事件上浮到此节点即截断，不再向底层祖先冒泡；
    /// 滚轮事件仍可正常路由到同层内的父级 `ScrollView` / `VirtualList`。
    #[must_use]
    pub fn stop_pointer_bubble(mut self) -> Self {
        self.flags |= NodeFlags::STOP_POINTER_BUBBLE.bits();
        self
    }

    /// 声明轻量级滚轮事件冒泡边界（用于悬浮工具条、抽屉、浮岛等）。
    ///
    /// 滚轮路由与 `AppEvent::Wheel` 冒泡上浮到此节点即截断，不再穿透至外层滚动区或底层舞台。
    #[must_use]
    pub fn stop_wheel_bubble(mut self) -> Self {
        self.flags |= NodeFlags::STOP_WHEEL_BUBBLE.bits();
        self
    }

    /// 声明该容器接收来自同层同 ZBand 子控件的祖先悬停冒泡（opt-in）。
    ///
    /// 适用于整卡可点击设置卡片与可折叠卡片头，使指针悬停在内部子控件上时父卡片仍保持悬停高亮；
    /// 不会影响点击事件归属，且严格受高层浮层/弹窗/遮罩隔离。
    #[must_use]
    pub fn receive_ancestor_hover(mut self) -> Self {
        self.flags |= NodeFlags::RECEIVE_ANCESTOR_HOVER.bits();
        self
    }

    #[must_use]
    pub fn radius(mut self, r: f32) -> Self {
        self.radius = [r; 4];
        self
    }

    /// 分别设置四角独立圆角半径 `[左上, 右上, 右下, 左下]`。
    #[must_use]
    pub fn radii(mut self, radii: [f32; 4]) -> Self {
        self.radius = radii;
        self
    }

    #[must_use]
    pub fn padding(mut self, p: Edges) -> Self {
        self.padding = p;
        self
    }

    #[must_use]
    pub fn margin(mut self, m: Edges) -> Self {
        self.margin = m;
        self
    }

    #[must_use]
    pub fn gap(mut self, g: f32) -> Self {
        self.gap_row = g;
        self.gap_column = g;
        self
    }

    #[must_use]
    pub fn row(mut self) -> Self {
        self.direction = FlexDirection::Row as u8;
        self
    }

    #[must_use]
    pub fn column(mut self) -> Self {
        self.direction = FlexDirection::Column as u8;
        self
    }

    #[must_use]
    pub fn tag(mut self, tag: NodeTag) -> Self {
        self.tag = tag as u8;
        self
    }

    #[must_use]
    pub fn display(mut self, d: Display) -> Self {
        self.display = d as u8;
        self
    }

    #[must_use]
    pub fn align(mut self, a: Align) -> Self {
        self.align_items = a as u8;
        self
    }

    #[must_use]
    pub fn justify(mut self, j: Justify) -> Self {
        self.justify = j as u8;
        self
    }

    #[must_use]
    pub fn absolute(mut self) -> Self {
        self.position = Position::Absolute as u8;
        self
    }

    /// 把绝对定位节点钉在父容器内的 `(x, y)` 处并给定尺寸。
    ///
    /// 这是浮层、右键菜单与下拉列表共用的定位写法：`inset` 只设置左上偏移，
    /// 右/下留空，因此尺寸完全由 `width` / `height` 决定，不会被父容器拉伸。
    #[must_use]
    pub fn bounds(mut self, x: f32, y: f32, width: f32, height: f32) -> Self {
        self.width = Dim::px(width);
        self.height = Dim::px(height);
        self.inset = Edges::trbl(x, y, 0.0, 0.0);
        self
    }

    /// 设置投影模糊半径（`0.0` 表示不绘制投影）。
    #[must_use]
    pub fn shadow_blur(mut self, blur: f32) -> Self {
        self.shadow_blur = blur;
        self
    }

    #[must_use]
    pub fn key(mut self, key: u64) -> Self {
        self.key = key;
        self
    }

    #[must_use]
    pub fn payload(mut self, payload: u64) -> Self {
        self.payload = payload;
        self
    }

    #[must_use]
    pub fn flags(mut self, flags: NodeFlags) -> Self {
        self.flags |= flags.bits();
        self
    }

    #[must_use]
    pub fn opacity(mut self, o: f32) -> Self {
        self.opacity = o;
        self
    }

    #[must_use]
    pub fn shadow(mut self, color: u32, blur: f32, dy: f32) -> Self {
        self.shadow_color = color;
        self.shadow_blur = blur;
        self.shadow_offset = [0.0, dy];
        self
    }

    #[must_use]
    pub fn transform(mut self, m: [f32; 6]) -> Self {
        self.transform = m;
        self
    }

    /// 声明节点悬停时应呈现的光标形态（默认 [`NodeCursorIcon::Inherit`] 表示沿用默认行为）。
    #[must_use]
    pub fn cursor_icon(mut self, icon: NodeCursorIcon) -> Self {
        self.cursor_icon = icon as u8;
        self
    }

    /// 解析节点声明的悬停光标形态（未知字节安全归一化为 [`NodeCursorIcon::Inherit`]）。
    #[inline]
    #[must_use]
    pub const fn resolved_cursor_icon(&self) -> NodeCursorIcon {
        NodeCursorIcon::from_u8(self.cursor_icon)
    }

    #[inline]
    #[must_use]
    pub const fn kind(&self) -> NodeTag {
        NodeTag::from_u8(self.tag)
    }

    #[inline]
    #[must_use]
    pub const fn display_kind(&self) -> Display {
        Display::from_u8(self.display)
    }

    #[inline]
    #[must_use]
    pub const fn direction_kind(&self) -> FlexDirection {
        FlexDirection::from_u8(self.direction)
    }

    #[inline]
    #[must_use]
    pub const fn justify_kind(&self) -> Justify {
        Justify::from_u8(self.justify)
    }

    #[inline]
    #[must_use]
    pub const fn align_items_kind(&self) -> Align {
        Align::from_u8(self.align_items)
    }

    #[inline]
    #[must_use]
    pub const fn align_self_kind(&self) -> Align {
        Align::from_u8(self.align_self)
    }

    #[inline]
    #[must_use]
    pub const fn position_kind(&self) -> Position {
        Position::from_u8(self.position)
    }

    #[inline]
    #[must_use]
    pub fn has(&self, flag: NodeFlags) -> bool {
        self.flags & flag.bits() != 0
    }

    #[inline]
    #[must_use]
    pub fn is_clipping(&self) -> bool {
        self.has(NodeFlags::CLIP)
    }

    #[inline]
    #[must_use]
    pub fn is_interactive(&self) -> bool {
        self.has(NodeFlags::INTERACTIVE)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn descriptor_is_pod_and_8_byte_aligned() {
        let size = core::mem::size_of::<RawNodeDesc>();
        assert_eq!(size % 8, 0, "size {size} must stay 8-byte aligned");
        assert!(
            size <= 512,
            "descriptor grew to {size} bytes; grid tracks live inline"
        );
    }

    #[test]
    fn unknown_enum_bytes_never_break_the_host() {
        assert_eq!(NodeTag::from_u8(200), NodeTag::Container);
        assert_eq!(Display::from_u8(9), Display::Flex);
        assert_eq!(Align::from_u8(77), Align::Stretch);
        assert_eq!(Justify::from_u8(42), Justify::FlexStart);
        assert_eq!(DimUnit::from_u8(9), DimUnit::Auto);
        assert_eq!(Position::from_u8(3), Position::Relative);
        assert_eq!(FlexDirection::from_u8(9), FlexDirection::Row);
    }

    #[test]
    fn dim_resolution() {
        assert_eq!(Dim::px(12.0).resolve(Some(100.0)), Some(12.0));
        assert_eq!(Dim::percent(50.0).resolve(Some(200.0)), Some(100.0));
        assert_eq!(Dim::percent(50.0).resolve(None), None);
        assert_eq!(Dim::AUTO.resolve(Some(10.0)), None);
        assert_eq!(Dim::fr(2.0).resolve(Some(100.0)), Some(50.0));
        assert_eq!(Dim::px(1.0).kind(), DimUnit::Px);
    }

    #[test]
    fn flags_round_trip_through_bits() {
        let f = NodeFlags::CLIP | NodeFlags::SCROLL_Y;
        assert!(f.contains(NodeFlags::CLIP));
        assert!(!f.contains(NodeFlags::SCROLL_X));
        assert_eq!(NodeFlags::from_bits_truncate(f.bits()), f);
        let mut g = NodeFlags::EMPTY;
        g.insert(NodeFlags::INTERACTIVE);
        assert!(g.intersects(NodeFlags::INTERACTIVE));
        g.remove(NodeFlags::INTERACTIVE);
        assert!(g.is_empty());
    }

    #[test]
    fn builder_sets_typed_fields() {
        let d = RawNodeDesc::container()
            .size(120.0, 40.0)
            .row()
            .gap(8.0)
            .radius(6.0)
            .tag(NodeTag::Text)
            .flags(NodeFlags::CLIP | NodeFlags::INTERACTIVE);
        assert_eq!(d.kind(), NodeTag::Text);
        assert!(d.direction_kind().is_row());
        assert!(d.is_clipping());
        assert!(d.is_interactive());
        assert_eq!(d.width.resolve(None), Some(120.0));
        assert_eq!(d.radius, [6.0; 4]);
    }

    #[test]
    fn default_transform_is_identity_and_opaque() {
        let d = RawNodeDesc::default();
        assert_eq!(d.transform, [1.0, 0.0, 0.0, 1.0, 0.0, 0.0]);
        assert_eq!(d.opacity, 1.0);
        assert_eq!(d.position_kind(), Position::Relative);
        assert!(!d.is_clipping());
    }

    #[test]
    fn edges_ltrb_constructs_explicit_left_top_right_bottom() {
        let e = Edges::ltrb(1.0, 2.0, 3.0, 4.0);
        assert_eq!(e.left, 1.0);
        assert_eq!(e.top, 2.0);
        assert_eq!(e.right, 3.0);
        assert_eq!(e.bottom, 4.0);
    }

    #[test]
    fn pack_and_unpack_rgba8_round_trips_little_endian() {
        let rgba = [0x12, 0x34, 0x56, 0x78];
        let packed = pack_rgba8(rgba);
        assert_eq!(packed, 0x7856_3412);
        assert_eq!(unpack_rgba8(packed), rgba);
    }

    #[test]
    fn fill_rgba_and_border_rgba_coexist_with_tokens_without_growing_desc() {
        let size = core::mem::size_of::<RawNodeDesc>();
        assert_eq!(size % 8, 0);
        assert!(size <= 512);

        let rgba_node = RawNodeDesc::container()
            .fill_rgba([16, 32, 48, 200])
            .border_rgba([255, 128, 0, 255], 2.0)
            .radii([0.0, 4.0, 8.0, 12.0]);
        assert!(rgba_node.has(NodeFlags::FILL_RGBA));
        assert!(rgba_node.has(NodeFlags::BORDER_RGBA));
        assert_eq!(
            rgba_node.resolved_fill_color(),
            FillColor::Rgba([16, 32, 48, 200])
        );
        assert_eq!(
            rgba_node.resolved_border_color(),
            FillColor::Rgba([255, 128, 0, 255])
        );
        assert_eq!(rgba_node.radius, [0.0, 4.0, 8.0, 12.0]);

        // 切回主题令牌时自动清除直接 RGBA 标志。
        let token_node = rgba_node.fill(42u32).border(7u32, 1.0);
        assert!(!token_node.has(NodeFlags::FILL_RGBA));
        assert!(!token_node.has(NodeFlags::BORDER_RGBA));
        assert_eq!(token_node.resolved_fill_color(), FillColor::Token(42));
        assert_eq!(token_node.resolved_border_color(), FillColor::Token(7));

        // 透明色判定。
        assert!(!FillColor::NONE.is_visible());
        assert!(!FillColor::from_rgba(255, 255, 255, 0).is_visible());
        assert!(FillColor::from_rgba(0, 0, 0, 1).is_visible());
        assert!(FillColor::Token(1).is_visible());
    }

    #[test]
    fn node_cursor_icon_round_trips_without_growing_desc() {
        let size = core::mem::size_of::<RawNodeDesc>();
        assert_eq!(size % 8, 0);
        assert!(size <= 512);

        let default_node = RawNodeDesc::default();
        assert_eq!(default_node.cursor_icon, 0);
        assert_eq!(default_node.resolved_cursor_icon(), NodeCursorIcon::Inherit);
        assert!(!default_node.resolved_cursor_icon().is_declared());

        let resize_node = RawNodeDesc::container().cursor_icon(NodeCursorIcon::EwResize);
        assert_eq!(resize_node.resolved_cursor_icon(), NodeCursorIcon::EwResize);
        assert!(resize_node.resolved_cursor_icon().is_declared());

        // 未知字节安全归一化为 Inherit。
        let unknown = RawNodeDesc {
            cursor_icon: 250,
            ..RawNodeDesc::default()
        };
        assert_eq!(unknown.resolved_cursor_icon(), NodeCursorIcon::Inherit);
    }

    #[test]
    fn pointer_through_and_stop_pointer_bubble_builders_set_expected_flags() {
        let through = RawNodeDesc::container().pointer_through();
        assert!(through.has(NodeFlags::POINTER_THROUGH));
        assert!(!through.has(NodeFlags::STOP_POINTER_BUBBLE));

        let barrier = RawNodeDesc::container().stop_pointer_bubble();
        assert!(barrier.has(NodeFlags::STOP_POINTER_BUBBLE));
        assert!(!barrier.has(NodeFlags::POINTER_THROUGH));

        let wheel_barrier = RawNodeDesc::container().stop_wheel_bubble();
        assert!(wheel_barrier.has(NodeFlags::STOP_WHEEL_BUBBLE));
        assert!(!wheel_barrier.has(NodeFlags::STOP_POINTER_BUBBLE));

        let combined = RawNodeDesc::container()
            .pointer_through()
            .stop_pointer_bubble()
            .stop_wheel_bubble();
        assert!(combined.has(NodeFlags::POINTER_THROUGH));
        assert!(combined.has(NodeFlags::STOP_POINTER_BUBBLE));
        assert!(combined.has(NodeFlags::STOP_WHEEL_BUBBLE));
    }

    #[test]
    fn outline_builders_round_trip_and_preserve_pod_alignment() {
        let size = core::mem::size_of::<RawNodeDesc>();
        assert_eq!(size % 8, 0);
        assert!(size <= 512);

        let default_node = RawNodeDesc::default();
        assert_eq!(default_node.outline_color, 0);
        assert_eq!(default_node.outline_width, 0.0);
        assert_eq!(default_node.outline_offset, 0.0);
        assert_eq!(default_node.outline_z_offset, 0);
        assert_eq!(default_node.resolved_outline_color(), FillColor::NONE);
        assert_eq!(default_node.resolved_outline_z_offset(), OUTLINE_Z_NORMAL);

        let rgba_outline = RawNodeDesc::container()
            .outline_rgba([0, 120, 212, 255], 2.0)
            .outline_offset(1.5)
            .outline_elevated(true);
        assert!(rgba_outline.has(NodeFlags::OUTLINE_RGBA));
        assert_eq!(
            rgba_outline.resolved_outline_color(),
            FillColor::Rgba([0, 120, 212, 255])
        );
        assert_eq!(rgba_outline.outline_width, 2.0);
        assert_eq!(rgba_outline.outline_offset, 1.5);
        assert_eq!(rgba_outline.resolved_outline_z_offset(), OUTLINE_Z_ELEVATED);

        let token_outline = rgba_outline.outline(19u32, 3.0).outline_elevated(false);
        assert!(!token_outline.has(NodeFlags::OUTLINE_RGBA));
        assert_eq!(token_outline.resolved_outline_color(), FillColor::Token(19));
        assert_eq!(token_outline.outline_width, 3.0);
        assert_eq!(token_outline.resolved_outline_z_offset(), OUTLINE_Z_NORMAL);

        let color_val = RawNodeDesc::container()
            .outline_color_value(FillColor::from_rgba(10, 20, 30, 255), 1.0);
        assert_eq!(
            color_val.resolved_outline_color(),
            FillColor::Rgba([10, 20, 30, 255])
        );

        let clamped = RawNodeDesc {
            outline_z_offset: 999,
            ..RawNodeDesc::default()
        };
        assert_eq!(clamped.resolved_outline_z_offset(), OUTLINE_Z_MAX);
        const {
            assert!(
                OUTLINE_Z_NORMAL > 690,
                "outlines must paint above ImageDesc/ExternalTextureDesc z=690"
            );
            assert!(OUTLINE_Z_ELEVATED > OUTLINE_Z_NORMAL);
            assert!(OUTLINE_Z_ELEVATED <= OUTLINE_Z_MAX && OUTLINE_Z_MAX < 700);
        }
    }

    #[test]
    fn zband_top_most_subbands_enforce_strict_total_order() {
        assert_eq!(ZBand::TOP_MOST_BASE, 60_000);
        assert_eq!(ZBand::TOP_MOST_LOW_MAX, 61_999);
        assert_eq!(ZBand::TOP_MOST_TOOLTIP_BASE, 62_000);
        assert_eq!(ZBand::TOP_MOST_TOOLTIP_MAX, 64_899);
        assert_eq!(ZBand::TOP_MOST_MAX, 64_999);
        assert_eq!(ZBand::TOP_MOST_STRIDE, 100);
        const {
            assert!(ZBand::MODAL_MAX < ZBand::TOP_MOST_BASE);
            assert!(ZBand::TOP_MOST_BASE < ZBand::TOP_MOST_LOW_MAX);
            assert!(ZBand::TOP_MOST_LOW_MAX < ZBand::TOP_MOST_TOOLTIP_BASE);
            assert!(ZBand::TOP_MOST_TOOLTIP_BASE < ZBand::TOP_MOST_TOOLTIP_MAX);
            assert!(ZBand::TOP_MOST_TOOLTIP_MAX < ZBand::TOP_MOST_MAX);
        }
        assert_eq!(ZBand::classify(ZBand::TOP_MOST_BASE), ZBand::TopMost);
        assert_eq!(ZBand::classify(ZBand::TOP_MOST_LOW_MAX), ZBand::TopMost);
        assert_eq!(
            ZBand::classify(ZBand::TOP_MOST_TOOLTIP_BASE),
            ZBand::TopMost
        );
        assert_eq!(ZBand::classify(ZBand::TOP_MOST_TOOLTIP_MAX), ZBand::TopMost);
    }
}
