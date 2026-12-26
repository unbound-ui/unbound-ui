
use accesskit::Role;
use unbound_a11y::A11yNode;
use unbound_input::{HitRegion, Shape};
use unbound_math::{Rect, Vec2};
use unbound_text::GlyphQuad;
use unbound_theme::Token;

use crate::primitive::{glyphs as emit_glyphs, outlined, surface};
use crate::switch::CONTROL_LAYER;
use crate::{ControlState, PointerPhase, WidgetOutput};

const PANEL_RADIUS: f32 = 8.0;
const NODE_RADIUS: f32 = 4.0;
const GRID_LINE_RADIUS: f32 = 0.0;
const GRID_LINE_THICKNESS: f32 = 1.0;
const NODE_FONT_SIZE: f32 = 12.0;
const PIN_DOT_SIZE: f32 = 6.0;

#[derive(Clone, Debug, PartialEq)]
pub struct CanvasViewItem {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    pub label: String,
}

impl CanvasViewItem {
    #[must_use]
    pub fn new(x: f32, y: f32, width: f32, height: f32, label: impl Into<String>) -> Self {
        Self {
            x,
            y,
            width: width.max(0.0),
            height: height.max(0.0),
            label: label.into(),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct CanvasViewDesc {
    pub rect: Rect,
    pub grid_step: f32,
    pub items: Vec<CanvasViewItem>,
    pub z: f32,
}

impl CanvasViewDesc {
    #[must_use]
    pub fn new(rect: Rect) -> Self {
        Self {
            rect,
            grid_step: 24.0,
            items: Vec::new(),
            z: 100.0,
        }
    }

    #[must_use]
    pub fn with_grid_step(mut self, grid_step: f32) -> Self {
        self.grid_step = grid_step.max(8.0);
        self
    }

    #[must_use]
    pub fn with_items(mut self, items: Vec<CanvasViewItem>) -> Self {
        self.items = items;
        self
    }

    #[must_use]
    pub fn with_z(mut self, z: f32) -> Self {
        self.z = z;
        self
    }

    #[must_use]
    pub fn default_parity(rect: Rect) -> Self {
        Self::new(rect).with_grid_step(24.0).with_items(vec![
            CanvasViewItem::new(16.0, 14.0, 76.0, 28.0, "Pin 1"),
            CanvasViewItem::new(118.0, 48.0, 76.0, 28.0, "Pin 2"),
        ])
    }
}

fn z_to_u16(z: f32) -> u16 {
    z.clamp(0.0, f32::from(u16::MAX)) as u16
}

#[must_use]
pub fn emit_canvas_view(node: u64, desc: &CanvasViewDesc, state: ControlState) -> WidgetOutput {
    emit_canvas_view_with_shaper(node, desc, state, |_, _, _| Vec::new())
}

#[must_use]
pub fn emit_canvas_view_with_shaper<F: FnMut(&str, Vec2, f32) -> Vec<GlyphQuad>>(
    node: u64,
    desc: &CanvasViewDesc,
    state: ControlState,
    mut shape: F,
) -> WidgetOutput {
    let base_z = z_to_u16(desc.z);
    let disabled = state.disabled;
    let hovered = !disabled && state.phase == PointerPhase::Hovered;
    let pressed = !disabled && state.phase == PointerPhase::Pressed;

    let canvas_bg = if disabled {
        Token::CONTROL_DISABLED_BG
    } else {
        Token::CANVAS_BACKDROP
    };
    let panel_border = if disabled {
        Token::CONTROL_DISABLED_BORDER
    } else if state.selected {
        Token::PRIMARY
    } else if hovered || pressed {
        Token::INPUT_BORDER_HOVER
    } else {
        Token::CARD_BORDER
    };
    let grid_color = if disabled {
        Token::CONTROL_DISABLED_BORDER
    } else {
        Token::GRID
    };
    let node_bg = if disabled {
        Token::CONTROL_DISABLED_BG
    } else if state.selected {
        Token::PRIMARY_SOFT
    } else if pressed {
        Token::PRESSED
    } else if hovered {
        Token::CONTROL_HOVER
    } else {
        Token::CANVAS_NODE
    };
    let node_border = if disabled {
        Token::CONTROL_DISABLED_BORDER
    } else if state.selected {
        Token::CANVAS_NODE_SELECTED
    } else {
        Token::CONTROL_STROKE
    };
    let pin_color = if disabled {
        Token::TEXT_DISABLED
    } else {
        Token::PRIMARY
    };
    let text_color = if disabled {
        Token::TEXT_DISABLED
    } else {
        Token::TEXT_PRIMARY
    };

    let step = desc.grid_step.max(8.0);
    let v_lines = (desc.rect.width() / step).floor().max(0.0) as usize;
    let h_lines = (desc.rect.height() / step).floor().max(0.0) as usize;

    let mut primitives = Vec::with_capacity(2 + v_lines + h_lines + desc.items.len() * 2);
    let mut payloads = Vec::new();

    primitives.push(outlined(
        desc.rect,
        PANEL_RADIUS,
        canvas_bg,
        panel_border,
        1.0,
        0.0,
        base_z,
    ));

    let grid_z = base_z.saturating_add(1);
    for col in 1..v_lines {
        let x = desc.rect.origin.x + col as f32 * step;
        let line_rect = Rect::new(
            x,
            desc.rect.origin.y + 1.0,
            GRID_LINE_THICKNESS,
            (desc.rect.height() - 2.0).max(0.0),
        );
        primitives.push(surface(line_rect, GRID_LINE_RADIUS, grid_color, grid_z));
    }
    for row in 1..h_lines {
        let y = desc.rect.origin.y + row as f32 * step;
        let line_rect = Rect::new(
            desc.rect.origin.x + 1.0,
            y,
            (desc.rect.width() - 2.0).max(0.0),
            GRID_LINE_THICKNESS,
        );
        primitives.push(surface(line_rect, GRID_LINE_RADIUS, grid_color, grid_z));
    }

    let node_z = base_z.saturating_add(2);
    let text_z = base_z.saturating_add(3);
    for item in &desc.items {
        let item_rect = Rect::new(
            desc.rect.origin.x + item.x,
            desc.rect.origin.y + item.y,
            item.width,
            item.height,
        );
        primitives.push(outlined(
            item_rect,
            NODE_RADIUS,
            node_bg,
            node_border,
            1.0,
            0.0,
            node_z,
        ));
        let pin_rect = Rect::new(
            item_rect.origin.x + 6.0,
            item_rect.origin.y + (item_rect.height() - PIN_DOT_SIZE) * 0.5,
            PIN_DOT_SIZE,
            PIN_DOT_SIZE,
        );
        primitives.push(surface(pin_rect, PIN_DOT_SIZE * 0.5, pin_color, text_z));

        let origin = Vec2::new(
            item_rect.origin.x + 16.0,
            item_rect.origin.y + (item_rect.height() - NODE_FONT_SIZE).max(0.0) * 0.5,
        );
        let quads = shape(&item.label, origin, NODE_FONT_SIZE);
        emit_glyphs(&quads, text_color, text_z, &mut primitives, &mut payloads);
    }

    let focus_visual = (state.focus_visible && !disabled)
        .then(|| crate::FocusVisualSpec::standard(desc.rect, PANEL_RADIUS));

    WidgetOutput {
        primitives,
        payloads,
        hit: (!disabled).then(|| {
            HitRegion::new(node, CONTROL_LAYER, u32::from(base_z), desc.rect).with_shape(
                Shape::Rounded {
                    radii: [PANEL_RADIUS; 4],
                    corner_n: 2.0,
                },
            )
        }),
        a11y: Some(A11yNode::new(Role::Group, "CanvasView", desc.rect).disabled(disabled)),
        focusable: !disabled,
        focus_visual,
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use unbound_math::Rect;

    use crate::canvas_view::{emit_canvas_view, CanvasViewDesc};
    use crate::{ControlState, PointerPhase};

    #[test]
    fn default_parity_places_two_pinned_nodes() {
        let desc = CanvasViewDesc::default_parity(Rect::new(0.0, 0.0, 220.0, 96.0));
        assert_eq!(desc.items.len(), 2);
        assert_eq!(desc.items[0].label, "Pin 1");
        assert_eq!(desc.items[1].label, "Pin 2");
        let output = emit_canvas_view(1, &desc, ControlState::default());
        assert!(output.primitives.len() > 6);
    }

    #[test]
    fn primitive_count_is_constant_across_24_states() {
        let desc = CanvasViewDesc::default_parity(Rect::new(0.0, 0.0, 220.0, 96.0));
        let mut counts = Vec::with_capacity(24);
        for phase in [
            PointerPhase::Idle,
            PointerPhase::Hovered,
            PointerPhase::Pressed,
        ] {
            for focused in [false, true] {
                for disabled in [false, true] {
                    for selected in [false, true] {
                        let state = ControlState {
                            phase,
                            focused,
                            focus_visible: focused,
                            disabled,
                            selected,
                        };
                        counts.push(emit_canvas_view(1, &desc, state).primitives.len());
                    }
                }
            }
        }
        assert_eq!(counts.len(), 24);
        assert!(counts.windows(2).all(|w| w[0] == w[1]), "{counts:?}");
    }
}
