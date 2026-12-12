//! `unbound-ui` 外部桌面应用统一入口（Facade）。
//!
//! 对外隐藏内部 20 余个底层 crate 的复杂组装细节，提供：
//! - [`run_app`] + [`UnboundApp`]：默认自带正式无边框自绘标题栏（`TitleBarChrome` + 46×32
//!   贴边三键）、Win11 Mica 云母后景、跟随系统深浅色主题、单窗口同宿启动画面、Vulkan 交换链、
//!   `AtlasSet` 字形图集、`FramePacer` 静止零渲染节流、跨线程 [`WakeHandle`] 与默认开启的控制面网关；
//! - [`AppIcon`]：统一多分辨率应用图标管线（同步任务栏、标题栏 16px 图标与启动画面大图标）；
//! - [`NavigationShell`]：开箱即用的 Win11 透明云母导航轨 + 右侧圆角内容区高层壳层；
//! - [`UiCanvas`] + [`TextSystem`]：开箱即用的圆角矩形、图像、文本塑形与 `unbound-widgets` 渲染；
//! - [`unbound_headless`] / [`unbound_theme`] / [`unbound_widgets`] 重导出。
//!
//! 如需多标签、垂直标签栏、分屏停靠与命名工作空间，请直接使用 `unbound-app` 的
//! `WorkspaceWindowShell` + `WorkspaceDelegate` + `MultiWindowCoordinator`。

pub mod app;
pub mod canvas;
pub mod layout;
pub mod navigation;
pub mod settings;
pub mod text;

pub use unbound_app::console_capture as console;
pub use unbound_app::console_capture::ConsoleCaptureConfig;
pub use unbound_app::icon;
pub use unbound_app::scale_osd;
pub use unbound_app::splash;

#[cfg(feature = "control-plane")]
pub use app::ControlPlaneConfig;
pub use app::{
    AppConfig, AppContext, BackdropPreference, CONTROL_ACTION_COMMAND, CONTROL_INDICATOR_TTL,
    CONTROL_INSPECT_COMMAND, CommandRisk, ControlCommandSpec, ControlPlanePolicy,
    ControlPlaneTransport, CustomControlInfo, DEFAULT_TITLE_BAR_HEIGHT, FacadeAppAdapter,
    ThemePreference, TitleBarConfig, TitleBarHit, TitleBarRegions, UnboundApp, ViewportPassFactory,
    ViewportPassRegistrar, WakeHandle, collect_app_control_commands,
    collect_app_viewport_pass_factories, dispatch_app_control_command, hit_test_title_bar,
    is_control_indicator_visible, run_app,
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
    BackgroundMode, BackgroundSettings, BuiltinSettingsModule, DEFAULT_BACKGROUND_BLUR_STRENGTH,
    DisplaySettings, FontSettings, JsonSettingsStore, LanguageSettings, Locale, LocaleOption,
    MAX_BACKGROUND_BLUR_RADIUS, MotionSettings, NoopSettingsHooks, PROMPT_ACTION_ASK,
    PROMPT_ACTION_WINDOW_CLOSE_EXIT, PROMPT_ACTION_WINDOW_CLOSE_MINIMIZE_TO_TRAY,
    PROMPT_ID_WINDOW_CLOSE, PreviewBackdropVisual, PromptActionOption, PromptDecisionError,
    PromptDecisionRecord, PromptDecisionRegistry, PromptDecisionStore, PromptDescriptor,
    PromptDisplayPlacement, PromptSuppressionScope, PromptsAndBehaviorSettings, ReducedMotionMode,
    SETTINGS_DEVTOOLS_OPEN_KEY, SETTINGS_EXPANDER_CORNER_KEY, SETTINGS_PROMPT_CLEAR_ALL_KEY,
    SETTINGS_SELECT_CORNER_PRESET_KEY, SETTINGS_SELECT_CORNER_SCALE_KEY,
    SETTINGS_SELECT_DEVTOOLS_POLICY_KEY, SETTINGS_SELECT_WINDOW_CLOSE_KEY,
    SETTINGS_SLIDER_CORNER_N_KEY, SettingsActionDecoder, SettingsCanvasView, SettingsCard,
    SettingsCardDensity, SettingsCardGroup, SettingsCardIconPolicy, SettingsEvent,
    SettingsExpandableListItem, SettingsExpanderBody, SettingsExtensionSlot, SettingsHeroHeader,
    SettingsIconSlot, SettingsIconSlotWidget, SettingsItemMeta, SettingsListItemCard,
    SettingsListToolbar, SettingsModuleDescriptor, SettingsModuleId, SettingsPage,
    SettingsPreviewCardDesc, SettingsRegistry, SettingsRenderHooks, SettingsSearchHit,
    SettingsSearchIndex, SettingsSection, SettingsState, SettingsStrings, SettingsUpdateHero,
    SettingsViewConfig, SettingsViewState, ThemeModeToggleDesc, WIN11_ACCENT_PALETTE,
    WIN11_SOLID_BACKGROUND_PALETTE, apply_event, background_blur_radius, compute_readability_scrim,
    compute_readability_scrim_for_surface, format_settings_metadata,
    resolve_effective_backdrop_preference, settings_prompt_decision_clear_key,
    settings_prompt_decision_select_key, window_close_prompt_descriptor,
};
pub use text::TextSystem;
pub use unbound_app::icon::AppIcon;
pub use unbound_app::scale_osd::{ScaleOsdButton, ScaleOsdConfig, ScaleOsdFrame};
pub use unbound_app::splash::{
    SplashBackground, SplashConfig, SplashController, SplashFrame, SplashPhase, SplashTickResult,
    StartupHandle,
};
pub use unbound_widgets as widgets;
pub use unbound_widgets::ergonomics::UiWidget;

pub use unbound_app::{
    ActiveLeaseInfo, ByteBudgetLru, F6Result, FocusCause, FocusChanged, FocusId, FocusNode,
    FocusScope, FocusTrapLevel, FocusVisualPolicy, FocusVisualState, IdleReclaimCallback,
    InterruptCallback, LaunchMode, LaunchOptions, OperationSilenceGuard, ResourceKey,
    ResourceLease, ResourceOwnerPriority, ResourceOwnerSpec, ResourceRegistry,
    ResourceTelemetrySnapshot, RovingPolicy, ScopeId, SemanticRegion, SemanticRegionSpace,
    TabNavigationMode, TextInputMode, TextOverflow, app_args, is_headless_requested,
    launch_options, strip_framework_args,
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
pub use unbound_math::{Rect, RectAnchor, Vec2};
pub use unbound_platform::window::{Modifiers, PlatformKey};
pub use unbound_platform::{
    MonitorBounds, ScreenRect, TopologyAnchorKind, TopologySolveRequest, TopologySolveResult,
    WindowCornerPreference, WindowIcon, WindowIconFrame, enumerate_monitors,
    is_rect_contained_in_work_areas, maximal_work_area_rects, solve_window_topology,
};
pub use unbound_text::{SpanColor, ansi, syntax};
pub use unbound_theme::{
    CornerContext, CornerOverride, CornerPreset, CornerRadiusScale, CornerRole, CornerSettings,
    Palette, ResolvedCorner, ThemeKind, ThemeLut, ThemeSet, Token, WindowCornerTier,
};
pub use unbound_widgets::path_picker::{
    PATH_PICKER_BROWSE_BUTTON_WIDTH, PATH_PICKER_GAP, PathPickerDesc, PathPickerMode,
    PathValidationError, PathValidationStatus, append_subdir_if_missing, evaluate_path_status,
    validate_path,
};
pub use unbound_widgets::title_bar::{
    TITLE_BAR_FUSED_HEIGHT, TITLE_BAR_HEIGHT, TitleBarBackdropMode, TitleBarChrome, TitleBarDesc,
    TitleBarHeight, WindowCaptionButton, WindowCaptionButtons, WindowCaptionKind,
    WindowCaptionLabels,
};
pub use unbound_widgets::title_bar_widget::TitleBarWidgetDesc;
pub use unbound_widgets::{
    AcrylicPreset, ControlState, IconDrawCommand, IconEmitContext, InputDropdownDesc,
    InputDropdownFooter, InputDropdownItem, InputDropdownLayout, InputDropdownShortcutItem,
    InputDropdownState, InputDropdownStyle, NestedHoverPopoverState, Placement, PointerPhase,
    ResolvedSurfaceChrome, SurfaceChrome, SurfaceContext, SurfaceOverride, SurfaceRecipe,
    SurfaceRole, SurfaceStyle, ToggleSplitButtonDesc, ToggleSplitButtonState, ToggleSplitKey,
    ToggleSplitPart, WidgetIcon, WidgetOutput, compute_input_dropdown_layout, emit_input_dropdown,
    emit_input_dropdown_with_shaper, emit_toggle_split_button,
    render_toggle_split_button_with_part_states, toggle_split_dropdown_node,
    toggle_split_main_node,
};
pub use unbound_widgets::{
    UPDATE_BANNER_DEFAULT_HEIGHT, UPDATE_STATUS_BADGE_DEFAULT_SIZE, UpdateBannerAction,
    UpdateBannerDesc, UpdateBannerLabels, UpdateBannerLayout, UpdateBannerPartStates,
    UpdateBannerState, UpdateStatusBadgeDesc, UpdateStatusBadgeState, emit_update_banner,
    emit_update_banner_with_shaper, emit_update_status_badge, update_banner_action_for_hit,
    update_banner_dismiss_node, update_banner_primary_node, update_banner_secondary_node,
};

pub use unbound_app::{
    DEFAULT_TURNTABLE_SPEED_RAD_PER_SEC, ExternalTextureAddressMode, ExternalTextureFilter,
    ExternalTextureFormat, HdrAlphaMode, HdrChannelMode, HdrDiagnosticsConfig, HdrInspectorParams,
    HdrNormalMode, HdrToneMapOp, ManagedExternalTextureDesc, MeshAlphaMode, MeshShadingMode,
    MeshSubmesh, MeshSubmeshMaterial, MeshSurfaceTexture, MeshSurfaceTextureSlot, MeshVertex3D,
    MeshViewportParams, ProjectionMode, TextureAddressMode, ViewPreset, Viewport3DDragMode,
    Viewport3DEvent, Viewport3DNavigationConfig, Viewport3DNavigationPreset, Viewport3DState,
    ViewportCamera3D, ViewportId, ViewportUpAxis,
};
pub use unbound_devtools::{
    ConsoleLevel, ConsoleSource, ConsoleSourceFilter, DevToolsConsoleEntry, DevToolsConsoleStats,
    DevToolsDockSide, DevToolsEventFilter, DevToolsLayoutSnapshot, DevToolsLocale, DevToolsPanel,
    DevToolsPerfStats, DevToolsPolicy, DevToolsStrings, DevToolsTab, DevToolsTargetWindow,
    ForcedPseudoStates, PseudoStateKind,
};
pub use unbound_gpu::{
    CustomViewportPass, RenderTargetMode, ViewportColorSpace, ViewportDepthMode,
    ViewportDeviceContext, ViewportFrameInfo, ViewportMsaa, ViewportPassContext,
    ViewportPrePassContext, ViewportReadback, ViewportRenderPassDesc,
};
pub use unbound_widgets::{
    CAMERA_INSPECTOR_DEFAULT_TARGET_RANGE, CAMERA_INSPECTOR_DEFAULT_WIDTH,
    CAMERA_INSPECTOR_DEFAULT_Z, CAMERA_INSPECTOR_MAX_FOV_DEG, CAMERA_INSPECTOR_MIN_FOV_DEG,
    CameraInspectorLayout, CameraInspectorParamRowLayout, CameraInspectorPart,
    LIGHT_PAD_3D_DEFAULT_PAD_SIZE, LIGHT_PAD_3D_DEFAULT_WIDTH, LIGHT_PAD_3D_DEFAULT_Z,
    LIGHT_PAD_MAX_ROUGHNESS, LIGHT_PAD_MIN_ROUGHNESS, LIGHT_PAD_MIN_Z_COMPONENT,
    LightDirectionPad3DDesc, LightDirectionPad3DLabels, LightDirectionPadLayout,
    LightDirectionPadPart, VIEWPORT_3D_SCALE_BAR_BG_SUB_OFFSET,
    VIEWPORT_3D_SCALE_BAR_DEFAULT_MARGIN, VIEWPORT_3D_SCALE_BAR_DEFAULT_WIDTH_PX,
    VIEWPORT_3D_SCALE_BAR_DEFAULT_Z, VIEWPORT_3D_STATS_BG_SUB_OFFSET,
    VIEWPORT_3D_STATS_DEFAULT_COLLAPSE_WIDTH, VIEWPORT_3D_STATS_DEFAULT_MARGIN,
    VIEWPORT_3D_STATS_DEFAULT_Z, VIEWPORT_3D_STATS_TOGGLE_SUB_OFFSET,
    VIEWPORT_3D_TOOLBAR_BG_SUB_OFFSET, VIEWPORT_3D_TOOLBAR_DEFAULT_MARGIN,
    VIEWPORT_3D_TOOLBAR_DEFAULT_Z, Viewport3DCameraInspectorDesc, Viewport3DCameraInspectorLabels,
    Viewport3DDesc, Viewport3DHudAnchor, Viewport3DHudConfig, Viewport3DScaleBarDesc,
    Viewport3DScaleBarMetrics, Viewport3DStatsData, Viewport3DStatsOverlayDesc,
    Viewport3DStatsOverlayLabels, Viewport3DToolbarAction, Viewport3DToolbarDesc,
    Viewport3DToolbarLabels, WIREFRAME_COLOR_SWATCHES, camera_inspector_drag_event,
    camera_inspector_drag_event_with_target_range, camera_inspector_event_for_hit,
    compute_camera_inspector_layout, compute_light_pad_layout, compute_world_scale_bar,
    compute_world_scale_bar_with_unit, cycle_shading_mode, emit_light_direction_pad_3d,
    emit_light_direction_pad_3d_with_shaper, emit_viewport_3d, emit_viewport_3d_camera_inspector,
    emit_viewport_3d_camera_inspector_with_shaper, emit_viewport_3d_scale_bar,
    emit_viewport_3d_scale_bar_with_shaper, emit_viewport_3d_stats_overlay,
    emit_viewport_3d_stats_overlay_with_shaper, emit_viewport_3d_toolbar,
    emit_viewport_3d_toolbar_with_shaper, emit_viewport_3d_with_shaper,
    hemisphere_point_to_light_dir, light_dir_to_hemisphere_point, light_pad_event_for_interaction,
    light_pad_event_for_part, toolbar_action_to_event,
};
pub use unbound_widgets::{
    CodeBlockDesc, CodeBlockState, TERMINAL_LINE_HEIGHT, TerminalViewDesc, TerminalViewState,
    emit_code_block, emit_terminal_view, emit_terminal_view_with_glyphs,
};
pub use unbound_widgets::{
    CpuStageTiming, CustomMetric, GpuStageTiming, PerfMetricSection, PerfSeverity,
    PerfStatusBarAction, PerfStatusBarItemDesc, PerfStatusBarItemState, PerfStatusBarStyle,
    PerfStatusLabels, PerfStatusNoisePolicy, PerformanceMonitorAction, PerformanceMonitorDesc,
    PerformanceMonitorMode, PerformanceMonitorState, PerformanceSnapshot, ResourceWatermarks,
};
pub use unbound_widgets::{
    SOFT_WRAP_SAFETY_MARGIN_COLS, SoftWrapLayout, SoftWrapMode, SoftWrapStrategy, VirtualImeWrap,
    VisualCursorPos, VisualSubLine, compute_code_editor_text_view_width,
    compute_code_editor_wrap_max_cols, compute_soft_wrap_max_cols, grapheme_display_cols,
    subline_visual_cols_up_to, wrap_line_bytes, wrap_line_str,
};
pub use unbound_world::NodeDebugMeta;

#[cfg(feature = "updater")]
pub use unbound_updater;

pub use unbound_app::avoidance_session::{
    AvoidanceSession, AvoidanceSessionConfig, AvoidanceSessionOutput, DEFAULT_SIDE_STICKINESS_DP,
    DEFAULT_UPGRADE_COOLDOWN_MS, DEFAULT_UPGRADE_MARGIN_DP, DragBarrierSnapshot,
};
pub use unbound_app::flyout::{
    DEFAULT_FLYOUT_SAFE_MARGIN, FlyoutAvoidanceConfig, FlyoutBatchInput, FlyoutDesc, FlyoutExtent,
    FlyoutPadding, FlyoutPlacement, FlyoutScrollBody, FlyoutSizing, FlyoutSlot, FlyoutSlots,
    FlyoutTierAssignment, FrameExclusionZoneDecl, MAX_FLYOUT_BACKDROP_TIERS,
    assign_non_overlapping_flyout_tiers,
};

#[cfg(test)]
mod reexport_tests {
    use super::{
        ExternalTextureAddressMode, ExternalTextureFilter, ExternalTextureFormat, HdrAlphaMode,
        HdrChannelMode, HdrDiagnosticsConfig, HdrInspectorParams, HdrNormalMode, HdrToneMapOp,
        ManagedExternalTextureDesc, RectAnchor, TextureAddressMode,
    };

    #[test]
    fn facade_and_widgets_reexport_rect_anchor() {
        assert_eq!(RectAnchor::default(), unbound_widgets::RectAnchor::Center);
    }

    #[test]
    fn facade_reexports_hdr_inspector_and_managed_external_texture_types() {
        let params = HdrInspectorParams::default();
        assert_eq!(params.tone_map, HdrToneMapOp::AcesFilmic);
        assert_eq!(params.alpha_mode, HdrAlphaMode::Straight);
        assert_eq!(params.normal_mode, HdrNormalMode::None);
        assert_eq!(params.channel_mode, HdrChannelMode::Rgba);
        let _diag = HdrDiagnosticsConfig::default();
        let _fmt = ExternalTextureFormat::Rgba16Float;
        let _filter = ExternalTextureFilter::Linear;
        let _addr: ExternalTextureAddressMode = TextureAddressMode::ClampToEdge;
        let _desc = ManagedExternalTextureDesc::new(1, 1, false);
    }

    #[test]
    fn facade_reexports_monitor_topology_solver() {
        let monitors = [super::MonitorBounds {
            monitor_rect: super::ScreenRect::new(0, 0, 1920, 1080),
            work_area: super::ScreenRect::new(0, 0, 1920, 1040),
            scale_factor: 1.5,
            is_primary: true,
        }];
        let req = super::TopologySolveRequest::centered(1200, 800, 960, 520);
        let res = super::solve_window_topology(&monitors, req).expect("facade topology solve");
        assert!(super::is_rect_contained_in_work_areas(
            res.outer_rect,
            &monitors
        ));
        assert!((res.scale_factor - 1.5).abs() < 1e-6);
    }

    #[test]
    fn facade_reexports_prompt_decisions_and_prompts_behavior_module() {
        assert_eq!(
            super::BuiltinSettingsModule::PromptsAndBehavior.id(),
            "prompts_and_behavior"
        );
        let reg = super::PromptDecisionRegistry::with_builtins();
        assert!(reg.contains(super::PROMPT_ID_WINDOW_CLOSE));
        let mut store = super::PromptDecisionStore::new();
        assert!(
            store
                .set_window_close_action(Some(super::PROMPT_ACTION_WINDOW_CLOSE_EXIT))
                .is_ok()
        );
        assert_eq!(
            store.window_close_action(),
            Some(super::PROMPT_ACTION_WINDOW_CLOSE_EXIT)
        );
    }
}
