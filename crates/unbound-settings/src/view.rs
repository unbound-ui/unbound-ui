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
use unbound_a11y::{A11yAction, A11yActions, A11yNode, SemanticIntent};
use unbound_abi::{Align, Dim, Edges, Justify, NodeFlags, RawNodeDesc};
use unbound_asset::AssetId;
use unbound_gpu::data::{
    BlendMode, GpuPayload, GpuPrimitiveInstance, PrimFlags, PrimType, SubElement,
};
use unbound_gpu::{PresentMode, PresentSyncMode};
use unbound_icons::FluentIcon;
use unbound_input::{
    CursorKind, FocusScope, FocusVisualPolicy, HitRegion, RovingOrientation, RovingPolicy, ScopeId,
    Shape, TabNavigationMode,
};
use unbound_math::{Color, Rect, Vec2};
use unbound_text::TextStyle;
use unbound_theme::{
    AccentBrand, BackgroundFit, BackgroundMode, CalendarDate, CornerPreset, CornerRadiusScale,
    CornerRole, DEFAULT_TAB_FIXED_WIDTH, DateFormatPreference, DateTimeFormatSettings,
    DateTimeParts, DateTimeRegionPolicy, FontSettings, MAX_APP_ZOOM, MAX_OUTLINE_OUTSET_GAP,
    MAX_OUTLINE_PRIMARY_WIDTH, MAX_TAB_FIXED_WIDTH, MIN_APP_ZOOM, MIN_OUTLINE_OUTSET_GAP,
    MIN_OUTLINE_PRIMARY_WIDTH, MIN_TAB_FIXED_WIDTH, MotionSettings, ReducedMotionMode,
    ResolvedDateTimeFormat, SecondsOverride, SurfaceStyle, SystemDateTimeFormat,
    TabWidthModePreference, ThemeKind, ThemePreference, TimeClockPreference, TimeSecondsPreference,
    Token, WIN11_ACCENT_PALETTE, WIN11_SOLID_BACKGROUND_PALETTE, WallTime, step_ui_scale,
    typography,
};
use unbound_widgets::primitive::{instance, outlined};
use unbound_widgets::reorder::{DropPlacement, REORDER_INSERTION_LINE_THICKNESS_DP};
use unbound_widgets::{
    AlertDesc, AlignX, AlignY, BadgeDesc, BadgeVariant, ButtonDesc, ButtonSize, ButtonVariant,
    CORNER_PREVIEW_HEIGHT, CORNER_PREVIEW_WIDTH, ColorFormat, ColorPickerDesc, ColorPickerState,
    ControlState, CornerPreviewDesc, DividerDesc, FocusVisualSpec, InputDropdownDesc,
    InputDropdownFooter, InputDropdownItem, InputDropdownShortcutItem, InputDropdownState,
    NavigationViewPaneDisplayMode, PathPickerDesc, PersistKey, PointerPhase, PreviewBackdropVisual,
    PreviewThemeMode, ProgressDesc, ScrollPersistence, SelectDesc, SettingsPreviewCardDesc,
    Severity, ShellIconDesc, SliderDesc, SwitchDesc, TextCtx, TextInputDesc, ThemeModeToggleDesc,
    UiWidget, WidgetIcon, WidgetInputEvent, WidgetOutput, WidgetReduceCtx, WidgetReduceOutcome,
    compute_input_dropdown_layout, emit_input_dropdown_with_shaper, input_dropdown_row_node,
};

use unbound_app::i18n::Locale;
use unbound_app::prompt_decisions::{
    PROMPT_ACTION_WINDOW_CLOSE_EXIT, PROMPT_ACTION_WINDOW_CLOSE_MINIMIZE_TO_TRAY,
};
use unbound_app::settings::{
    ReorderableItemMeta, SettingsIconSlot, SettingsUpdateHero, reduce_reorderable_list_event,
    select_option_key,
};
use unbound_app::{
    AppContext, AppKey, ContentPageSpec, ContentTransitionHostDesc, DevToolsPolicy, Modifiers,
    UiStateScope, ViewBuilder, const_fnv1a_hash, mix_key, win11_breadcrumb_segment_key,
};
use unbound_platform::{
    DEFAULT_DISPLAY_REFRESH_HZ, FramePacingTelemetry, FrameRateCap, InteractiveFrameRateCap,
    RenderThrottleState, resolve_display_refresh_hz,
};
use unbound_world::NodeId;

use super::event::{
    CONTENT_SCROLL_PERSIST_KEY, FULL_PAGE_SEARCH_SCROLL_PERSIST_KEY, NAV_SCROLL_PERSIST_KEY,
    SettingsEvent, SettingsViewState,
};
use super::i18n::SettingsStrings;
use super::install_artifacts::{
    InstallArtifactCategory, InstallArtifactKind, InstallArtifactStatus, InstallArtifactsPhase,
    InstallArtifactsStrings, InstallScope,
};
use super::module::{
    BuiltinSettingsModule, SettingsModuleDescriptor, SettingsModuleId, SettingsModuleKind,
    SettingsRegistry, SidebarEntry, SidebarFooterItem,
};
use super::release_notes::{sanitize_release_notes_groups, sanitize_release_notes_markdown};
use super::reorder::{
    SETTINGS_SIDEBAR_CONTEXT_MENU_KEY, SETTINGS_SIDEBAR_RENAME_INPUT_KEY,
    SettingsSidebarReorderOps, SidebarReorderOutcome, default_sidebar_persist_scope,
    derive_footer_scope, settings_sidebar_group_key, settings_sidebar_user_sep_key,
};
use super::search::SettingsSearchIndex;
use super::state::{
    AccentMode, BackdropPreferenceKind, MirrorProbeStatus, MirrorRewriteMode, MirrorRoutingMode,
    MirrorRuleView, NetworkProfileMode, ProxyMode, ProxyProtocol, SettingsState, UpdateChannel,
    UpdateDownloadLinks, UpdateInstallCapability, UpdatePhaseState, UpdateVerificationLevel,
    sanitize_backdrop_strength,
};

/// 确定性动作键高 16 位魔数标记，避免与业务应用自定义节点键碰撞。
const ACTION_TAG_MASK: u64 = 0xFFFF_0000_0000_0000;
const ACTION_TAG: u64 = 0x5E77_0000_0000_0000;

/// 动作分类码（位于高 32 位的低 16 位）。
const KIND_NAV_MODULE: u16 = 0x0001;
const KIND_SEARCH_HIT: u16 = 0x0002;
const KIND_NAV_BACK: u16 = 0x0003;
const KIND_THEME_PREF: u16 = 0x0010;
const KIND_BACKDROP: u16 = 0x0012;
const KIND_SURFACE_STYLE: u16 = 0x0019;
const KIND_OUTLINE_WIDTH_PRESET: u16 = 0x001A;
const KIND_OUTLINE_GAP_PRESET: u16 = 0x001B;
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
const KIND_BG_BROWSE_VIDEO: u16 = 0x002B;
pub(crate) const KIND_BG_BLUR_PRESET: u16 = 0x002C;
const KIND_UI_SCALE_STEP: u16 = 0x0030;
const KIND_UI_SCALE_PRESET: u16 = 0x0031;
const KIND_UI_FONT_PRESET: u16 = 0x0032;
const KIND_MONO_FONT_PRESET: u16 = 0x0033;
const KIND_FONT_SCALE_PRESET: u16 = 0x0034;
const KIND_LOW_LATENCY_INTERACTION: u16 = 0x0035;
const KIND_LOCALE_SELECT: u16 = 0x0040;
const KIND_ANIM_SPEED_PRESET: u16 = 0x0050;
const KIND_REDUCED_MOTION: u16 = 0x0051;
const KIND_ANIMATIONS_MASTER: u16 = 0x0052;
const KIND_MOTION_CATEGORY_TOGGLE: u16 = 0x0053;
const KIND_RESET_MODULE: u16 = 0x0060;
const KIND_RESET_ALL: u16 = 0x0061;
const KIND_INPUT_FIELD: u16 = 0x0070;
const KIND_UPDATE_CHECK: u16 = 0x0080;
const KIND_UPDATE_DOWNLOAD: u16 = 0x0081;
const KIND_UPDATE_CANCEL: u16 = 0x0082;
const KIND_UPDATE_RESTART: u16 = 0x0083;
const KIND_UPDATE_AUTO_CHECK: u16 = 0x0084;
const KIND_UPDATE_APPLY_ON_EXIT: u16 = 0x0085;
const KIND_UPDATE_OPEN_NETWORK: u16 = 0x0086;
const KIND_UPDATE_PAUSE: u16 = 0x0087;
const KIND_UPDATE_RESUME: u16 = 0x0088;
const KIND_UPDATE_COPY_LINK: u16 = 0x0089;
const KIND_UPDATE_OPEN_LINK: u16 = 0x008A;
const KIND_UPDATE_INSTALL_LOCAL_PACKAGE: u16 = 0x008B;
const KIND_NETWORK_SAVE: u16 = 0x0090;
const KIND_NETWORK_DISCARD: u16 = 0x0091;
const KIND_NETWORK_IMPORT: u16 = 0x0092;
const KIND_NETWORK_EXPORT: u16 = 0x0093;
const KIND_NETWORK_DETECT_PROXY: u16 = 0x0094;
const KIND_NETWORK_TEST_CONN: u16 = 0x0095;
const KIND_NETWORK_PROBE_ALL: u16 = 0x0096;
const KIND_NETWORK_SORT_LATENCY: u16 = 0x0097;
const KIND_NETWORK_ADD_SKELETON: u16 = 0x0098;
const KIND_NETWORK_APPLY_PROXY_TEXT: u16 = 0x0099;
const KIND_NETWORK_RESTORE_BUILTIN_MIRRORS: u16 = 0x009A;
const KIND_MIRROR_TOGGLE_ENABLED: u16 = 0x00A0;
const KIND_MIRROR_TOGGLE_MODE: u16 = 0x00A1;
const KIND_MIRROR_TOGGLE_BYPASS: u16 = 0x00A4;
const KIND_MIRROR_TOGGLE_FALLBACK: u16 = 0x00A5;
const KIND_MIRROR_PROBE_ONE: u16 = 0x00A6;
const KIND_MIRROR_REMOVE: u16 = 0x00A7;
const KIND_MIRROR_TOGGLE_EXPANDED: u16 = 0x00A8;
const KIND_MIRROR_UNDO_REMOVE: u16 = 0x00A9;
const KIND_MIRROR_RULE_NAME_INPUT: u16 = 0x00AA;
const KIND_MIRROR_RULE_HOSTS_INPUT: u16 = 0x00AB;
const KIND_MIRROR_RULE_TARGET_INPUT: u16 = 0x00AC;
const KIND_MIRROR_TOGGLE_EXPANDED_ID: u16 = 0x00AD;
const KIND_MIRROR_RULE_MODE_SELECT_ID: u16 = 0x00AE;
const KIND_PROMPT_DECISION_CLEAR_ONE: u16 = 0x00B0;
const KIND_PROMPT_DECISION_CLEAR_ALL: u16 = 0x00B1;
const KIND_DEVTOOLS_OPEN: u16 = 0x00B2;
const KIND_INSTALL_ARTIFACT_REFRESH: u16 = 0x00C0;
const KIND_INSTALL_ARTIFACT_TOGGLE: u16 = 0x00C1;
const KIND_INSTALL_ARTIFACT_REPAIR: u16 = 0x00C2;
const KIND_INSTALL_ARTIFACT_APPLY_BATCH: u16 = 0x00C3;
const KIND_INSTALL_ARTIFACT_DISCARD_PENDING: u16 = 0x00C4;

/// 全局搜索输入框确定性节点键。
pub const SETTINGS_SEARCH_INPUT_KEY: u64 = encode_action_key(KIND_INPUT_FIELD, 1);
/// 自定义强调色 Hex 输入框确定性节点键。
pub const SETTINGS_ACCENT_HEX_INPUT_KEY: u64 = encode_action_key(KIND_INPUT_FIELD, 2);
/// 纯色背景 Hex 输入框确定性节点键。
pub const SETTINGS_BG_HEX_INPUT_KEY: u64 = encode_action_key(KIND_INPUT_FIELD, 3);
/// 手动代理主机输入框确定性节点键。
pub const SETTINGS_PROXY_HOST_INPUT_KEY: u64 = encode_action_key(KIND_INPUT_FIELD, 4);
/// 手动代理端口输入框确定性节点键。
pub const SETTINGS_PROXY_PORT_INPUT_KEY: u64 = encode_action_key(KIND_INPUT_FIELD, 5);
/// 代理绕过列表输入框确定性节点键。
pub const SETTINGS_PROXY_BYPASS_INPUT_KEY: u64 = encode_action_key(KIND_INPUT_FIELD, 6);
/// 自定义强调色拾色器（2D 色盘 + 色相滑块）确定性节点键。
pub const SETTINGS_ACCENT_COLOR_PICKER_KEY: u64 = encode_action_key(KIND_INPUT_FIELD, 7);
/// 本地离线安装包路径选择器（`PathPickerDesc`）确定性节点键。
pub const SETTINGS_UPDATE_LOCAL_PACKAGE_PICKER_KEY: u64 = encode_action_key(KIND_INPUT_FIELD, 8);
/// 本地离线安装包可选 SHA-256 输入框确定性节点键。
pub const SETTINGS_UPDATE_LOCAL_SHA256_INPUT_KEY: u64 = encode_action_key(KIND_INPUT_FIELD, 9);
/// 圆角系统自定义连续曲率滑块（`1.0..=10.0`）确定性节点键。
pub const SETTINGS_SLIDER_CORNER_N_KEY: u64 = encode_action_key(KIND_INPUT_FIELD, 10);
/// 自定义单图背景路径选择器（`PathPickerDesc`）确定性节点键。
pub const SETTINGS_BG_PICTURE_PICKER_KEY: u64 = encode_action_key(KIND_INPUT_FIELD, 11);
/// 自定义幻灯片背景目录选择器（`PathPickerDesc`）确定性节点键。
pub const SETTINGS_BG_SLIDESHOW_PICKER_KEY: u64 = encode_action_key(KIND_INPUT_FIELD, 12);
/// 自定义动态视频背景路径选择器（`PathPickerDesc`）确定性节点键。
pub const SETTINGS_BG_VIDEO_PICKER_KEY: u64 = encode_action_key(KIND_INPUT_FIELD, 13);
/// 窗口后景效果强度滑块（`0.0..=1.0`，步进 `0.01`）确定性节点键。
pub const SETTINGS_SLIDER_BACKDROP_STRENGTH_KEY: u64 = encode_action_key(KIND_INPUT_FIELD, 14);
/// 圆角系统大尺寸超椭圆实时预览画布（`CornerPreviewDesc`）确定性节点键。
pub const SETTINGS_CORNER_PREVIEW_KEY: u64 = encode_action_key(KIND_INPUT_FIELD, 15);
/// 圆角系统展开体双栏改上下堆叠的响应式内容区宽度断点（逻辑像素）。
const CORNER_PREVIEW_STACK_BREAKPOINT: f32 = 640.0;
/// 全局搜索联想 `InputDropdown` 浮层确定性节点键。
pub const SETTINGS_SEARCH_DROPDOWN_KEY: u64 = encode_action_key(KIND_INPUT_FIELD, 16);
/// 全页搜索模式下侧栏搜索命中计数徽标确定性节点键。
pub const SETTINGS_SEARCH_HIT_COUNT_BADGE_KEY: u64 = encode_action_key(KIND_INPUT_FIELD, 17);
/// 外框与焦点主宽度连续步进滑块（`1.0..=4.0px`）确定性节点键。
pub const SETTINGS_SLIDER_OUTLINE_WIDTH_KEY: u64 = encode_action_key(KIND_INPUT_FIELD, 18);
/// 外框与焦点外扩贴合间距连续步进滑块（`0.0..=4.0px`）确定性节点键。
pub const SETTINGS_SLIDER_OUTLINE_GAP_KEY: u64 = encode_action_key(KIND_INPUT_FIELD, 19);
/// 全局加载占位延迟滑块（`0..=1000ms`，步进 `50ms`）确定性节点键。
pub const SETTINGS_SLIDER_LOADING_DELAY_KEY: u64 = encode_action_key(KIND_INPUT_FIELD, 20);
/// 固定标签宽度滑块（`100.0..=280.0dp`，步进 `10.0dp`）确定性节点键。
pub const SETTINGS_SLIDER_TAB_FIXED_WIDTH_KEY: u64 = encode_action_key(KIND_INPUT_FIELD, 21);
/// 固定标签宽度滑块 UI 步进（逻辑像素）。
pub const TAB_FIXED_WIDTH_UI_STEP_DP: f32 = 10.0;
/// 内置设置中心「加载占位延迟」控件 UI 上限（毫秒）。
pub const MAX_LOADING_DELAY_UI_MS: u32 = 1000;
/// 内置设置中心「加载占位延迟」控件 UI 步进（毫秒）。
pub const LOADING_DELAY_UI_STEP_MS: u32 = 50;
/// 标准 Win11 面包屑页头（`ViewBuilder::win11_breadcrumb_header`）确定性节点键。
pub const SETTINGS_BREADCRUMB_HEADER_KEY: u64 = encode_action_key(KIND_NAV_BACK, 1);
/// 设置内容区页面转场容器确定性节点键（兼容保留，内容区现由 `content_transition_host` 托管）。
pub const SETTINGS_PAGE_TRANSITION_KEY: u64 = encode_action_key(KIND_NAV_BACK, 2);

/// 折叠卡片与 Win11 下拉选择框确定性节点键。
const KIND_SELECT_DROPDOWN: u16 = 0x0071;
const KIND_EXPANDER_TOGGLE: u16 = 0x0072;

/// 应用主题下拉选择框确定性键（保留历史兼容解码）。
pub const SETTINGS_SELECT_THEME_KEY: u64 = encode_action_key(KIND_SELECT_DROPDOWN, 1 << 16);
/// 外观模块 4 卡片主题选择器：深色主题预览卡确定性键。
pub const SETTINGS_THEME_CARD_DARK_KEY: u64 = encode_action_key(KIND_THEME_PREF, 2);
/// 外观模块 4 卡片主题选择器：浅色主题预览卡确定性键。
pub const SETTINGS_THEME_CARD_LIGHT_KEY: u64 = encode_action_key(KIND_THEME_PREF, 1);
/// 外观模块 4 卡片主题选择器：高对比主题预览卡确定性键。
pub const SETTINGS_THEME_CARD_HIGH_CONTRAST_KEY: u64 = encode_action_key(KIND_THEME_PREF, 3);
/// 外观模块 4 卡片主题选择器：跟随系统（三拼）主题预览卡确定性键。
pub const SETTINGS_THEME_CARD_SYSTEM_KEY: u64 = encode_action_key(KIND_THEME_PREF, 0);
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
/// 网络档案来源下拉选择框确定性键。
pub const SETTINGS_SELECT_NETWORK_PROFILE_KEY: u64 =
    encode_action_key(KIND_SELECT_DROPDOWN, 16 << 16);
/// 代理模式下拉选择框确定性键。
pub const SETTINGS_SELECT_PROXY_MODE_KEY: u64 = encode_action_key(KIND_SELECT_DROPDOWN, 17 << 16);
/// 手动代理协议下拉选择框确定性键。
pub const SETTINGS_SELECT_PROXY_PROTOCOL_KEY: u64 =
    encode_action_key(KIND_SELECT_DROPDOWN, 18 << 16);
/// 网络请求超时下拉选择框确定性键。
pub const SETTINGS_SELECT_NETWORK_TIMEOUT_KEY: u64 =
    encode_action_key(KIND_SELECT_DROPDOWN, 19 << 16);
/// 应用更新发布通道下拉选择框确定性键。
pub const SETTINGS_SELECT_UPDATE_CHANNEL_KEY: u64 =
    encode_action_key(KIND_SELECT_DROPDOWN, 20 << 16);
/// 表面材质风格下拉选择框确定性键。
pub const SETTINGS_SELECT_SURFACE_STYLE_KEY: u64 =
    encode_action_key(KIND_SELECT_DROPDOWN, 22 << 16);
/// 自定义媒体背景模糊强度下拉选择框确定性键。
pub const SETTINGS_SELECT_BG_BLUR_KEY: u64 = encode_action_key(KIND_SELECT_DROPDOWN, 23 << 16);
/// 关闭主窗口行为下拉选择框确定性键（直连 `PROMPT_ID_WINDOW_CLOSE` 单一真相源）。
pub const SETTINGS_SELECT_WINDOW_CLOSE_KEY: u64 = encode_action_key(KIND_SELECT_DROPDOWN, 24 << 16);
/// UI 调试工具（DevTools）策略下拉选择框确定性键。
pub const SETTINGS_SELECT_DEVTOOLS_POLICY_KEY: u64 =
    encode_action_key(KIND_SELECT_DROPDOWN, 25 << 16);
/// 圆角系统曲率预设下拉选择框确定性键。
pub const SETTINGS_SELECT_CORNER_PRESET_KEY: u64 =
    encode_action_key(KIND_SELECT_DROPDOWN, 26 << 16);
/// 圆角系统尺度下拉选择框确定性键。
pub const SETTINGS_SELECT_CORNER_SCALE_KEY: u64 = encode_action_key(KIND_SELECT_DROPDOWN, 27 << 16);
/// 镜像路由策略下拉选择框确定性键。
pub const SETTINGS_SELECT_MIRROR_ROUTING_KEY: u64 =
    encode_action_key(KIND_SELECT_DROPDOWN, 28 << 16);
/// 多源/多版本镜像预设下拉选择框确定性键。
pub const SETTINGS_SELECT_MIRROR_PRESET_KEY: u64 =
    encode_action_key(KIND_SELECT_DROPDOWN, 29 << 16);
/// 焦点环显示策略下拉选择框确定性键（`Auto` 仅键盘触发 / `Always` 始终显示）。
pub const SETTINGS_SELECT_FOCUS_POLICY_KEY: u64 = encode_action_key(KIND_SELECT_DROPDOWN, 35 << 16);
/// 日期与时间区域格式策略下拉选择框确定性键。
pub const SETTINGS_SELECT_DATE_TIME_REGION_KEY: u64 =
    encode_action_key(KIND_SELECT_DROPDOWN, 36 << 16);
/// 日期显示格式预设下拉选择框确定性键。
pub const SETTINGS_SELECT_DATE_FORMAT_KEY: u64 = encode_action_key(KIND_SELECT_DROPDOWN, 37 << 16);
/// 时间 12/24 小时制下拉选择框确定性键。
pub const SETTINGS_SELECT_CLOCK_FORMAT_KEY: u64 = encode_action_key(KIND_SELECT_DROPDOWN, 38 << 16);
/// 时间秒数显示偏好下拉选择框确定性键。
pub const SETTINGS_SELECT_SECONDS_DISPLAY_KEY: u64 =
    encode_action_key(KIND_SELECT_DROPDOWN, 39 << 16);
/// 标签宽度模式（自适应 / 固定宽度）下拉选择框确定性键。
pub const SETTINGS_SELECT_TAB_WIDTH_MODE_KEY: u64 =
    encode_action_key(KIND_SELECT_DROPDOWN, 40 << 16);
/// 常规与动画帧率上限下拉选择框确定性键（ADR-0136）。
pub const SETTINGS_SELECT_BASE_FRAME_CAP_KEY: u64 =
    encode_action_key(KIND_SELECT_DROPDOWN, 41 << 16);
/// 主动交互频率上限下拉选择框确定性键（ADR-0136）。
pub const SETTINGS_SELECT_INTERACTIVE_FRAME_CAP_KEY: u64 =
    encode_action_key(KIND_SELECT_DROPDOWN, 42 << 16);
/// 呈现同步模式下拉选择框确定性键（ADR-0136）。
pub const SETTINGS_SELECT_PRESENT_SYNC_MODE_KEY: u64 =
    encode_action_key(KIND_SELECT_DROPDOWN, 43 << 16);
/// 后台失焦降帧策略下拉选择框确定性键（ADR-0136）。
pub const SETTINGS_SELECT_UNFOCUSED_IDLE_FPS_KEY: u64 =
    encode_action_key(KIND_SELECT_DROPDOWN, 44 << 16);
/// URL 镜像重写规则正交可重排容器确定性节点键。
pub const SETTINGS_MIRROR_RULES_LIST_KEY: u64 = encode_action_key(KIND_EXPANDER_TOGGLE, 100);
/// 撤销删除最后一条镜像规则按钮确定性键。
pub const SETTINGS_MIRROR_UNDO_REMOVE_KEY: u64 = encode_action_key(KIND_MIRROR_UNDO_REMOVE, 0);
/// 清空全部通用弹窗决策按钮确定性键（所见即所清，不含 `DedicatedControl` 项）。
pub const SETTINGS_PROMPT_CLEAR_ALL_KEY: u64 = encode_action_key(KIND_PROMPT_DECISION_CLEAR_ALL, 0);
/// UI 调试工具「打开 (F12)」按钮确定性键。
pub const SETTINGS_DEVTOOLS_OPEN_KEY: u64 = encode_action_key(KIND_DEVTOOLS_OPEN, 0);
/// 「安装」模块顶部「重新检查」按钮稳定节点键。
pub const SETTINGS_INSTALL_ARTIFACT_REFRESH_KEY: u64 =
    encode_action_key(KIND_INSTALL_ARTIFACT_REFRESH, 0);
/// 「安装」模块 Windows `PerMachine` 批量提交「应用更改」按钮稳定节点键。
pub const SETTINGS_INSTALL_ARTIFACT_APPLY_BATCH_KEY: u64 =
    encode_action_key(KIND_INSTALL_ARTIFACT_APPLY_BATCH, 0);
/// 「安装」模块 Windows `PerMachine` 暂存草稿「放弃更改」按钮稳定节点键。
pub const SETTINGS_INSTALL_ARTIFACT_DISCARD_PENDING_KEY: u64 =
    encode_action_key(KIND_INSTALL_ARTIFACT_DISCARD_PENDING, 0);

/// 生成指定安装产物行对应的开关切换动作键（按 `state.install_artifacts.artifacts` 下标稳定编码）。
#[must_use]
pub const fn settings_install_artifact_toggle_key(idx: usize) -> u64 {
    encode_action_key(KIND_INSTALL_ARTIFACT_TOGGLE, idx as u32)
}

/// 生成指定安装产物行对应的「修复」按钮动作键（按 `state.install_artifacts.artifacts` 下标稳定编码）。
#[must_use]
pub const fn settings_install_artifact_repair_key(idx: usize) -> u64 {
    encode_action_key(KIND_INSTALL_ARTIFACT_REPAIR, idx as u32)
}

/// 派生「已记忆弹窗决策」通用列表第 `row_idx` 行 `Select` 下拉选择框的确定性键。
#[must_use]
pub const fn settings_prompt_decision_select_key(row_idx: usize) -> u64 {
    encode_action_key(KIND_SELECT_DROPDOWN, (100_u32 + (row_idx as u32)) << 16)
}

/// 派生「已记忆弹窗决策」通用列表第 `row_idx` 行单条清除按钮的确定性键（用于未注册残留旧键）。
#[must_use]
pub const fn settings_prompt_decision_clear_key(row_idx: usize) -> u64 {
    encode_action_key(KIND_PROMPT_DECISION_CLEAR_ONE, row_idx as u32)
}
/// 强调色折叠卡片展开/收起触发键。
pub const SETTINGS_EXPANDER_ACCENT_KEY: u64 = encode_action_key(KIND_EXPANDER_TOGGLE, 1);
const KIND_NAV_DRAWER: u16 = 0x0073;
/// 窄窗口导航汉堡菜单按钮确定性键。
pub const SETTINGS_NAV_DRAWER_TOGGLE_KEY: u64 = encode_action_key(KIND_NAV_DRAWER, 1);
/// 窄窗口导航抽屉遮罩层确定性键。
pub const SETTINGS_NAV_DRAWER_SCRIM_KEY: u64 = encode_action_key(KIND_NAV_DRAWER, 2);
/// 更新变更日志折叠卡片展开/收起触发键。
pub const SETTINGS_EXPANDER_RELEASE_NOTES_KEY: u64 = encode_action_key(KIND_EXPANDER_TOGGLE, 2);
/// 更新手动下载引导折叠卡片展开/收起触发键。
pub const SETTINGS_EXPANDER_MANUAL_DOWNLOAD_KEY: u64 = encode_action_key(KIND_EXPANDER_TOGGLE, 3);
/// 更新「从本地安装包更新」折叠卡片展开/收起触发键。
pub const SETTINGS_EXPANDER_LOCAL_PACKAGE_KEY: u64 = encode_action_key(KIND_EXPANDER_TOGGLE, 4);
/// 圆角系统折叠卡片展开/收起触发键。
pub const SETTINGS_EXPANDER_CORNER_KEY: u64 = encode_action_key(KIND_EXPANDER_TOGGLE, 5);
/// 外观「动画」折叠卡片展开/收起触发键。
pub const SETTINGS_EXPANDER_ANIMATIONS_KEY: u64 = encode_action_key(KIND_EXPANDER_TOGGLE, 6);
/// 外观「外框与焦点」折叠卡片展开/收起触发键。
pub const SETTINGS_EXPANDER_OUTLINE_FOCUS_KEY: u64 = encode_action_key(KIND_EXPANDER_TOGGLE, 7);
/// 显示「帧率与呈现调度」折叠卡片展开/收起触发键（ADR-0136）。
pub const SETTINGS_EXPANDER_FRAME_PACING_KEY: u64 = encode_action_key(KIND_EXPANDER_TOGGLE, 8);
/// 显示「主动交互低延迟加速」开关确定性键（ADR-0136）。
pub const SETTINGS_SWITCH_LOW_LATENCY_INTERACTION_KEY: u64 =
    encode_action_key(KIND_LOW_LATENCY_INTERACTION, 0);
/// 外观「动画」折叠卡头总开关确定性键。
pub const SETTINGS_SWITCH_ANIMATIONS_MASTER_KEY: u64 = encode_action_key(KIND_ANIMATIONS_MASTER, 0);

/// 派生五分类动效独立速度 `Select` 下拉选择框的确定性键。
#[must_use]
pub const fn settings_motion_category_speed_key(category: unbound_anim::MotionCategory) -> u64 {
    encode_action_key(
        KIND_SELECT_DROPDOWN,
        (30_u32 + (category.index() as u32)) << 16,
    )
}

/// 派生五分类动效独立开关 `ToggleSwitch` 的确定性键。
#[must_use]
pub const fn settings_motion_category_toggle_key(category: unbound_anim::MotionCategory) -> u64 {
    encode_action_key(KIND_MOTION_CATEGORY_TOGGLE, category.index() as u32)
}

/// 计算指定索引 URL 镜像重写规则折叠卡的确定性节点键。
#[must_use]
pub const fn settings_mirror_rule_expander_key(idx: usize) -> u64 {
    encode_action_key(KIND_MIRROR_TOGGLE_EXPANDED, idx as u32)
}

/// 根据镜像规则稳定 `id` 派生 64 位确定性哈希键（用于可重排容器稳定锚定与跟焦）。
#[must_use]
pub fn mirror_rule_key_hash(rule_id: &str) -> u64 {
    let trimmed = rule_id.trim();
    mix_key(const_fnv1a_hash(trimmed, 0, 0), 0x4D49_5252)
}

/// 根据镜像规则稳定 `id` 计算折叠卡触发器的确定性节点键。
#[must_use]
pub fn settings_mirror_rule_expander_key_for_id(rule_id: &str) -> u64 {
    let h = (mirror_rule_key_hash(rule_id) & 0xFFFF_FFFF) as u32;
    encode_action_key(KIND_MIRROR_TOGGLE_EXPANDED_ID, h)
}

/// 根据镜像规则稳定 `id` 计算规则名称 `TextInput` 的确定性节点键。
#[must_use]
pub fn settings_mirror_rule_name_input_key(rule_id: &str) -> u64 {
    let h = (mirror_rule_key_hash(rule_id) & 0xFFFF_FFFF) as u32;
    encode_action_key(KIND_MIRROR_RULE_NAME_INPUT, h)
}

/// 根据镜像规则稳定 `id` 计算匹配域名 `TextInput` 的确定性节点键。
#[must_use]
pub fn settings_mirror_rule_hosts_input_key(rule_id: &str) -> u64 {
    let h = (mirror_rule_key_hash(rule_id) & 0xFFFF_FFFF) as u32;
    encode_action_key(KIND_MIRROR_RULE_HOSTS_INPUT, h)
}

/// 根据镜像规则稳定 `id` 计算目标地址/路径模板 `TextInput` 的确定性节点键。
#[must_use]
pub fn settings_mirror_rule_target_input_key(rule_id: &str) -> u64 {
    let h = (mirror_rule_key_hash(rule_id) & 0xFFFF_FFFF) as u32;
    encode_action_key(KIND_MIRROR_RULE_TARGET_INPUT, h)
}

/// 计算指定索引镜像规则重写模式 `Select` 的确定性节点键（兼容旧按索引查询）。
#[must_use]
pub const fn settings_mirror_rule_mode_select_key(idx: usize) -> u64 {
    encode_action_key(KIND_SELECT_DROPDOWN, (200_u32 + (idx as u32)) << 16)
}

/// 根据镜像规则稳定 `id` 计算重写模式 `Select` 的确定性节点键。
#[must_use]
pub fn settings_mirror_rule_mode_select_key_for_id(rule_id: &str) -> u64 {
    let h = (mirror_rule_key_hash(rule_id) & 0xFFFF_FFFF) as u32;
    encode_action_key(KIND_MIRROR_RULE_MODE_SELECT_ID, h)
}

fn parse_mirror_hosts_csv(raw: &str) -> Vec<String> {
    raw.split([',', ';', '\n'])
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .collect()
}

/// 生成指定镜像规则在 [`SettingsViewState::expanded_sections`] 中的折叠态标识键。
#[must_use]
pub fn mirror_rule_section_key(rule_id: &str, idx: usize) -> String {
    let trimmed = rule_id.trim();
    if trimmed.is_empty() {
        format!("network.mirror.idx-{idx}")
    } else {
        format!("network.mirror.{trimmed}")
    }
}
/// 常用网络请求超时预设（秒）。
pub const NETWORK_TIMEOUT_PRESETS: [u16; 5] = [10, 30, 60, 120, 300];

/// 宽屏默认侧边导航栏宽度（逻辑像素）。
pub const DEFAULT_SETTINGS_SIDEBAR_WIDTH: f32 = 260.0;
/// Win11 个性化设置页标题到吸顶实时预览卡的垂直间距（`19px`）。
const SETTINGS_HERO_TITLE_TO_PREVIEW_GAP: f32 = 19.0;
/// Win11 个性化设置页可滚动实时预览卡到首张设置卡的垂直间距（`18px`）。
const SETTINGS_HERO_PREVIEW_TO_CARDS_GAP: f32 = 18.0;
/// 窄视口（`< 760px`）自动收敛后的侧边导航栏宽度（逻辑像素）。
pub const NARROW_SETTINGS_SIDEBAR_WIDTH: f32 = 240.0;
/// 侧边导航栏宽度从 `260px` 自动收敛至 `240px` 的视口宽度断点（逻辑像素）。
pub const SETTINGS_SIDEBAR_NARROW_WIDTH_BREAKPOINT: f32 = 760.0;
/// 默认最大搜索联想结果数量。
pub const DEFAULT_SETTINGS_MAX_SEARCH_RESULTS: usize = 8;

/// 常用 UI 缩放快捷档位（100% 至 300%）。
pub const UI_SCALE_PRESETS: [f32; 5] = [1.0, 1.25, 1.5, 2.0, 3.0];
/// Win11 风格界面缩放下拉菜单档位（100% 至 350%，共 9 档，对齐 Windows 11 规范，禁止使用滑块）。
pub const UI_SCALE_DROPDOWN_PRESETS: [f32; 9] = [1.0, 1.25, 1.5, 1.75, 2.0, 2.25, 2.5, 3.0, 3.5];
/// 常用文字缩放倍率档位。
pub const FONT_SCALE_PRESETS: [f32; 6] = [0.75, 0.9, 1.0, 1.15, 1.25, 1.5];
/// 常规与动画帧率上限预设档位（ADR-0136）。
pub const BASE_FRAME_RATE_CAP_PRESETS: [FrameRateCap; 9] = [
    FrameRateCap::MatchDisplay,
    FrameRateCap::Fixed(30),
    FrameRateCap::Fixed(60),
    FrameRateCap::Fixed(90),
    FrameRateCap::Fixed(120),
    FrameRateCap::Fixed(144),
    FrameRateCap::Fixed(165),
    FrameRateCap::Fixed(240),
    FrameRateCap::Unlimited,
];
/// 主动交互低延迟频率上限预设档位（ADR-0136）。
pub const INTERACTIVE_FRAME_RATE_CAP_PRESETS: [InteractiveFrameRateCap; 5] = [
    InteractiveFrameRateCap::FollowInputWithCap(120),
    InteractiveFrameRateCap::FollowInputWithCap(240),
    InteractiveFrameRateCap::FollowInputWithCap(360),
    InteractiveFrameRateCap::MatchDisplay,
    InteractiveFrameRateCap::Unlimited,
];
/// 呈现同步模式预设档位（ADR-0136）。
pub const PRESENT_SYNC_MODE_PRESETS: [PresentSyncMode; 3] = [
    PresentSyncMode::Auto,
    PresentSyncMode::StrictVSync,
    PresentSyncMode::LowLatencyTearing,
];
/// 后台失焦降帧策略预设档位（`None` 表示不降帧，ADR-0030 / ADR-0136）。
pub const UNFOCUSED_IDLE_FPS_PRESETS: [Option<u32>; 5] =
    [None, Some(5), Some(10), Some(15), Some(30)];
/// 常用动画速度倍率档位（彻底废弃 `0.0x Off`，开关与速度解耦）。
pub const ANIMATION_SPEED_PRESETS: [f32; 6] = [0.5, 0.75, 1.0, 1.25, 1.5, 2.0];
/// 外框主宽度快捷预设档位（逻辑像素，受控范围 `1.0..=4.0px`，默认 `2.0px`）。
pub const OUTLINE_PRIMARY_WIDTH_PRESETS: [f32; 5] = [1.0, 1.5, 2.0, 3.0, 4.0];
/// 外扩贴合间距快捷预设档位（逻辑像素，受控范围 `0.0..=4.0px`，默认 `0.0px`）。
pub const OUTLINE_OUTSET_GAP_PRESETS: [f32; 5] = [0.0, 1.0, 2.0, 3.0, 4.0];
/// 常用背景不透明度档位。
pub const BG_OPACITY_PRESETS: [f32; 4] = [0.4, 0.6, 0.8, 1.0];
/// 常用自定义媒体背景模糊强度档位（默认 `0.0` 清晰直出）。
pub const BG_BLUR_PRESETS: [f32; 5] = [0.0, 0.25, 0.5, 0.75, 1.0];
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
/// 将线性 RGBA 颜色转换为 `0xRRGGBB` 24 位 sRGB 十六进制整数。
fn color_to_hex_rgb(color: Color) -> u32 {
    let to_u8 = |v: f32| -> u32 {
        (unbound_math::color::linear_to_srgb(v.clamp(0.0, 1.0)) * 255.0)
            .round()
            .clamp(0.0, 255.0) as u32
    };
    (to_u8(color.r) << 16) | (to_u8(color.g) << 8) | to_u8(color.b)
}

pub fn format_hex_rgb(rgb: u32) -> String {
    format!("#{:06X}", rgb & 0x00FF_FFFF)
}

/// 设置视图左侧导航栏背景材质模式。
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
    /// 只读操作系统透明效果策略（`false` 时顶部预览卡同步展示纯色降级效果）。
    pub system_transparency_enabled: bool,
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

    /// 注入实时帧率节拍遥测快照（通常来自 `AppContext::frame_pacing_telemetry()`）。
    #[must_use]
    pub const fn with_frame_pacing_telemetry(
        mut self,
        telemetry: Option<FramePacingTelemetry>,
    ) -> Self {
        self.frame_pacing_telemetry = telemetry;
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

/// 宿主向设置视图顶栏、内置模块或复合模块挂载专属控件或区块的对称结构化语义扩展插槽。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum SettingsExtensionSlot<'a> {
    /// 固定于内容区顶部、滚动区之外的全局横幅或暂存提交栏位点。
    ContentTopBanner,
    /// 紧随指定内置模块主选项区之后的扩展选项位点。
    ModuleExtraOptions(BuiltinSettingsModule),
    /// 指定内置模块底部的扩展区块位点。
    ModuleFooterSections(BuiltinSettingsModule),
    /// 复合模块整体末尾的扩展区块位点（附带复合模块稳定字符串 ID）。
    CompositeFooterSections(&'a str),
}

/// 宿主自定义模块、结构化插槽、顶层浮层、子页接管与侧栏徽标渲染钩子契约。
pub trait SettingsRenderHooks {
    /// 向设置视图顶栏、内置模块或复合模块指定语义扩展插槽注入宿主专属控件或区块。
    fn render_slot(&mut self, _view: &mut ViewBuilder<'_>, _slot: SettingsExtensionSlot<'_>) {}

    /// 渲染宿主通过 [`SettingsRegistry::register_module`] 注册的自定义业务模块。
    fn render_custom_module(
        &mut self,
        _view: &mut ViewBuilder<'_>,
        _custom_id: &str,
        _subpage: Option<&str>,
    ) {
    }

    /// 渲染于 `settings_page_scaffold` 之外的顶层非裁切模态弹窗或浮层。
    fn render_overlays(
        &mut self,
        _view: &mut ViewBuilder<'_>,
        _state: &SettingsState,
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
        _view: &mut ViewBuilder<'_>,
        _module_id: &SettingsModuleId,
        _subpage_id: &str,
    ) -> bool {
        false
    }

    /// 返回指定侧栏模块尾部展示的徽标（提示圆点或数字计数）；返回 `None` 表示无徽标。
    fn module_badge(&self, _module_id: &SettingsModuleId) -> Option<SettingsBadge> {
        None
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
    /// 判断指定 `action_key` 是否属于支持连续拖拽实时预览的设置页交互控件（如滑块、色盘）。
    #[must_use]
    pub const fn is_draggable_control_key(action_key: u64) -> bool {
        matches!(
            action_key,
            SETTINGS_SLIDER_CORNER_N_KEY
                | SETTINGS_SLIDER_OUTLINE_WIDTH_KEY
                | SETTINGS_SLIDER_OUTLINE_GAP_KEY
                | SETTINGS_SLIDER_BACKDROP_STRENGTH_KEY
                | SETTINGS_SLIDER_LOADING_DELAY_KEY
                | SETTINGS_SLIDER_TAB_FIXED_WIDTH_KEY
                | SETTINGS_ACCENT_COLOR_PICKER_KEY
        )
    }

    /// 从 [`AppContext`] 同步设置视图内文本输入框（搜索框、Hex 颜色输入框、路径与代理输入框）
    /// 的最新编辑值到 `view_state`（统一通过 [`SettingsRegistry::module_contains_builtin`] 识别单模块与复合模块）。
    pub fn sync_text_inputs(
        ctx: &AppContext,
        view_state: &mut SettingsViewState,
        registry: &SettingsRegistry,
    ) {
        if view_state.search_clear_pending {
            ctx.set_text_input_value(SETTINGS_SEARCH_INPUT_KEY, String::new());
            view_state.search_clear_pending = false;
        } else if let Some(query) = ctx.text_input_value(SETTINGS_SEARCH_INPUT_KEY) {
            if view_state.search_query != query {
                view_state.search_query = query;
                let has_query = !view_state.search_query.trim().is_empty();
                view_state.search_dropdown_open = has_query;
                view_state.search_highlighted_index = has_query.then_some(0);
            }
        }

        let has_appearance = registry
            .module_contains_builtin(&view_state.active_module, BuiltinSettingsModule::Appearance);
        let has_background = registry
            .module_contains_builtin(&view_state.active_module, BuiltinSettingsModule::Background);
        let has_network = registry
            .module_contains_builtin(&view_state.active_module, BuiltinSettingsModule::Network);
        let has_updates = registry
            .module_contains_builtin(&view_state.active_module, BuiltinSettingsModule::Updates);
        let has_prompts_and_behavior = registry.module_contains_builtin(
            &view_state.active_module,
            BuiltinSettingsModule::PromptsAndBehavior,
        );

        if has_appearance {
            let mut accent_hex_changed = false;
            if let Some(hex) = ctx.text_input_value(SETTINGS_ACCENT_HEX_INPUT_KEY) {
                if view_state.hex_input != hex {
                    view_state.hex_input = hex;
                    accent_hex_changed = true;
                }
            }
            if accent_hex_changed {
                if let Some(rgb) = parse_hex_rgb(&view_state.hex_input) {
                    let mut store = ctx.state_store_mut();
                    let picker = store.entry::<ColorPickerState>(SETTINGS_ACCENT_COLOR_PICKER_KEY);
                    if picker.active().is_none() {
                        picker.set_color(Color::from_hex(rgb));
                    }
                }
            } else {
                let picker_rgb = ctx
                    .state_store()
                    .get::<ColorPickerState>(SETTINGS_ACCENT_COLOR_PICKER_KEY)
                    .map(|picker| color_to_hex_rgb(picker.color()));
                if let Some(rgb) = picker_rgb {
                    let formatted = format_hex_rgb(rgb);
                    if view_state.hex_input != formatted {
                        view_state.hex_input = formatted.clone();
                        ctx.set_text_input_value(SETTINGS_ACCENT_HEX_INPUT_KEY, formatted);
                    }
                }
            }
            if let Some(n) = ctx.slider_value(SETTINGS_SLIDER_CORNER_N_KEY) {
                view_state.corner_custom_n_input = n;
            }
            if let Some(width) = ctx.slider_value(SETTINGS_SLIDER_OUTLINE_WIDTH_KEY) {
                view_state.outline_primary_width_input = width;
            }
            if let Some(gap) = ctx.slider_value(SETTINGS_SLIDER_OUTLINE_GAP_KEY) {
                view_state.outline_outset_gap_input = gap;
            }
            if let Some(tab_width) = ctx.slider_value(SETTINGS_SLIDER_TAB_FIXED_WIDTH_KEY) {
                view_state.tab_fixed_width_input = if tab_width.is_finite() {
                    tab_width.clamp(MIN_TAB_FIXED_WIDTH, MAX_TAB_FIXED_WIDTH)
                } else {
                    DEFAULT_TAB_FIXED_WIDTH
                };
            }
        }
        if has_background {
            if let Some(hex) = ctx.text_input_value(SETTINGS_BG_HEX_INPUT_KEY) {
                if view_state.bg_hex_input != hex {
                    view_state.bg_hex_input = hex;
                }
            }
            if let Some(path) = ctx.path_picker_value(SETTINGS_BG_PICTURE_PICKER_KEY) {
                if view_state.background_picture_path_input != path {
                    view_state.background_picture_path_input = path;
                }
            }
            if let Some(folder) = ctx.path_picker_value(SETTINGS_BG_SLIDESHOW_PICKER_KEY) {
                if view_state.background_slideshow_folder_input != folder {
                    view_state.background_slideshow_folder_input = folder;
                }
            }
            if let Some(video) = ctx.path_picker_value(SETTINGS_BG_VIDEO_PICKER_KEY) {
                if view_state.background_video_path_input != video {
                    view_state.background_video_path_input = video;
                }
            }
            if let Some(strength) = ctx.slider_value(SETTINGS_SLIDER_BACKDROP_STRENGTH_KEY) {
                view_state.backdrop_strength_input = sanitize_backdrop_strength(strength);
            }
        }
        if has_network {
            if let Some(host) = ctx.text_input_value(SETTINGS_PROXY_HOST_INPUT_KEY) {
                if view_state.proxy_host_input != host {
                    view_state.proxy_host_input = host;
                }
            }
            if let Some(port) = ctx.text_input_value(SETTINGS_PROXY_PORT_INPUT_KEY) {
                if view_state.proxy_port_input != port {
                    view_state.proxy_port_input = port;
                }
            }
            if let Some(bypass) = ctx.text_input_value(SETTINGS_PROXY_BYPASS_INPUT_KEY) {
                if view_state.proxy_bypass_input != bypass {
                    view_state.proxy_bypass_input = bypass;
                }
            }
        }
        if has_updates {
            if let Some(path) = ctx.path_picker_value(SETTINGS_UPDATE_LOCAL_PACKAGE_PICKER_KEY) {
                if view_state.local_package_path_input != path {
                    view_state.local_package_path_input = path;
                }
            }
            if let Some(sha256) = ctx.text_input_value(SETTINGS_UPDATE_LOCAL_SHA256_INPUT_KEY) {
                if view_state.local_package_sha256_input != sha256 {
                    view_state.local_package_sha256_input = sha256;
                }
            }
        }
        if has_prompts_and_behavior {
            if let Some(delay_f32) = ctx.slider_value(SETTINGS_SLIDER_LOADING_DELAY_KEY) {
                let snapped = if delay_f32.is_finite() {
                    let step = LOADING_DELAY_UI_STEP_MS as f32;
                    let steps = (delay_f32.clamp(0.0, MAX_LOADING_DELAY_UI_MS as f32) / step)
                        .round() as u32;
                    (steps * LOADING_DELAY_UI_STEP_MS).min(MAX_LOADING_DELAY_UI_MS)
                } else {
                    unbound_theme::DEFAULT_LOADING_FEEDBACK_DELAY_MS
                };
                view_state.loading_delay_ms_input = snapped;
            }
        }
        let default_cfg = SettingsViewConfig::default();
        let _ =
            SettingsSidebarReorderOps::sync_inline_rename(ctx, view_state, registry, &default_cfg);
    }

    /// 双向同步每条镜像规则的名称、匹配域名与目标地址输入框到 `SettingsState`（支持实时预览与编辑保真）。
    pub fn sync_mirror_rule_inputs(
        ctx: &AppContext,
        state: &mut SettingsState,
        view_state: &mut SettingsViewState,
    ) {
        let mut active_ids = std::collections::BTreeSet::new();
        for rule in &mut state.network.mirror_rules {
            active_ids.insert(rule.id.clone());
            let name_key = settings_mirror_rule_name_input_key(&rule.id);
            let hosts_key = settings_mirror_rule_hosts_input_key(&rule.id);
            let target_key = settings_mirror_rule_target_input_key(&rule.id);
            let seeded = view_state.mirror_hosts_inputs.contains_key(&rule.id);

            if !seeded || ctx.text_input_value(name_key).is_none() {
                ctx.set_text_input_value(name_key, rule.name.clone());
            } else if let Some(val) = ctx.text_input_value(name_key) {
                if val != rule.name {
                    rule.name = val;
                    state.network.is_dirty = true;
                    view_state.network_save_error = None;
                }
            }

            if !seeded || ctx.text_input_value(hosts_key).is_none() {
                let joined = rule.source_hosts.join(", ");
                ctx.set_text_input_value(hosts_key, joined.clone());
                view_state
                    .mirror_hosts_inputs
                    .insert(rule.id.clone(), joined);
            } else if let Some(val) = ctx.text_input_value(hosts_key) {
                let prev = view_state
                    .mirror_hosts_inputs
                    .get(&rule.id)
                    .cloned()
                    .unwrap_or_else(|| rule.source_hosts.join(", "));
                if val != prev {
                    view_state
                        .mirror_hosts_inputs
                        .insert(rule.id.clone(), val.clone());
                    rule.source_hosts = parse_mirror_hosts_csv(&val);
                    state.network.is_dirty = true;
                    view_state.network_save_error = None;
                }
            }

            if !seeded || ctx.text_input_value(target_key).is_none() {
                ctx.set_text_input_value(target_key, rule.target.clone());
            } else if let Some(val) = ctx.text_input_value(target_key) {
                if val != rule.target {
                    rule.target = val;
                    state.network.is_dirty = true;
                    view_state.network_save_error = None;
                }
            }
        }
        view_state
            .mirror_hosts_inputs
            .retain(|id, _| active_ids.contains(id));
    }

    /// 消费新建镜像规则产生的待聚焦目标键，并向 [`AppContext`] 发起聚焦与滚动可见请求。
    pub fn apply_pending_mirror_focus(
        ctx: &mut AppContext,
        view_state: &mut SettingsViewState,
    ) -> Option<u64> {
        let key = view_state.pending_mirror_focus_key.take()?;
        ctx.request_focus = Some((key, unbound_input::FocusCause::Programmatic));
        ctx.request_bring_into_view(key);
        Some(key)
    }

    /// 将应用事件归约至镜像规则正交可重排容器，并在重排提交时返回 [`SettingsEvent::MirrorRuleReordered`]。
    pub fn handle_mirror_reorder_event(
        state: &SettingsState,
        view_state: &mut SettingsViewState,
        event: &unbound_app::AppEvent,
        ctx: &mut AppContext,
    ) -> Option<SettingsEvent> {
        let entries: Vec<(u64, &str, bool)> = state
            .network
            .mirror_rules
            .iter()
            .enumerate()
            .map(|(idx, rule)| {
                let id = mirror_rule_key_hash(&rule.id);
                let expanded =
                    view_state.is_section_expanded(&mirror_rule_section_key(&rule.id, idx));
                (id, rule.name.as_str(), expanded)
            })
            .collect();
        let metas: Vec<ReorderableItemMeta<'_>> = entries
            .iter()
            .map(|(id, label, expanded)| ReorderableItemMeta::new(*id, label, *expanded))
            .collect();
        let outcome = reduce_reorderable_list_event(
            SETTINGS_MIRROR_RULES_LIST_KEY,
            &mut view_state.mirror_reorder,
            &metas,
            event,
            ctx,
        )?;
        outcome.moved.map(|mv| SettingsEvent::MirrorRuleReordered {
            from: mv.from_index,
            to: mv.to_index,
        })
    }

    /// 处理设置搜索框聚焦时的键盘导航事件（`ArrowDown` / `ArrowUp` 切换高亮、`Enter` 跳转、`Esc` 清空）。
    #[must_use]
    pub fn handle_key_event(
        key: AppKey,
        modifiers: Modifiers,
        view_state: &mut SettingsViewState,
        registry: &SettingsRegistry,
        ctx: &AppContext,
        locale: Locale,
    ) -> SettingsKeyOutcome {
        Self::handle_key_event_with_max_results(
            key,
            modifiers,
            view_state,
            registry,
            ctx,
            locale,
            DEFAULT_SETTINGS_MAX_SEARCH_RESULTS,
        )
    }

    /// 结合运行期 [`SettingsState`] 处理设置搜索框聚焦时的键盘导航事件。
    #[must_use]
    pub fn handle_key_event_for_state(
        key: AppKey,
        modifiers: Modifiers,
        state: &SettingsState,
        view_state: &mut SettingsViewState,
        registry: &SettingsRegistry,
        ctx: &AppContext,
        locale: Locale,
    ) -> SettingsKeyOutcome {
        Self::handle_key_event_for_state_with_max_results(
            key,
            modifiers,
            state,
            view_state,
            registry,
            ctx,
            locale,
            DEFAULT_SETTINGS_MAX_SEARCH_RESULTS,
        )
    }

    /// 结合运行期 [`SettingsState`] 并指定最大搜索联想条数处理设置搜索框键盘事件。
    #[must_use]
    #[expect(clippy::too_many_arguments)]
    pub fn handle_key_event_for_state_with_max_results(
        key: AppKey,
        modifiers: Modifiers,
        state: &SettingsState,
        view_state: &mut SettingsViewState,
        registry: &SettingsRegistry,
        ctx: &AppContext,
        locale: Locale,
        max_results: usize,
    ) -> SettingsKeyOutcome {
        Self::handle_key_event_internal(
            key,
            modifiers,
            Some(state),
            view_state,
            registry,
            ctx,
            locale,
            max_results,
        )
    }

    /// 指定最大搜索联想条数处理设置搜索框键盘事件（`ArrowDown` / `ArrowUp` / `Enter` / `Esc`）。
    #[must_use]
    pub fn handle_key_event_with_max_results(
        key: AppKey,
        modifiers: Modifiers,
        view_state: &mut SettingsViewState,
        registry: &SettingsRegistry,
        ctx: &AppContext,
        locale: Locale,
        max_results: usize,
    ) -> SettingsKeyOutcome {
        Self::handle_key_event_internal(
            key,
            modifiers,
            None,
            view_state,
            registry,
            ctx,
            locale,
            max_results,
        )
    }

    #[expect(clippy::too_many_arguments)]
    fn handle_key_event_internal(
        key: AppKey,
        modifiers: Modifiers,
        state: Option<&SettingsState>,
        view_state: &mut SettingsViewState,
        registry: &SettingsRegistry,
        ctx: &AppContext,
        locale: Locale,
        max_results: usize,
    ) -> SettingsKeyOutcome {
        if key == AppKey::Escape
            && view_state.sidebar_reorder.is_any_drag_active()
            && SettingsSidebarReorderOps::cancel_active_drags(ctx, view_state)
        {
            return SettingsKeyOutcome::Consumed;
        }
        if key == AppKey::Escape && view_state.sidebar_reorder.context_menu.is_open() {
            view_state.sidebar_reorder.close_context_menu();
            return SettingsKeyOutcome::Consumed;
        }
        if !registry.search_enabled()
            || ctx.focused_raw() != Some(SETTINGS_SEARCH_INPUT_KEY)
            || modifiers.ctrl
            || modifiers.alt
            || modifiers.meta
        {
            return SettingsKeyOutcome::Ignored;
        }

        if !view_state.search_clear_pending {
            if let Some(query) = ctx.text_input_value(SETTINGS_SEARCH_INPUT_KEY) {
                if view_state.search_query != query {
                    view_state.search_query = query;
                    let has_query = !view_state.search_query.trim().is_empty();
                    view_state.search_dropdown_open = has_query;
                    view_state.search_highlighted_index = has_query.then_some(0);
                }
            }
        }

        match key {
            AppKey::Escape => {
                if view_state.search_query.is_empty() && !view_state.search_dropdown_open {
                    return SettingsKeyOutcome::Ignored;
                }
                view_state.clear_search();
                ctx.set_text_input_value(SETTINGS_SEARCH_INPUT_KEY, String::new());
                view_state.search_clear_pending = false;
                SettingsKeyOutcome::Consumed
            }
            AppKey::Down => {
                if view_state.search_query.trim().is_empty() {
                    return SettingsKeyOutcome::Ignored;
                }
                let hits = if let Some(s) = state {
                    SettingsSearchIndex::search_for_state(
                        registry,
                        s,
                        &view_state.search_query,
                        locale,
                        max_results.max(1),
                    )
                } else {
                    SettingsSearchIndex::search(
                        registry,
                        &view_state.search_query,
                        locale,
                        max_results.max(1),
                    )
                };
                if hits.is_empty() {
                    return SettingsKeyOutcome::Ignored;
                }
                view_state.search_dropdown_open = true;
                view_state.search_highlighted_index = match view_state.search_highlighted_index {
                    Some(idx) => Some((idx + 1) % hits.len()),
                    None => Some(0),
                };
                SettingsKeyOutcome::Consumed
            }
            AppKey::Up => {
                if view_state.search_query.trim().is_empty() {
                    return SettingsKeyOutcome::Ignored;
                }
                let hits = if let Some(s) = state {
                    SettingsSearchIndex::search_for_state(
                        registry,
                        s,
                        &view_state.search_query,
                        locale,
                        max_results.max(1),
                    )
                } else {
                    SettingsSearchIndex::search(
                        registry,
                        &view_state.search_query,
                        locale,
                        max_results.max(1),
                    )
                };
                if hits.is_empty() {
                    return SettingsKeyOutcome::Ignored;
                }
                view_state.search_dropdown_open = true;
                view_state.search_highlighted_index = match view_state.search_highlighted_index {
                    Some(0) | None => Some(hits.len() - 1),
                    Some(idx) => Some(idx.min(hits.len() - 1) - 1),
                };
                SettingsKeyOutcome::Consumed
            }
            AppKey::Enter => {
                if view_state.search_query.trim().is_empty() {
                    return SettingsKeyOutcome::Ignored;
                }
                let hits = if let Some(s) = state {
                    SettingsSearchIndex::search_for_state(
                        registry,
                        s,
                        &view_state.search_query,
                        locale,
                        max_results.max(1),
                    )
                } else {
                    SettingsSearchIndex::search(
                        registry,
                        &view_state.search_query,
                        locale,
                        max_results.max(1),
                    )
                };
                if hits.is_empty() {
                    return SettingsKeyOutcome::Ignored;
                }
                let idx = view_state
                    .search_highlighted_index
                    .unwrap_or(0)
                    .min(hits.len() - 1);
                let hit = &hits[idx];
                view_state.navigate_to_hit(hit);
                ctx.set_text_input_value(SETTINGS_SEARCH_INPUT_KEY, String::new());
                view_state.search_clear_pending = false;
                SettingsKeyOutcome::Event(SettingsEvent::ModuleNavigated {
                    module_id: hit.module_id.clone(),
                    subpage_id: hit.subpage_id.clone(),
                })
            }
            _ => SettingsKeyOutcome::Ignored,
        }
    }

    /// 处理设置侧边栏排序与内联重命名的键盘按键（含 `Esc` 拖拽回滚、菜单关闭、内联重命名 `Enter`/`Esc`）。
    #[must_use]
    pub fn handle_reorder_key_event(
        key: AppKey,
        modifiers: Modifiers,
        ctx: &AppContext,
        view_state: &mut SettingsViewState,
        registry: &SettingsRegistry,
        config: &SettingsViewConfig<'_>,
    ) -> SettingsKeyOutcome {
        let out = SettingsSidebarReorderOps::handle_key_event(
            key, modifiers, ctx, view_state, registry, config,
        );
        SettingsSidebarReorderOps::sync_cached_overlays(ctx, view_state, config);
        out
    }

    /// 处理由 `REORDER_MOVE_{UP,DOWN,TOP,BOTTOM}` 命令分发的侧边栏/底栏/镜像规则键盘重排。
    #[must_use]
    pub fn handle_reorder_command(
        command_id: &str,
        ctx: &AppContext,
        state: &SettingsState,
        view_state: &mut SettingsViewState,
        registry: &SettingsRegistry,
        config: &SettingsViewConfig<'_>,
    ) -> SidebarReorderOutcome {
        let out = SettingsSidebarReorderOps::handle_reorder_command(
            ctx, state, view_state, registry, config, command_id,
        );
        SettingsSidebarReorderOps::sync_cached_overlays(ctx, view_state, config);
        out
    }

    /// 处理侧边栏与镜像规则列表指针按下事件（开启 `4dp` 延迟拖拽会话，未超阈值抬起保持原点击切页/展开语义）。
    #[must_use]
    pub fn handle_reorder_pointer_down(
        hit_key: u64,
        pos: Vec2,
        ctx: &AppContext,
        state: &SettingsState,
        view_state: &mut SettingsViewState,
        registry: &SettingsRegistry,
        config: &SettingsViewConfig<'_>,
    ) -> SidebarReorderOutcome {
        SettingsSidebarReorderOps::handle_pointer_down(
            ctx,
            state,
            view_state,
            registry,
            config,
            Some(hit_key),
            pos,
        )
    }

    /// 处理侧边栏与镜像规则列表指针移动事件（`4dp` 阈值激活、`25%-50%-25%` 落点判定、`24dp` 边缘自动滚动与零脏标 Preview）。
    #[must_use]
    pub fn handle_reorder_pointer_move(
        pos: Vec2,
        ctx: &AppContext,
        state: &SettingsState,
        view_state: &mut SettingsViewState,
        registry: &SettingsRegistry,
        config: &SettingsViewConfig<'_>,
        dt_secs: f32,
    ) -> SidebarReorderOutcome {
        let out = SettingsSidebarReorderOps::handle_pointer_move(
            ctx, state, view_state, registry, config, pos, dt_secs,
        );
        SettingsSidebarReorderOps::sync_cached_overlays(ctx, view_state, config);
        out
    }

    /// 处理侧边栏与镜像规则列表指针抬起事件（唯一 Commit 点：提交排序覆盖层或发射 `MirrorRuleReordered`）。
    #[must_use]
    pub fn handle_reorder_pointer_up(
        pos: Vec2,
        ctx: &AppContext,
        state: &SettingsState,
        view_state: &mut SettingsViewState,
        registry: &SettingsRegistry,
        config: &SettingsViewConfig<'_>,
    ) -> SidebarReorderOutcome {
        let out = SettingsSidebarReorderOps::handle_pointer_up(
            ctx, state, view_state, registry, config, pos,
        );
        SettingsSidebarReorderOps::sync_cached_overlays(ctx, view_state, config);
        out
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
        view_state: &mut SettingsViewState,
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
        if let Some(idx) = match_idx(SETTINGS_SELECT_SURFACE_STYLE_KEY, 4) {
            let style = match idx {
                0 => SurfaceStyle::Acrylic,
                1 => SurfaceStyle::Solid,
                2 => SurfaceStyle::Translucent,
                3 => SurfaceStyle::Flat,
                _ => return None,
            };
            return Some(SettingsEvent::SurfaceStyleChanged(style));
        }
        if let Some(idx) = match_idx(SETTINGS_SELECT_CORNER_PRESET_KEY, 5) {
            let preset = match idx {
                0 => CornerPreset::Sharp,
                1 => CornerPreset::CssRound,
                2 => CornerPreset::XiaomiAlive,
                3 => CornerPreset::IosSquircle,
                4 => CornerPreset::Custom,
                _ => return None,
            };
            return Some(SettingsEvent::CornerPresetChanged(preset));
        }
        if let Some(idx) = match_idx(SETTINGS_SELECT_CORNER_SCALE_KEY, 4) {
            let scale = match idx {
                0 => CornerRadiusScale::None,
                1 => CornerRadiusScale::Compact,
                2 => CornerRadiusScale::Standard,
                3 => CornerRadiusScale::Generous,
                _ => return None,
            };
            return Some(SettingsEvent::CornerRadiusScaleChanged(scale));
        }
        if let Some(idx) = match_idx(SETTINGS_SELECT_FOCUS_POLICY_KEY, 2) {
            let policy = match idx {
                0 => FocusVisualPolicy::Auto,
                1 => FocusVisualPolicy::Always,
                _ => return None,
            };
            return Some(SettingsEvent::FocusVisualPolicyChanged(policy));
        }
        if let Some(idx) = match_idx(SETTINGS_SELECT_TAB_WIDTH_MODE_KEY, 2) {
            let mode = match idx {
                0 => TabWidthModePreference::Adaptive,
                1 => TabWidthModePreference::Fixed,
                _ => return None,
            };
            return Some(SettingsEvent::TabWidthModeChanged(mode));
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
        if let Some(idx) = match_idx(SETTINGS_SELECT_BG_MODE_KEY, 5) {
            let mode = match idx {
                0 => BackgroundMode::FollowDesktop,
                1 => BackgroundMode::Picture,
                2 => BackgroundMode::SolidColor,
                3 => BackgroundMode::Slideshow,
                4 => BackgroundMode::Video,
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
        if let Some(idx) = match_idx(SETTINGS_SELECT_BG_BLUR_KEY, BG_BLUR_PRESETS.len()) {
            let mut bg = state.background.clone();
            bg.blur_strength = BG_BLUR_PRESETS[idx];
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
        if let Some(idx) = match_idx(
            SETTINGS_SELECT_BASE_FRAME_CAP_KEY,
            BASE_FRAME_RATE_CAP_PRESETS.len(),
        ) {
            let mut pacing = state.display.sanitized_frame_pacing();
            pacing.base_cap = BASE_FRAME_RATE_CAP_PRESETS[idx];
            return Some(SettingsEvent::FramePacingChanged(pacing));
        }
        if let Some(idx) = match_idx(
            SETTINGS_SELECT_INTERACTIVE_FRAME_CAP_KEY,
            INTERACTIVE_FRAME_RATE_CAP_PRESETS.len(),
        ) {
            let mut pacing = state.display.sanitized_frame_pacing();
            pacing.interactive_cap = INTERACTIVE_FRAME_RATE_CAP_PRESETS[idx];
            return Some(SettingsEvent::FramePacingChanged(pacing));
        }
        if let Some(idx) = match_idx(
            SETTINGS_SELECT_PRESENT_SYNC_MODE_KEY,
            PRESENT_SYNC_MODE_PRESETS.len(),
        ) {
            let mut pacing = state.display.sanitized_frame_pacing();
            pacing.present_sync_mode = PRESENT_SYNC_MODE_PRESETS[idx];
            return Some(SettingsEvent::FramePacingChanged(pacing));
        }
        if let Some(idx) = match_idx(
            SETTINGS_SELECT_UNFOCUSED_IDLE_FPS_KEY,
            UNFOCUSED_IDLE_FPS_PRESETS.len(),
        ) {
            let mut pacing = state.display.sanitized_frame_pacing();
            pacing.unfocused_idle_fps = UNFOCUSED_IDLE_FPS_PRESETS[idx];
            return Some(SettingsEvent::FramePacingChanged(pacing));
        }
        if let Some(idx) = match_idx(SETTINGS_SELECT_LOCALE_KEY, registry.locales().len()) {
            let option = registry.locales().get(idx)?;
            return Some(SettingsEvent::LocaleChanged(option.tag.clone()));
        }
        if let Some(idx) = match_idx(
            SETTINGS_SELECT_DATE_TIME_REGION_KEY,
            DateTimeRegionPolicy::ALL.len(),
        ) {
            let mut dt = state.language.date_time;
            dt.region_policy = DateTimeRegionPolicy::from_index(idx);
            return Some(SettingsEvent::DateTimeFormatChanged(dt));
        }
        if let Some(idx) = match_idx(
            SETTINGS_SELECT_DATE_FORMAT_KEY,
            DateFormatPreference::ALL.len(),
        ) {
            let mut dt = state.language.date_time;
            dt.date_format = DateFormatPreference::from_index(idx);
            return Some(SettingsEvent::DateTimeFormatChanged(dt));
        }
        if let Some(idx) = match_idx(
            SETTINGS_SELECT_CLOCK_FORMAT_KEY,
            TimeClockPreference::ALL.len(),
        ) {
            let mut dt = state.language.date_time;
            dt.clock_format = TimeClockPreference::from_index(idx);
            return Some(SettingsEvent::DateTimeFormatChanged(dt));
        }
        if let Some(idx) = match_idx(
            SETTINGS_SELECT_SECONDS_DISPLAY_KEY,
            TimeSecondsPreference::ALL.len(),
        ) {
            let mut dt = state.language.date_time;
            dt.seconds_display = TimeSecondsPreference::from_index(idx);
            return Some(SettingsEvent::DateTimeFormatChanged(dt));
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
        for category in unbound_anim::MotionCategory::ALL {
            if let Some(idx) = match_idx(
                settings_motion_category_speed_key(category),
                ANIMATION_SPEED_PRESETS.len() + 1,
            ) {
                let mut motion = state.motion.clone();
                motion.categories.get_mut(category).speed_scale = if idx == 0 {
                    None
                } else {
                    Some(ANIMATION_SPEED_PRESETS[idx - 1])
                };
                return Some(SettingsEvent::MotionChanged(motion));
            }
        }
        if let Some(idx) = match_idx(SETTINGS_SELECT_NETWORK_PROFILE_KEY, 2) {
            let mode = match idx {
                0 => NetworkProfileMode::Shared,
                1 => NetworkProfileMode::AppOverride,
                _ => return None,
            };
            return Some(SettingsEvent::NetworkProfileModeChanged(mode));
        }
        if let Some(idx) = match_idx(SETTINGS_SELECT_PROXY_MODE_KEY, 3) {
            let mode = match idx {
                0 => ProxyMode::Auto,
                1 => ProxyMode::Manual,
                2 => ProxyMode::Direct,
                _ => return None,
            };
            let mut draft = state.network.clone();
            draft.proxy.mode = mode;
            draft.is_dirty = true;
            return Some(SettingsEvent::NetworkSettingsDraftChanged(draft));
        }
        if let Some(idx) = match_idx(SETTINGS_SELECT_MIRROR_ROUTING_KEY, 3) {
            let mode = match idx {
                0 => MirrorRoutingMode::Auto,
                1 => MirrorRoutingMode::DirectOnly,
                2 => MirrorRoutingMode::MirrorFirst,
                _ => return None,
            };
            let mut draft = state.network.clone();
            draft.mirror_routing_mode = mode;
            draft.is_dirty = true;
            return Some(SettingsEvent::NetworkSettingsDraftChanged(draft));
        }
        let presets = MirrorRuleView::multi_source_presets();
        if let Some(idx) = match_idx(SETTINGS_SELECT_MIRROR_PRESET_KEY, presets.len()) {
            let preset = &presets[idx];
            let mut draft = state.network.clone();
            let inserted_idx = draft.add_mirror_rule_from_preset(preset);
            draft.is_dirty = true;
            if let Some(added) = draft.mirror_rules.get(inserted_idx) {
                let sec_key = mirror_rule_section_key(&added.id, inserted_idx);
                view_state.expanded_sections.insert(sec_key);
                view_state.pending_mirror_focus_key =
                    Some(settings_mirror_rule_target_input_key(&added.id));
            }
            view_state.network_save_error = None;
            return Some(SettingsEvent::NetworkSettingsDraftChanged(draft));
        }
        for (idx, existing_rule) in state.network.mirror_rules.iter().enumerate() {
            let mode_idx = match_idx(
                settings_mirror_rule_mode_select_key_for_id(&existing_rule.id),
                3,
            )
            .or_else(|| match_idx(settings_mirror_rule_mode_select_key(idx), 3));
            if let Some(mode_idx) = mode_idx {
                let mut draft = state.network.clone();
                let rule = draft.mirror_rules.get_mut(idx)?;
                rule.mode = match mode_idx {
                    1 => MirrorRewriteMode::HostReplace,
                    2 => MirrorRewriteMode::PathTemplate,
                    _ => MirrorRewriteMode::PrefixWrap,
                };
                draft.is_dirty = true;
                view_state.network_save_error = None;
                return Some(SettingsEvent::NetworkSettingsDraftChanged(draft));
            }
        }
        if let Some(idx) = match_idx(SETTINGS_SELECT_PROXY_PROTOCOL_KEY, 3) {
            let protocol = match idx {
                0 => ProxyProtocol::Http,
                1 => ProxyProtocol::Https,
                2 => ProxyProtocol::Socks5,
                _ => return None,
            };
            let mut draft = state.network.clone();
            draft.proxy.protocol = protocol;
            draft.is_dirty = true;
            return Some(SettingsEvent::NetworkSettingsDraftChanged(draft));
        }
        if let Some(idx) = match_idx(
            SETTINGS_SELECT_NETWORK_TIMEOUT_KEY,
            NETWORK_TIMEOUT_PRESETS.len(),
        ) {
            let secs = *NETWORK_TIMEOUT_PRESETS.get(idx)?;
            let mut draft = state.network.clone();
            draft.proxy.timeout_secs = secs;
            draft.is_dirty = true;
            return Some(SettingsEvent::NetworkSettingsDraftChanged(draft));
        }
        if let Some(idx) = match_idx(SETTINGS_SELECT_UPDATE_CHANNEL_KEY, 3) {
            let channel = match idx {
                0 => UpdateChannel::Stable,
                1 => UpdateChannel::Beta,
                2 => UpdateChannel::Nightly,
                _ => return None,
            };
            return Some(SettingsEvent::UpdateSettingsChanged {
                channel,
                auto_check: state.updates.auto_check,
                apply_on_exit: state.updates.apply_on_exit,
            });
        }
        if let Some(idx) = match_idx(SETTINGS_SELECT_WINDOW_CLOSE_KEY, 3) {
            let action = match idx {
                0 => None,
                1 => Some(PROMPT_ACTION_WINDOW_CLOSE_MINIMIZE_TO_TRAY.to_owned()),
                2 => Some(PROMPT_ACTION_WINDOW_CLOSE_EXIT.to_owned()),
                _ => return None,
            };
            return Some(SettingsEvent::WindowCloseBehaviorChanged(action));
        }
        if let Some(idx) = match_idx(SETTINGS_SELECT_DEVTOOLS_POLICY_KEY, 3) {
            let policy = match idx {
                0 => DevToolsPolicy::Enabled,
                1 => DevToolsPolicy::HotkeyOnly,
                2 => DevToolsPolicy::Disabled,
                _ => return None,
            };
            return Some(SettingsEvent::DevToolsPolicyChanged(policy));
        }
        let prompt_reg = registry.prompt_decisions();
        let generic_entries = state
            .prompts_and_behavior
            .prompt_decisions
            .generic_list_entries(prompt_reg);
        for (row_idx, rec) in generic_entries.iter().enumerate() {
            if let Some(desc) = prompt_reg.get(&rec.prompt_id) {
                if desc.actions.is_empty() {
                    continue;
                }
                let select_key = settings_prompt_decision_select_key(row_idx);
                if let Some(opt_idx) = match_idx(select_key, desc.actions.len() + 1) {
                    if let Some(action) = desc.actions.get(opt_idx) {
                        return Some(SettingsEvent::PromptDecisionChanged {
                            prompt_id: rec.prompt_id.clone(),
                            action_id: action.action_id.clone(),
                            scope: desc.scope,
                        });
                    }
                    return Some(SettingsEvent::PromptDecisionForgotten(
                        rec.prompt_id.clone(),
                    ));
                }
            }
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
        if action_key == SETTINGS_EXPANDER_CORNER_KEY {
            view_state.toggle_section("appearance.corner_system");
            return None;
        }
        if action_key == SETTINGS_EXPANDER_OUTLINE_FOCUS_KEY {
            view_state.toggle_section("appearance.outline_focus");
            return None;
        }
        if action_key == SETTINGS_EXPANDER_ANIMATIONS_KEY {
            view_state.toggle_section("appearance.animations");
            return None;
        }
        if action_key == SETTINGS_EXPANDER_FRAME_PACING_KEY {
            view_state.toggle_section("display.frame_pacing");
            return None;
        }
        if action_key == SETTINGS_SLIDER_CORNER_N_KEY {
            return Some(SettingsEvent::CornerCustomNChanged(
                view_state.corner_custom_n_input,
            ));
        }
        if action_key == SETTINGS_SLIDER_OUTLINE_WIDTH_KEY {
            return Some(SettingsEvent::OutlinePrimaryWidthChanged(
                view_state.outline_primary_width_input,
            ));
        }
        if action_key == SETTINGS_SLIDER_OUTLINE_GAP_KEY {
            return Some(SettingsEvent::OutlineOutsetGapChanged(
                view_state.outline_outset_gap_input,
            ));
        }
        if action_key == SETTINGS_SLIDER_BACKDROP_STRENGTH_KEY {
            return Some(SettingsEvent::BackdropStrengthChanged(
                sanitize_backdrop_strength(view_state.backdrop_strength_input),
            ));
        }
        if action_key == SETTINGS_SLIDER_LOADING_DELAY_KEY {
            let mut next = state.prompts_and_behavior.loading_feedback.clone();
            next.delay_ms = view_state
                .loading_delay_ms_input
                .min(MAX_LOADING_DELAY_UI_MS);
            return Some(SettingsEvent::LoadingFeedbackChanged(next.normalized()));
        }
        if action_key == SETTINGS_SLIDER_TAB_FIXED_WIDTH_KEY {
            return Some(SettingsEvent::TabFixedWidthChanged(
                view_state.tab_fixed_width_input,
            ));
        }
        if action_key == SETTINGS_ACCENT_COLOR_PICKER_KEY {
            let rgb = parse_hex_rgb(&view_state.hex_input)?;
            view_state.hex_input = format_hex_rgb(rgb);
            return Some(SettingsEvent::AccentModeChanged(AccentMode::Custom(rgb)));
        }
        if action_key == SETTINGS_NAV_DRAWER_TOGGLE_KEY {
            view_state.nav_drawer_open = !view_state.nav_drawer_open;
            return None;
        }
        if action_key == SETTINGS_NAV_DRAWER_SCRIM_KEY {
            view_state.nav_drawer_open = false;
            return None;
        }
        if action_key == SETTINGS_EXPANDER_RELEASE_NOTES_KEY {
            let next = !state.updates.release_notes_expanded;
            return Some(SettingsEvent::UpdateReleaseNotesToggled(next));
        }
        if action_key == SETTINGS_EXPANDER_MANUAL_DOWNLOAD_KEY {
            let next = !state.updates.effective_manual_download_expanded();
            return Some(SettingsEvent::UpdateManualDownloadToggled(next));
        }
        if action_key == SETTINGS_EXPANDER_LOCAL_PACKAGE_KEY {
            let next = !state.updates.local_package_expanded;
            return Some(SettingsEvent::UpdateLocalPackageToggled(next));
        }
        if action_key == PathPickerDesc::browse_key(SETTINGS_BG_PICTURE_PICKER_KEY) {
            return Some(SettingsEvent::BrowsePictureRequested);
        }
        if action_key == PathPickerDesc::input_key(SETTINGS_BG_PICTURE_PICKER_KEY) {
            let trimmed = view_state.background_picture_path_input.trim();
            let mut bg = state.background.clone();
            bg.mode = BackgroundMode::Picture;
            if trimmed.is_empty() {
                bg.picture_path = None;
            } else {
                bg.picture_path = Some(trimmed.to_owned());
                bg.push_recent_picture(trimmed.to_owned());
            }
            return Some(SettingsEvent::BackgroundChanged(bg));
        }
        if action_key == PathPickerDesc::browse_key(SETTINGS_BG_SLIDESHOW_PICKER_KEY) {
            return Some(SettingsEvent::BrowseSlideshowFolderRequested);
        }
        if action_key == PathPickerDesc::input_key(SETTINGS_BG_SLIDESHOW_PICKER_KEY) {
            let trimmed = view_state.background_slideshow_folder_input.trim();
            let mut bg = state.background.clone();
            bg.mode = BackgroundMode::Slideshow;
            bg.slideshow_folder = (!trimmed.is_empty()).then(|| trimmed.to_owned());
            return Some(SettingsEvent::BackgroundChanged(bg));
        }
        if action_key == PathPickerDesc::browse_key(SETTINGS_BG_VIDEO_PICKER_KEY) {
            return Some(SettingsEvent::BrowseVideoRequested);
        }
        if action_key == PathPickerDesc::input_key(SETTINGS_BG_VIDEO_PICKER_KEY) {
            let trimmed = view_state.background_video_path_input.trim();
            let mut bg = state.background.clone();
            bg.mode = BackgroundMode::Video;
            bg.video_path = (!trimmed.is_empty()).then(|| trimmed.to_owned());
            return Some(SettingsEvent::BackgroundChanged(bg));
        }
        if action_key == PathPickerDesc::browse_key(SETTINGS_UPDATE_LOCAL_PACKAGE_PICKER_KEY) {
            return Some(SettingsEvent::UpdateBrowseLocalPackageRequested);
        }
        if action_key == PathPickerDesc::input_key(SETTINGS_UPDATE_LOCAL_PACKAGE_PICKER_KEY) {
            return Some(SettingsEvent::UpdateLocalPackagePathChanged(
                view_state.local_package_path_input.clone(),
            ));
        }
        if action_key == SETTINGS_UPDATE_LOCAL_SHA256_INPUT_KEY {
            return Some(SettingsEvent::UpdateLocalPackageSha256Changed(
                view_state.local_package_sha256_input.clone(),
            ));
        }
        if let Some(ev) = Self::decode_select_option(action_key, state, view_state, registry) {
            return Some(ev);
        }
        if !view_state.search_query.trim().is_empty() {
            let hits = SettingsSearchIndex::search_for_state(
                registry,
                state,
                &view_state.search_query,
                locale,
                usize::MAX,
            );
            if let Some(hit_idx) = (0..hits.len()).find(|&idx| {
                input_dropdown_row_node(SETTINGS_SEARCH_DROPDOWN_KEY, idx) == action_key
            }) {
                let hit = &hits[hit_idx];
                view_state.navigate_to_hit(hit);
                return Some(SettingsEvent::ModuleNavigated {
                    module_id: hit.module_id.clone(),
                    subpage_id: hit.subpage_id.clone(),
                });
            }
        }
        if !view_state.subpage_stack.is_empty() {
            if let Some(seg_idx) = (0..view_state.subpage_stack.len()).find(|&idx| {
                win11_breadcrumb_segment_key(SETTINGS_BREADCRUMB_HEADER_KEY, idx) == action_key
            }) {
                view_state.navigate_to_breadcrumb(seg_idx);
                return Some(SettingsEvent::ModuleNavigated {
                    module_id: view_state.active_module.clone(),
                    subpage_id: view_state.current_subpage().map(str::to_owned),
                });
            }
        }
        let (kind, payload) = decode_action_key(action_key)?;
        match kind {
            KIND_NAV_MODULE => {
                let module = registry.modules().get(payload as usize)?;
                if !SettingsRegistry::is_module_visible(module, Some(state)) {
                    return None;
                }
                view_state.navigate_to(module.id.clone(), None);
                view_state.highlighted_item_id = None;
                Some(SettingsEvent::ModuleNavigated {
                    module_id: module.id.clone(),
                    subpage_id: None,
                })
            }
            KIND_SEARCH_HIT => {
                let hits = SettingsSearchIndex::search_for_state(
                    registry,
                    state,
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
            KIND_SURFACE_STYLE => {
                let style = match payload {
                    0 => SurfaceStyle::Acrylic,
                    1 => SurfaceStyle::Solid,
                    2 => SurfaceStyle::Translucent,
                    3 => SurfaceStyle::Flat,
                    _ => return None,
                };
                Some(SettingsEvent::SurfaceStyleChanged(style))
            }
            KIND_OUTLINE_WIDTH_PRESET => {
                let width = *OUTLINE_PRIMARY_WIDTH_PRESETS.get(payload as usize)?;
                view_state.outline_primary_width_input = width;
                Some(SettingsEvent::OutlinePrimaryWidthChanged(width))
            }
            KIND_OUTLINE_GAP_PRESET => {
                let gap = *OUTLINE_OUTSET_GAP_PRESETS.get(payload as usize)?;
                view_state.outline_outset_gap_input = gap;
                Some(SettingsEvent::OutlineOutsetGapChanged(gap))
            }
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
                    4 => BackgroundMode::Video,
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
            KIND_BG_BLUR_PRESET => {
                let blur = *BG_BLUR_PRESETS.get(payload as usize)?;
                let mut bg = state.background.clone();
                bg.blur_strength = blur;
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
                view_state.bg_hex_input = format_hex_rgb(rgb);
                Some(SettingsEvent::BackgroundChanged(bg))
            }
            KIND_BG_SOLID_HEX_APPLY => {
                let rgb = parse_hex_rgb(&view_state.bg_hex_input)?;
                let mut bg = state.background.clone();
                bg.mode = BackgroundMode::SolidColor;
                bg.solid_color = rgb;
                view_state.bg_hex_input = format_hex_rgb(rgb);
                Some(SettingsEvent::BackgroundChanged(bg))
            }
            KIND_BG_BROWSE_FOLDER => Some(SettingsEvent::BrowseSlideshowFolderRequested),
            KIND_BG_BROWSE_VIDEO => Some(SettingsEvent::BrowseVideoRequested),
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
            KIND_LOW_LATENCY_INTERACTION => {
                let mut pacing = state.display.sanitized_frame_pacing();
                pacing.low_latency_interaction = !pacing.low_latency_interaction;
                Some(SettingsEvent::FramePacingChanged(pacing))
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
            KIND_ANIMATIONS_MASTER => {
                let mut motion = state.motion.clone();
                motion.enabled = !motion.enabled;
                Some(SettingsEvent::MotionChanged(motion))
            }
            KIND_MOTION_CATEGORY_TOGGLE => {
                let category = unbound_anim::MotionCategory::ALL
                    .get(payload as usize)
                    .copied()?;
                let mut motion = state.motion.clone();
                let cat = motion.categories.get_mut(category);
                cat.enabled = !cat.enabled;
                Some(SettingsEvent::MotionChanged(motion))
            }
            KIND_UPDATE_CHECK => Some(SettingsEvent::UpdateCheckRequested),
            KIND_UPDATE_DOWNLOAD => Some(SettingsEvent::UpdateDownloadRequested),
            KIND_UPDATE_PAUSE => Some(SettingsEvent::UpdatePauseRequested),
            KIND_UPDATE_RESUME => Some(SettingsEvent::UpdateResumeRequested),
            KIND_UPDATE_CANCEL => Some(SettingsEvent::UpdateCancelRequested),
            KIND_UPDATE_RESTART => Some(SettingsEvent::UpdateRestartNowRequested),
            KIND_UPDATE_COPY_LINK => {
                resolve_download_link_slot(&state.updates.download_links, payload)
                    .map(SettingsEvent::UpdateCopyDownloadLinkRequested)
            }
            KIND_UPDATE_OPEN_LINK => {
                resolve_download_link_slot(&state.updates.download_links, payload)
                    .map(SettingsEvent::UpdateOpenDownloadLinkRequested)
            }
            KIND_UPDATE_INSTALL_LOCAL_PACKAGE => {
                let (path, expected_sha256) = resolve_local_package_inputs(state, view_state);
                if path.is_empty() {
                    None
                } else {
                    Some(SettingsEvent::UpdateInstallLocalPackageRequested {
                        path,
                        expected_sha256,
                    })
                }
            }
            KIND_UPDATE_AUTO_CHECK => Some(SettingsEvent::UpdateSettingsChanged {
                channel: state.updates.channel.clone(),
                auto_check: !state.updates.auto_check,
                apply_on_exit: state.updates.apply_on_exit,
            }),
            KIND_UPDATE_APPLY_ON_EXIT => Some(SettingsEvent::UpdateSettingsChanged {
                channel: state.updates.channel.clone(),
                auto_check: state.updates.auto_check,
                apply_on_exit: !state.updates.apply_on_exit,
            }),
            KIND_UPDATE_OPEN_NETWORK => {
                let target = SettingsModuleId::Builtin(BuiltinSettingsModule::Network);
                view_state.navigate_to(target.clone(), None);
                Some(SettingsEvent::ModuleNavigated {
                    module_id: target,
                    subpage_id: None,
                })
            }
            KIND_NETWORK_SAVE => {
                let errs = state.network.validate_mirror_rules_for_save();
                if let Some((idx, err)) = errs.first() {
                    let rule_name = state
                        .network
                        .mirror_rules
                        .get(*idx)
                        .map_or("Rule", |r| r.name.as_str());
                    view_state.network_save_error = Some(format!("{rule_name}: {}", err.message));
                    if let Some(rule) = state.network.mirror_rules.get(*idx) {
                        view_state
                            .expanded_sections
                            .insert(mirror_rule_section_key(&rule.id, *idx));
                        view_state.pending_mirror_focus_key =
                            Some(settings_mirror_rule_target_input_key(&rule.id));
                    }
                    None
                } else {
                    view_state.network_save_error = None;
                    Some(SettingsEvent::NetworkSaveRequested)
                }
            }
            KIND_NETWORK_DISCARD => {
                view_state.network_save_error = None;
                view_state.last_deleted_mirror_rule = None;
                view_state.mirror_hosts_inputs.clear();
                Some(SettingsEvent::NetworkDiscardDraftRequested)
            }
            KIND_NETWORK_IMPORT => Some(SettingsEvent::NetworkImportProfileRequested),
            KIND_NETWORK_EXPORT => Some(SettingsEvent::NetworkExportProfileRequested),
            KIND_NETWORK_DETECT_PROXY => Some(SettingsEvent::NetworkDetectSystemProxyRequested),
            KIND_NETWORK_TEST_CONN => Some(SettingsEvent::NetworkTestConnectivityRequested),
            KIND_NETWORK_PROBE_ALL => Some(SettingsEvent::NetworkProbeMirrorsRequested),
            KIND_NETWORK_SORT_LATENCY => Some(SettingsEvent::MirrorRulesSortedByLatency),
            KIND_NETWORK_RESTORE_BUILTIN_MIRRORS => {
                view_state.network_save_error = None;
                view_state.mirror_hosts_inputs.clear();
                Some(SettingsEvent::NetworkRestoreBuiltinMirrorsRequested)
            }
            KIND_NETWORK_ADD_SKELETON => {
                let mut draft = state.network.clone();
                let inserted_idx = draft.mirror_rules.len();
                draft.add_common_source_skeleton(
                    format!("Mirror Rule #{}", draft.mirror_rules.len() + 1),
                    vec![
                        "github.com".to_owned(),
                        "objects.githubusercontent.com".to_owned(),
                    ],
                );
                draft.is_dirty = true;
                if let Some(added) = draft.mirror_rules.get(inserted_idx) {
                    view_state
                        .expanded_sections
                        .insert(mirror_rule_section_key(&added.id, inserted_idx));
                    view_state.pending_mirror_focus_key =
                        Some(settings_mirror_rule_target_input_key(&added.id));
                }
                view_state.network_save_error = None;
                Some(SettingsEvent::NetworkSettingsDraftChanged(draft))
            }
            KIND_NETWORK_APPLY_PROXY_TEXT => {
                let mut draft = state.network.clone();
                let raw_host = view_state.proxy_host_input.trim();
                if let Some((h, p_str)) = raw_host.rsplit_once(':') {
                    if let Ok(parsed_port) = p_str.parse::<u16>() {
                        draft.proxy.host = h.trim().to_owned();
                        draft.proxy.port = parsed_port;
                        view_state.proxy_host_input = draft.proxy.host.clone();
                        view_state.proxy_port_input = parsed_port.to_string();
                    } else {
                        draft.proxy.host = raw_host.to_owned();
                    }
                } else {
                    draft.proxy.host = raw_host.to_owned();
                }
                if let Ok(parsed_port) = view_state.proxy_port_input.trim().parse::<u16>() {
                    draft.proxy.port = parsed_port;
                }
                let bypass_entries: Vec<String> = view_state
                    .proxy_bypass_input
                    .split([',', ';'])
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_owned)
                    .collect();
                if !bypass_entries.is_empty() {
                    draft.proxy.bypass_list = bypass_entries;
                }
                draft.is_dirty = true;
                Some(SettingsEvent::NetworkSettingsDraftChanged(draft))
            }
            KIND_MIRROR_TOGGLE_ENABLED => {
                let idx = payload as usize;
                let mut draft = state.network.clone();
                let rule = draft.mirror_rules.get_mut(idx)?;
                rule.enabled = !rule.enabled;
                draft.is_dirty = true;
                Some(SettingsEvent::NetworkSettingsDraftChanged(draft))
            }
            KIND_MIRROR_TOGGLE_MODE => {
                let idx = payload as usize;
                let mut draft = state.network.clone();
                let rule = draft.mirror_rules.get_mut(idx)?;
                rule.mode = match rule.mode {
                    MirrorRewriteMode::PrefixWrap => MirrorRewriteMode::HostReplace,
                    MirrorRewriteMode::HostReplace => MirrorRewriteMode::PathTemplate,
                    MirrorRewriteMode::PathTemplate => MirrorRewriteMode::PrefixWrap,
                };
                draft.is_dirty = true;
                view_state.network_save_error = None;
                Some(SettingsEvent::NetworkSettingsDraftChanged(draft))
            }
            KIND_MIRROR_TOGGLE_BYPASS => {
                let idx = payload as usize;
                let mut draft = state.network.clone();
                let rule = draft.mirror_rules.get_mut(idx)?;
                rule.bypass_proxy = !rule.bypass_proxy;
                draft.is_dirty = true;
                Some(SettingsEvent::NetworkSettingsDraftChanged(draft))
            }
            KIND_MIRROR_TOGGLE_FALLBACK => {
                let idx = payload as usize;
                let mut draft = state.network.clone();
                let rule = draft.mirror_rules.get_mut(idx)?;
                rule.fallback_to_origin = !rule.fallback_to_origin;
                draft.is_dirty = true;
                Some(SettingsEvent::NetworkSettingsDraftChanged(draft))
            }
            KIND_MIRROR_PROBE_ONE => {
                let rule = state.network.mirror_rules.get(payload as usize)?;
                Some(SettingsEvent::NetworkProbeSingleMirrorRequested(
                    rule.id.clone(),
                ))
            }
            KIND_MIRROR_REMOVE => {
                let idx = payload as usize;
                if idx >= state.network.mirror_rules.len() {
                    return None;
                }
                let mut draft = state.network.clone();
                let removed = draft.mirror_rules.remove(idx);
                draft.renumber_mirror_priorities();
                draft.is_dirty = true;
                view_state.last_deleted_mirror_rule = Some((idx, removed));
                view_state.network_save_error = None;
                Some(SettingsEvent::NetworkSettingsDraftChanged(draft))
            }
            KIND_MIRROR_UNDO_REMOVE => {
                let (idx, restored) = view_state.last_deleted_mirror_rule.take()?;
                let mut draft = state.network.clone();
                let insert_at = idx.min(draft.mirror_rules.len());
                let restored_id = restored.id.clone();
                draft.mirror_rules.insert(insert_at, restored);
                draft.renumber_mirror_priorities();
                draft.is_dirty = true;
                view_state.mirror_hosts_inputs.remove(&restored_id);
                view_state
                    .expanded_sections
                    .insert(mirror_rule_section_key(&restored_id, insert_at));
                view_state.network_save_error = None;
                Some(SettingsEvent::NetworkSettingsDraftChanged(draft))
            }
            KIND_MIRROR_TOGGLE_EXPANDED => {
                let idx = payload as usize;
                let rule = state.network.mirror_rules.get(idx)?;
                let section_key = mirror_rule_section_key(&rule.id, idx);
                view_state.toggle_section(section_key);
                None
            }
            KIND_MIRROR_TOGGLE_EXPANDED_ID => {
                let (idx, rule) = state
                    .network
                    .mirror_rules
                    .iter()
                    .enumerate()
                    .find(|(_, r)| (mirror_rule_key_hash(&r.id) & 0xFFFF_FFFF) as u32 == payload)?;
                let section_key = mirror_rule_section_key(&rule.id, idx);
                view_state.toggle_section(section_key);
                None
            }
            KIND_PROMPT_DECISION_CLEAR_ONE => {
                let prompt_reg = registry.prompt_decisions();
                let entries = state
                    .prompts_and_behavior
                    .prompt_decisions
                    .generic_list_entries(prompt_reg);
                let rec = entries.get(payload as usize)?;
                Some(SettingsEvent::PromptDecisionForgotten(
                    rec.prompt_id.clone(),
                ))
            }
            KIND_PROMPT_DECISION_CLEAR_ALL => {
                let prompt_reg = registry.prompt_decisions();
                let prompt_ids: Vec<String> = state
                    .prompts_and_behavior
                    .prompt_decisions
                    .generic_list_entries(prompt_reg)
                    .into_iter()
                    .map(|rec| rec.prompt_id)
                    .collect();
                if prompt_ids.is_empty() {
                    None
                } else {
                    Some(SettingsEvent::PromptDecisionsCleared { prompt_ids })
                }
            }
            KIND_DEVTOOLS_OPEN => {
                if state.prompts_and_behavior.devtools_policy == DevToolsPolicy::Disabled {
                    None
                } else {
                    Some(SettingsEvent::DevToolsOpenRequested)
                }
            }
            KIND_INSTALL_ARTIFACT_REFRESH => {
                if !state.install_artifacts.is_available()
                    || state.install_artifacts.phase.is_busy()
                {
                    return None;
                }
                Some(SettingsEvent::InstallArtifactRefresh)
            }
            KIND_INSTALL_ARTIFACT_TOGGLE => {
                if !state.install_artifacts.is_available()
                    || state.install_artifacts.is_read_only()
                    || state.install_artifacts.phase.is_busy()
                {
                    return None;
                }
                let artifact = state.install_artifacts.artifacts.get(payload as usize)?;
                if !artifact.is_toggleable()
                    || state.install_artifacts.is_artifact_busy(&artifact.id)
                {
                    return None;
                }
                let next_enabled = !state.install_artifacts.effective_toggle_checked(artifact);
                Some(SettingsEvent::InstallArtifactSetEnabled {
                    id: artifact.id.clone(),
                    enabled: next_enabled,
                })
            }
            KIND_INSTALL_ARTIFACT_REPAIR => {
                if !state.install_artifacts.is_available()
                    || state.install_artifacts.is_read_only()
                    || state.install_artifacts.phase.is_busy()
                {
                    return None;
                }
                let artifact = state.install_artifacts.artifacts.get(payload as usize)?;
                if !artifact.can_repair() || state.install_artifacts.is_artifact_busy(&artifact.id)
                {
                    return None;
                }
                Some(SettingsEvent::InstallArtifactRepair {
                    id: artifact.id.clone(),
                })
            }
            KIND_INSTALL_ARTIFACT_APPLY_BATCH => {
                if !state.install_artifacts.is_available()
                    || state.install_artifacts.is_read_only()
                    || state.install_artifacts.phase.is_busy()
                {
                    return None;
                }
                let operations = state.install_artifacts.pending_operations_vec();
                if operations.is_empty() {
                    return None;
                }
                Some(SettingsEvent::InstallArtifactApplyBatch { operations })
            }
            KIND_INSTALL_ARTIFACT_DISCARD_PENDING => state
                .install_artifacts
                .has_pending_changes()
                .then_some(SettingsEvent::InstallArtifactDiscardPending),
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

        let mut primitives = Vec::with_capacity(3);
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

        let hit = (!control.disabled).then(|| {
            HitRegion::new(node, 1, u32::from(z), rect)
                .with_shape(Shape::Rounded {
                    radii: [radius; 4],
                    corner_n: 2.0,
                })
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
            focus_visual: (control.focus_visible && !control.disabled)
                .then(|| FocusVisualSpec::standard(ring, radius + 2.5)),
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
        BuiltinSettingsModule::Network => 4,
        BuiltinSettingsModule::PromptsAndBehavior => 5,
        BuiltinSettingsModule::Installation => 6,
        BuiltinSettingsModule::Updates => 7,
    }
}

/// 渲染完整的 Win11 声明式设置视图（可选响应式左侧栏 + 右侧居中限宽阅读列 + 脚手架外顶层浮层）。
pub fn render_settings_view(
    view: &mut ViewBuilder<'_>,
    key: u64,
    config: &SettingsViewConfig<'_>,
    state: &SettingsState,
    view_state: &mut SettingsViewState,
    registry: &SettingsRegistry,
    hooks: &mut dyn SettingsRenderHooks,
) -> NodeId {
    let strings = config.resolved_strings();
    let resolved_active =
        registry.resolve_visible_active_module(&view_state.active_module, Some(state));
    if resolved_active != view_state.active_module {
        view_state.navigate_to(resolved_active, None);
    }
    if view.overlays().is_dismissed(SETTINGS_NAV_DRAWER_SCRIM_KEY) {
        view_state.nav_drawer_open = false;
    }
    if config.allow_sidebar_reorder || config.allow_mirror_rule_reorder {
        let proj = registry.project_sidebar_with_overlay_for_state(
            config.locale,
            state,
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
        for (idx, rule) in state.network.mirror_rules.iter().enumerate() {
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
                    state,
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
                    state,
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
                state,
                view_state_ref,
                registry,
                &strings,
                hooks,
            );
        })
    };

    // 在 `settings_page_scaffold` 容器之外渲染宿主顶层非裁切模态弹窗/浮层。
    hooks.render_overlays(view, state, view_state);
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
    state: &SettingsState,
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
        state,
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
                        SettingsSearchIndex::search_for_state(
                            registry,
                            state,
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
                            let hits = SettingsSearchIndex::search_for_state(
                                registry,
                                state,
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
                                        ui.bind_action(
                                            row_key,
                                            SettingsEvent::ModuleNavigated {
                                                module_id: hit.module_id.clone(),
                                                subpage_id: hit.subpage_id.clone(),
                                            },
                                        );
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
#[expect(clippy::too_many_arguments)]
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
    let page_pad_x =
        if root.viewport_rect().size.x < typography::geometry::SETTINGS_NAV_COLLAPSE_BREAKPOINT {
            typography::geometry::SETTINGS_PAGE_PADDING_NARROW
        } else {
            typography::geometry::SETTINGS_PAGE_PADDING_WIDE
        };
    let full_page_search_active = config.search_result_mode
        == SettingsSearchResultMode::DropdownAndFullPage
        && registry.search_enabled()
        && !view_state.search_query.trim().is_empty();
    let module_has_preview_host = registry
        .module_contains_builtin(&view_state.active_module, BuiltinSettingsModule::Appearance)
        || registry
            .module_contains_builtin(&view_state.active_module, BuiltinSettingsModule::Background);
    let show_module_preview = !full_page_search_active
        && config.show_preview_card
        && module_has_preview_host
        && view_state.current_subpage().is_none();
    let use_sticky_preview = show_module_preview && config.sticky_preview_card;
    let use_scrolling_preview = show_module_preview && !config.sticky_preview_card;
    let mut inline_config = config.clone();
    if use_sticky_preview || use_scrolling_preview {
        inline_config.show_preview_card = false;
    }

    let (content_scroll_id, content_scroll_persistence) = config.resolve_scroll_target(
        view_state.content_scroll.id,
        &view_state.content_scroll.persistence,
        CONTENT_SCROLL_PERSIST_KEY,
    );

    let mut pane_desc = RawNodeDesc::container()
        .column()
        .height(Dim::percent(100.0));
    pane_desc.flex_grow = 1.0;
    pane_desc.min_width = Dim::px(0.0);
    pane_desc.min_height = Dim::px(0.0);

    let active_page_id =
        settings_route_page_id(&view_state.active_module, &view_state.subpage_stack);
    let projection = registry.project_sidebar_with_overlay_for_state(
        config.locale,
        state,
        view_state.sidebar_reorder.cached_main_overlay.as_ref(),
        view_state.sidebar_reorder.cached_footer_overlay.as_ref(),
        config
            .resolved_strings()
            .sidebar_reorder_default_group_title,
    );
    let mut transition_pages: Vec<ContentPageSpec> = projection
        .flatten_main_items()
        .into_iter()
        .map(|(_, module_id)| ContentPageSpec::new(settings_module_page_id(&module_id)))
        .chain(
            projection
                .footer_items
                .iter()
                .map(|item| ContentPageSpec::new(settings_module_page_id(&item.module_id))),
        )
        .collect();
    if !transition_pages
        .iter()
        .any(|spec| spec.page_id == active_page_id)
    {
        transition_pages.push(ContentPageSpec::new(active_page_id));
    }
    let host_desc = ContentTransitionHostDesc::navigation(
        transition_pages,
        active_page_id,
        NavigationViewPaneDisplayMode::Left,
    );

    root.landmark_scope(ScopeId::from_raw(mix_key(root_key, 0xc017_f600)), |root| {
        root.container(mix_key(root_key, 0xc017_a000), pane_desc, |pane| {
            // 固定于内容区顶部、滚动区之外的全局横幅或暂存提交栏插槽（无内容时零高度）。
            let mut banner_wrap = RawNodeDesc::container()
                .column()
                .width(Dim::percent(100.0))
                .align(Align::Center)
                .padding(Edges::ltrb(page_pad_x, 0.0, page_pad_x, 0.0));
            banner_wrap.flex_shrink = 0.0;
            pane.container(mix_key(root_key, 0xc017_ba11), banner_wrap, |center| {
                center.readable_column_with_max_width(
                    mix_key(root_key, 0xc017_ba12),
                    config.max_content_width,
                    0.0,
                    |banner_col| {
                        hooks.render_slot(banner_col, SettingsExtensionSlot::ContentTopBanner);
                    },
                );
            });

            if full_page_search_active {
                render_full_page_search_results(
                    pane, root_key, page_pad_x, config, state, view_state, registry, strings,
                );
                return;
            }

            // 统一将模块标题头外提至转场宿主与滚动容器外部顶部，复用居中限宽列实现像素级左缘对齐。
            let mut header_wrap = RawNodeDesc::container()
                .column()
                .width(Dim::percent(100.0))
                .align(Align::Center)
                .padding(Edges::ltrb(page_pad_x, 24.0, page_pad_x, 12.0));
            header_wrap.flex_shrink = 0.0;
            header_wrap.min_width = Dim::px(0.0);
            pane.container(mix_key(root_key, 0xc017_a001), header_wrap, |center| {
                center.readable_column_with_max_width(
                    mix_key(root_key, 0xc017_a002),
                    config.max_content_width,
                    SETTINGS_HERO_TITLE_TO_PREVIEW_GAP,
                    |col| {
                        render_module_header(
                            col, root_key, config, view_state, registry, strings, hooks,
                        );
                        if use_sticky_preview {
                            render_settings_preview_card(
                                col,
                                mix_key(root_key, 0xc017_a003),
                                config,
                                state,
                            );
                        }
                    },
                );
            });

            pane.content_transition_host(
                mix_key(root_key, 0xc017_72a5),
                host_desc,
                |host_ui, _page_id| {
                    host_ui.unscoped(|body_ui| {
                        let mut scroll_desc = RawNodeDesc::container()
                            .column()
                            .width(Dim::percent(100.0))
                            .padding(Edges::ltrb(page_pad_x, 4.0, page_pad_x, 32.0));
                        scroll_desc.flex_grow = 1.0;
                        scroll_desc.min_width = Dim::px(0.0);
                        scroll_desc.min_height = Dim::px(0.0);

                        body_ui.scroll_view_with_persistence(
                            content_scroll_id,
                            scroll_desc,
                            true,
                            content_scroll_persistence.clone(),
                            |scroll| {
                                let mut center_desc = RawNodeDesc::container()
                                    .column()
                                    .width(Dim::percent(100.0))
                                    .align(Align::Center);
                                center_desc.flex_shrink = 0.0;

                                scroll.container(
                                    mix_key(root_key, 0xc017_ee11),
                                    center_desc,
                                    |center| {
                                        center.readable_column_with_max_width(
                                            mix_key(root_key, 0xc017_c010),
                                            config.max_content_width,
                                            typography::geometry::SETTINGS_SECTION_GAP,
                                            |col| {
                                                // 优先允许宿主接管任意模块的子页面渲染；返回 `false` 时回退默认渲染。
                                                if let Some(subpage_id) =
                                                    view_state.current_subpage()
                                                {
                                                    if hooks.render_subpage(
                                                        col,
                                                        &view_state.active_module,
                                                        subpage_id,
                                                    ) {
                                                        return;
                                                    }
                                                }

                                                let composite_builtins = registry
                                                    .find_module(&view_state.active_module)
                                                    .and_then(|desc| match &desc.kind {
                                                        SettingsModuleKind::Composite {
                                                            builtins,
                                                        } => Some((
                                                            desc.id.id_str(),
                                                            builtins.as_slice(),
                                                        )),
                                                        _ => None,
                                                    });

                                                if let Some((composite_id, builtins)) =
                                                    composite_builtins
                                                {
                                                    let needs_section_titles = builtins.len() >= 2;
                                                    for (idx, &builtin) in
                                                        builtins.iter().enumerate()
                                                    {
                                                        if idx == 0 && use_scrolling_preview {
                                                            col.col_stretch(
                                                                mix_key(root_key, 0xc017_a004),
                                                                SETTINGS_HERO_PREVIEW_TO_CARDS_GAP,
                                                                |lead| {
                                                                    render_settings_preview_card(
                                                                        lead,
                                                                        mix_key(
                                                                            root_key,
                                                                            0xc017_a003,
                                                                        ),
                                                                        config,
                                                                        state,
                                                                    );
                                                                    lead.col_stretch(
                                                                        mix_key(
                                                                            root_key,
                                                                            0xc017_b000,
                                                                        ),
                                                                        typography::geometry::SETTINGS_SECTION_GAP,
                                                                        |body| {
                                                                            render_builtin_module_cards_with_hooks(
                                                                                body,
                                                                                root_key,
                                                                                builtin,
                                                                                &inline_config,
                                                                                state,
                                                                                view_state,
                                                                                registry,
                                                                                hooks,
                                                                            );
                                                                        },
                                                                    );
                                                                },
                                                            );
                                                        } else if needs_section_titles
                                                            && (idx > 0 || !show_module_preview)
                                                        {
                                                            // 复合模块包含 2 个及以上内置子模块时，按 Win11 规范补齐标准分节标题（32px + 19px + 8px = 59px 跨节节奏）。
                                                            let sec_key = mix_key(
                                                                root_key,
                                                                0xc017_5ec0
                                                                    ^ u64::from(
                                                                        builtin_module_index(
                                                                            builtin,
                                                                        ),
                                                                    ),
                                                            );
                                                            col.col_stretch(
                                                                sec_key,
                                                                typography::geometry::SETTINGS_SECTION_HEADER_GAP,
                                                                |sec| {
                                                                    sec.text_primary(
                                                                        mix_key(
                                                                            sec_key,
                                                                            0x5ec7_0001,
                                                                        ),
                                                                        builtin_module_section_title(
                                                                            builtin,
                                                                            strings,
                                                                            config.locale,
                                                                        ),
                                                                        typography::font_size::BODY_STRONG,
                                                                        typography::weight::SEMIBOLD,
                                                                    );
                                                                    sec.col_stretch(
                                                                        mix_key(
                                                                            sec_key,
                                                                            0x5ec7_0002,
                                                                        ),
                                                                        typography::geometry::SETTINGS_SECTION_GAP,
                                                                        |body| {
                                                                            render_builtin_module_cards_with_hooks(
                                                                                body,
                                                                                root_key,
                                                                                builtin,
                                                                                &inline_config,
                                                                                state,
                                                                                view_state,
                                                                                registry,
                                                                                hooks,
                                                                            );
                                                                        },
                                                                    );
                                                                },
                                                            );
                                                        } else {
                                                            render_builtin_module_cards_with_hooks(
                                                                col,
                                                                root_key,
                                                                builtin,
                                                                &inline_config,
                                                                state,
                                                                view_state,
                                                                registry,
                                                                hooks,
                                                            );
                                                        }
                                                        if config.show_reset_button {
                                                            render_builtin_reset_button(
                                                                col, root_key, builtin, strings,
                                                            );
                                                        }
                                                    }
                                                    hooks.render_slot(
                                                        col,
                                                        SettingsExtensionSlot::CompositeFooterSections(
                                                            composite_id,
                                                        ),
                                                    );
                                                } else {
                                                    match &view_state.active_module {
                                                        SettingsModuleId::Builtin(builtin) => {
                                                            if use_scrolling_preview {
                                                                col.col_stretch(
                                                                    mix_key(root_key, 0xc017_a004),
                                                                    SETTINGS_HERO_PREVIEW_TO_CARDS_GAP,
                                                                    |lead| {
                                                                        render_settings_preview_card(
                                                                            lead,
                                                                            mix_key(
                                                                                root_key,
                                                                                0xc017_a003,
                                                                            ),
                                                                            config,
                                                                            state,
                                                                        );
                                                                        lead.col_stretch(
                                                                            mix_key(
                                                                                root_key,
                                                                                0xc017_b000,
                                                                            ),
                                                                            typography::geometry::SETTINGS_SECTION_GAP,
                                                                            |body| {
                                                                                render_builtin_module_cards_with_hooks(
                                                                                    body,
                                                                                    root_key,
                                                                                    *builtin,
                                                                                    &inline_config,
                                                                                    state,
                                                                                    view_state,
                                                                                    registry,
                                                                                    hooks,
                                                                                );
                                                                            },
                                                                        );
                                                                    },
                                                                );
                                                            } else {
                                                                render_builtin_module_cards_with_hooks(
                                                                    col,
                                                                    root_key,
                                                                    *builtin,
                                                                    &inline_config,
                                                                    state,
                                                                    view_state,
                                                                    registry,
                                                                    hooks,
                                                                );
                                                            }
                                                            if config.show_reset_button {
                                                                render_builtin_reset_button(
                                                                    col, root_key, *builtin,
                                                                    strings,
                                                                );
                                                            }
                                                        }
                                                        SettingsModuleId::Custom(custom_id) => {
                                                            hooks.render_custom_module(
                                                                col,
                                                                custom_id,
                                                                view_state.current_subpage(),
                                                            );
                                                        }
                                                    }
                                                }
                                            },
                                        );
                                    },
                                );
                            },
                        );
                    });
                },
            );
        });
    });
}

/// 将设置模块与面包屑子页栈映射为 `content_transition_host` 的确定性页面 ID：
/// - 处于模块顶层（`subpage_stack` 为空）时直接复用 [`settings_module_page_id`]，保持侧栏导航序一致；
/// - 处于任意子页时将模块 ID 与子页路径编码为高位标签 `0x4000_0000_0000_0000` 的确定性哈希，统一承载父子页托管转场。
fn settings_route_page_id(module_id: &SettingsModuleId, subpage_stack: &[String]) -> u64 {
    let base = settings_module_page_id(module_id);
    if subpage_stack.is_empty() {
        return base;
    }
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325 ^ base;
    hash = hash.wrapping_mul(0x0100_0000_01b3);
    for seg in subpage_stack {
        hash ^= 0xFF;
        hash = hash.wrapping_mul(0x0100_0000_01b3);
        for byte in seg.as_bytes() {
            hash ^= u64::from(*byte);
            hash = hash.wrapping_mul(0x0100_0000_01b3);
        }
    }
    0x4000_0000_0000_0000 | (hash & 0x3FFF_FFFF_FFFF_FFFF)
}

/// 将设置模块标识映射为确定性内容切换页面 ID（内置模块 `1..=8`，自定义模块高位 FNV-1a 哈希）。
fn settings_module_page_id(module_id: &SettingsModuleId) -> u64 {
    match module_id {
        SettingsModuleId::Builtin(builtin) => u64::from(builtin_module_index(*builtin)) + 1,
        SettingsModuleId::Custom(custom) => {
            let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
            for byte in custom.as_bytes() {
                hash ^= u64::from(*byte);
                hash = hash.wrapping_mul(0x0100_0000_01b3);
            }
            0x8000_0000_0000_0000 | hash
        }
    }
}

/// 渲染全页搜索结果列表视图（`SettingsSearchResultMode::DropdownAndFullPage`），
/// 显式声明 ADR-0062 `ScrollPersistence::Persist`，点击卡片直接跳转并清空/收起搜索态。
#[expect(clippy::too_many_arguments)]
fn render_full_page_search_results(
    trans: &mut ViewBuilder<'_>,
    root_key: u64,
    page_pad_x: f32,
    config: &SettingsViewConfig<'_>,
    state: &SettingsState,
    view_state: &SettingsViewState,
    registry: &SettingsRegistry,
    strings: &SettingsStrings,
) {
    let hits = SettingsSearchIndex::search_for_state(
        registry,
        state,
        &view_state.search_query,
        config.locale,
        usize::MAX,
    );
    let (search_scroll_id, search_scroll_persistence) = config.resolve_scroll_target(
        view_state.search_results_scroll.id,
        &view_state.search_results_scroll.persistence,
        FULL_PAGE_SEARCH_SCROLL_PERSIST_KEY,
    );

    let mut scroll_desc = RawNodeDesc::container()
        .column()
        .width(Dim::percent(100.0))
        .padding(Edges::ltrb(page_pad_x, 24.0, page_pad_x, 32.0));
    scroll_desc.flex_grow = 1.0;
    scroll_desc.min_width = Dim::px(0.0);
    scroll_desc.min_height = Dim::px(0.0);

    trans.scroll_view_with_persistence(
        search_scroll_id,
        scroll_desc,
        true,
        search_scroll_persistence,
        |scroll| {
            let mut center_desc = RawNodeDesc::container()
                .column()
                .width(Dim::percent(100.0))
                .align(Align::Center);
            center_desc.flex_shrink = 0.0;

            scroll.container(mix_key(root_key, 0x5ea2_c001), center_desc, |center| {
                center.readable_column_with_max_width(
                    mix_key(root_key, 0x5ea2_c002),
                    config.max_content_width,
                    typography::geometry::SETTINGS_SECTION_GAP,
                    |col| {
                        let header_key = mix_key(root_key, 0x5ea2_c010);
                        col.col_stretch(header_key, 4.0, |hdr| {
                            hdr.text_primary(
                                mix_key(header_key, 0x1),
                                strings.search_results_title,
                                typography::font_size::PAGE_TITLE,
                                typography::weight::SEMIBOLD,
                            );
                            let summary =
                                format!("\"{}\" · {}", view_state.search_query.trim(), hits.len());
                            hdr.text_muted(
                                mix_key(header_key, 0x2),
                                summary,
                                typography::font_size::CAPTION,
                            );
                        });

                        if hits.is_empty() {
                            col.settings_card(mix_key(root_key, 0x5ea2_c020), |card| {
                                card.row_with_icon(
                                    mix_key(root_key, 0x5ea2_c021),
                                    FluentIcon::Search,
                                    strings.search_no_results,
                                    "",
                                    |_, _| {},
                                );
                            });
                        } else {
                            col.unscoped(|ui| {
                                for (idx, hit) in hits.iter().enumerate() {
                                    let hit_key = encode_action_key(KIND_SEARCH_HIT, idx as u32);
                                    ui.bind_action(
                                        hit_key,
                                        SettingsEvent::ModuleNavigated {
                                            module_id: hit.module_id.clone(),
                                            subpage_id: hit.subpage_id.clone(),
                                        },
                                    );
                                }
                                ui.settings_card_group(mix_key(root_key, 0x5ea2_c030), |group| {
                                    for (idx, hit) in hits.iter().enumerate() {
                                        let hit_key =
                                            encode_action_key(KIND_SEARCH_HIT, idx as u32);
                                        let subtitle = if hit.description.trim().is_empty() {
                                            hit.module_title.clone()
                                        } else {
                                            format!("{} · {}", hit.module_title, hit.description)
                                        };
                                        group.drill_in_card(
                                            hit_key,
                                            SettingsIconSlot::fluent(FluentIcon::Search),
                                            hit.title.clone(),
                                            subtitle,
                                            |_, _| {},
                                        );
                                    }
                                });
                            });
                        }
                    },
                );
            });
        },
    );
}

/// 返回进程内单调递增毫秒时间戳，用于驱动搜索下拉二级快捷键悬停浮层宽限计时。
fn monotonic_now_ms() -> u64 {
    use std::sync::OnceLock;
    use std::time::Instant;

    static START: OnceLock<Instant> = OnceLock::new();
    let start = START.get_or_init(Instant::now);
    u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX)
}

/// 包装共享 [`InputDropdownDesc`] 为零占位的锚定浮层 [`UiWidget`]，承载设置全局搜索联想。
#[derive(Clone, Debug)]
struct SettingsSearchDropdownWidget {
    desc: InputDropdownDesc,
}

impl SettingsSearchDropdownWidget {
    const fn new(desc: InputDropdownDesc) -> Self {
        Self { desc }
    }
}

impl UiWidget for SettingsSearchDropdownWidget {
    type State = InputDropdownState;

    fn initial_state(&self) -> Self::State {
        let mut state = InputDropdownState::new();
        state.open = true;
        state.selected_index = self.desc.selected_index;
        state
    }

    fn sync_state(&self, state: &mut Self::State) {
        state.open = true;
        state.selected_index = self.desc.selected_index;
    }

    fn intrinsic_size(&self, _text_ctx: &mut TextCtx<'_>) -> Vec2 {
        Vec2::ZERO
    }

    fn reduce(
        &self,
        state: &mut Self::State,
        _rect: Rect,
        event: &WidgetInputEvent,
        _ctx: &WidgetReduceCtx,
    ) -> WidgetReduceOutcome {
        let layout = compute_input_dropdown_layout(&self.desc);
        state.popup_rect = layout.popup_rect;
        state.footer_keyboard_rect = layout.footer_keyboard_rect.unwrap_or(Rect::ZERO);
        state.shortcut_popover.trigger_rect = state.footer_keyboard_rect;
        state.shortcut_popover.popover_rect = layout.shortcut_popover_rect.unwrap_or(Rect::ZERO);
        match event {
            WidgetInputEvent::PointerMove { pos } => {
                let prev_hovered = state.hovered_index;
                if layout.list_viewport.contains_point(*pos) {
                    let rel_y = pos.y - layout.list_viewport.origin.y + state.scroll_offset;
                    let row_h = self.desc.row_height.max(1.0);
                    let idx = (rel_y / row_h).floor() as usize;
                    state.hovered_index = (idx < self.desc.items.len()
                        && self.desc.items[idx].enabled)
                        .then_some(idx);
                } else {
                    state.hovered_index = None;
                }
                let popover_changed = state.update_pointer(*pos, monotonic_now_ms());
                if state.hovered_index != prev_hovered || popover_changed {
                    return WidgetReduceOutcome::consumed();
                }
                WidgetReduceOutcome::ignored()
            }
            WidgetInputEvent::Wheel { delta } => {
                let total_h = self.desc.items.len() as f32 * self.desc.row_height.max(1.0);
                let max_scroll = (total_h - layout.list_viewport.height()).max(0.0);
                let next = (state.scroll_offset - delta.y).clamp(0.0, max_scroll);
                if (next - state.scroll_offset).abs() > f32::EPSILON {
                    state.scroll_offset = next;
                    return WidgetReduceOutcome::consumed();
                }
                WidgetReduceOutcome::ignored()
            }
            _ => WidgetReduceOutcome::ignored(),
        }
    }

    fn emit_laid_out(
        &self,
        node: u64,
        _rect: Rect,
        _control: ControlState,
        state: &Self::State,
        text_ctx: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        let mut local_state = state.clone();
        local_state.open = true;
        local_state.selected_index = self.desc.selected_index;
        emit_input_dropdown_with_shaper(node, &self.desc, &mut local_state, |text, origin, size| {
            text_ctx.shape_line(
                text,
                Rect::new(origin.x, origin.y, 1024.0, (size * 1.4).max(16.0)),
                size,
                400,
                AlignX::Left,
                AlignY::Top,
            )
        })
    }
}

/// 返回内置模块在复合设置页中的权威本地化分节标题。
fn builtin_module_section_title(
    builtin: BuiltinSettingsModule,
    strings: &SettingsStrings,
    locale: Locale,
) -> &'static str {
    match builtin {
        BuiltinSettingsModule::Appearance => strings.appearance_title,
        BuiltinSettingsModule::Background => strings.background_title,
        BuiltinSettingsModule::Display => strings.display_title,
        BuiltinSettingsModule::Language => strings.language_title,
        BuiltinSettingsModule::Network => strings.network_title,
        BuiltinSettingsModule::Updates => strings.updates_title,
        BuiltinSettingsModule::PromptsAndBehavior => strings.prompts_behavior_title,
        BuiltinSettingsModule::Installation => {
            InstallArtifactsStrings::for_locale(locale).module_title
        }
    }
}

/// 渲染单个内置模块底部的「重置本页默认设置」按钮。
fn render_builtin_reset_button(
    col: &mut ViewBuilder<'_>,
    root_key: u64,
    builtin: BuiltinSettingsModule,
    strings: &SettingsStrings,
) {
    let reset_key = encode_action_key(KIND_RESET_MODULE, builtin_module_index(builtin));
    let reset_ev = SettingsEvent::ResetRequested(Some(builtin));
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

/// 渲染页面标题与面包屑返回头（支持经 [`SettingsRenderHooks::subpage_title`] 解析本地化子页标题）。
fn render_module_header(
    col: &mut ViewBuilder<'_>,
    root_key: u64,
    config: &SettingsViewConfig<'_>,
    view_state: &SettingsViewState,
    registry: &SettingsRegistry,
    strings: &SettingsStrings,
    hooks: &dyn SettingsRenderHooks,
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
                let mut resolved_segments: Vec<String> =
                    Vec::with_capacity(view_state.subpage_stack.len() + 1);
                resolved_segments.push(module_title.to_owned());
                for seg in &view_state.subpage_stack {
                    resolved_segments.push(
                        hooks
                            .subpage_title(&view_state.active_module, seg, config.locale)
                            .unwrap_or_else(|| seg.clone()),
                    );
                }
                let seg_refs: Vec<&str> = resolved_segments.iter().map(String::as_str).collect();
                row.unscoped(|ui| {
                    for seg_idx in 0..view_state.subpage_stack.len() {
                        let target_subpage = if seg_idx == 0 {
                            None
                        } else {
                            Some(view_state.subpage_stack[seg_idx - 1].clone())
                        };
                        ui.bind_action(
                            win11_breadcrumb_segment_key(SETTINGS_BREADCRUMB_HEADER_KEY, seg_idx),
                            SettingsEvent::ModuleNavigated {
                                module_id: view_state.active_module.clone(),
                                subpage_id: target_subpage,
                            },
                        );
                    }
                    ui.win11_breadcrumb_header(SETTINGS_BREADCRUMB_HEADER_KEY, &seg_refs);
                });
            });
        }
    });
}

/// 按指定主题预览模式构造实时同步当前背景/薄纱/视频参数的 Win11 预览卡描述符。
fn build_preview_card_with_mode(
    config: &SettingsViewConfig<'_>,
    state: &SettingsState,
    theme_mode: PreviewThemeMode,
) -> SettingsPreviewCardDesc {
    let resolved_theme = state.effective_theme_kind(config.system_dark);
    let accent_color = state.resolve_accent_color(config.system_accent);
    SettingsPreviewCardDesc::new(resolved_theme, accent_color)
        .with_theme_mode(theme_mode)
        .with_background_mode(state.background.mode)
        .with_solid_color(Color::from_hex(state.background.solid_color))
        .with_transparency(config.system_transparency_enabled)
        .with_surface_style(state.appearance.surface_style)
        .with_backdrop_kind(state.appearance.backdrop)
        .with_background_fit(state.background.fit)
        .with_background_opacity(state.background.clamped_opacity())
        .with_show_accent_on_title_bar(state.appearance.show_accent_on_title_bar)
        .with_backdrop_visual(config.preview_backdrop_visual)
        .with_blurred_backdrop_asset(config.preview_blurred_backdrop_asset)
        .with_blur_strength(state.background.clamped_blur_strength())
        .with_scrim_strength(state.background.clamped_scrim_strength())
}

/// 构造实时同步当前设置状态的 Win11 桌面与窗口预览卡描述符。
fn build_preview_card(
    config: &SettingsViewConfig<'_>,
    state: &SettingsState,
) -> SettingsPreviewCardDesc {
    let resolved_theme = state.effective_theme_kind(config.system_dark);
    build_preview_card_with_mode(config, state, PreviewThemeMode::Single(resolved_theme))
}

/// 声明式渲染外观/背景顶部实时预览卡（供固定顶部吸顶区与宿主自定义设置壳复用）。
pub fn render_settings_preview_card(
    col: &mut ViewBuilder<'_>,
    key: u64,
    config: &SettingsViewConfig<'_>,
    state: &SettingsState,
) {
    col.row_start(mix_key(key, 0x0), 0.0, |row| {
        let mut preview_layout = RawNodeDesc::container();
        preview_layout.width = Dim::px(264.0);
        preview_layout.height = Dim::px(148.0);
        preview_layout.max_width = Dim::percent(100.0);
        preview_layout.flex_shrink = 0.0;
        row.settings_preview_card_with_layout(
            mix_key(key, 0x1),
            preview_layout,
            build_preview_card(config, state),
        );
    });
}

/// 查找给定浮点数组中与目标值最接近的索引。
fn nearest_preset_index(presets: &[f32], current: f32) -> usize {
    presets
        .iter()
        .enumerate()
        .min_by(|(_, a), (_, b)| (*a - current).abs().total_cmp(&(*b - current).abs()))
        .map_or(0, |(idx, _)| idx)
}

/// crate 内部声明式渲染单内置模块设置卡片（外部统一经 [`render_settings_view`] / `ViewBuilder::settings_system` 接入）。
#[cfg(test)]
pub(crate) fn render_builtin_module_cards(
    col: &mut ViewBuilder<'_>,
    root_key: u64,
    module: BuiltinSettingsModule,
    config: &SettingsViewConfig<'_>,
    state: &SettingsState,
    view_state: &SettingsViewState,
    registry: &SettingsRegistry,
) {
    let mut noop = NoopSettingsHooks;
    render_builtin_module_cards_with_hooks(
        col, root_key, module, config, state, view_state, registry, &mut noop,
    );
}

/// crate 内部声明式渲染单内置模块设置卡片，并允许挂载 [`SettingsRenderHooks`] 语义扩展插槽。
#[expect(clippy::too_many_arguments)]
pub(crate) fn render_builtin_module_cards_with_hooks(
    col: &mut ViewBuilder<'_>,
    root_key: u64,
    module: BuiltinSettingsModule,
    config: &SettingsViewConfig<'_>,
    state: &SettingsState,
    view_state: &SettingsViewState,
    registry: &SettingsRegistry,
    hooks: &mut dyn SettingsRenderHooks,
) {
    let strings = config.resolved_strings();
    match module {
        BuiltinSettingsModule::Appearance => {
            render_appearance_module(col, root_key, config, state, view_state, &strings, hooks);
        }
        BuiltinSettingsModule::Background => {
            render_background_module(col, root_key, config, state, view_state, &strings, hooks);
        }
        BuiltinSettingsModule::Display => {
            render_display_module(col, root_key, config, state, view_state, &strings, hooks);
        }
        BuiltinSettingsModule::Language => {
            render_language_module(
                col, root_key, config, state, view_state, registry, &strings, hooks,
            );
        }
        BuiltinSettingsModule::Network => {
            render_network_module(col, root_key, state, view_state, &strings, hooks);
        }
        BuiltinSettingsModule::Updates => {
            render_updates_module(col, root_key, state, view_state, &strings, hooks);
        }
        BuiltinSettingsModule::PromptsAndBehavior => {
            render_prompts_and_behavior_module(
                col, root_key, config, state, view_state, registry, &strings, hooks,
            );
        }
        BuiltinSettingsModule::Installation => {
            render_installation_module(col, root_key, config, state, view_state, &strings, hooks);
        }
    }
}

/// 渲染外观模块 4 卡片横向单选主题预览选择器（严格顺序：深色 / 浅色 / 高对比 / 跟随系统，窄屏自动折行）。
///
/// 供内置外观模块（[`BuiltinSettingsModule::Appearance`]）与需要独立挂载主题预览选择器的下游设置页直接复用。
pub fn render_theme_preview_card_selector(
    col: &mut ViewBuilder<'_>,
    mod_key: u64,
    config: &SettingsViewConfig<'_>,
    state: &SettingsState,
    highlighted: bool,
) {
    let strings = config.resolved_strings();
    let selector_key = mix_key(mod_key, 0x100);
    let mut container_desc = RawNodeDesc::container()
        .column()
        .width(Dim::percent(100.0))
        .padding(Edges::ltrb(16.0, 14.0, 16.0, 16.0))
        .gap(12.0)
        .radius(CornerRole::Card.base_radius())
        .fill_token(u32::from(Token::CARD_BG.raw()))
        .border(u32::from(Token::CARD_BORDER.raw()), 1.0);
    if highlighted {
        container_desc = container_desc
            .outline(Token::PRIMARY.raw(), 2.0)
            .outline_elevated(true);
    }
    container_desc.flex_shrink = 0.0;

    col.container(selector_key, container_desc, |section| {
        section.container(
            mix_key(selector_key, 0x1),
            RawNodeDesc::container().column().gap(2.0),
            |head| {
                head.text_primary(
                    mix_key(selector_key, 0x2),
                    strings.theme_label,
                    typography::font_size::BODY,
                    typography::weight::SEMIBOLD,
                );
                head.text_muted(
                    mix_key(selector_key, 0x3),
                    strings.theme_description,
                    typography::font_size::CAPTION,
                );
            },
        );

        let theme_cards = [
            (
                ThemePreference::Dark,
                PreviewThemeMode::Single(ThemeKind::Dark),
                strings.theme_dark,
                SETTINGS_THEME_CARD_DARK_KEY,
            ),
            (
                ThemePreference::Light,
                PreviewThemeMode::Single(ThemeKind::Light),
                strings.theme_light,
                SETTINGS_THEME_CARD_LIGHT_KEY,
            ),
            (
                ThemePreference::HighContrast,
                PreviewThemeMode::Single(ThemeKind::HighContrast),
                strings.theme_high_contrast,
                SETTINGS_THEME_CARD_HIGH_CONTRAST_KEY,
            ),
            (
                ThemePreference::System,
                PreviewThemeMode::TriSplit,
                strings.theme_system,
                SETTINGS_THEME_CARD_SYSTEM_KEY,
            ),
        ];

        section.row_wrap(mix_key(selector_key, 0x10), 12.0, |wrap| {
            for (pref, preview_mode, label, card_key) in theme_cards {
                let selected = state.appearance.theme == pref;
                wrap.unscoped(|ui| {
                    let is_hovered = ui.ctx.is_hovered(card_key);
                    let is_pressed = ui.ctx.pressed == Some(card_key);
                    ui.bind_action(card_key, SettingsEvent::ThemeChanged(pref));
                    let card_intent = SemanticIntent::new(Role::RadioButton, label.to_owned())
                        .with_selected(selected)
                        .with_actions(A11yActions::single(A11yAction::Click));

                    let fill_token = if selected {
                        Token::PRIMARY_SOFT
                    } else if is_pressed {
                        Token::CARD_BG_PRESSED
                    } else if is_hovered {
                        Token::CARD_BG_HOVER
                    } else {
                        Token::CARD_BG
                    };
                    // 保持静态 1px 结构边与恒定 8px 内边距，选中态以纯外扩 outline 表达（ADR-0084）。
                    let mut card_desc = RawNodeDesc::container()
                        .column()
                        .width(Dim::px(184.0))
                        .padding(Edges::all(8.0))
                        .gap(8.0)
                        .radius(8.0)
                        .fill_token(u32::from(fill_token.raw()))
                        .border(u32::from(Token::CARD_BORDER.raw()), 1.0)
                        .flags(NodeFlags::INTERACTIVE | NodeFlags::CLIP);
                    if selected {
                        card_desc = card_desc
                            .outline(Token::PRIMARY.raw(), 2.0)
                            .outline_elevated(true);
                    }
                    card_desc.max_width = Dim::percent(100.0);
                    card_desc.flex_shrink = 0.0;

                    ui.container_semantic(card_key, card_desc, card_intent, |card| {
                        let mut preview_layout = RawNodeDesc::container().pointer_through();
                        preview_layout.width = Dim::px(168.0);
                        preview_layout.height = Dim::px(96.0);
                        preview_layout.max_width = Dim::percent(100.0);
                        preview_layout.flex_shrink = 0.0;
                        let preview_desc =
                            build_preview_card_with_mode(config, state, preview_mode)
                                .with_size(168.0, 96.0)
                                .with_backdrop_label(label);
                        card.settings_preview_card_with_layout(
                            mix_key(card_key, 0x10),
                            preview_layout,
                            preview_desc,
                        );

                        let mut footer_desc = RawNodeDesc::container()
                            .row()
                            .width(Dim::percent(100.0))
                            .align(Align::Center)
                            .gap(8.0)
                            .pointer_through();
                        footer_desc.flex_shrink = 0.0;
                        card.container(mix_key(card_key, 0x20), footer_desc, |footer| {
                            // 标准 Win11 单选圆点（恒定节点树与恒宽 1px 外环，以颜色与透明度切换选中态，零 topology_dirty/layout_dirty）。
                            let (outer_fill, outer_border) = if selected {
                                (Token::PRIMARY, Token::PRIMARY)
                            } else {
                                (Token::NONE, Token::OUTLINE_STRONG)
                            };
                            let mut radio_outer = RawNodeDesc::container()
                                .row()
                                .width(Dim::px(16.0))
                                .height(Dim::px(16.0))
                                .align(Align::Center)
                                .justify(unbound_abi::Justify::Center)
                                .radius(8.0)
                                .fill_token(u32::from(outer_fill.raw()))
                                .border(u32::from(outer_border.raw()), 1.0)
                                .pointer_through();
                            radio_outer.flex_shrink = 0.0;
                            footer.container(mix_key(card_key, 0x30), radio_outer, |dot| {
                                let mut inner = RawNodeDesc::container()
                                    .width(Dim::px(6.0))
                                    .height(Dim::px(6.0))
                                    .radius(4.0)
                                    .fill_token(u32::from(Token::ON_PRIMARY.raw()))
                                    .opacity(if selected { 1.0 } else { 0.0 })
                                    .pointer_through();
                                inner.flex_shrink = 0.0;
                                dot.container(mix_key(card_key, 0x40), inner, |_| {});
                            });
                            footer.text_primary(
                                mix_key(card_key, 0x50),
                                label,
                                typography::font_size::BODY,
                                typography::weight::REGULAR,
                            );
                        });
                    });
                });
            }
        });
    });
}

/// 渲染「外观与颜色（Appearance）」内置模块（4 卡片主题预览选择器、Win11 下拉菜单与可动画折叠色板）。
fn render_appearance_module(
    col: &mut ViewBuilder<'_>,
    root_key: u64,
    config: &SettingsViewConfig<'_>,
    state: &SettingsState,
    view_state: &SettingsViewState,
    strings: &SettingsStrings,
    hooks: &mut dyn SettingsRenderHooks,
) {
    let mod_key = mix_key(root_key, 0xa99e_a200);
    let hl = |id: &str| view_state.highlighted_item_id.as_deref() == Some(id);
    // 7 张核心外观设置卡统一收敛入 settings_card_stack，保持 Win11 规范 3px 外框间距。
    col.settings_card_stack(mix_key(mod_key, 0x057a_c400), |col| {
        render_theme_preview_card_selector(col, mod_key, config, state, hl("appearance.theme"));

        // 表面材质与窗口后景材质由语义化 SettingsCardGroup 自动管理 3px 卡间间距与显式图标槽位（ADR-0085）。
        col.settings_card_group(mix_key(mod_key, 0x10), |group| {
            group.card_highlighted(
                mix_key(mod_key, 0x102),
                SettingsIconSlot::fluent(FluentIcon::Layers),
                strings.surface_style_label,
                strings.surface_style_description,
                hl("appearance.surface_style"),
                |right, _| {
                    let options = vec![
                        strings.surface_style_acrylic.to_owned(),
                        strings.surface_style_solid.to_owned(),
                        strings.surface_style_translucent.to_owned(),
                        strings.surface_style_flat.to_owned(),
                    ];
                    let selected = match state.appearance.surface_style {
                        SurfaceStyle::Acrylic => 0,
                        SurfaceStyle::Solid => 1,
                        SurfaceStyle::Translucent => 2,
                        SurfaceStyle::Flat => 3,
                    };
                    let mut desc = SelectDesc::new(Rect::ZERO, options);
                    desc.initial_selection = Some(selected);
                    right.unscoped(|ui| {
                        ui.select_action(SETTINGS_SELECT_SURFACE_STYLE_KEY, desc, |idx| {
                            let style = match idx {
                                1 => SurfaceStyle::Solid,
                                2 => SurfaceStyle::Translucent,
                                3 => SurfaceStyle::Flat,
                                _ => SurfaceStyle::Acrylic,
                            };
                            SettingsEvent::SurfaceStyleChanged(style)
                        });
                    });
                },
            );
        });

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
            ui.settings_expander_with_header_control_and_icon_slot(
                SETTINGS_EXPANDER_ACCENT_KEY,
                SettingsIconSlot::fluent(FluentIcon::Palette),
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
                                        let ev = SettingsEvent::AccentModeChanged(
                                            AccentMode::Custom(rgb),
                                        );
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

                    // 自定义颜色区域：Win11 风格 ColorPicker（二维色盘 + 色相滑块）与 #RRGGBB 输入框联动。
                    let mut picker_rgb =
                        parse_hex_rgb(&view_state.hex_input).unwrap_or(fallback_manual_rgb);
                    card.custom_row(mix_key(mod_key, 0x260), |row| {
                        row.col_stretch(mix_key(mod_key, 0x261), 8.0, |inner| {
                            inner.text_muted(
                                mix_key(mod_key, 0x262),
                                strings.accent_custom,
                                typography::font_size::CAPTION,
                            );
                            inner.unscoped(|ui| {
                                let current_rgb = {
                                    let st = ui.use_state::<ColorPickerState>(
                                        SETTINGS_ACCENT_COLOR_PICKER_KEY,
                                    );
                                    color_to_hex_rgb(st.color())
                                };
                                picker_rgb = current_rgb;
                                let mut desc =
                                    ColorPickerDesc::picker().with_format(ColorFormat::Hex);
                                desc.rect = Rect::new(0.0, 0.0, 280.0, 200.0);
                                desc.swatches.clear();
                                desc.label = strings.accent_custom.to_owned();
                                ui.bind_action(
                                    SETTINGS_ACCENT_COLOR_PICKER_KEY,
                                    SettingsEvent::AccentModeChanged(AccentMode::Custom(
                                        current_rgb,
                                    )),
                                );
                                ui.color_picker(SETTINGS_ACCENT_COLOR_PICKER_KEY, desc);
                            });
                        });
                    });

                    // 自定义 #RRGGBB Hex 输入与应用按钮（按钮文案随语言本地化）。
                    card.row(
                        mix_key(mod_key, 0x26),
                        strings.accent_custom,
                        format_hex_rgb(parse_hex_rgb(&view_state.hex_input).unwrap_or(picker_rgb)),
                        |right, _| {
                            right.unscoped(|ui| {
                                ui.text_input(
                                    SETTINGS_ACCENT_HEX_INPUT_KEY,
                                    TextInputDesc::new(Rect::ZERO).placeholder("#0078D4"),
                                );
                                let apply_key = encode_action_key(KIND_ACCENT_HEX_APPLY, 0);
                                let apply_btn = ButtonDesc::label(strings.action_apply)
                                    .variant(ButtonVariant::Primary)
                                    .size(ButtonSize::Sm);
                                let target_rgb =
                                    parse_hex_rgb(&view_state.hex_input).unwrap_or(picker_rgb);
                                ui.button_action(
                                    apply_key,
                                    apply_btn,
                                    SettingsEvent::AccentModeChanged(AccentMode::Custom(
                                        target_rgb,
                                    )),
                                );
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
                                    SwitchDesc::labeled(
                                        "",
                                        state.appearance.show_accent_on_title_bar,
                                    )
                                    .with_state_labels(strings.toggle_on, strings.toggle_off),
                                );
                            });
                        },
                    );
                },
            );
        });

        // 圆角系统可动画折叠卡片（Win11 规范：保留 68px 折叠头与 28px 双基线 + 1px 分隔线，
        // 展开体内宽屏左控右预览双栏、窄屏 < 640px 自动上下堆叠）。
        let corner_settings = state.appearance.corner;
        let corner_expanded = view_state.is_section_expanded("appearance.corner_system")
            || hl("appearance.corner_system");
        let effective_n = corner_settings.effective_n();
        let css_k = corner_settings.css_k();
        let viewport_w = col.viewport_rect().size.x;
        let sidebar_occupied = if config.show_sidebar
            && viewport_w >= typography::geometry::SETTINGS_NAV_COLLAPSE_BREAKPOINT
        {
            config.sidebar_width
        } else {
            0.0
        };
        let available_content_w = (viewport_w - sidebar_occupied)
            .min(config.max_content_width)
            .max(0.0);
        let stacked_preview = available_content_w < CORNER_PREVIEW_STACK_BREAKPOINT;
        let preview_w = if stacked_preview {
            (available_content_w - 136.0).clamp(0.0, CORNER_PREVIEW_WIDTH)
        } else {
            CORNER_PREVIEW_WIDTH
        };
        let preview_h = (CORNER_PREVIEW_HEIGHT * (preview_w / CORNER_PREVIEW_WIDTH)).round();
        let preview_readout = if corner_settings.is_sharp() {
            strings.corner_preview_sharp_readout.to_owned()
        } else {
            format!(
                "n = {:.2} · K = {:.2} · ×{:.2}",
                effective_n,
                css_k,
                corner_settings.effective_radius_scale()
            )
        };
        let preview_a11y_label =
            format!("{}: {}", strings.corner_preview_a11y_label, preview_readout);
        let preview_desc = CornerPreviewDesc::new(corner_settings)
            .with_size(preview_w, preview_h)
            .with_label(preview_a11y_label);
        let preview_rect = Rect::new(0.0, 0.0, preview_w, preview_h);
        let preview_legend = if corner_settings.is_sharp() {
            None
        } else if preview_desc.shows_css_reference_for_rect(preview_rect) {
            Some(strings.corner_preview_reference_legend)
        } else {
            Some(strings.corner_preview_reference_exact)
        };
        col.unscoped(|ui| {
            ui.settings_expander_with_header_control_and_icon_slot(
                SETTINGS_EXPANDER_CORNER_KEY,
                SettingsIconSlot::fluent(FluentIcon::Square),
                strings.corner_label,
                strings.corner_description,
                corner_expanded,
                |header_right| {
                    let options = vec![
                        strings.corner_preset_sharp.to_owned(),
                        strings.corner_preset_css_round.to_owned(),
                        strings.corner_preset_xiaomi.to_owned(),
                        strings.corner_preset_ios.to_owned(),
                        strings.corner_preset_custom.to_owned(),
                    ];
                    let selected = match corner_settings.preset {
                        CornerPreset::Sharp => 0,
                        CornerPreset::CssRound => 1,
                        CornerPreset::XiaomiAlive => 2,
                        CornerPreset::IosSquircle => 3,
                        CornerPreset::Custom => 4,
                    };
                    let mut desc = SelectDesc::new(Rect::ZERO, options);
                    desc.initial_selection = Some(selected);
                    header_right.unscoped(|u| {
                        u.select_action(SETTINGS_SELECT_CORNER_PRESET_KEY, desc, |idx| {
                            let preset = match idx {
                                0 => CornerPreset::Sharp,
                                2 => CornerPreset::XiaomiAlive,
                                3 => CornerPreset::IosSquircle,
                                4 => CornerPreset::Custom,
                                _ => CornerPreset::CssRound,
                            };
                            SettingsEvent::CornerPresetChanged(preset)
                        });
                    });
                },
                |card| {
                    card.custom_row(mix_key(mod_key, 0x31), |row| {
                        let mut split_desc = if stacked_preview {
                            RawNodeDesc::container()
                                .column()
                                .width(Dim::percent(100.0))
                                .gap(16.0)
                                .align(Align::Stretch)
                        } else {
                            RawNodeDesc::container()
                                .row()
                                .width(Dim::percent(100.0))
                                .gap(24.0)
                                .align(Align::FlexStart)
                        };
                        split_desc.min_width = Dim::px(0.0);

                        row.container(mix_key(mod_key, 0x310), split_desc, |split| {
                            // 左列（窄屏为上方）：圆角尺度下拉框 + 连续曲率滑块 + DWM 档位说明。
                            let mut controls_desc = RawNodeDesc::container()
                                .column()
                                .gap(12.0)
                                .align(Align::Stretch);
                            if stacked_preview {
                                controls_desc = controls_desc.width(Dim::percent(100.0));
                            } else {
                                controls_desc.flex_grow = 1.0;
                                controls_desc.flex_shrink = 1.0;
                            }
                            controls_desc.min_width = Dim::px(0.0);

                            split.container(mix_key(mod_key, 0x311), controls_desc, |controls| {
                                // 圆角尺度选择行（无 / 紧凑 / 标准 / 宽松）。
                                let mut scale_row_desc = RawNodeDesc::container()
                                    .row()
                                    .width(Dim::percent(100.0))
                                    .gap(12.0)
                                    .align(Align::Center);
                                scale_row_desc.min_width = Dim::px(0.0);
                                controls.container(
                                    mix_key(mod_key, 0x312),
                                    scale_row_desc,
                                    |scale_row| {
                                        let mut text_col_desc = RawNodeDesc::container()
                                            .column()
                                            .gap(2.0)
                                            .align(Align::Stretch);
                                        text_col_desc.flex_grow = 1.0;
                                        text_col_desc.flex_shrink = 1.0;
                                        text_col_desc.min_width = Dim::px(0.0);
                                        scale_row.container(
                                            mix_key(mod_key, 0x313),
                                            text_col_desc,
                                            |text_col| {
                                                text_col.text_primary(
                                                    mix_key(mod_key, 0x314),
                                                    strings.corner_radius_scale_label,
                                                    typography::font_size::BODY,
                                                    typography::weight::REGULAR,
                                                );
                                                text_col.text_muted_wrap(
                                                    mix_key(mod_key, 0x315),
                                                    strings.corner_radius_scale_description,
                                                    TextStyle::sized(
                                                        typography::font_size::CAPTION,
                                                    ),
                                                );
                                            },
                                        );
                                        let options = vec![
                                            strings.corner_scale_none.to_owned(),
                                            strings.corner_scale_compact.to_owned(),
                                            strings.corner_scale_standard.to_owned(),
                                            strings.corner_scale_generous.to_owned(),
                                        ];
                                        let selected = match corner_settings.radius_scale {
                                            CornerRadiusScale::None => 0,
                                            CornerRadiusScale::Compact => 1,
                                            CornerRadiusScale::Standard => 2,
                                            CornerRadiusScale::Generous => 3,
                                        };
                                        let mut desc = SelectDesc::new(Rect::ZERO, options);
                                        desc.initial_selection = Some(selected);
                                        scale_row.unscoped(|u| {
                                            u.select_action(
                                                SETTINGS_SELECT_CORNER_SCALE_KEY,
                                                desc,
                                                |idx| {
                                                    let scale = match idx {
                                                        0 => CornerRadiusScale::None,
                                                        1 => CornerRadiusScale::Compact,
                                                        3 => CornerRadiusScale::Generous,
                                                        _ => CornerRadiusScale::Standard,
                                                    };
                                                    SettingsEvent::CornerRadiusScaleChanged(scale)
                                                },
                                            );
                                        });
                                    },
                                );

                                // 连续曲率滑块（1.0..=10.0，步进 0.1，实时展示 n 与 CSS superellipse(K)）。
                                controls.col_stretch(mix_key(mod_key, 0x320), 6.0, |inner| {
                                    let readout = format!(
                                        "{} — n = {:.2} · CSS superellipse({:.2})",
                                        strings.corner_curvature_label, effective_n, css_k
                                    );
                                    inner.text_muted_wrap(
                                        mix_key(mod_key, 0x321),
                                        readout,
                                        TextStyle::sized(typography::font_size::CAPTION),
                                    );
                                    inner.unscoped(|u| {
                                        let slider = SliderDesc::new(
                                            Rect::ZERO,
                                            strings.corner_curvature_label,
                                            effective_n,
                                            1.0,
                                            10.0,
                                        )
                                        .with_step(0.1);
                                        u.slider(SETTINGS_SLIDER_CORNER_N_KEY, slider);
                                    });
                                });

                                // 超椭圆方程与 OS 窗口 DWM 离散档位说明文案。
                                controls.text_muted_wrap(
                                    mix_key(mod_key, 0x330),
                                    strings.corner_curvature_note,
                                    TextStyle::sized(typography::font_size::CAPTION),
                                );
                            });

                            // 右列（窄屏为下方）：大尺寸超椭圆实时预览画布 + 实时参数读数与 n=2.0 参考线图例。
                            let mut preview_col_desc = RawNodeDesc::container()
                                .column()
                                .gap(6.0)
                                .align(Align::Stretch);
                            if stacked_preview {
                                preview_col_desc = preview_col_desc.width(Dim::percent(100.0));
                            } else {
                                preview_col_desc = preview_col_desc.width(Dim::px(preview_w));
                                preview_col_desc.flex_shrink = 0.0;
                            }
                            preview_col_desc.min_width = Dim::px(0.0);

                            split.container(
                                mix_key(mod_key, 0x340),
                                preview_col_desc,
                                |preview_col| {
                                    preview_col.text_primary(
                                        mix_key(mod_key, 0x341),
                                        strings.corner_preview_title,
                                        typography::font_size::CAPTION,
                                        typography::weight::SEMIBOLD,
                                    );
                                    preview_col.unscoped(|u| {
                                        let mut preview_layout = RawNodeDesc::container()
                                            .size(preview_w, preview_h)
                                            .pointer_through();
                                        preview_layout.flex_shrink = 0.0;
                                        u.corner_preview_with_layout(
                                            SETTINGS_CORNER_PREVIEW_KEY,
                                            preview_layout,
                                            preview_desc,
                                        );
                                    });
                                    preview_col.text_muted_wrap(
                                        mix_key(mod_key, 0x342),
                                        preview_readout,
                                        TextStyle::sized(typography::font_size::CAPTION),
                                    );
                                    if let Some(legend) = preview_legend {
                                        preview_col.text_muted_wrap(
                                            mix_key(mod_key, 0x343),
                                            legend,
                                            TextStyle::sized(typography::font_size::CAPTION),
                                        );
                                    }
                                },
                            );
                        });
                    });
                },
            );
        });

        // 外观「外框与焦点（Outline & Focus）」折叠卡片组（ADR-0114 / ADR-0124：
        // 统一调节主外框宽度 1.0..=4.0px、外扩贴合间距 0.0..=4.0px 与焦点环显示策略，并展示实时像素读数与 0.75x 轻焦点派生提示）。
        let outline_focus = state.appearance.outline_focus;
        let outline_metrics = outline_focus.metrics();
        let effective_policy = outline_focus.effective_focus_visual_policy();
        let policy_label = match effective_policy {
            FocusVisualPolicy::Auto | FocusVisualPolicy::Never => strings.focus_policy_auto,
            FocusVisualPolicy::Always => strings.focus_policy_always,
        };
        let outline_subtitle = format!(
            "{:.1}px · {:.1}px · {}",
            outline_metrics.selection_outline_width, outline_metrics.outset_gap, policy_label
        );
        let outline_expanded = view_state.is_section_expanded("appearance.outline_focus")
            || view_state.highlighted_item_id.as_deref().is_some_and(|id| {
                id == "appearance.outline_focus" || id.starts_with("appearance.outline_focus.")
            });
        col.unscoped(|ui| {
            ui.settings_expander_with_icon_slot(
                SETTINGS_EXPANDER_OUTLINE_FOCUS_KEY,
                SettingsIconSlot::fluent(FluentIcon::SelectAll),
                strings.outline_focus_label,
                outline_subtitle,
                outline_expanded,
                |card| {
                    // 第 1 行：外框主宽度调节（1.0..=4.0px 连续步进滑块 + 预设档位 + 实时像素与 0.75x 轻焦点/焦点环读数）。
                    card.custom_row_highlighted(
                        mix_key(mod_key, 0x51),
                        hl("appearance.outline_focus.primary_width"),
                        |row| {
                            row.col_stretch(mix_key(mod_key, 0x510), 8.0, |inner| {
                                inner.text_primary(
                                    mix_key(mod_key, 0x511),
                                    strings.outline_primary_width_label,
                                    typography::font_size::BODY,
                                    typography::weight::REGULAR,
                                );
                                inner.text_muted_wrap(
                                    mix_key(mod_key, 0x512),
                                    strings.outline_primary_width_description,
                                    TextStyle::sized(typography::font_size::CAPTION),
                                );
                                let width_readout = format!(
                                    "{:.2}px · {} {:.2}px · {} {:.2} / {:.2}px",
                                    outline_metrics.selection_outline_width,
                                    strings.outline_light_focus_hint,
                                    outline_metrics.light_focus_outline_width,
                                    strings.outline_focus_ring_hint,
                                    outline_metrics.focus_ring_outer_width,
                                    outline_metrics.focus_ring_inner_width,
                                );
                                inner.text_muted_wrap(
                                    mix_key(mod_key, 0x513),
                                    width_readout,
                                    TextStyle::sized(typography::font_size::CAPTION),
                                );
                                inner.unscoped(|u| {
                                    let slider = SliderDesc::new(
                                        Rect::ZERO,
                                        strings.outline_primary_width_label,
                                        outline_metrics.selection_outline_width,
                                        MIN_OUTLINE_PRIMARY_WIDTH,
                                        MAX_OUTLINE_PRIMARY_WIDTH,
                                    )
                                    .with_step(0.25);
                                    u.slider(SETTINGS_SLIDER_OUTLINE_WIDTH_KEY, slider);
                                });
                                inner.row_wrap(mix_key(mod_key, 0x514), 6.0, |wrap| {
                                    for (idx, &preset_w) in
                                        OUTLINE_PRIMARY_WIDTH_PRESETS.iter().enumerate()
                                    {
                                        let active = (outline_metrics.selection_outline_width
                                            - preset_w)
                                            .abs()
                                            < 0.01;
                                        let label = format!("{preset_w:.1}px");
                                        let key = encode_action_key(
                                            KIND_OUTLINE_WIDTH_PRESET,
                                            idx as u32,
                                        );
                                        wrap.unscoped(|u| {
                                            u.button_action(
                                                key,
                                                segment_button(label, active),
                                                SettingsEvent::OutlinePrimaryWidthChanged(preset_w),
                                            );
                                        });
                                    }
                                });
                            });
                        },
                    );

                    // 第 2 行：外扩贴合间距调节（0.0..=4.0px 连续步进滑块 + 预设档位 + 实时像素读数）。
                    card.custom_row_highlighted(
                        mix_key(mod_key, 0x52),
                        hl("appearance.outline_focus.outset_gap"),
                        |row| {
                            row.col_stretch(mix_key(mod_key, 0x520), 8.0, |inner| {
                                inner.text_primary(
                                    mix_key(mod_key, 0x521),
                                    strings.outline_outset_gap_label,
                                    typography::font_size::BODY,
                                    typography::weight::REGULAR,
                                );
                                inner.text_muted_wrap(
                                    mix_key(mod_key, 0x522),
                                    strings.outline_outset_gap_description,
                                    TextStyle::sized(typography::font_size::CAPTION),
                                );
                                let gap_readout = if outline_metrics.outset_gap <= 0.01 {
                                    format!(
                                        "{:.1}px ({})",
                                        outline_metrics.outset_gap, strings.outline_gap_flush_hint
                                    )
                                } else {
                                    format!("{:.1}px", outline_metrics.outset_gap)
                                };
                                inner.text_muted_wrap(
                                    mix_key(mod_key, 0x523),
                                    gap_readout,
                                    TextStyle::sized(typography::font_size::CAPTION),
                                );
                                inner.unscoped(|u| {
                                    let slider = SliderDesc::new(
                                        Rect::ZERO,
                                        strings.outline_outset_gap_label,
                                        outline_metrics.outset_gap,
                                        MIN_OUTLINE_OUTSET_GAP,
                                        MAX_OUTLINE_OUTSET_GAP,
                                    )
                                    .with_step(0.5);
                                    u.slider(SETTINGS_SLIDER_OUTLINE_GAP_KEY, slider);
                                });
                                inner.row_wrap(mix_key(mod_key, 0x524), 6.0, |wrap| {
                                    for (idx, &preset_g) in
                                        OUTLINE_OUTSET_GAP_PRESETS.iter().enumerate()
                                    {
                                        let active =
                                            (outline_metrics.outset_gap - preset_g).abs() < 0.01;
                                        let label = format!("{preset_g:.1}px");
                                        let key =
                                            encode_action_key(KIND_OUTLINE_GAP_PRESET, idx as u32);
                                        wrap.unscoped(|u| {
                                            u.button_action(
                                                key,
                                                segment_button(label, active),
                                                SettingsEvent::OutlineOutsetGapChanged(preset_g),
                                            );
                                        });
                                    }
                                });
                            });
                        },
                    );

                    // 第 3 行：焦点显示策略（仅键盘触发 Auto / 始终显示 Always）。
                    card.row_highlighted(
                        mix_key(mod_key, 0x53),
                        strings.focus_visual_policy_label,
                        strings.focus_visual_policy_description,
                        hl("appearance.outline_focus.policy"),
                        |right, _| {
                            let options = vec![
                                strings.focus_policy_auto.to_owned(),
                                strings.focus_policy_always.to_owned(),
                            ];
                            let selected = match effective_policy {
                                FocusVisualPolicy::Auto | FocusVisualPolicy::Never => 0,
                                FocusVisualPolicy::Always => 1,
                            };
                            let mut desc = SelectDesc::new(Rect::ZERO, options);
                            desc.initial_selection = Some(selected);
                            right.unscoped(|u| {
                                u.select_action(SETTINGS_SELECT_FOCUS_POLICY_KEY, desc, |idx| {
                                    let policy = match idx {
                                        1 => FocusVisualPolicy::Always,
                                        _ => FocusVisualPolicy::Auto,
                                    };
                                    SettingsEvent::FocusVisualPolicyChanged(policy)
                                });
                            });
                        },
                    );
                },
            );
        });

        // 外观「标签宽度模式（Tab Width Mode）」设置卡片组：
        // 选择 Adaptive / Fixed 模式；仅当选中 Fixed 时条件展示固定宽度滑块（100..=280dp，步进 10dp）。
        col.settings_card_group(mix_key(mod_key, 0x60), |group| {
            let tab_sizing = state.appearance.tab_sizing.sanitized();
            group.card_highlighted(
                mix_key(mod_key, 0x61),
                SettingsIconSlot::fluent(FluentIcon::Window),
                strings.tab_width_mode_label,
                strings.tab_width_mode_description,
                hl("appearance.tab_sizing"),
                |right, _| {
                    let options = vec![
                        strings.tab_width_mode_adaptive.to_owned(),
                        strings.tab_width_mode_fixed.to_owned(),
                    ];
                    let selected = match tab_sizing.mode {
                        TabWidthModePreference::Adaptive => 0,
                        TabWidthModePreference::Fixed => 1,
                    };
                    let mut desc = SelectDesc::new(Rect::ZERO, options);
                    desc.initial_selection = Some(selected);
                    right.unscoped(|u| {
                        u.select_action(SETTINGS_SELECT_TAB_WIDTH_MODE_KEY, desc, |idx| {
                            let mode = match idx {
                                1 => TabWidthModePreference::Fixed,
                                _ => TabWidthModePreference::Adaptive,
                            };
                            SettingsEvent::TabWidthModeChanged(mode)
                        });
                    });
                },
            );

            if tab_sizing.mode == TabWidthModePreference::Fixed {
                let fixed_width = tab_sizing.clamped_fixed_width();
                let fixed_width_dp = fixed_width.round() as u32;
                group.card_highlighted(
                    mix_key(mod_key, 0x62),
                    SettingsIconSlot::ExplicitlyIconless,
                    strings.tab_fixed_width_label,
                    strings.tab_fixed_width_description,
                    hl("appearance.tab_sizing.fixed_width"),
                    |right, _| {
                        right.row_start(mix_key(mod_key, 0x63), 8.0, |ctrls| {
                            ctrls.text_muted(
                                mix_key(mod_key, 0x64),
                                format!("{fixed_width_dp} dp"),
                                typography::font_size::BODY,
                            );
                            ctrls.unscoped(|u| {
                                let slider = SliderDesc::new(
                                    Rect::new(0.0, 0.0, 180.0, 32.0),
                                    "",
                                    fixed_width,
                                    MIN_TAB_FIXED_WIDTH,
                                    MAX_TAB_FIXED_WIDTH,
                                )
                                .with_step(TAB_FIXED_WIDTH_UI_STEP_DP);
                                u.slider(SETTINGS_SLIDER_TAB_FIXED_WIDTH_KEY, slider);
                            });
                        });
                    },
                );
            }
        });

        // 外观「动画（Animations）」折叠块（ADR-0123：L3 单色 Sparkles、动态状态副标题、内联总开关与 6 条子行）。
        let os_reduced = config
            .system_reduced_motion
            .unwrap_or_else(unbound_platform::prefers_reduced_motion);
        let master_enabled = state.motion.enabled;
        let reduced_active = master_enabled && state.motion.effective_reduced_motion(os_reduced);
        let animations_subtitle = if !master_enabled {
            strings.animations_status_off.to_owned()
        } else if reduced_active {
            match state.motion.reduced_motion {
                ReducedMotionMode::AlwaysOn => strings.animations_status_reduced_on.to_owned(),
                ReducedMotionMode::FollowSystem | ReducedMotionMode::AlwaysOff => {
                    strings.animations_status_reduced_system.to_owned()
                }
            }
        } else {
            format!(
                "{} · {}",
                strings.animations_status_enabled,
                format_animation_speed_label(state.motion.animation_speed)
            )
        };
        let animations_expanded = view_state.is_section_expanded("appearance.animations")
            || view_state.highlighted_item_id.as_deref().is_some_and(|id| {
                id == "appearance.animations" || id.starts_with("appearance.animations.")
            });
        let speed_options: Vec<String> = ANIMATION_SPEED_PRESETS
            .iter()
            .map(|&speed| format_animation_speed_label(speed))
            .collect();
        let master_disabled = !master_enabled;
        let controls_disabled = master_disabled || reduced_active;

        col.unscoped(|ui| {
            ui.settings_expander_with_header_control_and_icon_slot(
                SETTINGS_EXPANDER_ANIMATIONS_KEY,
                SettingsIconSlot::fluent(FluentIcon::Sparkles),
                strings.animations_label,
                animations_subtitle,
                animations_expanded,
                |header_right| {
                    let mut next_motion = state.motion.clone();
                    next_motion.enabled = !master_enabled;
                    header_right.unscoped(|u| {
                        u.bind_action(
                            SETTINGS_SWITCH_ANIMATIONS_MASTER_KEY,
                            SettingsEvent::MotionChanged(next_motion),
                        );
                        u.switch(
                            SETTINGS_SWITCH_ANIMATIONS_MASTER_KEY,
                            SwitchDesc::labeled("", master_enabled)
                                .with_state_labels(strings.toggle_on, strings.toggle_off),
                        );
                    });
                },
                |card| {
                    // 第 1 行：减弱动态效果（总开关开启且减弱动态生效时必须保持可用，防锁死）。
                    card.row_highlighted(
                        mix_key(mod_key, 0x41),
                        strings.reduced_motion_label,
                        "",
                        hl("appearance.animations.reduced_motion"),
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
                            right.unscoped(|u| {
                                if master_disabled {
                                    u.add(
                                        SETTINGS_SELECT_REDUCED_MOTION_KEY,
                                        DisabledAwareWidget {
                                            inner: desc,
                                            disabled: true,
                                        },
                                    );
                                } else {
                                    u.select_action(
                                        SETTINGS_SELECT_REDUCED_MOTION_KEY,
                                        desc,
                                        move |idx| {
                                            let mode = match idx {
                                                1 => ReducedMotionMode::AlwaysOn,
                                                2 => ReducedMotionMode::AlwaysOff,
                                                _ => ReducedMotionMode::FollowSystem,
                                            };
                                            SettingsEvent::MotionChanged(MotionSettings {
                                                reduced_motion: mode,
                                                ..base_motion.clone()
                                            })
                                        },
                                    );
                                }
                            });
                        },
                    );

                    // 第 2 行：默认动画速度（0.5x..2.0x）。
                    card.row_highlighted(
                        mix_key(mod_key, 0x42),
                        strings.animation_speed_label,
                        "",
                        hl("appearance.animations.speed"),
                        |right, _| {
                            let selected = nearest_preset_index(
                                &ANIMATION_SPEED_PRESETS,
                                state.motion.animation_speed,
                            );
                            let mut desc = SelectDesc::new(Rect::ZERO, speed_options.clone());
                            desc.initial_selection = Some(selected);
                            let base_motion = state.motion.clone();
                            right.unscoped(|u| {
                                if controls_disabled {
                                    u.add(
                                        SETTINGS_SELECT_ANIM_SPEED_KEY,
                                        DisabledAwareWidget {
                                            inner: desc,
                                            disabled: true,
                                        },
                                    );
                                } else {
                                    u.select_action(
                                        SETTINGS_SELECT_ANIM_SPEED_KEY,
                                        desc,
                                        move |idx| {
                                            let speed = ANIMATION_SPEED_PRESETS
                                                .get(idx)
                                                .copied()
                                                .unwrap_or(1.0);
                                            SettingsEvent::MotionChanged(MotionSettings {
                                                animation_speed: speed,
                                                ..base_motion.clone()
                                            })
                                        },
                                    );
                                }
                            });
                        },
                    );

                    // 第 3–7 行：五分类动效独立开关与速度覆写复合行（[速度 Select] + 8px + [ToggleSwitch]）。
                    let categories = [
                        (
                            unbound_anim::MotionCategory::Movement,
                            0x43_u64,
                            "appearance.animations.movement",
                            strings.motion_cat_movement_label,
                        ),
                        (
                            unbound_anim::MotionCategory::SurfaceFade,
                            0x44_u64,
                            "appearance.animations.surface_fade",
                            strings.motion_cat_surface_fade_label,
                        ),
                        (
                            unbound_anim::MotionCategory::Scrolling,
                            0x45_u64,
                            "appearance.animations.scrolling",
                            strings.motion_cat_scrolling_label,
                        ),
                        (
                            unbound_anim::MotionCategory::Decorative,
                            0x46_u64,
                            "appearance.animations.decorative",
                            strings.motion_cat_decorative_label,
                        ),
                        (
                            unbound_anim::MotionCategory::LayoutTransition,
                            0x47_u64,
                            "appearance.animations.layout_transition",
                            strings.motion_cat_layout_transition_label,
                        ),
                    ];

                    for (category, row_salt, item_id, label) in categories {
                        let cat_cfg = state.motion.categories.get(category);
                        let select_disabled = controls_disabled || !cat_cfg.enabled;
                        let switch_disabled = controls_disabled;
                        let select_key = settings_motion_category_speed_key(category);
                        let switch_key = settings_motion_category_toggle_key(category);
                        let subtitle = if category == unbound_anim::MotionCategory::Decorative {
                            strings.motion_cat_decorative_subtitle
                        } else {
                            ""
                        };

                        card.row_highlighted(
                            mix_key(mod_key, row_salt),
                            label,
                            subtitle,
                            hl(item_id),
                            |right, _| {
                                let mut cat_options =
                                    Vec::with_capacity(ANIMATION_SPEED_PRESETS.len() + 1);
                                cat_options.push(strings.animation_speed_follow_default.to_owned());
                                cat_options.extend(speed_options.iter().cloned());
                                let selected = match cat_cfg.speed_scale {
                                    None => 0,
                                    Some(s) => {
                                        nearest_preset_index(&ANIMATION_SPEED_PRESETS, s) + 1
                                    }
                                };
                                let mut select_desc = SelectDesc::new(Rect::ZERO, cat_options);
                                select_desc.initial_selection = Some(selected);
                                let base_motion_sel = state.motion.clone();

                                let mut next_motion_sw = state.motion.clone();
                                next_motion_sw.categories.get_mut(category).enabled =
                                    !cat_cfg.enabled;
                                let switch_desc = SwitchDesc::labeled("", cat_cfg.enabled)
                                    .with_state_labels(strings.toggle_on, strings.toggle_off);

                                right.unscoped(|u| {
                                    if select_disabled {
                                        u.add(
                                            select_key,
                                            DisabledAwareWidget {
                                                inner: select_desc,
                                                disabled: true,
                                            },
                                        );
                                    } else {
                                        u.select_action(select_key, select_desc, move |idx| {
                                            let mut next = base_motion_sel.clone();
                                            next.categories.get_mut(category).speed_scale =
                                                if idx == 0 {
                                                    None
                                                } else {
                                                    ANIMATION_SPEED_PRESETS.get(idx - 1).copied()
                                                };
                                            SettingsEvent::MotionChanged(next)
                                        });
                                    }

                                    if switch_disabled {
                                        u.add(
                                            switch_key,
                                            DisabledAwareWidget {
                                                inner: switch_desc,
                                                disabled: true,
                                            },
                                        );
                                    } else {
                                        u.bind_action(
                                            switch_key,
                                            SettingsEvent::MotionChanged(next_motion_sw),
                                        );
                                        u.switch(switch_key, switch_desc);
                                    }
                                });
                            },
                        );
                    }
                },
            );
        });
    });

    hooks.render_slot(
        col,
        SettingsExtensionSlot::ModuleExtraOptions(BuiltinSettingsModule::Appearance),
    );
    hooks.render_slot(
        col,
        SettingsExtensionSlot::ModuleFooterSections(BuiltinSettingsModule::Appearance),
    );
}

/// 格式化动画速度倍率为紧凑英文后缀标签（如 `0.5x`、`0.75x`、`1.0x`）。
fn format_animation_speed_label(speed: f32) -> String {
    let hundredths = (speed * 100.0).round() as i32;
    if hundredths % 10 == 0 {
        format!("{speed:.1}x")
    } else {
        format!("{speed:.2}x")
    }
}

/// 渲染「背景与材质（Background）」内置模块。
fn render_background_module(
    col: &mut ViewBuilder<'_>,
    root_key: u64,
    config: &SettingsViewConfig<'_>,
    state: &SettingsState,
    view_state: &SettingsViewState,
    strings: &SettingsStrings,
    hooks: &mut dyn SettingsRenderHooks,
) {
    let mod_key = mix_key(root_key, 0xbac4_0000);
    let hl = |id: &str| view_state.highlighted_item_id.as_deref() == Some(id);
    if config.show_preview_card {
        render_settings_preview_card(col, mod_key, config, state);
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
                    strings.background_video.to_owned(),
                ];
                let selected = match state.background.mode {
                    BackgroundMode::FollowDesktop => 0,
                    BackgroundMode::Picture => 1,
                    BackgroundMode::SolidColor => 2,
                    BackgroundMode::Slideshow => 3,
                    BackgroundMode::Video => 4,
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
                            4 => BackgroundMode::Video,
                            _ => BackgroundMode::FollowDesktop,
                        };
                        SettingsEvent::BackgroundChanged(next_bg)
                    });
                });
            },
        );

        match state.background.mode {
            BackgroundMode::FollowDesktop => {
                card.row_highlighted(
                    mix_key(mod_key, 0x20),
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

                let effective_theme = state.effective_theme_kind(config.system_dark);
                if state.appearance.backdrop != BackdropPreferenceKind::None
                    && effective_theme != ThemeKind::HighContrast
                {
                    let strength = state.appearance.effective_backdrop_strength();
                    let strength_pct = (strength * 100.0).round().clamp(0.0, 100.0) as u32;
                    card.row_highlighted(
                        mix_key(mod_key, 0x21),
                        strings.backdrop_strength_label,
                        strings.backdrop_strength_description,
                        hl("appearance.backdrop_strength"),
                        |right, _| {
                            right.text_muted(
                                mix_key(mod_key, 0x22),
                                format!("{strength_pct}%"),
                                typography::font_size::BODY,
                            );
                            right.unscoped(|u| {
                                let slider = SliderDesc::new(
                                    Rect::new(0.0, 0.0, 180.0, 32.0),
                                    "",
                                    strength,
                                    0.0,
                                    1.0,
                                )
                                .with_step(0.01);
                                u.slider(SETTINGS_SLIDER_BACKDROP_STRENGTH_KEY, slider);
                            });
                        },
                    );
                }
            }
            BackgroundMode::Picture => {
                let effective_pic = if !view_state.background_picture_path_input.is_empty() {
                    view_state.background_picture_path_input.clone()
                } else {
                    state.background.picture_path.clone().unwrap_or_default()
                };
                let picker_desc = PathPickerDesc::file(effective_pic)
                    .with_placeholder(strings.background_no_picture_selected)
                    .with_browse_tooltip(strings.background_browse_picture)
                    .with_allow_empty(true);
                render_background_path_picker_row(
                    card,
                    mix_key(mod_key, 0x30),
                    strings.background_picture,
                    SETTINGS_BG_PICTURE_PICKER_KEY,
                    picker_desc,
                    SettingsEvent::BrowsePictureRequested,
                    hl("background.picture"),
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
                render_blur_row(
                    card,
                    mix_key(mod_key, 0x35),
                    state,
                    strings,
                    hl("background.blur"),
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
                            let apply_btn = ButtonDesc::label(strings.action_apply)
                                .variant(ButtonVariant::Primary)
                                .size(ButtonSize::Sm);
                            if let Some(rgb) = parse_hex_rgb(&view_state.bg_hex_input) {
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
                let effective_folder = if !view_state.background_slideshow_folder_input.is_empty() {
                    view_state.background_slideshow_folder_input.clone()
                } else {
                    state
                        .background
                        .slideshow_folder
                        .clone()
                        .unwrap_or_default()
                };
                let picker_desc = PathPickerDesc::directory(effective_folder)
                    .with_placeholder(strings.background_no_album_folder_selected)
                    .with_browse_tooltip(strings.background_browse_folder)
                    .with_allow_empty(true);
                render_background_path_picker_row(
                    card,
                    mix_key(mod_key, 0x50),
                    strings.background_slideshow,
                    SETTINGS_BG_SLIDESHOW_PICKER_KEY,
                    picker_desc,
                    SettingsEvent::BrowseSlideshowFolderRequested,
                    false,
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
                render_blur_row(
                    card,
                    mix_key(mod_key, 0x54),
                    state,
                    strings,
                    hl("background.blur"),
                );
                render_opacity_row(
                    card,
                    mix_key(mod_key, 0x55),
                    state,
                    strings,
                    hl("background.scrim"),
                );
                render_scrim_row(
                    card,
                    mix_key(mod_key, 0x56),
                    state,
                    strings,
                    hl("background.scrim"),
                );
            }
            BackgroundMode::Video => {
                let effective_video = if !view_state.background_video_path_input.is_empty() {
                    view_state.background_video_path_input.clone()
                } else {
                    state.background.video_path.clone().unwrap_or_default()
                };
                let picker_desc = PathPickerDesc::file(effective_video)
                    .with_placeholder(strings.background_no_video_selected)
                    .with_browse_tooltip(strings.background_browse_video)
                    .with_allow_empty(true);
                render_background_path_picker_row(
                    card,
                    mix_key(mod_key, 0x60),
                    strings.background_video,
                    SETTINGS_BG_VIDEO_PICKER_KEY,
                    picker_desc,
                    SettingsEvent::BrowseVideoRequested,
                    hl("background.video"),
                );
                render_fit_row(
                    card,
                    mix_key(mod_key, 0x61),
                    state,
                    strings,
                    hl("background.fit"),
                );
                render_blur_row(
                    card,
                    mix_key(mod_key, 0x64),
                    state,
                    strings,
                    hl("background.blur"),
                );
                render_opacity_row(
                    card,
                    mix_key(mod_key, 0x62),
                    state,
                    strings,
                    hl("background.scrim"),
                );
                render_scrim_row(
                    card,
                    mix_key(mod_key, 0x63),
                    state,
                    strings,
                    hl("background.scrim"),
                );
            }
        }
    });

    hooks.render_slot(
        col,
        SettingsExtensionSlot::ModuleExtraOptions(BuiltinSettingsModule::Background),
    );
    hooks.render_slot(
        col,
        SettingsExtensionSlot::ModuleFooterSections(BuiltinSettingsModule::Background),
    );
}

/// 渲染自定义背景（图片 / 幻灯片文件夹 / 视频）路径选择器设置行。
///
/// 恪守 ADR-0062 / ADR-0079 零磁盘 I/O 红线：仅渲染响应式 `PathPicker` 并将浏览点击
/// 绑定为纯意图 `SettingsEvent`，不直接在设置视图层唤起磁盘 I/O。
fn render_background_path_picker_row(
    card: &mut unbound_app::SettingsCard<'_, '_>,
    row_key: u64,
    title: &str,
    picker_key: u64,
    picker_desc: PathPickerDesc,
    browse_event: SettingsEvent,
    highlighted: bool,
) {
    card.full_width_row_with_icon_slot_highlighted(
        row_key,
        SettingsIconSlot::ExplicitlyIconless,
        title,
        "",
        highlighted,
        |slot, _| {
            slot.unscoped(|ui| {
                ui.bind_action(PathPickerDesc::browse_key(picker_key), browse_event);
                ui.path_picker(picker_key, picker_desc);
            });
        },
    );
}

/// 渲染背景图片适应模式设置行（Win11 下拉菜单）。
fn render_fit_row(
    card: &mut unbound_app::SettingsCard<'_, '_>,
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

/// 渲染自定义媒体背景模糊强度预设调节行（Win11 下拉菜单，默认 `0%` 清晰直出）。
fn render_blur_row(
    card: &mut unbound_app::SettingsCard<'_, '_>,
    row_key: u64,
    state: &SettingsState,
    strings: &SettingsStrings,
    highlighted: bool,
) {
    let current_pct = (state.background.clamped_blur_strength() * 100.0).round() as u32;
    card.row_highlighted(
        row_key,
        strings.background_blur_label,
        format!("{current_pct}%"),
        highlighted,
        |right, _| {
            let options: Vec<String> = BG_BLUR_PRESETS
                .iter()
                .map(|&v| format!("{}%", (v * 100.0).round() as u32))
                .collect();
            let selected =
                nearest_preset_index(&BG_BLUR_PRESETS, state.background.clamped_blur_strength());
            let mut desc = SelectDesc::new(Rect::ZERO, options);
            desc.initial_selection = Some(selected);
            let base_bg = state.background.clone();
            right.unscoped(|ui| {
                ui.select_action(SETTINGS_SELECT_BG_BLUR_KEY, desc, move |idx| {
                    let mut next_bg = base_bg.clone();
                    if let Some(&val) = BG_BLUR_PRESETS.get(idx) {
                        next_bg.blur_strength = val;
                    }
                    SettingsEvent::BackgroundChanged(next_bg)
                });
            });
        },
    );
}

/// 渲染背景不透明度预设调节行（Win11 下拉菜单）。
fn render_opacity_row(
    card: &mut unbound_app::SettingsCard<'_, '_>,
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
    card: &mut unbound_app::SettingsCard<'_, '_>,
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

/// 将显示器刷新率格式化为简洁读数（整数刷新率省略小数位，小数保留两位，如 `144 Hz`、`59.94 Hz`）。
fn format_hz_readout(hz: f32) -> String {
    let clamped = resolve_display_refresh_hz(Some(hz));
    if (clamped - clamped.round()).abs() < 0.05 {
        format!("{} Hz", clamped.round() as u32)
    } else {
        format!("{clamped:.2} Hz")
    }
}

/// 返回常规与动画帧率上限预设的本地化文案。
fn format_base_frame_cap_label(cap: FrameRateCap, strings: &SettingsStrings) -> String {
    match cap {
        FrameRateCap::MatchDisplay => strings.frame_pacing_cap_match_display.to_owned(),
        FrameRateCap::Fixed(fps) => format!("{fps} FPS"),
        FrameRateCap::Unlimited => strings.frame_pacing_cap_unlimited.to_owned(),
    }
}

/// 返回主动交互频率上限预设的本地化文案。
fn format_interactive_frame_cap_label(
    cap: InteractiveFrameRateCap,
    strings: &SettingsStrings,
) -> String {
    match cap {
        InteractiveFrameRateCap::MatchDisplay => strings.frame_pacing_cap_match_display.to_owned(),
        InteractiveFrameRateCap::FollowInputWithCap(fps) => format!(
            "{} {fps} Hz{}",
            strings.frame_pacing_interactive_follow_prefix,
            strings.frame_pacing_interactive_follow_suffix
        ),
        InteractiveFrameRateCap::Unlimited => strings.frame_pacing_cap_unlimited.to_owned(),
    }
}

/// 返回呈现同步模式对应的本地化文案。
const fn present_sync_mode_label(mode: PresentSyncMode, strings: &SettingsStrings) -> &'static str {
    match mode {
        PresentSyncMode::Auto => strings.frame_pacing_sync_auto,
        PresentSyncMode::StrictVSync => strings.frame_pacing_sync_strict_vsync,
        PresentSyncMode::LowLatencyTearing => strings.frame_pacing_sync_low_latency_tearing,
    }
}

/// 返回实际 Vulkan 呈现模式的标准技术名称（专有名词保留英文）。
const fn actual_present_mode_name(mode: PresentMode) -> &'static str {
    match mode {
        PresentMode::FifoLatestReady => "FifoLatestReady",
        PresentMode::Mailbox => "Mailbox",
        PresentMode::Fifo => "Fifo",
        PresentMode::Immediate => "Immediate",
    }
}

/// 返回后台失焦降帧预设的本地化文案。
fn format_unfocused_idle_label(fps: Option<u32>, strings: &SettingsStrings) -> String {
    match fps {
        None => strings.frame_pacing_unfocused_keep_active.to_owned(),
        Some(v) => format!("{v} FPS"),
    }
}

/// 定位常规帧率上限在预设列表中的最近索引（支持非预设自定义值就近对齐）。
fn nearest_base_cap_index(cap: FrameRateCap) -> usize {
    if let Some(exact) = BASE_FRAME_RATE_CAP_PRESETS.iter().position(|&p| p == cap) {
        return exact;
    }
    match cap {
        FrameRateCap::MatchDisplay => 0,
        FrameRateCap::Unlimited => BASE_FRAME_RATE_CAP_PRESETS.len() - 1,
        FrameRateCap::Fixed(target) => BASE_FRAME_RATE_CAP_PRESETS
            .iter()
            .enumerate()
            .filter_map(|(idx, p)| match p {
                FrameRateCap::Fixed(v) => Some((idx, v.abs_diff(target))),
                _ => None,
            })
            .min_by_key(|&(_, dist)| dist)
            .map_or(0, |(idx, _)| idx),
    }
}

/// 定位主动交互频率上限在预设列表中的最近索引。
fn nearest_interactive_cap_index(cap: InteractiveFrameRateCap) -> usize {
    if let Some(exact) = INTERACTIVE_FRAME_RATE_CAP_PRESETS
        .iter()
        .position(|&p| p == cap)
    {
        return exact;
    }
    match cap {
        InteractiveFrameRateCap::MatchDisplay => 3,
        InteractiveFrameRateCap::Unlimited => 4,
        InteractiveFrameRateCap::FollowInputWithCap(target) => INTERACTIVE_FRAME_RATE_CAP_PRESETS
            .iter()
            .enumerate()
            .filter_map(|(idx, p)| match p {
                InteractiveFrameRateCap::FollowInputWithCap(v) => Some((idx, v.abs_diff(target))),
                _ => None,
            })
            .min_by_key(|&(_, dist)| dist)
            .map_or(1, |(idx, _)| idx),
    }
}

/// 定位后台失焦降帧策略在预设列表中的最近索引。
fn nearest_unfocused_idle_index(fps: Option<u32>) -> usize {
    if let Some(exact) = UNFOCUSED_IDLE_FPS_PRESETS.iter().position(|&p| p == fps) {
        return exact;
    }
    match fps {
        None => 0,
        Some(target) => UNFOCUSED_IDLE_FPS_PRESETS
            .iter()
            .enumerate()
            .filter_map(|(idx, p)| p.map(|v| (idx, v.abs_diff(target))))
            .min_by_key(|&(_, dist)| dist)
            .map_or(0, |(idx, _)| idx),
    }
}

/// 渲染「显示与字体（Display）」内置模块（Win11 下拉菜单，界面缩放严禁使用滑块）。
fn render_display_module(
    col: &mut ViewBuilder<'_>,
    root_key: u64,
    config: &SettingsViewConfig<'_>,
    state: &SettingsState,
    view_state: &SettingsViewState,
    strings: &SettingsStrings,
    hooks: &mut dyn SettingsRenderHooks,
) {
    let mod_key = mix_key(root_key, 0xd159_0000);
    let hl = |id: &str| view_state.highlighted_item_id.as_deref() == Some(id);
    let current_scale = state.display.clamped_ui_scale();
    let scale_pct = (current_scale * 100.0).round() as u32;

    col.settings_card_group(mix_key(mod_key, 0x10), |group| {
        group.card_highlighted(
            mix_key(mod_key, 0x101),
            SettingsIconSlot::fluent(FluentIcon::Desktop),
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
        group.card_highlighted(
            mix_key(mod_key, 0x102),
            SettingsIconSlot::fluent(FluentIcon::Info),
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
        group.card_highlighted(
            mix_key(mod_key, 0x103),
            SettingsIconSlot::fluent(FluentIcon::Code),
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
        group.card_highlighted(
            mix_key(mod_key, 0x104),
            SettingsIconSlot::fluent(FluentIcon::Search),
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

    // 帧率与呈现调度（ADR-0136）：使用标准 Win11 SettingsExpander 与显式单色图标槽位。
    let pacing = state.display.sanitized_frame_pacing();
    let telemetry = config.frame_pacing_telemetry;
    let display_hz = resolve_display_refresh_hz(
        telemetry
            .map(|t| t.display_refresh_hz)
            .or(Some(DEFAULT_DISPLAY_REFRESH_HZ)),
    );
    let display_hz_text = format_hz_readout(display_hz);
    let base_cap_label = format_base_frame_cap_label(pacing.base_cap, strings);
    let sync_label = present_sync_mode_label(pacing.present_sync_mode, strings);
    let frame_pacing_subtitle = format!("{display_hz_text} · {base_cap_label} · {sync_label}");
    let frame_pacing_expanded = view_state.is_section_expanded("display.frame_pacing")
        || view_state.highlighted_item_id.as_deref().is_some_and(|id| {
            id == "display.frame_pacing" || id.starts_with("display.frame_pacing.")
        });

    // 实时解析当前生效上限读数（优先消费实时遥测，缺失时由配置与探测刷新率推算）。
    let effective_cap_text = if let Some(t) = telemetry {
        if t.throttle_state == RenderThrottleState::Suspended {
            strings.frame_pacing_suspended.to_owned()
        } else if let Some(cap) = t.effective_cap_hz {
            format_hz_readout(cap)
        } else {
            strings.frame_pacing_cap_unlimited.to_owned()
        }
    } else {
        let raw_base = match pacing.base_cap {
            FrameRateCap::MatchDisplay => Some(display_hz),
            FrameRateCap::Fixed(fps) => Some(fps as f32),
            FrameRateCap::Unlimited => None,
        };
        let clamped = if pacing.present_sync_mode == PresentSyncMode::StrictVSync {
            Some(raw_base.map_or(display_hz, |v| v.min(display_hz)))
        } else {
            raw_base
        };
        clamped.map_or_else(
            || strings.frame_pacing_cap_unlimited.to_owned(),
            format_hz_readout,
        )
    };
    let boost_status = if telemetry.is_some_and(|t| t.interactive_boost_active) {
        strings.frame_pacing_boost_active
    } else {
        strings.frame_pacing_boost_standby
    };
    let mut telemetry_parts = vec![
        format!(
            "{}: {display_hz_text}",
            strings.frame_pacing_display_refresh_label
        ),
        format!(
            "{}: {effective_cap_text}",
            strings.frame_pacing_effective_cap_label
        ),
    ];
    if let Some(t) = telemetry {
        if let Some(actual_mode) = t.actual_present_mode {
            telemetry_parts.push(format!(
                "{}: {}",
                strings.frame_pacing_actual_present_label,
                actual_present_mode_name(actual_mode)
            ));
        }
        if t.measured_present_fps > 0.0 && t.measured_present_fps.is_finite() {
            telemetry_parts.push(format!(
                "{}: {:.1} FPS",
                strings.frame_pacing_measured_fps_label, t.measured_present_fps
            ));
        }
    }
    telemetry_parts.push(boost_status.to_owned());
    let telemetry_summary = telemetry_parts.join(" · ");

    col.unscoped(|ui| {
        ui.settings_expander_with_icon_slot(
            SETTINGS_EXPANDER_FRAME_PACING_KEY,
            SettingsIconSlot::fluent(FluentIcon::Pulse),
            strings.frame_pacing_label,
            frame_pacing_subtitle,
            frame_pacing_expanded,
            |card| {
                // 子行 1：显示器探测与实时遥测透明状态摘要。
                card.custom_row_highlighted(
                    mix_key(mod_key, 0x201),
                    hl("display.frame_pacing"),
                    |row| {
                        row.col_stretch(mix_key(mod_key, 0x2010), 4.0, |inner| {
                            inner.text_primary(
                                mix_key(mod_key, 0x2011),
                                strings.frame_pacing_telemetry_label,
                                typography::font_size::BODY,
                                typography::weight::REGULAR,
                            );
                            inner.text_muted_wrap(
                                mix_key(mod_key, 0x2012),
                                telemetry_summary,
                                TextStyle::sized(typography::font_size::CAPTION),
                            );
                        });
                    },
                );

                // 子行 2：常规与动画帧率上限（Base Cap）。
                card.row_highlighted(
                    mix_key(mod_key, 0x202),
                    strings.frame_pacing_base_cap_label,
                    strings.frame_pacing_base_cap_description,
                    hl("display.frame_pacing.base_cap"),
                    |right, _| {
                        let options: Vec<String> = BASE_FRAME_RATE_CAP_PRESETS
                            .iter()
                            .map(|&cap| format_base_frame_cap_label(cap, strings))
                            .collect();
                        let selected = nearest_base_cap_index(pacing.base_cap);
                        let mut desc = SelectDesc::new(Rect::ZERO, options);
                        desc.initial_selection = Some(selected);
                        right.unscoped(|u| {
                            u.select_action(SETTINGS_SELECT_BASE_FRAME_CAP_KEY, desc, move |idx| {
                                let mut next = pacing;
                                next.base_cap = BASE_FRAME_RATE_CAP_PRESETS
                                    .get(idx)
                                    .copied()
                                    .unwrap_or(FrameRateCap::MatchDisplay);
                                SettingsEvent::FramePacingChanged(next)
                            });
                        });
                    },
                );

                // 子行 3：主动交互低延迟开关（Low-Latency Interaction Boost）。
                card.row_highlighted(
                    mix_key(mod_key, 0x203),
                    strings.frame_pacing_low_latency_label,
                    strings.frame_pacing_low_latency_description,
                    hl("display.frame_pacing.low_latency_interaction"),
                    |right, _| {
                        let mut next = pacing;
                        next.low_latency_interaction = !pacing.low_latency_interaction;
                        right.unscoped(|u| {
                            u.bind_action(
                                SETTINGS_SWITCH_LOW_LATENCY_INTERACTION_KEY,
                                SettingsEvent::FramePacingChanged(next),
                            );
                            u.switch(
                                SETTINGS_SWITCH_LOW_LATENCY_INTERACTION_KEY,
                                SwitchDesc::labeled("", pacing.low_latency_interaction)
                                    .with_state_labels(strings.toggle_on, strings.toggle_off),
                            );
                        });
                    },
                );

                // 子行 4：主动交互频率上限（Interactive Cap；关闭低延迟开关时自动禁用）。
                card.row_highlighted(
                    mix_key(mod_key, 0x204),
                    strings.frame_pacing_interactive_cap_label,
                    strings.frame_pacing_interactive_cap_description,
                    hl("display.frame_pacing.low_latency_interaction"),
                    |right, _| {
                        let options: Vec<String> = INTERACTIVE_FRAME_RATE_CAP_PRESETS
                            .iter()
                            .map(|&cap| format_interactive_frame_cap_label(cap, strings))
                            .collect();
                        let selected = nearest_interactive_cap_index(pacing.interactive_cap);
                        let mut desc = SelectDesc::new(Rect::ZERO, options);
                        desc.initial_selection = Some(selected);
                        right.unscoped(|u| {
                            if pacing.low_latency_interaction {
                                u.select_action(
                                    SETTINGS_SELECT_INTERACTIVE_FRAME_CAP_KEY,
                                    desc,
                                    move |idx| {
                                        let mut next = pacing;
                                        next.interactive_cap = INTERACTIVE_FRAME_RATE_CAP_PRESETS
                                            .get(idx)
                                            .copied()
                                            .unwrap_or_default();
                                        SettingsEvent::FramePacingChanged(next)
                                    },
                                );
                            } else {
                                u.add(
                                    SETTINGS_SELECT_INTERACTIVE_FRAME_CAP_KEY,
                                    DisabledAwareWidget {
                                        inner: desc,
                                        disabled: true,
                                    },
                                );
                            }
                        });
                    },
                );

                // 子行 5：呈现同步模式（PresentSyncMode）。
                card.row_highlighted(
                    mix_key(mod_key, 0x205),
                    strings.frame_pacing_present_sync_label,
                    strings.frame_pacing_present_sync_description,
                    hl("display.frame_pacing.present_sync"),
                    |right, _| {
                        let options: Vec<String> = PRESENT_SYNC_MODE_PRESETS
                            .iter()
                            .map(|&mode| present_sync_mode_label(mode, strings).to_owned())
                            .collect();
                        let selected = PRESENT_SYNC_MODE_PRESETS
                            .iter()
                            .position(|&mode| mode == pacing.present_sync_mode)
                            .unwrap_or(0);
                        let mut desc = SelectDesc::new(Rect::ZERO, options);
                        desc.initial_selection = Some(selected);
                        right.unscoped(|u| {
                            u.select_action(
                                SETTINGS_SELECT_PRESENT_SYNC_MODE_KEY,
                                desc,
                                move |idx| {
                                    let mut next = pacing;
                                    next.present_sync_mode = PRESENT_SYNC_MODE_PRESETS
                                        .get(idx)
                                        .copied()
                                        .unwrap_or(PresentSyncMode::Auto);
                                    SettingsEvent::FramePacingChanged(next)
                                },
                            );
                        });
                    },
                );

                // 条件提示：StrictVSync 下透明告知有效帧率受当前显示器刷新率硬件钳制。
                if pacing.present_sync_mode == PresentSyncMode::StrictVSync {
                    let strict_notice = format!(
                        "{}{display_hz_text}{}",
                        strings.frame_pacing_strict_vsync_notice_prefix,
                        strings.frame_pacing_strict_vsync_notice_suffix
                    );
                    card.custom_row_highlighted(
                        mix_key(mod_key, 0x206),
                        hl("display.frame_pacing.present_sync"),
                        |row| {
                            row.unscoped(|u| {
                                u.add(
                                    mix_key(mod_key, 0x2061),
                                    AlertDesc::new(
                                        Rect::ZERO,
                                        Severity::Info,
                                        strict_notice.as_str(),
                                    ),
                                );
                            });
                        },
                    );
                }

                // 子行 6：后台失焦降帧策略（Unfocused Idle FPS）。
                card.row_highlighted(
                    mix_key(mod_key, 0x207),
                    strings.frame_pacing_unfocused_idle_label,
                    strings.frame_pacing_unfocused_idle_description,
                    hl("display.frame_pacing.unfocused_idle"),
                    |right, _| {
                        let options: Vec<String> = UNFOCUSED_IDLE_FPS_PRESETS
                            .iter()
                            .map(|&fps| format_unfocused_idle_label(fps, strings))
                            .collect();
                        let selected = nearest_unfocused_idle_index(pacing.unfocused_idle_fps);
                        let mut desc = SelectDesc::new(Rect::ZERO, options);
                        desc.initial_selection = Some(selected);
                        right.unscoped(|u| {
                            u.select_action(
                                SETTINGS_SELECT_UNFOCUSED_IDLE_FPS_KEY,
                                desc,
                                move |idx| {
                                    let mut next = pacing;
                                    next.unfocused_idle_fps =
                                        UNFOCUSED_IDLE_FPS_PRESETS.get(idx).copied().flatten();
                                    SettingsEvent::FramePacingChanged(next)
                                },
                            );
                        });
                    },
                );
            },
        );
    });

    hooks.render_slot(
        col,
        SettingsExtensionSlot::ModuleExtraOptions(BuiltinSettingsModule::Display),
    );
    hooks.render_slot(
        col,
        SettingsExtensionSlot::ModuleFooterSections(BuiltinSettingsModule::Display),
    );
}

/// 返回日期格式预设对应的本地化标签。
const fn date_format_label(pref: DateFormatPreference, strings: &SettingsStrings) -> &'static str {
    match pref {
        DateFormatPreference::System => strings.date_format_system,
        DateFormatPreference::Iso8601 => strings.date_format_iso8601,
        DateFormatPreference::YmdSlash => strings.date_format_ymd_slash,
        DateFormatPreference::YmdDot => strings.date_format_ymd_dot,
        DateFormatPreference::MdySlash => strings.date_format_mdy_slash,
        DateFormatPreference::DmySlash => strings.date_format_dmy_slash,
        DateFormatPreference::DmyDot => strings.date_format_dmy_dot,
        DateFormatPreference::DmyDash => strings.date_format_dmy_dash,
        DateFormatPreference::LocalizedShort => strings.date_format_localized_short,
        DateFormatPreference::LocalizedMedium => strings.date_format_localized_medium,
        DateFormatPreference::LocalizedLong => strings.date_format_localized_long,
    }
}

/// 构造日期时间实时预览卡的来源摘要副标题（展示当前生效策略与底层区域标签/短日期模式）。
fn format_date_time_preview_source(
    resolved: &ResolvedDateTimeFormat,
    strings: &SettingsStrings,
) -> String {
    match resolved.settings().region_policy {
        DateTimeRegionPolicy::FollowSystem => {
            let snap = resolved.system_snapshot();
            let tag = if snap.locale_tag.trim().is_empty() {
                resolved.effective_locale().tag()
            } else {
                snap.locale_tag.trim()
            };
            if let Some(pat) = snap
                .short_date_pattern
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                format!(
                    "{} ({tag} · {pat})",
                    strings.date_time_preview_source_system
                )
            } else {
                format!("{} ({tag})", strings.date_time_preview_source_system)
            }
        }
        DateTimeRegionPolicy::FollowAppLanguage => {
            format!(
                "{} ({})",
                strings.date_time_preview_source_app,
                resolved.effective_locale().tag()
            )
        }
    }
}

/// 下拉选项示例使用的规范化下午参考时间点（`2026-12-16 14:30:05`，月/日互异且区分 12/24 小时制与秒数）。
const DATE_TIME_OPTION_SAMPLE: DateTimeParts = DateTimeParts::new(
    CalendarDate {
        year: 2026,
        month: 12,
        day: 16,
    },
    WallTime {
        hour: 14,
        minute: 30,
        second: 5,
    },
);

/// 渲染「语言与区域（Language）」内置模块：顶节「显示语言」+「日期与时间格式」分节（实时预览 + 四维配置卡）。
#[expect(clippy::too_many_arguments)]
fn render_language_module(
    col: &mut ViewBuilder<'_>,
    root_key: u64,
    config: &SettingsViewConfig<'_>,
    state: &SettingsState,
    view_state: &SettingsViewState,
    registry: &SettingsRegistry,
    strings: &SettingsStrings,
    hooks: &mut dyn SettingsRenderHooks,
) {
    let mod_key = mix_key(root_key, 0x1a19_0000);
    let hl = |id: &str| view_state.highlighted_item_id.as_deref() == Some(id);

    // 顶节：显示语言卡组（L3 单色 Globe 图标，静态承载卡）。
    col.settings_card_group(mix_key(mod_key, 0x10), |group| {
        let locales = registry.locales();
        let options: Vec<String> = locales
            .iter()
            .map(|opt| {
                if opt
                    .tag
                    .eq_ignore_ascii_case(unbound_app::i18n::AUTO_LOCALE_TAG)
                {
                    strings.language_follow_system.to_owned()
                } else {
                    format!("{} ({})", opt.native_name, opt.tag)
                }
            })
            .collect();
        let selected = locales
            .iter()
            .position(|opt| opt.tag.eq_ignore_ascii_case(&state.language.locale_tag))
            .unwrap_or(0);
        let tags: Vec<String> = locales.iter().map(|opt| opt.tag.clone()).collect();
        group.card_highlighted(
            mix_key(mod_key, 0x101),
            SettingsIconSlot::fluent(FluentIcon::Globe),
            strings.display_language_label,
            "",
            hl("language.locale"),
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

    // 第二节：日期与时间格式（顶部 L4 无图标实时预览摘要卡 + 下方 4 张 L3 单色静态承载卡）。
    let app_locale = if state
        .language
        .locale_tag
        .eq_ignore_ascii_case(unbound_app::i18n::AUTO_LOCALE_TAG)
    {
        config.locale
    } else {
        Locale::resolve_tag_or_system(&state.language.locale_tag)
    };
    let system_snapshot = if let Some(snapshot) = config.system_date_time_format.clone() {
        snapshot
    } else if unbound_app::is_global_date_time_format_initialized() {
        unbound_app::global_date_time_format()
            .system_snapshot()
            .clone()
    } else {
        unbound_app::probe_system_date_time_format()
    };
    let dt_settings = state.language.date_time;
    let resolved =
        ResolvedDateTimeFormat::resolve(dt_settings, app_locale, system_snapshot.clone());
    let formatter = resolved.formatter();
    let preview_parts = config
        .preview_date_time
        .unwrap_or_else(unbound_app::current_local_date_time);
    let formatted_date = formatter.format_date(preview_parts.date);
    let formatted_time =
        formatter.format_time(preview_parts.time, SecondsOverride::FollowPreference);
    let formatted_full =
        formatter.format_date_time(preview_parts, SecondsOverride::FollowPreference);
    let source_summary = format_date_time_preview_source(&resolved, strings);

    col.settings_section(
        mix_key(mod_key, 0x20),
        strings.date_time_section_title,
        |sec| {
            // 顶部 L4 无图标实时预览摘要卡（严格遵守 win11-settings-design，无空白图标缩进）。
            sec.full_width_card(
                mix_key(mod_key, 0x200),
                SettingsIconSlot::ExplicitlyIconless,
                strings.date_time_preview_title,
                source_summary,
                |body, body_key| {
                    body.col_stretch(mix_key(body_key, 0x01), 4.0, |rows| {
                        rows.text_primary_wrap(
                            mix_key(body_key, 0x02),
                            format!("{}: {formatted_full}", strings.date_time_preview_full_label),
                            TextStyle::sized(typography::font_size::BODY),
                        );
                        rows.text_muted_wrap(
                            mix_key(body_key, 0x03),
                            format!(
                                "{}: {formatted_date}  ·  {}: {formatted_time}",
                                strings.date_time_preview_date_label,
                                strings.date_time_preview_time_label,
                            ),
                            TextStyle::sized(typography::font_size::CAPTION),
                        );
                    });
                },
            );

            // 1. 区域格式策略（跟随系统 / 跟随应用语言）。
            let region_options = vec![
                strings.date_time_region_follow_system.to_owned(),
                strings.date_time_region_follow_app.to_owned(),
            ];
            let region_selected = dt_settings.region_policy.index();
            sec.card_highlighted(
                mix_key(mod_key, 0x201),
                SettingsIconSlot::fluent(FluentIcon::Globe),
                strings.date_time_region_policy_label,
                strings.date_time_region_policy_description,
                hl("language.date_time.region_policy"),
                |right, _| {
                    let mut desc = SelectDesc::new(Rect::ZERO, region_options);
                    desc.initial_selection = Some(region_selected);
                    right.unscoped(|ui| {
                        ui.select_action(SETTINGS_SELECT_DATE_TIME_REGION_KEY, desc, move |idx| {
                            let mut next = dt_settings;
                            next.region_policy = DateTimeRegionPolicy::from_index(idx);
                            SettingsEvent::DateTimeFormatChanged(next)
                        });
                    });
                },
            );

            // 2. 日期格式（11 个预设，每个下拉项附当前生效区域下的直观示例）。
            let date_options: Vec<String> = DateFormatPreference::ALL
                .into_iter()
                .map(|pref| {
                    let candidate = DateTimeFormatSettings {
                        date_format: pref,
                        ..dt_settings
                    };
                    let sample = ResolvedDateTimeFormat::resolve(
                        candidate,
                        app_locale,
                        system_snapshot.clone(),
                    )
                    .formatter()
                    .format_date(DATE_TIME_OPTION_SAMPLE.date);
                    format!("{} ({sample})", date_format_label(pref, strings))
                })
                .collect();
            let date_selected = dt_settings.date_format.index();
            sec.card_highlighted(
                mix_key(mod_key, 0x202),
                SettingsIconSlot::fluent(FluentIcon::Calendar),
                strings.date_time_date_format_label,
                strings.date_time_date_format_description,
                hl("language.date_time.date_format"),
                |right, _| {
                    let mut desc = SelectDesc::new(Rect::ZERO, date_options);
                    desc.initial_selection = Some(date_selected);
                    right.unscoped(|ui| {
                        ui.select_action(SETTINGS_SELECT_DATE_FORMAT_KEY, desc, move |idx| {
                            let mut next = dt_settings;
                            next.date_format = DateFormatPreference::from_index(idx);
                            SettingsEvent::DateTimeFormatChanged(next)
                        });
                    });
                },
            );

            // 3. 时间制式（跟随系统 / 24 小时制 / 12 小时制，附直观示例）。
            let clock_options: Vec<String> = TimeClockPreference::ALL
                .into_iter()
                .map(|pref| {
                    let label = match pref {
                        TimeClockPreference::System => strings.clock_format_system,
                        TimeClockPreference::Hour24 => strings.clock_format_24h,
                        TimeClockPreference::Hour12 => strings.clock_format_12h,
                    };
                    let candidate = DateTimeFormatSettings {
                        clock_format: pref,
                        ..dt_settings
                    };
                    let sample = ResolvedDateTimeFormat::resolve(
                        candidate,
                        app_locale,
                        system_snapshot.clone(),
                    )
                    .formatter()
                    .format_time(DATE_TIME_OPTION_SAMPLE.time, SecondsOverride::ForceHide);
                    format!("{label} ({sample})")
                })
                .collect();
            let clock_selected = dt_settings.clock_format.index();
            sec.card_highlighted(
                mix_key(mod_key, 0x203),
                SettingsIconSlot::fluent(FluentIcon::Clock),
                strings.date_time_clock_format_label,
                strings.date_time_clock_format_description,
                hl("language.date_time.clock_format"),
                |right, _| {
                    let mut desc = SelectDesc::new(Rect::ZERO, clock_options);
                    desc.initial_selection = Some(clock_selected);
                    right.unscoped(|ui| {
                        ui.select_action(SETTINGS_SELECT_CLOCK_FORMAT_KEY, desc, move |idx| {
                            let mut next = dt_settings;
                            next.clock_format = TimeClockPreference::from_index(idx);
                            SettingsEvent::DateTimeFormatChanged(next)
                        });
                    });
                },
            );

            // 4. 秒数显示（跟随系统 / 显示秒数 / 隐藏秒数，附直观示例）。
            let seconds_options: Vec<String> = TimeSecondsPreference::ALL
                .into_iter()
                .map(|pref| {
                    let label = match pref {
                        TimeSecondsPreference::System => strings.seconds_display_system,
                        TimeSecondsPreference::Show => strings.seconds_display_show,
                        TimeSecondsPreference::Hide => strings.seconds_display_hide,
                    };
                    let candidate = DateTimeFormatSettings {
                        seconds_display: pref,
                        ..dt_settings
                    };
                    let sample = ResolvedDateTimeFormat::resolve(
                        candidate,
                        app_locale,
                        system_snapshot.clone(),
                    )
                    .formatter()
                    .format_time(
                        DATE_TIME_OPTION_SAMPLE.time,
                        SecondsOverride::FollowPreference,
                    );
                    format!("{label} ({sample})")
                })
                .collect();
            let seconds_selected = dt_settings.seconds_display.index();
            sec.card_highlighted(
                mix_key(mod_key, 0x204),
                SettingsIconSlot::fluent(FluentIcon::History),
                strings.date_time_seconds_display_label,
                strings.date_time_seconds_display_description,
                hl("language.date_time.seconds_display"),
                |right, _| {
                    let mut desc = SelectDesc::new(Rect::ZERO, seconds_options);
                    desc.initial_selection = Some(seconds_selected);
                    right.unscoped(|ui| {
                        ui.select_action(SETTINGS_SELECT_SECONDS_DISPLAY_KEY, desc, move |idx| {
                            let mut next = dt_settings;
                            next.seconds_display = TimeSecondsPreference::from_index(idx);
                            SettingsEvent::DateTimeFormatChanged(next)
                        });
                    });
                },
            );
        },
    );

    hooks.render_slot(
        col,
        SettingsExtensionSlot::ModuleExtraOptions(BuiltinSettingsModule::Language),
    );
    hooks.render_slot(
        col,
        SettingsExtensionSlot::ModuleFooterSections(BuiltinSettingsModule::Language),
    );
}

/// 格式化字节数为人类可读字符串（如 `12.4 MB`、`840 KB`）。
fn format_bytes_human(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = KB * 1024.0;
    const GB: f64 = MB * 1024.0;
    let b = bytes as f64;
    if b >= GB {
        format!("{:.2} GB", b / GB)
    } else if b >= MB {
        format!("{:.1} MB", b / MB)
    } else if b >= KB {
        format!("{:.0} KB", b / KB)
    } else {
        format!("{bytes} B")
    }
}

/// 根据已下载字节、总字节与当前速率计算紧凑 ETA 字符串（纯 ASCII 单位，未知时返回 `"--"`）。
fn format_eta_human(downloaded_bytes: u64, total_bytes: Option<u64>, bytes_per_sec: u64) -> String {
    let Some(total) = total_bytes else {
        return "--".to_owned();
    };
    if bytes_per_sec == 0 || total <= downloaded_bytes {
        return "--".to_owned();
    }
    let remaining_bytes = total - downloaded_bytes;
    let secs = remaining_bytes.div_ceil(bytes_per_sec);
    if secs >= 3600 {
        let hours = secs / 3600;
        let mins = (secs % 3600) / 60;
        format!("{hours}h {mins:02}m")
    } else if secs >= 60 {
        let mins = secs / 60;
        let rem = secs % 60;
        format!("{mins}m {rem:02}s")
    } else {
        format!("{secs}s")
    }
}

/// 按槽位索引提取手动下载非空链接（`0 = mirror_url`, `1 = direct_url`, `2 = release_page_url`）。
fn resolve_download_link_slot(links: &UpdateDownloadLinks, slot: u32) -> Option<String> {
    let raw = match slot {
        0 => links.mirror_url.as_deref(),
        1 => links.direct_url.as_deref(),
        2 => links.release_page_url.as_deref(),
        _ => None,
    }?;
    let trimmed = raw.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_owned())
}

/// 解析本地离线安装包路径与可选 SHA-256 输入（优先读取视图草稿缓冲，回退状态持久化字段）。
fn resolve_local_package_inputs(
    state: &SettingsState,
    view_state: &SettingsViewState,
) -> (String, Option<String>) {
    let raw_path = if !view_state.local_package_path_input.trim().is_empty() {
        view_state.local_package_path_input.trim()
    } else {
        state.updates.local_package_path.trim()
    };
    let raw_sha = if !view_state.local_package_sha256_input.trim().is_empty() {
        view_state.local_package_sha256_input.trim()
    } else {
        state.updates.local_package_sha256.trim()
    };
    let sha = (!raw_sha.is_empty()).then(|| raw_sha.to_owned());
    (raw_path.to_owned(), sha)
}

/// 渲染「网络（Network）」内置模块（共享档案 / 独立覆盖、代理配置、零硬编码 URL 镜像重写规则与测速）。
fn render_network_module(
    col: &mut ViewBuilder<'_>,
    root_key: u64,
    state: &SettingsState,
    view_state: &SettingsViewState,
    strings: &SettingsStrings,
    hooks: &mut dyn SettingsRenderHooks,
) {
    let mod_key = mix_key(root_key, 0x0e70_0100);
    let hl = |id: &str| view_state.highlighted_item_id.as_deref() == Some(id);
    let net = &state.network;

    // 未保存修改提示条（草稿态：提供「保存并生效 / 放弃修改」按钮）。
    if net.is_dirty {
        let mut dirty_desc = RawNodeDesc::container()
            .row()
            .width(Dim::percent(100.0))
            .padding(Edges::ltrb(16.0, 12.0, 16.0, 12.0))
            .gap(12.0)
            .align(Align::Center)
            .radius(CornerRole::Card.base_radius())
            .fill_token(u32::from(Token::CARD_BG.raw()))
            .border(u32::from(Token::PRIMARY.raw()), 1.0);
        dirty_desc.flex_shrink = 0.0;
        col.container(mix_key(mod_key, 0x01), dirty_desc, |bar| {
            bar.shell_icon(
                mix_key(mod_key, 0x02),
                ShellIconDesc::new(FluentIcon::Info).size(18.0),
            );
            bar.col_grow(mix_key(mod_key, 0x03), 2.0, |msg| {
                msg.text_primary(
                    mix_key(mod_key, 0x04),
                    strings.network_unsaved_banner,
                    typography::font_size::BODY,
                    typography::weight::SEMIBOLD,
                );
            });
            bar.unscoped(|ui| {
                let save_key = encode_action_key(KIND_NETWORK_SAVE, 0);
                ui.button_action(
                    save_key,
                    ButtonDesc::label(strings.network_btn_save)
                        .variant(ButtonVariant::Primary)
                        .size(ButtonSize::Sm),
                    SettingsEvent::NetworkSaveRequested,
                );
                let discard_key = encode_action_key(KIND_NETWORK_DISCARD, 0);
                ui.button_action(
                    discard_key,
                    ButtonDesc::label(strings.network_btn_discard)
                        .variant(ButtonVariant::Secondary)
                        .size(ButtonSize::Sm),
                    SettingsEvent::NetworkDiscardDraftRequested,
                );
            });
        });
    }
    if let Some(err_detail) = view_state.network_save_error.as_deref() {
        col.alert(
            mix_key(mod_key, 0x05),
            AlertDesc::new(
                Rect::ZERO,
                Severity::Error,
                format!("{} — {err_detail}", strings.network_mirror_save_blocked),
            )
            .copyable(false),
        );
    }

    // 同节核心网络配置卡片统一收敛入 settings_card_stack，保持 Win11 规范 3px 外框间距。
    col.settings_card_stack(mix_key(mod_key, 0x057a_c401), |col| {
        // 1. 顶部配置来源卡片（共享档案 / 本应用独立覆盖 + 导入导出）。
        col.settings_card(mix_key(mod_key, 0x10), |card| {
            card.row_with_icon_highlighted(
                mix_key(mod_key, 0x11),
                FluentIcon::Cloud,
                strings.network_profile_label,
                "",
                hl("network.profile_mode"),
                |right, _| {
                    let options = vec![
                        strings.network_profile_shared.to_owned(),
                        strings.network_profile_override.to_owned(),
                    ];
                    let selected = match net.profile_mode {
                        NetworkProfileMode::Shared => 0,
                        NetworkProfileMode::AppOverride => 1,
                    };
                    let mut desc = SelectDesc::new(Rect::ZERO, options);
                    desc.initial_selection = Some(selected);
                    right.unscoped(|ui| {
                        ui.select_action(SETTINGS_SELECT_NETWORK_PROFILE_KEY, desc, |idx| {
                            let mode = match idx {
                                1 => NetworkProfileMode::AppOverride,
                                _ => NetworkProfileMode::Shared,
                            };
                            SettingsEvent::NetworkProfileModeChanged(mode)
                        });
                    });
                },
            );

            card.custom_row(mix_key(mod_key, 0x12), |row| {
                row.row_start(mix_key(mod_key, 0x13), 8.0, |btns| {
                    btns.unscoped(|ui| {
                        ui.button_action(
                            encode_action_key(KIND_NETWORK_IMPORT, 0),
                            ButtonDesc::label(strings.network_btn_import)
                                .variant(ButtonVariant::Secondary)
                                .size(ButtonSize::Sm)
                                .shell_icon(FluentIcon::Download),
                            SettingsEvent::NetworkImportProfileRequested,
                        );
                        ui.button_action(
                            encode_action_key(KIND_NETWORK_EXPORT, 0),
                            ButtonDesc::label(strings.network_btn_export)
                                .variant(ButtonVariant::Secondary)
                                .size(ButtonSize::Sm)
                                .shell_icon(FluentIcon::Upload),
                            SettingsEvent::NetworkExportProfileRequested,
                        );
                    });
                });
            });
        });

        // 2. 代理配置卡片（自动/手动/直连、绕过列表、超时与连通性自检）。
        col.settings_card(mix_key(mod_key, 0x20), |card| {
            card.row_with_icon_highlighted(
                mix_key(mod_key, 0x21),
                FluentIcon::Shield,
                strings.network_proxy_mode_label,
                "",
                hl("network.proxy"),
                |right, _| {
                    let options = vec![
                        strings.network_proxy_auto.to_owned(),
                        strings.network_proxy_manual.to_owned(),
                        strings.network_proxy_direct.to_owned(),
                    ];
                    let selected = match net.proxy.mode {
                        ProxyMode::Auto => 0,
                        ProxyMode::Manual => 1,
                        ProxyMode::Direct => 2,
                    };
                    let mut desc = SelectDesc::new(Rect::ZERO, options);
                    desc.initial_selection = Some(selected);
                    let base_net = net.clone();
                    right.unscoped(|ui| {
                        ui.select_action(SETTINGS_SELECT_PROXY_MODE_KEY, desc, move |idx| {
                            let mut draft = base_net.clone();
                            draft.proxy.mode = match idx {
                                1 => ProxyMode::Manual,
                                2 => ProxyMode::Direct,
                                _ => ProxyMode::Auto,
                            };
                            draft.is_dirty = true;
                            SettingsEvent::NetworkSettingsDraftChanged(draft)
                        });
                    });
                },
            );

            match net.proxy.mode {
                ProxyMode::Auto => {
                    let detected = net
                        .proxy
                        .detected_system_proxy
                        .as_deref()
                        .unwrap_or(strings.network_proxy_none_detected);
                    card.row(
                        mix_key(mod_key, 0x22),
                        strings.network_proxy_detected_label,
                        detected,
                        |right, _| {
                            right.unscoped(|ui| {
                                ui.button_action(
                                    encode_action_key(KIND_NETWORK_DETECT_PROXY, 0),
                                    ButtonDesc::label(strings.network_proxy_redetect)
                                        .variant(ButtonVariant::Secondary)
                                        .size(ButtonSize::Sm)
                                        .shell_icon(FluentIcon::Refresh),
                                    SettingsEvent::NetworkDetectSystemProxyRequested,
                                );
                            });
                        },
                    );
                }
                ProxyMode::Manual => {
                    card.row(
                        mix_key(mod_key, 0x23),
                        strings.network_proxy_protocol_label,
                        "",
                        |right, _| {
                            let options =
                                vec!["HTTP".to_owned(), "HTTPS".to_owned(), "SOCKS5".to_owned()];
                            let selected = match net.proxy.protocol {
                                ProxyProtocol::Http => 0,
                                ProxyProtocol::Https => 1,
                                ProxyProtocol::Socks5 => 2,
                            };
                            let mut desc = SelectDesc::new(Rect::ZERO, options);
                            desc.initial_selection = Some(selected);
                            let base_net = net.clone();
                            right.unscoped(|ui| {
                                ui.select_action(
                                    SETTINGS_SELECT_PROXY_PROTOCOL_KEY,
                                    desc,
                                    move |idx| {
                                        let mut draft = base_net.clone();
                                        draft.proxy.protocol = match idx {
                                            1 => ProxyProtocol::Https,
                                            2 => ProxyProtocol::Socks5,
                                            _ => ProxyProtocol::Http,
                                        };
                                        draft.is_dirty = true;
                                        SettingsEvent::NetworkSettingsDraftChanged(draft)
                                    },
                                );
                            });
                        },
                    );

                    card.custom_row(mix_key(mod_key, 0x24), |row| {
                        row.row_start(mix_key(mod_key, 0x25), 8.0, |inputs| {
                            inputs.unscoped(|ui| {
                                ui.text_input(
                                    SETTINGS_PROXY_HOST_INPUT_KEY,
                                    TextInputDesc::new(Rect::ZERO)
                                        .placeholder(strings.network_proxy_host_label),
                                );
                                ui.text_input(
                                    SETTINGS_PROXY_PORT_INPUT_KEY,
                                    TextInputDesc::new(Rect::ZERO)
                                        .placeholder(strings.network_proxy_port_label),
                                );
                                ui.button_action(
                                    encode_action_key(KIND_NETWORK_APPLY_PROXY_TEXT, 0),
                                    ButtonDesc::label(strings.action_apply)
                                        .variant(ButtonVariant::Secondary)
                                        .size(ButtonSize::Sm),
                                    SettingsEvent::NetworkSettingsDraftChanged(net.clone()),
                                );
                            });
                        });
                    });

                    card.row(
                        mix_key(mod_key, 0x26),
                        strings.network_proxy_bypass_label,
                        net.proxy.bypass_list.join(", "),
                        |right, _| {
                            right.unscoped(|ui| {
                                ui.text_input(
                                    SETTINGS_PROXY_BYPASS_INPUT_KEY,
                                    TextInputDesc::new(Rect::ZERO)
                                        .placeholder("localhost, 127.0.0.1, [::1]"),
                                );
                            });
                        },
                    );
                }
                ProxyMode::Direct => {}
            }

            // 超时档位选择（5..=300 秒）。
            card.row(
                mix_key(mod_key, 0x27),
                strings.network_proxy_timeout_label,
                "",
                |right, _| {
                    let options: Vec<String> = NETWORK_TIMEOUT_PRESETS
                        .iter()
                        .map(|secs| format!("{secs}s"))
                        .collect();
                    let current = net.proxy.clamped_timeout_secs();
                    let selected = NETWORK_TIMEOUT_PRESETS
                        .iter()
                        .enumerate()
                        .min_by_key(|(_, p)| p.abs_diff(current))
                        .map_or(1, |(i, _)| i);
                    let mut desc = SelectDesc::new(Rect::ZERO, options);
                    desc.initial_selection = Some(selected);
                    let base_net = net.clone();
                    right.unscoped(|ui| {
                        ui.select_action(SETTINGS_SELECT_NETWORK_TIMEOUT_KEY, desc, move |idx| {
                            let secs = NETWORK_TIMEOUT_PRESETS
                                .get(idx)
                                .copied()
                                .unwrap_or(super::state::DEFAULT_NETWORK_TIMEOUT_SECS);
                            let mut draft = base_net.clone();
                            draft.proxy.timeout_secs = secs;
                            draft.is_dirty = true;
                            SettingsEvent::NetworkSettingsDraftChanged(draft)
                        });
                    });
                },
            );

            // 连通性自检入口与脱敏状态回显。
            card.row(
                mix_key(mod_key, 0x28),
                strings.network_btn_test_connectivity,
                net.connectivity_status.as_deref().unwrap_or(""),
                |right, _| {
                    right.unscoped(|ui| {
                        ui.button_action(
                            encode_action_key(KIND_NETWORK_TEST_CONN, 0),
                            ButtonDesc::label(strings.network_btn_test_connectivity)
                                .variant(ButtonVariant::Secondary)
                                .size(ButtonSize::Sm)
                                .shell_icon(FluentIcon::Radar),
                            SettingsEvent::NetworkTestConnectivityRequested,
                        );
                    });
                },
            );
        });

        // 3. URL 镜像重写规则列表（Win11 标准复合 SettingsExpander + 正交可重排容器）。
        col.settings_card_group(mix_key(mod_key, 0x30), |group| {
            group.card_surface(mix_key(mod_key, 0x300), |card| {
                card.row_with_icon_highlighted(
                    mix_key(mod_key, 0x31),
                    FluentIcon::Link,
                    strings.network_mirrors_section,
                    "",
                    hl("network.mirrors"),
                    |right, _| {
                        right.row_start(mix_key(mod_key, 0x32), 6.0, |btns| {
                            btns.unscoped(|ui| {
                                let presets = MirrorRuleView::multi_source_presets();
                                let preset_labels: Vec<String> =
                                    presets.iter().map(|p| p.label.to_owned()).collect();
                                let preset_desc = SelectDesc::new(Rect::ZERO, preset_labels);
                                let base_net_preset = net.clone();
                                ui.select_action(
                                    SETTINGS_SELECT_MIRROR_PRESET_KEY,
                                    preset_desc,
                                    move |idx| {
                                        let mut draft = base_net_preset.clone();
                                        if let Some(preset) = presets.get(idx) {
                                            draft.add_mirror_rule_from_preset(preset);
                                            draft.is_dirty = true;
                                        }
                                        SettingsEvent::NetworkSettingsDraftChanged(draft)
                                    },
                                );

                                let mut next_draft = net.clone();
                                next_draft.add_common_source_skeleton(
                                    format!("Mirror Rule #{}", next_draft.mirror_rules.len() + 1),
                                    vec![
                                        "github.com".to_owned(),
                                        "objects.githubusercontent.com".to_owned(),
                                    ],
                                );
                                next_draft.is_dirty = true;
                                ui.button_action(
                                    encode_action_key(KIND_NETWORK_ADD_SKELETON, 0),
                                    ButtonDesc::label(strings.network_mirrors_add_skeleton)
                                        .variant(ButtonVariant::Secondary)
                                        .size(ButtonSize::Sm)
                                        .shell_icon(FluentIcon::Plus),
                                    SettingsEvent::NetworkSettingsDraftChanged(next_draft),
                                );
                                ui.button_action(
                                    encode_action_key(KIND_NETWORK_PROBE_ALL, 0),
                                    ButtonDesc::label(strings.network_mirrors_probe_all)
                                        .variant(ButtonVariant::Secondary)
                                        .size(ButtonSize::Sm)
                                        .with_loading(net.probing_all),
                                    SettingsEvent::NetworkProbeMirrorsRequested,
                                );
                                ui.button_action(
                                    encode_action_key(KIND_NETWORK_SORT_LATENCY, 0),
                                    ButtonDesc::label(strings.network_mirrors_sort_latency)
                                        .variant(ButtonVariant::Subtle)
                                        .size(ButtonSize::Sm)
                                        .shell_icon(FluentIcon::Sort),
                                    SettingsEvent::MirrorRulesSortedByLatency,
                                );
                                ui.button_action(
                                    encode_action_key(KIND_NETWORK_RESTORE_BUILTIN_MIRRORS, 0),
                                    ButtonDesc::label(strings.network_mirrors_restore_builtin)
                                        .variant(ButtonVariant::Secondary)
                                        .size(ButtonSize::Sm)
                                        .shell_icon(FluentIcon::Restore),
                                    SettingsEvent::NetworkRestoreBuiltinMirrorsRequested,
                                );
                            });
                        });
                    },
                );

                card.row(
                    mix_key(mod_key, 0x310),
                    strings.network_mirror_routing_label,
                    strings.network_mirror_routing_desc,
                    |right, _| {
                        let options = vec![
                            strings.network_mirror_routing_auto.to_owned(),
                            strings.network_mirror_routing_direct.to_owned(),
                            strings.network_mirror_routing_mirror_first.to_owned(),
                        ];
                        let selected = match net.mirror_routing_mode {
                            MirrorRoutingMode::Auto => 0,
                            MirrorRoutingMode::DirectOnly => 1,
                            MirrorRoutingMode::MirrorFirst => 2,
                        };
                        let mut desc = SelectDesc::new(Rect::ZERO, options);
                        desc.initial_selection = Some(selected);
                        let base_net = net.clone();
                        right.unscoped(|ui| {
                            ui.select_action(
                                SETTINGS_SELECT_MIRROR_ROUTING_KEY,
                                desc,
                                move |idx| {
                                    let mut draft = base_net.clone();
                                    draft.mirror_routing_mode = match idx {
                                        1 => MirrorRoutingMode::DirectOnly,
                                        2 => MirrorRoutingMode::MirrorFirst,
                                        _ => MirrorRoutingMode::Auto,
                                    };
                                    draft.is_dirty = true;
                                    SettingsEvent::NetworkSettingsDraftChanged(draft)
                                },
                            );
                        });
                    },
                );

                if let Some((deleted_idx, deleted)) = view_state.last_deleted_mirror_rule.as_ref() {
                    let mut restored_draft = net.clone();
                    let insert_at = (*deleted_idx).min(restored_draft.mirror_rules.len());
                    restored_draft
                        .mirror_rules
                        .insert(insert_at, deleted.clone());
                    restored_draft.renumber_mirror_priorities();
                    restored_draft.is_dirty = true;
                    card.row(
                        mix_key(mod_key, 0x312),
                        strings.network_mirror_undo_banner,
                        deleted.name.as_str(),
                        |right, _| {
                            right.unscoped(|ui| {
                                ui.button_action(
                                    SETTINGS_MIRROR_UNDO_REMOVE_KEY,
                                    ButtonDesc::label(strings.network_mirror_undo_btn)
                                        .variant(ButtonVariant::Secondary)
                                        .size(ButtonSize::Sm)
                                        .shell_icon(FluentIcon::Restore),
                                    SettingsEvent::NetworkSettingsDraftChanged(restored_draft),
                                );
                            });
                        },
                    );
                }

                if net.mirror_rules.is_empty() {
                    card.custom_row(mix_key(mod_key, 0x33), |row| {
                        row.text_muted(
                            mix_key(mod_key, 0x34),
                            strings.network_mirrors_empty,
                            typography::font_size::CAPTION,
                        );
                    });
                }
            });

            fn mirror_draft_event(
                net: &crate::state::NetworkSettingsState,
                mutate: impl FnOnce(&mut Vec<crate::state::MirrorRuleView>) -> bool,
            ) -> SettingsEvent {
                let mut next = net.clone();
                if mutate(&mut next.mirror_rules) {
                    next.renumber_mirror_priorities();
                    next.is_dirty = true;
                }
                SettingsEvent::NetworkSettingsDraftChanged(next)
            }
            fn mirror_rule_draft_event(
                net: &crate::state::NetworkSettingsState,
                idx: usize,
                mutate: impl FnOnce(&mut crate::state::MirrorRuleView),
            ) -> SettingsEvent {
                mirror_draft_event(net, |rules| {
                    if let Some(r) = rules.get_mut(idx) {
                        mutate(r);
                        true
                    } else {
                        false
                    }
                })
            }

            group.reorderable(
                SETTINGS_MIRROR_RULES_LIST_KEY,
                &view_state.mirror_reorder,
                net.mirror_rules.len(),
                |list| {
                    for (idx, rule) in net.mirror_rules.iter().enumerate() {
                        let stable_id = mirror_rule_key_hash(&rule.id);
                        let row_key = mix_key(mod_key, 0x400 + (stable_id & 0xFFFF_FFFF));
                        let expander_key = settings_mirror_rule_expander_key_for_id(&rule.id);
                        let section_key = mirror_rule_section_key(&rule.id, idx);
                        let expanded = view_state.is_section_expanded(&section_key);

                        let target_summary = if rule.target.trim().is_empty() {
                            strings.network_mirror_target_empty
                        } else {
                            rule.target.trim()
                        };
                        let probe_status_segment = match &rule.probe_status {
                            MirrorProbeStatus::Reachable { latency_ms } => {
                                Some(format!("{latency_ms} ms"))
                            }
                            MirrorProbeStatus::Failed { .. } => {
                                Some(strings.network_mirror_status_unreachable.to_owned())
                            }
                            MirrorProbeStatus::Probing => {
                                Some(strings.network_mirror_status_probing.to_owned())
                            }
                            MirrorProbeStatus::Idle => None,
                        };
                        let header_subtitle = match probe_status_segment {
                            Some(status) => {
                                format!("#{} | {target_summary} | {status}", rule.priority)
                            }
                            None => format!("#{} | {target_summary}", rule.priority),
                        };

                        let hosts_summary = if rule.source_hosts.is_empty() {
                            strings.network_mirror_hosts_any.to_owned()
                        } else {
                            rule.source_hosts.join(", ")
                        };
                        let overview_subtitle = match &rule.probe_status {
                            MirrorProbeStatus::Reachable { latency_ms } => {
                                format!("{hosts_summary} · {latency_ms} ms")
                            }
                            MirrorProbeStatus::Failed { reason } => {
                                format!(
                                    "{hosts_summary} · {}: {reason}",
                                    strings.network_mirror_probe_detail_failed
                                )
                            }
                            MirrorProbeStatus::Probing => {
                                format!(
                                    "{hosts_summary} · {}",
                                    strings.network_mirror_status_probing
                                )
                            }
                            MirrorProbeStatus::Idle => hosts_summary,
                        };

                        list.expander_with_header_control(
                            stable_id,
                            expander_key,
                            SettingsIconSlot::fluent(FluentIcon::Link),
                            rule.name.as_str(),
                            header_subtitle,
                            expanded,
                            |header_right| {
                                // 头卡右侧内联区：延迟/测速文案已合并进副标题管道文本，此处仅保留 6px 语义状态点 + 测速按钮 + 启用开关。
                                header_right.row_start(mix_key(row_key, 0x1), 8.0, |ctrls| {
                                    let status_dot_token = match &rule.probe_status {
                                        MirrorProbeStatus::Reachable { latency_ms } => {
                                            if *latency_ms < 300 {
                                                Some(Token::SUCCESS)
                                            } else if *latency_ms < 1000 {
                                                Some(Token::WARNING)
                                            } else {
                                                Some(Token::ERROR)
                                            }
                                        }
                                        MirrorProbeStatus::Failed { .. } => Some(Token::ERROR),
                                        MirrorProbeStatus::Probing => Some(Token::ACCENT),
                                        MirrorProbeStatus::Idle => None,
                                    };
                                    if let Some(dot_token) = status_dot_token {
                                        let mut dot_desc = RawNodeDesc::container()
                                            .width(Dim::px(6.0))
                                            .height(Dim::px(6.0))
                                            .radius(4.0)
                                            .fill_token(u32::from(dot_token.raw()));
                                        dot_desc.flex_shrink = 0.0;
                                        ctrls.container(mix_key(row_key, 0x2), dot_desc, |_| {});
                                    }

                                    ctrls.unscoped(|ctrl_ui| {
                                        ctrl_ui.button_action(
                                            encode_action_key(KIND_MIRROR_PROBE_ONE, idx as u32),
                                            ButtonDesc::label(strings.network_mirror_probe_one)
                                                .variant(ButtonVariant::Subtle)
                                                .size(ButtonSize::Sm),
                                            SettingsEvent::NetworkProbeSingleMirrorRequested(
                                                rule.id.clone(),
                                            ),
                                        );

                                        let en_key = encode_action_key(
                                            KIND_MIRROR_TOGGLE_ENABLED,
                                            idx as u32,
                                        );
                                        ctrl_ui.bind_action(
                                            en_key,
                                            mirror_rule_draft_event(net, idx, |r| {
                                                r.enabled = !r.enabled;
                                            }),
                                        );
                                        ctrl_ui.switch(en_key, SwitchDesc::on(rule.enabled));
                                    });
                                });
                            },
                            |body| {
                                // 子行 1：规则概览（内置/自定义纯次级文本 + 完整匹配域名 + 详细测速/失败原因）。
                                body.row(
                                    mix_key(row_key, 0x10),
                                    strings.network_mirror_overview_label,
                                    overview_subtitle,
                                    |right, _| {
                                        let origin_label = if rule.builtin {
                                            strings.network_mirror_builtin_badge
                                        } else {
                                            strings.network_mirror_custom_badge
                                        };
                                        right.text_muted(
                                            mix_key(row_key, 0x1B),
                                            origin_label,
                                            typography::font_size::BODY,
                                        );
                                    },
                                );

                                // 子行 2：规则名称输入框（50px 单字段标准行）。
                                let name_input_key = settings_mirror_rule_name_input_key(&rule.id);
                                body.row(
                                    mix_key(row_key, 0x11),
                                    strings.network_mirror_name_label,
                                    "",
                                    |right, _| {
                                        right.unscoped(|u| {
                                            u.text_input(
                                                name_input_key,
                                                TextInputDesc::new(Rect::ZERO).placeholder(
                                                    strings.network_mirror_name_placeholder,
                                                ),
                                            );
                                        });
                                    },
                                );

                                // 子行 3：匹配域名 / URL 前缀输入框（50px 单字段标准行）。
                                let hosts_input_key =
                                    settings_mirror_rule_hosts_input_key(&rule.id);
                                body.row(
                                    mix_key(row_key, 0x12),
                                    strings.network_mirror_hosts_label,
                                    strings.network_mirror_hosts_desc,
                                    |right, _| {
                                        right.unscoped(|u| {
                                            u.text_input(
                                                hosts_input_key,
                                                TextInputDesc::new(Rect::ZERO).placeholder(
                                                    strings.network_mirror_hosts_placeholder,
                                                ),
                                            );
                                        });
                                    },
                                );

                                // 子行 4：重写模式切换（PrefixWrap / HostReplace / PathTemplate）。
                                let mode_options = vec![
                                    strings.network_mirror_mode_prefix.to_owned(),
                                    strings.network_mirror_mode_host.to_owned(),
                                    strings.network_mirror_mode_template.to_owned(),
                                ];
                                let selected_mode = match rule.mode {
                                    MirrorRewriteMode::PrefixWrap => 0,
                                    MirrorRewriteMode::HostReplace => 1,
                                    MirrorRewriteMode::PathTemplate => 2,
                                };
                                let mut mode_desc = SelectDesc::new(Rect::ZERO, mode_options);
                                mode_desc.initial_selection = Some(selected_mode);
                                let base_net_mode = net.clone();
                                let mode_rule_id = rule.id.clone();
                                let mode_select_key =
                                    settings_mirror_rule_mode_select_key_for_id(&rule.id);
                                body.row(
                                    mix_key(row_key, 0x13),
                                    strings.network_mirror_mode_label,
                                    "",
                                    |right, _| {
                                        right.unscoped(|u| {
                                            u.select_action(
                                                mode_select_key,
                                                mode_desc,
                                                move |mode_idx| {
                                                    let mut draft = base_net_mode.clone();
                                                    if let Some(r) = draft
                                                        .mirror_rules
                                                        .iter_mut()
                                                        .find(|r| r.id == mode_rule_id)
                                                    {
                                                        r.mode = match mode_idx {
                                                            1 => MirrorRewriteMode::HostReplace,
                                                            2 => MirrorRewriteMode::PathTemplate,
                                                            _ => MirrorRewriteMode::PrefixWrap,
                                                        };
                                                        draft.is_dirty = true;
                                                    }
                                                    SettingsEvent::NetworkSettingsDraftChanged(
                                                        draft,
                                                    )
                                                },
                                            );
                                        });
                                    },
                                );

                                // 子行 5：目标地址或路径模板输入框（50px 单字段标准行）。
                                let target_input_key =
                                    settings_mirror_rule_target_input_key(&rule.id);
                                let (target_label, target_desc, target_placeholder) =
                                    if rule.mode == MirrorRewriteMode::PathTemplate {
                                        (
                                            strings.network_mirror_template_label,
                                            strings.network_mirror_template_hint,
                                            strings.network_mirror_template_placeholder,
                                        )
                                    } else {
                                        (
                                            strings.network_mirror_target_label,
                                            "",
                                            strings.network_mirror_target_placeholder,
                                        )
                                    };
                                body.row(
                                    mix_key(row_key, 0x14),
                                    target_label,
                                    target_desc,
                                    |right, _| {
                                        right.unscoped(|u| {
                                            u.text_input(
                                                target_input_key,
                                                TextInputDesc::new(Rect::ZERO)
                                                    .placeholder(target_placeholder),
                                            );
                                        });
                                    },
                                );

                                // 子行 6：纯内存实时改写预览条（有效态静默无胶囊，异常态由下方子行 7 AlertDesc 承载）。
                                let sample_url = rule.sample_origin_url();
                                let preview_res = rule.preview_rewrite_checked(&sample_url);
                                let preview_subtitle = match &preview_res {
                                    Ok(rewritten) => rewritten.clone(),
                                    Err(_) => strings.network_mirror_preview_unavailable.to_owned(),
                                };
                                body.row(
                                    mix_key(row_key, 0x15),
                                    strings.network_mirror_preview_label,
                                    preview_subtitle,
                                    |_, _| {},
                                );

                                // 子行 7（按需）：结构化校验错误提示条。
                                if let Err(validation_err) = rule.validate() {
                                    body.custom_row(mix_key(row_key, 0x17), |row| {
                                        row.alert(
                                            mix_key(row_key, 0x18),
                                            AlertDesc::new(
                                                Rect::ZERO,
                                                Severity::Error,
                                                validation_err.message,
                                            )
                                            .copyable(false),
                                        );
                                    });
                                }

                                // 子行 8：镜像绕过代理开关。
                                let toggled_bypass = mirror_rule_draft_event(net, idx, |r| {
                                    r.bypass_proxy = !r.bypass_proxy;
                                });
                                body.row(
                                    mix_key(row_key, 0x19),
                                    strings.network_mirror_bypass_proxy,
                                    "",
                                    |right, _| {
                                        right.unscoped(|u| {
                                            let bypass_key = encode_action_key(
                                                KIND_MIRROR_TOGGLE_BYPASS,
                                                idx as u32,
                                            );
                                            u.bind_action(bypass_key, toggled_bypass);
                                            u.switch(bypass_key, SwitchDesc::on(rule.bypass_proxy));
                                        });
                                    },
                                );

                                // 子行 9：失败回退原站开关。
                                let toggled_fb = mirror_rule_draft_event(net, idx, |r| {
                                    r.fallback_to_origin = !r.fallback_to_origin;
                                });
                                body.row(
                                    mix_key(row_key, 0x1A),
                                    strings.network_mirror_fallback,
                                    "",
                                    |right, _| {
                                        right.unscoped(|u| {
                                            let fb_key = encode_action_key(
                                                KIND_MIRROR_TOGGLE_FALLBACK,
                                                idx as u32,
                                            );
                                            u.bind_action(fb_key, toggled_fb);
                                            u.switch(
                                                fb_key,
                                                SwitchDesc::on(rule.fallback_to_origin),
                                            );
                                        });
                                    },
                                );

                                // 子行 10：删除操作（已彻底移除旧上移/下移按钮，排序统一由左侧抓手与键盘重排驱动）。
                                let removed = mirror_draft_event(net, |rules| {
                                    if idx < rules.len() {
                                        rules.remove(idx);
                                        true
                                    } else {
                                        false
                                    }
                                });
                                body.row(
                                    mix_key(row_key, 0x1C),
                                    strings.network_mirror_actions_label,
                                    "",
                                    |right, _| {
                                        right.unscoped(|u| {
                                            u.button_action(
                                                encode_action_key(KIND_MIRROR_REMOVE, idx as u32),
                                                ButtonDesc::label(strings.network_mirror_remove)
                                                    .variant(ButtonVariant::Subtle)
                                                    .size(ButtonSize::Sm)
                                                    .shell_icon(FluentIcon::Delete),
                                                removed,
                                            );
                                        });
                                    },
                                );
                            },
                        );
                    }
                },
            );
        });
    });

    // 4. 宿主选项扩展与底部扩展区块插槽。
    hooks.render_slot(
        col,
        SettingsExtensionSlot::ModuleExtraOptions(BuiltinSettingsModule::Network),
    );
    hooks.render_slot(
        col,
        SettingsExtensionSlot::ModuleFooterSections(BuiltinSettingsModule::Network),
    );
}

/// 渲染独立的下载/暂停进度状态卡（结构化 `ProgressDesc` + 字节/速率/ETA + 管道文本镜像与增量节省指标）。
#[allow(clippy::too_many_arguments)]
fn render_update_progress_card(
    col: &mut ViewBuilder<'_>,
    card_key: u64,
    strings: &SettingsStrings,
    icon: FluentIcon,
    title: &str,
    subtitle: &str,
    downloaded_bytes: u64,
    total_bytes: Option<u64>,
    bytes_per_sec: Option<u64>,
    progress_percent: Option<u8>,
    active_mirror_name: Option<&str>,
    active_delta: Option<&super::state::UpdateDeltaSummary>,
    is_paused: bool,
) {
    let mirror_label = active_mirror_name
        .map(str::trim)
        .filter(|m| !m.is_empty())
        .unwrap_or(strings.updates_mirror_direct);
    let mut subtitle_parts = Vec::with_capacity(3);
    if !subtitle.trim().is_empty() {
        subtitle_parts.push(subtitle.trim().to_owned());
    }
    subtitle_parts.push(mirror_label.to_owned());
    if let Some(delta) = active_delta {
        if delta.is_incremental && delta.saved_percent() > 0 {
            subtitle_parts.push(format!("-{}%", delta.saved_percent()));
        }
    }
    let combined_subtitle = subtitle_parts.join(" | ");

    col.settings_card(card_key, |card| {
        card.row_with_icon(
            mix_key(card_key, 0x1),
            icon,
            title,
            combined_subtitle,
            |_, _| {},
        );

        card.custom_row(mix_key(card_key, 0x5), |row| {
            let mut progress_layout = RawNodeDesc::container()
                .width(Dim::percent(100.0))
                .height(Dim::px(8.0));
            progress_layout.flex_shrink = 0.0;
            let progress_desc = match progress_percent {
                Some(pct) => ProgressDesc::new(Rect::ZERO)
                    .value(f32::from(pct.min(100)) / 100.0)
                    .with_label(title),
                None if is_paused => ProgressDesc::new(Rect::ZERO).value(0.0).with_label(title),
                None => ProgressDesc::new(Rect::ZERO)
                    .indeterminate()
                    .with_label(title),
            };
            row.add_with_layout(mix_key(card_key, 0x6), progress_layout, progress_desc);
        });

        card.custom_row(mix_key(card_key, 0x7), |row| {
            let total_str = total_bytes.map_or_else(|| "?".to_owned(), format_bytes_human);
            let pct_suffix = progress_percent
                .map(|p| format!(" ({p}%)"))
                .unwrap_or_default();
            let bytes_metric = format!(
                "{} / {total_str}{pct_suffix}",
                format_bytes_human(downloaded_bytes),
            );
            row.row_start(mix_key(card_key, 0x8), 16.0, |metrics| {
                metrics.text_primary(
                    mix_key(card_key, 0x9),
                    bytes_metric,
                    typography::font_size::CAPTION,
                    typography::weight::SEMIBOLD,
                );
                if let Some(bps) = bytes_per_sec {
                    metrics.text_muted(
                        mix_key(card_key, 0xA),
                        format!(
                            "{}: {}/s",
                            strings.updates_metric_speed,
                            format_bytes_human(bps)
                        ),
                        typography::font_size::CAPTION,
                    );
                    let eta_str = format_eta_human(downloaded_bytes, total_bytes, bps);
                    metrics.text_muted(
                        mix_key(card_key, 0xB),
                        format!("{}: {eta_str}", strings.updates_metric_eta),
                        typography::font_size::CAPTION,
                    );
                }
            });
        });
    });
}

/// 将真实禁用态透传给 [`ButtonDesc`] 的轻量包装器（避免误用加载转圈态或强行降级变体）。
#[derive(Clone, Debug)]
struct DisabledButtonWidget {
    inner: ButtonDesc,
    disabled: bool,
}

impl DisabledButtonWidget {
    fn new(inner: ButtonDesc, disabled: bool) -> Self {
        Self { inner, disabled }
    }
}

impl UiWidget for DisabledButtonWidget {
    type State = <ButtonDesc as UiWidget>::State;

    fn initial_state(&self) -> Self::State {
        self.inner.initial_state()
    }

    fn sync_state(&self, state: &mut Self::State) {
        self.inner.sync_state(state);
    }

    fn intrinsic_size(&self, text_ctx: &mut TextCtx<'_>) -> Vec2 {
        self.inner.intrinsic_size(text_ctx)
    }

    fn reduce(
        &self,
        state: &mut Self::State,
        rect: Rect,
        event: &WidgetInputEvent,
        ctx: &WidgetReduceCtx,
    ) -> WidgetReduceOutcome {
        if self.disabled {
            return WidgetReduceOutcome::ignored();
        }
        self.inner.reduce(state, rect, event, ctx)
    }

    fn emit_laid_out(
        &self,
        node: u64,
        rect: Rect,
        control: ControlState,
        state: &Self::State,
        text_ctx: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        let effective = ControlState {
            disabled: control.disabled || self.disabled,
            ..control
        };
        self.inner
            .emit_laid_out(node, rect, effective, state, text_ctx)
    }
}

/// 渲染更新页 Win11「更多选项（More options）」分节（`8px` 标题下距 + `3px` 同节卡距 + 扩展插槽）。
fn render_updates_more_options_section(
    parent: &mut ViewBuilder<'_>,
    mod_key: u64,
    state: &SettingsState,
    view_state: &SettingsViewState,
    strings: &SettingsStrings,
    hooks: &mut dyn SettingsRenderHooks,
) {
    let hl = |id: &str| view_state.highlighted_item_id.as_deref() == Some(id);
    let upd = &state.updates;
    parent.settings_section(
        mix_key(mod_key, 0x40),
        strings.updates_more_options_section,
        |sec| {
            sec.card_highlighted(
                mix_key(mod_key, 0x41),
                SettingsIconSlot::fluent(FluentIcon::Tag),
                strings.updates_channel_label,
                "",
                hl("updates.channel"),
                |right, _| {
                    let options = vec![
                        strings.updates_channel_stable.to_owned(),
                        strings.updates_channel_beta.to_owned(),
                        strings.updates_channel_nightly.to_owned(),
                    ];
                    let selected = match upd.channel {
                        UpdateChannel::Stable => 0,
                        UpdateChannel::Beta => 1,
                        UpdateChannel::Nightly => 2,
                        UpdateChannel::Custom(_) => 0,
                    };
                    let mut desc = SelectDesc::new(Rect::ZERO, options);
                    desc.initial_selection = Some(selected);
                    let auto_check = upd.auto_check;
                    let apply_on_exit = upd.apply_on_exit;
                    right.unscoped(|ui| {
                        ui.select_action(SETTINGS_SELECT_UPDATE_CHANNEL_KEY, desc, move |idx| {
                            let channel = match idx {
                                1 => UpdateChannel::Beta,
                                2 => UpdateChannel::Nightly,
                                _ => UpdateChannel::Stable,
                            };
                            SettingsEvent::UpdateSettingsChanged {
                                channel,
                                auto_check,
                                apply_on_exit,
                            }
                        });
                    });
                },
            );

            sec.toggle_card_highlighted(
                mix_key(mod_key, 0x42),
                SettingsIconSlot::fluent(FluentIcon::Refresh),
                strings.updates_auto_check_label,
                "",
                hl("updates.auto_check"),
                |right, _| {
                    let k = encode_action_key(KIND_UPDATE_AUTO_CHECK, 0);
                    let ev = SettingsEvent::UpdateSettingsChanged {
                        channel: upd.channel.clone(),
                        auto_check: !upd.auto_check,
                        apply_on_exit: upd.apply_on_exit,
                    };
                    right.unscoped(|ui| {
                        ui.bind_action(k, ev);
                        ui.switch(
                            k,
                            SwitchDesc::labeled("", upd.auto_check)
                                .with_state_labels(strings.toggle_on, strings.toggle_off),
                        );
                    });
                },
            );

            sec.toggle_card(
                mix_key(mod_key, 0x43),
                SettingsIconSlot::fluent(FluentIcon::Rocket),
                strings.updates_apply_on_exit_label,
                "",
                |right, _| {
                    let k = encode_action_key(KIND_UPDATE_APPLY_ON_EXIT, 0);
                    let ev = SettingsEvent::UpdateSettingsChanged {
                        channel: upd.channel.clone(),
                        auto_check: upd.auto_check,
                        apply_on_exit: !upd.apply_on_exit,
                    };
                    right.unscoped(|ui| {
                        ui.bind_action(k, ev);
                        ui.switch(
                            k,
                            SwitchDesc::labeled("", upd.apply_on_exit)
                                .with_state_labels(strings.toggle_on, strings.toggle_off),
                        );
                    });
                },
            );

            hooks.render_slot(
                sec,
                SettingsExtensionSlot::ModuleExtraOptions(BuiltinSettingsModule::Updates),
            );
        },
    );
}

/// 渲染「更新（Updates）」内置模块（Win11 无框 `96px` Hero → 条件态详情块 → 「更多选项」分节 → 默认折叠本地包与手动下载 → 页脚插槽）。
fn render_updates_module(
    col: &mut ViewBuilder<'_>,
    root_key: u64,
    state: &SettingsState,
    view_state: &SettingsViewState,
    strings: &SettingsStrings,
    hooks: &mut dyn SettingsRenderHooks,
) {
    let mod_key = mix_key(root_key, 0x09da_7e00);
    let hl = |id: &str| view_state.highlighted_item_id.as_deref() == Some(id);
    let upd = &state.updates;
    let is_busy = upd.phase.is_busy();
    let is_read_only = upd.install_capability == UpdateInstallCapability::ManagedReadOnly
        || matches!(upd.phase, UpdatePhaseState::ExternallyManaged { .. });

    // 1. 顶部 Win11 更新页无框 Hero 状态横幅（96×96px 状态大图标 + 18px/14px 居中状态 + 全状态纯文案强调色 Md 主按钮 + 零跳动）。
    let (hero_icon_slot, hero_title) = match &upd.phase {
        UpdatePhaseState::Idle => (
            SettingsIconSlot::fluent(FluentIcon::Sync),
            strings.updates_status_idle,
        ),
        UpdatePhaseState::Checking => (
            SettingsIconSlot::fluent(FluentIcon::Sync),
            strings.updates_status_checking,
        ),
        UpdatePhaseState::UpToDate => (
            SettingsIconSlot::status_ok(WidgetIcon::fluent(FluentIcon::Sync)),
            strings.updates_status_up_to_date,
        ),
        UpdatePhaseState::Available { .. } => (
            SettingsIconSlot::fluent(FluentIcon::Download),
            strings.updates_status_available,
        ),
        UpdatePhaseState::Downloading { .. } => (
            SettingsIconSlot::fluent(FluentIcon::Download),
            strings.updates_status_downloading,
        ),
        UpdatePhaseState::Paused { .. } => (
            SettingsIconSlot::status_warning(WidgetIcon::fluent(FluentIcon::Pause)),
            strings.updates_status_paused,
        ),
        UpdatePhaseState::Verifying { .. } => (
            SettingsIconSlot::fluent(FluentIcon::Shield),
            strings.updates_status_verifying,
        ),
        UpdatePhaseState::Staging { .. } => (
            SettingsIconSlot::fluent(FluentIcon::Package),
            strings.updates_status_staging,
        ),
        UpdatePhaseState::ReadyToRestart { .. } => (
            SettingsIconSlot::status_ok(WidgetIcon::fluent(FluentIcon::Rocket)),
            strings.updates_status_ready_restart,
        ),
        UpdatePhaseState::Failed { .. } => (
            SettingsIconSlot::status_error(WidgetIcon::fluent(FluentIcon::Sync)),
            strings.updates_status_failed,
        ),
        UpdatePhaseState::Cancelled => (
            SettingsIconSlot::status_warning(WidgetIcon::fluent(FluentIcon::Sync)),
            strings.updates_status_cancelled,
        ),
        UpdatePhaseState::ExternallyManaged { .. } => (
            SettingsIconSlot::status_warning(WidgetIcon::fluent(FluentIcon::Lock)),
            strings.updates_status_managed,
        ),
    };

    let ver_text = if upd.current_version.is_empty() {
        "-".to_owned()
    } else {
        upd.current_version.clone()
    };
    let checked_text = upd
        .last_checked_display
        .as_deref()
        .unwrap_or(strings.updates_never_checked);
    let summary_line = format!(
        "{}: {} | {}: {}",
        strings.updates_current_version_label,
        ver_text,
        strings.updates_last_checked_label,
        checked_text
    );

    let (primary_key, primary_label, primary_event, primary_disabled) = match &upd.phase {
        UpdatePhaseState::ReadyToRestart { .. } if !is_read_only => (
            encode_action_key(KIND_UPDATE_RESTART, 0),
            strings.updates_btn_restart_now,
            Some(SettingsEvent::UpdateRestartNowRequested),
            false,
        ),
        UpdatePhaseState::Available { .. } if !is_read_only => (
            encode_action_key(KIND_UPDATE_DOWNLOAD, 0),
            strings.updates_btn_download,
            Some(SettingsEvent::UpdateDownloadRequested),
            false,
        ),
        UpdatePhaseState::Downloading { .. } => (
            encode_action_key(KIND_UPDATE_PAUSE, 0),
            strings.updates_btn_pause,
            Some(SettingsEvent::UpdatePauseRequested),
            false,
        ),
        UpdatePhaseState::Paused { .. } if !is_read_only => (
            encode_action_key(KIND_UPDATE_RESUME, 0),
            strings.updates_btn_resume,
            Some(SettingsEvent::UpdateResumeRequested),
            false,
        ),
        UpdatePhaseState::Checking
        | UpdatePhaseState::Verifying { .. }
        | UpdatePhaseState::Staging { .. } => (
            encode_action_key(KIND_UPDATE_CHECK, 0),
            strings.updates_btn_check,
            None,
            true,
        ),
        UpdatePhaseState::Failed { can_resume, .. } if !is_read_only => {
            if *can_resume {
                (
                    encode_action_key(KIND_UPDATE_RESUME, 0),
                    strings.updates_btn_retry_download,
                    Some(SettingsEvent::UpdateResumeRequested),
                    false,
                )
            } else {
                (
                    encode_action_key(KIND_UPDATE_CHECK, 0),
                    strings.updates_btn_retry_check,
                    Some(SettingsEvent::UpdateCheckRequested),
                    false,
                )
            }
        }
        _ if is_read_only => (
            encode_action_key(KIND_UPDATE_CHECK, 0),
            strings.updates_status_managed,
            None,
            true,
        ),
        _ => (
            encode_action_key(KIND_UPDATE_CHECK, 0),
            strings.updates_btn_check,
            (!is_busy).then_some(SettingsEvent::UpdateCheckRequested),
            is_busy,
        ),
    };

    if let Some(ev) = primary_event {
        col.unscoped(|ui| {
            ui.bind_action(primary_key, ev);
        });
    }

    let hero_progress = match &upd.phase {
        UpdatePhaseState::Downloading {
            progress_percent: Some(pct),
            ..
        }
        | UpdatePhaseState::Paused {
            progress_percent: Some(pct),
            ..
        } => Some(f32::from(*pct) / 100.0),
        _ => None,
    };

    let hero_desc = SettingsUpdateHero::new(
        hero_icon_slot,
        hero_title,
        summary_line,
        primary_key,
        primary_label,
    )
    .with_checking(matches!(
        upd.phase,
        UpdatePhaseState::Checking
            | UpdatePhaseState::Verifying { .. }
            | UpdatePhaseState::Staging { .. }
    ))
    .with_progress(hero_progress)
    .with_primary_disabled(primary_disabled)
    .with_highlighted(hl("updates.check"));

    let has_local_unverified_warning = matches!(upd.phase, UpdatePhaseState::ReadyToRestart { .. })
        && upd.staged_verification_level == UpdateVerificationLevel::LocalUnverified;
    let has_conditional_detail = has_local_unverified_warning
        || matches!(
            upd.phase,
            UpdatePhaseState::Downloading { .. }
                | UpdatePhaseState::Paused { .. }
                | UpdatePhaseState::Failed { .. }
                | UpdatePhaseState::Available { .. }
        );

    // 统一按 Win11 跨节节奏（32px）组织模块顶层分节；Hero 通过自身 14px 底距紧接首个内容块。
    col.col_stretch(
        mix_key(mod_key, 0x01),
        typography::geometry::SETTINGS_SECTION_GAP,
        |root| {
            // 区块 1：无框 96px Hero + 14px 底距直连条件态详情块（或在无条件详情块时直连「更多选项」分节）。
            root.col_stretch(mix_key(mod_key, 0x05), 0.0, |top_band| {
                top_band.settings_update_hero_with_extras(
                    mix_key(mod_key, 0x10),
                    hero_desc,
                    |secondary| match &upd.phase {
                        UpdatePhaseState::Downloading { .. } | UpdatePhaseState::Paused { .. } => {
                            secondary.unscoped(|ui| {
                                ui.button_action(
                                    encode_action_key(KIND_UPDATE_CANCEL, 0),
                                    ButtonDesc::label(strings.updates_btn_cancel)
                                        .variant(ButtonVariant::Secondary)
                                        .size(ButtonSize::Md),
                                    SettingsEvent::UpdateCancelRequested,
                                );
                            });
                        }
                        UpdatePhaseState::Failed {
                            can_resume: true, ..
                        } if !is_read_only => {
                            secondary.unscoped(|ui| {
                                ui.button_action(
                                    encode_action_key(KIND_UPDATE_CHECK, 0),
                                    ButtonDesc::label(strings.updates_btn_retry_check)
                                        .variant(ButtonVariant::Secondary)
                                        .size(ButtonSize::Md),
                                    SettingsEvent::UpdateCheckRequested,
                                );
                            });
                        }
                        _ => {}
                    },
                    |extras| {
                        // 只读 / 外部受管权限提示。
                        if is_read_only {
                            let hint = match &upd.phase {
                                UpdatePhaseState::ExternallyManaged { manager_hint }
                                    if !manager_hint.trim().is_empty() =>
                                {
                                    manager_hint.as_str()
                                }
                                _ => strings.updates_readonly_hint,
                            };
                            extras.text_muted(
                                mix_key(mod_key, 0x1A),
                                hint,
                                typography::font_size::CAPTION,
                            );
                        }

                        // ReadyToRestart UAC 提权提示。
                        if let UpdatePhaseState::ReadyToRestart {
                            target_version,
                            requires_elevation,
                        } = &upd.phase
                        {
                            let ready_line = if *requires_elevation
                                || upd.install_capability
                                    == UpdateInstallCapability::RequiresElevationUac
                            {
                                format!("{target_version} — {}", strings.updates_uac_hint)
                            } else {
                                target_version.clone()
                            };
                            extras.text_muted(
                                mix_key(mod_key, 0x1B),
                                ready_line,
                                typography::font_size::CAPTION,
                            );
                        }
                    },
                );

                if has_conditional_detail {
                    // 1.1 本地手动导入未校验远端哈希提示横幅（AlertDesc Warning InfoBar）。
                    if has_local_unverified_warning {
                        let mut alert_layout = RawNodeDesc::container()
                            .width(Dim::percent(100.0))
                            .height(Dim::px(68.0));
                        alert_layout.flex_shrink = 0.0;
                        top_band.add_with_layout(
                            mix_key(mod_key, 0x17),
                            alert_layout,
                            AlertDesc::new(
                                Rect::ZERO,
                                Severity::Warning,
                                strings.updates_local_unverified_title,
                            )
                            .with_message(strings.updates_local_unverified_desc),
                        );
                    }

                    // 1.2 独立下载进度状态卡（Downloading / Paused）。
                    match &upd.phase {
                        UpdatePhaseState::Downloading {
                            target_version,
                            downloaded_bytes,
                            total_bytes,
                            bytes_per_sec,
                            progress_percent,
                            stage_detail,
                            active_mirror_name,
                        } => {
                            render_update_progress_card(
                                top_band,
                                mix_key(mod_key, 0x18),
                                strings,
                                FluentIcon::Download,
                                &format!("{} {target_version}", strings.updates_progress_title),
                                stage_detail.as_str(),
                                *downloaded_bytes,
                                *total_bytes,
                                Some(*bytes_per_sec),
                                *progress_percent,
                                active_mirror_name.as_deref(),
                                upd.active_delta.as_ref(),
                                false,
                            );
                        }
                        UpdatePhaseState::Paused {
                            target_version,
                            downloaded_bytes,
                            total_bytes,
                            progress_percent,
                            active_mirror_name,
                        } => {
                            render_update_progress_card(
                                top_band,
                                mix_key(mod_key, 0x18),
                                strings,
                                FluentIcon::Pause,
                                &format!(
                                    "{} {target_version}",
                                    strings.updates_progress_paused_title
                                ),
                                strings.updates_status_paused_hint,
                                *downloaded_bytes,
                                *total_bytes,
                                None,
                                *progress_percent,
                                active_mirror_name.as_deref(),
                                upd.active_delta.as_ref(),
                                true,
                            );
                        }
                        _ => {}
                    }

                    // 1.3 失败态错误卡组（AlertDesc InfoBar + 规范收编的网络设置标准设置卡操作位，消除裸飘小按钮）。
                    if let UpdatePhaseState::Failed {
                        summary,
                        diagnostic_detail,
                        is_network_related,
                        can_resume,
                        retry_count,
                        active_mirror_name,
                    } = &upd.phase
                    {
                        let mut msg_parts: Vec<String> = Vec::new();
                        if let Some(detail) = diagnostic_detail
                            .as_deref()
                            .filter(|d| !d.trim().is_empty())
                        {
                            msg_parts.push(detail.trim().to_owned());
                        }
                        if *retry_count > 0 {
                            msg_parts.push(format!(
                                "{}: {}",
                                strings.updates_failed_retry_count, retry_count
                            ));
                        }
                        if let Some(mirror) = active_mirror_name
                            .as_deref()
                            .filter(|m| !m.trim().is_empty())
                        {
                            msg_parts.push(format!(
                                "{}: {}",
                                strings.updates_metric_mirror,
                                mirror.trim()
                            ));
                        }
                        if *can_resume {
                            msg_parts.push(strings.updates_failed_can_resume_hint.to_owned());
                        }
                        let message = msg_parts.join(" | ");
                        let alert_h = if message.is_empty() { 48.0 } else { 68.0 };

                        top_band.settings_card_group(mix_key(mod_key, 0x1B0), |group| {
                            let mut alert_layout = RawNodeDesc::container()
                                .width(Dim::percent(100.0))
                                .height(Dim::px(alert_h));
                            alert_layout.flex_shrink = 0.0;
                            let mut alert_desc =
                                AlertDesc::new(Rect::ZERO, Severity::Error, summary.as_str());
                            if !message.is_empty() {
                                alert_desc = alert_desc.with_message(message);
                            }
                            group.unscoped(|ui| {
                                ui.add_with_layout(
                                    mix_key(mod_key, 0x1C),
                                    alert_layout,
                                    alert_desc,
                                );
                            });

                            if *is_network_related
                                || active_mirror_name.is_some()
                                || *retry_count > 0
                            {
                                group.card(
                                    mix_key(mod_key, 0x1E),
                                    SettingsIconSlot::fluent(FluentIcon::Globe),
                                    strings.network_title,
                                    strings.network_description,
                                    |right, _| {
                                        right.unscoped(|ui| {
                                            ui.button_action(
                                                encode_action_key(KIND_UPDATE_OPEN_NETWORK, 0),
                                                ButtonDesc::label(strings.updates_btn_open_network)
                                                    .variant(ButtonVariant::Secondary)
                                                    .size(ButtonSize::Md),
                                                SettingsEvent::ModuleNavigated {
                                                    module_id: SettingsModuleId::Builtin(
                                                        BuiltinSettingsModule::Network,
                                                    ),
                                                    subpage_id: None,
                                                },
                                            );
                                        });
                                    },
                                );
                            }
                        });
                    }

                    // 1.4 发现新版本时的增量收益展示 + 默认折叠的脱敏 Release Notes。
                    if let UpdatePhaseState::Available {
                        target_version,
                        published_date,
                        delta,
                        release_notes,
                        raw_release_notes,
                    } = &upd.phase
                    {
                        let delta_title = if delta.is_incremental {
                            strings.updates_delta_title
                        } else {
                            strings.updates_delta_full_title
                        };
                        let date_suffix = published_date
                            .as_deref()
                            .map(|d| format!(" ({d})"))
                            .unwrap_or_default();
                        let delta_summary = if delta.is_incremental && delta.full_package_bytes > 0
                        {
                            format!(
                                "{target_version}{date_suffix} | {} / {} (-{}%, {} skipped)",
                                format_bytes_human(delta.download_bytes),
                                format_bytes_human(delta.full_package_bytes),
                                delta.saved_percent(),
                                delta.skipped_components
                            )
                        } else {
                            format!(
                                "{target_version}{date_suffix} | {}",
                                format_bytes_human(delta.download_bytes)
                            )
                        };

                        // 渲染前二次防呆净化器（纯内存确定性过滤）。
                        let allowed_repo = upd.allowed_release_repo.as_deref();
                        let sanitized_groups = if !release_notes.is_empty() {
                            sanitize_release_notes_groups(release_notes, allowed_repo)
                        } else if let Some(raw_md) = raw_release_notes.as_deref() {
                            sanitize_release_notes_markdown(raw_md, allowed_repo)
                        } else {
                            Vec::new()
                        };

                        top_band.settings_card_group(mix_key(mod_key, 0x20), |group| {
                            group.card(
                                mix_key(mod_key, 0x21),
                                SettingsIconSlot::fluent(FluentIcon::Package),
                                delta_title,
                                delta_summary,
                                |_, _| {},
                            );

                            group.unscoped(|ui| {
                                ui.bind_action(
                                    SETTINGS_EXPANDER_RELEASE_NOTES_KEY,
                                    SettingsEvent::UpdateReleaseNotesToggled(
                                        !upd.release_notes_expanded,
                                    ),
                                );
                                ui.settings_expander_with_icon_slot(
                                    SETTINGS_EXPANDER_RELEASE_NOTES_KEY,
                                    SettingsIconSlot::fluent(FluentIcon::FileText),
                                    strings.updates_release_notes_title,
                                    strings.updates_release_notes_subtitle,
                                    upd.release_notes_expanded,
                                    |body| {
                                        body.custom_row(mix_key(mod_key, 0x25), |notes_col| {
                                            if sanitized_groups.is_empty() {
                                                notes_col.text_muted(
                                                    mix_key(mod_key, 0x26),
                                                    strings.updates_release_notes_empty,
                                                    typography::font_size::BODY,
                                                );
                                            } else {
                                                notes_col.col_stretch(
                                                    mix_key(mod_key, 0x27),
                                                    8.0,
                                                    |list| {
                                                        for (g_idx, group) in
                                                            sanitized_groups.iter().enumerate()
                                                        {
                                                            let g_key = mix_key(
                                                                mod_key,
                                                                0x300 + g_idx as u64,
                                                            );
                                                            if !group.heading.is_empty() {
                                                                list.text_primary(
                                                                    mix_key(g_key, 0x1),
                                                                    group.heading.as_str(),
                                                                    typography::font_size::BODY,
                                                                    typography::weight::SEMIBOLD,
                                                                );
                                                            }
                                                            for (i_idx, item) in
                                                                group.items.iter().enumerate()
                                                            {
                                                                list.text_muted(
                                                                    mix_key(
                                                                        g_key,
                                                                        0x10 + i_idx as u64,
                                                                    ),
                                                                    format!("- {item}"),
                                                                    typography::font_size::CAPTION,
                                                                );
                                                            }
                                                        }
                                                    },
                                                );
                                            }
                                        });
                                    },
                                );
                            });
                        });
                    }
                } else {
                    // 无条件态详情块时，Hero（14px 底距）直接衔接「更多选项（More options）」分节。
                    render_updates_more_options_section(
                        top_band, mod_key, state, view_state, strings, hooks,
                    );
                }
            });

            // 区块 2（当存在条件态详情块时，以 32px 跨节距衔接）：Win11「更多选项（More options）」分节。
            if has_conditional_detail {
                render_updates_more_options_section(
                    root, mod_key, state, view_state, strings, hooks,
                );
            }

            // 区块 3（32px 跨节距）：「手动下载链接」与默认折叠的「从本地安装包更新」同级 SettingsExpander 卡片组（3px 同节卡距）。
            let (effective_path, expected_sha256) = resolve_local_package_inputs(state, view_state);
            let install_disabled = is_busy || is_read_only || effective_path.is_empty();
            let show_manual_download = upd.download_links.has_any()
                || matches!(upd.phase, UpdatePhaseState::Failed { .. });
            let manual_expanded = upd.effective_manual_download_expanded();

            root.settings_card_group(mix_key(mod_key, 0x28), |group| {
                if show_manual_download {
                    group.unscoped(|ui| {
                        ui.bind_action(
                            SETTINGS_EXPANDER_MANUAL_DOWNLOAD_KEY,
                            SettingsEvent::UpdateManualDownloadToggled(!manual_expanded),
                        );
                        ui.settings_expander_with_icon_slot(
                            SETTINGS_EXPANDER_MANUAL_DOWNLOAD_KEY,
                            SettingsIconSlot::fluent(FluentIcon::Link),
                            strings.updates_manual_download_title,
                            strings.updates_manual_download_subtitle,
                            manual_expanded,
                            |body| {
                                let slots: [(u32, &str, Option<&str>); 3] = [
                                    (
                                        0,
                                        strings.updates_link_mirror_label,
                                        upd.download_links.mirror_url.as_deref(),
                                    ),
                                    (
                                        1,
                                        strings.updates_link_direct_label,
                                        upd.download_links.direct_url.as_deref(),
                                    ),
                                    (
                                        2,
                                        strings.updates_link_release_page_label,
                                        upd.download_links.release_page_url.as_deref(),
                                    ),
                                ];
                                let mut rendered_any = false;
                                for (slot_idx, label, maybe_url) in slots {
                                    let Some(url) =
                                        maybe_url.map(str::trim).filter(|u| !u.is_empty())
                                    else {
                                        continue;
                                    };
                                    rendered_any = true;
                                    let url_owned = url.to_owned();
                                    let row_key = mix_key(mod_key, 0x290 + u64::from(slot_idx));
                                    body.row(row_key, label, url, |right, _| {
                                        right.row_start(mix_key(row_key, 0x1), 6.0, |btns| {
                                            btns.unscoped(|btn_ui| {
                                                btn_ui.button_action(
                                                    encode_action_key(
                                                        KIND_UPDATE_COPY_LINK,
                                                        slot_idx,
                                                    ),
                                                    ButtonDesc::label(
                                                        strings.updates_btn_copy_link,
                                                    )
                                                    .variant(ButtonVariant::Secondary)
                                                    .size(ButtonSize::Sm)
                                                    .shell_icon(FluentIcon::Copy),
                                                    SettingsEvent::UpdateCopyDownloadLinkRequested(
                                                        url_owned.clone(),
                                                    ),
                                                );
                                                btn_ui.button_action(
                                                    encode_action_key(
                                                        KIND_UPDATE_OPEN_LINK,
                                                        slot_idx,
                                                    ),
                                                    ButtonDesc::label(
                                                        strings.updates_btn_open_link,
                                                    )
                                                    .variant(ButtonVariant::Subtle)
                                                    .size(ButtonSize::Sm)
                                                    .shell_icon(FluentIcon::ExternalLink),
                                                    SettingsEvent::UpdateOpenDownloadLinkRequested(
                                                        url_owned,
                                                    ),
                                                );
                                            });
                                        });
                                    });
                                }
                                if !rendered_any {
                                    body.custom_row(mix_key(mod_key, 0x29F), |empty_col| {
                                        empty_col.text_muted(
                                            mix_key(mod_key, 0x2A0),
                                            strings.updates_manual_download_empty,
                                            typography::font_size::CAPTION,
                                        );
                                    });
                                }
                            },
                        );
                    });
                }

                // 默认折叠的「从本地安装包更新」SettingsExpander（合规 FolderOpen 图标、59px/45px 标准边距、ButtonSize::Md）。
                group.unscoped(|ui| {
                    ui.bind_action(
                        SETTINGS_EXPANDER_LOCAL_PACKAGE_KEY,
                        SettingsEvent::UpdateLocalPackageToggled(!upd.local_package_expanded),
                    );
                    ui.settings_expander_with_icon_slot(
                        SETTINGS_EXPANDER_LOCAL_PACKAGE_KEY,
                        SettingsIconSlot::fluent(FluentIcon::FolderOpen),
                        strings.updates_local_package_title,
                        strings.updates_local_package_subtitle,
                        upd.local_package_expanded,
                        |body| {
                            body.full_width_row_with_icon_slot(
                                mix_key(mod_key, 0x32),
                                SettingsIconSlot::ExplicitlyIconless,
                                strings.updates_local_package_title,
                                "",
                                |slot, _| {
                                    let picker_desc = PathPickerDesc::file(effective_path.clone())
                                        .with_placeholder(
                                            strings.updates_local_package_path_placeholder,
                                        )
                                        .with_browse_tooltip(
                                            strings.updates_local_package_browse_tooltip,
                                        )
                                        .with_allow_empty(true)
                                        .with_disabled(is_busy || is_read_only);
                                    slot.unscoped(|ui| {
                                        ui.bind_action(
                                            PathPickerDesc::browse_key(
                                                SETTINGS_UPDATE_LOCAL_PACKAGE_PICKER_KEY,
                                            ),
                                            SettingsEvent::UpdateBrowseLocalPackageRequested,
                                        );
                                        ui.path_picker(
                                            SETTINGS_UPDATE_LOCAL_PACKAGE_PICKER_KEY,
                                            picker_desc,
                                        );
                                    });
                                },
                            );
                            body.custom_row(mix_key(mod_key, 0x33), |row| {
                                let mut row_desc = RawNodeDesc::container()
                                    .row()
                                    .width(Dim::percent(100.0))
                                    .align(Align::Center)
                                    .gap(8.0);
                                row_desc.flex_shrink = 0.0;
                                row.container(mix_key(mod_key, 0x34), row_desc, |ctrls| {
                                    ctrls.unscoped(|ctrl_ui| {
                                        let mut sha_layout = RawNodeDesc::container()
                                            .height(Dim::px(typography::geometry::INPUT_HEIGHT))
                                            .flex_grow(1.0);
                                        sha_layout.min_width = Dim::px(0.0);
                                        let mut sha_desc = TextInputDesc::new(Rect::ZERO)
                                            .placeholder(
                                                strings.updates_local_package_sha256_placeholder,
                                            );
                                        sha_desc.disabled = is_busy || is_read_only;
                                        ctrl_ui.add_with_layout(
                                            SETTINGS_UPDATE_LOCAL_SHA256_INPUT_KEY,
                                            sha_layout,
                                            sha_desc,
                                        );

                                        let install_key =
                                            encode_action_key(KIND_UPDATE_INSTALL_LOCAL_PACKAGE, 0);
                                        let install_btn =
                                            ButtonDesc::label(strings.updates_btn_verify_install)
                                                .variant(ButtonVariant::Primary)
                                                .size(ButtonSize::Md);
                                        let mut btn_layout = RawNodeDesc::container()
                                            .height(Dim::px(ButtonSize::Md.height()));
                                        btn_layout.flex_shrink = 0.0;
                                        if !install_disabled {
                                            ctrl_ui.bind_action(
                                                install_key,
                                                SettingsEvent::UpdateInstallLocalPackageRequested {
                                                    path: effective_path.clone(),
                                                    expected_sha256: expected_sha256.clone(),
                                                },
                                            );
                                        }
                                        ctrl_ui.add_with_layout(
                                            install_key,
                                            btn_layout,
                                            DisabledButtonWidget::new(
                                                install_btn,
                                                install_disabled,
                                            ),
                                        );
                                    });
                                });
                            });
                        },
                    );
                });
            });

            // 区块 4：宿主底部扩展插槽。
            hooks.render_slot(
                root,
                SettingsExtensionSlot::ModuleFooterSections(BuiltinSettingsModule::Updates),
            );
        },
    );
}

/// 将禁用状态透传给内部 [`UiWidget`] 的轻量包装器（用于空态「清空全部决策」等禁用按钮）。
#[derive(Clone, Debug)]
struct DisabledAwareWidget<W> {
    inner: W,
    disabled: bool,
}

impl<W: UiWidget> UiWidget for DisabledAwareWidget<W> {
    type State = W::State;

    fn initial_state(&self) -> Self::State {
        self.inner.initial_state()
    }

    fn sync_state(&self, state: &mut Self::State) {
        self.inner.sync_state(state);
    }

    fn intrinsic_size(&self, text_ctx: &mut TextCtx<'_>) -> Vec2 {
        self.inner.intrinsic_size(text_ctx)
    }

    fn reduce(
        &self,
        state: &mut Self::State,
        rect: Rect,
        event: &WidgetInputEvent,
        ctx: &WidgetReduceCtx,
    ) -> WidgetReduceOutcome {
        if self.disabled {
            return WidgetReduceOutcome::ignored();
        }
        self.inner.reduce(state, rect, event, ctx)
    }

    fn emit_laid_out(
        &self,
        node: u64,
        rect: Rect,
        control: ControlState,
        state: &Self::State,
        text_ctx: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        let effective = ControlState {
            disabled: control.disabled || self.disabled,
            ..control
        };
        self.inner
            .emit_laid_out(node, rect, effective, state, text_ctx)
    }
}

/// 渲染「提示与行为（Prompts & Behavior）」内置模块。
///
/// * 分节 1「已记忆弹窗决策」：展示通用列表（`GenericList`）与未注册残留旧键；
///   已注册项提供 `Select` 下拉直接改选合法动作或切回「每次询问（移除记忆）」，
///   未注册残留旧键回退只读文案 +「清除」按钮；计数与「清空全部决策」严格遵循所见即所清（不含 `DedicatedControl`）。
/// * 分节 2「窗口与调试行为」：全部采用 `Select` 下拉控件——「关闭主窗口行为」（仅当宿主声明支持时展示，
///   直连 `PROMPT_ID_WINDOW_CLOSE` 单一真相源）与「UI 调试工具（DevTools）」（非禁用态附带轻量「打开 (F12)」按钮）。
#[expect(clippy::too_many_arguments)]
fn render_prompts_and_behavior_module(
    col: &mut ViewBuilder<'_>,
    root_key: u64,
    config: &SettingsViewConfig<'_>,
    state: &SettingsState,
    view_state: &SettingsViewState,
    registry: &SettingsRegistry,
    strings: &SettingsStrings,
    hooks: &mut dyn SettingsRenderHooks,
) {
    let mod_key = mix_key(root_key, 0x0010_8200);
    let hl = |id: &str| view_state.highlighted_item_id.as_deref() == Some(id);
    let prompt_reg = registry.prompt_decisions();
    let generic_entries = state
        .prompts_and_behavior
        .prompt_decisions
        .generic_list_entries(prompt_reg);
    let generic_count = generic_entries.len();

    // ── 分节 1：已记忆弹窗决策（所见即所清，绝不包含 DedicatedControl 项）──
    col.col_stretch(
        mix_key(mod_key, 0x10),
        typography::geometry::SETTINGS_SECTION_HEADER_GAP,
        |sec| {
            // 分节标题行：标题 + 通用列表计数徽标 + 「清空全部决策」按钮。
            let mut hdr_desc = RawNodeDesc::container()
                .row()
                .width(Dim::percent(100.0))
                .gap(8.0)
                .align(Align::Center);
            hdr_desc.flex_shrink = 0.0;
            sec.container(mix_key(mod_key, 0x11), hdr_desc, |hdr| {
                hdr.text_primary(
                    mix_key(mod_key, 0x12),
                    strings.prompts_section_remembered_title,
                    typography::font_size::BODY_STRONG,
                    typography::weight::SEMIBOLD,
                );
                hdr.badge(
                    mix_key(mod_key, 0x13),
                    BadgeDesc::new(Rect::ZERO, generic_count.to_string()),
                );
                hdr.spacer(mix_key(mod_key, 0x14));
                let clear_btn = ButtonDesc::label(strings.prompts_btn_clear_all)
                    .variant(ButtonVariant::Subtle)
                    .size(ButtonSize::Sm)
                    .shell_icon(FluentIcon::Trash);
                if generic_entries.is_empty() {
                    hdr.unscoped(|ui| {
                        ui.add(
                            SETTINGS_PROMPT_CLEAR_ALL_KEY,
                            DisabledAwareWidget {
                                inner: clear_btn,
                                disabled: true,
                            },
                        );
                    });
                } else {
                    let prompt_ids: Vec<String> = generic_entries
                        .iter()
                        .map(|rec| rec.prompt_id.clone())
                        .collect();
                    hdr.unscoped(|ui| {
                        ui.button_action(
                            SETTINGS_PROMPT_CLEAR_ALL_KEY,
                            clear_btn,
                            SettingsEvent::PromptDecisionsCleared { prompt_ids },
                        );
                    });
                }
            });

            if generic_entries.is_empty() {
                sec.settings_card(mix_key(mod_key, 0x15), |card| {
                    card.row_with_icon_highlighted(
                        mix_key(mod_key, 0x16),
                        FluentIcon::Info,
                        strings.prompts_empty_state,
                        strings.prompts_section_remembered_subtitle,
                        hl("prompts_and_behavior.remembered_decisions"),
                        |_, _| {},
                    );
                });
            } else {
                sec.settings_card_group(mix_key(mod_key, 0x17), |group| {
                    for (row_idx, rec) in generic_entries.iter().enumerate() {
                        let row_key = mix_key(mod_key, 0x100 + (row_idx as u64));
                        let row_item_id =
                            format!("prompts_and_behavior.decision.{}", rec.prompt_id);
                        let is_hl =
                            hl("prompts_and_behavior.remembered_decisions") || hl(&row_item_id);

                        if let Some(desc) = prompt_reg.get(&rec.prompt_id) {
                            if !desc.actions.is_empty() {
                                let title = desc.title_for(config.locale).to_owned();
                                let raw_desc = desc.description_for(config.locale);
                                let subtitle = if rec.scope.is_session_only() {
                                    if raw_desc.is_empty() {
                                        strings.prompts_badge_session_only.to_owned()
                                    } else {
                                        format!(
                                            "{raw_desc} · {}",
                                            strings.prompts_badge_session_only
                                        )
                                    }
                                } else {
                                    raw_desc.to_owned()
                                };
                                let mut options: Vec<String> = desc
                                    .actions
                                    .iter()
                                    .map(|opt| opt.label_for(config.locale).to_owned())
                                    .collect();
                                options.push(strings.prompts_action_ask_every_time.to_owned());

                                let action_ids: Vec<String> = desc
                                    .actions
                                    .iter()
                                    .map(|opt| opt.action_id.clone())
                                    .collect();
                                let selected =
                                    action_ids.iter().position(|id| id == &rec.action_id);
                                let prompt_id = rec.prompt_id.clone();
                                let scope = desc.scope;
                                let select_key = settings_prompt_decision_select_key(row_idx);

                                group.card_highlighted(
                                    row_key,
                                    SettingsIconSlot::fluent(FluentIcon::Info),
                                    title,
                                    subtitle,
                                    is_hl,
                                    |right, _| {
                                        let mut select_desc = SelectDesc::new(Rect::ZERO, options);
                                        select_desc.initial_selection = selected;
                                        right.unscoped(|ui| {
                                            ui.select_action(select_key, select_desc, move |idx| {
                                                if let Some(action_id) = action_ids.get(idx) {
                                                    SettingsEvent::PromptDecisionChanged {
                                                        prompt_id: prompt_id.clone(),
                                                        action_id: action_id.clone(),
                                                        scope,
                                                    }
                                                } else {
                                                    SettingsEvent::PromptDecisionForgotten(
                                                        prompt_id.clone(),
                                                    )
                                                }
                                            });
                                        });
                                    },
                                );
                                continue;
                            }
                        }

                        // 未注册残留旧键（或无合法动作列表）：回退只读文案 + 「清除」按钮（副标题已含 action_id，不再重复挂 Neutral 胶囊）。
                        let orphan_title = rec.prompt_id.clone();
                        let orphan_subtitle =
                            format!("{} · {}", strings.prompts_badge_unregistered, rec.action_id);
                        let orphan_prompt_id = rec.prompt_id.clone();
                        let clear_key = settings_prompt_decision_clear_key(row_idx);

                        group.card_highlighted(
                            row_key,
                            SettingsIconSlot::fluent(FluentIcon::Warning),
                            orphan_title,
                            orphan_subtitle,
                            is_hl,
                            |right, _| {
                                right.unscoped(|ui| {
                                    ui.button_action(
                                        clear_key,
                                        ButtonDesc::label(strings.prompts_btn_clear_one)
                                            .variant(ButtonVariant::Secondary)
                                            .size(ButtonSize::Sm)
                                            .shell_icon(FluentIcon::Trash),
                                        SettingsEvent::PromptDecisionForgotten(orphan_prompt_id),
                                    );
                                });
                            },
                        );
                    }
                });
            }
        },
    );

    // ── 分节 2：窗口与调试行为（全部使用 Select 下拉控件）──
    col.settings_section(
        mix_key(mod_key, 0x20),
        strings.prompts_section_behavior_title,
        |section| {
            // 2.1 关闭主窗口行为（仅当宿主声明支持托盘/关窗策略时展示，直连 PROMPT_ID_WINDOW_CLOSE SSOT）。
            if config.supports_window_close_policy {
                let current_close = state
                    .prompts_and_behavior
                    .prompt_decisions
                    .window_close_action();
                let close_selected = match current_close {
                    Some(PROMPT_ACTION_WINDOW_CLOSE_MINIMIZE_TO_TRAY) => 1,
                    Some(PROMPT_ACTION_WINDOW_CLOSE_EXIT) => 2,
                    _ => 0,
                };
                section.card_highlighted(
                    mix_key(mod_key, 0x21),
                    SettingsIconSlot::fluent(FluentIcon::Window),
                    strings.prompts_window_close_label,
                    strings.prompts_window_close_description,
                    hl("prompts_and_behavior.window_close"),
                    |right, _| {
                        let options = vec![
                            strings.prompts_window_close_ask.to_owned(),
                            strings.prompts_window_close_minimize_to_tray.to_owned(),
                            strings.prompts_window_close_exit.to_owned(),
                        ];
                        let mut desc = SelectDesc::new(Rect::ZERO, options);
                        desc.initial_selection = Some(close_selected);
                        right.unscoped(|ui| {
                            ui.select_action(SETTINGS_SELECT_WINDOW_CLOSE_KEY, desc, |idx| {
                                let action = match idx {
                                    1 => {
                                        Some(PROMPT_ACTION_WINDOW_CLOSE_MINIMIZE_TO_TRAY.to_owned())
                                    }
                                    2 => Some(PROMPT_ACTION_WINDOW_CLOSE_EXIT.to_owned()),
                                    _ => None,
                                };
                                SettingsEvent::WindowCloseBehaviorChanged(action)
                            });
                        });
                    },
                );
            }

            // 2.2 UI 调试工具（DevTools）策略下拉 + 非禁用态轻量「打开 (F12)」按钮。
            let policy = state.prompts_and_behavior.devtools_policy;
            let devtools_selected = match policy {
                DevToolsPolicy::Enabled => 0,
                DevToolsPolicy::HotkeyOnly => 1,
                DevToolsPolicy::Disabled => 2,
            };
            section.card_highlighted(
                mix_key(mod_key, 0x22),
                SettingsIconSlot::fluent(FluentIcon::Terminal),
                strings.prompts_devtools_label,
                strings.prompts_devtools_description,
                hl("prompts_and_behavior.devtools"),
                |right, _| {
                    right.row_start(mix_key(mod_key, 0x23), 8.0, |ctrls| {
                        let options = vec![
                            strings.prompts_devtools_enabled.to_owned(),
                            strings.prompts_devtools_hotkey_only.to_owned(),
                            strings.prompts_devtools_disabled.to_owned(),
                        ];
                        let mut desc = SelectDesc::new(Rect::ZERO, options);
                        desc.initial_selection = Some(devtools_selected);
                        ctrls.unscoped(|ui| {
                            ui.select_action(SETTINGS_SELECT_DEVTOOLS_POLICY_KEY, desc, |idx| {
                                let next = match idx {
                                    1 => DevToolsPolicy::HotkeyOnly,
                                    2 => DevToolsPolicy::Disabled,
                                    _ => DevToolsPolicy::Enabled,
                                };
                                SettingsEvent::DevToolsPolicyChanged(next)
                            });
                            if policy != DevToolsPolicy::Disabled {
                                ui.button_action(
                                    SETTINGS_DEVTOOLS_OPEN_KEY,
                                    ButtonDesc::label(strings.prompts_devtools_btn_open)
                                        .variant(ButtonVariant::Subtle)
                                        .size(ButtonSize::Sm)
                                        .shell_icon(FluentIcon::Code),
                                    SettingsEvent::DevToolsOpenRequested,
                                );
                            }
                        });
                    });
                },
            );

            // 2.3 全局加载占位延迟（单一控件 0..=1000ms，步进 50ms，默认 250ms；不受动画总开关锁死）。
            let effective_delay_ms = state
                .prompts_and_behavior
                .loading_feedback
                .clamped_delay_ms();
            let slider_delay_ms = effective_delay_ms.min(MAX_LOADING_DELAY_UI_MS) as f32;
            section.card_highlighted(
                mix_key(mod_key, 0x24),
                SettingsIconSlot::fluent(FluentIcon::Clock),
                strings.prompts_loading_delay_label,
                strings.prompts_loading_delay_description,
                hl("prompts_and_behavior.loading_delay"),
                |right, _| {
                    right.row_start(mix_key(mod_key, 0x25), 8.0, |ctrls| {
                        ctrls.text_muted(
                            mix_key(mod_key, 0x26),
                            format!("{effective_delay_ms} ms"),
                            typography::font_size::BODY,
                        );
                        ctrls.unscoped(|u| {
                            let slider = SliderDesc::new(
                                Rect::new(0.0, 0.0, 180.0, 32.0),
                                "",
                                slider_delay_ms,
                                0.0,
                                MAX_LOADING_DELAY_UI_MS as f32,
                            )
                            .with_step(LOADING_DELAY_UI_STEP_MS as f32);
                            u.slider(SETTINGS_SLIDER_LOADING_DELAY_KEY, slider);
                        });
                    });
                },
            );
        },
    );

    // 3. 宿主扩展插槽（额外行为行与底部扩展区块）。
    hooks.render_slot(
        col,
        SettingsExtensionSlot::ModuleExtraOptions(BuiltinSettingsModule::PromptsAndBehavior),
    );
    hooks.render_slot(
        col,
        SettingsExtensionSlot::ModuleFooterSections(BuiltinSettingsModule::PromptsAndBehavior),
    );
}

/// 渲染「安装」条件内置模块（快捷方式、PATH 环境变量、文件关联与修复维护）。
///
/// 严格遵循 ADR-0078 图标色彩红线：页面内部卡片、横幅与操作按钮全部使用单色 [`FluentIcon`]，
/// 禁止在内容区内使用多色图标。
fn render_installation_module(
    col: &mut ViewBuilder<'_>,
    root_key: u64,
    config: &SettingsViewConfig<'_>,
    state: &SettingsState,
    view_state: &SettingsViewState,
    strings: &SettingsStrings,
    hooks: &mut dyn SettingsRenderHooks,
) {
    let mod_key = mix_key(root_key, 0x1a57_a110);
    let i18n = InstallArtifactsStrings::for_locale(config.locale);
    let inst = &state.install_artifacts;
    let hl = |id: &str| view_state.highlighted_item_id.as_deref() == Some(id);
    let is_busy = inst.phase.is_busy();

    // 1. 顶部作用域与重新检查概览卡片。
    let scope_title = match inst.scope {
        InstallScope::PerUser => i18n.scope_per_user,
        InstallScope::PerMachine => i18n.scope_per_machine,
    };
    let scope_subtitle = match &inst.phase {
        InstallArtifactsPhase::Refreshing => i18n.phase_refreshing,
        InstallArtifactsPhase::Applying => i18n.phase_applying,
        _ => match inst.scope {
            InstallScope::PerUser => i18n.scope_per_user_subtitle,
            InstallScope::PerMachine if inst.is_read_only() => {
                i18n.scope_per_machine_readonly_subtitle
            }
            InstallScope::PerMachine => i18n.scope_per_machine_subtitle,
        },
    };

    col.settings_card_group(mix_key(mod_key, 0x01), |group| {
        group.card_highlighted(
            mix_key(mod_key, 0x02),
            SettingsIconSlot::fluent(FluentIcon::Package),
            scope_title,
            scope_subtitle,
            hl("installation.artifacts"),
            |right, _| {
                let recheck_btn = ButtonDesc::label(i18n.btn_recheck)
                    .variant(ButtonVariant::Secondary)
                    .size(ButtonSize::Sm)
                    .shell_icon(FluentIcon::Refresh);
                right.unscoped(|ui| {
                    if is_busy {
                        ui.add(
                            SETTINGS_INSTALL_ARTIFACT_REFRESH_KEY,
                            DisabledAwareWidget {
                                inner: recheck_btn,
                                disabled: true,
                            },
                        );
                    } else {
                        ui.button_action(
                            SETTINGS_INSTALL_ARTIFACT_REFRESH_KEY,
                            recheck_btn,
                            SettingsEvent::InstallArtifactRefresh,
                        );
                    }
                });
            },
        );
    });

    // 2. 作用域模式横幅与暂存批量提交栏。
    if inst.uses_staged_batch_mode() {
        col.alert(
            mix_key(mod_key, 0x10),
            AlertDesc::new(
                Rect::ZERO,
                Severity::Info,
                i18n.per_machine_elevation_banner,
            )
            .copyable(false),
        );

        if matches!(inst.phase, InstallArtifactsPhase::ElevationCancelled) {
            let cancel_text = inst
                .last_message
                .as_deref()
                .filter(|s| !s.trim().is_empty())
                .unwrap_or(i18n.elevation_cancelled_banner);
            col.alert(
                mix_key(mod_key, 0x11),
                AlertDesc::new(Rect::ZERO, Severity::Warning, cancel_text).copyable(false),
            );
        }

        if inst.has_pending_changes() {
            let mut batch_bar = RawNodeDesc::container()
                .row()
                .width(Dim::percent(100.0))
                .padding(Edges::ltrb(16.0, 12.0, 16.0, 12.0))
                .gap(12.0)
                .align(Align::Center)
                .radius(CornerRole::Card.base_radius())
                .fill_token(u32::from(Token::CARD_BG.raw()))
                .border(u32::from(Token::PRIMARY.raw()), 1.0);
            batch_bar.flex_shrink = 0.0;
            let pending_ops = inst.pending_operations_vec();
            let summary_text = format!(
                "{} {}",
                i18n.pending_changes_summary_prefix,
                inst.pending_count()
            );
            col.container(mix_key(mod_key, 0x12), batch_bar, |bar| {
                bar.shell_icon(
                    mix_key(mod_key, 0x13),
                    ShellIconDesc::new(FluentIcon::Shield).size(18.0),
                );
                bar.col_grow(mix_key(mod_key, 0x14), 2.0, |msg| {
                    msg.text_primary(
                        mix_key(mod_key, 0x15),
                        summary_text,
                        typography::font_size::BODY,
                        typography::weight::SEMIBOLD,
                    );
                });
                bar.unscoped(|ui| {
                    let apply_btn = ButtonDesc::label(i18n.btn_apply_changes)
                        .variant(ButtonVariant::Primary)
                        .size(ButtonSize::Sm)
                        .shell_icon(FluentIcon::Shield);
                    let discard_btn = ButtonDesc::label(i18n.btn_discard_changes)
                        .variant(ButtonVariant::Secondary)
                        .size(ButtonSize::Sm);
                    if is_busy {
                        ui.add(
                            SETTINGS_INSTALL_ARTIFACT_APPLY_BATCH_KEY,
                            DisabledAwareWidget {
                                inner: apply_btn,
                                disabled: true,
                            },
                        );
                        ui.add(
                            SETTINGS_INSTALL_ARTIFACT_DISCARD_PENDING_KEY,
                            DisabledAwareWidget {
                                inner: discard_btn,
                                disabled: true,
                            },
                        );
                    } else {
                        ui.button_action(
                            SETTINGS_INSTALL_ARTIFACT_APPLY_BATCH_KEY,
                            apply_btn,
                            SettingsEvent::InstallArtifactApplyBatch {
                                operations: pending_ops,
                            },
                        );
                        ui.button_action(
                            SETTINGS_INSTALL_ARTIFACT_DISCARD_PENDING_KEY,
                            discard_btn,
                            SettingsEvent::InstallArtifactDiscardPending,
                        );
                    }
                });
            });
        }
    } else if inst.is_read_only() {
        col.alert(
            mix_key(mod_key, 0x16),
            AlertDesc::new(Rect::ZERO, Severity::Warning, i18n.linux_readonly_banner)
                .copyable(false),
        );
        col.alert(
            mix_key(mod_key, 0x17),
            AlertDesc::new(
                Rect::ZERO,
                Severity::Info,
                format!(
                    "{}: {}",
                    i18n.linux_readonly_command_label,
                    inst.effective_readonly_command_hint()
                ),
            )
            .copyable(true),
        );
    }

    if let InstallArtifactsPhase::Failed(err_msg) = &inst.phase {
        col.alert(
            mix_key(mod_key, 0x18),
            AlertDesc::new(Rect::ZERO, Severity::Error, err_msg.clone()).copyable(false),
        );
    }

    // 3. 按分类渲染全部安装产物卡片（含已知内置 7 语种与未来未知扩展产物）。
    for (cat_idx, category) in InstallArtifactCategory::ALL.into_iter().enumerate() {
        let cat_artifacts: Vec<(usize, &super::install_artifacts::InstallArtifactDescriptor)> =
            inst.artifacts
                .iter()
                .enumerate()
                .filter(|(_, a)| a.category == category)
                .collect();
        if cat_artifacts.is_empty() {
            continue;
        }
        let section_title = i18n.category_title(category);
        let category_icon = match category {
            InstallArtifactCategory::Shortcuts => FluentIcon::Link,
            InstallArtifactCategory::SystemIntegration => FluentIcon::Terminal,
            InstallArtifactCategory::Maintenance => FluentIcon::Settings,
        };
        col.settings_section(
            mix_key(mod_key, 0x20 + cat_idx as u64),
            section_title,
            |section| {
                for (artifact_idx, artifact) in cat_artifacts {
                    let item_hl_id = format!("installation.artifact.{}", artifact.id);
                    let row_key = mix_key(mod_key, 0x1000 + artifact_idx as u64);
                    let label = artifact.resolved_label(config.locale);
                    let base_desc = artifact.resolved_description(config.locale);
                    let effective_desc = if let Some(err) = inst.artifact_errors.get(&artifact.id) {
                        if base_desc.is_empty() {
                            err.clone()
                        } else {
                            format!("{base_desc} — {err}")
                        }
                    } else {
                        base_desc.to_owned()
                    };
                    let artifact_busy = inst.is_artifact_busy(&artifact.id);
                    let artifact_pending = inst.pending_operations.contains_key(&artifact.id);
                    let checked = inst.effective_toggle_checked(artifact);
                    let (status_text, status_variant) = match artifact.state {
                        InstallArtifactStatus::Present => {
                            (i18n.status_present, BadgeVariant::Success)
                        }
                        InstallArtifactStatus::Missing => {
                            (i18n.status_missing, BadgeVariant::Neutral)
                        }
                        InstallArtifactStatus::Drifted => {
                            (i18n.status_drifted, BadgeVariant::Warning)
                        }
                        InstallArtifactStatus::Unavailable => {
                            (i18n.status_unavailable, BadgeVariant::Neutral)
                        }
                    };

                    section.card_highlighted(
                        row_key,
                        SettingsIconSlot::fluent(category_icon),
                        label,
                        effective_desc,
                        hl(&item_hl_id),
                        |right, _| {
                            right.row_start(mix_key(row_key, 0x1), 8.0, |ctrls| {
                                if artifact_busy {
                                    ctrls.badge(
                                        mix_key(row_key, 0x2),
                                        BadgeDesc::new(Rect::ZERO, i18n.badge_applying)
                                            .variant(BadgeVariant::Primary),
                                    );
                                } else if artifact_pending {
                                    ctrls.badge(
                                        mix_key(row_key, 0x3),
                                        BadgeDesc::new(Rect::ZERO, i18n.badge_pending)
                                            .variant(BadgeVariant::Warning),
                                    );
                                } else {
                                    ctrls.badge(
                                        mix_key(row_key, 0x4),
                                        BadgeDesc::new(Rect::ZERO, status_text)
                                            .variant(status_variant),
                                    );
                                }

                                if artifact.mandatory {
                                    ctrls.badge(
                                        mix_key(row_key, 0x5),
                                        BadgeDesc::new(Rect::ZERO, i18n.badge_required)
                                            .variant(BadgeVariant::Neutral),
                                    );
                                }

                                if artifact.can_repair() && !inst.is_read_only() {
                                    let repair_key =
                                        settings_install_artifact_repair_key(artifact_idx);
                                    let repair_btn = ButtonDesc::label(i18n.btn_repair)
                                        .variant(ButtonVariant::Subtle)
                                        .size(ButtonSize::Sm)
                                        .shell_icon(FluentIcon::Refresh);
                                    ctrls.unscoped(|ui| {
                                        if is_busy || artifact_busy {
                                            ui.add(
                                                repair_key,
                                                DisabledAwareWidget {
                                                    inner: repair_btn,
                                                    disabled: true,
                                                },
                                            );
                                        } else {
                                            ui.button_action(
                                                repair_key,
                                                repair_btn,
                                                SettingsEvent::InstallArtifactRepair {
                                                    id: artifact.id.clone(),
                                                },
                                            );
                                        }
                                    });
                                }

                                if matches!(artifact.kind, InstallArtifactKind::Toggle) {
                                    let toggle_key =
                                        settings_install_artifact_toggle_key(artifact_idx);
                                    let switch_desc = SwitchDesc::labeled("", checked)
                                        .with_state_labels(strings.toggle_on, strings.toggle_off);
                                    let switch_disabled = inst.is_read_only()
                                        || !artifact.is_toggleable()
                                        || is_busy
                                        || artifact_busy;
                                    ctrls.unscoped(|ui| {
                                        if switch_disabled {
                                            ui.add(
                                                toggle_key,
                                                DisabledAwareWidget {
                                                    inner: switch_desc,
                                                    disabled: true,
                                                },
                                            );
                                        } else {
                                            ui.bind_action(
                                                toggle_key,
                                                SettingsEvent::InstallArtifactSetEnabled {
                                                    id: artifact.id.clone(),
                                                    enabled: !checked,
                                                },
                                            );
                                            ui.switch(toggle_key, switch_desc);
                                        }
                                    });
                                }
                            });
                        },
                    );
                }
            },
        );
    }

    // 4. 宿主扩展插槽。
    hooks.render_slot(
        col,
        SettingsExtensionSlot::ModuleExtraOptions(BuiltinSettingsModule::Installation),
    );
    hooks.render_slot(
        col,
        SettingsExtensionSlot::ModuleFooterSections(BuiltinSettingsModule::Installation),
    );
}

/// 为 [`ViewBuilder`] 提供模块化设置视图与三态明暗切换按钮的扩展声明方法。
pub trait SettingsViewBuilderExt {
    /// 声明式挂载完整的 Win11 模块化设置视图。
    fn settings_system(
        &mut self,
        key: u64,
        config: &SettingsViewConfig<'_>,
        state: &SettingsState,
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
        state: &SettingsState,
        view_state: &mut SettingsViewState,
        registry: &SettingsRegistry,
        hooks: &mut dyn SettingsRenderHooks,
    ) -> NodeId {
        render_settings_view(self, key, config, state, view_state, registry, hooks)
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

#[cfg(test)]
mod tests {
    use unbound_theme::{
        AccentBrand, BackgroundFit, BackgroundMode, ReducedMotionMode, ThemePreference,
        WIN11_ACCENT_PALETTE, WIN11_SOLID_BACKGROUND_PALETTE,
    };

    use super::{
        KIND_ACCENT_BRAND, KIND_ACCENT_HEX_APPLY, KIND_ACCENT_PALETTE, KIND_ANIM_SPEED_PRESET,
        KIND_BACKDROP, KIND_BG_FIT, KIND_BG_MODE, KIND_BG_SOLID_PALETTE, KIND_LOCALE_SELECT,
        KIND_NAV_MODULE, KIND_REDUCED_MOTION, KIND_RESET_MODULE, KIND_SEARCH_HIT,
        KIND_SURFACE_STYLE, KIND_THEME_PREF, KIND_UI_SCALE_PRESET,
        SETTINGS_ACCENT_COLOR_PICKER_KEY, SettingsActionDecoder, decode_action_key,
        encode_action_key, format_hex_rgb, parse_hex_rgb,
    };
    use unbound_app::i18n::Locale;
    use unbound_theme::SurfaceStyle;

    use crate::{
        AccentMode, BackdropPreferenceKind, BuiltinSettingsModule, SettingsEvent, SettingsModuleId,
        SettingsRegistry, SettingsState, SettingsStrings, SettingsViewState, apply_event,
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

        // 表面材质与后景材质。
        let ev = SettingsActionDecoder::decode(
            encode_action_key(KIND_SURFACE_STYLE, 3),
            &state,
            &mut view_state,
            &registry,
        );
        assert_eq!(
            ev,
            Some(SettingsEvent::SurfaceStyleChanged(SurfaceStyle::Flat))
        );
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
        let ev_picker = SettingsActionDecoder::decode(
            SETTINGS_ACCENT_COLOR_PICKER_KEY,
            &state,
            &mut view_state,
            &registry,
        );
        assert_eq!(
            ev_picker,
            Some(SettingsEvent::AccentModeChanged(AccentMode::Custom(
                0x11_2233
            )))
        );
        assert_eq!(
            SettingsStrings::for_locale(Locale::EnUs).action_apply,
            "Apply"
        );
        assert_ne!(
            SettingsStrings::for_locale(Locale::ZhCn).action_apply,
            "Apply"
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
            Some(SettingsEvent::UiScaleChanged(1.5))
        );
        assert_eq!(
            SettingsActionDecoder::decode(
                encode_action_key(KIND_LOCALE_SELECT, 0),
                &state,
                &mut view_state,
                &registry,
            ),
            Some(SettingsEvent::LocaleChanged(
                unbound_app::i18n::AUTO_LOCALE_TAG.to_owned()
            ))
        );
        assert_eq!(
            SettingsActionDecoder::decode(
                encode_action_key(KIND_LOCALE_SELECT, 2),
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
            Some(SettingsEvent::MotionChanged(ref m)) if (m.animation_speed - 0.5).abs() < 1e-6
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
                module_id: SettingsModuleId::Builtin(BuiltinSettingsModule::Background),
                subpage_id: None,
            })
        );
        assert_eq!(
            view_state.highlighted_item_id.as_deref(),
            Some("appearance.backdrop")
        );
    }

    #[test]
    fn builtin_settings_modules_use_semantic_containers_and_update_hero_template() {
        use crate::{NoopSettingsHooks, SettingsViewConfig, UpdatePhaseState};
        use unbound_abi::Dim;
        use unbound_app::{
            AppContext, AppEvent, AppRuntime, Application, DirtyFlags, EventOutcome,
        };
        use unbound_math::Vec2;

        const ROOT_KEY: u64 = 0x9200_0001;

        struct BuiltinSettingsTestApp {
            module: BuiltinSettingsModule,
            checking: bool,
        }
        impl Application for BuiltinSettingsTestApp {
            type State = (SettingsState, SettingsViewState, SettingsRegistry);
            fn init(&mut self, _: &mut AppContext) -> Self::State {
                let mut state = SettingsState::default();
                if self.checking {
                    state.updates.phase = UpdatePhaseState::Checking;
                }
                let mut vs = SettingsViewState::new();
                vs.active_module = SettingsModuleId::Builtin(self.module);
                (state, vs, SettingsRegistry::with_default_modules())
            }
            fn reduce(
                &mut self,
                _: &mut Self::State,
                _: AppEvent,
                _: &mut AppContext,
            ) -> EventOutcome {
                EventOutcome::new(DirtyFlags::NONE)
            }
            fn view(&mut self, state: &Self::State, ui: &mut unbound_app::ViewBuilder<'_>) {
                let cfg = SettingsViewConfig::new(Locale::EnUs);
                let mut vs = state.1.clone();
                let mut hooks = NoopSettingsHooks;
                super::render_settings_view(
                    ui, ROOT_KEY, &cfg, &state.0, &mut vs, &state.2, &mut hooks,
                );
            }
        }

        // 1. Appearance: SettingsCardGroup (3px gap) + 69px standard card
        let mut rt = AppRuntime::new(
            BuiltinSettingsTestApp {
                module: BuiltinSettingsModule::Appearance,
                checking: false,
            },
            Vec2::new(1280.0, 900.0),
        );
        let _ = rt.frame(0.0);
        let mod_key = unbound_app::mix_key(ROOT_KEY, 0xa99e_a200);
        let group_node = rt
            .world()
            .get(
                rt.world()
                    .find_key(unbound_app::mix_key(mod_key, 0x10))
                    .unwrap(),
            )
            .unwrap();
        assert_eq!(group_node.desc.gap_row, 3.0);
        let surface_row = rt
            .world()
            .get(
                rt.world()
                    .find_key(unbound_app::mix_key(
                        unbound_app::mix_key(mod_key, 0x102),
                        0xca2d_0001,
                    ))
                    .unwrap(),
            )
            .unwrap();
        assert_eq!(surface_row.desc.min_height, Dim::px(69.0));

        // 2. Updates: SettingsUpdateHero (96×96 icon + 14px bottom gap) + Checking 态 293×3px 进度条与零跳动
        let mut rt_upd = AppRuntime::new(
            BuiltinSettingsTestApp {
                module: BuiltinSettingsModule::Updates,
                checking: false,
            },
            Vec2::new(1280.0, 900.0),
        );
        let _ = rt_upd.frame(0.0);
        let upd_mod = unbound_app::mix_key(ROOT_KEY, 0x09da_7e00);
        let hero_key = unbound_app::mix_key(upd_mod, 0x10);
        let idle_hero_rect = rt_upd.widget_rect(hero_key).unwrap();
        let idle_btn_rect = rt_upd
            .widget_rect(encode_action_key(super::KIND_UPDATE_CHECK, 0))
            .unwrap();

        rt_upd.state_mut().0.updates.phase = UpdatePhaseState::Checking;
        rt_upd.request_full_rebuild();
        let _ = rt_upd.frame(0.016);
        let checking_hero_rect = rt_upd.widget_rect(hero_key).unwrap();
        let checking_btn_rect = rt_upd
            .widget_rect(encode_action_key(super::KIND_UPDATE_CHECK, 0))
            .unwrap();
        assert_eq!(idle_hero_rect.size, checking_hero_rect.size);
        assert_eq!(idle_btn_rect, checking_btn_rect);

        // Win11 更新页节奏：Hero 底距 14px → 「更多选项」分节标题（8px 下距 + 3px 同节卡距）→ 32px 跨节距 → 本地包折叠卡。
        let hero_row_rect = rt_upd
            .widget_rect(unbound_app::mix_key(hero_key, 0x4e20_0001))
            .unwrap();
        let more_sec_key = unbound_app::mix_key(upd_mod, 0x40);
        let more_sec_rect = rt_upd.widget_rect(more_sec_key).unwrap();
        assert!(
            (more_sec_rect.origin.y - hero_row_rect.max().y - 14.0).abs() < 0.5,
            "Hero row bottom to More options section top must be 14px: hero_row={hero_row_rect:?}, more_sec={more_sec_rect:?}"
        );
        let more_sec_node = rt_upd
            .world()
            .get(rt_upd.world().find_key(more_sec_key).unwrap())
            .unwrap();
        assert_eq!(more_sec_node.desc.gap_row, 8.0);
        let offline_group_rect = rt_upd
            .widget_rect(unbound_app::mix_key(upd_mod, 0x28))
            .unwrap();
        assert!(
            (offline_group_rect.origin.y - more_sec_rect.max().y - 32.0).abs() < 0.5,
            "More options section bottom to offline/manual expander group top must be 32px: more_sec={more_sec_rect:?}, offline={offline_group_rect:?}"
        );

        // 更新偏好自动检查开关卡最小高 70px
        let auto_check_row = rt_upd
            .world()
            .get(
                rt_upd
                    .world()
                    .find_key(unbound_app::mix_key(
                        unbound_app::mix_key(upd_mod, 0x42),
                        0xca2d_0001,
                    ))
                    .unwrap(),
            )
            .unwrap();
        assert_eq!(auto_check_row.desc.min_height, Dim::px(70.0));
    }

    #[test]
    fn updates_and_network_views_render_progress_card_infobar_manual_links_and_local_package() {
        use crate::{
            NoopSettingsHooks, SettingsViewConfig, UpdateDeltaSummary, UpdateDownloadLinks,
            UpdatePhaseState, UpdateVerificationLevel,
        };
        use unbound_app::{
            AppContext, AppEvent, AppRuntime, Application, DirtyFlags, EventOutcome,
        };
        use unbound_math::Vec2;

        const ROOT_KEY: u64 = 0x9200_0099;

        struct UpdatesUiTestApp {
            module: BuiltinSettingsModule,
        }
        impl Application for UpdatesUiTestApp {
            type State = (SettingsState, SettingsViewState, SettingsRegistry);
            fn init(&mut self, _: &mut AppContext) -> Self::State {
                let state = SettingsState::default();
                let mut vs = SettingsViewState::new();
                vs.active_module = SettingsModuleId::Builtin(self.module);
                (state, vs, SettingsRegistry::with_default_modules())
            }
            fn reduce(
                &mut self,
                _: &mut Self::State,
                _: AppEvent,
                _: &mut AppContext,
            ) -> EventOutcome {
                EventOutcome::new(DirtyFlags::NONE)
            }
            fn view(&mut self, state: &Self::State, ui: &mut unbound_app::ViewBuilder<'_>) {
                let cfg = SettingsViewConfig::new(Locale::EnUs);
                let mut vs = state.1.clone();
                let mut hooks = NoopSettingsHooks;
                super::render_settings_view(
                    ui, ROOT_KEY, &cfg, &state.0, &mut vs, &state.2, &mut hooks,
                );
            }
        }

        let mut rt = AppRuntime::new(
            UpdatesUiTestApp {
                module: BuiltinSettingsModule::Updates,
            },
            Vec2::new(1280.0, 900.0),
        );
        let upd_mod = unbound_app::mix_key(ROOT_KEY, 0x09da_7e00);

        // 1. Downloading: Pause primary + Cancel secondary + standalone progress card + local package picker.
        rt.state_mut().0.updates.active_delta = Some(UpdateDeltaSummary {
            download_bytes: 12_000_000,
            full_package_bytes: 60_000_000,
            skipped_components: 10,
            is_incremental: true,
        });
        rt.state_mut().0.updates.phase = UpdatePhaseState::Downloading {
            target_version: "2.0.0".to_owned(),
            downloaded_bytes: 6_000_000,
            total_bytes: Some(12_000_000),
            bytes_per_sec: 1_500_000,
            progress_percent: Some(50),
            stage_detail: "Downloading delta package".to_owned(),
            active_mirror_name: Some("Mirror A".to_owned()),
        };
        rt.request_full_rebuild();
        let _ = rt.frame(0.0);
        assert!(
            rt.widget_rect(encode_action_key(super::KIND_UPDATE_PAUSE, 0))
                .is_some()
        );
        assert!(
            rt.widget_rect(encode_action_key(super::KIND_UPDATE_CANCEL, 0))
                .is_some()
        );
        assert!(
            rt.widget_rect(unbound_app::mix_key(upd_mod, 0x18))
                .is_some()
        );
        // 「从本地安装包更新」默认折叠：仅显示 SettingsExpander 头卡，内部控件隐藏。
        assert!(
            rt.widget_rect(super::SETTINGS_EXPANDER_LOCAL_PACKAGE_KEY)
                .is_some()
        );
        assert!(
            rt.widget_rect(super::SETTINGS_UPDATE_LOCAL_PACKAGE_PICKER_KEY)
                .is_none()
        );

        // 展开「从本地安装包更新」后渲染路径选择器、SHA-256 输入框与 ButtonSize::Md（32px）主按钮。
        rt.state_mut().0.updates.local_package_expanded = true;
        rt.request_full_rebuild();
        let _ = rt.frame(0.008);
        assert!(
            rt.widget_rect(super::SETTINGS_UPDATE_LOCAL_PACKAGE_PICKER_KEY)
                .is_some()
        );
        assert!(
            rt.widget_rect(super::SETTINGS_UPDATE_LOCAL_SHA256_INPUT_KEY)
                .is_some()
        );
        let install_btn_rect = rt
            .widget_rect(encode_action_key(
                super::KIND_UPDATE_INSTALL_LOCAL_PACKAGE,
                0,
            ))
            .expect("local package verify & install button rect");
        assert_eq!(
            install_btn_rect.size.y,
            unbound_widgets::ButtonSize::Md.height()
        );

        // 2. Paused: Resume primary + Cancel secondary + standalone progress card.
        rt.state_mut().0.updates.phase = UpdatePhaseState::Paused {
            target_version: "2.0.0".to_owned(),
            downloaded_bytes: 6_000_000,
            total_bytes: Some(12_000_000),
            progress_percent: Some(50),
            active_mirror_name: Some("Mirror A".to_owned()),
        };
        rt.request_full_rebuild();
        let _ = rt.frame(0.016);
        assert!(
            rt.widget_rect(encode_action_key(super::KIND_UPDATE_RESUME, 0))
                .is_some()
        );
        assert!(
            rt.widget_rect(encode_action_key(super::KIND_UPDATE_CANCEL, 0))
                .is_some()
        );
        assert!(
            rt.widget_rect(unbound_app::mix_key(upd_mod, 0x18))
                .is_some()
        );

        // 3. Failed (can_resume = true): Resume primary + Retry check secondary + AlertDesc InfoBar + auto-expanded manual download.
        rt.state_mut().0.updates.download_links = UpdateDownloadLinks {
            mirror_url: Some("https://mirror.example/app.zip".to_owned()),
            direct_url: Some(
                "https://github.com/org/repo/releases/download/v2.0.0/app.zip".to_owned(),
            ),
            release_page_url: Some("https://github.com/org/repo/releases/tag/v2.0.0".to_owned()),
        };
        rt.state_mut().0.updates.phase = UpdatePhaseState::Failed {
            summary: "Download failed".to_owned(),
            diagnostic_detail: Some("HTTP 502".to_owned()),
            is_network_related: true,
            can_resume: true,
            retry_count: 3,
            active_mirror_name: Some("Mirror A".to_owned()),
        };
        rt.request_full_rebuild();
        let _ = rt.frame(0.032);
        assert!(
            rt.widget_rect(encode_action_key(super::KIND_UPDATE_RESUME, 0))
                .is_some()
        );
        assert!(
            rt.widget_rect(encode_action_key(super::KIND_UPDATE_CHECK, 0))
                .is_some()
        );
        assert!(
            rt.widget_rect(unbound_app::mix_key(upd_mod, 0x1C))
                .is_some()
        );
        let open_net_rect = rt
            .widget_rect(encode_action_key(super::KIND_UPDATE_OPEN_NETWORK, 0))
            .expect("failed network settings button rect");
        assert_eq!(
            open_net_rect.size.y,
            unbound_widgets::ButtonSize::Md.height()
        );
        let failed_alert_rect = rt
            .widget_rect(unbound_app::mix_key(upd_mod, 0x1C))
            .expect("failed alert rect");
        let failed_net_card_rect = rt
            .widget_rect(unbound_app::mix_key(upd_mod, 0x1E))
            .expect("failed network settings card rect");
        assert!(
            (failed_net_card_rect.origin.y - failed_alert_rect.max().y - 3.0).abs() < 0.5,
            "Failed AlertDesc and network settings card must be stacked with 3px gap"
        );
        assert!(
            rt.widget_rect(super::SETTINGS_EXPANDER_MANUAL_DOWNLOAD_KEY)
                .is_some()
        );
        assert!(
            rt.widget_rect(encode_action_key(super::KIND_UPDATE_COPY_LINK, 0))
                .is_some()
        );
        assert!(
            rt.widget_rect(encode_action_key(super::KIND_UPDATE_OPEN_LINK, 2))
                .is_some()
        );

        // 4. ReadyToRestart + LocalUnverified renders warning AlertDesc.
        rt.state_mut().0.updates.staged_verification_level =
            UpdateVerificationLevel::LocalUnverified;
        rt.state_mut().0.updates.phase = UpdatePhaseState::ReadyToRestart {
            target_version: "2.0.0".to_owned(),
            requires_elevation: false,
        };
        rt.request_full_rebuild();
        let _ = rt.frame(0.048);
        assert!(
            rt.widget_rect(unbound_app::mix_key(upd_mod, 0x17))
                .is_some()
        );

        // 5. Network module renders Restore built-in presets button.
        let mut rt_net = AppRuntime::new(
            UpdatesUiTestApp {
                module: BuiltinSettingsModule::Network,
            },
            Vec2::new(1280.0, 900.0),
        );
        let _ = rt_net.frame(0.0);
        assert!(
            rt_net
                .widget_rect(encode_action_key(
                    super::KIND_NETWORK_RESTORE_BUILTIN_MIRRORS,
                    0
                ))
                .is_some()
        );
    }

    #[test]
    fn build_preview_card_passes_real_mode_backdrop_and_blur_without_solid_color_spoof() {
        let mut state = SettingsState::default();
        state.background.mode = BackgroundMode::FollowDesktop;
        state.appearance.backdrop = BackdropPreferenceKind::None;
        state.background.solid_color = 0xFF_00AA;
        let config = super::SettingsViewConfig::default();

        let desc = super::build_preview_card(&config, &state);
        assert_eq!(desc.background_mode, BackgroundMode::FollowDesktop);
        assert_eq!(desc.backdrop_kind, BackdropPreferenceKind::None);
        assert_eq!(desc.blur_strength, 0.0);

        state.background.mode = BackgroundMode::Slideshow;
        state.background.blur_strength = 0.75;
        let media_desc = super::build_preview_card(&config, &state);
        assert_eq!(media_desc.background_mode, BackgroundMode::Slideshow);
        assert!((media_desc.blur_strength - 0.75).abs() < 1e-6);
    }

    #[test]
    fn mirror_rules_render_as_compound_settings_expanders_with_zero_overlap_across_viewports() {
        use crate::state::{MirrorProbeStatus, MirrorRewriteMode, MirrorRuleView};
        use unbound_abi::Dim;
        use unbound_app::{
            AppContext, AppEvent, AppRuntime, Application, DirtyFlags, EventOutcome, ViewBuilder,
        };
        use unbound_math::Vec2;

        struct NetworkMirrorTestApp;
        impl Application for NetworkMirrorTestApp {
            type State = (SettingsState, SettingsViewState, SettingsRegistry);
            fn init(&mut self, _: &mut AppContext) -> Self::State {
                let mut state = SettingsState::default();
                state.network.mirror_rules = vec![
                    MirrorRuleView {
                        id: "builtin-gh-proxy".to_owned(),
                        name: "GitHub Public Mirror Acceleration Rule With Very Long Title For Narrow Layout Verification".to_owned(),
                        enabled: true,
                        source_hosts: vec![
                            "github.com".to_owned(),
                            "raw.githubusercontent.com".to_owned(),
                            "objects.githubusercontent.com".to_owned(),
                        ],
                        mode: MirrorRewriteMode::PrefixWrap,
                        target: "https://mirror-primary.example.invalid/proxy/".to_owned(),
                        priority: 10,
                        bypass_proxy: true,
                        fallback_to_origin: true,
                        builtin: true,
                        probe_status: MirrorProbeStatus::Failed {
                            reason: "HTTP 502 Bad Gateway upstream timeout after 15000ms".to_owned(),
                        },
                    },
                    MirrorRuleView {
                        id: "custom-mirror-2".to_owned(),
                        name: "Secondary Mirror".to_owned(),
                        enabled: false,
                        source_hosts: vec!["github.com".to_owned()],
                        mode: MirrorRewriteMode::HostReplace,
                        target: "https://mirror-secondary.example.invalid".to_owned(),
                        priority: 20,
                        bypass_proxy: false,
                        fallback_to_origin: true,
                        builtin: false,
                        probe_status: MirrorProbeStatus::Reachable { latency_ms: 145 },
                    },
                ];
                let mut view_state = SettingsViewState::new();
                view_state.active_module =
                    SettingsModuleId::Builtin(BuiltinSettingsModule::Network);
                let registry = SettingsRegistry::with_default_modules();
                (state, view_state, registry)
            }
            fn reduce(
                &mut self,
                _: &mut Self::State,
                _: AppEvent,
                _: &mut AppContext,
            ) -> EventOutcome {
                EventOutcome::new(DirtyFlags::NONE)
            }
            fn view(&mut self, state: &Self::State, ui: &mut ViewBuilder<'_>) {
                let mut hooks = super::NoopSettingsHooks;
                let mut vs = state.1.clone();
                super::render_settings_view(
                    ui,
                    0x9500_0001,
                    &super::SettingsViewConfig::default(),
                    &state.0,
                    &mut vs,
                    &state.2,
                    &mut hooks,
                );
            }
        }

        let mod_key = unbound_app::mix_key(0x9500_0001, 0x0e70_0100);
        let stable_id0 = super::mirror_rule_key_hash("builtin-gh-proxy");
        let row0_key = unbound_app::mix_key(mod_key, 0x400 + (stable_id0 & 0xFFFF_FFFF));
        let exp0_key = super::settings_mirror_rule_expander_key_for_id("builtin-gh-proxy");
        let exp1_key = super::settings_mirror_rule_expander_key_for_id("custom-mirror-2");

        for viewport in [
            Vec2::new(420.0, 720.0),
            Vec2::new(560.0, 720.0),
            Vec2::new(900.0, 720.0),
            Vec2::new(1920.0, 1080.0),
        ] {
            let mut rt = AppRuntime::new(NetworkMirrorTestApp, viewport);
            let _ = rt.frame(0.0);

            // 1. 折叠态：头卡存在、核心内联控件（徽标 + 测速 + 启用开关）存在且与文本列零重叠，子行未渲染。
            let hdr0_node = rt
                .world()
                .get(rt.world().find_key(exp0_key).unwrap())
                .unwrap();
            assert_eq!(hdr0_node.desc.min_height, Dim::px(68.0));
            let hdr0_rect = rt.widget_rect(exp0_key).unwrap();
            let text_col_rect = rt
                .widget_rect(unbound_app::mix_key(exp0_key, 0x5E77_0003))
                .unwrap();
            let right_box_rect = rt
                .widget_rect(unbound_app::mix_key(exp0_key, 0x5E77_0006))
                .unwrap();
            assert!(
                text_col_rect.origin.x + text_col_rect.size.x <= right_box_rect.origin.x + 0.5,
                "viewport {:?}: expander header text_col right ({}) must not overlap right controls left ({})",
                viewport,
                text_col_rect.origin.x + text_col_rect.size.x,
                right_box_rect.origin.x
            );
            let probe_rect = rt
                .widget_rect(encode_action_key(super::KIND_MIRROR_PROBE_ONE, 0))
                .expect("mirror probe button must exist in header");
            let switch_rect = rt
                .widget_rect(encode_action_key(super::KIND_MIRROR_TOGGLE_ENABLED, 0))
                .expect("mirror enabled switch must exist in header");
            assert!(
                probe_rect.origin.x + probe_rect.size.x <= switch_rect.origin.x + 0.5,
                "viewport {:?}: probe button right ({}) must not overlap switch left ({})",
                viewport,
                probe_rect.origin.x + probe_rect.size.x,
                switch_rect.origin.x
            );
            // 头卡核心控件（测速按钮 + 启用开关）须在卡片边界内且与文本列零重叠（水平并排或窄窗折行）。
            for (label, ctrl_rect) in [("probe", probe_rect), ("switch", switch_rect)] {
                let no_horiz_overlap =
                    text_col_rect.origin.x + text_col_rect.size.x <= ctrl_rect.origin.x + 0.5;
                let no_vert_overlap =
                    text_col_rect.origin.y + text_col_rect.size.y <= ctrl_rect.origin.y + 0.5;
                assert!(
                    no_horiz_overlap || no_vert_overlap,
                    "viewport {:?}: {} ({:?}) must not overlap text_col ({:?})",
                    viewport,
                    label,
                    ctrl_rect,
                    text_col_rect
                );
                assert!(
                    ctrl_rect.origin.x + ctrl_rect.size.x
                        <= hdr0_rect.origin.x + hdr0_rect.size.x + 0.5,
                    "viewport {:?}: {} right ({}) must fit inside header card ({})",
                    viewport,
                    label,
                    ctrl_rect.origin.x + ctrl_rect.size.x,
                    hdr0_rect.origin.x + hdr0_rect.size.x
                );
            }
            if viewport.x < 440.0 {
                // <640px 窄窗下头卡控件须响应式折行至文本列下方且与文本列纵向零重叠、水平不越界。
                let deferred_ctrl_rect = rt
                    .widget_rect(unbound_app::mix_key(exp0_key, 0x5E77_0008))
                    .expect("narrow viewport (<640px) must wrap header controls into deferred row");
                assert!(
                    text_col_rect.origin.y + text_col_rect.size.y
                        <= deferred_ctrl_rect.origin.y + 0.5,
                    "viewport {:?}: wrapped header controls top ({}) must not overlap text_col bottom ({})",
                    viewport,
                    deferred_ctrl_rect.origin.y,
                    text_col_rect.origin.y + text_col_rect.size.y
                );
                assert!(
                    deferred_ctrl_rect.origin.x + deferred_ctrl_rect.size.x
                        <= hdr0_rect.origin.x + hdr0_rect.size.x + 0.5,
                    "viewport {:?}: wrapped header controls right ({}) must fit inside header card ({})",
                    viewport,
                    deferred_ctrl_rect.origin.x + deferred_ctrl_rect.size.x,
                    hdr0_rect.origin.x + hdr0_rect.size.x
                );
            }
            assert!(
                rt.widget_rect(unbound_app::mix_key(row0_key, 0x2))
                    .is_some()
            );
            assert!(
                rt.widget_rect(encode_action_key(super::KIND_MIRROR_PROBE_ONE, 0))
                    .is_some()
            );
            assert!(
                rt.widget_rect(encode_action_key(super::KIND_MIRROR_TOGGLE_ENABLED, 0))
                    .is_some()
            );
            // 折叠态不渲染展开子行与子行内控件。
            assert!(
                rt.widget_rect(unbound_app::mix_key(row0_key, 0x10))
                    .is_none()
            );
            assert!(
                rt.widget_rect(super::settings_mirror_rule_mode_select_key_for_id(
                    "builtin-gh-proxy"
                ))
                .is_none()
            );

            // 相邻两条规则折叠卡组间距为 3px（SETTINGS_CARD_STACK_GAP）。
            let group_node = rt
                .world()
                .get(
                    rt.world()
                        .find_key(unbound_app::mix_key(mod_key, 0x30))
                        .unwrap(),
                )
                .unwrap();
            assert_eq!(group_node.desc.gap_row, 3.0);
            assert!(rt.widget_rect(exp1_key).is_some());

            // 2. 通过解码器切换规则 0 展开态并重绘，验证 5 条标准 50px / dx=59px / right=45px 子行。
            let (state, view_state, registry) = rt.state_mut();
            let decoded =
                super::SettingsActionDecoder::decode(exp0_key, state, view_state, registry);
            assert!(decoded.is_none());
            assert!(
                view_state
                    .is_section_expanded(&super::mirror_rule_section_key("builtin-gh-proxy", 0))
            );

            rt.request_full_rebuild();
            let _ = rt.frame(0.016);

            for sub_offset in [0x10u64, 0x11, 0x12, 0x13, 0x14, 0x15, 0x19, 0x1A, 0x1C] {
                let sub_key = unbound_app::mix_key(row0_key, sub_offset);
                let sub_node = rt
                    .world()
                    .get(
                        rt.world()
                            .find_key(sub_key)
                            .expect("expanded subrow must exist"),
                    )
                    .unwrap();
                assert_eq!(sub_node.desc.min_height, Dim::px(50.0));
                if viewport.x < 440.0 {
                    assert_eq!(sub_node.desc.padding.left, 16.0);
                    assert_eq!(sub_node.desc.padding.right, 16.0);
                } else {
                    assert_eq!(sub_node.desc.padding.left, 59.0);
                    assert_eq!(sub_node.desc.padding.right, 45.0);
                }
            }

            assert!(
                rt.widget_rect(super::settings_mirror_rule_name_input_key(
                    "builtin-gh-proxy"
                ))
                .is_some()
            );
            assert!(
                rt.widget_rect(super::settings_mirror_rule_hosts_input_key(
                    "builtin-gh-proxy"
                ))
                .is_some()
            );
            assert!(
                rt.widget_rect(super::settings_mirror_rule_mode_select_key_for_id(
                    "builtin-gh-proxy"
                ))
                .is_some()
            );
            assert!(
                rt.widget_rect(super::settings_mirror_rule_target_input_key(
                    "builtin-gh-proxy"
                ))
                .is_some()
            );
            assert!(
                rt.widget_rect(encode_action_key(super::KIND_MIRROR_TOGGLE_BYPASS, 0))
                    .is_some()
            );
            assert!(
                rt.widget_rect(encode_action_key(super::KIND_MIRROR_TOGGLE_FALLBACK, 0))
                    .is_some()
            );
            assert!(
                rt.widget_rect(encode_action_key(super::KIND_MIRROR_REMOVE, 0))
                    .is_some()
            );
        }
    }

    #[test]
    fn non_root_key_scope_path_picker_browse_clicks_decode_settings_actions() {
        use super::{
            BackgroundMode, SETTINGS_BG_PICTURE_PICKER_KEY,
            SETTINGS_UPDATE_LOCAL_PACKAGE_PICKER_KEY, SettingsActionDecoder, SettingsViewConfig,
            SettingsViewState, render_builtin_module_cards,
        };
        use crate::{BuiltinSettingsModule, SettingsEvent, SettingsRegistry, SettingsState};
        use unbound_app::{
            AppContext, AppEvent, AppRuntime, Application, DirtyFlags, EventOutcome, ViewBuilder,
        };
        use unbound_math::Vec2;
        use unbound_widgets::PathPickerDesc;

        struct ScopedSettingsState {
            settings: SettingsState,
            view_state: SettingsViewState,
            registry: SettingsRegistry,
            decoded: Vec<SettingsEvent>,
        }

        struct ScopedSettingsApp {
            module: BuiltinSettingsModule,
        }

        impl Application for ScopedSettingsApp {
            type State = ScopedSettingsState;

            fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
                let mut settings = SettingsState::default();
                settings.background.mode = BackgroundMode::Picture;
                settings.updates.local_package_expanded = true;
                ScopedSettingsState {
                    settings,
                    view_state: SettingsViewState::default(),
                    registry: SettingsRegistry::with_default_modules(),
                    decoded: Vec::new(),
                }
            }

            fn reduce(
                &mut self,
                state: &mut Self::State,
                event: AppEvent,
                ctx: &mut AppContext,
            ) -> EventOutcome {
                if let AppEvent::Click { node, .. } = event {
                    let bound = ctx.action::<SettingsEvent>(node);
                    let decoded = SettingsActionDecoder::decode(
                        node,
                        &state.settings,
                        &mut state.view_state,
                        &state.registry,
                    );
                    assert_eq!(
                        bound, decoded,
                        "bind_action and SettingsActionDecoder must agree"
                    );
                    if let Some(ev) = decoded {
                        state.decoded.push(ev);
                    }
                }
                EventOutcome::new(DirtyFlags::NONE)
            }

            fn view(&mut self, state: &Self::State, ui: &mut ViewBuilder<'_>) {
                let cfg = SettingsViewConfig::default();
                ui.scope("outer_settings_scope", |scoped| {
                    render_builtin_module_cards(
                        scoped,
                        0x5E77_0000,
                        self.module,
                        &cfg,
                        &state.settings,
                        &state.view_state,
                        &state.registry,
                    );
                });
            }
        }

        // 1. 背景模块图片路径选择器在非根 KeyScope 内渲染，点击浏览按钮应命中 SettingsActionDecoder。
        let mut bg_rt = AppRuntime::new(
            ScopedSettingsApp {
                module: BuiltinSettingsModule::Background,
            },
            Vec2::new(1000.0, 800.0),
        );
        let _ = bg_rt.frame(0.0);
        let bg_browse_key = PathPickerDesc::browse_key(SETTINGS_BG_PICTURE_PICKER_KEY);
        assert!(
            bg_rt.widget_rect(bg_browse_key).is_some(),
            "background picture browse button must mount at unscoped key"
        );
        let _ = bg_rt.dispatch(AppEvent::Click {
            node: bg_browse_key,
            pos: Vec2::ZERO,
            count: 1,
        });
        assert_eq!(
            bg_rt.state().decoded,
            vec![SettingsEvent::BrowsePictureRequested]
        );

        // 2. 更新模块本地安装包路径选择器在非根 KeyScope 内渲染，点击浏览按钮应命中 SettingsActionDecoder。
        let mut upd_rt = AppRuntime::new(
            ScopedSettingsApp {
                module: BuiltinSettingsModule::Updates,
            },
            Vec2::new(1000.0, 800.0),
        );
        let _ = upd_rt.frame(0.0);
        let upd_browse_key = PathPickerDesc::browse_key(SETTINGS_UPDATE_LOCAL_PACKAGE_PICKER_KEY);
        assert!(
            upd_rt.widget_rect(upd_browse_key).is_some(),
            "updates local package browse button must mount at unscoped key"
        );
        let _ = upd_rt.dispatch(AppEvent::Click {
            node: upd_browse_key,
            pos: Vec2::ZERO,
            count: 1,
        });
        assert_eq!(
            upd_rt.state().decoded,
            vec![SettingsEvent::UpdateBrowseLocalPackageRequested]
        );
    }

    #[test]
    fn dual_viewport_settings_path_picker_layout_and_clip_invariants() {
        use super::{
            BackgroundMode, SETTINGS_BG_PICTURE_PICKER_KEY, SETTINGS_BG_SLIDESHOW_PICKER_KEY,
            SETTINGS_BG_VIDEO_PICKER_KEY, SETTINGS_UPDATE_LOCAL_PACKAGE_PICKER_KEY,
            SettingsViewConfig, SettingsViewState, render_builtin_module_cards,
        };
        use crate::{BuiltinSettingsModule, SettingsRegistry, SettingsState};
        use unbound_abi::{Dim, RawNodeDesc};
        use unbound_app::testing::check_headless_layout_invariants;
        use unbound_app::{
            AppContext, AppEvent, AppRuntime, Application, DirtyFlags, EventOutcome, ViewBuilder,
        };
        use unbound_math::Vec2;
        use unbound_widgets::{PATH_PICKER_BROWSE_BUTTON_WIDTH, PathPickerDesc};

        struct DualViewportSettingsState {
            settings: SettingsState,
            view_state: SettingsViewState,
            registry: SettingsRegistry,
        }

        struct DualViewportSettingsApp {
            module: BuiltinSettingsModule,
            bg_mode: BackgroundMode,
        }

        impl Application for DualViewportSettingsApp {
            type State = DualViewportSettingsState;

            fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
                let mut settings = SettingsState::default();
                settings.background.mode = self.bg_mode;
                settings.background.picture_path = Some(
                    concat!(
                        "C:/Users/Administrator/Pictures/Wallpapers/UltraWide/2026/",
                        "fluent-2-acrylic-hero-4k-final-v3.png",
                    )
                    .to_owned(),
                );
                settings.background.slideshow_folder = Some(
                    concat!(
                        "C:/Users/Administrator/Pictures/Wallpapers/Collections/",
                        "Desktop-UltraWide-Seasonal-Archive",
                    )
                    .to_owned(),
                );
                settings.background.video_path = Some(
                    concat!(
                        "C:/Users/Administrator/Videos/LiveWallpapers/4K60/",
                        "ambient-aurora-loop-master.mp4",
                    )
                    .to_owned(),
                );
                settings.updates.local_package_expanded = true;
                settings.updates.local_package_path = concat!(
                    "C:/Users/Administrator/Downloads/UnboundInstaller/Releases/",
                    "unbound-ui-2.4.0-x86_64-pc-windows-msvc-offline.tar.gz",
                )
                .to_owned();
                DualViewportSettingsState {
                    settings,
                    view_state: SettingsViewState::default(),
                    registry: SettingsRegistry::with_default_modules(),
                }
            }

            fn reduce(
                &mut self,
                _state: &mut Self::State,
                _event: AppEvent,
                _ctx: &mut AppContext,
            ) -> EventOutcome {
                EventOutcome::new(DirtyFlags::NONE)
            }

            fn view(&mut self, state: &Self::State, ui: &mut ViewBuilder<'_>) {
                let cfg = SettingsViewConfig::default();
                let mut col_desc = RawNodeDesc::container()
                    .column()
                    .width(Dim::percent(100.0))
                    .gap(12.0);
                col_desc.min_width = Dim::px(0.0);
                ui.container(0x5E77_1570, col_desc, |col| {
                    render_builtin_module_cards(
                        col,
                        0x5E77_0000,
                        self.module,
                        &cfg,
                        &state.settings,
                        &state.view_state,
                        &state.registry,
                    );
                });
            }
        }

        let cases = [
            (
                BuiltinSettingsModule::Background,
                BackgroundMode::Picture,
                SETTINGS_BG_PICTURE_PICKER_KEY,
                "background picture",
            ),
            (
                BuiltinSettingsModule::Background,
                BackgroundMode::Slideshow,
                SETTINGS_BG_SLIDESHOW_PICKER_KEY,
                "background slideshow",
            ),
            (
                BuiltinSettingsModule::Background,
                BackgroundMode::Video,
                SETTINGS_BG_VIDEO_PICKER_KEY,
                "background video",
            ),
            (
                BuiltinSettingsModule::Updates,
                BackgroundMode::Picture,
                SETTINGS_UPDATE_LOCAL_PACKAGE_PICKER_KEY,
                "updates local package",
            ),
        ];

        for viewport in [Vec2::new(640.0, 900.0), Vec2::new(1280.0, 900.0)] {
            for (module, bg_mode, picker_key, label) in cases {
                let mut rt = AppRuntime::new(DualViewportSettingsApp { module, bg_mode }, viewport);
                // 运行两帧以完成 PathPicker 宽窄态布局回写与文本裁剪节点提交。
                let _ = rt.frame(0.0);
                let _ = rt.frame(1.0 / 60.0);

                let report = check_headless_layout_invariants(&rt);
                report.assert_ok();
                assert!(
                    report.checked_cards > 0,
                    "{label} at {}px must check at least one settings card",
                    viewport.x
                );
                assert!(
                    report.checked_text_inputs > 0,
                    "{label} at {}px must check at least one text input for glyph clipping",
                    viewport.x
                );

                let picker_rect = rt
                    .widget_rect(picker_key)
                    .unwrap_or_else(|| panic!("{label} picker rect missing at {}px", viewport.x));
                let input_rect = rt
                    .widget_rect(PathPickerDesc::input_key(picker_key))
                    .unwrap_or_else(|| panic!("{label} input rect missing at {}px", viewport.x));
                let browse_rect = rt
                    .widget_rect(PathPickerDesc::browse_key(picker_key))
                    .unwrap_or_else(|| panic!("{label} browse rect missing at {}px", viewport.x));

                assert!(
                    input_rect.size.x > 0.0 && browse_rect.size.x > 0.0,
                    "{label} at {}px must lay out non-zero input and browse rects",
                    viewport.x
                );
                assert!(
                    browse_rect.max().x <= viewport.x + 1.0,
                    "{label} browse button overflows {}px viewport: right={}",
                    viewport.x,
                    browse_rect.max().x
                );
                assert!(
                    input_rect.max().x <= browse_rect.origin.x + 1.0,
                    "{label} input overlaps browse button at {}px",
                    viewport.x
                );
                assert!(
                    (picker_rect.max().x - browse_rect.max().x).abs() <= 1.0,
                    "{label} browse button right edge must align with full-width picker at {}px",
                    viewport.x
                );
                if viewport.x >= 1200.0 {
                    assert!(
                        browse_rect.size.x > PATH_PICKER_BROWSE_BUTTON_WIDTH,
                        "{label} at {}px must activate ADR-0095 wide browse button (got {}px)",
                        viewport.x,
                        browse_rect.size.x
                    );
                }
            }
        }
    }

    #[test]
    fn settings_view_config_strings_override_takes_effect_in_render() {
        use super::{SettingsViewConfig, render_settings_view};
        use crate::{NoopSettingsHooks, SettingsRegistry, SettingsState, SettingsViewState};
        use unbound_app::{
            AppContext, AppEvent, AppRuntime, Application, DirtyFlags, EventOutcome, ViewBuilder,
        };
        use unbound_math::Vec2;

        const CUSTOM_STRINGS: SettingsStrings = SettingsStrings {
            settings_title: "Preferences",
            search_placeholder: "Search preferences",
            theme_label: "Custom theme label",
            ..SettingsStrings::EN
        };

        let default_cfg = SettingsViewConfig::new(Locale::JaJp);
        assert_eq!(
            default_cfg.resolved_strings().settings_title,
            SettingsStrings::JA.settings_title
        );

        let override_cfg =
            SettingsViewConfig::new(Locale::JaJp).with_strings_override(&CUSTOM_STRINGS);
        assert_eq!(
            override_cfg.resolved_strings().settings_title,
            "Preferences"
        );
        assert_eq!(
            override_cfg.resolved_strings().theme_label,
            "Custom theme label"
        );

        struct OverrideTestState {
            state: SettingsState,
            view_state: SettingsViewState,
            registry: SettingsRegistry,
        }

        struct OverrideTestApp;

        impl Application for OverrideTestApp {
            type State = OverrideTestState;

            fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
                OverrideTestState {
                    state: SettingsState::default(),
                    view_state: SettingsViewState::default(),
                    registry: SettingsRegistry::with_default_modules(),
                }
            }

            fn reduce(
                &mut self,
                _state: &mut Self::State,
                _event: AppEvent,
                _ctx: &mut AppContext,
            ) -> EventOutcome {
                EventOutcome::new(DirtyFlags::NONE)
            }

            fn view(&mut self, state: &Self::State, view: &mut ViewBuilder<'_>) {
                let cfg =
                    SettingsViewConfig::new(Locale::JaJp).with_strings_override(&CUSTOM_STRINGS);
                let mut view_state = state.view_state.clone();
                let mut hooks = NoopSettingsHooks;
                let _ = render_settings_view(
                    view,
                    0x5E77_1561,
                    &cfg,
                    &state.state,
                    &mut view_state,
                    &state.registry,
                    &mut hooks,
                );
            }
        }

        let mut rt = AppRuntime::new(OverrideTestApp, Vec2::new(1100.0, 800.0));
        let _ = rt.frame(0.0);
        assert!(
            rt.semantics().contains_text("Preferences"),
            "expected overridden settings_title in rendered semantics tree"
        );
        assert!(
            rt.semantics().contains_text("Custom theme label"),
            "expected overridden theme_label in rendered semantics tree"
        );
    }

    #[test]
    fn composite_full_page_search_badge_and_dropdown_decode_not_truncated() {
        use super::{
            DEFAULT_SETTINGS_MAX_SEARCH_RESULTS, SETTINGS_SEARCH_DROPDOWN_KEY,
            SettingsActionDecoder, SettingsSearchResultMode, SettingsViewConfig,
            render_settings_view,
        };
        use crate::{
            BuiltinSettingsModule, LocalizedText, NoopSettingsHooks, SettingsModuleDescriptor,
            SettingsRegistry, SettingsSearchIndex, SettingsState, SettingsViewState,
        };
        use unbound_app::{
            AppContext, AppEvent, AppRuntime, Application, DirtyFlags, EventOutcome, ViewBuilder,
        };
        use unbound_icons::FluentIcon;
        use unbound_math::Vec2;
        use unbound_widgets::input_dropdown_row_node;

        // 构造纯复合模块注册表（各复合模块自身 items 为空，依赖动态聚合内置模块设置项）
        let mut registry = SettingsRegistry::empty();
        registry.register_module(SettingsModuleDescriptor::composite(
            "visuals",
            vec![
                BuiltinSettingsModule::Appearance,
                BuiltinSettingsModule::Background,
                BuiltinSettingsModule::Display,
            ],
            LocalizedText::new("Visuals"),
            LocalizedText::new("Appearance, background and display"),
            FluentIcon::Settings,
        ));
        registry.register_module(SettingsModuleDescriptor::composite(
            "system",
            vec![
                BuiltinSettingsModule::Language,
                BuiltinSettingsModule::Network,
                BuiltinSettingsModule::Updates,
            ],
            LocalizedText::new("System"),
            LocalizedText::new("Language, network and updates"),
            FluentIcon::Settings,
        ));
        assert_eq!(
            registry
                .modules()
                .iter()
                .map(|m| m.items.len())
                .sum::<usize>(),
            0,
            "composite modules should have empty direct items list"
        );

        let query = "a";
        let all_hits = SettingsSearchIndex::search(&registry, query, Locale::EnUs, usize::MAX);
        assert!(
            all_hits.len() > DEFAULT_SETTINGS_MAX_SEARCH_RESULTS,
            "expected composite search hits ({}) to exceed default dropdown cap ({})",
            all_hits.len(),
            DEFAULT_SETTINGS_MAX_SEARCH_RESULTS
        );

        struct CompositeSearchState {
            state: SettingsState,
            view_state: SettingsViewState,
            registry: SettingsRegistry,
        }

        struct CompositeSearchApp {
            registry: SettingsRegistry,
            query: String,
        }

        impl Application for CompositeSearchApp {
            type State = CompositeSearchState;

            fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
                let view_state = SettingsViewState {
                    search_query: self.query.clone(),
                    ..SettingsViewState::default()
                };
                CompositeSearchState {
                    state: SettingsState::default(),
                    view_state,
                    registry: self.registry.clone(),
                }
            }

            fn reduce(
                &mut self,
                _state: &mut Self::State,
                _event: AppEvent,
                _ctx: &mut AppContext,
            ) -> EventOutcome {
                EventOutcome::new(DirtyFlags::NONE)
            }

            fn view(&mut self, state: &Self::State, view: &mut ViewBuilder<'_>) {
                let cfg = SettingsViewConfig::new(Locale::EnUs)
                    .with_search_result_mode(SettingsSearchResultMode::DropdownAndFullPage)
                    .with_max_search_results(4);
                let mut view_state = state.view_state.clone();
                let mut hooks = NoopSettingsHooks;
                let _ = render_settings_view(
                    view,
                    0x5E77_1572,
                    &cfg,
                    &state.state,
                    &mut view_state,
                    &state.registry,
                    &mut hooks,
                );
            }
        }

        let mut rt = AppRuntime::new(
            CompositeSearchApp {
                registry: registry.clone(),
                query: query.to_owned(),
            },
            Vec2::new(1200.0, 900.0),
        );
        let _ = rt.frame(0.0);

        let expected_summary = format!("\"{query}\" · {}", all_hits.len());
        assert!(
            rt.semantics().contains_text(&expected_summary),
            "expected full-page search summary `{expected_summary}` without truncation"
        );
        let expected_badge = all_hits.len().to_string();
        assert!(
            rt.semantics().contains_text(&expected_badge),
            "expected sidebar hit badge `{expected_badge}` without truncation"
        );

        // 验证下拉点击解码对超过 DEFAULT_SETTINGS_MAX_SEARCH_RESULTS 索引的条目仍能正确命中
        let deep_idx = all_hits.len() - 1;
        assert!(deep_idx >= DEFAULT_SETTINGS_MAX_SEARCH_RESULTS);
        let mut decode_view_state = SettingsViewState {
            search_query: query.to_owned(),
            ..SettingsViewState::default()
        };
        let ev = SettingsActionDecoder::decode_with_locale(
            input_dropdown_row_node(SETTINGS_SEARCH_DROPDOWN_KEY, deep_idx),
            &SettingsState::default(),
            &mut decode_view_state,
            &registry,
            Locale::EnUs,
        );
        assert_eq!(
            ev,
            Some(SettingsEvent::ModuleNavigated {
                module_id: all_hits[deep_idx].module_id.clone(),
                subpage_id: all_hits[deep_idx].subpage_id.clone(),
            })
        );
    }

    #[test]
    fn composite_appearance_and_background_dual_hex_inputs_do_not_clobber_each_other() {
        use super::{
            KIND_ACCENT_HEX_APPLY, KIND_BG_SOLID_HEX_APPLY, SETTINGS_ACCENT_HEX_INPUT_KEY,
            SETTINGS_BG_HEX_INPUT_KEY, SettingsActionDecoder, encode_action_key,
        };
        use crate::{
            AccentMode, BuiltinSettingsModule, LocalizedText, SettingsModuleDescriptor,
            SettingsModuleId, SettingsRegistry, SettingsState, SettingsViewState,
        };
        use unbound_app::AppContext;
        use unbound_icons::FluentIcon;
        use unbound_math::Vec2;
        use unbound_theme::BackgroundMode;

        let mut registry = SettingsRegistry::empty();
        let composite_id = SettingsModuleId::Custom("personalization".to_owned());
        registry.register_module(SettingsModuleDescriptor::composite(
            "personalization",
            vec![
                BuiltinSettingsModule::Appearance,
                BuiltinSettingsModule::Background,
            ],
            LocalizedText::new("Personalization"),
            LocalizedText::new("Appearance and background"),
            FluentIcon::Settings,
        ));

        let mut state = SettingsState::default();
        state.background.mode = BackgroundMode::SolidColor;
        let mut view_state = SettingsViewState {
            active_module: composite_id,
            ..SettingsViewState::default()
        };

        let ctx = AppContext::new(Vec2::new(1280.0, 800.0));
        // 第 1 帧：强调色为 #0078D4，用户输入背景纯色 #112233
        ctx.set_text_input_value(SETTINGS_ACCENT_HEX_INPUT_KEY, "#0078D4");
        ctx.set_text_input_value(SETTINGS_BG_HEX_INPUT_KEY, "#112233");
        SettingsActionDecoder::sync_text_inputs(&ctx, &mut view_state, &registry);
        assert_eq!(view_state.hex_input, "#0078D4");
        assert_eq!(view_state.bg_hex_input, "#112233");

        // 第 2 帧：用户再次修改背景纯色为 #445566，强调色输入框保持不变
        ctx.set_text_input_value(SETTINGS_BG_HEX_INPUT_KEY, "#445566");
        SettingsActionDecoder::sync_text_inputs(&ctx, &mut view_state, &registry);
        assert_eq!(view_state.hex_input, "#0078D4");
        assert_eq!(view_state.bg_hex_input, "#445566");

        // 第 3 帧：用户点击背景“应用”按钮，sync_text_inputs 后 decode 必须应用 #445566 而非强调色
        SettingsActionDecoder::sync_text_inputs(&ctx, &mut view_state, &registry);
        let bg_ev = SettingsActionDecoder::decode(
            encode_action_key(KIND_BG_SOLID_HEX_APPLY, 0),
            &state,
            &mut view_state,
            &registry,
        );
        match bg_ev {
            Some(SettingsEvent::BackgroundChanged(bg)) => {
                assert_eq!(bg.mode, BackgroundMode::SolidColor);
                assert_eq!(bg.solid_color, 0x44_5566);
            }
            other => panic!("expected BackgroundChanged(#445566), got {other:?}"),
        }
        assert_eq!(view_state.hex_input, "#0078D4");
        assert_eq!(view_state.bg_hex_input, "#445566");

        // 同步验证点击强调色“应用”按钮只读取 hex_input，且不覆写 bg_hex_input
        let accent_ev = SettingsActionDecoder::decode(
            encode_action_key(KIND_ACCENT_HEX_APPLY, 0),
            &state,
            &mut view_state,
            &registry,
        );
        assert_eq!(
            accent_ev,
            Some(SettingsEvent::AccentModeChanged(AccentMode::Custom(
                0x00_78D4
            )))
        );
        assert_eq!(view_state.bg_hex_input, "#445566");
    }
}
