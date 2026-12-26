use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU8, AtomicU32, Ordering};

pub use unbound_math::Rect;

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum WindowBackdropMaterial {
    #[default]
    System,
    Mica,
    Tabbed,
    Acrylic,
    None,
    Transparent,
}

impl WindowBackdropMaterial {
    #[must_use]
    pub const fn dwm_backdrop_type_raw(self) -> i32 {
        match self {
            Self::System => 0,
            Self::None => 1,
            Self::Transparent => 1,
            Self::Mica => 2,
            Self::Acrylic => 3,
            Self::Tabbed => 4,
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct BorderlessDwmConfig {
    pub corner_preference: crate::window::WindowCornerPreference,
    pub borderless_shadow: bool,
}

impl Default for BorderlessDwmConfig {
    fn default() -> Self {
        Self {
            corner_preference: crate::window::WindowCornerPreference::Default,
            borderless_shadow: true,
        }
    }
}

#[derive(Default)]
pub struct FrameHitMetrics {
    pub title_bar_height: AtomicI32,
    pub max_btn_left: AtomicI32,
    pub max_btn_top: AtomicI32,
    pub max_btn_right: AtomicI32,
    pub max_btn_bottom: AtomicI32,
    pub min_btn_left: AtomicI32,
    pub min_btn_top: AtomicI32,
    pub min_btn_right: AtomicI32,
    pub min_btn_bottom: AtomicI32,
    pub close_btn_left: AtomicI32,
    pub close_btn_top: AtomicI32,
    pub close_btn_right: AtomicI32,
    pub close_btn_bottom: AtomicI32,
    pub scale_permille: AtomicU32,
    pub active: AtomicBool,
    pub backdrop_extended: AtomicBool,
    pub backdrop_material_raw: AtomicI32,
    pub first_show_refreshed: AtomicBool,
    pub resize_anchor: AtomicU8,
    pub pass_through_policy:
        std::sync::RwLock<Option<crate::overlay_host::HitTestPassThroughPolicy>>,
    pub composition_hook: crate::resize::SharedWin32CompositionHook,
}

impl core::fmt::Debug for FrameHitMetrics {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        let has_hook = crate::resize::load_composition_hook(&self.composition_hook).is_some();
        f.debug_struct("FrameHitMetrics")
            .field("title_bar_height", &self.title_bar_height)
            .field("scale_permille", &self.scale_permille)
            .field("active", &self.active)
            .field("backdrop_extended", &self.backdrop_extended)
            .field("backdrop_material_raw", &self.backdrop_material_raw)
            .field("first_show_refreshed", &self.first_show_refreshed)
            .field("resize_anchor", &self.resize_anchor)
            .field("has_composition_hook", &has_hook)
            .finish_non_exhaustive()
    }
}

impl FrameHitMetrics {
    #[must_use]
    pub fn new() -> Self {
        Self {
            scale_permille: AtomicU32::new(1000),
            active: AtomicBool::new(true),
            backdrop_extended: AtomicBool::new(false),
            backdrop_material_raw: AtomicI32::new(
                WindowBackdropMaterial::None.dwm_backdrop_type_raw(),
            ),
            first_show_refreshed: AtomicBool::new(false),
            resize_anchor: AtomicU8::new(crate::resize::ResizeAnchor::NONE.to_bits()),
            pass_through_policy: std::sync::RwLock::new(None),
            composition_hook: crate::resize::new_shared_composition_hook(),
            ..Default::default()
        }
    }

    #[must_use]
    pub fn with_composition_hook(
        mut self,
        composition_hook: crate::resize::SharedWin32CompositionHook,
    ) -> Self {
        self.composition_hook = composition_hook;
        self
    }

    pub fn set_composition_hook(
        &self,
        hook: Option<std::sync::Arc<dyn crate::resize::Win32CompositionHook>>,
    ) {
        crate::resize::store_composition_hook(&self.composition_hook, hook);
    }

    pub fn set_pass_through_policy(
        &self,
        policy: Option<crate::overlay_host::HitTestPassThroughPolicy>,
    ) {
        if let Ok(mut guard) = self.pass_through_policy.write() {
            *guard = policy;
        }
    }

    pub fn set_scale_factor(&self, factor: f32) {
        let safe = if factor.is_finite() && factor > 0.0 {
            factor.clamp(0.25, 5.0)
        } else {
            1.0
        };
        let permille = (safe * 1000.0).round() as u32;
        self.scale_permille
            .store(permille.max(250), Ordering::Release);
    }

    #[must_use]
    pub fn scale_factor(&self) -> f32 {
        let permille = self.scale_permille.load(Ordering::Acquire);
        if permille == 0 {
            1.0
        } else {
            permille as f32 / 1000.0
        }
    }

    pub fn set_title_bar_height(&self, height: f32) {
        self.title_bar_height
            .store(finite_round_i32(height), Ordering::Release);
    }

    pub fn set_maximize_button_rect(&self, rect: Rect) {
        self.max_btn_left
            .store(finite_round_i32(rect.origin.x), Ordering::Release);
        self.max_btn_top
            .store(finite_round_i32(rect.origin.y), Ordering::Release);
        self.max_btn_right.store(
            finite_round_i32(rect.origin.x + rect.width()),
            Ordering::Release,
        );
        self.max_btn_bottom.store(
            finite_round_i32(rect.origin.y + rect.height()),
            Ordering::Release,
        );
    }

    pub fn set_minimize_button_rect(&self, rect: Rect) {
        self.min_btn_left
            .store(finite_round_i32(rect.origin.x), Ordering::Release);
        self.min_btn_top
            .store(finite_round_i32(rect.origin.y), Ordering::Release);
        self.min_btn_right.store(
            finite_round_i32(rect.origin.x + rect.width()),
            Ordering::Release,
        );
        self.min_btn_bottom.store(
            finite_round_i32(rect.origin.y + rect.height()),
            Ordering::Release,
        );
    }

    pub fn set_close_button_rect(&self, rect: Rect) {
        self.close_btn_left
            .store(finite_round_i32(rect.origin.x), Ordering::Release);
        self.close_btn_top
            .store(finite_round_i32(rect.origin.y), Ordering::Release);
        self.close_btn_right.store(
            finite_round_i32(rect.origin.x + rect.width()),
            Ordering::Release,
        );
        self.close_btn_bottom.store(
            finite_round_i32(rect.origin.y + rect.height()),
            Ordering::Release,
        );
    }

    pub fn apply_caption_hit_contract(
        &self,
        maximize_rect_ui: Option<Rect>,
        effective_scale: f32,
        os_scale: f32,
    ) {
        self.set_scale_factor(os_scale);
        self.set_title_bar_height(0.0);
        let max_rect = maximize_rect_ui
            .map(|rect| Self::ui_rect_to_frame_logical(rect, effective_scale, os_scale))
            .unwrap_or(Rect::ZERO);
        self.set_maximize_button_rect(max_rect);
        self.set_minimize_button_rect(Rect::ZERO);
        self.set_close_button_rect(Rect::ZERO);
    }

    #[cfg_attr(not(windows), allow(dead_code))]
    fn contains_logical(
        &self,
        x: i32,
        y: i32,
        left: &AtomicI32,
        top: &AtomicI32,
        right: &AtomicI32,
        bottom: &AtomicI32,
    ) -> bool {
        let l = left.load(Ordering::Acquire);
        let t = top.load(Ordering::Acquire);
        let r = right.load(Ordering::Acquire);
        let b = bottom.load(Ordering::Acquire);
        x >= l && x < r && y >= t && y < b
    }

    #[must_use]
    pub fn ui_rect_to_frame_logical(rect: Rect, ui_scale: f32, scale_factor: f32) -> Rect {
        let ui_scale = if ui_scale.is_finite() && ui_scale > 0.0 {
            ui_scale.max(0.5)
        } else {
            1.0
        };
        let scale_factor = if scale_factor.is_finite() && scale_factor > 0.0 {
            scale_factor.max(0.5)
        } else {
            1.0
        };
        let factor = ui_scale / scale_factor;
        Rect::new(
            rect.origin.x * factor,
            rect.origin.y * factor,
            rect.size.x * factor,
            rect.size.y * factor,
        )
    }
}

#[inline]
fn finite_round_i32(value: f32) -> i32 {
    if value.is_finite() {
        value.round() as i32
    } else {
        0
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum FrameHitResult {
    Client,
    MaxButton,
    MinButton,
    CloseButton,
    Left,
    Right,
    Top,
    Bottom,
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
    Transparent,
}

#[must_use]
pub fn evaluate_frame_nchittest(
    metrics: &FrameHitMetrics,
    client_pt_x: i32,
    client_pt_y: i32,
    client_width: i32,
    client_height: i32,
    is_maximized: bool,
    resizable: bool,
) -> FrameHitResult {
    let raw_scale = metrics.scale_factor();
    let scale = if raw_scale.is_finite() && raw_scale > 0.0 {
        raw_scale.max(0.5)
    } else {
        1.0
    };
    let logical_x = (client_pt_x as f32 / scale).round() as i32;
    let logical_y = (client_pt_y as f32 / scale).round() as i32;

    if metrics.contains_logical(
        logical_x,
        logical_y,
        &metrics.max_btn_left,
        &metrics.max_btn_top,
        &metrics.max_btn_right,
        &metrics.max_btn_bottom,
    ) {
        return FrameHitResult::MaxButton;
    }
    if metrics.contains_logical(
        logical_x,
        logical_y,
        &metrics.min_btn_left,
        &metrics.min_btn_top,
        &metrics.min_btn_right,
        &metrics.min_btn_bottom,
    ) {
        return FrameHitResult::MinButton;
    }
    if metrics.contains_logical(
        logical_x,
        logical_y,
        &metrics.close_btn_left,
        &metrics.close_btn_top,
        &metrics.close_btn_right,
        &metrics.close_btn_bottom,
    ) {
        return FrameHitResult::CloseButton;
    }

    if !is_maximized && resizable && client_width > 0 && client_height > 0 {
        let border_thickness = (6.0 * scale).round().max(4.0) as i32;
        let corner_extent = (16.0 * scale).round().max(8.0) as i32;

        let on_left = client_pt_x < border_thickness;
        let on_right = client_pt_x >= client_width - border_thickness;
        let on_top = client_pt_y < border_thickness;
        let on_bottom = client_pt_y >= client_height - border_thickness;

        let in_left_corner = client_pt_x < corner_extent;
        let in_right_corner = client_pt_x >= client_width - corner_extent;
        let in_top_corner = client_pt_y < corner_extent;
        let in_bottom_corner = client_pt_y >= client_height - corner_extent;

        if (on_top && in_left_corner) || (on_left && in_top_corner) {
            return FrameHitResult::TopLeft;
        }
        if (on_top && in_right_corner) || (on_right && in_top_corner) {
            return FrameHitResult::TopRight;
        }
        if (on_bottom && in_left_corner) || (on_left && in_bottom_corner) {
            return FrameHitResult::BottomLeft;
        }
        if (on_bottom && in_right_corner) || (on_right && in_bottom_corner) {
            return FrameHitResult::BottomRight;
        }
        if on_top {
            return FrameHitResult::Top;
        }
        if on_bottom {
            return FrameHitResult::Bottom;
        }
        if on_left {
            return FrameHitResult::Left;
        }
        if on_right {
            return FrameHitResult::Right;
        }
    }

    if let Ok(guard) = metrics.pass_through_policy.read() {
        if let Some(policy) = guard.as_ref() {
            let pt_logical = unbound_math::Vec2::new(logical_x as f32, logical_y as f32);
            if policy.evaluate(pt_logical)
                == crate::overlay_host::OverlayHitDisposition::PassThrough
            {
                return FrameHitResult::Transparent;
            }
        }
    }

    FrameHitResult::Client
}

#[cfg(windows)]
pub(crate) mod win32 {
    use super::*;
    use core::ffi::c_void;
    use std::collections::{HashMap, HashSet};
    use std::sync::{Mutex, OnceLock};

    use ::windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
    use ::windows::Win32::Graphics::Dwm::{
        DWM_WINDOW_CORNER_PREFERENCE, DWMWA_USE_IMMERSIVE_DARK_MODE,
        DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_DEFAULT, DWMWCP_DONOTROUND, DWMWCP_ROUND,
        DWMWCP_ROUNDSMALL, DwmExtendFrameIntoClientArea, DwmFlush, DwmSetWindowAttribute,
    };
    use ::windows::Win32::Graphics::Gdi::{
        CreateCompatibleBitmap, CreateCompatibleDC, DeleteDC, DeleteObject, GetDC, GetMonitorInfoW,
        HDC, HGDIOBJ, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow, RDW_ALLCHILDREN,
        RDW_FRAME, RDW_INVALIDATE, RDW_UPDATENOW, RedrawWindow, ReleaseDC, ScreenToClient,
        SelectObject,
    };
    use ::windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
    use ::windows::Win32::UI::Controls::MARGINS;
    use ::windows::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
    use ::windows::Win32::UI::WindowsAndMessaging::{
        GWL_STYLE, GetClientRect, GetWindowLongPtrW, HTBOTTOM, HTBOTTOMLEFT, HTBOTTOMRIGHT,
        HTCLIENT, HTCLOSE, HTLEFT, HTMAXBUTTON, HTMINBUTTON, HTRIGHT, HTTOP, HTTOPLEFT, HTTOPRIGHT,
        IsIconic, IsWindowVisible, IsZoomed, NCCALCSIZE_PARAMS, SWP_FRAMECHANGED, SWP_NOACTIVATE,
        SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SetWindowLongPtrW, SetWindowPos, WM_ERASEBKGND,
        WM_NCACTIVATE, WM_NCCALCSIZE, WM_NCDESTROY, WM_NCHITTEST, WM_NCPAINT, WM_SETICON,
        WM_SETTEXT, WM_SHOWWINDOW, WS_CAPTION,
    };
    use ::windows::core::BOOL;

    const SUBCLASS_ID: usize = 0x554E42;
    const WM_NCUAHDRAWCAPTION: u32 = 0x00AE;
    const WM_NCUAHDRAWFRAME: u32 = 0x00AF;

    pub(crate) unsafe fn call_def_without_caption_style<F>(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
        def_proc: F,
    ) -> LRESULT
    where
        F: FnOnce(HWND, u32, WPARAM, LPARAM) -> LRESULT,
    {
        let old_style = unsafe { GetWindowLongPtrW(hwnd, GWL_STYLE) };
        let had_caption = (old_style as u32 & WS_CAPTION.0) != 0;
        if had_caption {
            let _ =
                unsafe { SetWindowLongPtrW(hwnd, GWL_STYLE, old_style & !(WS_CAPTION.0 as isize)) };
        }
        let result = def_proc(hwnd, msg, wparam, lparam);
        if had_caption {
            let _ = unsafe { SetWindowLongPtrW(hwnd, GWL_STYLE, old_style) };
        }
        result
    }

    const DWMWA_SYSTEMBACKDROP_TYPE_ID: i32 = 38;

    const IMMERSIVE_BACKDROP_CANDIDATES: [i32; 3] = [5, 6, 7];

    const BACKDROP_PROBE_SENTINELS: [i32; 2] = [999, 0x0001_0000];

    const WCA_ACCENT_POLICY: u32 = 19;

    const ACCENT_ENABLE_ACRYLICBLURBEHIND: u32 = 4;

    const ACCENT_ENABLE_NONE: u32 = 0;

    #[repr(C)]
    #[derive(Copy, Clone, Debug, Default)]
    struct AccentPolicy {
        accent_state: u32,
        accent_flags: u32,
        gradient_color: u32,
        animation_id: u32,
    }

    #[repr(C)]
    struct WindowCompositionAttributeData {
        attrib: u32,
        data: *mut c_void,
        size: usize,
    }

    type SetWindowCompositionAttributeFn =
        unsafe extern "system" fn(HWND, *mut WindowCompositionAttributeData) -> BOOL;

    fn resolve_set_window_composition_attribute() -> Option<SetWindowCompositionAttributeFn> {
        use ::windows::core::{s, w};

        unsafe {
            let module = GetModuleHandleW(w!("user32.dll")).ok()?;
            let proc = GetProcAddress(module, s!("SetWindowCompositionAttribute"))?;
            Some(core::mem::transmute::<
                unsafe extern "system" fn() -> isize,
                SetWindowCompositionAttributeFn,
            >(proc))
        }
    }

    fn set_accent_policy(hwnd: isize, state: u32, gradient_color: u32) -> bool {
        if hwnd == 0 {
            return false;
        }
        let Some(set_window_composition_attribute) = resolve_set_window_composition_attribute()
        else {
            return false;
        };
        let mut policy = AccentPolicy {
            accent_state: state,
            accent_flags: 0,
            gradient_color,
            animation_id: 0,
        };
        let mut data = WindowCompositionAttributeData {
            attrib: WCA_ACCENT_POLICY,
            data: (&raw mut policy).cast::<c_void>(),
            size: core::mem::size_of_val(&policy),
        };
        unsafe { set_window_composition_attribute(hwnd_from_isize(hwnd), &mut data).as_bool() }
    }

    pub fn set_accent_tint(hwnd: isize, argb: u32) -> bool {
        set_accent_policy(hwnd, ACCENT_ENABLE_ACRYLICBLURBEHIND, argb)
    }

    pub fn clear_accent_tint(hwnd: isize) -> bool {
        set_accent_policy(hwnd, ACCENT_ENABLE_NONE, 0)
    }

    pub fn accent_policy_export_available() -> bool {
        resolve_set_window_composition_attribute().is_some()
    }

    #[inline]
    fn hwnd_from_isize(raw: isize) -> HWND {
        HWND(raw as *mut c_void)
    }

    pub fn probe_immersive_backdrop(hwnd: isize) -> Option<i32> {
        use ::windows::Win32::Graphics::Dwm::{
            DWMWINDOWATTRIBUTE, DwmGetWindowAttribute, DwmSetWindowAttribute,
        };

        if hwnd == 0 {
            return None;
        }
        let hwnd_ptr = hwnd_from_isize(hwnd);

        let write = |value: i32| unsafe {
            DwmSetWindowAttribute(
                hwnd_ptr,
                DWMWINDOWATTRIBUTE(DWMWA_SYSTEMBACKDROP_TYPE_ID),
                (&raw const value).cast::<c_void>(),
                core::mem::size_of_val(&value) as u32,
            )
            .is_ok()
        };
        let read = || -> Option<i32> {
            let mut value: i32 = 0;
            let cb = core::mem::size_of_val(&value) as u32;
            unsafe {
                DwmGetWindowAttribute(
                    hwnd_ptr,
                    DWMWINDOWATTRIBUTE(DWMWA_SYSTEMBACKDROP_TYPE_ID),
                    (&raw mut value).cast::<c_void>(),
                    cb,
                )
            }
            .ok()?;
            Some(value)
        };

        let original = read();

        let sentinels_are_rejected = BACKDROP_PROBE_SENTINELS
            .iter()
            .all(|sentinel| write(*sentinel) && read().is_some_and(|value| value != *sentinel));

        let mut confirmed = None;
        if sentinels_are_rejected {
            for candidate in IMMERSIVE_BACKDROP_CANDIDATES {
                if write(candidate) && read() == Some(candidate) {
                    confirmed = Some(candidate);
                    break;
                }
            }
        }

        if let Some(original) = original {
            let _ = write(original);
        }
        confirmed
    }

    unsafe extern "system" fn custom_frame_subclass_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
        uid: usize,
        ref_data: usize,
    ) -> LRESULT {
        crate::crash_guard::guard_ffi_callback(
            "custom_frame_subclass_proc",
            || format!("hwnd=0x{:X} msg=0x{msg:04X}", hwnd.0 as usize),
            || {
                // SAFETY: 参数由 Win32 子类化链传入，转发至内部处理函数。
                unsafe {
                    custom_frame_subclass_proc_inner(hwnd, msg, wparam, lparam, uid, ref_data)
                }
            },
            || LRESULT(0),
        )
    }

    unsafe fn custom_frame_subclass_proc_inner(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
        _uid: usize,
        ref_data: usize,
    ) -> LRESULT {
        unsafe {
            let metrics_ptr = ref_data as *const FrameHitMetrics;
            if metrics_ptr.is_null() {
                return DefSubclassProc(hwnd, msg, wparam, lparam);
            }
            let metrics = &*metrics_ptr;

            if !metrics.active.load(Ordering::Acquire) {
                return DefSubclassProc(hwnd, msg, wparam, lparam);
            }

            match msg {
                WM_NCCALCSIZE => {
                    let is_iconic = IsIconic(hwnd).as_bool();
                    let is_zoomed = IsZoomed(hwnd).as_bool();
                    let anchor = crate::resize::ResizeAnchor::from_bits(
                        metrics.resize_anchor.load(Ordering::Acquire),
                    );
                    match super::resolve_subclass_nccalcsize_action(
                        is_iconic,
                        is_zoomed,
                        wparam.0 != 0,
                        anchor,
                    ) {
                        super::SubclassNcCalcSizeAction::PassThrough => {
                            DefSubclassProc(hwnd, msg, wparam, lparam)
                        }
                        super::SubclassNcCalcSizeAction::ReturnZero => LRESULT(0),
                        super::SubclassNcCalcSizeAction::AdjustAndReturn { wvr_flags } => {
                            let params = &mut *(lparam.0 as *mut NCCALCSIZE_PARAMS);
                            if is_zoomed {
                                let monitor = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
                                let mut mi = MONITORINFO {
                                    cbSize: core::mem::size_of::<MONITORINFO>() as u32,
                                    ..Default::default()
                                };
                                if GetMonitorInfoW(monitor, &mut mi).as_bool() {
                                    params.rgrc[0] = mi.rcWork;
                                }
                            } else if let Some((dx, dy)) =
                                crate::resize::compute_nccalcsize_anchor_offset(
                                    anchor,
                                    params.rgrc[1].left,
                                    params.rgrc[1].top,
                                    params.rgrc[0].left,
                                    params.rgrc[0].top,
                                )
                                && let Some(hook) =
                                    crate::resize::load_composition_hook(&metrics.composition_hook)
                            {
                                hook.set_visual_offset(dx, dy);
                            }
                            LRESULT(wvr_flags)
                        }
                    }
                }
                0x0214 => {
                    if let Some(anchor) = crate::resize::ResizeAnchor::from_wmsz(wparam.0) {
                        metrics
                            .resize_anchor
                            .store(anchor.to_bits(), Ordering::Release);
                    }
                    DefSubclassProc(hwnd, msg, wparam, lparam)
                }
                0x0232 | 0x001F | 0x0215 | 0x00A2 | 0x0008 => {
                    metrics.resize_anchor.store(
                        crate::resize::ResizeAnchor::NONE.to_bits(),
                        Ordering::Release,
                    );
                    DefSubclassProc(hwnd, msg, wparam, lparam)
                }
                WM_NCHITTEST => {
                    let screen_x = (lparam.0 & 0xFFFF) as i16 as i32;
                    let screen_y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
                    let mut pt = POINT {
                        x: screen_x,
                        y: screen_y,
                    };
                    if !ScreenToClient(hwnd, &mut pt).as_bool() {
                        return DefSubclassProc(hwnd, msg, wparam, lparam);
                    }

                    let mut client_rect = RECT::default();
                    let _ = GetClientRect(hwnd, &mut client_rect);

                    let is_max = IsZoomed(hwnd).as_bool();
                    let hit = evaluate_frame_nchittest(
                        metrics,
                        pt.x,
                        pt.y,
                        client_rect.right - client_rect.left,
                        client_rect.bottom - client_rect.top,
                        is_max,
                        true,
                    );
                    match hit {
                        FrameHitResult::MaxButton => LRESULT(HTMAXBUTTON as isize),
                        FrameHitResult::MinButton => LRESULT(HTMINBUTTON as isize),
                        FrameHitResult::CloseButton => LRESULT(HTCLOSE as isize),
                        FrameHitResult::TopLeft => LRESULT(HTTOPLEFT as isize),
                        FrameHitResult::TopRight => LRESULT(HTTOPRIGHT as isize),
                        FrameHitResult::BottomLeft => LRESULT(HTBOTTOMLEFT as isize),
                        FrameHitResult::BottomRight => LRESULT(HTBOTTOMRIGHT as isize),
                        FrameHitResult::Top => LRESULT(HTTOP as isize),
                        FrameHitResult::Bottom => LRESULT(HTBOTTOM as isize),
                        FrameHitResult::Left => LRESULT(HTLEFT as isize),
                        FrameHitResult::Right => LRESULT(HTRIGHT as isize),
                        FrameHitResult::Transparent => LRESULT(-1),
                        FrameHitResult::Client => LRESULT(HTCLIENT as isize),
                    }
                }
                WM_NCPAINT | WM_ERASEBKGND | WM_NCACTIVATE | WM_SETTEXT | WM_SETICON
                | WM_NCUAHDRAWCAPTION | WM_NCUAHDRAWFRAME => {
                    match super::resolve_subclass_nc_action(msg) {
                        super::SubclassNcAction::Return(code) => LRESULT(code),
                        super::SubclassNcAction::PassThroughWithoutCaption => {
                            if msg == WM_NCACTIVATE {
                                if IsIconic(hwnd).as_bool() {
                                    return DefSubclassProc(hwnd, msg, wparam, lparam);
                                }
                                call_def_without_caption_style(
                                    hwnd,
                                    msg,
                                    wparam,
                                    LPARAM(-1),
                                    |h, m, w, l| DefSubclassProc(h, m, w, l),
                                )
                            } else {
                                call_def_without_caption_style(
                                    hwnd,
                                    msg,
                                    wparam,
                                    lparam,
                                    |h, m, w, l| DefSubclassProc(h, m, w, l),
                                )
                            }
                        }
                        super::SubclassNcAction::Unhandled => {
                            DefSubclassProc(hwnd, msg, wparam, lparam)
                        }
                    }
                }
                WM_SHOWWINDOW => {
                    if wparam.0 == 0 {
                        metrics.first_show_refreshed.store(false, Ordering::Release);
                    } else if !metrics.first_show_refreshed.swap(true, Ordering::AcqRel) {
                        match super::resolve_first_show_dwm_action(
                            is_dwm_frame_extension_disabled(hwnd.0 as isize),
                            metrics.backdrop_extended.load(Ordering::Acquire),
                        ) {
                            super::FirstShowDwmAction::EnforceZeroMarginsAndCommit => {
                                let none_val = WindowBackdropMaterial::None.dwm_backdrop_type_raw();
                                let _ = refresh_dwm_backdrop(hwnd, none_val, false, false);
                                record_dwm_margins_state(hwnd.0 as isize, (0, 0, 0, 0));
                            }
                            super::FirstShowDwmAction::RestoreBackdrop => {
                                let cfg = borderless_dwm_config(hwnd.0 as isize);
                                refresh_dwm_backdrop(
                                    hwnd,
                                    metrics.backdrop_material_raw.load(Ordering::Acquire),
                                    true,
                                    cfg.borderless_shadow,
                                );
                            }
                            super::FirstShowDwmAction::None => {}
                        }
                    }
                    DefSubclassProc(hwnd, msg, wparam, lparam)
                }
                0x031E => {
                    refresh_borderless_dwm_frame(hwnd.0 as isize);
                    DefSubclassProc(hwnd, msg, wparam, lparam)
                }
                WM_NCDESTROY => {
                    metrics.resize_anchor.store(
                        crate::resize::ResizeAnchor::NONE.to_bits(),
                        Ordering::Release,
                    );
                    destroy_owned_window_icons(hwnd.0 as isize);
                    unregister_subclass_metrics(hwnd.0 as isize);
                    unregister_borderless_dwm_config(hwnd.0 as isize);
                    let _ =
                        RemoveWindowSubclass(hwnd, Some(custom_frame_subclass_proc), SUBCLASS_ID);
                    let _ = Arc::from_raw(metrics_ptr);
                    DefSubclassProc(hwnd, msg, wparam, lparam)
                }
                _ => DefSubclassProc(hwnd, msg, wparam, lparam),
            }
        }
    }

    fn subclass_metrics_registry() -> &'static Mutex<HashMap<isize, Arc<FrameHitMetrics>>> {
        static REGISTRY: OnceLock<Mutex<HashMap<isize, Arc<FrameHitMetrics>>>> = OnceLock::new();
        REGISTRY.get_or_init(|| Mutex::new(HashMap::new()))
    }

    fn register_subclass_metrics(hwnd: isize, metrics: Arc<FrameHitMetrics>) {
        let mut map = subclass_metrics_registry()
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        map.insert(hwnd, metrics);
    }

    fn unregister_subclass_metrics(hwnd: isize) {
        let mut map = subclass_metrics_registry()
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        map.remove(&hwnd);
    }

    fn subclass_metrics(hwnd: isize) -> Option<Arc<FrameHitMetrics>> {
        let map = subclass_metrics_registry()
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        map.get(&hwnd).cloned()
    }

    fn borderless_dwm_config_registry() -> &'static Mutex<HashMap<isize, BorderlessDwmConfig>> {
        static REGISTRY: OnceLock<Mutex<HashMap<isize, BorderlessDwmConfig>>> = OnceLock::new();
        REGISTRY.get_or_init(|| Mutex::new(HashMap::new()))
    }

    fn register_borderless_dwm_config(hwnd: isize, config: BorderlessDwmConfig) {
        let mut map = borderless_dwm_config_registry()
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        map.insert(hwnd, config);
    }

    fn dwm_frame_extension_disabled_registry() -> &'static Mutex<HashSet<isize>> {
        static REGISTRY: OnceLock<Mutex<HashSet<isize>>> = OnceLock::new();
        REGISTRY.get_or_init(|| Mutex::new(HashSet::new()))
    }

    fn dwm_margins_extended_registry() -> &'static Mutex<HashSet<isize>> {
        static REGISTRY: OnceLock<Mutex<HashSet<isize>>> = OnceLock::new();
        REGISTRY.get_or_init(|| Mutex::new(HashSet::new()))
    }

    fn is_dwm_frame_extension_disabled(hwnd: isize) -> bool {
        let set = dwm_frame_extension_disabled_registry()
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        set.contains(&hwnd)
    }

    fn is_dwm_margins_extended(hwnd: isize) -> bool {
        let set = dwm_margins_extended_registry()
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        set.contains(&hwnd)
    }

    fn record_dwm_margins_state(hwnd: isize, margins: (i32, i32, i32, i32)) {
        let mut set = dwm_margins_extended_registry()
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if margins == (0, 0, 0, 0) {
            set.remove(&hwnd);
        } else {
            set.insert(hwnd);
        }
    }

    pub fn set_window_dwm_frame_extension_disabled(hwnd: isize, disabled: bool) {
        if hwnd == 0 {
            return;
        }
        {
            let mut set = dwm_frame_extension_disabled_registry()
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if disabled {
                set.insert(hwnd);
            } else {
                set.remove(&hwnd);
            }
        }
        if disabled {
            if let Some(metrics) = subclass_metrics(hwnd) {
                metrics.backdrop_extended.store(false, Ordering::Release);
                metrics.backdrop_material_raw.store(
                    WindowBackdropMaterial::None.dwm_backdrop_type_raw(),
                    Ordering::Release,
                );
            }
            let hwnd_ptr = hwnd_from_isize(hwnd);
            let none_val = WindowBackdropMaterial::None.dwm_backdrop_type_raw();
            let _ = unsafe { refresh_dwm_backdrop(hwnd_ptr, none_val, false, false) };
            record_dwm_margins_state(hwnd, (0, 0, 0, 0));
            let visible = unsafe { IsWindowVisible(hwnd_ptr) }.as_bool();
            if visible {
                let _ = commit_software_present_surface(hwnd);
            } else if let Some(metrics) = subclass_metrics(hwnd) {
                metrics.first_show_refreshed.store(false, Ordering::Release);
            }
        }
    }

    type PrintWindowFn = unsafe extern "system" fn(HWND, HDC, u32) -> BOOL;

    const PW_RENDERFULLCONTENT: u32 = 0x0000_0002;

    fn resolve_print_window() -> Option<PrintWindowFn> {
        use ::windows::core::{s, w};

        unsafe {
            let module = GetModuleHandleW(w!("user32.dll")).ok()?;
            let proc = GetProcAddress(module, s!("PrintWindow"))?;
            Some(core::mem::transmute::<
                unsafe extern "system" fn() -> isize,
                PrintWindowFn,
            >(proc))
        }
    }

    pub fn commit_software_present_surface(hwnd: isize) -> bool {
        if hwnd == 0 || !is_dwm_frame_extension_disabled(hwnd) {
            return false;
        }
        let hwnd_ptr = hwnd_from_isize(hwnd);
        if !unsafe { IsWindowVisible(hwnd_ptr) }.as_bool() {
            return false;
        }
        let none_val = WindowBackdropMaterial::None.dwm_backdrop_type_raw();
        let _ = unsafe { refresh_dwm_backdrop(hwnd_ptr, none_val, false, false) };
        record_dwm_margins_state(hwnd, (0, 0, 0, 0));
        unsafe {
            let _ = RedrawWindow(
                Some(hwnd_ptr),
                None,
                None,
                RDW_INVALIDATE | RDW_UPDATENOW | RDW_FRAME | RDW_ALLCHILDREN,
            );
            if let Some(print_window) = resolve_print_window() {
                let screen_dc = GetDC(None);
                if !screen_dc.0.is_null() {
                    let mem_dc = CreateCompatibleDC(Some(screen_dc));
                    if !mem_dc.0.is_null() {
                        let bmp = CreateCompatibleBitmap(screen_dc, 1, 1);
                        if !bmp.0.is_null() {
                            let prev = SelectObject(mem_dc, HGDIOBJ(bmp.0));
                            let _ = print_window(hwnd_ptr, mem_dc, PW_RENDERFULLCONTENT);
                            let _ = SelectObject(mem_dc, prev);
                            let _ = DeleteObject(HGDIOBJ(bmp.0));
                        }
                        let _ = DeleteDC(mem_dc);
                    }
                    let _ = ReleaseDC(None, screen_dc);
                }
            }
            let _ = DwmFlush();
        }
        true
    }

    pub fn unregister_borderless_dwm_config(hwnd: isize) {
        let mut map = borderless_dwm_config_registry()
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        map.remove(&hwnd);
        drop(map);
        let mut disabled = dwm_frame_extension_disabled_registry()
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        disabled.remove(&hwnd);
        drop(disabled);
        let mut extended = dwm_margins_extended_registry()
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        extended.remove(&hwnd);
    }

    fn borderless_dwm_config(hwnd: isize) -> BorderlessDwmConfig {
        let map = borderless_dwm_config_registry()
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        map.get(&hwnd).copied().unwrap_or_default()
    }

    fn to_dwm_corner_preference(
        pref: crate::window::WindowCornerPreference,
    ) -> DWM_WINDOW_CORNER_PREFERENCE {
        match pref {
            crate::window::WindowCornerPreference::Default => DWMWCP_DEFAULT,
            crate::window::WindowCornerPreference::DoNotRound => DWMWCP_DONOTROUND,
            crate::window::WindowCornerPreference::Round => DWMWCP_ROUND,
            crate::window::WindowCornerPreference::RoundSmall => DWMWCP_ROUNDSMALL,
        }
    }

    pub fn set_window_corner_preference(
        hwnd: isize,
        preference: crate::window::WindowCornerPreference,
    ) -> bool {
        if hwnd == 0 {
            return false;
        }
        {
            let mut map = borderless_dwm_config_registry()
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let entry = map.entry(hwnd).or_default();
            entry.corner_preference = preference;
        }
        let is_transparent_backdrop = subclass_metrics(hwnd).is_some_and(|metrics| {
            metrics.backdrop_extended.load(Ordering::Acquire)
                && metrics.backdrop_material_raw.load(Ordering::Acquire)
                    == WindowBackdropMaterial::Transparent.dwm_backdrop_type_raw()
        });
        let effective_corner =
            super::resolve_runtime_corner_preference(preference, is_transparent_backdrop);
        let hwnd_ptr = hwnd_from_isize(hwnd);
        let corner_pref = to_dwm_corner_preference(effective_corner);
        unsafe {
            DwmSetWindowAttribute(
                hwnd_ptr,
                DWMWA_WINDOW_CORNER_PREFERENCE,
                (&raw const corner_pref).cast::<c_void>(),
                core::mem::size_of_val(&corner_pref) as u32,
            )
            .is_ok()
        }
    }

    unsafe fn refresh_dwm_backdrop(
        hwnd_ptr: HWND,
        backdrop_raw: i32,
        extended: bool,
        borderless_shadow: bool,
    ) -> bool {
        use ::windows::Win32::Graphics::Dwm::DWMWINDOWATTRIBUTE;

        let ok = unsafe {
            DwmSetWindowAttribute(
                hwnd_ptr,
                DWMWINDOWATTRIBUTE(DWMWA_SYSTEMBACKDROP_TYPE_ID),
                (&raw const backdrop_raw).cast::<c_void>(),
                core::mem::size_of_val(&backdrop_raw) as u32,
            )
            .is_ok()
        };
        let (left, right, top, bottom) = if extended {
            (-1, -1, -1, -1)
        } else if borderless_shadow {
            (0, 0, 1, 0)
        } else {
            (0, 0, 0, 0)
        };
        let margins = MARGINS {
            cxLeftWidth: left,
            cxRightWidth: right,
            cyTopHeight: top,
            cyBottomHeight: bottom,
        };
        unsafe {
            let _ = DwmExtendFrameIntoClientArea(hwnd_ptr, &margins);
            let _ = SetWindowPos(
                hwnd_ptr,
                None,
                0,
                0,
                0,
                0,
                SWP_NOSIZE | SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
            );
        }
        ok
    }

    pub fn set_window_backdrop(hwnd: isize, material: WindowBackdropMaterial) -> bool {
        if hwnd == 0 {
            return false;
        }
        let hwnd_ptr = hwnd_from_isize(hwnd);
        let frame_ext_disabled = is_dwm_frame_extension_disabled(hwnd);
        let effective_material = if frame_ext_disabled {
            WindowBackdropMaterial::None
        } else {
            material
        };
        let extended = effective_material != WindowBackdropMaterial::None;
        let val = effective_material.dwm_backdrop_type_raw();
        let cfg = borderless_dwm_config(hwnd);
        let effective_shadow = cfg.borderless_shadow && !frame_ext_disabled;
        let effective_corner =
            super::resolve_backdrop_corner_preference(effective_material, cfg.corner_preference);
        let corner_pref = to_dwm_corner_preference(effective_corner);
        unsafe {
            let _ = DwmSetWindowAttribute(
                hwnd_ptr,
                DWMWA_WINDOW_CORNER_PREFERENCE,
                (&raw const corner_pref).cast::<c_void>(),
                core::mem::size_of_val(&corner_pref) as u32,
            );
        }
        let ok = unsafe { refresh_dwm_backdrop(hwnd_ptr, val, extended, effective_shadow) };
        let applied_margins =
            super::resolve_dwm_frame_margins(extended, cfg.borderless_shadow, frame_ext_disabled);
        record_dwm_margins_state(hwnd, applied_margins);
        if let Some(metrics) = subclass_metrics(hwnd) {
            metrics.backdrop_extended.store(extended, Ordering::Release);
            metrics.backdrop_material_raw.store(val, Ordering::Release);
        }
        ok
    }

    pub fn apply_borderless_dwm_with_config(
        hwnd: isize,
        config: BorderlessDwmConfig,
        has_backdrop: bool,
    ) {
        if hwnd == 0 {
            return;
        }
        register_borderless_dwm_config(hwnd, config);
        let hwnd_ptr = hwnd_from_isize(hwnd);
        let effective_corner =
            super::resolve_borderless_corner_preference(config.corner_preference);
        let corner_pref = to_dwm_corner_preference(effective_corner);
        unsafe {
            let _ = DwmSetWindowAttribute(
                hwnd_ptr,
                DWMWA_WINDOW_CORNER_PREFERENCE,
                (&raw const corner_pref).cast::<c_void>(),
                core::mem::size_of_val(&corner_pref) as u32,
            );

            let frame_ext_disabled = is_dwm_frame_extension_disabled(hwnd);
            let previously_extended = is_dwm_margins_extended(hwnd);
            let keep_extended = !frame_ext_disabled
                && (has_backdrop
                    || subclass_metrics(hwnd)
                        .is_some_and(|metrics| metrics.backdrop_extended.load(Ordering::Acquire)));
            if let Some((left, right, top, bottom)) =
                super::resolve_borderless_dwm_margins_with_history(
                    keep_extended,
                    config.borderless_shadow,
                    frame_ext_disabled,
                    previously_extended,
                )
            {
                let margins = MARGINS {
                    cxLeftWidth: left,
                    cxRightWidth: right,
                    cyTopHeight: top,
                    cyBottomHeight: bottom,
                };
                let _ = DwmExtendFrameIntoClientArea(hwnd_ptr, &margins);
                record_dwm_margins_state(hwnd, (left, right, top, bottom));
            }

            let _ = SetWindowPos(
                hwnd_ptr,
                None,
                0,
                0,
                0,
                0,
                SWP_NOSIZE | SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
            );
        }
    }

    pub fn apply_borderless_dwm(hwnd: isize) {
        let cfg = borderless_dwm_config(hwnd);
        let has_backdrop = subclass_metrics(hwnd)
            .is_some_and(|metrics| metrics.backdrop_extended.load(Ordering::Acquire));
        apply_borderless_dwm_with_config(hwnd, cfg, has_backdrop);
    }

    pub(crate) fn refresh_borderless_dwm_frame(hwnd: isize) {
        if hwnd == 0 {
            return;
        }
        let cfg = borderless_dwm_config(hwnd);
        if is_dwm_frame_extension_disabled(hwnd) {
            apply_borderless_dwm_with_config(hwnd, cfg, false);
            return;
        }
        if let Some(metrics) =
            subclass_metrics(hwnd).filter(|m| m.backdrop_extended.load(Ordering::Acquire))
        {
            let hwnd_ptr = hwnd_from_isize(hwnd);
            let material_raw = metrics.backdrop_material_raw.load(Ordering::Acquire);
            let effective_corner =
                if material_raw == WindowBackdropMaterial::Transparent.dwm_backdrop_type_raw() {
                    crate::window::WindowCornerPreference::DoNotRound
                } else {
                    super::resolve_borderless_corner_preference(cfg.corner_preference)
                };
            let corner_pref = to_dwm_corner_preference(effective_corner);
            let _ = unsafe {
                let _ = DwmSetWindowAttribute(
                    hwnd_ptr,
                    DWMWA_WINDOW_CORNER_PREFERENCE,
                    (&raw const corner_pref).cast::<c_void>(),
                    core::mem::size_of_val(&corner_pref) as u32,
                );
                refresh_dwm_backdrop(hwnd_ptr, material_raw, true, cfg.borderless_shadow)
            };
            return;
        }
        apply_borderless_dwm_with_config(hwnd, cfg, false);
    }

    pub(crate) fn resync_dwm_glass_margins_if_needed(
        hwnd: isize,
        trigger: super::DwmMarginResyncTrigger,
    ) -> bool {
        if hwnd == 0 {
            return false;
        }
        let frame_ext_disabled = is_dwm_frame_extension_disabled(hwnd);
        let backdrop_extended = subclass_metrics(hwnd)
            .is_some_and(|metrics| metrics.backdrop_extended.load(Ordering::Acquire));
        let Some((left, right, top, bottom)) =
            super::resolve_dwm_margin_resync(trigger, backdrop_extended, frame_ext_disabled)
        else {
            return false;
        };
        let margins = MARGINS {
            cxLeftWidth: left,
            cxRightWidth: right,
            cyTopHeight: top,
            cyBottomHeight: bottom,
        };
        let hwnd_ptr = hwnd_from_isize(hwnd);
        let ok = unsafe { DwmExtendFrameIntoClientArea(hwnd_ptr, &margins) }.is_ok();
        if ok {
            record_dwm_margins_state(hwnd, (left, right, top, bottom));
        }
        ok
    }

    pub fn install_frame_subclass(hwnd: isize, metrics: Arc<FrameHitMetrics>) -> bool {
        let hwnd_ptr = hwnd_from_isize(hwnd);
        let has_backdrop = metrics.backdrop_extended.load(Ordering::Acquire);
        let metrics_for_registry = Arc::clone(&metrics);
        let metrics_raw = Arc::into_raw(metrics);

        let ok = unsafe {
            SetWindowSubclass(
                hwnd_ptr,
                Some(custom_frame_subclass_proc),
                SUBCLASS_ID,
                metrics_raw as usize,
            )
        }
        .as_bool();

        if !ok {
            let _ = unsafe { Arc::from_raw(metrics_raw) };
            return false;
        }

        register_subclass_metrics(hwnd, metrics_for_registry);
        let cfg = borderless_dwm_config(hwnd);
        apply_borderless_dwm_with_config(hwnd, cfg, has_backdrop);
        true
    }

    pub fn set_dark_mode(hwnd: isize, dark: bool) {
        let hwnd_ptr = hwnd_from_isize(hwnd);
        let use_dark = i32::from(dark);
        unsafe {
            let _ = DwmSetWindowAttribute(
                hwnd_ptr,
                DWMWA_USE_IMMERSIVE_DARK_MODE,
                (&raw const use_dark).cast::<c_void>(),
                core::mem::size_of_val(&use_dark) as u32,
            );
        }
    }

    fn owned_window_icons_registry() -> &'static Mutex<HashMap<isize, (isize, isize)>> {
        static REGISTRY: OnceLock<Mutex<HashMap<isize, (isize, isize)>>> = OnceLock::new();
        REGISTRY.get_or_init(|| Mutex::new(HashMap::new()))
    }

    fn destroy_hicon_raw(raw: isize) {
        use ::windows::Win32::UI::WindowsAndMessaging::{DestroyIcon, HICON};
        if raw != 0 {
            // SAFETY: `raw` 是此前由 `CreateIconIndirect` 创建且由注册表独占持有的 `HICON`。
            unsafe {
                let _ = DestroyIcon(HICON(raw as *mut c_void));
            }
        }
    }

    fn destroy_owned_window_icons(hwnd: isize) {
        let mut map = owned_window_icons_registry()
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some((small, big)) = map.remove(&hwnd) {
            destroy_hicon_raw(small);
            if big != small {
                destroy_hicon_raw(big);
            }
        }
    }

    fn create_hicon_from_frame(
        frame: &crate::window::WindowIconFrame,
    ) -> Option<::windows::Win32::UI::WindowsAndMessaging::HICON> {
        use ::windows::Win32::Graphics::Gdi::{
            BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateBitmap, CreateDIBSection, DIB_RGB_COLORS,
            DeleteObject, HGDIOBJ,
        };
        use ::windows::Win32::UI::WindowsAndMessaging::{CreateIconIndirect, ICONINFO};

        if !frame.is_valid() {
            return None;
        }
        let width_i32 = i32::try_from(frame.width).ok()?;
        let height_i32 = i32::try_from(frame.height).ok()?;
        let expected_len = (frame.width as usize)
            .checked_mul(frame.height as usize)?
            .checked_mul(4)?;
        if frame.rgba.len() != expected_len {
            return None;
        }

        let mut bgra = Vec::with_capacity(expected_len);
        for px in frame.rgba.chunks_exact(4) {
            bgra.push(px[2]);
            bgra.push(px[1]);
            bgra.push(px[0]);
            bgra.push(px[3]);
        }

        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: core::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width_i32,
                biHeight: -height_i32,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };

        let mut bits_ptr: *mut c_void = core::ptr::null_mut();
        // SAFETY: `info` 已初始化为顶向下 32-bit BGRA `BITMAPINFO`，`bits_ptr` 接收 GDI 像素缓冲指针。
        let hbm_color =
            unsafe { CreateDIBSection(None, &info, DIB_RGB_COLORS, &mut bits_ptr, None, 0) }
                .ok()?;
        if hbm_color.is_invalid() || bits_ptr.is_null() {
            if !hbm_color.is_invalid() {
                // SAFETY: 释放无效指针对应的临时 GDI 位图。
                unsafe {
                    let _ = DeleteObject(HGDIOBJ(hbm_color.0));
                }
            }
            return None;
        }

        // SAFETY: `CreateDIBSection` 已按 `expected_len` 字节分配连续可写像素缓冲。
        let dst = unsafe { core::slice::from_raw_parts_mut(bits_ptr.cast::<u8>(), expected_len) };
        dst.copy_from_slice(&bgra);

        // SAFETY: `width_i32` 与 `height_i32` 为正整数，创建 1bpp 全 0 单色掩码位图。
        let hbm_mask = unsafe { CreateBitmap(width_i32, height_i32, 1, 1, None) };
        if hbm_mask.is_invalid() {
            // SAFETY: 掩码创建失败时立即释放彩色 DIB 位图。
            unsafe {
                let _ = DeleteObject(HGDIOBJ(hbm_color.0));
            }
            return None;
        }

        let icon_info = ICONINFO {
            fIcon: BOOL(1),
            xHotspot: 0,
            yHotspot: 0,
            hbmMask: hbm_mask,
            hbmColor: hbm_color,
        };
        // SAFETY: `icon_info` 持有有效临时位图；`CreateIconIndirect` 复制像素后立即销毁临时位图。
        let hicon = unsafe { CreateIconIndirect(&icon_info) }.ok();
        // SAFETY: 临时 GDI 位图不再需要，立即释放。
        unsafe {
            let _ = DeleteObject(HGDIOBJ(hbm_mask.0));
            let _ = DeleteObject(HGDIOBJ(hbm_color.0));
        }

        hicon.filter(|icon| !icon.is_invalid())
    }

    pub fn set_window_icon(hwnd: isize, icon: &crate::window::WindowIcon) -> bool {
        use ::windows::Win32::UI::WindowsAndMessaging::{
            GetSystemMetrics, ICON_BIG, ICON_SMALL, SM_CXICON, SM_CXSMICON, SendMessageW,
        };

        if hwnd == 0 || icon.is_empty() {
            return false;
        }
        // SAFETY: `GetSystemMetrics` 为只读系统指标查询。
        let small_px = unsafe { GetSystemMetrics(SM_CXSMICON) }.max(16) as u32;
        // SAFETY: `GetSystemMetrics` 为只读系统指标查询。
        let big_px = unsafe { GetSystemMetrics(SM_CXICON) }.max(32) as u32;

        let small_hicon = icon.best_frame(small_px).and_then(create_hicon_from_frame);
        let big_hicon = icon.best_frame(big_px).and_then(create_hicon_from_frame);

        if small_hicon.is_none() && big_hicon.is_none() {
            return false;
        }

        let hwnd_ptr = hwnd_from_isize(hwnd);
        let small_raw = small_hicon.map_or(0, |h| h.0 as isize);
        let big_raw = big_hicon.map_or(0, |h| h.0 as isize);

        if small_raw != 0 {
            // SAFETY: 向有效窗口句柄发送 `WM_SETICON(ICON_SMALL)` 设置标题栏/任务栏小图标。
            unsafe {
                let _ = SendMessageW(
                    hwnd_ptr,
                    WM_SETICON,
                    Some(WPARAM(ICON_SMALL as usize)),
                    Some(LPARAM(small_raw)),
                );
            }
        }
        if big_raw != 0 {
            // SAFETY: 向有效窗口句柄发送 `WM_SETICON(ICON_BIG)` 设置任务栏/Alt+Tab 大图标。
            unsafe {
                let _ = SendMessageW(
                    hwnd_ptr,
                    WM_SETICON,
                    Some(WPARAM(ICON_BIG as usize)),
                    Some(LPARAM(big_raw)),
                );
            }
        }

        let prev = {
            let mut map = owned_window_icons_registry()
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            map.insert(hwnd, (small_raw, big_raw))
        };
        if let Some((old_small, old_big)) = prev {
            destroy_hicon_raw(old_small);
            if old_big != old_small {
                destroy_hicon_raw(old_big);
            }
        }
        true
    }

    pub fn system_prefers_dark_mode() -> Option<bool> {
        use ::windows::Win32::System::Registry::{
            HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW,
        };
        use ::windows::core::w;

        let mut data: u32 = 1;
        let mut size = core::mem::size_of::<u32>() as u32;
        // SAFETY: 读取当前用户个性化注册表键值到栈上 `u32`。
        let status = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                w!(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize"),
                w!("AppsUseLightTheme"),
                RRF_RT_REG_DWORD,
                None,
                Some((&raw mut data).cast::<c_void>()),
                Some(&raw mut size),
            )
        };
        status.is_ok().then_some(data == 0)
    }

    pub fn system_prefers_transparency() -> Option<bool> {
        use ::windows::Win32::System::Registry::{
            HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW,
        };
        use ::windows::core::w;

        let mut data: u32 = 1;
        let mut size = core::mem::size_of::<u32>() as u32;
        // SAFETY: 读取当前用户个性化注册表键值到栈上 `u32`。
        let status = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                w!(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize"),
                w!("EnableTransparency"),
                RRF_RT_REG_DWORD,
                None,
                Some((&raw mut data).cast::<c_void>()),
                Some(&raw mut size),
            )
        };
        status.is_ok().then_some(data != 0)
    }
}

pub fn install_custom_frame(hwnd: isize, metrics: Arc<FrameHitMetrics>) -> bool {
    #[cfg(windows)]
    {
        win32::install_frame_subclass(hwnd, metrics)
    }
    #[cfg(not(windows))]
    {
        let _ = hwnd;
        let _ = metrics;
        false
    }
}

#[must_use]
pub const fn resolve_borderless_dwm_margins(
    backdrop_extended: bool,
    borderless_shadow: bool,
) -> Option<(i32, i32, i32, i32)> {
    if backdrop_extended {
        Some((-1, -1, -1, -1))
    } else if borderless_shadow {
        Some((0, 0, 1, 0))
    } else {
        None
    }
}

#[must_use]
pub const fn resolve_dwm_frame_margins(
    backdrop_extended: bool,
    borderless_shadow: bool,
    disable_frame_extension: bool,
) -> (i32, i32, i32, i32) {
    if disable_frame_extension {
        (0, 0, 0, 0)
    } else if backdrop_extended {
        (-1, -1, -1, -1)
    } else if borderless_shadow {
        (0, 0, 1, 0)
    } else {
        (0, 0, 0, 0)
    }
}

#[must_use]
pub const fn resolve_borderless_dwm_margins_with_history(
    backdrop_extended: bool,
    borderless_shadow: bool,
    disable_frame_extension: bool,
    previously_extended: bool,
) -> Option<(i32, i32, i32, i32)> {
    if disable_frame_extension {
        Some((0, 0, 0, 0))
    } else if backdrop_extended {
        Some((-1, -1, -1, -1))
    } else if borderless_shadow {
        Some((0, 0, 1, 0))
    } else if previously_extended {
        Some((0, 0, 0, 0))
    } else {
        None
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum FirstShowDwmAction {
    None,
    RestoreBackdrop,
    EnforceZeroMarginsAndCommit,
}

#[must_use]
pub const fn resolve_first_show_dwm_action(
    frame_ext_disabled: bool,
    backdrop_extended: bool,
) -> FirstShowDwmAction {
    if frame_ext_disabled {
        FirstShowDwmAction::EnforceZeroMarginsAndCommit
    } else if backdrop_extended {
        FirstShowDwmAction::RestoreBackdrop
    } else {
        FirstShowDwmAction::None
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum DwmMarginResyncTrigger {
    DpiChanged,
    SizeEvent { was_minimized: bool, size_type: u32 },
}

#[must_use]
pub const fn resolve_dwm_margin_resync(
    trigger: DwmMarginResyncTrigger,
    backdrop_extended: bool,
    frame_ext_disabled: bool,
) -> Option<(i32, i32, i32, i32)> {
    const SIZE_RESTORED_RAW: u32 = 0;
    const SIZE_MAXIMIZED_RAW: u32 = 2;

    if !backdrop_extended || frame_ext_disabled {
        return None;
    }
    let should_resync = match trigger {
        DwmMarginResyncTrigger::DpiChanged => true,
        DwmMarginResyncTrigger::SizeEvent {
            was_minimized,
            size_type,
        } => was_minimized && (size_type == SIZE_RESTORED_RAW || size_type == SIZE_MAXIMIZED_RAW),
    };
    if should_resync {
        Some((-1, -1, -1, -1))
    } else {
        None
    }
}

pub fn set_window_dwm_frame_extension_disabled(hwnd: isize, disabled: bool) {
    #[cfg(windows)]
    {
        win32::set_window_dwm_frame_extension_disabled(hwnd, disabled);
    }
    #[cfg(not(windows))]
    {
        let _ = (hwnd, disabled);
    }
}

pub fn commit_software_present_surface(hwnd: isize) -> bool {
    #[cfg(windows)]
    {
        win32::commit_software_present_surface(hwnd)
    }
    #[cfg(not(windows))]
    {
        let _ = hwnd;
        false
    }
}

pub fn set_window_corner_preference(
    hwnd: isize,
    preference: crate::window::WindowCornerPreference,
) -> bool {
    #[cfg(windows)]
    {
        win32::set_window_corner_preference(hwnd, preference)
    }
    #[cfg(not(windows))]
    {
        let _ = (hwnd, preference);
        false
    }
}

pub fn apply_borderless_dwm_with_config(
    hwnd: isize,
    config: BorderlessDwmConfig,
    has_backdrop: bool,
) {
    #[cfg(windows)]
    {
        win32::apply_borderless_dwm_with_config(hwnd, config, has_backdrop);
    }
    #[cfg(not(windows))]
    {
        let _ = (hwnd, config, has_backdrop);
    }
}

pub fn unregister_borderless_dwm_config(hwnd: isize) {
    #[cfg(windows)]
    {
        win32::unregister_borderless_dwm_config(hwnd);
    }
    #[cfg(not(windows))]
    {
        let _ = hwnd;
    }
}

pub fn apply_borderless_dwm(hwnd: isize) {
    #[cfg(windows)]
    {
        win32::apply_borderless_dwm(hwnd)
    }
    #[cfg(not(windows))]
    {
        let _ = hwnd;
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) enum SubclassNcAction {
    Return(isize),
    PassThroughWithoutCaption,
    Unhandled,
}

#[must_use]
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) const fn resolve_subclass_nc_action(msg: u32) -> SubclassNcAction {
    match msg {
        0x0085 | 0x00AE | 0x00AF => SubclassNcAction::Return(0),
        0x0014 => SubclassNcAction::Return(1),
        0x000C | 0x0080 | 0x0086 => SubclassNcAction::PassThroughWithoutCaption,
        _ => SubclassNcAction::Unhandled,
    }
}

#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) type SubclassNcCalcSizeAction = crate::resize::NcCalcSizeAction;

#[must_use]
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) const fn resolve_subclass_nccalcsize_action(
    is_iconic: bool,
    is_zoomed: bool,
    wparam_non_zero: bool,
    anchor: crate::resize::ResizeAnchor,
) -> SubclassNcCalcSizeAction {
    crate::resize::resolve_nccalcsize_action(
        false,
        is_iconic,
        false,
        is_zoomed,
        wparam_non_zero,
        anchor,
    )
}

#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn refresh_borderless_dwm_frame(hwnd: isize) {
    #[cfg(windows)]
    {
        win32::refresh_borderless_dwm_frame(hwnd);
    }
    #[cfg(not(windows))]
    {
        let _ = hwnd;
    }
}

pub fn set_window_dark_mode(hwnd: isize, dark: bool) {
    #[cfg(windows)]
    {
        win32::set_dark_mode(hwnd, dark);
    }
    #[cfg(not(windows))]
    {
        let _ = (hwnd, dark);
    }
}

pub fn set_window_icon(hwnd: isize, icon: &crate::window::WindowIcon) -> bool {
    #[cfg(windows)]
    {
        win32::set_window_icon(hwnd, icon)
    }
    #[cfg(not(windows))]
    {
        let _ = (hwnd, icon);
        false
    }
}

#[must_use]
pub fn system_prefers_dark_mode() -> Option<bool> {
    #[cfg(windows)]
    {
        win32::system_prefers_dark_mode()
    }
    #[cfg(not(windows))]
    {
        None
    }
}

#[must_use]
pub fn system_prefers_transparency() -> Option<bool> {
    #[cfg(windows)]
    {
        win32::system_prefers_transparency()
    }
    #[cfg(not(windows))]
    {
        None
    }
}

#[must_use]
pub const fn backdrop_dwm_frame_margins(material: WindowBackdropMaterial) -> (i32, i32, i32, i32) {
    backdrop_dwm_frame_margins_with_shadow(material, true)
}

#[must_use]
pub const fn backdrop_dwm_frame_margins_with_shadow(
    material: WindowBackdropMaterial,
    borderless_shadow: bool,
) -> (i32, i32, i32, i32) {
    match material {
        WindowBackdropMaterial::None => {
            if borderless_shadow {
                (0, 0, 1, 0)
            } else {
                (0, 0, 0, 0)
            }
        }
        WindowBackdropMaterial::System
        | WindowBackdropMaterial::Mica
        | WindowBackdropMaterial::Acrylic
        | WindowBackdropMaterial::Tabbed
        | WindowBackdropMaterial::Transparent => (-1, -1, -1, -1),
    }
}

#[must_use]
pub(crate) const fn resolve_borderless_corner_preference(
    preferred: crate::window::WindowCornerPreference,
) -> crate::window::WindowCornerPreference {
    match preferred {
        crate::window::WindowCornerPreference::Default => {
            crate::window::WindowCornerPreference::Round
        }
        explicit => explicit,
    }
}

#[must_use]
pub const fn resolve_backdrop_corner_preference(
    material: WindowBackdropMaterial,
    configured: crate::window::WindowCornerPreference,
) -> crate::window::WindowCornerPreference {
    match material {
        WindowBackdropMaterial::Transparent => crate::window::WindowCornerPreference::DoNotRound,
        WindowBackdropMaterial::System
        | WindowBackdropMaterial::Mica
        | WindowBackdropMaterial::Tabbed
        | WindowBackdropMaterial::Acrylic
        | WindowBackdropMaterial::None => resolve_borderless_corner_preference(configured),
    }
}

#[must_use]
pub const fn resolve_runtime_corner_preference(
    preference: crate::window::WindowCornerPreference,
    is_transparent_backdrop: bool,
) -> crate::window::WindowCornerPreference {
    if is_transparent_backdrop {
        crate::window::WindowCornerPreference::DoNotRound
    } else {
        preference
    }
}

pub fn set_window_backdrop(hwnd: isize, material: WindowBackdropMaterial) -> bool {
    #[cfg(windows)]
    {
        win32::set_window_backdrop(hwnd, material)
    }
    #[cfg(not(windows))]
    {
        let _ = (hwnd, material);
        false
    }
}

#[must_use]
pub fn probe_immersive_backdrop(hwnd: isize) -> Option<i32> {
    #[cfg(windows)]
    {
        win32::probe_immersive_backdrop(hwnd)
    }
    #[cfg(not(windows))]
    {
        let _ = hwnd;
        None
    }
}

#[must_use]
pub fn accent_policy_export_available() -> bool {
    #[cfg(windows)]
    {
        win32::accent_policy_export_available()
    }
    #[cfg(not(windows))]
    {
        false
    }
}

#[must_use]
pub fn set_window_accent_tint(hwnd: isize, argb: u32) -> bool {
    #[cfg(windows)]
    {
        win32::set_accent_tint(hwnd, argb)
    }
    #[cfg(not(windows))]
    {
        let _ = (hwnd, argb);
        false
    }
}

#[must_use]
pub fn clear_window_accent_tint(hwnd: isize) -> bool {
    #[cfg(windows)]
    {
        win32::clear_accent_tint(hwnd)
    }
    #[cfg(not(windows))]
    {
        let _ = hwnd;
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backdrop_dwm_frame_margins_extend_sheet_of_glass_when_enabled() {
        for mat in [
            WindowBackdropMaterial::System,
            WindowBackdropMaterial::Mica,
            WindowBackdropMaterial::Acrylic,
            WindowBackdropMaterial::Tabbed,
            WindowBackdropMaterial::Transparent,
        ] {
            assert_eq!(
                backdrop_dwm_frame_margins(mat),
                (-1, -1, -1, -1),
                "{mat:?} must extend DWM frame across full client area"
            );
        }
        assert_eq!(
            backdrop_dwm_frame_margins(WindowBackdropMaterial::None),
            (0, 0, 1, 0),
            "disabling backdrop must restore borderless 1px top shadow margin"
        );
        assert_eq!(
            backdrop_dwm_frame_margins_with_shadow(WindowBackdropMaterial::None, false),
            (0, 0, 0, 0),
            "disabling backdrop without borderless shadow must use zero margins"
        );
        assert_eq!(
            resolve_borderless_dwm_margins(true, false),
            Some((-1, -1, -1, -1))
        );
        assert_eq!(
            resolve_borderless_dwm_margins(true, true),
            Some((-1, -1, -1, -1))
        );
        assert_eq!(
            resolve_borderless_dwm_margins(false, true),
            Some((0, 0, 1, 0))
        );
        assert_eq!(resolve_borderless_dwm_margins(false, false), None);
        assert!(!set_window_corner_preference(
            0,
            crate::window::WindowCornerPreference::DoNotRound
        ));
    }

    #[test]
    fn frame_hit_metrics_tracks_backdrop_defaults_and_rejects_null_hwnd() {
        let metrics = FrameHitMetrics::new();
        assert!(!metrics.backdrop_extended.load(Ordering::Acquire));
        assert!(!metrics.first_show_refreshed.load(Ordering::Acquire));
        assert_eq!(
            metrics.backdrop_material_raw.load(Ordering::Acquire),
            WindowBackdropMaterial::None.dwm_backdrop_type_raw()
        );
        assert!(!set_window_backdrop(0, WindowBackdropMaterial::Mica));
        assert!(!set_window_backdrop(0, WindowBackdropMaterial::Transparent));
    }

    #[test]
    fn transparent_backdrop_uses_dwmsbt_none_sheet_of_glass_and_unrounded_corners() {
        use crate::window::WindowCornerPreference;

        assert_eq!(
            WindowBackdropMaterial::Transparent.dwm_backdrop_type_raw(),
            WindowBackdropMaterial::None.dwm_backdrop_type_raw(),
            "Transparent must request DWMSBT_NONE (1) without a DWM system material"
        );
        assert_eq!(
            backdrop_dwm_frame_margins_with_shadow(WindowBackdropMaterial::Transparent, false),
            (-1, -1, -1, -1),
            "Transparent must keep full client area DWM frame extension"
        );
        assert_eq!(
            resolve_borderless_corner_preference(WindowCornerPreference::Default),
            WindowCornerPreference::Round,
            "borderless Default corner preference must resolve explicitly to DWMWCP_ROUND"
        );
        assert_eq!(
            resolve_borderless_corner_preference(WindowCornerPreference::Round),
            WindowCornerPreference::Round
        );
        assert_eq!(
            resolve_borderless_corner_preference(WindowCornerPreference::RoundSmall),
            WindowCornerPreference::RoundSmall
        );
        assert_eq!(
            resolve_borderless_corner_preference(WindowCornerPreference::DoNotRound),
            WindowCornerPreference::DoNotRound
        );
        for preferred in [
            WindowCornerPreference::Default,
            WindowCornerPreference::Round,
            WindowCornerPreference::RoundSmall,
            WindowCornerPreference::DoNotRound,
        ] {
            assert_eq!(
                resolve_backdrop_corner_preference(WindowBackdropMaterial::Transparent, preferred),
                WindowCornerPreference::DoNotRound,
                "Transparent must always force DWMWCP_DONOTROUND regardless of {preferred:?}"
            );
            assert_eq!(
                resolve_runtime_corner_preference(preferred, true),
                WindowCornerPreference::DoNotRound,
                "runtime corner update under Transparent must force DWMWCP_DONOTROUND for {preferred:?}"
            );
            assert_eq!(
                resolve_runtime_corner_preference(preferred, false),
                preferred,
                "runtime corner update under non-Transparent must pass through {preferred:?}"
            );
        }
        for non_transparent in [
            WindowBackdropMaterial::None,
            WindowBackdropMaterial::System,
            WindowBackdropMaterial::Mica,
            WindowBackdropMaterial::Tabbed,
            WindowBackdropMaterial::Acrylic,
        ] {
            assert_eq!(
                resolve_backdrop_corner_preference(
                    non_transparent,
                    WindowCornerPreference::Default,
                ),
                WindowCornerPreference::Round,
                "{non_transparent:?} with Default must resolve to DWMWCP_ROUND"
            );
            assert_eq!(
                resolve_backdrop_corner_preference(non_transparent, WindowCornerPreference::Round),
                WindowCornerPreference::Round,
                "{non_transparent:?} must preserve explicit Round"
            );
            assert_eq!(
                resolve_backdrop_corner_preference(
                    non_transparent,
                    WindowCornerPreference::RoundSmall,
                ),
                WindowCornerPreference::RoundSmall,
                "{non_transparent:?} must preserve explicit RoundSmall"
            );
            assert_eq!(
                resolve_backdrop_corner_preference(
                    non_transparent,
                    WindowCornerPreference::DoNotRound,
                ),
                WindowCornerPreference::DoNotRound,
                "{non_transparent:?} must preserve explicit DoNotRound"
            );
        }
    }

    #[test]
    fn set_window_icon_rejects_null_hwnd_and_empty_icon() {
        let empty = crate::window::WindowIcon::default();
        assert!(!set_window_icon(0, &empty));
        let icon = crate::window::WindowIcon::from_rgba(2, 2, vec![255; 16]).expect("valid icon");
        assert!(!set_window_icon(0, &icon));
    }

    #[test]
    fn immersive_probe_reports_nothing_without_a_window() {
        assert_eq!(
            probe_immersive_backdrop(0),
            None,
            "a headless probe must never confirm a system value"
        );
    }

    #[test]
    fn accent_policy_resolution_is_headless_safe() {
        let _resolved = accent_policy_export_available();
    }

    #[test]
    fn accent_policy_writes_reject_a_null_window() {
        assert!(
            !set_window_accent_tint(0, 0xCC1F_1F1F),
            "a null window must never receive an accent policy"
        );
        assert!(
            !clear_window_accent_tint(0),
            "a null window must never receive an accent policy clear"
        );
    }

    #[test]
    fn frame_hit_metrics_tracks_and_scales_coordinates() {
        let metrics = FrameHitMetrics::new();
        metrics.set_scale_factor(2.0);
        assert!((metrics.scale_factor() - 2.0).abs() < 1e-4);

        metrics.set_title_bar_height(40.0);
        assert_eq!(metrics.title_bar_height.load(Ordering::Acquire), 40);

        let max_r = Rect::new(700.0, 0.0, 46.0, 40.0);
        metrics.set_maximize_button_rect(max_r);

        assert!(metrics.contains_logical(
            720,
            20,
            &metrics.max_btn_left,
            &metrics.max_btn_top,
            &metrics.max_btn_right,
            &metrics.max_btn_bottom,
        ));

        assert!(!metrics.contains_logical(
            600,
            20,
            &metrics.max_btn_left,
            &metrics.max_btn_top,
            &metrics.max_btn_right,
            &metrics.max_btn_bottom,
        ));
    }

    #[test]
    fn ui_rect_conversion_aligns_ui_scale_with_dpi_scale() {
        let dpi_scale = 1.5_f32;
        let ui_scale = 1.25_f32;
        let frame_rect = FrameHitMetrics::ui_rect_to_frame_logical(
            Rect::new(900.0, 0.0, 46.0, 38.0),
            ui_scale,
            dpi_scale,
        );
        assert!((frame_rect.origin.x - 750.0).abs() < 0.01, "{frame_rect:?}");
        assert!((frame_rect.origin.y - 0.0).abs() < 0.01);
        assert!((frame_rect.size.x - 46.0 * ui_scale / dpi_scale).abs() < 0.01);
        assert!((frame_rect.size.y - 38.0 * ui_scale / dpi_scale).abs() < 0.01);

        let identity = FrameHitMetrics::ui_rect_to_frame_logical(
            Rect::new(900.0, 0.0, 46.0, 38.0),
            1.0,
            dpi_scale,
        );
        assert!((identity.origin.x - 600.0).abs() < 0.01);
        assert!((identity.size.x - 46.0 / dpi_scale).abs() < 0.01);
    }

    #[test]
    fn apply_caption_hit_contract_exposes_only_maximize_rect_and_clears_others() {
        let metrics = FrameHitMetrics::new();
        metrics.set_title_bar_height(40.0);
        metrics.set_minimize_button_rect(Rect::new(100.0, 0.0, 46.0, 32.0));
        metrics.set_close_button_rect(Rect::new(192.0, 0.0, 46.0, 32.0));

        metrics.apply_caption_hit_contract(Some(Rect::new(800.0, 0.0, 46.0, 32.0)), 1.5, 1.0);

        assert_eq!(metrics.title_bar_height.load(Ordering::Acquire), 0);
        assert_eq!(metrics.max_btn_left.load(Ordering::Acquire), 1200);
        assert_eq!(metrics.max_btn_right.load(Ordering::Acquire), 1269);
        assert_eq!(metrics.max_btn_bottom.load(Ordering::Acquire), 48);
        assert_eq!(metrics.min_btn_right.load(Ordering::Acquire), 0);
        assert_eq!(metrics.min_btn_bottom.load(Ordering::Acquire), 0);
        assert_eq!(metrics.close_btn_right.load(Ordering::Acquire), 0);
        assert_eq!(metrics.close_btn_bottom.load(Ordering::Acquire), 0);
    }

    #[test]
    fn frame_hit_metrics_hit_tests_high_dpi_with_ui_scaling() {
        let metrics = FrameHitMetrics::new();
        let dpi_scale = 1.5_f32;
        let ui_scale = 1.25_f32;
        metrics.set_scale_factor(dpi_scale);
        metrics.set_maximize_button_rect(FrameHitMetrics::ui_rect_to_frame_logical(
            Rect::new(900.0, 0.0, 46.0, 38.0),
            ui_scale,
            dpi_scale,
        ));

        let inside_x = ((920.0 * ui_scale) / dpi_scale).round() as i32;
        let inside_y = ((15.0 * ui_scale) / dpi_scale).round() as i32;
        let hit = |x: i32, y: i32| {
            metrics.contains_logical(
                x,
                y,
                &metrics.max_btn_left,
                &metrics.max_btn_top,
                &metrics.max_btn_right,
                &metrics.max_btn_bottom,
            )
        };
        assert!(
            hit(inside_x, inside_y),
            "the button hot zone must hit precisely at ui_scale=1.25 and dpi=1.5"
        );

        let legacy_right = ((900.0 + 46.0) / dpi_scale).round() as i32;
        assert!(
            inside_x > legacy_right,
            "the probe point must fall outside the legacy hot zone so the two conversions really differ"
        );
        assert!(!hit(749, inside_y));
        assert!(!hit(inside_x, -1));
    }

    #[test]
    fn evaluate_nchittest_never_returns_caption_and_returns_client_when_maximized() {
        let metrics = FrameHitMetrics::new();
        metrics.set_scale_factor(1.0);
        metrics.set_title_bar_height(48.0);
        metrics.set_maximize_button_rect(Rect::new(900.0, 0.0, 46.0, 32.0));

        assert_eq!(
            evaluate_frame_nchittest(&metrics, 200, 20, 1000, 700, false, true),
            FrameHitResult::Client
        );
        assert_eq!(
            evaluate_frame_nchittest(&metrics, 2, 2, 1000, 700, false, true),
            FrameHitResult::TopLeft
        );
        assert_eq!(
            evaluate_frame_nchittest(&metrics, 998, 2, 1000, 700, false, true),
            FrameHitResult::TopRight
        );
        assert_eq!(
            evaluate_frame_nchittest(&metrics, 2, 698, 1000, 700, false, true),
            FrameHitResult::BottomLeft
        );
        assert_eq!(
            evaluate_frame_nchittest(&metrics, 998, 698, 1000, 700, false, true),
            FrameHitResult::BottomRight
        );
        assert_eq!(
            evaluate_frame_nchittest(&metrics, 500, 2, 1000, 700, false, true),
            FrameHitResult::Top
        );
        assert_eq!(
            evaluate_frame_nchittest(&metrics, 500, 698, 1000, 700, false, true),
            FrameHitResult::Bottom
        );
        assert_eq!(
            evaluate_frame_nchittest(&metrics, 2, 350, 1000, 700, false, true),
            FrameHitResult::Left
        );
        assert_eq!(
            evaluate_frame_nchittest(&metrics, 998, 350, 1000, 700, false, true),
            FrameHitResult::Right
        );
        assert_eq!(
            evaluate_frame_nchittest(&metrics, 910, 2, 1000, 700, false, true),
            FrameHitResult::MaxButton
        );
        assert_eq!(
            evaluate_frame_nchittest(&metrics, 0, 0, 1920, 1040, true, true),
            FrameHitResult::Client
        );
        assert_eq!(
            evaluate_frame_nchittest(&metrics, 1919, 1039, 1920, 1040, true, true),
            FrameHitResult::Client
        );
        assert_eq!(
            evaluate_frame_nchittest(&metrics, 500, 2, 1920, 1040, true, true),
            FrameHitResult::Client
        );
    }

    #[test]
    fn subclass_nc_action_intercepts_ncpaint_erasebkgnd_and_ncactivate() {
        const WM_SETTEXT_RAW: u32 = 0x000C;
        const WM_PAINT_RAW: u32 = 0x000F;
        const WM_ERASEBKGND_RAW: u32 = 0x0014;
        const WM_SETICON_RAW: u32 = 0x0080;
        const WM_NCPAINT_RAW: u32 = 0x0085;
        const WM_NCACTIVATE_RAW: u32 = 0x0086;
        const WM_NCUAHDRAWCAPTION_RAW: u32 = 0x00AE;
        const WM_NCUAHDRAWFRAME_RAW: u32 = 0x00AF;

        assert_eq!(
            resolve_subclass_nc_action(WM_NCPAINT_RAW),
            SubclassNcAction::Return(0)
        );
        assert_eq!(
            resolve_subclass_nc_action(WM_NCUAHDRAWCAPTION_RAW),
            SubclassNcAction::Return(0)
        );
        assert_eq!(
            resolve_subclass_nc_action(WM_NCUAHDRAWFRAME_RAW),
            SubclassNcAction::Return(0)
        );
        assert_eq!(
            resolve_subclass_nc_action(WM_ERASEBKGND_RAW),
            SubclassNcAction::Return(1)
        );

        assert_eq!(
            resolve_subclass_nc_action(WM_NCACTIVATE_RAW),
            SubclassNcAction::PassThroughWithoutCaption
        );
        assert_eq!(
            resolve_subclass_nc_action(WM_SETTEXT_RAW),
            SubclassNcAction::PassThroughWithoutCaption
        );
        assert_eq!(
            resolve_subclass_nc_action(WM_SETICON_RAW),
            SubclassNcAction::PassThroughWithoutCaption
        );

        assert_eq!(
            resolve_subclass_nc_action(WM_PAINT_RAW),
            SubclassNcAction::Unhandled
        );

        assert_eq!(
            resolve_subclass_nccalcsize_action(
                true,
                false,
                false,
                crate::resize::ResizeAnchor::NONE
            ),
            SubclassNcCalcSizeAction::PassThrough
        );
        assert_eq!(
            resolve_subclass_nccalcsize_action(
                true,
                true,
                true,
                crate::resize::ResizeAnchor::new(true, true)
            ),
            SubclassNcCalcSizeAction::PassThrough
        );
        assert_eq!(
            resolve_subclass_nccalcsize_action(
                false,
                false,
                false,
                crate::resize::ResizeAnchor::new(true, true)
            ),
            SubclassNcCalcSizeAction::ReturnZero
        );
        assert_eq!(
            resolve_subclass_nccalcsize_action(
                false,
                true,
                true,
                crate::resize::ResizeAnchor::new(true, true)
            ),
            SubclassNcCalcSizeAction::AdjustAndReturn { wvr_flags: 0 }
        );
        assert_eq!(
            resolve_subclass_nccalcsize_action(
                false,
                false,
                true,
                crate::resize::ResizeAnchor::new(true, true)
            ),
            SubclassNcCalcSizeAction::AdjustAndReturn {
                wvr_flags: crate::resize::WIN32_WVR_ALIGNRIGHT
                    | crate::resize::WIN32_WVR_ALIGNBOTTOM,
            }
        );
    }

    #[test]
    fn refresh_borderless_dwm_frame_is_headless_safe_for_null_hwnd() {
        refresh_borderless_dwm_frame(0);
        set_window_dwm_frame_extension_disabled(0, true);
        set_window_dwm_frame_extension_disabled(0, false);
    }

    #[test]
    fn resolve_dwm_frame_margins_forces_zero_when_frame_extension_disabled() {
        assert_eq!(resolve_dwm_frame_margins(true, true, true), (0, 0, 0, 0));
        assert_eq!(resolve_dwm_frame_margins(true, false, true), (0, 0, 0, 0));
        assert_eq!(resolve_dwm_frame_margins(false, true, true), (0, 0, 0, 0));
        assert_eq!(resolve_dwm_frame_margins(false, false, true), (0, 0, 0, 0));
        assert_eq!(
            resolve_dwm_frame_margins(true, true, false),
            (-1, -1, -1, -1)
        );
        assert_eq!(resolve_dwm_frame_margins(false, true, false), (0, 0, 1, 0));
        assert_eq!(resolve_dwm_frame_margins(false, false, false), (0, 0, 0, 0));
    }

    #[test]
    fn resolve_borderless_dwm_margins_with_history_resets_prior_extension_and_skips_ghost() {
        assert_eq!(
            resolve_borderless_dwm_margins_with_history(true, true, true, false),
            Some((0, 0, 0, 0))
        );
        assert_eq!(
            resolve_borderless_dwm_margins_with_history(false, true, true, true),
            Some((0, 0, 0, 0))
        );
        assert_eq!(
            resolve_borderless_dwm_margins_with_history(false, false, false, true),
            Some((0, 0, 0, 0))
        );
        assert_eq!(
            resolve_borderless_dwm_margins_with_history(false, false, false, false),
            None
        );
    }

    #[cfg(windows)]
    #[test]
    fn win32_subclass_nc_constants_match_action_resolver() {
        use ::windows::Win32::UI::WindowsAndMessaging::{
            WM_ERASEBKGND, WM_NCACTIVATE, WM_NCPAINT, WM_SETICON, WM_SETTEXT,
        };

        assert_eq!(
            resolve_subclass_nc_action(WM_NCPAINT),
            SubclassNcAction::Return(0)
        );
        assert_eq!(
            resolve_subclass_nc_action(WM_ERASEBKGND),
            SubclassNcAction::Return(1)
        );
        assert_eq!(
            resolve_subclass_nc_action(WM_NCACTIVATE),
            SubclassNcAction::PassThroughWithoutCaption
        );
        assert_eq!(
            resolve_subclass_nc_action(WM_SETTEXT),
            SubclassNcAction::PassThroughWithoutCaption
        );
        assert_eq!(
            resolve_subclass_nc_action(WM_SETICON),
            SubclassNcAction::PassThroughWithoutCaption
        );
    }

    #[cfg(windows)]
    #[test]
    fn win32_real_hwnd_borderless_sysmenu_round_and_region_roundtrip() {
        use core::ffi::c_void;

        use ::windows::Win32::Foundation::HWND;
        use ::windows::Win32::Graphics::Dwm::{
            DWM_WINDOW_CORNER_PREFERENCE, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_DONOTROUND,
            DWMWCP_ROUND, DwmGetWindowAttribute,
        };
        use ::windows::Win32::Graphics::Gdi::{CreateRectRgn, DeleteObject, HGDIOBJ, SetWindowRgn};
        use ::windows::Win32::UI::WindowsAndMessaging::{
            CreateWindowExW, DestroyWindow, GWL_STYLE, GetWindowLongPtrW, WINDOW_EX_STYLE,
            WINDOW_STYLE, WS_CAPTION, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_MAXIMIZEBOX,
            WS_MINIMIZEBOX, WS_SYSMENU, WS_THICKFRAME,
        };
        use ::windows::core::w;

        struct TestWindowGuard(HWND);

        impl Drop for TestWindowGuard {
            fn drop(&mut self) {
                unregister_borderless_dwm_config(self.0.0 as isize);
                // SAFETY: 销毁测试专用隐藏窗口，确保退出或断言失败时零残留。
                unsafe {
                    let _ = DestroyWindow(self.0);
                }
            }
        }

        let style_bits = crate::backend::compute_window_style(&crate::window::WindowConfig {
            decorations: false,
            ..Default::default()
        });
        // SAFETY: 使用系统内置 STATIC 类创建隐藏无焦点测试窗口，并立即交由 TestWindowGuard 托管释放。
        let hwnd = unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE(WS_EX_TOOLWINDOW.0 | WS_EX_NOACTIVATE.0),
                w!("STATIC"),
                w!("unbound-borderless-frame-regression"),
                WINDOW_STYLE(style_bits),
                0,
                0,
                320,
                240,
                None,
                None,
                None,
                None,
            )
        }
        .expect("CreateWindowExW must create hidden borderless test window");
        let _guard = TestWindowGuard(hwnd);
        let raw_hwnd = hwnd.0 as isize;

        let read_style = || -> u32 {
            // SAFETY: `hwnd` 在 `_guard` 存活期内始终有效。
            unsafe { GetWindowLongPtrW(hwnd, GWL_STYLE) as u32 }
        };
        let read_corner_pref = || -> DWM_WINDOW_CORNER_PREFERENCE {
            let mut pref = DWM_WINDOW_CORNER_PREFERENCE::default();
            // SAFETY: `hwnd` 有效，`pref` 位于当前栈帧且长度与属性一致。
            unsafe {
                DwmGetWindowAttribute(
                    hwnd,
                    DWMWA_WINDOW_CORNER_PREFERENCE,
                    (&raw mut pref).cast::<c_void>(),
                    core::mem::size_of_val(&pref) as u32,
                )
            }
            .expect("DwmGetWindowAttribute(DWMWA_WINDOW_CORNER_PREFERENCE) must succeed");
            pref
        };

        let expected_style =
            WS_SYSMENU.0 | WS_CAPTION.0 | WS_THICKFRAME.0 | WS_MINIMIZEBOX.0 | WS_MAXIMIZEBOX.0;

        apply_borderless_dwm_with_config(raw_hwnd, BorderlessDwmConfig::default(), true);
        let _ = set_window_backdrop(raw_hwnd, WindowBackdropMaterial::Tabbed);

        assert_eq!(
            read_style() & expected_style,
            expected_style,
            "borderless standard window must retain WS_SYSMENU | WS_CAPTION | WS_THICKFRAME | WS_MINIMIZEBOX | WS_MAXIMIZEBOX"
        );
        assert_eq!(
            read_corner_pref().0,
            DWMWCP_ROUND.0,
            "borderless default corner preference must write explicit DWMWCP_ROUND"
        );

        let _ = set_window_backdrop(raw_hwnd, WindowBackdropMaterial::Transparent);
        // SAFETY: 创建临时矩形区域并在 SetWindowRgn 失败时手动释放。
        let rgn = unsafe { CreateRectRgn(0, 0, 160, 120) };
        assert!(!rgn.is_invalid(), "CreateRectRgn must return a valid HRGN");
        // SAFETY: `hwnd` 与 `rgn` 均有效；成功时由系统接管 `rgn` 所有权。
        if unsafe { SetWindowRgn(hwnd, Some(rgn), false) } == 0 {
            // SAFETY: `SetWindowRgn` 失败，手动释放未移交的 GDI 区域句柄。
            unsafe {
                let _ = DeleteObject(HGDIOBJ(rgn.0));
            }
            panic!("SetWindowRgn(Some(rgn)) must succeed");
        }
        assert_eq!(
            read_corner_pref().0,
            DWMWCP_DONOTROUND.0,
            "Transparent clipped state must switch DWM corner preference to DWMWCP_DONOTROUND"
        );

        // SAFETY: 清除测试窗口的 GDI 裁剪区域。
        unsafe {
            let _ = SetWindowRgn(hwnd, None, false);
        }
        let _ = set_window_backdrop(raw_hwnd, WindowBackdropMaterial::Tabbed);
        refresh_borderless_dwm_frame(raw_hwnd);

        assert_eq!(
            read_corner_pref().0,
            DWMWCP_ROUND.0,
            "exiting Transparent clipped state must restore explicit DWMWCP_ROUND"
        );
        assert_ne!(
            read_style() & WS_SYSMENU.0,
            0,
            "GWL_STYLE must still retain WS_SYSMENU after region roundtrip"
        );
    }

    #[test]
    fn resolve_first_show_dwm_action_enforces_zero_margins_for_software_rasterizer() {
        assert_eq!(
            resolve_first_show_dwm_action(true, false),
            FirstShowDwmAction::EnforceZeroMarginsAndCommit
        );
        assert_eq!(
            resolve_first_show_dwm_action(true, true),
            FirstShowDwmAction::EnforceZeroMarginsAndCommit
        );
        assert_eq!(
            resolve_first_show_dwm_action(false, true),
            FirstShowDwmAction::RestoreBackdrop
        );
        assert_eq!(
            resolve_first_show_dwm_action(false, false),
            FirstShowDwmAction::None
        );
    }

    #[test]
    fn commit_software_present_surface_rejects_null_hwnd() {
        assert!(!commit_software_present_surface(0));
    }

    #[test]
    fn resolve_dwm_margin_resync_triggers_only_on_dpi_change_and_restore_from_minimized() {
        const SIZE_RESTORED_RAW: u32 = 0;
        const SIZE_MINIMIZED_RAW: u32 = 1;
        const SIZE_MAXIMIZED_RAW: u32 = 2;

        assert_eq!(
            resolve_dwm_margin_resync(DwmMarginResyncTrigger::DpiChanged, true, false),
            Some((-1, -1, -1, -1))
        );
        assert_eq!(
            resolve_dwm_margin_resync(
                DwmMarginResyncTrigger::SizeEvent {
                    was_minimized: true,
                    size_type: SIZE_RESTORED_RAW,
                },
                true,
                false,
            ),
            Some((-1, -1, -1, -1))
        );
        assert_eq!(
            resolve_dwm_margin_resync(
                DwmMarginResyncTrigger::SizeEvent {
                    was_minimized: true,
                    size_type: SIZE_MAXIMIZED_RAW,
                },
                true,
                false,
            ),
            Some((-1, -1, -1, -1))
        );

        assert_eq!(
            resolve_dwm_margin_resync(
                DwmMarginResyncTrigger::SizeEvent {
                    was_minimized: false,
                    size_type: SIZE_RESTORED_RAW,
                },
                true,
                false,
            ),
            None
        );
        assert_eq!(
            resolve_dwm_margin_resync(
                DwmMarginResyncTrigger::SizeEvent {
                    was_minimized: false,
                    size_type: SIZE_MAXIMIZED_RAW,
                },
                true,
                false,
            ),
            None
        );
        assert_eq!(
            resolve_dwm_margin_resync(
                DwmMarginResyncTrigger::SizeEvent {
                    was_minimized: true,
                    size_type: SIZE_MINIMIZED_RAW,
                },
                true,
                false,
            ),
            None
        );

        assert_eq!(
            resolve_dwm_margin_resync(DwmMarginResyncTrigger::DpiChanged, false, false),
            None
        );
        assert_eq!(
            resolve_dwm_margin_resync(DwmMarginResyncTrigger::DpiChanged, true, true),
            None
        );
        assert_eq!(
            resolve_dwm_margin_resync(
                DwmMarginResyncTrigger::SizeEvent {
                    was_minimized: true,
                    size_type: SIZE_RESTORED_RAW,
                },
                true,
                true,
            ),
            None
        );
    }

    #[test]
    fn frame_hit_metrics_sanitizes_non_finite_and_zero_scale_factors() {
        let metrics = FrameHitMetrics::new();
        for invalid in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, 0.0, -1.5] {
            metrics.set_scale_factor(invalid);
            let scale = metrics.scale_factor();
            assert!(
                scale.is_finite() && scale > 0.0,
                "got {scale} for {invalid}"
            );
            assert!((scale - 1.0).abs() < 0.001);
        }

        let rect = Rect::new(100.0, 20.0, 46.0, 32.0);
        for (ui_scale, dpi_scale) in [
            (f32::NAN, 1.5),
            (1.5, f32::NAN),
            (f32::INFINITY, f32::INFINITY),
            (0.0, 0.0),
            (-2.0, f32::NEG_INFINITY),
        ] {
            let converted = FrameHitMetrics::ui_rect_to_frame_logical(rect, ui_scale, dpi_scale);
            assert!(converted.origin.x.is_finite());
            assert!(converted.origin.y.is_finite());
            assert!(converted.size.x.is_finite());
            assert!(converted.size.y.is_finite());
        }
    }

    #[cfg(windows)]
    #[test]
    fn resolve_dwm_margin_resync_matches_win32_size_constants() {
        use ::windows::Win32::UI::WindowsAndMessaging::{
            SIZE_MAXIMIZED, SIZE_MINIMIZED, SIZE_RESTORED,
        };

        assert_eq!(
            resolve_dwm_margin_resync(
                DwmMarginResyncTrigger::SizeEvent {
                    was_minimized: true,
                    size_type: SIZE_RESTORED,
                },
                true,
                false,
            ),
            Some((-1, -1, -1, -1))
        );
        assert_eq!(
            resolve_dwm_margin_resync(
                DwmMarginResyncTrigger::SizeEvent {
                    was_minimized: true,
                    size_type: SIZE_MAXIMIZED,
                },
                true,
                false,
            ),
            Some((-1, -1, -1, -1))
        );
        assert_eq!(
            resolve_dwm_margin_resync(
                DwmMarginResyncTrigger::SizeEvent {
                    was_minimized: true,
                    size_type: SIZE_MINIMIZED,
                },
                true,
                false,
            ),
            None
        );
        assert!(!win32::resync_dwm_glass_margins_if_needed(
            0,
            DwmMarginResyncTrigger::DpiChanged,
        ));
    }
}
