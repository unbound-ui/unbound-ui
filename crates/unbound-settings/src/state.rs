//! 模块化设置系统纯数据状态模型（零磁盘 I/O）。
//!
//! 承载外观、背景、显示与字体、语言、动效、网络与更新七大内置模块的完整可序列化状态树，
//! 供宿主应用按需序列化至偏好存储并在运行时同步驱动 [`unbound_theme::ThemeState`] 与窗口外观。

use serde::{Deserialize, Serialize};
use unbound_app::DevToolsPolicy;
use unbound_app::prompt_decisions::PromptDecisionStore;
use unbound_input::FocusVisualPolicy;
use unbound_math::color::Color;
use unbound_platform::{FramePacingConfig, FrameRateCap, InteractiveFrameRateCap, MIN_FPS_LIMIT};
use unbound_theme::{
    AccentBrand, BackgroundSettings, CornerSettings, DEFAULT_OUTLINE_OUTSET_GAP,
    DEFAULT_OUTLINE_PRIMARY_WIDTH, DateTimeFormatSettings, FontSettings, LoadingFeedbackSettings,
    MAX_APP_ZOOM, MIN_APP_ZOOM, MotionSettings, OutlineMetrics, OutlineSettings, SurfaceStyle,
    TabSizingSettings, ThemeKind, ThemePreference,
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
use super::module::BuiltinSettingsModule;

/// 最近自定义强调色列表的最大保留条数。
pub const MAX_RECENT_ACCENT_COLORS: usize = 6;

/// 默认界面语言 BCP-47 标签。
pub const DEFAULT_LOCALE_TAG: &str = unbound_app::i18n::AUTO_LOCALE_TAG;

/// 当系统未上报强调色时的默认回退强调色（Windows 11 标准蓝 `#0078D4`）。
pub const DEFAULT_FALLBACK_ACCENT_RGB: u32 = 0x00_78D4;

/// 网络请求超时下限（秒）。
pub const MIN_NETWORK_TIMEOUT_SECS: u16 = 5;

/// 网络请求超时上限（秒）。
pub const MAX_NETWORK_TIMEOUT_SECS: u16 = 300;

/// 网络请求默认超时时间（秒）。
pub const DEFAULT_NETWORK_TIMEOUT_SECS: u16 = 30;

/// 24 位 RGB 色值掩码。
const RGB24_MASK: u32 = 0x00FF_FFFF;

/// 为 `unbound_theme::AccentBrand` 提供稳定的字符串序列化适配器，
/// 与 `#[derive(Serialize, Deserialize)]` 的外部变体名完全一致。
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

/// 强调色来源模式。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum AccentMode {
    /// 跟随操作系统强调色（默认）。
    #[default]
    System,
    /// 使用 10 套 OKLCH 品牌强调色预设之一。
    Brand(#[serde(with = "accent_brand_serde")] AccentBrand),
    /// 使用任意 `0xRRGGBB` 十六进制颜色（覆盖 Win11 48 色与自定义拾色器）。
    Custom(u32),
}

pub use unbound_theme::BackdropPreferenceKind;

pub use unbound_app::{DEFAULT_BACKDROP_STRENGTH, sanitize_backdrop_strength};

/// Serde 默认值辅助函数：旧版 JSON 缺失 `backdrop_strength` 字段时回退 `1.0`。
const fn default_backdrop_strength() -> f32 {
    DEFAULT_BACKDROP_STRENGTH
}

/// 结合只读系统透明策略将 [`BackdropPreferenceKind`] 解析为平台窗口后景材质。
#[must_use]
pub const fn backdrop_preference_to_window_backdrop(
    kind: BackdropPreferenceKind,
    system_transparency_enabled: bool,
) -> unbound_platform::WindowBackdropMaterial {
    if !system_transparency_enabled {
        return unbound_platform::WindowBackdropMaterial::None;
    }
    match kind {
        BackdropPreferenceKind::Mica => unbound_platform::WindowBackdropMaterial::Mica,
        BackdropPreferenceKind::Tabbed => unbound_platform::WindowBackdropMaterial::Tabbed,
        BackdropPreferenceKind::Acrylic => unbound_platform::WindowBackdropMaterial::Acrylic,
        BackdropPreferenceKind::None => unbound_platform::WindowBackdropMaterial::None,
    }
}

/// 外框与焦点外观配置（选中外框主宽度、外扩贴合间距与焦点环显示策略，ADR-0124）。
#[derive(Copy, Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct OutlineFocusSettings {
    /// 选中外框与焦点外框主宽度（逻辑像素，钳制至 `1.0..=4.0`，默认 `2.0`）。
    pub primary_width: f32,
    /// 外框相对内层控件边界的外扩贴合间距（逻辑像素，钳制至 `0.0..=4.0`，默认 `0.0`）。
    pub outset_gap: f32,
    /// 焦点环视觉显示策略（`Auto` 仅键盘触发 / `Always` 始终显示，默认 `Auto`）。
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
    /// 返回钳制到 `1.0..=4.0px` 的主外框宽度（非有限值回退默认 `2.0px`）。
    #[must_use]
    pub fn clamped_primary_width(self) -> f32 {
        OutlineSettings {
            primary_width: self.primary_width,
            outset_gap: self.outset_gap,
        }
        .clamped_primary_width()
    }

    /// 返回钳制到 `0.0..=4.0px` 的外扩贴合间距（非有限值回退默认 `0.0px`）。
    #[must_use]
    pub fn clamped_outset_gap(self) -> f32 {
        OutlineSettings {
            primary_width: self.primary_width,
            outset_gap: self.outset_gap,
        }
        .clamped_outset_gap()
    }

    /// 返回规范化后的焦点环视觉显示策略（仅保留 `Auto` / `Always`）。
    #[must_use]
    pub const fn effective_focus_visual_policy(self) -> FocusVisualPolicy {
        match self.focus_visual_policy {
            FocusVisualPolicy::Auto | FocusVisualPolicy::Never => FocusVisualPolicy::Auto,
            FocusVisualPolicy::Always => FocusVisualPolicy::Always,
        }
    }

    /// 转换为经过钳制的主题外框几何配置。
    #[must_use]
    pub fn to_theme_outline(self) -> OutlineSettings {
        OutlineSettings {
            primary_width: self.clamped_primary_width(),
            outset_gap: self.clamped_outset_gap(),
        }
    }

    /// 推导当前配置对应的标准化只读外框与焦点度量。
    #[must_use]
    pub fn metrics(self) -> OutlineMetrics {
        self.to_theme_outline().metrics()
    }
}

/// 外观与主题设置（兼容旧版 JSON 中已移除的 `transparency_enabled` 字段，反序列化时自动忽略）。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppearanceSettings {
    /// 三态主题偏好（跟随系统 / 浅色 / 深色 / 高对比度）。
    pub theme: ThemePreference,
    /// 应用内部容器表面材质风格（毛玻璃 / 纯色 / 半透明薄纱 / 极简扁平，默认 `Acrylic`，ADR-0085）。
    #[serde(default)]
    pub surface_style: SurfaceStyle,
    /// 全局圆角系统偏好（曲率预设、圆角尺度与自定义超椭圆指数）。
    #[serde(default)]
    pub corner: CornerSettings,
    /// 全局外框与焦点外观配置（主宽度、外扩贴合间距与焦点环显示策略，ADR-0124）。
    #[serde(default)]
    pub outline_focus: OutlineFocusSettings,
    /// 强调色来源模式（默认跟随系统）。
    pub accent_mode: AccentMode,
    /// 最近使用的自定义强调色列表（最新在前，最多保留 6 个 `0xRRGGBB` 色值）。
    pub recent_accent_colors: Vec<u32>,
    /// 窗口后景材质偏好（默认 `Mica`）。
    pub backdrop: BackdropPreferenceKind,
    /// 窗口后景材质效果强度（连续范围 `0.0..=1.0`，默认 `1.0` 表示 `100%` 标准强度）。
    #[serde(default = "default_backdrop_strength")]
    pub backdrop_strength: f32,
    /// 是否在标题栏与窗口边框上着色强调色（默认 `false`）。
    pub show_accent_on_title_bar: bool,
    /// 工作区标签宽度模式与尺寸约束配置（默认自适应模式）。
    #[serde(default)]
    pub tab_sizing: TabSizingSettings,
}

impl Default for AppearanceSettings {
    fn default() -> Self {
        Self {
            theme: ThemePreference::System,
            surface_style: SurfaceStyle::Acrylic,
            corner: CornerSettings::default(),
            outline_focus: OutlineFocusSettings::default(),
            accent_mode: AccentMode::System,
            recent_accent_colors: Vec::new(),
            backdrop: BackdropPreferenceKind::Mica,
            backdrop_strength: DEFAULT_BACKDROP_STRENGTH,
            show_accent_on_title_bar: false,
            tab_sizing: TabSizingSettings::default(),
        }
    }
}

impl AppearanceSettings {
    /// 就地规范化外观设置中的受控数值字段（包含后景强度与标签宽度约束）。
    pub fn sanitize(&mut self) {
        self.backdrop_strength = sanitize_backdrop_strength(self.backdrop_strength);
        self.tab_sizing.sanitize();
    }

    /// 返回规范化后的后景效果强度（非有限值回退 `1.0`，其余钳制到 `0.0..=1.0`）。
    #[must_use]
    pub fn effective_backdrop_strength(&self) -> f32 {
        sanitize_backdrop_strength(self.backdrop_strength)
    }

    /// 将自定义 RGB 色值前置加入最近使用列表，自动规范化为 24 位 RGB、去重并裁剪至最多 6 个。
    pub fn push_recent_accent(&mut self, rgb: u32) {
        let normalized = rgb & RGB24_MASK;
        self.recent_accent_colors
            .retain(|&existing| existing != normalized);
        self.recent_accent_colors.insert(0, normalized);
        self.recent_accent_colors.truncate(MAX_RECENT_ACCENT_COLORS);
    }
}

/// 后台失焦降帧允许的最小显式 FPS 数值（与 `FramePacer::effective_cap_hz` 允许低至 `1 FPS` 一致，合法承载 `5 FPS` 预设）。
pub const MIN_UNFOCUSED_IDLE_FPS: u32 = 1;
/// 帧率上限设置允许的最大显式 FPS 数值（与显示器探测上限 `1000 Hz` 对齐）。
pub const MAX_FRAME_PACING_FPS_CAP: u32 = 1000;
/// 主动交互短尾衰减允许的最大毫秒数。
pub const MAX_INTERACTIVE_TAIL_MS: u64 = 5_000;
/// 失焦空闲降帧宽限期允许的最大毫秒数。
pub const MAX_IDLE_GRACE_MS: u64 = 60_000;

/// 规范化并钳制帧率调度配置中的各项数值边界，避免非法 0 值或极端配置污染节拍器。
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
    use serde::{Deserialize, Deserializer, Serialize, Serializer};
    use unbound_gpu::PresentSyncMode;
    use unbound_platform::{
        DEFAULT_INTERACTIVE_FPS_CAP, DEFAULT_INTERACTIVE_TAIL_MS, FramePacingConfig, FrameRateCap,
        InteractiveFrameRateCap,
    };

    use super::sanitize_frame_pacing_config;

    #[derive(Clone, Debug, Default, Serialize, Deserialize)]
    #[serde(tag = "kind", content = "fps", rename_all = "snake_case")]
    enum FrameRateCapRepr {
        #[default]
        MatchDisplay,
        Fixed(u32),
        Unlimited,
    }

    #[derive(Clone, Debug, Serialize, Deserialize)]
    #[serde(tag = "kind", content = "fps", rename_all = "snake_case")]
    enum InteractiveFrameRateCapRepr {
        MatchDisplay,
        FollowInputWithCap(u32),
        Unlimited,
    }

    impl Default for InteractiveFrameRateCapRepr {
        fn default() -> Self {
            Self::FollowInputWithCap(DEFAULT_INTERACTIVE_FPS_CAP)
        }
    }

    #[derive(Copy, Clone, Debug, Default, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    enum PresentSyncModeRepr {
        #[default]
        Auto,
        StrictVSync,
        LowLatencyTearing,
    }

    #[derive(Clone, Debug, Serialize, Deserialize)]
    #[serde(default)]
    struct FramePacingConfigRepr {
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
                interactive_cap: InteractiveFrameRateCapRepr::FollowInputWithCap(
                    DEFAULT_INTERACTIVE_FPS_CAP,
                ),
                interactive_tail_ms: DEFAULT_INTERACTIVE_TAIL_MS,
                present_sync_mode: PresentSyncModeRepr::Auto,
                unfocused_idle_fps: None,
                idle_grace_ms: 500,
                suspend_when_occluded: true,
                suspend_when_minimized: true,
            }
        }
    }

    pub fn serialize<S>(config: &FramePacingConfig, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        let sanitized = sanitize_frame_pacing_config(*config);
        let repr = FramePacingConfigRepr {
            base_cap: match sanitized.base_cap {
                FrameRateCap::MatchDisplay => FrameRateCapRepr::MatchDisplay,
                FrameRateCap::Fixed(fps) => FrameRateCapRepr::Fixed(fps),
                FrameRateCap::Unlimited => FrameRateCapRepr::Unlimited,
            },
            low_latency_interaction: sanitized.low_latency_interaction,
            interactive_cap: match sanitized.interactive_cap {
                InteractiveFrameRateCap::MatchDisplay => InteractiveFrameRateCapRepr::MatchDisplay,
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
        };
        repr.serialize(serializer)
    }

    pub fn deserialize<'de, D>(deserializer: D) -> Result<FramePacingConfig, D::Error>
    where
        D: Deserializer<'de>,
    {
        let repr = FramePacingConfigRepr::deserialize(deserializer)?;
        let raw = FramePacingConfig {
            base_cap: match repr.base_cap {
                FrameRateCapRepr::MatchDisplay => FrameRateCap::MatchDisplay,
                FrameRateCapRepr::Fixed(fps) => FrameRateCap::Fixed(fps),
                FrameRateCapRepr::Unlimited => FrameRateCap::Unlimited,
            },
            low_latency_interaction: repr.low_latency_interaction,
            interactive_cap: match repr.interactive_cap {
                InteractiveFrameRateCapRepr::MatchDisplay => InteractiveFrameRateCap::MatchDisplay,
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
        Ok(sanitize_frame_pacing_config(raw))
    }
}

/// 显示缩放、字体与帧率调度设置。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DisplaySettings {
    /// 应用 UI 缩放比例（默认 `1.0`，有效范围 `MIN_APP_ZOOM..=MAX_APP_ZOOM` 即 `0.5..=3.0`）。
    pub ui_scale: f32,
    /// 界面与等宽字体族及字号缩放设置。
    pub font: FontSettings,
    /// 动态帧率节拍与低延迟主动交互调度配置（ADR-0136）。
    #[serde(default, with = "frame_pacing_serde")]
    pub frame_pacing: FramePacingConfig,
}

impl Default for DisplaySettings {
    fn default() -> Self {
        Self {
            ui_scale: 1.0,
            font: FontSettings::default(),
            frame_pacing: FramePacingConfig::default(),
        }
    }
}

impl DisplaySettings {
    /// 返回夹紧到 `MIN_APP_ZOOM..=MAX_APP_ZOOM`（`0.5..=3.0`）的 UI 缩放比例；
    /// 非有限值（`NaN` / `±inf`）回退至 `1.0`。
    #[must_use]
    pub fn clamped_ui_scale(&self) -> f32 {
        if self.ui_scale.is_finite() {
            self.ui_scale.clamp(MIN_APP_ZOOM, MAX_APP_ZOOM)
        } else {
            1.0
        }
    }

    /// 返回经过合法边界清洗后的帧率调度配置。
    #[must_use]
    pub fn sanitized_frame_pacing(&self) -> FramePacingConfig {
        sanitize_frame_pacing_config(self.frame_pacing)
    }
}

/// 界面语言与区域设置（采用开放 BCP-47 标签字符串，支持下游任意多语种扩展）。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct LanguageSettings {
    /// 当前选中的语言标签（默认 `"auto"` 跟随系统，或标准 BCP-47 标签如 `"en-US"`、`"zh-CN"`）。
    pub locale_tag: String,
    /// 日期与时间显示格式配置（四维正交纯数据模型；历史配置缺失该字段时无损回退默认跟随系统）。
    #[serde(default)]
    pub date_time: DateTimeFormatSettings,
}

impl Default for LanguageSettings {
    fn default() -> Self {
        Self {
            locale_tag: DEFAULT_LOCALE_TAG.to_owned(),
            date_time: DateTimeFormatSettings::default(),
        }
    }
}

// ── 网络设置纯内存状态（Layer 1 零 I/O） ──

/// 网络档案来源模式。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum NetworkProfileMode {
    /// 继承跨应用共享网络档案（默认）。
    #[default]
    Shared,
    /// 仅针对当前应用启用独立覆盖配置。
    AppOverride,
}

/// 出站代理模式。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ProxyMode {
    /// 自动探测系统代理设置（默认）。
    #[default]
    Auto,
    /// 手动指定代理服务器协议、地址与端口。
    Manual,
    /// 直连网络，不使用代理。
    Direct,
}

/// 手动代理协议类型。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ProxyProtocol {
    /// HTTP 代理（默认）。
    #[default]
    Http,
    /// HTTPS 代理。
    Https,
    /// SOCKS5 代理（远端 DNS 解析）。
    Socks5,
}

/// `PathTemplate` 模式支持的全部标准 URL 占位符名称（不含花括号）。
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

/// URL 镜像重写模式。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum MirrorRewriteMode {
    /// 前缀包裹模式（例如 `<target>/<original_url>`）。
    #[default]
    PrefixWrap,
    /// 域名替换模式（将原始主机名替换为 `<target>`，完整保留 `path` 与 `query`）。
    HostReplace,
    /// 自定义路径模板模式（支持 `{url}` / `{url_no_scheme}` / `{scheme}` / `{host}` / `{path}` / `{path_trim}` / `{query}` / `{path_and_query}`）。
    PathTemplate,
}

impl MirrorRewriteMode {
    /// 返回稳定的模式标识字符串。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::PrefixWrap => "prefix_wrap",
            Self::HostReplace => "host_replace",
            Self::PathTemplate => "path_template",
        }
    }
}

/// 镜像规则校验失败对应的字段归属（供设置界面精准高亮对应输入行）。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MirrorRuleValidationField {
    /// 规则名称。
    Name,
    /// 匹配源域名/前缀列表。
    MatchPatterns,
    /// 目标地址或路径模板。
    Target,
    /// 重写模式。
    Mode,
}

/// 镜像规则校验失败的结构化错误码。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MirrorRuleValidationCode {
    /// 目标地址或模板为空。
    EmptyTarget,
    /// 未配置任何有效匹配域名或 URL 前缀。
    EmptyMatchPatterns,
    /// 目标地址不是合法 URL。
    InvalidTargetUrl,
    /// 目标地址协议不受支持（仅允许 `http` / `https`，内置规则仅允许 `https`）。
    UnsupportedScheme,
    /// 目标 URL 缺少有效主机名。
    MissingHost,
    /// 路径模板中存在未闭合或孤立的 `{` / `}` 花括号。
    UnbalancedTemplateBraces,
    /// 路径模板中存在空占位符 `{}`。
    EmptyTemplatePlaceholder,
    /// 路径模板中包含未定义的占位符变量。
    UnknownTemplatePlaceholder,
    /// `PathTemplate` 模式模板未包含任何标准占位符。
    MissingTemplatePlaceholder,
    /// 路径模板展开后无法组成合法的 `http(s)` URL。
    InvalidExpandedTemplateUrl,
    /// 预览输入的示例 URL 非法。
    InvalidSampleUrl,
}

/// 面向设置界面的结构化镜像规则校验错误。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MirrorRuleValidationError {
    /// 出错字段。
    pub field: MirrorRuleValidationField,
    /// 稳定错误码。
    pub code: MirrorRuleValidationCode,
    /// 面向用户的诊断文案。
    pub message: String,
    /// 可选补充明细（例如未知占位符名或非法协议名）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

impl MirrorRuleValidationError {
    /// 构造无补充明细的校验错误。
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

    /// 构造附带补充明细的校验错误。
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
}

impl std::fmt::Display for MirrorRuleValidationError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for MirrorRuleValidationError {}

/// 多源镜像预设分类（供设置界面分组展示与筛选）。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MirrorPresetCategory {
    /// GitHub Releases 与多线路加速镜像。
    GitHubReleases,
    /// GitHub Raw 静态文件镜像。
    GitHubRaw,
    /// HuggingFace 模型与数据集镜像。
    HuggingFace,
    /// PyPI Python 包源镜像。
    PyPi,
    /// Crates.io Rust 包源镜像。
    CratesIo,
    /// 自定义规则骨架。
    Custom,
}

/// 可供设置界面一键添加的多源/多版本镜像预设定义。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MirrorSourcePreset {
    /// 预设稳定唯一标识符。
    pub preset_id: &'static str,
    /// 所属源分类。
    pub category: MirrorPresetCategory,
    /// 面向 UI 菜单的预设名称。
    pub label: &'static str,
    /// 预设适用场景与模式说明。
    pub description: &'static str,
    /// 推荐用于实时重写预览的示例原始 URL。
    pub sample_origin_url: &'static str,
    /// 是否为需要用户自填目标地址的空白骨架。
    pub is_skeleton: bool,
    /// 预设对应的规则模板。
    pub rule: MirrorRuleView,
}

impl MirrorSourcePreset {
    /// 基于现有规则 ID 集合实例化一条不冲突的新规则，并设置指定优先级。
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

/// 拆分并校验 `http://` 或 `https://` URL（零外部依赖纯内存解析）。
fn split_http_url(raw: &str) -> Option<(&str, &str, &str, &str)> {
    let trimmed = raw.trim();
    let (scheme, rest) = if let Some(r) = trimmed.strip_prefix("https://") {
        ("https", r)
    } else {
        let r = trimmed.strip_prefix("http://")?;
        ("http", r)
    };
    if trimmed.chars().any(char::is_whitespace) {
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

/// 解析并展开 `PathTemplate` 模板为目标 URL 字符串。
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

    // 剥离空查询尾部的孤立 `?`（例如 `https://rsproxy.cn{path}?{query}` 在无 query 时）。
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

/// 校验指定重写模式下的目标地址或路径模板合法性。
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

/// 单条镜像规则的手动测速状态（纯内存视图态，不落盘）。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum MirrorProbeStatus {
    /// 尚未测速。
    #[default]
    Idle,
    /// 测速进行中。
    Probing,
    /// 探测可达并记录往返延迟（毫秒）。
    Reachable {
        /// 往返延迟（毫秒）。
        latency_ms: u32,
    },
    /// 探测失败。
    Failed {
        /// 脱敏失败摘要。
        reason: String,
    },
}

impl MirrorProbeStatus {
    /// 返回用于排序的延迟键（可达按毫秒升序，其余排在末尾）。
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

/// 单条 URL 镜像重写规则的纯内存视图状态（严守零硬编码镜像目标）。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct MirrorRuleView {
    /// 规则稳定唯一标识。
    pub id: String,
    /// 用户可读规则名称。
    pub name: String,
    /// 是否启用该规则。
    pub enabled: bool,
    /// 匹配的源站主机名列表（例如 `github.com`）。
    pub source_hosts: Vec<String>,
    /// 重写模式（前缀包裹或域名替换）。
    pub mode: MirrorRewriteMode,
    /// 用户自填的镜像目标前缀或目标主机（默认留空，严禁硬编码第三方镜像域名）。
    pub target: String,
    /// 优先级数值（越小越优先）。
    pub priority: u32,
    /// 命中该镜像时是否绕过全局代理（默认 `true`）。
    pub bypass_proxy: bool,
    /// 镜像失败或校验不通过时是否自动回退下一规则或原站（默认 `true`）。
    pub fallback_to_origin: bool,
    /// 是否属于系统内置公开 HTTPS 镜像预设。
    pub builtin: bool,
    /// 最近一次手动探针测速结果（不序列化）。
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
    /// 构造空白目标地址的常见源骨架规则（目标留空，由用户自行填写）。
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

    /// 返回适用于当前规则源站主机的默认示例原始 URL。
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
            || host == "objects.githubusercontent.com"
            || host == "release-assets.githubusercontent.com"
        {
            "https://github.com/unbound-ui/unbound-ui/releases/download/v1.0.0/app.zip".to_owned()
        } else {
            format!("https://{host}/releases/v1.0.0/app.zip")
        }
    }

    /// 严格校验当前规则配置（匹配模式、目标地址/模板语法与协议安全约束）。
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

    /// 保存前校验：允许已禁用且目标留空的草稿骨架，对所有已启用或已填写目标的规则执行严格校验。
    pub fn validate_for_save(&self) -> Result<(), MirrorRuleValidationError> {
        if !self.enabled && self.target.trim().is_empty() {
            return Ok(());
        }
        self.validate()
    }

    /// 对示例 URL 执行纯内存改写预览（不触发任何网络请求），失败时返回结构化校验错误。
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

    /// 对示例 URL 执行纯内存改写预览（不触发任何网络请求）。
    #[must_use]
    pub fn preview_rewrite(&self, sample_url: &str) -> Option<String> {
        self.preview_rewrite_checked(sample_url).ok()
    }

    /// 返回面向设置界面的多源/多版本预设库（涵盖 GitHub 多线路、Raw/Release、HuggingFace、PyPI、Crates.io 与自定义骨架）。
    #[must_use]
    pub fn multi_source_presets() -> Vec<MirrorSourcePreset> {
        let github_hosts = vec![
            "github.com".to_owned(),
            "objects.githubusercontent.com".to_owned(),
            "release-assets.githubusercontent.com".to_owned(),
            "raw.githubusercontent.com".to_owned(),
        ];
        let release_hosts = vec![
            "github.com".to_owned(),
            "objects.githubusercontent.com".to_owned(),
            "release-assets.githubusercontent.com".to_owned(),
        ];
        let github_sample =
            "https://github.com/unbound-ui/unbound-ui/releases/download/v1.0.0/app.zip";
        vec![
            MirrorSourcePreset {
                preset_id: "preset-github-hk",
                category: MirrorPresetCategory::GitHubReleases,
                label: "GitHub Releases · HK Direct (gh-proxy.org)",
                description: "Hong Kong direct route for GitHub Releases and Raw via PrefixWrap.",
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
                label: "GitHub Releases · EdgeOne (gh-proxy.org)",
                description: "EdgeOne CDN route for GitHub Releases and Archives via PrefixWrap.",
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
                label: "GitHub Releases · Fastly CDN (gh-proxy.org)",
                description: "Fastly global CDN route for GitHub Releases and Raw via PrefixWrap.",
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
                label: "GitHub Releases · ghfast.top",
                description: "Independent third-party GitHub mirror via PrefixWrap.",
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
                label: "GitHub Releases · Cloudflare (gh-proxy.org)",
                description: "Cloudflare fallback route for GitHub Releases and Raw via PrefixWrap.",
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
                label: "GitHub Raw · Path Template (gh-proxy.org)",
                description: "PathTemplate mirror for raw.githubusercontent.com using {url} placeholder.",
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
                label: "HuggingFace · hf-mirror.com",
                description: "HostReplace mirror for HuggingFace Hub models and datasets.",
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
                label: "PyPI · Tsinghua TUNA",
                description: "HostReplace mirror for PyPI package index via Tsinghua TUNA.",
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
                label: "Crates.io · rsproxy.cn",
                description: "PathTemplate mirror for crates.io crate downloads via rsproxy.cn.",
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
                label: "Custom PrefixWrap Rule",
                description: "Blank PrefixWrap skeleton; fill in your mirror prefix before enabling.",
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
                label: "Custom HostReplace Rule",
                description: "Blank HostReplace skeleton; fill in your mirror host before enabling.",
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
                label: "Custom PathTemplate Rule",
                description: "Blank PathTemplate skeleton supporting {url}, {scheme}, {host}, {path}, {query}, and {url_no_scheme}.",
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

/// 代理配置纯内存视图状态。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ProxySettingsView {
    /// 代理工作模式（自动 / 手动 / 直连）。
    pub mode: ProxyMode,
    /// 手动代理协议类型。
    pub protocol: ProxyProtocol,
    /// 手动代理主机名或 IP。
    pub host: String,
    /// 手动代理端口号。
    pub port: u16,
    /// 可选代理认证用户名。
    pub username: String,
    /// 是否已配置代理认证密码（不序列化明文密码）。
    pub password_set: bool,
    /// 代理认证密码临时编辑草稿（绝不序列化）。
    #[serde(skip)]
    pub password_draft: String,
    /// 自定义代理绕过列表（传输层始终无条件绕过回环地址）。
    pub bypass_list: Vec<String>,
    /// 出站请求超时秒数（有效范围 `5..=300`，默认 `30`）。
    pub timeout_secs: u16,
    /// 最近一次探测到的脱敏系统代理摘要（不序列化）。
    #[serde(skip)]
    pub detected_system_proxy: Option<String>,
}

impl Default for ProxySettingsView {
    fn default() -> Self {
        Self {
            mode: ProxyMode::Auto,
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
    /// 返回夹紧在 `5..=300` 秒范围内的超时时间。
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

/// 镜像路由策略模式（控制区域感知、直连原站与镜像优先策略）。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MirrorRoutingMode {
    /// 自动模式（默认）：按区域与代理状态智能决定直连原站或测速优选镜像。
    #[default]
    Auto,
    /// 仅直连原站（忽略所有镜像规则，直接请求原始地址）。
    DirectOnly,
    /// 镜像优先（始终优先通过已启用镜像节点，失败时按规则回退原站）。
    MirrorFirst,
}

/// 网络设置模块纯内存状态（Layer 1 零 I/O）。
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct NetworkSettingsState {
    /// 档案来源模式（共享档案 / 本应用独立覆盖）。
    pub profile_mode: NetworkProfileMode,
    /// 代理配置视图态。
    pub proxy: ProxySettingsView,
    /// 镜像路由策略模式（默认 `Auto` 区域与测速自动优选）。
    pub mirror_routing_mode: MirrorRoutingMode,
    /// URL 镜像重写规则列表（默认空列表，严守零硬编码域名）。
    pub mirror_rules: Vec<MirrorRuleView>,
    /// 当前表单草稿是否包含未保存修改（不序列化）。
    #[serde(skip)]
    pub is_dirty: bool,
    /// 最近一次连通性自检摘要（不序列化）。
    #[serde(skip)]
    pub connectivity_status: Option<String>,
    /// 是否正在执行全部镜像规则探针测速（不序列化）。
    #[serde(skip)]
    pub probing_all: bool,
}

impl NetworkSettingsState {
    /// 调整镜像规则顺序并重新编号连续优先级。
    pub fn reorder_mirror_rule(&mut self, from: usize, to: usize) {
        if from >= self.mirror_rules.len() || to >= self.mirror_rules.len() || from == to {
            return;
        }
        let item = self.mirror_rules.remove(from);
        self.mirror_rules.insert(to, item);
        self.renumber_mirror_priorities();
    }

    /// 按最近一次测速延迟升序排列镜像规则（可达在前，未测速与失败在后）。
    pub fn sort_mirrors_by_latency(&mut self) {
        self.mirror_rules
            .sort_by_key(|rule| rule.probe_status.sort_key());
        self.renumber_mirror_priorities();
    }

    /// 追加一条目标地址留空的常见源骨架规则（自动保证 ID 唯一）。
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

    /// 从多源镜像预设实例化一条新规则并追加至列表末尾，返回新规则索引。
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

    /// 校验全部规则用于保存前拦截，返回所有不合法规则的索引与结构化错误。
    #[must_use]
    pub fn validate_mirror_rules_for_save(&self) -> Vec<(usize, MirrorRuleValidationError)> {
        self.mirror_rules
            .iter()
            .enumerate()
            .filter_map(|(idx, rule)| rule.validate_for_save().err().map(|err| (idx, err)))
            .collect()
    }

    /// 是否存在保存前必须拦截的非法镜像规则。
    #[must_use]
    pub fn has_invalid_mirror_rules_for_save(&self) -> bool {
        self.mirror_rules
            .iter()
            .any(|rule| rule.validate_for_save().is_err())
    }

    /// 按当前列表顺序重新写入连续优先级（`10, 20, 30, ...`）。
    pub fn renumber_mirror_priorities(&mut self) {
        for (idx, rule) in self.mirror_rules.iter_mut().enumerate() {
            rule.priority = ((idx + 1) as u32) * 10;
        }
    }
}

// ── 更新设置纯内存状态（Layer 1 零 I/O） ──

/// 应用更新发布通道。
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum UpdateChannel {
    /// 稳定版通道（默认）。
    #[default]
    Stable,
    /// 测试版通道。
    Beta,
    /// 每日构建通道。
    Nightly,
    /// 宿主自定义发布通道。
    Custom(String),
}

impl UpdateChannel {
    /// 返回稳定通道标识字符串。
    #[must_use]
    pub fn as_str(&self) -> &str {
        match self {
            Self::Stable => "stable",
            Self::Beta => "beta",
            Self::Nightly => "nightly",
            Self::Custom(name) => name.as_str(),
        }
    }
}

/// 当前安装目录的更新权限形态。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum UpdateInstallCapability {
    /// 用户目录或便携目录，当前进程可直接写入更新。
    #[default]
    WritableUserOrPortable,
    /// 受保护系统目录（如 Windows `Program Files`），应用更新时需触发 UAC 管理员提权。
    RequiresElevationUac,
    /// 只读或由外部包管理器托管的目录，不允许原地自更新。
    ManagedReadOnly,
}

/// 增量更新下载与节省流量摘要。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdateDeltaSummary {
    /// 本次增量（或整包）需实际下载的字节数。
    pub download_bytes: u64,
    /// 完整安装包的总字节数。
    pub full_package_bytes: u64,
    /// 因哈希一致而被跳过下载的未变更组件数量。
    pub skipped_components: u32,
    /// 本次更新计划是否为增量差分更新。
    pub is_incremental: bool,
}

impl UpdateDeltaSummary {
    /// 计算相比整包下载节省的字节数。
    #[must_use]
    pub const fn saved_bytes(&self) -> u64 {
        self.full_package_bytes.saturating_sub(self.download_bytes)
    }

    /// 计算相比整包下载节省的百分比（`0..=100`）。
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

/// 结构化变更日志分组（按 `##` / `###` 标题组织）。
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReleaseNotesGroup {
    /// 分组标题（例如 `"New Features"`、`"Bug Fixes"`）。
    pub heading: String,
    /// 该分组下的纯文本条目列表。
    pub items: Vec<String>,
}

/// 手动下载与发布页链接集合（纯内存视图数据，零网络 I/O）。
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct UpdateDownloadLinks {
    /// 当前生效镜像重写直链（无启用镜像时为 `None`）。
    pub mirror_url: Option<String>,
    /// 原始发布源直链（例如 GitHub Release 资产直链）。
    pub direct_url: Option<String>,
    /// 发布页链接（例如 GitHub Release 页面）。
    pub release_page_url: Option<String>,
}

impl UpdateDownloadLinks {
    /// 是否包含至少一条非空下载或发布页链接。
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

/// 已暂存更新包的校验等级。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum UpdateVerificationLevel {
    /// 已通过远端签名或完整 SHA-256 哈希校验（默认）。
    #[default]
    Verified,
    /// 本地手动导入且未提供远端或手动参考哈希（仅通过归档结构安全检查）。
    LocalUnverified,
}

/// 更新流程状态机阶段（纯内存视图投影）。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum UpdatePhaseState {
    /// 初始空闲态。
    #[default]
    Idle,
    /// 正在检查更新。
    Checking,
    /// 已是最新版本。
    UpToDate,
    /// 发现可用新版本。
    Available {
        /// 目标版本号。
        target_version: String,
        /// 可选发布日期展示文案。
        published_date: Option<String>,
        /// 增量下载与节省字节摘要。
        delta: UpdateDeltaSummary,
        /// 结构化变更日志分组（渲染前仍会经二次净化器防呆过滤）。
        release_notes: Vec<ReleaseNotesGroup>,
        /// 可选原始 Markdown 变更日志文本（当 `release_notes` 为空时由净化器解析）。
        raw_release_notes: Option<String>,
    },
    /// 正在下载更新包或差分补丁。
    Downloading {
        /// 目标版本号。
        target_version: String,
        /// 已下载字节数。
        downloaded_bytes: u64,
        /// 预计总字节数（`None` 表示未知总长）。
        total_bytes: Option<u64>,
        /// 当前实时传输速率（字节/秒）。
        bytes_per_sec: u64,
        /// 真实进度百分比（`0..=100`，`None` 表示未知总长）。
        progress_percent: Option<u8>,
        /// 当前阶段细分文案。
        stage_detail: String,
        /// 当前命中的镜像规则名称（直连原站时为 `None`）。
        active_mirror_name: Option<String>,
    },
    /// 已暂停下载更新包（保留磁盘断点与下载上下文，支持恢复继续）。
    Paused {
        /// 目标版本号。
        target_version: String,
        /// 已下载字节数。
        downloaded_bytes: u64,
        /// 预计总字节数（`None` 表示未知总长）。
        total_bytes: Option<u64>,
        /// 暂停前的进度百分比（`0..=100`，`None` 表示未知总长）。
        progress_percent: Option<u8>,
        /// 暂停前命中的镜像规则名称（直连原站时为 `None`）。
        active_mirror_name: Option<String>,
    },
    /// 正在执行 SHA-256 与签名校验。
    Verifying {
        /// 目标版本号。
        target_version: String,
    },
    /// 正在写入隔离暂存目录并生成交接清单。
    Staging {
        /// 目标版本号。
        target_version: String,
    },
    /// 已完成暂存校验，等待用户重启应用或退出时自动交接。
    ReadyToRestart {
        /// 目标版本号。
        target_version: String,
        /// 重启应用更新时是否需要管理员提权（UAC）。
        requires_elevation: bool,
    },
    /// 更新流程失败。
    Failed {
        /// 面向用户的错误摘要。
        summary: String,
        /// 可选脱敏诊断详情。
        diagnostic_detail: Option<String>,
        /// 是否属于网络相关故障（为 `true` 时提供直达网络设置页入口）。
        is_network_related: bool,
        /// 是否存在可续传的下载断点上下文（为 `true` 时主按钮直接「继续/重试下载」）。
        can_resume: bool,
        /// 失败前已执行的重试次数。
        retry_count: u32,
        /// 失败时当前命中的镜像规则名称（直连原站或未知时为 `None`）。
        active_mirror_name: Option<String>,
    },
    /// 用户主动取消了本次更新。
    Cancelled,
    /// 当前安装由外部包管理器托管，阻断应用内原地更新。
    ExternallyManaged {
        /// 推荐的外部更新方式说明。
        manager_hint: String,
    },
}

impl UpdatePhaseState {
    /// 当前是否处于不可重入的在途忙碌阶段。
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

/// 更新设置模块纯内存状态（Layer 1 零 I/O）。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct UpdateSettingsState {
    /// 当前订阅的发布通道。
    pub channel: UpdateChannel,
    /// 启动或后台定期自动检查更新开关（默认 `true`）。
    pub auto_check: bool,
    /// 暂存就绪后是否在应用正常退出时自动交接应用更新（默认 `true`）。
    pub apply_on_exit: bool,
    /// 当前运行版本号（由宿主注入，不序列化）。
    #[serde(skip)]
    pub current_version: String,
    /// 上次检查更新的格式化时间摘要（不序列化）。
    #[serde(skip)]
    pub last_checked_display: Option<String>,
    /// 当前安装目录的写入权限形态（不序列化）。
    #[serde(skip)]
    pub install_capability: UpdateInstallCapability,
    /// 允许保留外链的公开 release 仓库（格式 `"owner/repo"`，供净化器校验，不序列化）。
    #[serde(skip)]
    pub allowed_release_repo: Option<String>,
    /// 当前更新状态机阶段（不序列化）。
    #[serde(skip)]
    pub phase: UpdatePhaseState,
    /// 变更日志折叠卡当前是否展开（默认 `false` 折叠，不序列化）。
    #[serde(skip)]
    pub release_notes_expanded: bool,
    /// 手动下载与发布页链接集合（不序列化）。
    #[serde(skip)]
    pub download_links: UpdateDownloadLinks,
    /// 手动下载引导折叠卡展开态覆盖（`None` 时默认折叠、失败态自动展开，不序列化）。
    #[serde(skip)]
    pub manual_download_expanded: Option<bool>,
    /// 「从本地安装包更新」折叠卡当前是否展开（默认 `false` 折叠，不序列化）。
    #[serde(skip)]
    pub local_package_expanded: bool,
    /// 当前在途更新的增量差分摘要（用于在下载/暂停进度卡展示节省流量徽章，不序列化）。
    #[serde(skip)]
    pub active_delta: Option<UpdateDeltaSummary>,
    /// 本地离线安装包路径（`.zip` / `.tar.gz` / `.tgz`，不序列化）。
    #[serde(skip)]
    pub local_package_path: String,
    /// 本地离线安装包可选 SHA-256 校验和（不序列化）。
    #[serde(skip)]
    pub local_package_sha256: String,
    /// 已暂存更新包的校验等级（用于本地未校验远端哈希提示，不序列化）。
    #[serde(skip)]
    pub staged_verification_level: UpdateVerificationLevel,
}

impl Default for UpdateSettingsState {
    fn default() -> Self {
        Self {
            channel: UpdateChannel::Stable,
            auto_check: true,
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
    /// 计算手动下载引导折叠卡当前生效的展开状态（默认折叠，失败态自动展开，尊重用户手动切换）。
    #[must_use]
    pub const fn effective_manual_download_expanded(&self) -> bool {
        match self.manual_download_expanded {
            Some(expanded) => expanded,
            None => matches!(self.phase, UpdatePhaseState::Failed { .. }),
        }
    }
}

/// 为 [`unbound_app::DevToolsPolicy`] 提供稳定的字符串序列化适配器（零磁盘 I/O）。
mod devtools_policy_serde {
    use serde::{Deserialize, Deserializer, Serializer};
    use unbound_app::DevToolsPolicy;

    const VARIANTS: &[&str] = &["Enabled", "HotkeyOnly", "Disabled"];

    pub(super) fn serialize<S>(policy: &DevToolsPolicy, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        let name = match policy {
            DevToolsPolicy::Enabled => "Enabled",
            DevToolsPolicy::HotkeyOnly => "HotkeyOnly",
            DevToolsPolicy::Disabled => "Disabled",
        };
        serializer.serialize_str(name)
    }

    pub(super) fn deserialize<'de, D>(deserializer: D) -> Result<DevToolsPolicy, D::Error>
    where
        D: Deserializer<'de>,
    {
        let raw = String::deserialize(deserializer)?;
        match raw.as_str() {
            "Enabled" | "enabled" => Ok(DevToolsPolicy::Enabled),
            "HotkeyOnly" | "hotkey_only" => Ok(DevToolsPolicy::HotkeyOnly),
            "Disabled" | "disabled" => Ok(DevToolsPolicy::Disabled),
            other => Err(serde::de::Error::unknown_variant(other, VARIANTS)),
        }
    }
}

/// 「提示与行为」模块纯内存状态（零磁盘 I/O，ADR-0062 / ADR-0092）。
///
/// * `prompt_decisions` 的 `serde` 仅持久化 `Persistent` 条目，`SessionOnly` 绝不落盘；
/// * `devtools_policy` 通过稳定字符串适配器序列化，并与运行时 [`unbound_app::AppContext`] 同步。
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PromptsAndBehaviorSettings {
    /// 纯内存弹窗决策存储（含 `PROMPT_ID_WINDOW_CLOSE` 单一真相源）。
    pub prompt_decisions: PromptDecisionStore,
    /// UI 调试工具（DevTools）启用策略。
    #[serde(with = "devtools_policy_serde")]
    pub devtools_policy: DevToolsPolicy,
    /// 全局加载占位防闪烁延迟策略配置（纯内存零磁盘 I/O，ADR-0115）。
    #[serde(default)]
    pub loading_feedback: LoadingFeedbackSettings,
    /// 框架级左键单击误触冷却时长（毫秒，`0` 表示关闭；纯内存零磁盘 I/O，ADR-0062）。
    #[serde(default)]
    pub single_click_cooldown_ms: u32,
}

/// 设置系统顶层可序列化总状态（零磁盘 I/O）。
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SettingsState {
    /// 外观、主题与强调色配置。
    pub appearance: AppearanceSettings,
    /// 窗口背景个性化配置。
    pub background: BackgroundSettings,
    /// 显示缩放与字体排版配置。
    pub display: DisplaySettings,
    /// 语言与区域配置。
    pub language: LanguageSettings,
    /// 动效速度、减弱动画与平滑滚动配置。
    pub motion: MotionSettings,
    /// 网络代理与镜像加速配置。
    pub network: NetworkSettingsState,
    /// 应用更新通道与自动检查配置。
    pub updates: UpdateSettingsState,
    /// 提示与行为配置（已记忆弹窗决策与 UI 调试工具策略）。
    pub prompts_and_behavior: PromptsAndBehaviorSettings,
    /// 安装产物管理纯内存运行态（由运行期安装目录探测填充，零磁盘 I/O 且不序列化落盘）。
    #[serde(skip)]
    pub install_artifacts: InstallArtifactsState,
}

impl SettingsState {
    /// 结合操作系统当前是否处于深色模式，解析实际生效的 [`ThemeKind`]。
    #[must_use]
    pub const fn effective_theme_kind(&self, system_dark: bool) -> ThemeKind {
        self.appearance.theme.resolve(system_dark)
    }

    /// 结合当前背景模式、生效主题与只读系统透明策略，解析实际下发给窗口的后景材质（ADR-0092）。
    ///
    /// 仅当处于 `FollowDesktop`、非高对比度且系统透明策略开启时保留用户的 `appearance.backdrop` 偏好；
    /// 切入任意自定义背景模式（`Picture` / `SolidColor` / `Slideshow` / `Video`）时将运行期窗口后景
    /// 挂起为 [`unbound_platform::WindowBackdropMaterial::None`]，且绝不篡改持久化保存的 `appearance.backdrop`。
    #[must_use]
    pub const fn effective_window_backdrop(
        &self,
        theme: ThemeKind,
        system_transparency_enabled: bool,
    ) -> unbound_platform::WindowBackdropMaterial {
        let effective_pref = unbound_theme::resolve_effective_backdrop_preference(
            self.background.mode,
            self.appearance.backdrop,
            theme,
            system_transparency_enabled,
        );
        backdrop_preference_to_window_backdrop(effective_pref, system_transparency_enabled)
    }

    /// 返回规范化后的后景效果强度（非有限值回退 `1.0`，其余钳制到 `0.0..=1.0`）。
    #[must_use]
    pub fn effective_backdrop_strength(&self) -> f32 {
        self.appearance.effective_backdrop_strength()
    }

    /// 结合可选的操作系统强调色，解析当前实际生效的线性强调色 [`Color`]。
    #[must_use]
    pub fn resolve_accent_color(&self, system_accent: Option<Color>) -> Color {
        match self.appearance.accent_mode {
            AccentMode::System => {
                system_accent.unwrap_or_else(|| Color::from_hex(DEFAULT_FALLBACK_ACCENT_RGB))
            }
            AccentMode::Brand(brand) => brand.light_ramp().0,
            AccentMode::Custom(rgb) => Color::from_hex(rgb & RGB24_MASK),
        }
    }

    /// 将全部可持久化内置模块重置为出厂默认值（保留运行期探测到的安装产物快照并清空未提交草稿）。
    pub fn reset_defaults(&mut self) {
        let mut preserved_install = core::mem::take(&mut self.install_artifacts);
        preserved_install.discard_pending();
        *self = Self::default();
        self.install_artifacts = preserved_install;
    }

    /// 仅将指定的单个内置模块重置为默认值，不影响其他模块配置。
    ///
    /// 持久化归属约定（ADR-0092）：`appearance.backdrop` 在界面上呈现于「背景 → 跟随桌面」下，
    /// 但仍属于 [`AppearanceSettings`] 持久化结构体，因此按结构体归属由 `Appearance` 模块重置，
    /// `Background` 模块重置仅恢复 `self.background` 而保留用户的 `appearance.backdrop` 偏好。
    pub fn reset_module(&mut self, module: BuiltinSettingsModule) {
        match module {
            BuiltinSettingsModule::Appearance => {
                self.appearance = AppearanceSettings::default();
                self.motion = MotionSettings::default();
            }
            BuiltinSettingsModule::Background => {
                self.background = BackgroundSettings::default();
            }
            BuiltinSettingsModule::Display => {
                self.display = DisplaySettings::default();
            }
            BuiltinSettingsModule::Language => {
                self.language = LanguageSettings::default();
            }
            BuiltinSettingsModule::Network => {
                self.network = NetworkSettingsState::default();
            }
            BuiltinSettingsModule::Updates => {
                self.updates = UpdateSettingsState::default();
            }
            BuiltinSettingsModule::PromptsAndBehavior => {
                self.prompts_and_behavior = PromptsAndBehaviorSettings::default();
            }
            BuiltinSettingsModule::Installation => {
                self.install_artifacts.discard_pending();
            }
        }
    }
}
