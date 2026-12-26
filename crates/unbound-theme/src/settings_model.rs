use serde::{Deserialize, Serialize};
use unbound_anim::{CategoryMotionPolicy, MIN_SPEED_SCALE, MotionCategory, MotionPolicy};
use unbound_math::color::Color;

use crate::{SurfaceStyle, ThemeKind};

pub const BACKGROUND_SETTINGS_SCHEMA_VERSION: u32 = 1;

pub const MAX_RECENT_PICTURES: usize = 6;

pub const DEFAULT_SOLID_BACKGROUND_COLOR: u32 = 0x20_2020;

pub const DEFAULT_SLIDESHOW_INTERVAL_SECS: u64 = 1800;

pub const DEFAULT_BACKGROUND_SCRIM_STRENGTH: f32 = 0.55;

pub const DEFAULT_BACKGROUND_BLUR_STRENGTH: f32 = 0.0;

pub const MAX_BACKGROUND_BLUR_RADIUS: f32 = 64.0;

pub const MIN_FONT_SCALE: f32 = 0.75;

pub const MAX_FONT_SCALE: f32 = 2.0;

pub const MAX_ANIMATION_SPEED: f32 = 2.0;

pub const WIN11_ACCENT_PALETTE: [u32; 48] = [
    0xFF_B900, 0xFF_8C00, 0xF7_630C, 0xCA_5010, 0xDA_3B01, 0xEF_6950, 0xD1_3438, 0xFF_4343,
    0xE7_4856, 0xE8_1123, 0xEA_005E, 0xC3_0052, 0xE3_008C, 0xBF_0077, 0xC2_39B3, 0x9A_0089,
    0x00_78D7, 0x00_63B1, 0x8E_8CD8, 0x6B_69D6, 0x87_64B8, 0x74_4DA9, 0xB1_46C2, 0x88_1798,
    0x00_99BC, 0x2D_7D9A, 0x00_B7C3, 0x03_8387, 0x00_B294, 0x01_8574, 0x00_CC6A, 0x10_893E,
    0x7A_7574, 0x5D_5A58, 0x68_768A, 0x51_5C6B, 0x56_7C73, 0x48_6860, 0x49_8205, 0x10_7C10,
    0x76_7676, 0x4C_4A48, 0x69_797E, 0x4A_5459, 0x64_7C64, 0x52_5E54, 0x84_7545, 0x7E_735F,
];

pub const WIN11_SOLID_BACKGROUND_PALETTE: [u32; 24] = [
    0x20_2020, 0x00_0000, 0x1F_3A5F, 0x00_63B1, 0x00_78D4, 0x00_99BC, 0x03_8387, 0x10_7C10,
    0xFF_B900, 0xFF_8C00, 0xD1_3438, 0xE8_1123, 0xC3_0052, 0x9A_0089, 0x74_4DA9, 0x6B_69D6,
    0x4C_4A48, 0x5D_5A58, 0x76_7676, 0x68_768A, 0x4A_5459, 0x52_5E54, 0x7E_735F, 0xF3_F3F3,
];

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum ThemePreference {
    #[default]
    System,
    Light,
    Dark,
    HighContrast,
}

impl ThemePreference {
    #[must_use]
    pub const fn resolve(self, system_dark: bool) -> ThemeKind {
        match self {
            Self::System => {
                if system_dark {
                    ThemeKind::Dark
                } else {
                    ThemeKind::Light
                }
            }
            Self::Light => ThemeKind::Light,
            Self::Dark => ThemeKind::Dark,
            Self::HighContrast => ThemeKind::HighContrast,
        }
    }

    #[must_use]
    pub const fn cycle_three_state(self) -> Self {
        match self {
            Self::Light => Self::Dark,
            Self::Dark => Self::System,
            Self::System | Self::HighContrast => Self::Light,
        }
    }

    #[must_use]
    pub const fn cycle_four_state(self) -> Self {
        match self {
            Self::Light => Self::Dark,
            Self::Dark => Self::System,
            Self::System => Self::HighContrast,
            Self::HighContrast => Self::Light,
        }
    }

    #[must_use]
    pub const fn is_follow_system(self) -> bool {
        matches!(self, Self::System)
    }
}

pub const DEFAULT_LIVE_MOTION_PRESET_ID: &str = "vector_field";

pub const MIN_LIVE_MOTION_SPEED: f32 = 0.1;

pub const MAX_LIVE_MOTION_SPEED: f32 = 3.0;

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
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
            let v = match s.trim().to_ascii_lowercase().as_str() {
                "simple" => 0.55,
                "medium" => 0.78,
                "dense" => 1.0,
                "ultra_dense" => 1.38,
                other => other.parse::<f32>().unwrap_or(DEFAULT_LIVE_MOTION_DENSITY),
            };
            Ok(clamp_live_motion_density(v))
        }
        None => Ok(DEFAULT_LIVE_MOTION_DENSITY),
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum LiveMotionDimension {
    #[serde(rename = "2d", alias = "dim_2d", alias = "Dim2D")]
    Dim2D,
    #[default]
    #[serde(rename = "3d", alias = "dim_3d", alias = "Dim3D")]
    Dim3D,
}

pub const LIVE_MOTION_PRESET_IDS: [&str; 10] = [
    "vector_field",
    "neural_topology",
    "latent_manifold",
    "attention_matrix",
    "dot_matrix",
    "topo_contours",
    "fluid_mesh",
    "silk_ribbons",
    "prism_facets",
    "ambient_drift",
];

#[must_use]
pub fn live_motion_preset_supports_3d(preset_id: &str) -> bool {
    !matches!(preset_id, "fluid_mesh" | "silk_ribbons" | "prism_facets")
}

#[must_use]
pub fn normalize_live_motion_preset_id(preset_id: &str) -> &'static str {
    for &id in &LIVE_MOTION_PRESET_IDS {
        if id == preset_id {
            return id;
        }
    }
    DEFAULT_LIVE_MOTION_PRESET_ID
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LiveMotionSettings {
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

impl Default for LiveMotionSettings {
    fn default() -> Self {
        Self {
            preset_id: DEFAULT_LIVE_MOTION_PRESET_ID.to_owned(),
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

impl LiveMotionSettings {
    #[must_use]
    pub fn clamped_speed(&self) -> f32 {
        if self.speed.is_finite() {
            self.speed
                .clamp(MIN_LIVE_MOTION_SPEED, MAX_LIVE_MOTION_SPEED)
        } else {
            1.0
        }
    }

    #[must_use]
    pub fn clamped_density(&self) -> f32 {
        clamp_live_motion_density(self.density)
    }

    #[must_use]
    pub fn normalized_preset_id(&self) -> &'static str {
        normalize_live_motion_preset_id(&self.preset_id)
    }

    #[must_use]
    pub fn supports_3d(&self) -> bool {
        live_motion_preset_supports_3d(self.normalized_preset_id())
    }

    #[must_use]
    pub fn effective_dimension(&self) -> LiveMotionDimension {
        if self.supports_3d() {
            self.dimension
        } else {
            LiveMotionDimension::Dim2D
        }
    }

    #[must_use]
    pub fn effective_rotate_3d(&self) -> bool {
        self.rotate_3d && self.effective_dimension() == LiveMotionDimension::Dim3D
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum BackgroundMode {
    #[default]
    #[serde(alias = "FollowDesktop", alias = "follow_desktop", alias = "none")]
    None,
    #[serde(alias = "picture")]
    Picture,
    #[serde(alias = "solid_color")]
    SolidColor,
    #[serde(alias = "slideshow")]
    Slideshow,
    #[serde(rename = "live_motion", alias = "LiveMotion")]
    LiveMotion,
    #[serde(rename = "video", alias = "Video")]
    Video,
}

pub type BackgroundContentKind = BackgroundMode;

impl BackgroundMode {
    #[must_use]
    pub const fn is_custom_media(self) -> bool {
        matches!(self, Self::Picture | Self::Slideshow | Self::Video)
    }

    #[must_use]
    pub const fn supports_follow_desktop(self) -> bool {
        matches!(self, Self::Picture | Self::SolidColor | Self::Slideshow)
    }

    #[must_use]
    pub const fn is_live_motion(self) -> bool {
        matches!(self, Self::LiveMotion)
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum BackgroundFit {
    #[default]
    #[serde(alias = "fill")]
    Fill,
    #[serde(alias = "fit")]
    Fit,
    #[serde(alias = "stretch")]
    Stretch,
    #[serde(alias = "tile")]
    Tile,
    #[serde(alias = "center")]
    Center,
    #[serde(alias = "span")]
    Span,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BackgroundSettings {
    pub mode: BackgroundMode,
    #[serde(default)]
    pub picture_source: BackgroundSource,
    pub picture_path: Option<String>,
    pub recent_pictures: Vec<String>,
    #[serde(default)]
    pub solid_color_source: BackgroundSource,
    pub solid_color: u32,
    #[serde(default)]
    pub slideshow_source: BackgroundSource,
    pub slideshow_folder: Option<String>,
    pub slideshow_interval_secs: u64,
    pub slideshow_shuffle: bool,
    #[serde(default)]
    pub live_motion: LiveMotionSettings,
    #[serde(default)]
    pub video_path: Option<String>,
    pub fit: BackgroundFit,
    pub opacity: f32,
    pub scrim_strength: f32,
    #[serde(default)]
    pub blur_strength: f32,
}

impl Default for BackgroundSettings {
    fn default() -> Self {
        Self {
            mode: BackgroundMode::None,
            picture_source: BackgroundSource::Custom,
            picture_path: None,
            recent_pictures: Vec::new(),
            solid_color_source: BackgroundSource::Custom,
            solid_color: DEFAULT_SOLID_BACKGROUND_COLOR,
            slideshow_source: BackgroundSource::Custom,
            slideshow_folder: None,
            slideshow_interval_secs: DEFAULT_SLIDESHOW_INTERVAL_SECS,
            slideshow_shuffle: false,
            live_motion: LiveMotionSettings::default(),
            video_path: None,
            fit: BackgroundFit::Fill,
            opacity: 1.0,
            scrim_strength: DEFAULT_BACKGROUND_SCRIM_STRENGTH,
            blur_strength: DEFAULT_BACKGROUND_BLUR_STRENGTH,
        }
    }
}

impl BackgroundSettings {
    #[must_use]
    pub const fn effective_source(&self) -> Option<BackgroundSource> {
        match self.mode {
            BackgroundMode::Picture => Some(self.picture_source),
            BackgroundMode::SolidColor => Some(self.solid_color_source),
            BackgroundMode::Slideshow => Some(self.slideshow_source),
            BackgroundMode::None | BackgroundMode::LiveMotion | BackgroundMode::Video => None,
        }
    }

    pub fn push_recent_picture(&mut self, path: String) {
        if path.trim().is_empty() {
            return;
        }
        self.recent_pictures.retain(|existing| existing != &path);
        self.recent_pictures.insert(0, path);
        self.recent_pictures.truncate(MAX_RECENT_PICTURES);
    }

    #[must_use]
    pub fn clamped_opacity(&self) -> f32 {
        if self.opacity.is_finite() {
            self.opacity.clamp(0.0, 1.0)
        } else {
            1.0
        }
    }

    #[must_use]
    pub fn clamped_scrim_strength(&self) -> f32 {
        if self.scrim_strength.is_finite() {
            self.scrim_strength.clamp(0.0, 1.0)
        } else {
            DEFAULT_BACKGROUND_SCRIM_STRENGTH
        }
    }

    #[must_use]
    pub fn clamped_blur_strength(&self) -> f32 {
        if self.blur_strength.is_finite() {
            self.blur_strength.clamp(0.0, 1.0)
        } else {
            DEFAULT_BACKGROUND_BLUR_STRENGTH
        }
    }

    #[must_use]
    pub fn effective_scrim_strength(&self) -> f32 {
        if self.mode.is_custom_media() {
            self.clamped_scrim_strength()
        } else {
            0.0
        }
    }

    pub fn normalize_in_place(&mut self) {
        self.opacity = self.clamped_opacity();
        self.scrim_strength = self.clamped_scrim_strength();
        self.blur_strength = self.clamped_blur_strength();
        self.solid_color &= 0x00FF_FFFF;
        if self.slideshow_interval_secs == 0 {
            self.slideshow_interval_secs = DEFAULT_SLIDESHOW_INTERVAL_SECS;
        }
        if self
            .picture_path
            .as_deref()
            .is_some_and(|p| p.trim().is_empty())
        {
            self.picture_path = None;
        }
        if self
            .slideshow_folder
            .as_deref()
            .is_some_and(|p| p.trim().is_empty())
        {
            self.slideshow_folder = None;
        }
        if self
            .video_path
            .as_deref()
            .is_some_and(|p| p.trim().is_empty())
        {
            self.video_path = None;
        }
        let mut deduped = Vec::with_capacity(self.recent_pictures.len().min(MAX_RECENT_PICTURES));
        for path in self.recent_pictures.drain(..) {
            if !path.trim().is_empty() && !deduped.contains(&path) {
                deduped.push(path);
                if deduped.len() >= MAX_RECENT_PICTURES {
                    break;
                }
            }
        }
        self.recent_pictures = deduped;
        self.live_motion.preset_id = self.live_motion.normalized_preset_id().to_owned();
        self.live_motion.speed = self.live_motion.clamped_speed();
        self.live_motion.density = self.live_motion.clamped_density();
        self.live_motion.dimension = self.live_motion.effective_dimension();
        self.live_motion.rotate_3d = self.live_motion.effective_rotate_3d();
        if let Some(rgb) = self.live_motion.custom_color_rgb {
            self.live_motion.custom_color_rgb = Some(rgb & 0x00FF_FFFF);
        }
    }

    #[must_use]
    pub fn normalized(mut self) -> Self {
        self.normalize_in_place();
        self
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LegacyFlatBackgroundSettings {
    pub background_mode: Option<BackgroundMode>,
    pub background_picture_path: Option<String>,
    pub background_recent_pictures: Option<Vec<String>>,
    pub background_solid_color: Option<u32>,
    pub background_slideshow_folder: Option<String>,
    pub background_slideshow_interval_secs: Option<u64>,
    pub background_slideshow_shuffle: Option<bool>,
    pub background_video_path: Option<String>,
    pub background_fit: Option<BackgroundFit>,
    pub background_opacity: Option<f32>,
    pub background_scrim_strength: Option<f32>,
    pub background_blur_strength: Option<f32>,
}

impl LegacyFlatBackgroundSettings {
    #[must_use]
    pub fn has_any(&self) -> bool {
        self.background_mode.is_some()
            || self.background_picture_path.is_some()
            || self.background_recent_pictures.is_some()
            || self.background_solid_color.is_some()
            || self.background_slideshow_folder.is_some()
            || self.background_slideshow_interval_secs.is_some()
            || self.background_slideshow_shuffle.is_some()
            || self.background_video_path.is_some()
            || self.background_fit.is_some()
            || self.background_opacity.is_some()
            || self.background_scrim_strength.is_some()
            || self.background_blur_strength.is_some()
    }

    #[must_use]
    pub fn into_background_settings(self) -> BackgroundSettings {
        let mut bg = BackgroundSettings::default();
        if let Some(mode) = self.background_mode {
            bg.mode = mode;
        }
        if let Some(path) = self.background_picture_path {
            bg.picture_path = if path.trim().is_empty() {
                None
            } else {
                Some(path)
            };
        }
        if let Some(recent) = self.background_recent_pictures {
            bg.recent_pictures = recent;
        }
        if let Some(color) = self.background_solid_color {
            bg.solid_color = color;
        }
        if let Some(folder) = self.background_slideshow_folder {
            bg.slideshow_folder = if folder.trim().is_empty() {
                None
            } else {
                Some(folder)
            };
        }
        if let Some(interval) = self.background_slideshow_interval_secs {
            bg.slideshow_interval_secs = interval;
        }
        if let Some(shuffle) = self.background_slideshow_shuffle {
            bg.slideshow_shuffle = shuffle;
        }
        if let Some(video) = self.background_video_path {
            bg.video_path = if video.trim().is_empty() {
                None
            } else {
                Some(video)
            };
        }
        if let Some(fit) = self.background_fit {
            bg.fit = fit;
        }
        if let Some(opacity) = self.background_opacity {
            bg.opacity = opacity;
        }
        if let Some(scrim) = self.background_scrim_strength {
            bg.scrim_strength = scrim;
        }
        if let Some(blur) = self.background_blur_strength {
            bg.blur_strength = blur;
        }
        bg.normalized()
    }
}

#[must_use]
pub fn background_blur_radius(blur_strength: f32) -> f32 {
    if !blur_strength.is_finite() {
        return 0.0;
    }
    let clamped = blur_strength.clamp(0.0, 1.0);
    if clamped <= 0.0 {
        0.0
    } else {
        clamped * MAX_BACKGROUND_BLUR_RADIUS
    }
}

#[must_use]
pub fn compute_readability_scrim(
    kind: ThemeKind,
    transparency_enabled: bool,
    scrim_strength: f32,
) -> (Color, f32) {
    let strength = if scrim_strength.is_finite() {
        scrim_strength.clamp(0.0, 1.0)
    } else {
        DEFAULT_BACKGROUND_SCRIM_STRENGTH
    };

    let (base, alpha) = match kind {
        ThemeKind::Dark => {
            let base = Color::from_srgb8(32, 32, 32, 255);
            let alpha = if transparency_enabled {
                0.25 + 0.67 * strength
            } else {
                1.0
            };
            (base, alpha)
        }
        ThemeKind::Light => {
            let base = Color::from_srgb8(243, 243, 243, 255);
            let alpha = if transparency_enabled {
                0.35 + 0.59 * strength
            } else {
                1.0
            };
            (base, alpha)
        }
        ThemeKind::HighContrast => {
            let base = Color::BLACK;
            let alpha = if transparency_enabled {
                0.88 + 0.10 * strength
            } else {
                1.0
            };
            (base, alpha)
        }
    };

    (base.with_alpha(alpha), alpha)
}

#[must_use]
pub fn compute_readability_scrim_for_surface(
    kind: ThemeKind,
    surface_style: SurfaceStyle,
    system_transparency_enabled: bool,
    scrim_strength: f32,
) -> (Color, f32) {
    let allow_transparency = system_transparency_enabled
        && surface_style.uses_transparency()
        && !matches!(kind, ThemeKind::HighContrast);
    compute_readability_scrim(kind, allow_transparency, scrim_strength)
}

pub use unbound_settings_core::BackdropPreference;

#[must_use]
pub const fn resolve_effective_backdrop_preference(
    _mode: BackgroundMode,
    preference: BackdropPreference,
    theme: ThemeKind,
    system_transparency_enabled: bool,
) -> BackdropPreference {
    if matches!(theme, ThemeKind::HighContrast) || !system_transparency_enabled {
        BackdropPreference::None
    } else {
        preference
    }
}

#[must_use]
pub fn resolve_effective_backdrop_preference_layered(
    mode: BackgroundMode,
    content_opacity: f32,
    preference: BackdropPreference,
    theme: ThemeKind,
    system_transparency_enabled: bool,
) -> BackdropPreference {
    if matches!(theme, ThemeKind::HighContrast)
        || !system_transparency_enabled
        || matches!(preference, BackdropPreference::None)
    {
        return BackdropPreference::None;
    }
    let clamped_opacity = if content_opacity.is_finite() {
        content_opacity.clamp(0.0, 1.0)
    } else {
        1.0
    };
    if !matches!(mode, BackgroundMode::None) && clamped_opacity >= 1.0 - f32::EPSILON {
        BackdropPreference::None
    } else {
        preference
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

#[must_use]
pub const fn resolve_page_transparent_background(
    page_mode: PageBackgroundMode,
    background_mode: BackgroundMode,
    theme: ThemeKind,
    backdrop_active: bool,
) -> bool {
    matches!(page_mode, PageBackgroundMode::FollowWindow)
        && !matches!(theme, ThemeKind::HighContrast)
        && (backdrop_active || !matches!(background_mode, BackgroundMode::None))
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FontSettings {
    pub ui_font_family: Option<String>,
    pub cjk_font_family: Option<String>,
    pub mono_font_family: Option<String>,
    pub font_scale: f32,
}

impl Default for FontSettings {
    fn default() -> Self {
        Self {
            ui_font_family: None,
            cjk_font_family: None,
            mono_font_family: None,
            font_scale: 1.0,
        }
    }
}

impl FontSettings {
    #[must_use]
    pub fn clamped_scale(&self) -> f32 {
        if self.font_scale.is_finite() {
            self.font_scale.clamp(MIN_FONT_SCALE, MAX_FONT_SCALE)
        } else {
            1.0
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum ReducedMotionMode {
    #[default]
    FollowSystem,
    AlwaysOn,
    AlwaysOff,
}

#[inline]
fn sanitize_animation_speed(speed: f32) -> f32 {
    if speed.is_finite() {
        speed.clamp(MIN_SPEED_SCALE, MAX_ANIMATION_SPEED)
    } else {
        1.0
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MotionCategorySettings {
    pub enabled: bool,
    pub speed_scale: Option<f32>,
}

impl Default for MotionCategorySettings {
    fn default() -> Self {
        Self {
            enabled: true,
            speed_scale: None,
        }
    }
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MotionCategorySettingsMap {
    pub movement: MotionCategorySettings,
    pub surface_fade: MotionCategorySettings,
    pub scrolling: MotionCategorySettings,
    pub decorative: MotionCategorySettings,
    pub layout_transition: MotionCategorySettings,
}

impl MotionCategorySettingsMap {
    #[must_use]
    pub const fn get(&self, category: MotionCategory) -> MotionCategorySettings {
        match category {
            MotionCategory::Movement => self.movement,
            MotionCategory::SurfaceFade => self.surface_fade,
            MotionCategory::Scrolling => self.scrolling,
            MotionCategory::Decorative => self.decorative,
            MotionCategory::LayoutTransition => self.layout_transition,
        }
    }

    pub fn get_mut(&mut self, category: MotionCategory) -> &mut MotionCategorySettings {
        match category {
            MotionCategory::Movement => &mut self.movement,
            MotionCategory::SurfaceFade => &mut self.surface_fade,
            MotionCategory::Scrolling => &mut self.scrolling,
            MotionCategory::Decorative => &mut self.decorative,
            MotionCategory::LayoutTransition => &mut self.layout_transition,
        }
    }

    pub fn set(&mut self, category: MotionCategory, settings: MotionCategorySettings) {
        *self.get_mut(category) = settings;
    }
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct MotionCategorySettingsMapWire {
    movement: Option<MotionCategorySettings>,
    surface_fade: Option<MotionCategorySettings>,
    scrolling: Option<MotionCategorySettings>,
    decorative: Option<MotionCategorySettings>,
    layout_transition: Option<MotionCategorySettings>,
}

#[derive(Deserialize)]
#[serde(default)]
struct MotionSettingsWire {
    enabled: Option<bool>,
    animation_speed: f32,
    reduced_motion: ReducedMotionMode,
    categories: Option<MotionCategorySettingsMapWire>,
    smooth_scrolling: Option<bool>,
}

impl Default for MotionSettingsWire {
    fn default() -> Self {
        Self {
            enabled: None,
            animation_speed: 1.0,
            reduced_motion: ReducedMotionMode::FollowSystem,
            categories: None,
            smooth_scrolling: None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(from = "MotionSettingsWire")]
pub struct MotionSettings {
    pub enabled: bool,
    pub animation_speed: f32,
    pub reduced_motion: ReducedMotionMode,
    pub categories: MotionCategorySettingsMap,
}

impl From<MotionSettingsWire> for MotionSettings {
    fn from(wire: MotionSettingsWire) -> Self {
        let (enabled, animation_speed) = match wire.enabled {
            Some(explicit_enabled) => (explicit_enabled, wire.animation_speed),
            None => {
                if wire.animation_speed.is_finite() && wire.animation_speed <= 0.01 {
                    (false, 1.0)
                } else {
                    (true, wire.animation_speed)
                }
            }
        };

        let mut categories = MotionCategorySettingsMap::default();
        let mut scrolling_explicit = false;
        if let Some(cats_wire) = wire.categories {
            if let Some(v) = cats_wire.movement {
                categories.movement = v;
            }
            if let Some(v) = cats_wire.surface_fade {
                categories.surface_fade = v;
            }
            if let Some(v) = cats_wire.scrolling {
                categories.scrolling = v;
                scrolling_explicit = true;
            }
            if let Some(v) = cats_wire.decorative {
                categories.decorative = v;
            }
            if let Some(v) = cats_wire.layout_transition {
                categories.layout_transition = v;
            }
        }
        if !scrolling_explicit && let Some(legacy_smooth) = wire.smooth_scrolling {
            categories.scrolling.enabled = legacy_smooth;
        }

        Self {
            enabled,
            animation_speed,
            reduced_motion: wire.reduced_motion,
            categories,
        }
    }
}

impl Default for MotionSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            animation_speed: 1.0,
            reduced_motion: ReducedMotionMode::FollowSystem,
            categories: MotionCategorySettingsMap::default(),
        }
    }
}

impl MotionSettings {
    #[must_use]
    pub const fn effective_reduced_motion(&self, os_reduced_motion: bool) -> bool {
        match self.reduced_motion {
            ReducedMotionMode::FollowSystem => os_reduced_motion,
            ReducedMotionMode::AlwaysOn => true,
            ReducedMotionMode::AlwaysOff => false,
        }
    }

    #[must_use]
    pub fn effective_speed_scale(&self, os_reduced_motion: bool) -> f32 {
        if !self.enabled || self.effective_reduced_motion(os_reduced_motion) {
            return 0.0;
        }
        sanitize_animation_speed(self.animation_speed)
    }

    #[must_use]
    pub fn resolve_policy(&self, os_reduced_motion: bool) -> MotionPolicy {
        let reduced_motion = self.effective_reduced_motion(os_reduced_motion);
        let global_speed = sanitize_animation_speed(self.animation_speed);
        let mut categories = [CategoryMotionPolicy::normal(); 5];
        for cat in MotionCategory::ALL {
            let cfg = self.categories.get(cat);
            let cat_speed = cfg
                .speed_scale
                .map_or(global_speed, sanitize_animation_speed);
            categories[cat.index()] = CategoryMotionPolicy::new(cfg.enabled, cat_speed);
        }
        MotionPolicy::with_categories(self.enabled, reduced_motion, global_speed, categories)
    }
}

pub const DEFAULT_LOADING_FEEDBACK_DELAY_MS: u32 = 250;

pub const DEFAULT_LOADING_FEEDBACK_MIN_VISIBLE_MS: u32 = 200;

pub const MAX_LOADING_FEEDBACK_MS: u32 = 2000;

const fn clamp_loading_feedback_ms(ms: u32) -> u32 {
    if ms > MAX_LOADING_FEEDBACK_MS {
        MAX_LOADING_FEEDBACK_MS
    } else {
        ms
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct LoadingFeedbackPolicy {
    pub delay_ms: u32,
    pub min_visible_ms: u32,
}

impl Default for LoadingFeedbackPolicy {
    fn default() -> Self {
        Self {
            delay_ms: DEFAULT_LOADING_FEEDBACK_DELAY_MS,
            min_visible_ms: DEFAULT_LOADING_FEEDBACK_MIN_VISIBLE_MS,
        }
    }
}

impl LoadingFeedbackPolicy {
    #[must_use]
    pub const fn new(delay_ms: u32, min_visible_ms: u32) -> Self {
        Self {
            delay_ms: clamp_loading_feedback_ms(delay_ms),
            min_visible_ms: clamp_loading_feedback_ms(min_visible_ms),
        }
    }

    #[must_use]
    pub const fn normalized(self) -> Self {
        Self::new(self.delay_ms, self.min_visible_ms)
    }

    #[must_use]
    pub const fn with_delay_ms(mut self, delay_ms: u32) -> Self {
        self.delay_ms = clamp_loading_feedback_ms(delay_ms);
        self
    }

    #[must_use]
    pub const fn with_min_visible_ms(mut self, min_visible_ms: u32) -> Self {
        self.min_visible_ms = clamp_loading_feedback_ms(min_visible_ms);
        self
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct LoadingFeedbackSettings {
    pub delay_ms: u32,
    pub min_visible_ms: u32,
}

impl Default for LoadingFeedbackSettings {
    fn default() -> Self {
        Self {
            delay_ms: DEFAULT_LOADING_FEEDBACK_DELAY_MS,
            min_visible_ms: DEFAULT_LOADING_FEEDBACK_MIN_VISIBLE_MS,
        }
    }
}

impl LoadingFeedbackSettings {
    #[must_use]
    pub const fn clamped_delay_ms(&self) -> u32 {
        clamp_loading_feedback_ms(self.delay_ms)
    }

    #[must_use]
    pub const fn clamped_min_visible_ms(&self) -> u32 {
        clamp_loading_feedback_ms(self.min_visible_ms)
    }

    #[must_use]
    pub const fn normalized(&self) -> Self {
        Self {
            delay_ms: self.clamped_delay_ms(),
            min_visible_ms: self.clamped_min_visible_ms(),
        }
    }

    #[must_use]
    pub const fn resolve_policy(&self) -> LoadingFeedbackPolicy {
        LoadingFeedbackPolicy::new(self.delay_ms, self.min_visible_ms)
    }
}

pub const DEFAULT_TAB_FIXED_WIDTH: f32 = 140.0;

pub const MIN_TAB_FIXED_WIDTH: f32 = 100.0;

pub const MAX_TAB_FIXED_WIDTH: f32 = 280.0;

pub const DEFAULT_TAB_MIN_WIDTH: f32 = 140.0;

pub const DEFAULT_TAB_MAX_WIDTH: f32 = 240.0;

const MIN_TAB_WIDTH_BOUND: f32 = 60.0;

const MAX_TAB_WIDTH_BOUND: f32 = 400.0;

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum TabWidthModePreference {
    #[default]
    Adaptive,
    Fixed,
}

#[derive(Copy, Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TabSizingSettings {
    pub mode: TabWidthModePreference,
    pub fixed_width: f32,
    pub min_width: f32,
    pub max_width: f32,
}

impl Default for TabSizingSettings {
    fn default() -> Self {
        Self {
            mode: TabWidthModePreference::Adaptive,
            fixed_width: DEFAULT_TAB_FIXED_WIDTH,
            min_width: DEFAULT_TAB_MIN_WIDTH,
            max_width: DEFAULT_TAB_MAX_WIDTH,
        }
    }
}

impl TabSizingSettings {
    #[must_use]
    pub fn clamped_fixed_width(self) -> f32 {
        if self.fixed_width.is_finite() {
            self.fixed_width
                .clamp(MIN_TAB_FIXED_WIDTH, MAX_TAB_FIXED_WIDTH)
        } else {
            DEFAULT_TAB_FIXED_WIDTH
        }
    }

    pub fn sanitize(&mut self) {
        self.fixed_width = self.clamped_fixed_width();
        self.min_width = if self.min_width.is_finite() {
            self.min_width
                .clamp(MIN_TAB_WIDTH_BOUND, MAX_TAB_WIDTH_BOUND)
        } else {
            DEFAULT_TAB_MIN_WIDTH
        };
        self.max_width = if self.max_width.is_finite() {
            self.max_width
                .clamp(MIN_TAB_WIDTH_BOUND, MAX_TAB_WIDTH_BOUND)
        } else {
            DEFAULT_TAB_MAX_WIDTH
        };
        if self.min_width > self.max_width {
            self.max_width = self.min_width;
        }
    }

    #[must_use]
    pub fn sanitized(mut self) -> Self {
        self.sanitize();
        self
    }
}

#[cfg(test)]
mod tests {
    use crate::settings_model::{
        BackdropPreference, BackgroundFit, BackgroundMode, BackgroundSettings,
        DEFAULT_BACKGROUND_BLUR_STRENGTH, DEFAULT_BACKGROUND_SCRIM_STRENGTH,
        DEFAULT_LIVE_MOTION_DENSITY, DEFAULT_SLIDESHOW_INTERVAL_SECS,
        DEFAULT_SOLID_BACKGROUND_COLOR, FontSettings, LiveMotionSettings,
        MAX_BACKGROUND_BLUR_RADIUS, MAX_FONT_SCALE, MAX_LIVE_MOTION_DENSITY, MAX_RECENT_PICTURES,
        MIN_FONT_SCALE, MIN_LIVE_MOTION_DENSITY, MotionSettings, ReducedMotionMode,
        ThemePreference, WIN11_ACCENT_PALETTE, WIN11_SOLID_BACKGROUND_PALETTE,
        background_blur_radius, clamp_live_motion_density, compute_readability_scrim,
        compute_readability_scrim_for_surface, resolve_effective_backdrop_preference,
        resolve_effective_backdrop_preference_layered,
    };
    use crate::{SurfaceStyle, ThemeKind};

    #[test]
    fn theme_preference_resolve_and_cycle_three_state() {
        assert_eq!(ThemePreference::default(), ThemePreference::System);
        assert!(ThemePreference::System.is_follow_system());
        assert!(!ThemePreference::Light.is_follow_system());
        assert!(!ThemePreference::Dark.is_follow_system());
        assert!(!ThemePreference::HighContrast.is_follow_system());

        assert_eq!(ThemePreference::System.resolve(false), ThemeKind::Light);
        assert_eq!(ThemePreference::System.resolve(true), ThemeKind::Dark);
        assert_eq!(ThemePreference::Light.resolve(true), ThemeKind::Light);
        assert_eq!(ThemePreference::Dark.resolve(false), ThemeKind::Dark);
        assert_eq!(
            ThemePreference::HighContrast.resolve(false),
            ThemeKind::HighContrast
        );
        assert_eq!(
            ThemePreference::HighContrast.resolve(true),
            ThemeKind::HighContrast
        );

        assert_eq!(
            ThemePreference::Light.cycle_three_state(),
            ThemePreference::Dark
        );
        assert_eq!(
            ThemePreference::Dark.cycle_three_state(),
            ThemePreference::System
        );
        assert_eq!(
            ThemePreference::System.cycle_three_state(),
            ThemePreference::Light
        );
        assert_eq!(
            ThemePreference::HighContrast.cycle_three_state(),
            ThemePreference::Light
        );
    }

    #[test]
    fn win11_palettes_have_valid_24bit_rgb_entries() {
        assert_eq!(WIN11_ACCENT_PALETTE.len(), 48);
        assert_eq!(WIN11_SOLID_BACKGROUND_PALETTE.len(), 24);
        assert!(WIN11_ACCENT_PALETTE.iter().all(|&c| c <= 0xFF_FFFF));
        assert!(
            WIN11_SOLID_BACKGROUND_PALETTE
                .iter()
                .all(|&c| c <= 0xFF_FFFF)
        );
        assert_eq!(
            WIN11_SOLID_BACKGROUND_PALETTE[0],
            DEFAULT_SOLID_BACKGROUND_COLOR
        );
    }

    #[test]
    fn recent_pictures_dedup_prepend_and_truncate() {
        let mut bg = BackgroundSettings::default();
        assert_eq!(bg.mode, BackgroundMode::None);
        assert_eq!(bg.fit, BackgroundFit::Fill);
        assert_eq!(bg.solid_color, DEFAULT_SOLID_BACKGROUND_COLOR);
        assert_eq!(bg.slideshow_interval_secs, DEFAULT_SLIDESHOW_INTERVAL_SECS);
        assert!(!bg.slideshow_shuffle);
        assert!((bg.opacity - 1.0).abs() < 1e-6);
        assert!((bg.scrim_strength - DEFAULT_BACKGROUND_SCRIM_STRENGTH).abs() < 1e-6);

        bg.push_recent_picture("   ".to_string());
        assert!(bg.recent_pictures.is_empty());

        for idx in 1..=8 {
            bg.push_recent_picture(format!("wall_{idx}.png"));
        }
        assert_eq!(bg.recent_pictures.len(), MAX_RECENT_PICTURES);
        assert_eq!(
            bg.recent_pictures,
            vec![
                "wall_8.png",
                "wall_7.png",
                "wall_6.png",
                "wall_5.png",
                "wall_4.png",
                "wall_3.png",
            ]
        );

        bg.push_recent_picture("wall_5.png".to_string());
        assert_eq!(bg.recent_pictures.len(), MAX_RECENT_PICTURES);
        assert_eq!(bg.recent_pictures[0], "wall_5.png");
        assert_eq!(
            bg.recent_pictures
                .iter()
                .filter(|p| p.as_str() == "wall_5.png")
                .count(),
            1
        );
    }

    #[test]
    fn readability_scrim_respects_theme_transparency_and_bounds() {
        let (dark_opaque, dark_opaque_a) = compute_readability_scrim(ThemeKind::Dark, false, 0.0);
        assert!((dark_opaque_a - 1.0).abs() < 1e-6);
        assert!((dark_opaque.a - 1.0).abs() < 1e-6);

        let (light_opaque, light_opaque_a) =
            compute_readability_scrim(ThemeKind::Light, false, 0.2);
        assert!((light_opaque_a - 1.0).abs() < 1e-6);
        assert!((light_opaque.a - 1.0).abs() < 1e-6);
        assert!(light_opaque.luminance() > dark_opaque.luminance());

        let (_, dark_low) = compute_readability_scrim(ThemeKind::Dark, true, -0.5);
        let (_, dark_mid) = compute_readability_scrim(ThemeKind::Dark, true, 0.55);
        let (_, dark_high) = compute_readability_scrim(ThemeKind::Dark, true, 1.5);
        assert!(dark_low > 0.0 && dark_low < dark_mid && dark_mid < dark_high && dark_high <= 1.0);

        let (_, dark_nan) = compute_readability_scrim(ThemeKind::Dark, true, f32::NAN);
        assert!((dark_nan - dark_mid).abs() < 1e-6);

        let (_, hc_low) = compute_readability_scrim(ThemeKind::HighContrast, true, 0.0);
        assert!(hc_low >= 0.85);

        let (_, acrylic_a) = compute_readability_scrim_for_surface(
            ThemeKind::Dark,
            SurfaceStyle::Acrylic,
            true,
            0.55,
        );
        let (_, translucent_a) = compute_readability_scrim_for_surface(
            ThemeKind::Dark,
            SurfaceStyle::Translucent,
            true,
            0.55,
        );
        let (_, solid_a) =
            compute_readability_scrim_for_surface(ThemeKind::Dark, SurfaceStyle::Solid, true, 0.55);
        let (_, flat_a) =
            compute_readability_scrim_for_surface(ThemeKind::Dark, SurfaceStyle::Flat, true, 0.55);
        let (_, sys_off_a) = compute_readability_scrim_for_surface(
            ThemeKind::Dark,
            SurfaceStyle::Acrylic,
            false,
            0.55,
        );
        let (_, hc_a) = compute_readability_scrim_for_surface(
            ThemeKind::HighContrast,
            SurfaceStyle::Acrylic,
            true,
            0.55,
        );
        assert!((acrylic_a - dark_mid).abs() < 1e-6);
        assert!((translucent_a - dark_mid).abs() < 1e-6);
        assert!((solid_a - 1.0).abs() < 1e-6);
        assert!((flat_a - 1.0).abs() < 1e-6);
        assert!((sys_off_a - 1.0).abs() < 1e-6);
        assert!((hc_a - 1.0).abs() < 1e-6);
    }

    #[test]
    fn font_settings_clamps_scale_and_handles_non_finite() {
        let def = FontSettings::default();
        assert!((def.clamped_scale() - 1.0).abs() < 1e-6);

        let small = FontSettings {
            font_scale: 0.1,
            ..FontSettings::default()
        };
        assert!((small.clamped_scale() - MIN_FONT_SCALE).abs() < 1e-6);

        let large = FontSettings {
            font_scale: 5.0,
            ..FontSettings::default()
        };
        assert!((large.clamped_scale() - MAX_FONT_SCALE).abs() < 1e-6);

        let nan = FontSettings {
            font_scale: f32::NAN,
            ..FontSettings::default()
        };
        assert!((nan.clamped_scale() - 1.0).abs() < 1e-6);
    }

    #[test]
    fn motion_settings_resolves_reduced_motion_and_speed_scale() {
        let mut motion = MotionSettings::default();
        assert!(motion.enabled);
        assert!(motion.categories.scrolling.enabled);
        assert!(!motion.effective_reduced_motion(false));
        assert!(motion.effective_reduced_motion(true));
        assert!((motion.effective_speed_scale(false) - 1.0).abs() < 1e-6);
        assert!((motion.effective_speed_scale(true) - 0.0).abs() < 1e-6);

        motion.reduced_motion = ReducedMotionMode::AlwaysOn;
        assert!(motion.effective_reduced_motion(false));
        assert!((motion.effective_speed_scale(false) - 0.0).abs() < 1e-6);

        motion.reduced_motion = ReducedMotionMode::AlwaysOff;
        motion.animation_speed = 1.5;
        assert!(!motion.effective_reduced_motion(true));
        assert!((motion.effective_speed_scale(true) - 1.5).abs() < 1e-6);

        motion.animation_speed = 9.0;
        assert!((motion.effective_speed_scale(false) - 2.0).abs() < 1e-6);

        motion.animation_speed = f32::INFINITY;
        assert!((motion.effective_speed_scale(false) - 1.0).abs() < 1e-6);
    }

    #[test]
    fn settings_models_round_trip_json() {
        let pref = ThemePreference::Dark;
        let pref_json = match serde_json::to_string(&pref) {
            Ok(s) => s,
            Err(err) => panic!("failed to serialize ThemePreference: {err}"),
        };
        let pref_back: ThemePreference = match serde_json::from_str(&pref_json) {
            Ok(v) => v,
            Err(err) => panic!("failed to deserialize ThemePreference: {err}"),
        };
        assert_eq!(pref_back, pref);

        let mut bg = BackgroundSettings {
            mode: BackgroundMode::Picture,
            picture_path: Some("C:/Wallpapers/hero.png".to_string()),
            solid_color: 0x00_78D4,
            slideshow_folder: Some("C:/Wallpapers".to_string()),
            slideshow_interval_secs: 600,
            slideshow_shuffle: true,
            video_path: Some("C:/Wallpapers/loop.mp4".to_string()),
            fit: BackgroundFit::Fit,
            opacity: 0.85,
            scrim_strength: 0.4,
            blur_strength: 0.35,
            recent_pictures: Vec::new(),
            ..BackgroundSettings::default()
        };
        bg.push_recent_picture("C:/Wallpapers/hero.png".to_string());
        let bg_json = match serde_json::to_string(&bg) {
            Ok(s) => s,
            Err(err) => panic!("failed to serialize BackgroundSettings: {err}"),
        };
        let bg_back: BackgroundSettings = match serde_json::from_str(&bg_json) {
            Ok(v) => v,
            Err(err) => panic!("failed to deserialize BackgroundSettings: {err}"),
        };
        assert_eq!(bg_back, bg);

        let font = FontSettings {
            ui_font_family: Some("Segoe UI Variable".to_string()),
            cjk_font_family: Some("Microsoft YaHei UI".to_string()),
            mono_font_family: Some("Cascadia Code".to_string()),
            font_scale: 1.25,
        };
        let font_json = match serde_json::to_string(&font) {
            Ok(s) => s,
            Err(err) => panic!("failed to serialize FontSettings: {err}"),
        };
        let font_back: FontSettings = match serde_json::from_str(&font_json) {
            Ok(v) => v,
            Err(err) => panic!("failed to deserialize FontSettings: {err}"),
        };
        assert_eq!(font_back, font);

        let legacy_json =
            r#"{"ui_font_family":"Inter","mono_font_family":"Consolas","font_scale":1.1}"#;
        let legacy_back: FontSettings = match serde_json::from_str(legacy_json) {
            Ok(v) => v,
            Err(err) => panic!("failed to deserialize legacy FontSettings: {err}"),
        };
        assert_eq!(legacy_back.ui_font_family.as_deref(), Some("Inter"));
        assert_eq!(legacy_back.cjk_font_family, None);
        assert_eq!(legacy_back.mono_font_family.as_deref(), Some("Consolas"));

        let mut motion = MotionSettings {
            enabled: true,
            animation_speed: 0.5,
            reduced_motion: ReducedMotionMode::AlwaysOff,
            categories: Default::default(),
        };
        motion.categories.scrolling.enabled = false;
        let motion_json = match serde_json::to_string(&motion) {
            Ok(s) => s,
            Err(err) => panic!("failed to serialize MotionSettings: {err}"),
        };
        let motion_back: MotionSettings = match serde_json::from_str(&motion_json) {
            Ok(v) => v,
            Err(err) => panic!("failed to deserialize MotionSettings: {err}"),
        };
        assert_eq!(motion_back, motion);
    }

    #[test]
    fn theme_preference_cycle_four_state_and_three_state_preserve_contracts() {
        assert_eq!(
            ThemePreference::Light.cycle_four_state(),
            ThemePreference::Dark
        );
        assert_eq!(
            ThemePreference::Dark.cycle_four_state(),
            ThemePreference::System
        );
        assert_eq!(
            ThemePreference::System.cycle_four_state(),
            ThemePreference::HighContrast
        );
        assert_eq!(
            ThemePreference::HighContrast.cycle_four_state(),
            ThemePreference::Light
        );

        assert_eq!(
            ThemePreference::Light.cycle_three_state(),
            ThemePreference::Dark
        );
        assert_eq!(
            ThemePreference::Dark.cycle_three_state(),
            ThemePreference::System
        );
        assert_eq!(
            ThemePreference::System.cycle_three_state(),
            ThemePreference::Light
        );
        assert_eq!(
            ThemePreference::HighContrast.cycle_three_state(),
            ThemePreference::Light
        );
    }

    #[test]
    fn video_background_mode_serializes_lowercase() {
        let mode_json = serde_json::to_string(&BackgroundMode::Video).expect("serialize video");
        assert_eq!(mode_json, "\"video\"");
        let parsed: BackgroundMode = serde_json::from_str(&mode_json).expect("deserialize video");
        assert_eq!(parsed, BackgroundMode::Video);
    }

    #[test]
    fn blur_strength_defaults_clamps_handles_non_finite_and_deserializes_legacy_json() {
        let def = BackgroundSettings::default();
        assert_eq!(def.mode, BackgroundMode::None);
        assert_eq!(def.blur_strength, DEFAULT_BACKGROUND_BLUR_STRENGTH);
        assert_eq!(def.blur_strength, 0.0);
        assert_eq!(def.clamped_blur_strength(), 0.0);

        let neg = BackgroundSettings {
            blur_strength: -0.5,
            ..BackgroundSettings::default()
        };
        assert_eq!(neg.clamped_blur_strength(), 0.0);

        let over = BackgroundSettings {
            blur_strength: 1.8,
            ..BackgroundSettings::default()
        };
        assert!((over.clamped_blur_strength() - 1.0).abs() < 1e-6);

        for non_finite in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            let invalid = BackgroundSettings {
                blur_strength: non_finite,
                ..BackgroundSettings::default()
            };
            assert_eq!(invalid.clamped_blur_strength(), 0.0);
        }

        let legacy_json =
            r#"{"mode":"Picture","picture_path":"wall.png","opacity":0.9,"scrim_strength":0.4}"#;
        let parsed: BackgroundSettings =
            serde_json::from_str(legacy_json).expect("deserialize legacy BackgroundSettings");
        assert_eq!(parsed.mode, BackgroundMode::Picture);
        assert_eq!(parsed.blur_strength, 0.0);
        assert!((parsed.scrim_strength - 0.4).abs() < 1e-6);

        for legacy_mode in ["\"FollowDesktop\"", "\"follow_desktop\""] {
            let json = format!(r#"{{"mode":{legacy_mode},"opacity":0.5}}"#);
            let migrated: BackgroundSettings =
                serde_json::from_str(&json).expect("migrate legacy FollowDesktop");
            assert_eq!(migrated.mode, BackgroundMode::None);
            assert!((migrated.opacity - 0.5).abs() < 1e-6);
        }
    }

    #[test]
    fn background_blur_radius_maps_zero_and_monotonic_bounds() {
        assert_eq!(background_blur_radius(0.0), 0.0);
        assert_eq!(background_blur_radius(-1.0), 0.0);
        assert_eq!(background_blur_radius(f32::NAN), 0.0);
        assert_eq!(background_blur_radius(f32::INFINITY), 0.0);
        assert_eq!(background_blur_radius(f32::NEG_INFINITY), 0.0);

        let r25 = background_blur_radius(0.25);
        let r50 = background_blur_radius(0.5);
        let r75 = background_blur_radius(0.75);
        let r100 = background_blur_radius(1.0);
        let r_over = background_blur_radius(2.5);
        assert!(0.0 < r25 && r25 < r50 && r50 < r75 && r75 < r100);
        assert!((r100 - MAX_BACKGROUND_BLUR_RADIUS).abs() < 1e-6);
        assert!((r_over - MAX_BACKGROUND_BLUR_RADIUS).abs() < 1e-6);
    }

    #[test]
    fn custom_media_and_effective_scrim_strength_enforce_mode_boundaries() {
        assert!(!BackgroundMode::None.is_custom_media());
        assert!(!BackgroundMode::SolidColor.is_custom_media());
        assert!(!BackgroundMode::LiveMotion.is_custom_media());
        assert!(BackgroundMode::Picture.is_custom_media());
        assert!(BackgroundMode::Slideshow.is_custom_media());
        assert!(BackgroundMode::Video.is_custom_media());

        assert!(BackgroundMode::Picture.supports_follow_desktop());
        assert!(BackgroundMode::SolidColor.supports_follow_desktop());
        assert!(BackgroundMode::Slideshow.supports_follow_desktop());
        assert!(!BackgroundMode::None.supports_follow_desktop());
        assert!(!BackgroundMode::LiveMotion.supports_follow_desktop());
        assert!(!BackgroundMode::Video.supports_follow_desktop());

        for non_media in [
            BackgroundMode::None,
            BackgroundMode::SolidColor,
            BackgroundMode::LiveMotion,
        ] {
            let bg = BackgroundSettings {
                mode: non_media,
                scrim_strength: 0.75,
                ..BackgroundSettings::default()
            };
            assert_eq!(bg.effective_scrim_strength(), 0.0);
        }

        for media in [
            BackgroundMode::Picture,
            BackgroundMode::Slideshow,
            BackgroundMode::Video,
        ] {
            let bg = BackgroundSettings {
                mode: media,
                scrim_strength: 0.75,
                ..BackgroundSettings::default()
            };
            assert!((bg.effective_scrim_strength() - 0.75).abs() < 1e-6);

            let bg_nan = BackgroundSettings {
                mode: media,
                scrim_strength: f32::NAN,
                ..BackgroundSettings::default()
            };
            assert!(
                (bg_nan.effective_scrim_strength() - DEFAULT_BACKGROUND_SCRIM_STRENGTH).abs()
                    < 1e-6
            );
        }
    }

    #[test]
    fn resolve_effective_backdrop_preference_supports_dual_layer_and_opaque_optimization() {
        let all_prefs = [
            BackdropPreference::Mica,
            BackdropPreference::Tabbed,
            BackdropPreference::Acrylic,
            BackdropPreference::System,
            BackdropPreference::Transparent,
            BackdropPreference::None,
        ];
        for mode in [
            BackgroundMode::None,
            BackgroundMode::Picture,
            BackgroundMode::SolidColor,
            BackgroundMode::Slideshow,
            BackgroundMode::LiveMotion,
            BackgroundMode::Video,
        ] {
            for theme in [ThemeKind::Light, ThemeKind::Dark] {
                for pref in all_prefs {
                    assert_eq!(
                        resolve_effective_backdrop_preference(mode, pref, theme, true),
                        pref
                    );
                }
            }
            for pref in all_prefs {
                assert_eq!(
                    resolve_effective_backdrop_preference(
                        mode,
                        pref,
                        ThemeKind::HighContrast,
                        true
                    ),
                    BackdropPreference::None
                );
                assert_eq!(
                    resolve_effective_backdrop_preference(mode, pref, ThemeKind::Dark, false),
                    BackdropPreference::None
                );
            }
        }

        for mode in [
            BackgroundMode::Picture,
            BackgroundMode::SolidColor,
            BackgroundMode::Slideshow,
            BackgroundMode::LiveMotion,
            BackgroundMode::Video,
        ] {
            assert_eq!(
                resolve_effective_backdrop_preference_layered(
                    mode,
                    0.5,
                    BackdropPreference::Mica,
                    ThemeKind::Dark,
                    true,
                ),
                BackdropPreference::Mica
            );
            assert_eq!(
                resolve_effective_backdrop_preference_layered(
                    mode,
                    1.0,
                    BackdropPreference::Mica,
                    ThemeKind::Dark,
                    true,
                ),
                BackdropPreference::None
            );
        }
        assert_eq!(
            resolve_effective_backdrop_preference_layered(
                BackgroundMode::None,
                1.0,
                BackdropPreference::Acrylic,
                ThemeKind::Light,
                true,
            ),
            BackdropPreference::Acrylic
        );
    }

    #[test]
    fn motion_settings_migrates_legacy_json_and_omits_top_level_smooth_scrolling() {
        let legacy_off =
            r#"{"animation_speed":0.0,"reduced_motion":"FollowSystem","smooth_scrolling":false}"#;
        let parsed: MotionSettings =
            serde_json::from_str(legacy_off).expect("deserialize legacy off motion JSON");
        assert!(!parsed.enabled);
        assert!((parsed.animation_speed - 1.0).abs() < 1e-6);
        assert_eq!(parsed.reduced_motion, ReducedMotionMode::FollowSystem);
        assert!(!parsed.categories.scrolling.enabled);
        assert!(parsed.categories.movement.enabled);
        assert!(parsed.categories.surface_fade.enabled);
        assert!(parsed.categories.decorative.enabled);
        assert!(parsed.categories.layout_transition.enabled);
        assert!(parsed.categories.layout_transition.speed_scale.is_none());

        let reserialized =
            serde_json::to_string(&parsed).expect("serialize migrated MotionSettings");
        assert!(
            !reserialized.contains("smooth_scrolling"),
            "new serialization must not emit legacy top-level smooth_scrolling: {reserialized}"
        );
        let round_trip: MotionSettings =
            serde_json::from_str(&reserialized).expect("round-trip migrated MotionSettings");
        assert_eq!(round_trip, parsed);

        let legacy_edge = r#"{"animation_speed":0.01,"smooth_scrolling":true}"#;
        let parsed_edge: MotionSettings =
            serde_json::from_str(legacy_edge).expect("deserialize legacy edge motion JSON");
        assert!(!parsed_edge.enabled);
        assert!((parsed_edge.animation_speed - 1.0).abs() < 1e-6);
        assert!(parsed_edge.categories.scrolling.enabled);

        let legacy_normal =
            r#"{"animation_speed":1.5,"reduced_motion":"AlwaysOff","smooth_scrolling":false}"#;
        let parsed_normal: MotionSettings =
            serde_json::from_str(legacy_normal).expect("deserialize legacy normal motion JSON");
        assert!(parsed_normal.enabled);
        assert!((parsed_normal.animation_speed - 1.5).abs() < 1e-6);
        assert_eq!(parsed_normal.reduced_motion, ReducedMotionMode::AlwaysOff);
        assert!(!parsed_normal.categories.scrolling.enabled);

        let empty_parsed: MotionSettings =
            serde_json::from_str("{}").expect("deserialize empty motion JSON");
        assert_eq!(empty_parsed, MotionSettings::default());

        let legacy_four_cat = r#"{
            "enabled": true,
            "animation_speed": 1.25,
            "reduced_motion": "AlwaysOff",
            "categories": {
                "movement": { "enabled": false, "speed_scale": null },
                "surface_fade": { "enabled": true, "speed_scale": 0.75 },
                "scrolling": { "enabled": true, "speed_scale": null },
                "decorative": { "enabled": false, "speed_scale": 1.5 }
            }
        }"#;
        let parsed_four_cat: MotionSettings = serde_json::from_str(legacy_four_cat)
            .expect("deserialize legacy 4-category motion JSON");
        assert!(!parsed_four_cat.categories.movement.enabled);
        assert_eq!(
            parsed_four_cat.categories.surface_fade.speed_scale,
            Some(0.75)
        );
        assert!(!parsed_four_cat.categories.decorative.enabled);
        assert!(parsed_four_cat.categories.layout_transition.enabled);
        assert!(
            parsed_four_cat
                .categories
                .layout_transition
                .speed_scale
                .is_none()
        );
        let policy = parsed_four_cat.resolve_policy(false);
        assert!(policy.effective_enabled(unbound_anim::MotionCategory::LayoutTransition));
        assert!(
            (policy.effective_speed_for(unbound_anim::MotionCategory::LayoutTransition) - 1.25)
                .abs()
                < 1e-6
        );
    }

    #[test]
    fn motion_settings_resolve_policy_uses_non_multiplicative_category_overrides() {
        use unbound_anim::{MAX_SPEED_SCALE, MIN_SPEED_SCALE, MotionCategory};

        let mut motion = MotionSettings {
            enabled: true,
            animation_speed: 1.5,
            reduced_motion: ReducedMotionMode::FollowSystem,
            categories: Default::default(),
        };
        motion.categories.movement.enabled = false;
        motion.categories.surface_fade.speed_scale = Some(0.5);
        motion.categories.scrolling.speed_scale = Some(2.0);
        motion.categories.decorative.speed_scale = Some(9.0);
        motion.categories.layout_transition.speed_scale = Some(1.25);

        let policy = motion.resolve_policy(false);
        assert!(policy.enabled);
        assert!(!policy.reduced_motion);
        assert!((policy.speed_scale - 1.5).abs() < 1e-6);

        assert!(!policy.effective_enabled(MotionCategory::Movement));
        assert_eq!(policy.effective_speed_for(MotionCategory::Movement), 0.0);

        assert!(policy.effective_enabled(MotionCategory::SurfaceFade));
        assert!((policy.effective_speed_for(MotionCategory::SurfaceFade) - 0.5).abs() < 1e-6);

        assert!((policy.effective_speed_for(MotionCategory::Scrolling) - 2.0).abs() < 1e-6);

        assert!(
            (policy.effective_speed_for(MotionCategory::Decorative) - MAX_SPEED_SCALE).abs() < 1e-6
        );

        assert!(policy.effective_enabled(MotionCategory::LayoutTransition));
        assert!((policy.effective_speed_for(MotionCategory::LayoutTransition) - 1.25).abs() < 1e-6);

        motion.categories.decorative.speed_scale = None;
        motion.categories.scrolling.speed_scale = Some(0.001);
        let policy2 = motion.resolve_policy(false);
        assert!((policy2.effective_speed_for(MotionCategory::Decorative) - 1.5).abs() < 1e-6);
        assert!(
            (policy2.effective_speed_for(MotionCategory::Scrolling) - MIN_SPEED_SCALE).abs() < 1e-6
        );

        let os_reduced = motion.resolve_policy(true);
        assert!(os_reduced.reduced_motion);
        for cat in MotionCategory::ALL {
            assert!(!os_reduced.effective_enabled(cat));
            assert_eq!(os_reduced.effective_speed_for(cat), 0.0);
        }

        motion.enabled = false;
        motion.reduced_motion = ReducedMotionMode::AlwaysOff;
        let master_off = motion.resolve_policy(false);
        assert!(!master_off.enabled);
        for cat in MotionCategory::ALL {
            assert!(master_off.should_snap_for(cat, true));
            assert_eq!(master_off.effective_speed_for(cat), 0.0);
        }
    }

    #[test]
    fn loading_feedback_settings_defaults_clamping_and_serde_fallback() {
        use crate::settings_model::{
            DEFAULT_LOADING_FEEDBACK_DELAY_MS, DEFAULT_LOADING_FEEDBACK_MIN_VISIBLE_MS,
            LoadingFeedbackPolicy, LoadingFeedbackSettings, MAX_LOADING_FEEDBACK_MS,
        };

        let defaults = LoadingFeedbackSettings::default();
        assert_eq!(defaults.delay_ms, DEFAULT_LOADING_FEEDBACK_DELAY_MS);
        assert_eq!(
            defaults.min_visible_ms,
            DEFAULT_LOADING_FEEDBACK_MIN_VISIBLE_MS
        );
        assert_eq!(
            defaults.resolve_policy(),
            LoadingFeedbackPolicy {
                delay_ms: 250,
                min_visible_ms: 200,
            }
        );

        let oversized = LoadingFeedbackSettings {
            delay_ms: 5000,
            min_visible_ms: 9999,
        };
        assert_eq!(oversized.clamped_delay_ms(), MAX_LOADING_FEEDBACK_MS);
        assert_eq!(oversized.clamped_min_visible_ms(), MAX_LOADING_FEEDBACK_MS);
        assert_eq!(
            oversized.resolve_policy(),
            LoadingFeedbackPolicy {
                delay_ms: MAX_LOADING_FEEDBACK_MS,
                min_visible_ms: MAX_LOADING_FEEDBACK_MS,
            }
        );

        let empty: LoadingFeedbackSettings = serde_json::from_str("{}").expect("empty json");
        assert_eq!(empty, defaults);

        let partial: LoadingFeedbackSettings =
            serde_json::from_str(r#"{"delay_ms":450}"#).expect("partial json");
        assert_eq!(partial.delay_ms, 450);
        assert_eq!(
            partial.min_visible_ms,
            DEFAULT_LOADING_FEEDBACK_MIN_VISIBLE_MS
        );

        let encoded = serde_json::to_string(&partial).expect("encode");
        let decoded: LoadingFeedbackSettings = serde_json::from_str(&encoded).expect("decode");
        assert_eq!(decoded, partial);
    }

    #[test]
    fn tab_sizing_settings_default_and_legacy_json_fallback() {
        use crate::settings_model::{
            DEFAULT_TAB_FIXED_WIDTH, DEFAULT_TAB_MAX_WIDTH, DEFAULT_TAB_MIN_WIDTH,
            TabSizingSettings, TabWidthModePreference,
        };

        let defaults = TabSizingSettings::default();
        assert_eq!(defaults.mode, TabWidthModePreference::Adaptive);
        assert!((defaults.fixed_width - DEFAULT_TAB_FIXED_WIDTH).abs() < 1e-6);
        assert!((defaults.min_width - DEFAULT_TAB_MIN_WIDTH).abs() < 1e-6);
        assert!((defaults.max_width - DEFAULT_TAB_MAX_WIDTH).abs() < 1e-6);

        let empty: TabSizingSettings = serde_json::from_str("{}").expect("empty json");
        assert_eq!(empty, defaults);

        let partial: TabSizingSettings =
            serde_json::from_str(r#"{"mode":"Fixed"}"#).expect("partial json");
        assert_eq!(partial.mode, TabWidthModePreference::Fixed);
        assert!((partial.fixed_width - DEFAULT_TAB_FIXED_WIDTH).abs() < 1e-6);
        assert!((partial.min_width - DEFAULT_TAB_MIN_WIDTH).abs() < 1e-6);
        assert!((partial.max_width - DEFAULT_TAB_MAX_WIDTH).abs() < 1e-6);

        let encoded = serde_json::to_string(&partial).expect("encode");
        let decoded: TabSizingSettings = serde_json::from_str(&encoded).expect("decode");
        assert_eq!(decoded, partial);
    }

    #[test]
    fn tab_sizing_settings_sanitize_clamps_out_of_range_and_non_finite() {
        use crate::settings_model::{
            DEFAULT_TAB_FIXED_WIDTH, DEFAULT_TAB_MAX_WIDTH, DEFAULT_TAB_MIN_WIDTH,
            MAX_TAB_FIXED_WIDTH, MIN_TAB_FIXED_WIDTH, TabSizingSettings, TabWidthModePreference,
        };

        let mut low = TabSizingSettings {
            mode: TabWidthModePreference::Fixed,
            fixed_width: 24.0,
            min_width: 10.0,
            max_width: 20.0,
        };
        low.sanitize();
        assert!((low.fixed_width - MIN_TAB_FIXED_WIDTH).abs() < 1e-6);
        assert!(low.min_width >= 60.0);
        assert!(low.min_width <= low.max_width);

        let mut high = TabSizingSettings {
            mode: TabWidthModePreference::Fixed,
            fixed_width: 999.0,
            min_width: 260.0,
            max_width: 120.0,
        };
        high.sanitize();
        assert!((high.fixed_width - MAX_TAB_FIXED_WIDTH).abs() < 1e-6);
        assert!((high.min_width - 260.0).abs() < 1e-6);
        assert!((high.max_width - 260.0).abs() < 1e-6);

        let mut non_finite = TabSizingSettings {
            mode: TabWidthModePreference::Adaptive,
            fixed_width: f32::NAN,
            min_width: f32::INFINITY,
            max_width: f32::NEG_INFINITY,
        };
        non_finite.sanitize();
        assert!((non_finite.fixed_width - DEFAULT_TAB_FIXED_WIDTH).abs() < 1e-6);
        assert!((non_finite.min_width - DEFAULT_TAB_MIN_WIDTH).abs() < 1e-6);
        assert!((non_finite.max_width - DEFAULT_TAB_MAX_WIDTH).abs() < 1e-6);
    }

    #[test]
    fn resolve_page_transparent_background_matrix() {
        use super::{PageBackgroundMode, resolve_page_transparent_background};

        assert_eq!(
            PageBackgroundMode::default(),
            PageBackgroundMode::FollowWindow
        );
        assert_eq!(PageBackgroundMode::FollowWindow.as_str(), "follow_window");
        assert_eq!(PageBackgroundMode::Solid.as_str(), "solid");
        assert_eq!(
            PageBackgroundMode::parse_or_default(" Solid "),
            PageBackgroundMode::Solid
        );
        assert_eq!(
            PageBackgroundMode::parse_or_default("anything_else"),
            PageBackgroundMode::FollowWindow
        );

        assert!(resolve_page_transparent_background(
            PageBackgroundMode::FollowWindow,
            BackgroundMode::None,
            ThemeKind::Dark,
            true,
        ));
        assert!(!resolve_page_transparent_background(
            PageBackgroundMode::FollowWindow,
            BackgroundMode::None,
            ThemeKind::Light,
            false,
        ));
        assert!(resolve_page_transparent_background(
            PageBackgroundMode::FollowWindow,
            BackgroundMode::Picture,
            ThemeKind::Dark,
            false,
        ));
        assert!(!resolve_page_transparent_background(
            PageBackgroundMode::FollowWindow,
            BackgroundMode::Picture,
            ThemeKind::HighContrast,
            true,
        ));
        assert!(!resolve_page_transparent_background(
            PageBackgroundMode::Solid,
            BackgroundMode::None,
            ThemeKind::Dark,
            true,
        ));
        assert!(!resolve_page_transparent_background(
            PageBackgroundMode::Solid,
            BackgroundMode::Video,
            ThemeKind::Light,
            true,
        ));
    }

    #[test]
    fn live_motion_density_serde_supports_legacy_strings_floats_clamping_and_ignores_color_tone() {
        let cases = [
            ("simple", 0.55_f32),
            ("medium", 0.78_f32),
            ("dense", 1.0_f32),
            ("ultra_dense", 1.38_f32),
        ];
        for (legacy, expected) in cases {
            let json = format!(r#"{{"density":"{legacy}","color_tone":"editorial_dual"}}"#);
            let parsed: LiveMotionSettings =
                serde_json::from_str(&json).expect("deserialize legacy LiveMotionSettings");
            assert!(
                (parsed.density - expected).abs() < 1e-6,
                "legacy {legacy} expected {expected}, got {}",
                parsed.density
            );
            assert_eq!(parsed.custom_color_rgb, None);
        }

        let hi: LiveMotionSettings =
            serde_json::from_str(r#"{"density":99.0,"custom_color_rgb":112233}"#)
                .expect("deserialize high float density");
        assert!((hi.density - MAX_LIVE_MOTION_DENSITY).abs() < 1e-6);
        assert_eq!(hi.custom_color_rgb, Some(112233));

        let lo: LiveMotionSettings =
            serde_json::from_str(r#"{"density":0.01}"#).expect("deserialize low float density");
        assert!((lo.density - MIN_LIVE_MOTION_DENSITY).abs() < 1e-6);

        let def = LiveMotionSettings::default();
        assert!((def.density - DEFAULT_LIVE_MOTION_DENSITY).abs() < 1e-6);
        assert!((clamp_live_motion_density(f32::NAN) - DEFAULT_LIVE_MOTION_DENSITY).abs() < 1e-6);
        assert!(
            (clamp_live_motion_density(f32::INFINITY) - DEFAULT_LIVE_MOTION_DENSITY).abs() < 1e-6
        );
    }

    #[test]
    fn managed_background_settings_empty_json_and_roundtrip_preserve_all_fields() {
        use super::{BackgroundSource, LiveMotionDimension, LiveMotionSettings};
        let from_empty: BackgroundSettings = serde_json::from_str("{}").expect("empty json");
        assert_eq!(from_empty, BackgroundSettings::default());
        assert_eq!(from_empty.mode, BackgroundMode::None);

        let custom = BackgroundSettings {
            mode: BackgroundMode::LiveMotion,
            picture_source: BackgroundSource::FollowDesktop,
            solid_color_source: BackgroundSource::FollowDesktop,
            slideshow_source: BackgroundSource::FollowDesktop,
            opacity: 0.72,
            live_motion: LiveMotionSettings {
                preset_id: "neural_topology".to_owned(),
                dimension: LiveMotionDimension::Dim2D,
                rotate_3d: true,
                speed: 1.75,
                density: 2.1,
                ..LiveMotionSettings::default()
            },
            ..BackgroundSettings::default()
        };

        let normalized = custom.clone().normalized();
        assert_eq!(normalized.live_motion.dimension, LiveMotionDimension::Dim2D);
        assert!(!normalized.live_motion.rotate_3d);

        let raw = serde_json::to_string(&normalized).expect("serialize");
        let back: BackgroundSettings = serde_json::from_str(&raw).expect("deserialize");
        assert_eq!(back, normalized);
    }

    #[test]
    fn legacy_flat_background_settings_migrates_losslessly() {
        use super::LegacyFlatBackgroundSettings;
        let legacy: LegacyFlatBackgroundSettings = serde_json::from_str(
            r#"{
                "background_mode": "picture",
                "background_picture_path": "/tmp/wall.png",
                "background_fit": "fit",
                "background_opacity": 0.65,
                "background_scrim_strength": 0.4,
                "background_blur_strength": 0.25
            }"#,
        )
        .expect("legacy flat json");
        assert!(legacy.has_any());
        let migrated = legacy.into_background_settings();
        assert_eq!(migrated.mode, BackgroundMode::Picture);
        assert_eq!(migrated.picture_path.as_deref(), Some("/tmp/wall.png"));
        assert_eq!(migrated.fit, BackgroundFit::Fit);
        assert!((migrated.opacity - 0.65).abs() < 1e-6);
        assert!((migrated.scrim_strength - 0.4).abs() < 1e-6);
        assert!((migrated.blur_strength - 0.25).abs() < 1e-6);
    }
}
