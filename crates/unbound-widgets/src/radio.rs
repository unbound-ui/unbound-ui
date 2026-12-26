
use accesskit::Role;
use unbound_a11y::A11yNode;
use unbound_input::{CursorKind, HitRegion, Shape};
use unbound_math::Rect;
use unbound_text::GlyphQuad;
use unbound_theme::Token;

use crate::primitive::{glyphs, outlined, surface};
use crate::switch::CONTROL_LAYER;
use crate::{ControlState, PointerPhase, WidgetOutput};

pub const RADIO_SIZE: f32 = 20.0;

pub const RADIO_GAP: f32 = 28.0;

const RADIO_STROKE: f32 = 1.0;

const RADIO_DOT: f32 = 12.0;

const RADIO_DOT_HOVER: f32 = 14.0;

const RADIO_DOT_PRESSED: f32 = 10.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RadioTokens {
    pub circle: Token,
    pub border: Token,
    pub border_selected: Token,
    pub dot: Token,
    pub circle_disabled: Token,
    pub border_disabled: Token,
    pub dot_disabled: Token,
    pub label: Token,
    pub label_hover: Token,
    pub label_disabled: Token,
    pub focus_ring: Token,
}

impl RadioTokens {
    #[must_use]
    pub fn standard() -> Self {
        Self {
            circle: Token::CARD_BG,
            border: Token::OUTLINE_STRONG,
            border_selected: Token::PRIMARY,
            dot: Token::PRIMARY,
            circle_disabled: Token::CONTROL_DISABLED_BG,
            border_disabled: Token::CONTROL_DISABLED_BORDER,
            dot_disabled: Token::CONTROL_DISABLED_THUMB,
            label: Token::TEXT_PRIMARY,
            label_hover: Token::TEXT_PRIMARY,
            label_disabled: Token::TEXT_DISABLED,
            focus_ring: Token::FOCUS_RING,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct RadioDesc {
    pub rect: Rect,
    pub label: String,
    pub selected: bool,
    pub size: f32,
    pub gap: f32,
    pub z: u16,
    pub style_patch: crate::style_patch::StylePatch,
}

impl RadioDesc {
    #[must_use]
    pub fn new(rect: Rect, label: impl Into<String>) -> Self {
        Self {
            rect,
            label: label.into(),
            selected: false,
            size: RADIO_SIZE,
            gap: RADIO_GAP,
            z: 700,
            style_patch: crate::style_patch::StylePatch::EMPTY,
        }
    }

    #[must_use]
    pub const fn with_style_patch(mut self, patch: crate::style_patch::StylePatch) -> Self {
        self.style_patch = patch;
        self
    }

    #[must_use]
    pub fn with_selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    #[must_use]
    pub fn circle_rect(&self) -> Rect {
        Rect::new(
            self.rect.origin.x,
            self.rect.origin.y + (self.rect.size.y - self.size) * 0.5,
            self.size,
            self.size,
        )
    }

    #[must_use]
    pub fn label_rect(&self) -> Rect {
        Rect::new(
            self.rect.origin.x + self.gap,
            self.rect.origin.y,
            (self.rect.size.x - self.gap).max(0.0),
            self.rect.size.y,
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RadioGroupKey {
    Up,
    Down,
    Left,
    Right,
}

#[derive(Clone, Debug, PartialEq)]
pub struct RadioGroupDesc {
    pub items: Vec<RadioDesc>,
    pub selected: Option<usize>,
}

impl RadioGroupDesc {
    #[must_use]
    pub fn new(items: Vec<RadioDesc>) -> Self {
        let selected = items.iter().position(|item| item.selected);
        Self { items, selected }
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.items.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    #[must_use]
    pub const fn focus_scope(node: u64, enabled: bool) -> unbound_input::FocusScope {
        unbound_input::FocusScope::new(unbound_input::ScopeId::from_raw(node))
            .with_navigation(unbound_input::TabNavigationMode::Once)
            .with_roving(unbound_input::RovingPolicy::linear(
                unbound_input::RovingOrientation::Both,
                true,
            ))
            .with_enabled(enabled)
    }

    #[must_use]
    pub fn focus_order(&self) -> Vec<usize> {
        if self.items.is_empty() {
            return Vec::new();
        }
        vec![self.selected.unwrap_or(0).min(self.items.len() - 1)]
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RadioGroupOutcome {
    pub selected: Option<usize>,
    pub changed: bool,
}

pub fn reduce_radio_group(group: &mut RadioGroupDesc, key: RadioGroupKey) -> RadioGroupOutcome {
    let len = group.items.len();
    if len == 0 {
        return RadioGroupOutcome::default();
    }
    let next = match group.selected {
        None => 0,
        Some(current) => {
            let current = current.min(len - 1);
            match key {
                RadioGroupKey::Up | RadioGroupKey::Left => (current + len - 1) % len,
                RadioGroupKey::Down | RadioGroupKey::Right => (current + 1) % len,
            }
        }
    };
    let changed = group.selected != Some(next);
    group.selected = Some(next);
    for (index, item) in group.items.iter_mut().enumerate() {
        item.selected = index == next;
    }
    RadioGroupOutcome {
        selected: Some(next),
        changed,
    }
}

#[must_use]
pub fn emit_radio(
    node: u64,
    desc: &RadioDesc,
    state: ControlState,
    label: &[GlyphQuad],
    tokens: RadioTokens,
) -> WidgetOutput {
    emit_radio_with_defaults(node, desc, state, label, tokens, None)
}

#[must_use]
pub fn emit_radio_with_defaults(
    node: u64,
    desc: &RadioDesc,
    state: ControlState,
    label: &[GlyphQuad],
    tokens: RadioTokens,
    style_defaults: Option<&crate::style_patch::WidgetStyleDefaults>,
) -> WidgetOutput {
    let patch = crate::style_patch::resolve_patch_with_defaults(
        desc.style_patch,
        style_defaults,
        crate::style_patch::WidgetStyleKind::Radio,
    );
    let tokens = RadioTokens {
        circle: patch.bg.unwrap_or(tokens.circle),
        border: patch.border.unwrap_or(tokens.border),
        border_selected: patch
            .border_selected
            .or(patch.accent)
            .unwrap_or(tokens.border_selected),
        dot: patch.thumb.or(patch.accent).unwrap_or(tokens.dot),
        circle_disabled: patch.bg_disabled.unwrap_or(tokens.circle_disabled),
        border_disabled: patch.border_disabled.unwrap_or(tokens.border_disabled),
        dot_disabled: patch.thumb_disabled.unwrap_or(tokens.dot_disabled),
        label: patch.fg.unwrap_or(tokens.label),
        label_hover: patch.fg_hover.unwrap_or(tokens.label_hover),
        label_disabled: patch.fg_disabled.unwrap_or(tokens.label_disabled),
        focus_ring: patch.focus_ring.unwrap_or(tokens.focus_ring),
    };
    let circle_size = patch.size.unwrap_or(desc.size);
    let stroke_width = patch.border_width.unwrap_or(RADIO_STROKE);
    let mut primitives = Vec::with_capacity(4 + label.len());
    let mut payloads = Vec::with_capacity(label.len());
    let z = desc.z;
    let circle = Rect::new(
        desc.rect.origin.x,
        desc.rect.origin.y + (desc.rect.size.y - circle_size) * 0.5,
        circle_size,
        circle_size,
    );

    primitives.push(
        outlined(
            circle,
            patch.radius.unwrap_or(circle_size * 0.5),
            if state.disabled {
                tokens.circle_disabled
            } else {
                tokens.circle
            },
            if state.disabled {
                tokens.border_disabled
            } else if desc.selected {
                tokens.border_selected
            } else {
                tokens.border
            },
            stroke_width,
            0.0,
            z,
        )
        .with_corner_exempt(),
    );

    if desc.selected {
        let dot_size = match state.phase {
            PointerPhase::Pressed => RADIO_DOT_PRESSED,
            PointerPhase::Hovered => RADIO_DOT_HOVER,
            PointerPhase::Idle => RADIO_DOT,
        };
        primitives.push(
            surface(
                circle.inflate(-(circle.size.x - dot_size) * 0.5),
                dot_size * 0.5,
                if state.disabled {
                    tokens.dot_disabled
                } else {
                    tokens.dot
                },
                z,
            )
            .with_corner_exempt(),
        );
    }

    let label_color = if state.disabled {
        tokens.label_disabled
    } else if state.phase == PointerPhase::Hovered {
        tokens.label_hover
    } else {
        tokens.label
    };
    glyphs(label, label_color, z, &mut primitives, &mut payloads);

    let hit = (!state.disabled).then(|| {
        HitRegion::new(node, CONTROL_LAYER, u32::from(z), desc.rect)
            .with_shape(Shape::Rounded {
                radii: [desc.size * 0.5; 4],
                corner_n: 2.0,
            })
            .with_cursor(CursorKind::Pointer)
    });
    let a11y_label = if desc.label.is_empty() {
        "Radio option".to_owned()
    } else {
        desc.label.clone()
    };
    let mut a11y = A11yNode::new(Role::RadioButton, a11y_label, desc.rect)
        .clickable()
        .disabled(state.disabled);
    a11y.selected = desc.selected;

    WidgetOutput {
        primitives,
        payloads,
        hit,
        a11y: Some(a11y),
        focusable: !state.disabled,
        focus_visual: (state.focus_visible && !state.disabled)
            .then(|| crate::FocusVisualSpec::composite(desc.rect, 4.0)),
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn desc() -> RadioDesc {
        RadioDesc::new(Rect::new(0.0, 0.0, 200.0, 32.0), "Solid")
    }

    #[test]
    fn an_unselected_circle_keeps_the_plain_border() {
        let tokens = RadioTokens::standard();
        let output = emit_radio(1, &desc(), ControlState::default(), &[], tokens);
        assert_eq!(
            output.primitives[0].border_token_or_tex,
            tokens.border.raw() as u32
        );
        assert_eq!(output.primitives.len(), 1);
        assert!(
            output
                .primitives
                .iter()
                .all(|primitive| primitive.fill_token_or_uv != tokens.dot.raw() as u32),
            "no selection means no dot"
        );
    }

    #[test]
    fn a_selected_circle_paints_a_dot() {
        let tokens = RadioTokens::standard();
        let output = emit_radio(
            1,
            &desc().with_selected(true),
            ControlState::default(),
            &[],
            tokens,
        );
        assert_eq!(
            output.primitives[0].border_token_or_tex,
            tokens.border_selected.raw() as u32
        );
        assert_eq!(output.primitives.len(), 2);
        assert_eq!(
            output.primitives[1].fill_token_or_uv,
            tokens.dot.raw() as u32
        );
    }

    #[test]
    fn the_circle_is_left_aligned_and_centred() {
        let desc = desc();
        let circle = desc.circle_rect();
        assert_eq!(circle.origin.x, 0.0);
        assert_eq!(circle.origin.y, 6.0);
    }

    #[test]
    fn the_semantic_node_reports_the_selection() {
        let tokens = RadioTokens::standard();
        let output = emit_radio(
            1,
            &desc().with_selected(true),
            ControlState::default(),
            &[],
            tokens,
        );
        let a11y = output.a11y.expect("a radio button is always reachable");
        assert_eq!(a11y.role, Role::RadioButton);
        assert!(a11y.selected);
    }

    #[test]
    fn a_disabled_radio_button_leaves_the_hit_set() {
        let tokens = RadioTokens::standard();
        let output = emit_radio(
            1,
            &desc(),
            ControlState {
                disabled: true,
                ..ControlState::default()
            },
            &[],
            tokens,
        );
        assert!(output.hit.is_none());
        assert!(!output.focusable);
    }
}
