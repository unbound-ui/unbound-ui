//! Win11 Fluent 2 声明式模块化设置视图渲染器与确定性动作解码器。
//!
//! 按职责拆分为：
//! - [`keys`]：确定性动作键编码、预设档位与颜色解析；
//! - [`decoder`]：强类型动作、键盘与重排事件解码器（[`SettingsActionDecoder`]）；
//! - [`header`]：内容区面板、`content_transition_host` 单一转场驱动与固定内容头；
//! - [`overlays`]：搜索联想下拉浮层、颜色预览色块与禁用态交互包装器；
//! - [`builtin_pages`]：既有 8 大内置设置模块页面渲染器与实时预览卡。
//!
//! 严格遵循 ADR-0062 零磁盘 I/O 红线、ADR-0114 全出血单宽侧栏契约与 ADR-0078 四层图标边界。

pub mod builtin_pages;
pub mod declarative;
pub mod decoder;
pub mod header;
pub mod keys;
pub mod overlays;

#[cfg(test)]
mod tests;

use unbound_abi::{Align, Dim, Edges, Justify, NodeFlags, RawNodeDesc};
use unbound_app::i18n::Locale;
use unbound_app::settings::SettingsPage;
use unbound_app::{UiStateScope, ViewBuilder, const_fnv1a_hash, mix_key};
use unbound_asset::AssetId;
use unbound_icons::FluentIcon;
use unbound_input::{FocusScope, RovingOrientation, RovingPolicy, ScopeId, TabNavigationMode};
use unbound_math::{Color, Rect};
use unbound_platform::FramePacingTelemetry;
use unbound_settings_core::{SettingDefinition, SettingsStore};
use unbound_theme::{
    DateTimeParts, SystemDateTimeFormat, ThemeKind, ThemePreference, Token, typography,
};
use unbound_widgets::reorder::{DropPlacement, REORDER_INSERTION_LINE_THICKNESS_DP};
use unbound_widgets::{
    BadgeDesc, BadgeVariant, DividerDesc, InputDropdownDesc, InputDropdownFooter,
    InputDropdownItem, InputDropdownShortcutItem, PersistKey, PreviewBackdropVisual,
    ScrollPersistence, ShellIconDesc, TextInputDesc, ThemeModeToggleDesc, WidgetIcon,
    input_dropdown_row_node,
};
use unbound_world::NodeId;

use crate::event::{
    CONTENT_SCROLL_PERSIST_KEY, FULL_PAGE_SEARCH_SCROLL_PERSIST_KEY, NAV_SCROLL_PERSIST_KEY,
    SettingsEvent, SettingsViewState,
};
use crate::i18n::SettingsStrings;
use crate::module::{
    BuiltinSettingsModule, SettingsModuleDescriptor, SettingsModuleId, SettingsRegistry,
    SidebarEntry, SidebarFooterItem,
};
use crate::reorder::SettingsSidebarReorderOps;
use crate::reorder::{
    SETTINGS_SIDEBAR_CONTEXT_MENU_KEY, SETTINGS_SIDEBAR_RENAME_INPUT_KEY,
    default_sidebar_persist_scope, derive_footer_scope, settings_sidebar_group_key,
    settings_sidebar_user_sep_key,
};
use crate::search::SettingsSearchIndex;

pub use self::builtin_pages::{
    render_settings_preview_card, render_shortcuts_manager_content,
    render_theme_preview_card_selector, shortcut_entry_matches_filters,
};
pub use self::declarative::{
    render_declarative_definitions, render_declarative_module_definitions,
    render_soft_restart_banner, sync_declarative_controls_from_store,
    sync_declarative_inputs_to_store,
};
pub use self::decoder::SettingsActionDecoder;
pub use self::keys::{
    ANIMATION_SPEED_PRESETS, BASE_FRAME_RATE_CAP_PRESETS, BG_BLUR_PRESETS, BG_OPACITY_PRESETS,
    BG_SCRIM_PRESETS, DEFAULT_SETTINGS_MAX_SEARCH_RESULTS, DEFAULT_SETTINGS_SIDEBAR_WIDTH,
    FONT_SCALE_PRESETS, INTERACTIVE_FRAME_RATE_CAP_PRESETS, LOADING_DELAY_UI_STEP_MS,
    MAX_LOADING_DELAY_UI_MS, MONO_FONT_PRESETS, NARROW_SETTINGS_SIDEBAR_WIDTH,
    NETWORK_TIMEOUT_PRESETS, OUTLINE_OUTSET_GAP_PRESETS, OUTLINE_PRIMARY_WIDTH_PRESETS,
    PRESENT_SYNC_MODE_PRESETS, SETTINGS_ACCENT_COLOR_PICKER_KEY, SETTINGS_ACCENT_HEX_INPUT_KEY,
    SETTINGS_BG_HEX_INPUT_KEY, SETTINGS_BG_PICTURE_PICKER_KEY, SETTINGS_BG_SLIDESHOW_PICKER_KEY,
    SETTINGS_BG_VIDEO_PICKER_KEY, SETTINGS_BREADCRUMB_HEADER_KEY, SETTINGS_CORNER_PREVIEW_KEY,
    SETTINGS_DEVTOOLS_OPEN_KEY, SETTINGS_EXPANDER_ACCENT_KEY, SETTINGS_EXPANDER_ANIMATIONS_KEY,
    SETTINGS_EXPANDER_CORNER_KEY, SETTINGS_EXPANDER_FRAME_PACING_KEY,
    SETTINGS_EXPANDER_MANUAL_DOWNLOAD_KEY, SETTINGS_EXPANDER_OUTLINE_FOCUS_KEY,
    SETTINGS_EXPANDER_RELEASE_NOTES_KEY, SETTINGS_HEADER_DIRTY_BADGE_KEY,
    SETTINGS_HEADER_EXPORT_KEY, SETTINGS_HEADER_IMPORT_KEY, SETTINGS_HEADER_RESET_ALL_KEY,
    SETTINGS_HEADER_RESET_PAGE_KEY, SETTINGS_INSTALL_ARTIFACT_APPLY_BATCH_KEY,
    SETTINGS_INSTALL_ARTIFACT_DISCARD_PENDING_KEY, SETTINGS_INSTALL_ARTIFACT_REFRESH_KEY,
    SETTINGS_MIRROR_RULES_LIST_KEY, SETTINGS_MIRROR_UNDO_REMOVE_KEY, SETTINGS_PAGE_TRANSITION_KEY,
    SETTINGS_PROMPT_CLEAR_ALL_KEY, SETTINGS_PROXY_BYPASS_INPUT_KEY, SETTINGS_PROXY_HOST_INPUT_KEY,
    SETTINGS_PROXY_PORT_INPUT_KEY, SETTINGS_RESET_CONFIRM_CANCEL_KEY,
    SETTINGS_RESET_CONFIRM_DIALOG_KEY, SETTINGS_RESET_CONFIRM_OK_KEY, SETTINGS_SEARCH_DROPDOWN_KEY,
    SETTINGS_SEARCH_HIT_COUNT_BADGE_KEY, SETTINGS_SEARCH_INPUT_KEY,
    SETTINGS_SELECT_ACCENT_MODE_KEY, SETTINGS_SELECT_ANIM_SPEED_KEY, SETTINGS_SELECT_BACKDROP_KEY,
    SETTINGS_SELECT_BASE_FRAME_CAP_KEY, SETTINGS_SELECT_BG_BLUR_KEY,
    SETTINGS_SELECT_CLOCK_FORMAT_KEY, SETTINGS_SELECT_CORNER_PRESET_KEY,
    SETTINGS_SELECT_CORNER_SCALE_KEY, SETTINGS_SELECT_DATE_FORMAT_KEY,
    SETTINGS_SELECT_DATE_TIME_REGION_KEY, SETTINGS_SELECT_DEVTOOLS_POLICY_KEY,
    SETTINGS_SELECT_FOCUS_POLICY_KEY, SETTINGS_SELECT_INTERACTIVE_FRAME_CAP_KEY,
    SETTINGS_SELECT_LOCALE_KEY, SETTINGS_SELECT_MIRROR_PRESET_KEY,
    SETTINGS_SELECT_MIRROR_ROUTING_KEY, SETTINGS_SELECT_NETWORK_PROFILE_KEY,
    SETTINGS_SELECT_NETWORK_TIMEOUT_KEY, SETTINGS_SELECT_PRESENT_SYNC_MODE_KEY,
    SETTINGS_SELECT_PROXY_MODE_KEY, SETTINGS_SELECT_PROXY_PROTOCOL_KEY,
    SETTINGS_SELECT_REDUCED_MOTION_KEY, SETTINGS_SELECT_SECONDS_DISPLAY_KEY,
    SETTINGS_SELECT_SURFACE_STYLE_KEY, SETTINGS_SELECT_TAB_WIDTH_MODE_KEY,
    SETTINGS_SELECT_UNFOCUSED_IDLE_FPS_KEY, SETTINGS_SELECT_UPDATE_CHANNEL_KEY,
    SETTINGS_SELECT_WINDOW_CLOSE_KEY, SETTINGS_SIDEBAR_NARROW_WIDTH_BREAKPOINT,
    SETTINGS_SLIDER_BACKDROP_STRENGTH_KEY, SETTINGS_SLIDER_CORNER_N_KEY,
    SETTINGS_SLIDER_LOADING_DELAY_KEY, SETTINGS_SLIDER_OUTLINE_GAP_KEY,
    SETTINGS_SLIDER_OUTLINE_WIDTH_KEY, SETTINGS_SLIDER_TAB_FIXED_WIDTH_KEY,
    SETTINGS_SOFT_RESTART_DETAILS_TOGGLE_KEY, SETTINGS_SOFT_RESTART_DISMISS_APPLIED_KEY,
    SETTINGS_SOFT_RESTART_LATER_KEY, SETTINGS_SOFT_RESTART_NOW_KEY,
    SETTINGS_SOFT_RESTART_REVERT_KEY, SETTINGS_SWITCH_ANIMATIONS_MASTER_KEY,
    SETTINGS_SWITCH_LOW_LATENCY_INTERACTION_KEY, SETTINGS_THEME_CARD_DARK_KEY,
    SETTINGS_THEME_CARD_HIGH_CONTRAST_KEY, SETTINGS_THEME_CARD_LIGHT_KEY,
    SETTINGS_THEME_CARD_SYSTEM_KEY, SETTINGS_UNKNOWN_FIELDS_ACK_KEY,
    SETTINGS_UNKNOWN_FIELDS_DIALOG_KEY, SETTINGS_UPDATE_LOCAL_PACKAGE_PICKER_KEY,
    SETTINGS_UPDATE_LOCAL_SHA256_INPUT_KEY, SLIDESHOW_INTERVAL_PRESETS, TAB_FIXED_WIDTH_UI_STEP_DP,
    UI_FONT_PRESETS, UI_SCALE_DROPDOWN_PRESETS, UI_SCALE_PRESETS, UNFOCUSED_IDLE_FPS_PRESETS,
    declarative_action_key, declarative_control_key, declarative_expander_key,
    declarative_item_card_key, declarative_item_reset_key, declarative_modified_dot_key,
    declarative_number_dec_key, declarative_number_inc_key, declarative_setting_hash,
    declarative_toggle_key, decode_action_key, encode_action_key, format_hex_rgb,
    mirror_rule_key_hash, mirror_rule_section_key, parse_hex_rgb,
    settings_install_artifact_repair_key, settings_install_artifact_toggle_key,
    settings_mirror_rule_expander_key, settings_mirror_rule_expander_key_for_id,
    settings_mirror_rule_hosts_input_key, settings_mirror_rule_mode_select_key,
    settings_mirror_rule_mode_select_key_for_id, settings_mirror_rule_name_input_key,
    settings_mirror_rule_target_input_key, settings_motion_category_speed_key,
    settings_motion_category_toggle_key, settings_prompt_decision_clear_key,
    settings_prompt_decision_select_key,
};
pub use self::overlays::render_overlays;

#[cfg(test)]
pub(crate) use self::builtin_pages::render_builtin_module_cards;

use self::header::{render_content_pane, search_hit_event};
pub(crate) use self::keys::*;
use self::overlays::SettingsSearchDropdownWidget;

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum SettingsSidebarSurface {
    /// 透明侧栏（默认，对齐 Win11 Mica 透明侧栏语义；窄屏抽屉由抽屉自身承载浮层底板）。
    #[default]
    Transparent,
    /// 显式导航底板填充（`Token::NAV_BG`，适合需要与主画布区分层次的宿主）。
    NavBg,
}

/// 设置侧栏模块尾部徽标（克制提示圆点或数字计数徽标）。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum SettingsBadge {
    /// 紧凑提示圆点（默认使用 `Token::ACCENT`，对齐 ADR-0121 克制提醒/可用更新语义）。
    Dot,
    /// 数字计数徽标（`0` 时自动隐藏，超过 `99` 显示 `"99+"`）。
    Count(usize),
}

/// 全局设置搜索结果呈现模式。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum SettingsSearchResultMode {
    /// 仅在搜索框下方展开统一 `InputDropdown` 浮层（默认，保持轻量交互）。
    #[default]
    DropdownOnly,
    /// 同步在搜索框下方展开 `InputDropdown` 浮层，并在右侧主内容区切换为全页搜索结果列表，
    /// 同时在侧栏展示命中计数徽标。
    DropdownAndFullPage,
}

/// 全局设置键盘事件处理结果。
#[derive(Clone, Debug, PartialEq)]
pub enum SettingsKeyOutcome {
    /// 未命中设置搜索快捷键，交由宿主继续默认派发。
    Ignored,
    /// 已被设置搜索消费（如 `ArrowUp`/`ArrowDown` 切换高亮项或 `Esc` 清空搜索）。
    Consumed,
    /// 已通过 `Enter` 激活当前高亮搜索命中项，并产出对应导航事件。
    Event(SettingsEvent),
}

/// 内容区固定 Header 右侧标准操作槽可见性配置（默认启用脏态徽章、导出/导入与本页重置）。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct SettingsHeaderActionsConfig {
    /// 是否在存在未保存变更时展示「Unsaved」提示徽章（默认 `true`）。
    pub show_dirty_badge: bool,
    /// 是否展示「Reset page」本页重置按钮（默认 `true`，仅当前页存在非默认项时启用）。
    pub show_page_reset_button: bool,
    /// 是否展示「Reset all」全部重置按钮（默认 `false`，避免误触；需要时宿主可开启）。
    pub show_reset_all_button: bool,
    /// 是否展示「Export」脱敏导出配置按钮（默认 `true`）。
    pub show_export_button: bool,
    /// 是否展示「Import」导入配置按钮（默认 `true`）。
    pub show_import_button: bool,
}

impl Default for SettingsHeaderActionsConfig {
    fn default() -> Self {
        Self {
            show_dirty_badge: true,
            show_page_reset_button: true,
            show_reset_all_button: false,
            show_export_button: true,
            show_import_button: true,
        }
    }
}

impl SettingsHeaderActionsConfig {
    /// 隐藏全部 Header 右侧标准操作槽项。
    #[must_use]
    pub const fn hidden() -> Self {
        Self {
            show_dirty_badge: false,
            show_page_reset_button: false,
            show_reset_all_button: false,
            show_export_button: false,
            show_import_button: false,
        }
    }

    /// 启用全部 Header 右侧标准操作槽项（含全局全部重置按钮）。
    #[must_use]
    pub const fn all() -> Self {
        Self {
            show_dirty_badge: true,
            show_page_reset_button: true,
            show_reset_all_button: true,
            show_export_button: true,
            show_import_button: true,
        }
    }
}

/// Win11 设置视图渲染配置。
#[derive(Clone, Debug, PartialEq)]
pub struct SettingsViewConfig<'a> {
    /// 是否渲染内置左侧导航栏（默认 `true`；若宿主已自带 `NavigationView` 可设为 `false`）。
    pub show_sidebar: bool,
    /// 左侧导航栏背景材质模式（默认 [`SettingsSidebarSurface::Transparent`]）。
    pub sidebar_surface: SettingsSidebarSurface,
    /// 是否在外观与背景模块顶部渲染紧凑实时预览卡（默认 `true`）。
    pub show_preview_card: bool,
    /// 是否在完整设置视图中将外观/背景页顶部预览卡固定常驻于滚动区上方（默认 `false`，随正文滚动）。
    pub sticky_preview_card: bool,
    /// 顶部预览卡底层真实壁纸/图片/共享视频表面句柄（默认回退至解析矢量渐变）。
    pub preview_backdrop_visual: PreviewBackdropVisual,
    /// 顶部预览卡微型窗口可选预模糊底板图像资源。
    pub preview_blurred_backdrop_asset: Option<AssetId>,
    /// 当前界面显示语言。
    pub locale: Locale,
    /// 当前操作系统是否处于深色模式（用于实时解析 `ThemePreference::System`）。
    pub system_dark: bool,
    /// 可选操作系统强调色（用于实时解析 `AccentMode::System`）。
    pub system_accent: Option<Color>,
    /// 只读操作系统透明效果策略（`false` 时顶部预览卡同步展示纯色降级效果，并禁用依赖透明的后景材质选项）。
    pub system_transparency_enabled: bool,
    /// 当前平台是否支持系统窗口后景材质（默认 `true`；为 `false` 时禁用云母/标签云母/亚克力选项）。
    pub supports_window_backdrop: bool,
    /// 右侧居中阅读列最大宽度（默认 `1000.0`）。
    pub max_content_width: f32,
    /// 宽屏左侧导航栏宽度（默认 `260.0`；视口 `< 760px` 自动收敛至不超过 `240.0`）。
    pub sidebar_width: f32,
    /// 搜索联想结果最大展示条数（默认 `8`）。
    pub max_search_results: usize,
    /// 全局搜索结果呈现模式（默认 [`SettingsSearchResultMode::DropdownOnly`]）。
    pub search_result_mode: SettingsSearchResultMode,
    /// 是否在搜索 `InputDropdown` 浮层底部展示快捷键提示栏（默认 `true`）。
    pub show_search_shortcut_footer: bool,
    /// 可选覆盖侧栏顶部主标题。
    pub title_override: Option<&'a str>,
    /// 宿主是否支持托盘/主窗口关闭行为策略（默认 `false`；仅声明支持时展示「关闭主窗口行为」行）。
    pub supports_window_close_policy: bool,
    /// 可选滚动持久化命名空间前缀（ADR-0062；`None` 时兼容既有持久化键）。
    pub scroll_persist_prefix: Option<&'a str>,
    /// 是否在内置模块底部渲染「重置本页默认设置」按钮（默认 `true`）。
    pub show_reset_button: bool,
    /// 可选自定义设置文案表覆写（用于注入额外 BCP-47 语种或业务定制文案；`None` 时按 `locale` 使用内置表）。
    pub strings_override: Option<&'a SettingsStrings>,
    /// 可选操作系统减弱动态效果标志覆写（`None` 时实时读取 `unbound_platform::prefers_reduced_motion()`）。
    pub system_reduced_motion: Option<bool>,
    /// 是否允许设置侧边栏用户跨区拖拽排序、自定义分隔线与单层可折叠分组（默认 `true`，ADR-0125）。
    pub allow_sidebar_reorder: bool,
    /// 设置侧边栏排序布局的持久化作用域与确定性 `PersistKey`（`None` 时默认 `Persistent("settings/sidebar/layout")`）。
    pub sidebar_reorder_scope: Option<UiStateScope>,
    /// 是否允许网络模块 `MirrorRule` 列表拖拽排序与键盘重排（默认 `true`）。
    pub allow_mirror_rule_reorder: bool,
    /// 可选日期与时间实时预览确定性注入时间点（`None` 时读取当前本地系统时间；无头测试传入固定时间确保 100% 确定）。
    pub preview_date_time: Option<DateTimeParts>,
    /// 可选操作系统日期时间格式快照（`None` 时优先复用已初始化全局快照，否则实时探测操作系统快照）。
    pub system_date_time_format: Option<SystemDateTimeFormat>,
    /// 可选实时帧率节拍遥测快照（建议透传 `ctx.frame_pacing_telemetry()`；`None` 时按 60 Hz 兜底展示）。
    pub frame_pacing_telemetry: Option<FramePacingTelemetry>,
    /// 可选显示管线是否支持 `Immediate` 立即呈现模式（`Some(false)` 时禁用「低延迟（允许撕裂）」选项）。
    pub supports_immediate_present: Option<bool>,
    /// 内容区固定 Header 右侧标准操作槽可见性配置（默认启用标准槽位）。
    pub header_actions: SettingsHeaderActionsConfig,
}

impl Default for SettingsViewConfig<'_> {
    fn default() -> Self {
        Self {
            show_sidebar: true,
            sidebar_surface: SettingsSidebarSurface::Transparent,
            show_preview_card: true,
            sticky_preview_card: false,
            preview_backdrop_visual: PreviewBackdropVisual::None,
            preview_blurred_backdrop_asset: None,
            locale: Locale::EnUs,
            system_dark: true,
            system_accent: None,
            system_transparency_enabled: true,
            supports_window_backdrop: true,
            max_content_width: typography::geometry::READABLE_FORM_MAX_WIDTH,
            sidebar_width: DEFAULT_SETTINGS_SIDEBAR_WIDTH,
            max_search_results: DEFAULT_SETTINGS_MAX_SEARCH_RESULTS,
            search_result_mode: SettingsSearchResultMode::DropdownOnly,
            show_search_shortcut_footer: true,
            title_override: None,
            supports_window_close_policy: false,
            scroll_persist_prefix: None,
            show_reset_button: true,
            strings_override: None,
            system_reduced_motion: None,
            allow_sidebar_reorder: true,
            sidebar_reorder_scope: None,
            allow_mirror_rule_reorder: true,
            preview_date_time: None,
            system_date_time_format: None,
            frame_pacing_telemetry: None,
            supports_immediate_present: None,
            header_actions: SettingsHeaderActionsConfig::default(),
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

    /// 配置左侧导航栏背景材质模式（`Transparent` 或 `NavBg`）。
    #[must_use]
    pub const fn with_sidebar_surface(mut self, surface: SettingsSidebarSurface) -> Self {
        self.sidebar_surface = surface;
        self
    }

    /// 控制是否在外观与背景模块顶部显示紧凑实时预览卡。
    #[must_use]
    pub const fn with_preview_card(mut self, show_preview_card: bool) -> Self {
        self.show_preview_card = show_preview_card;
        self
    }

    /// 控制是否将外观与背景页顶部预览卡固定吸顶于滚动内容区上方。
    #[must_use]
    pub const fn with_sticky_preview_card(mut self, sticky_preview_card: bool) -> Self {
        self.sticky_preview_card = sticky_preview_card;
        self
    }

    /// 注入顶部预览卡底层真实壁纸、自定义图片或共享视频表面句柄。
    #[must_use]
    pub const fn with_preview_backdrop_visual(mut self, visual: PreviewBackdropVisual) -> Self {
        self.preview_backdrop_visual = visual;
        self
    }

    /// 注入顶部预览卡微型窗口可选预模糊底板图像资源。
    #[must_use]
    pub const fn with_preview_blurred_backdrop_asset(mut self, asset: Option<AssetId>) -> Self {
        self.preview_blurred_backdrop_asset = asset;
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

    /// 设置只读操作系统透明效果策略（供预览卡同步降级展示）。
    #[must_use]
    pub const fn with_system_transparency(mut self, enabled: bool) -> Self {
        self.system_transparency_enabled = enabled;
        self
    }

    /// 覆写操作系统减弱动态效果标志（用于无头测试或宿主手动注入）。
    #[must_use]
    pub const fn with_system_reduced_motion(mut self, enabled: bool) -> Self {
        self.system_reduced_motion = Some(enabled);
        self
    }

    /// 注入日期与时间实时预览卡使用的确定性时间点（用于无头测试与视觉快照回归）。
    #[must_use]
    pub const fn with_preview_date_time(mut self, preview_date_time: DateTimeParts) -> Self {
        self.preview_date_time = Some(preview_date_time);
        self
    }

    /// 注入实时帧率节拍遥测快照（通常来自 `AppContext::frame_pacing_telemetry()`）。
    #[must_use]
    pub const fn with_frame_pacing_telemetry(
        mut self,
        telemetry: Option<FramePacingTelemetry>,
    ) -> Self {
        self.frame_pacing_telemetry = telemetry;
        self
    }

    /// 设置当前平台是否支持窗口后景材质（`false` 时禁用云母/标签云母/亚克力选项并附原因提示）。
    #[must_use]
    pub const fn with_supports_window_backdrop(mut self, supported: bool) -> Self {
        self.supports_window_backdrop = supported;
        self
    }

    /// 设置当前显示管线是否支持 `Immediate` 呈现模式（`Some(false)` 时禁用低延迟允许撕裂选项）。
    #[must_use]
    pub const fn with_supports_immediate_present(mut self, supported: Option<bool>) -> Self {
        self.supports_immediate_present = supported;
        self
    }

    /// 注入操作系统日期时间格式快照（用于与 `AppContext::system_date_time_format()` 保持单一事实源或无头测试）。
    #[must_use]
    pub fn with_system_date_time_format(
        mut self,
        system_date_time_format: SystemDateTimeFormat,
    ) -> Self {
        self.system_date_time_format = Some(system_date_time_format);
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

    /// 设置宽屏左侧导航栏宽度。
    #[must_use]
    pub fn with_sidebar_width(mut self, width: f32) -> Self {
        self.sidebar_width = if width.is_finite() && width > 0.0 {
            width
        } else {
            DEFAULT_SETTINGS_SIDEBAR_WIDTH
        };
        self
    }

    /// 根据当前视口宽度解析响应式侧边栏宽度：
    /// 宽屏保持 [`Self::sidebar_width`]（默认 `260px`），`< 760px` 自动收敛至不超过 `240px`。
    #[must_use]
    pub fn resolved_sidebar_width(&self, viewport_width: f32) -> f32 {
        let base = if self.sidebar_width.is_finite() && self.sidebar_width > 0.0 {
            self.sidebar_width
        } else {
            DEFAULT_SETTINGS_SIDEBAR_WIDTH
        };
        if viewport_width.is_finite() && viewport_width < SETTINGS_SIDEBAR_NARROW_WIDTH_BREAKPOINT {
            base.min(NARROW_SETTINGS_SIDEBAR_WIDTH)
        } else {
            base
        }
    }

    /// 设置全局搜索联想最大结果条数。
    #[must_use]
    pub const fn with_max_search_results(mut self, max_results: usize) -> Self {
        self.max_search_results = max_results;
        self
    }

    /// 配置全局搜索结果呈现模式（`DropdownOnly` 或 `DropdownAndFullPage`）。
    #[must_use]
    pub const fn with_search_result_mode(mut self, mode: SettingsSearchResultMode) -> Self {
        self.search_result_mode = mode;
        self
    }

    /// 控制搜索 `InputDropdown` 浮层底部是否展示快捷键提示栏（默认 `true`）。
    #[must_use]
    pub const fn with_search_shortcut_footer(mut self, show: bool) -> Self {
        self.show_search_shortcut_footer = show;
        self
    }

    /// 覆盖侧边栏顶部主标题文本。
    #[must_use]
    pub const fn with_title(mut self, title: Option<&'a str>) -> Self {
        self.title_override = title;
        self
    }

    /// 声明宿主是否支持托盘/主窗口关闭行为策略（默认 `false`）。
    #[must_use]
    pub const fn with_window_close_policy(mut self, supported: bool) -> Self {
        self.supports_window_close_policy = supported;
        self
    }

    /// 配置滚动持久化命名空间前缀（ADR-0062；`None` 或空白时保持默认兼容键）。
    #[must_use]
    pub const fn with_scroll_persist_prefix(mut self, prefix: Option<&'a str>) -> Self {
        self.scroll_persist_prefix = prefix;
        self
    }

    /// 控制内置设置模块底部是否渲染「重置本页默认设置」按钮（默认 `true`）。
    #[must_use]
    pub const fn with_reset_button(mut self, show_reset_button: bool) -> Self {
        self.show_reset_button = show_reset_button;
        self
    }

    /// 配置内容区固定 Header 右侧标准操作槽可见性。
    #[must_use]
    pub const fn with_header_actions(
        mut self,
        header_actions: SettingsHeaderActionsConfig,
    ) -> Self {
        self.header_actions = header_actions;
        self
    }

    /// 控制是否允许设置侧边栏用户拖拽排序、自定义分隔线与单层可折叠分组（默认 `true`；传 `false` 关闭逃生舱）。
    #[must_use]
    pub const fn with_allow_sidebar_reorder(mut self, allow: bool) -> Self {
        self.allow_sidebar_reorder = allow;
        self
    }

    /// [`Self::with_allow_sidebar_reorder`] 的简洁别名，与通用列表 `allow_reorder` 命名对齐。
    #[must_use]
    pub const fn with_allow_reorder(mut self, allow: bool) -> Self {
        self.allow_sidebar_reorder = allow;
        self
    }

    /// 显式覆写侧边栏排序布局的持久化作用域（支持 `Persistent(PersistKey)`、`Session` 或 `Ephemeral`）。
    #[must_use]
    pub fn with_sidebar_reorder_scope(mut self, scope: UiStateScope) -> Self {
        self.sidebar_reorder_scope = Some(scope);
        self
    }

    /// 显式覆写侧边栏排序布局的持久化 `PersistKey`（等价于 `UiStateScope::Persistent(key)`）。
    #[must_use]
    pub fn with_sidebar_persist_key(mut self, key: impl Into<PersistKey>) -> Self {
        self.sidebar_reorder_scope = Some(UiStateScope::Persistent(key.into()));
        self
    }

    /// 控制是否允许网络设置页 `MirrorRule` 列表拖拽排序与键盘重排（默认 `true`）。
    #[must_use]
    pub const fn with_allow_mirror_rule_reorder(mut self, allow: bool) -> Self {
        self.allow_mirror_rule_reorder = allow;
        self
    }

    /// 解析当前生效的侧边栏主滚动区排序布局持久化作用域（默认 `Persistent("settings/sidebar/layout")`）。
    #[must_use]
    pub fn resolved_sidebar_reorder_scope(&self) -> UiStateScope {
        self.sidebar_reorder_scope
            .clone()
            .unwrap_or_else(|| default_sidebar_persist_scope(self.scroll_persist_prefix))
    }

    /// 解析当前生效的侧边栏固定底栏排序布局持久化作用域。
    #[must_use]
    pub fn resolved_sidebar_footer_reorder_scope(&self) -> UiStateScope {
        derive_footer_scope(&self.resolved_sidebar_reorder_scope())
    }

    /// 返回当前生效的左侧导航滚动区持久化策略（支持可选命名空间前缀，默认兼容既有键）。
    #[must_use]
    pub fn nav_scroll_persistence(&self) -> ScrollPersistence {
        ScrollPersistence::Persist(PersistKey::new(
            self.prefixed_scroll_key(NAV_SCROLL_PERSIST_KEY),
        ))
    }

    /// 返回当前生效的主内容滚动区持久化策略（支持可选命名空间前缀，默认兼容既有键）。
    #[must_use]
    pub fn content_scroll_persistence(&self) -> ScrollPersistence {
        ScrollPersistence::Persist(PersistKey::new(
            self.prefixed_scroll_key(CONTENT_SCROLL_PERSIST_KEY),
        ))
    }

    /// 返回当前生效的全页搜索结果滚动区持久化策略（ADR-0062；支持可选命名空间前缀）。
    #[must_use]
    pub fn search_results_scroll_persistence(&self) -> ScrollPersistence {
        ScrollPersistence::Persist(PersistKey::new(
            self.prefixed_scroll_key(FULL_PAGE_SEARCH_SCROLL_PERSIST_KEY),
        ))
    }

    /// 解析带可选命名空间前缀的滚动持久化键名。
    fn prefixed_scroll_key(&self, base_key: &str) -> String {
        match self.scroll_persist_prefix.map(str::trim) {
            Some(prefix) if !prefix.is_empty() => format!("{prefix}.{base_key}"),
            _ => base_key.to_owned(),
        }
    }

    /// 解析当前渲染使用的滚动区节点 ID 与持久化策略：
    /// 未配置前缀时沿用 `view_state` 中的原始 ID 与策略，配置非空前缀时生成隔离命名空间键与稳定 ID。
    fn resolve_scroll_target(
        &self,
        fallback_id: u64,
        fallback_persistence: &ScrollPersistence,
        base_key: &str,
    ) -> (u64, ScrollPersistence) {
        match self.scroll_persist_prefix.map(str::trim) {
            Some(prefix) if !prefix.is_empty() => {
                let namespaced = format!("{prefix}.{base_key}");
                let id = const_fnv1a_hash(&namespaced, 0, 0);
                (id, ScrollPersistence::Persist(PersistKey::new(namespaced)))
            }
            _ => (fallback_id, fallback_persistence.clone()),
        }
    }

    /// 覆写设置中心界面文案表（支持任意额外 BCP-47 语种或业务文案定制）。
    #[must_use]
    pub const fn with_strings_override(mut self, strings: &'a SettingsStrings) -> Self {
        self.strings_override = Some(strings);
        self
    }

    /// 解析当前生效的设置文案表（优先使用 [`Self::strings_override`]，否则按 [`Self::locale`] 返回内置表）。
    #[must_use]
    pub const fn resolved_strings(&self) -> SettingsStrings {
        match self.strings_override {
            Some(custom) => *custom,
            None => SettingsStrings::for_locale(self.locale),
        }
    }
}

/// 宿主向内置模块或复合模块挂载强类型设置分节或卡片组的对称结构化语义扩展插槽。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum SettingsExtensionSlot<'a> {
    /// 紧随指定内置模块主选项区之后的扩展选项位点。
    ModuleExtraOptions(BuiltinSettingsModule),
    /// 指定内置模块底部的扩展区块位点。
    ModuleFooterSections(BuiltinSettingsModule),
    /// 复合模块整体末尾的扩展区块位点（附带复合模块稳定字符串 ID）。
    CompositeFooterSections(&'a str),
}

/// 宿主自定义模块、顶部横幅、结构化插槽、顶层浮层、子页接管与侧栏徽标渲染钩子契约。
pub trait SettingsRenderHooks {
    /// 向固定于内容区顶部、滚动区之外的全局横幅或暂存提交栏位点注入宿主专属内容。
    fn render_top_banner(&mut self, _view: &mut ViewBuilder<'_>, _store: &SettingsStore) {}

    /// 向内置模块或复合模块指定语义扩展插槽注入强类型 [`SettingsPage`] 设置分节或卡片组。
    fn render_slot(
        &mut self,
        _page: &mut SettingsPage<'_, '_>,
        _slot: SettingsExtensionSlot<'_>,
        _store: &SettingsStore,
    ) {
    }

    /// 渲染宿主通过 [`SettingsRegistry::register_module`] 注册的自定义业务模块。
    fn render_custom_module(
        &mut self,
        _page: &mut SettingsPage<'_, '_>,
        _custom_id: &str,
        _subpage: Option<&str>,
        _store: &SettingsStore,
    ) {
    }

    /// 渲染于 `settings_page_scaffold` 之外的顶层非裁切模态弹窗或浮层。
    fn render_overlays(
        &mut self,
        _view: &mut ViewBuilder<'_>,
        _store: &SettingsStore,
        _view_state: &SettingsViewState,
    ) {
    }

    /// 解析含动态参数的子页面本地化面包屑标题；返回 `None` 时回退显示原始 `subpage_id`。
    fn subpage_title(
        &self,
        _module_id: &SettingsModuleId,
        _subpage_id: &str,
        _locale: Locale,
    ) -> Option<String> {
        None
    }

    /// 接管任意内置、复合或自定义模块的子页面内容渲染。
    ///
    /// 返回 `true` 表示宿主已接管并完成该子页面渲染；返回 `false` 时回退至默认模块渲染流程。
    fn render_subpage(
        &mut self,
        _page: &mut SettingsPage<'_, '_>,
        _module_id: &SettingsModuleId,
        _subpage_id: &str,
        _store: &SettingsStore,
    ) -> bool {
        false
    }

    /// 返回指定侧栏模块尾部展示的徽标（提示圆点或数字计数）；返回 `None` 表示无徽标。
    fn module_badge(&self, _module_id: &SettingsModuleId) -> Option<SettingsBadge> {
        None
    }

    /// 渲染声明式 [`ControlSpec::Custom`] 设置项的宿主自定义控件；返回 `true` 表示宿主已接管渲染。
    fn render_declarative_control(
        &mut self,
        _view: &mut ViewBuilder<'_>,
        _definition: &SettingDefinition,
        _widget_id: &str,
        _store: &SettingsStore,
    ) -> bool {
        false
    }
}

/// 零样板默认扩展钩子（不追加任何自定义内容）。
#[derive(Copy, Clone, Debug, Default)]
pub struct NoopSettingsHooks;

impl SettingsRenderHooks for NoopSettingsHooks {}

/// 渲染完整的 Win11 声明式设置视图（可选响应式左侧栏 + 右侧居中限宽阅读列 + 脚手架外顶层浮层）。
pub fn render_settings_view(
    view: &mut ViewBuilder<'_>,
    key: u64,
    config: &SettingsViewConfig<'_>,
    store: &SettingsStore,
    view_state: &mut SettingsViewState,
    registry: &SettingsRegistry,
    hooks: &mut dyn SettingsRenderHooks,
) -> NodeId {
    let strings = config.resolved_strings();
    let resolved_active =
        registry.resolve_visible_active_module(&view_state.active_module, Some(view_state));
    if resolved_active != view_state.active_module {
        view_state.navigate_to(resolved_active, None);
    }
    if view.overlays().is_dismissed(SETTINGS_NAV_DRAWER_SCRIM_KEY) {
        view_state.nav_drawer_open = false;
    }
    if config.allow_sidebar_reorder || config.allow_mirror_rule_reorder {
        let proj = registry.project_sidebar_with_overlay_for_state(
            config.locale,
            view_state,
            view_state.sidebar_reorder.cached_main_overlay.as_ref(),
            view_state.sidebar_reorder.cached_footer_overlay.as_ref(),
            strings.sidebar_reorder_default_group_title,
        );
        view_state.sidebar_reorder.last_item_rects.clear();
        for entry in &proj.entries {
            match entry {
                SidebarEntry::Item { module_index, .. } => {
                    let k = encode_action_key(KIND_NAV_MODULE, *module_index as u32);
                    if let Some(r) = view.widget_rect(k) {
                        view_state.sidebar_reorder.last_item_rects.insert(k, r);
                    }
                }
                SidebarEntry::CollapsibleGroup { id, children, .. } => {
                    let gk = settings_sidebar_group_key(id);
                    if let Some(r) = view.widget_rect(gk) {
                        view_state.sidebar_reorder.last_item_rects.insert(gk, r);
                    }
                    for child in children {
                        if let SidebarEntry::Item { module_index, .. } = child {
                            let ck = encode_action_key(KIND_NAV_MODULE, *module_index as u32);
                            if let Some(r) = view.widget_rect(ck) {
                                view_state.sidebar_reorder.last_item_rects.insert(ck, r);
                            }
                        }
                    }
                }
                SidebarEntry::UserSeparator { id } => {
                    let sk = settings_sidebar_user_sep_key(id);
                    if let Some(r) = view.widget_rect(sk) {
                        view_state.sidebar_reorder.last_item_rects.insert(sk, r);
                    }
                }
                SidebarEntry::Header { .. } | SidebarEntry::Separator => {}
            }
        }
        for item in &proj.footer_items {
            let k = encode_action_key(KIND_NAV_MODULE, item.module_index as u32);
            if let Some(r) = view.widget_rect(k) {
                view_state.sidebar_reorder.last_item_rects.insert(k, r);
            }
        }
        for (idx, rule) in view_state.network_draft.mirror_rules.iter().enumerate() {
            let mk_id = settings_mirror_rule_expander_key_for_id(&rule.id);
            let mk_idx = settings_mirror_rule_expander_key(idx);
            if let Some(r) = view.widget_rect(mk_id).or_else(|| view.widget_rect(mk_idx)) {
                view_state.sidebar_reorder.last_item_rects.insert(mk_id, r);
                view_state.sidebar_reorder.last_item_rects.insert(mk_idx, r);
            }
        }
    }

    let root_node = if config.show_sidebar {
        let drawer_open = view_state.nav_drawer_open;
        let view_state_ref: &SettingsViewState = view_state;
        let effective_sidebar_width = config.resolved_sidebar_width(view.viewport_rect().size.x);
        let module_badges: Vec<Option<SettingsBadge>> = registry
            .modules()
            .iter()
            .map(|module| hooks.module_badge(&module.id))
            .collect();
        view.settings_page_scaffold(
            key,
            effective_sidebar_width,
            drawer_open,
            SETTINGS_NAV_DRAWER_TOGGLE_KEY,
            SETTINGS_NAV_DRAWER_SCRIM_KEY,
            |sb| {
                render_sidebar(
                    sb,
                    key,
                    config,
                    store,
                    view_state_ref,
                    registry,
                    &strings,
                    &module_badges,
                );
            },
            |content| {
                render_content_pane(
                    content,
                    key,
                    config,
                    store,
                    view_state_ref,
                    registry,
                    &strings,
                    hooks,
                );
            },
        )
    } else {
        let mut root_desc = RawNodeDesc::container()
            .row()
            .width(Dim::percent(100.0))
            .height(Dim::percent(100.0))
            .gap(0.0);
        root_desc.min_width = Dim::px(0.0);
        root_desc.min_height = Dim::px(0.0);

        let view_state_ref: &SettingsViewState = view_state;
        view.container(key, root_desc, |root| {
            render_content_pane(
                root,
                key,
                config,
                store,
                view_state_ref,
                registry,
                &strings,
                hooks,
            );
        })
    };

    // 在 `settings_page_scaffold` 容器之外渲染内置标准弹窗（未知字段提示、重置确认）与宿主顶层浮层。
    overlays::render_overlays(view, store, view_state, config);
    hooks.render_overlays(view, store, view_state);
    root_node
}

/// 渲染侧栏导航模块项尾部徽标（克制提示圆点或数字计数徽标）。
fn render_sidebar_module_badge(ui: &mut ViewBuilder<'_>, item_key: u64, badge: SettingsBadge) {
    match badge {
        SettingsBadge::Dot => {
            let mut dot_desc = RawNodeDesc::container()
                .width(Dim::px(8.0))
                .height(Dim::px(8.0))
                .radius(4.0)
                .fill_token(u32::from(Token::ACCENT.raw()));
            dot_desc.flex_shrink = 0.0;
            ui.container(mix_key(item_key, 0xbad9_0001), dot_desc, |_| {});
        }
        SettingsBadge::Count(count) if count > 0 => {
            let text = if count > 99 {
                "99+".to_owned()
            } else {
                count.to_string()
            };
            ui.badge(
                mix_key(item_key, 0xbad9_0002),
                BadgeDesc::new(Rect::ZERO, text).variant(BadgeVariant::Primary),
            );
        }
        SettingsBadge::Count(_) => {}
    }
}

/// 渲染单个侧栏模块导航项（绑定 `KIND_NAV_MODULE` 动作键与尾部徽标）。
fn render_sidebar_nav_item(
    list: &mut ViewBuilder<'_>,
    module_index: usize,
    module: &SettingsModuleDescriptor,
    config: &SettingsViewConfig<'_>,
    view_state: &SettingsViewState,
    module_badges: &[Option<SettingsBadge>],
) {
    let selected = view_state.active_module == module.id;
    let item_key = encode_action_key(KIND_NAV_MODULE, module_index as u32);
    let nav_ev = SettingsEvent::ModuleNavigated {
        module_id: module.id.clone(),
        subpage_id: None,
    };
    let badge = module_badges.get(module_index).copied().flatten();
    list.unscoped(|ui| {
        ui.bind_action(item_key, nav_ev);
        ui.win11_nav_sidebar_item_with_trailing(
            item_key,
            module.icon.clone(),
            module.title_for(config.locale),
            selected,
            |trailing| {
                if let Some(badge) = badge {
                    render_sidebar_module_badge(trailing, item_key, badge);
                }
            },
        );
    });
}

/// 渲染 `2px Token::PRIMARY` 拖拽排序插入指示线（ADR-0026：仅在拖拽 Preview 期显示）。
fn render_reorder_insertion_line(list: &mut ViewBuilder<'_>, line_key: u64) {
    let mut line_desc = RawNodeDesc::container()
        .width(Dim::percent(100.0))
        .height(Dim::px(REORDER_INSERTION_LINE_THICKNESS_DP))
        .fill_token(u32::from(Token::PRIMARY.raw()))
        .radius(1.0);
    line_desc.flex_shrink = 0.0;
    list.unscoped(|ui| {
        ui.container(line_key, line_desc, |_| {});
    });
}

/// 判断主滚动区拖拽 Preview 是否在指定节点前/后或内部落点。
fn main_drag_placement_for(
    view_state: &SettingsViewState,
    target_id: &str,
) -> Option<DropPlacement> {
    if !view_state.sidebar_reorder.main_drag.is_dragging() {
        return None;
    }
    view_state
        .sidebar_reorder
        .main_drag
        .drop_target()
        .filter(|target| target.target_id == target_id)
        .map(|target| target.placement)
}

/// 判断固定底栏拖拽 Preview 是否在指定模块项前/后落点。
fn footer_drag_position_for(
    view_state: &SettingsViewState,
    target_id: &str,
) -> Option<DropPlacement> {
    if !view_state.sidebar_reorder.footer_drag.is_dragging() {
        return None;
    }
    view_state
        .sidebar_reorder
        .footer_drag
        .drop_target()
        .filter(|target| target.target_id == target_id)
        .map(|target| target.placement)
}

/// 渲染侧栏单源投影条目序列（消费 [`SidebarProjection::entries`]，支持自定义分隔线、单层可折叠分组与 `2px Token::PRIMARY` 插入线）。
#[expect(clippy::too_many_arguments)]
fn render_sidebar_projected_entries(
    list: &mut ViewBuilder<'_>,
    sidebar_key: u64,
    config: &SettingsViewConfig<'_>,
    view_state: &SettingsViewState,
    registry: &SettingsRegistry,
    strings: &SettingsStrings,
    entries: &[SidebarEntry],
    module_badges: &[Option<SettingsBadge>],
) {
    let modules = registry.modules();
    for (entry_pos, entry) in entries.iter().enumerate() {
        match entry {
            SidebarEntry::Header { title } => {
                // 分组头：`24px` 高、`11px` 次级常规字体、上留白略大于下留白、左对齐 `SETTINGS_SIDEBAR_PADDING_X`。
                let mut hdr_desc = RawNodeDesc::container()
                    .row()
                    .width(Dim::percent(100.0))
                    .height(Dim::px(
                        typography::geometry::SETTINGS_SIDEBAR_GROUP_HEADER_HEIGHT,
                    ))
                    .align(Align::Center)
                    .padding(Edges::ltrb(0.0, 6.0, 0.0, 2.0));
                hdr_desc.flex_shrink = 0.0;
                let hdr_key = mix_key(sidebar_key, 0x9100_0000 ^ (entry_pos as u64));
                list.unscoped(|ui| {
                    ui.container(hdr_key, hdr_desc, |hdr| {
                        hdr.text_muted(
                            mix_key(hdr_key, 0x1),
                            title.as_str(),
                            typography::font_size::MICRO,
                        );
                    });
                });
            }
            SidebarEntry::Separator => {
                // 分区线：`9px` 高、居中 `1px` `PrimType::Line` + `PrimFlags::NO_AA` + `Token::DIVIDER`。
                let sep_key = mix_key(sidebar_key, 0x5e9a_0000 ^ (entry_pos as u64));
                let mut sep_desc = RawNodeDesc::container()
                    .column()
                    .justify(Justify::Center)
                    .width(Dim::percent(100.0))
                    .height(Dim::px(
                        typography::geometry::SETTINGS_SIDEBAR_SEPARATOR_HEIGHT,
                    ));
                sep_desc.flex_shrink = 0.0;
                list.unscoped(|ui| {
                    ui.container(sep_key, sep_desc, |row| {
                        row.divider(
                            mix_key(sep_key, 0xd171_de01),
                            DividerDesc::horizontal(Rect::ZERO)
                                .with_rule_token(Token::DIVIDER)
                                .with_no_aa(true),
                        );
                    });
                });
            }
            SidebarEntry::UserSeparator { id } => {
                let placement = main_drag_placement_for(view_state, id);
                let sep_key = settings_sidebar_user_sep_key(id);
                if placement == Some(DropPlacement::Before) {
                    render_reorder_insertion_line(list, mix_key(sep_key, 0xd10b_e001));
                }
                let mut sep_desc = RawNodeDesc::container()
                    .column()
                    .justify(Justify::Center)
                    .width(Dim::percent(100.0))
                    .height(Dim::px(
                        typography::geometry::SETTINGS_SIDEBAR_SEPARATOR_HEIGHT,
                    ));
                sep_desc.flex_shrink = 0.0;
                list.unscoped(|ui| {
                    ui.container(sep_key, sep_desc, |row| {
                        row.divider(
                            mix_key(sep_key, 0xd171_de02),
                            DividerDesc::horizontal(Rect::ZERO)
                                .with_rule_token(Token::DIVIDER)
                                .with_no_aa(true),
                        );
                    });
                });
                if placement == Some(DropPlacement::After) {
                    render_reorder_insertion_line(list, mix_key(sep_key, 0xd10a_f002));
                }
            }
            SidebarEntry::CollapsibleGroup {
                id,
                title,
                collapsed,
                children,
            } => {
                let group_key = settings_sidebar_group_key(id);
                let placement = main_drag_placement_for(view_state, id);
                if placement == Some(DropPlacement::Before) {
                    render_reorder_insertion_line(list, mix_key(group_key, 0xd10b_e001));
                }

                let mut grp_hdr_desc = RawNodeDesc::container()
                    .row()
                    .width(Dim::percent(100.0))
                    .height(Dim::px(32.0))
                    .align(Align::Center)
                    .padding(Edges::ltrb(8.0, 0.0, 8.0, 0.0))
                    .gap(6.0)
                    .radius(4.0);
                grp_hdr_desc.flex_shrink = 0.0;
                grp_hdr_desc = grp_hdr_desc.flags(NodeFlags::FOCUSABLE | NodeFlags::INTERACTIVE);
                if placement == Some(DropPlacement::IntoGroup) {
                    grp_hdr_desc = grp_hdr_desc.border(
                        u32::from(Token::PRIMARY.raw()),
                        REORDER_INSERTION_LINE_THICKNESS_DP,
                    );
                }

                let is_renaming = view_state
                    .sidebar_reorder
                    .renaming_group
                    .as_ref()
                    .is_some_and(|r| r.group_id == *id);
                let chevron = if *collapsed {
                    FluentIcon::ChevronRight
                } else {
                    FluentIcon::ChevronDown
                };

                list.unscoped(|ui| {
                    ui.container(group_key, grp_hdr_desc, |hdr| {
                        hdr.shell_icon(
                            mix_key(group_key, 0x00c4_e001),
                            ShellIconDesc::new(chevron).size(12.0),
                        );
                        if is_renaming {
                            hdr.unscoped(|input_ui| {
                                input_ui.text_input(
                                    SETTINGS_SIDEBAR_RENAME_INPUT_KEY,
                                    TextInputDesc::new(Rect::ZERO)
                                        .placeholder(strings.sidebar_reorder_default_group_title),
                                );
                            });
                        } else {
                            hdr.text_muted(
                                mix_key(group_key, 0x0071_7101),
                                title.as_str(),
                                typography::font_size::MICRO,
                            );
                        }
                    });
                });

                if !*collapsed && !children.is_empty() {
                    let mut children_desc = RawNodeDesc::container()
                        .column()
                        .width(Dim::percent(100.0))
                        .padding(Edges::ltrb(12.0, 0.0, 0.0, 0.0))
                        .gap(4.0);
                    children_desc.flex_shrink = 0.0;
                    list.unscoped(|ui| {
                        ui.container(
                            mix_key(group_key, 0x00c4_11d0),
                            children_desc,
                            |child_list| {
                                for child in children {
                                    if let SidebarEntry::Item {
                                        module_index,
                                        module_id,
                                    } = child
                                    {
                                        if let Some(module) = modules.get(*module_index) {
                                            let child_key = encode_action_key(
                                                KIND_NAV_MODULE,
                                                *module_index as u32,
                                            );
                                            let child_placement = main_drag_placement_for(
                                                view_state,
                                                module_id.id_str(),
                                            );
                                            if child_placement == Some(DropPlacement::Before) {
                                                render_reorder_insertion_line(
                                                    child_list,
                                                    mix_key(child_key, 0xd10b_e001),
                                                );
                                            }
                                            render_sidebar_nav_item(
                                                child_list,
                                                *module_index,
                                                module,
                                                config,
                                                view_state,
                                                module_badges,
                                            );
                                            if child_placement == Some(DropPlacement::After) {
                                                render_reorder_insertion_line(
                                                    child_list,
                                                    mix_key(child_key, 0xd10a_f002),
                                                );
                                            }
                                        }
                                    }
                                }
                            },
                        );
                    });
                }

                if placement == Some(DropPlacement::After) {
                    render_reorder_insertion_line(list, mix_key(group_key, 0xd10a_f002));
                }
            }
            SidebarEntry::Item {
                module_index,
                module_id,
            } => {
                if let Some(module) = modules.get(*module_index) {
                    let item_key = encode_action_key(KIND_NAV_MODULE, *module_index as u32);
                    let placement = main_drag_placement_for(view_state, module_id.id_str());
                    if placement == Some(DropPlacement::Before) {
                        render_reorder_insertion_line(list, mix_key(item_key, 0xd10b_e001));
                    }
                    render_sidebar_nav_item(
                        list,
                        *module_index,
                        module,
                        config,
                        view_state,
                        module_badges,
                    );
                    if placement == Some(DropPlacement::After) {
                        render_reorder_insertion_line(list, mix_key(item_key, 0xd10a_f002));
                    }
                }
            }
        }
    }
}

/// 渲染侧栏固定底栏模块列表（最多 2 项，仅支持底栏内部拖拽互换）。
fn render_sidebar_footer_entries(
    list: &mut ViewBuilder<'_>,
    config: &SettingsViewConfig<'_>,
    view_state: &SettingsViewState,
    registry: &SettingsRegistry,
    footer_items: &[SidebarFooterItem],
    module_badges: &[Option<SettingsBadge>],
) {
    let modules = registry.modules();
    for item in footer_items {
        if let Some(module) = modules.get(item.module_index) {
            let item_key = encode_action_key(KIND_NAV_MODULE, item.module_index as u32);
            let pos = footer_drag_position_for(view_state, item.module_id.id_str());
            if pos == Some(DropPlacement::Before) {
                render_reorder_insertion_line(list, mix_key(item_key, 0xf00b_e001));
            }
            render_sidebar_nav_item(
                list,
                item.module_index,
                module,
                config,
                view_state,
                module_badges,
            );
            if pos == Some(DropPlacement::After) {
                render_reorder_insertion_line(list, mix_key(item_key, 0xf00a_f002));
            }
        }
    }
}

/// 渲染左侧模块导航栏、实时全局设置搜索框、轻量分组头、置底固定区与模块徽标。
#[expect(clippy::too_many_arguments)]
fn render_sidebar(
    root: &mut ViewBuilder<'_>,
    root_key: u64,
    config: &SettingsViewConfig<'_>,
    store: &SettingsStore,
    view_state: &SettingsViewState,
    registry: &SettingsRegistry,
    strings: &SettingsStrings,
    module_badges: &[Option<SettingsBadge>],
) {
    let sidebar_key = mix_key(root_key, 0x51de_ba20);
    let sidebar_pad_x = typography::geometry::SETTINGS_SIDEBAR_PADDING_X;
    let mut sidebar_desc = RawNodeDesc::container()
        .column()
        .width(Dim::percent(100.0))
        .height(Dim::percent(100.0))
        .padding(Edges::ltrb(sidebar_pad_x, 16.0, sidebar_pad_x, 16.0))
        .gap(10.0);
    if config.sidebar_surface == SettingsSidebarSurface::NavBg {
        sidebar_desc = sidebar_desc.fill_token(u32::from(Token::NAV_BG.raw()));
    }
    sidebar_desc.flex_shrink = 0.0;
    sidebar_desc.min_height = Dim::px(0.0);

    let projection = registry.project_sidebar_with_overlay_for_state(
        config.locale,
        view_state,
        view_state.sidebar_reorder.cached_main_overlay.as_ref(),
        view_state.sidebar_reorder.cached_footer_overlay.as_ref(),
        strings.sidebar_reorder_default_group_title,
    );

    let (nav_scroll_id, nav_scroll_persistence) = config.resolve_scroll_target(
        view_state.nav_scroll.id,
        &view_state.nav_scroll.persistence,
        NAV_SCROLL_PERSIST_KEY,
    );

    root.container(sidebar_key, sidebar_desc, |sb| {
        // 侧栏统一消费 `SETTINGS_SIDEBAR_PADDING_X`（12px 左右对称内边距），标题与搜索框额外水平内缩归零。
        let mut header_desc = RawNodeDesc::container()
            .column()
            .width(Dim::percent(100.0))
            .padding(Edges::all(0.0))
            .gap(10.0);
        header_desc.flex_shrink = 0.0;
        sb.landmark_scope(ScopeId::from_raw(mix_key(sidebar_key, 0x10f6)), |sb| {
            sb.container(mix_key(sidebar_key, 0x10), header_desc, |header| {
                let title = config.title_override.unwrap_or(strings.settings_title);
                let has_query =
                    registry.search_enabled() && !view_state.search_query.trim().is_empty();
                let full_page_hit_count = if has_query
                    && config.search_result_mode == SettingsSearchResultMode::DropdownAndFullPage
                {
                    Some(
                        SettingsSearchIndex::search_with_store(
                            registry,
                            store,
                            Some(view_state),
                            &view_state.search_query,
                            config.locale,
                            usize::MAX,
                        )
                        .len(),
                    )
                } else {
                    None
                };

                let mut title_row_desc = RawNodeDesc::container()
                    .row()
                    .width(Dim::percent(100.0))
                    .align(Align::Center)
                    .gap(8.0);
                title_row_desc.flex_shrink = 0.0;
                header.container(mix_key(sidebar_key, 0x11), title_row_desc, |title_row| {
                    title_row.text_primary(
                        mix_key(sidebar_key, 0x1),
                        title,
                        typography::font_size::TITLE_LARGE,
                        typography::weight::SEMIBOLD,
                    );
                    if let Some(hit_count) = full_page_hit_count {
                        title_row.spacer(mix_key(sidebar_key, 0x12));
                        let badge_label = if hit_count > 99 {
                            "99+".to_owned()
                        } else {
                            hit_count.to_string()
                        };
                        title_row.unscoped(|ui| {
                            ui.badge(
                                SETTINGS_SEARCH_HIT_COUNT_BADGE_KEY,
                                BadgeDesc::new(Rect::ZERO, badge_label)
                                    .variant(BadgeVariant::Primary),
                            );
                        });
                    }
                });

                if registry.search_enabled() {
                    let viewport_rect = header.viewport_rect();
                    let effective_anchor = header
                        .widget_rect(SETTINGS_SEARCH_INPUT_KEY)
                        .filter(|r| !r.is_empty())
                        .unwrap_or_else(|| {
                            Rect::new(12.0, 56.0, 236.0, typography::geometry::INPUT_HEIGHT)
                        });

                    header.unscoped(|ui| {
                        ui.text_input(
                            SETTINGS_SEARCH_INPUT_KEY,
                            TextInputDesc::new(Rect::ZERO)
                                .placeholder(strings.search_placeholder)
                                .clearable(true),
                        );

                        if view_state.search_dropdown_open && has_query {
                            let hits = SettingsSearchIndex::search_with_store(
                                registry,
                                store,
                                Some(view_state),
                                &view_state.search_query,
                                config.locale,
                                config.max_search_results.max(1),
                            );
                            let dropdown_items: Vec<InputDropdownItem> = if hits.is_empty() {
                                vec![
                                    InputDropdownItem::new(
                                        "settings.search.no_results",
                                        strings.search_no_results,
                                    )
                                    .with_enabled(false),
                                ]
                            } else {
                                hits.iter()
                                    .enumerate()
                                    .map(|(idx, hit)| {
                                        let row_key = input_dropdown_row_node(
                                            SETTINGS_SEARCH_DROPDOWN_KEY,
                                            idx,
                                        );
                                        ui.bind_action(row_key, search_hit_event(hit));
                                        let leading_icon = registry
                                            .find_module(&hit.module_id)
                                            .map(|m| m.icon.clone())
                                            .unwrap_or_else(|| {
                                                WidgetIcon::from(FluentIcon::Search)
                                            });
                                        InputDropdownItem::new(
                                            hit.item_id.clone(),
                                            hit.title.clone(),
                                        )
                                        .with_leading_icon(leading_icon)
                                        .with_trailing_text(hit.module_title.clone())
                                    })
                                    .collect()
                            };

                            let selected_index = if hits.is_empty() {
                                None
                            } else {
                                view_state
                                    .search_highlighted_index
                                    .map(|idx| idx.min(hits.len() - 1))
                            };

                            let mut dropdown_desc =
                                InputDropdownDesc::new(effective_anchor, viewport_rect)
                                    .with_items(dropdown_items)
                                    .with_show_leading_icons(!hits.is_empty())
                                    .with_selected_index(selected_index);

                            if config.show_search_shortcut_footer {
                                dropdown_desc = dropdown_desc.with_footer(
                                    InputDropdownFooter::new()
                                        .with_caption(strings.search_shortcut_footer_caption)
                                        .with_shortcut_popover_title(
                                            strings.search_shortcut_popover_title,
                                        )
                                        .with_shortcuts(vec![
                                            InputDropdownShortcutItem::new(
                                                strings.search_shortcut_navigate,
                                                "Up / Down",
                                            )
                                            .with_keys(vec!["Up".to_owned(), "Down".to_owned()]),
                                            InputDropdownShortcutItem::new(
                                                strings.search_shortcut_open,
                                                "Enter",
                                            ),
                                            InputDropdownShortcutItem::new(
                                                strings.search_shortcut_clear,
                                                "Esc",
                                            ),
                                        ]),
                                );
                            }

                            ui.add(
                                SETTINGS_SEARCH_DROPDOWN_KEY,
                                SettingsSearchDropdownWidget::new(dropdown_desc),
                            );
                        }
                    });
                }
            });
        });

        // 导航项高 36px + 项间距 4px = Win11 40px 标准节距。
        let mut nav_scroll_desc = RawNodeDesc::container()
            .column()
            .width(Dim::percent(100.0))
            .gap(4.0);
        nav_scroll_desc.flex_grow = 1.0;
        nav_scroll_desc.min_height = Dim::px(0.0);

        sb.scroll_view_with_persistence(
            nav_scroll_id,
            nav_scroll_desc,
            true,
            nav_scroll_persistence,
            |nav| {
                // scroll_view 内部内容容器默认 12px 间距，这里显式套一层 4px 间距列以严格锁定 36px+4px=40px 节距。
                let mut nav_list_desc = RawNodeDesc::container()
                    .column()
                    .width(Dim::percent(100.0))
                    .gap(4.0);
                nav_list_desc.flex_shrink = 0.0;
                let nav_scope = FocusScope::new(ScopeId::from_raw(mix_key(sidebar_key, 0x20f6)))
                    .with_navigation(TabNavigationMode::Once)
                    .with_roving(RovingPolicy::linear(RovingOrientation::Vertical, true))
                    .with_landmark(true);
                nav.focus_scope(nav_scope, |nav| {
                    nav.container(mix_key(sidebar_key, 0x20), nav_list_desc, |list| {
                        render_sidebar_projected_entries(
                            list,
                            sidebar_key,
                            config,
                            view_state,
                            registry,
                            strings,
                            &projection.entries,
                            module_badges,
                        );
                    });
                });
            },
        );

        // 固定置底模块区（位于主导航滚动区之外，顶部自带 1px Token::DIVIDER 分隔线）。
        if !projection.footer_items.is_empty() {
            let mut divider_desc = RawNodeDesc::container()
                .column()
                .justify(Justify::Center)
                .width(Dim::percent(100.0))
                .height(Dim::px(1.0));
            divider_desc.flex_shrink = 0.0;
            sb.container(mix_key(sidebar_key, 0x30), divider_desc, |row| {
                row.divider(
                    mix_key(sidebar_key, 0x30_d171),
                    DividerDesc::horizontal(Rect::ZERO)
                        .with_rule_token(Token::DIVIDER)
                        .with_no_aa(true),
                );
            });

            let mut pinned_desc = RawNodeDesc::container()
                .column()
                .width(Dim::percent(100.0))
                .gap(4.0);
            pinned_desc.flex_shrink = 0.0;
            let pinned_scope = FocusScope::new(ScopeId::from_raw(mix_key(sidebar_key, 0x30f6)))
                .with_navigation(TabNavigationMode::Once)
                .with_roving(RovingPolicy::linear(RovingOrientation::Vertical, true));
            sb.focus_scope(pinned_scope, |sb| {
                sb.container(mix_key(sidebar_key, 0x31), pinned_desc, |list| {
                    render_sidebar_footer_entries(
                        list,
                        config,
                        view_state,
                        registry,
                        &projection.footer_items,
                        module_badges,
                    );
                });
            });
        }

        if config.allow_sidebar_reorder
            && view_state.sidebar_reorder.context_menu.is_open()
            && let Some(menu_desc) =
                SettingsSidebarReorderOps::build_context_menu_desc(view_state, config)
        {
            sb.unscoped(|ui| {
                ui.context_menu(
                    SETTINGS_SIDEBAR_CONTEXT_MENU_KEY,
                    menu_desc,
                    &view_state.sidebar_reorder.context_menu,
                );
            });
        }
    });
}

/// 渲染右侧居中限宽设置内容面板（含固定顶栏插槽、吸顶预览、复合模块聚合与子页接管）。
/// 为 [`ViewBuilder`] 提供模块化设置视图与三态明暗切换按钮的扩展声明方法。
pub trait SettingsViewBuilderExt {
    /// 声明式挂载完整的 Win11 模块化设置视图。
    fn settings_system(
        &mut self,
        key: u64,
        config: &SettingsViewConfig<'_>,
        store: &SettingsStore,
        view_state: &mut SettingsViewState,
        registry: &SettingsRegistry,
        hooks: &mut dyn SettingsRenderHooks,
    ) -> NodeId;

    /// 声明式挂载三态明暗切换按钮（[`ThemeModeToggleDesc`]），点击自动绑定下一主题偏好动作。
    fn theme_mode_toggle(
        &mut self,
        key: u64,
        preference: ThemePreference,
        resolved_kind: ThemeKind,
        show_label: bool,
    ) -> NodeId;
}

impl SettingsViewBuilderExt for ViewBuilder<'_> {
    fn settings_system(
        &mut self,
        key: u64,
        config: &SettingsViewConfig<'_>,
        store: &SettingsStore,
        view_state: &mut SettingsViewState,
        registry: &SettingsRegistry,
        hooks: &mut dyn SettingsRenderHooks,
    ) -> NodeId {
        render_settings_view(self, key, config, store, view_state, registry, hooks)
    }

    fn theme_mode_toggle(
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
