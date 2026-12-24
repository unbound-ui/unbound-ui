//! 主题偏好、背景个性化、字体排版与动效设置模型。
//!
//! 本模块定义面向应用设置页与持久化层的纯数据模型与解析函数，不引入任何磁盘 I/O 或平台 API：
//! - [`ThemePreference`]：三态主题偏好（跟随系统 / 浅色 / 深色）与高对比度模式；
//! - [`WIN11_ACCENT_PALETTE`] 与 [`WIN11_SOLID_BACKGROUND_PALETTE`]：Windows 11 标准色板常量；
//! - [`BackgroundMode`]、[`BackgroundFit`]、[`BackgroundSettings`] 与 [`compute_readability_scrim`]：
//!   自定义背景图、纯色背景、幻灯片轮播及 WCAG 前景可读性薄纱计算；
//! - [`FontSettings`]：UI 与等宽字体族覆写及字号缩放因子；
//! - [`ReducedMotionMode`] 与 [`MotionSettings`]：动效速度、减弱动态效果与平滑滚动偏好。

use serde::{Deserialize, Serialize};
use unbound_anim::{CategoryMotionPolicy, MIN_SPEED_SCALE, MotionCategory, MotionPolicy};
use unbound_math::color::Color;

use crate::{SurfaceStyle, ThemeKind};

/// 托管背景配置节（[`BackgroundSettings`]）的持久化 schema 版本号。
pub const BACKGROUND_SETTINGS_SCHEMA_VERSION: u32 = 1;

/// 最近使用背景图列表的最大保留条数。
pub const MAX_RECENT_PICTURES: usize = 6;

/// 纯色背景默认颜色（Win11 深色中性底 `#202020`）。
pub const DEFAULT_SOLID_BACKGROUND_COLOR: u32 = 0x20_2020;

/// 幻灯片背景默认切换间隔（30 分钟 = 1800 秒）。
pub const DEFAULT_SLIDESHOW_INTERVAL_SECS: u64 = 1800;

/// 背景可读性薄纱默认强度。
pub const DEFAULT_BACKGROUND_SCRIM_STRENGTH: f32 = 0.55;

/// 自定义媒体背景独立模糊默认强度（`0.0` 表示清晰直出、零模糊开销）。
pub const DEFAULT_BACKGROUND_BLUR_STRENGTH: f32 = 0.0;

/// 自定义媒体背景独立模糊的最大逻辑像素半径（`blur_strength == 1.0` 时对应此半径）。
pub const MAX_BACKGROUND_BLUR_RADIUS: f32 = 64.0;

/// 字体缩放因子允许的最小值（75%）。
pub const MIN_FONT_SCALE: f32 = 0.75;

/// 字体缩放因子允许的最大值（200%）。
pub const MAX_FONT_SCALE: f32 = 2.0;

/// 动效速度倍率允许的最大值（200%）。
pub const MAX_ANIMATION_SPEED: f32 = 2.0;

/// Windows 11「个性化 → 颜色 → Windows 颜色」标准 48 色强调色调色板（6 行 × 8 列，`0xRRGGBB`）。
pub const WIN11_ACCENT_PALETTE: [u32; 48] = [
    // 第 1 行：黄 / 橙 / 砖红
    0xFF_B900, 0xFF_8C00, 0xF7_630C, 0xCA_5010, 0xDA_3B01, 0xEF_6950, 0xD1_3438, 0xFF_4343,
    // 第 2 行：红 / 粉 / 紫红
    0xE7_4856, 0xE8_1123, 0xEA_005E, 0xC3_0052, 0xE3_008C, 0xBF_0077, 0xC2_39B3, 0x9A_0089,
    // 第 3 行：经典蓝 / 紫罗兰
    0x00_78D7, 0x00_63B1, 0x8E_8CD8, 0x6B_69D6, 0x87_64B8, 0x74_4DA9, 0xB1_46C2, 0x88_1798,
    // 第 4 行：青蓝 / 薄荷 / 翠绿
    0x00_99BC, 0x2D_7D9A, 0x00_B7C3, 0x03_8387, 0x00_B294, 0x01_8574, 0x00_CC6A, 0x10_893E,
    // 第 5 行：中性暖灰 / 岩灰 / 森林绿
    0x7A_7574, 0x5D_5A58, 0x68_768A, 0x51_5C6B, 0x56_7C73, 0x48_6860, 0x49_8205, 0x10_7C10,
    // 第 6 行：深灰 / 蓝灰 / 橄榄棕
    0x76_7676, 0x4C_4A48, 0x69_797E, 0x4A_5459, 0x64_7C64, 0x52_5E54, 0x84_7545, 0x7E_735F,
];

/// Windows 11「个性化 → 背景 → 纯色」标准 24 色背景调色板（3 行 × 8 列，`0xRRGGBB`）。
pub const WIN11_SOLID_BACKGROUND_PALETTE: [u32; 24] = [
    // 第 1 行：深中性 / 蓝 / 青 / 绿
    0x20_2020, 0x00_0000, 0x1F_3A5F, 0x00_63B1, 0x00_78D4, 0x00_99BC, 0x03_8387, 0x10_7C10,
    // 第 2 行：黄 / 橙 / 红 / 紫
    0xFF_B900, 0xFF_8C00, 0xD1_3438, 0xE8_1123, 0xC3_0052, 0x9A_0089, 0x74_4DA9, 0x6B_69D6,
    // 第 3 行：低饱和灰 / 蓝灰 / 浅中性
    0x4C_4A48, 0x5D_5A58, 0x76_7676, 0x68_768A, 0x4A_5459, 0x52_5E54, 0x7E_735F, 0xF3_F3F3,
];

/// 应用主题偏好（支持三态切换与高对比度模式）。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum ThemePreference {
    /// 跟随操作系统深浅色模式（默认）。
    #[default]
    System,
    /// 强制浅色主题。
    Light,
    /// 强制深色主题。
    Dark,
    /// 强制高对比度无障碍主题。
    HighContrast,
}

impl ThemePreference {
    /// 结合当前操作系统是否处于深色模式，解析实际生效的 [`ThemeKind`]。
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

    /// 按标准三态顺序循环切换：`Light -> Dark -> System -> Light`；
    /// 若当前处于 `HighContrast`，则返回 `Light`。
    #[must_use]
    pub const fn cycle_three_state(self) -> Self {
        match self {
            Self::Light => Self::Dark,
            Self::Dark => Self::System,
            Self::System | Self::HighContrast => Self::Light,
        }
    }

    /// 按四态顺序循环切换：`Light -> Dark -> System -> HighContrast -> Light`。
    #[must_use]
    pub const fn cycle_four_state(self) -> Self {
        match self {
            Self::Light => Self::Dark,
            Self::Dark => Self::System,
            Self::System => Self::HighContrast,
            Self::HighContrast => Self::Light,
        }
    }

    /// 是否处于跟随操作系统深浅色模式状态。
    #[must_use]
    pub const fn is_follow_system(self) -> bool {
        matches!(self, Self::System)
    }
}

/// 实时动效默认预设标识（精密向量场）。
pub const DEFAULT_LIVE_MOTION_PRESET_ID: &str = "vector_field";

/// 实时动效速率允许的最小值。
pub const MIN_LIVE_MOTION_SPEED: f32 = 0.1;

/// 实时动效速率允许的最大值。
pub const MAX_LIVE_MOTION_SPEED: f32 = 3.0;

/// 上层背景内容的数据来源。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BackgroundSource {
    /// 跟随操作系统桌面（壁纸、纯色或系统幻灯片文件夹）。
    #[serde(alias = "FollowDesktop")]
    FollowDesktop,
    /// 使用用户自定义的本地资源或颜色（默认，兼容存量配置）。
    #[default]
    #[serde(alias = "Custom")]
    Custom,
}

/// 实时动效画面密度下限。
pub const MIN_LIVE_MOTION_DENSITY: f32 = 0.4;
/// 实时动效画面密度上限。
pub const MAX_LIVE_MOTION_DENSITY: f32 = 3.0;
/// 实时动效画面密度默认值。
pub const DEFAULT_LIVE_MOTION_DENSITY: f32 = 1.2;

/// 将实时动效密度钳制到有效区间 `[MIN_LIVE_MOTION_DENSITY, MAX_LIVE_MOTION_DENSITY]`
///（非有限值回退为 [`DEFAULT_LIVE_MOTION_DENSITY`]）。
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

/// 兼容旧字符串枚举（`simple`/`medium`/`dense`/`ultra_dense`）与连续浮点数的反序列化器。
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

/// 实时动效渲染维度。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum LiveMotionDimension {
    /// 平面 2D 模式。
    #[serde(rename = "2d", alias = "dim_2d", alias = "Dim2D")]
    Dim2D,
    /// 立体透视 3D 模式（仅支持 3D 的预设有效，默认）。
    #[default]
    #[serde(rename = "3d", alias = "dim_3d", alias = "Dim3D")]
    Dim3D,
}

/// 内置 10 款实时动效预设 ID 清单（按设置页下拉顺序排列）。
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

/// 判断指定实时动效预设是否支持 3D 模式。
#[must_use]
pub fn live_motion_preset_supports_3d(preset_id: &str) -> bool {
    !matches!(preset_id, "fluid_mesh" | "silk_ribbons" | "prism_facets")
}

/// 将旧版或未知 `preset_id`（含 `"placeholder"`）归一化为内置有效预设 ID。
#[must_use]
pub fn normalize_live_motion_preset_id(preset_id: &str) -> &'static str {
    for &id in &LIVE_MOTION_PRESET_IDS {
        if id == preset_id {
            return id;
        }
    }
    DEFAULT_LIVE_MOTION_PRESET_ID
}

/// 实时动效（LiveMotion）配置模型。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LiveMotionSettings {
    /// 实时动效预设 ID（默认 `"vector_field"`）。
    pub preset_id: String,
    /// 是否将实时动效主色调与当前主题强调色同步（默认 `true`）。
    pub sync_accent_color: bool,
    /// 关闭强调色同步时使用的自定义主色 RGB（`0x00RRGGBB`，默认 `None`）。
    #[serde(default)]
    pub custom_color_rgb: Option<u32>,
    /// 实时动效播放速率倍率（有效范围 `0.1..=3.0`，默认 `1.0`）。
    pub speed: f32,
    /// 连续画面密度倍率（有效范围 `0.4..=3.0`，默认 `1.2`）。
    #[serde(
        default = "default_live_motion_density",
        deserialize_with = "deserialize_live_motion_density"
    )]
    pub density: f32,
    /// 渲染维度（`Dim2D` / `Dim3D`，默认 `Dim3D`；纯 2D 预设下强制为 `Dim2D`）。
    pub dimension: LiveMotionDimension,
    /// 3D 缓慢旋转开关（仅在生效维度为 `Dim3D` 时允许开启并生效，默认 `true`）。
    pub rotate_3d: bool,
    /// 失焦时保持流畅帧率并平滑放慢播放速度（约 `0.28x`），聚焦时平滑恢复（默认 `true`）。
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
    /// 返回钳制在 `[MIN_LIVE_MOTION_SPEED, MAX_LIVE_MOTION_SPEED]` 区间内的动效速率
    /// （非有限值回退为 `1.0`）。
    #[must_use]
    pub fn clamped_speed(&self) -> f32 {
        if self.speed.is_finite() {
            self.speed
                .clamp(MIN_LIVE_MOTION_SPEED, MAX_LIVE_MOTION_SPEED)
        } else {
            1.0
        }
    }

    /// 返回钳制在 `[MIN_LIVE_MOTION_DENSITY, MAX_LIVE_MOTION_DENSITY]` 区间内的画面密度
    /// （非有限值回退为 [`DEFAULT_LIVE_MOTION_DENSITY`]）。
    #[must_use]
    pub fn clamped_density(&self) -> f32 {
        clamp_live_motion_density(self.density)
    }

    /// 返回归一化后的有效预设 ID（未知或旧 `"placeholder"` 回退为 `"vector_field"`）。
    #[must_use]
    pub fn normalized_preset_id(&self) -> &'static str {
        normalize_live_motion_preset_id(&self.preset_id)
    }

    /// 当前预设是否支持 3D 维度切换。
    #[must_use]
    pub fn supports_3d(&self) -> bool {
        live_motion_preset_supports_3d(self.normalized_preset_id())
    }

    /// 返回实际生效的渲染维度（纯 2D 预设下强制返回 [`LiveMotionDimension::Dim2D`]）。
    #[must_use]
    pub fn effective_dimension(&self) -> LiveMotionDimension {
        if self.supports_3d() {
            self.dimension
        } else {
            LiveMotionDimension::Dim2D
        }
    }

    /// 返回实际生效的 3D 旋转开关（严格约束：2D 模式下强制返回 `false`）。
    #[must_use]
    pub fn effective_rotate_3d(&self) -> bool {
        self.rotate_3d && self.effective_dimension() == LiveMotionDimension::Dim3D
    }
}

/// 窗口上层背景内容类型（与底层窗口后景材质正交独立叠加）。
///
/// 旧版 JSON 中的 `"FollowDesktop"` / `"follow_desktop"` 反序列化时自动迁移为 [`Self::None`]，
/// 以保留底层已配置的窗口后景材质与强度不变。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum BackgroundMode {
    /// 无上层背景内容，完全展示底层窗口后景材质或主题中性底板（默认）。
    #[default]
    #[serde(alias = "FollowDesktop", alias = "follow_desktop", alias = "none")]
    None,
    /// 使用单张图片作为上层背景（支持跟随桌面壁纸或自定义图片）。
    #[serde(alias = "picture")]
    Picture,
    /// 使用纯色作为上层背景（支持跟随桌面纯色或自定义纯色）。
    #[serde(alias = "solid_color")]
    SolidColor,
    /// 从文件夹定时轮播幻灯片图片（支持跟随系统幻灯片文件夹或自定义相册）。
    #[serde(alias = "slideshow")]
    Slideshow,
    /// 使用可扩展实时动效（LiveMotion）作为上层背景。
    #[serde(rename = "live_motion", alias = "LiveMotion")]
    LiveMotion,
    /// 使用本地视频文件作为实时循环背景（仅支持自定义）。
    #[serde(rename = "video", alias = "Video")]
    Video,
}

/// [`BackgroundMode`] 的语义别名，表示上层背景内容类型。
pub type BackgroundContentKind = BackgroundMode;

impl BackgroundMode {
    /// 判断当前模式是否为自定义媒体背景（仅 `Picture` / `Slideshow` / `Video` 返回 `true`）。
    #[must_use]
    pub const fn is_custom_media(self) -> bool {
        matches!(self, Self::Picture | Self::Slideshow | Self::Video)
    }

    /// 判断当前背景内容类型是否支持「跟随桌面」来源。
    #[must_use]
    pub const fn supports_follow_desktop(self) -> bool {
        matches!(self, Self::Picture | Self::SolidColor | Self::Slideshow)
    }

    /// 判断当前模式是否为实时动效。
    #[must_use]
    pub const fn is_live_motion(self) -> bool {
        matches!(self, Self::LiveMotion)
    }
}

/// 背景图片的铺放适应方式（对齐 Windows 11 壁纸契合模式）。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum BackgroundFit {
    /// 等比缩放填满视口，超出部分裁剪（默认）。
    #[default]
    #[serde(alias = "fill")]
    Fill,
    /// 等比缩放完整显示图片，留边补底色。
    #[serde(alias = "fit")]
    Fit,
    /// 拉伸填满视口（不保持宽高比）。
    #[serde(alias = "stretch")]
    Stretch,
    /// 按原始比例平铺重复。
    #[serde(alias = "tile")]
    Tile,
    /// 居中按原始比例显示。
    #[serde(alias = "center")]
    Center,
    /// 跨多显示器扩展铺展。
    #[serde(alias = "span")]
    Span,
}

/// 窗口上层背景个性化配置（与底层窗口后景材质自由叠合）。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BackgroundSettings {
    /// 上层背景内容类型。
    pub mode: BackgroundMode,
    /// 图片模式来源（跟随桌面壁纸或自定义图片）。
    #[serde(default)]
    pub picture_source: BackgroundSource,
    /// 单图模式下的自定义图片路径。
    pub picture_path: Option<String>,
    /// 最近使用过的图片路径列表（最新在前，最多保留 6 条）。
    pub recent_pictures: Vec<String>,
    /// 纯色模式来源（跟随桌面纯色或自定义纯色）。
    #[serde(default)]
    pub solid_color_source: BackgroundSource,
    /// 纯色模式下的 RGB 十六进制色值（`0xRRGGBB`，默认 `0x202020`）。
    pub solid_color: u32,
    /// 幻灯片模式来源（跟随系统幻灯片文件夹或自定义相册）。
    #[serde(default)]
    pub slideshow_source: BackgroundSource,
    /// 幻灯片模式下的自定义图片目录路径。
    pub slideshow_folder: Option<String>,
    /// 幻灯片切换间隔（秒，默认 `1800` 即 30 分钟）。
    pub slideshow_interval_secs: u64,
    /// 幻灯片是否随机乱序播放（默认 `false`）。
    pub slideshow_shuffle: bool,
    /// 实时动效（LiveMotion）预留配置。
    #[serde(default)]
    pub live_motion: LiveMotionSettings,
    /// 动态视频模式下的本地视频文件路径（仅自定义）。
    #[serde(default)]
    pub video_path: Option<String>,
    /// 背景图片铺放适应方式。
    pub fit: BackgroundFit,
    /// 上层背景内容不透明度（`0.0..=1.0`，默认 `1.0`）。
    pub opacity: f32,
    /// 叠加在自定义媒体背景上的可读性保护薄纱强度（`0.0..=1.0`，默认 `0.55`）。
    pub scrim_strength: f32,
    /// 自定义媒体背景的独立模糊强度（`0.0..=1.0`，默认 `0.0` 清晰直出；仅作用于 `Picture` / `Slideshow` / `Video`）。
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
    /// 返回当前背景内容类型实际生效的来源（仅支持来源切换的 `Picture` / `SolidColor` / `Slideshow` 返回 `Some`）。
    #[must_use]
    pub const fn effective_source(&self) -> Option<BackgroundSource> {
        match self.mode {
            BackgroundMode::Picture => Some(self.picture_source),
            BackgroundMode::SolidColor => Some(self.solid_color_source),
            BackgroundMode::Slideshow => Some(self.slideshow_source),
            BackgroundMode::None | BackgroundMode::LiveMotion | BackgroundMode::Video => None,
        }
    }

    /// 将新图片路径前置加入最近列表，自动去重并裁剪至最多 [`MAX_RECENT_PICTURES`]（6）条；
    /// 空白路径将被静默忽略。
    pub fn push_recent_picture(&mut self, path: String) {
        if path.trim().is_empty() {
            return;
        }
        self.recent_pictures.retain(|existing| existing != &path);
        self.recent_pictures.insert(0, path);
        self.recent_pictures.truncate(MAX_RECENT_PICTURES);
    }

    /// 返回钳制在 `[0.0, 1.0]` 区间内的背景不透明度（非有限值回退为 `1.0`）。
    #[must_use]
    pub fn clamped_opacity(&self) -> f32 {
        if self.opacity.is_finite() {
            self.opacity.clamp(0.0, 1.0)
        } else {
            1.0
        }
    }

    /// 返回钳制在 `[0.0, 1.0]` 区间内的可读性薄纱强度（非有限值回退为默认值）。
    #[must_use]
    pub fn clamped_scrim_strength(&self) -> f32 {
        if self.scrim_strength.is_finite() {
            self.scrim_strength.clamp(0.0, 1.0)
        } else {
            DEFAULT_BACKGROUND_SCRIM_STRENGTH
        }
    }

    /// 返回钳制在 `[0.0, 1.0]` 区间内的独立背景模糊强度（非有限值回退为默认值 `0.0`）。
    #[must_use]
    pub fn clamped_blur_strength(&self) -> f32 {
        if self.blur_strength.is_finite() {
            self.blur_strength.clamp(0.0, 1.0)
        } else {
            DEFAULT_BACKGROUND_BLUR_STRENGTH
        }
    }

    /// 返回当前背景模式下实际生效的可读性薄纱强度（非自定义媒体模式恒返回 `0.0`）。
    #[must_use]
    pub fn effective_scrim_strength(&self) -> f32 {
        if self.mode.is_custom_media() {
            self.clamped_scrim_strength()
        } else {
            0.0
        }
    }

    /// 就地归一化全部托管背景字段（钳制浮点范围、归一化动效预设与 2D/3D 约束、裁剪最近图片列表）。
    ///
    /// 供宿主在一次性反序列化或旧扁平键迁移后调用，无需手工逐字段投影。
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

    /// 返回经 [`Self::normalize_in_place`] 归一化后的副本。
    #[must_use]
    pub fn normalized(mut self) -> Self {
        self.normalize_in_place();
        self
    }
}

/// 历史扁平背景配置键的一次性反序列化迁移辅助结构。
///
/// 供旧版本在宿主配置顶层平铺 `background_*` 键的应用在迁移到直接嵌套
/// `#[serde(default)] pub background: BackgroundSettings` 托管配置节时，
/// 仅在反序列化读取旧文件时做一次性无损转换，彻底告别运行时手工逐字段投影。
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LegacyFlatBackgroundSettings {
    /// 历史 `background_mode` 键。
    pub background_mode: Option<BackgroundMode>,
    /// 历史 `background_picture_path` 键。
    pub background_picture_path: Option<String>,
    /// 历史 `background_recent_pictures` 键。
    pub background_recent_pictures: Option<Vec<String>>,
    /// 历史 `background_solid_color` 键。
    pub background_solid_color: Option<u32>,
    /// 历史 `background_slideshow_folder` 键。
    pub background_slideshow_folder: Option<String>,
    /// 历史 `background_slideshow_interval_secs` 键。
    pub background_slideshow_interval_secs: Option<u64>,
    /// 历史 `background_slideshow_shuffle` 键。
    pub background_slideshow_shuffle: Option<bool>,
    /// 历史 `background_video_path` 键。
    pub background_video_path: Option<String>,
    /// 历史 `background_fit` 键。
    pub background_fit: Option<BackgroundFit>,
    /// 历史 `background_opacity` 键。
    pub background_opacity: Option<f32>,
    /// 历史 `background_scrim_strength` 键。
    pub background_scrim_strength: Option<f32>,
    /// 历史 `background_blur_strength` 键。
    pub background_blur_strength: Option<f32>,
}

impl LegacyFlatBackgroundSettings {
    /// 判断是否包含任意非空历史扁平字段。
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

    /// 将历史扁平字段一次性合并进托管 [`BackgroundSettings`] 并执行归一化。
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

/// 将归一化背景模糊强度（`0.0..=1.0`）映射为逻辑像素高斯模糊半径。
///
/// `0.0`（含负值与非有限值）精确映射为 `0.0`，用于在默认清晰直出时跳过 GPU 模糊开销。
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

/// 根据当前主题模式、只读系统透明策略与薄纱强度，计算叠加在自定义背景图上的保护薄纱颜色与不透明度，
/// 以在云母/亚克力或复杂壁纸场景下维持前景文字的 WCAG 可读性。
///
/// 返回的 `(color, alpha)` 中 `color.a` 与 `alpha` 保持一致。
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

/// 结合当前表面材质风格（[`SurfaceStyle`]）与只读系统透明策略，计算可读性保护薄纱颜色与不透明度（ADR-0085）。
///
/// 当系统关闭透明效果、处于高对比度主题或表面材质为不透明风格（`Solid` / `Flat`）时，
/// 无损回退至完全不透明底板（`alpha = 1.0`），确保文字对比度安全。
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

/// 统一复用 `unbound-settings-core` 六态窗口后景材质偏好（零兼容层）。
pub use unbound_settings_core::BackdropPreference;

/// 解析运行期实际生效的窗口后景材质偏好（双层叠加模型）。
///
/// 解除旧版 ADR-0091 对自定义背景模式的强制互斥挂起：仅在 [`ThemeKind::HighContrast`]
/// 或系统透明策略关闭时挂起为 [`BackdropPreference::None`]，不篡改持久化偏好。
/// 如需在上层背景完全不透明（`content_opacity >= 1.0`）时执行 DWM 挂起优化，
/// 请使用 [`resolve_effective_backdrop_preference_layered`]。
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

/// 结合上层背景内容不透明度解析运行期实际生效的窗口后景材质偏好。
///
/// 仅在以下情况下挂起底层 DWM 后景材质（绝不篡改持久化偏好）：
/// - 处于 [`ThemeKind::HighContrast`] 或系统透明策略关闭；
/// - 底层材质本身为 [`BackdropPreference::None`]；
/// - 上层存在背景内容（`mode != BackgroundMode::None`）且完全不透明（`content_opacity >= 1.0`），
///   可安全优化省去被完全遮挡的 DWM 合成开销。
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

/// 内容页面背景渲染模式（与 `unbound-settings-core::model::PageBackgroundMode` 对齐）。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PageBackgroundMode {
    /// 跟随窗口背景（默认；透出窗口后景材质或自定义壁纸）。
    #[default]
    FollowWindow,
    /// 纯色实体底板（始终使用主题中性纯色表面）。
    Solid,
}

impl PageBackgroundMode {
    /// 返回稳定的 `snake_case` 序列化键值字符串。
    #[must_use]
    pub const fn as_str(&self) -> &'static str {
        match self {
            Self::FollowWindow => "follow_window",
            Self::Solid => "solid",
        }
    }

    /// 解析原始字符串（忽略大小写与首尾空白），识别 `"solid"`，其余回退 [`Self::FollowWindow`]。
    #[must_use]
    pub fn parse_or_default(raw: &str) -> Self {
        if raw.trim().eq_ignore_ascii_case("solid") {
            Self::Solid
        } else {
            Self::FollowWindow
        }
    }
}

/// 解析内容页面是否应使用透明背景以透出窗口后景材质或自定义背景。
///
/// 仅当处于 [`PageBackgroundMode::FollowWindow`]、非 [`ThemeKind::HighContrast`]
/// 且「后景材质已激活 或 当前使用非跟随桌面的自定义背景」时返回 `true`；
/// 其余情况安全回退为实底，不改写持久化偏好。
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

/// 字体与排版偏好配置。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FontSettings {
    /// 界面主字体族名（`None` 表示跟随系统默认字体）。
    pub ui_font_family: Option<String>,
    /// 东亚/中文字体族名（`None` 表示跟随界面语言自动选定系统 CJK 字体）。
    pub cjk_font_family: Option<String>,
    /// 等宽代码字体族名（`None` 表示跟随系统默认等宽字体）。
    pub mono_font_family: Option<String>,
    /// 全局文字缩放倍率（有效范围 `0.75..=2.0`，默认 `1.0`）。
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
    /// 返回钳制在 `[0.75, 2.0]` 范围内的字体缩放倍率（非有限值回退为 `1.0`）。
    #[must_use]
    pub fn clamped_scale(&self) -> f32 {
        if self.font_scale.is_finite() {
            self.font_scale.clamp(MIN_FONT_SCALE, MAX_FONT_SCALE)
        } else {
            1.0
        }
    }
}

/// 减弱动态效果策略。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum ReducedMotionMode {
    /// 跟随操作系统无障碍「减弱动画」开关（默认）。
    #[default]
    FollowSystem,
    /// 始终开启减弱动态效果（关闭过渡与非必要动画）。
    AlwaysOn,
    /// 始终允许完整动画效果（忽略系统开关）。
    AlwaysOff,
}

/// 将动画速度倍率钳制至合法区间 `[MIN_SPEED_SCALE, MAX_ANIMATION_SPEED]`；非有限值回退为 `1.0`。
#[inline]
fn sanitize_animation_speed(speed: f32) -> f32 {
    if speed.is_finite() {
        speed.clamp(MIN_SPEED_SCALE, MAX_ANIMATION_SPEED)
    } else {
        1.0
    }
}

/// 单个动效分类的持久化偏好设置。
#[derive(Copy, Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MotionCategorySettings {
    /// 是否启用该分类动效（默认 `true`）。
    pub enabled: bool,
    /// 该分类的独立速率倍率覆写；`None` 表示跟随全局默认 `animation_speed`，
    /// `Some(v)` 表示直接覆写（非乘法叠加）。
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

/// 五分类动效偏好映射表（持久化结构，键名稳定且支持 `#[serde(default)]` 无损演进）。
#[derive(Copy, Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MotionCategorySettingsMap {
    /// 空间位移与转场（页面切换、面板展开/折叠、指示条弹簧等）。
    pub movement: MotionCategorySettings,
    /// 显隐与材质过渡（浮层/通知淡变、主题色过渡、后景叠化等）。
    pub surface_fade: MotionCategorySettings,
    /// 平滑滚动与惯性（平滑滚动、惯性甩动、滚动条显隐等）。
    pub scrolling: MotionCategorySettings,
    /// 装饰与循环动效（骨架屏扫光、加载环、不确定进度条、动态图标等）。
    pub decorative: MotionCategorySettings,
    /// 集合布局过渡（列表/网格/表格/树在排序、过滤、搜索与增删时的重排过渡）。
    pub layout_transition: MotionCategorySettings,
}

impl MotionCategorySettingsMap {
    /// 读取指定动效分类的持久化偏好。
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

    /// 获取指定动效分类持久化偏好的可变引用。
    pub fn get_mut(&mut self, category: MotionCategory) -> &mut MotionCategorySettings {
        match category {
            MotionCategory::Movement => &mut self.movement,
            MotionCategory::SurfaceFade => &mut self.surface_fade,
            MotionCategory::Scrolling => &mut self.scrolling,
            MotionCategory::Decorative => &mut self.decorative,
            MotionCategory::LayoutTransition => &mut self.layout_transition,
        }
    }

    /// 更新指定动效分类的持久化偏好。
    pub fn set(&mut self, category: MotionCategory, settings: MotionCategorySettings) {
        *self.get_mut(category) = settings;
    }
}

/// 反序列化桥接结构：用于五分类映射表识别单分类显式配置与旧字段迁移优先级。
#[derive(Default, Deserialize)]
#[serde(default)]
struct MotionCategorySettingsMapWire {
    movement: Option<MotionCategorySettings>,
    surface_fade: Option<MotionCategorySettings>,
    scrolling: Option<MotionCategorySettings>,
    decorative: Option<MotionCategorySettings>,
    layout_transition: Option<MotionCategorySettings>,
}

/// [`MotionSettings`] 的兼容反序列化桥接结构。
///
/// 负责将旧版持久化 JSON 无损迁移至四分类模型：
/// - 缺少 `enabled` 且 `animation_speed <= 0.01` 时自动迁移为 `enabled = false, animation_speed = 1.0`；
/// - 存在旧版顶级 `smooth_scrolling` 字段且 `categories.scrolling` 未显式指定时，
///   自动迁移至 `categories.scrolling.enabled`。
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

/// 动效与滚动偏好配置（ADR-0123 五分类模型）。
///
/// 保持顶级 `motion` 键名与旧版 JSON 向后兼容反序列化，新序列化不再重复写出顶级 `smooth_scrolling`。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(from = "MotionSettingsWire")]
pub struct MotionSettings {
    /// 动画总开关（默认 `true`）。
    pub enabled: bool,
    /// 全局默认动画速率倍率（常用档位 `0.5`、`0.75`、`1.0`、`1.25`、`1.5`、`2.0`，默认 `1.0`）。
    pub animation_speed: f32,
    /// 减弱动态效果策略。
    pub reduced_motion: ReducedMotionMode,
    /// 五分类独立开关与速度覆写配置。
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
    /// 结合操作系统减弱动态效果标志，解析实际是否应启用减弱动态效果。
    #[must_use]
    pub const fn effective_reduced_motion(&self, os_reduced_motion: bool) -> bool {
        match self.reduced_motion {
            ReducedMotionMode::FollowSystem => os_reduced_motion,
            ReducedMotionMode::AlwaysOn => true,
            ReducedMotionMode::AlwaysOff => false,
        }
    }

    /// 结合操作系统减弱动态效果标志，计算实际生效的全局默认动画速度倍率。
    ///
    /// 若总开关关闭或有效减弱动态效果为 `true`，恒返回 `0.0`；否则将 `animation_speed`
    /// 钳制至 `[MIN_SPEED_SCALE, MAX_ANIMATION_SPEED]`（非有限值回退为 `1.0`）。
    #[must_use]
    pub fn effective_speed_scale(&self, os_reduced_motion: bool) -> f32 {
        if !self.enabled || self.effective_reduced_motion(os_reduced_motion) {
            return 0.0;
        }
        sanitize_animation_speed(self.animation_speed)
    }

    /// 将持久化动效设置结合操作系统减弱动态效果标志，解析为定长 `Copy` 的 [`MotionPolicy`]。
    ///
    /// 分类速度严格遵循非乘法覆写原则：`None` 跟随全局默认 `animation_speed`，
    /// `Some(v)` 直接覆写该分类速率并钳制至 `[MIN_SPEED_SCALE, MAX_ANIMATION_SPEED]`。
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

/// 全局加载占位防闪烁默认延迟显现阈值（毫秒，ADR-0115）。
pub const DEFAULT_LOADING_FEEDBACK_DELAY_MS: u32 = 250;

/// 全局加载占位防闪烁默认最短停留保护时长（毫秒，ADR-0115）。
pub const DEFAULT_LOADING_FEEDBACK_MIN_VISIBLE_MS: u32 = 200;

/// 全局加载占位延迟与最短停留时长的合法上限（毫秒，`0..=2000`）。
pub const MAX_LOADING_FEEDBACK_MS: u32 = 2000;

const fn clamp_loading_feedback_ms(ms: u32) -> u32 {
    if ms > MAX_LOADING_FEEDBACK_MS {
        MAX_LOADING_FEEDBACK_MS
    } else {
        ms
    }
}

/// 运行时全局加载占位防闪烁策略（`Copy` 零堆分配值类型，ADR-0115）。
///
/// 由 [`LoadingFeedbackSettings::resolve_policy`] 解析并经 `AppContext` / `AppRuntime` /
/// `MultiWindowCoordinator` 注入运行时，供 `ContentTransitionHost`、`LoadingScopeState`
/// 与 `TreeView` 在未显式覆写延迟时默认继承。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct LoadingFeedbackPolicy {
    /// 延迟显现阈值（毫秒，规范化范围 `0..=2000`，默认 `250`）。
    pub delay_ms: u32,
    /// 占位显现后的最短停留保护时长（毫秒，规范化范围 `0..=2000`，默认 `200`）。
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
    /// 构造规范化后的运行时加载反馈策略（自动钳制至 `0..=2000ms`）。
    #[must_use]
    pub const fn new(delay_ms: u32, min_visible_ms: u32) -> Self {
        Self {
            delay_ms: clamp_loading_feedback_ms(delay_ms),
            min_visible_ms: clamp_loading_feedback_ms(min_visible_ms),
        }
    }

    /// 返回规范化钳制至 `0..=2000ms` 的策略副本。
    #[must_use]
    pub const fn normalized(self) -> Self {
        Self::new(self.delay_ms, self.min_visible_ms)
    }

    /// 覆写延迟显现阈值并自动钳制至 `0..=2000ms`。
    #[must_use]
    pub const fn with_delay_ms(mut self, delay_ms: u32) -> Self {
        self.delay_ms = clamp_loading_feedback_ms(delay_ms);
        self
    }

    /// 覆写最短停留保护时长并自动钳制至 `0..=2000ms`。
    #[must_use]
    pub const fn with_min_visible_ms(mut self, min_visible_ms: u32) -> Self {
        self.min_visible_ms = clamp_loading_feedback_ms(min_visible_ms);
        self
    }
}

/// 全局加载占位防闪烁持久化配置（纯内存零磁盘 I/O，ADR-0062 / ADR-0115）。
///
/// 缺省字段反序列化时自动回退默认值（`delay_ms = 250`、`min_visible_ms = 200`）；
/// 所有运行时解析均自动将数值规范化钳制至 `0..=2000ms`。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct LoadingFeedbackSettings {
    /// 延迟显现阈值（毫秒，默认 `250`，规范化范围 `0..=2000`）。
    pub delay_ms: u32,
    /// 占位显现后的最短停留保护时长（毫秒，默认 `200`，规范化范围 `0..=2000`）。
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
    /// 返回规范化钳制至 `0..=2000ms` 的延迟显现阈值。
    #[must_use]
    pub const fn clamped_delay_ms(&self) -> u32 {
        clamp_loading_feedback_ms(self.delay_ms)
    }

    /// 返回规范化钳制至 `0..=2000ms` 的最短停留保护时长。
    #[must_use]
    pub const fn clamped_min_visible_ms(&self) -> u32 {
        clamp_loading_feedback_ms(self.min_visible_ms)
    }

    /// 返回各字段均已规范化钳制至 `0..=2000ms` 的配置副本。
    #[must_use]
    pub const fn normalized(&self) -> Self {
        Self {
            delay_ms: self.clamped_delay_ms(),
            min_visible_ms: self.clamped_min_visible_ms(),
        }
    }

    /// 解析为定长 `Copy` 的运行时 [`LoadingFeedbackPolicy`]。
    #[must_use]
    pub const fn resolve_policy(&self) -> LoadingFeedbackPolicy {
        LoadingFeedbackPolicy::new(self.delay_ms, self.min_visible_ms)
    }
}

/// 固定宽度模式下标签的默认目标宽度（逻辑像素）。
pub const DEFAULT_TAB_FIXED_WIDTH: f32 = 140.0;

/// 固定宽度模式下标签允许的最小宽度（逻辑像素）。
pub const MIN_TAB_FIXED_WIDTH: f32 = 100.0;

/// 固定宽度模式下标签允许的最大宽度（逻辑像素）。
pub const MAX_TAB_FIXED_WIDTH: f32 = 280.0;

/// 自适应模式下单个标签的默认最小宽度（逻辑像素）。
pub const DEFAULT_TAB_MIN_WIDTH: f32 = 140.0;

/// 自适应模式下单个标签的默认最大宽度（逻辑像素）。
pub const DEFAULT_TAB_MAX_WIDTH: f32 = 240.0;

/// 自适应模式标签宽度的安全下界（逻辑像素）。
const MIN_TAB_WIDTH_BOUND: f32 = 60.0;

/// 自适应模式标签宽度的安全上界（逻辑像素）。
const MAX_TAB_WIDTH_BOUND: f32 = 400.0;

/// 标签栏标签宽度模式偏好（设置中心与工作区标签栏共享的唯一模型契约）。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum TabWidthModePreference {
    /// 自适应模式：按标题自然宽度排布，并在空间不足时等比收缩至最小宽度。
    #[default]
    Adaptive,
    /// 固定宽度模式：所有常规标签使用统一的固定宽度。
    Fixed,
}

/// 工作区标签宽度模式与尺寸约束配置。
#[derive(Copy, Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TabSizingSettings {
    /// 标签宽度排布模式（默认 [`TabWidthModePreference::Adaptive`]）。
    pub mode: TabWidthModePreference,
    /// 固定宽度模式下的目标标签宽度（逻辑像素，默认 `140.0`，合法区间 `100.0..=280.0`）。
    pub fixed_width: f32,
    /// 自适应模式下的单个标签最小宽度（逻辑像素，默认 `140.0`）。
    pub min_width: f32,
    /// 自适应模式下的单个标签最大宽度（逻辑像素，默认 `240.0`）。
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
    /// 返回钳制到合法区间 `[100.0, 280.0]` 的固定标签宽度；非有限值（`NaN`/`Inf`）回退默认 `140.0`。
    #[must_use]
    pub fn clamped_fixed_width(self) -> f32 {
        if self.fixed_width.is_finite() {
            self.fixed_width
                .clamp(MIN_TAB_FIXED_WIDTH, MAX_TAB_FIXED_WIDTH)
        } else {
            DEFAULT_TAB_FIXED_WIDTH
        }
    }

    /// 就地校验并规范化全部数值字段：过滤 `NaN`/`Inf`，将 `fixed_width` 钳制到 `100.0..=280.0`，
    /// 并确保 `min_width` 与 `max_width` 处于合法区间且满足 `min_width <= max_width`。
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

    /// 返回经过 [`Self::sanitize`] 规范化后的副本。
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

        // 空白路径应被忽略。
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

        // 重复路径应去重并提到首位。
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

        // 表面材质适配：Acrylic / Translucent 保留半透明薄纱，Solid / Flat / 关闭系统透明 / 高对比回退不透明。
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

        // 旧版配置缺失 cjk_font_family 字段时必须平滑回退为 None。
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
        // 四态循环完整闭环：Light -> Dark -> System -> HighContrast -> Light。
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

        // 三态循环保持既有向后兼容行为不变。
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

        // 旧配置 JSON 缺失 blur_strength 字段时应无损反序列化为 0.0。
        let legacy_json =
            r#"{"mode":"Picture","picture_path":"wall.png","opacity":0.9,"scrim_strength":0.4}"#;
        let parsed: BackgroundSettings =
            serde_json::from_str(legacy_json).expect("deserialize legacy BackgroundSettings");
        assert_eq!(parsed.mode, BackgroundMode::Picture);
        assert_eq!(parsed.blur_strength, 0.0);
        assert!((parsed.scrim_strength - 0.4).abs() < 1e-6);

        // 旧配置 FollowDesktop 应自动迁移为 None。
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
        // 非高对比 + 系统透明开启：所有背景内容类型均不再无条件强制挂起后景。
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
            // 高对比或系统透明关闭时统一挂起为 None。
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

        // 分层优化：上层半透明（0.5）保留底层材质；完全不透明（1.0）且非 None 时安全挂起 DWM。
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
        // 1. 旧版 JSON：缺少 enabled 且 animation_speed <= 0.01，smooth_scrolling = false。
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

        // 新序列化不得重复写出顶级 smooth_scrolling，且可无损往返。
        let reserialized =
            serde_json::to_string(&parsed).expect("serialize migrated MotionSettings");
        assert!(
            !reserialized.contains("smooth_scrolling"),
            "new serialization must not emit legacy top-level smooth_scrolling: {reserialized}"
        );
        let round_trip: MotionSettings =
            serde_json::from_str(&reserialized).expect("round-trip migrated MotionSettings");
        assert_eq!(round_trip, parsed);

        // 2. 旧版 JSON：缺少 enabled 且 animation_speed = 0.01（边界值），同样迁为关闭并重置默认速度为 1.0。
        let legacy_edge = r#"{"animation_speed":0.01,"smooth_scrolling":true}"#;
        let parsed_edge: MotionSettings =
            serde_json::from_str(legacy_edge).expect("deserialize legacy edge motion JSON");
        assert!(!parsed_edge.enabled);
        assert!((parsed_edge.animation_speed - 1.0).abs() < 1e-6);
        assert!(parsed_edge.categories.scrolling.enabled);

        // 3. 旧版 JSON：正常速度（1.5x）且缺少 enabled，应默认开启并迁移 smooth_scrolling。
        let legacy_normal =
            r#"{"animation_speed":1.5,"reduced_motion":"AlwaysOff","smooth_scrolling":false}"#;
        let parsed_normal: MotionSettings =
            serde_json::from_str(legacy_normal).expect("deserialize legacy normal motion JSON");
        assert!(parsed_normal.enabled);
        assert!((parsed_normal.animation_speed - 1.5).abs() < 1e-6);
        assert_eq!(parsed_normal.reduced_motion, ReducedMotionMode::AlwaysOff);
        assert!(!parsed_normal.categories.scrolling.enabled);

        // 4. 空对象 JSON：全部回落默认值。
        let empty_parsed: MotionSettings =
            serde_json::from_str("{}").expect("deserialize empty motion JSON");
        assert_eq!(empty_parsed, MotionSettings::default());

        // 5. 旧版四分类 JSON（缺失 layout_transition）：无损反序列化并默认开启 layout_transition。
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
        motion.categories.decorative.speed_scale = Some(9.0); // 超出上界应钳制至 MAX_SPEED_SCALE
        motion.categories.layout_transition.speed_scale = Some(1.25);

        let policy = motion.resolve_policy(false);
        assert!(policy.enabled);
        assert!(!policy.reduced_motion);
        assert!((policy.speed_scale - 1.5).abs() < 1e-6);

        // Movement 被关闭：effective_speed_for 返回 0.0，应瞬切。
        assert!(!policy.effective_enabled(MotionCategory::Movement));
        assert_eq!(policy.effective_speed_for(MotionCategory::Movement), 0.0);

        // SurfaceFade 显式覆写 0.5x：非乘法叠加（不是 1.5 * 0.5 = 0.75，而是精确 0.5）。
        assert!(policy.effective_enabled(MotionCategory::SurfaceFade));
        assert!((policy.effective_speed_for(MotionCategory::SurfaceFade) - 0.5).abs() < 1e-6);

        // Scrolling 显式覆写 2.0x：精确 2.0（不是 1.5 * 2.0）。
        assert!((policy.effective_speed_for(MotionCategory::Scrolling) - 2.0).abs() < 1e-6);

        // Decorative 显式覆写 9.0x：钳制至 MAX_SPEED_SCALE (2.0)。
        assert!(
            (policy.effective_speed_for(MotionCategory::Decorative) - MAX_SPEED_SCALE).abs() < 1e-6
        );

        // LayoutTransition 显式覆写 1.25x：非乘法覆写。
        assert!(policy.effective_enabled(MotionCategory::LayoutTransition));
        assert!((policy.effective_speed_for(MotionCategory::LayoutTransition) - 1.25).abs() < 1e-6);

        // 改为 None 时跟随全局默认 1.5x；非有限值与下界安全钳制。
        motion.categories.decorative.speed_scale = None;
        motion.categories.scrolling.speed_scale = Some(0.001);
        let policy2 = motion.resolve_policy(false);
        assert!((policy2.effective_speed_for(MotionCategory::Decorative) - 1.5).abs() < 1e-6);
        assert!(
            (policy2.effective_speed_for(MotionCategory::Scrolling) - MIN_SPEED_SCALE).abs() < 1e-6
        );

        // OS 开启减弱动态时 FollowSystem 生效，全部非 essential 瞬切。
        let os_reduced = motion.resolve_policy(true);
        assert!(os_reduced.reduced_motion);
        for cat in MotionCategory::ALL {
            assert!(!os_reduced.effective_enabled(cat));
            assert_eq!(os_reduced.effective_speed_for(cat), 0.0);
        }

        // 总开关关闭时即使 AlwaysOff 也全部瞬切（且不豁免 essential）。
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

        // FollowWindow + FollowDesktop + backdrop_active = true -> 透明
        assert!(resolve_page_transparent_background(
            PageBackgroundMode::FollowWindow,
            BackgroundMode::None,
            ThemeKind::Dark,
            true,
        ));
        // FollowWindow + FollowDesktop + backdrop_active = false -> 回退实底
        assert!(!resolve_page_transparent_background(
            PageBackgroundMode::FollowWindow,
            BackgroundMode::None,
            ThemeKind::Light,
            false,
        ));
        // FollowWindow + 自定义壁纸（即使 backdrop 未激活）-> 透明透出壁纸
        assert!(resolve_page_transparent_background(
            PageBackgroundMode::FollowWindow,
            BackgroundMode::Picture,
            ThemeKind::Dark,
            false,
        ));
        // HighContrast 一律强制实底
        assert!(!resolve_page_transparent_background(
            PageBackgroundMode::FollowWindow,
            BackgroundMode::Picture,
            ThemeKind::HighContrast,
            true,
        ));
        // Solid 一律实底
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
