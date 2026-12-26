
use accesskit::Role;
use unbound_a11y::A11yNode;
use unbound_input::{CursorKind, HitRegion, Shape};
use unbound_math::{Rect, Vec2};
use unbound_text::GlyphQuad;
use unbound_theme::Token;
use unbound_theme::typography::{font_size, geometry, weight};

use crate::primitive::{glyphs, outlined};
use crate::switch::CONTROL_LAYER;
use crate::{AlignX, AlignY, ControlState, TextCtx, UiWidget, WidgetInputEvent, WidgetIntent, WidgetReduceCtx, WidgetReduceOutcome, WidgetOutput};

pub const PIVOT_HEIGHT: f32 = 48.0;
pub const PIVOT_GAP: f32 = 24.0;
pub const PIVOT_INDICATOR_HEIGHT: f32 = 3.0;
const PIVOT_INDICATOR_INSET: f32 = 5.0;
const PIVOT_INDICATOR_INSET_X: f32 = 4.0;
const PIVOT_ITEM_CORNER_RADIUS: f32 = 6.0;
const PIVOT_INDICATOR_MIN_WIDTH: f32 = 16.0;
const PIVOT_INDICATOR_MAX_WIDTH: f32 = 24.0;
const PIVOT_INDICATOR_WIDTH_RATIO: f32 = 0.34;

#[derive(Clone, Debug, PartialEq)]
pub struct PivotItem {
    pub label: String,
    pub width: f32,
}

impl PivotItem {
    #[must_use]
    pub fn new(label: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            width: 0.0,
        }
    }

    #[must_use]
    pub fn with_width(mut self, width: f32) -> Self {
        self.width = width.max(0.0);
        self
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct PivotDesc {
    pub rect: Rect,
    pub items: Vec<PivotItem>,
    pub selected: usize,
    pub gap: f32,
    pub indicator_height: f32,
    pub z: u16,
}

impl PivotDesc {
    #[must_use]
    pub fn new(rect: Rect, labels: &[&str]) -> Self {
        Self {
            rect,
            items: labels.iter().map(|label| PivotItem::new(*label)).collect(),
            selected: 0,
            gap: PIVOT_GAP,
            indicator_height: PIVOT_INDICATOR_HEIGHT,
            z: 0,
        }
    }

    #[must_use]
    pub fn with_item_widths(mut self, widths: &[f32]) -> Self {
        for (item, width) in self.items.iter_mut().zip(widths.iter().copied()) {
            item.width = width.max(0.0);
        }
        self
    }

    #[must_use]
    pub fn with_selected(mut self, selected: usize) -> Self {
        self.selected = selected.min(self.items.len().saturating_sub(1));
        self
    }

    #[must_use]
    pub fn with_gap(mut self, gap: f32) -> Self {
        self.gap = gap.max(0.0);
        self
    }

    #[must_use]
    pub fn with_z(mut self, z: u16) -> Self {
        self.z = z;
        self
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.items.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    #[must_use]
    pub fn item_rect(&self, index: usize) -> Rect {
        let count = self.items.len();
        if count == 0 || index >= count {
            return Rect::new(
                self.rect.origin.x,
                self.rect.origin.y,
                0.0,
                self.rect.height(),
            );
        }
        let total_gap = self.gap * (count.saturating_sub(1)) as f32;
        let available = (self.rect.width() - total_gap).max(0.0);
        let fixed: f32 = self.items.iter().map(|item| item.width).sum();
        let auto_count = self.items.iter().filter(|item| item.width <= 0.0).count();
        let fallback = if auto_count == 0 {
            0.0
        } else {
            (available - fixed).max(0.0) / auto_count as f32
        };
        let mut x = self.rect.origin.x;
        for item in self.items.iter().take(index) {
            x += if item.width > 0.0 {
                item.width
            } else {
                fallback
            } + self.gap;
        }
        let width = if self.items[index].width > 0.0 {
            self.items[index].width
        } else {
            fallback
        };
        Rect::new(x, self.rect.origin.y, width, self.rect.height())
    }

    #[must_use]
    pub fn indicator_rect(&self, index: usize) -> Rect {
        let item = self.item_rect(index);
        let inset_x = PIVOT_INDICATOR_INSET_X.min(item.width() * 0.5);
        let max_inner_w = (item.width() - inset_x * 2.0).max(0.0);
        let pill_w = (item.width() * PIVOT_INDICATOR_WIDTH_RATIO)
            .clamp(PIVOT_INDICATOR_MIN_WIDTH, PIVOT_INDICATOR_MAX_WIDTH)
            .min(max_inner_w);
        let pill_x = item.origin.x + (item.width() - pill_w) * 0.5;
        Rect::new(
            pill_x,
            item.max().y - PIVOT_INDICATOR_INSET - self.indicator_height,
            pill_w,
            self.indicator_height,
        )
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PivotState {
    pub selected: usize,
}

impl PivotState {
    #[must_use]
    pub fn new(selected: usize) -> Self {
        Self { selected }
    }
}

#[must_use]
fn self_indicator_radius(height: f32) -> f32 {
    (height * 0.5).max(1.0)
}

#[must_use]
pub fn emit_pivot_item(
    node: u64,
    desc: &PivotDesc,
    index: usize,
    state: ControlState,
    label: &[GlyphQuad],
) -> WidgetOutput {
    let item = desc.item_rect(index);
    let active = index == desc.selected;
    let disabled = state.disabled;

    let mut primitives = Vec::with_capacity(3 + label.len());
    let mut payloads = Vec::with_capacity(label.len());
    let z = desc.z;

    let item_fill = if !disabled
        && matches!(
            state.phase,
            crate::PointerPhase::Hovered | crate::PointerPhase::Pressed
        )
    {
        Token::NAV_HOVER
    } else {
        Token::NONE
    };
    primitives.push(outlined(
        item,
        PIVOT_ITEM_CORNER_RADIUS,
        item_fill,
        Token::NONE,
        0.0,
        0.0,
        z,
    ));

    let label_color = if disabled {
        Token::TEXT_DISABLED
    } else if active {
        Token::TEXT_PRIMARY
    } else {
        Token::TEXT_SECONDARY
    };
    glyphs(label, label_color, z, &mut primitives, &mut payloads);

    let focus_visual = (state.focus_visible && active)
        .then(|| crate::FocusVisualSpec::standard(item, unbound_theme::CornerRole::Control.base_radius()));

    let indicator = desc.indicator_rect(index);
    primitives.push(outlined(
        indicator,
        self_indicator_radius(indicator.height()),
        if active { Token::PRIMARY } else { Token::NONE },
        Token::NONE,
        0.0,
        0.0,
        z,
    ));

    let hit = (!disabled).then(|| {
        HitRegion::new(node, CONTROL_LAYER, u32::from(z), item)
            .with_shape(Shape::Rounded {
                radii: [unbound_theme::CornerRole::Control.base_radius(); 4],
                corner_n: 2.0,
            })
            .with_cursor(CursorKind::Pointer)
    });
    let label_text = desc
        .items
        .get(index)
        .map(|i| i.label.clone())
        .unwrap_or_default();
    let mut a11y = A11yNode::new(Role::Tab, label_text, item)
        .clickable()
        .disabled(disabled);
    a11y.selected = active;

    let mut out = WidgetOutput {
        primitives,
        payloads,
        hit,
        a11y: Some(a11y),
        focusable: !disabled,
        focus_visual,
        ..Default::default()
    };
    if out.focusable {
        out.push_focus_node(
            unbound_input::FocusNode::new(unbound_input::FocusId::new(node))
                .with_shortcut_context(unbound_input::commands::builtin_contexts::LIST),
        );
    }
    out
}

impl UiWidget for PivotDesc {
    type State = PivotState;

    const FOCUS_CONTRACT: crate::ergonomics::FocusContract =
        crate::ergonomics::FocusContract::RovingGroup { orientation: unbound_input::RovingOrientation::Horizontal, activation: unbound_input::RovingActivation::FollowFocus };

    fn initial_state(&self) -> Self::State {
        PivotState::new(self.selected)
    }

    fn sync_state(&self, state: &mut Self::State) {
        state.selected = self.selected;
    }

    fn intrinsic_size(&self, text_ctx: &mut TextCtx<'_>) -> Vec2 {
        let mut width = self.gap * (self.items.len().saturating_sub(1)) as f32;
        for item in &self.items {
            width += if item.width > 0.0 {
                item.width
            } else {
                let measured = text_ctx.measure_line(&item.label, font_size::BODY, weight::REGULAR);
                measured.x + 2.0 * geometry::PIVOT_LABEL_PADDING
            };
        }
        Vec2::new(
            width.max(self.rect.width()),
            self.rect.height().max(PIVOT_HEIGHT),
        )
    }

    fn reduce(
        &self,
        state: &mut Self::State,
        rect: Rect,
        event: &WidgetInputEvent,
        _ctx: &WidgetReduceCtx,
    ) -> WidgetReduceOutcome {
        match event {
            WidgetInputEvent::PointerDown { pos, .. } => {
                let mut laid = self.clone();
                laid.rect = rect;
                for index in 0..laid.items.len() {
                    if laid.item_rect(index).contains_point(*pos) {
                        if state.selected != index {
                            state.selected = index;
                            return WidgetReduceOutcome::with_intent(WidgetIntent::SelectIndex(
                                index,
                            ));
                        }
                        return WidgetReduceOutcome::ignored();
                    }
                }
                WidgetReduceOutcome::ignored()
            }
            WidgetInputEvent::Command { id, .. } => {
                use unbound_input::commands::builtin_commands as bc;
                if self.items.is_empty() {
                    return WidgetReduceOutcome::ignored();
                }
                let last = self.items.len().saturating_sub(1);
                let next = match id.as_str() {
                    bc::NAV_LEFT | bc::NAV_UP => state.selected.saturating_sub(1),
                    bc::NAV_RIGHT | bc::NAV_DOWN => (state.selected + 1).min(last),
                    bc::NAV_HOME => 0,
                    bc::NAV_END => last,
                    _ => return WidgetReduceOutcome::ignored(),
                };
                if next != state.selected {
                    state.selected = next;
                    WidgetReduceOutcome::with_intent(WidgetIntent::SelectIndex(next))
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
        desc.selected = state.selected.min(desc.items.len().saturating_sub(1));

        let mut out = WidgetOutput::default();
        for index in 0..desc.items.len() {
            let item = desc.item_rect(index);
            let weight = if index == desc.selected {
                weight::SEMIBOLD
            } else {
                weight::REGULAR
            };
            let label = text_ctx.shape_line(
                &desc.items[index].label,
                item,
                font_size::BODY,
                weight,
                AlignX::Center,
                AlignY::Middle,
            );
            let mut item_out =
                emit_pivot_item(node + 1 + index as u64, &desc, index, control, &label);
            item_out.hit = None;
            out.primitives.append(&mut item_out.primitives);
            out.payloads.append(&mut item_out.payloads);
            if let Some(a11y) = item_out.a11y.take() {
                out.sub_a11y.push((node + 1 + index as u64, a11y));
            }
        }

        out.hit = (!control.disabled).then(|| {
            HitRegion::new(node, CONTROL_LAYER, u32::from(desc.z), desc.rect)
                .with_shape(Shape::Rounded {
                    radii: [unbound_theme::CornerRole::Control.base_radius(); 4],
                    corner_n: 2.0,
                })
                .with_cursor(CursorKind::Pointer)
        });
        out.a11y = Some(A11yNode::new(Role::TabList, "Pivot", desc.rect));
        out.focusable = !control.disabled;
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn desc() -> PivotDesc {
        PivotDesc::new(
            Rect::new(10.0, 20.0, 300.0, PIVOT_HEIGHT),
            &["Overview", "Activity", "Settings"],
        )
    }

    #[test]
    fn labels_share_the_available_width_evenly() {
        let desc = desc();
        for index in 0..3 {
            let rect = desc.item_rect(index);
            assert!((rect.width() - 84.0).abs() < 0.01);
            assert!((rect.height() - PIVOT_HEIGHT).abs() < 0.01);
        }
        assert!((desc.item_rect(1).origin.x - (10.0 + 84.0 + PIVOT_GAP)).abs() < 0.01);
        assert!((desc.item_rect(2).origin.x - (10.0 + 2.0 * (84.0 + PIVOT_GAP))).abs() < 0.01);
    }

    #[test]
    fn explicit_widths_are_respected() {
        let desc = desc().with_item_widths(&[96.0, 120.0, 64.0]);
        assert!((desc.item_rect(0).width() - 96.0).abs() < 0.01);
        assert!((desc.item_rect(1).width() - 120.0).abs() < 0.01);
        assert!(
            (desc.item_rect(2).origin.x - (10.0 + 96.0 + 120.0 + 2.0 * PIVOT_GAP)).abs() < 0.01
        );
    }

    #[test]
    fn indicator_hugs_the_bottom_edge() {
        let desc = desc();
        let item = desc.item_rect(1);
        let indicator = desc.indicator_rect(1);
        let ring = item.inflate(-2.0);
        let expected_w = PIVOT_INDICATOR_MAX_WIDTH;
        let expected_x = item.origin.x + (item.width() - expected_w) * 0.5;
        assert!((indicator.height() - PIVOT_INDICATOR_HEIGHT).abs() < 0.01);
        assert!((indicator.max().y - (desc.rect.max().y - PIVOT_INDICATOR_INSET)).abs() < 0.01);
        assert!((indicator.width() - expected_w).abs() < 0.01);
        assert!((indicator.origin.x - expected_x).abs() < 0.01);
        assert!(ring.contains_rect(&indicator));
    }

    #[test]
    fn emit_marks_the_selected_tab() {
        let desc = desc().with_selected(1);
        let glyphs = Vec::new();
        let selected = emit_pivot_item(1, &desc, 1, ControlState::default(), &glyphs);
        let idle = emit_pivot_item(2, &desc, 0, ControlState::default(), &glyphs);
        assert!(selected.a11y.as_ref().expect("semantic node").selected);
        assert!(!idle.a11y.as_ref().expect("semantic node").selected);
        assert_eq!(
            selected.a11y.as_ref().expect("semantic node").role,
            Role::Tab
        );
        assert_eq!(selected.primitives.len(), idle.primitives.len());
    }

    #[test]
    fn click_and_keyboard_move_the_selection() {
        let desc = desc();
        let mut state = PivotState::new(0);
        let position = Vec2::new(desc.item_rect(2).origin.x + 4.0, desc.rect.origin.y + 8.0);
        assert!(desc.reduce(
            &mut state,
            desc.rect,
            &WidgetInputEvent::PointerDown {
                button: unbound_input::PointerButton::Left,
                pos: position,
                click_count: 1,
                shift: false,
            }, &crate::WidgetReduceCtx::default()
        ).is_consumed());
        assert_eq!(state.selected, 2);
        let home_cmd = WidgetInputEvent::Command {
            id: unbound_input::commands::CommandId::new(
                unbound_input::commands::builtin_commands::NAV_HOME,
            ),
            phase: unbound_input::TriggerPhase::Press,
        };
        assert!(desc.reduce(
            &mut state,
            desc.rect,
            &home_cmd,
            &crate::WidgetReduceCtx::default()
        ).is_consumed());
        assert_eq!(state.selected, 0);
        assert!(!desc.reduce(
            &mut state,
            desc.rect,
            &home_cmd,
            &crate::WidgetReduceCtx::default()
        ).is_consumed());

        let zero_desc = PivotDesc::new(Rect::ZERO, &["Overview", "Activity", "Settings"]);
        let laid_rect = Rect::new(40.0, 80.0, 300.0, PIVOT_HEIGHT);
        let mut laid = zero_desc.clone();
        laid.rect = laid_rect;
        let second_pos = Vec2::new(laid.item_rect(1).origin.x + 6.0, laid_rect.origin.y + 10.0);
        assert!(zero_desc.reduce(
            &mut state,
            laid_rect,
            &WidgetInputEvent::PointerDown {
                button: unbound_input::PointerButton::Left,
                pos: second_pos,
                click_count: 1,
                shift: false,
            }, &crate::WidgetReduceCtx::default()
        ).is_consumed());
        assert_eq!(state.selected, 1);
    }
}
