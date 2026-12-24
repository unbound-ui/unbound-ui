//! 共享 Win11 Fluent 2 输入下拉浮层组件（`InputDropdown`）。
//!
//! 统一承载地址栏（`AddressBar`）与搜索框（`SearchBox`）的锚定下拉浮层样式与交互：
//! * 使用应用内亚克力（In-App Acrylic）圆角底板（`8px` 圆角、`1px Token::FLYOUT_STROKE` 与海拔阴影）；
//! * 行高亮/选中态采用 `4px` 圆角胶囊底板 + 左侧 `3px × 16px`（`1.5px` 圆角）`Token::PRIMARY` 强调竖条；
//! * 支持按配置全局开关前置 `16px` `FluentIcon`（地址栏关闭、搜索框默认开启）；
//! * 支持运行时动态开关的 `36px` Footer 底部提示栏（左侧说明文案 + 右侧 `FluentIcon::Keyboard` 悬停按钮）；
//! * 悬停键盘图标时通过 [`OverlaySurface::nested_popover`] 与 [`NestedHoverPopoverState`] 弹出零闪烁二级快捷键列表浮层，
//!   并在右侧复用 [`emit_shortcut_hint_with_shaper`] 绘制扁平 Fluent 2 快捷键键帽。

use accesskit::Role;
use unbound_a11y::A11yNode;
use unbound_input::{CursorKind, HitRegion, Shape};
use unbound_math::{Rect, Vec2, f16};
use unbound_text::GlyphQuad;
use unbound_theme::{Token, concentric_inner_radii};

use crate::kbd::{align_glyphs_left_middle, glyphs_visual_bounds};
use crate::layout_transition::{
    OverlayLayoutTransitionSnapshot, ReorderSuppressionSignal, WidgetLayoutTransition,
    WidgetLayoutTransitionSnapshot, stable_layout_item_key, to_container_local_rect,
};
use crate::overlay::{
    ACRYLIC_OVERLAY_RADIUS, ACRYLIC_OVERLAY_SHADOW, ANCHORED_FLYOUT_DEFAULT_BLUR, AcrylicPreset,
    FixedRowVirtualWindow, NestedHoverPopoverState, POPUP_GAP, Placement, TOOLTIP_VIEWPORT_MARGIN,
    place_adaptive_popup,
};
use crate::primitive::{glyphs as emit_glyphs, surface};
use crate::selection_indicator::{
    SELECTION_INDICATOR_HEIGHT, SELECTION_INDICATOR_RADIUS, SELECTION_INDICATOR_WIDTH,
    SelectionIndicatorState, push_selection_indicator,
};
use crate::shell::{WidgetIcon, push_widget_icon_command};
use crate::shortcut_hint_popover::{
    ShortcutHintItem, ShortcutHintPopoverDesc, compute_shortcut_hint_popover_layout,
    ellipsize_text_with_measurer, emit_shortcut_hint_popover_into_overlay_with_shaper,
    estimate_popover_text_width,
};
use crate::surface_chrome::{SurfaceChrome, SurfaceOverride, SurfaceStyle};
use crate::switch::CONTROL_LAYER;
use crate::{OverlaySurface, WidgetOutput};
use rustc_hash::FxHashMap;
use unbound_anim::{
    LayoutItemSnapshot, LayoutItemTransform, LayoutTransitionAxis, LayoutTransitionKind,
    LayoutTransitionStepResult, MotionPolicy,
};

/// 下拉列表单行默认高度（逻辑像素）。
pub const INPUT_DROPDOWN_DEFAULT_ROW_HEIGHT: f32 = 36.0;
/// 下拉浮层内边距（逻辑像素）。
pub const INPUT_DROPDOWN_PADDING: f32 = 4.0;
/// 行内高亮胶囊圆角半径（逻辑像素，对齐 WinUI `ControlCornerRadius = 4`）。
pub const INPUT_DROPDOWN_ROW_RADIUS: f32 = 4.0;
/// 左侧强调竖条宽度（逻辑像素，复用于 [`crate::selection_indicator`] 单一真相源）。
pub const INPUT_DROPDOWN_INDICATOR_WIDTH: f32 = SELECTION_INDICATOR_WIDTH;
/// 左侧强调竖条高度（逻辑像素，复用于 [`crate::selection_indicator`] 单一真相源）。
pub const INPUT_DROPDOWN_INDICATOR_HEIGHT: f32 = SELECTION_INDICATOR_HEIGHT;
/// 左侧强调竖条圆角半径（逻辑像素，复用于 [`crate::selection_indicator`] 单一真相源）。
pub const INPUT_DROPDOWN_INDICATOR_RADIUS: f32 = SELECTION_INDICATOR_RADIUS;
/// 底部 Footer 栏高度（逻辑像素，不含顶部 1px 分隔线）。
pub const INPUT_DROPDOWN_FOOTER_HEIGHT: f32 = 36.0;
/// 底部 Footer 顶部 1px 分隔线高度（逻辑像素）。
pub const INPUT_DROPDOWN_FOOTER_DIVIDER_HEIGHT: f32 = 1.0;
/// Footer 右侧键盘图标热区边长（逻辑像素）。
pub const INPUT_DROPDOWN_KEYBOARD_BUTTON_SIZE: f32 = 28.0;
/// 二级快捷键浮层海拔阴影半径（逻辑像素）。
pub const INPUT_DROPDOWN_POPOVER_SHADOW: f32 = 16.0;
/// 正文字号（逻辑像素）。
pub const INPUT_DROPDOWN_BODY_FONT_SIZE: f32 = 14.0;
/// 辅助与 Footer 文案字号（逻辑像素）。
pub const INPUT_DROPDOWN_CAPTION_FONT_SIZE: f32 = 12.0;

/// 二级快捷键浮层中的单条快捷键说明项（零破坏兼容类型别名，指向 [`ShortcutHintItem`]）。
pub type InputDropdownShortcutItem = ShortcutHintItem;

/// 输入下拉浮层底部可选 Footer 配置（支持运行时显隐与二级快捷键悬停弹层）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InputDropdownFooter {
    /// 是否显示底部 Footer 栏（支持运行时动态开关，默认 `true`）。
    pub visible: bool,
    /// Footer 说明文案兼容字段：当 `shortcuts` 非空时不再绘制在页脚底栏，
    /// 而是自动收敛入悬停弹窗说明区；仅当 `shortcuts` 为空时在页脚截断兜底绘制。
    pub caption: Option<String>,
    /// 快捷键说明列表；非空时在 Footer 右侧仅绘制 `FluentIcon::Keyboard` 悬停触发图标。
    pub shortcuts: Vec<InputDropdownShortcutItem>,
    /// 二级快捷键悬停弹层可选标题。
    pub shortcut_popover_title: Option<String>,
    /// 二级快捷键悬停弹层说明文案（自动折行展示于标题与快捷键列表之间）。
    pub shortcut_popover_description: Option<String>,
    /// 右侧快捷键图标触发按钮与弹窗的可选无障碍名称（为空时回退默认 `"Keyboard shortcuts"`）。
    pub shortcut_trigger_accessible_name: Option<String>,
    /// Footer 右侧可选交互动作按钮文案（例如 `"Clear all"` 或 `"Undo"`）。
    pub action_label: Option<String>,
    /// Footer 右侧交互动作按钮的可选无障碍名称（为空时回退 `action_label`）。
    pub action_accessible_name: Option<String>,
}

impl Default for InputDropdownFooter {
    fn default() -> Self {
        Self::new()
    }
}

impl InputDropdownFooter {
    /// 创建默认可见的空 Footer 配置。
    #[must_use]
    pub const fn new() -> Self {
        Self {
            visible: true,
            caption: None,
            shortcuts: Vec::new(),
            shortcut_popover_title: None,
            shortcut_popover_description: None,
            shortcut_trigger_accessible_name: None,
            action_label: None,
            action_accessible_name: None,
        }
    }

    /// 运行时控制 Footer 显隐。
    #[must_use]
    pub const fn with_visible(mut self, visible: bool) -> Self {
        self.visible = visible;
        self
    }

    /// 设置 Footer 说明文案（兼容字段；存在快捷键时自动收敛入悬停弹窗说明区）。
    #[must_use]
    pub fn with_caption(mut self, caption: impl Into<String>) -> Self {
        self.caption = Some(caption.into());
        self
    }

    /// 设置右侧键盘图标悬停展开的快捷键列表。
    #[must_use]
    pub fn with_shortcuts(mut self, shortcuts: Vec<InputDropdownShortcutItem>) -> Self {
        self.shortcuts = shortcuts;
        self
    }

    /// 设置二级快捷键浮层的顶部标题。
    #[must_use]
    pub fn with_shortcut_popover_title(mut self, title: impl Into<String>) -> Self {
        self.shortcut_popover_title = Some(title.into());
        self
    }

    /// 设置二级快捷键浮层的说明文案（自动折行展示于标题与快捷键行之间）。
    #[must_use]
    pub fn with_shortcut_popover_description(mut self, description: impl Into<String>) -> Self {
        self.shortcut_popover_description = Some(description.into());
        self
    }

    /// 设置右侧快捷键图标触发按钮与弹窗的无障碍名称。
    #[must_use]
    pub fn with_shortcut_trigger_accessible_name(mut self, name: impl Into<String>) -> Self {
        self.shortcut_trigger_accessible_name = Some(name.into());
        self
    }

    /// 设置 Footer 右侧交互动作按钮文案（如清空全部或撤销）。
    #[must_use]
    pub fn with_action_label(mut self, label: impl Into<String>) -> Self {
        self.action_label = Some(label.into());
        self
    }

    /// 设置 Footer 右侧交互动作按钮的无障碍名称。
    #[must_use]
    pub fn with_action_accessible_name(mut self, name: impl Into<String>) -> Self {
        self.action_accessible_name = Some(name.into());
        self
    }

    /// 解析悬停弹窗最终展示的说明文案：`shortcut_popover_description.or(caption)`。
    #[must_use]
    pub fn effective_shortcut_popover_description(&self) -> Option<&str> {
        self.shortcut_popover_description
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .or_else(|| {
                self.caption
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
            })
    }

    /// 构造委托给 [`ShortcutHintPopoverDesc`] 的嵌套二级快捷键悬停弹窗描述符。
    #[must_use]
    pub fn to_shortcut_popover_desc(
        &self,
        trigger_rect: Rect,
        viewport_rect: Rect,
    ) -> ShortcutHintPopoverDesc {
        let mut desc = ShortcutHintPopoverDesc::new(trigger_rect, viewport_rect)
            .with_nested(true)
            .with_title_opt(self.shortcut_popover_title.clone())
            .with_description_opt(
                self.effective_shortcut_popover_description()
                    .map(str::to_owned),
            )
            .with_items(self.shortcuts.clone());
        if let Some(name) = self
            .shortcut_trigger_accessible_name
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            desc = desc.with_accessible_name(name);
        }
        desc
    }

    /// 判断当前 Footer 是否处于激活展示状态。
    #[must_use]
    pub const fn is_active(&self) -> bool {
        self.visible
    }
}

/// 输入下拉列表的单条数据项。
#[derive(Clone, Debug, PartialEq)]
pub struct InputDropdownItem {
    /// 稳定唯一标识符。
    pub id: String,
    /// 主文本。
    pub label: String,
    /// 可选副文本。
    pub secondary: Option<String>,
    /// 统一前置图标槽位（仅当 `show_leading_icons == true` 且非 `WidgetIcon::None` 时渲染）。
    pub leading_icon: WidgetIcon,
    /// 可选右侧辅助文本。
    pub trailing_text: Option<String>,
    /// 是否允许交互。
    pub enabled: bool,
    /// 是否在行尾展示单条移除按钮（`FluentIcon::Close`）。
    pub removable: bool,
    /// 行尾单条移除按钮的可选无障碍名称。
    pub remove_accessible_name: Option<String>,
}

impl InputDropdownItem {
    /// 创建可交互的下拉条目。
    #[must_use]
    pub fn new(id: impl Into<String>, label: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            secondary: None,
            leading_icon: WidgetIcon::None,
            trailing_text: None,
            enabled: true,
            removable: false,
            remove_accessible_name: None,
        }
    }

    /// 设置副文本。
    #[must_use]
    pub fn with_secondary(mut self, secondary: impl Into<String>) -> Self {
        self.secondary = Some(secondary.into());
        self
    }

    /// 设置前置图标（支持 `FluentIcon`、`FluentColorIcon`、`DuotonePreset`、`WidgetIcon` 等）。
    #[must_use]
    pub fn with_leading_icon(mut self, icon: impl Into<WidgetIcon>) -> Self {
        self.leading_icon = icon.into();
        self
    }

    /// 设置右侧辅助文本。
    #[must_use]
    pub fn with_trailing_text(mut self, trailing_text: impl Into<String>) -> Self {
        self.trailing_text = Some(trailing_text.into());
        self
    }

    /// 设置启用/禁用状态。
    #[must_use]
    pub const fn with_enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    /// 设置是否在行尾展示单条移除按钮。
    #[must_use]
    pub const fn with_removable(mut self, removable: bool) -> Self {
        self.removable = removable;
        self
    }

    /// 设置行尾单条移除按钮的无障碍名称。
    #[must_use]
    pub fn with_remove_accessible_name(mut self, name: impl Into<String>) -> Self {
        self.remove_accessible_name = Some(name.into());
        self
    }
}

/// `InputDropdown` 预设视觉密度档位（见 ADR-0149）。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum InputDropdownDensity {
    /// 紧凑窄版：面向地址栏路径联想、面包屑下拉与内联过滤（行高 `32px`）。
    Compact,
    /// 舒展宽版：面向设置全局搜索、命令面板与 Ctrl+K 浮层（行高 `40px`）。
    #[default]
    Comfortable,
}

impl InputDropdownDensity {
    /// 返回该密度档位的默认单行高度（逻辑像素）。
    #[must_use]
    pub const fn default_row_height(self) -> f32 {
        match self {
            Self::Compact => 32.0,
            Self::Comfortable => 40.0,
        }
    }
}

/// `InputDropdown` Win11 Fluent 2 视觉样式配置。
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct InputDropdownStyle {
    /// 一级下拉与二级弹层圆角半径（默认 `8.0`）。
    pub corner_radius: f32,
    /// 列表行胶囊背景圆角半径（默认 `4.0`）。
    pub row_radius: f32,
    /// 列表内容区内边距（默认 `4.0`）。
    pub padding: f32,
    /// 行高亮胶囊相对于列表视口左右边缘的水平缩进（默认 `0.0`，`Compact` `2.0`，`Comfortable` `4.0`）。
    pub row_inset_x: f32,
    /// 行内左右内容留白（默认 `10.0`，`Comfortable` `12.0`）。
    pub content_padding_x: f32,
    /// 主标题与右侧副文本之间的最小安全间距（默认 `12.0`，`Comfortable` `16.0`）。
    pub trailing_gap: f32,
    /// 左侧强调竖条相对行左边缘的水平偏移（默认 `2.0`，`Comfortable` `3.0`）。
    pub indicator_offset_x: f32,
    /// Footer 区域高度（默认 `36.0`）。
    pub footer_height: f32,
    /// 左侧强调竖条宽度（默认 `3.0`）。
    pub indicator_width: f32,
    /// 左侧强调竖条高度（默认 `16.0`）。
    pub indicator_height: f32,
    /// 左侧强调竖条圆角半径（默认 `1.5`）。
    pub indicator_radius: f32,
    /// 一级下拉浮层阴影模糊半径（默认 `20.0`）。
    pub shadow_blur: f32,
    /// 二级快捷键浮层阴影模糊半径（默认 `16.0`）。
    pub popover_shadow_blur: f32,
    /// 应用内亚克力模糊半径（默认 `16.0`）。
    pub blur_radius: f32,
    /// 应用内亚克力预设材质。
    pub acrylic_preset: AcrylicPreset,
    /// 行主文本字号（默认 `14.0`）。
    pub body_font_size: f32,
    /// 副文本与 Footer 文案字号（默认 `12.0`）。
    pub caption_font_size: f32,
    /// 可选局部表面材质覆写逃生舱（ADR-0085）。
    pub surface_override: Option<SurfaceOverride>,
}

impl InputDropdownStyle {
    /// 紧凑窄版预设（面向地址栏路径联想与内联过滤）。
    #[must_use]
    pub const fn compact() -> Self {
        Self {
            corner_radius: ACRYLIC_OVERLAY_RADIUS,
            row_radius: INPUT_DROPDOWN_ROW_RADIUS,
            padding: 3.0,
            row_inset_x: 0.0,
            content_padding_x: 10.0,
            trailing_gap: 12.0,
            indicator_offset_x: 2.0,
            footer_height: INPUT_DROPDOWN_FOOTER_HEIGHT,
            indicator_width: INPUT_DROPDOWN_INDICATOR_WIDTH,
            indicator_height: INPUT_DROPDOWN_INDICATOR_HEIGHT,
            indicator_radius: INPUT_DROPDOWN_INDICATOR_RADIUS,
            shadow_blur: ACRYLIC_OVERLAY_SHADOW,
            popover_shadow_blur: INPUT_DROPDOWN_POPOVER_SHADOW,
            blur_radius: ANCHORED_FLYOUT_DEFAULT_BLUR,
            acrylic_preset: AcrylicPreset::Transient,
            body_font_size: 13.5,
            caption_font_size: INPUT_DROPDOWN_CAPTION_FONT_SIZE,
            surface_override: None,
        }
    }

    /// 舒展宽版预设（面向设置搜索、命令面板与 Ctrl+K 浮层）。
    #[must_use]
    pub const fn comfortable() -> Self {
        Self {
            corner_radius: ACRYLIC_OVERLAY_RADIUS,
            row_radius: INPUT_DROPDOWN_ROW_RADIUS,
            padding: 4.0,
            row_inset_x: 1.0,
            content_padding_x: 12.0,
            trailing_gap: 16.0,
            indicator_offset_x: 3.0,
            footer_height: INPUT_DROPDOWN_FOOTER_HEIGHT,
            indicator_width: INPUT_DROPDOWN_INDICATOR_WIDTH,
            indicator_height: INPUT_DROPDOWN_INDICATOR_HEIGHT,
            indicator_radius: INPUT_DROPDOWN_INDICATOR_RADIUS,
            shadow_blur: ACRYLIC_OVERLAY_SHADOW,
            popover_shadow_blur: INPUT_DROPDOWN_POPOVER_SHADOW,
            blur_radius: ANCHORED_FLYOUT_DEFAULT_BLUR,
            acrylic_preset: AcrylicPreset::Transient,
            body_font_size: INPUT_DROPDOWN_BODY_FONT_SIZE,
            caption_font_size: INPUT_DROPDOWN_CAPTION_FONT_SIZE,
            surface_override: None,
        }
    }

    /// 根据 [`InputDropdownDensity`] 构建对应预设样式。
    #[must_use]
    pub const fn from_density(density: InputDropdownDensity) -> Self {
        match density {
            InputDropdownDensity::Compact => Self::compact(),
            InputDropdownDensity::Comfortable => Self::comfortable(),
        }
    }
}

impl Default for InputDropdownStyle {
    fn default() -> Self {
        Self {
            corner_radius: ACRYLIC_OVERLAY_RADIUS,
            row_radius: INPUT_DROPDOWN_ROW_RADIUS,
            padding: INPUT_DROPDOWN_PADDING,
            row_inset_x: 0.0,
            content_padding_x: 10.0,
            trailing_gap: 12.0,
            indicator_offset_x: 2.0,
            footer_height: INPUT_DROPDOWN_FOOTER_HEIGHT,
            indicator_width: INPUT_DROPDOWN_INDICATOR_WIDTH,
            indicator_height: INPUT_DROPDOWN_INDICATOR_HEIGHT,
            indicator_radius: INPUT_DROPDOWN_INDICATOR_RADIUS,
            shadow_blur: ACRYLIC_OVERLAY_SHADOW,
            popover_shadow_blur: INPUT_DROPDOWN_POPOVER_SHADOW,
            blur_radius: ANCHORED_FLYOUT_DEFAULT_BLUR,
            acrylic_preset: AcrylicPreset::Transient,
            body_font_size: INPUT_DROPDOWN_BODY_FONT_SIZE,
            caption_font_size: INPUT_DROPDOWN_CAPTION_FONT_SIZE,
            surface_override: None,
        }
    }
}

/// 共享输入下拉浮层描述符。
#[derive(Clone, Debug, PartialEq)]
pub struct InputDropdownDesc {
    /// 触发输入框的锚点矩形。
    pub anchor_rect: Rect,
    /// 窗口逻辑视口矩形（用于防越界翻转与钳制）。
    pub viewport_rect: Rect,
    /// 下拉条目列表。
    pub items: Vec<InputDropdownItem>,
    /// 是否展示条目前置 `FluentIcon`（地址栏设为 `false`，搜索框默认 `true`）。
    pub show_leading_icons: bool,
    /// 当前选中行索引。
    pub selected_index: Option<usize>,
    /// 当前悬停行索引。
    pub hovered_index: Option<usize>,
    /// 列表单行高度（默认 `36.0`）。
    pub row_height: f32,
    /// 可选最大可见行数上限；为 `None` 时按条目数自然展开（仍受视口高度约束）。
    pub max_visible_rows: Option<usize>,
    /// 可选下拉浮层最小展开宽度（`None` 时默认 `200.0`，用于窄锚点输入框展开更宽浮层且不超出视口）。
    pub min_panel_width: Option<f32>,
    /// 可选底部 Footer（`None` 或 `visible == false` 时完全隐藏）。
    pub footer: Option<InputDropdownFooter>,
    /// 可选匹配高亮查询串。
    pub highlight_query: Option<String>,
    /// Fluent 2 视觉样式配置。
    pub style: InputDropdownStyle,
    /// 可选局部表面材质覆写逃生舱（ADR-0085，优先级高于 `style.surface_override`）。
    pub surface_override: Option<SurfaceOverride>,
}

impl InputDropdownDesc {
    /// 创建默认配置的输入下拉浮层描述符。
    #[must_use]
    pub fn new(anchor_rect: Rect, viewport_rect: Rect) -> Self {
        Self {
            anchor_rect,
            viewport_rect,
            items: Vec::new(),
            show_leading_icons: true,
            selected_index: None,
            hovered_index: None,
            row_height: INPUT_DROPDOWN_DEFAULT_ROW_HEIGHT,
            max_visible_rows: None,
            min_panel_width: None,
            footer: None,
            highlight_query: None,
            style: InputDropdownStyle::default(),
            surface_override: None,
        }
    }

    /// 附加局部表面材质覆写逃生舱（ADR-0085）。
    #[must_use]
    pub const fn with_surface_override(mut self, surface_override: SurfaceOverride) -> Self {
        self.surface_override = Some(surface_override);
        self
    }

    /// 设置下拉条目列表。
    #[must_use]
    pub fn with_items(mut self, items: Vec<InputDropdownItem>) -> Self {
        self.items = items;
        self
    }

    /// 设置是否展示前置图标。
    #[must_use]
    pub const fn with_show_leading_icons(mut self, show: bool) -> Self {
        self.show_leading_icons = show;
        self
    }

    /// 设置选中行索引。
    #[must_use]
    pub const fn with_selected_index(mut self, index: Option<usize>) -> Self {
        self.selected_index = index;
        self
    }

    /// 设置悬停行索引。
    #[must_use]
    pub const fn with_hovered_index(mut self, index: Option<usize>) -> Self {
        self.hovered_index = index;
        self
    }

    /// 设置单行高度。
    #[must_use]
    pub const fn with_row_height(mut self, row_height: f32) -> Self {
        self.row_height = row_height;
        self
    }

    /// 设置下拉列表最大可见行数上限（`0` 将安全钳制为至少 1 行高度）。
    #[must_use]
    pub const fn with_max_visible_rows(mut self, max_rows: usize) -> Self {
        self.max_visible_rows = Some(max_rows);
        self
    }

    /// 设置下拉浮层最小展开宽度（允许窄锚点输入框展开更宽的结果浮层，非正或非有限值自动忽略）。
    #[must_use]
    pub const fn with_min_panel_width(mut self, width: f32) -> Self {
        self.min_panel_width = Some(width);
        self
    }

    /// 配置底部 Footer（传入 `visible: false` 可在运行时关闭）。
    #[must_use]
    pub fn with_footer(mut self, footer: InputDropdownFooter) -> Self {
        self.footer = Some(footer);
        self
    }

    /// 设置可选匹配高亮查询串。
    #[must_use]
    pub fn with_highlight_query(mut self, query: impl Into<String>) -> Self {
        self.highlight_query = Some(query.into());
        self
    }

    /// 设置自定义视觉样式。
    #[must_use]
    pub const fn with_style(mut self, style: InputDropdownStyle) -> Self {
        self.style = style;
        self
    }

    /// 按 [`InputDropdownDensity`] 同步应用行高与视觉间距预设（ADR-0149）。
    #[must_use]
    pub const fn with_density(mut self, density: InputDropdownDensity) -> Self {
        self.row_height = density.default_row_height();
        self.style = InputDropdownStyle::from_density(density);
        self
    }

    /// 基于真实下拉几何布局（含自适应向上翻转与滚动偏移）生成稳定业务键 FLIP 布局过渡快照。
    ///
    /// 条目键优先采用 [`InputDropdownItem::id`]，若为空则回退确定性去重后的 [`InputDropdownItem::label`]，
    /// 严禁使用视觉行号下标。
    #[must_use]
    pub fn layout_transition_snapshot(
        &self,
        state: &InputDropdownState,
    ) -> WidgetLayoutTransitionSnapshot {
        let layout = compute_input_dropdown_layout(self);
        if !state.open {
            return WidgetLayoutTransitionSnapshot::empty(
                layout.list_viewport,
                LayoutTransitionAxis::Vertical,
            );
        }
        let vwin = FixedRowVirtualWindow::new(
            layout.list_viewport,
            self.row_height,
            self.items.len(),
            state.scroll_offset,
        );
        let scroll_offset = Vec2::new(0.0, vwin.scroll_y);
        let mut counts: FxHashMap<&str, usize> = FxHashMap::default();
        let mut items = Vec::with_capacity(self.items.len());
        let row_h = (self.row_height - 2.0).max(1.0);
        for (idx, item) in self.items.iter().enumerate() {
            let base_id = if item.id.is_empty() {
                item.label.as_str()
            } else {
                item.id.as_str()
            };
            let seen = counts.entry(base_id).or_insert(0);
            let ordinal = *seen;
            *seen += 1;
            let key = if ordinal == 0 {
                stable_layout_item_key("input_dropdown", base_id)
            } else {
                let disambiguated = format!("{base_id}#{ordinal}");
                stable_layout_item_key("input_dropdown", &disambiguated)
            };
            let screen_rect = vwin.row_rect_with_height(idx, row_h);
            let visible = vwin.is_row_visible(screen_rect);
            let local_rect =
                to_container_local_rect(screen_rect, layout.list_viewport.origin, scroll_offset);
            items.push(LayoutItemSnapshot::new(key, local_rect, visible));
        }
        WidgetLayoutTransitionSnapshot {
            viewport_rect: layout.list_viewport,
            scroll_offset,
            axis: LayoutTransitionAxis::Vertical,
            items,
            suppression: ReorderSuppressionSignal::none(),
        }
    }

    /// 生成供原生 Overlay-aware FLIP 通道消费的浮层布局过渡快照。
    ///
    /// 关闭态返回 `None` 以触发运行时 `clear_scope()` 即时清场；展开态附带真实 `list_viewport` 裁切边界与 `dataset_epoch`。
    #[must_use]
    pub fn overlay_layout_transition_snapshot(
        &self,
        node: u64,
        state: &InputDropdownState,
        dataset_epoch: u64,
    ) -> Option<OverlayLayoutTransitionSnapshot> {
        if !state.open {
            return None;
        }
        let snap = self.layout_transition_snapshot(state);
        Some(
            OverlayLayoutTransitionSnapshot::new(
                input_dropdown_overlay_key(node),
                snap.viewport_rect,
                snap,
            )
            .with_dataset_epoch(dataset_epoch),
        )
    }
}

/// 统一构造浮层下拉列表的 [`OverlayLayoutTransitionSnapshot`]，供所有下拉控件共享真实几何与裁切边界。
#[must_use]
pub fn build_overlay_dropdown_snapshot(
    overlay_key: u64,
    list_viewport: Rect,
    scroll_y: f32,
    dataset_epoch: u64,
    suppressed: bool,
    items: Vec<LayoutItemSnapshot>,
) -> OverlayLayoutTransitionSnapshot {
    let snap = WidgetLayoutTransitionSnapshot {
        viewport_rect: list_viewport,
        scroll_offset: Vec2::new(0.0, scroll_y),
        axis: LayoutTransitionAxis::Vertical,
        items,
        suppression: ReorderSuppressionSignal::none(),
    };
    OverlayLayoutTransitionSnapshot::new(overlay_key, list_viewport, snap)
        .with_dataset_epoch(dataset_epoch)
        .with_suppressed(suppressed)
}

/// 统一浮层下拉列表内置 FLIP 控制器（复用 [`WidgetLayoutTransition`] 单一状态机）。
///
/// 强制执行浮层 4 条硬性边界抑制契约：
/// 1. `closed -> open` 首帧 0ms `snap_baseline()`，整块弹层进场由 `overlay_motion` 独占；
/// 2. `open -> closed` 即时清空全部活跃补间与退场 Ghost，杜绝重开残影；
/// 3. 切换面包屑分段或下拉模式时递增/变更 `dataset_epoch` 执行 0ms 瞬切；
/// 4. 仅在同分段同模式内过滤、排序或删除条目时基于稳定业务键触发 FLIP 与 Ghost 退场。
#[derive(Clone, Debug, Default)]
pub struct InputDropdownFlipKernel {
    transition: WidgetLayoutTransition,
    was_open: bool,
}

impl InputDropdownFlipKernel {
    /// 创建默认关闭态的浮层下拉 FLIP 内核。
    #[must_use]
    pub fn new() -> Self {
        Self {
            transition: WidgetLayoutTransition::new(LayoutTransitionAxis::Vertical),
            was_open: false,
        }
    }

    /// 立即清场（关闭下拉时调用，清空全部活跃补间、退场 Ghost 与开合基线）。
    pub fn clear(&mut self) {
        self.transition = WidgetLayoutTransition::new(LayoutTransitionAxis::Vertical);
        self.was_open = false;
    }

    /// 对账本帧浮层下拉快照并执行 4 条边界抑制契约，返回本帧是否处于活跃 FLIP 过渡态。
    pub fn reconcile(
        &mut self,
        open: bool,
        snapshot: Option<&WidgetLayoutTransitionSnapshot>,
        dataset_epoch: u64,
        suppressed: bool,
        policy: MotionPolicy,
    ) -> bool {
        if !open {
            if self.was_open || self.transition.is_animating() {
                self.clear();
            }
            return false;
        }
        let Some(snap) = snapshot else {
            self.clear();
            return false;
        };
        let opening_first_frame = !self.was_open;
        self.was_open = true;
        if opening_first_frame {
            // 契约 1：`closed -> open` 首帧强制 0ms `snap_baseline()`，由 `overlay_motion` 独占进场。
            self.transition = WidgetLayoutTransition::new(snap.axis);
            let _ = self
                .transition
                .reconcile_auto_main_axis(snap, dataset_epoch, true, policy);
            return false;
        }
        self.transition
            .reconcile_auto_main_axis(snap, dataset_epoch, suppressed, policy)
    }

    /// 推进活跃 FLIP 过渡与退场 Ghost。
    pub fn step(&mut self, dt_secs: f32, policy: MotionPolicy) -> LayoutTransitionStepResult {
        self.transition.step(dt_secs, policy)
    }

    /// 当前是否存在活跃补间或退场条目。
    #[must_use]
    pub fn is_animating(&self) -> bool {
        self.transition.is_animating()
    }

    /// 最近一次对账是否命中抑制/0ms 瞬切。
    #[must_use]
    pub const fn was_suppressed(&self) -> bool {
        self.transition.was_suppressed()
    }

    /// 当前活跃重排/入场条目数。
    #[must_use]
    pub fn active_item_count(&self) -> usize {
        self.transition.active_item_count()
    }

    /// 当前活跃退场条目数。
    #[must_use]
    pub fn exiting_item_count(&self) -> usize {
        self.transition.exiting_item_count()
    }

    /// 查询指定稳定业务键当前帧的 FLIP 视觉逆变换与不透明度。
    #[must_use]
    pub fn item_transform(&self, item_key: u64) -> Option<LayoutItemTransform> {
        self.transition.item_transform(item_key)
    }

    /// 查询指定稳定业务键当前的过渡类型。
    #[must_use]
    pub fn item_transition_kind(&self, item_key: u64) -> Option<LayoutTransitionKind> {
        self.transition.item_transition_kind(item_key)
    }
}

/// 共享输入下拉浮层的交互状态。
#[derive(Clone, Debug, PartialEq)]
pub struct InputDropdownState {
    /// 一级下拉浮层是否展开。
    pub open: bool,
    /// 当前选中行索引。
    pub selected_index: Option<usize>,
    /// 当前悬停行索引。
    pub hovered_index: Option<usize>,
    /// 列表纵向滚动偏移量（逻辑像素）。
    pub scroll_offset: f32,
    /// 最近一次布局计算得到的一级下拉浮层外框矩形。
    pub popup_rect: Rect,
    /// 最近一次布局计算得到的 Footer 右侧键盘图标按钮矩形。
    pub footer_keyboard_rect: Rect,
    /// Footer 键盘图标触发的零闪烁二级快捷键悬停浮层状态机。
    pub shortcut_popover: NestedHoverPopoverState,
}

impl Default for InputDropdownState {
    fn default() -> Self {
        Self::new()
    }
}

impl InputDropdownState {
    /// 创建默认关闭的下拉状态。
    #[must_use]
    pub const fn new() -> Self {
        Self {
            open: false,
            selected_index: None,
            hovered_index: None,
            scroll_offset: 0.0,
            popup_rect: Rect::ZERO,
            footer_keyboard_rect: Rect::ZERO,
            shortcut_popover: NestedHoverPopoverState::new(),
        }
    }

    /// 更新指针坐标与时间戳，驱动二级快捷键悬停浮层展开与零闪烁宽限关闭。
    pub fn update_pointer(&mut self, pos: Vec2, now_ms: u64) -> bool {
        if !self.open {
            if self.shortcut_popover.open {
                self.shortcut_popover.close();
                return true;
            }
            return false;
        }
        self.shortcut_popover.update_pointer(pos, now_ms)
    }

    /// 判断点 `pos` 是否落在一级下拉浮层或当前展开的二级快捷键浮层（含安全桥接区）内。
    #[must_use]
    pub fn owns_point(&self, pos: Vec2) -> bool {
        if !self.open {
            return false;
        }
        let in_popup = !self.popup_rect.is_empty() && self.popup_rect.contains_point(pos);
        in_popup || (self.shortcut_popover.open && self.shortcut_popover.contains_point(pos))
    }

    /// 关闭一级下拉浮层并同步关闭二级快捷键悬停浮层。
    pub fn close(&mut self) {
        self.open = false;
        self.hovered_index = None;
        self.shortcut_popover.close();
    }
}

/// `InputDropdown` 确定性几何布局结果。
#[derive(Clone, Debug, PartialEq)]
pub struct InputDropdownLayout {
    /// 一级下拉浮层整体外框矩形。
    pub popup_rect: Rect,
    /// 自适应定位最终选定的落位方向（供滑出动效推导接入锚点边）。
    pub chosen_placement: Placement,
    /// 列表可视滚动视口矩形。
    pub list_viewport: Rect,
    /// 底部 Footer 整体矩形（不含 1px 分隔线；隐藏时为 `None`）。
    pub footer_rect: Option<Rect>,
    /// Footer 顶部 1px 分隔线矩形。
    pub footer_divider_rect: Option<Rect>,
    /// Footer 左侧说明文案矩形。
    pub footer_caption_rect: Option<Rect>,
    /// Footer 右侧键盘图标按钮矩形（快捷键列表为空时为 `None`）。
    pub footer_keyboard_rect: Option<Rect>,
    /// Footer 右侧交互动作按钮矩形（未配置 `action_label` 时为 `None`）。
    pub footer_action_rect: Option<Rect>,
    /// 二级快捷键浮层外框矩形（快捷键列表为空时为 `None`）。
    pub shortcut_popover_rect: Option<Rect>,
}

/// 计算 Footer 区域应占用的总高度（`1px` 分隔线 + `36px` 栏高）；隐藏时返回 `0.0`。
#[must_use]
pub fn compute_input_dropdown_footer_height(footer: Option<&InputDropdownFooter>) -> f32 {
    if footer.is_some_and(InputDropdownFooter::is_active) {
        INPUT_DROPDOWN_FOOTER_DIVIDER_HEIGHT + INPUT_DROPDOWN_FOOTER_HEIGHT
    } else {
        0.0
    }
}

/// 计算二级快捷键悬停浮层的防越界外框矩形（委托 [`compute_shortcut_hint_popover_layout`]）。
#[must_use]
pub fn compute_shortcut_popover_rect(
    keyboard_rect: Rect,
    footer: &InputDropdownFooter,
    viewport: Rect,
) -> Rect {
    if keyboard_rect.is_empty() || footer.shortcuts.is_empty() {
        return Rect::ZERO;
    }
    let popover_desc = footer.to_shortcut_popover_desc(keyboard_rect, viewport);
    compute_shortcut_hint_popover_layout(&popover_desc, None).popover_rect
}

/// 计算 `InputDropdown` 一级浮层、列表视口、Footer 与二级快捷键浮层的确定性几何布局。
#[must_use]
pub fn compute_input_dropdown_layout(desc: &InputDropdownDesc) -> InputDropdownLayout {
    let pad = desc.style.padding.max(0.0);
    let row_h = desc.row_height.max(1.0);
    let footer_active = desc.footer.as_ref().filter(|f| f.is_active());
    let row_count = if desc.items.is_empty() && footer_active.is_some() {
        0
    } else {
        let raw_rows = desc.items.len().max(1);
        match desc.max_visible_rows {
            Some(limit) => raw_rows.min(limit.max(1)),
            None => raw_rows,
        }
    };
    let footer_total_h = if footer_active.is_some() {
        INPUT_DROPDOWN_FOOTER_DIVIDER_HEIGHT + desc.style.footer_height.max(24.0)
    } else {
        0.0
    };
    let natural_list_h = row_count as f32 * row_h;
    let desired_h = natural_list_h + pad * 2.0 + footer_total_h;
    let min_h = (row_h * 3.0 + pad * 2.0 + footer_total_h).min(desired_h);
    let min_w = desc
        .min_panel_width
        .filter(|w| w.is_finite() && *w > 0.0)
        .unwrap_or(200.0)
        .max(200.0);
    let desired_w = desc.anchor_rect.width().max(min_w);

    let (popup_rect, chosen_placement) = if desc.viewport_rect.is_empty() {
        (
            Rect::new(
                desc.anchor_rect.origin.x,
                desc.anchor_rect.max().y + POPUP_GAP,
                desired_w,
                desired_h,
            ),
            Placement::BottomStart,
        )
    } else {
        let placed = place_adaptive_popup(
            desc.anchor_rect,
            Vec2::new(desired_w, desired_h),
            Vec2::new(desired_w.min(200.0), min_h),
            desc.viewport_rect,
            Placement::BottomStart,
            TOOLTIP_VIEWPORT_MARGIN,
        );
        (placed.rect, placed.chosen_placement)
    };
    let list_h = (popup_rect.height() - pad * 2.0 - footer_total_h).max(0.0);
    let list_viewport = Rect::new(
        popup_rect.origin.x + pad,
        popup_rect.origin.y + pad,
        (popup_rect.width() - pad * 2.0).max(0.0),
        list_h,
    );

    if let Some(footer) = footer_active {
        let footer_h = desc.style.footer_height.max(24.0);
        let divider_y = (popup_rect.max().y - footer_h - INPUT_DROPDOWN_FOOTER_DIVIDER_HEIGHT)
            .max(popup_rect.origin.y);
        let footer_divider_rect = Rect::new(
            popup_rect.origin.x,
            divider_y,
            popup_rect.width(),
            INPUT_DROPDOWN_FOOTER_DIVIDER_HEIGHT,
        );
        let footer_rect = Rect::new(
            popup_rect.origin.x,
            divider_y + INPUT_DROPDOWN_FOOTER_DIVIDER_HEIGHT,
            popup_rect.width(),
            footer_h,
        );
        let kb_rect = if footer.shortcuts.is_empty() {
            None
        } else {
            let btn = INPUT_DROPDOWN_KEYBOARD_BUTTON_SIZE;
            Some(Rect::new(
                (footer_rect.max().x - btn - 6.0).max(footer_rect.origin.x + 4.0),
                footer_rect.origin.y + (footer_rect.height() - btn) * 0.5,
                btn,
                btn,
            ))
        };
        let footer_action_rect = footer
            .action_label
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .and_then(|label| {
                let est_w = (estimate_popover_text_width(label, desc.style.caption_font_size)
                    + 16.0)
                    .clamp(48.0, (footer_rect.width() * 0.48).max(48.0));
                let right_edge = kb_rect.map_or(footer_rect.max().x - 8.0, |kb| kb.origin.x - 6.0);
                let btn_h = 24.0_f32.min(footer_rect.height() - 4.0).max(16.0);
                let action_x = (right_edge - est_w).max(footer_rect.origin.x + 8.0);
                let action_w = (right_edge - action_x).max(0.0);
                (action_w > 0.0).then(|| {
                    Rect::new(
                        action_x,
                        footer_rect.origin.y + (footer_rect.height() - btn_h) * 0.5,
                        action_w,
                        btn_h,
                    )
                })
            });
        let footer_caption_rect = if footer.shortcuts.is_empty() {
            let cap_left = footer_rect.origin.x + 12.0;
            let cap_right =
                footer_action_rect.map_or(footer_rect.max().x - 12.0, |ar| ar.origin.x - 8.0);
            Some(Rect::new(
                cap_left,
                footer_rect.origin.y,
                (cap_right - cap_left).max(0.0),
                footer_rect.height(),
            ))
        } else {
            None
        };
        let shortcut_popover_rect = kb_rect
            .map(|r| compute_shortcut_popover_rect(r, footer, desc.viewport_rect))
            .filter(|r| !r.is_empty());
        InputDropdownLayout {
            popup_rect,
            chosen_placement,
            list_viewport,
            footer_rect: Some(footer_rect),
            footer_divider_rect: Some(footer_divider_rect),
            footer_caption_rect,
            footer_keyboard_rect: kb_rect,
            footer_action_rect,
            shortcut_popover_rect,
        }
    } else {
        InputDropdownLayout {
            popup_rect,
            chosen_placement,
            list_viewport,
            footer_rect: None,
            footer_divider_rect: None,
            footer_caption_rect: None,
            footer_keyboard_rect: None,
            footer_action_rect: None,
            shortcut_popover_rect: None,
        }
    }
}

/// 生成 `InputDropdown` 一级下拉浮层唯一键。
#[must_use]
pub const fn input_dropdown_overlay_key(node: u64) -> u64 {
    node.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0x4944_0001
}

/// 生成 `InputDropdown` 列表滚动区节点键。
#[must_use]
pub const fn input_dropdown_scroll_node(node: u64) -> u64 {
    node.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0x4944_0002
}

/// 生成 `InputDropdown` Footer 键盘图标子控制节点键。
#[must_use]
pub const fn input_dropdown_keyboard_node(node: u64) -> u64 {
    node.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0x4944_0003
}

/// 生成 `InputDropdown` 二级快捷键浮层唯一键。
#[must_use]
pub const fn input_dropdown_shortcut_popover_key(node: u64) -> u64 {
    node.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0x4944_0004
}

/// 生成 `InputDropdown` Footer 右侧交互动作按钮子控制节点键。
#[must_use]
pub const fn input_dropdown_footer_action_node(node: u64) -> u64 {
    node.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0x4944_0005
}

/// 生成 `InputDropdown` 第 `index` 行子控制节点键。
#[must_use]
pub const fn input_dropdown_row_node(node: u64, index: usize) -> u64 {
    node.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ (0x4944_1000 + index as u64)
}

/// 生成 `InputDropdown` 第 `index` 行尾部单条移除按钮子控制节点键。
#[must_use]
pub const fn input_dropdown_row_remove_node(node: u64, index: usize) -> u64 {
    node.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ (0x4944_2000 + index as u64)
}

/// 为共享下拉列表单行发射 Win11 Fluent 2 胶囊底板与恒定单槽位左侧 3px 选中指示条。
///
/// 纯鼠标悬停（`hovered && !selected`）仅铺设 [`Token::HOVER`] 浅底，绝不点亮左侧主题色竖条；
/// 指示条严格委托 [`push_selection_indicator`] 恒定发射 1 个图元槽位（支持按压微缩与禁用态）。
///
/// 供 [`emit_input_dropdown_with_shaper`]、`AddressBar` 与 `SearchBox` 统一复用。
pub fn emit_input_dropdown_row_highlight(
    overlay: &mut OverlaySurface,
    row_rect: Rect,
    selected: bool,
    hovered: bool,
    pressed: bool,
    z: u16,
) {
    emit_input_dropdown_row_highlight_with_indicator(
        overlay,
        row_rect,
        selected,
        hovered,
        pressed,
        SelectionIndicatorState::new(selected, pressed, false, false),
        z,
    );
}

/// 为共享下拉列表单行发射胶囊底板与显式状态控制的恒定单槽位左侧选中指示条。
///
/// 支持调用方显式透传禁用态（`0.30` 不透明度并抑制按压微缩）与减弱动效标志。
pub fn emit_input_dropdown_row_highlight_with_indicator(
    overlay: &mut OverlaySurface,
    row_rect: Rect,
    selected: bool,
    hovered: bool,
    pressed: bool,
    indicator: SelectionIndicatorState,
    z: u16,
) {
    emit_input_dropdown_row_highlight_styled(
        overlay,
        row_rect,
        selected,
        hovered,
        pressed,
        indicator,
        z,
        &InputDropdownStyle::default(),
    );
}

/// 使用指定 [`InputDropdownStyle`] 发射行高亮胶囊底板与恒定单槽位左侧强调竖条（ADR-0149）。
#[expect(
    clippy::too_many_arguments,
    reason = "shared styled row highlight emitter preserving constant indicator slot"
)]
pub fn emit_input_dropdown_row_highlight_styled(
    overlay: &mut OverlaySurface,
    row_rect: Rect,
    selected: bool,
    hovered: bool,
    pressed: bool,
    indicator: SelectionIndicatorState,
    z: u16,
    style: &InputDropdownStyle,
) {
    let row_fill = if pressed && !indicator.disabled {
        Token::PRESSED
    } else if selected {
        Token::NAV_SELECTED
    } else if hovered && !indicator.disabled {
        Token::HOVER
    } else {
        Token::NONE
    };
    overlay
        .primitives
        .push(surface(row_rect, style.row_radius, row_fill, z));
    let ind_rect = Rect::new(
        row_rect.origin.x + (style.indicator_offset_x - 2.0).max(0.0),
        row_rect.origin.y,
        row_rect.width(),
        row_rect.height(),
    );
    push_selection_indicator(
        &mut overlay.primitives,
        ind_rect,
        indicator,
        z.saturating_add(1),
    );
}

/// 在一级下拉 [`OverlaySurface`] 底部发射 Win11 Fluent 2 Footer 栏，
/// 并在悬停键盘图标时通过 [`OverlaySurface::nested_popover`] 发射二级快捷键列表浮层。
#[expect(
    clippy::too_many_arguments,
    reason = "shared footer and nested shortcut popover emitter"
)]
pub fn emit_input_dropdown_footer_and_popover_with_shaper<F>(
    node: u64,
    overlay: &mut OverlaySurface,
    popup_rect: Rect,
    footer: &InputDropdownFooter,
    viewport: Rect,
    shortcut_popover: &mut NestedHoverPopoverState,
    out_keyboard_rect: &mut Rect,
    out: &mut WidgetOutput,
    mut shape: F,
) where
    F: FnMut(&str, Vec2, f32) -> Vec<GlyphQuad>,
{
    if !footer.is_active() {
        *out_keyboard_rect = Rect::ZERO;
        shortcut_popover.close();
        return;
    }

    let footer_h = INPUT_DROPDOWN_FOOTER_HEIGHT;
    let divider_y = (popup_rect.max().y - footer_h - INPUT_DROPDOWN_FOOTER_DIVIDER_HEIGHT)
        .max(popup_rect.origin.y);
    let divider_rect = Rect::new(
        popup_rect.origin.x,
        divider_y,
        popup_rect.width(),
        INPUT_DROPDOWN_FOOTER_DIVIDER_HEIGHT,
    );
    overlay
        .primitives
        .push(surface(divider_rect, 0.0, Token::DIVIDER, 2));

    let footer_rect = Rect::new(
        popup_rect.origin.x,
        divider_y + INPUT_DROPDOWN_FOOTER_DIVIDER_HEIGHT,
        popup_rect.width(),
        footer_h,
    );

    let kb_rect = if footer.shortcuts.is_empty() {
        Rect::ZERO
    } else {
        let btn = INPUT_DROPDOWN_KEYBOARD_BUTTON_SIZE;
        Rect::new(
            (footer_rect.max().x - btn - 6.0).max(footer_rect.origin.x + 4.0),
            footer_rect.origin.y + (footer_rect.height() - btn) * 0.5,
            btn,
            btn,
        )
    };
    *out_keyboard_rect = kb_rect;

    let action_rect = footer
        .action_label
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .and_then(|label| {
            let est_w = (estimate_popover_text_width(label, INPUT_DROPDOWN_CAPTION_FONT_SIZE)
                + 16.0)
                .clamp(48.0, (footer_rect.width() * 0.48).max(48.0));
            let right_edge = if kb_rect.is_empty() {
                footer_rect.max().x - 8.0
            } else {
                kb_rect.origin.x - 6.0
            };
            let btn_h = 24.0_f32.min(footer_rect.height() - 4.0).max(16.0);
            let action_x = (right_edge - est_w).max(footer_rect.origin.x + 8.0);
            let action_w = (right_edge - action_x).max(0.0);
            (action_w > 0.0).then(|| {
                let rect = Rect::new(
                    action_x,
                    footer_rect.origin.y + (footer_rect.height() - btn_h) * 0.5,
                    action_w,
                    btn_h,
                );
                overlay.primitives.push(surface(
                    rect,
                    INPUT_DROPDOWN_ROW_RADIUS,
                    Token::CONTROL_FILL,
                    2,
                ));
                let mut label_glyphs = shape(label, Vec2::ZERO, INPUT_DROPDOWN_CAPTION_FONT_SIZE);
                let text_w = glyphs_visual_bounds(&label_glyphs)
                    .map(|b| b.width())
                    .unwrap_or(0.0);
                let text_x = rect.origin.x + ((rect.width() - text_w) * 0.5).max(4.0);
                align_glyphs_left_middle(&mut label_glyphs, text_x, rect);
                if !label_glyphs.is_empty() {
                    emit_glyphs(
                        &label_glyphs,
                        Token::PRIMARY,
                        3,
                        &mut overlay.primitives,
                        &mut overlay.payloads,
                    );
                }
                let action_key = input_dropdown_footer_action_node(node);
                let a11y_name = footer
                    .action_accessible_name
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .unwrap_or(label)
                    .to_owned();
                overlay.with_sub_control(
                    action_key,
                    HitRegion::new(action_key, CONTROL_LAYER, 2, rect)
                        .with_shape(Shape::Rounded {
                            radii: [INPUT_DROPDOWN_ROW_RADIUS; 4],
                            corner_n: 2.0,
                        })
                        .with_cursor(CursorKind::Pointer),
                    A11yNode::new(Role::Button, a11y_name, rect).clickable(),
                    true,
                );
                rect
            })
        });

    // 当 shortcuts 非空时：页脚底栏仅渲染右侧键盘图标，不再绘制 caption，
    // 并委托 ShortcutHintPopover 将 `shortcut_popover_description.or(caption)` 收敛展示至悬停弹窗说明区。
    if !kb_rect.is_empty() {
        let popover_desc = footer.to_shortcut_popover_desc(kb_rect, viewport);
        emit_shortcut_hint_popover_into_overlay_with_shaper(
            input_dropdown_keyboard_node(node),
            input_dropdown_shortcut_popover_key(node),
            overlay,
            &popover_desc,
            shortcut_popover,
            out,
            &mut shape,
        );
    } else {
        shortcut_popover.close();
        // 仅当 shortcuts 为空且存在 caption 时，在页脚截断兜底绘制说明文案。
        if let Some(caption) = footer.caption.as_deref()
            && !caption.is_empty()
        {
            let cap_right = action_rect.map_or(footer_rect.max().x - 12.0, |ar| ar.origin.x - 8.0);
            let max_w = (cap_right - (footer_rect.origin.x + 12.0)).max(0.0);
            let fitted = {
                let mut measure = |s: &str, fs: f32, _w: u16| -> f32 {
                    let q = shape(s, Vec2::ZERO, fs);
                    glyphs_visual_bounds(&q)
                        .map(|b| b.width())
                        .filter(|&w| w > 0.0)
                        .unwrap_or_else(|| estimate_popover_text_width(s, fs))
                };
                ellipsize_text_with_measurer(
                    caption,
                    max_w,
                    INPUT_DROPDOWN_CAPTION_FONT_SIZE,
                    400,
                    &mut measure,
                )
            };
            if !fitted.is_empty() {
                let mut cap_glyphs = shape(&fitted, Vec2::ZERO, INPUT_DROPDOWN_CAPTION_FONT_SIZE);
                align_glyphs_left_middle(&mut cap_glyphs, footer_rect.origin.x + 12.0, footer_rect);
                if !cap_glyphs.is_empty() {
                    emit_glyphs(
                        &cap_glyphs,
                        Token::TEXT_SECONDARY,
                        3,
                        &mut overlay.primitives,
                        &mut overlay.payloads,
                    );
                }
            }
        }
    }
}

/// 发射共享 Win11 Fluent 2 输入下拉浮层（无文本塑形回调版本）。
#[must_use]
pub fn emit_input_dropdown(
    node: u64,
    desc: &InputDropdownDesc,
    state: &mut InputDropdownState,
) -> WidgetOutput {
    emit_input_dropdown_with_shaper(node, desc, state, |_, _, _| Vec::new())
}

/// 发射共享 Win11 Fluent 2 输入下拉浮层（含外部文本字形塑形回调）。
#[must_use]
pub fn emit_input_dropdown_with_shaper<F>(
    node: u64,
    desc: &InputDropdownDesc,
    state: &mut InputDropdownState,
    mut shape: F,
) -> WidgetOutput
where
    F: FnMut(&str, Vec2, f32) -> Vec<GlyphQuad>,
{
    let mut out = WidgetOutput::default();
    if !state.open {
        state.popup_rect = Rect::ZERO;
        state.footer_keyboard_rect = Rect::ZERO;
        state.shortcut_popover.close();
        return out;
    }

    let layout = compute_input_dropdown_layout(desc);
    state.popup_rect = layout.popup_rect;
    state.selected_index = desc.selected_index.or(state.selected_index);
    state.hovered_index = desc.hovered_index.or(state.hovered_index);

    let overlay_key = input_dropdown_overlay_key(node);
    let effective_override = desc
        .surface_override
        .or(desc.style.surface_override)
        .or_else(|| {
            (matches!(desc.style.acrylic_preset, AcrylicPreset::Solid)
                || desc.style.blur_radius <= 0.0)
                .then_some(SurfaceOverride::Style(SurfaceStyle::Solid))
        });
    let chrome = SurfaceChrome::overlay(layout.popup_rect, 0)
        .with_node(overlay_key)
        .with_radius(desc.style.corner_radius)
        .with_shadow(desc.style.shadow_blur)
        .with_override_opt(effective_override);
    let mut overlay = OverlaySurface::popover(overlay_key, layout.popup_rect)
        .with_surface_chrome(chrome)
        .with_motion(crate::overlay::OverlayMotionKind::PopupSlide)
        .with_placement(layout.chosen_placement);
    overlay.hits.push(
        HitRegion::new(overlay_key, CONTROL_LAYER, 0, layout.popup_rect)
            .with_cursor(CursorKind::Default),
    );

    // 显式声明 ScrollPersistence::Ephemeral（ADR-0062）。
    let vwin = FixedRowVirtualWindow::new(
        layout.list_viewport,
        desc.row_height,
        desc.items.len(),
        state.scroll_offset,
    );
    state.scroll_offset = vwin.scroll_y;
    vwin.register_ephemeral_scroll(input_dropdown_scroll_node(node), &mut out);

    let list_clip_idx = vwin.push_viewport_clip(&mut overlay);
    let list_prim_start = overlay.primitives.len();
    let list_icon_start = overlay.icons.len();

    let effective_selected = desc.selected_index.or(state.selected_index);
    let effective_hovered = desc.hovered_index.or(state.hovered_index);

    for idx in vwin.visible_range() {
        let Some(item) = desc.items.get(idx) else {
            continue;
        };
        let base_row_rect = vwin.row_rect_with_height(idx, (desc.row_height - 2.0).max(1.0));
        if !vwin.is_row_visible(base_row_rect) {
            continue;
        }
        let inset_x = desc.style.row_inset_x.max(0.0);
        let row_rect = Rect::new(
            base_row_rect.origin.x + inset_x,
            base_row_rect.origin.y,
            (base_row_rect.width() - inset_x * 2.0).max(1.0),
            base_row_rect.height(),
        );
        let is_selected_item = effective_selected == Some(idx);
        let is_selected = item.enabled && is_selected_item;
        let is_hovered = item.enabled && effective_hovered == Some(idx);
        let row_prim_idx = overlay.primitives.len();
        emit_input_dropdown_row_highlight_styled(
            &mut overlay,
            row_rect,
            is_selected_item,
            is_hovered,
            false,
            SelectionIndicatorState::new(is_selected_item, false, !item.enabled, false),
            1,
            &desc.style,
        );
        let row_radii = concentric_inner_radii(
            [
                layout.popup_rect.origin.x,
                layout.popup_rect.origin.y,
                layout.popup_rect.width(),
                layout.popup_rect.height(),
            ],
            [desc.style.corner_radius; 4],
            [
                row_rect.origin.x,
                row_rect.origin.y,
                row_rect.width(),
                row_rect.height(),
            ],
            [desc.style.row_radius; 4],
        );
        if let Some(row_prim) = overlay.primitives.get_mut(row_prim_idx) {
            row_prim.corner_radii = f16::pack_radii(row_radii);
        }
        overlay.mark_concentric_primitive(row_prim_idx, [desc.style.row_radius; 4]);

        let content_pad_x = desc.style.content_padding_x.max(4.0);
        let mut text_left = row_rect.origin.x + content_pad_x;
        if desc.show_leading_icons && item.leading_icon != WidgetIcon::None {
            let icon_rect = Rect::new(
                text_left,
                row_rect.origin.y + (row_rect.height() - 16.0) * 0.5,
                16.0,
                16.0,
            );
            push_widget_icon_command(
                &item.leading_icon,
                icon_rect,
                16.0,
                if item.enabled {
                    Token::TEXT_SECONDARY
                } else {
                    Token::TEXT_DISABLED
                },
                !item.enabled,
                2,
                &mut overlay.icons,
            );
            text_left += 24.0;
        }

        let remove_rect = (item.removable && item.enabled).then(|| {
            let btn = 22.0_f32.min(row_rect.height() - 4.0).max(16.0);
            Rect::new(
                (row_rect.max().x - content_pad_x - btn).max(text_left),
                row_rect.origin.y + (row_rect.height() - btn) * 0.5,
                btn,
                btn,
            )
        });
        let inner_right = match remove_rect {
            Some(rr) => (rr.origin.x - 4.0).max(text_left),
            None => (row_rect.max().x - content_pad_x).max(text_left),
        };
        let inner_avail_w = (inner_right - text_left).max(0.0);
        let trailing_gap = desc.style.trailing_gap.max(4.0);

        let mut measure_width = |s: &str, font_size: f32, _weight: u16| -> f32 {
            let g = shape(s, Vec2::ZERO, font_size);
            glyphs_visual_bounds(&g)
                .map(|b| b.width().max(0.0))
                .unwrap_or_else(|| estimate_popover_text_width(s, font_size))
        };

        let trailing_layout = item
            .trailing_text
            .as_deref()
            .filter(|s| !s.is_empty() && inner_avail_w > trailing_gap + 24.0)
            .map(|trailing| {
                let max_trailing_w = (inner_avail_w * 0.42).max(24.0);
                let display_trailing = ellipsize_text_with_measurer(
                    trailing,
                    max_trailing_w,
                    desc.style.caption_font_size,
                    400,
                    &mut measure_width,
                );
                let trailing_w =
                    measure_width(&display_trailing, desc.style.caption_font_size, 400)
                        .min(max_trailing_w);
                let tx = (inner_right - trailing_w).max(text_left + trailing_gap);
                (display_trailing, tx)
            });

        let label_max_w = match &trailing_layout {
            Some((_, tx)) => (*tx - trailing_gap - text_left).max(0.0),
            None => inner_avail_w,
        };
        let display_label = if label_max_w > 0.0 {
            ellipsize_text_with_measurer(
                &item.label,
                label_max_w,
                desc.style.body_font_size,
                400,
                &mut measure_width,
            )
        } else {
            String::new()
        };

        let label_y = row_rect.origin.y + (row_rect.height() - desc.style.body_font_size) * 0.5;
        let label_glyphs = shape(
            &display_label,
            Vec2::new(text_left, label_y),
            desc.style.body_font_size,
        );
        if !label_glyphs.is_empty() {
            emit_glyphs(
                &label_glyphs,
                if item.enabled {
                    Token::TEXT_PRIMARY
                } else {
                    Token::TEXT_DISABLED
                },
                2,
                &mut overlay.primitives,
                &mut overlay.payloads,
            );
        }

        if let Some((display_trailing, tx)) = trailing_layout {
            if !display_trailing.is_empty() {
                let ty =
                    row_rect.origin.y + (row_rect.height() - desc.style.caption_font_size) * 0.5;
                let trailing_glyphs = shape(
                    &display_trailing,
                    Vec2::new(tx, ty),
                    desc.style.caption_font_size,
                );
                if !trailing_glyphs.is_empty() {
                    emit_glyphs(
                        &trailing_glyphs,
                        Token::TEXT_SECONDARY,
                        2,
                        &mut overlay.primitives,
                        &mut overlay.payloads,
                    );
                }
            }
        }

        let row_key = input_dropdown_row_node(node, idx);
        let mut row_a11y = A11yNode::new(Role::ListItem, item.label.clone(), row_rect)
            .clickable()
            .disabled(!item.enabled);
        row_a11y.selected = is_selected;
        overlay.with_sub_control(
            row_key,
            HitRegion::new(row_key, CONTROL_LAYER, 1, row_rect)
                .with_shape(Shape::Rounded {
                    radii: [desc.style.row_radius; 4],
                    corner_n: 2.0,
                })
                .with_cursor(if item.enabled {
                    CursorKind::Pointer
                } else {
                    CursorKind::Default
                }),
            row_a11y,
            item.enabled,
        );
        if let Some(rr) = remove_rect {
            let icon_size = 12.0;
            let icon_rect = Rect::new(
                rr.origin.x + (rr.width() - icon_size) * 0.5,
                rr.origin.y + (rr.height() - icon_size) * 0.5,
                icon_size,
                icon_size,
            );
            push_widget_icon_command(
                &WidgetIcon::from(unbound_icons::FluentIcon::Close),
                icon_rect,
                icon_size,
                Token::TEXT_SECONDARY,
                false,
                2,
                &mut overlay.icons,
            );
            let remove_key = input_dropdown_row_remove_node(node, idx);
            let remove_name = item
                .remove_accessible_name
                .clone()
                .unwrap_or_else(|| "Remove".to_owned());
            overlay.with_sub_control(
                remove_key,
                HitRegion::new(remove_key, CONTROL_LAYER, 2, rr)
                    .with_shape(Shape::Rounded {
                        radii: [desc.style.row_radius; 4],
                        corner_n: 2.0,
                    })
                    .with_cursor(CursorKind::Pointer),
                A11yNode::new(Role::Button, remove_name, rr).clickable(),
                true,
            );
        }
    }

    vwin.apply_viewport_clip(&mut overlay, list_prim_start, list_clip_idx);
    if let Some(icons) = overlay.icons.get_mut(list_icon_start..) {
        for cmd in icons {
            if cmd.clip_idx == unbound_gpu::CLIP_NONE {
                cmd.clip_idx = list_clip_idx;
            }
        }
    }

    if let Some(footer) = desc.footer.as_ref() {
        emit_input_dropdown_footer_and_popover_with_shaper(
            node,
            &mut overlay,
            layout.popup_rect,
            footer,
            desc.viewport_rect,
            &mut state.shortcut_popover,
            &mut state.footer_keyboard_rect,
            &mut out,
            &mut shape,
        );
    } else {
        state.footer_keyboard_rect = Rect::ZERO;
        state.shortcut_popover.close();
    }

    let mut list_a11y = A11yNode::new(Role::ListBox, "Dropdown suggestions", layout.popup_rect);
    list_a11y.expanded = Some(true);
    overlay.a11y.push((overlay_key, list_a11y));
    out.overlays.insert(0, overlay);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use unbound_icons::{FluentIcon, IconSource};

    fn sample_items() -> Vec<InputDropdownItem> {
        vec![
            InputDropdownItem::new("item-0", "Documents").with_leading_icon(FluentIcon::Folder),
            InputDropdownItem::new("item-1", "Downloads").with_leading_icon(FluentIcon::Search),
        ]
    }

    fn sample_footer(visible: bool) -> InputDropdownFooter {
        InputDropdownFooter::new()
            .with_visible(visible)
            .with_caption("2 results")
            .with_shortcut_popover_title("Shortcuts")
            .with_shortcuts(vec![
                InputDropdownShortcutItem::new("Navigate", "Up+Down"),
                InputDropdownShortcutItem::new("Confirm", "Enter"),
            ])
    }

    #[test]
    fn input_dropdown_respects_leading_icon_toggle_and_footer_visibility() {
        let anchor = Rect::new(40.0, 40.0, 320.0, 32.0);
        let viewport = Rect::new(0.0, 0.0, 1280.0, 720.0);

        // 1. 开启前置图标 + 开启 Footer：应渲染 2 个条目图标 + 1 个键盘图标，且布局包含 Footer。
        let desc_with = InputDropdownDesc::new(anchor, viewport)
            .with_items(sample_items())
            .with_show_leading_icons(true)
            .with_selected_index(Some(0))
            .with_footer(sample_footer(true));
        let mut state = InputDropdownState {
            open: true,
            ..InputDropdownState::new()
        };
        let out_with = emit_input_dropdown(100, &desc_with, &mut state);
        assert_eq!(out_with.overlays.len(), 1);
        assert_eq!(out_with.overlays[0].icons.len(), 3);
        assert!(!state.footer_keyboard_rect.is_empty());

        // 2. 关闭前置图标 + 运行时关闭 Footer（visible = false）：零图标发射且键盘热区清零。
        let desc_without = InputDropdownDesc::new(anchor, viewport)
            .with_items(sample_items())
            .with_show_leading_icons(false)
            .with_footer(sample_footer(false));
        let out_without = emit_input_dropdown(100, &desc_without, &mut state);
        assert_eq!(out_without.overlays.len(), 1);
        assert_eq!(out_without.overlays[0].icons.len(), 0);
        assert!(state.footer_keyboard_rect.is_empty());
    }

    #[test]
    fn input_dropdown_emits_nested_popover_for_hovered_keyboard_shortcuts() {
        let anchor = Rect::new(40.0, 40.0, 320.0, 32.0);
        let viewport = Rect::new(0.0, 0.0, 1280.0, 720.0);
        let desc = InputDropdownDesc::new(anchor, viewport)
            .with_items(sample_items())
            .with_footer(sample_footer(true));
        let mut state = InputDropdownState {
            open: true,
            ..InputDropdownState::new()
        };

        // 首帧建立几何后悬停键盘图标，触发二级快捷键浮层。
        let _ = emit_input_dropdown(200, &desc, &mut state);
        let kb_center = state.footer_keyboard_rect.center();
        assert!(state.update_pointer(kb_center, 1000));
        assert!(state.shortcut_popover.open);

        let out = emit_input_dropdown(200, &desc, &mut state);
        assert_eq!(out.overlays.len(), 2);
        assert_eq!(out.overlays[0].nested_level, 0);
        assert_eq!(out.overlays[1].nested_level, 1);
        assert!(viewport.contains_rect(&out.overlays[1].bounds));
        assert!(state.owns_point(out.overlays[1].bounds.center()));
        // 迁移至 ShortcutHint(Plain) 后，既无 3D 底托也无 CONTROL_STROKE 键帽描边。
        assert_eq!(
            desc.footer
                .as_ref()
                .expect("footer")
                .to_shortcut_popover_desc(state.footer_keyboard_rect, viewport)
                .kbd_variant,
            crate::kbd::KbdVariant::Plain,
            "InputDropdown shortcut popover must default to Plain variant"
        );
        assert!(
            !out.overlays[1]
                .primitives
                .iter()
                .any(|p| p.fill_token_or_uv == u32::from(Token::CONTROL_STROKE_STRONG.raw())),
            "InputDropdown shortcut popover must use Plain ShortcutHint without CONTROL_STROKE_STRONG 3D base"
        );
        assert!(
            !out.overlays[1]
                .primitives
                .iter()
                .any(|p| p.border_token_or_tex == u32::from(Token::CONTROL_STROKE.raw())),
            "InputDropdown shortcut popover must emit Plain shortcuts without CONTROL_STROKE keycap borders"
        );
    }

    #[test]
    fn input_dropdown_emits_fluent_color_and_duotone_leading_icons_with_stable_shape() {
        use unbound_gpu::data::PrimType;
        use unbound_icons::{DuotonePreset, FluentColorIcon, IconAtlas};

        use crate::icon_renderer::IconEmitContext;

        let items = vec![
            InputDropdownItem::new("c0", "Folder").with_leading_icon(FluentColorIcon::Folder),
            InputDropdownItem::new("c1", "Pane").with_leading_icon(DuotonePreset::NavigationPane),
            InputDropdownItem::new("c2", "Disabled")
                .with_leading_icon(FluentColorIcon::Settings)
                .with_enabled(false),
        ];
        let base_desc = InputDropdownDesc::new(
            Rect::new(0.0, 0.0, 280.0, 32.0),
            Rect::new(0.0, 0.0, 800.0, 600.0),
        )
        .with_items(items)
        .with_show_leading_icons(true);

        let mut atlas = IconAtlas::new();
        atlas.begin_frame(1);
        let mut icon_counts = Vec::new();
        let mut prim_counts = Vec::new();

        for selected in [None, Some(0), Some(1)] {
            for hovered in [None, Some(0), Some(1), Some(2)] {
                let desc = base_desc
                    .clone()
                    .with_selected_index(selected)
                    .with_hovered_index(hovered);
                let mut state = InputDropdownState {
                    open: true,
                    ..InputDropdownState::new()
                };
                let mut out = emit_input_dropdown(500, &desc, &mut state);
                let ov = &out.overlays[0];
                let raw_prim_len = ov.primitives.len();
                icon_counts.push(ov.icons.len());
                assert_eq!(ov.icons.len(), 3);
                assert_eq!(
                    ov.icons[0].source,
                    IconSource::fluent_color(FluentColorIcon::Folder)
                );
                assert_eq!(
                    ov.icons[1].source,
                    IconSource::duotone(DuotonePreset::NavigationPane)
                );
                assert!(ov.icons[2].options.disabled);

                IconEmitContext::new(&mut atlas, 1.0).resolve_widget_output(
                    &mut out,
                    &mut vec![unbound_gpu::data::GpuTransform::IDENTITY],
                );
                let resolved_ov = &out.overlays[0];
                prim_counts.push(resolved_ov.primitives.len() - raw_prim_len);
                let image_count = resolved_ov
                    .primitives
                    .iter()
                    .filter(|p| p.prim_type() == PrimType::Image)
                    .count();
                assert_eq!(image_count, 2);
            }
        }
        assert!(icon_counts.iter().all(|&c| c == 3));
        assert!(prim_counts.iter().all(|&c| c == 4));
    }

    #[test]
    fn input_dropdown_clamps_visible_rows_and_height_with_max_visible_rows() {
        let anchor = Rect::new(40.0, 40.0, 320.0, 32.0);
        let viewport = Rect::new(0.0, 0.0, 1280.0, 720.0);
        let items: Vec<InputDropdownItem> = (0..10)
            .map(|idx| InputDropdownItem::new(format!("item-{idx}"), format!("Item {idx}")))
            .collect();

        // 1. 限制最多 4 行：视口高度严格等于 4 * row_height，远小于未限制时的 10 行高度。
        let unbounded = InputDropdownDesc::new(anchor, viewport).with_items(items.clone());
        let bounded = unbounded.clone().with_max_visible_rows(4);
        let unbounded_layout = compute_input_dropdown_layout(&unbounded);
        let bounded_layout = compute_input_dropdown_layout(&bounded);
        assert_eq!(bounded.max_visible_rows, Some(4));
        assert!(
            (bounded_layout.list_viewport.height() - INPUT_DROPDOWN_DEFAULT_ROW_HEIGHT * 4.0).abs()
                < 1e-3
        );
        assert!(bounded_layout.popup_rect.height() < unbounded_layout.popup_rect.height());

        // 2. 边界值 0 与 1 均安全钳制为 1 行高度，不发生 panic 或零高坍缩。
        for edge_limit in [0usize, 1usize] {
            let edge_desc = unbounded.clone().with_max_visible_rows(edge_limit);
            let edge_layout = compute_input_dropdown_layout(&edge_desc);
            assert!(
                (edge_layout.list_viewport.height() - INPUT_DROPDOWN_DEFAULT_ROW_HEIGHT).abs()
                    < 1e-3
            );
            let mut state = InputDropdownState {
                open: true,
                ..InputDropdownState::new()
            };
            let out = emit_input_dropdown(600 + edge_limit as u64, &edge_desc, &mut state);
            assert_eq!(out.overlays.len(), 1);
            assert!(!state.popup_rect.is_empty());
        }

        // 3. 上限大于实际条目数时按实际条目数展开，不虚增空白行。
        let short_items = vec![
            InputDropdownItem::new("a", "Alpha"),
            InputDropdownItem::new("b", "Beta"),
        ];
        let short_desc = InputDropdownDesc::new(anchor, viewport)
            .with_items(short_items)
            .with_max_visible_rows(8);
        let short_layout = compute_input_dropdown_layout(&short_desc);
        assert!(
            (short_layout.list_viewport.height() - INPUT_DROPDOWN_DEFAULT_ROW_HEIGHT * 2.0).abs()
                < 1e-3
        );
    }

    #[test]
    fn input_dropdown_footer_omits_caption_when_shortcuts_exist_and_keeps_fallback_when_empty() {
        let anchor = Rect::new(40.0, 40.0, 320.0, 32.0);
        let viewport = Rect::new(0.0, 0.0, 1280.0, 720.0);

        // 1. 有快捷键时：布局不再分配 footer_caption_rect，页脚底栏仅绘制键盘图标。
        let desc_with_shortcuts = InputDropdownDesc::new(anchor, viewport)
            .with_items(sample_items())
            .with_footer(
                InputDropdownFooter::new()
                    .with_caption("Fallback caption")
                    .with_shortcut_popover_description("Explicit popover description")
                    .with_shortcuts(vec![InputDropdownShortcutItem::new("Confirm", "Enter")]),
            );
        let layout_with = compute_input_dropdown_layout(&desc_with_shortcuts);
        assert!(layout_with.footer_caption_rect.is_none());
        assert!(layout_with.footer_keyboard_rect.is_some());
        assert_eq!(
            desc_with_shortcuts
                .footer
                .as_ref()
                .and_then(InputDropdownFooter::effective_shortcut_popover_description),
            Some("Explicit popover description")
        );

        let mut state = InputDropdownState {
            open: true,
            ..InputDropdownState::new()
        };
        let mut shaped_when_closed = Vec::new();
        let _ =
            emit_input_dropdown_with_shaper(700, &desc_with_shortcuts, &mut state, |t, _, _| {
                shaped_when_closed.push(t.to_owned());
                Vec::new()
            });
        assert!(!shaped_when_closed.iter().any(|t| t == "Fallback caption"));

        // 2. 无快捷键时：保留 footer_caption_rect 并兜底绘制 caption。
        let desc_caption_only = InputDropdownDesc::new(anchor, viewport)
            .with_items(sample_items())
            .with_footer(InputDropdownFooter::new().with_caption("Caption only footer"));
        let layout_only = compute_input_dropdown_layout(&desc_caption_only);
        assert!(layout_only.footer_caption_rect.is_some());
        assert!(layout_only.footer_keyboard_rect.is_none());
        let mut shaped_only = Vec::new();
        let _ = emit_input_dropdown_with_shaper(701, &desc_caption_only, &mut state, |t, _, _| {
            shaped_only.push(t.to_owned());
            Vec::new()
        });
        assert!(shaped_only.iter().any(|t| t == "Caption only footer"));
    }

    #[test]
    fn flip_kernel_enforces_four_overlay_suppression_contracts_and_real_geometry() {
        let viewport = Rect::new(0.0, 0.0, 640.0, 320.0);
        // 将锚点放在视口底部以验证向上翻转（flip-up）与滚动偏移真实几何
        let bottom_anchor = Rect::new(40.0, 270.0, 280.0, 32.0);
        let items = vec![
            InputDropdownItem::new("id-alpha", "Alpha"),
            InputDropdownItem::new("id-beta", "Beta"),
            InputDropdownItem::new("id-gamma", "Gamma"),
            InputDropdownItem::new("id-delta", "Delta"),
            InputDropdownItem::new("id-epsilon", "Epsilon"),
        ];
        let desc = InputDropdownDesc::new(bottom_anchor, viewport)
            .with_items(items.clone())
            .with_max_visible_rows(3);
        let mut state = InputDropdownState {
            open: true,
            scroll_offset: 36.0,
            ..InputDropdownState::new()
        };

        let layout = compute_input_dropdown_layout(&desc);
        assert!(
            layout.popup_rect.max().y <= bottom_anchor.origin.y + 1.0,
            "popup near bottom edge should flip upward"
        );
        let ov_snap = desc
            .overlay_layout_transition_snapshot(901, &state, 1)
            .expect("open dropdown should emit overlay snapshot");
        assert_eq!(ov_snap.overlay_key, input_dropdown_overlay_key(901));
        assert_eq!(ov_snap.clip_rect, layout.list_viewport);
        assert_eq!(ov_snap.dataset_epoch, 1);
        assert!((ov_snap.snapshot.scroll_offset.y - 36.0).abs() < 1e-3);
        assert_eq!(ov_snap.snapshot.items.len(), 5);
        // 第一条在滚动 36dp 后位于视口外，第二条可见
        assert!(!ov_snap.snapshot.items[0].visible);
        assert!(ov_snap.snapshot.items[1].visible);

        // 验证 4 条浮层边界抑制契约
        let policy = MotionPolicy::normal();
        let mut kernel = InputDropdownFlipKernel::new();
        state.scroll_offset = 0.0;
        let desc_top = InputDropdownDesc::new(Rect::new(40.0, 40.0, 280.0, 32.0), viewport)
            .with_items(items.clone());
        let snap_open = desc_top.layout_transition_snapshot(&state);

        // 1. closed -> open 首帧强制 0ms 静默基线，由 overlay_motion 独占进场
        assert!(!kernel.reconcile(true, Some(&snap_open), 1, false, policy));
        assert!(kernel.was_suppressed());
        assert!(!kernel.is_animating());

        // 2. 同 epoch 内过滤并重排：触发 FLIP 与 Ghost 退场
        let filtered_desc = InputDropdownDesc::new(Rect::new(40.0, 40.0, 280.0, 32.0), viewport)
            .with_items(vec![items[2].clone(), items[0].clone()]);
        let snap_filtered = filtered_desc.layout_transition_snapshot(&state);
        assert!(kernel.reconcile(true, Some(&snap_filtered), 1, false, policy));
        assert!(kernel.is_animating());
        assert!(kernel.active_item_count() > 0);
        assert!(kernel.exiting_item_count() > 0);

        // 3. 切换分段/模式变更 dataset_epoch：0ms 瞬切并清空退场
        assert!(!kernel.reconcile(true, Some(&snap_open), 2, false, policy));
        assert!(kernel.was_suppressed());
        assert!(!kernel.is_animating());
        assert_eq!(kernel.exiting_item_count(), 0);

        // 再触发一次活跃动画后关闭：open -> closed 即时清场，重开首帧仍 0ms 静默
        assert!(kernel.reconcile(true, Some(&snap_filtered), 2, false, policy));
        assert!(kernel.is_animating());
        assert!(!kernel.reconcile(false, None, 2, false, policy));
        assert!(!kernel.is_animating());
        assert_eq!(kernel.exiting_item_count(), 0);

        // 重开首帧再次 0ms 静默，无残影
        assert!(!kernel.reconcile(true, Some(&snap_open), 2, false, policy));
        assert!(kernel.was_suppressed());
        assert!(!kernel.is_animating());
    }

    #[test]
    fn row_highlight_suppresses_hover_pill_and_keeps_constant_slot_with_pressed_and_disabled() {
        let row = Rect::new(10.0, 20.0, 220.0, 32.0);
        let new_ov = || OverlaySurface::popover(1, Rect::new(0.0, 0.0, 240.0, 100.0));

        // 1. 纯悬停：仅铺 Token::HOVER，不点亮左侧主题色竖条（opacity == 0.0）
        let mut hover_ov = new_ov();
        emit_input_dropdown_row_highlight(&mut hover_ov, row, false, true, false, 1);
        assert_eq!(hover_ov.primitives.len(), 2);
        assert_eq!(
            hover_ov.primitives[0].fill_token_or_uv,
            u32::from(Token::HOVER.raw())
        );
        assert_eq!(
            hover_ov.primitives[1].fill_token_or_uv,
            u32::from(Token::PRIMARY.raw())
        );
        assert_eq!(hover_ov.primitives[1].opacity(), 0.0);

        // 2. 选中态：Token::NAV_SELECTED + 3x16px 可见指示条
        let mut sel_ov = new_ov();
        emit_input_dropdown_row_highlight(&mut sel_ov, row, true, false, false, 1);
        assert_eq!(sel_ov.primitives.len(), 2);
        assert_eq!(
            sel_ov.primitives[0].fill_token_or_uv,
            u32::from(Token::NAV_SELECTED.raw())
        );
        assert!((sel_ov.primitives[1].opacity() - 1.0).abs() < 0.01);
        assert!((sel_ov.primitives[1].size[0] - 3.0).abs() < 1e-4);
        assert!((sel_ov.primitives[1].size[1] - 16.0).abs() < 1e-4);

        // 3. 选中按压态：触发 16 -> 10px 微缩
        let mut pressed_ov = new_ov();
        emit_input_dropdown_row_highlight(&mut pressed_ov, row, true, true, true, 1);
        assert_eq!(pressed_ov.primitives.len(), 2);
        assert!((pressed_ov.primitives[1].opacity() - 1.0).abs() < 0.01);
        assert!((pressed_ov.primitives[1].size[1] - 10.0).abs() < 1e-4);

        // 4. 禁用且选中态：0.30 不透明度且抑制按压微缩
        let mut disabled_ov = new_ov();
        emit_input_dropdown_row_highlight_with_indicator(
            &mut disabled_ov,
            row,
            true,
            true,
            true,
            SelectionIndicatorState::new(true, true, true, false),
            1,
        );
        assert_eq!(disabled_ov.primitives.len(), 2);
        assert_eq!(
            disabled_ov.primitives[0].fill_token_or_uv,
            u32::from(Token::NAV_SELECTED.raw())
        );
        assert!((disabled_ov.primitives[1].opacity() - 0.30).abs() < 0.01);
        assert!((disabled_ov.primitives[1].size[1] - 16.0).abs() < 1e-4);
    }

    #[test]
    fn density_presets_configure_row_height_and_spacing_insets() {
        let viewport = Rect::new(0.0, 0.0, 1280.0, 720.0);
        let anchor = Rect::new(40.0, 40.0, 260.0, 32.0);
        let compact =
            InputDropdownDesc::new(anchor, viewport).with_density(InputDropdownDensity::Compact);
        let comfortable = InputDropdownDesc::new(anchor, viewport)
            .with_density(InputDropdownDensity::Comfortable);
        assert_eq!(compact.row_height, 32.0);
        assert_eq!(compact.style.padding, 3.0);
        assert_eq!(compact.style.row_inset_x, 0.0);
        assert_eq!(comfortable.row_height, 40.0);
        assert_eq!(comfortable.style.padding, 4.0);
        assert_eq!(comfortable.style.row_inset_x, 1.0);
        assert!(
            compact.style.padding + compact.style.row_inset_x < compact.style.corner_radius,
            "compact horizontal gap must stay below overlay radius"
        );
        assert!(
            comfortable.style.padding + comfortable.style.row_inset_x
                < comfortable.style.corner_radius,
            "comfortable horizontal gap must stay below overlay radius"
        );
        assert!(comfortable.style.trailing_gap > compact.style.trailing_gap);
    }

    #[test]
    fn cjk_label_and_trailing_text_never_overlap_or_clip_outside_row() {
        let viewport = Rect::new(0.0, 0.0, 1280.0, 720.0);
        let anchor = Rect::new(20.0, 20.0, 236.0, 32.0);
        let desc = InputDropdownDesc::new(anchor, viewport)
            .with_density(InputDropdownDensity::Comfortable)
            .with_show_leading_icons(true)
            .with_selected_index(Some(0))
            .with_items(vec![
                InputDropdownItem::new("webview", "内嵌 WebView 网页渲染") // lang-ok: CJK width test fixture
                    .with_leading_icon(WidgetIcon::from(unbound_icons::FluentIcon::Shield))
                    .with_trailing_text("隐私与安全"), // lang-ok: CJK width test fixture
            ]);
        let mut state = InputDropdownState::new();
        state.open = true;

        let mut shaped_calls: Vec<(String, f32, f32)> = Vec::new();
        let out = emit_input_dropdown_with_shaper(42, &desc, &mut state, |s, origin, size| {
            // 模拟真实 CJK 全角字宽（每个字符约 size 逻辑像素宽）
            let mut quads = Vec::new();
            let mut x = origin.x;
            for _ in s.chars() {
                quads.push(GlyphQuad {
                    rect: Rect::new(x, origin.y, size, size),
                    uv: [0.0, 0.0, 1.0, 1.0],
                    layer: 0,
                    color: false,
                    msdf: false,
                    phase: 0,
                });
                x += size;
            }
            if origin.x > 0.0 {
                shaped_calls.push((s.to_owned(), origin.x, x));
            }
            quads
        });

        assert!(!out.overlays.is_empty());
        assert!(shaped_calls.len() >= 2, "expected label and trailing draws");
        let (label_text, _label_l, label_r) = &shaped_calls[shaped_calls.len() - 2];
        let (trailing_text, trailing_l, trailing_r) = &shaped_calls[shaped_calls.len() - 1];
        assert!(
            *label_r + desc.style.trailing_gap <= *trailing_l + 0.5,
            "label ({label_text:?} right={label_r}) collided with trailing ({trailing_text:?} left={trailing_l})"
        );
        assert!(
            *trailing_r <= state.popup_rect.max().x + 0.5,
            "trailing ({trailing_text:?} right={trailing_r}) exceeded popup right ({})",
            state.popup_rect.max().x
        );
    }

    #[test]
    fn removable_items_and_footer_action_emit_distinct_button_sub_controls() {
        let anchor = Rect::new(20.0, 20.0, 320.0, 32.0);
        let viewport = Rect::new(0.0, 0.0, 1280.0, 720.0);
        let desc = InputDropdownDesc::new(anchor, viewport)
            .with_items(vec![
                InputDropdownItem::new("h0", r"C:\Projects\Alpha")
                    .with_removable(true)
                    .with_remove_accessible_name("Remove from history"),
            ])
            .with_footer(
                InputDropdownFooter::new()
                    .with_caption("History cleared")
                    .with_action_label("Clear all")
                    .with_action_accessible_name("Clear all"),
            );
        let layout = compute_input_dropdown_layout(&desc);
        assert!(layout.footer_action_rect.is_some());
        assert!(layout.footer_caption_rect.is_some());

        let mut state = InputDropdownState {
            open: true,
            ..InputDropdownState::new()
        };
        let out = emit_input_dropdown(88, &desc, &mut state);
        let ov = &out.overlays[0];
        let remove_key = input_dropdown_row_remove_node(88, 0);
        let footer_action_key = input_dropdown_footer_action_node(88);
        assert!(ov.hits.iter().any(|h| h.node == remove_key && h.z == 2));
        assert!(
            ov.hits
                .iter()
                .any(|h| h.node == footer_action_key && h.z == 2)
        );
        assert!(
            ov.a11y
                .iter()
                .any(|(k, n)| *k == remove_key && n.role == Role::Button)
        );
        assert!(
            ov.a11y
                .iter()
                .any(|(k, n)| *k == footer_action_key && n.role == Role::Button)
        );
    }

    #[test]
    fn narrow_anchor_expands_to_min_panel_width_and_clamps_to_viewport() {
        let viewport = Rect::new(0.0, 0.0, 1280.0, 800.0);
        let sidebar_anchor = Rect::new(12.0, 62.0, 236.0, 32.0);
        let desc = InputDropdownDesc::new(sidebar_anchor, viewport)
            .with_min_panel_width(360.0)
            .with_items(vec![InputDropdownItem::new("item0", "Appearance")]);
        let layout = compute_input_dropdown_layout(&desc);
        assert!(
            (layout.popup_rect.width() - 360.0).abs() <= 0.5,
            "narrow anchor (236px) with min_panel_width=360 should expand to 360px, got {}",
            layout.popup_rect.width()
        );
        assert!(
            (layout.popup_rect.origin.x - 12.0).abs() <= 0.5,
            "left edge should stay aligned with sidebar anchor x=12, got {}",
            layout.popup_rect.origin.x
        );
        assert!(
            layout.popup_rect.max().x <= viewport.max().x - TOOLTIP_VIEWPORT_MARGIN + 0.5,
            "expanded popup must stay inside viewport right margin"
        );

        // 锚点贴近视口右缘时，360px 面板必须向内钳制不越界。
        let right_edge_anchor = Rect::new(1020.0, 62.0, 236.0, 32.0);
        let edge_desc = InputDropdownDesc::new(right_edge_anchor, viewport)
            .with_min_panel_width(360.0)
            .with_items(vec![InputDropdownItem::new("item0", "Appearance")]);
        let edge_layout = compute_input_dropdown_layout(&edge_desc);
        assert!(
            (edge_layout.popup_rect.width() - 360.0).abs() <= 0.5,
            "right-edge clamped popup should preserve 360px width when viewport allows, got {}",
            edge_layout.popup_rect.width()
        );
        assert!(
            edge_layout.popup_rect.max().x <= viewport.max().x - TOOLTIP_VIEWPORT_MARGIN + 0.5,
            "right-edge popup must not exceed viewport right margin, max_x={}",
            edge_layout.popup_rect.max().x
        );
        assert!(
            edge_layout.popup_rect.origin.x >= TOOLTIP_VIEWPORT_MARGIN - 0.5,
            "right-edge popup must not exceed viewport left margin"
        );

        // 非正或非有限 min_panel_width 回退到 200.0 兜底，不破坏既有行为。
        for invalid in [0.0, -50.0, f32::NAN, f32::INFINITY] {
            let fallback_desc =
                InputDropdownDesc::new(Rect::new(12.0, 62.0, 150.0, 32.0), viewport)
                    .with_min_panel_width(invalid)
                    .with_items(vec![InputDropdownItem::new("item0", "Appearance")]);
            let fallback_layout = compute_input_dropdown_layout(&fallback_desc);
            assert!(
                (fallback_layout.popup_rect.width() - 200.0).abs() <= 0.5,
                "invalid min_panel_width={invalid} should fall back to 200px, got {}",
                fallback_layout.popup_rect.width()
            );
        }
    }
}
