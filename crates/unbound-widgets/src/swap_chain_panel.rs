
use accesskit::Role;
use unbound_a11y::A11yNode;
use unbound_input::{HitRegion, Shape};
use unbound_math::{Rect, Vec2};
use unbound_text::GlyphQuad;
use unbound_theme::Token;

use crate::primitive::{curve_stroke, glyphs as emit_glyphs, outlined, surface};
use crate::switch::CONTROL_LAYER;
use crate::{ControlState, PointerPhase, WidgetOutput};

const PANEL_RADIUS: f32 = 8.0;
const SURFACE_RADIUS: f32 = 4.0;
const PANEL_PADDING: f32 = 8.0;
const LABEL_FONT_SIZE: f32 = 12.0;

#[derive(Clone, Debug, PartialEq)]
pub struct SwapChainPanelDesc {
    pub rect: Rect,
    pub backend_label: String,
    pub z: f32,
}

impl SwapChainPanelDesc {
    #[must_use]
    pub fn new(rect: Rect, backend_label: impl Into<String>) -> Self {
        Self {
            rect,
            backend_label: backend_label.into(),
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
        Self::new(rect, "SwapChain Surface")
    }
}

fn z_to_u16(z: f32) -> u16 {
    z.clamp(0.0, f32::from(u16::MAX)) as u16
}

#[must_use]
pub fn emit_swap_chain_panel(
    node: u64,
    desc: &SwapChainPanelDesc,
    state: ControlState,
) -> WidgetOutput {
    emit_swap_chain_panel_with_shaper(node, desc, state, |_, _, _| Vec::new())
}

#[must_use]
pub fn emit_swap_chain_panel_with_shaper<F: FnMut(&str, Vec2, f32) -> Vec<GlyphQuad>>(
    node: u64,
    desc: &SwapChainPanelDesc,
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
        Token::CANVAS_BACKDROP
    };
    let guide_color = if disabled {
        Token::CONTROL_DISABLED_BORDER
    } else if state.selected {
        Token::PRIMARY
    } else {
        Token::GRID
    };
    let badge_bg = if disabled {
        Token::CONTROL_DISABLED_BG
    } else {
        Token::CARD_BG
    };
    let text_color = if disabled {
        Token::TEXT_DISABLED
    } else {
        Token::TEXT_PRIMARY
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

    let surf_rect = Rect::new(
        desc.rect.origin.x + PANEL_PADDING,
        desc.rect.origin.y + PANEL_PADDING,
        (desc.rect.width() - PANEL_PADDING * 2.0).max(0.0),
        (desc.rect.height() - PANEL_PADDING * 2.0).max(0.0),
    );
    let layer_z = base_z.saturating_add(1);
    let glyph_z = base_z.saturating_add(2);

    primitives.push(surface(surf_rect, SURFACE_RADIUS, canvas_bg, layer_z));

    let x0 = surf_rect.origin.x + 8.0;
    let y0 = surf_rect.origin.y + 8.0;
    let x1 = (surf_rect.origin.x + surf_rect.width() - 8.0).max(x0);
    let y1 = (surf_rect.origin.y + surf_rect.height() - 8.0).max(y0);
    curve_stroke(
        [x0, y0],
        [x1, y1],
        1.0,
        guide_color,
        glyph_z,
        &mut primitives,
        &mut payloads,
    );
    curve_stroke(
        [x1, y0],
        [x0, y1],
        1.0,
        guide_color,
        glyph_z,
        &mut primitives,
        &mut payloads,
    );

    let badge_w = (surf_rect.width() * 0.6).clamp(0.0, 156.0);
    let badge_h = 22.0_f32.min(surf_rect.height());
    let badge_rect = Rect::new(
        surf_rect.origin.x + (surf_rect.width() - badge_w) * 0.5,
        surf_rect.origin.y + (surf_rect.height() - badge_h) * 0.5,
        badge_w,
        badge_h,
    );
    primitives.push(outlined(
        badge_rect,
        SURFACE_RADIUS,
        badge_bg,
        panel_border,
        1.0,
        0.0,
        glyph_z,
    ));

    let label_origin = Vec2::new(
        badge_rect.origin.x + 8.0,
        badge_rect.origin.y + (badge_h - LABEL_FONT_SIZE).max(0.0) * 0.5,
    );
    let quads = shape(&desc.backend_label, label_origin, LABEL_FONT_SIZE);
    emit_glyphs(
        &quads,
        text_color,
        base_z.saturating_add(3),
        &mut primitives,
        &mut payloads,
    );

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
            A11yNode::new(Role::Group, desc.backend_label.clone(), desc.rect).disabled(disabled),
        ),
        focusable: !disabled,
        focus_visual,
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use unbound_math::Rect;

    use crate::swap_chain_panel::{emit_swap_chain_panel, SwapChainPanelDesc};
    use crate::{ControlState, PointerPhase};

    #[test]
    fn default_parity_sets_backend_label() {
        let desc = SwapChainPanelDesc::default_parity(Rect::new(0.0, 0.0, 240.0, 140.0));
        assert_eq!(desc.backend_label, "SwapChain Surface");
    }

    #[test]
    fn primitive_count_is_constant_across_24_states() {
        let desc = SwapChainPanelDesc::default_parity(Rect::new(0.0, 0.0, 240.0, 140.0));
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
                        counts.push(emit_swap_chain_panel(1, &desc, state).primitives.len());
                    }
                }
            }
        }
        assert_eq!(counts.len(), 24);
        assert!(counts.windows(2).all(|w| w[0] == w[1]), "{counts:?}");
    }
}
