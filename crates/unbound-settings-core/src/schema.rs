// lang-allow: bilingual search aliases for drag-guard settings

use std::collections::BTreeMap;
use std::fmt;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::i18n::LocalizedText;

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SettingEffectLevel {
    #[default]
    HotApply,
    SoftRestart,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum SettingSurface {
    SettingsPage {
        module_id: String,
        section_id: Option<String>,
        subpage_id: Option<String>,
    },
    ExternalPopup {
        surface_id: String,
        label: LocalizedText,
    },
}

impl SettingSurface {
    #[must_use]
    pub fn settings_page(
        module_id: impl Into<String>,
        section_id: Option<impl Into<String>>,
        subpage_id: Option<impl Into<String>>,
    ) -> Self {
        Self::SettingsPage {
            module_id: module_id.into(),
            section_id: section_id.map(Into::into),
            subpage_id: subpage_id.map(Into::into),
        }
    }

    #[must_use]
    pub fn external_popup(surface_id: impl Into<String>, label: impl Into<LocalizedText>) -> Self {
        Self::ExternalPopup {
            surface_id: surface_id.into(),
            label: label.into(),
        }
    }
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ResetScope {
    #[default]
    ItemAndDomainAndAll,
    DomainAndAllOnly,
    Excluded,
}

impl ResetScope {
    #[must_use]
    pub const fn allows_item_reset(self) -> bool {
        matches!(self, Self::ItemAndDomainAndAll)
    }

    #[must_use]
    pub const fn allows_domain_or_all_reset(self) -> bool {
        matches!(self, Self::ItemAndDomainAndAll | Self::DomainAndAllOnly)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SelectOption {
    pub value: String,
    pub label: LocalizedText,
    #[serde(default)]
    pub disabled: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub disabled_reason: Option<LocalizedText>,
}

impl SelectOption {
    #[must_use]
    pub fn new(value: impl Into<String>, label: impl Into<LocalizedText>) -> Self {
        Self {
            value: value.into(),
            label: label.into(),
            disabled: false,
            disabled_reason: None,
        }
    }

    #[must_use]
    pub const fn with_disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    #[must_use]
    pub fn with_disabled_reason(mut self, reason: impl Into<LocalizedText>) -> Self {
        self.disabled = true;
        self.disabled_reason = Some(reason.into());
        self
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ControlSpec {
    Toggle,
    Select {
        options: Vec<SelectOption>,
    },
    Slider {
        min: f64,
        max: f64,
        step: f64,
        unit: Option<String>,
    },
    NumberInput {
        min: f64,
        max: f64,
        step: f64,
        unit: Option<String>,
    },
    TextInput {
        placeholder: Option<LocalizedText>,
    },
    SecretInput {
        placeholder: Option<LocalizedText>,
    },
    ColorPicker,
    PathPicker {
        directory: bool,
    },
    KeybindingRecorder,
    Custom {
        widget_id: String,
    },
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SettingValueType {
    Bool,
    Int,
    Float,
    String,
    StringList,
    Json,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ValueConstraint {
    #[default]
    None,
    IntRange {
        min: i64,
        max: i64,
        clamp: bool,
    },
    FloatRange {
        min: f64,
        max: f64,
        clamp: bool,
    },
    StringRules {
        non_empty: bool,
        max_chars: Option<usize>,
    },
    EnumValues {
        allowed: Vec<String>,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ValidationError {
    TypeMismatch {
        key: String,
        expected: SettingValueType,
    },
    OutOfRange {
        key: String,
        detail: String,
    },
    NonFiniteFloat {
        key: String,
    },
    StringRuleViolation {
        key: String,
        detail: String,
    },
    InvalidEnumValue {
        key: String,
        value: String,
        allowed: Vec<String>,
    },
}

impl fmt::Display for ValidationError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TypeMismatch { key, expected } => {
                write!(
                    f,
                    "type mismatch for setting '{key}': expected {expected:?}"
                )
            }
            Self::OutOfRange { key, detail } => {
                write!(f, "value out of range for setting '{key}': {detail}")
            }
            Self::NonFiniteFloat { key } => {
                write!(f, "non-finite float value for setting '{key}'")
            }
            Self::StringRuleViolation { key, detail } => {
                write!(f, "string rule violation for setting '{key}': {detail}")
            }
            Self::InvalidEnumValue {
                key,
                value,
                allowed,
            } => write!(
                f,
                "invalid enum value '{value}' for setting '{key}'; allowed: {allowed:?}"
            ),
        }
    }
}

impl std::error::Error for ValidationError {}

#[derive(Clone, Debug, PartialEq)]
pub enum ValidationOutcome {
    Valid(Value),
    Clamped { value: Value, reason: String },
}

impl ValidationOutcome {
    #[must_use]
    pub fn into_value(self) -> Value {
        match self {
            Self::Valid(v) | Self::Clamped { value: v, .. } => v,
        }
    }

    #[must_use]
    pub const fn was_clamped(&self) -> bool {
        matches!(self, Self::Clamped { .. })
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SettingDefinition {
    pub id: String,
    pub domain: String,
    pub value_type: SettingValueType,
    pub constraint: ValueConstraint,
    pub default_value: Value,
    pub title: LocalizedText,
    pub description: LocalizedText,
    pub search_aliases: Vec<LocalizedText>,
    pub effect_level: SettingEffectLevel,
    pub surface: SettingSurface,
    pub reset_scope: ResetScope,
    pub sensitive: bool,
    pub control_spec: ControlSpec,
}

impl SettingDefinition {
    #[must_use]
    pub fn new(
        id: impl Into<String>,
        domain: impl Into<String>,
        value_type: SettingValueType,
        default_value: Value,
        title: impl Into<LocalizedText>,
        control_spec: ControlSpec,
    ) -> Self {
        let domain_str = domain.into();
        let surface =
            SettingSurface::settings_page(domain_str.clone(), None::<String>, None::<String>);
        Self {
            id: id.into(),
            domain: domain_str,
            value_type,
            constraint: ValueConstraint::None,
            default_value,
            title: title.into(),
            description: LocalizedText::default(),
            search_aliases: Vec::new(),
            effect_level: SettingEffectLevel::HotApply,
            surface,
            reset_scope: ResetScope::ItemAndDomainAndAll,
            sensitive: false,
            control_spec,
        }
    }

    #[must_use]
    pub fn with_description(mut self, description: impl Into<LocalizedText>) -> Self {
        self.description = description.into();
        self
    }

    #[must_use]
    pub fn with_constraint(mut self, constraint: ValueConstraint) -> Self {
        self.constraint = constraint;
        self
    }

    #[must_use]
    pub fn with_search_aliases<I, T>(mut self, aliases: I) -> Self
    where
        I: IntoIterator<Item = T>,
        T: Into<LocalizedText>,
    {
        self.search_aliases = aliases.into_iter().map(Into::into).collect();
        self
    }

    #[must_use]
    pub const fn with_effect_level(mut self, level: SettingEffectLevel) -> Self {
        self.effect_level = level;
        self
    }

    #[must_use]
    pub fn with_surface(mut self, surface: SettingSurface) -> Self {
        self.surface = surface;
        self
    }

    #[must_use]
    pub const fn with_reset_scope(mut self, scope: ResetScope) -> Self {
        self.reset_scope = scope;
        self
    }

    #[must_use]
    pub const fn with_sensitive(mut self, sensitive: bool) -> Self {
        self.sensitive = sensitive;
        self
    }

    pub fn validate(&self, input: &Value) -> Result<ValidationOutcome, ValidationError> {
        match self.value_type {
            SettingValueType::Bool => {
                if input.is_boolean() {
                    Ok(ValidationOutcome::Valid(input.clone()))
                } else {
                    Err(ValidationError::TypeMismatch {
                        key: self.id.clone(),
                        expected: SettingValueType::Bool,
                    })
                }
            }
            SettingValueType::Int => {
                let raw = input
                    .as_i64()
                    .ok_or_else(|| ValidationError::TypeMismatch {
                        key: self.id.clone(),
                        expected: SettingValueType::Int,
                    })?;
                if let ValueConstraint::IntRange { min, max, clamp } = self.constraint {
                    if min > max {
                        return Err(ValidationError::OutOfRange {
                            key: self.id.clone(),
                            detail: format!("invalid integer range [{min}, {max}]"),
                        });
                    }
                    if raw < min || raw > max {
                        if clamp {
                            let clamped = raw.clamp(min, max);
                            return Ok(ValidationOutcome::Clamped {
                                value: Value::from(clamped),
                                reason: format!("clamped {raw} into [{min}, {max}]"),
                            });
                        }
                        return Err(ValidationError::OutOfRange {
                            key: self.id.clone(),
                            detail: format!("{raw} outside [{min}, {max}]"),
                        });
                    }
                }
                Ok(ValidationOutcome::Valid(Value::from(raw)))
            }
            SettingValueType::Float => {
                let raw = input
                    .as_f64()
                    .ok_or_else(|| ValidationError::TypeMismatch {
                        key: self.id.clone(),
                        expected: SettingValueType::Float,
                    })?;
                if !raw.is_finite() {
                    return Err(ValidationError::NonFiniteFloat {
                        key: self.id.clone(),
                    });
                }
                if let ValueConstraint::FloatRange { min, max, clamp } = self.constraint {
                    if !min.is_finite() || !max.is_finite() || min > max {
                        return Err(ValidationError::OutOfRange {
                            key: self.id.clone(),
                            detail: format!("invalid float range [{min}, {max}]"),
                        });
                    }
                    if raw < min || raw > max {
                        if clamp {
                            let clamped = raw.clamp(min, max);
                            return Ok(ValidationOutcome::Clamped {
                                value: Value::from(clamped),
                                reason: format!("clamped {raw} into [{min}, {max}]"),
                            });
                        }
                        return Err(ValidationError::OutOfRange {
                            key: self.id.clone(),
                            detail: format!("{raw} outside [{min}, {max}]"),
                        });
                    }
                }
                Ok(ValidationOutcome::Valid(Value::from(raw)))
            }
            SettingValueType::String => {
                let raw = input
                    .as_str()
                    .ok_or_else(|| ValidationError::TypeMismatch {
                        key: self.id.clone(),
                        expected: SettingValueType::String,
                    })?;
                match &self.constraint {
                    ValueConstraint::StringRules {
                        non_empty,
                        max_chars,
                    } => {
                        if *non_empty && raw.trim().is_empty() {
                            return Err(ValidationError::StringRuleViolation {
                                key: self.id.clone(),
                                detail: "must not be empty".to_owned(),
                            });
                        }
                        if let Some(limit) = max_chars
                            && raw.chars().nth(*limit).is_some()
                        {
                            return Err(ValidationError::StringRuleViolation {
                                key: self.id.clone(),
                                detail: format!("exceeds maximum length of {limit} characters"),
                            });
                        }
                    }
                    ValueConstraint::EnumValues { allowed }
                        if !allowed.iter().any(|item| item == raw) =>
                    {
                        return Err(ValidationError::InvalidEnumValue {
                            key: self.id.clone(),
                            value: raw.to_owned(),
                            allowed: allowed.clone(),
                        });
                    }
                    _ => {}
                }
                Ok(ValidationOutcome::Valid(Value::String(raw.to_owned())))
            }
            SettingValueType::StringList => {
                let arr = input
                    .as_array()
                    .ok_or_else(|| ValidationError::TypeMismatch {
                        key: self.id.clone(),
                        expected: SettingValueType::StringList,
                    })?;
                if arr.iter().all(Value::is_string) {
                    Ok(ValidationOutcome::Valid(input.clone()))
                } else {
                    Err(ValidationError::TypeMismatch {
                        key: self.id.clone(),
                        expected: SettingValueType::StringList,
                    })
                }
            }
            SettingValueType::Json => Ok(ValidationOutcome::Valid(input.clone())),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct SettingSchemaRegistry {
    definitions: BTreeMap<String, SettingDefinition>,
    domain_index: BTreeMap<String, Vec<String>>,
}

impl SettingSchemaRegistry {
    #[must_use]
    pub fn new() -> Self {
        Self {
            definitions: BTreeMap::new(),
            domain_index: BTreeMap::new(),
        }
    }

    #[must_use]
    pub fn with_builtin_defaults() -> Self {
        default_builtin_schema()
    }

    pub fn register(&mut self, definition: SettingDefinition) {
        let id = definition.id.clone();
        let new_domain = definition.domain.clone();
        if let Some(prev) = self.definitions.insert(id.clone(), definition) {
            if prev.domain == new_domain {
                return;
            }
            if let Some(prev_keys) = self.domain_index.get_mut(&prev.domain) {
                prev_keys.retain(|k| k != &id);
                if prev_keys.is_empty() {
                    self.domain_index.remove(&prev.domain);
                }
            }
        }
        let keys = self.domain_index.entry(new_domain).or_default();
        if let Err(pos) = keys.binary_search(&id) {
            keys.insert(pos, id);
        }
    }

    pub fn register_many<I>(&mut self, definitions: I)
    where
        I: IntoIterator<Item = SettingDefinition>,
    {
        for def in definitions {
            self.register(def);
        }
    }

    #[must_use]
    pub fn get(&self, id: &str) -> Option<&SettingDefinition> {
        self.definitions.get(id)
    }

    #[must_use]
    pub fn contains(&self, id: &str) -> bool {
        self.definitions.contains_key(id)
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.definitions.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.definitions.is_empty()
    }

    pub fn iter(&self) -> impl Iterator<Item = &SettingDefinition> {
        self.definitions.values()
    }

    pub fn by_domain<'a>(&'a self, domain: &'a str) -> impl Iterator<Item = &'a SettingDefinition> {
        let keys = self.domain_index.get(domain).map_or(&[][..], Vec::as_slice);
        keys.iter().filter_map(|id| self.definitions.get(id))
    }

    pub fn sensitive_keys(&self) -> impl Iterator<Item = &str> {
        self.definitions
            .values()
            .filter(|def| def.sensitive)
            .map(|def| def.id.as_str())
    }

    pub fn all_keys(&self) -> impl Iterator<Item = &str> {
        self.definitions.keys().map(String::as_str)
    }
}

#[must_use]
pub fn default_builtin_schema() -> SettingSchemaRegistry {
    use crate::schema_i18n as t;

    let mut reg = SettingSchemaRegistry::new();

    let (title, desc) = t::appearance_theme();
    reg.register(
        SettingDefinition::new(
            "appearance.theme",
            "appearance",
            SettingValueType::String,
            Value::String("system".to_owned()),
            title,
            ControlSpec::Select {
                options: vec![
                    SelectOption::new("system", t::opt_theme_system()),
                    SelectOption::new("light", t::opt_theme_light()),
                    SelectOption::new("dark", t::opt_theme_dark()),
                    SelectOption::new("high_contrast", t::opt_theme_high_contrast()),
                ],
            },
        )
        .with_description(desc)
        .with_constraint(ValueConstraint::EnumValues {
            allowed: vec![
                "system".to_owned(),
                "light".to_owned(),
                "dark".to_owned(),
                "high_contrast".to_owned(),
            ],
        }),
    );
    let (title, desc) = t::appearance_backdrop_strength();
    reg.register(
        SettingDefinition::new(
            "appearance.backdrop_strength",
            "appearance",
            SettingValueType::Float,
            Value::from(1.0_f64),
            title,
            ControlSpec::Slider {
                min: 0.0,
                max: 1.0,
                step: 0.05,
                unit: None,
            },
        )
        .with_description(desc)
        .with_constraint(ValueConstraint::FloatRange {
            min: 0.0,
            max: 1.0,
            clamp: true,
        }),
    );
    let (title, desc) = t::appearance_page_background_mode();
    reg.register(
        SettingDefinition::new(
            "appearance.page_background_mode",
            "appearance",
            SettingValueType::String,
            Value::String("follow_window".to_owned()),
            title,
            ControlSpec::Select {
                options: vec![
                    SelectOption::new("follow_window", t::opt_page_bg_follow_window()),
                    SelectOption::new("solid", t::opt_page_bg_solid()),
                ],
            },
        )
        .with_description(desc)
        .with_effect_level(SettingEffectLevel::HotApply)
        .with_reset_scope(ResetScope::ItemAndDomainAndAll)
        .with_constraint(ValueConstraint::EnumValues {
            allowed: vec!["follow_window".to_owned(), "solid".to_owned()],
        }),
    );
    let (title, desc) = t::appearance_animations_enabled();
    reg.register(
        SettingDefinition::new(
            "appearance.animations_enabled",
            "appearance",
            SettingValueType::Bool,
            Value::Bool(true),
            title,
            ControlSpec::Toggle,
        )
        .with_description(desc),
    );

    let (title, desc) = t::background_blur();
    reg.register(
        SettingDefinition::new(
            "background.blur",
            "background",
            SettingValueType::Float,
            Value::from(0.0_f64),
            title,
            ControlSpec::Slider {
                min: 0.0,
                max: 64.0,
                step: 1.0,
                unit: Some("px".to_owned()),
            },
        )
        .with_description(desc)
        .with_constraint(ValueConstraint::FloatRange {
            min: 0.0,
            max: 64.0,
            clamp: true,
        }),
    );
    let (title, desc) = t::background_opacity();
    reg.register(
        SettingDefinition::new(
            "background.opacity",
            "background",
            SettingValueType::Float,
            Value::from(1.0_f64),
            title,
            ControlSpec::Slider {
                min: 0.0,
                max: 1.0,
                step: 0.05,
                unit: None,
            },
        )
        .with_description(desc)
        .with_constraint(ValueConstraint::FloatRange {
            min: 0.0,
            max: 1.0,
            clamp: true,
        }),
    );

    let (title, desc) = t::display_ui_scale();
    reg.register(
        SettingDefinition::new(
            "display.ui_scale",
            "display",
            SettingValueType::Float,
            Value::from(1.0_f64),
            title,
            ControlSpec::Slider {
                min: 1.0,
                max: 3.5,
                step: 0.25,
                unit: Some("x".to_owned()),
            },
        )
        .with_description(desc)
        .with_constraint(ValueConstraint::FloatRange {
            min: 1.0,
            max: 3.5,
            clamp: true,
        }),
    );
    let (title, desc) = t::display_font_scale();
    reg.register(
        SettingDefinition::new(
            "display.font_scale",
            "display",
            SettingValueType::Float,
            Value::from(1.0_f64),
            title,
            ControlSpec::Slider {
                min: 0.75,
                max: 2.0,
                step: 0.05,
                unit: Some("x".to_owned()),
            },
        )
        .with_description(desc)
        .with_constraint(ValueConstraint::FloatRange {
            min: 0.75,
            max: 2.0,
            clamp: true,
        }),
    );

    let (title, desc) = t::language_locale();
    reg.register(
        SettingDefinition::new(
            "language.locale",
            "language",
            SettingValueType::String,
            Value::String("auto".to_owned()),
            title,
            ControlSpec::TextInput { placeholder: None },
        )
        .with_description(desc)
        .with_constraint(ValueConstraint::StringRules {
            non_empty: true,
            max_chars: Some(32),
        }),
    );

    let (title, desc) = t::workspace_restore_session();
    reg.register(
        SettingDefinition::new(
            "workspace.restore_session",
            "workspace",
            SettingValueType::Bool,
            Value::Bool(true),
            title,
            ControlSpec::Toggle,
        )
        .with_description(desc),
    );
    let (title, desc) = t::workspace_max_recent_tabs();
    reg.register(
        SettingDefinition::new(
            "workspace.max_recent_tabs",
            "workspace",
            SettingValueType::Int,
            Value::from(30_i64),
            title,
            ControlSpec::NumberInput {
                min: 5.0,
                max: 200.0,
                step: 5.0,
                unit: None,
            },
        )
        .with_description(desc)
        .with_constraint(ValueConstraint::IntRange {
            min: 5,
            max: 200,
            clamp: true,
        }),
    );
    let (title, desc) = t::workspace_vertical_tabs();
    reg.register(
        SettingDefinition::new(
            "workspace.vertical_tabs",
            "workspace",
            SettingValueType::Bool,
            Value::Bool(false),
            title,
            ControlSpec::Toggle,
        )
        .with_description(desc),
    );

    let (title, desc) = t::input_wheel_scroll_multiplier();
    reg.register(
        SettingDefinition::new(
            "input_and_search.wheel_scroll_multiplier",
            "input_and_search",
            SettingValueType::Float,
            Value::from(1.0_f64),
            title,
            ControlSpec::Slider {
                min: 0.25,
                max: 5.0,
                step: 0.25,
                unit: Some("x".to_owned()),
            },
        )
        .with_description(desc)
        .with_constraint(ValueConstraint::FloatRange {
            min: 0.25,
            max: 5.0,
            clamp: true,
        }),
    );
    let (title, desc) = t::input_search_quanpin_enabled();
    reg.register(
        SettingDefinition::new(
            "input_and_search.search_quanpin_enabled",
            "input_and_search",
            SettingValueType::Bool,
            Value::Bool(true),
            title,
            ControlSpec::Toggle,
        )
        .with_description(desc),
    );
    let (title, desc) = t::input_search_shuangpin_enabled();
    reg.register(
        SettingDefinition::new(
            "input_and_search.search_shuangpin_enabled",
            "input_and_search",
            SettingValueType::Bool,
            Value::Bool(false),
            title,
            ControlSpec::Toggle,
        )
        .with_description(desc),
    );
    let (title, desc) = t::input_search_shuangpin_scheme();
    reg.register(
        SettingDefinition::new(
            "input_and_search.search_shuangpin_scheme",
            "input_and_search",
            SettingValueType::String,
            Value::String("microsoft".to_owned()),
            title,
            ControlSpec::Select {
                options: vec![
                    SelectOption::new("microsoft", t::opt_shuangpin_microsoft()),
                    SelectOption::new("xiaohe", t::opt_shuangpin_xiaohe()),
                    SelectOption::new("ziranma", t::opt_shuangpin_ziranma()),
                    SelectOption::new("sogou", t::opt_shuangpin_sogou()),
                    SelectOption::new("smart_abc", t::opt_shuangpin_smart_abc()),
                    SelectOption::new("ziguang", t::opt_shuangpin_ziguang()),
                ],
            },
        )
        .with_description(desc)
        .with_constraint(ValueConstraint::EnumValues {
            allowed: vec![
                "microsoft".to_owned(),
                "xiaohe".to_owned(),
                "ziranma".to_owned(),
                "sogou".to_owned(),
                "smart_abc".to_owned(),
                "ziguang".to_owned(),
            ],
        }),
    );

    let (title, desc) = t::input_drag_guard_enabled();
    reg.register(
        SettingDefinition::new(
            "input_and_search.drag_guard.enabled",
            "input_and_search",
            SettingValueType::Bool,
            Value::Bool(true),
            title,
            ControlSpec::Toggle,
        )
        .with_description(desc)
        .with_search_aliases([
            LocalizedText::new("drag guard"),
            LocalizedText::new("anti accidental drag"),
            LocalizedText::new("防误拖拽"),
            LocalizedText::new("防误触"),
            LocalizedText::new("拖拽保护"),
        ]),
    );
    let (title, desc) = t::input_drag_guard_preset();
    reg.register(
        SettingDefinition::new(
            "input_and_search.drag_guard.preset",
            "input_and_search",
            SettingValueType::String,
            Value::String("standard".to_owned()),
            title,
            ControlSpec::Select {
                options: vec![
                    SelectOption::new("relaxed", t::opt_drag_guard_relaxed()),
                    SelectOption::new("standard", t::opt_drag_guard_standard()),
                    SelectOption::new("strict", t::opt_drag_guard_strict()),
                ],
            },
        )
        .with_description(desc)
        .with_constraint(ValueConstraint::EnumValues {
            allowed: vec![
                "relaxed".to_owned(),
                "standard".to_owned(),
                "strict".to_owned(),
            ],
        })
        .with_search_aliases([
            LocalizedText::new("drag guard preset"),
            LocalizedText::new("拖拽档位"),
            LocalizedText::new("灵敏度"),
            LocalizedText::new("防误拖拽"),
        ]),
    );
    let (title, desc) = t::input_drag_guard_start_dp();
    reg.register(
        SettingDefinition::new(
            "input_and_search.drag_guard.drag_start_dp",
            "input_and_search",
            SettingValueType::Float,
            Value::from(8.0_f64),
            title,
            ControlSpec::Slider {
                min: 5.0,
                max: 32.0,
                step: 0.5,
                unit: Some("dp".to_owned()),
            },
        )
        .with_description(desc)
        .with_constraint(ValueConstraint::FloatRange {
            min: 5.0,
            max: 32.0,
            clamp: true,
        })
        .with_search_aliases([
            LocalizedText::new("drag threshold"),
            LocalizedText::new("drag start dp"),
            LocalizedText::new("起拖阈值"),
            LocalizedText::new("拖拽阈值"),
        ]),
    );
    let (title, desc) = t::input_drag_guard_min_intent_ms();
    reg.register(
        SettingDefinition::new(
            "input_and_search.drag_guard.min_intent_ms",
            "input_and_search",
            SettingValueType::Int,
            Value::from(280_i64),
            title,
            ControlSpec::Slider {
                min: 120.0,
                max: 1000.0,
                step: 10.0,
                unit: Some("ms".to_owned()),
            },
        )
        .with_description(desc)
        .with_constraint(ValueConstraint::IntRange {
            min: 120,
            max: 1000,
            clamp: true,
        })
        .with_search_aliases([
            LocalizedText::new("intent ms"),
            LocalizedText::new("min intent"),
            LocalizedText::new("意图武装"),
            LocalizedText::new("拖拽延迟"),
        ]),
    );
    let (title, desc) = t::input_drag_guard_mutating_dwell_ms();
    reg.register(
        SettingDefinition::new(
            "input_and_search.drag_guard.mutating_dwell_ms",
            "input_and_search",
            SettingValueType::Int,
            Value::from(220_i64),
            title,
            ControlSpec::Slider {
                min: 40.0,
                max: 1000.0,
                step: 10.0,
                unit: Some("ms".to_owned()),
            },
        )
        .with_description(desc)
        .with_constraint(ValueConstraint::IntRange {
            min: 40,
            max: 1000,
            clamp: true,
        })
        .with_search_aliases([
            LocalizedText::new("mutating dwell"),
            LocalizedText::new("folder dwell"),
            LocalizedText::new("停留确认"),
            LocalizedText::new("变更落点"),
        ]),
    );
    let (title, desc) = t::input_drag_guard_mutating_chain_dwell_ms();
    reg.register(
        SettingDefinition::new(
            "input_and_search.drag_guard.mutating_chain_dwell_ms",
            "input_and_search",
            SettingValueType::Int,
            Value::from(140_i64),
            title,
            ControlSpec::Slider {
                min: 40.0,
                max: 1000.0,
                step: 10.0,
                unit: Some("ms".to_owned()),
            },
        )
        .with_description(desc)
        .with_constraint(ValueConstraint::IntRange {
            min: 40,
            max: 1000,
            clamp: true,
        })
        .with_search_aliases([
            LocalizedText::new("chain dwell"),
            LocalizedText::new("连拖停留"),
            LocalizedText::new("防误拖拽"),
        ]),
    );
    let (title, desc) = t::input_drag_guard_destructive_hold_ms();
    reg.register(
        SettingDefinition::new(
            "input_and_search.drag_guard.destructive_hold_ms",
            "input_and_search",
            SettingValueType::Int,
            Value::from(500_i64),
            title,
            ControlSpec::Slider {
                min: 250.0,
                max: 2000.0,
                step: 50.0,
                unit: Some("ms".to_owned()),
            },
        )
        .with_description(desc)
        .with_constraint(ValueConstraint::IntRange {
            min: 250,
            max: 2000,
            clamp: true,
        })
        .with_search_aliases([
            LocalizedText::new("destructive hold"),
            LocalizedText::new("高危落点"),
            LocalizedText::new("长按确认"),
        ]),
    );
    let (title, desc) = t::input_drag_guard_origin_cancel_radius_dp();
    reg.register(
        SettingDefinition::new(
            "input_and_search.drag_guard.origin_cancel_radius_dp",
            "input_and_search",
            SettingValueType::Float,
            Value::from(14.0_f64),
            title,
            ControlSpec::Slider {
                min: 8.0,
                max: 48.0,
                step: 1.0,
                unit: Some("dp".to_owned()),
            },
        )
        .with_description(desc)
        .with_constraint(ValueConstraint::FloatRange {
            min: 8.0,
            max: 48.0,
            clamp: true,
        })
        .with_search_aliases([
            LocalizedText::new("origin cancel"),
            LocalizedText::new("原点取消"),
            LocalizedText::new("取消半径"),
        ]),
    );

    let (title, desc) = t::network_timeout_secs();
    reg.register(
        SettingDefinition::new(
            "network.timeout_secs",
            "network",
            SettingValueType::Int,
            Value::from(30_i64),
            title,
            ControlSpec::NumberInput {
                min: 1.0,
                max: 300.0,
                step: 5.0,
                unit: Some("s".to_owned()),
            },
        )
        .with_description(desc)
        .with_constraint(ValueConstraint::IntRange {
            min: 1,
            max: 300,
            clamp: true,
        }),
    );
    let (title, desc) = t::network_proxy_password();
    reg.register(
        SettingDefinition::new(
            "network.proxy_password",
            "network",
            SettingValueType::String,
            Value::String(String::new()),
            title,
            ControlSpec::SecretInput { placeholder: None },
        )
        .with_description(desc)
        .with_sensitive(true),
    );

    let (title, desc) = t::prompts_loading_delay_ms();
    reg.register(
        SettingDefinition::new(
            "prompts_and_behavior.loading_delay_ms",
            "prompts_and_behavior",
            SettingValueType::Int,
            Value::from(150_i64),
            title,
            ControlSpec::Slider {
                min: 0.0,
                max: 1000.0,
                step: 50.0,
                unit: Some("ms".to_owned()),
            },
        )
        .with_description(desc)
        .with_constraint(ValueConstraint::IntRange {
            min: 0,
            max: 1000,
            clamp: true,
        }),
    );

    let (title, desc) = t::storage_max_cache_mb();
    reg.register(
        SettingDefinition::new(
            "storage.max_cache_mb",
            "storage",
            SettingValueType::Int,
            Value::from(2048_i64),
            title,
            ControlSpec::NumberInput {
                min: 64.0,
                max: 1_048_576.0,
                step: 128.0,
                unit: Some("MiB".to_owned()),
            },
        )
        .with_description(desc)
        .with_constraint(ValueConstraint::IntRange {
            min: 64,
            max: 1_048_576,
            clamp: true,
        }),
    );
    let (title, desc) = t::storage_data_root_mode();
    reg.register(
        SettingDefinition::new(
            "storage.data_root_mode",
            "storage",
            SettingValueType::String,
            Value::String("standard".to_owned()),
            title,
            ControlSpec::Select {
                options: vec![
                    SelectOption::new("standard", t::opt_data_root_standard()),
                    SelectOption::new("portable", t::opt_data_root_portable()),
                    SelectOption::new("custom", t::opt_data_root_custom()),
                ],
            },
        )
        .with_description(desc)
        .with_constraint(ValueConstraint::EnumValues {
            allowed: vec![
                "standard".to_owned(),
                "portable".to_owned(),
                "custom".to_owned(),
            ],
        })
        .with_effect_level(SettingEffectLevel::SoftRestart),
    );

    let (title, desc) = t::diagnostics_log_level();
    reg.register(
        SettingDefinition::new(
            "diagnostics.log_level",
            "diagnostics",
            SettingValueType::String,
            Value::String("info".to_owned()),
            title,
            ControlSpec::Select {
                options: vec![
                    SelectOption::new("error", t::opt_log_level_error()),
                    SelectOption::new("warn", t::opt_log_level_warn()),
                    SelectOption::new("info", t::opt_log_level_info()),
                    SelectOption::new("debug", t::opt_log_level_debug()),
                    SelectOption::new("trace", t::opt_log_level_trace()),
                ],
            },
        )
        .with_description(desc)
        .with_constraint(ValueConstraint::EnumValues {
            allowed: vec![
                "error".to_owned(),
                "warn".to_owned(),
                "info".to_owned(),
                "debug".to_owned(),
                "trace".to_owned(),
            ],
        }),
    );

    let (title, desc) = t::mcp_enabled();
    reg.register(
        SettingDefinition::new(
            "mcp.enabled",
            "mcp",
            SettingValueType::Bool,
            Value::Bool(false),
            title,
            ControlSpec::Toggle,
        )
        .with_description(desc),
    );
    let (title, desc) = t::mcp_port();
    reg.register(
        SettingDefinition::new(
            "mcp.port",
            "mcp",
            SettingValueType::Int,
            Value::from(18420_i64),
            title,
            ControlSpec::NumberInput {
                min: 0.0,
                max: 65535.0,
                step: 1.0,
                unit: None,
            },
        )
        .with_description(desc)
        .with_constraint(ValueConstraint::IntRange {
            min: 0,
            max: 65535,
            clamp: true,
        }),
    );
    let (title, desc) = t::mcp_bearer_token();
    reg.register(
        SettingDefinition::new(
            "mcp.bearer_token",
            "mcp",
            SettingValueType::String,
            Value::String(String::new()),
            title,
            ControlSpec::SecretInput { placeholder: None },
        )
        .with_description(desc)
        .with_sensitive(true),
    );
    let (title, desc) = t::mcp_ui_control_enabled();
    reg.register(
        SettingDefinition::new(
            "mcp.ui_control_enabled",
            "mcp",
            SettingValueType::Bool,
            Value::Bool(false),
            title,
            ControlSpec::Toggle,
        )
        .with_description(desc),
    );

    let (title, desc) = t::system_launch_at_login();
    reg.register(
        SettingDefinition::new(
            "system_and_permissions.launch_at_login",
            "system_and_permissions",
            SettingValueType::Bool,
            Value::Bool(false),
            title,
            ControlSpec::Toggle,
        )
        .with_description(desc),
    );

    let (title, desc) = t::shortcuts_active_preset();
    reg.register(
        SettingDefinition::new(
            "shortcuts.active_preset",
            "shortcuts",
            SettingValueType::String,
            Value::String("default".to_owned()),
            title,
            ControlSpec::TextInput { placeholder: None },
        )
        .with_description(desc),
    );

    let (title, desc) = t::installation_auto_refresh();
    reg.register(
        SettingDefinition::new(
            "installation.auto_refresh_on_enter",
            "installation",
            SettingValueType::Bool,
            Value::Bool(true),
            title,
            ControlSpec::Toggle,
        )
        .with_description(desc),
    );

    let (title, desc) = t::updates_channel();
    reg.register(
        SettingDefinition::new(
            "updates.channel",
            "updates",
            SettingValueType::String,
            Value::String("stable".to_owned()),
            title,
            ControlSpec::Select {
                options: vec![
                    SelectOption::new("stable", t::opt_channel_stable()),
                    SelectOption::new("preview", t::opt_channel_preview()),
                ],
            },
        )
        .with_description(desc)
        .with_constraint(ValueConstraint::EnumValues {
            allowed: vec!["stable".to_owned(), "preview".to_owned()],
        }),
    );

    let (title, desc) = t::updates_auto_download();
    reg.register(
        SettingDefinition::new(
            "updates.auto_download",
            "updates",
            SettingValueType::Bool,
            Value::Bool(false),
            title,
            ControlSpec::Toggle,
        )
        .with_description(desc),
    );

    reg
}
