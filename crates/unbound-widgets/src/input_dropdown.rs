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
use unbound_icons::{FluentIcon, IconRenderOptions, IconSource};
use unbound_input::{
    CursorKind, HitRegion, KeyCapTokenIr, Shape, ShortcutBranchIr, ShortcutDisplaySpec,
    ShortcutStepIr, parse_shortcut_str,
};
use unbound_math::{Rect, Vec2};
use unbound_text::GlyphQuad;
use unbound_theme::Token;

use crate::icon_renderer::IconDrawCommand;
use crate::kbd::{KbdSize, KbdVariant};
use crate::overlay::{
    ACRYLIC_OVERLAY_RADIUS, ACRYLIC_OVERLAY_SHADOW, ANCHORED_FLYOUT_DEFAULT_BLUR, AcrylicPreset,
    FixedRowVirtualWindow, NestedHoverPopoverState, POPUP_GAP, Placement, TOOLTIP_VIEWPORT_MARGIN,
    place_adaptive_popup,
};
use crate::primitive::{glyphs as emit_glyphs, surface};
use crate::shell::{WidgetIcon, icon_motion_action, push_widget_icon_command};
use crate::shortcut_hint::{OverflowPolicy, ShortcutHintDesc, emit_shortcut_hint_with_shaper};
use crate::surface_chrome::{SurfaceChrome, SurfaceOverride, SurfaceStyle};
use crate::switch::CONTROL_LAYER;
use crate::{ControlState, OverlaySurface, WidgetOutput};
use unbound_anim::{EnterDelayToken, IconMotionOverride};

/// 下拉列表单行默认高度（逻辑像素）。
pub const INPUT_DROPDOWN_DEFAULT_ROW_HEIGHT: f32 = 36.0;
/// 下拉浮层内边距（逻辑像素）。
pub const INPUT_DROPDOWN_PADDING: f32 = 4.0;
/// 行内高亮胶囊圆角半径（逻辑像素，对齐 WinUI `ControlCornerRadius = 4`）。
pub const INPUT_DROPDOWN_ROW_RADIUS: f32 = 4.0;
/// 左侧强调竖条宽度（逻辑像素）。
pub const INPUT_DROPDOWN_INDICATOR_WIDTH: f32 = 3.0;
/// 左侧强调竖条高度（逻辑像素）。
pub const INPUT_DROPDOWN_INDICATOR_HEIGHT: f32 = 16.0;
/// 左侧强调竖条圆角半径（逻辑像素）。
pub const INPUT_DROPDOWN_INDICATOR_RADIUS: f32 = 1.5;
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

const SHORTCUT_POPOVER_PADDING: f32 = 10.0;
const SHORTCUT_POPOVER_ROW_HEIGHT: f32 = 28.0;
const SHORTCUT_POPOVER_TITLE_HEIGHT: f32 = 22.0;
const SHORTCUT_POPOVER_MIN_WIDTH: f32 = 220.0;
const SHORTCUT_POPOVER_MAX_WIDTH: f32 = 340.0;

/// 二级快捷键浮层中的单条快捷键说明项。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InputDropdownShortcutItem {
    /// 左侧动作名称（英文文案）。
    pub label: String,
    /// 组合键字符串表示（如 `"Ctrl+L"`、`"Up / Down"`）。
    pub chord: String,
    /// 可选拆解后的键帽标签序列；为空时自动按 `'+'` 拆分 `chord`。
    pub keys: Vec<String>,
}

impl InputDropdownShortcutItem {
    /// 创建单条快捷键说明项，并自动按 `'+'` 拆分 `chord` 为键帽序列。
    #[must_use]
    pub fn new(label: impl Into<String>, chord: impl Into<String>) -> Self {
        let chord = chord.into();
        let keys = split_chord_keys(&chord);
        Self {
            label: label.into(),
            chord,
            keys,
        }
    }

    /// 显式覆写键帽标签序列。
    #[must_use]
    pub fn with_keys(mut self, keys: Vec<String>) -> Self {
        self.keys = keys;
        self
    }

    /// 返回用于渲染键帽的有效键名列表。
    #[must_use]
    pub fn resolved_keys(&self) -> Vec<String> {
        if !self.keys.is_empty() {
            return self.keys.clone();
        }
        split_chord_keys(&self.chord)
    }

    /// 解析为统一 [`ShortcutDisplaySpec`]（优先解析 `chord`，失败时回退按 `resolved_keys()` 组装）。
    #[must_use]
    pub fn display_spec(&self) -> Option<ShortcutDisplaySpec> {
        if !self.chord.trim().is_empty()
            && let Ok(spec) = parse_shortcut_str(&self.chord)
            && !spec.is_empty()
        {
            return Some(spec);
        }
        let keys = self.resolved_keys();
        if keys.is_empty() {
            return None;
        }
        let joined = keys.join("+");
        if let Ok(spec) = parse_shortcut_str(&joined)
            && !spec.is_empty()
        {
            return Some(spec);
        }
        let tokens: Vec<KeyCapTokenIr> = keys
            .into_iter()
            .filter_map(|k| {
                let trimmed = k.trim();
                (!trimmed.is_empty()).then(|| KeyCapTokenIr::Keyboard(trimmed.to_owned()))
            })
            .collect();
        if tokens.is_empty() {
            return None;
        }
        Some(ShortcutDisplaySpec::from_branches(
            vec![ShortcutBranchIr {
                steps: vec![ShortcutStepIr { tokens }],
            }],
            None,
        ))
    }
}

fn split_chord_keys(chord: &str) -> Vec<String> {
    let parts: Vec<String> = chord
        .split('+')
        .map(str::trim)
        .filter(|part| !part.is_empty())
        .map(str::to_owned)
        .collect();
    if parts.is_empty() && !chord.trim().is_empty() {
        vec![chord.trim().to_owned()]
    } else {
        parts
    }
}

/// 输入下拉浮层底部可选 Footer 配置（支持运行时显隐与二级快捷键悬停弹层）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InputDropdownFooter {
    /// 是否显示底部 Footer 栏（支持运行时动态开关，默认 `true`）。
    pub visible: bool,
    /// Footer 左侧说明文案（如 `"Search results"` 或操作提示）。
    pub caption: Option<String>,
    /// 快捷键说明列表；非空时在 Footer 右侧绘制 `FluentIcon::Keyboard` 悬停触发图标。
    pub shortcuts: Vec<InputDropdownShortcutItem>,
    /// 二级快捷键悬停弹层可选标题。
    pub shortcut_popover_title: Option<String>,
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
        }
    }

    /// 运行时控制 Footer 显隐。
    #[must_use]
    pub const fn with_visible(mut self, visible: bool) -> Self {
        self.visible = visible;
        self
    }

    /// 设置 Footer 左侧说明文案。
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

impl Default for InputDropdownStyle {
    fn default() -> Self {
        Self {
            corner_radius: ACRYLIC_OVERLAY_RADIUS,
            row_radius: INPUT_DROPDOWN_ROW_RADIUS,
            padding: INPUT_DROPDOWN_PADDING,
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

/// 计算二级快捷键悬停浮层的防越界外框矩形（锚定于键盘图标上方并自动翻转/钳制于视口内）。
#[must_use]
pub fn compute_shortcut_popover_rect(
    keyboard_rect: Rect,
    footer: &InputDropdownFooter,
    viewport: Rect,
) -> Rect {
    if keyboard_rect.is_empty() || footer.shortcuts.is_empty() {
        return Rect::ZERO;
    }
    let title_h = if footer.shortcut_popover_title.is_some() {
        SHORTCUT_POPOVER_TITLE_HEIGHT
    } else {
        0.0
    };
    let rows_h = footer.shortcuts.len() as f32 * SHORTCUT_POPOVER_ROW_HEIGHT;
    let desired_h = SHORTCUT_POPOVER_PADDING * 2.0 + title_h + rows_h;
    let max_label_chars = footer
        .shortcuts
        .iter()
        .map(|item| item.label.chars().count())
        .max()
        .unwrap_or(8);
    let max_keys_w = footer
        .shortcuts
        .iter()
        .map(estimate_shortcut_item_width)
        .fold(64.0f32, f32::max);
    let estimated_w =
        SHORTCUT_POPOVER_PADDING * 2.0 + (max_label_chars as f32 * 7.2) + 20.0 + max_keys_w;
    let desired_w = estimated_w.clamp(SHORTCUT_POPOVER_MIN_WIDTH, SHORTCUT_POPOVER_MAX_WIDTH);
    if viewport.is_empty() {
        return Rect::new(
            (keyboard_rect.max().x - desired_w).max(0.0),
            (keyboard_rect.origin.y - POPUP_GAP - desired_h).max(0.0),
            desired_w,
            desired_h,
        );
    }
    let min_size = Vec2::new(
        desired_w.min(SHORTCUT_POPOVER_MIN_WIDTH),
        desired_h.min(64.0),
    );
    place_adaptive_popup(
        keyboard_rect,
        Vec2::new(desired_w, desired_h),
        min_size,
        viewport,
        Placement::TopEnd,
        TOOLTIP_VIEWPORT_MARGIN,
    )
    .rect
}

fn estimate_shortcut_item_width(item: &InputDropdownShortcutItem) -> f32 {
    let Some(spec) = item.display_spec() else {
        return 44.0;
    };
    let layout = ShortcutHintDesc::from_spec(Rect::ZERO, spec)
        .with_size(KbdSize::Xs)
        .with_variant(KbdVariant::Subtle)
        .compute_layout(None);
    (layout.bounds.width() + 8.0).max(48.0)
}

/// 计算 `InputDropdown` 一级浮层、列表视口、Footer 与二级快捷键浮层的确定性几何布局。
#[must_use]
pub fn compute_input_dropdown_layout(desc: &InputDropdownDesc) -> InputDropdownLayout {
    let pad = desc.style.padding.max(0.0);
    let row_h = desc.row_height.max(1.0);
    let raw_rows = desc.items.len().max(1);
    let row_count = match desc.max_visible_rows {
        Some(limit) => raw_rows.min(limit.max(1)),
        None => raw_rows,
    };
    let footer_active = desc.footer.as_ref().filter(|f| f.is_active());
    let footer_total_h = if footer_active.is_some() {
        INPUT_DROPDOWN_FOOTER_DIVIDER_HEIGHT + desc.style.footer_height.max(24.0)
    } else {
        0.0
    };
    let natural_list_h = row_count as f32 * row_h;
    let desired_h = natural_list_h + pad * 2.0 + footer_total_h;
    let min_h = (row_h * 3.0 + pad * 2.0 + footer_total_h).min(desired_h);
    let desired_w = desc.anchor_rect.width().max(200.0);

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
        let caption_right = kb_rect.map_or(footer_rect.max().x - 10.0, |r| r.origin.x - 8.0);
        let footer_caption_rect = Rect::new(
            footer_rect.origin.x + 12.0,
            footer_rect.origin.y,
            (caption_right - (footer_rect.origin.x + 12.0)).max(0.0),
            footer_rect.height(),
        );
        let shortcut_popover_rect = kb_rect
            .map(|r| compute_shortcut_popover_rect(r, footer, desc.viewport_rect))
            .filter(|r| !r.is_empty());
        InputDropdownLayout {
            popup_rect,
            chosen_placement,
            list_viewport,
            footer_rect: Some(footer_rect),
            footer_divider_rect: Some(footer_divider_rect),
            footer_caption_rect: Some(footer_caption_rect),
            footer_keyboard_rect: kb_rect,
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

/// 生成 `InputDropdown` 第 `index` 行子控制节点键。
#[must_use]
pub const fn input_dropdown_row_node(node: u64, index: usize) -> u64 {
    node.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ (0x4944_1000 + index as u64)
}

/// 为共享下拉列表单行发射 Win11 Fluent 2 胶囊底板与左侧 3px 强调竖条。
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
    let row_fill = if pressed {
        Token::PRESSED
    } else if selected {
        Token::NAV_SELECTED
    } else if hovered {
        Token::HOVER
    } else {
        Token::NONE
    };
    overlay
        .primitives
        .push(surface(row_rect, INPUT_DROPDOWN_ROW_RADIUS, row_fill, z));
    if selected || hovered {
        let ind_h = INPUT_DROPDOWN_INDICATOR_HEIGHT.min(row_rect.height().max(0.0));
        let ind_rect = Rect::new(
            row_rect.origin.x + 2.0,
            row_rect.origin.y + (row_rect.height() - ind_h) * 0.5,
            INPUT_DROPDOWN_INDICATOR_WIDTH,
            ind_h,
        );
        overlay.primitives.push(surface(
            ind_rect,
            INPUT_DROPDOWN_INDICATOR_RADIUS,
            Token::PRIMARY,
            z.saturating_add(1),
        ));
    }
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

    // 左侧 Footer 辅助说明文案（12px，Token::TEXT_SECONDARY）。
    if let Some(caption) = footer.caption.as_deref() {
        if !caption.is_empty() {
            let cap_y = footer_rect.origin.y
                + (footer_rect.height() - INPUT_DROPDOWN_CAPTION_FONT_SIZE) * 0.5;
            let cap_glyphs = shape(
                caption,
                Vec2::new(footer_rect.origin.x + 12.0, cap_y),
                INPUT_DROPDOWN_CAPTION_FONT_SIZE,
            );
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

    // 右侧键盘图标按钮与二级快捷键悬停浮层。
    if !kb_rect.is_empty() {
        let popover_rect = compute_shortcut_popover_rect(kb_rect, footer, viewport);
        shortcut_popover.set_geometry(kb_rect, popover_rect);

        let kb_fill = if shortcut_popover.hover_on_trigger || shortcut_popover.open {
            Token::HOVER
        } else {
            Token::NONE
        };
        overlay
            .primitives
            .push(surface(kb_rect, INPUT_DROPDOWN_ROW_RADIUS, kb_fill, 2));
        let kb_key = input_dropdown_keyboard_node(node);
        let kb_src = IconSource::fluent(FluentIcon::Keyboard);
        overlay.icons.push(
            IconDrawCommand::centered(
                kb_src.clone(),
                kb_rect,
                16.0,
                IconRenderOptions::new(if shortcut_popover.open {
                    Token::TEXT_PRIMARY
                } else {
                    Token::TEXT_SECONDARY
                })
                .with_z(3),
            )
            .with_motion_slot(icon_motion_action(
                1,
                &kb_src,
                Some(kb_key),
                EnterDelayToken::Micro,
                false,
                shortcut_popover.open,
                IconMotionOverride::Default,
            )),
        );
        overlay.with_sub_control(
            kb_key,
            HitRegion::new(kb_key, CONTROL_LAYER, 3, kb_rect)
                .with_shape(Shape::Rounded {
                    radii: [INPUT_DROPDOWN_ROW_RADIUS; 4],
                    corner_n: 2.0,
                })
                .with_cursor(CursorKind::Pointer),
            A11yNode::new(Role::Button, "Keyboard shortcuts", kb_rect).clickable(),
            true,
        );

        if shortcut_popover.open && !popover_rect.is_empty() {
            let pop_key = input_dropdown_shortcut_popover_key(node);
            let pop_chrome = SurfaceChrome::overlay(popover_rect, 0)
                .with_node(pop_key)
                .with_radius(ACRYLIC_OVERLAY_RADIUS)
                .with_shadow(INPUT_DROPDOWN_POPOVER_SHADOW);
            let mut pop_surface = OverlaySurface::nested_popover(pop_key, popover_rect)
                .with_surface_chrome(pop_chrome);
            pop_surface.hits.push(
                HitRegion::new(pop_key, CONTROL_LAYER, 0, popover_rect)
                    .with_cursor(CursorKind::Default),
            );

            let mut cur_y = popover_rect.origin.y + SHORTCUT_POPOVER_PADDING;
            if let Some(title) = footer.shortcut_popover_title.as_deref() {
                if !title.is_empty() {
                    let title_glyphs = shape(
                        title,
                        Vec2::new(
                            popover_rect.origin.x + SHORTCUT_POPOVER_PADDING,
                            cur_y + 2.0,
                        ),
                        INPUT_DROPDOWN_CAPTION_FONT_SIZE,
                    );
                    if !title_glyphs.is_empty() {
                        emit_glyphs(
                            &title_glyphs,
                            Token::TEXT_SECONDARY,
                            2,
                            &mut pop_surface.primitives,
                            &mut pop_surface.payloads,
                        );
                    }
                    cur_y += SHORTCUT_POPOVER_TITLE_HEIGHT;
                }
            }

            let inner_left = popover_rect.origin.x + SHORTCUT_POPOVER_PADDING;
            let inner_right = popover_rect.max().x - SHORTCUT_POPOVER_PADDING;
            for (idx, item) in footer.shortcuts.iter().enumerate() {
                let row_rect = Rect::new(
                    inner_left,
                    cur_y,
                    (inner_right - inner_left).max(0.0),
                    SHORTCUT_POPOVER_ROW_HEIGHT,
                );
                let label_y = row_rect.origin.y
                    + (row_rect.height() - INPUT_DROPDOWN_CAPTION_FONT_SIZE) * 0.5;
                let label_glyphs = shape(
                    &item.label,
                    Vec2::new(row_rect.origin.x, label_y),
                    INPUT_DROPDOWN_CAPTION_FONT_SIZE,
                );
                if !label_glyphs.is_empty() {
                    emit_glyphs(
                        &label_glyphs,
                        Token::TEXT_PRIMARY,
                        2,
                        &mut pop_surface.primitives,
                        &mut pop_surface.payloads,
                    );
                }

                if let Some(spec) = item.display_spec() {
                    let avail_w = (row_rect.width() * 0.6).max(48.0);
                    let hint_h = KbdSize::Xs.height();
                    let probe = ShortcutHintDesc::from_spec(
                        Rect::new(row_rect.origin.x, row_rect.origin.y, avail_w, hint_h),
                        spec,
                    )
                    .with_size(KbdSize::Xs)
                    .with_variant(KbdVariant::Subtle)
                    .with_available_width(Some(avail_w))
                    .with_overflow_policy(OverflowPolicy::Visible)
                    .with_z(2);
                    let hint_layout = probe.compute_layout(None);
                    let hint_w = hint_layout.bounds.width().min(avail_w);
                    let hint_x = (row_rect.max().x - hint_w).max(row_rect.origin.x);
                    let hint_y = row_rect.origin.y + (row_rect.height() - hint_h).max(0.0) * 0.5;
                    let mut hint_desc = probe;
                    hint_desc.rect = Rect::new(hint_x, hint_y, hint_w, hint_h);
                    let hint_node = pop_key ^ (0x534B_0000 + idx as u64);
                    let hint_out = emit_shortcut_hint_with_shaper(
                        hint_node,
                        &hint_desc,
                        ControlState::default(),
                        &mut shape,
                    );
                    pop_surface.append_child_primitives(hint_out);
                }
                cur_y += SHORTCUT_POPOVER_ROW_HEIGHT;
            }

            pop_surface.a11y.push((
                pop_key,
                A11yNode::new(Role::Group, "Keyboard shortcuts", popover_rect),
            ));
            out.overlays.push(pop_surface);
        }
    } else {
        shortcut_popover.close();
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
        let row_rect = vwin.row_rect_with_height(idx, (desc.row_height - 2.0).max(1.0));
        if !vwin.is_row_visible(row_rect) {
            continue;
        }
        let is_selected = item.enabled && effective_selected == Some(idx);
        let is_hovered = item.enabled && effective_hovered == Some(idx);
        emit_input_dropdown_row_highlight(
            &mut overlay,
            row_rect,
            is_selected,
            is_hovered,
            false,
            1,
        );

        let mut text_left = row_rect.origin.x + 10.0;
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

        let label_y = row_rect.origin.y + (row_rect.height() - desc.style.body_font_size) * 0.5;
        let label_glyphs = shape(
            &item.label,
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

        if let Some(trailing) = item.trailing_text.as_deref() {
            if !trailing.is_empty() {
                let est_w = (trailing.chars().count() as f32) * 7.0;
                let tx = (row_rect.max().x - est_w - 10.0).max(text_left + 16.0);
                let ty =
                    row_rect.origin.y + (row_rect.height() - desc.style.caption_font_size) * 0.5;
                let trailing_glyphs =
                    shape(trailing, Vec2::new(tx, ty), desc.style.caption_font_size);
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
        // 迁移至 ShortcutHint(Subtle) 后，不再渲染 ShortcutKeyVisual 的 2px CONTROL_STROKE_STRONG 黑色底托。
        assert!(
            !out.overlays[1]
                .primitives
                .iter()
                .any(|p| p.fill_token_or_uv == u32::from(Token::CONTROL_STROKE_STRONG.raw())),
            "InputDropdown shortcut popover must use flat ShortcutHint without CONTROL_STROKE_STRONG 3D base"
        );
        assert!(
            out.overlays[1]
                .primitives
                .iter()
                .any(|p| p.border_token_or_tex == u32::from(Token::CONTROL_STROKE.raw())),
            "InputDropdown shortcut popover must emit flat Subtle keycaps with CONTROL_STROKE border"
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
}
