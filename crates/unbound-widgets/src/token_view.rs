
use accesskit::Role;
use unbound_a11y::A11yNode;
use unbound_input::{CursorKind, HitRegion, Shape};
use unbound_math::{Rect, Vec2};
use unbound_text::GlyphQuad;
use unbound_theme::Token;

use crate::primitive::{curve_stroke, glyphs as emit_glyphs, outlined};
use crate::switch::CONTROL_LAYER;
use crate::{ControlState, PointerPhase, WidgetOutput};

const CONTAINER_RADIUS: f32 = 8.0;
const PILL_RADIUS: f32 = 4.0;
const CONTAINER_PADDING: f32 = 4.0;
const TOKEN_GAP: f32 = 6.0;
const TOKEN_FONT_SIZE: f32 = 12.0;
const CLOSE_STROKE_WIDTH: f32 = 1.25;

#[derive(Clone, Debug, PartialEq)]
pub struct TokenViewDesc {
    pub rect: Rect,
    pub tokens: Vec<String>,
    pub selected_index: Option<usize>,
    pub removable: bool,
    pub z: f32,
}

impl TokenViewDesc {
    #[must_use]
    pub fn new(rect: Rect, tokens: Vec<String>) -> Self {
        Self {
            rect,
            tokens,
            selected_index: None,
            removable: true,
            z: 100.0,
        }
    }

    #[must_use]
    pub fn with_selected_index(mut self, selected_index: Option<usize>) -> Self {
        self.selected_index = selected_index;
        self
    }

    #[must_use]
    pub fn with_removable(mut self, removable: bool) -> Self {
        self.removable = removable;
        self
    }

    #[must_use]
    pub fn with_z(mut self, z: f32) -> Self {
        self.z = z;
        self
    }

    #[must_use]
    pub fn default_parity(rect: Rect) -> Self {
        Self::new(
            rect,
            vec!["Rust".to_owned(), "WinUI".to_owned(), "GPU".to_owned()],
        )
        .with_selected_index(Some(0))
        .with_removable(true)
    }
}

fn z_to_u16(z: f32) -> u16 {
    z.clamp(0.0, f32::from(u16::MAX)) as u16
}

#[must_use]
pub fn emit_token_view(node: u64, desc: &TokenViewDesc, state: ControlState) -> WidgetOutput {
    emit_token_view_with_shaper(node, desc, state, |_, _, _| Vec::new())
}

#[must_use]
pub fn emit_token_view_with_shaper<F: FnMut(&str, Vec2, f32) -> Vec<GlyphQuad>>(
    node: u64,
    desc: &TokenViewDesc,
    state: ControlState,
    mut shape: F,
) -> WidgetOutput {
    let base_z = z_to_u16(desc.z);
    let disabled = state.disabled;
    let hovered = !disabled && state.phase == PointerPhase::Hovered;
    let pressed = !disabled && state.phase == PointerPhase::Pressed;

    let container_bg = if disabled {
        Token::CONTROL_DISABLED_BG
    } else {
        Token::CARD_BG
    };
    let container_border = if disabled {
        Token::CONTROL_DISABLED_BORDER
    } else if state.selected {
        Token::PRIMARY
    } else if hovered || pressed {
        Token::INPUT_BORDER_HOVER
    } else {
        Token::CARD_BORDER
    };

    let count = desc.tokens.len();
    let per_token_prims = if desc.removable { 3 } else { 1 };
    let mut primitives = Vec::with_capacity(2 + count * per_token_prims);
    let mut payloads = Vec::with_capacity(if desc.removable { count * 2 } else { 0 });

    primitives.push(outlined(
        desc.rect,
        CONTAINER_RADIUS,
        container_bg,
        container_border,
        1.0,
        0.0,
        base_z,
    ));

    let inner_x = desc.rect.origin.x + CONTAINER_PADDING;
    let inner_y = desc.rect.origin.y + CONTAINER_PADDING;
    let inner_w = (desc.rect.width() - CONTAINER_PADDING * 2.0).max(0.0);
    let inner_h = (desc.rect.height() - CONTAINER_PADDING * 2.0).max(0.0);

    let total_gap = TOKEN_GAP * count.saturating_sub(1) as f32;
    let pill_w = if count > 0 {
        ((inner_w - total_gap) / count as f32).max(0.0)
    } else {
        0.0
    };

    let pill_z = base_z.saturating_add(1);
    let content_z = base_z.saturating_add(2);

    for (idx, label) in desc.tokens.iter().enumerate() {
        let is_selected = desc.selected_index == Some(idx);
        let pill_rect = Rect::new(
            inner_x + idx as f32 * (pill_w + TOKEN_GAP),
            inner_y,
            pill_w,
            inner_h,
        );

        let pill_bg = if disabled {
            Token::CONTROL_DISABLED_BG
        } else if is_selected {
            Token::PRIMARY_SOFT
        } else if pressed {
            Token::PRESSED
        } else if hovered {
            Token::CONTROL_HOVER
        } else {
            Token::CONTROL_FILL
        };
        let pill_border = if disabled {
            Token::CONTROL_DISABLED_BORDER
        } else if is_selected {
            Token::PRIMARY
        } else {
            Token::CONTROL_STROKE
        };
        let text_color = if disabled {
            Token::TEXT_DISABLED
        } else if is_selected {
            Token::PRIMARY
        } else {
            Token::TEXT_PRIMARY
        };

        primitives.push(outlined(
            pill_rect,
            PILL_RADIUS,
            pill_bg,
            pill_border,
            1.0,
            0.0,
            pill_z,
        ));

        let origin = Vec2::new(
            pill_rect.origin.x + 8.0,
            pill_rect.origin.y + (pill_rect.height() - TOKEN_FONT_SIZE).max(0.0) * 0.5,
        );
        let quads = shape(label, origin, TOKEN_FONT_SIZE);
        emit_glyphs(&quads, text_color, content_z, &mut primitives, &mut payloads);

        if desc.removable {
            let cx = pill_rect.origin.x + (pill_rect.width() - 10.0).max(4.0);
            let cy = pill_rect.origin.y + pill_rect.height() * 0.5;
            let half = 2.5;
            curve_stroke(
                [cx - half, cy - half],
                [cx + half, cy + half],
                CLOSE_STROKE_WIDTH,
                text_color,
                content_z,
                &mut primitives,
                &mut payloads,
            );
            curve_stroke(
                [cx + half, cy - half],
                [cx - half, cy + half],
                CLOSE_STROKE_WIDTH,
                text_color,
                content_z,
                &mut primitives,
                &mut payloads,
            );
        }
    }

    let focus_visual = (state.focus_visible && !disabled)
        .then(|| crate::FocusVisualSpec::standard(desc.rect, CONTAINER_RADIUS));

    WidgetOutput {
        primitives,
        payloads,
        hit: (!disabled).then(|| {
            HitRegion::new(node, CONTROL_LAYER, u32::from(base_z), desc.rect)
                .with_shape(Shape::Rounded {
                    radii: [CONTAINER_RADIUS; 4],
                    corner_n: 2.0,
                })
                .with_cursor(CursorKind::Pointer)
        }),
        a11y: Some(
            A11yNode::new(Role::List, "Token list", desc.rect)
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
    use unbound_theme::Token;

    use crate::token_view::{emit_token_view, TokenViewDesc};
    use crate::{ControlState, PointerPhase};

    #[test]
    fn default_parity_has_three_tokens_with_first_selected() {
        let desc = TokenViewDesc::default_parity(Rect::new(0.0, 0.0, 220.0, 36.0));
        assert_eq!(desc.tokens, vec!["Rust", "WinUI", "GPU"]);
        assert_eq!(desc.selected_index, Some(0));
        let output = emit_token_view(1, &desc, ControlState::default());
        assert_eq!(
            output.primitives[1].fill_token_or_uv,
            u32::from(Token::PRIMARY_SOFT.raw())
        );
    }

    #[test]
    fn primitive_count_is_constant_across_24_states() {
        let desc = TokenViewDesc::default_parity(Rect::new(0.0, 0.0, 220.0, 36.0));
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
                        counts.push(emit_token_view(1, &desc, state).primitives.len());
                    }
                }
            }
        }
        assert_eq!(counts.len(), 24);
        assert!(counts.windows(2).all(|w| w[0] == w[1]), "{counts:?}");
    }
}
