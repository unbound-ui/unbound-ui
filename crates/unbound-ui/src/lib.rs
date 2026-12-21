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
pub mod json_ui_state_store;
pub mod layout;
pub mod navigation;
pub mod reset;
pub mod settings;
pub mod text;
pub mod welcome;

/// 按域分级导出的组件库公开面（`unbound-widgets`）。
pub mod widgets {
    pub use unbound_widgets::*;
}

/// 按域分级导出的主题与令牌公开面（`unbound-theme`）。
pub mod theme {
    pub use unbound_theme::*;
}

/// 按域分级导出的输入、快捷键与焦点路由公开面（经由 `unbound-app` 透出）。
pub mod input {
    pub use unbound_app::input_arbiter;
    pub use unbound_app::{
        CommandId, CommandRegistry, CustomCursorId, F6Result, FocusCause, FocusChanged, FocusId,
        FocusNode, FocusScope, FocusTrapLevel, FocusVisualPolicy, FocusVisualState, InputChord,
        KeymapOverrides, NavAction, NavOutcome, NavState, NavTopology, RoutingPlan, RovingKey,
        RovingPolicy, ScopeId, ShortcutEngine, ShortcutInputEvent, TabNavigationMode,
        TextInputMode, TreeNavContext, TreeNavOp, TriggerPhase, VirtualCollectionKind,
        builtin_commands, builtin_contexts, derive_focus_id, derive_item_id, derive_scope_id,
        step_nav, step_nav_with_custom,
    };
}

/// 按域分级导出的几何与色彩数学类型公开面（`unbound-math`）。
pub mod math {
    pub use unbound_math::*;
}

/// 按域分级导出的节点与绘制 ABI 基础类型公开面（经由 `unbound-app` 透出）。
pub mod abi {
    pub use unbound_app::{Edges, FillColor, NodeCursorIcon};
}

/// 按域分级导出的跨平台窗口与系统能力公开面（`unbound-platform`）。
pub mod platform {
    pub use unbound_platform::*;
}

/// 高频桌面 UI 核心类型预导入模块（精简为 30–50 个常用类型，避免内部实现细节污染命名空间）。
pub mod prelude {
    pub use crate::app::{
        AppConfig, AppContext, BackdropPreference, FacadeAppAdapter, ThemePreference,
        TitleBarConfig, TitleBarHit, TitleBarRegions, UnboundApp, WakeHandle, run_app,
    };
    pub use crate::canvas::{TextHitSpan, UiCanvas};
    pub use crate::layout::{HStack, ScrollState, VStack, WidgetRouter};
    pub use crate::navigation::{
        NavigationShell, NavigationViewDesc, NavigationViewEvent, NavigationViewItem,
        NavigationViewState,
    };
    pub use crate::text::TextSystem;
    pub use unbound_app::{
        AppEvent, Application, DirtyFlags, Edges, EventOutcome, ViewBuilder, WidgetEventHandling,
        WidgetReduceOutcome,
    };
    pub use unbound_icons::{FluentIcon, IconVariant};
    pub use unbound_math::{Color, Rect, RectAnchor, Vec2};
    pub use unbound_platform::WindowBackdropMaterial;
    pub use unbound_theme::{Palette, ThemeKind, ThemeSet, Token};
}

pub use unbound_app::console_capture as console;
pub use unbound_app::console_capture::ConsoleCaptureConfig;
pub use unbound_app::crash;
pub use unbound_app::crash::{
    CrashBreadcrumb, CrashBreadcrumbRing, CrashReportCallback, CrashReportConfig,
    FLIGHT_FFI_CALLBACK_CAP, FLIGHT_GPU_ADAPTER_CAP, FLIGHT_GPU_BACKEND_CAP, FLIGHT_RECORDER_MAGIC,
    FLIGHT_RECORDER_VERSION, FRAME_FLIGHT_SNAPSHOT_BYTES, FlightFramePhase, FrameFlightRecorder,
    FrameFlightSnapshot, GLOBAL_FLIGHT_RECORDER, HostBreadcrumbExport, PanicReport,
    RuntimeFaultCallback, RuntimeFaultConfig, RuntimeFaultKind, RuntimeFaultReport,
    RuntimeMetadata, build_gpu_runtime_metadata, capture_flight_snapshot, clear_breadcrumbs,
    export_breadcrumbs_for_host, flight_recorder, install_ffi_panic_flight_observer,
    install_panic_hook, install_runtime_fault_handler, recent_breadcrumbs, record_breadcrumb,
    report_runtime_fault, runtime_metadata, set_runtime_metadata,
};
pub use unbound_app::date_time;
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
pub use canvas::{TextHitSpan, UiCanvas};
pub use layout::{HStack, ScrollState, VStack, WidgetRouter};
pub use navigation::{
    NAVIGATION_VIEW_SETTINGS_ID, NavigationShell, NavigationViewBackButtonVisible,
    NavigationViewDesc, NavigationViewDisplayMode, NavigationViewEvent, NavigationViewIcon,
    NavigationViewItem, NavigationViewItemHeader, NavigationViewItemSeparator,
    NavigationViewLayout, NavigationViewMenuItem, NavigationViewPaneDisplayMode,
    NavigationViewState,
};
pub use settings::{
    ARTIFACTS_PROTOCOL_VERSION, AccentBrand, AccentMode, AppCapabilityPermission,
    ArtifactOperationOutcome, ArtifactOperationResult, ArtifactsApplyPlan, ArtifactsApplyResult,
    ArtifactsApplyStatus, ArtifactsQueryResponse, BUILTIN_ARTIFACT_KEY_DESKTOP_SHORTCUT,
    BUILTIN_ARTIFACT_KEY_FILE_ASSOCIATIONS, BUILTIN_ARTIFACT_KEY_PATH_ENTRY,
    BUILTIN_ARTIFACT_KEY_START_MENU_SHORTCUT, BackgroundFit, BackgroundMode, BackgroundSettings,
    BuiltinSettingsModule, CONTENT_SCROLL_PERSIST_KEY, CORNER_PREVIEW_HEIGHT, CORNER_PREVIEW_WIDTH,
    CalendarDate, ContentSection, CornerPreviewDesc, DEFAULT_BACKDROP_STRENGTH,
    DEFAULT_BACKGROUND_BLUR_STRENGTH, DEFAULT_LINUX_READONLY_COMMAND_HINT,
    DEFAULT_SETTINGS_SIDEBAR_WIDTH, DEFAULT_TAB_FIXED_WIDTH, DEFAULT_TAB_MAX_WIDTH,
    DEFAULT_TAB_MIN_WIDTH, DRAG_GUARD_ADVANCED_SECTION_ID, DateComponentOrder,
    DateFormatPreference, DateTimeFormatSettings, DateTimeFormatter, DateTimeParts,
    DateTimeRegionPolicy, DefaultInstallArtifactsBackend, DiagnosticsBridge,
    DiagnosticsRuntimeState, DiagnosticsSnapshot, DragGuardPresetSetting, DragGuardSettings,
    FULL_PAGE_SEARCH_SCROLL_PERSIST_KEY, FontSettings, INSTALL_ARTIFACTS_REFRESH_DEBOUNCE_MS,
    INSTALLER_RECEIPT_FILE_NAME, InMemoryDiagnosticsBridge, InMemoryMcpSettingsBridge,
    InMemoryShortcutsBridge, InMemorySystemIntegrationBridge, InstallArtifactAction,
    InstallArtifactCategory, InstallArtifactDescriptor, InstallArtifactKind,
    InstallArtifactOperation, InstallArtifactStatus, InstallArtifactsBackend,
    InstallArtifactsBridgeOutcome, InstallArtifactsConfig, InstallArtifactsError,
    InstallArtifactsPhase, InstallArtifactsRuntime, InstallArtifactsSettingsBridge,
    InstallArtifactsState, InstallArtifactsStrings, InstallScope, LOADING_DELAY_UI_STEP_MS,
    LoadingFeedbackPolicy, LoadingFeedbackSettings, Locale, LocaleOption, LocalizedText,
    MAINTENANCE_STUB_FILE_NAME, MAX_BACKGROUND_BLUR_RADIUS, MAX_LOADING_DELAY_UI_MS,
    MAX_TAB_FIXED_WIDTH, MIN_TAB_FIXED_WIDTH, McpRuntimeSnapshot, McpRuntimeState, McpSection,
    McpSettingsBridge, McpTransportMode, MotionCategorySettings, MotionCategorySettingsMap,
    MotionSettings, NARROW_SETTINGS_SIDEBAR_WIDTH, NAV_SCROLL_PERSIST_KEY, NoopSettingsHooks,
    PROMPT_ACTION_ASK, PROMPT_ACTION_WINDOW_CLOSE_EXIT,
    PROMPT_ACTION_WINDOW_CLOSE_MINIMIZE_TO_TRAY, PROMPT_ID_WINDOW_CLOSE, PageBackgroundMode,
    ParsedRfc3339, PendingShortcutConflict, PerformanceHealthStatus, PermissionAuditEntry,
    PreviewBackdropVisual, PromptActionOption, PromptDecisionError, PromptDecisionRecord,
    PromptDecisionRegistry, PromptDecisionStore, PromptDescriptor, PromptDisplayPlacement,
    PromptSuppressionScope, ProtocolArtifactDescriptor, ProtocolError, ReducedMotionMode,
    ResolvedDateTimeFormat, SETTINGS_BREADCRUMB_HEADER_KEY, SETTINGS_DEVTOOLS_OPEN_KEY,
    SETTINGS_EXPANDER_ANIMATIONS_KEY, SETTINGS_EXPANDER_BACKGROUND_STYLE_KEY,
    SETTINGS_EXPANDER_CORNER_KEY, SETTINGS_EXPANDER_DRAG_GUARD_KEY,
    SETTINGS_EXPANDER_TYPOGRAPHY_KEY, SETTINGS_INSTALL_ARTIFACT_APPLY_BATCH_KEY,
    SETTINGS_INSTALL_ARTIFACT_DISCARD_PENDING_KEY, SETTINGS_INSTALL_ARTIFACT_REFRESH_KEY,
    SETTINGS_PAGE_FOOTER_DIRTY_BADGE_KEY, SETTINGS_PAGE_FOOTER_EXPORT_KEY,
    SETTINGS_PAGE_FOOTER_IMPORT_KEY, SETTINGS_PAGE_FOOTER_RESET_ALL_KEY,
    SETTINGS_PAGE_FOOTER_RESET_PAGE_KEY, SETTINGS_PAGE_TITLE, SETTINGS_PAGE_TRANSITION_KEY,
    SETTINGS_PROMPT_CLEAR_ALL_KEY, SETTINGS_SEARCH_DROPDOWN_KEY,
    SETTINGS_SEARCH_HIT_COUNT_BADGE_KEY, SETTINGS_SEARCH_INPUT_KEY,
    SETTINGS_SELECT_CORNER_PRESET_KEY, SETTINGS_SELECT_CORNER_SCALE_KEY,
    SETTINGS_SELECT_DEVTOOLS_POLICY_KEY, SETTINGS_SELECT_PAGE_BG_MODE_KEY,
    SETTINGS_SELECT_TAB_WIDTH_MODE_KEY, SETTINGS_SELECT_WINDOW_CLOSE_KEY,
    SETTINGS_SIDEBAR_FOOTER_MAX_ITEMS, SETTINGS_SIDEBAR_NARROW_WIDTH_BREAKPOINT,
    SETTINGS_SLIDER_BACKDROP_STRENGTH_KEY, SETTINGS_SLIDER_CORNER_N_KEY,
    SETTINGS_SLIDER_LOADING_DELAY_KEY, SETTINGS_SLIDER_TAB_FIXED_WIDTH_KEY,
    SETTINGS_SWITCH_ANIMATIONS_MASTER_KEY, STANDARD_GENERAL_MODULE_ID, SecondsOverride,
    SectionDensity, SectionStack, SettingsActionDecoder, SettingsBadge, SettingsCard,
    SettingsCardDensity, SettingsCardGroup, SettingsCardIconPolicy, SettingsEvent,
    SettingsExpandableListItem, SettingsExpanderBody, SettingsExtensionSlot, SettingsHeroHeader,
    SettingsIconSlot, SettingsIconSlotWidget, SettingsItemMeta, SettingsKeyOutcome,
    SettingsListItemCard, SettingsListToolbar, SettingsModuleDescriptor, SettingsModuleId,
    SettingsModuleKind, SettingsModulePlacement, SettingsPage, SettingsPageFooterActionsConfig,
    SettingsPreviewCardDesc, SettingsRegistry, SettingsRenderHooks, SettingsSearchHit,
    SettingsSearchIndex, SettingsSearchResultMode, SettingsSection, SettingsSidebarSurface,
    SettingsSidebarZone, SettingsStrings, SettingsSystem, SettingsSystemBuilder,
    SettingsUpdateHero, SettingsViewBuilderExt, SettingsViewConfig, SettingsViewState,
    ShortcutEntrySnapshot, ShortcutsBridge, ShortcutsRuntimeState, ShortcutsSnapshot, SidebarEntry,
    SidebarFooterItem, SidebarProjection, StandardDesktopCapabilities, StorageMigrationConflict,
    StorageMigrationStrategy, SystemDateTimeFormat, SystemIntegrationBridge,
    SystemIntegrationRuntimeState, SystemIntegrationSnapshot, TAB_FIXED_WIDTH_UI_STEP_DP,
    TabSizingSettings, TabWidthModePreference, ThemeModeToggleDesc, TimeClockPreference,
    TimeSecondsPreference, WIN11_ACCENT_PALETTE, WIN11_SOLID_BACKGROUND_PALETTE, WakeCallback,
    WallTime, Weekday, apply_event, apply_settings_to_context, apply_settings_to_facade_context,
    background_blur_radius, bind_install_artifacts_wake, compute_readability_scrim,
    compute_readability_scrim_for_surface, create_default_install_artifacts_bridge,
    decode_apply_result, decode_query_response, drag_guard_preset_to_runtime,
    drag_guard_settings_to_config, emit_corner_preview, encode_apply_plan,
    format_settings_metadata, render_drag_guard_settings_group,
    render_settings_backup_and_reset_section, render_settings_preview_card, render_settings_view,
    render_shortcuts_manager_content, render_soft_restart_banner,
    render_theme_preview_card_selector, resolve_builtin_artifact_i18n,
    resolve_effective_backdrop_preference, resolve_page_transparent_background,
    route_settings_event_with_install_artifacts, sanitize_backdrop_strength,
    settings_install_artifact_repair_key, settings_install_artifact_toggle_key,
    settings_page_title, settings_prompt_decision_clear_key, settings_prompt_decision_select_key,
    shortcut_entry_matches_filters, standard_general_module_description,
    standard_general_module_title, store_drag_guard_config, window_close_prompt_descriptor,
};
pub use text::TextSystem;
pub use unbound_app::InspectDiagnostic;
pub use unbound_app::icon::AppIcon;
pub use unbound_app::panel_stack::{
    PANEL_STACK_EDGE_AUTOSCROLL_MARGIN_DP, PANEL_STACK_SIDEBAR_GAP, PanelBodySlotHeight,
    PanelLayoutInput, PanelStackBuilder, PanelStackConfig, PanelStackContextMenuCallback,
    PanelStackHostMenuActionCallback, PanelStackLayoutPlan, PanelStackRuntimeState,
    compute_panel_stack_ghost_bar_rect, compute_panel_stack_insertion_line_rect,
    compute_panel_stack_layout, panel_stack_body_inner_key, panel_stack_body_slot_key,
    panel_stack_context_menu_key, panel_stack_ghost_overlay_key, panel_stack_header_main_key,
    panel_stack_header_row_key, panel_stack_header_trailing_key, panel_stack_insertion_line_key,
    panel_stack_item_key, panel_stack_live_region_key, panel_stack_scroll_key,
};
pub use unbound_app::persistence::{
    PersistedPanelStackState, sanitize_persisted_panel_stack_state,
};
pub use unbound_app::scale_osd::{ScaleOsdButton, ScaleOsdConfig, ScaleOsdFrame};
pub use unbound_app::splash::{
    SplashBackground, SplashConfig, SplashController, SplashFrame, SplashPhase, SplashTickResult,
    StartupHandle,
};
pub use unbound_app::ui_state_scope::PanelStackStore;
pub use unbound_widgets::ergonomics::{
    FocusContract, UiWidget, WidgetEventHandling, WidgetIntent, WidgetReduceCtx,
    WidgetReduceOutcome,
};
pub use unbound_widgets::panel_stack::{
    DragHandleVisibility, PANEL_STACK_BODY_SKIP_EPSILON, PANEL_STACK_CARD_GAP,
    PANEL_STACK_CHEVRON_SIZE, PANEL_STACK_CORNER_RADIUS, PANEL_STACK_DEFAULT_FLEX_MIN_HEIGHT,
    PANEL_STACK_DEFAULT_FLEX_WEIGHT, PANEL_STACK_DRAG_HANDLE_SIZE, PANEL_STACK_HEADER_BALANCED,
    PANEL_STACK_HEADER_COMPACT, PANEL_STACK_HEADER_SPACIOUS, PANEL_STACK_ICON_SIZE,
    PANEL_STACK_MENU_COLLAPSE_ALL, PANEL_STACK_MENU_EXCLUSIVE, PANEL_STACK_MENU_EXPAND_ALL,
    PANEL_STACK_MENU_RESET_ORDER, PanelSizing, PanelStackDensity, PanelStackHeaderAction,
    PanelStackHeaderState, PanelStackHeaderWidget, PanelStackItem, PanelStackLabels,
    PanelStackMenuAction, PanelStackMenuContext, PanelStackPointerOutcome, PanelStackState,
    PanelStackVariant, build_panel_stack_context_menu, build_panel_stack_context_menu_footer,
    emit_panel_stack_header, is_panel_stack_dragging, parse_panel_reorder_command,
};
pub use welcome::{
    DEFAULT_WELCOME_MAX_WIDTH_STANDALONE, DEFAULT_WELCOME_MAX_WIDTH_TAB,
    DEFAULT_WELCOME_TWO_COLUMN_BREAKPOINT, NoopWelcomeHooks, WELCOME_CLOSE_BUTTON_KEY,
    WELCOME_PRIMARY_ACTION_KEY, WELCOME_SCROLL_PERSIST_KEY, WELCOME_SECONDARY_ACTION_KEY,
    WELCOME_SHOW_ON_STARTUP_KEY, WelcomeActionDecoder, WelcomeBadgeTone, WelcomeCardInteraction,
    WelcomeCardItem, WelcomeEvent, WelcomeFooterConfig, WelcomeHero, WelcomeLayoutMode,
    WelcomePageModel, WelcomeQuickAction, WelcomeRenderHooks, WelcomeSection, WelcomeStrings,
    WelcomeViewConfig, WelcomeViewState, apply_welcome_event, decode_action_key, encode_action_key,
    render_welcome_view, resolve_welcome_columns,
};

pub use unbound_app::{
    A11yAction, A11yActions, AUTO_LOCALE_TAG, ActiveLeaseInfo, ByteBudgetLru, CategoryMotionPolicy,
    DeferredExternalDropValidation, DragHudCarrier, DurationToken, ENTER_INITIAL_SCALE,
    EXIT_TARGET_SCALE, EXTERNAL_DRAG_PROBE_BUDGET, EXTERNAL_DRAG_PROBE_MAX_ITEMS, Edges,
    ExitingLayoutItem, ExternalDragHudContext, ExternalDragHudOverride,
    ExternalDragProbeCoordinator, ExternalDragProbeHandle, ExternalDragProbeSnapshot,
    ExternalPathProbeEntry, F6Result, FlipAxis, FocusCause, FocusChanged, FocusId, FocusNode,
    FocusScope, FocusTrapLevel, FocusVisualPolicy, FocusVisualState, IconMotionOverride,
    IconMotionProfile, IconMotionTier, IconSpringProfile, IdleReclaimCallback, InterruptCallback,
    LaunchMode, LaunchOptions, LayoutDirection, LayoutEnterHint, LayoutItemSnapshot,
    LayoutItemTransform, LayoutTransitionAxis, LayoutTransitionConfig, LayoutTransitionKind,
    LayoutTransitionOptions, LayoutTransitionState, LayoutTransitionStepResult, Live,
    LoopCycleToken, MANAGED_EXTERNAL_DRAG_HUD_KEY, MAX_ANIMATED_ITEMS, MAX_STAGGER_SECS,
    ModalAction, MotionCategory, MotionPolicy, NudgeDirection, OFFSCREEN_SLIDE_DISTANCE_DP,
    OperationSilenceGuard, PathPickerDialogOptions, PathPickerDropEvaluation,
    PathPickerDropOutcome, PathPickerDropTargetInfo, PathPickerDropTargetSnapshot,
    PathPickerDropTargetsHandle, PathPickerOverlayLayer, ResourceKey, ResourceLease,
    ResourceOwnerPriority, ResourceOwnerSpec, ResourceRegistry, ResourceTelemetrySnapshot, Role,
    RotationDirection, RotationExemption, RovingPolicy, ScopeId, ScrollViewConfig,
    SemanticIconMotion, SemanticIntent, SemanticRegion, SemanticRegionSpace, StandardAlertDialog,
    StandardModal, StandardModalSpec, StandardModalWithFooter, TabNavigationMode, TextInputMode,
    TextOverflow, Toggled, WrappedTextDesc, app_args, build_external_drop_hint_from_payload,
    drag_hud_labels, evaluate_path_picker_drop, hit_test_path_picker_targets,
    is_headless_requested, launch_options, path_picker_labels, strip_framework_args,
};
pub use unbound_dag_layout;
pub use unbound_dag_layout::{
    DEFAULT_PALETTE_SLOTS, DagEdgeSegment, DagInputNode, DagLayoutEngine, DagLayoutResult,
    DagNodeGlyph, DagNodeId, DagOpenTail, DagRowLayout, EdgeStyle, LaneColorSlot, LaneIndex,
};
pub use unbound_headless::{Frame, FrameBuilder, Harness, NodeKind, Report};
pub use unbound_icons::{
    AnimatedIconPreset, AnimatedIconSource, BitmapIconSource, CustomIconRig, CustomIconRigLayer,
    DuotonePreset, FillRule, FluentGlyphSpec, FluentIcon, FluentIconCategory, FontIconFamily,
    FontIconLayer, FontIconSource, IconAtlas, IconAtlasFormat, IconAtlasSlot, IconAtlasStats,
    IconAtlasUpload, IconCacheKey, IconImageData, IconLayer, IconLayerColor, IconLayerSource,
    IconLayerTransform, IconObjectFit, IconRasterMode, IconRenderOptions, IconSource, IconVariant,
    ImageIconSource, LayeredIconSource, LineCap, LineJoin, MAX_KEYFRAMES, PathIconSource,
    PathPaint, RigKeyframe, RigLayerMotion, RigLayerSample, RigWaveform, StockIconId, SvgColorMode,
    SvgData, SvgIconSource, Symbol, SymbolIconSource, SystemIconKind, SystemIconSource,
};
pub use unbound_math::{Color, Rect, RectAnchor, Vec2, clamp_safe, clamp_safe_f64};
pub use unbound_platform::content_shield;
pub use unbound_platform::crash_guard;
pub use unbound_platform::window::{Modifiers, PlatformKey};
pub use unbound_platform::{
    ClipboardError, ClipboardProvider, ContentShieldSyncDecision, ContentShieldTrigger,
    DEFAULT_ICONIC_LIVE_PREVIEW_SIZE, DwmCloakState, FrameBottleneck, FrameHeadroomConfig,
    FrameHeadroomMonitor, FrameHeadroomSample, FrameHeadroomSnapshot, FramePacingConfig,
    FramePacingTelemetry, FramePressureLevel, FrameRateCap, IconicPlaceholderBitmap,
    IconicPlaceholderCache, IconicPlaceholderEmblem, IconicPlaceholderSpec,
    InteractiveFrameRateCap, MAX_ICONIC_BITMAP_DIMENSION, MAX_ICONIC_CACHE_ENTRIES,
    MemoryClipboard, MonitorBounds, ScreenRect, SystemClipboard, TopologyAnchorKind,
    TopologySolveRequest, TopologySolveResult, WIN32_DWM_CLOAKED_APP, WIN32_DWM_CLOAKED_INHERITED,
    WIN32_DWM_CLOAKED_SHELL, WIN32_WM_DWMSENDICONICLIVEPREVIEWBITMAP,
    WIN32_WM_DWMSENDICONICTHUMBNAIL, WindowContentShieldControl, WindowContentShieldPolicy,
    WindowCornerPreference, WindowIcon, WindowIconFrame, WindowId, clamp_iconic_bitmap_size,
    decode_dwm_iconic_thumbnail_max_size, enumerate_monitors, evaluate_content_shield_trigger,
    invalidate_window_iconic_bitmaps, is_dwm_cloak_occluding_target,
    is_rect_contained_in_work_areas, maximal_work_area_rects, normalize_locale_tag,
    query_window_dwm_cloak_state, render_iconic_placeholder_bgra, set_window_dwm_cloaked,
    set_window_iconic_representation, solve_window_topology, system_locale_tag,
    system_preferred_locales,
};
pub use unbound_text::{
    FieldMatch, PinyinConfig, PinyinMatch, PinyinMatcher, QueryCache, SearchCache, SearchConfig,
    SearchField, SearchMatcher, SearchOutcome, ShuangpinScheme, SpanColor, TextSpan, TextStyle,
    ansi, build_highlight_spans, char_ranges_to_byte_ranges, global_pinyin_config,
    global_pinyin_epoch, global_shuangpin_scheme, set_global_pinyin_config,
    set_global_shuangpin_scheme, starts_with_ignore_ascii_case, strip_prefix_ignore_ascii_case,
    strip_suffix_ignore_ascii_case, syntax, truncate_utf8_bytes,
};
pub use unbound_theme::{
    CornerContext, CornerOverride, CornerPreset, CornerRadiusScale, CornerRole, CornerSettings,
    OutlineMetrics, OutlineSettings, Palette, ResolvedCorner, ThemeKind, ThemeLut, ThemeSet,
    ThemeState, Token, WindowCornerTier,
};
pub use unbound_widgets::dag_table;
pub use unbound_widgets::dag_table::{
    DAG_LANE_COLUMN_AUTO_MAX_WIDTH, DAG_LANE_COLUMN_MIN_WIDTH, DAG_LANE_COLUMN_PADDING_X,
    DAG_LANE_PITCH_BALANCED, DAG_LANE_PITCH_COMPACT, DAG_NODE_RADIUS_STANDARD,
    DAG_ROW_CHROME_PRIMITIVE_COUNT, DAG_ROW_HEIGHT_BALANCED, DAG_ROW_HEIGHT_COMPACT,
    DAG_STROKE_WIDTH_HIGH_CONTRAST, DAG_STROKE_WIDTH_STANDARD, DagTableDensity, DagTableDesc,
    DagTableEvent, DagTableRow, DagTableState, MergedPassThroughRun, RowEmphasis,
    SelectionMode as DagSelectionMode, SelectionModifiers, dag_lane_resize_node, dag_row_node,
    emit_dag_table, merge_passthrough_runs, recommended_lane_column_width,
};
pub use unbound_widgets::inline_badge_strip;
pub use unbound_widgets::inline_badge_strip::{
    INLINE_BADGE_DEFAULT_GAP, INLINE_BADGE_DEFAULT_MAX_COLUMN_RATIO,
    INLINE_BADGE_DEFAULT_MAX_WIDTH, INLINE_BADGE_DOT_GAP, INLINE_BADGE_DOT_SIZE,
    INLINE_BADGE_HEIGHT, INLINE_BADGE_HORIZONTAL_PADDING, INLINE_BADGE_OVERFLOW_HIT_MASK,
    InlineBadgeItem, InlineBadgeOverflow, InlineBadgePlaced, InlineBadgeStripDesc,
    InlineBadgeStripLayout, emit_inline_badge_strip, inline_badge_overflow_node,
    measure_inline_badge_strip,
};
pub use unbound_widgets::multi_split;
pub use unbound_widgets::path_picker::{
    PATH_PICKER_BROWSE_BUTTON_WIDTH, PATH_PICKER_COMPACT_BREAKPOINT,
    PATH_PICKER_DROP_SUMMARY_MIN_WIDTH, PATH_PICKER_DROP_TWO_LINE_MIN_HEIGHT,
    PATH_PICKER_EXPANDED_BREAKPOINT, PATH_PICKER_GAP, PathPickerDesc, PathPickerDropRejection,
    PathPickerDropVisualState, PathPickerDropZoneDesc, PathPickerLabels, PathPickerMode,
    PathPickerStandbyOutlineDesc, PathValidationError, PathValidationOptions, PathValidationStatus,
    append_subdir_if_missing, emit_path_picker_drop_zone, emit_path_picker_standby_outline,
    evaluate_path_status, evaluate_path_status_with_options, format_extension_list,
    normalize_accept_extensions, normalize_path_input, path_matches_accept_extensions,
    resolve_path_picker_compact, validate_path, validate_path_with_options,
};
pub use unbound_widgets::split_pane;
pub use unbound_widgets::splitter_bar;
pub use unbound_widgets::title_bar::{
    TITLE_BAR_FUSED_HEIGHT, TITLE_BAR_HEIGHT, TitleBarBackdropMode, TitleBarChrome, TitleBarDesc,
    TitleBarHeight, WindowCaptionButton, WindowCaptionButtons, WindowCaptionKind,
    WindowCaptionLabels,
};
pub use unbound_widgets::title_bar_widget::TitleBarWidgetDesc;
pub use unbound_widgets::{
    AcrylicPreset, CONTROL_RADIUS, ContainerCornerScope, ControlState, IconDrawCommand,
    IconEmitContext, InputDropdownDensity, InputDropdownDesc, InputDropdownFooter,
    InputDropdownItem, InputDropdownLayout, InputDropdownShortcutItem, InputDropdownState,
    InputDropdownStyle, KbdChordDesc, KbdContent, KbdDesc, KbdSize, KbdVariant,
    MENU_FOOTER_CAPTION_FONT_SIZE, MENU_FOOTER_DIVIDER_HEIGHT, MENU_FOOTER_HEIGHT,
    MENU_FOOTER_KEYBOARD_BUTTON_SIZE, MenuFooter, NestedHoverPopoverState, OverflowPolicy,
    OverlayElevationTier, Placement, PointerPhase, ResolvedSurfaceChrome,
    SHORTCUT_HINT_POPOVER_BODY_FONT_SIZE, SHORTCUT_HINT_POPOVER_DESCRIPTION_LINE_HEIGHT,
    SHORTCUT_HINT_POPOVER_DIVIDER_GAP, SHORTCUT_HINT_POPOVER_DIVIDER_HEIGHT,
    SHORTCUT_HINT_POPOVER_MAX_WIDTH, SHORTCUT_HINT_POPOVER_MIN_WIDTH,
    SHORTCUT_HINT_POPOVER_NESTED_SHADOW, SHORTCUT_HINT_POPOVER_PADDING,
    SHORTCUT_HINT_POPOVER_ROW_GAP, SHORTCUT_HINT_POPOVER_ROW_HEIGHT,
    SHORTCUT_HINT_POPOVER_TITLE_FONT_SIZE, SHORTCUT_HINT_POPOVER_TITLE_HEIGHT,
    SHORTCUT_HINT_POPOVER_TRIGGER_ICON_SIZE, SHORTCUT_HINT_POPOVER_TRIGGER_RADIUS,
    ShortcutHintDegradeLevel, ShortcutHintDesc, ShortcutHintItem, ShortcutHintLayout,
    ShortcutHintPopoverDesc, ShortcutHintPopoverLayout, ShortcutHintPopoverRowLayout,
    ShortcutHintPopoverState, SurfaceChrome, SurfaceContext, SurfaceOverride, SurfaceRecipe,
    SurfaceRole, SurfaceStyle, ToggleSplitButtonDesc, ToggleSplitButtonState, ToggleSplitKey,
    ToggleSplitPart, WidgetIcon, WidgetOutput, compute_input_dropdown_layout,
    compute_shortcut_hint_popover_layout, compute_shortcut_hint_popover_layout_with_shaper,
    emit_input_dropdown, emit_input_dropdown_with_shaper, emit_kbd, emit_kbd_chord,
    emit_kbd_with_shaper, emit_kbd_with_text_ctx, emit_menu_with_quick_actions_and_footer_text_ctx,
    emit_shortcut_hint, emit_shortcut_hint_popover_into_output_with_text_ctx,
    emit_shortcut_hint_popover_into_overlay_with_shaper, emit_shortcut_hint_popover_with_shaper,
    emit_shortcut_hint_popover_with_text_ctx, emit_shortcut_hint_with_shaper,
    emit_toggle_split_button, menu_footer_keyboard_node, menu_footer_shortcut_popover_key,
    normalize_key_label, render_toggle_split_button_with_part_states,
    shortcut_hint_popover_overlay_key, toggle_split_dropdown_node, toggle_split_main_node,
};
pub use unbound_widgets::{
    COPY_BUTTON_GUTTER_WIDTH, COPY_BUTTON_HIT_SIZE, COPY_BUTTON_ICON_SIZE, COPY_BUTTON_LABEL_GAP,
    COPY_BUTTON_TEXT_INSET, COPY_BUTTON_TEXT_INSET_WITH_CLOSE, COPY_BUTTON_VISUAL_SIZE,
    CopyButtonDesc, CopyButtonEmphasis, copy_gutter_rect, copy_hit_rect, copy_text_column_rect,
    copy_visual_rect,
};
pub use unbound_widgets::{
    MULTI_SPLIT_DIVIDER_SIZE, MULTI_SPLIT_GUTTER_SIZE, MultiSplitDesc, MultiSplitState,
    SPLIT_DEFAULT_MAX_RATIO, SPLIT_DEFAULT_MIN_PANE_EXTENT, SPLIT_DEFAULT_MIN_RATIO, SPLIT_DIVIDER,
    SPLIT_HANDLE, SPLIT_MIN_PANE, SPLIT_OPEN_PANE, SplitGripStyle, SplitKey, SplitLayout,
    SplitPane, SplitPaneDesc, SplitPaneState, SplitPaneTokens, SplitSide, SplitterBar,
    SplitterBarDesc, SplitterBarState, SplitterBarTokens, SplitterLineAlign, emit_multi_split,
    emit_split_pane, emit_split_pane_panes, emit_split_pane_with_gutter, emit_splitter_bar,
    multi_split_gutter_node, reduce_split_key, splitter_cursor,
};
pub use unbound_widgets::{
    OutlineWidthRole, OutsetOutlineSpec, build_focus_adorner_primitives,
    build_focus_adorner_primitives_from_theme, build_focus_adorner_primitives_with_metrics,
    concentric_outset_radii, concentric_outset_radius, outset_outline_from_theme,
    outset_outline_radii_from_theme, outset_outline_radii_with_metrics,
    outset_outline_with_metrics, resolve_concentric_outset_radii, resolve_concentric_outset_radius,
};
pub use unbound_widgets::{
    TRANSFER_STAGE_DEFAULT_HEIGHT, TRANSFER_STAGE_MIN_WIDTH, TransferEndpoint, TransferPace,
    TransferStageDesc, TransferStagePhase, TransferStageState, WIZARD_STEPS_HEIGHT, WizardStep,
    WizardStepInteraction, WizardStepSlot, WizardStepStatus, WizardStepsDesc,
    WizardStepsKeyOutcome, WizardStepsLayout, WizardStepsOverflow, WizardStepsState,
    emit_transfer_stage, emit_transfer_stage_with_shaper, emit_wizard_steps,
    emit_wizard_steps_with_shaper,
};
pub use unbound_widgets::{
    UPDATE_BANNER_DEFAULT_HEIGHT, UPDATE_STATUS_BADGE_DEFAULT_SIZE, UpdateBannerAction,
    UpdateBannerDesc, UpdateBannerLabels, UpdateBannerLayout, UpdateBannerPartStates,
    UpdateBannerState, UpdateStatusBadgeDesc, UpdateStatusBadgeState, emit_update_banner,
    emit_update_banner_with_shaper, emit_update_status_badge, update_banner_action_for_hit,
    update_banner_dismiss_node, update_banner_primary_node, update_banner_secondary_node,
};

pub use unbound_app::{
    CompareColorMap, CompareDiffBinding, CompareDiffOp, CompareDiffParams, CompareMode,
    CompareSecondarySource, ContextMenuScreenshotPolicy, CustomLayoutEmitContext,
    CustomViewportFrameEntry, ExternalTextureAddressMode, ExternalTextureFilter,
    ExternalTextureFormat, GpuCompareDiffParams, HdrAlphaMode, HdrChannelMode,
    HdrDiagnosticsConfig, HdrInspectorParams, HdrNormalMode, HdrToneMapOp, IMAGE_FLAG_COMPARE_DIFF,
    ManagedExternalTextureDesc, TextureAddressMode, ViewportId, evaluate_compare_texels,
    sync_scene_compare_diff_params,
};
pub use unbound_devtools::{
    ConsoleLevel, ConsoleSource, ConsoleSourceFilter, DevToolsConsoleEntry, DevToolsConsoleStats,
    DevToolsDockSide, DevToolsEventFilter, DevToolsLayoutSnapshot, DevToolsLocale, DevToolsPanel,
    DevToolsPerfStats, DevToolsPolicy, DevToolsStrings, DevToolsTab, DevToolsTargetWindow,
    ForcedPseudoStates, PseudoStateKind,
};
pub use unbound_gpu::{
    AtomicGpuPhaseTracker, CustomViewportPass, DevToolsWindowState, DeviceLostReport,
    GLOBAL_GPU_PHASE_TRACKER, GpuPhaseBreadcrumb, PresentMode, PresentSyncMode, RenderTargetMode,
    ViewportColorSpace, ViewportDepthMode, ViewportDeviceContext, ViewportFrameInfo, ViewportMsaa,
    ViewportPassContext, ViewportPrePassContext, ViewportReadback, ViewportRenderPassDesc,
};
pub use unbound_widgets::{
    CONTROL_LAYER, CUSTOM_VIEWPORT_DEFAULT_Z, CUSTOM_VIEWPORT_RADIUS, CustomViewportDesc,
    emit_custom_viewport,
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

pub use reset::{
    CURRENT_PENDING_RESET_PLAN_SCHEMA_VERSION, DefaultResetBridge, InMemoryResetBridge,
    PendingResetConfirmation, PendingResetPlan, PendingResetPlanError,
    RESET_TARGET_GPU_PIPELINE_CACHE, RESET_TARGET_GPU_REPLAY_CACHE, RESET_TARGET_POPUP_SIZES,
    RESET_TARGET_PROMPT_DECISIONS_DEDICATED, RESET_TARGET_PROMPT_DECISIONS_GENERIC,
    RESET_TARGET_REORDER_LAYOUT, RESET_TARGET_SCROLL_PERSISTENCE, RESET_TARGET_SETTINGS_ALL,
    RESET_TARGET_SNAPSHOT_CACHE, RESET_TARGET_WORKSPACE_CLOSED_HISTORY, ResetBridge,
    ResetEstimateCallback, ResetExecutionPhase, ResetExecutionReport, ResetPreset, ResetRiskTier,
    ResetRuntimeState, ResetTarget, ResetTargetHandler, ResetTargetOutcome, ResetTargetPlan,
    ResetTargetRegistry, ResetTargetStatus, builtin_framework_reset_targets,
    claim_pending_reset_plan, execute_settings_all_target, format_reset_bytes,
    format_reset_report_summary, handle_settings_reset_event, take_last_reset_report,
    write_last_reset_report, write_pending_reset_plan,
};
pub use settings::{
    CURRENT_SCHEMA_VERSION, DEFAULT_CONTINUOUS_DEBOUNCE_MS, DEFAULT_DISCRETE_DEBOUNCE_MS,
    DeadKeyGuard, DeadKeyReport, DebounceConfig, ExportOptions, ExportRedactionMode, ExportResult,
    FileSettingsPersistence, ImportReport, ImportSecretPolicy, ImportStrategy,
    InMemorySettingsPersistence, LoadOutcome, LoadStatus, Migration, MigrationError,
    MigrationPipeline, MigrationReport, Namespace, PendingSoftRestartChange, PersistenceError,
    PersistenceEvent, PersistenceLoadResult, PersistenceWriteReport, ResetLevel, ResetOutcome,
    ResetRegistry, SettingChange, SettingDefinition, SettingEffectLevel, SettingSchemaRegistry,
    SettingSurface, SettingValueType, SettingsController, SettingsFormat, SettingsPatch,
    SettingsPersistenceBackend, SettingsSnapshot, SettingsStore, SoftRestartHandler, StoreError,
    SubscriptionFilter, SubscriptionId, UnknownFieldEntry, UnknownFieldsReport, WriteUrgency,
    sibling_path_with_suffix, write_bytes_atomic,
};
pub use unbound_installer_bridge;
pub use unbound_settings_core;

#[cfg(feature = "updater")]
pub use unbound_updater_ui as unbound_updater;

pub use json_ui_state_store::JsonUiStateStore;
pub use unbound_app::avoidance_session::{
    AvoidanceSession, AvoidanceSessionConfig, AvoidanceSessionOutput, DEFAULT_SIDE_STICKINESS_DP,
    DEFAULT_UPGRADE_COOLDOWN_MS, DEFAULT_UPGRADE_MARGIN_DP, DragBarrierSnapshot,
};
pub use unbound_app::date_time::{
    PlatformDateOrder, PlatformDateTimeFormat, PlatformDateTimeParts, am_pm_labels,
    civil_date_time_from_unix_secs, current_local_date_time, date_time_parts_from_platform,
    date_time_parts_to_platform, format_rfc3339_local, format_rfc3339_local_with,
    format_system_time, format_system_time_with, format_unix_timestamp, format_unix_timestamp_with,
    global_date_time_format, global_date_time_format_fingerprint, local_date_time_from_unix_secs,
    month_long_name, month_short_name, parse_datetime_format_override, parse_iso8601_date,
    parse_posix_date_time_format, parse_posix_time_locale_env, parse_rfc3339,
    parse_win32_date_time_format, platform_system_date_time_format, probe_system_date_time_format,
    set_global_date_time_format, system_date_time_format_from_platform, weekday_long_name,
    weekday_short_name,
};
pub use unbound_app::floating_surface::{
    COMPACT_TOOLBAR_ACTIVE_INDICATOR_HEIGHT, COMPACT_TOOLBAR_BUTTON_RADIUS,
    COMPACT_TOOLBAR_BUTTON_SIZE, COMPACT_TOOLBAR_DIVIDER_HEIGHT, COMPACT_TOOLBAR_GAP,
    COMPACT_TOOLBAR_HEIGHT, CompactToolbarButtonDesc, DEFAULT_FLOATING_SURFACE_GAP,
    FloatingSurfaceDesc,
};
pub use unbound_app::flyout::{
    DEFAULT_FLYOUT_SAFE_MARGIN, FlyoutAvoidanceConfig, FlyoutBatchInput, FlyoutDesc, FlyoutExtent,
    FlyoutPadding, FlyoutPlacement, FlyoutScrollBody, FlyoutSizing, FlyoutSlot, FlyoutSlots,
    FlyoutTierAssignment, FrameExclusionZoneDecl, MAX_FLYOUT_BACKDROP_TIERS,
    assign_non_overlapping_flyout_tiers,
};
pub use unbound_app::idle_auto_hide::{
    DEFAULT_IDLE_AUTO_HIDE_DELAY_MS, DEFAULT_IDLE_FADE_IN_MS, DEFAULT_IDLE_FADE_OUT_MS,
    DEFAULT_IDLE_MOVE_DEADZONE_DP, IdleAutoHideConfig, IdleAutoHideController, IdleAutoHidePhase,
    IdleAutoHideSuppressors,
};
pub use unbound_app::prelude::{CommandId, KeyChord};
pub use unbound_app::{
    ActiveCaptureInput, ActivePreviewCaptureConfig, ActivePreviewCaptureScheduler,
    ActivePreviewCaptureTarget, CaptureScheduleDecision, CaptureSkipReason,
    DEFAULT_ACTIVE_HOVER_OR_PLAYBACK_MIN_INTERVAL_MS, DEFAULT_ACTIVE_STABLE_DELAY_MS,
    DEFAULT_DIRTY_CAPTURE_MIN_INTERVAL_MS, DEFAULT_SNAPSHOT_POOL_MAX_BYTES,
    MAX_SNAPSHOT_POOL_SLOTS, MemoryPressureBudgetCallback, PostFrameRoiCaptureTicket,
    PreviewCaptureGate, ResolvedPreviewTexture, ResolvedSnapshotHandle, SNAPSHOT_BYTES_PER_PIXEL,
    SnapshotCacheHit, SnapshotCacheKey, SnapshotCachePool, SnapshotCachePoolConfig,
    SnapshotCachePoolStats, SnapshotEntryStatus, SnapshotEnvironment, SnapshotInsertOutcome,
    StaticSdrPreviewSlot, WindowSnapshotPoolBinding, WindowSnapshotSyncReport, dpi_scale_to_bucket,
    resolve_tab_preview_media, viewport_to_bucket,
};
pub use unbound_app::{
    ActivePopupResizeDrag, AxisDesiredSize, DEFAULT_RESIZABLE_BREATHING_ROOM,
    DEFAULT_RESIZABLE_MIN_SIZE, DEFAULT_RESIZE_CORNER_SIZE_DP, DEFAULT_RESIZE_EDGE_THICKNESS_DP,
    LinearOrderNode, LinearOrderOverlay, PERSISTED_UI_STATE_SCHEMA_VERSION, PersistedPopupSize,
    PersistedReorderLayout, PersistedUiStateSnapshot, PopupMaxSizePolicy, PopupResizeCommit,
    PopupResizeReset, PopupResizeSession, PopupSizeStore, ReorderLayoutOverlay, ReorderLayoutStore,
    ReorderNode, ResizableSpec, ResizeBehaviorMode, ResizeEdges, ResizeHandle,
    ResolvedResizeBounds, SanitizeConfig, UiStateScope, UserGroupKind, clamp_popup_size_to_bounds,
    sanitize_persisted_reorder_layout,
};
pub use unbound_app::{
    CollapsiblePaneAnimator, CollapsiblePaneMode, CollapsiblePaneOptions,
    CollapsiblePaneRuntimeState, CollapsiblePaneSettledCallback, CollapsiblePaneStepOutcome,
    CollapsiblePaneTransition, CollapsibleSidePaneGeometry, CollapsibleSplitConfig,
    CollapsibleSplitGeometry, collapsible_side_pane_inner_key, collapsible_side_pane_slot_key,
    collapsible_split_first_key, collapsible_split_inner_key, collapsible_split_second_key,
    collapsible_split_spacer_key, compute_collapsible_side_pane_geometry,
    compute_collapsible_split_geometry, step_tree_view_animations_dirty,
};
pub use unbound_app::{
    DEFAULT_DEFERRED_MINIMIZE_TIMEOUT_MS, DEFAULT_SHIELD_REVEAL_TIMEOUT_MS, DeferredHideState,
    DeferredHideTarget, DeferredRevealState, DragCancelReason, DragWatchdog,
    MultiWindowCoordinator, PendingShieldLiveSync, ShieldRevealFallbackOutcome, SwapchainFlushMode,
    WindowCommand, WindowContentShieldState,
};
pub use unbound_app::{
    LoadingGateState, LoadingPlaceholder, LoadingTierPolicy, PageTransitionFrame,
    PageTransitionState, SkeletonDesc, TransitionMode,
};
pub use unbound_app::{command_palette_input_key, tour_widget_key};
pub use unbound_gpu::atlas::AtlasUpload;
pub use unbound_platform::WindowBackdropMaterial;
pub use unbound_settings_core::{BuiltinModuleId, DiagnosticsSection};
pub use unbound_text::{AtlasUpdate, GlyphQuad};
pub use unbound_widgets::PersistKey;
pub use unbound_widgets::navigation_view::NavigationViewReorderPersistence;
pub use unbound_widgets::overlay::BackdropRequest;
pub use unbound_widgets::overlay::{
    OverlayKind, OverlayMotionKind, OverlayPaddingPreset, ResolvedOverlayMotion,
};
pub use unbound_widgets::tab_hover_preview::{
    HoverPreviewPhase, HoverPreviewSession, HoverPreviewSessionConfig, HoverPreviewStepInput,
    HoverPreviewTarget, HoverPreviewTransition, TAB_HOVER_PREVIEW_BRIDGE_GRACE_MS,
    TAB_HOVER_PREVIEW_DELAY_MS, TAB_HOVER_PREVIEW_WARMUP_MS, TAB_PREVIEW_CARD_PADDING,
    TAB_PREVIEW_CARD_RADIUS, TAB_PREVIEW_CARD_SHADOW, TAB_PREVIEW_CARD_WIDTH,
    TabHoverPreviewCardDesc, TabHoverPreviewCardLayout, TabPreviewHostMode, TabPreviewMedia,
    TabPreviewTier, emit_tab_hover_preview_card,
};
pub use unbound_widgets::{
    AnimatedIconDesc, ProgressDesc, ReorderMenuLabels, SpinnerDesc, TREE_INDENT_COMPRESS_CAP_DEPTH,
    TREE_INDENT_COMPRESS_LINEAR_MAX_DEPTH, TextCtx, TreeIndentPolicy, tree_row_depth_badge_rect,
};
pub use unbound_widgets::{DragFeedbackHudSpec, DragHudLabels};
pub use unbound_workspace::{
    ActiveDragKind, DEFAULT_DOUBLE_CLICK_GUARD_MS, DEFAULT_DRAG_START_THRESHOLD_DP,
    DEFAULT_GUARD_CHAIN_WINDOW_MS, DEFAULT_GUARD_DESTRUCTIVE_CHAIN_HOLD_MS,
    DEFAULT_GUARD_DESTRUCTIVE_HOLD_MS, DEFAULT_GUARD_DOUBLE_CLICK_EARLY_UNLOCK_DP,
    DEFAULT_GUARD_DRAG_START_DP, DEFAULT_GUARD_EXTERNAL_MUTATING_DWELL_MS,
    DEFAULT_GUARD_EXTERNAL_REVERSIBLE_DWELL_MS, DEFAULT_GUARD_INTENT_DISTANCE_DP,
    DEFAULT_GUARD_INTENT_MS, DEFAULT_GUARD_MUTATING_CHAIN_DWELL_MS,
    DEFAULT_GUARD_MUTATING_DWELL_MS, DEFAULT_GUARD_ORIGIN_CANCEL_RADIUS_DP,
    DEFAULT_GUARD_REORDER_DRAG_START_DP, DEFAULT_GUARD_REORDER_INTENT_MS,
    DEFAULT_GUARD_REVERSIBLE_CHAIN_DWELL_MS, DEFAULT_GUARD_REVERSIBLE_DWELL_MS,
    DEFAULT_HOLD_GATE_CHAIN_MS, DEFAULT_HOLD_GATE_CHAIN_WINDOW_MS, DEFAULT_HOLD_GATE_INITIAL_MS,
    DragConflict, DragEntryKind, DragGatePhase, DragGuardCancelReason, DragGuardConfig,
    DragGuardPhase, DragGuardPreset, DragGuardProfile, DragGuardSession, DragGuardVisualState,
    DragImageData, DragModifiers, DragMoveOutcome, DragPathEntry, DragPayload, DragPayloadSummary,
    DragReleaseOutcome, DragSessionArbitrator, DragSourceGate, DragStartSurface, DragTypeId,
    DropAcceptance, DropCommitGrant, DropCommitVerdict, DropContext, DropEffect, DropResponse,
    DropSafetyClass, DropTarget, DropTargetId, GlobalDragState, HoldGate,
    MIN_GUARD_DESTRUCTIVE_CHAIN_HOLD_MS, MIN_GUARD_DESTRUCTIVE_HOLD_MS,
    MIN_GUARD_DOUBLE_CLICK_EARLY_UNLOCK_DP, MIN_GUARD_DRAG_START_DP, MIN_GUARD_INTENT_DISTANCE_DP,
    MIN_GUARD_INTENT_MS, MIN_GUARD_ORIGIN_CANCEL_RADIUS_DP, MIN_GUARD_TARGET_DWELL_MS,
    StandardPayload, VirtualFileDesc, negotiate_drop_target, resolve_effective_safety,
    resolve_file_drop_effect,
};

#[cfg(test)]
mod reexport_tests {
    use super::{
        ExternalTextureAddressMode, ExternalTextureFilter, ExternalTextureFormat, HdrAlphaMode,
        HdrChannelMode, HdrDiagnosticsConfig, HdrInspectorParams, HdrNormalMode, HdrToneMapOp,
        ManagedExternalTextureDesc, RectAnchor, TextureAddressMode,
    };

    #[test]
    fn facade_reexports_overlay_host_descriptors_and_key_helpers() {
        use super::{command_palette_input_key, tour_widget_key};
        assert_ne!(command_palette_input_key(10), 10);
        assert_ne!(tour_widget_key(10), 10);
    }

    #[test]
    fn facade_and_widgets_reexport_rect_anchor() {
        assert_eq!(RectAnchor::default(), unbound_widgets::RectAnchor::Center);
    }

    #[test]
    fn facade_reexports_resizable_popup_and_ui_state_scope_types() {
        use super::{
            PersistKey, PersistedPopupSize, PersistedUiStateSnapshot, PopupResizeSession,
            PopupSizeStore, ResizableSpec, ResizeBehaviorMode, ResizeEdges, ResizeHandle,
            UiStateScope, Vec2, clamp_popup_size_to_bounds,
        };
        let key = PersistKey::new("demo.popup");
        let spec = ResizableSpec::new(UiStateScope::Persistent(key))
            .with_edges(ResizeEdges::AutoFromPlacement);
        assert!(spec.double_click_reset);
        let _store = PopupSizeStore::new();
        let _session = PopupResizeSession::new();
        let _mode = ResizeBehaviorMode::SymmetricCenter;
        let _handle = ResizeHandle::BottomRight;
        let _entry = PersistedPopupSize::new(320.0, 240.0);
        let _snapshot = PersistedUiStateSnapshot::default();
        let clamped = clamp_popup_size_to_bounds(
            Vec2::new(400.0, 300.0),
            Vec2::new(200.0, 150.0),
            Vec2::new(600.0, 500.0),
            Vec2::new(800.0, 600.0),
            16.0,
        );
        assert_eq!(clamped, Some(Vec2::new(400.0, 300.0)));
    }

    #[test]
    fn facade_reexports_compare_diff_types_and_canvas_passthrough() {
        use super::{
            CompareColorMap, CompareDiffBinding, CompareDiffOp, CompareDiffParams, CompareMode,
            CompareSecondarySource, GpuCompareDiffParams, IMAGE_FLAG_COMPARE_DIFF, TextSystem,
            UiCanvas, evaluate_compare_texels,
        };
        let params = CompareDiffParams {
            mode: CompareMode::Diff,
            diff_op: CompareDiffOp::Abs,
            color_map: CompareColorMap::Turbo,
            ..CompareDiffParams::default()
        };
        let gpu_params: GpuCompareDiffParams = params.to_gpu_params(12);
        assert_eq!(gpu_params.second_texture_slot, 12);
        let _eval = evaluate_compare_texels(
            [1.0, 0.0, 0.0, 1.0],
            Some([0.0, 0.0, 0.0, 1.0]),
            [0.5, 0.5],
            [10.0, 10.0],
            &params,
        );
        let _binding = CompareDiffBinding::new(
            CompareSecondarySource::ExternalTexture(unbound_app::ExternalTextureHandle(1)),
            params,
        );
        let mut text = TextSystem::new();
        let mut icon_atlas = unbound_icons::IconAtlas::new();
        let mut canvas = UiCanvas::new(&mut text, &mut icon_atlas, 1.0);
        canvas.image_with_compare_diff(
            unbound_math::Rect::new(0.0, 0.0, 128.0, 128.0),
            7,
            12,
            &params,
            4.0,
            1.0,
        );
        let (out, _, _, cmp) = canvas.into_widget_output();
        assert_eq!(cmp.len(), 1);
        assert_eq!(cmp[0], gpu_params);
        assert_eq!(out.payloads.len(), 1);
        assert_eq!(
            out.payloads[0].flags & IMAGE_FLAG_COMPARE_DIFF,
            IMAGE_FLAG_COMPARE_DIFF
        );
        assert_eq!(out.payloads[0].image_compare_diff_idx(), Some(0));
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

    #[test]
    fn facade_reexports_standard_dialogs_wrapped_text_and_safe_insets_types() {
        let dialog = super::StandardAlertDialog::new(0xD101, "Confirm", "Proceed?");
        assert_eq!(dialog.title, "Confirm");
        let modal = super::StandardModal::new(0xD102, unbound_app::ModalSizePreset::Md);
        assert_eq!(modal.key, 0xD102);
        let wrapped = super::WrappedTextDesc::new(
            "Long text",
            unbound_text::TextStyle::sized(14.0),
            super::Token::TEXT_PRIMARY,
            240.0,
        );
        assert_eq!(wrapped.text, "Long text");
        assert_eq!(super::Edges::ZERO.top, 0.0);
        assert_eq!(
            super::LayoutDirection::default(),
            super::LayoutDirection::Ltr
        );
    }

    #[test]
    fn facade_reexports_welcome_subsystem_types_and_view_entrypoints() {
        let model = super::WelcomePageModel::new(super::WelcomeHero::new("App", "Welcome"))
            .with_section(super::WelcomeSection::new("s1", "Start").with_card(
                super::WelcomeCardItem::toggle("c1", "Option", "Desc", false),
            ));
        let state = super::WelcomeViewState::from_model(&model);
        assert_eq!(state.layout_mode, super::WelcomeLayoutMode::WorkspaceTab);
        assert_eq!(
            super::resolve_welcome_columns(1200.0, super::DEFAULT_WELCOME_TWO_COLUMN_BREAKPOINT),
            2
        );
        let strings = super::WelcomeStrings::for_locale(super::Locale::EnUs);
        assert!(!strings.primary_action_label.is_empty());
        let _cfg = super::WelcomeViewConfig::new(super::Locale::EnUs);
        let _hooks = super::NoopWelcomeHooks;
    }

    #[test]
    fn facade_reexports_unified_declarative_settings_center_api() {
        let label = super::LocalizedText::bilingual("Appearance", "Appearance ZH")
            .with(super::Locale::JaJp, "Appearance JA");
        assert_eq!(label.resolve(super::Locale::JaJp), "Appearance JA");
        assert_eq!(
            super::SettingsSidebarSurface::default(),
            super::SettingsSidebarSurface::Transparent
        );
        assert_eq!(
            super::SettingsSearchResultMode::default(),
            super::SettingsSearchResultMode::DropdownOnly
        );
        assert_eq!(
            super::SettingsModulePlacement::default(),
            super::SettingsModulePlacement::Primary
        );
        let badge = super::SettingsBadge::Count(3);
        assert_eq!(badge, super::SettingsBadge::Count(3));
        let _cfg = super::SettingsViewConfig::new(super::Locale::EnUs);
        let _entry = super::render_settings_view;
    }

    #[test]
    fn facade_reexports_collapsible_pane_animator_and_split_helpers() {
        let mut animator = super::CollapsiblePaneAnimator::settled(0.0);
        animator.trigger(super::CollapsiblePaneTransition::Appear);
        assert!(animator.is_animating());
        assert!(animator.should_mount_content());
        let desc =
            unbound_widgets::SplitPaneDesc::horizontal(super::Rect::new(0.0, 0.0, 1000.0, 600.0));
        let geom = super::compute_collapsible_split_geometry(
            &desc,
            0.3,
            &animator,
            super::CollapsibleSplitConfig::default(),
        );
        assert!(geom.mount_first);
        assert!(geom.transitioning);
    }

    #[test]
    fn facade_reexports_reorder_persistence_and_json_ui_state_store() {
        let store = super::JsonUiStateStore::new("demo_ui_state.json");
        assert_eq!(store.path(), std::path::Path::new("demo_ui_state.json"));
        let mut layout_store = super::ReorderLayoutStore::new();
        let scope = super::UiStateScope::persistent("nav/main/layout");
        let overlay = super::ReorderLayoutOverlay::from_item_ids(["item:home", "item:settings"]);
        assert!(layout_store.set(
            1,
            &scope,
            super::PersistedReorderLayout::Hierarchical(overlay),
        ));
        assert!(layout_store.is_persistent_dirty());
        assert_eq!(layout_store.persistent_revision(), 1);
    }

    #[test]
    fn facade_reexports_system_locale_detection_and_auto_locale_tag() {
        assert_eq!(super::AUTO_LOCALE_TAG, "auto");
        assert_eq!(
            super::normalize_locale_tag("zh_CN.UTF-8"),
            Some("zh-CN".to_owned())
        );
        assert_eq!(
            super::Locale::from_preferred_tags(["fr-FR", "ja-JP"]),
            super::Locale::FrFr
        );
        assert_eq!(
            super::Locale::from_preferred_tags(["sv-SE", "ja-JP"]),
            super::Locale::JaJp
        );
        let _preferred: Vec<String> = super::system_preferred_locales();
        let _primary: Option<String> = super::system_locale_tag();
    }

    #[test]
    fn facade_reexports_date_time_format_models_and_formatters() {
        let settings = super::DateTimeFormatSettings {
            region_policy: super::DateTimeRegionPolicy::FollowAppLanguage,
            date_format: super::DateFormatPreference::Iso8601,
            clock_format: super::TimeClockPreference::Hour24,
            seconds_display: super::TimeSecondsPreference::Show,
        };
        let resolved = super::ResolvedDateTimeFormat::resolve(
            settings,
            super::Locale::EnUs,
            super::SystemDateTimeFormat::from_locale(super::Locale::EnUs),
        );
        let date = super::CalendarDate::new(2026, 12, 16).expect("valid date");
        let time = super::WallTime::new(14, 30, 5).expect("valid time");
        assert_eq!(resolved.formatter().format_date(date), "2026-12-16");
        assert_eq!(
            resolved
                .formatter()
                .format_time(time, super::SecondsOverride::FollowPreference),
            "14:30:05"
        );
        assert_eq!(
            super::format_rfc3339_local_with(
                &resolved,
                "2026-12-16T14:30:05",
                super::SecondsOverride::ForceHide,
            ),
            Some("2026-12-16 14:30".to_owned())
        );
        let _sys = super::probe_system_date_time_format();
        let _global_fp = super::global_date_time_format_fingerprint();
    }

    #[test]
    fn facade_reexports_overlay_elevation_modal_action_and_compact_toolbar() {
        assert_eq!(super::OverlayElevationTier::Tooltip.shadow_radius(), 8.0);
        assert_eq!(super::OverlayElevationTier::Menu.shadow_radius(), 18.0);
        assert_eq!(super::OverlayElevationTier::Island.shadow_radius(), 20.0);
        assert_eq!(super::OverlayElevationTier::Flyout.shadow_radius(), 24.0);
        assert_eq!(super::OverlayElevationTier::Modal.shadow_radius(), 40.0);

        let action = super::ModalAction::primary(0xA001, "Apply");
        assert_eq!(action.key, 0xA001);
        let modal = super::StandardModal::new(0xA002, unbound_app::ModalSizePreset::Sm);
        let _spec: super::StandardModalSpec<'_> = modal.clone().into();
        let with_footer: super::StandardModalWithFooter<'_> = modal.footer(|_| {});
        let _spec2: super::StandardModalSpec<'_> = with_footer.into();

        let toolbar = super::FloatingSurfaceDesc::compact_toolbar(super::Vec2::new(16.0, 16.0));
        assert_eq!(toolbar.radius(), 8.0);
        assert_eq!(toolbar.elevation(), super::OverlayElevationTier::Island);
        assert_eq!(toolbar.elevation_shadow(), 20.0);
        assert_eq!(toolbar.padding, super::OverlayPaddingPreset::Compact);
        assert_eq!(super::COMPACT_TOOLBAR_HEIGHT, 36.0);
        assert_eq!(super::COMPACT_TOOLBAR_BUTTON_SIZE, 28.0);
        assert_eq!(super::COMPACT_TOOLBAR_DIVIDER_HEIGHT, 16.0);
        let btn =
            super::CompactToolbarButtonDesc::new(super::FluentIcon::Edit, "Edit").active(true);
        assert!(btn.active);
        assert_eq!(btn.size, 28.0);
        assert_eq!(btn.radius, 4.0);
    }

    #[test]
    fn facade_reexports_drag_guard_arbitration_and_hud_types() {
        let mut arb = super::DragSessionArbitrator::new();
        assert_eq!(arb.active(), super::ActiveDragKind::None);
        let mut guard = super::DragGuardSession::with_preset(super::DragGuardPreset::Standard);
        assert_eq!(guard.phase(), super::DragGuardPhase::Idle);
        let _cfg = super::DragGuardConfig::from_preset(super::DragGuardPreset::Strict);
        let _visual = super::DragGuardVisualState::Armed;
        let _payload = super::DragPayload::from_text("demo");
        let _std_payload = super::StandardPayload::Text("demo".to_owned());
        let _ty = super::DragTypeId::Files;
        let _cancel = super::DragCancelReason::EscapeKey;
        let _labels = super::DragHudLabels::default();
        let _ = guard.begin_pointer_down(
            super::DragGuardProfile::InteractiveMenu,
            [0.0, 0.0],
            100,
            1,
            None,
            None,
        );
        let _ = guard.on_pointer_move([10.0, 0.0], 110);
        let resp = super::DropResponse::Accept {
            effect: super::DropEffect::Move,
            target_label: "Folder".to_owned(),
            highlight_rect: None,
            safety: super::DropSafetyClass::InteractiveMenu,
        };
        let verdict =
            guard.evaluate_release([10.0, 0.0], Some(super::DropTargetId::new(1)), &resp, 110);
        let grant: super::DropCommitGrant = verdict.into_grant().expect("must issue grant");
        assert_eq!(grant.target_id(), super::DropTargetId::new(1));
        assert_eq!(arb.force_cancel(), super::ActiveDragKind::None);
    }

    #[test]
    fn facade_reexports_content_shield_and_clipboard_sequence_number() {
        let policy = super::WindowContentShieldPolicy {
            cloak_on_minimize: true,
            cloak_on_session_lock: true,
            cloak_on_power_suspend: true,
            intercept_nc_minimize_button: true,
            enable_iconic_placeholder_on_trigger: true,
        };
        assert!(policy.is_any_enabled());

        let decision = super::evaluate_content_shield_trigger(
            policy,
            super::ContentShieldTrigger::SessionLocked,
        );
        assert!(decision.apply_cloak);
        assert!(decision.mark_needs_clean_present);
        assert!(decision.activate_iconic_placeholder);

        let cloak_state = super::DwmCloakState::from_raw_bits(super::WIN32_DWM_CLOAKED_APP);
        assert!(cloak_state.is_app_only_cloaked());
        assert!(!super::is_dwm_cloak_occluding_target(
            super::WIN32_DWM_CLOAKED_APP
        ));
        assert!(super::is_dwm_cloak_occluding_target(
            super::WIN32_DWM_CLOAKED_SHELL
        ));

        let spec = super::IconicPlaceholderSpec::new(
            [0x1E, 0x20, 0x24, 0xFF],
            [0xB8, 0xBC, 0xC4, 0xFF],
            super::IconicPlaceholderEmblem::ShieldOutline,
        );
        let bitmap = super::render_iconic_placeholder_bgra(spec, 64, 48);
        assert_eq!((bitmap.width, bitmap.height), (64, 48));

        let mut shield = super::WindowContentShieldState::default();
        shield.set_policy(policy);
        assert!(shield.policy().cloak_on_minimize);
        assert_eq!(super::DEFAULT_SHIELD_REVEAL_TIMEOUT_MS, 160);
        assert_eq!(super::DEFAULT_DEFERRED_MINIMIZE_TIMEOUT_MS, 80);

        let mut hide = super::DeferredHideState::default();
        assert_eq!(
            super::DeferredHideTarget::Minimize,
            super::DeferredHideTarget::Minimize
        );
        assert!(hide.request_minimize(true, std::time::Instant::now()));
        assert!(hide.is_pending());

        let _flush = super::SwapchainFlushMode::SingleCleanPresent;
        let _fallback = super::ShieldRevealFallbackOutcome::SubmitClearColorThenUncloak;
        let _reveal = super::DeferredRevealState::default();
        let _cmd = super::WindowCommand::MinimizeAfterCleanPresent;
        let _target_cmd = super::WindowCommand::HideTargetAfterImmediateCloak {
            target: super::WindowId(1),
        };
        fn _assert_coordinator_shield_api<A: unbound_app::Application>() {
            let _: fn(&mut super::MultiWindowCoordinator<A>, super::WindowId) -> bool =
                super::MultiWindowCoordinator::<A>::hide_target_window_after_immediate_cloak;
            let _: fn(
                &mut super::MultiWindowCoordinator<A>,
            ) -> Vec<(super::WindowId, super::PendingShieldLiveSync)> =
                super::MultiWindowCoordinator::<A>::take_pending_shield_syncs;
        }

        // 验证系统剪贴板序列号静态查询在门面层可直接访问。
        let _seq: u64 = super::SystemClipboard::sequence_number();
    }
}

#[cfg(test)]
mod a11y_facade_tests {
    use crate::{
        A11yAction, A11yActions, Live, Role, SemanticIntent, SemanticRegion, SemanticRegionSpace,
        Toggled,
    };

    #[test]
    fn facade_reexports_all_core_a11y_types() {
        let mut actions = A11yActions::single(A11yAction::Click);
        actions.insert(A11yAction::Focus);
        let intent = SemanticIntent::new(Role::Switch, "Dark Mode")
            .with_toggled(Toggled::True)
            .with_live(Live::Polite)
            .with_actions(actions);
        assert_eq!(intent.role, Some(Role::Switch));
        let region = SemanticRegion::new(42, Role::Region, "Preview", crate::Rect::ZERO)
            .with_space(SemanticRegionSpace::Viewport);
        assert_eq!(region.key, 42);
    }

    #[test]
    fn facade_reexports_floating_surface_padding_preset_and_motion_contract() {
        let mut idle = super::IdleAutoHideController::default();
        let desc = super::FloatingSurfaceDesc::row(super::Vec2::new(24.0, 24.0))
            .with_padding_preset(super::OverlayPaddingPreset::Compact)
            .with_motion(super::OverlayMotionKind::Fade)
            .with_idle_auto_hide(&idle);
        assert!(desc.is_visible());
        assert_eq!(desc.padding, super::OverlayPaddingPreset::Compact);
        assert_eq!(
            desc.resolved_motion(true).effective_kind,
            super::OverlayMotionKind::None
        );
        assert!(!super::OverlayKind::FloatingChrome.blocks_tooltips());
        let _ = idle.tick(10.0, super::MotionPolicy::reduced());
        let hidden_desc = super::FloatingSurfaceDesc::row(super::Vec2::new(24.0, 24.0))
            .with_idle_auto_hide(&idle);
        assert!(!hidden_desc.is_visible());
    }

    #[test]
    fn facade_reexports_restricted_declarative_icon_motion_api() {
        let override_default = super::IconMotionOverride::Default;
        let override_disabled = super::IconMotionOverride::Disabled;
        let override_preset =
            super::IconMotionOverride::Preset(super::SemanticIconMotion::ButtonLift);
        assert_ne!(override_default, override_disabled);
        assert_ne!(override_preset, override_default);
        let _tier = super::IconMotionTier::M2;
        let layer_tx = super::IconLayerTransform::IDENTITY;
        assert_eq!(layer_tx, super::IconLayerTransform::default());
        let rig = super::CustomIconRig::new(vec![super::CustomIconRigLayer::new(
            super::IconLayerSource::Fluent {
                icon: super::FluentIcon::Settings,
                variant: super::IconVariant::Regular,
            },
            super::IconLayerColor::Foreground,
            super::RigLayerMotion::STATIC
                .with_rotation_rad(0.2)
                .with_waveform(super::RigWaveform::PingPong),
        )]);
        let layered = rig.evaluate(0.5);
        assert_eq!(layered.layers.len(), 1);
        let timed_rig =
            super::CustomIconRig::builder().with_duration(super::DurationToken::Moderate);
        assert_eq!(
            timed_rig.preferred_duration(),
            Some(super::DurationToken::Moderate)
        );
        assert_eq!(super::LoopCycleToken::Standard.millis(), 1200);
        assert_ne!(
            super::IconSpringProfile::SpatialStandard,
            super::IconSpringProfile::EffectsFast
        );
    }

    #[test]
    fn facade_reexports_kbd_shortcut_hint_and_popover_types() {
        use super::{
            InputDropdownFooter, InputDropdownShortcutItem, KbdDesc, KbdSize, KbdVariant,
            OverflowPolicy, Rect, ShortcutHintDegradeLevel, ShortcutHintDesc, ShortcutHintItem,
            ShortcutHintPopoverDesc, ShortcutHintPopoverState,
            compute_shortcut_hint_popover_layout, emit_kbd, emit_shortcut_hint,
            emit_shortcut_hint_popover_with_shaper, emit_shortcut_hint_popover_with_text_ctx,
            shortcut_hint_popover_overlay_key,
        };
        let item: InputDropdownShortcutItem = ShortcutHintItem::new("Filter", "Ctrl+F");
        let footer = InputDropdownFooter::new()
            .with_shortcut_popover_description("Type to filter")
            .with_shortcuts(vec![item.clone()]);
        assert_eq!(
            footer.effective_shortcut_popover_description(),
            Some("Type to filter")
        );
        let desc = ShortcutHintPopoverDesc::new(
            Rect::new(200.0, 200.0, 28.0, 28.0),
            Rect::new(0.0, 0.0, 1280.0, 720.0),
        )
        .with_items(vec![item]);
        let layout = compute_shortcut_hint_popover_layout(&desc, None);
        assert!(!layout.popover_rect.is_empty());
        let mut state = ShortcutHintPopoverState::new();
        let _ = emit_shortcut_hint_popover_with_text_ctx(1, &desc, &mut state, None);
        let _ = emit_shortcut_hint_popover_with_shaper(1, &desc, &mut state, |_, _, _| Vec::new());
        assert_ne!(shortcut_hint_popover_overlay_key(1), 1);
        let menu_footer: super::MenuFooter = super::MenuFooter::new()
            .with_shortcut_popover_title("Shortcuts")
            .with_shortcuts(vec![ShortcutHintItem::new("Solo", "Alt+Left Click")]);
        assert!(menu_footer.is_active());
        let ps_labels = super::PanelStackLabels::default();
        let ps_ctx = super::PanelStackMenuContext {
            target_panel_id: "layers".to_owned(),
            is_expanded: true,
            exclusive_mode: false,
            allow_reorder: true,
            has_custom_order: false,
        };
        let ps_footer = super::build_panel_stack_context_menu_footer(&ps_ctx, &ps_labels);
        assert_eq!(ps_footer.shortcuts.len(), 4);
        assert_ne!(
            super::menu_footer_keyboard_node(42),
            super::menu_footer_shortcut_popover_key(42)
        );
        let _kbd_fn = emit_kbd;
        let _hint_fn = emit_shortcut_hint;
        let _ = (
            KbdDesc::new(Rect::ZERO, "Ctrl")
                .with_size(KbdSize::Xs)
                .with_variant(KbdVariant::Subtle),
            OverflowPolicy::Hide,
            ShortcutHintDegradeLevel::Full,
            ShortcutHintItem::new("Quick open", "Ctrl+K")
                .display_spec()
                .map(|spec| ShortcutHintDesc::from_spec(Rect::ZERO, spec)),
        );
    }

    #[test]
    fn facade_reexports_dag_layout_table_badge_strip_and_git_branch_icon() {
        use super::{
            ControlState, DAG_LANE_COLUMN_AUTO_MAX_WIDTH, DAG_ROW_HEIGHT_BALANCED,
            DAG_ROW_HEIGHT_COMPACT, DEFAULT_PALETTE_SLOTS, DagInputNode, DagLayoutEngine,
            DagNodeGlyph, DagNodeId, DagSelectionMode, DagTableDensity, DagTableDesc, DagTableRow,
            DagTableState, EdgeStyle, FluentIcon, INLINE_BADGE_DEFAULT_MAX_WIDTH, InlineBadgeItem,
            InlineBadgeStripDesc, LaneColorSlot, Rect, RowEmphasis, SelectionModifiers, Token,
            dag_lane_resize_node, dag_row_node, emit_dag_table, emit_inline_badge_strip,
            inline_badge_overflow_node, measure_inline_badge_strip, merge_passthrough_runs,
            recommended_lane_column_width, unbound_dag_layout,
        };
        use unbound_widgets::{ColumnSpec, ScrollPersistence};

        assert_eq!(
            DEFAULT_PALETTE_SLOTS,
            unbound_dag_layout::DEFAULT_PALETTE_SLOTS
        );
        assert_eq!(Token::dag_lane(0), Token::DAG_LANE_0);
        assert_eq!(Token::dag_lane(7), Token::DAG_LANE_7);
        assert_eq!(FluentIcon::GitBranch, unbound_icons::FluentIcon::GitBranch);

        let mut engine = DagLayoutEngine::new();
        let parents_10 = [DagNodeId(9)];
        engine.push_batch(&[
            DagInputNode::new(DagNodeId(10), &parents_10)
                .with_glyph(DagNodeGlyph::DoubleRing)
                .with_edge_style(EdgeStyle::Solid),
            DagInputNode::new(DagNodeId(9), &[]),
        ]);
        assert_eq!(engine.rows().len(), 2);

        let rect = Rect::new(0.0, 0.0, 640.0, 240.0);
        let desc = DagTableDesc::new(
            rect,
            vec![ColumnSpec::new("Summary", 360.0)],
            ScrollPersistence::Ephemeral,
        )
        .with_density(DagTableDensity::Balanced)
        .with_selection_mode(DagSelectionMode::Extended);
        assert!((desc.row_height() - DAG_ROW_HEIGHT_BALANCED).abs() < f32::EPSILON);
        assert!(
            (DagTableDensity::Compact.row_height() - DAG_ROW_HEIGHT_COMPACT).abs() < f32::EPSILON
        );
        assert!(
            recommended_lane_column_width(12, DagTableDensity::Balanced, 900.0)
                <= DAG_LANE_COLUMN_AUTO_MAX_WIDTH
        );

        let mut table_state = DagTableState::new();
        let ids = [DagNodeId(10), DagNodeId(9)];
        let events = table_state.click_row(
            &ids,
            0,
            SelectionModifiers::NONE,
            DagSelectionMode::Extended,
        );
        assert!(!events.is_empty());

        let rows: Vec<DagTableRow<'_>> = engine
            .rows()
            .iter()
            .enumerate()
            .map(|(index, layout)| DagTableRow {
                index,
                layout,
                emphasis: RowEmphasis::Normal,
                cell_glyphs: &[],
            })
            .collect();
        let _runs = merge_passthrough_runs(&rows);
        let out = emit_dag_table(
            0xD001,
            &desc,
            &table_state,
            rows.len(),
            engine.max_lanes(),
            &rows,
            &[],
            ControlState::default(),
        );
        assert!(!out.primitives.is_empty());
        assert_ne!(dag_lane_resize_node(0xD001), 0xD001);
        assert_ne!(dag_row_node(0xD001, 0), 0xD001);

        let strip_desc = InlineBadgeStripDesc::new(
            Rect::new(0.0, 0.0, 320.0, 32.0),
            vec![
                InlineBadgeItem::new("release-v2")
                    .with_priority(10)
                    .with_lane_dot(LaneColorSlot(0)),
                InlineBadgeItem::new("pipeline-long-stage-name-for-elision").with_priority(5),
            ],
        );
        assert!((strip_desc.max_badge_width - INLINE_BADGE_DEFAULT_MAX_WIDTH).abs() < f32::EPSILON);
        let strip_layout = measure_inline_badge_strip(&strip_desc, |s| s.len() as f32 * 6.5);
        let strip_out = emit_inline_badge_strip(0xD002, &strip_desc, &strip_layout, &[], &[]);
        assert!(!strip_out.primitives.is_empty());
        assert_ne!(inline_badge_overflow_node(0xD002), 0xD002);
    }
}
