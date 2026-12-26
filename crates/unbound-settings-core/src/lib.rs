pub mod i18n;
pub mod maintenance;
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

pub use maintenance::{
    CURRENT_PENDING_RESET_PLAN_SCHEMA_VERSION, PendingResetPlan, PendingResetPlanError,
    RESET_TARGET_GPU_PIPELINE_CACHE, RESET_TARGET_GPU_REPLAY_CACHE, RESET_TARGET_POPUP_SIZES,
    RESET_TARGET_PROMPT_DECISIONS_DEDICATED, RESET_TARGET_PROMPT_DECISIONS_GENERIC,
    RESET_TARGET_REORDER_LAYOUT, RESET_TARGET_SCROLL_PERSISTENCE, RESET_TARGET_SETTINGS_ALL,
    RESET_TARGET_SNAPSHOT_CACHE, RESET_TARGET_WORKSPACE_CLOSED_HISTORY, ResetExecutionPhase,
    ResetExecutionReport, ResetPreset, ResetRiskTier, ResetTarget, ResetTargetOutcome,
    ResetTargetPlan, ResetTargetRegistry, ResetTargetStatus, builtin_framework_reset_targets,
    execute_settings_all_target,
};
pub use migration::{
    CURRENT_SCHEMA_VERSION, Migration, MigrationError, MigrationPipeline, MigrationReport,
    migrate_legacy_drag_threshold_in_document,
};
pub use model::{
    AccentSource, AppearanceSection, BackdropPreference, BackgroundFit, BackgroundMode,
    BackgroundSection, BackgroundSource, BuiltinModuleId, BuiltinSettingsData, ClockFormat,
    ContextMenuMode, CornerPreset, DEFAULT_DOWNLOAD_MANUAL_THREADS, DEFAULT_LIVE_MOTION_DENSITY,
    DEFAULT_MAX_CACHE_MB, DEFAULT_MCP_PORT, DEFAULT_NETWORK_TIMEOUT_SECS, DataRootMode,
    DateTimeRegionPolicy, DevToolsAccessPolicy, DiagnosticsSection, DisplaySection,
    DownloadConcurrencyMode, DragGuardPresetSetting, DragGuardSettings, FocusRingPolicy,
    InputAndSearchSection, InstallationSection, LanguageSection, LiveMotionDimension,
    LiveMotionSection, LogLevel, MAX_DOWNLOAD_THREADS, MAX_LIVE_MOTION_DENSITY,
    MIN_DOWNLOAD_ADAPTIVE_MAX_THREADS, MIN_DOWNLOAD_MANUAL_THREADS,
    MIN_DRAG_GUARD_DESTRUCTIVE_HOLD_MS, MIN_DRAG_GUARD_INTENT_MS,
    MIN_DRAG_GUARD_ORIGIN_CANCEL_RADIUS_DP, MIN_DRAG_GUARD_START_DP,
    MIN_DRAG_GUARD_TARGET_DWELL_MS, MIN_LIVE_MOTION_DENSITY, McpSection, McpTransportMode,
    MirrorRule, NetworkProfileMode, NetworkSection, PageBackgroundMode, PagePersistencePolicy,
    PerformanceTargetTier, PromptsAndBehaviorSection, ProxyMode, ProxyProtocol,
    ReducedMotionPolicy, SecondsDisplay, ShortcutsSection, ShuangpinScheme, SidebarZone,
    StorageSection, SurfaceStyle, SystemAndPermissionsSection, ThemeMode, UpdateChannel,
    UpdatesSection, WindowClosePolicy, WorkspaceSection, clamp_live_motion_density,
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
pub use unbound_i18n::{Locale, LocalizedText, normalize_bcp47_tag};
pub use unknown::{UnknownFieldEntry, UnknownFieldsReport, scan_unknown_fields};
