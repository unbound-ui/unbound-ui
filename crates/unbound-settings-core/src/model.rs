use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

pub const DEFAULT_MCP_PORT: u16 = 18420;
pub const DEFAULT_NETWORK_TIMEOUT_SECS: u32 = 30;
pub const DEFAULT_MAX_CACHE_MB: u32 = 2048;

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SidebarZone {
    Experience,
    App,
    System,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BuiltinModuleId {
    Appearance,
    Background,
    Display,
    Language,
    Workspace,
    InputAndSearch,
    Shortcuts,
    Network,
    PromptsAndBehavior,
    Storage,
    Diagnostics,
    Mcp,
    SystemAndPermissions,
    Installation,
    Updates,
}

impl BuiltinModuleId {
    pub const ALL: [Self; 15] = [
        Self::Appearance,
        Self::Background,
        Self::Display,
        Self::Language,
        Self::Workspace,
        Self::InputAndSearch,
        Self::Shortcuts,
        Self::Network,
        Self::PromptsAndBehavior,
        Self::Storage,
        Self::Diagnostics,
        Self::Mcp,
        Self::SystemAndPermissions,
        Self::Installation,
        Self::Updates,
    ];

    #[must_use]
    pub const fn id(self) -> &'static str {
        match self {
            Self::Appearance => "appearance",
            Self::Background => "background",
            Self::Display => "display",
            Self::Language => "language",
            Self::Workspace => "workspace",
            Self::InputAndSearch => "input_and_search",
            Self::Shortcuts => "shortcuts",
            Self::Network => "network",
            Self::PromptsAndBehavior => "prompts_and_behavior",
            Self::Storage => "storage",
            Self::Diagnostics => "diagnostics",
            Self::Mcp => "mcp",
            Self::SystemAndPermissions => "system_and_permissions",
            Self::Installation => "installation",
            Self::Updates => "updates",
        }
    }

    #[must_use]
    pub fn from_id(id: &str) -> Option<Self> {
        match id {
            "appearance" => Some(Self::Appearance),
            "background" => Some(Self::Background),
            "display" => Some(Self::Display),
            "language" => Some(Self::Language),
            "workspace" => Some(Self::Workspace),
            "input_and_search" => Some(Self::InputAndSearch),
            "shortcuts" => Some(Self::Shortcuts),
            "network" => Some(Self::Network),
            "prompts_and_behavior" => Some(Self::PromptsAndBehavior),
            "storage" => Some(Self::Storage),
            "diagnostics" => Some(Self::Diagnostics),
            "mcp" => Some(Self::Mcp),
            "system_and_permissions" => Some(Self::SystemAndPermissions),
            "installation" => Some(Self::Installation),
            "updates" => Some(Self::Updates),
            _ => None,
        }
    }

    #[must_use]
    pub const fn default_zone(self) -> SidebarZone {
        match self {
            Self::Appearance | Self::Background | Self::Display | Self::Language => {
                SidebarZone::Experience
            }
            Self::Workspace | Self::InputAndSearch | Self::Shortcuts => SidebarZone::App,
            Self::Network
            | Self::PromptsAndBehavior
            | Self::Storage
            | Self::Diagnostics
            | Self::Mcp
            | Self::SystemAndPermissions
            | Self::Installation
            | Self::Updates => SidebarZone::System,
        }
    }

    #[must_use]
    pub const fn is_conditional(self) -> bool {
        matches!(
            self,
            Self::Shortcuts
                | Self::Diagnostics
                | Self::Mcp
                | Self::SystemAndPermissions
                | Self::Installation
        )
    }
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ThemeMode {
    #[default]
    System,
    Light,
    Dark,
    HighContrast,
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SurfaceStyle {
    #[default]
    Standard,
    Translucent,
    Solid,
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AccentSource {
    #[default]
    System,
    Brand,
    Custom,
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BackdropPreference {
    None,
    #[default]
    Mica,
    #[serde(alias = "mica_alt")]
    Tabbed,
    Acrylic,
    System,
    Transparent,
}

impl BackdropPreference {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Mica => "mica",
            Self::Tabbed => "tabbed",
            Self::Acrylic => "acrylic",
            Self::System => "system",
            Self::Transparent => "transparent",
        }
    }

    #[must_use]
    pub fn parse_or_default(raw: &str) -> Self {
        let trimmed = raw.trim();
        if trimmed.eq_ignore_ascii_case("none") {
            Self::None
        } else if trimmed.eq_ignore_ascii_case("mica") {
            Self::Mica
        } else if trimmed.eq_ignore_ascii_case("tabbed") || trimmed.eq_ignore_ascii_case("mica_alt")
        {
            Self::Tabbed
        } else if trimmed.eq_ignore_ascii_case("acrylic") {
            Self::Acrylic
        } else if trimmed.eq_ignore_ascii_case("system") {
            Self::System
        } else if trimmed.eq_ignore_ascii_case("transparent") {
            Self::Transparent
        } else {
            Self::default()
        }
    }
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PageBackgroundMode {
    #[default]
    FollowWindow,
    Solid,
}

impl PageBackgroundMode {
    #[must_use]
    pub const fn as_str(&self) -> &'static str {
        match self {
            Self::FollowWindow => "follow_window",
            Self::Solid => "solid",
        }
    }

    #[must_use]
    pub fn parse_or_default(raw: &str) -> Self {
        if raw.trim().eq_ignore_ascii_case("solid") {
            Self::Solid
        } else {
            Self::FollowWindow
        }
    }
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CornerPreset {
    Sharp,
    #[default]
    Rounded,
    Soft,
    Custom,
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FocusRingPolicy {
    #[default]
    KeyboardOnly,
    Always,
    HighContrast,
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReducedMotionPolicy {
    #[default]
    System,
    Reduce,
    Full,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppearanceSection {
    pub theme: ThemeMode,
    pub surface_style: SurfaceStyle,
    pub accent_source: AccentSource,
    pub accent_custom_rgb: u32,
    pub recent_accent_colors: Vec<u32>,
    pub title_bar_accent: bool,
    pub backdrop: BackdropPreference,
    pub backdrop_strength: f32,
    #[serde(default)]
    pub page_background_mode: PageBackgroundMode,
    pub corner_preset: CornerPreset,
    pub corner_scale: f32,
    pub corner_superellipse_n: f32,
    pub outline_primary_width: f32,
    pub outline_outset_gap: f32,
    pub focus_policy: FocusRingPolicy,
    pub animations_enabled: bool,
    pub reduced_motion: ReducedMotionPolicy,
    pub animation_speed: f32,
    pub anim_movement: bool,
    pub anim_surface_fade: bool,
    pub anim_scrolling: bool,
    pub anim_decorative: bool,
    pub anim_layout_transition: bool,
}

impl Default for AppearanceSection {
    fn default() -> Self {
        Self {
            theme: ThemeMode::System,
            surface_style: SurfaceStyle::Standard,
            accent_source: AccentSource::System,
            accent_custom_rgb: 0x0000_78D4,
            recent_accent_colors: Vec::new(),
            title_bar_accent: false,
            backdrop: BackdropPreference::Mica,
            backdrop_strength: 1.0,
            page_background_mode: PageBackgroundMode::FollowWindow,
            corner_preset: CornerPreset::Rounded,
            corner_scale: 1.0,
            corner_superellipse_n: 4.0,
            outline_primary_width: 1.0,
            outline_outset_gap: 0.0,
            focus_policy: FocusRingPolicy::KeyboardOnly,
            animations_enabled: true,
            reduced_motion: ReducedMotionPolicy::System,
            animation_speed: 1.0,
            anim_movement: true,
            anim_surface_fade: true,
            anim_scrolling: true,
            anim_decorative: true,
            anim_layout_transition: true,
        }
    }
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BackgroundSource {
    #[serde(alias = "FollowDesktop")]
    FollowDesktop,
    #[default]
    #[serde(alias = "Custom")]
    Custom,
}

pub const MIN_LIVE_MOTION_DENSITY: f32 = 0.4;
pub const MAX_LIVE_MOTION_DENSITY: f32 = 3.0;
pub const DEFAULT_LIVE_MOTION_DENSITY: f32 = 1.2;

#[must_use]
pub fn clamp_live_motion_density(value: f32) -> f32 {
    if value.is_finite() {
        value.clamp(MIN_LIVE_MOTION_DENSITY, MAX_LIVE_MOTION_DENSITY)
    } else {
        DEFAULT_LIVE_MOTION_DENSITY
    }
}

const fn default_live_motion_density() -> f32 {
    DEFAULT_LIVE_MOTION_DENSITY
}

fn deserialize_live_motion_density<'de, D>(deserializer: D) -> Result<f32, D::Error>
where
    D: serde::Deserializer<'de>,
{
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum DensityCompat {
        Float(f32),
        Legacy(String),
    }

    match Option::<DensityCompat>::deserialize(deserializer)? {
        Some(DensityCompat::Float(v)) => Ok(clamp_live_motion_density(v)),
        Some(DensityCompat::Legacy(s)) => {
            let trimmed = s.trim();
            let v = if trimmed.eq_ignore_ascii_case("simple") {
                0.55
            } else if trimmed.eq_ignore_ascii_case("medium") {
                0.78
            } else if trimmed.eq_ignore_ascii_case("dense") {
                1.0
            } else if trimmed.eq_ignore_ascii_case("ultra_dense") {
                1.38
            } else {
                trimmed
                    .parse::<f32>()
                    .unwrap_or(DEFAULT_LIVE_MOTION_DENSITY)
            };
            Ok(clamp_live_motion_density(v))
        }
        None => Ok(DEFAULT_LIVE_MOTION_DENSITY),
    }
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum LiveMotionDimension {
    #[serde(rename = "2d", alias = "dim_2d", alias = "Dim2D")]
    Dim2D,
    #[default]
    #[serde(rename = "3d", alias = "dim_3d", alias = "Dim3D")]
    Dim3D,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LiveMotionSection {
    pub preset_id: String,
    pub sync_accent_color: bool,
    #[serde(default)]
    pub custom_color_rgb: Option<u32>,
    pub speed: f32,
    #[serde(
        default = "default_live_motion_density",
        deserialize_with = "deserialize_live_motion_density"
    )]
    pub density: f32,
    pub dimension: LiveMotionDimension,
    pub rotate_3d: bool,
    #[serde(default = "default_slow_when_unfocused")]
    pub slow_when_unfocused: bool,
}

const fn default_slow_when_unfocused() -> bool {
    true
}

impl Default for LiveMotionSection {
    fn default() -> Self {
        Self {
            preset_id: "vector_field".to_owned(),
            sync_accent_color: true,
            custom_color_rgb: None,
            speed: 1.0,
            density: DEFAULT_LIVE_MOTION_DENSITY,
            dimension: LiveMotionDimension::Dim3D,
            rotate_3d: true,
            slow_when_unfocused: true,
        }
    }
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BackgroundMode {
    #[default]
    #[serde(alias = "FollowDesktop", alias = "follow_desktop")]
    None,
    Picture,
    SolidColor,
    Slideshow,
    LiveMotion,
    Video,
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BackgroundFit {
    #[default]
    Fill,
    Fit,
    Stretch,
    Tile,
    Center,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BackgroundSection {
    pub mode: BackgroundMode,
    #[serde(default)]
    pub picture_source: BackgroundSource,
    pub picture_path: String,
    #[serde(default)]
    pub slideshow_source: BackgroundSource,
    pub slideshow_dir: String,
    #[serde(default)]
    pub live_motion: LiveMotionSection,
    pub video_path: String,
    #[serde(default)]
    pub solid_color_source: BackgroundSource,
    pub solid_color_rgb: u32,
    pub fit: BackgroundFit,
    pub blur: f32,
    pub opacity: f32,
    pub scrim: f32,
    pub slideshow_interval_secs: u32,
}

impl Default for BackgroundSection {
    fn default() -> Self {
        Self {
            mode: BackgroundMode::None,
            picture_source: BackgroundSource::Custom,
            picture_path: String::new(),
            slideshow_source: BackgroundSource::Custom,
            slideshow_dir: String::new(),
            live_motion: LiveMotionSection::default(),
            video_path: String::new(),
            solid_color_source: BackgroundSource::Custom,
            solid_color_rgb: 0x0020_2020,
            fit: BackgroundFit::Fill,
            blur: 0.0,
            opacity: 1.0,
            scrim: 0.25,
            slideshow_interval_secs: 600,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DisplaySection {
    pub ui_scale: f32,
    pub ui_font: String,
    #[serde(default)]
    pub cjk_font: String,
    pub mono_font: String,
    pub font_scale: f32,
    #[serde(default)]
    pub frame_pacing: serde_json::Value,
}

impl Default for DisplaySection {
    fn default() -> Self {
        Self {
            ui_scale: 1.0,
            ui_font: String::new(),
            cjk_font: String::new(),
            mono_font: String::new(),
            font_scale: 1.0,
            frame_pacing: serde_json::Value::Null,
        }
    }
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DateTimeRegionPolicy {
    #[default]
    System,
    AppLocale,
    Custom,
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ClockFormat {
    #[default]
    System,
    Hour12,
    Hour24,
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SecondsDisplay {
    #[default]
    System,
    Show,
    Hide,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct LanguageSection {
    pub locale: String,
    pub date_time_region: DateTimeRegionPolicy,
    pub date_format: String,
    pub clock_format: ClockFormat,
    pub seconds_display: SecondsDisplay,
}

impl Default for LanguageSection {
    fn default() -> Self {
        Self {
            locale: "auto".to_owned(),
            date_time_region: DateTimeRegionPolicy::System,
            date_format: "system".to_owned(),
            clock_format: ClockFormat::System,
            seconds_display: SecondsDisplay::System,
        }
    }
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NetworkProfileMode {
    #[default]
    #[serde(alias = "Shared")]
    Shared,
    #[serde(alias = "Independent", alias = "AppOverride", alias = "app_override")]
    Independent,
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProxyMode {
    #[default]
    #[serde(alias = "System", alias = "Auto", alias = "auto")]
    System,
    #[serde(alias = "Direct")]
    Direct,
    #[serde(alias = "Manual")]
    Manual,
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProxyProtocol {
    #[default]
    #[serde(alias = "Http")]
    Http,
    #[serde(alias = "Https")]
    Https,
    #[serde(alias = "Socks5")]
    Socks5,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct MirrorRule {
    pub id: String,
    pub name: String,
    pub enabled: bool,
    pub hosts: Vec<String>,
    pub target_template: String,
}

pub const DEFAULT_DOWNLOAD_MANUAL_THREADS: u8 = 1;
pub const MIN_DOWNLOAD_MANUAL_THREADS: u8 = 1;
pub const MAX_DOWNLOAD_THREADS: u8 = 16;
pub const MIN_DOWNLOAD_ADAPTIVE_MAX_THREADS: u8 = 2;

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DownloadConcurrencyMode {
    Manual,
    #[default]
    Adaptive,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct NetworkSection {
    pub profile_mode: NetworkProfileMode,
    pub proxy_mode: ProxyMode,
    pub proxy_protocol: ProxyProtocol,
    pub proxy_host: String,
    pub proxy_port: u16,
    pub proxy_username: String,
    pub proxy_password: String,
    pub proxy_bypass: String,
    pub timeout_secs: u32,
    pub download_concurrency_mode: DownloadConcurrencyMode,
    pub download_manual_threads: u8,
    pub download_adaptive_max_threads: u8,
    pub mirrors: Vec<MirrorRule>,
}

impl Default for NetworkSection {
    fn default() -> Self {
        Self {
            profile_mode: NetworkProfileMode::Shared,
            proxy_mode: ProxyMode::System,
            proxy_protocol: ProxyProtocol::Http,
            proxy_host: String::new(),
            proxy_port: 7890,
            proxy_username: String::new(),
            proxy_password: String::new(),
            proxy_bypass: "localhost,127.0.0.1".to_owned(),
            timeout_secs: DEFAULT_NETWORK_TIMEOUT_SECS,
            download_concurrency_mode: DownloadConcurrencyMode::Adaptive,
            download_manual_threads: DEFAULT_DOWNLOAD_MANUAL_THREADS,
            download_adaptive_max_threads: 0,
            mirrors: Vec::new(),
        }
    }
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WindowClosePolicy {
    #[default]
    Ask,
    MinimizeToTray,
    Exit,
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DevToolsAccessPolicy {
    Disabled,
    OnDemand,
    #[default]
    AlwaysEnabled,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PromptsAndBehaviorSection {
    pub window_close_policy: WindowClosePolicy,
    pub remembered_decisions: BTreeMap<String, String>,
    pub devtools_policy: DevToolsAccessPolicy,
    pub loading_delay_ms: u32,
    pub single_click_cooldown_ms: u32,
}

impl Default for PromptsAndBehaviorSection {
    fn default() -> Self {
        Self {
            window_close_policy: WindowClosePolicy::Ask,
            remembered_decisions: BTreeMap::new(),
            devtools_policy: DevToolsAccessPolicy::AlwaysEnabled,
            loading_delay_ms: 150,
            single_click_cooldown_ms: 0,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct InstallationSection {
    pub auto_refresh_on_enter: bool,
    pub preferred_artifacts: Vec<String>,
}

impl Default for InstallationSection {
    fn default() -> Self {
        Self {
            auto_refresh_on_enter: true,
            preferred_artifacts: Vec::new(),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UpdateChannel {
    #[default]
    #[serde(alias = "Stable")]
    Stable,
    #[serde(
        alias = "Preview",
        alias = "Beta",
        alias = "Nightly",
        alias = "beta",
        alias = "nightly",
        alias = "prerelease"
    )]
    Preview,
    #[serde(alias = "Custom")]
    Custom(String),
}

impl UpdateChannel {
    #[must_use]
    pub fn as_str(&self) -> &str {
        match self {
            Self::Stable => "stable",
            Self::Preview => "preview",
            Self::Custom(name) => name.as_str(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct UpdatesSection {
    pub channel: UpdateChannel,
    pub auto_check: bool,
    pub auto_download: bool,
    pub apply_on_exit: bool,
}

impl Default for UpdatesSection {
    fn default() -> Self {
        Self {
            channel: UpdateChannel::Stable,
            auto_check: true,
            auto_download: false,
            apply_on_exit: true,
        }
    }
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PagePersistencePolicy {
    #[default]
    RestoreAll,
    PinnedOnly,
    CleanStart,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct WorkspaceSection {
    pub restore_session: bool,
    pub confirm_multi_tab_close: bool,
    pub max_recent_tabs: u32,
    pub tab_min_width: u32,
    pub tab_max_width: u32,
    pub vertical_tabs: bool,
    pub vertical_tabs_pinned: bool,
    pub vertical_tabs_width: u32,
    pub tab_hover_preview: bool,
    pub tab_live_preview: bool,
    pub show_welcome_on_startup: bool,
    pub page_persistence_policy: PagePersistencePolicy,
}

impl Default for WorkspaceSection {
    fn default() -> Self {
        Self {
            restore_session: true,
            confirm_multi_tab_close: true,
            max_recent_tabs: 30,
            tab_min_width: 96,
            tab_max_width: 240,
            vertical_tabs: false,
            vertical_tabs_pinned: true,
            vertical_tabs_width: 240,
            tab_hover_preview: true,
            tab_live_preview: false,
            show_welcome_on_startup: true,
            page_persistence_policy: PagePersistencePolicy::RestoreAll,
        }
    }
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ContextMenuMode {
    #[default]
    Compact,
    Full,
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ShuangpinScheme {
    #[default]
    Microsoft,
    Xiaohe,
    Ziranma,
    Sogou,
    SmartAbc,
    Ziguang,
}

impl ShuangpinScheme {
    pub const ALL: [Self; 6] = [
        Self::Microsoft,
        Self::Xiaohe,
        Self::Ziranma,
        Self::Sogou,
        Self::SmartAbc,
        Self::Ziguang,
    ];

    #[must_use]
    pub const fn id(self) -> &'static str {
        match self {
            Self::Microsoft => "microsoft",
            Self::Xiaohe => "xiaohe",
            Self::Ziranma => "ziranma",
            Self::Sogou => "sogou",
            Self::SmartAbc => "smart_abc",
            Self::Ziguang => "ziguang",
        }
    }

    #[must_use]
    pub fn from_id(id: &str) -> Option<Self> {
        match id {
            "microsoft" => Some(Self::Microsoft),
            "xiaohe" => Some(Self::Xiaohe),
            "ziranma" => Some(Self::Ziranma),
            "sogou" => Some(Self::Sogou),
            "smart_abc" => Some(Self::SmartAbc),
            "ziguang" => Some(Self::Ziguang),
            _ => None,
        }
    }
}

pub const MIN_DRAG_GUARD_START_DP: f64 = 5.0;
pub const MIN_DRAG_GUARD_INTENT_MS: u64 = 120;
pub const MIN_DRAG_GUARD_TARGET_DWELL_MS: u64 = 40;
pub const MIN_DRAG_GUARD_DESTRUCTIVE_HOLD_MS: u64 = 250;
pub const MIN_DRAG_GUARD_ORIGIN_CANCEL_RADIUS_DP: f64 = 8.0;

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DragGuardPresetSetting {
    Relaxed,
    #[default]
    Standard,
    Strict,
}

impl DragGuardPresetSetting {
    pub const ALL: [Self; 3] = [Self::Relaxed, Self::Standard, Self::Strict];

    #[must_use]
    pub const fn id(self) -> &'static str {
        match self {
            Self::Relaxed => "relaxed",
            Self::Standard => "standard",
            Self::Strict => "strict",
        }
    }

    #[must_use]
    pub fn from_id(id: &str) -> Option<Self> {
        match id {
            "relaxed" => Some(Self::Relaxed),
            "standard" => Some(Self::Standard),
            "strict" => Some(Self::Strict),
            _ => None,
        }
    }
}

fn default_drag_guard_enabled() -> bool {
    true
}

#[derive(Clone, Debug, Deserialize)]
#[serde(default)]
struct DragGuardSettingsRaw {
    #[serde(default = "default_drag_guard_enabled")]
    enabled: bool,
    preset: DragGuardPresetSetting,
    drag_start_dp: Option<f64>,
    min_intent_ms: Option<u64>,
    mutating_dwell_ms: Option<u64>,
    mutating_chain_dwell_ms: Option<u64>,
    destructive_hold_ms: Option<u64>,
    origin_cancel_radius_dp: Option<f64>,
}

impl Default for DragGuardSettingsRaw {
    fn default() -> Self {
        Self {
            enabled: true,
            preset: DragGuardPresetSetting::Standard,
            drag_start_dp: None,
            min_intent_ms: None,
            mutating_dwell_ms: None,
            mutating_chain_dwell_ms: None,
            destructive_hold_ms: None,
            origin_cancel_radius_dp: None,
        }
    }
}

fn clamp_guard_dp(value: f64, floor: f64, fallback: f64) -> f64 {
    if value.is_finite() {
        value.max(floor)
    } else {
        fallback.max(floor)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(from = "DragGuardSettingsRaw")]
pub struct DragGuardSettings {
    pub enabled: bool,
    pub preset: DragGuardPresetSetting,
    pub drag_start_dp: f64,
    pub min_intent_ms: u64,
    pub mutating_dwell_ms: u64,
    pub mutating_chain_dwell_ms: u64,
    pub destructive_hold_ms: u64,
    pub origin_cancel_radius_dp: f64,
}

impl Default for DragGuardSettings {
    fn default() -> Self {
        Self::from_preset(DragGuardPresetSetting::Standard)
    }
}

impl From<DragGuardSettingsRaw> for DragGuardSettings {
    fn from(raw: DragGuardSettingsRaw) -> Self {
        let base = Self::from_preset(raw.preset);
        Self {
            enabled: raw.enabled,
            preset: raw.preset,
            drag_start_dp: raw.drag_start_dp.unwrap_or(base.drag_start_dp),
            min_intent_ms: raw.min_intent_ms.unwrap_or(base.min_intent_ms),
            mutating_dwell_ms: raw.mutating_dwell_ms.unwrap_or(base.mutating_dwell_ms),
            mutating_chain_dwell_ms: raw
                .mutating_chain_dwell_ms
                .unwrap_or(base.mutating_chain_dwell_ms),
            destructive_hold_ms: raw.destructive_hold_ms.unwrap_or(base.destructive_hold_ms),
            origin_cancel_radius_dp: raw
                .origin_cancel_radius_dp
                .unwrap_or(base.origin_cancel_radius_dp),
        }
        .sanitized()
    }
}

impl DragGuardSettings {
    #[must_use]
    pub const fn from_preset(preset: DragGuardPresetSetting) -> Self {
        match preset {
            DragGuardPresetSetting::Relaxed => Self {
                enabled: true,
                preset,
                drag_start_dp: 6.0,
                min_intent_ms: 140,
                mutating_dwell_ms: 80,
                mutating_chain_dwell_ms: 50,
                destructive_hold_ms: 350,
                origin_cancel_radius_dp: 10.0,
            },
            DragGuardPresetSetting::Standard => Self {
                enabled: true,
                preset,
                drag_start_dp: 8.0,
                min_intent_ms: 280,
                mutating_dwell_ms: 220,
                mutating_chain_dwell_ms: 140,
                destructive_hold_ms: 500,
                origin_cancel_radius_dp: 14.0,
            },
            DragGuardPresetSetting::Strict => Self {
                enabled: true,
                preset,
                drag_start_dp: 10.0,
                min_intent_ms: 360,
                mutating_dwell_ms: 300,
                mutating_chain_dwell_ms: 180,
                destructive_hold_ms: 700,
                origin_cancel_radius_dp: 18.0,
            },
        }
    }

    #[must_use]
    pub fn with_enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    pub fn apply_preset(&mut self, preset: DragGuardPresetSetting) {
        let enabled = self.enabled;
        *self = Self::from_preset(preset);
        self.enabled = enabled;
    }

    #[must_use]
    pub fn sanitized(mut self) -> Self {
        let fallback = Self::from_preset(self.preset);
        self.drag_start_dp = clamp_guard_dp(
            self.drag_start_dp,
            MIN_DRAG_GUARD_START_DP,
            fallback.drag_start_dp,
        );
        self.min_intent_ms = self.min_intent_ms.max(MIN_DRAG_GUARD_INTENT_MS);
        self.mutating_dwell_ms = self.mutating_dwell_ms.max(MIN_DRAG_GUARD_TARGET_DWELL_MS);
        self.mutating_chain_dwell_ms = self
            .mutating_chain_dwell_ms
            .max(MIN_DRAG_GUARD_TARGET_DWELL_MS)
            .min(self.mutating_dwell_ms);
        self.destructive_hold_ms = self
            .destructive_hold_ms
            .max(MIN_DRAG_GUARD_DESTRUCTIVE_HOLD_MS);
        self.origin_cancel_radius_dp = clamp_guard_dp(
            self.origin_cancel_radius_dp,
            MIN_DRAG_GUARD_ORIGIN_CANCEL_RADIUS_DP,
            fallback.origin_cancel_radius_dp,
        );
        self
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct InputAndSearchSection {
    pub wheel_scroll_multiplier: f32,
    pub mouse_drag_threshold_px: u32,
    pub drag_guard: DragGuardSettings,
    pub single_click_cooldown_ms: u32,
    pub default_context_menu_mode: ContextMenuMode,
    pub show_dropdown_shortcut_footer: bool,
    pub search_quanpin_enabled: bool,
    pub search_shuangpin_enabled: bool,
    pub search_shuangpin_scheme: ShuangpinScheme,
    pub search_initials_enabled: bool,
}

impl Default for InputAndSearchSection {
    fn default() -> Self {
        Self {
            wheel_scroll_multiplier: 1.0,
            mouse_drag_threshold_px: 4,
            drag_guard: DragGuardSettings::default(),
            single_click_cooldown_ms: 0,
            default_context_menu_mode: ContextMenuMode::Compact,
            show_dropdown_shortcut_footer: true,
            search_quanpin_enabled: true,
            search_shuangpin_enabled: false,
            search_shuangpin_scheme: ShuangpinScheme::Microsoft,
            search_initials_enabled: true,
        }
    }
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DataRootMode {
    #[default]
    Standard,
    Portable,
    Custom,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct StorageSection {
    pub cache_dir: String,
    pub max_cache_mb: u32,
    pub auto_clean_missing_assets: bool,
    pub data_root_mode: DataRootMode,
    pub custom_data_root: String,
}

impl Default for StorageSection {
    fn default() -> Self {
        Self {
            cache_dir: String::new(),
            max_cache_mb: DEFAULT_MAX_CACHE_MB,
            auto_clean_missing_assets: true,
            data_root_mode: DataRootMode::Standard,
            custom_data_root: String::new(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ShortcutsSection {
    pub active_preset: String,
    pub custom_bindings: BTreeMap<String, Vec<String>>,
    pub suppressed_default_bindings: BTreeMap<String, Vec<String>>,
    pub confirm_conflict_override: bool,
}

impl Default for ShortcutsSection {
    fn default() -> Self {
        Self {
            active_preset: "default".to_owned(),
            custom_bindings: BTreeMap::new(),
            suppressed_default_bindings: BTreeMap::new(),
            confirm_conflict_override: true,
        }
    }
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LogLevel {
    Error,
    Warn,
    #[default]
    Info,
    Debug,
    Trace,
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PerformanceTargetTier {
    PowerSaver,
    #[default]
    Balanced,
    Performance,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct DiagnosticsSection {
    pub log_level: LogLevel,
    pub log_to_file: bool,
    pub devtools_console_enabled: bool,
    pub anonymous_telemetry: bool,
    pub performance_target_tier: PerformanceTargetTier,
}

impl Default for DiagnosticsSection {
    fn default() -> Self {
        Self {
            log_level: LogLevel::Info,
            log_to_file: true,
            devtools_console_enabled: false,
            anonymous_telemetry: false,
            performance_target_tier: PerformanceTargetTier::Balanced,
        }
    }
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum McpTransportMode {
    Disabled,
    StdioOnly,
    #[default]
    LoopbackHttp,
    CrossDeviceHttp,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct McpSection {
    pub enabled: bool,
    pub stdio_ipc_enabled: bool,
    pub transport: McpTransportMode,
    pub bind_host: String,
    pub port: u16,
    pub require_token_on_loopback: bool,
    pub bearer_token: String,
    pub allowed_hosts: Vec<String>,
    pub allowed_origins: Vec<String>,
    pub read_only_enabled: bool,
    pub write_enabled: bool,
    pub ui_control_enabled: bool,
    pub admin_enabled: bool,
    pub custom_tiers: BTreeMap<String, bool>,
}

impl Default for McpSection {
    fn default() -> Self {
        Self {
            enabled: false,
            stdio_ipc_enabled: false,
            transport: McpTransportMode::LoopbackHttp,
            bind_host: "127.0.0.1".to_owned(),
            port: DEFAULT_MCP_PORT,
            require_token_on_loopback: true,
            bearer_token: String::new(),
            allowed_hosts: Vec::new(),
            allowed_origins: Vec::new(),
            read_only_enabled: true,
            write_enabled: false,
            ui_control_enabled: false,
            admin_enabled: false,
            custom_tiers: BTreeMap::new(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SystemAndPermissionsSection {
    pub launch_at_login: bool,
    pub start_minimized_to_tray: bool,
    pub hide_recent_in_taskbar: bool,
    pub redact_paths_in_reports: bool,
    pub granted_permissions: BTreeMap<String, bool>,
}

impl Default for SystemAndPermissionsSection {
    fn default() -> Self {
        Self {
            launch_at_login: false,
            start_minimized_to_tray: false,
            hide_recent_in_taskbar: false,
            redact_paths_in_reports: true,
            granted_permissions: BTreeMap::new(),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BuiltinSettingsData {
    pub appearance: AppearanceSection,
    pub background: BackgroundSection,
    pub display: DisplaySection,
    pub language: LanguageSection,
    pub workspace: WorkspaceSection,
    pub input_and_search: InputAndSearchSection,
    pub shortcuts: ShortcutsSection,
    pub network: NetworkSection,
    pub prompts_and_behavior: PromptsAndBehaviorSection,
    pub storage: StorageSection,
    pub diagnostics: DiagnosticsSection,
    pub mcp: McpSection,
    pub system_and_permissions: SystemAndPermissionsSection,
    pub installation: InstallationSection,
    pub updates: UpdatesSection,
}

impl BuiltinSettingsData {
    pub fn reset_module(&mut self, module: BuiltinModuleId) {
        match module {
            BuiltinModuleId::Appearance => self.appearance = AppearanceSection::default(),
            BuiltinModuleId::Background => self.background = BackgroundSection::default(),
            BuiltinModuleId::Display => self.display = DisplaySection::default(),
            BuiltinModuleId::Language => self.language = LanguageSection::default(),
            BuiltinModuleId::Workspace => self.workspace = WorkspaceSection::default(),
            BuiltinModuleId::InputAndSearch => {
                self.input_and_search = InputAndSearchSection::default();
            }
            BuiltinModuleId::Shortcuts => self.shortcuts = ShortcutsSection::default(),
            BuiltinModuleId::Network => self.network = NetworkSection::default(),
            BuiltinModuleId::PromptsAndBehavior => {
                self.prompts_and_behavior = PromptsAndBehaviorSection::default();
            }
            BuiltinModuleId::Storage => self.storage = StorageSection::default(),
            BuiltinModuleId::Diagnostics => self.diagnostics = DiagnosticsSection::default(),
            BuiltinModuleId::Mcp => self.mcp = McpSection::default(),
            BuiltinModuleId::SystemAndPermissions => {
                self.system_and_permissions = SystemAndPermissionsSection::default();
            }
            BuiltinModuleId::Installation => self.installation = InstallationSection::default(),
            BuiltinModuleId::Updates => self.updates = UpdatesSection::default(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        AppearanceSection, DEFAULT_LIVE_MOTION_DENSITY, DevToolsAccessPolicy, LiveMotionSection,
        MAX_LIVE_MOTION_DENSITY, PromptsAndBehaviorSection,
    };

    #[test]
    fn appearance_section_outline_defaults_match_theme_baseline() {
        let appearance = AppearanceSection::default();
        assert_eq!(appearance.outline_primary_width, 1.0);
        assert_eq!(appearance.outline_outset_gap, 0.0);
    }

    #[test]
    fn devtools_access_policy_defaults_to_always_enabled() {
        assert_eq!(
            DevToolsAccessPolicy::default(),
            DevToolsAccessPolicy::AlwaysEnabled
        );
        assert_eq!(
            PromptsAndBehaviorSection::default().devtools_policy,
            DevToolsAccessPolicy::AlwaysEnabled
        );
    }

    #[test]
    fn live_motion_section_serde_supports_legacy_density_and_ignores_color_tone() {
        let legacy: LiveMotionSection =
            serde_json::from_str(r#"{"density":"ultra_dense","color_tone":"swiss_mono"}"#)
                .expect("deserialize legacy LiveMotionSection");
        assert!((legacy.density - 1.38).abs() < 1e-6);
        assert_eq!(legacy.custom_color_rgb, None);

        let clamped: LiveMotionSection =
            serde_json::from_str(r#"{"density":5.5,"custom_color_rgb":16711680}"#)
                .expect("deserialize clamped LiveMotionSection");
        assert!((clamped.density - MAX_LIVE_MOTION_DENSITY).abs() < 1e-6);
        assert_eq!(clamped.custom_color_rgb, Some(0xFF_00_00));
        assert!((LiveMotionSection::default().density - DEFAULT_LIVE_MOTION_DENSITY).abs() < 1e-6);
    }

    #[test]
    fn backdrop_preference_parse_or_default_uses_single_authoritative_default() {
        use super::BackdropPreference;
        assert_eq!(
            BackdropPreference::parse_or_default("none"),
            BackdropPreference::None
        );
        assert_eq!(
            BackdropPreference::parse_or_default("MICA"),
            BackdropPreference::Mica
        );
        assert_eq!(
            BackdropPreference::parse_or_default("mica_alt"),
            BackdropPreference::Tabbed
        );
        assert_eq!(
            BackdropPreference::parse_or_default("Tabbed"),
            BackdropPreference::Tabbed
        );
        assert_eq!(
            BackdropPreference::parse_or_default("acrylic"),
            BackdropPreference::Acrylic
        );
        assert_eq!(
            BackdropPreference::parse_or_default("system"),
            BackdropPreference::System
        );
        assert_eq!(
            BackdropPreference::parse_or_default("transparent"),
            BackdropPreference::Transparent
        );
        assert_eq!(
            BackdropPreference::parse_or_default(""),
            BackdropPreference::default()
        );
        assert_eq!(
            BackdropPreference::parse_or_default("unknown_material"),
            BackdropPreference::default()
        );
        for pref in [
            BackdropPreference::None,
            BackdropPreference::Mica,
            BackdropPreference::Tabbed,
            BackdropPreference::Acrylic,
            BackdropPreference::System,
            BackdropPreference::Transparent,
        ] {
            assert_eq!(BackdropPreference::parse_or_default(pref.as_str()), pref);
        }
    }
}
