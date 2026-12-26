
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
const SLOT_RADIUS: f32 = 4.0;
const BAR_RADIUS: f32 = 0.0;
const PANEL_PADDING: f32 = 8.0;
const FOOTER_HEIGHT: f32 = 24.0;
const PROGRESS_HEIGHT: f32 = 4.0;
const CACHE_BADGE_SIZE: f32 = 8.0;
const SOURCE_FONT_SIZE: f32 = 12.0;

#[derive(Clone, Debug, PartialEq)]
pub struct ImageExDesc {
    pub rect: Rect,
    pub source: String,
    pub progress: f32,
    pub cached: bool,
    pub z: f32,
}

impl ImageExDesc {
    #[must_use]
    pub fn new(rect: Rect, source: impl Into<String>) -> Self {
        Self {
            rect,
            source: source.into(),
            progress: 0.65,
            cached: true,
            z: 100.0,
        }
    }

    #[must_use]
    pub fn with_progress(mut self, progress: f32) -> Self {
        self.progress = progress.clamp(0.0, 1.0);
        self
    }

    #[must_use]
    pub fn with_cached(mut self, cached: bool) -> Self {
        self.cached = cached;
        self
    }

    #[must_use]
    pub fn with_z(mut self, z: f32) -> Self {
        self.z = z;
        self
    }

    #[must_use]
    pub fn default_parity(rect: Rect) -> Self {
        Self::new(rect, "cover.png")
            .with_progress(0.65)
            .with_cached(true)
    }
}

fn z_to_u16(z: f32) -> u16 {
    z.clamp(0.0, f32::from(u16::MAX)) as u16
}

#[must_use]
pub fn emit_image_ex(node: u64, desc: &ImageExDesc, state: ControlState) -> WidgetOutput {
    emit_image_ex_with_shaper(node, desc, state, |_, _, _| Vec::new())
}

#[must_use]
pub fn emit_image_ex_with_shaper<F: FnMut(&str, Vec2, f32) -> Vec<GlyphQuad>>(
    node: u64,
    desc: &ImageExDesc,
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
    let preview_bg = if disabled {
        Token::CONTROL_DISABLED_BG
    } else if pressed {
        Token::PRESSED
    } else if hovered {
        Token::CONTROL_HOVER
    } else {
        Token::SURFACE_SUNKEN
    };
    let preview_border = if disabled {
        Token::CONTROL_DISABLED_BORDER
    } else {
        Token::CONTROL_STROKE
    };
    let accent_band = if disabled {
        Token::CONTROL_DISABLED_THUMB
    } else if state.selected {
        Token::PRIMARY
    } else {
        Token::PRIMARY_SOFT
    };
    let cache_color = if disabled {
        Token::CONTROL_DISABLED_THUMB
    } else if desc.cached {
        Token::SUCCESS
    } else {
        Token::WARNING
    };
    let track_color = if disabled {
        Token::SLIDER_TRACK_DISABLED
    } else {
        Token::CONTROL_TRACK
    };
    let fill_color = if disabled {
        Token::SLIDER_FILL_DISABLED
    } else {
        Token::PRIMARY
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

    let preview_h = (inner_h - FOOTER_HEIGHT - 4.0).max(0.0);
    let preview_rect = Rect::new(inner_x, inner_y, inner_w, preview_h);
    let horizon_rect = Rect::new(
        preview_rect.origin.x + 8.0,
        preview_rect.origin.y + (preview_h * 0.56),
        (preview_rect.width() - 16.0).max(0.0),
        (preview_h * 0.28).max(0.0),
    );
    let cache_rect = Rect::new(
        preview_rect.origin.x + (preview_rect.width() - CACHE_BADGE_SIZE - 6.0).max(0.0),
        preview_rect.origin.y + 6.0,
        CACHE_BADGE_SIZE,
        CACHE_BADGE_SIZE,
    );

    let footer_y = inner_y + preview_h + 4.0;
    let progress = desc.progress.clamp(0.0, 1.0);
    let track_y = footer_y + (FOOTER_HEIGHT - PROGRESS_HEIGHT).max(0.0);
    let track_rect = Rect::new(inner_x, track_y, inner_w, PROGRESS_HEIGHT);
    let fill_rect = Rect::new(inner_x, track_y, inner_w * progress, PROGRESS_HEIGHT);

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
    primitives.push(outlined(
        preview_rect,
        SLOT_RADIUS,
        preview_bg,
        preview_border,
        1.0,
        0.0,
        base_z.saturating_add(1),
    ));
    primitives.push(surface(
        horizon_rect,
        BAR_RADIUS,
        accent_band,
        base_z.saturating_add(2),
    ));
    primitives.push(surface(
        cache_rect,
        CACHE_BADGE_SIZE * 0.5,
        cache_color,
        base_z.saturating_add(2),
    ));
    primitives.push(surface(
        track_rect,
        BAR_RADIUS,
        track_color,
        base_z.saturating_add(2),
    ));
    primitives.push(surface(
        fill_rect,
        BAR_RADIUS,
        fill_color,
        base_z.saturating_add(3),
    ));

    let label_origin = Vec2::new(inner_x, footer_y + 2.0);
    let quads = shape(&desc.source, label_origin, SOURCE_FONT_SIZE);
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
        a11y: Some(A11yNode::new(Role::Image, desc.source.clone(), desc.rect).disabled(disabled)),
        focusable: !disabled,
        focus_visual,
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use unbound_math::Rect;

    use crate::image_ex::{emit_image_ex, ImageExDesc};
    use crate::{ControlState, PointerPhase};

    #[test]
    fn default_parity_sets_cover_source_and_clamps_progress() {
        let desc = ImageExDesc::default_parity(Rect::new(0.0, 0.0, 180.0, 96.0));
        assert_eq!(desc.source, "cover.png");
        assert!(desc.cached);
        let clamped = desc.clone().with_progress(1.5);
        assert_eq!(clamped.progress, 1.0);
    }

    #[test]
    fn primitive_count_is_constant_across_24_states() {
        let desc = ImageExDesc::default_parity(Rect::new(0.0, 0.0, 180.0, 96.0));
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
                        counts.push(emit_image_ex(1, &desc, state).primitives.len());
                    }
                }
            }
        }
        assert_eq!(counts.len(), 24);
        assert!(counts.windows(2).all(|w| w[0] == w[1]), "{counts:?}");
    }
}
