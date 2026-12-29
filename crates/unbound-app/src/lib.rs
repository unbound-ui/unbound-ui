pub use accesskit::{Live, Role, Toggled};
pub use unbound_a11y::{
    A11yAction, A11yActions, SemanticIntent, SemanticRegion, SemanticRegionSpace,
};
pub use unbound_backdrop::{
    BackdropDegradationReason, BackdropInputs, BackdropPlan, BackdropSelection, BackdropSource,
    DEFAULT_BACKDROP_STRENGTH, MaterialKind, decode_and_resize_thumbnail_png,
    sanitize_backdrop_strength,
};
pub use unbound_devtools::DevToolsStrings;
use unbound_gpu::data::GpuClipNode;
pub use unbound_input::{
    CommandId, CommandRegistry, InputChord, KeymapOverrides, ShortcutEngine, ShortcutInputEvent,
    TriggerPhase,
};
pub use unbound_world::NodeDebugMeta;

pub mod appearance;
pub mod assets;
mod auto_scroll_cursor;
pub mod backdrop;
pub mod bc7_assets;
pub mod camera_sync;
pub mod canvas_camera;
pub mod capability;
mod caret_blink;
pub mod clipboard_screenshot;
pub use clipboard_screenshot::{
    ClipboardScreenshotError, ClipboardScreenshotStage, ContextMenuScreenshotPolicy,
    PendingClipboardScreenshot,
};
pub mod clock;
pub mod collapsible_split_pane;
pub use collapsible_split_pane::{
    CollapsiblePaneMode, CollapsiblePaneOptions, CollapsiblePaneRuntimeState,
    CollapsiblePaneSettledCallback, CollapsiblePaneStepOutcome, CollapsibleSidePaneGeometry,
    CollapsibleSplitConfig, CollapsibleSplitGeometry, collapsible_side_pane_inner_key,
    collapsible_side_pane_slot_key, collapsible_split_first_key, collapsible_split_inner_key,
    collapsible_split_second_key, collapsible_split_spacer_key,
    compute_collapsible_side_pane_geometry, compute_collapsible_split_geometry,
    step_tree_view_animations_dirty,
};
pub mod presence;
pub use presence::{
    DEFAULT_ORIENTATION_CROSS_FADE_SECS, DynamicExitingPane, DynamicSplitPaneEntry,
    DynamicSplitPanesConfig, DynamicSplitPanesRuntimeState, DynamicSplitPanesSyncOutcome,
    GhostSnapshotPayload, OrientationCrossFadeState, PresenceMotionOutput, PresenceRuntimeState,
    PresenceRuntimeStepOutcome, TransitionScopeContext,
};
pub use unbound_anim::{
    CategoryMotionPolicy, CollapsiblePaneAnimator, CollapsiblePaneTransition, MotionCategory,
};
pub mod console_capture;
pub mod content_shield;
pub use content_shield::{
    DEFAULT_DEFERRED_MINIMIZE_TIMEOUT_MS, DEFAULT_SHIELD_REVEAL_TIMEOUT_MS,
    IconicPlaceholderEmblem, IconicPlaceholderSpec, ShieldRevealFallbackOutcome,
    SwapchainFlushMode, WindowContentShieldPolicy, WindowContentShieldState,
};
pub mod content_transition;
pub use console_capture as console;
#[cfg(feature = "control-plane")]
pub mod control_plane;
pub mod control_plane_types;
pub mod crash;
#[cfg(feature = "control-plane")]
pub mod ctl;
pub mod date_time;
pub use date_time::{
    CalendarDate, DateComponentOrder, DateFormatPreference, DateTimeFormatSettings,
    DateTimeFormatter, DateTimeParts, DateTimeRegionPolicy, ParsedRfc3339, PlatformDateOrder,
    PlatformDateTimeFormat, PlatformDateTimeParts, ResolvedDateTimeFormat, SecondsOverride,
    SystemDateTimeFormat, TimeClockPreference, TimeSecondsPreference, WallTime, Weekday,
    am_pm_labels, civil_date_time_from_unix_secs, current_local_date_time,
    date_time_parts_from_platform, date_time_parts_to_platform, format_rfc3339_local,
    format_rfc3339_local_with, format_system_time, format_system_time_with, format_unix_timestamp,
    format_unix_timestamp_with, global_date_time_format, global_date_time_format_fingerprint,
    is_global_date_time_format_initialized, local_date_time_from_unix_secs, month_long_name,
    month_short_name, parse_datetime_format_override, parse_iso8601_date,
    parse_posix_date_time_format, parse_posix_time_locale_env, parse_rfc3339,
    parse_win32_date_time_format, platform_system_date_time_format, probe_system_date_time_format,
    set_global_date_time_format, system_date_time_format_from_platform, weekday_long_name,
    weekday_short_name,
};
mod dialogs;
pub use dialogs::{
    AlertDialogAction, AlertDialogCheckbox, AlertDialogDesc, AlertDialogSeverity, AlertFocus,
    ConfirmTone, DEFAULT_ALERT_DIALOG_WIDTH, DIALOG_VIEWPORT_INSET, ModalAction, ModalDesc,
    ModalPlacement, ModalSizePreset, StandardAlertDialog, StandardModal, StandardModalSpec,
    StandardModalWithFooter, WindowCloseDialogKeys, WrappedTextDesc, command_palette_input_key,
    handle_tour_click, tour_widget_key, wrap_text_lines,
};
pub mod avoidance_session;
mod devtools_host;
mod devtools_input_host;
pub use devtools_input_host::{DevToolsOverlayMenuKind, DevToolsOverlaySession};
pub mod devtools_window;
mod exploded_host;
pub mod exploded_layers;
pub mod exploded_view;
pub mod floating_host;
pub mod floating_surface;
pub mod flyout;
pub mod form;
pub mod gesture;
pub mod gesture_session;
pub mod guest_bridge;
pub mod host_capabilities;
pub mod i18n;
pub mod icon;
pub mod icon_motion;
pub mod idle_auto_hide;
pub mod input_arbiter;
pub mod inspector;
pub mod key_scope;
pub mod keyboard_dispatch;
pub mod launch;
pub mod layer_allocator;
pub mod layer_transition;
pub mod layered_background;
pub mod theme_editor_window;
pub use layered_background::{
    LayeredBackgroundFrame, LayeredBackgroundHost, LayeredBackgroundInputs,
    backdrop_preference_to_selection, derive_backdrop_degradation_reason,
};
mod layout_pending;
pub mod layout_transition;
pub mod local_hover;
pub mod memo;
pub(crate) mod overlay_motion;
pub use memo::{MemoContextStamp, MemoEntry, MemoInteractionStamp, MemoStats, ViewMemoCache};
pub mod external_drag_probe;
pub mod multi_window;
pub mod multi_window_workspace_host;
pub mod overlay_manager;
pub mod panel_stack;
pub mod path_completion;
pub mod path_picker_dialog;
pub mod path_picker_drop;
pub mod render_capture_store;
pub use external_drag_probe::{
    DeferredExternalDropValidation, DragHudCarrier, EXTERNAL_DRAG_PROBE_BUDGET,
    EXTERNAL_DRAG_PROBE_MAX_ITEMS, ExternalDragHudContext, ExternalDragHudOverride,
    ExternalDragProbeCoordinator, ExternalDragProbeHandle, ExternalDragProbeSnapshot,
    ExternalPathProbeEntry, MANAGED_EXTERNAL_DRAG_HUD_KEY, build_external_drop_hint_from_payload,
    extract_path_display_name, extract_url_summary, resolve_drag_hud_carrier,
};
pub use i18n::{drag_hud_labels, path_picker_labels};
pub use path_completion::{
    AsyncPathCompleter, PATH_COMPLETION_DEBOUNCE, PATH_COMPLETION_MAX_ENTRIES,
    PathCompletionRequest, PathCompletionResult,
};
pub use path_picker_dialog::PathPickerDialogOptions;
pub use path_picker_drop::{
    PathPickerDropEvaluation, PathPickerDropOutcome, PathPickerDropTargetInfo,
    PathPickerDropTargetSnapshot, PathPickerDropTargetsHandle, PathPickerOverlayLayer,
    evaluate_path_picker_drop, evaluate_path_picker_drop_summary, hit_test_path_picker_targets,
};

pub use avoidance_session::{
    AvoidanceSession, AvoidanceSessionConfig, AvoidanceSessionOutput, DEFAULT_SIDE_STICKINESS_DP,
    DEFAULT_UPGRADE_COOLDOWN_MS, DEFAULT_UPGRADE_MARGIN_DP, DragBarrierSnapshot,
};
pub use floating_surface::{
    COMPACT_TOOLBAR_ACTIVE_INDICATOR_HEIGHT, COMPACT_TOOLBAR_BUTTON_RADIUS,
    COMPACT_TOOLBAR_BUTTON_SIZE, COMPACT_TOOLBAR_DIVIDER_HEIGHT, COMPACT_TOOLBAR_GAP,
    COMPACT_TOOLBAR_HEIGHT, CompactToolbarButtonDesc, DEFAULT_FLOATING_SURFACE_GAP,
    FloatingSurfaceDesc,
};
pub use flyout::{
    DEFAULT_FLYOUT_SAFE_MARGIN, FlyoutAvoidanceConfig, FlyoutBatchInput, FlyoutDesc, FlyoutExtent,
    FlyoutPadding, FlyoutPlacement, FlyoutScrollBody, FlyoutSizing, FlyoutSlot, FlyoutSlots,
    FlyoutTierAssignment, FrameExclusionZoneDecl, MAX_FLYOUT_BACKDROP_TIERS,
    assign_non_overlapping_flyout_tiers, assign_non_overlapping_flyout_tiers_with_floor,
};
pub use unbound_theme::OverlayElevationTier;
pub use unbound_widgets::overlay::{
    OverlayMotionKind, OverlayPaddingPreset, ResolvedOverlayMotion,
};
pub mod notice_host;
pub mod performance;
pub mod persistence;
pub mod prelude;
pub use notice_host::{
    NOTICE_HOST_DEFAULT_DRAWER_WIDTH, NOTICE_HOST_SUPPRESSION_ACTION_ID, NoticeHistoryFilterPreset,
    NoticeHostCallbacks, NoticeHostConfig, NoticeHostEvent, NoticeHostOutput, NoticeHostSlotReport,
    NoticePauseSnapshot, SUPPORTED_NOTICE_ANCHORS, notice_host_custom_slot_key,
    notice_host_drawer_key, notice_host_drawer_scrim_key, notice_host_history_clear_key,
    notice_host_history_close_key, notice_host_history_filter_key,
    notice_host_history_item_action_key, notice_host_history_item_badge_key,
    notice_host_history_item_key, notice_host_history_item_read_key,
    notice_host_history_mark_all_key, notice_host_item_key, notice_host_slot_key,
    notice_host_summary_key, notice_host_suppress_key,
};
pub mod prompt_decisions;
pub use prompt_decisions::{
    PROMPT_ACTION_ASK, PROMPT_ACTION_WINDOW_CLOSE_EXIT,
    PROMPT_ACTION_WINDOW_CLOSE_MINIMIZE_TO_TRAY, PROMPT_ID_WINDOW_CLOSE, PromptActionOption,
    PromptDecisionError, PromptDecisionRecord, PromptDecisionRegistry, PromptDecisionStore,
    PromptDescriptor, PromptDisplayPlacement, PromptSuppressionScope,
    window_close_prompt_descriptor,
};
pub mod resizable_popup;
pub mod resource;
pub mod router;
pub mod scale_osd;
pub mod scene_upload;
pub mod scheduler;
pub mod settings;
pub mod settings_archetypes;
pub(crate) mod shell_context_menu;
pub(crate) mod text_copy_fallback;
pub use text_copy_fallback::{
    BUILTIN_COPY_TEXT_MENU_ID, BUILTIN_CUT_TEXT_MENU_ID, BUILTIN_PASTE_TEXT_MENU_ID,
    BUILTIN_SELECT_ALL_MENU_ID, FrameTextArena, TextHitSpan,
};
pub mod snapshot_cache_pool;
pub mod splash;
pub mod startup_trace;
pub mod startup_warmup;
pub mod state_store;
pub mod telemetry;
pub mod testing;
pub mod theme_driver;
pub mod theme_persistence;
pub mod tile_assets;
pub mod tray;
pub mod tray_menu_host;
pub mod ui_state_scope;
pub mod video;
pub use unbound_gpu::VideoUploadTier;
pub use unbound_platform::ClipboardProvider;
pub use video::{
    DEFAULT_VIDEO_VRAM_BUDGET_BYTES, VideoSurfaceDesc, VideoSurfaceHandle, VideoSurfaceMetrics,
    VideoSurfaceOp, VideoSurfaceState,
};
pub mod viewport_2d_state;
mod win32_dcomp_bridge;
pub mod window_content_overlay;
pub mod window_geometry_debouncer;
mod window_host_core;
pub mod window_runner;
pub mod workspace_delegate;
pub mod workspace_drag;
pub mod workspace_shell;
pub use multi_window_workspace_host::MultiWindowWorkspaceHost;

pub use content_transition::{
    ContentPageSpec, ContentTransitionHostDesc, ContentTransitionHostState,
    ContentTransitionSyncResult, LoadingOverlayWidget, LoadingScopeState, SkeletonBoxWidget,
    SkeletonPolicy, SkeletonPresetWidget, SpinnerWidget,
};
pub use icon_motion::{IconMotionController, IconMotionTickOutcome};
pub use state_store::{
    MountPhase, MountPolicy, MountPolicyController, MountSyncOutcome, ScopedFreeze,
    WINDOW_OCCLUSION_FREEZE_SCOPE_ID,
};
pub use unbound_anim::{
    DurationToken, FlipAxis, IconMotionOverride, IconMotionProfile, IconMotionTier,
    IconSpringProfile, LoopCycleToken, MotionPolicy, NudgeDirection, RotationDirection,
    RotationExemption, SemanticIconMotion,
};
pub use unbound_platform::{WindowRegion, WindowRegionPoint, WindowRegionRect, WindowRegionShape};
pub use unbound_theme::{
    CUSTOM_TOKEN_COUNT, CUSTOM_TOKEN_END, CUSTOM_TOKEN_START, CustomPaletteSet,
    FRAMEWORK_RESERVED_COUNT, FRAMEWORK_RESERVED_END, FRAMEWORK_RESERVED_START,
    FRAMEWORK_STANDARD_END, FRAMEWORK_STANDARD_START, LoadingFeedbackPolicy,
    LoadingFeedbackSettings,
};
pub use unbound_widgets::{
    ColumnSkeletonHint, DEFAULT_LOADING_DELAY_MS, DEFAULT_LOADING_MIN_VISIBLE_MS,
    LOADING_ENTRANCE_OFFSET_Y, LoadingGateConfig, LoadingGatePhase, LoadingGateState,
    LoadingOverlayDesc, LoadingPlaceholder, LoadingRevealMode, LoadingTier, LoadingTierPolicy,
    LoadingVisualStrategy, NavigationAxis, NavigationTransitionInfo, PageTransitionFrame,
    PageTransitionState, PageTransitionTransform, SKELETON_ACTIVE_DUTY,
    SKELETON_DEFAULT_WAVE_SPAN_PX, SKELETON_PERIOD, SKELETON_SHIMMER, SKELETON_SHIMMER_BAND_PX,
    SKELETON_SHIMMER_EXPONENT, SPINNER_PERIOD, SkeletonBlockSpec, SkeletonColumnSpec,
    SkeletonContract, SkeletonDerivable, SkeletonDesc, SkeletonPreset, SkeletonState,
    SkeletonViewport, SpinnerDesc, SpinnerState, StylePatch, TransitionMode, WidgetStyleDefaults,
    WidgetStyleKind, infer_horizontal_transition, infer_navigation_transition,
    infer_vertical_transition,
};

#[must_use]
pub fn win11_breadcrumb_segment_key(header_key: impl KeyDiscriminator, index: usize) -> u64 {
    mix_key(
        header_key.into_u64(),
        0xb2ea_dc20_0000_0000u64 ^ (index as u64),
    )
}

pub use appearance::{
    AppearanceCaps, AppearanceDiff, AppearanceIntent, BackdropChannel, WindowAppearance,
    apply_appearance_diff_to_platform, apply_appearance_diff_to_window, backdrop_channel_request,
    dwm_material_to_platform,
};
pub use assets::StaticSdrPreviewSlot;
pub use assets::{
    AssetHub, AssetResidency, ExternalTextureHandle, ExternalTextureOp, ExternalTextureState,
    ManagedExternalTextureOp, TextureBlurRequest,
};
pub use backdrop::{
    MICA_READY_EVENT_ID, MicaBackdrop, WindowBackdropController, fallback_reason_zh,
    is_mica_ready_event, material_name_zh, plan_summary_zh,
};
pub use bc7_assets::{Bc7GpuOp, CompressedAssetState, DEFAULT_BC7_VRAM_BUDGET_BYTES};
pub use camera_sync::{
    CameraSyncGroup, CameraSyncMode, DEFAULT_MAX_SYNC_ZOOM, DEFAULT_MIN_SYNC_ZOOM,
    DEFAULT_PRIMARY_SYNC_GROUP, MultiSyncGroupRouter, OrthoDualSourceProjection,
    PresentationSyncChange, StageCameraInput, SyncBroadcastOutcome, SyncFilterMask,
    SyncGroupConfig, SyncScaleSpace, SyncedPaneCamera, SyncedViewportState, clamp_sync_zoom,
    compute_ortho_dual_source_uv, is_reserved_global_alt_shortcut, resolve_keyboard_targets,
    resolve_wheel_target,
};
pub use canvas_camera::{
    ABSOLUTE_MIN_ZOOM, CanvasCamera2D, DEFAULT_MIN_ZOOM, MIDDLE_DOUBLE_CLICK_MAX_DIST_PX,
    MIDDLE_DOUBLE_CLICK_MS, MIDDLE_ROTATE_SHIFT_STEP_DEG, MIDDLE_ROTATE_SNAP_STEP_DEG,
    MIDDLE_ROTATE_SNAP_TOLERANCE_DEG, MiddleRotateSessionState, ROTATE_ANIM_DURATION_SECS,
    ROTATE_STEP_DEG, RotationSnapResult, SyncAngleTransition, SyncViewportTransition,
    TransitionCoordMode, VIEWPORT_TRANSITION_DURATION_SECS, ViewportCamera2D,
    apply_ortho_view_inverse, apply_ortho_view_matrix, compute_dynamic_min_zoom,
    compute_rotated_fit_zoom, compute_rotation_snap, compute_step_snap_rotation,
    format_zoom_percent, format_zoom_percent_value, is_right_angle_multiple, normalize_angle_360,
    rotated_bounding_size, shortest_angle_delta_deg,
};
pub use capability::{
    APP_ALIAS_NAMESPACE, CapabilityError, CapabilityExposure, CapabilityFilter, CapabilityHandler,
    CapabilityProvider, CapabilityRegistry, CapabilityResult, CapabilityRisk, CapabilitySpec,
    ExecutionMode, InvocationActor, InvocationContext, capability_namespace, capability_verb,
    is_app_alias_name, is_valid_capability_name, is_valid_segment, normalize_legacy_command_name,
    to_mcp_tool_name, try_to_mcp_tool_name, validate_capability_name,
};
pub use clock::{ClockAdvanceReport, ClockMode, TestClock, VIRTUAL_FRAME_DT_SECS};
#[cfg(feature = "control-plane")]
pub use control_plane::{GatewayExtensionCallback, InspectDiagnostic};
pub use control_plane_types::{
    CommandRisk, ControlCommandSpec, ControlPlanePolicy, ControlPlaneTransport, CustomControlInfo,
};
pub use crash::{
    CrashBreadcrumb, CrashBreadcrumbRing, CrashRecord, CrashRecordStore, CrashReportCallback,
    CrashReportConfig, CrashSource, DEFAULT_GPU_RECOVERY_MAX_FAILURES,
    DEFAULT_GPU_RECOVERY_WINDOW_SECS, ExitClassification, ExternalCrashProvider,
    FLIGHT_FFI_CALLBACK_CAP, FLIGHT_GPU_ADAPTER_CAP, FLIGHT_GPU_BACKEND_CAP, FLIGHT_RECORDER_MAGIC,
    FLIGHT_RECORDER_VERSION, FRAME_FLIGHT_SNAPSHOT_BYTES, FlightFramePhase, FrameFlightRecorder,
    FrameFlightSnapshot, GLOBAL_FLIGHT_RECORDER, GpuRecoveryBreaker, HostBreadcrumbExport,
    MAX_CRASH_BREADCRUMBS, MainThreadWatchdog, PanicReport, RuntimeFaultCallback,
    RuntimeFaultConfig, RuntimeFaultKind, RuntimeFaultReport, RuntimeMetadata,
    STATUS_CONTROL_C_EXIT, build_gpu_runtime_metadata, capture_flight_snapshot, classify_exit,
    clear_breadcrumbs, export_breadcrumbs_for_host, flight_recorder,
    install_ffi_panic_flight_observer, install_panic_hook, install_runtime_fault_handler,
    is_headless_or_ci_env, recent_breadcrumbs, record_breadcrumb, report_runtime_fault,
    runtime_metadata, set_runtime_metadata,
};
pub use floating_host::{
    DEFAULT_DRAG_PROXY_CURSOR_OFFSET, DragProxyGhostState, FloatingHost, FloatingHostState,
    FloatingWindowSpec, compute_drag_proxy_rect, effective_policy,
};
pub use form::{FormBindingStore, FormMutator, WidgetValue};
pub use gesture::{
    DEFAULT_GESTURE_LEASE_TIMEOUT_MS, DockCandidateSnapshot, DragDiagnosticsSnapshot,
    DragModifiersSnapshot, DragWindowSummary, DropNegotiationSnapshot, GestureCancelReason,
    GestureLeaseState, GestureLeaseVerdict, GesturePointerButton, SemanticAnchor,
    SemanticAnchorTarget, StagedGestureAction, parse_gesture_key, resolve_anchor_point,
    resolve_outside_window_point,
};
pub use gesture_session::{
    GesturePhase, GestureSession, GestureSessionError, GestureSessionManager, GestureStepOutcome,
    GestureTermination,
};
pub use guest_bridge::GuestAppAdapter;
pub use host_capabilities::{HostCapabilities, HostProfile};
pub use i18n::{
    AUTO_LOCALE_TAG, I18nBundle, LayoutDirection, Locale, LocalizedText, format_number,
    global_locale, is_rtl_tag, normalize_bcp47_tag, set_global_locale,
};
pub use input_arbiter::{InputArbiter, PointerArbitrationDecision, build_key_routing_snapshot};
pub use inspector::{EventTrace, Inspector, InspectorNode, InspectorScene};
pub use key_scope::KeyScope;
pub use keyboard_dispatch::{
    ActivationDecision, ActivationKey, IntentHostKind, KeyCaptureMatch, KeyCaptureTarget,
    MountedWidgetRoute, PressedKeySession, RovingFollowDecision,
};
pub use launch::{
    LaunchMode, LaunchOptions, app_args, is_headless_requested, launch_options,
    strip_framework_args,
};
pub use layer_transition::{
    CrossFadeLayer, DEFAULT_CROSS_FADE_DURATION, DEFAULT_MIN_VISIBLE_OPACITY, LayerCrossFadeState,
    OpacityEasing, OpacityTransitionConfig,
};
pub use layout_transition::{
    LayoutTransitionConfig, ListConfig, ListLayout, OverlayFlipOptions, OverlayFlipWave,
};
pub use local_hover::LocalHoverState;
pub use multi_window::{
    BeforeGpuRecoveryHook, BeforeRenderContextHook, BeforeRenderHook, DragProxyCompositePayload,
    GhostPurpose, MultiWindowConfig, MultiWindowCoordinator, MultiWindowFactory,
    PendingShieldLiveSync, WindowAcquireStrategy, WindowContext, WindowCreatedHook, WindowGeometry,
    WindowLaunchToken, run_multi_window_with_config, run_multi_window_with_host,
    run_multi_window_with_host_config,
};
pub use overlay_manager::OverlayManager;
pub use panel_stack::{
    PANEL_STACK_EDGE_AUTOSCROLL_MARGIN_DP, PANEL_STACK_SIDEBAR_GAP, PanelBodySlotHeight,
    PanelLayoutInput, PanelStackBuilder, PanelStackConfig, PanelStackContextMenuCallback,
    PanelStackHostMenuActionCallback, PanelStackLayoutPlan, PanelStackOverflowPolicy,
    PanelStackResizeDrag, PanelStackResizeOp, PanelStackRuntimeState,
    compute_panel_stack_ghost_bar_rect, compute_panel_stack_insertion_line_rect,
    compute_panel_stack_layout, compute_panel_stack_layout_with_policy, panel_stack_body_inner_key,
    panel_stack_body_slot_key, panel_stack_context_menu_key, panel_stack_ghost_overlay_key,
    panel_stack_header_chevron_key, panel_stack_header_main_key, panel_stack_header_row_key,
    panel_stack_header_trailing_key, panel_stack_insertion_line_key, panel_stack_item_key,
    panel_stack_live_region_key, panel_stack_scroll_key, panel_stack_splitter_key,
};
pub use performance::{
    DISPLAY_THROTTLE_MS, DroppedFrameSpike, FrameTelemetryInput, IDLE_WAKE_THRESHOLD_MS,
    MANAGED_PERF_MONITOR_KEY, MAX_RECORDING_SAMPLES, MAX_RECORDING_SPIKES,
    PERF_MONITOR_FOCUS_SCOPE_ID, PerformanceBaselineSample, PerformanceCollector,
    PerformanceDiffReport, PerformanceMetricDelta, PerformanceRecordingSummary, TelemetryConsumer,
    TelemetryConsumers, TelemetryMode, compute_performance_diff, is_perf_monitor_focus_id,
    is_perf_monitor_key,
};
pub use persistence::{
    AxisDesiredSize, DEFAULT_SCROLL_RESTORE_TIMEOUT_MS, LogicalScrollRestoreTicket,
    PERSISTED_UI_STATE_SCHEMA_VERSION, PersistedPopupSize, PersistedScrollEntry,
    PersistedUiStateSnapshot, ScrollPersistenceManager, ScrollRestoreTicket,
    clamp_popup_size_to_bounds, sanitize_persisted_reorder_layout,
};
pub use persistence::{PersistedPanelStackState, sanitize_persisted_panel_stack_state};
pub use render_capture_store::{
    ActiveCapturePlan, CaptureArmOutcome, CaptureEntrySummary, CaptureStatePhase,
    DEFAULT_CAPTURE_TIMEOUT_MS, DEFAULT_TTL_SECS, MAX_BYTES as RENDER_CAPTURE_MAX_BYTES,
    MAX_CAPTURE_TIMEOUT_MS, MAX_CAPTURES as RENDER_CAPTURE_MAX_CAPTURES, READBACK_POLL_INTERVAL_MS,
    RenderCaptureError, RenderCaptureRequest, RenderCaptureStore, StoredRenderCapture,
    WindowRenderability, default_private_capture_dir, default_private_vram_export_dir,
    is_include_devtools_allowed,
};
pub use resizable_popup::{
    ActivePopupResizeDrag, DEFAULT_RESIZABLE_BREATHING_ROOM, DEFAULT_RESIZABLE_MIN_SIZE,
    DEFAULT_RESIZE_CORNER_SIZE_DP, DEFAULT_RESIZE_EDGE_THICKNESS_DP, PopupMaxSizePolicy,
    PopupResizeCommit, PopupResizeReset, PopupResizeSession, ResizableSpec, ResizeBehaviorMode,
    ResizeEdges, ResizeHandle, ResolvedResizeBounds, compute_handle_rects, compute_resized_size,
};
pub use resource::{
    ActiveLeaseInfo, ByteBudgetLru, IdleReclaimCallback, InterruptCallback, OperationSilenceGuard,
    ResourceKey, ResourceLease, ResourceOwnerPriority, ResourceOwnerSpec, ResourceRegistry,
};
pub use router::{RouteEntry, RouterStack, TransitionDirection};
pub use scale_osd::{
    MANAGED_SCALE_OSD_KEY, SCALE_OSD_FADE_IN_MS, SCALE_OSD_FADE_OUT_MS, ScaleOsdButton,
    ScaleOsdConfig, ScaleOsdFrame, is_managed_scale_osd_key,
};
pub use scene_upload::{
    collect_backdrops, collect_backdrops_for_theme, scene_upload, scene_upload_with_canvas_camera,
    sync_scene_compare_diff_params, sync_scene_inspector_params,
};
pub use scheduler::{AppWaker, TimerQueue, TimerRequest, TimerToken};
pub use settings::{
    ContentSection, ReorderableItemMeta, ReorderableSettingsCardGroup, SectionDensity,
    SectionStack, SettingsCard, SettingsCardDensity, SettingsCardGroup, SettingsCardIconPolicy,
    SettingsExpandableListItem, SettingsExpanderBody, SettingsHeroHeader, SettingsIconSlot,
    SettingsIconSlotWidget, SettingsListItemCard, SettingsListToolbar, SettingsPage,
    SettingsSection, SettingsUpdateHero, format_settings_metadata, overflow_menu_item_key,
    overflow_menu_popup_key, reduce_reorderable_list_event, select_option_key, select_popup_key,
};
pub use snapshot_cache_pool::{
    ActiveCaptureInput, ActivePreviewCaptureConfig, ActivePreviewCaptureScheduler,
    ActivePreviewCaptureTarget, CaptureScheduleDecision, CaptureSkipReason,
    DEFAULT_ACTIVE_HOVER_OR_PLAYBACK_MIN_INTERVAL_MS, DEFAULT_ACTIVE_STABLE_DELAY_MS,
    DEFAULT_DIRTY_CAPTURE_MIN_INTERVAL_MS, DEFAULT_SNAPSHOT_POOL_MAX_BYTES,
    MAX_SNAPSHOT_POOL_SLOTS, MemoryPressureBudgetCallback, PostFrameRoiCaptureTicket,
    PreviewCaptureGate, ResolvedPreviewTexture, ResolvedSnapshotHandle, SNAPSHOT_BYTES_PER_PIXEL,
    SnapshotCacheHit, SnapshotCacheKey, SnapshotCachePool, SnapshotCachePoolConfig,
    SnapshotCachePoolStats, SnapshotEntryStatus, SnapshotEnvironment, SnapshotInsertOutcome,
    WindowSnapshotPoolBinding, WindowSnapshotSyncReport, dpi_scale_to_bucket,
    resolve_tab_preview_media, viewport_to_bucket,
};
pub use startup_trace::{
    ARG_EXIT_AFTER_FIRST_PRESENT, ARG_STARTUP_TRACE, ENV_EXIT_AFTER_FIRST_PRESENT,
    ENV_STARTUP_TRACE, StartupClock, StartupMilestone, StartupTrace, StartupTraceConfig,
    StartupTraceReport, SystemStartupClock, linux_process_elapsed_duration,
    parse_linux_proc_stat_starttime_ticks, parse_linux_proc_uptime_secs,
    parse_startup_trace_config_from, query_os_process_start_offset, strip_startup_trace_args,
    windows_filetime_elapsed_duration,
};
pub use startup_warmup::{
    WINDOWED_DEVICE_EXTENSIONS, WindowedStartupWarmup, default_windowed_gpu_config,
    prepare_startup_warmup, prepare_startup_warmup_with_trace,
};
pub use state_store::{LifecycleChanges, LifecycleEvent, WidgetStateStore};
pub use telemetry::{
    AllocatorStatsProvider, AllocatorStatsSnapshot, DEFAULT_RAM_SAMPLE_INTERVAL,
    DEFAULT_RAM_SAMPLE_INTERVAL_MS, DEFAULT_TELEMETRY_SAMPLE_INTERVAL, FrameworkRamBreakdown,
    MetricAvailability, ProcessRamSampler, RamLedger, ResourceTelemetryInput,
    ResourceTelemetrySampler, ResourceTelemetrySnapshot, VramLedgerSnapshot, collect_ram_ledger,
    sample_process_ram,
};
pub use testing::{
    HeadlessTestHarness, InteractionDriver, KeyboardA11yHarness, OverlayAuditKind,
    OverlayAuditViolation, OverlayStackAudit, audit_overlay_stack,
};
#[cfg(feature = "offscreen")]
pub use testing::{OffscreenInitError, OffscreenTestHarness, RgbaImage};
pub use theme_driver::{
    ThemeSnapshotKey, ThemeSyncOutcome, ThemeTransitionDriver, make_theme_snapshot_key,
};
pub use theme_persistence::{
    DEFAULT_THEME_SAVE_DEBOUNCE_MS, DIAG_THEME_PERSISTENCE_CORRUPT_QUARANTINED,
    DIAG_THEME_PERSISTENCE_IO_ERROR, DIAG_THEME_PERSISTENCE_NOT_FOUND, ThemeLoadOutcome,
    ThemeLoadStatus, ThemePersistenceBridge, ThemePersistenceError, ThemeSaveReport,
    write_theme_json_atomic,
};
pub use tile_assets::{
    DEFAULT_TILE_ATLAS_VRAM_BUDGET_BYTES, DEFAULT_TILE_GPU_BLIT_BUDGET_PER_FRAME,
    DEFAULT_TILE_UPLOAD_BUDGET_PER_FRAME, ResolvedTile, TileAtlasEntryState, TileAtlasHandle,
    TileAtlasOp, TileAtlasPool, TileUploadBudgetThrottler, fill_tile_cell_rgba8,
    fill_tile_cell_with_halo_rgba8,
};
pub use tray::{
    DEFAULT_CUSTOM_MENU_TIMEOUT_MS, ManagedTrayHost, TrayCustomMenuHost,
    TrayCustomMenuPresentResult, TrayCustomMenuRequest, TrayMappedMenu, TrayMenuAnchor,
    TrayMenuClaimState, TrayMenuDispatchKind, TrayMenuPresentationOutcome,
    TrayMenuPresentationPolicy, TrayMenuRenderFrame, TrayMenuRequestId, build_tray_menu_tree,
    compute_tray_menu_popup_rect,
};
pub use tray_menu_host::{TrayRescueAction, build_standard_rescue_tray_menu};
pub use ui_state_scope::{PanelStackStore, PopupSizeStore, ReorderLayoutStore, UiStateScope};
pub use unbound_abi::{Edges, FillColor, NodeCursorIcon};
pub use unbound_anim::{
    ENTER_INITIAL_SCALE, EXIT_TARGET_SCALE, ExitingLayoutItem, LayoutEnterHint, LayoutItemSnapshot,
    LayoutItemTransform, LayoutTransitionAxis, LayoutTransitionKind, LayoutTransitionOptions,
    LayoutTransitionState, LayoutTransitionStepResult, MAX_ANIMATED_ITEMS, MAX_STAGGER_SECS,
    OFFSCREEN_SLIDE_DISTANCE_DP,
};
pub use unbound_devtools::{
    DevToolsEventFilter, DevToolsLayoutSnapshot, DevToolsPerfStats, DevToolsPolicy,
    DevToolsTargetWindow, ForcedPseudoStates, PseudoStateKind,
};
pub use unbound_gpu::ViewportId;
pub use unbound_input::CustomCursorId;
pub use unbound_math::RectAnchor;
#[cfg(feature = "control-plane")]
pub use unbound_settings_core::{McpSection, McpTransportMode};
pub use unbound_widgets::panel_stack::{
    ChevronPlacement, ChevronVisibility, HeaderTrailingVisibility,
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
    CanvasTileDraw, CanvasTileLayerDesc, CanvasTileTexture, CheckerboardDesc,
    DRAG_COMPOSITE_CURSOR_OFFSET, DRAG_COMPOSITE_HUD_GAP_DP, DRAG_COMPOSITE_HUD_MAX_GAP_DP,
    DRAG_COMPOSITE_HUD_MIN_GAP_DP, DRAG_COMPOSITE_SHADOW_PAD_DP, DRAG_COUNT_BADGE_GAP_DP,
    DRAG_COUNT_BADGE_HEIGHT_DP, DRAG_COUNT_BADGE_MAX_DISPLAY, DRAG_COUNT_BADGE_MIN_WIDTH_DP,
    DragCompositeLayout, DragCompositeLayoutConfig, DragCompositePreview, DragCompositeQuadrant,
    DragCompositeWidget, DragCountBadgeLayout, DragFeedbackHudLayout, DragFeedbackHudSpec,
    DragFeedbackHudWidget, DragHudPlacement, DragHudTokens, DragHudTone, DragPreviewSource,
    Draw2dColor, Draw2dCommand, Draw2dListDesc, ExternalDropHint, GradientDirection,
    GradientSurfaceDesc, TiledImageDesc, TilingBasis, TilingMode, TilingRange,
    build_drag_hud_layout, emit_canvas_tile_layer_in_layer, emit_checkerboard, emit_drag_composite,
    emit_drag_feedback_hud, emit_drag_feedback_hud_with_text, emit_draw_list,
    emit_draw_list_in_layer, emit_draw_list_in_layer_with_text, emit_draw_list_with_text,
    emit_gradient_surface, emit_tiled_image, format_drag_count_badge, position_drag_hud_rect,
    triangulate_polygon,
};
pub use unbound_widgets::{
    CpuStageTiming, CustomMetric, GpuStageTiming, PerfMetricSection, PerfSeverity,
    PerfStatusBarAction, PerfStatusBarItemDesc, PerfStatusBarItemState, PerfStatusBarStyle,
    PerfStatusLabels, PerfStatusNoisePolicy, PerformanceChartMetric, PerformanceFrameSample,
    PerformanceMonitorAction, PerformanceMonitorCorner, PerformanceMonitorDesc,
    PerformanceMonitorMode, PerformanceMonitorState, PerformanceSnapshot, ResourceWatermarks,
};
pub use unbound_widgets::{
    LinearOrderNode, LinearOrderOverlay, PersistedReorderLayout, ReorderLayoutOverlay, ReorderNode,
    SanitizeConfig, UserGroupKind,
};
pub use unbound_workspace::{
    ActiveDragKind, DragConflict, DragEntryKind, DragGatePhase, DragGuardCancelReason,
    DragGuardConfig, DragGuardPhase, DragGuardPreset, DragGuardProfile, DragGuardSession,
    DragGuardVisualState, DragImageData, DragModifiers, DragMoveOutcome, DragPathEntry,
    DragPayload, DragPayloadSummary, DragReleaseOutcome, DragSessionArbitrator, DragSourceGate,
    DragStartSurface, DragTypeId, DropAcceptance, DropCommitGrant, DropCommitVerdict, DropContext,
    DropEffect, DropResponse, DropSafetyClass, DropTarget, DropTargetId, GlobalDragState, HoldGate,
    StandardPayload, TabHoverActivateTimer, TabHoverActivated, TabHoverTarget, VirtualFileDesc,
    negotiate_drop_target, resolve_file_drop_effect,
};
pub use viewport_2d_state::{
    PanConstraint, PixelZoomToggleState, ProgressiveTextureResolve, ProgressiveTextureTransition,
    TextureQualityTier, TextureSource, TextureTransitionEntry, ViewportFitMode, ViewportSnapshot,
};
pub use window_content_overlay::{
    ActiveWindowContentOverlay, OcclusionCullingStats, WINDOW_CONTENT_OVERLAY_Z_BASE,
    WindowContentOverlayDesc, WindowContentOverlayMode, WindowContentOverlayState,
};
pub use window_geometry_debouncer::{DEFAULT_GEOMETRY_DEBOUNCE_MS, WindowGeometryDebouncer};

pub use unbound_widgets::{LayerTierOverflowRecord, RedactionConfig, RedactionMode};

mod context;
mod core_types;
mod runtime;
mod view_builder;

pub use context::AppContext;
pub(crate) use context::millis;
pub use context::motion::resolve_background_picture_path;
pub use core_types::{
    AnimationDemand, AppEvent, AppEventSender, AppKey, DirtyFlags, EdgeAutoScrollLease,
    ErasedUiWidget, ImeUpdate, KeyDiscriminator, LogicalScrollSource, LogicalViewportArea,
    Modifiers, NavigationContentPageConfig, PresentShortCircuitInput, ROOT, ScrollViewConfig,
    TabHitTarget, VirtualViewportConfig, apply_pointer_move_frame_pacing, combine_widget_zoom,
    const_fnv1a_hash, cursor_icon_from_kind, cursor_kind_from_node_icon, mix_key,
    should_short_circuit_identical_present,
};
pub(crate) use core_types::{
    AnimationDemandTracker, CaptureRequest, ControlledAddressBarWidget, DataDragRequest,
    ItemReorderDragRequest, MarqueeDragRequest, ScrollCommand, SharedAppWaker, TabSubHit,
    apply_font_families_to_engine, apply_global_font_scale_to_widget,
    apply_settings_trailing_slot_width, compute_alert_measure_fingerprint,
    compute_rich_text_line_measure_fingerprint, compute_text_measure_fingerprint,
    compute_zoom_measure_fingerprint, default_frame_pacing_telemetry,
    scale_erased_ui_widget_for_font_scale, scale_text_style, sync_navigation_view_reorder_on_mount,
    z_band_for_base,
};
pub(crate) use runtime::{
    ActiveContextMenu, ActiveContextMenuItemMeta, ActiveContextMenuLevel,
    ActiveContextMenuQuickActionMeta, ActiveContextMenuSliderDrag, ActiveContextMenuSliderMeta,
    ActiveFlyoutResizeDrag, AutoScrollMode, AutoScrollSession, BUILTIN_TEXT_CONTEXT_MENU_KEY,
    BlurPrimitiveTarget, BubbleTrace, BuiltinTextContextMenu, MAX_BUBBLE_DEPTH,
    NATIVE_POPUP_ANCHOR_SUPPRESS_WINDOW_SEC, NavSidebarIconWidget, PointerGestureAbsorption,
    RetainedAnimSlot, TitleBarBinding, ViewportPassOp, compute_title_bar_safe_insets,
    context_menu_quick_action_phases, context_menu_row_phases, extract_platform_window_handles,
    live_sub_widget_rect, normalize_monitor_id, push_resolved_widget_output,
    push_resolved_widget_output_with_owner, resolve_menu_item_icons, resolve_quick_action_icons,
    resolve_widget_output_icons, scrollbar_is_hovered, scrollbar_thumb_rect_for,
    scrollbar_track_rect_for,
};
pub use runtime::{
    AppHealthSnapshot, AppRuntime, AppVersionInfo, Application, BeforeRenderContext,
    BuiltinLifecycleCapabilityProvider, CAPABILITY_APP_CAPABILITIES, CAPABILITY_APP_GRACEFUL_EXIT,
    CAPABILITY_APP_HEALTH, CAPABILITY_APP_VERSION, CAPABILITY_PROTOCOL_VERSION,
    CapabilityRegistrar, CloseAction, CpuRedrawTier, CustomViewportFrameEntry,
    DEFAULT_DEFERRED_HIDE_TIMEOUT_MS, DeferredHideState, DeferredHideTarget, DeferredRevealAction,
    DeferredRevealState, DevToolsUndockedFrame, DragProxyContent, EventOutcome, FrameReport,
    GracefulExitDecision, LayoutQuery, Propagation, WindowClosePolicy, WindowCommand,
    WindowResidencyState, build_capabilities_introspection_payload,
    builtin_lifecycle_capability_specs, decide_window_close, is_builtin_lifecycle_capability,
    rasterize_drag_snapshot_composite, resolve_widget_icon, should_exit_windowless,
};
pub use view_builder::{
    ActiveAddressBarOverlay, ActiveSearchBoxOverlay, ActiveSelectPopup, ColumnHeaderBarSpec,
    CommandPaletteSpec, CompareDiffBinding, CompareSecondarySource, ContextMenuSpec,
    CustomLayoutEmitContext, CustomLayoutEmitter, CustomViewportSpec, DagTableRowInput,
    DagTableSpec, ExternalTextureDesc, InlineBadgeStripSpec, PendingWidget, ScrollScopeBeginSpec,
    TextOverflow, TitleBarSlot, TitleBarSlots, TreeViewCollapsingRowSnapshot, TreeViewRowSnapshot,
    TreeViewSkeletonRowSnapshot, TreeViewSpec, ViewBuilder, ViewContext, WidgetSpec,
};
pub(crate) use view_builder::{
    ActiveContentAnimations, DagTableScrollSync, DisabledSelectOptionWidget,
    DynamicSplitSnapshotEntry, ImageEmitCtx, ManagedTooltipState, MemoImpureSnapshot,
    PendingSelectCommit, SelectOptionClickOutcome, TooltipTriggerSource, TreeViewScrollSync,
    build_custom_viewport_spec, container_depth_z_offset, emit_non_tiled_image_widget,
    extract_view_panic_summary, make_blur_darken_primitive, process_texture_blurs,
    raw_transform_to_affine, record_texture_blur_request, resolve_tiling_viewport,
};

#[cfg(test)]
use runtime::build_vram_readback_request_for_resource;
pub use unbound_asset::{
    AtlasPageId, CompressedPixelFormat, CompressedTextureError, CompressedTexturePayload,
    UploadPacingBudget,
};
pub use unbound_gpu::PresentSyncMode;
#[cfg(test)]
use unbound_gpu::data::{GpuPayload, GpuPrimitiveInstance, PrimType};
pub use unbound_gpu::device::{
    CompressedTextureBackend, CompressedTextureCapabilities, GpuVramTelemetry,
};
pub use unbound_gpu::{
    COMPARE_FLAG_WIPE_CLIP_RECT, CompareColorMap, CompareDiffOp, CompareDiffParams, CompareMode,
    ExternalTextureAddressMode, ExternalTextureFilter, ExternalTextureFormat, GpuCompareDiffParams,
    HdrAlphaMode, HdrChannelMode, HdrDiagnosticsConfig, HdrInspectorParams, HdrNormalMode,
    HdrToneMapOp, IMAGE_FLAG_COMPARE_DIFF, IMAGE_FLAG_TRANSPARENT_BORDER,
    ManagedExternalTextureDesc, TextureAddressMode, evaluate_compare_texels,
    evaluate_compare_texels_in_viewport, evaluate_compare_texels_in_viewport_scaled,
};
pub use unbound_input::commands::builtin_contexts;
pub use unbound_input::{
    CursorKind, F6Result, FocusCause, FocusChanged, FocusId, FocusNode, FocusScope, FocusTrapLevel,
    FocusVisualPolicy, FocusVisualState, KeyChord, NavAction, NavOutcome, NavState, NavTopology,
    PointerButton, PointerEvent, RoutingPlan, RovingKey, RovingPolicy, ScopeId, TabNavigationMode,
    TextInputMode, TreeNavContext, TreeNavOp, VirtualCollectionKind, builtin_commands,
    derive_focus_id, derive_item_id, derive_scope_id, step_nav, step_nav_with_custom,
};
pub use unbound_platform::{
    FramePacingConfig, FrameRateCap, HostMemoryTelemetry, InteractiveFrameRateCap, MemoryClipboard,
    PlatformKey, WindowBackdropMaterial,
};
pub use unbound_workspace::{
    LiveDockIndicator, LiveTabDragAction, LiveTabDragPhase, LiveTabDragStartParams, LiveWindowEntry,
};
pub use window_runner::{
    ViewportPassFactory, WindowedRunOptions, run_windowed_with_host, run_windowed_with_options,
    run_windowed_with_options_and_launch,
};
pub use workspace_delegate::{
    DelegateCloneProvider, TabAddMenuContext, WorkspaceContentRenderContext, WorkspaceDelegate,
    WorkspaceMenuAction, WorkspaceTabMeta,
};
pub use workspace_drag::{
    DEFAULT_WATCHDOG_INTERVAL_MS, DragCancelReason, DragDpiConverter, FocusSwitchTarget,
    TitleBarDragAction, WatchdogTickInput, WatchdogVerdict, WorkspaceDragCoordinator,
    WorkspaceDragModifiers, WorkspaceWindowDescriptor,
};
pub use workspace_shell::{
    MultiWindowTitleBarDragMode, WORKSPACE_SHELL_BASE_KEY, WorkspaceShellConfig,
    WorkspaceWindowShell, compute_maximized_drag_restore, resolve_title_bar_drag_mode,
};
#[cfg(test)]
mod a11y_tests;
#[cfg(test)]
mod tests;
