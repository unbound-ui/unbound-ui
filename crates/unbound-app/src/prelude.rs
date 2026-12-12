//! lang-allow: 中文注释与文档
//! 常用图元、应用契约、描述符与运行时类型重导出。

pub use crate::DragProxyContent;
pub use crate::MeshViewportOp;
pub use crate::appearance::{
    AppearanceCaps, AppearanceDiff, AppearanceIntent, BackdropChannel, WindowAppearance,
    apply_appearance_diff_to_platform, apply_appearance_diff_to_window, backdrop_channel_request,
    dwm_material_to_platform,
};
pub use crate::backdrop::{MICA_READY_EVENT_ID, MicaBackdrop, is_mica_ready_event};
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
pub use crate::input_arbiter::{InputArbiter, InputArbiterSnapshot, KeyArbitrationDecision};
pub use crate::launch::{
    LaunchMode, LaunchOptions, app_args, is_headless_requested, launch_options,
    strip_framework_args,
};
pub use crate::multi_window::{
    BeforeRenderHook, CrossWindowDragRoute, CrossWindowDragTargetState, MultiWindowConfig,
    MultiWindowCoordinator, MultiWindowFactory, WindowContext, WindowCreatedHook, WindowGeometry,
    run_multi_window, run_multi_window_with_config,
};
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
    SettingsCard, SettingsCardDensity, SettingsCardGroup, SettingsCardIconPolicy,
    SettingsExpandableListItem, SettingsExpanderBody, SettingsHeroHeader, SettingsIconSlot,
    SettingsIconSlotWidget, SettingsListItemCard, SettingsListToolbar, SettingsPage,
    SettingsSection, SettingsUpdateHero, format_settings_metadata, overflow_menu_item_key,
    overflow_menu_popup_key, select_option_key, select_popup_key,
};
pub use crate::splash::{
    SplashBackground, SplashConfig, SplashController, SplashFrame, SplashPhase, SplashTickResult,
    StartupHandle, WakeHandle,
};
pub use crate::state_store::{LifecycleChanges, LifecycleEvent, WidgetStateStore};
pub use crate::testing::{HeadlessTestHarness, InteractionDriver};
#[cfg(feature = "offscreen")]
pub use crate::testing::{OffscreenInitError, OffscreenTestHarness, RgbaImage};
pub use crate::tray::{
    DEFAULT_CUSTOM_MENU_TIMEOUT_MS, ManagedTrayHost, TrayCustomMenuHost,
    TrayCustomMenuPresentResult, TrayCustomMenuRequest, TrayMappedMenu, TrayMenuAnchor,
    TrayMenuClaimState, TrayMenuDispatchKind, TrayMenuPresentationOutcome,
    TrayMenuPresentationPolicy, TrayMenuRenderFrame, TrayMenuRequestId, build_tray_menu_tree,
    compute_tray_menu_popup_rect,
};
pub use crate::viewport_3d_state::{
    DEFAULT_TURNTABLE_SPEED_RAD_PER_SEC, MeshSubmeshMaterial, MeshSurfaceTexture, Viewport3DState,
};
pub use crate::window_geometry_debouncer::{DEFAULT_GEOMETRY_DEBOUNCE_MS, WindowGeometryDebouncer};
pub use crate::window_runner::{
    ViewportPassFactory, WindowedRunner, run_windowed, run_windowed_with_hwnd,
};
pub use crate::workspace_delegate::{
    DelegateCloneProvider, DelegateCloseHook, DragHudCustomizeContext,
    STANDARD_TAB_CONTENT_INSET_X, STANDARD_TAB_CONTENT_INSET_Y, TabContentInset,
    TabContextMenuContext, WorkspaceContentRenderContext, WorkspaceContentSnapshot,
    WorkspaceDelegate, WorkspaceMenuAction, WorkspaceTabMeta,
};
pub use crate::workspace_drag::{
    AnimatedPanePreview, DEFAULT_PREVIEW_BORDER_ALPHA, DEFAULT_PREVIEW_BORDER_WIDTH_DP,
    DEFAULT_SECONDARY_DRAG_OPACITY, DEFAULT_TEAR_OUT_PREVIEW_SIZE, DEFAULT_WATCHDOG_INTERVAL_MS,
    DragCancelReason, DragCoordinatorUpdate, DragUpgradeMode, DragWatchdog, FocusSwitchTarget,
    GhostWindowDirective, LivePreviewRenderMode, MAX_TEAR_OUT_WORK_AREA_RATIO,
    MIN_TEAR_OUT_PREVIEW_SIZE, SecondaryDockPackaging, SlotTransferRequest, TabDragPhase,
    TabDragStartParams, TearOutFrameSnapshot, TitleBarDragAction, WatchdogTickInput,
    WatchdogVerdict, WindowDragStartParams, WorkspaceDragCommit, WorkspaceDragCoordinator,
    WorkspaceDragModifiers, WorkspaceDragStartError, WorkspaceWindowDescriptor,
};
pub use crate::workspace_shell::{
    ShellTabDragSession, WORKSPACE_CONTENT_OVERLAY_NODE_KEY, WORKSPACE_SHELL_BASE_KEY,
    WorkspaceShellConfig, WorkspaceShellEventOutcome, WorkspaceWindowShell,
};
pub use crate::{
    ActiveWindowContentOverlay, AppContext, AppEvent, AppEventSender, AppKey, AppRuntime,
    Application, CanvasCamera2D, ClipboardProvider, CloseAction, CompressedAssetState,
    DEFAULT_DEFERRED_HIDE_TIMEOUT_MS, DEFAULT_VIDEO_VRAM_BUDGET_BYTES, DeferredHideState,
    DevToolsLocale, DevToolsStrings, DirtyFlags, EdgeAutoScrollLease, ErasedUiWidget, EventOutcome,
    ExternalTextureDesc, ExternalTextureHandle, ExternalTextureOp, ExternalTextureState,
    FLOATING_ACRYLIC_Z_BASE, FrameReport, I18nBundle, KeyDiscriminator, KeyScope, LayoutDirection,
    LayoutQuery, Locale, LogicalScrollRestoreTicket, LogicalScrollSource, LogicalViewportArea,
    ManagedExternalTextureOp, ModalPlacement, Modifiers, NodeDebugMeta, OcclusionCullingStats,
    OverlayManager, PendingWidget, Propagation, ROOT, TabHitTarget, TextOverflow,
    TextureBlurRequest, ThemeSnapshotKey, ThemeSyncOutcome, ThemeTransitionDriver, TitleBarSlots,
    VideoSurfaceDesc, VideoSurfaceHandle, VideoSurfaceMetrics, VideoSurfaceOp, VideoSurfaceState,
    VideoUploadTier, ViewBuilder, ViewContext, Viewport3DFrameEntry, VirtualViewportConfig,
    WINDOW_CONTENT_OVERLAY_Z_BASE, WidgetSpec, WindowCloseDialogKeys, WindowClosePolicy,
    WindowCommand, WindowContentOverlayDesc, WindowContentOverlayMode, WindowContentOverlayState,
    WindowResidencyState, ZBandOverflowRecord, const_fnv1a_hash, cursor_icon_from_kind,
    decide_window_close, global_locale, mix_key, set_global_locale, should_exit_windowless, ui_key,
};

pub use accesskit::Role;
pub use unbound_a11y::{A11yAction, SemanticIntent, SemanticRegion, SemanticRegionSpace};
pub use unbound_abi::{
    Align, Dim, Display, FillColor, FlexDirection, Justify, NodeFlags, OUTLINE_Z_ELEVATED,
    OUTLINE_Z_MAX, OUTLINE_Z_NORMAL, RawNodeDesc,
};
pub use unbound_canvas::{Handle, HandleDrag, SnapGuide};
pub use unbound_gpu::{
    CameraPresetTransition, CustomViewportPass, ExternalTextureAddressMode, ExternalTextureFilter,
    ExternalTextureFormat, HdrAlphaMode, HdrChannelMode, HdrDiagnosticsConfig, HdrInspectorParams,
    HdrNormalMode, HdrToneMapOp, ImageChannelMask, ManagedExternalTextureDesc, MeshAlphaMode,
    MeshShadingMode, MeshSubmesh, MeshSurfaceTextureSlot, MeshVertex3D, MeshViewportParams,
    ProjectionMode, RenderTargetMode, TextureAddressMode, ViewPreset, ViewportCamera3D,
    ViewportCameraConstraints, ViewportColorSpace, ViewportDepthMode, ViewportDeviceContext,
    ViewportFrameInfo, ViewportId, ViewportMsaa, ViewportPassContext, ViewportPrePassContext,
    ViewportReadback, ViewportRenderPassDesc, ViewportUpAxis,
};
pub use unbound_icons::{DuotonePreset, FluentIcon, IconRenderOptions, IconSource, IconVariant};
pub use unbound_input::{
    CommandId, CommandMeta, CommandRegistry, CommandSource, ConflictSeverity, CursorKind,
    CustomCursorId, DefaultBinding, DragDirection, EffectiveBinding, F6Result, FocusCause,
    FocusChanged, FocusId, FocusNode, FocusScope, FocusTrapLevel, FocusVisualPolicy,
    FocusVisualState, InputChord, InputKey, InputSequence, KeyChord, KeyName, KeymapOverrideEntry,
    KeymapOverrideKind, KeymapOverrides, ModifierKey, MouseButton, PointerButton, PointerEvent,
    RovingKey, RovingPolicy, ScopeId, ShortcutBinding, ShortcutConflict, ShortcutContextFrame,
    ShortcutContextStack, ShortcutEngine, ShortcutInputEvent, ShortcutMatch, TabNavigationMode,
    TextInputMode, TriggerConfig, TriggerPhase, WheelDirection, builtin_commands, detect_conflicts,
    is_forbidden_global_left_click, should_isolate_for_text_input,
};
pub use unbound_math::{Affine2, Color, Rect, RectAnchor, Vec2};
pub use unbound_platform::{
    DEFAULT_HEARTBEAT_TIMEOUT_MS, DisplayWorkArea, ExternalDragFeedback, FileDialogConfig,
    FileDragEffect, FrameHitMetrics, FullscreenStateMachine, GhostPurpose, MainLoopHeartbeat,
    MainLoopHeartbeatSnapshot, MainLoopPhase, MockTrayBackend, MockTrayNotification,
    MockTraySnapshot, MonitorBounds, MonitorWorkArea, NoopTrayBackend, OcclusionMonitor,
    OutboundDragRequest, OutboundFileDragOutcome, OutboundFileDragRequest, PlatformDragPayload,
    PlatformError, PlatformFileDropEvent, PopupWindowConfig, RenderThrottlePolicy,
    RenderThrottleState, RescueCallback, ScreenRect, SurfaceAlpha, TaskbarProgressState,
    TrayActivationPolicy, TrayBackend, TrayConfig, TrayEvent, TrayHandle, TrayHeartbeatState,
    TrayIconSource, TrayId, TrayMenuDiff, TrayMenuIcon, TrayMenuId, TrayMenuModel, TrayMenuNode,
    TrayMenuTracker, TrayNotificationSeverity, TrayRgbaFrame, TrayStatus, TrayThemeMode, TrayWaker,
    WindowBackdropMaterial, WindowConfig, WindowId, WindowPlacement, WindowPosition, WindowRegion,
    WindowRegionPoint, WindowRegionRect, WindowRegionShape, default_tray_backend,
    enumerate_monitor_work_areas, enumerate_monitors, monitor_for_logical_point,
    monitor_for_physical_point, notification_urgency, open_file, open_file_async, open_files,
    probe_hwnd_occluded, read_system_accent_color, rects_cover, resolve_activation_event,
    rgba_to_argb32_be, save_file, save_file_async, select_active_menu, select_best_frame,
    set_taskbar_progress, system_accent_color,
};
pub use unbound_text::{
    PinyinConfig, PinyinMatch, PinyinMatcher, ShuangpinScheme, TextStyle, global_pinyin_config,
    global_shuangpin_scheme, set_global_pinyin_config, set_global_shuangpin_scheme,
};
pub use unbound_theme::typography::geometry::READABLE_FORM_MAX_WIDTH;
pub use unbound_theme::{
    AccentBrand, AcrylicPreset, AcrylicRecipe, CANONICAL_SCALE_STEPS,
    DEFAULT_THEME_TRANSITION_DURATION_SECS, ProductPreset, SurfaceOverride, SurfaceRecipe,
    SurfaceRole, SurfaceStyle, ThemeKind, ThemeState, ThemeTransition, ThemeTransitionConfig,
    Token, snap_ui_scale, step_ui_scale, typography,
};
pub use unbound_widgets::ergonomics::{AlignX, AlignY, TextCtx, UiWidget, WidgetInputEvent};
pub use unbound_widgets::light_direction_pad_3d::{
    LIGHT_PAD_3D_DEFAULT_PAD_SIZE, LIGHT_PAD_3D_DEFAULT_WIDTH, LIGHT_PAD_3D_DEFAULT_Z,
    LIGHT_PAD_MAX_ROUGHNESS, LIGHT_PAD_MIN_ROUGHNESS, LIGHT_PAD_MIN_Z_COMPONENT,
    LightDirectionPad3DDesc, LightDirectionPad3DLabels, LightDirectionPadLayout,
    LightDirectionPadPart, WIREFRAME_COLOR_SWATCHES, compute_light_pad_layout,
    emit_light_direction_pad_3d, emit_light_direction_pad_3d_with_shaper,
    hemisphere_point_to_light_dir, light_dir_to_hemisphere_point, light_pad_event_for_interaction,
    light_pad_event_for_part,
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
    OverlayEntry, OverlayEscapeFilter, OverlayGroupId, OverlayHub, OverlayHubEntry, OverlayKind,
    OverlayLayerKind, OverlayStack,
};
pub use unbound_widgets::viewport_3d_camera_inspector::{
    CAMERA_INSPECTOR_DEFAULT_TARGET_RANGE, CAMERA_INSPECTOR_DEFAULT_WIDTH,
    CAMERA_INSPECTOR_DEFAULT_Z, CAMERA_INSPECTOR_MAX_FOV_DEG, CAMERA_INSPECTOR_MIN_FOV_DEG,
    CameraInspectorLayout, CameraInspectorParamRowLayout, CameraInspectorPart,
    Viewport3DCameraInspectorDesc, Viewport3DCameraInspectorLabels, camera_inspector_drag_event,
    camera_inspector_drag_event_with_target_range, camera_inspector_event_for_hit,
    compute_camera_inspector_layout, emit_viewport_3d_camera_inspector,
    emit_viewport_3d_camera_inspector_with_shaper,
};
pub use unbound_widgets::viewport_3d_scale_bar::{
    VIEWPORT_3D_SCALE_BAR_BG_SUB_OFFSET, VIEWPORT_3D_SCALE_BAR_DEFAULT_MARGIN,
    VIEWPORT_3D_SCALE_BAR_DEFAULT_WIDTH_PX, VIEWPORT_3D_SCALE_BAR_DEFAULT_Z,
    Viewport3DScaleBarDesc, Viewport3DScaleBarMetrics, compute_world_scale_bar,
    compute_world_scale_bar_with_unit, emit_viewport_3d_scale_bar,
    emit_viewport_3d_scale_bar_with_shaper,
};
pub use unbound_widgets::viewport_3d_stats_overlay::{
    VIEWPORT_3D_STATS_BG_SUB_OFFSET, VIEWPORT_3D_STATS_DEFAULT_COLLAPSE_WIDTH,
    VIEWPORT_3D_STATS_DEFAULT_MARGIN, VIEWPORT_3D_STATS_DEFAULT_Z,
    VIEWPORT_3D_STATS_TOGGLE_SUB_OFFSET, Viewport3DStatsData, Viewport3DStatsOverlayDesc,
    Viewport3DStatsOverlayLabels, emit_viewport_3d_stats_overlay,
    emit_viewport_3d_stats_overlay_with_shaper,
};
pub use unbound_widgets::viewport_3d_toolbar::{
    VIEWPORT_3D_TOOLBAR_BG_SUB_OFFSET, VIEWPORT_3D_TOOLBAR_DEFAULT_MARGIN,
    VIEWPORT_3D_TOOLBAR_DEFAULT_Z, Viewport3DToolbarAction, Viewport3DToolbarDesc,
    Viewport3DToolbarLabels, cycle_shading_mode, emit_viewport_3d_toolbar,
    emit_viewport_3d_toolbar_with_shaper, toolbar_action_to_event,
};
pub use unbound_widgets::virtual_masonry::MasonryItem;
pub use unbound_widgets::{
    ADDRESS_BAR_FONT_SIZE, ADDRESS_BAR_HEIGHT, AddressBarDesc, AddressBarDropdownLayout,
    AddressBarDropdownMode, AddressBarEvent, AddressBarHitKind, AddressBarState, AlertDesc,
    AnchoredZoomStep, AppBrandBadgeDesc, AutoCompleteDesc, AutoCompleteState, BadgeDesc,
    BadgeVariant, BannerDesc, BreadcrumbDropdownAnchor, BreadcrumbDropdownItem,
    BreadcrumbDropdownLayout, ButtonDesc, ButtonSize, ButtonTokens, ButtonVariant,
    COLUMN_DEFAULT_MAX_WIDTH, COLUMN_DEFAULT_MIN_WIDTH, COLUMN_DIVIDER_WIDTH,
    COLUMN_FILTER_BUTTON_WIDTH, COLUMN_HEADER_BAR_HEIGHT, COLUMN_RESIZE_HANDLE_WIDTH, CalloutDesc,
    CalloutState, CanvasTileDraw, CanvasTileTexture, CardDesc, ChartDesc, ChartSeries, ChartState,
    CheckState, CheckboxDesc, CheckerboardDesc, ChromeCollapseConfig, ChromeCollapseInput,
    ChromeCollapsePhase, ChromeCollapseState, CodeBlockDesc, CodeBlockState, CodeEditorDesc,
    CodeEditorState, CodeLanguage, ColorFormat, ColorPart, ColorPickerDesc, ColorPickerState,
    ColorSwatchDesc, ColumnHeaderAlign, ColumnHeaderBarDesc, ColumnHeaderBarLayout,
    ColumnHeaderBarState, ColumnHeaderCellLayout, ColumnHeaderEvent, ColumnHeaderHitKind,
    ColumnHeaderSpec, ColumnResizeDrag, ColumnSpec, ComboItem, ComboboxDesc, ComboboxState,
    ControlState, CopyButtonDesc, CopyButtonState, CurveEditorDesc, DRAG_HUD_THREE_LINE_HEIGHT,
    DataColumnSpec, DataGridDesc, DataGridState, DataTableDesc, DataTableEvent, DataTableKey,
    DataTableState, DescriptionItem, DescriptionsDesc, DescriptionsState, DividerDesc,
    DraggableModalState, Draw2dColor, Draw2dCommand, Draw2dListDesc, ElideMode, EmptyStateDesc,
    FeatureCardDesc, FieldInheritanceState, FileDropDesc, FilterPopupState, FusedTitleBarLayout,
    GenericDataTableDesc, GenericDataTableState, GizmoDesc, GizmoOutput, GradientDirection,
    GradientSurfaceDesc, HeroBackdropDesc, HotkeyInputDesc, HotkeyInputState, IconButtonDesc,
    IconDrawCommand, IconEmitContext, KeybindingManagerState, LogicalScrollBarDesc,
    LogicalScrollbar, MultiSplitDesc, MultiSplitState, NestedFrameMetrics, NumberInputDesc,
    NumberInputState, Orientation, PATH_PICKER_BROWSE_BUTTON_WIDTH, PATH_PICKER_GAP,
    PaginationDesc, PaginationState, PathPickerDesc, PathPickerMode, PathSegment,
    PathValidationError, PathValidationStatus, PipelineStageItem, PipelineViewDesc, PlacedPopup,
    Placement, PopconfirmDesc, PopupPlacement, ProceduralGridDesc, ProgressDesc, ProgressState,
    QueryBuilderDesc, QueryCombinator, QueryRule, ReadOnlyInputDesc, ReadOnlyInputState,
    ReadOnlyTextSelection, ReorderableListState, ResolvedSurfaceChrome,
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
    SurfaceChrome, SurfaceContext, SwitchDesc, TAB_ADD_DROPDOWN_WIDTH, TAB_ADD_SPLIT_DIVIDER_W,
    TAB_CLOSE, TAB_SHELL_ITEM_HEIGHT, TAB_SHELL_LEFT_INSET, TAB_STRIP_HEIGHT,
    TITLE_BAR_CAPTION_WIDTH, TITLE_BAR_CLOSE_ID, TITLE_BAR_DRAG_ID, TITLE_BAR_FUSED_HEIGHT,
    TITLE_BAR_HEIGHT, TITLE_BAR_MAXIMIZE_ID, TITLE_BAR_MIN_DRAG_WIDTH, TITLE_BAR_MINIMIZE_ID,
    TOGGLE_SPLIT_COMPACT_DROPDOWN_WIDTH, TOGGLE_SPLIT_DROPDOWN_WIDTH, TOGGLE_SPLIT_HEIGHT,
    TOGGLE_SPLIT_ICON_GAP, TOGGLE_SPLIT_ICON_SIZE, TOGGLE_SPLIT_PADDING_X, TOGGLE_SPLIT_RADIUS,
    TREE_DIVIDER_HEIGHT, TREE_FONT_SIZE, TREE_ICON_GAP, TREE_ROW_COMPACT, TabItem, TabViewEvent,
    TabViewStyle, TabWidthMode, TableDesc, TableRow, TableState, TabsDesc, TabsState,
    TaskActivityItem, TaskDedupPolicy, TaskHudDesc, TaskHudDirtyHint, TaskHudEvent, TaskHudMetrics,
    TaskHudPlacement, TaskHudState, TaskId, TaskProgress, TaskStatus, TaskTransferStats,
    TerminalViewDesc, TerminalViewState, TextEditState, TextInputDesc, ThemeSettingsState,
    TiledImageDesc, TilingBasis, TilingMode, TilingRange, TimelineTrackDesc, TimelineTrackState,
    TitleBarBackdropMode, TitleBarDesc, TitleBarHeight, ToggleButtonDesc, ToggleButtonState,
    ToggleSplitButtonDesc, ToggleSplitButtonState, ToggleSplitKey, ToggleSplitPart, TooltipDesc,
    TooltipLayout, TooltipPadding, TooltipState, TourDesc, TransferDesc, TransferState,
    TreeRowIcon, TreeTableDesc, TreeTableState, TreeViewDensity, TreeViewDesc, TreeViewEvent,
    TreeViewState, UpsertOutcome, Viewport3DDesc, Viewport3DDragMode, Viewport3DEvent,
    Viewport3DGesture, Viewport3DGestureEvent, Viewport3DNavigationConfig,
    Viewport3DNavigationPreset, VirtualMasonryDesc, VirtualMasonryState,
    WORKSPACE_PINNED_DIVIDER_GAP, WORKSPACE_PINNED_TAB_WIDTH, WORKSPACE_Z_DOCKING_OVERLAY,
    WORKSPACE_Z_FUSED_TAB_STRIP, WORKSPACE_Z_MODAL_POPUP, WORKSPACE_Z_PANE,
    WORKSPACE_Z_TITLE_BAR_CONTROLS, WORKSPACE_Z_WINDOW_CONTENT_OVERLAY, WatermarkDesc,
    WidgetCatalogId, WidgetIcon, WidgetOutput, WindowCaptionButton,
    WindowCaptionButtonControlStates, WindowCaptionButtonEntry, WindowCaptionButtons,
    WindowCaptionButtonsLayout, WindowCaptionButtonsOutput, WindowCaptionFrameHitContract,
    WindowCaptionKind, WindowCaptionLabels, WorkspaceContentOverlayScrim, WorkspacePaneFrameWidget,
    WorkspaceTabStripHit, WorkspaceTabStripLayout, WorkspaceTabStripWidget, WorkspaceTabVisualItem,
    WorkspaceZLayer, address_bar_owns_node, append_subdir_if_missing, build_selection_highlights,
    column_header_sub_node, compute_anchored_zoom_pan, compute_anchored_zoom_scroll_offset,
    compute_column_header_layout, compute_fused_title_bar_layout, emit_brand_badge,
    emit_checkerboard, emit_column_header_bar, emit_column_header_bar_chrome,
    emit_column_header_bar_text_layer, emit_draw_list, emit_feature_card, emit_gizmo,
    emit_gradient_surface, emit_hero_backdrop, emit_icon_button, emit_logical_scrollbar,
    emit_procedural_grid, emit_scrollbar, emit_selectable_text, emit_tiled_image,
    emit_window_caption_buttons, evaluate_path_status, format_unnamed_nested_title, grip_rect_for,
    grip_rect_rotated, place_adaptive_popup, push_widget_icon_command,
    push_widget_icon_command_with_opacity, render_selectable_text,
    schema_form_trailing_action_node, scrollbar_thumb_node, scrollbar_track_node,
    segmented_slot_node, synthesize_scrollable_area_scrollbars, tab_add_dropdown_node,
    tab_add_node, tab_close_node, tab_item_node, toggle_split_dropdown_node,
    toggle_split_main_node, triangulate_polygon, validate_path, workspace_overflow_item_node,
    workspace_tab_add_node, workspace_tab_card_node, workspace_tab_close_node,
    workspace_tab_overflow_node,
};
pub use unbound_widgets::{
    CONTEXT_MENU_ITEM_HEIGHT, Command, CommandPaletteDesc, CommandPaletteState,
    CommandPaletteTokens, ContextClose, ContextKey, ContextMenuDismissReason, ContextMenuService,
    ContextMenuState, DockNode, DockPane, DockState, DockTab, DockTokens, DockTree, DockZone,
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

pub use crate::persistence::{PersistedScrollEntry, PersistedUiStateSnapshot, ScrollRestoreTicket};
pub use unbound_widgets::{
    AvoidanceDirection, AvoidanceItem, AvoidanceLayerId, AvoidanceLayoutConfig,
    AvoidanceOverflowPolicy, AvoidancePlacementState, AvoidanceRectAnimator, AvoidanceRole,
    AvoidanceShrinkAxes, AvoidanceSolution, AvoidanceSolvedItem, DEFAULT_AVOIDANCE_ANIMATION_SPEED,
    DEFAULT_AVOIDANCE_DIRECTIONS, DEFAULT_AVOIDANCE_GAP, DragBarrierPolicy, DragConstraintResult,
    ExclusionZone, LayeredAvoidanceSolver, MAX_DEGRADED_VARIANTS, solve_drag_constraint,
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

pub use crate::frame_capture::{
    CapturedPass, CapturedPrimitive, CapturedResourcePreview, DEFAULT_MAX_CAPTURED_PRIMITIVES,
    DEFAULT_OVERDRAW_GRID_COLS, DEFAULT_OVERDRAW_GRID_ROWS, FrameCaptureInput,
    FrameCaptureSnapshot, OverdrawSummary, capture_frame_snapshot, compute_overdraw_summary,
};
pub use crate::performance::{
    DISPLAY_THROTTLE_MS, DroppedFrameSpike, FrameTelemetryInput, IDLE_WAKE_THRESHOLD_MS,
    MANAGED_PERF_MONITOR_KEY, MAX_RECORDING_SAMPLES, MAX_RECORDING_SPIKES,
    PerformanceBaselineSample, PerformanceCollector, PerformanceDiffReport, PerformanceMetricDelta,
    PerformanceRecordingSummary, TelemetryConsumer, TelemetryConsumers, TelemetryMode,
    compute_performance_diff,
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
pub use unbound_gpu::{SharedSnapshotTexture, SnapshotFeather, compute_snapshot_physical_size};
pub use unbound_widgets::{
    DEFAULT_FEATHER_EXTENT_DP, DEFAULT_MAX_MULTI_SELECT_SAMPLES, DEFAULT_SNAPSHOT_ENVELOPE_SIZE,
    DRAG_COMPOSITE_CURSOR_OFFSET, DRAG_COMPOSITE_HUD_GAP_DP, DRAG_COMPOSITE_SHADOW_PAD_DP,
    DRAG_COUNT_BADGE_GAP_DP, DRAG_COUNT_BADGE_HEIGHT_DP, DRAG_COUNT_BADGE_MAX_DISPLAY,
    DragCompositeLayout, DragCompositeLayoutConfig, DragCompositePreview, DragCompositeQuadrant,
    DragCompositeWidget, DragCountBadgeLayout, DragFeedbackHudWidget, DragHudPlacement,
    DragPreviewSource, DragSnapshotComposite, DragSnapshotCompositeConfig, DragSnapshotLayerStyle,
    ElementPrimitiveSnapshot, compose_drag_snapshot, emit_drag_composite, format_drag_count_badge,
};
