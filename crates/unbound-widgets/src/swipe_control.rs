
use accesskit::Role;
use unbound_a11y::A11yNode;
use unbound_input::{CursorKind, HitRegion, Shape};
use unbound_math::Rect;
use unbound_text::GlyphQuad;
use unbound_theme::Token;

use crate::primitive::{glyphs as emit_glyphs, outlined, surface};
use crate::switch::CONTROL_LAYER;
use crate::{ControlState, PointerPhase, WidgetOutput};

pub const SWIPE_ACTION_WIDTH: f32 = 96.0;
pub const SWIPE_RADIUS: f32 = 8.0;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SwipeSide {
    #[default]
    Closed,
    Left,
    Right,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SwipeControlDesc {
    pub rect: Rect,
    pub left_label: Option<String>,
    pub right_label: Option<String>,
    pub side: SwipeSide,
    pub radius: f32,
    pub disabled: bool,
    pub z: u16,
}

impl SwipeControlDesc {
    #[must_use]
    pub fn new(rect: Rect) -> Self {
        Self {
            rect,
            left_label: Some("Delete".to_owned()),
            right_label: Some("Archive".to_owned()),
            side: SwipeSide::Closed,
            radius: SWIPE_RADIUS,
            disabled: false,
            z: 712,
        }
    }

    #[must_use]
    pub fn with_left(mut self, label: impl Into<String>) -> Self {
        self.left_label = Some(label.into());
        self
    }

    #[must_use]
    pub fn with_right(mut self, label: impl Into<String>) -> Self {
        self.right_label = Some(label.into());
        self
    }

    #[must_use]
    pub fn side(mut self, side: SwipeSide) -> Self {
        self.side = side;
        self
    }

    #[must_use]
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    #[must_use]
    pub fn left_rect(&self) -> Rect {
        let width = SWIPE_ACTION_WIDTH.min(self.rect.width() * 0.5);
        Rect::new(
            self.rect.origin.x,
            self.rect.origin.y,
            width.max(0.0),
            self.rect.height(),
        )
    }

    #[must_use]
    pub fn right_rect(&self) -> Rect {
        let width = SWIPE_ACTION_WIDTH.min(self.rect.width() * 0.5);
        Rect::new(
            self.rect.max().x - width.max(0.0),
            self.rect.origin.y,
            width.max(0.0),
            self.rect.height(),
        )
    }

    #[must_use]
    pub fn content_rect(&self) -> Rect {
        let offset = match self.side {
            SwipeSide::Closed => 0.0,
            SwipeSide::Left => -self.left_rect().width(),
            SwipeSide::Right => self.right_rect().width(),
        };
        Rect::new(
            self.rect.origin.x + offset,
            self.rect.origin.y,
            self.rect.width(),
            self.rect.height(),
        )
    }
}

#[must_use]
pub fn emit_swipe_control(
    node: u64,
    desc: &SwipeControlDesc,
    control: ControlState,
    content_glyphs: &mut [GlyphQuad],
) -> WidgetOutput {
    let rect = desc.rect;
    let z = desc.z;
    let disabled = control.disabled || desc.disabled;
    let hovered = !disabled && control.phase == PointerPhase::Hovered;

    let mut primitives = Vec::with_capacity(4 + content_glyphs.len());
    let mut payloads = Vec::with_capacity(content_glyphs.len());

    let action_fill = if disabled {
        Token::CONTROL_DISABLED_BG
    } else if hovered {
        Token::CONTROL_HOVER
    } else {
        Token::SURFACE_SUNKEN
    };

    primitives.push(surface(desc.left_rect(), 0.0, action_fill, z));
    primitives.push(surface(desc.right_rect(), 0.0, action_fill, z));
    primitives.push(outlined(
        desc.content_rect(),
        desc.radius,
        if disabled {
            Token::CONTROL_DISABLED_BG
        } else {
            Token::CARD_BG
        },
        if disabled {
            Token::CONTROL_DISABLED_BORDER
        } else if hovered {
            Token::INPUT_BORDER_HOVER
        } else {
            Token::CARD_BORDER
        },
        1.0,
        2.0,
        z + 1,
    ));
    emit_glyphs(
        content_glyphs,
        if disabled {
            Token::TEXT_DISABLED
        } else {
            Token::TEXT_PRIMARY
        },
        z + 2,
        &mut primitives,
        &mut payloads,
    );
    let focus_visual = (control.focus_visible && !disabled)
        .then(|| crate::FocusVisualSpec::standard(rect, desc.radius));

    WidgetOutput {
        primitives,
        payloads,
        hit: (!disabled).then(|| {
            HitRegion::new(node, CONTROL_LAYER, u32::from(z), rect)
                .with_shape(Shape::Rounded {
                    radii: [desc.radius; 4],
                    corner_n: 2.0,
                })
                .with_cursor(CursorKind::Pointer)
        }),
        a11y: Some(
            A11yNode::new(Role::Group, "Swipe control", rect)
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
    use super::*;

    fn desc() -> SwipeControlDesc {
        SwipeControlDesc::new(Rect::new(0.0, 0.0, 320.0, 48.0))
    }

    #[test]
    fn action_slots_sit_on_both_edges() {
        let d = desc();
        assert_eq!(d.left_rect().origin.x, d.rect.origin.x);
        assert_eq!(d.right_rect().max().x, d.rect.max().x);
        assert!(d.left_rect().max().x <= d.right_rect().origin.x);
    }

    #[test]
    fn revealing_left_shifts_the_content_left() {
        let d = desc().side(SwipeSide::Left);
        assert_eq!(
            d.content_rect().origin.x,
            d.rect.origin.x - d.left_rect().width()
        );
    }

    #[test]
    fn hovering_changes_the_content_border() {
        let d = desc();
        let idle = emit_swipe_control(1, &d, ControlState::default(), &mut []);
        let hovered = emit_swipe_control(
            1,
            &d,
            ControlState {
                phase: PointerPhase::Hovered,
                ..ControlState::default()
            },
            &mut [],
        );
        assert_ne!(
            idle.primitives[2].border_token_or_tex,
            hovered.primitives[2].border_token_or_tex
        );
    }

    #[test]
    fn the_primitive_count_is_constant_across_states() {
        let d = desc().side(SwipeSide::Right);
        let mut counts = Vec::new();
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
                        counts.push(emit_swipe_control(1, &d, state, &mut []).primitives.len());
                    }
                }
            }
        }
        assert!(
            counts.windows(2).all(|pair| pair[0] == pair[1]),
            "{counts:?}"
        );
    }
}
