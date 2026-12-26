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

pub const SEARCH_BOX_RADIUS: f32 = 4.0;
pub const SEARCH_BOX_POPUP_RADIUS: f32 = 8.0;
pub const SEARCH_BOX_ROW_HEIGHT: f32 = 32.0;
pub const SEARCH_BOX_POPUP_PADDING: f32 = 4.0;
pub const SEARCH_BOX_DEFAULT_COLLAPSE_WIDTH: f32 = 100.0;
pub const SEARCH_BOX_DEFAULT_HISTORY_CAP: usize = 50;
pub const SEARCH_BOX_POINTER_DEADZONE_PX: f32 = 1.5;
pub const SEARCH_BOX_DISMISS_GUARD_MS: u64 = 400;

const ICON_SLOT_WIDTH: f32 = 28.0;
const CLEAR_BUTTON_SIZE: f32 = 24.0;
const VALIDATION_BANNER_HEIGHT: f32 = 24.0;
const VALIDATION_BANNER_GAP: f32 = 4.0;
const CHECKBOX_SIZE: f32 = 14.0;

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum SearchBoxMode {
    InlineFilter,
    #[default]
    DropdownSuggest,
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum CompletionMode {
    #[default]
    None,
    TabFill,
    InlineGhost,
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum SearchVisibility {
    #[default]
    Always,
    AutoHidden,
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum SearchSelectionMode {
    #[default]
    Single,
    Multiple,
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum SearchSource {
    #[default]
    Local,
    External {
        loading: bool,
    },
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum SearchItemKind {
    #[default]
    Normal,
    GroupHeader,
    Separator,
    CustomAdd,
}

impl SearchItemKind {
    #[must_use]
    pub const fn is_interactive(self) -> bool {
        matches!(self, Self::Normal | Self::CustomAdd)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SearchItem {
    pub id: String,
    pub title: String,
    pub subtitle: Option<String>,
    pub keywords: Option<String>,
    pub group: Option<String>,
    pub shortcut_hint: Option<String>,
    pub leading_icon: Option<FluentIcon>,
    pub disabled: bool,
    pub kind: SearchItemKind,
    pub recency: Option<u32>,
}

impl SearchItem {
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

    #[must_use]
    pub fn with_subtitle(mut self, subtitle: impl Into<String>) -> Self {
        self.subtitle = Some(subtitle.into());
        self
    }

    #[must_use]
    pub fn with_keywords(mut self, keywords: impl Into<String>) -> Self {
        self.keywords = Some(keywords.into());
        self
    }

    #[must_use]
    pub fn with_group(mut self, group: impl Into<String>) -> Self {
        self.group = Some(group.into());
        self
    }

    #[must_use]
    pub fn with_shortcut_hint(mut self, hint: impl Into<String>) -> Self {
        self.shortcut_hint = Some(hint.into());
        self
    }

    #[must_use]
    pub const fn with_leading_icon(mut self, icon: FluentIcon) -> Self {
        self.leading_icon = Some(icon);
        self
    }

    #[must_use]
    pub const fn with_disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    #[must_use]
    pub const fn with_recency(mut self, recency: u32) -> Self {
        self.recency = Some(recency);
        self
    }

    #[must_use]
    pub const fn is_selectable(&self) -> bool {
        !self.disabled && self.kind.is_interactive()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SearchHistoryEntry {
    pub id: String,
    pub query: String,
    pub title: String,
}

impl SearchHistoryEntry {
    #[must_use]
    pub fn new(id: impl Into<String>, query: impl Into<String>, title: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            query: query.into(),
            title: title.into(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResolvedSearchItem {
    pub item: SearchItem,
    pub title_char_ranges: Vec<(usize, usize)>,
    pub score: u32,
    pub is_history: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SearchBoxDesc {
    pub rect: Rect,
    pub label: String,
    pub placeholder: String,
    pub shortcut_badge: Option<String>,
    pub mode: SearchBoxMode,
    pub completion: CompletionMode,
    pub visibility: SearchVisibility,
    pub selection_mode: SearchSelectionMode,
    pub source: SearchSource,
    pub search_config: SearchConfig,
    pub items: Vec<SearchItem>,
    pub allow_custom_input: bool,
    pub validation_error: Option<String>,
    pub collapse_below_width: Option<f32>,
    pub max_history_display: usize,
    pub record_history: bool,
    pub row_height: f32,
    pub min_popup_width: f32,
    pub disabled: bool,
    pub max_bytes: usize,
    pub show_leading_icons: bool,
    pub dropdown_footer: Option<InputDropdownFooter>,
    pub viewport: Option<Rect>,
    pub font_size: f32,
    pub z: u16,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SearchBoxDropdownLayout {
    pub popup_rect: Rect,
    pub chosen_placement: Placement,
    pub list_viewport: Rect,
    pub footer_height: f32,
    pub row_height: f32,
    pub total_content_height: f32,
    pub scroll_y: f32,
    pub first_visible: usize,
    pub last_visible: usize,
}

impl SearchBoxDesc {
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

    #[must_use]
    pub const fn with_viewport(mut self, viewport: Rect) -> Self {
        self.viewport = Some(viewport);
        self
    }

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

    #[must_use]
    pub fn with_label(mut self, label: impl Into<String>) -> Self {
        self.label = label.into();
        self
    }

    #[must_use]
    pub fn with_placeholder(mut self, placeholder: impl Into<String>) -> Self {
        self.placeholder = placeholder.into();
        self
    }

    #[must_use]
    pub fn with_shortcut_badge(mut self, badge: Option<String>) -> Self {
        self.shortcut_badge = badge;
        self
    }

    #[must_use]
    pub const fn with_mode(mut self, mode: SearchBoxMode) -> Self {
        self.mode = mode;
        self
    }

    #[must_use]
    pub const fn with_completion(mut self, completion: CompletionMode) -> Self {
        self.completion = completion;
        self
    }

    #[must_use]
    pub const fn with_visibility(mut self, visibility: SearchVisibility) -> Self {
        self.visibility = visibility;
        self
    }

    #[must_use]
    pub const fn with_selection_mode(mut self, selection_mode: SearchSelectionMode) -> Self {
        self.selection_mode = selection_mode;
        self
    }

    #[must_use]
    pub const fn with_source(mut self, source: SearchSource) -> Self {
        self.source = source;
        self
    }

    #[must_use]
    pub const fn with_search_config(mut self, config: SearchConfig) -> Self {
        self.search_config = config;
        self
    }

    #[must_use]
    pub fn with_items(mut self, items: Vec<SearchItem>) -> Self {
        self.items = items;
        self
    }

    #[must_use]
    pub const fn with_allow_custom_input(mut self, allow: bool) -> Self {
        self.allow_custom_input = allow;
        self
    }

    #[must_use]
    pub fn with_validation_error(mut self, error: Option<String>) -> Self {
        self.validation_error = error;
        self
    }

    #[must_use]
    pub const fn with_collapse_below_width(mut self, width: Option<f32>) -> Self {
        self.collapse_below_width = width;
        self
    }

    #[must_use]
    pub const fn with_max_history_display(mut self, max_display: usize) -> Self {
        self.max_history_display = max_display;
        self
    }

    #[must_use]
    pub const fn with_record_history(mut self, record: bool) -> Self {
        self.record_history = record;
        self
    }

    #[must_use]
    pub const fn with_row_height(mut self, row_height: f32) -> Self {
        self.row_height = row_height;
        self
    }

    #[must_use]
    pub const fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    #[must_use]
    pub const fn with_show_leading_icons(mut self, show: bool) -> Self {
        self.show_leading_icons = show;
        self
    }

    #[must_use]
    pub fn with_dropdown_footer(mut self, footer: InputDropdownFooter) -> Self {
        self.dropdown_footer = Some(footer);
        self
    }

    #[must_use]
    pub const fn with_z(mut self, z: u16) -> Self {
        self.z = z;
        self
    }

    #[must_use]
    pub fn is_collapsed_width(&self) -> bool {
        self.collapse_below_width
            .is_some_and(|threshold| self.rect.width() < threshold)
    }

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

#[derive(Clone, Debug, PartialEq)]
pub struct SearchBoxState {
    pub edit: TextEditState,
    pub open: bool,
    pub focused: bool,
    pub search_bar_expanded: bool,
    pub highlighted_index: Option<usize>,
    pub selected_ids: Vec<String>,
    pub history: Vec<SearchHistoryEntry>,
    pub query_seq: u64,
    pub external_items: Vec<SearchItem>,
    pub last_pointer_pos: Option<Vec2>,
    pub pointer_mode: bool,
    pub last_outside_dismiss_ms: Option<u64>,
    pub cache: SearchCache<usize>,
    pub scroll_offset_y: f32,
    pub history_cap: usize,
    pub last_list_viewport_height: Option<f32>,
    pub dropdown_shortcut_popover: NestedHoverPopoverState,
    pub dropdown_footer_keyboard_rect: Rect,
}

impl Default for SearchBoxState {
    fn default() -> Self {
        Self::new()
    }
}

impl SearchBoxState {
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

    #[must_use]
    pub fn query(&self) -> &str {
        self.edit.text()
    }

    #[must_use]
    pub const fn is_composing(&self) -> bool {
        self.edit.preedit().is_some()
    }

    #[must_use]
    pub fn is_selected(&self, id: &str) -> bool {
        self.selected_ids.iter().any(|existing| existing == id)
    }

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

    pub fn delete_history_item(&mut self, id: &str) -> bool {
        let before = self.history.len();
        self.history
            .retain(|entry| entry.id != id && entry.query != id);
        self.history.len() != before
    }

    pub fn clear_history(&mut self) {
        self.history.clear();
    }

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

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum SearchBoxKey {
    ArrowDown,
    ArrowUp,
    PageDown,
    PageUp,
    Home,
    End,
    Enter,
    Escape,
    Tab,
    ArrowRight,
    Delete,
    Char(char),
}

#[derive(Clone, Debug, PartialEq)]
pub enum SearchBoxEvent {
    Text(TextInputEvent),
    Key {
        key: SearchBoxKey,
        ctrl: bool,
        alt: bool,
        shift: bool,
    },
    PointerMove {
        pos: Vec2,
        hovered_index: Option<usize>,
    },
    FocusGained {
        now_ms: u64,
    },
    FocusLost,
    OutsideDismiss {
        now_ms: u64,
    },
    ClickTrigger {
        now_ms: u64,
    },
    ClickClear,
    ClickItem {
        index: usize,
    },
    ClickDeleteHistory {
        id: String,
    },
    TypeToSearchChar(char),
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum SearchBoxEscapeStage {
    ImeCancel,
    QueryCleared,
    DropdownClosed,
    Blurred,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SearchBoxOutcome {
    pub handled: bool,
    pub query_changed: bool,
    pub submitted: Option<String>,
    pub custom_submitted: Option<String>,
    pub history_deleted: Option<String>,
    pub scroll_into_index: Option<usize>,
    pub escape_stage: Option<SearchBoxEscapeStage>,
    pub text_outcome: TextInputOutcome,
}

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
            if state.edit.preedit().is_some() {
                return SearchBoxOutcome::default();
            }
            let resolved = state.resolve_items(desc);
            if let Some(idx) = state.highlighted_index {
                return submit_at_index(desc, state, idx);
            }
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
    if state.edit.cancel_composition() {
        return SearchBoxOutcome {
            handled: true,
            escape_stage: Some(SearchBoxEscapeStage::ImeCancel),
            ..SearchBoxOutcome::default()
        };
    }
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
    if state.open {
        state.open = false;
        state.dropdown_shortcut_popover.close();
        return SearchBoxOutcome {
            handled: true,
            escape_stage: Some(SearchBoxEscapeStage::DropdownClosed),
            ..SearchBoxOutcome::default()
        };
    }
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

#[derive(Clone, Debug, Default)]
pub struct SearchBoxVisual<'a> {
    pub text_visual: TextInputVisual,
    pub input_glyphs: &'a [GlyphQuad],
    pub ghost_glyphs: &'a [GlyphQuad],
    pub shortcut_glyphs: &'a [GlyphQuad],
    pub validation_glyphs: &'a [GlyphQuad],
    pub row_colored_glyphs: &'a [Vec<ColoredGlyphQuad>],
    pub row_decorations: &'a [Vec<SpanDecoration>],
}

#[must_use]
pub const fn search_box_clear_node(node: u64) -> u64 {
    node.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0x5342_0001
}

#[must_use]
pub const fn search_box_scroll_node(node: u64) -> u64 {
    node.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0x5342_0002
}

#[must_use]
pub const fn search_box_overlay_key(node: u64) -> u64 {
    node.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0x5342_0003
}

#[must_use]
pub const fn search_box_row_node(node: u64, row_index: usize) -> u64 {
    node.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ (0x5342_1000 + row_index as u64)
}

#[must_use]
pub const fn search_box_history_delete_node(node: u64, row_index: usize) -> u64 {
    node.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ (0x5342_2000 + row_index as u64)
}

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

#[must_use]
pub const fn search_box_input_node(node: u64) -> u64 {
    node ^ 0x5352_4348_494E
}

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
    let text_clip_rect = desc.text_content_rect(!state.edit.text().is_empty(), control.disabled);
    if let Some(clip) = out.clips.get_mut(TEXT_INPUT_CLIP_IDX as usize) {
        *clip = unbound_gpu::GpuClipNode::from_aabb(text_clip_rect.to_min_max_array());
    }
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
        for prim in &mut out.primitives[kbd_start..] {
            if prim.clip_idx == unbound_gpu::CLIP_NONE {
                prim.clip_idx = 0;
            }
        }
    }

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
    let chrome = SurfaceChrome::overlay(popup_rect, 0)
        .with_node(overlay_key)
        .with_radius(SEARCH_BOX_POPUP_RADIUS)
        .with_shadow(ACRYLIC_OVERLAY_SHADOW);
    let mut overlay = OverlaySurface::popover(overlay_key, popup_rect)
        .with_surface_chrome(chrome)
        .with_motion(crate::overlay::OverlayMotionKind::PopupSlide)
        .with_placement(layout.chosen_placement);

    state.last_list_viewport_height = Some(list_viewport.height());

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

    state.scroll_offset_y = scroll_y;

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
                WidgetInputEvent::KeyDown(chord) => {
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
