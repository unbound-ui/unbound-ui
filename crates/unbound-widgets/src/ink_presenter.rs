
use accesskit::Role;
use unbound_a11y::A11yNode;
use unbound_input::{CursorKind, HitRegion, Shape};
use unbound_math::Rect;
use unbound_theme::Token;

use crate::primitive::{curve_stroke, outlined, surface};
use crate::switch::CONTROL_LAYER;
use crate::{ControlState, PointerPhase, WidgetOutput};

const LAYER_RADIUS: f32 = 4.0;
const DEFAULT_STROKE_WIDTH: f32 = 2.0;

#[derive(Clone, Debug, PartialEq)]
pub struct InkPresenterDesc {
    pub rect: Rect,
    pub stroke_width: f32,
    pub z: f32,
}

impl InkPresenterDesc {
    #[must_use]
    pub fn new(rect: Rect) -> Self {
        Self {
            rect,
            stroke_width: DEFAULT_STROKE_WIDTH,
            z: 100.0,
        }
    }

    #[must_use]
    pub fn with_stroke_width(mut self, stroke_width: f32) -> Self {
        self.stroke_width = stroke_width.clamp(1.0, 8.0);
        self
    }

    #[must_use]
    pub fn with_z(mut self, z: f32) -> Self {
        self.z = z;
        self
    }

    #[must_use]
    pub fn default_parity(rect: Rect) -> Self {
        Self::new(rect).with_stroke_width(DEFAULT_STROKE_WIDTH)
    }
}

fn z_to_u16(z: f32) -> u16 {
    z.clamp(0.0, f32::from(u16::MAX)) as u16
}

#[must_use]
pub fn emit_ink_presenter(
    node: u64,
    desc: &InkPresenterDesc,
    state: ControlState,
) -> WidgetOutput {
    let base_z = z_to_u16(desc.z);
    let disabled = state.disabled;
    let hovered = !disabled && state.phase == PointerPhase::Hovered;
    let pressed = !disabled && state.phase == PointerPhase::Pressed;

    let bg = if disabled {
        Token::CONTROL_DISABLED_BG
    } else {
        Token::SURFACE_RAISED
    };
    let border = if disabled {
        Token::CONTROL_DISABLED_BORDER
    } else if state.selected {
        Token::PRIMARY
    } else if hovered || pressed {
        Token::INPUT_BORDER_HOVER
    } else {
        Token::CARD_BORDER
    };
    let stroke_color = if disabled {
        Token::TEXT_DISABLED
    } else if pressed {
        Token::PRIMARY_PRESSED
    } else if hovered {
        Token::PRIMARY_HOVER
    } else {
        Token::PRIMARY
    };
    let tip_color = if disabled {
        Token::CONTROL_DISABLED_THUMB
    } else {
        Token::ACCENT
    };

    let mut primitives = Vec::with_capacity(6);
    let mut payloads = Vec::new();

    primitives.push(outlined(
        desc.rect,
        LAYER_RADIUS,
        bg,
        border,
        1.0,
        0.0,
        base_z,
    ));

    let stroke_z = base_z.saturating_add(1);
    let tip_z = base_z.saturating_add(2);
    let thickness = desc.stroke_width.clamp(1.0, 8.0);

    let p0 = [
        desc.rect.origin.x + desc.rect.width() * 0.14,
        desc.rect.origin.y + desc.rect.height() * 0.68,
    ];
    let p1 = [
        desc.rect.origin.x + desc.rect.width() * 0.38,
        desc.rect.origin.y + desc.rect.height() * 0.28,
    ];
    let p2 = [
        desc.rect.origin.x + desc.rect.width() * 0.64,
        desc.rect.origin.y + desc.rect.height() * 0.66,
    ];
    let p3 = [
        desc.rect.origin.x + desc.rect.width() * 0.86,
        desc.rect.origin.y + desc.rect.height() * 0.34,
    ];

    curve_stroke(
        p0,
        p1,
        thickness,
        stroke_color,
        stroke_z,
        &mut primitives,
        &mut payloads,
    );
    curve_stroke(
        p1,
        p2,
        thickness,
        stroke_color,
        stroke_z,
        &mut primitives,
        &mut payloads,
    );
    curve_stroke(
        p2,
        p3,
        thickness,
        stroke_color,
        stroke_z,
        &mut primitives,
        &mut payloads,
    );

    primitives.push(surface(
        Rect::new(p3[0] - 3.0, p3[1] - 3.0, 6.0, 6.0),
        LAYER_RADIUS,
        tip_color,
        tip_z,
    ));

    let focus_visual = (state.focus_visible && !disabled)
        .then(|| crate::FocusVisualSpec::standard(desc.rect, LAYER_RADIUS));

    WidgetOutput {
        primitives,
        payloads,
        hit: (!disabled).then(|| {
            HitRegion::new(node, CONTROL_LAYER, u32::from(base_z), desc.rect)
                .with_shape(Shape::Rounded {
                    radii: [LAYER_RADIUS; 4],
                    corner_n: 2.0,
                })
                .with_cursor(CursorKind::Crosshair)
        }),
        a11y: Some(A11yNode::new(Role::Canvas, "InkPresenter", desc.rect).disabled(disabled)),
        focusable: !disabled,
        focus_visual,
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use unbound_math::Rect;

    use crate::ink_presenter::{emit_ink_presenter, InkPresenterDesc};
    use crate::{ControlState, PointerPhase};

    #[test]
    fn default_parity_emits_three_ink_segments() {
        let desc = InkPresenterDesc::default_parity(Rect::new(0.0, 0.0, 220.0, 100.0));
        let output = emit_ink_presenter(1, &desc, ControlState::default());
        assert_eq!(output.primitives.len(), 5);
        assert_eq!(output.payloads.len(), 3);
    }

    #[test]
    fn primitive_count_is_constant_across_24_states() {
        let desc = InkPresenterDesc::default_parity(Rect::new(0.0, 0.0, 220.0, 100.0));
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
                        counts.push(emit_ink_presenter(1, &desc, state).primitives.len());
                    }
                }
            }
        }
        assert_eq!(counts.len(), 24);
        assert!(counts.windows(2).all(|w| w[0] == w[1]), "{counts:?}");
    }
}
