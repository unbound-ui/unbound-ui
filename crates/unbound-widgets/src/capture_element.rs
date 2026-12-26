
use std::f32::consts::TAU;

use accesskit::Role;
use unbound_a11y::A11yNode;
use unbound_input::{HitRegion, Shape};
use unbound_math::{Rect, Vec2};
use unbound_text::GlyphQuad;
use unbound_theme::Token;

use crate::primitive::{arc_stroke, glyphs as emit_glyphs, outlined, surface};
use crate::switch::CONTROL_LAYER;
use crate::{ControlState, PointerPhase, WidgetOutput};

const PANEL_RADIUS: f32 = 8.0;
const INNER_RADIUS: f32 = 4.0;
const PANEL_PADDING: f32 = 8.0;
const LABEL_FONT_SIZE: f32 = 12.0;

#[derive(Clone, Debug, PartialEq)]
pub struct CaptureElementDesc {
    pub rect: Rect,
    pub device_label: String,
    pub z: f32,
}

impl CaptureElementDesc {
    #[must_use]
    pub fn new(rect: Rect, device_label: impl Into<String>) -> Self {
        Self {
            rect,
            device_label: device_label.into(),
            z: 100.0,
        }
    }

    #[must_use]
    pub fn with_z(mut self, z: f32) -> Self {
        self.z = z;
        self
    }

    #[must_use]
    pub fn default_parity(rect: Rect) -> Self {
        Self::new(rect, "Camera Preview")
    }
}

fn z_to_u16(z: f32) -> u16 {
    z.clamp(0.0, f32::from(u16::MAX)) as u16
}

#[must_use]
pub fn emit_capture_element(
    node: u64,
    desc: &CaptureElementDesc,
    state: ControlState,
) -> WidgetOutput {
    emit_capture_element_with_shaper(node, desc, state, |_, _, _| Vec::new())
}

#[must_use]
pub fn emit_capture_element_with_shaper<F: FnMut(&str, Vec2, f32) -> Vec<GlyphQuad>>(
    node: u64,
    desc: &CaptureElementDesc,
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
    let viewfinder_bg = if disabled {
        Token::CONTROL_DISABLED_BG
    } else {
        Token::SURFACE_SUNKEN
    };
    let lens_color = if disabled {
        Token::TEXT_DISABLED
    } else if state.selected || pressed {
        Token::PRIMARY
    } else {
        Token::OUTLINE_STRONG
    };
    let rec_color = if disabled {
        Token::CONTROL_DISABLED_THUMB
    } else {
        Token::ERROR
    };
    let text_color = if disabled {
        Token::TEXT_DISABLED
    } else {
        Token::TEXT_SECONDARY
    };

    let mut primitives = Vec::with_capacity(6);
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

    let vp_rect = Rect::new(
        desc.rect.origin.x + PANEL_PADDING,
        desc.rect.origin.y + PANEL_PADDING,
        (desc.rect.width() - PANEL_PADDING * 2.0).max(0.0),
        (desc.rect.height() - PANEL_PADDING * 2.0).max(0.0),
    );
    let layer_z = base_z.saturating_add(1);
    let glyph_z = base_z.saturating_add(2);

    primitives.push(surface(vp_rect, INNER_RADIUS, viewfinder_bg, layer_z));

    let cx = vp_rect.origin.x + vp_rect.width() * 0.5;
    let cy = vp_rect.origin.y + vp_rect.height() * 0.5;
    let outer_r = (vp_rect.width().min(vp_rect.height()) * 0.24).max(8.0);
    arc_stroke(
        [cx, cy],
        outer_r,
        0.0,
        TAU,
        1.75,
        lens_color,
        1.0,
        glyph_z,
        &mut primitives,
        &mut payloads,
    );
    arc_stroke(
        [cx, cy],
        (outer_r * 0.45).max(4.0),
        0.0,
        TAU,
        1.5,
        lens_color,
        1.0,
        glyph_z,
        &mut primitives,
        &mut payloads,
    );

    let indicator_rect = Rect::new(
        (vp_rect.origin.x + vp_rect.width() - 16.0).max(vp_rect.origin.x),
        vp_rect.origin.y + 8.0,
        8.0,
        8.0,
    );
    primitives.push(surface(indicator_rect, INNER_RADIUS, rec_color, glyph_z));

    let label_origin = Vec2::new(vp_rect.origin.x + 8.0, vp_rect.origin.y + 6.0);
    let quads = shape(&desc.device_label, label_origin, LABEL_FONT_SIZE);
    emit_glyphs(&quads, text_color, glyph_z, &mut primitives, &mut payloads);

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
        a11y: Some(
            A11yNode::new(Role::Group, desc.device_label.clone(), desc.rect).disabled(disabled),
        ),
        focusable: !disabled,
        focus_visual,
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use unbound_math::Rect;

    use crate::capture_element::{emit_capture_element, CaptureElementDesc};
    use crate::{ControlState, PointerPhase};

    #[test]
    fn default_parity_sets_device_label() {
        let desc = CaptureElementDesc::default_parity(Rect::new(0.0, 0.0, 240.0, 140.0));
        assert_eq!(desc.device_label, "Camera Preview");
    }

    #[test]
    fn primitive_count_is_constant_across_24_states() {
        let desc = CaptureElementDesc::default_parity(Rect::new(0.0, 0.0, 240.0, 140.0));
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
                        counts.push(emit_capture_element(1, &desc, state).primitives.len());
                    }
                }
            }
        }
        assert_eq!(counts.len(), 24);
        assert!(counts.windows(2).all(|w| w[0] == w[1]), "{counts:?}");
    }
}
