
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
const CHILD_RADIUS: f32 = 4.0;
const CHILD_FONT_SIZE: f32 = 12.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RelativeAnchor {
    TopLeft,
    RightOf(usize),
    Below(usize),
    AlignRight,
    AlignBottom,
}

#[derive(Clone, Debug, PartialEq)]
pub struct RelativeChild {
    pub width: f32,
    pub height: f32,
    pub anchor: RelativeAnchor,
    pub gap: f32,
    pub label: String,
}

impl RelativeChild {
    #[must_use]
    pub fn new(
        width: f32,
        height: f32,
        anchor: RelativeAnchor,
        gap: f32,
        label: impl Into<String>,
    ) -> Self {
        Self {
            width: width.max(0.0),
            height: height.max(0.0),
            anchor,
            gap: gap.max(0.0),
            label: label.into(),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct RelativePanelDesc {
    pub rect: Rect,
    pub padding: f32,
    pub children: Vec<RelativeChild>,
    pub z: f32,
}

impl RelativePanelDesc {
    #[must_use]
    pub fn new(rect: Rect) -> Self {
        Self {
            rect,
            padding: 6.0,
            children: Vec::new(),
            z: 100.0,
        }
    }

    #[must_use]
    pub fn with_padding(mut self, padding: f32) -> Self {
        self.padding = padding.max(0.0);
        self
    }

    #[must_use]
    pub fn with_children(mut self, children: Vec<RelativeChild>) -> Self {
        self.children = children;
        self
    }

    #[must_use]
    pub fn add_child(mut self, child: RelativeChild) -> Self {
        self.children.push(child);
        self
    }

    #[must_use]
    pub fn with_z(mut self, z: f32) -> Self {
        self.z = z;
        self
    }

    #[must_use]
    pub fn default_parity(rect: Rect) -> Self {
        Self::new(rect).with_padding(6.0).with_children(vec![
            RelativeChild::new(64.0, 28.0, RelativeAnchor::TopLeft, 0.0, "Anchor"),
            RelativeChild::new(72.0, 28.0, RelativeAnchor::RightOf(0), 6.0, "RightOf"),
            RelativeChild::new(142.0, 28.0, RelativeAnchor::Below(0), 6.0, "Below"),
        ])
    }
}

#[must_use]
pub fn solve_relative_children(desc: &RelativePanelDesc) -> Vec<Rect> {
    let pad = desc.padding.max(0.0);
    let inner_x = desc.rect.origin.x + pad;
    let inner_y = desc.rect.origin.y + pad;
    let inner_right = (desc.rect.max().x - pad).max(inner_x);
    let inner_bottom = (desc.rect.max().y - pad).max(inner_y);

    let mut resolved: Vec<Rect> = Vec::with_capacity(desc.children.len());
    for child in &desc.children {
        let w = child.width.max(0.0);
        let h = child.height.max(0.0);
        let gap = child.gap.max(0.0);

        let (x, y) = match child.anchor {
            RelativeAnchor::TopLeft => (inner_x, inner_y),
            RelativeAnchor::RightOf(target) => match resolved.get(target) {
                Some(anchor_rect) => (anchor_rect.max().x + gap, anchor_rect.origin.y),
                None => (inner_x, inner_y),
            },
            RelativeAnchor::Below(target) => match resolved.get(target) {
                Some(anchor_rect) => (anchor_rect.origin.x, anchor_rect.max().y + gap),
                None => (inner_x, inner_y),
            },
            RelativeAnchor::AlignRight => ((inner_right - w).max(inner_x), inner_y),
            RelativeAnchor::AlignBottom => (inner_x, (inner_bottom - h).max(inner_y)),
        };

        resolved.push(Rect::new(x, y, w, h));
    }
    resolved
}

fn z_to_u16(z: f32) -> u16 {
    z.clamp(0.0, f32::from(u16::MAX)) as u16
}

#[must_use]
pub fn emit_relative_panel(
    node: u64,
    desc: &RelativePanelDesc,
    state: ControlState,
) -> WidgetOutput {
    emit_relative_panel_with_shaper(node, desc, state, |_, _, _| Vec::new())
}

#[must_use]
pub fn emit_relative_panel_with_shaper<F: FnMut(&str, Vec2, f32) -> Vec<GlyphQuad>>(
    node: u64,
    desc: &RelativePanelDesc,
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

    let child_bg = if disabled {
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
    let child_border = if disabled {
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

    let child_rects = solve_relative_children(desc);
    let mut primitives = Vec::with_capacity(2 + child_rects.len());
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

    let child_z = base_z.saturating_add(1);
    let text_z = base_z.saturating_add(2);
    for (child, rect) in desc.children.iter().zip(child_rects.iter()) {
        primitives.push(outlined(
            *rect,
            CHILD_RADIUS,
            child_bg,
            child_border,
            1.0,
            0.0,
            child_z,
        ));
        let origin = Vec2::new(
            rect.origin.x + 6.0,
            rect.origin.y + (rect.height() - CHILD_FONT_SIZE).max(0.0) * 0.5,
        );
        let quads = shape(&child.label, origin, CHILD_FONT_SIZE);
        emit_glyphs(&quads, text_color, text_z, &mut primitives, &mut payloads);
    }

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
        a11y: Some(A11yNode::new(Role::Group, "RelativePanel", desc.rect).disabled(disabled)),
        focusable: !disabled,
        focus_visual,
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use unbound_math::Rect;

    use crate::relative_panel::{
        emit_relative_panel, solve_relative_children, RelativePanelDesc,
    };
    use crate::{ControlState, PointerPhase};

    #[test]
    fn default_parity_places_right_of_and_below_anchor() {
        let desc = RelativePanelDesc::default_parity(Rect::new(0.0, 0.0, 200.0, 100.0));
        let rects = solve_relative_children(&desc);
        assert_eq!(rects.len(), 3);
        assert_eq!(rects[0].origin.x, 6.0);
        assert_eq!(rects[0].origin.y, 6.0);
        assert_eq!(rects[1].origin.x, 6.0 + 64.0 + 6.0);
        assert_eq!(rects[1].origin.y, 6.0);
        assert_eq!(rects[2].origin.x, 6.0);
        assert_eq!(rects[2].origin.y, 6.0 + 28.0 + 6.0);
    }

    #[test]
    fn primitive_count_is_constant_across_24_states() {
        let desc = RelativePanelDesc::default_parity(Rect::new(0.0, 0.0, 200.0, 100.0));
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
                        counts.push(emit_relative_panel(1, &desc, state).primitives.len());
                    }
                }
            }
        }
        assert_eq!(counts.len(), 24);
        assert!(counts.windows(2).all(|w| w[0] == w[1]), "{counts:?}");
    }
}
