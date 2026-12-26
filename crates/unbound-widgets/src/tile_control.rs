
use accesskit::Role;
use unbound_a11y::A11yNode;
use unbound_input::{HitRegion, Shape};
use unbound_math::{Rect, Vec2};
use unbound_text::GlyphQuad;
use unbound_theme::Token;

use crate::primitive::{glyphs as emit_glyphs, outlined, surface};
use crate::switch::CONTROL_LAYER;
use crate::{ControlState, PointerPhase, WidgetOutput};

const PANEL_RADIUS: f32 = 8.0;
const LABEL_RADIUS: f32 = 4.0;
const TILE_RADIUS: f32 = 0.0;
const PANEL_PADDING: f32 = 4.0;
const DEFAULT_TILE_SIZE: f32 = 24.0;
const LABEL_FONT_SIZE: f32 = 12.0;

#[derive(Clone, Debug, PartialEq)]
pub struct TileControlDesc {
    pub rect: Rect,
    pub label: String,
    pub tile_size: f32,
    pub offset_x: f32,
    pub offset_y: f32,
    pub z: f32,
}

impl TileControlDesc {
    #[must_use]
    pub fn new(rect: Rect, label: impl Into<String>) -> Self {
        Self {
            rect,
            label: label.into(),
            tile_size: DEFAULT_TILE_SIZE,
            offset_x: 0.0,
            offset_y: 0.0,
            z: 100.0,
        }
    }

    #[must_use]
    pub fn with_tile_size(mut self, tile_size: f32) -> Self {
        self.tile_size = tile_size.max(8.0);
        self
    }

    #[must_use]
    pub fn with_offset(mut self, offset_x: f32, offset_y: f32) -> Self {
        self.offset_x = offset_x;
        self.offset_y = offset_y;
        self
    }

    #[must_use]
    pub fn with_z(mut self, z: f32) -> Self {
        self.z = z;
        self
    }

    #[must_use]
    pub fn default_parity(rect: Rect) -> Self {
        Self::new(rect, "Tiled Surface").with_tile_size(DEFAULT_TILE_SIZE)
    }
}

fn z_to_u16(z: f32) -> u16 {
    z.clamp(0.0, f32::from(u16::MAX)) as u16
}

#[must_use]
pub fn emit_tile_control(node: u64, desc: &TileControlDesc, state: ControlState) -> WidgetOutput {
    emit_tile_control_with_shaper(node, desc, state, |_, _, _| Vec::new())
}

#[must_use]
pub fn emit_tile_control_with_shaper<F: FnMut(&str, Vec2, f32) -> Vec<GlyphQuad>>(
    node: u64,
    desc: &TileControlDesc,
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

    let tile_even = if disabled {
        Token::CONTROL_DISABLED_BG
    } else if state.selected {
        Token::PRIMARY_SOFT
    } else if pressed {
        Token::PRESSED
    } else if hovered {
        Token::CONTROL_HOVER
    } else {
        Token::CONTROL_FILL
    };
    let tile_odd = Token::SURFACE_SUNKEN;
    let label_bg = if disabled {
        Token::CONTROL_DISABLED_BG
    } else {
        Token::CARD_BG
    };
    let label_border = if disabled {
        Token::CONTROL_DISABLED_BORDER
    } else if state.selected {
        Token::PRIMARY
    } else {
        Token::CARD_BORDER
    };
    let text_color = if disabled {
        Token::TEXT_DISABLED
    } else {
        Token::TEXT_PRIMARY
    };

    let inner_x = desc.rect.origin.x + PANEL_PADDING;
    let inner_y = desc.rect.origin.y + PANEL_PADDING;
    let inner_w = (desc.rect.width() - PANEL_PADDING * 2.0).max(0.0);
    let inner_h = (desc.rect.height() - PANEL_PADDING * 2.0).max(0.0);

    let step = desc.tile_size.max(8.0);
    let cols = (inner_w / step).ceil() as usize;
    let rows = (inner_h / step).ceil() as usize;
    let phase_x = desc.offset_x.rem_euclid(step);
    let phase_y = desc.offset_y.rem_euclid(step);
    let shift_cols = (desc.offset_x / step).floor() as i64;
    let shift_rows = (desc.offset_y / step).floor() as i64;

    let mut primitives = Vec::with_capacity(3 + (cols + 1) * (rows + 1));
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

    let tile_z = base_z.saturating_add(1);
    for row in 0..=rows {
        for col in 0..=cols {
            let raw_x = inner_x + (col as f32 - 1.0) * step + phase_x;
            let raw_y = inner_y + (row as f32 - 1.0) * step + phase_y;
            let x0 = raw_x.clamp(inner_x, inner_x + inner_w);
            let y0 = raw_y.clamp(inner_y, inner_y + inner_h);
            let x1 = (raw_x + step).clamp(inner_x, inner_x + inner_w);
            let y1 = (raw_y + step).clamp(inner_y, inner_y + inner_h);
            let w = (x1 - x0).max(0.0);
            let h = (y1 - y0).max(0.0);
            let parity =
                ((row as i64 - shift_rows) + (col as i64 - shift_cols)).rem_euclid(2) as usize;
            let fill = if parity == 0 { tile_even } else { tile_odd };
            primitives.push(surface(Rect::new(x0, y0, w, h), TILE_RADIUS, fill, tile_z));
        }
    }

    let badge_w = (inner_w * 0.64).clamp(0.0, 128.0);
    let badge_h = 24.0_f32.min(inner_h);
    let label_rect = Rect::new(
        inner_x + (inner_w - badge_w) * 0.5,
        inner_y + (inner_h - badge_h) * 0.5,
        badge_w,
        badge_h,
    );
    primitives.push(outlined(
        label_rect,
        LABEL_RADIUS,
        label_bg,
        label_border,
        1.0,
        0.0,
        base_z.saturating_add(2),
    ));

    let origin = Vec2::new(
        label_rect.origin.x + 8.0,
        label_rect.origin.y + (label_rect.height() - LABEL_FONT_SIZE).max(0.0) * 0.5,
    );
    let quads = shape(&desc.label, origin, LABEL_FONT_SIZE);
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
        a11y: Some(A11yNode::new(Role::Button, if desc.label.trim().is_empty() { "Tile".to_owned() } else { desc.label.clone() }, desc.rect).clickable().disabled(disabled)),
        focusable: !disabled,
        focus_visual,
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use unbound_math::Rect;

    use crate::tile_control::{emit_tile_control, TileControlDesc};
    use crate::{ControlState, PointerPhase};

    #[test]
    fn default_parity_uses_tile_size_24_and_label() {
        let desc = TileControlDesc::default_parity(Rect::new(0.0, 0.0, 200.0, 84.0));
        assert_eq!(desc.tile_size, 24.0);
        assert_eq!(desc.label, "Tiled Surface");
        let output = emit_tile_control(1, &desc, ControlState::default());
        assert!(output.primitives.len() > 3);
    }

    #[test]
    fn primitive_count_is_constant_across_24_states() {
        let desc = TileControlDesc::default_parity(Rect::new(0.0, 0.0, 200.0, 84.0));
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
                        counts.push(emit_tile_control(1, &desc, state).primitives.len());
                    }
                }
            }
        }
        assert_eq!(counts.len(), 24);
        assert!(counts.windows(2).all(|w| w[0] == w[1]), "{counts:?}");
    }
}
