//! 模块化设置系统纯数据状态模型（零磁盘 I/O）。
//!
//! 承载外观、背景、显示与字体、语言及动效五大内置模块的完整可序列化状态树，
//! 供宿主应用按需序列化至偏好存储并在运行时同步驱动 [`unbound_theme::ThemeState`] 与窗口外观。

use serde::{Deserialize, Serialize};
use unbound_math::color::Color;
use unbound_theme::{
    AccentBrand, BackgroundSettings, FontSettings, MAX_APP_ZOOM, MIN_APP_ZOOM, MotionSettings,
    ThemeKind, ThemePreference,
};

use super::module::BuiltinSettingsModule;

/// 最近自定义强调色列表的最大保留条数。
pub const MAX_RECENT_ACCENT_COLORS: usize = 6;

/// 默认界面语言 BCP-47 标签。
pub const DEFAULT_LOCALE_TAG: &str = "en-US";

/// 当系统未上报强调色时的默认回退强调色（Windows 11 标准蓝 `#0078D4`）。
pub const DEFAULT_FALLBACK_ACCENT_RGB: u32 = 0x00_78D4;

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

/// 窗口后景材质偏好。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum BackdropPreferenceKind {
    /// Windows 11 标准 Mica 云母材质（默认）。
    #[default]
    Mica,
    /// Windows 11 Tabbed（Mica Alt）高对比度云母材质。
    Tabbed,
    /// 透明模糊 Acrylic 亚克力材质。
    Acrylic,
    /// 禁用系统后景材质，使用纯色表面。
    None,
}

impl BackdropPreferenceKind {
    /// 结合全局透明开关解析对应的平台窗口后景材质。
    #[must_use]
    pub const fn to_window_backdrop(
        self,
        transparency_enabled: bool,
    ) -> unbound_platform::WindowBackdropMaterial {
        if !transparency_enabled {
            return unbound_platform::WindowBackdropMaterial::None;
        }
        match self {
            Self::Mica => unbound_platform::WindowBackdropMaterial::Mica,
            Self::Tabbed => unbound_platform::WindowBackdropMaterial::Tabbed,
            Self::Acrylic => unbound_platform::WindowBackdropMaterial::Acrylic,
            Self::None => unbound_platform::WindowBackdropMaterial::None,
        }
    }
}

/// 外观与主题设置。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppearanceSettings {
    /// 三态主题偏好（跟随系统 / 浅色 / 深色 / 高对比度）。
    pub theme: ThemePreference,
    /// 是否启用全局透明与毛玻璃效果（默认 `true`）。
    pub transparency_enabled: bool,
    /// 强调色来源模式（默认跟随系统）。
    pub accent_mode: AccentMode,
    /// 最近使用的自定义强调色列表（最新在前，最多保留 6 个 `0xRRGGBB` 色值）。
    pub recent_accent_colors: Vec<u32>,
    /// 窗口后景材质偏好（默认 `Mica`）。
    pub backdrop: BackdropPreferenceKind,
    /// 是否在标题栏与窗口边框上着色强调色（默认 `false`）。
    pub show_accent_on_title_bar: bool,
}

impl Default for AppearanceSettings {
    fn default() -> Self {
        Self {
            theme: ThemePreference::System,
            transparency_enabled: true,
            accent_mode: AccentMode::System,
            recent_accent_colors: Vec::new(),
            backdrop: BackdropPreferenceKind::Mica,
            show_accent_on_title_bar: false,
        }
    }
}

impl AppearanceSettings {
    /// 将自定义 RGB 色值前置加入最近使用列表，自动规范化为 24 位 RGB、去重并裁剪至最多 6 个。
    pub fn push_recent_accent(&mut self, rgb: u32) {
        let normalized = rgb & RGB24_MASK;
        self.recent_accent_colors
            .retain(|&existing| existing != normalized);
        self.recent_accent_colors.insert(0, normalized);
        self.recent_accent_colors.truncate(MAX_RECENT_ACCENT_COLORS);
    }
}

/// 显示缩放与字体设置。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DisplaySettings {
    /// 应用 UI 缩放比例（默认 `1.0`，有效范围 `MIN_APP_ZOOM..=MAX_APP_ZOOM` 即 `0.25..=5.0`）。
    pub ui_scale: f32,
    /// 界面与等宽字体族及字号缩放设置。
    pub font: FontSettings,
}

impl Default for DisplaySettings {
    fn default() -> Self {
        Self {
            ui_scale: 1.0,
            font: FontSettings::default(),
        }
    }
}

impl DisplaySettings {
    /// 返回夹紧到 `MIN_APP_ZOOM..=MAX_APP_ZOOM`（`0.25..=5.0`）的 UI 缩放比例；
    /// 非有限值（`NaN` / `±inf`）回退至 `1.0`。
    #[must_use]
    pub fn clamped_ui_scale(&self) -> f32 {
        if self.ui_scale.is_finite() {
            self.ui_scale.clamp(MIN_APP_ZOOM, MAX_APP_ZOOM)
        } else {
            1.0
        }
    }
}

/// 界面语言与区域设置（采用开放 BCP-47 标签字符串，支持下游任意多语种扩展）。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct LanguageSettings {
    /// 当前选中的 BCP-47 语言标签（默认 `"en-US"`）。
    pub locale_tag: String,
}

impl Default for LanguageSettings {
    fn default() -> Self {
        Self {
            locale_tag: DEFAULT_LOCALE_TAG.to_owned(),
        }
    }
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
}

impl SettingsState {
    /// 结合操作系统当前是否处于深色模式，解析实际生效的 [`ThemeKind`]。
    #[must_use]
    pub const fn effective_theme_kind(&self, system_dark: bool) -> ThemeKind {
        self.appearance.theme.resolve(system_dark)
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

    /// 将全部五大内置模块重置为出厂默认值。
    pub fn reset_defaults(&mut self) {
        *self = Self::default();
    }

    /// 仅将指定的单个内置模块重置为默认值，不影响其他模块配置。
    pub fn reset_module(&mut self, module: BuiltinSettingsModule) {
        match module {
            BuiltinSettingsModule::Appearance => {
                self.appearance = AppearanceSettings::default();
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
            BuiltinSettingsModule::Motion => {
                self.motion = MotionSettings::default();
            }
        }
    }
}
