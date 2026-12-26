use std::sync::Arc;
use std::time::Instant;

use crate::a11y_platform::PlatformA11y;
use crate::native_window::NativeWindow;
use crate::window::{PlatformError, PlatformEvent, PlatformState, WindowConfig};

#[cfg(all(test, target_os = "windows"))]
pub(crate) use crate::win32_backend::compute_window_style;
pub use crate::win32_backend::{
    CancelModePlan, MK_LBUTTON_MASK, MK_MBUTTON_MASK, MK_RBUTTON_MASK, MK_TRACKED_BUTTONS_MASK,
    MK_XBUTTON1_MASK, MK_XBUTTON2_MASK, MouseMoveHealPlan, WIN32_PBT_APMRESUMEAUTOMATIC,
    WIN32_PBT_APMRESUMECRITICAL, WIN32_PBT_APMRESUMESUSPEND, WIN32_PBT_APMSUSPEND,
    WIN32_SIZE_MAXIMIZED, WIN32_SIZE_MINIMIZED, WIN32_SIZE_RESTORED, WIN32_WTS_CONSOLE_DISCONNECT,
    WIN32_WTS_REMOTE_DISCONNECT, WIN32_WTS_SESSION_LOCK, WIN32_WTS_SESSION_LOGOFF,
    WIN32_WTS_SESSION_UNLOCK, Win32NcMinButtonAction, Win32SizeTransition,
    classify_power_broadcast, classify_wts_session_change, enqueue_win32_size_event,
    is_alt_space_sys_command, resolve_cancel_mode_action, resolve_mouse_move_heal,
    resolve_win32_nc_min_button_action, should_attach_win32_a11y_before_show,
    should_check_locale_format_for_message, should_show_no_activate,
    should_suppress_mouse_activate, should_swallow_sys_command, should_swallow_sys_key_up,
    update_cached_date_time_format,
};

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Flow {
    Continue,
    Exit,
}

pub fn apply_floating_live_sync(window: &NativeWindow, sync: crate::floating::FloatingLiveSync) {
    let mut redraw_requested = false;
    if let Some(fullscreen) = sync.fullscreen {
        window.set_fullscreen(fullscreen);
    }
    if let Some(topmost) = sync.topmost {
        window.set_always_on_top(topmost);
    }
    if let Some(click_through) = sync.click_through {
        window.set_click_through(click_through);
    }
    if let Some(visual_stealth) = sync.visual_stealth {
        window.set_visual_stealth(visual_stealth);
        if !visual_stealth {
            window.request_redraw();
            redraw_requested = true;
        }
    }
    if let Some(visual_alpha) = sync.visual_alpha {
        window.set_visual_opacity(f32::from(visual_alpha) / 255.0);
        if visual_alpha == 255 {
            window.request_redraw();
            redraw_requested = true;
        }
    }
    if let Some(rect) = sync.outer_rect {
        window.set_outer_rect(rect);
    }
    if let Some(visible) = sync.visible {
        window.set_visible_no_activate(visible);
        if visible {
            window.request_redraw();
            redraw_requested = true;
        }
    }
    if sync.request_redraw && !redraw_requested {
        window.request_redraw();
    }
}

pub fn apply_content_shield_live_sync(
    window: &NativeWindow,
    state: &mut PlatformState,
    sync: &crate::content_shield::PendingShieldLiveSync,
) {
    let now = Instant::now();
    if let Some(policy) = sync.policy {
        window.set_content_shield_policy(policy);
    }
    if let Some(spec) = sync.iconic_spec {
        window.set_iconic_placeholder_spec(spec);
    }
    if let Some(active) = sync.active {
        let iconic_was_enabled = window.is_iconic_representation_enabled();
        let was_active_or_iconic = iconic_was_enabled || sync.cloak_and_mark_needs_clean_present;
        let inactive_or_obscured = sync.cloak_and_mark_needs_clean_present
            || !state.visible
            || state.minimized
            || state.occluded
            || state.pacer.is_suspended()
            || window.is_minimized();
        let mut touched_shield = false;

        if active {
            touched_shield = true;
            let _ = window.set_iconic_representation(true, sync.iconic_spec);
            let _ = window.invalidate_iconic_bitmaps();
            if inactive_or_obscured {
                window.set_dwm_cloaked(true);
                window.set_needs_clean_present_before_uncloak(true);
            }
        } else if was_active_or_iconic && inactive_or_obscured {
            touched_shield = true;
            window.set_dwm_cloaked(true);
            window.set_needs_clean_present_before_uncloak(true);
            if iconic_was_enabled {
                let _ = window.invalidate_iconic_bitmaps();
            }
        } else if window.needs_clean_present_before_uncloak()
            || window.is_dwm_cloaked()
            || sync.immediate_cloak_hide
            || sync.arm_cloaked_reveal.is_some()
        {
            touched_shield = was_active_or_iconic && !sync.immediate_cloak_hide;
        } else if iconic_was_enabled {
            touched_shield = true;
            let _ = window.set_iconic_representation(false, None);
        }

        if touched_shield && !sync.immediate_cloak_hide {
            state.pacer.request_immediate(now);
            window.request_redraw();
        }
    }
    if sync.immediate_cloak_hide {
        window.set_dwm_cloaked(true);
        window.set_needs_clean_present_before_uncloak(true);
        if sync.active == Some(true)
            || window
                .content_shield_policy()
                .enable_iconic_placeholder_on_trigger
        {
            let _ = window.set_iconic_representation(true, sync.iconic_spec);
            let _ = window.invalidate_iconic_bitmaps();
        }
        window.set_visible(false);
        state.visible = false;
        state.pacer.set_visible(false);
        state.pacer.set_animating(false);
        state.occlusion.set_visible(false);
    } else if sync.arm_cloaked_reveal.is_some() {
        window.set_dwm_cloaked(true);
        window.set_needs_clean_present_before_uncloak(true);
        if !state.visible || state.minimized || window.is_minimized() {
            window.set_visible_no_activate(true);
        }
        state.visible = true;
        state.occluded = false;
        state.minimized = false;
        state.pacer.set_visible(true);
        state.pacer.set_occluded(false);
        state.pacer.set_minimized(false);
        state.occlusion.set_visible(true);
        state.pacer.request_immediate(now);
        window.request_redraw();
    }
}

pub trait PlatformApp {
    fn resumed(&mut self, state: &mut PlatformState, window: &NativeWindow);

    fn event(
        &mut self,
        state: &mut PlatformState,
        window: &NativeWindow,
        event: PlatformEvent,
    ) -> Flow;

    fn frame(&mut self, state: &mut PlatformState, window: &NativeWindow) -> Flow;

    fn suspended(&mut self, state: &mut PlatformState) {
        let _ = state;
    }

    fn accessibility_update(&mut self) -> Option<accesskit::TreeUpdate> {
        None
    }

    fn accessibility_update_for_window(
        &mut self,
        window: &NativeWindow,
    ) -> Option<accesskit::TreeUpdate> {
        let _ = window;
        self.accessibility_update()
    }

    fn accessibility_action(
        &mut self,
        state: &mut PlatformState,
        window: &NativeWindow,
        request: crate::a11y_bridge::A11yRequest,
    ) -> Flow {
        let _ = (state, window, request);
        Flow::Continue
    }

    fn window_created(&mut self, state: &mut PlatformState, window: &NativeWindow) {
        self.resumed(state, window);
    }

    fn window_closing(&mut self, window: &NativeWindow) {
        let _ = window;
    }

    fn take_window_request(&mut self) -> Option<WindowConfig> {
        None
    }

    fn take_window_close_requests(&mut self) -> Vec<crate::windows::WindowId> {
        Vec::new()
    }

    fn take_pending_floating_syncs(
        &mut self,
    ) -> Vec<(crate::windows::WindowId, crate::floating::FloatingLiveSync)> {
        Vec::new()
    }

    fn take_pending_shield_syncs(
        &mut self,
    ) -> Vec<(
        crate::windows::WindowId,
        crate::content_shield::PendingShieldLiveSync,
    )> {
        Vec::new()
    }

    fn take_pending_window_activations(&mut self) -> Vec<crate::windows::WindowId> {
        Vec::new()
    }

    fn take_popup_sync_requests(&mut self) -> Vec<(u64, crate::popup_host::PopupWindowConfig)> {
        Vec::new()
    }

    fn take_popup_close_requests(&mut self) -> Vec<u64> {
        Vec::new()
    }

    fn next_wake(&self) -> Option<Instant> {
        None
    }

    fn attach_waker(&mut self, waker: Arc<dyn Fn() + Send + Sync>) {
        let _ = waker;
    }

    fn is_internal_drag_active(&self) -> bool {
        false
    }

    fn on_elevated_drag_hover(
        &mut self,
        window: &NativeWindow,
        hovering: bool,
        cursor_screen: (i32, i32),
    ) {
        let _ = (window, hovering, cursor_screen);
    }

    fn on_inbound_drag_payload(
        &mut self,
        window: &NativeWindow,
        event: &crate::drag_bridge::InboundDragEvent,
    ) {
        let _ = (window, event);
    }
}

#[must_use]
pub fn sync_modifiers_if_changed(
    cached: &mut crate::window::Modifiers,
    current: crate::window::Modifiers,
) -> Option<PlatformEvent> {
    if current != *cached {
        *cached = current;
        Some(PlatformEvent::ModifiersChanged(current))
    } else {
        None
    }
}

#[must_use]
pub const fn should_suppress_mouse_leave(has_capture: bool, inside_client: bool) -> bool {
    has_capture || inside_client
}

pub const fn should_emit_nc_mouse_leave_sentinel(has_capture: bool, inside_client: bool) -> bool {
    !should_suppress_mouse_leave(has_capture, inside_client)
}

#[must_use]
pub const fn should_emit_capture_lost(releasing_self: bool, new_capture_is_self: bool) -> bool {
    !releasing_self && !new_capture_is_self
}

#[must_use]
pub const fn should_emit_capture_lost_with_drag(
    releasing_self: bool,
    new_capture_is_self: bool,
    outbound_drag_isolated: bool,
) -> bool {
    !outbound_drag_isolated && should_emit_capture_lost(releasing_self, new_capture_is_self)
}

std::thread_local! {
    static OUTBOUND_DRAG_CAPTURE_ISOLATION_DEPTH: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

#[derive(Debug)]
pub struct OutboundDragCaptureIsolationGuard {
    _private: (),
}

impl Drop for OutboundDragCaptureIsolationGuard {
    fn drop(&mut self) {
        OUTBOUND_DRAG_CAPTURE_ISOLATION_DEPTH.with(|depth| {
            depth.set(depth.get().saturating_sub(1));
        });
    }
}

#[must_use]
pub fn enter_outbound_drag_capture_isolation() -> OutboundDragCaptureIsolationGuard {
    OUTBOUND_DRAG_CAPTURE_ISOLATION_DEPTH.with(|depth| {
        depth.set(depth.get().saturating_add(1));
    });
    OutboundDragCaptureIsolationGuard { _private: () }
}

#[must_use]
pub fn is_outbound_drag_capture_isolated() -> bool {
    OUTBOUND_DRAG_CAPTURE_ISOLATION_DEPTH.with(|depth| depth.get() > 0)
}

pub struct PlatformWindow {
    #[cfg_attr(not(windows), allow(dead_code))]
    config: WindowConfig,
}

impl PlatformWindow {
    pub fn new(config: &WindowConfig) -> Result<Self, PlatformError> {
        #[cfg(windows)]
        {
            crate::win32_backend::enable_per_monitor_v2_dpi();
            Ok(Self {
                config: config.clone(),
            })
        }
        #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
        {
            Ok(Self {
                config: config.clone(),
            })
        }
        #[cfg(not(any(
            windows,
            all(unix, not(target_os = "macos"), not(target_os = "android"))
        )))]
        {
            let _ = config;
            Err(PlatformError::EventLoop(
                "native window backend is not implemented on this platform".to_string(),
            ))
        }
    }

    pub fn run<A: PlatformApp>(self, app: A) -> Result<(), PlatformError> {
        #[cfg(windows)]
        {
            crate::win32_backend::run_event_loop(self.config, app)
        }
        #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
        {
            let env_val = std::env::var("UNBOUND_LINUX_BACKEND").ok();
            let pref = crate::linux_backend::parse_linux_backend_env(env_val.as_deref())?;
            let display_env = crate::linux_backend::LinuxDisplayEnv::from_process();
            let candidates = crate::linux_backend::select_linux_backend_order(pref, &display_env)?;
            if candidates.len() == 1 {
                return match candidates[0] {
                    crate::linux_backend::LinuxBackendKind::Wayland => {
                        crate::wayland_backend::run_event_loop(self.config, app)
                    }
                    crate::linux_backend::LinuxBackendKind::X11 => {
                        crate::x11_backend::run_event_loop(self.config, app)
                    }
                };
            }
            if crate::wayland_backend::can_connect_wayland() {
                crate::wayland_backend::run_event_loop(self.config, app)
            } else {
                crate::x11_backend::run_event_loop(self.config, app)
            }
        }
        #[cfg(not(any(
            windows,
            all(unix, not(target_os = "macos"), not(target_os = "android"))
        )))]
        {
            let _ = app;
            Err(PlatformError::EventLoop(
                "native window backend is not implemented on this platform".to_string(),
            ))
        }
    }
}

#[must_use]
pub fn raw_window_handle(window: &NativeWindow) -> Option<raw_window_handle::RawWindowHandle> {
    use raw_window_handle::HasWindowHandle;
    window.window_handle().ok().map(|handle| handle.as_raw())
}

#[must_use]
pub const fn should_register_file_drop(config: &WindowConfig) -> bool {
    config.enable_file_drop && !matches!(config.role, crate::floating::WindowRole::Ghost)
}

#[must_use]
pub const fn should_enable_window_a11y(config: &WindowConfig) -> bool {
    config.enable_a11y
}

#[must_use]
pub const fn should_defer_post_present_integrations(config: &WindowConfig) -> bool {
    config.defer_post_present_integrations || !config.visible
}

#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn pump_a11y<A: PlatformApp>(
    app: &mut A,
    a11y: &mut PlatformA11y,
    state: &mut PlatformState,
    window: &NativeWindow,
) -> Flow {
    for request in a11y.drain_requests() {
        if app.accessibility_action(state, window, request) == Flow::Exit {
            return Flow::Exit;
        }
    }
    a11y.publish_with(|| app.accessibility_update_for_window(window));
    Flow::Continue
}

#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn push_coalesced_event(events: &mut Vec<PlatformEvent>, event: PlatformEvent) {
    match event {
        PlatformEvent::Resized(extent) => {
            if let Some(existing) = events
                .iter_mut()
                .rev()
                .find(|ev| matches!(ev, PlatformEvent::Resized(_)))
            {
                *existing = PlatformEvent::Resized(extent);
            } else {
                events.push(PlatformEvent::Resized(extent));
            }
        }
        PlatformEvent::Moved { x, y } => {
            if let Some(PlatformEvent::Moved {
                x: prev_x,
                y: prev_y,
            }) = events
                .iter_mut()
                .rev()
                .find(|ev| matches!(ev, PlatformEvent::Moved { .. }))
            {
                *prev_x = x;
                *prev_y = y;
            } else {
                events.push(PlatformEvent::Moved { x, y });
            }
        }
        PlatformEvent::CursorMoved { x, y } => {
            if let Some(PlatformEvent::CursorMoved {
                x: prev_x,
                y: prev_y,
            }) = events.last_mut()
            {
                *prev_x = x;
                *prev_y = y;
            } else {
                events.push(PlatformEvent::CursorMoved { x, y });
            }
        }
        other => events.push(other),
    }
}

#[cfg(test)]
mod tests {
    use super::{PlatformWindow, should_enable_window_a11y, should_register_file_drop};
    use crate::floating::WindowRole;
    use crate::window::WindowConfig;

    #[test]
    fn should_register_file_drop_respects_explicit_flag_and_blocks_ghost_role() {
        let default_cfg = WindowConfig::default();
        assert!(should_register_file_drop(&default_cfg));

        let disabled_cfg = WindowConfig::default().with_file_drop(false);
        assert!(!should_register_file_drop(&disabled_cfg));

        let floating_enabled = WindowConfig::default().floating_island();
        assert!(should_register_file_drop(&floating_enabled));

        let floating_disabled = WindowConfig::default()
            .floating_island()
            .with_file_drop(false);
        assert!(!should_register_file_drop(&floating_disabled));

        let ghost_default = WindowConfig::default().ghost();
        assert!(!should_register_file_drop(&ghost_default));

        let ghost_explicit_true = WindowConfig {
            role: WindowRole::Ghost,
            enable_file_drop: true,
            ..WindowConfig::default()
        };
        assert!(!should_register_file_drop(&ghost_explicit_true));
    }

    #[test]
    fn should_enable_window_a11y_respects_explicit_flag_across_roles() {
        assert!(should_enable_window_a11y(&WindowConfig::default()));
        assert!(!should_enable_window_a11y(
            &WindowConfig::default().with_a11y(false)
        ));
        assert!(!should_enable_window_a11y(
            &WindowConfig::default().floating_island().with_a11y(false)
        ));
        assert!(!should_enable_window_a11y(
            &WindowConfig::default().ghost().with_a11y(false)
        ));
    }

    #[test]
    fn platform_window_preserves_decorations_file_drop_and_a11y_flags() {
        let decorated = WindowConfig {
            decorations: true,
            enable_file_drop: false,
            enable_a11y: false,
            ..WindowConfig::default()
        };
        let win_decorated =
            PlatformWindow::new(&decorated).expect("decorated config should build PlatformWindow");
        assert!(win_decorated.config.decorations);
        assert!(!win_decorated.config.enable_file_drop);
        assert!(!win_decorated.config.enable_a11y);

        let borderless = WindowConfig {
            decorations: false,
            enable_file_drop: true,
            enable_a11y: true,
            ..WindowConfig::default()
        };
        let win_borderless = PlatformWindow::new(&borderless)
            .expect("borderless config should build PlatformWindow");
        assert!(!win_borderless.config.decorations);
        assert!(win_borderless.config.enable_file_drop);
        assert!(win_borderless.config.enable_a11y);
    }
}
