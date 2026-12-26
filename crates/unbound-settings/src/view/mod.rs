pub mod builtin_pages;
pub mod declarative;
pub mod decoder;
pub mod header;
pub mod keys;
pub mod overlays;

#[cfg(test)]
mod tests;

use unbound_abi::{Align, Dim, Edges, Justify, NodeFlags, RawNodeDesc};
use unbound_app::i18n::Locale;
use unbound_app::settings::SettingsPage;
use unbound_app::{UiStateScope, ViewBuilder, const_fnv1a_hash, mix_key};
use unbound_asset::AssetId;
use unbound_icons::FluentIcon;
use unbound_input::{FocusScope, RovingOrientation, RovingPolicy, ScopeId, TabNavigationMode};
use unbound_math::{Color, Rect};
use unbound_platform::FramePacingTelemetry;
use unbound_settings_core::{SettingDefinition, SettingsStore};
use unbound_theme::{
    DateTimeParts, SystemDateTimeFormat, ThemeKind, ThemePreference, Token, typography,
};
use unbound_widgets::reorder::{DropPlacement, REORDER_INSERTION_LINE_THICKNESS_DP};
use unbound_widgets::{
    BadgeDesc, BadgeVariant, DividerDesc, MenuDesc, MenuItem, MenuItemId, PersistKey,
    PreviewBackdropVisual, ScrollPersistence, ShellIconDesc, TextInputDesc, ThemeModeToggleDesc,
    WidgetIcon,
};
use unbound_world::NodeId;

use crate::event::{
    CONTENT_SCROLL_PERSIST_KEY, FULL_PAGE_SEARCH_SCROLL_PERSIST_KEY, NAV_SCROLL_PERSIST_KEY,
    SettingsEvent, SettingsViewState,
};
use crate::i18n::SettingsStrings;
use crate::module::{
    BuiltinSettingsModule, SettingsModuleDescriptor, SettingsModuleId, SettingsRegistry,
    SidebarEntry, SidebarFooterItem,
};
use crate::reorder::SettingsSidebarReorderOps;
use crate::reorder::{
    SETTINGS_SIDEBAR_CONTEXT_MENU_KEY, SETTINGS_SIDEBAR_RENAME_INPUT_KEY,
    default_sidebar_persist_scope, derive_footer_scope, settings_sidebar_group_key,
    settings_sidebar_user_sep_key,
};
use crate::search::SettingsSearchIndex;

pub use self::builtin_pages::{
    DRAG_GUARD_ADVANCED_SECTION_ID, render_drag_guard_settings_group, render_settings_preview_card,
    render_shortcuts_manager_content, render_theme_preview_card_selector,
    shortcut_entry_matches_filters,
};
pub use self::declarative::{
    render_declarative_definitions, render_declarative_module_definitions,
    render_soft_restart_banner, sync_declarative_controls_from_store,
    sync_declarative_inputs_to_store,
};
pub use self::decoder::SettingsActionDecoder;
pub use self::header::{
    render_settings_backup_and_reset_section,
    render_settings_backup_and_reset_section_with_targets, render_settings_search_bar,
};
pub use self::keys::{
    ANIMATION_SPEED_PRESETS, BASE_FRAME_RATE_CAP_PRESETS, BG_BLUR_PRESETS, BG_OPACITY_PRESETS,
    BG_SCRIM_PRESETS, BuiltinExpander, DEFAULT_SETTINGS_MAX_SEARCH_RESULTS,
    DEFAULT_SETTINGS_SIDEBAR_WIDTH, FONT_SCALE_PRESETS, INTERACTIVE_FRAME_RATE_CAP_PRESETS,
    LOADING_DELAY_UI_STEP_MS, MAX_LOADING_DELAY_UI_MS, MONO_FONT_PRESETS,
    NARROW_SETTINGS_SIDEBAR_WIDTH, NETWORK_TIMEOUT_PRESETS, OUTLINE_OUTSET_GAP_PRESETS,
    OUTLINE_PRIMARY_WIDTH_PRESETS, PRESENT_SYNC_MODE_PRESETS, SETTINGS_ACCENT_COLOR_PICKER_KEY,
    SETTINGS_ACCENT_HEX_INPUT_KEY, SETTINGS_ACCENT_RECENT_CONTEXT_MENU_KEY,
    SETTINGS_BG_HEX_INPUT_KEY, SETTINGS_BG_PICTURE_PICKER_KEY,
    SETTINGS_BG_RECENT_PICTURE_CONTEXT_MENU_KEY, SETTINGS_BG_RECENT_PICTURE_STRIP_SCROLL_KEY,
    SETTINGS_BG_SLIDESHOW_PICKER_KEY, SETTINGS_BG_VIDEO_PICKER_KEY, SETTINGS_BREADCRUMB_HEADER_KEY,
    SETTINGS_CORNER_PREVIEW_KEY, SETTINGS_DEVTOOLS_OPEN_KEY, SETTINGS_EXPANDER_ACCENT_KEY,
    SETTINGS_EXPANDER_ANIMATIONS_KEY, SETTINGS_EXPANDER_CORNER_KEY,
    SETTINGS_EXPANDER_DRAG_GUARD_KEY, SETTINGS_EXPANDER_FRAME_PACING_KEY,
    SETTINGS_EXPANDER_MANUAL_DOWNLOAD_KEY, SETTINGS_EXPANDER_NETWORK_ADVANCED_KEY,
    SETTINGS_EXPANDER_NETWORK_MIRRORS_KEY, SETTINGS_EXPANDER_OUTLINE_FOCUS_KEY,
    SETTINGS_EXPANDER_RELEASE_NOTES_KEY, SETTINGS_EXPANDER_TYPOGRAPHY_KEY,
    SETTINGS_INSTALL_ARTIFACT_APPLY_BATCH_KEY, SETTINGS_INSTALL_ARTIFACT_DISCARD_PENDING_KEY,
    SETTINGS_INSTALL_ARTIFACT_REFRESH_KEY, SETTINGS_MIRROR_RULES_LIST_KEY,
    SETTINGS_MIRROR_UNDO_REMOVE_KEY, SETTINGS_PAGE_FOOTER_DIRTY_BADGE_KEY,
    SETTINGS_PAGE_FOOTER_EXPORT_KEY, SETTINGS_PAGE_FOOTER_IMPORT_KEY,
    SETTINGS_PAGE_FOOTER_RESET_ALL_KEY, SETTINGS_PAGE_FOOTER_RESET_PAGE_KEY,
    SETTINGS_PAGE_TRANSITION_KEY, SETTINGS_PROMPT_CLEAR_ALL_KEY, SETTINGS_PROXY_BYPASS_INPUT_KEY,
    SETTINGS_PROXY_HOST_INPUT_KEY, SETTINGS_PROXY_PORT_INPUT_KEY,
    SETTINGS_RESET_CONFIRM_CANCEL_KEY, SETTINGS_RESET_CONFIRM_DIALOG_KEY,
    SETTINGS_RESET_CONFIRM_OK_KEY, SETTINGS_RESET_TARGETS_ACK_CHECKBOX_KEY,
    SETTINGS_RESET_TARGETS_CANCEL_KEY, SETTINGS_RESET_TARGETS_DIALOG_KEY,
    SETTINGS_RESET_TARGETS_OK_KEY, SETTINGS_SEARCH_DROPDOWN_KEY,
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
    SETTINGS_UPDATE_LOCAL_SHA256_INPUT_KEY, SLIDESHOW_INTERVAL_PRESETS, TAB_FIXED_WIDTH_UI_STEP_DP,
    UI_FONT_PRESETS, UI_SCALE_DROPDOWN_PRESETS, UI_SCALE_PRESETS, UNFOCUSED_IDLE_FPS_PRESETS,
    declarative_action_key, declarative_control_key, declarative_expander_key,
    declarative_item_card_key, declarative_item_reset_key, declarative_modified_dot_key,
    declarative_number_dec_key, declarative_number_inc_key, declarative_setting_hash,
    declarative_toggle_key, decode_action_key, encode_action_key, format_hex_rgb,
    is_builtin_expander_key, mirror_rule_key_hash, mirror_rule_section_key, parse_hex_rgb,
    settings_install_artifact_repair_key, settings_install_artifact_toggle_key,
    settings_mirror_rule_expander_key, settings_mirror_rule_expander_key_for_id,
    settings_mirror_rule_hosts_input_key, settings_mirror_rule_mode_select_key,
    settings_mirror_rule_mode_select_key_for_id, settings_mirror_rule_name_input_key,
    settings_mirror_rule_target_input_key, settings_motion_category_speed_key,
    settings_motion_category_toggle_key, settings_prompt_decision_clear_key,
    settings_prompt_decision_select_key,
};
pub use self::overlays::{build_reset_targets_confirm_dialog, render_overlays};

#[cfg(test)]
pub(crate) use self::builtin_pages::render_builtin_module_cards;

use self::header::render_content_pane;
pub(crate) use self::keys::*;

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum SettingsSidebarSurface {
    #[default]
    Transparent,
    NavBg,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum SettingsBadge {
    Dot,
    Count(usize),
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum SettingsSearchResultMode {
    #[default]
    DropdownOnly,
    DropdownAndFullPage,
}

#[derive(Clone, Debug, PartialEq)]
#[expect(
    clippy::large_enum_variant,
    reason = "keep public SettingsKeyOutcome::Event payload unboxed for API compatibility"
)]
pub enum SettingsKeyOutcome {
    Ignored,
    Consumed,
    Event(SettingsEvent),
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct SettingsPageFooterActionsConfig {
    pub show_dirty_badge: bool,
    pub show_page_reset_button: bool,
    pub show_reset_all_button: bool,
    pub show_export_button: bool,
    pub show_import_button: bool,
}

impl Default for SettingsPageFooterActionsConfig {
    fn default() -> Self {
        Self {
            show_dirty_badge: true,
            show_page_reset_button: true,
            show_reset_all_button: false,
            show_export_button: false,
            show_import_button: false,
        }
    }
}

impl SettingsPageFooterActionsConfig {
    #[must_use]
    pub const fn hidden() -> Self {
        Self {
            show_dirty_badge: false,
            show_page_reset_button: false,
            show_reset_all_button: false,
            show_export_button: false,
            show_import_button: false,
        }
    }

    #[must_use]
    pub const fn all() -> Self {
        Self {
            show_dirty_badge: true,
            show_page_reset_button: true,
            show_reset_all_button: true,
            show_export_button: true,
            show_import_button: true,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct SettingsViewConfig<'a> {
    pub show_sidebar: bool,
    pub sidebar_surface: SettingsSidebarSurface,
    pub show_search_bar: bool,
    pub show_preview_card: bool,
    pub preview_backdrop_visual: PreviewBackdropVisual,
    pub preview_blurred_backdrop_asset: Option<AssetId>,
    pub locale: Locale,
    pub system_dark: bool,
    pub system_accent: Option<Color>,
    pub system_transparency_enabled: bool,
    pub supports_window_backdrop: bool,
    pub backdrop_degradation_reason: Option<unbound_app::BackdropDegradationReason>,
    pub max_content_width: f32,
    pub sidebar_width: f32,
    pub max_search_results: usize,
    pub search_result_mode: SettingsSearchResultMode,
    pub show_search_shortcut_footer: bool,
    pub title_override: Option<&'a str>,
    pub supports_window_close_policy: bool,
    pub scroll_persist_prefix: Option<&'a str>,
    pub strings_override: Option<&'a SettingsStrings>,
    pub system_reduced_motion: Option<bool>,
    pub allow_sidebar_reorder: bool,
    pub sidebar_reorder_scope: Option<UiStateScope>,
    pub allow_mirror_rule_reorder: bool,
    pub preview_date_time: Option<DateTimeParts>,
    pub system_date_time_format: Option<SystemDateTimeFormat>,
    pub frame_pacing_telemetry: Option<FramePacingTelemetry>,
    pub supports_immediate_present: Option<bool>,
    pub page_footer_actions: SettingsPageFooterActionsConfig,
}

impl Default for SettingsViewConfig<'_> {
    fn default() -> Self {
        Self {
            show_sidebar: true,
            sidebar_surface: SettingsSidebarSurface::Transparent,
            show_search_bar: true,
            show_preview_card: true,
            preview_backdrop_visual: PreviewBackdropVisual::None,
            preview_blurred_backdrop_asset: None,
            locale: Locale::EnUs,
            system_dark: true,
            system_accent: None,
            system_transparency_enabled: true,
            supports_window_backdrop: true,
            backdrop_degradation_reason: None,
            max_content_width: typography::geometry::READABLE_FORM_MAX_WIDTH,
            sidebar_width: DEFAULT_SETTINGS_SIDEBAR_WIDTH,
            max_search_results: DEFAULT_SETTINGS_MAX_SEARCH_RESULTS,
            search_result_mode: SettingsSearchResultMode::DropdownOnly,
            show_search_shortcut_footer: true,
            title_override: None,
            supports_window_close_policy: false,
            scroll_persist_prefix: None,
            strings_override: None,
            system_reduced_motion: None,
            allow_sidebar_reorder: true,
            sidebar_reorder_scope: None,
            allow_mirror_rule_reorder: true,
            preview_date_time: None,
            system_date_time_format: None,
            frame_pacing_telemetry: None,
            supports_immediate_present: None,
            page_footer_actions: SettingsPageFooterActionsConfig::default(),
        }
    }
}

impl<'a> SettingsViewConfig<'a> {
    #[must_use]
    pub fn new(locale: Locale) -> Self {
        Self {
            locale,
            ..Self::default()
        }
    }

    #[must_use]
    pub const fn with_sidebar(mut self, show_sidebar: bool) -> Self {
        self.show_sidebar = show_sidebar;
        self
    }

    #[must_use]
    pub const fn with_search_bar(mut self, show_search_bar: bool) -> Self {
        self.show_search_bar = show_search_bar;
        self
    }

    #[must_use]
    pub const fn with_sidebar_surface(mut self, surface: SettingsSidebarSurface) -> Self {
        self.sidebar_surface = surface;
        self
    }

    #[must_use]
    pub const fn with_preview_card(mut self, show_preview_card: bool) -> Self {
        self.show_preview_card = show_preview_card;
        self
    }

    #[must_use]
    pub const fn with_preview_backdrop_visual(mut self, visual: PreviewBackdropVisual) -> Self {
        self.preview_backdrop_visual = visual;
        self
    }

    #[must_use]
    pub const fn with_preview_blurred_backdrop_asset(mut self, asset: Option<AssetId>) -> Self {
        self.preview_blurred_backdrop_asset = asset;
        self
    }

    #[must_use]
    pub const fn with_system_dark(mut self, system_dark: bool) -> Self {
        self.system_dark = system_dark;
        self
    }

    #[must_use]
    pub const fn with_system_accent(mut self, system_accent: Option<Color>) -> Self {
        self.system_accent = system_accent;
        self
    }

    #[must_use]
    pub const fn with_system_transparency(mut self, enabled: bool) -> Self {
        self.system_transparency_enabled = enabled;
        self
    }

    #[must_use]
    pub const fn with_backdrop_degradation_reason(
        mut self,
        reason: Option<unbound_app::BackdropDegradationReason>,
    ) -> Self {
        self.backdrop_degradation_reason = reason;
        self
    }

    #[must_use]
    pub const fn with_system_reduced_motion(mut self, enabled: bool) -> Self {
        self.system_reduced_motion = Some(enabled);
        self
    }

    #[must_use]
    pub const fn with_preview_date_time(mut self, preview_date_time: DateTimeParts) -> Self {
        self.preview_date_time = Some(preview_date_time);
        self
    }

    #[must_use]
    pub const fn with_frame_pacing_telemetry(
        mut self,
        telemetry: Option<FramePacingTelemetry>,
    ) -> Self {
        self.frame_pacing_telemetry = telemetry;
        self
    }

    #[must_use]
    pub const fn with_supports_window_backdrop(mut self, supported: bool) -> Self {
        self.supports_window_backdrop = supported;
        self
    }

    #[must_use]
    pub const fn with_supports_immediate_present(mut self, supported: Option<bool>) -> Self {
        self.supports_immediate_present = supported;
        self
    }

    #[must_use]
    pub fn with_system_date_time_format(
        mut self,
        system_date_time_format: SystemDateTimeFormat,
    ) -> Self {
        self.system_date_time_format = Some(system_date_time_format);
        self
    }

    #[must_use]
    pub fn with_max_content_width(mut self, max_width: f32) -> Self {
        self.max_content_width = if max_width.is_finite() && max_width > 0.0 {
            max_width
        } else {
            typography::geometry::READABLE_FORM_MAX_WIDTH
        };
        self
    }

    #[must_use]
    pub fn with_sidebar_width(mut self, width: f32) -> Self {
        self.sidebar_width = if width.is_finite() && width > 0.0 {
            width
        } else {
            DEFAULT_SETTINGS_SIDEBAR_WIDTH
        };
        self
    }

    #[must_use]
    pub fn resolved_sidebar_width(&self, viewport_width: f32) -> f32 {
        let base = if self.sidebar_width.is_finite() && self.sidebar_width > 0.0 {
            self.sidebar_width
        } else {
            DEFAULT_SETTINGS_SIDEBAR_WIDTH
        };
        if viewport_width.is_finite() && viewport_width < SETTINGS_SIDEBAR_NARROW_WIDTH_BREAKPOINT {
            base.min(NARROW_SETTINGS_SIDEBAR_WIDTH)
        } else {
            base
        }
    }

    #[must_use]
    pub const fn with_max_search_results(mut self, max_results: usize) -> Self {
        self.max_search_results = max_results;
        self
    }

    #[must_use]
    pub const fn with_search_result_mode(mut self, mode: SettingsSearchResultMode) -> Self {
        self.search_result_mode = mode;
        self
    }

    #[must_use]
    pub const fn with_search_shortcut_footer(mut self, show: bool) -> Self {
        self.show_search_shortcut_footer = show;
        self
    }

    #[must_use]
    pub const fn with_title(mut self, title: Option<&'a str>) -> Self {
        self.title_override = title;
        self
    }

    #[must_use]
    pub const fn with_window_close_policy(mut self, supported: bool) -> Self {
        self.supports_window_close_policy = supported;
        self
    }

    #[must_use]
    pub const fn with_scroll_persist_prefix(mut self, prefix: Option<&'a str>) -> Self {
        self.scroll_persist_prefix = prefix;
        self
    }

    #[must_use]
    pub const fn with_page_footer_actions(
        mut self,
        page_footer_actions: SettingsPageFooterActionsConfig,
    ) -> Self {
        self.page_footer_actions = page_footer_actions;
        self
    }

    #[must_use]
    pub const fn with_allow_sidebar_reorder(mut self, allow: bool) -> Self {
        self.allow_sidebar_reorder = allow;
        self
    }

    #[must_use]
    pub const fn with_allow_reorder(mut self, allow: bool) -> Self {
        self.allow_sidebar_reorder = allow;
        self
    }

    #[must_use]
    pub fn with_sidebar_reorder_scope(mut self, scope: UiStateScope) -> Self {
        self.sidebar_reorder_scope = Some(scope);
        self
    }

    #[must_use]
    pub fn with_sidebar_persist_key(mut self, key: impl Into<PersistKey>) -> Self {
        self.sidebar_reorder_scope = Some(UiStateScope::Persistent(key.into()));
        self
    }

    #[must_use]
    pub const fn with_allow_mirror_rule_reorder(mut self, allow: bool) -> Self {
        self.allow_mirror_rule_reorder = allow;
        self
    }

    #[must_use]
    pub fn resolved_sidebar_reorder_scope(&self) -> UiStateScope {
        self.sidebar_reorder_scope
            .clone()
            .unwrap_or_else(|| default_sidebar_persist_scope(self.scroll_persist_prefix))
    }

    #[must_use]
    pub fn resolved_sidebar_footer_reorder_scope(&self) -> UiStateScope {
        derive_footer_scope(&self.resolved_sidebar_reorder_scope())
    }

    #[must_use]
    pub fn nav_scroll_persistence(&self) -> ScrollPersistence {
        ScrollPersistence::Persist(PersistKey::new(
            self.prefixed_scroll_key(NAV_SCROLL_PERSIST_KEY),
        ))
    }

    #[must_use]
    pub fn content_scroll_persistence(&self) -> ScrollPersistence {
        ScrollPersistence::Ephemeral
    }

    #[must_use]
    pub fn search_results_scroll_persistence(&self) -> ScrollPersistence {
        ScrollPersistence::Ephemeral
    }

    #[must_use]
    pub fn resolve_content_scroll_target(&self, route_id: u64) -> (u64, ScrollPersistence) {
        let base = self.hash_prefixed_scroll_key(CONTENT_SCROLL_PERSIST_KEY);
        (mix_key(base, route_id), ScrollPersistence::Ephemeral)
    }

    #[must_use]
    pub fn resolve_search_results_scroll_target(
        &self,
        search_query: &str,
    ) -> (u64, ScrollPersistence) {
        let base = self.hash_prefixed_scroll_key(FULL_PAGE_SEARCH_SCROLL_PERSIST_KEY);
        let query_hash = const_fnv1a_hash(search_query.trim(), 0, 0);
        (mix_key(base, query_hash), ScrollPersistence::Ephemeral)
    }

    fn hash_prefixed_scroll_key(&self, base_key: &str) -> u64 {
        match self.scroll_persist_prefix.map(str::trim) {
            Some(prefix) if !prefix.is_empty() => {
                const_fnv1a_hash(&format!("{prefix}.{base_key}"), 0, 0)
            }
            _ => const_fnv1a_hash(base_key, 0, 0),
        }
    }

    fn prefixed_scroll_key(&self, base_key: &str) -> String {
        match self.scroll_persist_prefix.map(str::trim) {
            Some(prefix) if !prefix.is_empty() => format!("{prefix}.{base_key}"),
            _ => base_key.to_owned(),
        }
    }

    fn resolve_scroll_target(
        &self,
        fallback_id: u64,
        fallback_persistence: &ScrollPersistence,
        base_key: &str,
    ) -> (u64, ScrollPersistence) {
        match self.scroll_persist_prefix.map(str::trim) {
            Some(prefix) if !prefix.is_empty() => {
                let namespaced = format!("{prefix}.{base_key}");
                let id = const_fnv1a_hash(&namespaced, 0, 0);
                (id, ScrollPersistence::Persist(PersistKey::new(namespaced)))
            }
            _ => (fallback_id, fallback_persistence.clone()),
        }
    }

    #[must_use]
    pub const fn with_strings_override(mut self, strings: &'a SettingsStrings) -> Self {
        self.strings_override = Some(strings);
        self
    }

    #[must_use]
    pub const fn resolved_strings(&self) -> SettingsStrings {
        match self.strings_override {
            Some(custom) => *custom,
            None => SettingsStrings::for_locale(self.locale),
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum SettingsExtensionSlot<'a> {
    PageTopBanner,
    ModuleExtraOptions(BuiltinSettingsModule),
    ModuleFooterSections(BuiltinSettingsModule),
    CompositeFooterSections(&'a str),
}

pub trait SettingsRenderHooks {
    fn render_slot(
        &mut self,
        _page: &mut SettingsPage<'_, '_>,
        _slot: SettingsExtensionSlot<'_>,
        _store: &SettingsStore,
    ) {
    }

    fn render_custom_module(
        &mut self,
        _page: &mut SettingsPage<'_, '_>,
        _custom_id: &str,
        _subpage: Option<&str>,
        _store: &SettingsStore,
    ) {
    }

    fn render_overlays(
        &mut self,
        _view: &mut ViewBuilder<'_>,
        _store: &SettingsStore,
        _view_state: &SettingsViewState,
    ) {
    }

    fn subpage_title(
        &self,
        _module_id: &SettingsModuleId,
        _subpage_id: &str,
        _locale: Locale,
    ) -> Option<String> {
        None
    }

    fn render_subpage(
        &mut self,
        _page: &mut SettingsPage<'_, '_>,
        _module_id: &SettingsModuleId,
        _subpage_id: &str,
        _store: &SettingsStore,
    ) -> bool {
        false
    }

    fn module_badge(&self, _module_id: &SettingsModuleId) -> Option<SettingsBadge> {
        None
    }

    fn render_declarative_control(
        &mut self,
        _view: &mut ViewBuilder<'_>,
        _definition: &SettingDefinition,
        _widget_id: &str,
        _store: &SettingsStore,
    ) -> bool {
        false
    }
}

#[derive(Copy, Clone, Debug, Default)]
pub struct NoopSettingsHooks;

impl SettingsRenderHooks for NoopSettingsHooks {}

pub fn render_settings_view(
    view: &mut ViewBuilder<'_>,
    key: u64,
    config: &SettingsViewConfig<'_>,
    store: &SettingsStore,
    view_state: &mut SettingsViewState,
    registry: &SettingsRegistry,
    hooks: &mut dyn SettingsRenderHooks,
) -> NodeId {
    let active_route_id = view_state.current_route_id();
    let active_scroll_id = config.resolve_content_scroll_target(active_route_id).0;
    view.sync_ephemeral_route_scroll(
        key,
        active_route_id,
        active_scroll_id,
        view_state.pending_scroll_target.is_some(),
    );

    let strings = config.resolved_strings();
    let resolved_active =
        registry.resolve_visible_active_module(&view_state.active_module, Some(view_state));
    if resolved_active != view_state.active_module {
        view_state.navigate_to(resolved_active, None);
    }
    if view.overlays().is_dismissed(SETTINGS_NAV_DRAWER_SCRIM_KEY) {
        view_state.nav_drawer_open = false;
    }
    let sidebar_projection = registry.project_sidebar_with_overlay_for_state(
        config.locale,
        view_state,
        view_state.sidebar_reorder.cached_main_overlay.as_ref(),
        view_state.sidebar_reorder.cached_footer_overlay.as_ref(),
        strings.sidebar_reorder_default_group_title,
    );
    if config.allow_sidebar_reorder || config.allow_mirror_rule_reorder {
        let proj = &sidebar_projection;
        view_state.sidebar_reorder.last_item_rects.clear();
        for entry in &proj.entries {
            match entry {
                SidebarEntry::Item { module_index, .. } => {
                    let k = encode_action_key(KIND_NAV_MODULE, *module_index as u32);
                    if let Some(r) = view.widget_rect(k) {
                        view_state.sidebar_reorder.last_item_rects.insert(k, r);
                    }
                }
                SidebarEntry::CollapsibleGroup { id, children, .. } => {
                    let gk = settings_sidebar_group_key(id);
                    if let Some(r) = view.widget_rect(gk) {
                        view_state.sidebar_reorder.last_item_rects.insert(gk, r);
                    }
                    for child in children {
                        if let SidebarEntry::Item { module_index, .. } = child {
                            let ck = encode_action_key(KIND_NAV_MODULE, *module_index as u32);
                            if let Some(r) = view.widget_rect(ck) {
                                view_state.sidebar_reorder.last_item_rects.insert(ck, r);
                            }
                        }
                    }
                }
                SidebarEntry::UserSeparator { id } => {
                    let sk = settings_sidebar_user_sep_key(id);
                    if let Some(r) = view.widget_rect(sk) {
                        view_state.sidebar_reorder.last_item_rects.insert(sk, r);
                    }
                }
                SidebarEntry::Header { .. } | SidebarEntry::Separator => {}
            }
        }
        for item in &proj.footer_items {
            let k = encode_action_key(KIND_NAV_MODULE, item.module_index as u32);
            if let Some(r) = view.widget_rect(k) {
                view_state.sidebar_reorder.last_item_rects.insert(k, r);
            }
        }
        for (idx, rule) in view_state.network_draft.mirror_rules.iter().enumerate() {
            let mk_id = settings_mirror_rule_expander_key_for_id(&rule.id);
            let mk_idx = settings_mirror_rule_expander_key(idx);
            if let Some(r) = view.widget_rect(mk_id).or_else(|| view.widget_rect(mk_idx)) {
                view_state.sidebar_reorder.last_item_rects.insert(mk_id, r);
                view_state.sidebar_reorder.last_item_rects.insert(mk_idx, r);
            }
        }
    }

    let full_page_search_hits = if config.search_result_mode
        == SettingsSearchResultMode::DropdownAndFullPage
        && registry.search_enabled()
        && !view_state.search_query.trim().is_empty()
    {
        Some(SettingsSearchIndex::search_with_store(
            registry,
            store,
            Some(view_state),
            &view_state.search_query,
            config.locale,
            usize::MAX,
        ))
    } else {
        None
    };

    let root_node = if config.show_sidebar {
        let drawer_open = view_state.nav_drawer_open;
        let view_state_ref: &SettingsViewState = view_state;
        let effective_sidebar_width = config.resolved_sidebar_width(view.viewport_rect().size.x);
        let module_badges: Vec<Option<SettingsBadge>> = registry
            .modules()
            .iter()
            .map(|module| hooks.module_badge(&module.id))
            .collect();
        view.settings_page_scaffold(
            key,
            effective_sidebar_width,
            drawer_open,
            SETTINGS_NAV_DRAWER_TOGGLE_KEY,
            SETTINGS_NAV_DRAWER_SCRIM_KEY,
            |sb| {
                render_sidebar(
                    sb,
                    key,
                    config,
                    store,
                    view_state_ref,
                    registry,
                    &strings,
                    &module_badges,
                    &sidebar_projection,
                    full_page_search_hits.as_deref(),
                );
            },
            |content| {
                render_content_pane(
                    content,
                    key,
                    config,
                    store,
                    view_state_ref,
                    registry,
                    &strings,
                    &sidebar_projection,
                    full_page_search_hits.as_deref(),
                    hooks,
                );
            },
        )
    } else {
        let mut root_desc = RawNodeDesc::container()
            .row()
            .width(Dim::percent(100.0))
            .height(Dim::percent(100.0))
            .gap(0.0);
        root_desc.min_width = Dim::px(0.0);
        root_desc.min_height = Dim::px(0.0);

        let view_state_ref: &SettingsViewState = view_state;
        view.container(key, root_desc, |root| {
            render_content_pane(
                root,
                key,
                config,
                store,
                view_state_ref,
                registry,
                &strings,
                &sidebar_projection,
                full_page_search_hits.as_deref(),
                hooks,
            );
        })
    };

    overlays::render_overlays(view, store, view_state, config);
    if view_state.active_module == SettingsModuleId::Builtin(BuiltinSettingsModule::Appearance)
        && view_state.accent_recent_context_menu.is_open()
        && view_state.accent_recent_context_target.is_some()
    {
        let menu_desc = MenuDesc::context_menu(
            Rect::ZERO,
            vec![
                MenuItem::action(strings.accent_recent_remove_color)
                    .with_id(MenuItemId::new("settings_accent_recent_remove"))
                    .with_icon(WidgetIcon::from(FluentIcon::Delete)),
            ],
        );
        view.unscoped(|ui| {
            ui.context_menu(
                SETTINGS_ACCENT_RECENT_CONTEXT_MENU_KEY,
                menu_desc,
                &view_state.accent_recent_context_menu,
            );
        });
    }
    if view_state.active_module == SettingsModuleId::Builtin(BuiltinSettingsModule::Background)
        && view_state.bg_recent_picture_context_menu.is_open()
        && view_state.bg_recent_picture_context_target.is_some()
    {
        let menu_desc = MenuDesc::context_menu(
            Rect::ZERO,
            vec![
                MenuItem::action(strings.background_recent_remove_picture)
                    .with_id(MenuItemId::new("settings_bg_recent_picture_remove"))
                    .with_icon(WidgetIcon::from(FluentIcon::Delete)),
            ],
        );
        view.unscoped(|ui| {
            ui.context_menu(
                SETTINGS_BG_RECENT_PICTURE_CONTEXT_MENU_KEY,
                menu_desc,
                &view_state.bg_recent_picture_context_menu,
            );
        });
    }
    hooks.render_overlays(view, store, view_state);
    root_node
}

fn render_sidebar_module_badge(ui: &mut ViewBuilder<'_>, item_key: u64, badge: SettingsBadge) {
    match badge {
        SettingsBadge::Dot => {
            let mut dot_desc = RawNodeDesc::container()
                .width(Dim::px(8.0))
                .height(Dim::px(8.0))
                .radius(4.0)
                .fill_token(u32::from(Token::ACCENT.raw()));
            dot_desc.flex_shrink = 0.0;
            ui.container(mix_key(item_key, 0xbad9_0001), dot_desc, |_| {});
        }
        SettingsBadge::Count(count) if count > 0 => {
            let text = if count > 99 {
                "99+".to_owned()
            } else {
                count.to_string()
            };
            ui.badge(
                mix_key(item_key, 0xbad9_0002),
                BadgeDesc::new(Rect::ZERO, text).variant(BadgeVariant::Primary),
            );
        }
        SettingsBadge::Count(_) => {}
    }
}

fn render_sidebar_nav_item(
    list: &mut ViewBuilder<'_>,
    module_index: usize,
    module: &SettingsModuleDescriptor,
    config: &SettingsViewConfig<'_>,
    view_state: &SettingsViewState,
    module_badges: &[Option<SettingsBadge>],
) {
    let selected = view_state.active_module == module.id;
    let item_key = encode_action_key(KIND_NAV_MODULE, module_index as u32);
    let nav_ev = SettingsEvent::ModuleNavigated {
        module_id: module.id.clone(),
        subpage_id: None,
    };
    let badge = module_badges.get(module_index).copied().flatten();
    list.unscoped(|ui| {
        ui.bind_action(item_key, nav_ev);
        ui.win11_nav_sidebar_item_with_trailing(
            item_key,
            module.icon.clone(),
            module.title_for(config.locale),
            selected,
            |trailing| {
                if let Some(badge) = badge {
                    render_sidebar_module_badge(trailing, item_key, badge);
                }
            },
        );
    });
}

fn render_reorder_insertion_line(list: &mut ViewBuilder<'_>, line_key: u64) {
    let mut line_desc = RawNodeDesc::container()
        .width(Dim::percent(100.0))
        .height(Dim::px(REORDER_INSERTION_LINE_THICKNESS_DP))
        .fill_token(u32::from(Token::PRIMARY.raw()))
        .radius(1.0);
    line_desc.flex_shrink = 0.0;
    list.unscoped(|ui| {
        ui.container(line_key, line_desc, |_| {});
    });
}

fn main_drag_placement_for(
    view_state: &SettingsViewState,
    target_id: &str,
) -> Option<DropPlacement> {
    if !view_state.sidebar_reorder.main_drag.is_dragging() {
        return None;
    }
    view_state
        .sidebar_reorder
        .main_drag
        .drop_target()
        .filter(|target| target.target_id == target_id)
        .map(|target| target.placement)
}

fn footer_drag_position_for(
    view_state: &SettingsViewState,
    target_id: &str,
) -> Option<DropPlacement> {
    if !view_state.sidebar_reorder.footer_drag.is_dragging() {
        return None;
    }
    view_state
        .sidebar_reorder
        .footer_drag
        .drop_target()
        .filter(|target| target.target_id == target_id)
        .map(|target| target.placement)
}

#[expect(clippy::too_many_arguments)]
fn render_sidebar_projected_entries(
    list: &mut ViewBuilder<'_>,
    sidebar_key: u64,
    config: &SettingsViewConfig<'_>,
    view_state: &SettingsViewState,
    registry: &SettingsRegistry,
    strings: &SettingsStrings,
    entries: &[SidebarEntry],
    module_badges: &[Option<SettingsBadge>],
) {
    let modules = registry.modules();
    for (entry_pos, entry) in entries.iter().enumerate() {
        match entry {
            SidebarEntry::Header { .. } => {}
            SidebarEntry::Separator => {
                let sep_key = mix_key(sidebar_key, 0x5e9a_0000 ^ (entry_pos as u64));
                let mut sep_desc = RawNodeDesc::container()
                    .column()
                    .justify(Justify::Center)
                    .width(Dim::percent(100.0))
                    .height(Dim::px(
                        typography::geometry::SETTINGS_SIDEBAR_SEPARATOR_HEIGHT,
                    ));
                sep_desc.flex_shrink = 0.0;
                list.unscoped(|ui| {
                    ui.container(sep_key, sep_desc, |row| {
                        row.divider(
                            mix_key(sep_key, 0xd171_de01),
                            DividerDesc::horizontal(Rect::ZERO)
                                .with_rule_token(Token::DIVIDER)
                                .with_no_aa(true),
                        );
                    });
                });
            }
            SidebarEntry::UserSeparator { id } => {
                let placement = main_drag_placement_for(view_state, id);
                let sep_key = settings_sidebar_user_sep_key(id);
                if placement == Some(DropPlacement::Before) {
                    render_reorder_insertion_line(list, mix_key(sep_key, 0xd10b_e001));
                }
                let mut sep_desc = RawNodeDesc::container()
                    .column()
                    .justify(Justify::Center)
                    .width(Dim::percent(100.0))
                    .height(Dim::px(
                        typography::geometry::SETTINGS_SIDEBAR_SEPARATOR_HEIGHT,
                    ));
                sep_desc.flex_shrink = 0.0;
                list.unscoped(|ui| {
                    ui.container(sep_key, sep_desc, |row| {
                        row.divider(
                            mix_key(sep_key, 0xd171_de02),
                            DividerDesc::horizontal(Rect::ZERO)
                                .with_rule_token(Token::DIVIDER)
                                .with_no_aa(true),
                        );
                    });
                });
                if placement == Some(DropPlacement::After) {
                    render_reorder_insertion_line(list, mix_key(sep_key, 0xd10a_f002));
                }
            }
            SidebarEntry::CollapsibleGroup {
                id,
                title,
                collapsed,
                children,
            } => {
                let group_key = settings_sidebar_group_key(id);
                let placement = main_drag_placement_for(view_state, id);
                if placement == Some(DropPlacement::Before) {
                    render_reorder_insertion_line(list, mix_key(group_key, 0xd10b_e001));
                }

                let mut grp_hdr_desc = RawNodeDesc::container()
                    .row()
                    .width(Dim::percent(100.0))
                    .height(Dim::px(32.0))
                    .align(Align::Center)
                    .padding(Edges::ltrb(8.0, 0.0, 8.0, 0.0))
                    .gap(6.0)
                    .radius(4.0);
                grp_hdr_desc.flex_shrink = 0.0;
                grp_hdr_desc = grp_hdr_desc.flags(NodeFlags::FOCUSABLE | NodeFlags::INTERACTIVE);
                if placement == Some(DropPlacement::IntoGroup) {
                    grp_hdr_desc = grp_hdr_desc.border(
                        u32::from(Token::PRIMARY.raw()),
                        REORDER_INSERTION_LINE_THICKNESS_DP,
                    );
                }

                let is_renaming = view_state
                    .sidebar_reorder
                    .renaming_group
                    .as_ref()
                    .is_some_and(|r| r.group_id == *id);
                let chevron = if *collapsed {
                    FluentIcon::ChevronRight
                } else {
                    FluentIcon::ChevronDown
                };

                list.unscoped(|ui| {
                    ui.container(group_key, grp_hdr_desc, |hdr| {
                        hdr.shell_icon(
                            mix_key(group_key, 0x00c4_e001),
                            ShellIconDesc::new(chevron).size(12.0),
                        );
                        if is_renaming {
                            hdr.unscoped(|input_ui| {
                                input_ui.text_input(
                                    SETTINGS_SIDEBAR_RENAME_INPUT_KEY,
                                    TextInputDesc::new(Rect::ZERO)
                                        .placeholder(strings.sidebar_reorder_default_group_title),
                                );
                            });
                        } else {
                            hdr.text_muted(
                                mix_key(group_key, 0x0071_7101),
                                title.as_str(),
                                typography::font_size::MICRO,
                            );
                        }
                    });
                });

                if !*collapsed && !children.is_empty() {
                    let mut children_desc = RawNodeDesc::container()
                        .column()
                        .width(Dim::percent(100.0))
                        .padding(Edges::ltrb(12.0, 0.0, 0.0, 0.0))
                        .gap(4.0);
                    children_desc.flex_shrink = 0.0;
                    list.unscoped(|ui| {
                        ui.container(
                            mix_key(group_key, 0x00c4_11d0),
                            children_desc,
                            |child_list| {
                                for child in children {
                                    if let SidebarEntry::Item {
                                        module_index,
                                        module_id,
                                    } = child
                                    {
                                        if let Some(module) = modules.get(*module_index) {
                                            let child_key = encode_action_key(
                                                KIND_NAV_MODULE,
                                                *module_index as u32,
                                            );
                                            let child_placement = main_drag_placement_for(
                                                view_state,
                                                module_id.id_str(),
                                            );
                                            if child_placement == Some(DropPlacement::Before) {
                                                render_reorder_insertion_line(
                                                    child_list,
                                                    mix_key(child_key, 0xd10b_e001),
                                                );
                                            }
                                            render_sidebar_nav_item(
                                                child_list,
                                                *module_index,
                                                module,
                                                config,
                                                view_state,
                                                module_badges,
                                            );
                                            if child_placement == Some(DropPlacement::After) {
                                                render_reorder_insertion_line(
                                                    child_list,
                                                    mix_key(child_key, 0xd10a_f002),
                                                );
                                            }
                                        }
                                    }
                                }
                            },
                        );
                    });
                }

                if placement == Some(DropPlacement::After) {
                    render_reorder_insertion_line(list, mix_key(group_key, 0xd10a_f002));
                }
            }
            SidebarEntry::Item {
                module_index,
                module_id,
            } => {
                if let Some(module) = modules.get(*module_index) {
                    let item_key = encode_action_key(KIND_NAV_MODULE, *module_index as u32);
                    let placement = main_drag_placement_for(view_state, module_id.id_str());
                    if placement == Some(DropPlacement::Before) {
                        render_reorder_insertion_line(list, mix_key(item_key, 0xd10b_e001));
                    }
                    render_sidebar_nav_item(
                        list,
                        *module_index,
                        module,
                        config,
                        view_state,
                        module_badges,
                    );
                    if placement == Some(DropPlacement::After) {
                        render_reorder_insertion_line(list, mix_key(item_key, 0xd10a_f002));
                    }
                }
            }
        }
    }
}

fn render_sidebar_footer_entries(
    list: &mut ViewBuilder<'_>,
    config: &SettingsViewConfig<'_>,
    view_state: &SettingsViewState,
    registry: &SettingsRegistry,
    footer_items: &[SidebarFooterItem],
    module_badges: &[Option<SettingsBadge>],
) {
    let modules = registry.modules();
    for item in footer_items {
        if let Some(module) = modules.get(item.module_index) {
            let item_key = encode_action_key(KIND_NAV_MODULE, item.module_index as u32);
            let pos = footer_drag_position_for(view_state, item.module_id.id_str());
            if pos == Some(DropPlacement::Before) {
                render_reorder_insertion_line(list, mix_key(item_key, 0xf00b_e001));
            }
            render_sidebar_nav_item(
                list,
                item.module_index,
                module,
                config,
                view_state,
                module_badges,
            );
            if pos == Some(DropPlacement::After) {
                render_reorder_insertion_line(list, mix_key(item_key, 0xf00a_f002));
            }
        }
    }
}

#[expect(clippy::too_many_arguments)]
fn render_sidebar(
    root: &mut ViewBuilder<'_>,
    root_key: u64,
    config: &SettingsViewConfig<'_>,
    store: &SettingsStore,
    view_state: &SettingsViewState,
    registry: &SettingsRegistry,
    strings: &SettingsStrings,
    module_badges: &[Option<SettingsBadge>],
    projection: &crate::module::SidebarProjection,
    full_page_search_hits: Option<&[crate::search::SettingsSearchHit]>,
) {
    let sidebar_key = mix_key(root_key, 0x51de_ba20);
    let sidebar_pad_x = typography::geometry::SETTINGS_SIDEBAR_PADDING_X;
    let mut sidebar_desc = RawNodeDesc::container()
        .column()
        .width(Dim::percent(100.0))
        .height(Dim::percent(100.0))
        .padding(Edges::ltrb(sidebar_pad_x, 16.0, sidebar_pad_x, 16.0))
        .gap(10.0);
    if config.sidebar_surface == SettingsSidebarSurface::NavBg {
        sidebar_desc = sidebar_desc.fill_token(u32::from(Token::NAV_BG.raw()));
    }
    sidebar_desc.flex_shrink = 0.0;
    sidebar_desc.min_height = Dim::px(0.0);

    let (nav_scroll_id, nav_scroll_persistence) = config.resolve_scroll_target(
        view_state.nav_scroll.id,
        &view_state.nav_scroll.persistence,
        NAV_SCROLL_PERSIST_KEY,
    );

    root.container(sidebar_key, sidebar_desc, |sb| {
        let mut header_desc = RawNodeDesc::container()
            .column()
            .width(Dim::percent(100.0))
            .padding(Edges::all(0.0))
            .gap(10.0);
        header_desc.flex_shrink = 0.0;
        sb.landmark_scope(ScopeId::from_raw(mix_key(sidebar_key, 0x10f6)), |sb| {
            sb.container(mix_key(sidebar_key, 0x10), header_desc, |header| {
                let title = config.title_override.unwrap_or(strings.settings_title);
                let full_page_hit_count = full_page_search_hits.map(<[_]>::len);

                let mut title_row_desc = RawNodeDesc::container()
                    .row()
                    .width(Dim::percent(100.0))
                    .align(Align::Center)
                    .gap(8.0);
                title_row_desc.flex_shrink = 0.0;
                header.container(mix_key(sidebar_key, 0x11), title_row_desc, |title_row| {
                    title_row.text_primary(
                        mix_key(sidebar_key, 0x1),
                        title,
                        typography::font_size::TITLE_LARGE,
                        typography::weight::SEMIBOLD,
                    );
                    if let Some(hit_count) = full_page_hit_count {
                        title_row.spacer(mix_key(sidebar_key, 0x12));
                        let badge_label = if hit_count > 99 {
                            "99+".to_owned()
                        } else {
                            hit_count.to_string()
                        };
                        title_row.unscoped(|ui| {
                            ui.badge(
                                SETTINGS_SEARCH_HIT_COUNT_BADGE_KEY,
                                BadgeDesc::new(Rect::ZERO, badge_label)
                                    .variant(BadgeVariant::Primary),
                            );
                        });
                    }
                });

                if config.show_sidebar
                    && config.show_search_bar
                    && registry.search_enabled()
                    && header.viewport_rect().size.x
                        >= typography::geometry::SETTINGS_NAV_COLLAPSE_BREAKPOINT
                {
                    header::render_settings_search_bar_with_strings(
                        header,
                        mix_key(sidebar_key, 0x13),
                        config,
                        store,
                        view_state,
                        registry,
                        strings,
                        None,
                        None,
                    );
                }
            });
        });

        let mut nav_scroll_desc = RawNodeDesc::container()
            .column()
            .width(Dim::percent(100.0))
            .gap(4.0);
        nav_scroll_desc.flex_grow = 1.0;
        nav_scroll_desc.min_height = Dim::px(0.0);

        sb.scroll_view(
            nav_scroll_id,
            unbound_app::ScrollViewConfig::vertical()
                .layout(nav_scroll_desc)
                .persistence(nav_scroll_persistence),
            |nav| {
                let mut nav_list_desc = RawNodeDesc::container()
                    .column()
                    .width(Dim::percent(100.0))
                    .gap(4.0);
                nav_list_desc.flex_shrink = 0.0;
                let nav_scope = FocusScope::new(ScopeId::from_raw(mix_key(sidebar_key, 0x20f6)))
                    .with_navigation(TabNavigationMode::Once)
                    .with_roving(RovingPolicy::linear(RovingOrientation::Vertical, true))
                    .with_landmark(true);
                nav.focus_scope(nav_scope, |nav| {
                    nav.container(mix_key(sidebar_key, 0x20), nav_list_desc, |list| {
                        render_sidebar_projected_entries(
                            list,
                            sidebar_key,
                            config,
                            view_state,
                            registry,
                            strings,
                            &projection.entries,
                            module_badges,
                        );
                    });
                });
            },
        );

        if !projection.footer_items.is_empty() {
            let mut divider_desc = RawNodeDesc::container()
                .column()
                .justify(Justify::Center)
                .width(Dim::percent(100.0))
                .height(Dim::px(1.0));
            divider_desc.flex_shrink = 0.0;
            sb.container(mix_key(sidebar_key, 0x30), divider_desc, |row| {
                row.divider(
                    mix_key(sidebar_key, 0x30_d171),
                    DividerDesc::horizontal(Rect::ZERO)
                        .with_rule_token(Token::DIVIDER)
                        .with_no_aa(true),
                );
            });

            let mut pinned_desc = RawNodeDesc::container()
                .column()
                .width(Dim::percent(100.0))
                .gap(4.0);
            pinned_desc.flex_shrink = 0.0;
            let pinned_scope = FocusScope::new(ScopeId::from_raw(mix_key(sidebar_key, 0x30f6)))
                .with_navigation(TabNavigationMode::Once)
                .with_roving(RovingPolicy::linear(RovingOrientation::Vertical, true));
            sb.focus_scope(pinned_scope, |sb| {
                sb.container(mix_key(sidebar_key, 0x31), pinned_desc, |list| {
                    render_sidebar_footer_entries(
                        list,
                        config,
                        view_state,
                        registry,
                        &projection.footer_items,
                        module_badges,
                    );
                });
            });
        }

        if config.allow_sidebar_reorder
            && view_state.sidebar_reorder.context_menu.is_open()
            && let Some(menu_desc) =
                SettingsSidebarReorderOps::build_context_menu_desc(view_state, config)
        {
            sb.unscoped(|ui| {
                ui.context_menu(
                    SETTINGS_SIDEBAR_CONTEXT_MENU_KEY,
                    menu_desc,
                    &view_state.sidebar_reorder.context_menu,
                );
            });
        }
    });
}

pub trait SettingsViewBuilderExt {
    fn settings_system(
        &mut self,
        key: u64,
        config: &SettingsViewConfig<'_>,
        store: &SettingsStore,
        view_state: &mut SettingsViewState,
        registry: &SettingsRegistry,
        hooks: &mut dyn SettingsRenderHooks,
    ) -> NodeId;

    #[expect(clippy::too_many_arguments)]
    fn settings_search_bar(
        &mut self,
        container_key: u64,
        config: &SettingsViewConfig<'_>,
        store: &SettingsStore,
        view_state: &SettingsViewState,
        registry: &SettingsRegistry,
        max_width: Option<f32>,
        input_height: Option<f32>,
    );

    fn theme_mode_toggle(
        &mut self,
        key: u64,
        preference: ThemePreference,
        resolved_kind: ThemeKind,
        show_label: bool,
    ) -> NodeId;
}

impl SettingsViewBuilderExt for ViewBuilder<'_> {
    fn settings_system(
        &mut self,
        key: u64,
        config: &SettingsViewConfig<'_>,
        store: &SettingsStore,
        view_state: &mut SettingsViewState,
        registry: &SettingsRegistry,
        hooks: &mut dyn SettingsRenderHooks,
    ) -> NodeId {
        render_settings_view(self, key, config, store, view_state, registry, hooks)
    }

    fn settings_search_bar(
        &mut self,
        container_key: u64,
        config: &SettingsViewConfig<'_>,
        store: &SettingsStore,
        view_state: &SettingsViewState,
        registry: &SettingsRegistry,
        max_width: Option<f32>,
        input_height: Option<f32>,
    ) {
        render_settings_search_bar(
            self,
            container_key,
            config,
            store,
            view_state,
            registry,
            max_width,
            input_height,
        );
    }

    fn theme_mode_toggle(
        &mut self,
        key: u64,
        preference: ThemePreference,
        resolved_kind: ThemeKind,
        show_label: bool,
    ) -> NodeId {
        let desc = ThemeModeToggleDesc::new(preference, resolved_kind).with_show_label(show_label);
        self.bind_action(
            key,
            SettingsEvent::ThemeChanged(preference.cycle_three_state()),
        );
        self.add(key, desc)
    }
}
