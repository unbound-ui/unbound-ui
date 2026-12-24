//! 设置视图确定性动作键、预设档位与颜色十六进制解析工具。

use unbound_app::settings::select_option_key;
use unbound_app::{const_fnv1a_hash, mix_key};
use unbound_gpu::PresentSyncMode;
use unbound_math::Color;
use unbound_platform::{FrameRateCap, InteractiveFrameRateCap};
use unbound_theme::{
    AccentBrand, DateFormatPreference, DateTimeRegionPolicy, TimeClockPreference,
    TimeSecondsPreference,
};

use crate::module::BuiltinSettingsModule;

/// 确定性动作键高 16 位魔数标记，避免与业务应用自定义节点键碰撞。
pub(crate) const ACTION_TAG_MASK: u64 = 0xFFFF_0000_0000_0000;
pub(crate) const ACTION_TAG: u64 = 0x5E77_0000_0000_0000;

/// 动作分类码（位于高 32 位的低 16 位）。
pub(crate) const KIND_NAV_MODULE: u16 = 0x0001;
pub(crate) const KIND_SEARCH_HIT: u16 = 0x0002;
pub(crate) const KIND_NAV_BACK: u16 = 0x0003;
pub(crate) const KIND_COMPOSITE_BUILTIN_DRILL_IN: u16 = 0x0004;
pub(crate) const KIND_THEME_PREF: u16 = 0x0010;
pub(crate) const KIND_BACKDROP: u16 = 0x0012;
pub(crate) const KIND_SURFACE_STYLE: u16 = 0x0019;
pub(crate) const KIND_ACCENT_SYSTEM: u16 = 0x0013;
pub(crate) const KIND_ACCENT_BRAND: u16 = 0x0014;
pub(crate) const KIND_ACCENT_PALETTE: u16 = 0x0015;
pub(crate) const KIND_ACCENT_RECENT: u16 = 0x0016;
pub(crate) const KIND_ACCENT_HEX_APPLY: u16 = 0x0017;
pub(crate) const KIND_TITLE_BAR_ACCENT: u16 = 0x0018;
pub(crate) const KIND_BG_MODE: u16 = 0x0020;
pub(crate) const KIND_BG_BROWSE_PICTURE: u16 = 0x0021;
pub(crate) const KIND_BG_RECENT_PICTURE: u16 = 0x0022;
pub(crate) const KIND_BG_FIT: u16 = 0x0023;
pub(crate) const KIND_BG_OPACITY_PRESET: u16 = 0x0024;
pub(crate) const KIND_BG_SCRIM_PRESET: u16 = 0x0025;
pub(crate) const KIND_BG_SOLID_PALETTE: u16 = 0x0026;
pub(crate) const KIND_BG_SOLID_HEX_APPLY: u16 = 0x0027;
pub(crate) const KIND_BG_BROWSE_FOLDER: u16 = 0x0028;
pub(crate) const KIND_BG_SLIDESHOW_INTERVAL: u16 = 0x0029;
pub(crate) const KIND_BG_SLIDESHOW_SHUFFLE: u16 = 0x002A;
pub(crate) const KIND_BG_BROWSE_VIDEO: u16 = 0x002B;
pub(crate) const KIND_BG_BLUR_PRESET: u16 = 0x002C;
pub(crate) const KIND_BG_LIVE_MOTION_SYNC_ACCENT: u16 = 0x002D;
pub(crate) const KIND_BG_LIVE_MOTION_ROTATE_3D: u16 = 0x002E;
pub(crate) const KIND_BG_LIVE_MOTION_SLOW_UNFOCUSED: u16 = 0x002F;
pub(crate) const KIND_UI_SCALE_STEP: u16 = 0x0030;
pub(crate) const KIND_UI_SCALE_PRESET: u16 = 0x0031;
pub(crate) const KIND_UI_FONT_PRESET: u16 = 0x0032;
pub(crate) const KIND_MONO_FONT_PRESET: u16 = 0x0033;
pub(crate) const KIND_FONT_SCALE_PRESET: u16 = 0x0034;
pub(crate) const KIND_LOW_LATENCY_INTERACTION: u16 = 0x0035;
pub(crate) const KIND_BG_SOLID_PICKER_TOGGLE: u16 = 0x0036;
pub(crate) const KIND_BG_LM_PICKER_TOGGLE: u16 = 0x0037;
pub(crate) const KIND_BG_LM_PALETTE: u16 = 0x0038;
pub(crate) const KIND_BG_LM_HEX_APPLY: u16 = 0x0039;
pub(crate) const KIND_LOCALE_SELECT: u16 = 0x0040;
pub(crate) const KIND_ANIM_SPEED_PRESET: u16 = 0x0050;
pub(crate) const KIND_REDUCED_MOTION: u16 = 0x0051;
pub(crate) const KIND_ANIMATIONS_MASTER: u16 = 0x0052;
pub(crate) const KIND_MOTION_CATEGORY_TOGGLE: u16 = 0x0053;
pub(crate) const KIND_RESET_MODULE: u16 = 0x0060;
pub(crate) const KIND_RESET_ALL: u16 = 0x0061;
pub(crate) const KIND_INPUT_FIELD: u16 = 0x0070;
pub(crate) const KIND_UPDATE_CHECK: u16 = 0x0080;
pub(crate) const KIND_UPDATE_DOWNLOAD: u16 = 0x0081;
pub(crate) const KIND_UPDATE_CANCEL: u16 = 0x0082;
pub(crate) const KIND_UPDATE_RESTART: u16 = 0x0083;
pub(crate) const KIND_UPDATE_AUTO_CHECK: u16 = 0x0084;
pub(crate) const KIND_UPDATE_APPLY_ON_EXIT: u16 = 0x0085;
pub(crate) const KIND_UPDATE_OPEN_NETWORK: u16 = 0x0086;
pub(crate) const KIND_UPDATE_PAUSE: u16 = 0x0087;
pub(crate) const KIND_UPDATE_RESUME: u16 = 0x0088;
pub(crate) const KIND_UPDATE_COPY_LINK: u16 = 0x0089;
pub(crate) const KIND_UPDATE_OPEN_LINK: u16 = 0x008A;
pub(crate) const KIND_UPDATE_INSTALL_LOCAL_PACKAGE: u16 = 0x008B;
pub(crate) const KIND_UPDATE_AUTO_DOWNLOAD: u16 = 0x008C;
pub(crate) const KIND_NETWORK_SAVE: u16 = 0x0090;
pub(crate) const KIND_NETWORK_DISCARD: u16 = 0x0091;
pub(crate) const KIND_NETWORK_IMPORT: u16 = 0x0092;
pub(crate) const KIND_NETWORK_EXPORT: u16 = 0x0093;
pub(crate) const KIND_NETWORK_DETECT_PROXY: u16 = 0x0094;
pub(crate) const KIND_NETWORK_TEST_CONN: u16 = 0x0095;
pub(crate) const KIND_NETWORK_PROBE_ALL: u16 = 0x0096;
pub(crate) const KIND_NETWORK_SORT_LATENCY: u16 = 0x0097;
pub(crate) const KIND_NETWORK_ADD_SKELETON: u16 = 0x0098;
pub(crate) const KIND_NETWORK_APPLY_PROXY_TEXT: u16 = 0x0099;
pub(crate) const KIND_NETWORK_RESTORE_BUILTIN_MIRRORS: u16 = 0x009A;
pub(crate) const KIND_MIRROR_TOGGLE_ENABLED: u16 = 0x00A0;
pub(crate) const KIND_MIRROR_TOGGLE_MODE: u16 = 0x00A1;
pub(crate) const KIND_MIRROR_TOGGLE_BYPASS: u16 = 0x00A4;
pub(crate) const KIND_MIRROR_TOGGLE_FALLBACK: u16 = 0x00A5;
pub(crate) const KIND_MIRROR_PROBE_ONE: u16 = 0x00A6;
pub(crate) const KIND_MIRROR_REMOVE: u16 = 0x00A7;
pub(crate) const KIND_MIRROR_TOGGLE_EXPANDED: u16 = 0x00A8;
pub(crate) const KIND_MIRROR_UNDO_REMOVE: u16 = 0x00A9;
pub(crate) const KIND_MIRROR_RULE_NAME_INPUT: u16 = 0x00AA;
pub(crate) const KIND_MIRROR_RULE_HOSTS_INPUT: u16 = 0x00AB;
pub(crate) const KIND_MIRROR_RULE_TARGET_INPUT: u16 = 0x00AC;
pub(crate) const KIND_MIRROR_TOGGLE_EXPANDED_ID: u16 = 0x00AD;
pub(crate) const KIND_MIRROR_RULE_MODE_SELECT_ID: u16 = 0x00AE;
pub(crate) const KIND_PROMPT_DECISION_CLEAR_ONE: u16 = 0x00B0;
pub(crate) const KIND_PROMPT_DECISION_CLEAR_ALL: u16 = 0x00B1;
pub(crate) const KIND_DEVTOOLS_OPEN: u16 = 0x00B2;
pub(crate) const KIND_INSTALL_ARTIFACT_REFRESH: u16 = 0x00C0;
pub(crate) const KIND_INSTALL_ARTIFACT_TOGGLE: u16 = 0x00C1;
pub(crate) const KIND_INSTALL_ARTIFACT_REPAIR: u16 = 0x00C2;
pub(crate) const KIND_INSTALL_ARTIFACT_APPLY_BATCH: u16 = 0x00C3;
pub(crate) const KIND_INSTALL_ARTIFACT_DISCARD_PENDING: u16 = 0x00C4;
pub(crate) const KIND_DECLARATIVE_TOGGLE: u16 = 0x00D0;
pub(crate) const KIND_DECLARATIVE_RESET_ITEM: u16 = 0x00D1;
pub(crate) const KIND_DECLARATIVE_NUMBER_DEC: u16 = 0x00D2;
pub(crate) const KIND_DECLARATIVE_NUMBER_INC: u16 = 0x00D3;
pub(crate) const KIND_DECLARATIVE_EXPANDER: u16 = 0x00D4;
pub(crate) const KIND_DECLARATIVE_CONTROL: u16 = 0x00D5;
pub(crate) const KIND_DECLARATIVE_ACTION: u16 = 0x00D6;
pub(crate) const KIND_PAGE_FOOTER_ACTION: u16 = 0x00E0;
pub(crate) const KIND_SOFT_RESTART: u16 = 0x00E1;
pub(crate) const KIND_MODAL_ACTION: u16 = 0x00E2;
/// 清空全部最近使用强调色。
pub(crate) const KIND_ACCENT_RECENT_CLEAR: u16 = 0x001B;
/// 删除单条最近使用背景图片（payload 为列表索引）。
pub(crate) const KIND_BG_RECENT_PICTURE_REMOVE: u16 = 0x003A;
/// 清空全部最近使用背景图片。
pub(crate) const KIND_BG_RECENT_PICTURE_CLEAR: u16 = 0x003B;
/// 幻灯片模式预览下一张。
pub(crate) const KIND_BG_SLIDESHOW_NEXT: u16 = 0x003C;
/// 清除全局搜索框查询（空结果态 CTA）。
pub(crate) const KIND_SEARCH_CLEAR: u16 = 0x003D;
/// 快捷键单条键位解绑。
pub(crate) const KIND_SHORTCUT_UNBIND_ONE: u16 = 0x00F0;
/// 快捷键单命令恢复默认。
pub(crate) const KIND_SHORTCUT_RESET_ONE: u16 = 0x00F1;
/// 打开快捷键 JSON 导入弹窗。
pub(crate) const KIND_SHORTCUT_IMPORT_OPEN: u16 = 0x00F2;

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
pub(crate) const CORNER_PREVIEW_STACK_BREAKPOINT: f32 = 640.0;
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
/// 固定标签宽度滑块（`100.0..=280.0dp`，步进 `10dp`）确定性节点键。
pub const SETTINGS_SLIDER_TAB_FIXED_WIDTH_KEY: u64 = encode_action_key(KIND_INPUT_FIELD, 21);
/// 纯色背景拾色器（SV 色谱 + 色相条）确定性节点键。
pub const SETTINGS_BG_SOLID_COLOR_PICKER_KEY: u64 = encode_action_key(KIND_INPUT_FIELD, 22);
/// 实时动效自定义主色拾色器（SV 色谱 + 色相条）确定性节点键。
pub const SETTINGS_BG_LM_COLOR_PICKER_KEY: u64 = encode_action_key(KIND_INPUT_FIELD, 23);
/// 实时动效自定义主色 Hex 输入框确定性节点键。
pub const SETTINGS_BG_LM_HEX_INPUT_KEY: u64 = encode_action_key(KIND_INPUT_FIELD, 24);
/// 实时动效画面密度连续滑块（`0.4..=3.0`，步进 `0.1`）确定性节点键。
pub const SETTINGS_SLIDER_BG_LIVE_MOTION_DENSITY_KEY: u64 = encode_action_key(KIND_INPUT_FIELD, 25);
/// 实时动效动效速率连续滑块（`0.25..=2.5`，步进 `0.05`）确定性节点键。
pub const SETTINGS_SLIDER_BG_LIVE_MOTION_SPEED_KEY: u64 = encode_action_key(KIND_INPUT_FIELD, 26);
/// 背景内容不透明度连续滑块（`0.0..=1.0`，步进 `0.01`）确定性节点键。
pub const SETTINGS_SLIDER_BG_OPACITY_KEY: u64 = encode_action_key(KIND_INPUT_FIELD, 27);
/// 自定义媒体背景模糊强度连续滑块（`0.0..=1.0`，步进 `0.01`）确定性节点键。
pub const SETTINGS_SLIDER_BG_BLUR_KEY: u64 = encode_action_key(KIND_INPUT_FIELD, 28);
/// 前景可读性薄纱强度连续滑块（`0.0..=1.0`，步进 `0.01`）确定性节点键。
pub const SETTINGS_SLIDER_BG_SCRIM_KEY: u64 = encode_action_key(KIND_INPUT_FIELD, 29);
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
pub(crate) const KIND_SELECT_DROPDOWN: u16 = 0x0071;
pub(crate) const KIND_EXPANDER_TOGGLE: u16 = 0x0072;

/// 内置设置静态长度下拉选择框（`Select`）的单一编译期穷举枚举。
///
/// 新增静态/已知长度内置下拉框时必须在此处追加变体，并在 [`Self::ALL`]、[`Self::action_key`]、
/// [`Self::option_count`] 与 [`Self::from_action_key`] 中补齐映射，否则编译器直接拒绝编译。
/// [`crate::view::SettingsActionDecoder::decode_select_option`] 应统一通过本枚举完成穷举分发，
/// 动态长度下拉（`locale`、`mirror_preset`、`download_threads`）保留显式参数化分支，不强行塞入本枚举。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum BuiltinSelect {
    /// 应用主题下拉选择框（保留历史兼容解码）。
    Theme,
    /// 窗口后景材质下拉选择框。
    Backdrop,
    /// 强调色模式（跟随系统/手动）下拉选择框。
    AccentMode,
    /// 背景模式下拉选择框。
    BgMode,
    /// 背景图片契合方式下拉选择框。
    BgFit,
    /// 背景不透明度下拉选择框。
    BgOpacity,
    /// 前景可读性薄纱下拉选择框。
    BgScrim,
    /// 幻灯片切换频率下拉选择框。
    SlideshowInterval,
    /// 界面缩放下拉选择框。
    UiScale,
    /// 界面字体族下拉选择框。
    UiFont,
    /// 等宽字体族下拉选择框。
    MonoFont,
    /// 文字缩放下拉选择框。
    FontScale,
    /// 动画速度下拉选择框。
    AnimSpeed,
    /// 减弱动态效果下拉选择框。
    ReducedMotion,
    /// 网络档案来源下拉选择框。
    NetworkProfile,
    /// 代理模式下拉选择框。
    ProxyMode,
    /// 手动代理协议下拉选择框。
    ProxyProtocol,
    /// 网络请求超时下拉选择框。
    NetworkTimeout,
    /// 应用更新发布通道下拉选择框。
    UpdateChannel,
    /// 表面材质风格下拉选择框。
    SurfaceStyle,
    /// 自定义媒体背景模糊强度下拉选择框。
    BgBlur,
    /// 关闭主窗口行为下拉选择框（直连 `PROMPT_ID_WINDOW_CLOSE` 单一真相源）。
    WindowClose,
    /// UI 调试工具（DevTools）策略下拉选择框。
    DevToolsPolicy,
    /// 圆角系统曲率预设下拉选择框。
    CornerPreset,
    /// 圆角系统尺度下拉选择框。
    CornerScale,
    /// 镜像路由策略下拉选择框。
    MirrorRouting,
    /// 焦点环显示策略下拉选择框（`Auto` 仅键盘触发 / `Always` 始终显示）。
    FocusPolicy,
    /// 日期与时间区域格式策略下拉选择框。
    DateTimeRegion,
    /// 日期显示格式预设下拉选择框。
    DateFormat,
    /// 时间 12/24 小时制下拉选择框。
    ClockFormat,
    /// 时间秒数显示偏好下拉选择框。
    SecondsDisplay,
    /// 标签宽度模式（自适应 / 固定宽度）下拉选择框。
    TabWidthMode,
    /// 常规与动画帧率上限下拉选择框（ADR-0136）。
    BaseFrameCap,
    /// 主动交互频率上限下拉选择框（ADR-0136）。
    InteractiveFrameCap,
    /// 呈现同步模式下拉选择框（ADR-0136）。
    PresentSyncMode,
    /// 后台失焦降帧策略下拉选择框（ADR-0030 / ADR-0136）。
    UnfocusedIdleFps,
    /// 外框主宽度预设/自定义下拉选择框（ADR-0124）。
    OutlineWidth,
    /// 外扩贴合间距预设/自定义下拉选择框（ADR-0124）。
    OutlineGap,
    /// 下载线程模式下拉选择框。
    DownloadMode,
    /// 内容页面背景渲染模式下拉选择框。
    PageBgMode,
    /// 上层背景内容来源（跟随桌面 / 自定义）下拉选择框。
    BgSource,
    /// 实时动效预设下拉选择框。
    BgLiveMotionPreset,
    /// 实时动效渲染维度（2D / 3D）下拉选择框。
    BgLiveMotionDimension,
}

impl BuiltinSelect {
    /// 全部静态/已知长度内置下拉框变体清单（供穷举测试与统一遍历）。
    pub const ALL: &'static [Self] = &[
        Self::Theme,
        Self::Backdrop,
        Self::AccentMode,
        Self::BgMode,
        Self::BgFit,
        Self::BgOpacity,
        Self::BgScrim,
        Self::SlideshowInterval,
        Self::UiScale,
        Self::UiFont,
        Self::MonoFont,
        Self::FontScale,
        Self::AnimSpeed,
        Self::ReducedMotion,
        Self::NetworkProfile,
        Self::ProxyMode,
        Self::ProxyProtocol,
        Self::NetworkTimeout,
        Self::UpdateChannel,
        Self::SurfaceStyle,
        Self::BgBlur,
        Self::WindowClose,
        Self::DevToolsPolicy,
        Self::CornerPreset,
        Self::CornerScale,
        Self::MirrorRouting,
        Self::FocusPolicy,
        Self::DateTimeRegion,
        Self::DateFormat,
        Self::ClockFormat,
        Self::SecondsDisplay,
        Self::TabWidthMode,
        Self::BaseFrameCap,
        Self::InteractiveFrameCap,
        Self::PresentSyncMode,
        Self::UnfocusedIdleFps,
        Self::OutlineWidth,
        Self::OutlineGap,
        Self::DownloadMode,
        Self::PageBgMode,
        Self::BgSource,
        Self::BgLiveMotionPreset,
        Self::BgLiveMotionDimension,
    ];

    /// 返回该内置下拉框对应的确定性动作键。
    #[must_use]
    pub const fn action_key(self) -> u64 {
        let slot: u32 = match self {
            Self::Theme => 1,
            Self::Backdrop => 2,
            Self::AccentMode => 3,
            Self::BgMode => 4,
            Self::BgFit => 5,
            Self::BgOpacity => 6,
            Self::BgScrim => 7,
            Self::SlideshowInterval => 8,
            Self::UiScale => 9,
            Self::UiFont => 10,
            Self::MonoFont => 11,
            Self::FontScale => 12,
            Self::AnimSpeed => 14,
            Self::ReducedMotion => 15,
            Self::NetworkProfile => 16,
            Self::ProxyMode => 17,
            Self::ProxyProtocol => 18,
            Self::NetworkTimeout => 19,
            Self::UpdateChannel => 20,
            Self::SurfaceStyle => 22,
            Self::BgBlur => 23,
            Self::WindowClose => 24,
            Self::DevToolsPolicy => 25,
            Self::CornerPreset => 26,
            Self::CornerScale => 27,
            Self::MirrorRouting => 28,
            Self::FocusPolicy => 35,
            Self::DateTimeRegion => 36,
            Self::DateFormat => 37,
            Self::ClockFormat => 38,
            Self::SecondsDisplay => 39,
            Self::TabWidthMode => 40,
            Self::BaseFrameCap => 41,
            Self::InteractiveFrameCap => 42,
            Self::PresentSyncMode => 43,
            Self::UnfocusedIdleFps => 44,
            Self::OutlineWidth => 45,
            Self::OutlineGap => 46,
            Self::DownloadMode => 47,
            Self::PageBgMode => 49,
            Self::BgLiveMotionPreset => 50,
            Self::BgLiveMotionDimension => 54,
            Self::BgSource => 55,
        };
        encode_action_key(KIND_SELECT_DROPDOWN, slot << 16)
    }

    /// 返回该内置下拉框的静态选项数量（作为解码越界保护唯一真相源）。
    #[must_use]
    pub const fn option_count(self) -> usize {
        match self {
            Self::Theme => 4,
            Self::Backdrop => 4,
            Self::AccentMode => 2,
            Self::BgMode => 6,
            Self::BgFit => 6,
            Self::BgOpacity => BG_OPACITY_PRESETS.len(),
            Self::BgScrim => BG_SCRIM_PRESETS.len(),
            Self::SlideshowInterval => SLIDESHOW_INTERVAL_PRESETS.len(),
            Self::UiScale => UI_SCALE_DROPDOWN_PRESETS.len(),
            Self::UiFont => UI_FONT_PRESETS.len(),
            Self::MonoFont => MONO_FONT_PRESETS.len(),
            Self::FontScale => FONT_SCALE_PRESETS.len(),
            Self::AnimSpeed => ANIMATION_SPEED_PRESETS.len(),
            Self::ReducedMotion => 3,
            Self::NetworkProfile => 2,
            Self::ProxyMode => 3,
            Self::ProxyProtocol => 3,
            Self::NetworkTimeout => NETWORK_TIMEOUT_PRESETS.len(),
            Self::UpdateChannel => 2,
            Self::SurfaceStyle => 4,
            Self::BgBlur => BG_BLUR_PRESETS.len(),
            Self::WindowClose => 3,
            Self::DevToolsPolicy => 3,
            Self::CornerPreset => 5,
            Self::CornerScale => 4,
            Self::MirrorRouting => 3,
            Self::FocusPolicy => 2,
            Self::DateTimeRegion => DateTimeRegionPolicy::ALL.len(),
            Self::DateFormat => DateFormatPreference::ALL.len(),
            Self::ClockFormat => TimeClockPreference::ALL.len(),
            Self::SecondsDisplay => TimeSecondsPreference::ALL.len(),
            Self::TabWidthMode => 2,
            Self::BaseFrameCap => BASE_FRAME_RATE_CAP_PRESETS.len(),
            Self::InteractiveFrameCap => INTERACTIVE_FRAME_RATE_CAP_PRESETS.len(),
            Self::PresentSyncMode => PRESENT_SYNC_MODE_PRESETS.len(),
            Self::UnfocusedIdleFps => UNFOCUSED_IDLE_FPS_PRESETS.len(),
            Self::OutlineWidth => OUTLINE_PRIMARY_WIDTH_PRESETS.len() + 1,
            Self::OutlineGap => OUTLINE_OUTSET_GAP_PRESETS.len() + 1,
            Self::DownloadMode => 2,
            Self::PageBgMode => 2,
            Self::BgSource => 2,
            Self::BgLiveMotionPreset => unbound_theme::LIVE_MOTION_PRESET_IDS.len(),
            Self::BgLiveMotionDimension => 2,
        }
    }

    /// 根据确定性动作键反查对应的 [`BuiltinSelect`]；非静态内置下拉键返回 `None`。
    #[must_use]
    pub const fn from_action_key(key: u64) -> Option<Self> {
        let Some((kind, payload)) = decode_action_key(key) else {
            return None;
        };
        if kind != KIND_SELECT_DROPDOWN || (payload & 0xFFFF) != 0 {
            return None;
        }
        match payload >> 16 {
            1 => Some(Self::Theme),
            2 => Some(Self::Backdrop),
            3 => Some(Self::AccentMode),
            4 => Some(Self::BgMode),
            5 => Some(Self::BgFit),
            6 => Some(Self::BgOpacity),
            7 => Some(Self::BgScrim),
            8 => Some(Self::SlideshowInterval),
            9 => Some(Self::UiScale),
            10 => Some(Self::UiFont),
            11 => Some(Self::MonoFont),
            12 => Some(Self::FontScale),
            14 => Some(Self::AnimSpeed),
            15 => Some(Self::ReducedMotion),
            16 => Some(Self::NetworkProfile),
            17 => Some(Self::ProxyMode),
            18 => Some(Self::ProxyProtocol),
            19 => Some(Self::NetworkTimeout),
            20 => Some(Self::UpdateChannel),
            22 => Some(Self::SurfaceStyle),
            23 => Some(Self::BgBlur),
            24 => Some(Self::WindowClose),
            25 => Some(Self::DevToolsPolicy),
            26 => Some(Self::CornerPreset),
            27 => Some(Self::CornerScale),
            28 => Some(Self::MirrorRouting),
            35 => Some(Self::FocusPolicy),
            36 => Some(Self::DateTimeRegion),
            37 => Some(Self::DateFormat),
            38 => Some(Self::ClockFormat),
            39 => Some(Self::SecondsDisplay),
            40 => Some(Self::TabWidthMode),
            41 => Some(Self::BaseFrameCap),
            42 => Some(Self::InteractiveFrameCap),
            43 => Some(Self::PresentSyncMode),
            44 => Some(Self::UnfocusedIdleFps),
            45 => Some(Self::OutlineWidth),
            46 => Some(Self::OutlineGap),
            47 => Some(Self::DownloadMode),
            49 => Some(Self::PageBgMode),
            50 => Some(Self::BgLiveMotionPreset),
            54 => Some(Self::BgLiveMotionDimension),
            55 => Some(Self::BgSource),
            _ => None,
        }
    }

    /// 在 [`Self::option_count`] 边界内解码下拉选项键对应的选项索引，越界返回 `None`。
    #[must_use]
    pub fn decode_option_index(self, option_key: u64) -> Option<usize> {
        let select_key = self.action_key();
        (0..self.option_count()).find(|&idx| select_option_key(select_key, idx) == option_key)
    }

    /// 扫描全部 [`Self::ALL`] 静态内置下拉框，将选项动作键解码为 `(BuiltinSelect, option_idx)`。
    #[must_use]
    pub fn decode_option_key(option_key: u64) -> Option<(Self, usize)> {
        Self::ALL.iter().copied().find_map(|select| {
            select
                .decode_option_index(option_key)
                .map(|idx| (select, idx))
        })
    }
}

/// 应用主题下拉选择框确定性键（保留历史兼容解码）。
pub const SETTINGS_SELECT_THEME_KEY: u64 = BuiltinSelect::Theme.action_key();
/// 外观模块 4 卡片主题选择器：深色主题预览卡确定性键。
pub const SETTINGS_THEME_CARD_DARK_KEY: u64 = encode_action_key(KIND_THEME_PREF, 2);
/// 外观模块 4 卡片主题选择器：浅色主题预览卡确定性键。
pub const SETTINGS_THEME_CARD_LIGHT_KEY: u64 = encode_action_key(KIND_THEME_PREF, 1);
/// 外观模块 4 卡片主题选择器：高对比主题预览卡确定性键。
pub const SETTINGS_THEME_CARD_HIGH_CONTRAST_KEY: u64 = encode_action_key(KIND_THEME_PREF, 3);
/// 外观模块 4 卡片主题选择器：跟随系统（三拼）主题预览卡确定性键。
pub const SETTINGS_THEME_CARD_SYSTEM_KEY: u64 = encode_action_key(KIND_THEME_PREF, 0);
/// 窗口后景材质下拉选择框确定性键。
pub const SETTINGS_SELECT_BACKDROP_KEY: u64 = BuiltinSelect::Backdrop.action_key();
/// 强调色模式（跟随系统/手动）下拉选择框确定性键。
pub const SETTINGS_SELECT_ACCENT_MODE_KEY: u64 = BuiltinSelect::AccentMode.action_key();
/// 背景模式下拉选择框确定性键。
pub const SETTINGS_SELECT_BG_MODE_KEY: u64 = BuiltinSelect::BgMode.action_key();
/// 内容页面背景渲染模式下拉选择框确定性键。
pub const SETTINGS_SELECT_PAGE_BG_MODE_KEY: u64 = BuiltinSelect::PageBgMode.action_key();
/// 背景图片契合方式下拉选择框确定性键。
pub const SETTINGS_SELECT_BG_FIT_KEY: u64 = BuiltinSelect::BgFit.action_key();
/// 背景不透明度下拉选择框确定性键。
pub const SETTINGS_SELECT_BG_OPACITY_KEY: u64 = BuiltinSelect::BgOpacity.action_key();
/// 前景可读性薄纱下拉选择框确定性键。
pub const SETTINGS_SELECT_BG_SCRIM_KEY: u64 = BuiltinSelect::BgScrim.action_key();
/// 幻灯片切换频率下拉选择框确定性键。
pub const SETTINGS_SELECT_SLIDESHOW_INTERVAL_KEY: u64 =
    BuiltinSelect::SlideshowInterval.action_key();
/// 界面缩放下拉选择框确定性键。
pub const SETTINGS_SELECT_UI_SCALE_KEY: u64 = BuiltinSelect::UiScale.action_key();
/// 界面字体族下拉选择框确定性键。
pub const SETTINGS_SELECT_UI_FONT_KEY: u64 = BuiltinSelect::UiFont.action_key();
/// 东亚/中文字体族下拉选择框确定性键（动态长度下拉，选项来自本机已安装系统字体）。
pub const SETTINGS_SELECT_CJK_FONT_KEY: u64 = encode_action_key(KIND_SELECT_DROPDOWN, 56 << 16);
/// 等宽字体族下拉选择框确定性键。
pub const SETTINGS_SELECT_MONO_FONT_KEY: u64 = BuiltinSelect::MonoFont.action_key();
/// 文字缩放下拉选择框确定性键。
pub const SETTINGS_SELECT_FONT_SCALE_KEY: u64 = BuiltinSelect::FontScale.action_key();
/// 显示语言下拉选择框确定性键（动态长度下拉，选项数由 `registry.locales()` 决定）。
pub const SETTINGS_SELECT_LOCALE_KEY: u64 = encode_action_key(KIND_SELECT_DROPDOWN, 13 << 16);
/// 动画速度下拉选择框确定性键。
pub const SETTINGS_SELECT_ANIM_SPEED_KEY: u64 = BuiltinSelect::AnimSpeed.action_key();
/// 减弱动态效果下拉选择框确定性键。
pub const SETTINGS_SELECT_REDUCED_MOTION_KEY: u64 = BuiltinSelect::ReducedMotion.action_key();
/// 网络档案来源下拉选择框确定性键。
pub const SETTINGS_SELECT_NETWORK_PROFILE_KEY: u64 = BuiltinSelect::NetworkProfile.action_key();
/// 代理模式下拉选择框确定性键。
pub const SETTINGS_SELECT_PROXY_MODE_KEY: u64 = BuiltinSelect::ProxyMode.action_key();
/// 手动代理协议下拉选择框确定性键。
pub const SETTINGS_SELECT_PROXY_PROTOCOL_KEY: u64 = BuiltinSelect::ProxyProtocol.action_key();
/// 网络请求超时下拉选择框确定性键。
pub const SETTINGS_SELECT_NETWORK_TIMEOUT_KEY: u64 = BuiltinSelect::NetworkTimeout.action_key();
/// 应用更新发布通道下拉选择框确定性键。
pub const SETTINGS_SELECT_UPDATE_CHANNEL_KEY: u64 = BuiltinSelect::UpdateChannel.action_key();
/// 表面材质风格下拉选择框确定性键。
pub const SETTINGS_SELECT_SURFACE_STYLE_KEY: u64 = BuiltinSelect::SurfaceStyle.action_key();
/// 自定义媒体背景模糊强度下拉选择框确定性键。
pub const SETTINGS_SELECT_BG_BLUR_KEY: u64 = BuiltinSelect::BgBlur.action_key();
/// 关闭主窗口行为下拉选择框确定性键（直连 `PROMPT_ID_WINDOW_CLOSE` 单一真相源）。
pub const SETTINGS_SELECT_WINDOW_CLOSE_KEY: u64 = BuiltinSelect::WindowClose.action_key();
/// UI 调试工具（DevTools）策略下拉选择框确定性键。
pub const SETTINGS_SELECT_DEVTOOLS_POLICY_KEY: u64 = BuiltinSelect::DevToolsPolicy.action_key();
/// 圆角系统曲率预设下拉选择框确定性键。
pub const SETTINGS_SELECT_CORNER_PRESET_KEY: u64 = BuiltinSelect::CornerPreset.action_key();
/// 圆角系统尺度下拉选择框确定性键。
pub const SETTINGS_SELECT_CORNER_SCALE_KEY: u64 = BuiltinSelect::CornerScale.action_key();
/// 镜像路由策略下拉选择框确定性键。
pub const SETTINGS_SELECT_MIRROR_ROUTING_KEY: u64 = BuiltinSelect::MirrorRouting.action_key();
/// 多源/多版本镜像预设下拉选择框确定性键（动态长度下拉，选项数由 `MirrorRuleView::multi_source_presets()` 决定）。
pub const SETTINGS_SELECT_MIRROR_PRESET_KEY: u64 =
    encode_action_key(KIND_SELECT_DROPDOWN, 29 << 16);
/// 焦点环显示策略下拉选择框确定性键（`Auto` 仅键盘触发 / `Always` 始终显示）。
pub const SETTINGS_SELECT_FOCUS_POLICY_KEY: u64 = BuiltinSelect::FocusPolicy.action_key();
/// 日期与时间区域格式策略下拉选择框确定性键。
pub const SETTINGS_SELECT_DATE_TIME_REGION_KEY: u64 = BuiltinSelect::DateTimeRegion.action_key();
/// 日期显示格式预设下拉选择框确定性键。
pub const SETTINGS_SELECT_DATE_FORMAT_KEY: u64 = BuiltinSelect::DateFormat.action_key();
/// 时间 12/24 小时制下拉选择框确定性键。
pub const SETTINGS_SELECT_CLOCK_FORMAT_KEY: u64 = BuiltinSelect::ClockFormat.action_key();
/// 时间秒数显示偏好下拉选择框确定性键。
pub const SETTINGS_SELECT_SECONDS_DISPLAY_KEY: u64 = BuiltinSelect::SecondsDisplay.action_key();
/// 标签宽度模式（自适应 / 固定宽度）下拉选择框确定性键。
pub const SETTINGS_SELECT_TAB_WIDTH_MODE_KEY: u64 = BuiltinSelect::TabWidthMode.action_key();
/// 常规与动画帧率上限下拉选择框确定性键（ADR-0136）。
pub const SETTINGS_SELECT_BASE_FRAME_CAP_KEY: u64 = BuiltinSelect::BaseFrameCap.action_key();
/// 主动交互频率上限下拉选择框确定性键（ADR-0136）。
pub const SETTINGS_SELECT_INTERACTIVE_FRAME_CAP_KEY: u64 =
    BuiltinSelect::InteractiveFrameCap.action_key();
/// 呈现同步模式下拉选择框确定性键（ADR-0136）。
pub const SETTINGS_SELECT_PRESENT_SYNC_MODE_KEY: u64 = BuiltinSelect::PresentSyncMode.action_key();
/// 后台失焦降帧策略下拉选择框确定性键（ADR-0030 / ADR-0136）。
pub const SETTINGS_SELECT_UNFOCUSED_IDLE_FPS_KEY: u64 =
    BuiltinSelect::UnfocusedIdleFps.action_key();
/// 外框主宽度预设/自定义下拉选择框确定性键（ADR-0124）。
pub const SETTINGS_SELECT_OUTLINE_WIDTH_KEY: u64 = BuiltinSelect::OutlineWidth.action_key();
/// 外扩贴合间距预设/自定义下拉选择框确定性键（ADR-0124）。
pub const SETTINGS_SELECT_OUTLINE_GAP_KEY: u64 = BuiltinSelect::OutlineGap.action_key();
/// 下载线程模式下拉选择框确定性键。
pub const SETTINGS_SELECT_DOWNLOAD_MODE_KEY: u64 = BuiltinSelect::DownloadMode.action_key();
/// 下载线程数 / 自适应最大线程上限下拉选择框确定性键（动态长度下拉，随并发模式切换预设集合）。
pub const SETTINGS_SELECT_DOWNLOAD_THREADS_KEY: u64 =
    encode_action_key(KIND_SELECT_DROPDOWN, 48 << 16);
/// 上层背景内容来源（跟随桌面 / 自定义）下拉选择框确定性键。
pub const SETTINGS_SELECT_BG_SOURCE_KEY: u64 = BuiltinSelect::BgSource.action_key();
/// 实时动效预设下拉选择框确定性键。
pub const SETTINGS_SELECT_BG_LIVE_MOTION_PRESET_KEY: u64 =
    BuiltinSelect::BgLiveMotionPreset.action_key();
/// 实时动效渲染维度下拉选择框确定性键。
pub const SETTINGS_SELECT_BG_LIVE_MOTION_DIMENSION_KEY: u64 =
    BuiltinSelect::BgLiveMotionDimension.action_key();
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
/// 内置设置折叠卡片（`SettingsExpander`）的单一编译期穷举枚举。
///
/// 新增内置折叠卡时必须在此处追加变体，并在 [`Self::action_key`]、[`Self::section_id`]
/// 与 [`Self::ALL`] 中补齐映射，否则编译器直接拒绝编译。
/// [`crate::view::SettingsActionDecoder::decode_with_locale`] 与下游宿主应统一通过本枚举
/// 与 [`is_builtin_expander_key`] 识别和解码内置折叠卡，严禁手抄白名单。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum BuiltinExpander {
    /// 外观：强调色折叠卡。
    Accent,
    /// 外观：圆角系统折叠卡。
    CornerSystem,
    /// 外观：外框与焦点折叠卡。
    OutlineFocus,
    /// 外观：动画折叠卡。
    Animations,
    /// 显示：字体与排版折叠卡。
    Typography,
    /// 显示：帧率与呈现调度折叠卡（ADR-0136）。
    FramePacing,
    /// 网络：高级设置 / 档案管理折叠卡。
    NetworkAdvanced,
    /// 网络：镜像源列表折叠卡。
    NetworkMirrors,
    /// 输入与搜索：防误拖拽高级参数折叠卡（ADR-0140）。
    DragGuard,
    /// 更新：变更日志折叠卡。
    ReleaseNotes,
    /// 更新：手动下载引导折叠卡。
    ManualDownload,
    /// 更新：从本地安装包更新折叠卡。
    LocalPackage,
}

impl BuiltinExpander {
    /// 全部内置折叠卡片变体清单（供穷举测试与下游统一遍历）。
    pub const ALL: &'static [Self] = &[
        Self::Accent,
        Self::CornerSystem,
        Self::OutlineFocus,
        Self::Animations,
        Self::Typography,
        Self::FramePacing,
        Self::NetworkAdvanced,
        Self::NetworkMirrors,
        Self::DragGuard,
        Self::ReleaseNotes,
        Self::ManualDownload,
        Self::LocalPackage,
    ];

    /// 返回该内置折叠卡对应的确定性动作键。
    #[must_use]
    pub const fn action_key(self) -> u64 {
        match self {
            Self::Accent => encode_action_key(KIND_EXPANDER_TOGGLE, 1),
            Self::ReleaseNotes => encode_action_key(KIND_EXPANDER_TOGGLE, 2),
            Self::ManualDownload => encode_action_key(KIND_EXPANDER_TOGGLE, 3),
            Self::LocalPackage => encode_action_key(KIND_EXPANDER_TOGGLE, 4),
            Self::CornerSystem => encode_action_key(KIND_EXPANDER_TOGGLE, 5),
            Self::Animations => encode_action_key(KIND_EXPANDER_TOGGLE, 6),
            Self::OutlineFocus => encode_action_key(KIND_EXPANDER_TOGGLE, 7),
            Self::FramePacing => encode_action_key(KIND_EXPANDER_TOGGLE, 8),
            Self::NetworkAdvanced => encode_action_key(KIND_EXPANDER_TOGGLE, 9),
            Self::NetworkMirrors => encode_action_key(KIND_EXPANDER_TOGGLE, 10),
            Self::DragGuard => encode_action_key(KIND_EXPANDER_TOGGLE, 11),
            Self::Typography => encode_action_key(KIND_EXPANDER_TOGGLE, 13),
        }
    }

    /// 返回该内置折叠卡在 [`crate::event::SettingsViewState::expanded_sections`] 中的分区标识。
    #[must_use]
    pub const fn section_id(self) -> &'static str {
        match self {
            Self::Accent => "appearance.accent",
            Self::CornerSystem => "appearance.corner_system",
            Self::OutlineFocus => "appearance.outline_focus",
            Self::Animations => "appearance.animations",
            Self::Typography => "display.typography",
            Self::FramePacing => "display.frame_pacing",
            Self::NetworkAdvanced => "network.advanced",
            Self::NetworkMirrors => "network.mirrors",
            Self::DragGuard => "input_and_search.drag_guard.advanced",
            Self::ReleaseNotes => "updates.release_notes",
            Self::ManualDownload => "updates.manual_download",
            Self::LocalPackage => "updates.local_package",
        }
    }

    /// 根据确定性动作键反查对应的 [`BuiltinExpander`]；非内置固定折叠卡键返回 `None`。
    #[must_use]
    pub const fn from_action_key(key: u64) -> Option<Self> {
        let Some((kind, payload)) = decode_action_key(key) else {
            return None;
        };
        if kind != KIND_EXPANDER_TOGGLE {
            return None;
        }
        match payload {
            1 => Some(Self::Accent),
            2 => Some(Self::ReleaseNotes),
            3 => Some(Self::ManualDownload),
            4 => Some(Self::LocalPackage),
            5 => Some(Self::CornerSystem),
            6 => Some(Self::Animations),
            7 => Some(Self::OutlineFocus),
            8 => Some(Self::FramePacing),
            9 => Some(Self::NetworkAdvanced),
            10 => Some(Self::NetworkMirrors),
            11 => Some(Self::DragGuard),
            13 => Some(Self::Typography),
            _ => None,
        }
    }
}

/// 判断给定 `action_key` 是否为内置折叠卡触发键（含 [`BuiltinExpander`] 固定键、
/// 动态镜像规则折叠键与声明式分节折叠键）。
#[must_use]
pub fn is_builtin_expander_key(key: u64) -> bool {
    if BuiltinExpander::from_action_key(key).is_some() {
        return true;
    }
    matches!(
        decode_action_key(key),
        Some((
            KIND_MIRROR_TOGGLE_EXPANDED
                | KIND_MIRROR_TOGGLE_EXPANDED_ID
                | KIND_DECLARATIVE_EXPANDER,
            _
        ))
    )
}

/// 强调色折叠卡片展开/收起触发键。
pub const SETTINGS_EXPANDER_ACCENT_KEY: u64 = BuiltinExpander::Accent.action_key();
pub(crate) const KIND_NAV_DRAWER: u16 = 0x0073;
/// 窄窗口导航汉堡菜单按钮确定性键。
pub const SETTINGS_NAV_DRAWER_TOGGLE_KEY: u64 = encode_action_key(KIND_NAV_DRAWER, 1);
/// 窄窗口导航抽屉遮罩层确定性键。
pub const SETTINGS_NAV_DRAWER_SCRIM_KEY: u64 = encode_action_key(KIND_NAV_DRAWER, 2);
/// 更新变更日志折叠卡片展开/收起触发键。
pub const SETTINGS_EXPANDER_RELEASE_NOTES_KEY: u64 = BuiltinExpander::ReleaseNotes.action_key();
/// 更新手动下载引导折叠卡片展开/收起触发键。
pub const SETTINGS_EXPANDER_MANUAL_DOWNLOAD_KEY: u64 = BuiltinExpander::ManualDownload.action_key();
/// 更新「从本地安装包更新」折叠卡片展开/收起触发键。
pub const SETTINGS_EXPANDER_LOCAL_PACKAGE_KEY: u64 = BuiltinExpander::LocalPackage.action_key();
/// 圆角系统折叠卡片展开/收起触发键。
pub const SETTINGS_EXPANDER_CORNER_KEY: u64 = BuiltinExpander::CornerSystem.action_key();
/// 外观「动画」折叠卡片展开/收起触发键。
pub const SETTINGS_EXPANDER_ANIMATIONS_KEY: u64 = BuiltinExpander::Animations.action_key();
/// 外观「外框与焦点」折叠卡片展开/收起触发键。
pub const SETTINGS_EXPANDER_OUTLINE_FOCUS_KEY: u64 = BuiltinExpander::OutlineFocus.action_key();
/// 显示「字体与排版」折叠卡片展开/收起触发键。
pub const SETTINGS_EXPANDER_TYPOGRAPHY_KEY: u64 = BuiltinExpander::Typography.action_key();
/// 显示「帧率与呈现调度」折叠卡片展开/收起触发键（ADR-0136）。
pub const SETTINGS_EXPANDER_FRAME_PACING_KEY: u64 = BuiltinExpander::FramePacing.action_key();
/// 网络「高级设置 / 档案管理」折叠卡片展开/收起触发键。
pub const SETTINGS_EXPANDER_NETWORK_ADVANCED_KEY: u64 =
    BuiltinExpander::NetworkAdvanced.action_key();
/// 网络「镜像源列表」折叠卡片展开/收起触发键。
pub const SETTINGS_EXPANDER_NETWORK_MIRRORS_KEY: u64 = BuiltinExpander::NetworkMirrors.action_key();
/// 输入与搜索「防误拖拽高级参数」折叠卡片展开/收起触发键（ADR-0140）。
pub const SETTINGS_EXPANDER_DRAG_GUARD_KEY: u64 = BuiltinExpander::DragGuard.action_key();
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

pub(crate) fn parse_mirror_hosts_csv(raw: &str) -> Vec<String> {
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
/// Win11 个性化设置页可滚动实时预览卡到首张设置卡的垂直间距（`18px`）。
pub(crate) const SETTINGS_HERO_PREVIEW_TO_CARDS_GAP: f32 = 18.0;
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
    InteractiveFrameRateCap::Unlimited,
    InteractiveFrameRateCap::FollowInputWithCap(120),
    InteractiveFrameRateCap::FollowInputWithCap(240),
    InteractiveFrameRateCap::FollowInputWithCap(360),
    InteractiveFrameRateCap::MatchDisplay,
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
/// 外框主宽度快捷预设档位（逻辑像素，受控范围 `1.0..=4.0px`，默认 `1.0px`）。
pub const OUTLINE_PRIMARY_WIDTH_PRESETS: [f32; 5] = [1.0, 1.5, 2.0, 3.0, 4.0];
/// 外扩贴合间距快捷预设档位（逻辑像素，受控范围 `0.0..=4.0px`，默认 `0.0px`）。
pub const OUTLINE_OUTSET_GAP_PRESETS: [f32; 5] = [0.0, 1.0, 2.0, 3.0, 4.0];

/// 返回给定外框主宽度匹配的预设下拉索引（误差容限 `0.01px`），不匹配时返回 `None`。
#[must_use]
pub fn match_outline_primary_width_preset(width: f32) -> Option<usize> {
    OUTLINE_PRIMARY_WIDTH_PRESETS
        .iter()
        .position(|&preset| (width - preset).abs() < 0.01)
}

/// 返回给定外扩贴合间距匹配的预设下拉索引（误差容限 `0.01px`），不匹配时返回 `None`。
#[must_use]
pub fn match_outline_outset_gap_preset(gap: f32) -> Option<usize> {
    OUTLINE_OUTSET_GAP_PRESETS
        .iter()
        .position(|&preset| (gap - preset).abs() < 0.01)
}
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
pub(crate) fn color_to_hex_rgb(color: Color) -> u32 {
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

/// 返回品牌强调色的英文显示名。
pub(crate) const fn accent_brand_name(brand: AccentBrand) -> &'static str {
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
pub(crate) const fn builtin_module_index(module: BuiltinSettingsModule) -> u32 {
    match module {
        BuiltinSettingsModule::Appearance => 0,
        BuiltinSettingsModule::Background => 1,
        BuiltinSettingsModule::Display => 2,
        BuiltinSettingsModule::Language => 3,
        BuiltinSettingsModule::Workspace => 4,
        BuiltinSettingsModule::InputAndSearch => 5,
        BuiltinSettingsModule::Shortcuts => 6,
        BuiltinSettingsModule::Network => 7,
        BuiltinSettingsModule::PromptsAndBehavior => 8,
        BuiltinSettingsModule::Storage => 9,
        BuiltinSettingsModule::Diagnostics => 10,
        BuiltinSettingsModule::Mcp => 11,
        BuiltinSettingsModule::SystemAndPermissions => 12,
        BuiltinSettingsModule::Installation => 13,
        BuiltinSettingsModule::Updates => 14,
    }
}

/// 查找给定浮点数组中与目标值最接近的索引。
pub(crate) fn nearest_preset_index(presets: &[f32], current: f32) -> usize {
    presets
        .iter()
        .enumerate()
        .min_by(|(_, a), (_, b)| (*a - current).abs().total_cmp(&(*b - current).abs()))
        .map_or(0, |(idx, _)| idx)
}

/// 设置页滚动区底部页尾动作区：脏态/未保存提示徽章节点键。
pub const SETTINGS_PAGE_FOOTER_DIRTY_BADGE_KEY: u64 = encode_action_key(KIND_PAGE_FOOTER_ACTION, 1);
/// 设置页滚动区底部页尾动作区：脱敏导出按钮节点键。
pub const SETTINGS_PAGE_FOOTER_EXPORT_KEY: u64 = encode_action_key(KIND_PAGE_FOOTER_ACTION, 2);
/// 设置页滚动区底部页尾动作区：导入配置按钮节点键。
pub const SETTINGS_PAGE_FOOTER_IMPORT_KEY: u64 = encode_action_key(KIND_PAGE_FOOTER_ACTION, 3);
/// 设置页滚动区底部页尾动作区：本页重置按钮节点键。
pub const SETTINGS_PAGE_FOOTER_RESET_PAGE_KEY: u64 = encode_action_key(KIND_PAGE_FOOTER_ACTION, 4);
/// 设置页滚动区底部页尾动作区：全部重置按钮节点键。
pub const SETTINGS_PAGE_FOOTER_RESET_ALL_KEY: u64 = encode_action_key(KIND_PAGE_FOOTER_ACTION, 5);
/// 可复用「配置导入、导出与全局重置」标准卡片组：导入配置按钮节点键（独立于页尾动作键，避免同时开启时键冲突）。
pub(crate) const SETTINGS_BACKUP_SECTION_IMPORT_KEY: u64 =
    encode_action_key(KIND_PAGE_FOOTER_ACTION, 6);
/// 可复用「配置导入、导出与全局重置」标准卡片组：脱敏导出按钮节点键（独立于页尾动作键，避免同时开启时键冲突）。
pub(crate) const SETTINGS_BACKUP_SECTION_EXPORT_KEY: u64 =
    encode_action_key(KIND_PAGE_FOOTER_ACTION, 7);
/// 可复用「配置导入、导出与全局重置」标准卡片组：全部重置按钮节点键（独立于页尾动作键，避免同时开启时键冲突）。
pub(crate) const SETTINGS_BACKUP_SECTION_RESET_ALL_KEY: u64 =
    encode_action_key(KIND_PAGE_FOOTER_ACTION, 8);

/// `SoftRestart` 三态提交栏：「立即重启」按钮节点键。
pub const SETTINGS_SOFT_RESTART_NOW_KEY: u64 = encode_action_key(KIND_SOFT_RESTART, 1);
/// `SoftRestart` 三态提交栏：「稍后」按钮节点键。
pub const SETTINGS_SOFT_RESTART_LATER_KEY: u64 = encode_action_key(KIND_SOFT_RESTART, 2);
/// `SoftRestart` 三态提交栏：「撤销更改」按钮节点键。
pub const SETTINGS_SOFT_RESTART_REVERT_KEY: u64 = encode_action_key(KIND_SOFT_RESTART, 3);
/// `SoftRestart` 三态提交栏：「关闭已应用提示」按钮节点键。
pub const SETTINGS_SOFT_RESTART_DISMISS_APPLIED_KEY: u64 = encode_action_key(KIND_SOFT_RESTART, 4);
/// `SoftRestart` 三态提交栏：「展开/收起变更详情」按钮节点键。
pub const SETTINGS_SOFT_RESTART_DETAILS_TOGGLE_KEY: u64 = encode_action_key(KIND_SOFT_RESTART, 5);

/// 未知字段首次告警标准弹窗根键。
pub const SETTINGS_UNKNOWN_FIELDS_DIALOG_KEY: u64 = encode_action_key(KIND_MODAL_ACTION, 1);
/// 未知字段首次告警标准弹窗「保留并继续」确认按钮键。
pub const SETTINGS_UNKNOWN_FIELDS_ACK_KEY: u64 = encode_action_key(KIND_MODAL_ACTION, 2);
/// 按页/全局重置二次确认标准弹窗根键。
pub const SETTINGS_RESET_CONFIRM_DIALOG_KEY: u64 = encode_action_key(KIND_MODAL_ACTION, 3);
/// 按页/全局重置二次确认标准弹窗「确认重置」按钮键。
pub const SETTINGS_RESET_CONFIRM_OK_KEY: u64 = encode_action_key(KIND_MODAL_ACTION, 4);
/// 按页/全局重置二次确认标准弹窗「取消」按钮键。
pub const SETTINGS_RESET_CONFIRM_CANCEL_KEY: u64 = encode_action_key(KIND_MODAL_ACTION, 5);

/// MCP 高危 UI 操控二次确认弹窗根键。
pub const SETTINGS_MCP_UI_CONTROL_DIALOG_KEY: u64 = encode_action_key(KIND_MODAL_ACTION, 10);
/// MCP 高危 UI 操控二次确认弹窗确认按钮键。
pub const SETTINGS_MCP_UI_CONTROL_OK_KEY: u64 = encode_action_key(KIND_MODAL_ACTION, 11);
/// MCP 高危 UI 操控二次确认弹窗取消按钮键。
pub const SETTINGS_MCP_UI_CONTROL_CANCEL_KEY: u64 = encode_action_key(KIND_MODAL_ACTION, 12);

/// MCP 跨设备远程暴露二次确认弹窗根键。
pub const SETTINGS_MCP_REMOTE_DIALOG_KEY: u64 = encode_action_key(KIND_MODAL_ACTION, 13);
/// MCP 跨设备远程暴露二次确认弹窗确认按钮键。
pub const SETTINGS_MCP_REMOTE_OK_KEY: u64 = encode_action_key(KIND_MODAL_ACTION, 14);
/// MCP 跨设备远程暴露二次确认弹窗取消按钮键。
pub const SETTINGS_MCP_REMOTE_CANCEL_KEY: u64 = encode_action_key(KIND_MODAL_ACTION, 15);

/// 快捷键冲突覆盖二次确认弹窗根键。
pub const SETTINGS_SHORTCUTS_CONFLICT_DIALOG_KEY: u64 = encode_action_key(KIND_MODAL_ACTION, 16);
/// 快捷键冲突覆盖二次确认弹窗确认按钮键。
pub const SETTINGS_SHORTCUTS_CONFLICT_OK_KEY: u64 = encode_action_key(KIND_MODAL_ACTION, 17);
/// 快捷键冲突覆盖二次确认弹窗取消按钮键。
pub const SETTINGS_SHORTCUTS_CONFLICT_CANCEL_KEY: u64 = encode_action_key(KIND_MODAL_ACTION, 18);

/// 快捷键恢复默认二次确认弹窗根键。
pub const SETTINGS_SHORTCUTS_RESET_DIALOG_KEY: u64 = encode_action_key(KIND_MODAL_ACTION, 19);
/// 快捷键恢复默认二次确认弹窗确认按钮键。
pub const SETTINGS_SHORTCUTS_RESET_OK_KEY: u64 = encode_action_key(KIND_MODAL_ACTION, 20);
/// 快捷键恢复默认二次确认弹窗取消按钮键。
pub const SETTINGS_SHORTCUTS_RESET_CANCEL_KEY: u64 = encode_action_key(KIND_MODAL_ACTION, 21);

/// 存储数据根迁移冲突二次确认弹窗根键。
pub const SETTINGS_STORAGE_MIGRATION_DIALOG_KEY: u64 = encode_action_key(KIND_MODAL_ACTION, 22);
/// 存储数据根迁移冲突二次确认弹窗确认按钮键。
pub const SETTINGS_STORAGE_MIGRATION_OK_KEY: u64 = encode_action_key(KIND_MODAL_ACTION, 23);
/// 存储数据根迁移冲突二次确认弹窗取消按钮键。
pub const SETTINGS_STORAGE_MIGRATION_CANCEL_KEY: u64 = encode_action_key(KIND_MODAL_ACTION, 24);

/// 破坏性重置与清理目标二次确认弹窗根键。
pub const SETTINGS_RESET_TARGETS_DIALOG_KEY: u64 = encode_action_key(KIND_MODAL_ACTION, 25);
/// 破坏性重置与清理目标二次确认弹窗确认按钮键。
pub const SETTINGS_RESET_TARGETS_OK_KEY: u64 = encode_action_key(KIND_MODAL_ACTION, 26);
/// 破坏性重置与清理目标二次确认弹窗取消按钮键。
pub const SETTINGS_RESET_TARGETS_CANCEL_KEY: u64 = encode_action_key(KIND_MODAL_ACTION, 27);
/// 破坏性重置与清理目标二次确认弹窗「不可恢复确认」勾选框键。
pub const SETTINGS_RESET_TARGETS_ACK_CHECKBOX_KEY: u64 = encode_action_key(KIND_MODAL_ACTION, 28);

/// 存储缓存目录输入框确定性节点键。
pub const SETTINGS_STORAGE_CACHE_DIR_INPUT_KEY: u64 = encode_action_key(KIND_INPUT_FIELD, 30);
/// 存储自定义数据根输入框确定性节点键。
pub const SETTINGS_STORAGE_CUSTOM_ROOT_INPUT_KEY: u64 = encode_action_key(KIND_INPUT_FIELD, 31);
/// 快捷键页内搜索输入框确定性节点键。
pub const SETTINGS_SHORTCUTS_SEARCH_INPUT_KEY: u64 = encode_action_key(KIND_INPUT_FIELD, 32);
/// MCP 监听地址输入框确定性节点键。
pub const SETTINGS_MCP_BIND_HOST_INPUT_KEY: u64 = encode_action_key(KIND_INPUT_FIELD, 33);
/// MCP 监听端口输入框确定性节点键。
pub const SETTINGS_MCP_PORT_INPUT_KEY: u64 = encode_action_key(KIND_INPUT_FIELD, 34);
/// MCP Allowed Hosts 输入框确定性节点键。
pub const SETTINGS_MCP_ALLOWED_HOSTS_INPUT_KEY: u64 = encode_action_key(KIND_INPUT_FIELD, 35);
/// MCP Allowed Origins 输入框确定性节点键。
pub const SETTINGS_MCP_ALLOWED_ORIGINS_INPUT_KEY: u64 = encode_action_key(KIND_INPUT_FIELD, 36);
/// 快捷键 JSON 导入文本输入框确定性节点键（G1 BG-02）。
pub const SETTINGS_SHORTCUTS_IMPORT_JSON_INPUT_KEY: u64 = encode_action_key(KIND_INPUT_FIELD, 37);
/// 字体与排版模块系统字体搜索过滤框确定性节点键。
pub const SETTINGS_FONT_SEARCH_INPUT_KEY: u64 = encode_action_key(KIND_INPUT_FIELD, 38);

/// 未知字段告警弹窗「取消 / 仅本次关闭（不写入永久抑制）」按钮键（G2 BG-04）。
pub const SETTINGS_UNKNOWN_FIELDS_DISMISS_KEY: u64 = encode_action_key(KIND_MODAL_ACTION, 29);

/// 全局全部重置独立二次确认弹窗根键（G2 BG-08）。
pub const SETTINGS_RESET_ALL_DIALOG_KEY: u64 = encode_action_key(KIND_MODAL_ACTION, 30);
/// 全局全部重置独立二次确认弹窗确认按钮键（G2 BG-08）。
pub const SETTINGS_RESET_ALL_OK_KEY: u64 = encode_action_key(KIND_MODAL_ACTION, 31);
/// 全局全部重置独立二次确认弹窗取消按钮键（G2 BG-08）。
pub const SETTINGS_RESET_ALL_CANCEL_KEY: u64 = encode_action_key(KIND_MODAL_ACTION, 32);

/// MCP 管理员高危权限二次确认弹窗根键（G2 BG-03）。
pub const SETTINGS_MCP_ADMIN_DIALOG_KEY: u64 = encode_action_key(KIND_MODAL_ACTION, 33);
/// MCP 管理员高危权限二次确认弹窗确认按钮键（G2 BG-03）。
pub const SETTINGS_MCP_ADMIN_OK_KEY: u64 = encode_action_key(KIND_MODAL_ACTION, 34);
/// MCP 管理员高危权限二次确认弹窗取消按钮键（G2 BG-03）。
pub const SETTINGS_MCP_ADMIN_CANCEL_KEY: u64 = encode_action_key(KIND_MODAL_ACTION, 35);

/// 已记忆弹窗决策「全部清除」破坏性二次确认弹窗根键（G2 BG-05）。
pub const SETTINGS_PROMPT_CLEAR_CONFIRM_DIALOG_KEY: u64 = encode_action_key(KIND_MODAL_ACTION, 36);
/// 已记忆弹窗决策「全部清除」破坏性二次确认弹窗确认按钮键（G2 BG-05）。
pub const SETTINGS_PROMPT_CLEAR_CONFIRM_OK_KEY: u64 = encode_action_key(KIND_MODAL_ACTION, 37);
/// 已记忆弹窗决策「全部清除」破坏性二次确认弹窗取消按钮键（G2 BG-05）。
pub const SETTINGS_PROMPT_CLEAR_CONFIRM_CANCEL_KEY: u64 = encode_action_key(KIND_MODAL_ACTION, 38);

/// 脏草稿 / 待提交队列离开守卫三钮弹窗根键（G2 BG-16）。
pub const SETTINGS_LEAVE_GUARD_MODAL_KEY: u64 = encode_action_key(KIND_MODAL_ACTION, 39);
/// 脏草稿离开守卫「留在当前页」按钮键（G2 BG-16）。
pub const SETTINGS_LEAVE_GUARD_STAY_KEY: u64 = encode_action_key(KIND_MODAL_ACTION, 40);
/// 脏草稿离开守卫「放弃并离开」按钮键（G2 BG-16）。
pub const SETTINGS_LEAVE_GUARD_DISCARD_KEY: u64 = encode_action_key(KIND_MODAL_ACTION, 41);
/// 脏草稿离开守卫「保存并离开」按钮键（G2 BG-16）。
pub const SETTINGS_LEAVE_GUARD_SAVE_KEY: u64 = encode_action_key(KIND_MODAL_ACTION, 42);

/// 更新下载取消确认弹窗根键（G2 BG-12）。
pub const SETTINGS_UPDATE_CANCEL_DIALOG_KEY: u64 = encode_action_key(KIND_MODAL_ACTION, 43);
/// 更新下载取消确认弹窗「取消下载」按钮键（G2 BG-12）。
pub const SETTINGS_UPDATE_CANCEL_CONFIRM_KEY: u64 = encode_action_key(KIND_MODAL_ACTION, 44);
/// 更新下载取消确认弹窗「继续下载」按钮键（G2 BG-12）。
pub const SETTINGS_UPDATE_CANCEL_KEEP_KEY: u64 = encode_action_key(KIND_MODAL_ACTION, 45);

/// 存储数据根迁移策略三选一单选组键（G2 BG-02）。
pub const SETTINGS_STORAGE_MIGRATION_STRATEGY_RADIO_KEY: u64 =
    encode_action_key(KIND_MODAL_ACTION, 46);

/// 快捷键 JSON 导入弹窗根键（G1 BG-02）。
pub const SETTINGS_SHORTCUTS_IMPORT_MODAL_KEY: u64 = encode_action_key(KIND_MODAL_ACTION, 47);
/// 快捷键 JSON 导入弹窗确认按钮键（G1 BG-02）。
pub const SETTINGS_SHORTCUTS_IMPORT_CONFIRM_KEY: u64 = encode_action_key(KIND_MODAL_ACTION, 48);
/// 快捷键 JSON 导入弹窗取消按钮键（G1 BG-02）。
pub const SETTINGS_SHORTCUTS_IMPORT_CANCEL_KEY: u64 = encode_action_key(KIND_MODAL_ACTION, 49);

/// 全局搜索空结果态「清除搜索」按钮确定性节点键（G1 BG-12）。
pub const SETTINGS_SEARCH_CLEAR_KEY: u64 = encode_action_key(KIND_SEARCH_CLEAR, 0);
/// 清空全部最近使用强调色按钮确定性节点键（G1 BG-06）。
pub const SETTINGS_ACCENT_RECENT_CLEAR_KEY: u64 = encode_action_key(KIND_ACCENT_RECENT_CLEAR, 0);
/// 清空全部最近使用背景图片按钮确定性节点键（G1 BG-07）。
pub const SETTINGS_BG_RECENT_PICTURE_CLEAR_KEY: u64 =
    encode_action_key(KIND_BG_RECENT_PICTURE_CLEAR, 0);
/// 幻灯片模式「预览下一张」按钮确定性节点键（G1 BG-11）。
pub const SETTINGS_BG_SLIDESHOW_NEXT_KEY: u64 = encode_action_key(KIND_BG_SLIDESHOW_NEXT, 0);
/// 打开快捷键 JSON 导入弹窗按钮确定性节点键（G1 BG-02）。
pub const SETTINGS_SHORTCUTS_IMPORT_OPEN_KEY: u64 = encode_action_key(KIND_SHORTCUT_IMPORT_OPEN, 0);

/// 最近使用强调色右键菜单确定性节点键。
pub const SETTINGS_ACCENT_RECENT_CONTEXT_MENU_KEY: u64 = const_fnv1a_hash(
    "unbound_settings.appearance.accent_recent_context_menu",
    0,
    0,
);

/// 最近使用背景图片卡片右键菜单确定性节点键。
pub const SETTINGS_BG_RECENT_PICTURE_CONTEXT_MENU_KEY: u64 = const_fnv1a_hash(
    "unbound_settings.background.recent_picture_context_menu",
    0,
    0,
);

/// 最近使用背景图片横向缩略图历史条滚动容器确定性节点键。
pub const SETTINGS_BG_RECENT_PICTURE_STRIP_SCROLL_KEY: u64 = const_fnv1a_hash(
    "unbound_settings.background.recent_picture_strip_scroll",
    0,
    0,
);

/// 派生删除单条最近使用背景图片按钮确定性节点键（G1 BG-07）。
#[must_use]
pub const fn settings_bg_recent_picture_remove_key(idx: usize) -> u64 {
    encode_action_key(KIND_BG_RECENT_PICTURE_REMOVE, idx as u32)
}

/// 派生快捷键单条键位解绑按钮确定性节点键（G1 BG-03）。
#[must_use]
pub fn settings_shortcut_unbind_key(command_id: &str, binding_idx: usize) -> u64 {
    let h = const_fnv1a_hash(command_id.trim(), 0x5C07_0001, binding_idx as u32);
    encode_action_key(KIND_SHORTCUT_UNBIND_ONE, (h ^ (h >> 32)) as u32)
}

/// 派生快捷键单命令恢复默认按钮确定性节点键（G1 BG-03）。
#[must_use]
pub fn settings_shortcut_reset_command_key(command_id: &str) -> u64 {
    let h = const_fnv1a_hash(command_id.trim(), 0x5C07_0002, 0);
    encode_action_key(KIND_SHORTCUT_RESET_ONE, (h ^ (h >> 32)) as u32)
}

/// 基于声明式设置项或分节标识计算确定性 32 位哈希载荷。
#[must_use]
pub fn declarative_setting_hash(setting_id: &str) -> u32 {
    let h = const_fnv1a_hash(setting_id.trim(), 0xDEC1_A2A7, 0);
    (h ^ (h >> 32)) as u32
}

/// 派生声明式设置项卡片容器确定性键（供高亮与 `request_bring_into_view` 滚动定位锚定）。
#[must_use]
pub fn declarative_item_card_key(setting_id: &str) -> u64 {
    mix_key(
        const_fnv1a_hash(setting_id.trim(), 0xDEC1_CA2D, 0),
        0x5E77_CA2D,
    )
}

/// 派生声明式设置项主交互控件的确定性节点键（`Select` / `Slider` / `TextInput` / `SecretInput` / `NumberInput` / `ColorPicker` / `PathPicker`）。
#[must_use]
pub fn declarative_control_key(setting_id: &str) -> u64 {
    encode_action_key(
        KIND_DECLARATIVE_CONTROL,
        declarative_setting_hash(setting_id),
    )
}

/// 派生声明式 `Toggle` 布尔开关的确定性节点键。
#[must_use]
pub fn declarative_toggle_key(setting_id: &str) -> u64 {
    encode_action_key(
        KIND_DECLARATIVE_TOGGLE,
        declarative_setting_hash(setting_id),
    )
}

/// 派生声明式设置项「单项重置」按钮的确定性节点键。
#[must_use]
pub fn declarative_item_reset_key(setting_id: &str) -> u64 {
    encode_action_key(
        KIND_DECLARATIVE_RESET_ITEM,
        declarative_setting_hash(setting_id),
    )
}

/// 派生声明式设置项「非默认状态圆点指示」的确定性节点键。
#[must_use]
pub fn declarative_modified_dot_key(setting_id: &str) -> u64 {
    mix_key(declarative_item_card_key(setting_id), 0x0D07_0001)
}

/// 派生声明式 `NumberInput` 步减按钮的确定性节点键。
#[must_use]
pub fn declarative_number_dec_key(setting_id: &str) -> u64 {
    encode_action_key(
        KIND_DECLARATIVE_NUMBER_DEC,
        declarative_setting_hash(setting_id),
    )
}

/// 派生声明式 `NumberInput` 步增按钮的确定性节点键。
#[must_use]
pub fn declarative_number_inc_key(setting_id: &str) -> u64 {
    encode_action_key(
        KIND_DECLARATIVE_NUMBER_INC,
        declarative_setting_hash(setting_id),
    )
}

/// 派生声明式分节折叠卡（`SettingsExpander`）的确定性节点键。
#[must_use]
pub fn declarative_expander_key(section_id: &str) -> u64 {
    encode_action_key(
        KIND_DECLARATIVE_EXPANDER,
        declarative_setting_hash(section_id),
    )
}

/// 派生声明式交互动作按钮（如快捷键录制器）的确定性节点键。
#[must_use]
pub fn declarative_action_key(setting_id: &str) -> u64 {
    encode_action_key(
        KIND_DECLARATIVE_ACTION,
        declarative_setting_hash(setting_id),
    )
}
