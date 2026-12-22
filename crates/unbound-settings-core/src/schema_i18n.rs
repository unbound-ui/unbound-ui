//! 由 `unbound-i18n-codegen` 从 `locales/*.toml` 编译期生成的 7 语种 Schema 词典包装。

use crate::i18n::LocalizedText;

include!(concat!(env!("OUT_DIR"), "/schema_i18n_generated.rs"));

/// 组装单个内置 Schema 条目的 `(标题, 说明)` 多语种对。
#[inline]
#[must_use]
fn pair(title: LocalizedText, desc: LocalizedText) -> (LocalizedText, LocalizedText) {
    (title, desc)
}

pub(crate) fn appearance_theme() -> (LocalizedText, LocalizedText) {
    pair(
        SchemaI18n::appearance_theme_title(),
        SchemaI18n::appearance_theme_desc(),
    )
}

pub(crate) fn opt_theme_system() -> LocalizedText {
    SchemaI18n::opt_theme_system()
}

pub(crate) fn opt_theme_light() -> LocalizedText {
    SchemaI18n::opt_theme_light()
}

pub(crate) fn opt_theme_dark() -> LocalizedText {
    SchemaI18n::opt_theme_dark()
}

pub(crate) fn opt_theme_high_contrast() -> LocalizedText {
    SchemaI18n::opt_theme_high_contrast()
}

pub(crate) fn appearance_backdrop_strength() -> (LocalizedText, LocalizedText) {
    pair(
        SchemaI18n::appearance_backdrop_strength_title(),
        SchemaI18n::appearance_backdrop_strength_desc(),
    )
}

pub(crate) fn appearance_page_background_mode() -> (LocalizedText, LocalizedText) {
    pair(
        SchemaI18n::appearance_page_background_mode_title(),
        SchemaI18n::appearance_page_background_mode_desc(),
    )
}

pub(crate) fn opt_page_bg_follow_window() -> LocalizedText {
    SchemaI18n::opt_page_bg_follow_window()
}

pub(crate) fn opt_page_bg_solid() -> LocalizedText {
    SchemaI18n::opt_page_bg_solid()
}

pub(crate) fn appearance_animations_enabled() -> (LocalizedText, LocalizedText) {
    pair(
        SchemaI18n::appearance_animations_enabled_title(),
        SchemaI18n::appearance_animations_enabled_desc(),
    )
}

pub(crate) fn background_blur() -> (LocalizedText, LocalizedText) {
    pair(
        SchemaI18n::background_blur_title(),
        SchemaI18n::background_blur_desc(),
    )
}

pub(crate) fn background_opacity() -> (LocalizedText, LocalizedText) {
    pair(
        SchemaI18n::background_opacity_title(),
        SchemaI18n::background_opacity_desc(),
    )
}

pub(crate) fn display_ui_scale() -> (LocalizedText, LocalizedText) {
    pair(
        SchemaI18n::display_ui_scale_title(),
        SchemaI18n::display_ui_scale_desc(),
    )
}

pub(crate) fn display_font_scale() -> (LocalizedText, LocalizedText) {
    pair(
        SchemaI18n::display_font_scale_title(),
        SchemaI18n::display_font_scale_desc(),
    )
}

pub(crate) fn language_locale() -> (LocalizedText, LocalizedText) {
    pair(
        SchemaI18n::language_locale_title(),
        SchemaI18n::language_locale_desc(),
    )
}

pub(crate) fn workspace_restore_session() -> (LocalizedText, LocalizedText) {
    pair(
        SchemaI18n::workspace_restore_session_title(),
        SchemaI18n::workspace_restore_session_desc(),
    )
}

pub(crate) fn workspace_max_recent_tabs() -> (LocalizedText, LocalizedText) {
    pair(
        SchemaI18n::workspace_max_recent_tabs_title(),
        SchemaI18n::workspace_max_recent_tabs_desc(),
    )
}

pub(crate) fn workspace_vertical_tabs() -> (LocalizedText, LocalizedText) {
    pair(
        SchemaI18n::workspace_vertical_tabs_title(),
        SchemaI18n::workspace_vertical_tabs_desc(),
    )
}

pub(crate) fn input_wheel_scroll_multiplier() -> (LocalizedText, LocalizedText) {
    pair(
        SchemaI18n::input_wheel_scroll_multiplier_title(),
        SchemaI18n::input_wheel_scroll_multiplier_desc(),
    )
}

pub(crate) fn input_search_quanpin_enabled() -> (LocalizedText, LocalizedText) {
    pair(
        SchemaI18n::input_search_quanpin_enabled_title(),
        SchemaI18n::input_search_quanpin_enabled_desc(),
    )
}

pub(crate) fn input_search_shuangpin_enabled() -> (LocalizedText, LocalizedText) {
    pair(
        SchemaI18n::input_search_shuangpin_enabled_title(),
        SchemaI18n::input_search_shuangpin_enabled_desc(),
    )
}

pub(crate) fn input_search_shuangpin_scheme() -> (LocalizedText, LocalizedText) {
    pair(
        SchemaI18n::input_search_shuangpin_scheme_title(),
        SchemaI18n::input_search_shuangpin_scheme_desc(),
    )
}

pub(crate) fn opt_shuangpin_microsoft() -> LocalizedText {
    SchemaI18n::opt_shuangpin_microsoft()
}

pub(crate) fn opt_shuangpin_xiaohe() -> LocalizedText {
    SchemaI18n::opt_shuangpin_xiaohe()
}

pub(crate) fn opt_shuangpin_ziranma() -> LocalizedText {
    SchemaI18n::opt_shuangpin_ziranma()
}

pub(crate) fn opt_shuangpin_sogou() -> LocalizedText {
    SchemaI18n::opt_shuangpin_sogou()
}

pub(crate) fn opt_shuangpin_smart_abc() -> LocalizedText {
    SchemaI18n::opt_shuangpin_smart_abc()
}

pub(crate) fn opt_shuangpin_ziguang() -> LocalizedText {
    SchemaI18n::opt_shuangpin_ziguang()
}

pub(crate) fn input_drag_guard_enabled() -> (LocalizedText, LocalizedText) {
    pair(
        SchemaI18n::input_drag_guard_enabled_title(),
        SchemaI18n::input_drag_guard_enabled_desc(),
    )
}

pub(crate) fn input_drag_guard_preset() -> (LocalizedText, LocalizedText) {
    pair(
        SchemaI18n::input_drag_guard_preset_title(),
        SchemaI18n::input_drag_guard_preset_desc(),
    )
}

pub(crate) fn opt_drag_guard_relaxed() -> LocalizedText {
    SchemaI18n::opt_drag_guard_relaxed()
}

pub(crate) fn opt_drag_guard_standard() -> LocalizedText {
    SchemaI18n::opt_drag_guard_standard()
}

pub(crate) fn opt_drag_guard_strict() -> LocalizedText {
    SchemaI18n::opt_drag_guard_strict()
}

pub(crate) fn input_drag_guard_start_dp() -> (LocalizedText, LocalizedText) {
    pair(
        SchemaI18n::input_drag_guard_start_dp_title(),
        SchemaI18n::input_drag_guard_start_dp_desc(),
    )
}

pub(crate) fn input_drag_guard_min_intent_ms() -> (LocalizedText, LocalizedText) {
    pair(
        SchemaI18n::input_drag_guard_min_intent_ms_title(),
        SchemaI18n::input_drag_guard_min_intent_ms_desc(),
    )
}

pub(crate) fn input_drag_guard_mutating_dwell_ms() -> (LocalizedText, LocalizedText) {
    pair(
        SchemaI18n::input_drag_guard_mutating_dwell_ms_title(),
        SchemaI18n::input_drag_guard_mutating_dwell_ms_desc(),
    )
}

pub(crate) fn input_drag_guard_mutating_chain_dwell_ms() -> (LocalizedText, LocalizedText) {
    pair(
        SchemaI18n::input_drag_guard_mutating_chain_dwell_ms_title(),
        SchemaI18n::input_drag_guard_mutating_chain_dwell_ms_desc(),
    )
}

pub(crate) fn input_drag_guard_destructive_hold_ms() -> (LocalizedText, LocalizedText) {
    pair(
        SchemaI18n::input_drag_guard_destructive_hold_ms_title(),
        SchemaI18n::input_drag_guard_destructive_hold_ms_desc(),
    )
}

pub(crate) fn input_drag_guard_origin_cancel_radius_dp() -> (LocalizedText, LocalizedText) {
    pair(
        SchemaI18n::input_drag_guard_origin_cancel_radius_dp_title(),
        SchemaI18n::input_drag_guard_origin_cancel_radius_dp_desc(),
    )
}

pub(crate) fn network_timeout_secs() -> (LocalizedText, LocalizedText) {
    pair(
        SchemaI18n::network_timeout_secs_title(),
        SchemaI18n::network_timeout_secs_desc(),
    )
}

pub(crate) fn network_proxy_password() -> (LocalizedText, LocalizedText) {
    pair(
        SchemaI18n::network_proxy_password_title(),
        SchemaI18n::network_proxy_password_desc(),
    )
}

pub(crate) fn prompts_loading_delay_ms() -> (LocalizedText, LocalizedText) {
    pair(
        SchemaI18n::prompts_loading_delay_ms_title(),
        SchemaI18n::prompts_loading_delay_ms_desc(),
    )
}

pub(crate) fn storage_max_cache_mb() -> (LocalizedText, LocalizedText) {
    pair(
        SchemaI18n::storage_max_cache_mb_title(),
        SchemaI18n::storage_max_cache_mb_desc(),
    )
}

pub(crate) fn storage_data_root_mode() -> (LocalizedText, LocalizedText) {
    pair(
        SchemaI18n::storage_data_root_mode_title(),
        SchemaI18n::storage_data_root_mode_desc(),
    )
}

pub(crate) fn opt_data_root_standard() -> LocalizedText {
    SchemaI18n::opt_data_root_standard()
}

pub(crate) fn opt_data_root_portable() -> LocalizedText {
    SchemaI18n::opt_data_root_portable()
}

pub(crate) fn opt_data_root_custom() -> LocalizedText {
    SchemaI18n::opt_data_root_custom()
}

pub(crate) fn diagnostics_log_level() -> (LocalizedText, LocalizedText) {
    pair(
        SchemaI18n::diagnostics_log_level_title(),
        SchemaI18n::diagnostics_log_level_desc(),
    )
}

pub(crate) fn opt_log_level_error() -> LocalizedText {
    SchemaI18n::opt_log_level_error()
}

pub(crate) fn opt_log_level_warn() -> LocalizedText {
    SchemaI18n::opt_log_level_warn()
}

pub(crate) fn opt_log_level_info() -> LocalizedText {
    SchemaI18n::opt_log_level_info()
}

pub(crate) fn opt_log_level_debug() -> LocalizedText {
    SchemaI18n::opt_log_level_debug()
}

pub(crate) fn opt_log_level_trace() -> LocalizedText {
    SchemaI18n::opt_log_level_trace()
}

pub(crate) fn mcp_enabled() -> (LocalizedText, LocalizedText) {
    pair(
        SchemaI18n::mcp_enabled_title(),
        SchemaI18n::mcp_enabled_desc(),
    )
}

pub(crate) fn mcp_port() -> (LocalizedText, LocalizedText) {
    pair(SchemaI18n::mcp_port_title(), SchemaI18n::mcp_port_desc())
}

pub(crate) fn mcp_bearer_token() -> (LocalizedText, LocalizedText) {
    pair(
        SchemaI18n::mcp_bearer_token_title(),
        SchemaI18n::mcp_bearer_token_desc(),
    )
}

pub(crate) fn mcp_ui_control_enabled() -> (LocalizedText, LocalizedText) {
    pair(
        SchemaI18n::mcp_ui_control_enabled_title(),
        SchemaI18n::mcp_ui_control_enabled_desc(),
    )
}

pub(crate) fn system_launch_at_login() -> (LocalizedText, LocalizedText) {
    pair(
        SchemaI18n::system_launch_at_login_title(),
        SchemaI18n::system_launch_at_login_desc(),
    )
}

pub(crate) fn shortcuts_active_preset() -> (LocalizedText, LocalizedText) {
    pair(
        SchemaI18n::shortcuts_active_preset_title(),
        SchemaI18n::shortcuts_active_preset_desc(),
    )
}

pub(crate) fn installation_auto_refresh() -> (LocalizedText, LocalizedText) {
    pair(
        SchemaI18n::installation_auto_refresh_title(),
        SchemaI18n::installation_auto_refresh_desc(),
    )
}

pub(crate) fn updates_channel() -> (LocalizedText, LocalizedText) {
    pair(
        SchemaI18n::updates_channel_title(),
        SchemaI18n::updates_channel_desc(),
    )
}

pub(crate) fn opt_channel_stable() -> LocalizedText {
    SchemaI18n::opt_channel_stable()
}

pub(crate) fn opt_channel_preview() -> LocalizedText {
    SchemaI18n::opt_channel_preview()
}

pub(crate) fn updates_auto_download() -> (LocalizedText, LocalizedText) {
    pair(
        SchemaI18n::updates_auto_download_title(),
        SchemaI18n::updates_auto_download_desc(),
    )
}

pub(crate) fn reset_target_settings_all() -> (LocalizedText, LocalizedText) {
    pair(
        SchemaI18n::reset_target_settings_all_title(),
        SchemaI18n::reset_target_settings_all_desc(),
    )
}

pub(crate) fn reset_target_prompt_decisions_generic() -> (LocalizedText, LocalizedText) {
    pair(
        SchemaI18n::reset_target_prompt_decisions_generic_title(),
        SchemaI18n::reset_target_prompt_decisions_generic_desc(),
    )
}

pub(crate) fn reset_target_prompt_decisions_dedicated() -> (LocalizedText, LocalizedText) {
    pair(
        SchemaI18n::reset_target_prompt_decisions_dedicated_title(),
        SchemaI18n::reset_target_prompt_decisions_dedicated_desc(),
    )
}

pub(crate) fn reset_target_popup_sizes() -> (LocalizedText, LocalizedText) {
    pair(
        SchemaI18n::reset_target_popup_sizes_title(),
        SchemaI18n::reset_target_popup_sizes_desc(),
    )
}

pub(crate) fn reset_target_reorder_layout() -> (LocalizedText, LocalizedText) {
    pair(
        SchemaI18n::reset_target_reorder_layout_title(),
        SchemaI18n::reset_target_reorder_layout_desc(),
    )
}

pub(crate) fn reset_target_scroll_persistence() -> (LocalizedText, LocalizedText) {
    pair(
        SchemaI18n::reset_target_scroll_persistence_title(),
        SchemaI18n::reset_target_scroll_persistence_desc(),
    )
}

pub(crate) fn reset_target_snapshot_cache() -> (LocalizedText, LocalizedText) {
    pair(
        SchemaI18n::reset_target_snapshot_cache_title(),
        SchemaI18n::reset_target_snapshot_cache_desc(),
    )
}

pub(crate) fn reset_target_workspace_closed_history() -> (LocalizedText, LocalizedText) {
    pair(
        SchemaI18n::reset_target_workspace_closed_history_title(),
        SchemaI18n::reset_target_workspace_closed_history_desc(),
    )
}

pub(crate) fn reset_target_gpu_pipeline_cache() -> (LocalizedText, LocalizedText) {
    pair(
        SchemaI18n::reset_target_gpu_pipeline_cache_title(),
        SchemaI18n::reset_target_gpu_pipeline_cache_desc(),
    )
}

pub(crate) fn reset_target_gpu_replay_cache() -> (LocalizedText, LocalizedText) {
    pair(
        SchemaI18n::reset_target_gpu_replay_cache_title(),
        SchemaI18n::reset_target_gpu_replay_cache_desc(),
    )
}

