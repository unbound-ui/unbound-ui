//! 强类型内置设置模块数据模型（覆盖既有 8 大模块与新增 B1–B7 共 15 大模块）。
//!
//! 本模块保持严格纯内存与零 UI/GPU/平台依赖（ADR-0062），仅使用基础值类型与
//! `serde` 序列化契约，供无头服务、CLI、测试与设置 UI 层共享同一状态真相源。

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// 默认 MCP HTTP/SSE 监听端口。
pub const DEFAULT_MCP_PORT: u16 = 18420;
/// 默认网络超时秒数。
pub const DEFAULT_NETWORK_TIMEOUT_SECS: u32 = 30;
/// 默认最大缓存容量（MiB）。
pub const DEFAULT_MAX_CACHE_MB: u32 = 2048;

/// 侧栏三大权威分区。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SidebarZone {
    /// 顶部体验与个性化区。
    Experience,
    /// 中部应用与工作流区。
    App,
    /// 底部系统与维护区。
    System,
}

/// 15 大内置设置模块标识（既有 8 大模块 + 新增 B1–B7 通用桌面模块）。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BuiltinModuleId {
    /// 外观与主题（含圆角、外框焦点与五分类动效）。
    Appearance,
    /// 个性化背景。
    Background,
    /// 显示缩放与字体。
    Display,
    /// 语言与日期时间格式。
    Language,
    /// B2：工作区与标签页。
    Workspace,
    /// B4：输入与中文检索。
    InputAndSearch,
    /// B1（条件内置）：快捷键。
    Shortcuts,
    /// 网络与代理镜像。
    Network,
    /// 提示与交互行为。
    PromptsAndBehavior,
    /// B7：存储与缓存。
    Storage,
    /// B3（条件内置）：诊断与性能。
    Diagnostics,
    /// B5（条件内置）：MCP 服务与权限。
    Mcp,
    /// B6（条件内置）：系统集成与权限隐私。
    SystemAndPermissions,
    /// 条件内置：安装产物管理。
    Installation,
    /// 应用更新。
    Updates,
}

impl BuiltinModuleId {
    /// 全部 15 个内置模块的权威注册顺序。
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

    /// 返回稳定的小写模块键名。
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

    /// 按字符串键名解析内置模块标识。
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

    /// 返回模块所属权威侧栏分区。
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

    /// 判断是否为条件内置模块（ADR-0135：未注入对应运行时桥接时自动隐藏）。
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

/// 主题偏好。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ThemeMode {
    /// 跟随操作系统主题。
    #[default]
    System,
    /// 浅色主题。
    Light,
    /// 深色主题。
    Dark,
    /// 高对比度主题。
    HighContrast,
}

/// 表面材质风格。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SurfaceStyle {
    /// 标准 Fluent 2 层级材质。
    #[default]
    Standard,
    /// 通透玻璃质感。
    Translucent,
    /// 纯实色高清晰度。
    Solid,
}

/// 强调色来源模式。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AccentSource {
    /// 跟随系统强调色。
    #[default]
    System,
    /// 内置品牌预设。
    Brand,
    /// 用户自定义 RGB 十六进制颜色。
    Custom,
}

/// 窗口后景材质偏好（全仓唯一六态权威定义）。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BackdropPreference {
    /// 禁用窗口级透明后景，使用不透明主题表面底色。
    None,
    /// Windows 11 标准 Mica 云母材质（默认值）。
    #[default]
    Mica,
    /// Windows 11 Tabbed（Mica Alt）高浓度云母材质。
    #[serde(alias = "mica_alt")]
    Tabbed,
    /// 透明模糊 Acrylic 亚克力材质。
    Acrylic,
    /// 跟随系统默认策略。
    System,
    /// 纯透明无系统材质（按像素 Alpha 合成透视桌面，关闭系统圆角）。
    Transparent,
}

impl BackdropPreference {
    /// 返回稳定的 `snake_case` 序列化键值字符串。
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

    /// 解析原始字符串（忽略大小写与首尾空白），未知或空值统一回退至权威默认值 [`Self::default`]（[`Self::Mica`]）。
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

/// 内容页面背景渲染模式。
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

/// 圆角风格预设。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CornerPreset {
    /// 直角。
    Sharp,
    /// 默认 Fluent 2 圆角。
    #[default]
    Rounded,
    /// 大圆角。
    Soft,
    /// 自定义超椭圆参数。
    Custom,
}

/// 焦点环显示策略。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FocusRingPolicy {
    /// 仅键盘导航时显示（默认）。
    #[default]
    KeyboardOnly,
    /// 始终显示。
    Always,
    /// 高对比度增强。
    HighContrast,
}

/// 减弱动态效果策略。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReducedMotionPolicy {
    /// 跟随操作系统设置。
    #[default]
    System,
    /// 强制减弱动画。
    Reduce,
    /// 完整动画。
    Full,
}

/// 外观与动效设置段（既有模块 1）。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppearanceSection {
    /// 主题模式。
    pub theme: ThemeMode,
    /// 表面材质风格。
    pub surface_style: SurfaceStyle,
    /// 强调色来源。
    pub accent_source: AccentSource,
    /// 自定义强调色 RGB（`0xRRGGBB`）。
    pub accent_custom_rgb: u32,
    /// 最近使用的自定义强调色列表（最多 6 项）。
    pub recent_accent_colors: Vec<u32>,
    /// 标题栏应用强调色。
    pub title_bar_accent: bool,
    /// 窗口后景材质偏好。
    pub backdrop: BackdropPreference,
    /// 连续后景强度（`0.0..=1.0`）。
    pub backdrop_strength: f32,
    /// 内容页面背景渲染模式（默认跟随窗口背景）。
    #[serde(default)]
    pub page_background_mode: PageBackgroundMode,
    /// 圆角预设。
    pub corner_preset: CornerPreset,
    /// 圆角缩放倍率（`0.0..=2.0`）。
    pub corner_scale: f32,
    /// 超椭圆指数 `n`（`2.0..=8.0`）。
    pub corner_superellipse_n: f32,
    /// 外框主宽度（px，`1.0..=4.0`）。
    pub outline_primary_width: f32,
    /// 外框外扩间距（px，`0.0..=4.0`）。
    pub outline_outset_gap: f32,
    /// 焦点环策略。
    pub focus_policy: FocusRingPolicy,
    /// 动画总开关。
    pub animations_enabled: bool,
    /// 减弱动态策略。
    pub reduced_motion: ReducedMotionPolicy,
    /// 默认动效速度倍率（`0.25..=3.0`）。
    pub animation_speed: f32,
    /// 五分类动画开关：位移动画。
    pub anim_movement: bool,
    /// 五分类动画开关：表面淡入淡出。
    pub anim_surface_fade: bool,
    /// 五分类动画开关：平滑滚动。
    pub anim_scrolling: bool,
    /// 五分类动画开关：装饰微动效。
    pub anim_decorative: bool,
    /// 五分类动画开关：布局过渡。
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

/// 上层背景内容来源。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BackgroundSource {
    /// 跟随桌面（壁纸、纯色或系统幻灯片文件夹）。
    #[serde(alias = "FollowDesktop")]
    FollowDesktop,
    /// 自定义资源或颜色（默认，兼容存量配置）。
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

/// 实时动效渲染维度。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum LiveMotionDimension {
    /// 2D 模式。
    #[serde(rename = "2d", alias = "dim_2d", alias = "Dim2D")]
    Dim2D,
    /// 3D 模式（默认）。
    #[default]
    #[serde(rename = "3d", alias = "dim_3d", alias = "Dim3D")]
    Dim3D,
}

/// 实时动效（LiveMotion）配置。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LiveMotionSection {
    /// 实时动效预设 ID（默认 `"vector_field"`）。
    pub preset_id: String,
    /// 是否同步当前主题强调色。
    pub sync_accent_color: bool,
    /// 关闭强调色同步时使用的自定义主色 RGB（`0x00RRGGBB`，默认 `None`）。
    #[serde(default)]
    pub custom_color_rgb: Option<u32>,
    /// 动效播放速率倍率（`0.1..=3.0`，默认 `1.0`）。
    pub speed: f32,
    /// 连续画面密度倍率（`0.4..=3.0`，默认 `1.2`）。
    #[serde(
        default = "default_live_motion_density",
        deserialize_with = "deserialize_live_motion_density"
    )]
    pub density: f32,
    /// 渲染维度（`Dim2D` / `Dim3D`，默认 `Dim3D`）。
    pub dimension: LiveMotionDimension,
    /// 3D 旋转开关（仅 3D 模式下生效，默认 `true`）。
    pub rotate_3d: bool,
    /// 失焦时保持流畅帧率并平滑放慢播放速度（默认 `true`）。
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

/// 上层背景内容模式（旧 `follow_desktop` / `FollowDesktop` 自动迁移为 `none`）。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BackgroundMode {
    /// 无上层背景内容（展示底层窗口后景材质或主题中性底板）。
    #[default]
    #[serde(alias = "FollowDesktop", alias = "follow_desktop")]
    None,
    /// 单张图片。
    Picture,
    /// 纯色背景。
    SolidColor,
    /// 幻灯片轮播。
    Slideshow,
    /// 实时动效背景（LiveMotion）。
    LiveMotion,
    /// 视频背景（仅自定义）。
    Video,
}

/// 背景填充适应模式。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BackgroundFit {
    /// 等比裁剪铺满。
    #[default]
    Fill,
    /// 等比完整适应。
    Fit,
    /// 拉伸铺满。
    Stretch,
    /// 平铺。
    Tile,
    /// 居中。
    Center,
}

/// 个性化背景设置段（既有模块 2）。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BackgroundSection {
    /// 上层背景内容模式。
    pub mode: BackgroundMode,
    /// 图片来源（跟随桌面或自定义）。
    #[serde(default)]
    pub picture_source: BackgroundSource,
    /// 单张图片路径。
    pub picture_path: String,
    /// 幻灯片来源（跟随桌面或自定义）。
    #[serde(default)]
    pub slideshow_source: BackgroundSource,
    /// 幻灯片目录路径。
    pub slideshow_dir: String,
    /// 实时动效预留配置。
    #[serde(default)]
    pub live_motion: LiveMotionSection,
    /// 视频文件路径（仅自定义）。
    pub video_path: String,
    /// 纯色来源（跟随桌面或自定义）。
    #[serde(default)]
    pub solid_color_source: BackgroundSource,
    /// 纯色 RGB（`0xRRGGBB`）。
    pub solid_color_rgb: u32,
    /// 适应模式。
    pub fit: BackgroundFit,
    /// 模糊半径（px，`0.0..=64.0`）。
    pub blur: f32,
    /// 不透明度（`0.0..=1.0`）。
    pub opacity: f32,
    /// 可读性薄纱强度（`0.0..=1.0`）。
    pub scrim: f32,
    /// 幻灯片轮播间隔（秒，`5..=86400`）。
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

/// 显示缩放、字体与帧率调度设置段（既有模块 3）。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DisplaySection {
    /// UI 缩放倍率（`1.0..=3.5`）。
    pub ui_scale: f32,
    /// 界面主字体家族名称（空字符串表示系统默认）。
    pub ui_font: String,
    /// 东亚/中文字体家族名称（空字符串表示跟随界面语言自动选定）。
    #[serde(default)]
    pub cjk_font: String,
    /// 等宽字体家族名称（空字符串表示系统默认）。
    pub mono_font: String,
    /// 文字字号缩放倍率（`0.75..=2.0`）。
    pub font_scale: f32,
    /// 动态帧率节拍与低延迟主动交互调度配置 JSON 表示（ADR-0136；`null` 表示默认配置）。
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

/// 日期时间区域策略。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DateTimeRegionPolicy {
    /// 跟随操作系统区域格式。
    #[default]
    System,
    /// 跟随应用界面语言。
    AppLocale,
    /// 自定义格式。
    Custom,
}

/// 小时制偏好。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ClockFormat {
    /// 跟随系统。
    #[default]
    System,
    /// 12 小时制。
    Hour12,
    /// 24 小时制。
    Hour24,
}

/// 秒数显示偏好。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SecondsDisplay {
    /// 跟随系统。
    #[default]
    System,
    /// 显示秒数。
    Show,
    /// 隐藏秒数。
    Hide,
}

/// 语言与区域设置段（既有模块 4）。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct LanguageSection {
    /// BCP-47 语言标签（`"auto"` 表示跟随系统）。
    pub locale: String,
    /// 日期时间区域策略。
    pub date_time_region: DateTimeRegionPolicy,
    /// 日期格式预设标识（如 `"iso"`, `"ymd_slash"`, `"mdy_slash"` 等）。
    pub date_format: String,
    /// 小时制偏好。
    pub clock_format: ClockFormat,
    /// 秒数显隐偏好。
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

/// 网络档案模式。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NetworkProfileMode {
    /// 共享系统/全局网络档案。
    #[default]
    #[serde(alias = "Shared")]
    Shared,
    /// 应用独立网络档案（兼容存量 `Independent` / `AppOverride` / `app_override`）。
    #[serde(alias = "Independent", alias = "AppOverride", alias = "app_override")]
    Independent,
}

/// 代理模式。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProxyMode {
    /// 跟随系统代理（兼容存量 `System` / `Auto` / `auto`）。
    #[default]
    #[serde(alias = "System", alias = "Auto", alias = "auto")]
    System,
    /// 禁用代理（直连）。
    #[serde(alias = "Direct")]
    Direct,
    /// 手动指定代理服务器。
    #[serde(alias = "Manual")]
    Manual,
}

/// 代理协议。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProxyProtocol {
    /// HTTP 代理。
    #[default]
    #[serde(alias = "Http")]
    Http,
    /// HTTPS 代理。
    #[serde(alias = "Https")]
    Https,
    /// SOCKS5 代理。
    #[serde(alias = "Socks5")]
    Socks5,
}

/// URL 镜像重写规则条目。
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct MirrorRule {
    /// 规则唯一标识。
    pub id: String,
    /// 规则显示名称。
    pub name: String,
    /// 是否启用。
    pub enabled: bool,
    /// 匹配的源主机名列表。
    pub hosts: Vec<String>,
    /// 重写目标模板 URL。
    pub target_template: String,
}

/// 手动模式默认下载并发线程数（`1`）。
pub const DEFAULT_DOWNLOAD_MANUAL_THREADS: u8 = 1;
/// 手动模式最小下载并发线程数（`1`）。
pub const MIN_DOWNLOAD_MANUAL_THREADS: u8 = 1;
/// 下载并发线程数硬上限（`16`）。
pub const MAX_DOWNLOAD_THREADS: u8 = 16;
/// 自适应模式显式配置非零上限时的最小值（`2`）。
pub const MIN_DOWNLOAD_ADAPTIVE_MAX_THREADS: u8 = 2;

/// 下载并发控制模式。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DownloadConcurrencyMode {
    /// 手动固定并发线程数。
    Manual,
    /// 智能自适应并发线程数（默认）。
    #[default]
    Adaptive,
}

/// 网络与代理镜像设置段（既有模块 5）。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct NetworkSection {
    /// 网络档案模式。
    pub profile_mode: NetworkProfileMode,
    /// 代理模式。
    pub proxy_mode: ProxyMode,
    /// 代理协议。
    pub proxy_protocol: ProxyProtocol,
    /// 代理主机地址。
    pub proxy_host: String,
    /// 代理端口（`1..=65535`）。
    pub proxy_port: u16,
    /// 代理认证用户名。
    pub proxy_username: String,
    /// 代理认证密码（敏感字段：导出时强制脱敏剥离）。
    pub proxy_password: String,
    /// 代理绕过列表（逗号或换行分隔）。
    pub proxy_bypass: String,
    /// 网络超时（秒，`1..=300`）。
    pub timeout_secs: u32,
    /// 下载并发控制模式（默认 `Adaptive`）。
    pub download_concurrency_mode: DownloadConcurrencyMode,
    /// 手动固定下载并发线程数（默认 `1`，合法范围 `1..=16`）。
    pub download_manual_threads: u8,
    /// 智能自适应最大线程上限（`0` 表示按设备自适应，非零合法范围 `2..=16`）。
    pub download_adaptive_max_threads: u8,
    /// URL 镜像重写规则列表。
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

/// 主窗口关闭行为。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WindowClosePolicy {
    /// 每次询问。
    #[default]
    Ask,
    /// 最小化至系统托盘。
    MinimizeToTray,
    /// 直接退出应用。
    Exit,
}

/// UI 调试工具（DevTools）开放策略。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DevToolsAccessPolicy {
    /// 禁用。
    Disabled,
    /// 仅开发或显式命令开启。
    OnDemand,
    /// 始终允许快捷键（F12）开启。
    #[default]
    AlwaysEnabled,
}

/// 提示与行为设置段（既有模块 6）。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PromptsAndBehaviorSection {
    /// 主窗口关闭行为。
    pub window_close_policy: WindowClosePolicy,
    /// 已记忆的弹窗决策映射（`prompt_id -> action_id`）。
    pub remembered_decisions: BTreeMap<String, String>,
    /// DevTools 开放策略。
    pub devtools_policy: DevToolsAccessPolicy,
    /// 全局加载态延迟显现时长（毫秒，`0..=1000`）。
    pub loading_delay_ms: u32,
    /// 左键单击误触冷却时长（毫秒，`0..=1000`）。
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

/// 安装产物管理设置段（既有条件模块 7）。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct InstallationSection {
    /// 进入安装产物页面时是否自动触发重新探测。
    pub auto_refresh_on_enter: bool,
    /// 偏好维护的安装产物键集合。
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

/// 应用更新通道。
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UpdateChannel {
    /// 稳定版通道。
    #[default]
    #[serde(alias = "Stable")]
    Stable,
    /// 预览版通道（兼容存量 `Preview` / `Beta` / `Nightly` / `beta` / `nightly` / `prerelease` 配置无缝迁移）。
    #[serde(
        alias = "Preview",
        alias = "Beta",
        alias = "Nightly",
        alias = "beta",
        alias = "nightly",
        alias = "prerelease"
    )]
    Preview,
    /// 宿主自定义发布通道。
    #[serde(alias = "Custom")]
    Custom(String),
}

impl UpdateChannel {
    /// 返回稳定通道标识字符串。
    #[must_use]
    pub fn as_str(&self) -> &str {
        match self {
            Self::Stable => "stable",
            Self::Preview => "preview",
            Self::Custom(name) => name.as_str(),
        }
    }
}

/// 应用更新设置段（既有模块 8）。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct UpdatesSection {
    /// 发布通道。
    pub channel: UpdateChannel,
    /// 启动时自动检查更新。
    pub auto_check: bool,
    /// 发现新版本后在后台静默自动下载更新包（默认 `false`）。
    pub auto_download: bool,
    /// 退出应用时自动应用已下载更新。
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

/// 页面状态持久化策略（B2 Workspace）。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PagePersistencePolicy {
    /// 完整恢复上次打开的标签页与滚动位置。
    #[default]
    RestoreAll,
    /// 仅恢复固定标签页。
    PinnedOnly,
    /// 每次启动打开空白初始页。
    CleanStart,
}

/// B2：工作区与标签页设置段。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct WorkspaceSection {
    /// 启动时恢复上次会话。
    pub restore_session: bool,
    /// 关闭多个标签页时弹出确认。
    pub confirm_multi_tab_close: bool,
    /// 最近关闭标签页历史上限（`5..=200`）。
    pub max_recent_tabs: u32,
    /// 水平标签页最小宽度（px，`60..=400`）。
    pub tab_min_width: u32,
    /// 水平标签页最大宽度（px，`120..=600`）。
    pub tab_max_width: u32,
    /// 是否启用垂直标签页。
    pub vertical_tabs: bool,
    /// 垂直标签栏是否固定展开。
    pub vertical_tabs_pinned: bool,
    /// 垂直标签栏宽度（px，`160..=480`）。
    pub vertical_tabs_width: u32,
    /// 标签悬停预览。
    pub tab_hover_preview: bool,
    /// 标签实时内容预览。
    pub tab_live_preview: bool,
    /// 首次启动展示欢迎页。
    pub show_welcome_on_startup: bool,
    /// 页面持久化策略。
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

/// 默认右键菜单模式（B4 InputAndSearch）。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ContextMenuMode {
    /// 精简现代菜单。
    #[default]
    Compact,
    /// 完整经典菜单。
    Full,
}

/// 六套主流双拼键盘方案（供纯内存中文检索与 B4 InputAndSearch 共享）。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ShuangpinScheme {
    /// 微软双拼。
    #[default]
    Microsoft,
    /// 小鹤双拼。
    Xiaohe,
    /// 自然码双拼。
    Ziranma,
    /// 搜狗双拼。
    Sogou,
    /// 智能 ABC 双拼。
    SmartAbc,
    /// 紫光双拼。
    Ziguang,
}

impl ShuangpinScheme {
    /// 全部六套主流双拼方案列表。
    pub const ALL: [Self; 6] = [
        Self::Microsoft,
        Self::Xiaohe,
        Self::Ziranma,
        Self::Sogou,
        Self::SmartAbc,
        Self::Ziguang,
    ];

    /// 返回方案稳定字符串标识。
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

    /// 按字符串标识解析双拼方案。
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

/// 防误拖拽起拖位移安全下限（dp，对齐 ADR-0140）。
pub const MIN_DRAG_GUARD_START_DP: f64 = 5.0;
/// 防误拖拽意图武装最小时长安全下限（ms，对齐 ADR-0140）。
pub const MIN_DRAG_GUARD_INTENT_MS: u64 = 120;
/// 防误拖拽变更落点停留确认安全下限（ms，对齐 ADR-0140）。
pub const MIN_DRAG_GUARD_TARGET_DWELL_MS: u64 = 40;
/// 防误拖拽高危落点首次停留确认安全下限（ms，对齐 ADR-0140）。
pub const MIN_DRAG_GUARD_DESTRUCTIVE_HOLD_MS: u64 = 250;
/// 防误拖拽原点取消区半径安全下限（dp，对齐 ADR-0140）。
pub const MIN_DRAG_GUARD_ORIGIN_CANCEL_RADIUS_DP: f64 = 8.0;

/// 防误拖拽灵敏度预设档位（B4 InputAndSearch，与 `enabled` 开关正交）。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DragGuardPresetSetting {
    /// 敏捷防护档位（`min_intent_ms = 140` / `mutating_dwell_ms = 80` / `mutating_chain_dwell_ms = 50`）。
    Relaxed,
    /// 默认平衡档位（`min_intent_ms = 280` / `mutating_dwell_ms = 220` / `mutating_chain_dwell_ms = 140`）。
    #[default]
    Standard,
    /// 严格防护档位（`min_intent_ms = 360` / `mutating_dwell_ms = 300` / `mutating_chain_dwell_ms = 180`）。
    Strict,
}

impl DragGuardPresetSetting {
    /// 全部三档预设（严格按 `Relaxed < Standard < Strict` 递增）。
    pub const ALL: [Self; 3] = [Self::Relaxed, Self::Standard, Self::Strict];

    /// 返回预设稳定字符串标识。
    #[must_use]
    pub const fn id(self) -> &'static str {
        match self {
            Self::Relaxed => "relaxed",
            Self::Standard => "standard",
            Self::Strict => "strict",
        }
    }

    /// 按字符串标识解析预设档位。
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

/// 纯内存可序列化防误拖拽设置（B4 InputAndSearch，对齐 ADR-0140 / #2446）。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(from = "DragGuardSettingsRaw")]
pub struct DragGuardSettings {
    /// 是否启用防误拖拽时间与位移门控（默认 `true`）。
    ///
    /// 关闭时仍保留 `DropCommitGrant`、自落拦截、目标拒绝与显式取消语义；
    /// 原有预设与微调参数无损保留，重新开启即刻恢复。
    pub enabled: bool,
    /// 当前灵敏度预设档位（默认 `Standard`）。
    pub preset: DragGuardPresetSetting,
    /// 起拖位移阈值（dp，安全下限 `>= 5.0`）。
    pub drag_start_dp: f64,
    /// 意图武装最小持续时长（ms，安全下限 `>= 120`）。
    pub min_intent_ms: u64,
    /// `Mutating` 变更落点首次停留确认时长（ms，安全下限 `>= 40`）。
    pub mutating_dwell_ms: u64,
    /// `Mutating` 变更落点连拖窗口内停留确认时长（ms，安全下限 `>= 40` 且 `<= mutating_dwell_ms`）。
    pub mutating_chain_dwell_ms: u64,
    /// `Destructive` 高危落点首次停留确认时长（ms，安全下限 `>= 250`）。
    pub destructive_hold_ms: u64,
    /// 原点取消区半径（dp，安全下限 `>= 8.0`）。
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
    /// 按预设档位创建已满足全部安全下限的默认防误拖拽设置（默认 `enabled = true`）。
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

    /// 切换开关并无损保留既有预设与高级微调参数。
    #[must_use]
    pub fn with_enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    /// 应用指定预设档位的高级参数默认值，同时保留当前 `enabled` 状态。
    pub fn apply_preset(&mut self, preset: DragGuardPresetSetting) {
        let enabled = self.enabled;
        *self = Self::from_preset(preset);
        self.enabled = enabled;
    }

    /// 强制执行全部安全下限钳制，杜绝构造出零延迟或非有限值非法配置。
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

/// B4：输入与搜索设置段。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct InputAndSearchSection {
    /// 鼠标滚轮滚动倍率（`0.25..=5.0`）。
    pub wheel_scroll_multiplier: f32,
    /// 旧版鼠标拖拽防抖阈值（px，`1..=32`；已由 `drag_guard.drag_start_dp` 单源接管，
    /// 仅保留用于持久化单向迁移与兼容窗口，UI 引用由 `[3/3]` 统一清理）。
    pub mouse_drag_threshold_px: u32,
    /// 结构化防误拖拽设置（默认开启、`Standard` 档位）。
    pub drag_guard: DragGuardSettings,
    /// 单击误触冷却（毫秒，`0..=1000`）。
    pub single_click_cooldown_ms: u32,
    /// 默认右键菜单模式。
    pub default_context_menu_mode: ContextMenuMode,
    /// 输入联想下拉是否展示快捷键提示页脚。
    pub show_dropdown_shortcut_footer: bool,
    /// 搜索启用全拼匹配。
    pub search_quanpin_enabled: bool,
    /// 搜索启用双拼匹配。
    pub search_shuangpin_enabled: bool,
    /// 双拼方案选择。
    pub search_shuangpin_scheme: ShuangpinScheme,
    /// 搜索启用拼音首字母匹配。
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

/// 数据根目录模式（B7 Storage）。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DataRootMode {
    /// 标准系统用户数据目录。
    #[default]
    Standard,
    /// 便携模式（紧邻可执行文件目录）。
    Portable,
    /// 自定义数据根目录。
    Custom,
}

/// B7：存储与缓存设置段。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct StorageSection {
    /// 通用缓存目录（空字符串表示默认缓存目录）。
    pub cache_dir: String,
    /// 最大缓存容量上限（MiB，`64..=1048576`）。
    pub max_cache_mb: u32,
    /// 自动清理缺失资源的孤儿缓存。
    pub auto_clean_missing_assets: bool,
    /// 数据根目录模式（切换需软重启）。
    pub data_root_mode: DataRootMode,
    /// 自定义数据根目录路径（`data_root_mode == Custom` 时生效，需软重启）。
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

/// B1（条件内置）：快捷键设置段。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ShortcutsSection {
    /// 当前启用的快捷键预设方案名称。
    pub active_preset: String,
    /// 用户自定义快捷键覆写（`action_id -> 多个键位组合字符串`）。
    pub custom_bindings: BTreeMap<String, Vec<String>>,
    /// 因冲突覆盖或单条解绑而被持久屏蔽的默认键位（`action_id -> 键位组合字符串`，防重启复发，G1 BG-05）。
    pub suppressed_default_bindings: BTreeMap<String, Vec<String>>,
    /// 录制冲突键位时弹出覆盖确认。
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

/// 运行日志级别（B3 Diagnostics）。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LogLevel {
    /// 仅错误。
    Error,
    /// 警告及以上。
    Warn,
    /// 常规信息（默认）。
    #[default]
    Info,
    /// 调试详情。
    Debug,
    /// 追踪级详尽日志。
    Trace,
}

/// 性能门禁目标档位（B3 Diagnostics）。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PerformanceTargetTier {
    /// 节能优先。
    PowerSaver,
    /// 均衡模式（默认）。
    #[default]
    Balanced,
    /// 高刷新性能优先。
    Performance,
}

/// B3（条件内置）：诊断与性能设置段。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct DiagnosticsSection {
    /// 运行日志级别。
    pub log_level: LogLevel,
    /// 是否将日志落盘至文件。
    pub log_to_file: bool,
    /// 是否启用应用内 DevTools 控制台。
    pub devtools_console_enabled: bool,
    /// 是否允许匿名诊断遥测（默认关闭）。
    pub anonymous_telemetry: bool,
    /// 性能门禁目标档位。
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

/// MCP 传输模式（B5 Mcp）。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum McpTransportMode {
    /// 彻底关闭外部监听。
    Disabled,
    /// 仅允许 Stdio IPC 子进程桥接。
    StdioOnly,
    /// 本机回环 HTTP/SSE（默认安全模式）。
    #[default]
    LoopbackHttp,
    /// 跨设备局域网固定端口（强制高熵 Bearer Token 鉴权）。
    CrossDeviceHttp,
}

/// B5（条件内置）：MCP 服务与权限设置段。
///
/// 默认安全收口：`enabled = false`、`transport = LoopbackHttp`、
/// `read_only_enabled = true`、`write/ui_control/admin` 全部默认关闭。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct McpSection {
    /// MCP 服务总开关（默认关闭）。
    pub enabled: bool,
    /// 是否允许 Stdio IPC 通道。
    pub stdio_ipc_enabled: bool,
    /// 传输模式。
    pub transport: McpTransportMode,
    /// 绑定监听地址。
    pub bind_host: String,
    /// 监听端口（`0..=65535`，默认 `18420`）。
    pub port: u16,
    /// 回环模式是否同样强制要求 Bearer Token 鉴权。
    pub require_token_on_loopback: bool,
    /// MCP Bearer 认证令牌（敏感字段：导出时强制脱敏剥离）。
    pub bearer_token: String,
    /// 允许的 Host 白名单。
    pub allowed_hosts: Vec<String>,
    /// 允许的 Origin 白名单。
    pub allowed_origins: Vec<String>,
    /// 只读查询能力权限（默认开启）。
    pub read_only_enabled: bool,
    /// 写入能力权限（默认关闭）。
    pub write_enabled: bool,
    /// 高危 UI 操控权限（默认关闭，需二次确认）。
    pub ui_control_enabled: bool,
    /// 高危管理权限（默认关闭，需二次确认）。
    pub admin_enabled: bool,
    /// 业务自定义权限档位开关表。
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

/// B6（条件内置）：系统集成与权限隐私设置段。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SystemAndPermissionsSection {
    /// 开机自启。
    pub launch_at_login: bool,
    /// 自启时静默最小化到系统托盘。
    pub start_minimized_to_tray: bool,
    /// 隐私保护：在系统任务栏跳转列表隐藏最近项目。
    pub hide_recent_in_taskbar: bool,
    /// 隐私保护：崩溃或诊断报告自动脱敏本地路径。
    pub redact_paths_in_reports: bool,
    /// 通用应用能力权限授权表（`capability_id -> granted`）。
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

/// 强类型内置设置数据总集合（15 大内置模块）。
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BuiltinSettingsData {
    /// 外观与动效。
    pub appearance: AppearanceSection,
    /// 个性化背景。
    pub background: BackgroundSection,
    /// 显示与字体。
    pub display: DisplaySection,
    /// 语言与日期时间格式。
    pub language: LanguageSection,
    /// B2：工作区与标签页。
    pub workspace: WorkspaceSection,
    /// B4：输入与检索。
    pub input_and_search: InputAndSearchSection,
    /// B1：快捷键。
    pub shortcuts: ShortcutsSection,
    /// 网络与代理镜像。
    pub network: NetworkSection,
    /// 提示与行为。
    pub prompts_and_behavior: PromptsAndBehaviorSection,
    /// B7：存储与缓存。
    pub storage: StorageSection,
    /// B3：诊断与性能。
    pub diagnostics: DiagnosticsSection,
    /// B5：MCP 服务与权限。
    pub mcp: McpSection,
    /// B6：系统集成与权限隐私。
    pub system_and_permissions: SystemAndPermissionsSection,
    /// 安装产物管理。
    pub installation: InstallationSection,
    /// 应用更新。
    pub updates: UpdatesSection,
}

impl BuiltinSettingsData {
    /// 按内置模块标识重置单个模块为出厂默认值。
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
