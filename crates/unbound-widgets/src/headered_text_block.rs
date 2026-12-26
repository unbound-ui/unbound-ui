
use accesskit::Role;
use unbound_a11y::A11yNode;
use unbound_input::{HitRegion, Shape};
use unbound_math::{Rect, Vec2};
use unbound_text::GlyphQuad;
use unbound_theme::Token;

use crate::primitive::{glyphs as emit_glyphs, outlined};
use crate::switch::CONTROL_LAYER;
use crate::{ControlState, PointerPhase, WidgetOutput};

const CARD_RADIUS: f32 = 4.0;
const PADDING_X: f32 = 10.0;
const PADDING_Y: f32 = 6.0;
const HEADER_FONT_SIZE: f32 = 11.0;
const BODY_FONT_SIZE: f32 = 14.0;

#[derive(Clone, Debug, PartialEq)]
pub struct HeaderedTextBlockDesc {
    pub rect: Rect,
    pub header: String,
    pub text: String,
    pub label: String,
    pub z: f32,
}

impl HeaderedTextBlockDesc {
    #[must_use]
    pub fn new(rect: Rect, header: impl Into<String>, text: impl Into<String>) -> Self {
        Self {
            rect,
            header: header.into(),
            text: text.into(),
            label: "HeaderedTextBlock".to_owned(),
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
        Self::new(rect, "Author", "Unbound Team")
    }
}

fn z_to_u16(z: f32) -> u16 {
    z.clamp(0.0, f32::from(u16::MAX)) as u16
}

#[must_use]
pub fn emit_headered_text_block(
    node: u64,
    desc: &HeaderedTextBlockDesc,
    state: ControlState,
) -> WidgetOutput {
    emit_headered_text_block_with_shaper(node, desc, state, |_, _, _| Vec::new())
}

#[must_use]
pub fn emit_headered_text_block_with_shaper<F: FnMut(&str, Vec2, f32) -> Vec<GlyphQuad>>(
    node: u64,
    desc: &HeaderedTextBlockDesc,
    state: ControlState,
    mut shape: F,
) -> WidgetOutput {
    let base_z = z_to_u16(desc.z);
    let disabled = state.disabled;
    let hovered = !disabled && state.phase == PointerPhase::Hovered;
    let pressed = !disabled && state.phase == PointerPhase::Pressed;

    let bg = if disabled {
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
    let border = if disabled {
        Token::CONTROL_DISABLED_BORDER
    } else if state.selected {
        Token::PRIMARY
    } else if hovered || pressed {
        Token::INPUT_BORDER_HOVER
    } else {
        Token::CARD_BORDER
    };
    let header_color = if disabled {
        Token::TEXT_DISABLED
    } else {
        Token::TEXT_SECONDARY
    };
    let body_color = if disabled {
        Token::TEXT_DISABLED
    } else {
        Token::TEXT_PRIMARY
    };

    let mut primitives = Vec::with_capacity(2);
    let mut payloads = Vec::new();

    primitives.push(outlined(
        desc.rect,
        CARD_RADIUS,
        bg,
        border,
        1.0,
        0.0,
        base_z,
    ));

    let text_z = base_z.saturating_add(1);
    let header_origin = Vec2::new(desc.rect.origin.x + PADDING_X, desc.rect.origin.y + PADDING_Y);
    let header_quads = shape(&desc.header, header_origin, HEADER_FONT_SIZE);
    emit_glyphs(
        &header_quads,
        header_color,
        text_z,
        &mut primitives,
        &mut payloads,
    );

    let body_origin = Vec2::new(
        desc.rect.origin.x + PADDING_X,
        desc.rect.origin.y + PADDING_Y + HEADER_FONT_SIZE + 6.0,
    );
    let body_quads = shape(&desc.text, body_origin, BODY_FONT_SIZE);
    emit_glyphs(
        &body_quads,
        body_color,
        text_z,
        &mut primitives,
        &mut payloads,
    );

    let focus_visual = (state.focus_visible && !disabled)
        .then(|| crate::FocusVisualSpec::standard(desc.rect, CARD_RADIUS));

    WidgetOutput {
        primitives,
        payloads,
        hit: (!disabled).then(|| {
            HitRegion::new(node, CONTROL_LAYER, u32::from(base_z), desc.rect).with_shape(
                Shape::Rounded {
                    radii: [CARD_RADIUS; 4],
                    corner_n: 2.0,
                },
            )
        }),
        a11y: Some(A11yNode::new(Role::Group, desc.header.clone(), desc.rect).disabled(disabled)),
        focusable: !disabled,
        focus_visual,
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use unbound_math::Rect;

    use crate::headered_text_block::{emit_headered_text_block, HeaderedTextBlockDesc};
    use crate::{ControlState, PointerPhase};

    #[test]
    fn default_parity_sets_author_and_team() {
        let desc = HeaderedTextBlockDesc::default_parity(Rect::new(0.0, 0.0, 200.0, 52.0));
        assert_eq!(desc.header, "Author");
        assert_eq!(desc.text, "Unbound Team");
    }

    #[test]
    fn primitive_count_is_constant_across_24_states() {
        let desc = HeaderedTextBlockDesc::default_parity(Rect::new(0.0, 0.0, 200.0, 52.0));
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
                        counts.push(emit_headered_text_block(1, &desc, state).primitives.len());
                    }
                }
            }
        }
        assert_eq!(counts.len(), 24);
        assert!(counts.windows(2).all(|w| w[0] == w[1]), "{counts:?}");
    }
}
