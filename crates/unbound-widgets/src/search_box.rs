//! 通用搜索框（`SearchBox`）：双模过滤/下拉候选、拼音高亮、历史记录与视口虚拟化。
//!
//! 严格遵循 `unbound-widgets` 纯数据描述符 + 纯状态归约 + 无状态图元发射架构：
//! * [`SearchBoxDesc`] 描述几何、模式（[`SearchBoxMode`]）、补全策略（[`CompletionMode`]）、
//!   数据源（[`SearchSource`]）与校验信息；
//! * [`SearchBoxState`] 持有 [`TextEditState`]（完整 IME 组合区间与撤销栈）、MRU 内存历史、
//!   单调递增 `query_seq` 防乱序令牌、[`SearchCache`] 查询缓存与 1.5px/400ms 交互守卫；
//! * [`reduce_search_box`] 纯函数归约键盘（四段式 `Escape`、IME 保护 `Enter`、翻页、
//!   `Shift+Delete` 删历史、`Tab`/`ArrowRight` 补全）与指针事件；
//! * [`emit_search_box`] 发射顶部搜索栏、窄宽折叠按钮、幽灵补全、校验告警条与
//!   `OverlaySurface::popover` 锚定虚拟化列表（显式声明 `ScrollPersistence::Ephemeral`）。

use accesskit::{Live, Role};
use unbound_a11y::{A11yAction, A11yNode};
use unbound_icons::{FluentIcon, IconRenderOptions, IconSource};
use unbound_input::{
    CursorKind, FocusId, FocusNode, FocusScope, HitRegion, KeyCapTokenIr, ScopeId, Shape,
    ShortcutBranchIr, ShortcutDisplaySpec, ShortcutStepIr, TextInputMode, parse_shortcut_str,
};
use unbound_math::{Rect, Vec2};
use unbound_text::search::{
    SearchCache, SearchConfig, SearchField, SearchMatcher, SearchOutcome, build_highlight_spans,
};
use unbound_text::{GlyphQuad, TextSpan, TextStyle};
use unbound_theme::Token;

use crate::ergonomics::{
    AlignX, AlignY, TextCtx, UiWidget, WidgetInputEvent, WidgetIntent, WidgetReduceCtx,
    WidgetReduceOutcome, display_prefix_for_byte_offset, sync_edit_scroll_estimate,
};
use crate::icon_renderer::IconDrawCommand;
use crate::input_dropdown::{
    InputDropdownFooter, compute_input_dropdown_footer_height,
    emit_input_dropdown_footer_and_popover_with_shaper,
    emit_input_dropdown_row_highlight_with_indicator,
};
use crate::kbd::{KbdDesc, KbdSize, KbdVariant, emit_kbd};
use crate::overlay::{
    ACRYLIC_OVERLAY_SHADOW, NestedHoverPopoverState, PlacedPopup, Placement,
    TOOLTIP_VIEWPORT_MARGIN, place_adaptive_popup,
};
use crate::primitive::{glyphs as emit_glyphs, outlined, surface};
use crate::rich_text_line::{ColoredGlyphQuad, RichTextLineDesc, SpanDecoration};
use crate::scroll::{ScrollPersistence, ScrollableArea};
use crate::selection_indicator::SelectionIndicatorState;
use crate::shell::{icon_motion_action, icon_motion_m1_dense};
use crate::shortcut_hint::{OverflowPolicy, ShortcutHintDesc, emit_shortcut_hint_with_shaper};
use crate::surface_chrome::SurfaceChrome;
use crate::switch::CONTROL_LAYER;
use crate::text_input::{
    TEXT_INPUT_CLIP_IDX, TextEditState, TextInputDesc, TextInputEvent, TextInputOutcome,
    TextInputVisual, ValidationState, emit_text_input, reduce_text_input,
};
use crate::{ControlState, OverlaySurface, WidgetOutput};
use unbound_anim::{EnterDelayToken, IconMotionOverride};
use unbound_input::KeyName;

/// 搜索框默认圆角（对齐 WinUI `ControlCornerRadius = 4`）。
pub const SEARCH_BOX_RADIUS: f32 = 4.0;
/// 下拉浮层圆角（对齐 WinUI `OverlayCornerRadius = 8`）。
pub const SEARCH_BOX_POPUP_RADIUS: f32 = 8.0;
/// 列表单行默认高度（逻辑像素）。
pub const SEARCH_BOX_ROW_HEIGHT: f32 = 32.0;
/// 下拉浮层内边距（逻辑像素）。
pub const SEARCH_BOX_POPUP_PADDING: f32 = 4.0;
/// 默认窄宽折叠阈值（逻辑像素）。
pub const SEARCH_BOX_DEFAULT_COLLAPSE_WIDTH: f32 = 100.0;
/// 内存 MRU 历史默认上限。
pub const SEARCH_BOX_DEFAULT_HISTORY_CAP: usize = 50;
/// 指针移动切换高亮的最小位移死区（逻辑像素）。
pub const SEARCH_BOX_POINTER_DEADZONE_PX: f32 = 1.5;
/// Light-Dismiss 关闭后防止二次点击立即重开的保护窗口（毫秒）。
pub const SEARCH_BOX_DISMISS_GUARD_MS: u64 = 400;

const ICON_SLOT_WIDTH: f32 = 28.0;
const CLEAR_BUTTON_SIZE: f32 = 24.0;
const VALIDATION_BANNER_HEIGHT: f32 = 24.0;
const VALIDATION_BANNER_GAP: f32 = 4.0;
const CHECKBOX_SIZE: f32 = 14.0;

/// 搜索框工作模式。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum SearchBoxMode {
    /// 仅搜索条驱动外部列表、树或表格，不弹出内置候选面板。
    InlineFilter,
    /// 自带锚定弹出候选面板。
    #[default]
    DropdownSuggest,
}

/// 键盘补全模式。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum CompletionMode {
    /// 禁用自动补全，保护无障碍 Tab 焦点链。
    #[default]
    None,
    /// 按 `Tab` 将当前高亮候选题名回填到输入框。
    TabFill,
    /// 在光标后渲染半透明幽灵后缀，按 `Tab` 或末尾 `ArrowRight` 接受补全。
    InlineGhost,
}

/// 搜索框可见性策略。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum SearchVisibility {
    /// 始终显示完整搜索框。
    #[default]
    Always,
    /// 默认折叠，支持键入即搜（Type-to-Search）自动展开。
    AutoHidden,
}

/// 候选选择模式。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum SearchSelectionMode {
    /// 单选模式。
    #[default]
    Single,
    /// 多选模式，支持勾选态切换。
    Multiple,
}

/// 搜索数据源模式。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum SearchSource {
    /// 本地匹配模式：使用 [`SearchMatcher`] 与 [`SearchCache`] 过滤排序。
    #[default]
    Local,
    /// 外部异步受控模式：由宿主提交结果，配合 `query_seq` 防乱序覆盖。
    External {
        /// 是否处于异步加载中。
        loading: bool,
    },
}

/// 候选项类型。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum SearchItemKind {
    /// 普通可选候选条目。
    #[default]
    Normal,
    /// 分组标题行（不可选中，键盘导航自动跳过）。
    GroupHeader,
    /// 分割线（不可选中，键盘导航自动跳过）。
    Separator,
    /// 自定义输入提交项（如 `Add "<query>"`）。
    CustomAdd,
}

impl SearchItemKind {
    /// 判断该类型是否允许用户选中或高亮。
    #[must_use]
    pub const fn is_interactive(self) -> bool {
        matches!(self, Self::Normal | Self::CustomAdd)
    }
}

/// 通用搜索候选项。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SearchItem {
    /// 稳定唯一标识符。
    pub id: String,
    /// 主标题文本。
    pub title: String,
    /// 可选副标题文本。
    pub subtitle: Option<String>,
    /// 可选附加检索关键词。
    pub keywords: Option<String>,
    /// 可选所属分组名称。
    pub group: Option<String>,
    /// 可选右侧快捷键提示文案。
    pub shortcut_hint: Option<String>,
    /// 可选前导 Fluent 图标。
    pub leading_icon: Option<FluentIcon>,
    /// 是否禁用交互。
    pub disabled: bool,
    /// 候选条目类型。
    pub kind: SearchItemKind,
    /// 可选最近使用权重（用于 [`SearchMatcher`] 排序加权）。
    pub recency: Option<u32>,
}

impl SearchItem {
    /// 创建普通候选项。
    #[must_use]
    pub fn new(id: impl Into<String>, title: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            subtitle: None,
            keywords: None,
            group: None,
            shortcut_hint: None,
            leading_icon: None,
            disabled: false,
            kind: SearchItemKind::Normal,
            recency: None,
        }
    }

    /// 创建分组标题行。
    #[must_use]
    pub fn group_header(title: impl Into<String>) -> Self {
        let title = title.into();
        Self {
            id: format!("__group__:{title}"),
            title,
            subtitle: None,
            keywords: None,
            group: None,
            shortcut_hint: None,
            leading_icon: None,
            disabled: true,
            kind: SearchItemKind::GroupHeader,
            recency: None,
        }
    }

    /// 创建分割线条目。
    #[must_use]
    pub fn separator() -> Self {
        Self {
            id: "__separator__".to_owned(),
            title: String::new(),
            subtitle: None,
            keywords: None,
            group: None,
            shortcut_hint: None,
            leading_icon: None,
            disabled: true,
            kind: SearchItemKind::Separator,
            recency: None,
        }
    }

    /// 创建自定义提交项（`Add "<query>"`）。
    #[must_use]
    pub fn custom_add(query: impl Into<String>) -> Self {
        let q = query.into();
        Self {
            id: format!("__custom_add__:{q}"),
            title: format!("Add \"{q}\""),
            subtitle: None,
            keywords: None,
            group: None,
            shortcut_hint: None,
            leading_icon: Some(FluentIcon::Plus),
            disabled: false,
            kind: SearchItemKind::CustomAdd,
            recency: None,
        }
    }

    /// 设置副标题。
    #[must_use]
    pub fn with_subtitle(mut self, subtitle: impl Into<String>) -> Self {
        self.subtitle = Some(subtitle.into());
        self
    }

    /// 设置检索关键词。
    #[must_use]
    pub fn with_keywords(mut self, keywords: impl Into<String>) -> Self {
        self.keywords = Some(keywords.into());
        self
    }

    /// 设置分组名称。
    #[must_use]
    pub fn with_group(mut self, group: impl Into<String>) -> Self {
        self.group = Some(group.into());
        self
    }

    /// 设置右侧快捷键提示。
    #[must_use]
    pub fn with_shortcut_hint(mut self, hint: impl Into<String>) -> Self {
        self.shortcut_hint = Some(hint.into());
        self
    }

    /// 设置前导 Fluent 图标。
    #[must_use]
    pub const fn with_leading_icon(mut self, icon: FluentIcon) -> Self {
        self.leading_icon = Some(icon);
        self
    }

    /// 设置是否禁用。
    #[must_use]
    pub const fn with_disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// 设置最近使用权重。
    #[must_use]
    pub const fn with_recency(mut self, recency: u32) -> Self {
        self.recency = Some(recency);
        self
    }

    /// 判断条目当前是否可选中与高亮。
    #[must_use]
    pub const fn is_selectable(&self) -> bool {
        !self.disabled && self.kind.is_interactive()
    }
}

/// 纯内存 MRU 搜索历史条目。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SearchHistoryEntry {
    /// 历史条目稳定 ID。
    pub id: String,
    /// 记录的查询文本。
    pub query: String,
    /// 展示标题。
    pub title: String,
}

impl SearchHistoryEntry {
    /// 创建搜索历史条目。
    #[must_use]
    pub fn new(id: impl Into<String>, query: impl Into<String>, title: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            query: query.into(),
            title: title.into(),
        }
    }
}

/// 经过过滤、排序或历史解析后的单行展示条目。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResolvedSearchItem {
    /// 原始候选项或合成历史/自定义条目。
    pub item: SearchItem,
    /// 标题命中的 Unicode 字符半开区间（用于 [`build_highlight_spans`]）。
    pub title_char_ranges: Vec<(usize, usize)>,
    /// 综合匹配得分（历史或外部条目为 `0`）。
    pub score: u32,
    /// 是否来自内存搜索历史。
    pub is_history: bool,
}

/// 通用搜索框纯数据描述符。
#[derive(Clone, Debug, PartialEq)]
pub struct SearchBoxDesc {
    /// 顶栏搜索框边界矩形。
    pub rect: Rect,
    /// 无障碍标签。
    pub label: String,
    /// 输入框为空时显示的占位文本。
    pub placeholder: String,
    /// 可选右侧快捷键徽章文案（如 `"Ctrl+K"`）。
    pub shortcut_badge: Option<String>,
    /// 工作模式（行内过滤或下拉候选）。
    pub mode: SearchBoxMode,
    /// 键盘补全模式。
    pub completion: CompletionMode,
    /// 搜索条可见性策略。
    pub visibility: SearchVisibility,
    /// 单选或多选模式。
    pub selection_mode: SearchSelectionMode,
    /// 数据源模式（本地或外部异步）。
    pub source: SearchSource,
    /// 本地 [`SearchMatcher`] 配置。
    pub search_config: SearchConfig,
    /// 候选条目集合（本地模式用于匹配；外部模式作回退）。
    pub items: Vec<SearchItem>,
    /// 无精确匹配时是否在底部展示 `Add "<query>"` 自定义提交项。
    pub allow_custom_input: bool,
    /// 实时校验错误提示文本（非空时展示红框与底部告警条）。
    pub validation_error: Option<String>,
    /// 窄宽自动折叠阈值（宽度低于该值时折叠为放大镜按钮）。
    pub collapse_below_width: Option<f32>,
    /// 空查询时最多展示的历史记录条数。
    pub max_history_display: usize,
    /// 是否将提交记录写入内存 MRU 历史（隐私开关）。
    pub record_history: bool,
    /// 下拉列表单行高度。
    pub row_height: f32,
    /// 最小浮层宽度（防止极窄触发器导致弹层过窄）。
    pub min_popup_width: f32,
    /// 是否禁用交互。
    pub disabled: bool,
    /// 缓冲区最大字节长度。
    pub max_bytes: usize,
    /// 下拉列表是否显示条目前置图标（默认 `true`）。
    pub show_leading_icons: bool,
    /// 可选底部 Footer 配置（运行时可动态开关，支持右侧键盘图标二级快捷键弹层）。
    pub dropdown_footer: Option<InputDropdownFooter>,
    /// 可选窗口视口矩形（用于下拉浮层自适应向上翻转与防越界钳制）。
    pub viewport: Option<Rect>,
    /// 正文字号。
    pub font_size: f32,
    /// 绘制深度键。
    pub z: u16,
}

/// 统一搜索框下拉浮层的确定性真实几何布局（供渲染与 FLIP 快照共享单一事实源）。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SearchBoxDropdownLayout {
    /// 一级下拉浮层外框矩形。
    pub popup_rect: Rect,
    /// 自适应定位最终选定的落位方向（含向上翻转）。
    pub chosen_placement: Placement,
    /// 列表内容可视滚动视口矩形。
    pub list_viewport: Rect,
    /// 底部 Footer 占用总高度。
    pub footer_height: f32,
    /// 单行高度（dp）。
    pub row_height: f32,
    /// 全部条目的逻辑总高度（dp）。
    pub total_content_height: f32,
    /// 钳制后的纵向滚动偏移（dp）。
    pub scroll_y: f32,
    /// 当前可见起始行下标（含）。
    pub first_visible: usize,
    /// 当前可见结束行下标（不含）。
    pub last_visible: usize,
}

impl SearchBoxDesc {
    /// 生成统一搜索框下拉建议结果的声明式 FLIP 布局过渡快照（基于 [`SearchItem::id`] 稳定业务键）。
    #[must_use]
    pub fn layout_transition_snapshot(
        &self,
        resolved_items: &[ResolvedSearchItem],
        dropdown_rect: Rect,
        row_height: f32,
        scroll_y: f32,
    ) -> crate::layout_transition::WidgetLayoutTransitionSnapshot {
        let row_h = row_height.max(1.0);
        let scroll_offset = Vec2::new(0.0, scroll_y);
        let mut items = Vec::with_capacity(resolved_items.len());
        for (idx, resolved) in resolved_items.iter().enumerate() {
            let y = idx as f32 * row_h;
            let screen_y = dropdown_rect.origin.y + y - scroll_y;
            let visible =
                screen_y + row_h > dropdown_rect.origin.y && screen_y < dropdown_rect.max().y;
            let local_rect = Rect::new(0.0, y, dropdown_rect.width(), row_h);
            let key =
                crate::layout_transition::stable_layout_item_key("search_box", &resolved.item.id);
            items.push(unbound_anim::LayoutItemSnapshot::new(
                key, local_rect, visible,
            ));
        }
        crate::layout_transition::WidgetLayoutTransitionSnapshot {
            viewport_rect: dropdown_rect,
            scroll_offset,
            axis: unbound_anim::LayoutTransitionAxis::Vertical,
            items,
            suppression: crate::layout_transition::ReorderSuppressionSignal::none(),
        }
    }

    /// 使用默认配置创建搜索框描述符。
    #[must_use]
    pub fn new(rect: Rect) -> Self {
        Self {
            rect,
            label: "Search".to_owned(),
            placeholder: "Search...".to_owned(),
            shortcut_badge: None,
            mode: SearchBoxMode::DropdownSuggest,
            completion: CompletionMode::None,
            visibility: SearchVisibility::Always,
            selection_mode: SearchSelectionMode::Single,
            source: SearchSource::Local,
            search_config: SearchConfig::new(),
            items: Vec::new(),
            allow_custom_input: false,
            validation_error: None,
            collapse_below_width: Some(SEARCH_BOX_DEFAULT_COLLAPSE_WIDTH),
            max_history_display: 8,
            record_history: true,
            row_height: SEARCH_BOX_ROW_HEIGHT,
            min_popup_width: 200.0,
            disabled: false,
            max_bytes: 1 << 20,
            show_leading_icons: true,
            dropdown_footer: None,
            viewport: None,
            font_size: 14.0,
            z: 720,
        }
    }

    /// 设置窗口视口矩形（供下拉浮层自适应向上翻转与防越界钳制）。
    #[must_use]
    pub const fn with_viewport(mut self, viewport: Rect) -> Self {
        self.viewport = Some(viewport);
        self
    }

    /// 计算统一搜索框下拉浮层的确定性真实几何布局（含向上翻转、Footer 高度与滚动偏移钳制）。
    #[must_use]
    pub fn compute_dropdown_layout(
        &self,
        resolved_len: usize,
        viewport: Rect,
        scroll_offset_y: f32,
    ) -> SearchBoxDropdownLayout {
        let row_h = self.row_height.max(1.0);
        let footer_h = compute_input_dropdown_footer_height(self.dropdown_footer.as_ref());
        let total_content_height = resolved_len as f32 * row_h;
        let single_row_popup_h = row_h + SEARCH_BOX_POPUP_PADDING * 2.0 + footer_h;
        let natural_popup_height =
            (total_content_height + SEARCH_BOX_POPUP_PADDING * 2.0 + footer_h)
                .max(single_row_popup_h);
        let min_popup_height =
            (row_h * 3.0 + SEARCH_BOX_POPUP_PADDING * 2.0 + footer_h).min(natural_popup_height);
        let popup_width = self.rect.width().max(self.min_popup_width);

        let placed: PlacedPopup = place_adaptive_popup(
            self.rect,
            Vec2::new(popup_width, natural_popup_height),
            Vec2::new(popup_width, min_popup_height),
            viewport,
            Placement::BottomStart,
            TOOLTIP_VIEWPORT_MARGIN,
        );
        let popup_rect = placed.rect;
        let list_viewport = Rect::new(
            popup_rect.origin.x + SEARCH_BOX_POPUP_PADDING,
            popup_rect.origin.y + SEARCH_BOX_POPUP_PADDING,
            (popup_rect.width() - SEARCH_BOX_POPUP_PADDING * 2.0).max(0.0),
            (popup_rect.height() - SEARCH_BOX_POPUP_PADDING * 2.0 - footer_h).max(0.0),
        );
        let max_scroll = (total_content_height - list_viewport.height()).max(0.0);
        let scroll_y = scroll_offset_y.clamp(0.0, max_scroll);
        let first_visible = (scroll_y / row_h).floor().max(0.0) as usize;
        let visible_slots =
            ((list_viewport.height() / row_h).ceil().max(0.0) as usize).saturating_add(1);
        let last_visible = first_visible
            .saturating_add(visible_slots)
            .min(resolved_len);
        SearchBoxDropdownLayout {
            popup_rect,
            chosen_placement: placed.chosen_placement,
            list_viewport,
            footer_height: footer_h,
            row_height: row_h,
            total_content_height,
            scroll_y,
            first_visible,
            last_visible,
        }
    }

    /// 复用真实下拉布局计算（含向上翻转与滚动偏移）生成搜索框 FLIP 布局过渡快照。
    #[must_use]
    pub fn layout_transition_snapshot_for_state(
        &self,
        state: &SearchBoxState,
        viewport: Rect,
    ) -> crate::layout_transition::WidgetLayoutTransitionSnapshot {
        if self.mode != SearchBoxMode::DropdownSuggest || !state.open || self.disabled {
            let layout = self.compute_dropdown_layout(0, viewport, 0.0);
            return crate::layout_transition::WidgetLayoutTransitionSnapshot::empty(
                layout.list_viewport,
                unbound_anim::LayoutTransitionAxis::Vertical,
            );
        }
        let mut cloned_state = state.clone();
        let resolved = cloned_state.resolve_items(self);
        let layout = self.compute_dropdown_layout(resolved.len(), viewport, state.scroll_offset_y);
        self.layout_transition_snapshot(
            &resolved,
            layout.list_viewport,
            layout.row_height,
            layout.scroll_y,
        )
    }

    /// 生成供原生 Overlay-aware FLIP 通道消费的搜索框浮层布局过渡快照。
    #[must_use]
    pub fn overlay_layout_transition_snapshot(
        &self,
        node: u64,
        state: &SearchBoxState,
        viewport: Rect,
    ) -> Option<crate::layout_transition::OverlayLayoutTransitionSnapshot> {
        if self.mode != SearchBoxMode::DropdownSuggest || !state.open || self.disabled {
            return None;
        }
        let mut cloned_state = state.clone();
        let resolved = cloned_state.resolve_items(self);
        if resolved.is_empty() {
            return None;
        }
        let layout = self.compute_dropdown_layout(resolved.len(), viewport, state.scroll_offset_y);
        let snap = self.layout_transition_snapshot(
            &resolved,
            layout.list_viewport,
            layout.row_height,
            layout.scroll_y,
        );
        Some(crate::input_dropdown::build_overlay_dropdown_snapshot(
            search_box_overlay_key(node),
            layout.list_viewport,
            layout.scroll_y,
            0,
            false,
            snap.items,
        ))
    }

    /// 设置无障碍标签。
    #[must_use]
    pub fn with_label(mut self, label: impl Into<String>) -> Self {
        self.label = label.into();
        self
    }

    /// 设置占位文本。
    #[must_use]
    pub fn with_placeholder(mut self, placeholder: impl Into<String>) -> Self {
        self.placeholder = placeholder.into();
        self
    }

    /// 设置右侧快捷键徽章。
    #[must_use]
    pub fn with_shortcut_badge(mut self, badge: Option<String>) -> Self {
        self.shortcut_badge = badge;
        self
    }

    /// 设置工作模式。
    #[must_use]
    pub const fn with_mode(mut self, mode: SearchBoxMode) -> Self {
        self.mode = mode;
        self
    }

    /// 设置键盘补全模式。
    #[must_use]
    pub const fn with_completion(mut self, completion: CompletionMode) -> Self {
        self.completion = completion;
        self
    }

    /// 设置搜索条可见性策略。
    #[must_use]
    pub const fn with_visibility(mut self, visibility: SearchVisibility) -> Self {
        self.visibility = visibility;
        self
    }

    /// 设置候选选择模式。
    #[must_use]
    pub const fn with_selection_mode(mut self, selection_mode: SearchSelectionMode) -> Self {
        self.selection_mode = selection_mode;
        self
    }

    /// 设置数据源模式。
    #[must_use]
    pub const fn with_source(mut self, source: SearchSource) -> Self {
        self.source = source;
        self
    }

    /// 设置本地匹配配置。
    #[must_use]
    pub const fn with_search_config(mut self, config: SearchConfig) -> Self {
        self.search_config = config;
        self
    }

    /// 设置候选条目列表。
    #[must_use]
    pub fn with_items(mut self, items: Vec<SearchItem>) -> Self {
        self.items = items;
        self
    }

    /// 设置是否允许自定义输入提交。
    #[must_use]
    pub const fn with_allow_custom_input(mut self, allow: bool) -> Self {
        self.allow_custom_input = allow;
        self
    }

    /// 设置实时校验错误消息。
    #[must_use]
    pub fn with_validation_error(mut self, error: Option<String>) -> Self {
        self.validation_error = error;
        self
    }

    /// 设置窄宽折叠阈值。
    #[must_use]
    pub const fn with_collapse_below_width(mut self, width: Option<f32>) -> Self {
        self.collapse_below_width = width;
        self
    }

    /// 设置空查询时最多展示的历史记录条数。
    #[must_use]
    pub const fn with_max_history_display(mut self, max_display: usize) -> Self {
        self.max_history_display = max_display;
        self
    }

    /// 设置隐私历史记录开关。
    #[must_use]
    pub const fn with_record_history(mut self, record: bool) -> Self {
        self.record_history = record;
        self
    }

    /// 设置下拉行高。
    #[must_use]
    pub const fn with_row_height(mut self, row_height: f32) -> Self {
        self.row_height = row_height;
        self
    }

    /// 设置禁用状态。
    #[must_use]
    pub const fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// 设置是否显示下拉条目前置图标（默认 `true`）。
    #[must_use]
    pub const fn with_show_leading_icons(mut self, show: bool) -> Self {
        self.show_leading_icons = show;
        self
    }

    /// 配置下拉浮层底部 Footer（运行时传 `visible: false` 即可隐藏）。
    #[must_use]
    pub fn with_dropdown_footer(mut self, footer: InputDropdownFooter) -> Self {
        self.dropdown_footer = Some(footer);
        self
    }

    /// 设置绘制深度键。
    #[must_use]
    pub const fn with_z(mut self, z: u16) -> Self {
        self.z = z;
        self
    }

    /// 判断当前宽度是否应折叠为放大镜按钮。
    #[must_use]
    pub fn is_collapsed_width(&self) -> bool {
        self.collapse_below_width
            .is_some_and(|threshold| self.rect.width() < threshold)
    }

    /// 转换为内部单行输入框描述符。
    #[must_use]
    pub fn text_input_desc(&self) -> TextInputDesc {
        TextInputDesc::new(self.rect)
            .with_accessible_name(self.label.clone())
            .with_placeholder(self.placeholder.clone())
            .disabled(self.disabled)
            .clearable(false)
            .with_validation(if self.validation_error.is_some() {
                ValidationState::Error
            } else {
                ValidationState::None
            })
            .max_bytes(self.max_bytes)
    }

    /// 计算搜索框文本内容区的可见裁剪与布局矩形（用于局部文本裁剪、水平滚动视口与指针命中）。
    ///
    /// 左侧固定预留放大镜图标槽（`ICON_SLOT_WIDTH = 28px`），右侧按需预留清空按钮或快捷键徽章空间。
    #[must_use]
    pub fn text_content_rect(&self, has_text: bool, disabled: bool) -> Rect {
        let left_pad = ICON_SLOT_WIDTH;
        let right_pad = if has_text && !disabled {
            CLEAR_BUTTON_SIZE + 10.0
        } else if let Some(spec) = self
            .shortcut_badge
            .as_deref()
            .and_then(resolve_search_shortcut_spec)
        {
            ShortcutHintDesc::from_spec(Rect::ZERO, spec)
                .with_size(KbdSize::Sm)
                .with_variant(KbdVariant::Plain)
                .compute_layout(None)
                .bounds
                .width()
                + 12.0
        } else {
            10.0
        };
        Rect::new(
            self.rect.origin.x + left_pad,
            self.rect.origin.y + 2.0,
            (self.rect.width() - left_pad - right_pad).max(0.0),
            (self.rect.height() - 4.0).max(0.0),
        )
    }

    /// 计算清空按钮矩形。
    #[must_use]
    pub fn clear_button_rect(&self) -> Rect {
        let y = self.rect.origin.y + (self.rect.height() - CLEAR_BUTTON_SIZE) * 0.5;
        Rect::new(
            (self.rect.max().x - CLEAR_BUTTON_SIZE - 6.0).max(self.rect.origin.x),
            y,
            CLEAR_BUTTON_SIZE,
            CLEAR_BUTTON_SIZE,
        )
    }

    /// 计算底部校验告警条矩形。
    #[must_use]
    pub fn validation_banner_rect(&self) -> Rect {
        Rect::new(
            self.rect.origin.x,
            self.rect.max().y + VALIDATION_BANNER_GAP,
            self.rect.width(),
            VALIDATION_BANNER_HEIGHT,
        )
    }
}

/// 搜索框交互状态。
#[derive(Clone, Debug, PartialEq)]
pub struct SearchBoxState {
    /// 单行文本编辑器状态（含完整 IME 组合区间与撤销栈）。
    pub edit: TextEditState,
    /// 下拉候选浮层是否展开。
    pub open: bool,
    /// 搜索框是否拥有焦点。
    pub focused: bool,
    /// `AutoHidden` 或窄宽折叠时搜索条是否展开。
    pub search_bar_expanded: bool,
    /// 当前高亮行索引（对应 `resolve_items` 返回切片下标）。
    pub highlighted_index: Option<usize>,
    /// 已选中的候选条目 ID 列表（单选最多 1 项，多选支持多项）。
    pub selected_ids: Vec<String>,
    /// 纯内存 MRU 搜索历史列表（最新在最前）。
    pub history: Vec<SearchHistoryEntry>,
    /// 单调递增查询序列号（用于外部异步结果防乱序覆盖）。
    pub query_seq: u64,
    /// 外部异步模式下已应用的结果集。
    pub external_items: Vec<SearchItem>,
    /// 最近一次指针位置（用于 1.5px 位移死区判断）。
    pub last_pointer_pos: Option<Vec2>,
    /// 当前高亮是否由指针模式主导。
    pub pointer_mode: bool,
    /// 最近一次 Light-Dismiss 外部点击关闭时间戳（毫秒）。
    pub last_outside_dismiss_ms: Option<u64>,
    /// 本地查询结果缓存（绑定查询串、[`SearchConfig`] 与全局拼音配置版本号）。
    pub cache: SearchCache<usize>,
    /// 下拉列表当前垂直滚动偏移量（逻辑像素）。
    pub scroll_offset_y: f32,
    /// 历史记录最大容量（默认 50）。
    pub history_cap: usize,
    /// 最近一次发射下拉浮层时的列表视口高度（供 `PageUp`/`PageDown` 与滚动追踪复用）。
    pub last_list_viewport_height: Option<f32>,
    /// 下拉 Footer 右侧键盘图标触发的零闪烁二级快捷键悬停浮层状态机。
    pub dropdown_shortcut_popover: NestedHoverPopoverState,
    /// 最近一次发射记录的下拉 Footer 键盘图标按钮矩形。
    pub dropdown_footer_keyboard_rect: Rect,
}

impl Default for SearchBoxState {
    fn default() -> Self {
        Self::new()
    }
}

impl SearchBoxState {
    /// 创建初始搜索框状态。
    #[must_use]
    pub fn new() -> Self {
        Self {
            edit: TextEditState::new(),
            open: false,
            focused: false,
            search_bar_expanded: false,
            highlighted_index: None,
            selected_ids: Vec::new(),
            history: Vec::new(),
            query_seq: 0,
            external_items: Vec::new(),
            last_pointer_pos: None,
            pointer_mode: false,
            last_outside_dismiss_ms: None,
            cache: SearchCache::new(),
            scroll_offset_y: 0.0,
            history_cap: SEARCH_BOX_DEFAULT_HISTORY_CAP,
            last_list_viewport_height: None,
            dropdown_shortcut_popover: NestedHoverPopoverState::new(),
            dropdown_footer_keyboard_rect: Rect::ZERO,
        }
    }

    /// 推进下拉 Footer 二级快捷键悬停浮层状态机，返回可见性是否变化。
    pub fn update_dropdown_hover(&mut self, pos: Vec2, now_ms: u64) -> bool {
        if !self.open {
            if self.dropdown_shortcut_popover.open {
                self.dropdown_shortcut_popover.close();
                return true;
            }
            return false;
        }
        self.dropdown_shortcut_popover.update_pointer(pos, now_ms)
    }

    /// 判断点 `pos` 是否命中一级下拉浮层或展开中的二级快捷键浮层（含安全桥接区）。
    #[must_use]
    pub fn owns_popup_point(&self, popup_rect: Rect, pos: Vec2) -> bool {
        if !self.open {
            return false;
        }
        let in_popup = !popup_rect.is_empty() && popup_rect.contains_point(pos);
        in_popup
            || (self.dropdown_shortcut_popover.open
                && self.dropdown_shortcut_popover.contains_point(pos))
    }

    /// 返回当前查询文本。
    #[must_use]
    pub fn query(&self) -> &str {
        self.edit.text()
    }

    /// 返回是否处于输入法组合态。
    #[must_use]
    pub const fn is_composing(&self) -> bool {
        self.edit.preedit().is_some()
    }

    /// 判断指定 `id` 是否处于选中状态。
    #[must_use]
    pub fn is_selected(&self, id: &str) -> bool {
        self.selected_ids.iter().any(|existing| existing == id)
    }

    /// 写入一条 MRU 历史记录（去重并置顶，超过上限淘汰最旧条目）。
    pub fn push_history(&mut self, query: impl Into<String>, title: impl Into<String>) {
        let query = query.into();
        let trimmed = query.trim().to_owned();
        if trimmed.is_empty() {
            return;
        }
        let title = title.into();
        let id = format!("history:{trimmed}");
        self.history
            .retain(|entry| entry.id != id && entry.query != trimmed);
        self.history
            .insert(0, SearchHistoryEntry::new(id, trimmed, title));
        if self.history.len() > self.history_cap {
            self.history.truncate(self.history_cap);
        }
    }

    /// 按历史条目 ID 或查询文本删除单条历史记录。
    pub fn delete_history_item(&mut self, id: &str) -> bool {
        let before = self.history.len();
        self.history
            .retain(|entry| entry.id != id && entry.query != id);
        self.history.len() != before
    }

    /// 清空全部内存搜索历史。
    pub fn clear_history(&mut self) {
        self.history.clear();
    }

    /// 应用外部异步查询结果；若 `seq < self.query_seq` 则视为过期乱序回包并丢弃。
    pub fn apply_external_results(&mut self, seq: u64, items: Vec<SearchItem>) -> bool {
        if seq < self.query_seq {
            return false;
        }
        self.query_seq = seq;
        self.external_items = items;
        self.scroll_offset_y = 0.0;
        self.highlighted_index = self
            .external_items
            .iter()
            .position(SearchItem::is_selectable);
        true
    }

    /// 切换选中状态。
    pub fn toggle_selected(&mut self, id: &str, mode: SearchSelectionMode) {
        match mode {
            SearchSelectionMode::Single => {
                self.selected_ids.clear();
                self.selected_ids.push(id.to_owned());
            }
            SearchSelectionMode::Multiple => {
                if let Some(pos) = self.selected_ids.iter().position(|s| s == id) {
                    self.selected_ids.remove(pos);
                } else {
                    self.selected_ids.push(id.to_owned());
                }
            }
        }
    }

    /// 解析当前应展示的候选行列表（整合历史记录、本地 [`SearchMatcher`]、外部结果与自定义提交项）。
    pub fn resolve_items(&mut self, desc: &SearchBoxDesc) -> Vec<ResolvedSearchItem> {
        let query = self.edit.text().to_owned();
        let trimmed = query.trim().to_owned();

        if trimmed.is_empty() {
            let mut out = Vec::new();
            if desc.record_history && !self.history.is_empty() && desc.max_history_display > 0 {
                for entry in self.history.iter().take(desc.max_history_display) {
                    out.push(ResolvedSearchItem {
                        item: SearchItem::new(entry.id.clone(), entry.title.clone())
                            .with_leading_icon(FluentIcon::Refresh),
                        title_char_ranges: Vec::new(),
                        score: 0,
                        is_history: true,
                    });
                }
            }
            let base_items = match desc.source {
                SearchSource::Local => &desc.items,
                SearchSource::External { .. } => {
                    if self.external_items.is_empty() {
                        &desc.items
                    } else {
                        &self.external_items
                    }
                }
            };
            for item in base_items {
                out.push(ResolvedSearchItem {
                    item: item.clone(),
                    title_char_ranges: Vec::new(),
                    score: 0,
                    is_history: false,
                });
            }
            return out;
        }

        let mut resolved = match desc.source {
            SearchSource::Local => self.resolve_local(desc, &trimmed),
            SearchSource::External { .. } => self
                .external_items
                .iter()
                .map(|item| ResolvedSearchItem {
                    item: item.clone(),
                    title_char_ranges: Vec::new(),
                    score: 0,
                    is_history: false,
                })
                .collect(),
        };

        if desc.allow_custom_input {
            let has_exact = resolved
                .iter()
                .any(|r| r.item.is_selectable() && r.item.title.eq_ignore_ascii_case(&trimmed));
            if !has_exact {
                resolved.push(ResolvedSearchItem {
                    item: SearchItem::custom_add(trimmed),
                    title_char_ranges: Vec::new(),
                    score: 0,
                    is_history: false,
                });
            }
        }

        resolved
    }

    fn resolve_local(&mut self, desc: &SearchBoxDesc, trimmed: &str) -> Vec<ResolvedSearchItem> {
        let cache_usable = self
            .cache
            .get(trimmed, &desc.search_config)
            .is_some_and(|entries| entries.iter().all(|(idx, _)| *idx < desc.items.len()));

        if !cache_usable {
            let matcher = SearchMatcher::with_config(desc.search_config);
            let mut hits: Vec<(usize, SearchOutcome)> = Vec::new();
            for (idx, item) in desc.items.iter().enumerate() {
                if !item.kind.is_interactive() {
                    continue;
                }
                let mut fields = [
                    SearchField::new(&item.title, 100),
                    SearchField::new("", 60),
                    SearchField::new("", 40),
                ];
                let mut field_len = 1usize;
                if let Some(sub) = item.subtitle.as_deref() {
                    fields[field_len] = SearchField::new(sub, 60);
                    field_len += 1;
                }
                if let Some(kw) = item.keywords.as_deref() {
                    fields[field_len] = SearchField::new(kw, 40);
                    field_len += 1;
                }
                if let Some(outcome) =
                    matcher.match_fields_with_recency(&fields[..field_len], trimmed, item.recency)
                {
                    hits.push((idx, outcome));
                }
            }
            hits.sort_by(|(idx_a, out_a), (idx_b, out_b)| {
                out_b.score.cmp(&out_a.score).then_with(|| idx_a.cmp(idx_b))
            });
            self.cache.update(trimmed, desc.search_config, hits);
        }

        self.cache
            .results()
            .iter()
            .filter_map(|(idx, outcome)| {
                let item = desc.items.get(*idx)?.clone();
                let title_char_ranges = outcome
                    .field_matches
                    .iter()
                    .find(|fm| fm.field_index == 0)
                    .map(|fm| fm.char_ranges.clone())
                    .unwrap_or_default();
                Some(ResolvedSearchItem {
                    item,
                    title_char_ranges,
                    score: outcome.score,
                    is_history: false,
                })
            })
            .collect()
    }

    /// 计算 `InlineGhost` 补全模式下的幽灵后缀文本。
    #[must_use]
    pub fn inline_ghost_suffix(&mut self, desc: &SearchBoxDesc) -> Option<String> {
        if desc.completion != CompletionMode::InlineGhost {
            return None;
        }
        let query = self.edit.text().to_owned();
        if query.is_empty() {
            return None;
        }
        let resolved = self.resolve_items(desc);
        let candidate = self
            .highlighted_index
            .and_then(|idx| resolved.get(idx))
            .filter(|r| r.item.is_selectable())
            .or_else(|| resolved.iter().find(|r| r.item.is_selectable()))?;

        let query_char_count = query.chars().count();
        let title_prefix: String = candidate
            .item
            .title
            .chars()
            .take(query_char_count)
            .collect();
        if title_prefix.eq_ignore_ascii_case(&query) {
            let suffix: String = candidate
                .item
                .title
                .chars()
                .skip(query_char_count)
                .collect();
            if suffix.is_empty() {
                None
            } else {
                Some(suffix)
            }
        } else {
            None
        }
    }
}

/// 搜索框可识别的键盘按键。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum SearchBoxKey {
    /// 向下箭头。
    ArrowDown,
    /// 向上箭头。
    ArrowUp,
    /// 向下翻页。
    PageDown,
    /// 向上翻页。
    PageUp,
    /// Home 键。
    Home,
    /// End 键。
    End,
    /// 回车提交。
    Enter,
    /// Escape 键。
    Escape,
    /// Tab 键。
    Tab,
    /// 向右箭头。
    ArrowRight,
    /// Delete 键。
    Delete,
    /// 字符键（配合 `ctrl` 支持 `Ctrl+N`/`Ctrl+P`）。
    Char(char),
}

/// 搜索框状态机输入事件。
#[derive(Clone, Debug, PartialEq)]
pub enum SearchBoxEvent {
    /// 转发给底层单行文本编辑器的文本/IME/剪贴板事件。
    Text(TextInputEvent),
    /// 键盘按键事件（含修饰键状态）。
    Key {
        /// 按键类型。
        key: SearchBoxKey,
        /// Ctrl 修饰键是否按下。
        ctrl: bool,
        /// Alt 修饰键是否按下。
        alt: bool,
        /// Shift 修饰键是否按下。
        shift: bool,
    },
    /// 指针移动事件（含 1.5px 死区判断）。
    PointerMove {
        /// 当前指针坐标。
        pos: Vec2,
        /// 命中的下拉行索引（无则为 `None`）。
        hovered_index: Option<usize>,
    },
    /// 获得焦点事件。
    FocusGained {
        /// 当前单调时间戳（毫秒）。
        now_ms: u64,
    },
    /// 失去焦点事件。
    FocusLost,
    /// 点击弹层外部触发 Light-Dismiss 关闭。
    OutsideDismiss {
        /// 当前单调时间戳（毫秒）。
        now_ms: u64,
    },
    /// 点击搜索框或折叠触发按钮。
    ClickTrigger {
        /// 当前单调时间戳（毫秒）。
        now_ms: u64,
    },
    /// 点击右侧清空按钮。
    ClickClear,
    /// 点击下拉列表中的指定行。
    ClickItem {
        /// 解析列表中的行索引。
        index: usize,
    },
    /// 点击历史记录右侧单条删除按钮。
    ClickDeleteHistory {
        /// 历史条目 ID。
        id: String,
    },
    /// `AutoHidden` 模式下键入字符触发 Type-to-Search 展开。
    TypeToSearchChar(char),
}

/// 四段式 `Escape` 归约所触发的具体阶段。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum SearchBoxEscapeStage {
    /// ① 取消激活的 IME 组合输入。
    ImeCancel,
    /// ② 清空非空查询并保持焦点。
    QueryCleared,
    /// ③ 收起展开的下拉面板。
    DropdownClosed,
    /// ④ 搜索框失焦并收起。
    Blurred,
}

/// 搜索框归约输出结果。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SearchBoxOutcome {
    /// 事件是否被消费。
    pub handled: bool,
    /// 查询字符串是否发生变化（已自增 `query_seq`）。
    pub query_changed: bool,
    /// 普通候选项提交的条目 ID。
    pub submitted: Option<String>,
    /// 自定义项提交的查询文本。
    pub custom_submitted: Option<String>,
    /// 被删除的历史条目 ID。
    pub history_deleted: Option<String>,
    /// 键盘导航请求滚动入视口的行索引。
    pub scroll_into_index: Option<usize>,
    /// 本次 `Escape` 触发的阶段。
    pub escape_stage: Option<SearchBoxEscapeStage>,
    /// 底层文本编辑器归约结果。
    pub text_outcome: TextInputOutcome,
}

/// 推进搜索框状态机并产出行为结果。
pub fn reduce_search_box(
    desc: &SearchBoxDesc,
    state: &mut SearchBoxState,
    event: &SearchBoxEvent,
) -> SearchBoxOutcome {
    if desc.disabled {
        return SearchBoxOutcome::default();
    }

    match event {
        SearchBoxEvent::Text(text_event) => {
            let ti_desc = desc.text_input_desc();
            let text_outcome = reduce_text_input(&ti_desc, &mut state.edit, text_event);
            let out = SearchBoxOutcome {
                handled: text_outcome.changed
                    || text_outcome.copied.is_some()
                    || text_outcome.cut.is_some()
                    || text_outcome.paste_requested,
                query_changed: text_outcome.changed,
                text_outcome,
                ..SearchBoxOutcome::default()
            };
            if out.query_changed {
                on_query_mutated(desc, state);
            }
            out
        }
        SearchBoxEvent::TypeToSearchChar(ch) => {
            if desc.visibility == SearchVisibility::AutoHidden {
                state.search_bar_expanded = true;
            }
            state.focused = true;
            let mut buf = [0u8; 4];
            let s = ch.encode_utf8(&mut buf);
            let ti_desc = desc.text_input_desc();
            let text_outcome = reduce_text_input(
                &ti_desc,
                &mut state.edit,
                &TextInputEvent::Insert(s.to_owned()),
            );
            if text_outcome.changed {
                on_query_mutated(desc, state);
            }
            SearchBoxOutcome {
                handled: true,
                query_changed: text_outcome.changed,
                text_outcome,
                ..SearchBoxOutcome::default()
            }
        }
        SearchBoxEvent::Key {
            key,
            ctrl,
            alt,
            shift,
        } => reduce_key(desc, state, *key, *ctrl, *alt, *shift),
        SearchBoxEvent::PointerMove { pos, hovered_index } => {
            if let Some(last) = state.last_pointer_pos {
                let delta = *pos - last;
                let dist_sq = delta.x * delta.x + delta.y * delta.y;
                if dist_sq <= SEARCH_BOX_POINTER_DEADZONE_PX * SEARCH_BOX_POINTER_DEADZONE_PX {
                    return SearchBoxOutcome::default();
                }
            }
            state.last_pointer_pos = Some(*pos);
            state.pointer_mode = true;
            let resolved = state.resolve_items(desc);
            if let Some(idx) = *hovered_index {
                if resolved.get(idx).is_some_and(|r| r.item.is_selectable()) {
                    state.highlighted_index = Some(idx);
                    return SearchBoxOutcome {
                        handled: true,
                        ..SearchBoxOutcome::default()
                    };
                }
            }
            SearchBoxOutcome::default()
        }
        SearchBoxEvent::FocusGained { now_ms } => {
            let within_guard = state.last_outside_dismiss_ms.is_some_and(|dismiss_ms| {
                *now_ms >= dismiss_ms && (*now_ms - dismiss_ms) < SEARCH_BOX_DISMISS_GUARD_MS
            });
            state.focused = true;
            if !within_guard && desc.mode == SearchBoxMode::DropdownSuggest {
                state.open = true;
                ensure_valid_highlight(desc, state);
            }
            SearchBoxOutcome {
                handled: true,
                ..SearchBoxOutcome::default()
            }
        }
        SearchBoxEvent::FocusLost => {
            state.focused = false;
            state.open = false;
            state.dropdown_shortcut_popover.close();
            state.edit.cancel_composition();
            state.edit.set_cursor(state.edit.cursor(), false);
            SearchBoxOutcome {
                handled: true,
                ..SearchBoxOutcome::default()
            }
        }
        SearchBoxEvent::OutsideDismiss { now_ms } => {
            state.open = false;
            state.focused = false;
            state.dropdown_shortcut_popover.close();
            state.edit.cancel_composition();
            state.edit.set_cursor(state.edit.cursor(), false);
            state.last_outside_dismiss_ms = Some(*now_ms);
            SearchBoxOutcome {
                handled: true,
                ..SearchBoxOutcome::default()
            }
        }
        SearchBoxEvent::ClickTrigger { now_ms } => {
            let within_guard = state.last_outside_dismiss_ms.is_some_and(|dismiss_ms| {
                *now_ms >= dismiss_ms && (*now_ms - dismiss_ms) < SEARCH_BOX_DISMISS_GUARD_MS
            });
            if within_guard {
                return SearchBoxOutcome {
                    handled: true,
                    ..SearchBoxOutcome::default()
                };
            }
            state.focused = true;
            state.search_bar_expanded = true;
            if desc.mode == SearchBoxMode::DropdownSuggest {
                state.open = true;
                ensure_valid_highlight(desc, state);
            }
            SearchBoxOutcome {
                handled: true,
                ..SearchBoxOutcome::default()
            }
        }
        SearchBoxEvent::ClickClear => {
            if state.edit.text().is_empty() {
                return SearchBoxOutcome::default();
            }
            state.edit.set_text("");
            state.focused = true;
            on_query_mutated(desc, state);
            SearchBoxOutcome {
                handled: true,
                query_changed: true,
                ..SearchBoxOutcome::default()
            }
        }
        SearchBoxEvent::ClickItem { index } => submit_at_index(desc, state, *index),
        SearchBoxEvent::ClickDeleteHistory { id } => {
            if state.delete_history_item(id) {
                SearchBoxOutcome {
                    handled: true,
                    history_deleted: Some(id.clone()),
                    ..SearchBoxOutcome::default()
                }
            } else {
                SearchBoxOutcome::default()
            }
        }
    }
}

fn on_query_mutated(desc: &SearchBoxDesc, state: &mut SearchBoxState) {
    state.query_seq = state.query_seq.saturating_add(1);
    state.cache.invalidate();
    state.scroll_offset_y = 0.0;
    if desc.mode == SearchBoxMode::DropdownSuggest {
        state.open = true;
    }
    if desc.visibility == SearchVisibility::AutoHidden {
        state.search_bar_expanded = true;
    }
    let resolved = state.resolve_items(desc);
    state.highlighted_index = resolved.iter().position(|r| r.item.is_selectable());
}

fn ensure_valid_highlight(desc: &SearchBoxDesc, state: &mut SearchBoxState) {
    let resolved = state.resolve_items(desc);
    let current_ok = state
        .highlighted_index
        .and_then(|idx| resolved.get(idx))
        .is_some_and(|r| r.item.is_selectable());
    if !current_ok {
        state.highlighted_index = resolved.iter().position(|r| r.item.is_selectable());
    }
}

fn reduce_key(
    desc: &SearchBoxDesc,
    state: &mut SearchBoxState,
    key: SearchBoxKey,
    ctrl: bool,
    alt: bool,
    shift: bool,
) -> SearchBoxOutcome {
    let effective_key = match key {
        SearchBoxKey::Char('n' | 'N') if ctrl => SearchBoxKey::ArrowDown,
        SearchBoxKey::Char('p' | 'P') if ctrl => SearchBoxKey::ArrowUp,
        other => other,
    };

    match effective_key {
        SearchBoxKey::ArrowDown => {
            state.pointer_mode = false;
            if !state.open && desc.mode == SearchBoxMode::DropdownSuggest {
                state.open = true;
                ensure_valid_highlight(desc, state);
                return SearchBoxOutcome {
                    handled: true,
                    scroll_into_index: state.highlighted_index,
                    ..SearchBoxOutcome::default()
                };
            }
            let moved = move_highlight(desc, state, 1, true);
            if moved {
                if let Some(idx) = state.highlighted_index {
                    scroll_index_into_view(desc, state, idx);
                }
            }
            SearchBoxOutcome {
                handled: moved,
                scroll_into_index: if moved { state.highlighted_index } else { None },
                ..SearchBoxOutcome::default()
            }
        }
        SearchBoxKey::ArrowUp => {
            state.pointer_mode = false;
            if !state.open && desc.mode == SearchBoxMode::DropdownSuggest {
                return SearchBoxOutcome::default();
            }
            let moved = move_highlight(desc, state, -1, true);
            if moved {
                if let Some(idx) = state.highlighted_index {
                    scroll_index_into_view(desc, state, idx);
                }
            }
            SearchBoxOutcome {
                handled: moved,
                scroll_into_index: if moved { state.highlighted_index } else { None },
                ..SearchBoxOutcome::default()
            }
        }
        SearchBoxKey::PageDown | SearchBoxKey::PageUp => {
            state.pointer_mode = false;
            let row_h = desc.row_height.max(1.0);
            let effective_popup_h = state.last_list_viewport_height.unwrap_or(row_h * 8.0);
            let page_rows =
                ((effective_popup_h / desc.row_height.max(1.0)).floor() as isize).max(1);
            let delta = if matches!(effective_key, SearchBoxKey::PageDown) {
                page_rows
            } else {
                -page_rows
            };
            let moved = move_highlight(desc, state, delta, false);
            if moved {
                if let Some(idx) = state.highlighted_index {
                    scroll_index_into_view(desc, state, idx);
                }
            }
            SearchBoxOutcome {
                handled: moved,
                scroll_into_index: if moved { state.highlighted_index } else { None },
                ..SearchBoxOutcome::default()
            }
        }
        SearchBoxKey::Home | SearchBoxKey::End => {
            if state.focused && !state.edit.text().is_empty() && !alt {
                let ti_event = if matches!(effective_key, SearchBoxKey::Home) {
                    TextInputEvent::Home { extend: shift }
                } else {
                    TextInputEvent::End { extend: shift }
                };
                let ti_desc = desc.text_input_desc();
                let text_outcome = reduce_text_input(&ti_desc, &mut state.edit, &ti_event);
                return SearchBoxOutcome {
                    handled: text_outcome.changed,
                    text_outcome,
                    ..SearchBoxOutcome::default()
                };
            }
            state.pointer_mode = false;
            let resolved = state.resolve_items(desc);
            let target = if matches!(effective_key, SearchBoxKey::Home) {
                resolved.iter().position(|r| r.item.is_selectable())
            } else {
                resolved.iter().rposition(|r| r.item.is_selectable())
            };
            if let Some(idx) = target {
                state.highlighted_index = Some(idx);
                scroll_index_into_view(desc, state, idx);
                SearchBoxOutcome {
                    handled: true,
                    scroll_into_index: Some(idx),
                    ..SearchBoxOutcome::default()
                }
            } else {
                SearchBoxOutcome::default()
            }
        }
        SearchBoxKey::Enter => {
            // 严格遵守 ADR-0011：IME 组合态绝不提交搜索。
            if state.edit.preedit().is_some() {
                return SearchBoxOutcome::default();
            }
            let resolved = state.resolve_items(desc);
            if let Some(idx) = state.highlighted_index {
                return submit_at_index(desc, state, idx);
            }
            // 单结果快选：无显式高亮但仅有一个可选项时直接提交。
            let selectable: Vec<usize> = resolved
                .iter()
                .enumerate()
                .filter(|(_, r)| r.item.is_selectable())
                .map(|(i, _)| i)
                .collect();
            if selectable.len() == 1 {
                return submit_at_index(desc, state, selectable[0]);
            }
            SearchBoxOutcome::default()
        }
        SearchBoxKey::Escape => reduce_escape(desc, state),
        SearchBoxKey::Tab => match desc.completion {
            CompletionMode::None => SearchBoxOutcome::default(),
            CompletionMode::TabFill => apply_tab_fill(desc, state),
            CompletionMode::InlineGhost => apply_inline_ghost(desc, state),
        },
        SearchBoxKey::ArrowRight => {
            if desc.completion == CompletionMode::InlineGhost
                && state.edit.cursor() == state.edit.text().len()
                && state.inline_ghost_suffix(desc).is_some()
            {
                return apply_inline_ghost(desc, state);
            }
            let ti_desc = desc.text_input_desc();
            let text_outcome = reduce_text_input(
                &ti_desc,
                &mut state.edit,
                &TextInputEvent::MoveRight { extend: shift },
            );
            SearchBoxOutcome {
                handled: text_outcome.changed,
                text_outcome,
                ..SearchBoxOutcome::default()
            }
        }
        SearchBoxKey::Delete if shift => {
            let resolved = state.resolve_items(desc);
            if let Some(idx) = state.highlighted_index {
                if let Some(entry) = resolved.get(idx).filter(|r| r.is_history) {
                    let id = entry.item.id.clone();
                    if state.delete_history_item(&id) {
                        ensure_valid_highlight(desc, state);
                        return SearchBoxOutcome {
                            handled: true,
                            history_deleted: Some(id),
                            ..SearchBoxOutcome::default()
                        };
                    }
                }
            }
            SearchBoxOutcome::default()
        }
        SearchBoxKey::Delete => {
            let ti_desc = desc.text_input_desc();
            let text_outcome =
                reduce_text_input(&ti_desc, &mut state.edit, &TextInputEvent::Delete);
            if text_outcome.changed {
                on_query_mutated(desc, state);
            }
            SearchBoxOutcome {
                handled: text_outcome.changed,
                query_changed: text_outcome.changed,
                text_outcome,
                ..SearchBoxOutcome::default()
            }
        }
        SearchBoxKey::Char(_) => SearchBoxOutcome::default(),
    }
}

fn reduce_escape(desc: &SearchBoxDesc, state: &mut SearchBoxState) -> SearchBoxOutcome {
    if !state.focused && !state.open && state.query().is_empty() && !state.is_composing() {
        return SearchBoxOutcome::default();
    }
    // 四段式 Escape：① IME 组合态 -> 取消组合。
    if state.edit.cancel_composition() {
        return SearchBoxOutcome {
            handled: true,
            escape_stage: Some(SearchBoxEscapeStage::ImeCancel),
            ..SearchBoxOutcome::default()
        };
    }
    // ② 查询非空 -> 清空查询并保持焦点。
    if !state.edit.text().is_empty() {
        state.edit.set_text("");
        state.query_seq = state.query_seq.saturating_add(1);
        state.cache.invalidate();
        state.scroll_offset_y = 0.0;
        let resolved = state.resolve_items(desc);
        state.highlighted_index = resolved.iter().position(|r| r.item.is_selectable());
        return SearchBoxOutcome {
            handled: true,
            query_changed: true,
            escape_stage: Some(SearchBoxEscapeStage::QueryCleared),
            ..SearchBoxOutcome::default()
        };
    }
    // ③ 下拉面板仍展开 -> 收起下拉。
    if state.open {
        state.open = false;
        state.dropdown_shortcut_popover.close();
        return SearchBoxOutcome {
            handled: true,
            escape_stage: Some(SearchBoxEscapeStage::DropdownClosed),
            ..SearchBoxOutcome::default()
        };
    }
    // ④ 已收起 -> 失焦并折叠 AutoHidden。
    let was_active = state.focused || state.search_bar_expanded;
    state.focused = false;
    if desc.visibility == SearchVisibility::AutoHidden {
        state.search_bar_expanded = false;
    }
    SearchBoxOutcome {
        handled: was_active,
        escape_stage: Some(SearchBoxEscapeStage::Blurred),
        ..SearchBoxOutcome::default()
    }
}

fn scroll_index_into_view(desc: &SearchBoxDesc, state: &mut SearchBoxState, idx: usize) {
    let row_h = desc.row_height.max(1.0);
    let list_h = state
        .last_list_viewport_height
        .unwrap_or(row_h * 8.0)
        .max(row_h);
    let item_top = idx as f32 * row_h;
    let item_bottom = item_top + row_h;
    if item_top < state.scroll_offset_y {
        state.scroll_offset_y = item_top;
    } else if item_bottom > state.scroll_offset_y + list_h {
        state.scroll_offset_y = (item_bottom - list_h).max(0.0);
    }
}

fn move_highlight(
    desc: &SearchBoxDesc,
    state: &mut SearchBoxState,
    delta: isize,
    wrap: bool,
) -> bool {
    let resolved = state.resolve_items(desc);
    let selectable: Vec<usize> = resolved
        .iter()
        .enumerate()
        .filter(|(_, r)| r.item.is_selectable())
        .map(|(i, _)| i)
        .collect();
    if selectable.is_empty() {
        state.highlighted_index = None;
        return false;
    }

    let current_pos = state
        .highlighted_index
        .and_then(|idx| selectable.iter().position(|&cand| cand == idx));

    let next_pos = match current_pos {
        None => {
            if delta >= 0 {
                0
            } else {
                selectable.len() - 1
            }
        }
        Some(pos) => {
            let count = selectable.len() as isize;
            let raw = pos as isize + delta;
            if wrap {
                raw.rem_euclid(count) as usize
            } else {
                raw.clamp(0, count - 1) as usize
            }
        }
    };

    let target = selectable[next_pos];
    state.highlighted_index = Some(target);
    true
}

fn submit_at_index(
    desc: &SearchBoxDesc,
    state: &mut SearchBoxState,
    index: usize,
) -> SearchBoxOutcome {
    let resolved = state.resolve_items(desc);
    let Some(entry) = resolved.get(index) else {
        return SearchBoxOutcome::default();
    };
    if !entry.item.is_selectable() {
        return SearchBoxOutcome::default();
    }

    if entry.item.kind == SearchItemKind::CustomAdd {
        let custom_text = state.edit.text().trim().to_owned();
        if desc.record_history && !custom_text.is_empty() {
            state.push_history(custom_text.clone(), custom_text.clone());
        }
        state.open = false;
        return SearchBoxOutcome {
            handled: true,
            custom_submitted: Some(custom_text),
            ..SearchBoxOutcome::default()
        };
    }

    let id = entry.item.id.clone();
    let title = entry.item.title.clone();
    state.toggle_selected(&id, desc.selection_mode);
    if desc.record_history {
        let query_to_record = if state.edit.text().trim().is_empty() {
            title.clone()
        } else {
            state.edit.text().trim().to_owned()
        };
        state.push_history(query_to_record, title);
    }
    if desc.selection_mode == SearchSelectionMode::Single {
        state.open = false;
        state.dropdown_shortcut_popover.close();
    }
    SearchBoxOutcome {
        handled: true,
        submitted: Some(id),
        ..SearchBoxOutcome::default()
    }
}

fn apply_tab_fill(desc: &SearchBoxDesc, state: &mut SearchBoxState) -> SearchBoxOutcome {
    let resolved = state.resolve_items(desc);
    let Some(idx) = state.highlighted_index else {
        return SearchBoxOutcome::default();
    };
    let Some(entry) = resolved.get(idx) else {
        return SearchBoxOutcome::default();
    };
    if !entry.item.is_selectable() || entry.item.kind == SearchItemKind::CustomAdd {
        return SearchBoxOutcome::default();
    }
    state.edit.set_text(entry.item.title.clone());
    on_query_mutated(desc, state);
    SearchBoxOutcome {
        handled: true,
        query_changed: true,
        ..SearchBoxOutcome::default()
    }
}

fn apply_inline_ghost(desc: &SearchBoxDesc, state: &mut SearchBoxState) -> SearchBoxOutcome {
    let Some(suffix) = state.inline_ghost_suffix(desc) else {
        return SearchBoxOutcome::default();
    };
    let mut completed = state.edit.text().to_owned();
    completed.push_str(&suffix);
    state.edit.set_text(completed);
    on_query_mutated(desc, state);
    SearchBoxOutcome {
        handled: true,
        query_changed: true,
        ..SearchBoxOutcome::default()
    }
}

/// 发射搜索框所需的已塑形文本视觉数据（由调用方文本引擎填充，默认全空）。
#[derive(Clone, Debug, Default)]
pub struct SearchBoxVisual<'a> {
    /// 主输入框文本布局（含光标、选区与 IME 预编辑）。
    pub text_visual: TextInputVisual,
    /// 主输入框字形。
    pub input_glyphs: &'a [GlyphQuad],
    /// `InlineGhost` 模式下的半透明补全后缀字形。
    pub ghost_glyphs: &'a [GlyphQuad],
    /// 右侧快捷键徽章字形。
    pub shortcut_glyphs: &'a [GlyphQuad],
    /// 校验告警条字形。
    pub validation_glyphs: &'a [GlyphQuad],
    /// 列表行标题彩色字形切片（与可见切片对齐，可选）。
    pub row_colored_glyphs: &'a [Vec<ColoredGlyphQuad>],
    /// 列表行标题高亮底色装饰（可选）。
    pub row_decorations: &'a [Vec<SpanDecoration>],
}

/// 生成清空按钮子控制节点 ID。
#[must_use]
pub const fn search_box_clear_node(node: u64) -> u64 {
    node.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0x5342_0001
}

/// 生成下拉列表滚动容器节点 ID。
#[must_use]
pub const fn search_box_scroll_node(node: u64) -> u64 {
    node.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0x5342_0002
}

/// 生成下拉浮层唯一键。
#[must_use]
pub const fn search_box_overlay_key(node: u64) -> u64 {
    node.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0x5342_0003
}

/// 生成下拉列表行子控制节点 ID。
#[must_use]
pub const fn search_box_row_node(node: u64, row_index: usize) -> u64 {
    node.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ (0x5342_1000 + row_index as u64)
}

/// 生成历史单条删除按钮子控制节点 ID。
#[must_use]
pub const fn search_box_history_delete_node(node: u64, row_index: usize) -> u64 {
    node.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ (0x5342_2000 + row_index as u64)
}

/// 为命中行标题构建 [`RichTextLineDesc`]（复用 [`build_highlight_spans`] 语义主色高亮）。
#[must_use]
pub fn build_search_row_rich_text(
    rect: Rect,
    resolved: &ResolvedSearchItem,
    font_size: f32,
    z: u16,
) -> RichTextLineDesc {
    let base_style = TextStyle::sized(font_size);
    let spans: Vec<TextSpan> = build_highlight_spans(
        &resolved.item.title,
        &resolved.title_char_ranges,
        base_style.clone(),
        Token::TEXT_PRIMARY,
        Token::PRIMARY,
        Some(Token::PRIMARY_SOFT),
    );
    RichTextLineDesc::new(rect, resolved.item.title.clone(), spans)
        .with_base_style(base_style)
        .with_z(z)
}

/// 生成 [`SearchBoxDesc`] 内部文本编辑节点的确定性焦点键。
#[must_use]
pub const fn search_box_input_node(node: u64) -> u64 {
    node ^ 0x5352_4348_494E
}

/// 发射完整搜索框（顶栏输入区、折叠按钮、幽灵补全、校验告警条与视口虚拟化下拉浮层）。
#[must_use]
pub fn emit_search_box(
    node: u64,
    desc: &SearchBoxDesc,
    state: &mut SearchBoxState,
    control: ControlState,
    viewport: Rect,
    visual: &SearchBoxVisual<'_>,
) -> WidgetOutput {
    emit_search_box_with_shaper(node, desc, state, control, viewport, visual, |_, _, _| {
        Vec::new()
    })
}

fn resolve_search_shortcut_spec(badge: &str) -> Option<ShortcutDisplaySpec> {
    let trimmed = badge.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Ok(spec) = parse_shortcut_str(trimmed)
        && !spec.is_empty()
    {
        return Some(spec);
    }
    let tokens: Vec<KeyCapTokenIr> = trimmed
        .split('+')
        .map(str::trim)
        .filter(|part| !part.is_empty())
        .map(|part| KeyCapTokenIr::Keyboard(part.to_owned()))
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

/// 发射完整搜索框，并通过 `shape` 回调为下拉 Footer 说明文案与二级快捷键浮层塑形真实文本字形。
#[must_use]
pub fn emit_search_box_with_shaper<F>(
    node: u64,
    desc: &SearchBoxDesc,
    state: &mut SearchBoxState,
    control: ControlState,
    viewport: Rect,
    visual: &SearchBoxVisual<'_>,
    mut shape: F,
) -> WidgetOutput
where
    F: FnMut(&str, Vec2, f32) -> Vec<GlyphQuad>,
{
    let collapsed = desc.is_collapsed_width() && !state.search_bar_expanded;
    let auto_hidden_collapsed = desc.visibility == SearchVisibility::AutoHidden
        && !state.search_bar_expanded
        && !state.focused
        && state.edit.text().is_empty();

    if collapsed || auto_hidden_collapsed {
        let fill = if control.disabled {
            Token::NONE
        } else {
            match control.phase {
                crate::PointerPhase::Hovered => Token::CONTROL_HOVER,
                crate::PointerPhase::Pressed => Token::NAV_SELECTED,
                crate::PointerPhase::Idle => {
                    if control.selected {
                        Token::NAV_SELECTED
                    } else {
                        Token::NONE
                    }
                }
            }
        };
        let fg = if control.disabled {
            Token::TEXT_DISABLED
        } else if control.selected {
            Token::PRIMARY
        } else {
            Token::TEXT_PRIMARY
        };
        let primitives = vec![surface(desc.rect, SEARCH_BOX_RADIUS, fill, desc.z)];
        let search_src = IconSource::fluent(FluentIcon::Search);
        let icons = vec![
            IconDrawCommand::centered(
                search_src.clone(),
                desc.rect,
                16.0,
                IconRenderOptions::new(fg)
                    .with_disabled(control.disabled)
                    .with_z(desc.z.saturating_add(1)),
            )
            .with_motion_slot(icon_motion_action(
                0,
                &search_src,
                None,
                EnterDelayToken::Micro,
                control.disabled,
                control.selected,
                IconMotionOverride::Default,
            )),
        ];
        let search_label = if desc.label.is_empty() {
            "Search".to_owned()
        } else {
            desc.label.clone()
        };
        let mut a11y = A11yNode::new(Role::ComboBox, search_label, desc.rect)
            .clickable()
            .disabled(control.disabled)
            .expanded(false);
        if !desc.placeholder.is_empty() {
            a11y = a11y.with_placeholder(desc.placeholder.clone());
        }
        a11y.actions.insert(A11yAction::Expand);
        a11y.actions.insert(A11yAction::Collapse);
        a11y.actions.insert(A11yAction::SetValue);
        let mut collapsed_out = WidgetOutput {
            primitives,
            icons,
            hit: (!control.disabled).then(|| {
                HitRegion::new(
                    node,
                    crate::button::BUTTON_LAYER,
                    u32::from(desc.z),
                    desc.rect,
                )
                .with_cursor(CursorKind::Pointer)
            }),
            a11y: Some(a11y),
            focusable: !control.disabled,
            text_input_mode: TextInputMode::None,
            focus_visual: (control.focus_visible && !control.disabled)
                .then(|| crate::FocusVisualSpec::standard(desc.rect, SEARCH_BOX_RADIUS)),
            ..Default::default()
        };
        collapsed_out.with_focus_scope(
            FocusScope::new(ScopeId::from_raw(node))
                .with_self_focusable(true)
                .with_enabled(!control.disabled)
                .with_shortcut_context(unbound_input::commands::builtin_contexts::SEARCH),
            |_| {},
        );
        return collapsed_out;
    }

    let ti_desc = desc.text_input_desc();
    let mut input_glyphs = visual.input_glyphs.to_vec();
    let mut out = emit_text_input(
        node,
        &ti_desc,
        control,
        &state.edit,
        &visual.text_visual,
        &mut input_glyphs,
    );
    // 将文本内容区局部裁剪收窄到放大镜图标槽与右侧清空按钮/快捷键徽章之间，防止长查询文本遮挡装饰元素。
    let text_clip_rect = desc.text_content_rect(!state.edit.text().is_empty(), control.disabled);
    if let Some(clip) = out.clips.get_mut(TEXT_INPUT_CLIP_IDX as usize) {
        *clip = unbound_gpu::GpuClipNode::from_aabb(text_clip_rect.to_min_max_array());
    }
    // 按 #1121 混合模型包裹外层自聚焦 FocusScope，并在内部挂载携带 TextInputMode 的编辑节点。
    let inner_emits: Vec<_> = core::mem::take(&mut out.focus_emits)
        .into_iter()
        .filter(|emit| !matches!(emit, crate::FocusEmit::Node(n) if n.id == FocusId::new(node)))
        .collect();
    let inner_input_mode = out.text_input_mode;
    out.with_focus_scope(
        FocusScope::new(ScopeId::from_raw(node))
            .with_self_focusable(true)
            .with_enabled(!control.disabled && !desc.disabled)
            .with_shortcut_context(unbound_input::commands::builtin_contexts::SEARCH),
        |o| {
            o.push_focus_node(
                FocusNode::new(FocusId::new(search_box_input_node(node)))
                    .with_enabled(!control.disabled && !desc.disabled)
                    .with_text_input(inner_input_mode)
                    .with_shortcut_context(unbound_input::commands::builtin_contexts::TEXT_INPUT),
            );
            o.focus_emits.extend(inner_emits);
        },
    );

    // 将主无障碍角色升级为 Role::ComboBox 并附带展开状态。
    let search_label = if desc.label.is_empty() {
        "Search".to_owned()
    } else {
        desc.label.clone()
    };
    let mut combo_a11y = A11yNode::new(Role::ComboBox, search_label, desc.rect)
        .clickable()
        .disabled(control.disabled)
        .expanded(state.open)
        .with_value(state.edit.text().to_owned());
    if !desc.placeholder.is_empty() {
        combo_a11y = combo_a11y.with_placeholder(desc.placeholder.clone());
    }
    if let Some(hl) = state.highlighted_index {
        combo_a11y = combo_a11y.with_active_descendant(search_box_row_node(node, hl));
    }
    combo_a11y.actions.insert(A11yAction::Expand);
    combo_a11y.actions.insert(A11yAction::Collapse);
    combo_a11y.actions.insert(A11yAction::SetValue);
    out.a11y = Some(combo_a11y);

    // 左侧放大镜图标。
    let search_icon_rect = Rect::new(
        desc.rect.origin.x + 6.0,
        desc.rect.origin.y + (desc.rect.height() - 16.0) * 0.5,
        16.0,
        16.0,
    );
    out.icons.push(
        IconDrawCommand::centered(
            IconSource::fluent(FluentIcon::Search),
            search_icon_rect,
            16.0,
            IconRenderOptions::new(if control.disabled {
                Token::TEXT_DISABLED
            } else {
                Token::TEXT_SECONDARY
            })
            .with_disabled(control.disabled)
            .with_z(desc.z.saturating_add(1)),
        )
        .with_clip(0),
    );

    // InlineGhost 幽灵后缀字形同样绑定至文本内容区局部裁剪节点，避免溢出搜索框右缘。
    if desc.completion == CompletionMode::InlineGhost && !visual.ghost_glyphs.is_empty() {
        let ghost_start = out.primitives.len();
        emit_glyphs(
            visual.ghost_glyphs,
            Token::TEXT_SECONDARY,
            desc.z.saturating_add(1),
            &mut out.primitives,
            &mut out.payloads,
        );
        for prim in &mut out.primitives[ghost_start..] {
            prim.clip_idx = TEXT_INPUT_CLIP_IDX;
        }
    }

    // 非空查询时渲染右侧清空按钮（FluentIcon::Close）。
    if !state.edit.text().is_empty() && !control.disabled {
        let clear_rect = desc.clear_button_rect();
        let clear_key = search_box_clear_node(node);
        let clear_src = IconSource::fluent(FluentIcon::Close);
        out.icons.push(
            IconDrawCommand::centered(
                clear_src.clone(),
                clear_rect,
                12.0,
                IconRenderOptions::new(Token::TEXT_SECONDARY).with_z(desc.z.saturating_add(2)),
            )
            .with_clip(0)
            .with_motion_slot(icon_motion_action(
                1,
                &clear_src,
                Some(clear_key),
                EnterDelayToken::Micro,
                false,
                false,
                IconMotionOverride::Default,
            )),
        );
        out.with_sub_control(
            clear_key,
            HitRegion::new(clear_key, CONTROL_LAYER, u32::from(desc.z) + 2, clear_rect)
                .with_shape(Shape::Rounded {
                    radii: [SEARCH_BOX_RADIUS; 4],
                    corner_n: 2.0,
                })
                .with_cursor(CursorKind::Pointer),
            A11yNode::new(Role::Button, "Clear search", clear_rect).clickable(),
            true,
        );
    } else if let Some(badge) = desc.shortcut_badge.as_deref()
        && let Some(spec) = resolve_search_shortcut_spec(badge)
    {
        // 查询为空且配置了快捷键提示时在右侧统一走 `ShortcutHint`（`Plain`, `Sm`）渲染。
        let kbd_start = out.primitives.len();
        let hint_h = KbdSize::Sm.height();
        let hint_y = desc.rect.origin.y + (desc.rect.height() - hint_h) * 0.5;
        let max_avail_w = (desc.rect.width() - ICON_SLOT_WIDTH - 12.0).max(0.0);
        if visual.shortcut_glyphs.is_empty() {
            let mut hint_desc = ShortcutHintDesc::from_spec(
                Rect::new(
                    desc.rect.origin.x + ICON_SLOT_WIDTH,
                    hint_y,
                    max_avail_w,
                    hint_h,
                ),
                spec,
            )
            .with_size(KbdSize::Sm)
            .with_variant(KbdVariant::Plain)
            .with_available_width(Some(max_avail_w))
            .with_overflow_policy(OverflowPolicy::Hide)
            .with_z(desc.z.saturating_add(1));
            let layout = hint_desc.compute_layout_with_shaper(&mut shape);
            if !layout.is_hidden() {
                let hint_w = layout.bounds.width();
                let hint_x =
                    (desc.rect.max().x - hint_w - 6.0).max(desc.rect.origin.x + ICON_SLOT_WIDTH);
                hint_desc.rect = Rect::new(hint_x, hint_y, hint_w, hint_h);
                let hint_out = emit_shortcut_hint_with_shaper(
                    node ^ 0x5342_0005,
                    &hint_desc,
                    control,
                    &mut shape,
                );
                out.append_child_primitives(hint_out);
            }
        } else {
            // 兼容旧调用方预塑形 `visual.shortcut_glyphs` 路径（同样以 `Plain` 零键帽底板渲染）。
            let kbd_size = KbdSize::Sm;
            let kbd_w = kbd_size.measure_key_width(badge);
            let kbd_rect = Rect::new(
                (desc.rect.max().x - kbd_w - 6.0).max(desc.rect.origin.x + ICON_SLOT_WIDTH),
                hint_y,
                kbd_w,
                hint_h,
            );
            let kbd_desc = KbdDesc::new(kbd_rect, badge)
                .with_size(kbd_size)
                .with_variant(KbdVariant::Plain);
            let kbd_out = emit_kbd(node, &kbd_desc, control, visual.shortcut_glyphs);
            out.extend(kbd_out);
        }
        // 将快捷键提示图元绑定至搜索框外轮廓圆角裁剪节点（corner_clip_idx = 0），防止窄视口溢出并满足全局字形裁剪不变量。
        for prim in &mut out.primitives[kbd_start..] {
            if prim.clip_idx == unbound_gpu::CLIP_NONE {
                prim.clip_idx = 0;
            }
        }
    }

    // 实时校验告警条。
    if let Some(err_msg) = desc.validation_error.as_deref() {
        let banner_rect = desc.validation_banner_rect();
        out.primitives.push(outlined(
            banner_rect,
            SEARCH_BOX_RADIUS,
            Token::ERROR_SOFT,
            Token::ERROR,
            1.0,
            0.0,
            desc.z.saturating_add(1),
        ));
        if !visual.validation_glyphs.is_empty() {
            emit_glyphs(
                visual.validation_glyphs,
                Token::ERROR,
                desc.z.saturating_add(2),
                &mut out.primitives,
                &mut out.payloads,
            );
        }
        let alert_key = node.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0x5342_0004;
        out.sub_a11y.push((
            alert_key,
            A11yNode::new(Role::Alert, err_msg, banner_rect).with_live(Live::Assertive),
        ));
    }

    // 仅 DropdownSuggest 且展开时发射锚定浮层。
    if desc.mode == SearchBoxMode::DropdownSuggest && state.open && !control.disabled {
        emit_dropdown_overlay(node, desc, state, viewport, visual, &mut out, shape);
    }

    out
}

fn emit_dropdown_overlay<F>(
    node: u64,
    desc: &SearchBoxDesc,
    state: &mut SearchBoxState,
    viewport: Rect,
    visual: &SearchBoxVisual<'_>,
    out: &mut WidgetOutput,
    shape: F,
) where
    F: FnMut(&str, Vec2, f32) -> Vec<GlyphQuad>,
{
    let resolved = state.resolve_items(desc);
    let layout = desc.compute_dropdown_layout(resolved.len(), viewport, state.scroll_offset_y);
    let row_h = layout.row_height;
    let total_content_height = layout.total_content_height;
    let popup_rect = layout.popup_rect;
    let list_viewport = layout.list_viewport;
    let scroll_y = layout.scroll_y;
    let first_visible = layout.first_visible;
    let last_visible = layout.last_visible;

    let overlay_key = search_box_overlay_key(node);
    // 统一经 `SurfaceChrome::overlay` 响应全局 `SurfaceStyle`（含 Acrylic / Solid / Translucent / Flat）。
    let chrome = SurfaceChrome::overlay(popup_rect, 0)
        .with_node(overlay_key)
        .with_radius(SEARCH_BOX_POPUP_RADIUS)
        .with_shadow(ACRYLIC_OVERLAY_SHADOW);
    let mut overlay = OverlaySurface::popover(overlay_key, popup_rect)
        .with_surface_chrome(chrome)
        .with_motion(crate::overlay::OverlayMotionKind::PopupSlide)
        .with_placement(layout.chosen_placement);

    state.last_list_viewport_height = Some(list_viewport.height());

    // 显式声明 ScrollPersistence::Ephemeral，并锚定滚动条到浮层外框右缘与门户层。
    let scroll_area = ScrollableArea::vertical(
        search_box_scroll_node(node),
        list_viewport,
        total_content_height,
        ScrollPersistence::Ephemeral,
    )
    .with_scrollbar_host_rect(popup_rect)
    .with_layer(unbound_input::HitLayer::TransientPopup)
    .with_z(unbound_abi::LayerTier::TRANSIENT_POPUP_BASE + 100);
    out.scroll_areas.push(scroll_area);

    // 视口切片虚拟化：仅发射可见窗口内的行图元与热区。
    state.scroll_offset_y = scroll_y;

    // 为下拉列表视口创建独立裁剪节点，防止滚动或底部扩展 Footer 时列表行溢出覆盖底部栏。
    let list_clip_idx = u32::try_from(overlay.clips.len()).unwrap_or(unbound_gpu::CLIP_NONE - 1);
    overlay.clips.push(unbound_gpu::GpuClipNode::from_aabb([
        list_viewport.origin.x,
        list_viewport.origin.y,
        list_viewport.max().x,
        list_viewport.max().y,
    ]));
    let list_prim_start = overlay.primitives.len();
    let list_icon_start = overlay.icons.len();

    for (rel_idx, entry) in resolved[first_visible..last_visible].iter().enumerate() {
        let idx = first_visible + rel_idx;
        let y = list_viewport.origin.y + idx as f32 * row_h - scroll_y;
        let row_rect = Rect::new(list_viewport.origin.x, y, list_viewport.width(), row_h);

        match entry.item.kind {
            SearchItemKind::Separator => {
                let div_rect = Rect::new(
                    row_rect.origin.x + 8.0,
                    row_rect.center().y - 0.5,
                    (row_rect.width() - 16.0).max(0.0),
                    1.0,
                );
                overlay
                    .primitives
                    .push(surface(div_rect, 0.0, Token::DIVIDER, 1));
                continue;
            }
            SearchItemKind::GroupHeader => {
                overlay
                    .primitives
                    .push(surface(row_rect, 0.0, Token::NONE, 1));
                let row_key = search_box_row_node(node, idx);
                overlay.a11y.push((
                    row_key,
                    A11yNode::static_text(entry.item.title.clone(), row_rect),
                ));
                continue;
            }
            SearchItemKind::Normal | SearchItemKind::CustomAdd => {}
        }

        let is_highlighted = state.highlighted_index == Some(idx);
        emit_input_dropdown_row_highlight_with_indicator(
            &mut overlay,
            row_rect,
            is_highlighted,
            false,
            false,
            SelectionIndicatorState::new(is_highlighted, false, entry.item.disabled, false),
            1,
        );

        let mut text_left = row_rect.origin.x + 10.0;
        if desc.selection_mode == SearchSelectionMode::Multiple
            && entry.item.kind == SearchItemKind::Normal
        {
            let selected = state.is_selected(&entry.item.id);
            let cb_rect = Rect::new(
                text_left,
                row_rect.origin.y + (row_h - CHECKBOX_SIZE) * 0.5,
                CHECKBOX_SIZE,
                CHECKBOX_SIZE,
            );
            overlay.primitives.push(outlined(
                cb_rect,
                SEARCH_BOX_RADIUS,
                if selected {
                    Token::PRIMARY
                } else {
                    Token::NONE
                },
                if selected {
                    Token::PRIMARY
                } else {
                    Token::CONTROL_STROKE
                },
                1.0,
                0.0,
                2,
            ));
            if selected {
                overlay.icons.push(IconDrawCommand::centered(
                    IconSource::fluent(FluentIcon::Check),
                    cb_rect,
                    12.0,
                    IconRenderOptions::new(Token::ON_PRIMARY).with_z(3),
                ));
            }
            text_left += CHECKBOX_SIZE + 8.0;
        }

        if desc.show_leading_icons {
            if let Some(icon) = entry.item.leading_icon {
                let icon_rect = Rect::new(
                    text_left,
                    row_rect.origin.y + (row_h - 16.0) * 0.5,
                    16.0,
                    16.0,
                );
                overlay.icons.push(IconDrawCommand::centered(
                    IconSource::fluent(icon),
                    icon_rect,
                    16.0,
                    IconRenderOptions::new(if entry.item.disabled {
                        Token::TEXT_DISABLED
                    } else {
                        Token::TEXT_SECONDARY
                    })
                    .with_disabled(entry.item.disabled)
                    .with_z(2),
                ));
                text_left += 22.0;
            }
        }

        let text_rect = Rect::new(
            text_left,
            row_rect.origin.y,
            (row_rect.max().x - text_left - if entry.is_history { 28.0 } else { 8.0 }).max(0.0),
            row_h,
        );
        let rich_desc = build_search_row_rich_text(text_rect, entry, desc.font_size, 2);
        let slice_offset = idx.saturating_sub(first_visible);
        let colored_quads = visual
            .row_colored_glyphs
            .get(slice_offset)
            .map(Vec::as_slice)
            .unwrap_or(&[]);
        let decorations = visual
            .row_decorations
            .get(slice_offset)
            .map(Vec::as_slice)
            .unwrap_or(&[]);
        if !colored_quads.is_empty() || !decorations.is_empty() {
            let row_key = search_box_row_node(node, idx);
            let rich_out = crate::rich_text_line::emit_rich_text_line(
                row_key,
                &rich_desc,
                colored_quads,
                decorations,
                ControlState {
                    disabled: entry.item.disabled,
                    ..ControlState::default()
                },
            );
            overlay.append_child_primitives(rich_out);
        }

        let row_key = search_box_row_node(node, idx);
        let row_label = if entry.item.title.is_empty() {
            format!("Suggestion {}", idx + 1)
        } else {
            entry.item.title.clone()
        };
        let mut row_a11y = A11yNode::new(Role::ListItem, row_label, row_rect)
            .clickable()
            .disabled(entry.item.disabled)
            .with_position_in_set(idx + 1, resolved.len());
        row_a11y.selected = state.is_selected(&entry.item.id);
        overlay.with_sub_control(
            row_key,
            HitRegion::new(row_key, CONTROL_LAYER, 1, row_rect)
                .with_shape(Shape::Rounded {
                    radii: [SEARCH_BOX_RADIUS; 4],
                    corner_n: 2.0,
                })
                .with_cursor(if entry.item.disabled {
                    CursorKind::Default
                } else {
                    CursorKind::Pointer
                }),
            row_a11y,
            !entry.item.disabled,
        );

        if entry.is_history {
            let del_rect = Rect::new(
                (row_rect.max().x - 24.0).max(row_rect.origin.x),
                row_rect.origin.y + (row_h - 20.0) * 0.5,
                20.0,
                20.0,
            );
            let del_key = search_box_history_delete_node(node, idx);
            overlay.icons.push(
                IconDrawCommand::centered(
                    IconSource::fluent(FluentIcon::Close),
                    del_rect,
                    12.0,
                    IconRenderOptions::new(Token::TEXT_SECONDARY).with_z(3),
                )
                .with_motion_slot(icon_motion_m1_dense(
                    100_u16.saturating_add(idx as u16),
                    Some(del_key),
                    false,
                    false,
                )),
            );
            overlay.with_sub_control(
                del_key,
                HitRegion::new(del_key, CONTROL_LAYER, 3, del_rect)
                    .with_shape(Shape::Rounded {
                        radii: [SEARCH_BOX_RADIUS; 4],
                        corner_n: 2.0,
                    })
                    .with_cursor(CursorKind::Pointer),
                A11yNode::new(Role::Button, "Delete history item", del_rect).clickable(),
                true,
            );
        }
    }

    for prim in &mut overlay.primitives[list_prim_start..] {
        if prim.clip_idx == unbound_gpu::CLIP_NONE {
            prim.clip_idx = list_clip_idx;
        }
    }
    for cmd in &mut overlay.icons[list_icon_start..] {
        if cmd.clip_idx == unbound_gpu::CLIP_NONE {
            cmd.clip_idx = list_clip_idx;
        }
    }

    let overlay_insert_idx = out.overlays.len();
    if let Some(footer) = desc.dropdown_footer.as_ref() {
        emit_input_dropdown_footer_and_popover_with_shaper(
            node,
            &mut overlay,
            popup_rect,
            footer,
            viewport,
            &mut state.dropdown_shortcut_popover,
            &mut state.dropdown_footer_keyboard_rect,
            out,
            shape,
        );
    } else {
        state.dropdown_footer_keyboard_rect = Rect::ZERO;
        state.dropdown_shortcut_popover.close();
    }

    let list_label = if desc.label.is_empty() {
        "Search suggestions".to_owned()
    } else {
        desc.label.clone()
    };
    let mut list_a11y = A11yNode::new(Role::ListBox, list_label, popup_rect)
        .expanded(true)
        .with_size_of_set(resolved.len());
    if let Some(hl) = state.highlighted_index.filter(|&i| i < resolved.len()) {
        list_a11y = list_a11y.with_active_descendant(search_box_row_node(node, hl));
    }
    overlay.a11y.push((overlay_key, list_a11y));
    out.overlays.insert(overlay_insert_idx, overlay);
}

/// 根据指针横坐标估算搜索框内的最近 UTF-8 字符边界字节偏移（计入水平滚动偏移 `scroll_x`）。
fn search_box_pointer_byte_offset(
    desc: &crate::search_box::SearchBoxDesc,
    state: &crate::search_box::SearchBoxState,
    pos: Vec2,
) -> usize {
    let text_r = desc.text_content_rect(!state.edit.text().is_empty(), desc.disabled);
    let approx_char_w = (desc.font_size * 0.56).max(6.0);
    let rel_x = (pos.x - text_r.origin.x + state.edit.scroll_x()).max(0.0);
    let target_chars = (rel_x / approx_char_w).round() as usize;
    state
        .edit
        .text()
        .char_indices()
        .nth(target_chars)
        .map_or_else(|| state.edit.text().len(), |(idx, _)| idx)
}

impl UiWidget for SearchBoxDesc {
    type State = crate::search_box::SearchBoxState;

    const FOCUS_CONTRACT: crate::ergonomics::FocusContract =
        crate::ergonomics::FocusContract::TextInput { ime_allowed: true };

    fn claims_pointer_drag(&self) -> bool {
        true
    }

    fn layout_transition_snapshot(
        &self,
        rect: Rect,
        state: &Self::State,
    ) -> Option<crate::layout_transition::WidgetLayoutTransitionSnapshot> {
        let mut desc = self.clone();
        desc.rect = rect;
        let viewport = desc
            .viewport
            .filter(|v| v.width() > 0.0 && v.height() > 0.0)
            .unwrap_or_else(|| {
                Rect::new(
                    0.0,
                    0.0,
                    (rect.max().x + 400.0).max(1280.0),
                    (rect.max().y + 400.0).max(800.0),
                )
            });
        Some(desc.layout_transition_snapshot_for_state(state, viewport))
    }

    fn initial_state(&self) -> Self::State {
        crate::search_box::SearchBoxState::new()
    }

    fn intrinsic_size(&self, text_ctx: &mut TextCtx<'_>) -> Vec2 {
        let width = if self.rect.width() > 0.0 {
            self.rect.width()
        } else {
            let measured = text_ctx.measure_line(&self.placeholder, self.font_size, 400);
            (measured.x + 64.0).max(180.0)
        };
        Vec2::new(
            width,
            self.rect
                .height()
                .max(unbound_theme::typography::geometry::INPUT_HEIGHT),
        )
    }

    fn reduce(
        &self,
        state: &mut Self::State,
        rect: Rect,
        event: &WidgetInputEvent,
        _ctx: &WidgetReduceCtx,
    ) -> WidgetReduceOutcome {
        let consumed = {
            if self.disabled {
                return WidgetReduceOutcome::ignored();
            }
            let mut desc = self.clone();
            desc.rect = rect;
            match event {
                WidgetInputEvent::PointerDown {
                    pos, click_count, ..
                } => {
                    if !state.edit.text().is_empty()
                        && desc.clear_button_rect().contains_point(*pos)
                    {
                        let out = crate::search_box::reduce_search_box(
                            &desc,
                            state,
                            &crate::search_box::SearchBoxEvent::ClickClear,
                        );
                        state.edit.set_scroll_x(0.0);
                        state.focused = true;
                        return WidgetReduceOutcome::from_consumed(
                            out.handled || out.query_changed,
                        );
                    }
                    if !rect.contains_point(*pos) {
                        return WidgetReduceOutcome::ignored();
                    }
                    state.focused = true;
                    let _ = crate::search_box::reduce_search_box(
                        &desc,
                        state,
                        &crate::search_box::SearchBoxEvent::ClickTrigger { now_ms: 0 },
                    );
                    if *click_count >= 2 {
                        state.edit.select_all();
                    } else {
                        let byte_idx = search_box_pointer_byte_offset(&desc, state, *pos);
                        state.edit.set_cursor(byte_idx, false);
                    }
                    true
                }
                WidgetInputEvent::PointerDrag { pos } => {
                    let byte_idx = search_box_pointer_byte_offset(&desc, state, *pos);
                    let handled = crate::search_box::reduce_search_box(
                        &desc,
                        state,
                        &crate::search_box::SearchBoxEvent::Text(TextInputEvent::PointerDrag {
                            offset: byte_idx,
                        }),
                    )
                    .handled;
                    let text_r =
                        desc.text_content_rect(!state.edit.text().is_empty(), desc.disabled);
                    sync_edit_scroll_estimate(&mut state.edit, text_r.width(), desc.font_size);
                    handled
                }
                WidgetInputEvent::PointerUp { .. } => {
                    crate::search_box::reduce_search_box(
                        &desc,
                        state,
                        &crate::search_box::SearchBoxEvent::Text(TextInputEvent::PointerUp),
                    )
                    .handled
                }
                WidgetInputEvent::TextInput(text) => {
                    let handled = crate::search_box::reduce_search_box(
                        &desc,
                        state,
                        &crate::search_box::SearchBoxEvent::Text(TextInputEvent::Insert(
                            text.clone(),
                        )),
                    )
                    .handled;
                    if handled {
                        let text_r =
                            desc.text_content_rect(!state.edit.text().is_empty(), desc.disabled);
                        sync_edit_scroll_estimate(&mut state.edit, text_r.width(), desc.font_size);
                    }
                    handled
                }
                WidgetInputEvent::Paste(text) => {
                    let handled = crate::search_box::reduce_search_box(
                        &desc,
                        state,
                        &crate::search_box::SearchBoxEvent::Text(TextInputEvent::Paste(
                            text.clone(),
                        )),
                    )
                    .handled;
                    if handled {
                        let text_r =
                            desc.text_content_rect(!state.edit.text().is_empty(), desc.disabled);
                        sync_edit_scroll_estimate(&mut state.edit, text_r.width(), desc.font_size);
                    }
                    handled
                }
                WidgetInputEvent::ImePreedit { text, cursor } => {
                    let handled = crate::search_box::reduce_search_box(
                        &desc,
                        state,
                        &crate::search_box::SearchBoxEvent::Text(TextInputEvent::ImePreedit {
                            text: text.clone(),
                            cursor: *cursor,
                        }),
                    )
                    .handled;
                    if handled {
                        let text_r =
                            desc.text_content_rect(!state.edit.text().is_empty(), desc.disabled);
                        sync_edit_scroll_estimate(&mut state.edit, text_r.width(), desc.font_size);
                    }
                    handled
                }
                WidgetInputEvent::ImeCommit(text) => {
                    let handled = crate::search_box::reduce_search_box(
                        &desc,
                        state,
                        &crate::search_box::SearchBoxEvent::Text(TextInputEvent::ImeCommit {
                            text: text.clone(),
                        }),
                    )
                    .handled;
                    if handled {
                        let text_r =
                            desc.text_content_rect(!state.edit.text().is_empty(), desc.disabled);
                        sync_edit_scroll_estimate(&mut state.edit, text_r.width(), desc.font_size);
                    }
                    handled
                }
                WidgetInputEvent::ImeCancel => {
                    let handled = crate::search_box::reduce_search_box(
                        &desc,
                        state,
                        &crate::search_box::SearchBoxEvent::Text(TextInputEvent::ImeCancel),
                    )
                    .handled;
                    if handled {
                        let text_r =
                            desc.text_content_rect(!state.edit.text().is_empty(), desc.disabled);
                        sync_edit_scroll_estimate(&mut state.edit, text_r.width(), desc.font_size);
                    }
                    handled
                }
                WidgetInputEvent::Command { id, .. } => {
                    if let Some(ev) = TextInputEvent::from_command(id, None) {
                        match ev {
                            TextInputEvent::Copy | TextInputEvent::Cut => {
                                let ti_desc = desc.text_input_desc();
                                let out = reduce_text_input(&ti_desc, &mut state.edit, &ev);
                                if out.changed {
                                    let text_r = desc.text_content_rect(
                                        !state.edit.text().is_empty(),
                                        desc.disabled,
                                    );
                                    sync_edit_scroll_estimate(
                                        &mut state.edit,
                                        text_r.width(),
                                        desc.font_size,
                                    );
                                }
                                if let Some(copied) = out.copied.or(out.cut) {
                                    return WidgetReduceOutcome::with_intent(
                                        WidgetIntent::ClipboardCopy(copied),
                                    );
                                }
                                return WidgetReduceOutcome::consumed();
                            }
                            TextInputEvent::Paste(_) => {
                                return WidgetReduceOutcome::consumed();
                            }
                            other => {
                                let handled = crate::search_box::reduce_search_box(
                                    &desc,
                                    state,
                                    &crate::search_box::SearchBoxEvent::Text(other),
                                )
                                .handled;
                                if handled {
                                    let text_r = desc.text_content_rect(
                                        !state.edit.text().is_empty(),
                                        desc.disabled,
                                    );
                                    sync_edit_scroll_estimate(
                                        &mut state.edit,
                                        text_r.width(),
                                        desc.font_size,
                                    );
                                }
                                return WidgetReduceOutcome::consumed();
                            }
                        }
                    }
                    false
                }
                // shortcut-gate: allow: L0 搜索框原生文本编辑与建议导航
                WidgetInputEvent::KeyDown(chord) => {
                    // 优先将搜索框导航/提交/四段式 Escape 按键交由 `reduce_search_box` 归约。
                    let nav_key = match chord.key {
                        KeyName::Named("Escape") => Some(crate::search_box::SearchBoxKey::Escape),
                        KeyName::Named("Enter") => Some(crate::search_box::SearchBoxKey::Enter),
                        KeyName::Named("ArrowDown") => {
                            Some(crate::search_box::SearchBoxKey::ArrowDown)
                        }
                        KeyName::Named("ArrowUp") => Some(crate::search_box::SearchBoxKey::ArrowUp),
                        KeyName::Named("PageDown") => {
                            Some(crate::search_box::SearchBoxKey::PageDown)
                        }
                        KeyName::Named("PageUp") => Some(crate::search_box::SearchBoxKey::PageUp),
                        KeyName::Named("Tab") => Some(crate::search_box::SearchBoxKey::Tab),
                        KeyName::Named("ArrowRight")
                            if self.completion
                                == crate::search_box::CompletionMode::InlineGhost
                                && state.edit.cursor() == state.edit.text().len() =>
                        {
                            Some(crate::search_box::SearchBoxKey::ArrowRight)
                        }
                        _ => None,
                    };
                    if let Some(sb_key) = nav_key {
                        let out = crate::search_box::reduce_search_box(
                            &desc,
                            state,
                            &crate::search_box::SearchBoxEvent::Key {
                                key: sb_key,
                                ctrl: chord.ctrl,
                                alt: chord.alt,
                                shift: chord.shift,
                            },
                        );
                        if out.handled {
                            let text_r = desc
                                .text_content_rect(!state.edit.text().is_empty(), desc.disabled);
                            sync_edit_scroll_estimate(
                                &mut state.edit,
                                text_r.width(),
                                desc.font_size,
                            );
                            return WidgetReduceOutcome::consumed();
                        }
                    }
                    let text_ev = match chord.key {
                        KeyName::Named("Backspace") => {
                            if chord.ctrl {
                                Some(TextInputEvent::DeleteWordBack)
                            } else {
                                Some(TextInputEvent::Backspace)
                            }
                        }
                        KeyName::Named("Delete") => {
                            if chord.ctrl {
                                Some(TextInputEvent::DeleteWordForward)
                            } else {
                                Some(TextInputEvent::Delete)
                            }
                        }
                        KeyName::Named("ArrowLeft") => {
                            if chord.ctrl {
                                Some(TextInputEvent::MoveWordLeft {
                                    extend: chord.shift,
                                })
                            } else {
                                Some(TextInputEvent::MoveLeft {
                                    extend: chord.shift,
                                })
                            }
                        }
                        KeyName::Named("ArrowRight") => {
                            if chord.ctrl {
                                Some(TextInputEvent::MoveWordRight {
                                    extend: chord.shift,
                                })
                            } else {
                                Some(TextInputEvent::MoveRight {
                                    extend: chord.shift,
                                })
                            }
                        }
                        KeyName::Named("Home") => Some(TextInputEvent::Home {
                            extend: chord.shift,
                        }),
                        KeyName::Named("End") => Some(TextInputEvent::End {
                            extend: chord.shift,
                        }),
                        _ => None,
                    };
                    if let Some(ev) = text_ev {
                        let handled = crate::search_box::reduce_search_box(
                            &desc,
                            state,
                            &crate::search_box::SearchBoxEvent::Text(ev),
                        )
                        .handled;
                        if handled {
                            let text_r = desc
                                .text_content_rect(!state.edit.text().is_empty(), desc.disabled);
                            sync_edit_scroll_estimate(
                                &mut state.edit,
                                text_r.width(),
                                desc.font_size,
                            );
                        }
                        handled
                    } else {
                        false
                    }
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
        let mut desc = self.clone();
        desc.rect = rect;
        let has_text = !state.edit.text().is_empty();
        let text_r = desc.text_content_rect(has_text, control.disabled);
        // 直接同步回写持久化 `state.edit` 的 `scroll_x`，确保下一次指针点击命中坐标与渲染严格一致。
        let (scroll_x, total_w, caret_offset_x) = if has_text {
            let raw = state.edit.text();
            let total_w = text_ctx.measure_line(raw, desc.font_size, 400).x;
            let prefix = display_prefix_for_byte_offset(raw, raw, state.edit.cursor());
            let caret_off = text_ctx.measure_line(prefix, desc.font_size, 400).x;
            let sx = state.edit.sync_scroll_for_viewport(
                control.focused,
                caret_off,
                text_r.width(),
                total_w,
            );
            (sx, total_w, caret_off)
        } else {
            let sx = state
                .edit
                .sync_scroll_for_viewport(false, 0.0, text_r.width(), 0.0);
            (sx, 0.0, 0.0)
        };
        let mut emit_state = state.clone();
        emit_state.focused = control.focused;

        let display = if has_text {
            emit_state.edit.text()
        } else {
            desc.placeholder.as_str()
        };
        let shape_rect = if has_text && scroll_x > 0.0 {
            Rect::new(
                text_r.origin.x - scroll_x,
                text_r.origin.y,
                (text_r.width() + scroll_x).max(total_w),
                text_r.height(),
            )
        } else {
            text_r
        };
        let input_glyphs = text_ctx.shape_line(
            display,
            shape_rect,
            desc.font_size,
            400,
            AlignX::Left,
            AlignY::Middle,
        );
        let caret_x = text_r.origin.x + caret_offset_x - scroll_x;
        let caret_y = rect.origin.y + 6.0;
        let caret_h = (rect.height() - 12.0).max(1.0);
        let selection = if has_text {
            let raw = emit_state.edit.text();
            emit_state.edit.selection().and_then(|(start, end)| {
                let start_prefix = display_prefix_for_byte_offset(raw, raw, start);
                let end_prefix = display_prefix_for_byte_offset(raw, raw, end);
                let x0 = text_r.origin.x
                    + text_ctx.measure_line(start_prefix, desc.font_size, 400).x
                    - scroll_x;
                let x1 = text_r.origin.x + text_ctx.measure_line(end_prefix, desc.font_size, 400).x
                    - scroll_x;
                let w = (x1 - x0).max(0.0);
                (w > 0.5).then_some(Rect::new(x0, caret_y, w, caret_h))
            })
        } else {
            None
        };
        let preedit = if has_text {
            let raw = emit_state.edit.text();
            emit_state.edit.preedit().map(|(start, end)| {
                let start_prefix = display_prefix_for_byte_offset(raw, raw, start);
                let end_prefix = display_prefix_for_byte_offset(raw, raw, end);
                let x0 = text_r.origin.x
                    + text_ctx.measure_line(start_prefix, desc.font_size, 400).x
                    - scroll_x;
                let x1 = text_r.origin.x + text_ctx.measure_line(end_prefix, desc.font_size, 400).x
                    - scroll_x;
                Rect::new(x0, caret_y + caret_h - 1.5, (x1 - x0).max(1.0), 1.5)
            })
        } else {
            None
        };
        let visual = crate::search_box::SearchBoxVisual {
            text_visual: TextInputVisual {
                caret: Rect::new(caret_x, caret_y, 1.5, caret_h),
                selection,
                preedit,
                caret_visible: control.focused
                    && !self.disabled
                    && emit_state.edit.selection().is_none()
                    && (emit_state.edit.preedit().is_some() || text_ctx.caret_blink_visible),
            },
            input_glyphs: &input_glyphs,
            shortcut_glyphs: &[],
            ..crate::search_box::SearchBoxVisual::default()
        };
        let viewport = desc
            .viewport
            .filter(|v| v.width() > 0.0 && v.height() > 0.0)
            .unwrap_or_else(|| {
                Rect::new(
                    0.0,
                    0.0,
                    (rect.max().x + 400.0).max(1280.0),
                    (rect.max().y + 400.0).max(800.0),
                )
            });
        crate::search_box::emit_search_box_with_shaper(
            node,
            &desc,
            &mut emit_state,
            control,
            viewport,
            &visual,
            |text, pos, size| {
                text_ctx.shape_line(
                    text,
                    Rect::new(pos.x, pos.y, 240.0, size + 4.0),
                    size,
                    400,
                    AlignX::Left,
                    AlignY::Top,
                )
            },
        )
    }
}

#[cfg(test)]
mod input_dropdown_integration_tests {
    use super::*;
    use crate::input_dropdown::InputDropdownShortcutItem;

    #[test]
    fn search_box_reuses_input_dropdown_footer_leading_icon_toggle_and_nested_popover() {
        let viewport = Rect::new(0.0, 0.0, 1280.0, 720.0);
        let footer = InputDropdownFooter::new()
            .with_caption("Search tips")
            .with_shortcuts(vec![InputDropdownShortcutItem::new("Select", "Enter")]);
        let desc = SearchBoxDesc::new(Rect::new(20.0, 20.0, 320.0, 32.0))
            .with_items(vec![
                SearchItem::new("a", "Alpha").with_leading_icon(FluentIcon::Folder),
            ])
            .with_show_leading_icons(true)
            .with_dropdown_footer(footer);
        let mut state = SearchBoxState {
            open: true,
            highlighted_index: Some(0),
            ..SearchBoxState::new()
        };

        let out1 = emit_search_box(
            77,
            &desc,
            &mut state,
            ControlState::default(),
            viewport,
            &SearchBoxVisual::default(),
        );
        assert_eq!(out1.overlays.len(), 1);
        assert!(!state.dropdown_footer_keyboard_rect.is_empty());

        // 悬停键盘图标后应发射 Layer 2 nested_popover。
        assert!(state.update_dropdown_hover(state.dropdown_footer_keyboard_rect.center(), 1000));
        let out2 = emit_search_box(
            77,
            &desc,
            &mut state,
            ControlState::default(),
            viewport,
            &SearchBoxVisual::default(),
        );
        assert_eq!(out2.overlays.len(), 2);
        assert_eq!(out2.overlays[0].nested_level, 0);
        assert_eq!(out2.overlays[1].nested_level, 1);

        // 关闭前置图标开关后，仅保留 Footer 键盘图标。
        let desc_no_icons = desc.with_show_leading_icons(false);
        let out3 = emit_search_box(
            77,
            &desc_no_icons,
            &mut state,
            ControlState::default(),
            viewport,
            &SearchBoxVisual::default(),
        );
        assert_eq!(out3.overlays[0].icons.len(), 1);
    }

    #[test]
    fn search_box_overlay_snapshot_reuses_real_layout_with_flip_up_and_scroll() {
        let viewport = Rect::new(0.0, 0.0, 640.0, 220.0);
        let desc = SearchBoxDesc::new(Rect::new(24.0, 175.0, 260.0, 32.0))
            .with_row_height(40.0)
            .with_viewport(viewport)
            .with_items(vec![
                SearchItem::new("item_a", "Alpha"),
                SearchItem::new("item_b", "Beta"),
                SearchItem::new("item_c", "Gamma"),
                SearchItem::new("item_d", "Delta"),
                SearchItem::new("item_e", "Epsilon"),
            ]);
        let mut state = SearchBoxState::new();
        assert!(
            desc.overlay_layout_transition_snapshot(0x5B01, &state, viewport)
                .is_none()
        );

        state.open = true;
        state.scroll_offset_y = 40.0;
        let layout = desc.compute_dropdown_layout(5, viewport, state.scroll_offset_y);
        assert!(layout.popup_rect.max().y <= desc.rect.origin.y + 1.0);

        let ov = desc
            .overlay_layout_transition_snapshot(0x5B01, &state, viewport)
            .expect("open search box snapshot");
        assert_eq!(ov.overlay_key, search_box_overlay_key(0x5B01));
        assert_eq!(ov.clip_rect, layout.list_viewport);
        assert!((ov.snapshot.scroll_offset.y - 40.0).abs() < 1e-3);
        assert!((ov.snapshot.items[0].rect.height() - 40.0).abs() < 1e-3);
        assert!(!ov.snapshot.items[0].visible);
        assert!(ov.snapshot.items[1].visible);
    }

    #[test]
    fn dropdown_emits_single_primary_indicator_pill_at_standard_height() {
        let viewport = Rect::new(0.0, 0.0, 1280.0, 720.0);
        let desc = SearchBoxDesc::new(Rect::new(40.0, 16.0, 360.0, 32.0))
            .with_items(vec![
                SearchItem::new("a", "StaggeredLayout"),
                SearchItem::new("b", "LottieVisualSource"),
                SearchItem::new("c", "ScrollViewer"),
            ])
            .with_mode(SearchBoxMode::DropdownSuggest);
        let mut state = SearchBoxState {
            open: true,
            highlighted_index: Some(0),
            ..SearchBoxState::default()
        };
        let out = emit_search_box(
            0x4455,
            &desc,
            &mut state,
            ControlState {
                focused: true,
                ..ControlState::default()
            },
            viewport,
            &SearchBoxVisual::default(),
        );
        assert_eq!(out.overlays.len(), 1);
        let ov = &out.overlays[0];
        assert!(
            ov.surface_chrome.is_some(),
            "popup background and border must live on surface_chrome so primitives[0..2] stay row 0"
        );
        let indicators: Vec<_> = ov
            .primitives
            .iter()
            .filter(|p| {
                p.prim_type() == unbound_gpu::data::PrimType::RoundedRect
                    && (p.size[0] - crate::selection_indicator::SELECTION_INDICATOR_WIDTH).abs()
                        < 1e-4
                    && p.fill_token_or_uv == u32::from(Token::PRIMARY.raw())
            })
            .collect();
        assert_eq!(
            indicators.len(),
            3,
            "every visible row emits 1 constant slot"
        );
        let visible: Vec<_> = indicators.iter().filter(|p| p.opacity() > 0.5).collect();
        assert_eq!(
            visible.len(),
            1,
            "at most 1 transient suggestion row may display the accent indicator pill"
        );
        assert!(
            (visible[0].size[1] - crate::selection_indicator::SELECTION_INDICATOR_HEIGHT).abs()
                < 1e-4,
            "active row indicator height must remain 16px, got {}",
            visible[0].size[1]
        );
    }
}
