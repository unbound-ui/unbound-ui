
use accesskit::Role;
use unbound_a11y::A11yNode;
use unbound_input::{HitRegion, Shape};
use unbound_math::{Rect, Vec2};
use unbound_text::GlyphQuad;
use unbound_theme::Token;

use crate::primitive::{glyphs as emit_glyphs, outlined};
use crate::switch::CONTROL_LAYER;
use crate::{ControlState, PointerPhase, WidgetOutput};

const DEFAULT_CORNER_RADIUS: f32 = 8.0;
const SHADOW_INSET: f32 = 10.0;
const LABEL_FONT_SIZE: f32 = 13.0;

#[derive(Clone, Debug, PartialEq)]
pub struct AttachedShadowDesc {
    pub rect: Rect,
    pub blur_radius: f32,
    pub corner_radius: f32,
    pub content_label: String,
    pub label: String,
    pub z: f32,
}

impl AttachedShadowDesc {
    #[must_use]
    pub fn new(rect: Rect, content_label: impl Into<String>) -> Self {
        Self {
            rect,
            blur_radius: 12.0,
            corner_radius: DEFAULT_CORNER_RADIUS,
            content_label: content_label.into(),
            label: "AttachedShadow".to_owned(),
            z: 710.0,
        }
    }

    #[must_use]
    pub const fn with_blur_radius(mut self, blur_radius: f32) -> Self {
        self.blur_radius = blur_radius;
        self
    }

    #[must_use]
    pub const fn with_corner_radius(mut self, corner_radius: f32) -> Self {
        self.corner_radius = corner_radius;
        self
    }

    #[must_use]
    pub const fn with_z(mut self, z: f32) -> Self {
        self.z = z;
        self
    }

    #[must_use]
    pub fn card_rect(&self) -> Rect {
        Rect::new(
            self.rect.origin.x + SHADOW_INSET,
            self.rect.origin.y + SHADOW_INSET,
            (self.rect.width() - SHADOW_INSET * 2.0).max(0.0),
            (self.rect.height() - SHADOW_INSET * 2.0).max(0.0),
        )
    }

    #[must_use]
    pub fn snapped_corner_radius(&self) -> f32 {
        if self.corner_radius <= 2.0 {
            0.0
        } else if self.corner_radius <= 6.0 {
            4.0
        } else {
            8.0
        }
    }

    #[must_use]
    pub fn default_parity(rect: Rect) -> Self {
        Self::new(rect, "Elevated Card")
            .with_blur_radius(12.0)
            .with_corner_radius(8.0)
    }
}

fn z_to_u16(z: f32) -> u16 {
    z.clamp(0.0, f32::from(u16::MAX)) as u16
}

#[must_use]
pub fn emit_attached_shadow(
    node: u64,
    desc: &AttachedShadowDesc,
    state: ControlState,
) -> WidgetOutput {
    emit_attached_shadow_with_shaper(node, desc, state, |_, _, _| Vec::new())
}

#[must_use]
pub fn emit_attached_shadow_with_shaper<F: FnMut(&str, Vec2, f32) -> Vec<GlyphQuad>>(
    node: u64,
    desc: &AttachedShadowDesc,
    state: ControlState,
    mut shape: F,
) -> WidgetOutput {
    let base_z = z_to_u16(desc.z);
    let disabled = state.disabled;
    let hovered = !disabled && state.phase == PointerPhase::Hovered;
    let pressed = !disabled && state.phase == PointerPhase::Pressed;
    let radius = desc.snapped_corner_radius();

    let card_bg = if disabled {
        Token::CONTROL_DISABLED_BG
    } else if state.selected {
        Token::PRIMARY_SOFT
    } else if pressed {
        Token::PRESSED
    } else if hovered {
        Token::CONTROL_HOVER
    } else {
        Token::OVERLAY_BG
    };
    let card_border = if disabled {
        Token::CONTROL_DISABLED_BORDER
    } else if state.selected {
        Token::PRIMARY
    } else if hovered || pressed {
        Token::INPUT_BORDER_HOVER
    } else {
        Token::CARD_BORDER
    };
    let text_color = if disabled {
        Token::TEXT_DISABLED
    } else {
        Token::TEXT_PRIMARY
    };

    let card_rect = desc.card_rect();
    let effective_blur = if disabled {
        0.0
    } else {
        desc.blur_radius.max(0.0)
    };

    let mut primitives = Vec::with_capacity(2);
    let mut payloads = Vec::new();

    primitives.push(outlined(
        card_rect,
        radius,
        card_bg,
        card_border,
        1.0,
        effective_blur,
        base_z,
    ));

    let origin = Vec2::new(
        card_rect.origin.x + 12.0,
        card_rect.origin.y + (card_rect.height() - LABEL_FONT_SIZE).max(0.0) * 0.5,
    );
    let quads = shape(&desc.content_label, origin, LABEL_FONT_SIZE);
    emit_glyphs(
        &quads,
        text_color,
        base_z.saturating_add(1),
        &mut primitives,
        &mut payloads,
    );

    let focus_visual = (state.focus_visible && !disabled)
        .then(|| crate::FocusVisualSpec::standard(desc.rect, radius));

    WidgetOutput {
        primitives,
        payloads,
        hit: (!disabled).then(|| {
            HitRegion::new(node, CONTROL_LAYER, u32::from(base_z), desc.rect).with_shape(
                Shape::Rounded {
                    radii: [radius; 4],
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

    use crate::attached_shadow::{emit_attached_shadow, AttachedShadowDesc};
    use crate::{ControlState, PointerPhase};

    #[test]
    fn default_parity_sets_blur_and_corner_radius() {
        let desc = AttachedShadowDesc::default_parity(Rect::new(0.0, 0.0, 180.0, 72.0));
        assert_eq!(desc.blur_radius, 12.0);
        assert_eq!(desc.corner_radius, 8.0);
        assert_eq!(desc.content_label, "Elevated Card");
        assert_eq!(desc.card_rect(), Rect::new(10.0, 10.0, 160.0, 52.0));
    }

    #[test]
    fn primitive_count_is_constant_across_24_states() {
        let desc = AttachedShadowDesc::default_parity(Rect::new(0.0, 0.0, 180.0, 72.0));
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
                        counts.push(emit_attached_shadow(1, &desc, state).primitives.len());
                    }
                }
            }
        }
        assert_eq!(counts.len(), 24);
        assert!(counts.windows(2).all(|w| w[0] == w[1]), "{counts:?}");
    }
}
