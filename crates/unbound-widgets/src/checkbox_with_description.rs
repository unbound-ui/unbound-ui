
use accesskit::{Role, Toggled};
use unbound_a11y::A11yNode;
use unbound_input::{CursorKind, FocusId, FocusNode, HitRegion, Shape};
use unbound_math::{Rect, Vec2};
use unbound_text::GlyphQuad;
use unbound_theme::Token;

use crate::primitive::{curve_stroke, glyphs as emit_glyphs, outlined};
use crate::switch::CONTROL_LAYER;
use crate::{ControlState, PointerPhase, WidgetOutput};

const BOX_RADIUS: f32 = 4.0;
pub(crate) const CHECK_SIZE: f32 = 20.0;
pub(crate) const PADDING_X: f32 = 10.0;
pub(crate) const TEXT_GAP: f32 = 10.0;
pub(crate) const TITLE_FONT_SIZE: f32 = 13.0;
pub(crate) const DESC_FONT_SIZE: f32 = 11.0;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CheckBoxWithDescriptionTone {
    #[default]
    Default,
    Danger,
}

#[derive(Clone, Debug, PartialEq)]
pub struct CheckBoxWithDescriptionDesc {
    pub rect: Rect,
    pub title: String,
    pub description: String,
    pub checked: bool,
    pub disabled: bool,
    pub tone: CheckBoxWithDescriptionTone,
    pub label: String,
    pub z: f32,
}

impl CheckBoxWithDescriptionDesc {
    #[must_use]
    pub fn new(rect: Rect, title: impl Into<String>, description: impl Into<String>) -> Self {
        Self {
            rect,
            title: title.into(),
            description: description.into(),
            checked: true,
            disabled: false,
            tone: CheckBoxWithDescriptionTone::Default,
            label: "CheckBoxWithDescription".to_owned(),
            z: 710.0,
        }
    }

    #[must_use]
    pub const fn with_checked(mut self, checked: bool) -> Self {
        self.checked = checked;
        self
    }

    #[must_use]
    pub const fn with_disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    #[must_use]
    pub const fn with_tone(mut self, tone: CheckBoxWithDescriptionTone) -> Self {
        self.tone = tone;
        self
    }

    #[must_use]
    pub fn with_label(mut self, label: impl Into<String>) -> Self {
        self.label = label.into();
        self
    }

    #[must_use]
    pub const fn with_z(mut self, z: f32) -> Self {
        self.z = z;
        self
    }

    #[must_use]
    pub fn default_parity(rect: Rect) -> Self {
        Self::new(rect, "Auto Save", "Save changes automatically").with_checked(true)
    }
}

fn z_to_u16(z: f32) -> u16 {
    z.clamp(0.0, f32::from(u16::MAX)) as u16
}

#[must_use]
pub fn emit_checkbox_with_description(
    node: u64,
    desc: &CheckBoxWithDescriptionDesc,
    state: ControlState,
) -> WidgetOutput {
    emit_checkbox_with_description_with_shaper(node, desc, state, |_, _, _| Vec::new())
}

#[must_use]
pub fn emit_checkbox_with_description_with_shaper<F: FnMut(&str, Vec2, f32) -> Vec<GlyphQuad>>(
    node: u64,
    desc: &CheckBoxWithDescriptionDesc,
    state: ControlState,
    mut shape: F,
) -> WidgetOutput {
    let base_z = z_to_u16(desc.z);
    let disabled = desc.disabled || state.disabled;
    let danger = !disabled && desc.tone == CheckBoxWithDescriptionTone::Danger;
    let hovered = !disabled && state.phase == PointerPhase::Hovered;
    let pressed = !disabled && state.phase == PointerPhase::Pressed;
    let is_checked = desc.checked || state.selected;

    let card_bg = if disabled {
        Token::CONTROL_DISABLED_BG
    } else if danger {
        Token::ERROR_SOFT
    } else if pressed {
        Token::PRESSED
    } else if hovered {
        Token::CONTROL_HOVER
    } else {
        Token::CARD_BG
    };
    let card_border = if disabled {
        Token::CONTROL_DISABLED_BORDER
    } else if danger {
        Token::INPUT_BORDER_ERROR
    } else if state.selected {
        Token::PRIMARY
    } else if hovered || pressed {
        Token::INPUT_BORDER_HOVER
    } else {
        Token::CARD_BORDER
    };
    let box_fill = if disabled {
        if is_checked {
            Token::CONTROL_STRONG_STROKE_DISABLED
        } else {
            Token::CONTROL_ALT_FILL_DISABLED
        }
    } else if is_checked {
        if danger {
            Token::ERROR
        } else if pressed {
            Token::PRIMARY_PRESSED
        } else if hovered {
            Token::PRIMARY_HOVER
        } else {
            Token::PRIMARY
        }
    } else {
        Token::CONTROL_ALT_FILL_SECONDARY
    };
    let box_border = if disabled {
        Token::CONTROL_STRONG_STROKE_DISABLED
    } else if is_checked {
        box_fill
    } else if danger {
        Token::INPUT_BORDER_ERROR
    } else {
        Token::CONTROL_STROKE_STRONG
    };
    let check_color = if !is_checked {
        Token::NONE
    } else if disabled {
        Token::TEXT_DISABLED
    } else if danger {
        Token::ON_ERROR
    } else {
        Token::ON_PRIMARY
    };
    let title_color = if disabled {
        Token::TEXT_DISABLED
    } else {
        Token::TEXT_PRIMARY
    };
    let desc_color = if disabled {
        Token::TEXT_DISABLED
    } else if danger {
        Token::ERROR
    } else {
        Token::TEXT_SECONDARY
    };

    let mut primitives = Vec::with_capacity(5);
    let mut payloads = Vec::new();

    primitives.push(outlined(
        desc.rect,
        BOX_RADIUS,
        card_bg,
        card_border,
        1.0,
        0.0,
        base_z,
    ));

    let check_rect = Rect::new(
        desc.rect.origin.x + PADDING_X,
        desc.rect.origin.y + (desc.rect.height() - CHECK_SIZE).max(0.0) * 0.5,
        CHECK_SIZE,
        CHECK_SIZE,
    );
    let layer_z = base_z.saturating_add(1);
    let glyph_z = base_z.saturating_add(2);

    primitives.push(outlined(
        check_rect,
        BOX_RADIUS,
        box_fill,
        box_border,
        1.0,
        0.0,
        layer_z,
    ));

    let x = check_rect.origin.x;
    let y = check_rect.origin.y;
    curve_stroke(
        [x + 4.5, y + 10.0],
        [x + 8.5, y + 14.0],
        1.75,
        check_color,
        glyph_z,
        &mut primitives,
        &mut payloads,
    );
    curve_stroke(
        [x + 8.5, y + 14.0],
        [x + 15.5, y + 6.5],
        1.75,
        check_color,
        glyph_z,
        &mut primitives,
        &mut payloads,
    );

    let text_x = check_rect.origin.x + CHECK_SIZE + TEXT_GAP;
    let title_quads = shape(
        &desc.title,
        Vec2::new(text_x, desc.rect.origin.y + 8.0),
        TITLE_FONT_SIZE,
    );
    emit_glyphs(
        &title_quads,
        title_color,
        glyph_z,
        &mut primitives,
        &mut payloads,
    );

    let desc_quads = shape(
        &desc.description,
        Vec2::new(text_x, desc.rect.origin.y + 26.0),
        DESC_FONT_SIZE,
    );
    emit_glyphs(
        &desc_quads,
        desc_color,
        glyph_z,
        &mut primitives,
        &mut payloads,
    );

    let mut out = WidgetOutput {
        primitives,
        payloads,
        hit: (!disabled).then(|| {
            HitRegion::new(node, CONTROL_LAYER, u32::from(base_z), desc.rect)
                .with_shape(Shape::Rounded {
                    radii: [BOX_RADIUS; 4],
                    corner_n: 2.0,
                })
                .with_cursor(CursorKind::Pointer)
        }),
        a11y: Some({
            let a11y_name = if desc.title.is_empty() {
                desc.label.clone()
            } else {
                desc.title.clone()
            };
            let mut a11y_node = A11yNode::new(Role::CheckBox, a11y_name, desc.rect)
                .clickable()
                .disabled(disabled)
                .with_toggled(if is_checked {
                    Toggled::True
                } else {
                    Toggled::False
                });
            if !desc.description.is_empty() {
                a11y_node = a11y_node.with_description(desc.description.clone());
            }
            a11y_node
        }),
        focusable: !disabled,
        focus_visual: (state.focus_visible && !disabled)
            .then(|| crate::FocusVisualSpec::composite(desc.rect, 4.0)),
        ..Default::default()
    };
    if !disabled {
        out.push_focus_node(
            FocusNode::new(FocusId::new(node))
                .with_activation(unbound_input::ActivationPolicy::Toggle),
        );
    }
    out
}

#[cfg(test)]
mod tests {
    use accesskit::{Role, Toggled};
    use unbound_math::Rect;
    use unbound_theme::Token;

    use crate::checkbox_with_description::{
        CheckBoxWithDescriptionDesc, CheckBoxWithDescriptionTone, emit_checkbox_with_description,
    };
    use crate::ergonomics::{
        UiWidget, WidgetEventHandling, WidgetInputEvent, WidgetIntent, WidgetReduceCtx,
    };
    use crate::{ControlState, PointerPhase};

    #[test]
    fn default_parity_sets_auto_save_copy() {
        let desc = CheckBoxWithDescriptionDesc::default_parity(Rect::new(0.0, 0.0, 220.0, 48.0));
        assert_eq!(desc.title, "Auto Save");
        assert_eq!(desc.description, "Save changes automatically");
        assert!(desc.checked);
        assert!(!desc.disabled);
        assert_eq!(desc.tone, CheckBoxWithDescriptionTone::Default);
    }

    #[test]
    fn primitive_count_is_constant_across_96_states() {
        let base = CheckBoxWithDescriptionDesc::default_parity(Rect::new(0.0, 0.0, 220.0, 48.0));
        let mut counts = Vec::with_capacity(96);
        for tone in [
            CheckBoxWithDescriptionTone::Default,
            CheckBoxWithDescriptionTone::Danger,
        ] {
            for desc_disabled in [false, true] {
                for checked in [false, true] {
                    let desc = base
                        .clone()
                        .with_tone(tone)
                        .with_disabled(desc_disabled)
                        .with_checked(checked);
                    for phase in [
                        PointerPhase::Idle,
                        PointerPhase::Hovered,
                        PointerPhase::Pressed,
                    ] {
                        for focused in [false, true] {
                            for state_disabled in [false, true] {
                                let state = ControlState {
                                    phase,
                                    focused,
                                    focus_visible: focused,
                                    disabled: state_disabled,
                                    selected: checked,
                                };
                                counts.push(
                                    emit_checkbox_with_description(1, &desc, state)
                                        .primitives
                                        .len(),
                                );
                            }
                        }
                    }
                }
            }
        }
        assert_eq!(counts.len(), 96);
        assert!(counts.windows(2).all(|w| w[0] == w[1]), "{counts:?}");
    }

    #[test]
    fn disabled_desc_blocks_interaction_and_sets_a11y_disabled() {
        let rect = Rect::new(0.0, 0.0, 280.0, 52.0);
        let desc = CheckBoxWithDescriptionDesc::new(
            rect,
            "Application files (Required)",
            "Core binaries are always removed.",
        )
        .with_checked(true)
        .with_disabled(true);

        let hovered_state = ControlState {
            phase: PointerPhase::Hovered,
            focused: true,
            focus_visible: true,
            disabled: false,
            selected: false,
        };
        let out = emit_checkbox_with_description(7, &desc, hovered_state);

        assert!(out.hit.is_none(), "disabled control must not emit hit region");
        assert!(!out.focusable, "disabled control must not be focusable");
        assert!(
            out.focus_visual.is_none(),
            "disabled control must not emit focus visual"
        );
        assert!(
            out.focus_emits.is_empty(),
            "disabled control must not register focus node"
        );

        let a11y = out.a11y.expect("a11y node present");
        assert_eq!(a11y.role, Role::CheckBox);
        assert!(a11y.disabled, "a11y node must expose disabled semantics");
        assert_eq!(a11y.toggled, Some(Toggled::True));
        assert_eq!(a11y.description, "Core binaries are always removed.");

        assert_eq!(
            out.primitives[0].fill_token_or_uv,
            u32::from(Token::CONTROL_DISABLED_BG.raw())
        );
        assert_eq!(
            out.primitives[0].border_token_or_tex,
            u32::from(Token::CONTROL_DISABLED_BORDER.raw())
        );
    }

    #[test]
    fn danger_tone_applies_soft_danger_surface_and_border_tokens() {
        let rect = Rect::new(0.0, 0.0, 280.0, 52.0);
        let desc = CheckBoxWithDescriptionDesc::new(
            rect,
            "User data & settings",
            "Preferences and local databases will be permanently deleted.",
        )
        .with_checked(true)
        .with_tone(CheckBoxWithDescriptionTone::Danger);

        let out = emit_checkbox_with_description(9, &desc, ControlState::default());
        assert!(out.hit.is_some());
        assert!(out.focusable);
        assert_eq!(out.focus_emits.len(), 1);

        assert_eq!(
            out.primitives[0].fill_token_or_uv,
            u32::from(Token::ERROR_SOFT.raw())
        );
        assert_eq!(
            out.primitives[0].border_token_or_tex,
            u32::from(Token::INPUT_BORDER_ERROR.raw())
        );
        assert_eq!(
            out.primitives[1].fill_token_or_uv,
            u32::from(Token::ERROR.raw())
        );
        assert_eq!(
            out.primitives[2].fill_token_or_uv,
            u32::from(Token::ON_ERROR.raw())
        );
        assert_eq!(
            out.primitives[3].fill_token_or_uv,
            u32::from(Token::ON_ERROR.raw())
        );

        let disabled_danger = desc.with_disabled(true);
        let disabled_out =
            emit_checkbox_with_description(9, &disabled_danger, ControlState::default());
        assert_eq!(
            disabled_out.primitives[0].fill_token_or_uv,
            u32::from(Token::CONTROL_DISABLED_BG.raw())
        );
        assert!(disabled_out.hit.is_none());
    }

    #[test]
    fn ui_widget_reduce_respects_disabled_and_toggles_when_enabled() {
        let rect = Rect::new(0.0, 0.0, 260.0, 52.0);
        let ctx = WidgetReduceCtx::default();
        let click = WidgetInputEvent::PointerDown {
            pos: unbound_math::Vec2::new(20.0, 20.0),
            button: unbound_input::PointerButton::Left,
            click_count: 1,
            shift: false,
        };

        let disabled_desc = CheckBoxWithDescriptionDesc::new(rect, "Locked", "Always selected")
            .with_checked(true)
            .with_disabled(true);
        let mut state = disabled_desc.initial_state();
        let outcome = disabled_desc.reduce(&mut state, rect, &click, &ctx);
        assert_eq!(outcome.handling, WidgetEventHandling::Ignored);
        assert!(outcome.intent.is_none());
        assert!(state, "disabled checkbox must remain checked");

        let enabled_desc = CheckBoxWithDescriptionDesc::new(rect, "User data", "Irreversible")
            .with_checked(false)
            .with_tone(CheckBoxWithDescriptionTone::Danger);
        let mut enabled_state = enabled_desc.initial_state();
        let outcome = enabled_desc.reduce(&mut enabled_state, rect, &click, &ctx);
        assert_eq!(outcome.handling, WidgetEventHandling::Observed);
        assert_eq!(outcome.intent, Some(WidgetIntent::Toggle(true)));
        assert!(enabled_state);
    }
}
