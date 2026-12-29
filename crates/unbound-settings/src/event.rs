use std::collections::{BTreeMap, BTreeSet};

use serde_json::Value;
use unbound_anim::MotionPolicy;
use unbound_input::FocusVisualPolicy;
use unbound_math::corner::CORNER_N_ROUND;
use unbound_math::{Rect, Vec2};
use unbound_settings_core::maintenance::{PendingResetPlan, ResetExecutionReport, ResetPreset};
use unbound_settings_core::{
    BuiltinModuleId, DataRootMode, DiagnosticsSection, InputAndSearchSection, McpSection,
    McpTransportMode, ResetLevel, SettingSurface, SettingsStore, StorageSection,
    SystemAndPermissionsSection, WindowClosePolicy, WorkspaceSection,
};
use unbound_theme::{
    BackgroundSettings, CornerPreset, CornerRadiusScale, DEFAULT_LOADING_FEEDBACK_DELAY_MS,
    DEFAULT_OUTLINE_OUTSET_GAP, DEFAULT_OUTLINE_PRIMARY_WIDTH, DEFAULT_TAB_FIXED_WIDTH,
    DateTimeFormatSettings, FloatingTintPreset, FontSettings, LoadingFeedbackSettings,
    MotionSettings, SurfaceStyle, TabSizingSettings, TabWidthModePreference, ThemeFile,
    ThemePreference,
};
use unbound_widgets::{
    ContextClose, ContextMenuState, FocusPulseConfig, FocusPulseState, PageTransitionState,
    PageTransitionTransform, PersistKey, ReorderableListController, ScrollPersistence,
    ScrollableArea, TransitionMode,
};

use unbound_app::prompt_decisions::{
    PROMPT_ACTION_WINDOW_CLOSE_EXIT, PROMPT_ACTION_WINDOW_CLOSE_MINIMIZE_TO_TRAY,
    PROMPT_ID_WINDOW_CLOSE, PromptDecisionStore, PromptSuppressionScope,
};
use unbound_app::{DevToolsPolicy, const_fnv1a_hash};
use unbound_platform::FramePacingConfig;

use super::bridges::{
    DiagnosticsRuntimeState, McpRuntimeState, PendingShortcutConflict, ShortcutsRuntimeState,
    StorageMigrationConflict, StorageMigrationStrategy, SystemIntegrationRuntimeState,
};
use super::install_artifacts::InstallArtifactsState;
use super::module::{BuiltinSettingsModule, SettingsModuleId, SettingsRegistry};
use super::reorder::SettingsSidebarReorderState;
use super::reset::{PendingResetConfirmation, ResetRuntimeState};
use super::search::SettingsSearchHit;
use super::state::{
    AccentMode, BackdropPreference, DEFAULT_BACKDROP_STRENGTH,
    INSTALL_ARTIFACTS_REFRESH_DEBOUNCE_MS, InstallArtifactOperation, InstallArtifactsPhase,
    MirrorRuleView, NetworkProfileMode, NetworkSettingsState, PageBackgroundMode,
    UI_APPEARANCE_EXT_NAMESPACE, UI_BACKGROUND_EXT_NAMESPACE, UI_PROMPTS_EXT_NAMESPACE,
    UiAppearanceExtras, UiBackgroundExtras, UiPromptsExtras, UpdateChannel, UpdateSettingsState,
    sanitize_frame_pacing_config, store_accent_mode, store_clamped_ui_scale,
    store_clear_recent_accent_colors, store_clear_recent_pictures, store_corner_settings,
    store_date_time_format_settings, store_devtools_policy, store_effective_backdrop_strength,
    store_effective_theme_kind, store_effective_window_backdrop, store_font_settings,
    store_frame_pacing_config, store_loading_feedback, store_motion_settings,
    store_outline_focus_settings, store_remove_recent_accent_color, store_remove_recent_picture,
    store_restore_recent_accent_colors, store_restore_recent_pictures, store_set_accent_mode,
    store_set_backdrop_preference, store_set_backdrop_strength, store_set_background_settings,
    store_set_corner_custom_n, store_set_corner_preset, store_set_corner_radius_scale,
    store_set_date_time_format_settings, store_set_devtools_policy, store_set_font_settings,
    store_set_frame_pacing_config, store_set_loading_feedback, store_set_locale_tag,
    store_set_motion_settings, store_set_outline_focus_settings, store_set_page_background_mode,
    store_set_surface_style, store_set_tab_sizing, store_set_theme_preference,
    store_set_title_bar_accent, store_set_ui_scale, store_set_update_settings,
    store_set_window_close_policy, store_surface_style, store_tab_sizing, store_theme_preference,
};

pub const SETTINGS_SELECT_FLOATING_THEME_PRESET_KEY: u64 =
    const_fnv1a_hash("settings.appearance.floating_theme_preset", 0, 0);

pub const SETTINGS_THEME_EDITOR_OPEN_KEY: u64 =
    const_fnv1a_hash("settings.appearance.theme_editor_open", 0, 0);

pub const NAV_SCROLL_PERSIST_KEY: &str = "settings_system.nav_scroll";

pub const CONTENT_SCROLL_PERSIST_KEY: &str = "settings_system.content_scroll";

pub const FULL_PAGE_SEARCH_SCROLL_PERSIST_KEY: &str = "settings_system.search_results_scroll";

pub const MODAL_ID_CONFIRM_RESET_ALL: &str = "settings.confirm_reset_all";

pub const MODAL_ID_CONFIRM_RESET_DOMAIN_PREFIX: &str = "settings.confirm_reset_domain:";

pub const MODAL_ID_CONFIRM_RESET_TARGETS: &str = "settings.confirm_reset_targets";

pub const MODAL_ID_CONFIRM_MCP_ADMIN: &str = "settings.confirm_mcp_admin";

pub const MODAL_ID_CONFIRM_PROMPT_CLEAR_ALL: &str = "settings.confirm_prompt_clear_all";

pub const MODAL_ID_LEAVE_GUARD: &str = "settings.leave_guard";

pub const MODAL_ID_CONFIRM_UPDATE_CANCEL: &str = "settings.confirm_update_cancel";

pub const MODAL_ID_SHORTCUTS_IMPORT_JSON: &str = "settings.shortcuts_import_json";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PendingNavigationGuard {
    pub target_module: SettingsModuleId,
    pub target_subpage: Option<String>,
    pub has_network_draft: bool,
    pub has_install_pending: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SettingsNavigationIntent {
    NavigateSettingsPage {
        module_id: SettingsModuleId,
        subpage_id: Option<String>,
        section_id: Option<String>,
        item_id: String,
    },
    OpenExternalPopup {
        surface_id: String,
        item_id: String,
    },
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum SoftRestartBannerState {
    #[default]
    Hidden,
    PendingChanges {
        count: usize,
    },
    RestartDeferred {
        count: usize,
    },
    Applied,
}

pub const DEFAULT_EXPANDED_SECTIONS: [&str; 8] = [
    "appearance.theme",
    "appearance.accent",
    "appearance.corner_system",
    "background.mode",
    "background.personalize",
    "display.scale",
    "display.frame_pacing",
    "motion.effects",
];

#[derive(Clone, Debug, PartialEq)]
pub enum SettingsEvent {
    ThemeChanged(ThemePreference),
    SurfaceStyleChanged(SurfaceStyle),
    CornerPresetChanged(CornerPreset),
    CornerRadiusScaleChanged(CornerRadiusScale),
    CornerCustomNChanged(f32),
    OutlinePrimaryWidthChanged(f32),
    OutlineOutsetGapChanged(f32),
    FocusVisualPolicyChanged(FocusVisualPolicy),
    AccentModeChanged(AccentMode),
    BackdropChanged(BackdropPreference),
    BackdropStrengthChanged(f32),
    PageBackgroundModeChanged(PageBackgroundMode),
    ShowAccentOnTitleBarChanged(bool),
    TabWidthModeChanged(TabWidthModePreference),
    TabFixedWidthChanged(f32),
    TabSizingChanged(TabSizingSettings),
    BackgroundChanged(BackgroundSettings),
    BrowsePictureRequested,
    BrowseSlideshowFolderRequested,
    SlideshowNextRequested,
    BrowseVideoRequested,
    UiScaleChanged(f32),
    FontChanged(FontSettings),
    FramePacingChanged(FramePacingConfig),
    LocaleChanged(String),
    DateTimeFormatChanged(DateTimeFormatSettings),
    MotionChanged(MotionSettings),
    LoadingFeedbackChanged(LoadingFeedbackSettings),

    UpdateSettingsChanged {
        channel: UpdateChannel,
        auto_check: bool,
        auto_download: bool,
        apply_on_exit: bool,
    },
    UpdateReleaseNotesToggled(bool),
    UpdateManualDownloadToggled(bool),
    UpdateLocalPackageToggled(bool),
    UpdateLocalPackagePathChanged(String),
    UpdateLocalPackageSha256Changed(String),

    UpdateCheckRequested,
    UpdateDownloadRequested,
    UpdatePauseRequested,
    UpdateResumeRequested,
    UpdateCancelRequested,
    UpdateRestartNowRequested,
    UpdateCopyDownloadLinkRequested(String),
    UpdateOpenDownloadLinkRequested(String),
    UpdateBrowseLocalPackageRequested,
    UpdateInstallLocalPackageRequested {
        path: String,
        expected_sha256: Option<String>,
    },

    NetworkProfileModeChanged(NetworkProfileMode),
    NetworkSettingsDraftChanged(NetworkSettingsState),
    MirrorRuleReordered {
        from: usize,
        to: usize,
    },
    MirrorRulesSortedByLatency,

    NetworkSaveRequested,
    NetworkDiscardDraftRequested,
    NetworkDetectSystemProxyRequested,
    NetworkTestConnectivityRequested,
    NetworkProbeMirrorsRequested,
    NetworkProbeSingleMirrorRequested(String),
    NetworkImportProfileRequested,
    NetworkExportProfileRequested,
    NetworkImportRulesFromUrlRequested(String),
    NetworkRestoreBuiltinMirrorsRequested,

    PromptDecisionChanged {
        prompt_id: String,
        action_id: String,
        scope: PromptSuppressionScope,
    },
    PromptDecisionForgotten(String),
    PromptDecisionsCleared {
        prompt_ids: Vec<String>,
    },
    WindowCloseBehaviorChanged(Option<String>),
    DevToolsPolicyChanged(DevToolsPolicy),

    DevToolsOpenRequested,
    ThemeEditorOpenRequested,
    FloatingThemePresetSelected(FloatingTintPreset),
    FloatingThemeCommitted(Box<ThemeFile>),
    FloatingThemeExportRequested,
    FloatingThemeImportRequested,

    InstallArtifactRefresh,
    InstallArtifactSetEnabled {
        id: String,
        enabled: bool,
    },
    InstallArtifactRepair {
        id: String,
    },
    InstallArtifactApplyBatch {
        operations: Vec<InstallArtifactOperation>,
    },
    InstallArtifactDiscardPending,

    ModuleNavigated {
        module_id: SettingsModuleId,
        subpage_id: Option<String>,
    },
    ResetRequested(Option<BuiltinSettingsModule>),

    DeclarativeValueChanged {
        key: String,
        value: Value,
    },
    DeclarativeItemResetRequested(String),
    DeclarativeActionTriggered {
        key: String,
    },
    NavigationIntent(SettingsNavigationIntent),
    ResetDomainRequested(String),
    ResetAllRequested,
    ResetDomainConfirmed(String),
    ResetAllConfirmed,
    ExportSettingsRequested,
    ImportSettingsRequested,
    SoftRestartRequested,
    SoftRestartDeferred,
    SoftRestartRevertRequested,
    SoftRestartApplied,
    SoftRestartDetailsToggled,
    BackgroundSolidPickerToggled,
    BackgroundLiveMotionPickerToggled,
    UnknownFieldsAcknowledged,
    ModalClosed,
    WorkspaceChanged(WorkspaceSection),
    InputAndSearchChanged(InputAndSearchSection),
    StorageChanged(StorageSection),
    StorageDataRootSwitchRequested {
        mode: DataRootMode,
        custom_path: String,
        existing_entries: u32,
    },
    StorageMigrationConfirmed(StorageMigrationStrategy),
    ShortcutsPresetSelected(String),
    ShortcutsScopeFilterChanged(Option<String>),
    ShortcutsConflictsOnlyToggled(bool),
    ShortcutsSearchQueryChanged(String),
    ShortcutsRecordStarted(String),
    ShortcutsRecordCancelled,
    ShortcutsBindingSubmitted {
        command_id: String,
        chord: String,
    },
    ShortcutsConflictOverrideConfirmed,
    ShortcutsResetDefaultRequested,
    ShortcutsResetDefaultConfirmed,
    ShortcutsImportJsonRequested(String),
    ShortcutsExportMarkdownRequested,
    DiagnosticsChanged(DiagnosticsSection),
    DiagnosticsOpenLogDirRequested,
    DiagnosticsOpenDevToolsRequested,
    DiagnosticsExportBundleRequested,
    McpChanged(McpSection),
    McpEnableUiControlRequested,
    McpEnableUiControlConfirmed,
    McpEnableRemoteExposureRequested,
    McpEnableRemoteExposureConfirmed,
    McpRotateTokenRequested,
    SystemAndPermissionsChanged(SystemAndPermissionsSection),
    SystemReopenWelcomeRequested,
    SystemPermissionToggled {
        permission_id: String,
        granted: bool,
    },
    ResetTargetSelectionToggled {
        target_id: String,
        selected: bool,
    },
    ResetPresetRequested(ResetPreset),
    ResetTargetsRequested(Vec<String>),
    ResetIrreversibleAckToggled(bool),
    ResetTargetsConfirmed(Vec<String>),
    ResetTargetsExecuted {
        report: ResetExecutionReport,
        pending_plan: Option<PendingResetPlan>,
    },
    RecentAccentColorRemoved {
        index: usize,
    },
    RecentAccentColorsCleared,
    RecentAccentColorsRestored(Vec<u32>),
    RecentPictureRemoved {
        index: usize,
    },
    RecentPicturesCleared,
    RecentPicturesRestored(Vec<String>),
    ShortcutsBindingRemoved {
        command_id: String,
        chord: String,
    },
    ShortcutsCommandResetDefault(String),
    ShortcutsImportModalOpened,
    ShortcutsImportJsonDraftChanged(String),
    UnknownFieldsDismissed,
    PromptClearAllRequested {
        prompt_ids: Vec<String>,
    },
    PromptClearAllConfirmed,
    PromptClearAllUndoRequested,
    McpEnableAdminRequested,
    McpEnableAdminConfirmed,
    UpdateCancelConfirmRequested,
    UpdateCancelConfirmed,
    NavigationGuardStay,
    NavigationGuardDiscardAndLeave,
    NavigationGuardSaveAndLeave,
    StorageMigrationStrategySelected(StorageMigrationStrategy),
}

fn compute_settings_route_id(module_id: &SettingsModuleId, subpage_stack: &[String]) -> u64 {
    let mut hash = const_fnv1a_hash("settings_route", 0, 0);
    for b in module_id.id_str().as_bytes() {
        hash ^= u64::from(*b);
        hash = hash.wrapping_mul(0x0000_0100_0000_01B3);
    }
    for seg in subpage_stack {
        hash ^= 0xFF;
        hash = hash.wrapping_mul(0x0000_0100_0000_01B3);
        for b in seg.as_bytes() {
            hash ^= u64::from(*b);
            hash = hash.wrapping_mul(0x0000_0100_0000_01B3);
        }
    }
    hash
}

#[derive(Clone, Debug)]
pub struct SettingsViewState {
    pub active_module: SettingsModuleId,
    pub subpage_stack: Vec<String>,
    pub subpage_return_focus_stack: Vec<Option<u64>>,
    pub pending_subpage_return_focus_key: Option<u64>,
    pub search_query: String,
    pub search_dropdown_open: bool,
    pub search_highlighted_index: Option<usize>,
    pub highlighted_item_id: Option<String>,
    pub pending_scroll_target: Option<String>,
    pub pending_expand_section: Option<String>,
    pub focus_pulse: FocusPulseState,
    pub pending_navigation_intent: Option<SettingsNavigationIntent>,
    pub soft_restart_deferred: bool,
    pub soft_restart_applied: bool,
    pub soft_restart_applied_summary: Option<String>,
    pub soft_restart_details_expanded: bool,
    pub unknown_fields_acknowledged: bool,
    pub active_modal: Option<String>,
    pub last_synced_store_revision: Option<u64>,
    pub expanded_sections: BTreeSet<String>,
    pub hex_input: String,
    pub bg_hex_input: String,
    pub bg_lm_hex_input: String,
    pub bg_solid_picker_open: bool,
    pub bg_lm_picker_open: bool,
    pub resolved_desktop_wallpaper_path: Option<Option<String>>,
    pub bg_lm_density_input: f32,
    pub bg_lm_speed_input: f32,
    pub bg_opacity_input: f32,
    pub bg_blur_input: f32,
    pub bg_scrim_input: f32,
    pub proxy_host_input: String,
    pub proxy_port_input: String,
    pub proxy_bypass_input: String,
    pub local_package_path_input: String,
    pub local_package_sha256_input: String,
    pub background_picture_path_input: String,
    pub background_slideshow_folder_input: String,
    pub background_video_path_input: String,
    pub nav_scroll: ScrollableArea,
    pub content_scroll: ScrollableArea,
    pub search_results_scroll: ScrollableArea,
    pub page_transition: PageTransitionState,
    pub(crate) search_clear_pending: bool,
    pub nav_drawer_open: bool,
    pub corner_custom_n_input: f32,
    pub outline_primary_width_input: f32,
    pub outline_outset_gap_input: f32,
    pub outline_primary_width_custom_active: bool,
    pub outline_outset_gap_custom_active: bool,
    pub backdrop_strength_input: f32,
    pub loading_delay_ms_input: u32,
    pub tab_fixed_width_input: f32,
    pub mirror_reorder: ReorderableListController,
    pub mirror_hosts_inputs: BTreeMap<String, String>,
    pub last_deleted_mirror_rule: Option<(usize, MirrorRuleView)>,
    pub pending_mirror_focus_key: Option<u64>,
    pub network_save_error: Option<String>,
    pub sidebar_reorder: SettingsSidebarReorderState,
    pub last_install_artifacts_refresh_ms: Option<u64>,
    pub(crate) was_on_installation_module: bool,
    pub slideshow_advance_count: u64,
    pub network_draft: NetworkSettingsState,
    pub updates_runtime: UpdateSettingsState,
    pub install_artifacts: InstallArtifactsState,
    pub session_prompt_decisions: PromptDecisionStore,
    pub shortcuts_runtime: ShortcutsRuntimeState,
    pub diagnostics_runtime: DiagnosticsRuntimeState,
    pub mcp_runtime: McpRuntimeState,
    pub system_integration_runtime: SystemIntegrationRuntimeState,
    pub reset_runtime: ResetRuntimeState,
    pub pending_storage_migration: Option<StorageMigrationConflict>,
    pub storage_cache_dir_input: String,
    pub storage_custom_root_input: String,
    pub shortcuts_search_input: String,
    pub font_search_input: String,
    pub mcp_bind_host_input: String,
    pub mcp_port_input: String,
    pub mcp_allowed_hosts_input: String,
    pub mcp_allowed_origins_input: String,
    pub deleted_mirror_rules_stack: Vec<(usize, MirrorRuleView)>,
    pub last_deleted_recent_accent_colors: Option<Vec<u32>>,
    pub last_deleted_recent_pictures: Option<Vec<String>>,
    pub last_cleared_prompt_decisions: Vec<(String, String, PromptSuppressionScope)>,
    pub pending_prompt_clear_ids: Vec<String>,
    pub pending_navigation_guard: Option<PendingNavigationGuard>,
    pub selected_storage_migration_strategy: StorageMigrationStrategy,
    pub last_storage_migration_strategy: Option<StorageMigrationStrategy>,
    pub shortcuts_import_json_input: String,
    pub shortcuts_import_error: Option<String>,
    pub accent_recent_context_menu: ContextMenuState,
    pub accent_recent_context_target: Option<(usize, u32)>,
    pub bg_recent_picture_context_menu: ContextMenuState,
    pub bg_recent_picture_context_target: Option<(usize, String)>,
    pub recent_picture_thumbnails: crate::recent_picture_thumbs::RecentPictureThumbnailCache,
    pub floating_theme_preset: FloatingTintPreset,
}

impl Default for SettingsViewState {
    fn default() -> Self {
        let expanded_sections = DEFAULT_EXPANDED_SECTIONS
            .into_iter()
            .map(str::to_owned)
            .collect();
        let nav_scroll = ScrollableArea::vertical(
            const_fnv1a_hash(NAV_SCROLL_PERSIST_KEY, 0, 0),
            Rect::ZERO,
            0.0,
            ScrollPersistence::Persist(PersistKey::new(NAV_SCROLL_PERSIST_KEY)),
        );
        let content_scroll = ScrollableArea::vertical(
            const_fnv1a_hash(CONTENT_SCROLL_PERSIST_KEY, 0, 0),
            Rect::ZERO,
            0.0,
            ScrollPersistence::Ephemeral,
        );
        let search_results_scroll = ScrollableArea::vertical(
            const_fnv1a_hash(FULL_PAGE_SEARCH_SCROLL_PERSIST_KEY, 0, 0),
            Rect::ZERO,
            0.0,
            ScrollPersistence::Ephemeral,
        );
        let initial_module = SettingsModuleId::Builtin(BuiltinSettingsModule::Appearance);
        let initial_route_id = compute_settings_route_id(&initial_module, &[]);
        let page_transition =
            PageTransitionState::new(initial_route_id).with_mode(TransitionMode::SingleEnter);
        Self {
            active_module: initial_module,
            subpage_stack: Vec::new(),
            subpage_return_focus_stack: Vec::new(),
            pending_subpage_return_focus_key: None,
            search_query: String::new(),
            search_dropdown_open: false,
            search_highlighted_index: None,
            highlighted_item_id: None,
            pending_scroll_target: None,
            pending_expand_section: None,
            focus_pulse: FocusPulseState::new(),
            pending_navigation_intent: None,
            soft_restart_deferred: false,
            soft_restart_applied: false,
            soft_restart_applied_summary: None,
            soft_restart_details_expanded: false,
            unknown_fields_acknowledged: false,
            active_modal: None,
            last_synced_store_revision: None,
            expanded_sections,
            hex_input: String::new(),
            bg_hex_input: String::new(),
            bg_lm_hex_input: String::new(),
            bg_solid_picker_open: false,
            bg_lm_picker_open: false,
            resolved_desktop_wallpaper_path: None,
            bg_lm_density_input: unbound_theme::DEFAULT_LIVE_MOTION_DENSITY,
            bg_lm_speed_input: 1.0,
            bg_opacity_input: 1.0,
            bg_blur_input: 0.0,
            bg_scrim_input: 0.55,
            proxy_host_input: String::new(),
            proxy_port_input: String::new(),
            proxy_bypass_input: String::new(),
            local_package_path_input: String::new(),
            local_package_sha256_input: String::new(),
            background_picture_path_input: String::new(),
            background_slideshow_folder_input: String::new(),
            background_video_path_input: String::new(),
            nav_scroll,
            content_scroll,
            search_results_scroll,
            page_transition,
            search_clear_pending: false,
            nav_drawer_open: false,
            corner_custom_n_input: CORNER_N_ROUND,
            outline_primary_width_input: DEFAULT_OUTLINE_PRIMARY_WIDTH,
            outline_outset_gap_input: DEFAULT_OUTLINE_OUTSET_GAP,
            outline_primary_width_custom_active: false,
            outline_outset_gap_custom_active: false,
            backdrop_strength_input: DEFAULT_BACKDROP_STRENGTH,
            loading_delay_ms_input: DEFAULT_LOADING_FEEDBACK_DELAY_MS,
            tab_fixed_width_input: DEFAULT_TAB_FIXED_WIDTH,
            mirror_reorder: ReorderableListController::new(),
            mirror_hosts_inputs: BTreeMap::new(),
            last_deleted_mirror_rule: None,
            pending_mirror_focus_key: None,
            network_save_error: None,
            sidebar_reorder: SettingsSidebarReorderState::default(),
            last_install_artifacts_refresh_ms: None,
            was_on_installation_module: false,
            slideshow_advance_count: 0,
            network_draft: NetworkSettingsState::default(),
            updates_runtime: UpdateSettingsState::default(),
            install_artifacts: InstallArtifactsState::default(),
            session_prompt_decisions: PromptDecisionStore::default(),
            shortcuts_runtime: ShortcutsRuntimeState::default(),
            diagnostics_runtime: DiagnosticsRuntimeState::default(),
            mcp_runtime: McpRuntimeState::default(),
            system_integration_runtime: SystemIntegrationRuntimeState::default(),
            reset_runtime: ResetRuntimeState::default(),
            pending_storage_migration: None,
            storage_cache_dir_input: String::new(),
            storage_custom_root_input: String::new(),
            shortcuts_search_input: String::new(),
            font_search_input: String::new(),
            mcp_bind_host_input: String::new(),
            mcp_port_input: String::new(),
            mcp_allowed_hosts_input: String::new(),
            mcp_allowed_origins_input: String::new(),
            deleted_mirror_rules_stack: Vec::new(),
            last_deleted_recent_accent_colors: None,
            last_deleted_recent_pictures: None,
            last_cleared_prompt_decisions: Vec::new(),
            pending_prompt_clear_ids: Vec::new(),
            pending_navigation_guard: None,
            selected_storage_migration_strategy: StorageMigrationStrategy::MigrateCurrent,
            last_storage_migration_strategy: None,
            shortcuts_import_json_input: String::new(),
            shortcuts_import_error: None,
            accent_recent_context_menu: ContextMenuState::new(),
            accent_recent_context_target: None,
            bg_recent_picture_context_menu: ContextMenuState::new(),
            bg_recent_picture_context_target: None,
            recent_picture_thumbnails:
                crate::recent_picture_thumbs::RecentPictureThumbnailCache::new(),
            floating_theme_preset: FloatingTintPreset::default(),
        }
    }
}

impl PartialEq for SettingsViewState {
    fn eq(&self, other: &Self) -> bool {
        self.active_module == other.active_module
            && self.subpage_stack == other.subpage_stack
            && self.subpage_return_focus_stack == other.subpage_return_focus_stack
            && self.pending_subpage_return_focus_key == other.pending_subpage_return_focus_key
            && self.search_query == other.search_query
            && self.search_dropdown_open == other.search_dropdown_open
            && self.search_highlighted_index == other.search_highlighted_index
            && self.highlighted_item_id == other.highlighted_item_id
            && self.pending_scroll_target == other.pending_scroll_target
            && self.pending_expand_section == other.pending_expand_section
            && self.focus_pulse == other.focus_pulse
            && self.pending_navigation_intent == other.pending_navigation_intent
            && self.soft_restart_deferred == other.soft_restart_deferred
            && self.soft_restart_applied == other.soft_restart_applied
            && self.soft_restart_applied_summary == other.soft_restart_applied_summary
            && self.soft_restart_details_expanded == other.soft_restart_details_expanded
            && self.unknown_fields_acknowledged == other.unknown_fields_acknowledged
            && self.active_modal == other.active_modal
            && self.last_synced_store_revision == other.last_synced_store_revision
            && self.expanded_sections == other.expanded_sections
            && self.hex_input == other.hex_input
            && self.bg_hex_input == other.bg_hex_input
            && self.bg_lm_hex_input == other.bg_lm_hex_input
            && self.bg_solid_picker_open == other.bg_solid_picker_open
            && self.bg_lm_picker_open == other.bg_lm_picker_open
            && self.resolved_desktop_wallpaper_path == other.resolved_desktop_wallpaper_path
            && self.bg_lm_density_input == other.bg_lm_density_input
            && self.bg_lm_speed_input == other.bg_lm_speed_input
            && self.bg_opacity_input == other.bg_opacity_input
            && self.bg_blur_input == other.bg_blur_input
            && self.bg_scrim_input == other.bg_scrim_input
            && self.proxy_host_input == other.proxy_host_input
            && self.proxy_port_input == other.proxy_port_input
            && self.proxy_bypass_input == other.proxy_bypass_input
            && self.local_package_path_input == other.local_package_path_input
            && self.local_package_sha256_input == other.local_package_sha256_input
            && self.background_picture_path_input == other.background_picture_path_input
            && self.background_slideshow_folder_input == other.background_slideshow_folder_input
            && self.background_video_path_input == other.background_video_path_input
            && self.nav_scroll == other.nav_scroll
            && self.content_scroll == other.content_scroll
            && self.search_results_scroll == other.search_results_scroll
            && self.page_transition == other.page_transition
            && self.search_clear_pending == other.search_clear_pending
            && self.nav_drawer_open == other.nav_drawer_open
            && self.corner_custom_n_input == other.corner_custom_n_input
            && self.outline_primary_width_input == other.outline_primary_width_input
            && self.outline_outset_gap_input == other.outline_outset_gap_input
            && self.outline_primary_width_custom_active == other.outline_primary_width_custom_active
            && self.outline_outset_gap_custom_active == other.outline_outset_gap_custom_active
            && self.backdrop_strength_input == other.backdrop_strength_input
            && self.loading_delay_ms_input == other.loading_delay_ms_input
            && self.tab_fixed_width_input == other.tab_fixed_width_input
            && self.mirror_reorder == other.mirror_reorder
            && self.mirror_hosts_inputs == other.mirror_hosts_inputs
            && self.last_deleted_mirror_rule == other.last_deleted_mirror_rule
            && self.pending_mirror_focus_key == other.pending_mirror_focus_key
            && self.network_save_error == other.network_save_error
            && self.sidebar_reorder == other.sidebar_reorder
            && self.last_install_artifacts_refresh_ms == other.last_install_artifacts_refresh_ms
            && self.was_on_installation_module == other.was_on_installation_module
            && self.slideshow_advance_count == other.slideshow_advance_count
            && self.network_draft == other.network_draft
            && self.updates_runtime == other.updates_runtime
            && self.install_artifacts == other.install_artifacts
            && self.session_prompt_decisions == other.session_prompt_decisions
            && self.shortcuts_runtime == other.shortcuts_runtime
            && self.diagnostics_runtime == other.diagnostics_runtime
            && self.mcp_runtime == other.mcp_runtime
            && self.system_integration_runtime == other.system_integration_runtime
            && self.reset_runtime == other.reset_runtime
            && self.pending_storage_migration == other.pending_storage_migration
            && self.storage_cache_dir_input == other.storage_cache_dir_input
            && self.storage_custom_root_input == other.storage_custom_root_input
            && self.shortcuts_search_input == other.shortcuts_search_input
            && self.mcp_bind_host_input == other.mcp_bind_host_input
            && self.mcp_port_input == other.mcp_port_input
            && self.mcp_allowed_hosts_input == other.mcp_allowed_hosts_input
            && self.mcp_allowed_origins_input == other.mcp_allowed_origins_input
            && self.deleted_mirror_rules_stack == other.deleted_mirror_rules_stack
            && self.last_deleted_recent_accent_colors == other.last_deleted_recent_accent_colors
            && self.last_deleted_recent_pictures == other.last_deleted_recent_pictures
            && self.last_cleared_prompt_decisions == other.last_cleared_prompt_decisions
            && self.pending_prompt_clear_ids == other.pending_prompt_clear_ids
            && self.pending_navigation_guard == other.pending_navigation_guard
            && self.selected_storage_migration_strategy == other.selected_storage_migration_strategy
            && self.last_storage_migration_strategy == other.last_storage_migration_strategy
            && self.shortcuts_import_json_input == other.shortcuts_import_json_input
            && self.shortcuts_import_error == other.shortcuts_import_error
            && self.accent_recent_context_menu.is_open()
                == other.accent_recent_context_menu.is_open()
            && self.accent_recent_context_target == other.accent_recent_context_target
            && self.bg_recent_picture_context_menu.is_open()
                == other.bg_recent_picture_context_menu.is_open()
            && self.bg_recent_picture_context_target == other.bg_recent_picture_context_target
            && self.floating_theme_preset == other.floating_theme_preset
    }
}

#[must_use]
pub fn resolve_recent_accent_context_target(
    node_key: u64,
    store: &SettingsStore,
) -> Option<(usize, u32)> {
    let (kind, payload) = crate::view::keys::decode_action_key(node_key)?;
    if kind != crate::view::keys::KIND_ACCENT_RECENT {
        return None;
    }
    let index = payload as usize;
    let rgb = *store.builtin().appearance.recent_accent_colors.get(index)?;
    Some((index, rgb))
}

pub fn open_recent_accent_context_menu(
    view_state: &mut SettingsViewState,
    target: (usize, u32),
    anchor: Vec2,
    target_node_key: Option<u64>,
) {
    view_state.sidebar_reorder.close_context_menu();
    dismiss_recent_picture_context_menu(view_state);
    view_state.accent_recent_context_target = Some(target);
    view_state
        .accent_recent_context_menu
        .open_at(anchor, target_node_key.unwrap_or(0), None);
}

pub fn dismiss_recent_accent_context_menu(view_state: &mut SettingsViewState) -> bool {
    let was_open = view_state.accent_recent_context_menu.is_open()
        || view_state.accent_recent_context_target.is_some();
    if view_state.accent_recent_context_menu.is_open() {
        view_state
            .accent_recent_context_menu
            .close(ContextClose::Escape);
    }
    view_state.accent_recent_context_target = None;
    was_open
}

pub fn activate_recent_accent_context_menu_action(
    view_state: &mut SettingsViewState,
    store: &SettingsStore,
    item_index: usize,
) -> Option<SettingsEvent> {
    let target = view_state.accent_recent_context_target;
    dismiss_recent_accent_context_menu(view_state);
    if item_index != 0 {
        return None;
    }
    let (index, expected_rgb) = target?;
    let current_rgb = store
        .builtin()
        .appearance
        .recent_accent_colors
        .get(index)
        .copied()?;
    if current_rgb != expected_rgb {
        return None;
    }
    Some(SettingsEvent::RecentAccentColorRemoved { index })
}

#[must_use]
pub fn resolve_recent_picture_context_target(
    node_key: u64,
    store: &SettingsStore,
) -> Option<(usize, String)> {
    let (kind, payload) = crate::view::keys::decode_action_key(node_key)?;
    if kind != crate::view::keys::KIND_BG_RECENT_PICTURE {
        return None;
    }
    let index = payload as usize;
    let bg = crate::state::store_background_settings(store);
    let path = bg.recent_pictures.get(index)?.clone();
    Some((index, path))
}

pub fn open_recent_picture_context_menu(
    view_state: &mut SettingsViewState,
    target: (usize, String),
    anchor: Vec2,
    target_node_key: Option<u64>,
) {
    view_state.sidebar_reorder.close_context_menu();
    dismiss_recent_accent_context_menu(view_state);
    view_state.bg_recent_picture_context_target = Some(target);
    view_state
        .bg_recent_picture_context_menu
        .open_at(anchor, target_node_key.unwrap_or(0), None);
}

pub fn dismiss_recent_picture_context_menu(view_state: &mut SettingsViewState) -> bool {
    let was_open = view_state.bg_recent_picture_context_menu.is_open()
        || view_state.bg_recent_picture_context_target.is_some();
    if view_state.bg_recent_picture_context_menu.is_open() {
        view_state
            .bg_recent_picture_context_menu
            .close(ContextClose::Escape);
    }
    view_state.bg_recent_picture_context_target = None;
    was_open
}

pub fn activate_recent_picture_context_menu_action(
    view_state: &mut SettingsViewState,
    store: &SettingsStore,
    item_index: usize,
) -> Option<SettingsEvent> {
    let target = view_state.bg_recent_picture_context_target.clone();
    dismiss_recent_picture_context_menu(view_state);
    if item_index != 0 {
        return None;
    }
    let (index, expected_path) = target?;
    let bg = crate::state::store_background_settings(store);
    let current_path = bg.recent_pictures.get(index)?;
    if current_path != &expected_path {
        return None;
    }
    Some(SettingsEvent::RecentPictureRemoved { index })
}

impl SettingsViewState {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    #[must_use]
    pub fn current_route_id(&self) -> u64 {
        compute_settings_route_id(&self.active_module, &self.subpage_stack)
    }

    pub fn request_scroll_to(&mut self, item_id: impl Into<String>) {
        self.pending_scroll_target = Some(item_id.into());
    }

    pub fn take_pending_scroll_target(&mut self) -> Option<String> {
        self.pending_scroll_target.take()
    }

    pub fn open_modal(&mut self, modal_id: impl Into<String>) {
        self.active_modal = Some(modal_id.into());
    }

    pub fn close_modal(&mut self) {
        self.active_modal = None;
        self.reset_runtime.pending_confirmation = None;
    }

    pub fn take_pending_expand_section(&mut self) -> Option<String> {
        self.pending_expand_section.take()
    }

    pub fn take_pending_navigation_intent(&mut self) -> Option<SettingsNavigationIntent> {
        self.pending_navigation_intent.take()
    }

    pub fn open_reset_domain_confirm(&mut self, domain: impl Into<String>) {
        self.active_modal = Some(format!(
            "{MODAL_ID_CONFIRM_RESET_DOMAIN_PREFIX}{}",
            domain.into()
        ));
    }

    pub fn open_reset_all_confirm(&mut self) {
        self.active_modal = Some(MODAL_ID_CONFIRM_RESET_ALL.to_owned());
    }

    pub fn open_reset_targets_confirm(
        &mut self,
        target_ids: Vec<String>,
        requires_irreversible_ack: bool,
        label: Option<String>,
    ) {
        self.reset_runtime.pending_confirmation = Some(PendingResetConfirmation {
            target_ids,
            requires_irreversible_ack,
            irreversible_acked: false,
            label,
        });
        self.active_modal = Some(MODAL_ID_CONFIRM_RESET_TARGETS.to_owned());
    }

    #[must_use]
    pub fn reset_confirm_domain(&self) -> Option<&str> {
        self.active_modal
            .as_deref()
            .and_then(|id| id.strip_prefix(MODAL_ID_CONFIRM_RESET_DOMAIN_PREFIX))
    }

    #[must_use]
    pub fn is_reset_all_confirm_open(&self) -> bool {
        self.active_modal.as_deref() == Some(MODAL_ID_CONFIRM_RESET_ALL)
    }

    #[must_use]
    pub fn is_reset_targets_confirm_open(&self) -> bool {
        self.active_modal.as_deref() == Some(MODAL_ID_CONFIRM_RESET_TARGETS)
    }

    pub fn open_mcp_admin_confirm(&mut self) {
        self.active_modal = Some(MODAL_ID_CONFIRM_MCP_ADMIN.to_owned());
    }

    #[must_use]
    pub fn is_mcp_admin_confirm_open(&self) -> bool {
        self.active_modal.as_deref() == Some(MODAL_ID_CONFIRM_MCP_ADMIN)
    }

    pub fn open_prompt_clear_all_confirm(&mut self, prompt_ids: Vec<String>) {
        self.pending_prompt_clear_ids = prompt_ids;
        self.active_modal = Some(MODAL_ID_CONFIRM_PROMPT_CLEAR_ALL.to_owned());
    }

    #[must_use]
    pub fn is_prompt_clear_all_confirm_open(&self) -> bool {
        self.active_modal.as_deref() == Some(MODAL_ID_CONFIRM_PROMPT_CLEAR_ALL)
    }

    pub fn open_update_cancel_confirm(&mut self) {
        self.active_modal = Some(MODAL_ID_CONFIRM_UPDATE_CANCEL.to_owned());
    }

    #[must_use]
    pub fn is_update_cancel_confirm_open(&self) -> bool {
        self.active_modal.as_deref() == Some(MODAL_ID_CONFIRM_UPDATE_CANCEL)
    }

    pub fn open_shortcuts_import_modal(&mut self) {
        self.shortcuts_import_error = None;
        self.active_modal = Some(MODAL_ID_SHORTCUTS_IMPORT_JSON.to_owned());
    }

    #[must_use]
    pub fn is_shortcuts_import_modal_open(&self) -> bool {
        self.active_modal.as_deref() == Some(MODAL_ID_SHORTCUTS_IMPORT_JSON)
    }

    #[must_use]
    pub fn is_leave_guard_open(&self) -> bool {
        self.active_modal.as_deref() == Some(MODAL_ID_LEAVE_GUARD)
    }

    pub fn push_deleted_mirror_rule(&mut self, index: usize, rule: MirrorRuleView) {
        self.deleted_mirror_rules_stack.push((index, rule));
        self.last_deleted_mirror_rule = self.deleted_mirror_rules_stack.last().cloned();
    }

    pub fn pop_deleted_mirror_rule(&mut self) -> Option<(usize, MirrorRuleView)> {
        let popped = self.deleted_mirror_rules_stack.pop();
        self.last_deleted_mirror_rule = self.deleted_mirror_rules_stack.last().cloned();
        popped
    }

    pub fn clear_deleted_mirror_rules(&mut self) {
        self.deleted_mirror_rules_stack.clear();
        self.last_deleted_mirror_rule = None;
    }

    #[must_use]
    pub fn has_unsaved_navigation_state(&self) -> (bool, bool) {
        let network_dirty = self.active_module
            == SettingsModuleId::Builtin(BuiltinSettingsModule::Network)
            && self.network_draft.is_dirty;
        let install_pending = self.active_module
            == SettingsModuleId::Builtin(BuiltinSettingsModule::Installation)
            && self.install_artifacts.has_pending_changes();
        (network_dirty, install_pending)
    }

    pub fn navigate_to_guarded(
        &mut self,
        module_id: impl Into<SettingsModuleId>,
        subpage_id: Option<String>,
    ) -> bool {
        let target_module = module_id.into();
        let (has_network_draft, has_install_pending) = self.has_unsaved_navigation_state();
        if target_module != self.active_module && (has_network_draft || has_install_pending) {
            self.pending_navigation_guard = Some(PendingNavigationGuard {
                target_module,
                target_subpage: subpage_id,
                has_network_draft,
                has_install_pending,
            });
            self.active_modal = Some(MODAL_ID_LEAVE_GUARD.to_owned());
            return false;
        }
        self.navigate_to(target_module, subpage_id);
        true
    }

    #[must_use]
    pub fn soft_restart_banner_state(&self, store: &SettingsStore) -> SoftRestartBannerState {
        let count = store.pending_soft_restart_keys().len();
        if count > 0 {
            if self.soft_restart_deferred {
                SoftRestartBannerState::RestartDeferred { count }
            } else {
                SoftRestartBannerState::PendingChanges { count }
            }
        } else if self.soft_restart_applied {
            SoftRestartBannerState::Applied
        } else {
            SoftRestartBannerState::Hidden
        }
    }

    pub fn arm_focus_pulse(&mut self, item_id: impl Into<String>) {
        let route_id = self.current_route_id();
        self.focus_pulse
            .arm(item_id, Some(route_id), &FocusPulseConfig::default());
    }

    pub fn tick_focus_pulse(&mut self, dt_secs: f32) -> bool {
        if !dt_secs.is_finite() || dt_secs < 0.0 {
            return self.focus_pulse.is_active();
        }
        let target_matches_highlight = self
            .focus_pulse
            .target_id()
            .is_some_and(|target| self.highlighted_item_id.as_deref() == Some(target));
        let still_active = self.focus_pulse.tick(dt_secs);
        if !still_active && !self.focus_pulse.is_armed() && target_matches_highlight {
            self.highlighted_item_id = None;
        }
        still_active
    }

    pub fn notify_target_interacted(&mut self, item_id: &str) -> bool {
        let dismissed = self.focus_pulse.on_target_interaction(item_id);
        if dismissed && self.highlighted_item_id.as_deref() == Some(item_id) {
            self.highlighted_item_id = None;
        }
        dismissed
    }

    pub fn clear_focus_pulse(&mut self) {
        self.focus_pulse.clear();
    }

    fn dismiss_pulse_if_route_changed(&mut self, new_route_id: u64) {
        if self.focus_pulse.on_route_changed(new_route_id) {
            self.highlighted_item_id = None;
        }
    }

    pub fn push_subpage(&mut self, subpage_id: impl Into<String>) {
        self.push_subpage_with_focus(subpage_id, None);
    }

    pub fn push_subpage_with_focus(
        &mut self,
        subpage_id: impl Into<String>,
        origin_focus_key: Option<u64>,
    ) {
        let id = subpage_id.into();
        let trimmed = id.trim();
        if trimmed.is_empty() {
            return;
        }
        if self.subpage_stack.last().map(String::as_str) == Some(trimmed) {
            return;
        }
        self.subpage_stack.push(trimmed.to_owned());
        self.subpage_return_focus_stack.push(origin_focus_key);
        self.pending_subpage_return_focus_key = None;
        let new_route = self.current_route_id();
        self.dismiss_pulse_if_route_changed(new_route);
    }

    pub fn pop_subpage(&mut self) -> Option<String> {
        let popped = self.subpage_stack.pop()?;
        let return_focus = self.subpage_return_focus_stack.pop().flatten();
        if return_focus.is_some() {
            self.pending_subpage_return_focus_key = return_focus;
        }
        let new_route = self.current_route_id();
        self.dismiss_pulse_if_route_changed(new_route);
        Some(popped)
    }

    #[must_use]
    pub fn current_subpage(&self) -> Option<&str> {
        self.subpage_stack.last().map(String::as_str)
    }

    pub fn navigate_to_breadcrumb(&mut self, segment_index: usize) -> bool {
        if segment_index >= self.subpage_stack.len() {
            return false;
        }
        let return_focus = self
            .subpage_return_focus_stack
            .get(segment_index)
            .copied()
            .flatten();
        self.subpage_stack.truncate(segment_index);
        self.subpage_return_focus_stack.truncate(segment_index);
        if return_focus.is_some() {
            self.pending_subpage_return_focus_key = return_focus;
        }
        let new_route = self.current_route_id();
        self.dismiss_pulse_if_route_changed(new_route);
        true
    }

    pub fn navigate_to(
        &mut self,
        module_id: impl Into<SettingsModuleId>,
        subpage_id: Option<String>,
    ) {
        let prev_route = self.current_route_id();
        let target_module = module_id.into();
        let target_subpage = subpage_id
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty());

        self.active_module = target_module;
        self.subpage_stack.clear();
        self.subpage_return_focus_stack.clear();
        self.pending_subpage_return_focus_key = None;
        self.nav_drawer_open = false;
        if let Some(subpage) = target_subpage {
            self.subpage_stack.push(subpage);
            self.subpage_return_focus_stack.push(None);
        }
        let new_route = self.current_route_id();
        if new_route != prev_route {
            self.dismiss_pulse_if_route_changed(new_route);
        }
    }

    pub fn clear_search(&mut self) {
        self.search_query.clear();
        self.search_dropdown_open = false;
        self.search_highlighted_index = None;
        self.search_clear_pending = true;
    }

    pub fn navigate_to_hit(&mut self, hit: &SettingsSearchHit) -> SettingsNavigationIntent {
        let intent = match &hit.surface {
            SettingSurface::ExternalPopup { surface_id, .. } => {
                SettingsNavigationIntent::OpenExternalPopup {
                    surface_id: surface_id.clone(),
                    item_id: hit.item_id.clone(),
                }
            }
            SettingSurface::SettingsPage { section_id, .. } => {
                let resolved_section = section_id.clone().or_else(|| hit.section_id.clone());
                self.navigate_to(hit.module_id.clone(), hit.subpage_id.clone());
                if let Some(sec) = &resolved_section {
                    self.expanded_sections.insert(sec.clone());
                    self.pending_expand_section = Some(sec.clone());
                }
                self.highlighted_item_id = Some(hit.item_id.clone());
                self.pending_scroll_target = Some(hit.item_id.clone());
                self.arm_focus_pulse(hit.item_id.clone());
                SettingsNavigationIntent::NavigateSettingsPage {
                    module_id: hit.module_id.clone(),
                    subpage_id: hit.subpage_id.clone(),
                    section_id: resolved_section,
                    item_id: hit.item_id.clone(),
                }
            }
        };
        self.pending_navigation_intent = Some(intent.clone());
        self.clear_search();
        intent
    }

    pub fn tick_page_transition(&mut self, _dt_s: f32) -> bool {
        false
    }

    pub fn tick_page_transition_with_policy(&mut self, _dt_s: f32, _policy: MotionPolicy) -> bool {
        false
    }

    #[must_use]
    pub fn page_transition_transform(&self) -> PageTransitionTransform {
        self.page_transition.current_transform()
    }

    pub fn toggle_section(&mut self, section_id: impl Into<String>) -> bool {
        let id = section_id.into();
        if self.expanded_sections.contains(&id) {
            self.expanded_sections.remove(&id);
            false
        } else {
            self.expanded_sections.insert(id);
            true
        }
    }

    #[must_use]
    pub fn is_section_expanded(&self, section_id: &str) -> bool {
        self.expanded_sections.contains(section_id)
    }

    pub fn try_trigger_install_artifacts_refresh(&mut self, now_ms: u64, debounce_ms: u64) -> bool {
        if !self.install_artifacts.is_available() || self.install_artifacts.phase.is_busy() {
            return false;
        }
        if let Some(last_ms) = self.last_install_artifacts_refresh_ms
            && now_ms.saturating_sub(last_ms) < debounce_ms
        {
            return false;
        }
        self.last_install_artifacts_refresh_ms = Some(now_ms);
        true
    }

    #[must_use]
    pub fn poll_install_artifacts_enter_refresh(
        &mut self,
        registry: &SettingsRegistry,
        now_ms: u64,
    ) -> Option<SettingsEvent> {
        let on_installation = registry
            .module_contains_builtin(&self.active_module, BuiltinSettingsModule::Installation)
            && self.install_artifacts.is_available();
        let entered = on_installation && !self.was_on_installation_module;
        self.was_on_installation_module = on_installation;
        if entered
            && self.try_trigger_install_artifacts_refresh(
                now_ms,
                INSTALL_ARTIFACTS_REFRESH_DEBOUNCE_MS,
            )
        {
            Some(SettingsEvent::InstallArtifactRefresh)
        } else {
            None
        }
    }

    #[must_use]
    pub fn is_builtin_conditional_active(&self, builtin: BuiltinSettingsModule) -> bool {
        match builtin {
            BuiltinSettingsModule::Installation => self.install_artifacts.is_available(),
            BuiltinSettingsModule::Shortcuts => self.shortcuts_runtime.enabled,
            BuiltinSettingsModule::Diagnostics => self.diagnostics_runtime.enabled,
            BuiltinSettingsModule::Mcp => self.mcp_runtime.enabled,
            BuiltinSettingsModule::SystemAndPermissions => self.system_integration_runtime.enabled,
            _ => true,
        }
    }

    #[must_use]
    pub fn is_mcp_ui_control_confirm_open(&self) -> bool {
        self.active_modal.as_deref() == Some("mcp_enable_ui_control")
    }

    #[must_use]
    pub fn is_mcp_remote_exposure_confirm_open(&self) -> bool {
        self.active_modal.as_deref() == Some("mcp_enable_remote_exposure")
    }

    #[must_use]
    pub fn is_shortcuts_conflict_confirm_open(&self) -> bool {
        self.active_modal.as_deref() == Some("shortcuts_conflict_override")
            && self.shortcuts_runtime.pending_conflict.is_some()
    }

    #[must_use]
    pub fn is_shortcuts_reset_confirm_open(&self) -> bool {
        self.active_modal.as_deref() == Some("shortcuts_reset_default")
    }

    #[must_use]
    pub fn is_storage_migration_confirm_open(&self) -> bool {
        self.active_modal.as_deref() == Some("storage_migration_conflict")
            && self.pending_storage_migration.is_some()
    }
}

pub fn reset_builtin_module(
    store: &mut SettingsStore,
    view_state: &mut SettingsViewState,
    module: BuiltinSettingsModule,
) {
    match module {
        BuiltinSettingsModule::Appearance => {
            let _ = store.update_builtin(BuiltinModuleId::Appearance, |b| {
                b.reset_module(BuiltinModuleId::Appearance);
            });
            let _ =
                store.set_namespace(UI_APPEARANCE_EXT_NAMESPACE, &UiAppearanceExtras::default());
            view_state.outline_primary_width_custom_active = false;
            view_state.outline_outset_gap_custom_active = false;
        }
        BuiltinSettingsModule::Background => {
            let _ = store.update_builtin(BuiltinModuleId::Background, |b| {
                b.reset_module(BuiltinModuleId::Background);
            });
            let _ =
                store.set_namespace(UI_BACKGROUND_EXT_NAMESPACE, &UiBackgroundExtras::default());
        }
        BuiltinSettingsModule::Display => {
            let _ = store.update_builtin(BuiltinModuleId::Display, |b| {
                b.reset_module(BuiltinModuleId::Display);
            });
        }
        BuiltinSettingsModule::Language => {
            let _ = store.update_builtin(BuiltinModuleId::Language, |b| {
                b.reset_module(BuiltinModuleId::Language);
            });
        }
        BuiltinSettingsModule::Network => {
            let _ = store.update_builtin(BuiltinModuleId::Network, |b| {
                b.reset_module(BuiltinModuleId::Network);
            });
            view_state.network_draft = NetworkSettingsState::default();
            view_state.network_save_error = None;
        }
        BuiltinSettingsModule::Updates => {
            let _ = store.update_builtin(BuiltinModuleId::Updates, |b| {
                b.reset_module(BuiltinModuleId::Updates);
            });
            view_state.updates_runtime = UpdateSettingsState::default();
        }
        BuiltinSettingsModule::PromptsAndBehavior => {
            let _ = store.update_builtin(BuiltinModuleId::PromptsAndBehavior, |b| {
                b.reset_module(BuiltinModuleId::PromptsAndBehavior);
            });
            let _ = store.set_namespace(UI_PROMPTS_EXT_NAMESPACE, &UiPromptsExtras::default());
            view_state.session_prompt_decisions = PromptDecisionStore::default();
        }
        BuiltinSettingsModule::Workspace => {
            let _ = store.update_builtin(BuiltinModuleId::Workspace, |b| {
                b.reset_module(BuiltinModuleId::Workspace);
            });
        }
        BuiltinSettingsModule::InputAndSearch => {
            let _ = store.update_builtin(BuiltinModuleId::InputAndSearch, |b| {
                b.reset_module(BuiltinModuleId::InputAndSearch);
            });
        }
        BuiltinSettingsModule::Shortcuts => {
            let _ = store.update_builtin(BuiltinModuleId::Shortcuts, |b| {
                b.reset_module(BuiltinModuleId::Shortcuts);
            });
            view_state.shortcuts_runtime.pending_conflict = None;
            view_state.shortcuts_runtime.recording_command_id = None;
            view_state.shortcuts_runtime.recording_buffer.clear();
        }
        BuiltinSettingsModule::Storage => {
            let _ = store.update_builtin(BuiltinModuleId::Storage, |b| {
                b.reset_module(BuiltinModuleId::Storage);
            });
            view_state.pending_storage_migration = None;
            view_state.storage_cache_dir_input.clear();
            view_state.storage_custom_root_input.clear();
        }
        BuiltinSettingsModule::Diagnostics => {
            let _ = store.update_builtin(BuiltinModuleId::Diagnostics, |b| {
                b.reset_module(BuiltinModuleId::Diagnostics);
            });
            view_state.diagnostics_runtime.last_status_message = None;
        }
        BuiltinSettingsModule::Mcp => {
            let _ = store.update_builtin(BuiltinModuleId::Mcp, |b| {
                b.reset_module(BuiltinModuleId::Mcp);
            });
            view_state.mcp_runtime.last_status_message = None;
        }
        BuiltinSettingsModule::SystemAndPermissions => {
            let _ = store.update_builtin(BuiltinModuleId::SystemAndPermissions, |b| {
                b.reset_module(BuiltinModuleId::SystemAndPermissions);
            });
            view_state.system_integration_runtime.last_status_message = None;
        }
        BuiltinSettingsModule::Installation => {
            let _ = store.update_builtin(BuiltinModuleId::Installation, |b| {
                b.reset_module(BuiltinModuleId::Installation);
            });
            view_state.install_artifacts.discard_pending();
        }
    }
}

pub fn reset_all_settings(store: &mut SettingsStore, view_state: &mut SettingsViewState) {
    let _ = store.reset(&ResetLevel::All);
    for m in BuiltinModuleId::ALL {
        let _ = store.update_builtin(m, |b| b.reset_module(m));
    }
    let _ = store.set_namespace(UI_APPEARANCE_EXT_NAMESPACE, &UiAppearanceExtras::default());
    let _ = store.set_namespace(UI_BACKGROUND_EXT_NAMESPACE, &UiBackgroundExtras::default());
    let _ = store.set_namespace(UI_PROMPTS_EXT_NAMESPACE, &UiPromptsExtras::default());
    view_state.network_draft = NetworkSettingsState::default();
    view_state.network_save_error = None;
    view_state.updates_runtime = UpdateSettingsState::default();
    view_state.session_prompt_decisions = PromptDecisionStore::default();
    view_state.outline_primary_width_custom_active = false;
    view_state.outline_outset_gap_custom_active = false;
    view_state.install_artifacts.discard_pending();
}

pub(crate) fn probe_existing_entries(path: &str) -> usize {
    let trimmed = path.trim();
    if trimmed.is_empty() {
        return 0;
    }
    match std::fs::read_dir(trimmed) {
        Ok(entries) => entries.filter_map(Result::ok).take(1024).count(),
        Err(_) => 0,
    }
}

pub fn apply_event(
    store: &mut SettingsStore,
    view_state: &mut SettingsViewState,
    event: &SettingsEvent,
) {
    match event {
        SettingsEvent::ThemeChanged(theme) => {
            store_set_theme_preference(store, *theme);
        }
        SettingsEvent::SurfaceStyleChanged(style) => {
            store_set_surface_style(store, *style);
        }
        SettingsEvent::CornerPresetChanged(preset) => {
            store_set_corner_preset(store, *preset);
        }
        SettingsEvent::CornerRadiusScaleChanged(scale) => {
            store_set_corner_radius_scale(store, *scale);
        }
        SettingsEvent::CornerCustomNChanged(n) => {
            store_set_corner_custom_n(store, *n);
        }
        SettingsEvent::OutlinePrimaryWidthChanged(width) => {
            let mut next = store_outline_focus_settings(store);
            next.primary_width = *width;
            store_set_outline_focus_settings(store, next);
        }
        SettingsEvent::OutlineOutsetGapChanged(gap) => {
            let mut next = store_outline_focus_settings(store);
            next.outset_gap = *gap;
            store_set_outline_focus_settings(store, next);
        }
        SettingsEvent::FocusVisualPolicyChanged(policy) => {
            let mut next = store_outline_focus_settings(store);
            next.focus_visual_policy = *policy;
            store_set_outline_focus_settings(store, next);
        }
        SettingsEvent::AccentModeChanged(mode) => {
            store_set_accent_mode(store, *mode);
        }
        SettingsEvent::BackdropChanged(backdrop) => {
            store_set_backdrop_preference(store, *backdrop);
        }
        SettingsEvent::BackdropStrengthChanged(strength) => {
            store_set_backdrop_strength(store, *strength);
        }
        SettingsEvent::PageBackgroundModeChanged(mode) => {
            store_set_page_background_mode(store, *mode);
        }
        SettingsEvent::ShowAccentOnTitleBarChanged(show) => {
            store_set_title_bar_accent(store, *show);
        }
        SettingsEvent::TabWidthModeChanged(mode) => {
            let mut sizing = store_tab_sizing(store);
            sizing.mode = *mode;
            store_set_tab_sizing(store, sizing);
        }
        SettingsEvent::TabFixedWidthChanged(width) => {
            let mut sizing = store_tab_sizing(store);
            sizing.fixed_width = *width;
            store_set_tab_sizing(store, sizing);
        }
        SettingsEvent::TabSizingChanged(sizing) => {
            store_set_tab_sizing(store, *sizing);
        }
        SettingsEvent::BackgroundChanged(background) => {
            let prev = crate::state::store_background_settings(store);
            store_set_background_settings(store, background);
            if prev.picture_path != background.picture_path {
                view_state.background_picture_path_input.clear();
            }
            if prev.slideshow_folder != background.slideshow_folder {
                view_state.background_slideshow_folder_input.clear();
            }
            if prev.video_path != background.video_path {
                view_state.background_video_path_input.clear();
            }
        }
        SettingsEvent::SlideshowNextRequested => {
            view_state.slideshow_advance_count =
                view_state.slideshow_advance_count.saturating_add(1);
        }
        SettingsEvent::BrowsePictureRequested
        | SettingsEvent::BrowseSlideshowFolderRequested
        | SettingsEvent::BrowseVideoRequested
        | SettingsEvent::UpdateCheckRequested
        | SettingsEvent::UpdateDownloadRequested
        | SettingsEvent::UpdatePauseRequested
        | SettingsEvent::UpdateResumeRequested
        | SettingsEvent::UpdateCancelRequested
        | SettingsEvent::UpdateRestartNowRequested
        | SettingsEvent::UpdateCopyDownloadLinkRequested(_)
        | SettingsEvent::UpdateOpenDownloadLinkRequested(_)
        | SettingsEvent::UpdateBrowseLocalPackageRequested
        | SettingsEvent::UpdateInstallLocalPackageRequested { .. }
        | SettingsEvent::NetworkSaveRequested
        | SettingsEvent::NetworkDiscardDraftRequested
        | SettingsEvent::NetworkDetectSystemProxyRequested
        | SettingsEvent::NetworkTestConnectivityRequested
        | SettingsEvent::NetworkProbeMirrorsRequested
        | SettingsEvent::NetworkProbeSingleMirrorRequested(_)
        | SettingsEvent::NetworkImportProfileRequested
        | SettingsEvent::NetworkExportProfileRequested
        | SettingsEvent::NetworkImportRulesFromUrlRequested(_)
        | SettingsEvent::NetworkRestoreBuiltinMirrorsRequested
        | SettingsEvent::DevToolsOpenRequested
        | SettingsEvent::ThemeEditorOpenRequested
        | SettingsEvent::FloatingThemeExportRequested
        | SettingsEvent::FloatingThemeImportRequested => {}
        SettingsEvent::FloatingThemePresetSelected(preset) => {
            view_state.floating_theme_preset = *preset;
        }
        SettingsEvent::FloatingThemeCommitted(theme_file) => {
            view_state.floating_theme_preset = theme_file
                .overlays
                .tint_preset
                .or(theme_file.intents.tint_preset)
                .unwrap_or_default();
        }
        SettingsEvent::ModuleNavigated {
            module_id,
            subpage_id,
        } => {
            view_state.navigate_to(module_id.clone(), subpage_id.clone());
        }
        SettingsEvent::PromptDecisionChanged {
            prompt_id,
            action_id,
            scope,
        } => {
            if prompt_id.trim().is_empty() || action_id.trim().is_empty() {
                return;
            }
            match scope {
                PromptSuppressionScope::NeverSuppress => {}
                PromptSuppressionScope::SessionOnly => {
                    let _ = view_state.session_prompt_decisions.remember_with_scope(
                        prompt_id.clone(),
                        action_id.clone(),
                        PromptSuppressionScope::SessionOnly,
                    );
                }
                PromptSuppressionScope::Persistent => {
                    view_state.session_prompt_decisions.forget(prompt_id);
                    let _ = store.update_builtin(BuiltinModuleId::PromptsAndBehavior, |b| {
                        if prompt_id == PROMPT_ID_WINDOW_CLOSE {
                            b.prompts_and_behavior.window_close_policy = match action_id.as_str() {
                                PROMPT_ACTION_WINDOW_CLOSE_MINIMIZE_TO_TRAY => {
                                    WindowClosePolicy::MinimizeToTray
                                }
                                PROMPT_ACTION_WINDOW_CLOSE_EXIT => WindowClosePolicy::Exit,
                                _ => WindowClosePolicy::Ask,
                            };
                        }
                        b.prompts_and_behavior
                            .remembered_decisions
                            .insert(prompt_id.clone(), action_id.clone());
                    });
                }
            }
        }
        SettingsEvent::PromptDecisionForgotten(prompt_id) => {
            view_state.session_prompt_decisions.forget(prompt_id);
            let _ = store.update_builtin(BuiltinModuleId::PromptsAndBehavior, |b| {
                b.prompts_and_behavior
                    .remembered_decisions
                    .remove(prompt_id);
                if prompt_id == PROMPT_ID_WINDOW_CLOSE {
                    b.prompts_and_behavior.window_close_policy = WindowClosePolicy::Ask;
                }
            });
        }
        SettingsEvent::PromptDecisionsCleared { prompt_ids } => {
            for prompt_id in prompt_ids {
                view_state.session_prompt_decisions.forget(prompt_id);
            }
            let _ = store.update_builtin(BuiltinModuleId::PromptsAndBehavior, |b| {
                for prompt_id in prompt_ids {
                    b.prompts_and_behavior
                        .remembered_decisions
                        .remove(prompt_id);
                    if prompt_id == PROMPT_ID_WINDOW_CLOSE {
                        b.prompts_and_behavior.window_close_policy = WindowClosePolicy::Ask;
                    }
                }
            });
        }
        SettingsEvent::WindowCloseBehaviorChanged(action) => {
            view_state
                .session_prompt_decisions
                .forget(PROMPT_ID_WINDOW_CLOSE);
            store_set_window_close_policy(store, action.as_deref());
        }
        SettingsEvent::DevToolsPolicyChanged(policy) => {
            store_set_devtools_policy(store, *policy);
        }
        SettingsEvent::UiScaleChanged(scale) => {
            store_set_ui_scale(store, *scale);
        }
        SettingsEvent::FontChanged(font) => {
            store_set_font_settings(store, font);
        }
        SettingsEvent::FramePacingChanged(config) => {
            store_set_frame_pacing_config(store, sanitize_frame_pacing_config(*config));
        }
        SettingsEvent::LocaleChanged(tag) => {
            store_set_locale_tag(store, tag);
        }
        SettingsEvent::DateTimeFormatChanged(date_time) => {
            store_set_date_time_format_settings(store, *date_time);
        }
        SettingsEvent::MotionChanged(motion) => {
            store_set_motion_settings(store, motion);
        }
        SettingsEvent::LoadingFeedbackChanged(loading_feedback) => {
            store_set_loading_feedback(store, loading_feedback.clone());
        }
        SettingsEvent::UpdateSettingsChanged {
            channel,
            auto_check,
            auto_download,
            apply_on_exit,
        } => {
            store_set_update_settings(store, channel, *auto_check, *auto_download, *apply_on_exit);
            view_state.updates_runtime.channel = channel.clone();
            view_state.updates_runtime.auto_check = *auto_check;
            view_state.updates_runtime.auto_download = *auto_download;
            view_state.updates_runtime.apply_on_exit = *apply_on_exit;
        }
        SettingsEvent::UpdateReleaseNotesToggled(expanded) => {
            view_state.updates_runtime.release_notes_expanded = *expanded;
        }
        SettingsEvent::UpdateManualDownloadToggled(expanded) => {
            view_state.updates_runtime.manual_download_expanded = Some(*expanded);
        }
        SettingsEvent::UpdateLocalPackageToggled(expanded) => {
            view_state.updates_runtime.local_package_expanded = *expanded;
        }
        SettingsEvent::UpdateLocalPackagePathChanged(path) => {
            view_state.updates_runtime.local_package_path = path.clone();
        }
        SettingsEvent::UpdateLocalPackageSha256Changed(sha256) => {
            view_state.updates_runtime.local_package_sha256 = sha256.clone();
        }
        SettingsEvent::NetworkProfileModeChanged(mode) => {
            view_state.network_draft.profile_mode = *mode;
            view_state.network_draft.is_dirty = true;
        }
        SettingsEvent::NetworkSettingsDraftChanged(draft) => {
            view_state.network_draft = draft.clone();
            view_state.network_draft.proxy.timeout_secs =
                view_state.network_draft.proxy.clamped_timeout_secs();
            view_state.network_draft.is_dirty = true;
        }
        SettingsEvent::MirrorRuleReordered { from, to } => {
            view_state.network_draft.reorder_mirror_rule(*from, *to);
            view_state.network_draft.is_dirty = true;
        }
        SettingsEvent::MirrorRulesSortedByLatency => {
            view_state.network_draft.sort_mirrors_by_latency();
            view_state.network_draft.is_dirty = true;
        }
        SettingsEvent::InstallArtifactRefresh => {
            if view_state.install_artifacts.is_available() {
                view_state.install_artifacts.phase = InstallArtifactsPhase::Refreshing;
                view_state.install_artifacts.last_message = None;
            }
        }
        SettingsEvent::InstallArtifactSetEnabled { id, enabled } => {
            if view_state.install_artifacts.is_read_only() {
                return;
            }
            let Some(artifact) = view_state.install_artifacts.find_artifact(id) else {
                return;
            };
            if !artifact.is_toggleable() {
                return;
            }
            if view_state.install_artifacts.uses_staged_batch_mode() {
                view_state.install_artifacts.stage_toggle(id, *enabled);
                if matches!(
                    view_state.install_artifacts.phase,
                    InstallArtifactsPhase::ElevationCancelled
                ) {
                    view_state.install_artifacts.phase = InstallArtifactsPhase::Ready;
                }
            } else {
                view_state.install_artifacts.artifact_errors.remove(id);
                view_state
                    .install_artifacts
                    .busy_artifact_ids
                    .insert(id.clone());
                view_state.install_artifacts.phase = InstallArtifactsPhase::Applying;
                view_state.install_artifacts.last_message = None;
            }
        }
        SettingsEvent::InstallArtifactRepair { id } => {
            if view_state.install_artifacts.is_read_only() {
                return;
            }
            let Some(artifact) = view_state.install_artifacts.find_artifact(id) else {
                return;
            };
            if !artifact.can_repair() {
                return;
            }
            if view_state.install_artifacts.uses_staged_batch_mode() {
                view_state.install_artifacts.stage_repair(id);
                if matches!(
                    view_state.install_artifacts.phase,
                    InstallArtifactsPhase::ElevationCancelled
                ) {
                    view_state.install_artifacts.phase = InstallArtifactsPhase::Ready;
                }
            } else {
                view_state.install_artifacts.artifact_errors.remove(id);
                view_state
                    .install_artifacts
                    .busy_artifact_ids
                    .insert(id.clone());
                view_state.install_artifacts.phase = InstallArtifactsPhase::Applying;
                view_state.install_artifacts.last_message = None;
            }
        }
        SettingsEvent::InstallArtifactApplyBatch { operations } => {
            if view_state.install_artifacts.is_read_only() || operations.is_empty() {
                return;
            }
            view_state.install_artifacts.phase = InstallArtifactsPhase::Applying;
            view_state.install_artifacts.last_message = None;
        }
        SettingsEvent::InstallArtifactDiscardPending => {
            view_state.install_artifacts.discard_pending();
        }
        SettingsEvent::ResetRequested(None) => {
            reset_all_settings(store, view_state);
        }
        SettingsEvent::ResetRequested(Some(module)) => {
            reset_builtin_module(store, view_state, *module);
        }
        SettingsEvent::DeclarativeValueChanged { key, value } => {
            if let Ok(patch) = store.set_value(key, value.clone()) {
                if patch.requires_soft_restart {
                    view_state.soft_restart_deferred = false;
                    view_state.soft_restart_applied = false;
                    view_state.soft_restart_applied_summary = None;
                } else if !store.requires_soft_restart() {
                    view_state.soft_restart_deferred = false;
                }
            }
        }
        SettingsEvent::DeclarativeItemResetRequested(key) => {
            let _ = store.reset(&ResetLevel::Item { key: key.clone() });
            if !store.requires_soft_restart() {
                view_state.soft_restart_deferred = false;
                view_state.soft_restart_details_expanded = false;
            }
        }
        SettingsEvent::DeclarativeActionTriggered { .. }
        | SettingsEvent::ExportSettingsRequested
        | SettingsEvent::ImportSettingsRequested
        | SettingsEvent::SoftRestartRequested => {}
        SettingsEvent::NavigationIntent(intent) => {
            view_state.pending_navigation_intent = Some(intent.clone());
            if let SettingsNavigationIntent::NavigateSettingsPage {
                module_id,
                subpage_id,
                section_id,
                item_id,
            } = intent
            {
                view_state.navigate_to(module_id.clone(), subpage_id.clone());
                if let Some(sec) = section_id {
                    view_state.expanded_sections.insert(sec.clone());
                    view_state.pending_expand_section = Some(sec.clone());
                }
                view_state.highlighted_item_id = Some(item_id.clone());
                view_state.pending_scroll_target = Some(item_id.clone());
                view_state.arm_focus_pulse(item_id.clone());
            }
        }
        SettingsEvent::ResetDomainRequested(domain) => {
            view_state.open_reset_domain_confirm(domain.clone());
        }
        SettingsEvent::ResetAllRequested => {
            view_state.open_reset_all_confirm();
        }
        SettingsEvent::ResetDomainConfirmed(domain) => {
            let _ = store.reset(&ResetLevel::Domain {
                domain: domain.clone(),
            });
            if let Some(builtin) = BuiltinSettingsModule::ALL
                .into_iter()
                .find(|m| m.id() == domain)
            {
                reset_builtin_module(store, view_state, builtin);
            }
            view_state.close_modal();
        }
        SettingsEvent::ResetAllConfirmed => {
            reset_all_settings(store, view_state);
            view_state.close_modal();
        }
        SettingsEvent::SoftRestartDeferred => {
            if store.requires_soft_restart() {
                view_state.soft_restart_deferred = true;
            }
        }
        SettingsEvent::SoftRestartRevertRequested => {
            let _ = store.revert_pending_soft_restart();
            view_state.soft_restart_deferred = false;
            view_state.soft_restart_applied = false;
            view_state.soft_restart_applied_summary = None;
            view_state.soft_restart_details_expanded = false;
        }
        SettingsEvent::SoftRestartApplied => {
            if store.requires_soft_restart() {
                store.clear_pending_soft_restart();
                view_state.soft_restart_deferred = false;
                view_state.soft_restart_applied = true;
                view_state.soft_restart_details_expanded = false;
            } else {
                view_state.soft_restart_applied = false;
                view_state.soft_restart_applied_summary = None;
            }
        }
        SettingsEvent::SoftRestartDetailsToggled => {
            view_state.soft_restart_details_expanded = !view_state.soft_restart_details_expanded;
        }
        SettingsEvent::BackgroundSolidPickerToggled => {
            view_state.bg_solid_picker_open = !view_state.bg_solid_picker_open;
        }
        SettingsEvent::BackgroundLiveMotionPickerToggled => {
            view_state.bg_lm_picker_open = !view_state.bg_lm_picker_open;
        }
        SettingsEvent::UnknownFieldsAcknowledged => {
            store.unknown_fields_mut().acknowledge_warning();
            view_state.unknown_fields_acknowledged = true;
        }
        SettingsEvent::ModalClosed => {
            view_state.active_modal = None;
            view_state.shortcuts_runtime.pending_conflict = None;
            view_state.pending_storage_migration = None;
            view_state.reset_runtime.pending_confirmation = None;
            view_state.pending_prompt_clear_ids.clear();
            view_state.pending_navigation_guard = None;
            view_state.shortcuts_import_error = None;
        }
        SettingsEvent::WorkspaceChanged(section) => {
            let mut sanitized = section.clone();
            sanitized.max_recent_tabs = sanitized.max_recent_tabs.clamp(5, 200);
            sanitized.tab_min_width = sanitized.tab_min_width.clamp(60, 400);
            sanitized.tab_max_width = sanitized
                .tab_max_width
                .clamp(sanitized.tab_min_width.max(120), 600);
            sanitized.vertical_tabs_width = sanitized.vertical_tabs_width.clamp(160, 480);
            let _ = store.update_builtin(BuiltinModuleId::Workspace, |b| {
                b.workspace = sanitized;
            });
        }
        SettingsEvent::InputAndSearchChanged(section) => {
            let mut sanitized = section.clone();
            sanitized.wheel_scroll_multiplier = if sanitized.wheel_scroll_multiplier.is_finite() {
                sanitized.wheel_scroll_multiplier.clamp(0.25, 5.0)
            } else {
                1.0
            };
            sanitized.mouse_drag_threshold_px = sanitized.mouse_drag_threshold_px.clamp(1, 32);
            sanitized.drag_guard = sanitized.drag_guard.sanitized();
            sanitized.single_click_cooldown_ms = sanitized.single_click_cooldown_ms.min(1000);
            let cooldown = sanitized.single_click_cooldown_ms;
            let _ = store.update_builtin(BuiltinModuleId::InputAndSearch, |b| {
                b.input_and_search = sanitized;
                b.prompts_and_behavior.single_click_cooldown_ms = cooldown;
            });
        }
        SettingsEvent::StorageChanged(section) => {
            let mut sanitized = section.clone();
            sanitized.max_cache_mb = sanitized.max_cache_mb.clamp(64, 1_048_576);
            let _ = store.update_builtin(BuiltinModuleId::Storage, |b| {
                b.storage.cache_dir = sanitized.cache_dir;
                b.storage.max_cache_mb = sanitized.max_cache_mb;
                b.storage.auto_clean_missing_assets = sanitized.auto_clean_missing_assets;
            });
        }
        SettingsEvent::StorageDataRootSwitchRequested {
            mode,
            custom_path,
            existing_entries,
        } => {
            let resolved_entries = if *mode == DataRootMode::Custom && *existing_entries == 0 {
                u32::try_from(probe_existing_entries(custom_path)).unwrap_or(u32::MAX)
            } else {
                *existing_entries
            };
            view_state.pending_storage_migration = Some(StorageMigrationConflict {
                target_mode: *mode,
                target_path: custom_path.clone(),
                existing_entries: resolved_entries,
            });
            view_state.active_modal = Some("storage_migration_conflict".to_owned());
        }
        SettingsEvent::StorageMigrationConfirmed(strategy) => {
            if let Some(conflict) = view_state.pending_storage_migration.take() {
                if let Ok(mode_val) = serde_json::to_value(conflict.target_mode) {
                    let _ = store.set_value("storage.data_root_mode", mode_val);
                }
                let _ = store.update_builtin(BuiltinModuleId::Storage, |b| {
                    b.storage.data_root_mode = conflict.target_mode;
                    if conflict.target_mode == DataRootMode::Custom {
                        b.storage.custom_data_root = conflict.target_path.clone();
                    }
                });
                view_state.soft_restart_deferred = false;
                view_state.soft_restart_applied = false;
                view_state.soft_restart_applied_summary = None;
                view_state.selected_storage_migration_strategy = *strategy;
                view_state.last_storage_migration_strategy = Some(*strategy);
            }
            view_state.active_modal = None;
        }
        SettingsEvent::ShortcutsPresetSelected(preset) => {
            let preset_owned = preset.clone();
            let _ = store.update_builtin(BuiltinModuleId::Shortcuts, |b| {
                b.shortcuts.active_preset = preset_owned;
            });
            let custom_map = store.builtin().shortcuts.custom_bindings.clone();
            let suppressed_map = store
                .builtin()
                .shortcuts
                .suppressed_default_bindings
                .clone();
            for entry in &mut view_state.shortcuts_runtime.entries {
                let mut effective: Vec<String> = entry
                    .default_bindings
                    .iter()
                    .filter(|binding| {
                        !suppressed_map.get(&entry.command_id).is_some_and(|list| {
                            list.iter().any(|s| s.eq_ignore_ascii_case(binding))
                        })
                    })
                    .cloned()
                    .collect();
                if let Some(custom) = custom_map.get(&entry.command_id) {
                    for binding in custom {
                        if !effective.iter().any(|e| e.eq_ignore_ascii_case(binding)) {
                            effective.push(binding.clone());
                        }
                    }
                }
                entry.effective_bindings = effective;
                entry.overridden = custom_map
                    .get(&entry.command_id)
                    .is_some_and(|list| !list.is_empty())
                    || suppressed_map
                        .get(&entry.command_id)
                        .is_some_and(|list| !list.is_empty());
            }
            view_state.shortcuts_runtime.last_status_message = None;
        }
        SettingsEvent::ShortcutsScopeFilterChanged(scope) => {
            view_state.shortcuts_runtime.scope_filter = scope.clone();
        }
        SettingsEvent::ShortcutsConflictsOnlyToggled(conflicts_only) => {
            view_state.shortcuts_runtime.conflicts_only = *conflicts_only;
        }
        SettingsEvent::ShortcutsSearchQueryChanged(query) => {
            view_state.shortcuts_runtime.search_query = query.clone();
            view_state.shortcuts_search_input = query.clone();
        }
        SettingsEvent::ShortcutsRecordStarted(command_id) => {
            view_state.shortcuts_runtime.recording_command_id = Some(command_id.clone());
            view_state.shortcuts_runtime.recording_buffer.clear();
        }
        SettingsEvent::ShortcutsRecordCancelled => {
            view_state.shortcuts_runtime.recording_command_id = None;
            view_state.shortcuts_runtime.recording_buffer.clear();
        }
        SettingsEvent::ShortcutsBindingSubmitted { command_id, chord } => {
            let trimmed = chord.trim().to_owned();
            if trimmed.is_empty() {
                view_state.shortcuts_runtime.recording_command_id = None;
                return;
            }
            let target_scope = view_state
                .shortcuts_runtime
                .entries
                .iter()
                .find(|e| e.command_id == *command_id)
                .map(|e| e.scope.clone())
                .unwrap_or_else(|| "Global".to_owned());
            let conflicting: Vec<String> = view_state
                .shortcuts_runtime
                .entries
                .iter()
                .filter(|e| {
                    e.command_id != *command_id
                        && (e.scope == target_scope
                            || e.scope == "Global"
                            || target_scope == "Global")
                        && e.effective_bindings
                            .iter()
                            .any(|b| b.eq_ignore_ascii_case(&trimmed))
                })
                .map(|e| e.command_id.clone())
                .collect();
            if !conflicting.is_empty() && store.builtin().shortcuts.confirm_conflict_override {
                view_state.shortcuts_runtime.pending_conflict = Some(PendingShortcutConflict {
                    command_id: command_id.clone(),
                    chord: trimmed,
                    conflicting_commands: conflicting,
                });
                view_state.active_modal = Some("shortcuts_conflict_override".to_owned());
            } else {
                let cmd = command_id.clone();
                let chord_val = trimmed.clone();
                let _ = store.update_builtin(BuiltinModuleId::Shortcuts, |b| {
                    let list = b.shortcuts.custom_bindings.entry(cmd).or_default();
                    if !list
                        .iter()
                        .any(|existing| existing.eq_ignore_ascii_case(&chord_val))
                    {
                        list.push(chord_val);
                    }
                });
                if let Some(entry) = view_state
                    .shortcuts_runtime
                    .entries
                    .iter_mut()
                    .find(|e| e.command_id == *command_id)
                {
                    if !entry
                        .effective_bindings
                        .iter()
                        .any(|b| b.eq_ignore_ascii_case(&trimmed))
                    {
                        entry.effective_bindings.push(trimmed);
                    }
                    entry.overridden = true;
                }
                view_state.shortcuts_runtime.recording_command_id = None;
                view_state.shortcuts_runtime.recording_buffer.clear();
            }
        }
        SettingsEvent::ShortcutsConflictOverrideConfirmed => {
            if let Some(conflict) = view_state.shortcuts_runtime.pending_conflict.take() {
                let chord_val = conflict.chord.clone();
                let cmd = conflict.command_id.clone();
                let others = conflict.conflicting_commands.clone();
                let others_with_default: Vec<String> = view_state
                    .shortcuts_runtime
                    .entries
                    .iter()
                    .filter(|entry| {
                        others.contains(&entry.command_id)
                            && entry
                                .default_bindings
                                .iter()
                                .any(|b| b.eq_ignore_ascii_case(&chord_val))
                    })
                    .map(|entry| entry.command_id.clone())
                    .collect();
                let _ = store.update_builtin(BuiltinModuleId::Shortcuts, |b| {
                    for other in &others {
                        if let Some(list) = b.shortcuts.custom_bindings.get_mut(other) {
                            list.retain(|existing| !existing.eq_ignore_ascii_case(&chord_val));
                        }
                    }
                    for other in &others_with_default {
                        let suppressed = b
                            .shortcuts
                            .suppressed_default_bindings
                            .entry(other.clone())
                            .or_default();
                        if !suppressed
                            .iter()
                            .any(|existing| existing.eq_ignore_ascii_case(&chord_val))
                        {
                            suppressed.push(chord_val.clone());
                        }
                    }
                    let list = b.shortcuts.custom_bindings.entry(cmd).or_default();
                    if !list
                        .iter()
                        .any(|existing| existing.eq_ignore_ascii_case(&chord_val))
                    {
                        list.push(chord_val);
                    }
                });
                for entry in &mut view_state.shortcuts_runtime.entries {
                    if others.contains(&entry.command_id) {
                        entry
                            .effective_bindings
                            .retain(|b| !b.eq_ignore_ascii_case(&conflict.chord));
                        entry.conflict_with.retain(|c| c != &conflict.command_id);
                    } else if entry.command_id == conflict.command_id {
                        if !entry
                            .effective_bindings
                            .iter()
                            .any(|b| b.eq_ignore_ascii_case(&conflict.chord))
                        {
                            entry.effective_bindings.push(conflict.chord.clone());
                        }
                        entry.overridden = true;
                        entry.conflict_with.clear();
                    }
                }
                view_state.shortcuts_runtime.recording_command_id = None;
                view_state.shortcuts_runtime.recording_buffer.clear();
                view_state.shortcuts_runtime.last_status_message = None;
            }
            view_state.active_modal = None;
        }
        SettingsEvent::ShortcutsResetDefaultRequested => {
            view_state.active_modal = Some("shortcuts_reset_default".to_owned());
        }
        SettingsEvent::ShortcutsResetDefaultConfirmed => {
            let _ = store.update_builtin(BuiltinModuleId::Shortcuts, |b| {
                b.shortcuts.active_preset = "default".to_owned();
                b.shortcuts.custom_bindings.clear();
                b.shortcuts.suppressed_default_bindings.clear();
            });
            for entry in &mut view_state.shortcuts_runtime.entries {
                entry.effective_bindings = entry.default_bindings.clone();
                entry.overridden = false;
                entry.conflict_with.clear();
            }
            view_state.shortcuts_runtime.pending_conflict = None;
            view_state.shortcuts_runtime.recording_command_id = None;
            view_state.shortcuts_runtime.last_status_message = None;
            view_state.active_modal = None;
        }
        SettingsEvent::ShortcutsImportJsonRequested(json) => {
            const MAX_SHORTCUTS_IMPORT_JSON_BYTES: usize = 256 * 1024;
            if json.len() > MAX_SHORTCUTS_IMPORT_JSON_BYTES {
                view_state.shortcuts_import_error = Some(format!(
                    "Shortcuts JSON exceeds maximum size of {MAX_SHORTCUTS_IMPORT_JSON_BYTES} bytes"
                ));
            } else if let Err(err) = serde_json::from_str::<Value>(json) {
                view_state.shortcuts_import_error = Some(err.to_string());
            } else {
                view_state.shortcuts_import_error = None;
            }
        }
        SettingsEvent::ShortcutsExportMarkdownRequested
        | SettingsEvent::DiagnosticsOpenLogDirRequested
        | SettingsEvent::DiagnosticsOpenDevToolsRequested
        | SettingsEvent::DiagnosticsExportBundleRequested
        | SettingsEvent::McpRotateTokenRequested
        | SettingsEvent::SystemReopenWelcomeRequested => {}
        SettingsEvent::DiagnosticsChanged(section) => {
            let next = section.clone();
            let _ = store.update_builtin(BuiltinModuleId::Diagnostics, |b| {
                b.diagnostics = next;
            });
        }
        SettingsEvent::McpChanged(section) => {
            let mut next = section.clone();
            if !store.builtin().mcp.ui_control_enabled {
                next.ui_control_enabled = false;
            }
            if !store.builtin().mcp.admin_enabled {
                next.admin_enabled = false;
            }
            if store.builtin().mcp.transport != McpTransportMode::CrossDeviceHttp
                && next.transport == McpTransportMode::CrossDeviceHttp
            {
                next.transport = store.builtin().mcp.transport;
            }
            let _ = store.update_builtin(BuiltinModuleId::Mcp, |b| {
                b.mcp = next;
            });
        }
        SettingsEvent::McpEnableUiControlRequested => {
            view_state.active_modal = Some("mcp_enable_ui_control".to_owned());
        }
        SettingsEvent::McpEnableUiControlConfirmed => {
            let _ = store.update_builtin(BuiltinModuleId::Mcp, |b| {
                b.mcp.ui_control_enabled = true;
            });
            view_state.mcp_runtime.last_status_message =
                Some("UI control capability enabled".to_owned());
            view_state.active_modal = None;
        }
        SettingsEvent::McpEnableRemoteExposureRequested => {
            view_state.active_modal = Some("mcp_enable_remote_exposure".to_owned());
        }
        SettingsEvent::McpEnableRemoteExposureConfirmed => {
            let _ = store.update_builtin(BuiltinModuleId::Mcp, |b| {
                b.mcp.transport = McpTransportMode::CrossDeviceHttp;
                b.mcp.require_token_on_loopback = true;
            });
            view_state.mcp_runtime.last_status_message =
                Some("Cross-device HTTP transport enabled".to_owned());
            view_state.active_modal = None;
        }
        SettingsEvent::SystemAndPermissionsChanged(section) => {
            let next = section.clone();
            let _ = store.update_builtin(BuiltinModuleId::SystemAndPermissions, |b| {
                b.system_and_permissions = next;
            });
        }
        SettingsEvent::SystemPermissionToggled {
            permission_id,
            granted,
        } => {
            let pid = permission_id.clone();
            let g = *granted;
            let _ = store.update_builtin(BuiltinModuleId::SystemAndPermissions, |b| {
                b.system_and_permissions.granted_permissions.insert(pid, g);
            });
            if let Some(perm) = view_state
                .system_integration_runtime
                .permissions
                .iter_mut()
                .find(|p| p.id == *permission_id)
            {
                perm.granted = *granted;
            }
        }
        SettingsEvent::ResetTargetSelectionToggled {
            target_id,
            selected,
        } => {
            if *selected {
                view_state
                    .reset_runtime
                    .selected_target_ids
                    .insert(target_id.clone());
            } else {
                view_state
                    .reset_runtime
                    .selected_target_ids
                    .remove(target_id);
            }
        }
        SettingsEvent::ResetPresetRequested(preset) => {
            let plan = view_state.reset_runtime.plan_preset(*preset);
            if plan.is_empty() {
                view_state.reset_runtime.last_status_notice =
                    Some(crate::reset::ResetStatusNotice::NoPresetTargets);
                view_state.reset_runtime.last_status_message = None;
            } else if ResetRuntimeState::plan_requires_confirmation(&plan) {
                let ids: Vec<String> = plan.targets.iter().map(|t| t.id.clone()).collect();
                view_state.open_reset_targets_confirm(
                    ids,
                    plan.requires_irreversible_ack,
                    Some(preset.as_str().to_owned()),
                );
            } else {
                let (report, pending_plan) = execute_safe_reset_plan(&plan, store);
                view_state.reset_runtime.last_status_notice = None;
                view_state.reset_runtime.last_status_message = None;
                view_state.reset_runtime.last_report = Some(report);
                view_state.reset_runtime.last_pending_plan = pending_plan;
            }
        }
        SettingsEvent::ResetTargetsRequested(target_ids) => {
            let plan = view_state.reset_runtime.registry.plan_targets(target_ids);
            if plan.is_empty() {
                view_state.reset_runtime.last_status_notice =
                    Some(crate::reset::ResetStatusNotice::NoTargetsSelected);
                view_state.reset_runtime.last_status_message = None;
            } else if ResetRuntimeState::plan_requires_confirmation(&plan) {
                let ids: Vec<String> = plan.targets.iter().map(|t| t.id.clone()).collect();
                view_state.open_reset_targets_confirm(
                    ids,
                    plan.requires_irreversible_ack,
                    Some("custom".to_owned()),
                );
            } else {
                let (report, pending_plan) = execute_safe_reset_plan(&plan, store);
                view_state.reset_runtime.last_status_notice = None;
                view_state.reset_runtime.last_status_message = None;
                view_state.reset_runtime.last_report = Some(report);
                view_state.reset_runtime.last_pending_plan = pending_plan;
            }
        }
        SettingsEvent::ResetIrreversibleAckToggled(acked) => {
            if let Some(pending) = view_state.reset_runtime.pending_confirmation.as_mut() {
                pending.irreversible_acked = *acked;
            }
        }
        SettingsEvent::ResetTargetsConfirmed(_target_ids) => {
            if let Some(pending) = view_state.reset_runtime.pending_confirmation.as_ref()
                && pending.requires_irreversible_ack
                && !pending.irreversible_acked
            {
                return;
            }
            view_state.close_modal();
        }
        SettingsEvent::ResetTargetsExecuted {
            report,
            pending_plan,
        } => {
            view_state.reset_runtime.last_status_notice = None;
            view_state.reset_runtime.last_status_message = None;
            view_state.reset_runtime.last_report = Some(report.clone());
            view_state.reset_runtime.last_pending_plan = pending_plan.clone();
            if view_state.is_reset_targets_confirm_open() {
                view_state.close_modal();
            }
        }
        SettingsEvent::RecentAccentColorRemoved { index } => {
            let previous = store.builtin().appearance.recent_accent_colors.clone();
            if store_remove_recent_accent_color(store, *index).is_some() {
                view_state.last_deleted_recent_accent_colors = Some(previous);
            }
        }
        SettingsEvent::RecentAccentColorsCleared => {
            let previous = store_clear_recent_accent_colors(store);
            if !previous.is_empty() {
                view_state.last_deleted_recent_accent_colors = Some(previous);
            }
        }
        SettingsEvent::RecentAccentColorsRestored(colors) => {
            store_restore_recent_accent_colors(store, colors);
            view_state.last_deleted_recent_accent_colors = None;
        }
        SettingsEvent::RecentPictureRemoved { index } => {
            let previous = crate::state::store_background_settings(store).recent_pictures;
            if store_remove_recent_picture(store, *index).is_some() {
                view_state.last_deleted_recent_pictures = Some(previous);
            }
        }
        SettingsEvent::RecentPicturesCleared => {
            let previous = store_clear_recent_pictures(store);
            if !previous.is_empty() {
                view_state.last_deleted_recent_pictures = Some(previous);
            }
        }
        SettingsEvent::RecentPicturesRestored(pictures) => {
            store_restore_recent_pictures(store, pictures);
            view_state.last_deleted_recent_pictures = None;
        }
        SettingsEvent::ShortcutsBindingRemoved { command_id, chord } => {
            let cmd = command_id.clone();
            let chord_val = chord.trim().to_owned();
            if !chord_val.is_empty() {
                let is_default = view_state
                    .shortcuts_runtime
                    .entries
                    .iter()
                    .find(|e| e.command_id == cmd)
                    .is_some_and(|e| {
                        e.default_bindings
                            .iter()
                            .any(|b| b.eq_ignore_ascii_case(&chord_val))
                    });
                let _ = store.update_builtin(BuiltinModuleId::Shortcuts, |b| {
                    if let Some(list) = b.shortcuts.custom_bindings.get_mut(&cmd) {
                        list.retain(|existing| !existing.eq_ignore_ascii_case(&chord_val));
                        if list.is_empty() {
                            b.shortcuts.custom_bindings.remove(&cmd);
                        }
                    }
                    if is_default {
                        let suppressed = b
                            .shortcuts
                            .suppressed_default_bindings
                            .entry(cmd.clone())
                            .or_default();
                        if !suppressed
                            .iter()
                            .any(|existing| existing.eq_ignore_ascii_case(&chord_val))
                        {
                            suppressed.push(chord_val.clone());
                        }
                    }
                });
                if let Some(entry) = view_state
                    .shortcuts_runtime
                    .entries
                    .iter_mut()
                    .find(|e| e.command_id == *command_id)
                {
                    entry
                        .effective_bindings
                        .retain(|b| !b.eq_ignore_ascii_case(&chord_val));
                    entry.overridden = true;
                }
            }
        }
        SettingsEvent::ShortcutsCommandResetDefault(command_id) => {
            let cmd = command_id.clone();
            let _ = store.update_builtin(BuiltinModuleId::Shortcuts, |b| {
                b.shortcuts.custom_bindings.remove(&cmd);
                b.shortcuts.suppressed_default_bindings.remove(&cmd);
            });
            if let Some(entry) = view_state
                .shortcuts_runtime
                .entries
                .iter_mut()
                .find(|e| e.command_id == *command_id)
            {
                entry.effective_bindings = entry.default_bindings.clone();
                entry.overridden = false;
                entry.conflict_with.clear();
            }
        }
        SettingsEvent::ShortcutsImportModalOpened => {
            view_state.open_shortcuts_import_modal();
        }
        SettingsEvent::ShortcutsImportJsonDraftChanged(text) => {
            view_state.shortcuts_import_json_input = text.clone();
            view_state.shortcuts_import_error = None;
        }
        SettingsEvent::UnknownFieldsDismissed => {
            view_state.unknown_fields_acknowledged = true;
            view_state.active_modal = None;
        }
        SettingsEvent::PromptClearAllRequested { prompt_ids } => {
            view_state.open_prompt_clear_all_confirm(prompt_ids.clone());
        }
        SettingsEvent::PromptClearAllConfirmed => {
            let ids = std::mem::take(&mut view_state.pending_prompt_clear_ids);
            let mut snapshot = Vec::new();
            for prompt_id in &ids {
                if let Some(action) = view_state.session_prompt_decisions.forget(prompt_id) {
                    snapshot.push((
                        prompt_id.clone(),
                        action,
                        PromptSuppressionScope::SessionOnly,
                    ));
                }
            }
            let _ = store.update_builtin(BuiltinModuleId::PromptsAndBehavior, |b| {
                for prompt_id in &ids {
                    if let Some(action) = b
                        .prompts_and_behavior
                        .remembered_decisions
                        .remove(prompt_id)
                    {
                        snapshot.push((
                            prompt_id.clone(),
                            action,
                            PromptSuppressionScope::Persistent,
                        ));
                    }
                    if prompt_id == PROMPT_ID_WINDOW_CLOSE {
                        b.prompts_and_behavior.window_close_policy = WindowClosePolicy::Ask;
                    }
                }
            });
            view_state.last_cleared_prompt_decisions = snapshot;
            view_state.active_modal = None;
        }
        SettingsEvent::PromptClearAllUndoRequested => {
            let snapshot = std::mem::take(&mut view_state.last_cleared_prompt_decisions);
            for (prompt_id, action_id, scope) in snapshot {
                if scope == PromptSuppressionScope::SessionOnly {
                    let _ = view_state
                        .session_prompt_decisions
                        .remember_with_scope(prompt_id, action_id, scope);
                } else {
                    let _ = store.update_builtin(BuiltinModuleId::PromptsAndBehavior, |b| {
                        if prompt_id == PROMPT_ID_WINDOW_CLOSE {
                            b.prompts_and_behavior.window_close_policy = match action_id.as_str() {
                                PROMPT_ACTION_WINDOW_CLOSE_MINIMIZE_TO_TRAY => {
                                    WindowClosePolicy::MinimizeToTray
                                }
                                PROMPT_ACTION_WINDOW_CLOSE_EXIT => WindowClosePolicy::Exit,
                                _ => WindowClosePolicy::Ask,
                            };
                        }
                        b.prompts_and_behavior
                            .remembered_decisions
                            .insert(prompt_id, action_id);
                    });
                }
            }
        }
        SettingsEvent::McpEnableAdminRequested => {
            view_state.open_mcp_admin_confirm();
        }
        SettingsEvent::McpEnableAdminConfirmed => {
            let _ = store.update_builtin(BuiltinModuleId::Mcp, |b| {
                b.mcp.admin_enabled = true;
            });
            view_state.active_modal = None;
        }
        SettingsEvent::UpdateCancelConfirmRequested => {
            view_state.open_update_cancel_confirm();
        }
        SettingsEvent::UpdateCancelConfirmed => {
            view_state.active_modal = None;
        }
        SettingsEvent::NavigationGuardStay => {
            view_state.pending_navigation_guard = None;
            view_state.active_modal = None;
        }
        SettingsEvent::NavigationGuardDiscardAndLeave => {
            if let Some(guard) = view_state.pending_navigation_guard.take() {
                if guard.has_network_draft {
                    view_state.network_draft.is_dirty = false;
                    view_state.network_save_error = None;
                    view_state.clear_deleted_mirror_rules();
                    view_state.mirror_hosts_inputs.clear();
                }
                if guard.has_install_pending {
                    view_state.install_artifacts.discard_pending();
                }
                view_state.active_modal = None;
                view_state.navigate_to(guard.target_module, guard.target_subpage);
            } else {
                view_state.active_modal = None;
            }
        }
        SettingsEvent::NavigationGuardSaveAndLeave => {
            if let Some(guard) = view_state.pending_navigation_guard.take() {
                if guard.has_network_draft {
                    crate::state::store_sync_network_section(store, &view_state.network_draft);
                    view_state.network_draft.is_dirty = false;
                    view_state.network_save_error = None;
                    view_state.clear_deleted_mirror_rules();
                    view_state.mirror_hosts_inputs.clear();
                }
                if guard.has_install_pending && !view_state.install_artifacts.is_read_only() {
                    let operations = view_state.install_artifacts.pending_operations_vec();
                    if !operations.is_empty() {
                        view_state.install_artifacts.phase = InstallArtifactsPhase::Applying;
                        view_state.install_artifacts.last_message = None;
                        view_state.install_artifacts.discard_pending();
                    }
                }
                view_state.active_modal = None;
                view_state.navigate_to(guard.target_module, guard.target_subpage);
            } else {
                view_state.active_modal = None;
            }
        }
        SettingsEvent::StorageMigrationStrategySelected(strategy) => {
            view_state.selected_storage_migration_strategy = *strategy;
        }
    }
}

fn execute_safe_reset_plan(
    plan: &unbound_settings_core::maintenance::ResetTargetPlan,
    store: &mut SettingsStore,
) -> (ResetExecutionReport, Option<PendingResetPlan>) {
    use unbound_settings_core::maintenance::{
        RESET_TARGET_SETTINGS_ALL, ResetExecutionPhase, ResetTargetOutcome, ResetTargetStatus,
        execute_settings_all_target,
    };
    let mut sorted_targets = plan.targets.clone();
    sorted_targets.sort_by_key(|target| target.phase);
    let mut report = ResetExecutionReport::new();
    let mut deferred_ids = Vec::new();
    for target in &sorted_targets {
        if target.phase.requires_restart() {
            deferred_ids.push(target.id.clone());
            report.push(ResetTargetOutcome {
                target_id: target.id.clone(),
                phase: target.phase,
                status: ResetTargetStatus::DeferredToRestart,
            });
        } else if target.id == RESET_TARGET_SETTINGS_ALL {
            report.push(execute_settings_all_target(store));
        } else {
            report.push(ResetTargetOutcome {
                target_id: target.id.clone(),
                phase: target.phase,
                status: ResetTargetStatus::Succeeded,
            });
        }
    }
    for unknown_id in &plan.unknown_ids {
        report.push(ResetTargetOutcome {
            target_id: unknown_id.clone(),
            phase: ResetExecutionPhase::LiveHot,
            status: ResetTargetStatus::Failed {
                reason: format!("unknown reset target: {unknown_id}"),
            },
        });
    }
    let pending_plan = if deferred_ids.is_empty() {
        None
    } else {
        Some(PendingResetPlan::new(0, deferred_ids, false))
    };
    (report, pending_plan)
}

pub fn apply_settings_to_context(
    store: &SettingsStore,
    ctx: &mut unbound_app::AppContext,
    system_dark: bool,
    system_accent: Option<unbound_math::Color>,
) {
    let theme_pref = store_theme_preference(store);
    ctx.follow_system_theme = theme_pref == ThemePreference::System;
    ctx.theme = store_effective_theme_kind(store, system_dark);
    match store_accent_mode(store) {
        AccentMode::System => {
            ctx.set_system_accent(system_accent);
        }
        AccentMode::Brand(brand) => {
            ctx.set_theme_preset(ctx.preset, brand);
            ctx.set_system_accent(None);
        }
        AccentMode::Custom(rgb) => {
            ctx.set_system_accent(Some(unbound_math::Color::from_hex(rgb & 0x00FF_FFFF)));
        }
    }
    let target_backdrop =
        store_effective_window_backdrop(store, ctx.theme, ctx.transparency_enabled());
    ctx.set_surface_style(store_surface_style(store));
    ctx.set_corner_settings(store_corner_settings(store));
    ctx.set_tab_sizing(store_tab_sizing(store));
    let outline_focus = store_outline_focus_settings(store);
    ctx.set_outline_settings(outline_focus.to_theme_outline());
    ctx.set_focus_visual_policy(outline_focus.effective_focus_visual_policy());
    ctx.set_backdrop(Some(target_backdrop));
    ctx.set_backdrop_strength(store_effective_backdrop_strength(store));
    let _ = ctx.set_ui_scale(store_clamped_ui_scale(store));
    let font = store_font_settings(store);
    ctx.set_ui_font_family(font.ui_font_family.clone());
    ctx.set_cjk_font_family(font.cjk_font_family.clone());
    ctx.set_mono_font_family(font.mono_font_family.clone());
    let _ = ctx.set_font_scale(font.clamped_scale());
    ctx.set_frame_pacing_config(store_frame_pacing_config(store));
    ctx.apply_motion_settings(&store_motion_settings(store));
    ctx.set_background_settings(crate::state::store_background_settings(store));
    ctx.apply_loading_feedback_settings(&store_loading_feedback(store));
    ctx.set_single_click_cooldown_ms(
        store
            .builtin()
            .prompts_and_behavior
            .single_click_cooldown_ms,
    );
    ctx.set_drag_guard_config(crate::state::store_drag_guard_config(store));
    ctx.set_devtools_policy(store_devtools_policy(store));
    let _ = ctx.set_date_time_format_settings(store_date_time_format_settings(store));
}

#[cfg(test)]
mod guidance_pulse_tests {
    use super::*;
    use unbound_widgets::{FocusPulseDismissReason, TargetAnchorRegistry};

    #[test]
    fn navigation_intent_arms_focus_pulse_and_dismisses_on_timeout() {
        let mut store = SettingsStore::default();
        let mut view = SettingsViewState::default();
        let intent = SettingsNavigationIntent::NavigateSettingsPage {
            module_id: SettingsModuleId::Builtin(BuiltinSettingsModule::Display),
            subpage_id: Some("advanced".to_owned()),
            section_id: Some("display.scale".to_owned()),
            item_id: "display.ui_scale".to_owned(),
        };

        apply_event(
            &mut store,
            &mut view,
            &SettingsEvent::NavigationIntent(intent),
        );

        assert_eq!(
            view.highlighted_item_id.as_deref(),
            Some("display.ui_scale")
        );
        assert_eq!(
            view.pending_scroll_target.as_deref(),
            Some("display.ui_scale")
        );
        assert_eq!(
            view.pending_expand_section.as_deref(),
            Some("display.scale")
        );
        assert!(view.expanded_sections.contains("display.scale"));
        assert!(view.focus_pulse.is_armed());
        assert_eq!(view.focus_pulse.target_id(), Some("display.ui_scale"));
        assert!(!view.focus_pulse.is_active());

        assert!(!view.tick_focus_pulse(1.0));
        assert!(view.focus_pulse.is_armed());

        let mut anchors = TargetAnchorRegistry::new();
        anchors.register("display.ui_scale", Rect::new(20.0, 80.0, 240.0, 48.0));
        assert!(view.focus_pulse.start_if_ready(&anchors).is_some());
        assert!(view.tick_focus_pulse(1.0));
        assert!(view.highlighted_item_id.is_some());
        assert!(!view.tick_focus_pulse(1.0));
        assert_eq!(view.highlighted_item_id, None);
        assert_eq!(
            view.focus_pulse.last_dismiss_reason(),
            Some(FocusPulseDismissReason::Timeout)
        );
    }

    #[test]
    fn focus_pulse_dismisses_on_target_interaction_and_route_switch() {
        let mut view = SettingsViewState::default();
        view.navigate_to(
            SettingsModuleId::Builtin(BuiltinSettingsModule::Appearance),
            None,
        );
        view.highlighted_item_id = Some("appearance.theme".to_owned());
        view.arm_focus_pulse("appearance.theme");

        assert!(!view.notify_target_interacted("appearance.accent"));
        assert!(view.focus_pulse.is_armed());

        assert!(view.notify_target_interacted("appearance.theme"));
        assert!(!view.focus_pulse.is_armed());
        assert_eq!(view.highlighted_item_id, None);
        assert_eq!(
            view.focus_pulse.last_dismiss_reason(),
            Some(FocusPulseDismissReason::TargetInteraction)
        );

        view.highlighted_item_id = Some("appearance.corner".to_owned());
        view.arm_focus_pulse("appearance.corner");
        view.push_subpage("detail");
        assert!(!view.focus_pulse.is_armed());
        assert_eq!(view.highlighted_item_id, None);
        assert_eq!(
            view.focus_pulse.last_dismiss_reason(),
            Some(FocusPulseDismissReason::RouteChanged)
        );

        view.highlighted_item_id = Some("appearance.detail_opt".to_owned());
        view.arm_focus_pulse("appearance.detail_opt");
        view.navigate_to(
            SettingsModuleId::Builtin(BuiltinSettingsModule::Display),
            None,
        );
        assert!(!view.focus_pulse.is_armed());
        assert_eq!(view.highlighted_item_id, None);
        assert_eq!(
            view.focus_pulse.last_dismiss_reason(),
            Some(FocusPulseDismissReason::RouteChanged)
        );
    }
}

#[cfg(test)]
mod background_context_sync_tests {
    use super::*;

    #[test]
    fn apply_settings_to_context_syncs_live_motion_background_settings() {
        let mut store = SettingsStore::new();
        let mut bg = crate::state::store_background_settings(&store);
        bg.mode = unbound_theme::BackgroundMode::LiveMotion;
        bg.opacity = 0.75;
        bg.live_motion.preset_id = "neural_topology".to_owned();
        store_set_background_settings(&mut store, &bg);

        let mut ctx = unbound_app::AppContext::new(unbound_math::Vec2::new(1280.0, 800.0));
        apply_settings_to_context(&store, &mut ctx, true, None);

        let synced = ctx.background_settings();
        assert_eq!(synced.mode, unbound_theme::BackgroundMode::LiveMotion);
        assert!((synced.opacity - 0.75).abs() < 1e-4);
        assert_eq!(synced.live_motion.preset_id, "neural_topology");
        assert!(ctx.is_animation_requested());
    }
}
