
use accesskit::Role;
use unbound_a11y::A11yNode;
use unbound_input::{CursorKind, HitRegion, Shape};
use unbound_math::{Rect, Vec2};
use unbound_text::GlyphQuad;
use unbound_theme::Token;

use crate::primitive::{glyphs as emit_glyphs, outlined, surface};
use crate::switch::CONTROL_LAYER;
use crate::{ControlState, PointerPhase, WidgetOutput};

const CARD_RADIUS: f32 = 8.0;
const INNER_RADIUS: f32 = 4.0;
const CARD_PADDING: f32 = 8.0;
const FACE_FONT_SIZE: f32 = 13.0;

#[derive(Clone, Debug, PartialEq)]
pub struct FlipSideDesc {
    pub rect: Rect,
    pub front_label: String,
    pub back_label: String,
    pub is_flipped: bool,
    pub label: String,
    pub z: f32,
}

impl FlipSideDesc {
    #[must_use]
    pub fn new(rect: Rect, front_label: impl Into<String>, back_label: impl Into<String>) -> Self {
        Self {
            rect,
            front_label: front_label.into(),
            back_label: back_label.into(),
            is_flipped: false,
            label: "FlipSide".to_owned(),
            z: 710.0,
        }
    }

    #[must_use]
    pub const fn with_flipped(mut self, is_flipped: bool) -> Self {
        self.is_flipped = is_flipped;
        self
    }

    #[must_use]
    pub const fn with_z(mut self, z: f32) -> Self {
        self.z = z;
        self
    }

    #[must_use]
    pub fn active_face_label(&self) -> &str {
        if self.is_flipped {
            &self.back_label
        } else {
            &self.front_label
        }
    }

    #[must_use]
    pub fn default_parity(rect: Rect) -> Self {
        Self::new(rect, "Front Face", "Back Face").with_flipped(false)
    }
}

fn z_to_u16(z: f32) -> u16 {
    z.clamp(0.0, f32::from(u16::MAX)) as u16
}

#[must_use]
pub fn emit_flip_side(node: u64, desc: &FlipSideDesc, state: ControlState) -> WidgetOutput {
    emit_flip_side_with_shaper(node, desc, state, |_, _, _| Vec::new())
}

#[must_use]
pub fn emit_flip_side_with_shaper<F: FnMut(&str, Vec2, f32) -> Vec<GlyphQuad>>(
    node: u64,
    desc: &FlipSideDesc,
    state: ControlState,
    mut shape: F,
) -> WidgetOutput {
    let base_z = z_to_u16(desc.z);
    let disabled = state.disabled;
    let hovered = !disabled && state.phase == PointerPhase::Hovered;
    let pressed = !disabled && state.phase == PointerPhase::Pressed;
    let flipped = desc.is_flipped || state.selected;

    let outer_bg = if disabled {
        Token::CONTROL_DISABLED_BG
    } else {
        Token::CARD_BG
    };
    let outer_border = if disabled {
        Token::CONTROL_DISABLED_BORDER
    } else if flipped {
        Token::PRIMARY
    } else if hovered || pressed {
        Token::INPUT_BORDER_HOVER
    } else {
        Token::CARD_BORDER
    };
    let face_bg = if disabled {
        Token::CONTROL_DISABLED_BG
    } else if flipped {
        Token::PRIMARY_SOFT
    } else if pressed {
        Token::PRESSED
    } else if hovered {
        Token::CONTROL_HOVER
    } else {
        Token::SURFACE_RAISED
    };
    let indicator_bg = if disabled {
        Token::CONTROL_DISABLED_THUMB
    } else if flipped {
        Token::PRIMARY
    } else {
        Token::OUTLINE_STRONG
    };
    let text_color = if disabled {
        Token::TEXT_DISABLED
    } else {
        Token::TEXT_PRIMARY
    };

    let mut primitives = Vec::with_capacity(4);
    let mut payloads = Vec::new();

    primitives.push(outlined(
        desc.rect,
        CARD_RADIUS,
        outer_bg,
        outer_border,
        1.0,
        0.0,
        base_z,
    ));

    let face_rect = Rect::new(
        desc.rect.origin.x + CARD_PADDING,
        desc.rect.origin.y + CARD_PADDING,
        (desc.rect.width() - CARD_PADDING * 2.0).max(0.0),
        (desc.rect.height() - CARD_PADDING * 2.0).max(0.0),
    );
    let layer_z = base_z.saturating_add(1);
    let glyph_z = base_z.saturating_add(2);

    primitives.push(surface(face_rect, INNER_RADIUS, face_bg, layer_z));

    let badge_rect = Rect::new(
        (face_rect.origin.x + face_rect.width() - 22.0).max(face_rect.origin.x),
        face_rect.origin.y + 6.0,
        16.0,
        6.0,
    );
    primitives.push(surface(badge_rect, INNER_RADIUS, indicator_bg, glyph_z));

    let active_text = if flipped {
        &desc.back_label
    } else {
        &desc.front_label
    };
    let origin = Vec2::new(
        face_rect.origin.x + 10.0,
        face_rect.origin.y + (face_rect.height() - FACE_FONT_SIZE).max(0.0) * 0.5,
    );
    let quads = shape(active_text, origin, FACE_FONT_SIZE);
    emit_glyphs(&quads, text_color, glyph_z, &mut primitives, &mut payloads);

    let focus_visual = (state.focus_visible && !disabled)
        .then(|| crate::FocusVisualSpec::standard(desc.rect, CARD_RADIUS));

    WidgetOutput {
        primitives,
        payloads,
        hit: (!disabled).then(|| {
            HitRegion::new(node, CONTROL_LAYER, u32::from(base_z), desc.rect)
                .with_shape(Shape::Rounded {
                    radii: [CARD_RADIUS; 4],
                    corner_n: 2.0,
                })
                .with_cursor(CursorKind::Pointer)
        }),
        a11y: Some(
            A11yNode::new(
                Role::Button,
                if desc.label.trim().is_empty() {
                    "Flip card".to_owned()
                } else {
                    desc.label.clone()
                },
                desc.rect,
            )
            .clickable()
            .disabled(disabled),
        ),
        focusable: !disabled,
        focus_visual,
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use unbound_math::Rect;

    use crate::flip_side::{emit_flip_side, FlipSideDesc};
    use crate::{ControlState, PointerPhase};

    #[test]
    fn default_parity_toggles_front_and_back_faces() {
        let desc = FlipSideDesc::default_parity(Rect::new(0.0, 0.0, 180.0, 84.0));
        assert_eq!(desc.active_face_label(), "Front Face");
        let flipped = desc.with_flipped(true);
        assert_eq!(flipped.active_face_label(), "Back Face");
    }

    #[test]
    fn primitive_count_is_constant_across_24_states() {
        let desc = FlipSideDesc::default_parity(Rect::new(0.0, 0.0, 180.0, 84.0));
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
                        counts.push(emit_flip_side(1, &desc, state).primitives.len());
                    }
                }
            }
        }
        assert_eq!(counts.len(), 24);
        assert!(counts.windows(2).all(|w| w[0] == w[1]), "{counts:?}");

        let flipped = desc.with_flipped(true);
        let out = emit_flip_side(1, &flipped, ControlState::default());
        assert_eq!(out.primitives.len(), counts[0]);
    }
}
