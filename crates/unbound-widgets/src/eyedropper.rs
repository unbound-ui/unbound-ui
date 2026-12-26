
use std::f32::consts::TAU;

use accesskit::Role;
use unbound_a11y::A11yNode;
use unbound_input::{CursorKind, HitRegion, Shape};
use unbound_math::{Rect, Vec2};
use unbound_text::GlyphQuad;
use unbound_theme::Token;

use crate::primitive::{arc_stroke, curve_stroke, glyphs as emit_glyphs, outlined, surface};
use crate::switch::CONTROL_LAYER;
use crate::{ControlState, PointerPhase, WidgetOutput};

const PANEL_RADIUS: f32 = 8.0;
const INNER_RADIUS: f32 = 4.0;
const PANEL_PADDING: f32 = 8.0;
const HEX_BAR_HEIGHT: f32 = 22.0;
const HEX_FONT_SIZE: f32 = 11.0;

#[derive(Clone, Debug, PartialEq)]
pub struct EyedropperDesc {
    pub rect: Rect,
    pub sampled_hex: String,
    pub label: String,
    pub z: f32,
}

impl EyedropperDesc {
    #[must_use]
    pub fn new(rect: Rect, sampled_hex: impl Into<String>) -> Self {
        Self {
            rect,
            sampled_hex: sampled_hex.into(),
            label: "Eyedropper".to_owned(),
            z: 710.0,
        }
    }

    #[must_use]
    pub const fn with_z(mut self, z: f32) -> Self {
        self.z = z;
        self
    }

    #[must_use]
    pub fn reticle_center(&self) -> Vec2 {
        let lens_h = (self.rect.height() - PANEL_PADDING * 2.0 - HEX_BAR_HEIGHT - 4.0).max(0.0);
        Vec2::new(
            self.rect.origin.x + self.rect.width() * 0.5,
            self.rect.origin.y + PANEL_PADDING + lens_h * 0.5,
        )
    }

    #[must_use]
    pub fn default_parity(rect: Rect) -> Self {
        Self::new(rect, "#0078D4")
    }
}

fn z_to_u16(z: f32) -> u16 {
    z.clamp(0.0, f32::from(u16::MAX)) as u16
}

#[must_use]
pub fn emit_eyedropper(node: u64, desc: &EyedropperDesc, state: ControlState) -> WidgetOutput {
    emit_eyedropper_with_shaper(node, desc, state, |_, _, _| Vec::new())
}

#[must_use]
pub fn emit_eyedropper_with_shaper<F: FnMut(&str, Vec2, f32) -> Vec<GlyphQuad>>(
    node: u64,
    desc: &EyedropperDesc,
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
    let lens_bg = if disabled {
        Token::CONTROL_DISABLED_BG
    } else {
        Token::SURFACE_SUNKEN
    };
    let ring_color = if disabled {
        Token::CONTROL_DISABLED_THUMB
    } else if pressed {
        Token::PRIMARY_PRESSED
    } else {
        Token::PRIMARY
    };
    let reticle_color = if disabled {
        Token::TEXT_DISABLED
    } else {
        Token::TEXT_PRIMARY
    };
    let bar_bg = if disabled {
        Token::CONTROL_DISABLED_BG
    } else {
        Token::CONTROL_FILL
    };
    let text_color = if disabled {
        Token::TEXT_DISABLED
    } else {
        Token::TEXT_PRIMARY
    };

    let mut primitives = Vec::with_capacity(8);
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

    let inner_x = desc.rect.origin.x + PANEL_PADDING;
    let inner_w = (desc.rect.width() - PANEL_PADDING * 2.0).max(0.0);
    let lens_h = (desc.rect.height() - PANEL_PADDING * 2.0 - HEX_BAR_HEIGHT - 4.0).max(0.0);
    let lens_rect = Rect::new(inner_x, desc.rect.origin.y + PANEL_PADDING, inner_w, lens_h);
    let layer_z = base_z.saturating_add(1);
    let glyph_z = base_z.saturating_add(2);

    primitives.push(surface(lens_rect, INNER_RADIUS, lens_bg, layer_z));

    let center = desc.reticle_center();
    let ring_r = (inner_w.min(lens_h) * 0.34).max(8.0);
    arc_stroke(
        [center.x, center.y],
        ring_r,
        0.0,
        TAU,
        3.0,
        ring_color,
        1.0,
        glyph_z,
        &mut primitives,
        &mut payloads,
    );
    let arm = (ring_r * 0.45).max(4.0);
    curve_stroke(
        [center.x - arm, center.y],
        [center.x + arm, center.y],
        1.25,
        reticle_color,
        glyph_z,
        &mut primitives,
        &mut payloads,
    );
    curve_stroke(
        [center.x, center.y - arm],
        [center.x, center.y + arm],
        1.25,
        reticle_color,
        glyph_z,
        &mut primitives,
        &mut payloads,
    );

    let bar_y = desc.rect.origin.y + desc.rect.height() - PANEL_PADDING - HEX_BAR_HEIGHT;
    let bar_rect = Rect::new(inner_x, bar_y, inner_w, HEX_BAR_HEIGHT);
    primitives.push(outlined(
        bar_rect,
        INNER_RADIUS,
        bar_bg,
        panel_border,
        1.0,
        0.0,
        layer_z,
    ));

    let text_origin = Vec2::new(
        bar_rect.origin.x + 8.0,
        bar_rect.origin.y + (HEX_BAR_HEIGHT - HEX_FONT_SIZE).max(0.0) * 0.5,
    );
    let quads = shape(&desc.sampled_hex, text_origin, HEX_FONT_SIZE);
    emit_glyphs(&quads, text_color, glyph_z, &mut primitives, &mut payloads);

    let focus_visual = (state.focus_visible && !disabled)
        .then(|| crate::FocusVisualSpec::standard(desc.rect, PANEL_RADIUS));

    WidgetOutput {
        primitives,
        payloads,
        hit: (!disabled).then(|| {
            HitRegion::new(node, CONTROL_LAYER, u32::from(base_z), desc.rect)
                .with_shape(Shape::Rounded {
                    radii: [PANEL_RADIUS; 4],
                    corner_n: 2.0,
                })
                .with_cursor(CursorKind::Crosshair)
        }),
        a11y: Some(
            A11yNode::new(
                Role::Button,
                if desc.label.trim().is_empty() {
                    "Eyedropper".to_owned()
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

    use crate::eyedropper::{emit_eyedropper, EyedropperDesc};
    use crate::{ControlState, PointerPhase};

    #[test]
    fn default_parity_sets_hex_and_reticle_center() {
        let desc = EyedropperDesc::default_parity(Rect::new(0.0, 0.0, 120.0, 120.0));
        assert_eq!(desc.sampled_hex, "#0078D4");
        let center = desc.reticle_center();
        assert_eq!(center.x, 60.0);
        assert!(center.y > 0.0 && center.y < 100.0);
    }

    #[test]
    fn primitive_count_is_constant_across_24_states() {
        let desc = EyedropperDesc::default_parity(Rect::new(0.0, 0.0, 120.0, 120.0));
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
                        counts.push(emit_eyedropper(1, &desc, state).primitives.len());
                    }
                }
            }
        }
        assert_eq!(counts.len(), 24);
        assert!(counts.windows(2).all(|w| w[0] == w[1]), "{counts:?}");
    }
}
