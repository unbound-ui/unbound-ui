//! `unbound-ui` 门面层统一设置中心导出与可选 JSON 持久化适配器。
//!
//! 严格遵循 ADR-0062 与 ADR-0114 分层红线：
//! - 核心引擎与唯一声明式设置中心入口（[`render_settings_view`] / [`SettingsViewBuilderExt`]）
//!   保持纯内存、零磁盘 I/O；
//! - 本模块在门面层提供完全可选的 [`JsonSettingsStore`] 文件持久化适配器（原子临时文件替换，
//!   缺失或损坏时安全回退默认配置，绝不 panic）、[`apply_settings_to_facade_context`] 同步辅助，
//!   以及四大零重依赖运行时 Bridge 的确定性纯内存伪后端（[`bridges`]）。

pub mod bridges;
pub mod controller;
pub mod persistence;

#[cfg(test)]
mod persistence_tests;

pub use bridges::{
    InMemoryDiagnosticsBridge, InMemoryMcpSettingsBridge, InMemoryShortcutsBridge,
    InMemorySystemIntegrationBridge,
};
pub use controller::{
    DEFAULT_CONTINUOUS_DEBOUNCE_MS, DEFAULT_DISCRETE_DEBOUNCE_MS, DebounceConfig, PersistenceEvent,
    SettingsController, SoftRestartHandler, WriteUrgency,
};
pub use persistence::{
    FileSettingsPersistence, InMemorySettingsPersistence, LoadStatus, PersistenceError,
    PersistenceLoadResult, PersistenceWriteReport, SettingsFormat, SettingsPersistenceBackend,
    SettingsSnapshot, sibling_path_with_suffix, write_bytes_atomic,
};
pub use unbound_settings_core::{
    BuiltinModuleId, BuiltinSettingsData, CURRENT_SCHEMA_VERSION, DeadKeyGuard, DeadKeyReport,
    ExportOptions, ExportRedactionMode, ExportResult, ImportReport, ImportSecretPolicy,
    ImportStrategy, LoadOutcome, McpSection, McpTransportMode, Migration, MigrationError,
    MigrationPipeline, MigrationReport, Namespace, PendingSoftRestartChange, ResetLevel,
    ResetOutcome, ResetRegistry, SettingChange, SettingDefinition, SettingEffectLevel,
    SettingSchemaRegistry, SettingSurface, SettingValueType, SettingsPatch, SettingsStore,
    StoreError, SubscriptionFilter, SubscriptionId, UnknownFieldEntry, UnknownFieldsReport,
};

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

pub use unbound_app::i18n::Locale;
pub use unbound_app::settings::{
    ContentSection, SectionDensity, SectionStack, SettingsCard, SettingsCardDensity,
    SettingsCardGroup, SettingsCardIconPolicy, SettingsExpandableListItem, SettingsExpanderBody,
    SettingsHeroHeader, SettingsIconSlot, SettingsIconSlotWidget, SettingsListItemCard,
    SettingsListToolbar, SettingsPage, SettingsSection, SettingsTrailingAlignment,
    SettingsUpdateHero, format_settings_metadata,
};
pub use unbound_installer_bridge::{
    ARTIFACTS_PROTOCOL_VERSION, ArtifactOperationOutcome, ArtifactOperationResult,
    ArtifactsApplyPlan, ArtifactsApplyResult, ArtifactsApplyStatus, ArtifactsQueryResponse,
    DefaultInstallArtifactsBackend, INSTALLER_RECEIPT_FILE_NAME, InstallArtifactsBackend,
    InstallArtifactsBridgeOutcome, InstallArtifactsConfig, InstallArtifactsError,
    InstallArtifactsRuntime, InstallArtifactsSettingsBridge, MAINTENANCE_STUB_FILE_NAME,
    ProtocolArtifactDescriptor, ProtocolError, WakeCallback, decode_apply_result,
    decode_query_response, encode_apply_plan,
};
pub use unbound_settings::{
    ANIMATION_SPEED_PRESETS, AccentMode, AppCapabilityPermission, BG_BLUR_PRESETS,
    BG_OPACITY_PRESETS, BG_SCRIM_PRESETS, BUILTIN_ARTIFACT_KEY_DESKTOP_SHORTCUT,
    BUILTIN_ARTIFACT_KEY_FILE_ASSOCIATIONS, BUILTIN_ARTIFACT_KEY_PATH_ENTRY,
    BUILTIN_ARTIFACT_KEY_START_MENU_SHORTCUT, BackdropPreferenceKind, BuiltinSettingsModule,
    CONTENT_SCROLL_PERSIST_KEY, DEFAULT_BACKDROP_STRENGTH, DEFAULT_EXPANDED_SECTIONS,
    DEFAULT_FALLBACK_ACCENT_RGB, DEFAULT_LINUX_READONLY_COMMAND_HINT, DEFAULT_LOCALE_TAG,
    DEFAULT_NETWORK_TIMEOUT_SECS, DEFAULT_SETTINGS_MAX_SEARCH_RESULTS,
    DEFAULT_SETTINGS_SIDEBAR_WIDTH, DevToolsPolicy, DiagnosticsBridge, DiagnosticsRuntimeState,
    DiagnosticsSnapshot, FONT_SCALE_PRESETS, FULL_PAGE_SEARCH_SCROLL_PERSIST_KEY,
    INSTALL_ARTIFACTS_REFRESH_DEBOUNCE_MS, InstallArtifactAction, InstallArtifactCategory,
    InstallArtifactDescriptor, InstallArtifactKind, InstallArtifactOperation,
    InstallArtifactStatus, InstallArtifactsPhase, InstallArtifactsState, InstallArtifactsStrings,
    InstallScope, LOADING_DELAY_UI_STEP_MS, LoadingFeedbackPolicy, LoadingFeedbackSettings,
    LocaleOption, LocalizedText, MAX_LOADING_DELAY_UI_MS, MAX_NETWORK_TIMEOUT_SECS,
    MAX_RECENT_ACCENT_COLORS, MIN_NETWORK_TIMEOUT_SECS, MONO_FONT_PRESETS, McpRuntimeSnapshot,
    McpRuntimeState, McpSettingsBridge, MirrorPresetCategory, MirrorProbeStatus, MirrorRewriteMode,
    MirrorRoutingMode, MirrorRuleValidationCode, MirrorRuleValidationError,
    MirrorRuleValidationField, MirrorRuleView, MirrorSourcePreset, NARROW_SETTINGS_SIDEBAR_WIDTH,
    NAV_SCROLL_PERSIST_KEY, NETWORK_TIMEOUT_PRESETS, NetworkProfileMode, NetworkSettingsState,
    NoopSettingsHooks, OutlineFocusSettings, PROMPT_ACTION_ASK, PROMPT_ACTION_WINDOW_CLOSE_EXIT,
    PROMPT_ACTION_WINDOW_CLOSE_MINIMIZE_TO_TRAY, PROMPT_ID_WINDOW_CLOSE, PendingShortcutConflict,
    PerformanceHealthStatus, PermissionAuditEntry, PreviewBackdropVisual, PromptActionOption,
    PromptDecisionError, PromptDecisionRecord, PromptDecisionRegistry, PromptDecisionStore,
    PromptDescriptor, PromptDisplayPlacement, PromptSuppressionScope, ProxyMode, ProxyProtocol,
    ProxySettingsView, ReleaseNotesGroup, SETTINGS_ACCENT_COLOR_PICKER_KEY,
    SETTINGS_ACCENT_HEX_INPUT_KEY, SETTINGS_BG_HEX_INPUT_KEY, SETTINGS_BG_PICTURE_PICKER_KEY,
    SETTINGS_BG_SLIDESHOW_PICKER_KEY, SETTINGS_BG_VIDEO_PICKER_KEY, SETTINGS_BREADCRUMB_HEADER_KEY,
    SETTINGS_CORNER_PREVIEW_KEY, SETTINGS_DEVTOOLS_OPEN_KEY, SETTINGS_EXPANDER_ANIMATIONS_KEY,
    SETTINGS_EXPANDER_CORNER_KEY, SETTINGS_EXPANDER_MANUAL_DOWNLOAD_KEY,
    SETTINGS_EXPANDER_RELEASE_NOTES_KEY, SETTINGS_INSTALL_ARTIFACT_APPLY_BATCH_KEY,
    SETTINGS_INSTALL_ARTIFACT_DISCARD_PENDING_KEY, SETTINGS_INSTALL_ARTIFACT_REFRESH_KEY,
    SETTINGS_MIRROR_RULES_LIST_KEY, SETTINGS_MIRROR_UNDO_REMOVE_KEY,
    SETTINGS_PAGE_FOOTER_DIRTY_BADGE_KEY, SETTINGS_PAGE_FOOTER_EXPORT_KEY,
    SETTINGS_PAGE_FOOTER_IMPORT_KEY, SETTINGS_PAGE_FOOTER_RESET_ALL_KEY,
    SETTINGS_PAGE_FOOTER_RESET_PAGE_KEY, SETTINGS_PAGE_TRANSITION_KEY,
    SETTINGS_PROMPT_CLEAR_ALL_KEY, SETTINGS_PROXY_BYPASS_INPUT_KEY, SETTINGS_PROXY_HOST_INPUT_KEY,
    SETTINGS_PROXY_PORT_INPUT_KEY, SETTINGS_SEARCH_DROPDOWN_KEY,
    SETTINGS_SEARCH_HIT_COUNT_BADGE_KEY, SETTINGS_SEARCH_INPUT_KEY, SETTINGS_SELECT_BACKDROP_KEY,
    SETTINGS_SELECT_BG_BLUR_KEY, SETTINGS_SELECT_CORNER_PRESET_KEY,
    SETTINGS_SELECT_CORNER_SCALE_KEY, SETTINGS_SELECT_DEVTOOLS_POLICY_KEY,
    SETTINGS_SELECT_MIRROR_PRESET_KEY, SETTINGS_SELECT_MIRROR_ROUTING_KEY,
    SETTINGS_SELECT_NETWORK_PROFILE_KEY, SETTINGS_SELECT_NETWORK_TIMEOUT_KEY,
    SETTINGS_SELECT_PROXY_MODE_KEY, SETTINGS_SELECT_PROXY_PROTOCOL_KEY,
    SETTINGS_SELECT_SURFACE_STYLE_KEY, SETTINGS_SELECT_TAB_WIDTH_MODE_KEY,
    SETTINGS_SELECT_UPDATE_CHANNEL_KEY, SETTINGS_SELECT_WINDOW_CLOSE_KEY,
    SETTINGS_SIDEBAR_FOOTER_MAX_ITEMS, SETTINGS_SIDEBAR_NARROW_WIDTH_BREAKPOINT,
    SETTINGS_SLIDER_BACKDROP_STRENGTH_KEY, SETTINGS_SLIDER_CORNER_N_KEY,
    SETTINGS_SLIDER_LOADING_DELAY_KEY, SETTINGS_SLIDER_TAB_FIXED_WIDTH_KEY,
    SETTINGS_SOFT_RESTART_DETAILS_TOGGLE_KEY, SETTINGS_SOFT_RESTART_DISMISS_APPLIED_KEY,
    SETTINGS_SOFT_RESTART_LATER_KEY, SETTINGS_SOFT_RESTART_NOW_KEY,
    SETTINGS_SOFT_RESTART_REVERT_KEY, SETTINGS_SWITCH_ANIMATIONS_MASTER_KEY,
    SETTINGS_THEME_CARD_DARK_KEY, SETTINGS_THEME_CARD_HIGH_CONTRAST_KEY,
    SETTINGS_THEME_CARD_LIGHT_KEY, SETTINGS_THEME_CARD_SYSTEM_KEY,
    SETTINGS_UPDATE_LOCAL_PACKAGE_PICKER_KEY, SETTINGS_UPDATE_LOCAL_SHA256_INPUT_KEY,
    SLIDESHOW_INTERVAL_PRESETS, SUPPORTED_PATH_TEMPLATE_PLACEHOLDERS, SettingsActionDecoder,
    SettingsBadge, SettingsEvent, SettingsExtensionSlot, SettingsItemMeta, SettingsKeyOutcome,
    SettingsModuleDescriptor, SettingsModuleId, SettingsModuleKind, SettingsModulePlacement,
    SettingsPageFooterActionsConfig, SettingsRegistry, SettingsRenderHooks, SettingsSearchHit,
    SettingsSearchIndex, SettingsSearchResultMode, SettingsSidebarSurface, SettingsSidebarZone,
    SettingsStrings, SettingsSystem, SettingsSystemBuilder, SettingsViewBuilderExt,
    SettingsViewConfig, SettingsViewState, ShortcutEntrySnapshot, ShortcutsBridge,
    ShortcutsRuntimeState, ShortcutsSnapshot, SidebarEntry, SidebarFooterItem, SidebarProjection,
    StorageMigrationConflict, StorageMigrationStrategy, SystemIntegrationBridge,
    SystemIntegrationRuntimeState, SystemIntegrationSnapshot, TAB_FIXED_WIDTH_UI_STEP_DP,
    UI_FONT_PRESETS, UI_SCALE_DROPDOWN_PRESETS, UI_SCALE_PRESETS, UpdateChannel,
    UpdateDeltaSummary, UpdateDownloadLinks, UpdateInstallCapability, UpdatePhaseState,
    UpdateSettingsState, UpdateVerificationLevel, apply_event, apply_settings_to_context,
    backdrop_preference_to_window_backdrop, decode_action_key, encode_action_key,
    expand_path_template, format_hex_rgb, mirror_rule_key_hash, mirror_rule_section_key,
    parse_hex_rgb, render_settings_backup_and_reset_section, render_settings_preview_card,
    render_settings_view, render_shortcuts_manager_content, render_soft_restart_banner,
    render_theme_preview_card_selector, reset_settings_deserialize_error_count,
    resolve_builtin_artifact_i18n, sanitize_backdrop_strength, sanitize_frame_pacing_config,
    sanitize_release_notes_groups, sanitize_release_notes_line, sanitize_release_notes_markdown,
    settings_deserialize_error_count, settings_install_artifact_repair_key,
    settings_install_artifact_toggle_key, settings_mirror_rule_expander_key,
    settings_mirror_rule_expander_key_for_id, settings_mirror_rule_hosts_input_key,
    settings_mirror_rule_mode_select_key, settings_mirror_rule_mode_select_key_for_id,
    settings_mirror_rule_name_input_key, settings_mirror_rule_target_input_key,
    settings_prompt_decision_clear_key, settings_prompt_decision_select_key,
    shortcut_entry_matches_filters, store_accent_mode, store_backdrop_preference,
    store_background_settings, store_clamped_ui_scale, store_corner_settings,
    store_date_time_format_settings, store_devtools_policy, store_effective_backdrop_strength,
    store_effective_theme_kind, store_effective_window_backdrop, store_font_settings,
    store_frame_pacing_config, store_loading_feedback, store_locale_tag, store_motion_settings,
    store_outline_focus_settings, store_prompt_decision_store, store_resolve_accent_color,
    store_set_accent_mode, store_set_backdrop_preference, store_set_backdrop_strength,
    store_set_background_settings, store_set_corner_custom_n, store_set_corner_preset,
    store_set_corner_radius_scale, store_set_corner_settings, store_set_date_time_format_settings,
    store_set_devtools_policy, store_set_font_settings, store_set_frame_pacing_config,
    store_set_loading_feedback, store_set_locale_tag, store_set_motion_settings,
    store_set_outline_focus_settings, store_set_surface_style, store_set_tab_sizing,
    store_set_theme_preference, store_set_title_bar_accent, store_set_ui_scale,
    store_set_update_settings, store_set_window_close_policy, store_surface_style,
    store_sync_network_section, store_tab_sizing, store_theme_preference, store_title_bar_accent,
    store_window_close_policy, validate_mirror_target, window_close_prompt_descriptor,
};
pub use unbound_theme::{
    AccentBrand, BackgroundFit, BackgroundMode, BackgroundSettings, CalendarDate, CornerContext,
    CornerOverride, CornerPreset, CornerRadiusScale, CornerRole, CornerSettings,
    DEFAULT_BACKGROUND_BLUR_STRENGTH, DEFAULT_TAB_FIXED_WIDTH, DEFAULT_TAB_MAX_WIDTH,
    DEFAULT_TAB_MIN_WIDTH, DateComponentOrder, DateFormatPreference, DateTimeFormatSettings,
    DateTimeFormatter, DateTimeParts, DateTimeRegionPolicy, FontSettings,
    MAX_BACKGROUND_BLUR_RADIUS, MAX_TAB_FIXED_WIDTH, MIN_TAB_FIXED_WIDTH, MotionCategorySettings,
    MotionCategorySettingsMap, MotionSettings, OutlineMetrics, OutlineSettings, ParsedRfc3339,
    ReducedMotionMode, ResolvedCorner, ResolvedDateTimeFormat, SecondsOverride, SurfaceOverride,
    SurfaceRecipe, SurfaceRole, SurfaceStyle, SystemDateTimeFormat, TabSizingSettings,
    TabWidthModePreference, ThemePreference, TimeClockPreference, TimeSecondsPreference,
    WIN11_ACCENT_PALETTE, WIN11_SOLID_BACKGROUND_PALETTE, WallTime, Weekday, WindowCornerTier,
    background_blur_radius, compute_readability_scrim, compute_readability_scrim_for_surface,
    resolve_effective_backdrop_preference,
};
pub use unbound_widgets::{
    CORNER_PREVIEW_HEIGHT, CORNER_PREVIEW_WIDTH, CornerPreviewDesc, SettingsPreviewCardDesc,
    ThemeModeToggleDesc, emit_corner_preview, emit_settings_preview_card, emit_theme_mode_toggle,
};

use crate::app::{AppContext, BackdropPreference, WakeHandle};

/// 可选 JSON 文件设置持久化适配器（仅存在于 `unbound-ui` 门面层，零强制 I/O）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct JsonSettingsStore {
    path: PathBuf,
}

impl JsonSettingsStore {
    /// 基于目标配置文件路径创建持久化适配器。
    #[must_use]
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into() }
    }

    /// 返回当前绑定的配置文件路径。
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// 从磁盘读取并反序列化 [`SettingsStore`]；若文件不存在、无法读取或 JSON 损坏，
    /// 安全回退至默认 [`SettingsStore::new`]，绝不 panic。
    #[must_use]
    pub fn load_or_default(&self) -> SettingsStore {
        let Ok(raw) = fs::read_to_string(&self.path) else {
            return SettingsStore::new();
        };
        let Ok(value) = serde_json::from_str::<serde_json::Value>(&raw) else {
            return SettingsStore::new();
        };
        SettingsStore::from_json_value_with_migrations(
            value,
            &MigrationPipeline::new(CURRENT_SCHEMA_VERSION),
        )
        .map(|outcome| outcome.store)
        .unwrap_or_else(|_| SettingsStore::new())
    }

    /// 将 [`SettingsStore`] 以美化 JSON 格式原子写入磁盘（先写同目录临时文件再 `rename`，避免半写损坏）。
    ///
    /// # Errors
    /// 创建父目录、序列化、写临时文件或原子重命名失败时返回对应 [`io::Error`]。
    pub fn save(&self, store: &SettingsStore) -> io::Result<()> {
        if let Some(parent) = self.path.parent()
            && !parent.as_os_str().is_empty()
        {
            fs::create_dir_all(parent)?;
        }
        let encoded = store
            .to_json_string_pretty()
            .map_err(|err| io::Error::new(io::ErrorKind::InvalidData, err.to_string()))?;

        let file_name = self
            .path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("settings.json");
        static TMP_SAVE_SEQ: AtomicU64 = AtomicU64::new(0);
        let seq = TMP_SAVE_SEQ.fetch_add(1, Ordering::Relaxed);
        let tmp_name = format!(".{file_name}.tmp.{}.{seq}", std::process::id());
        let tmp_path = match self.path.parent() {
            Some(parent) if !parent.as_os_str().is_empty() => parent.join(tmp_name),
            _ => PathBuf::from(tmp_name),
        };

        fs::write(&tmp_path, encoded.as_bytes())?;
        if let Err(err) = fs::rename(&tmp_path, &self.path) {
            let _ = fs::remove_file(&tmp_path);
            return Err(err);
        }
        Ok(())
    }
}

/// 将 [`SettingsStore`] 中的主题、表面材质、圆角、有效窗口后景材质、后景效果强度、界面缩放与日期时间格式
/// 统一同步至门面 [`AppContext`] 与全局格式器（非 `FollowDesktop` 或高对比度下自动挂起窗口后景，不篡改持久化值）。
pub fn apply_settings_to_facade_context(
    store: &SettingsStore,
    ctx: &mut AppContext,
    system_dark: bool,
) {
    let effective_theme = store_effective_theme_kind(store, system_dark);
    ctx.set_theme(effective_theme);
    ctx.set_surface_style(store_surface_style(store));
    ctx.set_corner_settings(store_corner_settings(store));
    ctx.set_tab_sizing(store_tab_sizing(store));
    ctx.set_frame_pacing_config(store_frame_pacing_config(store));
    let target_backdrop =
        store_effective_window_backdrop(store, effective_theme, ctx.transparency_enabled());
    ctx.set_backdrop(BackdropPreference::from_window_backdrop(Some(
        target_backdrop,
    )));
    ctx.set_backdrop_strength(store_effective_backdrop_strength(store));
    let _ = ctx.set_ui_scale(store_clamped_ui_scale(store));
    ctx.apply_motion_settings(&store_motion_settings(store));
    ctx.apply_loading_feedback_settings(&store_loading_feedback(store));
    ctx.set_single_click_cooldown_ms(store.builtin().input_and_search.single_click_cooldown_ms);

    let app_locale = Locale::resolve_tag_or_system(&store.builtin().language.locale);
    let system_snapshot = unbound_app::probe_system_date_time_format();
    let resolved = ResolvedDateTimeFormat::resolve(
        store_date_time_format_settings(store),
        app_locale,
        system_snapshot,
    );
    unbound_app::set_global_date_time_format(resolved);
}

/// 零样板构造面向当前可执行文件目录的默认安装产物桥接器，并在后台立即启动探测。
///
/// - 若安装目录不存在 `.unbound-installer-receipt.json`（开发态、便携版或未接入安装器），
///   后台首检在单次 `metadata()` 后零子进程立即隐身；
/// - 传入 [`WakeHandle`] 时，后台探测与批量变更完成后自动唤醒静止的窗口事件循环。
#[must_use]
pub fn create_default_install_artifacts_bridge(
    wake: Option<WakeHandle>,
) -> InstallArtifactsSettingsBridge {
    let on_wake: Option<WakeCallback> = wake.map(|handle| {
        Arc::new(move || {
            handle.wake();
        }) as WakeCallback
    });
    InstallArtifactsSettingsBridge::default_for_current_exe(on_wake)
}

/// 将窗口 [`WakeHandle`] 绑定到既有 [`InstallArtifactsSettingsBridge`]（便于 `on_start` 延迟绑定）。
pub fn bind_install_artifacts_wake(bridge: &InstallArtifactsSettingsBridge, wake: WakeHandle) {
    bridge.set_wake_callback(Some(Arc::new(move || {
        wake.wake();
    })));
}

/// 统一路由单条 [`SettingsEvent`]：若为安装产物事件则交由 [`InstallArtifactsSettingsBridge`] 处理，
/// 否则自动回落至纯内存 [`apply_event`] 归约。
///
/// 返回 `true` 表示该事件已由安装产物桥接器消费。
pub fn route_settings_event_with_install_artifacts(
    bridge: &InstallArtifactsSettingsBridge,
    event: &SettingsEvent,
    store: &mut SettingsStore,
    view_state: &mut SettingsViewState,
) -> bool {
    match bridge.handle_event(event, view_state) {
        InstallArtifactsBridgeOutcome::Handled => true,
        InstallArtifactsBridgeOutcome::Ignored => {
            apply_event(store, view_state, event);
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use unbound_math::Vec2;
    use unbound_platform::WindowBackdropMaterial;
    use unbound_settings::{
        store_set_background_settings, store_set_loading_feedback, store_set_motion_settings,
    };
    use unbound_theme::{
        BackdropPreferenceKind, BackgroundMode, BackgroundSettings, ThemePreference,
    };

    use super::{
        JsonSettingsStore, SettingsEvent, SettingsStore, SettingsViewState,
        apply_settings_to_facade_context,
    };
    use crate::app::{AppConfig, AppContext, BackdropPreference, FacadeAppAdapter, UnboundApp};
    use crate::canvas::UiCanvas;

    #[test]
    fn json_settings_store_falls_back_on_missing_and_corrupt_and_roundtrips() {
        let dir =
            std::env::temp_dir().join(format!("unbound_ui_settings_test_{}", std::process::id()));
        let path = dir.join("settings.json");
        let _ = fs::remove_dir_all(&dir);

        let disk = JsonSettingsStore::new(&path);
        assert_eq!(
            disk.load_or_default().builtin().appearance.theme,
            SettingsStore::new().builtin().appearance.theme
        );

        let mut custom = SettingsStore::new();
        let mut vs = SettingsViewState::new();
        super::apply_event(
            &mut custom,
            &mut vs,
            &SettingsEvent::ThemeChanged(ThemePreference::Light),
        );
        super::apply_event(&mut custom, &mut vs, &SettingsEvent::UiScaleChanged(1.5));
        super::apply_event(
            &mut custom,
            &mut vs,
            &SettingsEvent::LocaleChanged("zh-CN".to_owned()),
        );

        assert!(disk.save(&custom).is_ok());
        let loaded = disk.load_or_default();
        assert_eq!(
            loaded.builtin().appearance.theme,
            custom.builtin().appearance.theme
        );
        assert!((loaded.builtin().display.ui_scale - 1.5).abs() < 1e-6);
        assert_eq!(loaded.builtin().language.locale, "zh-CN");

        // 损坏 JSON 时必须安全回退默认值而非 panic。
        assert!(fs::write(&path, "{ invalid json").is_ok());
        assert_eq!(
            disk.load_or_default().builtin().language.locale,
            SettingsStore::new().builtin().language.locale
        );

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn apply_settings_to_facade_context_syncs_backdrop_material_and_strength() {
        let mut store = SettingsStore::new();
        let mut vs = SettingsViewState::new();
        let bg = BackgroundSettings {
            mode: BackgroundMode::FollowDesktop,
            ..Default::default()
        };
        store_set_background_settings(&mut store, &bg);
        super::apply_event(
            &mut store,
            &mut vs,
            &SettingsEvent::ThemeChanged(ThemePreference::Dark),
        );
        super::apply_event(
            &mut store,
            &mut vs,
            &SettingsEvent::BackdropChanged(BackdropPreferenceKind::Acrylic),
        );
        super::apply_event(
            &mut store,
            &mut vs,
            &SettingsEvent::BackdropStrengthChanged(0.42),
        );

        struct SettingsSyncApp {
            store: SettingsStore,
            synced: bool,
        }
        impl UnboundApp for SettingsSyncApp {
            fn title(&self) -> &str {
                "SettingsSync"
            }
            fn on_pointer_move(&mut self, ctx: &mut AppContext, _x: f32, _y: f32) {
                if !self.synced {
                    self.synced = true;
                    apply_settings_to_facade_context(&self.store, ctx, true);
                }
            }
            fn draw(&mut self, _ctx: &AppContext, _canvas: &mut UiCanvas<'_>) {}
        }

        let adapter = FacadeAppAdapter::new(
            AppConfig::default(),
            SettingsSyncApp {
                store,
                synced: false,
            },
        );
        let mut rt = unbound_app::AppRuntime::new(adapter, Vec2::new(800.0, 600.0));
        let _ = rt.dispatch(unbound_app::AppEvent::PointerMove {
            pos: Vec2::new(10.0, 10.0),
            hovered: None,
        });
        assert_eq!(rt.backdrop(), Some(WindowBackdropMaterial::Acrylic));
        assert!((rt.backdrop_strength() - 0.42).abs() < 1e-6);
        assert_eq!(
            rt.app().ui_context().backdrop(),
            BackdropPreference::Acrylic
        );
        assert!((rt.app().ui_context().backdrop_strength() - 0.42).abs() < 1e-6);
    }

    #[test]
    fn apply_settings_to_facade_context_syncs_motion_and_loading_feedback() {
        use unbound_theme::{
            LoadingFeedbackPolicy, LoadingFeedbackSettings, MotionSettings, ReducedMotionMode,
        };

        let mut store = SettingsStore::new();
        let motion = MotionSettings {
            enabled: false,
            reduced_motion: ReducedMotionMode::AlwaysOn,
            ..Default::default()
        };
        store_set_motion_settings(&mut store, &motion);
        store_set_loading_feedback(
            &mut store,
            LoadingFeedbackSettings {
                delay_ms: 550,
                min_visible_ms: 260,
            },
        );

        struct MotionAndLoadingSyncApp {
            store: SettingsStore,
            synced: bool,
        }
        impl UnboundApp for MotionAndLoadingSyncApp {
            fn title(&self) -> &str {
                "MotionAndLoadingSync"
            }
            fn on_pointer_move(&mut self, ctx: &mut AppContext, _x: f32, _y: f32) {
                if !self.synced {
                    self.synced = true;
                    apply_settings_to_facade_context(&self.store, ctx, true);
                }
            }
            fn draw(&mut self, _ctx: &AppContext, _canvas: &mut UiCanvas<'_>) {}
        }

        let adapter = FacadeAppAdapter::new(
            AppConfig::default(),
            MotionAndLoadingSyncApp {
                store,
                synced: false,
            },
        );
        let mut rt = unbound_app::AppRuntime::new(adapter, Vec2::new(800.0, 600.0));
        let _ = rt.dispatch(unbound_app::AppEvent::PointerMove {
            pos: Vec2::new(10.0, 10.0),
            hovered: None,
        });

        let expected_loading = LoadingFeedbackPolicy::new(550, 260);
        assert!(!rt.motion_policy().enabled);
        assert!(rt.motion_policy().reduced_motion);
        assert_eq!(rt.loading_feedback_policy(), expected_loading);
        assert!(!rt.app().ui_context().motion_policy().enabled);
        assert!(rt.app().ui_context().motion_policy().reduced_motion);
        assert_eq!(
            rt.app().ui_context().loading_feedback_policy(),
            expected_loading
        );
    }

    #[test]
    fn declarative_settings_sidebar_projects_three_zones_footer_and_independent_scroll() {
        use unbound_app::{
            AppContext, AppEvent, Application, DirtyFlags, EventOutcome, KeyboardA11yHarness,
            ViewBuilder, mix_key,
        };
        use unbound_icons::FluentIcon;
        use unbound_settings::{
            BuiltinSettingsModule, LocalizedText, NoopSettingsHooks, SettingsEvent,
            SettingsModuleDescriptor, SettingsModuleId, SettingsRegistry, SettingsSidebarZone,
            SettingsViewConfig, SettingsViewState, encode_action_key, render_settings_view,
        };
        use unbound_theme::typography;

        const ROOT_KEY: u64 = 0x5E77_1637;
        const KIND_NAV_MODULE: u16 = 0x0001;

        struct SettingsFacadeTestApp {
            registry: SettingsRegistry,
        }

        impl Application for SettingsFacadeTestApp {
            type State = (SettingsStore, SettingsViewState, SettingsRegistry);

            fn init(&mut self, _: &mut AppContext) -> Self::State {
                (
                    SettingsStore::new(),
                    SettingsViewState::new(),
                    self.registry.clone(),
                )
            }

            fn reduce(
                &mut self,
                state: &mut Self::State,
                event: AppEvent,
                ctx: &mut AppContext,
            ) -> EventOutcome {
                if let AppEvent::Click { node, .. } = event
                    && let Some(ev) = ctx.take_action::<SettingsEvent>(node)
                {
                    super::apply_event(&mut state.0, &mut state.1, &ev);
                    return EventOutcome::stopping(DirtyFlags::ALL);
                }
                EventOutcome::new(DirtyFlags::NONE)
            }

            fn view(&mut self, state: &Self::State, ui: &mut ViewBuilder<'_>) {
                let cfg = SettingsViewConfig::new(super::Locale::EnUs);
                let mut vs = state.1.clone();
                let mut hooks = NoopSettingsHooks;
                render_settings_view(ui, ROOT_KEY, &cfg, &state.0, &mut vs, &state.2, &mut hooks);
            }
        }

        // 先验证默认注册表（Footer 为空）时不渲染底部分隔线与置底容器（零高度）。
        let empty_footer_reg = SettingsRegistry::with_default_modules();
        let sidebar_key = mix_key(ROOT_KEY, 0x51de_ba20);
        let footer_divider_key = mix_key(sidebar_key, 0x30);
        let footer_container_key = mix_key(sidebar_key, 0x31);
        let mut default_harness = KeyboardA11yHarness::new(
            SettingsFacadeTestApp {
                registry: empty_footer_reg,
            },
            1280,
            720,
        );
        let _ = default_harness.settle_frame();
        assert!(
            default_harness
                .runtime()
                .widget_rect(footer_divider_key)
                .is_none(),
            "Footer divider must not render when footer is empty"
        );
        assert!(
            default_harness
                .runtime()
                .widget_rect(footer_container_key)
                .is_none(),
            "Footer container must not render when footer is empty"
        );

        // 再验证三段式分区（Experience -> Separator -> App Header/Items -> Separator -> System）与固定底栏。
        let mut reg = SettingsRegistry::with_default_modules();
        reg.register_app_group(
            LocalizedText::new("Extensions"),
            vec![
                SettingsModuleDescriptor::new(
                    "custom_shortcuts",
                    LocalizedText::new("Custom Shortcuts"),
                    LocalizedText::new("Keyboard shortcuts"),
                    FluentIcon::Keyboard,
                ),
                SettingsModuleDescriptor::new(
                    "plugins",
                    LocalizedText::new("Plugins"),
                    LocalizedText::new("Extension modules"),
                    FluentIcon::Settings,
                ),
            ],
        );
        reg.register_footer_module(SettingsModuleDescriptor::new(
            "about",
            LocalizedText::new("About"),
            LocalizedText::new("Version info"),
            FluentIcon::Info,
        ));
        let projection = reg.project_sidebar(super::Locale::EnUs);
        assert_eq!(projection.footer_items.len(), 1);
        let sep_idx = projection
            .entries
            .iter()
            .position(|e| matches!(e, super::SidebarEntry::Separator))
            .expect("Separator index");
        let hdr_idx = projection
            .entries
            .iter()
            .position(|e| matches!(e, super::SidebarEntry::Header { .. }))
            .expect("App group header index");
        let _ = SettingsSidebarZone::System;
        assert!(
            projection.entries.iter().any(|e| matches!(
                e,
                super::SidebarEntry::Item {
                    module_id: SettingsModuleId::Builtin(BuiltinSettingsModule::Updates),
                    ..
                }
            )),
            "Projection should contain System zone modules"
        );

        // 在矮窗（1280x360）下验证几何对齐、固定底栏与侧栏独立滚轮滚动。
        let mut h = KeyboardA11yHarness::new(SettingsFacadeTestApp { registry: reg }, 1280, 360);
        let _ = h.settle_frame();

        let sidebar_rect = h
            .runtime()
            .widget_rect(sidebar_key)
            .expect("sidebar root rect");
        let expected_left_x =
            sidebar_rect.origin.x + typography::geometry::SETTINGS_SIDEBAR_PADDING_X;

        let sep_rect = h
            .runtime()
            .widget_rect(mix_key(sidebar_key, 0x5e9a_0000 ^ (sep_idx as u64)))
            .expect("Separator rect");
        let hdr_rect = h
            .runtime()
            .widget_rect(mix_key(sidebar_key, 0x9100_0000 ^ (hdr_idx as u64)))
            .expect("Header rect");
        let exp_first_rect = h
            .runtime()
            .widget_rect(encode_action_key(KIND_NAV_MODULE, 0))
            .expect("first nav item rect");
        let exp_second_rect = h
            .runtime()
            .widget_rect(encode_action_key(KIND_NAV_MODULE, 1))
            .expect("second nav item rect");

        assert!(
            (sep_rect.size.y - typography::geometry::SETTINGS_SIDEBAR_SEPARATOR_HEIGHT).abs() < 0.5
        );
        assert!(
            (hdr_rect.size.y - typography::geometry::SETTINGS_SIDEBAR_GROUP_HEADER_HEIGHT).abs()
                < 0.5
        );
        assert!((exp_first_rect.size.y - 36.0).abs() < 0.5);
        assert!(((exp_second_rect.origin.y - exp_first_rect.origin.y) - 40.0).abs() < 0.5);
        assert!((sep_rect.origin.x - expected_left_x).abs() < 0.5);
        assert!((hdr_rect.origin.x - expected_left_x).abs() < 0.5);
        assert!((exp_first_rect.origin.x - expected_left_x).abs() < 0.5);

        let footer_div_rect = h
            .runtime()
            .widget_rect(footer_divider_key)
            .expect("footer divider rect");
        let footer_rect_before = h
            .runtime()
            .widget_rect(footer_container_key)
            .expect("footer container rect");
        assert!(footer_div_rect.size.y >= 0.5);
        assert!(
            footer_rect_before.origin.y > exp_second_rect.origin.y,
            "Footer must be pinned below the primary nav scroll viewport"
        );

        let nav_scroll_id = h.state().1.nav_scroll.id;
        let scroll_max = h.runtime().context().scroll_max_offset(nav_scroll_id);
        assert!(
            scroll_max.y > 0.0,
            "Short window sidebar must produce vertical scroll overflow, got {scroll_max:?}"
        );

        // 触发侧栏独立滚轮滚动，确认主列表向下滚动触达 System 末尾项 Updates，同时 Footer 保持静止。
        let updates_idx = h
            .state()
            .2
            .modules()
            .iter()
            .position(|m| m.id == SettingsModuleId::Builtin(BuiltinSettingsModule::Updates))
            .expect("Updates module index");
        let updates_key = encode_action_key(KIND_NAV_MODULE, updates_idx as u32);
        let updates_rect_before = h
            .runtime()
            .widget_rect(updates_key)
            .expect("Updates item rect before scroll");

        let scroll_pos = Vec2::new(
            sidebar_rect.origin.x + sidebar_rect.size.x * 0.5,
            exp_second_rect.origin.y + 10.0,
        );
        let _ = h.runtime_mut().wheel(scroll_pos, Vec2::new(0.0, -16.0));
        let _ = h.settle_frame();

        let offset_after = h.runtime().context().scroll_offset(nav_scroll_id);
        assert!(
            offset_after.y > 0.0,
            "Independent sidebar wheel must scroll NAV_SCROLL_PERSIST_KEY downward, got {offset_after:?}"
        );
        let clicked_updates_y =
            updates_rect_before.origin.y - offset_after.y + updates_rect_before.size.y * 0.5;
        assert!(
            clicked_updates_y < footer_div_rect.origin.y,
            "Scrolled Updates item must sit above footer divider"
        );
        let _ = h.click(Vec2::new(
            updates_rect_before.origin.x + updates_rect_before.size.x * 0.5,
            clicked_updates_y,
        ));
        let _ = h.settle_frame();
        assert_eq!(
            h.state().1.active_module,
            SettingsModuleId::Builtin(BuiltinSettingsModule::Updates)
        );
        let footer_rect_after = h
            .runtime()
            .widget_rect(footer_container_key)
            .expect("footer container rect after scroll");
        assert!(
            (footer_rect_after.origin.y - footer_rect_before.origin.y).abs() < 0.5,
            "Pinned footer must not scroll with the primary nav list"
        );
    }

    #[test]
    fn declarative_settings_sidebar_keyboard_and_click_decode_kind_nav_module_1_to_1() {
        use unbound_app::{
            AppContext, AppEvent, AppKey, Application, DirtyFlags, EventOutcome,
            KeyboardA11yHarness, Modifiers, ViewBuilder,
        };
        use unbound_icons::FluentIcon;
        use unbound_settings::{
            BuiltinSettingsModule, LocalizedText, NoopSettingsHooks, SettingsActionDecoder,
            SettingsEvent, SettingsModuleDescriptor, SettingsModuleId, SettingsRegistry,
            SettingsViewConfig, SettingsViewState, encode_action_key, render_settings_view,
        };

        const ROOT_KEY: u64 = 0x5E77_1638;
        const KIND_NAV_MODULE: u16 = 0x0001;

        struct NavFacadeApp {
            registry: SettingsRegistry,
        }

        impl Application for NavFacadeApp {
            type State = (SettingsStore, SettingsViewState, SettingsRegistry);

            fn init(&mut self, _: &mut AppContext) -> Self::State {
                (
                    SettingsStore::new(),
                    SettingsViewState::new(),
                    self.registry.clone(),
                )
            }

            fn reduce(
                &mut self,
                state: &mut Self::State,
                event: AppEvent,
                ctx: &mut AppContext,
            ) -> EventOutcome {
                if let AppEvent::Click { node, .. } = event
                    && let Some(ev) = ctx.take_action::<SettingsEvent>(node)
                {
                    super::apply_event(&mut state.0, &mut state.1, &ev);
                    return EventOutcome::stopping(DirtyFlags::ALL);
                }
                EventOutcome::new(DirtyFlags::NONE)
            }

            fn view(&mut self, state: &Self::State, ui: &mut ViewBuilder<'_>) {
                let cfg = SettingsViewConfig::new(super::Locale::EnUs);
                let mut vs = state.1.clone();
                let mut hooks = NoopSettingsHooks;
                render_settings_view(ui, ROOT_KEY, &cfg, &state.0, &mut vs, &state.2, &mut hooks);
            }
        }

        let mut reg = SettingsRegistry::with_default_modules();
        reg.register_app_group(
            LocalizedText::new("Extensions"),
            vec![SettingsModuleDescriptor::new(
                "custom_shortcuts",
                LocalizedText::new("Custom Shortcuts"),
                LocalizedText::new("Keyboard shortcuts"),
                FluentIcon::Keyboard,
            )],
        );
        reg.register_footer_module(SettingsModuleDescriptor::new(
            "about",
            LocalizedText::new("About"),
            LocalizedText::new("Version info"),
            FluentIcon::Info,
        ));

        let mut h = KeyboardA11yHarness::new(NavFacadeApp { registry: reg }, 1280, 900);
        let _ = h.settle_frame();

        let modules = h.state().2.modules();
        let input_search_idx = modules
            .iter()
            .position(|m| m.id == SettingsModuleId::Builtin(BuiltinSettingsModule::InputAndSearch))
            .expect("InputAndSearch module index");
        let custom_shortcuts_idx = modules
            .iter()
            .position(|m| m.id == SettingsModuleId::Custom("custom_shortcuts".to_owned()))
            .expect("custom_shortcuts module index");
        let network_idx = modules
            .iter()
            .position(|m| m.id == SettingsModuleId::Builtin(BuiltinSettingsModule::Network))
            .expect("Network module index");
        let updates_idx = modules
            .iter()
            .position(|m| m.id == SettingsModuleId::Builtin(BuiltinSettingsModule::Updates))
            .expect("Updates module index");

        let input_search_key = encode_action_key(KIND_NAV_MODULE, input_search_idx as u32);
        let custom_shortcuts_key = encode_action_key(KIND_NAV_MODULE, custom_shortcuts_idx as u32);
        let network_key = encode_action_key(KIND_NAV_MODULE, network_idx as u32);
        let updates_key = encode_action_key(KIND_NAV_MODULE, updates_idx as u32);

        // 键盘 ArrowDown / ArrowUp 跳过 Separator 与 Header。
        h.runtime_mut().focus_node(Some(input_search_key));
        let _ = h.settle_frame();
        let bare = Modifiers::default();
        let _ = h.key_down(AppKey::Down, bare);
        let _ = h.key_up(AppKey::Down, bare);
        let _ = h.settle_frame();
        assert_eq!(h.focused(), Some(custom_shortcuts_key));

        let _ = h.key_down(AppKey::Down, bare);
        let _ = h.key_up(AppKey::Down, bare);
        let _ = h.settle_frame();
        assert_eq!(h.focused(), Some(network_key));

        let _ = h.key_down(AppKey::Up, bare);
        let _ = h.key_up(AppKey::Up, bare);
        let _ = h.settle_frame();
        assert_eq!(h.focused(), Some(custom_shortcuts_key));

        // 验证 KIND_NAV_MODULE 1:1 解码与点击激活。
        let mut vs_for_decode = h.state().1.clone();
        let decoded = SettingsActionDecoder::decode(
            updates_key,
            &h.state().0,
            &mut vs_for_decode,
            &h.state().2,
        );
        assert_eq!(
            decoded,
            Some(SettingsEvent::ModuleNavigated {
                module_id: SettingsModuleId::Builtin(BuiltinSettingsModule::Updates),
                subpage_id: None,
            })
        );
        let _ = h.click_node(updates_key);
        let _ = h.settle_frame();
        assert_eq!(
            h.state().1.active_module,
            SettingsModuleId::Builtin(BuiltinSettingsModule::Updates)
        );
    }

    #[test]
    fn apply_settings_to_facade_context_syncs_single_click_cooldown_ms() {
        struct CooldownSyncApp {
            store: SettingsStore,
            synced: bool,
            observed_cooldown_ms: u32,
        }

        impl UnboundApp for CooldownSyncApp {
            fn title(&self) -> &str {
                "CooldownSync"
            }

            fn on_pointer_move(&mut self, ctx: &mut AppContext, _x: f32, _y: f32) {
                if !self.synced {
                    self.synced = true;
                    apply_settings_to_facade_context(&self.store, ctx, true);
                    self.observed_cooldown_ms = ctx.single_click_cooldown_ms();
                }
            }

            fn draw(&mut self, _ctx: &AppContext, _canvas: &mut UiCanvas<'_>) {}
        }

        let mut store = SettingsStore::new();
        let mut vs = SettingsViewState::new();
        assert_eq!(store.builtin().input_and_search.single_click_cooldown_ms, 0);
        let input_sec = unbound_settings_core::InputAndSearchSection {
            single_click_cooldown_ms: 90,
            ..store.builtin().input_and_search.clone()
        };
        super::apply_event(
            &mut store,
            &mut vs,
            &SettingsEvent::InputAndSearchChanged(input_sec),
        );

        let adapter = FacadeAppAdapter::new(
            AppConfig::default(),
            CooldownSyncApp {
                store,
                synced: false,
                observed_cooldown_ms: 0,
            },
        );
        let mut rt = unbound_app::AppRuntime::new(adapter, Vec2::new(800.0, 600.0));
        let _ = rt.dispatch(unbound_app::AppEvent::PointerMove {
            pos: Vec2::new(10.0, 10.0),
            hovered: None,
        });

        assert_eq!(rt.single_click_cooldown_ms(), 90);
        assert_eq!(rt.context().single_click_cooldown_ms(), 90);
        assert_eq!(rt.app().ui_context().single_click_cooldown_ms(), 90);
    }

    #[test]
    fn apply_settings_to_facade_context_syncs_tab_sizing() {
        struct TabSizingSyncApp {
            store: SettingsStore,
            synced: bool,
            observed_tab_sizing: super::TabSizingSettings,
        }

        impl UnboundApp for TabSizingSyncApp {
            fn title(&self) -> &str {
                "TabSizingSync"
            }

            fn on_pointer_move(&mut self, ctx: &mut AppContext, _x: f32, _y: f32) {
                if !self.synced {
                    self.synced = true;
                    apply_settings_to_facade_context(&self.store, ctx, true);
                    self.observed_tab_sizing = ctx.tab_sizing();
                }
            }

            fn draw(&mut self, _ctx: &AppContext, _canvas: &mut UiCanvas<'_>) {}
        }

        let expected = super::TabSizingSettings {
            mode: super::TabWidthModePreference::Fixed,
            fixed_width: 180.0,
            min_width: 100.0,
            max_width: 240.0,
        };
        let mut store = SettingsStore::new();
        unbound_settings::store_set_tab_sizing(&mut store, expected);

        let adapter = FacadeAppAdapter::new(
            AppConfig::default(),
            TabSizingSyncApp {
                store,
                synced: false,
                observed_tab_sizing: super::TabSizingSettings::default(),
            },
        );
        let mut rt = unbound_app::AppRuntime::new(adapter, Vec2::new(800.0, 600.0));
        let _ = rt.dispatch(unbound_app::AppEvent::PointerMove {
            pos: Vec2::new(10.0, 10.0),
            hovered: None,
        });

        assert_eq!(rt.context().tab_sizing(), expected);
        assert_eq!(rt.app().ui_context().tab_sizing(), expected);
    }
}
