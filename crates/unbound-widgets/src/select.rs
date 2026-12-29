
use std::collections::BTreeMap;

use unbound_gpu::data::{GpuPayload, GpuPrimitiveInstance, PrimType, SubElement};
use unbound_input::{CursorKind, HitRegion, Shape};
use unbound_math::{Rect, Vec2};
use unbound_text::GlyphQuad;
use unbound_text::search::{SearchConfig, SearchMatcher, SearchOutcome};
use unbound_theme::Token;

use crate::menu::{MenuItem, MenuState};
use crate::overlay::{Placement, place_adaptive_popup, place_combo_popup};
use crate::primitive::{chevron_down_strokes, instance, outlined};
use crate::search_box::SearchBoxState;
use crate::text_input::TextEditState;
use crate::{ControlState, WidgetDesc, WidgetOutput};

pub const SELECT_LAYER: unbound_input::HitLayer = unbound_input::HitLayer::Flow;
pub const SELECT_ROW_HEIGHT: f32 = 37.0;
pub const SELECT_HIGHLIGHT_INSET_X: f32 = 3.0;
pub const SELECT_HIGHLIGHT_INSET_Y: f32 = 2.5;
pub const SELECT_TEXT_INSET: f32 = 14.0;
pub const SELECT_POPUP_MARGIN: f32 = 8.0;
pub const SELECT_MIN_WIDTH: f32 = 140.0;
pub const SELECT_MAX_WIDTH: f32 = 260.0;
pub const SELECT_TRIGGER_CHROME_X: f32 = 40.0;
pub const SELECT_POPUP_CHROME_X: f32 = (SELECT_HIGHLIGHT_INSET_X + SELECT_TEXT_INSET) * 2.0 + 8.0;
const CHEVRON_HALF_WIDTH: f32 = 4.0;
const CHEVRON_HALF_HEIGHT: f32 = 1.5;
const CHEVRON_STROKE: f32 = 1.0;

#[derive(Clone, Debug, PartialEq)]
pub struct SelectDesc {
    pub rect: Rect,
    pub options: Vec<String>,
    pub label: String,
    pub placeholder: String,
    pub disabled_options: Vec<usize>,
    pub disabled_reasons: BTreeMap<usize, String>,
    pub initial_selection: Option<usize>,
    pub radius: f32,
    pub searchable: bool,
    pub search_query: String,
    pub scroll_offset_y: f32,
    pub viewport: Option<Rect>,
    pub z: u16,
    pub style_patch: crate::style_patch::StylePatch,
}

impl SelectDesc {
    #[must_use]
    pub fn new(rect: Rect, options: Vec<String>) -> Self {
        Self {
            rect,
            options,
            label: String::new(),
            placeholder: String::new(),
            disabled_options: Vec::new(),
            disabled_reasons: BTreeMap::new(),
            initial_selection: None,
            radius: unbound_theme::CornerRole::Control.base_radius(),
            searchable: false,
            search_query: String::new(),
            scroll_offset_y: 0.0,
            viewport: None,
            z: 730,
            style_patch: crate::style_patch::StylePatch::EMPTY,
        }
    }

    #[must_use]
    pub const fn with_style_patch(mut self, patch: crate::style_patch::StylePatch) -> Self {
        self.style_patch = patch;
        self
    }

    #[must_use]
    pub const fn with_searchable(mut self, searchable: bool) -> Self {
        self.searchable = searchable;
        self
    }

    #[must_use]
    pub fn with_search_query(mut self, query: impl Into<String>) -> Self {
        self.search_query = query.into();
        self
    }

    #[must_use]
    pub const fn with_scroll_offset_y(mut self, offset: f32) -> Self {
        self.scroll_offset_y = offset.max(0.0);
        self
    }

    #[must_use]
    pub const fn with_viewport(mut self, viewport: Rect) -> Self {
        self.viewport = Some(viewport);
        self
    }

    #[must_use]
    pub const fn with_width(mut self, width: f32) -> Self {
        self.rect.size.x = width;
        self
    }

    #[must_use]
    pub fn with_placeholder(mut self, placeholder: impl Into<String>) -> Self {
        self.placeholder = placeholder.into();
        self
    }

    #[must_use]
    pub fn with_disabled_option(mut self, index: usize) -> Self {
        if !self.disabled_options.contains(&index) {
            self.disabled_options.push(index);
        }
        self
    }

    #[must_use]
    pub fn with_disabled_option_reason(mut self, index: usize, reason: impl Into<String>) -> Self {
        if !self.disabled_options.contains(&index) {
            self.disabled_options.push(index);
        }
        self.disabled_reasons.insert(index, reason.into());
        self
    }

    #[must_use]
    pub fn option_disabled(&self, index: usize) -> bool {
        self.disabled_options.contains(&index) || self.disabled_reasons.contains_key(&index)
    }

    #[must_use]
    pub fn option_disabled_reason(&self, index: usize) -> Option<&str> {
        self.disabled_reasons.get(&index).map(String::as_str)
    }

    #[must_use]
    pub fn display_text<'a>(&'a self, state: &SelectState) -> &'a str {
        self.options
            .get(state.selected.unwrap_or(usize::MAX))
            .map_or(self.placeholder.as_str(), String::as_str)
    }

    #[must_use]
    pub fn text_rect(&self) -> Rect {
        Rect::new(
            self.rect.origin.x + 12.0,
            self.rect.origin.y,
            (self.rect.width() - SELECT_TRIGGER_CHROME_X).max(0.0),
            self.rect.height(),
        )
    }

    #[must_use]
    pub fn text_token(&self, state: &SelectState, control: ControlState) -> Token {
        if control.disabled {
            Token::TEXT_DISABLED
        } else if state.selected.is_some() {
            Token::TEXT_PRIMARY
        } else {
            Token::TEXT_SECONDARY
        }
    }

    #[must_use]
    pub fn measure_longest_option_width(
        &self,
        text_ctx: &mut crate::ergonomics::TextCtx<'_>,
    ) -> f32 {
        self.options
            .iter()
            .map(|opt| text_ctx.measure_line(opt, 14.0, 400).x)
            .fold(0.0_f32, f32::max)
    }

    #[must_use]
    pub fn measure_longest_display_width(
        &self,
        text_ctx: &mut crate::ergonomics::TextCtx<'_>,
    ) -> f32 {
        self.options
            .iter()
            .map(String::as_str)
            .chain(std::iter::once(self.placeholder.as_str()))
            .map(|s| text_ctx.measure_line(s, 14.0, 400).x)
            .fold(0.0_f32, f32::max)
    }

    #[must_use]
    pub fn resolved_popup_width(&self, measured_option_width: f32, viewport: Rect) -> f32 {
        let trigger_w = self.rect.width().max(0.0);
        let content_w = if measured_option_width.is_finite() && measured_option_width > 0.0 {
            measured_option_width.ceil() + SELECT_POPUP_CHROME_X
        } else {
            0.0
        };
        let desired = trigger_w.max(content_w);
        let viewport_safe_w = (viewport.width() - SELECT_POPUP_MARGIN * 2.0).max(0.0);
        if viewport_safe_w > 0.0 {
            desired.min(viewport_safe_w)
        } else {
            desired
        }
    }

    #[must_use]
    pub fn popup_placement_for_width(&self, popup_width: f32, viewport: Rect) -> Placement {
        let safe_right = viewport.max().x - SELECT_POPUP_MARGIN;
        if popup_width > self.rect.width() && self.rect.origin.x + popup_width > safe_right {
            Placement::BottomEnd
        } else {
            Placement::BottomStart
        }
    }

    #[must_use]
    pub fn menu(&self, state: &SelectState, viewport: Rect) -> crate::menu::MenuDesc {
        self.menu_with_measured_width(state, viewport, 0.0)
    }

    #[must_use]
    pub fn menu_with_measured_width(
        &self,
        state: &SelectState,
        viewport: Rect,
        measured_option_width: f32,
    ) -> crate::menu::MenuDesc {
        let width = self.resolved_popup_width(measured_option_width, viewport);
        let size = Vec2::new(width, self.options.len() as f32 * SELECT_ROW_HEIGHT);
        let safe_h = (viewport.height() - SELECT_POPUP_MARGIN * 2.0).max(0.0);
        let placed = if size.y <= safe_h + f32::EPSILON {
            place_combo_popup(
                self.rect,
                size,
                SELECT_ROW_HEIGHT,
                0.0,
                state.selected,
                viewport,
                SELECT_POPUP_MARGIN,
            )
        } else {
            let min_h = (SELECT_ROW_HEIGHT * 3.0).min(size.y);
            let placement = self.popup_placement_for_width(size.x, viewport);
            place_adaptive_popup(
                self.rect,
                size,
                Vec2::new(size.x, min_h),
                viewport,
                placement,
                SELECT_POPUP_MARGIN,
            )
            .rect
        };
        let mut menu = crate::menu::MenuDesc::new(
            placed,
            self.options
                .iter()
                .enumerate()
                .map(|(index, option)| {
                    let mut item =
                        MenuItem::action(option.clone()).selected(state.selected == Some(index));
                    if self.option_disabled(index) {
                        item = item.disabled();
                    }
                    if let Some(reason) = self.option_disabled_reason(index) {
                        item = item.with_tooltip(reason);
                    }
                    item
                })
                .collect(),
        );
        menu.item_height = SELECT_ROW_HEIGHT;
        menu.z = self.z + 1;
        menu.viewport = Some(viewport);
        menu.clamp_height();
        menu
    }

    #[must_use]
    pub fn menu_with_text_ctx(
        &self,
        state: &SelectState,
        viewport: Rect,
        text_ctx: &mut crate::ergonomics::TextCtx<'_>,
    ) -> crate::menu::MenuDesc {
        let measured = self.measure_longest_option_width(text_ctx);
        self.menu_with_measured_width(state, viewport, measured)
    }

    #[must_use]
    pub fn filtered_options<'a>(
        &'a self,
        query: &str,
    ) -> Vec<(usize, &'a str, Option<SearchOutcome>)> {
        self.filtered_options_with_config(query, SearchConfig::new())
    }

    #[must_use]
    pub fn filtered_options_with_config<'a>(
        &'a self,
        query: &str,
        config: SearchConfig,
    ) -> Vec<(usize, &'a str, Option<SearchOutcome>)> {
        if !self.searchable || query.trim().is_empty() {
            return self
                .options
                .iter()
                .enumerate()
                .map(|(idx, opt)| (idx, opt.as_str(), None))
                .collect();
        }
        let matcher = SearchMatcher::with_config(config);
        let mut matched: Vec<(usize, &'a str, SearchOutcome)> = self
            .options
            .iter()
            .enumerate()
            .filter_map(|(idx, opt)| {
                matcher
                    .match_text(opt, query)
                    .map(|outcome| (idx, opt.as_str(), outcome))
            })
            .collect();
        matched.sort_by(|a, b| b.2.score.cmp(&a.2.score).then_with(|| a.0.cmp(&b.0)));
        matched
            .into_iter()
            .map(|(idx, opt, outcome)| (idx, opt, Some(outcome)))
            .collect()
    }

    #[must_use]
    pub fn filtered_menu(
        &self,
        state: &SelectState,
        search: &SearchBoxState,
        viewport: Rect,
    ) -> crate::menu::MenuDesc {
        self.filtered_menu_with_measured_width(state, search, viewport, 0.0)
    }

    #[must_use]
    pub fn filtered_menu_with_measured_width(
        &self,
        state: &SelectState,
        search: &SearchBoxState,
        viewport: Rect,
        measured_option_width: f32,
    ) -> crate::menu::MenuDesc {
        if !self.searchable || search.query().trim().is_empty() {
            return self.menu_with_measured_width(state, viewport, measured_option_width);
        }
        let filtered = self.filtered_options(search.query());
        let row_count = filtered.len().max(1);
        let width = self.resolved_popup_width(measured_option_width, viewport);
        let size = Vec2::new(width, row_count as f32 * SELECT_ROW_HEIGHT);
        let selected_pos = state
            .selected
            .and_then(|sel| filtered.iter().position(|(idx, _, _)| *idx == sel));
        let safe_h = (viewport.height() - SELECT_POPUP_MARGIN * 2.0).max(0.0);
        let placed = if size.y <= safe_h + f32::EPSILON {
            place_combo_popup(
                self.rect,
                size,
                SELECT_ROW_HEIGHT,
                0.0,
                selected_pos,
                viewport,
                SELECT_POPUP_MARGIN,
            )
        } else {
            let min_h = (SELECT_ROW_HEIGHT * 3.0).min(size.y);
            let placement = self.popup_placement_for_width(size.x, viewport);
            place_adaptive_popup(
                self.rect,
                size,
                Vec2::new(size.x, min_h),
                viewport,
                placement,
                SELECT_POPUP_MARGIN,
            )
            .rect
        };
        let mut menu = crate::menu::MenuDesc::new(
            placed,
            filtered
                .into_iter()
                .map(|(orig_idx, label, _)| {
                    let mut item =
                        MenuItem::action(label).selected(state.selected == Some(orig_idx));
                    if self.option_disabled(orig_idx) {
                        item = item.disabled();
                    }
                    if let Some(reason) = self.option_disabled_reason(orig_idx) {
                        item = item.with_tooltip(reason);
                    }
                    item
                })
                .collect(),
        );
        menu.item_height = SELECT_ROW_HEIGHT;
        menu.z = self.z + 1;
        menu.viewport = Some(viewport);
        menu.clamp_height();
        menu
    }

    #[must_use]
    pub fn filtered_menu_with_text_ctx(
        &self,
        state: &SelectState,
        search: &SearchBoxState,
        viewport: Rect,
        text_ctx: &mut crate::ergonomics::TextCtx<'_>,
    ) -> crate::menu::MenuDesc {
        let measured = self.measure_longest_option_width(text_ctx);
        self.filtered_menu_with_measured_width(state, search, viewport, measured)
    }

    #[must_use]
    pub fn searchable_dropdown_desc(
        &self,
        state: &SelectState,
        query: &str,
        viewport: Rect,
    ) -> crate::input_dropdown::InputDropdownDesc {
        let filtered = self.filtered_options(query);
        let option_keys =
            crate::layout_transition::stable_layout_item_keys_from_labels("select", &self.options);
        let mut selected_pos = None;
        let mut hovered_pos = None;
        let items: Vec<crate::input_dropdown::InputDropdownItem> = filtered
            .iter()
            .enumerate()
            .map(|(pos, &(orig_idx, label, _))| {
                if state.selected == Some(orig_idx) {
                    selected_pos = Some(pos);
                }
                if state.highlighted == Some(orig_idx) {
                    hovered_pos = Some(pos);
                }
                let stable_id = format!("select:{:016x}", option_keys[orig_idx]);
                crate::input_dropdown::InputDropdownItem::new(stable_id, label)
                    .with_enabled(!self.option_disabled(orig_idx))
            })
            .collect();
        let mut dd = crate::input_dropdown::InputDropdownDesc::new(self.rect, viewport)
            .with_items(items)
            .with_show_leading_icons(false)
            .with_row_height(SELECT_ROW_HEIGHT)
            .with_selected_index(selected_pos)
            .with_hovered_index(hovered_pos);
        if !query.trim().is_empty() {
            dd = dd.with_highlight_query(query);
        }
        dd
    }

    #[must_use]
    pub fn layout_transition_snapshot(
        &self,
        state: &SelectState,
        query: &str,
        viewport: Rect,
        scroll_y: f32,
    ) -> crate::layout_transition::WidgetLayoutTransitionSnapshot {
        let dd_desc = self.searchable_dropdown_desc(state, query, viewport);
        let dd_state = crate::input_dropdown::InputDropdownState {
            open: state.open && self.searchable && !dd_desc.items.is_empty(),
            scroll_offset: scroll_y.max(0.0),
            ..crate::input_dropdown::InputDropdownState::new()
        };
        dd_desc.layout_transition_snapshot(&dd_state)
    }

    #[must_use]
    pub fn overlay_layout_transition_snapshot(
        &self,
        node: u64,
        state: &SelectState,
        viewport: Rect,
    ) -> Option<crate::layout_transition::OverlayLayoutTransitionSnapshot> {
        if !self.searchable || !state.open {
            return None;
        }
        let dd_desc = self.searchable_dropdown_desc(state, &self.search_query, viewport);
        if dd_desc.items.is_empty() {
            return None;
        }
        let dd_state = crate::input_dropdown::InputDropdownState {
            open: true,
            scroll_offset: self.scroll_offset_y.max(0.0),
            ..crate::input_dropdown::InputDropdownState::new()
        };
        let snap = dd_desc.layout_transition_snapshot(&dd_state);
        Some(crate::input_dropdown::build_overlay_dropdown_snapshot(
            select_overlay_key(node),
            snap.viewport_rect,
            snap.scroll_offset.y,
            0,
            false,
            snap.items,
        ))
    }

    #[must_use]
    pub fn render_searchable_dropdown_overlay(
        &self,
        node: u64,
        state: &SelectState,
        viewport: Rect,
        text_ctx: &mut crate::ergonomics::TextCtx<'_>,
    ) -> WidgetOutput {
        if !self.searchable || !state.open {
            return WidgetOutput::default();
        }
        let dd_desc = self.searchable_dropdown_desc(state, &self.search_query, viewport);
        if dd_desc.items.is_empty() {
            return WidgetOutput::default();
        }
        let mut dd_state = crate::input_dropdown::InputDropdownState {
            open: true,
            scroll_offset: self.scroll_offset_y.max(0.0),
            ..crate::input_dropdown::InputDropdownState::new()
        };
        let mut out = crate::input_dropdown::emit_input_dropdown_with_shaper(
            node,
            &dd_desc,
            &mut dd_state,
            |text, pos, size| {
                text_ctx.shape_line(
                    text,
                    Rect::new(
                        pos.x,
                        pos.y,
                        dd_desc.anchor_rect.width().max(200.0),
                        size + 6.0,
                    ),
                    size,
                    400,
                    crate::ergonomics::AlignX::Left,
                    crate::ergonomics::AlignY::Top,
                )
            },
        );
        let key = select_overlay_key(node);
        for overlay in &mut out.overlays {
            if overlay.key == crate::input_dropdown::input_dropdown_overlay_key(node) {
                overlay.key = key;
            }
        }
        out
    }
}

#[must_use]
pub const fn select_overlay_key(node: u64) -> u64 {
    node ^ 0x5345_4C56_0001u64
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SelectState {
    pub open: bool,
    pub selected: Option<usize>,
    pub highlighted: Option<usize>,
}

impl SelectState {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    pub fn open(&mut self) {
        self.open = true;
        self.highlighted = self.selected;
    }

    pub fn close(&mut self) {
        self.open = false;
        self.highlighted = None;
    }

    pub fn toggle(&mut self) {
        if self.open {
            self.close();
        } else {
            self.open();
        }
    }

    pub fn step(&mut self, desc: &SelectDesc, forward: bool) {
        let count = desc.options.len();
        if count == 0 {
            return;
        }
        let start = self
            .highlighted
            .filter(|&h| h < count)
            .unwrap_or(if forward { count - 1 } else { 0 });
        for offset in 1..=count {
            let index = if forward {
                (start + offset) % count
            } else {
                (start + count - offset) % count
            };
            if !desc.option_disabled(index) {
                self.highlighted = Some(index);
                return;
            }
        }
    }

    pub fn commit(&mut self, desc: &SelectDesc) -> Option<usize> {
        let index = self.highlighted?;
        if index >= desc.options.len() || desc.option_disabled(index) {
            return None;
        }
        self.selected = Some(index);
        self.close();
        Some(index)
    }

    pub fn step_filtered(&mut self, desc: &SelectDesc, query: &str, forward: bool) {
        let filtered = desc.filtered_options(query);
        let indices: Vec<usize> = filtered
            .into_iter()
            .filter_map(|(idx, _, _)| (!desc.option_disabled(idx)).then_some(idx))
            .collect();
        if indices.is_empty() {
            return;
        }
        let next_pos = match self
            .highlighted
            .and_then(|h| indices.iter().position(|&i| i == h))
        {
            Some(pos) => {
                if forward {
                    (pos + 1) % indices.len()
                } else {
                    (pos + indices.len() - 1) % indices.len()
                }
            }
            None => {
                if forward {
                    0
                } else {
                    indices.len() - 1
                }
            }
        };
        self.highlighted = Some(indices[next_pos]);
    }

    #[must_use]
    pub fn label<'a>(&self, desc: &'a SelectDesc) -> Option<&'a str> {
        desc.options
            .get(self.selected?)
            .map(std::string::String::as_str)
    }

    #[must_use]
    pub fn menu_state(&self) -> MenuState {
        MenuState {
            highlighted: self.highlighted,
            ..MenuState::default()
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct SelectSearchState {
    pub select: SelectState,
    pub search: SearchBoxState,
}

impl SelectSearchState {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set_query(&mut self, desc: &SelectDesc, query: impl Into<String>) {
        self.search.edit = TextEditState::with_text(query);
        let filtered = desc.filtered_options(self.search.query());
        self.select.highlighted = filtered
            .into_iter()
            .find(|(idx, _, _)| !desc.option_disabled(*idx))
            .map(|(idx, _, _)| idx);
    }

    pub fn clear_query(&mut self) {
        self.search.edit = TextEditState::new();
    }

    pub fn step(&mut self, desc: &SelectDesc, forward: bool) {
        self.select
            .step_filtered(desc, self.search.query(), forward);
    }

    pub fn commit(&mut self, desc: &SelectDesc) -> Option<usize> {
        let committed = self.select.commit(desc)?;
        self.clear_query();
        Some(committed)
    }

    #[must_use]
    pub fn menu(&self, desc: &SelectDesc, viewport: Rect) -> crate::menu::MenuDesc {
        desc.filtered_menu(&self.select, &self.search, viewport)
    }
}

#[derive(Clone, Debug)]
pub struct SelectWidget {
    pub node: u64,
    pub desc: SelectDesc,
    pub state: SelectState,
}

impl WidgetDesc for SelectWidget {
    fn rect(&self) -> Rect {
        self.desc.rect
    }

    fn key(&self) -> u64 {
        self.node
    }

    fn emit(&self, state: ControlState, glyphs: &mut [unbound_text::GlyphQuad]) -> WidgetOutput {
        emit_select_with_glyphs(self.node, &self.desc, &self.state, state, glyphs)
    }
}

#[must_use]
pub fn emit_select(
    node: u64,
    desc: &SelectDesc,
    state: &SelectState,
    control: ControlState,
) -> WidgetOutput {
    emit_select_with_glyphs(node, desc, state, control, &[])
}

#[must_use]
pub fn shape_and_emit_select(
    node: u64,
    desc: &SelectDesc,
    state: &SelectState,
    control: ControlState,
    text_ctx: &mut crate::ergonomics::TextCtx<'_>,
) -> WidgetOutput {
    let display = desc.display_text(state);
    let glyphs = text_ctx.shape_line_ellipsized(
        display,
        desc.text_rect(),
        14.0,
        400,
        crate::ergonomics::AlignX::Left,
        crate::ergonomics::AlignY::Middle,
    );
    emit_select_with_glyphs(node, desc, state, control, &glyphs)
}

#[must_use]
pub fn emit_select_with_glyphs(
    node: u64,
    desc: &SelectDesc,
    state: &SelectState,
    control: ControlState,
    glyphs: &[GlyphQuad],
) -> WidgetOutput {
    emit_select_with_defaults(node, desc, state, control, glyphs, None)
}

#[must_use]
pub fn emit_select_with_defaults(
    node: u64,
    desc: &SelectDesc,
    state: &SelectState,
    control: ControlState,
    glyphs: &[GlyphQuad],
    style_defaults: Option<&crate::style_patch::WidgetStyleDefaults>,
) -> WidgetOutput {
    let patch = crate::style_patch::resolve_patch_with_defaults(
        desc.style_patch,
        style_defaults,
        crate::style_patch::WidgetStyleKind::Dropdown,
    );
    let rect = desc.rect;
    let radius = patch.radius.unwrap_or(desc.radius);
    let border_width = patch.border_width.unwrap_or(1.0);
    let radii = [radius; 4];
    let fill = if control.disabled {
        patch.bg_disabled.unwrap_or(Token::CONTROL_DISABLED_BG)
    } else if control.phase == crate::PointerPhase::Pressed {
        patch.bg_pressed.unwrap_or(Token::CONTROL_PRESSED)
    } else if state.open || control.phase == crate::PointerPhase::Hovered {
        patch.bg_hover.unwrap_or(Token::CONTROL_HOVER)
    } else {
        patch.bg.unwrap_or(Token::CONTROL_FILL)
    };
    let border = if control.disabled {
        patch.border_disabled.unwrap_or(Token::CONTROL_DISABLED_BORDER)
    } else if control.focus_visible {
        patch.focus_ring.unwrap_or(Token::OUTLINE_STRONG)
    } else if state.open || control.phase == crate::PointerPhase::Hovered {
        patch.border_hover.or(patch.border).unwrap_or(Token::CONTROL_STROKE)
    } else {
        patch.border.unwrap_or(Token::CONTROL_STROKE)
    };
    let mut primitives: Vec<GpuPrimitiveInstance> =
        vec![outlined(rect, radius, fill, border, border_width, 0.0, desc.z)];
    let accent = if control.disabled || control.focus_visible {
        Token::NONE
    } else {
        Token::CONTROL_STROKE_SECONDARY
    };
    let mut payloads: Vec<GpuPayload> = Vec::new();
    let center = Vec2::new(rect.max().x - 20.0, rect.origin.y + rect.height() * 0.5);
    chevron_down_strokes(
        center,
        CHEVRON_HALF_WIDTH,
        CHEVRON_HALF_HEIGHT,
        CHEVRON_STROKE,
        patch.fg.unwrap_or(Token::TEXT_SECONDARY),
        desc.z,
        &mut primitives,
        &mut payloads,
    );

    let ink = if control.disabled {
        patch.fg_disabled.unwrap_or_else(|| desc.text_token(state, control))
    } else {
        patch.fg.unwrap_or_else(|| desc.text_token(state, control))
    };
    for quad in glyphs {
        let payload_idx = payloads.len() as u32;
        payloads.push(GpuPayload {
            p0: [quad.uv[0], quad.uv[1]],
            p1: [quad.uv[2], quad.uv[3]],
            p2: [0.0, 0.0],
            line_width: 0.0,
            extra: 0,
            flags: 0,
            _reserved: [0; 3],
        });
        let mut glyph = instance(
            quad.rect,
            [0.0; 4],
            ink,
            Token::NONE,
            0.0,
            0.0,
            if quad.color {
                PrimType::GlyphColor
            } else {
                PrimType::Glyph
            },
            SubElement::Content,
            desc.z,
        );
        glyph.border_token_or_tex = quad.layer;
        glyph.extra_payload_idx = payload_idx;
        if quad.msdf {
            glyph.prim_type_and_flags |= u32::from(unbound_gpu::data::PrimFlags::MSDF.bits()) << 16;
        }
        primitives.push(glyph);
    }

    let focus_visual =
        (control.focus_visible).then(|| crate::FocusVisualSpec::standard(rect, desc.radius));

    let inset = desc.radius.min(rect.size.x * 0.5);
    let mut bottom_accent = instance(
        Rect::new(
            rect.origin.x + inset,
            rect.max().y - 1.0,
            (rect.size.x - inset * 2.0).max(0.0),
            1.0,
        ),
        [0.0; 4],
        accent,
        Token::NONE,
        0.0,
        0.0,
        PrimType::RoundedRect,
        SubElement::Border,
        desc.z,
    );
    if accent != Token::NONE {
        bottom_accent.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(desc.z, 0.67);
    }
    primitives.push(bottom_accent);

    let hit = (!control.disabled).then(|| {
        HitRegion::new(node, SELECT_LAYER, u32::from(desc.z), rect)
            .with_shape(Shape::Rounded {
                radii,
                corner_n: 2.0,
            })
            .with_cursor(CursorKind::Pointer)
    });
    let display = desc.display_text(state);
    let select_label = if !desc.label.is_empty() {
        desc.label.clone()
    } else if !display.is_empty() {
        display.to_owned()
    } else {
        "Select".to_owned()
    };
    let mut a11y = unbound_a11y::A11yNode::new(accesskit::Role::ComboBox, select_label, rect)
        .clickable()
        .disabled(control.disabled)
        .expanded(state.open)
        .with_value(display.to_owned())
        .with_size_of_set(desc.options.len());
    if !desc.placeholder.is_empty() {
        a11y = a11y.with_placeholder(desc.placeholder.clone());
    }
    a11y.actions.insert(unbound_a11y::A11yAction::Expand);
    a11y.actions.insert(unbound_a11y::A11yAction::Collapse);

    let mut out = WidgetOutput {
        primitives,
        payloads,
        hit,
        a11y: Some(a11y),
        focusable: !control.disabled,
        focus_visual,
        ..Default::default()
    };
    if out.focusable {
        if state.open {
            out.begin_focus_scope(
                unbound_input::FocusScope::new(unbound_input::ScopeId::from_raw(
                    node ^ 0x5345_4C4D_4F44,
                ))
                .with_shortcut_context(unbound_input::commands::builtin_contexts::MODAL),
            );
        }
        out.begin_focus_scope(
            unbound_input::FocusScope::new(unbound_input::ScopeId::from_raw(
                node ^ 0x5345_4C44_5250,
            ))
            .with_shortcut_context(unbound_input::commands::builtin_contexts::DROPDOWN),
        );
        out.push_focus_node(
            unbound_input::FocusNode::new(unbound_input::FocusId::new(node))
                .with_shortcut_context(unbound_input::commands::builtin_contexts::LIST),
        );
        out.end_focus_scope();
        if state.open {
            out.end_focus_scope();
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn desc() -> SelectDesc {
        SelectDesc::new(
            Rect::new(20.0, 20.0, 200.0, 36.0),
            vec!["Apple".into(), "Banana".into(), "Cherry".into()],
        )
    }

    fn viewport() -> Rect {
        Rect::new(0.0, 0.0, 800.0, 600.0)
    }

    #[test]
    fn keyboard_navigation_wraps_and_commits() {
        let desc = desc();
        let mut state = SelectState::new();
        state.open();
        state.step(&desc, true);
        assert_eq!(state.highlighted, Some(0));
        state.step(&desc, true);
        assert_eq!(state.highlighted, Some(1));
        assert_eq!(state.commit(&desc), Some(1));
        assert_eq!(state.selected, Some(1));
        assert!(!state.open);
        assert_eq!(state.label(&desc), Some("Banana"));
    }

    #[test]
    fn escape_closes_without_changing_the_selection() {
        let desc = desc();
        let mut state = SelectState::new();
        state.selected = Some(2);
        state.open();
        assert_eq!(state.highlighted, Some(2));
        state.close();
        assert_eq!(state.selected, Some(2));
        assert_eq!(state.label(&desc), Some("Cherry"));
    }

    #[test]
    fn the_selected_row_overlays_the_field() {
        let desc = desc();
        let mut state = SelectState::new();
        state.selected = Some(0);
        let menu = desc.menu(&state, viewport());
        assert_eq!(menu.rect.origin.x, 20.0);
        assert_eq!(menu.item_height, SELECT_ROW_HEIGHT);
        assert_eq!(menu.rect.height(), 3.0 * SELECT_ROW_HEIGHT);
        let selected_center = menu.rect.origin.y + 0.5 * SELECT_ROW_HEIGHT;
        assert!((selected_center - desc.rect.center().y).abs() < 0.01);
        assert!(menu.items[0].selected);
        assert!(viewport().contains_rect(&menu.rect));
    }

    #[test]
    fn a_dropdown_near_the_bottom_stays_inside_the_viewport() {
        let mut desc = desc();
        desc.rect = Rect::new(20.0, 540.0, 200.0, 36.0);
        let state = SelectState::new();
        let menu = desc.menu(&state, viewport());
        assert!(menu.rect.max().y <= viewport().max().y - SELECT_POPUP_MARGIN + 0.01);
        assert!(viewport().contains_rect(&menu.rect));
    }

    #[test]
    fn the_closed_field_is_pickable_and_exposes_combobox_semantics() {
        let desc = desc();
        let mut state = SelectState::new();
        state.selected = Some(1);
        let output = emit_select(4, &desc, &state, ControlState::default());
        assert_eq!(output.primitives.len(), 4);
        assert!(output.hit.is_some());
        let a11y = output.a11y.as_ref().unwrap();
        assert_eq!(a11y.role, accesskit::Role::ComboBox);
        assert_eq!(a11y.label, "Banana");
        assert_eq!(a11y.value, "Banana");
        assert!(output.focusable);
    }

    #[test]
    fn a_disabled_select_is_not_pickable() {
        let desc = desc();
        let state = SelectState::new();
        let disabled = ControlState {
            disabled: true,
            ..ControlState::default()
        };
        let output = emit_select(4, &desc, &state, disabled);
        assert!(output.hit.is_none());
        assert!(!output.focusable);
    }

    #[test]
    fn searchable_select_filters_and_commits_original_index() {
        let desc = SelectDesc::new(
            Rect::new(20.0, 20.0, 200.0, 36.0),
            vec![
                "Apple".into(),
                "Banana".into(),
                "Blueberry".into(),
                "Cherry".into(),
            ],
        )
        .with_searchable(true);
        let mut state = SelectSearchState::new();
        state.select.open();
        state.set_query(&desc, "blue");
        let filtered = desc.filtered_options(state.search.query());
        assert_eq!(filtered.len(), 1);
        assert_eq!(filtered[0].0, 2);
        assert_eq!(filtered[0].1, "Blueberry");
        assert_eq!(state.commit(&desc), Some(2));
        assert_eq!(state.select.selected, Some(2));
        assert!(state.search.query().is_empty());
    }

    #[test]
    fn chevron_strokes_share_bbox_and_are_horizontally_symmetric() {
        let d = SelectDesc::new(
            Rect::new(20.3, 20.7, 200.5, 35.0),
            vec!["One".into(), "Two".into()],
        );
        let out = emit_select(1, &d, &SelectState::new(), ControlState::default());
        let curves: Vec<_> = out
            .primitives
            .iter()
            .filter(|p| p.prim_type() == PrimType::Curve)
            .collect();
        assert_eq!(curves.len(), 2);
        assert_eq!(curves[0].local_pos, curves[1].local_pos);
        assert_eq!(curves[0].size, curves[1].size);
        let p_left = out.payloads[curves[0].extra_payload_idx as usize];
        let p_right = out.payloads[curves[1].extra_payload_idx as usize];
        assert_eq!(p_left.line_width, p_right.line_width);
        assert_eq!(p_left.p2, p_right.p0, "both legs meet at exact shared apex");
        assert!((p_left.p0[0] + p_right.p2[0] - curves[0].size[0]).abs() < 1e-4);
        assert!((p_left.p0[1] - p_right.p2[1]).abs() < 1e-4);
    }

    #[test]
    fn mouse_open_keeps_control_stroke_and_only_keyboard_focus_visible_uses_outline_strong() {
        let d = SelectDesc::new(
            Rect::new(0.0, 0.0, 200.0, 32.0),
            vec!["Acrylic".into(), "Solid".into()],
        );
        let mut open_state = SelectState::new();
        open_state.open();

        let mouse_open = emit_select(
            1,
            &d,
            &open_state,
            ControlState {
                focused: true,
                focus_visible: false,
                ..ControlState::default()
            },
        );
        assert_eq!(
            mouse_open.primitives[0].border_token_or_tex,
            u32::from(Token::CONTROL_STROKE.raw())
        );
        assert!(mouse_open.focus_visual.is_none());

        let kb_focused = emit_select(
            1,
            &d,
            &SelectState::new(),
            ControlState {
                focused: true,
                focus_visible: true,
                ..ControlState::default()
            },
        );
        assert_eq!(
            kb_focused.primitives[0].border_token_or_tex,
            u32::from(Token::OUTLINE_STRONG.raw())
        );
        assert!(kb_focused.focus_visual.is_some());
    }

    #[test]
    fn single_primitive_background_carries_fill_and_border_without_inset() {
        let d = desc();
        let out = emit_select(4, &d, &SelectState::new(), ControlState::default());
        assert_eq!(out.primitives.len(), 4);
        let bg = &out.primitives[0];
        assert_eq!(bg.local_pos, [d.rect.origin.x, d.rect.origin.y]);
        assert_eq!(bg.size, [d.rect.size.x, d.rect.size.y]);
        assert_eq!(bg.radii(), [d.radius; 4]);
        assert_eq!(bg.fill_token_or_uv, u32::from(Token::CONTROL_FILL.raw()));
        assert_eq!(
            bg.border_token_or_tex,
            u32::from(Token::CONTROL_STROKE.raw())
        );
        assert_eq!(bg.border_width(), 1.0);
    }

    #[test]
    fn searchable_select_snapshot_uses_stable_keys_flip_up_and_scroll() {
        let viewport = Rect::new(0.0, 0.0, 640.0, 240.0);
        let desc = SelectDesc::new(
            Rect::new(20.0, 195.0, 220.0, 32.0),
            vec![
                "Alpha".to_owned(),
                "Beta".to_owned(),
                "Gamma".to_owned(),
                "Delta".to_owned(),
                "Epsilon".to_owned(),
                "Zeta".to_owned(),
                "Eta".to_owned(),
                "Theta".to_owned(),
                "Iota".to_owned(),
            ],
        )
        .with_searchable(true)
        .with_scroll_offset_y(SELECT_ROW_HEIGHT)
        .with_viewport(viewport);

        let mut state = SelectState::new();
        assert!(
            desc.overlay_layout_transition_snapshot(0x5101, &state, viewport)
                .is_none()
        );

        state.open();
        let ov = desc
            .overlay_layout_transition_snapshot(0x5101, &state, viewport)
            .expect("open searchable select should emit overlay snapshot");
        assert_eq!(ov.overlay_key, select_overlay_key(0x5101));
        assert!(ov.clip_rect.max().y <= desc.rect.origin.y + 1.0);
        assert!((ov.snapshot.scroll_offset.y - SELECT_ROW_HEIGHT).abs() < 1e-3);
        let key_gamma = ov.snapshot.items[2].key;

        let filtered_desc = desc
            .clone()
            .with_search_query("gam")
            .with_scroll_offset_y(0.0);
        let ov_filtered = filtered_desc
            .overlay_layout_transition_snapshot(0x5101, &state, viewport)
            .expect("filtered select snapshot");
        assert_eq!(ov_filtered.snapshot.items.len(), 1);
        assert_eq!(ov_filtered.snapshot.items[0].key, key_gamma);
    }

    #[test]
    fn disabled_option_reason_marks_option_disabled_and_propagates_to_menu() {
        let d = desc()
            .with_disabled_option(0)
            .with_disabled_option_reason(1, "Unavailable on this display");
        assert!(d.option_disabled(0));
        assert_eq!(d.option_disabled_reason(0), None);
        assert!(d.option_disabled(1));
        assert_eq!(
            d.option_disabled_reason(1),
            Some("Unavailable on this display")
        );
        assert!(!d.option_disabled(2));
        assert_eq!(d.option_disabled_reason(2), None);

        let menu = d.menu(&SelectState::new(), viewport());
        assert!(menu.items[0].disabled);
        assert_eq!(menu.items[0].tooltip, None);
        assert!(menu.items[1].disabled);
        assert_eq!(
            menu.items[1].tooltip.as_deref(),
            Some("Unavailable on this display")
        );
        assert!(!menu.items[2].disabled);
    }

    #[test]
    fn commit_rejects_disabled_highlighted_option_without_closing_or_changing_selection() {
        let d = desc().with_disabled_option_reason(1, "Blocked by policy");
        let mut state = SelectState::new();
        state.selected = Some(0);
        state.open();
        state.highlighted = Some(1);

        assert_eq!(state.commit(&d), None);
        assert_eq!(state.selected, Some(0));
        assert!(state.open);
        assert_eq!(state.highlighted, Some(1));

        state.step(&d, true);
        assert_eq!(state.highlighted, Some(2));
        assert_eq!(state.commit(&d), Some(2));
        assert_eq!(state.selected, Some(2));
        assert!(!state.open);
    }

    #[test]
    fn search_state_commit_rejects_disabled_option_and_keeps_query() {
        let d = desc()
            .with_searchable(true)
            .with_disabled_option_reason(1, "Disabled");
        let mut state = SelectSearchState::new();
        state.select.selected = Some(0);
        state.select.open();
        state.set_query(&d, "ban");
        assert_eq!(state.select.highlighted, None);
        state.select.highlighted = Some(1);
        assert_eq!(state.commit(&d), None);
        assert_eq!(state.select.selected, Some(0));
        assert!(state.select.open);
        assert_eq!(state.search.query(), "ban");
    }
}
