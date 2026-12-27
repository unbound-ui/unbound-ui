use std::sync::atomic::{AtomicU64, Ordering};

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use unbound_app::prompt_decisions::{
    PROMPT_ACTION_WINDOW_CLOSE_EXIT, PROMPT_ACTION_WINDOW_CLOSE_MINIMIZE_TO_TRAY,
    PROMPT_ID_WINDOW_CLOSE, PromptDecisionStore, PromptSuppressionScope,
};
use unbound_app::{DevToolsPolicy, DragGuardConfig, DragGuardPreset};
use unbound_i18n::{Locale, LocalizedText};
use unbound_input::FocusVisualPolicy;
use unbound_math::color::Color;
use unbound_math::corner::{CORNER_N_MAX, CORNER_N_MIN, CORNER_N_ROUND};
use unbound_platform::{FramePacingConfig, FrameRateCap, InteractiveFrameRateCap, MIN_FPS_LIMIT};
use unbound_settings_core::{
    AccentSource, BackgroundFit as CoreBackgroundFit, BackgroundMode as CoreBackgroundMode,
    BackgroundSource as CoreBackgroundSource, BuiltinModuleId, ClockFormat as CoreClockFormat,
    CornerPreset as CoreCornerPreset, DEFAULT_DOWNLOAD_MANUAL_THREADS,
    DateTimeRegionPolicy as CoreDateTimeRegionPolicy, DevToolsAccessPolicy, DragGuardPresetSetting,
    DragGuardSettings, FocusRingPolicy, LiveMotionDimension as CoreLiveMotionDimension,
    LiveMotionSection as CoreLiveMotionSection, MAX_DOWNLOAD_THREADS,
    MIN_DOWNLOAD_ADAPTIVE_MAX_THREADS, MIN_DOWNLOAD_MANUAL_THREADS, MirrorRule,
    PageBackgroundMode as CorePageBackgroundMode, ReducedMotionPolicy,
    SecondsDisplay as CoreSecondsDisplay, SettingsStore, SurfaceStyle as CoreSurfaceStyle,
    ThemeMode, WindowClosePolicy,
};
pub use unbound_settings_core::{
    DownloadConcurrencyMode, NetworkProfileMode, ProxyMode, ProxyProtocol, UpdateChannel,
};
use unbound_theme::{
    AccentBrand, BackgroundFit, BackgroundMode, BackgroundSettings, BackgroundSource, CornerPreset,
    CornerRadiusScale, CornerSettings, DEFAULT_LOADING_FEEDBACK_DELAY_MS,
    DEFAULT_LOADING_FEEDBACK_MIN_VISIBLE_MS, DEFAULT_OUTLINE_OUTSET_GAP,
    DEFAULT_OUTLINE_PRIMARY_WIDTH, DateFormatPreference, DateTimeFormatSettings,
    DateTimeRegionPolicy, FontSettings, LiveMotionDimension, LiveMotionSettings,
    LoadingFeedbackSettings, MAX_APP_ZOOM, MIN_APP_ZOOM, MotionCategorySettingsMap, MotionSettings,
    OutlineMetrics, OutlineSettings, ReducedMotionMode, SurfaceStyle, TabSizingSettings, ThemeKind,
    ThemePreference, TimeClockPreference, TimeSecondsPreference, normalize_live_motion_preset_id,
};

pub use super::install_artifacts::{
    BUILTIN_ARTIFACT_KEY_DESKTOP_SHORTCUT, BUILTIN_ARTIFACT_KEY_FILE_ASSOCIATIONS,
    BUILTIN_ARTIFACT_KEY_PATH_ENTRY, BUILTIN_ARTIFACT_KEY_START_MENU_SHORTCUT,
    DEFAULT_LINUX_READONLY_COMMAND_HINT, INSTALL_ARTIFACTS_REFRESH_DEBOUNCE_MS,
    InstallArtifactAction, InstallArtifactCategory, InstallArtifactDescriptor, InstallArtifactKind,
    InstallArtifactOperation, InstallArtifactStatus, InstallArtifactsPhase, InstallArtifactsState,
    InstallArtifactsStrings, InstallScope, builtin_artifact_localized_description,
    builtin_artifact_localized_label, resolve_builtin_artifact_i18n,
};
pub use unbound_app::{DEFAULT_BACKDROP_STRENGTH, sanitize_backdrop_strength};
pub use unbound_settings_core::BackdropPreference;
pub use unbound_theme::{PageBackgroundMode, resolve_page_transparent_background};

pub const MAX_RECENT_ACCENT_COLORS: usize = 6;

pub const DEFAULT_LOCALE_TAG: &str = unbound_app::i18n::AUTO_LOCALE_TAG;

pub const DEFAULT_FALLBACK_ACCENT_RGB: u32 = 0x00_78D4;

pub const MIN_NETWORK_TIMEOUT_SECS: u16 = 5;

pub const MAX_NETWORK_TIMEOUT_SECS: u16 = 300;

pub const DEFAULT_NETWORK_TIMEOUT_SECS: u16 = 30;

const RGB24_MASK: u32 = 0x00FF_FFFF;

pub const UI_APPEARANCE_EXT_NAMESPACE: &str = "_ui_appearance";
pub const UI_BACKGROUND_EXT_NAMESPACE: &str = "_ui_background";
pub const UI_PROMPTS_EXT_NAMESPACE: &str = "_ui_prompts";

static DESERIALIZE_ERROR_COUNT: AtomicU64 = AtomicU64::new(0);

#[must_use]
pub fn settings_deserialize_error_count() -> u64 {
    DESERIALIZE_ERROR_COUNT.load(Ordering::Relaxed)
}

pub fn reset_settings_deserialize_error_count() {
    DESERIALIZE_ERROR_COUNT.store(0, Ordering::Relaxed);
}

fn record_deserialize_error(setting_key: &str, field: Option<&str>, error: &str) {
    DESERIALIZE_ERROR_COUNT.fetch_add(1, Ordering::Relaxed);
    match field {
        Some(field_name) => {
            tracing::warn!(
                setting_key,
                field = field_name,
                error,
                "settings field deserialization failed; falling back to default value"
            );
        }
        None => {
            tracing::warn!(
                setting_key,
                error,
                "settings value deserialization failed; falling back to default value"
            );
        }
    }
}

fn decode_json_field<T: DeserializeOwned>(
    map: &serde_json::Map<String, serde_json::Value>,
    setting_key: &str,
    field: &str,
    default: T,
) -> T {
    match map.get(field) {
        None => default,
        Some(val) => match serde_json::from_value::<T>(val.clone()) {
            Ok(parsed) => parsed,
            Err(err) => {
                record_deserialize_error(setting_key, Some(field), &err.to_string());
                default
            }
        },
    }
}

mod accent_brand_serde {
    use serde::{Deserialize, Deserializer, Serializer};
    use unbound_theme::AccentBrand;

    const VARIANTS: &[&str] = &[
        "Blue", "Indigo", "Violet", "Emerald", "Teal", "Amber", "Rose", "Crimson", "Cyan", "Slate",
    ];

    pub(super) fn serialize<S>(brand: &AccentBrand, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        let name = match brand {
            AccentBrand::Blue => "Blue",
            AccentBrand::Indigo => "Indigo",
            AccentBrand::Violet => "Violet",
            AccentBrand::Emerald => "Emerald",
            AccentBrand::Teal => "Teal",
            AccentBrand::Amber => "Amber",
            AccentBrand::Rose => "Rose",
            AccentBrand::Crimson => "Crimson",
            AccentBrand::Cyan => "Cyan",
            AccentBrand::Slate => "Slate",
        };
        serializer.serialize_str(name)
    }

    pub(super) fn deserialize<'de, D>(deserializer: D) -> Result<AccentBrand, D::Error>
    where
        D: Deserializer<'de>,
    {
        let raw = String::deserialize(deserializer)?;
        match raw.as_str() {
            "Blue" => Ok(AccentBrand::Blue),
            "Indigo" => Ok(AccentBrand::Indigo),
            "Violet" => Ok(AccentBrand::Violet),
            "Emerald" => Ok(AccentBrand::Emerald),
            "Teal" => Ok(AccentBrand::Teal),
            "Amber" => Ok(AccentBrand::Amber),
            "Rose" => Ok(AccentBrand::Rose),
            "Crimson" => Ok(AccentBrand::Crimson),
            "Cyan" => Ok(AccentBrand::Cyan),
            "Slate" => Ok(AccentBrand::Slate),
            other => Err(serde::de::Error::unknown_variant(other, VARIANTS)),
        }
    }
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum AccentMode {
    #[default]
    System,
    Brand(#[serde(with = "accent_brand_serde")] AccentBrand),
    Custom(u32),
}

#[must_use]
pub const fn backdrop_preference_to_window_backdrop(
    kind: BackdropPreference,
    system_transparency_enabled: bool,
) -> unbound_platform::WindowBackdropMaterial {
    if !system_transparency_enabled {
        return unbound_platform::WindowBackdropMaterial::None;
    }
    match kind {
        BackdropPreference::Mica => unbound_platform::WindowBackdropMaterial::Mica,
        BackdropPreference::Tabbed => unbound_platform::WindowBackdropMaterial::Tabbed,
        BackdropPreference::Acrylic => unbound_platform::WindowBackdropMaterial::Acrylic,
        BackdropPreference::System => unbound_platform::WindowBackdropMaterial::System,
        BackdropPreference::Transparent => unbound_platform::WindowBackdropMaterial::Transparent,
        BackdropPreference::None => unbound_platform::WindowBackdropMaterial::None,
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct OutlineFocusSettings {
    pub primary_width: f32,
    pub outset_gap: f32,
    pub focus_visual_policy: FocusVisualPolicy,
}

impl Default for OutlineFocusSettings {
    fn default() -> Self {
        Self {
            primary_width: DEFAULT_OUTLINE_PRIMARY_WIDTH,
            outset_gap: DEFAULT_OUTLINE_OUTSET_GAP,
            focus_visual_policy: FocusVisualPolicy::Auto,
        }
    }
}

impl OutlineFocusSettings {
    #[must_use]
    pub fn clamped_primary_width(self) -> f32 {
        OutlineSettings {
            primary_width: self.primary_width,
            outset_gap: self.outset_gap,
        }
        .clamped_primary_width()
    }

    #[must_use]
    pub fn clamped_outset_gap(self) -> f32 {
        OutlineSettings {
            primary_width: self.primary_width,
            outset_gap: self.outset_gap,
        }
        .clamped_outset_gap()
    }

    #[must_use]
    pub const fn effective_focus_visual_policy(self) -> FocusVisualPolicy {
        match self.focus_visual_policy {
            FocusVisualPolicy::Auto | FocusVisualPolicy::Never => FocusVisualPolicy::Auto,
            FocusVisualPolicy::Always => FocusVisualPolicy::Always,
        }
    }

    #[must_use]
    pub fn to_theme_outline(self) -> OutlineSettings {
        OutlineSettings {
            primary_width: self.clamped_primary_width(),
            outset_gap: self.clamped_outset_gap(),
        }
    }

    #[must_use]
    pub fn metrics(self) -> OutlineMetrics {
        self.to_theme_outline().metrics()
    }
}

pub const MIN_UNFOCUSED_IDLE_FPS: u32 = 1;
pub const MAX_FRAME_PACING_FPS_CAP: u32 = 1000;
pub const MAX_INTERACTIVE_TAIL_MS: u64 = 5_000;
pub const MAX_IDLE_GRACE_MS: u64 = 60_000;

#[must_use]
pub fn sanitize_frame_pacing_config(mut config: FramePacingConfig) -> FramePacingConfig {
    config.base_cap = match config.base_cap {
        FrameRateCap::MatchDisplay => FrameRateCap::MatchDisplay,
        FrameRateCap::Fixed(fps) => {
            FrameRateCap::Fixed(fps.clamp(MIN_FPS_LIMIT, MAX_FRAME_PACING_FPS_CAP))
        }
        FrameRateCap::Unlimited => FrameRateCap::Unlimited,
    };
    config.interactive_cap = match config.interactive_cap {
        InteractiveFrameRateCap::MatchDisplay => InteractiveFrameRateCap::MatchDisplay,
        InteractiveFrameRateCap::FollowInputWithCap(fps) => {
            InteractiveFrameRateCap::FollowInputWithCap(
                fps.clamp(MIN_FPS_LIMIT, MAX_FRAME_PACING_FPS_CAP),
            )
        }
        InteractiveFrameRateCap::Unlimited => InteractiveFrameRateCap::Unlimited,
    };
    config.interactive_tail_ms = config.interactive_tail_ms.min(MAX_INTERACTIVE_TAIL_MS);
    config.unfocused_idle_fps = config
        .unfocused_idle_fps
        .map(|fps| fps.clamp(MIN_UNFOCUSED_IDLE_FPS, MAX_FRAME_PACING_FPS_CAP));
    config.idle_grace_ms = config.idle_grace_ms.min(MAX_IDLE_GRACE_MS);
    config
}

mod frame_pacing_serde {
    use serde::{Deserialize, Serialize};
    use unbound_gpu::PresentSyncMode;
    use unbound_platform::{
        DEFAULT_INTERACTIVE_TAIL_MS, FramePacingConfig, FrameRateCap, InteractiveFrameRateCap,
    };

    use super::{decode_json_field, record_deserialize_error, sanitize_frame_pacing_config};

    #[derive(Clone, Debug, Default, Serialize, Deserialize)]
    #[serde(tag = "kind", content = "fps", rename_all = "snake_case")]
    enum FrameRateCapRepr {
        #[default]
        MatchDisplay,
        Fixed(u32),
        Unlimited,
    }

    #[derive(Clone, Debug, Default, Serialize, Deserialize)]
    #[serde(tag = "kind", content = "fps", rename_all = "snake_case")]
    enum InteractiveFrameRateCapRepr {
        MatchDisplay,
        FollowInputWithCap(u32),
        #[default]
        Unlimited,
    }

    #[derive(Copy, Clone, Debug, Default, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    enum PresentSyncModeRepr {
        #[default]
        Auto,
        #[serde(rename = "strict_vsync", alias = "strict_v_sync")]
        StrictVSync,
        LowLatencyTearing,
    }

    #[derive(Clone, Debug, Serialize, Deserialize)]
    #[serde(default)]
    pub(super) struct FramePacingConfigRepr {
        base_cap: FrameRateCapRepr,
        low_latency_interaction: bool,
        interactive_cap: InteractiveFrameRateCapRepr,
        interactive_tail_ms: u64,
        present_sync_mode: PresentSyncModeRepr,
        unfocused_idle_fps: Option<u32>,
        idle_grace_ms: u64,
        suspend_when_occluded: bool,
        suspend_when_minimized: bool,
    }

    impl Default for FramePacingConfigRepr {
        fn default() -> Self {
            Self {
                base_cap: FrameRateCapRepr::MatchDisplay,
                low_latency_interaction: true,
                interactive_cap: InteractiveFrameRateCapRepr::Unlimited,
                interactive_tail_ms: DEFAULT_INTERACTIVE_TAIL_MS,
                present_sync_mode: PresentSyncModeRepr::Auto,
                unfocused_idle_fps: None,
                idle_grace_ms: 500,
                suspend_when_occluded: true,
                suspend_when_minimized: true,
            }
        }
    }

    impl From<FramePacingConfig> for FramePacingConfigRepr {
        fn from(config: FramePacingConfig) -> Self {
            let sanitized = sanitize_frame_pacing_config(config);
            Self {
                base_cap: match sanitized.base_cap {
                    FrameRateCap::MatchDisplay => FrameRateCapRepr::MatchDisplay,
                    FrameRateCap::Fixed(fps) => FrameRateCapRepr::Fixed(fps),
                    FrameRateCap::Unlimited => FrameRateCapRepr::Unlimited,
                },
                low_latency_interaction: sanitized.low_latency_interaction,
                interactive_cap: match sanitized.interactive_cap {
                    InteractiveFrameRateCap::MatchDisplay => {
                        InteractiveFrameRateCapRepr::MatchDisplay
                    }
                    InteractiveFrameRateCap::FollowInputWithCap(fps) => {
                        InteractiveFrameRateCapRepr::FollowInputWithCap(fps)
                    }
                    InteractiveFrameRateCap::Unlimited => InteractiveFrameRateCapRepr::Unlimited,
                },
                interactive_tail_ms: sanitized.interactive_tail_ms,
                present_sync_mode: match sanitized.present_sync_mode {
                    PresentSyncMode::Auto => PresentSyncModeRepr::Auto,
                    PresentSyncMode::StrictVSync => PresentSyncModeRepr::StrictVSync,
                    PresentSyncMode::LowLatencyTearing => PresentSyncModeRepr::LowLatencyTearing,
                },
                unfocused_idle_fps: sanitized.unfocused_idle_fps,
                idle_grace_ms: sanitized.idle_grace_ms,
                suspend_when_occluded: sanitized.suspend_when_occluded,
                suspend_when_minimized: sanitized.suspend_when_minimized,
            }
        }
    }

    impl From<FramePacingConfigRepr> for FramePacingConfig {
        fn from(repr: FramePacingConfigRepr) -> Self {
            let raw = Self {
                base_cap: match repr.base_cap {
                    FrameRateCapRepr::MatchDisplay => FrameRateCap::MatchDisplay,
                    FrameRateCapRepr::Fixed(fps) => FrameRateCap::Fixed(fps),
                    FrameRateCapRepr::Unlimited => FrameRateCap::Unlimited,
                },
                low_latency_interaction: repr.low_latency_interaction,
                interactive_cap: match repr.interactive_cap {
                    InteractiveFrameRateCapRepr::MatchDisplay => {
                        InteractiveFrameRateCap::MatchDisplay
                    }
                    InteractiveFrameRateCapRepr::FollowInputWithCap(fps) => {
                        InteractiveFrameRateCap::FollowInputWithCap(fps)
                    }
                    InteractiveFrameRateCapRepr::Unlimited => InteractiveFrameRateCap::Unlimited,
                },
                interactive_tail_ms: repr.interactive_tail_ms,
                present_sync_mode: match repr.present_sync_mode {
                    PresentSyncModeRepr::Auto => PresentSyncMode::Auto,
                    PresentSyncModeRepr::StrictVSync => PresentSyncMode::StrictVSync,
                    PresentSyncModeRepr::LowLatencyTearing => PresentSyncMode::LowLatencyTearing,
                },
                unfocused_idle_fps: repr.unfocused_idle_fps,
                idle_grace_ms: repr.idle_grace_ms,
                suspend_when_occluded: repr.suspend_when_occluded,
                suspend_when_minimized: repr.suspend_when_minimized,
            };
            sanitize_frame_pacing_config(raw)
        }
    }

    pub(super) fn to_json_value(config: FramePacingConfig) -> serde_json::Value {
        serde_json::to_value(FramePacingConfigRepr::from(config)).unwrap_or(serde_json::Value::Null)
    }

    pub(super) fn from_json_value(value: serde_json::Value) -> FramePacingConfig {
        const KEY: &str = "display.frame_pacing";
        if value.is_null() {
            return FramePacingConfig::default();
        }
        let serde_json::Value::Object(map) = value else {
            record_deserialize_error(KEY, None, "expected JSON object for frame pacing config");
            return FramePacingConfig::default();
        };
        let defaults = FramePacingConfigRepr::default();
        let repr = FramePacingConfigRepr {
            base_cap: decode_json_field(&map, KEY, "base_cap", defaults.base_cap),
            low_latency_interaction: decode_json_field(
                &map,
                KEY,
                "low_latency_interaction",
                defaults.low_latency_interaction,
            ),
            interactive_cap: decode_json_field(
                &map,
                KEY,
                "interactive_cap",
                defaults.interactive_cap,
            ),
            interactive_tail_ms: decode_json_field(
                &map,
                KEY,
                "interactive_tail_ms",
                defaults.interactive_tail_ms,
            ),
            present_sync_mode: decode_json_field(
                &map,
                KEY,
                "present_sync_mode",
                defaults.present_sync_mode,
            ),
            unfocused_idle_fps: decode_json_field(
                &map,
                KEY,
                "unfocused_idle_fps",
                defaults.unfocused_idle_fps,
            ),
            idle_grace_ms: decode_json_field(&map, KEY, "idle_grace_ms", defaults.idle_grace_ms),
            suspend_when_occluded: decode_json_field(
                &map,
                KEY,
                "suspend_when_occluded",
                defaults.suspend_when_occluded,
            ),
            suspend_when_minimized: decode_json_field(
                &map,
                KEY,
                "suspend_when_minimized",
                defaults.suspend_when_minimized,
            ),
        };
        FramePacingConfig::from(repr)
    }
}

#[must_use]
pub fn store_frame_pacing_config(store: &SettingsStore) -> FramePacingConfig {
    let raw = store
        .get_value("display.frame_pacing")
        .map(frame_pacing_serde::from_json_value)
        .unwrap_or_default();
    sanitize_frame_pacing_config(raw)
}

pub fn store_set_frame_pacing_config(store: &mut SettingsStore, config: FramePacingConfig) {
    let value = frame_pacing_serde::to_json_value(sanitize_frame_pacing_config(config));
    let _ = store.set_value("display.frame_pacing", value);
}

pub const SUPPORTED_PATH_TEMPLATE_PLACEHOLDERS: &[&str] = &[
    "url",
    "url_no_scheme",
    "scheme",
    "host",
    "path",
    "path_trim",
    "query",
    "path_and_query",
];

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum MirrorRewriteMode {
    #[default]
    PrefixWrap,
    HostReplace,
    PathTemplate,
}

impl MirrorRewriteMode {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::PrefixWrap => "prefix_wrap",
            Self::HostReplace => "host_replace",
            Self::PathTemplate => "path_template",
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MirrorRuleValidationField {
    Name,
    MatchPatterns,
    Target,
    Mode,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MirrorRuleValidationCode {
    EmptyTarget,
    EmptyMatchPatterns,
    InvalidTargetUrl,
    UnsupportedScheme,
    MissingHost,
    UnbalancedTemplateBraces,
    EmptyTemplatePlaceholder,
    UnknownTemplatePlaceholder,
    MissingTemplatePlaceholder,
    InvalidExpandedTemplateUrl,
    InvalidSampleUrl,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MirrorRuleValidationError {
    pub field: MirrorRuleValidationField,
    pub code: MirrorRuleValidationCode,
    pub message: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

impl MirrorRuleValidationError {
    #[must_use]
    pub fn new(
        field: MirrorRuleValidationField,
        code: MirrorRuleValidationCode,
        message: impl Into<String>,
    ) -> Self {
        Self {
            field,
            code,
            message: message.into(),
            detail: None,
        }
    }

    #[must_use]
    pub fn with_detail(
        field: MirrorRuleValidationField,
        code: MirrorRuleValidationCode,
        message: impl Into<String>,
        detail: impl Into<String>,
    ) -> Self {
        Self {
            field,
            code,
            message: message.into(),
            detail: Some(detail.into()),
        }
    }

    #[must_use]
    pub fn localized_message(&self, strings: &crate::i18n::SettingsStrings) -> String {
        let base = match self.code {
            MirrorRuleValidationCode::EmptyTarget => strings.network_mirror_err_empty_target,
            MirrorRuleValidationCode::EmptyMatchPatterns => {
                strings.network_mirror_err_empty_match_patterns
            }
            MirrorRuleValidationCode::InvalidTargetUrl => {
                strings.network_mirror_err_invalid_target_url
            }
            MirrorRuleValidationCode::UnsupportedScheme => {
                strings.network_mirror_err_unsupported_scheme
            }
            MirrorRuleValidationCode::MissingHost => strings.network_mirror_err_missing_host,
            MirrorRuleValidationCode::UnbalancedTemplateBraces => {
                strings.network_mirror_err_unbalanced_template_braces
            }
            MirrorRuleValidationCode::EmptyTemplatePlaceholder => {
                strings.network_mirror_err_empty_template_placeholder
            }
            MirrorRuleValidationCode::UnknownTemplatePlaceholder => {
                strings.network_mirror_err_unknown_template_placeholder
            }
            MirrorRuleValidationCode::MissingTemplatePlaceholder => {
                strings.network_mirror_err_missing_template_placeholder
            }
            MirrorRuleValidationCode::InvalidExpandedTemplateUrl => {
                strings.network_mirror_err_invalid_expanded_template_url
            }
            MirrorRuleValidationCode::InvalidSampleUrl => {
                strings.network_mirror_err_invalid_sample_url
            }
        };
        match self.detail.as_deref() {
            Some(detail) if !detail.is_empty() => format!("{base} ({detail})"),
            _ => base.to_owned(),
        }
    }
}

impl std::fmt::Display for MirrorRuleValidationError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for MirrorRuleValidationError {}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MirrorPresetCategory {
    #[serde(rename = "github_releases", alias = "git_hub_releases")]
    GitHubReleases,
    #[serde(rename = "github_raw", alias = "git_hub_raw")]
    GitHubRaw,
    HuggingFace,
    #[serde(rename = "pypi", alias = "py_pi")]
    PyPi,
    CratesIo,
    Custom,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MirrorSourcePreset {
    pub preset_id: &'static str,
    pub category: MirrorPresetCategory,
    pub label: LocalizedText,
    pub description: LocalizedText,
    pub sample_origin_url: &'static str,
    pub is_skeleton: bool,
    pub rule: MirrorRuleView,
}

fn mirror_preset_text(pick: fn(&crate::i18n::SettingsStrings) -> &'static str) -> LocalizedText {
    let mut text = LocalizedText::new(pick(&crate::i18n::SettingsStrings::EN));
    for locale in Locale::ALL {
        if locale != Locale::EnUs {
            let s = crate::i18n::SettingsStrings::for_locale(locale);
            text = text.with_translation(locale.tag(), pick(&s));
        }
    }
    text
}

impl MirrorSourcePreset {
    #[must_use]
    pub fn instantiate_rule(
        &self,
        existing_ids: &std::collections::HashSet<String>,
        priority: u32,
    ) -> MirrorRuleView {
        let mut rule = self.rule.clone();
        rule.priority = priority;
        if existing_ids.contains(&rule.id) {
            let base = rule.id.clone();
            let mut suffix = 2u32;
            loop {
                let candidate = format!("{base}-{suffix}");
                if !existing_ids.contains(&candidate) {
                    rule.id = candidate;
                    break;
                }
                suffix = suffix.saturating_add(1);
            }
        }
        rule
    }
}

fn split_http_url(raw: &str) -> Option<(&str, &str, &str, &str)> {
    let trimmed = raw.trim();
    let (scheme, rest) = if let Some(r) = trimmed.strip_prefix("https://") {
        ("https", r)
    } else {
        let r = trimmed.strip_prefix("http://")?;
        ("http", r)
    };
    if trimmed.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return None;
    }
    let (authority, path_and_query) = match rest.find(['/', '?', '#']) {
        Some(idx) => (rest.get(..idx).unwrap_or(""), rest.get(idx..).unwrap_or("")),
        None => (rest, ""),
    };
    if authority.is_empty() || authority.starts_with(':') || authority.contains('@') {
        return None;
    }
    let (path_only, query) = match path_and_query.split_once('?') {
        Some((p, q)) => (
            if p.is_empty() { "/" } else { p },
            q.split('#').next().unwrap_or(q),
        ),
        None => {
            let p = path_and_query.split('#').next().unwrap_or(path_and_query);
            (if p.is_empty() { "/" } else { p }, "")
        }
    };
    Some((scheme, authority, path_only, query))
}

pub fn expand_path_template(
    template: &str,
    sample_url: &str,
) -> Result<String, MirrorRuleValidationError> {
    let tpl = template.trim();
    if tpl.is_empty() {
        return Err(MirrorRuleValidationError::new(
            MirrorRuleValidationField::Target,
            MirrorRuleValidationCode::EmptyTarget,
            "Mirror target URL or template must not be empty.",
        ));
    }
    let (scheme, host, path, query) = split_http_url(sample_url).ok_or_else(|| {
        MirrorRuleValidationError::new(
            MirrorRuleValidationField::Target,
            MirrorRuleValidationCode::InvalidSampleUrl,
            "Sample URL for rewrite preview must be a valid http:// or https:// URL.",
        )
    })?;
    let url_no_scheme = sample_url
        .trim()
        .strip_prefix("https://")
        .or_else(|| sample_url.trim().strip_prefix("http://"))
        .unwrap_or(sample_url.trim());
    let path_trim = path.trim_start_matches('/');
    let path_and_query = if query.is_empty() {
        path.to_owned()
    } else {
        format!("{path}?{query}")
    };

    let mut out = String::with_capacity(tpl.len() + sample_url.len());
    let mut placeholder_count = 0usize;
    let bytes = tpl.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        match bytes[i] {
            b'{' => {
                let Some(rel_end) = tpl.get(i + 1..).and_then(|s| s.find('}')) else {
                    return Err(MirrorRuleValidationError::new(
                        MirrorRuleValidationField::Target,
                        MirrorRuleValidationCode::UnbalancedTemplateBraces,
                        "Unclosed `{` in path template.",
                    ));
                };
                let name = tpl.get(i + 1..i + 1 + rel_end).unwrap_or("");
                if name.is_empty() {
                    return Err(MirrorRuleValidationError::new(
                        MirrorRuleValidationField::Target,
                        MirrorRuleValidationCode::EmptyTemplatePlaceholder,
                        "Empty `{}` placeholder in path template.",
                    ));
                }
                if name.contains('{') {
                    return Err(MirrorRuleValidationError::new(
                        MirrorRuleValidationField::Target,
                        MirrorRuleValidationCode::UnbalancedTemplateBraces,
                        "Nested `{` inside placeholder is not allowed.",
                    ));
                }
                if !SUPPORTED_PATH_TEMPLATE_PLACEHOLDERS.contains(&name) {
                    return Err(MirrorRuleValidationError::with_detail(
                        MirrorRuleValidationField::Target,
                        MirrorRuleValidationCode::UnknownTemplatePlaceholder,
                        format!("Unknown template placeholder `{{{name}}}`."),
                        name,
                    ));
                }
                placeholder_count += 1;
                match name {
                    "url" => out.push_str(sample_url.trim()),
                    "url_no_scheme" => out.push_str(url_no_scheme),
                    "scheme" => out.push_str(scheme),
                    "host" => out.push_str(host),
                    "path" => out.push_str(path),
                    "path_trim" => out.push_str(path_trim),
                    "query" => out.push_str(query),
                    "path_and_query" => out.push_str(&path_and_query),
                    _ => {}
                }
                i += 1 + rel_end + 1;
            }
            b'}' => {
                return Err(MirrorRuleValidationError::new(
                    MirrorRuleValidationField::Target,
                    MirrorRuleValidationCode::UnbalancedTemplateBraces,
                    "Unexpected `}` in path template.",
                ));
            }
            _ => {
                let Some(ch) = tpl.get(i..).and_then(|s| s.chars().next()) else {
                    break;
                };
                out.push(ch);
                i += ch.len_utf8();
            }
        }
    }

    if placeholder_count == 0 {
        return Err(MirrorRuleValidationError::new(
            MirrorRuleValidationField::Target,
            MirrorRuleValidationCode::MissingTemplatePlaceholder,
            "PathTemplate must include at least one placeholder such as {url} or {path}.",
        ));
    }

    let cleaned = if query.is_empty() && out.ends_with('?') {
        out.trim_end_matches('?').to_owned()
    } else {
        out
    };

    if split_http_url(&cleaned).is_none() {
        return Err(MirrorRuleValidationError::new(
            MirrorRuleValidationField::Target,
            MirrorRuleValidationCode::InvalidExpandedTemplateUrl,
            "Expanded path template must produce a valid http:// or https:// URL.",
        ));
    }
    Ok(cleaned)
}

pub fn validate_mirror_target(
    mode: MirrorRewriteMode,
    target: &str,
    require_https: bool,
) -> Result<(), MirrorRuleValidationError> {
    let trimmed = target.trim();
    if trimmed.is_empty() {
        return Err(MirrorRuleValidationError::new(
            MirrorRuleValidationField::Target,
            MirrorRuleValidationCode::EmptyTarget,
            "Mirror target URL or template must not be empty.",
        ));
    }

    match mode {
        MirrorRewriteMode::PrefixWrap | MirrorRewriteMode::HostReplace => {
            if trimmed.chars().any(char::is_whitespace) {
                return Err(MirrorRuleValidationError::new(
                    MirrorRuleValidationField::Target,
                    MirrorRuleValidationCode::InvalidTargetUrl,
                    "Mirror target URL must not contain whitespace.",
                ));
            }
            let Some((scheme, rest)) = trimmed.split_once("://") else {
                if mode == MirrorRewriteMode::HostReplace
                    && !require_https
                    && !trimmed.contains(['/', '?', '#'])
                    && !trimmed.starts_with(':')
                {
                    return Ok(());
                }
                return Err(MirrorRuleValidationError::new(
                    MirrorRuleValidationField::Target,
                    MirrorRuleValidationCode::InvalidTargetUrl,
                    "Mirror target must be a valid http:// or https:// URL.",
                ));
            };
            if require_https {
                if !scheme.eq_ignore_ascii_case("https") {
                    return Err(MirrorRuleValidationError::with_detail(
                        MirrorRuleValidationField::Target,
                        MirrorRuleValidationCode::UnsupportedScheme,
                        "Built-in mirror rules must use https:// targets.",
                        scheme,
                    ));
                }
            } else if !scheme.eq_ignore_ascii_case("http") && !scheme.eq_ignore_ascii_case("https")
            {
                return Err(MirrorRuleValidationError::with_detail(
                    MirrorRuleValidationField::Target,
                    MirrorRuleValidationCode::UnsupportedScheme,
                    format!(
                        "Mirror target scheme `{scheme}` is not supported; use http:// or https://."
                    ),
                    scheme,
                ));
            }
            let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
            if authority.is_empty() || authority.starts_with(':') {
                return Err(MirrorRuleValidationError::new(
                    MirrorRuleValidationField::Target,
                    MirrorRuleValidationCode::MissingHost,
                    "Mirror target URL must include a valid host.",
                ));
            }
            Ok(())
        }
        MirrorRewriteMode::PathTemplate => {
            let expanded = expand_path_template(
                trimmed,
                "https://origin.example.com/org/repo/v1/app.zip?sig=1",
            )?;
            if require_https && !expanded.to_ascii_lowercase().starts_with("https://") {
                return Err(MirrorRuleValidationError::new(
                    MirrorRuleValidationField::Target,
                    MirrorRuleValidationCode::UnsupportedScheme,
                    "Built-in mirror rules must use https:// targets.",
                ));
            }
            Ok(())
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum MirrorProbeStatus {
    #[default]
    Idle,
    Probing,
    Reachable {
        latency_ms: u32,
    },
    Failed {
        reason: String,
    },
}

impl MirrorProbeStatus {
    #[must_use]
    pub const fn sort_key(&self) -> (u8, u32) {
        match self {
            Self::Reachable { latency_ms } => (0, *latency_ms),
            Self::Probing => (1, u32::MAX),
            Self::Idle => (2, u32::MAX),
            Self::Failed { .. } => (3, u32::MAX),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct MirrorRuleView {
    pub id: String,
    pub name: String,
    pub enabled: bool,
    pub source_hosts: Vec<String>,
    pub mode: MirrorRewriteMode,
    pub target: String,
    pub priority: u32,
    pub bypass_proxy: bool,
    pub fallback_to_origin: bool,
    pub builtin: bool,
    #[serde(skip)]
    pub probe_status: MirrorProbeStatus,
}

impl Default for MirrorRuleView {
    fn default() -> Self {
        Self {
            id: String::new(),
            name: String::new(),
            enabled: true,
            source_hosts: Vec::new(),
            mode: MirrorRewriteMode::PrefixWrap,
            target: String::new(),
            priority: 100,
            bypass_proxy: true,
            fallback_to_origin: true,
            builtin: false,
            probe_status: MirrorProbeStatus::Idle,
        }
    }
}

impl MirrorRuleView {
    #[must_use]
    pub fn blank_skeleton(
        id: impl Into<String>,
        name: impl Into<String>,
        source_hosts: Vec<String>,
        priority: u32,
    ) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            enabled: true,
            source_hosts,
            mode: MirrorRewriteMode::PrefixWrap,
            target: String::new(),
            priority,
            bypass_proxy: true,
            fallback_to_origin: true,
            builtin: false,
            probe_status: MirrorProbeStatus::Idle,
        }
    }

    #[must_use]
    pub fn sample_origin_url(&self) -> String {
        let first = self
            .source_hosts
            .iter()
            .map(String::as_str)
            .map(str::trim)
            .find(|s| !s.is_empty())
            .unwrap_or("github.com");
        if first.starts_with("http://") || first.starts_with("https://") {
            return format!(
                "{}/releases/download/v1.0.0/app.zip",
                first.trim_end_matches('/')
            );
        }
        let host = first.trim_start_matches("*.").to_ascii_lowercase();
        if host == "raw.githubusercontent.com" {
            "https://raw.githubusercontent.com/github/gitignore/main/README.md".to_owned()
        } else if host.contains("huggingface.co") {
            "https://huggingface.co/bert-base-uncased/resolve/main/config.json".to_owned()
        } else if host == "pypi.org" || host == "files.pythonhosted.org" {
            "https://pypi.org/simple/requests/".to_owned()
        } else if host == "crates.io" || host == "static.crates.io" {
            "https://crates.io/api/v1/crates/serde/1.0.210/download".to_owned()
        } else if host == "github.com"
            || host == "api.github.com"
            || host == "objects.githubusercontent.com"
            || host == "release-assets.githubusercontent.com"
        {
            "https://github.com/unbound-ui/unbound-ui/releases/download/v1.0.0/app.zip".to_owned()
        } else {
            format!("https://{host}/releases/v1.0.0/app.zip")
        }
    }

    pub fn validate(&self) -> Result<(), MirrorRuleValidationError> {
        let has_valid_pattern = self.source_hosts.iter().any(|p| !p.trim().is_empty());
        if !has_valid_pattern {
            return Err(MirrorRuleValidationError::new(
                MirrorRuleValidationField::MatchPatterns,
                MirrorRuleValidationCode::EmptyMatchPatterns,
                "At least one source host or URL prefix pattern is required.",
            ));
        }
        validate_mirror_target(self.mode, &self.target, self.builtin)
    }

    pub fn validate_for_save(&self) -> Result<(), MirrorRuleValidationError> {
        if !self.enabled && self.target.trim().is_empty() {
            return Ok(());
        }
        self.validate()
    }

    pub fn preview_rewrite_checked(
        &self,
        sample_url: &str,
    ) -> Result<String, MirrorRuleValidationError> {
        validate_mirror_target(self.mode, &self.target, self.builtin)?;
        let target = self.target.trim();
        let sample = sample_url.trim();
        if split_http_url(sample).is_none() {
            return Err(MirrorRuleValidationError::new(
                MirrorRuleValidationField::Target,
                MirrorRuleValidationCode::InvalidSampleUrl,
                "Sample URL for rewrite preview must be a valid http:// or https:// URL.",
            ));
        }
        match self.mode {
            MirrorRewriteMode::PrefixWrap => {
                let prefix = target.trim_end_matches('/');
                Ok(format!("{prefix}/{sample}"))
            }
            MirrorRewriteMode::HostReplace => {
                let (scheme, rest) = sample.split_once("://").ok_or_else(|| {
                    MirrorRuleValidationError::new(
                        MirrorRuleValidationField::Target,
                        MirrorRuleValidationCode::InvalidSampleUrl,
                        "Sample URL must include scheme.",
                    )
                })?;
                let (host_port, tail) = match rest.find('/') {
                    Some(idx) => (rest.get(..idx).unwrap_or(""), rest.get(idx..).unwrap_or("")),
                    None => (rest, ""),
                };
                let host = host_port.split(':').next().unwrap_or(host_port);
                if !self.source_hosts.is_empty()
                    && !self.source_hosts.iter().any(|h| {
                        let pat = h.trim();
                        if let Some(suffix) = pat.strip_prefix("*.") {
                            host.eq_ignore_ascii_case(suffix)
                                || host
                                    .to_ascii_lowercase()
                                    .ends_with(&format!(".{}", suffix.to_ascii_lowercase()))
                        } else {
                            pat.eq_ignore_ascii_case(host)
                        }
                    })
                {
                    return Err(MirrorRuleValidationError::new(
                        MirrorRuleValidationField::MatchPatterns,
                        MirrorRuleValidationCode::EmptyMatchPatterns,
                        "Sample URL host does not match configured source hosts.",
                    ));
                }
                let replacement = target
                    .strip_prefix("https://")
                    .or_else(|| target.strip_prefix("http://"))
                    .unwrap_or(target)
                    .trim_end_matches('/');
                let target_scheme = if target.starts_with("http://") {
                    "http"
                } else if target.starts_with("https://") {
                    "https"
                } else {
                    scheme
                };
                if replacement.is_empty() {
                    return Err(MirrorRuleValidationError::new(
                        MirrorRuleValidationField::Target,
                        MirrorRuleValidationCode::MissingHost,
                        "Mirror target URL must include a valid host.",
                    ));
                }
                Ok(format!("{target_scheme}://{replacement}{tail}"))
            }
            MirrorRewriteMode::PathTemplate => expand_path_template(target, sample),
        }
    }

    #[must_use]
    pub fn preview_rewrite(&self, sample_url: &str) -> Option<String> {
        self.preview_rewrite_checked(sample_url).ok()
    }

    #[must_use]
    pub fn multi_source_presets() -> Vec<MirrorSourcePreset> {
        let github_hosts = vec![
            "github.com".to_owned(),
            "api.github.com".to_owned(),
            "objects.githubusercontent.com".to_owned(),
            "release-assets.githubusercontent.com".to_owned(),
            "raw.githubusercontent.com".to_owned(),
        ];
        let release_hosts = vec![
            "github.com".to_owned(),
            "api.github.com".to_owned(),
            "objects.githubusercontent.com".to_owned(),
            "release-assets.githubusercontent.com".to_owned(),
        ];
        let github_sample =
            "https://github.com/unbound-ui/unbound-ui/releases/download/v1.0.0/app.zip";
        vec![
            MirrorSourcePreset {
                preset_id: "preset-github-hk",
                category: MirrorPresetCategory::GitHubReleases,
                label: mirror_preset_text(|s| s.network_mirror_preset_github_hk_label),
                description: mirror_preset_text(|s| s.network_mirror_preset_github_hk_desc),
                sample_origin_url: github_sample,
                is_skeleton: false,
                rule: Self {
                    id: "preset-github-hk".to_owned(),
                    name: "GitHub Mirror (HK Direct · gh-proxy.org)".to_owned(),
                    enabled: true,
                    source_hosts: github_hosts.clone(),
                    mode: MirrorRewriteMode::PrefixWrap,
                    target: "https://hk.gh-proxy.org/".to_owned(),
                    priority: 10,
                    bypass_proxy: true,
                    fallback_to_origin: true,
                    builtin: false,
                    probe_status: MirrorProbeStatus::Idle,
                },
            },
            MirrorSourcePreset {
                preset_id: "preset-github-edgeone",
                category: MirrorPresetCategory::GitHubReleases,
                label: mirror_preset_text(|s| s.network_mirror_preset_github_edgeone_label),
                description: mirror_preset_text(|s| s.network_mirror_preset_github_edgeone_desc),
                sample_origin_url: github_sample,
                is_skeleton: false,
                rule: Self {
                    id: "preset-github-edgeone".to_owned(),
                    name: "GitHub Mirror (EdgeOne · gh-proxy.org)".to_owned(),
                    enabled: true,
                    source_hosts: release_hosts,
                    mode: MirrorRewriteMode::PrefixWrap,
                    target: "https://edgeone.gh-proxy.org/".to_owned(),
                    priority: 20,
                    bypass_proxy: true,
                    fallback_to_origin: true,
                    builtin: false,
                    probe_status: MirrorProbeStatus::Idle,
                },
            },
            MirrorSourcePreset {
                preset_id: "preset-github-cdn",
                category: MirrorPresetCategory::GitHubReleases,
                label: mirror_preset_text(|s| s.network_mirror_preset_github_cdn_label),
                description: mirror_preset_text(|s| s.network_mirror_preset_github_cdn_desc),
                sample_origin_url: github_sample,
                is_skeleton: false,
                rule: Self {
                    id: "preset-github-cdn".to_owned(),
                    name: "GitHub Mirror (Fastly · gh-proxy.org)".to_owned(),
                    enabled: true,
                    source_hosts: github_hosts.clone(),
                    mode: MirrorRewriteMode::PrefixWrap,
                    target: "https://cdn.gh-proxy.org/".to_owned(),
                    priority: 30,
                    bypass_proxy: true,
                    fallback_to_origin: true,
                    builtin: false,
                    probe_status: MirrorProbeStatus::Idle,
                },
            },
            MirrorSourcePreset {
                preset_id: "preset-github-ghfast",
                category: MirrorPresetCategory::GitHubReleases,
                label: mirror_preset_text(|s| s.network_mirror_preset_github_ghfast_label),
                description: mirror_preset_text(|s| s.network_mirror_preset_github_ghfast_desc),
                sample_origin_url: github_sample,
                is_skeleton: false,
                rule: Self {
                    id: "preset-github-ghfast".to_owned(),
                    name: "GitHub Mirror (ghfast.top)".to_owned(),
                    enabled: true,
                    source_hosts: github_hosts.clone(),
                    mode: MirrorRewriteMode::PrefixWrap,
                    target: "https://ghfast.top/".to_owned(),
                    priority: 40,
                    bypass_proxy: true,
                    fallback_to_origin: true,
                    builtin: false,
                    probe_status: MirrorProbeStatus::Idle,
                },
            },
            MirrorSourcePreset {
                preset_id: "preset-github-cloudflare",
                category: MirrorPresetCategory::GitHubReleases,
                label: mirror_preset_text(|s| s.network_mirror_preset_github_cloudflare_label),
                description: mirror_preset_text(|s| s.network_mirror_preset_github_cloudflare_desc),
                sample_origin_url: github_sample,
                is_skeleton: false,
                rule: Self {
                    id: "preset-github-cloudflare".to_owned(),
                    name: "GitHub Mirror (Cloudflare · gh-proxy.org)".to_owned(),
                    enabled: true,
                    source_hosts: github_hosts,
                    mode: MirrorRewriteMode::PrefixWrap,
                    target: "https://gh-proxy.org/".to_owned(),
                    priority: 50,
                    bypass_proxy: true,
                    fallback_to_origin: true,
                    builtin: false,
                    probe_status: MirrorProbeStatus::Idle,
                },
            },
            MirrorSourcePreset {
                preset_id: "preset-github-raw-template",
                category: MirrorPresetCategory::GitHubRaw,
                label: mirror_preset_text(|s| s.network_mirror_preset_github_raw_template_label),
                description: mirror_preset_text(|s| {
                    s.network_mirror_preset_github_raw_template_desc
                }),
                sample_origin_url: "https://raw.githubusercontent.com/github/gitignore/main/README.md",
                is_skeleton: false,
                rule: Self {
                    id: "preset-github-raw-template".to_owned(),
                    name: "GitHub Raw (PathTemplate)".to_owned(),
                    enabled: true,
                    source_hosts: vec!["raw.githubusercontent.com".to_owned()],
                    mode: MirrorRewriteMode::PathTemplate,
                    target: "https://hk.gh-proxy.org/{url}".to_owned(),
                    priority: 60,
                    bypass_proxy: true,
                    fallback_to_origin: true,
                    builtin: false,
                    probe_status: MirrorProbeStatus::Idle,
                },
            },
            MirrorSourcePreset {
                preset_id: "preset-huggingface-hf-mirror",
                category: MirrorPresetCategory::HuggingFace,
                label: mirror_preset_text(|s| s.network_mirror_preset_huggingface_hf_mirror_label),
                description: mirror_preset_text(|s| {
                    s.network_mirror_preset_huggingface_hf_mirror_desc
                }),
                sample_origin_url: "https://huggingface.co/bert-base-uncased/resolve/main/config.json",
                is_skeleton: false,
                rule: Self {
                    id: "preset-huggingface-hf-mirror".to_owned(),
                    name: "HuggingFace Mirror (hf-mirror.com)".to_owned(),
                    enabled: true,
                    source_hosts: vec!["huggingface.co".to_owned(), "*.huggingface.co".to_owned()],
                    mode: MirrorRewriteMode::HostReplace,
                    target: "https://hf-mirror.com".to_owned(),
                    priority: 70,
                    bypass_proxy: true,
                    fallback_to_origin: true,
                    builtin: false,
                    probe_status: MirrorProbeStatus::Idle,
                },
            },
            MirrorSourcePreset {
                preset_id: "preset-pypi-tuna",
                category: MirrorPresetCategory::PyPi,
                label: mirror_preset_text(|s| s.network_mirror_preset_pypi_tuna_label),
                description: mirror_preset_text(|s| s.network_mirror_preset_pypi_tuna_desc),
                sample_origin_url: "https://pypi.org/simple/requests/",
                is_skeleton: false,
                rule: Self {
                    id: "preset-pypi-tuna".to_owned(),
                    name: "PyPI Mirror (Tsinghua TUNA)".to_owned(),
                    enabled: true,
                    source_hosts: vec!["pypi.org".to_owned(), "files.pythonhosted.org".to_owned()],
                    mode: MirrorRewriteMode::HostReplace,
                    target: "https://pypi.tuna.tsinghua.edu.cn".to_owned(),
                    priority: 80,
                    bypass_proxy: true,
                    fallback_to_origin: true,
                    builtin: false,
                    probe_status: MirrorProbeStatus::Idle,
                },
            },
            MirrorSourcePreset {
                preset_id: "preset-crates-rsproxy",
                category: MirrorPresetCategory::CratesIo,
                label: mirror_preset_text(|s| s.network_mirror_preset_crates_rsproxy_label),
                description: mirror_preset_text(|s| s.network_mirror_preset_crates_rsproxy_desc),
                sample_origin_url: "https://crates.io/api/v1/crates/serde/1.0.210/download",
                is_skeleton: false,
                rule: Self {
                    id: "preset-crates-rsproxy".to_owned(),
                    name: "Crates.io Mirror (rsproxy.cn)".to_owned(),
                    enabled: true,
                    source_hosts: vec!["crates.io".to_owned(), "static.crates.io".to_owned()],
                    mode: MirrorRewriteMode::PathTemplate,
                    target: "https://rsproxy.cn{path}?{query}".to_owned(),
                    priority: 90,
                    bypass_proxy: true,
                    fallback_to_origin: true,
                    builtin: false,
                    probe_status: MirrorProbeStatus::Idle,
                },
            },
            MirrorSourcePreset {
                preset_id: "preset-custom-prefix-skeleton",
                category: MirrorPresetCategory::Custom,
                label: mirror_preset_text(|s| s.network_mirror_preset_custom_prefix_skeleton_label),
                description: mirror_preset_text(|s| {
                    s.network_mirror_preset_custom_prefix_skeleton_desc
                }),
                sample_origin_url: github_sample,
                is_skeleton: true,
                rule: Self {
                    id: "custom-prefix-mirror".to_owned(),
                    name: "Custom Prefix Mirror".to_owned(),
                    enabled: false,
                    source_hosts: vec!["github.com".to_owned()],
                    mode: MirrorRewriteMode::PrefixWrap,
                    target: String::new(),
                    priority: 100,
                    bypass_proxy: true,
                    fallback_to_origin: true,
                    builtin: false,
                    probe_status: MirrorProbeStatus::Idle,
                },
            },
            MirrorSourcePreset {
                preset_id: "preset-custom-host-skeleton",
                category: MirrorPresetCategory::Custom,
                label: mirror_preset_text(|s| s.network_mirror_preset_custom_host_skeleton_label),
                description: mirror_preset_text(|s| {
                    s.network_mirror_preset_custom_host_skeleton_desc
                }),
                sample_origin_url: "https://assets.example.org/releases/v1.0.0/app.zip",
                is_skeleton: true,
                rule: Self {
                    id: "custom-host-mirror".to_owned(),
                    name: "Custom Host Replace Mirror".to_owned(),
                    enabled: false,
                    source_hosts: vec!["assets.example.org".to_owned()],
                    mode: MirrorRewriteMode::HostReplace,
                    target: String::new(),
                    priority: 110,
                    bypass_proxy: true,
                    fallback_to_origin: true,
                    builtin: false,
                    probe_status: MirrorProbeStatus::Idle,
                },
            },
            MirrorSourcePreset {
                preset_id: "preset-custom-template-skeleton",
                category: MirrorPresetCategory::Custom,
                label: mirror_preset_text(|s| {
                    s.network_mirror_preset_custom_template_skeleton_label
                }),
                description: mirror_preset_text(|s| {
                    s.network_mirror_preset_custom_template_skeleton_desc
                }),
                sample_origin_url: github_sample,
                is_skeleton: true,
                rule: Self {
                    id: "custom-template-mirror".to_owned(),
                    name: "Custom Path Template Mirror".to_owned(),
                    enabled: false,
                    source_hosts: vec!["github.com".to_owned()],
                    mode: MirrorRewriteMode::PathTemplate,
                    target: String::new(),
                    priority: 120,
                    bypass_proxy: true,
                    fallback_to_origin: true,
                    builtin: false,
                    probe_status: MirrorProbeStatus::Idle,
                },
            },
        ]
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ProxySettingsView {
    pub mode: ProxyMode,
    pub protocol: ProxyProtocol,
    pub host: String,
    pub port: u16,
    pub username: String,
    pub password_set: bool,
    #[serde(skip)]
    pub password_draft: String,
    pub bypass_list: Vec<String>,
    pub timeout_secs: u16,
    #[serde(skip)]
    pub detected_system_proxy: Option<String>,
}

impl Default for ProxySettingsView {
    fn default() -> Self {
        Self {
            mode: ProxyMode::System,
            protocol: ProxyProtocol::Http,
            host: String::new(),
            port: 7890,
            username: String::new(),
            password_set: false,
            password_draft: String::new(),
            bypass_list: vec![
                "localhost".to_owned(),
                "127.0.0.1".to_owned(),
                "[::1]".to_owned(),
            ],
            timeout_secs: DEFAULT_NETWORK_TIMEOUT_SECS,
            detected_system_proxy: None,
        }
    }
}

impl ProxySettingsView {
    #[must_use]
    pub const fn clamped_timeout_secs(&self) -> u16 {
        if self.timeout_secs < MIN_NETWORK_TIMEOUT_SECS {
            MIN_NETWORK_TIMEOUT_SECS
        } else if self.timeout_secs > MAX_NETWORK_TIMEOUT_SECS {
            MAX_NETWORK_TIMEOUT_SECS
        } else {
            self.timeout_secs
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MirrorRoutingMode {
    #[default]
    Auto,
    DirectOnly,
    MirrorFirst,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ConnectivityAlertLevel {
    #[default]
    Info,
    Success,
    Warning,
    Error,
}

pub const DOWNLOAD_MANUAL_THREAD_PRESETS: [u8; 5] = [1, 2, 4, 8, 16];

pub const DOWNLOAD_ADAPTIVE_MAX_THREAD_PRESETS: [u8; 4] = [0, 4, 8, 16];

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct NetworkSettingsState {
    pub profile_mode: NetworkProfileMode,
    pub proxy: ProxySettingsView,
    pub mirror_routing_mode: MirrorRoutingMode,
    pub download_concurrency_mode: DownloadConcurrencyMode,
    pub download_manual_threads: u8,
    pub download_adaptive_max_threads: u8,
    pub mirror_rules: Vec<MirrorRuleView>,
    #[serde(skip)]
    pub is_dirty: bool,
    #[serde(skip)]
    pub connectivity_status: Option<String>,
    #[serde(skip)]
    pub connectivity_detail: Option<String>,
    #[serde(skip)]
    pub connectivity_level: Option<ConnectivityAlertLevel>,
    #[serde(skip)]
    pub probing_all: bool,
}

impl Default for NetworkSettingsState {
    fn default() -> Self {
        Self {
            profile_mode: NetworkProfileMode::default(),
            proxy: ProxySettingsView::default(),
            mirror_routing_mode: MirrorRoutingMode::default(),
            download_concurrency_mode: DownloadConcurrencyMode::Adaptive,
            download_manual_threads: DEFAULT_DOWNLOAD_MANUAL_THREADS,
            download_adaptive_max_threads: 0,
            mirror_rules: Vec::new(),
            is_dirty: false,
            connectivity_status: None,
            connectivity_detail: None,
            connectivity_level: None,
            probing_all: false,
        }
    }
}

impl NetworkSettingsState {
    #[must_use]
    pub const fn normalized_download_manual_threads(&self) -> u8 {
        if self.download_manual_threads < MIN_DOWNLOAD_MANUAL_THREADS {
            MIN_DOWNLOAD_MANUAL_THREADS
        } else if self.download_manual_threads > MAX_DOWNLOAD_THREADS {
            MAX_DOWNLOAD_THREADS
        } else {
            self.download_manual_threads
        }
    }

    #[must_use]
    pub const fn normalized_download_adaptive_max_threads(&self) -> u8 {
        if self.download_adaptive_max_threads == 0 {
            0
        } else if self.download_adaptive_max_threads < MIN_DOWNLOAD_ADAPTIVE_MAX_THREADS {
            MIN_DOWNLOAD_ADAPTIVE_MAX_THREADS
        } else if self.download_adaptive_max_threads > MAX_DOWNLOAD_THREADS {
            MAX_DOWNLOAD_THREADS
        } else {
            self.download_adaptive_max_threads
        }
    }

    pub fn reorder_mirror_rule(&mut self, from: usize, to: usize) {
        if from >= self.mirror_rules.len() || to >= self.mirror_rules.len() || from == to {
            return;
        }
        let item = self.mirror_rules.remove(from);
        self.mirror_rules.insert(to, item);
        self.renumber_mirror_priorities();
    }

    pub fn sort_mirrors_by_latency(&mut self) {
        self.mirror_rules
            .sort_by_key(|rule| rule.probe_status.sort_key());
        self.renumber_mirror_priorities();
    }

    pub fn add_common_source_skeleton(
        &mut self,
        name: impl Into<String>,
        source_hosts: Vec<String>,
    ) {
        let existing: std::collections::HashSet<String> =
            self.mirror_rules.iter().map(|r| r.id.clone()).collect();
        let mut suffix = self.mirror_rules.len() + 1;
        let id = loop {
            let candidate = format!("mirror-rule-{suffix}");
            if !existing.contains(&candidate) {
                break candidate;
            }
            suffix += 1;
        };
        let priority = ((self.mirror_rules.len() + 1) as u32) * 10;
        self.mirror_rules.push(MirrorRuleView::blank_skeleton(
            id,
            name,
            source_hosts,
            priority,
        ));
    }

    pub fn add_mirror_rule_from_preset(&mut self, preset: &MirrorSourcePreset) -> usize {
        let existing: std::collections::HashSet<String> =
            self.mirror_rules.iter().map(|r| r.id.clone()).collect();
        let priority = ((self.mirror_rules.len() + 1) as u32) * 10;
        let rule = preset.instantiate_rule(&existing, priority);
        self.mirror_rules.push(rule);
        self.renumber_mirror_priorities();
        self.is_dirty = true;
        self.mirror_rules.len() - 1
    }

    #[must_use]
    pub fn validate_mirror_rules_for_save(&self) -> Vec<(usize, MirrorRuleValidationError)> {
        self.mirror_rules
            .iter()
            .enumerate()
            .filter_map(|(idx, rule)| rule.validate_for_save().err().map(|err| (idx, err)))
            .collect()
    }

    #[must_use]
    pub fn has_invalid_mirror_rules_for_save(&self) -> bool {
        self.mirror_rules
            .iter()
            .any(|rule| rule.validate_for_save().is_err())
    }

    pub fn renumber_mirror_priorities(&mut self) {
        for (idx, rule) in self.mirror_rules.iter_mut().enumerate() {
            rule.priority = ((idx + 1) as u32) * 10;
        }
    }
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum UpdateInstallCapability {
    #[default]
    WritableUserOrPortable,
    RequiresElevationUac,
    ManagedReadOnly,
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdateDeltaSummary {
    pub download_bytes: u64,
    pub full_package_bytes: u64,
    pub skipped_components: u32,
    pub is_incremental: bool,
}

impl UpdateDeltaSummary {
    #[must_use]
    pub const fn saved_bytes(&self) -> u64 {
        self.full_package_bytes.saturating_sub(self.download_bytes)
    }

    #[must_use]
    pub const fn saved_percent(&self) -> u8 {
        if self.full_package_bytes == 0 || self.download_bytes >= self.full_package_bytes {
            return 0;
        }
        let saved = self.full_package_bytes - self.download_bytes;
        let pct = (saved.saturating_mul(100)) / self.full_package_bytes;
        if pct > 100 { 100 } else { pct as u8 }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReleaseNotesGroup {
    pub heading: String,
    pub items: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct UpdateDownloadLinks {
    pub mirror_url: Option<String>,
    pub direct_url: Option<String>,
    pub release_page_url: Option<String>,
}

impl UpdateDownloadLinks {
    #[must_use]
    pub fn has_any(&self) -> bool {
        self.mirror_url
            .as_deref()
            .is_some_and(|u| !u.trim().is_empty())
            || self
                .direct_url
                .as_deref()
                .is_some_and(|u| !u.trim().is_empty())
            || self
                .release_page_url
                .as_deref()
                .is_some_and(|u| !u.trim().is_empty())
    }
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum UpdateVerificationLevel {
    #[default]
    Verified,
    LocalUnverified,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum UpdatePhaseState {
    #[default]
    Idle,
    Checking,
    UpToDate,
    Available {
        target_version: String,
        published_date: Option<String>,
        delta: UpdateDeltaSummary,
        release_notes: Vec<ReleaseNotesGroup>,
        raw_release_notes: Option<String>,
    },
    Downloading {
        target_version: String,
        downloaded_bytes: u64,
        total_bytes: Option<u64>,
        bytes_per_sec: u64,
        progress_percent: Option<u8>,
        stage_detail: String,
        active_mirror_name: Option<String>,
        active_source_count: Option<usize>,
    },
    Paused {
        target_version: String,
        downloaded_bytes: u64,
        total_bytes: Option<u64>,
        progress_percent: Option<u8>,
        active_mirror_name: Option<String>,
    },
    Verifying {
        target_version: String,
    },
    Staging {
        target_version: String,
    },
    ReadyToRestart {
        target_version: String,
        requires_elevation: bool,
    },
    Failed {
        summary: String,
        diagnostic_detail: Option<String>,
        is_network_related: bool,
        can_resume: bool,
        retry_count: u32,
        active_mirror_name: Option<String>,
    },
    Cancelled,
    ExternallyManaged {
        manager_hint: String,
    },
}

impl UpdatePhaseState {
    #[must_use]
    pub const fn is_busy(&self) -> bool {
        matches!(
            self,
            Self::Checking
                | Self::Downloading { .. }
                | Self::Verifying { .. }
                | Self::Staging { .. }
        )
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct UpdateSettingsState {
    pub channel: UpdateChannel,
    pub auto_check: bool,
    pub auto_download: bool,
    pub apply_on_exit: bool,
    #[serde(skip)]
    pub current_version: String,
    #[serde(skip)]
    pub last_checked_display: Option<String>,
    #[serde(skip)]
    pub install_capability: UpdateInstallCapability,
    #[serde(skip)]
    pub allowed_release_repo: Option<String>,
    #[serde(skip)]
    pub phase: UpdatePhaseState,
    #[serde(skip)]
    pub release_notes_expanded: bool,
    #[serde(skip)]
    pub download_links: UpdateDownloadLinks,
    #[serde(skip)]
    pub manual_download_expanded: Option<bool>,
    #[serde(skip)]
    pub local_package_expanded: bool,
    #[serde(skip)]
    pub active_delta: Option<UpdateDeltaSummary>,
    #[serde(skip)]
    pub local_package_path: String,
    #[serde(skip)]
    pub local_package_sha256: String,
    #[serde(skip)]
    pub staged_verification_level: UpdateVerificationLevel,
}

impl Default for UpdateSettingsState {
    fn default() -> Self {
        Self {
            channel: UpdateChannel::Stable,
            auto_check: true,
            auto_download: false,
            apply_on_exit: true,
            current_version: String::new(),
            last_checked_display: None,
            install_capability: UpdateInstallCapability::WritableUserOrPortable,
            allowed_release_repo: None,
            phase: UpdatePhaseState::Idle,
            release_notes_expanded: false,
            download_links: UpdateDownloadLinks::default(),
            manual_download_expanded: None,
            local_package_expanded: false,
            active_delta: None,
            local_package_path: String::new(),
            local_package_sha256: String::new(),
            staged_verification_level: UpdateVerificationLevel::Verified,
        }
    }
}

impl UpdateSettingsState {
    #[must_use]
    pub const fn effective_manual_download_expanded(&self) -> bool {
        match self.manual_download_expanded {
            Some(expanded) => expanded,
            None => matches!(self.phase, UpdatePhaseState::Failed { .. }),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct UiAppearanceExtras {
    pub surface_style_flat: bool,
    #[serde(with = "accent_brand_serde")]
    pub accent_brand: AccentBrand,
    pub corner_preset: Option<CornerPreset>,
    pub corner_radius_scale: Option<CornerRadiusScale>,
    pub outline_outset_gap_explicit: Option<f32>,
    pub motion_categories: Option<MotionCategorySettingsMap>,
    pub tab_sizing: TabSizingSettings,
}

impl Default for UiAppearanceExtras {
    fn default() -> Self {
        Self {
            surface_style_flat: false,
            accent_brand: AccentBrand::Blue,
            corner_preset: None,
            corner_radius_scale: None,
            outline_outset_gap_explicit: None,
            motion_categories: None,
            tab_sizing: TabSizingSettings::default(),
        }
    }
}

#[must_use]
pub(crate) fn read_ui_appearance_extras(store: &SettingsStore) -> UiAppearanceExtras {
    let raw = match store.get_namespace::<serde_json::Value>(UI_APPEARANCE_EXT_NAMESPACE) {
        Ok(serde_json::Value::Null) => return UiAppearanceExtras::default(),
        Ok(val) => val,
        Err(err) => {
            record_deserialize_error(UI_APPEARANCE_EXT_NAMESPACE, None, &err.to_string());
            return UiAppearanceExtras::default();
        }
    };
    let serde_json::Value::Object(map) = raw else {
        record_deserialize_error(
            UI_APPEARANCE_EXT_NAMESPACE,
            None,
            "expected JSON object for _ui_appearance namespace",
        );
        return UiAppearanceExtras::default();
    };
    #[derive(Deserialize)]
    struct AccentBrandBox(#[serde(with = "accent_brand_serde")] AccentBrand);
    let defaults = UiAppearanceExtras::default();
    let accent_brand = match map.get("accent_brand") {
        None => defaults.accent_brand,
        Some(val) => match serde_json::from_value::<AccentBrandBox>(val.clone()) {
            Ok(AccentBrandBox(brand)) => brand,
            Err(err) => {
                record_deserialize_error(
                    UI_APPEARANCE_EXT_NAMESPACE,
                    Some("accent_brand"),
                    &err.to_string(),
                );
                defaults.accent_brand
            }
        },
    };
    UiAppearanceExtras {
        surface_style_flat: decode_json_field(
            &map,
            UI_APPEARANCE_EXT_NAMESPACE,
            "surface_style_flat",
            defaults.surface_style_flat,
        ),
        accent_brand,
        corner_preset: decode_json_field(
            &map,
            UI_APPEARANCE_EXT_NAMESPACE,
            "corner_preset",
            defaults.corner_preset,
        ),
        corner_radius_scale: decode_json_field(
            &map,
            UI_APPEARANCE_EXT_NAMESPACE,
            "corner_radius_scale",
            defaults.corner_radius_scale,
        ),
        outline_outset_gap_explicit: decode_json_field(
            &map,
            UI_APPEARANCE_EXT_NAMESPACE,
            "outline_outset_gap_explicit",
            defaults.outline_outset_gap_explicit,
        ),
        motion_categories: decode_json_field(
            &map,
            UI_APPEARANCE_EXT_NAMESPACE,
            "motion_categories",
            defaults.motion_categories,
        ),
        tab_sizing: decode_json_field(
            &map,
            UI_APPEARANCE_EXT_NAMESPACE,
            "tab_sizing",
            defaults.tab_sizing,
        ),
    }
}

#[must_use]
pub(crate) fn read_ui_background_extras(store: &SettingsStore) -> UiBackgroundExtras {
    let raw = match store.get_namespace::<serde_json::Value>(UI_BACKGROUND_EXT_NAMESPACE) {
        Ok(serde_json::Value::Null) => return UiBackgroundExtras::default(),
        Ok(val) => val,
        Err(err) => {
            record_deserialize_error(UI_BACKGROUND_EXT_NAMESPACE, None, &err.to_string());
            return UiBackgroundExtras::default();
        }
    };
    let serde_json::Value::Object(map) = raw else {
        record_deserialize_error(
            UI_BACKGROUND_EXT_NAMESPACE,
            None,
            "expected JSON object for _ui_background namespace",
        );
        return UiBackgroundExtras::default();
    };
    let defaults = UiBackgroundExtras::default();
    UiBackgroundExtras {
        recent_pictures: decode_json_field(
            &map,
            UI_BACKGROUND_EXT_NAMESPACE,
            "recent_pictures",
            defaults.recent_pictures,
        ),
        slideshow_shuffle: decode_json_field(
            &map,
            UI_BACKGROUND_EXT_NAMESPACE,
            "slideshow_shuffle",
            defaults.slideshow_shuffle,
        ),
        fit_span: decode_json_field(
            &map,
            UI_BACKGROUND_EXT_NAMESPACE,
            "fit_span",
            defaults.fit_span,
        ),
        scrim_explicit: decode_json_field(
            &map,
            UI_BACKGROUND_EXT_NAMESPACE,
            "scrim_explicit",
            defaults.scrim_explicit,
        ),
        slideshow_interval_explicit: decode_json_field(
            &map,
            UI_BACKGROUND_EXT_NAMESPACE,
            "slideshow_interval_explicit",
            defaults.slideshow_interval_explicit,
        ),
    }
}

#[must_use]
pub(crate) fn read_ui_prompts_extras(store: &SettingsStore) -> UiPromptsExtras {
    let raw = match store.get_namespace::<serde_json::Value>(UI_PROMPTS_EXT_NAMESPACE) {
        Ok(serde_json::Value::Null) => return UiPromptsExtras::default(),
        Ok(val) => val,
        Err(err) => {
            record_deserialize_error(UI_PROMPTS_EXT_NAMESPACE, None, &err.to_string());
            return UiPromptsExtras::default();
        }
    };
    let serde_json::Value::Object(map) = raw else {
        record_deserialize_error(
            UI_PROMPTS_EXT_NAMESPACE,
            None,
            "expected JSON object for _ui_prompts namespace",
        );
        return UiPromptsExtras::default();
    };
    let defaults = UiPromptsExtras::default();
    UiPromptsExtras {
        loading_min_visible_ms: decode_json_field(
            &map,
            UI_PROMPTS_EXT_NAMESPACE,
            "loading_min_visible_ms",
            defaults.loading_min_visible_ms,
        ),
        loading_delay_explicit: decode_json_field(
            &map,
            UI_PROMPTS_EXT_NAMESPACE,
            "loading_delay_explicit",
            defaults.loading_delay_explicit,
        ),
    }
}

#[must_use]
pub fn store_tab_sizing(store: &SettingsStore) -> TabSizingSettings {
    let extras = read_ui_appearance_extras(store);
    extras.tab_sizing.sanitized()
}

pub fn store_set_tab_sizing(store: &mut SettingsStore, sizing: TabSizingSettings) {
    let mut extras = read_ui_appearance_extras(store);
    extras.tab_sizing = sizing.sanitized();
    let _ = store.set_namespace(UI_APPEARANCE_EXT_NAMESPACE, &extras);
}

#[must_use]
pub const fn drag_guard_preset_to_runtime(preset: DragGuardPresetSetting) -> DragGuardPreset {
    match preset {
        DragGuardPresetSetting::Relaxed => DragGuardPreset::Relaxed,
        DragGuardPresetSetting::Standard => DragGuardPreset::Standard,
        DragGuardPresetSetting::Strict => DragGuardPreset::Strict,
    }
}

#[must_use]
pub fn drag_guard_settings_to_config(settings: &DragGuardSettings) -> DragGuardConfig {
    let s = settings.clone().sanitized();
    let base = DragGuardConfig::from_preset(drag_guard_preset_to_runtime(s.preset));
    base.with_drag_start_dp(s.drag_start_dp)
        .with_intent_guard(s.min_intent_ms, base.min_intent_distance_dp())
        .with_mutating_dwell_ms(s.mutating_dwell_ms, s.mutating_chain_dwell_ms)
        .with_destructive_hold_ms(s.destructive_hold_ms, base.destructive_chain_hold_ms())
        .with_origin_cancel_radius_dp(s.origin_cancel_radius_dp)
        .with_enabled(s.enabled)
        .sanitized()
}

#[must_use]
pub fn store_drag_guard_config(store: &SettingsStore) -> DragGuardConfig {
    drag_guard_settings_to_config(&store.builtin().input_and_search.drag_guard)
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct UiBackgroundExtras {
    pub recent_pictures: Vec<String>,
    pub slideshow_shuffle: bool,
    pub fit_span: bool,
    pub scrim_explicit: bool,
    pub slideshow_interval_explicit: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct UiPromptsExtras {
    pub loading_min_visible_ms: Option<u32>,
    pub loading_delay_explicit: bool,
}

#[must_use]
pub const fn store_theme_preference(store: &SettingsStore) -> ThemePreference {
    match store.builtin().appearance.theme {
        ThemeMode::System => ThemePreference::System,
        ThemeMode::Light => ThemePreference::Light,
        ThemeMode::Dark => ThemePreference::Dark,
        ThemeMode::HighContrast => ThemePreference::HighContrast,
    }
}

pub fn store_set_theme_preference(store: &mut SettingsStore, pref: ThemePreference) {
    let core_theme = theme_preference_to_core(pref);
    let _ = store.update_builtin(BuiltinModuleId::Appearance, |b| {
        b.appearance.theme = core_theme;
    });
}

#[must_use]
pub const fn theme_preference_to_core(pref: ThemePreference) -> ThemeMode {
    match pref {
        ThemePreference::System => ThemeMode::System,
        ThemePreference::Light => ThemeMode::Light,
        ThemePreference::Dark => ThemeMode::Dark,
        ThemePreference::HighContrast => ThemeMode::HighContrast,
    }
}

#[must_use]
pub const fn store_effective_theme_kind(store: &SettingsStore, system_dark: bool) -> ThemeKind {
    store_theme_preference(store).resolve(system_dark)
}

#[must_use]
pub fn store_surface_style(store: &SettingsStore) -> SurfaceStyle {
    let extras = read_ui_appearance_extras(store);
    if extras.surface_style_flat {
        return SurfaceStyle::Flat;
    }
    match store.builtin().appearance.surface_style {
        CoreSurfaceStyle::Standard => SurfaceStyle::Acrylic,
        CoreSurfaceStyle::Translucent => SurfaceStyle::Translucent,
        CoreSurfaceStyle::Solid => SurfaceStyle::Solid,
    }
}

pub fn store_set_surface_style(store: &mut SettingsStore, style: SurfaceStyle) {
    let (core_style, is_flat) = match style {
        SurfaceStyle::Acrylic => (CoreSurfaceStyle::Standard, false),
        SurfaceStyle::Translucent => (CoreSurfaceStyle::Translucent, false),
        SurfaceStyle::Solid => (CoreSurfaceStyle::Solid, false),
        SurfaceStyle::Flat => (CoreSurfaceStyle::Standard, true),
    };
    let _ = store.update_builtin(BuiltinModuleId::Appearance, |b| {
        b.appearance.surface_style = core_style;
    });
    let mut extras = read_ui_appearance_extras(store);
    if extras.surface_style_flat != is_flat {
        extras.surface_style_flat = is_flat;
        let _ = store.set_namespace(UI_APPEARANCE_EXT_NAMESPACE, &extras);
    }
}

#[must_use]
pub fn store_accent_mode(store: &SettingsStore) -> AccentMode {
    let app = &store.builtin().appearance;
    match app.accent_source {
        AccentSource::System => AccentMode::System,
        AccentSource::Brand => {
            let extras = read_ui_appearance_extras(store);
            AccentMode::Brand(extras.accent_brand)
        }
        AccentSource::Custom => AccentMode::Custom(app.accent_custom_rgb & RGB24_MASK),
    }
}

pub fn store_set_accent_mode(store: &mut SettingsStore, mode: AccentMode) {
    match mode {
        AccentMode::System => {
            let _ = store.update_builtin(BuiltinModuleId::Appearance, |b| {
                b.appearance.accent_source = AccentSource::System;
            });
        }
        AccentMode::Brand(brand) => {
            let _ = store.update_builtin(BuiltinModuleId::Appearance, |b| {
                b.appearance.accent_source = AccentSource::Brand;
            });
            let mut extras = read_ui_appearance_extras(store);
            if extras.accent_brand != brand {
                extras.accent_brand = brand;
                let _ = store.set_namespace(UI_APPEARANCE_EXT_NAMESPACE, &extras);
            }
        }
        AccentMode::Custom(rgb) => {
            let normalized = rgb & RGB24_MASK;
            let _ = store.update_builtin(BuiltinModuleId::Appearance, |b| {
                b.appearance.accent_source = AccentSource::Custom;
                b.appearance.accent_custom_rgb = normalized;
                b.appearance
                    .recent_accent_colors
                    .retain(|&existing| existing != normalized);
                b.appearance.recent_accent_colors.insert(0, normalized);
                b.appearance
                    .recent_accent_colors
                    .truncate(MAX_RECENT_ACCENT_COLORS);
            });
        }
    }
}

pub fn store_remove_recent_accent_color(store: &mut SettingsStore, index: usize) -> Option<u32> {
    let mut removed = None;
    let _ = store.update_builtin(BuiltinModuleId::Appearance, |b| {
        if index < b.appearance.recent_accent_colors.len() {
            removed = Some(b.appearance.recent_accent_colors.remove(index));
        }
    });
    removed
}

pub fn store_clear_recent_accent_colors(store: &mut SettingsStore) -> Vec<u32> {
    let mut previous = Vec::new();
    let _ = store.update_builtin(BuiltinModuleId::Appearance, |b| {
        previous = std::mem::take(&mut b.appearance.recent_accent_colors);
    });
    previous
}

pub fn store_restore_recent_accent_colors(store: &mut SettingsStore, colors: &[u32]) {
    let mut deduped = Vec::with_capacity(colors.len().min(MAX_RECENT_ACCENT_COLORS));
    for &raw in colors {
        let rgb = raw & RGB24_MASK;
        if !deduped.contains(&rgb) {
            deduped.push(rgb);
            if deduped.len() >= MAX_RECENT_ACCENT_COLORS {
                break;
            }
        }
    }
    let _ = store.update_builtin(BuiltinModuleId::Appearance, |b| {
        b.appearance.recent_accent_colors = deduped;
    });
}

pub fn store_remove_recent_picture(store: &mut SettingsStore, index: usize) -> Option<String> {
    let mut bg = store_background_settings(store);
    if index >= bg.recent_pictures.len() {
        return None;
    }
    let removed = bg.recent_pictures.remove(index);
    store_set_background_settings(store, &bg);
    Some(removed)
}

pub fn store_clear_recent_pictures(store: &mut SettingsStore) -> Vec<String> {
    let mut bg = store_background_settings(store);
    let previous = std::mem::take(&mut bg.recent_pictures);
    store_set_background_settings(store, &bg);
    previous
}

pub fn store_restore_recent_pictures(store: &mut SettingsStore, pictures: &[String]) {
    let mut bg = store_background_settings(store);
    let mut deduped = Vec::with_capacity(pictures.len().min(unbound_theme::MAX_RECENT_PICTURES));
    for path in pictures {
        let trimmed = path.trim();
        if !trimmed.is_empty() && !deduped.iter().any(|existing| existing == trimmed) {
            deduped.push(trimmed.to_owned());
            if deduped.len() >= unbound_theme::MAX_RECENT_PICTURES {
                break;
            }
        }
    }
    bg.recent_pictures = deduped;
    store_set_background_settings(store, &bg);
}

#[must_use]
pub fn store_resolve_accent_color(store: &SettingsStore, system_accent: Option<Color>) -> Color {
    match store_accent_mode(store) {
        AccentMode::System => {
            system_accent.unwrap_or_else(|| Color::from_hex(DEFAULT_FALLBACK_ACCENT_RGB))
        }
        AccentMode::Brand(brand) => brand.light_ramp().0,
        AccentMode::Custom(rgb) => Color::from_hex(rgb & RGB24_MASK),
    }
}

#[must_use]
pub const fn store_backdrop_preference(store: &SettingsStore) -> BackdropPreference {
    store.builtin().appearance.backdrop
}

pub fn store_set_backdrop_preference(store: &mut SettingsStore, backdrop: BackdropPreference) {
    let _ = store.update_builtin(BuiltinModuleId::Appearance, |b| {
        b.appearance.backdrop = backdrop;
    });
}

#[must_use]
pub fn store_effective_backdrop_strength(store: &SettingsStore) -> f32 {
    sanitize_backdrop_strength(store.builtin().appearance.backdrop_strength)
}

pub fn store_set_backdrop_strength(store: &mut SettingsStore, strength: f32) {
    let sanitized = sanitize_backdrop_strength(strength);
    let _ = store.update_builtin(BuiltinModuleId::Appearance, |b| {
        b.appearance.backdrop_strength = sanitized;
    });
}

#[must_use]
pub const fn store_page_background_mode(store: &SettingsStore) -> PageBackgroundMode {
    match store.builtin().appearance.page_background_mode {
        CorePageBackgroundMode::FollowWindow => PageBackgroundMode::FollowWindow,
        CorePageBackgroundMode::Solid => PageBackgroundMode::Solid,
    }
}

#[must_use]
pub const fn page_background_mode_to_core(mode: PageBackgroundMode) -> CorePageBackgroundMode {
    match mode {
        PageBackgroundMode::FollowWindow => CorePageBackgroundMode::FollowWindow,
        PageBackgroundMode::Solid => CorePageBackgroundMode::Solid,
    }
}

pub fn store_set_page_background_mode(store: &mut SettingsStore, mode: PageBackgroundMode) {
    let core_mode = page_background_mode_to_core(mode);
    let _ = store.update_builtin(BuiltinModuleId::Appearance, |b| {
        b.appearance.page_background_mode = core_mode;
    });
}

#[must_use]
pub const fn store_title_bar_accent(store: &SettingsStore) -> bool {
    store.builtin().appearance.title_bar_accent
}

pub fn store_set_title_bar_accent(store: &mut SettingsStore, show: bool) {
    let _ = store.update_builtin(BuiltinModuleId::Appearance, |b| {
        b.appearance.title_bar_accent = show;
    });
}

#[must_use]
pub fn store_effective_window_backdrop(
    store: &SettingsStore,
    theme: ThemeKind,
    system_transparency_enabled: bool,
) -> unbound_platform::WindowBackdropMaterial {
    let bg = &store.builtin().background;
    let bg_mode = core_bg_mode_to_theme(bg.mode);
    let backdrop_pref = store_backdrop_preference(store);
    let effective_pref = unbound_theme::resolve_effective_backdrop_preference_layered(
        bg_mode,
        bg.opacity,
        backdrop_pref,
        theme,
        system_transparency_enabled,
    );
    backdrop_preference_to_window_backdrop(effective_pref, system_transparency_enabled)
}

#[must_use]
pub fn store_corner_settings(store: &SettingsStore) -> CornerSettings {
    let app = &store.builtin().appearance;
    let extras = read_ui_appearance_extras(store);
    let preset = extras.corner_preset.unwrap_or(match app.corner_preset {
        CoreCornerPreset::Sharp => CornerPreset::Sharp,
        CoreCornerPreset::Rounded => CornerPreset::CssRound,
        CoreCornerPreset::Soft => CornerPreset::IosSquircle,
        CoreCornerPreset::Custom => CornerPreset::Custom,
    });
    let radius_scale = extras.corner_radius_scale.unwrap_or({
        if app.corner_scale <= 0.1 {
            CornerRadiusScale::None
        } else if app.corner_scale < 0.9 {
            CornerRadiusScale::Compact
        } else if app.corner_scale > 1.2 {
            CornerRadiusScale::Generous
        } else {
            CornerRadiusScale::Standard
        }
    });
    let custom_n = if preset != CornerPreset::Custom
        && extras.corner_preset.is_none()
        && (app.corner_superellipse_n - 4.0).abs() < 1e-4
    {
        CornerSettings::default().custom_n
    } else if app.corner_superellipse_n.is_finite() {
        app.corner_superellipse_n.clamp(CORNER_N_MIN, CORNER_N_MAX)
    } else {
        CORNER_N_ROUND
    };
    CornerSettings {
        preset,
        radius_scale,
        custom_n,
    }
}

pub fn store_set_corner_preset(store: &mut SettingsStore, preset: CornerPreset) {
    let core_preset = match preset {
        CornerPreset::Sharp => CoreCornerPreset::Sharp,
        CornerPreset::CssRound | CornerPreset::XiaomiAlive => CoreCornerPreset::Rounded,
        CornerPreset::IosSquircle => CoreCornerPreset::Soft,
        CornerPreset::Custom => CoreCornerPreset::Custom,
    };
    let _ = store.update_builtin(BuiltinModuleId::Appearance, |b| {
        b.appearance.corner_preset = core_preset;
    });
    let mut extras = read_ui_appearance_extras(store);
    extras.corner_preset = Some(preset);
    let _ = store.set_namespace(UI_APPEARANCE_EXT_NAMESPACE, &extras);
}

pub fn store_set_corner_radius_scale(store: &mut SettingsStore, scale: CornerRadiusScale) {
    let core_scale = match scale {
        CornerRadiusScale::None => 0.0,
        CornerRadiusScale::Compact => 0.75,
        CornerRadiusScale::Standard => 1.0,
        CornerRadiusScale::Generous => 1.5,
    };
    let _ = store.update_builtin(BuiltinModuleId::Appearance, |b| {
        b.appearance.corner_scale = core_scale;
    });
    let mut extras = read_ui_appearance_extras(store);
    extras.corner_radius_scale = Some(scale);
    let _ = store.set_namespace(UI_APPEARANCE_EXT_NAMESPACE, &extras);
}

pub fn store_set_corner_custom_n(store: &mut SettingsStore, n: f32) {
    let clamped = if n.is_finite() {
        n.clamp(CORNER_N_MIN, CORNER_N_MAX)
    } else {
        CORNER_N_ROUND
    };
    let _ = store.update_builtin(BuiltinModuleId::Appearance, |b| {
        b.appearance.corner_preset = CoreCornerPreset::Custom;
        b.appearance.corner_superellipse_n = clamped;
    });
    let mut extras = read_ui_appearance_extras(store);
    extras.corner_preset = Some(CornerPreset::Custom);
    let _ = store.set_namespace(UI_APPEARANCE_EXT_NAMESPACE, &extras);
}

pub fn store_set_corner_settings(store: &mut SettingsStore, corner: CornerSettings) {
    let core_preset = match corner.preset {
        CornerPreset::Sharp => CoreCornerPreset::Sharp,
        CornerPreset::CssRound | CornerPreset::XiaomiAlive => CoreCornerPreset::Rounded,
        CornerPreset::IosSquircle => CoreCornerPreset::Soft,
        CornerPreset::Custom => CoreCornerPreset::Custom,
    };
    let core_scale = match corner.radius_scale {
        CornerRadiusScale::None => 0.0,
        CornerRadiusScale::Compact => 0.75,
        CornerRadiusScale::Standard => 1.0,
        CornerRadiusScale::Generous => 1.5,
    };
    let clamped_n = if corner.custom_n.is_finite() {
        corner.custom_n.clamp(CORNER_N_MIN, CORNER_N_MAX)
    } else {
        CORNER_N_ROUND
    };
    let _ = store.update_builtin(BuiltinModuleId::Appearance, |b| {
        b.appearance.corner_preset = core_preset;
        b.appearance.corner_scale = core_scale;
        b.appearance.corner_superellipse_n = clamped_n;
    });
    let mut extras = read_ui_appearance_extras(store);
    extras.corner_preset = Some(corner.preset);
    extras.corner_radius_scale = Some(corner.radius_scale);
    let _ = store.set_namespace(UI_APPEARANCE_EXT_NAMESPACE, &extras);
}

#[must_use]
pub fn store_outline_focus_settings(store: &SettingsStore) -> OutlineFocusSettings {
    let app = &store.builtin().appearance;
    let extras = read_ui_appearance_extras(store);
    let outset_gap = extras
        .outline_outset_gap_explicit
        .unwrap_or(DEFAULT_OUTLINE_OUTSET_GAP);
    let focus_visual_policy = match app.focus_policy {
        FocusRingPolicy::KeyboardOnly => FocusVisualPolicy::Auto,
        FocusRingPolicy::Always | FocusRingPolicy::HighContrast => FocusVisualPolicy::Always,
    };
    OutlineFocusSettings {
        primary_width: app.outline_primary_width,
        outset_gap,
        focus_visual_policy,
    }
}

pub fn store_set_outline_focus_settings(store: &mut SettingsStore, outline: OutlineFocusSettings) {
    let clamped_width = outline.clamped_primary_width();
    let clamped_gap = outline.clamped_outset_gap();
    let core_policy = match outline.effective_focus_visual_policy() {
        FocusVisualPolicy::Auto | FocusVisualPolicy::Never => FocusRingPolicy::KeyboardOnly,
        FocusVisualPolicy::Always => FocusRingPolicy::Always,
    };
    let _ = store.update_builtin(BuiltinModuleId::Appearance, |b| {
        b.appearance.outline_primary_width = clamped_width;
        b.appearance.outline_outset_gap = clamped_gap;
        b.appearance.focus_policy = core_policy;
    });
    let mut extras = read_ui_appearance_extras(store);
    extras.outline_outset_gap_explicit = Some(clamped_gap);
    let _ = store.set_namespace(UI_APPEARANCE_EXT_NAMESPACE, &extras);
}

#[must_use]
pub const fn core_bg_source_to_theme(source: CoreBackgroundSource) -> BackgroundSource {
    match source {
        CoreBackgroundSource::FollowDesktop => BackgroundSource::FollowDesktop,
        CoreBackgroundSource::Custom => BackgroundSource::Custom,
    }
}

#[must_use]
pub const fn theme_bg_source_to_core(source: BackgroundSource) -> CoreBackgroundSource {
    match source {
        BackgroundSource::FollowDesktop => CoreBackgroundSource::FollowDesktop,
        BackgroundSource::Custom => CoreBackgroundSource::Custom,
    }
}

#[must_use]
pub const fn core_bg_mode_to_theme(mode: CoreBackgroundMode) -> BackgroundMode {
    match mode {
        CoreBackgroundMode::None => BackgroundMode::None,
        CoreBackgroundMode::Picture => BackgroundMode::Picture,
        CoreBackgroundMode::SolidColor => BackgroundMode::SolidColor,
        CoreBackgroundMode::Slideshow => BackgroundMode::Slideshow,
        CoreBackgroundMode::LiveMotion => BackgroundMode::LiveMotion,
        CoreBackgroundMode::Video => BackgroundMode::Video,
    }
}

#[must_use]
pub const fn theme_bg_mode_to_core(mode: BackgroundMode) -> CoreBackgroundMode {
    match mode {
        BackgroundMode::None => CoreBackgroundMode::None,
        BackgroundMode::Picture => CoreBackgroundMode::Picture,
        BackgroundMode::SolidColor => CoreBackgroundMode::SolidColor,
        BackgroundMode::Slideshow => CoreBackgroundMode::Slideshow,
        BackgroundMode::LiveMotion => CoreBackgroundMode::LiveMotion,
        BackgroundMode::Video => CoreBackgroundMode::Video,
    }
}

#[must_use]
pub fn store_background_settings(store: &SettingsStore) -> BackgroundSettings {
    let bg = &store.builtin().background;
    let extras = read_ui_background_extras(store);
    let fit = if extras.fit_span {
        BackgroundFit::Span
    } else {
        match bg.fit {
            CoreBackgroundFit::Fill => BackgroundFit::Fill,
            CoreBackgroundFit::Fit => BackgroundFit::Fit,
            CoreBackgroundFit::Stretch => BackgroundFit::Stretch,
            CoreBackgroundFit::Tile => BackgroundFit::Tile,
            CoreBackgroundFit::Center => BackgroundFit::Center,
        }
    };
    let default_bg = BackgroundSettings::default();
    BackgroundSettings {
        mode: core_bg_mode_to_theme(bg.mode),
        picture_source: core_bg_source_to_theme(bg.picture_source),
        picture_path: if bg.picture_path.is_empty() {
            None
        } else {
            Some(bg.picture_path.clone())
        },
        recent_pictures: extras.recent_pictures,
        solid_color_source: core_bg_source_to_theme(bg.solid_color_source),
        solid_color: bg.solid_color_rgb & RGB24_MASK,
        slideshow_source: core_bg_source_to_theme(bg.slideshow_source),
        slideshow_folder: if bg.slideshow_dir.is_empty() {
            None
        } else {
            Some(bg.slideshow_dir.clone())
        },
        slideshow_interval_secs: if extras.slideshow_interval_explicit {
            u64::from(bg.slideshow_interval_secs)
        } else {
            default_bg.slideshow_interval_secs
        },
        slideshow_shuffle: extras.slideshow_shuffle,
        live_motion: LiveMotionSettings {
            preset_id: normalize_live_motion_preset_id(&bg.live_motion.preset_id).to_owned(),
            sync_accent_color: bg.live_motion.sync_accent_color,
            speed: bg.live_motion.speed,
            density: bg.live_motion.density,
            custom_color_rgb: bg.live_motion.custom_color_rgb.map(|c| c & RGB24_MASK),
            dimension: match bg.live_motion.dimension {
                CoreLiveMotionDimension::Dim2D => LiveMotionDimension::Dim2D,
                CoreLiveMotionDimension::Dim3D => LiveMotionDimension::Dim3D,
            },
            rotate_3d: bg.live_motion.rotate_3d,
            slow_when_unfocused: bg.live_motion.slow_when_unfocused,
        },
        video_path: if bg.video_path.is_empty() {
            None
        } else {
            Some(bg.video_path.clone())
        },
        fit,
        opacity: bg.opacity,
        scrim_strength: if extras.scrim_explicit {
            bg.scrim
        } else {
            default_bg.scrim_strength
        },
        blur_strength: bg.blur,
    }
}

pub fn store_set_background_settings(store: &mut SettingsStore, bg: &BackgroundSettings) {
    let (core_fit, fit_span) = match bg.fit {
        BackgroundFit::Fill => (CoreBackgroundFit::Fill, false),
        BackgroundFit::Fit => (CoreBackgroundFit::Fit, false),
        BackgroundFit::Stretch => (CoreBackgroundFit::Stretch, false),
        BackgroundFit::Tile => (CoreBackgroundFit::Tile, false),
        BackgroundFit::Center => (CoreBackgroundFit::Center, false),
        BackgroundFit::Span => (CoreBackgroundFit::Fill, true),
    };
    let interval_u32 = u32::try_from(bg.slideshow_interval_secs).unwrap_or(u32::MAX);
    let _ = store.update_builtin(BuiltinModuleId::Background, |b| {
        b.background.mode = theme_bg_mode_to_core(bg.mode);
        b.background.picture_source = theme_bg_source_to_core(bg.picture_source);
        b.background.picture_path = bg.picture_path.clone().unwrap_or_default();
        b.background.slideshow_source = theme_bg_source_to_core(bg.slideshow_source);
        b.background.slideshow_dir = bg.slideshow_folder.clone().unwrap_or_default();
        b.background.live_motion = CoreLiveMotionSection {
            preset_id: bg.live_motion.normalized_preset_id().to_owned(),
            sync_accent_color: bg.live_motion.sync_accent_color,
            speed: bg.live_motion.clamped_speed(),
            density: bg.live_motion.clamped_density(),
            custom_color_rgb: bg.live_motion.custom_color_rgb.map(|c| c & RGB24_MASK),
            dimension: match bg.live_motion.dimension {
                LiveMotionDimension::Dim2D => CoreLiveMotionDimension::Dim2D,
                LiveMotionDimension::Dim3D => CoreLiveMotionDimension::Dim3D,
            },
            rotate_3d: bg.live_motion.effective_rotate_3d(),
            slow_when_unfocused: bg.live_motion.slow_when_unfocused,
        };
        b.background.video_path = bg.video_path.clone().unwrap_or_default();
        b.background.solid_color_source = theme_bg_source_to_core(bg.solid_color_source);
        b.background.solid_color_rgb = bg.solid_color & RGB24_MASK;
        b.background.fit = core_fit;
        b.background.blur = bg.clamped_blur_strength();
        b.background.opacity = bg.clamped_opacity();
        b.background.scrim = bg.clamped_scrim_strength();
        b.background.slideshow_interval_secs = interval_u32;
    });
    let extras = UiBackgroundExtras {
        recent_pictures: bg.recent_pictures.clone(),
        slideshow_shuffle: bg.slideshow_shuffle,
        fit_span,
        scrim_explicit: true,
        slideshow_interval_explicit: true,
    };
    let _ = store.set_namespace(UI_BACKGROUND_EXT_NAMESPACE, &extras);
}

#[must_use]
pub fn store_clamped_ui_scale(store: &SettingsStore) -> f32 {
    let raw = store.builtin().display.ui_scale;
    if raw.is_finite() {
        raw.clamp(MIN_APP_ZOOM, MAX_APP_ZOOM)
    } else {
        1.0
    }
}

pub fn store_set_ui_scale(store: &mut SettingsStore, scale: f32) {
    let clamped = if scale.is_finite() {
        scale.clamp(MIN_APP_ZOOM, MAX_APP_ZOOM)
    } else {
        1.0
    };
    let _ = store.update_builtin(BuiltinModuleId::Display, |b| {
        b.display.ui_scale = clamped;
    });
}

#[must_use]
pub fn resolve_system_locale() -> Locale {
    unbound_i18n::resolve_system_locale()
}

#[must_use]
pub fn resolve_locale_tag(tag: &str) -> Locale {
    Locale::resolve_tag_or_system(tag)
}

#[must_use]
pub fn resolve_locale_tag_with_system(tag: &str, system_locale: Locale) -> Locale {
    Locale::resolve_tag_with_system(tag, system_locale)
}

#[must_use]
pub fn store_locale_tag(store: &SettingsStore) -> &str {
    store.builtin().language.locale.as_str()
}

#[must_use]
pub fn store_resolved_locale(store: &SettingsStore) -> Locale {
    resolve_locale_tag(store_locale_tag(store))
}

#[must_use]
pub fn store_resolved_locale_with_system(store: &SettingsStore, system_locale: Locale) -> Locale {
    resolve_locale_tag_with_system(store_locale_tag(store), system_locale)
}

pub fn store_set_locale_tag(store: &mut SettingsStore, tag: &str) {
    let trimmed = tag.trim();
    if !trimmed.is_empty() {
        let _ = store.update_builtin(BuiltinModuleId::Language, |b| {
            b.language.locale = trimmed.to_owned();
        });
    }
}

#[must_use]
pub fn store_font_settings(store: &SettingsStore) -> FontSettings {
    let d = &store.builtin().display;
    FontSettings {
        ui_font_family: if d.ui_font.is_empty() {
            None
        } else {
            Some(d.ui_font.clone())
        },
        cjk_font_family: if d.cjk_font.is_empty() {
            None
        } else {
            Some(d.cjk_font.clone())
        },
        mono_font_family: if d.mono_font.is_empty() {
            None
        } else {
            Some(d.mono_font.clone())
        },
        font_scale: sanitize_font_scale(d.font_scale),
    }
}

pub fn store_set_font_settings(store: &mut SettingsStore, font: &FontSettings) {
    let clamped_scale = font.clamped_scale();
    let _ = store.update_builtin(BuiltinModuleId::Display, |b| {
        b.display.ui_font = font.ui_font_family.clone().unwrap_or_default();
        b.display.cjk_font = font.cjk_font_family.clone().unwrap_or_default();
        b.display.mono_font = font.mono_font_family.clone().unwrap_or_default();
        b.display.font_scale = clamped_scale;
    });
}

fn sanitize_font_scale(scale: f32) -> f32 {
    if scale.is_finite() {
        scale.clamp(unbound_theme::MIN_FONT_SCALE, unbound_theme::MAX_FONT_SCALE)
    } else {
        1.0
    }
}

fn sanitize_animation_speed(speed: f32) -> f32 {
    if speed.is_finite() {
        speed.clamp(0.25, unbound_theme::MAX_ANIMATION_SPEED)
    } else {
        1.0
    }
}

#[must_use]
pub fn store_date_time_format_settings(store: &SettingsStore) -> DateTimeFormatSettings {
    let lang = &store.builtin().language;
    let region_policy = match lang.date_time_region {
        CoreDateTimeRegionPolicy::System | CoreDateTimeRegionPolicy::Custom => {
            DateTimeRegionPolicy::FollowSystem
        }
        CoreDateTimeRegionPolicy::AppLocale => DateTimeRegionPolicy::FollowAppLanguage,
    };
    let date_format = match lang.date_format.as_str() {
        "iso" | "iso8601" => DateFormatPreference::Iso8601,
        "ymd_slash" => DateFormatPreference::YmdSlash,
        "ymd_dot" => DateFormatPreference::YmdDot,
        "mdy_slash" => DateFormatPreference::MdySlash,
        "dmy_slash" => DateFormatPreference::DmySlash,
        "dmy_dot" => DateFormatPreference::DmyDot,
        "dmy_dash" => DateFormatPreference::DmyDash,
        "localized_short" => DateFormatPreference::LocalizedShort,
        "localized_medium" => DateFormatPreference::LocalizedMedium,
        "localized_long" => DateFormatPreference::LocalizedLong,
        _ => DateFormatPreference::System,
    };
    let clock_format = match lang.clock_format {
        CoreClockFormat::System => TimeClockPreference::System,
        CoreClockFormat::Hour12 => TimeClockPreference::Hour12,
        CoreClockFormat::Hour24 => TimeClockPreference::Hour24,
    };
    let seconds_display = match lang.seconds_display {
        CoreSecondsDisplay::System => TimeSecondsPreference::System,
        CoreSecondsDisplay::Show => TimeSecondsPreference::Show,
        CoreSecondsDisplay::Hide => TimeSecondsPreference::Hide,
    };
    DateTimeFormatSettings {
        region_policy,
        date_format,
        clock_format,
        seconds_display,
    }
}

pub fn store_set_date_time_format_settings(store: &mut SettingsStore, dt: DateTimeFormatSettings) {
    let region = match dt.region_policy {
        DateTimeRegionPolicy::FollowSystem => CoreDateTimeRegionPolicy::System,
        DateTimeRegionPolicy::FollowAppLanguage => CoreDateTimeRegionPolicy::AppLocale,
    };
    let date_format = match dt.date_format {
        DateFormatPreference::System => "system",
        DateFormatPreference::Iso8601 => "iso",
        DateFormatPreference::YmdSlash => "ymd_slash",
        DateFormatPreference::YmdDot => "ymd_dot",
        DateFormatPreference::MdySlash => "mdy_slash",
        DateFormatPreference::DmySlash => "dmy_slash",
        DateFormatPreference::DmyDot => "dmy_dot",
        DateFormatPreference::DmyDash => "dmy_dash",
        DateFormatPreference::LocalizedShort => "localized_short",
        DateFormatPreference::LocalizedMedium => "localized_medium",
        DateFormatPreference::LocalizedLong => "localized_long",
    };
    let clock_format = match dt.clock_format {
        TimeClockPreference::System => CoreClockFormat::System,
        TimeClockPreference::Hour12 => CoreClockFormat::Hour12,
        TimeClockPreference::Hour24 => CoreClockFormat::Hour24,
    };
    let seconds_display = match dt.seconds_display {
        TimeSecondsPreference::System => CoreSecondsDisplay::System,
        TimeSecondsPreference::Show => CoreSecondsDisplay::Show,
        TimeSecondsPreference::Hide => CoreSecondsDisplay::Hide,
    };
    let _ = store.update_builtin(BuiltinModuleId::Language, |b| {
        b.language.date_time_region = region;
        b.language.date_format = date_format.to_owned();
        b.language.clock_format = clock_format;
        b.language.seconds_display = seconds_display;
    });
}

#[must_use]
pub fn store_motion_settings(store: &SettingsStore) -> MotionSettings {
    let app = &store.builtin().appearance;
    let extras = read_ui_appearance_extras(store);
    let mut categories = extras.motion_categories.unwrap_or_default();
    categories.movement.enabled = app.anim_movement;
    categories.surface_fade.enabled = app.anim_surface_fade;
    categories.scrolling.enabled = app.anim_scrolling;
    categories.decorative.enabled = app.anim_decorative;
    categories.layout_transition.enabled = app.anim_layout_transition;
    let reduced_motion = match app.reduced_motion {
        ReducedMotionPolicy::System => ReducedMotionMode::FollowSystem,
        ReducedMotionPolicy::Reduce => ReducedMotionMode::AlwaysOn,
        ReducedMotionPolicy::Full => ReducedMotionMode::AlwaysOff,
    };
    MotionSettings {
        enabled: app.animations_enabled,
        animation_speed: sanitize_animation_speed(app.animation_speed),
        reduced_motion,
        categories,
    }
}

pub fn store_set_motion_settings(store: &mut SettingsStore, motion: &MotionSettings) {
    let reduced_motion = match motion.reduced_motion {
        ReducedMotionMode::FollowSystem => ReducedMotionPolicy::System,
        ReducedMotionMode::AlwaysOn => ReducedMotionPolicy::Reduce,
        ReducedMotionMode::AlwaysOff => ReducedMotionPolicy::Full,
    };
    let safe_speed = sanitize_animation_speed(motion.animation_speed);
    let _ = store.update_builtin(BuiltinModuleId::Appearance, |b| {
        b.appearance.animations_enabled = motion.enabled;
        b.appearance.animation_speed = safe_speed;
        b.appearance.reduced_motion = reduced_motion;
        b.appearance.anim_movement = motion.categories.movement.enabled;
        b.appearance.anim_surface_fade = motion.categories.surface_fade.enabled;
        b.appearance.anim_scrolling = motion.categories.scrolling.enabled;
        b.appearance.anim_decorative = motion.categories.decorative.enabled;
        b.appearance.anim_layout_transition = motion.categories.layout_transition.enabled;
    });
    let mut extras = read_ui_appearance_extras(store);
    extras.motion_categories = Some(motion.categories);
    let _ = store.set_namespace(UI_APPEARANCE_EXT_NAMESPACE, &extras);
}

#[must_use]
pub const fn store_devtools_policy(store: &SettingsStore) -> DevToolsPolicy {
    match store.builtin().prompts_and_behavior.devtools_policy {
        DevToolsAccessPolicy::Disabled => DevToolsPolicy::Disabled,
        DevToolsAccessPolicy::OnDemand => DevToolsPolicy::HotkeyOnly,
        DevToolsAccessPolicy::AlwaysEnabled => DevToolsPolicy::Enabled,
    }
}

pub fn store_set_devtools_policy(store: &mut SettingsStore, policy: DevToolsPolicy) {
    let core_policy = devtools_policy_to_core(policy);
    let _ = store.update_builtin(BuiltinModuleId::PromptsAndBehavior, |b| {
        b.prompts_and_behavior.devtools_policy = core_policy;
    });
}

#[must_use]
pub const fn store_window_close_policy(store: &SettingsStore) -> Option<&'static str> {
    match store.builtin().prompts_and_behavior.window_close_policy {
        WindowClosePolicy::Ask => None,
        WindowClosePolicy::MinimizeToTray => Some(PROMPT_ACTION_WINDOW_CLOSE_MINIMIZE_TO_TRAY),
        WindowClosePolicy::Exit => Some(PROMPT_ACTION_WINDOW_CLOSE_EXIT),
    }
}

pub fn store_set_window_close_policy(store: &mut SettingsStore, action: Option<&str>) {
    let _ = store.update_builtin(BuiltinModuleId::PromptsAndBehavior, |b| match action {
        Some(PROMPT_ACTION_WINDOW_CLOSE_MINIMIZE_TO_TRAY) => {
            b.prompts_and_behavior.window_close_policy = WindowClosePolicy::MinimizeToTray;
            b.prompts_and_behavior.remembered_decisions.insert(
                PROMPT_ID_WINDOW_CLOSE.to_owned(),
                PROMPT_ACTION_WINDOW_CLOSE_MINIMIZE_TO_TRAY.to_owned(),
            );
        }
        Some(PROMPT_ACTION_WINDOW_CLOSE_EXIT) => {
            b.prompts_and_behavior.window_close_policy = WindowClosePolicy::Exit;
            b.prompts_and_behavior.remembered_decisions.insert(
                PROMPT_ID_WINDOW_CLOSE.to_owned(),
                PROMPT_ACTION_WINDOW_CLOSE_EXIT.to_owned(),
            );
        }
        None => {
            b.prompts_and_behavior.window_close_policy = WindowClosePolicy::Ask;
            b.prompts_and_behavior
                .remembered_decisions
                .remove(PROMPT_ID_WINDOW_CLOSE);
        }
        Some(_) => {}
    });
}

#[must_use]
pub const fn devtools_policy_to_core(policy: DevToolsPolicy) -> DevToolsAccessPolicy {
    match policy {
        DevToolsPolicy::Disabled => DevToolsAccessPolicy::Disabled,
        DevToolsPolicy::HotkeyOnly => DevToolsAccessPolicy::OnDemand,
        DevToolsPolicy::Enabled => DevToolsAccessPolicy::AlwaysEnabled,
    }
}

#[must_use]
pub fn store_loading_feedback(store: &SettingsStore) -> LoadingFeedbackSettings {
    let extras = read_ui_prompts_extras(store);
    let delay_ms = if extras.loading_delay_explicit {
        store.builtin().prompts_and_behavior.loading_delay_ms
    } else {
        DEFAULT_LOADING_FEEDBACK_DELAY_MS
    };
    let min_visible_ms = extras
        .loading_min_visible_ms
        .unwrap_or(DEFAULT_LOADING_FEEDBACK_MIN_VISIBLE_MS);
    LoadingFeedbackSettings {
        delay_ms,
        min_visible_ms,
    }
    .normalized()
}

pub fn store_set_loading_feedback(store: &mut SettingsStore, lf: LoadingFeedbackSettings) {
    let norm = lf.normalized();
    let _ = store.update_builtin(BuiltinModuleId::PromptsAndBehavior, |b| {
        b.prompts_and_behavior.loading_delay_ms = norm.delay_ms;
    });
    let extras = UiPromptsExtras {
        loading_min_visible_ms: Some(norm.min_visible_ms),
        loading_delay_explicit: true,
    };
    let _ = store.set_namespace(UI_PROMPTS_EXT_NAMESPACE, &extras);
}

pub fn store_set_update_settings(
    store: &mut SettingsStore,
    channel: &UpdateChannel,
    auto_check: bool,
    auto_download: bool,
    apply_on_exit: bool,
) {
    let _ = store.update_builtin(BuiltinModuleId::Updates, |b| {
        b.updates.channel = channel.clone();
        b.updates.auto_check = auto_check;
        b.updates.auto_download = auto_download;
        b.updates.apply_on_exit = apply_on_exit;
    });
}

#[must_use]
pub fn store_prompt_decision_store(
    store: &SettingsStore,
    session_decisions: &PromptDecisionStore,
) -> PromptDecisionStore {
    let mut merged = PromptDecisionStore::default();
    let pb = &store.builtin().prompts_and_behavior;
    for (prompt_id, action_id) in &pb.remembered_decisions {
        let _ = merged.remember_with_scope(
            prompt_id.clone(),
            action_id.clone(),
            PromptSuppressionScope::Persistent,
        );
    }
    match pb.window_close_policy {
        WindowClosePolicy::Ask => {}
        WindowClosePolicy::MinimizeToTray => {
            let _ =
                merged.set_window_close_action(Some(PROMPT_ACTION_WINDOW_CLOSE_MINIMIZE_TO_TRAY));
        }
        WindowClosePolicy::Exit => {
            let _ = merged.set_window_close_action(Some(PROMPT_ACTION_WINDOW_CLOSE_EXIT));
        }
    }
    for record in session_decisions.all_entries() {
        if record.scope == PromptSuppressionScope::SessionOnly {
            let _ = merged.remember_with_scope(
                record.prompt_id,
                record.action_id,
                PromptSuppressionScope::SessionOnly,
            );
        }
    }
    merged
}

pub fn store_sync_network_section(store: &mut SettingsStore, draft: &NetworkSettingsState) {
    let mirrors: Vec<MirrorRule> = draft
        .mirror_rules
        .iter()
        .map(|m| MirrorRule {
            id: m.id.clone(),
            name: m.name.clone(),
            enabled: m.enabled,
            hosts: m.source_hosts.clone(),
            target_template: m.target.clone(),
        })
        .collect();
    let bypass_joined = draft.proxy.bypass_list.join(",");
    let download_mode = draft.download_concurrency_mode;
    let download_manual_threads = draft.normalized_download_manual_threads();
    let download_adaptive_max_threads = draft.normalized_download_adaptive_max_threads();
    let _ = store.update_builtin(BuiltinModuleId::Network, |b| {
        b.network.profile_mode = draft.profile_mode;
        b.network.proxy_mode = draft.proxy.mode;
        b.network.proxy_protocol = draft.proxy.protocol;
        b.network.proxy_host = draft.proxy.host.clone();
        b.network.proxy_port = draft.proxy.port;
        b.network.proxy_username = draft.proxy.username.clone();
        if !draft.proxy.password_draft.is_empty() {
            b.network.proxy_password = draft.proxy.password_draft.clone();
        }
        b.network.proxy_bypass = bypass_joined;
        b.network.timeout_secs = u32::from(draft.proxy.clamped_timeout_secs());
        b.network.download_concurrency_mode = download_mode;
        b.network.download_manual_threads = download_manual_threads;
        b.network.download_adaptive_max_threads = download_adaptive_max_threads;
        b.network.mirrors = mirrors;
    });
}
