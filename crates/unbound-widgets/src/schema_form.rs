
use accesskit::Role;
use rustc_hash::FxHashMap;
use unbound_a11y::A11yNode;
use unbound_input::{CursorKind, HitRegion};
use unbound_math::{Rect, Vec2};
use unbound_text::GlyphQuad;
use unbound_theme::Token;

use crate::elided_text::{ElideMode, elide_text_with_measure};
use crate::primitive::{glyphs as emit_glyphs, outlined, surface};
use crate::{ControlState, PointerPhase, WidgetOutput};

const LAYER: unbound_input::HitLayer = unbound_input::HitLayer::Flow;

const FIELD_HEIGHT: f32 = 32.0;
const FIELD_RADIUS: f32 = 4.0;
const FIELD_GAP: f32 = 16.0;
const LABEL_LEFT_INSET: f32 = 12.0;
const LABEL_RIGHT_PADDING: f32 = 4.0;
const MIN_CONTROL_WIDTH: f32 = 32.0;

pub const LABEL_CONTROL_GAP: f32 = 12.0;
pub const TRAILING_ACTION_GAP: f32 = 8.0;
pub const DEFAULT_TRAILING_ACTION_WIDTH: f32 = 76.0;
pub const DEFAULT_LABEL_MIN_WIDTH: f32 = 160.0;
pub const DEFAULT_LABEL_MAX_WIDTH: f32 = 360.0;
pub const DEFAULT_LABEL_MAX_RATIO: f32 = 0.45;
pub const LABEL_FONT_SIZE: f32 = 12.0;

#[must_use]
pub const fn schema_form_trailing_action_node(node: u64, row_index: usize) -> u64 {
    node.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ (0x5F00 + row_index as u64)
}

#[inline]
const fn is_wide_cjk_char(ch: char) -> bool {
    matches!(
        ch as u32,
        0x3000..=0x30FF
            | 0x3400..=0x4DBF
            | 0x4E00..=0x9FFF
            | 0xAC00..=0xD7AF
            | 0xF900..=0xFAFF
            | 0xFF00..=0xFFEF
            | 0x20000..=0x2FA1F
    )
}

#[must_use]
pub fn estimate_label_text_width(text: &str, font_size: f32) -> f32 {
    if text.is_empty() || !font_size.is_finite() || font_size <= 0.0 {
        return 0.0;
    }
    let mut width = 0.0_f32;
    for ch in text.chars() {
        let factor = if is_wide_cjk_char(ch) {
            1.0
        } else if ch.is_ascii_whitespace() {
            0.35
        } else if ch.is_ascii_uppercase() {
            0.65
        } else if ch.is_ascii() {
            0.56
        } else {
            0.75
        };
        width += font_size * factor;
    }
    width
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum FieldInheritanceState {
    #[default]
    DefaultValue,
    InheritedFrom(String),
    Overridden,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SchemaFormEvent {
    ResetDot(usize),
    ControlClicked(usize),
    TrailingAction(usize),
}

#[derive(Clone, Debug, PartialEq)]
pub enum SchemaValue {
    Bool(bool),
    Number(f64),
    Text(String),
    EnumIndex(usize),
    ColorRgba([u8; 4]),
    Vec3([f32; 3]),
}

impl SchemaValue {
    #[must_use]
    pub fn display_text(&self, kind: &SchemaFieldKind) -> String {
        match (self, kind) {
            (Self::Bool(on), _) => {
                if *on {
                    "● Enabled (true)".to_owned()
                } else {
                    "○ Disabled (false)".to_owned()
                }
            }
            (Self::Number(v), SchemaFieldKind::Number { unit, .. }) => {
                if unit.is_empty() {
                    format!("{v}")
                } else {
                    format!("{v} {unit}")
                }
            }
            (Self::Number(v), _) => format!("{v}"),
            (Self::Text(s), SchemaFieldKind::Text { placeholder, .. }) => {
                if s.is_empty() {
                    (*placeholder).to_owned()
                } else {
                    s.clone()
                }
            }
            (Self::Text(s), _) => s.clone(),
            (Self::EnumIndex(idx), SchemaFieldKind::Select { options }) => options
                .get(*idx)
                .cloned()
                .unwrap_or_else(|| format!("#{idx}")),
            (Self::EnumIndex(idx), _) => format!("#{idx}"),
            (Self::ColorRgba([r, g, b, a]), _) => {
                format!("#{r:02X}{g:02X}{b:02X}{a:02X}")
            }
            (Self::Vec3([x, y, z]), _) => format!("[{x:.2}, {y:.2}, {z:.2}]"),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum SchemaFieldKind {
    Switch,
    Number {
        min: f64,
        max: f64,
        step: f64,
        unit: &'static str,
    },
    Text {
        placeholder: &'static str,
        required: bool,
    },
    FilePath {
        extensions: &'static [&'static str],
    },
    Select {
        options: Vec<String>,
    },
    Color,
    Vec3,
    ReadOnly,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SchemaFieldSpec {
    pub key: String,
    pub label: String,
    pub section: String,
    pub kind: SchemaFieldKind,
    pub default_value: SchemaValue,
    pub enabled_when_field: Option<String>,
    pub inheritance: FieldInheritanceState,
    pub trailing_action_label: Option<String>,
}

impl SchemaFieldSpec {
    #[must_use]
    pub fn new(
        key: impl Into<String>,
        label: impl Into<String>,
        section: impl Into<String>,
        kind: SchemaFieldKind,
        default_value: SchemaValue,
    ) -> Self {
        Self {
            key: key.into(),
            label: label.into(),
            section: section.into(),
            kind,
            default_value,
            enabled_when_field: None,
            inheritance: FieldInheritanceState::DefaultValue,
            trailing_action_label: None,
        }
    }

    #[must_use]
    pub fn enabled_when(mut self, controlling_bool_key: impl Into<String>) -> Self {
        self.enabled_when_field = Some(controlling_bool_key.into());
        self
    }

    #[must_use]
    pub fn with_inheritance(mut self, inheritance: FieldInheritanceState) -> Self {
        self.inheritance = inheritance;
        self
    }

    #[must_use]
    pub fn with_trailing_action(mut self, label: impl Into<String>) -> Self {
        self.trailing_action_label = Some(label.into());
        self
    }

    #[must_use]
    pub fn full_label_text(&self) -> String {
        self.full_label_text_with(&SchemaInheritanceLabels::default())
    }

    #[must_use]
    pub fn full_label_text_with(&self, labels: &SchemaInheritanceLabels) -> String {
        labels.format_label(&self.label, &self.inheritance)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SchemaInheritanceLabels {
    pub overridden: String,
    pub inherited_prefix: String,
}

impl Default for SchemaInheritanceLabels {
    fn default() -> Self {
        Self {
            overridden: "override".to_owned(),
            inherited_prefix: "inherited".to_owned(),
        }
    }
}

impl SchemaInheritanceLabels {
    #[must_use]
    pub fn new(overridden: impl Into<String>, inherited_prefix: impl Into<String>) -> Self {
        Self {
            overridden: overridden.into(),
            inherited_prefix: inherited_prefix.into(),
        }
    }

    #[must_use]
    pub fn format_label(&self, label: &str, inheritance: &FieldInheritanceState) -> String {
        match inheritance {
            FieldInheritanceState::DefaultValue => label.to_owned(),
            FieldInheritanceState::InheritedFrom(parent) => {
                format!("{label} [{}:{parent}]", self.inherited_prefix)
            }
            FieldInheritanceState::Overridden => {
                format!("{label} [{}]", self.overridden)
            }
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub struct SchemaLabelColumnConfig {
    pub adaptive: bool,
    pub min_width: f32,
    pub max_width: f32,
    pub max_ratio: f32,
    pub gap: f32,
}

impl Default for SchemaLabelColumnConfig {
    fn default() -> Self {
        Self {
            adaptive: true,
            min_width: DEFAULT_LABEL_MIN_WIDTH,
            max_width: DEFAULT_LABEL_MAX_WIDTH,
            max_ratio: DEFAULT_LABEL_MAX_RATIO,
            gap: LABEL_CONTROL_GAP,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct SchemaFormRowLayout {
    pub index: usize,
    pub row_rect: Rect,
    pub dot_rect: Rect,
    pub label_rect: Rect,
    pub display_label: String,
    pub label_elided: bool,
    pub control_rect: Rect,
    pub trailing_action_rect: Option<Rect>,
}

#[derive(Clone, Debug, Default)]
pub struct SchemaFormState {
    values: FxHashMap<String, SchemaValue>,
    errors: FxHashMap<String, String>,
    last_event: Option<SchemaFormEvent>,
}

impl SchemaFormState {
    #[must_use]
    pub fn from_schema(fields: &[SchemaFieldSpec]) -> Self {
        let mut values = FxHashMap::default();
        for f in fields {
            values.insert(f.key.clone(), f.default_value.clone());
        }
        Self {
            values,
            errors: FxHashMap::default(),
            last_event: None,
        }
    }

    #[must_use]
    pub fn get(&self, key: &str) -> Option<&SchemaValue> {
        self.values.get(key)
    }

    pub fn set(&mut self, key: impl Into<String>, value: SchemaValue) {
        self.values.insert(key.into(), value);
    }

    #[must_use]
    pub const fn values(&self) -> &FxHashMap<String, SchemaValue> {
        &self.values
    }

    #[must_use]
    pub fn is_modified(&self, spec: &SchemaFieldSpec) -> bool {
        self.values
            .get(&spec.key)
            .is_some_and(|v| *v != spec.default_value)
    }

    pub fn reset_field(&mut self, spec: &SchemaFieldSpec) {
        self.values
            .insert(spec.key.clone(), spec.default_value.clone());
        self.errors.remove(&spec.key);
    }

    pub fn reset_all(&mut self, fields: &[SchemaFieldSpec]) {
        for f in fields {
            self.reset_field(f);
        }
    }

    #[must_use]
    pub fn is_field_enabled(&self, spec: &SchemaFieldSpec) -> bool {
        let Some(ctrl_key) = &spec.enabled_when_field else {
            return true;
        };
        matches!(self.values.get(ctrl_key), Some(SchemaValue::Bool(true)))
    }

    pub fn validate(&mut self, fields: &[SchemaFieldSpec]) -> bool {
        self.errors.clear();
        for f in fields {
            if !self.is_field_enabled(f) {
                continue;
            }
            if let (SchemaFieldKind::Text { required: true, .. }, Some(SchemaValue::Text(s))) =
                (&f.kind, self.values.get(&f.key))
            {
                if s.trim().is_empty() {
                    self.errors
                        .insert(f.key.clone(), format!("{} is required", f.label));
                }
            }
        }
        self.errors.is_empty()
    }

    #[must_use]
    pub const fn errors(&self) -> &FxHashMap<String, String> {
        &self.errors
    }

    pub fn record_event(&mut self, event: SchemaFormEvent) {
        self.last_event = Some(event);
    }

    #[must_use]
    pub const fn last_event(&self) -> Option<&SchemaFormEvent> {
        self.last_event.as_ref()
    }

    pub fn take_last_event(&mut self) -> Option<SchemaFormEvent> {
        self.last_event.take()
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct SchemaFormDesc {
    pub rect: Rect,
    pub fields: Vec<SchemaFieldSpec>,
    pub row_height: f32,
    pub z: u16,
    pub label_column: SchemaLabelColumnConfig,
    pub trailing_action_width: f32,
    pub inheritance_labels: SchemaInheritanceLabels,
}

impl SchemaFormDesc {
    #[must_use]
    pub fn new(rect: Rect, fields: Vec<SchemaFieldSpec>) -> Self {
        Self {
            rect,
            fields,
            row_height: FIELD_HEIGHT + FIELD_GAP,
            z: 10,
            label_column: SchemaLabelColumnConfig::default(),
            trailing_action_width: DEFAULT_TRAILING_ACTION_WIDTH,
            inheritance_labels: SchemaInheritanceLabels::default(),
        }
    }

    #[must_use]
    pub fn form(fields: Vec<SchemaFieldSpec>) -> Self {
        Self::new(Rect::ZERO, fields)
    }

    #[must_use]
    pub const fn with_label_column(mut self, config: SchemaLabelColumnConfig) -> Self {
        self.label_column = config;
        self
    }

    #[must_use]
    pub const fn with_label_width_bounds(mut self, min_width: f32, max_width: f32) -> Self {
        self.label_column.min_width = min_width;
        self.label_column.max_width = max_width;
        self
    }

    #[must_use]
    pub const fn with_label_max_ratio(mut self, max_ratio: f32) -> Self {
        self.label_column.max_ratio = max_ratio;
        self
    }

    #[must_use]
    pub const fn with_adaptive_label_column(mut self, adaptive: bool) -> Self {
        self.label_column.adaptive = adaptive;
        self
    }

    #[must_use]
    pub const fn with_trailing_action_width(mut self, width: f32) -> Self {
        self.trailing_action_width = width;
        self
    }

    #[must_use]
    pub fn with_inheritance_labels(mut self, labels: SchemaInheritanceLabels) -> Self {
        self.inheritance_labels = labels;
        self
    }

    #[must_use]
    pub fn with_locale(self, locale: crate::Locale) -> Self {
        self.with_inheritance_labels(SchemaInheritanceLabels::for_locale(locale))
    }

    #[must_use]
    pub fn has_custom_inheritance_labels(&self) -> bool {
        self.inheritance_labels != SchemaInheritanceLabels::default()
    }

    #[must_use]
    pub fn format_field_label(&self, field: &SchemaFieldSpec) -> String {
        field.full_label_text_with(&self.inheritance_labels)
    }

    #[must_use]
    pub fn resolve_label_column_width(&self, form_width: f32) -> f32 {
        let safe_w = if form_width.is_finite() {
            form_width.max(0.0)
        } else {
            0.0
        };
        let min_w = self.label_column.min_width.max(48.0);
        let max_w = self.label_column.max_width.max(min_w);
        let ratio = self.label_column.max_ratio.clamp(0.15, 0.70);
        let upper = (safe_w * ratio).min(max_w).max(36.0);
        let effective_min = min_w.min(upper);

        if !self.label_column.adaptive {
            return (safe_w * 0.36).clamp(effective_min, upper);
        }

        let max_text_w = self.fields.iter().fold(0.0_f32, |acc, field| {
            let full = self.format_field_label(field);
            acc.max(estimate_label_text_width(&full, LABEL_FONT_SIZE))
        });
        let desired = LABEL_LEFT_INSET + max_text_w + LABEL_RIGHT_PADDING;
        desired.clamp(effective_min, upper)
    }

    #[must_use]
    pub fn layout_rows_in(&self, rect: Rect) -> Vec<SchemaFormRowLayout> {
        let label_col_w = self.resolve_label_column_width(rect.size.x);
        let gap = self.label_column.gap.max(LABEL_CONTROL_GAP);
        let mut rows = Vec::with_capacity(self.fields.len());

        for (idx, field) in self.fields.iter().enumerate() {
            let y = rect.origin.y + 10.0 + idx as f32 * self.row_height;
            let row_rect = Rect::new(
                rect.origin.x + 8.0,
                y,
                (rect.size.x - 16.0).max(40.0),
                FIELD_HEIGHT,
            );
            let dot_rect = Rect::new(row_rect.origin.x + 2.0, row_rect.center().y - 3.0, 6.0, 6.0);

            let label_x = row_rect.origin.x + LABEL_LEFT_INSET;
            let label_w = (label_col_w - LABEL_LEFT_INSET).max(24.0);
            let label_rect = Rect::new(label_x, row_rect.origin.y, label_w, FIELD_HEIGHT);

            let full_label = self.format_field_label(field);
            let elided =
                elide_text_with_measure(&full_label, label_rect.size.x, ElideMode::End, |sample| {
                    estimate_label_text_width(sample, LABEL_FONT_SIZE)
                });

            let ctrl_x = label_rect.max().x + gap;
            let available = (row_rect.max().x - ctrl_x).max(0.0);
            let (ctrl_w, trailing_action_rect) = if field.trailing_action_label.is_some() {
                let max_action_w = (available - MIN_CONTROL_WIDTH - TRAILING_ACTION_GAP).max(0.0);
                let action_w = self.trailing_action_width.max(32.0).min(max_action_w);
                if action_w > 0.0 {
                    let action_x = row_rect.max().x - action_w;
                    let cw = (action_x - TRAILING_ACTION_GAP - ctrl_x).max(MIN_CONTROL_WIDTH);
                    (
                        cw,
                        Some(Rect::new(
                            action_x,
                            row_rect.origin.y,
                            action_w,
                            FIELD_HEIGHT,
                        )),
                    )
                } else {
                    (available.max(MIN_CONTROL_WIDTH), None)
                }
            } else {
                (available.max(MIN_CONTROL_WIDTH), None)
            };

            let control_rect = Rect::new(ctrl_x, row_rect.origin.y, ctrl_w, FIELD_HEIGHT);

            rows.push(SchemaFormRowLayout {
                index: idx,
                row_rect,
                dot_rect,
                label_rect,
                display_label: elided.display,
                label_elided: elided.was_elided,
                control_rect,
                trailing_action_rect,
            });
        }

        rows
    }

    #[must_use]
    pub fn layout_rows(&self) -> Vec<SchemaFormRowLayout> {
        self.layout_rows_in(self.rect)
    }

    #[must_use]
    pub fn hit_test_in(&self, rect: Rect, pos: Vec2) -> Option<SchemaFormEvent> {
        for row in self.layout_rows_in(rect) {
            if !row.row_rect.contains_point(pos) {
                continue;
            }
            if let Some(action_r) = row.trailing_action_rect {
                if action_r.contains_point(pos) {
                    return Some(SchemaFormEvent::TrailingAction(row.index));
                }
            }
            if pos.x <= row.dot_rect.max().x + 12.0 {
                return Some(SchemaFormEvent::ResetDot(row.index));
            }
            if row.control_rect.contains_point(pos) {
                return Some(SchemaFormEvent::ControlClicked(row.index));
            }
            return None;
        }
        None
    }

    #[must_use]
    pub fn hit_test(&self, pos: Vec2) -> Option<SchemaFormEvent> {
        self.hit_test_in(self.rect, pos)
    }
}

#[must_use]
pub fn emit_schema_form(
    node: u64,
    desc: &SchemaFormDesc,
    state: &SchemaFormState,
    control: ControlState,
    glyphs: &[GlyphQuad],
) -> WidgetOutput {
    let rows = desc.layout_rows();
    let trailing_count = rows
        .iter()
        .filter(|row| row.trailing_action_rect.is_some())
        .count();
    let mut primitives = Vec::with_capacity(2 + rows.len() * 3 + trailing_count + glyphs.len());
    let mut payloads = Vec::with_capacity(glyphs.len());
    let r = desc.rect;
    let z = desc.z;

    let outer_border = if !control.disabled && control.phase == PointerPhase::Hovered {
        Token::OUTLINE_STRONG
    } else {
        Token::CARD_BORDER
    };
    primitives.push(outlined(r, 8.0, Token::SURFACE, outer_border, 1.0, 0.0, z));

    let mut pending_sub_controls: Vec<(u64, HitRegion, A11yNode, bool)> =
        Vec::with_capacity(trailing_count);

    for (row, field) in rows.iter().zip(desc.fields.iter()) {
        let enabled = !control.disabled && state.is_field_enabled(field);
        let modified = state.is_modified(field)
            || matches!(field.inheritance, FieldInheritanceState::Overridden);

        let dot_tok = if modified {
            Token::PRIMARY
        } else if matches!(field.inheritance, FieldInheritanceState::InheritedFrom(_)) {
            Token::ACCENT
        } else {
            Token::NONE
        };
        primitives.push(surface(row.dot_rect, 3.0, dot_tok, z + 1));

        let (fill, border) = if !enabled {
            (Token::CONTROL_DISABLED_BG, Token::CONTROL_DISABLED_BORDER)
        } else if state.errors.contains_key(&field.key) {
            (Token::INPUT_BG, Token::INPUT_BORDER_ERROR)
        } else {
            (Token::INPUT_BG, Token::CONTROL_STROKE)
        };
        primitives.push(outlined(
            row.control_rect,
            FIELD_RADIUS,
            fill,
            border,
            1.0,
            0.0,
            z + 1,
        ));

        if let (Some(action_r), Some(action_label)) = (
            row.trailing_action_rect,
            field.trailing_action_label.as_ref(),
        ) {
            let (action_fill, action_border) = if !enabled {
                (Token::CONTROL_DISABLED_BG, Token::CONTROL_DISABLED_BORDER)
            } else {
                (Token::SURFACE_RAISED, Token::CONTROL_STROKE)
            };
            primitives.push(outlined(
                action_r,
                FIELD_RADIUS,
                action_fill,
                action_border,
                1.0,
                0.0,
                z + 1,
            ));

            if !control.disabled {
                let sub_id = schema_form_trailing_action_node(node, row.index);
                let hit = HitRegion::new(sub_id, LAYER, u32::from(z + 2), action_r)
                    .with_cursor(CursorKind::Pointer);
                let a11y = A11yNode::new(Role::Button, action_label.clone(), action_r)
                    .clickable()
                    .disabled(!enabled);
                pending_sub_controls.push((sub_id, hit, a11y, enabled));
            }
        }

        let div_r = Rect::new(
            row.row_rect.origin.x,
            row.row_rect.origin.y + desc.row_height - 1.0,
            row.row_rect.size.x,
            1.0,
        );
        primitives.push(surface(div_r, 0.0, Token::DIVIDER, z + 1));
    }

    emit_glyphs(
        glyphs,
        Token::TEXT_PRIMARY,
        z + 2,
        &mut primitives,
        &mut payloads,
    );
    let focus_visual = (control.focus_visible && !control.disabled)
        .then(|| crate::FocusVisualSpec::standard(r, 8.0));

    let mut out = WidgetOutput {
        primitives,
        payloads,
        hit: (!control.disabled)
            .then(|| HitRegion::new(node, LAYER, u32::from(z), r).with_cursor(CursorKind::Pointer)),
        a11y: Some(A11yNode::new(Role::Form, "Schema Form", r).disabled(control.disabled)),
        focusable: !control.disabled,
        focus_visual,
        ..Default::default()
    };

    for (sub_id, hit, a11y, focusable) in pending_sub_controls {
        out.with_sub_control(sub_id, hit, a11y, focusable);
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn schema_form_tracks_modifications_dependencies_and_validation() {
        let fields = vec![
            SchemaFieldSpec::new(
                "exe_path",
                "Executable",
                "Target",
                SchemaFieldKind::Text {
                    placeholder: "Select .exe",
                    required: true,
                },
                SchemaValue::Text(String::new()),
            ),
            SchemaFieldSpec::new(
                "auto_capture",
                "Auto Capture",
                "Capture",
                SchemaFieldKind::Switch,
                SchemaValue::Bool(false),
            ),
            SchemaFieldSpec::new(
                "capture_frame",
                "Frame Index",
                "Capture",
                SchemaFieldKind::Number {
                    min: 1.0,
                    max: 10000.0,
                    step: 1.0,
                    unit: "frame",
                },
                SchemaValue::Number(100.0),
            )
            .enabled_when("auto_capture"),
        ];

        let mut state = SchemaFormState::from_schema(&fields);
        assert!(!state.is_field_enabled(&fields[2]));
        assert!(!state.validate(&fields));
        assert!(state.errors().contains_key("exe_path"));

        state.set("exe_path", SchemaValue::Text("D:/game/demo.exe".into()));
        state.set("auto_capture", SchemaValue::Bool(true));
        assert!(state.is_field_enabled(&fields[2]));
        assert!(state.is_modified(&fields[0]));
        assert!(state.validate(&fields));

        state.reset_field(&fields[0]);
        assert!(!state.is_modified(&fields[0]));
    }

    #[test]
    fn schema_form_supports_localized_inheritance_labels() {
        let fields = vec![
            SchemaFieldSpec::new(
                "fps_cap",
                "FPS Cap",
                "Performance",
                SchemaFieldKind::Text {
                    placeholder: "",
                    required: false,
                },
                SchemaValue::Text("120".into()),
            )
            .with_inheritance(FieldInheritanceState::Overridden),
            SchemaFieldSpec::new(
                "backend",
                "Capture Backend",
                "Capture",
                SchemaFieldKind::Text {
                    placeholder: "",
                    required: false,
                },
                SchemaValue::Text("Vulkan".into()),
            )
            .with_inheritance(FieldInheritanceState::InheritedFrom("global".into())),
        ];

        let default_desc = SchemaFormDesc::new(Rect::new(0.0, 0.0, 800.0, 160.0), fields.clone());
        let default_rows = default_desc.layout_rows();
        assert_eq!(default_rows[0].display_label, "FPS Cap [override]");
        assert_eq!(
            default_rows[1].display_label,
            "Capture Backend [inherited:global]"
        );

        let custom_desc = SchemaFormDesc::new(Rect::new(0.0, 0.0, 800.0, 160.0), fields)
            .with_inheritance_labels(SchemaInheritanceLabels::new("custom", "from"));
        let custom_rows = custom_desc.layout_rows();
        assert_eq!(custom_rows[0].display_label, "FPS Cap [custom]");
        assert_eq!(
            custom_rows[1].display_label,
            "Capture Backend [from:global]"
        );
    }
}
