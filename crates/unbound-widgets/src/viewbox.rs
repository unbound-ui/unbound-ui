
use accesskit::Role;
use unbound_a11y::A11yNode;
use unbound_input::{HitRegion, Shape};
use unbound_math::{Rect, Vec2};
use unbound_text::GlyphQuad;
use unbound_theme::Token;

use crate::primitive::{glyphs as emit_glyphs, outlined};
use crate::switch::CONTROL_LAYER;
use crate::{ControlState, PointerPhase, WidgetOutput};

const PANEL_RADIUS: f32 = 8.0;
const CONTENT_RADIUS: f32 = 4.0;
const LABEL_FONT_SIZE: f32 = 12.0;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ViewboxStretch {
    None,
    Fill,
    #[default]
    Uniform,
    UniformToFill,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ViewboxDesc {
    pub rect: Rect,
    pub content_size: Vec2,
    pub stretch: ViewboxStretch,
    pub label: String,
    pub z: f32,
}

impl ViewboxDesc {
    #[must_use]
    pub fn new(rect: Rect, content_size: Vec2) -> Self {
        Self {
            rect,
            content_size,
            stretch: ViewboxStretch::Uniform,
            label: String::new(),
            z: 100.0,
        }
    }

    #[must_use]
    pub fn with_stretch(mut self, stretch: ViewboxStretch) -> Self {
        self.stretch = stretch;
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
        Self::new(rect, Vec2::new(90.0, 36.0))
            .with_stretch(ViewboxStretch::Uniform)
            .with_label("Scaled")
    }
}

#[must_use]
pub fn solve_viewbox_content_rect(desc: &ViewboxDesc) -> Rect {
    let cw = desc.content_size.x;
    let ch = desc.content_size.y;
    let rw = desc.rect.width();
    let rh = desc.rect.height();

    if cw <= 0.0 || ch <= 0.0 || rw <= 0.0 || rh <= 0.0 {
        return Rect::new(
            desc.rect.origin.x + rw.max(0.0) * 0.5,
            desc.rect.origin.y + rh.max(0.0) * 0.5,
            0.0,
            0.0,
        );
    }

    let (w, h) = match desc.stretch {
        ViewboxStretch::None => (cw, ch),
        ViewboxStretch::Fill => (rw, rh),
        ViewboxStretch::Uniform => {
            let scale = (rw / cw).min(rh / ch);
            (cw * scale, ch * scale)
        }
        ViewboxStretch::UniformToFill => {
            let scale = (rw / cw).max(rh / ch);
            (cw * scale, ch * scale)
        }
    };

    Rect::new(
        desc.rect.origin.x + (rw - w) * 0.5,
        desc.rect.origin.y + (rh - h) * 0.5,
        w,
        h,
    )
}

fn z_to_u16(z: f32) -> u16 {
    z.clamp(0.0, f32::from(u16::MAX)) as u16
}

#[must_use]
pub fn emit_viewbox(node: u64, desc: &ViewboxDesc, state: ControlState) -> WidgetOutput {
    emit_viewbox_with_shaper(node, desc, state, |_, _, _| Vec::new())
}

#[must_use]
pub fn emit_viewbox_with_shaper<F: FnMut(&str, Vec2, f32) -> Vec<GlyphQuad>>(
    node: u64,
    desc: &ViewboxDesc,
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

    let content_bg = if disabled {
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
    let content_border = if disabled {
        Token::CONTROL_DISABLED_BORDER
    } else if state.selected {
        Token::PRIMARY
    } else {
        Token::CONTROL_STROKE
    };
    let text_color = if disabled {
        Token::TEXT_DISABLED
    } else {
        Token::TEXT_PRIMARY
    };

    let content_rect = solve_viewbox_content_rect(desc);
    let mut primitives = Vec::with_capacity(3);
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
        content_rect,
        CONTENT_RADIUS,
        content_bg,
        content_border,
        1.0,
        0.0,
        base_z.saturating_add(1),
    ));

    let origin = Vec2::new(
        content_rect.origin.x + 8.0,
        content_rect.origin.y + (content_rect.height() - LABEL_FONT_SIZE).max(0.0) * 0.5,
    );
    let quads = shape(&desc.label, origin, LABEL_FONT_SIZE);
    emit_glyphs(
        &quads,
        text_color,
        base_z.saturating_add(2),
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
        a11y: Some(A11yNode::new(Role::Group, "Viewbox", desc.rect).disabled(disabled)),
        focusable: !disabled,
        focus_visual,
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use unbound_math::Rect;

    use crate::viewbox::{emit_viewbox, solve_viewbox_content_rect, ViewboxDesc, ViewboxStretch};
    use crate::{ControlState, PointerPhase};

    #[test]
    fn uniform_stretch_preserves_aspect_ratio_and_centers() {
        let desc = ViewboxDesc::default_parity(Rect::new(0.0, 0.0, 180.0, 100.0));
        let fitted = solve_viewbox_content_rect(&desc);
        assert_eq!(fitted.width(), 180.0);
        assert_eq!(fitted.height(), 72.0);
        assert_eq!(fitted.origin.x, 0.0);
        assert_eq!(fitted.origin.y, 14.0);

        let fill = solve_viewbox_content_rect(&desc.clone().with_stretch(ViewboxStretch::Fill));
        assert_eq!(fill, desc.rect);
    }

    #[test]
    fn primitive_count_is_constant_across_24_states() {
        let desc = ViewboxDesc::default_parity(Rect::new(0.0, 0.0, 180.0, 100.0));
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
                        counts.push(emit_viewbox(1, &desc, state).primitives.len());
                    }
                }
            }
        }
        assert_eq!(counts.len(), 24);
        assert!(counts.windows(2).all(|w| w[0] == w[1]), "{counts:?}");
    }
}
