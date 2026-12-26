
use accesskit::Role;
use unbound_a11y::{A11yAction, A11yNode};
use unbound_input::{CursorKind, HitRegion, Shape};
use unbound_math::{Rect, Vec2};
use unbound_text::GlyphQuad;
use unbound_theme::Token;

use crate::primitive::{curve_stroke, glyphs as emit_glyphs, outlined, surface};
use crate::switch::CONTROL_LAYER;
use crate::{ControlState, PointerPhase, WidgetOutput};

const PANEL_RADIUS: f32 = 8.0;
const CONTROL_RADIUS: f32 = 4.0;
const SHARP_RADIUS: f32 = 0.0;
const TRANSPORT_HEIGHT: f32 = 34.0;
const PLAY_BUTTON_SIZE: f32 = 22.0;
const TRACK_HEIGHT: f32 = 4.0;
const TITLE_FONT_SIZE: f32 = 13.0;

#[derive(Clone, Debug, PartialEq)]
pub struct MediaPlayerElementDesc {
    pub rect: Rect,
    pub title: String,
    pub progress: f32,
    pub z: f32,
}

impl MediaPlayerElementDesc {
    #[must_use]
    pub fn new(rect: Rect, title: impl Into<String>) -> Self {
        Self {
            rect,
            title: title.into(),
            progress: 0.3,
            z: 100.0,
        }
    }

    #[must_use]
    pub fn with_progress(mut self, progress: f32) -> Self {
        self.progress = progress.clamp(0.0, 1.0);
        self
    }

    #[must_use]
    pub fn with_z(mut self, z: f32) -> Self {
        self.z = z;
        self
    }

    #[must_use]
    pub fn default_parity(rect: Rect) -> Self {
        Self::new(rect, "Media Preview").with_progress(0.3)
    }
}

fn z_to_u16(z: f32) -> u16 {
    z.clamp(0.0, f32::from(u16::MAX)) as u16
}

#[must_use]
pub fn emit_media_player_element(
    node: u64,
    desc: &MediaPlayerElementDesc,
    state: ControlState,
) -> WidgetOutput {
    emit_media_player_element_with_shaper(node, desc, state, |_, _, _| Vec::new())
}

#[must_use]
pub fn emit_media_player_element_with_shaper<F: FnMut(&str, Vec2, f32) -> Vec<GlyphQuad>>(
    node: u64,
    desc: &MediaPlayerElementDesc,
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
    let poster_bg = if disabled {
        Token::CONTROL_DISABLED_BG
    } else {
        Token::SURFACE_SUNKEN
    };
    let play_bg = if disabled {
        Token::CONTROL_DISABLED_BG
    } else if pressed {
        Token::PRIMARY_PRESSED
    } else if hovered {
        Token::PRIMARY_HOVER
    } else {
        Token::PRIMARY
    };
    let play_icon = if disabled {
        Token::TEXT_DISABLED
    } else {
        Token::ON_PRIMARY
    };
    let track_bg = if disabled {
        Token::SLIDER_TRACK_DISABLED
    } else {
        Token::CONTROL_TRACK
    };
    let fill_bg = if disabled {
        Token::SLIDER_FILL_DISABLED
    } else {
        Token::PRIMARY
    };
    let divider_color = if disabled {
        Token::CONTROL_DISABLED_BORDER
    } else {
        Token::DIVIDER
    };
    let text_color = if disabled {
        Token::TEXT_DISABLED
    } else {
        Token::TEXT_PRIMARY
    };

    let mut primitives = Vec::with_capacity(11);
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

    let transport_h = TRANSPORT_HEIGHT.min(desc.rect.height());
    let poster_h = (desc.rect.height() - transport_h - 10.0).max(0.0);
    let poster_rect = Rect::new(
        desc.rect.origin.x + 6.0,
        desc.rect.origin.y + 6.0,
        (desc.rect.width() - 12.0).max(0.0),
        poster_h,
    );
    let layer_z = base_z.saturating_add(1);
    let glyph_z = base_z.saturating_add(2);

    primitives.push(surface(poster_rect, CONTROL_RADIUS, poster_bg, layer_z));

    let title_origin = Vec2::new(poster_rect.origin.x + 8.0, poster_rect.origin.y + 6.0);
    let title_quads = shape(&desc.title, title_origin, TITLE_FONT_SIZE);
    emit_glyphs(
        &title_quads,
        text_color,
        glyph_z,
        &mut primitives,
        &mut payloads,
    );

    let cx = poster_rect.origin.x + poster_rect.width() * 0.5;
    let cy = poster_rect.origin.y + poster_rect.height() * 0.5;
    let badge_rect = Rect::new(cx - 14.0, cy - 14.0, 28.0, 28.0);
    primitives.push(surface(badge_rect, PANEL_RADIUS, play_bg, layer_z));

    curve_stroke(
        [cx - 4.0, cy - 5.0],
        [cx + 6.0, cy],
        1.5,
        play_icon,
        glyph_z,
        &mut primitives,
        &mut payloads,
    );
    curve_stroke(
        [cx + 6.0, cy],
        [cx - 4.0, cy + 5.0],
        1.5,
        play_icon,
        glyph_z,
        &mut primitives,
        &mut payloads,
    );
    curve_stroke(
        [cx - 4.0, cy + 5.0],
        [cx - 4.0, cy - 5.0],
        1.5,
        play_icon,
        glyph_z,
        &mut primitives,
        &mut payloads,
    );

    let bar_y = desc.rect.origin.y + desc.rect.height() - transport_h;
    primitives.push(surface(
        Rect::new(
            desc.rect.origin.x + 1.0,
            bar_y,
            (desc.rect.width() - 2.0).max(0.0),
            1.0,
        ),
        SHARP_RADIUS,
        divider_color,
        layer_z,
    ));

    let btn_rect = Rect::new(
        desc.rect.origin.x + 8.0,
        bar_y + (transport_h - PLAY_BUTTON_SIZE).max(0.0) * 0.5,
        PLAY_BUTTON_SIZE,
        PLAY_BUTTON_SIZE,
    );
    primitives.push(outlined(
        btn_rect,
        CONTROL_RADIUS,
        panel_bg,
        panel_border,
        1.0,
        0.0,
        layer_z,
    ));

    let track_x = btn_rect.origin.x + PLAY_BUTTON_SIZE + 8.0;
    let track_w = (desc.rect.origin.x + desc.rect.width() - 10.0 - track_x).max(0.0);
    let track_y = bar_y + (transport_h - TRACK_HEIGHT).max(0.0) * 0.5;
    let track_rect = Rect::new(track_x, track_y, track_w, TRACK_HEIGHT);
    primitives.push(surface(track_rect, CONTROL_RADIUS, track_bg, layer_z));

    let ratio = desc.progress.clamp(0.0, 1.0);
    let fill_rect = Rect::new(track_x, track_y, track_w * ratio, TRACK_HEIGHT);
    primitives.push(surface(fill_rect, CONTROL_RADIUS, fill_bg, glyph_z));

    let focus_visual = (state.focus_visible && !disabled)
        .then(|| crate::FocusVisualSpec::standard(desc.rect, PANEL_RADIUS));

    let player_label = if desc.title.is_empty() {
        "Media player".to_owned()
    } else {
        desc.title.clone()
    };
    let pct = f64::from(ratio * 100.0);
    let mut out = WidgetOutput {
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
        a11y: Some(
            A11yNode::new(Role::Group, player_label, desc.rect)
                .with_value(format!("{pct:.0}%"))
                .disabled(disabled),
        ),
        focusable: !disabled,
        focus_visual,
        ..Default::default()
    };
    let play_key = node ^ 0x4D50_455F_504C;
    let seek_key = node ^ 0x4D50_455F_534B;
    out.sub_a11y.push((
        play_key,
        A11yNode::new(Role::Button, "Play", btn_rect)
            .clickable()
            .disabled(disabled),
    ));
    let mut seek_a11y = A11yNode::new(Role::Slider, "Playback progress", track_rect)
        .clickable()
        .disabled(disabled)
        .with_value(format!("{pct:.0}%"))
        .with_numeric_value(pct)
        .with_numeric_range(0.0, 100.0, Some(5.0));
    seek_a11y.actions.insert(A11yAction::Increment);
    seek_a11y.actions.insert(A11yAction::Decrement);
    seek_a11y.actions.insert(A11yAction::SetValue);
    out.sub_a11y.push((seek_key, seek_a11y));
    out
}

#[cfg(test)]
mod tests {
    use unbound_math::Rect;

    use crate::media_player_element::{emit_media_player_element, MediaPlayerElementDesc};
    use crate::{ControlState, PointerPhase};

    #[test]
    fn default_parity_sets_thirty_percent_progress() {
        let desc = MediaPlayerElementDesc::default_parity(Rect::new(0.0, 0.0, 260.0, 148.0));
        assert_eq!(desc.title, "Media Preview");
        assert!((desc.progress - 0.3).abs() < f32::EPSILON);
    }

    #[test]
    fn primitive_count_is_constant_across_24_states() {
        let desc = MediaPlayerElementDesc::default_parity(Rect::new(0.0, 0.0, 260.0, 148.0));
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
                        counts.push(emit_media_player_element(1, &desc, state).primitives.len());
                    }
                }
            }
        }
        assert_eq!(counts.len(), 24);
        assert!(counts.windows(2).all(|w| w[0] == w[1]), "{counts:?}");
    }
}
