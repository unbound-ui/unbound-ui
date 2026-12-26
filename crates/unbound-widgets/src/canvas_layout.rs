
use accesskit::Role;
use unbound_a11y::A11yNode;
use unbound_input::{HitRegion, Shape};
use unbound_math::{Rect, Vec2};
use unbound_text::GlyphQuad;
use unbound_theme::Token;

use crate::primitive::{glyphs as emit_glyphs, outlined};
use crate::switch::CONTROL_LAYER;
use crate::{ControlState, PointerPhase, WidgetOutput};

const PANEL_RADIUS: f32 = 8.0;
const ITEM_RADIUS: f32 = 4.0;
const ITEM_FONT_SIZE: f32 = 12.0;

#[derive(Clone, Debug, PartialEq)]
pub struct CanvasLayoutItem {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    pub label: String,
}

impl CanvasLayoutItem {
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

    #[must_use]
    pub fn resolved_rect(&self, container: Rect) -> Rect {
        Rect::new(
            container.origin.x + self.x,
            container.origin.y + self.y,
            self.width.max(0.0),
            self.height.max(0.0),
        )
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct CanvasLayoutDesc {
    pub rect: Rect,
    pub items: Vec<CanvasLayoutItem>,
    pub label: String,
    pub z: f32,
}

impl CanvasLayoutDesc {
    #[must_use]
    pub fn new(rect: Rect, items: Vec<CanvasLayoutItem>) -> Self {
        Self {
            rect,
            items,
            label: "CanvasLayout".to_owned(),
            z: 710.0,
        }
    }

    #[must_use]
    pub const fn with_z(mut self, z: f32) -> Self {
        self.z = z;
        self
    }

    #[must_use]
    pub fn default_parity(rect: Rect) -> Self {
        Self::new(
            rect,
            vec![
                CanvasLayoutItem::new(8.0, 8.0, 72.0, 28.0, "Node A"),
                CanvasLayoutItem::new(96.0, 44.0, 84.0, 28.0, "Node B"),
            ],
        )
    }
}

fn z_to_u16(z: f32) -> u16 {
    z.clamp(0.0, f32::from(u16::MAX)) as u16
}

#[must_use]
pub fn emit_canvas_layout(
    node: u64,
    desc: &CanvasLayoutDesc,
    state: ControlState,
) -> WidgetOutput {
    emit_canvas_layout_with_shaper(node, desc, state, |_, _, _| Vec::new())
}

#[must_use]
pub fn emit_canvas_layout_with_shaper<F: FnMut(&str, Vec2, f32) -> Vec<GlyphQuad>>(
    node: u64,
    desc: &CanvasLayoutDesc,
    state: ControlState,
    mut shape: F,
) -> WidgetOutput {
    let base_z = z_to_u16(desc.z);
    let disabled = state.disabled;
    let hovered = !disabled && state.phase == PointerPhase::Hovered;
    let pressed = !disabled && state.phase == PointerPhase::Pressed;

    let panel_bg = if disabled {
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
    let item_bg = if disabled {
        Token::CONTROL_DISABLED_BG
    } else if state.selected {
        Token::PRIMARY_SOFT
    } else if pressed {
        Token::PRESSED
    } else if hovered {
        Token::CONTROL_HOVER
    } else {
        Token::CARD_BG
    };
    let item_border = if disabled {
        Token::CONTROL_DISABLED_BORDER
    } else if state.selected {
        Token::PRIMARY
    } else {
        Token::CONTROL_STROKE
    };
    let text_color = if disabled {
        Token::TEXT_DISABLED
    } else {
        Token::TEXT_PRIMARY
    };

    let mut primitives = Vec::with_capacity(2 + desc.items.len());
    let mut payloads = Vec::new();

    primitives.push(outlined(
        desc.rect,
        PANEL_RADIUS,
        panel_bg,
        panel_border,
        1.0,
        0.0,
        base_z,
    ));

    let item_z = base_z.saturating_add(1);
    let text_z = base_z.saturating_add(2);
    for item in &desc.items {
        let rect = item.resolved_rect(desc.rect);
        primitives.push(outlined(
            rect,
            ITEM_RADIUS,
            item_bg,
            item_border,
            1.0,
            0.0,
            item_z,
        ));
        let origin = Vec2::new(
            rect.origin.x + 8.0,
            rect.origin.y + (rect.height() - ITEM_FONT_SIZE).max(0.0) * 0.5,
        );
        let quads = shape(&item.label, origin, ITEM_FONT_SIZE);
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
        a11y: Some(A11yNode::new(Role::Group, desc.label.clone(), desc.rect).disabled(disabled)),
        focusable: !disabled,
        focus_visual,
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use unbound_math::Rect;

    use crate::canvas_layout::{emit_canvas_layout, CanvasLayoutDesc};
    use crate::{ControlState, PointerPhase};

    #[test]
    fn default_parity_positions_two_freeform_nodes() {
        let container = Rect::new(10.0, 20.0, 200.0, 88.0);
        let desc = CanvasLayoutDesc::default_parity(container);
        assert_eq!(desc.items.len(), 2);
        let a = desc.items[0].resolved_rect(container);
        let b = desc.items[1].resolved_rect(container);
        assert_eq!(a, Rect::new(18.0, 28.0, 72.0, 28.0));
        assert_eq!(b, Rect::new(106.0, 64.0, 84.0, 28.0));
    }

    #[test]
    fn primitive_count_is_constant_across_24_states() {
        let desc = CanvasLayoutDesc::default_parity(Rect::new(0.0, 0.0, 200.0, 88.0));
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
                        counts.push(emit_canvas_layout(1, &desc, state).primitives.len());
                    }
                }
            }
        }
        assert_eq!(counts.len(), 24);
        assert!(counts.windows(2).all(|w| w[0] == w[1]), "{counts:?}");
    }
}
