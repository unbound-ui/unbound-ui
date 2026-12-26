
use accesskit::Role;
use unbound_a11y::A11yNode;
use unbound_gpu::data::GpuPrimitiveInstance;
use unbound_input::{CursorKind, HitRegion, Shape};
use unbound_math::Rect;
use unbound_text::GlyphQuad;
use unbound_theme::Token;

use crate::primitive::{curve_stroke, glyphs as emit_glyphs, outlined, surface};
use crate::switch::CONTROL_LAYER;
use crate::text_input::{TEXT_INPUT_RADIUS, TextEditState, ValidationState};
use crate::{ControlState, PointerPhase, WidgetOutput};

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum EditTrigger {
    SingleClick,
    #[default]
    DoubleClick,
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum BlurBehavior {
    #[default]
    Commit,
    Cancel,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InlineEditEvent {
    EnteredEdit,
    Committed(String),
    Cancelled,
    ValidationFailed(String),
    None,
}

#[derive(Clone, Debug, PartialEq)]
pub struct InlineEditableTextState {
    value: String,
    draft: TextEditState,
    editing: bool,
    allow_empty: bool,
    trigger: EditTrigger,
    blur_behavior: BlurBehavior,
    validation_error: Option<String>,
}

impl Default for InlineEditableTextState {
    fn default() -> Self {
        Self::new(String::new())
    }
}

impl InlineEditableTextState {
    #[must_use]
    pub fn new(value: impl Into<String>) -> Self {
        let value = value.into();
        let draft = TextEditState::with_text(value.clone());
        Self {
            value,
            draft,
            editing: false,
            allow_empty: false,
            trigger: EditTrigger::DoubleClick,
            blur_behavior: BlurBehavior::Commit,
            validation_error: None,
        }
    }

    #[must_use]
    pub const fn with_allow_empty(mut self, allow: bool) -> Self {
        self.allow_empty = allow;
        self
    }

    #[must_use]
    pub const fn with_trigger(mut self, trigger: EditTrigger) -> Self {
        self.trigger = trigger;
        self
    }

    #[must_use]
    pub const fn with_blur_behavior(mut self, behavior: BlurBehavior) -> Self {
        self.blur_behavior = behavior;
        self
    }

    #[must_use]
    pub fn value(&self) -> &str {
        &self.value
    }

    #[must_use]
    pub const fn is_editing(&self) -> bool {
        self.editing
    }

    #[must_use]
    pub fn draft(&self) -> &TextEditState {
        &self.draft
    }

    pub fn draft_mut(&mut self) -> &mut TextEditState {
        &mut self.draft
    }

    #[must_use]
    pub fn validation_error(&self) -> Option<&str> {
        self.validation_error.as_deref()
    }

    #[must_use]
    pub fn display_text(&self) -> &str {
        if self.editing {
            self.draft.text()
        } else {
            &self.value
        }
    }

    pub fn set_value(&mut self, value: impl Into<String>) {
        self.value = value.into();
        if !self.editing {
            self.draft.set_text(self.value.clone());
            self.validation_error = None;
        }
    }

    pub fn begin_edit(&mut self) -> InlineEditEvent {
        if self.editing {
            return InlineEditEvent::None;
        }
        self.editing = true;
        self.validation_error = None;
        self.draft.set_text(self.value.clone());
        self.draft.select_all();
        InlineEditEvent::EnteredEdit
    }

    pub fn on_click(&mut self, click_count: u8) -> InlineEditEvent {
        if self.editing {
            return InlineEditEvent::None;
        }
        let should_enter = match self.trigger {
            EditTrigger::SingleClick => click_count >= 1,
            EditTrigger::DoubleClick => click_count >= 2,
        };
        if should_enter {
            self.begin_edit()
        } else {
            InlineEditEvent::None
        }
    }

    pub fn set_draft_text(&mut self, text: impl Into<String>) {
        if self.editing {
            self.draft.set_text(text);
            self.validation_error = None;
        }
    }

    pub fn commit(&mut self) -> InlineEditEvent {
        self.commit_with_validator(|_| Ok(()))
    }

    pub fn commit_with_validator<F>(&mut self, validator: F) -> InlineEditEvent
    where
        F: FnOnce(&str) -> Result<(), String>,
    {
        if !self.editing {
            return InlineEditEvent::None;
        }
        let candidate = self.draft.text().trim().to_owned();
        if !self.allow_empty && candidate.is_empty() {
            let msg = "Value cannot be empty".to_owned();
            self.validation_error = Some(msg.clone());
            return InlineEditEvent::ValidationFailed(msg);
        }
        if let Err(err) = validator(&candidate) {
            self.validation_error = Some(err.clone());
            return InlineEditEvent::ValidationFailed(err);
        }
        self.value = candidate.clone();
        self.editing = false;
        self.validation_error = None;
        InlineEditEvent::Committed(candidate)
    }

    pub fn cancel(&mut self) -> InlineEditEvent {
        if !self.editing {
            return InlineEditEvent::None;
        }
        self.editing = false;
        self.validation_error = None;
        self.draft.set_text(self.value.clone());
        InlineEditEvent::Cancelled
    }

    pub fn handle_command(&mut self, id: &unbound_input::CommandId) -> InlineEditEvent {
        self.handle_command_with_validator(id, |_| Ok(()))
    }

    pub fn handle_command_with_validator<F>(
        &mut self,
        id: &unbound_input::CommandId,
        validator: F,
    ) -> InlineEditEvent
    where
        F: FnOnce(&str) -> Result<(), String>,
    {
        match id.as_str() {
            unbound_input::commands::builtin_commands::INLINE_RENAME if !self.editing => {
                self.begin_edit()
            }
            unbound_input::commands::builtin_commands::TEXT_SUBMIT if self.editing => {
                self.commit_with_validator(validator)
            }
            unbound_input::commands::builtin_commands::NAV_CANCEL if self.editing => self.cancel(),
            _ => InlineEditEvent::None,
        }
    }

    pub fn handle_named_key(&mut self, key: &str) -> InlineEditEvent {
        self.handle_named_key_with_validator(key, |_| Ok(()))
    }

    pub fn handle_named_key_with_validator<F>(&mut self, key: &str, validator: F) -> InlineEditEvent
    where
        F: FnOnce(&str) -> Result<(), String>,
    {
        if self.editing {
            match key {
                "Enter" => self.commit_with_validator(validator),
                "Escape" => self.cancel(),
                _ => InlineEditEvent::None,
            }
        } else if key == "Enter" {
            self.begin_edit()
        } else {
            InlineEditEvent::None
        }
    }

    pub fn on_blur(&mut self) -> InlineEditEvent {
        self.on_blur_with_validator(|_| Ok(()))
    }

    pub fn on_blur_with_validator<F>(&mut self, validator: F) -> InlineEditEvent
    where
        F: FnOnce(&str) -> Result<(), String>,
    {
        if !self.editing {
            return InlineEditEvent::None;
        }
        match self.blur_behavior {
            BlurBehavior::Commit => self.commit_with_validator(validator),
            BlurBehavior::Cancel => self.cancel(),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct InlineEditableTextDesc {
    pub rect: Rect,
    pub text: String,
    pub placeholder: String,
    pub label: String,
    pub editing: bool,
    pub validation: ValidationState,
    pub error_message: Option<String>,
    pub show_edit_hint: bool,
    pub z: u16,
}

impl InlineEditableTextDesc {
    #[must_use]
    pub fn new(rect: Rect, text: impl Into<String>) -> Self {
        Self {
            rect,
            text: text.into(),
            placeholder: "Click to edit".to_owned(),
            label: "Editable Text".to_owned(),
            editing: false,
            validation: ValidationState::None,
            error_message: None,
            show_edit_hint: true,
            z: 20,
        }
    }

    #[must_use]
    pub fn from_state(rect: Rect, state: &InlineEditableTextState) -> Self {
        let mut desc = Self::new(rect, state.display_text());
        desc.editing = state.is_editing();
        if let Some(err) = state.validation_error() {
            desc.validation = ValidationState::Error;
            desc.error_message = Some(err.to_owned());
        }
        desc
    }

    #[must_use]
    pub fn with_label(mut self, label: impl Into<String>) -> Self {
        self.label = label.into();
        self
    }

    #[must_use]
    pub fn with_placeholder(mut self, placeholder: impl Into<String>) -> Self {
        self.placeholder = placeholder.into();
        self
    }

    #[must_use]
    pub const fn with_editing(mut self, editing: bool) -> Self {
        self.editing = editing;
        self
    }

    #[must_use]
    pub fn with_error(mut self, message: impl Into<String>) -> Self {
        self.validation = ValidationState::Error;
        self.error_message = Some(message.into());
        self
    }

    #[must_use]
    pub fn error_message_rect(&self) -> Rect {
        Rect::new(
            self.rect.origin.x,
            self.rect.max().y + 4.0,
            self.rect.width(),
            18.0,
        )
    }

    #[must_use]
    pub fn edit_icon_rect(&self) -> Rect {
        let size = 14.0_f32.min((self.rect.height() - 8.0).max(8.0));
        Rect::new(
            self.rect.max().x - size - 8.0,
            self.rect.origin.y + (self.rect.height() - size) * 0.5,
            size,
            size,
        )
    }
}

#[must_use]
pub fn emit_inline_editable_text(
    node: u64,
    desc: &InlineEditableTextDesc,
    state: ControlState,
    label_glyphs: &[GlyphQuad],
) -> WidgetOutput {
    let r = desc.rect;
    let z = desc.z;
    let hovered = !state.disabled && state.phase == PointerPhase::Hovered;
    let pressed = !state.disabled && state.phase == PointerPhase::Pressed;
    let is_error = desc.validation == ValidationState::Error;

    let mut primitives = Vec::with_capacity(5 + label_glyphs.len());
    let mut payloads = Vec::with_capacity(1 + label_glyphs.len());

    let (bg_fill, bg_border) = if state.disabled {
        (Token::CONTROL_DISABLED_BG, Token::CONTROL_DISABLED_BORDER)
    } else if desc.editing {
        let border = if is_error {
            Token::INPUT_BORDER_ERROR
        } else if hovered {
            Token::INPUT_BORDER_HOVER
        } else {
            Token::CONTROL_STROKE
        };
        (Token::INPUT_BG, border)
    } else if pressed {
        (Token::PRESSED, Token::CONTROL_STROKE)
    } else if hovered {
        (Token::HOVER, Token::CONTROL_STROKE)
    } else {
        (Token::NONE, Token::NONE)
    };
    primitives.push(outlined(
        r,
        TEXT_INPUT_RADIUS,
        bg_fill,
        bg_border,
        1.0,
        0.0,
        z,
    ));

    let accent_h = if desc.editing { 2.0 } else { 1.0 };
    let accent_token = if is_error {
        Token::INPUT_BORDER_ERROR
    } else {
        Token::PRIMARY
    };
    let mut accent = surface(
        Rect::new(
            r.origin.x + 1.0,
            r.max().y - accent_h,
            (r.width() - 2.0).max(0.0),
            accent_h,
        ),
        0.0,
        accent_token,
        z + 1,
    );
    let accent_alpha = if desc.editing && !state.disabled {
        1.0
    } else {
        0.0
    };
    accent.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(z + 1, accent_alpha);
    primitives.push(accent);

    let icon_r = desc.edit_icon_rect();
    let show_icon =
        desc.show_edit_hint && !desc.editing && (hovered || state.focused) && !state.disabled;
    let icon_idx = primitives.len();
    curve_stroke(
        [icon_r.origin.x + 2.0, icon_r.max().y - 2.0],
        [icon_r.max().x - 2.0, icon_r.origin.y + 2.0],
        1.5,
        Token::TEXT_SECONDARY,
        z + 1,
        &mut primitives,
        &mut payloads,
    );
    if !show_icon {
        primitives[icon_idx].z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(z + 1, 0.0);
    }

    let err_r = desc.error_message_rect();
    let mut err_bg = outlined(
        err_r,
        4.0,
        Token::ERROR_SOFT,
        Token::INPUT_BORDER_ERROR,
        1.0,
        0.0,
        z + 1,
    );
    err_bg.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(
        z + 1,
        if is_error && desc.error_message.is_some() && !state.disabled {
            1.0
        } else {
            0.0
        },
    );
    primitives.push(err_bg);

    if !label_glyphs.is_empty() {
        let text_tok = if state.disabled {
            Token::TEXT_DISABLED
        } else if desc.text.is_empty() {
            Token::TEXT_SECONDARY
        } else {
            Token::TEXT_PRIMARY
        };
        emit_glyphs(
            label_glyphs,
            text_tok,
            z + 3,
            &mut primitives,
            &mut payloads,
        );
    }

    let cursor = if desc.editing {
        CursorKind::Text
    } else {
        CursorKind::Pointer
    };
    let hit = (!state.disabled).then(|| {
        HitRegion::new(node, CONTROL_LAYER, u32::from(z), r)
            .with_shape(Shape::Rounded {
                radii: [TEXT_INPUT_RADIUS; 4],
                corner_n: 2.0,
            })
            .with_cursor(cursor)
    });

    let mut a11y = if desc.editing {
        A11yNode::new(Role::TextInput, desc.label.clone(), r)
            .with_value(desc.text.clone())
            .disabled(state.disabled)
    } else {
        A11yNode::new(Role::Button, desc.label.clone(), r)
            .with_value(desc.text.clone())
            .clickable()
            .disabled(state.disabled)
    };
    if let Some(err) = &desc.error_message {
        a11y = a11y.with_description(err.clone());
    }

    let text_input_mode = if !state.disabled && desc.editing {
        unbound_input::TextInputMode::active_with_cursor_area(
            true,
            [r.origin.x, r.origin.y, r.size.x, r.size.y],
        )
    } else {
        unbound_input::TextInputMode::None
    };

    let mut out = WidgetOutput {
        primitives,
        payloads,
        hit,
        a11y: Some(a11y),
        focusable: !state.disabled,
        text_input_mode,
        ..Default::default()
    };
    if out.focusable {
        out.push_focus_node(
            unbound_input::FocusNode::new(unbound_input::FocusId::new(node))
                .with_text_input(text_input_mode)
                .with_shortcut_context(unbound_input::commands::builtin_contexts::INLINE_EDIT),
        );
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use unbound_headless::{FrameBuilder, Harness, NodeKind};

    #[test]
    fn inline_editable_text_commit_cancel_and_blur_flows() {
        let mut st = InlineEditableTextState::new("Preset Alpha")
            .with_trigger(EditTrigger::DoubleClick)
            .with_blur_behavior(BlurBehavior::Commit);

        assert_eq!(st.on_click(1), InlineEditEvent::None);
        assert!(!st.is_editing());

        assert_eq!(st.on_click(2), InlineEditEvent::EnteredEdit);
        assert!(st.is_editing());
        assert_eq!(st.draft().selected_text(), Some("Preset Alpha"));

        st.set_draft_text("Temporary");
        assert_eq!(st.handle_named_key("Escape"), InlineEditEvent::Cancelled);
        assert!(!st.is_editing());
        assert_eq!(st.value(), "Preset Alpha");

        st.begin_edit();
        st.set_draft_text("  Preset Beta  ");
        assert_eq!(
            st.handle_named_key("Enter"),
            InlineEditEvent::Committed("Preset Beta".to_owned())
        );
        assert!(!st.is_editing());
        assert_eq!(st.value(), "Preset Beta");

        st.begin_edit();
        st.set_draft_text("Preset Gamma");
        assert_eq!(
            st.on_blur(),
            InlineEditEvent::Committed("Preset Gamma".to_owned())
        );
        assert_eq!(st.value(), "Preset Gamma");
    }

    #[test]
    fn inline_editable_text_validation_rejects_empty_and_custom_error() {
        let mut st = InlineEditableTextState::new("Scene A");
        st.begin_edit();
        st.set_draft_text("   ");
        assert_eq!(
            st.commit(),
            InlineEditEvent::ValidationFailed("Value cannot be empty".to_owned())
        );
        assert!(st.is_editing());
        assert!(st.validation_error().is_some());

        st.set_draft_text("bad/name");
        let ev = st.commit_with_validator(|v| {
            if v.contains('/') {
                Err("Name cannot contain '/'".to_owned())
            } else {
                Ok(())
            }
        });
        assert_eq!(
            ev,
            InlineEditEvent::ValidationFailed("Name cannot contain '/'".to_owned())
        );
        assert!(st.is_editing());
        assert_eq!(st.value(), "Scene A");
    }

    #[test]
    fn inline_editable_text_a11y_role_transition_and_stable_shape() {
        let rect = Rect::new(20.0, 20.0, 220.0, 32.0);
        let display_desc = InlineEditableTextDesc::new(rect, "Title");
        let edit_desc = InlineEditableTextDesc::new(rect, "Title").with_editing(true);

        let display_out = emit_inline_editable_text(1, &display_desc, ControlState::default(), &[]);
        let edit_out = emit_inline_editable_text(1, &edit_desc, ControlState::default(), &[]);
        assert_eq!(display_out.a11y.as_ref().unwrap().role, Role::Button);
        assert_eq!(edit_out.a11y.as_ref().unwrap().role, Role::TextInput);
        assert_eq!(display_out.primitives.len(), edit_out.primitives.len());

        let base = display_out.primitives.len();
        for phase in [
            PointerPhase::Idle,
            PointerPhase::Hovered,
            PointerPhase::Pressed,
        ] {
            for focused in [false, true] {
                for disabled in [false, true] {
                    for selected in [false, true] {
                        let st = ControlState {
                            phase,
                            focused,
                            focus_visible: focused,
                            disabled,
                            selected,
                        };
                        assert_eq!(
                            emit_inline_editable_text(1, &display_desc, st, &[])
                                .primitives
                                .len(),
                            base
                        );
                    }
                }
            }
        }

        let viewport = Rect::new(0.0, 0.0, 1280.0, 720.0);
        let mut frame = FrameBuilder::new(viewport);
        frame.open(NodeKind::Container, viewport, "Root");
        frame.open(
            NodeKind::Interactive {
                min_size: NodeKind::DEFAULT_MIN_SIZE,
                occluded: false,
            },
            rect,
            "InlineEditableText",
        );
        frame.close();
        frame.close();
        assert!(Harness::assert_clean(&frame.build()).is_clean());
    }
}
