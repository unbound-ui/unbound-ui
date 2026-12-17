//! 统一声明式设置系统 Layer 0 纯内存核心引擎（`unbound-settings-core`）。
//!
//! 严格遵循 ADR-0062（零磁盘 I/O）与零 UI/GPU/平台重依赖原则，仅依赖轻量序列化库，
//! 供无头服务、CLI 工具、测试与上层 UI 设置中心共享同一配置真相源：
//! - [`store::SettingsStore`]：强类型 15 大内置模块 + [`store::Namespace`] 类型化扩展命名空间 + `dirty`/`revision` + 变更订阅；
//! - [`schema::SettingDefinition`]：声明式 Schema、类型与范围钳制、多语种文案、生效级别与多入口表面；
//! - [`migration::MigrationPipeline`]：顶层 `schema_version` 有序迁移管线与高版本拒写保护；
//! - [`unknown::UnknownFieldsReport`]：未知字段扫描、首次告警与无损保真回写；
//! - [`reset::ResetRegistry`]：单项/按域/全量三档重置与 [`reset::DeadKeyGuard`] 死配置键守卫；
//! - [`redaction`]：敏感字段脱敏导出与安全导入；
//! - [`pinyin::PinyinMatcher`]：纯内存英文/中文/全拼/6 套主流双拼/首字母检索匹配引擎。

pub mod i18n;
pub mod migration;
pub mod model;
pub mod pinyin;
pub mod redaction;
pub mod reset;
pub mod schema;
mod schema_i18n;
pub mod store;
pub mod unknown;

#[cfg(test)]
mod tests;

pub use i18n::{LocalizedText, REQUIRED_BUILTIN_LOCALES, normalize_bcp47_tag};
pub use migration::{
    CURRENT_SCHEMA_VERSION, Migration, MigrationError, MigrationPipeline, MigrationReport,
};
pub use model::{
    AccentSource, AppearanceSection, BackdropPreference, BackgroundFit, BackgroundMode,
    BackgroundSection, BuiltinModuleId, BuiltinSettingsData, ClockFormat, ContextMenuMode,
    CornerPreset, DEFAULT_MAX_CACHE_MB, DEFAULT_MCP_PORT, DEFAULT_NETWORK_TIMEOUT_SECS,
    DataRootMode, DateTimeRegionPolicy, DevToolsAccessPolicy, DiagnosticsSection, DisplaySection,
    FocusRingPolicy, InputAndSearchSection, InstallationSection, LanguageSection, LogLevel,
    McpSection, McpTransportMode, MirrorRule, NetworkProfileMode, NetworkSection,
    PagePersistencePolicy, PerformanceTargetTier, PromptsAndBehaviorSection, ProxyMode,
    ProxyProtocol, ReducedMotionPolicy, SecondsDisplay, ShortcutsSection, ShuangpinScheme,
    SidebarZone, StorageSection, SurfaceStyle, SystemAndPermissionsSection, ThemeMode,
    UpdateChannel, UpdatesSection, WindowClosePolicy, WorkspaceSection,
};
pub use pinyin::{MatchKind, MatchResult, PinyinMatcher, PinyinSearchConfig};
pub use redaction::{
    ExportOptions, ExportRedactionMode, ExportResult, ImportReport, ImportSecretPolicy,
    ImportStrategy, REDACTION_SENTINEL, is_redacted_or_empty_secret, redact_document_value,
};
pub use reset::{
    DeadKeyGuard, DeadKeyReport, ResetLevel, ResetOutcome, ResetRegistry, json_values_equivalent,
};
pub use schema::{
    ControlSpec, ResetScope, SelectOption, SettingDefinition, SettingEffectLevel,
    SettingSchemaRegistry, SettingSurface, SettingValueType, ValidationError, ValidationOutcome,
    ValueConstraint, default_builtin_schema,
};
pub use store::{
    LoadOutcome, Namespace, PendingSoftRestartChange, SettingChange, SettingsPatch, SettingsStore,
    StoreError, SubscriptionFilter, SubscriptionId,
};
pub use unknown::{UnknownFieldEntry, UnknownFieldsReport, scan_unknown_fields};
