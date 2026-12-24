//! 唯一设置状态真相源（[`SettingsStore`]）、类型化扩展命名空间（[`Namespace<T>`]）
//! 与变更订阅总线（`on_change` / [`SettingsPatch`]）。
//!
//! 严格纯内存、零磁盘 I/O（ADR-0062）。

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::marker::PhantomData;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::migration::{
    CURRENT_SCHEMA_VERSION, MigrationError, MigrationPipeline, MigrationReport,
};
use crate::model::{BuiltinModuleId, BuiltinSettingsData};
use crate::redaction::{
    ExportOptions, ExportResult, ImportReport, ImportSecretPolicy, ImportStrategy,
    is_redacted_or_empty_secret, redact_document_value,
};
use crate::reset::{
    DeadKeyReport, ResetLevel, ResetOutcome, ResetRegistry, json_values_equivalent,
};
use crate::schema::{
    SettingDefinition, SettingEffectLevel, SettingSchemaRegistry, ValidationError,
};
use crate::unknown::{UnknownFieldsReport, scan_unknown_fields};

/// 变更订阅句柄 ID。
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SubscriptionId(u64);

impl SubscriptionId {
    /// 返回内部单调递增编号。
    #[must_use]
    pub const fn raw(self) -> u64 {
        self.0
    }
}

/// 变更订阅过滤条件。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SubscriptionFilter {
    /// 订阅全部变更。
    All,
    /// 仅订阅指定精确设置键（如 `"display.ui_scale"`）。
    Key(String),
    /// 仅订阅指定域/内置模块或扩展命名空间的变更（如 `"display"` 或 `"my_plugin"`）。
    Domain(String),
}

impl SubscriptionFilter {
    fn matches(&self, patch: &SettingsPatch) -> bool {
        match self {
            Self::All => true,
            Self::Key(target) => patch.changes.iter().any(|c| c.key == *target),
            Self::Domain(domain) => {
                patch.domains.contains(domain) || patch.changes.iter().any(|c| c.domain == *domain)
            }
        }
    }
}

/// 单条挂起的 `SoftRestart` 设置项变更记录（相对于进程启动基线值）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PendingSoftRestartChange {
    /// 发生变更的点分键名。
    pub key: String,
    /// 本次进程启动时的基线值。
    pub baseline_value: Value,
    /// 当前存储中的最新值。
    pub current_value: Value,
}

/// 单条设置项的变更记录。
#[derive(Clone, Debug, PartialEq)]
pub struct SettingChange {
    /// 发生变更的点分键名。
    pub key: String,
    /// 所属域 / 命名空间标识。
    pub domain: String,
    /// 变更前值。
    pub previous: Value,
    /// 变更后值（已校验/钳制）。
    pub current: Value,
    /// 是否发生了范围钳制。
    pub clamped: bool,
    /// 生效级别。
    pub effect_level: SettingEffectLevel,
}

/// 一次写入/重置/导入操作产出的差异补丁（通知订阅者）。
#[derive(Clone, Debug, PartialEq)]
pub struct SettingsPatch {
    /// 本次变更后存储的新单调递增版本号。
    pub revision: u64,
    /// 受影响的域集合。
    pub domains: BTreeSet<String>,
    /// 具体变更条目列表。
    pub changes: Vec<SettingChange>,
    /// 本次变更中是否包含需要软重启（`SoftRestart`）的设置项。
    pub requires_soft_restart: bool,
}

impl SettingsPatch {
    /// 本次操作是否实际修改了任意值。
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.changes.is_empty()
    }
}

/// 设置存储操作错误。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StoreError {
    /// 迁移错误（含高版本拒写 `FutureSchemaVersion`）。
    Migration(MigrationError),
    /// Schema 校验错误。
    Validation(ValidationError),
    /// JSON 序列化或反序列化失败。
    Serialization(String),
    /// 未知的内置键路径或不可寻址键。
    UnknownKey(String),
}

impl fmt::Display for StoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Migration(err) => write!(f, "{err}"),
            Self::Validation(err) => write!(f, "{err}"),
            Self::Serialization(msg) => write!(f, "serialization error: {msg}"),
            Self::UnknownKey(key) => write!(f, "unknown setting key '{key}'"),
        }
    }
}

impl std::error::Error for StoreError {}

impl From<MigrationError> for StoreError {
    fn from(value: MigrationError) -> Self {
        Self::Migration(value)
    }
}

impl From<ValidationError> for StoreError {
    fn from(value: ValidationError) -> Self {
        Self::Validation(value)
    }
}

/// 强类型扩展命名空间句柄（`Namespace<T>`）。
///
/// 供宿主或插件以编译期类型安全的方式读写 [`SettingsStore`] 中属于自身的独立命名空间，
/// 彻底消除平行状态结构体与手写事件胶水。
#[derive(Debug)]
pub struct Namespace<T> {
    name: String,
    _marker: PhantomData<fn() -> T>,
}

impl<T> Clone for Namespace<T> {
    fn clone(&self) -> Self {
        Self {
            name: self.name.clone(),
            _marker: PhantomData,
        }
    }
}

impl<T> Namespace<T> {
    /// 创建指向指定命名空间标识的类型化句柄。
    #[must_use]
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            _marker: PhantomData,
        }
    }

    /// 返回命名空间标识。
    #[must_use]
    pub fn name(&self) -> &str {
        self.name.as_str()
    }
}

impl<T: Default + Serialize + DeserializeOwned> Namespace<T> {
    /// 从 [`SettingsStore`] 读取当前命名空间数据（不存在时返回 `T::default()`）。
    pub fn get(&self, store: &SettingsStore) -> Result<T, StoreError> {
        store.get_namespace::<T>(&self.name)
    }

    /// 将新值写入 [`SettingsStore`] 的目标命名空间，递增 `revision`、置 `dirty` 并通知订阅者。
    pub fn set(&self, store: &mut SettingsStore, value: &T) -> Result<SettingsPatch, StoreError> {
        store.set_namespace(&self.name, value)
    }

    /// 读取、就地修改并回写命名空间数据。
    pub fn update<F>(
        &self,
        store: &mut SettingsStore,
        mutate: F,
    ) -> Result<SettingsPatch, StoreError>
    where
        F: FnOnce(&mut T),
    {
        let mut current = self.get(store)?;
        mutate(&mut current);
        self.set(store, &current)
    }

    /// 将该命名空间重置为 `T::default()`。
    pub fn reset(&self, store: &mut SettingsStore) -> Result<SettingsPatch, StoreError> {
        self.set(store, &T::default())
    }
}

/// 内部持久化快照格式（顶层 `schema_version` + 15 大内置段 + `extensions` 扩展区）。
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
struct StoreEnvelope {
    schema_version: u32,
    #[serde(flatten)]
    builtin: BuiltinSettingsData,
    #[serde(default)]
    extensions: BTreeMap<String, Value>,
}

impl Default for StoreEnvelope {
    fn default() -> Self {
        Self {
            schema_version: CURRENT_SCHEMA_VERSION,
            builtin: BuiltinSettingsData::default(),
            extensions: BTreeMap::new(),
        }
    }
}

/// 借用视图快照封装，避免序列化/导出时对 `BuiltinSettingsData` 与 `extensions` 执行深克隆。
#[derive(Serialize)]
struct StoreEnvelopeRef<'a> {
    schema_version: u32,
    #[serde(flatten)]
    builtin: &'a BuiltinSettingsData,
    extensions: &'a BTreeMap<String, Value>,
}

type SubscriberCallback = Box<dyn Fn(&SettingsPatch) + Send + Sync>;

struct SubscriberEntry {
    id: SubscriptionId,
    filter: SubscriptionFilter,
    callback: SubscriberCallback,
}

/// 从文档反序列化加载后的完整结果（含迁移报告与未知字段报告）。
#[derive(Debug)]
pub struct LoadOutcome {
    /// 已水合的设置存储。
    pub store: SettingsStore,
    /// 版本迁移执行摘要。
    pub migration_report: MigrationReport,
}

/// 统一声明式设置系统的唯一状态真相源（纯内存、零磁盘 I/O）。
pub struct SettingsStore {
    schema_version: u32,
    builtin: BuiltinSettingsData,
    extensions: BTreeMap<String, Value>,
    unknown_fields: UnknownFieldsReport,
    dirty: bool,
    revision: u64,
    soft_restart_baselines: BTreeMap<String, Value>,
    pending_soft_restart: BTreeSet<String>,
    pending_soft_restart_changes: BTreeMap<String, PendingSoftRestartChange>,
    schema: SettingSchemaRegistry,
    reset_registry: ResetRegistry,
    next_subscription_id: u64,
    subscribers: Vec<SubscriberEntry>,
}

impl fmt::Debug for SettingsStore {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SettingsStore")
            .field("schema_version", &self.schema_version)
            .field("dirty", &self.dirty)
            .field("revision", &self.revision)
            .field(
                "soft_restart_baselines_count",
                &self.soft_restart_baselines.len(),
            )
            .field("pending_soft_restart", &self.pending_soft_restart)
            .field("unknown_fields_count", &self.unknown_fields.len())
            .field("extensions_count", &self.extensions.len())
            .field("subscribers_count", &self.subscribers.len())
            .finish()
    }
}

impl Default for SettingsStore {
    fn default() -> Self {
        Self::new()
    }
}

impl SettingsStore {
    /// 创建带内置 15 大模块默认数据与默认 Schema 注册表的干净 [`SettingsStore`]。
    #[must_use]
    pub fn new() -> Self {
        let schema = SettingSchemaRegistry::with_builtin_defaults();
        let mut reset_registry = ResetRegistry::new();
        reset_registry.register_bound_keys(schema.all_keys().map(str::to_owned));
        let mut store = Self {
            schema_version: CURRENT_SCHEMA_VERSION,
            builtin: BuiltinSettingsData::default(),
            extensions: BTreeMap::new(),
            unknown_fields: UnknownFieldsReport::new(),
            dirty: false,
            revision: 0,
            soft_restart_baselines: BTreeMap::new(),
            pending_soft_restart: BTreeSet::new(),
            pending_soft_restart_changes: BTreeMap::new(),
            schema,
            reset_registry,
            next_subscription_id: 1,
            subscribers: Vec::new(),
        };
        store.capture_soft_restart_baseline();
        store
    }

    /// 返回当前顶层 Schema 版本号。
    #[must_use]
    pub const fn schema_version(&self) -> u32 {
        self.schema_version
    }

    /// 返回单调递增状态版本号（仅在值发生实际变化时递增，驱动 UI 控件双向同步）。
    #[must_use]
    pub const fn revision(&self) -> u64 {
        self.revision
    }

    /// 当前是否存在尚未持久化的脏变更。
    #[must_use]
    pub const fn is_dirty(&self) -> bool {
        self.dirty
    }

    /// 读取并清除脏标志（供 Layer 2 防抖写盘协调器消费）。
    pub fn take_dirty(&mut self) -> bool {
        let was_dirty = self.dirty;
        self.dirty = false;
        was_dirty
    }

    /// 显式标记为洁净状态（严格仅清除 `dirty`，绝不触碰 `pending_soft_restart`）。
    pub fn mark_clean(&mut self) {
        self.dirty = false;
    }

    /// 返回只读强类型内置设置数据。
    #[must_use]
    pub const fn builtin(&self) -> &BuiltinSettingsData {
        &self.builtin
    }

    /// 通过强类型闭包修改内置设置段，自动比对变更、递增 `revision`、置 `dirty` 并派发订阅通知。
    pub fn update_builtin<F>(&mut self, module: BuiltinModuleId, mutate: F) -> SettingsPatch
    where
        F: FnOnce(&mut BuiltinSettingsData),
    {
        let before = builtin_section_to_value(&self.builtin, module).unwrap_or(Value::Null);
        mutate(&mut self.builtin);
        let after = builtin_section_to_value(&self.builtin, module).unwrap_or(Value::Null);

        let domain = module.id();
        let mut changes = Vec::new();
        if let (Some(b_mod), Some(a_mod)) = (before.as_object(), after.as_object()) {
            for (field, new_val) in a_mod {
                let old_ref = b_mod.get(field).unwrap_or(&Value::Null);
                if !json_values_equivalent(old_ref, new_val) {
                    let key = format!("{domain}.{field}");
                    let effect_level = self
                        .schema
                        .get(&key)
                        .map_or(SettingEffectLevel::HotApply, |d| d.effect_level);
                    changes.push(SettingChange {
                        key,
                        domain: domain.to_owned(),
                        previous: old_ref.clone(),
                        current: new_val.clone(),
                        clamped: false,
                        effect_level,
                    });
                }
            }
        }
        self.commit_changes(changes)
    }

    /// 返回 Schema 注册表只读视图。
    #[must_use]
    pub const fn schema(&self) -> &SettingSchemaRegistry {
        &self.schema
    }

    /// 注册一条声明式 [`SettingDefinition`] 并同步登记到 [`ResetRegistry`]（供死键守卫核验）。
    pub fn register_definition(&mut self, definition: SettingDefinition) {
        let id = definition.id.clone();
        let is_soft_restart = definition.effect_level == SettingEffectLevel::SoftRestart;
        let default_val = definition.default_value.clone();
        self.schema.register(definition);
        self.reset_registry.register_bound_key(id.clone());
        if is_soft_restart && !self.soft_restart_baselines.contains_key(&id) {
            let baseline = self.get_value(&id).unwrap_or(default_val);
            self.soft_restart_baselines.insert(id, baseline);
        }
    }

    /// 仅向 Schema 注册定义但不登记活键绑定（供测试死配置键守卫或高级自定义绑定使用）。
    pub fn register_schema_only(&mut self, definition: SettingDefinition) {
        let id = definition.id.clone();
        let is_soft_restart = definition.effect_level == SettingEffectLevel::SoftRestart;
        let default_val = definition.default_value.clone();
        self.schema.register(definition);
        if is_soft_restart && !self.soft_restart_baselines.contains_key(&id) {
            let baseline = self.get_value(&id).unwrap_or(default_val);
            self.soft_restart_baselines.insert(id, baseline);
        }
    }

    /// 返回三档重置注册表只读视图。
    #[must_use]
    pub const fn reset_registry(&self) -> &ResetRegistry {
        &self.reset_registry
    }

    /// 返回三档重置注册表可变视图。
    pub fn reset_registry_mut(&mut self) -> &mut ResetRegistry {
        &mut self.reset_registry
    }

    /// 执行死配置键守卫审计。
    #[must_use]
    pub fn audit_dead_keys(&self) -> DeadKeyReport {
        self.reset_registry.audit_dead_keys(&self.schema)
    }

    /// 返回未知字段扫描与保留报告只读视图。
    #[must_use]
    pub const fn unknown_fields(&self) -> &UnknownFieldsReport {
        &self.unknown_fields
    }

    /// 返回未知字段报告可变视图（例如调用 `acknowledge_warning`）。
    pub fn unknown_fields_mut(&mut self) -> &mut UnknownFieldsReport {
        &mut self.unknown_fields
    }

    /// 采集当前全部已注册 `SoftRestart` 设置项的值作为进程启动基线，并清空挂起的待重启列表。
    ///
    /// 宿主应用应在启动阶段完成持久化配置水合后调用一次；运行期防抖写盘仅调用 [`Self::mark_clean`]，
    /// 绝不重置启动基线。
    pub fn capture_soft_restart_baseline(&mut self) {
        self.soft_restart_baselines.clear();
        let mut builtin_snapshot: Option<Value> = None;
        for def in self
            .schema
            .iter()
            .filter(|def| def.effect_level == SettingEffectLevel::SoftRestart)
        {
            let current = if let Some((domain, rest)) = def.id.split_once('.') {
                if BuiltinModuleId::from_id(domain).is_some() {
                    let root = builtin_snapshot.get_or_insert_with(|| {
                        serde_json::to_value(&self.builtin).unwrap_or(Value::Null)
                    });
                    lookup_dotted_path(root, &def.id)
                        .cloned()
                        .unwrap_or_else(|| def.default_value.clone())
                } else {
                    self.extensions
                        .get(domain)
                        .and_then(|ns_val| lookup_dotted_path(ns_val, rest))
                        .cloned()
                        .unwrap_or_else(|| def.default_value.clone())
                }
            } else {
                def.default_value.clone()
            };
            self.soft_restart_baselines.insert(def.id.clone(), current);
        }
        self.pending_soft_restart.clear();
        self.pending_soft_restart_changes.clear();
    }

    /// 返回当前待软重启生效的结构化变更清单（按设置项键名有序排列）。
    #[must_use]
    pub fn pending_soft_restart_changes(&self) -> Vec<PendingSoftRestartChange> {
        self.pending_soft_restart_changes
            .values()
            .cloned()
            .collect()
    }

    /// 返回当前待软重启生效的设置项键集合。
    #[must_use]
    pub const fn pending_soft_restart_keys(&self) -> &BTreeSet<String> {
        &self.pending_soft_restart
    }

    /// 是否存在需要软重启才生效的挂起更改。
    #[must_use]
    pub fn requires_soft_restart(&self) -> bool {
        !self.pending_soft_restart.is_empty()
    }

    /// 清除已完成的软重启挂起集合（例如重启应用完成后）。
    pub fn clear_pending_soft_restart(&mut self) {
        self.pending_soft_restart.clear();
        self.pending_soft_restart_changes.clear();
    }

    /// 将所有挂起的 `SoftRestart` 设置项精确恢复至启动基线值（而非出厂默认值），
    /// 同步更新 `dirty`、清空待重启列表并返回本次回退补丁。
    pub fn revert_pending_soft_restart(&mut self) -> SettingsPatch {
        let pending: Vec<PendingSoftRestartChange> = self
            .pending_soft_restart_changes
            .values()
            .cloned()
            .collect();
        if pending.is_empty() {
            self.pending_soft_restart.clear();
            return SettingsPatch {
                revision: self.revision,
                domains: BTreeSet::new(),
                changes: Vec::new(),
                requires_soft_restart: false,
            };
        }

        let mut all_changes = Vec::new();
        let mut builtin_root: Option<Value> = None;
        let mut builtin_mutated = false;

        for entry in pending {
            let Some((domain, rest)) = entry.key.split_once('.') else {
                continue;
            };
            let domain_owned = domain.to_owned();
            let is_builtin = BuiltinModuleId::from_id(domain).is_some();
            let current = if is_builtin {
                let root = builtin_root.get_or_insert_with(|| {
                    serde_json::to_value(&self.builtin).unwrap_or(Value::Null)
                });
                lookup_dotted_path(root, &entry.key)
                    .cloned()
                    .unwrap_or(Value::Null)
            } else {
                self.extensions
                    .get(domain)
                    .and_then(|ns_val| lookup_dotted_path(ns_val, rest))
                    .cloned()
                    .unwrap_or(Value::Null)
            };
            if json_values_equivalent(&current, &entry.baseline_value) {
                continue;
            }
            if is_builtin {
                let Some(root) = builtin_root.as_mut() else {
                    continue;
                };
                if !set_dotted_path(root, &entry.key, entry.baseline_value.clone(), false) {
                    continue;
                }
                builtin_mutated = true;
            } else {
                let ns_entry = self
                    .extensions
                    .entry(domain_owned.clone())
                    .or_insert_with(|| Value::Object(Map::new()));
                if !set_dotted_path(ns_entry, rest, entry.baseline_value.clone(), true) {
                    continue;
                }
            }
            let effect_level = self
                .schema
                .get(&entry.key)
                .map_or(SettingEffectLevel::SoftRestart, |d| d.effect_level);
            all_changes.push(SettingChange {
                key: entry.key,
                domain: domain_owned,
                previous: current,
                current: entry.baseline_value,
                clamped: false,
                effect_level,
            });
        }

        if builtin_mutated
            && let Some(root) = builtin_root
            && let Ok(parsed) = serde_json::from_value(root)
        {
            self.builtin = parsed;
        }

        let patch = self.commit_changes(all_changes);
        self.pending_soft_restart.clear();
        self.pending_soft_restart_changes.clear();
        patch
    }

    /// 注册变更订阅回调，返回用于取消订阅的 [`SubscriptionId`]。
    pub fn on_change<F>(&mut self, filter: SubscriptionFilter, callback: F) -> SubscriptionId
    where
        F: Fn(&SettingsPatch) + Send + Sync + 'static,
    {
        let id = SubscriptionId(self.next_subscription_id);
        self.next_subscription_id += 1;
        self.subscribers.push(SubscriberEntry {
            id,
            filter,
            callback: Box::new(callback),
        });
        id
    }

    /// 取消指定变更订阅。
    pub fn unsubscribe(&mut self, id: SubscriptionId) -> bool {
        let before = self.subscribers.len();
        self.subscribers.retain(|entry| entry.id != id);
        self.subscribers.len() != before
    }

    /// 检查指定扩展命名空间是否已存在于当前存储中。
    #[must_use]
    pub fn has_namespace(&self, namespace: &str) -> bool {
        self.extensions.contains_key(namespace)
    }

    /// 按类型化命名空间读取扩展配置（不存在时返回 `T::default()`）。
    pub fn get_namespace<T: Default + DeserializeOwned>(
        &self,
        namespace: &str,
    ) -> Result<T, StoreError> {
        match self.extensions.get(namespace) {
            None => Ok(T::default()),
            Some(val) => {
                T::deserialize(val).map_err(|err| StoreError::Serialization(err.to_string()))
            }
        }
    }

    /// 按类型化命名空间写入扩展配置。
    pub fn set_namespace<T: Serialize>(
        &mut self,
        namespace: &str,
        value: &T,
    ) -> Result<SettingsPatch, StoreError> {
        let new_val = serde_json::to_value(value)
            .map_err(|err| StoreError::Serialization(err.to_string()))?;
        let existing_ref = self.extensions.get(namespace).unwrap_or(&Value::Null);

        if json_values_equivalent(existing_ref, &new_val) {
            return Ok(SettingsPatch {
                revision: self.revision,
                domains: BTreeSet::new(),
                changes: Vec::new(),
                requires_soft_restart: false,
            });
        }

        let old_val = self
            .extensions
            .insert(namespace.to_owned(), new_val.clone())
            .unwrap_or(Value::Null);

        // 若命名空间值是 JSON 对象，展开字段级变更以便细粒度订阅；否则以命名空间本身为键。
        let mut changes = Vec::new();
        if let Some(new_obj) = new_val.as_object() {
            let old_obj = old_val.as_object();
            for (field, field_new) in new_obj {
                let field_old = old_obj
                    .and_then(|o| o.get(field))
                    .cloned()
                    .unwrap_or(Value::Null);
                if !json_values_equivalent(&field_old, field_new) {
                    let key = format!("{namespace}.{field}");
                    let effect_level = self
                        .schema
                        .get(&key)
                        .map_or(SettingEffectLevel::HotApply, |d| d.effect_level);
                    changes.push(SettingChange {
                        key,
                        domain: namespace.to_owned(),
                        previous: field_old,
                        current: field_new.clone(),
                        clamped: false,
                        effect_level,
                    });
                }
            }
        }
        if changes.is_empty() {
            changes.push(SettingChange {
                key: namespace.to_owned(),
                domain: namespace.to_owned(),
                previous: old_val,
                current: new_val,
                clamped: false,
                effect_level: SettingEffectLevel::HotApply,
            });
        }

        Ok(self.commit_changes(changes))
    }

    /// 按点分键名读取任意内置或扩展设置项的 JSON 值（如 `"display.ui_scale"` 或 `"plugin.flag"`）。
    #[must_use]
    pub fn get_value(&self, key: &str) -> Option<Value> {
        let (domain, rest) = key.split_once('.')?;
        if domain.is_empty() || rest.is_empty() {
            return None;
        }
        if let Some(module) = BuiltinModuleId::from_id(domain) {
            let section = builtin_section_to_value(&self.builtin, module).ok()?;
            return lookup_dotted_path(&section, rest).cloned();
        }
        let ns_val = self.extensions.get(domain)?;
        lookup_dotted_path(ns_val, rest).cloned()
    }

    /// 按点分键名写入任意内置或扩展设置项，自动执行 Schema 校验与范围钳制。
    pub fn set_value(&mut self, key: &str, raw_value: Value) -> Result<SettingsPatch, StoreError> {
        let (domain, rest) = key
            .split_once('.')
            .filter(|(d, r)| !d.is_empty() && !r.is_empty())
            .ok_or_else(|| StoreError::UnknownKey(key.to_owned()))?;

        // 1. 若 Schema 已注册该键，先校验并在允许时钳制。
        let (validated, clamped, effect_level) = if let Some(def) = self.schema.get(key) {
            let outcome = def.validate(&raw_value)?;
            let was_clamped = outcome.was_clamped();
            (outcome.into_value(), was_clamped, def.effect_level)
        } else {
            (raw_value, false, SettingEffectLevel::HotApply)
        };

        // 2. 写回强类型内置段（仅序列化/反序列化目标单模块）或扩展命名空间。
        let previous = if let Some(module) = BuiltinModuleId::from_id(domain) {
            let mut section = builtin_section_to_value(&self.builtin, module)?;
            let prev = lookup_dotted_path(&section, rest)
                .cloned()
                .unwrap_or(Value::Null);
            if json_values_equivalent(&prev, &validated) {
                return Ok(SettingsPatch {
                    revision: self.revision,
                    domains: BTreeSet::new(),
                    changes: Vec::new(),
                    requires_soft_restart: false,
                });
            }
            if !set_dotted_path(&mut section, rest, validated.clone(), false) {
                return Err(StoreError::UnknownKey(key.to_owned()));
            }
            builtin_section_from_value(&mut self.builtin, module, section)?;
            prev
        } else {
            let prev = self
                .extensions
                .get(domain)
                .and_then(|ns_val| lookup_dotted_path(ns_val, rest))
                .cloned()
                .unwrap_or(Value::Null);
            if json_values_equivalent(&prev, &validated) {
                return Ok(SettingsPatch {
                    revision: self.revision,
                    domains: BTreeSet::new(),
                    changes: Vec::new(),
                    requires_soft_restart: false,
                });
            }
            let ns_entry = self
                .extensions
                .entry(domain.to_owned())
                .or_insert_with(|| Value::Object(Map::new()));
            if !set_dotted_path(ns_entry, rest, validated.clone(), true) {
                return Err(StoreError::UnknownKey(key.to_owned()));
            }
            prev
        };

        let change = SettingChange {
            key: key.to_owned(),
            domain: domain.to_owned(),
            previous,
            current: validated,
            clamped,
            effect_level,
        };
        Ok(self.commit_changes(vec![change]))
    }

    /// 判定单个设置项当前是否偏离出厂默认值。
    #[must_use]
    pub fn is_modified_from_default(&self, key: &str) -> bool {
        self.get_value(key)
            .is_some_and(|val| ResetRegistry::is_value_modified(&self.schema, key, &val))
    }

    /// 返回全部偏离出厂默认值的已注册键名列表。
    #[must_use]
    pub fn modified_keys(&self) -> Vec<String> {
        let builtin_root = serde_json::to_value(&self.builtin).ok();
        let mut modified = Vec::new();
        for def in self.schema.iter() {
            let Some((domain, rest)) = def.id.split_once('.') else {
                continue;
            };
            let current = if BuiltinModuleId::from_id(domain).is_some() {
                builtin_root
                    .as_ref()
                    .and_then(|root| lookup_dotted_path(root, &def.id))
            } else {
                self.extensions
                    .get(domain)
                    .and_then(|ns_val| lookup_dotted_path(ns_val, rest))
            };
            if let Some(val) = current
                && !json_values_equivalent(&def.default_value, val)
            {
                modified.push(def.id.clone());
            }
        }
        modified
    }

    /// 执行三档重置（单项 / 按域 / 全量）。
    pub fn reset(
        &mut self,
        level: &ResetLevel,
    ) -> Result<(ResetOutcome, SettingsPatch), StoreError> {
        let (planned, skipped) = self.reset_registry.plan_reset(&self.schema, level);
        let mut all_changes = Vec::new();
        let mut reset_keys = Vec::new();
        let mut builtin_root: Option<Value> = None;
        let mut builtin_mutated = false;

        for key in planned {
            let Some((default_val, effect_level)) = self
                .schema
                .get(&key)
                .map(|d| (d.default_value.clone(), d.effect_level))
            else {
                continue;
            };
            let Some((domain, rest)) = key.split_once('.') else {
                continue;
            };
            let domain_owned = domain.to_owned();
            let is_builtin = BuiltinModuleId::from_id(domain).is_some();
            let current = if is_builtin {
                let root = match builtin_root.as_ref() {
                    Some(r) => r,
                    None => {
                        let serialized = serde_json::to_value(&self.builtin)
                            .map_err(|e| StoreError::Serialization(e.to_string()))?;
                        builtin_root.insert(serialized)
                    }
                };
                lookup_dotted_path(root, &key)
                    .cloned()
                    .unwrap_or(Value::Null)
            } else {
                self.extensions
                    .get(domain)
                    .and_then(|ns_val| lookup_dotted_path(ns_val, rest))
                    .cloned()
                    .unwrap_or(Value::Null)
            };
            if json_values_equivalent(&current, &default_val) {
                continue;
            }
            if is_builtin {
                if let Some(root) = builtin_root.as_mut()
                    && set_dotted_path(root, &key, default_val.clone(), false)
                {
                    builtin_mutated = true;
                }
            } else {
                let ns_entry = self
                    .extensions
                    .entry(domain_owned.clone())
                    .or_insert_with(|| Value::Object(Map::new()));
                set_dotted_path(ns_entry, rest, default_val.clone(), true);
            }
            reset_keys.push(key.clone());
            all_changes.push(SettingChange {
                key,
                domain: domain_owned,
                previous: current,
                current: default_val,
                clamped: false,
                effect_level,
            });
        }

        if builtin_mutated && let Some(root) = builtin_root {
            self.builtin = serde_json::from_value(root)
                .map_err(|e| StoreError::Serialization(e.to_string()))?;
        }

        let patch = self.commit_changes(all_changes);
        Ok((
            ResetOutcome {
                reset_keys,
                skipped_keys: skipped,
            },
            patch,
        ))
    }

    /// 序列化为完整 JSON 文档（包含 `schema_version` 与无损保留的未知字段）。
    pub fn to_json_value(&self) -> Result<Value, StoreError> {
        let envelope = StoreEnvelopeRef {
            schema_version: self.schema_version,
            builtin: &self.builtin,
            extensions: &self.extensions,
        };
        let mut val = serde_json::to_value(&envelope)
            .map_err(|e| StoreError::Serialization(e.to_string()))?;
        if let Some(root) = val.as_object_mut() {
            self.unknown_fields.merge_into(root);
        }
        Ok(val)
    }

    /// 序列化为格式化 JSON 字符串（纯内存，零磁盘 I/O）。
    pub fn to_json_string_pretty(&self) -> Result<String, StoreError> {
        let val = self.to_json_value()?;
        serde_json::to_string_pretty(&val).map_err(|e| StoreError::Serialization(e.to_string()))
    }

    /// 从 JSON 文档加载、运行有序迁移管线（含高版本拒写保护）、扫描并保留未知字段。
    pub fn from_json_value_with_migrations(
        mut doc: Value,
        pipeline: &MigrationPipeline,
    ) -> Result<LoadOutcome, StoreError> {
        let migration_report = pipeline.migrate_value(&mut doc)?;
        let drag_threshold_migrated = doc
            .as_object_mut()
            .is_some_and(crate::migration::migrate_legacy_drag_threshold_in_document);

        // 构造参考模板用于识别未知字段。
        let reference = serde_json::to_value(StoreEnvelope::default())
            .map_err(|e| StoreError::Serialization(e.to_string()))?;
        let opaque_prefixes = default_opaque_map_prefixes();
        let unknown_fields = scan_unknown_fields(&doc, &reference, &opaque_prefixes);

        let envelope: StoreEnvelope =
            serde_json::from_value(doc).map_err(|e| StoreError::Serialization(e.to_string()))?;

        let mut store = Self::new();
        store.schema_version = pipeline.target_version();
        store.builtin = envelope.builtin;
        store.extensions = envelope.extensions;
        store.unknown_fields = unknown_fields;
        // 若发生了版本升级或遗留字段单向迁移，标记为脏以便调用方落盘新版本。
        store.dirty = migration_report.was_migrated() || drag_threshold_migrated;
        store.capture_soft_restart_baseline();

        Ok(LoadOutcome {
            store,
            migration_report,
        })
    }

    /// 导出脱敏后的配置快照（自动剥离或掩码替换所有 `sensitive: true` 字段）。
    pub fn export_redacted(&self, options: &ExportOptions) -> Result<ExportResult, StoreError> {
        let mut doc = if options.include_unknown_fields {
            self.to_json_value()?
        } else {
            let envelope = StoreEnvelopeRef {
                schema_version: self.schema_version,
                builtin: &self.builtin,
                extensions: &self.extensions,
            };
            serde_json::to_value(&envelope).map_err(|e| StoreError::Serialization(e.to_string()))?
        };

        if !options.filter_domains.is_empty()
            && let Some(root) = doc.as_object_mut()
        {
            let allowed: BTreeSet<&str> =
                options.filter_domains.iter().map(String::as_str).collect();
            root.retain(|k, _| {
                k == "schema_version" || k == "extensions" || allowed.contains(k.as_str())
            });
            if let Some(ext) = root.get_mut("extensions").and_then(Value::as_object_mut) {
                ext.retain(|k, _| allowed.contains(k.as_str()));
            }
        }

        Ok(redact_document_value(
            doc,
            &self.schema,
            options.redaction_mode,
        ))
    }

    /// 从外部导入配置文档（遵守脱敏与 Schema 校验/钳制策略，默认绝不破坏本机敏感凭据）。
    pub fn import_redacted(
        &mut self,
        doc: &Value,
        strategy: &ImportStrategy,
    ) -> Result<(ImportReport, SettingsPatch), StoreError> {
        let root = doc
            .as_object()
            .ok_or(StoreError::Migration(MigrationError::InvalidRootDocument))?;

        let filter_set: BTreeSet<&str> =
            strategy.filter_domains.iter().map(String::as_str).collect();
        let mut report = ImportReport::default();
        let mut all_changes = Vec::new();

        // 收集待导入的 (key, value) 扁平候选对。
        let mut candidates: Vec<(String, Value)> = Vec::new();
        for (top_key, top_val) in root {
            if top_key == "schema_version" {
                continue;
            }
            if top_key == "extensions" {
                if let Some(ext_map) = top_val.as_object() {
                    for (ns, ns_val) in ext_map {
                        if !filter_set.is_empty() && !filter_set.contains(ns.as_str()) {
                            continue;
                        }
                        if let Some(ns_obj) = ns_val.as_object() {
                            for (field, field_val) in ns_obj {
                                candidates.push((format!("{ns}.{field}"), field_val.clone()));
                            }
                        }
                    }
                }
                continue;
            }
            if !filter_set.is_empty() && !filter_set.contains(top_key.as_str()) {
                continue;
            }
            if let Some(section_obj) = top_val.as_object() {
                for (field, field_val) in section_obj {
                    candidates.push((format!("{top_key}.{field}"), field_val.clone()));
                }
            }
        }

        for (key, incoming) in candidates {
            let is_sensitive = self.schema.get(&key).is_some_and(|d| d.sensitive);
            if is_sensitive {
                match strategy.secret_policy {
                    ImportSecretPolicy::PreserveLocalSecrets => {
                        report.skipped_sensitive_keys.push(key);
                        continue;
                    }
                    ImportSecretPolicy::OverwriteIfExplicitNonEmpty => {
                        if is_redacted_or_empty_secret(&incoming) {
                            report.skipped_sensitive_keys.push(key);
                            continue;
                        }
                    }
                }
            }

            let Some((domain, rest)) = key.split_once('.') else {
                continue;
            };
            let domain_owned = domain.to_owned();
            let rest_owned = rest.to_owned();

            let (validated, clamped, effect_level) = if let Some(def) = self.schema.get(&key) {
                match def.validate(&incoming) {
                    Ok(outcome) => {
                        let was_clamped = outcome.was_clamped();
                        (outcome.into_value(), was_clamped, def.effect_level)
                    }
                    Err(err) => {
                        report.rejected_keys.push((key, err.to_string()));
                        continue;
                    }
                }
            } else {
                (incoming, false, SettingEffectLevel::HotApply)
            };

            let previous = if let Some(module) = BuiltinModuleId::from_id(&domain_owned) {
                let mut section_val = builtin_section_to_value(&self.builtin, module)?;
                let prev = lookup_dotted_path(&section_val, &rest_owned)
                    .cloned()
                    .unwrap_or(Value::Null);
                if !set_dotted_path(&mut section_val, &rest_owned, validated.clone(), false) {
                    continue;
                }
                if let Err(err) = builtin_section_from_value(&mut self.builtin, module, section_val)
                {
                    report.rejected_keys.push((key, err.to_string()));
                    continue;
                }
                prev
            } else {
                let prev = self
                    .extensions
                    .get(&domain_owned)
                    .and_then(|ns_val| lookup_dotted_path(ns_val, &rest_owned))
                    .cloned()
                    .unwrap_or(Value::Null);
                let ns_entry = self
                    .extensions
                    .entry(domain_owned.clone())
                    .or_insert_with(|| Value::Object(Map::new()));
                set_dotted_path(ns_entry, &rest_owned, validated.clone(), true);
                prev
            };

            if clamped {
                report.clamped_keys.push(key.clone());
            }
            if !json_values_equivalent(&previous, &validated) {
                report.applied_keys.push(key.clone());
                all_changes.push(SettingChange {
                    key,
                    domain: domain_owned,
                    previous,
                    current: validated,
                    clamped,
                    effect_level,
                });
            }
        }

        let patch = self.commit_changes(all_changes);
        Ok((report, patch))
    }

    fn commit_changes(&mut self, changes: Vec<SettingChange>) -> SettingsPatch {
        if changes.is_empty() {
            return SettingsPatch {
                revision: self.revision,
                domains: BTreeSet::new(),
                changes,
                requires_soft_restart: false,
            };
        }

        self.revision += 1;
        self.dirty = true;

        let mut domains = BTreeSet::new();
        let mut requires_soft_restart = false;
        for change in &changes {
            domains.insert(change.domain.clone());
            if change.effect_level == SettingEffectLevel::SoftRestart {
                let baseline = self
                    .soft_restart_baselines
                    .entry(change.key.clone())
                    .or_insert_with(|| {
                        self.schema
                            .get(&change.key)
                            .map_or_else(|| change.previous.clone(), |d| d.default_value.clone())
                    })
                    .clone();
                if json_values_equivalent(&change.current, &baseline) {
                    self.pending_soft_restart.remove(&change.key);
                    self.pending_soft_restart_changes.remove(&change.key);
                } else {
                    requires_soft_restart = true;
                    self.pending_soft_restart.insert(change.key.clone());
                    self.pending_soft_restart_changes.insert(
                        change.key.clone(),
                        PendingSoftRestartChange {
                            key: change.key.clone(),
                            baseline_value: baseline,
                            current_value: change.current.clone(),
                        },
                    );
                }
            }
        }

        let patch = SettingsPatch {
            revision: self.revision,
            domains,
            changes,
            requires_soft_restart,
        };

        for sub in &self.subscribers {
            if sub.filter.matches(&patch) {
                (sub.callback)(&patch);
            }
        }

        patch
    }
}

fn default_opaque_map_prefixes() -> BTreeSet<&'static str> {
    BTreeSet::from([
        "extensions",
        "prompts_and_behavior.remembered_decisions",
        "shortcuts.custom_bindings",
        "mcp.custom_tiers",
        "system_and_permissions.granted_permissions",
    ])
}

fn builtin_section_to_value(
    builtin: &BuiltinSettingsData,
    module: BuiltinModuleId,
) -> Result<Value, StoreError> {
    let res = match module {
        BuiltinModuleId::Appearance => serde_json::to_value(&builtin.appearance),
        BuiltinModuleId::Background => serde_json::to_value(&builtin.background),
        BuiltinModuleId::Display => serde_json::to_value(&builtin.display),
        BuiltinModuleId::Language => serde_json::to_value(&builtin.language),
        BuiltinModuleId::Workspace => serde_json::to_value(&builtin.workspace),
        BuiltinModuleId::InputAndSearch => serde_json::to_value(&builtin.input_and_search),
        BuiltinModuleId::Shortcuts => serde_json::to_value(&builtin.shortcuts),
        BuiltinModuleId::Network => serde_json::to_value(&builtin.network),
        BuiltinModuleId::PromptsAndBehavior => serde_json::to_value(&builtin.prompts_and_behavior),
        BuiltinModuleId::Storage => serde_json::to_value(&builtin.storage),
        BuiltinModuleId::Diagnostics => serde_json::to_value(&builtin.diagnostics),
        BuiltinModuleId::Mcp => serde_json::to_value(&builtin.mcp),
        BuiltinModuleId::SystemAndPermissions => {
            serde_json::to_value(&builtin.system_and_permissions)
        }
        BuiltinModuleId::Installation => serde_json::to_value(&builtin.installation),
        BuiltinModuleId::Updates => serde_json::to_value(&builtin.updates),
    };
    res.map_err(|e| StoreError::Serialization(e.to_string()))
}

fn builtin_section_from_value(
    builtin: &mut BuiltinSettingsData,
    module: BuiltinModuleId,
    value: Value,
) -> Result<(), StoreError> {
    let map_err = |e: serde_json::Error| StoreError::Serialization(e.to_string());
    match module {
        BuiltinModuleId::Appearance => {
            builtin.appearance = serde_json::from_value(value).map_err(map_err)?
        }
        BuiltinModuleId::Background => {
            builtin.background = serde_json::from_value(value).map_err(map_err)?
        }
        BuiltinModuleId::Display => {
            builtin.display = serde_json::from_value(value).map_err(map_err)?
        }
        BuiltinModuleId::Language => {
            builtin.language = serde_json::from_value(value).map_err(map_err)?
        }
        BuiltinModuleId::Workspace => {
            builtin.workspace = serde_json::from_value(value).map_err(map_err)?
        }
        BuiltinModuleId::InputAndSearch => {
            builtin.input_and_search = serde_json::from_value(value).map_err(map_err)?
        }
        BuiltinModuleId::Shortcuts => {
            builtin.shortcuts = serde_json::from_value(value).map_err(map_err)?
        }
        BuiltinModuleId::Network => {
            builtin.network = serde_json::from_value(value).map_err(map_err)?
        }
        BuiltinModuleId::PromptsAndBehavior => {
            builtin.prompts_and_behavior = serde_json::from_value(value).map_err(map_err)?
        }
        BuiltinModuleId::Storage => {
            builtin.storage = serde_json::from_value(value).map_err(map_err)?
        }
        BuiltinModuleId::Diagnostics => {
            builtin.diagnostics = serde_json::from_value(value).map_err(map_err)?
        }
        BuiltinModuleId::Mcp => builtin.mcp = serde_json::from_value(value).map_err(map_err)?,
        BuiltinModuleId::SystemAndPermissions => {
            builtin.system_and_permissions = serde_json::from_value(value).map_err(map_err)?
        }
        BuiltinModuleId::Installation => {
            builtin.installation = serde_json::from_value(value).map_err(map_err)?
        }
        BuiltinModuleId::Updates => {
            builtin.updates = serde_json::from_value(value).map_err(map_err)?
        }
    }
    Ok(())
}

fn lookup_dotted_path<'a>(root: &'a Value, dotted: &str) -> Option<&'a Value> {
    let mut current = root;
    for seg in dotted.split('.') {
        if seg.is_empty() {
            return None;
        }
        current = current.as_object()?.get(seg)?;
    }
    Some(current)
}

fn set_dotted_path(root: &mut Value, dotted: &str, value: Value, create_missing: bool) -> bool {
    let mut segments = dotted.split('.').peekable();
    let mut current = root;
    while let Some(seg) = segments.next() {
        if seg.is_empty() {
            return false;
        }
        let Some(obj) = current.as_object_mut() else {
            return false;
        };
        if segments.peek().is_none() {
            if !create_missing && !obj.contains_key(seg) {
                return false;
            }
            obj.insert(seg.to_owned(), value);
            return true;
        }
        if !obj.contains_key(seg) {
            if !create_missing {
                return false;
            }
            obj.insert(seg.to_owned(), Value::Object(Map::new()));
        }
        match obj.get_mut(seg) {
            Some(next) => current = next,
            None => return false,
        }
    }
    false
}
