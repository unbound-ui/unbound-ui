
use std::f32::consts::TAU;

use accesskit::Role;
use unbound_a11y::A11yNode;
use unbound_input::{CursorKind, HitRegion, Shape};
use unbound_math::{Rect, Vec2};
use unbound_text::GlyphQuad;
use unbound_theme::Token;

use crate::primitive::{arc_stroke, glyphs as emit_glyphs, outlined, surface};
use crate::switch::CONTROL_LAYER;
use crate::{ControlState, PointerPhase, WidgetOutput};

const PANEL_RADIUS: f32 = 8.0;
const INNER_RADIUS: f32 = 4.0;
const PANEL_PADDING: f32 = 8.0;
const SHUTTER_SIZE: f32 = 24.0;
const BADGE_FONT_SIZE: f32 = 11.0;

#[derive(Clone, Debug, PartialEq)]
pub struct CameraPreviewDesc {
    pub rect: Rect,
    pub resolution_badge: String,
    pub label: String,
    pub z: f32,
}

impl CameraPreviewDesc {
    #[must_use]
    pub fn new(rect: Rect, resolution_badge: impl Into<String>) -> Self {
        Self {
            rect,
            resolution_badge: resolution_badge.into(),
            label: "CameraPreview".to_owned(),
            z: 710.0,
        }
    }

    #[must_use]
    pub const fn with_z(mut self, z: f32) -> Self {
        self.z = z;
        self
    }

    #[must_use]
    pub fn layout_parts(&self) -> (Rect, Rect) {
        let vp_rect = Rect::new(
            self.rect.origin.x + PANEL_PADDING,
            self.rect.origin.y + PANEL_PADDING,
            (self.rect.width() - PANEL_PADDING * 2.0).max(0.0),
            (self.rect.height() - PANEL_PADDING * 2.0).max(0.0),
        );
        let shutter_rect = Rect::new(
            (vp_rect.origin.x + vp_rect.width() - SHUTTER_SIZE - 8.0).max(vp_rect.origin.x),
            vp_rect.origin.y + (vp_rect.height() - SHUTTER_SIZE).max(0.0) * 0.5,
            SHUTTER_SIZE,
            SHUTTER_SIZE,
        );
        (vp_rect, shutter_rect)
    }

    #[must_use]
    pub fn default_parity(rect: Rect) -> Self {
        Self::new(rect, "1080p")
    }
}

fn z_to_u16(z: f32) -> u16 {
    z.clamp(0.0, f32::from(u16::MAX)) as u16
}

#[must_use]
pub fn emit_camera_preview(
    node: u64,
    desc: &CameraPreviewDesc,
    state: ControlState,
) -> WidgetOutput {
    emit_camera_preview_with_shaper(node, desc, state, |_, _, _| Vec::new())
}

#[must_use]
pub fn emit_camera_preview_with_shaper<F: FnMut(&str, Vec2, f32) -> Vec<GlyphQuad>>(
    node: u64,
    desc: &CameraPreviewDesc,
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
    let vp_bg = if disabled {
        Token::CONTROL_DISABLED_BG
    } else {
        Token::SURFACE_SUNKEN
    };
    let badge_bg = if disabled {
        Token::CONTROL_DISABLED_BG
    } else {
        Token::HUD_BG
    };
    let lens_color = if disabled {
        Token::TEXT_DISABLED
    } else {
        Token::OUTLINE_STRONG
    };
    let shutter_bg = if disabled {
        Token::CONTROL_DISABLED_BG
    } else if pressed {
        Token::PRIMARY_PRESSED
    } else if hovered {
        Token::PRIMARY_HOVER
    } else {
        Token::PRIMARY
    };
    let shutter_inner = if disabled {
        Token::CONTROL_DISABLED_THUMB
    } else {
        Token::ON_PRIMARY
    };
    let text_color = if disabled {
        Token::TEXT_DISABLED
    } else {
        Token::HUD_TEXT
    };

    let (vp_rect, shutter_rect) = desc.layout_parts();
    let mut primitives = Vec::with_capacity(7);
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

    let layer_z = base_z.saturating_add(1);
    let glyph_z = base_z.saturating_add(2);

    primitives.push(surface(vp_rect, INNER_RADIUS, vp_bg, layer_z));

    let cx = vp_rect.origin.x + (vp_rect.width() - SHUTTER_SIZE).max(0.0) * 0.5;
    let cy = vp_rect.origin.y + vp_rect.height() * 0.5;
    let focus_r = (vp_rect.height() * 0.24).max(8.0);
    arc_stroke(
        [cx, cy],
        focus_r,
        0.0,
        TAU,
        1.5,
        lens_color,
        1.0,
        glyph_z,
        &mut primitives,
        &mut payloads,
    );

    let badge_rect = Rect::new(vp_rect.origin.x + 8.0, vp_rect.origin.y + 8.0, 46.0, 18.0);
    primitives.push(outlined(
        badge_rect,
        INNER_RADIUS,
        badge_bg,
        panel_border,
        1.0,
        0.0,
        glyph_z,
    ));
    let badge_origin = Vec2::new(
        badge_rect.origin.x + 6.0,
        badge_rect.origin.y + (badge_rect.height() - BADGE_FONT_SIZE).max(0.0) * 0.5,
    );
    let quads = shape(&desc.resolution_badge, badge_origin, BADGE_FONT_SIZE);
    emit_glyphs(
        &quads,
        text_color,
        base_z.saturating_add(3),
        &mut primitives,
        &mut payloads,
    );

    primitives.push(outlined(
        shutter_rect,
        PANEL_RADIUS,
        shutter_bg,
        panel_border,
        1.0,
        0.0,
        glyph_z,
    ));
    primitives.push(surface(
        Rect::new(
            shutter_rect.origin.x + 6.0,
            shutter_rect.origin.y + 6.0,
            (shutter_rect.width() - 12.0).max(0.0),
            (shutter_rect.height() - 12.0).max(0.0),
        ),
        INNER_RADIUS,
        shutter_inner,
        base_z.saturating_add(3),
    ));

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
                .with_cursor(CursorKind::Pointer)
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

    use crate::camera_preview::{emit_camera_preview, CameraPreviewDesc};
    use crate::{ControlState, PointerPhase};

    #[test]
    fn default_parity_sets_1080p_badge_and_shutter_layout() {
        let desc = CameraPreviewDesc::default_parity(Rect::new(0.0, 0.0, 240.0, 120.0));
        assert_eq!(desc.resolution_badge, "1080p");
        let (vp, shutter) = desc.layout_parts();
        assert!(shutter.origin.x > vp.origin.x);
        assert!(shutter.origin.x + shutter.width() <= vp.origin.x + vp.width());
    }

    #[test]
    fn primitive_count_is_constant_across_24_states() {
        let desc = CameraPreviewDesc::default_parity(Rect::new(0.0, 0.0, 240.0, 120.0));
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
                        counts.push(emit_camera_preview(1, &desc, state).primitives.len());
                    }
                }
            }
        }
        assert_eq!(counts.len(), 24);
        assert!(counts.windows(2).all(|w| w[0] == w[1]), "{counts:?}");
    }
}
