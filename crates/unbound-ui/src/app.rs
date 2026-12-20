//! 开箱即用的桌面应用宿主（`UnboundApp` + `run_app`）。
//!
//! 封装了外部桌面应用最容易出错的全部基础设施：
//! - 默认启用无边框自绘正式标题栏（`TitleBarChrome` + 三枚独立 46×32 `WindowCaptionButton` +
//!   可选 16px 左侧应用图标 + 拖拽/双击最大化/Win11 Snap Layout 热区）；
//! - 默认启用 Windows 11 Mica 云母后景与系统主题跟随（`BackdropPreference::Mica` +
//!   `ThemePreference::System`），不支持的环境自动无感退回不透明底色与不透明标题栏；
//! - 内置单窗口同宿启动画面（`SplashConfig`）与零白屏首帧保护（建窗初始隐藏，首帧提交后显示）；
//! - 自动初始化 Vulkan 1.3 设备、表面、交换链、`AtlasSet`（R8/RGBA8 字形图集）与 `ThemeSet::default_set()`；
//! - 内置 `FramePacer` 静止零渲染节流，仅在界面脏、尺寸变化或后台通过 `WakeHandle` 唤醒时绘制；
//! - 窗口关闭时自动 `wait_idle()` 并按逆序安全销毁全部 GPU 资源。

use std::time::{Duration, Instant};

use unbound_app::console_capture::{ConsoleCaptureConfig, install_console_capture};
#[cfg(feature = "control-plane")]
pub use unbound_app::control_plane::ControlPlaneConfig;
#[cfg(feature = "control-plane")]
use unbound_app::control_plane::{
    ControlPlaneGateway, FacadeControlHost, ResizeOutcome, ResizeRequest, WindowSummary,
};
use unbound_app::icon::AppIcon;
use unbound_app::scale_osd::{
    MANAGED_SCALE_OSD_KEY, ManagedScaleOsd, ScaleOsdButton, ScaleOsdConfig, ScaleOsdFrame,
};
pub use unbound_app::splash::WakeHandle;
use unbound_app::splash::{SplashConfig, SplashController, SplashFrame, StartupHandle};
use unbound_app::{
    AppContext as RuntimeAppContext, AppEvent, Application, DirtyFlags, Edges, EventOutcome,
    LayoutDirection, LayoutQuery, ViewBuilder,
};
#[cfg(test)]
use unbound_app::{BackdropInputs, BackdropPlan, BackdropSelection, BackdropSource, MaterialKind};
use unbound_app::{DEFAULT_BACKDROP_STRENGTH, sanitize_backdrop_strength};
pub use unbound_app::{
    CommandRisk, ControlCommandSpec, ControlPlanePolicy, ControlPlaneTransport, CustomControlInfo,
    ViewportPassFactory,
};
use unbound_devtools::DevToolsPolicy;
#[cfg(test)]
use unbound_gpu::swapchain::{CompositeAlphaMode, PresentConfig};
#[cfg(windows)]
use unbound_gpu::{Gpu, GpuConfig};
use unbound_icons::IconAtlas;
use unbound_math::{Rect, Vec2};
use unbound_platform::backend::PlatformWindow;
use unbound_platform::clipboard::SystemClipboard;
use unbound_platform::window::{
    Modifiers, PlatformKey, SurfaceAlpha, WindowConfig, WindowCornerPreference,
};
use unbound_platform::{WindowBackdropMaterial, system_prefers_dark_mode};
use unbound_platform::{FrameHeadroomSnapshot, FramePacingConfig, FramePacingTelemetry};
use unbound_theme::ThemeKind;
use unbound_widgets::title_bar::{
    TITLE_BAR_CAPTION_WIDTH, TITLE_BAR_HEIGHT, TITLE_BAR_MIN_DRAG_WIDTH, TitleBarBackdropMode,
    TitleBarHeight, WindowCaptionButton, WindowCaptionButtons,
};

use crate::canvas::UiCanvas;
use crate::text::TextSystem;

/// 自绘标题栏默认逻辑高度（与 Win11 `AppWindowTitleBar` 紧凑高度 `32px` 对齐）。
pub const DEFAULT_TITLE_BAR_HEIGHT: f32 = TITLE_BAR_HEIGHT;
/// 标题栏左侧应用图标逻辑边长（16×16）。
const TITLE_BAR_ICON_SIZE: f32 = 16.0;
/// 标题栏左侧内边距。
const TITLE_BAR_LEFT_PADDING: f32 = 12.0;
/// 内置只读自定义控件自省控制面命令名称。
pub const CONTROL_INSPECT_COMMAND: &str = "app.control.inspect";
/// 内置自定义控件语义动作控制面命令名称。
pub const CONTROL_ACTION_COMMAND: &str = "app.control.action";
/// 外部控制面活动微提示徽章的自动淡出保留时长（收到外部指令后维持显示 3 秒）。
pub const CONTROL_INDICATOR_TTL: Duration = Duration::from_secs(3);
/// 门面主窗口在控制面网关中的固定窗口 ID。
#[cfg(feature = "control-plane")]
const MAIN_WINDOW_ID: u64 = 1;

/// 判定当前时刻是否应当显示窗口右下角的外部控制面微提示徽章。
///
/// 仅当开关已启用、存在最近一次外部控制面活动时间戳且距今严格小于 [`CONTROL_INDICATOR_TTL`] 时返回 `true`。
#[must_use]
pub fn is_control_indicator_visible(
    enabled: bool,
    last_activity: Option<Instant>,
    now: Instant,
) -> bool {
    if !enabled {
        return false;
    }
    last_activity.is_some_and(|at| now.saturating_duration_since(at) < CONTROL_INDICATOR_TTL)
}

/// 窗口后景材质偏好。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BackdropPreference {
    /// Windows 11 标准云母材质（默认值；不支持环境自动无感退回不透明底色）。
    #[default]
    Mica,
    /// 高浓度云母标签页材质（`DWMSBT_TABBEDWINDOW`）。
    Tabbed,
    /// 桌面亚克力毛玻璃材质（`DWMSBT_TRANSIENTWINDOW`）。
    Acrylic,
    /// 跟随系统默认策略（`DWMSBT_AUTO`）。
    System,
    /// 纯透明无系统材质（按像素 Alpha 合成透视桌面，关闭系统圆角）。
    Transparent,
    /// 禁用窗口级透明后景，始终使用不透明主题表面底色。
    None,
}

impl BackdropPreference {
    /// 转换为平台层 DWM 材质枚举；`None` 表示关闭后景材质。
    #[must_use]
    pub const fn to_window_backdrop(self) -> Option<WindowBackdropMaterial> {
        match self {
            Self::Mica => Some(WindowBackdropMaterial::Mica),
            Self::Tabbed => Some(WindowBackdropMaterial::Tabbed),
            Self::Acrylic => Some(WindowBackdropMaterial::Acrylic),
            Self::System => Some(WindowBackdropMaterial::System),
            Self::Transparent => Some(WindowBackdropMaterial::Transparent),
            Self::None => None,
        }
    }

    /// 从平台层 DWM 材质枚举反向解析门面后景偏好。
    #[must_use]
    pub const fn from_window_backdrop(material: Option<WindowBackdropMaterial>) -> Self {
        match material {
            Some(WindowBackdropMaterial::Mica) => Self::Mica,
            Some(WindowBackdropMaterial::Tabbed) => Self::Tabbed,
            Some(WindowBackdropMaterial::Acrylic) => Self::Acrylic,
            Some(WindowBackdropMaterial::System) => Self::System,
            Some(WindowBackdropMaterial::Transparent) => Self::Transparent,
            Some(WindowBackdropMaterial::None) | None => Self::None,
        }
    }
}

/// 统一复用 `unbound-theme` 三态主题偏好（零兼容壳）。
pub use unbound_theme::ThemePreference;

/// 结合系统深浅色探测结果与回退主题解析生效的 [`ThemeKind`]。
#[must_use]
const fn resolve_theme_preference(
    preference: ThemePreference,
    system_dark: Option<bool>,
    fallback: ThemeKind,
) -> ThemeKind {
    match preference {
        ThemePreference::System => match system_dark {
            Some(dark) => preference.resolve(dark),
            None => fallback,
        },
        ThemePreference::Dark | ThemePreference::Light | ThemePreference::HighContrast => {
            preference.resolve(false)
        }
    }
}

/// 高层自绘标题栏声明式配置（高度档位、图标、副标题、三键显隐与后景材质模式）。
#[derive(Debug, Clone, PartialEq)]
pub struct TitleBarConfig {
    /// 是否启用框架自绘无边框标题栏（默认 `true`）。
    pub enabled: bool,
    /// 标题栏高度预设或自定义逻辑像素高度（默认 [`TitleBarHeight::Compact`] = 32px）。
    pub height: TitleBarHeight,
    /// 是否在标题栏左侧显示 16px 应用图标（默认 `true`）。
    pub show_icon: bool,
    /// 可选静态副标题文本（当 [`UnboundApp::subtitle`] 为空时生效）。
    pub subtitle: Option<String>,
    /// 是否显示最小化按钮（默认 `true`）。
    pub show_minimize: bool,
    /// 是否显示最大化/还原按钮并启用双击最大化与 Win11 Snap Layout（默认 `true`）。
    pub show_maximize: bool,
    /// 是否显示关闭按钮（默认 `true`）。
    pub show_close: bool,
    /// 标题栏背景材质填充模式（默认 [`TitleBarBackdropMode::Auto`]）。
    pub backdrop_mode: TitleBarBackdropMode,
}

impl Default for TitleBarConfig {
    fn default() -> Self {
        Self::new()
    }
}

impl TitleBarConfig {
    /// 创建默认自绘标题栏配置（紧凑 32px、三键全开、自动跟随系统后景）。
    #[must_use]
    pub const fn new() -> Self {
        Self {
            enabled: true,
            height: TitleBarHeight::Compact,
            show_icon: true,
            subtitle: None,
            show_minimize: true,
            show_maximize: true,
            show_close: true,
            backdrop_mode: TitleBarBackdropMode::Auto,
        }
    }

    /// 设置是否启用自绘无边框标题栏。
    #[must_use]
    pub const fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    /// 设置标题栏高度档位。
    #[must_use]
    pub const fn height(mut self, height: TitleBarHeight) -> Self {
        self.height = height;
        self
    }

    /// 设置是否显示左侧 16px 应用图标。
    #[must_use]
    pub const fn show_icon(mut self, show: bool) -> Self {
        self.show_icon = show;
        self
    }

    /// 设置标题栏静态副标题文本。
    #[must_use]
    pub fn subtitle(mut self, subtitle: impl Into<String>) -> Self {
        self.subtitle = Some(subtitle.into());
        self
    }

    /// 设置是否显示最小化按钮。
    #[must_use]
    pub const fn show_minimize(mut self, show: bool) -> Self {
        self.show_minimize = show;
        self
    }

    /// 设置是否显示最大化/还原按钮。
    #[must_use]
    pub const fn show_maximize(mut self, show: bool) -> Self {
        self.show_maximize = show;
        self
    }

    /// 设置是否显示关闭按钮。
    #[must_use]
    pub const fn show_close(mut self, show: bool) -> Self {
        self.show_close = show;
        self
    }

    /// 设置标题栏背景填充模式。
    #[must_use]
    pub const fn backdrop_mode(mut self, mode: TitleBarBackdropMode) -> Self {
        self.backdrop_mode = mode;
        self
    }

    /// 解析标题栏生效逻辑像素高度（禁用时为 `0.0`）。
    #[must_use]
    pub fn resolved_height(&self) -> f32 {
        if self.enabled { self.height.px() } else { 0.0 }
    }

    /// 解析标题栏窗口控制按钮组的生效逻辑像素宽度（来源于 [`WindowCaptionButtons::total_width`]；
    /// 禁用自绘标题栏或无可见按钮时返回 `0.0`）。
    #[must_use]
    pub fn resolved_caption_buttons_width(&self) -> f32 {
        if !self.enabled {
            return 0.0;
        }
        WindowCaptionButtons::new()
            .height(self.height.px())
            .show_minimize(self.show_minimize)
            .show_maximize(self.show_maximize)
            .show_close(self.show_close)
            .total_width()
    }

    /// 根据当前后景填充模式与窗口系统后景激活态解析标题栏是否保持透明。
    #[must_use]
    pub const fn resolve_transparent(&self, backdrop_active: bool) -> bool {
        match self.backdrop_mode {
            TitleBarBackdropMode::Auto => backdrop_active,
            TitleBarBackdropMode::Transparent => true,
            TitleBarBackdropMode::SolidSurface => false,
        }
    }
}

/// 窗口启动配置（默认启用无边框自绘标题栏、Mica 云母后景、跟随系统主题、框架默认图标与启动画面）。
#[derive(Debug, Clone)]
pub struct AppConfig {
    /// 窗口标题。
    pub title: String,
    /// 初始逻辑宽度。
    pub width: u32,
    /// 初始逻辑高度。
    pub height: u32,
    /// 最小逻辑宽度。
    pub min_width: u32,
    /// 最小逻辑高度。
    pub min_height: u32,
    /// 当 `theme_preference` 为 `System` 且平台无法探测系统主题时的回退主题。
    pub initial_theme: ThemeKind,
    /// 主题偏好（默认跟随操作系统 [`ThemePreference::System`]）。
    pub theme_preference: ThemePreference,
    /// 窗口后景材质偏好（默认启用 [`BackdropPreference::Mica`]）。
    pub backdrop: BackdropPreference,
    /// 窗口后景材质效果强度（连续范围 `0.0..=1.0`，默认 `1.0` 表示 `100%` 标准强度；`0.0` 等效主题不透明底色）。
    pub backdrop_strength: f32,
    /// 是否启用框架默认无边框自绘标题栏（默认开启 `true`）。
    pub custom_title_bar: bool,
    /// 应用图标（为 `None` 时自动兜底使用 [`AppIcon::framework_default`]）。
    pub icon: Option<AppIcon>,
    /// 是否在自绘标题栏左侧显示 16px 应用图标（默认开启 `true`）。
    pub show_title_bar_icon: bool,
    /// 自绘标题栏细粒度配置（高度档位、副标题、三键显隐与后景材质模式）。
    pub title_bar: TitleBarConfig,
    /// 单窗口同宿启动画面配置（默认开启）。
    pub splash: SplashConfig,
    /// 窗口圆角偏好（默认 [`WindowCornerPreference::Default`]）。
    pub corner_preference: WindowCornerPreference,
    /// 无边框窗口是否启用 1px 顶边 DWM 阴影扩展（默认 `true`）。
    pub borderless_shadow: bool,
    /// 内置控制面网关启用策略（默认 [`ControlPlanePolicy::Enabled`]）。
    pub control_plane_policy: ControlPlanePolicy,
    /// 控制面实例发现清单使用的应用名覆盖（默认 `None`，启动时自动从 `title` 或可执行文件名派生合法 slug）。
    pub control_plane_app_name: Option<String>,
    /// 控制面网关传输模式（默认 [`ControlPlaneTransport::LocalIpc`] 本地无端口 IPC）。
    pub control_plane_transport: ControlPlaneTransport,
    /// 收到外部控制面指令时是否在窗口右下角显示非侵入式微提示徽章（默认 `true`）。
    pub show_control_indicator: bool,
    /// 可选进程内无控制台输出捕获配置（默认 `None`，遵循 ADR-0068 显式按需启用）。
    pub console_capture: Option<ConsoleCaptureConfig>,
    /// 轻量内置 Console 抽屉热键策略（`F12` / `Ctrl+Shift+I`，默认 [`DevToolsPolicy::Enabled`]）。
    pub devtools_policy: DevToolsPolicy,
    /// 宿主右键菜单尾部系统组「复制截图」项注入策略（默认 [`unbound_app::ContextMenuScreenshotPolicy::FollowDevTools`]）。
    pub context_menu_screenshot_policy: unbound_app::ContextMenuScreenshotPolicy,
    /// 运行时托管的界面缩放浮层（`ScaleOsd`）配置（默认开启、居中、应用内亚克力，ADR-0081）。
    pub scale_osd: ScaleOsdConfig,
    /// 双预算动态帧率节拍与呈现同步配置（默认常规对齐当前显示器、主动交互无限制低延迟）。
    pub frame_pacing: FramePacingConfig,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            title: String::from("Unbound UI App"),
            width: 1120,
            height: 720,
            min_width: 640,
            min_height: 420,
            initial_theme: ThemeKind::Dark,
            theme_preference: ThemePreference::System,
            backdrop: BackdropPreference::Mica,
            backdrop_strength: DEFAULT_BACKDROP_STRENGTH,
            custom_title_bar: true,
            icon: None,
            show_title_bar_icon: true,
            title_bar: TitleBarConfig::default(),
            splash: SplashConfig::default(),
            corner_preference: WindowCornerPreference::Default,
            borderless_shadow: true,
            control_plane_policy: ControlPlanePolicy::Enabled,
            control_plane_app_name: None,
            control_plane_transport: ControlPlaneTransport::LocalIpc,
            show_control_indicator: true,
            console_capture: None,
            devtools_policy: DevToolsPolicy::Enabled,
            context_menu_screenshot_policy: unbound_app::ContextMenuScreenshotPolicy::default(),
            scale_osd: ScaleOsdConfig::default(),
            frame_pacing: FramePacingConfig::default(),
        }
    }
}

impl AppConfig {
    /// 配置窗口双预算动态帧率节拍与呈现同步策略。
    #[must_use]
    pub const fn with_frame_pacing(mut self, frame_pacing: FramePacingConfig) -> Self {
        self.frame_pacing = frame_pacing;
        self
    }

    /// 设置窗口后景材质偏好（默认 [`BackdropPreference::Mica`]）。
    #[must_use]
    pub const fn with_backdrop(mut self, backdrop: BackdropPreference) -> Self {
        self.backdrop = backdrop;
        self
    }

    /// 设置窗口后景效果强度（非有限值回退 `1.0`，其余钳制至 `0.0..=1.0`）。
    #[must_use]
    pub fn with_backdrop_strength(mut self, strength: f32) -> Self {
        self.backdrop_strength = sanitize_backdrop_strength(strength);
        self
    }

    /// 返回规范化后的窗口后景效果强度（非有限值回退 `1.0`，其余钳制至 `0.0..=1.0`）。
    #[must_use]
    pub fn effective_backdrop_strength(&self) -> f32 {
        sanitize_backdrop_strength(self.backdrop_strength)
    }

    /// 配置自绘标题栏高度、副标题、按钮显隐与材质策略。
    #[must_use]
    pub fn with_title_bar(mut self, title_bar: TitleBarConfig) -> Self {
        self.custom_title_bar = title_bar.enabled;
        self.show_title_bar_icon = title_bar.show_icon;
        self.title_bar = title_bar;
        self
    }

    /// 设置窗口圆角偏好（映射至 Win11 `DWMWA_WINDOW_CORNER_PREFERENCE`）。
    #[must_use]
    pub const fn with_corner_preference(mut self, preference: WindowCornerPreference) -> Self {
        self.corner_preference = preference;
        self
    }

    /// 设置无边框窗口是否启用 1px 顶边 DWM 阴影扩展。
    #[must_use]
    pub const fn with_borderless_shadow(mut self, enabled: bool) -> Self {
        self.borderless_shadow = enabled;
        self
    }

    /// 设置内置控制面网关启用策略（`Auto` / `Enabled` / `Disabled`）。
    #[must_use]
    pub const fn with_control_plane_policy(mut self, policy: ControlPlanePolicy) -> Self {
        self.control_plane_policy = policy;
        self
    }

    /// 显式关闭内置控制面网关。
    #[must_use]
    pub const fn disable_control_plane(mut self) -> Self {
        self.control_plane_policy = ControlPlanePolicy::Disabled;
        self
    }

    /// 显式指定控制面实例发现清单的应用名称（将规范化为合法 slug）。
    #[must_use]
    pub fn with_control_plane_app_name(mut self, name: impl Into<String>) -> Self {
        self.control_plane_app_name = Some(name.into());
        self
    }

    /// 设置控制面网关传输模式（默认 [`ControlPlaneTransport::LocalIpc`] 本地无端口 IPC）。
    #[must_use]
    pub const fn with_control_plane_transport(mut self, transport: ControlPlaneTransport) -> Self {
        self.control_plane_transport = transport;
        self
    }

    /// 设置收到外部控制面指令时是否显示右下角微提示徽章（默认 `true`）。
    #[must_use]
    pub const fn with_control_indicator(mut self, show: bool) -> Self {
        self.show_control_indicator = show;
        self
    }

    /// 配置并在应用启动前自动安装进程内标准输出与日志捕获器。
    #[must_use]
    pub fn with_console_capture(mut self, config: ConsoleCaptureConfig) -> Self {
        self.console_capture = Some(config);
        self
    }

    /// 使用默认策略启用进程内标准输出与日志捕获（捕获 stdout/stderr/log 并保留终端分流）。
    #[must_use]
    pub fn with_default_console_capture(mut self) -> Self {
        self.console_capture = Some(ConsoleCaptureConfig::default());
        self
    }

    /// 设置内置 Console 抽屉热键策略（`Enabled` / `HotkeyOnly` / `Disabled`）。
    #[must_use]
    pub const fn with_devtools_policy(mut self, policy: DevToolsPolicy) -> Self {
        self.devtools_policy = policy;
        self
    }

    /// 配置宿主右键菜单尾部系统组「复制截图」项注入策略。
    #[must_use]
    pub const fn with_context_menu_screenshot_policy(
        mut self,
        policy: unbound_app::ContextMenuScreenshotPolicy,
    ) -> Self {
        self.context_menu_screenshot_policy = policy;
        self
    }

    /// 配置运行时托管的界面缩放浮层（开关、9 宫格锚点、倒计时、尺寸与 `Ctrl+滚轮` 缩放等）。
    #[must_use]
    pub const fn with_scale_osd(mut self, scale_osd: ScaleOsdConfig) -> Self {
        self.scale_osd = scale_osd;
        self
    }

    /// 显式关闭运行时托管的界面缩放浮层。
    #[must_use]
    pub fn disable_scale_osd(mut self) -> Self {
        self.scale_osd = ScaleOsdConfig::disabled();
        self
    }
}

#[derive(Debug, Clone)]
enum PendingContextOp {
    SetUiScale(f32),
    SetUiScaleSilent(f32),
    StepUiScale(i32),
    SetScaleOsdEnabled(bool),
    SetScaleOsdConfig(ScaleOsdConfig),
    DismissScaleOsd,
    SetTheme(ThemeKind),
    SetTransparencyEnabled(bool),
    SetSurfaceStyle(unbound_theme::SurfaceStyle),
    SetWindowOuterRect(unbound_platform::ScreenRect),
    SetWindowMinSize(Option<(u32, u32)>),
    SetWindowMaxSize(Option<(u32, u32)>),
    SetWindowMaximized {
        maximized: bool,
        normal_bounds: Option<unbound_platform::ScreenRect>,
    },
    SetCornerSettings(unbound_theme::CornerSettings),
    SetTabSizing(unbound_theme::TabSizingSettings),
    SetCornerPreference(unbound_platform::WindowCornerPreference),
    SetBackdrop(BackdropPreference),
    SetBackdropStrength(f32),
    SetMotionPolicy(unbound_app::MotionPolicy),
    ApplyMotionSettings(unbound_theme::MotionSettings),
    SetLoadingFeedbackPolicy(unbound_theme::LoadingFeedbackPolicy),
    ApplyLoadingFeedbackSettings(unbound_theme::LoadingFeedbackSettings),
    SetSingleClickCooldownMs(u32),
    BeginDataDrag(unbound_workspace::DragPayloadSummary),
    UpdateDataDrag {
        summary: Option<unbound_workspace::DragPayloadSummary>,
        cursor: Option<Vec2>,
        effect: Option<unbound_workspace::DropEffect>,
    },
    EndDataDrag,
    CancelDataDrag,
    HideWindowAfterPresent,
    MinimizeWindowAfterPresent,
    HideWindowAfterImmediateCloak,
    SetContentShieldPolicy(unbound_platform::WindowContentShieldPolicy),
    SetContentShieldActive {
        active: bool,
        iconic_placeholder: Option<unbound_platform::IconicPlaceholderSpec>,
    },
    SetContentShieldIconicSpec(unbound_platform::IconicPlaceholderSpec),
    HideTargetWindowAfterImmediateCloak(unbound_platform::WindowId),
    SetTargetContentShieldPolicy {
        target: unbound_platform::WindowId,
        policy: unbound_platform::WindowContentShieldPolicy,
    },
    SetTargetContentShieldActive {
        target: unbound_platform::WindowId,
        active: bool,
        iconic_placeholder: Option<unbound_platform::IconicPlaceholderSpec>,
    },
}

/// 传递给业务应用的只读/交互上下文。
#[derive(Debug)]
pub struct AppContext {
    viewport: Rect,
    physical_size: (u32, u32),
    cursor: Vec2,
    scale: f32,
    ui_scale: f32,
    theme: ThemeKind,
    system_accent: Option<unbound_math::Color>,
    transparency_enabled: bool,
    surface_style: unbound_theme::SurfaceStyle,
    corner_settings: unbound_theme::CornerSettings,
    tab_sizing: unbound_theme::TabSizingSettings,
    pending_corner_preference: Option<unbound_platform::WindowCornerPreference>,
    motion_policy: unbound_app::MotionPolicy,
    loading_feedback_policy: unbound_theme::LoadingFeedbackPolicy,
    single_click_cooldown_ms: u32,
    reduced_motion: bool,
    title_bar_height: f32,
    caption_buttons_width: f32,
    layout_direction: LayoutDirection,
    console_drawer_height: f32,
    backdrop: BackdropPreference,
    backdrop_strength: f32,
    backdrop_active: bool,
    window_focused: bool,
    window_active: bool,
    window_maximized: bool,
    supports_global_window_positioning: bool,
    dirty: bool,
    theme_dirty: bool,
    animation_requested: std::cell::Cell<bool>,
    scale_osd: ManagedScaleOsd,
    frame_pacing_config: FramePacingConfig,
    pending_frame_pacing_config: Option<FramePacingConfig>,
    pending_interactive_notify: bool,
    frame_pacing_telemetry: FramePacingTelemetry,
    frame_headroom: FrameHeadroomSnapshot,
    global_drag_state: unbound_workspace::GlobalDragState,
    last_drag_consumed_by_widget: bool,
    pending_ops: Vec<PendingContextOp>,
    wake: WakeHandle,
}

#[inline]
const fn default_facade_frame_pacing_telemetry(config: FramePacingConfig) -> FramePacingTelemetry {
    FramePacingTelemetry {
        display_refresh_hz: unbound_platform::DEFAULT_DISPLAY_REFRESH_HZ,
        effective_cap_hz: Some(unbound_platform::DEFAULT_DISPLAY_REFRESH_HZ),
        throttle_state: unbound_platform::RenderThrottleState::Active,
        present_sync_mode: config.present_sync_mode,
        actual_present_mode: None,
        interactive_boost_active: false,
        measured_present_fps: 0.0,
        gpu_frame_ms: None,
        gpu_blur_pass_ms: None,
        gpu_timestamp_supported: false,
        gpu_sample_seq: 0,
        cpu_frame_ms: 0.0,
    }
}

impl AppContext {
    /// 运行期更新当前窗口的双预算帧率节拍与呈现同步配置（单窗作用域，不隐式跨窗广播）。
    ///
    /// 若 `present_sync_mode` 发生变化，运行器将于下一帧触发干净的 Swapchain 重建；
    /// 其余参数变更零重建即时生效。
    pub fn set_frame_pacing_config(&mut self, config: FramePacingConfig) {
        self.frame_pacing_config = config;
        self.pending_frame_pacing_config = Some(config);
    }

    /// 返回当前生效或最近请求的帧率节拍配置。
    #[must_use]
    pub const fn frame_pacing_config(&self) -> FramePacingConfig {
        self.frame_pacing_config
    }

    /// 低频逃生口：显式声明当前正处于无 OS 输入事件驱动的延迟敏感交互态（如松手合成惯性首段或异步交互帧）。
    ///
    /// 常规鼠标点击、拖拽、滚轮、键盘长按及有效悬停标脏已由框架自动加速，无需业务代码手工打点。
    /// 运行器将其同步至当前窗口的 `FramePacer::note_interaction(now)`，刷新低延迟交互短尾窗口。
    pub fn notify_interactive(&mut self) {
        self.pending_interactive_notify = true;
    }

    /// 返回当前窗口只读帧率节拍遥测快照。
    #[must_use]
    pub const fn frame_pacing_telemetry(&self) -> FramePacingTelemetry {
        self.frame_pacing_telemetry
    }

    /// Returns the read-only frame headroom snapshot for the current window.
    #[must_use]
    pub const fn frame_headroom(&self) -> FrameHeadroomSnapshot {
        self.frame_headroom
    }

    /// 零拷贝只读访问当前窗口单一事实源的全局拖拽状态快照。
    #[must_use]
    pub const fn global_drag_state(&self) -> &unbound_workspace::GlobalDragState {
        &self.global_drag_state
    }

    /// 查询最近一次数据拖拽（OS 外部或应用内）是否已被框架内置控件（如 `PathPicker`）消费。
    #[must_use]
    pub const fn last_drag_consumed_by_widget(&self) -> bool {
        self.last_drag_consumed_by_widget
    }

    /// 开启进程内数据拖拽会话并写入结构化只读载荷摘要（零磁盘 I/O）。
    ///
    /// 若已有其他活跃拖拽会话占据仲裁槽位则返回 [`unbound_workspace::DragConflict`]。
    pub fn begin_data_drag(
        &mut self,
        summary: unbound_workspace::DragPayloadSummary,
    ) -> Result<(), unbound_workspace::DragConflict> {
        let requested = unbound_workspace::ActiveDragKind::DataDrag {
            source_window: Some(unbound_workspace::WindowId::new(0)),
            is_external: false,
        };
        if self.global_drag_state.kind.is_active() {
            return Err(unbound_workspace::DragConflict {
                active: self.global_drag_state.kind,
                requested,
            });
        }
        self.global_drag_state.kind = requested;
        self.global_drag_state.generation = self.global_drag_state.generation.saturating_add(1);
        self.global_drag_state.payload = Some(summary.clone());
        self.global_drag_state.cursor = Some([self.cursor.x, self.cursor.y]);
        self.global_drag_state.effect = unbound_workspace::DropEffect::Copy;
        self.global_drag_state.guard_phase = unbound_workspace::DragGuardPhase::Arming;
        self.global_drag_state.hovered_target = None;
        self.dirty = true;
        self.pending_ops
            .push(PendingContextOp::BeginDataDrag(summary));
        Ok(())
    }

    /// 更新当前活跃进程内数据拖拽的载荷摘要、光标位置或投放效果。
    pub fn update_data_drag(
        &mut self,
        summary: Option<unbound_workspace::DragPayloadSummary>,
        cursor: Option<Vec2>,
        effect: Option<unbound_workspace::DropEffect>,
    ) -> bool {
        if !self.global_drag_state.is_in_app_data_drag() {
            return false;
        }
        if let Some(ref next_summary) = summary {
            self.global_drag_state.payload = Some(next_summary.clone());
        }
        if let Some(pos) = cursor {
            self.global_drag_state.cursor = Some([pos.x, pos.y]);
        }
        if let Some(eff) = effect {
            self.global_drag_state.effect = eff;
        }
        self.global_drag_state.generation = self.global_drag_state.generation.saturating_add(1);
        self.dirty = true;
        self.pending_ops.push(PendingContextOp::UpdateDataDrag {
            summary,
            cursor,
            effect,
        });
        true
    }

    /// 正常结束当前活跃的进程内数据拖拽会话。
    pub fn end_data_drag(&mut self) -> bool {
        if !self.global_drag_state.is_in_app_data_drag() {
            return false;
        }
        self.global_drag_state.kind = unbound_workspace::ActiveDragKind::None;
        self.global_drag_state.generation = self.global_drag_state.generation.saturating_add(1);
        self.global_drag_state.payload = None;
        self.global_drag_state.cursor = None;
        self.global_drag_state.effect = unbound_workspace::DropEffect::None;
        self.global_drag_state.guard_phase = unbound_workspace::DragGuardPhase::Idle;
        self.global_drag_state.hovered_target = None;
        self.dirty = true;
        self.pending_ops.push(PendingContextOp::EndDataDrag);
        true
    }

    /// 立即取消当前活跃的数据拖拽会话。
    pub fn cancel_data_drag(&mut self) -> bool {
        if !self.global_drag_state.is_data_drag() {
            return false;
        }
        self.global_drag_state.kind = unbound_workspace::ActiveDragKind::None;
        self.global_drag_state.generation = self.global_drag_state.generation.saturating_add(1);
        self.global_drag_state.payload = None;
        self.global_drag_state.cursor = None;
        self.global_drag_state.effect = unbound_workspace::DropEffect::None;
        self.global_drag_state.guard_phase = unbound_workspace::DragGuardPhase::Idle;
        self.global_drag_state.hovered_target = None;
        self.dirty = true;
        self.pending_ops.push(PendingContextOp::CancelDataDrag);
        true
    }

    /// 取出应用排队的帧率节拍配置变更（由运行器或适配器消费）。
    pub(crate) fn take_pending_frame_pacing_config(&mut self) -> Option<FramePacingConfig> {
        self.pending_frame_pacing_config.take()
    }

    /// 取出并重置应用排队的主动交互声明标志（由运行器或适配器消费）。
    pub(crate) fn take_pending_interactive_notify(&mut self) -> bool {
        core::mem::take(&mut self.pending_interactive_notify)
    }

    /// 同步最新帧率节拍遥测快照至门面上下文。
    pub(crate) fn sync_frame_pacing_telemetry(&mut self, telemetry: FramePacingTelemetry) {
        self.frame_pacing_telemetry = telemetry;
    }

    /// Synchronizes the latest frame headroom snapshot into the facade context.
    pub(crate) fn sync_frame_headroom(&mut self, headroom: FrameHeadroomSnapshot) {
        self.frame_headroom = headroom;
    }

    /// 整个窗口的逻辑像素矩形。
    #[must_use]
    pub const fn viewport(&self) -> Rect {
        self.viewport
    }

    /// 扣除自绘标题栏与底部 Console 抽屉之后的内容区逻辑像素矩形。
    #[must_use]
    pub fn content_rect(&self) -> Rect {
        Rect::new(
            0.0,
            self.title_bar_height,
            self.viewport.size.x,
            (self.viewport.size.y - self.title_bar_height - self.console_drawer_height).max(0.0),
        )
    }

    /// 返回当前生效的自绘标题栏逻辑像素高度（禁用自绘标题栏时返回 `0.0`）。
    #[must_use]
    pub const fn title_bar_height(&self) -> f32 {
        self.title_bar_height
    }

    /// 返回当前标题栏窗口控制按钮组的动态逻辑像素宽度（无自定义标题栏或无可见三键时返回 `0.0`）。
    #[must_use]
    pub const fn caption_buttons_width(&self) -> f32 {
        self.caption_buttons_width
    }

    /// 返回当前阅读布局方向（LTR / RTL）。
    #[must_use]
    pub const fn layout_direction(&self) -> LayoutDirection {
        self.layout_direction
    }

    /// 设置当前阅读布局方向（供 RTL 场景下同步标题栏安全区避让方向）。
    pub fn set_layout_direction(&mut self, direction: LayoutDirection) {
        self.layout_direction = direction;
    }

    /// 返回当前标题栏与系统三键的安全区内边距（自动感知 LTR/RTL 阅读方向）。
    ///
    /// - 无自定义标题栏时返回 [`Edges::ZERO`]；
    /// - LTR 下：`top = title_bar_height`，`right = caption_buttons_width`，`left = 0.0`，`bottom = 0.0`；
    /// - RTL 下：`top = title_bar_height`，`left = caption_buttons_width`，`right = 0.0`，`bottom = 0.0`。
    #[must_use]
    pub fn title_bar_safe_insets(&self) -> Edges {
        let top = if self.title_bar_height.is_finite() && self.title_bar_height > 0.0 {
            self.title_bar_height
        } else {
            0.0
        };
        let caption_w =
            if self.caption_buttons_width.is_finite() && self.caption_buttons_width > 0.0 {
                self.caption_buttons_width
            } else {
                0.0
            };
        if top <= 0.0 && caption_w <= 0.0 {
            return Edges::ZERO;
        }
        match self.layout_direction {
            LayoutDirection::Ltr => Edges::ltrb(0.0, top, caption_w, 0.0),
            LayoutDirection::Rtl => Edges::ltrb(caption_w, top, 0.0, 0.0),
        }
    }

    /// 当前指针逻辑像素坐标。
    #[must_use]
    pub const fn cursor(&self) -> Vec2 {
        self.cursor
    }

    /// 当前 OS DPI 缩放因子。
    #[must_use]
    pub const fn scale(&self) -> f32 {
        self.scale
    }

    /// 当前主题类型（Dark / Light / HighContrast）。
    #[must_use]
    pub const fn theme(&self) -> ThemeKind {
        self.theme
    }

    /// 当前窗口后景材质偏好（默认 [`BackdropPreference::Mica`]）。
    #[must_use]
    pub const fn backdrop(&self) -> BackdropPreference {
        self.backdrop
    }

    /// 当前窗口后景效果强度（连续范围 `0.0..=1.0`，默认 `1.0`）。
    #[must_use]
    pub const fn backdrop_strength(&self) -> f32 {
        self.backdrop_strength
    }

    /// 当前窗口是否成功启用了原生半透明后景材质（如 Mica）。
    #[must_use]
    pub const fn is_backdrop_active(&self) -> bool {
        self.backdrop_active
    }

    /// 运行期切换窗口后景材质偏好，经 `PendingContextOp` 驱动底层窗口材质与清屏透明度同步。
    pub fn set_backdrop(&mut self, backdrop: BackdropPreference) {
        if self.backdrop != backdrop {
            self.backdrop = backdrop;
            self.dirty = true;
        }
        self.pending_ops
            .push(PendingContextOp::SetBackdrop(backdrop));
    }

    /// 运行期调整窗口后景效果强度（非有限值回退 `1.0`，其余钳制至 `0.0..=1.0`），
    /// 经 `PendingContextOp` 驱动运行期清屏透明度同步。
    pub fn set_backdrop_strength(&mut self, strength: f32) {
        let sanitized = sanitize_backdrop_strength(strength);
        if (self.backdrop_strength - sanitized).abs() > 1e-6 {
            self.backdrop_strength = sanitized;
            self.dirty = true;
        }
        self.pending_ops
            .push(PendingContextOp::SetBackdropStrength(sanitized));
    }

    /// 最近一次从操作系统收到的系统强调色（若尚未收到变更事件则为 `None`）。
    #[must_use]
    pub const fn system_accent(&self) -> Option<unbound_math::Color> {
        self.system_accent
    }

    /// 操作系统当前的透明效果开关状态（只读系统策略信号，默认为 `true`）。
    #[must_use]
    pub const fn transparency_enabled(&self) -> bool {
        self.transparency_enabled
    }

    /// 当前全局表面材质风格（默认 [`unbound_theme::SurfaceStyle::Acrylic`]，ADR-0085）。
    #[must_use]
    pub const fn surface_style(&self) -> unbound_theme::SurfaceStyle {
        self.surface_style
    }

    /// 当前窗口是否处于激活聚焦态。
    #[must_use]
    pub const fn is_focused(&self) -> bool {
        self.window_focused
    }

    /// 当前顶层窗口是否处于激活态（与键盘焦点 `is_focused` 解耦）。
    #[must_use]
    pub const fn is_active(&self) -> bool {
        self.window_active
    }

    /// 当前窗口是否处于最大化状态。
    #[must_use]
    pub const fn is_maximized(&self) -> bool {
        self.window_maximized
    }

    /// 当前窗口后端是否支持客户端显式指定全局屏幕坐标定位。
    ///
    /// - Win32 与 X11 返回 `true`；
    /// - Wayland 返回 `false`（上层应安全降级为仅尺寸调整）。
    #[must_use]
    pub const fn supports_global_window_positioning(&self) -> bool {
        self.supports_global_window_positioning
    }

    /// 原子设置当前标准窗口外框在屏幕坐标系中的物理矩形（单次系统调用，避免位置与尺寸分步闪烁）。
    pub fn set_window_outer_rect_current(&mut self, rect: unbound_platform::ScreenRect) {
        self.pending_ops
            .push(PendingContextOp::SetWindowOuterRect(rect));
        self.dirty = true;
    }

    /// 运行时动态更新当前窗口最小逻辑尺寸（传入 `None` 表示取消最小尺寸限制）。
    pub fn set_window_min_size(&mut self, min_size: Option<(u32, u32)>) {
        self.pending_ops
            .push(PendingContextOp::SetWindowMinSize(min_size));
    }

    /// 运行时动态更新当前窗口最大逻辑尺寸（传入 `None` 表示取消最大尺寸限制）。
    pub fn set_window_max_size(&mut self, max_size: Option<(u32, u32)>) {
        self.pending_ops
            .push(PendingContextOp::SetWindowMaxSize(max_size));
    }

    /// 设置当前原生窗口的最大化状态。
    pub fn set_window_maximized(&mut self, maximized: bool) {
        self.pending_ops.push(PendingContextOp::SetWindowMaximized {
            maximized,
            normal_bounds: None,
        });
        self.dirty = true;
    }

    /// 设置当前原生窗口最大化或还原状态，并可选附带退出最大化时的原子正常态物理外框。
    pub fn set_window_maximized_with_bounds(
        &mut self,
        maximized: bool,
        normal_bounds: Option<unbound_platform::ScreenRect>,
    ) {
        self.pending_ops.push(PendingContextOp::SetWindowMaximized {
            maximized,
            normal_bounds,
        });
        self.dirty = true;
    }

    /// 请求先渲染 1 帧干净画面并完成 `present` 后再隐藏当前窗口（ADR-0092）。
    pub fn hide_window_after_present(&mut self) {
        self.pending_ops
            .push(PendingContextOp::HideWindowAfterPresent);
        self.dirty = true;
    }

    /// 请求先渲染 1 帧干净画面并完成 `present` 后再最小化当前窗口。
    pub fn minimize_window_after_present(&mut self) {
        self.pending_ops
            .push(PendingContextOp::MinimizeWindowAfterPresent);
        self.dirty = true;
    }

    /// 立即施加 `DWMWA_CLOAK` 同步隐身并隐藏当前窗口，同时标记下次显现前强制净帧呈像。
    pub fn hide_window_after_immediate_cloak(&mut self) {
        self.pending_ops
            .push(PendingContextOp::HideWindowAfterImmediateCloak);
        self.dirty = true;
    }

    /// 更新当前窗口的自动内容护盾策略（纯内存零磁盘 I/O，默认全关闭）。
    pub fn set_content_shield_policy(
        &mut self,
        policy: unbound_platform::WindowContentShieldPolicy,
    ) {
        self.pending_ops
            .push(PendingContextOp::SetContentShieldPolicy(policy));
    }

    /// 切换当前窗口的内容护盾激活态，并可选附带护盾态 Iconic 占位缩略图规格。
    pub fn set_content_shield_active(
        &mut self,
        active: bool,
        iconic_placeholder: Option<unbound_platform::IconicPlaceholderSpec>,
    ) {
        self.pending_ops
            .push(PendingContextOp::SetContentShieldActive {
                active,
                iconic_placeholder,
            });
        self.dirty = true;
    }

    /// 更新当前窗口的 Iconic 占位缩略图规格并失效旧位图缓存。
    pub fn set_content_shield_iconic_spec(
        &mut self,
        spec: unbound_platform::IconicPlaceholderSpec,
    ) {
        self.pending_ops
            .push(PendingContextOp::SetContentShieldIconicSpec(spec));
    }

    /// 立即对指定目标窗口施加 `DWMWA_CLOAK` 隐身并隐藏（多窗口场景）。
    pub fn hide_target_window_after_immediate_cloak(&mut self, target: unbound_platform::WindowId) {
        self.pending_ops
            .push(PendingContextOp::HideTargetWindowAfterImmediateCloak(
                target,
            ));
        self.dirty = true;
    }

    /// 更新指定目标窗口的自动内容护盾策略（多窗口场景）。
    pub fn set_target_content_shield_policy(
        &mut self,
        target: unbound_platform::WindowId,
        policy: unbound_platform::WindowContentShieldPolicy,
    ) {
        self.pending_ops
            .push(PendingContextOp::SetTargetContentShieldPolicy { target, policy });
    }

    /// 切换指定目标窗口的内容护盾激活态（多窗口场景）。
    pub fn set_target_content_shield_active(
        &mut self,
        target: unbound_platform::WindowId,
        active: bool,
        iconic_placeholder: Option<unbound_platform::IconicPlaceholderSpec>,
    ) {
        self.pending_ops
            .push(PendingContextOp::SetTargetContentShieldActive {
                target,
                active,
                iconic_placeholder,
            });
        self.dirty = true;
    }

    /// 查询操作系统剪贴板当前变更序列号（无副作用轻量只读查询）。
    #[must_use]
    pub fn clipboard_sequence_number(&self) -> u64 {
        SystemClipboard::sequence_number()
    }

    /// 当前全局 UI 逻辑缩放比例（默认 `1.0`，范围 `1.0..=3.5`）。
    #[must_use]
    pub const fn ui_scale(&self) -> f32 {
        self.ui_scale
    }

    /// 当前生效的物理/逻辑总缩放比例（`os_scale * ui_scale`，钳制在 `0.5..=4.0`）。
    #[must_use]
    pub fn effective_scale(&self) -> f32 {
        let os = if self.scale.is_finite() && self.scale > 0.0 {
            self.scale.max(0.5)
        } else {
            1.0
        };
        let ui = if self.ui_scale.is_finite() && self.ui_scale > 0.0 {
            self.ui_scale.clamp(
                unbound_theme::zoom::MIN_APP_ZOOM,
                unbound_theme::zoom::MAX_APP_ZOOM,
            )
        } else {
            1.0
        };
        (os * ui).clamp(0.5, 4.0)
    }

    fn sync_viewport_from_physical(&mut self) {
        let (pw, ph) = self.physical_size;
        if pw == 0 || ph == 0 {
            return;
        }
        let eff = self.effective_scale();
        self.viewport = Rect::new(
            0.0,
            0.0,
            (pw as f32 / eff).max(1.0),
            (ph as f32 / eff).max(1.0),
        );
    }

    /// 设置全局 UI 缩放比例（仅在实际变更时唤醒界面缩放浮层，传入相同值不无故闪现）。
    pub fn set_ui_scale(&mut self, scale: f32) -> f32 {
        let clamped = if scale.is_finite() {
            scale.clamp(
                unbound_theme::zoom::MIN_APP_ZOOM,
                unbound_theme::zoom::MAX_APP_ZOOM,
            )
        } else {
            1.0
        };
        let changed = (clamped - self.ui_scale).abs() > 1e-4;
        self.ui_scale = clamped;
        if changed {
            self.scale_osd.trigger_show(
                clamped,
                unbound_app::MotionPolicy::new(self.reduced_motion, 1.0),
            );
            self.sync_viewport_from_physical();
            self.dirty = true;
        } else {
            self.scale_osd.sync_scale_silent(clamped);
        }
        self.pending_ops.push(PendingContextOp::SetUiScale(clamped));
        clamped
    }

    /// 静默设置全局 UI 缩放比例（同步逻辑视口，但不唤醒界面缩放浮层，适用于冷启动恢复）。
    pub fn set_ui_scale_silent(&mut self, scale: f32) -> f32 {
        let clamped = if scale.is_finite() {
            scale.clamp(
                unbound_theme::zoom::MIN_APP_ZOOM,
                unbound_theme::zoom::MAX_APP_ZOOM,
            )
        } else {
            1.0
        };
        let changed = (clamped - self.ui_scale).abs() > 1e-4;
        self.ui_scale = clamped;
        self.scale_osd.sync_scale_silent(clamped);
        if changed {
            self.sync_viewport_from_physical();
            self.dirty = true;
        }
        self.pending_ops
            .push(PendingContextOp::SetUiScaleSilent(clamped));
        clamped
    }

    /// 按档位步进全局 UI 缩放比例（`delta = 1` 放大一档、`-1` 缩小一档；撞击上下限边界仍唤醒浮层）。
    pub fn step_ui_scale(&mut self, delta: i32) -> f32 {
        let next = unbound_theme::presets::step_ui_scale(self.ui_scale, delta);
        self.ui_scale = next;
        self.scale_osd.trigger_show(
            next,
            unbound_app::MotionPolicy::new(self.reduced_motion, 1.0),
        );
        self.sync_viewport_from_physical();
        self.dirty = true;
        self.pending_ops.push(PendingContextOp::StepUiScale(delta));
        next
    }

    /// 返回运行时托管的界面缩放浮层当前是否启用。
    #[must_use]
    pub const fn scale_osd_enabled(&self) -> bool {
        self.scale_osd.config().enabled
    }

    /// 运行期开启或关闭运行时托管的界面缩放浮层（禁用时立即隐藏）。
    pub fn set_scale_osd_enabled(&mut self, enabled: bool) {
        self.scale_osd.set_enabled(enabled);
        if self.scale_osd.take_dirty() {
            self.dirty = true;
        }
        self.pending_ops
            .push(PendingContextOp::SetScaleOsdEnabled(enabled));
    }

    /// 读取当前界面缩放浮层配置。
    #[must_use]
    pub const fn scale_osd_config(&self) -> ScaleOsdConfig {
        self.scale_osd.config()
    }

    /// 更新运行时托管的界面缩放浮层配置（开关、9 宫格锚点、倒计时、尺寸与 `Ctrl+滚轮` 开关等）。
    pub fn set_scale_osd_config(&mut self, config: ScaleOsdConfig) {
        self.scale_osd.set_config(config);
        if self.scale_osd.take_dirty() {
            self.dirty = true;
        }
        self.pending_ops
            .push(PendingContextOp::SetScaleOsdConfig(config));
    }

    /// 立即关闭当前显示的界面缩放浮层。
    pub fn dismiss_scale_osd(&mut self) {
        self.scale_osd.hide_immediately();
        if self.scale_osd.take_dirty() {
            self.dirty = true;
        }
        self.pending_ops.push(PendingContextOp::DismissScaleOsd);
    }

    /// 返回界面缩放浮层当前是否在屏幕上可见（包含淡入、保持与淡出阶段）。
    #[must_use]
    pub fn is_scale_osd_visible(&self) -> bool {
        self.scale_osd.is_visible_on_screen()
    }

    /// 返回界面缩放浮层是否仍需帧节拍器保活（倒计时、淡入或淡出进行中）。
    #[must_use]
    pub fn is_scale_osd_animating(&self) -> bool {
        self.scale_osd.needs_animation()
    }

    /// 返回界面缩放浮层当前淡入/淡出不透明度（`0.0..=1.0`）。
    #[must_use]
    pub fn scale_osd_opacity(&self) -> f32 {
        self.scale_osd.opacity()
    }

    /// 构建当前帧的界面缩放浮层只读快照（未显示或已禁用时返回 `None`）。
    #[must_use]
    pub fn scale_osd_frame(&self) -> Option<ScaleOsdFrame> {
        self.scale_osd.build_frame(
            self.viewport,
            self.transparency_enabled,
            self.theme == ThemeKind::HighContrast,
        )
    }

    /// 设置只读系统透明策略状态（关闭时所有表面无抖动回退纯色底板且不改写 `surface_style`）。
    pub fn set_transparency_enabled(&mut self, enabled: bool) {
        if self.transparency_enabled != enabled {
            self.transparency_enabled = enabled;
            self.dirty = true;
        }
        self.pending_ops
            .push(PendingContextOp::SetTransparencyEnabled(enabled));
    }

    /// 设置全局表面材质风格（毛玻璃 / 纯色 / 半透明薄纱 / 极简扁平，ADR-0085）。
    pub fn set_surface_style(&mut self, style: unbound_theme::SurfaceStyle) {
        if self.surface_style != style {
            self.surface_style = style;
            self.dirty = true;
        }
        self.pending_ops
            .push(PendingContextOp::SetSurfaceStyle(style));
    }

    /// 读取当前全局圆角系统偏好设置。
    #[must_use]
    pub const fn corner_settings(&self) -> unbound_theme::CornerSettings {
        self.corner_settings
    }

    /// 构造当前帧的表面材质解析上下文（主画布管线支持毛玻璃背板合成）。
    #[must_use]
    pub const fn surface_context(&self) -> unbound_widgets::SurfaceContext {
        unbound_widgets::SurfaceContext {
            theme: self.theme,
            style: self.surface_style,
            system_transparency_enabled: self.transparency_enabled,
            corner: self.corner_context(),
            supports_backdrop: true,
        }
    }

    /// 构造当前帧的全局圆角解析上下文。
    #[must_use]
    pub const fn corner_context(&self) -> unbound_theme::CornerContext {
        unbound_theme::CornerContext::new(self.corner_settings)
    }

    /// 设置全局圆角系统偏好，并自动映射原生窗口圆角档位入队。
    pub fn set_corner_settings(&mut self, settings: unbound_theme::CornerSettings) {
        if self.corner_settings != settings {
            self.corner_settings = settings;
            self.dirty = true;
            let pref = match settings.window_corner_tier() {
                unbound_theme::WindowCornerTier::DoNotRound => {
                    unbound_platform::WindowCornerPreference::DoNotRound
                }
                unbound_theme::WindowCornerTier::RoundSmall => {
                    unbound_platform::WindowCornerPreference::RoundSmall
                }
                unbound_theme::WindowCornerTier::Round => {
                    unbound_platform::WindowCornerPreference::Round
                }
            };
            self.pending_corner_preference = Some(pref);
        }
        self.pending_ops
            .push(PendingContextOp::SetCornerSettings(settings));
    }

    /// 读取当前全局工作区标签页宽度偏好设置。
    #[must_use]
    pub const fn tab_sizing(&self) -> unbound_theme::TabSizingSettings {
        self.tab_sizing
    }

    /// 设置全局工作区标签页宽度偏好（自动清洗非法值并入队同步至运行时上下文）。
    pub fn set_tab_sizing(&mut self, settings: unbound_theme::TabSizingSettings) {
        let sanitized = settings.sanitized();
        if self.tab_sizing != sanitized {
            self.tab_sizing = sanitized;
            self.dirty = true;
        }
        self.pending_ops
            .push(PendingContextOp::SetTabSizing(sanitized));
    }

    /// 显式入队原生窗口圆角偏好变更。
    pub fn set_corner_preference(&mut self, preference: unbound_platform::WindowCornerPreference) {
        self.pending_corner_preference = Some(preference);
        self.pending_ops
            .push(PendingContextOp::SetCornerPreference(preference));
    }

    /// 返回当前全局动效治理策略 [`unbound_app::MotionPolicy`]。
    #[must_use]
    pub const fn motion_policy(&self) -> unbound_app::MotionPolicy {
        self.motion_policy
    }

    /// 结合操作系统减弱动态偏好解析 [`unbound_theme::MotionSettings`] 并注入门面与底层运行时。
    pub fn apply_motion_settings(&mut self, settings: &unbound_theme::MotionSettings) {
        let policy = settings.resolve_policy(unbound_platform::prefers_reduced_motion());
        if self.motion_policy != policy {
            self.motion_policy = policy;
            self.reduced_motion = policy.reduced_motion;
            self.dirty = true;
        }
        self.pending_ops
            .push(PendingContextOp::ApplyMotionSettings(settings.clone()));
    }

    /// 覆写全局 [`unbound_app::MotionPolicy`] 并入队同步至底层运行时。
    pub fn set_motion_policy(&mut self, policy: unbound_app::MotionPolicy) {
        let clamped = unbound_app::MotionPolicy::with_categories(
            policy.enabled,
            policy.reduced_motion,
            policy.speed_scale,
            policy.categories,
        );
        if self.motion_policy != clamped {
            self.motion_policy = clamped;
            self.reduced_motion = clamped.reduced_motion;
            self.dirty = true;
        }
        self.pending_ops
            .push(PendingContextOp::SetMotionPolicy(clamped));
    }

    /// 返回当前全局加载占位防闪烁策略 [`unbound_theme::LoadingFeedbackPolicy`]。
    #[must_use]
    pub const fn loading_feedback_policy(&self) -> unbound_theme::LoadingFeedbackPolicy {
        self.loading_feedback_policy
    }

    /// 解析 [`unbound_theme::LoadingFeedbackSettings`] 并注入门面与底层运行时。
    pub fn apply_loading_feedback_settings(
        &mut self,
        settings: &unbound_theme::LoadingFeedbackSettings,
    ) {
        let normalized = settings.normalized();
        let policy = normalized.resolve_policy();
        if self.loading_feedback_policy != policy {
            self.loading_feedback_policy = policy;
            self.dirty = true;
        }
        self.pending_ops
            .push(PendingContextOp::ApplyLoadingFeedbackSettings(normalized));
    }

    /// 覆写全局 [`unbound_theme::LoadingFeedbackPolicy`] 并入队同步至底层运行时。
    pub fn set_loading_feedback_policy(&mut self, policy: unbound_theme::LoadingFeedbackPolicy) {
        let normalized = policy.normalized();
        if self.loading_feedback_policy != normalized {
            self.loading_feedback_policy = normalized;
            self.dirty = true;
        }
        self.pending_ops
            .push(PendingContextOp::SetLoadingFeedbackPolicy(normalized));
    }

    /// 返回当前生效的框架级左键单击误触冷却时长（毫秒，`0` 表示关闭）。
    #[must_use]
    pub const fn single_click_cooldown_ms(&self) -> u32 {
        self.single_click_cooldown_ms
    }

    /// 设置框架级左键单击误触冷却时长（毫秒，`0` 表示关闭）并入队热同步至底层运行时。
    pub fn set_single_click_cooldown_ms(&mut self, cooldown_ms: u32) {
        if self.single_click_cooldown_ms != cooldown_ms {
            self.single_click_cooldown_ms = cooldown_ms;
            self.dirty = true;
        }
        self.pending_ops
            .push(PendingContextOp::SetSingleClickCooldownMs(cooldown_ms));
    }

    /// 取出待同步至原生窗口的圆角偏好变更。
    pub fn take_pending_corner_preference(
        &mut self,
    ) -> Option<unbound_platform::WindowCornerPreference> {
        self.pending_corner_preference.take()
    }

    fn build_scale_osd_desc(&self) -> unbound_widgets::ScaleOsdDesc {
        self.scale_osd.build_desc(
            self.viewport,
            self.transparency_enabled,
            self.theme == ThemeKind::HighContrast,
        )
    }

    fn tick_scale_osd(&mut self, dt_secs: f32) -> bool {
        self.scale_osd.tick(
            dt_secs,
            unbound_app::MotionPolicy::new(self.reduced_motion, 1.0),
        )
    }

    fn take_scale_osd_dirty(&mut self) -> bool {
        self.scale_osd.take_dirty()
    }

    fn begin_scale_osd_fade_out(&mut self) {
        self.scale_osd
            .begin_fade_out(unbound_app::MotionPolicy::new(self.reduced_motion, 1.0));
        if self.scale_osd.take_dirty() {
            self.dirty = true;
        }
    }

    fn on_scale_osd_window_focus_changed(&mut self, focused: bool) -> bool {
        let changed = self.scale_osd.on_window_focus_changed(focused);
        if changed || self.scale_osd.take_dirty() {
            self.dirty = true;
            true
        } else {
            false
        }
    }

    fn update_scale_osd_hover(&mut self, pos: Vec2) -> bool {
        let (inside, btn) = self.scale_osd.hit_test(self.viewport, pos);
        let changed = self.scale_osd.update_pointer_hover(inside, btn);
        if changed || self.scale_osd.take_dirty() {
            self.dirty = true;
            true
        } else {
            false
        }
    }

    fn hit_test_scale_osd(&self, pos: Vec2) -> (bool, Option<ScaleOsdButton>) {
        self.scale_osd.hit_test(self.viewport, pos)
    }

    fn set_scale_osd_pressed(&mut self, btn: Option<ScaleOsdButton>) -> bool {
        let changed = self.scale_osd.set_pressed_button(btn);
        if changed || self.scale_osd.take_dirty() {
            self.dirty = true;
            true
        } else {
            false
        }
    }

    const fn scale_osd_pressed(&self) -> Option<ScaleOsdButton> {
        self.scale_osd.pressed_button()
    }

    fn physical_to_logical(&self, x: f64, y: f64) -> Vec2 {
        let eff = self.effective_scale();
        Vec2::new(x as f32 / eff, y as f32 / eff)
    }

    fn handle_scale_osd_left_press(&mut self, pos: Vec2, captured: &mut bool) -> bool {
        let (in_osd, osd_btn) = self.hit_test_scale_osd(pos);
        if in_osd {
            *captured = true;
            let _ = self.set_scale_osd_pressed(osd_btn);
            true
        } else {
            if self.is_scale_osd_visible() {
                self.begin_scale_osd_fade_out();
            }
            false
        }
    }

    fn handle_scale_osd_left_release(&mut self, captured: &mut bool) -> bool {
        if !*captured {
            return false;
        }
        *captured = false;
        let pressed_osd = self.scale_osd_pressed();
        let _ = self.set_scale_osd_pressed(None);
        let old_eff = self.effective_scale();
        let pos = self.cursor;
        let (inside, released_btn) = self.hit_test_scale_osd(pos);
        if inside && pressed_osd.is_some() && released_btn == pressed_osd {
            match pressed_osd {
                Some(ScaleOsdButton::ZoomOut) if self.scale_osd.state().can_zoom_out() => {
                    let _ = self.step_ui_scale(-1);
                }
                Some(ScaleOsdButton::ZoomIn) if self.scale_osd.state().can_zoom_in() => {
                    let _ = self.step_ui_scale(1);
                }
                Some(ScaleOsdButton::Reset) if self.scale_osd.state().can_reset() => {
                    let _ = self.set_ui_scale(1.0);
                }
                _ => {}
            }
        }
        let new_eff = self.effective_scale();
        if (new_eff - old_eff).abs() > f32::EPSILON {
            let ratio = old_eff / new_eff;
            self.cursor = Vec2::new(pos.x * ratio, pos.y * ratio);
        }
        let _ = self.update_scale_osd_hover(self.cursor);
        true
    }

    /// 切换目标主题并触发重绘。
    pub fn set_theme(&mut self, theme: ThemeKind) {
        if self.theme != theme {
            self.theme = theme;
            self.theme_dirty = true;
            self.dirty = true;
        }
        self.pending_ops.push(PendingContextOp::SetTheme(theme));
    }

    /// 在暗色与浅色主题间切换。
    pub fn toggle_theme(&mut self) {
        let next = match self.theme {
            ThemeKind::Dark => ThemeKind::Light,
            ThemeKind::Light | ThemeKind::HighContrast => ThemeKind::Dark,
        };
        self.set_theme(next);
    }

    /// 标记界面需要重绘。
    pub fn invalidate(&mut self) {
        self.dirty = true;
    }

    /// 请求持续推进一帧过渡动画；通过内部可变性支持在 `UnboundApp::draw(&self, ...)` 中零破坏调用（ADR-0107）。
    pub fn request_animation_frame(&self) {
        self.animation_requested.set(true);
    }

    /// 返回当前帧是否已收到动画保活请求。
    #[must_use]
    pub fn is_animation_requested(&self) -> bool {
        self.animation_requested.get()
    }

    /// 消费并重置本帧的动画保活请求。
    pub(crate) fn take_animation_requested(&self) -> bool {
        self.animation_requested.replace(false)
    }

    /// 获取可传入后台线程的窗口唤醒句柄。
    #[must_use]
    pub fn wake_handle(&self) -> WakeHandle {
        self.wake.clone()
    }

    #[cfg(test)]
    pub(crate) fn new_for_test() -> Self {
        Self {
            viewport: Rect::new(0.0, 0.0, 800.0, 600.0),
            physical_size: (800, 600),
            cursor: Vec2::ZERO,
            scale: 1.0,
            ui_scale: 1.0,
            theme: ThemeKind::Dark,
            system_accent: None,
            transparency_enabled: true,
            surface_style: unbound_theme::SurfaceStyle::Acrylic,
            corner_settings: unbound_theme::CornerSettings::default(),
            tab_sizing: unbound_theme::TabSizingSettings::default(),
            pending_corner_preference: None,
            motion_policy: unbound_app::MotionPolicy::normal(),
            loading_feedback_policy: unbound_theme::LoadingFeedbackPolicy::default(),
            single_click_cooldown_ms: 0,
            reduced_motion: false,
            title_bar_height: 32.0,
            caption_buttons_width: WindowCaptionButtons::new().total_width(),
            layout_direction: LayoutDirection::Ltr,
            console_drawer_height: 0.0,
            backdrop: BackdropPreference::default(),
            backdrop_strength: DEFAULT_BACKDROP_STRENGTH,
            backdrop_active: false,
            window_focused: true,
            window_active: true,
            window_maximized: false,
            supports_global_window_positioning: false,
            dirty: false,
            theme_dirty: false,
            animation_requested: std::cell::Cell::new(false),
            scale_osd: ManagedScaleOsd::new(),
            frame_pacing_config: FramePacingConfig::default(),
            pending_frame_pacing_config: None,
            pending_interactive_notify: false,
            frame_pacing_telemetry: default_facade_frame_pacing_telemetry(
                FramePacingConfig::default(),
            ),
            frame_headroom: FrameHeadroomSnapshot::default_const(),
            global_drag_state: unbound_workspace::GlobalDragState::new(),
            last_drag_consumed_by_widget: false,
            pending_ops: Vec::new(),
            wake: WakeHandle::new(),
        }
    }
}

/// 外部桌面应用只需实现的极简回调契约。
pub trait UnboundApp {
    /// 窗口标题文本。
    fn title(&self) -> &str;

    /// 标题栏副标题文本。
    fn subtitle(&self) -> &str {
        ""
    }

    /// 窗口创建后注入跨线程唤醒句柄（可用于启动后台拉取线程）。
    fn attach_wakeup(&mut self, _wake: WakeHandle) {}

    /// 窗口创建后注入线程安全启动就绪句柄（后台初始化完成后可调用 [`StartupHandle::mark_ready`]）。
    fn attach_startup(&mut self, _handle: StartupHandle) {}

    /// 轮询应用是否已准备好退出启动画面（默认返回 `true`，等待 `min_duration` 后平滑淡出）。
    fn startup_ready(&self) -> bool {
        true
    }

    /// 启动画面超过 `max_timeout` 兜底时触发（便于记录诊断日志或切入降级主界面）。
    fn on_startup_timeout(&mut self, _ctx: &mut AppContext) {}

    /// 自定义绘制启动画面；返回 `false` 时由框架绘制默认居中大图标与可选副标题。
    fn draw_splash(
        &mut self,
        _ctx: &AppContext,
        _frame: &SplashFrame,
        _canvas: &mut UiCanvas<'_>,
    ) -> bool {
        false
    }

    /// 自定义绘制界面缩放浮层（`ScaleOsd`）外观的可选钩子（ADR-0081）。
    ///
    /// 当运行时托管的缩放浮层可见或处于淡出阶段时调用；应用可根据只读快照 [`ScaleOsdFrame`]
    /// 通过 `canvas` 接管视觉绘制并返回 `true`，同时无缝复用框架托管的触发时机、倒计时、
    /// 悬停保活与 `-` / `+` / 复位点击动作。默认返回 `false`，由框架绘制默认应用内亚克力居中胶囊。
    fn draw_scale_osd(
        &mut self,
        _ctx: &AppContext,
        _frame: &ScaleOsdFrame,
        _canvas: &mut UiCanvas<'_>,
    ) -> bool {
        false
    }

    /// 绘制当前内容区（标题栏由框架自动绘制与处理交互）。
    fn draw(&mut self, ctx: &AppContext, canvas: &mut UiCanvas<'_>);

    /// 响应内容区内的鼠标左键点击事件（坐标已按逻辑像素对齐）。
    fn on_click(&mut self, _ctx: &mut AppContext, _x: f32, _y: f32) {}

    /// 响应内容区内的指针移动事件（坐标已按逻辑像素对齐；仅在需要更新悬停视觉时调用 `ctx.invalidate()`）。
    fn on_pointer_move(&mut self, _ctx: &mut AppContext, _x: f32, _y: f32) {}

    /// 响应内容区内的鼠标滚轮事件（单位为逻辑行增量）。
    fn on_wheel(&mut self, _ctx: &mut AppContext, _delta_x: f32, _delta_y: f32) {}

    /// 响应未被内置 Console 抽屉消费的键盘按下事件。
    fn on_key(
        &mut self,
        _ctx: &mut AppContext,
        _key: &PlatformKey,
        _modifiers: Modifiers,
        _repeat: bool,
    ) {
    }

    /// 每次唤醒且准备绘制前的状态同步钩子（应保持非阻塞！）。
    fn poll_updates(&mut self, _ctx: &mut AppContext) {}

    /// 声明本应用暴露给控制面（`GET /commands` 与 `/mcp`）的自定义业务命令列表。
    fn control_commands(&self) -> Vec<ControlCommandSpec> {
        Vec::new()
    }

    /// 在 GUI 主线程执行应用自定义控制面业务命令（`app.*`）。
    fn on_control_command(
        &mut self,
        method: &str,
        _params: serde_json::Value,
    ) -> Result<serde_json::Value, String> {
        Err(format!("unknown control command: {method}"))
    }

    /// 返回本应用自绘或业务自定义控件的只读语义状态列表（供内置 `app.control.inspect` 返回）。
    fn inspect_controls(&self) -> Vec<CustomControlInfo> {
        Vec::new()
    }

    /// 在 GUI 主线程执行自定义控件语义动作（由内置 `app.control.action` 路由调用）。
    fn on_custom_control_action(
        &mut self,
        control_id: &str,
        action: &str,
        _params: serde_json::Value,
    ) -> Result<serde_json::Value, String> {
        Err(format!(
            "unknown custom control action: {control_id}.{action}"
        ))
    }

    /// 注册当前应用所需的自定义离屏 3D 视口渲染 Pass 工厂（可选，默认不注册）。
    ///
    /// 宿主在创建 Vulkan 渲染器后及 `DeviceLost` 设备重建恢复后均会自动调用已登记的工厂，
    /// 触发新实例的 `on_attach`；旧设备销毁前由宿主确定性触发所有旧实例的 `on_detach`。
    fn register_viewport_pass_factory(&mut self, _registrar: &mut ViewportPassRegistrar) {}
}

/// 供 [`UnboundApp::register_viewport_pass_factory`] 登记自定义 3D 视口 Pass 工厂的注册器。
#[derive(Default)]
pub struct ViewportPassRegistrar {
    factories: Vec<ViewportPassFactory>,
}

impl core::fmt::Debug for ViewportPassRegistrar {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("ViewportPassRegistrar")
            .field("count", &self.factories.len())
            .finish()
    }
}

impl ViewportPassRegistrar {
    /// 构造空的自定义 3D 视口 Pass 工厂注册器。
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// 登记一个自定义 3D 视口渲染 Pass 工厂（每次 GPU 初始化与 `DeviceLost` 重建时调用）。
    pub fn register(
        &mut self,
        factory: impl Fn() -> Box<dyn CustomViewportPass> + Send + Sync + 'static,
    ) {
        self.factories.push(Box::new(factory));
    }

    /// 取出全部已登记的自定义 3D 视口 Pass 工厂列表。
    #[must_use]
    pub fn into_factories(self) -> Vec<ViewportPassFactory> {
        self.factories
    }

    /// 返回当前已登记的工厂数量。
    #[must_use]
    pub fn len(&self) -> usize {
        self.factories.len()
    }

    /// 返回当前是否未登记任何工厂。
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.factories.is_empty()
    }
}

/// 采集 [`UnboundApp::register_viewport_pass_factory`] 登记的全部自定义 3D 视口 Pass 工厂。
#[must_use]
pub fn collect_app_viewport_pass_factories<A: UnboundApp>(app: &mut A) -> Vec<ViewportPassFactory> {
    let mut registrar = ViewportPassRegistrar::new();
    app.register_viewport_pass_factory(&mut registrar);
    registrar.into_factories()
}

/// 汇总应用对外暴露的控制面命令目录（含内置 `app.control.inspect`、`app.control.action` 与业务自定义命令）。
#[must_use]
pub fn collect_app_control_commands<A: UnboundApp>(app: &A) -> Vec<ControlCommandSpec> {
    let mut commands = vec![
        ControlCommandSpec {
            name: CONTROL_INSPECT_COMMAND.to_owned(),
            description: "Inspect custom controls exposed by the application".to_owned(),
            risk: CommandRisk::ReadOnly,
            params_schema: serde_json::json!({
                "type": "object",
                "properties": {}
            }),
        },
        ControlCommandSpec {
            name: CONTROL_ACTION_COMMAND.to_owned(),
            description: "Invoke a semantic action on a custom control exposed by the application"
                .to_owned(),
            risk: CommandRisk::Mutating,
            params_schema: serde_json::json!({
                "type": "object",
                "properties": {
                    "control_id": { "type": "string", "description": "Target custom control ID" },
                    "action": { "type": "string", "description": "Semantic action name" },
                    "params": { "description": "Optional JSON action parameters" }
                },
                "required": ["control_id", "action"]
            }),
        },
    ];
    for spec in app.control_commands() {
        if let Some(existing) = commands.iter_mut().find(|c| c.name == spec.name) {
            *existing = spec;
        } else {
            commands.push(spec);
        }
    }
    commands
}

/// 双轨控制面命令路由器：统一分发内置 `app.control.inspect`、`app.control.action` 与其他 `app.*` 业务命令。
pub fn dispatch_app_control_command<A: UnboundApp>(
    app: &mut A,
    method: &str,
    params: serde_json::Value,
) -> Result<serde_json::Value, String> {
    match method {
        CONTROL_INSPECT_COMMAND => serde_json::to_value(app.inspect_controls())
            .map_err(|err| format!("failed to serialize custom controls: {err}")),
        CONTROL_ACTION_COMMAND => {
            let control_id = params
                .get("control_id")
                .or_else(|| params.get("controlId"))
                .and_then(serde_json::Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| {
                    String::from(
                        "app.control.action requires non-empty `control_id` (or `controlId`)",
                    )
                })?;
            let action = params
                .get("action")
                .and_then(serde_json::Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| String::from("app.control.action requires non-empty `action`"))?;
            let action_params = params
                .get("params")
                .cloned()
                .unwrap_or(serde_json::Value::Null);
            app.on_custom_control_action(control_id, action, action_params)
        }
        _ => app.on_control_command(method, params),
    }
}

#[cfg(any(feature = "control-plane", test))]
fn sanitize_app_slug(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut prev_dash = false;
    for ch in raw.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
            prev_dash = false;
        } else if ch == '_' {
            if !out.is_empty() {
                out.push('_');
                prev_dash = false;
            }
        } else if !prev_dash && !out.is_empty() {
            out.push('-');
            prev_dash = true;
        }
    }
    out.trim_matches(|c| c == '-' || c == '_').to_owned()
}

#[cfg(any(feature = "control-plane", test))]
fn derive_control_plane_app_name(explicit: Option<&str>, title: &str) -> String {
    if let Some(name) = explicit {
        let slug = sanitize_app_slug(name);
        if !slug.is_empty() {
            return slug;
        }
    }
    let title_slug = sanitize_app_slug(title);
    if !title_slug.is_empty() {
        return title_slug;
    }
    if let Some(exe_slug) = std::env::current_exe()
        .ok()
        .and_then(|p| {
            p.file_stem()
                .and_then(|s| s.to_str())
                .map(sanitize_app_slug)
        })
        .filter(|s| !s.is_empty())
    {
        return exe_slug;
    }
    String::from("unbound-ui-app")
}

/// 自绘标题栏几何计算（严格对齐 Win11 `46×32` 贴边三键与最小 `48px` 拖拽区）。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TitleBarRegions {
    /// 整条标题栏包围盒。
    pub bar: Rect,
    /// 可拖拽空白区域（始终保障窗口宽度足够时至少保留 `48px`）。
    pub drag: Rect,
    /// 左侧 16×16 应用图标矩形（启用时有效）。
    pub icon: Option<Rect>,
    /// 最小化按钮矩形（46×height）。
    pub min_btn: Rect,
    /// 最大化 / 还原按钮矩形（46×height）。
    pub max_btn: Rect,
    /// 关闭按钮矩形（46×height，右缘严格贴边）。
    pub close_btn: Rect,
}

impl TitleBarRegions {
    /// 计算逻辑宽度 `width` 与高度 `height` 下的标题栏及贴边三键矩形。
    #[must_use]
    pub fn compute(width: f32, height: f32) -> Self {
        Self::compute_with_icon(width, height, true)
    }

    /// 按是否展示左侧 16px 应用图标计算标题栏各区域几何。
    #[must_use]
    pub fn compute_with_icon(width: f32, height: f32, show_icon: bool) -> Self {
        Self::compute_with_buttons(width, height, show_icon, true, true, true)
    }

    /// 按 [`TitleBarConfig`] 与启动画面状态计算标题栏各区域几何。
    #[must_use]
    pub fn compute_for_config(width: f32, config: &TitleBarConfig, splash_showing: bool) -> Self {
        Self::compute_with_buttons(
            width,
            config.height.px(),
            config.show_icon && !splash_showing,
            config.show_minimize,
            config.show_maximize,
            config.show_close,
        )
    }

    /// 按自定义按钮显隐与高度计算标题栏各区域几何（隐藏按钮宽度归零，其余按钮贴齐右缘）。
    #[must_use]
    pub fn compute_with_buttons(
        width: f32,
        height: f32,
        show_icon: bool,
        show_minimize: bool,
        show_maximize: bool,
        show_close: bool,
    ) -> Self {
        let w = width.max(0.0);
        let h = height.max(24.0);
        let bar = Rect::new(0.0, 0.0, w, h);

        let btn_w = TITLE_BAR_CAPTION_WIDTH;
        let mut cursor_x = w;
        let close_btn = if show_close {
            let bx = (cursor_x - btn_w).max(0.0);
            let bw = (cursor_x - bx).max(0.0);
            cursor_x = bx;
            Rect::new(bx, 0.0, bw, h)
        } else {
            Rect::new(cursor_x, 0.0, 0.0, h)
        };
        let max_btn = if show_maximize {
            let bx = (cursor_x - btn_w).max(0.0);
            let bw = (cursor_x - bx).max(0.0);
            cursor_x = bx;
            Rect::new(bx, 0.0, bw, h)
        } else {
            Rect::new(cursor_x, 0.0, 0.0, h)
        };
        let min_btn = if show_minimize {
            let bx = (cursor_x - btn_w).max(0.0);
            let bw = (cursor_x - bx).max(0.0);
            cursor_x = bx;
            Rect::new(bx, 0.0, bw, h)
        } else {
            Rect::new(cursor_x, 0.0, 0.0, h)
        };

        let caption_total = (w - cursor_x).max(0.0);
        let drag_w = (w - caption_total)
            .max(TITLE_BAR_MIN_DRAG_WIDTH.min(w))
            .min(w);
        let drag = Rect::new(0.0, 0.0, drag_w, h);

        let icon = if show_icon && drag_w >= TITLE_BAR_LEFT_PADDING + TITLE_BAR_ICON_SIZE + 8.0 {
            Some(Rect::new(
                TITLE_BAR_LEFT_PADDING,
                ((h - TITLE_BAR_ICON_SIZE) * 0.5).max(0.0),
                TITLE_BAR_ICON_SIZE,
                TITLE_BAR_ICON_SIZE,
            ))
        } else {
            None
        };

        Self {
            bar,
            drag,
            icon,
            min_btn,
            max_btn,
            close_btn,
        }
    }
}

/// 标题栏命中动作。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TitleBarHit {
    Minimize,
    ToggleMaximize,
    Close,
    Drag,
}

impl TitleBarHit {
    /// 是否属于右上角三枚窗口控制按钮之一。
    #[must_use]
    pub const fn is_caption_button(self) -> bool {
        matches!(self, Self::Minimize | Self::ToggleMaximize | Self::Close)
    }
}

/// 判定逻辑坐标 `(x, y)` 命中的标题栏区域。
#[must_use]
pub fn hit_test_title_bar(regions: TitleBarRegions, x: f32, y: f32) -> Option<TitleBarHit> {
    if !contains(regions.bar, x, y) {
        return None;
    }
    if contains(regions.close_btn, x, y) {
        Some(TitleBarHit::Close)
    } else if contains(regions.max_btn, x, y) {
        Some(TitleBarHit::ToggleMaximize)
    } else if contains(regions.min_btn, x, y) {
        Some(TitleBarHit::Minimize)
    } else {
        Some(TitleBarHit::Drag)
    }
}

fn contains(r: Rect, x: f32, y: f32) -> bool {
    r.size.x > 0.0
        && r.size.y > 0.0
        && x >= r.origin.x
        && x < r.origin.x + r.size.x
        && y >= r.origin.y
        && y < r.origin.y + r.size.y
}

/// 直接复用 `unbound-backdrop` 的 [`BackdropPlan::derive`] 单一真相源，确保清屏透明度、
/// 非有限值规范化与 `< 0.999` 透明门控与底层引擎严格同构（`strength == 0.0` 时保留 DWM 通道防闪烁）。
#[cfg(test)]
#[must_use]
fn resolve_facade_backdrop_clear_alpha(
    channel_applied: bool,
    transparency_enabled: bool,
    theme: ThemeKind,
    strength: f32,
    window_active: bool,
) -> (f32, bool) {
    resolve_facade_backdrop_clear_alpha_for_build(
        channel_applied,
        transparency_enabled,
        theme,
        strength,
        window_active,
        unbound_platform::windows_build(),
    )
}

#[cfg(test)]
#[must_use]
fn resolve_facade_backdrop_clear_alpha_for_build(
    channel_applied: bool,
    transparency_enabled: bool,
    theme: ThemeKind,
    strength: f32,
    window_active: bool,
    windows_build: Option<u32>,
) -> (f32, bool) {
    let active_native_channel =
        channel_applied && transparency_enabled && theme != ThemeKind::HighContrast;
    let selection = if active_native_channel {
        BackdropSelection::new(MaterialKind::Mica, BackdropSource::Native)
    } else {
        BackdropSelection::new(MaterialKind::None, BackdropSource::Auto)
    };
    let plan = BackdropPlan::derive(BackdropInputs {
        selection,
        windows_build,
        premultiplied_alpha_supported: active_native_channel,
        strength,
        window_active,
        ..BackdropInputs::default()
    });
    (plan.clear_alpha, plan.root_background_transparent)
}

/// 当硬件表面支持预乘 Alpha 且窗口需要原生后景时，将交换链合成模式升格为 `PreMultiplied`。
///
/// 仅在由 `Opaque` 首次升格为 `PreMultiplied` 时返回 `true`，提示宿主重建一次交换链；
/// 升格后保持预乘合成，后续材质切换与后景强度拖拽均零交换链重建（守住 ADR-0001）。
#[cfg(test)]
fn upgrade_present_for_backdrop(
    present: &mut PresentConfig,
    supports_premul: bool,
    wants_backdrop: bool,
) -> bool {
    if supports_premul
        && wants_backdrop
        && present.composite_alpha != CompositeAlphaMode::PreMultiplied
    {
        *present = present.with_composite_alpha(CompositeAlphaMode::PreMultiplied);
        true
    } else {
        false
    }
}

/// 门面应用无头模式自动分流实现（ADR-0082）。
fn run_app_headless<A: UnboundApp>(
    config: AppConfig,
    mut app: A,
    launch: unbound_app::LaunchOptions,
) -> Result<(), String> {
    if launch.offscreen && !launch.is_service() {
        return Err(
            "unbound-ui Facade run_app does not support --offscreen Vulkan rendering yet; use unbound_app::run_multi_window_with_config or omit --offscreen"
                .to_owned(),
        );
    }

    let resolved_theme = resolve_theme_preference(
        config.theme_preference,
        system_prefers_dark_mode(),
        config.initial_theme,
    );
    let mut title_bar = config.title_bar;
    if !config.custom_title_bar {
        title_bar.enabled = false;
    }
    let title_bar_height = title_bar.resolved_height();
    let caption_buttons_width = title_bar.resolved_caption_buttons_width();
    let (width, height) = launch.resolve_viewport(config.width, config.height);

    #[cfg(feature = "control-plane")]
    let ctl_cfg = {
        let runtime_dir = std::env::var("UNBOUND_RUNTIME_DIR")
            .ok()
            .map(|v| v.trim().to_owned())
            .filter(|v| !v.is_empty())
            .map(std::path::PathBuf::from);
        ControlPlaneConfig {
            policy: config.control_plane_policy,
            transport: config.control_plane_transport,
            no_auth: false,
            app_name: derive_control_plane_app_name(
                config.control_plane_app_name.as_deref(),
                &config.title,
            ),
            runtime_dir,
            headless: true,
            offscreen: false,
            allow_test_injectors: true,
        }
        .apply_launch_options(launch)
    };

    if launch.is_service() {
        #[cfg(feature = "control-plane")]
        {
            let commands = collect_app_control_commands(&app);
            return unbound_app::control_plane::run_headless_service_host(
                ctl_cfg, commands, None, None,
            )
            .map_err(|err| format!("headless service host failed: {err}"));
        }
        #[cfg(not(feature = "control-plane"))]
        {
            return Err("headless service host requires the `control-plane` feature".to_owned());
        }
    }

    let wake = WakeHandle::new();
    let startup_handle = StartupHandle::new(wake.clone());
    app.attach_wakeup(wake.clone());
    app.attach_startup(startup_handle);

    let mut scale_osd = ManagedScaleOsd::new();
    scale_osd.set_config(config.scale_osd);
    let mut ctx = AppContext {
        viewport: Rect::new(0.0, 0.0, width as f32, height as f32),
        physical_size: (width, height),
        cursor: Vec2::ZERO,
        scale: 1.0,
        ui_scale: 1.0,
        theme: resolved_theme,
        system_accent: None,
        transparency_enabled: true,
        surface_style: unbound_theme::SurfaceStyle::Acrylic,
        corner_settings: unbound_theme::CornerSettings::default(),
        tab_sizing: unbound_theme::TabSizingSettings::default(),
        pending_corner_preference: None,
        motion_policy: unbound_app::MotionPolicy::reduced(),
        loading_feedback_policy: unbound_theme::LoadingFeedbackPolicy::default(),
        single_click_cooldown_ms: 0,
        reduced_motion: true,
        title_bar_height,
        caption_buttons_width,
        layout_direction: LayoutDirection::Ltr,
        console_drawer_height: 0.0,
        backdrop: config.backdrop,
        backdrop_strength: sanitize_backdrop_strength(config.backdrop_strength),
        backdrop_active: false,
        window_focused: true,
        window_active: true,
        window_maximized: false,
        supports_global_window_positioning:
            unbound_platform::FloatingWindowCapabilities::current_platform()
                .supports_global_positioning,
        dirty: true,
        theme_dirty: false,
        animation_requested: std::cell::Cell::new(false),
        scale_osd,
        frame_pacing_config: config.frame_pacing,
        pending_frame_pacing_config: None,
        pending_interactive_notify: false,
        frame_pacing_telemetry: default_facade_frame_pacing_telemetry(config.frame_pacing),
        frame_headroom: FrameHeadroomSnapshot::default_const(),
        global_drag_state: unbound_workspace::GlobalDragState::new(),
        last_drag_consumed_by_widget: false,
        pending_ops: Vec::new(),
        wake,
    };
    let mut text = TextSystem::new();
    let mut icon_atlas = IconAtlas::new();

    if launch.is_smoke() {
        for frame_idx in 1..=2u64 {
            app.poll_updates(&mut ctx);
            icon_atlas.begin_frame(frame_idx);
            text.begin_frame(frame_idx);
            let mut canvas = UiCanvas::new(&mut text, &mut icon_atlas, ctx.scale)
                .with_high_contrast(ctx.theme == ThemeKind::HighContrast)
                .with_surface_context(ctx.surface_context());
            app.draw(&ctx, &mut canvas);
        }
        return Ok(());
    }

    #[cfg(feature = "control-plane")]
    {
        struct HeadlessFacadeHost<'a, A: UnboundApp> {
            app: &'a mut A,
            ctx: &'a mut AppContext,
            gateway: &'a ControlPlaneGateway,
            title: &'a str,
        }

        impl<A: UnboundApp> FacadeControlHost for HeadlessFacadeHost<'_, A> {
            fn viewport_logical(&self) -> [f32; 2] {
                [self.ctx.viewport.size.x, self.ctx.viewport.size.y]
            }

            fn viewport_physical(&self) -> [u32; 2] {
                [
                    (self.ctx.viewport.size.x * self.ctx.scale).round().max(1.0) as u32,
                    (self.ctx.viewport.size.y * self.ctx.scale).round().max(1.0) as u32,
                ]
            }

            fn scale_factor(&self) -> f32 {
                self.ctx.scale
            }

            fn cursor_position(&self) -> [f32; 2] {
                [self.ctx.cursor.x, self.ctx.cursor.y]
            }

            fn call_extension(
                &mut self,
                method: &str,
                params: serde_json::Value,
            ) -> Result<serde_json::Value, String> {
                let result = dispatch_app_control_command(self.app, method, params)?;
                if method != CONTROL_INSPECT_COMMAND {
                    self.ctx.dirty = true;
                }
                Ok(result)
            }

            fn resize(&mut self, request: ResizeRequest) -> Result<ResizeOutcome, String> {
                let next_w = request.width.max(1);
                let next_h = request.height.max(1);
                if let Some(scale) = request.scale_factor {
                    self.ctx.scale = scale.max(0.25);
                }
                self.ctx.viewport = Rect::new(0.0, 0.0, next_w as f32, next_h as f32);
                self.ctx.dirty = true;
                let phys_w = (next_w as f32 * self.ctx.scale).round().max(1.0) as u32;
                let phys_h = (next_h as f32 * self.ctx.scale).round().max(1.0) as u32;
                self.gateway.update_window(WindowSummary {
                    id: MAIN_WINDOW_ID,
                    title: self.title.to_owned(),
                    is_main: true,
                    is_focused: self.ctx.window_focused,
                    width: phys_w,
                    height: phys_h,
                });
                Ok(ResizeOutcome {
                    ok: true,
                    logical_size: [next_w as f32, next_h as f32],
                    physical_size: [phys_w, phys_h],
                    scale_factor: self.ctx.scale,
                    settled_frames: 0,
                })
            }

            fn hover_raw(&mut self, x: f32, y: f32) {
                self.ctx.cursor = Vec2::new(x, y);
                self.app.on_pointer_move(self.ctx, x, y);
            }
        }

        unbound_app::control_plane::install_graceful_shutdown_handler();
        let gateway = ControlPlaneGateway::start(ctl_cfg)
            .map_err(|err| format!("failed to start headless control plane gateway: {err}"))?;
        gateway.register_custom_commands(collect_app_control_commands(&app));
        let handle = gateway.register_window(WindowSummary {
            id: MAIN_WINDOW_ID,
            title: config.title.clone(),
            is_main: true,
            is_focused: true,
            width,
            height,
        });

        let mut frame_idx = 0u64;
        while !unbound_app::control_plane::is_shutdown_requested(None) {
            let mut step_repro = Vec::new();
            {
                let mut facade = HeadlessFacadeHost {
                    app: &mut app,
                    ctx: &mut ctx,
                    gateway: &gateway,
                    title: &config.title,
                };
                let _ = handle.drain_facade(MAIN_WINDOW_ID, &mut facade, Some(&mut step_repro));
            }
            gateway.record_repro_steps(step_repro);
            app.poll_updates(&mut ctx);
            if ctx.dirty {
                ctx.dirty = false;
                frame_idx = frame_idx.saturating_add(1);
                icon_atlas.begin_frame(frame_idx);
                text.begin_frame(frame_idx);
                let mut canvas = UiCanvas::new(&mut text, &mut icon_atlas, ctx.scale)
                    .with_high_contrast(ctx.theme == ThemeKind::HighContrast)
                    .with_surface_context(ctx.surface_context());
                app.draw(&ctx, &mut canvas);
            }
            std::thread::sleep(Duration::from_millis(16));
        }

        drop(gateway);
        Ok(())
    }

    #[cfg(not(feature = "control-plane"))]
    {
        Err("headless UI host requires the `control-plane` feature".to_owned())
    }
}

/// 启动并运行桌面应用事件循环直至窗口关闭。
///
/// # Errors
/// 窗口创建失败或 Vulkan 渲染后端初始化失败时返回人类可读错误说明。
pub fn run_app<A: UnboundApp>(mut config: AppConfig, app: A) -> Result<(), String> {
    unbound_app::crash::install_ffi_panic_flight_observer();
    if let Some(capture_cfg) = config.console_capture.take() {
        let _ = install_console_capture(capture_cfg);
    }

    let launch = unbound_app::launch_options();
    if launch.is_headless() {
        return run_app_headless(config, app, launch);
    }
    let resolved_icon = config.icon.clone().unwrap_or_else(AppIcon::framework_default);
    let resolved_theme = resolve_theme_preference(
        config.theme_preference,
        system_prefers_dark_mode(),
        config.initial_theme,
    );
    let wants_backdrop = config.backdrop.to_window_backdrop();

    let mut title_bar = config.title_bar.clone();
    if !config.custom_title_bar {
        title_bar.enabled = false;
    }
    if !config.show_title_bar_icon {
        title_bar.show_icon = false;
    }
    config.title_bar = title_bar.clone();

    #[cfg(feature = "control-plane")]
    let control_plane_cfg = {
        let no_auth = std::env::var("UNBOUND_CTL_NO_AUTH")
            .is_ok_and(|v| v == "1" || v.eq_ignore_ascii_case("true"));
        let offscreen = std::env::var("UNBOUND_OFFSCREEN")
            .is_ok_and(|v| v == "1" || v.eq_ignore_ascii_case("true"));
        let enable_http = std::env::var("UNBOUND_CTL_HTTP").is_ok_and(|v| {
            let trimmed = v.trim();
            trimmed == "1" || trimmed.eq_ignore_ascii_case("true")
        });
        let transport = if enable_http {
            match config.control_plane_transport {
                ControlPlaneTransport::LoopbackHttp => ControlPlaneTransport::LoopbackHttp,
                ControlPlaneTransport::LocalIpc | ControlPlaneTransport::Dual => {
                    ControlPlaneTransport::Dual
                }
            }
        } else {
            config.control_plane_transport
        };
        let runtime_dir = std::env::var("UNBOUND_RUNTIME_DIR")
            .ok()
            .map(|v| v.trim().to_owned())
            .filter(|v| !v.is_empty())
            .map(std::path::PathBuf::from);
        ControlPlaneConfig {
            policy: config.control_plane_policy,
            transport,
            no_auth,
            app_name: derive_control_plane_app_name(
                config.control_plane_app_name.as_deref(),
                &config.title,
            ),
            runtime_dir,
            headless: false,
            offscreen,
            allow_test_injectors: cfg!(debug_assertions),
        }
    };

    let mut startup_trace = unbound_app::StartupTrace::from_env_and_args();
    startup_trace.mark(unbound_app::StartupMilestone::MainEntry);
    let preloaded_font_db = std::thread::spawn(|| {
        let _ = unbound_text::global_shared_font_db();
    });
    #[cfg(windows)]
    let preloaded_gpu = std::thread::spawn(|| {
        let gpu_config = GpuConfig {
            instance_extensions: vec![
                String::from("VK_KHR_surface"),
                String::from("VK_KHR_win32_surface"),
            ],
            device_extensions: vec![
                String::from("VK_KHR_swapchain"),
                String::from("VK_EXT_swapchain_maintenance1"),
                String::from("VK_KHR_present_wait"),
            ],
            ..Default::default()
        };
        Gpu::new(gpu_config)
    });

    let win_cfg = resolved_icon.apply_to_window_config_for_theme(
        WindowConfig {
            title: config.title.clone(),
            width: config.width,
            height: config.height,
            resizable: true,
            decorations: !title_bar.enabled,
            min_width: config.min_width,
            min_height: config.min_height,
            // 零白屏首帧保护：初始隐藏窗口，待 DWM 属性设置与首帧呈现完成后自动显示。
            visible: false,
            surface_alpha: if wants_backdrop.is_some() {
                SurfaceAlpha::PreMultiplied
            } else {
                SurfaceAlpha::Opaque
            },
            backdrop: wants_backdrop,
            frame_pacing: config.frame_pacing,
            corner_preference: config.corner_preference,
            borderless_shadow: config.borderless_shadow,
            ..Default::default()
        },
        resolved_theme == ThemeKind::Dark,
    );

    let window =
        PlatformWindow::new(&win_cfg).map_err(|err| format!("failed to open window: {err}"))?;

    let mut adapter = FacadeAppAdapter::new(config, app);
    let viewport_pass_factories = adapter.collect_viewport_pass_factories();
    let startup_handle = StartupHandle::new(adapter.ui_ctx.wake.clone());
    let splash = SplashController::with_system_motion(adapter.config.splash.clone(), Instant::now());
    adapter.app.attach_wakeup(adapter.ui_ctx.wake.clone());
    adapter.app.attach_startup(startup_handle.clone());

    let runner_title_bar = unbound_app::window_runner::TitleBarConfig {
        enabled: title_bar.enabled,
        height: title_bar.height.px(),
        show_icon: title_bar.show_icon,
        show_minimize: title_bar.show_minimize,
        show_maximize: title_bar.show_maximize,
        show_close: title_bar.show_close,
    };

    let mut runner = unbound_app::window_runner::WindowedRunner::new(adapter, &win_cfg)
        .with_app_icon(resolved_icon)
        .with_startup_trace(startup_trace)
        .with_deferred_show_on_first_frame(true)
        .with_preloaded_font_db(preloaded_font_db)
        .with_splash_controller(splash, startup_handle)
        .with_title_bar_config(runner_title_bar);

    #[cfg(windows)]
    {
        runner = runner.with_preloaded_gpu(preloaded_gpu);
    }

    #[cfg(feature = "control-plane")]
    {
        runner = runner
            .with_control_plane_config(control_plane_cfg)
            .with_control_extension(|runtime, method, params| {
                dispatch_app_control_command(runtime.application_mut().app_mut(), method, params)
            });
    }

    for factory in viewport_pass_factories {
        runner.register_viewport_pass_factory(move || factory());
    }

    window
        .run(runner)
        .map_err(|err| format!("event loop exited with error: {err}"))?;
    Ok(())
}

/// 门面内容图元在 `unbound-app` 运行时中的固定节点键。
const FACADE_CONTENT_NODE_KEY: u64 = 0x554E_4246_4143_4144;

/// 将高层 [`UnboundApp`] 适配为 [`unbound_app::Application`] 的运行时宿主适配器。
///
/// 在 `AppRuntime` 与 `OffscreenTestHarness` 中复用 `unbound-app` 完整的事件仲裁、
/// 托管 [`ScaleOsdConfig`] 生命周期与离屏 Vulkan 渲染管线，并将 [`Application::draw_scale_osd`]
/// 透传给 [`UnboundApp::draw_scale_osd`]。
pub struct FacadeAppAdapter<A: UnboundApp> {
    config: AppConfig,
    app: A,
    ui_ctx: AppContext,
    text: TextSystem,
    icon_atlas: IconAtlas,
    icon_frame_counter: u64,
}

impl<A: UnboundApp> FacadeAppAdapter<A> {
    /// 基于 [`AppConfig`] 与高层 [`UnboundApp`] 创建适配器实例。
    #[must_use]
    pub fn new(config: AppConfig, app: A) -> Self {
        let (title_bar_height, caption_buttons_width) = if config.custom_title_bar {
            (
                config.title_bar.resolved_height(),
                config.title_bar.resolved_caption_buttons_width(),
            )
        } else {
            (0.0, 0.0)
        };
        let resolved_theme =
            resolve_theme_preference(config.theme_preference, None, config.initial_theme);
        let mut ui_ctx = AppContext {
            viewport: Rect::new(0.0, 0.0, config.width as f32, config.height as f32),
            physical_size: (config.width.max(1), config.height.max(1)),
            cursor: Vec2::ZERO,
            scale: 1.0,
            ui_scale: 1.0,
            theme: resolved_theme,
            system_accent: None,
            transparency_enabled: true,
            surface_style: unbound_theme::SurfaceStyle::Acrylic,
            corner_settings: unbound_theme::CornerSettings::default(),
            tab_sizing: unbound_theme::TabSizingSettings::default(),
            pending_corner_preference: None,
            motion_policy: unbound_app::MotionPolicy::normal(),
            loading_feedback_policy: unbound_theme::LoadingFeedbackPolicy::default(),
            single_click_cooldown_ms: 0,
            reduced_motion: false,
            title_bar_height,
            caption_buttons_width,
            layout_direction: LayoutDirection::Ltr,
            console_drawer_height: 0.0,
            backdrop: config.backdrop,
            backdrop_strength: sanitize_backdrop_strength(config.backdrop_strength),
            backdrop_active: false,
            window_focused: true,
            window_active: true,
            window_maximized: false,
            supports_global_window_positioning:
                unbound_platform::FloatingWindowCapabilities::current_platform()
                    .supports_global_positioning,
            dirty: true,
            theme_dirty: false,
            animation_requested: std::cell::Cell::new(false),
            scale_osd: ManagedScaleOsd::new(),
            frame_pacing_config: FramePacingConfig::default(),
            pending_frame_pacing_config: None,
            pending_interactive_notify: false,
            frame_pacing_telemetry: default_facade_frame_pacing_telemetry(
                FramePacingConfig::default(),
            ),
            frame_headroom: FrameHeadroomSnapshot::default_const(),
            global_drag_state: unbound_workspace::GlobalDragState::new(),
            last_drag_consumed_by_widget: false,
            pending_ops: Vec::new(),
            wake: WakeHandle::new(),
        };
        ui_ctx.set_scale_osd_config(config.scale_osd);
        ui_ctx.pending_ops.clear();
        Self {
            config,
            app,
            ui_ctx,
            text: TextSystem::new(),
            icon_atlas: IconAtlas::new(),
            icon_frame_counter: 0,
        }
    }

    /// 只读访问内部封装的 [`UnboundApp`]。
    #[must_use]
    pub const fn app(&self) -> &A {
        &self.app
    }

    /// 可变访问内部封装的 [`UnboundApp`]。
    pub fn app_mut(&mut self) -> &mut A {
        &mut self.app
    }

    /// 只读访问同步后的门面 [`AppContext`]。
    #[must_use]
    pub const fn ui_context(&self) -> &AppContext {
        &self.ui_ctx
    }

    /// 采集封装应用通过 [`UnboundApp::register_viewport_pass_factory`] 登记的全部自定义 3D 视口 Pass 工厂。
    #[must_use]
    pub fn collect_viewport_pass_factories(&mut self) -> Vec<ViewportPassFactory> {
        collect_app_viewport_pass_factories(&mut self.app)
    }

    fn sync_from_runtime_ctx(&mut self, rt_ctx: &RuntimeAppContext) {
        self.ui_ctx.viewport = Rect::new(0.0, 0.0, rt_ctx.viewport.x, rt_ctx.viewport.y);
        self.ui_ctx.scale = rt_ctx.os_scale;
        self.ui_ctx.ui_scale = rt_ctx.ui_scale;
        self.ui_ctx.theme = rt_ctx.theme;
        self.ui_ctx.transparency_enabled = rt_ctx.transparency_enabled();
        self.ui_ctx.surface_style = rt_ctx.surface_style();
        self.ui_ctx.corner_settings = rt_ctx.corner_settings();
        self.ui_ctx.tab_sizing = rt_ctx.tab_sizing();
        self.ui_ctx.backdrop = BackdropPreference::from_window_backdrop(rt_ctx.backdrop());
        self.ui_ctx.backdrop_strength = rt_ctx.backdrop_strength();
        self.ui_ctx.motion_policy = rt_ctx.motion_policy();
        self.ui_ctx.reduced_motion = rt_ctx.motion_policy().reduced_motion;
        self.ui_ctx.loading_feedback_policy = rt_ctx.loading_feedback_policy();
        self.ui_ctx.single_click_cooldown_ms = rt_ctx.single_click_cooldown_ms();
        self.ui_ctx.window_focused = rt_ctx.window_focused;
        self.ui_ctx.window_maximized = rt_ctx.window_maximized;
        self.ui_ctx.layout_direction = rt_ctx.i18n.borrow().direction();
        if rt_ctx.title_bar_height() > 0.0 || rt_ctx.caption_buttons_width() > 0.0 {
            self.ui_ctx.title_bar_height = rt_ctx.title_bar_height();
            self.ui_ctx.caption_buttons_width = rt_ctx.caption_buttons_width();
        }
        self.ui_ctx.supports_global_window_positioning =
            rt_ctx.supports_global_window_positioning();
        self.ui_ctx.scale_osd.set_config(rt_ctx.scale_osd_config());
        self.ui_ctx.scale_osd.sync_scale_silent(rt_ctx.ui_scale);
        let _ = self.ui_ctx.scale_osd.take_dirty();
        self.ui_ctx.frame_pacing_config = rt_ctx.frame_pacing_config();
        self.ui_ctx
            .sync_frame_pacing_telemetry(rt_ctx.frame_pacing_telemetry());
        self.ui_ctx.sync_frame_headroom(rt_ctx.frame_headroom());
        self.ui_ctx.global_drag_state = rt_ctx.global_drag_state().clone();
        self.ui_ctx.last_drag_consumed_by_widget = rt_ctx.last_drag_consumed_by_widget();
    }

    fn flush_pending_ops_to_runtime(&mut self, rt_ctx: &mut RuntimeAppContext) -> bool {
        let mut mutated = false;
        if let Some(cfg) = self.ui_ctx.take_pending_frame_pacing_config() {
            rt_ctx.set_frame_pacing_config(cfg);
            mutated = true;
        }
        if self.ui_ctx.take_pending_interactive_notify() {
            rt_ctx.notify_interactive();
        }
        if self.ui_ctx.pending_ops.is_empty() {
            if mutated {
                self.sync_from_runtime_ctx(rt_ctx);
            }
            return mutated;
        }
        let ops = core::mem::take(&mut self.ui_ctx.pending_ops);
        for op in ops {
            match op {
                PendingContextOp::SetUiScale(s) => {
                    let _ = rt_ctx.set_ui_scale(s);
                }
                PendingContextOp::SetUiScaleSilent(s) => {
                    let _ = rt_ctx.set_ui_scale_silent(s);
                }
                PendingContextOp::StepUiScale(d) => {
                    let _ = rt_ctx.step_ui_scale(d);
                }
                PendingContextOp::SetScaleOsdEnabled(enabled) => {
                    rt_ctx.set_scale_osd_enabled(enabled);
                }
                PendingContextOp::SetScaleOsdConfig(cfg) => {
                    rt_ctx.set_scale_osd_config(cfg);
                }
                PendingContextOp::DismissScaleOsd => {
                    rt_ctx.dismiss_scale_osd();
                }
                PendingContextOp::SetTheme(theme) => {
                    rt_ctx.theme = theme;
                }
                PendingContextOp::SetTransparencyEnabled(enabled) => {
                    rt_ctx.set_transparency_enabled(enabled);
                }
                PendingContextOp::SetSurfaceStyle(style) => {
                    rt_ctx.set_surface_style(style);
                }
                PendingContextOp::SetWindowOuterRect(rect) => {
                    rt_ctx.set_window_outer_rect_current(rect);
                }
                PendingContextOp::SetWindowMinSize(min_size) => {
                    rt_ctx.set_window_min_size(min_size);
                }
                PendingContextOp::SetWindowMaxSize(max_size) => {
                    rt_ctx.set_window_max_size(max_size);
                }
                PendingContextOp::SetWindowMaximized {
                    maximized,
                    normal_bounds,
                } => {
                    rt_ctx.set_window_maximized_with_bounds(maximized, normal_bounds);
                }
                PendingContextOp::SetCornerSettings(settings) => {
                    rt_ctx.set_corner_settings(settings);
                }
                PendingContextOp::SetTabSizing(settings) => {
                    rt_ctx.set_tab_sizing(settings);
                }
                PendingContextOp::SetCornerPreference(pref) => {
                    rt_ctx.set_corner_preference(pref);
                }
                PendingContextOp::SetBackdrop(pref) => {
                    rt_ctx.set_backdrop(pref.to_window_backdrop());
                }
                PendingContextOp::SetBackdropStrength(strength) => {
                    rt_ctx.set_backdrop_strength(strength);
                }
                PendingContextOp::SetMotionPolicy(policy) => {
                    rt_ctx.set_motion_policy(policy);
                }
                PendingContextOp::ApplyMotionSettings(settings) => {
                    rt_ctx.apply_motion_settings(&settings);
                }
                PendingContextOp::SetLoadingFeedbackPolicy(policy) => {
                    rt_ctx.set_loading_feedback_policy(policy);
                }
                PendingContextOp::ApplyLoadingFeedbackSettings(settings) => {
                    rt_ctx.apply_loading_feedback_settings(&settings);
                }
                PendingContextOp::SetSingleClickCooldownMs(cooldown_ms) => {
                    rt_ctx.set_single_click_cooldown_ms(cooldown_ms);
                }
                PendingContextOp::BeginDataDrag(summary) => {
                    let _ = rt_ctx.begin_data_drag(summary);
                }
                PendingContextOp::UpdateDataDrag {
                    summary,
                    cursor,
                    effect,
                } => {
                    let _ = rt_ctx.update_data_drag(summary, cursor, effect);
                }
                PendingContextOp::EndDataDrag => {
                    let _ = rt_ctx.end_data_drag();
                }
                PendingContextOp::CancelDataDrag => {
                    let _ = rt_ctx.cancel_data_drag();
                }
                PendingContextOp::HideWindowAfterPresent => {
                    rt_ctx.hide_window_after_present();
                }
                PendingContextOp::MinimizeWindowAfterPresent => {
                    rt_ctx.minimize_window_after_present();
                }
                PendingContextOp::HideWindowAfterImmediateCloak => {
                    rt_ctx.hide_window_after_immediate_cloak();
                }
                PendingContextOp::SetContentShieldPolicy(policy) => {
                    rt_ctx.set_content_shield_policy(policy);
                }
                PendingContextOp::SetContentShieldActive {
                    active,
                    iconic_placeholder,
                } => {
                    rt_ctx.set_content_shield_active(active, iconic_placeholder);
                }
                PendingContextOp::SetContentShieldIconicSpec(spec) => {
                    rt_ctx.set_content_shield_iconic_spec(spec);
                }
                PendingContextOp::HideTargetWindowAfterImmediateCloak(target) => {
                    rt_ctx.hide_target_window_after_immediate_cloak(target);
                }
                PendingContextOp::SetTargetContentShieldPolicy { target, policy } => {
                    rt_ctx.set_target_content_shield_policy(target, policy);
                }
                PendingContextOp::SetTargetContentShieldActive {
                    target,
                    active,
                    iconic_placeholder,
                } => {
                    rt_ctx.set_target_content_shield_active(target, active, iconic_placeholder);
                }
            }
        }
        self.sync_from_runtime_ctx(rt_ctx);
        true
    }
}

impl<A: UnboundApp> Application for FacadeAppAdapter<A> {
    type State = ();

    fn init(&mut self, ctx: &mut RuntimeAppContext) -> Self::State {
        ctx.set_scale_osd_config(self.config.scale_osd);
        ctx.set_backdrop(self.config.backdrop.to_window_backdrop());
        ctx.set_backdrop_strength(self.config.effective_backdrop_strength());
        ctx.set_frame_pacing_config(self.config.frame_pacing);
        ctx.set_devtools_policy(self.config.devtools_policy);
        ctx.set_context_menu_screenshot_policy(self.config.context_menu_screenshot_policy);
        self.sync_from_runtime_ctx(ctx);
    }

    fn reduce(
        &mut self,
        _state: &mut Self::State,
        event: AppEvent,
        ctx: &mut RuntimeAppContext,
    ) -> EventOutcome {
        self.sync_from_runtime_ctx(ctx);
        match event {
            AppEvent::Click { pos, .. } => {
                self.ui_ctx.cursor = pos;
                self.app.on_click(&mut self.ui_ctx, pos.x, pos.y);
            }
            AppEvent::PointerMove { pos, .. } => {
                self.ui_ctx.cursor = pos;
                self.app.on_pointer_move(&mut self.ui_ctx, pos.x, pos.y);
            }
            AppEvent::Wheel { pos, delta, .. } => {
                self.ui_ctx.cursor = pos;
                self.app.on_wheel(&mut self.ui_ctx, delta.x, delta.y);
            }
            _ => {}
        }
        let mutated =
            self.flush_pending_ops_to_runtime(ctx) || core::mem::take(&mut self.ui_ctx.dirty);
        if mutated {
            EventOutcome::new(DirtyFlags::PAINT)
        } else {
            EventOutcome::default()
        }
    }

    fn view(&mut self, _state: &Self::State, view: &mut ViewBuilder<'_>) {
        self.ui_ctx.viewport = Rect::new(0.0, 0.0, view.ctx.viewport.x, view.ctx.viewport.y);
        self.ui_ctx.theme = view.ctx.theme;
        self.ui_ctx.global_drag_state = view.global_drag_state().clone();
        self.ui_ctx.layout_direction = view.ctx.direction;
        if view.ctx.title_bar_height() > 0.0 || view.ctx.caption_buttons_width() > 0.0 {
            self.ui_ctx.title_bar_height = view.ctx.title_bar_height();
            self.ui_ctx.caption_buttons_width = view.ctx.caption_buttons_width();
        }
        let scale = view.ctx.effective_scale;
        self.icon_frame_counter = self.icon_frame_counter.saturating_add(1);
        self.icon_atlas.begin_frame(self.icon_frame_counter);
        self.text.begin_frame(self.icon_frame_counter);
        let (arena_buf, spans_buf) = view.take_text_arena_bufs();
        let mut canvas = UiCanvas::new(&mut self.text, &mut self.icon_atlas, scale)
            .with_high_contrast(self.ui_ctx.theme == ThemeKind::HighContrast)
            .with_surface_context(self.ui_ctx.surface_context())
            .with_text_arena_bufs(arena_buf, spans_buf);
        self.app.draw(&self.ui_ctx, &mut canvas);
        let (arena_buf, spans_buf) = canvas.take_text_arena_bufs();
        let clip_aabbs = canvas.clip_aabbs();
        view.set_frame_text_arena(arena_buf, spans_buf, clip_aabbs);
        let (out, backdrops, custom_viewports, compare_diff_params) = canvas.into_widget_output();
        view.push_with_compare_diff(FACADE_CONTENT_NODE_KEY, out, compare_diff_params);
        for req in backdrops {
            view.request_backdrop(req);
        }
        for (idx, vp) in custom_viewports.into_iter().enumerate() {
            let mut node_desc = unbound_app::prelude::RawNodeDesc::container()
                .absolute()
                .size(vp.rect.size.x, vp.rect.size.y);
            node_desc.inset.left = vp.rect.origin.x;
            node_desc.inset.top = vp.rect.origin.y;
            let key = FACADE_CONTENT_NODE_KEY
                .wrapping_add(1)
                .wrapping_add((idx as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15))
                ^ vp.viewport_id.raw();
            let desc = unbound_widgets::CustomViewportDesc {
                viewport_id: vp.viewport_id,
                size: vp.rect.size,
                radius: vp.radius,
                border_width: vp.border_width,
                border_color: vp.border_color,
                tint: vp.tint,
                opacity: vp.opacity,
                render_scale: vp.render_scale,
                placeholder_color: vp.placeholder_color,
                fallback_external_texture: vp.fallback_external_texture,
                texture_slot: vp.texture_slot,
                interactive: vp.interactive,
                suppress_middle_auto_scroll: vp.suppress_middle_auto_scroll,
                consume_wheel: vp.consume_wheel,
                cursor: vp.cursor,
                alt: vp.alt.as_str(),
                z: vp.z,
            };
            view.custom_viewport_with_layout(key, node_desc, desc);
        }
    }

    fn draw_scale_osd(
        &mut self,
        _state: &Self::State,
        frame: &ScaleOsdFrame,
        view: &mut ViewBuilder<'_>,
    ) -> bool {
        self.ui_ctx.viewport = Rect::new(0.0, 0.0, view.ctx.viewport.x, view.ctx.viewport.y);
        self.ui_ctx.theme = view.ctx.theme;
        self.ui_ctx.global_drag_state = view.global_drag_state().clone();
        self.ui_ctx.ui_scale = frame.scale;
        let scale = view.ctx.effective_scale;
        let mut canvas = UiCanvas::new(&mut self.text, &mut self.icon_atlas, scale)
            .with_high_contrast(self.ui_ctx.theme == ThemeKind::HighContrast)
            .with_surface_context(self.ui_ctx.surface_context().with_supports_backdrop(false));
        let taken = self.app.draw_scale_osd(&self.ui_ctx, frame, &mut canvas);
        if taken {
            let out = canvas.into_topmost_overlay_output(MANAGED_SCALE_OSD_KEY, frame.pill_rect);
            view.push(MANAGED_SCALE_OSD_KEY, out);
            true
        } else {
            false
        }
    }

    fn on_after_layout(
        &mut self,
        _state: &mut Self::State,
        _layout: &LayoutQuery<'_>,
        ctx: &mut RuntimeAppContext,
    ) -> DirtyFlags {
        self.sync_from_runtime_ctx(ctx);
        self.app.poll_updates(&mut self.ui_ctx);
        let mutated =
            self.flush_pending_ops_to_runtime(ctx) || core::mem::take(&mut self.ui_ctx.dirty);
        if mutated {
            DirtyFlags::PAINT
        } else {
            DirtyFlags::NONE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn title_bar_regions_use_flush_46x32_buttons_and_preserve_min_drag() {
        let regions = TitleBarRegions::compute(1000.0, DEFAULT_TITLE_BAR_HEIGHT);
        assert_eq!(regions.bar.size.y, 32.0);
        assert_eq!(regions.close_btn, Rect::new(954.0, 0.0, 46.0, 32.0));
        assert_eq!(regions.max_btn, Rect::new(908.0, 0.0, 46.0, 32.0));
        assert_eq!(regions.min_btn, Rect::new(862.0, 0.0, 46.0, 32.0));
        assert_eq!(regions.drag.size.x, 862.0);
        assert!(regions.icon.is_some());

        assert_eq!(
            hit_test_title_bar(regions, 980.0, 16.0),
            Some(TitleBarHit::Close)
        );
        assert_eq!(
            hit_test_title_bar(regions, 930.0, 16.0),
            Some(TitleBarHit::ToggleMaximize)
        );
        assert_eq!(
            hit_test_title_bar(regions, 880.0, 16.0),
            Some(TitleBarHit::Minimize)
        );
        assert_eq!(
            hit_test_title_bar(regions, 200.0, 16.0),
            Some(TitleBarHit::Drag)
        );
        assert_eq!(hit_test_title_bar(regions, 200.0, 80.0), None);

        // 极窄窗口仍保证拖拽区至少保留 48px。
        let narrow = TitleBarRegions::compute(160.0, DEFAULT_TITLE_BAR_HEIGHT);
        assert!(narrow.drag.size.x >= TITLE_BAR_MIN_DRAG_WIDTH);
    }

    #[test]
    fn app_context_scale_osd_runtime_controls_and_silent_sync() {
        let mut ctx = AppContext {
            viewport: Rect::new(0.0, 0.0, 1000.0, 600.0),
            physical_size: (1000, 600),
            cursor: Vec2::ZERO,
            scale: 1.0,
            ui_scale: 1.0,
            theme: ThemeKind::Dark,
            system_accent: None,
            transparency_enabled: true,
            surface_style: unbound_theme::SurfaceStyle::Acrylic,
            corner_settings: unbound_theme::CornerSettings::default(),
            tab_sizing: unbound_theme::TabSizingSettings::default(),
            pending_corner_preference: None,
            motion_policy: unbound_app::MotionPolicy::reduced(),
            loading_feedback_policy: unbound_theme::LoadingFeedbackPolicy::default(),
            single_click_cooldown_ms: 0,
            reduced_motion: true,
            title_bar_height: 32.0,
            caption_buttons_width: WindowCaptionButtons::new().total_width(),
            layout_direction: LayoutDirection::Ltr,
            console_drawer_height: 0.0,
            backdrop: BackdropPreference::Mica,
            backdrop_strength: DEFAULT_BACKDROP_STRENGTH,
            backdrop_active: false,
            window_focused: true,
            window_active: true,
            window_maximized: false,
            supports_global_window_positioning: true,
            dirty: false,
            theme_dirty: false,
            animation_requested: std::cell::Cell::new(false),
            scale_osd: ManagedScaleOsd::new(),
            frame_pacing_config: FramePacingConfig::default(),
            pending_frame_pacing_config: None,
            pending_interactive_notify: false,
            frame_pacing_telemetry: default_facade_frame_pacing_telemetry(
                FramePacingConfig::default(),
            ),
            frame_headroom: FrameHeadroomSnapshot::default_const(),
            global_drag_state: unbound_workspace::GlobalDragState::new(),
            last_drag_consumed_by_widget: false,
            pending_ops: Vec::new(),
            wake: WakeHandle::new(),
        };
        assert_eq!(ctx.ui_scale(), 1.0);
        assert!(ctx.scale_osd_enabled());
        assert_eq!(
            ctx.scale_osd_config().anchor,
            unbound_math::RectAnchor::Center
        );
        assert!(!ctx.is_scale_osd_visible());

        // 静默缩放不唤醒浮层。
        assert!((ctx.set_ui_scale_silent(1.5) - 1.5).abs() < 1e-4);
        assert!((ctx.ui_scale() - 1.5).abs() < 1e-4);
        assert!(!ctx.is_scale_osd_visible());

        // 显式缩放唤醒浮层，dismiss 立即关闭。
        assert!((ctx.set_ui_scale(1.75) - 1.75).abs() < 1e-4);
        assert!(ctx.is_scale_osd_visible());
        ctx.dismiss_scale_osd();
        assert!(!ctx.is_scale_osd_visible());

        // 步进缩放唤醒浮层，运行期关闭立即隐藏。
        assert!((ctx.step_ui_scale(1) - 2.0).abs() < 1e-4);
        assert!(ctx.is_scale_osd_visible());
        ctx.set_scale_osd_config(
            ScaleOsdConfig::default().with_anchor(unbound_math::RectAnchor::BottomLeft),
        );
        assert_eq!(
            ctx.scale_osd_config().anchor,
            unbound_math::RectAnchor::BottomLeft
        );
        ctx.set_scale_osd_enabled(false);
        assert!(!ctx.scale_osd_enabled());
        assert!(!ctx.is_scale_osd_visible());
    }

    #[test]
    fn app_config_defaults_enable_mica_system_theme_and_direct_first_frame() {
        let cfg = AppConfig::default();
        assert!(cfg.custom_title_bar);
        assert!(cfg.show_title_bar_icon);
        assert_eq!(cfg.backdrop, BackdropPreference::Mica);
        assert_eq!(cfg.theme_preference, ThemePreference::System);
        // ADR-0070 演进：默认关闭启动遮罩、首帧直出主壳，并保留显式 opt-in。
        assert!(!cfg.splash.enabled);
        assert!(SplashConfig::enabled().enabled);
        assert!(cfg.icon.is_none());
    }

    #[test]
    fn theme_preference_resolves_system_and_explicit_modes() {
        assert_eq!(
            resolve_theme_preference(ThemePreference::System, Some(true), ThemeKind::Light),
            ThemeKind::Dark
        );
        assert_eq!(
            resolve_theme_preference(ThemePreference::System, Some(false), ThemeKind::Dark),
            ThemeKind::Light
        );
        assert_eq!(
            resolve_theme_preference(ThemePreference::System, None, ThemeKind::Dark),
            ThemeKind::Dark
        );
        assert_eq!(
            resolve_theme_preference(ThemePreference::Light, Some(true), ThemeKind::Dark),
            ThemeKind::Light
        );
        assert_eq!(ThemePreference::System.resolve(true), ThemeKind::Dark);
        assert_eq!(ThemePreference::System.resolve(false), ThemeKind::Light);
    }

    #[test]
    fn backdrop_preference_maps_transparent_to_platform_material() {
        assert_eq!(
            BackdropPreference::Transparent.to_window_backdrop(),
            Some(WindowBackdropMaterial::Transparent)
        );
        assert_eq!(BackdropPreference::None.to_window_backdrop(), None);
    }

    #[test]
    fn title_bar_config_defaults_and_builders() {
        let default_cfg = TitleBarConfig::default();
        assert!(default_cfg.enabled);
        assert_eq!(default_cfg.height, TitleBarHeight::Compact);
        assert!(default_cfg.show_icon);
        assert!(default_cfg.subtitle.is_none());
        assert!(default_cfg.show_minimize);
        assert!(default_cfg.show_maximize);
        assert!(default_cfg.show_close);
        assert_eq!(default_cfg.backdrop_mode, TitleBarBackdropMode::Auto);
        assert_eq!(default_cfg.resolved_height(), 32.0);
        assert!(default_cfg.resolve_transparent(true));
        assert!(!default_cfg.resolve_transparent(false));

        let custom_cfg = TitleBarConfig::new()
            .height(TitleBarHeight::Tall)
            .subtitle("Workspace Preview")
            .show_icon(false)
            .show_minimize(false)
            .show_maximize(false)
            .show_close(true)
            .backdrop_mode(TitleBarBackdropMode::SolidSurface);
        assert_eq!(custom_cfg.height, TitleBarHeight::Tall);
        assert_eq!(custom_cfg.subtitle.as_deref(), Some("Workspace Preview"));
        assert!(!custom_cfg.show_icon);
        assert!(!custom_cfg.show_minimize);
        assert!(!custom_cfg.show_maximize);
        assert!(custom_cfg.show_close);
        assert_eq!(custom_cfg.resolved_height(), 48.0);
        assert!(!custom_cfg.resolve_transparent(true));

        let disabled_cfg = TitleBarConfig::new().enabled(false);
        assert_eq!(disabled_cfg.resolved_height(), 0.0);
    }

    #[test]
    fn title_bar_regions_respect_button_visibility_and_height() {
        let cfg = TitleBarConfig::new()
            .height(TitleBarHeight::Tall)
            .show_maximize(false);
        let regions = TitleBarRegions::compute_for_config(1000.0, &cfg, false);
        assert_eq!(regions.bar.size.y, 48.0);
        assert_eq!(regions.close_btn, Rect::new(954.0, 0.0, 46.0, 48.0));
        assert_eq!(regions.max_btn.size.x, 0.0);
        assert_eq!(regions.min_btn, Rect::new(908.0, 0.0, 46.0, 48.0));
        assert_eq!(regions.drag.size.x, 908.0);
        assert_eq!(
            hit_test_title_bar(regions, 930.0, 24.0),
            Some(TitleBarHit::Minimize)
        );
        assert_eq!(
            hit_test_title_bar(regions, 970.0, 24.0),
            Some(TitleBarHit::Close)
        );
        assert_eq!(
            hit_test_title_bar(regions, 500.0, 24.0),
            Some(TitleBarHit::Drag)
        );

        let close_only = TitleBarConfig::new()
            .height(TitleBarHeight::Custom(40.0))
            .show_minimize(false)
            .show_maximize(false)
            .show_close(true);
        let close_regions = TitleBarRegions::compute_for_config(800.0, &close_only, false);
        assert_eq!(close_regions.bar.size.y, 40.0);
        assert_eq!(close_regions.close_btn, Rect::new(754.0, 0.0, 46.0, 40.0));
        assert_eq!(close_regions.max_btn.size.x, 0.0);
        assert_eq!(close_regions.min_btn.size.x, 0.0);
        assert_eq!(close_regions.drag.size.x, 754.0);
    }

    #[test]
    fn app_config_defaults_enable_control_plane_and_support_builders() {
        let cfg = AppConfig::default();
        assert_eq!(cfg.control_plane_policy, ControlPlanePolicy::Enabled);
        assert!(cfg.control_plane_app_name.is_none());

        let auto_cfg = AppConfig::default()
            .with_control_plane_policy(ControlPlanePolicy::Auto)
            .with_control_plane_app_name("Demo Studio");
        assert_eq!(auto_cfg.control_plane_policy, ControlPlanePolicy::Auto);
        assert_eq!(
            auto_cfg.control_plane_app_name.as_deref(),
            Some("Demo Studio")
        );

        let disabled_cfg = AppConfig::default().disable_control_plane();
        assert_eq!(
            disabled_cfg.control_plane_policy,
            ControlPlanePolicy::Disabled
        );
    }

    #[test]
    fn control_plane_app_name_derives_valid_slug() {
        assert_eq!(
            derive_control_plane_app_name(Some("My Custom App!"), "Ignored"),
            "my-custom-app"
        );
        assert_eq!(
            derive_control_plane_app_name(None, "Hello Unbound UI"),
            "hello-unbound-ui"
        );
        assert_eq!(
            derive_control_plane_app_name(Some("   "), "Tool_v2.0"),
            "tool_v2-0"
        );
    }

    #[derive(Default)]
    struct TestControlApp {
        counter: i64,
        last_action: Option<String>,
    }

    impl UnboundApp for TestControlApp {
        fn title(&self) -> &str {
            "Test Control App"
        }

        fn draw(&mut self, _ctx: &AppContext, _canvas: &mut UiCanvas<'_>) {}

        fn control_commands(&self) -> Vec<ControlCommandSpec> {
            vec![ControlCommandSpec {
                name: String::from("app.increment"),
                description: String::from("Increment counter"),
                risk: CommandRisk::Mutating,
                params_schema: serde_json::json!({
                    "type": "object",
                    "properties": { "delta": { "type": "integer" } }
                }),
            }]
        }

        fn on_control_command(
            &mut self,
            method: &str,
            params: serde_json::Value,
        ) -> Result<serde_json::Value, String> {
            if method == "app.increment" {
                let delta = params
                    .get("delta")
                    .and_then(serde_json::Value::as_i64)
                    .unwrap_or(1);
                self.counter += delta;
                Ok(serde_json::json!({ "counter": self.counter }))
            } else {
                Err(format!("unknown control command: {method}"))
            }
        }

        fn inspect_controls(&self) -> Vec<CustomControlInfo> {
            vec![CustomControlInfo {
                control_id: String::from("main-canvas"),
                role: String::from("canvas"),
                label: String::from("Main Canvas"),
                state: serde_json::json!({ "counter": self.counter }),
                actions: vec![String::from("reset"), String::from("zoom")],
            }]
        }

        fn on_custom_control_action(
            &mut self,
            control_id: &str,
            action: &str,
            params: serde_json::Value,
        ) -> Result<serde_json::Value, String> {
            if control_id == "main-canvas" && action == "reset" {
                self.counter = 0;
                self.last_action = Some(format!("{control_id}.{action}:{params}"));
                Ok(serde_json::json!({ "ok": true, "counter": self.counter }))
            } else {
                Err(format!(
                    "unknown custom control action: {control_id}.{action}"
                ))
            }
        }
    }

    #[test]
    fn dual_track_control_command_collection_and_dispatch() {
        let mut app = TestControlApp {
            counter: 3,
            last_action: None,
        };

        let cmds = collect_app_control_commands(&app);
        assert!(cmds.iter().any(|c| c.name == CONTROL_INSPECT_COMMAND));
        assert!(cmds.iter().any(|c| c.name == CONTROL_ACTION_COMMAND));
        assert!(cmds.iter().any(|c| c.name == "app.increment"));

        let inc = dispatch_app_control_command(
            &mut app,
            "app.increment",
            serde_json::json!({ "delta": 4 }),
        )
        .expect("app.increment should succeed");
        assert_eq!(inc["counter"], 7);

        let inspected = dispatch_app_control_command(
            &mut app,
            CONTROL_INSPECT_COMMAND,
            serde_json::Value::Null,
        )
        .expect("app.control.inspect should succeed");
        let list = inspected.as_array().expect("controls should be an array");
        assert_eq!(list.len(), 1);
        assert_eq!(list[0]["controlId"], "main-canvas");
        assert_eq!(list[0]["state"]["counter"], 7);

        // 兼容 camelCase `controlId` 与 snake_case `control_id`。
        let act = dispatch_app_control_command(
            &mut app,
            CONTROL_ACTION_COMMAND,
            serde_json::json!({
                "controlId": "main-canvas",
                "action": "reset",
                "params": { "reason": "test" }
            }),
        )
        .expect("app.control.action should succeed");
        assert_eq!(act["counter"], 0);
        assert!(app.last_action.is_some());

        assert!(
            dispatch_app_control_command(
                &mut app,
                CONTROL_ACTION_COMMAND,
                serde_json::json!({ "action": "reset" })
            )
            .is_err()
        );
        assert!(
            dispatch_app_control_command(&mut app, "app.missing", serde_json::Value::Null).is_err()
        );
    }

    #[test]
    fn runner_host_hidpi_scale_osd_hit_top_anchor_priority_and_boundary_guards() {
        let mut ctx = AppContext {
            viewport: Rect::new(0.0, 0.0, 1000.0, 600.0),
            physical_size: (2000, 1200),
            cursor: Vec2::ZERO,
            scale: 2.0,
            ui_scale: 1.0,
            theme: ThemeKind::Dark,
            system_accent: None,
            transparency_enabled: true,
            surface_style: unbound_theme::SurfaceStyle::Acrylic,
            corner_settings: unbound_theme::CornerSettings::default(),
            tab_sizing: unbound_theme::TabSizingSettings::default(),
            pending_corner_preference: None,
            motion_policy: unbound_app::MotionPolicy::reduced(),
            loading_feedback_policy: unbound_theme::LoadingFeedbackPolicy::default(),
            single_click_cooldown_ms: 0,
            reduced_motion: true,
            title_bar_height: 32.0,
            caption_buttons_width: WindowCaptionButtons::new().total_width(),
            layout_direction: LayoutDirection::Ltr,
            console_drawer_height: 0.0,
            backdrop: BackdropPreference::Mica,
            backdrop_strength: DEFAULT_BACKDROP_STRENGTH,
            backdrop_active: false,
            window_focused: true,
            window_active: true,
            window_maximized: false,
            supports_global_window_positioning: true,
            dirty: false,
            theme_dirty: false,
            animation_requested: std::cell::Cell::new(false),
            scale_osd: ManagedScaleOsd::new(),
            frame_pacing_config: FramePacingConfig::default(),
            pending_frame_pacing_config: None,
            pending_interactive_notify: false,
            frame_pacing_telemetry: default_facade_frame_pacing_telemetry(
                FramePacingConfig::default(),
            ),
            frame_headroom: FrameHeadroomSnapshot::default_const(),
            global_drag_state: unbound_workspace::GlobalDragState::new(),
            last_drag_consumed_by_widget: false,
            pending_ops: Vec::new(),
            wake: WakeHandle::new(),
        };
        // 1. TopCenter 锚点与 32px 标题栏重叠，且 HiDPI os_scale = 2.0。
        ctx.set_scale_osd_config(
            ScaleOsdConfig::default()
                .with_anchor(unbound_math::RectAnchor::TopCenter)
                .with_margin(4.0),
        );
        let _ = ctx.set_ui_scale(1.25);
        assert!((ctx.effective_scale() - 2.5).abs() < 1e-4);

        let frame = ctx.scale_osd_frame().expect("TopCenter OSD visible");
        assert!(
            frame.pill_rect.origin.y < 32.0,
            "TopCenter OSD should overlap title bar region"
        );
        let title_regions = TitleBarRegions::compute_for_config(
            ctx.viewport.size.x,
            &TitleBarConfig::default(),
            false,
        );
        let reset_center = frame.reset_rect.center();
        assert_eq!(
            hit_test_title_bar(title_regions, reset_center.x, reset_center.y),
            Some(TitleBarHit::Drag),
            "same coordinate lies inside title bar drag strip"
        );

        // 2. 物理坐标 (eff = 2.5) 经 physical_to_logical 换算后准确命中胶囊，优先于标题栏捕获。
        let phys_x = (reset_center.x * ctx.effective_scale()) as f64;
        let phys_y = (reset_center.y * ctx.effective_scale()) as f64;
        let logical = ctx.physical_to_logical(phys_x, phys_y);
        assert!((logical.x - reset_center.x).abs() < 1e-3);
        assert!((logical.y - reset_center.y).abs() < 1e-3);
        ctx.cursor = logical;

        let mut captured = false;
        assert!(ctx.handle_scale_osd_left_press(logical, &mut captured));
        assert!(captured);
        assert_eq!(ctx.scale_osd_pressed(), Some(ScaleOsdButton::Reset));
        assert!(ctx.handle_scale_osd_left_release(&mut captured));
        assert!(!captured);
        assert!((ctx.ui_scale() - 1.0).abs() < 1e-4);
        // 缩放从 1.25 -> 1.0 后指针按 old_eff/new_eff 换算并保持在胶囊内悬停。
        assert!((ctx.cursor.x - reset_center.x * 1.25).abs() < 1e-2);
        assert!(ctx.scale_osd.state().is_hovered());

        // 3. 点击胶囊空白边缘区域也应被捕获并在释放时吞掉，不透传。
        let frame_100 = ctx.scale_osd_frame().expect("OSD still visible at 100%");
        let blank_pt = Vec2::new(
            frame_100.pill_rect.origin.x + 2.0,
            frame_100.pill_rect.origin.y + 2.0,
        );
        ctx.cursor = blank_pt;
        assert!(ctx.handle_scale_osd_left_press(blank_pt, &mut captured));
        assert!(captured);
        assert_eq!(ctx.scale_osd_pressed(), None);
        assert!(ctx.handle_scale_osd_left_release(&mut captured));
        assert!(!captured);

        // 4. 边界禁用守卫：100% 时点 `-` 不降标，350% 时点 `+` 不升标。
        let zoom_out_pt = frame_100.zoom_out_rect.center();
        ctx.cursor = zoom_out_pt;
        assert!(ctx.handle_scale_osd_left_press(zoom_out_pt, &mut captured));
        assert!(ctx.handle_scale_osd_left_release(&mut captured));
        assert!(
            (ctx.ui_scale() - 1.0).abs() < 1e-4,
            "disabled ZoomOut at 100% must not change ui_scale"
        );

        let _ = ctx.set_ui_scale(3.5);
        let frame_max = ctx.scale_osd_frame().expect("OSD visible at 350%");
        let zoom_in_pt = frame_max.zoom_in_rect.center();
        ctx.cursor = zoom_in_pt;
        assert!(ctx.handle_scale_osd_left_press(zoom_in_pt, &mut captured));
        assert!(ctx.handle_scale_osd_left_release(&mut captured));
        assert!(
            (ctx.ui_scale() - 3.5).abs() < 1e-4,
            "disabled ZoomIn at 350% must not change ui_scale"
        );
    }

    #[test]
    fn run_app_headless_rejects_offscreen_for_ui_and_smoke_modes() {
        for mode in [
            unbound_app::LaunchMode::HeadlessUi,
            unbound_app::LaunchMode::HeadlessSmoke,
        ] {
            let opts = unbound_app::LaunchOptions {
                mode,
                offscreen: true,
                ..unbound_app::LaunchOptions::default()
            };
            let err = run_app_headless(AppConfig::default(), TestControlApp::default(), opts)
                .expect_err("run_app_headless must reject --offscreen");
            assert!(err.contains("--offscreen"), "unexpected error: {err}");
        }
    }

    #[test]
    fn facade_app_context_forwards_atomic_bounds_constraints_and_capabilities() {
        struct BoundsFacadeApp;
        impl UnboundApp for BoundsFacadeApp {
            fn title(&self) -> &str {
                "BoundsFacade"
            }
            fn poll_updates(&mut self, ctx: &mut AppContext) {
                assert!(ctx.supports_global_window_positioning());
                assert!(!ctx.is_maximized());
                ctx.set_window_outer_rect_current(unbound_platform::ScreenRect::new(
                    240, 120, 1280, 720,
                ));
                ctx.set_window_min_size(Some((640, 400)));
                ctx.set_window_max_size(Some((1920, 1080)));
                ctx.set_window_maximized_with_bounds(
                    false,
                    Some(unbound_platform::ScreenRect::new(100, 80, 1000, 700)),
                );
            }
            fn draw(&mut self, _ctx: &AppContext, _canvas: &mut UiCanvas<'_>) {}
        }

        let adapter = FacadeAppAdapter::new(AppConfig::default(), BoundsFacadeApp);
        let mut rt = unbound_app::AppRuntime::new(adapter, Vec2::new(800.0, 600.0));
        rt.sync_supports_global_window_positioning(true);
        let _ = rt.frame(0.0);

        let cmds = rt.drain_window_commands();
        assert_eq!(
            cmds,
            vec![
                unbound_app::WindowCommand::SetOuterRect(unbound_platform::ScreenRect::new(
                    240, 120, 1280, 720,
                )),
                unbound_app::WindowCommand::SetMinSize(Some((640, 400))),
                unbound_app::WindowCommand::SetMaxSize(Some((1920, 1080))),
                unbound_app::WindowCommand::SetMaximized {
                    maximized: false,
                    normal_bounds: Some(unbound_platform::ScreenRect::new(100, 80, 1000, 700)),
                },
            ]
        );

        // 同步 Wayland 能力标志与最大化状态后，门面 AppContext 应即时反映。
        rt.sync_supports_global_window_positioning(false);
        rt.sync_window_maximized(true);
        let _ = rt.dispatch(unbound_app::AppEvent::PointerMove {
            pos: Vec2::new(10.0, 10.0),
            hovered: None,
        });
        assert!(!rt.app().ui_context().supports_global_window_positioning());
        assert!(rt.app().ui_context().is_maximized());
    }

    #[test]
    fn facade_app_context_forwards_content_shield_commands_and_clipboard_sequence() {
        let policy = unbound_platform::WindowContentShieldPolicy {
            cloak_on_minimize: true,
            cloak_on_session_lock: true,
            cloak_on_power_suspend: true,
            intercept_nc_minimize_button: true,
            enable_iconic_placeholder_on_trigger: true,
        };
        let spec = unbound_platform::IconicPlaceholderSpec::new(
            [0x1A, 0x1C, 0x20, 0xFF],
            [0xC0, 0xC4, 0xCC, 0xFF],
            unbound_platform::IconicPlaceholderEmblem::PadlockOutline,
        );
        let target = unbound_platform::WindowId(7);

        struct ShieldFacadeApp {
            policy: unbound_platform::WindowContentShieldPolicy,
            spec: unbound_platform::IconicPlaceholderSpec,
            target: unbound_platform::WindowId,
        }
        impl UnboundApp for ShieldFacadeApp {
            fn title(&self) -> &str {
                "ShieldFacade"
            }
            fn poll_updates(&mut self, ctx: &mut AppContext) {
                let _seq: u64 = ctx.clipboard_sequence_number();
                ctx.set_content_shield_policy(self.policy);
                ctx.set_content_shield_iconic_spec(self.spec);
                ctx.set_content_shield_active(true, Some(self.spec));
                ctx.minimize_window_after_present();
                ctx.hide_window_after_present();
                ctx.hide_window_after_immediate_cloak();
                ctx.set_target_content_shield_policy(self.target, self.policy);
                ctx.set_target_content_shield_active(self.target, true, None);
                ctx.hide_target_window_after_immediate_cloak(self.target);
            }
            fn draw(&mut self, _ctx: &AppContext, _canvas: &mut UiCanvas<'_>) {}
        }

        let adapter = FacadeAppAdapter::new(
            AppConfig::default(),
            ShieldFacadeApp {
                policy,
                spec,
                target,
            },
        );
        let mut rt = unbound_app::AppRuntime::new(adapter, Vec2::new(800.0, 600.0));
        let _ = rt.frame(0.0);

        let cmds = rt.drain_window_commands();
        assert_eq!(
            cmds,
            vec![
                unbound_app::WindowCommand::SetContentShieldPolicy(policy),
                unbound_app::WindowCommand::SetContentShieldIconicSpec(spec),
                unbound_app::WindowCommand::SetContentShieldActive {
                    active: true,
                    iconic_placeholder: Some(spec),
                },
                unbound_app::WindowCommand::MinimizeAfterCleanPresent,
                unbound_app::WindowCommand::HideAfterCleanPresent,
                unbound_app::WindowCommand::HideAfterImmediateCloak,
                unbound_app::WindowCommand::SetTargetContentShieldPolicy { target, policy },
                unbound_app::WindowCommand::SetTargetContentShieldActive {
                    target,
                    active: true,
                    iconic_placeholder: None,
                },
                unbound_app::WindowCommand::HideTargetAfterImmediateCloak { target },
            ]
        );
    }

    #[test]
    fn facade_app_context_exposes_dynamic_caption_width_and_ltr_rtl_safe_insets() {
        struct NoopApp;
        impl UnboundApp for NoopApp {
            fn title(&self) -> &str {
                "SafeInsetsFacade"
            }
            fn draw(&mut self, _ctx: &AppContext, _canvas: &mut UiCanvas<'_>) {}
        }

        // 1. 默认三键自绘标题栏（LTR）：宽度动态来源于 WindowCaptionButtons::total_width()。
        let expected_3btn = WindowCaptionButtons::new().total_width();
        let adapter_default = FacadeAppAdapter::new(AppConfig::default(), NoopApp);
        assert_eq!(
            adapter_default.ui_context().caption_buttons_width(),
            expected_3btn
        );
        assert_eq!(
            adapter_default.ui_context().title_bar_safe_insets(),
            Edges::ltrb(0.0, DEFAULT_TITLE_BAR_HEIGHT, expected_3btn, 0.0)
        );

        // 2. 仅两键（隐藏最小化）且通过运行时切换为 RTL：安全区自动切换至左侧。
        let expected_2btn = WindowCaptionButtons::new()
            .show_minimize(false)
            .total_width();
        let cfg_2btn = AppConfig {
            title_bar: TitleBarConfig::default()
                .height(TitleBarHeight::Tall)
                .show_minimize(false),
            ..AppConfig::default()
        };
        let adapter_2btn = FacadeAppAdapter::new(cfg_2btn, NoopApp);
        let mut rt = unbound_app::AppRuntime::new(adapter_2btn, Vec2::new(800.0, 600.0));
        rt.context_mut()
            .i18n
            .borrow_mut()
            .set_rtl_override(Some(true));
        let _ = rt.frame(0.0);
        assert_eq!(rt.app().ui_context().caption_buttons_width(), expected_2btn);
        assert_eq!(
            rt.app().ui_context().title_bar_safe_insets(),
            Edges::ltrb(expected_2btn, TitleBarHeight::Tall.px(), 0.0, 0.0)
        );

        // 3. 关闭自定义标题栏时返回 0.0 与全零安全区。
        let cfg_disabled = AppConfig {
            custom_title_bar: false,
            ..AppConfig::default()
        };
        let adapter_disabled = FacadeAppAdapter::new(cfg_disabled, NoopApp);
        assert_eq!(adapter_disabled.ui_context().caption_buttons_width(), 0.0);
        assert_eq!(
            adapter_disabled.ui_context().title_bar_safe_insets(),
            Edges::ZERO
        );
    }

    #[test]
    fn app_config_backdrop_strength_defaults_and_sanitizes() {
        let default_cfg = AppConfig::default();
        assert_eq!(default_cfg.backdrop, BackdropPreference::Mica);
        assert!((default_cfg.backdrop_strength - DEFAULT_BACKDROP_STRENGTH).abs() < 1e-6);
        assert!((default_cfg.effective_backdrop_strength() - 1.0).abs() < 1e-6);

        let clamped_low = AppConfig::default()
            .with_backdrop(BackdropPreference::Acrylic)
            .with_backdrop_strength(-0.5);
        assert_eq!(clamped_low.backdrop, BackdropPreference::Acrylic);
        assert!((clamped_low.backdrop_strength - 0.0).abs() < 1e-6);

        let clamped_high = AppConfig::default().with_backdrop_strength(1.8);
        assert!((clamped_high.backdrop_strength - 1.0).abs() < 1e-6);

        let nan_cfg = AppConfig {
            backdrop_strength: f32::NAN,
            ..AppConfig::default()
        };
        assert!((nan_cfg.effective_backdrop_strength() - DEFAULT_BACKDROP_STRENGTH).abs() < 1e-6);

        let inf_cfg = AppConfig::default().with_backdrop_strength(f32::INFINITY);
        assert!((inf_cfg.backdrop_strength - DEFAULT_BACKDROP_STRENGTH).abs() < 1e-6);
    }

    #[test]
    fn resolve_facade_backdrop_clear_alpha_matches_dual_path_contract() {
        // 标准后景通道激活（Win11 22621+）：clear_alpha = 1.0 - strength，触底 0.0 退出透明态。
        let (alpha_full, active_full) = resolve_facade_backdrop_clear_alpha_for_build(
            true,
            true,
            ThemeKind::Dark,
            1.0,
            true,
            Some(22621),
        );
        assert!((alpha_full - 0.0).abs() < 1e-6);
        assert!(active_full);

        let (alpha_half, active_half) = resolve_facade_backdrop_clear_alpha_for_build(
            true,
            true,
            ThemeKind::Dark,
            0.4,
            true,
            Some(22621),
        );
        assert!((alpha_half - 0.6).abs() < 1e-6);
        assert!(active_half);

        let (alpha_zero, active_zero) = resolve_facade_backdrop_clear_alpha_for_build(
            true,
            true,
            ThemeKind::Dark,
            0.0,
            true,
            Some(22621),
        );
        assert!((alpha_zero - 1.0).abs() < 1e-6);
        assert!(!active_zero);

        // 原生 DWM Mica 路径失活时（window_active = false）不强写 clear_alpha，交由 DWM 原生响应 WM_NCACTIVATE(0)。
        let (alpha_inactive, active_inactive) = resolve_facade_backdrop_clear_alpha_for_build(
            true,
            true,
            ThemeKind::Dark,
            0.8,
            false,
            Some(22621),
        );
        assert!((alpha_inactive - 0.2).abs() < 1e-6);
        assert!(active_inactive);

        // 非有限值回退默认 1.0；高对比度、透明关闭、无通道或非 Windows（None）时强制退回不透明 1.0。
        let (alpha_nan, active_nan) = resolve_facade_backdrop_clear_alpha_for_build(
            true,
            true,
            ThemeKind::Light,
            f32::NAN,
            true,
            Some(22621),
        );
        assert!((alpha_nan - 0.0).abs() < 1e-6);
        assert!(active_nan);

        assert_eq!(
            resolve_facade_backdrop_clear_alpha_for_build(
                true,
                false,
                ThemeKind::Dark,
                0.8,
                true,
                Some(22621)
            ),
            (1.0, false)
        );
        assert_eq!(
            resolve_facade_backdrop_clear_alpha_for_build(
                true,
                true,
                ThemeKind::HighContrast,
                0.8,
                true,
                Some(22621)
            ),
            (1.0, false)
        );
        assert_eq!(
            resolve_facade_backdrop_clear_alpha_for_build(
                false,
                true,
                ThemeKind::Dark,
                0.8,
                true,
                Some(22621)
            ),
            (1.0, false)
        );
        assert_eq!(
            resolve_facade_backdrop_clear_alpha_for_build(
                true,
                true,
                ThemeKind::Dark,
                0.8,
                true,
                None
            ),
            (1.0, false)
        );
        // 无构建号平台下真实探测入口必须安全返回不透明 1.0。
        if unbound_platform::windows_build().is_none() {
            assert_eq!(
                resolve_facade_backdrop_clear_alpha(true, true, ThemeKind::Dark, 0.8, true),
                (1.0, false)
            );
        }
    }

    #[test]
    fn facade_app_adapter_syncs_startup_and_runtime_backdrop_and_strength() {
        struct BackdropFacadeApp {
            stage: u8,
        }
        impl UnboundApp for BackdropFacadeApp {
            fn title(&self) -> &str {
                "BackdropFacade"
            }
            fn on_pointer_move(&mut self, ctx: &mut AppContext, _x: f32, _y: f32) {
                if self.stage == 0 {
                    self.stage = 1;
                    assert_eq!(ctx.backdrop(), BackdropPreference::Tabbed);
                    assert!((ctx.backdrop_strength() - 0.35).abs() < 1e-6);
                    ctx.set_backdrop(BackdropPreference::Acrylic);
                    ctx.set_backdrop_strength(0.65);
                } else if self.stage == 1 {
                    self.stage = 2;
                    assert_eq!(ctx.backdrop(), BackdropPreference::Acrylic);
                    assert!((ctx.backdrop_strength() - 0.65).abs() < 1e-6);
                    // 越界与非有限输入均应规范化并同步至底层运行时。
                    ctx.set_backdrop_strength(f32::NAN);
                    ctx.set_backdrop(BackdropPreference::None);
                }
            }
            fn draw(&mut self, _ctx: &AppContext, _canvas: &mut UiCanvas<'_>) {}
        }

        let cfg = AppConfig::default()
            .with_backdrop(BackdropPreference::Tabbed)
            .with_backdrop_strength(0.35);
        let adapter = FacadeAppAdapter::new(cfg, BackdropFacadeApp { stage: 0 });
        let mut rt = unbound_app::AppRuntime::new(adapter, Vec2::new(800.0, 600.0));

        // 1. 启动期 init 将 AppConfig.backdrop 与 backdrop_strength 同步下发至 AppRuntime。
        assert_eq!(rt.backdrop(), Some(WindowBackdropMaterial::Tabbed));
        assert!((rt.backdrop_strength() - 0.35).abs() < 1e-6);

        // 2. 首次交互分发通过 PendingContextOp 运行期切换 Acrylic + 0.65。
        let _ = rt.dispatch(unbound_app::AppEvent::PointerMove {
            pos: Vec2::new(10.0, 10.0),
            hovered: None,
        });
        assert_eq!(rt.backdrop(), Some(WindowBackdropMaterial::Acrylic));
        assert!((rt.backdrop_strength() - 0.65).abs() < 1e-6);
        assert_eq!(
            rt.app().ui_context().backdrop(),
            BackdropPreference::Acrylic
        );
        assert!((rt.app().ui_context().backdrop_strength() - 0.65).abs() < 1e-6);

        // 3. 再次交互分发验证 NaN 规范化回退 1.0 与关闭后景材质同步。
        let _ = rt.dispatch(unbound_app::AppEvent::PointerMove {
            pos: Vec2::new(20.0, 20.0),
            hovered: None,
        });
        assert_eq!(rt.backdrop(), None);
        assert!((rt.backdrop_strength() - DEFAULT_BACKDROP_STRENGTH).abs() < 1e-6);
        assert_eq!(rt.app().ui_context().backdrop(), BackdropPreference::None);
        assert!((rt.app().ui_context().backdrop_strength() - 1.0).abs() < 1e-6);
    }

    #[test]
    fn upgrade_present_for_backdrop_upgrades_once_from_none_without_thrashing() {
        let mut present = PresentConfig::from_sync_mode(&[], unbound_gpu::PresentSyncMode::Auto);
        assert_eq!(present.composite_alpha, CompositeAlphaMode::Opaque);

        // 1. 以 BackdropPreference::None 启动时保持 Opaque（ADR-0014），不误触发升格。
        assert!(!upgrade_present_for_backdrop(&mut present, true, false));
        assert_eq!(present.composite_alpha, CompositeAlphaMode::Opaque);

        // 2. 运行期首次切入非 None 材质且驱动支持预乘时，升格一次并要求重建交换链。
        assert!(upgrade_present_for_backdrop(&mut present, true, true));
        assert_eq!(present.composite_alpha, CompositeAlphaMode::PreMultiplied);

        // 3. 后续切换其他材质或调整强度（含触底 0.0）不再触发重建（ADR-0001）。
        assert!(!upgrade_present_for_backdrop(&mut present, true, true));
        assert!(!upgrade_present_for_backdrop(&mut present, true, false));
        assert_eq!(present.composite_alpha, CompositeAlphaMode::PreMultiplied);

        // 4. 软件光栅或不支持预乘的驱动永不升格。
        let mut sw_present = PresentConfig::from_sync_mode(&[], unbound_gpu::PresentSyncMode::Auto);
        assert!(!upgrade_present_for_backdrop(&mut sw_present, false, true));
        assert_eq!(sw_present.composite_alpha, CompositeAlphaMode::Opaque);
    }

    #[test]
    fn facade_app_adapter_forwards_devtools_and_screenshot_policies_to_runtime() {
        struct PolicyTestApp;
        impl UnboundApp for PolicyTestApp {
            fn title(&self) -> &str {
                "PolicyTest"
            }

            fn draw(&mut self, _ctx: &AppContext, canvas: &mut UiCanvas<'_>) {
                canvas.text_elided(
                    Rect::new(16.0, 48.0, 120.0, 24.0),
                    "Complete unelided text from UiCanvas arena",
                    14.0,
                    Token::TEXT_PRIMARY,
                );
            }
        }

        let cfg = AppConfig::default()
            .with_devtools_policy(DevToolsPolicy::HotkeyOnly)
            .with_context_menu_screenshot_policy(unbound_app::ContextMenuScreenshotPolicy::Always);
        let adapter = FacadeAppAdapter::new(cfg, PolicyTestApp);
        let mut rt = unbound_app::AppRuntime::new(adapter, Vec2::new(640.0, 480.0));
        let _ = rt.frame(0.016);

        assert_eq!(rt.devtools_policy(), DevToolsPolicy::HotkeyOnly);
        assert_eq!(
            rt.context_menu_screenshot_policy(),
            unbound_app::ContextMenuScreenshotPolicy::Always
        );
        assert_eq!(
            rt.last_frame_text_arena().hit_test(Vec2::new(30.0, 56.0)),
            Some("Complete unelided text from UiCanvas arena")
        );
    }
}
