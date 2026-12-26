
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
const CHILD_RADIUS: f32 = 4.0;
const CHILD_FONT_SIZE: f32 = 12.0;

#[derive(Clone, Debug, PartialEq)]
pub struct CanvasChild {
    pub left: f32,
    pub top: f32,
    pub width: f32,
    pub height: f32,
    pub label: String,
}

impl CanvasChild {
    #[must_use]
    pub fn new(
        left: f32,
        top: f32,
        width: f32,
        height: f32,
        label: impl Into<String>,
    ) -> Self {
        Self {
            left,
            top,
            width: width.max(0.0),
            height: height.max(0.0),
            label: label.into(),
        }
    }

    #[must_use]
    pub fn rect_in(&self, container: Rect) -> Rect {
        Rect::new(
            container.origin.x + self.left,
            container.origin.y + self.top,
            self.width.max(0.0),
            self.height.max(0.0),
        )
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct CanvasPanelDesc {
    pub rect: Rect,
    pub children: Vec<CanvasChild>,
    pub z: f32,
}

impl CanvasPanelDesc {
    #[must_use]
    pub fn new(rect: Rect) -> Self {
        Self {
            rect,
            children: Vec::new(),
            z: 100.0,
        }
    }

    #[must_use]
    pub fn with_children(mut self, children: Vec<CanvasChild>) -> Self {
        self.children = children;
        self
    }

    #[must_use]
    pub fn add_child(mut self, child: CanvasChild) -> Self {
        self.children.push(child);
        self
    }

    #[must_use]
    pub fn with_z(mut self, z: f32) -> Self {
        self.z = z;
        self
    }

    #[must_use]
    pub fn default_parity(rect: Rect) -> Self {
        Self::new(rect).with_children(vec![
            CanvasChild::new(8.0, 8.0, 68.0, 28.0, "TopLeft"),
            CanvasChild::new(80.0, 30.0, 68.0, 28.0, "Center"),
            CanvasChild::new(144.0, 52.0, 68.0, 28.0, "Bottom"),
        ])
    }
}

fn z_to_u16(z: f32) -> u16 {
    z.clamp(0.0, f32::from(u16::MAX)) as u16
}

#[must_use]
pub fn emit_canvas_panel(node: u64, desc: &CanvasPanelDesc, state: ControlState) -> WidgetOutput {
    emit_canvas_panel_with_shaper(node, desc, state, |_, _, _| Vec::new())
}

#[must_use]
pub fn emit_canvas_panel_with_shaper<F: FnMut(&str, Vec2, f32) -> Vec<GlyphQuad>>(
    node: u64,
    desc: &CanvasPanelDesc,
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
        Token::CARD_BG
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

    let child_bg = if disabled {
        Token::CONTROL_DISABLED_BG
    } else if state.selected {
        Token::PRIMARY_SOFT
    } else if pressed {
        Token::PRESSED
    } else if hovered {
        Token::CONTROL_HOVER
    } else {
        Token::CONTROL_FILL
    };
    let child_border = if disabled {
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

    let mut primitives = Vec::with_capacity(2 + desc.children.len());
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

    let child_z = base_z.saturating_add(1);
    let text_z = base_z.saturating_add(2);
    for child in &desc.children {
        let rect = child.rect_in(desc.rect);
        primitives.push(outlined(
            rect,
            CHILD_RADIUS,
            child_bg,
            child_border,
            1.0,
            0.0,
            child_z,
        ));
        let origin = Vec2::new(
            rect.origin.x + 6.0,
            rect.origin.y + (rect.height() - CHILD_FONT_SIZE).max(0.0) * 0.5,
        );
        let quads = shape(&child.label, origin, CHILD_FONT_SIZE);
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
        a11y: Some(A11yNode::new(Role::Group, "CanvasPanel", desc.rect).disabled(disabled)),
        focusable: !disabled,
        focus_visual,
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use unbound_math::Rect;

    use crate::canvas_panel::{emit_canvas_panel, CanvasPanelDesc};
    use crate::{ControlState, PointerPhase};

    #[test]
    fn children_offset_from_canvas_origin() {
        let desc = CanvasPanelDesc::default_parity(Rect::new(10.0, 20.0, 240.0, 100.0));
        assert_eq!(desc.children.len(), 3);
        let first = desc.children[0].rect_in(desc.rect);
        assert_eq!(first.origin.x, 18.0);
        assert_eq!(first.origin.y, 28.0);
        assert_eq!(first.width(), 68.0);
        assert_eq!(first.height(), 28.0);
    }

    #[test]
    fn primitive_count_is_constant_across_24_states() {
        let desc = CanvasPanelDesc::default_parity(Rect::new(0.0, 0.0, 240.0, 100.0));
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
                        counts.push(emit_canvas_panel(1, &desc, state).primitives.len());
                    }
                }
            }
        }
        assert_eq!(counts.len(), 24);
        assert!(counts.windows(2).all(|w| w[0] == w[1]), "{counts:?}");
    }
}
