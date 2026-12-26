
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
const PANEL_PADDING: f32 = 6.0;
const LABEL_FONT_SIZE: f32 = 11.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RadialGradientStop {
    pub offset: f32,
    pub token: Token,
}

impl RadialGradientStop {
    #[must_use]
    pub fn new(offset: f32, token: Token) -> Self {
        Self {
            offset: offset.clamp(0.0, 1.0),
            token,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct RadialGradientBrushDesc {
    pub rect: Rect,
    pub center_x: f32,
    pub center_y: f32,
    pub stops: Vec<RadialGradientStop>,
    pub label: String,
    pub z: f32,
}

impl RadialGradientBrushDesc {
    #[must_use]
    pub fn new(rect: Rect, stops: Vec<RadialGradientStop>) -> Self {
        Self {
            rect,
            center_x: 0.5,
            center_y: 0.5,
            stops,
            label: "RadialGradient".to_owned(),
            z: 710.0,
        }
    }

    #[must_use]
    pub fn with_center(mut self, center_x: f32, center_y: f32) -> Self {
        self.center_x = center_x.clamp(0.0, 1.0);
        self.center_y = center_y.clamp(0.0, 1.0);
        self
    }

    #[must_use]
    pub const fn with_z(mut self, z: f32) -> Self {
        self.z = z;
        self
    }

    #[must_use]
    pub fn resolved_center(&self) -> Vec2 {
        let inner_x = self.rect.origin.x + PANEL_PADDING;
        let inner_y = self.rect.origin.y + PANEL_PADDING;
        let inner_w = (self.rect.width() - PANEL_PADDING * 2.0).max(0.0);
        let inner_h = (self.rect.height() - PANEL_PADDING * 2.0).max(0.0);
        Vec2::new(
            inner_x + inner_w * self.center_x.clamp(0.0, 1.0),
            inner_y + inner_h * self.center_y.clamp(0.0, 1.0),
        )
    }

    #[must_use]
    pub fn default_parity(rect: Rect) -> Self {
        Self::new(
            rect,
            vec![
                RadialGradientStop::new(0.0, Token::PRIMARY),
                RadialGradientStop::new(0.55, Token::PRIMARY_SOFT),
                RadialGradientStop::new(1.0, Token::SECONDARY_SOFT),
            ],
        )
        .with_center(0.5, 0.5)
    }
}

fn z_to_u16(z: f32) -> u16 {
    z.clamp(0.0, f32::from(u16::MAX)) as u16
}

#[must_use]
pub fn emit_radial_gradient_brush(
    node: u64,
    desc: &RadialGradientBrushDesc,
    state: ControlState,
) -> WidgetOutput {
    emit_radial_gradient_brush_with_shaper(node, desc, state, |_, _, _| Vec::new())
}

#[must_use]
pub fn emit_radial_gradient_brush_with_shaper<F: FnMut(&str, Vec2, f32) -> Vec<GlyphQuad>>(
    node: u64,
    desc: &RadialGradientBrushDesc,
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
    let canvas_bg = if disabled {
        Token::CONTROL_DISABLED_BG
    } else {
        Token::SURFACE_SUNKEN
    };
    let center_fill = if disabled {
        Token::CONTROL_DISABLED_THUMB
    } else if pressed {
        Token::PRIMARY_PRESSED
    } else if hovered {
        Token::PRIMARY_HOVER
    } else {
        Token::PRIMARY
    };
    let text_color = if disabled {
        Token::TEXT_DISABLED
    } else {
        Token::TEXT_PRIMARY
    };

    let mut primitives = Vec::with_capacity(4 + desc.stops.len());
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

    let inner_rect = Rect::new(
        desc.rect.origin.x + PANEL_PADDING,
        desc.rect.origin.y + PANEL_PADDING,
        (desc.rect.width() - PANEL_PADDING * 2.0).max(0.0),
        (desc.rect.height() - PANEL_PADDING * 2.0).max(0.0),
    );
    let layer_z = base_z.saturating_add(1);
    let ring_z = base_z.saturating_add(2);

    primitives.push(surface(inner_rect, INNER_RADIUS, canvas_bg, layer_z));

    let center = desc.resolved_center();
    let max_r = (inner_rect.width().min(inner_rect.height()) * 0.44).max(6.0);
    for stop in &desc.stops {
        let r = (max_r * stop.offset.clamp(0.15, 1.0)).max(4.0);
        let token = if disabled {
            Token::CONTROL_DISABLED_BORDER
        } else {
            stop.token
        };
        arc_stroke(
            [center.x, center.y],
            r,
            0.0,
            TAU,
            3.0,
            token,
            1.0,
            ring_z,
            &mut primitives,
            &mut payloads,
        );
    }

    primitives.push(surface(
        Rect::new(center.x - 4.0, center.y - 4.0, 8.0, 8.0),
        INNER_RADIUS,
        center_fill,
        ring_z,
    ));

    let label_origin = Vec2::new(inner_rect.origin.x + 6.0, inner_rect.origin.y + 4.0);
    let quads = shape(&desc.label, label_origin, LABEL_FONT_SIZE);
    emit_glyphs(&quads, text_color, ring_z, &mut primitives, &mut payloads);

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

    use crate::radial_gradient_brush::{emit_radial_gradient_brush, RadialGradientBrushDesc};
    use crate::{ControlState, PointerPhase};

    #[test]
    fn default_parity_centers_three_gradient_stops() {
        let desc = RadialGradientBrushDesc::default_parity(Rect::new(0.0, 0.0, 160.0, 72.0));
        assert_eq!(desc.stops.len(), 3);
        let center = desc.resolved_center();
        assert_eq!(center.x, 80.0);
        assert_eq!(center.y, 36.0);
    }

    #[test]
    fn primitive_count_is_constant_across_24_states() {
        let desc = RadialGradientBrushDesc::default_parity(Rect::new(0.0, 0.0, 160.0, 72.0));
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
                        counts.push(
                            emit_radial_gradient_brush(1, &desc, state)
                                .primitives
                                .len(),
                        );
                    }
                }
            }
        }
        assert_eq!(counts.len(), 24);
        assert!(counts.windows(2).all(|w| w[0] == w[1]), "{counts:?}");
    }
}
