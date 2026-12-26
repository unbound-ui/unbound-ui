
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
const BADGE_RADIUS: f32 = 4.0;
const PIXEL_RADIUS: f32 = 0.0;
const CROSSHAIR_STROKE: f32 = 1.5;
const BADGE_FONT_SIZE: f32 = 11.0;

#[derive(Clone, Debug, PartialEq)]
pub struct MagnifierDesc {
    pub rect: Rect,
    pub zoom_factor: f32,
    pub grid_cells: usize,
    pub label: String,
    pub z: f32,
}

impl MagnifierDesc {
    #[must_use]
    pub fn new(rect: Rect) -> Self {
        Self {
            rect,
            zoom_factor: 4.0,
            grid_cells: 5,
            label: "4.0x".to_owned(),
            z: 100.0,
        }
    }

    #[must_use]
    pub fn with_zoom_factor(mut self, zoom_factor: f32) -> Self {
        self.zoom_factor = zoom_factor.clamp(1.0, 16.0);
        self
    }

    #[must_use]
    pub fn with_grid_cells(mut self, grid_cells: usize) -> Self {
        self.grid_cells = grid_cells.clamp(3, 9);
        self
    }

    #[must_use]
    pub fn with_label(mut self, label: impl Into<String>) -> Self {
        self.label = label.into();
        self
    }

    #[must_use]
    pub fn with_z(mut self, z: f32) -> Self {
        self.z = z;
        self
    }

    #[must_use]
    pub fn default_parity(rect: Rect) -> Self {
        Self::new(rect)
            .with_zoom_factor(4.0)
            .with_grid_cells(5)
            .with_label("4.0x")
    }
}

fn z_to_u16(z: f32) -> u16 {
    z.clamp(0.0, f32::from(u16::MAX)) as u16
}

#[must_use]
pub fn emit_magnifier(node: u64, desc: &MagnifierDesc, state: ControlState) -> WidgetOutput {
    emit_magnifier_with_shaper(node, desc, state, |_, _, _| Vec::new())
}

#[must_use]
pub fn emit_magnifier_with_shaper<F: FnMut(&str, Vec2, f32) -> Vec<GlyphQuad>>(
    node: u64,
    desc: &MagnifierDesc,
    state: ControlState,
    mut shape: F,
) -> WidgetOutput {
    let base_z = z_to_u16(desc.z);
    let disabled = state.disabled;
    let hovered = !disabled && state.phase == PointerPhase::Hovered;
    let pressed = !disabled && state.phase == PointerPhase::Pressed;

    let lens_bg = if disabled {
        Token::CONTROL_DISABLED_BG
    } else {
        Token::CARD_BG
    };
    let lens_border = if disabled {
        Token::CONTROL_DISABLED_BORDER
    } else if state.selected {
        Token::PRIMARY
    } else if hovered || pressed {
        Token::INPUT_BORDER_HOVER
    } else {
        Token::OUTLINE_STRONG
    };
    let cell_even = if disabled {
        Token::CONTROL_DISABLED_BG
    } else if pressed {
        Token::PRESSED
    } else if hovered {
        Token::CONTROL_HOVER
    } else {
        Token::CONTROL_FILL
    };
    let cell_odd = Token::SURFACE_SUNKEN;
    let cell_center = if disabled {
        Token::CONTROL_DISABLED_THUMB
    } else {
        Token::PRIMARY_SOFT
    };
    let crosshair_color = if disabled {
        Token::TEXT_DISABLED
    } else {
        Token::PRIMARY
    };
    let badge_bg = if disabled {
        Token::CONTROL_DISABLED_BG
    } else {
        Token::CARD_BG
    };
    let badge_border = if disabled {
        Token::CONTROL_DISABLED_BORDER
    } else {
        Token::CARD_BORDER
    };
    let text_color = if disabled {
        Token::TEXT_DISABLED
    } else {
        Token::TEXT_PRIMARY
    };

    let side = desc.rect.width().min(desc.rect.height()).max(0.0);
    let lens_rect = Rect::new(
        desc.rect.origin.x + (desc.rect.width() - side) * 0.5,
        desc.rect.origin.y + (desc.rect.height() - side) * 0.5,
        side,
        side,
    );

    let cells = desc.grid_cells.clamp(3, 9);
    let grid_side = (side * 0.56).max(0.0);
    let gx = lens_rect.origin.x + (side - grid_side) * 0.5;
    let gy = lens_rect.origin.y + (side - grid_side) * 0.5;
    let cell_step = if cells > 0 {
        grid_side / cells as f32
    } else {
        0.0
    };
    let center_idx = cells / 2;

    let mut primitives = Vec::with_capacity(5 + cells * cells);
    let mut payloads = Vec::with_capacity(2);

    primitives.push(outlined(
        lens_rect,
        side * 0.5,
        lens_bg,
        lens_border,
        2.0,
        0.0,
        base_z,
    ));

    let grid_z = base_z.saturating_add(1);
    for row in 0..cells {
        for col in 0..cells {
            let fill = if row == center_idx && col == center_idx {
                cell_center
            } else if (row + col) % 2 == 0 {
                cell_even
            } else {
                cell_odd
            };
            let cell_rect = Rect::new(
                gx + col as f32 * cell_step,
                gy + row as f32 * cell_step,
                (cell_step - 1.0).max(0.0),
                (cell_step - 1.0).max(0.0),
            );
            primitives.push(surface(cell_rect, PIXEL_RADIUS, fill, grid_z));
        }
    }

    let cx = lens_rect.origin.x + side * 0.5;
    let cy = lens_rect.origin.y + side * 0.5;
    let arm = (side * 0.14).max(4.0);
    let cross_z = base_z.saturating_add(2);
    curve_stroke(
        [cx - arm, cy],
        [cx + arm, cy],
        CROSSHAIR_STROKE,
        crosshair_color,
        cross_z,
        &mut primitives,
        &mut payloads,
    );
    curve_stroke(
        [cx, cy - arm],
        [cx, cy + arm],
        CROSSHAIR_STROKE,
        crosshair_color,
        cross_z,
        &mut primitives,
        &mut payloads,
    );

    let badge_w = (side * 0.44).clamp(0.0, 48.0);
    let badge_h = 18.0_f32.min(side);
    let badge_rect = Rect::new(
        cx - badge_w * 0.5,
        lens_rect.origin.y + (side - badge_h - 4.0).max(0.0),
        badge_w,
        badge_h,
    );
    primitives.push(outlined(
        badge_rect,
        BADGE_RADIUS,
        badge_bg,
        badge_border,
        1.0,
        0.0,
        base_z.saturating_add(3),
    ));

    let origin = Vec2::new(
        badge_rect.origin.x + 6.0,
        badge_rect.origin.y + (badge_rect.height() - BADGE_FONT_SIZE).max(0.0) * 0.5,
    );
    let quads = shape(&desc.label, origin, BADGE_FONT_SIZE);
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
        a11y: Some(A11yNode::new(Role::Group, "Magnifier", desc.rect).disabled(disabled)),
        focusable: !disabled,
        focus_visual,
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use unbound_math::Rect;

    use crate::magnifier::{emit_magnifier, MagnifierDesc};
    use crate::{ControlState, PointerPhase};

    #[test]
    fn default_parity_uses_4x_zoom_and_crosshair() {
        let desc = MagnifierDesc::default_parity(Rect::new(0.0, 0.0, 120.0, 120.0));
        assert_eq!(desc.zoom_factor, 4.0);
        assert_eq!(desc.label, "4.0x");
        let output = emit_magnifier(1, &desc, ControlState::default());
        assert_eq!(output.payloads.len(), 2);
        assert_eq!(output.primitives.len(), 29);
    }

    #[test]
    fn primitive_count_is_constant_across_24_states() {
        let desc = MagnifierDesc::default_parity(Rect::new(0.0, 0.0, 120.0, 120.0));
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
                        counts.push(emit_magnifier(1, &desc, state).primitives.len());
                    }
                }
            }
        }
        assert_eq!(counts.len(), 24);
        assert!(counts.windows(2).all(|w| w[0] == w[1]), "{counts:?}");
    }
}
