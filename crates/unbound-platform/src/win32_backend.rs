use crate::backend::push_coalesced_event;
use crate::window::{PlatformEvent, WindowConfig};

pub const MK_LBUTTON_MASK: usize = 0x0001;
pub const MK_RBUTTON_MASK: usize = 0x0002;
pub const MK_MBUTTON_MASK: usize = 0x0010;
pub const MK_XBUTTON1_MASK: usize = 0x0020;
pub const MK_XBUTTON2_MASK: usize = 0x0040;
pub const MK_TRACKED_BUTTONS_MASK: usize = MK_LBUTTON_MASK | MK_RBUTTON_MASK | MK_MBUTTON_MASK;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CancelModePlan {
    pub release_capture: bool,
    pub emit_capture_lost: bool,
}

#[must_use]
pub const fn resolve_cancel_mode_action(
    has_capture: bool,
    mouse_down_inside: bool,
    pressed_mouse_mask: usize,
) -> CancelModePlan {
    CancelModePlan {
        release_capture: has_capture,
        emit_capture_lost: has_capture || mouse_down_inside || pressed_mouse_mask != 0,
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MouseMoveHealPlan {
    pub released_buttons: Vec<crate::window::MouseButton>,
    pub should_release_capture: bool,
    pub emit_capture_lost: bool,
    pub next_pressed_mask: usize,
    pub next_mouse_down_inside: bool,
}

#[must_use]
pub fn resolve_mouse_move_heal(
    wparam_raw: usize,
    has_capture: bool,
    mouse_down_inside: bool,
    pressed_mouse_mask: usize,
) -> MouseMoveHealPlan {
    let tracked_mask = pressed_mouse_mask
        | if mouse_down_inside {
            MK_LBUTTON_MASK
        } else {
            0
        };
    let physical_tracked = wparam_raw & MK_TRACKED_BUTTONS_MASK;
    let physical_any = wparam_raw & (MK_TRACKED_BUTTONS_MASK | MK_XBUTTON1_MASK | MK_XBUTTON2_MASK);
    let stale_mask = tracked_mask & !physical_tracked;

    let mut released_buttons = Vec::new();
    if (stale_mask & MK_LBUTTON_MASK) != 0 {
        released_buttons.push(crate::window::MouseButton::Left);
    }
    if (stale_mask & MK_RBUTTON_MASK) != 0 {
        released_buttons.push(crate::window::MouseButton::Right);
    }
    if (stale_mask & MK_MBUTTON_MASK) != 0 {
        released_buttons.push(crate::window::MouseButton::Middle);
    }

    let should_release_capture = has_capture && physical_any == 0;
    let emit_capture_lost = should_release_capture || stale_mask != 0;
    let next_pressed_mask = tracked_mask & physical_tracked;
    let next_mouse_down_inside = (next_pressed_mask & MK_LBUTTON_MASK) != 0;

    MouseMoveHealPlan {
        released_buttons,
        should_release_capture,
        emit_capture_lost,
        next_pressed_mask,
        next_mouse_down_inside,
    }
}

#[must_use]
pub const fn should_show_no_activate(config: &WindowConfig) -> bool {
    config.floating_policy.no_activate
}

#[must_use]
pub const fn should_suppress_mouse_activate(
    role: crate::floating::WindowRole,
    no_activate: bool,
) -> bool {
    !matches!(role, crate::floating::WindowRole::Standard) && no_activate
}

#[must_use]
pub const fn should_swallow_sys_key_up(vk: u16) -> bool {
    matches!(vk, 0x12 | 0xA4 | 0xA5)
}

#[must_use]
pub const fn should_swallow_sys_command(wparam_raw: usize) -> bool {
    ((wparam_raw & 0xFFF0) as u32) == 0xF100
}

#[must_use]
pub const fn is_alt_space_sys_command(wparam_raw: usize, lparam_raw: isize) -> bool {
    ((wparam_raw & 0xFFF0) as u32) == 0xF100 && lparam_raw == 0x20
}

#[must_use]
pub const fn should_attach_win32_a11y_before_show(config: &WindowConfig) -> bool {
    crate::backend::should_enable_window_a11y(config)
}

#[cfg_attr(not(windows), allow(dead_code))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct DeferredWindowIntegrations {
    accept_file_drops: bool,
    attached: bool,
}

#[cfg_attr(not(windows), allow(dead_code))]
impl DeferredWindowIntegrations {
    #[must_use]
    pub(crate) const fn new(accept_file_drops: bool, deferred: bool) -> Self {
        Self {
            accept_file_drops,
            attached: !deferred,
        }
    }

    #[must_use]
    pub(crate) fn poll_attach_after_reveal(&mut self, window_visible: bool) -> Option<bool> {
        if self.attached || !window_visible {
            return None;
        }
        self.attached = true;
        Some(self.accept_file_drops)
    }

    #[must_use]
    #[cfg(test)]
    pub(crate) const fn is_attached(&self) -> bool {
        self.attached
    }
}

#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) mod style_bits {
    pub const WS_OVERLAPPED: u32 = 0x0000_0000;
    #[allow(dead_code)]
    pub const WS_POPUP: u32 = 0x8000_0000;
    pub const WS_CLIPSIBLINGS: u32 = 0x0400_0000;
    pub const WS_CLIPCHILDREN: u32 = 0x0200_0000;
    pub const WS_CAPTION: u32 = 0x00C0_0000;
    pub const WS_SYSMENU: u32 = 0x0008_0000;
    pub const WS_THICKFRAME: u32 = 0x0004_0000;
    pub const WS_MINIMIZEBOX: u32 = 0x0002_0000;
    pub const WS_MAXIMIZEBOX: u32 = 0x0001_0000;
    pub const WS_OVERLAPPEDWINDOW: u32 =
        WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_THICKFRAME | WS_MINIMIZEBOX | WS_MAXIMIZEBOX;
    #[cfg(test)]
    pub const CS_VREDRAW: u32 = 0x0001;
    #[cfg(test)]
    pub const CS_HREDRAW: u32 = 0x0002;
    #[cfg(test)]
    pub const CS_OWNDC: u32 = 0x0020;
    #[cfg(test)]
    pub const CS_CLASSDC: u32 = 0x0040;

    pub const WS_EX_APPWINDOW: u32 = 0x0004_0000;
    pub const WS_EX_NOREDIRECTIONBITMAP: u32 = 0x0020_0000;

    #[must_use]
    pub const fn should_use_no_redirection_bitmap(config: &crate::window::WindowConfig) -> bool {
        config.win32_no_redirection_bitmap
            && matches!(config.role, crate::floating::WindowRole::Standard)
            && !config.floating_policy.click_through
    }

    #[must_use]
    #[cfg_attr(not(windows), allow(dead_code))]
    pub(crate) fn compute_window_ex_style(config: &crate::window::WindowConfig) -> u32 {
        use crate::floating::{WIN32_WS_EX_LAYERED, WIN32_WS_EX_TOPMOST, WIN32_WS_EX_TRANSPARENT};
        if config.role != crate::floating::WindowRole::Standard {
            return config.floating_policy.win32_ex_style_bits();
        }
        let mut bits = WS_EX_APPWINDOW;
        if config.floating_policy.always_on_top {
            bits |= WIN32_WS_EX_TOPMOST;
        }
        if config.floating_policy.click_through {
            bits |= WIN32_WS_EX_LAYERED | WIN32_WS_EX_TRANSPARENT;
        }
        if should_use_no_redirection_bitmap(config) {
            bits |= WS_EX_NOREDIRECTIONBITMAP;
        }
        bits
    }

    #[must_use]
    pub const fn should_use_layered_ghost_class(
        role: crate::floating::WindowRole,
        policy: crate::floating::FloatingWindowPolicy,
    ) -> bool {
        matches!(role, crate::floating::WindowRole::Ghost) || policy.click_through
    }

    #[cfg(test)]
    #[must_use]
    pub const fn window_class_style_bits(use_ghost_class: bool) -> u32 {
        if use_ghost_class {
            CS_HREDRAW | CS_VREDRAW
        } else {
            0
        }
    }
}

#[must_use]
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) const fn should_accept_file_drops(config: &WindowConfig) -> bool {
    crate::backend::should_register_file_drop(config)
}

#[must_use]
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn resolve_deferred_maximized_bounds(
    config_normal_bounds: Option<crate::ScreenRect>,
    current_outer: Option<crate::ScreenRect>,
    work_area: (i32, i32, i32, i32),
) -> (Option<crate::ScreenRect>, crate::ScreenRect) {
    let preserved_normal = config_normal_bounds.or(current_outer);
    let work_w = (work_area.2 - work_area.0).max(1) as u32;
    let work_h = (work_area.3 - work_area.1).max(1) as u32;
    let maximized_work_rect = crate::ScreenRect::new(work_area.0, work_area.1, work_w, work_h);
    (preserved_normal, maximized_work_rect)
}

#[must_use]
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) const fn win32_nchittest_passthrough(click_through: bool) -> Option<isize> {
    if click_through { Some(-1) } else { None }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) enum BorderlessNcAction {
    Return(isize),
    PassThroughWithoutCaption,
    PassThrough,
}

#[must_use]
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) const fn resolve_borderless_nc_action(
    msg: u32,
    decorations: bool,
) -> BorderlessNcAction {
    if decorations {
        return BorderlessNcAction::PassThrough;
    }
    match msg {
        0x0085 | 0x00AE | 0x00AF => BorderlessNcAction::Return(0),
        0x0014 => BorderlessNcAction::Return(1),
        0x000C | 0x0080 | 0x0086 => BorderlessNcAction::PassThroughWithoutCaption,
        _ => BorderlessNcAction::PassThrough,
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) enum Win32PaintAction {
    ValidateOnly,
    ValidateAndRequestRedraw,
}

#[must_use]
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) const fn resolve_win32_paint_action(
    is_iconic: bool,
    is_destroyed: bool,
) -> Win32PaintAction {
    if is_iconic || is_destroyed {
        Win32PaintAction::ValidateOnly
    } else {
        Win32PaintAction::ValidateAndRequestRedraw
    }
}

#[must_use]
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn should_emit_wallpaper_changed_for_message(
    msg: u32,
    wparam: usize,
    setting_area: Option<&str>,
) -> bool {
    const WM_SYSCOLORCHANGE_ID: u32 = 0x0015;
    const WM_SETTINGCHANGE_ID: u32 = 0x001A;
    const SPI_SETDESKWALLPAPER_ID: usize = 0x0014;

    match msg {
        WM_SYSCOLORCHANGE_ID => true,
        WM_SETTINGCHANGE_ID => {
            wparam == SPI_SETDESKWALLPAPER_ID
                || setting_area.is_some_and(|s| {
                    s.eq_ignore_ascii_case("Wallpaper") || s.eq_ignore_ascii_case("Colors")
                })
        }
        _ => false,
    }
}

#[must_use]
pub fn should_check_locale_format_for_message(msg: u32, setting_area: Option<&str>) -> bool {
    const WM_SETTINGCHANGE_ID: u32 = 0x001A;
    msg == WM_SETTINGCHANGE_ID && setting_area.is_some_and(|s| s.eq_ignore_ascii_case("intl"))
}

#[must_use]
pub fn update_cached_date_time_format(
    cached: &mut Option<crate::system_date_time::PlatformDateTimeFormat>,
    current: crate::system_date_time::PlatformDateTimeFormat,
) -> bool {
    if cached.as_ref() == Some(&current) {
        return false;
    }
    *cached = Some(current);
    true
}

pub const WIN32_WTS_CONSOLE_DISCONNECT: usize = 0x2;
pub const WIN32_WTS_REMOTE_DISCONNECT: usize = 0x4;
pub const WIN32_WTS_SESSION_LOGOFF: usize = 0x6;
pub const WIN32_WTS_SESSION_LOCK: usize = 0x7;
pub const WIN32_WTS_SESSION_UNLOCK: usize = 0x8;

pub const WIN32_PBT_APMSUSPEND: usize = 0x0004;
pub const WIN32_PBT_APMRESUMECRITICAL: usize = 0x0006;
pub const WIN32_PBT_APMRESUMESUSPEND: usize = 0x0007;
pub const WIN32_PBT_APMRESUMEAUTOMATIC: usize = 0x0012;

pub const WIN32_SIZE_RESTORED: u32 = 0;
pub const WIN32_SIZE_MINIMIZED: u32 = 1;
pub const WIN32_SIZE_MAXIMIZED: u32 = 2;

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Win32NcMinButtonAction {
    PassThrough,
    DirectMinimize,
    EmitMinimizeRequested,
}

#[must_use]
pub const fn resolve_win32_nc_min_button_action(
    decorations: bool,
    policy: crate::content_shield::WindowContentShieldPolicy,
) -> Win32NcMinButtonAction {
    if decorations {
        return Win32NcMinButtonAction::PassThrough;
    }
    if policy.should_intercept_nc_minimize() {
        Win32NcMinButtonAction::EmitMinimizeRequested
    } else {
        Win32NcMinButtonAction::DirectMinimize
    }
}

#[must_use]
pub const fn classify_wts_session_change(
    wparam: usize,
) -> Option<crate::window::SystemSessionEvent> {
    use crate::window::SystemSessionEvent;
    match wparam {
        WIN32_WTS_SESSION_LOCK => Some(SystemSessionEvent::SessionLocked),
        WIN32_WTS_SESSION_UNLOCK => Some(SystemSessionEvent::SessionUnlocked),
        WIN32_WTS_CONSOLE_DISCONNECT | WIN32_WTS_REMOTE_DISCONNECT | WIN32_WTS_SESSION_LOGOFF => {
            Some(SystemSessionEvent::SessionSwitched)
        }
        _ => None,
    }
}

#[must_use]
pub const fn classify_power_broadcast(wparam: usize) -> Option<crate::window::SystemSessionEvent> {
    use crate::window::SystemSessionEvent;
    match wparam {
        WIN32_PBT_APMSUSPEND => Some(SystemSessionEvent::PowerSuspending),
        WIN32_PBT_APMRESUMECRITICAL | WIN32_PBT_APMRESUMESUSPEND | WIN32_PBT_APMRESUMEAUTOMATIC => {
            Some(SystemSessionEvent::PowerResumed)
        }
        _ => None,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Win32SizeTransition {
    EnteredMinimized,
    NoOp,
    Updated {
        was_minimized: bool,
        exited_minimized: bool,
        resized: bool,
    },
}

#[must_use]
pub fn enqueue_win32_size_event(
    events: &mut Vec<PlatformEvent>,
    minimized: &mut bool,
    size_type: u32,
    width: u32,
    height: u32,
    is_iconic: bool,
) -> Win32SizeTransition {
    if size_type == WIN32_SIZE_MINIMIZED {
        if !std::mem::replace(minimized, true) {
            push_coalesced_event(events, PlatformEvent::Minimized(true));
            return Win32SizeTransition::EnteredMinimized;
        }
        return Win32SizeTransition::NoOp;
    }
    let was_minimized = *minimized;
    let exited_minimized = (size_type == WIN32_SIZE_RESTORED || size_type == WIN32_SIZE_MAXIMIZED)
        && std::mem::replace(minimized, false);
    if exited_minimized {
        push_coalesced_event(events, PlatformEvent::Minimized(false));
    }
    let resized = if !is_iconic && width > 0 && height > 0 {
        push_coalesced_event(
            events,
            PlatformEvent::Resized(crate::resize::Extent::new(width, height)),
        );
        true
    } else {
        false
    };
    Win32SizeTransition::Updated {
        was_minimized,
        exited_minimized,
        resized,
    }
}

#[must_use]
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) const fn should_post_wake_on_size_change(
    width: u32,
    height: u32,
    in_modal_loop: bool,
) -> bool {
    width > 0 && height > 0 && !in_modal_loop
}

#[cfg_attr(
    not(windows),
    expect(dead_code, reason = "仅在 Win32 模态循环定时器回调中使用")
)]
pub(crate) const MODAL_RENDER_TIMER_ID: usize = 0x5542_4D52;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(
    not(windows),
    expect(dead_code, reason = "仅在 Win32 模态循环帧调度中使用")
)]
pub(crate) enum ModalFrameTrigger {
    Resize,
    Tick,
}

#[must_use]
#[cfg_attr(
    all(not(windows), not(test)),
    expect(dead_code, reason = "仅在 Win32 后端与单元测试中使用")
)]
pub(crate) fn modal_render_timer_interval_ms(refresh_hz: Option<f32>) -> u32 {
    let Some(hz) = refresh_hz else {
        return 10;
    };
    if !hz.is_finite() || hz <= 0.0 {
        return 10;
    }
    ((1000.0 / f64::from(hz)).floor() as u32).clamp(10, 16)
}

#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) type BorderlessNcCalcSizeAction = crate::resize::NcCalcSizeAction;

#[must_use]
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) const fn resolve_borderless_nccalcsize_action(
    decorations: bool,
    is_iconic: bool,
    is_fullscreen: bool,
    is_zoomed: bool,
    wparam_non_zero: bool,
    anchor: crate::resize::ResizeAnchor,
) -> BorderlessNcCalcSizeAction {
    crate::resize::resolve_nccalcsize_action(
        decorations,
        is_iconic,
        is_fullscreen,
        is_zoomed,
        wparam_non_zero,
        anchor,
    )
}

#[must_use]
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn compute_window_style(config: &WindowConfig) -> u32 {
    use style_bits::{
        WS_CAPTION, WS_CLIPCHILDREN, WS_CLIPSIBLINGS, WS_MINIMIZEBOX, WS_OVERLAPPED,
        WS_OVERLAPPEDWINDOW, WS_POPUP, WS_SYSMENU,
    };
    if config.role == crate::floating::WindowRole::Ghost {
        return WS_POPUP | WS_CLIPSIBLINGS | WS_CLIPCHILDREN;
    }
    if config.resizable {
        WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN
    } else {
        WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX | WS_CLIPCHILDREN
    }
}

#[must_use]
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn duration_to_win32_relative_due_time(wait: std::time::Duration) -> i64 {
    if wait.is_zero() {
        return 0;
    }
    let ticks_100ns = (wait.as_nanos() / 100).clamp(1, i64::MAX as u128);
    -(ticks_100ns as i64)
}

#[must_use]
#[cfg_attr(
    all(not(windows), not(test)),
    expect(dead_code, reason = "Windows 后端事件循环专用，跨平台单测覆盖")
)]
pub(crate) fn resolve_owned_window_parent_index(
    owner: Option<crate::windows::WindowId>,
    candidates: &[(crate::windows::WindowId, bool)],
) -> Option<usize> {
    let owner_id = owner?;
    candidates
        .iter()
        .position(|&(id, destroyed)| id == owner_id && !destroyed)
}

#[cfg(windows)]
mod win32 {
    use std::sync::Arc;
    use std::time::Instant;

    use crate::a11y_platform::PlatformA11y;
    use crate::backend::{
        Flow, PlatformApp, apply_content_shield_live_sync, apply_floating_live_sync,
        is_outbound_drag_capture_isolated, pump_a11y, push_coalesced_event,
        should_emit_capture_lost_with_drag, should_emit_nc_mouse_leave_sentinel,
        should_suppress_mouse_leave,
    };
    use crate::native_window::NativeWindow;
    use crate::win32_window::Window;
    use crate::window::{PlatformError, PlatformEvent, PlatformState, WindowConfig};

    use super::{
        BorderlessNcAction, BorderlessNcCalcSizeAction, MK_LBUTTON_MASK, MK_MBUTTON_MASK,
        MK_RBUTTON_MASK, Win32PaintAction, compute_window_style,
        duration_to_win32_relative_due_time, is_alt_space_sys_command,
        resolve_borderless_nc_action, resolve_borderless_nccalcsize_action,
        resolve_cancel_mode_action, resolve_deferred_maximized_bounds, resolve_mouse_move_heal,
        resolve_win32_paint_action, should_accept_file_drops, should_show_no_activate,
        should_suppress_mouse_activate, should_swallow_sys_command, should_swallow_sys_key_up,
        win32_nchittest_passthrough,
    };
    use core::ffi::c_void;
    use std::cell::RefCell;
    use std::path::PathBuf;
    use std::rc::Rc;
    use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU8, AtomicU32, Ordering};
    use std::time::Duration;

    use ::windows::Win32::Foundation::{
        COLORREF, CloseHandle, HANDLE, HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM,
    };
    use ::windows::Win32::Graphics::Gdi::{
        ClientToScreen, GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint,
        MonitorFromWindow, ScreenToClient, ValidateRect,
    };
    use ::windows::Win32::System::DataExchange::{
        AddClipboardFormatListener, GetClipboardSequenceNumber, RemoveClipboardFormatListener,
    };
    use ::windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
    use ::windows::Win32::System::Ole::{OleInitialize, OleUninitialize};
    use ::windows::Win32::System::Registry::{
        HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RRF_RT_REG_SZ, RegGetValueW,
    };
    use ::windows::Win32::System::RemoteDesktop::{
        NOTIFY_FOR_THIS_SESSION, WTSRegisterSessionNotification, WTSUnRegisterSessionNotification,
    };
    use ::windows::Win32::UI::Controls::WM_MOUSELEAVE;
    use ::windows::Win32::UI::HiDpi::{
        AdjustWindowRectExForDpi, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, GetDpiForSystem,
        SetProcessDpiAwarenessContext,
    };
    use ::windows::Win32::UI::Input::Ime::{
        GCS_COMPSTR, GCS_CURSORPOS, GCS_RESULTSTR, HIMC, IME_COMPOSITION_STRING, IMECHARPOSITION,
        IMR_QUERYCHARPOSITION, ImmGetCompositionStringW, ImmGetContext, ImmGetDescriptionW,
        ImmReleaseContext,
    };
    use ::windows::Win32::UI::Input::KeyboardAndMouse::{
        GetCapture, GetFocus, GetKeyState, GetKeyboardLayout, GetKeyboardState, MAPVK_VSC_TO_VK,
        MapVirtualKeyW, ReleaseCapture, SetCapture, TME_LEAVE, TME_NONCLIENT, TRACKMOUSEEVENT,
        ToUnicode, TrackMouseEvent, VK_APPS, VK_BACK, VK_CAPITAL, VK_CONTROL, VK_DELETE, VK_DOWN,
        VK_END, VK_ESCAPE, VK_F1, VK_F24, VK_HOME, VK_INSERT, VK_LEFT, VK_LWIN, VK_MENU, VK_NEXT,
        VK_PRIOR, VK_PROCESSKEY, VK_RETURN, VK_RIGHT, VK_RWIN, VK_SHIFT, VK_SPACE, VK_TAB, VK_UP,
    };
    use ::windows::Win32::UI::Shell::{DragFinish, DragQueryFileW, DragQueryPoint, HDROP};
    use ::windows::Win32::UI::WindowsAndMessaging::{
        CREATESTRUCTW, CS_HREDRAW, CS_VREDRAW, CW_USEDEFAULT, CreateWindowExW, DefWindowProcW,
        DestroyWindow, DispatchMessageW, GWL_EXSTYLE, GWL_STYLE, GWLP_USERDATA, GetClientRect,
        GetCursorPos, GetWindowLongPtrW, GetWindowRect, HTBOTTOM, HTBOTTOMLEFT, HTBOTTOMRIGHT,
        HTCLIENT, HTCLOSE, HTLEFT, HTMAXBUTTON, HTMINBUTTON, HTRIGHT, HTTOP, HTTOPLEFT, HTTOPRIGHT,
        HTTRANSPARENT, HWND_TOPMOST, IDC_ARROW, IsChild, IsIconic, IsZoomed, KillTimer, LWA_ALPHA,
        LoadCursorW, MA_NOACTIVATE, MINMAXINFO, MSG, MWMO_INPUTAVAILABLE,
        MsgWaitForMultipleObjectsEx, NCCALCSIZE_PARAMS, PM_REMOVE, PeekMessageW, PostMessageW,
        QS_ALLINPUT, RegisterClassExW, SC_KEYMENU, SIZE_MINIMIZED, SW_MAXIMIZE, SW_MINIMIZE,
        SW_RESTORE, SW_SHOW, SW_SHOWNOACTIVATE, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOZORDER,
        SetLayeredWindowAttributes, SetTimer, SetWindowLongPtrW, SetWindowPos, ShowWindow,
        TranslateMessage, WA_INACTIVE, WINDOW_EX_STYLE, WINDOW_STYLE, WM_ACTIVATE, WM_CANCELMODE,
        WM_CAPTURECHANGED, WM_CHAR, WM_CLIPBOARDUPDATE, WM_CLOSE, WM_DESTROY, WM_DISPLAYCHANGE,
        WM_DPICHANGED, WM_DROPFILES, WM_ENTERMENULOOP, WM_ENTERSIZEMOVE, WM_ERASEBKGND,
        WM_EXITMENULOOP, WM_EXITSIZEMOVE, WM_GETMINMAXINFO, WM_IME_COMPOSITION,
        WM_IME_ENDCOMPOSITION, WM_IME_NOTIFY, WM_IME_REQUEST, WM_IME_SETCONTEXT,
        WM_IME_STARTCOMPOSITION, WM_KEYDOWN, WM_KEYUP, WM_KILLFOCUS, WM_LBUTTONDOWN, WM_LBUTTONUP,
        WM_MBUTTONDOWN, WM_MBUTTONUP, WM_MOUSEACTIVATE, WM_MOUSEHWHEEL, WM_MOUSEMOVE,
        WM_MOUSEWHEEL, WM_MOVE, WM_NCACTIVATE, WM_NCCALCSIZE, WM_NCCREATE, WM_NCHITTEST,
        WM_NCLBUTTONDOWN, WM_NCLBUTTONUP, WM_NCMOUSELEAVE, WM_NCMOUSEMOVE, WM_NCPAINT, WM_PAINT,
        WM_POWERBROADCAST, WM_QUIT, WM_RBUTTONDOWN, WM_RBUTTONUP, WM_SETCURSOR, WM_SETFOCUS,
        WM_SETICON, WM_SETTEXT, WM_SETTINGCHANGE, WM_SHOWWINDOW, WM_SIZE, WM_SIZING, WM_SYSCHAR,
        WM_SYSCOLORCHANGE, WM_SYSCOMMAND, WM_SYSKEYDOWN, WM_SYSKEYUP, WM_THEMECHANGED, WM_TIMER,
        WM_WINDOWPOSCHANGED, WM_WTSSESSION_CHANGE, WM_XBUTTONDOWN, WM_XBUTTONUP, WNDCLASSEXW,
        WS_EX_LAYERED, WS_SYSMENU,
    };
    use ::windows::core::{BOOL, PCWSTR, s, w};

    use crate::heartbeat::{MainLoopHeartbeat, MainLoopPhase};
    use crate::pacing::PresentWaitPolicy;
    use crate::resize::Extent;
    use crate::win32_window::{CursorIcon, WM_APP_WAKE};
    use crate::window::{
        ButtonState, ImeEvent, Modifiers, MouseButton, PlatformKey, WindowPosition, apply,
        resolve_window_placement,
    };

    const INFINITE_TIMEOUT: u32 = u32::MAX;
    const WM_NCUAHDRAWCAPTION: u32 = 0x00AE;
    const WM_NCUAHDRAWFRAME: u32 = 0x00AF;
    const WM_DWMCOLORIZATIONCOLORCHANGED: u32 = 0x0320;

    const CREATE_WAITABLE_TIMER_HIGH_RESOLUTION: u32 = 0x0000_0002;
    const TIMER_ALL_ACCESS: u32 = 0x001F_0003;
    const HIGH_RES_MIN_WAIT: Duration = Duration::from_micros(250);

    type CreateWaitableTimerExWFn =
        unsafe extern "system" fn(*const c_void, PCWSTR, u32, u32) -> HANDLE;
    type SetWaitableTimerFn = unsafe extern "system" fn(
        HANDLE,
        *const i64,
        i32,
        *const c_void,
        *const c_void,
        BOOL,
    ) -> BOOL;

    struct HighResWaitableTimer {
        handle: HANDLE,
        set_waitable_timer: SetWaitableTimerFn,
    }

    impl HighResWaitableTimer {
        fn try_create() -> Option<Self> {
            // SAFETY: `kernel32.dll` 常驻所有 Win32 进程；若符号不存在或系统不支持
            // `CREATE_WAITABLE_TIMER_HIGH_RESOLUTION`，返回空句柄并回退原有等待逻辑。
            unsafe {
                let module = GetModuleHandleW(w!("kernel32.dll")).ok()?;
                let create_proc = GetProcAddress(module, s!("CreateWaitableTimerExW"))?;
                let set_proc = GetProcAddress(module, s!("SetWaitableTimer"))?;
                let create_waitable_timer_ex: CreateWaitableTimerExWFn =
                    core::mem::transmute::<
                        unsafe extern "system" fn() -> isize,
                        CreateWaitableTimerExWFn,
                    >(create_proc);
                let set_waitable_timer: SetWaitableTimerFn = core::mem::transmute::<
                    unsafe extern "system" fn() -> isize,
                    SetWaitableTimerFn,
                >(set_proc);
                let handle = create_waitable_timer_ex(
                    core::ptr::null(),
                    PCWSTR::null(),
                    CREATE_WAITABLE_TIMER_HIGH_RESOLUTION,
                    TIMER_ALL_ACCESS,
                );
                if handle.0.is_null() || handle.0 == (-1isize as *mut c_void) {
                    return None;
                }
                Some(Self {
                    handle,
                    set_waitable_timer,
                })
            }
        }

        fn arm(&self, wait: Duration) -> bool {
            let due_time = duration_to_win32_relative_due_time(wait);
            if due_time == 0 {
                return false;
            }
            // SAFETY: `self.handle` 为本结构体持有的有效定时器句柄，`due_time` 位于当前栈帧。
            unsafe {
                (self.set_waitable_timer)(
                    self.handle,
                    &raw const due_time,
                    0,
                    core::ptr::null(),
                    core::ptr::null(),
                    BOOL(0),
                )
                .as_bool()
            }
        }

        fn handle(&self) -> HANDLE {
            self.handle
        }
    }

    impl Drop for HighResWaitableTimer {
        fn drop(&mut self) {
            if !self.handle.0.is_null() && self.handle.0 != (-1isize as *mut c_void) {
                // SAFETY: 释放由 `CreateWaitableTimerExW` 创建的定时器句柄，仅在 Drop 时调用一次。
                unsafe {
                    let _ = CloseHandle(self.handle);
                }
            }
        }
    }

    fn wait_for_events_or_deadline(
        high_res_timer: Option<&HighResWaitableTimer>,
        wait: Option<Duration>,
    ) {
        let Some(wait) = wait else {
            unsafe {
                let _ = MsgWaitForMultipleObjectsEx(
                    None,
                    INFINITE_TIMEOUT,
                    QS_ALLINPUT,
                    MWMO_INPUTAVAILABLE,
                );
            }
            return;
        };

        if let Some(timer) = high_res_timer {
            if wait <= HIGH_RES_MIN_WAIT {
                return;
            }
            if timer.arm(wait) {
                let handles = [timer.handle()];
                unsafe {
                    let _ = MsgWaitForMultipleObjectsEx(
                        Some(handles.as_slice()),
                        INFINITE_TIMEOUT,
                        QS_ALLINPUT,
                        MWMO_INPUTAVAILABLE,
                    );
                }
                return;
            }
        }

        if wait <= Duration::from_millis(1) {
            return;
        }
        let timeout_ms = wait.as_millis().min(u128::from(INFINITE_TIMEOUT - 1)) as u32;
        unsafe {
            let _ = MsgWaitForMultipleObjectsEx(None, timeout_ms, QS_ALLINPUT, MWMO_INPUTAVAILABLE);
        }
    }

    #[cfg(test)]
    pub(crate) const MODAL_FRAME_MIN_INTERVAL: std::time::Duration = std::time::Duration::ZERO;

    std::thread_local! {
        static MODAL_FRAME_CALLBACK: std::cell::Cell<Option<*mut dyn FnMut(HWND, super::ModalFrameTrigger)>> = const { std::cell::Cell::new(None) };
        static MODAL_FRAME_BUSY: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    }

    struct ModalDispatchGuard;

    impl ModalDispatchGuard {
        fn install<'a>(cb: &'a mut dyn FnMut(HWND, super::ModalFrameTrigger)) -> Self {
            // SAFETY: 裸指针仅在当前栈帧 `ModalDispatchGuard` 存活期内有效，`Drop` 时无条件清空。
            let raw: *mut dyn FnMut(HWND, super::ModalFrameTrigger) = unsafe {
                core::mem::transmute::<
                    &'a mut dyn FnMut(HWND, super::ModalFrameTrigger),
                    *mut (dyn FnMut(HWND, super::ModalFrameTrigger) + 'static),
                >(cb)
            };
            MODAL_FRAME_CALLBACK.with(|slot| slot.set(Some(raw)));
            Self
        }
    }

    impl Drop for ModalDispatchGuard {
        fn drop(&mut self) {
            MODAL_FRAME_CALLBACK.with(|slot| slot.set(None));
        }
    }

    fn trigger_modal_frame(hwnd: HWND, trigger: super::ModalFrameTrigger) {
        let busy = MODAL_FRAME_BUSY.with(|flag| {
            if flag.get() {
                true
            } else {
                flag.set(true);
                false
            }
        });
        if busy {
            return;
        }
        struct ModalBusyResetGuard;
        impl Drop for ModalBusyResetGuard {
            fn drop(&mut self) {
                MODAL_FRAME_BUSY.with(|flag| flag.set(false));
            }
        }
        let _busy_guard = ModalBusyResetGuard;

        let cb_ptr = MODAL_FRAME_CALLBACK.with(std::cell::Cell::get);
        if let Some(ptr) = cb_ptr {
            // SAFETY: `ptr` 由当前线程上层的 `ModalDispatchGuard` 挂载，且 `MODAL_FRAME_BUSY` 已阻止重入。
            unsafe {
                (*ptr)(hwnd, trigger);
            }
        }
    }

    fn enter_modal_render_timer(hwnd: HWND, data: &WindowUserData) {
        let depth = data.modal_timer_depth.get();
        data.modal_timer_depth.set(depth.saturating_add(1));
        if depth == 0 {
            let interval_ms = super::modal_render_timer_interval_ms(
                crate::win32_window::win32::refresh_rate_hz(hwnd.0 as isize),
            );
            // SAFETY: `hwnd` 为当前窗口过程持有的有效窗口句柄，仅在 UI 线程安装模态渲染定时器。
            unsafe {
                let _ = SetTimer(Some(hwnd), super::MODAL_RENDER_TIMER_ID, interval_ms, None);
            }
        }
    }

    fn exit_modal_render_timer(hwnd: HWND, data: &WindowUserData) {
        let depth = data.modal_timer_depth.get();
        if depth > 0 {
            let next = depth - 1;
            data.modal_timer_depth.set(next);
            if next == 0 {
                // SAFETY: `hwnd` 为当前窗口过程持有的有效窗口句柄，仅在 UI 线程销毁模态渲染定时器。
                unsafe {
                    let _ = KillTimer(Some(hwnd), super::MODAL_RENDER_TIMER_ID);
                }
            }
        }
    }

    pub(crate) fn enable_per_monitor_v2_dpi() {
        unsafe {
            let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        }
    }

    fn is_system_dark_mode() -> bool {
        let mut data: u32 = 1;
        let mut size = core::mem::size_of::<u32>() as u32;
        let status = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"),
                w!("AppsUseLightTheme"),
                RRF_RT_REG_DWORD,
                None,
                Some((&raw mut data).cast::<c_void>()),
                Some(&raw mut size),
            )
        };
        status.is_ok() && data == 0
    }

    fn is_system_high_contrast() -> bool {
        let mut buf = [0u16; 32];
        let mut size = core::mem::size_of_val(&buf) as u32;
        // SAFETY: `buf` 已初始化为 32 个 `u16`（64 字节），`size` 与缓冲区字节长度严格一致。
        let status = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                w!("Control Panel\\Accessibility\\HighContrast"),
                w!("Flags"),
                RRF_RT_REG_SZ,
                None,
                Some(buf.as_mut_ptr().cast::<c_void>()),
                Some(&raw mut size),
            )
        };
        if status.is_err() || size < 2 {
            return false;
        }
        let units = (size as usize / 2).min(buf.len());
        let trimmed = &buf[..units];
        let len = trimmed
            .iter()
            .position(|&c| c == 0)
            .unwrap_or(trimmed.len());
        String::from_utf16(&trimmed[..len])
            .ok()
            .and_then(|s| s.trim().parse::<u32>().ok())
            .is_some_and(|flags| (flags & 0x1) != 0)
    }

    fn check_and_emit_monitor_change(hwnd: HWND, data: &WindowUserData) {
        use ::windows::Win32::Graphics::Gdi::{MONITOR_DEFAULTTONEAREST, MonitorFromWindow};
        // SAFETY: `hwnd` 为当前消息所属有效窗口句柄，`MonitorFromWindow` 仅做纯句柄查询，无 I/O。
        let monitor_id = unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) }.0 as isize;
        if monitor_id == 0 {
            return;
        }
        let prev = data.last_monitor.get();
        if prev == 0 {
            data.last_monitor.set(monitor_id);
        } else if prev != monitor_id {
            data.last_monitor.set(monitor_id);
            data.events
                .borrow_mut()
                .push(PlatformEvent::MonitorChanged { monitor_id });
            data.redraw_requested.store(true, Ordering::Release);
        }
    }

    fn read_setting_change_area(lparam: LPARAM) -> Option<String> {
        if lparam.0 == 0 {
            return None;
        }
        let ptr = lparam.0 as *const u16;
        let mut len = 0usize;
        const MAX_LEN: usize = 128;
        // SAFETY: `WM_SETTINGCHANGE` 非零 `lparam` 由系统保证指向 NUL 结尾的 UTF-16 字符串。
        while len < MAX_LEN {
            let ch = unsafe { *ptr.add(len) };
            if ch == 0 {
                break;
            }
            len += 1;
        }
        let slice = unsafe { core::slice::from_raw_parts(ptr, len) };
        Some(String::from_utf16_lossy(slice))
    }

    fn current_modifiers() -> Modifiers {
        unsafe {
            Modifiers {
                shift: (GetKeyState(i32::from(VK_SHIFT.0)) as u16 & 0x8000) != 0,
                control: (GetKeyState(i32::from(VK_CONTROL.0)) as u16 & 0x8000) != 0,
                alt: (GetKeyState(i32::from(VK_MENU.0)) as u16 & 0x8000) != 0,
                meta: ((GetKeyState(i32::from(VK_LWIN.0)) as u16 & 0x8000) != 0)
                    || ((GetKeyState(i32::from(VK_RWIN.0)) as u16 & 0x8000) != 0),
            }
        }
    }

    fn refresh_modifiers(data: &WindowUserData) {
        let mut cached = data.last_modifiers.get();
        if let Some(event) =
            crate::backend::sync_modifiers_if_changed(&mut cached, current_modifiers())
        {
            data.last_modifiers.set(cached);
            data.events.borrow_mut().push(event);
        }
    }

    pub(super) fn translate_vk(vk: u16, scan_code: u32, recover_process_key: bool) -> PlatformKey {
        let vk = if vk == VK_PROCESSKEY.0 && recover_process_key && scan_code != 0 {
            let mapped = unsafe { MapVirtualKeyW(scan_code, MAPVK_VSC_TO_VK) };
            if mapped != 0 && mapped != u32::from(VK_PROCESSKEY.0) {
                mapped as u16
            } else {
                vk
            }
        } else {
            vk
        };
        match vk {
            x if x == VK_RETURN.0 => PlatformKey::Named("Enter".into()),
            x if x == VK_ESCAPE.0 => PlatformKey::Named("Escape".into()),
            x if x == VK_TAB.0 => PlatformKey::Named("Tab".into()),
            x if x == VK_BACK.0 => PlatformKey::Named("Backspace".into()),
            x if x == VK_DELETE.0 => PlatformKey::Named("Delete".into()),
            x if x == VK_LEFT.0 => PlatformKey::Named("ArrowLeft".into()),
            x if x == VK_RIGHT.0 => PlatformKey::Named("ArrowRight".into()),
            x if x == VK_UP.0 => PlatformKey::Named("ArrowUp".into()),
            x if x == VK_DOWN.0 => PlatformKey::Named("ArrowDown".into()),
            x if x == VK_HOME.0 => PlatformKey::Named("Home".into()),
            x if x == VK_END.0 => PlatformKey::Named("End".into()),
            x if x == VK_PRIOR.0 => PlatformKey::Named("PageUp".into()),
            x if x == VK_NEXT.0 => PlatformKey::Named("PageDown".into()),
            x if x == VK_INSERT.0 => PlatformKey::Named("Insert".into()),
            x if x == VK_APPS.0 => PlatformKey::Named("ContextMenu".into()),
            x if x == VK_CAPITAL.0 => PlatformKey::Named("CapsLock".into()),
            x if x == VK_SPACE.0 => PlatformKey::Named("Space".into()),
            x if (VK_F1.0..=VK_F24.0).contains(&x) => {
                PlatformKey::Named(format!("F{}", x - VK_F1.0 + 1))
            }
            _ => {
                let mut key_state = [0u8; 256];
                let mut buf = [0u16; 8];
                if unsafe { GetKeyboardState(&mut key_state) }.is_ok() {
                    key_state[usize::from(VK_CONTROL.0)] = 0;
                    key_state[usize::from(VK_MENU.0)] = 0;
                    let len = unsafe {
                        ToUnicode(u32::from(vk), scan_code, Some(&key_state), &mut buf, 0)
                    };
                    if len > 0 {
                        let text = String::from_utf16_lossy(&buf[..len as usize]);
                        if !text.is_empty() && !text.chars().all(|c| c.is_control()) {
                            return PlatformKey::Character(text);
                        }
                    }
                }
                PlatformKey::Other(u32::from(vk))
            }
        }
    }

    fn imm_string(himc: HIMC, index: IME_COMPOSITION_STRING) -> Option<String> {
        let byte_len = unsafe { ImmGetCompositionStringW(himc, index, None, 0) };
        if byte_len <= 0 {
            return None;
        }
        let u16_len = (byte_len as usize) / 2;
        let mut buf = vec![0u16; u16_len];
        let copied = unsafe {
            ImmGetCompositionStringW(
                himc,
                index,
                Some(buf.as_mut_ptr().cast::<c_void>()),
                byte_len as u32,
            )
        };
        if copied <= 0 {
            return None;
        }
        let actual_u16 = (copied as usize) / 2;
        Some(String::from_utf16_lossy(&buf[..actual_u16]))
    }

    fn ime_description() -> String {
        unsafe {
            let mut buf = [0u16; 128];
            let len = ImmGetDescriptionW(GetKeyboardLayout(0), Some(&mut buf));
            String::from_utf16_lossy(&buf[..(len as usize).min(buf.len())])
        }
    }

    thread_local! {
        static LAST_PREEDIT: std::cell::RefCell<String> =
            const { std::cell::RefCell::new(String::new()) };
    }

    fn mark_ime_preedit_delivered(preedit: &str) {
        LAST_PREEDIT.with(|cell| {
            let mut last = cell.borrow_mut();
            last.clear();
            last.push_str(preedit);
        });
    }

    fn preedit_is_new(last: &mut String, comp: &str) -> bool {
        if last == comp {
            return false;
        }
        last.clear();
        last.push_str(comp);
        true
    }

    fn sync_ime_preedit(data: &WindowUserData, hwnd: HWND) {
        let (comp, cursor, himc_valid) = unsafe {
            let himc = ImmGetContext(hwnd);
            if himc.is_invalid() {
                (String::new(), -1, false)
            } else {
                let comp = imm_string(himc, GCS_COMPSTR).unwrap_or_default();
                let cursor = ImmGetCompositionStringW(himc, GCS_CURSORPOS, None, 0);
                let _ = ImmReleaseContext(hwnd, himc);
                (comp, cursor, true)
            }
        };
        ime_trace(format!(
            "ime sync himc={himc_valid} comp={comp:?} cursor={cursor}"
        ));

        let changed = LAST_PREEDIT.with(|cell| preedit_is_new(&mut cell.borrow_mut(), &comp));
        if !changed {
            return;
        }
        let selection = if cursor >= 0 {
            let byte_pos = comp
                .char_indices()
                .nth(cursor as usize)
                .map_or(comp.len(), |(idx, _)| idx);
            Some((byte_pos, byte_pos))
        } else {
            None
        };
        data.events
            .borrow_mut()
            .push(PlatformEvent::Ime(ImeEvent::Preedit(comp, selection)));
    }

    fn ime_trace_enabled() -> bool {
        std::env::var_os("UNBOUND_IME_TRACE").is_some()
            || std::env::temp_dir().join("unbound-ime.trace").exists()
    }

    fn ime_trace(message: impl core::fmt::Display) {
        if !ime_trace_enabled() {
            return;
        }
        use std::io::Write;
        let path = std::env::temp_dir().join("unbound-ime.log");
        if let Ok(mut file) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
        {
            let _ = writeln!(file, "{message}");
        }
    }

    fn compute_win32_frame_extra_for_dpi(hwnd: HWND, decorated: bool, dpi: u32) -> (i32, i32) {
        if !decorated {
            return (0, 0);
        }
        let effective_dpi = if dpi == 0 { 96 } else { dpi };
        let style = WINDOW_STYLE(unsafe { GetWindowLongPtrW(hwnd, GWL_STYLE) } as u32);
        let ex_style = WINDOW_EX_STYLE(unsafe { GetWindowLongPtrW(hwnd, GWL_EXSTYLE) } as u32);
        let mut rc = RECT::default();
        if unsafe { AdjustWindowRectExForDpi(&mut rc, style, false, ex_style, effective_dpi) }
            .is_ok()
        {
            crate::win32_window::compute_non_client_frame_extra(
                true,
                (rc.left, rc.top, rc.right, rc.bottom),
                (0, 0),
            )
        } else {
            (0, 0)
        }
    }

    struct WindowUserData {
        decorations: bool,
        resizable: bool,
        is_popup: bool,
        no_activate: bool,
        geometry_control: Arc<std::sync::Mutex<crate::win32_window::Win32WindowGeometryControl>>,
        content_shield: Arc<std::sync::Mutex<crate::content_shield::WindowContentShieldControl>>,
        frame_extra_w: std::cell::Cell<i32>,
        frame_extra_h: std::cell::Cell<i32>,
        cursor: Arc<AtomicU32>,
        click_through: Arc<AtomicBool>,
        fullscreen: Arc<AtomicBool>,
        resize_anchor: Arc<AtomicU8>,
        composition_hook: crate::resize::SharedWin32CompositionHook,
        tracking_leave: std::cell::Cell<bool>,
        minimized: std::cell::Cell<bool>,
        last_modifiers: std::cell::Cell<Modifiers>,
        last_system_dark: std::cell::Cell<Option<bool>>,
        last_system_transparency: std::cell::Cell<Option<bool>>,
        last_system_accent: std::cell::Cell<Option<[u8; 4]>>,
        last_high_contrast: std::cell::Cell<Option<bool>>,
        last_date_time_format: RefCell<Option<crate::system_date_time::PlatformDateTimeFormat>>,
        last_monitor: std::cell::Cell<isize>,
        is_ghost: bool,
        accept_file_drops: bool,
        mouse_down_inside: std::cell::Cell<bool>,
        nc_mouse_down_or_sizemove: std::cell::Cell<bool>,
        modal_timer_depth: std::cell::Cell<u32>,
        pressed_mouse_mask: std::cell::Cell<usize>,
        releasing_capture: std::cell::Cell<bool>,
        child_focus_yielded: std::cell::Cell<bool>,
        clipboard_listener_registered: std::cell::Cell<bool>,
        session_notification_registered: std::cell::Cell<bool>,
        inbound_drop_reg: std::cell::Cell<Option<crate::drag_bridge::InboundDropRegistration>>,
        inbound_drag_events: RefCell<Vec<crate::drag_bridge::InboundDragEvent>>,
        events: RefCell<Vec<PlatformEvent>>,
        redraw_requested: Arc<AtomicBool>,
        destroyed: Arc<AtomicBool>,
    }

    struct WindowDropSink {
        hwnd: isize,
        user_data: std::rc::Weak<WindowUserData>,
    }

    impl crate::drag_bridge::InboundDropSink for WindowDropSink {
        fn negotiate(
            &self,
            pos: Option<(f32, f32)>,
            ctx: &crate::drag_bridge::ExternalDragContext,
            payload: &crate::drag_bridge::PlatformDragPayload,
        ) -> crate::drag_bridge::DropEffect {
            if let Some(negotiator) = crate::drag_bridge::lookup_inbound_drop_negotiator(self.hwnd)
            {
                negotiator(pos, ctx, payload)
            } else {
                crate::drag_bridge::negotiate_drop_effect(
                    ctx,
                    crate::drag_bridge::TargetDropCapabilities::default(),
                    crate::drag_bridge::ExternalDropPolicy::default(),
                )
            }
        }

        fn on_hover(&self, event: crate::drag_bridge::InboundDragEvent) {
            let Some(data) = self.user_data.upgrade() else {
                return;
            };
            data.inbound_drag_events.borrow_mut().push(event);
            data.redraw_requested.store(true, Ordering::Release);
        }

        fn on_leave(&self) {
            let Some(data) = self.user_data.upgrade() else {
                return;
            };
            data.inbound_drag_events
                .borrow_mut()
                .push(crate::drag_bridge::InboundDragEvent::leave());
            data.redraw_requested.store(true, Ordering::Release);
        }

        fn on_drop(&self, event: crate::drag_bridge::InboundDragEvent) {
            let Some(data) = self.user_data.upgrade() else {
                return;
            };
            data.inbound_drag_events.borrow_mut().push(event);
            data.redraw_requested.store(true, Ordering::Release);
        }
    }

    fn probe_window_occluded(hwnd: HWND) -> bool {
        crate::overlay_host::probe_hwnd_occluded(hwnd.0 as isize)
    }

    fn apply_sync_content_shield_trigger(
        hwnd: HWND,
        content_shield: &std::sync::Mutex<crate::content_shield::WindowContentShieldControl>,
        trigger: crate::content_shield::ContentShieldTrigger,
    ) {
        let decision = match content_shield.lock() {
            Ok(mut ctrl) => ctrl.apply_sync_trigger(trigger),
            Err(_) => return,
        };
        if !decision.is_active() {
            return;
        }
        let hwnd_raw = hwnd.0 as isize;
        if decision.apply_cloak {
            let _ = crate::content_shield::set_window_dwm_cloaked(hwnd_raw, true);
        }
        if decision.activate_iconic_placeholder {
            let _ = crate::content_shield::set_window_iconic_representation(hwnd_raw, true);
        }
    }

    fn handle_dwm_iconic_bitmap_request(
        hwnd: HWND,
        content_shield: &std::sync::Mutex<crate::content_shield::WindowContentShieldControl>,
        is_live_preview: bool,
        lparam: LPARAM,
    ) -> bool {
        let (target_w, target_h) = if is_live_preview {
            let mut rc = RECT::default();
            if unsafe { GetClientRect(hwnd, &mut rc) }.is_ok()
                && rc.right > rc.left
                && rc.bottom > rc.top
            {
                ((rc.right - rc.left) as u32, (rc.bottom - rc.top) as u32)
            } else {
                crate::content_shield::DEFAULT_ICONIC_LIVE_PREVIEW_SIZE
            }
        } else {
            crate::content_shield::decode_dwm_iconic_thumbnail_max_size(lparam.0)
        };

        let bitmap = {
            let Ok(mut ctrl) = content_shield.lock() else {
                return false;
            };
            if !ctrl.iconic_representation_enabled {
                return false;
            }
            let spec = ctrl.iconic_spec;
            ctrl.iconic_cache
                .get_or_render(spec, target_w, target_h)
                .clone()
        };

        if is_live_preview {
            let _ = crate::content_shield::win32::submit_iconic_live_preview(hwnd, &bitmap);
        } else {
            let _ = crate::content_shield::win32::submit_iconic_thumbnail(hwnd, &bitmap);
        }
        true
    }

    fn is_child_focus_yielded(hwnd: HWND, data: &WindowUserData) -> bool {
        // SAFETY: GetFocus 为无副作用的线程局部 Win32 查询；仅在返回非空句柄且与本窗不同时调用 IsChild。
        let focused = unsafe { GetFocus() };
        if !focused.0.is_null() {
            if focused != hwnd && unsafe { IsChild(hwnd, focused) }.as_bool() {
                data.child_focus_yielded.set(true);
                return true;
            }
            data.child_focus_yielded.set(false);
            return false;
        }
        data.child_focus_yielded.get()
    }

    unsafe extern "system" fn wnd_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        crate::crash_guard::guard_ffi_callback(
            "wnd_proc",
            || format!("hwnd=0x{:X} msg=0x{msg:04X}", hwnd.0 as usize),
            || {
                // SAFETY: 参数由 Win32 消息分发器直接传入，转发至内部处理函数。
                unsafe { wnd_proc_inner(hwnd, msg, wparam, lparam) }
            },
            || {
                // SAFETY: `PostMessageW` 异步投递标准取消模态消息，无重入风险。
                let _ = unsafe { PostMessageW(Some(hwnd), WM_CANCELMODE, WPARAM(0), LPARAM(0)) };
                LRESULT(0)
            },
        )
    }

    unsafe fn wnd_proc_inner(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
        if msg == WM_NCCREATE {
            let cs = unsafe { &*(lparam.0 as *const CREATESTRUCTW) };
            if !cs.lpCreateParams.is_null() {
                unsafe {
                    SetWindowLongPtrW(hwnd, GWLP_USERDATA, cs.lpCreateParams as isize);
                }
            }
            return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
        }

        let user_ptr = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *const WindowUserData;
        if user_ptr.is_null() {
            return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
        }
        let data = unsafe { &*user_ptr };

        if (0x0281..=0x0291).contains(&msg) || (0x0100..=0x0110).contains(&msg) {
            ime_trace(format!("ime msg=0x{msg:04X} wparam=0x{:X}", wparam.0));
        }

        match msg {
            WM_NCCALCSIZE => {
                let is_iconic = unsafe { IsIconic(hwnd) }.as_bool();
                let is_zoomed = unsafe { IsZoomed(hwnd) }.as_bool();
                let is_fullscreen = data.fullscreen.load(Ordering::Acquire);
                let anchor = crate::resize::ResizeAnchor::from_bits(
                    data.resize_anchor.load(Ordering::Acquire),
                );
                match resolve_borderless_nccalcsize_action(
                    data.decorations,
                    is_iconic,
                    is_fullscreen,
                    is_zoomed,
                    wparam.0 != 0,
                    anchor,
                ) {
                    BorderlessNcCalcSizeAction::PassThrough => unsafe {
                        DefWindowProcW(hwnd, msg, wparam, lparam)
                    },
                    BorderlessNcCalcSizeAction::ReturnZero => LRESULT(0),
                    BorderlessNcCalcSizeAction::AdjustAndReturn { wvr_flags } => {
                        if is_zoomed {
                            let params = unsafe { &mut *(lparam.0 as *mut NCCALCSIZE_PARAMS) };
                            let monitor =
                                unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) };
                            let mut mi = MONITORINFO {
                                cbSize: core::mem::size_of::<MONITORINFO>() as u32,
                                ..Default::default()
                            };
                            if unsafe { GetMonitorInfoW(monitor, &mut mi) }.as_bool() {
                                params.rgrc[0] = mi.rcWork;
                            }
                        } else if anchor.is_active() {
                            let params = unsafe { &*(lparam.0 as *const NCCALCSIZE_PARAMS) };
                            if let Some((dx, dy)) = crate::resize::compute_nccalcsize_anchor_offset(
                                anchor,
                                params.rgrc[1].left,
                                params.rgrc[1].top,
                                params.rgrc[0].left,
                                params.rgrc[0].top,
                            ) && let Some(hook) =
                                crate::resize::load_composition_hook(&data.composition_hook)
                            {
                                hook.set_visual_offset(dx, dy);
                            }
                        }
                        LRESULT(wvr_flags)
                    }
                }
            }
            WM_NCPAINT | WM_ERASEBKGND | WM_NCACTIVATE | WM_SETTEXT | WM_SETICON
            | WM_NCUAHDRAWCAPTION | WM_NCUAHDRAWFRAME => {
                match resolve_borderless_nc_action(msg, data.decorations) {
                    BorderlessNcAction::Return(code) => LRESULT(code),
                    BorderlessNcAction::PassThroughWithoutCaption => {
                        if msg == WM_NCACTIVATE {
                            if unsafe { IsIconic(hwnd) }.as_bool() {
                                return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
                            }
                            unsafe {
                                crate::win32_frame::win32::call_def_without_caption_style(
                                    hwnd,
                                    msg,
                                    wparam,
                                    LPARAM(-1),
                                    |h, m, w, l| DefWindowProcW(h, m, w, l),
                                )
                            }
                        } else {
                            unsafe {
                                crate::win32_frame::win32::call_def_without_caption_style(
                                    hwnd,
                                    msg,
                                    wparam,
                                    lparam,
                                    |h, m, w, l| DefWindowProcW(h, m, w, l),
                                )
                            }
                        }
                    }
                    BorderlessNcAction::PassThrough => unsafe {
                        DefWindowProcW(hwnd, msg, wparam, lparam)
                    },
                }
            }
            WM_PAINT => {
                let is_iconic = unsafe { IsIconic(hwnd) }.as_bool();
                let is_destroyed = data.destroyed.load(Ordering::Acquire);
                let _ = unsafe { ValidateRect(Some(hwnd), None) };
                if matches!(
                    resolve_win32_paint_action(is_iconic, is_destroyed),
                    Win32PaintAction::ValidateAndRequestRedraw
                ) {
                    data.redraw_requested.store(true, Ordering::Release);
                }
                LRESULT(0)
            }
            WM_NCHITTEST => {
                if win32_nchittest_passthrough(data.click_through.load(Ordering::Acquire)).is_some()
                {
                    return LRESULT(HTTRANSPARENT as isize);
                }
                if data.fullscreen.load(Ordering::Acquire) {
                    return LRESULT(HTCLIENT as isize);
                }
                if !data.decorations {
                    if !data.resizable || unsafe { IsZoomed(hwnd) }.as_bool() {
                        return LRESULT(HTCLIENT as isize);
                    }
                    let screen_x = (lparam.0 & 0xFFFF) as i16 as i32;
                    let screen_y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
                    let mut pt = POINT {
                        x: screen_x,
                        y: screen_y,
                    };
                    if unsafe { ScreenToClient(hwnd, &mut pt) }.as_bool() {
                        let mut client_rect = RECT::default();
                        if unsafe { GetClientRect(hwnd, &mut client_rect) }.is_ok() {
                            let scale =
                                crate::win32_window::win32::scale_factor(hwnd.0 as isize).max(0.5);
                            let border = (6.0 * scale).round().max(4.0) as i32;
                            let corner = (16.0 * scale).round().max(8.0) as i32;
                            let caption_btn_h = (48.0 * scale).round() as i32;
                            let caption_btn_w = (3.0 * 46.0 * scale).round() as i32;
                            let in_caption_buttons =
                                pt.y < caption_btn_h && pt.x > client_rect.right - caption_btn_w;

                            if !in_caption_buttons {
                                let on_left = pt.x < border;
                                let on_right = pt.x >= client_rect.right - border;
                                let on_top = pt.y < border;
                                let on_bottom = pt.y >= client_rect.bottom - border;

                                let in_left_corner = pt.x < corner;
                                let in_right_corner = pt.x >= client_rect.right - corner;
                                let in_top_corner = pt.y < corner;
                                let in_bottom_corner = pt.y >= client_rect.bottom - corner;

                                if (on_top && in_left_corner) || (on_left && in_top_corner) {
                                    return LRESULT(HTTOPLEFT as isize);
                                }
                                if (on_top && in_right_corner) || (on_right && in_top_corner) {
                                    return LRESULT(HTTOPRIGHT as isize);
                                }
                                if (on_bottom && in_left_corner) || (on_left && in_bottom_corner) {
                                    return LRESULT(HTBOTTOMLEFT as isize);
                                }
                                if (on_bottom && in_right_corner) || (on_right && in_bottom_corner)
                                {
                                    return LRESULT(HTBOTTOMRIGHT as isize);
                                }
                                if on_top {
                                    return LRESULT(HTTOP as isize);
                                }
                                if on_bottom {
                                    return LRESULT(HTBOTTOM as isize);
                                }
                                if on_left {
                                    return LRESULT(HTLEFT as isize);
                                }
                                if on_right {
                                    return LRESULT(HTRIGHT as isize);
                                }
                            }
                        }
                    }
                    return LRESULT(HTCLIENT as isize);
                }
                unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
            }
            WM_MOUSEACTIVATE => {
                if data.is_popup || data.no_activate {
                    return LRESULT(MA_NOACTIVATE as isize);
                }
                unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
            }
            WM_CLOSE => {
                data.events.borrow_mut().push(PlatformEvent::CloseRequested);
                LRESULT(0)
            }
            WM_NCLBUTTONDOWN => {
                data.nc_mouse_down_or_sizemove.set(true);
                let ht = wparam.0 as u32;
                if !data.decorations && matches!(ht, HTMINBUTTON | HTMAXBUTTON | HTCLOSE) {
                    return LRESULT(0);
                }
                unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
            }
            WM_NCLBUTTONUP => {
                data.nc_mouse_down_or_sizemove.set(false);
                data.resize_anchor.store(
                    crate::resize::ResizeAnchor::NONE.to_bits(),
                    Ordering::Release,
                );
                let ht = wparam.0 as u32;
                if ht == HTCLOSE {
                    let _ = unsafe { PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0)) };
                    return LRESULT(0);
                }
                if ht == HTMINBUTTON {
                    let policy = data
                        .content_shield
                        .lock()
                        .map(|ctrl| ctrl.policy)
                        .unwrap_or_default();
                    match super::resolve_win32_nc_min_button_action(data.decorations, policy) {
                        super::Win32NcMinButtonAction::EmitMinimizeRequested => {
                            data.events
                                .borrow_mut()
                                .push(PlatformEvent::MinimizeRequested);
                            let _ = unsafe {
                                PostMessageW(Some(hwnd), WM_APP_WAKE, WPARAM(0), LPARAM(0))
                            };
                            return LRESULT(0);
                        }
                        super::Win32NcMinButtonAction::DirectMinimize => {
                            let _ = unsafe { ShowWindow(hwnd, SW_MINIMIZE) };
                            return LRESULT(0);
                        }
                        super::Win32NcMinButtonAction::PassThrough => {}
                    }
                }
                if !data.decorations && ht == HTMAXBUTTON {
                    let cmd = if unsafe { IsZoomed(hwnd) }.as_bool() {
                        SW_RESTORE
                    } else {
                        SW_MAXIMIZE
                    };
                    let _ = unsafe { ShowWindow(hwnd, cmd) };
                    return LRESULT(0);
                }
                unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
            }
            WM_DESTROY => {
                data.resize_anchor.store(
                    crate::resize::ResizeAnchor::NONE.to_bits(),
                    Ordering::Release,
                );
                if data.clipboard_listener_registered.replace(false) {
                    let _ = unsafe { RemoveClipboardFormatListener(hwnd) };
                }
                if data.session_notification_registered.replace(false) {
                    let _ = unsafe { WTSUnRegisterSessionNotification(hwnd) };
                }
                crate::win32_frame::unregister_borderless_dwm_config(hwnd.0 as isize);
                if let Some(reg) = data.inbound_drop_reg.take() {
                    crate::drag_bridge::revoke_inbound_drop_bridge(hwnd.0 as isize, reg);
                }
                if data.modal_timer_depth.replace(0) > 0 {
                    // SAFETY: `WM_DESTROY` 在窗口彻底销毁前于 UI 线程触发，`hwnd` 仍有效，用于兜底清理残留模态定时器。
                    let _ = unsafe { KillTimer(Some(hwnd), super::MODAL_RENDER_TIMER_ID) };
                }
                data.destroyed.store(true, Ordering::Release);
                unsafe { SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0) };
                unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
            }
            WM_GETMINMAXINFO => {
                let constraints = data
                    .geometry_control
                    .lock()
                    .map(|ctrl| ctrl.constraints)
                    .unwrap_or_default();
                let scale = crate::win32_window::win32::scale_factor(hwnd.0 as isize);
                let track = crate::win32_window::compute_win32_minmax_track_sizes(
                    constraints,
                    scale,
                    data.decorations,
                    data.frame_extra_w.get(),
                    data.frame_extra_h.get(),
                );
                if track.has_any() {
                    let info = unsafe { &mut *(lparam.0 as *mut MINMAXINFO) };
                    if let Some(min_x) = track.min_track_x {
                        info.ptMinTrackSize.x = min_x;
                    }
                    if let Some(min_y) = track.min_track_y {
                        info.ptMinTrackSize.y = min_y;
                    }
                    if let Some(max_x) = track.max_track_x {
                        info.ptMaxTrackSize.x = max_x;
                    }
                    if let Some(max_y) = track.max_track_y {
                        info.ptMaxTrackSize.y = max_y;
                    }
                    return LRESULT(0);
                }
                unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
            }
            WM_ENTERSIZEMOVE => {
                if let Ok(mut ctrl) = data.geometry_control.lock() {
                    ctrl.programmatic_bounds_guard.invalidate();
                }
                data.nc_mouse_down_or_sizemove.set(true);
                MainLoopHeartbeat::global().push_modal_loop();
                enter_modal_render_timer(hwnd, data);
                unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
            }
            WM_SIZING => {
                if let Some(anchor) = crate::resize::ResizeAnchor::from_wmsz(wparam.0) {
                    data.resize_anchor
                        .store(anchor.to_bits(), Ordering::Release);
                    data.nc_mouse_down_or_sizemove.set(true);
                }
                unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
            }
            WM_EXITSIZEMOVE => {
                data.nc_mouse_down_or_sizemove.set(false);
                data.resize_anchor.store(
                    crate::resize::ResizeAnchor::NONE.to_bits(),
                    Ordering::Release,
                );
                exit_modal_render_timer(hwnd, data);
                MainLoopHeartbeat::global().pop_modal_loop();
                unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
            }
            WM_ENTERMENULOOP => {
                MainLoopHeartbeat::global().push_modal_loop();
                enter_modal_render_timer(hwnd, data);
                unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
            }
            WM_EXITMENULOOP => {
                exit_modal_render_timer(hwnd, data);
                MainLoopHeartbeat::global().pop_modal_loop();
                unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
            }
            WM_TIMER => {
                if wparam.0 == super::MODAL_RENDER_TIMER_ID {
                    if data.modal_timer_depth.get() > 0 {
                        trigger_modal_frame(hwnd, super::ModalFrameTrigger::Tick);
                    }
                    return LRESULT(0);
                }
                unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
            }
            WM_SIZE => {
                let size_type = wparam.0 as u32;
                let width = (lparam.0 & 0xFFFF) as u32;
                let height = ((lparam.0 >> 16) & 0xFFFF) as u32;
                let is_iconic = size_type != SIZE_MINIMIZED && unsafe { IsIconic(hwnd) }.as_bool();
                let mut minimized_state = data.minimized.get();
                let transition = super::enqueue_win32_size_event(
                    &mut data.events.borrow_mut(),
                    &mut minimized_state,
                    size_type,
                    width,
                    height,
                    is_iconic,
                );
                data.minimized.set(minimized_state);
                match transition {
                    super::Win32SizeTransition::EnteredMinimized => {
                        apply_sync_content_shield_trigger(
                            hwnd,
                            &data.content_shield,
                            crate::content_shield::ContentShieldTrigger::Minimized,
                        );
                        let _ =
                            unsafe { PostMessageW(Some(hwnd), WM_APP_WAKE, WPARAM(0), LPARAM(0)) };
                    }
                    super::Win32SizeTransition::NoOp => {}
                    super::Win32SizeTransition::Updated {
                        was_minimized,
                        exited_minimized,
                        resized,
                    } => {
                        if exited_minimized {
                            let _ = crate::win32_frame::win32::resync_dwm_glass_margins_if_needed(
                                hwnd.0 as isize,
                                crate::win32_frame::DwmMarginResyncTrigger::SizeEvent {
                                    was_minimized,
                                    size_type,
                                },
                            );
                        }
                        if resized {
                            data.redraw_requested.store(true, Ordering::Release);
                            let in_modal = MainLoopHeartbeat::global().snapshot().phase
                                == MainLoopPhase::ModalLoop;
                            if super::should_post_wake_on_size_change(width, height, in_modal) {
                                let _ = unsafe {
                                    PostMessageW(Some(hwnd), WM_APP_WAKE, WPARAM(0), LPARAM(0))
                                };
                            }
                            trigger_modal_frame(hwnd, super::ModalFrameTrigger::Resize);
                        }
                    }
                }
                LRESULT(0)
            }
            WM_WTSSESSION_CHANGE => {
                if let Some(session_event) = super::classify_wts_session_change(wparam.0) {
                    if session_event == crate::window::SystemSessionEvent::SessionLocked {
                        apply_sync_content_shield_trigger(
                            hwnd,
                            &data.content_shield,
                            crate::content_shield::ContentShieldTrigger::SessionLocked,
                        );
                    }
                    push_coalesced_event(
                        &mut data.events.borrow_mut(),
                        PlatformEvent::SystemSession(session_event),
                    );
                    let _ = unsafe { PostMessageW(Some(hwnd), WM_APP_WAKE, WPARAM(0), LPARAM(0)) };
                }
                LRESULT(0)
            }
            WM_POWERBROADCAST => {
                if let Some(power_event) = super::classify_power_broadcast(wparam.0) {
                    if power_event == crate::window::SystemSessionEvent::PowerSuspending {
                        apply_sync_content_shield_trigger(
                            hwnd,
                            &data.content_shield,
                            crate::content_shield::ContentShieldTrigger::PowerSuspending,
                        );
                    }
                    push_coalesced_event(
                        &mut data.events.borrow_mut(),
                        PlatformEvent::SystemSession(power_event),
                    );
                    let _ = unsafe { PostMessageW(Some(hwnd), WM_APP_WAKE, WPARAM(0), LPARAM(0)) };
                }
                LRESULT(1)
            }
            crate::content_shield::WIN32_WM_DWMSENDICONICTHUMBNAIL => {
                if handle_dwm_iconic_bitmap_request(hwnd, &data.content_shield, false, lparam) {
                    return LRESULT(0);
                }
                unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
            }
            crate::content_shield::WIN32_WM_DWMSENDICONICLIVEPREVIEWBITMAP => {
                if handle_dwm_iconic_bitmap_request(hwnd, &data.content_shield, true, lparam) {
                    return LRESULT(0);
                }
                unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
            }
            WM_MOVE => {
                let x = (lparam.0 & 0xFFFF) as u16 as i16 as i32;
                let y = ((lparam.0 >> 16) & 0xFFFF) as u16 as i16 as i32;
                push_coalesced_event(&mut data.events.borrow_mut(), PlatformEvent::Moved { x, y });
                check_and_emit_monitor_change(hwnd, data);
                LRESULT(0)
            }
            WM_WINDOWPOSCHANGED => {
                check_and_emit_monitor_change(hwnd, data);
                unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
            }
            WM_CLIPBOARDUPDATE => {
                let sequence_number = u64::from(unsafe { GetClipboardSequenceNumber() });
                data.events
                    .borrow_mut()
                    .push(PlatformEvent::ClipboardChanged { sequence_number });
                LRESULT(0)
            }
            WM_DISPLAYCHANGE => {
                data.events
                    .borrow_mut()
                    .push(PlatformEvent::DisplayTopologyChanged);
                data.redraw_requested.store(true, Ordering::Release);
                check_and_emit_monitor_change(hwnd, data);
                unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
            }
            WM_DWMCOLORIZATIONCOLORCHANGED => {
                if let Some(color) = crate::system_accent::read_system_accent_srgb8()
                    && data.last_system_accent.get() != Some(color)
                {
                    data.last_system_accent.set(Some(color));
                    data.events
                        .borrow_mut()
                        .push(PlatformEvent::SystemAccentChanged { color });
                    data.redraw_requested.store(true, Ordering::Release);
                }
                unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
            }
            WM_THEMECHANGED => {
                let mut events = data.events.borrow_mut();
                let dark = is_system_dark_mode();
                if data.last_system_dark.get() != Some(dark) {
                    data.last_system_dark.set(Some(dark));
                    events.push(PlatformEvent::ThemeChanged { dark });
                }
                let high_contrast = is_system_high_contrast();
                if data.last_high_contrast.get() != Some(high_contrast) {
                    data.last_high_contrast.set(Some(high_contrast));
                    events.push(PlatformEvent::HighContrastChanged {
                        enabled: high_contrast,
                    });
                }
                if let Some(color) = crate::system_accent::read_system_accent_srgb8()
                    && data.last_system_accent.get() != Some(color)
                {
                    data.last_system_accent.set(Some(color));
                    events.push(PlatformEvent::SystemAccentChanged { color });
                }
                drop(events);
                data.redraw_requested.store(true, Ordering::Release);
                unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
            }
            WM_DPICHANGED => {
                let new_dpi = (wparam.0 & 0xFFFF) as u32;
                let scale = if new_dpi == 0 {
                    1.0
                } else {
                    f64::from(new_dpi) / 96.0
                };
                let (extra_w, extra_h) =
                    compute_win32_frame_extra_for_dpi(hwnd, data.decorations, new_dpi);
                data.frame_extra_w.set(extra_w);
                data.frame_extra_h.set(extra_h);

                data.events
                    .borrow_mut()
                    .push(PlatformEvent::ScaleFactorChanged(scale));
                data.redraw_requested.store(true, Ordering::Release);

                let decision = data
                    .geometry_control
                    .lock()
                    .map(|mut ctrl| {
                        ctrl.programmatic_bounds_guard.on_dpi_changed(
                            Instant::now(),
                            crate::win32_window::DEFAULT_PROGRAMMATIC_BOUNDS_GUARD_TTL,
                        )
                    })
                    .unwrap_or(crate::win32_window::DpiChangeBoundsDecision::UseSystemSuggested);

                let (wake_w, wake_h) = match decision {
                    crate::win32_window::DpiChangeBoundsDecision::PreserveProgrammaticRect(
                        target_rect,
                    ) => (target_rect.width.max(1), target_rect.height.max(1)),
                    crate::win32_window::DpiChangeBoundsDecision::UseSystemSuggested => {
                        let suggested = unsafe { &*(lparam.0 as *const RECT) };
                        let sug_w = (suggested.right - suggested.left).max(0) as u32;
                        let sug_h = (suggested.bottom - suggested.top).max(0) as u32;
                        unsafe {
                            let _ = SetWindowPos(
                                hwnd,
                                None,
                                suggested.left,
                                suggested.top,
                                suggested.right - suggested.left,
                                suggested.bottom - suggested.top,
                                SWP_NOZORDER | SWP_NOACTIVATE,
                            );
                        }
                        (sug_w.max(1), sug_h.max(1))
                    }
                };
                let _ = crate::win32_frame::win32::resync_dwm_glass_margins_if_needed(
                    hwnd.0 as isize,
                    crate::win32_frame::DwmMarginResyncTrigger::DpiChanged,
                );
                let in_modal =
                    MainLoopHeartbeat::global().snapshot().phase == MainLoopPhase::ModalLoop;
                if super::should_post_wake_on_size_change(wake_w, wake_h, in_modal) {
                    unsafe {
                        let _ = PostMessageW(Some(hwnd), WM_APP_WAKE, WPARAM(0), LPARAM(0));
                    }
                }
                LRESULT(0)
            }
            WM_ACTIVATE => {
                let active = (wparam.0 & 0xFFFF) as u32 != WA_INACTIVE;
                if !active {
                    data.child_focus_yielded.set(false);
                }
                data.events
                    .borrow_mut()
                    .push(PlatformEvent::ActiveChanged(active));
                data.redraw_requested.store(true, Ordering::Release);
                unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
            }
            WM_SETFOCUS => {
                data.child_focus_yielded.set(false);
                refresh_modifiers(data);
                data.events.borrow_mut().push(PlatformEvent::Focused(true));
                LRESULT(0)
            }
            WM_KILLFOCUS => {
                data.nc_mouse_down_or_sizemove.set(false);
                data.resize_anchor.store(
                    crate::resize::ResizeAnchor::NONE.to_bits(),
                    Ordering::Release,
                );
                let next_focus = HWND(wparam.0 as *mut c_void);
                let yielded_to_child = !next_focus.0.is_null()
                    && next_focus != hwnd
                    && unsafe { IsChild(hwnd, next_focus) }.as_bool();
                data.child_focus_yielded.set(yielded_to_child);
                crate::win32_window::win32::destroy_win32_caret();
                data.events.borrow_mut().push(PlatformEvent::Focused(false));
                LRESULT(0)
            }
            WM_SHOWWINDOW => {
                data.events
                    .borrow_mut()
                    .push(PlatformEvent::VisibilityChanged(wparam.0 != 0));
                unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
            }
            WM_SYSCOLORCHANGE => {
                if super::should_emit_wallpaper_changed_for_message(msg, wparam.0, None) {
                    data.events
                        .borrow_mut()
                        .push(PlatformEvent::WallpaperChanged);
                    data.redraw_requested.store(true, Ordering::Release);
                }
                unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
            }
            WM_SETTINGCHANGE => {
                let area = read_setting_change_area(lparam);
                let is_wallpaper = super::should_emit_wallpaper_changed_for_message(
                    msg,
                    wparam.0,
                    area.as_deref(),
                );
                let check_appearance = area.is_none()
                    || area.as_deref().is_some_and(|s| {
                        s.eq_ignore_ascii_case("ImmersiveColorSet")
                            || s.eq_ignore_ascii_case("Policy")
                            || s.eq_ignore_ascii_case("Desktop")
                    });
                let mut events = data.events.borrow_mut();
                if is_wallpaper {
                    events.push(PlatformEvent::WallpaperChanged);
                }
                if check_appearance {
                    let dark = is_system_dark_mode();
                    if data.last_system_dark.get() != Some(dark) {
                        data.last_system_dark.set(Some(dark));
                        events.push(PlatformEvent::ThemeChanged { dark });
                    }
                    if let Some(enabled) = crate::win32_frame::system_prefers_transparency()
                        && data.last_system_transparency.get() != Some(enabled)
                    {
                        data.last_system_transparency.set(Some(enabled));
                        events.push(PlatformEvent::TransparencyChanged { enabled });
                    }
                    if let Some(color) = crate::system_accent::read_system_accent_srgb8()
                        && data.last_system_accent.get() != Some(color)
                    {
                        data.last_system_accent.set(Some(color));
                        events.push(PlatformEvent::SystemAccentChanged { color });
                    }
                }
                if super::should_check_locale_format_for_message(msg, area.as_deref()) {
                    let current = crate::system_date_time::system_date_time_format();
                    if super::update_cached_date_time_format(
                        &mut data.last_date_time_format.borrow_mut(),
                        current,
                    ) {
                        events.push(PlatformEvent::LocaleFormatChanged);
                        data.redraw_requested.store(true, Ordering::Release);
                    }
                }
                drop(events);
                unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
            }
            WM_SETCURSOR => {
                if (lparam.0 & 0xFFFF) as u32 == HTCLIENT {
                    let icon = CursorIcon::from_u32(data.cursor.load(Ordering::Acquire));
                    crate::win32_window::win32::apply_cursor(icon);
                    return LRESULT(1);
                }
                unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
            }
            WM_MOUSEMOVE => {
                if !data.tracking_leave.get() {
                    let mut tme = TRACKMOUSEEVENT {
                        cbSize: core::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_LEAVE,
                        hwndTrack: hwnd,
                        dwHoverTime: 0,
                    };
                    let _ = unsafe { TrackMouseEvent(&mut tme) };
                    data.tracking_leave.set(true);
                }
                let has_capture = unsafe { GetCapture() } == hwnd;
                if has_capture || data.mouse_down_inside.get() || data.pressed_mouse_mask.get() != 0
                {
                    let heal = resolve_mouse_move_heal(
                        wparam.0,
                        has_capture,
                        data.mouse_down_inside.get(),
                        data.pressed_mouse_mask.get(),
                    );
                    data.pressed_mouse_mask.set(heal.next_pressed_mask);
                    data.mouse_down_inside.set(heal.next_mouse_down_inside);
                    if heal.should_release_capture {
                        data.releasing_capture.set(true);
                        let _ = unsafe { ReleaseCapture() };
                        data.releasing_capture.set(false);
                    }
                    if heal.emit_capture_lost || !heal.released_buttons.is_empty() {
                        let mut events = data.events.borrow_mut();
                        if heal.emit_capture_lost {
                            events.push(PlatformEvent::CaptureLost);
                        }
                        for button in heal.released_buttons {
                            events.push(PlatformEvent::MouseInput {
                                state: ButtonState::Released,
                                button,
                            });
                        }
                    }
                }
                let x = (lparam.0 & 0xFFFF) as i16 as f64;
                let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as f64;
                push_coalesced_event(
                    &mut data.events.borrow_mut(),
                    PlatformEvent::CursorMoved { x, y },
                );
                LRESULT(0)
            }
            WM_MOUSELEAVE => {
                data.tracking_leave.set(false);
                let has_capture = unsafe { GetCapture() } == hwnd;
                let mut pt = POINT::default();
                let mut rect = RECT::default();
                let inside_client = unsafe {
                    GetCursorPos(&mut pt).is_ok()
                        && ScreenToClient(hwnd, &mut pt).as_bool()
                        && GetClientRect(hwnd, &mut rect).is_ok()
                        && pt.x >= rect.left
                        && pt.x < rect.right
                        && pt.y >= rect.top
                        && pt.y < rect.bottom
                };
                if !should_suppress_mouse_leave(has_capture, inside_client) {
                    data.events
                        .borrow_mut()
                        .push(PlatformEvent::CursorMoved { x: -1.0, y: -1.0 });
                }
                LRESULT(0)
            }
            WM_NCMOUSEMOVE => {
                let mut tme = TRACKMOUSEEVENT {
                    cbSize: core::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE | TME_NONCLIENT,
                    hwndTrack: hwnd,
                    dwHoverTime: 0,
                };
                let _ = unsafe { TrackMouseEvent(&mut tme) };
                let screen_x = (lparam.0 & 0xFFFF) as i16 as i32;
                let screen_y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
                let mut pt = POINT {
                    x: screen_x,
                    y: screen_y,
                };
                if unsafe { ScreenToClient(hwnd, &mut pt).as_bool() } {
                    data.events.borrow_mut().push(PlatformEvent::CursorMoved {
                        x: pt.x as f64,
                        y: pt.y as f64,
                    });
                }
                unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
            }
            WM_NCMOUSELEAVE => {
                let has_capture = unsafe { GetCapture() } == hwnd;
                let mut pt = POINT::default();
                let mut rect = RECT::default();
                let inside_client = unsafe {
                    GetCursorPos(&mut pt).is_ok()
                        && ScreenToClient(hwnd, &mut pt).as_bool()
                        && GetClientRect(hwnd, &mut rect).is_ok()
                        && pt.x >= rect.left
                        && pt.x < rect.right
                        && pt.y >= rect.top
                        && pt.y < rect.bottom
                };
                if should_emit_nc_mouse_leave_sentinel(has_capture, inside_client) {
                    data.events
                        .borrow_mut()
                        .push(PlatformEvent::CursorMoved { x: -1.0, y: -1.0 });
                }
                unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
            }
            WM_CANCELMODE => {
                let has_capture = unsafe { GetCapture() } == hwnd;
                let plan = resolve_cancel_mode_action(
                    has_capture,
                    data.mouse_down_inside.get(),
                    data.pressed_mouse_mask.get(),
                );
                data.mouse_down_inside.set(false);
                data.nc_mouse_down_or_sizemove.set(false);
                data.resize_anchor.store(
                    crate::resize::ResizeAnchor::NONE.to_bits(),
                    Ordering::Release,
                );
                data.pressed_mouse_mask.set(0);
                data.tracking_leave.set(false);
                if plan.release_capture {
                    data.releasing_capture.set(true);
                    let _ = unsafe { ReleaseCapture() };
                    data.releasing_capture.set(false);
                }
                if plan.emit_capture_lost {
                    data.events.borrow_mut().push(PlatformEvent::CaptureLost);
                }
                unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
            }
            WM_CAPTURECHANGED => {
                data.mouse_down_inside.set(false);
                data.nc_mouse_down_or_sizemove.set(false);
                data.resize_anchor.store(
                    crate::resize::ResizeAnchor::NONE.to_bits(),
                    Ordering::Release,
                );
                data.pressed_mouse_mask.set(0);
                data.tracking_leave.set(false);
                let new_capture_is_self = lparam.0 == hwnd.0 as isize;
                if should_emit_capture_lost_with_drag(
                    data.releasing_capture.get(),
                    new_capture_is_self,
                    is_outbound_drag_capture_isolated(),
                ) {
                    data.events.borrow_mut().push(PlatformEvent::CaptureLost);
                }
                LRESULT(0)
            }
            WM_LBUTTONDOWN => {
                refresh_modifiers(data);
                data.mouse_down_inside.set(true);
                data.pressed_mouse_mask
                    .set(data.pressed_mouse_mask.get() | MK_LBUTTON_MASK);
                let _ = unsafe { SetCapture(hwnd) };
                data.events.borrow_mut().push(PlatformEvent::MouseInput {
                    state: ButtonState::Pressed,
                    button: MouseButton::Left,
                });
                LRESULT(0)
            }
            WM_LBUTTONUP => {
                refresh_modifiers(data);
                data.mouse_down_inside.set(false);
                data.pressed_mouse_mask
                    .set(data.pressed_mouse_mask.get() & !MK_LBUTTON_MASK);
                data.events.borrow_mut().push(PlatformEvent::MouseInput {
                    state: ButtonState::Released,
                    button: MouseButton::Left,
                });
                const MK_OTHER_BUTTONS: usize = MK_RBUTTON_MASK | MK_MBUTTON_MASK;
                if (wparam.0 & MK_OTHER_BUTTONS) == 0 && unsafe { GetCapture() } == hwnd {
                    data.releasing_capture.set(true);
                    let _ = unsafe { ReleaseCapture() };
                    data.releasing_capture.set(false);
                }
                LRESULT(0)
            }
            WM_RBUTTONDOWN => {
                refresh_modifiers(data);
                data.pressed_mouse_mask
                    .set(data.pressed_mouse_mask.get() | MK_RBUTTON_MASK);
                let _ = unsafe { SetCapture(hwnd) };
                data.events.borrow_mut().push(PlatformEvent::MouseInput {
                    state: ButtonState::Pressed,
                    button: MouseButton::Right,
                });
                LRESULT(0)
            }
            WM_RBUTTONUP => {
                refresh_modifiers(data);
                data.pressed_mouse_mask
                    .set(data.pressed_mouse_mask.get() & !MK_RBUTTON_MASK);
                data.events.borrow_mut().push(PlatformEvent::MouseInput {
                    state: ButtonState::Released,
                    button: MouseButton::Right,
                });
                const MK_OTHER_BUTTONS: usize = MK_LBUTTON_MASK | MK_MBUTTON_MASK;
                if (wparam.0 & MK_OTHER_BUTTONS) == 0 && unsafe { GetCapture() } == hwnd {
                    data.releasing_capture.set(true);
                    let _ = unsafe { ReleaseCapture() };
                    data.releasing_capture.set(false);
                }
                LRESULT(0)
            }
            WM_MBUTTONDOWN => {
                refresh_modifiers(data);
                data.pressed_mouse_mask
                    .set(data.pressed_mouse_mask.get() | MK_MBUTTON_MASK);
                let _ = unsafe { SetCapture(hwnd) };
                data.events.borrow_mut().push(PlatformEvent::MouseInput {
                    state: ButtonState::Pressed,
                    button: MouseButton::Middle,
                });
                LRESULT(0)
            }
            WM_MBUTTONUP => {
                refresh_modifiers(data);
                data.pressed_mouse_mask
                    .set(data.pressed_mouse_mask.get() & !MK_MBUTTON_MASK);
                data.events.borrow_mut().push(PlatformEvent::MouseInput {
                    state: ButtonState::Released,
                    button: MouseButton::Middle,
                });
                const MK_OTHER_BUTTONS: usize = MK_LBUTTON_MASK | MK_RBUTTON_MASK;
                if (wparam.0 & MK_OTHER_BUTTONS) == 0 && unsafe { GetCapture() } == hwnd {
                    data.releasing_capture.set(true);
                    let _ = unsafe { ReleaseCapture() };
                    data.releasing_capture.set(false);
                }
                LRESULT(0)
            }
            WM_XBUTTONDOWN | WM_XBUTTONUP => {
                refresh_modifiers(data);
                let state = if msg == WM_XBUTTONDOWN {
                    ButtonState::Pressed
                } else {
                    ButtonState::Released
                };
                let xbutton = ((wparam.0 >> 16) & 0xFFFF) as u16;
                data.events.borrow_mut().push(PlatformEvent::MouseInput {
                    state,
                    button: MouseButton::from_win32_xbutton(xbutton),
                });
                LRESULT(1)
            }
            WM_MOUSEWHEEL => {
                let delta = ((wparam.0 >> 16) & 0xFFFF) as i16 as f64 / 120.0;
                data.events.borrow_mut().push(PlatformEvent::MouseWheel {
                    delta_x: 0.0,
                    delta_y: delta,
                });
                LRESULT(0)
            }
            WM_MOUSEHWHEEL => {
                let delta = ((wparam.0 >> 16) & 0xFFFF) as i16 as f64 / 120.0;
                data.events.borrow_mut().push(PlatformEvent::MouseWheel {
                    delta_x: delta,
                    delta_y: 0.0,
                });
                LRESULT(0)
            }
            WM_KEYDOWN | WM_KEYUP | WM_SYSKEYDOWN | WM_SYSKEYUP => {
                if crate::child_window_host::should_yield_parent_message_to_child(
                    is_child_focus_yielded(hwnd, data),
                    msg,
                ) {
                    return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
                }
                refresh_modifiers(data);
                let pressed = msg == WM_KEYDOWN || msg == WM_SYSKEYDOWN;
                let repeat = pressed && ((lparam.0 >> 30) & 1) != 0;
                let scan_code = ((lparam.0 >> 16) & 0xFF) as u32;
                let vk = (wparam.0 & 0xFFFF) as u16;
                let ime_attached = if vk == VK_PROCESSKEY.0 || (pressed && ime_trace_enabled()) {
                    let himc = unsafe { ImmGetContext(hwnd) };
                    let valid = !himc.is_invalid();
                    if valid {
                        let _ = unsafe { ImmReleaseContext(hwnd, himc) };
                    }
                    valid
                } else {
                    false
                };
                let recover_process_key = !pressed || !ime_attached;
                let key = translate_vk(vk, scan_code, recover_process_key);
                let physical_key = if vk == VK_PROCESSKEY.0 {
                    Some(translate_vk(vk, scan_code, true))
                } else {
                    Some(key.clone())
                };
                if pressed && ime_trace_enabled() {
                    let focused = unsafe { GetFocus() } == hwnd;
                    ime_trace(format!(
                        "key down vk=0x{vk:02X} key={key:?} focus={focused} himc={ime_attached}"
                    ));
                }
                if pressed && vk == VK_PROCESSKEY.0 && !recover_process_key {
                    sync_ime_preedit(data, hwnd);
                }
                data.events.borrow_mut().push(PlatformEvent::KeyInput {
                    state: if pressed {
                        ButtonState::Pressed
                    } else {
                        ButtonState::Released
                    },
                    key,
                    repeat,
                    scan_code,
                    physical_key,
                });
                if msg == WM_SYSKEYUP && should_swallow_sys_key_up(vk) {
                    return LRESULT(0);
                }
                if msg == WM_SYSKEYDOWN
                    && vk == VK_SPACE.0
                    && !repeat
                    && (lparam.0 & (1 << 29)) != 0
                {
                    let style = unsafe { GetWindowLongPtrW(hwnd, GWL_STYLE) } as u32;
                    if (style & WS_SYSMENU.0) == 0 {
                        crate::win32_window::show_system_menu_for_hwnd(hwnd, Some((0.0, 0.0)));
                    } else {
                        let _ = unsafe {
                            PostMessageW(
                                Some(hwnd),
                                WM_SYSCOMMAND,
                                WPARAM(SC_KEYMENU as usize),
                                LPARAM(VK_SPACE.0 as isize),
                            )
                        };
                    }
                    return LRESULT(0);
                }
                if msg == WM_SYSKEYDOWN || msg == WM_SYSKEYUP {
                    return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
                }
                LRESULT(0)
            }
            WM_SYSCOMMAND => {
                if should_swallow_sys_command(wparam.0)
                    && !is_alt_space_sys_command(wparam.0, lparam.0)
                {
                    return LRESULT(0);
                }
                unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
            }
            WM_CHAR | WM_SYSCHAR => {
                if crate::child_window_host::should_yield_parent_message_to_child(
                    is_child_focus_yielded(hwnd, data),
                    msg,
                ) {
                    return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
                }
                if msg == WM_SYSCHAR {
                    let style = unsafe { GetWindowLongPtrW(hwnd, GWL_STYLE) } as u32;
                    if (style & WS_SYSMENU.0) == 0 && wparam.0 == usize::from(VK_SPACE.0) {
                        return LRESULT(0);
                    }
                    return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
                }
                LRESULT(0)
            }
            WM_IME_SETCONTEXT => {
                if crate::child_window_host::should_yield_parent_message_to_child(
                    is_child_focus_yielded(hwnd, data),
                    msg,
                ) {
                    return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
                }
                ime_trace(format!(
                    "ime setcontext active={} lparam=0x{:X}",
                    wparam.0, lparam.0
                ));
                unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
            }
            WM_IME_REQUEST => {
                if crate::child_window_host::should_yield_parent_message_to_child(
                    is_child_focus_yielded(hwnd, data),
                    msg,
                ) {
                    return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
                }
                if wparam.0 == IMR_QUERYCHARPOSITION as usize {
                    if let Some((caret_x, caret_y, line_height)) =
                        crate::win32_window::win32::ime_caret_client()
                    {
                        let mut origin = POINT {
                            x: caret_x,
                            y: caret_y,
                        };
                        let mut top_left = POINT { x: 0, y: 0 };
                        let mut client = RECT::default();
                        unsafe {
                            let _ = ClientToScreen(hwnd, &mut origin);
                            let _ = ClientToScreen(hwnd, &mut top_left);
                            let _ = GetClientRect(hwnd, &mut client);
                        }
                        let info = unsafe { &mut *(lparam.0 as *mut IMECHARPOSITION) };
                        info.dwSize = core::mem::size_of::<IMECHARPOSITION>() as u32;
                        info.pt = origin;
                        info.cLineHeight = line_height;
                        info.rcDocument = RECT {
                            left: top_left.x,
                            top: top_left.y,
                            right: top_left.x + client.right,
                            bottom: top_left.y + client.bottom,
                        };
                        return LRESULT(1);
                    }
                }
                unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
            }
            WM_IME_STARTCOMPOSITION => {
                if crate::child_window_host::should_yield_parent_message_to_child(
                    is_child_focus_yielded(hwnd, data),
                    msg,
                ) {
                    return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
                }
                if ime_trace_enabled() {
                    ime_trace(format!(
                        "ime start ime={:?} caret={:?}",
                        ime_description(),
                        crate::win32_window::win32::ime_caret_client()
                    ));
                }
                crate::win32_window::win32::reapply_ime_area(hwnd.0 as isize);
                data.events
                    .borrow_mut()
                    .push(PlatformEvent::Ime(ImeEvent::Enabled));
                sync_ime_preedit(data, hwnd);
                unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
            }
            WM_IME_NOTIFY => {
                if crate::child_window_host::should_yield_parent_message_to_child(
                    is_child_focus_yielded(hwnd, data),
                    msg,
                ) {
                    return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
                }
                sync_ime_preedit(data, hwnd);
                unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
            }
            WM_IME_COMPOSITION => {
                if crate::child_window_host::should_yield_parent_message_to_child(
                    is_child_focus_yielded(hwnd, data),
                    msg,
                ) {
                    return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
                }
                ime_trace(format!("ime composition flags=0x{:08X}", lparam.0));
                let himc = unsafe { ImmGetContext(hwnd) };
                if !himc.is_invalid() {
                    let flags = lparam.0 as u32;
                    if flags == 0 {
                        mark_ime_preedit_delivered("");
                        data.events
                            .borrow_mut()
                            .push(PlatformEvent::Ime(ImeEvent::Preedit(String::new(), None)));
                    }
                    if (flags & GCS_RESULTSTR.0) != 0 {
                        if let Some(commit) = imm_string(himc, GCS_RESULTSTR) {
                            ime_trace(format!("ime result {commit:?}"));
                            mark_ime_preedit_delivered("");
                            data.events
                                .borrow_mut()
                                .push(PlatformEvent::Ime(ImeEvent::Commit(commit)));
                        }
                    }
                    if (flags & GCS_COMPSTR.0) != 0 {
                        let preedit = imm_string(himc, GCS_COMPSTR).unwrap_or_default();
                        ime_trace(format!("ime preedit {preedit:?} flags=0x{flags:08X}"));
                        let cursor =
                            unsafe { ImmGetCompositionStringW(himc, GCS_CURSORPOS, None, 0) };
                        let sel = if cursor >= 0 {
                            let byte_pos = preedit
                                .char_indices()
                                .nth(cursor as usize)
                                .map_or(preedit.len(), |(idx, _)| idx);
                            Some((byte_pos, byte_pos))
                        } else {
                            None
                        };
                        mark_ime_preedit_delivered(&preedit);
                        data.events
                            .borrow_mut()
                            .push(PlatformEvent::Ime(ImeEvent::Preedit(preedit, sel)));
                    }
                    let _ = unsafe { ImmReleaseContext(hwnd, himc) };
                }
                let result = unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
                sync_ime_preedit(data, hwnd);
                result
            }
            WM_IME_ENDCOMPOSITION => {
                if crate::child_window_host::should_yield_parent_message_to_child(
                    is_child_focus_yielded(hwnd, data),
                    msg,
                ) {
                    return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
                }
                ime_trace("ime end");
                data.events
                    .borrow_mut()
                    .push(PlatformEvent::Ime(ImeEvent::Disabled));
                sync_ime_preedit(data, hwnd);
                unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
            }
            WM_DROPFILES => {
                let hdrop = HDROP(wparam.0 as *mut c_void);
                if !data.accept_file_drops {
                    unsafe { DragFinish(hdrop) };
                    return LRESULT(0);
                }
                let mut pt = POINT::default();
                let pos = if unsafe { DragQueryPoint(hdrop, &mut pt) }.as_bool() {
                    let scale = crate::win32_window::win32::scale_factor(hwnd.0 as isize);
                    Some(crate::drag_bridge::physical_client_to_logical(
                        pt.x, pt.y, scale,
                    ))
                } else {
                    None
                };
                let modifiers = current_modifiers();
                let count = unsafe { DragQueryFileW(hdrop, u32::MAX, None) };
                let mut dropped_paths = Vec::with_capacity(count as usize);
                for i in 0..count {
                    let len = unsafe { DragQueryFileW(hdrop, i, None) };
                    if len > 0 {
                        let mut buf = vec![0u16; (len + 1) as usize];
                        let copied = unsafe { DragQueryFileW(hdrop, i, Some(&mut buf)) };
                        if copied > 0 {
                            let path =
                                PathBuf::from(String::from_utf16_lossy(&buf[..copied as usize]));
                            dropped_paths.push(path);
                        }
                    }
                }
                unsafe { DragFinish(hdrop) };
                if !dropped_paths.is_empty() {
                    let is_from_temp_dir =
                        crate::drag_bridge::is_any_path_in_temp_dir(&dropped_paths);
                    let payload =
                        crate::drag_bridge::PlatformDragPayload::from_files(dropped_paths);
                    let ctx = crate::drag_bridge::ExternalDragContext {
                        allowed_effects: crate::drag_bridge::DropEffectMask::ALL,
                        preferred_effect: None,
                        modifiers,
                        is_right_drag: false,
                        is_virtual_files: false,
                        is_from_temp_dir,
                    };
                    let negotiated_effect = if let Some(negotiator) =
                        crate::drag_bridge::lookup_inbound_drop_negotiator(hwnd.0 as isize)
                    {
                        negotiator(pos, &ctx, &payload)
                    } else {
                        crate::drag_bridge::negotiate_drop_effect(
                            &ctx,
                            crate::drag_bridge::TargetDropCapabilities::default(),
                            crate::drag_bridge::ExternalDropPolicy::default(),
                        )
                    };
                    data.inbound_drag_events.borrow_mut().push(
                        crate::drag_bridge::InboundDragEvent {
                            phase: crate::drag_bridge::InboundDragPhase::Drop,
                            pos,
                            modifiers,
                            allowed_effects: ctx.allowed_effects,
                            preferred_effect: None,
                            is_right_drag: false,
                            negotiated_effect,
                            payload,
                            virtual_file_drop: None,
                            virtual_files_rejected_reason: None,
                        },
                    );
                    data.redraw_requested.store(true, Ordering::Release);
                }
                LRESULT(0)
            }
            WM_APP_WAKE => {
                data.redraw_requested.store(true, Ordering::Release);
                LRESULT(0)
            }
            _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
        }
    }

    struct WindowEntry {
        window: NativeWindow,
        state: PlatformState,
        a11y: Option<PlatformA11y>,
        deferred_integrations: super::DeferredWindowIntegrations,
        user_data: Rc<WindowUserData>,
        hwnd: HWND,
    }

    fn create_native_window(
        class_name: PCWSTR,
        hinstance: HINSTANCE,
        config: &WindowConfig,
        owner_hwnd: Option<HWND>,
    ) -> Result<WindowEntry, PlatformError> {
        let style = WINDOW_STYLE(compute_window_style(config));
        let (eff_min_w, eff_min_h) = config.effective_min_size();

        let sys_dpi = unsafe { GetDpiForSystem() };
        let init_scale = if sys_dpi == 0 {
            1.0
        } else {
            f64::from(sys_dpi) / 96.0
        };
        let init_logical_w = config.width.max(eff_min_w).max(1);
        let init_logical_h = config.height.max(eff_min_h).max(1);
        let init_phys_w = (f64::from(init_logical_w) * init_scale).round().max(1.0) as i32;
        let init_phys_h = (f64::from(init_logical_h) * init_scale).round().max(1.0) as i32;

        let (seed_x, seed_y) = if let Some((x, y)) = config.initial_position {
            (x, y)
        } else {
            match config.position {
                WindowPosition::CenterPrimary => (0, 0),
                WindowPosition::CenterActiveMonitor => {
                    let mut cursor_pt = POINT::default();
                    if unsafe { GetCursorPos(&mut cursor_pt) }.is_ok() {
                        (cursor_pt.x, cursor_pt.y)
                    } else {
                        (0, 0)
                    }
                }
                WindowPosition::Physical { x, y } => (x, y),
                WindowPosition::Logical { x, y } => (
                    (f64::from(x) * init_scale).round() as i32,
                    (f64::from(y) * init_scale).round() as i32,
                ),
                WindowPosition::SystemDefault => {
                    if config.decorations {
                        (CW_USEDEFAULT, CW_USEDEFAULT)
                    } else {
                        (0, 0)
                    }
                }
            }
        };

        let title_wide: Vec<u16> = config
            .title
            .encode_utf16()
            .chain(core::iter::once(0))
            .collect();

        let redraw_requested = Arc::new(AtomicBool::new(true));
        let destroyed = Arc::new(AtomicBool::new(false));
        let cursor = Arc::new(AtomicU32::new(CursorIcon::Default.to_u32()));
        let click_through = Arc::new(AtomicBool::new(config.floating_policy.click_through));
        let fullscreen = Arc::new(AtomicBool::new(false));
        let resize_anchor = Arc::new(AtomicU8::new(crate::resize::ResizeAnchor::NONE.to_bits()));
        let composition_hook = crate::resize::new_shared_composition_hook();
        let use_no_redirection_bitmap = super::style_bits::should_use_no_redirection_bitmap(config);
        let (eff_max_w, eff_max_h) = config.effective_max_size();
        let geometry_control = Arc::new(std::sync::Mutex::new(
            crate::win32_window::Win32WindowGeometryControl::new(
                crate::win32_window::Win32WindowSizeConstraints::new(
                    eff_min_w, eff_min_h, eff_max_w, eff_max_h,
                ),
            ),
        ));
        let content_shield = Arc::new(std::sync::Mutex::new(
            crate::content_shield::WindowContentShieldControl::default(),
        ));
        let user_data = Rc::new(WindowUserData {
            decorations: config.decorations,
            resizable: config.resizable,
            is_popup: false,
            no_activate: should_suppress_mouse_activate(
                config.role,
                config.floating_policy.no_activate,
            ),
            geometry_control: Arc::clone(&geometry_control),
            content_shield: Arc::clone(&content_shield),
            frame_extra_w: std::cell::Cell::new(0),
            frame_extra_h: std::cell::Cell::new(0),
            cursor: Arc::clone(&cursor),
            click_through: Arc::clone(&click_through),
            fullscreen: Arc::clone(&fullscreen),
            resize_anchor: Arc::clone(&resize_anchor),
            composition_hook: Arc::clone(&composition_hook),
            tracking_leave: std::cell::Cell::new(false),
            minimized: std::cell::Cell::new(false),
            last_modifiers: std::cell::Cell::new(Modifiers::default()),
            last_system_dark: std::cell::Cell::new(crate::win32_frame::system_prefers_dark_mode()),
            last_system_transparency: std::cell::Cell::new(
                crate::win32_frame::system_prefers_transparency(),
            ),
            last_system_accent: std::cell::Cell::new(
                crate::system_accent::read_system_accent_srgb8(),
            ),
            last_high_contrast: std::cell::Cell::new(Some(is_system_high_contrast())),
            last_date_time_format: RefCell::new(Some(
                crate::system_date_time::system_date_time_format(),
            )),
            last_monitor: std::cell::Cell::new(0),
            is_ghost: config.role == crate::floating::WindowRole::Ghost,
            accept_file_drops: should_accept_file_drops(config),
            mouse_down_inside: std::cell::Cell::new(false),
            nc_mouse_down_or_sizemove: std::cell::Cell::new(false),
            modal_timer_depth: std::cell::Cell::new(0),
            pressed_mouse_mask: std::cell::Cell::new(0),
            releasing_capture: std::cell::Cell::new(false),
            child_focus_yielded: std::cell::Cell::new(false),
            clipboard_listener_registered: std::cell::Cell::new(false),
            session_notification_registered: std::cell::Cell::new(false),
            inbound_drop_reg: std::cell::Cell::new(None),
            inbound_drag_events: RefCell::new(Vec::new()),
            events: RefCell::new(Vec::new()),
            redraw_requested: Arc::clone(&redraw_requested),
            destroyed: Arc::clone(&destroyed),
        });

        let ex_style = WINDOW_EX_STYLE(super::style_bits::compute_window_ex_style(config));
        let hwnd = unsafe {
            CreateWindowExW(
                ex_style,
                class_name,
                PCWSTR(title_wide.as_ptr()),
                style,
                seed_x,
                seed_y,
                init_phys_w,
                init_phys_h,
                owner_hwnd,
                None,
                Some(hinstance),
                Some(Rc::as_ptr(&user_data).cast::<c_void>()),
            )
        }
        .map_err(|err| PlatformError::Window(format!("CreateWindowExW failed: {err}")))?;

        unsafe {
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, Rc::as_ptr(&user_data) as isize);
        }
        if (ex_style & WS_EX_LAYERED) != WINDOW_EX_STYLE(0) {
            // SAFETY: `hwnd` 为刚通过 `CreateWindowExW` 创建的有效顶层窗口句柄；带 `WS_EX_LAYERED`
            // 建窗时必须显式初始化 `alpha = 255`，避免首帧因分层属性未初始化而不可见。
            unsafe {
                let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), 255, LWA_ALPHA);
            }
        }
        if !user_data.is_ghost && unsafe { AddClipboardFormatListener(hwnd) }.is_ok() {
            user_data.clipboard_listener_registered.set(true);
        }
        if !user_data.is_ghost
            && unsafe { WTSRegisterSessionNotification(hwnd, NOTIFY_FOR_THIS_SESSION) }.is_ok()
        {
            user_data.session_notification_registered.set(true);
        }
        let accept_file_drops = should_accept_file_drops(config);
        let defer_integrations = crate::backend::should_defer_post_present_integrations(config);
        if accept_file_drops && !defer_integrations {
            let elevation = crate::drag_bridge::current_process_elevation();
            let reg = crate::drag_bridge::install_inbound_drop_bridge(
                hwnd.0 as isize,
                elevation,
                WindowDropSink {
                    hwnd: hwnd.0 as isize,
                    user_data: Rc::downgrade(&user_data),
                },
            );
            user_data.inbound_drop_reg.set(Some(reg));
        }

        let has_backdrop = config
            .backdrop
            .is_some_and(|material| material != crate::win32_frame::WindowBackdropMaterial::None);
        if !config.decorations {
            crate::win32_frame::apply_borderless_dwm_with_config(
                hwnd.0 as isize,
                crate::win32_frame::BorderlessDwmConfig {
                    corner_preference: config.corner_preference,
                    borderless_shadow: config.borderless_shadow,
                },
                has_backdrop,
            );
        } else if config.corner_preference != crate::window::WindowCornerPreference::Default {
            let _ = crate::win32_frame::set_window_corner_preference(
                hwnd.0 as isize,
                config.corner_preference,
            );
        }

        let initial_dark = crate::win32_frame::system_prefers_dark_mode().unwrap_or(false);
        if let Some(icon) = config.resolved_window_icon(initial_dark) {
            let _ = crate::win32_frame::set_window_icon(hwnd.0 as isize, icon);
        }

        let monitor = unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) };
        let mut mi = MONITORINFO {
            cbSize: core::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        let monitor_scale = crate::win32_window::win32::scale_factor(hwnd.0 as isize);
        let work_area = if unsafe { GetMonitorInfoW(monitor, &mut mi) }.as_bool() {
            (
                mi.rcWork.left,
                mi.rcWork.top,
                mi.rcWork.right,
                mi.rcWork.bottom,
            )
        } else {
            (
                0,
                0,
                (1920.0 * monitor_scale).round() as i32,
                (1080.0 * monitor_scale).round() as i32,
            )
        };

        let (extra_w, extra_h) = if config.decorations {
            let mut client_rc = RECT::default();
            if unsafe { GetClientRect(hwnd, &mut client_rc) }.is_ok() {
                let cw = (client_rc.right - client_rc.left).max(1);
                let ch = (client_rc.bottom - client_rc.top).max(1);
                ((init_phys_w - cw).max(0), (init_phys_h - ch).max(0))
            } else {
                (0, 0)
            }
        } else {
            (0, 0)
        };
        user_data.frame_extra_w.set(extra_w);
        user_data.frame_extra_h.set(extra_h);

        let placement = resolve_window_placement(config, work_area, monitor_scale);
        let outer_w = placement.width + extra_w;
        let outer_h = placement.height + extra_h;
        let (final_x, final_y) = if let Some((x, y)) = config.initial_position {
            (x, y)
        } else {
            match config.position {
                WindowPosition::CenterPrimary | WindowPosition::CenterActiveMonitor => {
                    let work_w = (work_area.2 - work_area.0).max(1);
                    let work_h = (work_area.3 - work_area.1).max(1);
                    (
                        work_area.0 + ((work_w - outer_w) / 2).max(0),
                        work_area.1 + ((work_h - outer_h) / 2).max(0),
                    )
                }
                _ => (placement.x, placement.y),
            }
        };

        if config.initial_position.is_some()
            || !(config.decorations && matches!(config.position, WindowPosition::SystemDefault))
        {
            unsafe {
                let _ = SetWindowPos(
                    hwnd,
                    None,
                    final_x,
                    final_y,
                    outer_w,
                    outer_h,
                    SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
                );
            }
        } else if outer_w != init_phys_w || outer_h != init_phys_h {
            unsafe {
                let _ = SetWindowPos(
                    hwnd,
                    None,
                    0,
                    0,
                    outer_w,
                    outer_h,
                    ::windows::Win32::UI::WindowsAndMessaging::SWP_NOMOVE
                        | SWP_NOZORDER
                        | SWP_NOACTIVATE
                        | SWP_FRAMECHANGED,
                );
            }
        }

        user_data.events.borrow_mut().clear();

        let window = NativeWindow::from_win32(
            Window::new(
                hwnd.0 as isize,
                hinstance.0 as isize,
                config.decorations,
                cursor,
                click_through,
                fullscreen,
                geometry_control,
                redraw_requested,
                destroyed,
            )
            .with_content_shield(content_shield)
            .with_resize_anchor(resize_anchor)
            .with_no_redirection_bitmap(use_no_redirection_bitmap)
            .with_composition_hook(composition_hook),
        );
        let a11y = super::should_attach_win32_a11y_before_show(config)
            .then(|| PlatformA11y::for_win32(hwnd.0 as isize));
        let show_no_activate = should_show_no_activate(config);
        if config.visible {
            if !show_no_activate && config.initial_maximized {
                let normal_bounds = config.initial_normal_bounds.or_else(|| {
                    let mut rc = RECT::default();
                    if unsafe { GetWindowRect(hwnd, &mut rc) }.is_ok()
                        && rc.right > rc.left
                        && rc.bottom > rc.top
                    {
                        Some(crate::ScreenRect::new(
                            rc.left,
                            rc.top,
                            (rc.right - rc.left) as u32,
                            (rc.bottom - rc.top) as u32,
                        ))
                    } else {
                        None
                    }
                });
                if let Some(nb) = normal_bounds {
                    window.set_normal_bounds(nb);
                }
                window.set_maximized_with_bounds(true, normal_bounds);
            } else {
                let show_cmd = if show_no_activate {
                    SW_SHOWNOACTIVATE
                } else {
                    SW_SHOW
                };
                unsafe {
                    let _ = ShowWindow(hwnd, show_cmd);
                }
            }
        } else if !show_no_activate && config.initial_maximized {
            let current_outer = {
                let mut rc = RECT::default();
                if unsafe { GetWindowRect(hwnd, &mut rc) }.is_ok()
                    && rc.right > rc.left
                    && rc.bottom > rc.top
                {
                    Some(crate::ScreenRect::new(
                        rc.left,
                        rc.top,
                        (rc.right - rc.left) as u32,
                        (rc.bottom - rc.top) as u32,
                    ))
                } else {
                    None
                }
            };
            let target_monitor = unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) };
            let mut target_mi = MONITORINFO {
                cbSize: core::mem::size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            let target_work_area =
                if unsafe { GetMonitorInfoW(target_monitor, &mut target_mi) }.as_bool() {
                    (
                        target_mi.rcWork.left,
                        target_mi.rcWork.top,
                        target_mi.rcWork.right,
                        target_mi.rcWork.bottom,
                    )
                } else {
                    work_area
                };
            let (preserved_normal, work_rect) = resolve_deferred_maximized_bounds(
                config.initial_normal_bounds,
                current_outer,
                target_work_area,
            );
            if let Some(nb) = preserved_normal {
                window.set_normal_bounds(nb);
            }
            unsafe {
                let _ = SetWindowPos(
                    hwnd,
                    None,
                    work_rect.x,
                    work_rect.y,
                    work_rect.width as i32,
                    work_rect.height as i32,
                    SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
                );
            }
            user_data.events.borrow_mut().clear();
        }
        let size = window.inner_size();
        let mut state = PlatformState::new(
            config,
            Extent::new(size.width, size.height),
            PresentWaitPolicy::from_extensions(&[]),
        );
        state.scale_factor = window.scale_factor();
        state.visible = window.is_visible().unwrap_or(true);
        if show_no_activate {
            state.focused = false;
        }

        Ok(WindowEntry {
            window,
            state,
            a11y,
            deferred_integrations: super::DeferredWindowIntegrations::new(
                accept_file_drops,
                defer_integrations,
            ),
            user_data,
            hwnd,
        })
    }

    fn resolve_popup_rect(
        config: &crate::popup_host::PopupWindowConfig,
    ) -> crate::window::ScreenRect {
        if !config.clamp_to_work_area {
            return config.screen_rect;
        }
        let anchor = POINT {
            x: config.screen_rect.x,
            y: config.screen_rect.y,
        };
        let monitor = unsafe { MonitorFromPoint(anchor, MONITOR_DEFAULTTONEAREST) };
        let mut mi = MONITORINFO {
            cbSize: core::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if unsafe { GetMonitorInfoW(monitor, &mut mi) }.as_bool() {
            let work_area = crate::window::ScreenRect::new(
                mi.rcWork.left,
                mi.rcWork.top,
                (mi.rcWork.right - mi.rcWork.left).max(0) as u32,
                (mi.rcWork.bottom - mi.rcWork.top).max(0) as u32,
            );
            crate::popup_host::clamp_popup_to_work_area(config.screen_rect, work_area)
        } else {
            config.screen_rect
        }
    }

    fn create_native_popup_window(
        class_name: PCWSTR,
        hinstance: HINSTANCE,
        owner_hwnd: Option<HWND>,
        popup_id: u64,
        config: &crate::popup_host::PopupWindowConfig,
    ) -> Result<WindowEntry, PlatformError> {
        let rect = resolve_popup_rect(config);
        let width = rect.width.max(1) as i32;
        let height = rect.height.max(1) as i32;

        let redraw_requested = Arc::new(AtomicBool::new(true));
        let destroyed = Arc::new(AtomicBool::new(false));
        let cursor = Arc::new(AtomicU32::new(CursorIcon::Default.to_u32()));
        let click_through = Arc::new(AtomicBool::new(false));
        let fullscreen = Arc::new(AtomicBool::new(false));
        let resize_anchor = Arc::new(AtomicU8::new(crate::resize::ResizeAnchor::NONE.to_bits()));
        let geometry_control = Arc::new(std::sync::Mutex::new(
            crate::win32_window::Win32WindowGeometryControl::default(),
        ));
        let content_shield = Arc::new(std::sync::Mutex::new(
            crate::content_shield::WindowContentShieldControl::default(),
        ));
        let user_data = Rc::new(WindowUserData {
            decorations: false,
            resizable: false,
            is_popup: true,
            no_activate: true,
            geometry_control: Arc::clone(&geometry_control),
            content_shield: Arc::clone(&content_shield),
            frame_extra_w: std::cell::Cell::new(0),
            frame_extra_h: std::cell::Cell::new(0),
            cursor: Arc::clone(&cursor),
            click_through: Arc::clone(&click_through),
            fullscreen: Arc::clone(&fullscreen),
            resize_anchor: Arc::clone(&resize_anchor),
            composition_hook: crate::resize::new_shared_composition_hook(),
            tracking_leave: std::cell::Cell::new(false),
            minimized: std::cell::Cell::new(false),
            last_modifiers: std::cell::Cell::new(Modifiers::default()),
            last_system_dark: std::cell::Cell::new(crate::win32_frame::system_prefers_dark_mode()),
            last_system_transparency: std::cell::Cell::new(
                crate::win32_frame::system_prefers_transparency(),
            ),
            last_system_accent: std::cell::Cell::new(
                crate::system_accent::read_system_accent_srgb8(),
            ),
            last_high_contrast: std::cell::Cell::new(Some(is_system_high_contrast())),
            last_date_time_format: RefCell::new(Some(
                crate::system_date_time::system_date_time_format(),
            )),
            last_monitor: std::cell::Cell::new(0),
            is_ghost: true,
            accept_file_drops: false,
            mouse_down_inside: std::cell::Cell::new(false),
            nc_mouse_down_or_sizemove: std::cell::Cell::new(false),
            modal_timer_depth: std::cell::Cell::new(0),
            pressed_mouse_mask: std::cell::Cell::new(0),
            releasing_capture: std::cell::Cell::new(false),
            child_focus_yielded: std::cell::Cell::new(false),
            clipboard_listener_registered: std::cell::Cell::new(false),
            session_notification_registered: std::cell::Cell::new(false),
            inbound_drop_reg: std::cell::Cell::new(None),
            inbound_drag_events: RefCell::new(Vec::new()),
            events: RefCell::new(Vec::new()),
            redraw_requested: Arc::clone(&redraw_requested),
            destroyed: Arc::clone(&destroyed),
        });

        let style = WINDOW_STYLE(config.win32_style_bits());
        let ex_style = WINDOW_EX_STYLE(config.win32_ex_style_bits());
        let hwnd = unsafe {
            CreateWindowExW(
                ex_style,
                class_name,
                w!(""),
                style,
                rect.x,
                rect.y,
                width,
                height,
                owner_hwnd,
                None,
                Some(hinstance),
                Some(Rc::as_ptr(&user_data).cast::<c_void>()),
            )
        }
        .map_err(|err| PlatformError::Window(format!("CreateWindowExW popup failed: {err}")))?;

        unsafe {
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, Rc::as_ptr(&user_data) as isize);
            let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        }

        user_data.events.borrow_mut().clear();

        let window = NativeWindow::from_win32(
            Window::new(
                hwnd.0 as isize,
                hinstance.0 as isize,
                false,
                cursor,
                click_through,
                fullscreen,
                geometry_control,
                redraw_requested,
                destroyed,
            )
            .with_popup_id(popup_id)
            .with_content_shield(content_shield)
            .with_resize_anchor(resize_anchor),
        );
        let a11y = None;
        let popup_win_cfg = WindowConfig {
            title: String::new(),
            width: rect.width.max(1),
            height: rect.height.max(1),
            resizable: false,
            decorations: false,
            min_width: 1,
            min_height: 1,
            visible: true,
            ..WindowConfig::default()
        };
        let mut state = PlatformState::new(
            &popup_win_cfg,
            Extent::new(rect.width.max(1), rect.height.max(1)),
            PresentWaitPolicy::from_extensions(&[]),
        );
        state.scale_factor = window.scale_factor();
        state.visible = true;
        state.focused = false;

        Ok(WindowEntry {
            window,
            state,
            a11y,
            deferred_integrations: super::DeferredWindowIntegrations::new(false, false),
            user_data,
            hwnd,
        })
    }

    fn reposition_native_popup_window(hwnd: HWND, config: &crate::popup_host::PopupWindowConfig) {
        let rect = resolve_popup_rect(config);
        let insert_after = if config.topmost {
            Some(HWND_TOPMOST)
        } else {
            None
        };
        let flags = if config.topmost {
            SWP_NOACTIVATE
        } else {
            SWP_NOACTIVATE | SWP_NOZORDER
        };
        unsafe {
            let _ = SetWindowPos(
                hwnd,
                insert_after,
                rect.x,
                rect.y,
                rect.width.max(1) as i32,
                rect.height.max(1) as i32,
                flags,
            );
        }
    }

    struct OleScope {
        initialized: bool,
    }

    impl OleScope {
        fn enter() -> Self {
            // SAFETY: 必须在创建窗口、泵消息的同一线程、且在输入法首次激活之前调用。
            let result = unsafe { OleInitialize(None) };
            let initialized = result.is_ok();
            let _ = crate::ole_drag::init_com_low_mandatory_security();
            let code = result.as_ref().err().map_or(0, |err| err.code().0);
            ime_trace(format!(
                "OleInitialize hr=0x{code:08X} ok={initialized} (0x80010106=thread already STA)"
            ));
            Self { initialized }
        }
    }

    impl Drop for OleScope {
        fn drop(&mut self) {
            let _ = crate::clipboard::SystemClipboard::flush_clipboard();
            if self.initialized {
                unsafe { OleUninitialize() };
            }
        }
    }

    pub(crate) fn run_event_loop<A: PlatformApp>(
        config: WindowConfig,
        mut app: A,
    ) -> Result<(), PlatformError> {
        let _ole = OleScope::enter();
        let hmodule = unsafe { GetModuleHandleW(None) }
            .map_err(|err| PlatformError::EventLoop(format!("GetModuleHandleW failed: {err}")))?;
        let hinstance = HINSTANCE(hmodule.0);
        let class_name = w!("UnboundUiWindowClass");
        let ghost_class_name = w!("UnboundUiGhostClass");
        let default_cursor = unsafe { LoadCursorW(None, IDC_ARROW) }.unwrap_or_default();

        let wc = WNDCLASSEXW {
            cbSize: core::mem::size_of::<WNDCLASSEXW>() as u32,
            style: Default::default(),
            lpfnWndProc: Some(wnd_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: hinstance,
            hIcon: Default::default(),
            hCursor: default_cursor,
            hbrBackground: Default::default(),
            lpszMenuName: PCWSTR::null(),
            lpszClassName: class_name,
            hIconSm: Default::default(),
        };
        unsafe { RegisterClassExW(&wc) };

        let ghost_wc = WNDCLASSEXW {
            cbSize: core::mem::size_of::<WNDCLASSEXW>() as u32,
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(wnd_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: hinstance,
            hIcon: Default::default(),
            hCursor: default_cursor,
            hbrBackground: Default::default(),
            lpszMenuName: PCWSTR::null(),
            lpszClassName: ghost_class_name,
            hIconSm: Default::default(),
        };
        unsafe { RegisterClassExW(&ghost_wc) };

        let primary_class = if super::style_bits::should_use_layered_ghost_class(
            config.role,
            config.floating_policy,
        ) {
            ghost_class_name
        } else {
            class_name
        };
        let primary_entry = create_native_window(primary_class, hinstance, &config, None)?;
        let mut primary_id = primary_entry.window.id();
        let primary_hwnd_atomic = Arc::new(AtomicIsize::new(primary_entry.window.raw_win32_hwnd()));
        let wake_pending = Arc::new(AtomicBool::new(false));

        let wake_target = Arc::clone(&primary_hwnd_atomic);
        let wake_flag = Arc::clone(&wake_pending);
        let waker: Arc<dyn Fn() + Send + Sync> = Arc::new(move || {
            wake_flag.store(true, Ordering::Release);
            let hwnd = wake_target.load(Ordering::Acquire);
            if hwnd != 0 {
                unsafe {
                    let _ = PostMessageW(
                        Some(HWND(hwnd as *mut c_void)),
                        WM_APP_WAKE,
                        WPARAM(0),
                        LPARAM(0),
                    );
                }
            }
        });

        let mut windows = vec![primary_entry];
        let mut popup_registry = crate::popup_host::PopupHostRegistry::new();
        let mut popup_windows: Vec<(u64, WindowEntry)> = Vec::new();
        app.attach_waker(waker);
        let first = &mut windows[0];
        app.resumed(&mut first.state, &first.window);

        let mut msg = MSG::default();
        let high_res_timer = HighResWaitableTimer::try_create();
        let high_res_available = high_res_timer.is_some();
        for entry in &mut windows {
            entry
                .state
                .pacer
                .set_high_res_timer_available(high_res_available);
            if let Some(hz) = entry.window.refresh_rate_hz() {
                entry.state.pacer.set_display_refresh_hz(hz);
            }
        }
        let mut last_occlusion_probe = Instant::now();
        const OCCLUSION_PROBE_INTERVAL: Duration =
            crate::overlay_host::DEFAULT_OCCLUSION_POLL_INTERVAL;
        let elevated_drop_fallback = crate::drag_bridge::select_inbound_drop_strategy(
            crate::drag_bridge::current_process_elevation(),
        )
            == crate::drag_bridge::InboundDropStrategy::ElevatedWmDropFilesFallback;
        let mut elevated_hover_poller = crate::drag_bridge::ElevatedDropHoverPoller::new();

        'main_loop: while !windows.is_empty() {
            MainLoopHeartbeat::global().set_phase(MainLoopPhase::EventDispatch);
            let mut modal_exit = false;
            while unsafe { PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE) }.as_bool() {
                if msg.message == WM_QUIT {
                    break 'main_loop;
                }
                unsafe {
                    let _ = TranslateMessage(&msg);
                }
                {
                    let mut modal_step = |target_hwnd: HWND, trigger: super::ModalFrameTrigger| {
                        if modal_exit {
                            return;
                        }
                        match trigger {
                            super::ModalFrameTrigger::Resize => {
                                let Some(entry) =
                                    windows.iter_mut().find(|e| e.hwnd == target_hwnd)
                                else {
                                    return;
                                };
                                let pending: Vec<PlatformEvent> =
                                    entry.user_data.events.borrow_mut().drain(..).collect();
                                if pending.is_empty() {
                                    return;
                                }
                                let now = Instant::now();
                                let active_anchor = crate::resize::ResizeAnchor::from_bits(
                                    entry.user_data.resize_anchor.load(Ordering::Acquire),
                                );
                                entry.state.set_resize_anchor(active_anchor);
                                entry
                                    .state
                                    .set_modal_resize_active(active_anchor.is_active());
                                entry
                                    .state
                                    .set_pointer_captured(entry.window.has_mouse_capture());
                                for platform_event in pending {
                                    if matches!(platform_event, PlatformEvent::CloseRequested) {
                                        entry.user_data.events.borrow_mut().push(platform_event);
                                        return;
                                    }
                                    if matches!(
                                        platform_event,
                                        PlatformEvent::MonitorChanged { .. }
                                            | PlatformEvent::DisplayTopologyChanged
                                    ) && let Some(hz) = entry.window.refresh_rate_hz()
                                    {
                                        entry.state.pacer.set_display_refresh_hz(hz);
                                    }
                                    for out in apply(&mut entry.state, &platform_event, now) {
                                        if app.event(&mut entry.state, &entry.window, out)
                                            == Flow::Exit
                                        {
                                            modal_exit = true;
                                            return;
                                        }
                                    }
                                }
                                entry.state.pacer.request_immediate(now);
                                if app.frame(&mut entry.state, &entry.window) == Flow::Exit {
                                    modal_exit = true;
                                }
                            }
                            super::ModalFrameTrigger::Tick => {
                                let tick_now = Instant::now();
                                for entry in &mut windows {
                                    let pending: Vec<PlatformEvent> =
                                        entry.user_data.events.borrow_mut().drain(..).collect();
                                    if pending.is_empty() {
                                        continue;
                                    }
                                    let active_anchor = crate::resize::ResizeAnchor::from_bits(
                                        entry.user_data.resize_anchor.load(Ordering::Acquire),
                                    );
                                    entry.state.set_resize_anchor(active_anchor);
                                    entry
                                        .state
                                        .set_modal_resize_active(active_anchor.is_active());
                                    entry
                                        .state
                                        .set_pointer_captured(entry.window.has_mouse_capture());
                                    for platform_event in pending {
                                        if matches!(platform_event, PlatformEvent::CloseRequested) {
                                            entry
                                                .user_data
                                                .events
                                                .borrow_mut()
                                                .push(platform_event);
                                            continue;
                                        }
                                        if matches!(
                                            platform_event,
                                            PlatformEvent::MonitorChanged { .. }
                                                | PlatformEvent::DisplayTopologyChanged
                                        ) && let Some(hz) = entry.window.refresh_rate_hz()
                                        {
                                            entry.state.pacer.set_display_refresh_hz(hz);
                                        }
                                        for out in
                                            apply(&mut entry.state, &platform_event, tick_now)
                                        {
                                            if app.event(&mut entry.state, &entry.window, out)
                                                == Flow::Exit
                                            {
                                                modal_exit = true;
                                                return;
                                            }
                                        }
                                    }
                                }
                                for (_, popup_entry) in &mut popup_windows {
                                    let pending: Vec<PlatformEvent> = popup_entry
                                        .user_data
                                        .events
                                        .borrow_mut()
                                        .drain(..)
                                        .collect();
                                    for platform_event in pending {
                                        for out in
                                            apply(&mut popup_entry.state, &platform_event, tick_now)
                                        {
                                            if app.event(
                                                &mut popup_entry.state,
                                                &popup_entry.window,
                                                out,
                                            ) == Flow::Exit
                                            {
                                                modal_exit = true;
                                                return;
                                            }
                                        }
                                    }
                                }
                                let woke = wake_pending.swap(false, Ordering::AcqRel);
                                if woke {
                                    for entry in &mut windows {
                                        if !entry.state.pacer.is_suspended() {
                                            entry.state.pacer.request_frame(tick_now);
                                        }
                                    }
                                }
                                let frame_now = Instant::now();
                                let app_wake_due = app.next_wake().is_some_and(|t| t <= frame_now);
                                for entry in &mut windows {
                                    if entry.state.pacer.is_suspended() {
                                        if woke
                                            && app.frame(&mut entry.state, &entry.window)
                                                == Flow::Exit
                                        {
                                            modal_exit = true;
                                            return;
                                        }
                                        continue;
                                    }
                                    let redraw = entry
                                        .user_data
                                        .redraw_requested
                                        .swap(false, Ordering::AcqRel);
                                    let should_render = crate::pacing::evaluate_window_render_gate(
                                        &mut entry.state.pacer,
                                        redraw,
                                        app_wake_due,
                                        frame_now,
                                    );
                                    if !should_render {
                                        continue;
                                    }
                                    entry.state.pacer.clear_pending_frame();
                                    if app.frame(&mut entry.state, &entry.window) == Flow::Exit {
                                        modal_exit = true;
                                        return;
                                    }
                                }
                                for (_, popup_entry) in &mut popup_windows {
                                    if popup_entry.state.pacer.is_suspended() {
                                        continue;
                                    }
                                    let redraw = popup_entry
                                        .user_data
                                        .redraw_requested
                                        .swap(false, Ordering::AcqRel);
                                    let should_render = crate::pacing::evaluate_window_render_gate(
                                        &mut popup_entry.state.pacer,
                                        redraw,
                                        app_wake_due,
                                        frame_now,
                                    );
                                    if should_render {
                                        popup_entry.state.pacer.clear_pending_frame();
                                        if app.frame(&mut popup_entry.state, &popup_entry.window)
                                            == Flow::Exit
                                        {
                                            modal_exit = true;
                                            return;
                                        }
                                    }
                                }
                            }
                        }
                    };
                    let _guard = ModalDispatchGuard::install(&mut modal_step);
                    unsafe {
                        DispatchMessageW(&msg);
                    }
                }
                crate::crash_guard::propagate_pending_ffi_panic();
                if modal_exit {
                    break 'main_loop;
                }
            }

            for entry in &mut windows {
                let active_anchor = crate::resize::ResizeAnchor::from_bits(
                    entry.user_data.resize_anchor.load(Ordering::Acquire),
                );
                entry.state.set_resize_anchor(active_anchor);
                entry
                    .state
                    .set_modal_resize_active(active_anchor.is_active());
                let events: Vec<PlatformEvent> =
                    entry.user_data.events.borrow_mut().drain(..).collect();

                for platform_event in events {
                    let now = Instant::now();
                    if matches!(platform_event, PlatformEvent::CloseRequested) {
                        let flow = app.event(&mut entry.state, &entry.window, platform_event);
                        if flow == Flow::Exit {
                            break 'main_loop;
                        }
                        break;
                    }

                    if matches!(platform_event, PlatformEvent::FileDrop(_)) {
                        elevated_hover_poller.clear_on_drop();
                    }
                    if matches!(
                        platform_event,
                        PlatformEvent::MonitorChanged { .. }
                            | PlatformEvent::DisplayTopologyChanged
                    ) {
                        if let Some(hz) = entry.window.refresh_rate_hz() {
                            entry.state.pacer.set_display_refresh_hz(hz);
                        }
                    }
                    entry
                        .state
                        .set_pointer_captured(entry.window.has_mouse_capture());
                    for out in apply(&mut entry.state, &platform_event, now) {
                        if app.event(&mut entry.state, &entry.window, out) == Flow::Exit {
                            break 'main_loop;
                        }
                    }
                }

                let inbound_events: Vec<crate::drag_bridge::InboundDragEvent> = entry
                    .user_data
                    .inbound_drag_events
                    .borrow_mut()
                    .drain(..)
                    .collect();
                for event in inbound_events {
                    if event.is_drop() {
                        elevated_hover_poller.clear_on_drop();
                    }
                    app.on_inbound_drag_payload(&entry.window, &event);
                }
            }

            for entry in &mut windows {
                if entry.state.minimized || !entry.state.visible {
                    let owner_id = crate::windows::WindowId(entry.window.raw_win32_hwnd() as u64);
                    let dismissed = popup_registry.close_for_owner(owner_id);
                    for action in dismissed {
                        if let crate::popup_host::PopupSyncAction::Close { id, .. } = action {
                            if let Some(pos) = popup_windows.iter().position(|(pid, _)| *pid == id)
                            {
                                let (_, popup_entry) = popup_windows.remove(pos);
                                app.window_closing(&popup_entry.window);
                                if !popup_entry.window.is_destroyed() {
                                    let _ = unsafe { DestroyWindow(popup_entry.hwnd) };
                                }
                            }
                            let now = Instant::now();
                            for out in
                                apply(&mut entry.state, &PlatformEvent::PopupDismissed { id }, now)
                            {
                                if app.event(&mut entry.state, &entry.window, out) == Flow::Exit {
                                    break 'main_loop;
                                }
                            }
                        }
                    }
                }
            }

            for (_, popup_entry) in &mut popup_windows {
                let events: Vec<PlatformEvent> = popup_entry
                    .user_data
                    .events
                    .borrow_mut()
                    .drain(..)
                    .collect();
                for platform_event in events {
                    let now = Instant::now();
                    for out in apply(&mut popup_entry.state, &platform_event, now) {
                        if app.event(&mut popup_entry.state, &popup_entry.window, out) == Flow::Exit
                        {
                            break 'main_loop;
                        }
                    }
                }
            }

            if windows.is_empty() {
                break;
            }

            let probe_now = Instant::now();
            if elevated_drop_fallback {
                let any_mouse_down_inside = windows.iter().any(|e| {
                    e.user_data.mouse_down_inside.get()
                        || e.user_data.nc_mouse_down_or_sizemove.get()
                });
                let gate = crate::drag_bridge::ElevatedHoverPollGate {
                    mouse_down_inside: any_mouse_down_inside,
                    internal_drag_active: app.is_internal_drag_active(),
                };
                let (left_button_down, cursor_over_app_window, cursor_screen) =
                    if gate.allows_poll() {
                        let excluded: Vec<isize> = windows
                            .iter()
                            .filter(|e| e.user_data.is_ghost)
                            .map(|e| e.hwnd.0 as isize)
                            .chain(popup_windows.iter().map(|(_, p)| p.hwnd.0 as isize))
                            .collect();
                        let targets: Vec<isize> = windows
                            .iter()
                            .filter(|e| !e.user_data.is_ghost)
                            .map(|e| e.hwnd.0 as isize)
                            .collect();
                        let filter = crate::z_order::ZOrderProbeFilter::for_current_process()
                            .with_excluded_hwnds(excluded)
                            .with_app_target_hwnds(targets);
                        crate::drag_bridge::sample_elevated_drag_hover(&filter)
                    } else {
                        (false, None, (0, 0))
                    };
                let transition =
                    elevated_hover_poller.step(crate::drag_bridge::ElevatedHoverSample {
                        now: probe_now,
                        gate,
                        left_button_down,
                        cursor_over_app_window,
                        cursor_screen,
                    });
                match transition {
                    crate::drag_bridge::ElevatedHoverTransition::HoverEntered {
                        target_hwnd,
                        cursor_screen,
                    }
                    | crate::drag_bridge::ElevatedHoverTransition::HoverMoved {
                        target_hwnd,
                        cursor_screen,
                    } => {
                        if let Some(entry) =
                            windows.iter().find(|e| e.hwnd.0 as isize == target_hwnd)
                        {
                            app.on_elevated_drag_hover(&entry.window, true, cursor_screen);
                        }
                    }
                    crate::drag_bridge::ElevatedHoverTransition::HoverLeft { previous_hwnd } => {
                        if let Some(entry) =
                            windows.iter().find(|e| e.hwnd.0 as isize == previous_hwnd)
                        {
                            app.on_elevated_drag_hover(&entry.window, false, cursor_screen);
                        }
                    }
                    crate::drag_bridge::ElevatedHoverTransition::None => {}
                }
            }
            if probe_now.saturating_duration_since(last_occlusion_probe) >= OCCLUSION_PROBE_INTERVAL
            {
                last_occlusion_probe = probe_now;
                for entry in &mut windows {
                    let occluded = probe_window_occluded(entry.hwnd);
                    if occluded != entry.state.occluded {
                        for out in apply(
                            &mut entry.state,
                            &PlatformEvent::Occluded(occluded),
                            probe_now,
                        ) {
                            if app.event(&mut entry.state, &entry.window, out) == Flow::Exit {
                                break 'main_loop;
                            }
                        }
                    }
                }
            }

            let woke = wake_pending.swap(false, Ordering::AcqRel);
            if woke {
                let wake_now = Instant::now();
                for entry in &mut windows {
                    if !entry.state.pacer.is_suspended() {
                        entry.state.pacer.request_frame(wake_now);
                    }
                }
            }

            MainLoopHeartbeat::global().set_phase(MainLoopPhase::Rendering);
            let frame_now = Instant::now();
            let app_wake_due = app.next_wake().is_some_and(|t| t <= frame_now);
            for entry in &mut windows {
                if entry.state.pacer.is_suspended() {
                    if woke && app.frame(&mut entry.state, &entry.window) == Flow::Exit {
                        break 'main_loop;
                    }
                    continue;
                }
                let redraw = entry
                    .user_data
                    .redraw_requested
                    .swap(false, Ordering::AcqRel);
                let mut should_render = crate::pacing::evaluate_window_render_gate(
                    &mut entry.state.pacer,
                    redraw,
                    app_wake_due,
                    frame_now,
                );
                if !should_render && entry.state.pacer.within_spin_lead(frame_now) {
                    let hit = entry.state.pacer.spin_to_deadline();
                    should_render = entry.state.pacer.should_render(hit);
                }
                if !should_render {
                    continue;
                }
                entry.state.pacer.clear_pending_frame();
                if app.frame(&mut entry.state, &entry.window) == Flow::Exit {
                    break 'main_loop;
                }
                let window_revealed =
                    entry.state.visible || entry.window.is_visible() == Some(true);
                if let Some(attach_drop) = entry
                    .deferred_integrations
                    .poll_attach_after_reveal(window_revealed)
                {
                    if attach_drop {
                        let existing_drop = entry.user_data.inbound_drop_reg.take();
                        if existing_drop.is_some() {
                            entry.user_data.inbound_drop_reg.set(existing_drop);
                        } else {
                            let elevation = crate::drag_bridge::current_process_elevation();
                            let reg = crate::drag_bridge::install_inbound_drop_bridge(
                                entry.hwnd.0 as isize,
                                elevation,
                                WindowDropSink {
                                    hwnd: entry.hwnd.0 as isize,
                                    user_data: Rc::downgrade(&entry.user_data),
                                },
                            );
                            entry.user_data.inbound_drop_reg.set(Some(reg));
                        }
                    }
                }
                if let Some(a11y) = entry.a11y.as_mut() {
                    if pump_a11y(&mut app, a11y, &mut entry.state, &entry.window) == Flow::Exit {
                        break 'main_loop;
                    }
                }
            }

            for (_, popup_entry) in &mut popup_windows {
                if popup_entry.state.pacer.is_suspended() {
                    continue;
                }
                let redraw = popup_entry
                    .user_data
                    .redraw_requested
                    .swap(false, Ordering::AcqRel);
                let should_render = crate::pacing::evaluate_window_render_gate(
                    &mut popup_entry.state.pacer,
                    redraw,
                    app_wake_due,
                    frame_now,
                );
                if should_render {
                    popup_entry.state.pacer.clear_pending_frame();
                    if app.frame(&mut popup_entry.state, &popup_entry.window) == Flow::Exit {
                        break 'main_loop;
                    }
                }
            }

            for close_id in app.take_popup_close_requests() {
                if let Some(crate::popup_host::PopupSyncAction::Close { id, .. }) =
                    popup_registry.close_popup(close_id)
                {
                    if let Some(pos) = popup_windows.iter().position(|(pid, _)| *pid == id) {
                        let (_, popup_entry) = popup_windows.remove(pos);
                        app.window_closing(&popup_entry.window);
                        if !popup_entry.window.is_destroyed() {
                            let _ = unsafe { DestroyWindow(popup_entry.hwnd) };
                        }
                    }
                }
            }

            for (popup_id, popup_cfg) in app.take_popup_sync_requests() {
                let Some(action) = popup_registry.sync_popup(popup_id, popup_cfg) else {
                    continue;
                };
                match action {
                    crate::popup_host::PopupSyncAction::Create { id, config, .. } => {
                        let owner_hwnd = windows
                            .iter()
                            .find(|w| {
                                crate::windows::WindowId(w.window.raw_win32_hwnd() as u64)
                                    == config.owner
                            })
                            .or_else(|| windows.first())
                            .map(|w| w.hwnd);
                        if let Ok(mut popup_entry) = create_native_popup_window(
                            class_name, hinstance, owner_hwnd, id, &config,
                        ) {
                            let popup_win_id = crate::windows::WindowId(
                                popup_entry.window.raw_win32_hwnd() as u64,
                            );
                            let _ = popup_registry.bind_native_window(id, popup_win_id);
                            popup_entry
                                .state
                                .pacer
                                .set_high_res_timer_available(high_res_available);
                            if let Some(hz) = popup_entry.window.refresh_rate_hz() {
                                popup_entry.state.pacer.set_display_refresh_hz(hz);
                            }
                            app.window_created(&mut popup_entry.state, &popup_entry.window);
                            popup_windows.push((id, popup_entry));
                        }
                    }
                    crate::popup_host::PopupSyncAction::Reposition { id, config, .. } => {
                        if let Some((_, popup_entry)) =
                            popup_windows.iter().find(|(pid, _)| *pid == id)
                        {
                            reposition_native_popup_window(popup_entry.hwnd, &config);
                        }
                    }
                    crate::popup_host::PopupSyncAction::Close { id, .. } => {
                        if let Some(pos) = popup_windows.iter().position(|(pid, _)| *pid == id) {
                            let (_, popup_entry) = popup_windows.remove(pos);
                            app.window_closing(&popup_entry.window);
                            if !popup_entry.window.is_destroyed() {
                                let _ = unsafe { DestroyWindow(popup_entry.hwnd) };
                            }
                        }
                    }
                }
            }
            popup_windows.retain(|(_, entry)| !entry.window.is_destroyed());

            while let Some(extra_config) = app.take_window_request() {
                let target_class = if super::style_bits::should_use_layered_ghost_class(
                    extra_config.role,
                    extra_config.floating_policy,
                ) {
                    ghost_class_name
                } else {
                    class_name
                };
                let owner_candidates: Vec<(crate::windows::WindowId, bool)> = windows
                    .iter()
                    .map(|w| {
                        (
                            crate::windows::WindowId(w.window.raw_win32_hwnd() as u64),
                            w.window.is_destroyed(),
                        )
                    })
                    .collect();
                let owner_hwnd =
                    super::resolve_owned_window_parent_index(extra_config.owner, &owner_candidates)
                        .map(|idx| windows[idx].hwnd);
                let Ok(mut entry) =
                    create_native_window(target_class, hinstance, &extra_config, owner_hwnd)
                else {
                    break;
                };
                entry
                    .state
                    .pacer
                    .set_high_res_timer_available(high_res_available);
                if let Some(hz) = entry.window.refresh_rate_hz() {
                    entry.state.pacer.set_display_refresh_hz(hz);
                }
                app.window_created(&mut entry.state, &entry.window);
                windows.push(entry);
            }

            for close_id in app.take_window_close_requests() {
                if let Some(pos) = windows.iter().position(|e| {
                    crate::windows::WindowId(e.window.raw_win32_hwnd() as u64) == close_id
                }) {
                    let entry = windows.remove(pos);
                    let closed_was_primary = entry.window.id() == primary_id;
                    for action in popup_registry.close_for_owner(close_id) {
                        if let crate::popup_host::PopupSyncAction::Close { id, .. } = action {
                            if let Some(ppos) = popup_windows.iter().position(|(pid, _)| *pid == id)
                            {
                                let (_, popup_entry) = popup_windows.remove(ppos);
                                app.window_closing(&popup_entry.window);
                                if !popup_entry.window.is_destroyed() {
                                    let _ = unsafe { DestroyWindow(popup_entry.hwnd) };
                                }
                            }
                        }
                    }
                    app.window_closing(&entry.window);
                    if !entry.window.is_destroyed() {
                        let _ = unsafe { DestroyWindow(entry.hwnd) };
                    }
                    if closed_was_primary {
                        if let Some(next_primary) = windows.first() {
                            primary_id = next_primary.window.id();
                            primary_hwnd_atomic
                                .store(next_primary.window.raw_win32_hwnd(), Ordering::Release);
                        } else {
                            primary_hwnd_atomic.store(0, Ordering::Release);
                        }
                    }
                }
            }

            windows.retain(|entry| !entry.window.is_destroyed());
            if windows.is_empty() {
                break;
            }
            for (sync_id, sync) in app.take_pending_floating_syncs() {
                if let Some(entry) = windows
                    .iter_mut()
                    .find(|e| crate::windows::WindowId(e.window.raw_win32_hwnd() as u64) == sync_id)
                {
                    apply_floating_live_sync(&entry.window, sync);
                    if let Some(vis) = sync.visible {
                        entry.state.visible = vis;
                        entry.state.pacer.set_visible(vis);
                        if vis {
                            entry.state.occluded = false;
                            entry.state.minimized = false;
                            entry.state.pacer.set_occluded(false);
                            entry.state.pacer.set_minimized(false);
                            entry.state.pacer.request_frame(Instant::now());
                        }
                    } else if sync.outer_rect.is_some()
                        || sync.request_redraw
                        || sync.visual_stealth == Some(false)
                        || sync.visual_alpha.is_some()
                    {
                        entry.state.pacer.request_frame(Instant::now());
                    }
                }
            }
            for (sync_id, sync) in app.take_pending_shield_syncs() {
                if let Some(entry) = windows
                    .iter_mut()
                    .find(|e| crate::windows::WindowId(e.window.raw_win32_hwnd() as u64) == sync_id)
                {
                    apply_content_shield_live_sync(&entry.window, &mut entry.state, &sync);
                }
            }
            for activate_id in app.take_pending_window_activations() {
                if let Some(entry) = windows.iter_mut().find(|e| {
                    crate::windows::WindowId(e.window.raw_win32_hwnd() as u64) == activate_id
                }) {
                    entry.window.activate_foreground();
                    entry.state.visible = true;
                    entry.state.occluded = false;
                    entry.state.minimized = false;
                    entry.state.pacer.set_visible(true);
                    entry.state.pacer.set_occluded(false);
                    entry.state.pacer.set_minimized(false);
                    entry.state.pacer.request_frame(Instant::now());
                }
            }
            if !windows.iter().any(|e| e.window.id() == primary_id) {
                if let Some(next_primary) = windows.first() {
                    primary_id = next_primary.window.id();
                    primary_hwnd_atomic
                        .store(next_primary.window.raw_win32_hwnd(), Ordering::Release);
                }
            }

            let now = Instant::now();
            for entry in &mut windows {
                if entry
                    .user_data
                    .redraw_requested
                    .swap(false, Ordering::AcqRel)
                {
                    entry.state.pacer.request_frame(now);
                }
            }
            for (_, popup_entry) in &mut popup_windows {
                if popup_entry
                    .user_data
                    .redraw_requested
                    .swap(false, Ordering::AcqRel)
                {
                    popup_entry.state.pacer.request_frame(now);
                }
            }

            let deadline = crate::pacing::compute_global_next_wake(
                windows
                    .iter()
                    .chain(popup_windows.iter().map(|(_, p)| p))
                    .map(|e| &e.state.pacer),
                app.next_wake(),
                now,
            );
            let wait = deadline.map(|t| t.saturating_duration_since(now));
            MainLoopHeartbeat::global().set_phase(MainLoopPhase::IdleSleep);
            wait_for_events_or_deadline(high_res_timer.as_ref(), wait);
            MainLoopHeartbeat::global().set_phase(MainLoopPhase::EventDispatch);
        }

        primary_hwnd_atomic.store(0, Ordering::Release);
        for (_, popup_entry) in popup_windows.drain(..) {
            app.window_closing(&popup_entry.window);
            if !popup_entry.window.is_destroyed() {
                let _ = unsafe { DestroyWindow(popup_entry.hwnd) };
            }
        }
        for entry in windows.drain(..) {
            app.window_closing(&entry.window);
            if !entry.window.is_destroyed() {
                let _ = unsafe { DestroyWindow(entry.hwnd) };
            }
        }

        Ok(())
    }

    #[cfg(test)]
    mod ime_preedit_tests {
        use super::preedit_is_new;

        #[test]
        fn repeated_reads_of_the_same_composition_are_not_republished() {
            let mut last = String::new();
            assert!(preedit_is_new(&mut last, "ni"));
            assert!(!preedit_is_new(&mut last, "ni"));
            assert!(preedit_is_new(&mut last, "nih"));
            assert!(
                preedit_is_new(&mut last, ""),
                "a commit must clear the preedit held by the host"
            );
        }

        #[test]
        fn high_res_waitable_timer_arms_or_falls_back_cleanly() {
            use super::{HighResWaitableTimer, wait_for_events_or_deadline};
            use std::time::Duration;

            if let Some(timer) = HighResWaitableTimer::try_create() {
                assert!(!timer.arm(Duration::ZERO));
                assert!(timer.arm(Duration::from_millis(1)));
                wait_for_events_or_deadline(Some(&timer), Some(Duration::from_micros(100)));
            } else {
                wait_for_events_or_deadline(None, Some(Duration::from_micros(100)));
            }
        }
    }
}

#[cfg(windows)]
pub(crate) use win32::{enable_per_monitor_v2_dpi, run_event_loop};

#[cfg(test)]
mod style_tests {
    use crate::backend::{
        enter_outbound_drag_capture_isolation, is_outbound_drag_capture_isolated,
        push_coalesced_event, should_emit_capture_lost, should_emit_capture_lost_with_drag,
        should_emit_nc_mouse_leave_sentinel, should_suppress_mouse_leave,
        sync_modifiers_if_changed,
    };
    use crate::window::{PlatformEvent, WindowConfig};

    use super::style_bits::{
        CS_CLASSDC, CS_HREDRAW, CS_OWNDC, CS_VREDRAW, WS_CAPTION, WS_CLIPCHILDREN, WS_CLIPSIBLINGS,
        WS_EX_NOREDIRECTIONBITMAP, WS_MAXIMIZEBOX, WS_MINIMIZEBOX, WS_OVERLAPPED,
        WS_OVERLAPPEDWINDOW, WS_POPUP, WS_SYSMENU, WS_THICKFRAME, compute_window_ex_style,
        should_use_layered_ghost_class, should_use_no_redirection_bitmap, window_class_style_bits,
    };
    #[cfg(windows)]
    use super::win32;
    use super::{
        BorderlessNcAction, BorderlessNcCalcSizeAction, CancelModePlan, MK_LBUTTON_MASK,
        MK_RBUTTON_MASK, WIN32_PBT_APMRESUMEAUTOMATIC, WIN32_PBT_APMRESUMECRITICAL,
        WIN32_PBT_APMRESUMESUSPEND, WIN32_PBT_APMSUSPEND, WIN32_SIZE_MINIMIZED,
        WIN32_SIZE_RESTORED, WIN32_WTS_CONSOLE_DISCONNECT, WIN32_WTS_REMOTE_DISCONNECT,
        WIN32_WTS_SESSION_LOCK, WIN32_WTS_SESSION_LOGOFF, WIN32_WTS_SESSION_UNLOCK,
        Win32NcMinButtonAction, Win32SizeTransition, classify_power_broadcast,
        classify_wts_session_change, compute_window_style, duration_to_win32_relative_due_time,
        enqueue_win32_size_event, is_alt_space_sys_command, resolve_borderless_nc_action,
        resolve_borderless_nccalcsize_action, resolve_cancel_mode_action,
        resolve_deferred_maximized_bounds, resolve_mouse_move_heal,
        resolve_win32_nc_min_button_action, should_accept_file_drops,
        should_check_locale_format_for_message, should_emit_wallpaper_changed_for_message,
        should_post_wake_on_size_change, should_show_no_activate, should_suppress_mouse_activate,
        should_swallow_sys_command, should_swallow_sys_key_up, update_cached_date_time_format,
        win32_nchittest_passthrough,
    };

    fn config(decorations: bool, resizable: bool) -> WindowConfig {
        WindowConfig {
            decorations,
            resizable,
            ..Default::default()
        }
    }

    #[test]
    fn decorated_windows_keep_the_system_caption() {
        let resizable_style = compute_window_style(&config(true, true));
        assert_eq!(resizable_style, WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN);
        assert_ne!(resizable_style & WS_CAPTION, 0);
        assert_ne!(resizable_style & WS_THICKFRAME, 0);
        assert_ne!(resizable_style & WS_CLIPCHILDREN, 0);

        let fixed_style = compute_window_style(&config(true, false));
        assert_eq!(
            fixed_style,
            WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX | WS_CLIPCHILDREN
        );
        assert_ne!(fixed_style & WS_CLIPCHILDREN, 0);
    }

    #[test]
    fn borderless_windows_keep_overlapped_caption_for_dwm_animations() {
        let resizable_style = compute_window_style(&config(false, true));
        assert_eq!(resizable_style, WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN);
        assert_ne!(resizable_style & WS_CAPTION, 0);
        assert_ne!(resizable_style & WS_THICKFRAME, 0);
        assert_eq!(resizable_style & WS_POPUP, 0);
        assert_ne!(resizable_style & WS_MINIMIZEBOX, 0);
        assert_ne!(resizable_style & WS_MAXIMIZEBOX, 0);
        assert_ne!(resizable_style & WS_CLIPCHILDREN, 0);
        assert_ne!(
            resizable_style & WS_SYSMENU,
            0,
            "borderless standard window must keep WS_SYSMENU for DWM frame, system menu, and Win11 rounded corners"
        );

        let fixed_style = compute_window_style(&config(false, false));
        assert_eq!(
            fixed_style,
            WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX | WS_CLIPCHILDREN
        );
        assert_ne!(fixed_style & WS_CAPTION, 0);
        assert_eq!(fixed_style & WS_THICKFRAME, 0);
        assert_eq!(fixed_style & WS_MAXIMIZEBOX, 0);
        assert_eq!(fixed_style & WS_POPUP, 0);
        assert_ne!(fixed_style & WS_SYSMENU, 0);
        assert_ne!(fixed_style & WS_CLIPCHILDREN, 0);
    }

    #[test]
    fn deferred_maximized_bounds_preserves_normal_rect_and_uses_work_area() {
        let current = crate::ScreenRect::new(120, 80, 1280, 800);
        let (normal, work) =
            resolve_deferred_maximized_bounds(None, Some(current), (0, 0, 2560, 1400));
        assert_eq!(normal, Some(current));
        assert_eq!(work, crate::ScreenRect::new(0, 0, 2560, 1400));

        let explicit = crate::ScreenRect::new(200, 100, 1000, 700);
        let (normal_explicit, work_secondary) =
            resolve_deferred_maximized_bounds(Some(explicit), Some(current), (2560, 0, 4480, 1040));
        assert_eq!(normal_explicit, Some(explicit));
        assert_eq!(work_secondary, crate::ScreenRect::new(2560, 0, 1920, 1040));
    }

    #[test]
    fn ghost_windows_use_pure_popup_without_caption() {
        let mut cfg = config(false, false);
        cfg.role = crate::floating::WindowRole::Ghost;
        let style = compute_window_style(&cfg);
        assert_eq!(style, WS_POPUP | WS_CLIPSIBLINGS | WS_CLIPCHILDREN);
        assert_eq!(style & WS_CAPTION, 0);
    }

    #[test]
    fn ghost_and_click_through_windows_use_layered_class_without_cs_owndc() {
        let ghost_policy = crate::floating::FloatingWindowPolicy::drag_proxy_default();
        assert!(should_use_layered_ghost_class(
            crate::floating::WindowRole::Ghost,
            ghost_policy,
        ));
        let ghost_bits = window_class_style_bits(true);
        assert_eq!(ghost_bits & (CS_OWNDC | CS_CLASSDC), 0);
        assert_ne!(ghost_bits & (CS_HREDRAW | CS_VREDRAW), 0);

        let std_policy = crate::floating::FloatingWindowPolicy::default();
        assert!(!should_use_layered_ghost_class(
            crate::floating::WindowRole::Standard,
            std_policy,
        ));
        let std_bits = window_class_style_bits(false);
        assert_eq!(std_bits & (CS_OWNDC | CS_CLASSDC), 0);
        assert_eq!(std_bits & (CS_HREDRAW | CS_VREDRAW), 0);

        let mut click_through_policy =
            crate::floating::FloatingWindowPolicy::floating_island_default();
        click_through_policy.click_through = true;
        assert!(should_use_layered_ghost_class(
            crate::floating::WindowRole::FloatingIsland,
            click_through_policy,
        ));
    }

    #[test]
    fn no_redirection_bitmap_only_applies_to_standard_non_click_through_windows() {
        use crate::floating::{
            FloatingWindowPolicy, WIN32_WS_EX_LAYERED, WIN32_WS_EX_TRANSPARENT, WindowRole,
        };

        let default_cfg = config(false, true);
        assert!(!default_cfg.win32_no_redirection_bitmap);
        assert!(!should_use_no_redirection_bitmap(&default_cfg));
        assert_eq!(
            compute_window_ex_style(&default_cfg) & WS_EX_NOREDIRECTIONBITMAP,
            0
        );

        let dcomp_cfg = config(false, true).with_win32_no_redirection_bitmap(true);
        assert!(should_use_no_redirection_bitmap(&dcomp_cfg));
        let dcomp_ex = compute_window_ex_style(&dcomp_cfg);
        assert_ne!(dcomp_ex & WS_EX_NOREDIRECTIONBITMAP, 0);
        assert_eq!(dcomp_ex & WIN32_WS_EX_LAYERED, 0);

        let mut ct_cfg = dcomp_cfg.clone();
        ct_cfg.floating_policy.click_through = true;
        assert!(!should_use_no_redirection_bitmap(&ct_cfg));
        let ct_ex = compute_window_ex_style(&ct_cfg);
        assert_eq!(ct_ex & WS_EX_NOREDIRECTIONBITMAP, 0);
        assert_ne!(ct_ex & (WIN32_WS_EX_LAYERED | WIN32_WS_EX_TRANSPARENT), 0);

        let mut ghost_cfg = dcomp_cfg.clone();
        ghost_cfg.role = WindowRole::Ghost;
        ghost_cfg.floating_policy = FloatingWindowPolicy::drag_proxy_default();
        assert!(!should_use_no_redirection_bitmap(&ghost_cfg));
        assert_eq!(
            compute_window_ex_style(&ghost_cfg) & WS_EX_NOREDIRECTIONBITMAP,
            0
        );

        let mut island_cfg = dcomp_cfg;
        island_cfg.role = WindowRole::FloatingIsland;
        island_cfg.floating_policy = FloatingWindowPolicy::floating_island_default();
        assert!(!should_use_no_redirection_bitmap(&island_cfg));
        assert_eq!(
            compute_window_ex_style(&island_cfg) & WS_EX_NOREDIRECTIONBITMAP,
            0
        );
    }

    #[test]
    fn coalescing_move_events_retains_only_the_latest_position() {
        let mut queue = Vec::new();
        for x in 100..=150 {
            push_coalesced_event(&mut queue, PlatformEvent::Moved { x, y: x * 2 });
        }
        assert_eq!(
            queue,
            vec![PlatformEvent::Moved { x: 150, y: 300 }],
            "a burst of WM_MOVE messages must coalesce into a single final Moved event"
        );
    }

    #[test]
    fn coalescing_keeps_resize_and_move_events_independent() {
        use crate::resize::Extent;
        let mut queue = Vec::new();
        push_coalesced_event(&mut queue, PlatformEvent::Moved { x: 10, y: 20 });
        push_coalesced_event(&mut queue, PlatformEvent::Resized(Extent::new(800, 600)));
        push_coalesced_event(&mut queue, PlatformEvent::Moved { x: 30, y: 40 });
        push_coalesced_event(&mut queue, PlatformEvent::Resized(Extent::new(1024, 768)));
        assert_eq!(
            queue,
            vec![
                PlatformEvent::Moved { x: 30, y: 40 },
                PlatformEvent::Resized(Extent::new(1024, 768)),
            ],
            "move and resize events must each coalesce without swallowing the other"
        );
    }

    #[test]
    fn coalescing_resize_events_retains_only_the_latest_extent() {
        use crate::resize::Extent;
        let mut queue = Vec::new();
        for w in 1000..=1050 {
            push_coalesced_event(&mut queue, PlatformEvent::Resized(Extent::new(w, 700)));
        }
        assert_eq!(
            queue,
            vec![PlatformEvent::Resized(Extent::new(1050, 700))],
            "a burst of WM_SIZE messages must coalesce into a single final Resized event"
        );
    }

    #[test]
    fn wts_session_change_classifier_maps_lock_unlock_and_switch_events() {
        use crate::window::SystemSessionEvent;
        assert_eq!(
            classify_wts_session_change(WIN32_WTS_SESSION_LOCK),
            Some(SystemSessionEvent::SessionLocked)
        );
        assert_eq!(
            classify_wts_session_change(WIN32_WTS_SESSION_UNLOCK),
            Some(SystemSessionEvent::SessionUnlocked)
        );
        assert_eq!(
            classify_wts_session_change(WIN32_WTS_CONSOLE_DISCONNECT),
            Some(SystemSessionEvent::SessionSwitched)
        );
        assert_eq!(
            classify_wts_session_change(WIN32_WTS_REMOTE_DISCONNECT),
            Some(SystemSessionEvent::SessionSwitched)
        );
        assert_eq!(
            classify_wts_session_change(WIN32_WTS_SESSION_LOGOFF),
            Some(SystemSessionEvent::SessionSwitched)
        );
        assert_eq!(classify_wts_session_change(0x1), None);
        assert_eq!(classify_wts_session_change(0x3), None);
        assert_eq!(classify_wts_session_change(0x5), None);
        assert_eq!(classify_wts_session_change(0x9), None);
        assert_eq!(classify_wts_session_change(0xFF), None);
    }

    #[test]
    fn power_broadcast_classifier_maps_suspend_and_resume_events() {
        use crate::window::SystemSessionEvent;
        assert_eq!(
            classify_power_broadcast(WIN32_PBT_APMSUSPEND),
            Some(SystemSessionEvent::PowerSuspending)
        );
        assert_eq!(
            classify_power_broadcast(WIN32_PBT_APMRESUMESUSPEND),
            Some(SystemSessionEvent::PowerResumed)
        );
        assert_eq!(
            classify_power_broadcast(WIN32_PBT_APMRESUMEAUTOMATIC),
            Some(SystemSessionEvent::PowerResumed)
        );
        assert_eq!(
            classify_power_broadcast(WIN32_PBT_APMRESUMECRITICAL),
            Some(SystemSessionEvent::PowerResumed)
        );
        assert_eq!(classify_power_broadcast(0x000A), None);
        assert_eq!(classify_power_broadcast(0x8013), None);
        assert_eq!(classify_power_broadcast(0x0000), None);
    }

    #[test]
    fn coalescing_preserves_size_minimized_and_system_session_events_amid_resize_bursts() {
        use crate::resize::Extent;
        use crate::window::SystemSessionEvent;
        let mut queue = Vec::new();
        let mut minimized = false;

        for w in 900..=920 {
            let t = enqueue_win32_size_event(
                &mut queue,
                &mut minimized,
                WIN32_SIZE_RESTORED,
                w,
                600,
                false,
            );
            assert!(matches!(
                t,
                Win32SizeTransition::Updated { resized: true, .. }
            ));
        }
        assert_eq!(
            enqueue_win32_size_event(&mut queue, &mut minimized, WIN32_SIZE_MINIMIZED, 0, 0, true),
            Win32SizeTransition::EnteredMinimized
        );
        assert_eq!(
            enqueue_win32_size_event(&mut queue, &mut minimized, WIN32_SIZE_MINIMIZED, 0, 0, true),
            Win32SizeTransition::NoOp
        );
        push_coalesced_event(
            &mut queue,
            PlatformEvent::SystemSession(SystemSessionEvent::SessionLocked),
        );
        push_coalesced_event(
            &mut queue,
            PlatformEvent::SystemSession(SystemSessionEvent::PowerSuspending),
        );
        assert_eq!(
            enqueue_win32_size_event(
                &mut queue,
                &mut minimized,
                WIN32_SIZE_RESTORED,
                1280,
                720,
                false
            ),
            Win32SizeTransition::Updated {
                was_minimized: true,
                exited_minimized: true,
                resized: true,
            }
        );

        assert_eq!(
            queue,
            vec![
                PlatformEvent::Resized(Extent::new(1280, 720)),
                PlatformEvent::Minimized(true),
                PlatformEvent::SystemSession(SystemSessionEvent::SessionLocked),
                PlatformEvent::SystemSession(SystemSessionEvent::PowerSuspending),
                PlatformEvent::Minimized(false),
            ]
        );
    }

    #[test]
    fn nc_min_button_routes_to_controlled_event_only_when_shield_policy_requests_it() {
        use crate::content_shield::WindowContentShieldPolicy;

        let disabled = WindowContentShieldPolicy::disabled();
        assert_eq!(
            resolve_win32_nc_min_button_action(true, disabled),
            Win32NcMinButtonAction::PassThrough
        );
        assert_eq!(
            resolve_win32_nc_min_button_action(false, disabled),
            Win32NcMinButtonAction::DirectMinimize
        );

        let intercept_only = WindowContentShieldPolicy {
            intercept_nc_minimize_button: true,
            ..WindowContentShieldPolicy::disabled()
        };
        assert_eq!(
            resolve_win32_nc_min_button_action(false, intercept_only),
            Win32NcMinButtonAction::EmitMinimizeRequested
        );

        let cloak_on_min = WindowContentShieldPolicy {
            cloak_on_minimize: true,
            ..WindowContentShieldPolicy::disabled()
        };
        assert_eq!(
            resolve_win32_nc_min_button_action(false, cloak_on_min),
            Win32NcMinButtonAction::EmitMinimizeRequested
        );
        assert_eq!(
            resolve_win32_nc_min_button_action(true, cloak_on_min),
            Win32NcMinButtonAction::PassThrough
        );
    }

    #[test]
    fn relative_due_time_converts_duration_to_negative_100ns_units() {
        use std::time::Duration;
        assert_eq!(duration_to_win32_relative_due_time(Duration::ZERO), 0);
        assert_eq!(
            duration_to_win32_relative_due_time(Duration::from_nanos(50)),
            -1
        );
        assert_eq!(
            duration_to_win32_relative_due_time(Duration::from_micros(500)),
            -5_000
        );
        assert_eq!(
            duration_to_win32_relative_due_time(Duration::from_millis(8)),
            -80_000
        );
        assert_eq!(
            duration_to_win32_relative_due_time(Duration::MAX),
            -i64::MAX
        );
    }

    #[test]
    fn mouse_leave_suppression_protects_active_capture_from_false_leave() {
        assert!(should_suppress_mouse_leave(true, false));
        assert!(should_suppress_mouse_leave(true, true));
        assert!(should_suppress_mouse_leave(false, true));
        assert!(!should_suppress_mouse_leave(false, false));
        assert!(!should_emit_nc_mouse_leave_sentinel(false, true));
        assert!(!should_emit_nc_mouse_leave_sentinel(true, false));
        assert!(should_emit_nc_mouse_leave_sentinel(false, false));
    }

    #[test]
    fn alt_menu_and_sc_keymenu_are_swallowed_while_sc_close_passes_through() {
        assert!(should_swallow_sys_key_up(0x12));
        assert!(should_swallow_sys_key_up(0xA4));
        assert!(should_swallow_sys_key_up(0xA5));
        assert!(!should_swallow_sys_key_up(0x73));

        assert!(should_swallow_sys_command(0xF100));
        assert!(should_swallow_sys_command(0xF104));
        assert!(!should_swallow_sys_command(0xF060));
        assert!(!should_swallow_sys_command(0xF020));

        assert!(is_alt_space_sys_command(0xF100, 0x20));
        assert!(!is_alt_space_sys_command(0xF100, 0));
        assert!(!is_alt_space_sys_command(0xF060, 0x20));
    }

    #[cfg(windows)]
    #[test]
    fn vk_processkey_recovers_physical_key_from_scan_code_when_allowed() {
        use ::windows::Win32::UI::Input::KeyboardAndMouse::VK_PROCESSKEY;

        let recovered = win32::translate_vk(VK_PROCESSKEY.0, 0x2C, true);
        match recovered {
            crate::PlatformKey::Character(ch) => {
                assert!(
                    ch.eq_ignore_ascii_case("z"),
                    "expected 'z' or 'Z', got {ch:?}"
                );
            }
            other => panic!("expected PlatformKey::Character for Z scan code, got {other:?}"),
        }

        let preserved = win32::translate_vk(VK_PROCESSKEY.0, 0x2C, false);
        assert_eq!(
            preserved,
            crate::PlatformKey::Other(u32::from(VK_PROCESSKEY.0))
        );

        let zero_scan = win32::translate_vk(VK_PROCESSKEY.0, 0, true);
        assert_eq!(
            zero_scan,
            crate::PlatformKey::Other(u32::from(VK_PROCESSKEY.0))
        );
    }

    #[test]
    fn ghost_windows_and_disabled_flag_skip_file_drops_and_passthrough_nchittest() {
        let standard = WindowConfig::default();
        let floating = WindowConfig::default().floating_island();
        let ghost = WindowConfig::default().ghost();
        let ghost_forced_true = WindowConfig {
            role: crate::floating::WindowRole::Ghost,
            enable_file_drop: true,
            ..WindowConfig::default()
        };
        let disabled_standard = WindowConfig::default().with_file_drop(false);
        let disabled_floating = WindowConfig::default()
            .floating_island()
            .with_file_drop(false);

        assert!(should_accept_file_drops(&standard));
        assert!(should_accept_file_drops(&floating));
        assert!(!should_accept_file_drops(&ghost));
        assert!(!should_accept_file_drops(&ghost_forced_true));
        assert!(!should_accept_file_drops(&disabled_standard));
        assert!(!should_accept_file_drops(&disabled_floating));

        assert_eq!(win32_nchittest_passthrough(true), Some(-1));
        assert_eq!(win32_nchittest_passthrough(false), None);
    }

    #[test]
    fn capture_lost_predicate_ignores_self_release_and_self_recapture() {
        assert!(should_emit_capture_lost(false, false));
        assert!(!should_emit_capture_lost(true, false));
        assert!(!should_emit_capture_lost(false, true));
        assert!(!should_emit_capture_lost(true, true));
    }

    #[test]
    fn detached_standard_window_shows_no_activate_without_blocking_later_mouse_activation() {
        let mut cfg = WindowConfig::default();
        assert!(!should_show_no_activate(&cfg));
        cfg.floating_policy.no_activate = true;
        assert!(should_show_no_activate(&cfg));
        assert!(!should_suppress_mouse_activate(
            crate::floating::WindowRole::Standard,
            true
        ));
        assert!(should_suppress_mouse_activate(
            crate::floating::WindowRole::Ghost,
            true
        ));
        assert!(should_suppress_mouse_activate(
            crate::floating::WindowRole::FloatingIsland,
            true
        ));
        assert!(!should_suppress_mouse_activate(
            crate::floating::WindowRole::FloatingIsland,
            false
        ));
    }

    #[test]
    fn borderless_nc_messages_suppress_gdi_frame_paint_while_decorated_passes_through() {
        const WM_SETTEXT_RAW: u32 = 0x000C;
        const WM_PAINT_RAW: u32 = 0x000F;
        const WM_ERASEBKGND_RAW: u32 = 0x0014;
        const WM_SETICON_RAW: u32 = 0x0080;
        const WM_NCPAINT_RAW: u32 = 0x0085;
        const WM_NCACTIVATE_RAW: u32 = 0x0086;
        const WM_NCUAHDRAWCAPTION_RAW: u32 = 0x00AE;
        const WM_NCUAHDRAWFRAME_RAW: u32 = 0x00AF;

        assert_eq!(
            resolve_borderless_nc_action(WM_NCPAINT_RAW, false),
            BorderlessNcAction::Return(0)
        );
        assert_eq!(
            resolve_borderless_nc_action(WM_NCUAHDRAWCAPTION_RAW, false),
            BorderlessNcAction::Return(0)
        );
        assert_eq!(
            resolve_borderless_nc_action(WM_NCUAHDRAWFRAME_RAW, false),
            BorderlessNcAction::Return(0)
        );
        assert_eq!(
            resolve_borderless_nc_action(WM_ERASEBKGND_RAW, false),
            BorderlessNcAction::Return(1)
        );

        assert_eq!(
            resolve_borderless_nc_action(WM_NCACTIVATE_RAW, false),
            BorderlessNcAction::PassThroughWithoutCaption
        );
        assert_eq!(
            resolve_borderless_nc_action(WM_SETTEXT_RAW, false),
            BorderlessNcAction::PassThroughWithoutCaption
        );
        assert_eq!(
            resolve_borderless_nc_action(WM_SETICON_RAW, false),
            BorderlessNcAction::PassThroughWithoutCaption
        );
        assert_eq!(
            resolve_borderless_nc_action(WM_PAINT_RAW, false),
            BorderlessNcAction::PassThrough
        );

        for msg in [
            WM_SETTEXT_RAW,
            WM_SETICON_RAW,
            WM_NCPAINT_RAW,
            WM_ERASEBKGND_RAW,
            WM_NCACTIVATE_RAW,
            WM_NCUAHDRAWCAPTION_RAW,
            WM_NCUAHDRAWFRAME_RAW,
            WM_PAINT_RAW,
        ] {
            assert_eq!(
                resolve_borderless_nc_action(msg, true),
                BorderlessNcAction::PassThrough,
                "decorated windows must pass through msg=0x{msg:04X}"
            );
        }

        let top_left = crate::resize::ResizeAnchor::new(true, true);
        let left = crate::resize::ResizeAnchor::new(true, false);
        let top = crate::resize::ResizeAnchor::new(false, true);
        assert_eq!(
            resolve_borderless_nccalcsize_action(false, true, false, false, false, top_left),
            BorderlessNcCalcSizeAction::PassThrough
        );
        assert_eq!(
            resolve_borderless_nccalcsize_action(false, true, true, true, true, top_left),
            BorderlessNcCalcSizeAction::PassThrough
        );
        assert_eq!(
            resolve_borderless_nccalcsize_action(false, false, true, false, true, top_left),
            BorderlessNcCalcSizeAction::ReturnZero
        );
        assert_eq!(
            resolve_borderless_nccalcsize_action(false, false, false, false, false, top_left),
            BorderlessNcCalcSizeAction::ReturnZero
        );
        assert_eq!(
            resolve_borderless_nccalcsize_action(false, false, false, true, true, top_left),
            BorderlessNcCalcSizeAction::AdjustAndReturn { wvr_flags: 0 }
        );
        assert_eq!(
            resolve_borderless_nccalcsize_action(false, false, false, false, true, left),
            BorderlessNcCalcSizeAction::AdjustAndReturn {
                wvr_flags: crate::resize::WIN32_WVR_ALIGNRIGHT,
            }
        );
        assert_eq!(
            resolve_borderless_nccalcsize_action(false, false, false, false, true, top),
            BorderlessNcCalcSizeAction::AdjustAndReturn {
                wvr_flags: crate::resize::WIN32_WVR_ALIGNBOTTOM,
            }
        );
        assert_eq!(
            resolve_borderless_nccalcsize_action(false, false, false, false, true, top_left),
            BorderlessNcCalcSizeAction::AdjustAndReturn {
                wvr_flags: crate::resize::WIN32_WVR_ALIGNRIGHT
                    | crate::resize::WIN32_WVR_ALIGNBOTTOM,
            }
        );
        assert_eq!(
            resolve_borderless_nccalcsize_action(true, false, false, false, false, top_left),
            BorderlessNcCalcSizeAction::PassThrough
        );
        assert_eq!(
            resolve_borderless_nccalcsize_action(true, false, false, false, true, top_left),
            BorderlessNcCalcSizeAction::PassThrough
        );
        for is_iconic in [false, true] {
            for is_zoomed in [false, true] {
                for wparam_non_zero in [false, true] {
                    for anchor in [crate::resize::ResizeAnchor::NONE, left, top, top_left] {
                        assert_eq!(
                            resolve_borderless_nccalcsize_action(
                                false,
                                is_iconic,
                                false,
                                is_zoomed,
                                wparam_non_zero,
                                anchor,
                            ),
                            crate::win32_frame::resolve_subclass_nccalcsize_action(
                                is_iconic,
                                is_zoomed,
                                wparam_non_zero,
                                anchor,
                            ),
                        );
                    }
                }
            }
        }
    }

    #[cfg(windows)]
    #[test]
    fn modal_frame_min_interval_is_zero() {
        assert_eq!(
            win32::MODAL_FRAME_MIN_INTERVAL,
            std::time::Duration::ZERO,
            "modal WM_SIZE immediate frame must not drop latest size frames via time throttling"
        );
    }

    #[test]
    fn modal_render_timer_interval_clamps_to_win32_timer_bounds() {
        use super::modal_render_timer_interval_ms;

        assert_eq!(modal_render_timer_interval_ms(None), 10);
        assert_eq!(modal_render_timer_interval_ms(Some(0.0)), 10);
        assert_eq!(modal_render_timer_interval_ms(Some(-60.0)), 10);
        assert_eq!(modal_render_timer_interval_ms(Some(f32::NAN)), 10);
        assert_eq!(modal_render_timer_interval_ms(Some(f32::INFINITY)), 10);
        assert_eq!(modal_render_timer_interval_ms(Some(30.0)), 16);
        assert_eq!(modal_render_timer_interval_ms(Some(60.0)), 16);
        assert_eq!(modal_render_timer_interval_ms(Some(120.0)), 10);
        assert_eq!(modal_render_timer_interval_ms(Some(240.0)), 10);
    }

    #[cfg(windows)]
    #[test]
    fn win32_nc_message_constants_match_borderless_nc_action_table() {
        use ::windows::Win32::UI::WindowsAndMessaging::{
            WM_ERASEBKGND, WM_NCACTIVATE, WM_NCPAINT, WM_SETICON, WM_SETTEXT,
        };

        assert_eq!(
            resolve_borderless_nc_action(WM_NCPAINT, false),
            BorderlessNcAction::Return(0)
        );
        assert_eq!(
            resolve_borderless_nc_action(WM_ERASEBKGND, false),
            BorderlessNcAction::Return(1)
        );
        assert_eq!(
            resolve_borderless_nc_action(WM_NCACTIVATE, false),
            BorderlessNcAction::PassThroughWithoutCaption
        );
        assert_eq!(
            resolve_borderless_nc_action(WM_SETTEXT, false),
            BorderlessNcAction::PassThroughWithoutCaption
        );
        assert_eq!(
            resolve_borderless_nc_action(WM_SETICON, false),
            BorderlessNcAction::PassThroughWithoutCaption
        );
        assert_eq!(
            resolve_borderless_nc_action(WM_NCPAINT, true),
            BorderlessNcAction::PassThrough
        );
        assert_eq!(
            resolve_borderless_nc_action(WM_ERASEBKGND, true),
            BorderlessNcAction::PassThrough
        );
        assert_eq!(
            resolve_borderless_nc_action(WM_NCACTIVATE, true),
            BorderlessNcAction::PassThrough
        );
        assert_eq!(
            resolve_borderless_nc_action(WM_SETTEXT, true),
            BorderlessNcAction::PassThrough
        );
        assert_eq!(
            resolve_borderless_nc_action(WM_SETICON, true),
            BorderlessNcAction::PassThrough
        );
    }

    #[test]
    fn sync_modifiers_emits_event_only_when_state_changes() {
        let mut cached = crate::window::Modifiers::default();

        assert_eq!(
            sync_modifiers_if_changed(&mut cached, crate::window::Modifiers::default()),
            None
        );

        let shift_down = crate::window::Modifiers {
            shift: true,
            ..crate::window::Modifiers::default()
        };
        assert_eq!(
            sync_modifiers_if_changed(&mut cached, shift_down),
            Some(PlatformEvent::ModifiersChanged(shift_down))
        );
        assert_eq!(cached, shift_down);

        assert_eq!(sync_modifiers_if_changed(&mut cached, shift_down), None);

        let cleared = crate::window::Modifiers::default();
        assert_eq!(
            sync_modifiers_if_changed(&mut cached, cleared),
            Some(PlatformEvent::ModifiersChanged(cleared))
        );
        assert_eq!(cached, cleared);
    }

    #[test]
    fn cancel_mode_action_releases_capture_and_emits_capture_lost_only_when_active() {
        assert_eq!(
            resolve_cancel_mode_action(false, false, 0),
            CancelModePlan {
                release_capture: false,
                emit_capture_lost: false,
            }
        );
        assert_eq!(
            resolve_cancel_mode_action(true, false, 0),
            CancelModePlan {
                release_capture: true,
                emit_capture_lost: true,
            }
        );
        assert_eq!(
            resolve_cancel_mode_action(false, true, 0),
            CancelModePlan {
                release_capture: false,
                emit_capture_lost: true,
            }
        );
        assert_eq!(
            resolve_cancel_mode_action(false, false, MK_RBUTTON_MASK),
            CancelModePlan {
                release_capture: false,
                emit_capture_lost: true,
            }
        );
    }

    #[test]
    fn mouse_move_heal_recovers_swallowed_button_up_and_releases_capture() {
        let active = resolve_mouse_move_heal(MK_LBUTTON_MASK, true, true, MK_LBUTTON_MASK);
        assert!(active.released_buttons.is_empty());
        assert!(!active.should_release_capture);
        assert!(!active.emit_capture_lost);
        assert_eq!(active.next_pressed_mask, MK_LBUTTON_MASK);
        assert!(active.next_mouse_down_inside);

        let healed = resolve_mouse_move_heal(0, true, true, MK_LBUTTON_MASK);
        assert_eq!(
            healed.released_buttons,
            vec![crate::window::MouseButton::Left]
        );
        assert!(healed.should_release_capture);
        assert!(healed.emit_capture_lost);
        assert_eq!(healed.next_pressed_mask, 0);
        assert!(!healed.next_mouse_down_inside);

        let partial = resolve_mouse_move_heal(
            MK_LBUTTON_MASK,
            true,
            true,
            MK_LBUTTON_MASK | MK_RBUTTON_MASK,
        );
        assert_eq!(
            partial.released_buttons,
            vec![crate::window::MouseButton::Right]
        );
        assert!(!partial.should_release_capture);
        assert!(partial.emit_capture_lost);
        assert_eq!(partial.next_pressed_mask, MK_LBUTTON_MASK);
        assert!(partial.next_mouse_down_inside);
    }

    #[test]
    fn non_modal_size_change_posts_wake_to_break_idle_sleep() {
        assert!(should_post_wake_on_size_change(1920, 1032, false));
        assert!(should_post_wake_on_size_change(960, 600, false));
        assert!(!should_post_wake_on_size_change(0, 600, false));
        assert!(!should_post_wake_on_size_change(960, 0, false));
        assert!(!should_post_wake_on_size_change(1920, 1032, true));
    }

    #[test]
    fn sys_color_change_and_wallpaper_setting_change_emit_wallpaper_refresh() {
        const WM_SYSCOLORCHANGE_ID: u32 = 0x0015;
        const WM_SETTINGCHANGE_ID: u32 = 0x001A;
        const SPI_SETDESKWALLPAPER_ID: usize = 0x0014;

        assert!(should_emit_wallpaper_changed_for_message(
            WM_SYSCOLORCHANGE_ID,
            0,
            None,
        ));
        assert!(should_emit_wallpaper_changed_for_message(
            WM_SETTINGCHANGE_ID,
            SPI_SETDESKWALLPAPER_ID,
            None,
        ));
        assert!(should_emit_wallpaper_changed_for_message(
            WM_SETTINGCHANGE_ID,
            0,
            Some("Wallpaper"),
        ));
        assert!(should_emit_wallpaper_changed_for_message(
            WM_SETTINGCHANGE_ID,
            0,
            Some("colors"),
        ));
        assert!(!should_emit_wallpaper_changed_for_message(
            WM_SETTINGCHANGE_ID,
            0,
            Some("ImmersiveColorSet"),
        ));
        assert!(!should_emit_wallpaper_changed_for_message(0x000F, 0, None));
    }

    #[test]
    fn wm_settingchange_intl_matches_case_insensitively_and_deduplicates_snapshots() {
        const WM_SETTINGCHANGE_ID: u32 = 0x001A;

        assert!(should_check_locale_format_for_message(
            WM_SETTINGCHANGE_ID,
            Some("intl"),
        ));
        assert!(should_check_locale_format_for_message(
            WM_SETTINGCHANGE_ID,
            Some("INTL"),
        ));
        assert!(should_check_locale_format_for_message(
            WM_SETTINGCHANGE_ID,
            Some("Intl"),
        ));
        assert!(!should_check_locale_format_for_message(
            WM_SETTINGCHANGE_ID,
            Some("ImmersiveColorSet"),
        ));
        assert!(!should_check_locale_format_for_message(
            WM_SETTINGCHANGE_ID,
            None,
        ));
        assert!(!should_check_locale_format_for_message(
            0x0015,
            Some("intl"),
        ));

        let iso = crate::system_date_time::PlatformDateTimeFormat::default();
        let us =
            crate::system_date_time::PlatformDateTimeFormat::fallback_for_locale(Some("en-US"));
        let mut cache = None;
        assert!(update_cached_date_time_format(&mut cache, iso.clone()));
        assert!(!update_cached_date_time_format(&mut cache, iso));
        assert!(update_cached_date_time_format(&mut cache, us.clone()));
        assert!(!update_cached_date_time_format(&mut cache, us));
    }

    #[test]
    fn outbound_drag_capture_isolation_suppresses_capture_lost_and_restores_on_drop() {
        assert!(!is_outbound_drag_capture_isolated());
        assert!(should_emit_capture_lost_with_drag(false, false, false));
        assert!(!should_emit_capture_lost_with_drag(false, false, true));

        {
            let _outer = enter_outbound_drag_capture_isolation();
            assert!(is_outbound_drag_capture_isolated());
            assert!(!should_emit_capture_lost_with_drag(
                false,
                false,
                is_outbound_drag_capture_isolated(),
            ));
            {
                let _inner = enter_outbound_drag_capture_isolation();
                assert!(is_outbound_drag_capture_isolated());
            }
            assert!(is_outbound_drag_capture_isolated());
        }
        assert!(!is_outbound_drag_capture_isolated());
        assert!(should_emit_capture_lost_with_drag(
            false,
            false,
            is_outbound_drag_capture_isolated(),
        ));
    }
}

#[cfg(test)]
mod deferred_integration_tests {
    use crate::backend::should_defer_post_present_integrations;
    use crate::window::WindowConfig;

    use super::{
        DeferredWindowIntegrations, Win32PaintAction, resolve_win32_paint_action,
        should_attach_win32_a11y_before_show,
    };

    #[test]
    fn hidden_window_defers_post_present_integrations_until_reveal() {
        let hidden_cfg = WindowConfig {
            visible: false,
            ..WindowConfig::default()
        };
        assert!(should_defer_post_present_integrations(&hidden_cfg));

        let mut state = DeferredWindowIntegrations::new(true, true);
        assert!(!state.is_attached());
        assert_eq!(state.poll_attach_after_reveal(false), None);
        assert!(!state.is_attached());
        assert_eq!(state.poll_attach_after_reveal(true), Some(true));
        assert!(state.is_attached());
        assert_eq!(state.poll_attach_after_reveal(true), None);
    }

    #[test]
    fn explicit_defer_flag_defers_even_when_visible_and_respects_ghost_drop_policy() {
        let cfg = WindowConfig::default().with_defer_post_present_integrations(true);
        assert!(should_defer_post_present_integrations(&cfg));

        let mut ghost_state = DeferredWindowIntegrations::new(false, true);
        assert_eq!(ghost_state.poll_attach_after_reveal(true), Some(false));
        assert_eq!(ghost_state.poll_attach_after_reveal(true), None);
    }

    #[test]
    fn resolve_win32_paint_action_never_passes_through_and_requests_redraw_when_active() {
        assert_eq!(
            resolve_win32_paint_action(false, false),
            Win32PaintAction::ValidateAndRequestRedraw
        );
        assert_eq!(
            resolve_win32_paint_action(true, false),
            Win32PaintAction::ValidateOnly
        );
        assert_eq!(
            resolve_win32_paint_action(false, true),
            Win32PaintAction::ValidateOnly
        );
        assert_eq!(
            resolve_win32_paint_action(true, true),
            Win32PaintAction::ValidateOnly
        );
    }

    #[test]
    fn win32_a11y_attaches_before_show_only_when_enabled() {
        let deferred_cfg = WindowConfig::default().with_defer_post_present_integrations(true);
        let hidden_cfg = WindowConfig {
            visible: false,
            ..WindowConfig::default()
        };
        let disabled_cfg = WindowConfig::default().with_a11y(false);
        let disabled_deferred_cfg = WindowConfig::default()
            .with_a11y(false)
            .with_defer_post_present_integrations(true);

        assert!(should_defer_post_present_integrations(&deferred_cfg));
        assert!(should_defer_post_present_integrations(&hidden_cfg));
        assert!(should_attach_win32_a11y_before_show(&deferred_cfg));
        assert!(should_attach_win32_a11y_before_show(&hidden_cfg));
        assert!(!should_attach_win32_a11y_before_show(&disabled_cfg));
        assert!(!should_attach_win32_a11y_before_show(
            &disabled_deferred_cfg
        ));
    }

    #[test]
    fn disabled_file_drop_skips_deferred_drop_registration_after_reveal() {
        let cfg = WindowConfig {
            visible: false,
            enable_file_drop: false,
            ..WindowConfig::default()
        };
        let accept_file_drops = super::should_accept_file_drops(&cfg);
        assert!(!accept_file_drops);
        assert!(should_defer_post_present_integrations(&cfg));

        let mut state = DeferredWindowIntegrations::new(accept_file_drops, true);
        assert_eq!(state.poll_attach_after_reveal(false), None);
        assert_eq!(state.poll_attach_after_reveal(true), Some(false));
        assert_eq!(state.poll_attach_after_reveal(true), None);
    }

    #[test]
    fn owned_toplevel_resolves_live_parent_and_preserves_activatable_styles() {
        const WS_EX_NOACTIVATE: u32 = 0x0800_0000;
        let owner_id = crate::windows::WindowId(101);
        let destroyed_id = crate::windows::WindowId(202);
        let missing_id = crate::windows::WindowId(303);
        let candidates = [(owner_id, false), (destroyed_id, true)];

        assert_eq!(
            super::resolve_owned_window_parent_index(None, &candidates),
            None
        );
        assert_eq!(
            super::resolve_owned_window_parent_index(Some(owner_id), &candidates),
            Some(0)
        );
        assert_eq!(
            super::resolve_owned_window_parent_index(Some(destroyed_id), &candidates),
            None
        );
        assert_eq!(
            super::resolve_owned_window_parent_index(Some(missing_id), &candidates),
            None
        );

        let owned_cfg = WindowConfig::default().with_owner(Some(owner_id));
        let ex_style = super::style_bits::compute_window_ex_style(&owned_cfg);
        assert_eq!(ex_style & WS_EX_NOACTIVATE, 0);
        assert!(!super::should_suppress_mouse_activate(
            owned_cfg.role,
            owned_cfg.floating_policy.no_activate,
        ));
    }
}
