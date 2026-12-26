
use accesskit::Role;
use unbound_a11y::A11yNode;
use unbound_gpu::data::GpuPrimitiveInstance;
use unbound_input::{CursorKind, HitRegion};
use unbound_math::Rect;
use unbound_text::GlyphQuad;
use unbound_text::search::{SearchConfig, SearchMatcher};
use unbound_theme::{Token, concentric_inner_radii};

use crate::primitive::{glyphs, outlined, surface, surface_radii};
use crate::selection_indicator::{SelectionIndicatorState, push_selection_indicator};
use crate::switch::CONTROL_LAYER;
use crate::{
    ControlState, OverlayElevationTier, OverlaySurface, PointerPhase, SurfaceChrome, WidgetOutput,
};
use unbound_input::KeyName;
use unbound_math::Vec2;
use crate::ergonomics::{AlignX, AlignY, TextCtx, UiWidget, WidgetInputEvent, WidgetReduceCtx, WidgetReduceOutcome};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AutoCompleteMatch<'a> {
    pub text: &'a str,
    pub index: usize,
    pub score: u32,
    pub char_ranges: Vec<(usize, usize)>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AutoCompleteState {
    pub query: String,
    pub highlighted: usize,
    pub open: bool,
}

impl AutoCompleteState {
    #[must_use]
    pub fn filter<'a>(&self, candidates: &'a [String]) -> Vec<&'a str> {
        self.filter_with_highlights(candidates)
            .into_iter()
            .map(|m| m.text)
            .collect()
    }

    #[must_use]
    pub fn filter_with_highlights<'a>(
        &self,
        candidates: &'a [String],
    ) -> Vec<AutoCompleteMatch<'a>> {
        self.filter_with_config(candidates, SearchConfig::new())
    }

    #[must_use]
    pub fn filter_with_config<'a>(
        &self,
        candidates: &'a [String],
        config: SearchConfig,
    ) -> Vec<AutoCompleteMatch<'a>> {
        let trimmed = self.query.trim();
        if trimmed.is_empty() {
            return candidates
                .iter()
                .enumerate()
                .map(|(index, c)| AutoCompleteMatch {
                    text: c.as_str(),
                    index,
                    score: 0,
                    char_ranges: Vec::new(),
                })
                .collect();
        }

        let matcher = SearchMatcher::with_config(config);
        let mut matches: Vec<AutoCompleteMatch<'a>> = candidates
            .iter()
            .enumerate()
            .filter_map(|(index, candidate)| {
                let outcome = matcher.match_text(candidate, trimmed)?;
                let char_ranges = outcome
                    .field_matches
                    .first()
                    .map(|fm| fm.char_ranges.clone())
                    .unwrap_or_default();
                Some(AutoCompleteMatch {
                    text: candidate.as_str(),
                    index,
                    score: outcome.score,
                    char_ranges,
                })
            })
            .collect();

        matches.sort_by(|a, b| b.score.cmp(&a.score).then_with(|| a.index.cmp(&b.index)));
        matches
    }
}

#[must_use]
pub const fn autocomplete_option_node(node: u64, index: usize) -> u64 {
    node.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ (0xB00 + index as u64)
}

#[derive(Clone, Debug, PartialEq)]
pub struct AutoCompleteDesc {
    pub rect: Rect,
    pub value: String,
    pub suggestion_count: usize,
    pub suggestions: Vec<String>,
    pub open: bool,
    pub row_height: f32,
    pub scroll_offset_y: f32,
    pub viewport: Option<Rect>,
    pub label: String,
    pub z: u16,
}

#[derive(Clone, Debug, PartialEq)]
pub struct AutoCompletePopupLayout {
    pub popup_rect: Rect,
    pub chosen_placement: crate::overlay::Placement,
    pub list_viewport: Rect,
    pub row_height: f32,
    pub scroll_y: f32,
    pub visible_rows: Vec<(usize, Rect)>,
}

#[must_use]
pub const fn autocomplete_overlay_key(node: u64) -> u64 {
    node ^ 0x4143_4F56_0001u64
}

impl AutoCompleteDesc {
    #[must_use]
    pub fn compute_popup_layout(
        &self,
        viewport_override: Option<Rect>,
    ) -> Option<AutoCompletePopupLayout> {
        if !self.open || self.suggestions.is_empty() {
            return None;
        }
        let row_h = self.row_height.max(1.0);
        let pad = 4.0_f32;
        let max_visible_rows = self.suggestions.len().min(6);
        let natural_h = max_visible_rows as f32 * row_h + pad * 2.0;
        let min_h = (row_h * 3.0 + pad * 2.0).min(natural_h);
        let popup_w = self.rect.width().max(16.0);
        let effective_viewport = viewport_override
            .or(self.viewport)
            .filter(|v| v.width() > 0.0 && v.height() > 0.0);
        let (popup_rect, chosen_placement) = if let Some(vp) = effective_viewport {
            let placed = crate::overlay::place_adaptive_popup(
                self.rect,
                unbound_math::Vec2::new(popup_w, natural_h),
                unbound_math::Vec2::new(popup_w, min_h),
                vp,
                crate::overlay::Placement::BottomStart,
                crate::overlay::TOOLTIP_VIEWPORT_MARGIN,
            );
            (placed.rect, placed.chosen_placement)
        } else {
            (
                Rect::new(
                    self.rect.origin.x,
                    self.rect.max().y + 4.0,
                    popup_w,
                    natural_h,
                ),
                crate::overlay::Placement::BottomStart,
            )
        };
        let list_viewport = Rect::new(
            popup_rect.origin.x + pad,
            popup_rect.origin.y + pad,
            (popup_rect.width() - pad * 2.0).max(16.0),
            (popup_rect.height() - pad * 2.0).max(0.0),
        );
        let total_content_h = self.suggestions.len() as f32 * row_h;
        let max_scroll = (total_content_h - list_viewport.height()).max(0.0);
        let scroll_y = self.scroll_offset_y.clamp(0.0, max_scroll);
        let first_visible = (scroll_y / row_h).floor().max(0.0) as usize;
        let fit_rows = ((list_viewport.height() / row_h).ceil().max(1.0)) as usize;
        let last_visible = first_visible
            .saturating_add(fit_rows)
            .min(self.suggestions.len());
        let mut visible_rows = Vec::with_capacity(last_visible.saturating_sub(first_visible));
        for idx in first_visible..last_visible {
            let y = list_viewport.origin.y + idx as f32 * row_h - scroll_y;
            let row_r = Rect::new(
                list_viewport.origin.x,
                y,
                list_viewport.width(),
                (row_h - 2.0).max(1.0),
            );
            if row_r.max().y > list_viewport.origin.y && row_r.origin.y < list_viewport.max().y {
                visible_rows.push((idx, row_r));
            }
        }
        Some(AutoCompletePopupLayout {
            popup_rect,
            chosen_placement,
            list_viewport,
            row_height: row_h,
            scroll_y,
            visible_rows,
        })
    }

    #[must_use]
    pub fn layout_transition_snapshot_with_keys(
        &self,
        suggestion_keys: &[u64],
        row_height: f32,
    ) -> crate::layout_transition::WidgetLayoutTransitionSnapshot {
        let mut sized = self.clone();
        sized.row_height = row_height.max(1.0);
        sized.layout_transition_snapshot_for_viewport(suggestion_keys, sized.viewport)
    }

    #[must_use]
    pub fn layout_transition_snapshot_for_viewport(
        &self,
        suggestion_keys: &[u64],
        viewport: Option<Rect>,
    ) -> crate::layout_transition::WidgetLayoutTransitionSnapshot {
        let Some(layout) = self.compute_popup_layout(viewport) else {
            let fallback = Rect::new(
                self.rect.origin.x,
                self.rect.max().y + 4.0,
                self.rect.width(),
                0.0,
            );
            return crate::layout_transition::WidgetLayoutTransitionSnapshot::empty(
                fallback,
                unbound_anim::LayoutTransitionAxis::Vertical,
            );
        };
        let fallback_keys = if suggestion_keys.len() < self.suggestions.len() {
            crate::layout_transition::stable_layout_item_keys_from_labels(
                "autocomplete",
                &self.suggestions,
            )
        } else {
            Vec::new()
        };
        let scroll_offset = unbound_math::Vec2::new(0.0, layout.scroll_y);
        let mut items = Vec::with_capacity(self.suggestions.len());
        for (idx, _) in self.suggestions.iter().enumerate() {
            let y =
                layout.list_viewport.origin.y + idx as f32 * layout.row_height - layout.scroll_y;
            let screen_r = Rect::new(
                layout.list_viewport.origin.x,
                y,
                layout.list_viewport.width(),
                (layout.row_height - 2.0).max(1.0),
            );
            let visible = screen_r.max().y > layout.list_viewport.origin.y
                && screen_r.origin.y < layout.list_viewport.max().y;
            let local_rect = crate::layout_transition::to_container_local_rect(
                screen_r,
                layout.list_viewport.origin,
                scroll_offset,
            );
            let key = suggestion_keys
                .get(idx)
                .copied()
                .unwrap_or_else(|| fallback_keys[idx]);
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
    pub fn layout_transition_snapshot(
        &self,
        row_height: f32,
    ) -> crate::layout_transition::WidgetLayoutTransitionSnapshot {
        self.layout_transition_snapshot_with_keys(&[], row_height)
    }

    #[must_use]
    pub fn overlay_layout_transition_snapshot(
        &self,
        node: u64,
        viewport: Option<Rect>,
    ) -> Option<crate::layout_transition::OverlayLayoutTransitionSnapshot> {
        let layout = self.compute_popup_layout(viewport)?;
        let snap = self.layout_transition_snapshot_for_viewport(&[], viewport);
        Some(crate::input_dropdown::build_overlay_dropdown_snapshot(
            autocomplete_overlay_key(node),
            layout.list_viewport,
            layout.scroll_y,
            0,
            false,
            snap.items,
        ))
    }

    #[must_use]
    pub fn new(rect: Rect, value: impl Into<String>, suggestion_count: usize) -> Self {
        Self {
            rect,
            value: value.into(),
            suggestion_count,
            suggestions: Vec::new(),
            open: false,
            row_height: 26.0,
            scroll_offset_y: 0.0,
            viewport: None,
            label: "AutoComplete".to_owned(),
            z: 600,
        }
    }

    #[must_use]
    pub const fn with_row_height(mut self, row_height: f32) -> Self {
        self.row_height = row_height.max(1.0);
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
    pub fn with_suggestions(mut self, suggestions: Vec<String>, open: bool) -> Self {
        self.suggestion_count = suggestions.len();
        self.suggestions = suggestions;
        self.open = open;
        self
    }
}

#[must_use]
pub fn emit_autocomplete(
    node: u64,
    desc: &AutoCompleteDesc,
    state: ControlState,
    label_glyphs: &[GlyphQuad],
) -> WidgetOutput {
    emit_autocomplete_with_suggestions(node, desc, state, None, label_glyphs, &[])
}

#[must_use]
pub fn emit_autocomplete_with_suggestions(
    node: u64,
    desc: &AutoCompleteDesc,
    state: ControlState,
    highlighted: Option<usize>,
    label_glyphs: &[GlyphQuad],
    suggestion_glyphs: &[GlyphQuad],
) -> WidgetOutput {
    let mut primitives = Vec::with_capacity(3 + label_glyphs.len());
    let mut payloads = Vec::with_capacity(label_glyphs.len());

    let hovered = state.phase == PointerPhase::Hovered;
    primitives.push(outlined(
        desc.rect,
        4.0,
        if state.disabled {
            Token::CONTROL_DISABLED_BG
        } else if hovered {
            Token::CONTROL_HOVER
        } else {
            Token::CONTROL_FILL
        },
        if state.disabled {
            Token::CONTROL_DISABLED_BORDER
        } else if state.focused {
            Token::OUTLINE_STRONG
        } else {
            Token::CONTROL_STROKE
        },
        1.0,
        0.0,
        desc.z,
    ));

    let badge_r = Rect::new(
        desc.rect.max().x - 18.0,
        desc.rect.origin.y + (desc.rect.height() - 10.0) * 0.5,
        10.0,
        10.0,
    );
    let mut badge = surface(badge_r, 5.0, Token::PRIMARY, desc.z + 1);
    if desc.suggestion_count == 0 {
        badge.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(badge.depth_u16(), 0.0);
    }
    primitives.push(badge);

    if !label_glyphs.is_empty() {
        glyphs(
            label_glyphs,
            Token::TEXT_PRIMARY,
            desc.z + 3,
            &mut primitives,
            &mut payloads,
        );
    }

    let hit = (!state.disabled).then(|| {
        HitRegion::new(node, CONTROL_LAYER, u32::from(desc.z), desc.rect)
            .with_cursor(CursorKind::Text)
    });
    let mut a11y =
        A11yNode::new(Role::TextInput, desc.label.clone(), desc.rect).disabled(state.disabled);
    a11y.value = desc.value.clone();

    let text_input_mode = if !state.disabled {
        unbound_input::TextInputMode::active_with_cursor_area(
            true,
            [
                desc.rect.origin.x,
                desc.rect.origin.y,
                desc.rect.size.x,
                desc.rect.size.y,
            ],
        )
    } else {
        unbound_input::TextInputMode::None
    };

    let mut out = WidgetOutput {
        primitives,
        payloads,
        hit,
        a11y: Some(a11y),
        focusable: !state.disabled,
        text_input_mode,
        ..Default::default()
    };
    if out.focusable {
        out.push_focus_node(
            unbound_input::FocusNode::new(unbound_input::FocusId::new(node))
                .with_text_input(text_input_mode)
                .with_shortcut_context(unbound_input::commands::builtin_contexts::DROPDOWN),
        );
    }

    if !state.disabled
        && let Some(layout) = desc.compute_popup_layout(desc.viewport)
    {
        let popup_r = layout.popup_rect;
        let overlay_key = autocomplete_overlay_key(node);
        let chrome = SurfaceChrome::overlay(popup_r, 0)
            .with_node(overlay_key)
            .with_radius(8.0)
            .with_elevation(OverlayElevationTier::Menu);
        let mut overlay = OverlaySurface::menu(overlay_key, popup_r)
            .with_surface_chrome(chrome)
            .with_motion(crate::overlay::OverlayMotionKind::PopupSlide)
            .with_placement(layout.chosen_placement);
        overlay.hits.push(
            HitRegion::new(overlay_key, CONTROL_LAYER, 0, popup_r).with_cursor(CursorKind::Default),
        );
        for &(idx, row_r) in &layout.visible_rows {
            let Some(label) = desc.suggestions.get(idx) else {
                continue;
            };
            let is_highlighted = highlighted == Some(idx);
            let row_fill = if is_highlighted {
                Token::NAV_SELECTED
            } else {
                Token::NONE
            };
            let row_radii = concentric_inner_radii(
                [
                    popup_r.origin.x,
                    popup_r.origin.y,
                    popup_r.width(),
                    popup_r.height(),
                ],
                [8.0; 4],
                [
                    row_r.origin.x,
                    row_r.origin.y,
                    row_r.width(),
                    row_r.height(),
                ],
                [4.0; 4],
            );
            overlay
                .push_concentric_primitive(surface_radii(row_r, row_radii, row_fill, 1), [4.0; 4]);
            push_selection_indicator(
                &mut overlay.primitives,
                row_r,
                SelectionIndicatorState::new(is_highlighted, false, state.disabled, false),
                2,
            );
            let key = autocomplete_option_node(node, idx);
            overlay.with_sub_control(
                key,
                HitRegion::new(key, CONTROL_LAYER, 1, row_r).with_cursor(CursorKind::Pointer),
                A11yNode::new(Role::ListItem, label.clone(), row_r).clickable(),
                true,
            );
        }
        if !suggestion_glyphs.is_empty() {
            glyphs(
                suggestion_glyphs,
                Token::TEXT_PRIMARY,
                2,
                &mut overlay.primitives,
                &mut overlay.payloads,
            );
        }
        out.overlays.push(overlay);
    }

    out
}

impl AutoCompleteDesc {
    #[must_use]
    pub fn input(value: impl Into<String>, suggestions: Vec<String>) -> Self {
        let count = suggestions.len();
        Self::new(Rect::ZERO, value, count).with_suggestions(suggestions, false)
    }
}

impl UiWidget for AutoCompleteDesc {
    type State = crate::autocomplete::AutoCompleteState;

    const FOCUS_CONTRACT: crate::ergonomics::FocusContract =
        crate::ergonomics::FocusContract::TextInput { ime_allowed: true };

    fn layout_transition_snapshot(
        &self,
        rect: Rect,
        state: &Self::State,
    ) -> Option<crate::layout_transition::WidgetLayoutTransitionSnapshot> {
        let mut desc = self.clone();
        desc.rect = rect;
        desc.open = desc.open || state.open;
        desc.suggestions = state
            .filter(&self.suggestions)
            .into_iter()
            .map(str::to_owned)
            .collect();
        desc.suggestion_count = desc.suggestions.len();
        Some(desc.layout_transition_snapshot_for_viewport(&[], desc.viewport))
    }

    fn initial_state(&self) -> Self::State {
        crate::autocomplete::AutoCompleteState {
            query: self.value.clone(),
            highlighted: 0,
            open: self.open,
        }
    }

    fn intrinsic_size(&self, _text_ctx: &mut TextCtx<'_>) -> Vec2 {
        Vec2::new(
            self.rect.width().max(180.0),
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
            let filtered: Vec<String> = state
                .filter(&self.suggestions)
                .into_iter()
                .map(str::to_owned)
                .collect();
            let visible_count = filtered.len().min(6);
            match event {
                WidgetInputEvent::PointerDown { pos, .. } => {
                    if state.open && visible_count > 0 {
                        let mut hit_desc = self.clone();
                        hit_desc.rect = rect;
                        hit_desc.open = true;
                        hit_desc.suggestions = filtered.clone();
                        hit_desc.suggestion_count = filtered.len();
                        if let Some(popup_layout) = hit_desc.compute_popup_layout(hit_desc.viewport)
                        {
                            if let Some(&(idx, _)) = popup_layout
                                .visible_rows
                                .iter()
                                .find(|(_, row_r)| row_r.contains_point(*pos))
                            {
                                if let Some(chosen) = filtered.get(idx) {
                                    state.query = chosen.clone();
                                    state.highlighted = idx;
                                    state.open = false;
                                    return WidgetReduceOutcome::consumed();
                                }
                            }
                        }
                    }
                    state.open = !state.open;
                    true
                }
                WidgetInputEvent::TextInput(txt) => {
                    state.query.push_str(txt);
                    state.highlighted = 0;
                    state.open = true;
                    true
                }
                WidgetInputEvent::Command { id, .. } => match id.as_str() {
                    unbound_input::commands::builtin_commands::DROPDOWN_OPEN if !state.open => {
                        state.open = true;
                        true
                    }
                    unbound_input::commands::builtin_commands::DROPDOWN_CLOSE if state.open => {
                        state.open = false;
                        true
                    }
                    _ => false,
                },
                WidgetInputEvent::KeyDown(chord) => match chord.key {
                    KeyName::Named("Backspace") => {
                        state.query.pop();
                        state.highlighted = 0;
                        state.open = true;
                        true
                    }
                    KeyName::Named("ArrowDown") => {
                        if !state.open {
                            state.open = true;
                        } else if visible_count > 0 {
                            state.highlighted = (state.highlighted + 1) % visible_count;
                        }
                        true
                    }
                    KeyName::Named("ArrowUp") => {
                        if !state.open {
                            state.open = true;
                        } else if visible_count > 0 {
                            state.highlighted =
                                (state.highlighted + visible_count - 1) % visible_count;
                        }
                        true
                    }
                    KeyName::Named("Enter") => {
                        if state.open {
                            if let Some(chosen) = filtered.get(state.highlighted) {
                                state.query = chosen.clone();
                            }
                            state.open = false;
                            return WidgetReduceOutcome::consumed();
                        }
                        false
                    }
                    KeyName::Named("Escape") => {
                        state.open = false;
                        true
                    }
                    _ => false,
                },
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
        desc.value = state.query.clone();
        let filtered: Vec<String> = state
            .filter(&self.suggestions)
            .into_iter()
            .map(str::to_owned)
            .collect();
        desc.suggestion_count = filtered.len();
        desc.suggestions = filtered;
        desc.open = desc.open || state.open;
        let text_r = Rect::new(
            rect.origin.x + 10.0,
            rect.origin.y + 2.0,
            (rect.width() - 32.0).max(16.0),
            (rect.height() - 4.0).max(16.0),
        );
        let glyphs =
            text_ctx.shape_line(&desc.value, text_r, 13.0, 400, AlignX::Left, AlignY::Middle);
        let mut suggestion_glyphs = Vec::new();
        if !control.disabled
            && let Some(popup_layout) = desc.compute_popup_layout(desc.viewport)
        {
            for &(idx, row_r) in &popup_layout.visible_rows {
                let Some(item) = desc.suggestions.get(idx) else {
                    continue;
                };
                let item_r = Rect::new(
                    row_r.origin.x + 6.0,
                    row_r.origin.y,
                    (row_r.width() - 12.0).max(16.0),
                    row_r.height(),
                );
                suggestion_glyphs.extend(text_ctx.shape_line(
                    item,
                    item_r,
                    12.5,
                    400,
                    AlignX::Left,
                    AlignY::Middle,
                ));
            }
        }
        crate::autocomplete::emit_autocomplete_with_suggestions(
            node,
            &desc,
            control,
            Some(state.highlighted),
            &glyphs,
            &suggestion_glyphs,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use unbound_text::pinyin::ShuangpinScheme;

    #[test]
    fn filter_ranks_prefix_over_substring_and_supports_pinyin_and_highlights() {
        let candidates = vec![
            "材质球".to_owned(), // lang-ok: pinyin/shuangpin matching sample
            "着色器".to_owned(), // lang-ok: pinyin/shuangpin matching sample
            "Unbound Editor".to_owned(),
            "My Unbound Plugin".to_owned(),
        ];
        let mut st = AutoCompleteState {
            query: "unbound".to_owned(),
            highlighted: 0,
            open: true,
        };
        assert_eq!(
            st.filter(&candidates),
            vec!["Unbound Editor", "My Unbound Plugin"]
        );

        st.query = "zsq".to_owned();
        let hits = st.filter_with_highlights(&candidates);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].text, "着色器"); // lang-ok: pinyin/shuangpin matching sample
        assert_eq!(hits[0].char_ranges, vec![(0, 3)]);

        st.query = "cdviqq".to_owned();
        let sp_hits = st.filter_with_config(
            &candidates,
            SearchConfig::new().with_shuangpin_scheme(ShuangpinScheme::Xiaohe),
        );
        assert_eq!(sp_hits.len(), 1);
        assert_eq!(sp_hits[0].text, "材质球"); // lang-ok: pinyin/shuangpin matching sample
    }

    #[test]
    fn suggestions_popup_routes_through_overlay_surface_with_menu_chrome() {
        let desc = AutoCompleteDesc::new(Rect::new(20.0, 20.0, 240.0, 32.0), "un", 2)
            .with_suggestions(vec!["Unbound".to_owned(), "Unity".to_owned()], true);
        let out = emit_autocomplete_with_suggestions(
            42,
            &desc,
            ControlState::default(),
            Some(0),
            &[],
            &[],
        );

        assert_eq!(out.overlays.len(), 1);
        let ov = &out.overlays[0];
        let chrome = ov
            .surface_chrome
            .expect("AutoSuggestBox popup must attach SurfaceChrome::overlay");
        assert_eq!(chrome.role, crate::SurfaceRole::Overlay);
        assert_eq!(chrome.corner_radii, [8.0; 4]);
        assert_eq!(
            chrome.elevation_shadow,
            OverlayElevationTier::Menu.shadow_radius()
        );
        assert_eq!(ov.primitives.len(), 4);
        assert_eq!(
            unbound_math::f16::unpack_radii(ov.primitives[0].corner_radii),
            [4.0; 4]
        );
        assert_eq!(
            ov.primitives[0].fill_token_or_uv,
            u32::from(Token::NAV_SELECTED.raw())
        );
        assert_eq!(
            ov.primitives[1].fill_token_or_uv,
            u32::from(Token::PRIMARY.raw())
        );
        assert!((ov.primitives[1].opacity() - 1.0).abs() < 0.01);
        assert!((ov.primitives[1].size[0] - 3.0).abs() < 1e-4);
        assert_eq!(
            ov.primitives[2].fill_token_or_uv,
            u32::from(Token::NONE.raw())
        );
        assert_eq!(ov.primitives[3].opacity(), 0.0);

        let acrylic = chrome.resolve(crate::SurfaceContext::default().with_supports_backdrop(true));
        assert!(acrylic.backdrop.is_some());
        assert_eq!(acrylic.primitives.len(), 1);
        assert_ne!(acrylic.primitives[0].shadow_blur, 0);

        let translucent = chrome.resolve(crate::SurfaceContext {
            style: crate::SurfaceStyle::Translucent,
            ..crate::SurfaceContext::default()
        });
        assert!(translucent.backdrop.is_none());
        assert_eq!(translucent.primitives.len(), 1);
        assert_ne!(translucent.primitives[0].shadow_blur, 0);

        let solid = chrome.resolve(crate::SurfaceContext {
            style: crate::SurfaceStyle::Solid,
            ..crate::SurfaceContext::default()
        });
        assert!(solid.backdrop.is_none());
        assert_eq!(solid.primitives.len(), 1);
        assert_ne!(solid.primitives[0].shadow_blur, 0);

        let flat = chrome.resolve(crate::SurfaceContext {
            style: crate::SurfaceStyle::Flat,
            ..crate::SurfaceContext::default()
        });
        assert!(flat.backdrop.is_none());
        assert_eq!(flat.primitives.len(), 1);
        assert_eq!(flat.primitives[0].shadow_blur, 0);
    }

    #[test]
    fn autocomplete_overlay_snapshot_reuses_real_layout_with_flip_up_and_scroll() {
        let viewport = Rect::new(0.0, 0.0, 640.0, 220.0);
        let desc = AutoCompleteDesc::new(Rect::new(20.0, 175.0, 240.0, 32.0), "a", 8)
            .with_row_height(30.0)
            .with_scroll_offset_y(30.0)
            .with_viewport(viewport)
            .with_suggestions(
                vec![
                    "Alpha".to_owned(),
                    "Alps".to_owned(),
                    "Anchor".to_owned(),
                    "Angle".to_owned(),
                    "Apex".to_owned(),
                    "Atlas".to_owned(),
                    "Aura".to_owned(),
                    "Axis".to_owned(),
                ],
                true,
            );
        let layout = desc
            .compute_popup_layout(Some(viewport))
            .expect("open autocomplete layout");
        assert!(layout.popup_rect.max().y <= desc.rect.origin.y + 1.0);

        let ov = desc
            .overlay_layout_transition_snapshot(0xAC01, Some(viewport))
            .expect("open autocomplete overlay snapshot");
        assert_eq!(ov.overlay_key, autocomplete_overlay_key(0xAC01));
        assert_eq!(ov.clip_rect, layout.list_viewport);
        assert!((ov.snapshot.scroll_offset.y - 30.0).abs() < 1e-3);
        assert!(!ov.snapshot.items[0].visible);
        assert!(ov.snapshot.items[1].visible);
    }
}
