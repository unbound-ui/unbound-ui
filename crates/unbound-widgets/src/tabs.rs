//! 标签页栏：水平滚动的标签页行，带动画选中指示器与 Win11 壳层卡片融合形态。
//!
//! 标签页栏仅持有标识与几何信息，从不持有内容。每个标签页由单独调用输出，
//! 以便关闭按钮拥有独立的命中区域，且调用方可在标签页内放置任意标签字形四边形。

use accesskit::Role;
use unbound_a11y::A11yNode;
use unbound_anim::{MotionCategory, MotionPolicy, Spring};
use unbound_gpu::data::{GpuPrimitiveInstance, PrimType, SubElement};
use unbound_icons::FluentIcon;
use unbound_input::{
    CursorKind, FocusScope, HitRegion, RovingOrientation, RovingPolicy, ScopeId, Shape,
    TabNavigationMode,
};
use unbound_math::{Rect, Vec2};
use unbound_text::GlyphQuad;
use unbound_theme::{TabSizingSettings, TabWidthModePreference, Token};

use crate::frame::{NavigationTransitionInfo, infer_horizontal_transition};
use crate::primitive::{glyphs_with_opacity, instance, outset_outline_radii, surface};
use crate::shell::{WidgetIcon, push_icon_badge_command, push_widget_icon_command_with_opacity};
use crate::shell_chrome_tabs::{
    SHELL_CHROME_ACTIVE_FONT_WEIGHT, SHELL_CHROME_CLOSE_GLYPH_SIZE, SHELL_CHROME_CLOSE_HIT_SIZE,
    SHELL_CHROME_CORNER_RADIUS, SHELL_CHROME_FONT_SIZE, SHELL_CHROME_INACTIVE_FONT_WEIGHT,
    SHELL_CHROME_ITEM_HEIGHT, SHELL_CHROME_LEFT_INSET,
    SHELL_CHROME_TOP_INSET, ShellChromeTabTokens, emit_shell_chrome_close_button_primitives,
    emit_shell_chrome_concave_flares, emit_shell_chrome_tab_card_surface,
    emit_shell_chrome_tab_divider, shell_chrome_attached_top_inset, shell_chrome_card_radii,
};
use crate::switch::CONTROL_LAYER;
use crate::tab_strip_actions::{
    TAB_STRIP_ACTION_BUTTON_WIDTH, TAB_STRIP_ACTION_DIVIDER_GAP, TAB_STRIP_ACTION_DIVIDER_H,
    TAB_STRIP_ACTION_DIVIDER_W, TAB_STRIP_ACTION_GAP, TabStripAction,
    TabStripActionButtonSpec, emit_tab_strip_action_button, emit_tab_strip_divider,
};
use crate::{ControlState, PointerPhase, WidgetOutput};
use unbound_input::KeyName;
use crate::ergonomics::{TextCtx, UiWidget, WidgetInputEvent, WidgetIntent, WidgetReduceCtx, WidgetReduceOutcome};

/// 单个标签页的默认宽度（逻辑像素）。
///
/// 落在 WinUI `TabViewItemMinWidth = 100` 与 `TabViewItemMaxWidth = 240` 之间。
pub const TAB_WIDTH: f32 = 140.0;

/// 自适应模式下单个标签页的最小宽度（WinUI `TabViewItemMinWidth = 100`）。
pub const TAB_MIN_WIDTH: f32 = 140.0;

/// 自适应模式下单个标签页的最大宽度（WinUI `TabViewItemMaxWidth = 240`）。
pub const TAB_MAX_WIDTH: f32 = 240.0;

/// 标签页栏默认高度（对齐 Win11 融合标题栏 `48px`：`38px` 标签卡片 + `10px` 顶部留白）。
pub const TAB_STRIP_HEIGHT: f32 = 48.0;

/// 标准小组件标签（WinUI 3 `SelectorBar` 风格）悬停柔底圆角半径（6px）。
pub const TAB_STANDARD_CORNER_RADIUS: f32 = 6.0;

/// 标准小组件标签（WinUI 3 `SelectorBar` 风格）居中圆头短胶囊指示条高度（3px）。
pub const TAB_STANDARD_INDICATOR_HEIGHT: f32 = 3.0;

/// 标准小组件标签短胶囊指示条最小宽度（16px）。
pub const TAB_STANDARD_INDICATOR_MIN_WIDTH: f32 = 16.0;

/// 标准小组件标签短胶囊指示条最大宽度（24px）。
pub const TAB_STANDARD_INDICATOR_MAX_WIDTH: f32 = 24.0;

/// 标准小组件标签短胶囊指示条相对标签宽度的比例。
const TAB_STANDARD_INDICATOR_WIDTH_RATIO: f32 = 0.34;

/// 标准小组件标签短胶囊指示条圆角半径（全圆头：`3.0 / 2 = 1.5`）。
pub const TAB_STANDARD_INDICATOR_RADIUS: f32 = TAB_STANDARD_INDICATOR_HEIGHT * 0.5;

/// 标准小组件标签短胶囊指示条距控件底边的留白（1px）。
const TAB_STANDARD_INDICATOR_BOTTOM_INSET: f32 = 1.0;

/// 壳层融合态选中标签顶部圆角半径（对齐 WinUI `OverlayCornerRadius = 8`）。
pub const TAB_SHELL_CORNER_RADIUS: f32 = SHELL_CHROME_CORNER_RADIUS;

/// 壳层融合态标签卡片高度（对齐 Win11 原生 `36–38px` 尺度，取 `38px`）。
pub const TAB_SHELL_ITEM_HEIGHT: f32 = SHELL_CHROME_ITEM_HEIGHT;

/// 壳层融合态顶部留白（`48px` 融合标题栏减去 `38px` 标签卡片高度 = `10px`）。
pub const TAB_SHELL_TOP_INSET: f32 = SHELL_CHROME_TOP_INSET;

/// 壳层融合态首个标签左侧留白（不小于外凹圆角半径 `8px`，防止首标签左外凹角被左边界裁切）。
pub const TAB_SHELL_LEFT_INSET: f32 = SHELL_CHROME_LEFT_INSET;

/// 关闭按钮图标宽度（对齐 Win11 标签页 `12px` 关闭叉号尺度）。
pub const TAB_CLOSE: f32 = SHELL_CHROME_CLOSE_GLYPH_SIZE;

/// 壳层融合态关闭按钮独立命中盒边长（24×24，内部居中 12×12 关闭叉号图标）。
pub const TAB_CLOSE_HIT_SIZE: f32 = SHELL_CHROME_CLOSE_HIT_SIZE;

/// 壳层融合态“+”新增按钮宽度（32×28，圆角 4px）。
pub const TAB_ADD_WIDTH: f32 = 32.0;

/// 壳层融合态“+”新增按钮高度。
pub const TAB_ADD_HEIGHT: f32 = 28.0;

/// 壳层融合态“+”新增按钮与末标签之间的水平间距。
pub const TAB_ADD_GAP: f32 = 4.0;

/// Windows Terminal 风格 `+ | v` 组合按钮右侧下拉菜单按钮宽度（24×28）。
pub const TAB_ADD_DROPDOWN_WIDTH: f32 = 24.0;

/// 标签栏最左侧常驻「全部标签列表」下拉按钮宽度（28×28，对齐 ADR-0148）。
pub const TAB_LIST_BUTTON_WIDTH: f32 = 28.0;

/// 标签栏溢出态可视区两侧 `<` / `>` 横向滚动按钮宽度（24×28，对齐 ADR-0148）。
pub const TAB_SCROLL_BUTTON_WIDTH: f32 = 24.0;

/// Windows Terminal 风格 `+ | v` 组合按钮中间垂直分隔线宽度（1px）。
pub const TAB_ADD_SPLIT_DIVIDER_W: f32 = TAB_STRIP_ACTION_DIVIDER_W;

/// `+ | v` 组合按钮中间垂直分隔线左右两侧各自的呼吸间隙（2px）。
pub const TAB_ADD_SPLIT_DIVIDER_GAP: f32 = TAB_STRIP_ACTION_DIVIDER_GAP;

/// 派生单个标签页主体的确定性子热区键。
#[must_use]
pub const fn tab_item_node(tabs_key: u64, index: usize) -> u64 {
    tabs_key ^ 0x5441_4249_0000_0000u64 ^ (index as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15u64) ^ 1
}

/// 派生单个标签页关闭按钮（`×`）的确定性子热区键。
#[must_use]
pub const fn tab_close_node(tabs_key: u64, index: usize) -> u64 {
    tabs_key ^ 0x5441_4243_0000_0000u64 ^ (index as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15u64) ^ 2
}

/// 派生标签栏末尾新建按钮（`+`）的确定性子热区键。
#[must_use]
pub const fn tab_add_node(tabs_key: u64) -> u64 {
    tabs_key ^ 0x5441_4241_0000_0000u64 ^ 0x5441_42FFu64
}

/// 派生标签栏末尾 `+ | v` 组合按钮右侧下拉菜单按钮的确定性子热区键。
#[must_use]
pub const fn tab_add_dropdown_node(tabs_key: u64) -> u64 {
    tabs_key ^ 0x5441_4244_0000_0000u64 ^ 0x5441_42FEu64
}

/// 派生标签栏前置扩展动作按钮（[`TabStripAction::IconButton`]）的确定性子热区键。
#[must_use]
pub const fn tab_leading_action_node(tabs_key: u64, action_id: u64) -> u64 {
    tabs_key ^ 0x5441_424C_0000_0000u64 ^ action_id.wrapping_mul(0x9E37_79B9_7F4A_7C15u64) ^ 3
}

/// 派生标签栏尾随扩展动作按钮（[`TabStripAction::IconButton`]）的确定性子热区键。
#[must_use]
pub const fn tab_trailing_action_node(tabs_key: u64, action_id: u64) -> u64 {
    tabs_key ^ 0x5441_4254_0000_0000u64 ^ action_id.wrapping_mul(0x9E37_79B9_7F4A_7C15u64) ^ 4
}

/// 派生标签栏最左端常驻「全部标签列表」下拉按钮的确定性子热区键（遵循 ADR-0165 派生规范）。
#[must_use]
pub const fn tab_list_dropdown_node(tabs_key: u64) -> u64 {
    unbound_input::derive_item_id(unbound_input::FocusId::new(tabs_key), 0x5441_424C_0001u64).raw()
}

/// 派生标签栏溢出态左侧 `<` 横向滚动按钮的确定性子热区键（遵循 ADR-0165 派生规范）。
#[must_use]
pub const fn tab_scroll_left_node(tabs_key: u64) -> u64 {
    unbound_input::derive_item_id(unbound_input::FocusId::new(tabs_key), 0x5441_4253_0001u64).raw()
}

/// 派生标签栏溢出态右侧 `>` 横向滚动按钮的确定性子热区键（遵循 ADR-0165 派生规范）。
#[must_use]
pub const fn tab_scroll_right_node(tabs_key: u64) -> u64 {
    unbound_input::derive_item_id(unbound_input::FocusId::new(tabs_key), 0x5441_4253_0002u64).raw()
}

/// `TabView` 视觉风格变体。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TabViewStyle {
    /// 标准底部指示条风格（向后兼容既有调用与默认差分）。
    #[default]
    Standard,
    /// Win11 壳层卡片融合风格：顶部圆角卡片与下方表面无缝衔接，无底部蓝条。
    ShellChrome,
}

/// 标签宽度分配策略。
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum TabWidthMode {
    /// 固定宽度（兼容既有 `tab_width`）。
    #[default]
    Fixed,
    /// Win11 自适应宽：在 `[min_width, max_width]` 之间随容器宽度弹性缩放。
    Adaptive {
        /// 单个标签压缩下限（触底后开启水平溢出滚动）。
        min_width: f32,
        /// 单个标签展开上限。
        max_width: f32,
    },
}

impl TabWidthMode {
    /// Win11 标准自适应宽度范围（`100..=240px`）。
    #[must_use]
    pub const fn adaptive_default() -> Self {
        Self::Adaptive {
            min_width: TAB_MIN_WIDTH,
            max_width: TAB_MAX_WIDTH,
        }
    }
}

/// 标签页拖出主窗边界触发独立副窗撕裂的默认逻辑像素阈值。
pub const TAB_TEAR_OFF_THRESHOLD: f32 = 36.0;

/// `TabView` 交互事件。
#[derive(Clone, Debug, PartialEq)]
pub enum TabViewEvent {
    /// 选中了某个标签页。
    Selected {
        /// 标签页稳定标识。
        id: u64,
        /// 标签页索引。
        index: usize,
    },
    /// 点击关闭按钮请求关闭某个标签页。
    CloseRequested {
        /// 标签页稳定标识。
        id: u64,
        /// 标签页索引。
        index: usize,
    },
    /// 点击“+”按钮请求新建标签页。
    AddClicked,
    /// 点击 `+ | v` 组合按钮右侧的下拉菜单按钮。
    AddDropdownClicked {
        /// 下拉按钮自身的逻辑锚点矩形（供宿主对齐弹出菜单）。
        anchor: Rect,
    },
    /// 点击标签栏最左端常驻「全部标签列表」下拉按钮。
    TabListDropdownClicked {
        /// 左端下拉按钮自身的逻辑锚点矩形（供宿主对齐弹出全部标签列表浮层）。
        anchor: Rect,
    },
    /// 点击溢出态左侧 `<` 滚动按钮并向左步进滚动。
    ScrollLeftClicked,
    /// 点击溢出态右侧 `>` 滚动按钮并向右步进滚动。
    ScrollRightClicked,
    /// 点击标签栏前置或尾随扩展动作按钮（[`TabStripAction::IconButton`]）。
    ActionClicked {
        /// 动作稳定标识（对应 [`TabStripAction::IconButton::id`]）。
        id: u64,
        /// 动作按钮自身的逻辑锚点矩形（供宿主对齐弹出菜单或浮层）。
        anchor: Rect,
    },
    /// 在某个标签页上请求右键上下文菜单。
    ContextMenuRequested {
        /// 标签页稳定标识。
        id: u64,
        /// 标签页索引。
        index: usize,
        /// 触发菜单的屏幕逻辑坐标。
        screen_pos: [i32; 2],
    },
    /// 在标签栏内拖拽重排标签页顺序。
    Reordered {
        /// 标签页稳定标识。
        id: u64,
        /// 拖拽前索引。
        from_index: usize,
        /// 拖拽后索引。
        to_index: usize,
    },
    /// 标签页拖拽指针首次越过 `36dp` 脱离阈值（或窗口边界）瞬间即时触发，供调用方启动实时撕出。
    TearOffThresholdCrossed {
        /// 标签页稳定标识。
        id: u64,
        /// 标签页当前索引。
        index: usize,
        /// 越过脱离阈值瞬间的窗口局部逻辑坐标。
        pos_logical: Vec2,
    },
    /// 标签页拖出主窗边界或撕裂阈值并释放，请求创建独立原生副窗（向后兼容旧交互）。
    TearOffRequested {
        /// 标签页稳定标识。
        id: u64,
        /// 标签页索引。
        index: usize,
        /// 释放时的屏幕物理坐标（已按 DPI 换算）。
        screen_pos: [i32; 2],
    },
}

/// 单个标签页拖拽与离窗撕裂会话状态。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TabDragSession {
    /// 被拖拽标签页的稳定标识。
    pub id: u64,
    /// 按下时的原始索引。
    pub origin_index: usize,
    /// 当前重排目标索引。
    pub current_index: usize,
    /// 按下时的窗口局部逻辑坐标。
    pub press_pos: Vec2,
    /// 最近一次移动时的窗口局部逻辑坐标。
    pub current_pos: Vec2,
    /// 当前是否已超出标签栏离窗阈值（处于可撕裂状态）。
    pub detached: bool,
}

/// 单个标签页。
#[derive(Clone, Debug, PartialEq)]
pub struct TabItem {
    /// 稳定标识，同时用作该标签页的节点 ID。
    pub id: u64,
    /// 可见标题。
    pub title: String,
    /// 可选前置 Fluent 图标。
    pub icon: Option<FluentIcon>,
    /// 统一前置图标槽（支持内置矢量与外部彩色纹理，优先于 `icon`）。
    pub widget_icon: WidgetIcon,
    /// 该标签页是否带有关闭按钮。
    pub closable: bool,
    /// 是否为固定标签页（固定标签不展示关闭按钮）。
    pub pinned: bool,
    /// Optional hover tooltip text.
    pub tooltip: Option<String>,
    /// Per-tab content opacity (`0.0..=1.0`, default `1.0`) applied to leading icon and title.
    pub opacity: f32,
    /// Optional bottom-right overlay badge rendered over the leading icon at full opacity (`1.0`).
    pub icon_badge: Option<(FluentIcon, Option<Token>)>,
    /// 标签卡片外缘的可选 `1.5px` 语义高亮描边颜色令牌。
    pub border_highlight: Option<Token>,
}

impl TabItem {
    /// Create a closable tab with default opacity `1.0` and no icon badge.
    #[must_use]
    pub fn new(id: u64, title: impl Into<String>) -> Self {
        Self {
            id,
            title: title.into(),
            icon: None,
            widget_icon: WidgetIcon::None,
            closable: true,
            pinned: false,
            tooltip: None,
            opacity: 1.0,
            icon_badge: None,
            border_highlight: None,
        }
    }

    /// 设为不带关闭按钮。
    #[must_use]
    pub fn fixed(mut self) -> Self {
        self.closable = false;
        self
    }

    /// 设置标签页前置图标。
    #[must_use]
    pub fn with_icon(mut self, icon: FluentIcon) -> Self {
        self.icon = Some(icon);
        self
    }

    /// 设置标签页统一前置图标（支持内置矢量或外部彩色纹理）。
    #[must_use]
    pub fn with_widget_icon(mut self, icon: WidgetIcon) -> Self {
        self.widget_icon = icon;
        self
    }

    /// 解析标签页实际生效的前置图标：优先返回 `widget_icon`，其次回退至 `icon`。
    #[must_use]
    pub fn effective_icon(&self) -> WidgetIcon {
        match &self.widget_icon {
            WidgetIcon::None => match self.icon {
                Some(icon) => WidgetIcon::fluent(icon),
                None => WidgetIcon::None,
            },
            other => other.clone(),
        }
    }

    /// 标记为固定标签页（同时隐藏关闭按钮）。
    #[must_use]
    pub fn pinned(mut self) -> Self {
        self.pinned = true;
        self.closable = false;
        self
    }

    /// Set optional hover tooltip text.
    #[must_use]
    pub fn with_tooltip(mut self, tooltip: impl Into<String>) -> Self {
        self.tooltip = Some(tooltip.into());
        self
    }

    /// Configure per-tab content opacity (`0.0..=1.0`) for the leading icon and title.
    #[must_use]
    pub fn with_opacity(mut self, opacity: f32) -> Self {
        self.opacity = opacity.clamp(0.0, 1.0);
        self
    }

    /// Configure an optional bottom-right overlay badge for the leading icon.
    #[must_use]
    pub const fn with_icon_badge(mut self, badge: Option<(FluentIcon, Option<Token>)>) -> Self {
        self.icon_badge = badge;
        self
    }

    /// 配置标签卡片外缘的可选语义高亮描边颜色令牌。
    #[must_use]
    pub const fn with_border_highlight(mut self, border: Option<Token>) -> Self {
        self.border_highlight = border;
        self
    }
}

/// 标签页栏的纯数据描述符。
#[derive(Clone, Debug, PartialEq)]
pub struct TabsDesc {
    /// 标签页栏矩形。
    pub rect: Rect,
    /// 从左到右排列的标签页列表。
    pub items: Vec<TabItem>,
    /// 是否为每个标签页显示关闭按钮。
    pub closable: bool,
    /// 是否显示末尾的“+”按钮。
    pub addable: bool,
    /// 是否在“+”按钮右侧附带 Windows Terminal 风格下拉菜单按钮（组成 `+ | v` 组合按钮，默认 `false`）。
    pub add_dropdown: bool,
    /// 单个标签页的固定宽度（在 [`TabWidthMode::Fixed`] 下生效）。
    pub tab_width: f32,
    /// 视觉风格变体（默认 [`TabViewStyle::Standard`]）。
    pub style: TabViewStyle,
    /// 标签宽度分配策略（默认 [`TabWidthMode::Fixed`]）。
    pub width_mode: TabWidthMode,
    /// 在 [`TabViewStyle::ShellChrome`] 模式下是否为激活标签页绘制 1px 外描边（默认 `false`，对齐 Win11 无描边平滑表面衔接）。
    pub shell_active_border: bool,
    /// 在 [`TabViewStyle::ShellChrome`] 模式下是否启用「无底部横带」独立浮起选中标签模式（默认 `false`，保持既有 attached 融合衔接）。
    pub shell_detached_chrome: bool,
    /// 在 [`TabViewStyle::ShellChrome`] 模式下是否绘制底部 `1px` 分隔线（默认 `false`，消除局部断头底线；覆盖 attached 与 detached 模式）。
    pub shell_bottom_divider: bool,
    /// 可选前置声明式操作项列表（渲染于首标签左侧）。
    pub leading_actions: Vec<TabStripAction>,
    /// 可选尾随声明式操作项列表（紧随末标签之后；为空时由 `addable` / `add_dropdown` 自动合成）。
    pub trailing_actions: Vec<TabStripAction>,
    /// 是否在标签栏最左端显示常驻 `28px` 全部标签列表下拉按钮（`FluentIcon::ChevronDown`，默认 `false`）。
    pub show_tab_list_button: bool,
    /// 标签栏溢出时是否在可视区两侧显示 `24px` `<` / `>` 横向滚动按钮（默认 `false`）。
    pub show_overflow_scroll_buttons: bool,
    /// 绘制顺序键。
    pub z: u16,
}

impl TabsDesc {
    /// 使用指定标题列表创建标签页栏。
    #[must_use]
    pub fn new(rect: Rect, titles: &[&str]) -> Self {
        Self {
            rect,
            items: titles
                .iter()
                .enumerate()
                .map(|(index, title)| TabItem::new(index as u64 + 1, *title))
                .collect(),
            closable: true,
            addable: false,
            add_dropdown: false,
            tab_width: TAB_WIDTH,
            style: TabViewStyle::Standard,
            width_mode: TabWidthMode::Fixed,
            shell_active_border: false,
            shell_detached_chrome: false,
            shell_bottom_divider: false,
            leading_actions: Vec::new(),
            trailing_actions: Vec::new(),
            show_tab_list_button: false,
            show_overflow_scroll_buttons: false,
            z: 620,
        }
    }

    /// 使用显式标签页标识与标题。
    #[must_use]
    pub fn with_items(mut self, items: Vec<TabItem>) -> Self {
        self.items = items;
        self
    }

    /// 显示或隐藏末尾的“+”按钮。
    #[must_use]
    pub fn with_addable(mut self, addable: bool) -> Self {
        self.addable = addable;
        self
    }

    /// 启用或关闭 `+ | v` 组合按钮右侧的下拉菜单槽位（仅在 `addable == true` 时生效，默认 `false`）。
    #[must_use]
    pub fn with_add_dropdown(mut self, enabled: bool) -> Self {
        self.add_dropdown = enabled;
        self
    }

    /// 覆盖标签页固定宽度。
    #[must_use]
    pub fn with_tab_width(mut self, width: f32) -> Self {
        self.tab_width = width.max(24.0);
        self
    }

    /// 设置视觉风格变体。
    #[must_use]
    pub fn with_style(mut self, style: TabViewStyle) -> Self {
        self.style = style;
        self
    }

    /// 设置标签宽度分配策略。
    #[must_use]
    pub fn with_width_mode(mut self, width_mode: TabWidthMode) -> Self {
        self.width_mode = width_mode;
        self
    }

    /// 按统一的 [`TabSizingSettings`] 同步标签宽度分配模式与尺寸约束。
    #[must_use]
    pub fn with_tab_sizing(self, sizing: TabSizingSettings) -> Self {
        let s = sizing.sanitized();
        match s.mode {
            TabWidthModePreference::Fixed => self
                .with_width_mode(TabWidthMode::Fixed)
                .with_tab_width(s.clamped_fixed_width()),
            TabWidthModePreference::Adaptive => self.with_width_mode(TabWidthMode::Adaptive {
                min_width: s.min_width,
                max_width: s.max_width,
            }),
        }
    }

    /// 控制 [`TabViewStyle::ShellChrome`] 激活标签页是否绘制 1px 外描边（默认 `false`，无描边无缝融合）。
    #[must_use]
    pub fn with_shell_active_border(mut self, enabled: bool) -> Self {
        self.shell_active_border = enabled;
        self
    }

    /// 控制 [`TabViewStyle::ShellChrome`] 是否启用「无底部横带」独立浮起选中标签模式（默认 `false`，保持既有 attached 融合衔接）。
    ///
    /// 启用后选中标签取消底部外凹圆角并采用与窗口底色清晰区分的浮起表面色；
    /// 底部 1px 分隔线仍由 [`Self::shell_bottom_divider`] 独立控制（默认 `false` 隐藏）。
    #[must_use]
    pub fn with_shell_detached_chrome(mut self, enabled: bool) -> Self {
        self.shell_detached_chrome = enabled;
        self
    }

    /// 控制 [`TabViewStyle::ShellChrome`] 是否绘制底部 `1px` 分隔线（默认 `false`，覆盖 attached 与 detached 模式）。
    ///
    /// 隐藏底线时仍保留 `emit_tabs_strip` 的 3 图元槽位（将双线段 `opacity` 置为 `0.0`），
    /// 以守住 24 态恒定图元数与 `ADR-0132` 透明占位图元豁免。
    #[must_use]
    pub fn with_shell_bottom_divider(mut self, enabled: bool) -> Self {
        self.shell_bottom_divider = enabled;
        self
    }

    /// 配置标签栏前置操作项列表（渲染于首标签左侧）。
    #[must_use]
    pub fn with_leading_actions(mut self, actions: Vec<TabStripAction>) -> Self {
        self.leading_actions = actions;
        self
    }

    /// 配置标签栏尾随操作项列表（为空时自动回退至 `addable` / `add_dropdown` 合成项）。
    #[must_use]
    pub fn with_trailing_actions(mut self, actions: Vec<TabStripAction>) -> Self {
        self.trailing_actions = actions;
        self
    }

    /// 启用或隐藏最左端常驻 `28px` 全部标签列表下拉按钮（`FluentIcon::ChevronDown`，对齐 ADR-0148）。
    #[must_use]
    pub fn with_show_tab_list_button(mut self, enabled: bool) -> Self {
        self.show_tab_list_button = enabled;
        self
    }

    /// 启用或关闭溢出态两侧 `24px` `<` / `>` 横向滚动按钮（对齐 ADR-0148）。
    #[must_use]
    pub fn with_overflow_scroll_buttons(mut self, enabled: bool) -> Self {
        self.show_overflow_scroll_buttons = enabled;
        self
    }

    /// 解析当前实际生效的尾随操作项列表：当 `trailing_actions` 为空时由 `addable` / `add_dropdown` 自动合成。
    #[must_use]
    pub fn effective_trailing_actions(&self) -> Vec<TabStripAction> {
        if !self.trailing_actions.is_empty() {
            return self.trailing_actions.clone();
        }
        if !self.addable {
            return Vec::new();
        }
        if self.add_dropdown {
            vec![
                TabStripAction::new_tab(),
                TabStripAction::Separator,
                TabStripAction::tab_list_dropdown("New tab options"),
            ]
        } else {
            vec![TabStripAction::new_tab()]
        }
    }

    /// 标签页数量。
    #[must_use]
    pub fn count(&self) -> usize {
        self.items.len()
    }

    /// 按稳定 [`TabItem::id`] 查找标签页当前索引。
    #[must_use]
    pub fn tab_index_by_id(&self, id: u64) -> Option<usize> {
        self.items.iter().position(|item| item.id == id)
    }

    /// 按稳定 [`TabItem::id`] 查询单项锚点节点键（兼容既有 [`tab_item_node`] 按索引派生键）。
    #[must_use]
    pub fn tab_anchor_node(&self, tabs_key: u64, id: u64) -> Option<u64> {
        let index = self.tab_index_by_id(id)?;
        Some(tab_item_node(tabs_key, index))
    }

    /// 按稳定 [`TabItem::id`] 查询裁剪至标签栏可视范围后的单项锚点矩形；
    /// 若标签不存在或被滚动完全裁出可视区则返回 `None`。
    #[must_use]
    pub fn tab_anchor_rect(&self, id: u64, scroll: f32) -> Option<Rect> {
        let index = self.tab_index_by_id(id)?;
        let rect = self.tab_rect(index, scroll);
        (rect.size.x > 0.0 && rect.size.y > 0.0).then_some(rect)
    }

    /// 壳层融合态首标签左侧留白；存在最左侧下拉入口时收紧至 `2px` 避免左侧留白过大，标准态恒为 0。
    #[must_use]
    pub(crate) fn shell_left_inset(&self) -> f32 {
        match self.style {
            TabViewStyle::Standard => 0.0,
            TabViewStyle::ShellChrome => {
                if self.show_tab_list_button {
                    2.0
                } else {
                    TAB_SHELL_LEFT_INSET
                }
            }
        }
    }

    /// 计算单个水平操作项占用宽度（含 `Separator` 两侧各 `2px` 呼吸间隙）。
    #[must_use]
    fn horizontal_action_width(&self, action: &TabStripAction) -> f32 {
        match action {
            TabStripAction::NewTab { .. } => match self.style {
                TabViewStyle::Standard => TAB_STRIP_HEIGHT,
                TabViewStyle::ShellChrome => TAB_ADD_WIDTH,
            },
            TabStripAction::TabListDropdown { .. } => TAB_ADD_DROPDOWN_WIDTH,
            TabStripAction::Separator => {
                TAB_ADD_SPLIT_DIVIDER_GAP * 2.0 + TAB_ADD_SPLIT_DIVIDER_W
            }
            TabStripAction::IconButton { .. } => TAB_STRIP_ACTION_BUTTON_WIDTH,
        }
    }

    /// 计算一组水平操作项（不含外侧 `TAB_ADD_GAP`）的紧凑总宽度。
    #[must_use]
    fn actions_span_width(&self, actions: &[TabStripAction]) -> f32 {
        let mut total = 0.0_f32;
        for (idx, action) in actions.iter().enumerate() {
            if idx > 0 {
                let prev_sep = matches!(actions[idx - 1], TabStripAction::Separator);
                let curr_sep = matches!(action, TabStripAction::Separator);
                if !prev_sep && !curr_sep {
                    total += TAB_STRIP_ACTION_GAP;
                }
            }
            total += self.horizontal_action_width(action);
        }
        total
    }

    /// 前置操作项组总占用宽度（含与首标签之间的 `TAB_ADD_GAP`）。
    #[must_use]
    pub(crate) fn leading_cluster_width(&self) -> f32 {
        if self.leading_actions.is_empty() {
            return 0.0;
        }
        self.actions_span_width(&self.leading_actions) + TAB_ADD_GAP
    }

    /// 末尾操作项组总占用宽度（含 `+` / `| v` 与自定义尾随动作）。
    #[must_use]
    pub(crate) fn add_cluster_width(&self) -> f32 {
        let actions = self.effective_trailing_actions();
        if actions.is_empty() {
            return 0.0;
        }
        let span = self.actions_span_width(&actions);
        match self.style {
            TabViewStyle::Standard => span,
            TabViewStyle::ShellChrome => TAB_ADD_GAP + span,
        }
    }

    /// 最左端常驻下拉按钮槽位总宽度（含与右侧元素之间的 `TAB_ADD_GAP`）。
    #[must_use]
    pub(crate) fn tab_list_slot_width(&self) -> f32 {
        if self.show_tab_list_button {
            TAB_LIST_BUTTON_WIDTH + TAB_ADD_GAP
        } else {
            0.0
        }
    }

    /// 非溢出态下全部壳层装饰与操作按钮（左留白、左下拉、前置/尾随动作）的总占用宽度。
    #[must_use]
    pub fn chrome_overhead_width(&self) -> f32 {
        self.shell_left_inset()
            + self.tab_list_slot_width()
            + self.leading_cluster_width()
            + self.add_cluster_width()
    }

    /// 当前全部标签页按展开上限（或固定宽度）完整排布时的理想总宽度（含壳层装饰与操作按钮，不含溢出滚动按钮）。
    ///
    /// 供融合标题栏等宿主容器作为唯一真相源计算标签条宽度，避免调用方手算常量导致宽度漂移。
    #[must_use]
    pub fn ideal_width(&self) -> f32 {
        let ideal_tab_w = match self.width_mode {
            TabWidthMode::Fixed => self.tab_width.max(24.0),
            TabWidthMode::Adaptive {
                min_width,
                max_width,
            } => max_width.max(min_width.max(24.0)),
        };
        self.chrome_overhead_width() + (self.count() as f32) * ideal_tab_w
    }

    /// 不含溢出滚动按钮时的基础标签条可用宽度。
    #[must_use]
    fn base_strip_width(&self) -> f32 {
        (self.rect.size.x - self.chrome_overhead_width()).max(0.0)
    }

    /// 在给定可用宽度下按当前宽度模式计算单标签宽度。
    #[must_use]
    fn tab_width_for_avail(&self, avail_width: f32) -> f32 {
        match self.width_mode {
            TabWidthMode::Fixed => self.tab_width.max(24.0),
            TabWidthMode::Adaptive {
                min_width,
                max_width,
            } => {
                let min_w = min_width.max(24.0);
                let max_w = max_width.max(min_w);
                let count = self.count();
                if count == 0 {
                    max_w
                } else {
                    (avail_width / count as f32).clamp(min_w, max_w)
                }
            }
        }
    }

    /// 当前是否应显示溢出态左右 `<` / `>` 滚动按钮（需开启开关、标签实际溢出且宽度足够容纳两枚按钮）。
    #[must_use]
    pub fn overflow_scroll_buttons_active(&self) -> bool {
        if !self.show_overflow_scroll_buttons || self.count() == 0 {
            return false;
        }
        let base_w = self.base_strip_width();
        let scroll_reserve = (TAB_SCROLL_BUTTON_WIDTH + TAB_ADD_GAP) * 2.0;
        if base_w <= scroll_reserve + 24.0 {
            return false;
        }
        let base_tab_w = self.tab_width_for_avail(base_w);
        self.count() as f32 * base_tab_w - base_w > 0.5
    }

    /// 溢出态单侧滚动按钮槽位占用宽度（含 `TAB_ADD_GAP`）。
    #[must_use]
    fn scroll_button_slot_width(&self) -> f32 {
        if self.overflow_scroll_buttons_active() {
            TAB_SCROLL_BUTTON_WIDTH + TAB_ADD_GAP
        } else {
            0.0
        }
    }

    /// 标签条可视区起点相对 `self.rect.origin.x` 的左偏移。
    #[must_use]
    fn strip_left_offset(&self) -> f32 {
        self.shell_left_inset()
            + self.tab_list_slot_width()
            + self.leading_cluster_width()
            + self.scroll_button_slot_width()
    }

    /// 不含左侧外凹留白、左端下拉、前置操作项、溢出滚动按钮与尾随操作项的标签页可用宽度。
    #[must_use]
    pub fn strip_width(&self) -> f32 {
        (self.base_strip_width() - self.scroll_button_slot_width() * 2.0).max(0.0)
    }

    /// 当前宽度模式下实际生效的单标签宽度。
    #[must_use]
    pub fn effective_tab_width(&self) -> f32 {
        self.tab_width_for_avail(self.strip_width())
    }

    /// 单次点击 `<` / `>` 按钮的水平步进滚动像素。
    #[must_use]
    pub fn scroll_step(&self) -> f32 {
        let strip = self.strip_width().max(80.0);
        (self.effective_tab_width() * 1.5).max(80.0).min(strip)
    }

    /// 最左端常驻「全部标签列表」下拉按钮逻辑矩形（未开启时返回 `None`）。
    #[must_use]
    pub fn tab_list_button_rect(&self) -> Option<Rect> {
        if !self.show_tab_list_button {
            return None;
        }
        let (y, h) = self.action_vertical_band();
        Some(Rect::new(
            self.rect.origin.x + self.shell_left_inset(),
            y,
            TAB_LIST_BUTTON_WIDTH,
            h,
        ))
    }

    /// 溢出态左侧 `<` 滚动按钮逻辑矩形（未溢出或未开启时返回 `None`）。
    #[must_use]
    pub fn scroll_left_button_rect(&self) -> Option<Rect> {
        if !self.overflow_scroll_buttons_active() {
            return None;
        }
        let (y, h) = self.action_vertical_band();
        let x = self.rect.origin.x
            + self.shell_left_inset()
            + self.tab_list_slot_width()
            + self.leading_cluster_width();
        Some(Rect::new(x, y, TAB_SCROLL_BUTTON_WIDTH, h))
    }

    /// 溢出态右侧 `>` 滚动按钮逻辑矩形（未溢出或未开启时返回 `None`）。
    #[must_use]
    pub fn scroll_right_button_rect(&self) -> Option<Rect> {
        if !self.overflow_scroll_buttons_active() {
            return None;
        }
        let (y, h) = self.action_vertical_band();
        let x = self.rect.origin.x + self.strip_left_offset() + self.strip_width() + TAB_ADD_GAP;
        Some(Rect::new(x, y, TAB_SCROLL_BUTTON_WIDTH, h))
    }

    /// 最后一个标签页右边缘齐平前可滚动的最大距离。
    #[must_use]
    pub fn max_scroll(&self) -> f32 {
        (self.count() as f32 * self.effective_tab_width() - self.strip_width()).max(0.0)
    }

    /// 当前标签流是否超出可视宽度并进入水平溢出滚动。
    #[must_use]
    pub fn is_overflowing(&self) -> bool {
        self.max_scroll() > 0.5
    }

    /// 壳层融合态上下留白 `(top_inset, bottom_inset)`；标准态恒为 `(0.0, 0.0)`。
    ///
    /// 默认 attached 模式仅保留顶部留白、底边齐平以与下方横带衔接；
    /// `shell_detached_chrome` 无横带模式在底部留出间距，使浮起标签位于完整闭合的 1px 底边分隔线之上。
    fn shell_vertical_insets(&self) -> (f32, f32) {
        match self.style {
            TabViewStyle::Standard => (0.0, 0.0),
            TabViewStyle::ShellChrome if self.shell_detached_chrome => {
                let total_inset =
                    (self.rect.size.y - TAB_SHELL_ITEM_HEIGHT).clamp(0.0, TAB_SHELL_TOP_INSET);
                let min_bottom = 2.0f32.min((self.rect.size.y - 1.0).max(0.0));
                let bottom = (total_inset * 0.5).max(min_bottom);
                let top = (total_inset - bottom).max(0.0);
                (top, bottom)
            }
            TabViewStyle::ShellChrome => {
                let top = shell_chrome_attached_top_inset(self.rect.size.y);
                (top, 0.0)
            }
        }
    }

    /// 给定滚动偏移下单个标签页的未裁剪矩形。
    #[must_use]
    pub fn raw_tab_rect(&self, index: usize, scroll: f32) -> Rect {
        let w = self.effective_tab_width();
        let (top_inset, bottom_inset) = self.shell_vertical_insets();
        let left_origin = self.strip_left_offset();
        Rect::new(
            self.rect.origin.x + left_origin + index as f32 * w - scroll,
            self.rect.origin.y + top_inset,
            w,
            (self.rect.size.y - top_inset - bottom_inset).max(0.0),
        )
    }

    /// 裁剪至标签页栏范围内的单个标签页可见矩形。
    #[must_use]
    pub fn tab_rect(&self, index: usize, scroll: f32) -> Rect {
        let raw = self.raw_tab_rect(index, scroll);
        let (top_inset, bottom_inset) = self.shell_vertical_insets();
        let left_origin = self.strip_left_offset();
        let strip = Rect::new(
            self.rect.origin.x + left_origin,
            self.rect.origin.y + top_inset,
            self.strip_width(),
            (self.rect.size.y - top_inset - bottom_inset).max(0.0),
        );
        raw.intersect(&strip)
    }

    /// 单个标签页的前置 16×16 图标槽矩形（仅当该标签配置了图标且宽度足够时返回）。
    #[must_use]
    pub fn icon_rect(&self, index: usize, scroll: f32) -> Option<Rect> {
        let tab = self.items.get(index)?;
        if tab.effective_icon() == WidgetIcon::None {
            return None;
        }
        let visible = self.tab_rect(index, scroll);
        if visible.size.x < 36.0 || visible.size.y < 16.0 {
            return None;
        }
        Some(Rect::new(
            visible.origin.x + 12.0,
            visible.origin.y + (visible.size.y - 16.0) * 0.5,
            16.0,
            16.0,
        ))
    }

    /// 单个标签页标题文本的排版矩形（已避让前置图标与右侧关闭按钮）。
    #[must_use]
    pub fn label_rect(&self, index: usize, scroll: f32) -> Rect {
        let visible = self.tab_rect(index, scroll);
        if visible.size.x <= 0.0 {
            return Rect::ZERO;
        }
        let left_pad = if self.icon_rect(index, scroll).is_some() {
            12.0 + 16.0 + 8.0
        } else {
            12.0
        };
        let right_edge = if let Some(close) = self.close_rect(index, scroll) {
            close.origin.x - 4.0
        } else {
            visible.max().x - 8.0
        };
        let x = visible.origin.x + left_pad;
        let w = (right_edge - x).max(0.0);
        Rect::new(x, visible.origin.y, w, visible.size.y)
    }

    /// 单个标签页的关闭按钮矩形（若有）。
    #[must_use]
    pub fn close_rect(&self, index: usize, scroll: f32) -> Option<Rect> {
        let tab = self.items.get(index)?;
        if !(self.closable && tab.closable) || tab.pinned {
            return None;
        }
        let visible = self.tab_rect(index, scroll);
        match self.style {
            TabViewStyle::Standard => {
                if visible.size.x < TAB_CLOSE * 2.0 {
                    return None;
                }
                Some(Rect::new(
                    visible.max().x - TAB_CLOSE - 6.0,
                    visible.origin.y + (visible.size.y - TAB_CLOSE) * 0.5,
                    TAB_CLOSE,
                    TAB_CLOSE,
                ))
            }
            TabViewStyle::ShellChrome => {
                if visible.size.x < TAB_CLOSE_HIT_SIZE + 20.0 {
                    return None;
                }
                let hit_size = TAB_CLOSE_HIT_SIZE.min(visible.size.y);
                Some(Rect::new(
                    visible.max().x - hit_size - 4.0,
                    visible.origin.y + (visible.size.y - hit_size) * 0.5,
                    hit_size,
                    hit_size,
                ))
            }
        }
    }

    /// 计算操作按钮垂直定位 `(y, height)`。
    #[must_use]
    fn action_vertical_band(&self) -> (f32, f32) {
        match self.style {
            TabViewStyle::Standard => (self.rect.origin.y, self.rect.size.y),
            TabViewStyle::ShellChrome => {
                let (top_inset, bottom_inset) = self.shell_vertical_insets();
                let card_h = (self.rect.size.y - top_inset - bottom_inset).max(0.0);
                let btn_h = TAB_ADD_HEIGHT.min(card_h);
                let y = self.rect.origin.y + top_inset + (card_h - btn_h) * 0.5;
                (y, btn_h)
            }
        }
    }

    /// 计算所有前置操作项的逻辑矩形列表。
    #[must_use]
    pub fn leading_action_rects(&self) -> Vec<(TabStripAction, Rect)> {
        if self.leading_actions.is_empty() {
            return Vec::new();
        }
        let (y, h) = self.action_vertical_band();
        let mut cursor_x =
            self.rect.origin.x + self.shell_left_inset() + self.tab_list_slot_width();
        let mut out = Vec::with_capacity(self.leading_actions.len());
        for (idx, action) in self.leading_actions.iter().enumerate() {
            if idx > 0 {
                let prev_sep = matches!(self.leading_actions[idx - 1], TabStripAction::Separator);
                let curr_sep = matches!(action, TabStripAction::Separator);
                if !prev_sep && !curr_sep {
                    cursor_x += TAB_STRIP_ACTION_GAP;
                }
            }
            let w = self.horizontal_action_width(action);
            out.push((action.clone(), Rect::new(cursor_x, y, w, h)));
            cursor_x += w;
        }
        out
    }

    /// 考虑滚动偏移后的所有尾随操作项逻辑矩形列表（含 `addable`/`add_dropdown` 自动合成项）。
    #[must_use]
    pub fn trailing_action_rects_scrolled(&self, scroll: f32) -> Vec<(TabStripAction, Rect)> {
        let actions = self.effective_trailing_actions();
        if actions.is_empty() {
            return Vec::new();
        }
        let span = self.actions_span_width(&actions);
        let (y, h) = self.action_vertical_band();
        let start_x = match self.style {
            TabViewStyle::Standard => (self.rect.max().x - span).max(self.rect.origin.x),
            TabViewStyle::ShellChrome => {
                if let Some(scroll_right) = self.scroll_right_button_rect() {
                    let min_x = scroll_right.max().x + TAB_ADD_GAP;
                    let max_x = (self.rect.max().x - span).max(min_x);
                    min_x.min(max_x)
                } else {
                    let left_origin = self.strip_left_offset();
                    let flow_x = self.rect.origin.x
                        + left_origin
                        + self.count() as f32 * self.effective_tab_width()
                        - scroll
                        + TAB_ADD_GAP;
                    let min_x = self.rect.origin.x + left_origin;
                    let max_x = (self.rect.max().x - span).max(min_x);
                    flow_x.min(max_x).max(min_x)
                }
            }
        };
        let mut cursor_x = start_x;
        let mut out = Vec::with_capacity(actions.len());
        for (idx, action) in actions.iter().enumerate() {
            if idx > 0 {
                let prev_sep = matches!(actions[idx - 1], TabStripAction::Separator);
                let curr_sep = matches!(action, TabStripAction::Separator);
                if !prev_sep && !curr_sep {
                    cursor_x += TAB_STRIP_ACTION_GAP;
                }
            }
            let w = self.horizontal_action_width(action);
            out.push((action.clone(), Rect::new(cursor_x, y, w, h)));
            cursor_x += w;
        }
        out
    }

    /// 按动作标识查询前置或尾随自定义按钮的逻辑矩形。
    #[must_use]
    pub fn action_rect_scrolled(&self, action_id: u64, scroll: f32) -> Option<Rect> {
        self.leading_action_rects()
            .into_iter()
            .chain(self.trailing_action_rects_scrolled(scroll))
            .find_map(|(action, rect)| match action {
                TabStripAction::IconButton { id, .. } if id == action_id => Some(rect),
                _ => None,
            })
    }

    /// 末尾的“+”按钮矩形（未滚动偏移）。
    #[must_use]
    pub fn add_rect(&self) -> Option<Rect> {
        self.add_rect_scrolled(0.0)
    }

    /// 考虑滚动偏移后的“+”按钮矩形。
    ///
    /// 在 [`TabViewStyle::ShellChrome`] 下紧随最后一个标签之后 `4px` 间距，
    /// 溢出时自动停靠于可视区右沿，不遮挡右侧下拉按钮与窗口控制按钮。
    #[must_use]
    pub fn add_rect_scrolled(&self, scroll: f32) -> Option<Rect> {
        self.trailing_action_rects_scrolled(scroll)
            .into_iter()
            .chain(self.leading_action_rects())
            .find_map(|(action, rect)| matches!(action, TabStripAction::NewTab { .. }).then_some(rect))
    }

    /// 末尾 `+ | v` 组合按钮右侧下拉菜单按钮矩形（未滚动偏移）。
    #[must_use]
    pub fn add_dropdown_rect(&self) -> Option<Rect> {
        self.add_dropdown_rect_scrolled(0.0)
    }

    /// 考虑滚动偏移后的 `+ | v` 组合按钮右侧下拉菜单按钮矩形。
    #[must_use]
    pub fn add_dropdown_rect_scrolled(&self, scroll_offset: f32) -> Option<Rect> {
        self.trailing_action_rects_scrolled(scroll_offset)
            .into_iter()
            .chain(self.leading_action_rects())
            .find_map(|(action, rect)| {
                matches!(action, TabStripAction::TabListDropdown { .. }).then_some(rect)
            })
    }

    /// 命中测试：判断 `pos` 是否落在某个标签页的关闭按钮内。
    #[must_use]
    pub fn hit_test_close(&self, scroll: f32, pos: Vec2) -> Option<usize> {
        for index in 0..self.count() {
            if let Some(close) = self.close_rect(index, scroll) {
                if close.contains_point(pos) {
                    return Some(index);
                }
            }
        }
        None
    }

    /// 命中测试：判断 `pos` 是否落在“+”新增按钮内。
    #[must_use]
    pub fn hit_test_add(&self, scroll: f32, pos: Vec2) -> bool {
        self.add_rect_scrolled(scroll)
            .is_some_and(|rect| rect.contains_point(pos))
    }

    /// 命中测试：判断 `pos` 是否落在 `+ | v` 组合按钮右侧的下拉菜单按钮内。
    #[must_use]
    pub fn hit_test_add_dropdown(&self, scroll: f32, pos: Vec2) -> bool {
        self.add_dropdown_rect_scrolled(scroll)
            .is_some_and(|rect| rect.contains_point(pos))
    }

    /// 命中测试：判断 `pos` 是否落在某个可见标签页内。
    #[must_use]
    pub fn hit_test_tab(&self, scroll: f32, pos: Vec2) -> Option<usize> {
        for index in 0..self.count() {
            let rect = self.tab_rect(index, scroll);
            if rect.size.x > 0.0 && rect.size.y > 0.0 && rect.contains_point(pos) {
                return Some(index);
            }
        }
        None
    }

    /// 命中测试：判断 `pos` 是否落在任意非标签控件区域（左端下拉、滚动箭头、关闭、新建与前后置操作按钮）。
    #[must_use]
    pub fn hit_test_non_tab_control(&self, scroll: f32, pos: Vec2) -> bool {
        self.tab_list_button_rect()
            .is_some_and(|rect| rect.contains_point(pos))
            || self
                .scroll_left_button_rect()
                .is_some_and(|rect| rect.contains_point(pos))
            || self
                .scroll_right_button_rect()
                .is_some_and(|rect| rect.contains_point(pos))
            || self.hit_test_close(scroll, pos).is_some()
            || self.hit_test_add(scroll, pos)
            || self.hit_test_add_dropdown(scroll, pos)
            || self
                .leading_action_rects()
                .into_iter()
                .chain(self.trailing_action_rects_scrolled(scroll))
                .any(|(action, anchor)| {
                    !matches!(action, TabStripAction::Separator) && anchor.contains_point(pos)
                })
    }

    /// 根据新旧标签索引自动推导水平标签页切换转场方向。
    ///
    /// 首次呈现返回 [`NavigationTransitionInfo::Entrance`]，同页返回 [`NavigationTransitionInfo::Suppress`]，
    /// 向右切返回 [`NavigationTransitionInfo::SlideFromRight`]，向左切返回 [`NavigationTransitionInfo::SlideFromLeft`]。
    #[must_use]
    pub const fn infer_transition(
        &self,
        previous_index: Option<usize>,
        next_index: usize,
    ) -> NavigationTransitionInfo {
        infer_horizontal_transition(previous_index, next_index)
    }

    /// 根据新旧标签稳定标识自动推导水平标签页切换转场方向。
    #[must_use]
    pub fn infer_transition_by_id(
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
        let prev_index = self.items.iter().position(|item| item.id == prev_id);
        let next_index = self.items.iter().position(|item| item.id == next_id);
        match (prev_index, next_index) {
            (Some(prev), Some(next)) => infer_horizontal_transition(Some(prev), next),
            _ => NavigationTransitionInfo::Entrance,
        }
    }

    /// 处理左键点击：优先检测最左下拉、溢出滚动箭头、独立关闭按钮与“+”按钮，避免误触标签选中。
    pub fn handle_left_click(&self, state: &mut TabsState, pos: Vec2) -> Option<TabViewEvent> {
        if let Some(anchor) = self.tab_list_button_rect()
            && anchor.contains_point(pos)
        {
            return Some(TabViewEvent::TabListDropdownClicked { anchor });
        }
        if let Some(rect) = self.scroll_left_button_rect()
            && rect.contains_point(pos)
        {
            if state.scroll_x > 0.5 {
                state.scroll_by(self, -self.scroll_step());
                return Some(TabViewEvent::ScrollLeftClicked);
            }
            return None;
        }
        if let Some(rect) = self.scroll_right_button_rect()
            && rect.contains_point(pos)
        {
            if state.scroll_x + 0.5 < self.max_scroll() {
                state.scroll_by(self, self.scroll_step());
                return Some(TabViewEvent::ScrollRightClicked);
            }
            return None;
        }
        if let Some(index) = self.hit_test_close(state.scroll_x, pos) {
            let id = self.items[index].id;
            return Some(TabViewEvent::CloseRequested { id, index });
        }
        if self.hit_test_add(state.scroll_x, pos) {
            return Some(TabViewEvent::AddClicked);
        }
        if let Some(anchor) = self.add_dropdown_rect_scrolled(state.scroll_x) {
            if anchor.contains_point(pos) {
                return Some(TabViewEvent::AddDropdownClicked { anchor });
            }
        }
        for (action, anchor) in self
            .leading_action_rects()
            .into_iter()
            .chain(self.trailing_action_rects_scrolled(state.scroll_x))
        {
            if let TabStripAction::IconButton {
                id,
                disabled: false,
                ..
            } = action
                && anchor.contains_point(pos)
            {
                return Some(TabViewEvent::ActionClicked { id, anchor });
            }
        }
        if let Some(index) = self.hit_test_tab(state.scroll_x, pos) {
            let id = self.items[index].id;
            state.activate(self, index);
            return Some(TabViewEvent::Selected { id, index });
        }
        None
    }

    /// 处理鼠标右键点击：命中标签时发射 [`TabViewEvent::ContextMenuRequested`]。
    #[must_use]
    pub fn handle_right_click(&self, state: &TabsState, pos: Vec2) -> Option<TabViewEvent> {
        let index = self.hit_test_tab(state.scroll_x, pos)?;
        let id = self.items[index].id;
        Some(TabViewEvent::ContextMenuRequested {
            id,
            index,
            screen_pos: [pos.x.round() as i32, pos.y.round() as i32],
        })
    }

    /// 判断给定局部逻辑坐标是否满足标签离窗撕裂条件。
    ///
    /// 当指针离开标签栏垂直/水平阈值 [`TabsState::tear_off_threshold`]，
    /// 或超出宿主窗口逻辑边界 `window_bounds_logical` 时返回 `true`。
    #[must_use]
    pub fn should_tear_off(
        &self,
        pos_logical: Vec2,
        window_bounds_logical: Option<Rect>,
        threshold: f32,
    ) -> bool {
        let t = threshold.max(8.0);
        let outside_strip = pos_logical.y < self.rect.origin.y - t
            || pos_logical.y > self.rect.max().y + t
            || pos_logical.x < self.rect.origin.x - t
            || pos_logical.x > self.rect.max().x + t;
        let outside_window =
            window_bounds_logical.is_some_and(|wb| !wb.contains_point(pos_logical));
        outside_strip || outside_window
    }

    /// 处理左键按下：若命中标签主体则启动拖拽/撕裂状态机并激活该标签。
    pub fn handle_pointer_press(&self, state: &mut TabsState, pos: Vec2) -> Option<TabViewEvent> {
        if let Some(anchor) = self.tab_list_button_rect()
            && anchor.contains_point(pos)
        {
            return Some(TabViewEvent::TabListDropdownClicked { anchor });
        }
        if let Some(rect) = self.scroll_left_button_rect()
            && rect.contains_point(pos)
        {
            if state.scroll_x > 0.5 {
                state.scroll_by(self, -self.scroll_step());
                return Some(TabViewEvent::ScrollLeftClicked);
            }
            return None;
        }
        if let Some(rect) = self.scroll_right_button_rect()
            && rect.contains_point(pos)
        {
            if state.scroll_x + 0.5 < self.max_scroll() {
                state.scroll_by(self, self.scroll_step());
                return Some(TabViewEvent::ScrollRightClicked);
            }
            return None;
        }
        if let Some(index) = self.hit_test_close(state.scroll_x, pos) {
            let id = self.items[index].id;
            return Some(TabViewEvent::CloseRequested { id, index });
        }
        if self.hit_test_add(state.scroll_x, pos) {
            return Some(TabViewEvent::AddClicked);
        }
        if let Some(anchor) = self.add_dropdown_rect_scrolled(state.scroll_x) {
            if anchor.contains_point(pos) {
                return Some(TabViewEvent::AddDropdownClicked { anchor });
            }
        }
        for (action, anchor) in self
            .leading_action_rects()
            .into_iter()
            .chain(self.trailing_action_rects_scrolled(state.scroll_x))
        {
            if let TabStripAction::IconButton {
                id,
                disabled: false,
                ..
            } = action
                && anchor.contains_point(pos)
            {
                return Some(TabViewEvent::ActionClicked { id, anchor });
            }
        }
        if let Some(index) = self.hit_test_tab(state.scroll_x, pos) {
            let id = self.items[index].id;
            state.activate(self, index);
            state.dragging = Some(TabDragSession {
                id,
                origin_index: index,
                current_index: index,
                press_pos: pos,
                current_pos: pos,
                detached: false,
            });
            return Some(TabViewEvent::Selected { id, index });
        }
        None
    }

    /// 处理拖拽移动：越过 `36dp` 脱离阈值瞬间即时发射 [`TabViewEvent::TearOffThresholdCrossed`]，
    /// 未脱离时在标签栏内按水平中心线触发重排事件。
    pub fn handle_pointer_move(
        &self,
        state: &mut TabsState,
        pos: Vec2,
        window_bounds_logical: Option<Rect>,
    ) -> Option<TabViewEvent> {
        let mut session = state.dragging?;
        let was_detached = session.detached;
        session.current_pos = pos;
        let now_detached =
            self.should_tear_off(pos, window_bounds_logical, state.tear_off_threshold);
        session.detached = now_detached;
        if now_detached && !was_detached {
            state.dragging = Some(session);
            return Some(TabViewEvent::TearOffThresholdCrossed {
                id: session.id,
                index: session.current_index,
                pos_logical: pos,
            });
        }
        if !now_detached && (pos.x - session.press_pos.x).abs() > 4.0 && self.count() > 1 {
            let tab_w = self.effective_tab_width().max(1.0);
            let rel_x = (pos.x - (self.rect.origin.x + self.strip_left_offset()) + state.scroll_x)
                .max(0.0);
            let target = (rel_x / tab_w).floor() as usize;
            let clamped = target.min(self.count() - 1);
            if clamped != session.current_index {
                let from_index = session.current_index;
                session.current_index = clamped;
                state.active = clamped;
                state.dragging = Some(session);
                return Some(TabViewEvent::Reordered {
                    id: session.id,
                    from_index,
                    to_index: clamped,
                });
            }
        }
        state.dragging = Some(session);
        None
    }

    /// 处理左键释放：若超出离窗阈值或窗口边界，按多屏 DPI 换算屏幕物理坐标并发射 [`TabViewEvent::TearOffRequested`]。
    pub fn handle_pointer_release(
        &self,
        state: &mut TabsState,
        pos_logical: Vec2,
        window_origin_physical: (i32, i32),
        window_size_physical: Option<(u32, u32)>,
        scale_factor: f32,
    ) -> Option<TabViewEvent> {
        let session = state.dragging.take()?;
        let scale = scale_factor.max(0.5);
        let window_bounds_logical = window_size_physical
            .map(|(w, h)| Rect::new(0.0, 0.0, w as f32 / scale, h as f32 / scale));
        let tear_off = session.detached
            || self.should_tear_off(pos_logical, window_bounds_logical, state.tear_off_threshold);
        if tear_off {
            let screen_x = window_origin_physical.0 + (pos_logical.x * scale).round() as i32;
            let screen_y = window_origin_physical.1 + (pos_logical.y * scale).round() as i32;
            return Some(TabViewEvent::TearOffRequested {
                id: session.id,
                index: session.current_index,
                screen_pos: [screen_x, screen_y],
            });
        }
        None
    }
}

/// 标签页栏的实时状态。
#[derive(Clone, Debug, PartialEq)]
pub struct TabsState {
    /// 当前选中的标签页索引。
    pub active: usize,
    /// 指示器左边缘的动画位置。
    pub indicator_x: Spring,
    /// 指示器宽度的动画值。
    pub indicator_w: Spring,
    /// 标签页栏的水平滚动偏移。
    pub scroll_x: f32,
    /// 正在进行的标签页拖拽与离窗撕裂会话。
    pub dragging: Option<TabDragSession>,
    /// 触发离窗撕裂的逻辑像素阈值（默认 [`TAB_TEAR_OFF_THRESHOLD`]）。
    pub tear_off_threshold: f32,
    /// 全局动效治理策略（控制减弱动效瞬切与全局速率倍率）。
    motion_policy: MotionPolicy,
    /// 弹簧是否已定位到静止目标。
    initialised: bool,
}

impl Default for TabsState {
    fn default() -> Self {
        Self::new(0)
    }
}

impl TabsState {
    /// 创建选中指定标签页的状态。
    #[must_use]
    pub fn new(active: usize) -> Self {
        let mut indicator_x = Spring::new(unbound_anim::SpringPreset::Precise, 0.0);
        let mut indicator_w = Spring::new(unbound_anim::SpringPreset::Precise, 0.0);
        // 像素坐标空间指示器弹簧采用亚像素静止阈值，避免在不可见残余误差上持续空转超过 1 秒。
        indicator_x.rest_threshold = 0.05;
        indicator_x.rest_velocity = 0.5;
        indicator_w.rest_threshold = 0.05;
        indicator_w.rest_velocity = 0.5;
        Self {
            active,
            indicator_x,
            indicator_w,
            scroll_x: 0.0,
            dragging: None,
            tear_off_threshold: TAB_TEAR_OFF_THRESHOLD,
            motion_policy: MotionPolicy::normal(),
            initialised: false,
        }
    }

    /// 处理统一命令目录的标签页命令（保留原有点击/拖拽接口兼容）。
    pub fn handle_command(
        &mut self,
        id: &unbound_input::CommandId,
        tab_ids: &[u64],
    ) -> Option<TabViewEvent> {
        if tab_ids.is_empty() {
            return None;
        }
        let len = tab_ids.len();
        match id.as_str() {
            unbound_input::commands::builtin_commands::TAB_NEXT => {
                self.active = (self.active + 1) % len;
                Some(TabViewEvent::Selected {
                    id: tab_ids[self.active],
                    index: self.active,
                })
            }
            unbound_input::commands::builtin_commands::TAB_PREV => {
                self.active = if self.active == 0 {
                    len - 1
                } else {
                    self.active - 1
                };
                Some(TabViewEvent::Selected {
                    id: tab_ids[self.active],
                    index: self.active,
                })
            }
            unbound_input::commands::builtin_commands::TAB_CLOSE => {
                let idx = self.active.min(len - 1);
                Some(TabViewEvent::CloseRequested {
                    id: tab_ids[idx],
                    index: idx,
                })
            }
            _ => None,
        }
    }

    /// 夹紧到当前标签页数量的激活索引。
    #[must_use]
    pub fn active_index(&self, desc: &TabsDesc) -> usize {
        self.active.min(desc.count().saturating_sub(1))
    }

    /// 激活标签页对应的静止指示器几何信息（WinUI 3 `SelectorBar` 居中短胶囊）。
    #[must_use]
    pub fn indicator_target(&self, desc: &TabsDesc) -> (f32, f32) {
        let index = self.active_index(desc);
        let rect = desc.tab_rect(index, self.scroll_x);
        if rect.size.x <= 0.0 {
            return (rect.origin.x, 0.0);
        }
        let pill_w = (rect.size.x * TAB_STANDARD_INDICATOR_WIDTH_RATIO)
            .clamp(
                TAB_STANDARD_INDICATOR_MIN_WIDTH,
                TAB_STANDARD_INDICATOR_MAX_WIDTH,
            )
            .min(rect.size.x);
        let pill_x = rect.origin.x + (rect.size.x - pill_w) * 0.5;
        (pill_x, pill_w)
    }

    /// 无动画直接将指示器放置到静止位置。
    pub fn snap(&mut self, desc: &TabsDesc) {
        let (x, width) = self.indicator_target(desc);
        self.indicator_x.snap_to(x);
        self.indicator_w.snap_to(width);
        self.initialised = true;
    }

    /// 返回当前生效的全局 [`MotionPolicy`]。
    #[must_use]
    pub const fn motion_policy(&self) -> MotionPolicy {
        self.motion_policy
    }

    /// 设置全局 [`MotionPolicy`]；当 `Movement` 分类需瞬切时立即吸附指示器弹簧至目标值。
    pub fn set_motion_policy(&mut self, policy: MotionPolicy) {
        self.motion_policy = policy;
        if self
            .motion_policy
            .should_snap_for(MotionCategory::Movement, false)
        {
            let target_x = self.indicator_x.target;
            let target_w = self.indicator_w.target;
            self.indicator_x.snap_to(target_x);
            self.indicator_w.snap_to(target_w);
        }
    }

    /// 将弹簧目标对准当前激活标签页。
    ///
    /// 每帧在 [`Self::advance`] 或 [`Self::advance_with_policy`] 之前调用一次；调用方读取
    /// [`Self::is_animating`] 以决定是否需要下一帧。
    pub fn sync(&mut self, desc: &TabsDesc) {
        if !self.initialised
            || self
                .motion_policy
                .should_snap_for(MotionCategory::Movement, false)
        {
            self.snap(desc);
            return;
        }
        let (x, width) = self.indicator_target(desc);
        self.indicator_x.set_target(x);
        self.indicator_w.set_target(width);
    }

    /// 推进弹簧物理步进 `dt` 秒（遵循内部 [`MotionPolicy`]），返回是否仍在运动。
    pub fn advance(&mut self, dt: f32) -> bool {
        self.advance_with_policy(dt, self.motion_policy)
    }

    /// 在显式传入的 [`MotionPolicy`] 约束下推进指示器弹簧 `dt` 秒，返回是否仍在运动。
    ///
    /// 当 `policy.reduced_motion == true` 时单步瞬切至终态并返回 `false`；
    /// 否则按 `policy.speed_scale` 等比缩放步进时长。
    pub fn advance_with_policy(&mut self, dt: f32, policy: MotionPolicy) -> bool {
        let moving_x = self
            .indicator_x
            .step_with_category(dt, policy, MotionCategory::Movement);
        let moving_w = self
            .indicator_w
            .step_with_category(dt, policy, MotionCategory::Movement);
        moving_x || moving_w
    }

    /// 指示器是否仍在运动。
    #[must_use]
    pub fn is_animating(&self) -> bool {
        !self.indicator_x.is_settled() || !self.indicator_w.is_settled()
    }

    /// 动画中的指示器矩形（WinUI 3 `SelectorBar` 居中圆头短胶囊，高 3px、距底 1px）。
    #[must_use]
    pub fn indicator_rect(&self, desc: &TabsDesc) -> Rect {
        Rect::new(
            self.indicator_x.value,
            desc.rect.max().y
                - TAB_STANDARD_INDICATOR_BOTTOM_INSET
                - TAB_STANDARD_INDICATOR_HEIGHT,
            self.indicator_w.value.max(0.0),
            TAB_STANDARD_INDICATOR_HEIGHT,
        )
    }

    /// 激活标签页并滚动使其可见，返回选中项是否变化。
    pub fn activate(&mut self, desc: &TabsDesc, index: usize) -> bool {
        if index >= desc.count() || index == self.active_index(desc) {
            return false;
        }
        self.active = index;
        self.reveal(desc, index);
        true
    }

    /// 滚动使指定标签页完全可见。
    pub fn reveal(&mut self, desc: &TabsDesc, index: usize) {
        let tab_w = desc.effective_tab_width();
        let left = index as f32 * tab_w;
        let right = left + tab_w;
        let width = desc.strip_width();
        if left < self.scroll_x {
            self.scroll_x = left;
        } else if right > self.scroll_x + width {
            self.scroll_x = right - width;
        }
        self.scroll_x = self.scroll_x.clamp(0.0, desc.max_scroll());
    }

    /// 按滚轮增量滚动。
    pub fn scroll_by(&mut self, desc: &TabsDesc, delta: f32) -> bool {
        let next = (self.scroll_x + delta).clamp(0.0, desc.max_scroll());
        let changed = (next - self.scroll_x).abs() > 1e-4;
        self.scroll_x = next;
        changed
    }
}

/// 聚焦后的标签页栏可识别的按键。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TabsKey {
    /// 选择上一个标签页（循环）。
    Left,
    /// 选择下一个标签页（循环）。
    Right,
    /// 选择第一个标签页。
    Home,
    /// 选择最后一个标签页。
    End,
}

/// 将单次按键归约为下一个激活索引。
#[must_use]
pub fn reduce_tabs_key(desc: &TabsDesc, active: usize, key: TabsKey) -> usize {
    let count = desc.count();
    if count == 0 {
        return 0;
    }
    match key {
        TabsKey::Left => (active + count - 1) % count,
        TabsKey::Right => (active + 1) % count,
        TabsKey::Home => 0,
        TabsKey::End => count - 1,
    }
}

/// 标签页栏绘制所用的颜色槽位。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TabsTokens {
    /// 标签页栏背景。
    pub strip: Token,
    /// 标签页栏细分隔线。
    pub border: Token,
    /// 空闲标签页。
    pub tab: Token,
    /// 悬停标签页。
    pub tab_hover: Token,
    /// 激活标签页。
    pub tab_active: Token,
    /// 空闲标签页文本。
    pub tab_text: Token,
    /// 激活标签页文本。
    pub tab_text_active: Token,
    /// 选中指示器。
    pub indicator: Token,
    /// 关闭图标。
    pub close: Token,
    /// 悬停状态的关闭图标。
    pub close_hover: Token,
    /// 键盘焦点环。
    pub focus_ring: Token,
}

impl TabsTokens {
    /// 标准配色集。
    #[must_use]
    pub fn standard() -> Self {
        Self {
            // `TabViewBackground` 保持透明以遵守单一底板所有权（保留背景图元槽位以守住 24 态恒定图元数）。
            strip: Token::NONE,
            // `TabViewBorderBrush` = CardStrokeColorDefault。
            border: Token::CARD_BORDER,
            tab: Token::NONE,
            // `TabViewItemHeaderBackgroundPointerOver` = LayerOnMicaBaseAltFillColorSecondary。
            tab_hover: Token::NAV_HOVER,
            // WinUI 3 `SelectorBar` 静息激活态不铺底块，依靠文本对比与居中短胶囊表达选中。
            tab_active: Token::NONE,
            tab_text: Token::TEXT_SECONDARY,
            tab_text_active: Token::TEXT_PRIMARY,
            indicator: Token::PRIMARY,
            // `TabViewItemHeaderCloseButtonForeground` = TextFillColorPrimary。
            close: Token::TEXT_PRIMARY,
            close_hover: Token::TEXT_PRIMARY,
            focus_ring: Token::FOCUS_RING,
        }
    }

    /// Win11 壳层融合态配色集（激活标签与底部外凹圆角共享半透明云母叠加层 [`Token::CHROME_SURFACE`]）。
    #[must_use]
    pub fn shell_chrome() -> Self {
        let shared = ShellChromeTabTokens::attached();
        Self {
            tab: shared.inactive_fill,
            tab_hover: shared.hover_fill,
            tab_active: shared.active_fill,
            tab_text: shared.text_inactive,
            tab_text_active: shared.text_active,
            close: shared.close_fg,
            close_hover: shared.close_fg,
            ..Self::standard()
        }
    }

    /// Win11 壳层融合态「无底部横带」独立浮起配色集（激活标签采用与窗口底色 [`Token::SURFACE`] 明确区分的 [`Token::SURFACE_RAISED`]）。
    #[must_use]
    pub fn shell_chrome_detached() -> Self {
        let shared = ShellChromeTabTokens::detached();
        Self {
            tab_active: shared.active_fill,
            ..Self::shell_chrome()
        }
    }

    /// 按 [`TabsDesc`] 的视觉样式与无横带模式解析默认配色集。
    #[must_use]
    pub fn for_desc(desc: &TabsDesc) -> Self {
        match desc.style {
            TabViewStyle::Standard => Self::standard(),
            TabViewStyle::ShellChrome if desc.shell_detached_chrome => {
                Self::shell_chrome_detached()
            }
            TabViewStyle::ShellChrome => Self::shell_chrome(),
        }
    }
}

/// 输出标签页栏背景、细分隔线与动画指示器。
#[must_use]
pub fn emit_tabs_strip(desc: &TabsDesc, state: &TabsState, tokens: TabsTokens) -> WidgetOutput {
    let mut primitives = Vec::with_capacity(3);
    match desc.style {
        TabViewStyle::Standard => {
            primitives.push(surface(desc.rect, 0.0, tokens.strip, desc.z));
            // WinUI 3 `SelectorBar` 风格不绘制通栏灰底线；保留透明占位图元以守住 3 图元 `stable_shape`。
            let line = Rect::new(
                desc.rect.origin.x,
                desc.rect.max().y - 1.0,
                desc.rect.size.x,
                1.0,
            );
            let mut bottom_line = instance(
                line,
                [0.0; 4],
                tokens.border,
                Token::NONE,
                0.0,
                0.0,
                PrimType::Line,
                SubElement::Background,
                desc.z,
            );
            bottom_line.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(desc.z, 0.0);
            primitives.push(bottom_line);
            if desc.count() > 0 {
                // 抬升至 `desc.z + 1`，避免被同 Z 序 `emit_tab` 悬停或自定义底板覆盖（#2171）。
                primitives.push(surface(
                    state.indicator_rect(desc),
                    TAB_STANDARD_INDICATOR_RADIUS,
                    tokens.indicator,
                    desc.z.saturating_add(1),
                ));
            }
        }
        TabViewStyle::ShellChrome => {
            // 壳层融合态底板透明以透出 TitleBarChrome 的 HEADER_BG。
            primitives.push(surface(desc.rect, 0.0, Token::NONE, desc.z));
            // 底部 1px 分隔线（默认 `shell_bottom_divider == false` 隐藏以消除局部断头底线，
            // 同时严格保留双 `PrimType::Line` 占位槽位并将 `opacity` 置为 `0.0`，
            // 守住 3 图元 `stable_shape` 门禁与 `ADR-0132` 透明占位图元豁免）：
            // - 显式启用 `shell_bottom_divider` 时，attached 模式绕过当前选中标签底边与左右外凹圆角，
            //   `shell_detached_chrome` 无横带模式完整闭合底边 1px 分隔线。
            let y = desc.rect.max().y - 1.0;
            let flare_r = TAB_SHELL_CORNER_RADIUS;
            let (left_w, right_x, right_w) = if desc.shell_detached_chrome || desc.count() == 0 {
                (desc.rect.size.x, desc.rect.max().x, 0.0)
            } else {
                let active_r = desc.tab_rect(state.active_index(desc), state.scroll_x);
                let left_w = (active_r.origin.x - flare_r - desc.rect.origin.x).max(0.0);
                let right_x = (active_r.max().x + flare_r).min(desc.rect.max().x);
                let right_w = (desc.rect.max().x - right_x).max(0.0);
                (left_w, right_x, right_w)
            };
            let left_opacity = if desc.shell_bottom_divider && left_w > 0.0 {
                1.0
            } else {
                0.0
            };
            let mut left_line = instance(
                Rect::new(desc.rect.origin.x, y, left_w, 1.0),
                [0.0; 4],
                tokens.border,
                Token::NONE,
                0.0,
                0.0,
                PrimType::Line,
                SubElement::Background,
                desc.z,
            );
            left_line.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(desc.z, left_opacity);
            primitives.push(left_line);

            let right_opacity = if desc.shell_bottom_divider && right_w > 0.0 {
                1.0
            } else {
                0.0
            };
            let mut right_line = instance(
                Rect::new(right_x, y, right_w, 1.0),
                [0.0; 4],
                tokens.border,
                Token::NONE,
                0.0,
                0.0,
                PrimType::Line,
                SubElement::Background,
                desc.z,
            );
            right_line.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(desc.z, right_opacity);
            primitives.push(right_line);
        }
    }
    WidgetOutput {
        primitives,
        payloads: Vec::new(),
        hit: None,
        a11y: Some(A11yNode::new(Role::TabList, "Tabs", desc.rect).with_size_of_set(desc.count())),
        focusable: false,
        ..Default::default()
    }
}

/// 输出单个标签页。
#[must_use]
pub fn emit_tab(
    desc: &TabsDesc,
    state: &TabsState,
    index: usize,
    control: ControlState,
    label: &[GlyphQuad],
    tokens: TabsTokens,
) -> WidgetOutput {
    let Some(item) = desc.items.get(index) else {
        return WidgetOutput::default();
    };
    let rect = desc.tab_rect(index, state.scroll_x);
    if rect.size.x <= 0.0 {
        return WidgetOutput::default();
    }
    let active = index == state.active_index(desc);
    let disabled = control.disabled;
    let mut primitives = Vec::with_capacity(8 + label.len());
    let mut payloads = Vec::with_capacity(label.len());

    let text_token = if disabled {
        Token::TEXT_DISABLED
    } else if active {
        tokens.tab_text_active
    } else {
        tokens.tab_text
    };

    let hit_radii = match desc.style {
        TabViewStyle::Standard => {
            let fill = if matches!(control.phase, PointerPhase::Hovered | PointerPhase::Pressed) {
                tokens.tab_hover
            } else if active {
                tokens.tab_active
            } else {
                tokens.tab
            };
            primitives.push(surface(rect, TAB_STANDARD_CORNER_RADIUS, fill, desc.z));
            [TAB_STANDARD_CORNER_RADIUS; 4]
        }
        TabViewStyle::ShellChrome => {
            let detached = desc.shell_detached_chrome;
            let radii = shell_chrome_card_radii(active, detached);
            let active_fill = if detached && tokens.tab_active == Token::CHROME_SURFACE {
                Token::SURFACE_RAISED
            } else {
                tokens.tab_active
            };
            let shared_tokens = ShellChromeTabTokens {
                active_fill,
                inactive_fill: tokens.tab,
                hover_fill: tokens.tab_hover,
                ..ShellChromeTabTokens::attached()
            };
            // 1. 标签卡片底板（共享 ShellChrome 视觉内核：attached 顶圆角 8px + 底直角 0px；detached 四角 8px）。
            primitives.push(emit_shell_chrome_tab_card_surface(
                rect,
                active,
                detached,
                control.phase,
                shared_tokens,
                Token::NONE,
                0.0,
                desc.z,
                1.0,
            ));
            // 2~4. 选中态顶/左/右 1px CARD_BORDER 描边（无底边），非选中态透明度 0 保持图元数恒定。
            let border_opacity = if active && desc.shell_active_border {
                1.0
            } else {
                0.0
            };
            let top_inset = TAB_SHELL_CORNER_RADIUS.min(rect.size.x * 0.5);
            let mut top_border = instance(
                Rect::new(
                    rect.origin.x + top_inset * 0.5,
                    rect.origin.y,
                    (rect.size.x - top_inset).max(0.0),
                    1.0,
                ),
                [0.0; 4],
                tokens.border,
                Token::NONE,
                0.0,
                0.0,
                PrimType::Line,
                SubElement::Background,
                desc.z,
            );
            top_border.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(desc.z, border_opacity);
            primitives.push(top_border);

            let side_h = (rect.size.y - top_inset * 0.5).max(0.0);
            let mut left_border = instance(
                Rect::new(rect.origin.x, rect.origin.y + top_inset * 0.5, 1.0, side_h),
                [0.0; 4],
                tokens.border,
                Token::NONE,
                0.0,
                0.0,
                PrimType::Line,
                SubElement::Background,
                desc.z,
            );
            left_border.z_and_opacity =
                GpuPrimitiveInstance::pack_z_opacity(desc.z, border_opacity);
            primitives.push(left_border);

            let mut right_border = instance(
                Rect::new(
                    (rect.max().x - 1.0).max(rect.origin.x),
                    rect.origin.y + top_inset * 0.5,
                    1.0,
                    side_h,
                ),
                [0.0; 4],
                tokens.border,
                Token::NONE,
                0.0,
                0.0,
                PrimType::Line,
                SubElement::Background,
                desc.z,
            );
            right_border.z_and_opacity =
                GpuPrimitiveInstance::pack_z_opacity(desc.z, border_opacity);
            primitives.push(right_border);

            // 5. 相邻非选中标签之间的 1px × 16px DIVIDER 竖线（紧邻选中或悬停标签时隐藏）。
            let active_idx = state.active_index(desc);
            let show_divider = !active
                && control.phase == PointerPhase::Idle
                && index + 1 < desc.count()
                && index + 1 != active_idx;
            primitives.push(emit_shell_chrome_tab_divider(
                rect,
                show_divider,
                shared_tokens.divider,
                desc.z,
                1.0,
            ));

            // 6~7. 左右底部外凹圆角（始终发射以保持 24 态图元数恒定，非激活态与无横带模式不透明度置 0）。
            primitives.extend(emit_shell_chrome_concave_flares(
                rect,
                active && !detached,
                active_fill,
                desc.z,
                1.0,
            ));

            radii
        }
    };

    // 标签动态高亮选框采用纯外扩 PrimType::Stroke（ADR-0084），不内侵标签内容区；
    // 无高亮时保持透明槽位以维持图元数恒定。
    let (highlight_token, highlight_opacity) = match item.border_highlight {
        Some(highlight) => (highlight, 1.0),
        None => (Token::NONE, 0.0),
    };
    let outline_idx = primitives.len();
    primitives.push(outset_outline_radii(
        rect,
        hit_radii,
        highlight_token,
        1.5,
        0.0,
        highlight_opacity,
        desc.z.saturating_add(1),
    ));
    let outset_outlines = vec![crate::OutsetOutlineSpec::with_radii(
        outline_idx,
        rect,
        hit_radii,
        crate::OutlineWidthRole::LightFocus,
    )];

    let mut icons = Vec::new();
    let item_opacity = item.opacity.clamp(0.0, 1.0);
    let effective_icon = item.effective_icon();
    if let Some(icon_r) = desc.icon_rect(index, state.scroll_x) {
        push_widget_icon_command_with_opacity(
            &effective_icon,
            icon_r,
            16.0,
            text_token,
            item_opacity,
            disabled,
            desc.z,
            &mut icons,
        );
        if effective_icon != WidgetIcon::None {
            push_icon_badge_command(
                item.icon_badge,
                icon_r,
                text_token,
                disabled,
                desc.z,
                &mut icons,
            );
        }
    }

    glyphs_with_opacity(
        label,
        text_token,
        item_opacity,
        desc.z,
        &mut primitives,
        &mut payloads,
    );
    let focus_visual = (control.focus_visible).then(|| crate::FocusVisualSpec::standard(rect, 1.0));

    let hit = (!disabled).then(|| {
        HitRegion::new(item.id, CONTROL_LAYER, u32::from(desc.z), rect)
            .with_shape(Shape::Rounded {
                radii: hit_radii,
                corner_n: 2.0,
            })
            .with_cursor(CursorKind::Pointer)
    });
    let tab_label = if item.title.trim().is_empty() {
        format!("Tab {}", index + 1)
    } else {
        item.title.clone()
    };
    let mut a11y = A11yNode::new(Role::Tab, tab_label, rect)
        .clickable()
        .disabled(disabled)
        .with_position_in_set(index + 1, desc.count());
    a11y.selected = active;

    WidgetOutput {
        primitives,
        payloads,
        icons,
        hit,
        a11y: Some(a11y),
        focusable: !disabled,
        focus_visual,
        outset_outlines,
        ..Default::default()
    }
}

/// 输出单个标签页的关闭按钮。
///
/// 关闭按钮拥有独立节点，使点击“×”不会被误判为点击标签页，
/// 且辅助技术可以单独播报。
#[must_use]
pub fn emit_tab_close(
    node: u64,
    desc: &TabsDesc,
    state: &TabsState,
    index: usize,
    control: ControlState,
    tokens: TabsTokens,
) -> WidgetOutput {
    let Some(rect) = desc.close_rect(index, state.scroll_x) else {
        return WidgetOutput::default();
    };
    let disabled = control.disabled;
    let color = if disabled {
        Token::TEXT_DISABLED
    } else if control.phase == PointerPhase::Hovered {
        tokens.close_hover
    } else {
        tokens.close
    };
    let mut primitives = Vec::with_capacity(4);
    let mut payloads = Vec::with_capacity(2);
    let close_z = desc.z.saturating_add(1);
    emit_shell_chrome_close_button_primitives(
        rect,
        control.phase,
        disabled,
        color,
        close_z,
        1.0,
        &mut primitives,
        &mut payloads,
    );
    let focus_visual = (control.focus_visible).then(|| crate::FocusVisualSpec::standard(rect, 3.0));

    let hit = (!disabled).then(|| {
        HitRegion::new(node, CONTROL_LAYER, u32::from(close_z), rect)
            .with_shape(Shape::Rounded {
                radii: [4.0; 4],
                corner_n: 2.0,
            })
            .with_cursor(CursorKind::Pointer)
    });
    let title = desc
        .items
        .get(index)
        .map(|item| format!("Close {}", item.title))
        .unwrap_or_else(|| crate::BuiltinWidgetLabels::current().close.to_owned());
    WidgetOutput {
        primitives,
        payloads,
        hit,
        a11y: Some(
            A11yNode::new(Role::Button, title, rect)
                .clickable()
                .disabled(disabled),
        ),
        focusable: !disabled,
        focus_visual,
        ..Default::default()
    }
}

/// 输出末尾的“+”按钮（按给定水平滚动偏移定位，复用共享 4px 全圆角图标按钮原语）。
#[must_use]
fn emit_tabs_add_scrolled(
    node: u64,
    desc: &TabsDesc,
    scroll: f32,
    control: ControlState,
    tokens: TabsTokens,
) -> WidgetOutput {
    let Some(rect) = desc.add_rect_scrolled(scroll) else {
        return WidgetOutput::default();
    };
    let icon = WidgetIcon::fluent(FluentIcon::Plus);
    emit_tab_strip_action_button(&TabStripActionButtonSpec {
        node,
        rect,
        icon: &icon,
        icon_size: 12.0,
        accessible_name: "New tab",
        control,
        toggled: false,
        z: desc.z,
        hit_layer: CONTROL_LAYER,
        opacity: 1.0,
        motion_slot: 0,
        trigger_node: Some(node),
        icon_color: Some(tokens.tab_text),
    })
}

/// 输出末尾的“+”按钮。
#[must_use]
pub fn emit_tabs_add(
    node: u64,
    desc: &TabsDesc,
    control: ControlState,
    tokens: TabsTokens,
) -> WidgetOutput {
    emit_tabs_add_scrolled(node, desc, 0.0, control, tokens)
}

/// 输出 `+ | v` 组合按钮的 `1px` 垂直细分隔线（两侧各留 `2px` 呼吸间隙）与右侧 4px 全圆角下拉菜单按钮。
#[must_use]
pub fn emit_tabs_add_dropdown(
    node: u64,
    desc: &TabsDesc,
    scroll: f32,
    control: ControlState,
    tokens: TabsTokens,
) -> WidgetOutput {
    let Some(rect) = desc.add_dropdown_rect_scrolled(scroll) else {
        return WidgetOutput::default();
    };
    let div_h = TAB_STRIP_ACTION_DIVIDER_H.min(rect.size.y);
    let div_rect = Rect::new(
        rect.origin.x - TAB_ADD_SPLIT_DIVIDER_GAP - TAB_ADD_SPLIT_DIVIDER_W,
        rect.origin.y + (rect.size.y - div_h) * 0.5,
        TAB_ADD_SPLIT_DIVIDER_W,
        div_h,
    );
    let div_prim = emit_tab_strip_divider(div_rect, desc.z, 1.0);

    let icon = WidgetIcon::fluent(FluentIcon::ChevronDown);
    let mut btn_out = emit_tab_strip_action_button(&TabStripActionButtonSpec {
        node,
        rect,
        icon: &icon,
        icon_size: 12.0,
        accessible_name: "New tab options",
        control,
        toggled: false,
        z: desc.z,
        hit_layer: CONTROL_LAYER,
        opacity: 1.0,
        motion_slot: 1,
        trigger_node: Some(node),
        icon_color: Some(tokens.tab_text),
    });
    btn_out.primitives.insert(0, div_prim);
    btn_out
}

/// 发射单个水平标签栏声明式操作项（含前置/尾随 `NewTab` / `TabListDropdown` / `Separator` / `IconButton`）。
#[expect(clippy::too_many_arguments)]
fn emit_horizontal_tab_strip_action(
    tabs_node: u64,
    is_leading: bool,
    action: &TabStripAction,
    rect: Rect,
    z: u16,
    tokens: TabsTokens,
    motion_slot: u16,
    resolve_action_control: &mut impl FnMut(u64) -> ControlState,
    out: &mut WidgetOutput,
) {
    let base_z = u32::from(z);
    match action {
        TabStripAction::Separator => {
            let div_h = TAB_STRIP_ACTION_DIVIDER_H.min(rect.size.y);
            let div_rect = Rect::new(
                rect.origin.x + TAB_ADD_SPLIT_DIVIDER_GAP,
                rect.origin.y + (rect.size.y - div_h) * 0.5,
                TAB_ADD_SPLIT_DIVIDER_W,
                div_h,
            );
            out.primitives.push(emit_tab_strip_divider(div_rect, z, 1.0));
        }
        TabStripAction::NewTab { .. } => {
            let key = tab_add_node(tabs_node);
            let ctrl = resolve_action_control(key);
            let icon = WidgetIcon::fluent(FluentIcon::Plus);
            let btn_out = emit_tab_strip_action_button(&TabStripActionButtonSpec {
                node: key,
                rect,
                icon: &icon,
                icon_size: 12.0,
                accessible_name: "New tab",
                control: ctrl,
                toggled: false,
                z,
                hit_layer: CONTROL_LAYER,
                opacity: 1.0,
                motion_slot,
                trigger_node: Some(key),
                icon_color: Some(tokens.tab_text),
            });
            if let (Some(mut hit), Some(a11y)) = (btn_out.hit.clone(), btn_out.a11y.clone()) {
                hit.z = base_z;
                out.with_sub_control(key, hit, a11y, false);
                if btn_out.focusable {
                    out.push_focus_node(
                        unbound_input::FocusNode::new(unbound_input::FocusId::new(key))
                            .with_activation(unbound_input::ActivationPolicy::Button),
                    );
                }
            }
            out.append_child_primitives(btn_out);
        }
        TabStripAction::TabListDropdown { accessible_name } => {
            let key = tab_add_dropdown_node(tabs_node);
            let ctrl = resolve_action_control(key);
            let icon = WidgetIcon::fluent(FluentIcon::ChevronDown);
            let label = if accessible_name.is_empty() {
                "New tab options"
            } else {
                accessible_name.as_str()
            };
            let btn_out = emit_tab_strip_action_button(&TabStripActionButtonSpec {
                node: key,
                rect,
                icon: &icon,
                icon_size: 12.0,
                accessible_name: label,
                control: ctrl,
                toggled: false,
                z,
                hit_layer: CONTROL_LAYER,
                opacity: 1.0,
                motion_slot,
                trigger_node: Some(key),
                icon_color: Some(tokens.tab_text),
            });
            if let (Some(mut hit), Some(a11y)) = (btn_out.hit.clone(), btn_out.a11y.clone()) {
                hit.z = base_z;
                out.with_sub_control(key, hit, a11y, false);
                if btn_out.focusable {
                    out.push_focus_node(
                        unbound_input::FocusNode::new(unbound_input::FocusId::new(key))
                            .with_activation(unbound_input::ActivationPolicy::Button),
                    );
                }
            }
            out.append_child_primitives(btn_out);
        }
        TabStripAction::IconButton {
            id,
            icon,
            accessible_name,
            toggled,
            disabled,
            ..
        } => {
            let key = if is_leading {
                tab_leading_action_node(tabs_node, *id)
            } else {
                tab_trailing_action_node(tabs_node, *id)
            };
            let mut ctrl = resolve_action_control(key);
            if *disabled {
                ctrl.disabled = true;
            }
            let btn_out = emit_tab_strip_action_button(&TabStripActionButtonSpec {
                node: key,
                rect,
                icon,
                icon_size: 14.0,
                accessible_name: accessible_name.as_str(),
                control: ctrl,
                toggled: *toggled,
                z,
                hit_layer: CONTROL_LAYER,
                opacity: 1.0,
                motion_slot,
                trigger_node: Some(key),
                icon_color: Some(tokens.tab_text),
            });
            if let (Some(mut hit), Some(a11y)) = (btn_out.hit.clone(), btn_out.a11y.clone()) {
                hit.z = base_z;
                out.with_sub_control(key, hit, a11y, false);
                if btn_out.focusable {
                    out.push_focus_node(
                        unbound_input::FocusNode::new(unbound_input::FocusId::new(key))
                            .with_activation(unbound_input::ActivationPolicy::Button),
                    );
                }
            }
            out.append_child_primitives(btn_out);
        }
    }
}

/// 构造水平标签栏的声明式 [`FocusScope`]（`TabNavigationMode::Once` + 水平循环 `ManualActivate` 漫游）。
#[must_use]
pub const fn tabs_focus_scope(node: u64) -> FocusScope {
    FocusScope::new(ScopeId::from_raw(node))
        .with_navigation(TabNavigationMode::Once)
        .with_roving(
            RovingPolicy::linear(RovingOrientation::Horizontal, true)
                .with_activation(unbound_input::RovingActivation::ManualActivate),
        )
}

/// 使用调用方提供的通用子部件与扩展动作 [`ControlState`] 解析函数发射完整标签页栏。
///
/// 支持 `leading_actions` / `trailing_actions` 全量声明式动作项（并在 `trailing_actions` 为空时
/// 自动兼容 `addable` / `add_dropdown` 旧开关与既有节点键）。
#[must_use]
pub fn emit_tabs_with_action_control_states(
    node: u64,
    desc: &TabsDesc,
    state: &TabsState,
    text_ctx: &mut crate::ergonomics::TextCtx<'_>,
    mut resolve_tab_control: impl FnMut(usize) -> ControlState,
    mut resolve_close_control: impl FnMut(usize) -> ControlState,
    mut resolve_action_control: impl FnMut(u64) -> ControlState,
) -> WidgetOutput {
    let mut st = state.clone();
    if !st.initialised {
        st.snap(desc);
    }
    let tokens = TabsTokens::for_desc(desc);
    let mut out = emit_tabs_strip(desc, &st, tokens);
    if desc.count() > 0 {
        let active_key = tab_item_node(node, st.active_index(desc));
        if let Some(strip_a11y) = out.a11y.as_mut() {
            strip_a11y.active_descendant = Some(active_key);
        }
    }
    out.begin_focus_scope(
        tabs_focus_scope(node)
            .with_shortcut_context(unbound_input::commands::builtin_contexts::TAB_VIEW),
    );

    let active_idx = st.active_index(desc);
    let base_z = u32::from(desc.z);
    let close_hit_z = base_z.saturating_add(1);
    let mut shell_content_right = desc.rect.origin.x;
    let mut next_motion_slot = 0u16;

    if let Some(list_r) = desc.tab_list_button_rect() {
        shell_content_right = shell_content_right.max(list_r.max().x);
        let key = tab_list_dropdown_node(node);
        let ctrl = resolve_action_control(key);
        let icon = WidgetIcon::fluent(FluentIcon::ChevronDown);
        let btn_out = emit_tab_strip_action_button(&TabStripActionButtonSpec {
            node: key,
            rect: list_r,
            icon: &icon,
            icon_size: 12.0,
            accessible_name: "Search tabs",
            control: ctrl,
            toggled: false,
            z: desc.z,
            hit_layer: CONTROL_LAYER,
            opacity: 1.0,
            motion_slot: next_motion_slot,
            trigger_node: Some(key),
            icon_color: Some(tokens.tab_text),
        });
        if let (Some(mut hit), Some(a11y)) = (btn_out.hit.clone(), btn_out.a11y.clone()) {
            hit.z = base_z;
            out.with_sub_control(key, hit, a11y, false);
            if btn_out.focusable {
                out.push_focus_node(
                    unbound_input::FocusNode::new(unbound_input::FocusId::new(key))
                        .with_activation(unbound_input::ActivationPolicy::Button),
                );
            }
        } else if let Some(a11y) = btn_out.a11y.clone() {
            out.sub_a11y.push((key, a11y));
        }
        out.append_child_primitives(btn_out);
        next_motion_slot = next_motion_slot.saturating_add(1);
    }

    for (action, action_r) in desc.leading_action_rects() {
        shell_content_right = shell_content_right.max(action_r.max().x);
        emit_horizontal_tab_strip_action(
            node,
            true,
            &action,
            action_r,
            desc.z,
            tokens,
            next_motion_slot,
            &mut resolve_action_control,
            &mut out,
        );
        next_motion_slot = next_motion_slot.saturating_add(1);
    }

    if let Some(scroll_l) = desc.scroll_left_button_rect() {
        shell_content_right = shell_content_right.max(scroll_l.max().x);
        let key = tab_scroll_left_node(node);
        let mut ctrl = resolve_action_control(key);
        let can_left = st.scroll_x > 0.5;
        if !can_left {
            ctrl.disabled = true;
        }
        let icon = WidgetIcon::fluent(FluentIcon::ChevronLeft);
        let btn_out = emit_tab_strip_action_button(&TabStripActionButtonSpec {
            node: key,
            rect: scroll_l,
            icon: &icon,
            icon_size: 12.0,
            accessible_name: "Scroll tabs left",
            control: ctrl,
            toggled: false,
            z: desc.z,
            hit_layer: CONTROL_LAYER,
            opacity: 1.0,
            motion_slot: next_motion_slot,
            trigger_node: Some(key),
            icon_color: Some(tokens.tab_text),
        });
        if let (Some(mut hit), Some(a11y)) = (btn_out.hit.clone(), btn_out.a11y.clone()) {
            hit.z = base_z;
            out.with_sub_control(key, hit, a11y, false);
            if btn_out.focusable {
                out.push_focus_node(
                    unbound_input::FocusNode::new(unbound_input::FocusId::new(key))
                        .with_activation(unbound_input::ActivationPolicy::Button),
                );
            }
        } else if let Some(a11y) = btn_out.a11y.clone() {
            out.sub_a11y.push((key, a11y));
        }
        out.append_child_primitives(btn_out);
        next_motion_slot = next_motion_slot.saturating_add(1);
    }

    for idx in 0..desc.count() {
        let tab_r = desc.tab_rect(idx, st.scroll_x);
        if tab_r.width() <= 0.0 {
            continue;
        }
        shell_content_right = shell_content_right.max(tab_r.max().x);
        let label_r = desc.label_rect(idx, st.scroll_x);
        let has_icon = desc.icon_rect(idx, st.scroll_x).is_some();
        let has_close = desc.close_rect(idx, st.scroll_x).is_some();
        let align_x = match desc.style {
            TabViewStyle::Standard if !has_icon && !has_close => crate::ergonomics::AlignX::Center,
            TabViewStyle::Standard | TabViewStyle::ShellChrome => crate::ergonomics::AlignX::Left,
        };
        let title = &desc.items[idx].title;
        let glyphs = if label_r.width() > 0.0 {
            text_ctx.shape_line_ellipsized(
                title,
                label_r,
                SHELL_CHROME_FONT_SIZE,
                if idx == active_idx {
                    SHELL_CHROME_ACTIVE_FONT_WEIGHT
                } else {
                    SHELL_CHROME_INACTIVE_FONT_WEIGHT
                },
                align_x,
                crate::ergonomics::AlignY::Middle,
            )
        } else {
            Vec::new()
        };
        let item_key = tab_item_node(node, idx);
        let tab_ctrl = resolve_tab_control(idx);
        let tab_out = emit_tab(desc, &st, idx, tab_ctrl, &glyphs, tokens);
        if let (Some(mut hit), Some(a11y)) = (tab_out.hit.clone(), tab_out.a11y.clone()) {
            hit.node = item_key;
            hit.z = base_z;
            out.with_sub_control(item_key, hit, a11y, false);
            if tab_out.focusable {
                out.push_focus_node(
                    unbound_input::FocusNode::new(unbound_input::FocusId::new(item_key))
                        .with_activation(unbound_input::ActivationPolicy::Button)
                        .with_shortcut_context(unbound_input::commands::builtin_contexts::LIST),
                );
            }
        }
        out.append_child_primitives(tab_out);

        if desc.close_rect(idx, st.scroll_x).is_some() {
            let close_key = tab_close_node(node, idx);
            let close_ctrl = resolve_close_control(idx);
            let close_out = emit_tab_close(close_key, desc, &st, idx, close_ctrl, tokens);
            if let (Some(mut close_hit), Some(close_a11y)) =
                (close_out.hit.clone(), close_out.a11y.clone())
            {
                close_hit.z = close_hit_z;
                out.with_sub_control(close_key, close_hit, close_a11y, false);
                if close_out.focusable {
                    out.push_focus_node(
                        unbound_input::FocusNode::new(unbound_input::FocusId::new(close_key))
                            .with_activation(unbound_input::ActivationPolicy::Button),
                    );
                }
            }
            out.append_child_primitives(close_out);
        }
    }

    if let Some(scroll_r) = desc.scroll_right_button_rect() {
        shell_content_right = shell_content_right.max(scroll_r.max().x);
        let key = tab_scroll_right_node(node);
        let mut ctrl = resolve_action_control(key);
        let can_right = st.scroll_x + 0.5 < desc.max_scroll();
        if !can_right {
            ctrl.disabled = true;
        }
        let icon = WidgetIcon::fluent(FluentIcon::ChevronRight);
        let btn_out = emit_tab_strip_action_button(&TabStripActionButtonSpec {
            node: key,
            rect: scroll_r,
            icon: &icon,
            icon_size: 12.0,
            accessible_name: "Scroll tabs right",
            control: ctrl,
            toggled: false,
            z: desc.z,
            hit_layer: CONTROL_LAYER,
            opacity: 1.0,
            motion_slot: next_motion_slot,
            trigger_node: Some(key),
            icon_color: Some(tokens.tab_text),
        });
        if let (Some(mut hit), Some(a11y)) = (btn_out.hit.clone(), btn_out.a11y.clone()) {
            hit.z = base_z;
            out.with_sub_control(key, hit, a11y, false);
            if btn_out.focusable {
                out.push_focus_node(
                    unbound_input::FocusNode::new(unbound_input::FocusId::new(key))
                        .with_activation(unbound_input::ActivationPolicy::Button),
                );
            }
        } else if let Some(a11y) = btn_out.a11y.clone() {
            out.sub_a11y.push((key, a11y));
        }
        out.append_child_primitives(btn_out);
        next_motion_slot = next_motion_slot.saturating_add(1);
    }

    for (action, action_r) in desc.trailing_action_rects_scrolled(st.scroll_x) {
        shell_content_right = shell_content_right.max(action_r.max().x);
        emit_horizontal_tab_strip_action(
            node,
            false,
            &action,
            action_r,
            desc.z,
            tokens,
            next_motion_slot,
            &mut resolve_action_control,
            &mut out,
        );
        next_motion_slot = next_motion_slot.saturating_add(1);
    }

    out.end_focus_scope();

    // 顶层标签栏兜底热区置于子热区之下（`z - 1`），避免抢占子标签、关闭按钮或操作按钮的命中。
    // `ShellChrome` 模式下仅收缩至实际内容包围盒（左缘至最右侧标签/操作按钮右缘），
    // 右侧视觉空白不再发射 `CONTROL_LAYER` 兜底热区，从而天然透传给底层 `TITLE_BAR_DRAG_ID`。
    let fallback_hit_rect = match desc.style {
        TabViewStyle::Standard => Some(desc.rect),
        TabViewStyle::ShellChrome => {
            let content_w = (shell_content_right - desc.rect.origin.x).clamp(0.0, desc.rect.size.x);
            (content_w > 0.0 && desc.rect.size.y > 0.0).then(|| {
                Rect::new(
                    desc.rect.origin.x,
                    desc.rect.origin.y,
                    content_w,
                    desc.rect.size.y,
                )
            })
        }
    };
    out.hit = fallback_hit_rect.map(|bounds| {
        HitRegion::new(node, CONTROL_LAYER, base_z.saturating_sub(1), bounds)
            .with_cursor(CursorKind::Pointer)
    });
    out.a11y = Some(A11yNode::new(Role::TabList, "Tabs", desc.rect));
    out
}

/// 使用调用方提供的独立子部件 [`ControlState`] 解析函数发射完整标签页栏（支持 `+ | v` 独立下拉按钮态）。
#[allow(clippy::too_many_arguments)]
#[must_use]
pub fn emit_tabs_with_split_add_control_states(
    node: u64,
    desc: &TabsDesc,
    state: &TabsState,
    text_ctx: &mut crate::ergonomics::TextCtx<'_>,
    resolve_tab_control: impl FnMut(usize) -> ControlState,
    resolve_close_control: impl FnMut(usize) -> ControlState,
    add_control: ControlState,
    add_dropdown_control: ControlState,
) -> WidgetOutput {
    let add_key = tab_add_node(node);
    let dropdown_key = tab_add_dropdown_node(node);
    let fallback = ControlState {
        disabled: add_control.disabled,
        ..ControlState::default()
    };
    emit_tabs_with_action_control_states(
        node,
        desc,
        state,
        text_ctx,
        resolve_tab_control,
        resolve_close_control,
        |action_key| {
            if action_key == add_key {
                add_control
            } else if action_key == dropdown_key {
                add_dropdown_control
            } else {
                fallback
            }
        },
    )
}

/// 使用调用方提供的独立子部件 [`ControlState`] 解析函数发射完整标签页栏。
///
/// 合并各标签页、关闭按钮与新建按钮的输出时统一通过 [`WidgetOutput::append_child_primitives`]
/// 重定位 `extra_payload_idx`，并为每个可见标签页、关闭按钮（更高 `z` 序）与新建按钮注册独立
/// `sub_hits` / `sub_a11y` / `sub_focus_order`。
#[must_use]
pub fn emit_tabs_with_control_states(
    node: u64,
    desc: &TabsDesc,
    state: &TabsState,
    text_ctx: &mut crate::ergonomics::TextCtx<'_>,
    resolve_tab_control: impl FnMut(usize) -> ControlState,
    resolve_close_control: impl FnMut(usize) -> ControlState,
    add_control: ControlState,
) -> WidgetOutput {
    let dropdown_control = ControlState {
        disabled: add_control.disabled,
        ..ControlState::default()
    };
    emit_tabs_with_split_add_control_states(
        node,
        desc,
        state,
        text_ctx,
        resolve_tab_control,
        resolve_close_control,
        add_control,
        dropdown_control,
    )
}

impl TabsDesc {
    /// 创建无 Rect 的标签页栏描述符。
    #[must_use]
    pub fn titles(titles: &[&str]) -> Self {
        Self::new(Rect::ZERO, titles)
    }
}

impl UiWidget for TabsDesc {
    type State = crate::tabs::TabsState;

    const FOCUS_CONTRACT: crate::ergonomics::FocusContract =
        crate::ergonomics::FocusContract::RovingGroup { orientation: unbound_input::RovingOrientation::Horizontal, activation: unbound_input::RovingActivation::FollowFocus };

    fn intrinsic_size(&self, _text_ctx: &mut TextCtx<'_>) -> Vec2 {
        let tab_w = self.effective_tab_width();
        let w = (self.shell_left_inset() + self.count() as f32 * tab_w + self.add_cluster_width())
            .max(self.rect.width())
            .max(200.0);
        Vec2::new(w, self.rect.height().max(crate::tabs::TAB_STRIP_HEIGHT))
    }

    fn reduce(
        &self,
        state: &mut Self::State,
        rect: Rect,
        event: &WidgetInputEvent,
        ctx: &WidgetReduceCtx,
    ) -> WidgetReduceOutcome {
        let mut desc = self.clone();
        desc.rect = rect;
        match event {
            WidgetInputEvent::PointerDown { pos, .. } => {
                if desc.hit_test_non_tab_control(state.scroll_x, *pos) {
                    return WidgetReduceOutcome::consumed();
                }
                let left_origin = rect.origin.x + desc.strip_left_offset();
                let rel_x = pos.x - left_origin + state.scroll_x;
                let tab_w = desc.effective_tab_width().max(1.0);
                if rel_x >= 0.0 && pos.x <= left_origin + desc.strip_width() {
                    let idx = (rel_x / tab_w).floor() as usize;
                    if idx < desc.count() {
                        state.activate(&desc, idx);
                        state.snap(&desc);
                        return WidgetReduceOutcome::with_intent(WidgetIntent::SelectIndex(idx));
                    }
                }
                WidgetReduceOutcome::ignored()
            }
            WidgetInputEvent::Command { id, .. } => {
                use unbound_input::commands::builtin_commands as bc;
                let count = desc.count();
                if count == 0 {
                    return WidgetReduceOutcome::ignored();
                }
                let action = match id.as_str() {
                    bc::NAV_LEFT | bc::TAB_PREV => unbound_input::NavAction::Left,
                    bc::NAV_RIGHT | bc::TAB_NEXT => unbound_input::NavAction::Right,
                    bc::NAV_HOME => unbound_input::NavAction::Home,
                    bc::NAV_END => unbound_input::NavAction::End,
                    bc::NAV_CONFIRM => unbound_input::NavAction::Confirm,
                    _ => return WidgetReduceOutcome::ignored(),
                };
                let focus_idx = if action == unbound_input::NavAction::Confirm {
                    ctx.active_sub_key
                        .and_then(|sub| {
                            (0..count)
                                .find(|&idx| crate::tabs::tab_item_node(ctx.host_key, idx) == sub)
                        })
                        .or(Some(state.active.min(count - 1)))
                } else {
                    Some(state.active.min(count - 1))
                };
                let outcome = unbound_input::step_nav(
                    unbound_input::NavTopology::Linear {
                        orientation: RovingOrientation::Horizontal,
                        wrap: true,
                    },
                    unbound_input::NavState {
                        focused_index: focus_idx,
                        selected_index: Some(state.active.min(count - 1)),
                        count,
                        page_size: 1,
                    },
                    action,
                    unbound_input::RovingActivation::FollowFocus,
                    None,
                );
                if let Some(idx) = outcome.selected_index.or(outcome.focused_index) {
                    state.activate(&desc, idx);
                    state.snap(&desc);
                    WidgetReduceOutcome::with_intent(WidgetIntent::SelectIndex(idx))
                } else {
                    WidgetReduceOutcome::ignored()
                }
            }
            // shortcut-gate: allow: WAI-ARIA Space 激活无对应内置 CommandId
            WidgetInputEvent::KeyDown(chord) => {
                let count = desc.count();
                if count == 0 || chord.ctrl || chord.alt || chord.meta {
                    return WidgetReduceOutcome::ignored();
                }
                // shortcut-gate: allow: WAI-ARIA Space 激活无对应内置 CommandId
                let next = match chord.key {
                    KeyName::Named("Space") | KeyName::Char(' ') => ctx
                        .active_sub_key
                        .and_then(|sub| {
                            (0..count)
                                .find(|&idx| crate::tabs::tab_item_node(ctx.host_key, idx) == sub)
                        })
                        .or(Some(state.active.min(count - 1))),
                    _ => None,
                };
                if let Some(idx) = next {
                    state.activate(&desc, idx);
                    state.snap(&desc);
                    WidgetReduceOutcome::with_intent(WidgetIntent::SelectIndex(idx))
                } else {
                    WidgetReduceOutcome::ignored()
                }
            }
            _ => WidgetReduceOutcome::ignored(),
        }
    }

    fn emit_laid_out(
        &self,
        node: u64,
        rect: Rect,
        control: ControlState,
        state: &Self::State,
        text_ctx: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        let mut desc = self.clone();
        desc.rect = rect;
        let idle_sub = ControlState {
            disabled: control.disabled,
            ..ControlState::default()
        };
        crate::tabs::emit_tabs_with_control_states(
            node,
            &desc,
            state,
            text_ctx,
            |_idx| control,
            |_idx| idle_sub,
            idle_sub,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::TAB_STRIP_ACTION_RADIUS;
    use unbound_icons::IconSource;

    fn desc() -> TabsDesc {
        TabsDesc::new(Rect::new(0.0, 0.0, 300.0, 36.0), &["One", "Two", "Three"])
    }

    fn shell_desc(width: f32, count: usize) -> TabsDesc {
        let items: Vec<TabItem> = (0..count)
            .map(|i| {
                TabItem::new(i as u64 + 1, format!("Tab {}", i + 1))
                    .with_icon(FluentIcon::Folder)
                    .with_tooltip(format!("Path {}", i + 1))
            })
            .collect();
        TabsDesc::new(Rect::new(0.0, 0.0, width, TAB_STRIP_HEIGHT), &[])
            .with_items(items)
            .with_addable(true)
            .with_style(TabViewStyle::ShellChrome)
            .with_width_mode(TabWidthMode::adaptive_default())
    }

    #[test]
    fn shell_chrome_active_tab_is_borderless_by_default_and_add_plus_is_1px() {
        let desc = shell_desc(720.0, 2);
        let state = TabsState::new(0);
        let tokens = TabsTokens::standard();

        // 默认 ShellChrome 激活标签页无外描边（三段边线透明度为 0）
        let active_out = emit_tab(&desc, &state, 0, ControlState::default(), &[], tokens);
        for border_prim in &active_out.primitives[1..=3] {
            assert_eq!(
                border_prim.opacity(),
                0.0,
                "active ShellChrome tab must be borderless by default"
            );
        }

        // 显式启用 shell_active_border(true) 时恢复 1px 外描边，且图元数恒定
        let bordered_desc = desc.clone().with_shell_active_border(true);
        let bordered_out = emit_tab(
            &bordered_desc,
            &state,
            0,
            ControlState::default(),
            &[],
            tokens,
        );
        assert_eq!(active_out.primitives.len(), bordered_out.primitives.len());
        for border_prim in &bordered_out.primitives[1..=3] {
            assert!(
                (border_prim.opacity() - 1.0).abs() < 1e-4,
                "bordered ShellChrome tab must render 1px border when opted in"
            );
        }

        // ShellChrome 新建 `+` 按钮统一复用 4px 全圆角共享原语与 FluentIcon::Plus
        let add_out = emit_tabs_add(99, &desc, ControlState::default(), tokens);
        assert_eq!(add_out.primitives.len(), 1);
        assert_eq!(add_out.primitives[0].radii(), [TAB_STRIP_ACTION_RADIUS; 4]);
        assert_eq!(add_out.icons.len(), 1);
        assert_eq!(add_out.icons[0].source, IconSource::fluent(FluentIcon::Plus));
        assert!(add_out.icons[0].motion_slot.is_some());
    }

    #[test]
    fn tabs_are_laid_out_left_to_right() {
        let desc = desc();
        assert_eq!(desc.tab_rect(0, 0.0).origin.x, 0.0);
        assert_eq!(desc.tab_rect(1, 0.0).origin.x, TAB_WIDTH);
        assert_eq!(desc.tab_rect(2, 0.0).origin.x, TAB_WIDTH * 2.0);
    }

    #[test]
    fn a_tab_past_the_strip_is_clipped_away() {
        let desc = desc();
        // 300 px 宽，140 px 标签页：标签页 2 从 280 开始，可见 20 px。
        let third = desc.tab_rect(2, 0.0);
        assert_eq!(third.origin.x, 280.0);
        assert_eq!(third.size.x, 20.0);
    }

    #[test]
    fn scrolling_reveals_the_last_tab() {
        let desc = desc();
        let mut state = TabsState::new(0);
        state.snap(&desc);
        assert_eq!(desc.max_scroll(), 120.0);
        assert!(state.scroll_by(&desc, 500.0));
        assert_eq!(state.scroll_x, 120.0);
        let third = desc.tab_rect(2, state.scroll_x);
        assert_eq!(third.origin.x, 160.0);
        assert_eq!(third.size.x, 140.0);
    }

    #[test]
    fn activating_a_tab_reveals_it() {
        let desc = desc();
        let mut state = TabsState::new(0);
        state.snap(&desc);
        assert!(state.activate(&desc, 2));
        assert_eq!(state.scroll_x, 120.0);
        assert!(!state.activate(&desc, 2));
    }

    #[test]
    fn the_indicator_snaps_and_then_animates() {
        let desc = desc();
        let mut state = TabsState::new(0);
        state.snap(&desc);
        let rest = state.indicator_rect(&desc);
        let expected_w = TAB_STANDARD_INDICATOR_MAX_WIDTH;
        let expected_x0 = (TAB_WIDTH - expected_w) * 0.5;
        assert!((rest.origin.x - expected_x0).abs() < 0.01);
        assert!((rest.size.x - expected_w).abs() < 0.01);
        assert!((rest.size.y - TAB_STANDARD_INDICATOR_HEIGHT).abs() < 0.01);

        state.activate(&desc, 1);
        state.sync(&desc);
        assert!(state.is_animating());
        for _ in 0..120 {
            state.advance(1.0 / 60.0);
        }
        let moved = state.indicator_rect(&desc);
        assert!((moved.origin.x - (TAB_WIDTH + expected_x0)).abs() < 1.0);
        assert!((moved.size.x - expected_w).abs() < 1.0);
    }

    #[test]
    fn the_indicator_clamps_when_the_active_tab_leaves_the_strip() {
        let desc = desc();
        let mut state = TabsState::new(2);
        state.snap(&desc);
        let indicator = state.indicator_rect(&desc);
        assert!((indicator.size.x - TAB_STANDARD_INDICATOR_MIN_WIDTH).abs() < 0.01);
        assert!(
            (indicator.origin.x - (280.0 + (20.0 - TAB_STANDARD_INDICATOR_MIN_WIDTH) * 0.5)).abs()
                < 0.01
        );
    }

    #[test]
    fn standard_selector_bar_hides_bottom_rule_and_uses_rounded_pill_indicator() {
        let desc = desc();
        let mut state = TabsState::new(0);
        state.snap(&desc);
        let tokens = TabsTokens::standard();
        assert_eq!(tokens.tab_active, Token::NONE);

        let strip = emit_tabs_strip(&desc, &state, tokens);
        assert_eq!(strip.primitives.len(), 3);
        assert!(
            strip.primitives[1].opacity() <= 1e-4,
            "Standard SelectorBar strip must hide full-width bottom divider while preserving 3-primitive shape"
        );
        let indicator = strip.primitives[2];
        assert!(
            (indicator.radii()[0] - TAB_STANDARD_INDICATOR_RADIUS).abs() < 0.05,
            "Standard SelectorBar pill radius must be 1.5px, got {}",
            indicator.radii()[0]
        );

        let active_idle = emit_tab(&desc, &state, 0, ControlState::default(), &[], tokens);
        assert_eq!(
            active_idle.primitives[0].fill_token_or_uv,
            u32::from(Token::NONE.raw())
        );
        let active_hover = emit_tab(
            &desc,
            &state,
            0,
            ControlState {
                phase: PointerPhase::Hovered,
                ..ControlState::default()
            },
            &[],
            tokens,
        );
        assert_eq!(
            active_hover.primitives[0].fill_token_or_uv,
            u32::from(tokens.tab_hover.raw())
        );
    }

    #[test]
    fn the_close_affordance_only_exists_when_the_tab_is_wide_enough() {
        let desc = desc();
        assert!(desc.close_rect(0, 0.0).is_some());
        assert!(desc.close_rect(2, 0.0).is_none(), "20 px is too narrow");
        let wide = desc.clone().with_tab_width(80.0);
        assert!(wide.close_rect(2, 0.0).is_some());
    }

    #[test]
    fn the_add_button_sits_at_the_trailing_edge() {
        let desc = desc().with_addable(true);
        let add = desc.add_rect().expect("addable");
        assert_eq!(add.origin.x, 300.0 - TAB_STRIP_HEIGHT);
        assert_eq!(desc.strip_width(), 300.0 - TAB_STRIP_HEIGHT);
    }

    #[test]
    fn arrow_keys_wrap_and_home_end_jump() {
        let desc = desc();
        assert_eq!(reduce_tabs_key(&desc, 0, TabsKey::Left), 2);
        assert_eq!(reduce_tabs_key(&desc, 2, TabsKey::Right), 0);
        assert_eq!(reduce_tabs_key(&desc, 1, TabsKey::Home), 0);
        assert_eq!(reduce_tabs_key(&desc, 1, TabsKey::End), 2);
    }

    #[test]
    fn a_tab_is_pickable_and_the_active_tab_is_selected() {
        let desc = desc();
        let state = TabsState::new(1);
        let tokens = TabsTokens::standard();
        let output = emit_tab(&desc, &state, 1, ControlState::default(), &[], tokens);
        let hit = output.hit.expect("a tab is pickable");
        assert_eq!(hit.node, 2);
        let a11y = output.a11y.expect("a tab is reachable");
        assert_eq!(a11y.role, Role::Tab);
        assert!(a11y.selected);
        assert_eq!(a11y.label, "Two");
    }

    #[test]
    fn a_hovered_tab_paints_the_hover_fill() {
        let desc = desc();
        let state = TabsState::new(0);
        let tokens = TabsTokens::standard();
        let output = emit_tab(
            &desc,
            &state,
            1,
            ControlState {
                phase: PointerPhase::Hovered,
                ..ControlState::default()
            },
            &[],
            tokens,
        );
        assert_eq!(
            output.primitives[0].fill_token_or_uv,
            tokens.tab_hover.raw() as u32
        );
    }

    #[test]
    fn the_close_button_is_its_own_control() {
        let desc = desc();
        let state = TabsState::new(0);
        let tokens = TabsTokens::standard();
        let output = emit_tab_close(77, &desc, &state, 0, ControlState::default(), tokens);
        let hit = output.hit.expect("the close button is pickable");
        assert_eq!(hit.node, 77);
        assert_eq!(
            output.payloads.len(),
            2,
            "the close icon's two curve strokes must retain their GPU payloads"
        );
        let a11y = output.a11y.expect("the close button is reachable");
        assert_eq!(a11y.role, Role::Button);
        assert_eq!(a11y.label, "Close One");
    }

    #[test]
    fn the_strip_paints_the_indicator() {
        let desc = desc();
        let mut state = TabsState::new(0);
        state.snap(&desc);
        let output = emit_tabs_strip(&desc, &state, TabsTokens::standard());
        assert_eq!(output.primitives.len(), 3);
    }

    #[test]
    fn adaptive_width_clamps_between_min_and_max_and_triggers_overflow() {
        // 宽容器：2 个标签上限夹紧至 240px，首标签留出左侧外凹留白，且 `+` 按钮紧随末标签流末端。
        let wide = shell_desc(800.0, 2);
        assert_eq!(wide.effective_tab_width(), TAB_MAX_WIDTH);
        assert!(!wide.is_overflowing());
        assert!(wide.tab_rect(0, 0.0).origin.x >= TAB_SHELL_CORNER_RADIUS);
        let add = wide.add_rect().expect("addable");
        assert_eq!(
            add.origin.x,
            TAB_SHELL_LEFT_INSET + TAB_MAX_WIDTH * 2.0 + TAB_ADD_GAP
        );
        assert_eq!(add.size.x, TAB_ADD_WIDTH);
        assert_eq!(add.size.y, TAB_ADD_HEIGHT);

        // 中等容器：4 个标签按 strip_width 等分压缩至 (644 - 8 - 36) / 4 = 150px。
        let medium = shell_desc(636.0 + TAB_SHELL_LEFT_INSET, 4);
        assert_eq!(medium.effective_tab_width(), 150.0);
        assert!(!medium.is_overflowing());

        // 窄容器：6 个标签触底 140px 并开启水平溢出滚动，`+` 按钮停靠可视区右沿。
        let narrow = shell_desc(436.0 + TAB_SHELL_LEFT_INSET, 6);
        assert_eq!(narrow.effective_tab_width(), TAB_MIN_WIDTH);
        assert!(narrow.is_overflowing());
        assert_eq!(narrow.max_scroll(), 6.0 * TAB_MIN_WIDTH - 400.0);
        let docked_add = narrow.add_rect().expect("addable");
        assert_eq!(
            docked_add.origin.x,
            436.0 + TAB_SHELL_LEFT_INSET - TAB_ADD_WIDTH
        );
    }

    #[test]
    fn shell_chrome_keeps_constant_primitive_count_across_24_states() {
        let desc = shell_desc(600.0, 3);
        let tokens = TabsTokens::standard();
        let mut counts = Vec::new();
        for active in [0usize, 1] {
            let state = TabsState::new(active);
            for phase in [
                PointerPhase::Idle,
                PointerPhase::Hovered,
                PointerPhase::Pressed,
            ] {
                for focused in [false, true] {
                    for disabled in [false, true] {
                        let control = ControlState {
                            phase,
                            focused,
                            focus_visible: focused,
                            disabled,
                            selected: active == 0,
                        };
                        let out = emit_tab(&desc, &state, 0, control, &[], tokens);
                        counts.push(out.primitives.len());
                    }
                }
            }
        }
        assert_eq!(counts.len(), 24);
        assert!(counts.windows(2).all(|w| w[0] == w[1]), "{counts:?}");
    }

    #[test]
    fn shell_chrome_selected_card_has_top_and_side_borders_without_bottom_stroke() {
        let desc = shell_desc(600.0, 3).with_shell_active_border(true);
        assert!(!desc.shell_bottom_divider);
        let state = TabsState::new(1);
        let tokens = TabsTokens::shell_chrome();

        // 默认隐藏底线时仍保留 3 图元槽位且双线段 opacity 归零。
        let strip = emit_tabs_strip(&desc, &state, tokens);
        assert_eq!(strip.primitives.len(), 3);
        assert_eq!(strip.primitives[1].opacity(), 0.0);
        assert_eq!(strip.primitives[2].opacity(), 0.0);

        // 显式启用 shell_bottom_divider(true) 后恢复底线，并避让左右外凹圆角区域。
        let divided_desc = desc.clone().with_shell_bottom_divider(true);
        let divided_strip = emit_tabs_strip(&divided_desc, &state, tokens);
        assert_eq!(divided_strip.primitives.len(), 3);
        let active_rect = divided_desc.tab_rect(1, 0.0);
        assert_eq!(
            divided_strip.primitives[1].size[0],
            (active_rect.origin.x - TAB_SHELL_CORNER_RADIUS).max(0.0)
        );
        assert_eq!(divided_strip.primitives[1].opacity(), 1.0);
        assert_eq!(
            divided_strip.primitives[2].local_pos[0],
            active_rect.max().x + TAB_SHELL_CORNER_RADIUS
        );
        assert_eq!(divided_strip.primitives[2].opacity(), 1.0);

        let active_tab = emit_tab(&desc, &state, 1, ControlState::default(), &[], tokens);
        assert_eq!(
            active_tab.primitives[0].fill_token_or_uv,
            u32::from(Token::CHROME_SURFACE.raw())
        );
        // 左右外凹圆角图元位于索引 5、6，激活态不透明度为 1.0。
        assert_eq!(
            active_tab.primitives[5].prim_type(),
            PrimType::ConcaveCorner
        );
        assert_eq!(
            active_tab.primitives[6].prim_type(),
            PrimType::ConcaveCorner
        );
        assert_eq!(active_tab.primitives[5].opacity(), 1.0);
        assert_eq!(active_tab.primitives[6].opacity(), 1.0);
        // 顶/左/右描边透明度为 1.0，右侧非选中分隔线透明度为 0.0。
        assert_eq!(active_tab.primitives[1].opacity(), 1.0);
        assert_eq!(active_tab.primitives[2].opacity(), 1.0);
        assert_eq!(active_tab.primitives[3].opacity(), 1.0);
        assert_eq!(active_tab.primitives[4].opacity(), 0.0);

        // 非选中标签 0 紧邻选中标签 1，分隔线应自动隐藏。
        let adjacent_inactive = emit_tab(&desc, &state, 0, ControlState::default(), &[], tokens);
        assert_eq!(adjacent_inactive.primitives[1].opacity(), 0.0);
        assert_eq!(adjacent_inactive.primitives[4].opacity(), 0.0);

        // 两个连续非选中标签（active=2 时标签 0 与标签 1 之间）应显示 1px × 16px 分隔竖线。
        let state_last = TabsState::new(2);
        let non_adjacent = emit_tab(&desc, &state_last, 0, ControlState::default(), &[], tokens);
        assert_eq!(non_adjacent.primitives[4].opacity(), 1.0);
        assert_eq!(non_adjacent.primitives[4].size, [1.0, 16.0]);
    }

    #[test]
    fn close_hit_is_independent_and_middle_and_right_click_emit_events() {
        let mut desc = shell_desc(600.0, 3);
        desc.items[2] = desc.items[2].clone().pinned();
        assert!(
            desc.close_rect(2, 0.0).is_none(),
            "pinned tabs must not render a close button"
        );

        let mut state = TabsState::new(0);
        let close_rect = desc.close_rect(1, 0.0).expect("tab 1 is closable");
        assert_eq!(close_rect.size.x, TAB_CLOSE_HIT_SIZE);
        assert_eq!(close_rect.size.y, TAB_CLOSE_HIT_SIZE);

        // 点击标签 1 的关闭按钮：发射 CloseRequested 且不得误触选中标签 1。
        let close_evt = desc.handle_left_click(&mut state, close_rect.center());
        assert_eq!(
            close_evt,
            Some(TabViewEvent::CloseRequested { id: 2, index: 1 })
        );
        assert_eq!(state.active, 0);

        // 点击标签 1 标题区：切换激活至标签 1。
        let label_center = desc.label_rect(1, 0.0).center();
        let select_evt = desc.handle_left_click(&mut state, label_center);
        assert_eq!(select_evt, Some(TabViewEvent::Selected { id: 2, index: 1 }));
        assert_eq!(state.active, 1);

        // 点击 `+` 按钮：发射 AddClicked。
        let add_center = desc.add_rect().expect("addable").center();
        assert_eq!(
            desc.handle_left_click(&mut state, add_center),
            Some(TabViewEvent::AddClicked)
        );

        // 右键点击标签 0：发射 ContextMenuRequested。
        let tab0_center = desc.tab_rect(0, 0.0).center();
        let right_pos = Vec2::new(tab0_center.x + 2.4, tab0_center.y);
        assert_eq!(
            desc.handle_right_click(&state, right_pos),
            Some(TabViewEvent::ContextMenuRequested {
                id: 1,
                index: 0,
                screen_pos: [right_pos.x.round() as i32, right_pos.y.round() as i32],
            })
        );
    }

    #[test]
    fn tab_item_widget_icon_precedence_and_external_texture_emission() {
        let plain = TabItem::new(1, "Plain");
        assert_eq!(plain.effective_icon(), WidgetIcon::None);

        let vec_tab = TabItem::new(2, "Docs").with_icon(FluentIcon::Folder);
        assert_eq!(
            vec_tab.effective_icon(),
            WidgetIcon::fluent(FluentIcon::Folder)
        );

        let tex_tab = TabItem::new(3, "Preview")
            .with_icon(FluentIcon::Folder)
            .with_widget_icon(WidgetIcon::external_texture(52));
        assert_eq!(tex_tab.effective_icon(), WidgetIcon::external_texture(52));

        let desc = TabsDesc::new(Rect::new(0.0, 0.0, 480.0, TAB_STRIP_HEIGHT), &[])
            .with_items(vec![tex_tab]);
        assert!(desc.icon_rect(0, 0.0).is_some());

        let state = TabsState::new(0);
        let tokens = TabsTokens::standard();
        let out = emit_tab(&desc, &state, 0, ControlState::default(), &[], tokens);
        let cmd = out.icons.first().expect("tab external icon draw command");
        assert_eq!(cmd.source, IconSource::external_texture(52));
        assert_eq!(cmd.options.size, Some(16.0));
        assert!(!cmd.options.disabled);
    }

    #[test]
    fn tab_sub_node_keys_are_deterministic_and_distinct() {
        let tabs_key = 0x1234_5678u64;
        let add = tab_add_node(tabs_key);
        assert_ne!(add, tabs_key);
        let mut keys = vec![tabs_key, add];
        for idx in 0..8 {
            let item = tab_item_node(tabs_key, idx);
            let close = tab_close_node(tabs_key, idx);
            assert_eq!(item, tab_item_node(tabs_key, idx));
            assert_eq!(close, tab_close_node(tabs_key, idx));
            assert!(!keys.contains(&item), "duplicate tab item key at {idx}");
            assert!(!keys.contains(&close), "duplicate tab close key at {idx}");
            assert_ne!(item, close);
            keys.push(item);
            keys.push(close);
        }
    }

    #[test]
    fn close_icon_curve_span_matches_win11_geometry() {
        let desc = shell_desc(600.0, 2);
        let state = TabsState::new(0);
        let tokens = TabsTokens::standard();
        let out = emit_tab_close(
            tab_close_node(99, 0),
            &desc,
            &state,
            0,
            ControlState::default(),
            tokens,
        );
        let curves: Vec<_> = out
            .primitives
            .iter()
            .filter(|p| p.prim_type() == PrimType::Curve)
            .collect();
        assert_eq!(
            curves.len(),
            2,
            "close icon must emit two diagonal curve strokes"
        );
        for curve in curves {
            let payload = out
                .payloads
                .get(curve.extra_payload_idx as usize)
                .expect("curve payload in bounds");
            let dx = (payload.p2[0] - payload.p0[0]).abs();
            let dy = (payload.p2[1] - payload.p0[1]).abs();
            assert!(
                (8.0..=9.0).contains(&dx) && (8.0..=9.0).contains(&dy),
                "expected 8..=9px close cross span, got dx={dx}, dy={dy}"
            );
        }
    }

    #[test]
    fn declarative_multi_tab_rebases_payloads_and_registers_sub_hits() {
        use crate::ergonomics::{TextCtx, UiWidget};

        let mut engine = unbound_text::TextEngine::new();
        let mut cache = unbound_text::GlyphCache::new();
        let mut text_ctx = TextCtx {
            engine: &mut engine,
            cache: &mut cache,
            atlas_clock: 1,
            raster_scale: 1.0,
            caret_blink_visible: true,
        };
        let desc = TabsDesc::new(Rect::new(0.0, 0.0, 720.0, TAB_STRIP_HEIGHT), &[])
            .with_items(vec![
                TabItem::new(1, "Alpha"),
                TabItem::new(2, "Beta").with_icon(FluentIcon::Folder),
                TabItem::new(3, "Gamma").with_widget_icon(WidgetIcon::external_texture(52)),
            ])
            .with_addable(true)
            .with_style(TabViewStyle::ShellChrome)
            .with_width_mode(TabWidthMode::adaptive_default());
        let state = TabsState::new(1);
        let tabs_key = 4242u64;
        let out = desc.emit_laid_out(
            tabs_key,
            desc.rect,
            ControlState::default(),
            &state,
            &mut text_ctx,
        );
        let close_rects: Vec<Rect> = (0..3).filter_map(|i| desc.close_rect(i, 0.0)).collect();
        assert_eq!(close_rects.len(), 3);

        // 校验所有含载荷图元的索引均不越界且无重复覆盖（每个含载荷图元独占自己的载荷槽）。
        let mut seen_payload_indices = std::collections::HashSet::new();
        let mut close_curve_count = 0usize;
        let mut glyph_count = 0usize;
        for prim in &out.primitives {
            if WidgetOutput::primitive_uses_payload(prim) {
                let idx = prim.extra_payload_idx as usize;
                assert!(
                    idx < out.payloads.len(),
                    "payload index {idx} out of bounds ({})",
                    out.payloads.len()
                );
                assert!(
                    seen_payload_indices.insert(idx),
                    "duplicate extra_payload_idx {idx} detected across tabs"
                );
                if prim.prim_type() == PrimType::Curve {
                    let center = Vec2::new(
                        prim.local_pos[0] + prim.size[0] * 0.5,
                        prim.local_pos[1] + prim.size[1] * 0.5,
                    );
                    if close_rects.iter().any(|r| r.contains_point(center)) {
                        close_curve_count += 1;
                        let payload = &out.payloads[idx];
                        let dx = (payload.p2[0] - payload.p0[0]).abs();
                        let dy = (payload.p2[1] - payload.p0[1]).abs();
                        assert!(
                            (8.0..=9.0).contains(&dx) && (8.0..=9.0).contains(&dy),
                            "close curve payload {idx} collapsed or out of range: dx={dx}, dy={dy}"
                        );
                    }
                } else if matches!(prim.prim_type(), PrimType::Glyph | PrimType::GlyphColor) {
                    glyph_count += 1;
                }
            }
        }
        // 3 个标签页各含 2 条关闭叉号斜线（共 6 条）、多标签字形，以及 1 个内置图标 + 1 个外部纹理图标指令。
        assert_eq!(
            close_curve_count, 6,
            "expected 6 close curves across 3 tabs"
        );
        assert!(
            glyph_count >= 3,
            "expected title glyphs across 3 tabs, got {glyph_count}"
        );
        assert!(
            out.icons
                .iter()
                .any(|c| c.source == IconSource::fluent(FluentIcon::Folder)),
            "expected FluentIcon::Folder draw command"
        );
        assert!(
            out.icons
                .iter()
                .any(|c| c.source == IconSource::external_texture(52)),
            "expected external texture 52 draw command"
        );

        // 校验子热区注册：3 个标签主体 + 3 个关闭按钮（更高 z 序）+ 1 个新建按钮。
        let item_hit_0 = out
            .sub_hits
            .iter()
            .find(|h| h.node == tab_item_node(tabs_key, 0))
            .expect("tab 0 sub_hit");
        let close_hit_0 = out
            .sub_hits
            .iter()
            .find(|h| h.node == tab_close_node(tabs_key, 0))
            .expect("tab 0 close sub_hit");
        assert!(
            close_hit_0.z > item_hit_0.z,
            "close button z ({}) must be above tab item z ({})",
            close_hit_0.z,
            item_hit_0.z
        );
        assert!(
            out.sub_hits
                .iter()
                .any(|h| h.node == tab_add_node(tabs_key)),
            "add button sub_hit must be registered"
        );
    }

    #[test]
    fn fluent_shell_tab_metrics_match_win11_scale() {
        assert!((TAB_STRIP_HEIGHT - 48.0).abs() < f32::EPSILON);
        assert!((36.0..=38.0).contains(&TAB_SHELL_ITEM_HEIGHT));
        assert!((TAB_CLOSE - 12.0).abs() < f32::EPSILON);

        let desc = shell_desc(600.0, 2);
        let tab0 = desc.tab_rect(0, 0.0);
        assert!((tab0.origin.y - TAB_SHELL_TOP_INSET).abs() < f32::EPSILON);
        assert!((tab0.size.y - TAB_SHELL_ITEM_HEIGHT).abs() < f32::EPSILON);
    }

    #[test]
    fn tab_drag_out_emits_tear_off_with_dpi_conversion_and_reorders_inside() {
        let desc = TabsDesc::new(
            Rect::new(0.0, 0.0, 480.0, 40.0),
            &["Tab A", "Tab B", "Tab C"],
        );
        let mut state = TabsState::new(0);

        // 1) 在标签栏内部水平拖拽重排：Tab A -> index 1
        let tab0_center = desc.tab_rect(0, 0.0).center();
        let press_ev = desc.handle_pointer_press(&mut state, tab0_center);
        assert!(matches!(
            press_ev,
            Some(TabViewEvent::Selected { index: 0, .. })
        ));
        let tab1_center = desc.tab_rect(1, 0.0).center();
        let reorder_ev = desc.handle_pointer_move(
            &mut state,
            tab1_center,
            Some(Rect::new(0.0, 0.0, 800.0, 600.0)),
        );
        assert!(matches!(
            reorder_ev,
            Some(TabViewEvent::Reordered {
                from_index: 0,
                to_index: 1,
                ..
            })
        ));
        // 回到标签栏内释放不应触发撕裂。
        let drop_inside =
            desc.handle_pointer_release(&mut state, tab1_center, (100, 50), Some((1200, 900)), 1.5);
        assert!(drop_inside.is_none());

        // 2) 拖出 36dp 脱离阈值瞬间即时触发 TearOffThresholdCrossed；释放时仍保留 TearOffRequested 兼容。
        let press_ev2 = desc.handle_pointer_press(&mut state, tab0_center);
        assert!(press_ev2.is_some());
        let outside_pos = Vec2::new(220.0, 120.0);
        let move_out = desc.handle_pointer_move(
            &mut state,
            outside_pos,
            Some(Rect::new(0.0, 0.0, 800.0, 600.0)),
        );
        assert_eq!(
            move_out,
            Some(TabViewEvent::TearOffThresholdCrossed {
                id: desc.items[0].id,
                index: 0,
                pos_logical: outside_pos,
            })
        );
        assert!(state.dragging.is_some_and(|d| d.detached));

        let tear_ev =
            desc.handle_pointer_release(&mut state, outside_pos, (100, 50), Some((1200, 900)), 1.5);
        assert_eq!(
            tear_ev,
            Some(TabViewEvent::TearOffRequested {
                id: desc.items[0].id,
                index: 0,
                screen_pos: [100 + 330, 50 + 180],
            })
        );
        assert!(state.dragging.is_none());
    }

    #[test]
    fn split_add_dropdown_reserves_width_emits_constant_primitives_and_dispatches_event() {
        let desc = shell_desc(640.0, 2).with_add_dropdown(true);
        let base_desc = shell_desc(640.0, 2);
        let divider_span = TAB_ADD_SPLIT_DIVIDER_GAP * 2.0 + TAB_ADD_SPLIT_DIVIDER_W;
        assert_eq!(
            base_desc.strip_width() - desc.strip_width(),
            divider_span + TAB_ADD_DROPDOWN_WIDTH
        );
        let add_r = desc.add_rect().expect("add rect");
        let drop_r = desc.add_dropdown_rect().expect("dropdown rect");
        assert_eq!(drop_r.origin.x, add_r.max().x + divider_span);
        assert_eq!(drop_r.size.x, TAB_ADD_DROPDOWN_WIDTH);
        assert_eq!(drop_r.size.y, add_r.size.y);

        let mut state = TabsState::new(0);
        assert_eq!(
            desc.handle_left_click(&mut state, drop_r.center()),
            Some(TabViewEvent::AddDropdownClicked { anchor: drop_r })
        );

        let tokens = TabsTokens::shell_chrome();
        let mut counts = Vec::new();
        for phase in [
            PointerPhase::Idle,
            PointerPhase::Hovered,
            PointerPhase::Pressed,
        ] {
            for focused in [false, true] {
                for disabled in [false, true] {
                    let ctrl = ControlState {
                        phase,
                        focused,
                        focus_visible: focused,
                        disabled,
                        selected: false,
                    };
                    let out =
                        emit_tabs_add_dropdown(tab_add_dropdown_node(42), &desc, 0.0, ctrl, tokens);
                    counts.push(out.primitives.len());
                }
            }
        }
        assert!(counts.windows(2).all(|w| w[0] == w[1]), "{counts:?}");
    }

    #[test]
    fn tab_item_opacity_and_icon_badge_propagate() {
        let tab = TabItem::new(1, "Work")
            .with_icon(FluentIcon::Folder)
            .with_opacity(0.5)
            .with_icon_badge(Some((FluentIcon::Lock, Some(Token::ACCENT))));
        assert!((tab.opacity - 0.5).abs() < 0.001);

        let desc =
            TabsDesc::new(Rect::new(0.0, 0.0, 400.0, TAB_STRIP_HEIGHT), &[]).with_items(vec![tab]);
        let state = TabsState::default();
        let label = [GlyphQuad {
            rect: Rect::new(40.0, 12.0, 10.0, 12.0),
            uv: [0.0, 0.0, 1.0, 1.0],
            layer: 0,
            msdf: false,
            color: false,
            phase: 0,
        }];
        let out = emit_tab(
            &desc,
            &state,
            0,
            ControlState::default(),
            &label,
            TabsTokens::standard(),
        );
        assert_eq!(out.icons.len(), 2);
        assert!((out.icons[0].options.opacity - 0.5).abs() < 0.001);
        assert!((out.icons[1].options.opacity - 1.0).abs() < 0.001);
        assert!(out.icons[1].rect.min().x >= out.icons[0].rect.min().x);
        assert!(out.icons[1].rect.max().x <= out.icons[0].rect.max().x);

        let glyph = out
            .primitives
            .iter()
            .find(|p| p.prim_type() == PrimType::Glyph)
            .expect("tab glyph");
        assert!((glyph.opacity() - 0.5).abs() < 0.02);
    }

    #[test]
    fn tab_item_border_highlight_propagates_in_standard_and_shell_styles() {
        let tab = TabItem::new(7, "Pinned").with_border_highlight(Some(Token::PRIMARY));
        let plain_tab = TabItem::new(8, "Plain");
        assert_eq!(tab.border_highlight, Some(Token::PRIMARY));

        let std_desc = TabsDesc::new(Rect::new(0.0, 0.0, 400.0, TAB_STRIP_HEIGHT), &[])
            .with_items(vec![tab.clone(), plain_tab.clone()]);
        let state = TabsState::default();
        let std_rect = std_desc.tab_rect(0, state.scroll_x);
        let std_out = emit_tab(
            &std_desc,
            &state,
            0,
            ControlState::default(),
            &[],
            TabsTokens::standard(),
        );
        let std_plain = emit_tab(
            &std_desc,
            &state,
            1,
            ControlState::default(),
            &[],
            TabsTokens::standard(),
        );
        // 底板不向内描边，高亮以纯外扩 PrimType::Stroke 绘制于标签外侧且图元数恒定。
        assert_eq!(std_out.primitives[0].border_width, 0);
        assert_eq!(std_out.primitives.len(), std_plain.primitives.len());
        let std_outline = std_out
            .primitives
            .iter()
            .find(|p| p.prim_type() == PrimType::Stroke)
            .expect("standard tab highlight outset outline");
        assert_eq!(
            std_outline.border_token_or_tex,
            u32::from(Token::PRIMARY.raw())
        );
        assert_eq!(std_outline.border_width, unbound_math::f16::f32_to_f16(1.5));
        assert!((std_outline.opacity() - 1.0).abs() < 0.01);
        assert!((std_outline.local_pos[0] - (std_rect.origin.x - 1.5)).abs() < 1e-3);
        assert!((std_outline.local_pos[1] - (std_rect.origin.y - 1.5)).abs() < 1e-3);
        assert!((std_outline.size[0] - (std_rect.size.x + 3.0)).abs() < 1e-3);
        assert!((std_outline.size[1] - (std_rect.size.y + 3.0)).abs() < 1e-3);
        assert_eq!(
            std_outline.corner_radii,
            unbound_math::f16::pack_radii([TAB_STANDARD_CORNER_RADIUS + 1.5; 4])
        );
        let std_plain_outline = std_plain
            .primitives
            .iter()
            .find(|p| p.prim_type() == PrimType::Stroke)
            .expect("plain standard tab keeps constant stroke slot");
        assert_eq!(std_plain_outline.opacity(), 0.0);

        let shell_desc = TabsDesc::new(Rect::new(0.0, 0.0, 400.0, TAB_STRIP_HEIGHT), &[])
            .with_style(TabViewStyle::ShellChrome)
            .with_items(vec![tab, plain_tab]);
        let shell_rect = shell_desc.tab_rect(0, state.scroll_x);
        let shell_out = emit_tab(
            &shell_desc,
            &state,
            0,
            ControlState::default(),
            &[],
            TabsTokens::standard(),
        );
        assert_eq!(shell_out.primitives[0].border_width, 0);
        let shell_outline = shell_out
            .primitives
            .iter()
            .find(|p| p.prim_type() == PrimType::Stroke)
            .expect("shell chrome tab highlight outset outline");
        assert_eq!(
            shell_outline.border_token_or_tex,
            u32::from(Token::PRIMARY.raw())
        );
        assert_eq!(
            shell_outline.border_width,
            unbound_math::f16::f32_to_f16(1.5)
        );
        assert!((shell_outline.opacity() - 1.0).abs() < 0.01);
        assert!((shell_outline.local_pos[0] - (shell_rect.origin.x - 1.5)).abs() < 1e-3);
        assert!((shell_outline.local_pos[1] - (shell_rect.origin.y - 1.5)).abs() < 1e-3);
        assert!((shell_outline.size[0] - (shell_rect.size.x + 3.0)).abs() < 1e-3);
        assert!((shell_outline.size[1] - (shell_rect.size.y + 3.0)).abs() < 1e-3);
        assert_eq!(
            shell_outline.corner_radii,
            unbound_math::f16::pack_radii([
                TAB_SHELL_CORNER_RADIUS + 1.5,
                TAB_SHELL_CORNER_RADIUS + 1.5,
                0.0,
                0.0,
            ])
        );
    }

    #[test]
    fn shell_chrome_empty_right_space_passes_hit_through_to_title_bar_drag() {
        use crate::ergonomics::TextCtx;
        use crate::title_bar::TITLE_BAR_DRAG_ID;

        let mut engine = unbound_text::TextEngine::new();
        let mut cache = unbound_text::GlyphCache::new();
        let mut text_ctx = TextCtx {
            engine: &mut engine,
            cache: &mut cache,
            atlas_clock: 1,
            raster_scale: 1.0,
            caret_blink_visible: true,
        };
        let tabs_key = 9001u64;
        let title_bar_rect = Rect::new(0.0, 0.0, 960.0, TAB_STRIP_HEIGHT);
        let collect_regions = |out: &WidgetOutput| -> Vec<HitRegion> {
            let mut regions = vec![HitRegion::new(
                TITLE_BAR_DRAG_ID,
                unbound_input::HitLayer::Canvas,
                0,
                title_bar_rect,
            )];
            if let Some(hit) = out.hit.clone() {
                regions.push(hit);
            }
            regions.extend(out.sub_hits.iter().cloned());
            regions
        };

        // 1) ShellChrome 含 `+ | v` 组合按钮：兜底热区止于 `v` 右缘，右侧空白透传给 TITLE_BAR_DRAG_ID。
        let desc_split = TabsDesc::new(Rect::new(40.0, 0.0, 720.0, TAB_STRIP_HEIGHT), &[])
            .with_items(vec![TabItem::new(1, "Alpha"), TabItem::new(2, "Beta")])
            .with_addable(true)
            .with_add_dropdown(true)
            .with_style(TabViewStyle::ShellChrome)
            .with_width_mode(TabWidthMode::adaptive_default());
        let state = TabsState::new(0);
        let out_split = emit_tabs_with_split_add_control_states(
            tabs_key,
            &desc_split,
            &state,
            &mut text_ctx,
            |_| ControlState::default(),
            |_| ControlState::default(),
            ControlState::default(),
            ControlState::default(),
        );
        let add_r = desc_split.add_rect().expect("add button rect");
        let drop_r = desc_split.add_dropdown_rect().expect("dropdown rect");
        let fallback_hit = out_split
            .hit
            .as_ref()
            .expect("ShellChrome with content must emit contracted fallback hit");
        assert!((fallback_hit.bounds.origin.x - desc_split.rect.origin.x).abs() < 1e-4);
        assert!((fallback_hit.bounds.max().x - drop_r.max().x).abs() < 1e-4);
        assert!(fallback_hit.bounds.max().x < desc_split.rect.max().x);

        let regions_split = collect_regions(&out_split);
        let tab0_center = desc_split.label_rect(0, 0.0).center();
        assert_eq!(
            unbound_input::pick(&regions_split, tab0_center).map(|h| h.node),
            Some(tab_item_node(tabs_key, 0))
        );
        assert_eq!(
            unbound_input::pick(&regions_split, add_r.center()).map(|h| h.node),
            Some(tab_add_node(tabs_key))
        );
        assert_eq!(
            unbound_input::pick(&regions_split, drop_r.center()).map(|h| h.node),
            Some(tab_add_dropdown_node(tabs_key))
        );
        let gap_x = (desc_split.tab_rect(1, 0.0).max().x + add_r.origin.x) * 0.5;
        assert_eq!(
            unbound_input::pick(&regions_split, Vec2::new(gap_x, TAB_STRIP_HEIGHT * 0.5))
                .map(|h| h.node),
            Some(tabs_key)
        );
        let empty_right = Vec2::new(drop_r.max().x + 24.0, TAB_STRIP_HEIGHT * 0.5);
        assert_eq!(
            unbound_input::pick(&regions_split, empty_right).map(|h| h.node),
            Some(TITLE_BAR_DRAG_ID)
        );

        // 2) ShellChrome 仅 `+` 按钮（无下拉）：兜底热区止于 `+` 右缘，右侧空白透传。
        let desc_add = desc_split.clone().with_add_dropdown(false);
        let out_add = emit_tabs_with_split_add_control_states(
            tabs_key,
            &desc_add,
            &state,
            &mut text_ctx,
            |_| ControlState::default(),
            |_| ControlState::default(),
            ControlState::default(),
            ControlState::default(),
        );
        let add_only_r = desc_add.add_rect().expect("add-only rect");
        let hit_add = out_add.hit.as_ref().expect("fallback hit");
        assert!((hit_add.bounds.max().x - add_only_r.max().x).abs() < 1e-4);
        let regions_add = collect_regions(&out_add);
        assert_eq!(
            unbound_input::pick(
                &regions_add,
                Vec2::new(add_only_r.max().x + 12.0, TAB_STRIP_HEIGHT * 0.5),
            )
            .map(|h| h.node),
            Some(TITLE_BAR_DRAG_ID)
        );

        // 3) ShellChrome 无 `+` 按钮：兜底热区止于最后一个标签右缘，右侧空白透传。
        let desc_no_add = desc_add.clone().with_addable(false);
        let out_no_add = emit_tabs_with_split_add_control_states(
            tabs_key,
            &desc_no_add,
            &state,
            &mut text_ctx,
            |_| ControlState::default(),
            |_| ControlState::default(),
            ControlState::default(),
            ControlState::default(),
        );
        let last_tab_r = desc_no_add.tab_rect(1, 0.0);
        let hit_no_add = out_no_add.hit.as_ref().expect("fallback hit");
        assert!((hit_no_add.bounds.max().x - last_tab_r.max().x).abs() < 1e-4);
        let regions_no_add = collect_regions(&out_no_add);
        assert_eq!(
            unbound_input::pick(
                &regions_no_add,
                Vec2::new(last_tab_r.max().x + 12.0, TAB_STRIP_HEIGHT * 0.5),
            )
            .map(|h| h.node),
            Some(TITLE_BAR_DRAG_ID)
        );

        // 4) ShellChrome 0 标签且无 `+` 按钮：不发射兜底热区，整条区域透传给 TITLE_BAR_DRAG_ID。
        let desc_empty = TabsDesc::new(Rect::new(40.0, 0.0, 720.0, TAB_STRIP_HEIGHT), &[])
            .with_addable(false)
            .with_style(TabViewStyle::ShellChrome);
        let out_empty = emit_tabs_with_split_add_control_states(
            tabs_key,
            &desc_empty,
            &TabsState::default(),
            &mut text_ctx,
            |_| ControlState::default(),
            |_| ControlState::default(),
            ControlState::default(),
            ControlState::default(),
        );
        assert!(out_empty.hit.is_none());
        let regions_empty = collect_regions(&out_empty);
        assert_eq!(
            unbound_input::pick(&regions_empty, Vec2::new(100.0, TAB_STRIP_HEIGHT * 0.5))
                .map(|h| h.node),
            Some(TITLE_BAR_DRAG_ID)
        );
    }

    #[test]
    fn standard_style_keeps_full_width_fallback_hit_region() {
        use crate::ergonomics::TextCtx;
        use crate::title_bar::TITLE_BAR_DRAG_ID;

        let mut engine = unbound_text::TextEngine::new();
        let mut cache = unbound_text::GlyphCache::new();
        let mut text_ctx = TextCtx {
            engine: &mut engine,
            cache: &mut cache,
            atlas_clock: 1,
            raster_scale: 1.0,
            caret_blink_visible: true,
        };
        let tabs_key = 9002u64;
        let desc = TabsDesc::new(
            Rect::new(0.0, 0.0, 720.0, TAB_STRIP_HEIGHT),
            &["One", "Two"],
        )
        .with_addable(false)
        .with_style(TabViewStyle::Standard);
        let state = TabsState::new(0);
        let out = emit_tabs_with_split_add_control_states(
            tabs_key,
            &desc,
            &state,
            &mut text_ctx,
            |_| ControlState::default(),
            |_| ControlState::default(),
            ControlState::default(),
            ControlState::default(),
        );
        let hit = out.hit.as_ref().expect("Standard mode fallback hit");
        assert_eq!(hit.bounds, desc.rect);

        let mut regions = vec![HitRegion::new(
            TITLE_BAR_DRAG_ID,
            unbound_input::HitLayer::Canvas,
            0,
            desc.rect,
        )];
        regions.push(hit.clone());
        regions.extend(out.sub_hits.iter().cloned());
        let right_empty = Vec2::new(680.0, TAB_STRIP_HEIGHT * 0.5);
        assert_eq!(
            unbound_input::pick(&regions, right_empty).map(|h| h.node),
            Some(tabs_key)
        );
    }

    #[test]
    fn tabs_strip_and_tab_emit_tablist_and_position_in_set() {
        let desc = TabsDesc::new(Rect::new(0.0, 0.0, 320.0, 36.0), &["First", "Second"]);
        let state = TabsState::new(1);
        let strip = emit_tabs_strip(&desc, &state, TabsTokens::standard());
        let strip_a11y = strip.a11y.expect("tabs strip a11y");
        assert_eq!(strip_a11y.role, Role::TabList);
        assert_eq!(strip_a11y.size_of_set, Some(2));

        let tab = emit_tab(
            &desc,
            &state,
            1,
            ControlState::default(),
            &[],
            TabsTokens::standard(),
        );
        let tab_a11y = tab.a11y.expect("tab a11y");
        assert_eq!(tab_a11y.role, Role::Tab);
        assert_eq!(tab_a11y.pos_in_set, Some(2));
        assert_eq!(tab_a11y.size_of_set, Some(2));
        assert!(tab_a11y.selected);
    }

    #[test]
    fn tab_drag_emits_tear_off_threshold_crossed_immediately_at_36dp_and_keeps_release_compat() {
        let desc = TabsDesc::new(
            Rect::new(0.0, 0.0, 480.0, 40.0),
            &["Tab A", "Tab B", "Tab C"],
        );
        let mut state = TabsState::new(0);
        let win_bounds = Some(Rect::new(0.0, 0.0, 800.0, 600.0));

        let tab1_center = desc.tab_rect(1, 0.0).center();
        assert!(matches!(
            desc.handle_pointer_press(&mut state, tab1_center),
            Some(TabViewEvent::Selected { index: 1, .. })
        ));

        // 恰好停留在 36dp 阈值边界上（40 + 36 = 76）：不触发脱离事件。
        let at_edge = Vec2::new(tab1_center.x, desc.rect.max().y + TAB_TEAR_OFF_THRESHOLD);
        assert_eq!(
            desc.handle_pointer_move(&mut state, at_edge, win_bounds),
            None
        );
        assert!(state.dragging.is_some_and(|d| !d.detached));

        // 越过 36dp 脱离阈值（40 + 36.5 = 76.5）：瞬间即时发射 TearOffThresholdCrossed。
        let crossed = Vec2::new(
            tab1_center.x,
            desc.rect.max().y + TAB_TEAR_OFF_THRESHOLD + 0.5,
        );
        assert_eq!(
            desc.handle_pointer_move(&mut state, crossed, win_bounds),
            Some(TabViewEvent::TearOffThresholdCrossed {
                id: desc.items[1].id,
                index: 1,
                pos_logical: crossed,
            })
        );
        assert!(state.dragging.is_some_and(|d| d.detached));

        // 持续在阈值外移动不得重复刷屏发射 TearOffThresholdCrossed。
        let further = Vec2::new(tab1_center.x + 12.0, crossed.y + 24.0);
        assert_eq!(
            desc.handle_pointer_move(&mut state, further, win_bounds),
            None
        );

        // 拖回阈值内后再次越过阈值，应再次触发 TearOffThresholdCrossed。
        assert_eq!(
            desc.handle_pointer_move(&mut state, tab1_center, win_bounds),
            None
        );
        assert!(state.dragging.is_some_and(|d| !d.detached));
        assert_eq!(
            desc.handle_pointer_move(&mut state, crossed, win_bounds),
            Some(TabViewEvent::TearOffThresholdCrossed {
                id: desc.items[1].id,
                index: 1,
                pos_logical: crossed,
            })
        );

        // 松手时仍保持 TearOffRequested 兼容事件。
        assert_eq!(
            desc.handle_pointer_release(&mut state, crossed, (0, 0), Some((800, 600)), 1.0),
            Some(TabViewEvent::TearOffRequested {
                id: desc.items[1].id,
                index: 1,
                screen_pos: [crossed.x.round() as i32, crossed.y.round() as i32],
            })
        );
    }

    #[test]
    fn tabs_infer_transition_derives_horizontal_direction() {
        let desc = TabsDesc::new(
            Rect::new(0.0, 0.0, 480.0, TAB_STRIP_HEIGHT),
            &["Alpha", "Beta", "Gamma"],
        );
        assert_eq!(
            desc.infer_transition(None, 0),
            crate::frame::NavigationTransitionInfo::Entrance
        );
        assert_eq!(
            desc.infer_transition(Some(1), 1),
            crate::frame::NavigationTransitionInfo::Suppress
        );
        assert_eq!(
            desc.infer_transition(Some(0), 2),
            crate::frame::NavigationTransitionInfo::SlideFromRight
        );
        assert_eq!(
            desc.infer_transition(Some(2), 1),
            crate::frame::NavigationTransitionInfo::SlideFromLeft
        );
        assert_eq!(
            desc.infer_transition_by_id(Some(1), 3),
            crate::frame::NavigationTransitionInfo::SlideFromRight
        );
        assert_eq!(
            desc.infer_transition_by_id(Some(3), 1),
            crate::frame::NavigationTransitionInfo::SlideFromLeft
        );
        assert_eq!(
            desc.infer_transition_by_id(None, 1),
            crate::frame::NavigationTransitionInfo::Entrance
        );
    }

    #[test]
    fn tabs_state_respects_motion_policy_speed_and_reduced_motion() {
        let desc = TabsDesc::new(
            Rect::new(0.0, 0.0, 480.0, TAB_STRIP_HEIGHT),
            &["First", "Second", "Third"],
        );
        let mut normal = TabsState::new(0);
        normal.sync(&desc);
        normal.activate(&desc, 2);
        normal.sync(&desc);

        let mut fast = TabsState::new(0);
        fast.sync(&desc);
        fast.activate(&desc, 2);
        fast.sync(&desc);

        assert!(normal.advance_with_policy(0.016, unbound_anim::MotionPolicy::normal()));
        let _ = fast.advance_with_policy(0.016, unbound_anim::MotionPolicy::new(false, 2.0));
        assert!(
            fast.indicator_x.value > normal.indicator_x.value,
            "2x speed_scale must advance indicator further in the same dt"
        );

        let mut reduced = TabsState::new(0);
        reduced.sync(&desc);
        reduced.activate(&desc, 2);
        reduced.sync(&desc);
        assert!(reduced.is_animating());
        assert!(!reduced.advance_with_policy(0.001, unbound_anim::MotionPolicy::reduced()));
        assert!(!reduced.is_animating());
        assert_eq!(reduced.indicator_x.value, reduced.indicator_target(&desc).0);
    }

    #[test]
    fn tabs_desc_stable_id_anchor_node_and_clipped_rect_queries() {
        // 标准水平标签栏：稳定 ID 锚点键兼容既有按索引派生键，重排后自动跟随新位置。
        let std_desc = TabsDesc::new(Rect::new(10.0, 20.0, 300.0, 36.0), &[])
            .with_tab_width(140.0)
            .with_items(vec![
                TabItem::new(101, "Alpha"),
                TabItem::new(202, "Beta"),
                TabItem::new(303, "Gamma"),
            ]);
        let tabs_key = 0xCAFE_BABEu64;
        assert_eq!(std_desc.tab_index_by_id(202), Some(1));
        assert_eq!(std_desc.tab_index_by_id(999), None);
        assert_eq!(
            std_desc.tab_anchor_node(tabs_key, 202),
            Some(tab_item_node(tabs_key, 1))
        );
        assert_eq!(std_desc.tab_anchor_node(tabs_key, 999), None);

        // 第三个标签起始 X = 10 + 280 = 290，总宽 140 在 310 右边界处裁剪为 20px 可见宽度。
        let gamma_clipped = std_desc
            .tab_anchor_rect(303, 0.0)
            .expect("partially visible tab");
        assert!((gamma_clipped.origin.x - 290.0).abs() < 1e-4);
        assert!((gamma_clipped.size.x - 20.0).abs() < 1e-4);
        assert!((gamma_clipped.origin.y - 20.0).abs() < 1e-4);
        assert!((gamma_clipped.size.y - 36.0).abs() < 1e-4);

        // 向右滚动 160px 后，首个标签完全滚出可视区返回 None。
        assert_eq!(std_desc.tab_anchor_rect(101, 160.0), None);

        // 重排后稳定 ID 锚点键与矩形随之更新到新索引。
        let reordered = TabsDesc::new(Rect::new(10.0, 20.0, 300.0, 36.0), &[])
            .with_tab_width(140.0)
            .with_items(vec![
                TabItem::new(303, "Gamma"),
                TabItem::new(101, "Alpha"),
                TabItem::new(202, "Beta"),
            ]);
        assert_eq!(
            reordered.tab_anchor_node(tabs_key, 303),
            Some(tab_item_node(tabs_key, 0))
        );
        assert_eq!(
            reordered.tab_anchor_rect(303, 0.0),
            Some(Rect::new(10.0, 20.0, 140.0, 36.0))
        );

        // ShellChrome 融合态：计入左侧外凹留白、顶部留白与末尾新建按钮宽度裁剪。
        let shell_desc = TabsDesc::new(Rect::new(0.0, 0.0, 260.0, TAB_STRIP_HEIGHT), &[])
            .with_style(TabViewStyle::ShellChrome)
            .with_addable(true)
            .with_tab_width(120.0)
            .with_items(vec![
                TabItem::new(11, "One"),
                TabItem::new(22, "Two"),
                TabItem::new(33, "Three"),
            ]);
        assert_eq!(
            shell_desc.tab_anchor_node(tabs_key, 11),
            Some(tab_item_node(tabs_key, 0))
        );
        let one_rect = shell_desc
            .tab_anchor_rect(11, 0.0)
            .expect("first shell tab");
        assert!((one_rect.origin.x - TAB_SHELL_LEFT_INSET).abs() < 1e-4);
        assert!((one_rect.origin.y - TAB_SHELL_TOP_INSET).abs() < 1e-4);
        assert!((one_rect.size.y - TAB_SHELL_ITEM_HEIGHT).abs() < 1e-4);
        // strip_width = 260 - 8 - (4 + 32) = 216; 第三标签起点 8 + 240 = 248 已超出可视区右沿 224。
        assert_eq!(shell_desc.tab_anchor_rect(33, 0.0), None);
    }

    #[test]
    fn shell_chrome_detached_mode_closes_bottom_line_and_removes_concave_flares() {
        let attached_desc = shell_desc(600.0, 3);
        assert!(
            !attached_desc.shell_detached_chrome,
            "ShellChrome must default to attached mode for backward compatibility"
        );
        let detached_desc = attached_desc.clone().with_shell_detached_chrome(true);
        let state = TabsState::new(1);

        // 1) 默认隐藏底线时，attached 与 detached 均保持 3 图元槽位且双线段 opacity 归零；
        //    显式启用 shell_bottom_divider(true) 后 detached 完整闭合 1px 底线。
        assert!(!attached_desc.shell_bottom_divider);
        assert!(!detached_desc.shell_bottom_divider);
        let attached_strip = emit_tabs_strip(&attached_desc, &state, TabsTokens::shell_chrome());
        let detached_strip =
            emit_tabs_strip(&detached_desc, &state, TabsTokens::for_desc(&detached_desc));
        assert_eq!(attached_strip.primitives.len(), 3);
        assert_eq!(detached_strip.primitives.len(), 3);
        assert_eq!(attached_strip.primitives[1].opacity(), 0.0);
        assert_eq!(attached_strip.primitives[2].opacity(), 0.0);
        assert_eq!(
            detached_strip.primitives[0].fill_token_or_uv,
            u32::from(Token::NONE.raw())
        );
        assert_eq!(detached_strip.primitives[1].opacity(), 0.0);
        assert_eq!(detached_strip.primitives[2].opacity(), 0.0);

        let divided_detached = detached_desc.clone().with_shell_bottom_divider(true);
        let divided_detached_strip = emit_tabs_strip(
            &divided_detached,
            &state,
            TabsTokens::for_desc(&divided_detached),
        );
        assert_eq!(divided_detached_strip.primitives.len(), 3);
        let closed_line = divided_detached_strip.primitives[1];
        assert_eq!(closed_line.prim_type(), PrimType::Line);
        assert_eq!(closed_line.local_pos[0], divided_detached.rect.origin.x);
        assert_eq!(closed_line.local_pos[1], divided_detached.rect.max().y - 1.0);
        assert_eq!(closed_line.size[0], divided_detached.rect.size.x);
        assert_eq!(closed_line.size[1], 1.0);
        assert_eq!(closed_line.opacity(), 1.0);
        assert_eq!(divided_detached_strip.primitives[2].size[0], 0.0);
        assert_eq!(divided_detached_strip.primitives[2].opacity(), 0.0);

        // 2) 选中标签四角圆角独立浮起于底边分隔线之上，左右外凹圆角图元保留槽位但透明度与填充归零。
        let attached_tab = emit_tab(
            &attached_desc,
            &state,
            1,
            ControlState::default(),
            &[],
            TabsTokens::shell_chrome(),
        );
        let detached_tab = emit_tab(
            &detached_desc,
            &state,
            1,
            ControlState::default(),
            &[],
            TabsTokens::for_desc(&detached_desc),
        );
        assert_eq!(attached_tab.primitives.len(), detached_tab.primitives.len());
        let tab_rect = detached_desc.tab_rect(1, 0.0);
        assert!(
            tab_rect.max().y <= detached_desc.rect.max().y - 1.0,
            "detached tab card must float above the closed 1px bottom divider"
        );
        assert_eq!(
            detached_tab.primitives[0].radii(),
            [TAB_SHELL_CORNER_RADIUS; 4]
        );
        assert_eq!(
            detached_tab.primitives[0].fill_token_or_uv,
            u32::from(Token::SURFACE_RAISED.raw())
        );
        assert_eq!(
            detached_tab.primitives[5].prim_type(),
            PrimType::ConcaveCorner
        );
        assert_eq!(
            detached_tab.primitives[6].prim_type(),
            PrimType::ConcaveCorner
        );
        assert_eq!(detached_tab.primitives[5].opacity(), 0.0);
        assert_eq!(detached_tab.primitives[6].opacity(), 0.0);
        assert_eq!(
            detached_tab.primitives[5].fill_token_or_uv,
            u32::from(Token::NONE.raw())
        );
        assert_eq!(
            detached_tab.primitives[6].fill_token_or_uv,
            u32::from(Token::NONE.raw())
        );

        // 3) 即使调用方直接传入 TabsTokens::shell_chrome()，无横带模式也会自动避开 CHROME_SURFACE 并落位 SURFACE_RAISED。
        let fallback_tab = emit_tab(
            &detached_desc,
            &state,
            1,
            ControlState::default(),
            &[],
            TabsTokens::shell_chrome(),
        );
        assert_eq!(
            fallback_tab.primitives[0].fill_token_or_uv,
            u32::from(Token::SURFACE_RAISED.raw())
        );
    }

    #[test]
    fn shell_chrome_detached_mode_keeps_24_state_stable_shape_and_hit_interactions() {
        let desc = shell_desc(600.0, 3).with_shell_detached_chrome(true);
        let tokens = TabsTokens::for_desc(&desc);

        // 24 态（3 PointerPhase × 2 focused × 2 disabled × 2 active/inactive）图元数恒定。
        let mut counts = Vec::with_capacity(24);
        for active_idx in [0usize, 1usize] {
            let state = TabsState::new(active_idx);
            for phase in [
                PointerPhase::Idle,
                PointerPhase::Hovered,
                PointerPhase::Pressed,
            ] {
                for focused in [false, true] {
                    for disabled in [false, true] {
                        let ctrl = ControlState {
                            phase,
                            focused,
                            focus_visible: focused,
                            disabled,
                            selected: active_idx == 0,
                        };
                        let out = emit_tab(&desc, &state, 0, ctrl, &[], tokens);
                        counts.push(out.primitives.len());
                    }
                }
            }
        }
        assert_eq!(counts.len(), 24);
        assert!(counts.windows(2).all(|w| w[0] == w[1]), "{counts:?}");

        // 命中交互：关闭按钮独立命中、标签点击切换选中、+ 按钮点击触发 AddClicked。
        let mut state = TabsState::new(0);
        let close_rect = desc.close_rect(1, 0.0).expect("detached tab 1 close rect");
        assert_eq!(
            desc.handle_left_click(&mut state, close_rect.center()),
            Some(TabViewEvent::CloseRequested { id: 2, index: 1 })
        );
        assert_eq!(state.active, 0);

        let label_center = desc.label_rect(1, 0.0).center();
        assert_eq!(
            desc.handle_left_click(&mut state, label_center),
            Some(TabViewEvent::Selected { id: 2, index: 1 })
        );
        assert_eq!(state.active, 1);

        let add_rect = desc.add_rect().expect("detached add rect");
        assert!(
            add_rect.max().y <= desc.rect.max().y - 1.0,
            "detached add button must align above the closed 1px bottom divider"
        );
        assert_eq!(
            desc.handle_left_click(&mut state, add_rect.center()),
            Some(TabViewEvent::AddClicked)
        );

        // 高层组合发射函数自动解析 detached 配色并维持收缩后的兜底热区。
        let mut engine = unbound_text::TextEngine::new();
        let mut cache = unbound_text::GlyphCache::new();
        let mut text_ctx = crate::ergonomics::TextCtx {
            engine: &mut engine,
            cache: &mut cache,
            atlas_clock: 1,
            raster_scale: 1.0,
            caret_blink_visible: true,
        };
        let full = emit_tabs_with_control_states(
            77,
            &desc,
            &state,
            &mut text_ctx,
            |_| ControlState::default(),
            |_| ControlState::default(),
            ControlState::default(),
        );
        let fallback_hit = full
            .hit
            .expect("detached ShellChrome must keep contracted fallback hit");
        assert!(
            (fallback_hit.bounds.max().x - add_rect.max().x).abs() < 1e-3,
            "detached fallback hit right edge must stop at add button right edge"
        );
        assert!(
            full.primitives
                .iter()
                .any(|p| p.prim_type() == PrimType::RoundedRect
                    && p.fill_token_or_uv == u32::from(Token::SURFACE_RAISED.raw())),
            "emit_tabs_with_control_states must paint detached active tab with SURFACE_RAISED"
        );
    }

    #[test]
    fn tab_strip_actions_emit_full_4px_radii_breathing_gap_and_dispatch_action_clicked() {
        use crate::ergonomics::TextCtx;

        let mut engine = unbound_text::TextEngine::new();
        let mut cache = unbound_text::GlyphCache::new();
        let mut text_ctx = TextCtx {
            engine: &mut engine,
            cache: &mut cache,
            atlas_clock: 1,
            raster_scale: 1.0,
            caret_blink_visible: true,
        };
        let tabs_key = 7777u64;
        const PANEL_ACTION_ID: u64 = 501;
        const LIST_ACTION_ID: u64 = 502;

        let desc = TabsDesc::new(
            Rect::new(0.0, 0.0, 640.0, TAB_STRIP_HEIGHT),
            &["Home", "Docs"],
        )
        .with_style(TabViewStyle::ShellChrome)
        .with_leading_actions(vec![TabStripAction::fluent_icon_button(
            LIST_ACTION_ID,
            FluentIcon::ChevronDown,
            "Toggle sidebar",
        )])
        .with_trailing_actions(vec![
            TabStripAction::new_tab(),
            TabStripAction::Separator,
            TabStripAction::tab_list_dropdown("New tab options"),
            TabStripAction::fluent_icon_button(
                PANEL_ACTION_ID,
                FluentIcon::PanelLeft,
                "Split view",
            ),
        ]);

        let state = TabsState::new(0);
        let out = emit_tabs_with_action_control_states(
            tabs_key,
            &desc,
            &state,
            &mut text_ctx,
            |_| ControlState::default(),
            |_| ControlState::default(),
            |_| ControlState::default(),
        );

        let add_r = desc.add_rect().expect("add rect");
        let drop_r = desc.add_dropdown_rect().expect("dropdown rect");
        let panel_r = desc
            .action_rect_scrolled(PANEL_ACTION_ID, 0.0)
            .expect("panel action rect");
        let list_r = desc
            .action_rect_scrolled(LIST_ACTION_ID, 0.0)
            .expect("leading action rect");

        // `+ | v` 竖线左右各留 2px 呼吸间隙（合计 5px）。
        assert_eq!(
            drop_r.origin.x - add_r.max().x,
            TAB_ADD_SPLIT_DIVIDER_GAP * 2.0 + TAB_ADD_SPLIT_DIVIDER_W
        );
        assert!(panel_r.origin.x > drop_r.max().x);
        assert!(list_r.max().x < desc.tab_rect(0, 0.0).origin.x);

        // 所有扩展动作均注册确定性子热区且保持全四角 4px 圆角。
        let leading_key = tab_leading_action_node(tabs_key, LIST_ACTION_ID);
        let trailing_key = tab_trailing_action_node(tabs_key, PANEL_ACTION_ID);
        for key in [
            leading_key,
            tab_add_node(tabs_key),
            tab_add_dropdown_node(tabs_key),
            trailing_key,
        ] {
            let hit = out
                .sub_hits
                .iter()
                .find(|h| h.node == key)
                .expect("registered action sub_hit");
            assert_eq!(
                hit.shape,
                Shape::Rounded {
                    radii: [TAB_STRIP_ACTION_RADIUS; 4],
                    corner_n: 2.0,
                }
            );
        }

        // 点击前置与尾随扩展按钮均准确派发 ActionClicked 及锚点矩形。
        let mut click_state = TabsState::new(0);
        assert_eq!(
            desc.handle_left_click(&mut click_state, list_r.center()),
            Some(TabViewEvent::ActionClicked {
                id: LIST_ACTION_ID,
                anchor: list_r,
            })
        );
        assert_eq!(
            desc.handle_left_click(&mut click_state, panel_r.center()),
            Some(TabViewEvent::ActionClicked {
                id: PANEL_ACTION_ID,
                anchor: panel_r,
            })
        );
    }

    #[test]
    fn shell_chrome_compact_36px_preserves_4px_top_inset_and_48px_zero_regression() {
        let standard_48 = TabsDesc::new(Rect::new(0.0, 0.0, 600.0, 48.0), &["One", "Two"])
            .with_style(TabViewStyle::ShellChrome);
        let tab48 = standard_48.tab_rect(0, 0.0);
        assert!((tab48.origin.x - 8.0).abs() < 1e-4);
        assert!((tab48.origin.y - 10.0).abs() < 1e-4);
        assert!((tab48.size.y - 38.0).abs() < 1e-4);

        let compact_36 = TabsDesc::new(Rect::new(0.0, 0.0, 600.0, 36.0), &["Elements", "Console"])
            .with_style(TabViewStyle::ShellChrome);
        let tab36 = compact_36.tab_rect(0, 0.0);
        assert!((tab36.origin.x - 8.0).abs() < 1e-4);
        assert!((tab36.origin.y - 4.0).abs() < 1e-4);
        assert!((tab36.size.y - 32.0).abs() < 1e-4);
    }

    #[test]
    fn standard_tabs_indicator_z_exceeds_tab_surface_and_close_has_4px_hover_pressed_box() {
        let desc = TabsDesc::new(Rect::new(0.0, 0.0, 480.0, 36.0), &["One", "Two"]);
        let mut state = TabsState::new(0);
        state.snap(&desc);
        let tokens = TabsTokens::standard();

        let strip = emit_tabs_strip(&desc, &state, tokens);
        assert_eq!(strip.primitives.len(), 3);
        let indicator = strip.primitives[2];
        assert_eq!(indicator.fill_token_or_uv, u32::from(tokens.indicator.raw()));

        let active_tab = emit_tab(&desc, &state, 0, ControlState::default(), &[], tokens);
        let tab_bg = active_tab.primitives[0];
        assert!(
            indicator.depth_u16() > tab_bg.depth_u16(),
            "Standard indicator z ({}) must exceed active tab surface z ({})",
            indicator.depth_u16(),
            tab_bg.depth_u16()
        );

        let idle_close = emit_tab_close(77, &desc, &state, 0, ControlState::default(), tokens);
        let hover_close = emit_tab_close(
            77,
            &desc,
            &state,
            0,
            ControlState {
                phase: PointerPhase::Hovered,
                ..ControlState::default()
            },
            tokens,
        );
        let pressed_close = emit_tab_close(
            77,
            &desc,
            &state,
            0,
            ControlState {
                phase: PointerPhase::Pressed,
                ..ControlState::default()
            },
            tokens,
        );
        assert_eq!(idle_close.primitives.len(), 3);
        assert_eq!(hover_close.primitives.len(), 3);
        assert_eq!(pressed_close.primitives.len(), 3);
        assert_eq!(idle_close.primitives[0].radii(), [4.0; 4]);
        assert_eq!(
            idle_close.primitives[0].fill_token_or_uv,
            u32::from(Token::NONE.raw())
        );
        assert_eq!(
            hover_close.primitives[0].fill_token_or_uv,
            u32::from(Token::HOVER.raw())
        );
        assert_eq!(
            pressed_close.primitives[0].fill_token_or_uv,
            u32::from(Token::PRESSED.raw())
        );
    }

    #[test]
    fn standard_tabs_align_left_with_icon_or_close_and_center_when_text_only() {
        let mut engine = unbound_text::TextEngine::new();
        let mut cache = unbound_text::GlyphCache::new();
        let mut text_ctx = crate::ergonomics::TextCtx {
            engine: &mut engine,
            cache: &mut cache,
            atlas_clock: 1,
            raster_scale: 1.0,
            caret_blink_visible: true,
        };

        // 纯文字不可关闭 Standard 标签保持居中对齐。
        let mut text_only =
            TabsDesc::new(Rect::new(0.0, 0.0, 240.0, 36.0), &["A"]).with_tab_width(240.0);
        text_only.closable = false;
        let state = TabsState::new(0);
        let label_r_plain = text_only.label_rect(0, 0.0);
        let out_plain = emit_tabs_with_action_control_states(
            10,
            &text_only,
            &state,
            &mut text_ctx,
            |_| ControlState::default(),
            |_| ControlState::default(),
            |_| ControlState::default(),
        );
        let plain_glyph_x = out_plain
            .primitives
            .iter()
            .filter(|p| p.prim_type() == PrimType::Glyph)
            .map(|p| p.local_pos[0])
            .fold(f32::INFINITY, f32::min);
        assert!(
            plain_glyph_x > label_r_plain.origin.x + 60.0,
            "text-only Standard tab must stay centered, got x={plain_glyph_x} in {label_r_plain:?}"
        );

        // 含关闭按钮的 Standard 标签文字改为左对齐。
        let mut closable =
            TabsDesc::new(Rect::new(0.0, 0.0, 240.0, 36.0), &["A"]).with_tab_width(240.0);
        closable.closable = true;
        let label_r_close = closable.label_rect(0, 0.0);
        let out_close = emit_tabs_with_action_control_states(
            11,
            &closable,
            &state,
            &mut text_ctx,
            |_| ControlState::default(),
            |_| ControlState::default(),
            |_| ControlState::default(),
        );
        let close_glyph_x = out_close
            .primitives
            .iter()
            .filter(|p| p.prim_type() == PrimType::Glyph)
            .map(|p| p.local_pos[0])
            .fold(f32::INFINITY, f32::min);
        assert!(
            (close_glyph_x - label_r_close.origin.x).abs() < 16.0,
            "closable Standard tab must left-align, got x={close_glyph_x} vs left={}",
            label_r_close.origin.x
        );

        // 含前置图标且不可关闭的 Standard 标签文字也改为左对齐。
        let mut with_icon =
            TabsDesc::new(Rect::new(0.0, 0.0, 240.0, 36.0), &["A"]).with_tab_width(240.0);
        with_icon.closable = false;
        with_icon.items[0].icon = Some(FluentIcon::Home);
        with_icon.items[0].closable = false;
        let label_r_icon = with_icon.label_rect(0, 0.0);
        let out_icon = emit_tabs_with_action_control_states(
            12,
            &with_icon,
            &state,
            &mut text_ctx,
            |_| ControlState::default(),
            |_| ControlState::default(),
            |_| ControlState::default(),
        );
        let icon_glyph_x = out_icon
            .primitives
            .iter()
            .filter(|p| p.prim_type() == PrimType::Glyph)
            .map(|p| p.local_pos[0])
            .fold(f32::INFINITY, f32::min);
        assert!(
            (icon_glyph_x - label_r_icon.origin.x).abs() < 16.0,
            "icon Standard tab must left-align, got x={icon_glyph_x} vs left={}",
            label_r_icon.origin.x
        );
    }

    #[test]
    fn shell_chrome_tab_list_button_and_overflow_scroll_buttons_work_and_keep_stable_shape() {
        let titles: Vec<String> = (1..=12).map(|i| format!("Tab {i}")).collect();
        let title_refs: Vec<&str> = titles.iter().map(String::as_str).collect();
        let desc = TabsDesc::new(Rect::new(0.0, 0.0, 520.0, 48.0), &title_refs)
            .with_style(TabViewStyle::ShellChrome)
            .with_width_mode(TabWidthMode::adaptive_default())
            .with_addable(true)
            .with_add_dropdown(true)
            .with_show_tab_list_button(true)
            .with_overflow_scroll_buttons(true);

        // 左端常驻 28px 下拉按钮。
        let list_r = desc
            .tab_list_button_rect()
            .expect("tab_list_button_rect must exist when show_tab_list_button is true");
        assert_eq!(list_r.size.x, TAB_LIST_BUTTON_WIDTH);
        assert!(
            desc.overflow_scroll_buttons_active(),
            "12 tabs in 520px must activate overflow scroll buttons"
        );
        let left_r = desc
            .scroll_left_button_rect()
            .expect("scroll_left_button_rect must exist on overflow");
        let right_r = desc
            .scroll_right_button_rect()
            .expect("scroll_right_button_rect must exist on overflow");
        assert_eq!(left_r.size.x, TAB_SCROLL_BUTTON_WIDTH);
        assert_eq!(right_r.size.x, TAB_SCROLL_BUTTON_WIDTH);
        assert!(list_r.max().x < left_r.origin.x);
        assert!(left_r.max().x < right_r.origin.x);

        // 节点键互不冲突（ADR-0165 derive_item_id）。
        let k_list = tab_list_dropdown_node(77);
        let k_left = tab_scroll_left_node(77);
        let k_right = tab_scroll_right_node(77);
        assert_ne!(k_list, k_left);
        assert_ne!(k_list, k_right);
        assert_ne!(k_left, k_right);
        assert_ne!(k_list, tab_add_dropdown_node(77));

        // 点击左端下拉按钮派发 TabListDropdownClicked；点击右滚动箭头步进滚动；再点左滚动箭头回滚。
        let mut st = TabsState::new(0);
        assert_eq!(
            desc.handle_left_click(&mut st, list_r.center()),
            Some(TabViewEvent::TabListDropdownClicked { anchor: list_r })
        );
        // scroll_x == 0 时左箭头处于边界禁用态，不滚动。
        assert_eq!(desc.handle_left_click(&mut st, left_r.center()), None);
        assert_eq!(st.scroll_x, 0.0);

        assert_eq!(
            desc.handle_left_click(&mut st, right_r.center()),
            Some(TabViewEvent::ScrollRightClicked)
        );
        assert!(st.scroll_x > 0.0, "right scroll button must advance scroll_x");
        let after_right = st.scroll_x;

        assert_eq!(
            desc.handle_left_click(&mut st, left_r.center()),
            Some(TabViewEvent::ScrollLeftClicked)
        );
        assert!(
            st.scroll_x < after_right,
            "left scroll button must decrease scroll_x"
        );

        // 未溢出时不显示左右滚动按钮，仅保留最左端下拉按钮。
        let short_desc = TabsDesc::new(Rect::new(0.0, 0.0, 600.0, 48.0), &["Home", "Docs"])
            .with_style(TabViewStyle::ShellChrome)
            .with_width_mode(TabWidthMode::adaptive_default())
            .with_show_tab_list_button(true)
            .with_overflow_scroll_buttons(true);
        assert!(short_desc.tab_list_button_rect().is_some());
        assert!(!short_desc.overflow_scroll_buttons_active());
        assert!(short_desc.scroll_left_button_rect().is_none());
        assert!(short_desc.scroll_right_button_rect().is_none());

        // 发射图元数在边界禁用态与可滚态保持恒定（24 态 Stable Shape）。
        let mut engine = unbound_text::TextEngine::new();
        let mut cache = unbound_text::GlyphCache::new();
        let mut text_ctx = crate::ergonomics::TextCtx {
            engine: &mut engine,
            cache: &mut cache,
            atlas_clock: 1,
            raster_scale: 1.0,
            caret_blink_visible: true,
        };
        let st_start = TabsState::new(0);
        let out_start = emit_tabs_with_action_control_states(
            77,
            &desc,
            &st_start,
            &mut text_ctx,
            |_| ControlState::default(),
            |_| ControlState::default(),
            |_| ControlState::default(),
        );
        let mut st_mid = TabsState::new(0);
        st_mid.scroll_by(&desc, desc.scroll_step());
        let out_mid = emit_tabs_with_action_control_states(
            77,
            &desc,
            &st_mid,
            &mut text_ctx,
            |_| ControlState::default(),
            |_| ControlState::default(),
            |_| ControlState::default(),
        );
        assert!(out_start.sub_hits.iter().any(|c| c.node == k_list));
        assert!(!out_start.sub_hits.iter().any(|c| c.node == k_left));
        assert!(out_start.sub_hits.iter().any(|c| c.node == k_right));
        assert!(out_mid.sub_hits.iter().any(|c| c.node == k_left));
        let out_hovered = emit_tabs_with_action_control_states(
            77,
            &desc,
            &st_start,
            &mut text_ctx,
            |_| ControlState::default(),
            |_| ControlState::default(),
            |k| ControlState {
                phase: if k == k_list {
                    crate::PointerPhase::Pressed
                } else if k == k_right {
                    crate::PointerPhase::Hovered
                } else {
                    crate::PointerPhase::default()
                },
                focused: k == k_list,
                focus_visible: k == k_list,
                ..ControlState::default()
            },
        );
        assert_eq!(
            out_start.primitives.len(),
            out_hovered.primitives.len(),
            "tab strip action buttons must keep stable primitive count across hover/press/disabled states"
        );
    }

    #[test]
    fn reduce_pointer_down_and_move_respect_left_dropdown_and_scroll_buttons() {
        let desc = TabsDesc::new(
            Rect::new(0.0, 0.0, 600.0, 48.0),
            &["Alpha", "Beta", "Gamma"],
        )
        .with_style(TabViewStyle::ShellChrome)
        .with_width_mode(TabWidthMode::adaptive_default())
        .with_addable(true)
        .with_show_tab_list_button(true);

        let list_r = desc
            .tab_list_button_rect()
            .expect("tab_list_button_rect must exist");
        let tab0_r = desc.tab_rect(0, 0.0);
        let tab1_r = desc.tab_rect(1, 0.0);
        let ctx = WidgetReduceCtx::new(77);

        // 指针移入左侧下拉按钮区域不得误判 hover 到 tab 0。
        assert_eq!(desc.hit_test_tab(0.0, list_r.center()), None);
        assert!(desc.hit_test_non_tab_control(0.0, list_r.center()));

        // 当前激活 tab 为 1 时，PointerDown 点击左侧下拉按钮不得改为 0，也不得发出 SelectIndex(0)。
        let mut st = TabsState::new(1);
        let outcome = desc.reduce(
            &mut st,
            desc.rect,
            &WidgetInputEvent::PointerDown {
                pos: list_r.center(),
                button: unbound_input::PointerButton::Left,
                click_count: 1,
                shift: false,
            },
            &ctx,
        );
        assert!(outcome.is_consumed());
        assert_eq!(outcome.intent, None);
        assert_eq!(st.active_index(&desc), 1);

        // 真实点击 tab 0 与 tab 1 时仍准确激活对应索引。
        let sel0 = desc.reduce(
            &mut st,
            desc.rect,
            &WidgetInputEvent::PointerDown {
                pos: tab0_r.center(),
                button: unbound_input::PointerButton::Left,
                click_count: 1,
                shift: false,
            },
            &ctx,
        );
        assert_eq!(sel0.intent, Some(WidgetIntent::SelectIndex(0)));
        assert_eq!(st.active_index(&desc), 0);

        let sel1 = desc.reduce(
            &mut st,
            desc.rect,
            &WidgetInputEvent::PointerDown {
                pos: tab1_r.center(),
                button: unbound_input::PointerButton::Left,
                click_count: 1,
                shift: false,
            },
            &ctx,
        );
        assert_eq!(sel1.intent, Some(WidgetIntent::SelectIndex(1)));
        assert_eq!(st.active_index(&desc), 1);

        // 溢出态下点击左/右滚动箭头同样不得误激活 tab 0。
        let titles: Vec<String> = (1..=12).map(|i| format!("Tab {i}")).collect();
        let title_refs: Vec<&str> = titles.iter().map(String::as_str).collect();
        let overflow_desc = TabsDesc::new(Rect::new(0.0, 0.0, 520.0, 48.0), &title_refs)
            .with_style(TabViewStyle::ShellChrome)
            .with_width_mode(TabWidthMode::adaptive_default())
            .with_addable(true)
            .with_show_tab_list_button(true)
            .with_overflow_scroll_buttons(true);
        let left_r = overflow_desc
            .scroll_left_button_rect()
            .expect("scroll_left_button_rect must exist");
        let right_r = overflow_desc
            .scroll_right_button_rect()
            .expect("scroll_right_button_rect must exist");
        let mut overflow_st = TabsState::new(2);
        for pos in [left_r.center(), right_r.center()] {
            let out = overflow_desc.reduce(
                &mut overflow_st,
                overflow_desc.rect,
                &WidgetInputEvent::PointerDown {
                    pos,
                    button: unbound_input::PointerButton::Left,
                    click_count: 1,
                    shift: false,
                },
                &ctx,
            );
            assert!(out.is_consumed());
            assert_eq!(out.intent, None);
            assert_eq!(overflow_st.active_index(&overflow_desc), 2);
        }

        // handle_pointer_move 使用 strip_left_offset()：在 tab 0 内右移小幅距离不误重排至 tab 1。
        let mut drag_st = TabsState::new(0);
        let press_pos = Vec2::new(tab0_r.origin.x + 8.0, tab0_r.center().y);
        assert!(matches!(
            desc.handle_pointer_press(&mut drag_st, press_pos),
            Some(TabViewEvent::Selected { index: 0, .. })
        ));
        let stay_pos = Vec2::new(tab0_r.max().x - 6.0, tab0_r.center().y);
        assert_eq!(desc.handle_pointer_move(&mut drag_st, stay_pos, None), None);
        assert_eq!(drag_st.active_index(&desc), 0);
    }

    #[test]
    fn ideal_width_and_tab_sizing_match_rendered_tab_width_without_squeeze() {
        let items = vec![
            TabItem::new(1, "Alpha"),
            TabItem::new(2, "Beta"),
            TabItem::new(3, "Gamma"),
        ];

        // 默认自适应设置：容器宽度精确等于 ideal_width() 时，每张标签恰好等于 max_width 且零溢出。
        let adaptive_sizing = TabSizingSettings::default();
        let mut adaptive = TabsDesc::new(Rect::ZERO, &[])
            .with_items(items.clone())
            .with_style(TabViewStyle::ShellChrome)
            .with_tab_sizing(adaptive_sizing)
            .with_addable(true)
            .with_add_dropdown(true)
            .with_show_tab_list_button(true)
            .with_overflow_scroll_buttons(true);
        // 2.0 (left inset) + 32.0 (tab list) + (4.0 + 32.0 + 5.0 + 24.0) (add split) = 99.0
        assert!((adaptive.chrome_overhead_width() - 99.0).abs() < 1e-4);
        let ideal_adaptive = adaptive.ideal_width();
        assert!((ideal_adaptive - (99.0 + 3.0 * TAB_MAX_WIDTH)).abs() < 1e-4);
        adaptive.rect = Rect::new(0.0, 0.0, ideal_adaptive, TAB_STRIP_HEIGHT);
        assert!((adaptive.effective_tab_width() - TAB_MAX_WIDTH).abs() < 1e-4);
        assert!(!adaptive.overflow_scroll_buttons_active());

        // 固定宽度设置：with_tab_sizing 同步至 Fixed + clamped_fixed_width，ideal_width 同样无挤压。
        let fixed_sizing = TabSizingSettings {
            mode: TabWidthModePreference::Fixed,
            fixed_width: 168.0,
            min_width: 120.0,
            max_width: 200.0,
        };
        let mut fixed = TabsDesc::new(Rect::ZERO, &[])
            .with_items(items)
            .with_style(TabViewStyle::ShellChrome)
            .with_tab_sizing(fixed_sizing)
            .with_addable(true)
            .with_add_dropdown(true)
            .with_show_tab_list_button(true)
            .with_overflow_scroll_buttons(true);
        let ideal_fixed = fixed.ideal_width();
        assert!((ideal_fixed - (99.0 + 3.0 * 168.0)).abs() < 1e-4);
        fixed.rect = Rect::new(0.0, 0.0, ideal_fixed, TAB_STRIP_HEIGHT);
        assert!((fixed.effective_tab_width() - 168.0).abs() < 1e-4);
        assert!(!fixed.overflow_scroll_buttons_active());
    }
}
