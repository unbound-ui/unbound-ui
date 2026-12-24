//! `unbound-settings` 确定性契约守卫测试：
//! - 全局 `SETTINGS_*_KEY` 节点键唯一性（防止静默键碰撞导致交互串扰）；
//! - 全部 UI `*_PRESETS` 预设档位与对应 `sanitize_*` / 钳制规范化器之间的幂等性（防止死选项被静默钳制）。

use std::collections::HashMap;

use unbound_platform::FramePacingConfig;
use unbound_settings_core::{BuiltinModuleId, SettingsStore};
use unbound_theme::{BackgroundSettings, FontSettings, MotionSettings};

use crate::reorder::{
    SETTINGS_SIDEBAR_CONTEXT_MENU_KEY, SETTINGS_SIDEBAR_FOOTER_REORDER_WIDGET_KEY,
    SETTINGS_SIDEBAR_MAIN_LIST_KEY, SETTINGS_SIDEBAR_RENAME_INPUT_KEY,
    SETTINGS_SIDEBAR_REORDER_WIDGET_KEY,
};
use crate::state::{
    OutlineFocusSettings, ProxySettingsView, sanitize_backdrop_strength,
    sanitize_frame_pacing_config, store_background_settings, store_clamped_ui_scale,
    store_font_settings, store_motion_settings, store_set_background_settings,
    store_set_font_settings, store_set_motion_settings,
};
use crate::view::keys::{
    ANIMATION_SPEED_PRESETS, BASE_FRAME_RATE_CAP_PRESETS, BG_BLUR_PRESETS, BG_OPACITY_PRESETS,
    BG_SCRIM_PRESETS, FONT_SCALE_PRESETS, INTERACTIVE_FRAME_RATE_CAP_PRESETS, MONO_FONT_PRESETS,
    NETWORK_TIMEOUT_PRESETS, OUTLINE_OUTSET_GAP_PRESETS, OUTLINE_PRIMARY_WIDTH_PRESETS,
    PRESENT_SYNC_MODE_PRESETS, SETTINGS_ACCENT_COLOR_PICKER_KEY, SETTINGS_ACCENT_HEX_INPUT_KEY,
    SETTINGS_ACCENT_RECENT_CONTEXT_MENU_KEY, SETTINGS_BG_HEX_INPUT_KEY,
    SETTINGS_BG_PICTURE_PICKER_KEY, SETTINGS_BG_RECENT_PICTURE_CONTEXT_MENU_KEY,
    SETTINGS_BG_RECENT_PICTURE_STRIP_SCROLL_KEY, SETTINGS_BG_SLIDESHOW_PICKER_KEY,
    SETTINGS_BG_VIDEO_PICKER_KEY, SETTINGS_BREADCRUMB_HEADER_KEY, SETTINGS_CORNER_PREVIEW_KEY,
    SETTINGS_DEVTOOLS_OPEN_KEY, SETTINGS_EXPANDER_ACCENT_KEY, SETTINGS_EXPANDER_ANIMATIONS_KEY,
    SETTINGS_EXPANDER_CORNER_KEY, SETTINGS_EXPANDER_FRAME_PACING_KEY,
    SETTINGS_EXPANDER_LOCAL_PACKAGE_KEY, SETTINGS_EXPANDER_MANUAL_DOWNLOAD_KEY,
    SETTINGS_EXPANDER_RELEASE_NOTES_KEY, SETTINGS_EXPANDER_TYPOGRAPHY_KEY,
    SETTINGS_INSTALL_ARTIFACT_APPLY_BATCH_KEY, SETTINGS_INSTALL_ARTIFACT_DISCARD_PENDING_KEY,
    SETTINGS_INSTALL_ARTIFACT_REFRESH_KEY, SETTINGS_MCP_ALLOWED_HOSTS_INPUT_KEY,
    SETTINGS_MCP_ALLOWED_ORIGINS_INPUT_KEY, SETTINGS_MCP_BIND_HOST_INPUT_KEY,
    SETTINGS_MCP_PORT_INPUT_KEY, SETTINGS_MCP_REMOTE_CANCEL_KEY, SETTINGS_MCP_REMOTE_DIALOG_KEY,
    SETTINGS_MCP_REMOTE_OK_KEY, SETTINGS_MCP_UI_CONTROL_CANCEL_KEY,
    SETTINGS_MCP_UI_CONTROL_DIALOG_KEY, SETTINGS_MCP_UI_CONTROL_OK_KEY,
    SETTINGS_MIRROR_RULES_LIST_KEY, SETTINGS_MIRROR_UNDO_REMOVE_KEY, SETTINGS_NAV_DRAWER_SCRIM_KEY,
    SETTINGS_NAV_DRAWER_TOGGLE_KEY, SETTINGS_PAGE_FOOTER_DIRTY_BADGE_KEY,
    SETTINGS_PAGE_FOOTER_EXPORT_KEY, SETTINGS_PAGE_FOOTER_IMPORT_KEY,
    SETTINGS_PAGE_FOOTER_RESET_ALL_KEY, SETTINGS_PAGE_FOOTER_RESET_PAGE_KEY,
    SETTINGS_PAGE_TRANSITION_KEY, SETTINGS_PROMPT_CLEAR_ALL_KEY, SETTINGS_PROXY_BYPASS_INPUT_KEY,
    SETTINGS_PROXY_HOST_INPUT_KEY, SETTINGS_PROXY_PORT_INPUT_KEY,
    SETTINGS_RESET_CONFIRM_CANCEL_KEY, SETTINGS_RESET_CONFIRM_DIALOG_KEY,
    SETTINGS_RESET_CONFIRM_OK_KEY, SETTINGS_SEARCH_DROPDOWN_KEY,
    SETTINGS_SEARCH_HIT_COUNT_BADGE_KEY, SETTINGS_SEARCH_INPUT_KEY,
    SETTINGS_SELECT_ACCENT_MODE_KEY, SETTINGS_SELECT_ANIM_SPEED_KEY, SETTINGS_SELECT_BACKDROP_KEY,
    SETTINGS_SELECT_BASE_FRAME_CAP_KEY, SETTINGS_SELECT_BG_BLUR_KEY, SETTINGS_SELECT_BG_FIT_KEY,
    SETTINGS_SELECT_BG_MODE_KEY, SETTINGS_SELECT_BG_OPACITY_KEY, SETTINGS_SELECT_BG_SCRIM_KEY,
    SETTINGS_SELECT_CLOCK_FORMAT_KEY, SETTINGS_SELECT_CORNER_PRESET_KEY,
    SETTINGS_SELECT_CORNER_SCALE_KEY, SETTINGS_SELECT_DATE_FORMAT_KEY,
    SETTINGS_SELECT_DATE_TIME_REGION_KEY, SETTINGS_SELECT_DEVTOOLS_POLICY_KEY,
    SETTINGS_SELECT_DOWNLOAD_MODE_KEY, SETTINGS_SELECT_DOWNLOAD_THREADS_KEY,
    SETTINGS_SELECT_FOCUS_POLICY_KEY, SETTINGS_SELECT_FONT_SCALE_KEY,
    SETTINGS_SELECT_INTERACTIVE_FRAME_CAP_KEY, SETTINGS_SELECT_LOCALE_KEY,
    SETTINGS_SELECT_MIRROR_PRESET_KEY, SETTINGS_SELECT_MIRROR_ROUTING_KEY,
    SETTINGS_SELECT_MONO_FONT_KEY, SETTINGS_SELECT_NETWORK_PROFILE_KEY,
    SETTINGS_SELECT_NETWORK_TIMEOUT_KEY, SETTINGS_SELECT_OUTLINE_GAP_KEY,
    SETTINGS_SELECT_OUTLINE_WIDTH_KEY, SETTINGS_SELECT_PAGE_BG_MODE_KEY,
    SETTINGS_SELECT_PRESENT_SYNC_MODE_KEY, SETTINGS_SELECT_PROXY_MODE_KEY,
    SETTINGS_SELECT_PROXY_PROTOCOL_KEY, SETTINGS_SELECT_REDUCED_MOTION_KEY,
    SETTINGS_SELECT_SECONDS_DISPLAY_KEY, SETTINGS_SELECT_SLIDESHOW_INTERVAL_KEY,
    SETTINGS_SELECT_SURFACE_STYLE_KEY, SETTINGS_SELECT_TAB_WIDTH_MODE_KEY,
    SETTINGS_SELECT_THEME_KEY, SETTINGS_SELECT_UI_FONT_KEY, SETTINGS_SELECT_UI_SCALE_KEY,
    SETTINGS_SELECT_UNFOCUSED_IDLE_FPS_KEY, SETTINGS_SELECT_UPDATE_CHANNEL_KEY,
    SETTINGS_SELECT_WINDOW_CLOSE_KEY, SETTINGS_SHORTCUTS_CONFLICT_CANCEL_KEY,
    SETTINGS_SHORTCUTS_CONFLICT_DIALOG_KEY, SETTINGS_SHORTCUTS_CONFLICT_OK_KEY,
    SETTINGS_SHORTCUTS_RESET_CANCEL_KEY, SETTINGS_SHORTCUTS_RESET_DIALOG_KEY,
    SETTINGS_SHORTCUTS_RESET_OK_KEY, SETTINGS_SHORTCUTS_SEARCH_INPUT_KEY,
    SETTINGS_SLIDER_BACKDROP_STRENGTH_KEY, SETTINGS_SLIDER_CORNER_N_KEY,
    SETTINGS_SLIDER_LOADING_DELAY_KEY, SETTINGS_SLIDER_OUTLINE_GAP_KEY,
    SETTINGS_SLIDER_OUTLINE_WIDTH_KEY, SETTINGS_SLIDER_TAB_FIXED_WIDTH_KEY,
    SETTINGS_SOFT_RESTART_DETAILS_TOGGLE_KEY, SETTINGS_SOFT_RESTART_DISMISS_APPLIED_KEY,
    SETTINGS_SOFT_RESTART_LATER_KEY, SETTINGS_SOFT_RESTART_NOW_KEY,
    SETTINGS_SOFT_RESTART_REVERT_KEY, SETTINGS_STORAGE_CACHE_DIR_INPUT_KEY,
    SETTINGS_STORAGE_CUSTOM_ROOT_INPUT_KEY, SETTINGS_STORAGE_MIGRATION_CANCEL_KEY,
    SETTINGS_STORAGE_MIGRATION_DIALOG_KEY, SETTINGS_STORAGE_MIGRATION_OK_KEY,
    SETTINGS_SWITCH_ANIMATIONS_MASTER_KEY, SETTINGS_SWITCH_LOW_LATENCY_INTERACTION_KEY,
    SETTINGS_THEME_CARD_DARK_KEY, SETTINGS_THEME_CARD_HIGH_CONTRAST_KEY,
    SETTINGS_THEME_CARD_LIGHT_KEY, SETTINGS_THEME_CARD_SYSTEM_KEY, SETTINGS_UNKNOWN_FIELDS_ACK_KEY,
    SETTINGS_UNKNOWN_FIELDS_DIALOG_KEY, SETTINGS_UPDATE_LOCAL_PACKAGE_PICKER_KEY,
    SETTINGS_UPDATE_LOCAL_SHA256_INPUT_KEY, SLIDESHOW_INTERVAL_PRESETS, UI_FONT_PRESETS,
    UI_SCALE_DROPDOWN_PRESETS, UI_SCALE_PRESETS, UNFOCUSED_IDLE_FPS_PRESETS,
};

/// 全部静态 `SETTINGS_*_KEY: u64` 常量登记表（覆盖 `reorder` 与 `view::keys` 两个定义源）。
const ALL_SETTINGS_KEYS: &[(&str, u64)] = &[
    // reorder.rs 中的侧边栏重排与内联交互键
    (
        "SETTINGS_SIDEBAR_REORDER_WIDGET_KEY",
        SETTINGS_SIDEBAR_REORDER_WIDGET_KEY,
    ),
    (
        "SETTINGS_SIDEBAR_FOOTER_REORDER_WIDGET_KEY",
        SETTINGS_SIDEBAR_FOOTER_REORDER_WIDGET_KEY,
    ),
    (
        "SETTINGS_SIDEBAR_CONTEXT_MENU_KEY",
        SETTINGS_SIDEBAR_CONTEXT_MENU_KEY,
    ),
    (
        "SETTINGS_SIDEBAR_RENAME_INPUT_KEY",
        SETTINGS_SIDEBAR_RENAME_INPUT_KEY,
    ),
    (
        "SETTINGS_SIDEBAR_MAIN_LIST_KEY",
        SETTINGS_SIDEBAR_MAIN_LIST_KEY,
    ),
    // view/keys.rs 中的输入框、滑块、选择器与预览键
    ("SETTINGS_SEARCH_INPUT_KEY", SETTINGS_SEARCH_INPUT_KEY),
    (
        "SETTINGS_ACCENT_HEX_INPUT_KEY",
        SETTINGS_ACCENT_HEX_INPUT_KEY,
    ),
    (
        "SETTINGS_ACCENT_RECENT_CONTEXT_MENU_KEY",
        SETTINGS_ACCENT_RECENT_CONTEXT_MENU_KEY,
    ),
    (
        "SETTINGS_BG_RECENT_PICTURE_CONTEXT_MENU_KEY",
        SETTINGS_BG_RECENT_PICTURE_CONTEXT_MENU_KEY,
    ),
    (
        "SETTINGS_BG_RECENT_PICTURE_STRIP_SCROLL_KEY",
        SETTINGS_BG_RECENT_PICTURE_STRIP_SCROLL_KEY,
    ),
    ("SETTINGS_BG_HEX_INPUT_KEY", SETTINGS_BG_HEX_INPUT_KEY),
    (
        "SETTINGS_PROXY_HOST_INPUT_KEY",
        SETTINGS_PROXY_HOST_INPUT_KEY,
    ),
    (
        "SETTINGS_PROXY_PORT_INPUT_KEY",
        SETTINGS_PROXY_PORT_INPUT_KEY,
    ),
    (
        "SETTINGS_PROXY_BYPASS_INPUT_KEY",
        SETTINGS_PROXY_BYPASS_INPUT_KEY,
    ),
    (
        "SETTINGS_ACCENT_COLOR_PICKER_KEY",
        SETTINGS_ACCENT_COLOR_PICKER_KEY,
    ),
    (
        "SETTINGS_UPDATE_LOCAL_PACKAGE_PICKER_KEY",
        SETTINGS_UPDATE_LOCAL_PACKAGE_PICKER_KEY,
    ),
    (
        "SETTINGS_UPDATE_LOCAL_SHA256_INPUT_KEY",
        SETTINGS_UPDATE_LOCAL_SHA256_INPUT_KEY,
    ),
    ("SETTINGS_SLIDER_CORNER_N_KEY", SETTINGS_SLIDER_CORNER_N_KEY),
    (
        "SETTINGS_BG_PICTURE_PICKER_KEY",
        SETTINGS_BG_PICTURE_PICKER_KEY,
    ),
    (
        "SETTINGS_BG_SLIDESHOW_PICKER_KEY",
        SETTINGS_BG_SLIDESHOW_PICKER_KEY,
    ),
    ("SETTINGS_BG_VIDEO_PICKER_KEY", SETTINGS_BG_VIDEO_PICKER_KEY),
    (
        "SETTINGS_SLIDER_BACKDROP_STRENGTH_KEY",
        SETTINGS_SLIDER_BACKDROP_STRENGTH_KEY,
    ),
    ("SETTINGS_CORNER_PREVIEW_KEY", SETTINGS_CORNER_PREVIEW_KEY),
    ("SETTINGS_SEARCH_DROPDOWN_KEY", SETTINGS_SEARCH_DROPDOWN_KEY),
    (
        "SETTINGS_SEARCH_HIT_COUNT_BADGE_KEY",
        SETTINGS_SEARCH_HIT_COUNT_BADGE_KEY,
    ),
    (
        "SETTINGS_SLIDER_OUTLINE_WIDTH_KEY",
        SETTINGS_SLIDER_OUTLINE_WIDTH_KEY,
    ),
    (
        "SETTINGS_SLIDER_OUTLINE_GAP_KEY",
        SETTINGS_SLIDER_OUTLINE_GAP_KEY,
    ),
    (
        "SETTINGS_SLIDER_LOADING_DELAY_KEY",
        SETTINGS_SLIDER_LOADING_DELAY_KEY,
    ),
    (
        "SETTINGS_SLIDER_TAB_FIXED_WIDTH_KEY",
        SETTINGS_SLIDER_TAB_FIXED_WIDTH_KEY,
    ),
    (
        "SETTINGS_BREADCRUMB_HEADER_KEY",
        SETTINGS_BREADCRUMB_HEADER_KEY,
    ),
    ("SETTINGS_PAGE_TRANSITION_KEY", SETTINGS_PAGE_TRANSITION_KEY),
    // 下拉选择框与主题卡片键
    ("SETTINGS_SELECT_THEME_KEY", SETTINGS_SELECT_THEME_KEY),
    ("SETTINGS_THEME_CARD_DARK_KEY", SETTINGS_THEME_CARD_DARK_KEY),
    (
        "SETTINGS_THEME_CARD_LIGHT_KEY",
        SETTINGS_THEME_CARD_LIGHT_KEY,
    ),
    (
        "SETTINGS_THEME_CARD_HIGH_CONTRAST_KEY",
        SETTINGS_THEME_CARD_HIGH_CONTRAST_KEY,
    ),
    (
        "SETTINGS_THEME_CARD_SYSTEM_KEY",
        SETTINGS_THEME_CARD_SYSTEM_KEY,
    ),
    ("SETTINGS_SELECT_BACKDROP_KEY", SETTINGS_SELECT_BACKDROP_KEY),
    (
        "SETTINGS_SELECT_ACCENT_MODE_KEY",
        SETTINGS_SELECT_ACCENT_MODE_KEY,
    ),
    ("SETTINGS_SELECT_BG_MODE_KEY", SETTINGS_SELECT_BG_MODE_KEY),
    (
        "SETTINGS_SELECT_PAGE_BG_MODE_KEY",
        SETTINGS_SELECT_PAGE_BG_MODE_KEY,
    ),
    ("SETTINGS_SELECT_BG_FIT_KEY", SETTINGS_SELECT_BG_FIT_KEY),
    (
        "SETTINGS_SELECT_BG_OPACITY_KEY",
        SETTINGS_SELECT_BG_OPACITY_KEY,
    ),
    ("SETTINGS_SELECT_BG_SCRIM_KEY", SETTINGS_SELECT_BG_SCRIM_KEY),
    (
        "SETTINGS_SELECT_SLIDESHOW_INTERVAL_KEY",
        SETTINGS_SELECT_SLIDESHOW_INTERVAL_KEY,
    ),
    ("SETTINGS_SELECT_UI_SCALE_KEY", SETTINGS_SELECT_UI_SCALE_KEY),
    ("SETTINGS_SELECT_UI_FONT_KEY", SETTINGS_SELECT_UI_FONT_KEY),
    (
        "SETTINGS_SELECT_MONO_FONT_KEY",
        SETTINGS_SELECT_MONO_FONT_KEY,
    ),
    (
        "SETTINGS_SELECT_FONT_SCALE_KEY",
        SETTINGS_SELECT_FONT_SCALE_KEY,
    ),
    ("SETTINGS_SELECT_LOCALE_KEY", SETTINGS_SELECT_LOCALE_KEY),
    (
        "SETTINGS_SELECT_ANIM_SPEED_KEY",
        SETTINGS_SELECT_ANIM_SPEED_KEY,
    ),
    (
        "SETTINGS_SELECT_REDUCED_MOTION_KEY",
        SETTINGS_SELECT_REDUCED_MOTION_KEY,
    ),
    (
        "SETTINGS_SELECT_NETWORK_PROFILE_KEY",
        SETTINGS_SELECT_NETWORK_PROFILE_KEY,
    ),
    (
        "SETTINGS_SELECT_PROXY_MODE_KEY",
        SETTINGS_SELECT_PROXY_MODE_KEY,
    ),
    (
        "SETTINGS_SELECT_PROXY_PROTOCOL_KEY",
        SETTINGS_SELECT_PROXY_PROTOCOL_KEY,
    ),
    (
        "SETTINGS_SELECT_NETWORK_TIMEOUT_KEY",
        SETTINGS_SELECT_NETWORK_TIMEOUT_KEY,
    ),
    (
        "SETTINGS_SELECT_UPDATE_CHANNEL_KEY",
        SETTINGS_SELECT_UPDATE_CHANNEL_KEY,
    ),
    (
        "SETTINGS_SELECT_SURFACE_STYLE_KEY",
        SETTINGS_SELECT_SURFACE_STYLE_KEY,
    ),
    ("SETTINGS_SELECT_BG_BLUR_KEY", SETTINGS_SELECT_BG_BLUR_KEY),
    (
        "SETTINGS_SELECT_WINDOW_CLOSE_KEY",
        SETTINGS_SELECT_WINDOW_CLOSE_KEY,
    ),
    (
        "SETTINGS_SELECT_DEVTOOLS_POLICY_KEY",
        SETTINGS_SELECT_DEVTOOLS_POLICY_KEY,
    ),
    (
        "SETTINGS_SELECT_CORNER_PRESET_KEY",
        SETTINGS_SELECT_CORNER_PRESET_KEY,
    ),
    (
        "SETTINGS_SELECT_CORNER_SCALE_KEY",
        SETTINGS_SELECT_CORNER_SCALE_KEY,
    ),
    (
        "SETTINGS_SELECT_MIRROR_ROUTING_KEY",
        SETTINGS_SELECT_MIRROR_ROUTING_KEY,
    ),
    (
        "SETTINGS_SELECT_MIRROR_PRESET_KEY",
        SETTINGS_SELECT_MIRROR_PRESET_KEY,
    ),
    (
        "SETTINGS_SELECT_DOWNLOAD_MODE_KEY",
        SETTINGS_SELECT_DOWNLOAD_MODE_KEY,
    ),
    (
        "SETTINGS_SELECT_DOWNLOAD_THREADS_KEY",
        SETTINGS_SELECT_DOWNLOAD_THREADS_KEY,
    ),
    (
        "SETTINGS_SELECT_FOCUS_POLICY_KEY",
        SETTINGS_SELECT_FOCUS_POLICY_KEY,
    ),
    (
        "SETTINGS_SELECT_DATE_TIME_REGION_KEY",
        SETTINGS_SELECT_DATE_TIME_REGION_KEY,
    ),
    (
        "SETTINGS_SELECT_DATE_FORMAT_KEY",
        SETTINGS_SELECT_DATE_FORMAT_KEY,
    ),
    (
        "SETTINGS_SELECT_CLOCK_FORMAT_KEY",
        SETTINGS_SELECT_CLOCK_FORMAT_KEY,
    ),
    (
        "SETTINGS_SELECT_SECONDS_DISPLAY_KEY",
        SETTINGS_SELECT_SECONDS_DISPLAY_KEY,
    ),
    (
        "SETTINGS_SELECT_TAB_WIDTH_MODE_KEY",
        SETTINGS_SELECT_TAB_WIDTH_MODE_KEY,
    ),
    (
        "SETTINGS_SELECT_BASE_FRAME_CAP_KEY",
        SETTINGS_SELECT_BASE_FRAME_CAP_KEY,
    ),
    (
        "SETTINGS_SELECT_INTERACTIVE_FRAME_CAP_KEY",
        SETTINGS_SELECT_INTERACTIVE_FRAME_CAP_KEY,
    ),
    (
        "SETTINGS_SELECT_PRESENT_SYNC_MODE_KEY",
        SETTINGS_SELECT_PRESENT_SYNC_MODE_KEY,
    ),
    (
        "SETTINGS_SELECT_UNFOCUSED_IDLE_FPS_KEY",
        SETTINGS_SELECT_UNFOCUSED_IDLE_FPS_KEY,
    ),
    (
        "SETTINGS_SELECT_OUTLINE_WIDTH_KEY",
        SETTINGS_SELECT_OUTLINE_WIDTH_KEY,
    ),
    (
        "SETTINGS_SELECT_OUTLINE_GAP_KEY",
        SETTINGS_SELECT_OUTLINE_GAP_KEY,
    ),
    // 动作按钮、折叠卡与开关键
    (
        "SETTINGS_MIRROR_RULES_LIST_KEY",
        SETTINGS_MIRROR_RULES_LIST_KEY,
    ),
    (
        "SETTINGS_MIRROR_UNDO_REMOVE_KEY",
        SETTINGS_MIRROR_UNDO_REMOVE_KEY,
    ),
    (
        "SETTINGS_PROMPT_CLEAR_ALL_KEY",
        SETTINGS_PROMPT_CLEAR_ALL_KEY,
    ),
    ("SETTINGS_DEVTOOLS_OPEN_KEY", SETTINGS_DEVTOOLS_OPEN_KEY),
    (
        "SETTINGS_INSTALL_ARTIFACT_REFRESH_KEY",
        SETTINGS_INSTALL_ARTIFACT_REFRESH_KEY,
    ),
    (
        "SETTINGS_INSTALL_ARTIFACT_APPLY_BATCH_KEY",
        SETTINGS_INSTALL_ARTIFACT_APPLY_BATCH_KEY,
    ),
    (
        "SETTINGS_INSTALL_ARTIFACT_DISCARD_PENDING_KEY",
        SETTINGS_INSTALL_ARTIFACT_DISCARD_PENDING_KEY,
    ),
    ("SETTINGS_EXPANDER_ACCENT_KEY", SETTINGS_EXPANDER_ACCENT_KEY),
    (
        "SETTINGS_NAV_DRAWER_TOGGLE_KEY",
        SETTINGS_NAV_DRAWER_TOGGLE_KEY,
    ),
    (
        "SETTINGS_NAV_DRAWER_SCRIM_KEY",
        SETTINGS_NAV_DRAWER_SCRIM_KEY,
    ),
    (
        "SETTINGS_EXPANDER_RELEASE_NOTES_KEY",
        SETTINGS_EXPANDER_RELEASE_NOTES_KEY,
    ),
    (
        "SETTINGS_EXPANDER_MANUAL_DOWNLOAD_KEY",
        SETTINGS_EXPANDER_MANUAL_DOWNLOAD_KEY,
    ),
    (
        "SETTINGS_EXPANDER_LOCAL_PACKAGE_KEY",
        SETTINGS_EXPANDER_LOCAL_PACKAGE_KEY,
    ),
    ("SETTINGS_EXPANDER_CORNER_KEY", SETTINGS_EXPANDER_CORNER_KEY),
    (
        "SETTINGS_EXPANDER_ANIMATIONS_KEY",
        SETTINGS_EXPANDER_ANIMATIONS_KEY,
    ),
    (
        "SETTINGS_EXPANDER_FRAME_PACING_KEY",
        SETTINGS_EXPANDER_FRAME_PACING_KEY,
    ),
    (
        "SETTINGS_EXPANDER_TYPOGRAPHY_KEY",
        SETTINGS_EXPANDER_TYPOGRAPHY_KEY,
    ),
    (
        "SETTINGS_SWITCH_LOW_LATENCY_INTERACTION_KEY",
        SETTINGS_SWITCH_LOW_LATENCY_INTERACTION_KEY,
    ),
    (
        "SETTINGS_SWITCH_ANIMATIONS_MASTER_KEY",
        SETTINGS_SWITCH_ANIMATIONS_MASTER_KEY,
    ),
    // 页头操作、SoftRestart 与确认弹窗键
    (
        "SETTINGS_PAGE_FOOTER_DIRTY_BADGE_KEY",
        SETTINGS_PAGE_FOOTER_DIRTY_BADGE_KEY,
    ),
    (
        "SETTINGS_PAGE_FOOTER_EXPORT_KEY",
        SETTINGS_PAGE_FOOTER_EXPORT_KEY,
    ),
    (
        "SETTINGS_PAGE_FOOTER_IMPORT_KEY",
        SETTINGS_PAGE_FOOTER_IMPORT_KEY,
    ),
    (
        "SETTINGS_PAGE_FOOTER_RESET_PAGE_KEY",
        SETTINGS_PAGE_FOOTER_RESET_PAGE_KEY,
    ),
    (
        "SETTINGS_PAGE_FOOTER_RESET_ALL_KEY",
        SETTINGS_PAGE_FOOTER_RESET_ALL_KEY,
    ),
    (
        "SETTINGS_SOFT_RESTART_NOW_KEY",
        SETTINGS_SOFT_RESTART_NOW_KEY,
    ),
    (
        "SETTINGS_SOFT_RESTART_LATER_KEY",
        SETTINGS_SOFT_RESTART_LATER_KEY,
    ),
    (
        "SETTINGS_SOFT_RESTART_REVERT_KEY",
        SETTINGS_SOFT_RESTART_REVERT_KEY,
    ),
    (
        "SETTINGS_SOFT_RESTART_DISMISS_APPLIED_KEY",
        SETTINGS_SOFT_RESTART_DISMISS_APPLIED_KEY,
    ),
    (
        "SETTINGS_SOFT_RESTART_DETAILS_TOGGLE_KEY",
        SETTINGS_SOFT_RESTART_DETAILS_TOGGLE_KEY,
    ),
    (
        "SETTINGS_UNKNOWN_FIELDS_DIALOG_KEY",
        SETTINGS_UNKNOWN_FIELDS_DIALOG_KEY,
    ),
    (
        "SETTINGS_UNKNOWN_FIELDS_ACK_KEY",
        SETTINGS_UNKNOWN_FIELDS_ACK_KEY,
    ),
    (
        "SETTINGS_RESET_CONFIRM_DIALOG_KEY",
        SETTINGS_RESET_CONFIRM_DIALOG_KEY,
    ),
    (
        "SETTINGS_RESET_CONFIRM_OK_KEY",
        SETTINGS_RESET_CONFIRM_OK_KEY,
    ),
    (
        "SETTINGS_RESET_CONFIRM_CANCEL_KEY",
        SETTINGS_RESET_CONFIRM_CANCEL_KEY,
    ),
    (
        "SETTINGS_MCP_UI_CONTROL_DIALOG_KEY",
        SETTINGS_MCP_UI_CONTROL_DIALOG_KEY,
    ),
    (
        "SETTINGS_MCP_UI_CONTROL_OK_KEY",
        SETTINGS_MCP_UI_CONTROL_OK_KEY,
    ),
    (
        "SETTINGS_MCP_UI_CONTROL_CANCEL_KEY",
        SETTINGS_MCP_UI_CONTROL_CANCEL_KEY,
    ),
    (
        "SETTINGS_MCP_REMOTE_DIALOG_KEY",
        SETTINGS_MCP_REMOTE_DIALOG_KEY,
    ),
    ("SETTINGS_MCP_REMOTE_OK_KEY", SETTINGS_MCP_REMOTE_OK_KEY),
    (
        "SETTINGS_MCP_REMOTE_CANCEL_KEY",
        SETTINGS_MCP_REMOTE_CANCEL_KEY,
    ),
    (
        "SETTINGS_SHORTCUTS_CONFLICT_DIALOG_KEY",
        SETTINGS_SHORTCUTS_CONFLICT_DIALOG_KEY,
    ),
    (
        "SETTINGS_SHORTCUTS_CONFLICT_OK_KEY",
        SETTINGS_SHORTCUTS_CONFLICT_OK_KEY,
    ),
    (
        "SETTINGS_SHORTCUTS_CONFLICT_CANCEL_KEY",
        SETTINGS_SHORTCUTS_CONFLICT_CANCEL_KEY,
    ),
    (
        "SETTINGS_SHORTCUTS_RESET_DIALOG_KEY",
        SETTINGS_SHORTCUTS_RESET_DIALOG_KEY,
    ),
    (
        "SETTINGS_SHORTCUTS_RESET_OK_KEY",
        SETTINGS_SHORTCUTS_RESET_OK_KEY,
    ),
    (
        "SETTINGS_SHORTCUTS_RESET_CANCEL_KEY",
        SETTINGS_SHORTCUTS_RESET_CANCEL_KEY,
    ),
    (
        "SETTINGS_STORAGE_MIGRATION_DIALOG_KEY",
        SETTINGS_STORAGE_MIGRATION_DIALOG_KEY,
    ),
    (
        "SETTINGS_STORAGE_MIGRATION_OK_KEY",
        SETTINGS_STORAGE_MIGRATION_OK_KEY,
    ),
    (
        "SETTINGS_STORAGE_MIGRATION_CANCEL_KEY",
        SETTINGS_STORAGE_MIGRATION_CANCEL_KEY,
    ),
    // 存储、快捷键与 MCP 输入框键
    (
        "SETTINGS_STORAGE_CACHE_DIR_INPUT_KEY",
        SETTINGS_STORAGE_CACHE_DIR_INPUT_KEY,
    ),
    (
        "SETTINGS_STORAGE_CUSTOM_ROOT_INPUT_KEY",
        SETTINGS_STORAGE_CUSTOM_ROOT_INPUT_KEY,
    ),
    (
        "SETTINGS_SHORTCUTS_SEARCH_INPUT_KEY",
        SETTINGS_SHORTCUTS_SEARCH_INPUT_KEY,
    ),
    (
        "SETTINGS_MCP_BIND_HOST_INPUT_KEY",
        SETTINGS_MCP_BIND_HOST_INPUT_KEY,
    ),
    ("SETTINGS_MCP_PORT_INPUT_KEY", SETTINGS_MCP_PORT_INPUT_KEY),
    (
        "SETTINGS_MCP_ALLOWED_HOSTS_INPUT_KEY",
        SETTINGS_MCP_ALLOWED_HOSTS_INPUT_KEY,
    ),
    (
        "SETTINGS_MCP_ALLOWED_ORIGINS_INPUT_KEY",
        SETTINGS_MCP_ALLOWED_ORIGINS_INPUT_KEY,
    ),
];

/// 验证全部 `SETTINGS_*_KEY` 常量拥有全局唯一的 `u64` 键值，且无重复常量名。
#[test]
fn settings_key_constants_are_globally_unique() {
    let mut seen_values: HashMap<u64, &str> = HashMap::with_capacity(ALL_SETTINGS_KEYS.len());
    let mut seen_names: HashMap<&str, u64> = HashMap::with_capacity(ALL_SETTINGS_KEYS.len());

    for &(name, value) in ALL_SETTINGS_KEYS {
        if let Some(prev_val) = seen_names.insert(name, value) {
            panic!(
                "duplicate constant entry in ALL_SETTINGS_KEYS: {name} (0x{prev_val:016X} and 0x{value:016X})"
            );
        }
        if let Some(prev_name) = seen_values.insert(value, name) {
            panic!(
                "duplicate SETTINGS_*_KEY value 0x{value:016X}: {prev_name} collides with {name}"
            );
        }
    }

    assert_eq!(seen_values.len(), ALL_SETTINGS_KEYS.len());
}

/// 验证帧率与呈现调度全部 UI 预设档位经 `sanitize_frame_pacing_config` 规范化后严格保持不变。
#[test]
fn frame_pacing_presets_are_idempotent_under_sanitize() {
    for &preset in &BASE_FRAME_RATE_CAP_PRESETS {
        let input = FramePacingConfig {
            base_cap: preset,
            ..FramePacingConfig::default()
        };
        let sanitized = sanitize_frame_pacing_config(input);
        assert_eq!(
            sanitized.base_cap, preset,
            "BASE_FRAME_RATE_CAP_PRESETS entry {preset:?} was silently altered by sanitize_frame_pacing_config"
        );
    }

    for &preset in &INTERACTIVE_FRAME_RATE_CAP_PRESETS {
        let input = FramePacingConfig {
            interactive_cap: preset,
            ..FramePacingConfig::default()
        };
        let sanitized = sanitize_frame_pacing_config(input);
        assert_eq!(
            sanitized.interactive_cap, preset,
            "INTERACTIVE_FRAME_RATE_CAP_PRESETS entry {preset:?} was silently altered by sanitize_frame_pacing_config"
        );
    }

    for &preset in &PRESENT_SYNC_MODE_PRESETS {
        let input = FramePacingConfig {
            present_sync_mode: preset,
            ..FramePacingConfig::default()
        };
        let sanitized = sanitize_frame_pacing_config(input);
        assert_eq!(
            sanitized.present_sync_mode, preset,
            "PRESENT_SYNC_MODE_PRESETS entry {preset:?} was silently altered by sanitize_frame_pacing_config"
        );
    }

    for &preset in &UNFOCUSED_IDLE_FPS_PRESETS {
        let input = FramePacingConfig {
            unfocused_idle_fps: preset,
            ..FramePacingConfig::default()
        };
        let sanitized = sanitize_frame_pacing_config(input);
        assert_eq!(
            sanitized.unfocused_idle_fps, preset,
            "UNFOCUSED_IDLE_FPS_PRESETS entry {preset:?} was silently altered by sanitize_frame_pacing_config"
        );
    }
}

/// 验证其余 UI 预设数组与对应规范化/钳制读写器之间的幂等性，防止界面暴露被静默钳制的死选项。
#[test]
fn ui_presets_are_idempotent_under_normalizers() {
    // 网络超时预设 <-> ProxySettingsView::clamped_timeout_secs
    for &preset in &NETWORK_TIMEOUT_PRESETS {
        let proxy = ProxySettingsView {
            timeout_secs: preset,
            ..ProxySettingsView::default()
        };
        assert_eq!(
            proxy.clamped_timeout_secs(),
            preset,
            "NETWORK_TIMEOUT_PRESETS entry {preset} was clamped by clamped_timeout_secs"
        );
    }

    // 外框主宽度与外扩贴合间距预设 <-> OutlineFocusSettings::clamped_*
    for &preset in &OUTLINE_PRIMARY_WIDTH_PRESETS {
        let outline = OutlineFocusSettings {
            primary_width: preset,
            ..OutlineFocusSettings::default()
        };
        assert_eq!(
            outline.clamped_primary_width().to_bits(),
            preset.to_bits(),
            "OUTLINE_PRIMARY_WIDTH_PRESETS entry {preset} was clamped by clamped_primary_width"
        );
    }

    for &preset in &OUTLINE_OUTSET_GAP_PRESETS {
        let outline = OutlineFocusSettings {
            outset_gap: preset,
            ..OutlineFocusSettings::default()
        };
        assert_eq!(
            outline.clamped_outset_gap().to_bits(),
            preset.to_bits(),
            "OUTLINE_OUTSET_GAP_PRESETS entry {preset} was clamped by clamped_outset_gap"
        );
    }

    // 界面缩放预设（快捷档与下拉档） <-> store_clamped_ui_scale
    for &preset in UI_SCALE_PRESETS
        .iter()
        .chain(UI_SCALE_DROPDOWN_PRESETS.iter())
    {
        let mut store = SettingsStore::default();
        let _ = store.update_builtin(BuiltinModuleId::Display, |b| {
            b.display.ui_scale = preset;
        });
        assert_eq!(
            store_clamped_ui_scale(&store).to_bits(),
            preset.to_bits(),
            "UI_SCALE preset {preset} was clamped by store_clamped_ui_scale"
        );
    }

    // 背景不透明度、模糊、薄纱与幻灯片间隔预设 <-> store_set_background_settings / store_background_settings
    for &preset in &BG_OPACITY_PRESETS {
        let mut store = SettingsStore::default();
        let bg = BackgroundSettings {
            opacity: preset,
            ..BackgroundSettings::default()
        };
        store_set_background_settings(&mut store, &bg);
        assert_eq!(
            store_background_settings(&store).opacity.to_bits(),
            preset.to_bits(),
            "BG_OPACITY_PRESETS entry {preset} changed across store round-trip"
        );
    }

    for &preset in &BG_BLUR_PRESETS {
        let mut store = SettingsStore::default();
        let bg = BackgroundSettings {
            blur_strength: preset,
            ..BackgroundSettings::default()
        };
        store_set_background_settings(&mut store, &bg);
        assert_eq!(
            store_background_settings(&store).blur_strength.to_bits(),
            preset.to_bits(),
            "BG_BLUR_PRESETS entry {preset} changed across store round-trip"
        );
    }

    for &preset in &BG_SCRIM_PRESETS {
        let mut store = SettingsStore::default();
        let bg = BackgroundSettings {
            scrim_strength: preset,
            ..BackgroundSettings::default()
        };
        store_set_background_settings(&mut store, &bg);
        assert_eq!(
            store_background_settings(&store).scrim_strength.to_bits(),
            preset.to_bits(),
            "BG_SCRIM_PRESETS entry {preset} changed across store round-trip"
        );
    }

    for &(secs, _label) in &SLIDESHOW_INTERVAL_PRESETS {
        let mut store = SettingsStore::default();
        let bg = BackgroundSettings {
            slideshow_interval_secs: secs,
            ..BackgroundSettings::default()
        };
        store_set_background_settings(&mut store, &bg);
        assert_eq!(
            store_background_settings(&store).slideshow_interval_secs,
            secs,
            "SLIDESHOW_INTERVAL_PRESETS entry {secs} changed across store round-trip"
        );
    }

    // 字体族与文字缩放预设 <-> store_set_font_settings / store_font_settings
    for &preset in &FONT_SCALE_PRESETS {
        let mut store = SettingsStore::default();
        let font = FontSettings {
            font_scale: preset,
            ..FontSettings::default()
        };
        store_set_font_settings(&mut store, &font);
        assert_eq!(
            store_font_settings(&store).font_scale.to_bits(),
            preset.to_bits(),
            "FONT_SCALE_PRESETS entry {preset} changed across store round-trip"
        );
    }

    for &preset in &UI_FONT_PRESETS {
        let mut store = SettingsStore::default();
        let font = FontSettings {
            ui_font_family: preset.map(str::to_owned),
            ..FontSettings::default()
        };
        store_set_font_settings(&mut store, &font);
        assert_eq!(
            store_font_settings(&store).ui_font_family.as_deref(),
            preset,
            "UI_FONT_PRESETS entry {preset:?} changed across store round-trip"
        );
    }

    for &preset in &MONO_FONT_PRESETS {
        let mut store = SettingsStore::default();
        let font = FontSettings {
            mono_font_family: preset.map(str::to_owned),
            ..FontSettings::default()
        };
        store_set_font_settings(&mut store, &font);
        assert_eq!(
            store_font_settings(&store).mono_font_family.as_deref(),
            preset,
            "MONO_FONT_PRESETS entry {preset:?} changed across store round-trip"
        );
    }

    // 动画速度预设 <-> store_set_motion_settings / store_motion_settings
    for &preset in &ANIMATION_SPEED_PRESETS {
        let mut store = SettingsStore::default();
        let motion = MotionSettings {
            animation_speed: preset,
            ..MotionSettings::default()
        };
        store_set_motion_settings(&mut store, &motion);
        assert_eq!(
            store_motion_settings(&store).animation_speed.to_bits(),
            preset.to_bits(),
            "ANIMATION_SPEED_PRESETS entry {preset} changed across store round-trip"
        );
    }

    // 后景效果强度典型档位 <-> sanitize_backdrop_strength
    for &strength in &[0.0_f32, 0.25, 0.5, 0.75, 1.0] {
        assert_eq!(
            sanitize_backdrop_strength(strength).to_bits(),
            strength.to_bits(),
            "backdrop strength {strength} was altered by sanitize_backdrop_strength"
        );
    }
}
