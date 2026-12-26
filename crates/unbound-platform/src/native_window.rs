use std::sync::Arc;

use raw_window_handle::{
    DisplayHandle, HandleError, HasDisplayHandle, HasWindowHandle, WindowHandle,
};

use crate::content_shield::{DwmCloakState, IconicPlaceholderSpec, WindowContentShieldPolicy};
use crate::floating::{FloatingWindowCapabilities, MonitorBounds, MonitorWorkArea};
use crate::win32_frame::{
    FrameHitMetrics, WindowBackdropMaterial, clear_window_accent_tint,
    commit_software_present_surface, install_custom_frame, set_window_accent_tint,
    set_window_backdrop, set_window_corner_preference, set_window_dark_mode,
    set_window_dwm_frame_extension_disabled, set_window_icon,
};
use crate::win32_window::{
    CursorIcon, PhysicalPosition, PhysicalSize, ResizeDirection, Window as Win32Window,
    WindowId as NativeWindowId,
};
use crate::window::{PlatformError, ScreenRect, WindowCornerPreference, WindowIcon, WindowRegion};

pub(crate) enum NativeWindowInner {
    Win32(Win32Window),
    #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
    Wayland(crate::wayland_backend::WaylandWindowHandle),
    #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
    X11(crate::x11_backend::X11WindowHandle),
}

pub struct NativeWindow {
    inner: NativeWindowInner,
}

impl NativeWindow {
    #[must_use]
    #[cfg_attr(not(windows), allow(dead_code))]
    pub(crate) fn from_win32(window: Win32Window) -> Self {
        Self {
            inner: NativeWindowInner::Win32(window),
        }
    }

    #[doc(hidden)]
    #[must_use]
    pub fn new_headless_stub() -> Self {
        use std::sync::atomic::{AtomicBool, AtomicU32};
        use std::sync::{Arc, Mutex};

        use crate::win32_window::Win32WindowGeometryControl;

        Self::from_win32(Win32Window::new(
            0,
            0,
            false,
            Arc::new(AtomicU32::new(CursorIcon::Default.to_u32())),
            Arc::new(AtomicBool::new(false)),
            Arc::new(AtomicBool::new(false)),
            Arc::new(Mutex::new(Win32WindowGeometryControl::default())),
            Arc::new(AtomicBool::new(false)),
            Arc::new(AtomicBool::new(false)),
        ))
    }

    #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
    #[must_use]
    pub(crate) fn from_wayland(window: crate::wayland_backend::WaylandWindowHandle) -> Self {
        Self {
            inner: NativeWindowInner::Wayland(window),
        }
    }

    #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
    #[must_use]
    pub(crate) fn from_x11(window: crate::x11_backend::X11WindowHandle) -> Self {
        Self {
            inner: NativeWindowInner::X11(window),
        }
    }

    #[cfg(windows)]
    #[must_use]
    pub fn win32_hwnd(&self) -> Option<isize> {
        match &self.inner {
            NativeWindowInner::Win32(w) => Some(w.hwnd()),
        }
    }

    #[must_use]
    pub fn native_hwnd(&self) -> Option<isize> {
        match &self.inner {
            NativeWindowInner::Win32(w) => {
                let raw = w.hwnd();
                (raw != 0).then_some(raw)
            }
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::X11(w) => {
                let raw = w.xid() as isize;
                (raw != 0).then_some(raw)
            }
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::Wayland(_) => None,
        }
    }

    #[cfg(windows)]
    #[must_use]
    pub(crate) fn raw_win32_hwnd(&self) -> isize {
        match &self.inner {
            NativeWindowInner::Win32(w) => w.hwnd(),
        }
    }

    #[must_use]
    pub fn is_popup(&self) -> bool {
        match &self.inner {
            NativeWindowInner::Win32(w) => w.is_popup(),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::Wayland(w) => w.is_popup(),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::X11(w) => w.is_popup(),
        }
    }

    #[must_use]
    pub fn popup_id(&self) -> Option<u64> {
        match &self.inner {
            NativeWindowInner::Win32(w) => w.popup_id(),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::Wayland(w) => w.popup_id(),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::X11(w) => w.popup_id(),
        }
    }

    #[must_use]
    pub fn id(&self) -> NativeWindowId {
        match &self.inner {
            NativeWindowInner::Win32(w) => w.id(),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::Wayland(w) => w.id(),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::X11(w) => w.id(),
        }
    }

    #[must_use]
    pub fn current_cursor(&self) -> CursorIcon {
        match &self.inner {
            NativeWindowInner::Win32(w) => w.current_cursor(),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::Wayland(w) => w.current_cursor(),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::X11(w) => w.current_cursor(),
        }
    }

    #[must_use]
    pub fn inner_size(&self) -> PhysicalSize {
        match &self.inner {
            NativeWindowInner::Win32(w) => w.inner_size(),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::Wayland(w) => w.inner_size(),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::X11(w) => w.inner_size(),
        }
    }

    #[must_use]
    pub fn client_rect_on_screen(&self) -> ScreenRect {
        match &self.inner {
            NativeWindowInner::Win32(w) => w.client_rect_on_screen(),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::Wayland(w) => w.client_rect_on_screen(),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::X11(w) => w.client_rect_on_screen(),
        }
    }

    #[must_use]
    pub fn scale_factor(&self) -> f64 {
        match &self.inner {
            NativeWindowInner::Win32(w) => w.scale_factor(),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::Wayland(w) => w.scale_factor(),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::X11(w) => w.scale_factor(),
        }
    }

    #[must_use]
    pub fn refresh_rate_hz(&self) -> Option<f32> {
        match &self.inner {
            NativeWindowInner::Win32(w) => w.refresh_rate_hz(),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::Wayland(w) => w.refresh_rate_hz(),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::X11(w) => w.refresh_rate_hz(),
        }
    }

    #[must_use]
    pub fn is_visible(&self) -> Option<bool> {
        match &self.inner {
            NativeWindowInner::Win32(w) => w.is_visible(),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::Wayland(w) => w.is_visible(),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::X11(w) => w.is_visible(),
        }
    }

    #[must_use]
    pub fn is_maximized(&self) -> bool {
        match &self.inner {
            NativeWindowInner::Win32(w) => w.is_maximized(),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::Wayland(w) => w.is_maximized(),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::X11(w) => w.is_maximized(),
        }
    }

    #[must_use]
    pub fn is_minimized(&self) -> bool {
        match &self.inner {
            NativeWindowInner::Win32(w) => w.is_minimized(),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::Wayland(w) => w.is_minimized(),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::X11(w) => w.is_minimized(),
        }
    }

    #[must_use]
    pub fn outer_position(&self) -> Option<(i32, i32)> {
        match &self.inner {
            NativeWindowInner::Win32(w) => w.outer_position(),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::Wayland(w) => w.outer_position(),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::X11(w) => w.outer_position(),
        }
    }

    #[must_use]
    pub fn normal_bounds(&self) -> Option<ScreenRect> {
        match &self.inner {
            NativeWindowInner::Win32(w) => w.normal_bounds(),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::Wayland(w) => w.normal_bounds(),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::X11(w) => w.normal_bounds(),
        }
    }

    pub fn set_outer_position(&self, x: i32, y: i32) {
        match &self.inner {
            NativeWindowInner::Win32(w) => w.set_outer_position(x, y),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::Wayland(w) => w.set_outer_position(x, y),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::X11(w) => w.set_outer_position(x, y),
        }
    }

    pub fn set_inner_size(&self, width: u32, height: u32) {
        match &self.inner {
            NativeWindowInner::Win32(w) => w.set_inner_size(width, height),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::Wayland(w) => w.set_inner_size(width, height),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::X11(w) => w.set_inner_size(width, height),
        }
    }

    pub fn activate_foreground(&self) {
        match &self.inner {
            NativeWindowInner::Win32(w) => w.activate_foreground(),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::Wayland(w) => w.activate_foreground(),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::X11(w) => w.activate_foreground(),
        }
    }

    pub fn activate(&self) {
        self.activate_foreground();
    }

    #[must_use]
    pub fn is_decorated(&self) -> bool {
        match &self.inner {
            NativeWindowInner::Win32(w) => w.is_decorated(),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::Wayland(w) => w.is_decorated(),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::X11(w) => w.is_decorated(),
        }
    }

    pub fn set_visible(&self, visible: bool) {
        match &self.inner {
            NativeWindowInner::Win32(w) => w.set_visible(visible),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::Wayland(w) => w.set_visible(visible),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::X11(w) => w.set_visible(visible),
        }
    }

    pub fn set_visible_no_activate(&self, visible: bool) {
        match &self.inner {
            NativeWindowInner::Win32(w) => w.set_visible_no_activate(visible),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::Wayland(w) => w.set_visible_no_activate(visible),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::X11(w) => w.set_visible_no_activate(visible),
        }
    }

    pub fn set_always_on_top(&self, topmost: bool) {
        match &self.inner {
            NativeWindowInner::Win32(w) => w.set_always_on_top(topmost),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::Wayland(w) => w.set_always_on_top(topmost),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::X11(w) => w.set_always_on_top(topmost),
        }
    }

    #[must_use]
    pub fn is_always_on_top(&self) -> bool {
        match &self.inner {
            NativeWindowInner::Win32(w) => w.is_always_on_top(),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::Wayland(w) => w.is_always_on_top(),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::X11(w) => w.is_always_on_top(),
        }
    }

    pub fn set_click_through(&self, click_through: bool) {
        match &self.inner {
            NativeWindowInner::Win32(w) => w.set_click_through(click_through),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::Wayland(w) => w.set_click_through(click_through),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::X11(w) => w.set_click_through(click_through),
        }
    }

    #[must_use]
    pub fn is_click_through(&self) -> bool {
        match &self.inner {
            NativeWindowInner::Win32(w) => w.is_click_through(),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::Wayland(w) => w.is_click_through(),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::X11(w) => w.is_click_through(),
        }
    }

    pub fn set_visual_stealth(&self, stealth: bool) {
        match &self.inner {
            NativeWindowInner::Win32(w) => w.set_visual_stealth(stealth),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::Wayland(w) => w.set_visual_stealth(stealth),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::X11(w) => w.set_visual_stealth(stealth),
        }
    }

    #[must_use]
    pub fn is_visual_stealth(&self) -> bool {
        match &self.inner {
            NativeWindowInner::Win32(w) => w.is_visual_stealth(),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::Wayland(w) => w.is_visual_stealth(),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::X11(w) => w.is_visual_stealth(),
        }
    }

    pub fn set_visual_opacity(&self, opacity: f32) {
        match &self.inner {
            NativeWindowInner::Win32(w) => w.set_visual_opacity(opacity),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::Wayland(w) => w.set_visual_opacity(opacity),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::X11(w) => w.set_visual_opacity(opacity),
        }
    }

    #[must_use]
    pub fn visual_opacity(&self) -> f32 {
        match &self.inner {
            NativeWindowInner::Win32(w) => w.visual_opacity(),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::Wayland(w) => w.visual_opacity(),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::X11(w) => w.visual_opacity(),
        }
    }

    #[must_use]
    pub fn no_redirection_bitmap(&self) -> bool {
        match &self.inner {
            NativeWindowInner::Win32(w) => w.no_redirection_bitmap(),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::Wayland(_) | NativeWindowInner::X11(_) => false,
        }
    }

    pub fn set_composition_hook(&self, hook: Option<Arc<dyn crate::resize::Win32CompositionHook>>) {
        match &self.inner {
            NativeWindowInner::Win32(w) => w.set_composition_hook(hook),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::Wayland(_) | NativeWindowInner::X11(_) => {
                let _ = hook;
            }
        }
    }

    #[must_use]
    pub fn composition_hook_slot(&self) -> Option<crate::resize::SharedWin32CompositionHook> {
        match &self.inner {
            NativeWindowInner::Win32(w) => Some(w.composition_hook_slot()),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::Wayland(_) | NativeWindowInner::X11(_) => None,
        }
    }

    pub fn set_window_region(&self, region: Option<&WindowRegion>) {
        match &self.inner {
            NativeWindowInner::Win32(w) => w.set_window_region(region),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::Wayland(w) => w.set_window_region(region),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::X11(w) => w.set_window_region(region),
        }
    }

    pub fn set_min_size(&self, min_size: Option<(u32, u32)>) {
        match &self.inner {
            NativeWindowInner::Win32(w) => w.set_min_size(min_size),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::Wayland(w) => w.set_min_size(min_size),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::X11(w) => w.set_min_size(min_size),
        }
    }

    pub fn set_max_size(&self, max_size: Option<(u32, u32)>) {
        match &self.inner {
            NativeWindowInner::Win32(w) => w.set_max_size(max_size),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::Wayland(w) => w.set_max_size(max_size),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::X11(w) => w.set_max_size(max_size),
        }
    }

    pub fn set_outer_rect(&self, rect: ScreenRect) {
        match &self.inner {
            NativeWindowInner::Win32(w) => w.set_outer_rect(rect),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::Wayland(w) => w.set_outer_rect(rect),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::X11(w) => w.set_outer_rect(rect),
        }
    }

    #[must_use]
    pub fn capabilities(&self) -> FloatingWindowCapabilities {
        match &self.inner {
            NativeWindowInner::Win32(w) => w.capabilities(),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::Wayland(w) => w.capabilities(),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::X11(w) => w.capabilities(),
        }
    }

    #[must_use]
    pub fn supports_global_window_positioning(&self) -> bool {
        self.capabilities().supports_global_positioning
    }

    #[must_use]
    pub fn work_area(&self) -> Option<MonitorWorkArea> {
        match &self.inner {
            NativeWindowInner::Win32(w) => w.work_area(),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::Wayland(w) => w.work_area(),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::X11(w) => w.work_area(),
        }
    }

    #[must_use]
    pub fn monitor_bounds(&self) -> Option<MonitorBounds> {
        match &self.inner {
            NativeWindowInner::Win32(w) => w.monitor_bounds(),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::Wayland(w) => w.monitor_bounds(),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::X11(w) => w.monitor_bounds(),
        }
    }

    #[must_use]
    pub fn is_fullscreen(&self) -> bool {
        match &self.inner {
            NativeWindowInner::Win32(w) => w.is_fullscreen(),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::Wayland(w) => w.is_fullscreen(),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::X11(w) => w.is_fullscreen(),
        }
    }

    #[must_use]
    pub fn resize_anchor(&self) -> crate::resize::ResizeAnchor {
        match &self.inner {
            NativeWindowInner::Win32(w) => w.resize_anchor(),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::Wayland(_) | NativeWindowInner::X11(_) => {
                crate::resize::ResizeAnchor::NONE
            }
        }
    }

    pub fn set_fullscreen(&self, fullscreen: bool) {
        match &self.inner {
            NativeWindowInner::Win32(w) => w.set_fullscreen(fullscreen),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::Wayland(w) => w.set_fullscreen(fullscreen),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::X11(w) => w.set_fullscreen(fullscreen),
        }
    }

    pub fn set_minimized(&self, minimized: bool) {
        match &self.inner {
            NativeWindowInner::Win32(w) => w.set_minimized(minimized),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::Wayland(w) => w.set_minimized(minimized),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::X11(w) => w.set_minimized(minimized),
        }
    }

    pub fn set_normal_bounds(&self, bounds: ScreenRect) {
        match &self.inner {
            NativeWindowInner::Win32(w) => w.set_normal_bounds(bounds),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::Wayland(_) | NativeWindowInner::X11(_) => {}
        }
    }

    pub fn set_maximized(&self, maximized: bool) {
        match &self.inner {
            NativeWindowInner::Win32(w) => w.set_maximized(maximized),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::Wayland(w) => w.set_maximized(maximized),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::X11(w) => w.set_maximized(maximized),
        }
    }

    pub fn set_maximized_with_bounds(&self, maximized: bool, normal_bounds: Option<ScreenRect>) {
        match &self.inner {
            NativeWindowInner::Win32(w) => w.set_maximized_with_bounds(maximized, normal_bounds),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::Wayland(w) => w.set_maximized(maximized),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::X11(w) => w.set_maximized(maximized),
        }
    }

    pub fn set_title(&self, title: &str) {
        match &self.inner {
            NativeWindowInner::Win32(w) => w.set_title(title),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::Wayland(w) => w.set_title(title),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::X11(w) => w.set_title(title),
        }
    }

    pub fn set_cursor(&self, cursor: CursorIcon) {
        match &self.inner {
            NativeWindowInner::Win32(w) => w.set_cursor(cursor),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::Wayland(w) => w.set_cursor(cursor),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::X11(w) => w.set_cursor(cursor),
        }
    }

    pub fn request_redraw(&self) {
        match &self.inner {
            NativeWindowInner::Win32(w) => w.request_redraw(),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::Wayland(w) => w.request_redraw(),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::X11(w) => w.request_redraw(),
        }
    }

    pub fn request_close(&self) {
        match &self.inner {
            NativeWindowInner::Win32(w) => w.request_close(),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::Wayland(w) => w.request_close(),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::X11(w) => w.request_close(),
        }
    }

    #[must_use]
    pub fn is_destroyed(&self) -> bool {
        match &self.inner {
            NativeWindowInner::Win32(w) => w.is_destroyed(),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::Wayland(w) => w.is_destroyed(),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::X11(w) => w.is_destroyed(),
        }
    }

    pub fn drag_window(&self) -> Result<(), PlatformError> {
        match &self.inner {
            NativeWindowInner::Win32(w) => w.drag_window(),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::Wayland(w) => w.drag_window(),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::X11(w) => w.drag_window(),
        }
    }

    pub fn drag_resize_window(&self, direction: ResizeDirection) -> Result<(), PlatformError> {
        match &self.inner {
            NativeWindowInner::Win32(w) => w.drag_resize_window(direction),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::Wayland(w) => w.drag_resize_window(direction),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::X11(w) => w.drag_resize_window(direction),
        }
    }

    pub fn show_system_menu(&self, logical_pos: Option<(f32, f32)>) {
        match &self.inner {
            NativeWindowInner::Win32(w) => w.show_system_menu(logical_pos),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::Wayland(_) | NativeWindowInner::X11(_) => {
                let _ = logical_pos;
            }
        }
    }

    pub fn set_ime_allowed(&self, allowed: bool) {
        match &self.inner {
            NativeWindowInner::Win32(w) => w.set_ime_allowed(allowed),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::Wayland(w) => w.set_ime_allowed(allowed),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::X11(w) => w.set_ime_allowed(allowed),
        }
    }

    pub fn set_ime_cursor_area(&self, position: PhysicalPosition, size: PhysicalSize) {
        match &self.inner {
            NativeWindowInner::Win32(w) => w.set_ime_cursor_area(position, size),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::Wayland(w) => w.set_ime_cursor_area(position, size),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::X11(w) => w.set_ime_cursor_area(position, size),
        }
    }

    pub fn set_mouse_capture(&self) {
        match &self.inner {
            NativeWindowInner::Win32(w) => w.set_mouse_capture(),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::X11(w) => w.set_mouse_capture(),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::Wayland(_) => {}
        }
    }

    pub fn release_mouse_capture(&self) {
        match &self.inner {
            NativeWindowInner::Win32(w) => w.release_mouse_capture(),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::X11(w) => w.release_mouse_capture(),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::Wayland(_) => {}
        }
    }

    #[must_use]
    pub fn has_mouse_capture(&self) -> bool {
        match &self.inner {
            NativeWindowInner::Win32(w) => w.has_mouse_capture(),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::X11(w) => w.has_mouse_capture(),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::Wayland(_) => false,
        }
    }

    pub fn install_custom_frame(&self, metrics: Arc<FrameHitMetrics>) -> bool {
        match &self.inner {
            NativeWindowInner::Win32(w) => install_custom_frame(w.hwnd(), metrics),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::Wayland(w) => w.install_custom_frame(metrics),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::X11(w) => w.install_custom_frame(metrics),
        }
    }

    pub fn set_window_icon(&self, icon: &WindowIcon) -> bool {
        match &self.inner {
            NativeWindowInner::Win32(w) => set_window_icon(w.hwnd(), icon),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::Wayland(_) | NativeWindowInner::X11(_) => {
                let _ = icon;
                false
            }
        }
    }

    pub fn set_dark_mode(&self, dark: bool) {
        match &self.inner {
            NativeWindowInner::Win32(w) => set_window_dark_mode(w.hwnd(), dark),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::Wayland(_) | NativeWindowInner::X11(_) => {
                let _ = dark;
            }
        }
    }

    pub fn set_dwm_frame_extension_disabled(&self, disabled: bool) {
        match &self.inner {
            NativeWindowInner::Win32(w) => {
                set_window_dwm_frame_extension_disabled(w.hwnd(), disabled);
            }
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::Wayland(_) | NativeWindowInner::X11(_) => {
                let _ = disabled;
            }
        }
    }

    pub fn commit_software_present_surface(&self) -> bool {
        match &self.inner {
            NativeWindowInner::Win32(w) => commit_software_present_surface(w.hwnd()),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::Wayland(_) | NativeWindowInner::X11(_) => false,
        }
    }

    pub fn set_backdrop(&self, material: WindowBackdropMaterial) -> bool {
        match &self.inner {
            NativeWindowInner::Win32(w) => set_window_backdrop(w.hwnd(), material),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::Wayland(_) | NativeWindowInner::X11(_) => {
                let _ = material;
                false
            }
        }
    }

    pub fn set_corner_preference(&self, preference: WindowCornerPreference) -> bool {
        match &self.inner {
            NativeWindowInner::Win32(w) => set_window_corner_preference(w.hwnd(), preference),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::Wayland(_) | NativeWindowInner::X11(_) => {
                let _ = preference;
                false
            }
        }
    }

    pub fn set_accent_tint(&self, argb: u32) -> bool {
        match &self.inner {
            NativeWindowInner::Win32(w) => set_window_accent_tint(w.hwnd(), argb),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::Wayland(_) | NativeWindowInner::X11(_) => {
                let _ = argb;
                false
            }
        }
    }

    pub fn clear_accent_tint(&self) -> bool {
        match &self.inner {
            NativeWindowInner::Win32(w) => clear_window_accent_tint(w.hwnd()),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::Wayland(_) | NativeWindowInner::X11(_) => false,
        }
    }

    pub fn set_dwm_cloaked(&self, cloaked: bool) -> bool {
        match &self.inner {
            NativeWindowInner::Win32(w) => w.set_dwm_cloaked(cloaked),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::Wayland(_) | NativeWindowInner::X11(_) => {
                let _ = cloaked;
                false
            }
        }
    }

    #[must_use]
    pub fn is_dwm_cloaked(&self) -> bool {
        match &self.inner {
            NativeWindowInner::Win32(w) => w.is_dwm_cloaked(),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::Wayland(_) | NativeWindowInner::X11(_) => false,
        }
    }

    #[must_use]
    pub fn query_dwm_cloak_state(&self) -> DwmCloakState {
        match &self.inner {
            NativeWindowInner::Win32(w) => w.query_dwm_cloak_state(),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::Wayland(_) | NativeWindowInner::X11(_) => DwmCloakState::default(),
        }
    }

    pub fn set_content_shield_policy(&self, policy: WindowContentShieldPolicy) {
        match &self.inner {
            NativeWindowInner::Win32(w) => w.set_content_shield_policy(policy),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::Wayland(_) | NativeWindowInner::X11(_) => {
                let _ = policy;
            }
        }
    }

    #[must_use]
    pub fn content_shield_policy(&self) -> WindowContentShieldPolicy {
        match &self.inner {
            NativeWindowInner::Win32(w) => w.content_shield_policy(),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::Wayland(_) | NativeWindowInner::X11(_) => {
                WindowContentShieldPolicy::disabled()
            }
        }
    }

    #[must_use]
    pub fn needs_clean_present_before_uncloak(&self) -> bool {
        match &self.inner {
            NativeWindowInner::Win32(w) => w.needs_clean_present_before_uncloak(),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::Wayland(_) | NativeWindowInner::X11(_) => false,
        }
    }

    pub fn set_needs_clean_present_before_uncloak(&self, needs: bool) {
        match &self.inner {
            NativeWindowInner::Win32(w) => w.set_needs_clean_present_before_uncloak(needs),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::Wayland(_) | NativeWindowInner::X11(_) => {
                let _ = needs;
            }
        }
    }

    pub fn set_iconic_representation(
        &self,
        enabled: bool,
        spec: Option<IconicPlaceholderSpec>,
    ) -> bool {
        match &self.inner {
            NativeWindowInner::Win32(w) => w.set_iconic_representation(enabled, spec),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::Wayland(_) | NativeWindowInner::X11(_) => {
                let _ = (enabled, spec);
                false
            }
        }
    }

    #[must_use]
    pub fn is_iconic_representation_enabled(&self) -> bool {
        match &self.inner {
            NativeWindowInner::Win32(w) => w.is_iconic_representation_enabled(),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::Wayland(_) | NativeWindowInner::X11(_) => false,
        }
    }

    pub fn set_iconic_placeholder_spec(&self, spec: IconicPlaceholderSpec) {
        match &self.inner {
            NativeWindowInner::Win32(w) => w.set_iconic_placeholder_spec(spec),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::Wayland(_) | NativeWindowInner::X11(_) => {
                let _ = spec;
            }
        }
    }

    #[must_use]
    pub fn iconic_placeholder_spec(&self) -> IconicPlaceholderSpec {
        match &self.inner {
            NativeWindowInner::Win32(w) => w.iconic_placeholder_spec(),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::Wayland(_) | NativeWindowInner::X11(_) => {
                IconicPlaceholderSpec::default()
            }
        }
    }

    pub fn invalidate_iconic_bitmaps(&self) -> bool {
        match &self.inner {
            NativeWindowInner::Win32(w) => w.invalidate_iconic_bitmaps(),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::Wayland(_) | NativeWindowInner::X11(_) => false,
        }
    }

    pub fn create_vulkan_surface(
        &self,
        gpu: &unbound_gpu::device::Gpu,
    ) -> Result<unbound_gpu::surface::Surface, unbound_gpu::device::GpuError> {
        let display = self
            .display_handle()
            .map_err(|e| {
                unbound_gpu::device::GpuError::Allocation(format!(
                    "window display handle unavailable: {e}"
                ))
            })?
            .as_raw();
        let window = self
            .window_handle()
            .map_err(|e| {
                unbound_gpu::device::GpuError::Allocation(format!("window handle unavailable: {e}"))
            })?
            .as_raw();
        // SAFETY: `self` 在整个调用期间保持存活，底层显示与窗口句柄有效。
        unsafe { unbound_gpu::surface::Surface::from_raw_handles(gpu, display, window) }
    }
}

impl HasWindowHandle for NativeWindow {
    fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
        match &self.inner {
            NativeWindowInner::Win32(w) => w.window_handle(),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::Wayland(w) => w.window_handle(),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::X11(w) => w.window_handle(),
        }
    }
}

impl HasDisplayHandle for NativeWindow {
    fn display_handle(&self) -> Result<DisplayHandle<'_>, HandleError> {
        match &self.inner {
            NativeWindowInner::Win32(w) => w.display_handle(),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::Wayland(w) => w.display_handle(),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::X11(w) => w.display_handle(),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicBool, AtomicU32};
    use std::sync::{Arc, Mutex};

    use super::*;
    use crate::win32_window::Win32WindowGeometryControl;

    #[test]
    fn native_window_global_positioning_capability_and_constraints_are_headless_safe() {
        assert!(FloatingWindowCapabilities::win32_full().supports_global_positioning);
        assert!(FloatingWindowCapabilities::x11_default().supports_global_positioning);
        assert!(!FloatingWindowCapabilities::wayland_xdg_fallback().supports_global_positioning);

        let win = NativeWindow::from_win32(Win32Window::new(
            0,
            0,
            false,
            Arc::new(AtomicU32::new(CursorIcon::Default.to_u32())),
            Arc::new(AtomicBool::new(false)),
            Arc::new(AtomicBool::new(false)),
            Arc::new(Mutex::new(Win32WindowGeometryControl::default())),
            Arc::new(AtomicBool::new(false)),
            Arc::new(AtomicBool::new(false)),
        ));
        assert!(win.supports_global_window_positioning());
        win.set_min_size(Some((400, 300)));
        win.set_max_size(Some((1600, 900)));
        win.set_max_size(None);
        win.set_min_size(None);
        assert!(!win.set_corner_preference(WindowCornerPreference::DoNotRound));
        assert!(!win.set_corner_preference(WindowCornerPreference::RoundSmall));
        assert!(!win.set_corner_preference(WindowCornerPreference::Round));
        assert!(!win.set_corner_preference(WindowCornerPreference::Default));

        assert!(!win.is_visual_stealth());
        assert!(!win.is_click_through());
        win.set_visual_stealth(true);
        assert!(win.is_visual_stealth());
        assert!(!win.is_click_through());
        win.set_visual_stealth(false);
        assert!(!win.is_visual_stealth());
        win.set_click_through(true);
        assert!(win.is_click_through());
        win.set_click_through(false);
        assert!(!win.is_click_through());

        assert!(!win.is_dwm_cloaked());
        assert!(!win.needs_clean_present_before_uncloak());
        assert!(!win.is_iconic_representation_enabled());
        assert_eq!(
            win.content_shield_policy(),
            WindowContentShieldPolicy::disabled()
        );
        assert_eq!(win.query_dwm_cloak_state(), DwmCloakState::default());

        let policy = WindowContentShieldPolicy {
            cloak_on_minimize: true,
            cloak_on_session_lock: true,
            cloak_on_power_suspend: true,
            intercept_nc_minimize_button: true,
            enable_iconic_placeholder_on_trigger: true,
        };
        win.set_content_shield_policy(policy);
        assert_eq!(win.content_shield_policy(), policy);

        assert!(!win.set_dwm_cloaked(true));
        assert!(win.is_dwm_cloaked());
        win.set_needs_clean_present_before_uncloak(true);
        assert!(win.needs_clean_present_before_uncloak());
        win.set_needs_clean_present_before_uncloak(false);
        assert!(!win.needs_clean_present_before_uncloak());
        assert!(!win.set_dwm_cloaked(false));
        assert!(!win.is_dwm_cloaked());

        let spec = IconicPlaceholderSpec::solid([16, 20, 24, 255]);
        assert!(!win.set_iconic_representation(true, Some(spec)));
        assert!(win.is_iconic_representation_enabled());
        assert_eq!(win.iconic_placeholder_spec(), spec);
        assert!(!win.invalidate_iconic_bitmaps());
        assert!(!win.set_iconic_representation(false, None));
        assert!(!win.is_iconic_representation_enabled());
    }

    #[test]
    fn floating_live_sync_request_redraw_triggers_native_redraw_without_visibility_change() {
        use std::sync::atomic::Ordering;

        let redraw_flag = Arc::new(AtomicBool::new(false));
        let win = NativeWindow::from_win32(Win32Window::new(
            0,
            0,
            false,
            Arc::new(AtomicU32::new(CursorIcon::Default.to_u32())),
            Arc::new(AtomicBool::new(false)),
            Arc::new(AtomicBool::new(false)),
            Arc::new(Mutex::new(Win32WindowGeometryControl::default())),
            Arc::clone(&redraw_flag),
            Arc::new(AtomicBool::new(false)),
        ));

        let default_sync = crate::floating::FloatingLiveSync::default();
        assert!(!default_sync.request_redraw);
        crate::backend::apply_floating_live_sync(&win, default_sync);
        assert!(!redraw_flag.load(Ordering::Acquire));

        crate::backend::apply_floating_live_sync(
            &win,
            crate::floating::FloatingLiveSync {
                outer_rect: Some(crate::window::ScreenRect::new(100, 120, 240, 140)),
                ..Default::default()
            },
        );
        assert!(!redraw_flag.load(Ordering::Acquire));

        crate::backend::apply_floating_live_sync(
            &win,
            crate::floating::FloatingLiveSync {
                request_redraw: true,
                ..Default::default()
            },
        );
        assert!(
            redraw_flag.load(Ordering::Acquire),
            "FloatingLiveSync.request_redraw = true must call window.request_redraw()"
        );

        redraw_flag.store(false, Ordering::Release);
        crate::backend::apply_floating_live_sync(
            &win,
            crate::floating::FloatingLiveSync {
                visual_alpha: Some(128),
                request_redraw: false,
                ..Default::default()
            },
        );
        assert!(!redraw_flag.load(Ordering::Acquire));

        crate::backend::apply_floating_live_sync(
            &win,
            crate::floating::FloatingLiveSync {
                visual_alpha: Some(128),
                request_redraw: true,
                ..Default::default()
            },
        );
        assert!(redraw_flag.load(Ordering::Acquire));

        redraw_flag.store(false, Ordering::Release);
        crate::backend::apply_floating_live_sync(
            &win,
            crate::floating::FloatingLiveSync {
                visual_stealth: Some(true),
                request_redraw: true,
                ..Default::default()
            },
        );
        assert!(redraw_flag.load(Ordering::Acquire));

        redraw_flag.store(false, Ordering::Release);
        crate::backend::apply_floating_live_sync(
            &win,
            crate::floating::FloatingLiveSync {
                visible: Some(true),
                request_redraw: false,
                ..Default::default()
            },
        );
        assert!(redraw_flag.load(Ordering::Acquire));
    }

    fn make_test_win32_window() -> (NativeWindow, Arc<AtomicBool>) {
        let redraw_flag = Arc::new(AtomicBool::new(false));
        let win = NativeWindow::from_win32(Win32Window::new(
            0,
            0,
            false,
            Arc::new(AtomicU32::new(CursorIcon::Default.to_u32())),
            Arc::new(AtomicBool::new(false)),
            Arc::new(AtomicBool::new(false)),
            Arc::new(Mutex::new(Win32WindowGeometryControl::default())),
            Arc::clone(&redraw_flag),
            Arc::new(AtomicBool::new(false)),
        ));
        (win, redraw_flag)
    }

    #[test]
    fn content_shield_live_sync_defers_iconic_disable_while_cloaked_or_pending_clean_present() {
        use std::sync::atomic::Ordering;

        let (win, redraw_flag) = make_test_win32_window();
        let cfg = crate::window::WindowConfig::default();
        let mut state = crate::PlatformState::new(
            &cfg,
            crate::Extent::new(1280, 720),
            crate::PresentWaitPolicy::from_extensions(&[]),
        );
        let spec = IconicPlaceholderSpec::solid([18, 22, 28, 255]);

        assert!(!win.set_iconic_representation(true, Some(spec)));
        assert!(win.is_iconic_representation_enabled());
        win.set_dwm_cloaked(true);
        win.set_needs_clean_present_before_uncloak(true);
        redraw_flag.store(false, Ordering::Release);

        crate::backend::apply_content_shield_live_sync(
            &win,
            &mut state,
            &crate::content_shield::PendingShieldLiveSync {
                active: Some(false),
                ..Default::default()
            },
        );
        assert!(
            win.is_iconic_representation_enabled(),
            "Iconic representation must stay enabled while cloaked or pending clean present"
        );
        assert!(win.is_dwm_cloaked());
        assert!(win.needs_clean_present_before_uncloak());
        assert!(redraw_flag.load(Ordering::Acquire));

        win.set_dwm_cloaked(false);
        assert!(win.needs_clean_present_before_uncloak());
        crate::backend::apply_content_shield_live_sync(
            &win,
            &mut state,
            &crate::content_shield::PendingShieldLiveSync {
                active: Some(false),
                ..Default::default()
            },
        );
        assert!(win.is_iconic_representation_enabled());

        win.set_needs_clean_present_before_uncloak(false);
        crate::backend::apply_content_shield_live_sync(
            &win,
            &mut state,
            &crate::content_shield::PendingShieldLiveSync {
                active: Some(false),
                arm_cloaked_reveal: Some(false),
                ..Default::default()
            },
        );
        assert!(win.is_iconic_representation_enabled());
        assert!(win.is_dwm_cloaked());
        assert!(win.needs_clean_present_before_uncloak());

        redraw_flag.store(false, Ordering::Release);
        crate::backend::apply_content_shield_live_sync(
            &win,
            &mut state,
            &crate::content_shield::PendingShieldLiveSync {
                active: Some(false),
                immediate_cloak_hide: true,
                ..Default::default()
            },
        );
        assert!(!redraw_flag.load(Ordering::Acquire));
        assert!(win.is_dwm_cloaked());
        assert!(win.is_iconic_representation_enabled());
    }

    #[test]
    fn content_shield_live_sync_deactivation_while_obscured_arms_cloak_and_keeps_iconic() {
        let (win, _redraw_flag) = make_test_win32_window();
        let cfg = crate::window::WindowConfig::default();
        let mut state = crate::PlatformState::new(
            &cfg,
            crate::Extent::new(1280, 720),
            crate::PresentWaitPolicy::from_extensions(&[]),
        );
        let spec = IconicPlaceholderSpec::solid([20, 24, 30, 255]);

        crate::backend::apply_content_shield_live_sync(
            &win,
            &mut state,
            &crate::content_shield::PendingShieldLiveSync {
                active: Some(true),
                iconic_spec: Some(spec),
                ..Default::default()
            },
        );
        assert!(win.is_iconic_representation_enabled());
        assert!(!win.is_dwm_cloaked());
        assert!(!win.needs_clean_present_before_uncloak());

        state.occluded = true;
        state.pacer.set_occluded(true);
        crate::backend::apply_content_shield_live_sync(
            &win,
            &mut state,
            &crate::content_shield::PendingShieldLiveSync {
                active: Some(false),
                ..Default::default()
            },
        );
        assert!(win.is_dwm_cloaked());
        assert!(win.needs_clean_present_before_uncloak());
        assert!(
            win.is_iconic_representation_enabled(),
            "Iconic representation must remain enabled until uncloak after obscured deactivation"
        );
    }

    #[test]
    fn content_shield_live_sync_foreground_deactivation_and_ordinary_window_zero_intrusion() {
        use std::sync::atomic::Ordering;

        let (win, redraw_flag) = make_test_win32_window();
        let cfg = crate::window::WindowConfig::default();
        let mut state = crate::PlatformState::new(
            &cfg,
            crate::Extent::new(1280, 720),
            crate::PresentWaitPolicy::from_extensions(&[]),
        );
        let spec = IconicPlaceholderSpec::solid([16, 20, 24, 255]);
        let _ = win.set_iconic_representation(true, Some(spec));
        redraw_flag.store(false, Ordering::Release);

        crate::backend::apply_content_shield_live_sync(
            &win,
            &mut state,
            &crate::content_shield::PendingShieldLiveSync {
                active: Some(false),
                ..Default::default()
            },
        );
        assert!(!win.is_iconic_representation_enabled());
        assert!(!win.is_dwm_cloaked());
        assert!(!win.needs_clean_present_before_uncloak());
        assert!(redraw_flag.load(Ordering::Acquire));

        let (ordinary_win, ordinary_redraw) = make_test_win32_window();
        let mut hidden_state = crate::PlatformState::new(
            &cfg,
            crate::Extent::new(1280, 720),
            crate::PresentWaitPolicy::from_extensions(&[]),
        );
        hidden_state.visible = false;
        hidden_state.minimized = true;
        hidden_state.occluded = true;
        hidden_state.pacer.set_visible(false);

        crate::backend::apply_content_shield_live_sync(
            &ordinary_win,
            &mut hidden_state,
            &crate::content_shield::PendingShieldLiveSync {
                active: Some(false),
                ..Default::default()
            },
        );
        assert!(!ordinary_win.is_dwm_cloaked());
        assert!(!ordinary_win.needs_clean_present_before_uncloak());
        assert!(!ordinary_win.is_iconic_representation_enabled());
        assert!(!ordinary_redraw.load(Ordering::Acquire));
    }
}
