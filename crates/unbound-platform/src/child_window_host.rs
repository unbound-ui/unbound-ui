use std::sync::atomic::{AtomicU64, Ordering};

use crate::popup_host::{PopupHostEntry, PopupHostRegistry, PopupSyncAction, PopupWindowConfig};
use crate::window::{PlatformError, ScreenRect};
use crate::windows::WindowId;

pub mod child_window_style_bits {
    pub const WS_CHILD: u32 = 0x4000_0000;
    pub const WS_CLIPCHILDREN: u32 = 0x0200_0000;
    pub const WS_CLIPSIBLINGS: u32 = 0x0400_0000;
    pub const WS_VISIBLE: u32 = 0x1000_0000;
    pub const WS_EX_NOPARENTNOTIFY: u32 = 0x0000_0004;
    pub const SWP_NOSIZE: u32 = 0x0001;
    pub const SWP_NOMOVE: u32 = 0x0002;
    pub const SWP_NOZORDER: u32 = 0x0004;
    pub const SWP_NOACTIVATE: u32 = 0x0010;
    pub const SWP_FRAMECHANGED: u32 = 0x0020;
    pub const PARENT_STYLE_REFRESH_SWP_FLAGS: u32 =
        SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED;
}

#[must_use]
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) const fn resolve_parent_clip_children_style_update(current_style: u32) -> Option<u32> {
    if (current_style & child_window_style_bits::WS_CLIPCHILDREN) == 0 {
        Some(current_style | child_window_style_bits::WS_CLIPCHILDREN)
    } else {
        None
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ChildWindowId(pub u64);

static NEXT_CHILD_WINDOW_ID: AtomicU64 = AtomicU64::new(1);

impl ChildWindowId {
    #[must_use]
    pub fn next() -> Self {
        Self(NEXT_CHILD_WINDOW_ID.fetch_add(1, Ordering::Relaxed))
    }
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct ChildWindowRect {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

impl ChildWindowRect {
    #[must_use]
    pub const fn new(x: i32, y: i32, width: u32, height: u32) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    #[must_use]
    pub const fn empty() -> Self {
        Self {
            x: 0,
            y: 0,
            width: 0,
            height: 0,
        }
    }

    #[must_use]
    pub fn from_logical(x: f64, y: f64, width: f64, height: f64, scale_factor: f64) -> Self {
        logical_rect_to_physical(x, y, width, height, scale_factor)
    }

    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.width == 0 || self.height == 0
    }

    #[must_use]
    pub const fn to_screen_rect(&self, parent_client_origin: (i32, i32)) -> ScreenRect {
        ScreenRect::new(
            parent_client_origin.0.saturating_add(self.x),
            parent_client_origin.1.saturating_add(self.y),
            self.width,
            self.height,
        )
    }

    #[must_use]
    pub const fn intersects(&self, other: &Self) -> bool {
        if self.is_empty() || other.is_empty() {
            return false;
        }
        let a_left = self.x as i64;
        let a_top = self.y as i64;
        let a_right = a_left + self.width as i64;
        let a_bottom = a_top + self.height as i64;

        let b_left = other.x as i64;
        let b_top = other.y as i64;
        let b_right = b_left + other.width as i64;
        let b_bottom = b_top + other.height as i64;

        a_left < b_right && a_right > b_left && a_top < b_bottom && a_bottom > b_top
    }
}

#[must_use]
pub fn logical_rect_to_physical(
    x: f64,
    y: f64,
    width: f64,
    height: f64,
    scale_factor: f64,
) -> ChildWindowRect {
    let scale = if scale_factor.is_finite() && scale_factor > 0.0 {
        scale_factor
    } else {
        1.0
    };
    let px_x = if x.is_finite() {
        (x * scale)
            .round()
            .clamp(f64::from(i32::MIN), f64::from(i32::MAX)) as i32
    } else {
        0
    };
    let px_y = if y.is_finite() {
        (y * scale)
            .round()
            .clamp(f64::from(i32::MIN), f64::from(i32::MAX)) as i32
    } else {
        0
    };
    let px_w = if width.is_finite() && width > 0.0 {
        (width * scale).round().clamp(0.0, f64::from(u32::MAX)) as u32
    } else {
        0
    };
    let px_h = if height.is_finite() && height > 0.0 {
        (height * scale).round().clamp(0.0, f64::from(u32::MAX)) as u32
    } else {
        0
    };
    ChildWindowRect::new(px_x, px_y, px_w, px_h)
}

#[derive(Copy, Clone, Debug, Default, PartialEq)]
pub struct SafeAreaInsets {
    pub top: f64,
    pub right: f64,
    pub bottom: f64,
    pub left: f64,
    pub is_physical: bool,
}

impl SafeAreaInsets {
    #[must_use]
    pub const fn logical(top: f64, right: f64, bottom: f64, left: f64) -> Self {
        Self {
            top,
            right,
            bottom,
            left,
            is_physical: false,
        }
    }

    #[must_use]
    pub const fn physical(top: u32, right: u32, bottom: u32, left: u32) -> Self {
        Self {
            top: top as f64,
            right: right as f64,
            bottom: bottom as f64,
            left: left as f64,
            is_physical: true,
        }
    }

    #[must_use]
    pub fn resolve_safe_area(
        &self,
        parent_width: u32,
        parent_height: u32,
        scale_factor: f64,
    ) -> ChildWindowRect {
        if parent_width == 0 || parent_height == 0 {
            return ChildWindowRect::empty();
        }
        let scale = if self.is_physical {
            1.0
        } else if scale_factor.is_finite() && scale_factor > 0.0 {
            scale_factor
        } else {
            1.0
        };

        let to_px = |v: f64| -> i64 {
            if v.is_finite() && v > 0.0 {
                (v * scale).round().clamp(0.0, f64::from(u32::MAX)) as i64
            } else {
                0
            }
        };

        let left = to_px(self.left);
        let top = to_px(self.top);
        let right = to_px(self.right);
        let bottom = to_px(self.bottom);

        let pw = i64::from(parent_width);
        let ph = i64::from(parent_height);

        let x0 = left.min(pw);
        let y0 = top.min(ph);
        let x1 = (pw - right).max(x0);
        let y1 = (ph - bottom).max(y0);

        let width = (x1 - x0).clamp(0, i64::from(u32::MAX)) as u32;
        let height = (y1 - y0).clamp(0, i64::from(u32::MAX)) as u32;
        if width == 0 || height == 0 {
            return ChildWindowRect::empty();
        }

        ChildWindowRect::new(
            x0.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32,
            y0.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32,
            width,
            height,
        )
    }
}

#[must_use]
pub fn clip_rect_to_safe_area(
    desired: ChildWindowRect,
    safe_area: ChildWindowRect,
) -> ChildWindowRect {
    if desired.is_empty() || safe_area.is_empty() {
        return ChildWindowRect::empty();
    }

    let d_left = i64::from(desired.x);
    let d_top = i64::from(desired.y);
    let d_right = d_left + i64::from(desired.width);
    let d_bottom = d_top + i64::from(desired.height);

    let s_left = i64::from(safe_area.x);
    let s_top = i64::from(safe_area.y);
    let s_right = s_left + i64::from(safe_area.width);
    let s_bottom = s_top + i64::from(safe_area.height);

    let left = d_left.max(s_left);
    let top = d_top.max(s_top);
    let right = d_right.min(s_right);
    let bottom = d_bottom.min(s_bottom);

    if right <= left || bottom <= top {
        return ChildWindowRect::empty();
    }

    ChildWindowRect::new(
        left.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32,
        top.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32,
        (right - left).clamp(0, i64::from(u32::MAX)) as u32,
        (bottom - top).clamp(0, i64::from(u32::MAX)) as u32,
    )
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum ChildAirspacePolicy {
    #[default]
    FloatPopupTopmost,
    SuspendChildOnOverlap,
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub struct ChildWindowConfig {
    pub parent_window: WindowId,
    pub parent_hwnd: isize,
    pub parent_width: u32,
    pub parent_height: u32,
    pub scale_factor: f64,
    pub safe_area_insets: SafeAreaInsets,
    pub desired_rect: ChildWindowRect,
    pub visible: bool,
    pub airspace_policy: ChildAirspacePolicy,
}

impl ChildWindowConfig {
    #[must_use]
    pub const fn new(
        parent_window: WindowId,
        parent_hwnd: isize,
        parent_width: u32,
        parent_height: u32,
        desired_rect: ChildWindowRect,
    ) -> Self {
        Self {
            parent_window,
            parent_hwnd,
            parent_width,
            parent_height,
            scale_factor: 1.0,
            safe_area_insets: SafeAreaInsets::physical(0, 0, 0, 0),
            desired_rect,
            visible: true,
            airspace_policy: ChildAirspacePolicy::FloatPopupTopmost,
        }
    }

    #[must_use]
    pub const fn with_scale_factor(mut self, scale_factor: f64) -> Self {
        self.scale_factor = scale_factor;
        self
    }

    #[must_use]
    pub const fn with_safe_area_insets(mut self, insets: SafeAreaInsets) -> Self {
        self.safe_area_insets = insets;
        self
    }

    #[must_use]
    pub const fn with_visible(mut self, visible: bool) -> Self {
        self.visible = visible;
        self
    }

    #[must_use]
    pub const fn with_airspace_policy(mut self, policy: ChildAirspacePolicy) -> Self {
        self.airspace_policy = policy;
        self
    }

    #[must_use]
    pub const fn win32_style_bits(&self, initially_visible: bool) -> u32 {
        let mut bits = child_window_style_bits::WS_CHILD
            | child_window_style_bits::WS_CLIPCHILDREN
            | child_window_style_bits::WS_CLIPSIBLINGS;
        if initially_visible {
            bits |= child_window_style_bits::WS_VISIBLE;
        }
        bits
    }

    #[must_use]
    pub const fn win32_ex_style_bits(&self) -> u32 {
        child_window_style_bits::WS_EX_NOPARENTNOTIFY
    }
}

pub trait ChildWindowOps {
    fn create_child(
        &mut self,
        parent_hwnd: isize,
        rect: ChildWindowRect,
        visible: bool,
        style_bits: u32,
        ex_style_bits: u32,
    ) -> Result<isize, PlatformError>;

    fn set_bounds(&mut self, child_hwnd: isize, rect: ChildWindowRect);

    fn set_visible(&mut self, child_hwnd: isize, visible: bool);

    fn destroy_child(&mut self, child_hwnd: isize);

    fn restore_parent_focus(&mut self, parent_hwnd: isize);
}

#[derive(Debug, Default)]
pub struct PlatformChildWindowOps {
    #[cfg(not(windows))]
    next_fake_hwnd: isize,
}

impl PlatformChildWindowOps {
    #[must_use]
    pub const fn new() -> Self {
        Self {
            #[cfg(not(windows))]
            next_fake_hwnd: 0x1000,
        }
    }
}

#[cfg(not(windows))]
impl ChildWindowOps for PlatformChildWindowOps {
    fn create_child(
        &mut self,
        _parent_hwnd: isize,
        _rect: ChildWindowRect,
        _visible: bool,
        _style_bits: u32,
        _ex_style_bits: u32,
    ) -> Result<isize, PlatformError> {
        let handle = self.next_fake_hwnd;
        self.next_fake_hwnd = self.next_fake_hwnd.saturating_add(1);
        Ok(handle)
    }

    fn set_bounds(&mut self, _child_hwnd: isize, _rect: ChildWindowRect) {}

    fn set_visible(&mut self, _child_hwnd: isize, _visible: bool) {}

    fn destroy_child(&mut self, _child_hwnd: isize) {}

    fn restore_parent_focus(&mut self, _parent_hwnd: isize) {}
}

#[cfg(windows)]
mod win32_child {
    use core::ffi::c_void;
    use std::sync::OnceLock;

    use ::windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, WPARAM};
    use ::windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use ::windows::Win32::UI::Input::KeyboardAndMouse::{GetFocus, SetFocus};
    use ::windows::Win32::UI::WindowsAndMessaging::{
        CS_DBLCLKS, CreateWindowExW, DefWindowProcW, DestroyWindow, GWL_STYLE, GetWindowLongPtrW,
        HWND_TOPMOST, IsChild, IsWindow, RegisterClassExW, SW_HIDE, SW_SHOWNOACTIVATE,
        SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SetWindowLongPtrW,
        SetWindowPos, ShowWindow, WINDOW_EX_STYLE, WINDOW_STYLE, WNDCLASSEXW,
    };
    use ::windows::core::w;

    use super::{ChildWindowOps, ChildWindowRect, PlatformChildWindowOps};
    use crate::window::PlatformError;

    const CHILD_CLASS_NAME: ::windows::core::PCWSTR = w!("UnboundChildWindowHost");
    static CLASS_REGISTERED: OnceLock<bool> = OnceLock::new();

    unsafe extern "system" fn child_host_wnd_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        crate::crash_guard::guard_ffi_callback(
            "child_host_wnd_proc",
            || format!("hwnd=0x{:X} msg=0x{msg:04X}", hwnd.0 as usize),
            || {
                // SAFETY: 纯透传给系统默认窗口过程，供嵌入其中的 WebView2 / DirectComposition 子树接管输入与 IME。
                unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
            },
            || LRESULT(0),
        )
    }

    fn ensure_child_class_registered() -> Result<HINSTANCE, PlatformError> {
        // SAFETY: 传入 `None` 获取当前进程主模块句柄，属标准 Win32 调用。
        let hmodule = unsafe { GetModuleHandleW(None) }.map_err(|err| {
            PlatformError::Window(format!(
                "GetModuleHandleW failed for child window host: {err}"
            ))
        })?;
        let hinstance = HINSTANCE(hmodule.0);

        CLASS_REGISTERED.get_or_init(|| {
            let wc = WNDCLASSEXW {
                cbSize: core::mem::size_of::<WNDCLASSEXW>() as u32,
                style: CS_DBLCLKS,
                lpfnWndProc: Some(child_host_wnd_proc),
                hInstance: hinstance,
                lpszClassName: CHILD_CLASS_NAME,
                ..WNDCLASSEXW::default()
            };
            // SAFETY: 窗口类结构体已正确填写 `cbSize` 与静态类名，重复注册亦安全无副作用。
            let _ = unsafe { RegisterClassExW(&wc) };
            true
        });

        Ok(hinstance)
    }

    const _: () = assert!(
        (SWP_NOMOVE.0 | SWP_NOSIZE.0 | SWP_NOZORDER.0 | SWP_NOACTIVATE.0 | SWP_FRAMECHANGED.0)
            == super::child_window_style_bits::PARENT_STYLE_REFRESH_SWP_FLAGS
    );

    fn ensure_parent_clip_children(parent_hwnd: HWND) {
        // SAFETY: 仅在父窗口句柄有效时读写其基础样式位，补加 `WS_CLIPCHILDREN` 后立即通过
        // `SetWindowPos(..., SWP_FRAMECHANGED)` 刷新 Win32 样式缓存。
        unsafe {
            if !IsWindow(Some(parent_hwnd)).as_bool() {
                return;
            }
            let style = GetWindowLongPtrW(parent_hwnd, GWL_STYLE) as u32;
            if let Some(updated_style) = super::resolve_parent_clip_children_style_update(style) {
                let _ = SetWindowLongPtrW(parent_hwnd, GWL_STYLE, updated_style as isize);
                let _ = SetWindowPos(
                    parent_hwnd,
                    None,
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
                );
            }
        }
    }

    impl ChildWindowOps for PlatformChildWindowOps {
        fn create_child(
            &mut self,
            parent_hwnd: isize,
            rect: ChildWindowRect,
            visible: bool,
            style_bits: u32,
            ex_style_bits: u32,
        ) -> Result<isize, PlatformError> {
            if parent_hwnd == 0 {
                return Err(PlatformError::Window(
                    "parent_hwnd must be non-zero to create Win32 child window".to_owned(),
                ));
            }
            let hinstance = ensure_child_class_registered()?;
            let parent = HWND(parent_hwnd as *mut c_void);
            ensure_parent_clip_children(parent);

            let width = rect.width.min(i32::MAX as u32) as i32;
            let height = rect.height.min(i32::MAX as u32) as i32;

            // SAFETY: 父窗口句柄非空，窗口类已注册，样式位含 `WS_CHILD`，创建失败会安全返回 `Err`。
            let hwnd = unsafe {
                CreateWindowExW(
                    WINDOW_EX_STYLE(ex_style_bits),
                    CHILD_CLASS_NAME,
                    w!(""),
                    WINDOW_STYLE(style_bits),
                    rect.x,
                    rect.y,
                    width,
                    height,
                    Some(parent),
                    None,
                    Some(hinstance),
                    None,
                )
            }
            .map_err(|err| {
                PlatformError::Window(format!("CreateWindowExW child host failed: {err}"))
            })?;

            // SAFETY: 刚创建的子窗口句柄有效，按可见性立即同步显隐且不抢占前台焦点。
            unsafe {
                let _ = ShowWindow(hwnd, if visible { SW_SHOWNOACTIVATE } else { SW_HIDE });
            }

            Ok(hwnd.0 as isize)
        }

        fn set_bounds(&mut self, child_hwnd: isize, rect: ChildWindowRect) {
            if child_hwnd == 0 {
                return;
            }
            let hwnd = HWND(child_hwnd as *mut c_void);
            // SAFETY: 仅在句柄有效时更新客户区坐标与尺寸，保持原有 Z 序且不抢占焦点。
            unsafe {
                if !IsWindow(Some(hwnd)).as_bool() {
                    return;
                }
                let _ = SetWindowPos(
                    hwnd,
                    None,
                    rect.x,
                    rect.y,
                    rect.width.min(i32::MAX as u32) as i32,
                    rect.height.min(i32::MAX as u32) as i32,
                    SWP_NOZORDER | SWP_NOACTIVATE,
                );
            }
        }

        fn set_visible(&mut self, child_hwnd: isize, visible: bool) {
            if child_hwnd == 0 {
                return;
            }
            let hwnd = HWND(child_hwnd as *mut c_void);
            // SAFETY: 仅在句柄有效时调用 `ShowWindow`，隐藏立即生效，显示不抢占焦点。
            unsafe {
                if !IsWindow(Some(hwnd)).as_bool() {
                    return;
                }
                let _ = ShowWindow(hwnd, if visible { SW_SHOWNOACTIVATE } else { SW_HIDE });
            }
        }

        fn destroy_child(&mut self, child_hwnd: isize) {
            if child_hwnd == 0 {
                return;
            }
            let hwnd = HWND(child_hwnd as *mut c_void);
            // SAFETY: 仅在窗口仍存在时调用 `DestroyWindow`，幂等安全释放系统句柄。
            unsafe {
                if IsWindow(Some(hwnd)).as_bool() {
                    let _ = DestroyWindow(hwnd);
                }
            }
        }

        fn restore_parent_focus(&mut self, parent_hwnd: isize) {
            if parent_hwnd == 0 {
                return;
            }
            let parent = HWND(parent_hwnd as *mut c_void);
            // SAFETY: 仅当父窗口有效且当前焦点缺失或仍处于父窗口子孙树内时归还焦点。
            unsafe {
                if !IsWindow(Some(parent)).as_bool() {
                    return;
                }
                let focused = GetFocus();
                if focused.0.is_null() || IsChild(parent, focused).as_bool() {
                    let _ = SetFocus(Some(parent));
                }
            }
        }
    }

    pub fn raise_native_popup_topmost(popup_hwnd: isize) {
        if popup_hwnd == 0 {
            return;
        }
        let hwnd = HWND(popup_hwnd as *mut c_void);
        // SAFETY: 仅在句柄有效时通过 `SetWindowPos(HWND_TOPMOST)` 提升 Z 序，不移动尺寸且不激活。
        unsafe {
            if IsWindow(Some(hwnd)).as_bool() {
                let _ = SetWindowPos(
                    hwnd,
                    Some(HWND_TOPMOST),
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                );
            }
        }
    }
}

pub fn raise_native_popup_topmost(popup_hwnd: isize) {
    #[cfg(windows)]
    {
        win32_child::raise_native_popup_topmost(popup_hwnd);
    }
    #[cfg(not(windows))]
    {
        let _ = popup_hwnd;
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum MockChildWindowEvent {
    Created {
        hwnd: isize,
        parent_hwnd: isize,
        rect: ChildWindowRect,
        visible: bool,
        style_bits: u32,
        ex_style_bits: u32,
    },
    BoundsUpdated {
        hwnd: isize,
        rect: ChildWindowRect,
    },
    VisibilityChanged {
        hwnd: isize,
        visible: bool,
    },
    Destroyed {
        hwnd: isize,
    },
    ParentFocusRestored {
        parent_hwnd: isize,
    },
}

#[derive(Clone, Debug)]
pub struct MockChildWindowOps {
    next_hwnd: isize,
    live_handles: Vec<isize>,
    events: Vec<MockChildWindowEvent>,
}

impl Default for MockChildWindowOps {
    fn default() -> Self {
        Self::new()
    }
}

impl MockChildWindowOps {
    #[must_use]
    pub const fn new() -> Self {
        Self {
            next_hwnd: 0x2000,
            live_handles: Vec::new(),
            events: Vec::new(),
        }
    }

    #[must_use]
    pub fn live_handle_count(&self) -> usize {
        self.live_handles.len()
    }

    #[must_use]
    pub fn live_handles(&self) -> &[isize] {
        &self.live_handles
    }

    #[must_use]
    pub fn events(&self) -> &[MockChildWindowEvent] {
        &self.events
    }
}

impl ChildWindowOps for MockChildWindowOps {
    fn create_child(
        &mut self,
        parent_hwnd: isize,
        rect: ChildWindowRect,
        visible: bool,
        style_bits: u32,
        ex_style_bits: u32,
    ) -> Result<isize, PlatformError> {
        let hwnd = self.next_hwnd;
        self.next_hwnd = self.next_hwnd.saturating_add(1);
        self.live_handles.push(hwnd);
        self.events.push(MockChildWindowEvent::Created {
            hwnd,
            parent_hwnd,
            rect,
            visible,
            style_bits,
            ex_style_bits,
        });
        Ok(hwnd)
    }

    fn set_bounds(&mut self, child_hwnd: isize, rect: ChildWindowRect) {
        self.events.push(MockChildWindowEvent::BoundsUpdated {
            hwnd: child_hwnd,
            rect,
        });
    }

    fn set_visible(&mut self, child_hwnd: isize, visible: bool) {
        self.events.push(MockChildWindowEvent::VisibilityChanged {
            hwnd: child_hwnd,
            visible,
        });
    }

    fn destroy_child(&mut self, child_hwnd: isize) {
        if let Some(pos) = self.live_handles.iter().position(|&h| h == child_hwnd) {
            self.live_handles.remove(pos);
            self.events
                .push(MockChildWindowEvent::Destroyed { hwnd: child_hwnd });
        }
    }

    fn restore_parent_focus(&mut self, parent_hwnd: isize) {
        self.events
            .push(MockChildWindowEvent::ParentFocusRestored { parent_hwnd });
    }
}

#[derive(Clone, Debug, Default)]
pub struct SharedMockChildWindowOps {
    inner: std::rc::Rc<std::cell::RefCell<MockChildWindowOps>>,
}

impl SharedMockChildWindowOps {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    #[must_use]
    pub fn live_handle_count(&self) -> usize {
        self.inner.borrow().live_handle_count()
    }

    #[must_use]
    pub fn snapshot_events(&self) -> Vec<MockChildWindowEvent> {
        self.inner.borrow().events().to_vec()
    }
}

impl ChildWindowOps for SharedMockChildWindowOps {
    fn create_child(
        &mut self,
        parent_hwnd: isize,
        rect: ChildWindowRect,
        visible: bool,
        style_bits: u32,
        ex_style_bits: u32,
    ) -> Result<isize, PlatformError> {
        self.inner
            .borrow_mut()
            .create_child(parent_hwnd, rect, visible, style_bits, ex_style_bits)
    }

    fn set_bounds(&mut self, child_hwnd: isize, rect: ChildWindowRect) {
        self.inner.borrow_mut().set_bounds(child_hwnd, rect);
    }

    fn set_visible(&mut self, child_hwnd: isize, visible: bool) {
        self.inner.borrow_mut().set_visible(child_hwnd, visible);
    }

    fn destroy_child(&mut self, child_hwnd: isize) {
        self.inner.borrow_mut().destroy_child(child_hwnd);
    }

    fn restore_parent_focus(&mut self, parent_hwnd: isize) {
        self.inner.borrow_mut().restore_parent_focus(parent_hwnd);
    }
}

#[derive(Debug)]
pub struct ChildWindowHost<O: ChildWindowOps = PlatformChildWindowOps> {
    id: ChildWindowId,
    parent_window: WindowId,
    parent_hwnd: isize,
    child_hwnd: isize,
    parent_size: (u32, u32),
    scale_factor: f64,
    safe_area_insets: SafeAreaInsets,
    desired_rect: ChildWindowRect,
    safe_area_rect: ChildWindowRect,
    clipped_rect: ChildWindowRect,
    requested_visible: bool,
    airspace_suppressed: bool,
    effective_visible: bool,
    airspace_policy: ChildAirspacePolicy,
    destroyed: bool,
    ops: O,
}

impl ChildWindowHost<PlatformChildWindowOps> {
    pub fn create(config: ChildWindowConfig) -> Result<Self, PlatformError> {
        Self::create_with_ops(config, PlatformChildWindowOps::new())
    }
}

impl<O: ChildWindowOps> ChildWindowHost<O> {
    pub fn create_with_ops(config: ChildWindowConfig, mut ops: O) -> Result<Self, PlatformError> {
        let scale_factor = if config.scale_factor.is_finite() && config.scale_factor > 0.0 {
            config.scale_factor
        } else {
            1.0
        };
        let safe_area_rect = config.safe_area_insets.resolve_safe_area(
            config.parent_width,
            config.parent_height,
            scale_factor,
        );
        let clipped_rect = clip_rect_to_safe_area(config.desired_rect, safe_area_rect);
        let effective_visible = config.visible && !clipped_rect.is_empty();
        let style_bits = config.win32_style_bits(effective_visible);
        let ex_style_bits = config.win32_ex_style_bits();

        let child_hwnd = ops.create_child(
            config.parent_hwnd,
            clipped_rect,
            effective_visible,
            style_bits,
            ex_style_bits,
        )?;

        Ok(Self {
            id: ChildWindowId::next(),
            parent_window: config.parent_window,
            parent_hwnd: config.parent_hwnd,
            child_hwnd,
            parent_size: (config.parent_width, config.parent_height),
            scale_factor,
            safe_area_insets: config.safe_area_insets,
            desired_rect: config.desired_rect,
            safe_area_rect,
            clipped_rect,
            requested_visible: config.visible,
            airspace_suppressed: false,
            effective_visible,
            airspace_policy: config.airspace_policy,
            destroyed: false,
            ops,
        })
    }

    #[must_use]
    pub const fn id(&self) -> ChildWindowId {
        self.id
    }

    #[must_use]
    pub const fn parent_window(&self) -> WindowId {
        self.parent_window
    }

    #[must_use]
    pub const fn parent_hwnd(&self) -> isize {
        self.parent_hwnd
    }

    #[must_use]
    pub const fn hwnd(&self) -> Option<isize> {
        if self.destroyed || self.child_hwnd == 0 {
            None
        } else {
            Some(self.child_hwnd)
        }
    }

    #[must_use]
    pub const fn is_destroyed(&self) -> bool {
        self.destroyed
    }

    #[must_use]
    pub const fn is_requested_visible(&self) -> bool {
        self.requested_visible
    }

    #[must_use]
    pub const fn is_airspace_suppressed(&self) -> bool {
        self.airspace_suppressed
    }

    #[must_use]
    pub const fn is_visible(&self) -> bool {
        !self.destroyed && self.effective_visible
    }

    #[must_use]
    pub const fn parent_size(&self) -> (u32, u32) {
        self.parent_size
    }

    #[must_use]
    pub const fn scale_factor(&self) -> f64 {
        self.scale_factor
    }

    #[must_use]
    pub const fn desired_rect(&self) -> ChildWindowRect {
        self.desired_rect
    }

    #[must_use]
    pub const fn safe_area_rect(&self) -> ChildWindowRect {
        self.safe_area_rect
    }

    #[must_use]
    pub const fn clipped_rect(&self) -> ChildWindowRect {
        self.clipped_rect
    }

    #[must_use]
    pub const fn airspace_policy(&self) -> ChildAirspacePolicy {
        self.airspace_policy
    }

    #[must_use]
    pub const fn screen_rect(&self, parent_client_origin: (i32, i32)) -> ScreenRect {
        self.clipped_rect.to_screen_rect(parent_client_origin)
    }

    #[must_use]
    pub const fn ops(&self) -> &O {
        &self.ops
    }

    pub fn set_desired_rect(&mut self, desired_rect: ChildWindowRect) {
        if self.destroyed {
            return;
        }
        self.desired_rect = desired_rect;
        self.recompute_layout_and_sync();
    }

    pub fn set_desired_logical_rect(&mut self, x: f64, y: f64, width: f64, height: f64) {
        let physical = logical_rect_to_physical(x, y, width, height, self.scale_factor);
        self.set_desired_rect(physical);
    }

    pub fn set_safe_area_insets(&mut self, insets: SafeAreaInsets) {
        if self.destroyed {
            return;
        }
        self.safe_area_insets = insets;
        self.recompute_layout_and_sync();
    }

    pub fn on_parent_resized(&mut self, parent_width: u32, parent_height: u32, scale_factor: f64) {
        if self.destroyed {
            return;
        }
        self.parent_size = (parent_width, parent_height);
        if scale_factor.is_finite() && scale_factor > 0.0 {
            self.scale_factor = scale_factor;
        }
        self.recompute_layout_and_sync();
    }

    pub fn set_visible(&mut self, visible: bool) {
        if self.destroyed {
            return;
        }
        self.requested_visible = visible;
        self.sync_effective_visibility();
    }

    pub fn set_airspace_suppressed(&mut self, suppressed: bool) {
        if self.destroyed {
            return;
        }
        self.airspace_suppressed = suppressed;
        self.sync_effective_visibility();
    }

    pub fn restore_parent_focus(&mut self) {
        if !self.destroyed {
            self.ops.restore_parent_focus(self.parent_hwnd);
        }
    }

    pub fn destroy(&mut self) {
        if self.destroyed {
            return;
        }
        let hwnd = self.child_hwnd;
        let was_visible = self.effective_visible;
        self.destroyed = true;
        self.effective_visible = false;
        self.requested_visible = false;
        self.child_hwnd = 0;
        if hwnd != 0 {
            if was_visible {
                self.ops.set_visible(hwnd, false);
            }
            self.ops.destroy_child(hwnd);
        }
    }

    fn recompute_layout_and_sync(&mut self) {
        let new_safe_area = self.safe_area_insets.resolve_safe_area(
            self.parent_size.0,
            self.parent_size.1,
            self.scale_factor,
        );
        let new_clipped = clip_rect_to_safe_area(self.desired_rect, new_safe_area);
        self.safe_area_rect = new_safe_area;

        if new_clipped != self.clipped_rect {
            self.clipped_rect = new_clipped;
            if !new_clipped.is_empty() && self.child_hwnd != 0 {
                self.ops.set_bounds(self.child_hwnd, new_clipped);
            }
        }
        self.sync_effective_visibility();
    }

    fn sync_effective_visibility(&mut self) {
        let next_visible =
            self.requested_visible && !self.airspace_suppressed && !self.clipped_rect.is_empty();
        if next_visible != self.effective_visible {
            self.effective_visible = next_visible;
            if self.child_hwnd != 0 {
                self.ops.set_visible(self.child_hwnd, next_visible);
            }
        }
    }
}

impl<O: ChildWindowOps> Drop for ChildWindowHost<O> {
    fn drop(&mut self) {
        self.destroy();
    }
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum FocusOwner {
    #[default]
    Parent,
    Child(ChildWindowId),
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum MainWindowMessageKind {
    KeyInput,
    CharInput,
    Ime,
    Other,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum MessageDisposition {
    HandleInParent,
    YieldToChild,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct FocusYieldTransition {
    pub previous: FocusOwner,
    pub current: FocusOwner,
    pub should_restore_parent_focus: bool,
}

impl FocusYieldTransition {
    #[must_use]
    pub const fn changed(&self) -> bool {
        !matches!(
            (self.previous, self.current),
            (FocusOwner::Parent, FocusOwner::Parent)
        ) && match (self.previous, self.current) {
            (FocusOwner::Child(a), FocusOwner::Child(b)) => a.0 != b.0,
            _ => true,
        }
    }
}

#[must_use]
pub const fn is_win32_ime_message(msg: u32) -> bool {
    matches!(
        msg,
        0x010D..=0x010F | 0x0281..=0x0286 | 0x0288 | 0x0290..=0x0291
    )
}

#[must_use]
pub const fn is_win32_keyboard_message(msg: u32) -> bool {
    matches!(msg, 0x0100..=0x0107)
}

#[must_use]
pub const fn classify_win32_message_kind(msg: u32) -> MainWindowMessageKind {
    if is_win32_ime_message(msg) {
        MainWindowMessageKind::Ime
    } else if matches!(msg, 0x0100 | 0x0101 | 0x0104 | 0x0105) {
        MainWindowMessageKind::KeyInput
    } else if matches!(msg, 0x0102 | 0x0103 | 0x0106 | 0x0107) {
        MainWindowMessageKind::CharInput
    } else {
        MainWindowMessageKind::Other
    }
}

#[must_use]
pub const fn should_yield_parent_message_to_child(child_focus_yielded: bool, msg: u32) -> bool {
    child_focus_yielded && (is_win32_keyboard_message(msg) || is_win32_ime_message(msg))
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct ChildFocusYieldState {
    owner: FocusOwner,
}

impl ChildFocusYieldState {
    #[must_use]
    pub const fn new() -> Self {
        Self {
            owner: FocusOwner::Parent,
        }
    }

    #[must_use]
    pub const fn owner(&self) -> FocusOwner {
        self.owner
    }

    #[must_use]
    pub const fn is_yielded_to_child(&self) -> bool {
        matches!(self.owner, FocusOwner::Child(_))
    }

    #[must_use]
    pub const fn focused_child(&self) -> Option<ChildWindowId> {
        match self.owner {
            FocusOwner::Child(id) => Some(id),
            FocusOwner::Parent => None,
        }
    }

    pub fn on_child_focus_gained(&mut self, child_id: ChildWindowId) -> FocusYieldTransition {
        let previous = self.owner;
        self.owner = FocusOwner::Child(child_id);
        FocusYieldTransition {
            previous,
            current: self.owner,
            should_restore_parent_focus: false,
        }
    }

    pub fn on_child_focus_lost(&mut self, child_id: ChildWindowId) -> FocusYieldTransition {
        let previous = self.owner;
        if self.owner == FocusOwner::Child(child_id) {
            self.owner = FocusOwner::Parent;
        }
        FocusYieldTransition {
            previous,
            current: self.owner,
            should_restore_parent_focus: false,
        }
    }

    pub fn on_parent_focus_gained(&mut self) -> FocusYieldTransition {
        let previous = self.owner;
        self.owner = FocusOwner::Parent;
        FocusYieldTransition {
            previous,
            current: self.owner,
            should_restore_parent_focus: false,
        }
    }

    pub fn on_child_hidden_or_destroyed(
        &mut self,
        child_id: ChildWindowId,
    ) -> FocusYieldTransition {
        let previous = self.owner;
        let should_restore = if self.owner == FocusOwner::Child(child_id) {
            self.owner = FocusOwner::Parent;
            true
        } else {
            false
        };
        FocusYieldTransition {
            previous,
            current: self.owner,
            should_restore_parent_focus: should_restore,
        }
    }

    #[must_use]
    pub const fn classify_parent_message(&self, kind: MainWindowMessageKind) -> MessageDisposition {
        match (self.owner, kind) {
            (
                FocusOwner::Child(_),
                MainWindowMessageKind::KeyInput
                | MainWindowMessageKind::CharInput
                | MainWindowMessageKind::Ime,
            ) => MessageDisposition::YieldToChild,
            _ => MessageDisposition::HandleInParent,
        }
    }

    #[must_use]
    pub const fn classify_win32_message(&self, msg: u32) -> MessageDisposition {
        self.classify_parent_message(classify_win32_message_kind(msg))
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct ActiveChildSnapshot {
    pub id: ChildWindowId,
    pub parent_window: WindowId,
    pub screen_rect: ScreenRect,
    pub active_or_suspended: bool,
    pub policy: ChildAirspacePolicy,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum AirspaceSyncAction {
    RaisePopupTopmost { popup_id: u64, window_id: WindowId },
    SuspendChild { child_id: ChildWindowId },
    ResumeChild { child_id: ChildWindowId },
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AirspaceCoordinationPlan {
    pub elevated_popups: Vec<PopupHostEntry>,
    pub actions: Vec<AirspaceSyncAction>,
}

#[derive(Copy, Clone, Debug, Default)]
pub struct ChildAirspaceCoordinator;

impl ChildAirspaceCoordinator {
    pub fn sync_popup_with_children(
        registry: &mut PopupHostRegistry,
        popup_id: u64,
        config: PopupWindowConfig,
        owner_has_active_child: bool,
    ) -> Option<PopupSyncAction> {
        registry.sync_popup_above_child_windows(popup_id, config, owner_has_active_child)
    }

    #[must_use]
    pub fn plan_for_owner(
        registry: &PopupHostRegistry,
        owner: WindowId,
        children: &[ActiveChildSnapshot],
    ) -> AirspaceCoordinationPlan {
        let mut plan = AirspaceCoordinationPlan::default();
        let owner_children: Vec<&ActiveChildSnapshot> = children
            .iter()
            .filter(|c| {
                c.parent_window == owner && c.active_or_suspended && !c.screen_rect.is_empty()
            })
            .collect();

        if owner_children.is_empty() {
            for child in children.iter().filter(|c| c.parent_window == owner) {
                if !child.active_or_suspended {
                    plan.actions
                        .push(AirspaceSyncAction::ResumeChild { child_id: child.id });
                }
            }
            return plan;
        }

        let owner_popups: Vec<PopupHostEntry> = registry.active_for_owner(owner).copied().collect();
        for popup in &owner_popups {
            plan.elevated_popups.push(*popup);
            plan.actions.push(AirspaceSyncAction::RaisePopupTopmost {
                popup_id: popup.id,
                window_id: popup.window_id,
            });
        }

        for child in owner_children {
            let has_overlap = !registry
                .popups_overlapping_rect(owner, child.screen_rect)
                .is_empty();
            match child.policy {
                ChildAirspacePolicy::FloatPopupTopmost => {
                    plan.actions
                        .push(AirspaceSyncAction::ResumeChild { child_id: child.id });
                }
                ChildAirspacePolicy::SuspendChildOnOverlap => {
                    if has_overlap {
                        plan.actions
                            .push(AirspaceSyncAction::SuspendChild { child_id: child.id });
                    } else {
                        plan.actions
                            .push(AirspaceSyncAction::ResumeChild { child_id: child.id });
                    }
                }
            }
        }

        plan
    }

    pub fn apply_to_host<O: ChildWindowOps>(
        host: &mut ChildWindowHost<O>,
        plan: &AirspaceCoordinationPlan,
    ) {
        let host_id = host.id();
        for action in &plan.actions {
            match *action {
                AirspaceSyncAction::SuspendChild { child_id } if child_id == host_id => {
                    host.set_airspace_suppressed(true);
                }
                AirspaceSyncAction::ResumeChild { child_id } if child_id == host_id => {
                    host.set_airspace_suppressed(false);
                }
                _ => {}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn safe_area_insets_clip_desired_rect_and_scale_with_dpi() {
        let insets = SafeAreaInsets::logical(40.0, 48.0, 56.0, 0.0);
        let safe = insets.resolve_safe_area(1920, 1080, 1.5);
        assert_eq!(safe, ChildWindowRect::new(0, 60, 1848, 936));

        let full = ChildWindowRect::new(0, 0, 1920, 1080);
        assert_eq!(clip_rect_to_safe_area(full, safe), safe);

        let in_title_bar = ChildWindowRect::new(100, 0, 400, 50);
        assert_eq!(
            clip_rect_to_safe_area(in_title_bar, safe),
            ChildWindowRect::empty()
        );
    }

    #[test]
    fn child_window_host_lifecycle_hide_resize_and_drop_zero_leak() {
        let shared = SharedMockChildWindowOps::new();
        let cfg = ChildWindowConfig::new(
            WindowId(1),
            0x100,
            1280,
            720,
            ChildWindowRect::new(0, 0, 1280, 720),
        )
        .with_safe_area_insets(SafeAreaInsets::physical(44, 64, 48, 0));

        {
            let mut host =
                ChildWindowHost::create_with_ops(cfg, shared.clone()).expect("create child host");
            assert_eq!(shared.live_handle_count(), 1);
            assert!(host.is_visible());
            assert_eq!(host.clipped_rect(), ChildWindowRect::new(0, 44, 1216, 628));

            host.set_visible(false);
            assert!(!host.is_visible());

            host.set_visible(true);
            assert!(host.is_visible());
            host.on_parent_resized(800, 600, 1.0);
            assert_eq!(host.clipped_rect(), ChildWindowRect::new(0, 44, 736, 508));

            host.on_parent_resized(40, 40, 1.0);
            assert!(host.clipped_rect().is_empty());
            assert!(!host.is_visible());
        }

        assert_eq!(shared.live_handle_count(), 0);
    }

    #[test]
    fn focus_yield_state_machine_yields_keyboard_and_ime_and_restores_on_blur_or_hide() {
        let mut focus = ChildFocusYieldState::new();
        let child = ChildWindowId(42);

        assert_eq!(focus.owner(), FocusOwner::Parent);
        assert_eq!(
            focus.classify_win32_message(0x0100),
            MessageDisposition::HandleInParent
        );
        assert_eq!(
            focus.classify_win32_message(0x010F),
            MessageDisposition::HandleInParent
        );

        let gained = focus.on_child_focus_gained(child);
        assert!(gained.changed());
        assert!(focus.is_yielded_to_child());
        for msg in [
            0x0100, 0x0101, 0x0102, 0x0104, 0x010D, 0x010E, 0x010F, 0x0281, 0x0282, 0x0288,
        ] {
            assert_eq!(
                focus.classify_win32_message(msg),
                MessageDisposition::YieldToChild,
                "expected msg 0x{msg:04X} to yield to child"
            );
        }

        let hidden = focus.on_child_hidden_or_destroyed(child);
        assert!(hidden.should_restore_parent_focus);
        assert_eq!(focus.owner(), FocusOwner::Parent);
        assert_eq!(
            focus.classify_win32_message(0x0100),
            MessageDisposition::HandleInParent
        );
        assert_eq!(
            focus.classify_win32_message(0x010F),
            MessageDisposition::HandleInParent
        );
    }

    #[test]
    fn parent_clip_children_style_update_appends_bit_and_defines_framechanged_refresh() {
        let base_style = 0x00CF_0000;
        assert_eq!(
            resolve_parent_clip_children_style_update(base_style),
            Some(base_style | child_window_style_bits::WS_CLIPCHILDREN)
        );
        assert_eq!(
            resolve_parent_clip_children_style_update(
                base_style | child_window_style_bits::WS_CLIPCHILDREN
            ),
            None
        );

        let refresh_flags = child_window_style_bits::PARENT_STYLE_REFRESH_SWP_FLAGS;
        assert_ne!(refresh_flags & child_window_style_bits::SWP_NOMOVE, 0);
        assert_ne!(refresh_flags & child_window_style_bits::SWP_NOSIZE, 0);
        assert_ne!(refresh_flags & child_window_style_bits::SWP_NOZORDER, 0);
        assert_ne!(refresh_flags & child_window_style_bits::SWP_NOACTIVATE, 0);
        assert_ne!(refresh_flags & child_window_style_bits::SWP_FRAMECHANGED, 0);
    }
}
