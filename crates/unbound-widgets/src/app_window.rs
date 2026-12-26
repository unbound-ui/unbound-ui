
use accesskit::Role;
use unbound_a11y::A11yNode;
use unbound_input::{HitRegion, Shape};
use unbound_math::{Rect, Vec2};
use unbound_text::GlyphQuad;
use unbound_theme::Token;

use crate::primitive::{glyphs as emit_glyphs, outlined, surface};
use crate::switch::CONTROL_LAYER;
use crate::{ControlState, PointerPhase, WidgetOutput};

const WINDOW_RADIUS: f32 = 8.0;
const INNER_RADIUS: f32 = 4.0;
const SHARP_RADIUS: f32 = 0.0;
const CHROME_HEIGHT: f32 = 28.0;
const CAPTION_SIZE: f32 = 14.0;
const TITLE_FONT_SIZE: f32 = 12.0;
const BODY_FONT_SIZE: f32 = 12.0;

#[derive(Clone, Debug, PartialEq)]
pub struct AppWindowDesc {
    pub rect: Rect,
    pub title: String,
    pub client_label: String,
    pub z: f32,
}

impl AppWindowDesc {
    #[must_use]
    pub fn new(rect: Rect, title: impl Into<String>, client_label: impl Into<String>) -> Self {
        Self {
            rect,
            title: title.into(),
            client_label: client_label.into(),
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
        Self::new(rect, "AppWindow", "Host Client Area")
    }
}

fn z_to_u16(z: f32) -> u16 {
    z.clamp(0.0, f32::from(u16::MAX)) as u16
}

#[must_use]
pub fn emit_app_window(node: u64, desc: &AppWindowDesc, state: ControlState) -> WidgetOutput {
    emit_app_window_with_shaper(node, desc, state, |_, _, _| Vec::new())
}

#[must_use]
pub fn emit_app_window_with_shaper<F: FnMut(&str, Vec2, f32) -> Vec<GlyphQuad>>(
    node: u64,
    desc: &AppWindowDesc,
    state: ControlState,
    mut shape: F,
) -> WidgetOutput {
    let base_z = z_to_u16(desc.z);
    let disabled = state.disabled;
    let hovered = !disabled && state.phase == PointerPhase::Hovered;
    let pressed = !disabled && state.phase == PointerPhase::Pressed;

    let frame_bg = if disabled {
        Token::CONTROL_DISABLED_BG
    } else {
        Token::CARD_BG
    };
    let frame_border = if disabled {
        Token::CONTROL_DISABLED_BORDER
    } else if state.selected {
        Token::PRIMARY
    } else if hovered || pressed {
        Token::INPUT_BORDER_HOVER
    } else {
        Token::CARD_BORDER
    };
    let chrome_bg = if disabled {
        Token::CONTROL_DISABLED_BG
    } else {
        Token::SURFACE_RAISED
    };
    let divider_color = if disabled {
        Token::CONTROL_DISABLED_BORDER
    } else {
        Token::DIVIDER
    };
    let slot_bg = if disabled {
        Token::CONTROL_DISABLED_BORDER
    } else {
        Token::CONTROL_FILL
    };
    let close_bg = if disabled {
        Token::CONTROL_DISABLED_BORDER
    } else if hovered || pressed {
        Token::ERROR
    } else {
        Token::ERROR_SOFT
    };
    let client_bg = if disabled {
        Token::CONTROL_DISABLED_BG
    } else {
        Token::WORKSPACE_SURFACE
    };
    let title_color = if disabled {
        Token::TEXT_DISABLED
    } else {
        Token::TEXT_PRIMARY
    };
    let body_color = if disabled {
        Token::TEXT_DISABLED
    } else {
        Token::TEXT_SECONDARY
    };

    let mut primitives = Vec::with_capacity(8);
    let mut payloads = Vec::new();

    primitives.push(outlined(
        desc.rect,
        WINDOW_RADIUS,
        frame_bg,
        frame_border,
        1.0,
        4.0,
        base_z,
    ));

    let chrome_h = CHROME_HEIGHT.min(desc.rect.height());
    let layer_z = base_z.saturating_add(1);
    let text_z = base_z.saturating_add(2);

    primitives.push(surface(
        Rect::new(
            desc.rect.origin.x + 1.0,
            desc.rect.origin.y + 1.0,
            (desc.rect.width() - 2.0).max(0.0),
            (chrome_h - 1.0).max(0.0),
        ),
        SHARP_RADIUS,
        chrome_bg,
        layer_z,
    ));
    primitives.push(surface(
        Rect::new(
            desc.rect.origin.x + 1.0,
            desc.rect.origin.y + chrome_h,
            (desc.rect.width() - 2.0).max(0.0),
            1.0,
        ),
        SHARP_RADIUS,
        divider_color,
        layer_z,
    ));

    let btn_y = desc.rect.origin.y + (chrome_h - CAPTION_SIZE).max(0.0) * 0.5;
    let right_x = desc.rect.origin.x + desc.rect.width() - 8.0;
    let close_rect = Rect::new(right_x - CAPTION_SIZE, btn_y, CAPTION_SIZE, CAPTION_SIZE);
    let max_rect = Rect::new(
        close_rect.origin.x - 4.0 - CAPTION_SIZE,
        btn_y,
        CAPTION_SIZE,
        CAPTION_SIZE,
    );
    let min_rect = Rect::new(
        max_rect.origin.x - 4.0 - CAPTION_SIZE,
        btn_y,
        CAPTION_SIZE,
        CAPTION_SIZE,
    );
    primitives.push(surface(min_rect, INNER_RADIUS, slot_bg, text_z));
    primitives.push(surface(max_rect, INNER_RADIUS, slot_bg, text_z));
    primitives.push(surface(close_rect, INNER_RADIUS, close_bg, text_z));

    let title_origin = Vec2::new(
        desc.rect.origin.x + 10.0,
        desc.rect.origin.y + (chrome_h - TITLE_FONT_SIZE).max(0.0) * 0.5,
    );
    let title_quads = shape(&desc.title, title_origin, TITLE_FONT_SIZE);
    emit_glyphs(
        &title_quads,
        title_color,
        text_z,
        &mut primitives,
        &mut payloads,
    );

    let client_y = desc.rect.origin.y + chrome_h + 6.0;
    let client_rect = Rect::new(
        desc.rect.origin.x + 6.0,
        client_y,
        (desc.rect.width() - 12.0).max(0.0),
        (desc.rect.origin.y + desc.rect.height() - 6.0 - client_y).max(0.0),
    );
    primitives.push(surface(client_rect, INNER_RADIUS, client_bg, layer_z));

    let body_origin = Vec2::new(
        client_rect.origin.x + 8.0,
        client_rect.origin.y + (client_rect.height() - BODY_FONT_SIZE).max(0.0) * 0.5,
    );
    let body_quads = shape(&desc.client_label, body_origin, BODY_FONT_SIZE);
    emit_glyphs(
        &body_quads,
        body_color,
        text_z,
        &mut primitives,
        &mut payloads,
    );

    let focus_visual = (state.focus_visible && !disabled)
        .then(|| crate::FocusVisualSpec::standard(desc.rect, WINDOW_RADIUS));

    WidgetOutput {
        primitives,
        payloads,
        hit: (!disabled).then(|| {
            HitRegion::new(node, CONTROL_LAYER, u32::from(base_z), desc.rect).with_shape(
                Shape::Rounded {
                    radii: [WINDOW_RADIUS; 4],
                    corner_n: 2.0,
                },
            )
        }),
        a11y: Some(A11yNode::new(Role::Window, desc.title.clone(), desc.rect).disabled(disabled)),
        focusable: !disabled,
        focus_visual,
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use unbound_math::Rect;

    use crate::app_window::{emit_app_window, AppWindowDesc};
    use crate::{ControlState, PointerPhase};

    #[test]
    fn default_parity_sets_window_title_and_client_label() {
        let desc = AppWindowDesc::default_parity(Rect::new(0.0, 0.0, 260.0, 148.0));
        assert_eq!(desc.title, "AppWindow");
        assert_eq!(desc.client_label, "Host Client Area");
    }

    #[test]
    fn primitive_count_is_constant_across_24_states() {
        let desc = AppWindowDesc::default_parity(Rect::new(0.0, 0.0, 260.0, 148.0));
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
                        counts.push(emit_app_window(1, &desc, state).primitives.len());
                    }
                }
            }
        }
        assert_eq!(counts.len(), 24);
        assert!(counts.windows(2).all(|w| w[0] == w[1]), "{counts:?}");
    }
}
