//! 声明式设置项 Schema（[`SettingDefinition`]）与类型/范围校验钳制器。
//!
//! 将单个设置项的标识符、所属域、值类型与约束、默认值、多语种标题/说明/搜索别名、
//! 生效级别（[`SettingEffectLevel`]）、所属表面（[`SettingSurface`]）、敏感脱敏标记、
//! UI 控件规约（[`ControlSpec`]）与重置粒度（[`ResetScope`]）收敛为单一真相源。
//! lang-allow: bilingual search aliases for drag-guard settings

use std::collections::BTreeMap;
use std::fmt;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::i18n::LocalizedText;

/// 设置项生效级别。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SettingEffectLevel {
    /// 修改后立即热生效，无需重启。
    #[default]
    HotApply,
    /// 修改后需用户确认软重启应用才生效（驱动三态提交栏）。
    SoftRestart,
}

/// 设置项归属表面（支持设置中心页内与外部独立弹窗统一索引和重置）。
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum SettingSurface {
    /// 位于主设置中心页面内（搜索命中自动切页、展开父折叠卡并滚动定位）。
    SettingsPage {
        /// 所属模块标识（如 `"appearance"` 或宿主自定义模块 ID）。
        module_id: String,
        /// 所属分节或折叠卡标识（可选，供自动展开定位）。
        section_id: Option<String>,
        /// 所属子页面标识（可选）。
        subpage_id: Option<String>,
    },
    /// 位于外部独立浮动弹窗或工具栏内（搜索命中发射导航意图由宿主拉起并高亮）。
    ExternalPopup {
        /// 外部弹窗表面唯一标识。
        surface_id: String,
        /// 弹窗表面多语种可读标签。
        label: LocalizedText,
    },
}

impl SettingSurface {
    /// 构造主设置中心页面表面。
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

    /// 构造外部独立弹窗表面。
    #[must_use]
    pub fn external_popup(surface_id: impl Into<String>, label: impl Into<LocalizedText>) -> Self {
        Self::ExternalPopup {
            surface_id: surface_id.into(),
            label: label.into(),
        }
    }
}

/// 重置粒度声明。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ResetScope {
    /// 支持单项、按域与全量三档重置（默认）。
    #[default]
    ItemAndDomainAndAll,
    /// 仅在按域或全量重置时复位（不单独显示单项复位）。
    DomainAndAllOnly,
    /// 永不随常规重置清除（如一次性引导标记或显式保留项）。
    Excluded,
}

impl ResetScope {
    /// 是否允许单项重置。
    #[must_use]
    pub const fn allows_item_reset(self) -> bool {
        matches!(self, Self::ItemAndDomainAndAll)
    }

    /// 是否允许按域/全量重置。
    #[must_use]
    pub const fn allows_domain_or_all_reset(self) -> bool {
        matches!(self, Self::ItemAndDomainAndAll | Self::DomainAndAllOnly)
    }
}

/// 下拉选择项描述符。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SelectOption {
    /// 持久化值字符串。
    pub value: String,
    /// 多语种显示文案。
    pub label: LocalizedText,
    /// 该选项是否不可选择（缺省为 `false`，向后兼容旧版 JSON）。
    #[serde(default)]
    pub disabled: bool,
    /// 选项被禁用时的多语种原因说明（缺省为 `None` 且为空时不序列化）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub disabled_reason: Option<LocalizedText>,
}

impl SelectOption {
    /// 创建下拉选择项。
    #[must_use]
    pub fn new(value: impl Into<String>, label: impl Into<LocalizedText>) -> Self {
        Self {
            value: value.into(),
            label: label.into(),
            disabled: false,
            disabled_reason: None,
        }
    }

    /// 设置该下拉选择项的禁用状态。
    #[must_use]
    pub const fn with_disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// 将该下拉选择项标记为禁用并附加多语种原因说明。
    #[must_use]
    pub fn with_disabled_reason(mut self, reason: impl Into<LocalizedText>) -> Self {
        self.disabled = true;
        self.disabled_reason = Some(reason.into());
        self
    }
}

/// 声明式控件渲染规约（供 Layer 1 自动表单渲染器消费）。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ControlSpec {
    /// 布尔开关。
    Toggle,
    /// 枚举下拉选择器。
    Select {
        /// 可选条目列表。
        options: Vec<SelectOption>,
    },
    /// 连续或步进滑块。
    Slider {
        /// 最小值。
        min: f64,
        /// 最大值。
        max: f64,
        /// 步长。
        step: f64,
        /// 单位后缀（如 `"%"`, `"ms"`, `"px"`）。
        unit: Option<String>,
    },
    /// 数值输入框。
    NumberInput {
        /// 最小值。
        min: f64,
        /// 最大值。
        max: f64,
        /// 步长。
        step: f64,
        /// 单位后缀。
        unit: Option<String>,
    },
    /// 单行文本输入框。
    TextInput {
        /// 占位提示文本。
        placeholder: Option<LocalizedText>,
    },
    /// 密码/令牌掩码输入框。
    SecretInput {
        /// 占位提示文本。
        placeholder: Option<LocalizedText>,
    },
    /// RGB 颜色选择器。
    ColorPicker,
    /// 文件或目录路径选择器。
    PathPicker {
        /// 是否选择目录（`false` 表示选择文件）。
        directory: bool,
    },
    /// 快捷键录制器。
    KeybindingRecorder,
    /// 由宿主自定义渲染钩子接管。
    Custom {
        /// 自定义控件标识。
        widget_id: String,
    },
}

/// 设置项基础值类型。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SettingValueType {
    /// 布尔值。
    Bool,
    /// 有符号 64 位整数。
    Int,
    /// 64 位浮点数。
    Float,
    /// UTF-8 字符串。
    String,
    /// 字符串列表。
    StringList,
    /// 任意结构化 JSON 对象或复合值。
    Json,
}

/// 强类型动态值约束（含范围钳制规则）。
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ValueConstraint {
    /// 仅校验类型，无额外边界限制。
    #[default]
    None,
    /// 整数闭区间约束，超界时支持自动钳制。
    IntRange {
        /// 允许最小值。
        min: i64,
        /// 允许最大值。
        max: i64,
        /// 越界时是否自动钳制（`false` 时直接报错）。
        clamp: bool,
    },
    /// 浮点数闭区间约束，超界或非有限值时支持钳制/回退。
    FloatRange {
        /// 允许最小值。
        min: f64,
        /// 允许最大值。
        max: f64,
        /// 越界时是否自动钳制（`false` 时直接报错）。
        clamp: bool,
    },
    /// 字符串长度与非空约束。
    StringRules {
        /// 是否禁止空白字符串。
        non_empty: bool,
        /// 最大字符数限制（可选）。
        max_chars: Option<usize>,
    },
    /// 枚举白名单约束。
    EnumValues {
        /// 允许的字符串枚举集合。
        allowed: Vec<String>,
    },
}

/// 校验错误类型。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ValidationError {
    /// 值类型与 Schema 声明不匹配。
    TypeMismatch {
        /// 设置项键名。
        key: String,
        /// 期望类型。
        expected: SettingValueType,
    },
    /// 数值越界且未启用自动钳制。
    OutOfRange {
        /// 设置项键名。
        key: String,
        /// 详细说明。
        detail: String,
    },
    /// 浮点数为 NaN 或无穷大。
    NonFiniteFloat {
        /// 设置项键名。
        key: String,
    },
    /// 字符串违反非空或长度规则。
    StringRuleViolation {
        /// 设置项键名。
        key: String,
        /// 详细说明。
        detail: String,
    },
    /// 字符串不在枚举白名单中。
    InvalidEnumValue {
        /// 设置项键名。
        key: String,
        /// 实际值。
        value: String,
        /// 合法枚举列表。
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

/// 单次 Schema 校验结果。
#[derive(Clone, Debug, PartialEq)]
pub enum ValidationOutcome {
    /// 原值合法，无需修正。
    Valid(Value),
    /// 原值越界但已被钳制为合法边界值。
    Clamped {
        /// 钳制后的合法值。
        value: Value,
        /// 钳制原因说明。
        reason: String,
    },
}

impl ValidationOutcome {
    /// 取出最终有效值。
    #[must_use]
    pub fn into_value(self) -> Value {
        match self {
            Self::Valid(v) | Self::Clamped { value: v, .. } => v,
        }
    }

    /// 是否发生了钳制。
    #[must_use]
    pub const fn was_clamped(&self) -> bool {
        matches!(self, Self::Clamped { .. })
    }
}

/// 单个设置项的完整声明式 Schema 描述符。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SettingDefinition {
    /// 唯一点分键名（如 `"display.ui_scale"` 或 `"my_plugin.auto_sync"`）。
    pub id: String,
    /// 所属逻辑域 / 模块标识（如 `"display"` 或 `"my_plugin"`）。
    pub domain: String,
    /// 值基础类型。
    pub value_type: SettingValueType,
    /// 类型与范围约束。
    pub constraint: ValueConstraint,
    /// 出厂默认值（JSON 值表示）。
    pub default_value: Value,
    /// 多语种标题。
    pub title: LocalizedText,
    /// 多语种说明文案。
    pub description: LocalizedText,
    /// 额外搜索关键词与别名（支持多语种）。
    pub search_aliases: Vec<LocalizedText>,
    /// 生效级别（热生效或软重启）。
    pub effect_level: SettingEffectLevel,
    /// 所属表面（设置中心页面或外部弹窗）。
    pub surface: SettingSurface,
    /// 重置粒度。
    pub reset_scope: ResetScope,
    /// 是否为敏感凭据（导出时强制脱敏剥离）。
    pub sensitive: bool,
    /// 声明式控件规约。
    pub control_spec: ControlSpec,
}

impl SettingDefinition {
    /// 创建基础声明式设置项描述符（默认热生效、三档可重置、非敏感）。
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

    /// 设置说明文案。
    #[must_use]
    pub fn with_description(mut self, description: impl Into<LocalizedText>) -> Self {
        self.description = description.into();
        self
    }

    /// 附加值约束与钳制规则。
    #[must_use]
    pub fn with_constraint(mut self, constraint: ValueConstraint) -> Self {
        self.constraint = constraint;
        self
    }

    /// 附加搜索别名列表。
    #[must_use]
    pub fn with_search_aliases<I, T>(mut self, aliases: I) -> Self
    where
        I: IntoIterator<Item = T>,
        T: Into<LocalizedText>,
    {
        self.search_aliases = aliases.into_iter().map(Into::into).collect();
        self
    }

    /// 设置生效级别。
    #[must_use]
    pub const fn with_effect_level(mut self, level: SettingEffectLevel) -> Self {
        self.effect_level = level;
        self
    }

    /// 设置所属表面。
    #[must_use]
    pub fn with_surface(mut self, surface: SettingSurface) -> Self {
        self.surface = surface;
        self
    }

    /// 设置重置粒度。
    #[must_use]
    pub const fn with_reset_scope(mut self, scope: ResetScope) -> Self {
        self.reset_scope = scope;
        self
    }

    /// 标记是否为敏感字段（导出强制脱敏）。
    #[must_use]
    pub const fn with_sensitive(mut self, sensitive: bool) -> Self {
        self.sensitive = sensitive;
        self
    }

    /// 按当前 Schema 校验并在允许时钳制输入值。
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

/// 声明式设置项 Schema 注册表。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SettingSchemaRegistry {
    definitions: BTreeMap<String, SettingDefinition>,
    /// 按域索引的有序键名列表（加速 `by_domain` 查询，避免全表线性扫描）。
    domain_index: BTreeMap<String, Vec<String>>,
}

impl SettingSchemaRegistry {
    /// 创建空注册表。
    #[must_use]
    pub fn new() -> Self {
        Self {
            definitions: BTreeMap::new(),
            domain_index: BTreeMap::new(),
        }
    }

    /// 创建预注册内置模块关键设置项的默认 Schema 注册表。
    #[must_use]
    pub fn with_builtin_defaults() -> Self {
        default_builtin_schema()
    }

    /// 注册或覆盖一条设置项定义。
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

    /// 批量注册设置项定义。
    pub fn register_many<I>(&mut self, definitions: I)
    where
        I: IntoIterator<Item = SettingDefinition>,
    {
        for def in definitions {
            self.register(def);
        }
    }

    /// 按键名查询定义。
    #[must_use]
    pub fn get(&self, id: &str) -> Option<&SettingDefinition> {
        self.definitions.get(id)
    }

    /// 检查键名是否已注册。
    #[must_use]
    pub fn contains(&self, id: &str) -> bool {
        self.definitions.contains_key(id)
    }

    /// 返回已注册设置项总数。
    #[must_use]
    pub fn len(&self) -> usize {
        self.definitions.len()
    }

    /// 是否为空。
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.definitions.is_empty()
    }

    /// 按键名顺序迭代全部定义。
    pub fn iter(&self) -> impl Iterator<Item = &SettingDefinition> {
        self.definitions.values()
    }

    /// 迭代指定域（模块）下的全部定义（通过域二级索引直接定位，避免全表线性扫描）。
    pub fn by_domain<'a>(&'a self, domain: &'a str) -> impl Iterator<Item = &'a SettingDefinition> {
        let keys = self.domain_index.get(domain).map_or(&[][..], Vec::as_slice);
        keys.iter().filter_map(|id| self.definitions.get(id))
    }

    /// 迭代全部标记为敏感（`sensitive == true`）的设置项键名。
    pub fn sensitive_keys(&self) -> impl Iterator<Item = &str> {
        self.definitions
            .values()
            .filter(|def| def.sensitive)
            .map(|def| def.id.as_str())
    }

    /// 迭代全部注册键名。
    pub fn all_keys(&self) -> impl Iterator<Item = &str> {
        self.definitions.keys().map(String::as_str)
    }
}

/// 构建内置 15 大模块的核心默认声明式 Schema 注册表。
#[must_use]
pub fn default_builtin_schema() -> SettingSchemaRegistry {
    use crate::schema_i18n as t;

    let mut reg = SettingSchemaRegistry::new();

    // 外观与动效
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

    // 个性化背景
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

    // 显示与字体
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

    // 语言与区域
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

    // B2 工作区与标签页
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

    // B4 输入与搜索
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

    // 防误拖拽保护（ADR-0140 / #2448）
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

    // 网络与代理（含敏感代理密码字段）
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

    // 提示与行为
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

    // B7 存储与缓存（含软重启项）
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

    // B3 诊断与性能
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

    // B5 MCP 服务与权限（含敏感 Bearer Token 字段）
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

    // B6 系统集成与权限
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

    // B1 快捷键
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

    // 安装产物管理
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

    // 应用更新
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
