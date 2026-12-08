//! Win11 Fluent 2 声明式模块化设置视图渲染器与确定性动作解码器。
//!
//! 严格遵循 ADR-0062 零磁盘 I/O 红线：
//! - 仅面向 [`ViewBuilder`] 声明界面树并绑定强类型动作键；
//! - 左侧导航栏可通过 [`SettingsViewConfig::show_sidebar`] 按需隐藏，方便自带
//!   `NavigationView` 侧栏的宿主外部接管路由；
//! - 右侧采用居中限宽阅读列（默认 `1000.0px`，复用 `unbound_theme::typography::geometry`），
//!   覆盖外观与颜色、背景与材质、显示与字体、语言与区域、动效与辅助五大内置模块及扩展插槽；
//! - 宿主在事件回调中仅需一行 [`SettingsActionDecoder::decode`] 即可获得强类型
//!   [`SettingsEvent`]，并直接交由 [`super::event::apply_event`] 更新状态。

use accesskit::Role;
use unbound_a11y::A11yNode;
use unbound_abi::{Align, Dim, Edges, RawNodeDesc};
use unbound_gpu::data::{
    BlendMode, GpuPayload, GpuPrimitiveInstance, PrimFlags, PrimType, SubElement,
};
use unbound_icons::FluentIcon;
use unbound_input::{CursorKind, HitRegion, Shape};
use unbound_math::{Color, Rect, Vec2};
use unbound_theme::{
    AccentBrand, BackgroundFit, BackgroundMode, FontSettings, MAX_APP_ZOOM, MIN_APP_ZOOM,
    MotionSettings, ReducedMotionMode, ThemeKind, ThemePreference, Token, WIN11_ACCENT_PALETTE,
    WIN11_SOLID_BACKGROUND_PALETTE, step_ui_scale, typography,
};
use unbound_widgets::primitive::{focus_ring, instance, outlined};
use unbound_widgets::{
    ButtonDesc, ButtonSize, ButtonVariant, ControlState, PointerPhase, SelectDesc,
    SettingsPreviewCardDesc, SwitchDesc, TextCtx, TextInputDesc, ThemeModeToggleDesc, UiWidget,
    WidgetOutput,
};

use crate::i18n::Locale;
use crate::settings::select_option_key;
use crate::{AppContext, NodeId, ViewBuilder, mix_key};

use super::event::{SettingsEvent, SettingsViewState};
use super::i18n::SettingsStrings;
use super::module::{BuiltinSettingsModule, SettingsModuleId, SettingsRegistry};
use super::search::SettingsSearchIndex;
use super::state::{AccentMode, BackdropPreferenceKind, SettingsState};

/// 确定性动作键高 16 位魔数标记，避免与业务应用自定义节点键碰撞。
const ACTION_TAG_MASK: u64 = 0xFFFF_0000_0000_0000;
const ACTION_TAG: u64 = 0x5E77_0000_0000_0000;

/// 动作分类码（位于高 32 位的低 16 位）。
const KIND_NAV_MODULE: u16 = 0x0001;
const KIND_SEARCH_HIT: u16 = 0x0002;
const KIND_NAV_BACK: u16 = 0x0003;
const KIND_THEME_PREF: u16 = 0x0010;
const KIND_TRANSPARENCY: u16 = 0x0011;
const KIND_BACKDROP: u16 = 0x0012;
const KIND_ACCENT_SYSTEM: u16 = 0x0013;
const KIND_ACCENT_BRAND: u16 = 0x0014;
const KIND_ACCENT_PALETTE: u16 = 0x0015;
const KIND_ACCENT_RECENT: u16 = 0x0016;
const KIND_ACCENT_HEX_APPLY: u16 = 0x0017;
const KIND_TITLE_BAR_ACCENT: u16 = 0x0018;
const KIND_BG_MODE: u16 = 0x0020;
const KIND_BG_BROWSE_PICTURE: u16 = 0x0021;
const KIND_BG_RECENT_PICTURE: u16 = 0x0022;
const KIND_BG_FIT: u16 = 0x0023;
const KIND_BG_OPACITY_PRESET: u16 = 0x0024;
const KIND_BG_SCRIM_PRESET: u16 = 0x0025;
const KIND_BG_SOLID_PALETTE: u16 = 0x0026;
const KIND_BG_SOLID_HEX_APPLY: u16 = 0x0027;
const KIND_BG_BROWSE_FOLDER: u16 = 0x0028;
const KIND_BG_SLIDESHOW_INTERVAL: u16 = 0x0029;
const KIND_BG_SLIDESHOW_SHUFFLE: u16 = 0x002A;
const KIND_UI_SCALE_STEP: u16 = 0x0030;
const KIND_UI_SCALE_PRESET: u16 = 0x0031;
const KIND_UI_FONT_PRESET: u16 = 0x0032;
const KIND_MONO_FONT_PRESET: u16 = 0x0033;
const KIND_FONT_SCALE_PRESET: u16 = 0x0034;
const KIND_LOCALE_SELECT: u16 = 0x0040;
const KIND_ANIM_SPEED_PRESET: u16 = 0x0050;
const KIND_REDUCED_MOTION: u16 = 0x0051;
const KIND_SMOOTH_SCROLLING: u16 = 0x0052;
const KIND_RESET_MODULE: u16 = 0x0060;
const KIND_RESET_ALL: u16 = 0x0061;
const KIND_INPUT_FIELD: u16 = 0x0070;

/// 全局搜索输入框确定性节点键。
pub const SETTINGS_SEARCH_INPUT_KEY: u64 = encode_action_key(KIND_INPUT_FIELD, 1);
/// 自定义强调色 Hex 输入框确定性节点键。
pub const SETTINGS_ACCENT_HEX_INPUT_KEY: u64 = encode_action_key(KIND_INPUT_FIELD, 2);
/// 纯色背景 Hex 输入框确定性节点键。
pub const SETTINGS_BG_HEX_INPUT_KEY: u64 = encode_action_key(KIND_INPUT_FIELD, 3);

/// 折叠卡片与 Win11 下拉选择框确定性节点键。
const KIND_SELECT_DROPDOWN: u16 = 0x0071;
const KIND_EXPANDER_TOGGLE: u16 = 0x0072;

/// 应用主题下拉选择框确定性键。
pub const SETTINGS_SELECT_THEME_KEY: u64 = encode_action_key(KIND_SELECT_DROPDOWN, 1 << 16);
/// 窗口后景材质下拉选择框确定性键。
pub const SETTINGS_SELECT_BACKDROP_KEY: u64 = encode_action_key(KIND_SELECT_DROPDOWN, 2 << 16);
/// 强调色模式（跟随系统/手动）下拉选择框确定性键。
pub const SETTINGS_SELECT_ACCENT_MODE_KEY: u64 = encode_action_key(KIND_SELECT_DROPDOWN, 3 << 16);
/// 背景模式下拉选择框确定性键。
pub const SETTINGS_SELECT_BG_MODE_KEY: u64 = encode_action_key(KIND_SELECT_DROPDOWN, 4 << 16);
/// 背景图片契合方式下拉选择框确定性键。
pub const SETTINGS_SELECT_BG_FIT_KEY: u64 = encode_action_key(KIND_SELECT_DROPDOWN, 5 << 16);
/// 背景不透明度下拉选择框确定性键。
pub const SETTINGS_SELECT_BG_OPACITY_KEY: u64 = encode_action_key(KIND_SELECT_DROPDOWN, 6 << 16);
/// 前景可读性薄纱下拉选择框确定性键。
pub const SETTINGS_SELECT_BG_SCRIM_KEY: u64 = encode_action_key(KIND_SELECT_DROPDOWN, 7 << 16);
/// 幻灯片切换频率下拉选择框确定性键。
pub const SETTINGS_SELECT_SLIDESHOW_INTERVAL_KEY: u64 =
    encode_action_key(KIND_SELECT_DROPDOWN, 8 << 16);
/// 界面缩放下拉选择框确定性键。
pub const SETTINGS_SELECT_UI_SCALE_KEY: u64 = encode_action_key(KIND_SELECT_DROPDOWN, 9 << 16);
/// 界面字体族下拉选择框确定性键。
pub const SETTINGS_SELECT_UI_FONT_KEY: u64 = encode_action_key(KIND_SELECT_DROPDOWN, 10 << 16);
/// 等宽字体族下拉选择框确定性键。
pub const SETTINGS_SELECT_MONO_FONT_KEY: u64 = encode_action_key(KIND_SELECT_DROPDOWN, 11 << 16);
/// 文字缩放下拉选择框确定性键。
pub const SETTINGS_SELECT_FONT_SCALE_KEY: u64 = encode_action_key(KIND_SELECT_DROPDOWN, 12 << 16);
/// 显示语言下拉选择框确定性键。
pub const SETTINGS_SELECT_LOCALE_KEY: u64 = encode_action_key(KIND_SELECT_DROPDOWN, 13 << 16);
/// 动画速度下拉选择框确定性键。
pub const SETTINGS_SELECT_ANIM_SPEED_KEY: u64 = encode_action_key(KIND_SELECT_DROPDOWN, 14 << 16);
/// 减弱动态效果下拉选择框确定性键。
pub const SETTINGS_SELECT_REDUCED_MOTION_KEY: u64 =
    encode_action_key(KIND_SELECT_DROPDOWN, 15 << 16);
/// 强调色折叠卡片展开/收起触发键。
pub const SETTINGS_EXPANDER_ACCENT_KEY: u64 = encode_action_key(KIND_EXPANDER_TOGGLE, 1);
const KIND_NAV_DRAWER: u16 = 0x0073;
/// 窄窗口导航汉堡菜单按钮确定性键。
pub const SETTINGS_NAV_DRAWER_TOGGLE_KEY: u64 = encode_action_key(KIND_NAV_DRAWER, 1);
/// 窄窗口导航抽屉遮罩层确定性键。
pub const SETTINGS_NAV_DRAWER_SCRIM_KEY: u64 = encode_action_key(KIND_NAV_DRAWER, 2);

/// 默认侧边导航栏宽度（逻辑像素）。
pub const DEFAULT_SETTINGS_SIDEBAR_WIDTH: f32 = 248.0;
/// 默认最大搜索联想结果数量。
pub const DEFAULT_SETTINGS_MAX_SEARCH_RESULTS: usize = 8;

/// 常用 UI 缩放快捷档位（保留兼容）。
pub const UI_SCALE_PRESETS: [f32; 5] = [0.75, 1.0, 1.25, 1.5, 2.0];
/// Win11 风格界面缩放下拉菜单档位（50% 至 300%，共 12 档，禁止使用滑块）。
pub const UI_SCALE_DROPDOWN_PRESETS: [f32; 12] = [
    0.5, 0.75, 0.8, 0.9, 1.0, 1.1, 1.25, 1.5, 1.75, 2.0, 2.5, 3.0,
];
/// 常用文字缩放倍率档位。
pub const FONT_SCALE_PRESETS: [f32; 6] = [0.75, 0.9, 1.0, 1.15, 1.25, 1.5];
/// 常用动画速度倍率档位。
pub const ANIMATION_SPEED_PRESETS: [f32; 5] = [0.0, 0.5, 1.0, 1.5, 2.0];
/// 常用背景不透明度档位。
pub const BG_OPACITY_PRESETS: [f32; 4] = [0.4, 0.6, 0.8, 1.0];
/// 常用可读性薄纱强度档位。
pub const BG_SCRIM_PRESETS: [f32; 4] = [0.25, 0.55, 0.75, 0.9];
/// 幻灯片切换频率预设（秒，对应 1 分钟 / 10 分钟 / 30 分钟 / 1 小时 / 6 小时 / 1 天）。
pub const SLIDESHOW_INTERVAL_PRESETS: [(u64, &str); 6] = [
    (60, "1 min"),
    (600, "10 min"),
    (1800, "30 min"),
    (3600, "1 hour"),
    (21_600, "6 hours"),
    (86_400, "1 day"),
];
/// 常用界面字体族预设（`None` 表示跟随系统默认）。
pub const UI_FONT_PRESETS: [Option<&str>; 4] = [
    None,
    Some("Segoe UI Variable"),
    Some("Inter"),
    Some("Noto Sans"),
];
/// 常用等宽字体族预设（`None` 表示跟随系统默认）。
pub const MONO_FONT_PRESETS: [Option<&str>; 4] = [
    None,
    Some("Cascadia Code"),
    Some("JetBrains Mono"),
    Some("Consolas"),
];

/// 按分类码与 32 位载荷合成确定性动作键。
#[must_use]
pub const fn encode_action_key(kind: u16, payload: u32) -> u64 {
    ACTION_TAG | ((kind as u64) << 32) | (payload as u64)
}

/// 拆分确定性动作键；非设置视图命名空间键返回 `None`。
#[must_use]
pub const fn decode_action_key(key: u64) -> Option<(u16, u32)> {
    if (key & ACTION_TAG_MASK) != ACTION_TAG {
        return None;
    }
    let kind = ((key >> 32) & 0xFFFF) as u16;
    let payload = (key & 0xFFFF_FFFF) as u32;
    Some((kind, payload))
}

/// 解析 `#RRGGBB`、`RRGGBB`、`0xRRGGBB` 或 `#RGB` 十六进制颜色文本为 24 位 RGB。
#[must_use]
pub fn parse_hex_rgb(raw: &str) -> Option<u32> {
    let trimmed = raw.trim();
    let hex = trimmed
        .strip_prefix('#')
        .or_else(|| trimmed.strip_prefix("0x"))
        .or_else(|| trimmed.strip_prefix("0X"))
        .unwrap_or(trimmed);
    match hex.len() {
        6 => u32::from_str_radix(hex, 16).ok().map(|v| v & 0x00FF_FFFF),
        3 => {
            let mut bytes = [0u8; 3];
            for (idx, ch) in hex.chars().enumerate() {
                let digit = ch.to_digit(16)? as u8;
                bytes[idx] = (digit << 4) | digit;
            }
            Some((u32::from(bytes[0]) << 16) | (u32::from(bytes[1]) << 8) | u32::from(bytes[2]))
        }
        _ => None,
    }
}

/// 将 24 位 RGB 格式化为标准大写 `#RRGGBB` 字符串。
#[must_use]
pub fn format_hex_rgb(rgb: u32) -> String {
    format!("#{:06X}", rgb & 0x00FF_FFFF)
}

/// Win11 设置视图渲染配置。
#[derive(Clone, Debug, PartialEq)]
pub struct SettingsViewConfig<'a> {
    /// 是否渲染内置左侧导航栏（默认 `true`；若宿主已自带 `NavigationView` 可设为 `false`）。
    pub show_sidebar: bool,
    /// 是否在外观与背景模块顶部渲染紧凑实时预览卡（默认 `true`）。
    pub show_preview_card: bool,
    /// 当前界面显示语言。
    pub locale: Locale,
    /// 当前操作系统是否处于深色模式（用于实时解析 `ThemePreference::System`）。
    pub system_dark: bool,
    /// 可选操作系统强调色（用于实时解析 `AccentMode::System`）。
    pub system_accent: Option<Color>,
    /// 右侧居中阅读列最大宽度（默认 `1000.0`）。
    pub max_content_width: f32,
    /// 左侧导航栏宽度（默认 `248.0`）。
    pub sidebar_width: f32,
    /// 搜索联想结果最大展示条数（默认 `8`）。
    pub max_search_results: usize,
    /// 可选覆盖侧栏顶部主标题。
    pub title_override: Option<&'a str>,
}

impl Default for SettingsViewConfig<'_> {
    fn default() -> Self {
        Self {
            show_sidebar: true,
            show_preview_card: true,
            locale: Locale::EnUs,
            system_dark: true,
            system_accent: None,
            max_content_width: typography::geometry::READABLE_FORM_MAX_WIDTH,
            sidebar_width: DEFAULT_SETTINGS_SIDEBAR_WIDTH,
            max_search_results: DEFAULT_SETTINGS_MAX_SEARCH_RESULTS,
            title_override: None,
        }
    }
}

impl<'a> SettingsViewConfig<'a> {
    /// 使用指定界面语言创建默认设置视图配置。
    #[must_use]
    pub fn new(locale: Locale) -> Self {
        Self {
            locale,
            ..Self::default()
        }
    }

    /// 控制是否显示内置左侧模块导航栏。
    #[must_use]
    pub const fn with_sidebar(mut self, show_sidebar: bool) -> Self {
        self.show_sidebar = show_sidebar;
        self
    }

    /// 控制是否在外观与背景模块顶部显示紧凑实时预览卡。
    #[must_use]
    pub const fn with_preview_card(mut self, show_preview_card: bool) -> Self {
        self.show_preview_card = show_preview_card;
        self
    }

    /// 设置当前系统是否处于深色模式。
    #[must_use]
    pub const fn with_system_dark(mut self, system_dark: bool) -> Self {
        self.system_dark = system_dark;
        self
    }

    /// 设置当前系统强调色。
    #[must_use]
    pub const fn with_system_accent(mut self, system_accent: Option<Color>) -> Self {
        self.system_accent = system_accent;
        self
    }

    /// 设置右侧阅读列最大宽度。
    #[must_use]
    pub fn with_max_content_width(mut self, max_width: f32) -> Self {
        self.max_content_width = if max_width.is_finite() && max_width > 0.0 {
            max_width
        } else {
            typography::geometry::READABLE_FORM_MAX_WIDTH
        };
        self
    }

    /// 设置左侧导航栏宽度。
    #[must_use]
    pub fn with_sidebar_width(mut self, width: f32) -> Self {
        self.sidebar_width = if width.is_finite() && width > 0.0 {
            width
        } else {
            DEFAULT_SETTINGS_SIDEBAR_WIDTH
        };
        self
    }

    /// 设置全局搜索联想最大结果条数。
    #[must_use]
    pub const fn with_max_search_results(mut self, max_results: usize) -> Self {
        self.max_search_results = max_results;
        self
    }

    /// 覆盖侧边栏顶部主标题文本。
    #[must_use]
    pub const fn with_title(mut self, title: Option<&'a str>) -> Self {
        self.title_override = title;
        self
    }
}

/// 宿主自定义模块与内置模块扩展插槽渲染钩子契约。
pub trait SettingsRenderHooks {
    /// 向指定内置设置模块末尾注入宿主自定义设置行或分组卡片。
    fn render_module_extra(&mut self, _view: &mut ViewBuilder<'_>, _module: BuiltinSettingsModule) {
    }

    /// 渲染宿主通过 [`SettingsRegistry::register_module`] 注册的自定义业务模块。
    fn render_custom_module(
        &mut self,
        _view: &mut ViewBuilder<'_>,
        _custom_id: &str,
        _subpage: Option<&str>,
    ) {
    }
}

/// 零样板默认扩展钩子（不追加任何自定义内容）。
#[derive(Copy, Clone, Debug, Default)]
pub struct NoopSettingsHooks;

impl SettingsRenderHooks for NoopSettingsHooks {}

/// 设置视图强类型动作解码器。
///
/// 宿主在事件归约阶段将命中的 `action_key` 传入 [`Self::decode`]，
/// 即可直接获取强类型 [`SettingsEvent`] 并调用 [`super::event::apply_event`] 更新状态。
#[derive(Copy, Clone, Debug, Default)]
pub struct SettingsActionDecoder;

impl SettingsActionDecoder {
    /// 从 [`AppContext`] 同步设置视图内文本输入框（搜索框、Hex 颜色输入框）的最新编辑值到 `view_state`。
    pub fn sync_text_inputs(ctx: &AppContext, view_state: &mut SettingsViewState) {
        if let Some(query) = ctx.text_input_value(SETTINGS_SEARCH_INPUT_KEY) {
            if view_state.search_query != query {
                view_state.search_query = query;
                view_state.search_dropdown_open = !view_state.search_query.trim().is_empty();
            }
        }
        let active_hex_key = match view_state.active_module {
            SettingsModuleId::Builtin(BuiltinSettingsModule::Background) => {
                Some(SETTINGS_BG_HEX_INPUT_KEY)
            }
            SettingsModuleId::Builtin(BuiltinSettingsModule::Appearance) => {
                Some(SETTINGS_ACCENT_HEX_INPUT_KEY)
            }
            _ => None,
        };
        if let Some(hex_key) = active_hex_key {
            if let Some(hex) = ctx.text_input_value(hex_key) {
                if view_state.hex_input != hex {
                    view_state.hex_input = hex;
                }
            }
        }
    }

    /// 将设置视图内控件点击产生的 `action_key` 解码为强类型 [`SettingsEvent`]。
    ///
    /// 若 `action_key` 属于导航/搜索命中或返回面包屑操作，将同步更新 `view_state`
    /// 并返回对应的 [`SettingsEvent::ModuleNavigated`]。
    #[must_use]
    pub fn decode(
        action_key: u64,
        state: &SettingsState,
        view_state: &mut SettingsViewState,
        registry: &SettingsRegistry,
    ) -> Option<SettingsEvent> {
        Self::decode_with_locale(action_key, state, view_state, registry, Locale::EnUs)
    }

    /// 解码设置系统内置 `Select` 下拉菜单选项键（`select_option_key(select_key, idx)`）。
    fn decode_select_option(
        action_key: u64,
        state: &SettingsState,
        registry: &SettingsRegistry,
    ) -> Option<SettingsEvent> {
        let match_idx = |select_key: u64, len: usize| -> Option<usize> {
            (0..len).find(|&idx| select_option_key(select_key, idx) == action_key)
        };
        if let Some(idx) = match_idx(SETTINGS_SELECT_THEME_KEY, 4) {
            let pref = match idx {
                0 => ThemePreference::System,
                1 => ThemePreference::Light,
                2 => ThemePreference::Dark,
                3 => ThemePreference::HighContrast,
                _ => return None,
            };
            return Some(SettingsEvent::ThemeChanged(pref));
        }
        if let Some(idx) = match_idx(SETTINGS_SELECT_BACKDROP_KEY, 4) {
            let kind = match idx {
                0 => BackdropPreferenceKind::Mica,
                1 => BackdropPreferenceKind::Tabbed,
                2 => BackdropPreferenceKind::Acrylic,
                3 => BackdropPreferenceKind::None,
                _ => return None,
            };
            return Some(SettingsEvent::BackdropChanged(kind));
        }
        if let Some(idx) = match_idx(SETTINGS_SELECT_ACCENT_MODE_KEY, 2) {
            return if idx == 0 {
                Some(SettingsEvent::AccentModeChanged(AccentMode::System))
            } else {
                let fallback_rgb = match state.appearance.accent_mode {
                    AccentMode::Custom(rgb) => rgb,
                    _ => state
                        .appearance
                        .recent_accent_colors
                        .first()
                        .copied()
                        .unwrap_or(super::state::DEFAULT_FALLBACK_ACCENT_RGB),
                };
                Some(SettingsEvent::AccentModeChanged(AccentMode::Custom(
                    fallback_rgb,
                )))
            };
        }
        if let Some(idx) = match_idx(SETTINGS_SELECT_BG_MODE_KEY, 4) {
            let mode = match idx {
                0 => BackgroundMode::FollowDesktop,
                1 => BackgroundMode::Picture,
                2 => BackgroundMode::SolidColor,
                3 => BackgroundMode::Slideshow,
                _ => return None,
            };
            let mut bg = state.background.clone();
            bg.mode = mode;
            return Some(SettingsEvent::BackgroundChanged(bg));
        }
        if let Some(idx) = match_idx(SETTINGS_SELECT_BG_FIT_KEY, 6) {
            let fit = match idx {
                0 => BackgroundFit::Fill,
                1 => BackgroundFit::Fit,
                2 => BackgroundFit::Stretch,
                3 => BackgroundFit::Tile,
                4 => BackgroundFit::Center,
                5 => BackgroundFit::Span,
                _ => return None,
            };
            let mut bg = state.background.clone();
            bg.fit = fit;
            return Some(SettingsEvent::BackgroundChanged(bg));
        }
        if let Some(idx) = match_idx(SETTINGS_SELECT_BG_OPACITY_KEY, BG_OPACITY_PRESETS.len()) {
            let mut bg = state.background.clone();
            bg.opacity = BG_OPACITY_PRESETS[idx];
            return Some(SettingsEvent::BackgroundChanged(bg));
        }
        if let Some(idx) = match_idx(SETTINGS_SELECT_BG_SCRIM_KEY, BG_SCRIM_PRESETS.len()) {
            let mut bg = state.background.clone();
            bg.scrim_strength = BG_SCRIM_PRESETS[idx];
            return Some(SettingsEvent::BackgroundChanged(bg));
        }
        if let Some(idx) = match_idx(
            SETTINGS_SELECT_SLIDESHOW_INTERVAL_KEY,
            SLIDESHOW_INTERVAL_PRESETS.len(),
        ) {
            let mut bg = state.background.clone();
            bg.slideshow_interval_secs = SLIDESHOW_INTERVAL_PRESETS[idx].0;
            return Some(SettingsEvent::BackgroundChanged(bg));
        }
        if let Some(idx) = match_idx(
            SETTINGS_SELECT_UI_SCALE_KEY,
            UI_SCALE_DROPDOWN_PRESETS.len(),
        ) {
            return Some(SettingsEvent::UiScaleChanged(
                UI_SCALE_DROPDOWN_PRESETS[idx],
            ));
        }
        if let Some(idx) = match_idx(SETTINGS_SELECT_UI_FONT_KEY, UI_FONT_PRESETS.len()) {
            let mut font = state.display.font.clone();
            font.ui_font_family = UI_FONT_PRESETS[idx].map(str::to_owned);
            return Some(SettingsEvent::FontChanged(font));
        }
        if let Some(idx) = match_idx(SETTINGS_SELECT_MONO_FONT_KEY, MONO_FONT_PRESETS.len()) {
            let mut font = state.display.font.clone();
            font.mono_font_family = MONO_FONT_PRESETS[idx].map(str::to_owned);
            return Some(SettingsEvent::FontChanged(font));
        }
        if let Some(idx) = match_idx(SETTINGS_SELECT_FONT_SCALE_KEY, FONT_SCALE_PRESETS.len()) {
            let mut font = state.display.font.clone();
            font.font_scale = FONT_SCALE_PRESETS[idx];
            return Some(SettingsEvent::FontChanged(font));
        }
        if let Some(idx) = match_idx(SETTINGS_SELECT_LOCALE_KEY, registry.locales().len()) {
            let option = registry.locales().get(idx)?;
            return Some(SettingsEvent::LocaleChanged(option.tag.clone()));
        }
        if let Some(idx) = match_idx(
            SETTINGS_SELECT_ANIM_SPEED_KEY,
            ANIMATION_SPEED_PRESETS.len(),
        ) {
            let mut motion = state.motion.clone();
            motion.animation_speed = ANIMATION_SPEED_PRESETS[idx];
            return Some(SettingsEvent::MotionChanged(motion));
        }
        if let Some(idx) = match_idx(SETTINGS_SELECT_REDUCED_MOTION_KEY, 3) {
            let mode = match idx {
                0 => ReducedMotionMode::FollowSystem,
                1 => ReducedMotionMode::AlwaysOn,
                2 => ReducedMotionMode::AlwaysOff,
                _ => return None,
            };
            let mut motion = state.motion.clone();
            motion.reduced_motion = mode;
            return Some(SettingsEvent::MotionChanged(motion));
        }
        None
    }

    /// 指定当前界面语言执行解码（确保搜索命中排序与界面展示严格一致）。
    #[must_use]
    pub fn decode_with_locale(
        action_key: u64,
        state: &SettingsState,
        view_state: &mut SettingsViewState,
        registry: &SettingsRegistry,
        locale: Locale,
    ) -> Option<SettingsEvent> {
        if action_key == SETTINGS_EXPANDER_ACCENT_KEY {
            view_state.toggle_section("appearance.accent");
            return None;
        }
        if action_key == SETTINGS_NAV_DRAWER_TOGGLE_KEY {
            view_state.nav_drawer_open = !view_state.nav_drawer_open;
            return None;
        }
        if action_key == SETTINGS_NAV_DRAWER_SCRIM_KEY {
            view_state.nav_drawer_open = false;
            return None;
        }
        if let Some(ev) = Self::decode_select_option(action_key, state, registry) {
            return Some(ev);
        }
        let (kind, payload) = decode_action_key(action_key)?;
        match kind {
            KIND_NAV_MODULE => {
                let module = registry.modules().get(payload as usize)?;
                view_state.navigate_to(module.id.clone(), None);
                view_state.highlighted_item_id = None;
                Some(SettingsEvent::ModuleNavigated {
                    module_id: module.id.clone(),
                    subpage_id: None,
                })
            }
            KIND_SEARCH_HIT => {
                let hits = SettingsSearchIndex::search(
                    registry,
                    &view_state.search_query,
                    locale,
                    DEFAULT_SETTINGS_MAX_SEARCH_RESULTS.max((payload as usize).saturating_add(1)),
                );
                let hit = hits.get(payload as usize)?;
                view_state.navigate_to_hit(hit);
                Some(SettingsEvent::ModuleNavigated {
                    module_id: hit.module_id.clone(),
                    subpage_id: hit.subpage_id.clone(),
                })
            }
            KIND_NAV_BACK => {
                view_state.pop_subpage();
                Some(SettingsEvent::ModuleNavigated {
                    module_id: view_state.active_module.clone(),
                    subpage_id: view_state.current_subpage().map(str::to_owned),
                })
            }
            KIND_THEME_PREF => {
                let pref = match payload {
                    0 => ThemePreference::System,
                    1 => ThemePreference::Light,
                    2 => ThemePreference::Dark,
                    3 => ThemePreference::HighContrast,
                    _ => return None,
                };
                Some(SettingsEvent::ThemeChanged(pref))
            }
            KIND_TRANSPARENCY => Some(SettingsEvent::TransparencyChanged(
                !state.appearance.transparency_enabled,
            )),
            KIND_BACKDROP => {
                let backdrop = match payload {
                    0 => BackdropPreferenceKind::Mica,
                    1 => BackdropPreferenceKind::Tabbed,
                    2 => BackdropPreferenceKind::Acrylic,
                    3 => BackdropPreferenceKind::None,
                    _ => return None,
                };
                Some(SettingsEvent::BackdropChanged(backdrop))
            }
            KIND_ACCENT_SYSTEM => Some(SettingsEvent::AccentModeChanged(AccentMode::System)),
            KIND_ACCENT_BRAND => {
                let brand = *AccentBrand::ALL.get(payload as usize)?;
                Some(SettingsEvent::AccentModeChanged(AccentMode::Brand(brand)))
            }
            KIND_ACCENT_PALETTE => {
                let rgb = *WIN11_ACCENT_PALETTE.get(payload as usize)?;
                view_state.hex_input = format_hex_rgb(rgb);
                Some(SettingsEvent::AccentModeChanged(AccentMode::Custom(rgb)))
            }
            KIND_ACCENT_RECENT => {
                let rgb = *state
                    .appearance
                    .recent_accent_colors
                    .get(payload as usize)?;
                view_state.hex_input = format_hex_rgb(rgb);
                Some(SettingsEvent::AccentModeChanged(AccentMode::Custom(rgb)))
            }
            KIND_ACCENT_HEX_APPLY => {
                let rgb = parse_hex_rgb(&view_state.hex_input)?;
                view_state.hex_input = format_hex_rgb(rgb);
                Some(SettingsEvent::AccentModeChanged(AccentMode::Custom(rgb)))
            }
            KIND_TITLE_BAR_ACCENT => Some(SettingsEvent::ShowAccentOnTitleBarChanged(
                !state.appearance.show_accent_on_title_bar,
            )),
            KIND_BG_MODE => {
                let mode = match payload {
                    0 => BackgroundMode::FollowDesktop,
                    1 => BackgroundMode::Picture,
                    2 => BackgroundMode::SolidColor,
                    3 => BackgroundMode::Slideshow,
                    _ => return None,
                };
                let mut bg = state.background.clone();
                bg.mode = mode;
                Some(SettingsEvent::BackgroundChanged(bg))
            }
            KIND_BG_BROWSE_PICTURE => Some(SettingsEvent::BrowsePictureRequested),
            KIND_BG_RECENT_PICTURE => {
                let path = state
                    .background
                    .recent_pictures
                    .get(payload as usize)?
                    .clone();
                let mut bg = state.background.clone();
                bg.mode = BackgroundMode::Picture;
                bg.picture_path = Some(path.clone());
                bg.push_recent_picture(path);
                Some(SettingsEvent::BackgroundChanged(bg))
            }
            KIND_BG_FIT => {
                let fit = match payload {
                    0 => BackgroundFit::Fill,
                    1 => BackgroundFit::Fit,
                    2 => BackgroundFit::Stretch,
                    3 => BackgroundFit::Tile,
                    4 => BackgroundFit::Center,
                    5 => BackgroundFit::Span,
                    _ => return None,
                };
                let mut bg = state.background.clone();
                bg.fit = fit;
                Some(SettingsEvent::BackgroundChanged(bg))
            }
            KIND_BG_OPACITY_PRESET => {
                let opacity = *BG_OPACITY_PRESETS.get(payload as usize)?;
                let mut bg = state.background.clone();
                bg.opacity = opacity;
                Some(SettingsEvent::BackgroundChanged(bg))
            }
            KIND_BG_SCRIM_PRESET => {
                let scrim = *BG_SCRIM_PRESETS.get(payload as usize)?;
                let mut bg = state.background.clone();
                bg.scrim_strength = scrim;
                Some(SettingsEvent::BackgroundChanged(bg))
            }
            KIND_BG_SOLID_PALETTE => {
                let rgb = *WIN11_SOLID_BACKGROUND_PALETTE.get(payload as usize)?;
                let mut bg = state.background.clone();
                bg.mode = BackgroundMode::SolidColor;
                bg.solid_color = rgb;
                view_state.hex_input = format_hex_rgb(rgb);
                Some(SettingsEvent::BackgroundChanged(bg))
            }
            KIND_BG_SOLID_HEX_APPLY => {
                let rgb = parse_hex_rgb(&view_state.hex_input)?;
                let mut bg = state.background.clone();
                bg.mode = BackgroundMode::SolidColor;
                bg.solid_color = rgb;
                view_state.hex_input = format_hex_rgb(rgb);
                Some(SettingsEvent::BackgroundChanged(bg))
            }
            KIND_BG_BROWSE_FOLDER => Some(SettingsEvent::BrowseSlideshowFolderRequested),
            KIND_BG_SLIDESHOW_INTERVAL => {
                let (secs, _) = *SLIDESHOW_INTERVAL_PRESETS.get(payload as usize)?;
                let mut bg = state.background.clone();
                bg.slideshow_interval_secs = secs;
                Some(SettingsEvent::BackgroundChanged(bg))
            }
            KIND_BG_SLIDESHOW_SHUFFLE => {
                let mut bg = state.background.clone();
                bg.slideshow_shuffle = !bg.slideshow_shuffle;
                Some(SettingsEvent::BackgroundChanged(bg))
            }
            KIND_UI_SCALE_STEP => {
                let current = state.display.clamped_ui_scale();
                let next = match payload {
                    0 => {
                        let stepped = step_ui_scale(current, -1);
                        if (stepped - current).abs() < 1e-4 {
                            (current - 0.25).clamp(MIN_APP_ZOOM, MAX_APP_ZOOM)
                        } else {
                            stepped
                        }
                    }
                    1 => {
                        let stepped = step_ui_scale(current, 1);
                        if (stepped - current).abs() < 1e-4 {
                            (current + 0.25).clamp(MIN_APP_ZOOM, MAX_APP_ZOOM)
                        } else {
                            stepped
                        }
                    }
                    _ => return None,
                };
                Some(SettingsEvent::UiScaleChanged(next))
            }
            KIND_UI_SCALE_PRESET => {
                let scale = *UI_SCALE_PRESETS.get(payload as usize)?;
                Some(SettingsEvent::UiScaleChanged(scale))
            }
            KIND_UI_FONT_PRESET => {
                let family = *UI_FONT_PRESETS.get(payload as usize)?;
                let mut font = state.display.font.clone();
                font.ui_font_family = family.map(str::to_owned);
                Some(SettingsEvent::FontChanged(font))
            }
            KIND_MONO_FONT_PRESET => {
                let family = *MONO_FONT_PRESETS.get(payload as usize)?;
                let mut font = state.display.font.clone();
                font.mono_font_family = family.map(str::to_owned);
                Some(SettingsEvent::FontChanged(font))
            }
            KIND_FONT_SCALE_PRESET => {
                let scale = *FONT_SCALE_PRESETS.get(payload as usize)?;
                let mut font = state.display.font.clone();
                font.font_scale = scale;
                Some(SettingsEvent::FontChanged(font))
            }
            KIND_LOCALE_SELECT => {
                let option = registry.locales().get(payload as usize)?;
                Some(SettingsEvent::LocaleChanged(option.tag.clone()))
            }
            KIND_ANIM_SPEED_PRESET => {
                let speed = *ANIMATION_SPEED_PRESETS.get(payload as usize)?;
                let mut motion = state.motion.clone();
                motion.animation_speed = speed;
                Some(SettingsEvent::MotionChanged(motion))
            }
            KIND_REDUCED_MOTION => {
                let mode = match payload {
                    0 => ReducedMotionMode::FollowSystem,
                    1 => ReducedMotionMode::AlwaysOn,
                    2 => ReducedMotionMode::AlwaysOff,
                    _ => return None,
                };
                let mut motion = state.motion.clone();
                motion.reduced_motion = mode;
                Some(SettingsEvent::MotionChanged(motion))
            }
            KIND_SMOOTH_SCROLLING => {
                let mut motion = state.motion.clone();
                motion.smooth_scrolling = !motion.smooth_scrolling;
                Some(SettingsEvent::MotionChanged(motion))
            }
            KIND_RESET_MODULE => {
                let module = *BuiltinSettingsModule::ALL.get(payload as usize)?;
                Some(SettingsEvent::ResetRequested(Some(module)))
            }
            KIND_RESET_ALL => Some(SettingsEvent::ResetRequested(None)),
            _ => None,
        }
    }
}

/// 直接以 `0xRRGGBB` 24 位 RGB 渲染的色板单元控件（恒定 4 图元，用于 Win11 48 色与 24 色色板）。
#[derive(Clone, Debug, PartialEq)]
struct HexColorSwatchWidget {
    rgb: u32,
    size: f32,
    selected: bool,
    label: String,
    z: u16,
}

impl HexColorSwatchWidget {
    fn new(rgb: u32, size: f32, selected: bool, label: impl Into<String>) -> Self {
        Self {
            rgb: rgb & 0x00FF_FFFF,
            size: size.max(16.0),
            selected,
            label: label.into(),
            z: 702,
        }
    }
}

impl UiWidget for HexColorSwatchWidget {
    type State = ();

    fn intrinsic_size(&self, _text_ctx: &mut TextCtx<'_>) -> Vec2 {
        Vec2::new(self.size, self.size)
    }

    fn emit_laid_out(
        &self,
        node: u64,
        rect: Rect,
        control: ControlState,
        _state: &Self::State,
        _text_ctx: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        let z = self.z;
        let radius = 4.0_f32;
        let rgba = [
            ((self.rgb >> 16) & 0xFF) as u8,
            ((self.rgb >> 8) & 0xFF) as u8,
            (self.rgb & 0xFF) as u8,
            255,
        ];

        let mut primitives = Vec::with_capacity(4);
        let payloads = vec![GpuPayload::gradient_linear_rgba(
            [0.0, 0.5],
            [1.0, 0.5],
            rgba,
            rgba,
            1.0,
        )];

        // 1. 色块本体（直接 RGBA8 纯色圆角矩形）。
        let mut body = instance(
            rect,
            [radius; 4],
            Token::NONE,
            Token::NONE,
            0.0,
            0.0,
            PrimType::RoundedRect,
            SubElement::Background,
            z,
        );
        body.prim_type_and_flags = GpuPrimitiveInstance::pack_type(
            PrimType::RoundedRect,
            BlendMode::Normal,
            PrimFlags::with_sub(SubElement::Background, PrimFlags::GRADIENT_LINEAR).bits(),
        );
        body.extra_payload_idx = 0;
        body.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(z, 1.0);
        primitives.push(body);

        // 2. 悬停描边。
        let hover_opacity = if control.phase == PointerPhase::Hovered && !control.disabled {
            1.0
        } else {
            0.0
        };
        let mut hover = outlined(
            rect,
            radius,
            Token::NONE,
            Token::OUTLINE_STRONG,
            1.0,
            0.0,
            z + 1,
        );
        hover.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(z + 1, hover_opacity);
        primitives.push(hover);

        // 3. 选中态强调色外环。
        let ring = rect.inflate(2.5);
        let mut selection = outlined(
            ring,
            radius + 2.5,
            Token::NONE,
            Token::PRIMARY,
            2.0,
            0.0,
            z + 2,
        );
        selection.z_and_opacity =
            GpuPrimitiveInstance::pack_z_opacity(z + 2, if self.selected { 1.0 } else { 0.0 });
        primitives.push(selection);

        // 4. 键盘焦点环。
        primitives.push(focus_ring(
            ring.inflate(2.0),
            radius + 4.5,
            Token::FOCUS_RING,
            2.0,
            z + 3,
            control.focused,
        ));

        let hit = (!control.disabled).then(|| {
            HitRegion::new(node, 1, u32::from(z), rect)
                .with_shape(Shape::Rounded { radii: [radius; 4] })
                .with_cursor(CursorKind::Pointer)
        });
        let mut a11y = A11yNode::new(Role::Button, self.label.clone(), rect)
            .clickable()
            .disabled(control.disabled);
        a11y.selected = self.selected;

        WidgetOutput {
            primitives,
            payloads,
            hit,
            a11y: Some(a11y),
            focusable: !control.disabled,
            ..WidgetOutput::default()
        }
    }
}

/// 构造分段选择按钮描述（选中态使用 `Primary`，未选中态使用 `Secondary`）。
fn segment_button(label: impl Into<String>, active: bool) -> ButtonDesc {
    ButtonDesc::label(label)
        .variant(if active {
            ButtonVariant::Primary
        } else {
            ButtonVariant::Secondary
        })
        .size(ButtonSize::Sm)
        .selected(active)
}

/// 返回品牌强调色的英文显示名。
const fn accent_brand_name(brand: AccentBrand) -> &'static str {
    match brand {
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
    }
}

/// 返回内置模块在 [`BuiltinSettingsModule::ALL`] 中的稳定索引。
const fn builtin_module_index(module: BuiltinSettingsModule) -> u32 {
    match module {
        BuiltinSettingsModule::Appearance => 0,
        BuiltinSettingsModule::Background => 1,
        BuiltinSettingsModule::Display => 2,
        BuiltinSettingsModule::Language => 3,
        BuiltinSettingsModule::Motion => 4,
    }
}

/// 渲染完整的 Win11 声明式设置视图（可选左侧栏 + 右侧居中限宽阅读列）。
pub fn render_settings_view(
    view: &mut ViewBuilder<'_>,
    key: u64,
    config: &SettingsViewConfig<'_>,
    state: &SettingsState,
    view_state: &mut SettingsViewState,
    registry: &SettingsRegistry,
    hooks: &mut dyn SettingsRenderHooks,
) -> NodeId {
    let strings = SettingsStrings::for_locale(config.locale);
    if view.overlays.is_dismissed(SETTINGS_NAV_DRAWER_SCRIM_KEY) {
        view_state.nav_drawer_open = false;
    }
    if config.show_sidebar {
        let drawer_open = view_state.nav_drawer_open;
        let view_state_ref: &SettingsViewState = view_state;
        return view.navigation_scaffold(
            key,
            760.0,
            config.sidebar_width,
            drawer_open,
            SETTINGS_NAV_DRAWER_TOGGLE_KEY,
            SETTINGS_NAV_DRAWER_SCRIM_KEY,
            |sb| render_sidebar(sb, key, config, view_state_ref, registry, &strings),
            |content| {
                render_content_pane(
                    content,
                    key,
                    config,
                    state,
                    view_state_ref,
                    registry,
                    &strings,
                    hooks,
                );
            },
        );
    }

    let mut root_desc = RawNodeDesc::container()
        .row()
        .width(Dim::percent(100.0))
        .height(Dim::percent(100.0))
        .gap(0.0);
    root_desc.min_width = Dim::px(0.0);
    root_desc.min_height = Dim::px(0.0);

    view.container(key, root_desc, |root| {
        render_content_pane(
            root, key, config, state, view_state, registry, &strings, hooks,
        );
    })
}

/// 渲染左侧模块导航栏与实时全局设置搜索框。
fn render_sidebar(
    root: &mut ViewBuilder<'_>,
    root_key: u64,
    config: &SettingsViewConfig<'_>,
    view_state: &SettingsViewState,
    registry: &SettingsRegistry,
    strings: &SettingsStrings,
) {
    let sidebar_key = mix_key(root_key, 0x51de_ba20);
    let mut sidebar_desc = RawNodeDesc::container()
        .column()
        .width(Dim::percent(100.0))
        .height(Dim::percent(100.0))
        .padding(Edges::ltrb(12.0, 16.0, 12.0, 16.0))
        .gap(10.0)
        .fill_token(u32::from(Token::NAV_BG.raw()))
        .border(u32::from(Token::DIVIDER.raw()), 1.0);
    sidebar_desc.flex_shrink = 0.0;
    sidebar_desc.min_height = Dim::px(0.0);

    root.container(sidebar_key, sidebar_desc, |sb| {
        let title = config.title_override.unwrap_or(strings.settings_title);
        sb.text_primary(
            mix_key(sidebar_key, 0x1),
            title,
            typography::font_size::TITLE_LARGE,
            typography::weight::SEMIBOLD,
        );

        if registry.search_enabled() {
            sb.unscoped(|ui| {
                ui.text_input(
                    SETTINGS_SEARCH_INPUT_KEY,
                    TextInputDesc::new(Rect::ZERO)
                        .placeholder(strings.search_placeholder)
                        .clearable(true),
                );
            });

            if view_state.search_dropdown_open && !view_state.search_query.trim().is_empty() {
                let hits = SettingsSearchIndex::search(
                    registry,
                    &view_state.search_query,
                    config.locale,
                    config.max_search_results,
                );
                let mut res_desc = RawNodeDesc::container()
                    .column()
                    .width(Dim::percent(100.0))
                    .padding(Edges::all(6.0))
                    .gap(4.0)
                    .radius(typography::geometry::CARD_RADIUS)
                    .fill_token(u32::from(Token::CARD_BG.raw()))
                    .border(u32::from(Token::CARD_BORDER.raw()), 1.0);
                res_desc.flex_shrink = 0.0;

                sb.container(mix_key(sidebar_key, 0x2), res_desc, |list| {
                    if hits.is_empty() {
                        list.text_muted(
                            mix_key(sidebar_key, 0x3),
                            strings.search_no_results,
                            typography::font_size::CAPTION,
                        );
                    } else {
                        for (idx, hit) in hits.iter().enumerate() {
                            let label = format!("{} — {}", hit.title, hit.module_title);
                            let hit_key = encode_action_key(KIND_SEARCH_HIT, idx as u32);
                            let nav_ev = SettingsEvent::ModuleNavigated {
                                module_id: hit.module_id.clone(),
                                subpage_id: hit.subpage_id.clone(),
                            };
                            list.unscoped(|ui| {
                                ui.button_action(
                                    hit_key,
                                    ButtonDesc::list_item(label, false),
                                    nav_ev,
                                );
                            });
                        }
                    }
                });
            }
        }

        let mut nav_scroll_desc = RawNodeDesc::container()
            .column()
            .width(Dim::percent(100.0))
            .gap(2.0);
        nav_scroll_desc.flex_grow = 1.0;
        nav_scroll_desc.min_height = Dim::px(0.0);

        sb.scroll_view_with_persistence(
            view_state.nav_scroll.id,
            nav_scroll_desc,
            true,
            view_state.nav_scroll.persistence.clone(),
            |nav| {
                for (idx, module) in registry.modules().iter().enumerate() {
                    let selected = view_state.active_module == module.id;
                    let item_key = encode_action_key(KIND_NAV_MODULE, idx as u32);
                    let nav_ev = SettingsEvent::ModuleNavigated {
                        module_id: module.id.clone(),
                        subpage_id: None,
                    };
                    nav.unscoped(|ui| {
                        ui.bind_action(item_key, nav_ev);
                        ui.win11_nav_sidebar_item(
                            item_key,
                            Some(module.icon),
                            module.title_for(config.locale),
                            selected,
                        );
                    });
                }
            },
        );
    });
}

/// 渲染右侧居中限宽设置内容面板。
#[allow(clippy::too_many_arguments)]
fn render_content_pane(
    root: &mut ViewBuilder<'_>,
    root_key: u64,
    config: &SettingsViewConfig<'_>,
    state: &SettingsState,
    view_state: &SettingsViewState,
    registry: &SettingsRegistry,
    strings: &SettingsStrings,
    hooks: &mut dyn SettingsRenderHooks,
) {
    let mut scroll_desc = RawNodeDesc::container()
        .column()
        .height(Dim::percent(100.0))
        .padding(Edges::ltrb(
            typography::geometry::PAGE_PADDING,
            24.0,
            typography::geometry::PAGE_PADDING,
            32.0,
        ));
    scroll_desc.flex_grow = 1.0;
    scroll_desc.min_width = Dim::px(0.0);
    scroll_desc.min_height = Dim::px(0.0);

    root.scroll_view_with_persistence(
        view_state.content_scroll.id,
        scroll_desc,
        true,
        view_state.content_scroll.persistence.clone(),
        |scroll| {
            let mut center_desc = RawNodeDesc::container()
                .column()
                .width(Dim::percent(100.0))
                .align(Align::Center);
            center_desc.flex_shrink = 0.0;

            scroll.container(mix_key(root_key, 0xc017_ee11), center_desc, |center| {
                center.readable_column_with_max_width(
                    mix_key(root_key, 0xc017_c010),
                    config.max_content_width,
                    16.0,
                    |col| {
                        render_module_header(col, root_key, config, view_state, registry, strings);

                        match &view_state.active_module {
                            SettingsModuleId::Builtin(builtin) => {
                                match builtin {
                                    BuiltinSettingsModule::Appearance => {
                                        render_appearance_module(
                                            col, root_key, config, state, view_state, strings,
                                        );
                                    }
                                    BuiltinSettingsModule::Background => {
                                        render_background_module(
                                            col, root_key, config, state, view_state, strings,
                                        );
                                    }
                                    BuiltinSettingsModule::Display => {
                                        render_display_module(
                                            col, root_key, state, view_state, strings,
                                        );
                                    }
                                    BuiltinSettingsModule::Language => {
                                        render_language_module(
                                            col, root_key, state, view_state, registry, strings,
                                        );
                                    }
                                    BuiltinSettingsModule::Motion => {
                                        render_motion_module(
                                            col, root_key, state, view_state, strings,
                                        );
                                    }
                                }

                                hooks.render_module_extra(col, *builtin);

                                // 模块底部重置本页默认设置按钮。
                                let reset_key = encode_action_key(
                                    KIND_RESET_MODULE,
                                    builtin_module_index(*builtin),
                                );
                                let reset_ev = SettingsEvent::ResetRequested(Some(*builtin));
                                col.row_start(mix_key(root_key, 0x2e5e_7001), 8.0, |row| {
                                    row.unscoped(|ui| {
                                        ui.button_action(
                                            reset_key,
                                            ButtonDesc::label(strings.reset_module)
                                                .variant(ButtonVariant::Subtle)
                                                .size(ButtonSize::Sm)
                                                .shell_icon(FluentIcon::Refresh),
                                            reset_ev,
                                        );
                                    });
                                });
                            }
                            SettingsModuleId::Custom(custom_id) => {
                                hooks.render_custom_module(
                                    col,
                                    custom_id,
                                    view_state.current_subpage(),
                                );
                            }
                        }
                    },
                );
            });
        },
    );
}

/// 渲染页面标题与面包屑返回头。
fn render_module_header(
    col: &mut ViewBuilder<'_>,
    root_key: u64,
    config: &SettingsViewConfig<'_>,
    view_state: &SettingsViewState,
    registry: &SettingsRegistry,
    strings: &SettingsStrings,
) {
    let active_desc = registry.find_module(&view_state.active_module);
    let module_title = active_desc
        .map(|d| d.title_for(config.locale))
        .unwrap_or_else(|| view_state.active_module.id_str());
    let module_subtitle = active_desc
        .map(|d| d.description_for(config.locale))
        .unwrap_or("");

    let header_key = mix_key(root_key, 0x4ead_0001);
    col.col_stretch(header_key, 4.0, |hdr| {
        if view_state.subpage_stack.is_empty() {
            hdr.text_primary(
                mix_key(header_key, 0x1),
                module_title,
                typography::font_size::PAGE_TITLE,
                typography::weight::SEMIBOLD,
            );
            if !module_subtitle.is_empty() {
                hdr.text_muted(
                    mix_key(header_key, 0x2),
                    module_subtitle,
                    typography::font_size::CAPTION,
                );
            }
        } else {
            hdr.row_start(mix_key(header_key, 0x3), 10.0, |row| {
                let back_key = encode_action_key(KIND_NAV_BACK, 0);
                let prev_subpage = if view_state.subpage_stack.len() >= 2 {
                    Some(view_state.subpage_stack[view_state.subpage_stack.len() - 2].clone())
                } else {
                    None
                };
                let back_ev = SettingsEvent::ModuleNavigated {
                    module_id: view_state.active_module.clone(),
                    subpage_id: prev_subpage,
                };
                row.unscoped(|ui| {
                    ui.button_action(
                        back_key,
                        ButtonDesc::label(strings.back)
                            .variant(ButtonVariant::Subtle)
                            .size(ButtonSize::Sm)
                            .shell_icon(FluentIcon::Back),
                        back_ev,
                    );
                });
                let crumb = format!(
                    "{} > {}",
                    module_title,
                    view_state.subpage_stack.join(" > ")
                );
                row.text_primary(
                    mix_key(header_key, 0x4),
                    crumb,
                    typography::font_size::TITLE_LARGE,
                    typography::weight::SEMIBOLD,
                );
            });
        }
    });
}

/// 构造实时同步当前设置状态的 Win11 桌面与窗口预览卡描述符。
fn build_preview_card(
    config: &SettingsViewConfig<'_>,
    state: &SettingsState,
) -> SettingsPreviewCardDesc {
    let resolved_theme = state.effective_theme_kind(config.system_dark);
    let accent_color = state.resolve_accent_color(config.system_accent);
    SettingsPreviewCardDesc::new(resolved_theme, accent_color)
        .with_background_mode(state.background.mode)
        .with_solid_color(Color::from_hex(state.background.solid_color))
        .with_transparency(state.appearance.transparency_enabled)
        .with_scrim_strength(state.background.clamped_scrim_strength())
}

/// 查找给定浮点数组中与目标值最接近的索引。
fn nearest_preset_index(presets: &[f32], current: f32) -> usize {
    presets
        .iter()
        .enumerate()
        .min_by(|(_, a), (_, b)| (*a - current).abs().total_cmp(&(*b - current).abs()))
        .map_or(0, |(idx, _)| idx)
}

/// 声明式渲染可嵌入式单内置模块设置卡片（供自带外层设置壳的宿主按模块按需嵌入）。
pub fn render_builtin_module_cards(
    col: &mut ViewBuilder<'_>,
    root_key: u64,
    module: BuiltinSettingsModule,
    config: &SettingsViewConfig<'_>,
    state: &SettingsState,
    view_state: &SettingsViewState,
    registry: &SettingsRegistry,
) {
    let strings = SettingsStrings::for_locale(config.locale);
    match module {
        BuiltinSettingsModule::Appearance => {
            render_appearance_module(col, root_key, config, state, view_state, &strings);
        }
        BuiltinSettingsModule::Background => {
            render_background_module(col, root_key, config, state, view_state, &strings);
        }
        BuiltinSettingsModule::Display => {
            render_display_module(col, root_key, state, view_state, &strings);
        }
        BuiltinSettingsModule::Language => {
            render_language_module(col, root_key, state, view_state, registry, &strings);
        }
        BuiltinSettingsModule::Motion => {
            render_motion_module(col, root_key, state, view_state, &strings);
        }
    }
}

/// 渲染「外观与颜色（Appearance）」内置模块（Win11 下拉菜单与可动画折叠色板）。
fn render_appearance_module(
    col: &mut ViewBuilder<'_>,
    root_key: u64,
    config: &SettingsViewConfig<'_>,
    state: &SettingsState,
    view_state: &SettingsViewState,
    strings: &SettingsStrings,
) {
    let mod_key = mix_key(root_key, 0xa99e_a200);
    let hl = |id: &str| view_state.highlighted_item_id.as_deref() == Some(id);
    if config.show_preview_card {
        col.row_start(mix_key(mod_key, 0x0), 0.0, |row| {
            let mut preview_layout = RawNodeDesc::container();
            preview_layout.width = Dim::px(264.0);
            preview_layout.height = Dim::px(148.0);
            preview_layout.max_width = Dim::percent(100.0);
            preview_layout.flex_shrink = 0.0;
            row.add_with_layout(
                mix_key(mod_key, 0x1),
                preview_layout,
                build_preview_card(config, state),
            );
        });
    }

    // 主题模式、透明效果与窗口后景材质拆分为 3 张独立设置卡片（卡间间距对齐 Win11 3px 规范）。
    col.col_stretch(
        mix_key(mod_key, 0x10),
        typography::geometry::SETTINGS_CARD_STACK_GAP,
        |stack| {
            stack.settings_card(mix_key(mod_key, 0x101), |card| {
                card.row_with_icon_highlighted(
                    mix_key(mod_key, 0x11),
                    FluentIcon::Palette,
                    strings.theme_label,
                    strings.theme_description,
                    hl("appearance.theme"),
                    |right, _| {
                        let options = vec![
                            strings.theme_system.to_owned(),
                            strings.theme_light.to_owned(),
                            strings.theme_dark.to_owned(),
                            strings.theme_high_contrast.to_owned(),
                        ];
                        let selected = match state.appearance.theme {
                            ThemePreference::System => 0,
                            ThemePreference::Light => 1,
                            ThemePreference::Dark => 2,
                            ThemePreference::HighContrast => 3,
                        };
                        let mut desc = SelectDesc::new(Rect::ZERO, options);
                        desc.initial_selection = Some(selected);
                        right.unscoped(|ui| {
                            ui.select_action(SETTINGS_SELECT_THEME_KEY, desc, |idx| {
                                let pref = match idx {
                                    1 => ThemePreference::Light,
                                    2 => ThemePreference::Dark,
                                    3 => ThemePreference::HighContrast,
                                    _ => ThemePreference::System,
                                };
                                SettingsEvent::ThemeChanged(pref)
                            });
                        });
                    },
                );
            });

            stack.settings_card(mix_key(mod_key, 0x102), |card| {
                card.row_with_icon_highlighted(
                    mix_key(mod_key, 0x12),
                    FluentIcon::Sparkles,
                    strings.transparency_label,
                    strings.transparency_description,
                    hl("appearance.transparency"),
                    |right, _| {
                        let k = encode_action_key(KIND_TRANSPARENCY, 0);
                        let next = !state.appearance.transparency_enabled;
                        right.unscoped(|ui| {
                            ui.bind_action(k, SettingsEvent::TransparencyChanged(next));
                            ui.switch(
                                k,
                                SwitchDesc::labeled("", state.appearance.transparency_enabled)
                                    .with_state_labels(strings.toggle_on, strings.toggle_off),
                            );
                        });
                    },
                );
            });

            stack.settings_card(mix_key(mod_key, 0x103), |card| {
                card.row_with_icon_highlighted(
                    mix_key(mod_key, 0x13),
                    FluentIcon::Layers,
                    strings.backdrop_label,
                    strings.backdrop_description,
                    hl("appearance.backdrop"),
                    |right, _| {
                        let options = vec![
                            strings.backdrop_mica.to_owned(),
                            strings.backdrop_tabbed.to_owned(),
                            strings.backdrop_acrylic.to_owned(),
                            strings.backdrop_none.to_owned(),
                        ];
                        let selected = match state.appearance.backdrop {
                            BackdropPreferenceKind::Mica => 0,
                            BackdropPreferenceKind::Tabbed => 1,
                            BackdropPreferenceKind::Acrylic => 2,
                            BackdropPreferenceKind::None => 3,
                        };
                        let mut desc = SelectDesc::new(Rect::ZERO, options);
                        desc.initial_selection = Some(selected);
                        right.unscoped(|ui| {
                            ui.select_action(SETTINGS_SELECT_BACKDROP_KEY, desc, |idx| {
                                let kind = match idx {
                                    1 => BackdropPreferenceKind::Tabbed,
                                    2 => BackdropPreferenceKind::Acrylic,
                                    3 => BackdropPreferenceKind::None,
                                    _ => BackdropPreferenceKind::Mica,
                                };
                                SettingsEvent::BackdropChanged(kind)
                            });
                        });
                    },
                );
            });
        },
    );

    // 强调色可动画折叠卡片（遵循 Win11 规范：折叠头内置「跟随系统 / 手动」下拉框，展开体直出响应式 48 色板与自定义 Hex）。
    let accent_expanded = view_state.is_section_expanded("appearance.accent");
    let is_system_accent = matches!(state.appearance.accent_mode, AccentMode::System);
    let accent_summary = match state.appearance.accent_mode {
        AccentMode::System => strings.accent_system.to_owned(),
        AccentMode::Brand(brand) => accent_brand_name(brand).to_owned(),
        AccentMode::Custom(rgb) => format_hex_rgb(rgb),
    };
    let fallback_manual_rgb = match state.appearance.accent_mode {
        AccentMode::Custom(rgb) => rgb,
        _ => state
            .appearance
            .recent_accent_colors
            .first()
            .copied()
            .unwrap_or(super::state::DEFAULT_FALLBACK_ACCENT_RGB),
    };

    col.unscoped(|ui| {
        ui.settings_expander_with_header_control(
            SETTINGS_EXPANDER_ACCENT_KEY,
            Some(FluentIcon::Palette),
            strings.accent_label,
            accent_summary,
            accent_expanded,
            |header_right| {
                let options = vec![
                    strings.accent_system.to_owned(),
                    strings.accent_manual.to_owned(),
                ];
                let mut desc = SelectDesc::new(Rect::ZERO, options);
                desc.initial_selection = Some(if is_system_accent { 0 } else { 1 });
                header_right.unscoped(|u| {
                    u.select_action(SETTINGS_SELECT_ACCENT_MODE_KEY, desc, move |idx| {
                        if idx == 0 {
                            SettingsEvent::AccentModeChanged(AccentMode::System)
                        } else {
                            SettingsEvent::AccentModeChanged(AccentMode::Custom(
                                fallback_manual_rgb,
                            ))
                        }
                    });
                });
            },
            |card| {
                // 最近使用的自定义强调色。
                if !state.appearance.recent_accent_colors.is_empty() {
                    card.custom_row(mix_key(mod_key, 0x23), |row| {
                        row.col_stretch(mix_key(mod_key, 0x230), 8.0, |inner| {
                            inner.text_muted(
                                mix_key(mod_key, 0x231),
                                strings.accent_recent,
                                typography::font_size::CAPTION,
                            );
                            inner.row_wrap(mix_key(mod_key, 0x232), 6.0, |wrap| {
                                for (idx, &rgb) in
                                    state.appearance.recent_accent_colors.iter().enumerate()
                                {
                                    let selected =
                                        state.appearance.accent_mode == AccentMode::Custom(rgb);
                                    let k = encode_action_key(KIND_ACCENT_RECENT, idx as u32);
                                    let ev =
                                        SettingsEvent::AccentModeChanged(AccentMode::Custom(rgb));
                                    wrap.unscoped(|ui| {
                                        ui.bind_action(k, ev);
                                        ui.add(
                                            k,
                                            HexColorSwatchWidget::new(
                                                rgb,
                                                32.0,
                                                selected,
                                                format_hex_rgb(rgb),
                                            ),
                                        );
                                    });
                                }
                            });
                        });
                    });
                }

                // 48 色 Win11 标准强调色板（响应式流式换行，窄屏自动折列、宽屏自然展开）。
                card.custom_row(mix_key(mod_key, 0x25), |row| {
                    row.col_stretch(mix_key(mod_key, 0x250), 8.0, |inner| {
                        inner.row_wrap(mix_key(mod_key, 0x251), 6.0, |wrap| {
                            for (idx, &rgb) in WIN11_ACCENT_PALETTE.iter().enumerate() {
                                let selected =
                                    state.appearance.accent_mode == AccentMode::Custom(rgb);
                                let k = encode_action_key(KIND_ACCENT_PALETTE, idx as u32);
                                let ev = SettingsEvent::AccentModeChanged(AccentMode::Custom(rgb));
                                wrap.unscoped(|ui| {
                                    ui.bind_action(k, ev);
                                    ui.add(
                                        k,
                                        HexColorSwatchWidget::new(
                                            rgb,
                                            32.0,
                                            selected,
                                            format_hex_rgb(rgb),
                                        ),
                                    );
                                });
                            }
                        });
                    });
                });

                // 自定义 #RRGGBB Hex 输入与应用按钮。
                card.row(
                    mix_key(mod_key, 0x26),
                    strings.accent_custom,
                    "#RRGGBB",
                    |right, _| {
                        right.unscoped(|ui| {
                            ui.text_input(
                                SETTINGS_ACCENT_HEX_INPUT_KEY,
                                TextInputDesc::new(Rect::ZERO).placeholder("#0078D4"),
                            );
                            let apply_key = encode_action_key(KIND_ACCENT_HEX_APPLY, 0);
                            let apply_btn = ButtonDesc::label("Apply")
                                .variant(ButtonVariant::Primary)
                                .size(ButtonSize::Sm);
                            if let Some(rgb) = parse_hex_rgb(&view_state.hex_input) {
                                ui.button_action(
                                    apply_key,
                                    apply_btn,
                                    SettingsEvent::AccentModeChanged(AccentMode::Custom(rgb)),
                                );
                            } else {
                                ui.button(apply_key, apply_btn);
                            }
                        });
                    },
                );

                // 标题栏与窗口边框强调色开关。
                card.row_highlighted(
                    mix_key(mod_key, 0x27),
                    strings.accent_title_bar_label,
                    "",
                    hl("appearance.title_bar_accent"),
                    |right, _| {
                        let k = encode_action_key(KIND_TITLE_BAR_ACCENT, 0);
                        let next = !state.appearance.show_accent_on_title_bar;
                        right.unscoped(|ui| {
                            ui.bind_action(k, SettingsEvent::ShowAccentOnTitleBarChanged(next));
                            ui.switch(
                                k,
                                SwitchDesc::labeled("", state.appearance.show_accent_on_title_bar)
                                    .with_state_labels(strings.toggle_on, strings.toggle_off),
                            );
                        });
                    },
                );
            },
        );
    });
}

/// 渲染「背景与材质（Background）」内置模块。
fn render_background_module(
    col: &mut ViewBuilder<'_>,
    root_key: u64,
    config: &SettingsViewConfig<'_>,
    state: &SettingsState,
    view_state: &SettingsViewState,
    strings: &SettingsStrings,
) {
    let mod_key = mix_key(root_key, 0xbac4_0000);
    let hl = |id: &str| view_state.highlighted_item_id.as_deref() == Some(id);
    if config.show_preview_card {
        col.row_start(mix_key(mod_key, 0x0), 0.0, |row| {
            let mut preview_layout = RawNodeDesc::container();
            preview_layout.width = Dim::px(264.0);
            preview_layout.height = Dim::px(148.0);
            preview_layout.max_width = Dim::percent(100.0);
            preview_layout.flex_shrink = 0.0;
            row.add_with_layout(
                mix_key(mod_key, 0x1),
                preview_layout,
                build_preview_card(config, state),
            );
        });
    }

    col.settings_card(mix_key(mod_key, 0x10), |card| {
        card.row_with_icon_highlighted(
            mix_key(mod_key, 0x11),
            FluentIcon::Image,
            strings.background_mode_label,
            "",
            hl("background.mode"),
            |right, _| {
                let options = vec![
                    strings.background_follow_desktop.to_owned(),
                    strings.background_picture.to_owned(),
                    strings.background_solid_color.to_owned(),
                    strings.background_slideshow.to_owned(),
                ];
                let selected = match state.background.mode {
                    BackgroundMode::FollowDesktop => 0,
                    BackgroundMode::Picture => 1,
                    BackgroundMode::SolidColor => 2,
                    BackgroundMode::Slideshow => 3,
                };
                let mut desc = SelectDesc::new(Rect::ZERO, options);
                desc.initial_selection = Some(selected);
                let base_bg = state.background.clone();
                right.unscoped(|ui| {
                    ui.select_action(SETTINGS_SELECT_BG_MODE_KEY, desc, move |idx| {
                        let mut next_bg = base_bg.clone();
                        next_bg.mode = match idx {
                            1 => BackgroundMode::Picture,
                            2 => BackgroundMode::SolidColor,
                            3 => BackgroundMode::Slideshow,
                            _ => BackgroundMode::FollowDesktop,
                        };
                        SettingsEvent::BackgroundChanged(next_bg)
                    });
                });
            },
        );

        match state.background.mode {
            BackgroundMode::FollowDesktop => {
                card.row(
                    mix_key(mod_key, 0x20),
                    strings.background_follow_desktop,
                    "Syncs with desktop wallpaper and Mica / Acrylic backdrop materials",
                    |_, _| {},
                );
                render_scrim_row(
                    card,
                    mix_key(mod_key, 0x21),
                    state,
                    strings,
                    hl("background.scrim"),
                );
            }
            BackgroundMode::Picture => {
                let current_pic = state
                    .background
                    .picture_path
                    .as_deref()
                    .unwrap_or("No picture selected");
                card.row_highlighted(
                    mix_key(mod_key, 0x30),
                    strings.background_picture,
                    current_pic,
                    hl("background.picture"),
                    |right, _| {
                        let k = encode_action_key(KIND_BG_BROWSE_PICTURE, 0);
                        right.unscoped(|ui| {
                            ui.button_action(
                                k,
                                ButtonDesc::label(strings.background_browse_picture)
                                    .variant(ButtonVariant::Primary)
                                    .size(ButtonSize::Sm)
                                    .shell_icon(FluentIcon::FolderOpen),
                                SettingsEvent::BrowsePictureRequested,
                            );
                        });
                    },
                );

                if !state.background.recent_pictures.is_empty() {
                    card.custom_row(mix_key(mod_key, 0x31), |row| {
                        row.row_wrap(mix_key(mod_key, 0x310), 6.0, |wrap| {
                            for (idx, path) in state.background.recent_pictures.iter().enumerate() {
                                let selected =
                                    state.background.picture_path.as_deref() == Some(path.as_str());
                                let k = encode_action_key(KIND_BG_RECENT_PICTURE, idx as u32);
                                let short_name =
                                    path.rsplit(['/', '\\']).next().unwrap_or(path.as_str());
                                let mut next_bg = state.background.clone();
                                next_bg.mode = BackgroundMode::Picture;
                                next_bg.picture_path = Some(path.clone());
                                next_bg.push_recent_picture(path.clone());
                                wrap.unscoped(|ui| {
                                    ui.button_action(
                                        k,
                                        segment_button(short_name, selected),
                                        SettingsEvent::BackgroundChanged(next_bg),
                                    );
                                });
                            }
                        });
                    });
                }

                render_fit_row(
                    card,
                    mix_key(mod_key, 0x32),
                    state,
                    strings,
                    hl("background.fit"),
                );
                render_opacity_row(
                    card,
                    mix_key(mod_key, 0x33),
                    state,
                    strings,
                    hl("background.scrim"),
                );
                render_scrim_row(
                    card,
                    mix_key(mod_key, 0x34),
                    state,
                    strings,
                    hl("background.scrim"),
                );
            }
            BackgroundMode::SolidColor => {
                // 24 色 Win11 纯色背景色板（响应式流式换行，窄屏自动折列、宽屏自然展开）。
                card.custom_row(mix_key(mod_key, 0x40), |row| {
                    row.row_wrap(mix_key(mod_key, 0x400), 6.0, |wrap| {
                        for (idx, &rgb) in WIN11_SOLID_BACKGROUND_PALETTE.iter().enumerate() {
                            let selected = state.background.solid_color == rgb;
                            let k = encode_action_key(KIND_BG_SOLID_PALETTE, idx as u32);
                            let mut next_bg = state.background.clone();
                            next_bg.mode = BackgroundMode::SolidColor;
                            next_bg.solid_color = rgb;
                            wrap.unscoped(|ui| {
                                ui.bind_action(k, SettingsEvent::BackgroundChanged(next_bg));
                                ui.add(
                                    k,
                                    HexColorSwatchWidget::new(
                                        rgb,
                                        32.0,
                                        selected,
                                        format_hex_rgb(rgb),
                                    ),
                                );
                            });
                        }
                    });
                });

                card.row(
                    mix_key(mod_key, 0x41),
                    strings.accent_custom,
                    format_hex_rgb(state.background.solid_color),
                    |right, _| {
                        right.unscoped(|ui| {
                            ui.text_input(
                                SETTINGS_BG_HEX_INPUT_KEY,
                                TextInputDesc::new(Rect::ZERO).placeholder("#202020"),
                            );
                            let apply_key = encode_action_key(KIND_BG_SOLID_HEX_APPLY, 0);
                            let apply_btn = ButtonDesc::label("Apply")
                                .variant(ButtonVariant::Primary)
                                .size(ButtonSize::Sm);
                            if let Some(rgb) = parse_hex_rgb(&view_state.hex_input) {
                                let mut next_bg = state.background.clone();
                                next_bg.mode = BackgroundMode::SolidColor;
                                next_bg.solid_color = rgb;
                                ui.button_action(
                                    apply_key,
                                    apply_btn,
                                    SettingsEvent::BackgroundChanged(next_bg),
                                );
                            } else {
                                ui.button(apply_key, apply_btn);
                            }
                        });
                    },
                );
            }
            BackgroundMode::Slideshow => {
                let current_folder = state
                    .background
                    .slideshow_folder
                    .as_deref()
                    .unwrap_or("No album folder selected");
                card.row(
                    mix_key(mod_key, 0x50),
                    strings.background_slideshow,
                    current_folder,
                    |right, _| {
                        let k = encode_action_key(KIND_BG_BROWSE_FOLDER, 0);
                        right.unscoped(|ui| {
                            ui.button_action(
                                k,
                                ButtonDesc::label(strings.background_browse_folder)
                                    .variant(ButtonVariant::Primary)
                                    .size(ButtonSize::Sm)
                                    .shell_icon(FluentIcon::Folder),
                                SettingsEvent::BrowseSlideshowFolderRequested,
                            );
                        });
                    },
                );

                card.row(
                    mix_key(mod_key, 0x51),
                    strings.background_slideshow_interval_label,
                    "",
                    |right, _| {
                        let options: Vec<String> = SLIDESHOW_INTERVAL_PRESETS
                            .iter()
                            .map(|(_, label)| (*label).to_owned())
                            .collect();
                        let selected = SLIDESHOW_INTERVAL_PRESETS
                            .iter()
                            .position(|(secs, _)| *secs == state.background.slideshow_interval_secs)
                            .unwrap_or(2);
                        let mut desc = SelectDesc::new(Rect::ZERO, options);
                        desc.initial_selection = Some(selected);
                        let base_bg = state.background.clone();
                        right.unscoped(|ui| {
                            ui.select_action(
                                SETTINGS_SELECT_SLIDESHOW_INTERVAL_KEY,
                                desc,
                                move |idx| {
                                    let mut next_bg = base_bg.clone();
                                    if let Some(&(secs, _)) = SLIDESHOW_INTERVAL_PRESETS.get(idx) {
                                        next_bg.slideshow_interval_secs = secs;
                                    }
                                    SettingsEvent::BackgroundChanged(next_bg)
                                },
                            );
                        });
                    },
                );

                card.row(
                    mix_key(mod_key, 0x52),
                    strings.background_slideshow_shuffle_label,
                    "",
                    |right, _| {
                        let k = encode_action_key(KIND_BG_SLIDESHOW_SHUFFLE, 0);
                        let mut next_bg = state.background.clone();
                        next_bg.slideshow_shuffle = !next_bg.slideshow_shuffle;
                        right.unscoped(|ui| {
                            ui.bind_action(k, SettingsEvent::BackgroundChanged(next_bg));
                            ui.switch(
                                k,
                                SwitchDesc::labeled("", state.background.slideshow_shuffle)
                                    .with_state_labels(strings.toggle_on, strings.toggle_off),
                            );
                        });
                    },
                );

                render_fit_row(
                    card,
                    mix_key(mod_key, 0x53),
                    state,
                    strings,
                    hl("background.fit"),
                );
            }
        }
    });
}

/// 渲染背景图片适应模式设置行（Win11 下拉菜单）。
fn render_fit_row(
    card: &mut crate::SettingsCard<'_, '_>,
    row_key: u64,
    state: &SettingsState,
    strings: &SettingsStrings,
    highlighted: bool,
) {
    card.row_highlighted(
        row_key,
        strings.background_fit_label,
        "",
        highlighted,
        |right, _| {
            let options = vec![
                strings.background_fit_fill.to_owned(),
                strings.background_fit_fit.to_owned(),
                strings.background_fit_stretch.to_owned(),
                strings.background_fit_tile.to_owned(),
                strings.background_fit_center.to_owned(),
                strings.background_fit_span.to_owned(),
            ];
            let selected = match state.background.fit {
                BackgroundFit::Fill => 0,
                BackgroundFit::Fit => 1,
                BackgroundFit::Stretch => 2,
                BackgroundFit::Tile => 3,
                BackgroundFit::Center => 4,
                BackgroundFit::Span => 5,
            };
            let mut desc = SelectDesc::new(Rect::ZERO, options);
            desc.initial_selection = Some(selected);
            let base_bg = state.background.clone();
            right.unscoped(|ui| {
                ui.select_action(SETTINGS_SELECT_BG_FIT_KEY, desc, move |idx| {
                    let mut next_bg = base_bg.clone();
                    next_bg.fit = match idx {
                        1 => BackgroundFit::Fit,
                        2 => BackgroundFit::Stretch,
                        3 => BackgroundFit::Tile,
                        4 => BackgroundFit::Center,
                        5 => BackgroundFit::Span,
                        _ => BackgroundFit::Fill,
                    };
                    SettingsEvent::BackgroundChanged(next_bg)
                });
            });
        },
    );
}

/// 渲染背景不透明度预设调节行（Win11 下拉菜单）。
fn render_opacity_row(
    card: &mut crate::SettingsCard<'_, '_>,
    row_key: u64,
    state: &SettingsState,
    strings: &SettingsStrings,
    highlighted: bool,
) {
    let current_pct = (state.background.clamped_opacity() * 100.0).round() as u32;
    card.row_highlighted(
        row_key,
        strings.background_opacity_label,
        format!("{current_pct}%"),
        highlighted,
        |right, _| {
            let options: Vec<String> = BG_OPACITY_PRESETS
                .iter()
                .map(|&v| format!("{}%", (v * 100.0).round() as u32))
                .collect();
            let selected =
                nearest_preset_index(&BG_OPACITY_PRESETS, state.background.clamped_opacity());
            let mut desc = SelectDesc::new(Rect::ZERO, options);
            desc.initial_selection = Some(selected);
            let base_bg = state.background.clone();
            right.unscoped(|ui| {
                ui.select_action(SETTINGS_SELECT_BG_OPACITY_KEY, desc, move |idx| {
                    let mut next_bg = base_bg.clone();
                    if let Some(&val) = BG_OPACITY_PRESETS.get(idx) {
                        next_bg.opacity = val;
                    }
                    SettingsEvent::BackgroundChanged(next_bg)
                });
            });
        },
    );
}

/// 渲染前景可读性薄纱强度预设调节行（Win11 下拉菜单）。
fn render_scrim_row(
    card: &mut crate::SettingsCard<'_, '_>,
    row_key: u64,
    state: &SettingsState,
    strings: &SettingsStrings,
    highlighted: bool,
) {
    let current_pct = (state.background.clamped_scrim_strength() * 100.0).round() as u32;
    card.row_highlighted(
        row_key,
        strings.background_scrim_label,
        format!("{current_pct}%"),
        highlighted,
        |right, _| {
            let options: Vec<String> = BG_SCRIM_PRESETS
                .iter()
                .map(|&v| format!("{}%", (v * 100.0).round() as u32))
                .collect();
            let selected =
                nearest_preset_index(&BG_SCRIM_PRESETS, state.background.clamped_scrim_strength());
            let mut desc = SelectDesc::new(Rect::ZERO, options);
            desc.initial_selection = Some(selected);
            let base_bg = state.background.clone();
            right.unscoped(|ui| {
                ui.select_action(SETTINGS_SELECT_BG_SCRIM_KEY, desc, move |idx| {
                    let mut next_bg = base_bg.clone();
                    if let Some(&val) = BG_SCRIM_PRESETS.get(idx) {
                        next_bg.scrim_strength = val;
                    }
                    SettingsEvent::BackgroundChanged(next_bg)
                });
            });
        },
    );
}

/// 渲染「显示与字体（Display）」内置模块（Win11 下拉菜单，界面缩放严禁使用滑块）。
fn render_display_module(
    col: &mut ViewBuilder<'_>,
    root_key: u64,
    state: &SettingsState,
    view_state: &SettingsViewState,
    strings: &SettingsStrings,
) {
    let mod_key = mix_key(root_key, 0xd159_0000);
    let hl = |id: &str| view_state.highlighted_item_id.as_deref() == Some(id);
    let current_scale = state.display.clamped_ui_scale();
    let scale_pct = (current_scale * 100.0).round() as u32;

    col.settings_card(mix_key(mod_key, 0x10), |card| {
        card.row_with_icon_highlighted(
            mix_key(mod_key, 0x11),
            FluentIcon::Desktop,
            strings.ui_scale_label,
            format!("{scale_pct}%"),
            hl("display.ui_scale"),
            |right, _| {
                let options: Vec<String> = UI_SCALE_DROPDOWN_PRESETS
                    .iter()
                    .map(|&p| format!("{}%", (p * 100.0).round() as u32))
                    .collect();
                let selected = nearest_preset_index(&UI_SCALE_DROPDOWN_PRESETS, current_scale);
                let mut desc = SelectDesc::new(Rect::ZERO, options);
                desc.initial_selection = Some(selected);
                right.unscoped(|ui| {
                    ui.select_action(SETTINGS_SELECT_UI_SCALE_KEY, desc, |idx| {
                        let scale = UI_SCALE_DROPDOWN_PRESETS.get(idx).copied().unwrap_or(1.0);
                        SettingsEvent::UiScaleChanged(scale)
                    });
                });
            },
        );

        card.row_highlighted(
            mix_key(mod_key, 0x12),
            strings.ui_font_label,
            state
                .display
                .font
                .ui_font_family
                .as_deref()
                .unwrap_or(strings.system_default),
            hl("display.ui_font"),
            |right, _| {
                let options: Vec<String> = UI_FONT_PRESETS
                    .iter()
                    .map(|&p| p.unwrap_or(strings.system_default).to_owned())
                    .collect();
                let selected = UI_FONT_PRESETS
                    .iter()
                    .position(|&p| p == state.display.font.ui_font_family.as_deref())
                    .unwrap_or(0);
                let mut desc = SelectDesc::new(Rect::ZERO, options);
                desc.initial_selection = Some(selected);
                let base_font = state.display.font.clone();
                right.unscoped(|ui| {
                    ui.select_action(SETTINGS_SELECT_UI_FONT_KEY, desc, move |idx| {
                        let mut next_font = base_font.clone();
                        next_font.ui_font_family = UI_FONT_PRESETS
                            .get(idx)
                            .copied()
                            .flatten()
                            .map(str::to_owned);
                        SettingsEvent::FontChanged(next_font)
                    });
                });
            },
        );

        card.row_highlighted(
            mix_key(mod_key, 0x13),
            strings.mono_font_label,
            state
                .display
                .font
                .mono_font_family
                .as_deref()
                .unwrap_or(strings.system_default),
            hl("display.mono_font"),
            |right, _| {
                let options: Vec<String> = MONO_FONT_PRESETS
                    .iter()
                    .map(|&p| p.unwrap_or(strings.system_default).to_owned())
                    .collect();
                let selected = MONO_FONT_PRESETS
                    .iter()
                    .position(|&p| p == state.display.font.mono_font_family.as_deref())
                    .unwrap_or(0);
                let mut desc = SelectDesc::new(Rect::ZERO, options);
                desc.initial_selection = Some(selected);
                let base_font = state.display.font.clone();
                right.unscoped(|ui| {
                    ui.select_action(SETTINGS_SELECT_MONO_FONT_KEY, desc, move |idx| {
                        let mut next_font = base_font.clone();
                        next_font.mono_font_family = MONO_FONT_PRESETS
                            .get(idx)
                            .copied()
                            .flatten()
                            .map(str::to_owned);
                        SettingsEvent::FontChanged(next_font)
                    });
                });
            },
        );

        let font_scale = state.display.font.clamped_scale();
        card.row_highlighted(
            mix_key(mod_key, 0x14),
            strings.font_scale_label,
            format!("{font_scale:.2}x"),
            hl("display.font_scale"),
            |right, _| {
                let options: Vec<String> = FONT_SCALE_PRESETS
                    .iter()
                    .map(|&p| format!("{p:.2}x"))
                    .collect();
                let selected = nearest_preset_index(&FONT_SCALE_PRESETS, font_scale);
                let mut desc = SelectDesc::new(Rect::ZERO, options);
                desc.initial_selection = Some(selected);
                let base_font = state.display.font.clone();
                right.unscoped(|ui| {
                    ui.select_action(SETTINGS_SELECT_FONT_SCALE_KEY, desc, move |idx| {
                        let scale = FONT_SCALE_PRESETS.get(idx).copied().unwrap_or(1.0);
                        SettingsEvent::FontChanged(FontSettings {
                            font_scale: scale,
                            ..base_font.clone()
                        })
                    });
                });
            },
        );
    });
}

/// 渲染「语言与区域（Language）」内置模块（Win11 下拉选择框）。
fn render_language_module(
    col: &mut ViewBuilder<'_>,
    root_key: u64,
    state: &SettingsState,
    view_state: &SettingsViewState,
    registry: &SettingsRegistry,
    strings: &SettingsStrings,
) {
    let mod_key = mix_key(root_key, 0x1a19_0000);
    let hl_locale = view_state.highlighted_item_id.as_deref() == Some("language.locale");
    col.settings_card(mix_key(mod_key, 0x10), |card| {
        let locales = registry.locales();
        let options: Vec<String> = locales
            .iter()
            .map(|opt| format!("{} ({})", opt.native_name, opt.tag))
            .collect();
        let selected = locales
            .iter()
            .position(|opt| opt.tag == state.language.locale_tag)
            .unwrap_or(0);
        let tags: Vec<String> = locales.iter().map(|opt| opt.tag.clone()).collect();
        card.row_with_icon_highlighted(
            mix_key(mod_key, 0x11),
            FluentIcon::Globe,
            strings.display_language_label,
            "",
            hl_locale,
            |right, _| {
                let mut desc = SelectDesc::new(Rect::ZERO, options);
                desc.initial_selection = Some(selected);
                right.unscoped(|ui| {
                    ui.select_action(SETTINGS_SELECT_LOCALE_KEY, desc, move |idx| {
                        let tag = tags
                            .get(idx)
                            .cloned()
                            .unwrap_or_else(|| super::state::DEFAULT_LOCALE_TAG.to_owned());
                        SettingsEvent::LocaleChanged(tag)
                    });
                });
            },
        );
    });
}

/// 渲染「动效与辅助（Motion）」内置模块（Win11 下拉菜单 + 开关）。
fn render_motion_module(
    col: &mut ViewBuilder<'_>,
    root_key: u64,
    state: &SettingsState,
    view_state: &SettingsViewState,
    strings: &SettingsStrings,
) {
    let mod_key = mix_key(root_key, 0x0010_7100);
    let hl = |id: &str| view_state.highlighted_item_id.as_deref() == Some(id);
    col.settings_card(mix_key(mod_key, 0x10), |card| {
        card.row_with_icon_highlighted(
            mix_key(mod_key, 0x11),
            FluentIcon::Sparkles,
            strings.animation_speed_label,
            "",
            hl("motion.animation_speed"),
            |right, _| {
                let options: Vec<String> = ANIMATION_SPEED_PRESETS
                    .iter()
                    .map(|&speed| {
                        if speed.abs() < 1e-4 {
                            "0.0x Off".to_owned()
                        } else {
                            format!("{speed:.1}x")
                        }
                    })
                    .collect();
                let selected =
                    nearest_preset_index(&ANIMATION_SPEED_PRESETS, state.motion.animation_speed);
                let mut desc = SelectDesc::new(Rect::ZERO, options);
                desc.initial_selection = Some(selected);
                let base_motion = state.motion.clone();
                right.unscoped(|ui| {
                    ui.select_action(SETTINGS_SELECT_ANIM_SPEED_KEY, desc, move |idx| {
                        let speed = ANIMATION_SPEED_PRESETS.get(idx).copied().unwrap_or(1.0);
                        SettingsEvent::MotionChanged(MotionSettings {
                            animation_speed: speed,
                            ..base_motion.clone()
                        })
                    });
                });
            },
        );

        card.row_highlighted(
            mix_key(mod_key, 0x12),
            strings.reduced_motion_label,
            "",
            hl("motion.reduced_motion"),
            |right, _| {
                let options = vec![
                    strings.reduced_motion_system.to_owned(),
                    strings.reduced_motion_on.to_owned(),
                    strings.reduced_motion_off.to_owned(),
                ];
                let selected = match state.motion.reduced_motion {
                    ReducedMotionMode::FollowSystem => 0,
                    ReducedMotionMode::AlwaysOn => 1,
                    ReducedMotionMode::AlwaysOff => 2,
                };
                let mut desc = SelectDesc::new(Rect::ZERO, options);
                desc.initial_selection = Some(selected);
                let base_motion = state.motion.clone();
                right.unscoped(|ui| {
                    ui.select_action(SETTINGS_SELECT_REDUCED_MOTION_KEY, desc, move |idx| {
                        let mode = match idx {
                            1 => ReducedMotionMode::AlwaysOn,
                            2 => ReducedMotionMode::AlwaysOff,
                            _ => ReducedMotionMode::FollowSystem,
                        };
                        SettingsEvent::MotionChanged(MotionSettings {
                            reduced_motion: mode,
                            ..base_motion.clone()
                        })
                    });
                });
            },
        );

        card.row_highlighted(
            mix_key(mod_key, 0x13),
            strings.smooth_scrolling_label,
            "",
            hl("motion.smooth_scrolling"),
            |right, _| {
                let k = encode_action_key(KIND_SMOOTH_SCROLLING, 0);
                let next_motion = MotionSettings {
                    smooth_scrolling: !state.motion.smooth_scrolling,
                    ..state.motion.clone()
                };
                right.unscoped(|ui| {
                    ui.bind_action(k, SettingsEvent::MotionChanged(next_motion));
                    ui.switch(
                        k,
                        SwitchDesc::labeled("", state.motion.smooth_scrolling)
                            .with_state_labels(strings.toggle_on, strings.toggle_off),
                    );
                });
            },
        );
    });
}

impl<'a> ViewBuilder<'a> {
    /// 声明式挂载完整的 Win11 模块化设置视图。
    pub fn settings_system(
        &mut self,
        key: u64,
        config: &SettingsViewConfig<'_>,
        state: &SettingsState,
        view_state: &mut SettingsViewState,
        registry: &SettingsRegistry,
        hooks: &mut dyn SettingsRenderHooks,
    ) -> NodeId {
        render_settings_view(self, key, config, state, view_state, registry, hooks)
    }

    /// 声明式挂载三态明暗切换按钮（[`ThemeModeToggleDesc`]），点击自动绑定下一主题偏好动作。
    pub fn theme_mode_toggle(
        &mut self,
        key: u64,
        preference: ThemePreference,
        resolved_kind: ThemeKind,
        show_label: bool,
    ) -> NodeId {
        let desc = ThemeModeToggleDesc::new(preference, resolved_kind).with_show_label(show_label);
        self.bind_action(
            key,
            SettingsEvent::ThemeChanged(preference.cycle_three_state()),
        );
        self.add(key, desc)
    }
}

#[cfg(test)]
mod tests {
    use unbound_theme::{
        AccentBrand, BackgroundFit, BackgroundMode, ReducedMotionMode, ThemePreference,
        WIN11_ACCENT_PALETTE, WIN11_SOLID_BACKGROUND_PALETTE,
    };

    use super::{
        KIND_ACCENT_BRAND, KIND_ACCENT_HEX_APPLY, KIND_ACCENT_PALETTE, KIND_ANIM_SPEED_PRESET,
        KIND_BACKDROP, KIND_BG_FIT, KIND_BG_MODE, KIND_BG_SOLID_PALETTE, KIND_LOCALE_SELECT,
        KIND_NAV_MODULE, KIND_REDUCED_MOTION, KIND_RESET_MODULE, KIND_SEARCH_HIT, KIND_THEME_PREF,
        KIND_TRANSPARENCY, KIND_UI_SCALE_PRESET, SettingsActionDecoder, decode_action_key,
        encode_action_key, format_hex_rgb, parse_hex_rgb,
    };
    use crate::settings_system::{
        AccentMode, BackdropPreferenceKind, BuiltinSettingsModule, SettingsEvent, SettingsModuleId,
        SettingsRegistry, SettingsState, SettingsViewState, apply_event,
    };

    #[test]
    fn action_key_round_trips_and_rejects_foreign_keys() {
        let key = encode_action_key(KIND_THEME_PREF, 2);
        assert_eq!(decode_action_key(key), Some((KIND_THEME_PREF, 2)));
        assert_eq!(decode_action_key(0x1234_5678), None);
    }

    #[test]
    fn hex_rgb_parser_accepts_full_and_short_forms() {
        assert_eq!(parse_hex_rgb("#0078D4"), Some(0x00_78D4));
        assert_eq!(parse_hex_rgb("0x202020"), Some(0x20_2020));
        assert_eq!(parse_hex_rgb("#abc"), Some(0xAA_BBCC));
        assert_eq!(parse_hex_rgb("not-a-color"), None);
        assert_eq!(format_hex_rgb(0x00_78D4), "#0078D4");
    }

    #[test]
    fn decoder_maps_core_actions_into_typed_settings_events() {
        let mut state = SettingsState::default();
        let mut view_state = SettingsViewState::new();
        let registry = SettingsRegistry::with_default_modules();

        // 切换主题。
        let ev = SettingsActionDecoder::decode(
            encode_action_key(KIND_THEME_PREF, 2),
            &state,
            &mut view_state,
            &registry,
        );
        assert_eq!(ev, Some(SettingsEvent::ThemeChanged(ThemePreference::Dark)));
        if let Some(ev) = ev {
            apply_event(&mut state, &ev);
        }
        assert_eq!(state.appearance.theme, ThemePreference::Dark);

        // 透明开关与后景材质。
        let ev = SettingsActionDecoder::decode(
            encode_action_key(KIND_TRANSPARENCY, 0),
            &state,
            &mut view_state,
            &registry,
        );
        assert_eq!(ev, Some(SettingsEvent::TransparencyChanged(false)));
        let ev = SettingsActionDecoder::decode(
            encode_action_key(KIND_BACKDROP, 2),
            &state,
            &mut view_state,
            &registry,
        );
        assert_eq!(
            ev,
            Some(SettingsEvent::BackdropChanged(
                BackdropPreferenceKind::Acrylic
            ))
        );

        // 强调色品牌预设、48 色色板与自定义 Hex。
        let ev = SettingsActionDecoder::decode(
            encode_action_key(KIND_ACCENT_BRAND, 1),
            &state,
            &mut view_state,
            &registry,
        );
        assert_eq!(
            ev,
            Some(SettingsEvent::AccentModeChanged(AccentMode::Brand(
                AccentBrand::Indigo
            )))
        );
        let ev = SettingsActionDecoder::decode(
            encode_action_key(KIND_ACCENT_PALETTE, 0),
            &state,
            &mut view_state,
            &registry,
        );
        assert_eq!(
            ev,
            Some(SettingsEvent::AccentModeChanged(AccentMode::Custom(
                WIN11_ACCENT_PALETTE[0]
            )))
        );
        view_state.hex_input = "#112233".to_owned();
        let ev = SettingsActionDecoder::decode(
            encode_action_key(KIND_ACCENT_HEX_APPLY, 0),
            &state,
            &mut view_state,
            &registry,
        );
        assert_eq!(
            ev,
            Some(SettingsEvent::AccentModeChanged(AccentMode::Custom(
                0x11_2233
            )))
        );

        // 背景模式、24 色纯色与契合方式。
        let ev = SettingsActionDecoder::decode(
            encode_action_key(KIND_BG_MODE, 2),
            &state,
            &mut view_state,
            &registry,
        );
        assert!(matches!(
            ev,
            Some(SettingsEvent::BackgroundChanged(ref bg)) if bg.mode == BackgroundMode::SolidColor
        ));
        let ev = SettingsActionDecoder::decode(
            encode_action_key(KIND_BG_SOLID_PALETTE, 2),
            &state,
            &mut view_state,
            &registry,
        );
        assert!(matches!(
            ev,
            Some(SettingsEvent::BackgroundChanged(ref bg))
                if bg.solid_color == WIN11_SOLID_BACKGROUND_PALETTE[2]
        ));
        let ev = SettingsActionDecoder::decode(
            encode_action_key(KIND_BG_FIT, 1),
            &state,
            &mut view_state,
            &registry,
        );
        assert!(matches!(
            ev,
            Some(SettingsEvent::BackgroundChanged(ref bg)) if bg.fit == BackgroundFit::Fit
        ));

        // 缩放、语言、动效与重置。
        assert_eq!(
            SettingsActionDecoder::decode(
                encode_action_key(KIND_UI_SCALE_PRESET, 2),
                &state,
                &mut view_state,
                &registry,
            ),
            Some(SettingsEvent::UiScaleChanged(1.25))
        );
        assert_eq!(
            SettingsActionDecoder::decode(
                encode_action_key(KIND_LOCALE_SELECT, 1),
                &state,
                &mut view_state,
                &registry,
            ),
            Some(SettingsEvent::LocaleChanged("zh-CN".to_owned()))
        );
        assert!(matches!(
            SettingsActionDecoder::decode(
                encode_action_key(KIND_ANIM_SPEED_PRESET, 0),
                &state,
                &mut view_state,
                &registry,
            ),
            Some(SettingsEvent::MotionChanged(ref m)) if m.animation_speed == 0.0
        ));
        assert!(matches!(
            SettingsActionDecoder::decode(
                encode_action_key(KIND_REDUCED_MOTION, 1),
                &state,
                &mut view_state,
                &registry,
            ),
            Some(SettingsEvent::MotionChanged(ref m))
                if m.reduced_motion == ReducedMotionMode::AlwaysOn
        ));
        assert_eq!(
            SettingsActionDecoder::decode(
                encode_action_key(KIND_RESET_MODULE, 0),
                &state,
                &mut view_state,
                &registry,
            ),
            Some(SettingsEvent::ResetRequested(Some(
                BuiltinSettingsModule::Appearance
            )))
        );

        // 模块导航与搜索命中跳转。
        let ev = SettingsActionDecoder::decode(
            encode_action_key(KIND_NAV_MODULE, 3),
            &state,
            &mut view_state,
            &registry,
        );
        assert_eq!(
            ev,
            Some(SettingsEvent::ModuleNavigated {
                module_id: SettingsModuleId::Builtin(BuiltinSettingsModule::Language),
                subpage_id: None,
            })
        );
        view_state.search_query = "mica".to_owned();
        let ev = SettingsActionDecoder::decode(
            encode_action_key(KIND_SEARCH_HIT, 0),
            &state,
            &mut view_state,
            &registry,
        );
        assert_eq!(
            ev,
            Some(SettingsEvent::ModuleNavigated {
                module_id: SettingsModuleId::Builtin(BuiltinSettingsModule::Appearance),
                subpage_id: None,
            })
        );
        assert_eq!(
            view_state.highlighted_item_id.as_deref(),
            Some("appearance.backdrop")
        );
    }
}
