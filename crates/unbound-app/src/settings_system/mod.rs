//! 模块化设置系统核心引擎。
//!
//! 将设置数据状态（[`state`]）、模块注册与扩展契约（[`module`]）、内置双语全局搜索
//! （[`search`]）、强类型事件流与视图状态（[`event`]）以及内置本地化文案表（[`i18n`]）
//! 组织为高内聚、零磁盘 I/O 的纯内存引擎，供设置渲染层与宿主应用直接组装复用。

pub mod event;
pub mod i18n;
pub mod module;
pub mod search;
pub mod state;
pub mod view;

#[cfg(test)]
mod tests;

pub use event::{
    CONTENT_SCROLL_PERSIST_KEY, DEFAULT_EXPANDED_SECTIONS, NAV_SCROLL_PERSIST_KEY, SettingsEvent,
    SettingsViewState, apply_event, apply_settings_to_context,
};
pub use i18n::SettingsStrings;
pub use module::{
    BuiltinSettingsModule, LocaleOption, SettingsItemMeta, SettingsModuleDescriptor,
    SettingsModuleId, SettingsRegistry,
};
pub use search::{SettingsSearchHit, SettingsSearchIndex};
pub use state::{
    AccentMode, AppearanceSettings, BackdropPreferenceKind, DEFAULT_FALLBACK_ACCENT_RGB,
    DEFAULT_LOCALE_TAG, DisplaySettings, LanguageSettings, MAX_RECENT_ACCENT_COLORS, SettingsState,
};
pub use view::{
    ANIMATION_SPEED_PRESETS, BG_OPACITY_PRESETS, BG_SCRIM_PRESETS,
    DEFAULT_SETTINGS_MAX_SEARCH_RESULTS, DEFAULT_SETTINGS_SIDEBAR_WIDTH, FONT_SCALE_PRESETS,
    MONO_FONT_PRESETS, NoopSettingsHooks, SETTINGS_ACCENT_HEX_INPUT_KEY, SETTINGS_BG_HEX_INPUT_KEY,
    SETTINGS_SEARCH_INPUT_KEY, SLIDESHOW_INTERVAL_PRESETS, SettingsActionDecoder,
    SettingsRenderHooks, SettingsViewConfig, UI_FONT_PRESETS, UI_SCALE_DROPDOWN_PRESETS,
    UI_SCALE_PRESETS, decode_action_key, encode_action_key, format_hex_rgb, parse_hex_rgb,
    render_builtin_module_cards, render_settings_view,
};
