//! lang-allow: 中文注释与文档
//! 常用图元、应用契约、描述符与运行时类型重导出。

pub use crate::BeforeRenderContext;
pub use crate::DragProxyContent;
pub use crate::appearance::{
    AppearanceCaps, AppearanceDiff, AppearanceIntent, BackdropChannel, WindowAppearance,
    apply_appearance_diff_to_platform, apply_appearance_diff_to_window, backdrop_channel_request,
    dwm_material_to_platform,
};
pub use crate::assets::StaticSdrPreviewSlot;
pub use crate::backdrop::{MICA_READY_EVENT_ID, MicaBackdrop, is_mica_ready_event};
pub use crate::collapsible_split_pane::{
    CollapsiblePaneMode, CollapsiblePaneOptions, CollapsiblePaneRuntimeState,
    CollapsiblePaneSettledCallback, CollapsiblePaneStepOutcome, CollapsibleSidePaneGeometry,
    CollapsibleSplitConfig, CollapsibleSplitGeometry, collapsible_side_pane_inner_key,
    collapsible_side_pane_slot_key, collapsible_split_first_key, collapsible_split_inner_key,
    collapsible_split_second_key, collapsible_split_spacer_key,
    compute_collapsible_side_pane_geometry, compute_collapsible_split_geometry,
    step_tree_view_animations_dirty,
};
pub use crate::control_plane::InspectDiagnostic;
pub use crate::date_time::{
    CalendarDate, DateComponentOrder, DateFormatPreference, DateTimeFormatSettings,
    DateTimeFormatter, DateTimeParts, DateTimeRegionPolicy, ParsedRfc3339, PlatformDateOrder,
    PlatformDateTimeFormat, PlatformDateTimeParts, ResolvedDateTimeFormat, SecondsOverride,
    SystemDateTimeFormat, TimeClockPreference, TimeSecondsPreference, WallTime, Weekday,
    am_pm_labels, civil_date_time_from_unix_secs, current_local_date_time,
    date_time_parts_from_platform, date_time_parts_to_platform, format_rfc3339_local,
    format_rfc3339_local_with, format_system_time, format_system_time_with, format_unix_timestamp,
    format_unix_timestamp_with, global_date_time_format, global_date_time_format_fingerprint,
    local_date_time_from_unix_secs, month_long_name, month_short_name,
    parse_datetime_format_override, parse_iso8601_date, parse_rfc3339,
    platform_system_date_time_format, probe_system_date_time_format, set_global_date_time_format,
    system_date_time_format_from_platform, weekday_long_name, weekday_short_name,
};
pub use crate::floating_host::{
    DEFAULT_DRAG_PROXY_CURSOR_OFFSET, DragProxyGhostState, compute_drag_proxy_rect,
};
pub use crate::form::{FormBindingStore, FormMutator, WidgetValue};
pub use crate::icon::AppIcon;
pub use crate::idle_auto_hide::{
    DEFAULT_IDLE_AUTO_HIDE_DELAY_MS, DEFAULT_IDLE_FADE_IN_MS, DEFAULT_IDLE_FADE_OUT_MS,
    DEFAULT_IDLE_MOVE_DEADZONE_DP, IdleAutoHideConfig, IdleAutoHideController, IdleAutoHidePhase,
    IdleAutoHideSuppressors,
};
pub use crate::input_arbiter::{
    InputArbiter, InputArbiterSnapshot, PointerArbiterSnapshot, PointerArbitrationDecision,
};
pub use unbound_input::RoutingPlan;
pub use crate::launch::{
    LaunchMode, LaunchOptions, app_args, is_headless_requested, launch_options,
    strip_framework_args,
};
pub use crate::layout_transition::LayoutTransitionConfig;
pub use crate::multi_window::{
    BeforeGpuRecoveryHook, BeforeRenderContextHook, BeforeRenderHook, MultiWindowConfig,
    MultiWindowCoordinator, MultiWindowFactory, WindowContext, WindowCreatedHook, WindowGeometry,
    run_multi_window, run_multi_window_with_config,
};
pub use crate::multi_window_workspace_host::MultiWindowWorkspaceHost;
pub use crate::panel_stack::{
    PANEL_STACK_EDGE_AUTOSCROLL_MARGIN_DP, PANEL_STACK_SIDEBAR_GAP, PanelBodySlotHeight,
    PanelLayoutInput, PanelStackBuilder, PanelStackConfig, PanelStackContextMenuCallback,
    PanelStackHostMenuActionCallback, PanelStackLayoutPlan, PanelStackRuntimeState,
    compute_panel_stack_ghost_bar_rect, compute_panel_stack_insertion_line_rect,
    compute_panel_stack_layout, panel_stack_body_inner_key, panel_stack_body_slot_key,
    panel_stack_context_menu_key, panel_stack_ghost_overlay_key, panel_stack_header_main_key,
    panel_stack_header_row_key, panel_stack_header_trailing_key, panel_stack_insertion_line_key,
    panel_stack_item_key, panel_stack_live_region_key, panel_stack_scroll_key,
};
pub use crate::persistence::{PersistedPanelStackState, sanitize_persisted_panel_stack_state};
pub use crate::prompt_decisions::{
    PROMPT_ACTION_ASK, PROMPT_ACTION_WINDOW_CLOSE_EXIT,
    PROMPT_ACTION_WINDOW_CLOSE_MINIMIZE_TO_TRAY, PROMPT_ID_WINDOW_CLOSE, PromptActionOption,
    PromptDecisionError, PromptDecisionRecord, PromptDecisionRegistry, PromptDecisionStore,
    PromptDescriptor, PromptDisplayPlacement, PromptSuppressionScope,
    window_close_prompt_descriptor,
};
pub use crate::router::{RouteEntry, RouterStack, TransitionDirection};
pub use crate::scale_osd::{
    MANAGED_SCALE_OSD_KEY, SCALE_OSD_FADE_IN_MS, SCALE_OSD_FADE_OUT_MS, ScaleOsdButton,
    ScaleOsdConfig, ScaleOsdFrame, is_managed_scale_osd_key,
};
pub use crate::scheduler::{AppWaker, TimerRequest, TimerToken};
pub use crate::settings::{
    ContentSection, ReorderableItemMeta, ReorderableSettingsCardGroup, SectionDensity,
    SectionStack, SettingsCard, SettingsCardDensity, SettingsCardGroup, SettingsCardIconPolicy,
    SettingsExpandableListItem, SettingsExpanderBody, SettingsHeroHeader, SettingsIconSlot,
    SettingsIconSlotWidget, SettingsListItemCard, SettingsListToolbar, SettingsPage,
    SettingsSection, SettingsUpdateHero, format_settings_metadata, overflow_menu_item_key,
    overflow_menu_popup_key, reduce_reorderable_list_event, select_option_key, select_popup_key,
};
pub use crate::snapshot_cache_pool::{
    ActiveCaptureInput, ActivePreviewCaptureConfig, ActivePreviewCaptureScheduler,
    ActivePreviewCaptureTarget, CaptureScheduleDecision, CaptureSkipReason,
    DEFAULT_ACTIVE_HOVER_OR_PLAYBACK_MIN_INTERVAL_MS, DEFAULT_ACTIVE_STABLE_DELAY_MS,
    DEFAULT_DIRTY_CAPTURE_MIN_INTERVAL_MS, MemoryPressureBudgetCallback, PostFrameRoiCaptureTicket,
    PreviewCaptureGate, ResolvedPreviewTexture, ResolvedSnapshotHandle, SnapshotCacheHit,
    SnapshotCacheKey, SnapshotCachePool, SnapshotCachePoolConfig, SnapshotCachePoolStats,
    SnapshotEntryStatus, SnapshotEnvironment, SnapshotInsertOutcome, WindowSnapshotPoolBinding,
    WindowSnapshotSyncReport, dpi_scale_to_bucket, resolve_tab_preview_media, viewport_to_bucket,
};
pub use crate::splash::{
    SplashBackground, SplashConfig, SplashController, SplashFrame, SplashPhase, SplashTickResult,
    StartupHandle, WakeHandle,
};
pub use crate::state_store::{LifecycleChanges, LifecycleEvent, WidgetStateStore};
pub use crate::testing::{
    HeadlessTestHarness, InteractionDriver, LayoutInvariantConfig, LayoutInvariantReport,
    LayoutViolation, OverlayAuditKind, OverlayAuditViolation, OverlayStackAudit,
    assert_headless_layout_invariants, assert_headless_layout_invariants_with_config,
    audit_overlay_stack, check_headless_layout_invariants,
    check_headless_layout_invariants_with_config, check_text_input_glyph_clips,
};
#[cfg(feature = "offscreen")]
pub use crate::testing::{OffscreenInitError, OffscreenTestHarness, RgbaImage};
pub use crate::tray::{
    DEFAULT_CUSTOM_MENU_TIMEOUT_MS, ManagedTrayHost, TrayCustomMenuHost,
    TrayCustomMenuPresentResult, TrayCustomMenuRequest, TrayMappedMenu, TrayMenuAnchor,
    TrayMenuClaimState, TrayMenuDispatchKind, TrayMenuPresentationOutcome,
    TrayMenuPresentationPolicy, TrayMenuRenderFrame, TrayMenuRequestId, build_tray_menu_tree,
    compute_tray_menu_popup_rect,
};
pub use crate::ui_state_scope::PanelStackStore;
pub use crate::window_geometry_debouncer::{DEFAULT_GEOMETRY_DEBOUNCE_MS, WindowGeometryDebouncer};
pub use crate::window_runner::{
    ViewportPassFactory, WindowedRunner, run_windowed, run_windowed_with_hwnd,
};
pub use crate::workspace_delegate::{
    DelegateCloneProvider, DelegateCloseHook, DragHudCustomizeContext,
    STANDARD_TAB_CONTENT_INSET_X, STANDARD_TAB_CONTENT_INSET_Y, TabAddMenuContext, TabContentInset,
    TabContextMenuContext, WorkspaceContentRenderContext, WorkspaceContentSnapshot,
    WorkspaceDelegate, WorkspaceMenuAction, WorkspaceTabMeta,
};
pub use crate::workspace_drag::{
    DEFAULT_WATCHDOG_INTERVAL_MS, DragCancelReason, DragWatchdog, FocusSwitchTarget,
    GhostWindowDirective, TearOutFrameSnapshot, TitleBarDragAction, WatchdogTickInput,
    WatchdogVerdict, WorkspaceDragCoordinator, WorkspaceDragModifiers, WorkspaceDragStartError,
    WorkspaceWindowDescriptor,
};
pub use crate::workspace_shell::{
    ShellTabDragSession, WORKSPACE_CONTENT_OVERLAY_NODE_KEY, WORKSPACE_SHELL_BASE_KEY,
    WorkspaceShellConfig, WorkspaceShellDragBridgeMode, WorkspaceShellDragCommand,
    WorkspaceShellEventOutcome, WorkspaceWindowShell,
};
pub use crate::{
    ActiveWindowContentOverlay, AppContext, AppEvent, AppEventSender, AppKey, AppRuntime,
    Application, CanvasCamera2D, ClipboardProvider, CloseAction, CompressedAssetState,
    CustomLayoutEmitContext, CustomViewportFrameEntry, DEFAULT_DEFERRED_HIDE_TIMEOUT_MS,
    DEFAULT_DEFERRED_MINIMIZE_TIMEOUT_MS, DEFAULT_FLOATING_SURFACE_GAP,
    DEFAULT_SHIELD_REVEAL_TIMEOUT_MS, DEFAULT_VIDEO_VRAM_BUDGET_BYTES, DeferredHideState,
    DeferredHideTarget, DeferredRevealAction, DeferredRevealState, DevToolsLocale, DevToolsStrings,
    DirtyFlags, EdgeAutoScrollLease, ErasedUiWidget, EventOutcome, ExternalTextureDesc,
    ExternalTextureHandle, ExternalTextureOp, ExternalTextureState, FloatingSurfaceDesc,
    FrameReport, I18nBundle, IconicPlaceholderEmblem, IconicPlaceholderSpec, KeyDiscriminator,
    KeyScope, LayerTierOverflowRecord, LayoutDirection, LayoutQuery, Locale,
    LogicalScrollRestoreTicket, LogicalScrollSource, LogicalViewportArea, ManagedExternalTextureOp,
    ModalPlacement, Modifiers, NodeDebugMeta, OcclusionCullingStats, OverlayManager,
    OverlayMotionKind, OverlayPaddingPreset, PendingWidget, Propagation, ROOT,
    ResolvedOverlayMotion, ScrollViewConfig, ShieldRevealFallbackOutcome, SwapchainFlushMode,
    TabHitTarget, TextOverflow, TextureBlurRequest, ThemeSnapshotKey, ThemeSyncOutcome,
    ThemeTransitionDriver, TitleBarSlots, VideoSurfaceDesc, VideoSurfaceHandle,
    VideoSurfaceMetrics, VideoSurfaceOp, VideoSurfaceState, VideoUploadTier, ViewBuilder,
    ViewContext, VirtualViewportConfig, WINDOW_CONTENT_OVERLAY_Z_BASE, WidgetSpec,
    WindowCloseDialogKeys, WindowClosePolicy, WindowCommand, WindowContentOverlayDesc,
    WindowContentOverlayMode, WindowContentOverlayState, WindowContentShieldPolicy,
    WindowContentShieldState, WindowResidencyState, command_palette_input_key, const_fnv1a_hash,
    cursor_icon_from_kind, decide_window_close, global_locale, handle_tour_click, mix_key,
    set_global_locale, should_exit_windowless, tour_widget_key, ui_key,
};
pub use unbound_anim::{
    CollapsiblePaneAnimator, CollapsiblePaneTransition, ENTER_INITIAL_SCALE, EXIT_TARGET_SCALE,
    ExitingLayoutItem, LayoutEnterHint, LayoutItemSnapshot, LayoutItemTransform,
    LayoutTransitionAxis, LayoutTransitionKind, LayoutTransitionOptions, LayoutTransitionState,
    LayoutTransitionStepResult, MAX_ANIMATED_ITEMS, MAX_STAGGER_SECS, OFFSCREEN_SLIDE_DISTANCE_DP,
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
    PanelStackVariant, build_panel_stack_context_menu, emit_panel_stack_header,
    is_panel_stack_dragging, parse_panel_reorder_command,
};
pub use unbound_widgets::tab_hover_preview::{
    HoverPreviewPhase, HoverPreviewSession, HoverPreviewSessionConfig, HoverPreviewStepInput,
    HoverPreviewTarget, HoverPreviewTransition, TAB_HOVER_PREVIEW_BRIDGE_GRACE_MS,
    TAB_HOVER_PREVIEW_DELAY_MS, TAB_HOVER_PREVIEW_WARMUP_MS, TAB_PREVIEW_CARD_PADDING,
    TAB_PREVIEW_CARD_RADIUS, TAB_PREVIEW_CARD_SHADOW, TAB_PREVIEW_CARD_WIDTH,
    TabHoverPreviewCardDesc, TabHoverPreviewCardLayout, TabPreviewHostMode, TabPreviewMedia,
    TabPreviewTier, emit_tab_hover_preview_card,
};

pub use accesskit::{Live, Role, Toggled};
pub use unbound_a11y::{
    A11yAction, A11yActions, SemanticIntent, SemanticRegion, SemanticRegionSpace,
};
pub use unbound_abi::{
    Align, Dim, Display, FillColor, FlexDirection, Justify, NodeFlags, OUTLINE_Z_ELEVATED,
    OUTLINE_Z_MAX, OUTLINE_Z_NORMAL, RawNodeDesc,
};
pub use unbound_canvas::{Handle, HandleDrag, SnapGuide};
pub use unbound_gpu::{
    CustomViewportPass, ExternalTextureAddressMode, ExternalTextureFilter, ExternalTextureFormat,
    HdrAlphaMode, HdrChannelMode, HdrDiagnosticsConfig, HdrInspectorParams, HdrNormalMode,
    HdrToneMapOp, ImageChannelMask, ManagedExternalTextureDesc, RenderTargetMode,
    TextureAddressMode, ViewportColorSpace, ViewportDepthMode, ViewportDeviceContext,
    ViewportFrameInfo, ViewportId, ViewportMsaa, ViewportPassContext, ViewportPrePassContext,
    ViewportReadback, ViewportRenderPassDesc,
};
pub use unbound_icons::{DuotonePreset, FluentIcon, IconRenderOptions, IconSource, IconVariant};
pub use unbound_input::{
    CommandId, CommandMeta, CommandRegistry, CommandSource, ConflictSeverity, CursorKind,
    CustomCursorId, DefaultBinding, DragDirection, EffectiveBinding, F6Result, FocusCause,
    FocusChanged, FocusId, FocusNode, FocusScope, FocusTrapLevel, FocusVisualPolicy,
    FocusVisualState, InputChord, InputKey, InputSequence, KeyChord, KeyName, KeymapOverrideEntry,
    KeymapOverrideKind, KeymapOverrides, ModifierKey, MouseButton, NavAction, NavOutcome, NavState,
    NavTopology, PointerButton, PointerEvent, PointerTargetContext, RovingKey, RovingPolicy,
    ScopeId, ShortcutBinding, ShortcutConflict, ShortcutContextFrame, ShortcutContextStack,
    ShortcutEngine, ShortcutInputEvent, ShortcutMatch, TabNavigationMode, TextInputMode,
    TreeNavContext, TreeNavOp, TriggerConfig, TriggerPhase, VirtualCollectionKind, WheelDirection,
    builtin_commands, derive_focus_id, derive_item_id, derive_scope_id, detect_conflicts,
    is_forbidden_global_left_click, pointer_target_contexts, should_isolate_for_text_input,
    step_nav, step_nav_with_custom,
};
pub use unbound_math::{Affine2, Color, Rect, RectAnchor, Vec2};
pub use unbound_platform::{
    DEFAULT_HEARTBEAT_TIMEOUT_MS, DisplayWorkArea, DropEffect, DropEffectMask, ExternalDragContext,
    ExternalDragFeedback, ExternalDropPolicy, FileDialogConfig, FileDragEffect, FrameHitMetrics,
    FullscreenStateMachine, GhostPurpose, InboundDragEvent, InboundDragPhase,
    InboundDropNegotiator, MainLoopGpuRecoveryGuard, MainLoopHeartbeat, MainLoopHeartbeatSnapshot,
    MainLoopPhase, MockTrayBackend, MockTrayNotification, MockTraySnapshot, MonitorBounds,
    MonitorWorkArea, NoopTrayBackend, OcclusionMonitor, OutboundDragRequest,
    OutboundFileDragOutcome, OutboundFileDragRequest, PlatformDragPayload, PlatformError,
    PlatformFileDropEvent, PopupWindowConfig, RenderThrottlePolicy, RenderThrottleState,
    RescueCallback, ScreenRect, SurfaceAlpha, SystemSessionEvent, TargetDropCapabilities,
    TaskbarProgressState, TrayActivationPolicy, TrayBackend, TrayConfig, TrayEvent, TrayHandle,
    TrayHeartbeatState, TrayIconSource, TrayId, TrayMenuDiff, TrayMenuIcon, TrayMenuId,
    TrayMenuModel, TrayMenuNode, TrayMenuTracker, TrayNotificationSeverity, TrayRgbaFrame,
    TrayStatus, TrayThemeMode, TrayWaker, VirtualFileDropHandle, WindowBackdropMaterial,
    WindowConfig, WindowId, WindowPlacement, WindowPosition, WindowRegion, WindowRegionPoint,
    WindowRegionRect, WindowRegionShape, default_tray_backend, effective_allowed_drop_effects,
    enumerate_monitor_work_areas, enumerate_monitors, monitor_for_logical_point,
    monitor_for_physical_point, negotiate_drop_effect, notification_urgency, open_file,
    open_file_async, open_files, open_files_async, pick_folder, pick_folder_async, pick_folders,
    pick_folders_async, probe_hwnd_occluded, read_system_accent_color, rects_cover,
    register_inbound_drop_negotiator, resolve_activation_event, rgba_to_argb32_be, save_file,
    save_file_async, select_active_menu, select_best_frame, set_mock_dialog_path,
    set_mock_dialog_paths, set_taskbar_progress, system_accent_color,
};
pub use unbound_text::{
    FieldMatch, PinyinConfig, PinyinMatch, PinyinMatcher, QueryCache, SearchCache, SearchConfig,
    SearchField, SearchMatcher, SearchOutcome, ShuangpinScheme, TextStyle, build_highlight_spans,
    char_ranges_to_byte_ranges, global_pinyin_config, global_pinyin_epoch, global_shuangpin_scheme,
    set_global_pinyin_config, set_global_shuangpin_scheme,
};
pub use unbound_theme::typography::geometry::READABLE_FORM_MAX_WIDTH;
pub use unbound_theme::{
    AccentBrand, AcrylicPreset, AcrylicRecipe, CANONICAL_SCALE_STEPS,
    DEFAULT_THEME_TRANSITION_DURATION_SECS, ProductPreset, SurfaceOverride, SurfaceRecipe,
    SurfaceRole, SurfaceStyle, TabSizingSettings, TabWidthModePreference, ThemeKind, ThemeState,
    ThemeTransition, ThemeTransitionConfig, Token, snap_ui_scale, step_ui_scale, typography,
};
pub use unbound_widgets::CONTROL_LAYER;
pub use unbound_widgets::custom_viewport::{
    CUSTOM_VIEWPORT_DEFAULT_Z, CUSTOM_VIEWPORT_RADIUS, CustomViewportDesc, emit_custom_viewport,
};
pub use unbound_widgets::ergonomics::{
    AlignX, AlignY, FocusContract, TextCtx, UiWidget, WidgetEventHandling, WidgetInputEvent,
    WidgetIntent, WidgetReduceCtx, WidgetReduceOutcome,
};
pub use unbound_widgets::marquee::{
    DEFAULT_EDGE_AUTOSCROLL_INNER_MAX_SPEED_DP_S, DEFAULT_EDGE_AUTOSCROLL_MARGIN_DP,
    DEFAULT_EDGE_AUTOSCROLL_MIN_SPEED_DP_S, DEFAULT_EDGE_AUTOSCROLL_OUTER_MAX_SPEED_DP_S,
    DEFAULT_MARQUEE_THRESHOLD_DP, EdgeAutoScrollConfig, EdgeScrollAxes,
    FLUENT_MARQUEE_BORDER_WIDTH_DP, FLUENT_MARQUEE_CORNER_RADIUS_DP, FLUENT_MARQUEE_FILL_ALPHA,
    MarqueeMode, MarqueePhase, MarqueeSession, compute_edge_autoscroll_2d,
    compute_edge_autoscroll_velocity_2d, emit_marquee_overlay, hit_items_strict,
    rects_strictly_intersect,
};
pub use unbound_widgets::overlay::{
    OverlayEntry, OverlayEscapeFilter, OverlayEscapeOutcome, OverlayGroupId, OverlayKind,
    OverlayLayerKind, OverlayStack,
};
pub use unbound_widgets::{
    ADDRESS_BAR_FONT_SIZE, ADDRESS_BAR_HEIGHT, AddressBarDesc, AddressBarDropdownLayout,
    AddressBarDropdownMode, AddressBarEvent, AddressBarHitKind, AddressBarState, AlertDesc,
    AnchoredZoomStep, AppBrandBadgeDesc, AutoCompleteDesc, AutoCompleteState, BadgeDesc,
    BadgeVariant, BannerDesc, BreadcrumbDropdownAnchor, BreadcrumbDropdownItem,
    BreadcrumbDropdownLayout, BuiltinWidgetLabels, ButtonDesc, ButtonSize, ButtonTokens,
    ButtonVariant, COLUMN_DEFAULT_MAX_WIDTH, COLUMN_DEFAULT_MIN_WIDTH, COLUMN_DIVIDER_WIDTH,
    COLUMN_FILTER_BUTTON_WIDTH, COLUMN_HEADER_BAR_HEIGHT, COLUMN_RESIZE_HANDLE_WIDTH,
    CanvasTileDraw, CanvasTileTexture, CardDesc, ChartDesc, ChartSeries, ChartState, CheckState,
    CheckboxDesc, CheckerboardDesc, ChromeCollapseConfig, ChromeCollapseInput, ChromeCollapsePhase,
    ChromeCollapseState, CodeBlockDesc, CodeBlockState, CodeEditorDesc, CodeEditorState,
    CodeLanguage, ColorFormat, ColorPart, ColorPickerDesc, ColorPickerState, ColorSwatchDesc,
    ColumnHeaderAlign, ColumnHeaderBarDesc, ColumnHeaderBarLayout, ColumnHeaderBarState,
    ColumnHeaderCellLayout, ColumnHeaderEvent, ColumnHeaderHitKind, ColumnHeaderSpec,
    ColumnResizeDrag, ColumnSpec, ComboItem, ComboboxDesc, ComboboxState, ControlState,
    CopyButtonDesc, CopyButtonState, CurveEditorDesc, DEFAULT_FOCUS_PULSE_DURATION_SECS,
    DRAG_HUD_THREE_LINE_HEIGHT, DataColumnSpec, DataGridDesc, DataGridState, DataTableDesc,
    DataTableEvent, DataTableKey, DataTableState, DescriptionItem, DescriptionsDesc,
    DescriptionsState, DividerDesc, DraggableModalState, Draw2dColor, Draw2dCommand,
    Draw2dListDesc, ElideMode, EmptyStateDesc, FOCUS_PULSE_BORDER_WIDTH, FOCUS_PULSE_CORNER_RADIUS,
    FOCUS_PULSE_DEFAULT_Z, FOCUS_PULSE_OUTSET_PX, FeatureCardDesc, FieldInheritanceState,
    FileDropDesc, FilterPopupState, FocusPulseConfig, FocusPulseDismissReason, FocusPulseState,
    FusedTitleBarLayout, GenericDataTableDesc, GenericDataTableState, GizmoDesc, GizmoOutput,
    GradientDirection, GradientSurfaceDesc, HeroBackdropDesc, HotkeyInputDesc, HotkeyInputState,
    IconButtonDesc, IconDrawCommand, IconEmitContext, KeybindingManagerState, LogicalScrollBarDesc,
    LogicalScrollbar, MAX_FOCUS_PULSE_DURATION_SECS, MIN_FOCUS_PULSE_DURATION_SECS, MultiSplitDesc,
    MultiSplitState, NestedFrameMetrics, NumberInputDesc, NumberInputState, Orientation,
    PATH_PICKER_BROWSE_BUTTON_WIDTH, PATH_PICKER_COMPACT_BREAKPOINT,
    PATH_PICKER_DROP_SUMMARY_MIN_WIDTH, PATH_PICKER_DROP_TWO_LINE_MIN_HEIGHT,
    PATH_PICKER_EXPANDED_BREAKPOINT, PATH_PICKER_GAP, PaginationDesc, PaginationState,
    PathPickerDesc, PathPickerDropRejection, PathPickerDropVisualState, PathPickerDropZoneDesc,
    PathPickerLabels, PathPickerMode, PathPickerStandbyOutlineDesc, PathSegment,
    PathValidationError, PathValidationOptions, PathValidationStatus, PipelineStageItem,
    PipelineViewDesc, PlacedPopup, Placement, PopconfirmDesc, PopupPlacement, ProceduralGridDesc,
    ProgressDesc, ProgressState, QueryBuilderDesc, QueryCombinator, QueryRule, ReadOnlyInputDesc,
    ReadOnlyInputState, ReadOnlyTextSelection, ReorderDirection, ReorderGhostBarWidget,
    ReorderHandleSlotWidget, ReorderInsertionLineWidget, ReorderMove, ReorderOutcome,
    ReorderableListController, ReorderableListState, ResolvedSurfaceChrome,
    SCALE_OSD_DEFAULT_TIMEOUT_MS, SCALE_OSD_HEIGHT, SCALE_OSD_HOVER_LEAVE_TIMEOUT_MS,
    SCALE_OSD_MARGIN, SCALE_OSD_WIDTH, SELECTABLE_TEXT_HIGHLIGHT_RADIUS, ScaleOsdDesc,
    ScaleOsdState, SchemaFieldKind, SchemaFieldSpec, SchemaFormDesc, SchemaFormEvent,
    SchemaFormRowLayout, SchemaFormState, SchemaInheritanceLabels, SchemaLabelColumnConfig,
    SchemaValue, ScrollBarDesc, ScrollBarOutput, ScrollBarStyle, ScrollBarVisibility,
    ScrollbarAxis, SegmentedDesc, SegmentedKey, SegmentedState, SegmentedTokens, SelectDesc,
    SelectState, SelectableTextDesc, SelectableTextLine, SelectableTextState, SeriesKind, Severity,
    ShellIconDesc, ShortcutBarDesc, ShortcutEntry, ShortcutManagerDesc, ShortcutManagerState,
    SliderDesc, SliderOrientation, SmoothWheel2D, SmoothWheelConfig, SmoothWheelHandler, SortDir,
    SortDirection, SplitButtonDesc, SplitButtonState, SplitPane, SplitPaneDesc, SplitPaneState,
    SurfaceChrome, SurfaceContext, SwitchDesc, TAB_ADD_DROPDOWN_WIDTH, TAB_ADD_SPLIT_DIVIDER_GAP,
    TAB_ADD_SPLIT_DIVIDER_W, TAB_CLOSE, TAB_SHELL_ITEM_HEIGHT, TAB_SHELL_LEFT_INSET,
    TAB_STRIP_ACTION_DIVIDER_GAP, TAB_STRIP_ACTION_RADIUS, TAB_STRIP_HEIGHT,
    TITLE_BAR_CAPTION_WIDTH, TITLE_BAR_CLOSE_ID, TITLE_BAR_DRAG_ID, TITLE_BAR_FUSED_HEIGHT,
    TITLE_BAR_HEIGHT, TITLE_BAR_MAXIMIZE_ID, TITLE_BAR_MIN_DRAG_WIDTH, TITLE_BAR_MINIMIZE_ID,
    TOAST_WIDTH, TOGGLE_SPLIT_COMPACT_DROPDOWN_WIDTH, TOGGLE_SPLIT_DROPDOWN_WIDTH,
    TOGGLE_SPLIT_HEIGHT, TOGGLE_SPLIT_ICON_GAP, TOGGLE_SPLIT_ICON_SIZE, TOGGLE_SPLIT_PADDING_X,
    TOGGLE_SPLIT_RADIUS, TREE_DIVIDER_HEIGHT, TREE_FONT_SIZE, TREE_ICON_GAP, TREE_ROW_COMPACT,
    TabItem, TabStripAction, TabViewEvent, TabViewStyle, TabWidthMode, TableDesc, TableRow,
    TableState, TabsDesc, TabsState, TargetAnchorRegistry, TaskActivityItem, TaskDedupPolicy,
    TaskHudDesc, TaskHudDirtyHint, TaskHudEvent, TaskHudMetrics, TaskHudPlacement, TaskHudState,
    TaskId, TaskProgress, TaskStatus, TaskTransferStats, TerminalViewDesc, TerminalViewState,
    TextEditState, TextInputDesc, ThemeSettingsState, TiledImageDesc, TilingBasis, TilingMode,
    TilingRange, TimelineTrackDesc, TimelineTrackState, TitleBarBackdropMode, TitleBarDesc,
    TitleBarHeight, TitleBarInlineSlotSpec, ToastAnchor, ToastEntry, ToastLayout, ToastStack,
    ToggleButtonDesc, ToggleButtonState, ToggleSplitButtonDesc, ToggleSplitButtonState,
    ToggleSplitKey, ToggleSplitPart, TooltipDesc, TooltipLayout, TooltipPadding, TooltipState,
    TourAction, TourDesc, TourState, TourStep, TransferDesc, TransferEndpoint, TransferPace,
    TransferStageDesc, TransferStagePhase, TransferStageState, TransferState, TreeRowIcon,
    TreeTableDesc, TreeTableState, TreeViewDensity, TreeViewDesc, TreeViewEvent, TreeViewState,
    UpsertOutcome, VirtualMasonryDesc, VirtualMasonryState, WORKSPACE_PINNED_DIVIDER_GAP,
    WORKSPACE_PINNED_TAB_WIDTH, WORKSPACE_Z_DOCKING_OVERLAY, WORKSPACE_Z_FUSED_TAB_STRIP,
    WORKSPACE_Z_MODAL_POPUP, WORKSPACE_Z_PANE, WORKSPACE_Z_TITLE_BAR_CONTROLS,
    WORKSPACE_Z_WINDOW_CONTENT_OVERLAY, WatermarkDesc, WidgetCatalogId, WidgetIcon, WidgetOutput,
    WindowCaptionButton, WindowCaptionButtonControlStates, WindowCaptionButtonEntry,
    WindowCaptionButtons, WindowCaptionButtonsLayout, WindowCaptionButtonsOutput,
    WindowCaptionFrameHitContract, WindowCaptionKind, WindowCaptionLabels,
    WorkspaceContentOverlayScrim, WorkspacePaneFrameWidget, WorkspaceTabStripHit,
    WorkspaceTabStripLayout, WorkspaceTabStripWidget, WorkspaceTabVisualItem, WorkspaceZLayer,
    address_bar_owns_node, append_subdir_if_missing, build_selection_highlights,
    classify_tour_click, column_header_sub_node, compute_anchored_zoom_pan,
    compute_anchored_zoom_scroll_offset, compute_column_header_layout,
    compute_fused_title_bar_layout, compute_fused_title_bar_layout_with_inline_slot,
    emit_brand_badge, emit_checkerboard, emit_column_header_bar, emit_column_header_bar_chrome,
    emit_column_header_bar_text_layer, emit_draw_list, emit_feature_card, emit_focus_pulse,
    emit_focus_pulse_for_target, emit_gizmo, emit_gradient_surface, emit_hero_backdrop,
    emit_icon_button, emit_logical_scrollbar, emit_path_picker_standby_outline,
    emit_procedural_grid, emit_scrollbar, emit_selectable_text, emit_tiled_image,
    emit_window_caption_buttons, evaluate_path_status, format_unnamed_nested_title, grip_rect_for,
    grip_rect_rotated, place_adaptive_popup, push_widget_icon_command,
    push_widget_icon_command_with_opacity, render_selectable_text, reorder_handle_key,
    reorder_item_scope_key, reorder_item_wrapper_key, reorder_live_region_key,
    schema_form_trailing_action_node, scrollbar_thumb_node, scrollbar_track_node,
    segmented_slot_node, stable_reorder_item_id, synthesize_scrollable_area_scrollbars,
    tab_add_dropdown_node, tab_add_node, tab_close_node, tab_item_node, tab_leading_action_node,
    tab_trailing_action_node, toast_action_node, toast_close_node, toast_copy_node,
    toast_details_node, toast_expand_node, toggle_split_dropdown_node, toggle_split_main_node,
    triangulate_polygon, validate_path, validate_path_with_options,
    vertical_tab_footer_action_node, vertical_tab_header_action_node, workspace_overflow_item_node,
    workspace_tab_add_dropdown_node, workspace_tab_add_node, workspace_tab_card_node,
    workspace_tab_close_node, workspace_tab_overflow_node,
};
pub use unbound_widgets::{
    CONTEXT_MENU_ITEM_HEIGHT, Command, CommandPaletteDesc, CommandPaletteState,
    CommandPaletteTokens, ContextClose, ContextKey, ContextMenuDismissReason, ContextMenuService,
    ContextMenuState, DockNode, DockPane, DockTab, DockTokens, DockTree, DockZone,
    FixedVirtualList, ImageDesc, ImageSource, MENU_ICON_SIZE, MENU_ITEM_RADIUS, MENU_PANEL_PADDING,
    MENU_QUICK_ACTION_ICON_SIZE, MENU_QUICK_ACTION_LABEL_SIZE, MENU_QUICK_ACTION_MIN_WIDTH,
    MENU_QUICK_BAR_HEIGHT, MENU_SEPARATOR_HEIGHT, MENU_SLIDER_ITEM_HEIGHT, MenuComposer,
    MenuContribution, MenuContributor, MenuDesc, MenuDirectionLock, MenuHorizontalDirection,
    MenuInteraction, MenuItem, MenuItemId, MenuItemRenderRow, MenuQuickAction,
    MenuQuickActionRender, MenuSection, MenuSliderSpec, MenuState, MenuVerticalDirection,
    MinimapDesc, MinimapItem, MinimapState, ObjectFit, PopoverDesc, PopoverOutput, SegmentOption,
    SessionToken, TreeViewRow, TreeViewTokens, VariableVirtualList, VariableWindow,
    compose_contributions, emit_menu, emit_menu_with_quick_actions_text_ctx, emit_menu_with_rows,
    emit_menu_with_rows_and_quick_actions, find_menu_item_by_id, find_menu_item_by_path,
    find_menu_item_path_by_id, measure_menu_width, menu_item_node, menu_quick_action_node,
    place_submenu_rect, resolve_address_bar_segment_hit, resolve_address_bar_sub_node,
    resolve_tree_row_hit, sanitize_menu_separators, set_menu_item_checked_by_id,
    set_menu_item_segment_by_id, submenu_panel_node,
};
pub use unbound_world::{NodeId, TreeRow};

pub use unbound_anim::{DurationToken, EasingToken, MotionPolicy, MotionToken, Tween};

pub use unbound_widgets::{ColoredGlyphQuad, RichTextLineDesc, SpanDecoration};

pub use unbound_text::{SpanColor, TextSpan};

pub use crate::persistence::{
    AxisDesiredSize, PersistedPopupSize, PersistedScrollEntry, PersistedUiStateSnapshot,
    ScrollRestoreTicket, clamp_popup_size_to_bounds, sanitize_persisted_reorder_layout,
};
pub use crate::resizable_popup::{
    ActivePopupResizeDrag, DEFAULT_RESIZABLE_BREATHING_ROOM, DEFAULT_RESIZABLE_MIN_SIZE,
    DEFAULT_RESIZE_CORNER_SIZE_DP, DEFAULT_RESIZE_EDGE_THICKNESS_DP, PopupMaxSizePolicy,
    PopupResizeCommit, PopupResizeReset, PopupResizeSession, ResizableSpec, ResizeBehaviorMode,
    ResizeEdges, ResizeHandle, ResolvedResizeBounds, compute_handle_rects, compute_resized_size,
};
pub use crate::ui_state_scope::{PopupSizeStore, ReorderLayoutStore, UiStateScope};
pub use unbound_widgets::{
    AvoidanceDirection, AvoidanceItem, AvoidanceLayerId, AvoidanceLayoutConfig,
    AvoidanceOverflowPolicy, AvoidancePlacementState, AvoidanceRectAnimator, AvoidanceRole,
    AvoidanceShrinkAxes, AvoidanceSolution, AvoidanceSolvedItem, DEFAULT_AVOIDANCE_ANIMATION_SPEED,
    DEFAULT_AVOIDANCE_DIRECTIONS, DEFAULT_AVOIDANCE_GAP, DragBarrierPolicy, DragConstraintResult,
    ExclusionZone, LayeredAvoidanceSolver, MAX_DEGRADED_VARIANTS, solve_drag_constraint,
};
pub use unbound_widgets::{
    LinearOrderNode, LinearOrderOverlay, PersistedReorderLayout, ReorderLayoutOverlay, ReorderNode,
    SanitizeConfig, UserGroupKind,
};
pub use unbound_widgets::{PersistKey, ScrollPersistence};

pub use unbound_gpu::data::PassLayer;

pub use unbound_widgets::{
    MEDIA_DEFAULT_FPS, MEDIA_DEFAULT_PLAYBACK_RATES, MEDIA_DEFAULT_STEP_SECONDS, MEDIA_PREVIEW_GAP,
    MEDIA_PROGRESS_THUMB_DIAMETER, MEDIA_PROGRESS_TRACK_ACTIVE_HEIGHT, MEDIA_PROGRESS_TRACK_HEIGHT,
    MEDIA_TRANSPORT_COMPACT_HEIGHT, MEDIA_TRANSPORT_FULL_HEIGHT, MediaProgressBarDesc,
    MediaProgressBarState, MediaRepeatMode, MediaTransportControlsDesc,
    MediaTransportControlsLayout, MediaTransportControlsState, MediaTransportLayout,
    MediaTransportMode, MediaTransportPart, TimeDisplayFormat, TimeDisplayMode,
    compute_contain_preview_size, compute_thumbnail_preview_rect, emit_media_progress_bar,
    emit_media_transport_controls, format_media_time, media_ratio_from_x,
    media_transport_part_node,
};

pub use crate::performance::{
    DISPLAY_THROTTLE_MS, DroppedFrameSpike, FrameTelemetryInput, IDLE_WAKE_THRESHOLD_MS,
    MANAGED_PERF_MONITOR_KEY, MAX_RECORDING_SAMPLES, MAX_RECORDING_SPIKES,
    PerformanceBaselineSample, PerformanceCollector, PerformanceDiffReport, PerformanceMetricDelta,
    PerformanceRecordingSummary, TelemetryConsumer, TelemetryConsumers, TelemetryMode,
    compute_performance_diff,
};
pub use crate::render_capture_store::{
    ActiveCapturePlan, CaptureArmOutcome, CaptureEntrySummary, CaptureStatePhase,
    RenderCaptureError, RenderCaptureRequest, RenderCaptureStore, StoredRenderCapture,
    WindowRenderability,
};
pub use crate::telemetry::{
    AllocatorStatsProvider, AllocatorStatsSnapshot, DEFAULT_RAM_SAMPLE_INTERVAL,
    DEFAULT_RAM_SAMPLE_INTERVAL_MS, FrameworkRamBreakdown, MetricAvailability, ProcessRamSampler,
    RamLedger, VramLedgerSnapshot, collect_ram_ledger, sample_process_ram,
};
pub use unbound_widgets::{
    CpuStageTiming, CustomMetric, GpuStageTiming, PerfMetricSection, PerfSeverity,
    PerfStatusBarAction, PerfStatusBarItemDesc, PerfStatusBarItemState, PerfStatusBarStyle,
    PerfStatusLabels, PerfStatusNoisePolicy, PerformanceChartMetric, PerformanceFrameSample,
    PerformanceMonitorAction, PerformanceMonitorCorner, PerformanceMonitorDesc,
    PerformanceMonitorMode, PerformanceMonitorState, PerformanceSnapshot, ResourceWatermarks,
};

pub use crate::win11_breadcrumb_segment_key;
pub use crate::{
    DevToolsEventFilter, DevToolsLayoutSnapshot, DevToolsPerfStats, DevToolsPolicy,
    DevToolsTargetWindow, ForcedPseudoStates, PseudoStateKind,
};
pub use unbound_widgets::{NavigationTransitionInfo, PageTransitionState, PageTransitionTransform};

pub use crate::avoidance_session::{
    AvoidanceSession, AvoidanceSessionConfig, AvoidanceSessionOutput, DEFAULT_SIDE_STICKINESS_DP,
    DEFAULT_UPGRADE_COOLDOWN_MS, DEFAULT_UPGRADE_MARGIN_DP, DragBarrierSnapshot,
};
pub use crate::flyout::{
    DEFAULT_FLYOUT_SAFE_MARGIN, FlyoutAvoidanceConfig, FlyoutBatchInput, FlyoutDesc, FlyoutExtent,
    FlyoutPadding, FlyoutPlacement, FlyoutScrollBody, FlyoutSizing, FlyoutSlot, FlyoutSlots,
    FlyoutTierAssignment, FrameExclusionZoneDecl, MAX_FLYOUT_BACKDROP_TIERS,
    assign_non_overlapping_flyout_tiers,
};
pub use crate::rasterize_drag_snapshot_composite;
pub use unbound_gpu::{
    MAX_PREVIEW_SNAPSHOT_HEIGHT, MAX_PREVIEW_SNAPSHOT_WIDTH, PostFrameRoiCaptureRequest,
    PostFrameRoiCaptureResult, SharedSnapshotTexture, SnapshotFeather, clamp_roi_physical,
    compute_roi_blit_target_size, compute_snapshot_physical_size,
    compute_two_step_intermediate_size, needs_two_step_roi_blit,
};
pub use unbound_widgets::{
    DEFAULT_FEATHER_EXTENT_DP, DEFAULT_MAX_MULTI_SELECT_SAMPLES, DEFAULT_SNAPSHOT_ENVELOPE_SIZE,
    DRAG_COMPOSITE_CURSOR_OFFSET, DRAG_COMPOSITE_HUD_GAP_DP, DRAG_COMPOSITE_SHADOW_PAD_DP,
    DRAG_COUNT_BADGE_GAP_DP, DRAG_COUNT_BADGE_HEIGHT_DP, DRAG_COUNT_BADGE_MAX_DISPLAY,
    DragCompositeLayout, DragCompositeLayoutConfig, DragCompositePreview, DragCompositeQuadrant,
    DragCompositeWidget, DragCountBadgeLayout, DragFeedbackHudWidget, DragHudPlacement,
    DragPreviewSource, DragSnapshotComposite, DragSnapshotCompositeConfig, DragSnapshotLayerStyle,
    ElementPrimitiveSnapshot, compose_drag_snapshot, emit_drag_composite, format_drag_count_badge,
};

pub use crate::external_drag_probe::{
    DeferredExternalDropValidation, DragHudCarrier, EXTERNAL_DRAG_PROBE_BUDGET,
    EXTERNAL_DRAG_PROBE_MAX_ITEMS, ExternalDragHudContext, ExternalDragHudOverride,
    ExternalDragProbeCoordinator, ExternalDragProbeHandle, ExternalDragProbeSnapshot,
    ExternalPathProbeEntry, MANAGED_EXTERNAL_DRAG_HUD_KEY, build_external_drop_hint_from_payload,
    resolve_drag_hud_carrier,
};
pub use crate::i18n::{drag_hud_labels, path_picker_labels};
pub use crate::path_completion::{
    AsyncPathCompleter, PATH_COMPLETION_DEBOUNCE, PATH_COMPLETION_MAX_ENTRIES,
    PathCompletionRequest, PathCompletionResult,
};
pub use crate::path_picker_dialog::PathPickerDialogOptions;
pub use crate::path_picker_drop::{
    PathPickerDropEvaluation, PathPickerDropOutcome, PathPickerDropTargetInfo,
    PathPickerDropTargetSnapshot, PathPickerDropTargetsHandle, PathPickerOverlayLayer,
    evaluate_path_picker_drop, evaluate_path_picker_drop_summary, hit_test_path_picker_targets,
};
pub use unbound_widgets::tour::{tour_next_node, tour_prev_node, tour_skip_node};
pub use unbound_widgets::{
    WORKSPACE_DOCK_PREVIEW_BORDER_WIDTH_DP, WORKSPACE_DOCK_PREVIEW_FILL_OPACITY_SCALE,
    WORKSPACE_DOCK_PREVIEW_INSET_DP, WORKSPACE_DOCK_PREVIEW_MOTION_SECS,
    WORKSPACE_DOCK_PREVIEW_NEST_INNER_INSET_DP, WorkspaceDockingPreviewMotionState,
    WorkspaceDockingPreviewSpec, WorkspaceDockingPreviewWidget, normalize_path_input,
    resolve_path_picker_compact,
};
pub use unbound_workspace::{
    DragEntryKind, DragPathEntry, DragPayloadSummary, DropAcceptance, GlobalDragState,
    PREVIEW_DRAGGED_WINDOW_ALPHA, SnapshotTabWidthMode,
};
