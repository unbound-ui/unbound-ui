//! `unbound-ui` 门面层统一设置中心导出与可选 JSON 持久化适配器。
//!
//! 严格遵循 ADR-0062 与 ADR-0114 分层红线：
//! - 核心引擎与唯一声明式设置中心入口（[`render_settings_view`] / [`SettingsViewBuilderExt`]）
//!   保持纯内存、零磁盘 I/O；
//! - 本模块在门面层提供完全可选的 [`JsonSettingsStore`] 文件持久化适配器（原子临时文件替换，
//!   缺失或损坏时安全回退默认配置，绝不 panic）以及 [`apply_settings_to_facade_context`] 同步辅助。

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

pub use unbound_app::i18n::Locale;
pub use unbound_app::settings::{
    SettingsCard, SettingsCardDensity, SettingsCardGroup, SettingsCardIconPolicy,
    SettingsExpandableListItem, SettingsExpanderBody, SettingsHeroHeader, SettingsIconSlot,
    SettingsIconSlotWidget, SettingsListItemCard, SettingsListToolbar, SettingsPage,
    SettingsSection, SettingsUpdateHero, format_settings_metadata,
};
pub use unbound_settings::{
    ANIMATION_SPEED_PRESETS, AccentMode, AppearanceSettings, BG_BLUR_PRESETS, BG_OPACITY_PRESETS,
    BG_SCRIM_PRESETS, BackdropPreferenceKind, BuiltinSettingsModule, CONTENT_SCROLL_PERSIST_KEY,
    DEFAULT_BACKDROP_STRENGTH, DEFAULT_EXPANDED_SECTIONS, DEFAULT_FALLBACK_ACCENT_RGB,
    DEFAULT_LOCALE_TAG, DEFAULT_NETWORK_TIMEOUT_SECS, DEFAULT_SETTINGS_MAX_SEARCH_RESULTS,
    DEFAULT_SETTINGS_SIDEBAR_WIDTH, DevToolsPolicy, DisplaySettings, FONT_SCALE_PRESETS,
    FULL_PAGE_SEARCH_SCROLL_PERSIST_KEY, LanguageSettings, LocaleOption, LocalizedText,
    MAX_NETWORK_TIMEOUT_SECS, MAX_RECENT_ACCENT_COLORS, MIN_NETWORK_TIMEOUT_SECS,
    MONO_FONT_PRESETS, MirrorProbeStatus, MirrorRewriteMode, MirrorRoutingMode, MirrorRuleView,
    NARROW_SETTINGS_SIDEBAR_WIDTH, NAV_SCROLL_PERSIST_KEY, NETWORK_TIMEOUT_PRESETS,
    NetworkProfileMode, NetworkSettingsState, NoopSettingsHooks, PROMPT_ACTION_ASK,
    PROMPT_ACTION_WINDOW_CLOSE_EXIT, PROMPT_ACTION_WINDOW_CLOSE_MINIMIZE_TO_TRAY,
    PROMPT_ID_WINDOW_CLOSE, PreviewBackdropVisual, PromptActionOption, PromptDecisionError,
    PromptDecisionRecord, PromptDecisionRegistry, PromptDecisionStore, PromptDescriptor,
    PromptDisplayPlacement, PromptSuppressionScope, PromptsAndBehaviorSettings, ProxyMode,
    ProxyProtocol, ProxySettingsView, ReleaseNotesGroup, SETTINGS_ACCENT_COLOR_PICKER_KEY,
    SETTINGS_ACCENT_HEX_INPUT_KEY, SETTINGS_BG_HEX_INPUT_KEY, SETTINGS_BG_PICTURE_PICKER_KEY,
    SETTINGS_BG_SLIDESHOW_PICKER_KEY, SETTINGS_BG_VIDEO_PICKER_KEY, SETTINGS_BREADCRUMB_HEADER_KEY,
    SETTINGS_DEVTOOLS_OPEN_KEY, SETTINGS_EXPANDER_CORNER_KEY,
    SETTINGS_EXPANDER_MANUAL_DOWNLOAD_KEY, SETTINGS_EXPANDER_RELEASE_NOTES_KEY,
    SETTINGS_PAGE_TRANSITION_KEY, SETTINGS_PROMPT_CLEAR_ALL_KEY, SETTINGS_PROXY_BYPASS_INPUT_KEY,
    SETTINGS_PROXY_HOST_INPUT_KEY, SETTINGS_PROXY_PORT_INPUT_KEY, SETTINGS_SEARCH_DROPDOWN_KEY,
    SETTINGS_SEARCH_HIT_COUNT_BADGE_KEY, SETTINGS_SEARCH_INPUT_KEY, SETTINGS_SELECT_BACKDROP_KEY,
    SETTINGS_SELECT_BG_BLUR_KEY, SETTINGS_SELECT_CORNER_PRESET_KEY,
    SETTINGS_SELECT_CORNER_SCALE_KEY, SETTINGS_SELECT_DEVTOOLS_POLICY_KEY,
    SETTINGS_SELECT_MIRROR_ROUTING_KEY, SETTINGS_SELECT_NETWORK_PROFILE_KEY,
    SETTINGS_SELECT_NETWORK_TIMEOUT_KEY, SETTINGS_SELECT_PROXY_MODE_KEY,
    SETTINGS_SELECT_PROXY_PROTOCOL_KEY, SETTINGS_SELECT_SURFACE_STYLE_KEY,
    SETTINGS_SELECT_UPDATE_CHANNEL_KEY, SETTINGS_SELECT_WINDOW_CLOSE_KEY,
    SETTINGS_SIDEBAR_NARROW_WIDTH_BREAKPOINT, SETTINGS_SLIDER_BACKDROP_STRENGTH_KEY,
    SETTINGS_SLIDER_CORNER_N_KEY, SETTINGS_THEME_CARD_DARK_KEY,
    SETTINGS_THEME_CARD_HIGH_CONTRAST_KEY, SETTINGS_THEME_CARD_LIGHT_KEY,
    SETTINGS_THEME_CARD_SYSTEM_KEY, SETTINGS_UPDATE_LOCAL_PACKAGE_PICKER_KEY,
    SETTINGS_UPDATE_LOCAL_SHA256_INPUT_KEY, SLIDESHOW_INTERVAL_PRESETS, SettingsActionDecoder,
    SettingsBadge, SettingsEvent, SettingsExtensionSlot, SettingsItemMeta, SettingsKeyOutcome,
    SettingsModuleDescriptor, SettingsModuleId, SettingsModuleKind, SettingsModulePlacement,
    SettingsRegistry, SettingsRenderHooks, SettingsSearchHit, SettingsSearchIndex,
    SettingsSearchResultMode, SettingsSidebarSurface, SettingsState, SettingsStrings,
    SettingsViewBuilderExt, SettingsViewConfig, SettingsViewState, UI_FONT_PRESETS,
    UI_SCALE_DROPDOWN_PRESETS, UI_SCALE_PRESETS, UpdateChannel, UpdateDeltaSummary,
    UpdateDownloadLinks, UpdateInstallCapability, UpdatePhaseState, UpdateSettingsState,
    UpdateVerificationLevel, apply_event, apply_settings_to_context,
    backdrop_preference_to_window_backdrop, decode_action_key, encode_action_key, format_hex_rgb,
    mirror_rule_section_key, parse_hex_rgb, render_settings_preview_card, render_settings_view,
    render_theme_preview_card_selector, sanitize_backdrop_strength, sanitize_release_notes_groups,
    sanitize_release_notes_line, sanitize_release_notes_markdown,
    settings_mirror_rule_expander_key, settings_prompt_decision_clear_key,
    settings_prompt_decision_select_key, window_close_prompt_descriptor,
};
pub use unbound_theme::{
    AccentBrand, BackgroundFit, BackgroundMode, BackgroundSettings, CornerContext, CornerOverride,
    CornerPreset, CornerRadiusScale, CornerRole, CornerSettings, DEFAULT_BACKGROUND_BLUR_STRENGTH,
    FontSettings, MAX_BACKGROUND_BLUR_RADIUS, MotionSettings, ReducedMotionMode, ResolvedCorner,
    SurfaceOverride, SurfaceRecipe, SurfaceRole, SurfaceStyle, ThemePreference,
    WIN11_ACCENT_PALETTE, WIN11_SOLID_BACKGROUND_PALETTE, WindowCornerTier, background_blur_radius,
    compute_readability_scrim, compute_readability_scrim_for_surface,
    resolve_effective_backdrop_preference,
};
pub use unbound_widgets::{
    CORNER_PREVIEW_HEIGHT, CORNER_PREVIEW_WIDTH, CornerPreviewDesc, SettingsPreviewCardDesc,
    ThemeModeToggleDesc, emit_corner_preview, emit_settings_preview_card, emit_theme_mode_toggle,
};

use crate::app::{AppContext, BackdropPreference};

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

    /// 从磁盘读取并反序列化 [`SettingsState`]；若文件不存在、无法读取或 JSON 损坏，
    /// 安全回退至 [`SettingsState::default`]，绝不 panic。
    #[must_use]
    pub fn load_or_default(&self) -> SettingsState {
        let Ok(raw) = fs::read_to_string(&self.path) else {
            return SettingsState::default();
        };
        serde_json::from_str::<SettingsState>(&raw).unwrap_or_default()
    }

    /// 将 [`SettingsState`] 以美化 JSON 格式原子写入磁盘（先写同目录临时文件再 `rename`，避免半写损坏）。
    ///
    /// # Errors
    /// 创建父目录、序列化、写临时文件或原子重命名失败时返回对应 [`io::Error`]。
    pub fn save(&self, state: &SettingsState) -> io::Result<()> {
        if let Some(parent) = self.path.parent() {
            if !parent.as_os_str().is_empty() {
                fs::create_dir_all(parent)?;
            }
        }
        let encoded = serde_json::to_string_pretty(state)
            .map_err(|err| io::Error::new(io::ErrorKind::InvalidData, err))?;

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

/// 将 [`SettingsState`] 中的主题、表面材质、圆角、有效窗口后景材质、后景效果强度与界面缩放
/// 统一同步至门面 [`AppContext`]（非 `FollowDesktop` 或高对比度下自动挂起窗口后景，不篡改持久化值）。
pub fn apply_settings_to_facade_context(
    state: &SettingsState,
    ctx: &mut AppContext,
    system_dark: bool,
) {
    let effective_theme = state.effective_theme_kind(system_dark);
    ctx.set_theme(effective_theme);
    ctx.set_surface_style(state.appearance.surface_style);
    ctx.set_corner_settings(state.appearance.corner);
    let target_backdrop =
        state.effective_window_backdrop(effective_theme, ctx.transparency_enabled());
    ctx.set_backdrop(BackdropPreference::from_window_backdrop(Some(
        target_backdrop,
    )));
    ctx.set_backdrop_strength(state.appearance.effective_backdrop_strength());
    let _ = ctx.set_ui_scale(state.display.clamped_ui_scale());
}

#[cfg(test)]
mod tests {
    use std::fs;

    use unbound_math::Vec2;
    use unbound_platform::WindowBackdropMaterial;
    use unbound_theme::{BackdropPreferenceKind, BackgroundMode, ThemePreference};

    use super::{JsonSettingsStore, SettingsState, apply_settings_to_facade_context};
    use crate::app::{AppConfig, AppContext, BackdropPreference, FacadeAppAdapter, UnboundApp};
    use crate::canvas::UiCanvas;

    #[test]
    fn json_settings_store_falls_back_on_missing_and_corrupt_and_roundtrips() {
        let dir =
            std::env::temp_dir().join(format!("unbound_ui_settings_test_{}", std::process::id()));
        let path = dir.join("settings.json");
        let _ = fs::remove_dir_all(&dir);

        let store = JsonSettingsStore::new(&path);
        assert_eq!(store.load_or_default(), SettingsState::default());

        let mut custom = SettingsState::default();
        custom.appearance.theme = ThemePreference::Light;
        custom.display.ui_scale = 1.5;
        custom.language.locale_tag = "zh-CN".to_owned();

        assert!(store.save(&custom).is_ok());
        assert_eq!(store.load_or_default(), custom);

        // 损坏 JSON 时必须安全回退默认值而非 panic。
        assert!(fs::write(&path, "{ invalid json").is_ok());
        assert_eq!(store.load_or_default(), SettingsState::default());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn apply_settings_to_facade_context_syncs_backdrop_material_and_strength() {
        let mut state = SettingsState::default();
        state.background.mode = BackgroundMode::FollowDesktop;
        state.appearance.theme = ThemePreference::Dark;
        state.appearance.backdrop = BackdropPreferenceKind::Acrylic;
        state.appearance.backdrop_strength = 0.42;

        struct SettingsSyncApp {
            state: SettingsState,
            synced: bool,
        }
        impl UnboundApp for SettingsSyncApp {
            fn title(&self) -> &str {
                "SettingsSync"
            }
            fn on_pointer_move(&mut self, ctx: &mut AppContext, _x: f32, _y: f32) {
                if !self.synced {
                    self.synced = true;
                    apply_settings_to_facade_context(&self.state, ctx, true);
                }
            }
            fn draw(&mut self, _ctx: &AppContext, _canvas: &mut UiCanvas<'_>) {}
        }

        let adapter = FacadeAppAdapter::new(
            AppConfig::default(),
            SettingsSyncApp {
                state,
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
}
