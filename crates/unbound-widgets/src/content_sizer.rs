
use accesskit::Role;
use unbound_a11y::{A11yAction, A11yActions, A11yNode};
use unbound_input::{CursorKind, HitRegion, Shape};
use unbound_math::Rect;
use unbound_theme::Token;

use crate::primitive::surface;
use crate::property_sizer::SizerOrientation;
use crate::switch::CONTROL_LAYER;
use crate::{ControlState, PointerPhase, WidgetOutput};

const THUMB_RADIUS: f32 = 2.0;
const THUMB_THICKNESS: f32 = 4.0;
const THUMB_LENGTH: f32 = 24.0;

#[derive(Clone, Debug, PartialEq)]
pub struct ContentSizerDesc {
    pub rect: Rect,
    pub orientation: SizerOrientation,
    pub target_extent: f32,
    pub min_extent: f32,
    pub max_extent: f32,
    pub is_drag_inverted: bool,
    pub label: String,
    pub z: f32,
}

impl ContentSizerDesc {
    #[must_use]
    pub fn new(rect: Rect) -> Self {
        Self {
            rect,
            orientation: SizerOrientation::Vertical,
            target_extent: 200.0,
            min_extent: 64.0,
            max_extent: 640.0,
            is_drag_inverted: false,
            label: "ContentSizer".to_owned(),
            z: 717.0,
        }
    }

    #[must_use]
    pub const fn with_orientation(mut self, orientation: SizerOrientation) -> Self {
        self.orientation = orientation;
        self
    }

    #[must_use]
    pub const fn with_extent_bounds(mut self, target: f32, min: f32, max: f32) -> Self {
        self.target_extent = target;
        self.min_extent = min;
        self.max_extent = max;
        self
    }

    #[must_use]
    pub const fn with_drag_inverted(mut self, inverted: bool) -> Self {
        self.is_drag_inverted = inverted;
        self
    }

    #[must_use]
    pub fn resized_extent(&self, delta: f32) -> f32 {
        let signed = if self.is_drag_inverted { -delta } else { delta };
        (self.target_extent + signed).clamp(self.min_extent, self.max_extent)
    }

    #[must_use]
    pub fn default_parity(rect: Rect) -> Self {
        Self::new(rect).with_orientation(SizerOrientation::Vertical)
    }
}

fn z_to_u16(z: f32) -> u16 {
    z.clamp(0.0, f32::from(u16::MAX)) as u16
}

#[must_use]
pub fn emit_content_sizer(
    node: u64,
    desc: &ContentSizerDesc,
    state: ControlState,
) -> WidgetOutput {
    let base_z = z_to_u16(desc.z);
    let disabled = state.disabled;
    let hovered = !disabled && state.phase == PointerPhase::Hovered;
    let pressed = !disabled && state.phase == PointerPhase::Pressed;

    let track_bg = if disabled {
        Token::NONE
    } else if pressed {
        Token::PRESSED
    } else if hovered {
        Token::CONTROL_HOVER
    } else {
        Token::NONE
    };
    let thumb_color = if disabled {
        Token::TEXT_DISABLED
    } else if pressed || state.selected {
        Token::PRIMARY
    } else if hovered {
        Token::TEXT_PRIMARY
    } else {
        Token::TEXT_SECONDARY
    };

    let (tw, th) = match desc.orientation {
        SizerOrientation::Vertical => (
            THUMB_THICKNESS.min(desc.rect.width().max(2.0)),
            THUMB_LENGTH.min((desc.rect.height() - 8.0).max(8.0)),
        ),
        SizerOrientation::Horizontal => (
            THUMB_LENGTH.min((desc.rect.width() - 8.0).max(8.0)),
            THUMB_THICKNESS.min(desc.rect.height().max(2.0)),
        ),
    };
    let thumb_rect = Rect::new(
        desc.rect.origin.x + (desc.rect.width() - tw) * 0.5,
        desc.rect.origin.y + (desc.rect.height() - th) * 0.5,
        tw,
        th,
    );

    let primitives = vec![
        surface(desc.rect, THUMB_RADIUS, track_bg, base_z),
        surface(thumb_rect, THUMB_RADIUS, thumb_color, base_z.saturating_add(1)),
    ];

    let cursor = match desc.orientation {
        SizerOrientation::Vertical => CursorKind::ResizeEastWest,
        SizerOrientation::Horizontal => CursorKind::ResizeNorthSouth,
    };
    let hit = (!disabled).then(|| {
        HitRegion::new(node, CONTROL_LAYER, u32::from(base_z), desc.rect)
            .with_shape(Shape::Rect)
            .with_cursor(cursor)
    });
    let mut sizer_a11y = A11yNode::new(
        Role::Splitter,
        if desc.label.trim().is_empty() {
            "Resize handle".to_owned()
        } else {
            desc.label.clone()
        },
        desc.rect,
    )
    .disabled(disabled)
    .with_focusable(!disabled);
    if !disabled {
        sizer_a11y = sizer_a11y.with_actions(A11yActions::from_iter([
            A11yAction::Focus,
            A11yAction::Increment,
            A11yAction::Decrement,
        ]));
    }
    let a11y = Some(sizer_a11y);

    WidgetOutput {
        primitives,
        payloads: Vec::new(),
        clips: Vec::new(),
        hit,
        a11y,
        focusable: !disabled,
        focus_visual: (state.focus_visible && !disabled)
            .then(|| crate::FocusVisualSpec::standard(desc.rect, THUMB_RADIUS)),
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn content_sizer_resizes_within_bounds() {
        let desc = ContentSizerDesc::new(Rect::new(0.0, 0.0, 12.0, 96.0))
            .with_extent_bounds(180.0, 80.0, 320.0);
        assert!((desc.resized_extent(50.0) - 230.0).abs() < 0.01);
        assert!((desc.resized_extent(-200.0) - 80.0).abs() < 0.01);
    }

    #[test]
    fn content_sizer_stable_shape() {
        let desc = ContentSizerDesc::default_parity(Rect::new(0.0, 0.0, 12.0, 96.0));
        let base = emit_content_sizer(1, &desc, ControlState::default()).primitives.len();
        for st in [
            ControlState { phase: PointerPhase::Hovered, ..Default::default() },
            ControlState { phase: PointerPhase::Pressed, ..Default::default() },
            ControlState { focused: true, ..Default::default() },
            ControlState { disabled: true, ..Default::default() },
        ] {
            assert_eq!(emit_content_sizer(1, &desc, st).primitives.len(), base);
        }
    }
}
