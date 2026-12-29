
use accesskit::Role;
use rustc_hash::FxHashMap;
use unbound_a11y::A11yNode;
use unbound_gpu::data::{GpuPrimitiveInstance, PrimType, SubElement};
use unbound_math::{Rect, Vec2};
use unbound_text::GlyphQuad;
use unbound_theme::Token;

use crate::primitive::{instance, surface};
use crate::scroll::{ScrollState, ScrollViewDesc};
use crate::WidgetOutput;

pub const FORM_INPUT_HEIGHT: f32 = 32.0;
pub const FORM_LINE: f32 = 20.0;
pub const FORM_LABEL_GAP: f32 = 4.0;
pub const FORM_FIELD_GAP: f32 = 16.0;
pub const FORM_MESSAGE_GAP: f32 = 4.0;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FormLayout {
    #[default]
    Vertical,
    Horizontal,
}

#[derive(Clone, Debug, PartialEq)]
pub struct FormFieldDesc {
    pub label: String,
    pub required: bool,
    pub help: String,
    pub layout: FormLayout,
    pub input_height: f32,
    pub style_patch: crate::style_patch::StylePatch,
}

impl FormFieldDesc {
    #[must_use]
    pub fn new(label: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            required: false,
            help: String::new(),
            layout: FormLayout::Vertical,
            input_height: FORM_INPUT_HEIGHT,
            style_patch: crate::style_patch::StylePatch::EMPTY,
        }
    }

    #[must_use]
    pub const fn with_style_patch(mut self, patch: crate::style_patch::StylePatch) -> Self {
        self.style_patch = patch;
        self
    }

    #[must_use]
    pub fn required(mut self, required: bool) -> Self {
        self.required = required;
        self
    }

    #[must_use]
    pub fn help(mut self, help: impl Into<String>) -> Self {
        self.help = help.into();
        self
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct FormField {
    pub key: u64,
    pub desc: FormFieldDesc,
}

impl FormField {
    #[must_use]
    pub fn new(key: u64, desc: FormFieldDesc) -> Self {
        Self { key, desc }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct FormDesc {
    pub rect: Rect,
    pub label_width: f32,
    pub spacing: f32,
    pub z: u16,
}

impl FormDesc {
    #[must_use]
    pub fn new(rect: Rect) -> Self {
        Self {
            rect,
            label_width: 110.0,
            spacing: FORM_FIELD_GAP,
            z: 720,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FormFieldLayout {
    pub key: u64,
    pub label: Rect,
    pub input: Rect,
    pub message: Rect,
}

#[must_use]
pub fn layout_form(desc: &FormDesc, fields: &[FormField]) -> Vec<FormFieldLayout> {
    let mut y = desc.rect.origin.y;
    let mut layouts = Vec::with_capacity(fields.len());
    for field in fields {
        let message_height = if field.desc.help.is_empty() {
            0.0
        } else {
            FORM_LINE + FORM_MESSAGE_GAP
        };
        let (label, input, message) = match field.desc.layout {
            FormLayout::Vertical => {
                let label = Rect::new(desc.rect.origin.x, y, desc.rect.size.x, FORM_LINE);
                let input = Rect::new(
                    desc.rect.origin.x,
                    label.max().y + FORM_LABEL_GAP,
                    desc.rect.size.x,
                    field.desc.input_height,
                );
                let message = Rect::new(
                    desc.rect.origin.x,
                    input.max().y + FORM_MESSAGE_GAP,
                    desc.rect.size.x,
                    FORM_LINE,
                );
                (label, input, message)
            }
            FormLayout::Horizontal => {
                let label = Rect::new(
                    desc.rect.origin.x,
                    y + (field.desc.input_height - FORM_LINE) * 0.5,
                    desc.label_width,
                    FORM_LINE,
                );
                let input = Rect::new(
                    desc.rect.origin.x + desc.label_width,
                    y,
                    (desc.rect.size.x - desc.label_width).max(0.0),
                    field.desc.input_height,
                );
                let message = Rect::new(
                    input.origin.x,
                    input.max().y + FORM_MESSAGE_GAP,
                    input.size.x,
                    FORM_LINE,
                );
                (label, input, message)
            }
        };
        y = input.max().y + message_height + desc.spacing;
        layouts.push(FormFieldLayout {
            key: field.key,
            label,
            input,
            message,
        });
    }
    layouts
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FormState {
    errors: FxHashMap<u64, String>,
    focused: Option<u64>,
}

impl FormState {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    #[must_use]
    pub fn error(&self, key: u64) -> Option<&str> {
        self.errors.get(&key).map(String::as_str)
    }

    #[must_use]
    pub fn focused(&self) -> Option<u64> {
        self.focused
    }

    #[must_use]
    pub fn is_valid(&self) -> bool {
        self.errors.is_empty()
    }

    pub fn set_error(&mut self, key: u64, message: Option<String>) -> bool {
        match message.filter(|message| !message.is_empty()) {
            Some(message) => {
                let previous = self.errors.insert(key, message.clone());
                previous.as_deref() != Some(message.as_str())
            }
            None => self.errors.remove(&key).is_some(),
        }
    }

    pub fn validate<I>(&mut self, results: I) -> Option<u64>
    where
        I: IntoIterator<Item = (u64, Option<String>)>,
    {
        self.errors.clear();
        let mut first = None;
        for (key, message) in results {
            if let Some(message) = message.filter(|message| !message.is_empty()) {
                self.errors.insert(key, message);
                first.get_or_insert(key);
            }
        }
        self.focused = first;
        first
    }

    pub fn focus(&mut self, key: u64) {
        self.focused = Some(key);
    }

    #[must_use]
    pub fn reveal_offset(viewport: Rect, field: Rect) -> f32 {
        if field.origin.y < viewport.origin.y {
            field.origin.y - viewport.origin.y
        } else if field.max().y > viewport.max().y {
            field.max().y - viewport.max().y
        } else {
            0.0
        }
    }
}

pub fn reveal_field(
    scroll: &mut ScrollState,
    viewport: Rect,
    field: Rect,
    content_height: f32,
) -> bool {
    let delta = FormState::reveal_offset(viewport, field);
    if delta.abs() <= f32::EPSILON {
        return false;
    }
    let desc = ScrollViewDesc::new(viewport, Vec2::new(viewport.size.x, content_height));
    let before = scroll.target().y;
    scroll.scroll_by(&desc, Vec2::new(0.0, delta));
    (scroll.target().y - before).abs() > f32::EPSILON
}

pub type CustomValidatorFn = std::sync::Arc<dyn Fn(&str) -> Option<String> + Send + Sync>;

#[derive(Clone)]
pub enum ValidationRule {
    Required { message: String },
    Length {
        min: Option<usize>,
        max: Option<usize>,
        message: String,
    },
    Range {
        min: Option<f64>,
        max: Option<f64>,
        message: String,
    },
    Pattern { needle: String, message: String },
    Custom(CustomValidatorFn),
}

impl std::fmt::Debug for ValidationRule {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Required { message } => f
                .debug_struct("Required")
                .field("message", message)
                .finish(),
            Self::Length { min, max, message } => f
                .debug_struct("Length")
                .field("min", min)
                .field("max", max)
                .field("message", message)
                .finish(),
            Self::Range { min, max, message } => f
                .debug_struct("Range")
                .field("min", min)
                .field("max", max)
                .field("message", message)
                .finish(),
            Self::Pattern { needle, message } => f
                .debug_struct("Pattern")
                .field("needle", needle)
                .field("message", message)
                .finish(),
            Self::Custom(_) => f.debug_tuple("Custom").field(&"<fn>").finish(),
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct FormValidator {
    rules: Vec<ValidationRule>,
}

impl FormValidator {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    #[must_use]
    pub fn required(mut self, message: impl Into<String>) -> Self {
        self.rules.push(ValidationRule::Required {
            message: message.into(),
        });
        self
    }

    #[must_use]
    pub fn min_len(mut self, min: usize, message: impl Into<String>) -> Self {
        self.rules.push(ValidationRule::Length {
            min: Some(min),
            max: None,
            message: message.into(),
        });
        self
    }

    #[must_use]
    pub fn max_len(mut self, max: usize, message: impl Into<String>) -> Self {
        self.rules.push(ValidationRule::Length {
            min: None,
            max: Some(max),
            message: message.into(),
        });
        self
    }

    #[must_use]
    pub fn range(mut self, min: Option<f64>, max: Option<f64>, message: impl Into<String>) -> Self {
        self.rules.push(ValidationRule::Range {
            min,
            max,
            message: message.into(),
        });
        self
    }

    #[must_use]
    pub fn pattern(mut self, needle: impl Into<String>, message: impl Into<String>) -> Self {
        self.rules.push(ValidationRule::Pattern {
            needle: needle.into(),
            message: message.into(),
        });
        self
    }

    #[must_use]
    pub fn custom(mut self, f: impl Fn(&str) -> Option<String> + Send + Sync + 'static) -> Self {
        self.rules
            .push(ValidationRule::Custom(std::sync::Arc::new(f)));
        self
    }

    #[must_use]
    pub fn validate_value(&self, value: &str) -> Option<String> {
        for rule in &self.rules {
            match rule {
                ValidationRule::Required { message } => {
                    if value.trim().is_empty() {
                        return Some(message.clone());
                    }
                }
                ValidationRule::Length { min, max, message } => {
                    let len = value.chars().count();
                    if min.is_some_and(|m| len < m) || max.is_some_and(|m| len > m) {
                        return Some(message.clone());
                    }
                }
                ValidationRule::Range { min, max, message } => {
                    let Ok(parsed) = value.trim().parse::<f64>() else {
                        return Some(message.clone());
                    };
                    if min.is_some_and(|m| parsed < m) || max.is_some_and(|m| parsed > m) {
                        return Some(message.clone());
                    }
                }
                ValidationRule::Pattern { needle, message } => {
                    if !value.contains(needle.as_str()) {
                        return Some(message.clone());
                    }
                }
                ValidationRule::Custom(f) => {
                    if let Some(err) = f(value) {
                        return Some(err);
                    }
                }
            }
        }
        None
    }
}

#[derive(Clone, Debug)]
struct ManagedField {
    key: u64,
    initial: String,
    value: String,
    touched: bool,
    dirty: bool,
    validator: FormValidator,
}

#[derive(Clone, Debug, Default)]
pub struct FormController {
    fields: Vec<ManagedField>,
    state: FormState,
    submitted: bool,
}

impl FormController {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    pub fn register_field(
        &mut self,
        key: u64,
        initial: impl Into<String>,
        validator: FormValidator,
    ) {
        let initial = initial.into();
        if let Some(existing) = self.fields.iter_mut().find(|f| f.key == key) {
            existing.validator = validator;
            return;
        }
        self.fields.push(ManagedField {
            key,
            initial: initial.clone(),
            value: initial,
            touched: false,
            dirty: false,
            validator,
        });
    }

    pub fn set_value(&mut self, key: u64, value: impl Into<String>) {
        let value = value.into();
        if let Some(field) = self.fields.iter_mut().find(|f| f.key == key) {
            field.dirty = value != field.initial;
            field.value = value;
            if field.touched || self.submitted {
                let err = field.validator.validate_value(&field.value);
                self.state.set_error(key, err);
            }
        }
    }

    pub fn mark_touched(&mut self, key: u64) {
        if let Some(field) = self.fields.iter_mut().find(|f| f.key == key) {
            field.touched = true;
            let err = field.validator.validate_value(&field.value);
            self.state.set_error(key, err);
        }
    }

    #[must_use]
    pub fn value(&self, key: u64) -> Option<&str> {
        self.fields
            .iter()
            .find(|f| f.key == key)
            .map(|f| f.value.as_str())
    }

    #[must_use]
    pub fn is_touched(&self, key: u64) -> bool {
        self.fields
            .iter()
            .find(|f| f.key == key)
            .is_some_and(|f| f.touched)
    }

    #[must_use]
    pub fn is_dirty(&self, key: u64) -> bool {
        self.fields
            .iter()
            .find(|f| f.key == key)
            .is_some_and(|f| f.dirty)
    }

    #[must_use]
    pub fn any_dirty(&self) -> bool {
        self.fields.iter().any(|f| f.dirty)
    }

    pub fn reset(&mut self) {
        self.submitted = false;
        for field in &mut self.fields {
            field.value = field.initial.clone();
            field.touched = false;
            field.dirty = false;
        }
        let empty: [(u64, Option<String>); 0] = [];
        self.state.validate(empty);
    }

    #[must_use]
    pub fn state(&self) -> &FormState {
        &self.state
    }

    pub fn state_mut(&mut self) -> &mut FormState {
        &mut self.state
    }

    pub fn submit(
        &mut self,
        layouts: &[FormFieldLayout],
        scroll: Option<(&mut ScrollState, Rect, f32)>,
    ) -> Result<(), u64> {
        self.submitted = true;
        let mut results = Vec::with_capacity(self.fields.len());
        for field in &mut self.fields {
            field.touched = true;
            results.push((field.key, field.validator.validate_value(&field.value)));
        }
        if let Some(first_err) = self.state.validate(results) {
            if let Some((scroll_state, viewport, content_height)) = scroll {
                if let Some(layout) = layouts.iter().find(|l| l.key == first_err) {
                    reveal_field(scroll_state, viewport, layout.input, content_height);
                }
            }
            Err(first_err)
        } else {
            Ok(())
        }
    }
}

#[must_use]
pub fn required_marker(rect: Rect, z: u16) -> Vec<GpuPrimitiveInstance> {
    vec![
        instance(
            Rect::new(
                rect.origin.x,
                rect.origin.y + rect.size.y * 0.5 - 2.0,
                4.0,
                4.0,
            ),
            [2.0; 4],
            Token::ERROR,
            Token::NONE,
            0.0,
            0.0,
            PrimType::RoundedRect,
            SubElement::Content,
            z,
        ),
        instance(
            Rect::new(
                rect.origin.x + 2.0,
                rect.origin.y + rect.size.y - 1.0,
                2.0,
                1.0,
            ),
            [0.0; 4],
            Token::ERROR,
            Token::NONE,
            0.0,
            0.0,
            PrimType::Line,
            SubElement::Content,
            z,
        ),
    ]
}

#[must_use]
pub fn emit_form_root(rect: Rect, label: impl Into<String>) -> WidgetOutput {
    WidgetOutput {
        a11y: Some(A11yNode::new(Role::Form, label.into(), rect)),
        ..WidgetOutput::default()
    }
}

#[must_use]
pub fn emit_form_label(
    field: &FormField,
    layout: &FormFieldLayout,
    glyphs: &mut [GlyphQuad],
) -> WidgetOutput {
    emit_form_label_with_defaults(field, layout, glyphs, None)
}

#[must_use]
pub fn emit_form_label_with_defaults(
    field: &FormField,
    layout: &FormFieldLayout,
    glyphs: &mut [GlyphQuad],
    style_defaults: Option<&crate::style_patch::WidgetStyleDefaults>,
) -> WidgetOutput {
    let patch = crate::style_patch::resolve_patch_with_defaults(
        field.desc.style_patch,
        style_defaults,
        crate::style_patch::WidgetStyleKind::FormField,
    );
    let mut primitives = Vec::new();
    let mut payloads = Vec::with_capacity(glyphs.len());
    if field.desc.required {
        primitives.extend(required_marker(layout.label, 0));
    }
    if !glyphs.is_empty() {
        crate::primitive::glyphs(
            glyphs,
            patch.fg.unwrap_or(Token::TEXT_SECONDARY),
            0,
            &mut primitives,
            &mut payloads,
        );
    }
    let mut a11y = A11yNode::new(Role::Label, field.desc.label.clone(), layout.label);
    a11y.description = field.desc.help.clone();
    WidgetOutput {
        primitives,
        payloads,
        hit: None,
        a11y: Some(a11y),
        focusable: false,
        ..Default::default()
    }
}

#[must_use]
pub fn emit_form_message(
    field: &FormField,
    layout: &FormFieldLayout,
    error: Option<&str>,
    glyphs: &mut [GlyphQuad],
    z: u16,
) -> WidgetOutput {
    emit_form_message_with_defaults(field, layout, error, glyphs, z, None)
}

#[must_use]
pub fn emit_form_message_with_defaults(
    field: &FormField,
    layout: &FormFieldLayout,
    error: Option<&str>,
    glyphs: &mut [GlyphQuad],
    z: u16,
    style_defaults: Option<&crate::style_patch::WidgetStyleDefaults>,
) -> WidgetOutput {
    let patch = crate::style_patch::resolve_patch_with_defaults(
        field.desc.style_patch,
        style_defaults,
        crate::style_patch::WidgetStyleKind::FormField,
    );
    let mut primitives = Vec::new();
    let mut payloads = Vec::with_capacity(glyphs.len());
    let has_message = error.is_some() || !field.desc.help.is_empty();
    let radius = patch.radius.unwrap_or(0.0);
    if has_message {
        primitives.push(surface(
            layout.message,
            radius,
            if error.is_some() {
                patch.bg.unwrap_or(Token::ERROR_SOFT)
            } else {
                patch.bg.unwrap_or(Token::NONE)
            },
            z,
        ));
    }
    if error.is_some() {
        primitives.push(instance(
            Rect::new(
                layout.message.origin.x,
                layout.message.origin.y + 1.0,
                2.0,
                layout.message.size.y - 2.0,
            ),
            [1.0; 4],
            patch.accent.unwrap_or(Token::ERROR),
            Token::NONE,
            0.0,
            0.0,
            PrimType::RoundedRect,
            SubElement::Content,
            z,
        ));
    }
    crate::primitive::glyphs(
        glyphs,
        if error.is_some() {
            patch.accent.unwrap_or(Token::ERROR)
        } else {
            patch.fg.unwrap_or(Token::TEXT_SECONDARY)
        },
        z,
        &mut primitives,
        &mut payloads,
    );

    let mut a11y = A11yNode::new(
        Role::Label,
        error.unwrap_or(&field.desc.help).to_owned(),
        layout.message,
    );
    a11y.description = field.desc.label.clone();
    WidgetOutput {
        primitives,
        payloads,
        hit: None,
        a11y: Some(a11y),
        focusable: false,
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fields() -> Vec<FormField> {
        vec![
            FormField::new(
                1,
                FormFieldDesc::new("Name").required(true).help("Full name"),
            ),
            FormField::new(2, FormFieldDesc::new("Email").required(true)),
        ]
    }

    #[test]
    fn vertical_fields_stack_labels_inputs_and_messages() {
        let desc = FormDesc::new(Rect::new(0.0, 0.0, 320.0, 400.0));
        let layouts = layout_form(&desc, &fields());
        assert_eq!(layouts.len(), 2);
        assert!(layouts[0].label.max().y <= layouts[0].input.origin.y);
        assert!(layouts[0].message.origin.y > layouts[0].input.max().y);
        assert!(layouts[1].label.origin.y > layouts[0].message.origin.y);
    }

    #[test]
    fn horizontal_fields_put_the_label_in_a_column() {
        let desc = FormDesc::new(Rect::new(0.0, 0.0, 320.0, 400.0));
        let mut field = FormFieldDesc::new("Weight");
        field.layout = FormLayout::Horizontal;
        let layouts = layout_form(&desc, &[FormField::new(1, field)]);
        assert_eq!(layouts[0].label.size.x, desc.label_width);
        assert_eq!(
            layouts[0].input.origin.x,
            desc.rect.origin.x + desc.label_width
        );
        assert!((layouts[0].input.size.x + desc.label_width - desc.rect.size.x).abs() < 1e-5);
    }

    #[test]
    fn validation_reports_and_focuses_the_first_failure() {
        let mut state = FormState::new();
        let first = state.validate([
            (1, None),
            (2, Some("required".into())),
            (3, Some("too long".into())),
        ]);
        assert_eq!(first, Some(2));
        assert_eq!(state.focused(), Some(2));
        assert_eq!(state.error(2), Some("required"));
        assert!(!state.is_valid());
        assert_eq!(state.error(1), None);
    }

    #[test]
    fn a_clean_pass_clears_previous_errors() {
        let mut state = FormState::new();
        state.validate([(1, Some("bad".into()))]);
        assert!(!state.is_valid());
        assert_eq!(state.validate([(1, None)]), None);
        assert!(state.is_valid());
        assert_eq!(state.focused(), None);
    }

    #[test]
    fn an_empty_message_counts_as_valid() {
        let mut state = FormState::new();
        assert_eq!(state.validate([(1, Some(String::new()))]), None);
        assert!(state.is_valid());
    }

    #[test]
    fn reveal_offsets_only_when_the_field_is_outside() {
        let viewport = Rect::new(0.0, 100.0, 300.0, 200.0);
        assert_eq!(
            FormState::reveal_offset(viewport, Rect::new(0.0, 120.0, 300.0, 40.0)),
            0.0
        );
        assert_eq!(
            FormState::reveal_offset(viewport, Rect::new(0.0, 40.0, 300.0, 40.0)),
            -60.0
        );
        assert_eq!(
            FormState::reveal_offset(viewport, Rect::new(0.0, 320.0, 300.0, 40.0)),
            60.0
        );
    }

    #[test]
    fn revealing_scrolls_a_spring_toward_the_field() {
        let viewport = Rect::new(0.0, 100.0, 300.0, 200.0);
        let mut scroll = ScrollState::new();
        assert!(reveal_field(
            &mut scroll,
            viewport,
            Rect::new(0.0, 400.0, 300.0, 40.0),
            1000.0
        ));
        assert!(scroll.target().y > 0.0);
        assert!(!reveal_field(
            &mut scroll,
            viewport,
            Rect::new(0.0, 150.0, 300.0, 40.0),
            1000.0
        ));
    }

    #[test]
    fn the_required_marker_has_two_primitives() {
        assert_eq!(
            required_marker(Rect::new(0.0, 0.0, 100.0, 18.0), 5).len(),
            2
        );
    }

    #[test]
    fn the_form_root_is_a_form_node() {
        let root = emit_form_root(Rect::new(0.0, 0.0, 320.0, 400.0), "Account");
        let a11y = root.a11y.expect("reachable");
        assert_eq!(a11y.role, Role::Form);
        assert_eq!(a11y.label, "Account");
        assert!(root.primitives.is_empty());
    }

    #[test]
    fn labels_and_messages_are_reachable() {
        let desc = FormDesc::new(Rect::new(0.0, 0.0, 320.0, 400.0));
        let fields = fields();
        let layouts = layout_form(&desc, &fields);
        let label = emit_form_label(&fields[0], &layouts[0], &mut []);
        assert_eq!(label.a11y.expect("reachable").role, Role::Label);
        assert_eq!(label.primitives.len(), 2);

        let message = emit_form_message(&fields[0], &layouts[0], Some("Required"), &mut [], 0);
        let a11y = message.a11y.expect("reachable");
        assert_eq!(a11y.label, "Required");
        assert_eq!(message.primitives.len(), 2, "error surface and bar");
    }
}
