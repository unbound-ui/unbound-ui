//! `unbound-updater-ui` —— `unbound-ui` 设置中心（`unbound-settings`）与
//! `unbound-updater` 纯引擎之间的薄桥接层（`AppUpdaterRuntime` / `UpdateSettingsBridge`）。
//!
//! 本 crate 重导出 `unbound-updater` 全部公开类型，便于宿主应用一站式接入更新引擎与设置中心。

pub mod i18n;
pub mod network_client;
pub mod runtime;
pub mod staging_hygiene;

pub use i18n::{UpdaterUiStrings, managed_readonly_hint_for_locale};
pub use network_client::{UnifiedDownloadClient, network_profile_from_settings_store};
pub use runtime::{
    AppUpdaterConfig, AppUpdaterRuntime, BridgeEventOutcome, BridgeHostAction,
    ConnectivityDiagnostic, DEFAULT_AUTO_CHECK_RETRY_DELAYS, DEFAULT_AUTO_DOWNLOAD_RETRY_DELAYS,
    DEFAULT_MANAGED_READONLY_HINT, DEFAULT_PERIODIC_CHECK_INTERVAL, DISCOVERY_HIGH_WATER_FILENAME,
    DefaultUpdaterBackend, StagedReadyRecord, UpdateBannerSnapshot, UpdateSettingsBridge,
    UpdateStatusBadgeSnapshot, UpdaterBackend, format_connectivity_diagnostic,
    format_friendly_error_summary, format_friendly_error_summary_for_locale,
    format_updater_timestamp, format_updater_timestamp_with, map_delta_metrics, map_download_links,
    map_install_capability, network_settings_to_profile, profile_to_network_settings,
    project_badge_snapshot, project_banner_snapshot,
};
pub use staging_hygiene::{
    DOWNLOADS_ROOT_DIR_NAME, OrphanCleanupReport, STAGED_META_FILE_NAME,
    STAGED_META_SCHEMA_VERSION, STAGING_ROOT_DIR_NAME, StagedCleanupReport, StagedInvalidReason,
    StagedMeta, StagedValidationOutcome, UPDATER_LOCK_FILE_NAME, UpdaterLockError,
    UpdaterProcessLock, ValidatedStagedUpdate, cleanup_invalid_staged_update,
    cleanup_orphan_version_dirs, validate_and_cleanup_staged_update, validate_staged_update,
    validate_staged_update_now,
};
pub use unbound_updater::*;
