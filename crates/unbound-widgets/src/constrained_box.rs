
use accesskit::Role;
use unbound_a11y::A11yNode;
use unbound_input::{HitRegion, Shape};
use unbound_math::{Rect, Vec2};
use unbound_text::GlyphQuad;
use unbound_theme::Token;

use crate::primitive::{glyphs as emit_glyphs, outlined};
use crate::switch::CONTROL_LAYER;
use crate::{ControlState, PointerPhase, WidgetOutput};

const OUTER_RADIUS: f32 = 6.0;
const INNER_RADIUS: f32 = 4.0;
const LABEL_FONT_SIZE: f32 = 12.0;

#[derive(Clone, Debug, PartialEq)]
pub struct ConstrainedBoxDesc {
    pub rect: Rect,
    pub aspect_ratio: f32,
    pub scale_x: f32,
    pub scale_y: f32,
    pub multiple_x: f32,
    pub multiple_y: f32,
    pub content_label: String,
    pub label: String,
    pub z: f32,
}

impl ConstrainedBoxDesc {
    #[must_use]
    pub fn new(rect: Rect, aspect_ratio: f32) -> Self {
        Self {
            rect,
            aspect_ratio,
            scale_x: 1.0,
            scale_y: 1.0,
            multiple_x: 0.0,
            multiple_y: 0.0,
            content_label: "16:9".to_owned(),
            label: "ConstrainedBox".to_owned(),
            z: 711.0,
        }
    }

    #[must_use]
    pub const fn with_scale(mut self, scale_x: f32, scale_y: f32) -> Self {
        self.scale_x = scale_x;
        self.scale_y = scale_y;
        self
    }

    #[must_use]
    pub const fn with_multiples(mut self, multiple_x: f32, multiple_y: f32) -> Self {
        self.multiple_x = multiple_x;
        self.multiple_y = multiple_y;
        self
    }

    #[must_use]
    pub fn with_content_label(mut self, text: impl Into<String>) -> Self {
        self.content_label = text.into();
        self
    }

    #[must_use]
    pub fn default_parity(rect: Rect) -> Self {
        Self::new(rect, 16.0 / 9.0).with_content_label("16:9")
    }
}

#[must_use]
pub fn solve_constrained_rect(desc: &ConstrainedBoxDesc) -> Rect {
    let mut w = (desc.rect.width() * desc.scale_x.clamp(0.0, 1.0)).max(0.0);
    let mut h = (desc.rect.height() * desc.scale_y.clamp(0.0, 1.0)).max(0.0);

    if desc.multiple_x > 0.0 {
        w = (w / desc.multiple_x).floor() * desc.multiple_x;
    }
    if desc.multiple_y > 0.0 {
        h = (h / desc.multiple_y).floor() * desc.multiple_y;
    }
    if desc.aspect_ratio > 0.0 && w > 0.0 && h > 0.0 {
        let current = w / h;
        if current > desc.aspect_ratio {
            w = h * desc.aspect_ratio;
        } else {
            h = w / desc.aspect_ratio;
        }
    }

    let x = desc.rect.origin.x + (desc.rect.width() - w) * 0.5;
    let y = desc.rect.origin.y + (desc.rect.height() - h) * 0.5;
    Rect::new(x, y, w.max(0.0), h.max(0.0))
}

fn z_to_u16(z: f32) -> u16 {
    z.clamp(0.0, f32::from(u16::MAX)) as u16
}

#[must_use]
pub fn emit_constrained_box(
    node: u64,
    desc: &ConstrainedBoxDesc,
    state: ControlState,
) -> WidgetOutput {
    emit_constrained_box_with_shaper(node, desc, state, |_, _, _| Vec::new())
}

#[must_use]
pub fn emit_constrained_box_with_shaper<F: FnMut(&str, Vec2, f32) -> Vec<GlyphQuad>>(
    node: u64,
    desc: &ConstrainedBoxDesc,
    state: ControlState,
    mut shape: F,
) -> WidgetOutput {
    let base_z = z_to_u16(desc.z);
    let disabled = state.disabled;
    let hovered = !disabled && state.phase == PointerPhase::Hovered;
    let pressed = !disabled && state.phase == PointerPhase::Pressed;

    let inner_bg = if disabled {
        Token::CONTROL_DISABLED_BG
    } else if state.selected {
        Token::PRIMARY_SOFT
    } else if pressed {
        Token::PRESSED
    } else if hovered {
        Token::CONTROL_HOVER
    } else {
        Token::CARD_BG
    };
    let inner_border = if disabled {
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

    let inner = solve_constrained_rect(desc);
    let mut primitives = Vec::with_capacity(4);
    let mut payloads = Vec::new();

    primitives.push(outlined(
        inner,
        INNER_RADIUS,
        inner_bg,
        inner_border,
        1.0,
        0.0,
        base_z.saturating_add(1),
    ));

    if !desc.content_label.is_empty() && inner.width() > 8.0 && inner.height() > 8.0 {
        let est_w = desc.content_label.chars().count() as f32 * (LABEL_FONT_SIZE * 0.58);
        let tx = inner.origin.x + ((inner.width() - est_w) * 0.5).max(4.0);
        let ty = inner.origin.y + (inner.height() - LABEL_FONT_SIZE) * 0.5;
        let quads = shape(&desc.content_label, Vec2::new(tx, ty), LABEL_FONT_SIZE);
        emit_glyphs(&quads, text_color, base_z.saturating_add(2), &mut primitives, &mut payloads);
    }

    let focus_visual = (state.focus_visible && !disabled)
        .then(|| crate::FocusVisualSpec::standard(desc.rect, OUTER_RADIUS));

    let hit = (!disabled).then(|| {
        HitRegion::new(node, CONTROL_LAYER, u32::from(base_z), desc.rect).with_shape(Shape::Rect)
    });
    let a11y = Some(
        A11yNode::new(Role::Group, desc.label.clone(), desc.rect)
            .disabled(disabled),
    );

    WidgetOutput {
        primitives,
        payloads,
        clips: Vec::new(),
        hit,
        a11y,
        focusable: !disabled,
        focus_visual,
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn constrained_box_enforces_aspect_ratio() {
        let desc = ConstrainedBoxDesc::new(Rect::new(0.0, 0.0, 200.0, 100.0), 16.0 / 9.0);
        let inner = solve_constrained_rect(&desc);
        assert!((inner.height() - 100.0).abs() < 0.01);
        assert!((inner.width() - (100.0 * 16.0 / 9.0)).abs() < 0.05);
    }

    #[test]
    fn constrained_box_stable_shape() {
        let desc = ConstrainedBoxDesc::default_parity(Rect::new(0.0, 0.0, 180.0, 90.0));
        let base = emit_constrained_box(1, &desc, ControlState::default()).primitives.len();
        for st in [
            ControlState { phase: PointerPhase::Hovered, ..Default::default() },
            ControlState { focused: true, ..Default::default() },
            ControlState { disabled: true, ..Default::default() },
        ] {
            assert_eq!(emit_constrained_box(1, &desc, st).primitives.len(), base);
        }
    }
}
