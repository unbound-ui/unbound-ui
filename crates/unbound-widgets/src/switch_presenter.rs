
use accesskit::Role;
use unbound_a11y::A11yNode;
use unbound_input::{HitRegion, Shape};
use unbound_math::{Rect, Vec2};
use unbound_text::GlyphQuad;
use unbound_theme::Token;

use crate::primitive::{glyphs as emit_glyphs, outlined};
use crate::switch::CONTROL_LAYER;
use crate::{ControlState, PointerPhase, WidgetOutput};

const SURFACE_RADIUS: f32 = 6.0;
const CONTENT_FONT_SIZE: f32 = 13.0;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SwitchCase {
    pub value: String,
    pub content: String,
}

impl SwitchCase {
    #[must_use]
    pub fn new(value: impl Into<String>, content: impl Into<String>) -> Self {
        Self {
            value: value.into(),
            content: content.into(),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct SwitchPresenterDesc {
    pub rect: Rect,
    pub active_value: String,
    pub cases: Vec<SwitchCase>,
    pub default_content: String,
    pub label: String,
    pub z: f32,
}

impl SwitchPresenterDesc {
    #[must_use]
    pub fn new(rect: Rect, active_value: impl Into<String>, cases: Vec<SwitchCase>) -> Self {
        Self {
            rect,
            active_value: active_value.into(),
            cases,
            default_content: "Default".to_owned(),
            label: "SwitchPresenter".to_owned(),
            z: 713.0,
        }
    }

    #[must_use]
    pub fn with_default_content(mut self, content: impl Into<String>) -> Self {
        self.default_content = content.into();
        self
    }

    #[must_use]
    pub fn resolved_content(&self) -> &str {
        self.cases
            .iter()
            .find(|c| c.value == self.active_value)
            .map_or(self.default_content.as_str(), |c| c.content.as_str())
    }

    #[must_use]
    pub fn default_parity(rect: Rect) -> Self {
        Self::new(
            rect,
            "Ready",
            vec![
                SwitchCase::new("Loading", "Loading..."),
                SwitchCase::new("Ready", "Case: Ready"),
                SwitchCase::new("Error", "Error state"),
            ],
        )
    }
}

fn z_to_u16(z: f32) -> u16 {
    z.clamp(0.0, f32::from(u16::MAX)) as u16
}

#[must_use]
pub fn emit_switch_presenter(
    node: u64,
    desc: &SwitchPresenterDesc,
    state: ControlState,
) -> WidgetOutput {
    emit_switch_presenter_with_shaper(node, desc, state, |_, _, _| Vec::new())
}

#[must_use]
pub fn emit_switch_presenter_with_shaper<F: FnMut(&str, Vec2, f32) -> Vec<GlyphQuad>>(
    node: u64,
    desc: &SwitchPresenterDesc,
    state: ControlState,
    mut shape: F,
) -> WidgetOutput {
    let base_z = z_to_u16(desc.z);
    let disabled = state.disabled;
    let hovered = !disabled && state.phase == PointerPhase::Hovered;
    let pressed = !disabled && state.phase == PointerPhase::Pressed;

    let bg = if disabled {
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
    let border = if disabled {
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

    let mut primitives = Vec::with_capacity(4);
    let mut payloads = Vec::new();

    primitives.push(outlined(
        desc.rect,
        SURFACE_RADIUS,
        bg,
        border,
        1.0,
        0.0,
        base_z,
    ));

    let content = desc.resolved_content();
    if !content.is_empty() && desc.rect.width() > 8.0 && desc.rect.height() > 8.0 {
        let est_w = content.chars().count() as f32 * (CONTENT_FONT_SIZE * 0.54);
        let tx = desc.rect.origin.x + ((desc.rect.width() - est_w) * 0.5).max(8.0);
        let ty = desc.rect.origin.y + (desc.rect.height() - CONTENT_FONT_SIZE) * 0.5;
        let quads = shape(content, Vec2::new(tx, ty), CONTENT_FONT_SIZE);
        emit_glyphs(&quads, text_color, base_z.saturating_add(1), &mut primitives, &mut payloads);
    }

    let focus_visual = (state.focus_visible && !disabled)
        .then(|| crate::FocusVisualSpec::standard(desc.rect, SURFACE_RADIUS));

    let hit = (!disabled).then(|| {
        HitRegion::new(node, CONTROL_LAYER, u32::from(base_z), desc.rect).with_shape(Shape::Rect)
    });
    let a11y = Some(
        A11yNode::new(Role::Group, desc.label.clone(), desc.rect)
            .with_description(content.to_owned())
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
    fn switch_presenter_matches_case_or_falls_back() {
        let mut desc = SwitchPresenterDesc::default_parity(Rect::new(0.0, 0.0, 180.0, 48.0));
        assert_eq!(desc.resolved_content(), "Case: Ready");
        desc.active_value = "Unknown".to_owned();
        assert_eq!(desc.resolved_content(), "Default");
    }

    #[test]
    fn switch_presenter_stable_shape() {
        let desc = SwitchPresenterDesc::default_parity(Rect::new(0.0, 0.0, 180.0, 48.0));
        let base = emit_switch_presenter(1, &desc, ControlState::default()).primitives.len();
        for st in [
            ControlState { phase: PointerPhase::Hovered, ..Default::default() },
            ControlState { focused: true, ..Default::default() },
            ControlState { disabled: true, ..Default::default() },
        ] {
            assert_eq!(emit_switch_presenter(1, &desc, st).primitives.len(), base);
        }
    }
}
