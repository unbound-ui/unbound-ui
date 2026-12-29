
use accesskit::Role;
use unbound_a11y::{A11yAction, A11yNode};
use unbound_input::{
    CursorKind, FocusId, FocusNode, FocusScope, HitRegion, ScopeId, Shape, TextInputMode,
    derive_focus_id, derive_item_id, derive_scope_id,
};
use unbound_math::{Rect, Vec2};
use unbound_text::GlyphQuad;
use unbound_text::search::{SearchConfig, SearchMatcher};
use unbound_theme::{Token, concentric_inner_radii};

use crate::overlay::{
    OverlayMotionKind, PlacedPopup, Placement, TOOLTIP_VIEWPORT_MARGIN, place_adaptive_popup,
};
use crate::primitive::{
    chevron_down_strokes, glyphs as emit_glyphs, outlined, surface, surface_radii,
};
use crate::scroll::{ScrollPersistence, ScrollableArea};
use crate::selection_indicator::{SelectionIndicatorState, push_selection_indicator};
use crate::surface_chrome::{OverlayElevationTier, SurfaceChrome, SurfaceOverride};
use crate::switch::CONTROL_LAYER;
use crate::text_input::{
    TextEditState, TextInputDesc, TextInputEvent, TextInputOutcome, reduce_text_input,
};
use crate::{ControlState, WidgetOutput};
use crate::ergonomics::{AlignX, AlignY, TextCtx, UiWidget, WidgetInputEvent, WidgetIntent, WidgetReduceCtx, WidgetReduceOutcome};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ComboItem {
    pub value: String,
    pub label: String,
    pub disabled: bool,
    pub disabled_reason: Option<String>,
}

impl ComboItem {
    #[must_use]
    pub fn new(value: impl Into<String>, label: impl Into<String>) -> Self {
        Self {
            value: value.into(),
            label: label.into(),
            disabled: false,
            disabled_reason: None,
        }
    }

    #[must_use]
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    #[must_use]
    pub fn with_disabled_reason(mut self, reason: impl Into<String>) -> Self {
        self.disabled = true;
        self.disabled_reason = Some(reason.into());
        self
    }

    #[must_use]
    pub fn disabled_reason(&self) -> Option<&str> {
        self.disabled_reason.as_deref()
    }
}

pub const COMBO_ROW: f32 = 32.0;
pub const COMBO_PADDING: f32 = 4.0;
pub const COMBO_RADIUS: f32 = 4.0;
pub const COMBO_MIN_WIDTH: f32 = crate::select::SELECT_MIN_WIDTH;
pub const COMBO_MAX_WIDTH: f32 = crate::select::SELECT_MAX_WIDTH;
pub const COMBO_TRIGGER_CHROME_X: f32 = crate::select::SELECT_TRIGGER_CHROME_X;
pub const COMBO_POPUP_CHROME_X: f32 = 32.0;

const COMBO_POPUP_RADIUS: f32 = 8.0;

const COMBO_ROW_INSET: f32 = 4.0;

const COMBO_ITEM_RADIUS: f32 = 4.0;

#[derive(Clone, Debug, PartialEq)]
pub struct ComboboxDesc {
    pub rect: Rect,
    pub label: String,
    pub placeholder: String,
    pub items: Vec<ComboItem>,
    pub max_visible: Option<usize>,
    pub disabled: bool,
    pub z: u16,
    pub surface_override: Option<SurfaceOverride>,
    pub viewport: Option<Rect>,
    pub style_patch: crate::style_patch::StylePatch,
}

impl ComboboxDesc {
    #[must_use]
    pub fn new(rect: Rect, items: Vec<ComboItem>) -> Self {
        Self {
            rect,
            label: String::new(),
            placeholder: String::new(),
            items,
            max_visible: None,
            disabled: false,
            z: 740,
            surface_override: None,
            viewport: None,
            style_patch: crate::style_patch::StylePatch::EMPTY,
        }
    }

    #[must_use]
    pub const fn with_style_patch(mut self, patch: crate::style_patch::StylePatch) -> Self {
        self.style_patch = patch;
        self
    }

    #[must_use]
    pub const fn with_surface_override(mut self, surface_override: SurfaceOverride) -> Self {
        self.surface_override = Some(surface_override);
        self
    }

    #[must_use]
    pub const fn with_viewport(mut self, viewport: Rect) -> Self {
        self.viewport = Some(viewport);
        self
    }

    #[must_use]
    pub const fn max_visible(mut self, max_visible: usize) -> Self {
        self.max_visible = Some(max_visible);
        self
    }

    #[must_use]
    pub const fn with_width(mut self, width: f32) -> Self {
        self.rect.size.x = width;
        self
    }

    #[must_use]
    pub fn text_rect(&self) -> Rect {
        Rect::new(
            self.rect.origin.x + 12.0,
            self.rect.origin.y,
            (self.rect.width() - COMBO_TRIGGER_CHROME_X).max(0.0),
            self.rect.height(),
        )
    }

    #[must_use]
    pub fn measure_longest_option_width(
        &self,
        text_ctx: &mut crate::ergonomics::TextCtx<'_>,
    ) -> f32 {
        self.items
            .iter()
            .map(|item| text_ctx.measure_line(&item.label, 13.0, 400).x)
            .fold(0.0_f32, f32::max)
    }

    #[must_use]
    pub fn measure_longest_display_width(
        &self,
        text_ctx: &mut crate::ergonomics::TextCtx<'_>,
    ) -> f32 {
        self.items
            .iter()
            .map(|item| item.label.as_str())
            .chain(std::iter::once(self.placeholder.as_str()))
            .map(|s| text_ctx.measure_line(s, 13.0, 400).x)
            .fold(0.0_f32, f32::max)
    }

    #[must_use]
    pub fn resolved_popup_width(&self, measured_option_width: f32, viewport: Rect) -> f32 {
        let trigger_w = self.rect.size.x.max(0.0);
        let content_w = if measured_option_width.is_finite() && measured_option_width > 0.0 {
            measured_option_width.ceil() + COMBO_POPUP_CHROME_X
        } else {
            0.0
        };
        let desired = trigger_w.max(content_w);
        let viewport_safe_w = (viewport.width() - TOOLTIP_VIEWPORT_MARGIN * 2.0).max(0.0);
        if viewport_safe_w > 0.0 {
            desired.min(viewport_safe_w)
        } else {
            desired
        }
    }

    #[must_use]
    pub fn popup_placement_for_width(&self, popup_width: f32, viewport: Rect) -> Placement {
        let safe_right = viewport.max().x - TOOLTIP_VIEWPORT_MARGIN;
        if popup_width > self.rect.size.x && self.rect.origin.x + popup_width > safe_right {
            Placement::BottomEnd
        } else {
            Placement::BottomStart
        }
    }

    #[must_use]
    pub fn popup_size(&self) -> Vec2 {
        self.popup_size_with_measured_width(0.0)
    }

    #[must_use]
    pub fn popup_size_with_measured_width(&self, measured_option_width: f32) -> Vec2 {
        let count = match self.max_visible {
            Some(limit) => self.items.len().min(limit.max(1)),
            None => self.items.len(),
        };
        let rows = count as f32;
        let content_w = if measured_option_width.is_finite() && measured_option_width > 0.0 {
            measured_option_width.ceil() + COMBO_POPUP_CHROME_X
        } else {
            0.0
        };
        Vec2::new(
            self.rect.size.x.max(content_w),
            rows * COMBO_ROW + COMBO_PADDING * 2.0,
        )
    }

    #[must_use]
    pub fn placed_popup(&self, viewport: Rect) -> PlacedPopup {
        self.placed_popup_with_measured_width(viewport, 0.0)
    }

    #[must_use]
    pub fn placed_popup_with_measured_width(
        &self,
        viewport: Rect,
        measured_option_width: f32,
    ) -> PlacedPopup {
        let natural = self.popup_size_with_measured_width(measured_option_width);
        let width = self.resolved_popup_width(measured_option_width, viewport);
        let min_h = (COMBO_ROW * 3.0 + COMBO_PADDING * 2.0).min(natural.y);
        let placement = self.popup_placement_for_width(width, viewport);
        place_adaptive_popup(
            self.rect,
            Vec2::new(width, natural.y),
            Vec2::new(width, min_h),
            viewport,
            placement,
            TOOLTIP_VIEWPORT_MARGIN,
        )
    }

    #[must_use]
    pub fn placed_popup_with_text_ctx(
        &self,
        viewport: Rect,
        text_ctx: &mut crate::ergonomics::TextCtx<'_>,
    ) -> PlacedPopup {
        let measured = self.measure_longest_option_width(text_ctx);
        self.placed_popup_with_measured_width(viewport, measured)
    }

    #[must_use]
    pub fn popup_rect(&self, viewport: Rect) -> Rect {
        self.placed_popup(viewport).rect
    }

    #[must_use]
    pub fn popup_rect_with_measured_width(
        &self,
        viewport: Rect,
        measured_option_width: f32,
    ) -> Rect {
        self.placed_popup_with_measured_width(viewport, measured_option_width)
            .rect
    }

    #[must_use]
    pub fn popup_rect_with_text_ctx(
        &self,
        viewport: Rect,
        text_ctx: &mut crate::ergonomics::TextCtx<'_>,
    ) -> Rect {
        self.placed_popup_with_text_ctx(viewport, text_ctx).rect
    }

    #[must_use]
    pub fn compute_popup_layout(
        &self,
        state: &ComboboxState,
        viewport: Rect,
    ) -> Option<ComboboxPopupLayout> {
        if !state.is_open() || state.filtered().is_empty() {
            return None;
        }
        let placed = self.placed_popup(viewport);
        let popup_rect = placed.rect;
        let list_viewport = Rect::new(
            popup_rect.origin.x + COMBO_ROW_INSET,
            popup_rect.origin.y + COMBO_PADDING,
            (popup_rect.size.x - COMBO_ROW_INSET * 2.0).max(0.0),
            (popup_rect.size.y - COMBO_PADDING * 2.0).max(0.0),
        );
        let total_content_height = state.filtered().len() as f32 * COMBO_ROW;
        let max_scroll = (total_content_height - list_viewport.height()).max(0.0);
        let scroll_y = state.scroll_offset_y.clamp(0.0, max_scroll);
        let fit_rows = ((list_viewport.height() / COMBO_ROW).ceil().max(1.0)) as usize;
        let visible_limit = match self.max_visible {
            Some(limit) => fit_rows.min(limit.max(1)),
            None => fit_rows,
        };
        let first_visible = (scroll_y / COMBO_ROW).floor().max(0.0) as usize;
        let last_visible = first_visible
            .saturating_add(visible_limit)
            .min(state.filtered().len());
        Some(ComboboxPopupLayout {
            popup_rect,
            chosen_placement: placed.chosen_placement,
            list_viewport,
            scroll_y,
            first_visible,
            last_visible,
        })
    }

    #[must_use]
    pub fn compute_popup_layout_with_text_ctx(
        &self,
        state: &ComboboxState,
        viewport: Rect,
        text_ctx: &mut crate::ergonomics::TextCtx<'_>,
    ) -> Option<ComboboxPopupLayout> {
        if !state.is_open() || state.filtered().is_empty() {
            return None;
        }
        let placed = self.placed_popup_with_text_ctx(viewport, text_ctx);
        let popup_rect = placed.rect;
        let list_viewport = Rect::new(
            popup_rect.origin.x + COMBO_ROW_INSET,
            popup_rect.origin.y + COMBO_PADDING,
            (popup_rect.size.x - COMBO_ROW_INSET * 2.0).max(0.0),
            (popup_rect.size.y - COMBO_PADDING * 2.0).max(0.0),
        );
        let total_content_height = state.filtered().len() as f32 * COMBO_ROW;
        let max_scroll = (total_content_height - list_viewport.height()).max(0.0);
        let scroll_y = state.scroll_offset_y.clamp(0.0, max_scroll);
        let fit_rows = ((list_viewport.height() / COMBO_ROW).ceil().max(1.0)) as usize;
        let visible_limit = match self.max_visible {
            Some(limit) => fit_rows.min(limit.max(1)),
            None => fit_rows,
        };
        let first_visible = (scroll_y / COMBO_ROW).floor().max(0.0) as usize;
        let last_visible = first_visible
            .saturating_add(visible_limit)
            .min(state.filtered().len());
        Some(ComboboxPopupLayout {
            popup_rect,
            chosen_placement: placed.chosen_placement,
            list_viewport,
            scroll_y,
            first_visible,
            last_visible,
        })
    }

    #[must_use]
    pub fn layout_transition_snapshot(
        &self,
        state: &ComboboxState,
        viewport: Rect,
    ) -> crate::layout_transition::WidgetLayoutTransitionSnapshot {
        let Some(layout) = self.compute_popup_layout(state, viewport) else {
            let popup = self.popup_rect(viewport);
            return crate::layout_transition::WidgetLayoutTransitionSnapshot::empty(
                popup,
                unbound_anim::LayoutTransitionAxis::Vertical,
            );
        };
        let scroll_offset = Vec2::new(0.0, layout.scroll_y);
        let mut counts: rustc_hash::FxHashMap<&str, usize> = rustc_hash::FxHashMap::default();
        let mut items = Vec::with_capacity(state.filtered().len());
        for (pos, &item_idx) in state.filtered().iter().enumerate() {
            let Some(item) = self.items.get(item_idx) else {
                continue;
            };
            let base_id = if item.value.is_empty() {
                item.label.as_str()
            } else {
                item.value.as_str()
            };
            let seen = counts.entry(base_id).or_insert(0);
            let ordinal = *seen;
            *seen += 1;
            let key = if ordinal == 0 {
                crate::layout_transition::stable_layout_item_key("combobox", base_id)
            } else {
                let disambiguated = format!("{base_id}#{ordinal}");
                crate::layout_transition::stable_layout_item_key("combobox", &disambiguated)
            };
            let y = layout.list_viewport.origin.y + pos as f32 * COMBO_ROW - layout.scroll_y;
            let screen_rect = Rect::new(
                layout.list_viewport.origin.x,
                y,
                layout.list_viewport.size.x,
                COMBO_ROW,
            );
            let visible = pos >= layout.first_visible && pos < layout.last_visible;
            let local_rect = crate::layout_transition::to_container_local_rect(
                screen_rect,
                layout.list_viewport.origin,
                scroll_offset,
            );
            items.push(unbound_anim::LayoutItemSnapshot::new(
                key, local_rect, visible,
            ));
        }
        crate::layout_transition::WidgetLayoutTransitionSnapshot {
            viewport_rect: layout.list_viewport,
            scroll_offset,
            axis: unbound_anim::LayoutTransitionAxis::Vertical,
            items,
            suppression: crate::layout_transition::ReorderSuppressionSignal::none(),
        }
    }

    #[must_use]
    pub fn overlay_layout_transition_snapshot(
        &self,
        node: u64,
        state: &ComboboxState,
        viewport: Rect,
    ) -> Option<crate::layout_transition::OverlayLayoutTransitionSnapshot> {
        let layout = self.compute_popup_layout(state, viewport)?;
        let snap = self.layout_transition_snapshot(state, viewport);
        Some(crate::input_dropdown::build_overlay_dropdown_snapshot(
            combobox_overlay_key(node),
            layout.list_viewport,
            layout.scroll_y,
            0,
            false,
            snap.items,
        ))
    }
}

#[must_use]
pub const fn combobox_overlay_key(node: u64) -> u64 {
    node ^ 0x4342_4F56_0001u64
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ComboboxPopupLayout {
    pub popup_rect: Rect,
    pub chosen_placement: Placement,
    pub list_viewport: Rect,
    pub scroll_y: f32,
    pub first_visible: usize,
    pub last_visible: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ComboboxKey {
    Down,
    Up,
    Home,
    End,
    Enter,
    Escape,
    Tab,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ComboboxOutcome {
    pub handled: bool,
    pub committed: Option<usize>,
    pub closed: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ComboboxState {
    query: TextEditState,
    open: bool,
    filtered: Vec<usize>,
    highlight_ranges: Vec<(usize, Vec<(usize, usize)>)>,
    highlighted: Option<usize>,
    selected: Option<usize>,
    scroll_offset_y: f32,
    last_list_viewport_height: Option<f32>,
}

impl Default for ComboboxState {
    fn default() -> Self {
        Self {
            query: TextEditState::new(),
            open: false,
            filtered: Vec::new(),
            highlight_ranges: Vec::new(),
            highlighted: None,
            selected: None,
            scroll_offset_y: 0.0,
            last_list_viewport_height: None,
        }
    }
}

impl ComboboxState {
    #[must_use]
    pub fn new(desc: &ComboboxDesc) -> Self {
        Self {
            query: TextEditState::new(),
            open: false,
            filtered: (0..desc.items.len()).collect(),
            highlight_ranges: Vec::new(),
            highlighted: None,
            selected: None,
            scroll_offset_y: 0.0,
            last_list_viewport_height: None,
        }
    }

    #[must_use]
    pub fn is_open(&self) -> bool {
        self.open
    }

    #[must_use]
    pub fn query(&self) -> &str {
        self.query.text()
    }

    #[must_use]
    pub fn editor(&self) -> &TextEditState {
        &self.query
    }

    #[must_use]
    pub fn filtered(&self) -> &[usize] {
        &self.filtered
    }

    #[must_use]
    pub fn char_ranges_for(&self, item_index: usize) -> &[(usize, usize)] {
        self.highlight_ranges
            .iter()
            .find(|(idx, _)| *idx == item_index)
            .map_or(&[], |(_, ranges)| ranges.as_slice())
    }

    #[must_use]
    pub fn highlighted(&self) -> Option<usize> {
        self.highlighted
    }

    #[must_use]
    pub fn selected(&self) -> Option<usize> {
        self.selected
    }

    #[must_use]
    pub const fn scroll_offset_y(&self) -> f32 {
        self.scroll_offset_y
    }

    pub fn set_scroll_offset_y(&mut self, desc: &ComboboxDesc, offset: f32) {
        let max_scroll = self.max_scroll_offset(desc);
        self.scroll_offset_y = offset.clamp(0.0, max_scroll);
    }

    pub fn set_list_viewport_height(&mut self, height: f32) {
        self.last_list_viewport_height = (height.is_finite() && height > 0.0).then_some(height);
    }

    pub fn scroll_by(&mut self, desc: &ComboboxDesc, delta_y: f32) {
        self.set_scroll_offset_y(desc, self.scroll_offset_y + delta_y);
    }

    fn resolved_viewport_height(&self, desc: &ComboboxDesc) -> f32 {
        if let Some(h) = self.last_list_viewport_height {
            return h.max(COMBO_ROW);
        }
        let visible_rows =
            desc.max_visible
                .map_or(self.filtered.len().max(1), |limit| limit.max(1)) as f32;
        visible_rows * COMBO_ROW
    }

    fn max_scroll_offset(&self, desc: &ComboboxDesc) -> f32 {
        let viewport_h = self.resolved_viewport_height(desc);
        let content_h = self.filtered.len() as f32 * COMBO_ROW;
        (content_h - viewport_h).max(0.0)
    }

    fn ensure_highlighted_visible(&mut self, desc: &ComboboxDesc) {
        let Some(hl) = self.highlighted else {
            return;
        };
        let Some(pos) = self.filtered.iter().position(|&idx| idx == hl) else {
            return;
        };
        let row_top = pos as f32 * COMBO_ROW;
        let row_bottom = row_top + COMBO_ROW;
        let viewport_h = self.resolved_viewport_height(desc);
        if row_top < self.scroll_offset_y {
            self.scroll_offset_y = row_top;
        } else if row_bottom > self.scroll_offset_y + viewport_h {
            self.scroll_offset_y = row_bottom - viewport_h;
        }
        let max_scroll = self.max_scroll_offset(desc);
        self.scroll_offset_y = self.scroll_offset_y.clamp(0.0, max_scroll);
    }

    #[must_use]
    pub fn selected_value<'a>(&self, desc: &'a ComboboxDesc) -> Option<&'a str> {
        self.selected
            .and_then(|index| desc.items.get(index))
            .map(|item| item.value.as_str())
    }

    #[must_use]
    pub fn display_text(&self, desc: &ComboboxDesc) -> String {
        self.selected
            .and_then(|index| desc.items.get(index))
            .map(|item| item.label.clone())
            .unwrap_or_else(|| self.query.text().to_owned())
    }

    pub fn set_open(&mut self, open: bool) {
        self.open = open;
    }

    pub fn open(&mut self, desc: &ComboboxDesc) {
        self.open = true;
        self.refilter_with(desc);
        let valid_selected = self.selected.filter(|&idx| {
            self.filtered.contains(&idx) && !desc.items.get(idx).is_some_and(|item| item.disabled)
        });
        self.highlighted = valid_selected.or_else(|| {
            self.filtered
                .iter()
                .copied()
                .find(|&idx| !desc.items.get(idx).is_some_and(|item| item.disabled))
        });
        self.ensure_highlighted_visible(desc);
    }

    pub fn close(&mut self) {
        self.open = false;
    }

    pub fn set_query(&mut self, desc: &ComboboxDesc, text: impl Into<String>) {
        self.query = TextEditState::with_text(text);
        self.refilter_with(desc);
    }

    pub fn reduce_query_text(
        &mut self,
        desc: &ComboboxDesc,
        event: TextInputEvent,
    ) -> TextInputOutcome {
        let outcome = reduce_text_input(&TextInputDesc::new(desc.rect), &mut self.query, &event);
        if outcome.changed {
            self.refilter_with(desc);
        }
        outcome
    }

    pub fn refilter_with(&mut self, desc: &ComboboxDesc) {
        self.refilter_with_config(desc, SearchConfig::new());
    }

    pub fn refilter_with_config(&mut self, desc: &ComboboxDesc, config: SearchConfig) {
        let trimmed = self.query.text().trim();
        if trimmed.is_empty() {
            self.filtered = (0..desc.items.len()).collect();
            self.highlight_ranges.clear();
        } else {
            let matcher = SearchMatcher::with_config(config);
            type ScoredComboItem = (usize, u32, Vec<(usize, usize)>);
            let mut scored: Vec<ScoredComboItem> = desc
                .items
                .iter()
                .enumerate()
                .filter_map(|(index, item)| {
                    let outcome = matcher.match_text(&item.label, trimmed)?;
                    let ranges = outcome
                        .field_matches
                        .first()
                        .map(|fm| fm.char_ranges.clone())
                        .unwrap_or_default();
                    Some((index, outcome.score, ranges))
                })
                .collect();
            scored.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
            self.filtered = scored.iter().map(|(idx, _, _)| *idx).collect();
            self.highlight_ranges = scored
                .into_iter()
                .map(|(idx, _, ranges)| (idx, ranges))
                .collect();
        }

        self.scroll_offset_y = 0.0;
        self.highlighted = self
            .highlighted
            .filter(|&index| {
                self.filtered.contains(&index)
                    && !desc.items.get(index).is_some_and(|item| item.disabled)
            })
            .or_else(|| {
                self.filtered
                    .iter()
                    .copied()
                    .find(|&index| !desc.items.get(index).is_some_and(|item| item.disabled))
            });
        self.ensure_highlighted_visible(desc);
    }

    pub fn move_highlight(&mut self, desc: &ComboboxDesc, delta: isize) -> bool {
        if self.filtered.is_empty() {
            return false;
        }
        let current = self
            .highlighted
            .and_then(|index| {
                self.filtered
                    .iter()
                    .position(|candidate| *candidate == index)
            })
            .unwrap_or(0) as isize;
        let count = self.filtered.len() as isize;
        for step in 1..=count {
            let position = (current + delta * step).rem_euclid(count) as usize;
            let index = self.filtered[position];
            if !desc.items.get(index).is_some_and(|item| item.disabled) {
                self.highlighted = Some(index);
                self.ensure_highlighted_visible(desc);
                return true;
            }
        }
        false
    }

    pub fn accept(&mut self, desc: &ComboboxDesc) -> Option<usize> {
        let index = self.highlighted?;
        if desc.items.get(index).is_some_and(|item| item.disabled) {
            return None;
        }
        self.selected = Some(index);
        self.query = TextEditState::with_text(desc.items[index].label.clone());
        self.open = false;
        Some(index)
    }

    pub fn key(&mut self, desc: &ComboboxDesc, key: ComboboxKey) -> ComboboxOutcome {
        match key {
            ComboboxKey::Down => {
                if !self.open {
                    self.open(desc);
                    return ComboboxOutcome {
                        handled: true,
                        committed: None,
                        closed: false,
                    };
                }
                ComboboxOutcome {
                    handled: self.move_highlight(desc, 1),
                    committed: None,
                    closed: false,
                }
            }
            ComboboxKey::Up => {
                if !self.open {
                    return ComboboxOutcome {
                        handled: false,
                        committed: None,
                        closed: false,
                    };
                }
                ComboboxOutcome {
                    handled: self.move_highlight(desc, -1),
                    committed: None,
                    closed: false,
                }
            }
            ComboboxKey::Home => {
                if !self.open || self.filtered.is_empty() {
                    return ComboboxOutcome {
                        handled: false,
                        committed: None,
                        closed: false,
                    };
                }
                let first = self
                    .filtered
                    .iter()
                    .copied()
                    .find(|&idx| !desc.items.get(idx).is_some_and(|item| item.disabled));
                if first.is_some() {
                    self.highlighted = first;
                    self.ensure_highlighted_visible(desc);
                }
                ComboboxOutcome {
                    handled: first.is_some(),
                    committed: None,
                    closed: false,
                }
            }
            ComboboxKey::End => {
                if !self.open || self.filtered.is_empty() {
                    return ComboboxOutcome {
                        handled: false,
                        committed: None,
                        closed: false,
                    };
                }
                let last = self
                    .filtered
                    .iter()
                    .rev()
                    .copied()
                    .find(|&idx| !desc.items.get(idx).is_some_and(|item| item.disabled));
                if last.is_some() {
                    self.highlighted = last;
                    self.ensure_highlighted_visible(desc);
                }
                ComboboxOutcome {
                    handled: last.is_some(),
                    committed: None,
                    closed: false,
                }
            }
            ComboboxKey::Enter => {
                if !self.open {
                    return ComboboxOutcome {
                        handled: false,
                        committed: None,
                        closed: false,
                    };
                }
                let committed = self.accept(desc);
                ComboboxOutcome {
                    handled: committed.is_some(),
                    committed,
                    closed: committed.is_some(),
                }
            }
            ComboboxKey::Escape => {
                let closed = self.open;
                self.open = false;
                ComboboxOutcome {
                    handled: closed,
                    committed: None,
                    closed,
                }
            }
            ComboboxKey::Tab => {
                let closed = self.open;
                self.open = false;
                ComboboxOutcome {
                    handled: false,
                    committed: None,
                    closed,
                }
            }
        }
    }
}

#[must_use]
pub fn emit_combobox_trigger(
    node: u64,
    desc: &ComboboxDesc,
    state: &ComboboxState,
    control: ControlState,
    glyphs: &mut [GlyphQuad],
) -> WidgetOutput {
    emit_combobox_trigger_with_defaults(node, desc, state, control, glyphs, None)
}

#[must_use]
pub fn emit_combobox_trigger_with_defaults(
    node: u64,
    desc: &ComboboxDesc,
    state: &ComboboxState,
    control: ControlState,
    glyphs: &mut [GlyphQuad],
    style_defaults: Option<&crate::style_patch::WidgetStyleDefaults>,
) -> WidgetOutput {
    let patch = crate::style_patch::resolve_patch_with_defaults(
        desc.style_patch,
        style_defaults,
        crate::style_patch::WidgetStyleKind::Dropdown,
    );
    let rect = desc.rect;
    let radius = patch.radius.unwrap_or(COMBO_RADIUS);
    let border_width = patch.border_width.unwrap_or(1.0);
    let mut primitives = Vec::with_capacity(8 + glyphs.len());
    let mut payloads = Vec::with_capacity(glyphs.len());

    let fill = if control.disabled {
        patch.bg_disabled.unwrap_or(Token::CONTROL_DISABLED_BG)
    } else if control.phase == crate::PointerPhase::Pressed {
        patch.bg_pressed.unwrap_or(Token::CONTROL_PRESSED)
    } else if state.open || control.phase == crate::PointerPhase::Hovered {
        patch.bg_hover.unwrap_or(Token::CONTROL_HOVER)
    } else {
        patch.bg.unwrap_or(Token::CONTROL_FILL)
    };
    primitives.push(surface(rect, radius, fill, desc.z));
    primitives.push(outlined(
        rect,
        radius,
        Token::NONE,
        if control.disabled {
            patch.border_disabled.unwrap_or(Token::CONTROL_DISABLED_BORDER)
        } else if control.focus_visible {
            patch.focus_ring.unwrap_or(Token::OUTLINE_STRONG)
        } else if state.open || control.phase == crate::PointerPhase::Hovered {
            patch.border_hover.or(patch.border).unwrap_or(Token::CONTROL_STROKE)
        } else {
            patch.border.unwrap_or(Token::CONTROL_STROKE)
        },
        border_width,
        0.0,
        desc.z,
    ));

    let center = Vec2::new(rect.max().x - 20.0, rect.center().y);
    chevron_down_strokes(
        center,
        4.0,
        1.5,
        1.0,
        patch.fg.unwrap_or(Token::TEXT_SECONDARY),
        desc.z,
        &mut primitives,
        &mut payloads,
    );

    let ink = if control.disabled {
        Token::TEXT_DISABLED
    } else if state.selected.is_none() && state.query.text().is_empty() {
        Token::TEXT_SECONDARY
    } else {
        Token::TEXT_PRIMARY
    };
    emit_glyphs(glyphs, ink, desc.z, &mut primitives, &mut payloads);

    let hit = (!control.disabled).then(|| {
        HitRegion::new(node, CONTROL_LAYER, u32::from(desc.z), rect)
            .with_shape(Shape::Rounded {
                radii: [COMBO_RADIUS; 4],
                corner_n: 2.0,
            })
            .with_cursor(CursorKind::Pointer)
    });
    let effective_disabled = control.disabled || desc.disabled;
    let combo_label = if desc.label.is_empty() {
        if desc.placeholder.is_empty() {
            "Combo box".to_owned()
        } else {
            desc.placeholder.clone()
        }
    } else {
        desc.label.clone()
    };
    let mut a11y = A11yNode::new(Role::ComboBox, combo_label, rect)
        .clickable()
        .disabled(effective_disabled)
        .expanded(state.open)
        .with_value(state.display_text(desc))
        .with_size_of_set(state.filtered.len());
    if !desc.placeholder.is_empty() {
        a11y = a11y.with_placeholder(desc.placeholder.clone());
    }
    a11y.actions.insert(A11yAction::Expand);
    a11y.actions.insert(A11yAction::Collapse);
    a11y.actions.insert(A11yAction::SetValue);
    let edit_mode = if !effective_disabled && state.open {
        TextInputMode::active_with_cursor_area(
            true,
            [rect.origin.x, rect.origin.y, rect.size.x, rect.size.y],
        )
    } else {
        TextInputMode::None
    };
    let mut out = WidgetOutput {
        primitives,
        payloads,
        hit,
        a11y: Some(a11y),
        focusable: !effective_disabled,
        text_input_mode: edit_mode,
        focus_visual: (control.focus_visible && !effective_disabled && !state.open)
            .then(|| crate::FocusVisualSpec::standard(rect, COMBO_RADIUS)),
        ..Default::default()
    };
    if !effective_disabled && state.open {
        out.begin_focus_scope(
            FocusScope::new(derive_scope_id(FocusId::new(node), COMBOBOX_MODAL_SCOPE_SALT))
                .with_shortcut_context(unbound_input::commands::builtin_contexts::MODAL),
        );
    }
    if !effective_disabled {
        out.begin_focus_scope(
            FocusScope::new(derive_scope_id(
                FocusId::new(node),
                COMBOBOX_DROPDOWN_SCOPE_SALT,
            ))
            .with_shortcut_context(unbound_input::commands::builtin_contexts::DROPDOWN),
        );
    }
    out.with_focus_scope(
        FocusScope::new(ScopeId::from_raw(node))
            .with_self_focusable(true)
            .with_enabled(!effective_disabled)
            .with_shortcut_context(unbound_input::commands::builtin_contexts::LIST),
        |o| {
            if !effective_disabled && state.open {
                o.push_focus_node(
                    FocusNode::new(FocusId::new(combobox_input_node(node)))
                        .with_text_input(edit_mode)
                        .with_shortcut_context(unbound_input::commands::builtin_contexts::LIST),
                );
            }
        },
    );
    if !effective_disabled {
        out.end_focus_scope();
    }
    if !effective_disabled && state.open {
        out.end_focus_scope();
    }
    out
}

const COMBOBOX_MODAL_SCOPE_SALT: u64 = 0x0001_0001;
const COMBOBOX_DROPDOWN_SCOPE_SALT: u64 = 0x0001_0002;
const COMBOBOX_INPUT_NODE_SALT: u64 = 0x0001_0003;

#[must_use]
pub const fn combobox_input_node(node: u64) -> u64 {
    derive_focus_id(FocusId::new(node), COMBOBOX_INPUT_NODE_SALT).raw()
}

#[must_use]
pub fn emit_combobox_popup(
    desc: &ComboboxDesc,
    state: &ComboboxState,
    popup: Rect,
    hovered: Option<usize>,
    glyphs: &mut [GlyphQuad],
) -> WidgetOutput {
    emit_combobox_popup_with_placement(desc, state, popup, Placement::BottomStart, hovered, glyphs)
}

#[must_use]
pub fn emit_combobox_popup_with_placement(
    desc: &ComboboxDesc,
    state: &ComboboxState,
    popup: Rect,
    placement: Placement,
    hovered: Option<usize>,
    glyphs: &mut [GlyphQuad],
) -> WidgetOutput {
    let overlay_key = 0x4342_4F56_0001u64;
    let chrome = SurfaceChrome::overlay(popup, 0)
        .with_node(overlay_key)
        .with_radius(COMBO_POPUP_RADIUS)
        .with_elevation(OverlayElevationTier::Menu)
        .with_override_opt(desc.surface_override);
    let mut overlay = crate::OverlaySurface::menu(overlay_key, popup)
        .with_surface_chrome(chrome)
        .with_motion(OverlayMotionKind::PopupSlide)
        .with_placement(placement);

    let list_viewport = Rect::new(
        popup.origin.x + COMBO_ROW_INSET,
        popup.origin.y + COMBO_PADDING,
        (popup.size.x - COMBO_ROW_INSET * 2.0).max(0.0),
        (popup.size.y - COMBO_PADDING * 2.0).max(0.0),
    );
    let total_content_height = state.filtered.len() as f32 * COMBO_ROW;
    let max_scroll = (total_content_height - list_viewport.height()).max(0.0);
    let scroll_y = state.scroll_offset_y.clamp(0.0, max_scroll);

    let fit_rows = ((list_viewport.height() / COMBO_ROW).ceil().max(1.0)) as usize;
    let visible_limit = match desc.max_visible {
        Some(limit) => fit_rows.min(limit.max(1)),
        None => fit_rows,
    };
    let first_visible = (scroll_y / COMBO_ROW).floor().max(0.0) as usize;
    let last_visible = first_visible
        .saturating_add(visible_limit)
        .min(state.filtered.len());

    let indicator_anchor = state.selected.or(state.highlighted);
    for pos in first_visible..last_visible {
        let index = state.filtered[pos];
        let item = &desc.items[index];
        let y = list_viewport.origin.y + pos as f32 * COMBO_ROW - scroll_y;
        let rect = Rect::new(list_viewport.origin.x, y, list_viewport.size.x, COMBO_ROW);
        let is_indicator_row = indicator_anchor == Some(index);
        let is_temp_highlighted = state.highlighted == Some(index) && !is_indicator_row;
        let fill = if is_indicator_row {
            Token::NAV_SELECTED
        } else if is_temp_highlighted || hovered == Some(index) {
            Token::HOVER
        } else {
            Token::NONE
        };
        let row_radii = concentric_inner_radii(
            [popup.origin.x, popup.origin.y, popup.size.x, popup.size.y],
            [COMBO_POPUP_RADIUS; 4],
            [rect.origin.x, rect.origin.y, rect.size.x, rect.size.y],
            [COMBO_ITEM_RADIUS; 4],
        );
        overlay.push_concentric_primitive(
            surface_radii(rect, row_radii, fill, 1),
            [COMBO_ITEM_RADIUS; 4],
        );
        push_selection_indicator(
            &mut overlay.primitives,
            rect,
            SelectionIndicatorState::new(is_indicator_row, false, item.disabled, false),
            2,
        );
        if item.disabled {
            overlay.primitives.push(surface(
                Rect::new(
                    rect.origin.x,
                    rect.origin.y + rect.size.y - 1.0,
                    rect.size.x,
                    1.0,
                ),
                0.0,
                Token::DIVIDER,
                1,
            ));
        }
    }
    emit_glyphs(
        glyphs,
        Token::TEXT_PRIMARY,
        2,
        &mut overlay.primitives,
        &mut overlay.payloads,
    );

    let popup_label = if desc.label.is_empty() {
        "Options".to_owned()
    } else {
        desc.label.clone()
    };
    let mut a11y = A11yNode::new(Role::ListBox, popup_label, popup)
        .with_value(state.display_text(desc))
        .expanded(state.open)
        .with_size_of_set(state.filtered.len());
    if let Some(hl) = state.highlighted
        && state.filtered.contains(&hl)
    {
        a11y = a11y.with_active_descendant(
            derive_item_id(FocusId::new(overlay_key), hl as u64).raw(),
        );
    }
    overlay.a11y.push((overlay_key, a11y));
    let total_filtered = state.filtered.len();
    for pos in first_visible..last_visible {
        let index = state.filtered[pos];
        let item = &desc.items[index];
        let y = list_viewport.origin.y + pos as f32 * COMBO_ROW - scroll_y;
        let item_rect = Rect::new(list_viewport.origin.x, y, list_viewport.size.x, COMBO_ROW);
        let item_key = derive_item_id(FocusId::new(overlay_key), index as u64).raw();
        let item_label = if item.label.is_empty() {
            format!("Option {}", pos + 1)
        } else {
            item.label.clone()
        };
        let item_a11y = A11yNode::new(Role::ListBoxOption, item_label, item_rect)
            .clickable()
            .disabled(item.disabled)
            .selected(state.highlighted == Some(index))
            .with_position_in_set(pos + 1, total_filtered);
        overlay.a11y.push((item_key, item_a11y));
    }
    let mut out = WidgetOutput::default();
    if total_content_height > list_viewport.height() {
        out.scroll_areas.push(
            ScrollableArea::vertical(
                overlay_key ^ 0x5343_524C,
                list_viewport,
                total_content_height,
                ScrollPersistence::Ephemeral,
            )
            .with_scrollbar_host_rect(popup)
            .with_layer(unbound_input::HitLayer::TransientPopup)
            .with_z(unbound_abi::LayerTier::TRANSIENT_POPUP_BASE + 100),
        );
    }
    out.overlays.push(overlay);
    out
}

impl ComboboxDesc {
    #[must_use]
    pub fn options(items: Vec<crate::combobox::ComboItem>) -> Self {
        Self::new(Rect::ZERO, items)
    }

    #[must_use]
    pub fn with_placeholder(mut self, placeholder: impl Into<String>) -> Self {
        self.placeholder = placeholder.into();
        self
    }
}

impl UiWidget for ComboboxDesc {
    type State = crate::combobox::ComboboxState;

    const FOCUS_CONTRACT: crate::ergonomics::FocusContract =
        crate::ergonomics::FocusContract::TextInput { ime_allowed: true };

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
                Rect::new(0.0, 0.0, rect.max().x.max(1280.0), rect.max().y.max(800.0))
            });
        Some(desc.layout_transition_snapshot(state, viewport))
    }

    fn initial_state(&self) -> Self::State {
        crate::combobox::ComboboxState::new(self)
    }

    fn intrinsic_size(&self, text_ctx: &mut TextCtx<'_>) -> Vec2 {
        let width = if self.rect.width() > 0.0 {
            self.rect.width()
        } else {
            let max_text_w = self.measure_longest_display_width(text_ctx);
            (max_text_w + crate::combobox::COMBO_TRIGGER_CHROME_X).clamp(
                crate::combobox::COMBO_MIN_WIDTH,
                crate::combobox::COMBO_MAX_WIDTH,
            )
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
        _rect: Rect,
        event: &WidgetInputEvent,
        _ctx: &WidgetReduceCtx,
    ) -> WidgetReduceOutcome {
        match event {
            WidgetInputEvent::PointerDown { .. } => {
                if state.is_open() {
                    state.close();
                } else {
                    state.open(self);
                }
                WidgetReduceOutcome::consumed()
            }
            WidgetInputEvent::Command { id, .. } => {
                use unbound_input::commands::builtin_commands as bc;
                match id.as_str() {
                    bc::DROPDOWN_OPEN if !state.is_open() => {
                        state.open(self);
                        WidgetReduceOutcome::consumed()
                    }
                    bc::DROPDOWN_CLOSE if state.is_open() => {
                        state.close();
                        WidgetReduceOutcome::consumed()
                    }
                    _ => {
                        let key = match id.as_str() {
                            bc::NAV_DOWN => crate::combobox::ComboboxKey::Down,
                            bc::NAV_UP => crate::combobox::ComboboxKey::Up,
                            bc::NAV_HOME => crate::combobox::ComboboxKey::Home,
                            bc::NAV_END => crate::combobox::ComboboxKey::End,
                            bc::NAV_CONFIRM => crate::combobox::ComboboxKey::Enter,
                            bc::NAV_CANCEL => crate::combobox::ComboboxKey::Escape,
                            _ => return WidgetReduceOutcome::ignored(),
                        };
                        let outcome = state.key(self, key);
                        if let Some(idx) = outcome.committed {
                            WidgetReduceOutcome::with_intent(WidgetIntent::SelectIndex(idx))
                        } else {
                            WidgetReduceOutcome::from_consumed(outcome.handled)
                        }
                    }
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
        let display = {
            let txt = state.display_text(&desc);
            if txt.is_empty() {
                desc.placeholder.clone()
            } else {
                txt
            }
        };
        let text_r = desc.text_rect();
        let mut glyphs = text_ctx.shape_line_ellipsized(
            &display,
            text_r,
            13.0,
            400,
            AlignX::Left,
            AlignY::Middle,
        );
        let mut out =
            crate::combobox::emit_combobox_trigger(node, &desc, state, control, &mut glyphs);
        if !control.disabled {
            let viewport = desc
                .viewport
                .filter(|v| v.width() > 0.0 && v.height() > 0.0)
                .unwrap_or_else(|| {
                    Rect::new(0.0, 0.0, rect.max().x.max(1280.0), rect.max().y.max(800.0))
                });
            if let Some(popup_layout) =
                desc.compute_popup_layout_with_text_ctx(state, viewport, text_ctx)
            {
                let popup = popup_layout.popup_rect;
                let list_x = popup_layout.list_viewport.origin.x + 8.0;
                let list_w = (popup_layout.list_viewport.width() - 16.0).max(16.0);
                let row_h = crate::combobox::COMBO_ROW;
                let mut popup_glyphs = Vec::new();
                for pos in popup_layout.first_visible..popup_layout.last_visible {
                    let item_idx = state.filtered()[pos];
                    let row_rect = Rect::new(
                        list_x,
                        popup_layout.list_viewport.origin.y + pos as f32 * row_h
                            - popup_layout.scroll_y,
                        list_w,
                        row_h,
                    );
                    if let Some(item) = desc.items.get(item_idx) {
                        popup_glyphs.extend(text_ctx.shape_line_ellipsized(
                            &item.label,
                            row_rect,
                            13.0,
                            400,
                            AlignX::Left,
                            AlignY::Middle,
                        ));
                    }
                }
                let mut popup_out = crate::combobox::emit_combobox_popup_with_placement(
                    &desc,
                    state,
                    popup,
                    popup_layout.chosen_placement,
                    None,
                    &mut popup_glyphs,
                );
                let per_node_overlay_key = crate::combobox::combobox_overlay_key(node);
                for overlay in &mut popup_out.overlays {
                    overlay.key = per_node_overlay_key;
                }
                out.overlays.extend(popup_out.overlays);
                out.scroll_areas.extend(popup_out.scroll_areas);
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use unbound_text::pinyin::ShuangpinScheme;

    fn desc() -> ComboboxDesc {
        let items = vec![
            ComboItem::new("apple", "Apple"),
            ComboItem::new("banana", "Banana"),
            ComboItem::new("berry", "Berry"),
            ComboItem::new("cherry", "Cherry"),
        ];
        ComboboxDesc::new(Rect::new(10.0, 10.0, 200.0, 34.0), items)
    }

    #[test]
    fn typing_filters_and_ranks_prefix_matches_first() {
        let desc = desc();
        let mut state = ComboboxState::new(&desc);
        state.set_query(&desc, "b");
        assert_eq!(state.filtered(), &[1, 2]);
        state.set_query(&desc, "be");
        assert_eq!(state.filtered(), &[2]);
        state.set_query(&desc, "");
        assert_eq!(state.filtered().len(), 4);
    }

    #[test]
    fn filtering_is_case_insensitive() {
        let desc = desc();
        let mut state = ComboboxState::new(&desc);
        state.set_query(&desc, "APP");
        assert_eq!(state.filtered(), &[0]);
    }

    #[test]
    fn filtering_supports_chinese_pinyin_and_shuangpin() {
        let items = vec![
            ComboItem::new("shader", "着色器"),
            ComboItem::new("material", "材质球"),
            ComboItem::new("pipeline", "渲染管线"),
        ];
        let d = ComboboxDesc::new(Rect::new(0.0, 0.0, 200.0, 34.0), items);
        let mut state = ComboboxState::new(&d);
        state.set_query(&d, "zsq");
        assert_eq!(state.filtered(), &[0]);
        assert_eq!(state.char_ranges_for(0), &[(0, 3)]);

        state.query = TextEditState::with_text("cdviqq");
        state.refilter_with_config(
            &d,
            SearchConfig::new().with_shuangpin_scheme(ShuangpinScheme::Xiaohe),
        );
        assert_eq!(state.filtered(), &[1]);
    }

    #[test]
    fn overflowing_dropdown_registers_ephemeral_scrollable_area() {
        let items: Vec<ComboItem> = (0..12)
            .map(|i| ComboItem::new(format!("k{i}"), format!("Option {i}")))
            .collect();
        let d = ComboboxDesc::new(Rect::new(10.0, 10.0, 200.0, 34.0), items).max_visible(5);
        let mut state = ComboboxState::new(&d);
        state.open(&d);
        let popup = d.popup_rect(Rect::new(0.0, 0.0, 800.0, 600.0));
        let out = emit_combobox_popup(&d, &state, popup, None, &mut []);
        assert_eq!(out.scroll_areas.len(), 1);
        assert_eq!(
            out.scroll_areas[0].persistence,
            ScrollPersistence::Ephemeral
        );
        assert_eq!(out.scroll_areas[0].scrollbar_host_rect, Some(popup));
        assert_eq!(out.scroll_areas[0].layer, unbound_input::HitLayer::TransientPopup);
        assert!(out.scroll_areas[0].z >= unbound_abi::LayerTier::TRANSIENT_POPUP_BASE);
        assert!(out.scroll_areas[0].content_size.y > out.scroll_areas[0].viewport.height());
    }

    #[test]
    fn highlight_wraps_and_skips_disabled_options() {
        let mut desc = desc();
        desc.items[1].disabled = true;
        let mut state = ComboboxState::new(&desc);
        state.open(&desc);
        assert_eq!(state.highlighted(), Some(0));
        assert!(state.move_highlight(&desc, 1));
        assert_eq!(state.highlighted(), Some(2), "banana is skipped");
        state.highlighted = Some(3);
        assert!(state.move_highlight(&desc, 1));
        assert_eq!(state.highlighted(), Some(0), "wraps to the top");
    }

    #[test]
    fn accepting_commits_the_highlight_and_closes() {
        let desc = desc();
        let mut state = ComboboxState::new(&desc);
        state.open(&desc);
        state.move_highlight(&desc, 2);
        assert_eq!(state.accept(&desc), Some(2));
        assert_eq!(state.selected_value(&desc), Some("berry"));
        assert!(!state.is_open());
        assert_eq!(state.display_text(&desc), "Berry");
    }

    #[test]
    fn keyboard_navigation_opens_and_closes() {
        let desc = desc();
        let mut state = ComboboxState::new(&desc);
        let down = state.key(&desc, ComboboxKey::Down);
        assert!(down.handled && state.is_open());
        assert!(state.key(&desc, ComboboxKey::Down).handled);
        let enter = state.key(&desc, ComboboxKey::Enter);
        assert_eq!(enter.committed, Some(1));
        assert!(enter.closed);

        state.open(&desc);
        let escape = state.key(&desc, ComboboxKey::Escape);
        assert!(escape.closed);
        assert!(!state.is_open());
    }

    #[test]
    fn the_popup_stays_inside_the_viewport() {
        let mut desc = desc();
        desc.rect = Rect::new(600.0, 500.0, 180.0, 34.0);
        let viewport = Rect::new(0.0, 0.0, 680.0, 520.0);
        let popup = desc.popup_rect(viewport);
        assert!(popup.max().y <= viewport.max().y);
        assert!(popup.max().x <= viewport.max().x);
        assert_eq!(popup.size.x, desc.rect.size.x);
    }

    #[test]
    fn the_trigger_reports_an_expanded_combo_box() {
        let desc = desc();
        let mut state = ComboboxState::new(&desc);
        state.open(&desc);
        let output = emit_combobox_trigger(3, &desc, &state, ControlState::default(), &mut []);
        let a11y = output.a11y.expect("reachable");
        assert_eq!(a11y.role, Role::ComboBox);
        assert_eq!(a11y.expanded, Some(true));
        assert_eq!(
            output.hit.as_ref().map(|hit| hit.cursor),
            Some(Some(CursorKind::Pointer))
        );
    }

    #[test]
    fn the_popup_paints_one_row_per_visible_match() {
        let desc = desc();
        let mut state = ComboboxState::new(&desc);
        state.open(&desc);
        let popup = Rect::new(10.0, 50.0, 200.0, 4.0 * COMBO_ROW + COMBO_PADDING * 2.0);
        let output = emit_combobox_popup(&desc, &state, popup, Some(1), &mut []);
        assert_eq!(output.overlays.len(), 1);
        assert!(output.overlays[0].surface_chrome.is_some());
        assert_eq!(
            output.overlays[0].primitives.len(),
            state.filtered().len() * 2,
            "one row surface + one constant selection indicator slot per visible match"
        );
        assert_eq!(output.overlays[0].a11y[0].1.role, Role::ListBox);
        let mut collector = crate::SceneCollector::new(0);
        collector.push(1, output);
        assert_eq!(collector.primitives.len(), 1 + state.filtered().len() * 2);
        assert_eq!(collector.backdrops.len(), 1);
    }

    #[test]
    fn closed_combobox_ignores_up_and_enter_and_open_skips_disabled_first_item() {
        let mut d = desc();
        d.items[0].disabled = true;
        let mut state = ComboboxState::new(&d);
        assert!(!state.key(&d, ComboboxKey::Up).handled);
        assert!(!state.key(&d, ComboboxKey::Enter).handled);
        state.open(&d);
        assert_eq!(state.highlighted(), Some(1));
    }

    #[test]
    fn trigger_chevron_is_symmetric_curve_pair() {
        let desc = desc();
        let state = ComboboxState::new(&desc);
        let out = emit_combobox_trigger(3, &desc, &state, ControlState::default(), &mut []);
        let curves: Vec<_> = out
            .primitives
            .iter()
            .filter(|p| p.prim_type() == unbound_gpu::data::PrimType::Curve)
            .collect();
        assert_eq!(curves.len(), 2);
        assert_eq!(curves[0].local_pos, curves[1].local_pos);
        assert_eq!(curves[0].size, curves[1].size);
        let p_left = out.payloads[curves[0].extra_payload_idx as usize];
        let p_right = out.payloads[curves[1].extra_payload_idx as usize];
        assert_eq!(p_left.line_width, p_right.line_width);
        assert_eq!(p_left.p2, p_right.p0);
        assert!((p_left.p0[0] + p_right.p2[0] - curves[0].size[0]).abs() < 1e-4);
    }

    #[test]
    fn adaptive_popup_expands_all_rows_in_tall_viewport_and_scrolls_in_short_viewport() {
        let items: Vec<ComboItem> = (0..16)
            .map(|i| ComboItem::new(format!("k{i}"), format!("Option {i}")))
            .collect();
        let d = ComboboxDesc::new(Rect::new(10.0, 20.0, 200.0, 34.0), items);
        assert_eq!(d.max_visible, None);
        let mut state = ComboboxState::new(&d);
        state.open(&d);

        let tall_popup = d.popup_rect(Rect::new(0.0, 0.0, 800.0, 900.0));
        let expected_natural_h = 16.0 * COMBO_ROW + COMBO_PADDING * 2.0;
        assert!((tall_popup.height() - expected_natural_h).abs() < 1e-3);
        let tall_out = emit_combobox_popup(&d, &state, tall_popup, None, &mut []);
        assert!(
            tall_out.scroll_areas.is_empty(),
            "tall viewport fitting all 16 items must not emit scrollbar"
        );

        let short_popup = d.popup_rect(Rect::new(0.0, 0.0, 800.0, 300.0));
        assert!(short_popup.height() < expected_natural_h);
        assert!(short_popup.max().y <= 300.0 - TOOLTIP_VIEWPORT_MARGIN + 1e-3);
        let short_out = emit_combobox_popup(&d, &state, short_popup, None, &mut []);
        assert_eq!(short_out.scroll_areas.len(), 1);
        assert_eq!(
            short_out.scroll_areas[0].scrollbar_host_rect,
            Some(short_popup)
        );
    }

    #[test]
    fn trigger_hover_and_pressed_tokens_match_dual_theme_brightness_contract() {
        let d = desc();
        let state = ComboboxState::new(&d);
        let idle = emit_combobox_trigger(3, &d, &state, ControlState::default(), &mut []);
        let hovered = emit_combobox_trigger(
            3,
            &d,
            &state,
            ControlState {
                phase: crate::PointerPhase::Hovered,
                ..ControlState::default()
            },
            &mut [],
        );
        let pressed = emit_combobox_trigger(
            3,
            &d,
            &state,
            ControlState {
                phase: crate::PointerPhase::Pressed,
                ..ControlState::default()
            },
            &mut [],
        );
        let disabled = emit_combobox_trigger(
            3,
            &d,
            &state,
            ControlState {
                disabled: true,
                ..ControlState::default()
            },
            &mut [],
        );

        assert_eq!(idle.primitives.len(), hovered.primitives.len());
        assert_eq!(idle.primitives.len(), pressed.primitives.len());
        assert_eq!(idle.primitives.len(), disabled.primitives.len());

        assert_eq!(
            idle.primitives[0].fill_token_or_uv,
            u32::from(Token::CONTROL_FILL.raw())
        );
        assert_eq!(
            hovered.primitives[0].fill_token_or_uv,
            u32::from(Token::CONTROL_HOVER.raw())
        );
        assert_eq!(
            pressed.primitives[0].fill_token_or_uv,
            u32::from(Token::CONTROL_PRESSED.raw())
        );

        let composite = |fg: unbound_math::color::Color, bg: unbound_math::color::Color| {
            let inv = 1.0 - fg.a;
            unbound_math::color::Color::new(
                fg.r * fg.a + bg.r * inv,
                fg.g * fg.a + bg.g * inv,
                fg.b * fg.a + bg.b * inv,
                fg.a + bg.a * inv,
            )
        };
        let dark = unbound_theme::win11::dark();
        let d_card = composite(dark.color(Token::CARD_BG), dark.color(Token::SURFACE));
        let d_rest = composite(dark.color(Token::CONTROL_FILL), d_card);
        let d_hover = composite(dark.color(Token::CONTROL_HOVER), d_card);
        let d_pressed = composite(dark.color(Token::CONTROL_PRESSED), d_card);
        assert!(
            d_hover.luminance() > d_rest.luminance() && d_pressed.luminance() < d_rest.luminance(),
            "dark ComboBox must brighten on hover and darken below rest on pressed"
        );

        let light = unbound_theme::win11::light();
        let l_card = composite(light.color(Token::CARD_BG), light.color(Token::SURFACE));
        let l_rest = composite(light.color(Token::CONTROL_FILL), l_card);
        let l_hover = composite(light.color(Token::CONTROL_HOVER), l_card);
        let l_pressed = composite(light.color(Token::CONTROL_PRESSED), l_card);
        assert!(
            l_rest.luminance() > l_hover.luminance() && l_hover.luminance() > l_pressed.luminance(),
            "light ComboBox must darken monotonically on hover and pressed"
        );
    }

    #[test]
    fn mouse_open_keeps_control_stroke_and_only_keyboard_focus_visible_uses_outline_strong() {
        let d = desc();
        let mut open_state = ComboboxState::new(&d);
        open_state.open = true;

        let mouse_open = emit_combobox_trigger(
            1,
            &d,
            &open_state,
            ControlState {
                focused: true,
                focus_visible: false,
                ..ControlState::default()
            },
            &mut [],
        );
        assert_eq!(
            mouse_open.primitives[1].border_token_or_tex,
            u32::from(Token::CONTROL_STROKE.raw())
        );
        assert!(mouse_open.focus_visual.is_none());

        let closed_state = ComboboxState::new(&d);
        let kb_focused = emit_combobox_trigger(
            1,
            &d,
            &closed_state,
            ControlState {
                focused: true,
                focus_visible: true,
                ..ControlState::default()
            },
            &mut [],
        );
        assert_eq!(
            kb_focused.primitives[1].border_token_or_tex,
            u32::from(Token::OUTLINE_STRONG.raw())
        );
        assert!(kb_focused.focus_visual.is_some());
    }

    #[test]
    fn combobox_popup_uses_menu_elevation_and_8dp_4dp_nested_geometry() {
        let d = desc();
        let mut s = ComboboxState::new(&d);
        s.open(&d);
        let popup = Rect::new(40.0, 76.0, 200.0, 140.0);
        let out = emit_combobox_popup(&d, &s, popup, Some(0), &mut []);
        assert_eq!(out.overlays.len(), 1);
        let ov = &out.overlays[0];
        let chrome = ov
            .surface_chrome
            .expect("ComboBox popup must attach SurfaceChrome::overlay");
        assert_eq!(chrome.corner_radii, [8.0; 4]);
        assert_eq!(
            chrome.elevation_shadow,
            OverlayElevationTier::Menu.shadow_radius()
        );

        let item_prim = ov
            .primitives
            .iter()
            .find(|p| (p.size[1] - COMBO_ROW).abs() < 0.01)
            .expect("combobox item row primitive");
        assert_eq!(unbound_math::f16::unpack_radii(item_prim.corner_radii), [4.0; 4]);
    }

    #[test]
    fn combobox_layout_transition_snapshot_uses_stable_keys_flip_up_and_scroll() {
        let viewport = Rect::new(0.0, 0.0, 640.0, 260.0);
        let mut d = ComboboxDesc::new(
            Rect::new(20.0, 210.0, 240.0, 34.0),
            vec![
                ComboItem::new("val_a", "Alpha"),
                ComboItem::new("val_b", "Beta"),
                ComboItem::new("val_c", "Gamma"),
                ComboItem::new("val_d", "Delta"),
                ComboItem::new("val_e", "Epsilon"),
            ],
        );
        d.max_visible = Some(3);
        let mut s = ComboboxState::new(&d);
        assert!(
            d.overlay_layout_transition_snapshot(0xC001, &s, viewport)
                .is_none()
        );

        s.open(&d);
        s.set_scroll_offset_y(&d, COMBO_ROW);
        let ov = d
            .overlay_layout_transition_snapshot(0xC001, &s, viewport)
            .expect("open combobox should produce overlay snapshot");
        assert_eq!(ov.overlay_key, combobox_overlay_key(0xC001));
        assert!(ov.clip_rect.max().y <= d.rect.origin.y + 1.0);
        assert!((ov.snapshot.scroll_offset.y - COMBO_ROW).abs() < 1e-3);
        let key_gamma = ov.snapshot.items[2].key;

        s.set_query(&d, "gam");
        let ov_filtered = d
            .overlay_layout_transition_snapshot(0xC001, &s, viewport)
            .expect("filtered combobox snapshot");
        assert_eq!(ov_filtered.snapshot.items.len(), 1);
        assert_eq!(ov_filtered.snapshot.items[0].key, key_gamma);
    }

    #[test]
    fn combo_item_supports_optional_disabled_reason() {
        let enabled = ComboItem::new("auto", "Auto");
        assert!(!enabled.disabled);
        assert_eq!(enabled.disabled_reason(), None);

        let disabled_plain = ComboItem::new("manual", "Manual").disabled(true);
        assert!(disabled_plain.disabled);
        assert_eq!(disabled_plain.disabled_reason(), None);

        let disabled_with_reason = ComboItem::new("immediate", "Immediate")
            .with_disabled_reason("Display does not support tearing");
        assert!(disabled_with_reason.disabled);
        assert_eq!(
            disabled_with_reason.disabled_reason(),
            Some("Display does not support tearing")
        );
    }

    #[test]
    fn popup_anchors_selection_indicator_on_selected_and_distinguishes_temp_highlight() {
        let desc = desc();
        let mut state = ComboboxState::new(&desc);
        state.open(&desc);
        let popup = Rect::new(10.0, 50.0, 200.0, 4.0 * COMBO_ROW + COMBO_PADDING * 2.0);

        let fallback_out = emit_combobox_popup(&desc, &state, popup, Some(2), &mut []);
        let prims = &fallback_out.overlays[0].primitives;
        assert_eq!(prims.len(), state.filtered().len() * 2);
        assert_eq!(
            prims[0].fill_token_or_uv,
            u32::from(Token::NAV_SELECTED.raw())
        );
        assert_eq!(prims[1].fill_token_or_uv, u32::from(Token::PRIMARY.raw()));
        assert!((prims[1].opacity() - 1.0).abs() < 0.01);
        assert!((prims[1].size[0] - 3.0).abs() < 1e-4);
        assert!((prims[1].size[1] - 16.0).abs() < 1e-4);
        assert_eq!(prims[4].fill_token_or_uv, u32::from(Token::HOVER.raw()));
        assert_eq!(prims[5].opacity(), 0.0);

        let _ = state.key(&desc, ComboboxKey::Enter);
        assert_eq!(state.selected(), Some(0));
        state.set_query(&desc, "");
        state.open(&desc);
        let _ = state.key(&desc, ComboboxKey::Down);
        assert_eq!(state.highlighted(), Some(1));

        let split_out = emit_combobox_popup(&desc, &state, popup, Some(2), &mut []);
        let sp = &split_out.overlays[0].primitives;
        assert_eq!(sp.len(), state.filtered().len() * 2);
        assert_eq!(sp[0].fill_token_or_uv, u32::from(Token::NAV_SELECTED.raw()));
        assert!((sp[1].opacity() - 1.0).abs() < 0.01);
        assert_eq!(sp[2].fill_token_or_uv, u32::from(Token::HOVER.raw()));
        assert_eq!(sp[3].opacity(), 0.0);
        assert_eq!(sp[4].fill_token_or_uv, u32::from(Token::HOVER.raw()));
        assert_eq!(sp[5].opacity(), 0.0);
    }
}
