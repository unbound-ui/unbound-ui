//! `unbound-ui` 外部桌面应用统一入口（Facade）。
//!
//! 对外隐藏内部 20 余个底层 crate 的复杂组装细节，提供：
//! - [`run_app`] + [`UnboundApp`]：默认自带正式无边框自绘标题栏（`TitleBarChrome` + 46×32
//!   贴边三键）、Win11 Mica 云母后景、跟随系统深浅色主题、单窗口同宿启动画面、Vulkan 交换链、
//!   `AtlasSet` 字形图集、`FramePacer` 静止零渲染节流与跨线程 [`WakeHandle`]；
//! - [`AppIcon`]：统一多分辨率应用图标管线（同步任务栏、标题栏 16px 图标与启动画面大图标）；
//! - [`NavigationShell`]：开箱即用的 Win11 透明云母导航轨 + 右侧圆角内容区高层壳层；
//! - [`UiCanvas`] + [`TextSystem`]：开箱即用的圆角矩形、图像、文本塑形与 `unbound-widgets` 渲染；
//! - [`unbound_headless`] / [`unbound_theme`] / [`unbound_widgets`] 重导出。

pub mod app;
pub mod canvas;
pub mod layout;
pub mod navigation;
pub mod settings;
pub mod text;

pub use unbound_app::icon;
pub use unbound_app::splash;

pub use app::{
    AppConfig, AppContext, BackdropPreference, DEFAULT_TITLE_BAR_HEIGHT, ThemePreference,
    TitleBarHit, TitleBarRegions, UnboundApp, WakeHandle, WorkspaceConfig, hit_test_title_bar,
    run_app,
};
pub use canvas::UiCanvas;
pub use layout::{HStack, ScrollState, VStack, WidgetRouter};
pub use navigation::{
    NAVIGATION_VIEW_SETTINGS_ID, NavigationShell, NavigationViewBackButtonVisible,
    NavigationViewDesc, NavigationViewDisplayMode, NavigationViewEvent, NavigationViewIcon,
    NavigationViewItem, NavigationViewItemHeader, NavigationViewItemSeparator,
    NavigationViewLayout, NavigationViewMenuItem, NavigationViewPaneDisplayMode,
    NavigationViewState,
};
pub use settings::{
    AccentBrand, AccentMode, AppearanceSettings, BackdropPreferenceKind, BackgroundFit,
    BackgroundMode, BackgroundSettings, BuiltinSettingsModule, DisplaySettings, FontSettings,
    JsonSettingsStore, LanguageSettings, Locale, LocaleOption, MotionSettings, NoopSettingsHooks,
    ReducedMotionMode, SettingsActionDecoder, SettingsCanvasView, SettingsEvent, SettingsItemMeta,
    SettingsModuleDescriptor, SettingsModuleId, SettingsPreviewCardDesc, SettingsRegistry,
    SettingsRenderHooks, SettingsSearchHit, SettingsSearchIndex, SettingsState, SettingsStrings,
    SettingsViewConfig, SettingsViewState, ThemeModeToggleDesc, WIN11_ACCENT_PALETTE,
    WIN11_SOLID_BACKGROUND_PALETTE, apply_event, compute_readability_scrim,
};
pub use text::TextSystem;
pub use unbound_app::icon::AppIcon;
pub use unbound_app::splash::{
    SplashBackground, SplashConfig, SplashController, SplashFrame, SplashPhase, SplashTickResult,
    StartupHandle,
};
pub use unbound_widgets as widgets;
pub use unbound_widgets::ergonomics::UiWidget;

pub use unbound_app::{
    ActiveLeaseInfo, ByteBudgetLru, IdleReclaimCallback, InterruptCallback, OperationSilenceGuard,
    ResourceKey, ResourceLease, ResourceOwnerPriority, ResourceOwnerSpec, ResourceRegistry,
    ResourceTelemetrySnapshot, SemanticRegion, SemanticRegionSpace,
};
pub use unbound_headless::{Frame, FrameBuilder, Harness, NodeKind, Report};
pub use unbound_icons::{
    AnimatedIconPreset, AnimatedIconSource, BitmapIconSource, DuotonePreset, FillRule,
    FluentGlyphSpec, FluentIcon, FluentIconCategory, FontIconFamily, FontIconLayer, FontIconSource,
    IconAtlas, IconAtlasFormat, IconAtlasSlot, IconAtlasStats, IconAtlasUpload, IconCacheKey,
    IconImageData, IconLayer, IconLayerColor, IconLayerSource, IconObjectFit, IconRasterMode,
    IconRenderOptions, IconSource, IconVariant, ImageIconSource, LayeredIconSource, LineCap,
    LineJoin, PathIconSource, PathPaint, StockIconId, SvgColorMode, SvgData, SvgIconSource, Symbol,
    SymbolIconSource, SystemIconKind, SystemIconSource,
};
pub use unbound_math::{Rect, Vec2};
pub use unbound_platform::{WindowCornerPreference, WindowIcon, WindowIconFrame};
pub use unbound_theme::{Palette, ThemeKind, ThemeLut, ThemeSet, Token};
pub use unbound_widgets::title_bar::{TitleBarChrome, WindowCaptionButton, WindowCaptionKind};
pub use unbound_widgets::title_bar_widget::TitleBarWidgetDesc;
pub use unbound_widgets::{
    AcrylicPreset, ControlState, IconDrawCommand, IconEmitContext, InputDropdownDesc,
    InputDropdownFooter, InputDropdownItem, InputDropdownLayout, InputDropdownShortcutItem,
    InputDropdownState, InputDropdownStyle, NestedHoverPopoverState, Placement, PointerPhase,
    WidgetIcon, WidgetOutput, compute_input_dropdown_layout, emit_input_dropdown,
    emit_input_dropdown_with_shaper,
};

pub use unbound_widgets::{
    CpuStageTiming, CustomMetric, GpuStageTiming, PerfMetricSection, PerfSeverity,
    PerfStatusBarAction, PerfStatusBarItemDesc, PerfStatusBarItemState, PerfStatusBarStyle,
    PerfStatusLabels, PerfStatusNoisePolicy, PerformanceMonitorAction, PerformanceMonitorDesc,
    PerformanceMonitorMode, PerformanceMonitorState, PerformanceSnapshot, ResourceWatermarks,
};
pub use unbound_widgets::{
    DevToolsDockSide, DevToolsEventFilter, DevToolsLayoutSnapshot, DevToolsLocale,
    DevToolsPerfStats, DevToolsPolicy, DevToolsStrings, DevToolsTab, DevToolsTargetWindow,
    ForcedPseudoStates, PseudoStateKind,
};
pub use unbound_world::NodeDebugMeta;
