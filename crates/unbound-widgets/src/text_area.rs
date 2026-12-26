
use accesskit::Role;
use unbound_a11y::{A11yAction, A11yNode};
use unbound_gpu::data::{GpuPrimitiveInstance, PrimType, SubElement};
use unbound_input::{CursorKind, HitRegion, Shape};
use unbound_math::{Rect, Vec2};
use unbound_text::GlyphQuad;
use unbound_text::selection::RoundedSlot;
use unbound_theme::Token;

use crate::primitive::{glyphs as emit_glyphs, instance, outlined, surface};
use crate::scroll::{
    ScrollBarDesc, ScrollPointerEvent, ScrollState, ScrollViewDesc, emit_scrollbar,
};
use crate::switch::CONTROL_LAYER;
use crate::text_input::{
    TextEditState, TextInputDesc, TextInputEvent, floor_boundary, focus_underline,
    reduce_text_input,
};
use crate::{ControlState, PointerPhase, WidgetOutput, sanitize_widget_zoom};

pub const AREA_PADDING: f32 = 10.0;
pub const AREA_RADIUS: f32 = 4.0;
const AREA_PADDING_RIGHT: f32 = 6.0;
const AREA_PADDING_TOP: f32 = 5.0;
const AREA_PADDING_BOTTOM: f32 = 6.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AreaLine {
    pub start: usize,
    pub end: usize,
}

impl AreaLine {
    #[must_use]
    pub const fn new(start: usize, end: usize) -> Self {
        Self { start, end }
    }
}

#[must_use]
pub fn logical_lines(text: &str) -> Vec<AreaLine> {
    let mut lines = Vec::new();
    let mut start = 0usize;
    for (index, byte) in text.bytes().enumerate() {
        if byte == b'\n' {
            let end = if index > start && text.as_bytes()[index - 1] == b'\r' {
                index - 1
            } else {
                index
            };
            lines.push(AreaLine::new(start, end));
            start = index + 1;
        }
    }
    lines.push(AreaLine::new(start, text.len()));
    lines
}

#[derive(Clone, Debug, PartialEq)]
pub struct TextAreaDesc {
    pub rect: Rect,
    pub label: String,
    pub placeholder: String,
    pub disabled: bool,
    pub read_only: bool,
    pub max_bytes: usize,
    pub z: u16,
    pub radius: f32,
    pub line_height: f32,
    pub zoom: f32,
}

impl TextAreaDesc {
    #[must_use]
    pub fn new(rect: Rect) -> Self {
        Self {
            rect,
            label: String::new(),
            placeholder: String::new(),
            disabled: false,
            read_only: false,
            max_bytes: 1 << 20,
            z: 725,
            radius: AREA_RADIUS,
            line_height: 20.0,
            zoom: 1.0,
        }
    }

    #[must_use]
    pub fn with_zoom(mut self, zoom: f32) -> Self {
        self.zoom = sanitize_widget_zoom(zoom);
        self
    }

    #[must_use]
    pub fn effective_zoom(&self) -> f32 {
        sanitize_widget_zoom(self.zoom)
    }

    #[must_use]
    pub fn effective_line_height(&self) -> f32 {
        let base = if self.line_height.is_finite() && self.line_height > 0.0 {
            self.line_height
        } else {
            20.0
        };
        base * self.effective_zoom()
    }

    #[must_use]
    pub fn effective_radius(&self) -> f32 {
        let base = if self.radius.is_finite() && self.radius >= 0.0 {
            self.radius
        } else {
            AREA_RADIUS
        };
        base * self.effective_zoom()
    }

    #[must_use]
    pub fn effective_padding(&self) -> (f32, f32, f32, f32) {
        let z = self.effective_zoom();
        (
            AREA_PADDING * z,
            AREA_PADDING_TOP * z,
            AREA_PADDING_RIGHT * z,
            AREA_PADDING_BOTTOM * z,
        )
    }

    #[must_use]
    pub fn text_rect(&self) -> Rect {
        let (pad_left, pad_top, pad_right, pad_bottom) = self.effective_padding();
        Rect::new(
            self.rect.origin.x + pad_left,
            self.rect.origin.y + pad_top,
            (self.rect.size.x - pad_left - pad_right).max(0.0),
            (self.rect.size.y - pad_top - pad_bottom).max(0.0),
        )
    }

    fn editable(&self) -> bool {
        !self.disabled && !self.read_only
    }
}

#[derive(Clone, Debug)]
pub struct TextAreaState {
    pub edit: TextEditState,
    preferred_column: Option<usize>,
    pub scroll: ScrollState,
    content_height: Option<f32>,
    scrollbar_hovered: bool,
    scrollbar_drag: Option<(f32, f32)>,
}

impl TextAreaState {
    #[must_use]
    pub fn new() -> Self {
        Self {
            edit: TextEditState::new(),
            preferred_column: None,
            scroll: ScrollState::new(),
            content_height: None,
            scrollbar_hovered: false,
            scrollbar_drag: None,
        }
    }

    #[must_use]
    pub fn with_text(text: impl Into<String>) -> Self {
        Self {
            edit: TextEditState::with_text(text),
            preferred_column: None,
            scroll: ScrollState::new(),
            content_height: None,
            scrollbar_hovered: false,
            scrollbar_drag: None,
        }
    }

    #[must_use]
    pub fn text(&self) -> &str {
        self.edit.text()
    }

    #[must_use]
    pub fn preferred_column(&self) -> Option<usize> {
        self.preferred_column
    }

    pub fn clear_preferred(&mut self) {
        self.preferred_column = None;
    }

    pub fn pointer_down_at(
        &mut self,
        shaped: &unbound_text::ShapedText,
        local_pos: Vec2,
        extend: bool,
    ) {
        self.preferred_column = None;
        let offset = shaped.hit_byte_index(self.edit.text(), local_pos + self.scroll.offset());
        self.edit.set_cursor(offset, extend);
    }

    pub fn drag_to(&mut self, shaped: &unbound_text::ShapedText, local_pos: Vec2) {
        self.preferred_column = None;
        let offset = shaped.hit_byte_index(self.edit.text(), local_pos + self.scroll.offset());
        self.edit.set_cursor(offset, true);
    }

    pub fn insert_newline(&mut self, desc: &TextAreaDesc) -> bool {
        if !desc.editable() {
            return false;
        }
        self.preferred_column = None;
        self.edit.insert("\n", desc.max_bytes);
        true
    }

    pub fn handle_event(
        &mut self,
        desc: &TextAreaDesc,
        event: &TextInputEvent,
    ) -> crate::text_input::TextInputOutcome {
        if matches!(
            event,
            TextInputEvent::MoveLeft { .. }
                | TextInputEvent::MoveRight { .. }
                | TextInputEvent::MoveWordLeft { .. }
                | TextInputEvent::MoveWordRight { .. }
                | TextInputEvent::Home { .. }
                | TextInputEvent::End { .. }
        ) {
            self.preferred_column = None;
        }
        let mut editor = TextInputDesc::new(desc.rect);
        editor.disabled = desc.disabled;
        editor.read_only = desc.read_only;
        editor.max_bytes = desc.max_bytes;
        reduce_text_input(&editor, &mut self.edit, event)
    }

    #[must_use]
    pub fn line_index(lines: &[AreaLine], cursor: usize) -> Option<usize> {
        if lines.is_empty() {
            return None;
        }
        lines
            .iter()
            .position(|line| cursor >= line.start && cursor <= line.end)
            .or(Some(lines.len() - 1))
    }

    #[must_use]
    pub fn caret(&self) -> usize {
        self.edit.cursor()
    }

    pub fn move_vertical(&mut self, lines: &[AreaLine], delta: isize, extend: bool) -> bool {
        if lines.is_empty() {
            return false;
        }
        let cursor = self.caret();
        let Some(current) = Self::line_index(lines, cursor) else {
            return false;
        };
        let Some(&line) = lines.get(current) else {
            return false;
        };
        let column = self
            .preferred_column
            .unwrap_or_else(|| cursor.saturating_sub(line.start));
        self.preferred_column = Some(column);
        let target = current
            .saturating_add_signed(delta)
            .min(lines.len().saturating_sub(1));
        if target == current {
            return false;
        }
        let Some(&target_line) = lines.get(target) else {
            return false;
        };
        let offset = floor_boundary(
            self.edit.text(),
            target_line
                .start
                .saturating_add(column)
                .min(target_line.end),
        );
        self.edit.set_cursor(offset, extend);
        true
    }

    pub fn move_paragraph(&mut self, delta: isize, extend: bool) -> bool {
        let lines = logical_lines(self.edit.text());
        self.move_vertical(&lines, delta, extend)
    }

    pub fn set_content_height(&mut self, height: f32) {
        let safe = if height.is_finite() {
            height.max(0.0)
        } else {
            0.0
        };
        self.content_height = Some(safe);
    }

    #[must_use]
    pub fn effective_content_height(&self, desc: &TextAreaDesc) -> f32 {
        let line_count = self
            .edit
            .text()
            .bytes()
            .filter(|&byte| byte == b'\n')
            .count()
            + 1;
        let logical_height = line_count as f32 * desc.effective_line_height();
        self.content_height
            .map_or(logical_height, |h| h.max(logical_height))
    }

    pub fn set_scrollbar_hovered(&mut self, hovered: bool) {
        self.scrollbar_hovered = hovered;
    }

    #[must_use]
    pub fn is_dragging_scrollbar(&self) -> bool {
        self.scrollbar_drag.is_some()
    }

    #[must_use]
    pub fn scrollbar_desc(&self, desc: &TextAreaDesc) -> ScrollBarDesc {
        let mut bar = ScrollBarDesc::vertical(
            desc.text_rect(),
            self.effective_content_height(desc),
            self.scroll.offset().y,
        );
        bar.z = desc.z.saturating_add(1);
        bar.layer = CONTROL_LAYER;
        bar.hovered = self.scrollbar_hovered;
        bar.dragging = self.scrollbar_drag.is_some();
        bar
    }

    pub fn reduce_scrollbar_pointer(
        &mut self,
        desc: &TextAreaDesc,
        content_height: f32,
        event: ScrollPointerEvent,
    ) -> bool {
        let content_height = if content_height.is_finite() {
            content_height.max(0.0)
        } else {
            0.0
        };
        self.content_height = Some(content_height);
        let viewport = desc.text_rect();
        let scroll_desc = ScrollViewDesc::new(viewport, Vec2::new(viewport.size.x, content_height));
        match event {
            ScrollPointerEvent::Press(pos) => {
                let bar = self.scrollbar_desc(desc);
                if !bar.is_overflowing() {
                    return false;
                }
                if bar.thumb_rect().contains_point(pos) {
                    self.scrollbar_drag = Some((pos.y, self.scroll.offset().y));
                    self.scroll.reveal_scrollbar();
                    return true;
                }
                if let Some(next_y) = bar.jump_offset_for_track_click(pos) {
                    self.scroll.jump_to(&scroll_desc, Vec2::new(0.0, next_y));
                    return true;
                }
                false
            }
            ScrollPointerEvent::Drag(pos) => {
                let Some((start_pointer, start_offset)) = self.scrollbar_drag else {
                    return false;
                };
                let bar = self.scrollbar_desc(desc);
                if !bar.is_overflowing() {
                    return false;
                }
                let next_y = bar.offset_for_drag(start_offset, start_pointer, pos.y);
                self.scroll.jump_to(&scroll_desc, Vec2::new(0.0, next_y));
                true
            }
            ScrollPointerEvent::Release => self.scrollbar_drag.take().is_some(),
        }
    }

    pub fn scroll_by(&mut self, desc: &TextAreaDesc, dy: f32, content_height: f32) -> bool {
        self.content_height = Some(content_height.max(0.0));
        let viewport = desc.text_rect();
        let scroll_desc = ScrollViewDesc::new(viewport, Vec2::new(viewport.size.x, content_height));
        let before = self.scroll.target().y;
        self.scroll.scroll_by(&scroll_desc, Vec2::new(0.0, dy));
        (self.scroll.target().y - before).abs() > f32::EPSILON
    }

    pub fn step(
        &mut self,
        desc: &TextAreaDesc,
        dt: f32,
        content_height: f32,
        policy: unbound_anim::MotionPolicy,
    ) -> bool {
        self.content_height = Some(content_height.max(0.0));
        let viewport = desc.text_rect();
        let scroll_desc = ScrollViewDesc::new(viewport, Vec2::new(viewport.size.x, content_height));
        self.scroll.step_with_policy(&scroll_desc, dt, policy)
    }
}

impl Default for TextAreaState {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct TextAreaVisual {
    pub caret: Rect,
    pub selection: Vec<RoundedSlot>,
    pub caret_visible: bool,
}

#[must_use]
pub fn emit_text_area(
    node: u64,
    desc: &TextAreaDesc,
    state: &TextAreaState,
    control: ControlState,
    visual: &TextAreaVisual,
    glyphs: &mut [GlyphQuad],
) -> WidgetOutput {
    let rect = desc.rect;
    let mut primitives = Vec::with_capacity(6 + visual.selection.len() + glyphs.len());
    let mut payloads = Vec::with_capacity(glyphs.len());

    let fill = if control.disabled {
        Token::CONTROL_DISABLED_BG
    } else if control.phase == crate::PointerPhase::Hovered {
        Token::CONTROL_HOVER
    } else {
        Token::CONTROL_FILL
    };
    let radius = desc.effective_radius();
    let border = if control.disabled {
        Token::CONTROL_DISABLED_BORDER
    } else {
        Token::CONTROL_STROKE
    };
    primitives.push(outlined(rect, radius, fill, border, 1.0, 0.0, desc.z));

    primitives.push(focus_underline(
        rect,
        radius,
        desc.z,
        if control.focused && !control.disabled {
            1.0
        } else {
            0.0
        },
    ));

    for slot in &visual.selection {
        primitives.push(instance(
            slot.rect,
            slot.radii,
            Token::SELECTION,
            Token::NONE,
            0.0,
            0.0,
            PrimType::RoundedRect,
            SubElement::Background,
            desc.z,
        ));
    }

    let mut caret = surface(visual.caret, 0.0, Token::TEXT_PRIMARY, desc.z);
    caret.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(
        caret.depth_u16(),
        if control.focused && !control.disabled && visual.caret_visible {
            1.0
        } else {
            0.0
        },
    );
    primitives.push(caret);

    let ink = if control.disabled {
        Token::TEXT_DISABLED
    } else if state.edit.text().is_empty() && !desc.placeholder.is_empty() {
        Token::TEXT_SECONDARY
    } else {
        Token::TEXT_PRIMARY
    };
    emit_glyphs(glyphs, ink, desc.z, &mut primitives, &mut payloads);

    let mut bar = state.scrollbar_desc(desc);
    bar.hovered = bar.hovered
        || (!control.disabled
            && matches!(control.phase, PointerPhase::Hovered | PointerPhase::Pressed));
    bar.disabled = control.disabled;
    let bar_out = emit_scrollbar(node, &bar);
    primitives.extend(bar_out.output.primitives);

    let hit = (!control.disabled).then(|| {
        HitRegion::new(node, CONTROL_LAYER, u32::from(desc.z), rect)
            .with_shape(Shape::Rounded {
                radii: [radius; 4],
                corner_n: 2.0,
            })
            .with_cursor(CursorKind::Text)
    });
    let effective_disabled = control.disabled || desc.disabled;
    let a11y_label = if desc.label.is_empty() {
        if desc.placeholder.is_empty() {
            "Text area".to_owned()
        } else {
            desc.placeholder.clone()
        }
    } else {
        desc.label.clone()
    };
    let mut a11y = A11yNode::new(Role::MultilineTextInput, a11y_label, rect)
        .clickable()
        .disabled(effective_disabled)
        .read_only(desc.read_only)
        .with_value(state.edit.text().to_owned());
    if !desc.placeholder.is_empty() {
        a11y = a11y
            .with_placeholder(desc.placeholder.clone())
            .with_description(desc.placeholder.clone());
    }
    a11y.actions.insert(A11yAction::SetTextSelection);
    if !desc.read_only {
        a11y.actions.insert(A11yAction::SetValue);
        a11y.actions.insert(A11yAction::ReplaceSelectedText);
    }
    let caret_rect = if visual.caret.size.y > 0.0 {
        visual.caret
    } else {
        rect
    };
    let text_input_mode = if !effective_disabled && !desc.read_only {
        unbound_input::TextInputMode::active_with_cursor_area(
            true,
            [
                caret_rect.origin.x,
                caret_rect.origin.y,
                caret_rect.size.x,
                caret_rect.size.y,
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
        focusable: !effective_disabled,
        text_input_mode,
        ..Default::default()
    };
    out.scroll_areas
        .push(crate::scroll::ScrollableArea::from_scrollbar_desc(
            node,
            &bar,
            crate::scroll::ScrollPersistence::Ephemeral,
        ));
    if !control.disabled {
        for sub_hit in bar_out.hits {
            out.sub_hits.push(sub_hit);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn desc() -> TextAreaDesc {
        TextAreaDesc::new(Rect::new(10.0, 10.0, 260.0, 120.0))
    }

    #[test]
    fn logical_lines_end_with_an_empty_line_after_a_newline() {
        let lines = logical_lines("ab\ncd\n");
        assert_eq!(lines.len(), 3);
        assert_eq!(lines[1], AreaLine::new(3, 5));
        assert_eq!(lines[2], AreaLine::new(6, 6));
        assert_eq!(logical_lines("").len(), 1);
    }

    #[test]
    fn inserting_a_newline_splits_the_buffer() {
        let desc = desc();
        let mut state = TextAreaState::with_text("ab");
        state.edit.set_cursor(1, false);
        assert!(state.insert_newline(&desc));
        assert_eq!(state.text(), "a\nb");
        assert_eq!(state.caret(), 2);
    }

    #[test]
    fn vertical_movement_keeps_the_byte_column() {
        let mut state = TextAreaState::with_text("abcdef\nxy\nabcdef");
        let lines = logical_lines(state.text());
        state.edit.set_cursor(5, false);
        assert!(state.move_vertical(&lines, 1, false));
        assert_eq!(state.caret(), 9, "the short line clamps to its end");
        assert!(state.move_vertical(&lines, 1, false));
        assert_eq!(state.caret(), 15, "the column is restored");
        assert!(state.move_vertical(&lines, -1, false));
        assert_eq!(state.caret(), 9);
        assert!(state.move_vertical(&lines, -3, false));
        assert_eq!(state.caret(), 5);
    }

    #[test]
    fn shifting_extends_the_selection_vertically() {
        let mut state = TextAreaState::with_text("aa\nbb\ncc");
        let lines = logical_lines(state.text());
        state.edit.set_cursor(1, false);
        assert!(state.move_vertical(&lines, 1, true));
        assert_eq!(state.edit.selected_text(), Some("a\nb"));
    }

    #[test]
    fn horizontal_events_clear_the_target_column() {
        let desc = desc();
        let mut state = TextAreaState::with_text("aa\nbb");
        let lines = logical_lines(state.text());
        state.edit.set_cursor(1, false);
        state.move_vertical(&lines, 1, false);
        assert!(state.preferred_column().is_some());
        state.handle_event(&desc, &TextInputEvent::MoveLeft { extend: false });
        assert!(state.preferred_column().is_none());
    }

    #[test]
    fn a_read_only_field_rejects_newlines() {
        let mut desc = desc();
        desc.read_only = true;
        let mut state = TextAreaState::with_text("a");
        assert!(!state.insert_newline(&desc));
        assert_eq!(state.text(), "a");
    }

    #[test]
    fn scrolling_clamps_to_the_content_height() {
        let desc = desc();
        let mut state = TextAreaState::new();
        let content = 1000.0;
        assert!(state.scroll_by(&desc, 5000.0, content));
        assert!(state.scroll.target().y > 0.0);
        assert!(state.scroll.target().y <= content);
        for _ in 0..120 {
            state.step(&desc, 1.0 / 60.0, content, unbound_anim::MotionPolicy::normal());
        }
        assert!(state.scroll.offset().y <= content);
        assert!(state.scroll_by(&desc, -5000.0, content));
        assert_eq!(state.scroll.target().y, 0.0);
    }

    #[test]
    fn the_emitter_reports_a_multiline_role_and_value() {
        let state = TextAreaState::with_text("one\ntwo");
        let visual = TextAreaVisual {
            caret: Rect::new(20.0, 20.0, 1.0, 18.0),
            selection: vec![RoundedSlot {
                rect: Rect::new(20.0, 20.0, 40.0, 18.0),
                radii: [3.0; 4],
            }],
            caret_visible: true,
        };
        let output = emit_text_area(
            5,
            &desc(),
            &state,
            ControlState::default(),
            &visual,
            &mut [],
        );
        let a11y = output.a11y.expect("reachable");
        assert_eq!(a11y.role, Role::MultilineTextInput);
        assert_eq!(a11y.value, "one\ntwo");
        assert_eq!(output.primitives.len(), 3 + visual.selection.len());
        assert_eq!(
            output.hit.as_ref().map(|hit| hit.cursor),
            Some(Some(CursorKind::Text))
        );
    }

    #[test]
    fn stable_shape_across_states() {
        let desc = desc();
        let state = TextAreaState::with_text("one\ntwo");
        let mut counts = Vec::new();
        for caret_visible in [false, true] {
            let visual = TextAreaVisual {
                caret: Rect::new(20.0, 20.0, 1.0, 18.0),
                selection: vec![RoundedSlot {
                    rect: Rect::new(20.0, 20.0, 40.0, 18.0),
                    radii: [3.0; 4],
                }],
                caret_visible,
            };
            for phase in [
                crate::PointerPhase::Idle,
                crate::PointerPhase::Hovered,
                crate::PointerPhase::Pressed,
            ] {
                for focused in [false, true] {
                    for disabled in [false, true] {
                        for selected in [false, true] {
                            let control = ControlState {
                                phase,
                                focused,
                                focus_visible: focused,
                                disabled,
                                selected,
                            };
                            let output =
                                emit_text_area(5, &desc, &state, control, &visual, &mut []);
                            counts.push(output.primitives.len());
                        }
                    }
                }
            }
        }
        assert!(
            counts.windows(2).all(|pair| pair[0] == pair[1]),
            "{counts:?}"
        );
    }

    #[test]
    fn text_area_overlay_scrollbar_emits_only_on_overflow_and_supports_drag_and_paging() {
        use crate::scroll::{
            SCROLLBAR_THUMB_IDLE_WIDTH, SCROLLBAR_THUMB_WIDTH, ScrollbarAxis, scrollbar_thumb_node,
            scrollbar_track_node,
        };

        let desc = desc();
        let node = 5u64;
        let thumb_node = scrollbar_thumb_node(node, ScrollbarAxis::Vertical);
        let track_node = scrollbar_track_node(node, ScrollbarAxis::Vertical);
        let visual = TextAreaVisual::default();

        let short_state = TextAreaState::with_text("one\ntwo");
        let short_out = emit_text_area(
            node,
            &desc,
            &short_state,
            ControlState::default(),
            &visual,
            &mut [],
        );
        assert_eq!(short_out.primitives.len(), 3);
        assert!(short_out.sub_hits.is_empty());

        let long_text = (0..15)
            .map(|i| format!("line {i}"))
            .collect::<Vec<_>>()
            .join("\n");
        let mut tall_state = TextAreaState::with_text(long_text);
        let idle_out = emit_text_area(
            node,
            &desc,
            &tall_state,
            ControlState::default(),
            &visual,
            &mut [],
        );
        assert_eq!(idle_out.primitives.len(), 5);
        let track_hit = idle_out
            .sub_hits
            .iter()
            .find(|h| h.node == track_node)
            .expect("text area track hit");
        let thumb_hit = idle_out
            .sub_hits
            .iter()
            .find(|h| h.node == thumb_node)
            .expect("text area thumb hit");
        assert!(desc.text_rect().contains_rect(&track_hit.bounds));
        assert!(desc.text_rect().contains_rect(&thumb_hit.bounds));
        assert_eq!(idle_out.primitives[3].opacity(), 0.0);
        assert!((idle_out.primitives[4].size[0] - SCROLLBAR_THUMB_IDLE_WIDTH).abs() < 0.01);

        tall_state.set_scrollbar_hovered(true);
        let hovered_out = emit_text_area(
            node,
            &desc,
            &tall_state,
            ControlState::default(),
            &visual,
            &mut [],
        );
        assert_eq!(hovered_out.primitives.len(), 5);
        assert!(hovered_out.primitives[3].opacity() > 0.0);
        assert!((hovered_out.primitives[4].size[0] - SCROLLBAR_THUMB_WIDTH).abs() < 0.01);

        let content_h = tall_state.effective_content_height(&desc);
        let track_click = Vec2::new(track_hit.bounds.center().x, track_hit.bounds.max().y - 4.0);
        assert!(tall_state.reduce_scrollbar_pointer(
            &desc,
            content_h,
            ScrollPointerEvent::Press(track_click)
        ));
        assert!(tall_state.scroll.target().y > 0.0);

        let cur_thumb = tall_state.scrollbar_desc(&desc).thumb_rect();
        let drag_start = cur_thumb.center();
        assert!(tall_state.reduce_scrollbar_pointer(
            &desc,
            content_h,
            ScrollPointerEvent::Press(drag_start)
        ));
        assert!(tall_state.is_dragging_scrollbar());
        assert!(tall_state.reduce_scrollbar_pointer(
            &desc,
            content_h,
            ScrollPointerEvent::Drag(Vec2::new(drag_start.x, drag_start.y + 30.0))
        ));
        assert!(tall_state.scroll.offset().y > 0.0);
        assert!(tall_state.reduce_scrollbar_pointer(&desc, content_h, ScrollPointerEvent::Release));
        assert!(!tall_state.is_dragging_scrollbar());
    }

    #[test]
    fn single_primitive_background_carries_fill_and_border_without_inset() {
        let d = desc();
        let state = TextAreaState::with_text("hello");
        let out = emit_text_area(
            5,
            &d,
            &state,
            ControlState::default(),
            &TextAreaVisual::default(),
            &mut [],
        );
        assert_eq!(out.primitives.len(), 3);
        let bg = &out.primitives[0];
        assert_eq!(bg.local_pos, [d.rect.origin.x, d.rect.origin.y]);
        assert_eq!(bg.size, [d.rect.size.x, d.rect.size.y]);
        assert_eq!(bg.radii(), [d.effective_radius(); 4]);
        assert_eq!(bg.fill_token_or_uv, u32::from(Token::CONTROL_FILL.raw()));
        assert_eq!(
            bg.border_token_or_tex,
            u32::from(Token::CONTROL_STROKE.raw())
        );
        assert_eq!(bg.border_width(), 1.0);
    }
}
