//! 模块化设置系统 UI 与单轨视图引擎（Layer 1，零磁盘 I/O，ADR-0062）。
//!
//! 唯一配置真相源统一收口至 [`unbound_settings_core::SettingsStore`]，本 crate 提供：
//! - 声明式装配入口（[`builder::SettingsSystemBuilder`] / [`builder::SettingsSystem`]）；
//! - 纯 UI 瞬态与运行期视图状态、强类型事件流与归约器（[`event`]）；
//! - 模块注册、三段式侧栏单源投影与扩展契约（[`module`]）；
//! - 多语种全局检索索引（[`search`]）、侧栏可重排（[`reorder`]）与 Release Notes 净化（[`release_notes`]）；
//! - 按职责拆分的声明式设置视图模块集（[`view`]）。

pub mod bridges;
pub mod builder;
pub mod contract;
pub mod event;
pub mod i18n;
pub mod install_artifacts;
pub mod module;
pub mod recent_picture_thumbs;
pub mod release_notes;
pub mod reorder;
pub mod reset;
pub mod search;
pub mod state;
pub mod view;

#[cfg(test)]
mod contract_tests;
#[cfg(test)]
mod keyboard_rebound_tests;
#[cfg(test)]
mod reorder_tests;
#[cfg(test)]
mod reset_tests;
#[cfg(test)]
mod tests;

pub use bridges::{
    AppCapabilityPermission, DiagnosticsBridge, DiagnosticsRuntimeState, DiagnosticsSnapshot,
    McpRuntimeSnapshot, McpRuntimeState, McpSettingsBridge, PendingShortcutConflict,
    PerformanceHealthStatus, PermissionAuditEntry, ShortcutEntrySnapshot, ShortcutsBridge,
    ShortcutsRuntimeState, ShortcutsSnapshot, StorageMigrationConflict, StorageMigrationStrategy,
    SystemIntegrationBridge, SystemIntegrationRuntimeState, SystemIntegrationSnapshot,
};
pub use builder::{SettingsSystem, SettingsSystemBuilder};
pub use event::{
    CONTENT_SCROLL_PERSIST_KEY, DEFAULT_EXPANDED_SECTIONS, FULL_PAGE_SEARCH_SCROLL_PERSIST_KEY,
    MODAL_ID_CONFIRM_RESET_ALL, MODAL_ID_CONFIRM_RESET_DOMAIN_PREFIX,
    MODAL_ID_CONFIRM_RESET_TARGETS, NAV_SCROLL_PERSIST_KEY, SettingsEvent,
    SettingsNavigationIntent, SettingsViewState, SoftRestartBannerState,
    activate_recent_accent_context_menu_action, activate_recent_picture_context_menu_action,
    apply_event, apply_settings_to_context, dismiss_recent_accent_context_menu,
    dismiss_recent_picture_context_menu, open_recent_accent_context_menu,
    open_recent_picture_context_menu, reset_all_settings, reset_builtin_module,
    resolve_recent_accent_context_target, resolve_recent_picture_context_target,
};
pub use i18n::{LocalizedText, SettingsStrings};
pub use install_artifacts::{
    BUILTIN_ARTIFACT_KEY_DESKTOP_SHORTCUT, BUILTIN_ARTIFACT_KEY_FILE_ASSOCIATIONS,
    BUILTIN_ARTIFACT_KEY_PATH_ENTRY, BUILTIN_ARTIFACT_KEY_START_MENU_SHORTCUT,
    DEFAULT_LINUX_READONLY_COMMAND_HINT, INSTALL_ARTIFACTS_REFRESH_DEBOUNCE_MS,
    InstallArtifactAction, InstallArtifactCategory, InstallArtifactDescriptor, InstallArtifactKind,
    InstallArtifactOperation, InstallArtifactStatus, InstallArtifactsPhase, InstallArtifactsState,
    InstallArtifactsStrings, InstallScope, resolve_builtin_artifact_i18n,
};
pub use module::{
    BuiltinSettingsModule, COMPOSITE_BUILTIN_SUBPAGE_PREFIX, LocaleOption, ResetCleanupHostPolicy,
    SETTINGS_PAGE_TITLE, SETTINGS_SIDEBAR_FOOTER_MAX_ITEMS, SETTINGS_SIDEBAR_HARD_MAX_ITEMS,
    SETTINGS_SIDEBAR_RECOMMENDED_MAX_ITEMS, STANDARD_GENERAL_MODULE_ID, SettingsItemMeta,
    SettingsModuleDescriptor, SettingsModuleId, SettingsModuleKind, SettingsModulePlacement,
    SettingsRegistry, SettingsSidebarZone, SidebarEntry, SidebarFooterItem, SidebarProjection,
    StandardDesktopCapabilities, composite_builtin_subpage_id, parse_composite_builtin_subpage_id,
    settings_page_title, standard_general_module_description, standard_general_module_title,
};
pub use recent_picture_thumbs::{
    RECENT_PICTURE_THUMB_MAX_DIM, RecentPictureThumbnailCache,
    SETTINGS_RECENT_PICTURE_THUMB_READY_EVENT_ID, is_recent_picture_thumb_ready_event,
};
pub use release_notes::{
    sanitize_release_notes_groups, sanitize_release_notes_line, sanitize_release_notes_markdown,
};
pub use reorder::{
    SETTINGS_SIDEBAR_CONTEXT_MENU_KEY, SETTINGS_SIDEBAR_FOOTER_LAYOUT_PERSIST_KEY,
    SETTINGS_SIDEBAR_FOOTER_REORDER_WIDGET_KEY, SETTINGS_SIDEBAR_LAYOUT_PERSIST_KEY,
    SETTINGS_SIDEBAR_MAIN_LIST_KEY, SETTINGS_SIDEBAR_RENAME_INPUT_KEY,
    SETTINGS_SIDEBAR_REORDER_WIDGET_KEY, SettingsSidebarReorderOps, SettingsSidebarReorderState,
    SidebarContextTarget, SidebarGroupRenameState, SidebarReorderOutcome,
    compute_mirror_drop_index, default_sidebar_persist_scope, derive_footer_scope,
    parse_reorder_command, project_settings_sidebar_for_store, resolve_sidebar_context_target,
    resolve_sidebar_overlays, settings_sidebar_group_key, settings_sidebar_sanitize_config,
    settings_sidebar_user_sep_key,
};
pub use reset::{
    InMemoryResetBridge, PendingResetConfirmation, ResetBridge, ResetRuntimeState,
    ResetStatusNotice, format_reset_bytes,
};
pub use search::{
    SettingsSearchHit, SettingsSearchIndex, core_shuangpin_to_text, locale_to_bcp47,
    pinyin_config_from_store,
};
pub use state::{
    AccentMode, BackdropPreference, ConnectivityAlertLevel, DEFAULT_BACKDROP_STRENGTH,
    DEFAULT_FALLBACK_ACCENT_RGB, DEFAULT_LOCALE_TAG, DEFAULT_NETWORK_TIMEOUT_SECS,
    DownloadConcurrencyMode, MAX_FRAME_PACING_FPS_CAP, MAX_IDLE_GRACE_MS, MAX_INTERACTIVE_TAIL_MS,
    MAX_NETWORK_TIMEOUT_SECS, MAX_RECENT_ACCENT_COLORS, MIN_NETWORK_TIMEOUT_SECS,
    MIN_UNFOCUSED_IDLE_FPS, MirrorPresetCategory, MirrorProbeStatus, MirrorRewriteMode,
    MirrorRoutingMode, MirrorRuleValidationCode, MirrorRuleValidationError,
    MirrorRuleValidationField, MirrorRuleView, MirrorSourcePreset, NetworkProfileMode,
    NetworkSettingsState, OutlineFocusSettings, PageBackgroundMode, ProxyMode, ProxyProtocol,
    ProxySettingsView, ReleaseNotesGroup, SUPPORTED_PATH_TEMPLATE_PLACEHOLDERS,
    UI_APPEARANCE_EXT_NAMESPACE, UI_BACKGROUND_EXT_NAMESPACE, UI_PROMPTS_EXT_NAMESPACE,
    UiAppearanceExtras, UiBackgroundExtras, UiPromptsExtras, UpdateChannel, UpdateDeltaSummary,
    UpdateDownloadLinks, UpdateInstallCapability, UpdatePhaseState, UpdateSettingsState,
    UpdateVerificationLevel, backdrop_preference_to_window_backdrop, drag_guard_preset_to_runtime,
    drag_guard_settings_to_config, expand_path_template, reset_settings_deserialize_error_count,
    resolve_page_transparent_background, sanitize_backdrop_strength, sanitize_frame_pacing_config,
    settings_deserialize_error_count, store_accent_mode, store_backdrop_preference,
    store_background_settings, store_clamped_ui_scale, store_corner_settings,
    store_date_time_format_settings, store_devtools_policy, store_drag_guard_config,
    store_effective_backdrop_strength, store_effective_theme_kind, store_effective_window_backdrop,
    store_font_settings, store_frame_pacing_config, store_loading_feedback, store_locale_tag,
    store_motion_settings, store_outline_focus_settings, store_page_background_mode,
    store_prompt_decision_store, store_resolve_accent_color, store_set_accent_mode,
    store_set_backdrop_preference, store_set_backdrop_strength, store_set_background_settings,
    store_set_corner_custom_n, store_set_corner_preset, store_set_corner_radius_scale,
    store_set_corner_settings, store_set_date_time_format_settings, store_set_devtools_policy,
    store_set_font_settings, store_set_frame_pacing_config, store_set_loading_feedback,
    store_set_locale_tag, store_set_motion_settings, store_set_outline_focus_settings,
    store_set_page_background_mode, store_set_surface_style, store_set_tab_sizing,
    store_set_theme_preference, store_set_title_bar_accent, store_set_ui_scale,
    store_set_update_settings, store_set_window_close_policy, store_surface_style,
    store_sync_network_section, store_tab_sizing, store_theme_preference, store_title_bar_accent,
    store_window_close_policy, validate_mirror_target,
};
pub use unbound_app::BackdropDegradationReason;
pub use unbound_app::DevToolsPolicy;
pub use unbound_app::date_time::{
    ResolvedDateTimeFormat, SecondsOverride, SystemDateTimeFormat, format_rfc3339_local_with,
    global_date_time_format, local_date_time_from_unix_secs,
};
pub use unbound_app::i18n::Locale;
pub use unbound_app::prompt_decisions::{
    PROMPT_ACTION_ASK, PROMPT_ACTION_WINDOW_CLOSE_EXIT,
    PROMPT_ACTION_WINDOW_CLOSE_MINIMIZE_TO_TRAY, PROMPT_ID_WINDOW_CLOSE, PromptActionOption,
    PromptDecisionError, PromptDecisionRecord, PromptDecisionRegistry, PromptDecisionStore,
    PromptDescriptor, PromptDisplayPlacement, PromptSuppressionScope,
    window_close_prompt_descriptor,
};
pub use unbound_gpu::PresentSyncMode;
pub use unbound_platform::{
    FrameBottleneck, FrameHeadroomConfig, FrameHeadroomMonitor, FrameHeadroomSample,
    FrameHeadroomSnapshot, FramePacingConfig, FramePacingTelemetry, FramePressureLevel,
    FrameRateCap, InteractiveFrameRateCap,
};
pub use unbound_settings_core::{
    BuiltinModuleId, BuiltinSettingsData, ControlSpec, DeadKeyGuard, DeadKeyReport,
    DragGuardPresetSetting, DragGuardSettings, ExportOptions, ExportRedactionMode, ExportResult,
    ImportReport, ImportSecretPolicy, ImportStrategy, LoadOutcome, Migration, MigrationError,
    MigrationPipeline, MigrationReport, Namespace, PendingSoftRestartChange, PinyinMatcher,
    PinyinSearchConfig, ResetLevel, ResetOutcome, ResetRegistry, ResetScope, SettingChange,
    SettingDefinition, SettingEffectLevel, SettingSchemaRegistry, SettingSurface, SettingValueType,
    SettingsPatch, SettingsStore, ShuangpinScheme, StoreError, SubscriptionFilter, SubscriptionId,
    UnknownFieldEntry, UnknownFieldsReport, ValidationError, ValidationOutcome, ValueConstraint,
};
pub use unbound_theme::{
    DEFAULT_TAB_FIXED_WIDTH, DEFAULT_TAB_MAX_WIDTH, DEFAULT_TAB_MIN_WIDTH, DateFormatPreference,
    DateTimeFormatSettings, DateTimeParts, DateTimeRegionPolicy, LoadingFeedbackPolicy,
    LoadingFeedbackSettings, MAX_TAB_FIXED_WIDTH, MIN_TAB_FIXED_WIDTH, TabSizingSettings,
    TabWidthModePreference, TimeClockPreference, TimeSecondsPreference,
};
pub use unbound_widgets::PreviewBackdropVisual;
pub use view::{
    ANIMATION_SPEED_PRESETS, BASE_FRAME_RATE_CAP_PRESETS, BG_BLUR_PRESETS, BG_OPACITY_PRESETS,
    BG_SCRIM_PRESETS, BuiltinExpander, DEFAULT_SETTINGS_MAX_SEARCH_RESULTS,
    DEFAULT_SETTINGS_SIDEBAR_WIDTH, DRAG_GUARD_ADVANCED_SECTION_ID, FONT_SCALE_PRESETS,
    INTERACTIVE_FRAME_RATE_CAP_PRESETS, LOADING_DELAY_UI_STEP_MS, MAX_LOADING_DELAY_UI_MS,
    MONO_FONT_PRESETS, NARROW_SETTINGS_SIDEBAR_WIDTH, NETWORK_TIMEOUT_PRESETS, NoopSettingsHooks,
    OUTLINE_OUTSET_GAP_PRESETS, OUTLINE_PRIMARY_WIDTH_PRESETS, PRESENT_SYNC_MODE_PRESETS,
    SETTINGS_ACCENT_COLOR_PICKER_KEY, SETTINGS_ACCENT_HEX_INPUT_KEY,
    SETTINGS_ACCENT_RECENT_CONTEXT_MENU_KEY, SETTINGS_BG_HEX_INPUT_KEY,
    SETTINGS_BG_PICTURE_PICKER_KEY, SETTINGS_BG_RECENT_PICTURE_CONTEXT_MENU_KEY,
    SETTINGS_BG_RECENT_PICTURE_STRIP_SCROLL_KEY, SETTINGS_BG_SLIDESHOW_PICKER_KEY,
    SETTINGS_BG_VIDEO_PICKER_KEY, SETTINGS_BREADCRUMB_HEADER_KEY, SETTINGS_CORNER_PREVIEW_KEY,
    SETTINGS_DEVTOOLS_OPEN_KEY, SETTINGS_EXPANDER_ACCENT_KEY, SETTINGS_EXPANDER_ANIMATIONS_KEY,
    SETTINGS_EXPANDER_CORNER_KEY, SETTINGS_EXPANDER_DRAG_GUARD_KEY,
    SETTINGS_EXPANDER_FRAME_PACING_KEY, SETTINGS_EXPANDER_MANUAL_DOWNLOAD_KEY,
    SETTINGS_EXPANDER_NETWORK_ADVANCED_KEY, SETTINGS_EXPANDER_NETWORK_MIRRORS_KEY,
    SETTINGS_EXPANDER_OUTLINE_FOCUS_KEY, SETTINGS_EXPANDER_RELEASE_NOTES_KEY,
    SETTINGS_EXPANDER_TYPOGRAPHY_KEY, SETTINGS_INSTALL_ARTIFACT_APPLY_BATCH_KEY,
    SETTINGS_INSTALL_ARTIFACT_DISCARD_PENDING_KEY, SETTINGS_INSTALL_ARTIFACT_REFRESH_KEY,
    SETTINGS_MIRROR_RULES_LIST_KEY, SETTINGS_MIRROR_UNDO_REMOVE_KEY,
    SETTINGS_PAGE_FOOTER_DIRTY_BADGE_KEY, SETTINGS_PAGE_FOOTER_EXPORT_KEY,
    SETTINGS_PAGE_FOOTER_IMPORT_KEY, SETTINGS_PAGE_FOOTER_RESET_ALL_KEY,
    SETTINGS_PAGE_FOOTER_RESET_PAGE_KEY, SETTINGS_PAGE_TRANSITION_KEY,
    SETTINGS_PROMPT_CLEAR_ALL_KEY, SETTINGS_PROXY_BYPASS_INPUT_KEY, SETTINGS_PROXY_HOST_INPUT_KEY,
    SETTINGS_PROXY_PORT_INPUT_KEY, SETTINGS_RESET_CONFIRM_CANCEL_KEY,
    SETTINGS_RESET_CONFIRM_DIALOG_KEY, SETTINGS_RESET_CONFIRM_OK_KEY,
    SETTINGS_RESET_TARGETS_ACK_CHECKBOX_KEY, SETTINGS_RESET_TARGETS_CANCEL_KEY,
    SETTINGS_RESET_TARGETS_DIALOG_KEY, SETTINGS_RESET_TARGETS_OK_KEY, SETTINGS_SEARCH_DROPDOWN_KEY,
    SETTINGS_SEARCH_HIT_COUNT_BADGE_KEY, SETTINGS_SEARCH_INPUT_KEY,
    SETTINGS_SELECT_ACCENT_MODE_KEY, SETTINGS_SELECT_ANIM_SPEED_KEY, SETTINGS_SELECT_BACKDROP_KEY,
    SETTINGS_SELECT_BASE_FRAME_CAP_KEY, SETTINGS_SELECT_BG_BLUR_KEY,
    SETTINGS_SELECT_CLOCK_FORMAT_KEY, SETTINGS_SELECT_CORNER_PRESET_KEY,
    SETTINGS_SELECT_CORNER_SCALE_KEY, SETTINGS_SELECT_DATE_FORMAT_KEY,
    SETTINGS_SELECT_DATE_TIME_REGION_KEY, SETTINGS_SELECT_DEVTOOLS_POLICY_KEY,
    SETTINGS_SELECT_DOWNLOAD_MODE_KEY, SETTINGS_SELECT_DOWNLOAD_THREADS_KEY,
    SETTINGS_SELECT_FOCUS_POLICY_KEY, SETTINGS_SELECT_INTERACTIVE_FRAME_CAP_KEY,
    SETTINGS_SELECT_LOCALE_KEY, SETTINGS_SELECT_MIRROR_PRESET_KEY,
    SETTINGS_SELECT_MIRROR_ROUTING_KEY, SETTINGS_SELECT_NETWORK_PROFILE_KEY,
    SETTINGS_SELECT_NETWORK_TIMEOUT_KEY, SETTINGS_SELECT_OUTLINE_GAP_KEY,
    SETTINGS_SELECT_OUTLINE_WIDTH_KEY, SETTINGS_SELECT_PAGE_BG_MODE_KEY,
    SETTINGS_SELECT_PRESENT_SYNC_MODE_KEY, SETTINGS_SELECT_PROXY_MODE_KEY,
    SETTINGS_SELECT_PROXY_PROTOCOL_KEY, SETTINGS_SELECT_REDUCED_MOTION_KEY,
    SETTINGS_SELECT_SECONDS_DISPLAY_KEY, SETTINGS_SELECT_SURFACE_STYLE_KEY,
    SETTINGS_SELECT_TAB_WIDTH_MODE_KEY, SETTINGS_SELECT_UNFOCUSED_IDLE_FPS_KEY,
    SETTINGS_SELECT_UPDATE_CHANNEL_KEY, SETTINGS_SELECT_WINDOW_CLOSE_KEY,
    SETTINGS_SIDEBAR_NARROW_WIDTH_BREAKPOINT, SETTINGS_SLIDER_BACKDROP_STRENGTH_KEY,
    SETTINGS_SLIDER_BG_BLUR_KEY, SETTINGS_SLIDER_BG_LIVE_MOTION_DENSITY_KEY,
    SETTINGS_SLIDER_BG_LIVE_MOTION_SPEED_KEY, SETTINGS_SLIDER_BG_OPACITY_KEY,
    SETTINGS_SLIDER_BG_SCRIM_KEY, SETTINGS_SLIDER_CORNER_N_KEY, SETTINGS_SLIDER_LOADING_DELAY_KEY,
    SETTINGS_SLIDER_OUTLINE_GAP_KEY, SETTINGS_SLIDER_OUTLINE_WIDTH_KEY,
    SETTINGS_SLIDER_TAB_FIXED_WIDTH_KEY, SETTINGS_SOFT_RESTART_DETAILS_TOGGLE_KEY,
    SETTINGS_SOFT_RESTART_DISMISS_APPLIED_KEY, SETTINGS_SOFT_RESTART_LATER_KEY,
    SETTINGS_SOFT_RESTART_NOW_KEY, SETTINGS_SOFT_RESTART_REVERT_KEY,
    SETTINGS_SWITCH_ANIMATIONS_MASTER_KEY, SETTINGS_SWITCH_LOW_LATENCY_INTERACTION_KEY,
    SETTINGS_THEME_CARD_DARK_KEY, SETTINGS_THEME_CARD_HIGH_CONTRAST_KEY,
    SETTINGS_THEME_CARD_LIGHT_KEY, SETTINGS_THEME_CARD_SYSTEM_KEY, SETTINGS_UNKNOWN_FIELDS_ACK_KEY,
    SETTINGS_UNKNOWN_FIELDS_DIALOG_KEY, SETTINGS_UPDATE_LOCAL_PACKAGE_PICKER_KEY,
    SETTINGS_UPDATE_LOCAL_SHA256_INPUT_KEY, SLIDESHOW_INTERVAL_PRESETS, SettingsActionDecoder,
    SettingsBadge, SettingsExtensionSlot, SettingsKeyOutcome, SettingsPageFooterActionsConfig,
    SettingsRenderHooks, SettingsSearchResultMode, SettingsSidebarSurface, SettingsViewBuilderExt,
    SettingsViewConfig, TAB_FIXED_WIDTH_UI_STEP_DP, UI_FONT_PRESETS, UI_SCALE_DROPDOWN_PRESETS,
    UI_SCALE_PRESETS, UNFOCUSED_IDLE_FPS_PRESETS, build_reset_targets_confirm_dialog,
    declarative_action_key, declarative_control_key, declarative_expander_key,
    declarative_item_card_key, declarative_item_reset_key, declarative_modified_dot_key,
    declarative_number_dec_key, declarative_number_inc_key, declarative_setting_hash,
    declarative_toggle_key, decode_action_key, encode_action_key, format_hex_rgb,
    is_builtin_expander_key, mirror_rule_key_hash, mirror_rule_section_key, parse_hex_rgb,
    render_declarative_definitions, render_declarative_module_definitions,
    render_drag_guard_settings_group, render_overlays, render_settings_backup_and_reset_section,
    render_settings_backup_and_reset_section_with_targets, render_settings_preview_card,
    render_settings_search_bar, render_settings_view, render_soft_restart_banner,
    render_theme_preview_card_selector, settings_install_artifact_repair_key,
    settings_install_artifact_toggle_key, settings_mirror_rule_expander_key,
    settings_mirror_rule_expander_key_for_id, settings_mirror_rule_hosts_input_key,
    settings_mirror_rule_mode_select_key, settings_mirror_rule_mode_select_key_for_id,
    settings_mirror_rule_name_input_key, settings_mirror_rule_target_input_key,
    settings_motion_category_speed_key, settings_motion_category_toggle_key,
    settings_prompt_decision_clear_key, settings_prompt_decision_select_key,
    sync_declarative_controls_from_store, sync_declarative_inputs_to_store,
};

pub use view::{render_shortcuts_manager_content, shortcut_entry_matches_filters};
