//! 平台层。
//!
//! 所有与 Windows 帧呈现相关的平台逻辑均集中于此：
//!
//! * **实时缩放。** 拖拽窗口边缘会产生大量尺寸消息。交换链**立即**跟随
//!   窗口尺寸：每次上报的新尺寸都会被立即提交，从而按新分辨率绘制帧，
//!   合成器无需拉伸上一帧。对于偏好减少重建次数的宿主，仍保留了延迟模式。
//!   参见 [`resize::ResizeTracker`]。
//! * **无撕裂、最低延迟呈现。** `VK_EXT_swapchain_maintenance1` 提供
//!   `FIFO_LATEST_READY`，而 `VK_KHR_present_wait` 允许 CPU 阻塞直至图像
//!   真正扫描输出，从而将输入到光子延迟控制在单帧之内。
//!   参见 [`pacing::PresentWaitPolicy`]。
//! * **实测延迟。** [`latency::LatencyTracker`] 对输入与呈现打时间戳，
//!   以实测验证 8.3 ms 红线而非凭空假设。
//!
//! 本 crate 拆分为**策略层**（纯逻辑，完整单元测试）与**原生 Win32 后端层**，
//! 从而使核心行为可在无显示器的机器上完成测试。

#![forbid(unsafe_op_in_unsafe_fn)]

pub mod a11y_bridge;
pub mod a11y_linux;
pub mod a11y_platform;
pub mod a11y_win32;
pub mod backend;
pub mod child_window_host;
pub mod clipboard;
pub mod content_shield;
pub mod crash_guard;
pub mod custom_cursor;
pub mod dialogs;
pub mod drag_bridge;
pub mod floating;
pub mod global_input;
pub mod headroom;
pub mod heartbeat;
pub mod latency;
pub mod linux_backend;
#[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
pub mod linux_dbus;
pub mod linux_dnd;
pub mod linux_session_logic;
pub mod monitor_topology;
pub mod native_window;
pub mod ole_drag;
pub mod overlay_host;
pub mod pacing;
pub mod popup_host;
pub mod portal_logic;
pub mod reduced_motion;
pub mod resize;
pub mod screen_capture;
pub mod stdio_capture;
pub mod system_accent;
pub mod system_date_time;
pub mod system_locale;
pub mod telemetry;
pub mod tray;
#[cfg(windows)]
pub mod uia_win32;
pub mod virtual_dnd;
pub mod virtual_file;
pub mod wallpaper_watch;
#[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
pub mod wayland_backend;
pub mod wayland_logic;
pub mod win32_backend;
pub mod win32_frame;
pub mod win32_icon;
pub mod win32_window;
pub mod window;
pub mod windows;
pub mod windows_build;
#[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
pub mod x11_backend;
pub mod z_order;

pub use a11y_bridge::{A11yBridge, A11yRequest, A11yTransport, action_request};
pub use a11y_linux::{A11yWindowBounds, LinuxA11y};
pub use a11y_platform::PlatformA11y;
pub use a11y_win32::Win32A11y;
pub use backend::{
    Flow, PlatformApp, PlatformWindow, WIN32_PBT_APMRESUMEAUTOMATIC, WIN32_PBT_APMRESUMECRITICAL,
    WIN32_PBT_APMRESUMESUSPEND, WIN32_PBT_APMSUSPEND, WIN32_SIZE_MAXIMIZED, WIN32_SIZE_MINIMIZED,
    WIN32_SIZE_RESTORED, WIN32_WTS_CONSOLE_DISCONNECT, WIN32_WTS_REMOTE_DISCONNECT,
    WIN32_WTS_SESSION_LOCK, WIN32_WTS_SESSION_LOGOFF, WIN32_WTS_SESSION_UNLOCK,
    Win32NcMinButtonAction, Win32SizeTransition, apply_content_shield_live_sync,
    apply_floating_live_sync, classify_power_broadcast, classify_wts_session_change,
    enqueue_win32_size_event, is_alt_space_sys_command, resolve_win32_nc_min_button_action,
    should_check_locale_format_for_message, should_enable_window_a11y, should_register_file_drop,
    should_suppress_mouse_leave, should_swallow_sys_command, should_swallow_sys_key_up,
    update_cached_date_time_format,
};
pub use child_window_host::{
    ActiveChildSnapshot, AirspaceCoordinationPlan, AirspaceSyncAction, ChildAirspaceCoordinator,
    ChildAirspacePolicy, ChildFocusYieldState, ChildWindowConfig, ChildWindowHost, ChildWindowId,
    ChildWindowOps, ChildWindowRect, FocusOwner, FocusYieldTransition, MainWindowMessageKind,
    MessageDisposition, MockChildWindowEvent, MockChildWindowOps, PlatformChildWindowOps,
    SafeAreaInsets, SharedMockChildWindowOps, child_window_style_bits, classify_win32_message_kind,
    clip_rect_to_safe_area, is_win32_ime_message, is_win32_keyboard_message,
    logical_rect_to_physical, raise_native_popup_topmost, should_yield_parent_message_to_child,
};
pub use clipboard::{
    ClipboardError, ClipboardFileDropEffect, ClipboardPasteCallback, ClipboardPasteCompletedEvent,
    ClipboardProvider, GNOME_COPIED_FILES_MIME, IMAGE_PNG_MIME, KDE_CUT_SELECTION_MIME,
    MAX_CLIPBOARD_BYTES, MAX_CLIPBOARD_IMAGE_DIMENSION, MemoryClipboard,
    OPEN_CLIPBOARD_MAX_ATTEMPTS, OPEN_CLIPBOARD_RETRY_BACKOFF, SystemClipboard,
    build_canonical_cf_hdrop_payload, decode_dib_to_rgba, decode_gnome_copied_files,
    decode_kde_cut_selection, decode_linux_clipboard_files, decode_png_to_rgba,
    encode_gnome_copied_files, encode_kde_cut_selection, encode_rgba_to_bottom_up_dib,
    encode_rgba_to_png, has_win32_extended_path_prefix, is_headless_clipboard_loopback_enabled,
    normalize_win32_cf_hdrop_path, register_clipboard_paste_completed_callback,
    set_headless_clipboard_injected_error, set_headless_clipboard_loopback,
};
pub use content_shield::{
    ContentShieldSyncDecision, ContentShieldTrigger, DEFAULT_ICONIC_LIVE_PREVIEW_SIZE,
    DwmCloakState, IconicPlaceholderBitmap, IconicPlaceholderCache, IconicPlaceholderEmblem,
    IconicPlaceholderSpec, MAX_ICONIC_BITMAP_DIMENSION, MAX_ICONIC_CACHE_ENTRIES,
    PendingShieldLiveSync, WIN32_DWM_CLOAKED_APP, WIN32_DWM_CLOAKED_INHERITED,
    WIN32_DWM_CLOAKED_SHELL, WIN32_WM_DWMSENDICONICLIVEPREVIEWBITMAP,
    WIN32_WM_DWMSENDICONICTHUMBNAIL, WindowContentShieldControl, WindowContentShieldPolicy,
    clamp_iconic_bitmap_size, decode_dwm_iconic_thumbnail_max_size,
    evaluate_content_shield_trigger, invalidate_window_iconic_bitmaps,
    is_dwm_cloak_occluding_target, query_window_dwm_cloak_state, render_iconic_placeholder_bgra,
    set_window_dwm_cloaked, set_window_iconic_representation,
};
pub use crash_guard::{
    CrashContextSnapshot, CrashDiagnosticSummaryFn, CrashGuardConfig, CrashGuardStatus,
    CrashNotifyFn, CrashReentrancyGate, CrashSignalSource, DEFAULT_DUMP_THREAD_STACK_BYTES,
    DEFAULT_THREAD_STACK_GUARANTEE_BYTES, EXCEPTION_ACCESS_VIOLATION, EXCEPTION_HEAP_CORRUPTION,
    EXCEPTION_ILLEGAL_INSTRUCTION, EXCEPTION_INT_DIVIDE_BY_ZERO, EXCEPTION_STACK_OVERFLOW,
    FatalExceptionKind, FfiPanicObserver, FfiPanicReport, PendingFfiPanic,
    STATUS_STACK_BUFFER_OVERRUN, classify_fatal_exception, crash_guard_status,
    ensure_default_thread_stack_guarantee, ensure_thread_stack_guarantee, exception_code_name,
    extract_panic_message, ffi_panic_count, format_dump_filename_utf16,
    format_linux_crash_filename_utf8, format_linux_crash_report_utf8, guard_ffi_callback,
    has_pending_ffi_panic, install_crash_guard, is_fatal_hardware_exception, last_crash_snapshot,
    posix_signal_name, propagate_pending_ffi_panic, set_crash_diagnostic_writer,
    set_ffi_panic_observer, take_pending_ffi_panic,
};
pub use custom_cursor::{
    CustomCursorBitmap, CustomCursorRegistry, DEFAULT_ROTATED_CURSOR_LOGICAL_SIZE,
    MAX_CUSTOM_CURSOR_SIZE, MAX_CUSTOM_CURSORS, QuantizedRotatedCursorCache,
    ROTATED_CURSOR_ANGLE_BUCKETS, is_custom_cursor_pinned, lookup_custom_cursor_bitmap,
    pin_custom_cursor, rasterize_rotated_cursor_bitmap, register_custom_cursor,
    register_pinned_custom_cursor, unpin_custom_cursor, unregister_custom_cursor,
};
pub use dialogs::{
    FileDialogConfig, open_file, open_file_async, open_files, open_files_async, pick_folder,
    pick_folder_async, pick_folders, pick_folders_async, save_file, save_file_async,
    set_mock_dialog_path, set_mock_dialog_paths, show_native_crash_dialog,
};
#[cfg(windows)]
pub use drag_bridge::create_inbound_ole_drop_target;
pub use drag_bridge::{
    CF_DIB_FORMAT, CF_DIBV5_FORMAT, CF_HDROP_FORMAT, CF_UNICODETEXT_FORMAT,
    CFSTR_FILECONTENTS_FORMAT_NAME, CFSTR_FILEDESCRIPTORW_FORMAT_NAME,
    CFSTR_LOGICALPERFORMEDDROPEFFECT_FORMAT_NAME, CFSTR_PERFORMEDDROPEFFECT_FORMAT_NAME,
    CFSTR_PREFERREDDROPEFFECT_FORMAT_NAME, DropEffect, DropEffectMask,
    ELEVATED_HOVER_POLL_INTERVAL, EXTERNAL_DRAG_PROBE_INTERVAL, ElevatedDropHoverPoller,
    ElevatedHoverPollGate, ElevatedHoverSample, ElevatedHoverTransition, ExternalDragContext,
    ExternalDragFeedback, ExternalDropPolicy, ExternalDropRejectReason, InProcessDragDropResult,
    InProcessDragRoute, InProcessFileDragSession, InboundDragEvent, InboundDragPhase,
    InboundDropNegotiator, InboundDropStrategy, MK_RBUTTON_BIT, NativePlatformDragProbe,
    PNG_CLIPBOARD_FORMAT_NAME, PlatformDragCategory, PlatformDragInterrupt,
    PlatformDragInterruptAction, PlatformDragPayload, PlatformDragProbe, PlatformImagePayload,
    PlatformVirtualFileDescriptor, ProcessElevationLevel, ProcessIntegrityLevel,
    TargetDropCapabilities, UNIFORM_RESOURCE_LOCATOR_W_FORMAT_NAME, VIRTUAL_EXTERNAL_OCCLUDER_HWND,
    VIRTUAL_EXTERNAL_OCCLUDER_PID, VirtualExternalDropEvent, VirtualExternalTarget,
    VirtualPlatformDnD, WM_COPYGLOBALDATA, classify_external_drag_feedback,
    clear_inbound_drop_negotiator, current_process_elevation, current_process_integrity,
    decode_cf_unicodetext, decode_uniform_resource_locator_w, effective_allowed_drop_effects,
    encode_cf_unicodetext, encode_uniform_resource_locator_w, evaluate_drag_interrupt,
    extract_platform_image_from_bytes, extract_url_with_text_fallback, is_any_path_in_temp_dir,
    is_path_in_temp_dir, is_path_under_dir_lexical, looks_like_url, lookup_inbound_drop_negotiator,
    modifiers_from_ole_key_state, negotiate_drop_effect, negotiate_ole_effect_mask,
    physical_client_to_logical, probe_external_drag_feedback, register_inbound_drop_negotiator,
    sample_elevated_drag_hover, screen_physical_to_client_logical, select_inbound_drop_strategy,
    should_dedup_drag_hover, virtual_desktop_hit_to_client_logical,
};
pub use floating::{
    EdgeSnapResult, FloatingLiveSync, FloatingPlacementStrategy, FloatingWindowCapabilities,
    FloatingWindowPolicy, FullscreenStateMachine, MonitorBounds, MonitorWorkArea,
    RelativeMonitorAnchor, SnapEdge, WIN32_WS_EX_LAYERED, WIN32_WS_EX_NOACTIVATE,
    WIN32_WS_EX_TOOLWINDOW, WIN32_WS_EX_TOPMOST, WIN32_WS_EX_TRANSPARENT, Win32FullscreenRestore,
    Win32FullscreenSnapshot, Win32FullscreenTransition, WindowRole, all_monitors,
    clamp_rect_to_work_area, enumerate_monitors, monitor_for_logical_point,
    monitor_for_logical_point_in, monitor_for_physical_point, monitor_for_physical_point_in,
    place_anchor_rect_avoid, place_cursor_monitor_avoid, resolve_floating_placement,
    restore_from_relative_anchor, solve_edge_snap, win32_click_through_ex_style,
    work_area_for_point,
};
pub use global_input::{
    DEFAULT_KEY_HOLD_WATCHDOG_INTERVAL, DEFAULT_MAX_STALE_PACKETS, DEFAULT_WRAP_TOLERANCE_PX,
    GlobalPointerTracker, KeyHoldWatchdog, KeyHoldWatchdogHandle, KeyReleaseReason, PhysicalKey,
    PointerDelta, PointerWrapFilter, RawPointerSample, WIN32_LLMHF_INJECTED, is_key_physical_down,
    logical_to_physical_cursor_pos, monitor_local_logical_to_physical, set_cursor_pos_logical,
    set_cursor_pos_physical,
};
pub use headroom::{
    FrameBottleneck, FrameHeadroomConfig, FrameHeadroomMonitor, FrameHeadroomSample,
    FrameHeadroomSnapshot, FramePressureLevel,
};
pub use heartbeat::{
    MainLoopGpuRecoveryGuard, MainLoopHeartbeat, MainLoopHeartbeatSnapshot, MainLoopModalGuard,
    MainLoopPhase,
};
pub use latency::{BUDGET as LATENCY_BUDGET, LatencyTracker};
pub use linux_backend::{
    LinuxBackendKind, LinuxBackendPreference, LinuxDisplayEnv, X11_WM_SIZE_HINT_P_MAX_SIZE,
    X11_WM_SIZE_HINT_P_MIN_SIZE, active_linux_backend, compute_interactive_resize_rect_clamped,
    encode_x11_wm_normal_hints, parse_linux_backend_env, place_x11_popup_in_work_area,
    select_linux_backend_order, set_active_linux_backend,
};
pub use linux_dnd::{
    DragIconBitmap, LinuxOutboundDragBackend, TabTearDragState, TabTearDropOutcome, TabTearPayload,
    UNBOUND_TAB_TEAR_MIME, URI_LIST_MIME, XdndSourceAction, XdndSourceState,
    active_drag_icon_bitmap, decode_uri_list, dispatch_linux_outbound_file_drag,
    dispatch_linux_outbound_file_drag_guarded, encode_uri_list, register_linux_outbound_drag,
    set_active_drag_icon_bitmap,
};
pub use linux_session_logic::{
    DBUS_PROPERTIES_IFACE, FREEDESKTOP_SCREENSAVER_IFACE, GNOME_SCREENSAVER_IFACE, LOGIN1_BUS_NAME,
    LOGIN1_MANAGER_IFACE, LOGIN1_MANAGER_PATH, LOGIN1_SESSION_IFACE, LinuxSessionEventTracker,
    LinuxSessionSignalPayload, classify_linux_session_signal, classify_login1_prepare_for_sleep,
    classify_login1_session_property, classify_login1_session_signal,
    classify_screensaver_active_changed,
};
pub use monitor_topology::{
    TopologyAnchorKind, TopologySolveRequest, TopologySolveResult, X11StrutPartial,
    compute_x11_monitor_work_area, is_rect_contained_in_work_areas, maximal_work_area_rects,
    parse_xft_dpi_from_resource_manager, rect_intersection, resolve_x11_scale_factor,
    solve_window_topology,
};
pub use native_window::NativeWindow;
pub use ole_drag::{
    COM_LOW_MANDATORY_LABEL_SDDL, ComSecurityInitStatus, DEFAULT_DRAG_MODAL_TIMER_INTERVAL_MS,
    OleContinueAction, OutboundDragModalDriver, OutboundDragRequest, OutboundFileDragOutcome,
    OutboundFileDragRequest, begin_outbound_drag, begin_outbound_drag_with_driver,
    begin_outbound_file_drag, build_cf_hdrop_payload, evaluate_ole_continue_drag,
    init_com_low_mandatory_security, parse_cf_hdrop_payload,
};
pub use pacing::{
    DEFAULT_DISPLAY_REFRESH_HZ, DEFAULT_INTERACTIVE_FPS_CAP, DEFAULT_INTERACTIVE_TAIL_MS,
    FramePacer, FramePacingConfig, FramePacingTelemetry, FrameRateCap, HIGH_RES_SPIN_LEAD_MAX,
    IDLE_FPS_LIMIT, InteractiveFrameRateCap, MAX_DISPLAY_REFRESH_HZ, MIN_DISPLAY_REFRESH_HZ,
    MIN_FPS_LIMIT, PresentSync, PresentWaitPolicy, RenderThrottlePolicy, RenderThrottleState,
    apply_frame_pacing_context_sync, clamp_display_refresh_hz, compute_global_next_wake,
    evaluate_window_render_gate, initial_refresh_hz_from_interval, renderer_present_config,
    renderer_present_config_for_sync, resolve_display_refresh_hz,
};
pub use popup_host::{
    PopupHostEntry, PopupHostRegistry, PopupSyncAction, PopupWindowConfig,
    clamp_popup_to_work_area, screen_rects_intersect,
};
pub use portal_logic::{
    LinuxAppearanceSnapshot, PortalColorScheme, PortalFileFilter, convert_dialog_filters,
    decode_file_uri, parse_portal_accent_color, parse_portal_color_scheme, percent_decode_bytes,
};
pub use reduced_motion::{
    parse_gnome_enable_animations, parse_reduced_motion_env, prefers_reduced_motion,
};
pub use resize::{
    Extent, NcCalcSizeAction, ResizeAction, ResizeAnchor, ResizeTracker,
    SharedWin32CompositionHook, WIN32_WMSZ_BOTTOM, WIN32_WMSZ_BOTTOMLEFT, WIN32_WMSZ_BOTTOMRIGHT,
    WIN32_WMSZ_LEFT, WIN32_WMSZ_RIGHT, WIN32_WMSZ_TOP, WIN32_WMSZ_TOPLEFT, WIN32_WMSZ_TOPRIGHT,
    WIN32_WVR_ALIGNBOTTOM, WIN32_WVR_ALIGNLEFT, WIN32_WVR_ALIGNRIGHT, WIN32_WVR_ALIGNTOP,
    Win32CompositionHook, compute_nccalcsize_anchor_offset, load_composition_hook,
    new_shared_composition_hook, resolve_nccalcsize_action, store_composition_hook,
};
pub use screen_capture::{
    CaptureError, CapturedScreen, capture_screen_region, clamp_to_screen,
    normalize_x11_bgrx_to_bgra, screen_rect_uv,
};
pub use stdio_capture::{StdioCaptureConfig, StdioPipeRedirector, StdioStream, Utf8StreamDecoder};
pub use system_accent::{
    DEFAULT_SYSTEM_ACCENT_SRGB, SystemAccentPalette, decode_abgr_accent, decode_argb_colorization,
    read_system_accent_color, read_system_accent_palette, read_system_accent_srgb8,
    system_accent_color,
};
pub use system_date_time::{
    PlatformDateOrder, PlatformDateTimeFormat, PlatformDateTimeParts,
    civil_date_time_from_unix_secs, current_local_date_time, local_date_time_from_unix_secs,
    parse_datetime_format_override, parse_posix_date_time_format, parse_posix_time_locale_env,
    parse_win32_date_time_format, system_date_time_format,
};
pub use system_locale::{
    normalize_locale_tag, parse_posix_locale_env, system_locale_tag, system_preferred_locales,
};
pub use telemetry::{
    HostMemoryTelemetry, ProcessRamSample, parse_proc_meminfo, parse_proc_status_detailed,
    parse_proc_status_vm_rss, query_host_memory_telemetry, query_process_ram_detailed,
};
pub use tray::{
    DEFAULT_CUSTOM_MENU_TIMEOUT_MS, DEFAULT_HEARTBEAT_TIMEOUT_MS, MockTrayBackend,
    MockTrayNotification, MockTraySnapshot, NoopTrayBackend, RescueCallback, TaskbarProgressState,
    TrayActivationPolicy, TrayBackend, TrayConfig, TrayCustomMenuRequest, TrayEvent, TrayHandle,
    TrayHeartbeatState, TrayIconSource, TrayId, TrayMenuAnchor, TrayMenuClaimState,
    TrayMenuClaimTracker, TrayMenuDiff, TrayMenuDispatchKind, TrayMenuIcon, TrayMenuId,
    TrayMenuModel, TrayMenuNode, TrayMenuPresentationPolicy, TrayMenuRequestId, TrayMenuTracker,
    TrayNotificationSeverity, TrayRgbaFrame, TrayStatus, TrayThemeMode, TrayWaker,
    decide_menu_dispatch, default_tray_backend, notification_urgency, resolve_activation_event,
    resolve_menu_presentation_policy, rgba_to_argb32_be, select_active_menu, select_best_frame,
    set_taskbar_progress,
};
pub use unbound_gpu::PresentSyncMode;
pub use unbound_input::{
    CustomCursorId, RotatedCursorKind, quantize_cursor_angle_5deg, quantize_cursor_dpr,
};
pub use wallpaper_watch::{
    DEFAULT_DEBOUNCE_MS, WallpaperWatchEvent, WallpaperWatcher, resolve_desktop_wallpaper_path,
};
pub use wayland_logic::{
    KeyRepeatState, PrimaryOutputMetrics, WaylandFrameThrottle, WaylandImeCursorRect,
    WaylandImeProtocolAction, WaylandImeState, WaylandPopupPlacement,
    compute_wayland_ime_cursor_rect, compute_wayland_popup_placement, csd_resize_direction_at,
    cursor_for_resize_direction, primary_output_metrics, set_primary_output_metrics,
    translate_evdev_key, wayland_cursor_name,
};
pub use win32_frame::{
    BorderlessDwmConfig, FirstShowDwmAction, FrameHitMetrics, FrameHitResult,
    WindowBackdropMaterial, accent_policy_export_available, apply_borderless_dwm,
    apply_borderless_dwm_with_config, backdrop_dwm_frame_margins,
    backdrop_dwm_frame_margins_with_shadow, clear_window_accent_tint,
    commit_software_present_surface, evaluate_frame_nchittest, install_custom_frame,
    probe_immersive_backdrop, resolve_borderless_dwm_margins,
    resolve_borderless_dwm_margins_with_history, resolve_dwm_frame_margins,
    resolve_first_show_dwm_action, resolve_runtime_corner_preference, set_window_accent_tint,
    set_window_backdrop, set_window_corner_preference, set_window_dark_mode,
    set_window_dwm_frame_extension_disabled, set_window_icon, system_prefers_dark_mode,
    system_prefers_transparency,
};
pub use win32_window::{
    CursorIcon, DEFAULT_PROGRAMMATIC_BOUNDS_GUARD_TTL, DpiChangeBoundsDecision, PhysicalPosition,
    PhysicalSize, ProgrammaticBoundsGuard, ResizeDirection, WIN32_LWA_ALPHA,
    Win32LayeredAttributesSnapshot, Win32MinMaxTrackSizes, Win32VisualStealthSnapshot,
    Win32VisualStealthStateMachine, Win32VisualStealthTransition, Win32WindowSizeConstraints,
    Window, WindowId as NativeWindowId, compute_non_client_frame_extra,
    compute_win32_minmax_track_sizes,
};
pub use window::{
    ButtonState, DisplayWorkArea, GhostPurpose, ImeEvent, ImeState, Modifiers, MouseButton,
    PlatformError, PlatformEvent, PlatformFileDropEvent, PlatformKey, PlatformState, ScreenRect,
    SurfaceAlpha, SystemSessionEvent, WindowConfig, WindowCornerPreference, WindowIcon,
    WindowIconFrame, WindowLaunchToken, WindowPlacement, WindowPosition, WindowRegion,
    WindowRegionPoint, WindowRegionRect, WindowRegionShape, apply, enumerate_monitor_work_areas,
    resolve_window_placement,
};
pub use windows::{WindowId, WindowRegistry, WindowSlot};
pub use windows_build::windows_build;
#[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
pub use x11_backend::{
    X11NoActivateMapPlan, X11PointerCaptureAction, X11PointerCaptureStateMachine,
    is_x11_synthetic_event, plan_x11_visible_no_activate, resolve_x11_configure_root_origin,
};
pub use z_order::{
    MAX_Z_ORDER_SCAN, TopLevelWindowEntry, X11WindowSnapshot, ZOrderHitTarget, ZOrderProbeFilter,
    apply_x11_frame_extents, enumerate_top_level_windows_z_order,
    parse_x11_stacking_list_top_to_bottom, probe_topmost_window_at_point,
    resolve_topmost_window_at_point, resolve_x11_stacking_at_point, should_probe_linux_x11_z_order,
    try_enumerate_top_level_windows_z_order, x11_window_snapshot_to_entry,
};

pub use overlay_host::{
    DEFAULT_OCCLUSION_POLL_INTERVAL, FileDragDropBridge, FileDragEffect, HitTestPassThroughPolicy,
    MAX_OCCLUSION_Z_ORDER_LAYERS, MultiWindowHostPool, OcclusionMonitor, OverlayHitDisposition,
    OverlayWindowSpec, ScreenSleepInhibitor, TargetWindowFollower, is_rect_fully_covered,
    place_popup_in_work_area, probe_hwnd_occluded, rects_cover, should_use_popup_host,
};

pub use win32_icon::{SystemIconPixels, extract_system_icon_rgba, system_icons_available};

pub use virtual_file::{
    BoundedVirtualFileItem, CFSTR_FILECONTENTS_NAME, CFSTR_FILEDESCRIPTORA_NAME,
    CFSTR_FILEDESCRIPTORW_NAME, DEFAULT_STREAM_CHUNK_BYTES, DEFAULT_SYNC_COPY_MAX_BYTES,
    FD_ACCESSTIME, FD_ATTRIBUTES, FD_CREATETIME, FD_FILESIZE, FD_PROGRESSUI, FD_UNICODE,
    FD_WRITESTIME, FILE_ATTRIBUTE_DIRECTORY_FLAG, FILE_ATTRIBUTE_READONLY_FLAG,
    VirtualFileDescriptor, VirtualFileDropHandle, VirtualFileError, VirtualFileProgress,
    VirtualFileStreamSession, VirtualFileTransferStatus, ensure_contained_directory,
    filetime_to_system_time, has_clipboard_virtual_files, parse_file_group_descriptor_a,
    parse_file_group_descriptor_w, part_path_for, resolve_contained_target_path,
    sanitize_virtual_relative_path, stream_clipboard_virtual_files, system_time_to_filetime,
    truncate_hglobal_bytes, write_bounded_virtual_files, write_stream_atomic_part,
};
#[cfg(windows)]
pub use virtual_file::{
    begin_virtual_file_drop_from_data_object, copy_bounded_virtual_files_sync,
    extract_descriptors_from_data_object, stream_data_object_on_current_sta,
    stream_data_object_virtual_files,
};
