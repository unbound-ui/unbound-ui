//! WinUI 3 规范导航视图（NavigationView）：完整应用级顶层导航壳控件。
//!
//! 本模块严格对齐 WinUI 3 `Microsoft.UI.Xaml.Controls.NavigationView` 官方规格与
//! Rust 编码规范，统一承载五种显示模式（`Auto`、`Left`、`LeftCompact`、`LeftMinimal`、`Top`）、
//! 多级层级菜单与折叠态祖先选中回退、紧凑/顶部子菜单 Flyout、`Top` 模式自动溢出菜单、
//! 窗格独立垂直滚动、`AutoSuggestBox` 搜索槽位、`TitleBar` 双向联动、原生 Mica 透出与
//! `BackdropRequest` 局部毛玻璃 Overlay 浮层、`unbound-anim` 弹簧动效以及键盘树导航与
//! AccessKit 无障碍语义。
//!
//! 设计遵循全库三条契约：
//! 1. **跨状态图元数量恒定**：在固定描述符与状态快照下，24 种 [`ControlState`] 组合产出完全一致的图元数量。
//! 2. **颜色全部走语义令牌**：严格使用 [`Token`]，零硬编码色值，圆角遵循 `0 / 4 / 8`（指示条胶囊除外）。
//! 3. **纯净导航职责**：不持有页面路由历史栈，仅维护导航 UI 状态并输出强类型 [`NavigationViewEvent`]。

use accesskit::Role;
use unbound_a11y::{A11yAction, A11yActions, A11yNode};
use unbound_anim::{MotionCategory, MotionPolicy, Spring, SpringPreset};
use unbound_gpu::data::{GpuClipNode, GpuPrimitiveInstance};
use unbound_icons::{DuotonePreset, FluentColorIcon, FluentIcon, IconRenderOptions, IconSource};
use unbound_input::{
    ClipRect, CommandId, CommandRegistry, CursorKind, HitRegion, KeyChord, KeyName,
    KeymapOverrides, ShortcutDisplaySpec, parse_shortcut_str,
};
use unbound_math::{Rect, Vec2};
use unbound_text::GlyphQuad;
use unbound_text::search::{SearchConfig, SearchMatcher, SearchOutcome};
use unbound_theme::Token;

use crate::ergonomics::{
    AlignX, AlignY, TextCtx, UiWidget, WidgetInputEvent, WidgetReduceCtx, WidgetReduceOutcome,
};
use crate::frame::{
    NavigationTransitionInfo, infer_horizontal_transition, infer_vertical_transition,
};
use crate::icon_renderer::IconDrawCommand;
use crate::overlay::{BackdropRequest, FixedRowVirtualWindow, Placement, TOOLTIP_VIEWPORT_MARGIN, place_adaptive_popup};
use crate::primitive::{glyphs, outlined, surface};
use crate::surface_chrome::{SurfaceChrome, SurfaceOverride};
use crate::scroll::{SCROLLBAR_HOLD, ScrollBarDesc, ScrollBarVisibility, emit_scrollbar};
use crate::search_box::SearchBoxState;
use crate::switch::CONTROL_LAYER;
use crate::text_input::{
    TextEditState, TextInputDesc, TextInputEvent, TextInputOutcome, reduce_text_input,
};
use crate::shell::{WidgetIcon, push_widget_icon_command};
use crate::{ControlState, WidgetOutput};

/// 展开模式下左侧窗格默认宽度（对齐 WinUI `NavigationView.OpenPaneLength` = 320）。
pub const NAVIGATION_VIEW_OPEN_PANE_LENGTH: f32 = 320.0;

/// 紧凑模式下左侧图标轨默认宽度（对齐 WinUI `NavigationViewCompactPaneLength` = 48）。
pub const NAVIGATION_VIEW_COMPACT_PANE_LENGTH: f32 = 48.0;

/// `Auto` 模式下从 `Minimal` 切换为 `Compact` 的窗口宽度阈值（对齐 WinUI 默认 640）。
pub const NAVIGATION_VIEW_COMPACT_THRESHOLD_WIDTH: f32 = 640.0;

/// `Auto` 模式下从 `Compact` 切换为 `Expanded` 的窗口宽度阈值（对齐 WinUI 默认 1008）。
pub const NAVIGATION_VIEW_EXPANDED_THRESHOLD_WIDTH: f32 = 1008.0;

/// 左侧导航条目行高（对齐 WinUI `NavigationViewItemOnLeftMinHeight` = 36）。
pub const NAVIGATION_VIEW_ITEM_HEIGHT: f32 = 36.0;

/// 左侧导航条目垂直外边距（对齐 WinUI `NavigationViewItemButtonMargin` 上下各 2px）。
pub const NAVIGATION_VIEW_ITEM_MARGIN_Y: f32 = 2.0;

/// 顶部导航栏高度（对齐 WinUI `NavigationViewTopPaneHeight` = 48）。
pub const NAVIGATION_VIEW_TOP_PANE_HEIGHT: f32 = 48.0;

/// 紧凑/最小模式浮层阴影的水平偏移（参考图左右各溢出 3px，故不偏移）。
pub const NAVIGATION_VIEW_OVERLAY_SHADOW_OFFSET_X: f32 = 0.0;

/// 紧凑/最小模式浮层阴影的垂直偏移（参考图顶部不外溢、底部溢出 8px）。
pub const NAVIGATION_VIEW_OVERLAY_SHADOW_OFFSET_Y: f32 = 4.0;

/// 紧凑/最小模式浮层的阴影模糊半径。
pub const NAVIGATION_VIEW_OVERLAY_SHADOW_BLUR: f32 = 6.0;

/// 页头固定高度（对齐 WinUI `NavigationView` Header 规范 = 52）。
pub const NAVIGATION_VIEW_HEADER_HEIGHT: f32 = 52.0;

/// 左侧选中指示条宽度（对齐 WinUI `NavigationViewSelectionIndicatorWidth` = 3）。
pub const NAVIGATION_VIEW_INDICATOR_WIDTH: f32 = 3.0;

/// 左侧选中指示条高度（对齐 WinUI `NavigationViewSelectionIndicatorHeight` = 16）。
pub const NAVIGATION_VIEW_INDICATOR_HEIGHT: f32 = 16.0;

/// 选中指示条胶囊圆角（对齐 WinUI `NavigationViewSelectionIndicatorRadius` = 1.5）。
pub const NAVIGATION_VIEW_INDICATOR_RADIUS: f32 = 1.5;

/// 顶部模式底边水平选中指示条宽度。
pub const NAVIGATION_VIEW_TOP_INDICATOR_WIDTH: f32 = 16.0;

/// 顶部模式底边水平选中指示条高度。
pub const NAVIGATION_VIEW_TOP_INDICATOR_HEIGHT: f32 = 3.0;

/// 窗格水平内边距（对齐 WinUI `NavigationViewItemButtonMargin` 左右 4px）。
pub const NAVIGATION_VIEW_PANE_PADDING: f32 = 4.0;

/// 窗格顶部按钮行（返回键 / 汉堡键）的纵向补偿。
///
/// 参考图里这两个按钮的图标中心比「顶边 + 内边距」低 2px：返回键中心 y=39.5、
/// 汉堡键中心 y=79.5（控件原点 16），故整行统一下移 2px。
pub const NAVIGATION_VIEW_PANE_HEADER_TOP_INSET: f32 = 2.0;

/// `PaneTitle` 相对汉堡按钮右缘的水平外边距（参考图文字左缘 = 按钮右缘 + 3）。
pub const NAVIGATION_VIEW_PANE_TITLE_INSET_X: f32 = 3.0;

/// AutoSuggestBox 相对窗格内容区的额外内缩。
///
/// 参考图搜索框 x=32..219（窗格内容区 20..231），即左右各再缩 12px；纵向比
/// 光标基准低 4px。
pub const NAVIGATION_VIEW_SEARCH_INSET_X: f32 = 12.0;

/// AutoSuggestBox 相对光标基准的纵向偏移。
pub const NAVIGATION_VIEW_SEARCH_INSET_Y: f32 = 4.0;

/// AutoSuggestBox 之后到首条菜单项的上间距。
///
/// 参考图搜索框下缘 135 → 首条菜单行顶 150，故为「32 行高 + 16」。
pub const NAVIGATION_VIEW_SEARCH_GAP_AFTER: f32 = 16.0;

/// 分组标题行高。
///
/// WinUI 的 `NavigationViewItemHeader` 走标准 40px 行高（与菜单项同高），
/// 此前取 28px 会让整段主菜单上移 12px。
pub const NAVIGATION_VIEW_SECTION_HEADER_HEIGHT: f32 = 40.0;

/// 分隔线行高。
pub const NAVIGATION_VIEW_SEPARATOR_HEIGHT: f32 = 9.0;

/// 顶部模式下 Settings 页脚条目的宽度（齿轮 + 文字整块）。
pub const NAVIGATION_VIEW_TOP_FOOTER_WIDTH: f32 = 98.0;

/// 内容卡片内页头标题的左侧内缩（WinUI 实测标题文字左缘距卡片左缘 58px）。
pub const NAVIGATION_VIEW_CONTENT_HEADER_INSET_X: f32 = 58.0;

/// 内容卡片内页头标题的顶部内缩（页头 52px 行垂直居中后文字中心落在卡片顶 +66）。
pub const NAVIGATION_VIEW_CONTENT_HEADER_INSET_Y: f32 = 40.0;

/// 每级层级子项的左侧缩进增量。
///
/// 参考图里父项图标左缘 32、子项图标左缘 65（父项 = 控件原点 + 16 + 12），
/// 故子项相对父项额外缩进 32px；选中强调条也跟着缩到子项自己的按钮左缘（51）。
pub const NAVIGATION_VIEW_CHILD_INDENT: f32 = 32.0;

/// 内容区容器圆角半径（对齐 Windows 11 `OverlayCornerRadius` = 8）。
pub const NAVIGATION_VIEW_CONTENT_CORNER_RADIUS: f32 = 8.0;

/// Overlay 浮层与 Flyout 的 Dual-Kawase 局部毛玻璃模糊半径（逻辑像素）。
pub const NAVIGATION_VIEW_OVERLAY_BLUR: f32 = 24.0;

/// 尾部 `InfoBadge` 胶囊默认宽度。
pub const NAVIGATION_VIEW_BADGE_WIDTH: f32 = 26.0;

/// 尾部 `InfoBadge` 胶囊默认高度（对齐 WinUI `InfoBadgeMaxHeight` = 16）。
pub const NAVIGATION_VIEW_BADGE_HEIGHT: f32 = 16.0;

/// 内置 `Settings` 项的保留标识。
pub const NAVIGATION_VIEW_SETTINGS_ID: u64 = u64::MAX - 1;

/// 内置返回按钮的保留标识。
pub const NAVIGATION_VIEW_BACK_BUTTON_ID: u64 = u64::MAX - 2;

/// 内置汉堡折叠按钮的保留标识。
pub const NAVIGATION_VIEW_PANE_TOGGLE_ID: u64 = u64::MAX - 3;

/// 紧凑态搜索图标按钮的保留标识。
pub const NAVIGATION_VIEW_SEARCH_BUTTON_ID: u64 = u64::MAX - 4;

/// 顶部模式溢出 `...` 按钮的保留标识。
pub const NAVIGATION_VIEW_OVERFLOW_BUTTON_ID: u64 = u64::MAX - 5;

/// 导航视图的期望窗格显示模式（对齐 WinUI `NavigationViewPaneDisplayMode`）。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum NavigationViewPaneDisplayMode {
    /// 按窗口宽度在 `Minimal` / `Compact` / `Expanded` 间自动切换。
    #[default]
    Auto,
    /// 窗格常驻左侧，可折叠为紧凑图标轨。
    Left,
    /// 窗格默认仅显示 48px 图标轨，打开时以 Overlay 浮层覆盖内容区。
    LeftCompact,
    /// 仅显示菜单按钮，打开时以 Overlay 浮层覆盖内容区。
    LeftMinimal,
    /// 窗格位于内容区上方，水平排布并支持自动溢出菜单。
    Top,
}

/// 导航视图当前实际生效的显示模式（对齐 WinUI `NavigationViewDisplayMode`）。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum NavigationViewDisplayMode {
    /// 极简模式：仅显示菜单按钮。
    Minimal,
    /// 紧凑模式：显示左侧 48px 图标轨。
    Compact,
    /// 展开模式：窗格完全展开（含 `Left` 与 `Top`）。
    #[default]
    Expanded,
}

/// 返回按钮可见性策略（对齐 WinUI `NavigationViewBackButtonVisible`）。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum NavigationViewBackButtonVisible {
    /// 隐藏且不保留布局空间。
    Collapsed,
    /// 始终显示。
    Visible,
    /// 跟随模式自动决定（桌面默认显示）。
    #[default]
    Auto,
}

/// 顶部模式溢出按钮标签策略（对齐 WinUI `NavigationViewOverflowLabelMode`）。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum NavigationViewOverflowLabelMode {
    /// 显示 `More` 文案与图标。
    #[default]
    MoreLabel,
    /// 仅显示 `...` 省略号图标。
    NoLabel,
}

/// 导航项图标来源：支持内置 Fluent 图标、Segoe Fluent Icons 字形或统一 [`WidgetIcon`]。
#[derive(Clone, Debug, PartialEq)]
pub enum NavigationViewIcon {
    /// 引擎内置 Fluent 图标。
    Shell(FluentIcon),
    /// 字体图标字形字符串（如 Segoe Fluent Icons 的 `"\u{E80F}"`）。
    Glyph(String),
    /// 统一控件图标槽位（支持全彩 `FluentColorIcon`、双色 `DuotonePreset`、SVG、位图等）。
    Widget(WidgetIcon),
}

impl From<FluentIcon> for NavigationViewIcon {
    fn from(icon: FluentIcon) -> Self {
        Self::Shell(icon)
    }
}

impl From<WidgetIcon> for NavigationViewIcon {
    fn from(icon: WidgetIcon) -> Self {
        Self::Widget(icon)
    }
}

impl From<IconSource> for NavigationViewIcon {
    fn from(source: IconSource) -> Self {
        Self::Widget(WidgetIcon::source(source))
    }
}

impl From<FluentColorIcon> for NavigationViewIcon {
    fn from(icon: FluentColorIcon) -> Self {
        Self::Widget(WidgetIcon::fluent_color(icon))
    }
}

impl From<DuotonePreset> for NavigationViewIcon {
    fn from(preset: DuotonePreset) -> Self {
        Self::Widget(WidgetIcon::duotone_source(preset))
    }
}

/// 单个导航条目（对齐 WinUI `NavigationViewItem`）。
#[derive(Clone, Debug, PartialEq)]
pub struct NavigationViewItem {
    /// 稳定条目标识。
    pub id: u64,
    /// 显示文本。
    pub content: String,
    /// 可选前置图标。
    pub icon: Option<NavigationViewIcon>,
    /// 可选尾部 `InfoBadge` 文本。
    pub info_badge: Option<String>,
    /// 嵌套子项（支持多级层级菜单）。
    pub children: Vec<NavigationViewMenuItem>,
    /// 点击时是否允许成为选中项（纯目录分组父项可设为 `false`）。
    pub selects_on_invoked: bool,
    /// 是否可交互。
    pub is_enabled: bool,
    /// 可选工具提示文本。
    pub tooltip: Option<String>,
    /// 可选托管工具提示快捷键展示规格（由托管 ToolTip 消费，不影响导航项 24 态图元）。
    pub tooltip_shortcut: Option<ShortcutDisplaySpec>,
    /// 可选关联命令标识（供托管 ToolTip 运行时动态解析快捷键）。
    pub shortcut_command: Option<CommandId>,
}

impl NavigationViewItem {
    /// 创建一个可选择的导航项。
    #[must_use]
    pub fn new(id: u64, content: impl Into<String>) -> Self {
        Self {
            id,
            content: content.into(),
            icon: None,
            info_badge: None,
            children: Vec::new(),
            selects_on_invoked: true,
            is_enabled: true,
            tooltip: None,
            tooltip_shortcut: None,
            shortcut_command: None,
        }
    }

    /// 设置前置图标。
    #[must_use]
    pub fn with_icon(mut self, icon: impl Into<NavigationViewIcon>) -> Self {
        self.icon = Some(icon.into());
        self
    }

    /// 设置 Segoe Fluent Icons 字形图标。
    #[must_use]
    pub fn with_glyph(mut self, glyph: impl Into<String>) -> Self {
        self.icon = Some(NavigationViewIcon::Glyph(glyph.into()));
        self
    }

    /// 附加尾部 `InfoBadge` 文本。
    #[must_use]
    pub fn with_info_badge(mut self, badge: impl Into<String>) -> Self {
        self.info_badge = Some(badge.into());
        self
    }

    /// 追加嵌套子项。
    #[must_use]
    pub fn with_children(mut self, children: Vec<NavigationViewMenuItem>) -> Self {
        self.children = children;
        self
    }

    /// 设置点击时是否自动选中。
    #[must_use]
    pub const fn selects_on_invoked(mut self, selects: bool) -> Self {
        self.selects_on_invoked = selects;
        self
    }

    /// 设置启用状态。
    #[must_use]
    pub const fn enabled(mut self, enabled: bool) -> Self {
        self.is_enabled = enabled;
        self
    }

    /// 设置工具提示文本。
    #[must_use]
    pub fn with_tooltip(mut self, tooltip: impl Into<String>) -> Self {
        self.tooltip = Some(tooltip.into());
        self
    }

    /// 为托管工具提示声明一等快捷键展示规格（空规格自动退化为 `None`）。
    #[must_use]
    pub fn with_tooltip_shortcut(mut self, shortcut: ShortcutDisplaySpec) -> Self {
        self.tooltip_shortcut = (!shortcut.is_empty()).then_some(shortcut);
        self
    }

    /// 为托管工具提示声明可选快捷键展示规格。
    #[must_use]
    pub fn with_tooltip_shortcut_opt(mut self, shortcut: Option<ShortcutDisplaySpec>) -> Self {
        self.tooltip_shortcut = shortcut.filter(|spec| !spec.is_empty());
        self
    }

    /// 通过安全字符串解析器为托管工具提示声明快捷键（空串或无效语法静默忽略）。
    #[must_use]
    pub fn with_tooltip_shortcut_str(self, raw: &str) -> Self {
        self.with_tooltip_shortcut_opt(parse_shortcut_str(raw).ok())
    }

    /// 绑定关联命令标识，供托管工具提示运行时动态求值当前快捷键。
    #[must_use]
    pub fn with_shortcut_command(mut self, command_id: impl Into<CommandId>) -> Self {
        self.shortcut_command = Some(command_id.into());
        self
    }

    /// 解析当前生效的托管工具提示快捷键（优先从 `CommandRegistry` 动态求值，否则回退静态声明）。
    #[must_use]
    pub fn resolved_tooltip_shortcut(
        &self,
        registry: &CommandRegistry,
        overrides: &KeymapOverrides,
    ) -> Option<ShortcutDisplaySpec> {
        if let Some(cmd_id) = &self.shortcut_command {
            return registry.display_spec_for(cmd_id, overrides);
        }
        self.tooltip_shortcut
            .clone()
            .filter(|spec| !spec.is_empty())
    }

    /// 是否拥有可展开的子菜单项。
    #[must_use]
    pub fn has_children(&self) -> bool {
        !self.children.is_empty()
    }
}

/// 分组标题项（对齐 WinUI `NavigationViewItemHeader`）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NavigationViewItemHeader {
    /// 分组标题文本。
    pub content: String,
}

impl NavigationViewItemHeader {
    /// 创建分组标题。
    #[must_use]
    pub fn new(content: impl Into<String>) -> Self {
        Self {
            content: content.into(),
        }
    }
}

/// 分隔线项（对齐 WinUI `NavigationViewItemSeparator`）。
#[derive(Clone, Debug, PartialEq)]
pub struct NavigationViewItemSeparator {
    /// 不透明度；设为 `0.0` 时渲染为纯留白分隔。
    pub opacity: f32,
}

impl Default for NavigationViewItemSeparator {
    fn default() -> Self {
        Self { opacity: 1.0 }
    }
}

/// 导航菜单项联合体（对齐 `NavigationView.MenuItems` 的三种标准元素）。
#[derive(Clone, Debug, PartialEq)]
#[expect(clippy::large_enum_variant)]
pub enum NavigationViewMenuItem {
    /// 可交互导航项。
    Item(NavigationViewItem),
    /// 分组标题。
    Header(NavigationViewItemHeader),
    /// 分隔线。
    Separator(NavigationViewItemSeparator),
}

impl NavigationViewMenuItem {
    /// 快捷包装导航项。
    #[must_use]
    pub const fn item(item: NavigationViewItem) -> Self {
        Self::Item(item)
    }

    /// 快捷创建分组标题。
    #[must_use]
    pub fn header(content: impl Into<String>) -> Self {
        Self::Header(NavigationViewItemHeader::new(content))
    }

    /// 快捷创建默认分隔线。
    #[must_use]
    pub fn separator() -> Self {
        Self::Separator(NavigationViewItemSeparator::default())
    }
}

/// 导航视图强类型事件队列项（对齐 WinUI `NavigationView` 全部核心事件）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NavigationViewEvent {
    /// 用户激活了一个导航项（即使已选中也会触发）。
    ItemInvoked {
        /// 被激活的条目标识。
        item_id: u64,
        /// 被激活的是否为内置 `Settings` 项。
        is_settings_invoked: bool,
    },
    /// 当前选中项发生变更。
    SelectionChanged {
        /// 新选中条目标识。
        selected_item_id: Option<u64>,
        /// 新选中的是否为内置 `Settings` 项。
        is_settings_selected: bool,
    },
    /// 用户点击返回按钮且当前无浮层可关闭时触发。
    BackRequested,
    /// 窗格即将打开。
    PaneOpening,
    /// 窗格即将关闭。
    PaneClosing,
    /// 实际生效的显示模式发生变化。
    DisplayModeChanged {
        /// 新生效的显示模式。
        display_mode: NavigationViewDisplayMode,
    },
    /// 带子项的父节点展开。
    Expanding {
        /// 展开的父节点标识。
        item_id: u64,
    },
    /// 带子项的父节点折叠。
    Collapsed {
        /// 折叠的父节点标识。
        item_id: u64,
    },
    /// 用户点击紧凑态搜索按钮或在搜索框提交查询。
    SearchRequested {
        /// 当前搜索文本。
        query: String,
    },
}

/// 与 `TitleBarDesc` 双向联动时对外暴露的同步快照。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct NavigationViewTitleBarSync {
    /// 标题栏是否应显示窗格折叠按钮（`Top` 模式下自动为 `false`）。
    pub is_pane_toggle_button_visible: bool,
    /// 当前窗格是否处于打开态。
    pub is_pane_open: bool,
    /// 标题栏是否应显示返回按钮。
    pub is_back_button_visible: bool,
    /// 返回按钮是否可点击。
    pub is_back_enabled: bool,
}

/// 排版后的单行类型。
#[derive(Clone, Debug, PartialEq)]
pub enum NavigationViewRowKind {
    /// 分组标题。
    Header { content: String },
    /// 分隔线。
    Separator { opacity: f32 },
    /// 主列表或层级子项。
    Item {
        item: NavigationViewItem,
        depth: usize,
        is_expanded: bool,
    },
    /// 吸底页脚项。
    FooterItem { item: NavigationViewItem },
    /// 内置 `Settings` 项。
    Settings,
}

/// 已完成几何排版的单行记录。
#[derive(Clone, Debug, PartialEq)]
pub struct NavigationViewRow {
    /// 行的类型与元数据。
    pub kind: NavigationViewRowKind,
    /// 该行在视口中的矩形。
    pub rect: Rect,
}

impl NavigationViewRow {
    /// 若该行对应可交互条目，返回其稳定标识。
    #[must_use]
    pub fn item_id(&self) -> Option<u64> {
        match &self.kind {
            NavigationViewRowKind::Item { item, .. }
            | NavigationViewRowKind::FooterItem { item } => Some(item.id),
            NavigationViewRowKind::Settings => Some(NAVIGATION_VIEW_SETTINGS_ID),
            NavigationViewRowKind::Header { .. } | NavigationViewRowKind::Separator { .. } => None,
        }
    }

    /// 该行是否可点击交互。
    #[must_use]
    pub fn is_enabled(&self) -> bool {
        match &self.kind {
            NavigationViewRowKind::Item { item, .. }
            | NavigationViewRowKind::FooterItem { item } => item.is_enabled,
            NavigationViewRowKind::Settings => true,
            NavigationViewRowKind::Header { .. } | NavigationViewRowKind::Separator { .. } => false,
        }
    }
}

/// `NavigationView` 整壳布局求解结果。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct NavigationViewLayout {
    /// 当前生效的显示模式。
    pub display_mode: NavigationViewDisplayMode,
    /// 当前是否处于顶部水平模式。
    pub is_top: bool,
    /// 当前展开的窗格是否为覆盖式 Overlay 浮层。
    pub is_overlay: bool,
    /// 窗格占用的布局矩形（常驻或折叠轨）。
    pub pane_rect: Rect,
    /// 当 `is_overlay` 且窗格打开时，覆盖浮层的完整矩形。
    pub overlay_rect: Option<Rect>,
    /// 顶部页头（`Header`）矩形。
    pub header_rect: Option<Rect>,
    /// 右侧/下方主内容区外壳矩形（圆角卡片层）。
    pub content_rect: Rect,
    /// 扣除推荐内边距（`Minimal` 12px，其余 24px）后的内容区内部矩形。
    pub content_inner_rect: Rect,
    /// 内置返回按钮矩形。
    pub back_button_rect: Option<Rect>,
    /// 内置汉堡折叠按钮矩形。
    pub pane_toggle_rect: Option<Rect>,
    /// 内置 `AutoSuggestBox` 搜索框（或紧凑态搜索按钮）矩形。
    pub search_rect: Option<Rect>,
    /// 主菜单列表的可滚动视口矩形。
    pub menu_viewport_rect: Rect,
    /// 底部页脚固定区矩形。
    pub footer_rect: Rect,
    /// 顶部模式溢出 `...` 按钮矩形。
    pub overflow_button_rect: Option<Rect>,
    /// 顶部模式溢出下拉菜单矩形。
    pub overflow_popup_rect: Option<Rect>,
    /// `LeftCompact` / `Top` 子菜单 Flyout 矩形。
    pub flyout_rect: Option<Rect>,
    /// 主菜单与页脚的可见排版行。
    pub rows: Vec<NavigationViewRow>,
    /// 顶部模式被收纳进溢出菜单的行。
    pub overflow_rows: Vec<NavigationViewRow>,
    /// 当前打开的子菜单 Flyout 内的行。
    pub flyout_rows: Vec<NavigationViewRow>,
    /// 主菜单内容总高度（用于计算 `scroll_max`）。
    pub menu_content_height: f32,
    /// 窗格展开动画进度（`0.0` = 紧凑态，`1.0` = 完全展开或 `Top` 模式）。
    pub pane_expand_progress: f32,
}

impl NavigationViewLayout {
    /// 返回避让顶部页头（`header_rect`）后的内容体可用矩形。
    #[must_use]
    pub fn content_body_rect(&self) -> Rect {
        let inner = self.content_inner_rect;
        let Some(header) = self.header_rect else {
            return inner;
        };
        let top = (header.max().y + 12.0).max(inner.origin.y);
        let bottom = inner.max().y;
        Rect::new(inner.origin.x, top, inner.size.x, (bottom - top).max(0.0))
    }
}

/// `NavigationView` 发射输出（包含标准图元/语义与局部毛玻璃请求）。
#[derive(Clone, Debug, Default)]
pub struct NavigationViewOutput {
    /// 标准控件图元、载荷、命中区与 AccessKit 语义输出。
    pub output: WidgetOutput,
    /// 当 Overlay 浮层、子菜单 Flyout 或顶部溢出菜单打开时发出的局部毛玻璃请求。
    pub backdrop: Option<BackdropRequest>,
    /// 本帧求解出的完整布局几何。
    pub layout: NavigationViewLayout,
}

/// `NavigationView` 的持久化交互与动效状态（DOD 状态机）。
#[derive(Clone, Debug, PartialEq)]
pub struct NavigationViewState {
    /// 当前实际生效的显示模式。
    pub display_mode: NavigationViewDisplayMode,
    /// 窗格当前是否打开。
    pub is_pane_open: bool,
    /// 当前选中条目标识（含 `NAVIGATION_VIEW_SETTINGS_ID`）。
    pub selected_item_id: Option<u64>,
    /// 当前悬停条目标识。
    pub hovered_item_id: Option<u64>,
    /// 当前键盘焦点所在条目标识。
    pub focused_item_id: Option<u64>,
    /// 已展开的层级父项标识列表。
    pub expanded_item_ids: Vec<u64>,
    /// `LeftCompact` / `Top` 模式下当前打开子菜单 Flyout 的父项标识。
    pub open_flyout_parent_id: Option<u64>,
    /// `Top` 模式下溢出下拉菜单是否打开。
    pub overflow_menu_open: bool,
    /// `Top` 模式溢出下拉菜单纵向滚动偏移（逻辑像素）。
    pub overflow_scroll_y: f32,
    /// 子菜单 Flyout 纵向滚动偏移（逻辑像素）。
    pub flyout_scroll_y: f32,
    /// 主菜单区独立垂直滚动偏移（逻辑像素）。
    pub scroll_offset: f32,
    /// 主菜单区最大滚动偏移（由布局回写）。
    pub scroll_max: f32,
    /// 指针当前是否悬停在 Left 窗格（含 Overlay 浮层）区域内。
    pub pane_hovered: bool,
    /// 指针当前是否悬停在 Left 窗格菜单区滚动条热区（轨道或滑块）上。
    pub scrollbar_hovered: bool,
    /// Left 窗格菜单区滚动条滑块拖拽起始状态 `(start_pointer_y, start_scroll_offset)`。
    pub scrollbar_drag: Option<(f32, f32)>,
    /// 近期滚轮滚动后在紧凑折叠态按需保持滚动条可见的剩余时长（秒）。
    pub scrollbar_recent_scroll_timer: f32,
    /// 内嵌 `AutoSuggestBox` 搜索框状态（持有 `TextEditState`、IME 组合区间与查询缓存）。
    pub search_box: SearchBoxState,
    /// 搜索框是否请求聚焦（例如紧凑态点击搜索图标后自动展开并聚焦）。
    pub search_focused: bool,
    /// 是否启用弹簧动效（无头测试与 Parity 可关闭或调用 `snap_animations`）。
    pub animations_enabled: bool,
    /// 全局动效治理策略（控制减弱动效瞬切与全局速率倍率）。
    pub motion_policy: MotionPolicy,
    /// 窗格宽度弹簧。
    pub pane_width_spring: Spring,
    /// 选中指示条主轴起点弹簧。
    pub indicator_pos_spring: Spring,
    /// 选中指示条主轴长度弹簧（滑动时短暂伸长再回弹）。
    pub indicator_len_spring: Spring,
    /// Overlay 浮层展开进度弹簧（`0.0..=1.0`）。
    pub overlay_progress_spring: Spring,
    /// 待应用层消费的强类型事件队列。
    pub events: Vec<NavigationViewEvent>,
}

impl Default for NavigationViewState {
    fn default() -> Self {
        Self {
            display_mode: NavigationViewDisplayMode::Expanded,
            is_pane_open: true,
            selected_item_id: None,
            hovered_item_id: None,
            focused_item_id: None,
            expanded_item_ids: Vec::new(),
            open_flyout_parent_id: None,
            overflow_menu_open: false,
            overflow_scroll_y: 0.0,
            flyout_scroll_y: 0.0,
            scroll_offset: 0.0,
            scroll_max: 0.0,
            pane_hovered: false,
            scrollbar_hovered: false,
            scrollbar_drag: None,
            scrollbar_recent_scroll_timer: 0.0,
            search_box: SearchBoxState::new(),
            search_focused: false,
            animations_enabled: true,
            motion_policy: MotionPolicy::normal(),
            pane_width_spring: Spring::new(SpringPreset::Gentle, NAVIGATION_VIEW_OPEN_PANE_LENGTH),
            indicator_pos_spring: Spring::new(SpringPreset::Snappy, 0.0),
            indicator_len_spring: Spring::new(
                SpringPreset::Snappy,
                NAVIGATION_VIEW_INDICATOR_HEIGHT,
            ),
            overlay_progress_spring: Spring::new(SpringPreset::Gentle, 0.0),
            events: Vec::new(),
        }
    }
}

impl NavigationViewState {
    /// 按给定描述符初始化状态并立即收敛弹簧到终态。
    #[must_use]
    pub fn from_desc(desc: &NavigationViewDesc) -> Self {
        let mut state = Self {
            is_pane_open: desc.is_pane_open,
            selected_item_id: desc.selected_item_id,
            hovered_item_id: desc.hovered_item_id,
            ..Self::default()
        };
        state.sync_viewport(desc, desc.rect.width());
        state.snap_animations(desc);
        state.events.clear();
        state
    }

    /// 启用或关闭动效（关闭时自动将所有弹簧吸附到目标值）。
    pub fn set_animations_enabled(&mut self, enabled: bool, desc: &NavigationViewDesc) {
        self.animations_enabled = enabled;
        if !enabled {
            self.snap_animations(desc);
        }
    }

    /// 计算当前选中项指示条在布局中的目标主轴中心坐标与目标长度。
    fn selected_indicator_target(&self, desc: &NavigationViewDesc) -> Option<(f32, f32)> {
        let layout = desc.compute_layout(self);
        let effective_selected = self.effective_selected_id(desc)?;
        let selected_row = layout.rows.iter().find(|row| match &row.kind {
            NavigationViewRowKind::Item { item, .. } => item.id == effective_selected,
            NavigationViewRowKind::FooterItem { item } => item.id == effective_selected,
            NavigationViewRowKind::Settings => effective_selected == NAVIGATION_VIEW_SETTINGS_ID,
            NavigationViewRowKind::Header { .. } | NavigationViewRowKind::Separator { .. } => false,
        })?;
        if layout.is_top {
            Some((
                selected_row.rect.center().x,
                NAVIGATION_VIEW_TOP_INDICATOR_WIDTH,
            ))
        } else {
            Some((
                selected_row.rect.center().y,
                NAVIGATION_VIEW_INDICATOR_HEIGHT,
            ))
        }
    }

    /// 立即将全部动效弹簧收敛到终态（供无头测试与双端 Parity 零抖动快照使用）。
    pub fn snap_animations(&mut self, desc: &NavigationViewDesc) {
        let target_w = self.target_pane_width(desc);
        self.pane_width_spring.snap_to(target_w);
        let target_overlay = if self.is_overlay_open(desc) { 1.0 } else { 0.0 };
        self.overlay_progress_spring.snap_to(target_overlay);
        if let Some((target_pos, target_len)) = self.selected_indicator_target(desc) {
            self.indicator_pos_spring.snap_to(target_pos);
            self.indicator_len_spring.snap_to(target_len);
        } else {
            let target_len = if desc.pane_display_mode == NavigationViewPaneDisplayMode::Top {
                NAVIGATION_VIEW_TOP_INDICATOR_WIDTH
            } else {
                NAVIGATION_VIEW_INDICATOR_HEIGHT
            };
            self.indicator_len_spring.snap_to(target_len);
            self.indicator_pos_spring
                .snap_to(self.indicator_pos_spring.target);
        }
    }

    /// 返回当前生效的全局 [`MotionPolicy`]。
    #[must_use]
    pub const fn motion_policy(&self) -> MotionPolicy {
        self.motion_policy
    }

    /// 设置全局 [`MotionPolicy`]；当 `Movement` 分类需瞬切时立即吸附所有弹簧至终态。
    pub fn set_motion_policy(&mut self, policy: MotionPolicy, desc: &NavigationViewDesc) {
        self.motion_policy = policy;
        if self.motion_policy.should_snap_for(MotionCategory::Movement, false) {
            self.snap_animations(desc);
        }
    }

    /// 返回当前是否仍有弹簧动画或滚动条保持计时器处于活跃状态。
    #[must_use]
    pub fn is_animating(&self) -> bool {
        let springs_moving = !self.pane_width_spring.is_settled()
            || !self.indicator_pos_spring.is_settled()
            || !self.indicator_len_spring.is_settled()
            || !self.overlay_progress_spring.is_settled();
        let timer_active = self.scrollbar_recent_scroll_timer > 0.0
            && !self.pane_hovered
            && !self.scrollbar_hovered
            && self.scrollbar_drag.is_none();
        springs_moving || timer_active
    }

    /// 推进所有弹簧动效 `dt` 秒（遵循内部 [`MotionPolicy`]）；若仍有动效在运行返回 `true`。
    pub fn tick(&mut self, dt: f32, desc: &NavigationViewDesc) -> bool {
        self.tick_with_policy(dt, desc, self.motion_policy)
    }

    /// 在显式传入的 [`MotionPolicy`] 约束下推进所有弹簧动效 `dt` 秒；若仍有动效在运行返回 `true`。
    ///
    /// 当 `policy.reduced_motion == true` 或 `animations_enabled == false` 时单步瞬切所有弹簧至终态；
    /// 否则按 `policy.speed_scale` 等比缩放弹簧步进时长，收敛后返回 `false`。
    pub fn tick_with_policy(
        &mut self,
        dt: f32,
        desc: &NavigationViewDesc,
        policy: MotionPolicy,
    ) -> bool {
        if !self.animations_enabled || policy.should_snap_for(MotionCategory::Movement, false) {
            self.snap_animations(desc);
            let mut timer_active = false;
            if self.scrollbar_recent_scroll_timer > 0.0
                && !self.pane_hovered
                && !self.scrollbar_hovered
                && self.scrollbar_drag.is_none()
            {
                self.scrollbar_recent_scroll_timer =
                    (self.scrollbar_recent_scroll_timer - dt.max(0.0)).max(0.0);
                timer_active = self.scrollbar_recent_scroll_timer > 0.0;
            }
            return timer_active;
        }
        self.pane_width_spring
            .set_target(self.target_pane_width(desc));
        self.overlay_progress_spring
            .set_target(if self.is_overlay_open(desc) { 1.0 } else { 0.0 });
        if let Some((target_pos, target_len)) = self.selected_indicator_target(desc) {
            // 首次同步时直接定位到初始选中项，避免指示条从 y=0 飞入。
            if self.indicator_pos_spring.value == 0.0
                && self.indicator_pos_spring.target == 0.0
                && self.indicator_pos_spring.velocity == 0.0
            {
                self.indicator_pos_spring.snap_to(target_pos);
            } else {
                self.indicator_pos_spring.set_target(target_pos);
            }
            self.indicator_len_spring.set_target(target_len);
        }
        let a = self
            .pane_width_spring
            .step_with_category(dt, policy, MotionCategory::Movement);
        let b = self
            .indicator_pos_spring
            .step_with_category(dt, policy, MotionCategory::Movement);
        let c = self
            .indicator_len_spring
            .step_with_category(dt, policy, MotionCategory::Movement);
        let d = self
            .overlay_progress_spring
            .step_with_category(dt, policy, MotionCategory::Movement);
        let mut timer_active = false;
        if self.scrollbar_recent_scroll_timer > 0.0
            && !self.pane_hovered
            && !self.scrollbar_hovered
            && self.scrollbar_drag.is_none()
        {
            self.scrollbar_recent_scroll_timer =
                (self.scrollbar_recent_scroll_timer - dt.max(0.0)).max(0.0);
            timer_active = self.scrollbar_recent_scroll_timer > 0.0;
        }
        a || b || c || d || timer_active
    }

    /// 取出并清空待处理事件队列。
    pub fn drain_events(&mut self) -> Vec<NavigationViewEvent> {
        core::mem::take(&mut self.events)
    }

    /// 根据窗口宽度与 `PaneDisplayMode` 同步实际生效的 [`NavigationViewDisplayMode`]。
    pub fn sync_viewport(&mut self, desc: &NavigationViewDesc, viewport_width: f32) {
        let resolved = desc.resolve_display_mode(viewport_width);
        if resolved != self.display_mode {
            self.display_mode = resolved;
            // `Auto` 降级为 Compact 或 Minimal 时自动收起覆盖浮层，升至 Expanded 时自动展开。
            if desc.pane_display_mode == NavigationViewPaneDisplayMode::Auto {
                self.is_pane_open = resolved == NavigationViewDisplayMode::Expanded;
            }
            self.open_flyout_parent_id = None;
            self.overflow_menu_open = false;
            self.events.push(NavigationViewEvent::DisplayModeChanged {
                display_mode: resolved,
            });
        }
        let target_w = self.target_pane_width(desc);
        self.pane_width_spring.set_target(target_w);
        if !self.animations_enabled || self.motion_policy.should_snap_for(MotionCategory::Movement, false) {
            self.pane_width_spring.snap_to(target_w);
        }
    }

    /// 切换窗格展开/收起状态。
    pub fn toggle_pane(&mut self, desc: &NavigationViewDesc) {
        self.set_pane_open(!self.is_pane_open, desc);
    }

    /// 显式设置窗格开关状态并触发 `PaneOpening` / `PaneClosing`。
    pub fn set_pane_open(&mut self, open: bool, desc: &NavigationViewDesc) {
        if self.is_pane_open == open {
            return;
        }
        if open {
            self.events.push(NavigationViewEvent::PaneOpening);
        } else {
            self.events.push(NavigationViewEvent::PaneClosing);
            self.open_flyout_parent_id = None;
            self.search_focused = false;
        }
        self.is_pane_open = open;
        let target_w = self.target_pane_width(desc);
        self.pane_width_spring.set_target(target_w);
        self.overlay_progress_spring
            .set_target(if self.is_overlay_open(desc) { 1.0 } else { 0.0 });
        if !self.animations_enabled || self.motion_policy.should_snap_for(MotionCategory::Movement, false) {
            self.snap_animations(desc);
        }
    }

    /// 响应返回按钮请求：若当前存在 Overlay 浮层、子菜单 Flyout 或溢出菜单则优先关闭浮层，否则发出 `BackRequested`。
    pub fn request_back(&mut self, desc: &NavigationViewDesc) -> bool {
        if self.open_flyout_parent_id.is_some() {
            self.open_flyout_parent_id = None;
            return true;
        }
        if self.overflow_menu_open {
            self.overflow_menu_open = false;
            return true;
        }
        if self.is_overlay_open(desc) {
            self.set_pane_open(false, desc);
            return true;
        }
        if desc.is_back_enabled {
            self.events.push(NavigationViewEvent::BackRequested);
            return true;
        }
        false
    }

    /// 返回内置 `AutoSuggestBox` 当前查询文本。
    #[must_use]
    pub fn search_query(&self) -> &str {
        self.search_box.query()
    }

    /// 设置内置 `AutoSuggestBox` 查询文本并失效查询缓存。
    pub fn set_search_query(&mut self, query: impl Into<String>) {
        self.search_box.edit = TextEditState::with_text(query);
        self.search_box.cache.invalidate();
    }

    /// 判断内置 `AutoSuggestBox` 是否处于输入法组合态。
    #[must_use]
    pub const fn is_search_composing(&self) -> bool {
        self.search_box.is_composing()
    }

    /// 归约内置 `AutoSuggestBox` 文本/IME 输入事件，并在文本变更时推送 [`NavigationViewEvent::SearchRequested`]。
    pub fn reduce_search_text(&mut self, event: TextInputEvent) -> TextInputOutcome {
        let outcome = reduce_text_input(
            &TextInputDesc::new(Rect::ZERO),
            &mut self.search_box.edit,
            &event,
        );
        if outcome.changed {
            self.search_box.cache.invalidate();
            self.events.push(NavigationViewEvent::SearchRequested {
                query: self.search_box.query().to_owned(),
            });
        }
        outcome
    }

    /// 使用默认 [`SearchConfig`] 的 [`SearchMatcher`] 检索全部主菜单与页脚菜单项（支持中文/全拼/双拼）。
    #[must_use]
    pub fn search_menu_items(&self, desc: &NavigationViewDesc) -> Vec<(u64, SearchOutcome)> {
        self.search_menu_items_with_config(desc, SearchConfig::new())
    }

    /// 使用指定 [`SearchConfig`] 的 [`SearchMatcher`] 检索全部主菜单与页脚菜单项。
    #[must_use]
    pub fn search_menu_items_with_config(
        &self,
        desc: &NavigationViewDesc,
        config: SearchConfig,
    ) -> Vec<(u64, SearchOutcome)> {
        fn collect_items(
            items: &[NavigationViewMenuItem],
            matcher: &SearchMatcher,
            query: &str,
            out: &mut Vec<(u64, SearchOutcome)>,
        ) {
            for entry in items {
                if let NavigationViewMenuItem::Item(item) = entry {
                    if let Some(outcome) = matcher.match_text(&item.content, query) {
                        out.push((item.id, outcome));
                    }
                    collect_items(&item.children, matcher, query, out);
                }
            }
        }
        let query = self.search_box.query().trim();
        if query.is_empty() {
            return Vec::new();
        }
        let matcher = SearchMatcher::with_config(config);
        let mut hits = Vec::new();
        collect_items(&desc.menu_items, &matcher, query, &mut hits);
        collect_items(&desc.footer_menu_items, &matcher, query, &mut hits);
        hits.sort_by(|a, b| b.1.score.cmp(&a.1.score).then_with(|| a.0.cmp(&b.0)));
        hits
    }

    /// 触发点击某个导航项（含层级展开、Compact/Top Flyout、选中与事件发射）。
    pub fn invoke_item(&mut self, desc: &NavigationViewDesc, item_id: u64) -> bool {
        if item_id == NAVIGATION_VIEW_BACK_BUTTON_ID {
            return self.request_back(desc);
        }
        if item_id == NAVIGATION_VIEW_PANE_TOGGLE_ID {
            self.toggle_pane(desc);
            return true;
        }
        if item_id == NAVIGATION_VIEW_SEARCH_BUTTON_ID {
            if !self.is_pane_open {
                self.set_pane_open(true, desc);
            }
            self.search_focused = true;
            self.search_box.focused = true;
            self.events.push(NavigationViewEvent::SearchRequested {
                query: self.search_box.query().to_owned(),
            });
            return true;
        }
        if item_id == NAVIGATION_VIEW_OVERFLOW_BUTTON_ID {
            self.overflow_menu_open = !self.overflow_menu_open;
            self.open_flyout_parent_id = None;
            return true;
        }
        if item_id == NAVIGATION_VIEW_SETTINGS_ID {
            self.events.push(NavigationViewEvent::ItemInvoked {
                item_id,
                is_settings_invoked: true,
            });
            self.select_item(Some(item_id), true);
            self.close_transient_surfaces(desc);
            return true;
        }

        let Some(item) = desc.find_item(item_id) else {
            return false;
        };
        if !item.is_enabled {
            return false;
        }

        let is_top = desc.pane_display_mode == NavigationViewPaneDisplayMode::Top;
        let is_compact_closed = !is_top
            && !self.is_pane_open
            && self.display_mode != NavigationViewDisplayMode::Minimal;

        if item.has_children() {
            if is_top || is_compact_closed {
                if self.open_flyout_parent_id == Some(item_id) {
                    self.open_flyout_parent_id = None;
                } else {
                    self.open_flyout_parent_id = Some(item_id);
                    self.overflow_menu_open = false;
                }
            } else {
                self.toggle_item_expanded(item_id);
            }
        }

        self.events.push(NavigationViewEvent::ItemInvoked {
            item_id,
            is_settings_invoked: false,
        });

        if item.selects_on_invoked {
            self.select_item(Some(item_id), false);
            if !item.has_children() {
                self.close_transient_surfaces(desc);
            }
        }
        true
    }

    /// 编程式更新选中项（不触发 `ItemInvoked`，仅在变化时触发 `SelectionChanged`）。
    pub fn select_item(&mut self, item_id: Option<u64>, is_settings: bool) {
        if self.selected_item_id == item_id {
            return;
        }
        self.selected_item_id = item_id;
        // 触发选中指示条连接滑动弹性伸长（减弱动效或禁用 Movement 时不注入初速度）。
        if self.animations_enabled && !self.motion_policy.should_snap_for(MotionCategory::Movement, false) {
            self.indicator_len_spring.velocity += 220.0;
        }
        self.events.push(NavigationViewEvent::SelectionChanged {
            selected_item_id: item_id,
            is_settings_selected: is_settings || item_id == Some(NAVIGATION_VIEW_SETTINGS_ID),
        });
    }

    /// 切换层级父项展开/折叠状态。
    pub fn toggle_item_expanded(&mut self, item_id: u64) {
        if let Some(pos) = self.expanded_item_ids.iter().position(|&id| id == item_id) {
            self.expanded_item_ids.remove(pos);
            self.events.push(NavigationViewEvent::Collapsed { item_id });
        } else {
            self.expanded_item_ids.push(item_id);
            self.events.push(NavigationViewEvent::Expanding { item_id });
        }
    }

    /// 判断父项是否处于展开状态。
    #[must_use]
    pub fn is_item_expanded(&self, item_id: u64) -> bool {
        self.expanded_item_ids.contains(&item_id)
    }

    /// 计算当前应绘制选中指示条的「有效可见项 ID」：
    /// 若真实选中项位于已折叠的祖先分支内，自动回退到其第一个可见祖先。
    #[must_use]
    pub fn effective_selected_id(&self, desc: &NavigationViewDesc) -> Option<u64> {
        let selected = self.selected_item_id?;
        if selected == NAVIGATION_VIEW_SETTINGS_ID {
            return desc.is_settings_visible.then_some(selected);
        }
        if let Some(chain) = desc.ancestor_chain(selected) {
            // 自顶向下找到第一个被折叠的祖先；若全部祖先都已展开则返回真实选中项。
            for &ancestor in &chain[..chain.len().saturating_sub(1)] {
                if !self.is_item_expanded(ancestor) {
                    return Some(ancestor);
                }
            }
            return Some(selected);
        }
        // 检查页脚菜单项。
        if desc
            .footer_menu_items
            .iter()
            .any(|m| matches!(m, NavigationViewMenuItem::Item(it) if it.id == selected))
        {
            return Some(selected);
        }
        None
    }

    /// 滚动主菜单列表。
    pub fn scroll_by(&mut self, delta_y: f32) -> bool {
        let next = (self.scroll_offset + delta_y).clamp(0.0, self.scroll_max.max(0.0));
        if (next - self.scroll_offset).abs() > f32::EPSILON {
            self.scroll_offset = next;
            self.scrollbar_recent_scroll_timer = SCROLLBAR_HOLD;
            true
        } else {
            false
        }
    }

    /// 滚动顶部溢出下拉菜单（仅在溢出菜单打开且存在溢出项时生效）。
    pub fn scroll_overflow_by(&mut self, layout: &NavigationViewLayout, delta_y: f32) -> bool {
        if !self.overflow_menu_open || !delta_y.is_finite() {
            return false;
        }
        let Some(popup_r) = layout.overflow_popup_rect else {
            return false;
        };
        let list_vp_h = (popup_r.height() - 8.0).max(0.0);
        let total_h = (layout.overflow_rows.len().max(1) as f32) * NAVIGATION_VIEW_ITEM_HEIGHT;
        let max_scroll = (total_h - list_vp_h).max(0.0);
        let current = if self.overflow_scroll_y.is_finite() {
            self.overflow_scroll_y.clamp(0.0, max_scroll)
        } else {
            0.0
        };
        let next = (current + delta_y).clamp(0.0, max_scroll);
        if (next - self.overflow_scroll_y).abs() > f32::EPSILON {
            self.overflow_scroll_y = next;
            true
        } else {
            false
        }
    }

    /// 滚动子菜单 Flyout（仅在子菜单 Flyout 打开时生效）。
    pub fn scroll_flyout_by(&mut self, layout: &NavigationViewLayout, delta_y: f32) -> bool {
        if self.open_flyout_parent_id.is_none() || !delta_y.is_finite() {
            return false;
        }
        let Some(flyout_r) = layout.flyout_rect else {
            return false;
        };
        let list_vp_h = (flyout_r.height() - 8.0).max(0.0);
        let total_h = (layout.flyout_rows.len().max(1) as f32) * NAVIGATION_VIEW_ITEM_HEIGHT;
        let max_scroll = (total_h - list_vp_h).max(0.0);
        let current = if self.flyout_scroll_y.is_finite() {
            self.flyout_scroll_y.clamp(0.0, max_scroll)
        } else {
            0.0
        };
        let next = (current + delta_y).clamp(0.0, max_scroll);
        if (next - self.flyout_scroll_y).abs() > f32::EPSILON {
            self.flyout_scroll_y = next;
            true
        } else {
            false
        }
    }

    /// 分发滚轮事件：优先路由至已打开的子菜单 Flyout 或顶部溢出菜单，否则滚动主菜单列表。
    pub fn handle_wheel(&mut self, layout: &NavigationViewLayout, delta_y: f32) -> bool {
        if self.open_flyout_parent_id.is_some() && layout.flyout_rect.is_some() {
            return self.scroll_flyout_by(layout, delta_y);
        }
        if self.overflow_menu_open && layout.overflow_popup_rect.is_some() {
            return self.scroll_overflow_by(layout, delta_y);
        }
        self.scroll_by(delta_y)
    }

    /// 更新 Left 窗格（含 Overlay 浮层）悬停状态（状态变化时返回 `true`）。
    pub fn set_pane_hovered(&mut self, hovered: bool) -> bool {
        if self.pane_hovered != hovered {
            self.pane_hovered = hovered;
            true
        } else {
            false
        }
    }

    /// 更新 Left 窗格菜单区滚动条热区悬停状态（状态变化时返回 `true`）。
    pub fn set_scrollbar_hovered(&mut self, hovered: bool) -> bool {
        if self.scrollbar_hovered != hovered {
            self.scrollbar_hovered = hovered;
            true
        } else {
            false
        }
    }

    /// 处理指针移动：若正在拖拽滑块则更新滚动偏移，否则同步窗格与滚动条悬停态。
    pub fn handle_pointer_move(
        &mut self,
        desc: &NavigationViewDesc,
        layout: &NavigationViewLayout,
        pos: Vec2,
    ) -> bool {
        let active_pane_rect = layout.overlay_rect.unwrap_or(layout.pane_rect);
        let in_pane = !layout.is_top
            && !(layout.display_mode == NavigationViewDisplayMode::Minimal && !self.is_pane_open)
            && active_pane_rect.contains_point(pos);
        let pane_changed = self.set_pane_hovered(in_pane);
        if self.scrollbar_drag.is_some() {
            let dragged = self.handle_pointer_drag(desc, layout, pos);
            return pane_changed || dragged;
        }
        let hovered = desc
            .menu_scrollbar_desc(layout, self, false)
            .is_some_and(|bar| bar.is_visible() && bar.track_rect().contains_point(pos));
        let bar_changed = self.set_scrollbar_hovered(hovered);
        pane_changed || bar_changed
    }

    /// 处理指针拖拽：拖拽 Left 窗格滚动条滑块时同步更新垂直滚动偏移。
    pub fn handle_pointer_drag(
        &mut self,
        desc: &NavigationViewDesc,
        layout: &NavigationViewLayout,
        pos: Vec2,
    ) -> bool {
        let Some((start_pointer_y, start_offset)) = self.scrollbar_drag else {
            return false;
        };
        let Some(bar) = desc.menu_scrollbar_desc(layout, self, false) else {
            self.scrollbar_drag = None;
            return false;
        };
        if !bar.is_visible() {
            self.scrollbar_drag = None;
            return false;
        }
        self.scroll_max = bar.max_offset();
        self.scroll_offset = bar.offset_for_drag(start_offset, start_pointer_y, pos.y);
        true
    }

    /// 处理指针释放：结束 Left 窗格滚动条滑块拖拽。
    pub fn handle_pointer_up(&mut self, _pos: Vec2) -> bool {
        self.scrollbar_drag.take().is_some()
    }

    /// 计算供 `TitleBarDesc` 双向消费的同步状态。
    #[must_use]
    pub fn title_bar_sync(&self, desc: &NavigationViewDesc) -> NavigationViewTitleBarSync {
        let is_top = desc.pane_display_mode == NavigationViewPaneDisplayMode::Top;
        let back_visible = match desc.is_back_button_visible {
            NavigationViewBackButtonVisible::Collapsed => false,
            NavigationViewBackButtonVisible::Visible | NavigationViewBackButtonVisible::Auto => {
                true
            }
        };
        NavigationViewTitleBarSync {
            is_pane_toggle_button_visible: !is_top,
            is_pane_open: self.is_pane_open,
            is_back_button_visible: back_visible,
            is_back_enabled: desc.is_back_enabled || self.is_overlay_open(desc),
        }
    }

    /// 窗格当前是否以覆盖浮层形态打开。
    #[must_use]
    pub fn is_overlay_open(&self, desc: &NavigationViewDesc) -> bool {
        if desc.pane_display_mode == NavigationViewPaneDisplayMode::Top {
            return false;
        }
        self.is_pane_open
            && matches!(
                self.display_mode,
                NavigationViewDisplayMode::Compact | NavigationViewDisplayMode::Minimal
            )
    }

    /// 当前是否有任一瞬态浮层（Overlay / Flyout / 溢出菜单）处于打开态。
    #[must_use]
    pub fn has_open_transient_surface(&self, desc: &NavigationViewDesc) -> bool {
        self.is_overlay_open(desc)
            || self.open_flyout_parent_id.is_some()
            || self.overflow_menu_open
    }

    /// 关闭所有瞬态浮层（在选中叶子节点后自动收起 Overlay / Flyout / 溢出菜单）。
    fn close_transient_surfaces(&mut self, desc: &NavigationViewDesc) {
        self.open_flyout_parent_id = None;
        self.overflow_menu_open = false;
        self.overflow_scroll_y = 0.0;
        self.flyout_scroll_y = 0.0;
        if self.is_overlay_open(desc) {
            self.set_pane_open(false, desc);
        }
    }

    /// 窗格目标宽度。
    #[must_use]
    fn target_pane_width(&self, desc: &NavigationViewDesc) -> f32 {
        if desc.pane_display_mode == NavigationViewPaneDisplayMode::Top {
            return desc.rect.width();
        }
        match self.display_mode {
            NavigationViewDisplayMode::Expanded => {
                if self.is_pane_open {
                    desc.open_pane_length
                } else {
                    desc.compact_pane_length
                }
            }
            NavigationViewDisplayMode::Compact => desc.compact_pane_length,
            NavigationViewDisplayMode::Minimal => 0.0,
        }
    }

    /// 处理指针按下（命中行激活、外部点击轻闭浮层）。
    pub fn handle_pointer_down(
        &mut self,
        desc: &NavigationViewDesc,
        layout: &NavigationViewLayout,
        pos: Vec2,
    ) -> bool {
        // 1. 优先命中子菜单 Flyout。
        if let Some(flyout_r) = layout.flyout_rect {
            if flyout_r.contains_point(pos) {
                for row in &layout.flyout_rows {
                    if row.rect.contains_point(pos) {
                        if let Some(id) = row.item_id() {
                            return self.invoke_item(desc, id);
                        }
                    }
                }
                return true;
            }
            // 点击 Flyout 外部自动轻闭。
            self.open_flyout_parent_id = None;
            return true;
        }

        // 2. 优先命中 Top 溢出下拉菜单。
        if let Some(popup_r) = layout.overflow_popup_rect {
            if popup_r.contains_point(pos) {
                for row in &layout.overflow_rows {
                    if row.rect.contains_point(pos) {
                        if let Some(id) = row.item_id() {
                            return self.invoke_item(desc, id);
                        }
                    }
                }
                return true;
            }
            self.overflow_menu_open = false;
            return true;
        }

        // 3. Overlay 浮层外部点击轻闭。
        if let Some(overlay_r) = layout.overlay_rect {
            if !overlay_r.contains_point(pos) {
                self.set_pane_open(false, desc);
                return true;
            }
        }

        // 4. 命中内置按钮与搜索槽位。
        if layout
            .back_button_rect
            .is_some_and(|r| r.contains_point(pos))
        {
            return self.invoke_item(desc, NAVIGATION_VIEW_BACK_BUTTON_ID);
        }
        if layout
            .pane_toggle_rect
            .is_some_and(|r| r.contains_point(pos))
        {
            return self.invoke_item(desc, NAVIGATION_VIEW_PANE_TOGGLE_ID);
        }
        if layout
            .overflow_button_rect
            .is_some_and(|r| r.contains_point(pos))
        {
            return self.invoke_item(desc, NAVIGATION_VIEW_OVERFLOW_BUTTON_ID);
        }
        if layout.search_rect.is_some_and(|r| r.contains_point(pos)) {
            return self.invoke_item(desc, NAVIGATION_VIEW_SEARCH_BUTTON_ID);
        }

        // 4.5 命中 Left 窗格菜单区叠加滚动条（优先于下方菜单行：滑块启动拖拽，轨道翻页）。
        if let Some(bar) = desc.menu_scrollbar_desc(layout, self, false) {
            if bar.is_visible() {
                if bar.thumb_rect().contains_point(pos) {
                    self.scroll_max = bar.max_offset();
                    self.scrollbar_drag = Some((pos.y, self.scroll_offset));
                    self.scrollbar_hovered = true;
                    return true;
                }
                if let Some(paged) = bar.jump_offset_for_track_click(pos) {
                    self.scroll_max = bar.max_offset();
                    self.scroll_offset = paged;
                    self.scrollbar_hovered = true;
                    return true;
                }
            }
        }

        // 5. 命中主菜单与页脚条目：主菜单行仅在主菜单视口内参与命中，防止滚出视口的行抢占页脚点击。
        let in_menu_viewport = layout.is_top || layout.menu_viewport_rect.contains_point(pos);
        for row in &layout.rows {
            let is_main_menu_row = matches!(row.kind, NavigationViewRowKind::Item { .. });
            if is_main_menu_row && !in_menu_viewport {
                continue;
            }
            if row.rect.contains_point(pos) {
                if let Some(id) = row.item_id() {
                    // 对齐 WinUI 3：仅键盘导航显示焦点环，鼠标点击不常驻键盘焦点框。
                    self.focused_item_id = None;
                    return self.invoke_item(desc, id);
                }
            }
        }

        false
    }

    /// 处理键盘事件（完整覆盖 Left / Top / Flyout 方向键、Space/Enter、Esc）。
    /// 处理已解析的命令事件（导航上下左右、确认激活、取消关闭浮层）。
    pub fn handle_command(
        &mut self,
        desc: &NavigationViewDesc,
        layout: &NavigationViewLayout,
        id: &CommandId,
    ) -> bool {
        let cmd = id.as_str();
        if self.search_focused {
            if cmd == unbound_input::commands::builtin_commands::NAV_CANCEL {
                if self.search_box.is_composing() {
                    return self.reduce_search_text(TextInputEvent::ImeCancel).changed;
                }
                if !self.search_box.query().is_empty() {
                    self.set_search_query("");
                    self.events.push(NavigationViewEvent::SearchRequested {
                        query: String::new(),
                    });
                    return true;
                }
                self.search_focused = false;
                self.search_box.focused = false;
                return true;
            }
            return false;
        }

        if cmd == unbound_input::commands::builtin_commands::NAV_CANCEL {
            if let Some(parent_id) = self.open_flyout_parent_id.take() {
                self.focused_item_id = Some(parent_id);
                return true;
            }
            if self.overflow_menu_open {
                self.overflow_menu_open = false;
                self.focused_item_id = Some(NAVIGATION_VIEW_OVERFLOW_BUTTON_ID);
                return true;
            }
            if self.is_overlay_open(desc) {
                self.set_pane_open(false, desc);
                return true;
            }
            return false;
        }

        let active_rows: &[NavigationViewRow] = if layout.flyout_rect.is_some() {
            &layout.flyout_rows
        } else if layout.overflow_popup_rect.is_some() {
            &layout.overflow_rows
        } else {
            &layout.rows
        };

        let focusable_ids: Vec<u64> = active_rows
            .iter()
            .filter(|row| row.is_enabled())
            .filter_map(NavigationViewRow::item_id)
            .collect();
        if focusable_ids.is_empty() {
            return false;
        }

        let in_flyout = layout.flyout_rect.is_some() || layout.overflow_popup_rect.is_some();
        let is_top_bar = layout.is_top && !in_flyout;

        let step: Option<isize> = if !is_top_bar && cmd == unbound_input::commands::builtin_commands::NAV_UP {
            Some(-1)
        } else if !is_top_bar && cmd == unbound_input::commands::builtin_commands::NAV_DOWN {
            Some(1)
        } else if is_top_bar && cmd == unbound_input::commands::builtin_commands::NAV_LEFT {
            Some(-1)
        } else if is_top_bar && cmd == unbound_input::commands::builtin_commands::NAV_RIGHT {
            Some(1)
        } else {
            None
        };

        if let Some(delta) = step {
            let current_idx = self
                .focused_item_id
                .or(self.selected_item_id)
                .and_then(|id| focusable_ids.iter().position(|&cand| cand == id));
            let next_idx = match current_idx {
                Some(idx) => {
                    let len = focusable_ids.len() as isize;
                    ((idx as isize + delta).rem_euclid(len)) as usize
                }
                None => 0,
            };
            self.focused_item_id = Some(focusable_ids[next_idx]);
            return true;
        }

        if cmd == unbound_input::commands::builtin_commands::NAV_CONFIRM {
            let target = self
                .focused_item_id
                .filter(|id| focusable_ids.contains(id))
                .or_else(|| focusable_ids.first().copied());
            if let Some(id) = target {
                let invoked = self.invoke_item(desc, id);
                if is_top_bar && self.open_flyout_parent_id == Some(id) {
                    if let Some(first_child) = desc.find_item(id).and_then(|parent| {
                        parent.children.iter().find_map(|c| match c {
                            NavigationViewMenuItem::Item(it) if it.is_enabled => Some(it.id),
                            _ => None,
                        })
                    }) {
                        self.focused_item_id = Some(first_child);
                    }
                }
                return invoked;
            }
        }

        false
    }

    pub fn handle_key_down(
        &mut self,
        desc: &NavigationViewDesc,
        layout: &NavigationViewLayout,
        chord: KeyChord,
    ) -> bool {
        // shortcut-gate: allow: 兼容旧版直接按键调用，UiWidget::reduce 已收编至 CommandId
        let KeyName::Named(name) = chord.key else {
            return false;
        };

        // 搜索框聚焦态下优先处理 Backspace / Delete / Escape（IME 取消 -> 清空 -> 失焦）。
        if self.search_focused {
            match name {
                "Backspace" => {
                    let ev = if chord.ctrl {
                        TextInputEvent::DeleteWordBack
                    } else {
                        TextInputEvent::Backspace
                    };
                    return self.reduce_search_text(ev).changed;
                }
                "Delete" => {
                    let ev = if chord.ctrl {
                        TextInputEvent::DeleteWordForward
                    } else {
                        TextInputEvent::Delete
                    };
                    return self.reduce_search_text(ev).changed;
                }
                "Escape" => {
                    if self.search_box.is_composing() {
                        return self.reduce_search_text(TextInputEvent::ImeCancel).changed;
                    }
                    if !self.search_box.query().is_empty() {
                        self.set_search_query("");
                        self.events.push(NavigationViewEvent::SearchRequested {
                            query: String::new(),
                        });
                        return true;
                    }
                    self.search_focused = false;
                    self.search_box.focused = false;
                    return true;
                }
                "Space" => return false,
                _ => {}
            }
        }

        // Esc 优先关闭 Flyout / 溢出菜单 / Overlay 浮层。
        if name == "Escape" {
            if let Some(parent_id) = self.open_flyout_parent_id.take() {
                self.focused_item_id = Some(parent_id);
                return true;
            }
            if self.overflow_menu_open {
                self.overflow_menu_open = false;
                self.focused_item_id = Some(NAVIGATION_VIEW_OVERFLOW_BUTTON_ID);
                return true;
            }
            if self.is_overlay_open(desc) {
                self.set_pane_open(false, desc);
                return true;
            }
            return false;
        }

        // 确定当前焦点导航范围（Flyout / 溢出菜单优先于主窗格）。
        let active_rows: &[NavigationViewRow] = if layout.flyout_rect.is_some() {
            &layout.flyout_rows
        } else if layout.overflow_popup_rect.is_some() {
            &layout.overflow_rows
        } else {
            &layout.rows
        };

        let focusable_ids: Vec<u64> = active_rows
            .iter()
            .filter(|row| row.is_enabled())
            .filter_map(NavigationViewRow::item_id)
            .collect();
        if focusable_ids.is_empty() {
            return false;
        }

        let in_flyout = layout.flyout_rect.is_some() || layout.overflow_popup_rect.is_some();
        let is_top_bar = layout.is_top && !in_flyout;

        let step: Option<isize> = match (is_top_bar, name) {
            (false, "ArrowUp") => Some(-1),
            (false, "ArrowDown") => Some(1),
            (true, "ArrowLeft") => Some(-1),
            (true, "ArrowRight") => Some(1),
            _ => None,
        };

        if let Some(delta) = step {
            let current_idx = self
                .focused_item_id
                .or(self.selected_item_id)
                .and_then(|id| focusable_ids.iter().position(|&cand| cand == id));
            let next_idx = match current_idx {
                Some(idx) => {
                    let len = focusable_ids.len() as isize;
                    ((idx as isize + delta).rem_euclid(len)) as usize
                }
                None => 0,
            };
            self.focused_item_id = Some(focusable_ids[next_idx]);
            return true;
        }

        if name == "Enter" || name == "Space" {
            let target = self
                .focused_item_id
                .filter(|id| focusable_ids.contains(id))
                .or_else(|| focusable_ids.first().copied());
            if let Some(id) = target {
                let invoked = self.invoke_item(desc, id);
                // Top 模式下展开子菜单 Flyout 时自动将焦点移入首项。
                if is_top_bar && self.open_flyout_parent_id == Some(id) {
                    if let Some(first_child) = desc.find_item(id).and_then(|parent| {
                        parent.children.iter().find_map(|c| match c {
                            NavigationViewMenuItem::Item(it) if it.is_enabled => Some(it.id),
                            _ => None,
                        })
                    }) {
                        self.focused_item_id = Some(first_child);
                    }
                }
                return invoked;
            }
        }

        false
    }
}

/// 导航视图的纯配置与布局描述符（对齐 WinUI `NavigationView` 全部公开属性）。
#[derive(Clone, Debug, PartialEq)]
pub struct NavigationViewDesc {
    /// 整个导航壳占用的视口矩形。
    pub rect: Rect,
    /// 期望窗格显示模式。
    pub pane_display_mode: NavigationViewPaneDisplayMode,
    /// 展开窗格宽度（默认 320）。
    pub open_pane_length: f32,
    /// 紧凑图标轨宽度（默认 48）。
    pub compact_pane_length: f32,
    /// `Auto` 模式下进入 `Compact` 的最小窗口宽度（默认 640）。
    pub compact_mode_threshold_width: f32,
    /// `Auto` 模式下进入 `Expanded` 的最小窗口宽度（默认 1008）。
    pub expanded_mode_threshold_width: f32,
    /// 窗格初始或受控开关状态。
    pub is_pane_open: bool,
    /// 是否显示内置汉堡折叠按钮（托管给 `TitleBar` 时设为 `false`）。
    pub is_pane_toggle_button_visible: bool,
    /// 内置返回按钮可见性（托管给 `TitleBar` 时设为 `Collapsed`）。
    pub is_back_button_visible: NavigationViewBackButtonVisible,
    /// 返回按钮是否可点击。
    pub is_back_enabled: bool,
    /// 是否显示底部内置 `Settings` 项。
    pub is_settings_visible: bool,
    /// 是否启用自定义标题栏顶部自动留白避让。
    pub is_title_bar_auto_padding_enabled: bool,
    /// 非 Minimal 模式下是否始终显示顶部 `Header` 页标题区。
    pub always_show_header: bool,
    /// 顶部模式溢出按钮标签样式。
    pub overflow_label_mode: NavigationViewOverflowLabelMode,
    /// 窗格标题（紧邻汉堡按钮右侧显示）。
    pub pane_title: Option<String>,
    /// 窗格头部自定义标签（紧邻 `pane_title` 显示）。
    pub pane_header_label: Option<String>,
    /// 窗格中部自由内容区标签。
    pub pane_custom_content_label: Option<String>,
    /// 窗格底部自由内容区标签。
    pub pane_footer_label: Option<String>,
    /// 页面主标题（渲染在内容区顶部 52px 页头中）。
    pub header: Option<String>,
    /// 是否显示内置 `AutoSuggestBox` 搜索槽位。
    pub show_auto_suggest_box: bool,
    /// 搜索框占位文本。
    pub auto_suggest_placeholder: String,
    /// 主导航菜单项列表（支持 `Item` / `Header` / `Separator` 与多级嵌套）。
    pub menu_items: Vec<NavigationViewMenuItem>,
    /// 底部固定导航项列表（位于 `Settings` 之前）。
    pub footer_menu_items: Vec<NavigationViewMenuItem>,
    /// 初始或受控选中条目标识。
    pub selected_item_id: Option<u64>,
    /// 当前指针悬停条目标识。
    pub hovered_item_id: Option<u64>,
    /// Left 窗格菜单区滚动条可见性策略（默认 [`ScrollBarVisibility::Auto`]）。
    pub scrollbar_visibility: ScrollBarVisibility,
    /// 是否跳过右侧内容区背景与边框绘制以直接透出底层 Mica（默认 `false`）。
    pub transparent_content: bool,
    /// 无障碍标签。
    pub label: String,
    /// 基础绘制深度。
    pub z: u16,
    /// 可选局部表面材质覆写逃生舱（ADR-0085；作用于 Overlay 浮层，亦可用于常驻侧栏显式覆写）。
    pub surface_override: Option<SurfaceOverride>,
}

impl NavigationViewDesc {
    /// 递归收集可选导航项的顺序、深度与分区（主菜单 / 页脚）。
    fn collect_transition_entries(
        items: &[NavigationViewMenuItem],
        depth: usize,
        is_footer: bool,
        out: &mut Vec<(u64, usize, bool)>,
    ) {
        for entry in items {
            if let NavigationViewMenuItem::Item(item) = entry {
                out.push((item.id, depth, is_footer));
                if !item.children.is_empty() {
                    Self::collect_transition_entries(&item.children, depth + 1, is_footer, out);
                }
            }
        }
    }

    /// 根据当前导航栏布局模式与新旧选中项标识自动推导内容转场方向。
    ///
    /// - 首次出现（`previous_id == None`）返回 [`NavigationTransitionInfo::Entrance`]；
    /// - 选中项未变化返回 [`NavigationTransitionInfo::Suppress`]；
    /// - 顶部导航（[`NavigationViewPaneDisplayMode::Top`]）按扁平索引差推导
    ///   [`NavigationTransitionInfo::SlideFromRight`] / [`NavigationTransitionInfo::SlideFromLeft`]；
    /// - 侧边导航（`Auto` / `Left` / `LeftCompact` / `LeftMinimal`）在同级同分区条目间推导
    ///   [`NavigationTransitionInfo::SlideFromBottom`] / [`NavigationTransitionInfo::SlideFromTop`]，
    ///   跨层级或跨主菜单与页脚/`Settings` 分区时返回 [`NavigationTransitionInfo::Entrance`] 微升。
    #[must_use]
    pub fn infer_transition(
        &self,
        previous_id: Option<u64>,
        next_id: u64,
    ) -> NavigationTransitionInfo {
        if previous_id == Some(next_id) {
            return NavigationTransitionInfo::Suppress;
        }
        let Some(prev_id) = previous_id else {
            return NavigationTransitionInfo::Entrance;
        };

        let mut entries = Vec::new();
        Self::collect_transition_entries(&self.menu_items, 0, false, &mut entries);
        Self::collect_transition_entries(&self.footer_menu_items, 0, true, &mut entries);
        if self.is_settings_visible {
            entries.push((NAVIGATION_VIEW_SETTINGS_ID, 0, true));
        }

        let prev_pos = entries.iter().position(|(id, _, _)| *id == prev_id);
        let next_pos = entries.iter().position(|(id, _, _)| *id == next_id);
        let (Some(prev_idx), Some(next_idx)) = (prev_pos, next_pos) else {
            return NavigationTransitionInfo::Entrance;
        };

        if self.pane_display_mode == NavigationViewPaneDisplayMode::Top {
            return infer_horizontal_transition(Some(prev_idx), next_idx);
        }

        let (_, prev_depth, prev_footer) = entries[prev_idx];
        let (_, next_depth, next_footer) = entries[next_idx];
        if prev_depth == next_depth && prev_footer == next_footer {
            infer_vertical_transition(Some(prev_idx), next_idx)
        } else {
            NavigationTransitionInfo::Entrance
        }
    }

    /// 创建默认 `NavigationViewDesc`（对齐 WinUI 3 官方默认值）。
    #[must_use]
    pub fn new(rect: Rect, menu_items: Vec<NavigationViewMenuItem>) -> Self {
        Self {
            rect,
            pane_display_mode: NavigationViewPaneDisplayMode::Auto,
            open_pane_length: NAVIGATION_VIEW_OPEN_PANE_LENGTH,
            compact_pane_length: NAVIGATION_VIEW_COMPACT_PANE_LENGTH,
            compact_mode_threshold_width: NAVIGATION_VIEW_COMPACT_THRESHOLD_WIDTH,
            expanded_mode_threshold_width: NAVIGATION_VIEW_EXPANDED_THRESHOLD_WIDTH,
            is_pane_open: true,
            is_pane_toggle_button_visible: true,
            is_back_button_visible: NavigationViewBackButtonVisible::Auto,
            is_back_enabled: false,
            is_settings_visible: true,
            is_title_bar_auto_padding_enabled: false,
            always_show_header: true,
            overflow_label_mode: NavigationViewOverflowLabelMode::MoreLabel,
            pane_title: None,
            pane_header_label: None,
            pane_custom_content_label: None,
            pane_footer_label: None,
            header: None,
            show_auto_suggest_box: false,
            auto_suggest_placeholder: "Search".to_owned(),
            menu_items,
            footer_menu_items: Vec::new(),
            selected_item_id: None,
            hovered_item_id: None,
            scrollbar_visibility: ScrollBarVisibility::Auto,
            transparent_content: false,
            label: "NavigationView".to_owned(),
            z: 610,
            surface_override: None,
        }
    }

    /// 设置窗格显示模式。
    #[must_use]
    pub const fn pane_display_mode(mut self, mode: NavigationViewPaneDisplayMode) -> Self {
        self.pane_display_mode = mode;
        self
    }

    /// 附加局部表面材质覆写逃生舱（ADR-0085）。
    #[must_use]
    pub const fn with_surface_override(mut self, surface_override: SurfaceOverride) -> Self {
        self.surface_override = Some(surface_override);
        self
    }

    /// 设置展开窗格宽度。
    #[must_use]
    pub const fn open_pane_length(mut self, width: f32) -> Self {
        self.open_pane_length = width;
        self
    }

    /// 设置紧凑图标轨宽度。
    #[must_use]
    pub const fn compact_pane_length(mut self, width: f32) -> Self {
        self.compact_pane_length = width;
        self
    }

    /// 设置窗格开关态。
    #[must_use]
    pub const fn is_pane_open(mut self, open: bool) -> Self {
        self.is_pane_open = open;
        self
    }

    /// 设置内置汉堡按钮可见性。
    #[must_use]
    pub const fn is_pane_toggle_button_visible(mut self, visible: bool) -> Self {
        self.is_pane_toggle_button_visible = visible;
        self
    }

    /// 设置内置返回按钮可见性。
    #[must_use]
    pub const fn is_back_button_visible(
        mut self,
        visible: NavigationViewBackButtonVisible,
    ) -> Self {
        self.is_back_button_visible = visible;
        self
    }

    /// 设置返回按钮启用态。
    #[must_use]
    pub const fn is_back_enabled(mut self, enabled: bool) -> Self {
        self.is_back_enabled = enabled;
        self
    }

    /// 设置内置 `Settings` 项可见性。
    #[must_use]
    pub const fn is_settings_visible(mut self, visible: bool) -> Self {
        self.is_settings_visible = visible;
        self
    }

    /// 设置是否跳过右侧内容区外框绘制以直接透出底层 Mica（默认 `false`）。
    #[must_use]
    pub const fn with_transparent_content(mut self, transparent: bool) -> Self {
        self.transparent_content = transparent;
        self
    }

    /// 设置页头标题。
    #[must_use]
    pub fn header(mut self, header: impl Into<String>) -> Self {
        self.header = Some(header.into());
        self
    }

    /// 设置窗格标题。
    #[must_use]
    pub fn pane_title(mut self, title: impl Into<String>) -> Self {
        self.pane_title = Some(title.into());
        self
    }

    /// 设置顶部溢出按钮的标签形态（`More` 文字或纯三点图标）。
    #[must_use]
    pub const fn overflow_label_mode(mut self, mode: NavigationViewOverflowLabelMode) -> Self {
        self.overflow_label_mode = mode;
        self
    }

    /// 设置内置搜索框开关与占位符。
    #[must_use]
    pub fn with_auto_suggest_box(mut self, placeholder: impl Into<String>) -> Self {
        self.show_auto_suggest_box = true;
        self.auto_suggest_placeholder = placeholder.into();
        self
    }

    /// 设置底部固定导航项。
    #[must_use]
    pub fn footer_menu_items(mut self, items: Vec<NavigationViewMenuItem>) -> Self {
        self.footer_menu_items = items;
        self
    }

    /// 设置受控选中项。
    #[must_use]
    pub const fn selected_item(mut self, item_id: Option<u64>) -> Self {
        self.selected_item_id = item_id;
        self
    }

    /// 设置当前悬停项。
    #[must_use]
    pub const fn hovered_item(mut self, item_id: Option<u64>) -> Self {
        self.hovered_item_id = item_id;
        self
    }

    /// 设置 Left 窗格菜单区滚动条可见性策略。
    #[must_use]
    pub const fn scrollbar_visibility(mut self, visibility: ScrollBarVisibility) -> Self {
        self.scrollbar_visibility = visibility;
        self
    }

    /// 构造 Left 窗格菜单区的垂直按需叠加滚动条描述符。
    ///
    /// `Top` 模式（水平溢出走溢出按钮）与 `Minimal` 关闭态返回 `None`。
    #[must_use]
    pub fn menu_scrollbar_desc(
        &self,
        layout: &NavigationViewLayout,
        state: &NavigationViewState,
        disabled: bool,
    ) -> Option<ScrollBarDesc> {
        if layout.is_top
            || (layout.display_mode == NavigationViewDisplayMode::Minimal && !state.is_pane_open)
        {
            return None;
        }
        let active_z = if layout.overlay_rect.is_some() {
            self.z + 22
        } else {
            self.z + 2
        };
        // 对齐 WinUI 3 `MenuItemsScrollViewer` 铺满 `PaneContentGrid` 宽度：
        // 滚动条宿主右缘直接对齐 `active_pane_rect.max().x`，不再受 `NAVIGATION_VIEW_PANE_PADDING` 二次内缩。
        let active_pane_rect = layout.overlay_rect.unwrap_or(layout.pane_rect);
        let scrollbar_host_rect = Rect::new(
            active_pane_rect.origin.x,
            layout.menu_viewport_rect.origin.y,
            active_pane_rect.width(),
            layout.menu_viewport_rect.height(),
        );
        let mut bar = ScrollBarDesc::vertical(
            scrollbar_host_rect,
            layout.menu_content_height,
            state.scroll_offset,
        );
        // 紧凑折叠态（`pane_expand_progress <= 0.01`）在 `Auto` 策略下默认隐藏滚动条，
        // 保持 48px 图标轨洁净；仅在指针悬停窗格/滚动条、正在拖拽或近期滚轮滚动时按需显现。
        let is_compact_collapsed = layout.pane_expand_progress <= 0.01;
        let compact_revealed = state.pane_hovered
            || state.scrollbar_hovered
            || state.scrollbar_drag.is_some()
            || state.scrollbar_recent_scroll_timer > 0.0;
        bar.visibility = match self.scrollbar_visibility {
            ScrollBarVisibility::Auto if is_compact_collapsed && !compact_revealed => {
                ScrollBarVisibility::Hidden
            }
            other => other,
        };
        bar.z = active_z + 6;
        bar.layer = CONTROL_LAYER;
        bar.hovered = state.scrollbar_hovered;
        bar.dragging = state.scrollbar_drag.is_some();
        bar.disabled = disabled;
        Some(bar)
    }

    /// 设置无障碍标签。
    #[must_use]
    pub fn label(mut self, label: impl Into<String>) -> Self {
        self.label = label.into();
        self
    }

    /// 根据视口宽度解析当前实际生效的 [`NavigationViewDisplayMode`]。
    #[must_use]
    pub fn resolve_display_mode(&self, viewport_width: f32) -> NavigationViewDisplayMode {
        match self.pane_display_mode {
            NavigationViewPaneDisplayMode::Left | NavigationViewPaneDisplayMode::Top => {
                NavigationViewDisplayMode::Expanded
            }
            NavigationViewPaneDisplayMode::LeftCompact => NavigationViewDisplayMode::Compact,
            NavigationViewPaneDisplayMode::LeftMinimal => NavigationViewDisplayMode::Minimal,
            NavigationViewPaneDisplayMode::Auto => {
                if viewport_width >= self.expanded_mode_threshold_width {
                    NavigationViewDisplayMode::Expanded
                } else if viewport_width > self.compact_mode_threshold_width {
                    NavigationViewDisplayMode::Compact
                } else {
                    NavigationViewDisplayMode::Minimal
                }
            }
        }
    }

    /// 在主菜单树与页脚中递归查找指定 ID 的导航项。
    #[must_use]
    pub fn find_item(&self, item_id: u64) -> Option<&NavigationViewItem> {
        fn search(items: &[NavigationViewMenuItem], target: u64) -> Option<&NavigationViewItem> {
            for entry in items {
                if let NavigationViewMenuItem::Item(item) = entry {
                    if item.id == target {
                        return Some(item);
                    }
                    if let Some(found) = search(&item.children, target) {
                        return Some(found);
                    }
                }
            }
            None
        }
        search(&self.menu_items, item_id).or_else(|| search(&self.footer_menu_items, item_id))
    }

    /// 返回从根到目标项的祖先标识链（包含目标自身），供折叠态祖先选中回退使用。
    #[must_use]
    pub fn ancestor_chain(&self, target_id: u64) -> Option<Vec<u64>> {
        fn walk(items: &[NavigationViewMenuItem], target: u64, path: &mut Vec<u64>) -> bool {
            for entry in items {
                if let NavigationViewMenuItem::Item(item) = entry {
                    path.push(item.id);
                    if item.id == target || walk(&item.children, target, path) {
                        return true;
                    }
                    path.pop();
                }
            }
            false
        }
        let mut path = Vec::new();
        if walk(&self.menu_items, target_id, &mut path) {
            Some(path)
        } else {
            None
        }
    }

    /// 求解完整导航壳的几何布局（支持全部 5 种 `PaneDisplayMode`、层级、滚动、溢出与 Flyout）。
    #[must_use]
    pub fn compute_layout(&self, state: &NavigationViewState) -> NavigationViewLayout {
        let mut layout = NavigationViewLayout::default();
        let rect = self.rect;
        let is_top = self.pane_display_mode == NavigationViewPaneDisplayMode::Top;
        let display_mode = self.resolve_display_mode(rect.width());
        layout.display_mode = display_mode;
        layout.is_top = is_top;

        let top_pad = if self.is_title_bar_auto_padding_enabled {
            32.0
        } else {
            0.0
        };
        let back_visible = match self.is_back_button_visible {
            NavigationViewBackButtonVisible::Collapsed => false,
            NavigationViewBackButtonVisible::Visible | NavigationViewBackButtonVisible::Auto => {
                true
            }
        };

        if is_top {
            self.layout_top_mode(state, &mut layout, top_pad, back_visible);
            return layout;
        }

        let is_overlay = state.is_pane_open
            && matches!(
                display_mode,
                NavigationViewDisplayMode::Compact | NavigationViewDisplayMode::Minimal
            );
        layout.is_overlay = is_overlay;

        let base_pane_w = match display_mode {
            NavigationViewDisplayMode::Expanded => {
                if state.animations_enabled {
                    state
                        .pane_width_spring
                        .value
                        .clamp(self.compact_pane_length, self.open_pane_length)
                } else if state.is_pane_open {
                    self.open_pane_length
                } else {
                    self.compact_pane_length
                }
            }
            // Compact 展开时窗格是浮在内容之上的覆盖层，内容区不为其让位（WinUI 实测如此）；
            // 折叠态才占 48px 图标轨。
            NavigationViewDisplayMode::Compact => {
                if state.is_pane_open {
                    0.0
                } else {
                    self.compact_pane_length
                }
            }
            NavigationViewDisplayMode::Minimal => 0.0,
        }
        .min(rect.width().max(0.0));

        layout.pane_rect = Rect::new(
            rect.origin.x,
            rect.origin.y + top_pad,
            base_pane_w,
            (rect.height() - top_pad).max(0.0),
        );

        let active_pane_rect = if is_overlay {
            let progress = if state.animations_enabled {
                state.overlay_progress_spring.value.clamp(0.0, 1.0)
            } else {
                1.0
            };
            let overlay_w = (self.open_pane_length * progress).clamp(
                self.compact_pane_length,
                rect.width().max(self.compact_pane_length),
            );
            let ov = Rect::new(
                rect.origin.x,
                rect.origin.y + top_pad,
                overlay_w,
                (rect.height() - top_pad).max(0.0),
            );
            layout.overlay_rect = Some(ov);
            ov
        } else {
            layout.pane_rect
        };

        // 顶部控制按钮（返回键 + 汉堡键）。
        let mut cursor_y = rect.origin.y + top_pad + NAVIGATION_VIEW_PANE_PADDING;
        let header_y = cursor_y + NAVIGATION_VIEW_PANE_HEADER_TOP_INSET;
        if display_mode == NavigationViewDisplayMode::Minimal && !state.is_pane_open {
            let mut btn_x = rect.origin.x + NAVIGATION_VIEW_PANE_PADDING;
            if back_visible {
                layout.back_button_rect = Some(Rect::new(btn_x, header_y, 40.0, 36.0));
                btn_x += 40.0;
            }
            if self.is_pane_toggle_button_visible {
                layout.pane_toggle_rect = Some(Rect::new(btn_x, header_y, 40.0, 36.0));
            }
        } else {
            if back_visible {
                // 返回键贴窗格左缘（参考图箭头中心 x=36.5，即控件原点 + 20.5），
                // 与汉堡键一样宽 40，但不再叠加 `NAVIGATION_VIEW_PANE_PADDING`。
                layout.back_button_rect =
                    Some(Rect::new(active_pane_rect.origin.x, header_y, 40.0, 36.0));
                cursor_y += 40.0;
            }
            if self.is_pane_toggle_button_visible {
                layout.pane_toggle_rect = Some(Rect::new(
                    active_pane_rect.origin.x + NAVIGATION_VIEW_PANE_PADDING,
                    cursor_y + NAVIGATION_VIEW_PANE_HEADER_TOP_INSET,
                    40.0,
                    36.0,
                ));
                cursor_y += 40.0;
            }
        }

        // 右侧页头与圆角内容区容器。
        let content_x = rect.origin.x + base_pane_w;
        let content_w = (rect.width() - base_pane_w).max(0.0);
        let show_header = self.header.is_some()
            && (self.always_show_header || display_mode == NavigationViewDisplayMode::Minimal);
        let header_h = if show_header {
            NAVIGATION_VIEW_HEADER_HEIGHT
        } else {
            0.0
        };
        // WinUI 的页头标题画在内容卡片**内部**顶端，卡片本身仍从控件顶部铺满。
        let content_y = rect.origin.y + top_pad;
        let content_h = (rect.height() - top_pad).max(0.0);
        layout.content_rect = Rect::new(content_x, content_y, content_w, content_h);
        if show_header {
            layout.header_rect = Some(Rect::new(
                content_x,
                content_y + NAVIGATION_VIEW_CONTENT_HEADER_INSET_Y,
                content_w,
                header_h,
            ));
        }
        let pad = if display_mode == NavigationViewDisplayMode::Minimal {
            12.0
        } else {
            24.0
        };
        layout.content_inner_rect = Rect::new(
            content_x + pad,
            content_y + pad,
            (content_w - pad * 2.0).max(0.0),
            (content_h - pad * 2.0).max(0.0),
        );

        // Minimal 关闭态不排布窗格内行。
        if display_mode == NavigationViewDisplayMode::Minimal && !state.is_pane_open {
            layout.pane_expand_progress = 0.0;
            return layout;
        }

        // 依据实际窗格宽度计算动画展开进度 `t`，避免折叠第 0 帧按布尔开关硬切布局。
        let span = self.open_pane_length - self.compact_pane_length;
        let pane_expand_progress = if span > f32::EPSILON {
            ((active_pane_rect.width() - self.compact_pane_length) / span).clamp(0.0, 1.0)
        } else if state.is_pane_open {
            1.0
        } else {
            0.0
        };
        layout.pane_expand_progress = pane_expand_progress;
        let pane_is_collapsed = pane_expand_progress <= 0.01;
        let inner_x = active_pane_rect.origin.x + NAVIGATION_VIEW_PANE_PADDING;
        let inner_w = (active_pane_rect.width() - NAVIGATION_VIEW_PANE_PADDING * 2.0).max(1.0);

        // 可选 AutoSuggestBox 搜索槽位（随窗格宽度平滑过渡，避免第 0 帧瞬切）。
        if self.show_auto_suggest_box {
            let search_h = 32.0;
            let inset_x = NAVIGATION_VIEW_SEARCH_INSET_X * pane_expand_progress;
            let search_x = inner_x + inset_x;
            let search_w = if pane_is_collapsed {
                40.0_f32.min(inner_w)
            } else {
                (inner_w - inset_x * 2.0).max(40.0_f32.min(inner_w))
            };
            layout.search_rect = Some(Rect::new(
                search_x,
                cursor_y + NAVIGATION_VIEW_SEARCH_INSET_Y,
                search_w,
                search_h,
            ));
            cursor_y += search_h + NAVIGATION_VIEW_SEARCH_GAP_AFTER;
        }

        // 计算吸底页脚高度（FooterMenuItems + 可选 Settings）。
        let footer_count = self.footer_menu_items.len() + usize::from(self.is_settings_visible);
        let pitch = NAVIGATION_VIEW_ITEM_HEIGHT + NAVIGATION_VIEW_ITEM_MARGIN_Y * 2.0;
        let footer_h = if footer_count == 0 {
            0.0
        } else {
            8.0 + footer_count as f32 * pitch
        };
        let footer_top =
            (active_pane_rect.max().y - NAVIGATION_VIEW_PANE_PADDING - footer_h).max(cursor_y);
        layout.footer_rect = Rect::new(inner_x, footer_top, inner_w, footer_h);
        layout.menu_viewport_rect =
            Rect::new(inner_x, cursor_y, inner_w, (footer_top - cursor_y).max(0.0));

        // 递归展开主菜单项并应用垂直滚动偏移。
        let mut content_y_cursor = 0.0_f32;
        let mut flat_main: Vec<(NavigationViewRowKind, f32, f32)> = Vec::new();
        self.flatten_menu_items(
            &self.menu_items,
            0,
            pane_is_collapsed,
            state,
            &mut content_y_cursor,
            &mut flat_main,
        );
        layout.menu_content_height = content_y_cursor;

        let scroll = state.scroll_offset.clamp(
            0.0,
            (content_y_cursor - layout.menu_viewport_rect.height()).max(0.0),
        );

        for (kind, local_y, h) in flat_main {
            let row_y = layout.menu_viewport_rect.origin.y + local_y - scroll;
            // WinUI 的分组分隔线横跨整个窗格，不跟随条目内边距。
            let row_r = if matches!(kind, NavigationViewRowKind::Separator { .. }) {
                Rect::new(
                    active_pane_rect.origin.x,
                    row_y,
                    active_pane_rect.width(),
                    h,
                )
            } else {
                Rect::new(inner_x, row_y, inner_w, h)
            };
            if row_r.max().y > layout.menu_viewport_rect.origin.y
                && row_r.origin.y < layout.menu_viewport_rect.max().y
            {
                layout.rows.push(NavigationViewRow { kind, rect: row_r });
            }
        }

        // 吸底固定页脚区（不随主列表滚动）。
        let mut fy = footer_top + 8.0;
        for entry in &self.footer_menu_items {
            let row_r = Rect::new(
                inner_x,
                fy + NAVIGATION_VIEW_ITEM_MARGIN_Y,
                inner_w,
                NAVIGATION_VIEW_ITEM_HEIGHT,
            );
            match entry {
                NavigationViewMenuItem::Item(item) => {
                    layout.rows.push(NavigationViewRow {
                        kind: NavigationViewRowKind::FooterItem { item: item.clone() },
                        rect: row_r,
                    });
                }
                NavigationViewMenuItem::Separator(sep) => {
                    layout.rows.push(NavigationViewRow {
                        kind: NavigationViewRowKind::Separator {
                            opacity: sep.opacity,
                        },
                        rect: Rect::new(inner_x, fy, inner_w, NAVIGATION_VIEW_SEPARATOR_HEIGHT),
                    });
                }
                NavigationViewMenuItem::Header(hdr) => {
                    if !pane_is_collapsed {
                        layout.rows.push(NavigationViewRow {
                            kind: NavigationViewRowKind::Header {
                                content: hdr.content.clone(),
                            },
                            rect: Rect::new(
                                inner_x,
                                fy,
                                inner_w,
                                NAVIGATION_VIEW_SECTION_HEADER_HEIGHT,
                            ),
                        });
                    }
                }
            }
            fy += pitch;
        }
        if self.is_settings_visible {
            layout.rows.push(NavigationViewRow {
                kind: NavigationViewRowKind::Settings,
                rect: Rect::new(
                    inner_x,
                    fy + NAVIGATION_VIEW_ITEM_MARGIN_Y,
                    inner_w,
                    NAVIGATION_VIEW_ITEM_HEIGHT,
                ),
            });
        }

        // Compact 折叠态子菜单 Flyout 定位（防越界翻转）。
        if !state.is_pane_open {
            if let Some(parent_id) = state.open_flyout_parent_id {
                self.layout_submenu_flyout(parent_id, Placement::RightStart, &mut layout);
            }
        }

        layout
    }

    /// 递归扁平化主菜单项。
    fn flatten_menu_items(
        &self,
        items: &[NavigationViewMenuItem],
        depth: usize,
        pane_is_narrow: bool,
        state: &NavigationViewState,
        cursor_y: &mut f32,
        out: &mut Vec<(NavigationViewRowKind, f32, f32)>,
    ) {
        let pitch = NAVIGATION_VIEW_ITEM_HEIGHT + NAVIGATION_VIEW_ITEM_MARGIN_Y * 2.0;
        for entry in items {
            match entry {
                NavigationViewMenuItem::Header(hdr) => {
                    if !pane_is_narrow {
                        out.push((
                            NavigationViewRowKind::Header {
                                content: hdr.content.clone(),
                            },
                            *cursor_y,
                            NAVIGATION_VIEW_SECTION_HEADER_HEIGHT,
                        ));
                        *cursor_y += NAVIGATION_VIEW_SECTION_HEADER_HEIGHT;
                    }
                }
                NavigationViewMenuItem::Separator(sep) => {
                    out.push((
                        NavigationViewRowKind::Separator {
                            opacity: sep.opacity,
                        },
                        *cursor_y,
                        NAVIGATION_VIEW_SEPARATOR_HEIGHT,
                    ));
                    *cursor_y += NAVIGATION_VIEW_SEPARATOR_HEIGHT;
                }
                NavigationViewMenuItem::Item(item) => {
                    let expanded =
                        !pane_is_narrow && item.has_children() && state.is_item_expanded(item.id);
                    out.push((
                        NavigationViewRowKind::Item {
                            item: item.clone(),
                            depth,
                            is_expanded: expanded,
                        },
                        *cursor_y + NAVIGATION_VIEW_ITEM_MARGIN_Y,
                        NAVIGATION_VIEW_ITEM_HEIGHT,
                    ));
                    *cursor_y += pitch;
                    if expanded {
                        self.flatten_menu_items(
                            &item.children,
                            depth + 1,
                            pane_is_narrow,
                            state,
                            cursor_y,
                            out,
                        );
                    }
                }
            }
        }
    }

    /// `Top` 顶部水平导航模式布局（含自动溢出 `...` 按钮与下拉菜单及子菜单 Flyout）。
    fn layout_top_mode(
        &self,
        state: &NavigationViewState,
        layout: &mut NavigationViewLayout,
        top_pad: f32,
        back_visible: bool,
    ) {
        let rect = self.rect;
        let bar_y = rect.origin.y + top_pad;
        layout.pane_expand_progress = 1.0;
        layout.pane_rect = Rect::new(
            rect.origin.x,
            bar_y,
            rect.width(),
            NAVIGATION_VIEW_TOP_PANE_HEIGHT,
        );

        let mut x = rect.origin.x + 8.0;
        let row_y = bar_y + (NAVIGATION_VIEW_TOP_PANE_HEIGHT - NAVIGATION_VIEW_ITEM_HEIGHT) * 0.5;
        if back_visible {
            layout.back_button_rect = Some(Rect::new(x, row_y, 40.0, NAVIGATION_VIEW_ITEM_HEIGHT));
            x += 44.0;
        }

        // 右侧预留搜索框、页脚与 Settings 宽度。
        let mut right_limit = rect.max().x - 8.0;
        if self.is_settings_visible {
            // 顶部模式的 Settings 是「齿轮 + 文字」整块条目（12 + 16 + 8 + 50 + 12 ≈ 98），
            // 不是左侧轨道的纯图标按钮。
            let settings_w = NAVIGATION_VIEW_TOP_FOOTER_WIDTH;
            let settings_r = Rect::new(
                right_limit - settings_w,
                row_y,
                settings_w,
                NAVIGATION_VIEW_ITEM_HEIGHT,
            );
            layout.rows.push(NavigationViewRow {
                kind: NavigationViewRowKind::Settings,
                rect: settings_r,
            });
            right_limit -= settings_w + 4.0;
        }
        if self.show_auto_suggest_box && right_limit - x > 220.0 {
            let sw = 180.0;
            layout.search_rect = Some(Rect::new(right_limit - sw, bar_y + 8.0, sw, 32.0));
            right_limit -= sw + 8.0;
        }

        let overflow_reserve = match self.overflow_label_mode {
            NavigationViewOverflowLabelMode::MoreLabel => 76.0,
            NavigationViewOverflowLabelMode::NoLabel => 44.0,
        };
        layout.menu_viewport_rect = Rect::new(
            x,
            row_y,
            (right_limit - x).max(0.0),
            NAVIGATION_VIEW_ITEM_HEIGHT,
        );

        let mut overflow_items: Vec<NavigationViewItem> = Vec::new();
        let estimate = |item: &NavigationViewItem| -> f32 {
            let chars = item.content.chars().count() as f32;
            if item.icon.is_some() {
                // WinUI 顶部带图标项：左 12 + 图标 16 + 间距 8 + 文字估算 + 右 13（"Home" 恰为 85px）。
                (chars * 9.0 + 49.0).clamp(72.0, 180.0)
            } else {
                (chars * 9.0 + 24.0).clamp(56.0, 180.0)
            }
        };
        let items: Vec<&NavigationViewItem> = self
            .menu_items
            .iter()
            .filter_map(|entry| match entry {
                NavigationViewMenuItem::Item(item) => Some(item),
                _ => None,
            })
            .collect();
        let total_w = items.iter().map(|item| estimate(item) + 4.0).sum::<f32>();
        if !items.is_empty() && x + total_w - 4.0 <= right_limit {
            // 全部条目都放得下：顺序平铺，不出现溢出按钮。
            for item in &items {
                let est_w = estimate(item);
                layout.rows.push(NavigationViewRow {
                    kind: NavigationViewRowKind::Item {
                        item: (*item).clone(),
                        depth: 0,
                        is_expanded: state.open_flyout_parent_id == Some(item.id),
                    },
                    rect: Rect::new(x, row_y, est_w, NAVIGATION_VIEW_ITEM_HEIGHT),
                });
                x += est_w + 4.0;
            }
        } else if !items.is_empty() {
            // WinUI 顶部模式放不下时只保留选中项（保证选中项始终可见），其余收进溢出菜单。
            let selected_id = state.effective_selected_id(self);
            let keep = items
                .iter()
                .position(|item| Some(item.id) == selected_id)
                .unwrap_or(0);
            for (index, item) in items.iter().enumerate() {
                if index == keep {
                    let est_w = estimate(item);
                    layout.rows.push(NavigationViewRow {
                        kind: NavigationViewRowKind::Item {
                            item: (*item).clone(),
                            depth: 0,
                            is_expanded: state.open_flyout_parent_id == Some(item.id),
                        },
                        rect: Rect::new(x, row_y, est_w, NAVIGATION_VIEW_ITEM_HEIGHT),
                    });
                    x += est_w + 4.0;
                } else {
                    overflow_items.push((*item).clone());
                }
            }
        }

        if !overflow_items.is_empty() {
            let ov_btn = Rect::new(
                x.min((right_limit - overflow_reserve).max(rect.origin.x + 8.0)),
                row_y,
                overflow_reserve,
                NAVIGATION_VIEW_ITEM_HEIGHT,
            );
            layout.overflow_button_rect = Some(ov_btn);
            if state.overflow_menu_open {
                let popup_w = 200.0;
                let popup_h = overflow_items.len() as f32 * NAVIGATION_VIEW_ITEM_HEIGHT + 8.0;
                let min_h = (NAVIGATION_VIEW_ITEM_HEIGHT * 3.0 + 8.0).min(popup_h);
                let placed = place_adaptive_popup(
                    ov_btn,
                    Vec2::new(popup_w, popup_h),
                    Vec2::new(popup_w.min(160.0), min_h),
                    rect,
                    Placement::BottomEnd,
                    TOOLTIP_VIEWPORT_MARGIN,
                );
                layout.overflow_popup_rect = Some(placed.rect);
                let inner_w = (placed.rect.width() - 8.0).max(0.0);
                for (idx, item) in overflow_items.into_iter().enumerate() {
                    layout.overflow_rows.push(NavigationViewRow {
                        kind: NavigationViewRowKind::Item {
                            item,
                            depth: 0,
                            is_expanded: false,
                        },
                        rect: Rect::new(
                            placed.rect.origin.x + 4.0,
                            placed.rect.origin.y + 4.0 + idx as f32 * NAVIGATION_VIEW_ITEM_HEIGHT,
                            inner_w,
                            NAVIGATION_VIEW_ITEM_HEIGHT,
                        ),
                    });
                }
            }
        }

        // Top 模式下子菜单 Flyout。
        if let Some(parent_id) = state.open_flyout_parent_id {
            self.layout_submenu_flyout(parent_id, Placement::BottomStart, layout);
        }

        // 下方页头与内容区。
        let show_header = self.header.is_some() && self.always_show_header;
        let header_h = if show_header {
            NAVIGATION_VIEW_HEADER_HEIGHT
        } else {
            0.0
        };
        let after_bar_y = bar_y + NAVIGATION_VIEW_TOP_PANE_HEIGHT;
        if show_header {
            layout.header_rect = Some(Rect::new(
                rect.origin.x,
                after_bar_y,
                rect.width(),
                header_h,
            ));
        }
        let content_y = after_bar_y + header_h;
        let content_h = (rect.max().y - content_y).max(0.0);
        layout.content_rect = Rect::new(rect.origin.x, content_y, rect.width(), content_h);
        layout.content_inner_rect = Rect::new(
            rect.origin.x + 24.0,
            content_y + 24.0,
            (rect.width() - 48.0).max(0.0),
            (content_h - 48.0).max(0.0),
        );
    }

    /// 计算子菜单 Flyout 的防越界矩形及内部子行。
    fn layout_submenu_flyout(
        &self,
        parent_id: u64,
        preferred: Placement,
        layout: &mut NavigationViewLayout,
    ) {
        let Some(parent) = self.find_item(parent_id) else {
            return;
        };
        if parent.children.is_empty() {
            return;
        }
        let Some(anchor) = layout
            .rows
            .iter()
            .find(|row| row.item_id() == Some(parent_id))
            .map(|row| row.rect)
        else {
            return;
        };
        let child_items: Vec<&NavigationViewItem> = parent
            .children
            .iter()
            .filter_map(|m| match m {
                NavigationViewMenuItem::Item(it) => Some(it),
                _ => None,
            })
            .collect();
        if child_items.is_empty() {
            return;
        }
        let flyout_w = 216.0;
        let flyout_h = child_items.len() as f32 * NAVIGATION_VIEW_ITEM_HEIGHT + 8.0;
        let min_h = (NAVIGATION_VIEW_ITEM_HEIGHT * 3.0 + 8.0).min(flyout_h);
        let placed = place_adaptive_popup(
            anchor,
            Vec2::new(flyout_w, flyout_h),
            Vec2::new(flyout_w.min(160.0), min_h),
            self.rect,
            preferred,
            TOOLTIP_VIEWPORT_MARGIN,
        );
        layout.flyout_rect = Some(placed.rect);
        let inner_w = (placed.rect.width() - 8.0).max(0.0);
        for (idx, item) in child_items.into_iter().enumerate() {
            layout.flyout_rows.push(NavigationViewRow {
                kind: NavigationViewRowKind::Item {
                    item: item.clone(),
                    depth: 0,
                    is_expanded: false,
                },
                rect: Rect::new(
                    placed.rect.origin.x + 4.0,
                    placed.rect.origin.y + 4.0 + idx as f32 * NAVIGATION_VIEW_ITEM_HEIGHT,
                    inner_w,
                    NAVIGATION_VIEW_ITEM_HEIGHT,
                ),
            });
        }
    }
}

/// 生成导航行的确定性子控件节点 ID。
#[must_use]
pub const fn navigation_view_row_node(node: u64, item_id: u64) -> u64 {
    node.wrapping_mul(0x2545_F491_4F6C_DD1D) ^ item_id.wrapping_mul(0x9E37_79B9_7F4A_7C15)
}

/// 发射完整的 `NavigationView`（图元、载荷、命中区、AccessKit 语义树与局部毛玻璃请求）。
///
/// 在固定 `desc` 与 `state` 下，跨 24 种 [`ControlState`] 组合产出完全恒定的图元数量。
#[must_use]
pub fn emit_navigation_view(
    node: u64,
    desc: &NavigationViewDesc,
    control: ControlState,
    state: &NavigationViewState,
    text_ctx: &mut TextCtx<'_>,
) -> NavigationViewOutput {
    let layout = desc.compute_layout(state);
    let mut out = WidgetOutput::default();
    let effective_selected = state.effective_selected_id(desc);
    let hovered_id = state.hovered_item_id.or(desc.hovered_item_id);
    let disabled = control.disabled;
    let z = desc.z;

    // 1. 窗格背景：保留占位图元以兼容既有图元索引契约；
    //    按 ADR-0026 与 WinUI 3 规范，非 Overlay 常驻侧栏（`!layout.is_overlay`）默认保持透明
    //    以透出窗口级原生 Mica / MicaAlt，不发射 `SurfaceChrome::panel`；仅当调用方显式指定
    //    `desc.surface_override` 时按覆写语义绘制常驻侧栏底板。
    out.primitives
        .push(surface(layout.pane_rect, 0.0, Token::NONE, z));
    if let Some(surface_override) = desc.surface_override.filter(|_| {
        !layout.is_overlay && layout.pane_rect.width() > 0.0 && layout.pane_rect.height() > 0.0
    }) {
        out.surfaces.push(
            SurfaceChrome::panel(layout.pane_rect, z)
                .with_node(node)
                .with_radius(0.0)
                .with_border_width(0.0)
                .with_override(surface_override),
        );
    }

    // 2. 右侧/下方内容区圆角表面（对齐 Windows 11 LayerFillColorDefault + 1px 描边）；
    //    当 `transparent_content` 为 `true` 时跳过背景与外框绘制，直接透出底层 Mica。
    if !desc.transparent_content {
        let content_radius = if layout.is_top {
            0.0
        } else {
            NAVIGATION_VIEW_CONTENT_CORNER_RADIUS
        };
        out.primitives.push(outlined(
            layout.content_rect,
            content_radius,
            Token::NAV_CONTENT_BG,
            Token::NAV_CONTENT_STROKE,
            1.0,
            0.0,
            z,
        ));
    }

    // 3. 顶部页头标题（若存在）。
    if let (Some(header_r), Some(header_text)) = (layout.header_rect, desc.header.as_deref()) {
        let inset_x = if layout.is_top {
            24.0
        } else {
            NAVIGATION_VIEW_CONTENT_HEADER_INSET_X
        };
        let title_r = Rect::new(
            header_r.origin.x + inset_x,
            header_r.origin.y,
            (header_r.width() - inset_x * 2.0).max(0.0),
            header_r.height(),
        );
        let quads = text_ctx.shape_line_styled(
            header_text,
            title_r,
            28.0,
            600,
            None,
            AlignX::Left,
            AlignY::Middle,
        );
        glyphs(
            &quads,
            if disabled {
                Token::TEXT_DISABLED
            } else {
                Token::TEXT_PRIMARY
            },
            z + 1,
            &mut out.primitives,
            &mut out.payloads,
        );
    }

    // 4. Overlay 浮层面板背景（统一经 SurfaceChrome::panel 解析，ADR-0085；保留 NavigationViewOutput.backdrop 兼容旧调用方）。
    let mut backdrop = None;
    let active_z = if let Some(ov_r) = layout.overlay_rect {
        backdrop = BackdropRequest::acrylic(node, ov_r, unbound_theme::AcrylicPreset::Pane);
        out.surfaces.push(
            SurfaceChrome::panel(ov_r, z + 20)
                .with_node(node)
                .with_radius(NAVIGATION_VIEW_CONTENT_CORNER_RADIUS)
                .with_shadow(NAVIGATION_VIEW_OVERLAY_SHADOW_BLUR)
                .with_override_opt(desc.surface_override),
        );
        z + 22
    } else {
        z + 2
    };

    let active_pane_rect = layout.overlay_rect.unwrap_or(layout.pane_rect);
    let pane_right_edge = active_pane_rect.max().x;
    let pane_t = if layout.is_top {
        1.0
    } else {
        layout.pane_expand_progress
    };

    // 5. 内置返回按钮与汉堡折叠按钮。
    if let Some(back_r) = layout.back_button_rect {
        let back_enabled = !disabled && (desc.is_back_enabled || layout.is_overlay);
        let back_hovered = back_enabled && hovered_id == Some(NAVIGATION_VIEW_BACK_BUTTON_ID);
        out.primitives.push(surface(
            back_r,
            4.0,
            if back_hovered {
                Token::NAV_HOVER
            } else {
                Token::NONE
            },
            active_z,
        ));
        // WinUI 3 的返回键是纯 v 形箭头（参考图墨迹仅 6x10px，无长杆），
        // `\u{E72B}` 在多数图标字体里带长杆，字形与参考不符，故改画箭头几何。
        out.icons.push(IconDrawCommand::centered(
            IconSource::fluent(FluentIcon::Back),
            back_r,
            14.0,
            IconRenderOptions::new(if back_enabled {
                Token::TEXT_PRIMARY
            } else {
                Token::TEXT_DISABLED
            })
            .with_disabled(!back_enabled)
            .with_z(active_z + 1),
        ));
        let key = navigation_view_row_node(node, NAVIGATION_VIEW_BACK_BUTTON_ID);
        let mut a11y = A11yNode::new(Role::Button, "Back", back_r)
            .with_actions(A11yActions::single(A11yAction::Click));
        a11y.disabled = !back_enabled;
        a11y.focusable = back_enabled;
        out.with_sub_control(
            key,
            HitRegion::ui(key, u32::from(active_z) + 2, back_r).with_cursor(CursorKind::Pointer),
            a11y,
            back_enabled,
        );
    }

    if let Some(toggle_r) = layout.pane_toggle_rect {
        let toggle_hovered = !disabled && hovered_id == Some(NAVIGATION_VIEW_PANE_TOGGLE_ID);
        out.primitives.push(surface(
            toggle_r,
            4.0,
            if disabled {
                Token::CONTROL_DISABLED_BG
            } else if toggle_hovered {
                Token::NAV_HOVER
            } else {
                Token::NONE
            },
            active_z,
        ));
        let hamburger_x = toggle_r.origin.x + (toggle_r.width() - 14.0) * 0.5;
        let base_y = toggle_r.origin.y + (toggle_r.height() - 10.0) * 0.5;
        let bar_ink = if disabled {
            Token::TEXT_DISABLED
        } else {
            Token::TEXT_PRIMARY
        };
        for dy in [0.0_f32, 4.5, 9.0] {
            out.primitives.push(surface(
                Rect::new(hamburger_x, base_y + dy, 14.0, 1.0),
                0.0,
                bar_ink,
                active_z + 1,
            ));
        }
        // 紧邻汉堡按钮右侧绘制 PaneTitle（随窗格展开进度平滑淡出/淡入并受右缘裁剪）。
        if !layout.is_top && pane_t > 0.01 {
            if let Some(title) = desc.pane_title.as_deref() {
                let title_x = toggle_r.max().x + NAVIGATION_VIEW_PANE_TITLE_INSET_X;
                let max_right = (pane_right_edge - NAVIGATION_VIEW_PANE_PADDING).max(title_x);
                let pt_r = Rect::new(
                    title_x,
                    toggle_r.origin.y,
                    (desc.open_pane_length - 64.0).max(0.0),
                    toggle_r.height(),
                );
                let pt_quads = text_ctx.shape_line_styled(
                    title,
                    pt_r,
                    14.0,
                    600,
                    None,
                    AlignX::Left,
                    AlignY::Middle,
                );
                let clipped = clip_quads_to_right_edge(&pt_quads, max_right);
                let start = out.primitives.len();
                glyphs(
                    &clipped,
                    bar_ink,
                    active_z + 1,
                    &mut out.primitives,
                    &mut out.payloads,
                );
                apply_opacity_since(&mut out.primitives, start, pane_t);
            }
        }
        let key = navigation_view_row_node(node, NAVIGATION_VIEW_PANE_TOGGLE_ID);
        let mut a11y = A11yNode::new(Role::Button, "Toggle navigation", toggle_r)
            .expanded(state.is_pane_open)
            .with_actions(A11yActions::from_iter([
                A11yAction::Click,
                A11yAction::Focus,
                if state.is_pane_open {
                    A11yAction::Collapse
                } else {
                    A11yAction::Expand
                },
            ]));
        a11y.disabled = disabled;
        a11y.focusable = !disabled;
        out.with_sub_control(
            key,
            HitRegion::ui(key, u32::from(active_z) + 2, toggle_r).with_cursor(CursorKind::Pointer),
            a11y,
            !disabled,
        );
    }

    // 6. 可选 AutoSuggestBox 搜索槽位（搜索图标锚定在左侧 48px 紧凑列固定偏移，0px 位移）。
    if let Some(search_r) = layout.search_rect {
        let is_compact_icon = !layout.is_top && pane_t <= 0.01;
        let box_start = out.primitives.len();
        out.primitives.push(outlined(
            search_r,
            4.0,
            if is_compact_icon {
                Token::NONE
            } else {
                Token::INPUT_BG
            },
            if is_compact_icon {
                Token::NONE
            } else if state.search_focused {
                Token::PRIMARY
            } else {
                // WinUI 的 TextBox 描边是 `TextControlElevationBorderBrush`（顶浅底深的
                // 竖向渐变），统一形状由 `CONTROL_STROKE` 承担；用 `CARD_BORDER`
                // 会得到四边同色的深灰框，与参考图顶 229 / 底 134 不符。
                Token::CONTROL_STROKE
            },
            if is_compact_icon { 0.0 } else { 1.0 },
            0.0,
            active_z,
        ));
        if !is_compact_icon && !layout.is_top {
            apply_opacity_since(&mut out.primitives, box_start, pane_t);
        }
        // 紧凑态及动画过渡期发射搜索图标，始终锚定在左侧 48px 紧凑列固定偏移（inner_x + 12.0）。
        if !layout.is_top && pane_t < 0.99 {
            let fixed_icon_x = active_pane_rect.origin.x + NAVIGATION_VIEW_PANE_PADDING + 12.0;
            let icon_r = Rect::new(
                fixed_icon_x,
                search_r.origin.y + (search_r.height() - 16.0) * 0.5,
                16.0,
                16.0,
            );
            let icon_opacity = if is_compact_icon { 1.0 } else { 1.0 - pane_t };
            out.icons.push(IconDrawCommand::centered(
                IconSource::fluent(FluentIcon::Search),
                icon_r,
                16.0,
                IconRenderOptions::new(if disabled {
                    Token::TEXT_DISABLED
                } else {
                    Token::TEXT_PRIMARY
                })
                .with_opacity(icon_opacity)
                .with_disabled(disabled)
                .with_z(active_z + 1),
            ));
        }
        if !is_compact_icon {
            let query_text = state.search_box.query();
            let label = if query_text.is_empty() {
                desc.auto_suggest_placeholder.as_str()
            } else {
                query_text
            };
            let text_r = Rect::new(
                search_r.origin.x + 12.0,
                search_r.origin.y,
                (search_r.width() - 32.0).max(0.0),
                search_r.height(),
            );
            let quads = text_ctx.shape_line_styled(
                label,
                text_r,
                13.0,
                400,
                None,
                AlignX::Left,
                AlignY::Middle,
            );
            let clipped = if layout.is_top {
                quads
            } else {
                clip_quads_to_right_edge(&quads, search_r.max().x.min(pane_right_edge))
            };
            let text_start = out.primitives.len();
            glyphs(
                &clipped,
                if disabled {
                    Token::TEXT_DISABLED
                } else if query_text.is_empty() {
                    Token::TEXT_SECONDARY
                } else {
                    Token::TEXT_PRIMARY
                },
                active_z + 1,
                &mut out.primitives,
                &mut out.payloads,
            );
            if !layout.is_top {
                apply_opacity_since(&mut out.primitives, text_start, pane_t);
            }
        }
        let key = navigation_view_row_node(node, NAVIGATION_VIEW_SEARCH_BUTTON_ID);
        let search_label = if desc.auto_suggest_placeholder.trim().is_empty() {
            "Search"
        } else {
            desc.auto_suggest_placeholder.as_str()
        };
        let mut a11y = A11yNode::new(Role::Search, search_label, search_r)
            .with_value(state.search_box.query())
            .with_placeholder(&desc.auto_suggest_placeholder)
            .with_actions(A11yActions::from_iter([
                A11yAction::Click,
                A11yAction::Focus,
                A11yAction::SetValue,
            ]));
        a11y.disabled = disabled;
        a11y.focusable = !disabled;
        out.with_sub_control(
            key,
            HitRegion::ui(key, u32::from(active_z) + 2, search_r).with_cursor(if is_compact_icon {
                CursorKind::Pointer
            } else {
                CursorKind::Text
            }),
            a11y,
            !disabled,
        );
    }

    // 7. 发射所有可见主菜单与页脚行；Left 模式为主菜单视口分配局部裁剪节点，页脚/分隔线/滚动条保持 `CLIP_NONE`。
    let pane_visible =
        !(layout.display_mode == NavigationViewDisplayMode::Minimal && !state.is_pane_open);
    let menu_clip_idx = if !layout.is_top
        && pane_visible
        && layout.menu_viewport_rect.width() > 0.0
        && layout.menu_viewport_rect.height() > 0.0
    {
        Some(out.push_clip(GpuClipNode::from_aabb(
            layout.menu_viewport_rect.to_min_max_array(),
        )))
    } else {
        None
    };
    // 预构单一全局弹簧驱动的 3px 圆角选中指示条；若选中项属于 Left 主菜单，
    // 紧接主菜单行尾部发射（页脚行之前）以保持主菜单裁剪区间连续。
    let (indicator_prim, indicator_in_main_menu) = {
        let collapsed = pane_t <= 0.01;
        let selected_row_info = effective_selected.and_then(|sel_id| {
            layout.rows.iter().find_map(|row| match &row.kind {
                NavigationViewRowKind::Item { item, depth, .. } if item.id == sel_id => {
                    Some((row.rect, *depth, true, disabled || !item.is_enabled))
                }
                NavigationViewRowKind::FooterItem { item } if item.id == sel_id => {
                    Some((row.rect, 0, false, disabled || !item.is_enabled))
                }
                NavigationViewRowKind::Settings if sel_id == NAVIGATION_VIEW_SETTINGS_ID => {
                    Some((row.rect, 0, false, disabled))
                }
                _ => None,
            })
        });
        let spring_uninitialized = !state.animations_enabled
            || (state.indicator_pos_spring.value == 0.0
                && state.indicator_pos_spring.target == 0.0
                && state.indicator_pos_spring.velocity == 0.0);
        if pane_visible
            && let Some((sel_rect, depth, is_main_menu, item_disabled)) = selected_row_info
        {
            let indicator_rect = if layout.is_top {
                let target_cx = sel_rect.center().x;
                let cx = if spring_uninitialized {
                    target_cx
                } else {
                    state.indicator_pos_spring.value
                };
                let len = if spring_uninitialized {
                    NAVIGATION_VIEW_TOP_INDICATOR_WIDTH
                } else {
                    state.indicator_len_spring.value.clamp(6.0, 48.0)
                };
                Rect::new(
                    cx - len * 0.5,
                    sel_rect.max().y - NAVIGATION_VIEW_TOP_INDICATOR_HEIGHT,
                    len,
                    NAVIGATION_VIEW_TOP_INDICATOR_HEIGHT,
                )
            } else {
                let indicator_indent = if collapsed {
                    0.0
                } else {
                    depth as f32 * NAVIGATION_VIEW_CHILD_INDENT
                };
                let target_cy = sel_rect.center().y;
                let cy = if spring_uninitialized {
                    target_cy
                } else {
                    state.indicator_pos_spring.value
                };
                let len = if spring_uninitialized {
                    NAVIGATION_VIEW_INDICATOR_HEIGHT
                } else {
                    state.indicator_len_spring.value.clamp(6.0, 48.0)
                };
                Rect::new(
                    sel_rect.origin.x + indicator_indent,
                    cy - len * 0.5,
                    NAVIGATION_VIEW_INDICATOR_WIDTH,
                    len,
                )
            };
            let mut indicator = surface(
                indicator_rect,
                NAVIGATION_VIEW_INDICATOR_RADIUS,
                Token::PRIMARY,
                active_z + 2,
            );
            if item_disabled {
                // WinUI 禁用态仍保留强调条，但压到约 30% 不透明度。
                indicator.z_and_opacity =
                    GpuPrimitiveInstance::pack_z_opacity(indicator.depth_u16(), 0.30);
            }
            let in_main_menu = !layout.is_top && is_main_menu;
            if in_main_menu && let Some(clip_idx) = menu_clip_idx {
                indicator.clip_idx = clip_idx;
            }
            (indicator, in_main_menu)
        } else {
            let mut hidden = surface(
                Rect::ZERO,
                NAVIGATION_VIEW_INDICATOR_RADIUS,
                Token::PRIMARY,
                active_z + 2,
            );
            hidden.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(hidden.depth_u16(), 0.0);
            (hidden, false)
        }
    };

    let row_clip_right = (!layout.is_top).then_some(pane_right_edge);
    let mut indicator_emitted = false;
    for row in &layout.rows {
        let is_main_menu_row = match &row.kind {
            NavigationViewRowKind::Item { .. } => true,
            NavigationViewRowKind::FooterItem { .. } | NavigationViewRowKind::Settings => false,
            NavigationViewRowKind::Header { .. } | NavigationViewRowKind::Separator { .. } => {
                row.rect.origin.y < layout.menu_viewport_rect.max().y
            }
        };
        if indicator_in_main_menu && !is_main_menu_row && !indicator_emitted {
            out.primitives.push(indicator_prim);
            indicator_emitted = true;
        }
        let row_prim_start = out.primitives.len();
        let row_icon_start = out.icons.len();
        let row_hit_clip =
            (!layout.is_top && is_main_menu_row).then_some(layout.menu_viewport_rect);
        emit_navigation_row(
            node,
            row,
            layout.is_top,
            pane_t,
            row_clip_right,
            row_hit_clip,
            effective_selected,
            hovered_id,
            if control.focus_visible {
                state.focused_item_id
            } else {
                None
            },
            disabled,
            active_z,
            text_ctx,
            &mut out,
        );
        if is_main_menu_row {
            if let Some(clip_idx) = menu_clip_idx {
                for prim in &mut out.primitives[row_prim_start..] {
                    prim.clip_idx = clip_idx;
                }
                for cmd in &mut out.icons[row_icon_start..] {
                    cmd.clip_idx = clip_idx;
                }
            }
        }
    }
    if !indicator_emitted {
        out.primitives.push(indicator_prim);
    }

    // 7.4 Left 窗格菜单溢出且存在页脚时，按 WinUI 3 FooterMenuItemsTopSeparator 发射 1px 页脚顶部分隔线。
    let has_footer = desc.is_settings_visible || !desc.footer_menu_items.is_empty();
    if !layout.is_top
        && pane_visible
        && has_footer
        && layout.menu_content_height > layout.menu_viewport_rect.height() + 0.5
    {
        let sep_w = (pane_right_edge - active_pane_rect.origin.x).max(0.0);
        out.primitives.push(surface(
            Rect::new(
                active_pane_rect.origin.x,
                layout.menu_viewport_rect.max().y,
                sep_w,
                1.0,
            ),
            0.0,
            Token::DIVIDER,
            active_z + 1,
        ));
    }

    // 7.5 Left 窗格菜单区按需叠加滚动条（Top 模式与未溢出态均不发射图元与命中区）。
    if let Some(bar_desc) = desc.menu_scrollbar_desc(&layout, state, disabled) {
        out.scroll_areas
            .push(crate::scroll::ScrollableArea::from_scrollbar_desc(
                node,
                &bar_desc,
                crate::scroll::ScrollPersistence::Ephemeral,
            ));
        let bar_out = emit_scrollbar(node, &bar_desc);
        if !bar_out.is_empty() {
            out.primitives.extend(bar_out.output.primitives);
            out.sub_hits.extend(bar_out.hits);
        }
    }

    // 8. 顶部模式溢出 `...` 按钮与下拉菜单。
    if let Some(ov_btn) = layout.overflow_button_rect {
        let ov_hovered = !disabled && hovered_id == Some(NAVIGATION_VIEW_OVERFLOW_BUTTON_ID);
        out.primitives.push(surface(
            ov_btn,
            4.0,
            if ov_hovered || state.overflow_menu_open {
                Token::NAV_HOVER
            } else {
                Token::NONE
            },
            active_z,
        ));
        match desc.overflow_label_mode {
            NavigationViewOverflowLabelMode::NoLabel => {
                // 无标签模式：只画水平三点图标（与 WinUI 顶部溢出按钮一致）。
                let icon_r = Rect::new(
                    ov_btn.origin.x + (ov_btn.width() - 16.0) * 0.5,
                    ov_btn.origin.y + (ov_btn.height() - 16.0) * 0.5,
                    16.0,
                    16.0,
                );
                out.icons.push(IconDrawCommand::centered(
                    IconSource::fluent(FluentIcon::Ellipsis),
                    icon_r,
                    16.0,
                    IconRenderOptions::new(if disabled {
                        Token::TEXT_DISABLED
                    } else {
                        Token::TEXT_PRIMARY
                    })
                    .with_disabled(disabled)
                    .with_z(active_z + 1),
                ));
            }
            NavigationViewOverflowLabelMode::MoreLabel => {
                let quads = text_ctx.shape_line_styled(
                    "More",
                    ov_btn,
                    13.0,
                    400,
                    None,
                    AlignX::Center,
                    AlignY::Middle,
                );
                glyphs(
                    &quads,
                    if disabled {
                        Token::TEXT_DISABLED
                    } else {
                        Token::TEXT_PRIMARY
                    },
                    active_z + 1,
                    &mut out.primitives,
                    &mut out.payloads,
                );
            }
        }
        let key = navigation_view_row_node(node, NAVIGATION_VIEW_OVERFLOW_BUTTON_ID);
        let mut a11y = A11yNode::new(Role::Button, "More", ov_btn)
            .expanded(state.overflow_menu_open)
            .with_actions(A11yActions::from_iter([
                A11yAction::Click,
                A11yAction::Focus,
                if state.overflow_menu_open {
                    A11yAction::Collapse
                } else {
                    A11yAction::Expand
                },
            ]));
        a11y.disabled = disabled;
        a11y.focusable = !disabled;
        out.with_sub_control(
            key,
            HitRegion::ui(key, u32::from(active_z) + 2, ov_btn).with_cursor(CursorKind::Pointer),
            a11y,
            !disabled,
        );
    }

    if let Some(popup_r) = layout.overflow_popup_rect {
        let overlay_key = node ^ 0x4E56_4F56_0001;
        let list_vp = Rect::new(
            popup_r.origin.x + 4.0,
            popup_r.origin.y + 4.0,
            (popup_r.width() - 8.0).max(0.0),
            (popup_r.height() - 8.0).max(0.0),
        );
        let vwin = FixedRowVirtualWindow::new(
            list_vp,
            NAVIGATION_VIEW_ITEM_HEIGHT,
            layout.overflow_rows.len(),
            state.overflow_scroll_y,
        );
        // 显式声明 ScrollPersistence::Ephemeral（ADR-0062），超限时激活按需滚动。
        vwin.register_popup_ephemeral_scroll(overlay_key ^ 0x5343_524C, popup_r, &mut out);

        let mut popup_out = WidgetOutput::default();
        popup_out.primitives.push(outlined(
            popup_r,
            NAVIGATION_VIEW_CONTENT_CORNER_RADIUS,
            Token::OVERLAY_BG,
            Token::CARD_BORDER,
            1.0,
            12.0,
            0,
        ));
        popup_out.sub_hits.push(
            HitRegion::new(overlay_key, CONTROL_LAYER, 0, popup_r).with_cursor(CursorKind::Default),
        );
        let row_prim_start = popup_out.primitives.len();
        let row_icon_start = popup_out.icons.len();
        for row_idx in vwin.visible_range() {
            let Some(row) = layout.overflow_rows.get(row_idx) else {
                continue;
            };
            let shifted = NavigationViewRow {
                kind: row.kind.clone(),
                rect: vwin.row_rect(row_idx),
            };
            if !vwin.is_row_visible(shifted.rect) {
                continue;
            }
            emit_navigation_row(
                node,
                &shifted,
                false,
                1.0,
                None,
                Some(list_vp),
                effective_selected,
                hovered_id,
                state.focused_item_id,
                disabled,
                1,
                text_ctx,
                &mut popup_out,
            );
        }
        let mut surface = crate::OverlaySurface::from_widget_output(
            overlay_key,
            crate::overlay::OverlayKind::Menu,
            popup_r,
            popup_out,
        );
        let clip_idx = vwin.push_viewport_clip(&mut surface);
        for prim in &mut surface.primitives[row_prim_start..] {
            prim.clip_idx = clip_idx;
        }
        for icon in &mut surface.icons[row_icon_start..] {
            icon.clip_idx = clip_idx;
        }
        if let Some(bd) = BackdropRequest::new(overlay_key, popup_r, NAVIGATION_VIEW_OVERLAY_BLUR) {
            surface.backdrop = Some(bd);
        }
        out.overlays.push(surface);
    }

    // 9. Compact / Top 子菜单 Flyout（统一浮层通道 + 原生毛玻璃 + 防越界定位 + 按需滚动）。
    if let Some(flyout_r) = layout.flyout_rect {
        let overlay_key = node ^ 0x4E56_4F56_0002;
        let list_vp = Rect::new(
            flyout_r.origin.x + 4.0,
            flyout_r.origin.y + 4.0,
            (flyout_r.width() - 8.0).max(0.0),
            (flyout_r.height() - 8.0).max(0.0),
        );
        let vwin = FixedRowVirtualWindow::new(
            list_vp,
            NAVIGATION_VIEW_ITEM_HEIGHT,
            layout.flyout_rows.len(),
            state.flyout_scroll_y,
        );
        // 显式声明 ScrollPersistence::Ephemeral（ADR-0062），超限时激活按需滚动。
        vwin.register_popup_ephemeral_scroll(overlay_key ^ 0x5343_524C, flyout_r, &mut out);

        let mut flyout_out = WidgetOutput::default();
        flyout_out.primitives.push(outlined(
            flyout_r,
            NAVIGATION_VIEW_CONTENT_CORNER_RADIUS,
            Token::OVERLAY_BG,
            Token::CARD_BORDER,
            1.0,
            12.0,
            0,
        ));
        flyout_out.sub_hits.push(
            HitRegion::new(overlay_key, CONTROL_LAYER, 0, flyout_r)
                .with_cursor(CursorKind::Default),
        );
        let row_prim_start = flyout_out.primitives.len();
        let row_icon_start = flyout_out.icons.len();
        for row_idx in vwin.visible_range() {
            let Some(row) = layout.flyout_rows.get(row_idx) else {
                continue;
            };
            let shifted = NavigationViewRow {
                kind: row.kind.clone(),
                rect: vwin.row_rect(row_idx),
            };
            if !vwin.is_row_visible(shifted.rect) {
                continue;
            }
            emit_navigation_row(
                node,
                &shifted,
                false,
                1.0,
                None,
                Some(list_vp),
                effective_selected,
                hovered_id,
                state.focused_item_id,
                disabled,
                1,
                text_ctx,
                &mut flyout_out,
            );
        }
        let mut surface = crate::OverlaySurface::from_widget_output(
            overlay_key,
            crate::overlay::OverlayKind::Menu,
            flyout_r,
            flyout_out,
        );
        let clip_idx = vwin.push_viewport_clip(&mut surface);
        for prim in &mut surface.primitives[row_prim_start..] {
            prim.clip_idx = clip_idx;
        }
        for icon in &mut surface.icons[row_icon_start..] {
            icon.clip_idx = clip_idx;
        }
        if let Some(bd) = BackdropRequest::new(overlay_key, flyout_r, NAVIGATION_VIEW_OVERLAY_BLUR)
        {
            surface.backdrop = Some(bd);
        }
        out.overlays.push(surface);
    }

    // 10. 声明式焦点视觉（单项焦点优先；若无单项焦点则按键盘焦点可见性回退为整控件外框）。
    if out.focus_visual.is_none() && control.focus_visible && !disabled {
        out.focus_visual = Some(crate::FocusVisualSpec::standard(desc.rect, 8.0));
    }

    out.hit = Some(
        HitRegion::new(node, CONTROL_LAYER, u32::from(z), desc.rect)
            .with_cursor(CursorKind::Default),
    );
    let mut root_a11y = A11yNode::new(Role::Navigation, &desc.label, desc.rect);
    root_a11y.disabled = disabled;
    root_a11y.focusable = !disabled;
    out.a11y = Some(root_a11y);
    out.focusable = !disabled;
    out.text_input_mode = if !disabled && state.search_focused {
        let sr = layout.search_rect.unwrap_or(desc.rect);
        let cursor_area = [
            sr.origin.x + 8.0,
            sr.origin.y + 4.0,
            2.0,
            (sr.height() - 8.0).max(12.0),
        ];
        unbound_input::TextInputMode::active_with_cursor_area(true, cursor_area)
    } else {
        unbound_input::TextInputMode::None
    };

    // 11. 声明式导航地标焦点作用域与逐项 FocusNode（选中态强调条与键盘双层焦点框独立共存）。
    let focus_orientation = if layout.is_top {
        unbound_input::RovingOrientation::Horizontal
    } else {
        unbound_input::RovingOrientation::Vertical
    };
    let has_modal_overlay = state.open_flyout_parent_id.is_some()
        || state.overflow_menu_open
        || state.is_overlay_open(desc);
    let nav_scope = unbound_input::FocusScope::new(unbound_input::ScopeId::from_raw(node))
        .with_navigation(unbound_input::TabNavigationMode::Once)
        .with_roving(
            unbound_input::RovingPolicy::linear(focus_orientation, true)
                .with_activation(unbound_input::RovingActivation::ManualActivate),
        )
        .with_self_focusable(true)
        .with_landmark(true)
        .with_enabled(!disabled)
        .with_shortcut_context(if has_modal_overlay {
            unbound_input::commands::builtin_contexts::MODAL
        } else {
            unbound_input::commands::builtin_contexts::LIST
        });
    // 清理行级与搜索框 with_sub_control 预先写入根层的重复 FocusNode，确保它们唯一归属于 nav_scope 作用域。
    let emit_search_focus_node = layout.search_rect.is_some() || state.search_focused;
    let search_focus_key = navigation_view_row_node(node, NAVIGATION_VIEW_SEARCH_BUTTON_ID);
    out.focus_emits.retain(|emit| match emit {
        crate::FocusEmit::Node(focus_node) => {
            if emit_search_focus_node && focus_node.id.raw() == search_focus_key {
                return false;
            }
            !layout.rows.iter().any(|row| {
                row.item_id()
                    .is_some_and(|item_id| navigation_view_row_node(node, item_id) == focus_node.id.raw())
            })
        }
        _ => true,
    });
    let search_text_input_mode = out.text_input_mode;
    out.with_focus_scope(nav_scope, |o| {
        if emit_search_focus_node {
            o.push_focus_node(
                unbound_input::FocusNode::new(unbound_input::FocusId::new(search_focus_key))
                    .with_enabled(!disabled)
                    .with_text_input(search_text_input_mode),
            );
        }
        for row in &layout.rows {
            if let Some(item_id) = row.item_id() {
                let item_key = navigation_view_row_node(node, item_id);
                o.push_focus_node(
                    unbound_input::FocusNode::new(unbound_input::FocusId::new(item_key))
                        .with_enabled(!disabled && row.is_enabled())
                        .with_activation(unbound_input::ActivationPolicy::Button)
                        .with_shortcut_context(unbound_input::commands::builtin_contexts::LIST),
                );
            }
        }
    });

    NavigationViewOutput {
        output: out,
        backdrop,
        layout,
    }
}

/// 对 `primitives[start..]` 中新发射的图元叠乘不透明度（用于窗格展开/折叠平滑淡出与淡入）。
fn apply_opacity_since(primitives: &mut [GpuPrimitiveInstance], start: usize, opacity: f32) {
    let clamped = opacity.clamp(0.0, 1.0);
    if (clamped - 1.0).abs() <= f32::EPSILON {
        return;
    }
    for prim in &mut primitives[start..] {
        let combined = (prim.opacity() * clamped).clamp(0.0, 1.0);
        prim.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(prim.depth_u16(), combined);
    }
}

/// 按窗格右缘水平裁剪字形四边形，确保折叠/展开中间帧文字自然裁切、不溢出窗格右缘。
fn clip_quads_to_right_edge(quads: &[GlyphQuad], max_x: f32) -> Vec<GlyphQuad> {
    let mut clipped = Vec::with_capacity(quads.len());
    for quad in quads {
        if quad.rect.origin.x >= max_x {
            continue;
        }
        if quad.rect.max().x <= max_x {
            clipped.push(*quad);
            continue;
        }
        let keep_w = (max_x - quad.rect.origin.x).max(0.0);
        if keep_w <= 0.0 {
            continue;
        }
        let ratio = (keep_w / quad.rect.size.x.max(f32::EPSILON)).clamp(0.0, 1.0);
        let mut partial = *quad;
        partial.rect.size.x = keep_w;
        partial.uv[2] = partial.uv[0] + (partial.uv[2] - partial.uv[0]) * ratio;
        clipped.push(partial);
    }
    clipped
}

/// 发射单行导航条目、分组标题、分隔线或 `Settings` 项（保持跨状态图元数恒定）。
#[allow(clippy::too_many_arguments)]
fn emit_navigation_row(
    parent_node: u64,
    row: &NavigationViewRow,
    is_top: bool,
    text_opacity: f32,
    clip_right: Option<f32>,
    hit_clip: Option<Rect>,
    effective_selected: Option<u64>,
    hovered_id: Option<u64>,
    focused_id: Option<u64>,
    disabled: bool,
    z: u16,
    text_ctx: &mut TextCtx<'_>,
    out: &mut WidgetOutput,
) {
    match &row.kind {
        NavigationViewRowKind::Header { content } => {
            if text_opacity <= 0.01 {
                return;
            }
            let label_r = Rect::new(
                row.rect.origin.x + 12.0,
                row.rect.origin.y,
                (row.rect.width() - 16.0).max(0.0),
                row.rect.height(),
            );
            let quads = text_ctx.shape_line_styled(
                content,
                label_r,
                14.0,
                600,
                None,
                AlignX::Left,
                AlignY::Middle,
            );
            let quads = match clip_right {
                Some(max_x) => clip_quads_to_right_edge(&quads, max_x),
                None => quads,
            };
            let start = out.primitives.len();
            glyphs(
                &quads,
                if disabled {
                    Token::TEXT_DISABLED
                } else {
                    Token::NAV_TEXT_MUTED
                },
                z + 1,
                &mut out.primitives,
                &mut out.payloads,
            );
            apply_opacity_since(&mut out.primitives, start, text_opacity);
        }
        NavigationViewRowKind::Separator { opacity } => {
            let mut line = surface(
                Rect::new(
                    row.rect.origin.x,
                    // WinUI 的分隔线在 9px 行内偏上 3px（实测分隔行 180..189 时线在 183）。
                    row.rect.origin.y + 3.0,
                    row.rect.width().max(0.0),
                    1.0,
                ),
                0.0,
                Token::DIVIDER,
                z + 1,
            );
            line.z_and_opacity =
                GpuPrimitiveInstance::pack_z_opacity(line.depth_u16(), opacity.clamp(0.0, 1.0));
            out.primitives.push(line);
        }
        NavigationViewRowKind::Item {
            item,
            depth,
            is_expanded,
        } => {
            emit_interactive_nav_item(
                parent_node,
                row.rect,
                item.id,
                &item.content,
                item.icon.as_ref(),
                item.info_badge.as_deref(),
                *depth,
                item.has_children(),
                *is_expanded,
                is_top,
                text_opacity,
                clip_right,
                hit_clip,
                effective_selected == Some(item.id),
                hovered_id == Some(item.id),
                focused_id == Some(item.id),
                disabled || !item.is_enabled,
                z,
                text_ctx,
                out,
            );
        }
        NavigationViewRowKind::FooterItem { item } => {
            emit_interactive_nav_item(
                parent_node,
                row.rect,
                item.id,
                &item.content,
                item.icon.as_ref(),
                item.info_badge.as_deref(),
                0,
                false,
                false,
                is_top,
                text_opacity,
                clip_right,
                None,
                effective_selected == Some(item.id),
                hovered_id == Some(item.id),
                focused_id == Some(item.id),
                disabled || !item.is_enabled,
                z,
                text_ctx,
                out,
            );
        }
        NavigationViewRowKind::Settings => {
            // 优先使用平台符号字体齿轮字形（U+E713），无符号字体时由 Glyph 分支优雅回退到 FluentIcon::Settings。
            let settings_icon = NavigationViewIcon::Glyph("\u{E713}".into());
            emit_interactive_nav_item(
                parent_node,
                row.rect,
                NAVIGATION_VIEW_SETTINGS_ID,
                "Settings",
                Some(&settings_icon),
                None,
                0,
                false,
                false,
                is_top,
                text_opacity,
                clip_right,
                None,
                effective_selected == Some(NAVIGATION_VIEW_SETTINGS_ID),
                hovered_id == Some(NAVIGATION_VIEW_SETTINGS_ID),
                focused_id == Some(NAVIGATION_VIEW_SETTINGS_ID),
                disabled,
                z,
                text_ctx,
                out,
            );
        }
    }
}

/// 将常见 WinUI 3 符号字体 PUA 码点映射为内置 Fluent 图标，供无符号字体环境（如 Linux）优雅回退。
fn fallback_fluent_icon_for_glyph(glyph: &str) -> Option<FluentIcon> {
    match glyph {
        "\u{E80F}" => Some(FluentIcon::Home),
        "\u{E713}" => Some(FluentIcon::Settings),
        "\u{E8F1}" => Some(FluentIcon::Layers),
        "\u{E908}" | "\u{E9D2}" => Some(FluentIcon::Chart),
        "\u{E8A5}" | "\u{E7C3}" => Some(FluentIcon::Documents),
        "\u{E8B7}" => Some(FluentIcon::Folder),
        "\u{E8E5}" => Some(FluentIcon::FolderOpen),
        "\u{E787}" => Some(FluentIcon::Calendar),
        "\u{E721}" => Some(FluentIcon::Search),
        "\u{E74E}" => Some(FluentIcon::Save),
        "\u{E74D}" => Some(FluentIcon::Delete),
        "\u{E71D}" => Some(FluentIcon::AllApps),
        "\u{E712}" | "\u{E10C}" => Some(FluentIcon::Ellipsis),
        "\u{E762}" => Some(FluentIcon::DetailsView),
        "\u{E7B8}" => Some(FluentIcon::Package),
        _ => None,
    }
}

/// 发射单个可交互导航条目（背景胶囊 + 选中指示条 + 图标 + 文本 + 徽标 + 折叠箭头 + 焦点环）。
#[allow(clippy::too_many_arguments)]
fn emit_interactive_nav_item(
    parent_node: u64,
    rect: Rect,
    item_id: u64,
    label: &str,
    icon: Option<&NavigationViewIcon>,
    badge: Option<&str>,
    depth: usize,
    has_children: bool,
    is_expanded: bool,
    is_top: bool,
    text_opacity: f32,
    clip_right: Option<f32>,
    hit_clip: Option<Rect>,
    selected: bool,
    hovered: bool,
    focused: bool,
    disabled: bool,
    z: u16,
    text_ctx: &mut TextCtx<'_>,
    out: &mut WidgetOutput,
) {
    let collapsed = text_opacity <= 0.01;
    let row_fill = if disabled {
        Token::NONE
    } else if selected && !is_top {
        // 顶部模式的选中态只画底部强调条，不铺胶囊底（与 WinUI 顶部导航一致）。
        Token::NAV_SELECTED
    } else if hovered {
        Token::NAV_HOVER
    } else {
        Token::NONE
    };
    out.primitives.push(surface(rect, 4.0, row_fill, z));

    // 选中指示条已提升为 `emit_navigation_view` 中的单一全局弹簧插值图元，此处不再逐行重复发射。

    let ink = if disabled {
        Token::TEXT_DISABLED
    } else {
        Token::NAV_TEXT
    };

    let indent = if is_top || collapsed {
        0.0
    } else {
        depth as f32 * NAVIGATION_VIEW_CHILD_INDENT
    };

    // 图标区域：一级图标始终锚定在左侧 48px 紧凑列固定偏移（rect.origin.x + 12.0 + indent），
    // 无论窗格展开/折叠动画处于何种中间宽度，水平 X 坐标全程严格保持 0px 位移。
    let icon_x = rect.origin.x + 12.0 + indent;
    if let Some(ic) = icon {
        let icon_r = Rect::new(
            icon_x,
            rect.origin.y + (rect.height() - 16.0) * 0.5,
            16.0,
            16.0,
        );
        match ic {
            NavigationViewIcon::Shell(fluent_icon) => {
                out.icons.push(IconDrawCommand::centered(
                    IconSource::fluent(*fluent_icon),
                    icon_r,
                    16.0,
                    IconRenderOptions::new(ink)
                        .with_disabled(disabled)
                        .with_z(z + 1),
                ));
            }
            NavigationViewIcon::Glyph(glyph) => {
                if let Some(quads) = text_ctx.shape_symbol_glyph(glyph, icon_r, 16.0) {
                    glyphs(&quads, ink, z + 1, &mut out.primitives, &mut out.payloads);
                } else if let Some(fallback) = fallback_fluent_icon_for_glyph(glyph) {
                    out.icons.push(IconDrawCommand::centered(
                        IconSource::fluent(fallback),
                        icon_r,
                        16.0,
                        IconRenderOptions::new(ink)
                            .with_disabled(disabled)
                            .with_z(z + 1),
                    ));
                } else {
                    let quads = text_ctx.shape_line_styled(
                        glyph,
                        Rect::new(icon_x, rect.origin.y, 16.0, rect.height()),
                        16.0,
                        400,
                        None,
                        AlignX::Center,
                        AlignY::Middle,
                    );
                    glyphs(&quads, ink, z + 1, &mut out.primitives, &mut out.payloads);
                }
            }
            NavigationViewIcon::Widget(widget_icon) => {
                push_widget_icon_command(
                    widget_icon,
                    icon_r,
                    16.0,
                    ink,
                    disabled,
                    z + 1,
                    &mut out.icons,
                );
            }
        }
    }

    // 文本标签、子项折叠箭头与徽标：随窗格展开进度平滑淡出/淡入并受窗格右缘裁剪，`t <= 0.01` 时完全不画。
    if !collapsed {
        let has_visible_icon = !matches!(icon, None | Some(NavigationViewIcon::Widget(WidgetIcon::None)));
        let text_x = if has_visible_icon {
            if is_top {
                // WinUI 顶部模式图标盒 16px 后留 8px 间距（icon_x + 24.0），对齐 Home 与 Settings 文字左缘。
                icon_x + 24.0
            } else {
                // WinUI 左侧模式图标盒 16px 后留 16px 间距（实测文字左缘 = 行左 + 45）。
                icon_x + 32.0
            }
        } else {
            rect.origin.x + 12.0 + indent
        };
        let pane_right = clip_right.unwrap_or(rect.max().x);
        let mut right_edge = (rect.max().x - 12.0).min(pane_right);
        if has_children {
            let chevron_r = Rect::new(
                right_edge - 16.0,
                rect.origin.y + (rect.height() - 16.0) * 0.5,
                16.0,
                16.0,
            );
            if chevron_r.origin.x >= icon_x + 20.0 && chevron_r.max().x <= pane_right {
                let chevron = if is_expanded {
                    FluentIcon::ChevronUp
                } else {
                    FluentIcon::ChevronDown
                };
                out.icons.push(IconDrawCommand::centered(
                    IconSource::fluent(chevron),
                    chevron_r,
                    12.0,
                    IconRenderOptions::new(if disabled {
                        Token::TEXT_DISABLED
                    } else {
                        Token::NAV_TEXT_MUTED
                    })
                    .with_opacity(text_opacity)
                    .with_disabled(disabled)
                    .with_z(z + 1),
                ));
            }
            right_edge -= 22.0;
        }
        if let Some(badge_text) = badge {
            let badge_r = Rect::new(
                right_edge - NAVIGATION_VIEW_BADGE_WIDTH,
                rect.origin.y + (rect.height() - NAVIGATION_VIEW_BADGE_HEIGHT) * 0.5,
                NAVIGATION_VIEW_BADGE_WIDTH,
                NAVIGATION_VIEW_BADGE_HEIGHT,
            );
            if badge_r.origin.x >= icon_x + 20.0 && badge_r.max().x <= pane_right {
                let start = out.primitives.len();
                out.primitives.push(surface(
                    badge_r,
                    NAVIGATION_VIEW_BADGE_HEIGHT * 0.5,
                    if disabled {
                        Token::CONTROL_DISABLED_BG
                    } else {
                        Token::PRIMARY_SOFT
                    },
                    z + 1,
                ));
                let bq = text_ctx.shape_line_styled(
                    badge_text,
                    badge_r,
                    11.0,
                    600,
                    None,
                    AlignX::Center,
                    AlignY::Middle,
                );
                glyphs(
                    &bq,
                    if disabled {
                        Token::TEXT_DISABLED
                    } else {
                        Token::PRIMARY
                    },
                    z + 2,
                    &mut out.primitives,
                    &mut out.payloads,
                );
                apply_opacity_since(&mut out.primitives, start, text_opacity);
            }
            right_edge -= NAVIGATION_VIEW_BADGE_WIDTH + 6.0;
        }
        let text_r = Rect::new(
            text_x,
            rect.origin.y,
            (right_edge - text_x).max(0.0),
            rect.height(),
        );
        let weight = if selected { 600 } else { 400 };
        let quads = text_ctx.shape_line_styled(
            label,
            text_r,
            14.0,
            weight,
            None,
            AlignX::Left,
            AlignY::Middle,
        );
        let quads = match clip_right {
            Some(max_x) => clip_quads_to_right_edge(&quads, max_x),
            None => quads,
        };
        let start = out.primitives.len();
        glyphs(&quads, ink, z + 1, &mut out.primitives, &mut out.payloads);
        apply_opacity_since(&mut out.primitives, start, text_opacity);
    }

    // 单项声明式键盘双层焦点框（与选中态强调色竖条独立共存）。
    if focused && !disabled {
        out.focus_visual = Some(crate::FocusVisualSpec::standard(rect, 4.0));
    }

    let row_key = navigation_view_row_node(parent_node, item_id);
    let role = if has_children || depth > 0 {
        Role::TreeItem
    } else {
        Role::Tab
    };
    let mut a11y = A11yNode::new(role, label, rect)
        .selected(selected)
        .with_level((depth + 1) as u32)
        .with_actions(A11yActions::from_iter([
            A11yAction::Click,
            A11yAction::Focus,
        ]));
    if has_children {
        a11y = a11y.expanded(is_expanded);
        if !disabled {
            a11y.actions.insert(if is_expanded {
                A11yAction::Collapse
            } else {
                A11yAction::Expand
            });
        }
    }
    a11y.disabled = disabled;
    a11y.focusable = !disabled;
    let cursor = if disabled {
        CursorKind::Default
    } else {
        CursorKind::Pointer
    };
    if let Some(clip_rect) = hit_clip {
        let hit_rect = rect.intersect(&clip_rect);
        if !hit_rect.is_empty() {
            out.with_sub_control(
                row_key,
                HitRegion::ui(row_key, u32::from(z) + 3, hit_rect)
                    .with_clip(ClipRect::new(clip_rect))
                    .with_cursor(cursor),
                a11y,
                !disabled,
            );
        }
    } else {
        out.with_sub_control(
            row_key,
            HitRegion::ui(row_key, u32::from(z) + 3, rect).with_cursor(cursor),
            a11y,
            !disabled,
        );
    }
}

impl UiWidget for NavigationViewDesc {
    type State = NavigationViewState;

    fn initial_state(&self) -> Self::State {
        NavigationViewState::from_desc(self)
    }

    fn sync_state(&self, state: &mut Self::State) {
        if let Some(sel) = self.selected_item_id {
            if state.selected_item_id.is_none() {
                state.selected_item_id = Some(sel);
            }
        }
        state.hovered_item_id = self.hovered_item_id;
    }

    fn intrinsic_size(&self, _text_ctx: &mut TextCtx<'_>) -> Vec2 {
        let w = if self.rect.width() > 0.0 {
            self.rect.width()
        } else {
            self.open_pane_length + 320.0
        };
        let h = if self.rect.height() > 0.0 {
            self.rect.height()
        } else {
            360.0
        };
        Vec2::new(w, h)
    }

    fn reduce(
        &self,
        state: &mut Self::State,
        rect: Rect,
        event: &WidgetInputEvent,
        _ctx: &WidgetReduceCtx,
    ) -> WidgetReduceOutcome {
        let consumed = {
            let mut laid = self.clone();
            laid.rect = rect;
            state.sync_viewport(&laid, rect.width());
            let layout = laid.compute_layout(state);
            state.scroll_max =
                (layout.menu_content_height - layout.menu_viewport_rect.height()).max(0.0);

            match event {
                WidgetInputEvent::PointerDown { pos, .. } => {
                    state.handle_pointer_down(&laid, &layout, *pos)
                }
                WidgetInputEvent::PointerDrag { pos } => {
                    state.handle_pointer_drag(&laid, &layout, *pos)
                }
                WidgetInputEvent::PointerUp { pos, .. } => state.handle_pointer_up(*pos),
                WidgetInputEvent::Wheel { delta } => state.handle_wheel(&layout, -delta.y),
                WidgetInputEvent::Command { id, .. } => {
                    state.handle_command(&laid, &layout, id)
                }
                // shortcut-gate: allow: L0 搜索框文本编辑与 Space 导航激活
                WidgetInputEvent::KeyDown(chord) => {
                    if state.search_focused {
                        // shortcut-gate: allow: L0 搜索框文本编辑与 IME 取消
                        match chord.key {
                            KeyName::Named("Backspace") => {
                                let ev = if chord.ctrl {
                                    TextInputEvent::DeleteWordBack
                                } else {
                                    TextInputEvent::Backspace
                                };
                                state.reduce_search_text(ev).changed
                            }
                            KeyName::Named("Delete") => {
                                let ev = if chord.ctrl {
                                    TextInputEvent::DeleteWordForward
                                } else {
                                    TextInputEvent::Delete
                                };
                                state.reduce_search_text(ev).changed
                            }
                            KeyName::Named("Escape") => {
                                if state.search_box.is_composing() {
                                    state.reduce_search_text(TextInputEvent::ImeCancel).changed
                                } else if !state.search_box.query().is_empty() {
                                    state.set_search_query("");
                                    state.events.push(NavigationViewEvent::SearchRequested {
                                        query: String::new(),
                                    });
                                    true
                                } else {
                                    state.search_focused = false;
                                    state.search_box.focused = false;
                                    true
                                }
                            }
                            _ => false,
                        }
                    // shortcut-gate: allow: Space 无对应 CommandId，保持导航项空格激活
                    } else if chord.key == KeyName::Named("Space") {
                        state.handle_key_down(&laid, &layout, *chord)
                    } else {
                        false
                    }
                }
                WidgetInputEvent::TextInput(text) if state.search_focused => {
                    state
                        .reduce_search_text(TextInputEvent::Insert(text.clone()))
                        .changed
                }
                _ => false,
            }
        };
        WidgetReduceOutcome::from_consumed(consumed)
    }

    fn emit_laid_out(
        &self,
        node: u64,
        rect: Rect,
        control: ControlState,
        state: &Self::State,
        text_ctx: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        let mut laid = self.clone();
        laid.rect = rect;
        emit_navigation_view(node, &laid, control, state, text_ctx).output
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use unbound_gpu::data::PrimType;
    use crate::scroll::{ScrollbarAxis, scrollbar_track_node};
    use unbound_gpu::data::CLIP_NONE;
    use unbound_text::{GlyphCache, SymbolFontPolicy, TextEngine};

    #[test]
    fn back_visible_false_places_pane_toggle_above_first_row_without_overlap() {
        let rect = Rect::new(16.0, 16.0, 360.0, 280.0);
        let items = vec![
            NavigationViewMenuItem::header("Workspace"),
            NavigationViewMenuItem::item(NavigationViewItem::new(1, "Home").with_glyph("\u{E80F}")),
        ];

        // back_visible == false：汉堡按钮应落在 y=22，位于首行菜单之上且无重叠。
        let desc_no_back = NavigationViewDesc::new(rect, items.clone())
            .pane_display_mode(NavigationViewPaneDisplayMode::Left)
            .open_pane_length(220.0)
            .is_pane_open(true)
            .is_back_button_visible(NavigationViewBackButtonVisible::Collapsed)
            .selected_item(Some(1));
        let mut state_no_back = NavigationViewState::from_desc(&desc_no_back);
        state_no_back.set_animations_enabled(false, &desc_no_back);
        let layout_no_back = desc_no_back.compute_layout(&state_no_back);

        assert!(layout_no_back.back_button_rect.is_none());
        let toggle_no_back = layout_no_back
            .pane_toggle_rect
            .expect("pane toggle rect must exist");
        let first_row = layout_no_back
            .rows
            .first()
            .expect("menu must contain at least one row");
        assert!((toggle_no_back.origin.y - 22.0).abs() < 1e-3);
        assert!(
            toggle_no_back.origin.y < first_row.rect.origin.y,
            "pane toggle y {} must be strictly above first row y {}",
            toggle_no_back.origin.y,
            first_row.rect.origin.y
        );
        assert!(
            toggle_no_back.max().y <= first_row.rect.origin.y,
            "pane toggle bottom {} must not overlap first row top {}",
            toggle_no_back.max().y,
            first_row.rect.origin.y
        );

        // back_visible == true：返回键占首槽（y=22），汉堡按钮保持 y=62（与 NavigationViewChrome 一致）。
        let desc_with_back = NavigationViewDesc::new(rect, items)
            .pane_display_mode(NavigationViewPaneDisplayMode::Left)
            .open_pane_length(220.0)
            .is_pane_open(true)
            .is_back_button_visible(NavigationViewBackButtonVisible::Visible)
            .selected_item(Some(1));
        let mut state_with_back = NavigationViewState::from_desc(&desc_with_back);
        state_with_back.set_animations_enabled(false, &desc_with_back);
        let layout_with_back = desc_with_back.compute_layout(&state_with_back);

        let back_rect = layout_with_back
            .back_button_rect
            .expect("back button rect must exist");
        let toggle_with_back = layout_with_back
            .pane_toggle_rect
            .expect("pane toggle rect must exist");
        let first_row_back = layout_with_back
            .rows
            .first()
            .expect("menu must contain at least one row");
        assert!((back_rect.origin.y - 22.0).abs() < 1e-3);
        assert!((toggle_with_back.origin.y - 62.0).abs() < 1e-3);
        assert!(toggle_with_back.max().y <= first_row_back.rect.origin.y);
    }

    #[test]
    fn top_mode_aligns_home_text_and_centers_selection_indicator() {
        let rect = Rect::new(16.0, 16.0, 360.0, 280.0);
        let desc = NavigationViewDesc::new(
            rect,
            vec![
                NavigationViewMenuItem::item(
                    NavigationViewItem::new(1, "Home").with_glyph("\u{E80F}"),
                ),
                NavigationViewMenuItem::item(
                    NavigationViewItem::new(2, "Library").with_glyph("\u{E8F1}"),
                ),
                NavigationViewMenuItem::item(
                    NavigationViewItem::new(3, "Analytics").with_glyph("\u{E908}"),
                ),
                NavigationViewMenuItem::item(
                    NavigationViewItem::new(4, "Reports").with_glyph("\u{E8A5}"),
                ),
            ],
        )
        .pane_display_mode(NavigationViewPaneDisplayMode::Top)
        .overflow_label_mode(NavigationViewOverflowLabelMode::NoLabel)
        .is_settings_visible(true)
        .is_back_button_visible(NavigationViewBackButtonVisible::Collapsed)
        .selected_item(Some(1));

        let mut state = NavigationViewState::from_desc(&desc);
        state.set_animations_enabled(false, &desc);

        let mut engine = TextEngine::new();
        engine.set_symbol_font_policy(SymbolFontPolicy::Disabled);
        let mut cache = GlyphCache::new();
        let mut ctx = TextCtx {
            engine: &mut engine,
            cache: &mut cache,
            atlas_clock: 1,
            raster_scale: 1.0,
            caret_blink_visible: true,
        };

        let emitted = emit_navigation_view(201, &desc, ControlState::default(), &state, &mut ctx);
        let home_row = emitted
            .layout
            .rows
            .iter()
            .find(|r| r.item_id() == Some(1))
            .expect("Home row must exist");

        // Home 项宽为 85.0（origin.x = 24.0），icon_x = 36.0，Top 模式文字起点为 icon_x + 24.0 = 60.0。
        assert!((home_row.rect.origin.x - 24.0).abs() < 1e-3);
        assert!((home_row.rect.width() - 85.0).abs() < 1e-3);

        let icon_x = home_row.rect.origin.x + 12.0;
        let expected_text_x = icon_x + 24.0;
        let home_text_min_x = emitted
            .output
            .primitives
            .iter()
            .filter(|p| {
                p.prim_type() == PrimType::Glyph
                    && p.local_pos[0] >= icon_x + 18.0
                    && p.local_pos[0] <= home_row.rect.max().x
                    && p.local_pos[1] >= home_row.rect.origin.y
                    && p.local_pos[1] <= home_row.rect.max().y
            })
            .map(|p| p.local_pos[0])
            .fold(f32::INFINITY, f32::min);
        assert!(
            home_text_min_x.is_finite(),
            "Home label glyphs must be emitted in Top mode"
        );
        assert!(
            (home_text_min_x - expected_text_x).abs() <= 3.0,
            "Home text left edge {home_text_min_x} must align near icon_x + 24.0 ({expected_text_x})"
        );
        assert!(
            home_text_min_x < icon_x + 30.0,
            "Home text left edge {home_text_min_x} must not suffer +8px Left-mode offset"
        );

        // 底部蓝色选中指示条应水平居中于 Home 项矩形（中心 66.5，区间 58.5..74.5）。
        let indicator = emitted
            .output
            .primitives
            .iter()
            .find(|p| {
                p.prim_type() == PrimType::RoundedRect
                    && (p.size[0] - NAVIGATION_VIEW_TOP_INDICATOR_WIDTH).abs() < 1e-3
                    && (p.size[1] - NAVIGATION_VIEW_TOP_INDICATOR_HEIGHT).abs() < 1e-3
                    && p.opacity() > 0.5
                    && p.local_pos[0] >= home_row.rect.origin.x
                    && p.local_pos[0] <= home_row.rect.max().x
            })
            .expect("selected Top Home indicator primitive must exist");
        let indicator_cx = indicator.local_pos[0] + indicator.size[0] * 0.5;
        assert!(
            (indicator_cx - home_row.rect.center().x).abs() < 1e-3,
            "indicator center {indicator_cx} must match Home rect center {}",
            home_row.rect.center().x
        );

        // 溢出按钮紧随 Home 之后（109 + 4 = 113，中心 135）。
        let ov_btn = emitted
            .layout
            .overflow_button_rect
            .expect("Top mode must emit overflow button for 4 items in 360px");
        assert!((ov_btn.center().x - 135.0).abs() < 1e-3);
    }

    #[test]
    fn symbol_font_disabled_falls_back_to_vector_primitives_without_panic() {
        let rect = Rect::new(16.0, 16.0, 360.0, 280.0);
        let desc = NavigationViewDesc::new(
            rect,
            vec![
                NavigationViewMenuItem::item(
                    NavigationViewItem::new(1, "Home").with_glyph("\u{E80F}"),
                ),
                NavigationViewMenuItem::item(
                    NavigationViewItem::new(2, "Analytics").with_glyph("\u{E908}"),
                ),
                NavigationViewMenuItem::item(
                    NavigationViewItem::new(3, "Custom").with_glyph("\u{E999}"),
                ),
            ],
        )
        .pane_display_mode(NavigationViewPaneDisplayMode::Left)
        .open_pane_length(220.0)
        .is_pane_open(true)
        .is_settings_visible(true)
        .is_back_button_visible(NavigationViewBackButtonVisible::Collapsed)
        .selected_item(Some(1));

        let mut state = NavigationViewState::from_desc(&desc);
        state.set_animations_enabled(false, &desc);

        let mut engine = TextEngine::new();
        engine.set_symbol_font_policy(SymbolFontPolicy::Disabled);
        let mut cache = GlyphCache::new();
        let mut ctx = TextCtx {
            engine: &mut engine,
            cache: &mut cache,
            atlas_clock: 1,
            raster_scale: 1.0,
            caret_blink_visible: true,
        };

        let mut emitted =
            emit_navigation_view(202, &desc, ControlState::default(), &state, &mut ctx);

        let expected_fallbacks = [
            (1_u64, FluentIcon::Home),
            (2_u64, FluentIcon::Chart),
            (NAVIGATION_VIEW_SETTINGS_ID, FluentIcon::Settings),
        ];

        // 解析前：符号字体禁用时应走统一图标管线发射延迟 `IconDrawCommand`，且图标槽位无豆腐块字形。
        for (target_id, expected_icon) in expected_fallbacks {
            let row = emitted
                .layout
                .rows
                .iter()
                .find(|r| r.item_id() == Some(target_id))
                .expect("expected nav row to exist");
            let icon_x = row.rect.origin.x + 12.0;
            let icon_rect = Rect::new(icon_x - 1.0, row.rect.origin.y + 4.0, 18.0, 28.0);

            let fallback_cmd = emitted
                .output
                .icons
                .iter()
                .find(|cmd| icon_rect.contains_point(cmd.rect.center()))
                .unwrap_or_else(|| {
                    panic!(
                        "row {target_id} must emit deferred fallback IconDrawCommand when symbol font is disabled"
                    )
                });
            assert_eq!(
                fallback_cmd.source,
                IconSource::fluent(expected_icon),
                "row {target_id} fallback icon source mismatch"
            );
            assert_eq!(
                fallback_cmd.options.size,
                Some(16.0),
                "row {target_id} fallback icon must lock 16px optical size"
            );

            let icon_glyph_count = emitted
                .output
                .primitives
                .iter()
                .filter(|p| {
                    p.prim_type() == PrimType::Glyph
                        && p.local_pos[0] >= icon_rect.origin.x
                        && p.local_pos[0] <= icon_rect.max().x
                        && p.local_pos[1] >= icon_rect.origin.y
                        && p.local_pos[1] <= icon_rect.max().y
                })
                .count();
            assert_eq!(
                icon_glyph_count, 0,
                "row {target_id} must not emit tofu glyphs in icon slot before icon resolution"
            );
        }

        // 经统一 `IconEmitContext` 解析到共享 `IconAtlas` 后，每个回退图标槽位应产出 1 枚 R8 `PrimType::Glyph`。
        let mut atlas = unbound_icons::IconAtlas::new();
        atlas.begin_frame(1);
        let mut icon_ctx = crate::icon_renderer::IconEmitContext::new(&mut atlas, 1.0);
        icon_ctx.resolve_widget_output(&mut emitted.output);
        assert!(
            emitted.output.icons.is_empty(),
            "all deferred navigation icons must be drained after resolution"
        );

        let r8_layers = unbound_icons::ICON_R8_BASE_LAYER
            ..(unbound_icons::ICON_R8_BASE_LAYER + unbound_icons::ICON_R8_MAX_PAGES);
        for (target_id, _) in expected_fallbacks {
            let row = emitted
                .layout
                .rows
                .iter()
                .find(|r| r.item_id() == Some(target_id))
                .expect("expected nav row to exist");
            let icon_x = row.rect.origin.x + 12.0;
            let icon_rect = Rect::new(icon_x - 1.0, row.rect.origin.y + 4.0, 18.0, 28.0);

            let resolved: Vec<_> = emitted
                .output
                .primitives
                .iter()
                .filter(|p| {
                    p.prim_type() == PrimType::Glyph
                        && icon_rect.contains_point(Vec2::new(
                            p.local_pos[0] + p.size[0] * 0.5,
                            p.local_pos[1] + p.size[1] * 0.5,
                        ))
                })
                .collect();
            assert_eq!(
                resolved.len(),
                1,
                "row {target_id} must resolve to exactly 1 R8 Glyph primitive"
            );
            assert!(
                r8_layers.contains(&resolved[0].border_token_or_tex),
                "row {target_id} resolved icon must sample from R8 icon atlas layer"
            );
            assert!((resolved[0].size[0] - 16.0).abs() < 0.5);
            assert!((resolved[0].size[1] - 16.0).abs() < 0.5);
        }
    }

    #[test]
    fn expand_animation_mid_frames_preserve_icon_anchor_header_clip_and_scrollbar_bounds() {
        let rect = Rect::new(16.0, 16.0, 640.0, 260.0);
        let owner_node = 203_u64;
        let track_node = scrollbar_track_node(owner_node, ScrollbarAxis::Vertical);
        let open = 220.0_f32;
        let compact = NAVIGATION_VIEW_COMPACT_PANE_LENGTH;
        let expected_icon_x = rect.origin.x + NAVIGATION_VIEW_PANE_PADDING + 12.0;

        let mut items = vec![
            NavigationViewMenuItem::header("Workspace Navigation Section"),
            NavigationViewMenuItem::item(
                NavigationViewItem::new(1, "Home").with_icon(FluentIcon::Grid),
            ),
        ];
        for i in 2..=12_u64 {
            items.push(NavigationViewMenuItem::item(
                NavigationViewItem::new(i, format!("Section {i}")).with_icon(FluentIcon::Layers),
            ));
        }
        let desc = NavigationViewDesc::new(rect, items)
            .pane_display_mode(NavigationViewPaneDisplayMode::Left)
            .open_pane_length(open)
            .is_pane_open(true)
            .is_back_button_visible(NavigationViewBackButtonVisible::Collapsed)
            .selected_item(Some(1));

        let mut state = NavigationViewState::from_desc(&desc);
        state.set_animations_enabled(true, &desc);

        let mut engine = TextEngine::new();
        engine.set_symbol_font_policy(SymbolFontPolicy::Disabled);
        let mut cache = GlyphCache::new();
        let mut ctx = TextCtx {
            engine: &mut engine,
            cache: &mut cache,
            atlas_clock: 1,
            raster_scale: 1.0,
            caret_blink_visible: true,
        };

        let mut prev_header_max_right = 0.0_f32;
        for t in [0.0_f32, 0.25, 0.5, 0.75, 1.0] {
            state.pane_width_spring.value = compact + (open - compact) * t;
            let emitted =
                emit_navigation_view(owner_node, &desc, ControlState::default(), &state, &mut ctx);
            let pane_right = emitted.layout.pane_rect.max().x;

            // 1. 一级图标水平锚点 0px 跳变。
            let home_row = emitted
                .layout
                .rows
                .iter()
                .find(|r| r.item_id() == Some(1))
                .expect("Home row must exist");
            let grid_cmd = emitted
                .output
                .icons
                .iter()
                .find(|c| {
                    c.source == IconSource::fluent(FluentIcon::Grid)
                        && c.rect.origin.y >= home_row.rect.origin.y
                        && c.rect.origin.y <= home_row.rect.max().y
                })
                .expect("Home FluentIcon::Grid draw command must exist");
            let primary_icon_x = grid_cmd.rect.origin.x;
            assert!(
                (primary_icon_x - expected_icon_x).abs() < 1e-3,
                "primary icon drifted at t={t}: got {primary_icon_x}, expected {expected_icon_x}"
            );

            // 2. 分组标题右缘裁剪连续且不越过窗格右缘。
            let header_row = emitted
                .layout
                .rows
                .iter()
                .find(|r| matches!(r.kind, NavigationViewRowKind::Header { .. }));
            if t <= 0.01 {
                assert!(
                    header_row.is_none(),
                    "header row must be hidden at collapsed frame t={t}"
                );
            } else {
                let header_row = header_row.expect("Header row must exist when expanded");
                let header_rights: Vec<f32> = emitted
                    .output
                    .primitives
                    .iter()
                    .filter(|p| {
                        p.prim_type() == PrimType::Glyph
                            && p.local_pos[1] >= header_row.rect.origin.y
                            && p.local_pos[1] <= header_row.rect.max().y
                            && p.local_pos[0] < pane_right + 1.0
                    })
                    .map(|p| p.local_pos[0] + p.size[0])
                    .collect();
                assert!(
                    !header_rights.is_empty(),
                    "header glyphs must be emitted at expand frame t={t}"
                );
                let max_right = header_rights
                    .iter()
                    .copied()
                    .fold(f32::NEG_INFINITY, f32::max);
                assert!(
                    max_right <= pane_right + 0.5,
                    "header right edge {max_right} exceeded pane right {pane_right} at t={t}"
                );
                assert!(
                    max_right + 0.5 >= prev_header_max_right,
                    "header clipped right edge regressed from {prev_header_max_right} to {max_right} at t={t}"
                );
                prev_header_max_right = max_right;
            }

            // 3. 滚动条贴合窗格右缘且无越界（t > 0.01 时常显细指示条，t == 0.0 静止折叠态自动隐藏）。
            let track_hit = emitted
                .output
                .sub_hits
                .iter()
                .find(|h| h.node == track_node);
            if t <= 0.01 {
                assert!(
                    track_hit.is_none(),
                    "collapsed idle pane must auto-hide scrollbar at t={t}"
                );
            } else {
                let track =
                    track_hit.expect("overflowing expanding pane must emit scrollbar track");
                assert!(
                    (track.bounds.max().x - pane_right).abs() < 1e-3,
                    "scrollbar track right {} must hug pane right {} at t={t}",
                    track.bounds.max().x,
                    pane_right
                );
                assert!(
                    track.bounds.max().x <= pane_right,
                    "scrollbar track right {} overflowed pane right {pane_right} at t={t}",
                    track.bounds.max().x
                );
            }
        }
    }

    #[test]
    fn overflowing_left_navigation_view_clips_main_menu_rows_without_clipping_footer_or_scrollbar()
    {
        let rect = Rect::new(16.0, 16.0, 640.0, 260.0);
        let owner_node = 204_u64;
        let mut items = vec![
            NavigationViewMenuItem::header("Workspace"),
            NavigationViewMenuItem::item(
                NavigationViewItem::new(1, "Home").with_icon(FluentIcon::Home),
            ),
            NavigationViewMenuItem::separator(),
        ];
        for i in 2..=12_u64 {
            items.push(NavigationViewMenuItem::item(
                NavigationViewItem::new(i, format!("Section {i}")).with_icon(FluentIcon::Layers),
            ));
        }
        let footer = vec![NavigationViewMenuItem::item(
            NavigationViewItem::new(900, "Account").with_icon(FluentIcon::Folder),
        )];
        let desc = NavigationViewDesc::new(rect, items)
            .footer_menu_items(footer)
            .is_settings_visible(true)
            .pane_display_mode(NavigationViewPaneDisplayMode::Left)
            .open_pane_length(220.0)
            .is_pane_open(true)
            .is_back_button_visible(NavigationViewBackButtonVisible::Collapsed)
            .selected_item(Some(1));

        let mut state = NavigationViewState::from_desc(&desc);
        state.set_animations_enabled(false, &desc);

        let mut engine = TextEngine::new();
        engine.set_symbol_font_policy(SymbolFontPolicy::Disabled);
        let mut cache = GlyphCache::new();
        let mut ctx = TextCtx {
            engine: &mut engine,
            cache: &mut cache,
            atlas_clock: 1,
            raster_scale: 1.0,
            caret_blink_visible: true,
        };

        let emitted =
            emit_navigation_view(owner_node, &desc, ControlState::default(), &state, &mut ctx);
        let layout = &emitted.layout;
        assert!(
            layout.menu_content_height > layout.menu_viewport_rect.height(),
            "test fixture must overflow the main menu viewport"
        );

        // 1. 局部裁剪表应包含精确指向 `menu_viewport_rect` 的 AABB 裁剪节点。
        assert_eq!(emitted.output.clips.len(), 1);
        assert_eq!(
            emitted.output.clips[0],
            GpuClipNode::from_aabb(layout.menu_viewport_rect.to_min_max_array())
        );

        // 2. Left 展开态窗格背景保持 `Token::NONE`（遵守 ADR-0026 云母透底）且未受主菜单裁剪。
        let pane_bg = emitted
            .output
            .primitives
            .first()
            .expect("pane background primitive must exist");
        assert_eq!(pane_bg.fill_token_or_uv, u32::from(Token::NONE.raw()));
        assert_eq!(pane_bg.clip_idx, CLIP_NONE);

        // 3. 主菜单行图元（从行背景到单项焦点环）全部绑定局部裁剪索引 0。
        let approx = |a: f32, b: f32| (a - b).abs() < 0.25;
        let prims = &emitted.output.primitives;
        let main_item_rows: Vec<&NavigationViewRow> = layout
            .rows
            .iter()
            .filter(|r| matches!(r.kind, NavigationViewRowKind::Item { .. }))
            .collect();
        assert!(!main_item_rows.is_empty());
        let mut cursor = 0usize;
        for row in &main_item_rows {
            let rel_start = prims[cursor..]
                .iter()
                .position(|p| {
                    approx(p.local_pos[0], row.rect.origin.x)
                        && approx(p.local_pos[1], row.rect.origin.y)
                        && approx(p.size[0], row.rect.width())
                        && approx(p.size[1], row.rect.height())
                })
                .expect("main menu row background must exist");
            let start_idx = cursor + rel_start;
            assert_eq!(
                prims[start_idx].clip_idx,
                0,
                "main menu row {:?} background must bind local menu_clip_idx 0",
                row.item_id()
            );
            cursor = start_idx + 1;
        }

        // 主菜单行之后发射的图元（页脚行、页脚顶部分隔线、滚动条、外框焦点环）必须全部保持 `CLIP_NONE`。
        let last_clipped_idx = prims
            .iter()
            .rposition(|p| p.clip_idx == 0)
            .expect("main menu rows must emit clipped primitives");
        let trailing = &prims[last_clipped_idx + 1..];
        assert!(
            trailing.iter().all(|p| p.clip_idx == CLIP_NONE),
            "footer, separator, scrollbar, and outer focus primitives must keep CLIP_NONE"
        );

        // 4. 页脚行（FooterItem 与 Settings）位于主菜单裁剪区间之后且保持 `CLIP_NONE`。
        let footer_rows: Vec<&NavigationViewRow> = layout
            .rows
            .iter()
            .filter(|r| {
                matches!(
                    r.kind,
                    NavigationViewRowKind::FooterItem { .. } | NavigationViewRowKind::Settings
                )
            })
            .collect();
        assert_eq!(footer_rows.len(), 2);
        for row in &footer_rows {
            let footer_bg = trailing
                .iter()
                .find(|p| {
                    approx(p.local_pos[0], row.rect.origin.x)
                        && approx(p.local_pos[1], row.rect.origin.y)
                        && approx(p.size[0], row.rect.width())
                        && approx(p.size[1], row.rect.height())
                })
                .expect("footer row background must exist after main menu clipped span");
            assert_eq!(footer_bg.clip_idx, CLIP_NONE);
        }

        // 5. `FooterMenuItemsTopSeparator` 保持 `CLIP_NONE`。
        let top_sep = trailing
            .iter()
            .find(|p| {
                approx(p.local_pos[0], layout.pane_rect.origin.x)
                    && approx(p.local_pos[1], layout.menu_viewport_rect.max().y)
                    && approx(p.size[1], 1.0)
                    && p.fill_token_or_uv == u32::from(Token::DIVIDER.raw())
            })
            .expect("FooterMenuItemsTopSeparator must be emitted");
        assert_eq!(top_sep.clip_idx, CLIP_NONE);

        // 6. 滚动条图元保持 `CLIP_NONE`。
        let bar_desc = desc
            .menu_scrollbar_desc(layout, &state, false)
            .expect("overflowing pane must produce scrollbar desc");
        let bar_out = emit_scrollbar(owner_node, &bar_desc);
        assert!(
            !bar_out.is_empty(),
            "overflowing pane must emit scrollbar primitives"
        );
        for bar_prim in &bar_out.output.primitives {
            let matched = trailing
                .iter()
                .find(|p| {
                    approx(p.local_pos[0], bar_prim.local_pos[0])
                        && approx(p.local_pos[1], bar_prim.local_pos[1])
                        && approx(p.size[0], bar_prim.size[0])
                        && approx(p.size[1], bar_prim.size[1])
                })
                .expect("emitted scrollbar primitive must exist in trailing unclipped span");
            assert_eq!(matched.clip_idx, CLIP_NONE);
        }
    }

    #[test]
    fn auto_suggest_box_supports_ime_and_search_matcher_pinyin_lookup() {
        let desc = NavigationViewDesc::new(
            Rect::new(0.0, 0.0, 960.0, 640.0),
            vec![
                NavigationViewMenuItem::item(NavigationViewItem::new(
                    1,
                    "性能分析", // lang-ok: pinyin matching sample
                )),
                NavigationViewMenuItem::item(NavigationViewItem::new(
                    2,
                    "资源管理", // lang-ok: pinyin matching sample
                )),
            ],
        )
        .with_auto_suggest_box("Search...");

        let mut state = NavigationViewState::from_desc(&desc);
        assert!(state.invoke_item(&desc, NAVIGATION_VIEW_SEARCH_BUTTON_ID));
        assert!(state.search_focused);

        let pre = state.reduce_search_text(TextInputEvent::ImePreedit {
            text: "xn".to_owned(),
            cursor: Some(2),
        });
        assert!(pre.changed);
        assert!(state.is_search_composing());

        let com = state.reduce_search_text(TextInputEvent::ImeCommit {
            text: "xnfx".to_owned(),
        });
        assert!(com.changed);
        assert!(!state.is_search_composing());
        assert_eq!(state.search_query(), "xnfx");

        let hits = state.search_menu_items(&desc);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].0, 1);
    }

    #[test]
    fn pointer_click_clears_keyboard_focus_ring_and_content_body_rect_avoids_header() {
        let desc = NavigationViewDesc::new(
            Rect::new(0.0, 0.0, 1080.0, 680.0),
            vec![
                NavigationViewMenuItem::item(NavigationViewItem::new(1, "Overview")),
                NavigationViewMenuItem::item(NavigationViewItem::new(2, "Details")),
            ],
        )
        .header("Overview");
        let mut state = NavigationViewState::from_desc(&desc);
        state.focused_item_id = Some(1);
        let layout = desc.compute_layout(&state);

        let header = layout.header_rect.expect("header rect");
        let body = layout.content_body_rect();
        assert!(
            body.origin.y >= header.max().y,
            "content_body_rect must start below header_rect"
        );

        let second_row = layout
            .rows
            .iter()
            .find(|row| row.item_id() == Some(2))
            .expect("second row");
        assert!(state.handle_pointer_down(&desc, &layout, second_row.rect.center()));
        assert_eq!(state.focused_item_id, None);
    }

    #[test]
    fn navigation_view_docked_pane_stays_transparent_and_overlay_emits_panel_surface_chrome() {
        let items = vec![
            NavigationViewMenuItem::item(NavigationViewItem::new(1, "Home")),
            NavigationViewMenuItem::item(NavigationViewItem::new(2, "Settings")),
        ];
        let mut engine = TextEngine::new();
        let mut cache = GlyphCache::new();
        let mut ctx = TextCtx {
            engine: &mut engine,
            cache: &mut cache,
            atlas_clock: 1,
            raster_scale: 1.0,
            caret_blink_visible: true,
        };

        // 1. Left 常驻侧栏（默认）：保持透明以透出窗口级 Mica / MicaAlt，不发射 SurfaceChrome::panel
        let left_desc = NavigationViewDesc::new(Rect::new(0.0, 0.0, 1200.0, 720.0), items.clone())
            .pane_display_mode(NavigationViewPaneDisplayMode::Left);
        let mut left_state = NavigationViewState::from_desc(&left_desc);
        left_state.set_animations_enabled(false, &left_desc);
        let left_out =
            emit_navigation_view(90, &left_desc, ControlState::default(), &left_state, &mut ctx);
        assert!(left_out.backdrop.is_none());
        assert!(left_out.output.surfaces.is_empty());

        let mut left_col = crate::SceneCollector::new(0);
        left_col.set_surface_context(crate::SurfaceContext::default());
        left_col.push(90, left_out.output);
        assert!(left_col.backdrops.is_empty());

        // 2. LeftCompact 常驻折叠态（未展开 Overlay）：同样保持透明，不发射 SurfaceChrome::panel
        let compact_closed_desc =
            NavigationViewDesc::new(Rect::new(0.0, 0.0, 800.0, 600.0), items.clone())
                .pane_display_mode(NavigationViewPaneDisplayMode::LeftCompact)
                .is_pane_open(false);
        let mut compact_closed_state = NavigationViewState::from_desc(&compact_closed_desc);
        compact_closed_state.set_animations_enabled(false, &compact_closed_desc);
        let compact_closed_out = emit_navigation_view(
            92,
            &compact_closed_desc,
            ControlState::default(),
            &compact_closed_state,
            &mut ctx,
        );
        assert!(compact_closed_out.backdrop.is_none());
        assert!(compact_closed_out.output.surfaces.is_empty());

        let mut compact_closed_col = crate::SceneCollector::new(0);
        compact_closed_col.set_surface_context(crate::SurfaceContext::default());
        compact_closed_col.push(92, compact_closed_out.output);
        assert!(compact_closed_col.backdrops.is_empty());

        // 2.5 Top 顶部导航条（非 Overlay）：按 ADR-0026 保持透明以透出窗口级 Mica，不发射 SurfaceChrome::panel
        let top_desc = NavigationViewDesc::new(Rect::new(0.0, 0.0, 1200.0, 720.0), items.clone())
            .pane_display_mode(NavigationViewPaneDisplayMode::Top);
        let mut top_state = NavigationViewState::from_desc(&top_desc);
        top_state.set_animations_enabled(false, &top_desc);
        let top_out =
            emit_navigation_view(94, &top_desc, ControlState::default(), &top_state, &mut ctx);
        assert!(top_out.backdrop.is_none());
        assert!(top_out.output.surfaces.is_empty());

        let mut top_col = crate::SceneCollector::new(0);
        top_col.set_surface_context(crate::SurfaceContext::default());
        top_col.push(94, top_out.output);
        assert!(top_col.backdrops.is_empty());

        // 3. Left 常驻侧栏显式传入 surface_override：按调用方覆写发射 SurfaceRole::Panel
        let override_desc = left_desc
            .clone()
            .with_surface_override(SurfaceOverride::Style(crate::SurfaceStyle::Solid));
        let override_out = emit_navigation_view(
            93,
            &override_desc,
            ControlState::default(),
            &left_state,
            &mut ctx,
        );
        assert_eq!(override_out.output.surfaces.len(), 1);
        assert_eq!(
            override_out.output.surfaces[0].role,
            crate::SurfaceRole::Panel
        );

        let mut override_col = crate::SceneCollector::new(0);
        override_col.set_surface_context(crate::SurfaceContext::default());
        override_col.push(93, override_out.output);
        assert!(override_col.backdrops.is_empty());
        assert_eq!(override_col.primitives[0].opacity(), 1.0);

        // 4. LeftCompact 展开 Overlay 浮层面板：在 Acrylic 下发射 Pane 模糊与 SurfaceRole::Panel，在 Flat 下阴影归零且 0 模糊
        let compact_desc =
            NavigationViewDesc::new(Rect::new(0.0, 0.0, 800.0, 600.0), items)
                .pane_display_mode(NavigationViewPaneDisplayMode::LeftCompact)
                .is_pane_open(true);
        let mut compact_state = NavigationViewState::from_desc(&compact_desc);
        compact_state.set_animations_enabled(false, &compact_desc);
        let compact_out = emit_navigation_view(
            91,
            &compact_desc,
            ControlState::default(),
            &compact_state,
            &mut ctx,
        );
        assert_eq!(
            compact_out.backdrop.as_ref().map(|b| b.preset),
            Some(unbound_theme::AcrylicPreset::Pane)
        );
        assert_eq!(compact_out.output.surfaces.len(), 1);
        assert_eq!(
            compact_out.output.surfaces[0].role,
            crate::SurfaceRole::Panel
        );

        let mut acrylic_col = crate::SceneCollector::new(0);
        acrylic_col.set_surface_context(crate::SurfaceContext::default());
        acrylic_col.push(91, compact_out.output.clone());
        assert_eq!(acrylic_col.backdrops.len(), 1);
        assert_eq!(
            acrylic_col.backdrops[0].preset,
            unbound_theme::AcrylicPreset::Pane
        );

        let mut flat_col = crate::SceneCollector::new(0);
        flat_col.set_surface_context(crate::SurfaceContext {
            theme: unbound_theme::ThemeKind::Dark,
            style: crate::SurfaceStyle::Flat,
            system_transparency_enabled: true,
            corner: unbound_theme::CornerContext::default(),
        });
        flat_col.push(91, compact_out.output);
        assert!(flat_col.backdrops.is_empty());
        assert_eq!(flat_col.primitives[0].shadow_blur, 0);
        assert_eq!(flat_col.primitives[0].opacity(), 1.0);
    }

    #[test]
    fn navigation_view_widget_icon_emits_color_and_duotone_with_stable_shape() {
        use unbound_gpu::data::PrimType;
        use unbound_icons::{DuotonePreset, FluentColorIcon, IconAtlas, IconSource};
        use unbound_text::{GlyphCache, TextEngine};

        use crate::PointerPhase;
        use crate::icon_renderer::IconEmitContext;
        use crate::shell::WidgetIcon;

        assert_eq!(
            NavigationViewIcon::from(FluentColorIcon::Home),
            NavigationViewIcon::Widget(WidgetIcon::fluent_color(FluentColorIcon::Home))
        );
        assert_eq!(
            NavigationViewIcon::from(IconSource::fluent(FluentIcon::Search)),
            NavigationViewIcon::Widget(WidgetIcon::fluent(FluentIcon::Search))
        );
        assert_eq!(
            NavigationViewIcon::from(WidgetIcon::duotone_source(DuotonePreset::NavigationPane)),
            NavigationViewIcon::Widget(WidgetIcon::duotone_source(DuotonePreset::NavigationPane))
        );

        let desc = NavigationViewDesc::new(
            Rect::new(0.0, 0.0, 960.0, 600.0),
            vec![
                NavigationViewMenuItem::item(
                    NavigationViewItem::new(1, "Home").with_icon(FluentColorIcon::Home),
                ),
                NavigationViewMenuItem::item(
                    NavigationViewItem::new(2, "Files")
                        .with_icon(WidgetIcon::duotone_source(DuotonePreset::NavigationPane)),
                ),
                NavigationViewMenuItem::item(
                    NavigationViewItem::new(3, "Disabled")
                        .with_icon(FluentColorIcon::Settings)
                        .enabled(false),
                ),
            ],
        )
        .pane_display_mode(NavigationViewPaneDisplayMode::Left)
        .is_settings_visible(false)
        .selected_item(Some(1));

        let mut atlas = IconAtlas::new();
        atlas.begin_frame(1);
        let mut engine = TextEngine::new();
        let mut cache = GlyphCache::new();

        let mut expanded_counts = Vec::with_capacity(24);
        let mut collapsed_counts = Vec::with_capacity(24);

        for is_open in [true, false] {
            let mode_desc = desc.clone().is_pane_open(is_open);
            let mut state = NavigationViewState::from_desc(&mode_desc);
            state.set_animations_enabled(false, &mode_desc);
            for phase in [
                PointerPhase::Idle,
                PointerPhase::Hovered,
                PointerPhase::Pressed,
            ] {
                for focused in [false, true] {
                    for disabled in [false, true] {
                        for selected in [false, true] {
                            let ctrl = ControlState {
                                phase,
                                focused,
                                focus_visible: focused,
                                disabled,
                                selected,
                            };
                            let mut text_ctx = TextCtx {
                                engine: &mut engine,
                                cache: &mut cache,
                                atlas_clock: 1,
                                raster_scale: 1.0,
                                caret_blink_visible: true,
                            };
                            let mut emitted = emit_navigation_view(
                                100,
                                &mode_desc,
                                ctrl,
                                &state,
                                &mut text_ctx,
                            );
                            let has_color = emitted.output.icons.iter().any(|c| {
                                c.source == IconSource::fluent_color(FluentColorIcon::Home)
                            });
                            let has_duotone = emitted.output.icons.iter().any(|c| {
                                c.source == IconSource::duotone(DuotonePreset::NavigationPane)
                            });
                            assert!(has_color, "FluentColorIcon::Home command must be emitted");
                            assert!(
                                has_duotone,
                                "DuotonePreset::NavigationPane command must be emitted"
                            );
                            IconEmitContext::new(&mut atlas, 1.0)
                                .resolve_widget_output(&mut emitted.output);
                            let img_count = emitted
                                .output
                                .primitives
                                .iter()
                                .filter(|p| p.prim_type() == PrimType::Image)
                                .count();
                            assert_eq!(img_count, 2);
                            if is_open {
                                expanded_counts.push(emitted.output.primitives.len());
                            } else {
                                collapsed_counts.push(emitted.output.primitives.len());
                            }
                        }
                    }
                }
            }
        }
        assert!(expanded_counts.iter().all(|&c| c == expanded_counts[0]));
        assert!(collapsed_counts.iter().all(|&c| c == collapsed_counts[0]));
    }

    #[test]
    fn unfocused_navigation_view_suppresses_stale_focused_item_id_visual() {
        let mut engine = TextEngine::new();
        let mut cache = GlyphCache::new();
        let mut text_ctx = TextCtx {
            engine: &mut engine,
            cache: &mut cache,
            atlas_clock: 0,
            raster_scale: 1.0,
            caret_blink_visible: true,
        };
        let desc = NavigationViewDesc::new(
            Rect::new(0.0, 0.0, 640.0, 420.0),
            vec![
                NavigationViewMenuItem::Item(NavigationViewItem::new(1, "Home")),
                NavigationViewMenuItem::Item(NavigationViewItem::new(2, "Settings")),
            ],
        );
        let state = NavigationViewState {
            focused_item_id: Some(1),
            ..NavigationViewState::default()
        };

        let unfocused =
            emit_navigation_view(7001, &desc, ControlState::default(), &state, &mut text_ctx);
        assert!(
            unfocused.output.focus_visual.is_none(),
            "unfocused NavigationView must not emit focus_visual even when state.focused_item_id is stale"
        );

        let pointer_focused = emit_navigation_view(
            7001,
            &desc,
            ControlState {
                focused: true,
                focus_visible: false,
                ..ControlState::default()
            },
            &state,
            &mut text_ctx,
        );
        assert!(
            pointer_focused.output.focus_visual.is_none(),
            "pointer-focused NavigationView without focus_visible must not emit focus_visual"
        );

        let keyboard_focused = emit_navigation_view(
            7001,
            &desc,
            ControlState {
                focused: true,
                focus_visible: true,
                ..ControlState::default()
            },
            &state,
            &mut text_ctx,
        );
        assert!(
            keyboard_focused.output.focus_visual.is_some(),
            "keyboard-focused NavigationView with focus_visible must emit focus_visual"
        );
    }

    #[test]
    fn navigation_view_infer_transition_handles_top_and_sidebar_modes() {
        let items = vec![
            NavigationViewMenuItem::item(NavigationViewItem::new(1, "Home")),
            NavigationViewMenuItem::item(
                NavigationViewItem::new(2, "Library").with_children(vec![
                    NavigationViewMenuItem::item(NavigationViewItem::new(21, "Pinned")),
                ]),
            ),
            NavigationViewMenuItem::item(NavigationViewItem::new(3, "Explore")),
        ];

        let top_desc = NavigationViewDesc::new(Rect::new(0.0, 0.0, 1280.0, 720.0), items.clone())
            .pane_display_mode(NavigationViewPaneDisplayMode::Top);
        assert_eq!(
            top_desc.infer_transition(None, 1),
            crate::frame::NavigationTransitionInfo::Entrance
        );
        assert_eq!(
            top_desc.infer_transition(Some(1), 1),
            crate::frame::NavigationTransitionInfo::Suppress
        );
        assert_eq!(
            top_desc.infer_transition(Some(1), 3),
            crate::frame::NavigationTransitionInfo::SlideFromRight
        );
        assert_eq!(
            top_desc.infer_transition(Some(3), 1),
            crate::frame::NavigationTransitionInfo::SlideFromLeft
        );

        let left_desc = NavigationViewDesc::new(Rect::new(0.0, 0.0, 1280.0, 720.0), items)
            .pane_display_mode(NavigationViewPaneDisplayMode::Left);
        assert_eq!(
            left_desc.infer_transition(Some(1), 3),
            crate::frame::NavigationTransitionInfo::SlideFromBottom
        );
        assert_eq!(
            left_desc.infer_transition(Some(3), 1),
            crate::frame::NavigationTransitionInfo::SlideFromTop
        );
        // 跨层级或跳转至 Settings 页脚时使用 Entrance 微升。
        assert_eq!(
            left_desc.infer_transition(Some(1), 21),
            crate::frame::NavigationTransitionInfo::Entrance
        );
        assert_eq!(
            left_desc.infer_transition(Some(1), NAVIGATION_VIEW_SETTINGS_ID),
            crate::frame::NavigationTransitionInfo::Entrance
        );
    }

    #[test]
    fn navigation_view_state_respects_motion_policy() {
        let items = vec![
            NavigationViewMenuItem::item(NavigationViewItem::new(1, "Home")),
            NavigationViewMenuItem::item(NavigationViewItem::new(2, "Files")),
            NavigationViewMenuItem::item(NavigationViewItem::new(3, "Tools")),
        ];
        let desc = NavigationViewDesc::new(Rect::new(0.0, 0.0, 1280.0, 720.0), items)
            .pane_display_mode(NavigationViewPaneDisplayMode::Left)
            .selected_item(Some(1));

        let mut normal = NavigationViewState::from_desc(&desc);
        let mut fast = NavigationViewState::from_desc(&desc);
        normal.set_pane_open(false, &desc);
        fast.set_pane_open(false, &desc);

        assert!(normal.tick_with_policy(0.016, &desc, unbound_anim::MotionPolicy::normal()));
        let _ = fast.tick_with_policy(0.016, &desc, unbound_anim::MotionPolicy::new(false, 2.0));
        assert!(
            fast.pane_width_spring.value < normal.pane_width_spring.value,
            "2x speed_scale must collapse pane further in the same dt"
        );

        let mut reduced = NavigationViewState::from_desc(&desc);
        reduced.set_pane_open(false, &desc);
        assert!(reduced.is_animating());
        assert!(!reduced.tick_with_policy(0.001, &desc, unbound_anim::MotionPolicy::reduced()));
        assert!(!reduced.is_animating());
        assert_eq!(
            reduced.pane_width_spring.value,
            desc.compact_pane_length
        );
    }

    #[test]
    fn wheel_routes_to_overflow_popup_and_flyout_when_open() {
        // 1. Top 溢出菜单打开时，滚轮写入 `overflow_scroll_y` 而非主窗格 `scroll_offset`。
        let top_items: Vec<NavigationViewMenuItem> = (1..=20u64)
            .map(|id| NavigationViewMenuItem::item(NavigationViewItem::new(id, format!("Section {id}"))))
            .collect();
        let top_rect = Rect::new(0.0, 0.0, 320.0, 220.0);
        let top_desc = NavigationViewDesc::new(top_rect, top_items)
            .pane_display_mode(NavigationViewPaneDisplayMode::Top);
        let mut top_state = NavigationViewState::from_desc(&top_desc);
        top_state.overflow_menu_open = true;
        let outcome = top_desc.reduce(
            &mut top_state,
            top_rect,
            &WidgetInputEvent::Wheel {
                delta: Vec2::new(0.0, -48.0),
            },
            &WidgetReduceCtx::default(),
        );
        assert!(outcome.consumed, "wheel over open overflow menu must be consumed");
        assert!(
            top_state.overflow_scroll_y > 0.0,
            "overflow_scroll_y must advance, got {}",
            top_state.overflow_scroll_y
        );
        assert_eq!(top_state.scroll_offset, 0.0);

        // 2. 子菜单 Flyout 打开时，滚轮写入 `flyout_scroll_y`。
        let children: Vec<NavigationViewMenuItem> = (100..120u64)
            .map(|id| {
                NavigationViewMenuItem::item(NavigationViewItem::new(id, format!("Child {id}")))
            })
            .collect();
        let parent = NavigationViewItem::new(1, "Parent").with_children(children);
        let fly_rect = Rect::new(0.0, 0.0, 360.0, 220.0);
        let fly_desc = NavigationViewDesc::new(fly_rect, vec![NavigationViewMenuItem::item(parent)])
            .pane_display_mode(NavigationViewPaneDisplayMode::LeftCompact)
            .is_pane_open(false);
        let mut fly_state = NavigationViewState::from_desc(&fly_desc);
        fly_state.open_flyout_parent_id = Some(1);
        let fly_outcome = fly_desc.reduce(
            &mut fly_state,
            fly_rect,
            &WidgetInputEvent::Wheel {
                delta: Vec2::new(0.0, -48.0),
            },
            &WidgetReduceCtx::default(),
        );
        assert!(fly_outcome.consumed, "wheel over open flyout must be consumed");
        assert!(
            fly_state.flyout_scroll_y > 0.0,
            "flyout_scroll_y must advance, got {}",
            fly_state.flyout_scroll_y
        );
    }
}
