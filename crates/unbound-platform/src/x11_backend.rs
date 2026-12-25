//! 原生 X11 备用窗口后端（基于 `x11rb` 纯 Rust 协议 + `dl-libxcb` 运行时动态加载）。
//!
//! 覆盖二期 Spec（#210）：
//! - 编译期零 `libxcb-dev` / `libx11-dev` 依赖，运行时 `dlopen("libxcb.so.1")` 提供 `RawDisplayHandle::Xcb` 对接 `VK_KHR_xcb_surface`；
//! - 单窗与多窗（`Second Window`）生命周期、EWMH 标题/最大化/无边框装饰与 CSD 拖拽缩放（`_NET_WM_MOVERESIZE`）；
//! - 键鼠输入（X11 keycode → evdev 统一映射）、剪贴板读写（`CLIPBOARD` 选择协议）；
//! - XRandR 显示器工作区查询与无激活越界弹出窗（ToolTip 通过 XFixes 空输入区域实现鼠标穿透）；
//! - 基于 `ppoll` 的低延迟事件等待与跨线程唤醒管道。

use core::ffi::c_void;
use core::num::NonZeroU32;
use core::ptr::NonNull;
use std::collections::HashMap;
use std::os::fd::{AsRawFd, RawFd};
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

use raw_window_handle::{
    DisplayHandle, HandleError, HasDisplayHandle, HasWindowHandle, RawDisplayHandle,
    RawWindowHandle, WindowHandle, XcbDisplayHandle, XcbWindowHandle,
};
use x11rb::COPY_DEPTH_FROM_PARENT;
use x11rb::connection::{Connection, RequestConnection};
use x11rb::protocol::Event as X11Event;
use x11rb::protocol::randr::ConnectionExt as RandrConnectionExt;
use x11rb::protocol::shape;
use x11rb::protocol::xfixes::ConnectionExt as XfixesConnectionExt;
use x11rb::protocol::xproto::{
    Atom, AtomEnum, ChangeWindowAttributesAux, ClientMessageData, ClientMessageEvent, ClipOrdering,
    ConfigureWindowAux, ConnectionExt, CreateWindowAux, EventMask, Font, GrabMode, GrabStatus,
    NotifyMode, PropMode, Property, Rectangle, SelectionNotifyEvent, Window as X11WindowId,
    WindowClass,
};
use x11rb::wrapper::ConnectionExt as WrapperConnectionExt;
use x11rb::xcb_ffi::XCBConnection;

use crate::backend::{Flow, PlatformApp, push_coalesced_event};
use crate::floating::{FloatingWindowCapabilities, MonitorBounds, MonitorWorkArea, WindowRole};
use crate::linux_backend::{
    LinuxBackendKind, compute_interactive_resize_rect_clamped, encode_x11_wm_normal_hints,
    place_x11_popup_in_work_area, set_active_linux_backend,
};
use crate::native_window::NativeWindow;
use crate::pacing::PresentWaitPolicy;
use crate::resize::Extent;
use crate::wayland_logic::{
    PrimaryOutputMetrics, WaylandClipboardBackend, csd_resize_direction_at,
    cursor_for_resize_direction, register_wayland_clipboard, set_primary_output_metrics,
    translate_evdev_key,
};
use crate::win32_frame::FrameHitMetrics;
use crate::win32_window::{
    CursorIcon, PhysicalPosition, PhysicalSize, ResizeDirection, WindowId as NativeWindowId,
};
use crate::window::{
    ButtonState, Modifiers, MouseButton, PlatformError, PlatformEvent, PlatformState, ScreenRect,
    WindowConfig, WindowRegion, WindowRegionShape, apply, resolve_window_placement,
};

const X11_CSD_RESIZE_BORDER: f64 = 8.0;

/// X11 无激活显示（`SetVisibleNoActivate`）的属性写入与映射步骤计划。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct X11NoActivateMapPlan {
    /// 映射前是否必须写入 `_NET_WM_USER_TIME` 属性以阻止窗口管理器抢焦。
    pub set_user_time: bool,
    /// 写入 `_NET_WM_USER_TIME` 的时间戳值（EWMH 约定 `0` 表示新映射窗不初始获焦）。
    pub user_time_value: u32,
    /// `true` 表示调用 `map_window`，`false` 表示调用 `unmap_window`。
    pub map_window: bool,
}

/// 计算 X11 `SetVisibleNoActivate` 的无抢焦映射计划。
#[must_use]
pub const fn plan_x11_visible_no_activate(visible: bool) -> X11NoActivateMapPlan {
    if visible {
        X11NoActivateMapPlan {
            set_user_time: true,
            user_time_value: 0,
            map_window: true,
        }
    } else {
        X11NoActivateMapPlan {
            set_user_time: false,
            user_time_value: 0,
            map_window: false,
        }
    }
}

/// 判断 X11 事件的 `response_type` 是否为窗口管理器经 `SendEvent` 合成的 ICCCM 事件（bit 7 置位）。
#[must_use]
pub const fn is_x11_synthetic_event(response_type: u8) -> bool {
    (response_type & 0x80) != 0
}

/// 解析 X11 `ConfigureNotify` 事件对应的根窗口绝对坐标。
///
/// - 若为 ICCCM 合成事件（`synthetic == true`），事件携带的 `(event_x, event_y)` 已是根窗口坐标；
/// - 若为 X Server 直接派发的非合成事件，在 reparenting 窗口管理器下 `(event_x, event_y)` 仅相对父装饰框
///   （常见为 `(0, 0)`），此时必须采用 `translate_coordinates(window, root, 0, 0)` 换算后的根坐标；
/// - 仅当 `translate_coordinates` 不可用时安全回退至 `(event_x, event_y)`。
#[must_use]
pub const fn resolve_x11_configure_root_origin(
    synthetic: bool,
    event_x: i16,
    event_y: i16,
    translated_root_origin: Option<(i16, i16)>,
) -> (i32, i32) {
    if synthetic {
        (event_x as i32, event_y as i32)
    } else if let Some((root_x, root_y)) = translated_root_origin {
        (root_x as i32, root_y as i32)
    } else {
        (event_x as i32, event_y as i32)
    }
}

/// X11 显式指针捕获（`grab_pointer` / `ungrab_pointer`）协议动作。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum X11PointerCaptureAction {
    /// 状态未变化或非当前持有者操作，无需下发 X11 协议请求。
    Noop,
    /// 对指定窗口 XID 执行 `grab_pointer`。
    Grab(u32),
    /// 释放当前活跃的 `ungrab_pointer`。
    Ungrab,
}

/// X11 显式指针捕获状态机（单连接内跟踪当前持有显式抓取的窗口 XID）。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct X11PointerCaptureStateMachine {
    owner: Option<u32>,
}

impl X11PointerCaptureStateMachine {
    /// 查询当前持有显式指针捕获的窗口 XID。
    #[must_use]
    pub const fn owner(&self) -> Option<u32> {
        self.owner
    }

    /// 查询指定窗口是否正持有显式指针捕获。
    #[must_use]
    pub const fn has_capture(&self, window: u32) -> bool {
        window != 0 && matches!(self.owner, Some(cur) if cur == window)
    }

    /// 请求为 `window` 开启显式指针捕获（重复请求同一窗口幂等返回 `Noop`）。
    pub fn request_capture(&mut self, window: u32) -> X11PointerCaptureAction {
        if window == 0 || self.owner == Some(window) {
            return X11PointerCaptureAction::Noop;
        }
        self.owner = Some(window);
        X11PointerCaptureAction::Grab(window)
    }

    /// 同步 `grab_pointer` 服务端回执：若抓取失败则回滚该窗口的持有状态。
    pub fn on_grab_reply(&mut self, window: u32, succeeded: bool) -> bool {
        if succeeded {
            self.owner == Some(window)
        } else {
            if self.owner == Some(window) {
                self.owner = None;
            }
            false
        }
    }

    /// 释放指定窗口的显式指针捕获（仅当前持有者触发 `Ungrab`，避免误释放其他窗口捕获）。
    pub fn release_capture(&mut self, window: u32) -> X11PointerCaptureAction {
        if window != 0 && self.owner == Some(window) {
            self.owner = None;
            X11PointerCaptureAction::Ungrab
        } else {
            X11PointerCaptureAction::Noop
        }
    }

    /// 窗口关闭或取消映射时自动释放其持有的显式指针捕获。
    pub fn on_window_closed_or_unmapped(&mut self, window: u32) -> X11PointerCaptureAction {
        self.release_capture(window)
    }

    /// 外部窗口或窗口管理器抢占抓取时同步失效当前捕获态。
    pub fn on_external_grab_lost(&mut self, window: u32) -> bool {
        if window != 0 && self.owner == Some(window) {
            self.owner = None;
            true
        } else {
            false
        }
    }
}

/// 应用侧向 X11 事件循环发送的窗口控制命令。
enum X11Command {
    SetTitle {
        window: X11WindowId,
        title: String,
    },
    SetMinimized {
        window: X11WindowId,
    },
    SetMaximized {
        window: X11WindowId,
        maximized: bool,
    },
    SetFullscreen {
        window: X11WindowId,
        fullscreen: bool,
    },
    SetVisible {
        window: X11WindowId,
        visible: bool,
    },
    SetVisibleNoActivate {
        window: X11WindowId,
        visible: bool,
    },
    SetAlwaysOnTop {
        window: X11WindowId,
        topmost: bool,
    },
    SetClickThrough {
        window: X11WindowId,
        click_through: bool,
    },
    SetVisualStealth {
        window: X11WindowId,
        stealth: bool,
        explicit_click_through: bool,
        fallback_alpha_u8: u8,
    },
    SetVisualOpacity {
        window: X11WindowId,
        alpha_u8: u8,
    },
    SetMouseCapture {
        window: X11WindowId,
    },
    ReleaseMouseCapture {
        window: X11WindowId,
    },
    SetWindowRegion {
        window: X11WindowId,
        region: Option<WindowRegion>,
    },
    SetOuterPosition {
        window: X11WindowId,
        x: i32,
        y: i32,
    },
    SetInnerSize {
        window: X11WindowId,
        width: u32,
        height: u32,
    },
    SetOuterRect {
        window: X11WindowId,
        rect: ScreenRect,
    },
    SetMinSize {
        window: X11WindowId,
        min_size: Option<(u32, u32)>,
    },
    SetMaxSize {
        window: X11WindowId,
        max_size: Option<(u32, u32)>,
    },
    SetCursor {
        window: X11WindowId,
        cursor: CursorIcon,
    },
    DragWindow {
        window: X11WindowId,
    },
    DragResizeWindow {
        window: X11WindowId,
        direction: ResizeDirection,
    },
    RequestClose {
        window: X11WindowId,
    },
    RequestRedraw {
        window: X11WindowId,
    },
    ClipboardWrite {
        text: String,
    },
    ClipboardWriteFiles {
        uri_list: String,
        gnome_copied_files: String,
        kde_cut_selection: String,
    },
    ClipboardWriteImage {
        png_bytes: Vec<u8>,
    },
    ThemeChanged {
        dark: bool,
    },
    SystemAccentChanged {
        color: [u8; 4],
    },
    SystemSession(crate::window::SystemSessionEvent),
    StartOutboundFileDrag {
        uri_list: String,
    },
}

/// 跨线程管道唤醒信号句柄（持锁写入并在释放时持锁关闭，避免 FD 复用竞态）。
#[derive(Clone)]
struct X11WakeSignal(Arc<Mutex<Option<RawFd>>>);

impl X11WakeSignal {
    fn signal(&self) {
        let Ok(guard) = self.0.lock() else {
            return;
        };
        let Some(fd) = *guard else {
            return;
        };
        let byte: u8 = 1;
        // SAFETY: 持锁期间 `X11WakePipe::drop` 不会关闭 `fd`，写端为非阻塞模式。
        unsafe {
            let _ = libc::write(fd, (&raw const byte).cast::<c_void>(), 1);
        }
    }
}

struct X11WakePipe {
    read_fd: RawFd,
    write_fd: Arc<Mutex<Option<RawFd>>>,
}

impl X11WakePipe {
    fn new() -> Result<Self, PlatformError> {
        let mut fds = [0 as RawFd; 2];
        // SAFETY: `fds` 为有效的双元素数组，创建非阻塞管道用于唤醒 `ppoll`。
        let rc = unsafe { libc::pipe(fds.as_mut_ptr()) };
        if rc != 0 {
            return Err(PlatformError::EventLoop(
                "failed to create X11 wake pipe".into(),
            ));
        }
        // SAFETY: `fds` 为刚创建的有效管道描述符，仅设置非阻塞标志。
        unsafe {
            for fd in fds {
                let flags = libc::fcntl(fd, libc::F_GETFL);
                if flags >= 0 {
                    let _ = libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK);
                }
            }
        }
        Ok(Self {
            read_fd: fds[0],
            write_fd: Arc::new(Mutex::new(Some(fds[1]))),
        })
    }

    fn signal_handle(&self) -> X11WakeSignal {
        X11WakeSignal(Arc::clone(&self.write_fd))
    }

    fn drain(&self) -> bool {
        let mut buf = [0u8; 64];
        let mut woke = false;
        loop {
            // SAFETY: 读取自身持有的非阻塞管道读端以清空唤醒字节。
            let n =
                unsafe { libc::read(self.read_fd, buf.as_mut_ptr().cast::<c_void>(), buf.len()) };
            if n <= 0 {
                break;
            }
            woke = true;
        }
        woke
    }
}

impl Drop for X11WakePipe {
    fn drop(&mut self) {
        let write_fd = self.write_fd.lock().ok().and_then(|mut g| g.take());
        // SAFETY: 写端已在互斥锁内摘除，释放自身持有的管道描述符各一次。
        unsafe {
            if let Some(fd) = write_fd {
                let _ = libc::close(fd);
            }
            let _ = libc::close(self.read_fd);
        }
    }
}

/// RAII 守卫：确保退出事件循环时清空剪贴板桥接与当前活跃后端标记。
struct X11SessionGuard;

impl Drop for X11SessionGuard {
    fn drop(&mut self) {
        register_wayland_clipboard(None);
        crate::linux_dnd::register_linux_outbound_drag(None);
        set_active_linux_backend(None);
    }
}

struct X11OutboundDragBridge {
    cmd_tx: Mutex<mpsc::Sender<X11Command>>,
    wake_signal: X11WakeSignal,
}

impl crate::linux_dnd::LinuxOutboundDragBackend for X11OutboundDragBridge {
    fn begin_file_drag(
        &self,
        request: &crate::ole_drag::OutboundFileDragRequest,
    ) -> Result<crate::ole_drag::OutboundFileDragOutcome, PlatformError> {
        let uri_list = crate::linux_dnd::encode_uri_list(&request.paths);
        let sent = self.cmd_tx.lock().ok().is_some_and(|tx| {
            tx.send(X11Command::StartOutboundFileDrag { uri_list })
                .is_ok()
        });
        if !sent {
            return Ok(crate::ole_drag::OutboundFileDragOutcome::Cancelled);
        }
        self.wake_signal.signal();
        let effect = if request.allow_copy {
            crate::overlay_host::FileDragEffect::Copy
        } else if request.allow_move {
            crate::overlay_host::FileDragEffect::Move
        } else {
            crate::overlay_host::FileDragEffect::Link
        };
        Ok(crate::ole_drag::OutboundFileDragOutcome::Completed(effect))
    }
}

/// X11 窗口句柄与事件循环共享的状态快照。
struct X11WindowShared {
    xid: X11WindowId,
    screen_num: i32,
    xcb_conn_ptr: usize,
    decorated: bool,
    popup_id: Option<u64>,
    inner_size: Mutex<PhysicalSize>,
    screen_origin: Mutex<(i32, i32)>,
    scale_bits: AtomicU64,
    refresh_rate_bits: AtomicU32,
    maximized: AtomicBool,
    fullscreen: AtomicBool,
    always_on_top: AtomicBool,
    click_through: AtomicBool,
    visual_stealth: AtomicBool,
    visual_alpha: AtomicU8,
    mouse_captured: AtomicBool,
    visible: AtomicBool,
    destroyed: AtomicBool,
    redraw_requested: AtomicBool,
    cursor: AtomicU32,
    frame_metrics: Mutex<Option<Arc<FrameHitMetrics>>>,
    cmd_tx: Mutex<mpsc::Sender<X11Command>>,
    wake_signal: X11WakeSignal,
}

/// X11 原生窗口句柄（由 [`NativeWindow`] 包装并暴露给上层应用）。
#[derive(Clone)]
pub(crate) struct X11WindowHandle {
    shared: Arc<X11WindowShared>,
}

impl X11WindowHandle {
    fn send(&self, cmd: X11Command) {
        if let Ok(tx) = self.shared.cmd_tx.lock() {
            let _ = tx.send(cmd);
            self.shared.wake_signal.signal();
        }
    }

    pub(crate) fn is_popup(&self) -> bool {
        self.shared.popup_id.is_some()
    }

    pub(crate) fn popup_id(&self) -> Option<u64> {
        self.shared.popup_id
    }

    pub(crate) fn id(&self) -> NativeWindowId {
        NativeWindowId(self.shared.xid as isize)
    }

    pub(crate) fn xid(&self) -> X11WindowId {
        self.shared.xid
    }

    pub(crate) fn current_cursor(&self) -> CursorIcon {
        CursorIcon::from_u32(self.shared.cursor.load(Ordering::Acquire))
    }

    pub(crate) fn inner_size(&self) -> PhysicalSize {
        self.shared
            .inner_size
            .lock()
            .map(|g| *g)
            .unwrap_or_else(|_| PhysicalSize::new(1, 1))
    }

    pub(crate) fn client_rect_on_screen(&self) -> ScreenRect {
        let (x, y) = self
            .shared
            .screen_origin
            .lock()
            .map(|g| *g)
            .unwrap_or((0, 0));
        let size = self.inner_size();
        ScreenRect::new(x, y, size.width, size.height)
    }

    pub(crate) fn scale_factor(&self) -> f64 {
        let bits = self.shared.scale_bits.load(Ordering::Acquire);
        let scale = f64::from_bits(bits);
        if scale.is_finite() && scale > 0.0 {
            scale
        } else {
            1.0
        }
    }

    pub(crate) fn refresh_rate_hz(&self) -> Option<f32> {
        let per_window = f32::from_bits(self.shared.refresh_rate_bits.load(Ordering::Acquire));
        if let Some(hz) = crate::pacing::clamp_display_refresh_hz(per_window) {
            return Some(hz);
        }
        let primary =
            crate::wayland_logic::primary_output_metrics().and_then(|m| m.refresh_rate_hz);
        Some(crate::pacing::resolve_display_refresh_hz(primary))
    }

    pub(crate) fn is_visible(&self) -> Option<bool> {
        Some(self.shared.visible.load(Ordering::Acquire))
    }

    pub(crate) fn is_maximized(&self) -> bool {
        self.shared.maximized.load(Ordering::Acquire)
    }

    pub(crate) fn is_minimized(&self) -> bool {
        false
    }

    pub(crate) fn outer_position(&self) -> Option<(i32, i32)> {
        self.shared.screen_origin.lock().ok().map(|origin| *origin)
    }

    pub(crate) fn normal_bounds(&self) -> Option<ScreenRect> {
        None
    }

    pub(crate) fn set_outer_position(&self, x: i32, y: i32) {
        if let Ok(mut origin) = self.shared.screen_origin.lock() {
            *origin = (x, y);
        }
        self.send(X11Command::SetOuterPosition {
            window: self.shared.xid,
            x,
            y,
        });
    }

    pub(crate) fn set_inner_size(&self, width: u32, height: u32) {
        let width = width.max(1);
        let height = height.max(1);
        if let Ok(mut sz) = self.shared.inner_size.lock() {
            *sz = PhysicalSize::new(width, height);
        }
        self.send(X11Command::SetInnerSize {
            window: self.shared.xid,
            width,
            height,
        });
    }

    pub(crate) fn activate_foreground(&self) {
        if !self.shared.visible.load(Ordering::Acquire) {
            self.set_visible(true);
        }
    }

    pub(crate) fn is_decorated(&self) -> bool {
        self.shared.decorated
    }

    pub(crate) fn set_visible(&self, visible: bool) {
        self.shared.visible.store(visible, Ordering::Release);
        self.send(X11Command::SetVisible {
            window: self.shared.xid,
            visible,
        });
    }

    pub(crate) fn set_visible_no_activate(&self, visible: bool) {
        self.shared.visible.store(visible, Ordering::Release);
        self.send(X11Command::SetVisibleNoActivate {
            window: self.shared.xid,
            visible,
        });
    }

    pub(crate) fn set_always_on_top(&self, topmost: bool) {
        self.shared.always_on_top.store(topmost, Ordering::Release);
        self.send(X11Command::SetAlwaysOnTop {
            window: self.shared.xid,
            topmost,
        });
    }

    pub(crate) fn is_always_on_top(&self) -> bool {
        self.shared.always_on_top.load(Ordering::Acquire)
    }

    pub(crate) fn set_click_through(&self, click_through: bool) {
        self.shared
            .click_through
            .store(click_through, Ordering::Release);
        if !self.shared.visual_stealth.load(Ordering::Acquire) {
            self.send(X11Command::SetClickThrough {
                window: self.shared.xid,
                click_through,
            });
        }
    }

    pub(crate) fn is_click_through(&self) -> bool {
        self.shared.click_through.load(Ordering::Acquire)
    }

    pub(crate) fn set_visual_stealth(&self, stealth: bool) {
        let prev = self.shared.visual_stealth.swap(stealth, Ordering::AcqRel);
        if prev == stealth {
            return;
        }
        let explicit_click_through = self.shared.click_through.load(Ordering::Acquire);
        let fallback_alpha_u8 = self.shared.visual_alpha.load(Ordering::Acquire);
        self.send(X11Command::SetVisualStealth {
            window: self.shared.xid,
            stealth,
            explicit_click_through,
            fallback_alpha_u8,
        });
    }

    pub(crate) fn is_visual_stealth(&self) -> bool {
        self.shared.visual_stealth.load(Ordering::Acquire)
    }

    pub(crate) fn set_visual_opacity(&self, opacity: f32) {
        let clamped = if opacity.is_finite() {
            opacity.clamp(0.0, 1.0)
        } else {
            1.0
        };
        let alpha_u8 = (clamped * 255.0).round().clamp(0.0, 255.0) as u8;
        let prev = self.shared.visual_alpha.swap(alpha_u8, Ordering::AcqRel);
        if prev == alpha_u8 || self.shared.visual_stealth.load(Ordering::Acquire) {
            return;
        }
        self.send(X11Command::SetVisualOpacity {
            window: self.shared.xid,
            alpha_u8,
        });
    }

    pub(crate) fn visual_opacity(&self) -> f32 {
        f32::from(self.shared.visual_alpha.load(Ordering::Acquire)) / 255.0
    }

    pub(crate) fn set_mouse_capture(&self) {
        self.shared.mouse_captured.store(true, Ordering::Release);
        self.send(X11Command::SetMouseCapture {
            window: self.shared.xid,
        });
    }

    pub(crate) fn release_mouse_capture(&self) {
        self.shared.mouse_captured.store(false, Ordering::Release);
        self.send(X11Command::ReleaseMouseCapture {
            window: self.shared.xid,
        });
    }

    pub(crate) fn has_mouse_capture(&self) -> bool {
        self.shared.mouse_captured.load(Ordering::Acquire)
    }

    pub(crate) fn set_window_region(&self, region: Option<&WindowRegion>) {
        self.send(X11Command::SetWindowRegion {
            window: self.shared.xid,
            region: region.cloned(),
        });
    }

    pub(crate) fn set_outer_rect(&self, rect: ScreenRect) {
        if let Ok(mut org) = self.shared.screen_origin.lock() {
            *org = (rect.x, rect.y);
        }
        if let Ok(mut sz) = self.shared.inner_size.lock() {
            *sz = PhysicalSize::new(rect.width.max(1), rect.height.max(1));
        }
        self.send(X11Command::SetOuterRect {
            window: self.shared.xid,
            rect,
        });
    }

    pub(crate) fn set_min_size(&self, min_size: Option<(u32, u32)>) {
        self.send(X11Command::SetMinSize {
            window: self.shared.xid,
            min_size,
        });
    }

    pub(crate) fn set_max_size(&self, max_size: Option<(u32, u32)>) {
        self.send(X11Command::SetMaxSize {
            window: self.shared.xid,
            max_size,
        });
    }

    pub(crate) fn capabilities(&self) -> FloatingWindowCapabilities {
        FloatingWindowCapabilities::x11_default()
    }

    pub(crate) fn work_area(&self) -> Option<MonitorWorkArea> {
        let rect = self.client_rect_on_screen();
        crate::floating::work_area_for_point(rect.x, rect.y)
    }

    pub(crate) fn monitor_bounds(&self) -> Option<MonitorBounds> {
        self.work_area().map(MonitorBounds::from)
    }

    pub(crate) fn is_fullscreen(&self) -> bool {
        self.shared.fullscreen.load(Ordering::Acquire)
    }

    pub(crate) fn set_fullscreen(&self, fullscreen: bool) {
        self.shared.fullscreen.store(fullscreen, Ordering::Release);
        self.send(X11Command::SetFullscreen {
            window: self.shared.xid,
            fullscreen,
        });
    }

    pub(crate) fn set_minimized(&self, minimized: bool) {
        if minimized {
            self.send(X11Command::SetMinimized {
                window: self.shared.xid,
            });
        }
    }

    pub(crate) fn set_maximized(&self, maximized: bool) {
        self.shared.maximized.store(maximized, Ordering::Release);
        self.send(X11Command::SetMaximized {
            window: self.shared.xid,
            maximized,
        });
    }

    pub(crate) fn set_title(&self, title: &str) {
        self.send(X11Command::SetTitle {
            window: self.shared.xid,
            title: title.to_owned(),
        });
    }

    pub(crate) fn set_cursor(&self, cursor: CursorIcon) {
        self.shared.cursor.store(cursor.to_u32(), Ordering::Release);
        self.send(X11Command::SetCursor {
            window: self.shared.xid,
            cursor,
        });
    }

    pub(crate) fn request_redraw(&self) {
        self.shared.redraw_requested.store(true, Ordering::Release);
        self.send(X11Command::RequestRedraw {
            window: self.shared.xid,
        });
    }

    pub(crate) fn request_close(&self) {
        self.send(X11Command::RequestClose {
            window: self.shared.xid,
        });
    }

    pub(crate) fn is_destroyed(&self) -> bool {
        self.shared.destroyed.load(Ordering::Acquire)
    }

    pub(crate) fn drag_window(&self) -> Result<(), PlatformError> {
        self.send(X11Command::DragWindow {
            window: self.shared.xid,
        });
        Ok(())
    }

    pub(crate) fn drag_resize_window(
        &self,
        direction: ResizeDirection,
    ) -> Result<(), PlatformError> {
        self.send(X11Command::DragResizeWindow {
            window: self.shared.xid,
            direction,
        });
        Ok(())
    }

    pub(crate) fn set_ime_allowed(&self, allowed: bool) {
        let _ = allowed;
    }

    pub(crate) fn set_ime_cursor_area(&self, position: PhysicalPosition, size: PhysicalSize) {
        let _ = (position, size);
    }

    pub(crate) fn install_custom_frame(&self, metrics: Arc<FrameHitMetrics>) -> bool {
        if let Ok(mut guard) = self.shared.frame_metrics.lock() {
            *guard = Some(metrics);
            true
        } else {
            false
        }
    }
}

impl HasWindowHandle for X11WindowHandle {
    fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
        let win = NonZeroU32::new(self.shared.xid).ok_or(HandleError::Unavailable)?;
        let raw = RawWindowHandle::Xcb(XcbWindowHandle::new(win));
        // SAFETY: X11 窗口 ID 在窗口存活期内有效。
        Ok(unsafe { WindowHandle::borrow_raw(raw) })
    }
}

impl HasDisplayHandle for X11WindowHandle {
    fn display_handle(&self) -> Result<DisplayHandle<'_>, HandleError> {
        let conn = NonNull::new(self.shared.xcb_conn_ptr as *mut c_void);
        let raw = RawDisplayHandle::Xcb(XcbDisplayHandle::new(conn, self.shared.screen_num));
        // SAFETY: `xcb_connection_t*` 在 X11 事件循环连接存活期内有效。
        Ok(unsafe { DisplayHandle::borrow_raw(raw) })
    }
}

/// X11 剪贴板跨线程桥接实现。
struct X11ClipboardBridge {
    cached_text: Arc<Mutex<Option<String>>>,
    cached_files: Arc<
        Mutex<(
            Vec<std::path::PathBuf>,
            Option<crate::clipboard::ClipboardFileDropEffect>,
        )>,
    >,
    cached_image_png: Arc<Mutex<Option<Vec<u8>>>>,
    cmd_tx: Mutex<mpsc::Sender<X11Command>>,
    wake_signal: X11WakeSignal,
}

impl WaylandClipboardBackend for X11ClipboardBridge {
    fn read_text(&self) -> Option<String> {
        self.cached_text.lock().ok().and_then(|g| g.clone())
    }

    fn write_text(&self, text: &str) -> bool {
        if let Ok(mut guard) = self.cached_text.lock() {
            *guard = Some(text.to_owned());
        }
        if let Ok(tx) = self.cmd_tx.lock() {
            let ok = tx
                .send(X11Command::ClipboardWrite {
                    text: text.to_owned(),
                })
                .is_ok();
            if ok {
                self.wake_signal.signal();
            }
            ok
        } else {
            false
        }
    }

    fn read_file_paths(&self) -> Option<Vec<std::path::PathBuf>> {
        self.cached_files.lock().ok().map(|g| g.0.clone())
    }

    fn read_file_drop_effect(&self) -> Option<crate::clipboard::ClipboardFileDropEffect> {
        self.cached_files.lock().ok().and_then(|g| g.1)
    }

    fn read_files_with_effect(
        &self,
    ) -> Option<(
        Vec<std::path::PathBuf>,
        Option<crate::clipboard::ClipboardFileDropEffect>,
    )> {
        self.cached_files.lock().ok().map(|g| g.clone())
    }

    fn write_file_paths(
        &self,
        paths: &[std::path::PathBuf],
        effect: crate::clipboard::ClipboardFileDropEffect,
        uri_list: &str,
        gnome_copied_files: &str,
    ) -> bool {
        if let Ok(mut guard) = self.cached_files.lock() {
            *guard = (paths.to_vec(), Some(effect));
        }
        if let Ok(tx) = self.cmd_tx.lock() {
            let ok = tx
                .send(X11Command::ClipboardWriteFiles {
                    uri_list: uri_list.to_owned(),
                    gnome_copied_files: gnome_copied_files.to_owned(),
                    kde_cut_selection: crate::clipboard::encode_kde_cut_selection(effect)
                        .to_owned(),
                })
                .is_ok();
            if ok {
                self.wake_signal.signal();
            }
            ok
        } else {
            false
        }
    }

    fn read_image_png(&self) -> Option<Vec<u8>> {
        self.cached_image_png.lock().ok().and_then(|g| g.clone())
    }

    fn write_image_png(&self, png_bytes: &[u8]) -> bool {
        if let Ok(mut guard) = self.cached_image_png.lock() {
            *guard = Some(png_bytes.to_vec());
        }
        if let Ok(tx) = self.cmd_tx.lock() {
            let ok = tx
                .send(X11Command::ClipboardWriteImage {
                    png_bytes: png_bytes.to_vec(),
                })
                .is_ok();
            if ok {
                self.wake_signal.signal();
            }
            ok
        } else {
            false
        }
    }
}

/// 将框架光标样式映射为标准 X11 核心字体光标字形编号（`X11/cursorfont.h`）。
///
/// `CursorIcon::Default` 返回 `None`，使用 `x11rb::NONE` 继承宿主/WSLg 原生默认箭头光标，
/// 彻底避免在 4K WSLg XWayland 下加载 24px+ Adwaita 光栅主题后被 2× 放大导致光标异常巨大。
const fn x11_core_cursor_glyph(icon: CursorIcon) -> Option<u16> {
    match icon {
        CursorIcon::Default | CursorIcon::Custom(_) => None,
        CursorIcon::Pointer => Some(60),    // XC_hand2
        CursorIcon::Text => Some(152),      // XC_xterm
        CursorIcon::Grab => Some(58),       // XC_hand1
        CursorIcon::Grabbing => Some(52),   // XC_fleur
        CursorIcon::Crosshair => Some(34),  // XC_crosshair
        CursorIcon::Move => Some(52),       // XC_fleur
        CursorIcon::NsResize => Some(116),  // XC_sb_v_double_arrow
        CursorIcon::EwResize => Some(108),  // XC_sb_h_double_arrow
        CursorIcon::NwseResize => Some(14), // XC_bottom_right_corner
        CursorIcon::NeswResize => Some(12), // XC_bottom_left_corner
        CursorIcon::NotAllowed => Some(0),  // XC_X_cursor
        CursorIcon::Hidden => None,
    }
}

/// X11 核心字体光标缓存：零磁盘主题扫描、按样式复用 `Cursor` XID、按窗口去重。
struct X11CursorCache {
    cursor_font: Option<Font>,
    cursors: HashMap<u32, u32>,
    applied: HashMap<X11WindowId, CursorIcon>,
}

impl X11CursorCache {
    fn new(conn: &XCBConnection) -> Self {
        let cursor_font = conn.generate_id().ok().and_then(|fid| {
            conn.open_font(fid, b"cursor").ok()?;
            Some(fid)
        });
        Self {
            cursor_font,
            cursors: HashMap::new(),
            applied: HashMap::new(),
        }
    }

    fn cursor_id(&mut self, conn: &XCBConnection, icon: CursorIcon) -> u32 {
        let Some(glyph) = x11_core_cursor_glyph(icon) else {
            return x11rb::NONE;
        };
        let key = icon.to_u32();
        if let Some(&existing) = self.cursors.get(&key) {
            return existing;
        }
        let Some(font) = self.cursor_font else {
            return x11rb::NONE;
        };
        let Ok(cid) = conn.generate_id() else {
            return x11rb::NONE;
        };
        if conn
            .create_glyph_cursor(
                cid,
                font,
                font,
                glyph,
                glyph + 1,
                0,
                0,
                0,
                0xFFFF,
                0xFFFF,
                0xFFFF,
            )
            .is_ok()
        {
            self.cursors.insert(key, cid);
            cid
        } else {
            x11rb::NONE
        }
    }

    fn apply(&mut self, conn: &XCBConnection, window: X11WindowId, icon: CursorIcon) {
        if self.applied.get(&window) == Some(&icon) {
            return;
        }
        let cid = self.cursor_id(conn, icon);
        let _ =
            conn.change_window_attributes(window, &ChangeWindowAttributesAux::new().cursor(cid));
        let _ = conn.flush();
        self.applied.insert(window, icon);
    }

    fn remove_window(&mut self, window: X11WindowId) {
        self.applied.remove(&window);
    }

    fn destroy_all(&mut self, conn: &XCBConnection) {
        for (_, cid) in self.cursors.drain() {
            let _ = conn.free_cursor(cid);
        }
        if let Some(font) = self.cursor_font.take() {
            let _ = conn.close_font(font);
        }
        self.applied.clear();
    }
}

/// X11 客户端即时边缘拖拽缩放状态（零 XWM 握手延迟，按下即响应）。
struct X11ActiveResize {
    xid: X11WindowId,
    dir: ResizeDirection,
    start_root_x: i16,
    start_root_y: i16,
    start_rect: ScreenRect,
    min_w: u32,
    min_h: u32,
    max_w: Option<u32>,
    max_h: Option<u32>,
}

/// 将 min/max 尺寸约束写入 X11 `WM_NORMAL_HINTS`（`PMinSize | PMaxSize`）。
fn apply_x11_wm_normal_hints(
    conn: &XCBConnection,
    window: X11WindowId,
    min_w: u32,
    min_h: u32,
    max_w: Option<u32>,
    max_h: Option<u32>,
    scale_factor: f64,
) {
    let hints = encode_x11_wm_normal_hints(min_w, min_h, max_w, max_h, scale_factor);
    let _ = conn.change_property32(
        PropMode::REPLACE,
        window,
        AtomEnum::WM_NORMAL_HINTS,
        AtomEnum::WM_SIZE_HINTS,
        &hints,
    );
}

/// 缓存的 X11 Atom 集合。
struct X11Atoms {
    wm_protocols: Atom,
    wm_delete_window: Atom,
    net_wm_name: Atom,
    net_wm_state: Atom,
    net_wm_state_maximized_horz: Atom,
    net_wm_state_maximized_vert: Atom,
    net_wm_state_fullscreen: Atom,
    net_wm_state_above: Atom,
    net_wm_state_skip_taskbar: Atom,
    net_wm_state_skip_pager: Atom,
    wm_hints: Atom,
    net_wm_user_time: Atom,
    net_wm_window_opacity: Atom,
    net_wm_moveresize: Atom,
    motif_wm_hints: Atom,
    utf8_string: Atom,
    clipboard: Atom,
    targets: Atom,
    clipboard_prop: Atom,
    incr: Atom,
    net_workarea: Atom,
    wm_change_state: Atom,
    xdnd_aware: Atom,
    xdnd_enter: Atom,
    xdnd_position: Atom,
    xdnd_status: Atom,
    xdnd_leave: Atom,
    xdnd_drop: Atom,
    xdnd_finished: Atom,
    xdnd_selection: Atom,
    xdnd_action_copy: Atom,
    uri_list: Atom,
    gnome_copied_files: Atom,
    kde_cut_selection: Atom,
    image_png: Atom,
    xdnd_prop: Atom,
}

impl X11Atoms {
    fn intern(conn: &XCBConnection) -> Result<Self, PlatformError> {
        let intern = |name: &[u8]| -> Result<Atom, PlatformError> {
            conn.intern_atom(false, name)
                .map_err(|e| PlatformError::EventLoop(format!("X11 intern_atom failed: {e}")))?
                .reply()
                .map_err(|e| PlatformError::EventLoop(format!("X11 intern_atom reply failed: {e}")))
                .map(|r| r.atom)
        };
        Ok(Self {
            wm_protocols: intern(b"WM_PROTOCOLS")?,
            wm_delete_window: intern(b"WM_DELETE_WINDOW")?,
            net_wm_name: intern(b"_NET_WM_NAME")?,
            net_wm_state: intern(b"_NET_WM_STATE")?,
            net_wm_state_maximized_horz: intern(b"_NET_WM_STATE_MAXIMIZED_HORZ")?,
            net_wm_state_maximized_vert: intern(b"_NET_WM_STATE_MAXIMIZED_VERT")?,
            net_wm_state_fullscreen: intern(b"_NET_WM_STATE_FULLSCREEN")?,
            net_wm_state_above: intern(b"_NET_WM_STATE_ABOVE")?,
            net_wm_state_skip_taskbar: intern(b"_NET_WM_STATE_SKIP_TASKBAR")?,
            net_wm_state_skip_pager: intern(b"_NET_WM_STATE_SKIP_PAGER")?,
            wm_hints: intern(b"WM_HINTS")?,
            net_wm_user_time: intern(b"_NET_WM_USER_TIME")?,
            net_wm_window_opacity: intern(b"_NET_WM_WINDOW_OPACITY")?,
            net_wm_moveresize: intern(b"_NET_WM_MOVERESIZE")?,
            motif_wm_hints: intern(b"_MOTIF_WM_HINTS")?,
            utf8_string: intern(b"UTF8_STRING")?,
            clipboard: intern(b"CLIPBOARD")?,
            targets: intern(b"TARGETS")?,
            clipboard_prop: intern(b"UNBOUND_CLIPBOARD_PROP")?,
            incr: intern(b"INCR")?,
            net_workarea: intern(b"_NET_WORKAREA")?,
            wm_change_state: intern(b"WM_CHANGE_STATE")?,
            xdnd_aware: intern(b"XdndAware")?,
            xdnd_enter: intern(b"XdndEnter")?,
            xdnd_position: intern(b"XdndPosition")?,
            xdnd_status: intern(b"XdndStatus")?,
            xdnd_leave: intern(b"XdndLeave")?,
            xdnd_drop: intern(b"XdndDrop")?,
            xdnd_finished: intern(b"XdndFinished")?,
            xdnd_selection: intern(b"XdndSelection")?,
            xdnd_action_copy: intern(b"XdndActionCopy")?,
            uri_list: intern(b"text/uri-list")?,
            gnome_copied_files: intern(b"x-special/gnome-copied-files")?,
            kde_cut_selection: intern(b"application/x-kde-cutselection")?,
            image_png: intern(b"image/png")?,
            xdnd_prop: intern(b"UNBOUND_XDND_PROP")?,
        })
    }
}

/// X11 `ChangeProperty` 协议固定头部字节数。
const X11_CHANGE_PROPERTY_HEADER_BYTES: usize = 24;
/// X11 `INCR` 常规分块下限（64 KiB）。
const X11_INCR_MIN_CHUNK_BYTES: usize = 64 * 1024;
/// X11 `INCR` 常规分块上限（256 KiB）。
const X11_INCR_MAX_CHUNK_BYTES: usize = 256 * 1024;
/// X11 `INCR` 发送与接收会话的空闲超时时长（30 秒）。
const X11_INCR_TIMEOUT: Duration = Duration::from_secs(30);
/// X11 `INCR` 发送端允许同时活跃的最大并发传输数。
const X11_INCR_MAX_CONCURRENT: usize = 8;

/// 根据 X11 连接的 `maximum_request_bytes` 计算 `INCR` 单块传输阈值与分块大小。
///
/// 常规情况下按四分之一请求上限夹逼至 `[64 KiB, 256 KiB]`；
/// 若服务器报告的请求上限极小，则不超过 `max_request_bytes - 24` 且至少保留 1 字节。
fn compute_x11_incr_chunk_size(max_request_bytes: usize) -> usize {
    let usable = max_request_bytes
        .saturating_sub(X11_CHANGE_PROPERTY_HEADER_BYTES)
        .max(1);
    let min_chunk = X11_INCR_MIN_CHUNK_BYTES.min(usable);
    let max_chunk = X11_INCR_MAX_CHUNK_BYTES.min(usable);
    (max_request_bytes / 4).clamp(min_chunk, max_chunk)
}

/// `SelectionRequest` 响应分发计划：小于等于分块阈值直写，否则启动 ICCCM `INCR` 分块协议。
#[derive(Debug, PartialEq, Eq)]
enum IncrDispatchPlan<'a> {
    Direct(&'a [u8]),
    StartIncr { total_bytes: u32 },
}

/// 发送端收到 `PropertyNotify(DELETE)` 后的下一步写入动作。
#[derive(Debug, PartialEq, Eq)]
enum IncrStep {
    SendChunk { target_atom: Atom, chunk: Vec<u8> },
    Finish { target_atom: Atom },
}

/// 单个发送端 `INCR` 分块传输会话状态。
struct IncrTransferState {
    target_atom: Atom,
    payload: Vec<u8>,
    offset: usize,
    chunk_size: usize,
    last_activity: Instant,
}

/// X11 `INCR` 发送端多会话管理器（按 `(requestor, property)` 索引，支持超时清理与并发上限淘汰）。
struct IncrTransferManager {
    active: HashMap<(X11WindowId, Atom), IncrTransferState>,
    timeout: Duration,
    max_concurrent: usize,
}

impl IncrTransferManager {
    fn new() -> Self {
        Self::with_limits(X11_INCR_TIMEOUT, X11_INCR_MAX_CONCURRENT)
    }

    fn with_limits(timeout: Duration, max_concurrent: usize) -> Self {
        Self {
            active: HashMap::new(),
            timeout,
            max_concurrent: max_concurrent.max(1),
        }
    }

    /// 评估本次 `SelectionRequest` 载荷应直写还是启动 `INCR` 分块传输。
    fn prepare_transfer<'a>(
        &mut self,
        requestor: X11WindowId,
        property: Atom,
        target_atom: Atom,
        payload: &'a [u8],
        chunk_size: usize,
        now: Instant,
    ) -> IncrDispatchPlan<'a> {
        self.purge_expired(now);
        let chunk_size = chunk_size.max(1);
        let key = (requestor, property);
        if payload.len() <= chunk_size {
            self.active.remove(&key);
            return IncrDispatchPlan::Direct(payload);
        }
        if !self.active.contains_key(&key)
            && self.active.len() >= self.max_concurrent
            && let Some(oldest_key) = self
                .active
                .iter()
                .min_by_key(|(_, state)| state.last_activity)
                .map(|(&k, _)| k)
        {
            self.active.remove(&oldest_key);
        }
        let total_bytes = u32::try_from(payload.len()).unwrap_or(u32::MAX);
        self.active.insert(
            key,
            IncrTransferState {
                target_atom,
                payload: payload.to_vec(),
                offset: 0,
                chunk_size,
                last_activity: now,
            },
        );
        IncrDispatchPlan::StartIncr { total_bytes }
    }

    /// 在请求方删除属性后推进下一块数据，全部发完后输出终止信号并移除会话。
    fn on_property_deleted(
        &mut self,
        requestor: X11WindowId,
        property: Atom,
        now: Instant,
    ) -> Option<IncrStep> {
        self.purge_expired(now);
        let key = (requestor, property);
        let state = self.active.get_mut(&key)?;
        if state.offset >= state.payload.len() {
            let target_atom = state.target_atom;
            self.active.remove(&key);
            return Some(IncrStep::Finish { target_atom });
        }
        let end = state
            .offset
            .saturating_add(state.chunk_size)
            .min(state.payload.len());
        let chunk = state.payload[state.offset..end].to_vec();
        let target_atom = state.target_atom;
        state.offset = end;
        state.last_activity = now;
        Some(IncrStep::SendChunk { target_atom, chunk })
    }

    /// 清理所有超过空闲超时阈值的未完成发送会话，返回清理数量。
    fn purge_expired(&mut self, now: Instant) -> usize {
        let before = self.active.len();
        let timeout = self.timeout;
        self.active
            .retain(|_, state| now.saturating_duration_since(state.last_activity) < timeout);
        before - self.active.len()
    }
}

/// 接收端处理单块 `INCR` 属性数据后的状态迁移结果。
#[derive(Debug, PartialEq, Eq)]
enum IncrReceiveOutcome {
    More,
    Completed(Vec<u8>),
    AbortedOversized,
    Ignored,
}

/// 单个接收端 `INCR` 分块拼接会话状态。
struct IncrReceiveState {
    buffer: Vec<u8>,
    last_activity: Instant,
}

/// X11 `INCR` 接收端分块拼接管理器（受 `MAX_CLIPBOARD_BYTES` 与 30 秒空闲超时保护）。
struct IncrReceiveManager {
    active: HashMap<(X11WindowId, Atom), IncrReceiveState>,
    timeout: Duration,
    max_bytes: usize,
}

impl IncrReceiveManager {
    fn new() -> Self {
        Self::with_limits(X11_INCR_TIMEOUT, crate::clipboard::MAX_CLIPBOARD_BYTES)
    }

    fn with_limits(timeout: Duration, max_bytes: usize) -> Self {
        Self {
            active: HashMap::new(),
            timeout,
            max_bytes,
        }
    }

    /// 启动或重置指定 `(window, property)` 上的 `INCR` 接收会话。
    fn start_receive(&mut self, window: X11WindowId, property: Atom, now: Instant) {
        self.purge_expired(now);
        self.active.insert(
            (window, property),
            IncrReceiveState {
                buffer: Vec::new(),
                last_activity: now,
            },
        );
    }

    /// 查询指定 `(window, property)` 是否存在活跃的 `INCR` 接收会话。
    fn is_active(&self, window: X11WindowId, property: Atom) -> bool {
        self.active.contains_key(&(window, property))
    }

    /// 消费单块 `INCR` 数据：空切片表示传输结束并返回完整载荷，超上限立即中止并释放缓冲。
    fn on_chunk(
        &mut self,
        window: X11WindowId,
        property: Atom,
        bytes: &[u8],
        now: Instant,
    ) -> IncrReceiveOutcome {
        self.purge_expired(now);
        let key = (window, property);
        let Some(state) = self.active.get_mut(&key) else {
            return IncrReceiveOutcome::Ignored;
        };
        if bytes.is_empty() {
            let buf = self
                .active
                .remove(&key)
                .map(|s| s.buffer)
                .unwrap_or_default();
            return IncrReceiveOutcome::Completed(buf);
        }
        if state.buffer.len().saturating_add(bytes.len()) > self.max_bytes {
            self.active.remove(&key);
            return IncrReceiveOutcome::AbortedOversized;
        }
        state.buffer.extend_from_slice(bytes);
        state.last_activity = now;
        IncrReceiveOutcome::More
    }

    /// 清理所有超过空闲超时阈值的未完成接收会话，返回清理数量。
    fn purge_expired(&mut self, now: Instant) -> usize {
        let before = self.active.len();
        let timeout = self.timeout;
        self.active
            .retain(|_, state| now.saturating_duration_since(state.last_activity) < timeout);
        before - self.active.len()
    }
}

struct X11ToplevelEntry {
    xid: X11WindowId,
    is_ghost: bool,
    native_window: NativeWindow,
    shared: Arc<X11WindowShared>,
    state: PlatformState,
    resizable: bool,
    min_width: u32,
    min_height: u32,
    max_width: Option<u32>,
    max_height: Option<u32>,
    csd_edge_active: bool,
    pending_events: Vec<PlatformEvent>,
    cursor_local: (f64, f64),
    last_pointer_root: (i16, i16),
    last_crtc_id: Option<u32>,
    accept_file_drops: bool,
    a11y: Option<crate::a11y_platform::PlatformA11y>,
}

struct X11PopupEntry {
    xid: X11WindowId,
    owner_xid: X11WindowId,
    native_window: NativeWindow,
    shared: Arc<X11WindowShared>,
    state: PlatformState,
    pending_events: Vec<PlatformEvent>,
}

const fn x11_modifiers(mask: u16) -> Modifiers {
    Modifiers {
        shift: (mask & 0x0001) != 0,
        control: (mask & 0x0004) != 0,
        alt: (mask & 0x0008) != 0,
        meta: (mask & 0x0040) != 0,
    }
}

const fn x11_button_to_mouse(detail: u8) -> Option<MouseButton> {
    match detail {
        1 => Some(MouseButton::Left),
        2 => Some(MouseButton::Middle),
        3 => Some(MouseButton::Right),
        8 => Some(MouseButton::Back),
        9 => Some(MouseButton::Forward),
        _ => None,
    }
}

/// 单个活跃 XRandR CRTC 的屏幕几何与计算刷新率快照。
#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) struct X11CrtcRefreshSnapshot {
    pub crtc_id: u32,
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    pub refresh_hz: f32,
}

/// 由 XRandR Mode 时序参数计算刷新率（Hz），并按 `24.0..=1000.0 Hz` 合法范围钳制。
pub(crate) fn compute_randr_mode_refresh_hz(
    dot_clock: u32,
    htotal: u16,
    vtotal: u16,
    double_scan: bool,
    interlace: bool,
) -> Option<f32> {
    if dot_clock == 0 || htotal == 0 || vtotal == 0 {
        return None;
    }
    let mut denom = f64::from(htotal) * f64::from(vtotal);
    if double_scan {
        denom *= 2.0;
    }
    if interlace {
        denom *= 0.5;
    }
    if denom <= 0.0 {
        return None;
    }
    let hz = (f64::from(dot_clock) / denom) as f32;
    crate::pacing::clamp_display_refresh_hz(hz)
}

/// 根据窗口屏幕矩形与全部活跃 CRTC 快照，匹配窗口所在输出的真实 CRTC ID 与刷新率（兜底 `60.0 Hz`）。
pub(crate) fn resolve_x11_window_monitor(
    window_rect: ScreenRect,
    crtcs: &[X11CrtcRefreshSnapshot],
) -> (Option<u32>, f32) {
    if crtcs.is_empty() {
        return (None, crate::pacing::DEFAULT_DISPLAY_REFRESH_HZ);
    }
    let cx = window_rect.x + (window_rect.width as i32) / 2;
    let cy = window_rect.y + (window_rect.height as i32) / 2;
    if let Some(hit) = crtcs.iter().find(|c| {
        let right = c.x.saturating_add(c.width as i32);
        let bottom = c.y.saturating_add(c.height as i32);
        cx >= c.x && cx < right && cy >= c.y && cy < bottom
    }) {
        return (
            Some(hit.crtc_id),
            crate::pacing::resolve_display_refresh_hz(Some(hit.refresh_hz)),
        );
    }
    // 窗口中心在屏幕外时，按最大相交面积选择所属输出，否则回退首个活跃输出。
    let wx2 = window_rect.x.saturating_add(window_rect.width as i32);
    let wy2 = window_rect.y.saturating_add(window_rect.height as i32);
    let mut best_area = 0i64;
    let mut best: Option<&X11CrtcRefreshSnapshot> = None;
    for c in crtcs {
        let ix1 = window_rect.x.max(c.x);
        let iy1 = window_rect.y.max(c.y);
        let ix2 = wx2.min(c.x.saturating_add(c.width as i32));
        let iy2 = wy2.min(c.y.saturating_add(c.height as i32));
        let area = i64::from((ix2 - ix1).max(0)) * i64::from((iy2 - iy1).max(0));
        if area > best_area {
            best_area = area;
            best = Some(c);
        }
    }
    let matched = best.or_else(|| crtcs.first());
    (
        matched.map(|c| c.crtc_id),
        crate::pacing::resolve_display_refresh_hz(matched.map(|c| c.refresh_hz)),
    )
}

/// 根据窗口屏幕矩形与全部活跃 CRTC 快照，匹配窗口所在输出的刷新率（兜底 `60.0 Hz`）。
pub(crate) fn resolve_x11_window_refresh_hz(
    window_rect: ScreenRect,
    crtcs: &[X11CrtcRefreshSnapshot],
) -> f32 {
    resolve_x11_window_monitor(window_rect, crtcs).1
}

/// 通过 XRandR CRTC/Mode 查询当前所有活跃输出的几何与刷新率（Hz）。
fn query_x11_crtc_refresh_snapshots(
    conn: &XCBConnection,
    root: X11WindowId,
) -> Vec<X11CrtcRefreshSnapshot> {
    let (config_timestamp, crtcs, modes) = if let Some(res) = conn
        .randr_get_screen_resources_current(root)
        .ok()
        .and_then(|c| c.reply().ok())
    {
        (res.config_timestamp, res.crtcs, res.modes)
    } else if let Some(res) = conn
        .randr_get_screen_resources(root)
        .ok()
        .and_then(|c| c.reply().ok())
    {
        (res.config_timestamp, res.crtcs, res.modes)
    } else {
        return Vec::new();
    };
    let mut mode_hz = HashMap::<u32, f32>::with_capacity(modes.len());
    for mode in &modes {
        let flags = mode.mode_flags;
        let double_scan = flags.contains(x11rb::protocol::randr::ModeFlag::DOUBLE_SCAN);
        let interlace = flags.contains(x11rb::protocol::randr::ModeFlag::INTERLACE);
        if let Some(hz) = compute_randr_mode_refresh_hz(
            mode.dot_clock,
            mode.htotal,
            mode.vtotal,
            double_scan,
            interlace,
        ) {
            mode_hz.insert(mode.id, hz);
        }
    }
    let mut out = Vec::new();
    for &crtc in &crtcs {
        let Ok(cookie) = conn.randr_get_crtc_info(crtc, config_timestamp) else {
            continue;
        };
        let Ok(info) = cookie.reply() else {
            continue;
        };
        if info.mode == 0 || info.width == 0 || info.height == 0 {
            continue;
        }
        if let Some(&refresh_hz) = mode_hz.get(&info.mode) {
            out.push(X11CrtcRefreshSnapshot {
                crtc_id: crtc,
                x: i32::from(info.x),
                y: i32::from(info.y),
                width: u32::from(info.width),
                height: u32::from(info.height),
                refresh_hz,
            });
        }
    }
    out
}

/// 查询当前包含目标点的显示器工作区（优先 XRandR，失败时回退 `_NET_WORKAREA` 或根窗尺寸）。
fn query_work_area_for_point(
    conn: &XCBConnection,
    root: X11WindowId,
    root_w: u16,
    root_h: u16,
    atoms: &X11Atoms,
    pt_x: i32,
    pt_y: i32,
) -> ScreenRect {
    if let Ok(cookie) = conn.randr_get_monitors(root, true) {
        if let Ok(reply) = cookie.reply() {
            for mon in &reply.monitors {
                let left = i32::from(mon.x);
                let top = i32::from(mon.y);
                let right = left + i32::from(mon.width);
                let bottom = top + i32::from(mon.height);
                if pt_x >= left && pt_x < right && pt_y >= top && pt_y < bottom {
                    return ScreenRect::new(left, top, u32::from(mon.width), u32::from(mon.height));
                }
            }
            if let Some(first) = reply.monitors.first() {
                return ScreenRect::new(
                    i32::from(first.x),
                    i32::from(first.y),
                    u32::from(first.width),
                    u32::from(first.height),
                );
            }
        }
    }
    if let Ok(cookie) = conn.get_property(false, root, atoms.net_workarea, AtomEnum::CARDINAL, 0, 4)
    {
        if let Ok(reply) = cookie.reply() {
            if let Some(mut vals) = reply.value32() {
                if let (Some(x), Some(y), Some(w), Some(h)) =
                    (vals.next(), vals.next(), vals.next(), vals.next())
                {
                    if w > 0 && h > 0 {
                        return ScreenRect::new(x as i32, y as i32, w, h);
                    }
                }
            }
        }
    }
    ScreenRect::new(0, 0, u32::from(root_w.max(1)), u32::from(root_h.max(1)))
}

fn set_window_title(conn: &XCBConnection, atoms: &X11Atoms, window: X11WindowId, title: &str) {
    let bytes = title.as_bytes();
    let _ = conn.change_property8(
        PropMode::REPLACE,
        window,
        AtomEnum::WM_NAME,
        AtomEnum::STRING,
        bytes,
    );
    let _ = conn.change_property8(
        PropMode::REPLACE,
        window,
        atoms.net_wm_name,
        atoms.utf8_string,
        bytes,
    );
}

fn set_motif_borderless(conn: &XCBConnection, atoms: &X11Atoms, window: X11WindowId) {
    // `_MOTIF_WM_HINTS`: flags = 2 (decorations), functions = 0, decorations = 0
    let hints: [u32; 5] = [2, 0, 0, 0, 0];
    let _ = conn.change_property32(
        PropMode::REPLACE,
        window,
        atoms.motif_wm_hints,
        atoms.motif_wm_hints,
        &hints,
    );
}

fn set_x11_user_time(conn: &XCBConnection, atoms: &X11Atoms, window: X11WindowId, timestamp: u32) {
    let _ = conn.change_property32(
        PropMode::REPLACE,
        window,
        atoms.net_wm_user_time,
        AtomEnum::CARDINAL,
        &[timestamp],
    );
}

fn set_x11_window_opacity(
    conn: &XCBConnection,
    atoms: &X11Atoms,
    window: X11WindowId,
    opacity: Option<u32>,
) {
    if let Some(value) = opacity {
        let _ = conn.change_property32(
            PropMode::REPLACE,
            window,
            atoms.net_wm_window_opacity,
            AtomEnum::CARDINAL,
            &[value],
        );
    } else {
        let _ = conn.delete_property(window, atoms.net_wm_window_opacity);
    }
}

fn set_x11_no_activate_hints(conn: &XCBConnection, atoms: &X11Atoms, window: X11WindowId) {
    // ICCCM `WM_HINTS`: flags = 1 (InputHint), input = 0 (False)
    let hints: [u32; 9] = [1, 0, 0, 0, 0, 0, 0, 0, 0];
    let _ = conn.change_property32(
        PropMode::REPLACE,
        window,
        atoms.wm_hints,
        atoms.wm_hints,
        &hints,
    );
    // 同步设置 `_NET_WM_USER_TIME = 0`，请求窗口管理器在映射时不初始激活该窗。
    set_x11_user_time(conn, atoms, window, 0);
}

#[must_use]
const fn x11_ghost_override_redirect(role: WindowRole) -> u32 {
    if matches!(role, WindowRole::Ghost) {
        1
    } else {
        0
    }
}

/// Probes the top-level window under `(root_x, root_y)` and reads its `XdndAware` version (0 if absent).
fn query_xdnd_target_at_root(
    conn: &XCBConnection,
    atoms: &X11Atoms,
    root: X11WindowId,
    root_x: i16,
    root_y: i16,
) -> (Option<X11WindowId>, u8) {
    let mut current = root;
    for _ in 0..8 {
        let Ok(cookie) = conn.query_pointer(current) else {
            break;
        };
        let Ok(reply) = cookie.reply() else {
            break;
        };
        if reply.child == 0 {
            break;
        }
        current = reply.child;
        if let Ok(prop_cookie) =
            conn.get_property(false, current, atoms.xdnd_aware, AtomEnum::ATOM, 0, 1)
        {
            if let Ok(prop) = prop_cookie.reply() {
                if let Some(ver) = prop.value32().and_then(|mut it| it.next()) {
                    return (Some(current), u8::try_from(ver.min(5)).unwrap_or(5));
                }
            }
        }
    }
    let _ = (root_x, root_y);
    (None, 0)
}

/// Dispatches [`crate::linux_dnd::XdndSourceAction`] items via X11 ClientMessage events.
fn dispatch_xdnd_source_actions(
    conn: &XCBConnection,
    atoms: &X11Atoms,
    source_xid: X11WindowId,
    actions: &[crate::linux_dnd::XdndSourceAction],
) {
    use crate::linux_dnd::XdndSourceAction;
    for action in actions {
        match *action {
            XdndSourceAction::SendEnter {
                target_window,
                xdnd_version,
            } => {
                let flags = (u32::from(xdnd_version) << 24) & 0xFF00_0000;
                let msg = ClientMessageEvent {
                    response_type: x11rb::protocol::xproto::CLIENT_MESSAGE_EVENT,
                    format: 32,
                    sequence: 0,
                    window: target_window,
                    type_: atoms.xdnd_enter,
                    data: ClientMessageData::from([
                        source_xid,
                        flags,
                        atoms.uri_list,
                        atoms.gnome_copied_files,
                        0,
                    ]),
                };
                let _ = conn.send_event(false, target_window, EventMask::NO_EVENT, msg);
            }
            XdndSourceAction::SendPosition {
                target_window,
                root_x,
                root_y,
            } => {
                let packed_xy = ((u32::from(root_x as u16)) << 16) | u32::from(root_y as u16);
                let msg = ClientMessageEvent {
                    response_type: x11rb::protocol::xproto::CLIENT_MESSAGE_EVENT,
                    format: 32,
                    sequence: 0,
                    window: target_window,
                    type_: atoms.xdnd_position,
                    data: ClientMessageData::from([
                        source_xid,
                        0,
                        packed_xy,
                        x11rb::CURRENT_TIME,
                        atoms.xdnd_action_copy,
                    ]),
                };
                let _ = conn.send_event(false, target_window, EventMask::NO_EVENT, msg);
            }
            XdndSourceAction::SendLeave { target_window } => {
                let msg = ClientMessageEvent {
                    response_type: x11rb::protocol::xproto::CLIENT_MESSAGE_EVENT,
                    format: 32,
                    sequence: 0,
                    window: target_window,
                    type_: atoms.xdnd_leave,
                    data: ClientMessageData::from([source_xid, 0, 0, 0, 0]),
                };
                let _ = conn.send_event(false, target_window, EventMask::NO_EVENT, msg);
            }
            XdndSourceAction::SendDrop { target_window } => {
                let msg = ClientMessageEvent {
                    response_type: x11rb::protocol::xproto::CLIENT_MESSAGE_EVENT,
                    format: 32,
                    sequence: 0,
                    window: target_window,
                    type_: atoms.xdnd_drop,
                    data: ClientMessageData::from([source_xid, 0, x11rb::CURRENT_TIME, 0, 0]),
                };
                let _ = conn.send_event(false, target_window, EventMask::NO_EVENT, msg);
            }
            XdndSourceAction::Finish(_) => {}
        }
    }
    let _ = conn.flush();
}

fn set_x11_click_through(conn: &XCBConnection, window: X11WindowId, click_through: bool) {
    if click_through {
        if let Ok(region_id) = conn.generate_id() {
            let empty: [Rectangle; 0] = [];
            if conn.xfixes_create_region(region_id, &empty).is_ok() {
                let _ = conn.xfixes_set_window_shape_region(
                    window,
                    x11rb::protocol::shape::SK::INPUT,
                    0,
                    0,
                    region_id,
                );
                let _ = conn.xfixes_destroy_region(region_id);
            }
        }
    } else {
        let _ = conn.xfixes_set_window_shape_region(
            window,
            x11rb::protocol::shape::SK::INPUT,
            0,
            0,
            x11rb::NONE,
        );
    }
}

fn build_x11_region_rectangles(region: Option<&WindowRegion>) -> Vec<Rectangle> {
    let mut rects = Vec::new();
    let Some(region) = region else {
        return rects;
    };
    for shape_item in &region.shapes {
        match shape_item {
            WindowRegionShape::Rect(rect) => {
                if rect.is_empty() {
                    continue;
                }
                let x = rect.x.clamp(i32::from(i16::MIN), i32::from(i16::MAX)) as i16;
                let y = rect.y.clamp(i32::from(i16::MIN), i32::from(i16::MAX)) as i16;
                let width = rect.width.min(u32::from(u16::MAX)) as u16;
                let height = rect.height.min(u32::from(u16::MAX)) as u16;
                rects.push(Rectangle {
                    x,
                    y,
                    width,
                    height,
                });
            }
            WindowRegionShape::Polygon(points) => {
                if points.len() < 3 {
                    continue;
                }
                let mut min_x = i32::MAX;
                let mut min_y = i32::MAX;
                let mut max_x = i32::MIN;
                let mut max_y = i32::MIN;
                for pt in points {
                    min_x = min_x.min(pt.x);
                    min_y = min_y.min(pt.y);
                    max_x = max_x.max(pt.x);
                    max_y = max_y.max(pt.y);
                }
                let width = i64::from(max_x) - i64::from(min_x);
                let height = i64::from(max_y) - i64::from(min_y);
                if width <= 0 || height <= 0 {
                    continue;
                }
                let x = min_x.clamp(i32::from(i16::MIN), i32::from(i16::MAX)) as i16;
                let y = min_y.clamp(i32::from(i16::MIN), i32::from(i16::MAX)) as i16;
                let width = width.min(i64::from(u16::MAX)) as u16;
                let height = height.min(i64::from(u16::MAX)) as u16;
                rects.push(Rectangle {
                    x,
                    y,
                    width,
                    height,
                });
            }
        }
    }
    rects
}

fn set_x11_window_region(conn: &XCBConnection, window: X11WindowId, region: Option<&WindowRegion>) {
    let rects = build_x11_region_rectangles(region);

    if rects.is_empty() {
        let _ = shape::mask(
            conn,
            shape::SO::SET,
            shape::SK::BOUNDING,
            window,
            0,
            0,
            x11rb::NONE,
        );
        let _ = shape::mask(
            conn,
            shape::SO::SET,
            shape::SK::INPUT,
            window,
            0,
            0,
            x11rb::NONE,
        );
    } else {
        let _ = shape::rectangles(
            conn,
            shape::SO::SET,
            shape::SK::BOUNDING,
            ClipOrdering::UNSORTED,
            window,
            0,
            0,
            &rects,
        );
        let _ = shape::rectangles(
            conn,
            shape::SO::SET,
            shape::SK::INPUT,
            ClipOrdering::UNSORTED,
            window,
            0,
            0,
            &rects,
        );
    }
    let _ = conn.flush();
}

fn send_net_wm_moveresize(
    conn: &XCBConnection,
    root: X11WindowId,
    atoms: &X11Atoms,
    window: X11WindowId,
    root_x: i16,
    root_y: i16,
    direction: u32,
) {
    let _ = conn.ungrab_pointer(x11rb::CURRENT_TIME);
    let event = ClientMessageEvent {
        response_type: x11rb::protocol::xproto::CLIENT_MESSAGE_EVENT,
        format: 32,
        sequence: 0,
        window,
        type_: atoms.net_wm_moveresize,
        data: ClientMessageData::from([
            u32::from(root_x.max(0) as u16),
            u32::from(root_y.max(0) as u16),
            direction,
            1, // 左键发起
            1, // 普通应用源
        ]),
    };
    let _ = conn.send_event(
        false,
        root,
        EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY,
        event,
    );
    let _ = conn.flush();
}

fn wait_x11_or_deadline(x11_fd: RawFd, wake_read_fd: RawFd, wait: Option<Duration>) {
    let mut pollfds = [
        libc::pollfd {
            fd: x11_fd,
            events: libc::POLLIN,
            revents: 0,
        },
        libc::pollfd {
            fd: wake_read_fd,
            events: libc::POLLIN,
            revents: 0,
        },
    ];
    let ts = wait.map(|d| libc::timespec {
        tv_sec: d.as_secs() as libc::time_t,
        tv_nsec: d.subsec_nanos() as libc::c_long,
    });
    let ts_ptr = ts
        .as_ref()
        .map_or(core::ptr::null(), |t| t as *const libc::timespec);
    // SAFETY: `pollfds` 与 `ts_ptr` 指向当前栈帧有效内存，仅执行非破坏性等待。
    unsafe {
        let _ = libc::ppoll(
            pollfds.as_mut_ptr(),
            pollfds.len() as libc::nfds_t,
            ts_ptr,
            core::ptr::null(),
        );
    }
}

/// 运行原生 X11 事件循环直至全部顶层窗口关闭或应用返回 [`Flow::Exit`]。
///
/// # Errors
/// 无法动态加载 `libxcb.so.1`、无法连接 X11 服务器或窗口创建失败时返回 [`PlatformError`]。
pub(crate) fn run_event_loop<A: PlatformApp>(
    config: WindowConfig,
    mut app: A,
) -> Result<(), PlatformError> {
    let (conn, screen_num) = XCBConnection::connect(None).map_err(|e| {
        PlatformError::EventLoop(format!("failed to connect to X11 display via libxcb: {e}"))
    })?;
    let atoms = X11Atoms::intern(&conn)?;
    let screen = &conn.setup().roots[screen_num];
    let root = screen.root;
    let root_w = screen.width_in_pixels;
    let root_h = screen.height_in_pixels;
    let xcb_conn_ptr = conn.get_raw_xcb_connection() as usize;

    let mut crtc_snapshots = query_x11_crtc_refresh_snapshots(&conn, root);
    let _ = conn.randr_select_input(
        root,
        x11rb::protocol::randr::NotifyMask::SCREEN_CHANGE
            | x11rb::protocol::randr::NotifyMask::CRTC_CHANGE
            | x11rb::protocol::randr::NotifyMask::OUTPUT_CHANGE,
    );
    let primary_refresh_hz =
        crate::pacing::resolve_display_refresh_hz(crtc_snapshots.first().map(|c| c.refresh_hz));
    set_primary_output_metrics(PrimaryOutputMetrics {
        physical_width: u32::from(root_w.max(1)),
        physical_height: u32::from(root_h.max(1)),
        scale_factor: 1.0,
        refresh_rate_hz: Some(primary_refresh_hz),
    });

    let wake_pipe = X11WakePipe::new()?;
    let wake_signal = wake_pipe.signal_handle();
    let (cmd_tx, cmd_rx) = mpsc::channel::<X11Command>();
    let clipboard_cache = Arc::new(Mutex::new(None));
    let clipboard_files_cache = Arc::new(Mutex::new((Vec::new(), None)));
    let clipboard_image_cache = Arc::new(Mutex::new(None));
    let mut clipboard_owned_text = String::new();
    let mut clipboard_owned_uri_list = String::new();
    let mut clipboard_owned_gnome_files = String::new();
    let mut clipboard_owned_kde_cut = String::new();
    let mut clipboard_owned_image_png: Vec<u8> = Vec::new();
    let mut clipboard_has_files = false;
    let mut clipboard_has_image = false;
    let mut xdnd_outbound_uri_list = String::new();
    let mut xdnd_outbound_state = crate::linux_dnd::XdndSourceState::default();
    let mut xdnd_outbound_source_xid: X11WindowId = 0;
    let x11_incr_chunk_size = compute_x11_incr_chunk_size(conn.maximum_request_bytes());
    let mut incr_transfers = IncrTransferManager::new();
    let mut incr_receives = IncrReceiveManager::new();

    let _session_guard = X11SessionGuard;
    set_active_linux_backend(Some(LinuxBackendKind::X11));
    register_wayland_clipboard(Some(Arc::new(X11ClipboardBridge {
        cached_text: Arc::clone(&clipboard_cache),
        cached_files: clipboard_files_cache,
        cached_image_png: clipboard_image_cache,
        cmd_tx: Mutex::new(cmd_tx.clone()),
        wake_signal: wake_signal.clone(),
    })));
    crate::linux_dnd::register_linux_outbound_drag(Some(Arc::new(X11OutboundDragBridge {
        cmd_tx: Mutex::new(cmd_tx.clone()),
        wake_signal: wake_signal.clone(),
    })));

    let waker_sig = wake_signal.clone();
    app.attach_waker(Arc::new(move || waker_sig.signal()));

    let theme_tx = Mutex::new(cmd_tx.clone());
    let theme_wake = wake_signal.clone();
    crate::linux_dbus::register_theme_change_listener(Arc::new(move |dark| {
        if let Ok(tx) = theme_tx.lock() {
            if tx.send(X11Command::ThemeChanged { dark }).is_ok() {
                theme_wake.signal();
            }
        }
    }));
    let accent_tx = Mutex::new(cmd_tx.clone());
    let accent_wake = wake_signal.clone();
    crate::linux_dbus::register_accent_change_listener(Arc::new(move |color| {
        if let Ok(tx) = accent_tx.lock()
            && tx.send(X11Command::SystemAccentChanged { color }).is_ok()
        {
            accent_wake.signal();
        }
    }));
    let session_tx = Mutex::new(cmd_tx.clone());
    let session_wake = wake_signal.clone();
    let _system_session_guard =
        crate::linux_dbus::register_system_session_listener(Arc::new(move |event| {
            let Ok(tx) = session_tx.lock() else {
                return false;
            };
            if tx.send(X11Command::SystemSession(event)).is_ok() {
                session_wake.signal();
                true
            } else {
                false
            }
        }));

    let mut windows: Vec<X11ToplevelEntry> = Vec::new();
    let mut popups: HashMap<u64, X11PopupEntry> = HashMap::new();
    let mut exit_requested = false;
    let mut xdnd_source_window: Option<X11WindowId> = None;
    let mut xdnd_last_pos: Option<(f32, f32)> = None;
    let mut xdnd_last_hover_state: Option<crate::drag_bridge::DragHoverSnapshot> = None;
    let mut cursor_cache = X11CursorCache::new(&conn);
    let mut active_resize: Option<X11ActiveResize> = None;

    let create_toplevel = |cfg: &WindowConfig,
                           crtcs: &[X11CrtcRefreshSnapshot]|
     -> Result<X11ToplevelEntry, PlatformError> {
        let xid = conn
            .generate_id()
            .map_err(|e| PlatformError::Window(format!("X11 generate_id failed: {e}")))?;
        let work = query_work_area_for_point(&conn, root, root_w, root_h, &atoms, 0, 0);
        let placement = resolve_window_placement(
            cfg,
            (
                work.x,
                work.y,
                work.x + work.width as i32,
                work.y + work.height as i32,
            ),
            1.0,
        );
        let width = placement.width.clamp(1, i32::from(u16::MAX)) as u16;
        let height = placement.height.clamp(1, i32::from(u16::MAX)) as u16;
        let x = placement.x.clamp(i32::from(i16::MIN), i32::from(i16::MAX)) as i16;
        let y = placement.y.clamp(i32::from(i16::MIN), i32::from(i16::MAX)) as i16;

        let event_mask = EventMask::EXPOSURE
            | EventMask::STRUCTURE_NOTIFY
            | EventMask::PROPERTY_CHANGE
            | EventMask::KEY_PRESS
            | EventMask::KEY_RELEASE
            | EventMask::BUTTON_PRESS
            | EventMask::BUTTON_RELEASE
            | EventMask::POINTER_MOTION
            | EventMask::FOCUS_CHANGE;

        conn.create_window(
            COPY_DEPTH_FROM_PARENT,
            xid,
            root,
            x,
            y,
            width,
            height,
            0,
            WindowClass::INPUT_OUTPUT,
            0,
            &CreateWindowAux::new()
                .override_redirect(x11_ghost_override_redirect(cfg.role))
                .event_mask(event_mask),
        )
        .map_err(|e| PlatformError::Window(format!("X11 create_window failed: {e}")))?;

        set_window_title(&conn, &atoms, xid, &cfg.title);
        let (eff_min_w, eff_min_h) = cfg.effective_min_size();
        let (eff_max_w, eff_max_h) = cfg.effective_max_size();
        apply_x11_wm_normal_hints(&conn, xid, eff_min_w, eff_min_h, eff_max_w, eff_max_h, 1.0);
        let _ = conn.change_property32(
            PropMode::REPLACE,
            xid,
            atoms.wm_protocols,
            AtomEnum::ATOM,
            &[atoms.wm_delete_window],
        );
        let accept_file_drops = crate::backend::should_register_file_drop(cfg);
        if accept_file_drops {
            // 宣告支持 XDND v5 跨应用文件拖入
            let _ = conn.change_property32(
                PropMode::REPLACE,
                xid,
                atoms.xdnd_aware,
                AtomEnum::ATOM,
                &[5u32],
            );
        }
        if !cfg.decorations || cfg.role != WindowRole::Standard {
            set_motif_borderless(&conn, &atoms, xid);
        }
        let mut initial_states = Vec::new();
        if cfg.floating_policy.always_on_top {
            initial_states.push(atoms.net_wm_state_above);
        }
        if cfg.floating_policy.skip_taskbar {
            initial_states.push(atoms.net_wm_state_skip_taskbar);
            initial_states.push(atoms.net_wm_state_skip_pager);
        }
        if !initial_states.is_empty() {
            let _ = conn.change_property32(
                PropMode::REPLACE,
                xid,
                atoms.net_wm_state,
                AtomEnum::ATOM,
                &initial_states,
            );
        }
        if cfg.floating_policy.no_activate {
            set_x11_no_activate_hints(&conn, &atoms, xid);
        }
        if cfg.floating_policy.click_through {
            set_x11_click_through(&conn, xid, true);
        }
        if cfg.visible {
            let _ = conn.map_window(xid);
        }
        let _ = conn.flush();

        let initial_win_rect = ScreenRect::new(
            i32::from(x),
            i32::from(y),
            u32::from(width),
            u32::from(height),
        );
        let (initial_crtc_id, initial_refresh_hz) =
            resolve_x11_window_monitor(initial_win_rect, crtcs);
        let shared = Arc::new(X11WindowShared {
            xid,
            screen_num: screen_num as i32,
            xcb_conn_ptr,
            decorated: cfg.decorations,
            popup_id: None,
            inner_size: Mutex::new(PhysicalSize::new(u32::from(width), u32::from(height))),
            screen_origin: Mutex::new((i32::from(x), i32::from(y))),
            scale_bits: AtomicU64::new(1.0_f64.to_bits()),
            refresh_rate_bits: AtomicU32::new(initial_refresh_hz.to_bits()),
            maximized: AtomicBool::new(false),
            fullscreen: AtomicBool::new(false),
            always_on_top: AtomicBool::new(cfg.floating_policy.always_on_top),
            click_through: AtomicBool::new(cfg.floating_policy.click_through),
            visual_stealth: AtomicBool::new(false),
            visual_alpha: AtomicU8::new(255),
            mouse_captured: AtomicBool::new(false),
            visible: AtomicBool::new(cfg.visible),
            destroyed: AtomicBool::new(false),
            redraw_requested: AtomicBool::new(true),
            cursor: AtomicU32::new(CursorIcon::Default.to_u32()),
            frame_metrics: Mutex::new(None),
            cmd_tx: Mutex::new(cmd_tx.clone()),
            wake_signal: wake_signal.clone(),
        });
        let handle = X11WindowHandle {
            shared: Arc::clone(&shared),
        };
        let native_window = NativeWindow::from_x11(handle);
        let mut state = PlatformState::new(
            cfg,
            Extent::new(u32::from(width), u32::from(height)),
            PresentWaitPolicy::from_extensions(&[]),
        );
        state.pacer.set_high_res_timer_available(true);
        state.pacer.set_display_refresh_hz(initial_refresh_hz);
        let a11y = crate::backend::should_enable_window_a11y(cfg).then(|| {
            let a11y_wake = wake_signal.clone();
            crate::a11y_platform::PlatformA11y::for_linux(
                u64::from(xid),
                Some(Arc::new(move || a11y_wake.signal())),
            )
        });
        Ok(X11ToplevelEntry {
            xid,
            is_ghost: cfg.role == WindowRole::Ghost,
            native_window,
            shared,
            state,
            resizable: cfg.resizable,
            min_width: eff_min_w,
            min_height: eff_min_h,
            max_width: eff_max_w,
            max_height: eff_max_h,
            csd_edge_active: false,
            pending_events: Vec::new(),
            cursor_local: (0.0, 0.0),
            last_pointer_root: (0, 0),
            last_crtc_id: initial_crtc_id,
            accept_file_drops,
            a11y,
        })
    };

    let primary = create_toplevel(&config, &crtc_snapshots)?;
    cursor_cache.apply(&conn, primary.xid, CursorIcon::Default);
    windows.push(primary);
    if let Some(first) = windows.first_mut() {
        app.resumed(&mut first.state, &first.native_window);
    }

    let x11_fd = conn.as_raw_fd();
    let mut pointer_capture = X11PointerCaptureStateMachine::default();

    while !exit_requested && !windows.is_empty() {
        crate::heartbeat::MainLoopHeartbeat::global()
            .set_phase(crate::heartbeat::MainLoopPhase::EventDispatch);
        let woke = wake_pipe.drain();

        // 1. 排空所有待处理 X11 事件（交互缩放期间将高频 MotionNotify 合并为单次 configure_window）
        let mut pending_resize_cfg: Option<(X11WindowId, ScreenRect)> = None;
        while let Ok(Some(event)) = conn.poll_for_event() {
            match event {
                X11Event::ConfigureNotify(ev) => {
                    if let Some(entry) = windows.iter_mut().find(|w| w.xid == ev.window) {
                        let new_w = u32::from(ev.width.max(1));
                        let new_h = u32::from(ev.height.max(1));
                        let prev = entry.native_window.inner_size();
                        if new_w != prev.width || new_h != prev.height {
                            if let Ok(mut sz) = entry.shared.inner_size.lock() {
                                *sz = PhysicalSize::new(new_w, new_h);
                            }
                            push_coalesced_event(
                                &mut entry.pending_events,
                                PlatformEvent::Resized(Extent::new(new_w, new_h)),
                            );
                        }
                        let synthetic = is_x11_synthetic_event(ev.response_type);
                        let translated = if synthetic {
                            None
                        } else {
                            conn.translate_coordinates(ev.window, root, 0, 0)
                                .ok()
                                .and_then(|cookie| cookie.reply().ok())
                                .map(|reply| (reply.dst_x, reply.dst_y))
                        };
                        let root_origin =
                            resolve_x11_configure_root_origin(synthetic, ev.x, ev.y, translated);
                        if let Ok(mut org) = entry.shared.screen_origin.lock() {
                            if *org != root_origin {
                                *org = root_origin;
                                let rect =
                                    ScreenRect::new(root_origin.0, root_origin.1, new_w, new_h);
                                let (crtc_id, hz) =
                                    resolve_x11_window_monitor(rect, &crtc_snapshots);
                                let prev_hz = f32::from_bits(
                                    entry
                                        .shared
                                        .refresh_rate_bits
                                        .swap(hz.to_bits(), Ordering::AcqRel),
                                );
                                entry.state.pacer.set_display_refresh_hz(hz);
                                let monitor_switched =
                                    crtc_id != entry.last_crtc_id || (prev_hz - hz).abs() > 0.25;
                                entry.last_crtc_id = crtc_id;
                                if monitor_switched {
                                    entry.pending_events.push(PlatformEvent::MonitorChanged {
                                        monitor_id: crtc_id.map_or(0, |id| id as isize),
                                    });
                                }
                                push_coalesced_event(
                                    &mut entry.pending_events,
                                    PlatformEvent::Moved {
                                        x: root_origin.0,
                                        y: root_origin.1,
                                    },
                                );
                            }
                        }
                    }
                }
                X11Event::Expose(ev) => {
                    if let Some(entry) = windows.iter_mut().find(|w| w.xid == ev.window) {
                        entry.shared.redraw_requested.store(true, Ordering::Release);
                        entry.state.mark_surface_exposed();
                    }
                }
                X11Event::MapNotify(ev) => {
                    if let Some(entry) = windows.iter_mut().find(|w| w.xid == ev.window) {
                        entry.shared.redraw_requested.store(true, Ordering::Release);
                        entry.state.mark_surface_exposed();
                    }
                }
                X11Event::FocusIn(ev) => {
                    if let Some(entry) = windows.iter_mut().find(|w| w.xid == ev.event) {
                        if let Some(a11y) = entry.a11y.as_mut() {
                            a11y.set_focus(true);
                        }
                        entry
                            .pending_events
                            .push(PlatformEvent::ActiveChanged(true));
                        entry.pending_events.push(PlatformEvent::Focused(true));
                        let _ = conn.convert_selection(
                            entry.xid,
                            atoms.clipboard,
                            atoms.utf8_string,
                            atoms.clipboard_prop,
                            x11rb::CURRENT_TIME,
                        );
                    }
                }
                X11Event::FocusOut(ev) => {
                    if let Some(entry) = windows.iter_mut().find(|w| w.xid == ev.event) {
                        if ev.mode == NotifyMode::GRAB
                            && pointer_capture.on_external_grab_lost(entry.xid)
                        {
                            entry.shared.mouse_captured.store(false, Ordering::Release);
                        }
                        if let Some(a11y) = entry.a11y.as_mut() {
                            a11y.set_focus(false);
                        }
                        entry
                            .pending_events
                            .push(PlatformEvent::ActiveChanged(false));
                        entry.pending_events.push(PlatformEvent::Focused(false));
                    }
                }
                X11Event::KeyPress(ev) => {
                    if let Some(entry) = windows.iter_mut().find(|w| w.xid == ev.event) {
                        let mods = x11_modifiers(ev.state.into());
                        entry
                            .pending_events
                            .push(PlatformEvent::ModifiersChanged(mods));
                        // X11 evdev 键码固定为 Linux evdev + 8
                        let (key, _text) =
                            translate_evdev_key(u32::from(ev.detail.saturating_sub(8)), mods);
                        entry.pending_events.push(PlatformEvent::KeyInput {
                            state: ButtonState::Pressed,
                            key: key.clone(),
                            repeat: false,
                            scan_code: u32::from(ev.detail.saturating_sub(8)),
                            physical_key: Some(key),
                        });
                    }
                }
                X11Event::KeyRelease(ev) => {
                    if let Some(entry) = windows.iter_mut().find(|w| w.xid == ev.event) {
                        let mods = x11_modifiers(ev.state.into());
                        let (key, _text) =
                            translate_evdev_key(u32::from(ev.detail.saturating_sub(8)), mods);
                        entry.pending_events.push(PlatformEvent::KeyInput {
                            state: ButtonState::Released,
                            key: key.clone(),
                            repeat: false,
                            scan_code: u32::from(ev.detail.saturating_sub(8)),
                            physical_key: Some(key),
                        });
                    }
                }
                X11Event::MotionNotify(ev) => {
                    if xdnd_outbound_state.is_active() && xdnd_outbound_source_xid != 0 {
                        let (target, ver) =
                            query_xdnd_target_at_root(&conn, &atoms, root, ev.root_x, ev.root_y);
                        let actions = xdnd_outbound_state
                            .on_pointer_motion(target, ver, ev.root_x, ev.root_y);
                        dispatch_xdnd_source_actions(
                            &conn,
                            &atoms,
                            xdnd_outbound_source_xid,
                            &actions,
                        );
                    }
                    if let Some(res) = &active_resize {
                        let dx = i32::from(ev.root_x) - i32::from(res.start_root_x);
                        let dy = i32::from(ev.root_y) - i32::from(res.start_root_y);
                        let target = compute_interactive_resize_rect_clamped(
                            res.start_rect,
                            res.dir,
                            dx,
                            dy,
                            res.min_w,
                            res.min_h,
                            res.max_w,
                            res.max_h,
                        );
                        pending_resize_cfg = Some((res.xid, target));
                        continue;
                    }
                    if let Some(entry) = windows.iter_mut().find(|w| w.xid == ev.event) {
                        let x = f64::from(ev.event_x);
                        let y = f64::from(ev.event_y);
                        entry.cursor_local = (x, y);
                        entry.last_pointer_root = (ev.root_x, ev.root_y);
                        let size = entry.native_window.inner_size();
                        let is_csd = !entry.native_window.is_decorated();
                        let can_resize =
                            is_csd && entry.resizable && !entry.native_window.is_maximized();
                        if can_resize {
                            if let Some(dir) = csd_resize_direction_at(
                                x,
                                y,
                                f64::from(size.width),
                                f64::from(size.height),
                                X11_CSD_RESIZE_BORDER,
                            ) {
                                entry.csd_edge_active = true;
                                cursor_cache.apply(
                                    &conn,
                                    entry.xid,
                                    cursor_for_resize_direction(dir),
                                );
                            } else if entry.csd_edge_active {
                                entry.csd_edge_active = false;
                                cursor_cache.apply(
                                    &conn,
                                    entry.xid,
                                    entry.native_window.current_cursor(),
                                );
                            }
                        }
                        push_coalesced_event(
                            &mut entry.pending_events,
                            PlatformEvent::CursorMoved { x, y },
                        );
                    } else if let Some(pentry) = popups.values_mut().find(|p| p.xid == ev.event) {
                        push_coalesced_event(
                            &mut pentry.pending_events,
                            PlatformEvent::CursorMoved {
                                x: f64::from(ev.event_x),
                                y: f64::from(ev.event_y),
                            },
                        );
                    }
                }
                X11Event::ButtonPress(ev) => {
                    if let Some(entry) = windows.iter_mut().find(|w| w.xid == ev.event) {
                        entry.last_pointer_root = (ev.root_x, ev.root_y);
                        match ev.detail {
                            4 => entry.pending_events.push(PlatformEvent::MouseWheel {
                                delta_x: 0.0,
                                delta_y: 1.0,
                            }),
                            5 => entry.pending_events.push(PlatformEvent::MouseWheel {
                                delta_x: 0.0,
                                delta_y: -1.0,
                            }),
                            6 => entry.pending_events.push(PlatformEvent::MouseWheel {
                                delta_x: 1.0,
                                delta_y: 0.0,
                            }),
                            7 => entry.pending_events.push(PlatformEvent::MouseWheel {
                                delta_x: -1.0,
                                delta_y: 0.0,
                            }),
                            other => {
                                if let Some(mb) = x11_button_to_mouse(other) {
                                    let is_csd = !entry.native_window.is_decorated();
                                    let can_resize = is_csd
                                        && entry.resizable
                                        && !entry.native_window.is_maximized();
                                    if mb == MouseButton::Left && can_resize {
                                        let size = entry.native_window.inner_size();
                                        if let Some(dir) = csd_resize_direction_at(
                                            f64::from(ev.event_x),
                                            f64::from(ev.event_y),
                                            f64::from(size.width),
                                            f64::from(size.height),
                                            X11_CSD_RESIZE_BORDER,
                                        ) {
                                            let start_rect =
                                                entry.native_window.client_rect_on_screen();
                                            let cid = cursor_cache
                                                .cursor_id(&conn, cursor_for_resize_direction(dir));
                                            let _ = conn.grab_pointer(
                                                false,
                                                entry.xid,
                                                EventMask::POINTER_MOTION
                                                    | EventMask::BUTTON_RELEASE,
                                                GrabMode::ASYNC,
                                                GrabMode::ASYNC,
                                                x11rb::NONE,
                                                cid,
                                                ev.time,
                                            );
                                            let _ = conn.flush();
                                            active_resize = Some(X11ActiveResize {
                                                xid: entry.xid,
                                                dir,
                                                start_root_x: ev.root_x,
                                                start_root_y: ev.root_y,
                                                start_rect,
                                                min_w: entry.min_width,
                                                min_h: entry.min_height,
                                                max_w: entry.max_width,
                                                max_h: entry.max_height,
                                            });
                                            continue;
                                        }
                                    }
                                    entry.pending_events.push(PlatformEvent::MouseInput {
                                        button: mb,
                                        state: ButtonState::Pressed,
                                    });
                                }
                            }
                        }
                    } else if let Some(pentry) = popups.values_mut().find(|p| p.xid == ev.event) {
                        if let Some(mb) = x11_button_to_mouse(ev.detail) {
                            pentry.pending_events.push(PlatformEvent::MouseInput {
                                button: mb,
                                state: ButtonState::Pressed,
                            });
                        }
                    }
                }
                X11Event::ButtonRelease(ev) => {
                    if ev.detail == 1 && xdnd_outbound_state.is_active() {
                        let actions = xdnd_outbound_state.on_pointer_release();
                        if xdnd_outbound_source_xid != 0 {
                            dispatch_xdnd_source_actions(
                                &conn,
                                &atoms,
                                xdnd_outbound_source_xid,
                                &actions,
                            );
                        }
                        let _ = conn.ungrab_pointer(ev.time);
                        let _ = conn.flush();
                    }
                    if ev.detail == 1 && active_resize.take().is_some() {
                        let _ = conn.ungrab_pointer(ev.time);
                        let _ = conn.flush();
                        continue;
                    }
                    if let Some(mb) = x11_button_to_mouse(ev.detail) {
                        if let Some(entry) = windows.iter_mut().find(|w| w.xid == ev.event) {
                            entry.pending_events.push(PlatformEvent::MouseInput {
                                button: mb,
                                state: ButtonState::Released,
                            });
                        } else if let Some(pentry) = popups.values_mut().find(|p| p.xid == ev.event)
                        {
                            pentry.pending_events.push(PlatformEvent::MouseInput {
                                button: mb,
                                state: ButtonState::Released,
                            });
                        }
                    }
                }
                X11Event::ClientMessage(ev) => {
                    let d = ev.data.as_data32();
                    if ev.type_ == atoms.wm_protocols && d[0] == atoms.wm_delete_window {
                        if let Some(entry) = windows.iter_mut().find(|w| w.xid == ev.window) {
                            entry.pending_events.push(PlatformEvent::CloseRequested);
                        }
                    } else if ev.type_ == atoms.xdnd_enter {
                        xdnd_last_pos = None;
                        xdnd_last_hover_state = None;
                        if let Some(entry) = windows
                            .iter_mut()
                            .find(|w| w.xid == ev.window && w.accept_file_drops)
                        {
                            xdnd_source_window = Some(d[0]);
                            let modifiers = entry.state.modifiers;
                            entry.pending_events.push(PlatformEvent::FileHover(
                                crate::window::PlatformFileDropEvent::new(
                                    Vec::new(),
                                    None,
                                    modifiers,
                                ),
                            ));
                        } else {
                            xdnd_source_window = None;
                        }
                    } else if ev.type_ == atoms.xdnd_position {
                        let source = d[0];
                        let root_x = ((d[2] >> 16) & 0xFFFF) as i16;
                        let root_y = (d[2] & 0xFFFF) as i16;
                        let accepted = if let Some(entry) = windows
                            .iter_mut()
                            .find(|w| w.xid == ev.window && w.accept_file_drops)
                        {
                            xdnd_source_window = Some(source);
                            let pos = conn
                                .translate_coordinates(root, ev.window, root_x, root_y)
                                .ok()
                                .and_then(|c| c.reply().ok())
                                .map(|reply| {
                                    crate::drag_bridge::physical_client_to_logical(
                                        i32::from(reply.dst_x),
                                        i32::from(reply.dst_y),
                                        entry.native_window.scale_factor(),
                                    )
                                });
                            let modifiers = entry.state.modifiers;
                            xdnd_last_pos = pos;
                            if !crate::drag_bridge::should_dedup_drag_hover(
                                xdnd_last_hover_state,
                                pos,
                                modifiers,
                            ) {
                                xdnd_last_hover_state = Some((pos, modifiers));
                                entry.pending_events.push(PlatformEvent::FileHover(
                                    crate::window::PlatformFileDropEvent::new(
                                        Vec::new(),
                                        pos,
                                        modifiers,
                                    ),
                                ));
                            }
                            true
                        } else {
                            false
                        };
                        let status = ClientMessageEvent {
                            response_type: x11rb::protocol::xproto::CLIENT_MESSAGE_EVENT,
                            format: 32,
                            sequence: 0,
                            window: source,
                            type_: atoms.xdnd_status,
                            data: ClientMessageData::from([
                                ev.window,
                                u32::from(accepted),
                                0,
                                0,
                                if accepted { atoms.xdnd_action_copy } else { 0 },
                            ]),
                        };
                        let _ = conn.send_event(false, source, EventMask::NO_EVENT, status);
                    } else if ev.type_ == atoms.xdnd_leave {
                        xdnd_source_window = None;
                        xdnd_last_pos = None;
                        xdnd_last_hover_state = None;
                        if let Some(entry) = windows
                            .iter_mut()
                            .find(|w| w.xid == ev.window && w.accept_file_drops)
                        {
                            entry.pending_events.push(PlatformEvent::FileHoverCancelled);
                        }
                    } else if ev.type_ == atoms.xdnd_drop {
                        if windows
                            .iter()
                            .any(|w| w.xid == ev.window && w.accept_file_drops)
                        {
                            let ts = d[2];
                            let _ = conn.convert_selection(
                                ev.window,
                                atoms.xdnd_selection,
                                atoms.uri_list,
                                atoms.xdnd_prop,
                                ts,
                            );
                        }
                    } else if ev.type_ == atoms.xdnd_status {
                        let target_win = d[0];
                        let accepted = (d[1] & 1) != 0;
                        let action_atom = d[4];
                        xdnd_outbound_state.on_xdnd_status(target_win, accepted, action_atom);
                    } else if ev.type_ == atoms.xdnd_finished {
                        let target_win = d[0];
                        let accepted = (d[1] & 1) != 0;
                        let _ = xdnd_outbound_state.on_xdnd_finished(target_win, accepted, 0);
                        let _ = conn.ungrab_pointer(x11rb::CURRENT_TIME);
                        let _ = conn.flush();
                    }
                }
                X11Event::SelectionRequest(ev) => {
                    let mut property = ev.property;
                    if property == x11rb::NONE {
                        property = ev.target;
                    }
                    if ev.target == atoms.targets {
                        let mut supported: Vec<u32> =
                            vec![atoms.targets, atoms.utf8_string, AtomEnum::STRING.into()];
                        if ev.selection == atoms.clipboard && clipboard_has_files {
                            supported.push(atoms.uri_list);
                            supported.push(atoms.gnome_copied_files);
                            supported.push(atoms.kde_cut_selection);
                        }
                        if ev.selection == atoms.clipboard && clipboard_has_image {
                            supported.push(atoms.image_png);
                        }
                        let _ = conn.change_property32(
                            PropMode::REPLACE,
                            ev.requestor,
                            property,
                            AtomEnum::ATOM,
                            &supported,
                        );
                    } else {
                        let payload_bytes: Option<&[u8]> = if ev.selection == atoms.xdnd_selection
                            && ev.target == atoms.uri_list
                        {
                            Some(xdnd_outbound_uri_list.as_bytes())
                        } else if ev.selection == atoms.clipboard
                            && clipboard_has_files
                            && ev.target == atoms.uri_list
                        {
                            Some(clipboard_owned_uri_list.as_bytes())
                        } else if ev.selection == atoms.clipboard
                            && clipboard_has_files
                            && ev.target == atoms.gnome_copied_files
                        {
                            Some(clipboard_owned_gnome_files.as_bytes())
                        } else if ev.selection == atoms.clipboard
                            && clipboard_has_files
                            && ev.target == atoms.kde_cut_selection
                        {
                            Some(clipboard_owned_kde_cut.as_bytes())
                        } else if ev.selection == atoms.clipboard
                            && clipboard_has_image
                            && ev.target == atoms.image_png
                        {
                            Some(clipboard_owned_image_png.as_slice())
                        } else if ev.target == atoms.utf8_string
                            || ev.target == Atom::from(AtomEnum::STRING)
                        {
                            Some(clipboard_owned_text.as_bytes())
                        } else {
                            None
                        };

                        if let Some(payload) = payload_bytes {
                            match incr_transfers.prepare_transfer(
                                ev.requestor,
                                property,
                                ev.target,
                                payload,
                                x11_incr_chunk_size,
                                Instant::now(),
                            ) {
                                IncrDispatchPlan::Direct(bytes) => {
                                    let _ = conn.change_property8(
                                        PropMode::REPLACE,
                                        ev.requestor,
                                        property,
                                        ev.target,
                                        bytes,
                                    );
                                }
                                IncrDispatchPlan::StartIncr { total_bytes } => {
                                    // 仅对外部请求方窗口订阅 PropertyChange，自建窗口已默认开启以避免覆盖事件掩码。
                                    let is_own_window =
                                        windows.iter().any(|w| w.xid == ev.requestor)
                                            || popups.values().any(|p| p.xid == ev.requestor);
                                    if !is_own_window {
                                        let _ = conn.change_window_attributes(
                                            ev.requestor,
                                            &ChangeWindowAttributesAux::new()
                                                .event_mask(EventMask::PROPERTY_CHANGE),
                                        );
                                    }
                                    let _ = conn.change_property32(
                                        PropMode::REPLACE,
                                        ev.requestor,
                                        property,
                                        atoms.incr,
                                        &[total_bytes],
                                    );
                                }
                            }
                        } else {
                            property = x11rb::NONE;
                        }
                    }
                    let notify = SelectionNotifyEvent {
                        response_type: x11rb::protocol::xproto::SELECTION_NOTIFY_EVENT,
                        sequence: 0,
                        time: ev.time,
                        requestor: ev.requestor,
                        selection: ev.selection,
                        target: ev.target,
                        property,
                    };
                    let _ = conn.send_event(false, ev.requestor, EventMask::NO_EVENT, notify);
                    let _ = conn.flush();
                }
                X11Event::SelectionNotify(ev) => {
                    if ev.property == atoms.xdnd_prop {
                        if let Ok(cookie) = conn.get_property(
                            true,
                            ev.requestor,
                            atoms.xdnd_prop,
                            AtomEnum::ANY,
                            0,
                            1024 * 256,
                        ) {
                            if let Ok(reply) = cookie.reply() {
                                if let Ok(raw) = String::from_utf8(reply.value) {
                                    let paths = crate::linux_dnd::decode_uri_list(&raw);
                                    if !paths.is_empty() {
                                        if let Some(entry) =
                                            windows.iter_mut().find(|w| w.xid == ev.requestor)
                                        {
                                            let pos = xdnd_last_pos.take();
                                            xdnd_last_hover_state = None;
                                            let modifiers = entry.state.modifiers;
                                            entry.pending_events.push(PlatformEvent::FileDrop(
                                                crate::window::PlatformFileDropEvent::new(
                                                    paths, pos, modifiers,
                                                ),
                                            ));
                                        }
                                    }
                                }
                            }
                        }
                        if let Some(source) = xdnd_source_window.take() {
                            let finished = ClientMessageEvent {
                                response_type: x11rb::protocol::xproto::CLIENT_MESSAGE_EVENT,
                                format: 32,
                                sequence: 0,
                                window: source,
                                type_: atoms.xdnd_finished,
                                data: ClientMessageData::from([
                                    ev.requestor,
                                    1u32,
                                    atoms.xdnd_action_copy,
                                    0,
                                    0,
                                ]),
                            };
                            let _ = conn.send_event(false, source, EventMask::NO_EVENT, finished);
                        }
                    } else if ev.property == atoms.clipboard_prop {
                        let max_long_len = (crate::clipboard::MAX_CLIPBOARD_BYTES / 4) as u32;
                        if let Ok(cookie) = conn.get_property(
                            true,
                            ev.requestor,
                            atoms.clipboard_prop,
                            AtomEnum::ANY,
                            0,
                            max_long_len,
                        ) && let Ok(reply) = cookie.reply()
                        {
                            if reply.type_ == atoms.incr {
                                // 对端启用 ICCCM INCR 分块传输，初始化接收会话且绝不把 4 字节头写入剪贴板缓存。
                                incr_receives.start_receive(
                                    ev.requestor,
                                    atoms.clipboard_prop,
                                    Instant::now(),
                                );
                                let _ = conn.flush();
                            } else if let Ok(text) = String::from_utf8(reply.value)
                                && let Ok(mut guard) = clipboard_cache.lock()
                            {
                                *guard = Some(text);
                            }
                        }
                    }
                }
                X11Event::PropertyNotify(ev) => {
                    if ev.state == Property::DELETE {
                        if let Some(step) =
                            incr_transfers.on_property_deleted(ev.window, ev.atom, Instant::now())
                        {
                            match step {
                                IncrStep::SendChunk { target_atom, chunk } => {
                                    let _ = conn.change_property8(
                                        PropMode::REPLACE,
                                        ev.window,
                                        ev.atom,
                                        target_atom,
                                        &chunk,
                                    );
                                }
                                IncrStep::Finish { target_atom } => {
                                    let _ = conn.change_property8(
                                        PropMode::REPLACE,
                                        ev.window,
                                        ev.atom,
                                        target_atom,
                                        &[],
                                    );
                                }
                            }
                            let _ = conn.flush();
                        }
                    } else if ev.state == Property::NEW_VALUE
                        && incr_receives.is_active(ev.window, ev.atom)
                    {
                        let max_long_len = (crate::clipboard::MAX_CLIPBOARD_BYTES / 4) as u32;
                        if let Ok(cookie) = conn.get_property(
                            true,
                            ev.window,
                            ev.atom,
                            AtomEnum::ANY,
                            0,
                            max_long_len,
                        ) && let Ok(reply) = cookie.reply()
                        {
                            match incr_receives.on_chunk(
                                ev.window,
                                ev.atom,
                                &reply.value,
                                Instant::now(),
                            ) {
                                IncrReceiveOutcome::Completed(buf) => {
                                    if let Ok(text) = String::from_utf8(buf)
                                        && let Ok(mut guard) = clipboard_cache.lock()
                                    {
                                        *guard = Some(text);
                                    }
                                }
                                IncrReceiveOutcome::More
                                | IncrReceiveOutcome::AbortedOversized
                                | IncrReceiveOutcome::Ignored => {}
                            }
                            let _ = conn.flush();
                        }
                    }
                }
                X11Event::RandrScreenChangeNotify(_) | X11Event::RandrNotify(_) => {
                    crtc_snapshots = query_x11_crtc_refresh_snapshots(&conn, root);
                    let updated_primary_hz = crate::pacing::resolve_display_refresh_hz(
                        crtc_snapshots.first().map(|c| c.refresh_hz),
                    );
                    set_primary_output_metrics(PrimaryOutputMetrics {
                        physical_width: u32::from(root_w.max(1)),
                        physical_height: u32::from(root_h.max(1)),
                        scale_factor: 1.0,
                        refresh_rate_hz: Some(updated_primary_hz),
                    });
                    for entry in &mut windows {
                        let rect = entry.native_window.client_rect_on_screen();
                        let (crtc_id, hz) = resolve_x11_window_monitor(rect, &crtc_snapshots);
                        entry
                            .shared
                            .refresh_rate_bits
                            .store(hz.to_bits(), Ordering::Release);
                        entry.state.pacer.set_display_refresh_hz(hz);
                        entry.last_crtc_id = crtc_id;
                        entry
                            .pending_events
                            .push(PlatformEvent::DisplayTopologyChanged);
                    }
                }
                _ => {}
            }
        }

        if let Some((rxid, target)) = pending_resize_cfg {
            let _ = conn.configure_window(
                rxid,
                &ConfigureWindowAux::new()
                    .x(target.x)
                    .y(target.y)
                    .width(target.width.max(1))
                    .height(target.height.max(1)),
            );
            let _ = conn.flush();
        }

        // 2. 消费应用侧控制命令
        while let Ok(cmd) = cmd_rx.try_recv() {
            match cmd {
                X11Command::SetTitle { window, title } => {
                    set_window_title(&conn, &atoms, window, &title);
                }
                X11Command::SetMinimized { window } => {
                    let ev = ClientMessageEvent {
                        response_type: x11rb::protocol::xproto::CLIENT_MESSAGE_EVENT,
                        format: 32,
                        sequence: 0,
                        window,
                        type_: atoms.wm_change_state,
                        data: ClientMessageData::from([3u32, 0, 0, 0, 0]),
                    };
                    let _ = conn.send_event(
                        false,
                        root,
                        EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY,
                        ev,
                    );
                }
                X11Command::SetMaximized { window, maximized } => {
                    let action = u32::from(maximized);
                    let ev = ClientMessageEvent {
                        response_type: x11rb::protocol::xproto::CLIENT_MESSAGE_EVENT,
                        format: 32,
                        sequence: 0,
                        window,
                        type_: atoms.net_wm_state,
                        data: ClientMessageData::from([
                            action,
                            atoms.net_wm_state_maximized_horz,
                            atoms.net_wm_state_maximized_vert,
                            1,
                            0,
                        ]),
                    };
                    let _ = conn.send_event(
                        false,
                        root,
                        EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY,
                        ev,
                    );
                }
                X11Command::SetFullscreen { window, fullscreen } => {
                    let action = u32::from(fullscreen);
                    let ev = ClientMessageEvent {
                        response_type: x11rb::protocol::xproto::CLIENT_MESSAGE_EVENT,
                        format: 32,
                        sequence: 0,
                        window,
                        type_: atoms.net_wm_state,
                        data: ClientMessageData::from([
                            action,
                            atoms.net_wm_state_fullscreen,
                            0,
                            1,
                            0,
                        ]),
                    };
                    let _ = conn.send_event(
                        false,
                        root,
                        EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY,
                        ev,
                    );
                }
                X11Command::SetVisible { window, visible } => {
                    if visible {
                        let _ = conn.map_window(window);
                        if let Some(entry) = windows.iter_mut().find(|w| w.xid == window) {
                            entry.shared.redraw_requested.store(true, Ordering::Release);
                            entry.state.mark_surface_exposed();
                        }
                    } else {
                        if pointer_capture.on_window_closed_or_unmapped(window)
                            == X11PointerCaptureAction::Ungrab
                        {
                            let _ = conn.ungrab_pointer(x11rb::CURRENT_TIME);
                            if let Some(entry) = windows.iter().find(|w| w.xid == window) {
                                entry.shared.mouse_captured.store(false, Ordering::Release);
                            }
                        }
                        let _ = conn.unmap_window(window);
                    }
                }
                X11Command::SetVisibleNoActivate { window, visible } => {
                    let plan = plan_x11_visible_no_activate(visible);
                    if plan.set_user_time {
                        set_x11_user_time(&conn, &atoms, window, plan.user_time_value);
                    }
                    if plan.map_window {
                        let _ = conn.map_window(window);
                        if let Some(entry) = windows.iter_mut().find(|w| w.xid == window) {
                            entry.shared.redraw_requested.store(true, Ordering::Release);
                            entry.state.mark_surface_exposed();
                        }
                    } else {
                        if pointer_capture.on_window_closed_or_unmapped(window)
                            == X11PointerCaptureAction::Ungrab
                        {
                            let _ = conn.ungrab_pointer(x11rb::CURRENT_TIME);
                            if let Some(entry) = windows.iter().find(|w| w.xid == window) {
                                entry.shared.mouse_captured.store(false, Ordering::Release);
                            }
                        }
                        let _ = conn.unmap_window(window);
                    }
                }
                X11Command::SetAlwaysOnTop { window, topmost } => {
                    let action = u32::from(topmost);
                    let ev = ClientMessageEvent {
                        response_type: x11rb::protocol::xproto::CLIENT_MESSAGE_EVENT,
                        format: 32,
                        sequence: 0,
                        window,
                        type_: atoms.net_wm_state,
                        data: ClientMessageData::from([action, atoms.net_wm_state_above, 0, 1, 0]),
                    };
                    let _ = conn.send_event(
                        false,
                        root,
                        EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY,
                        ev,
                    );
                }
                X11Command::SetClickThrough {
                    window,
                    click_through,
                } => {
                    set_x11_click_through(&conn, window, click_through);
                }
                X11Command::SetVisualStealth {
                    window,
                    stealth,
                    explicit_click_through,
                    fallback_alpha_u8,
                } => {
                    // 全程不调用 `unmap_window`，通过零透明度与空输入区域隐身以保留指针抓取。
                    if stealth {
                        set_x11_window_opacity(&conn, &atoms, window, Some(0));
                        set_x11_click_through(&conn, window, true);
                    } else {
                        let restored = if fallback_alpha_u8 < 255 {
                            Some(
                                ((u64::from(fallback_alpha_u8) * u64::from(u32::MAX)) / 255) as u32,
                            )
                        } else {
                            None
                        };
                        set_x11_window_opacity(&conn, &atoms, window, restored);
                        set_x11_click_through(&conn, window, explicit_click_through);
                    }
                }
                X11Command::SetVisualOpacity { window, alpha_u8 } => {
                    let opacity_prop = if alpha_u8 < 255 {
                        Some(((u64::from(alpha_u8) * u64::from(u32::MAX)) / 255) as u32)
                    } else {
                        None
                    };
                    set_x11_window_opacity(&conn, &atoms, window, opacity_prop);
                }
                X11Command::SetMouseCapture { window } => {
                    let prev_owner = pointer_capture.owner();
                    if let X11PointerCaptureAction::Grab(target) =
                        pointer_capture.request_capture(window)
                    {
                        if let Some(old_xid) = prev_owner.filter(|&id| id != target)
                            && let Some(old_entry) = windows.iter().find(|w| w.xid == old_xid)
                        {
                            old_entry
                                .shared
                                .mouse_captured
                                .store(false, Ordering::Release);
                        }
                        let grab_mask = EventMask::POINTER_MOTION
                            | EventMask::BUTTON_PRESS
                            | EventMask::BUTTON_RELEASE
                            | EventMask::ENTER_WINDOW
                            | EventMask::LEAVE_WINDOW;
                        let succeeded = conn
                            .grab_pointer(
                                false,
                                target,
                                grab_mask,
                                GrabMode::ASYNC,
                                GrabMode::ASYNC,
                                x11rb::NONE,
                                x11rb::NONE,
                                x11rb::CURRENT_TIME,
                            )
                            .ok()
                            .and_then(|cookie| cookie.reply().ok())
                            .is_some_and(|reply| reply.status == GrabStatus::SUCCESS);
                        let captured = pointer_capture.on_grab_reply(target, succeeded);
                        if let Some(entry) = windows.iter().find(|w| w.xid == target) {
                            entry
                                .shared
                                .mouse_captured
                                .store(captured, Ordering::Release);
                        }
                    }
                }
                X11Command::ReleaseMouseCapture { window } => {
                    if pointer_capture.release_capture(window) == X11PointerCaptureAction::Ungrab {
                        let _ = conn.ungrab_pointer(x11rb::CURRENT_TIME);
                    }
                    if let Some(entry) = windows.iter().find(|w| w.xid == window) {
                        entry.shared.mouse_captured.store(false, Ordering::Release);
                    }
                }
                X11Command::SetWindowRegion { window, region } => {
                    set_x11_window_region(&conn, window, region.as_ref());
                }
                X11Command::SetOuterPosition { window, x, y } => {
                    let _ = conn.configure_window(window, &ConfigureWindowAux::new().x(x).y(y));
                }
                X11Command::SetInnerSize {
                    window,
                    width,
                    height,
                } => {
                    let _ = conn.configure_window(
                        window,
                        &ConfigureWindowAux::new()
                            .width(width.max(1))
                            .height(height.max(1)),
                    );
                }
                X11Command::SetOuterRect { window, rect } => {
                    let _ = conn.configure_window(
                        window,
                        &ConfigureWindowAux::new()
                            .x(rect.x)
                            .y(rect.y)
                            .width(rect.width.max(1))
                            .height(rect.height.max(1)),
                    );
                }
                X11Command::SetMinSize { window, min_size } => {
                    if let Some(entry) = windows.iter_mut().find(|w| w.xid == window) {
                        let (w, h) = min_size.unwrap_or((0, 0));
                        entry.min_width = w;
                        entry.min_height = h;
                        let scale = entry.native_window.scale_factor();
                        apply_x11_wm_normal_hints(
                            &conn,
                            entry.xid,
                            entry.min_width,
                            entry.min_height,
                            entry.max_width,
                            entry.max_height,
                            scale,
                        );
                    }
                }
                X11Command::SetMaxSize { window, max_size } => {
                    if let Some(entry) = windows.iter_mut().find(|w| w.xid == window) {
                        match max_size {
                            Some((w, h)) => {
                                entry.max_width = (w > 0).then_some(w);
                                entry.max_height = (h > 0).then_some(h);
                            }
                            None => {
                                entry.max_width = None;
                                entry.max_height = None;
                            }
                        }
                        let scale = entry.native_window.scale_factor();
                        apply_x11_wm_normal_hints(
                            &conn,
                            entry.xid,
                            entry.min_width,
                            entry.min_height,
                            entry.max_width,
                            entry.max_height,
                            scale,
                        );
                    }
                }
                X11Command::SetCursor { window, cursor } => {
                    cursor_cache.apply(&conn, window, cursor);
                }
                X11Command::DragWindow { window } => {
                    let (rx, ry) = windows
                        .iter()
                        .find(|w| w.xid == window)
                        .map_or((0, 0), |w| w.last_pointer_root);
                    send_net_wm_moveresize(&conn, root, &atoms, window, rx, ry, 8);
                }
                X11Command::DragResizeWindow { window, direction } => {
                    if let Some(entry) = windows.iter().find(|w| w.xid == window) {
                        let (rx, ry) = entry.last_pointer_root;
                        let start_rect = entry.native_window.client_rect_on_screen();
                        let cid =
                            cursor_cache.cursor_id(&conn, cursor_for_resize_direction(direction));
                        let _ = conn.grab_pointer(
                            false,
                            entry.xid,
                            EventMask::POINTER_MOTION | EventMask::BUTTON_RELEASE,
                            GrabMode::ASYNC,
                            GrabMode::ASYNC,
                            x11rb::NONE,
                            cid,
                            x11rb::CURRENT_TIME,
                        );
                        let _ = conn.flush();
                        active_resize = Some(X11ActiveResize {
                            xid: entry.xid,
                            dir: direction,
                            start_root_x: rx,
                            start_root_y: ry,
                            start_rect,
                            min_w: entry.min_width,
                            min_h: entry.min_height,
                            max_w: entry.max_width,
                            max_h: entry.max_height,
                        });
                    }
                }
                X11Command::RequestClose { window } => {
                    if let Some(entry) = windows.iter_mut().find(|w| w.xid == window) {
                        entry.pending_events.push(PlatformEvent::CloseRequested);
                    }
                }
                X11Command::RequestRedraw { window } => {
                    if let Some(entry) = windows.iter_mut().find(|w| w.xid == window) {
                        entry.shared.redraw_requested.store(true, Ordering::Release);
                    }
                }
                X11Command::ClipboardWrite { text } => {
                    clipboard_owned_text = text;
                    clipboard_has_files = false;
                    clipboard_has_image = false;
                    if let Some(first) = windows.first() {
                        let _ = conn.set_selection_owner(
                            first.xid,
                            atoms.clipboard,
                            x11rb::CURRENT_TIME,
                        );
                    }
                }
                X11Command::ClipboardWriteFiles {
                    uri_list,
                    gnome_copied_files,
                    kde_cut_selection,
                } => {
                    clipboard_owned_uri_list = uri_list;
                    clipboard_owned_gnome_files = gnome_copied_files;
                    clipboard_owned_kde_cut = kde_cut_selection;
                    clipboard_has_files = true;
                    clipboard_has_image = false;
                    if let Some(first) = windows.first() {
                        let _ = conn.set_selection_owner(
                            first.xid,
                            atoms.clipboard,
                            x11rb::CURRENT_TIME,
                        );
                    }
                }
                X11Command::ClipboardWriteImage { png_bytes } => {
                    clipboard_owned_image_png = png_bytes;
                    clipboard_has_files = false;
                    clipboard_has_image = true;
                    if let Some(first) = windows.first() {
                        let _ = conn.set_selection_owner(
                            first.xid,
                            atoms.clipboard,
                            x11rb::CURRENT_TIME,
                        );
                    }
                }
                X11Command::ThemeChanged { dark } => {
                    for entry in &mut windows {
                        entry
                            .pending_events
                            .push(PlatformEvent::ThemeChanged { dark });
                    }
                }
                X11Command::SystemAccentChanged { color } => {
                    for entry in &mut windows {
                        entry
                            .pending_events
                            .push(PlatformEvent::SystemAccentChanged { color });
                    }
                }
                X11Command::SystemSession(event) => {
                    for entry in &mut windows {
                        entry
                            .pending_events
                            .push(PlatformEvent::SystemSession(event));
                    }
                }
                X11Command::StartOutboundFileDrag { uri_list } => {
                    xdnd_outbound_uri_list = uri_list;
                    if let Some(first) = windows.first() {
                        let source_xid = first.xid;
                        xdnd_outbound_source_xid = source_xid;
                        let excluded: Vec<u32> = windows
                            .iter()
                            .filter(|w| w.is_ghost)
                            .map(|w| w.xid)
                            .collect();
                        xdnd_outbound_state.begin(source_xid, excluded);
                        let _ = conn.set_selection_owner(
                            source_xid,
                            atoms.xdnd_selection,
                            x11rb::CURRENT_TIME,
                        );
                        let _ = conn.grab_pointer(
                            false,
                            root,
                            EventMask::POINTER_MOTION | EventMask::BUTTON_RELEASE,
                            GrabMode::ASYNC,
                            GrabMode::ASYNC,
                            x11rb::NONE,
                            x11rb::NONE,
                            x11rb::CURRENT_TIME,
                        );
                        let _ = conn.flush();
                    }
                }
            }
        }

        // 3. 派发顶层窗口事件；关闭请求交由应用层拦截或通过 `take_window_close_requests` 放行。
        for entry in windows.iter_mut() {
            let events = std::mem::take(&mut entry.pending_events);
            let ev_now = Instant::now();
            entry
                .state
                .set_pointer_captured(entry.native_window.has_mouse_capture());
            for ev in events {
                let derived = apply(&mut entry.state, &ev, ev_now);
                for out_ev in derived {
                    if app.event(&mut entry.state, &entry.native_window, out_ev) == Flow::Exit {
                        exit_requested = true;
                        break;
                    }
                }
                if exit_requested {
                    break;
                }
            }
            if exit_requested {
                break;
            }
        }
        if exit_requested {
            break;
        }

        // 4. 派发越界弹出窗事件
        let pids: Vec<u64> = popups.keys().copied().collect();
        for pid in pids {
            if let Some(pentry) = popups.get_mut(&pid) {
                let events = std::mem::take(&mut pentry.pending_events);
                let ev_now = Instant::now();
                for ev in events {
                    let derived = apply(&mut pentry.state, &ev, ev_now);
                    for out_ev in derived {
                        if app.event(&mut pentry.state, &pentry.native_window, out_ev) == Flow::Exit
                        {
                            exit_requested = true;
                            break;
                        }
                    }
                    if exit_requested {
                        break;
                    }
                }
            }
        }
        if exit_requested {
            break;
        }

        // 5. 处理应用请求的新副窗与关闭请求
        while let Some(new_cfg) = app.take_window_request() {
            if let Ok(entry) = create_toplevel(&new_cfg, &crtc_snapshots) {
                windows.push(entry);
                if let Some(last) = windows.last_mut() {
                    app.window_created(&mut last.state, &last.native_window);
                }
            }
        }
        for close_id in app.take_window_close_requests() {
            if let Some(pos) = windows.iter().position(|w| u64::from(w.xid) == close_id.0) {
                let target_xid = windows[pos].xid;
                let owned_pids: Vec<u64> = popups
                    .iter()
                    .filter(|(_, p)| p.owner_xid == target_xid)
                    .map(|(&pid, _)| pid)
                    .collect();
                for pid in owned_pids {
                    if let Some(pentry) = popups.remove(&pid) {
                        pentry.shared.destroyed.store(true, Ordering::Release);
                        app.window_closing(&pentry.native_window);
                        let _ = conn.destroy_window(pentry.xid);
                    }
                }
                let entry = windows.remove(pos);
                if pointer_capture.on_window_closed_or_unmapped(entry.xid)
                    == X11PointerCaptureAction::Ungrab
                {
                    let _ = conn.ungrab_pointer(x11rb::CURRENT_TIME);
                }
                entry.shared.mouse_captured.store(false, Ordering::Release);
                entry.shared.destroyed.store(true, Ordering::Release);
                cursor_cache.remove_window(entry.xid);
                app.window_closing(&entry.native_window);
                let _ = conn.destroy_window(entry.xid);
            }
        }
        for (sync_id, sync) in app.take_pending_floating_syncs() {
            if let Some(entry) = windows.iter_mut().find(|w| u64::from(w.xid) == sync_id.0) {
                crate::backend::apply_floating_live_sync(&entry.native_window, sync);
                if sync.visible == Some(true)
                    || sync.visual_stealth == Some(false)
                    || sync.visual_alpha.is_some()
                    || sync.outer_rect.is_some()
                    || sync.request_redraw
                {
                    entry.state.pacer.request_frame(Instant::now());
                }
            }
        }

        for (sync_id, sync) in app.take_pending_shield_syncs() {
            if let Some(entry) = windows.iter_mut().find(|w| u64::from(w.xid) == sync_id.0) {
                crate::backend::apply_content_shield_live_sync(
                    &entry.native_window,
                    &mut entry.state,
                    &sync,
                );
            }
        }

        // 6. 同步 X11 无激活越界弹出窗（XRandR 工作区夹紧 + ToolTip 鼠标穿透）
        for (pid, pcfg) in app.take_popup_sync_requests() {
            let owner_xid = windows
                .iter()
                .find(|w| u64::from(w.xid) == pcfg.owner.0)
                .or_else(|| windows.first())
                .map_or(root, |w| w.xid);
            let work = query_work_area_for_point(
                &conn,
                root,
                root_w,
                root_h,
                &atoms,
                pcfg.screen_rect.x,
                pcfg.screen_rect.y,
            );
            let placed = place_x11_popup_in_work_area(pcfg.anchor_rect, pcfg.screen_rect, work);
            if let Some(existing) = popups.get_mut(&pid) {
                let _ = conn.configure_window(
                    existing.xid,
                    &ConfigureWindowAux::new()
                        .x(placed.x)
                        .y(placed.y)
                        .width(placed.width.max(1))
                        .height(placed.height.max(1)),
                );
                if let Ok(mut org) = existing.shared.screen_origin.lock() {
                    *org = (placed.x, placed.y);
                }
                if let Ok(mut sz) = existing.shared.inner_size.lock() {
                    *sz = PhysicalSize::new(placed.width.max(1), placed.height.max(1));
                }
            } else if let Ok(pxid) = conn.generate_id() {
                let aux = CreateWindowAux::new().override_redirect(1).event_mask(
                    EventMask::EXPOSURE
                        | EventMask::BUTTON_PRESS
                        | EventMask::BUTTON_RELEASE
                        | EventMask::POINTER_MOTION,
                );
                if conn
                    .create_window(
                        COPY_DEPTH_FROM_PARENT,
                        pxid,
                        root,
                        placed.x.clamp(i32::from(i16::MIN), i32::from(i16::MAX)) as i16,
                        placed.y.clamp(i32::from(i16::MIN), i32::from(i16::MAX)) as i16,
                        placed.width.clamp(1, u32::from(u16::MAX)) as u16,
                        placed.height.clamp(1, u32::from(u16::MAX)) as u16,
                        0,
                        WindowClass::INPUT_OUTPUT,
                        0,
                        &aux,
                    )
                    .is_ok()
                {
                    if pcfg.click_through {
                        if let Ok(region_id) = conn.generate_id() {
                            let empty: [Rectangle; 0] = [];
                            if conn.xfixes_create_region(region_id, &empty).is_ok() {
                                let _ = conn.xfixes_set_window_shape_region(
                                    pxid,
                                    x11rb::protocol::shape::SK::INPUT,
                                    0,
                                    0,
                                    region_id,
                                );
                                let _ = conn.xfixes_destroy_region(region_id);
                            }
                        }
                    }
                    let _ = conn.map_window(pxid);
                    let pshared = Arc::new(X11WindowShared {
                        xid: pxid,
                        screen_num: screen_num as i32,
                        xcb_conn_ptr,
                        decorated: false,
                        popup_id: Some(pid),
                        inner_size: Mutex::new(PhysicalSize::new(
                            placed.width.max(1),
                            placed.height.max(1),
                        )),
                        screen_origin: Mutex::new((placed.x, placed.y)),
                        scale_bits: AtomicU64::new(1.0_f64.to_bits()),
                        refresh_rate_bits: AtomicU32::new(
                            resolve_x11_window_refresh_hz(placed, &crtc_snapshots).to_bits(),
                        ),
                        maximized: AtomicBool::new(false),
                        fullscreen: AtomicBool::new(false),
                        always_on_top: AtomicBool::new(false),
                        click_through: AtomicBool::new(pcfg.click_through),
                        visual_stealth: AtomicBool::new(false),
                        visual_alpha: AtomicU8::new(255),
                        mouse_captured: AtomicBool::new(false),
                        visible: AtomicBool::new(true),
                        destroyed: AtomicBool::new(false),
                        redraw_requested: AtomicBool::new(true),
                        cursor: AtomicU32::new(CursorIcon::Default.to_u32()),
                        frame_metrics: Mutex::new(None),
                        cmd_tx: Mutex::new(cmd_tx.clone()),
                        wake_signal: wake_signal.clone(),
                    });
                    let pnative = NativeWindow::from_x11(X11WindowHandle {
                        shared: Arc::clone(&pshared),
                    });
                    let mut pstate = PlatformState::new(
                        &WindowConfig::default()
                            .with_size(placed.width.max(1), placed.height.max(1)),
                        Extent::new(placed.width.max(1), placed.height.max(1)),
                        PresentWaitPolicy::from_extensions(&[]),
                    );
                    pstate.pacer.set_high_res_timer_available(true);
                    pstate
                        .pacer
                        .set_display_refresh_hz(resolve_x11_window_refresh_hz(
                            placed,
                            &crtc_snapshots,
                        ));
                    let mut entry = X11PopupEntry {
                        xid: pxid,
                        owner_xid,
                        native_window: pnative,
                        shared: pshared,
                        state: pstate,
                        pending_events: Vec::new(),
                    };
                    app.window_created(&mut entry.state, &entry.native_window);
                    popups.insert(pid, entry);
                }
            }
        }
        for close_pid in app.take_popup_close_requests() {
            if let Some(pentry) = popups.remove(&close_pid) {
                pentry.shared.destroyed.store(true, Ordering::Release);
                app.window_closing(&pentry.native_window);
                let _ = conn.destroy_window(pentry.xid);
            }
        }

        // 7. 出帧与休眠等待
        crate::heartbeat::MainLoopHeartbeat::global()
            .set_phase(crate::heartbeat::MainLoopPhase::Rendering);
        let frame_now = Instant::now();
        let app_wake_due = app.next_wake().is_some_and(|t| t <= frame_now);
        for entry in &mut windows {
            if entry.state.pacer.is_suspended() {
                // 0 FPS 休眠态收到跨线程唤醒（如托盘事件）时执行一次无提交驱动，供应用排空事件或恢复窗口。
                if woke {
                    if app.frame(&mut entry.state, &entry.native_window) == Flow::Exit {
                        exit_requested = true;
                        break;
                    }
                    if !entry.state.pacer.is_suspended() {
                        entry.state.pacer.request_frame(Instant::now());
                    }
                }
                continue;
            }
            let redraw = entry.shared.redraw_requested.swap(false, Ordering::AcqRel);
            let mut should_render = crate::pacing::evaluate_window_render_gate(
                &mut entry.state.pacer,
                redraw || woke,
                app_wake_due,
                frame_now,
            );
            if !should_render && entry.state.pacer.within_spin_lead(frame_now) {
                let hit = entry.state.pacer.spin_to_deadline();
                should_render = entry.state.pacer.should_render(hit);
            }
            if should_render {
                entry.state.pacer.clear_pending_frame();
                if let Some(a11y) = entry.a11y.as_mut() {
                    let rect = entry.native_window.client_rect_on_screen();
                    a11y.set_window_bounds(crate::a11y_linux::A11yWindowBounds::new(
                        f64::from(rect.x),
                        f64::from(rect.y),
                        f64::from(rect.width),
                        f64::from(rect.height),
                    ));
                    if crate::a11y_platform::pump_platform_a11y(
                        &mut app,
                        a11y,
                        &mut entry.state,
                        &entry.native_window,
                    ) == Flow::Exit
                    {
                        exit_requested = true;
                        break;
                    }
                }
                if app.frame(&mut entry.state, &entry.native_window) == Flow::Exit {
                    exit_requested = true;
                    break;
                }
            }
        }
        if exit_requested {
            break;
        }
        for pentry in popups.values_mut() {
            if !pentry.state.pacer.is_suspended() {
                let redraw = pentry.shared.redraw_requested.swap(false, Ordering::AcqRel);
                if crate::pacing::evaluate_window_render_gate(
                    &mut pentry.state.pacer,
                    redraw,
                    app_wake_due,
                    frame_now,
                ) {
                    pentry.state.pacer.clear_pending_frame();
                    let _ = app.frame(&mut pentry.state, &pentry.native_window);
                }
            }
        }
        let sleep_now = Instant::now();
        for entry in &mut windows {
            if entry.shared.redraw_requested.swap(false, Ordering::AcqRel) {
                entry.state.pacer.request_frame(sleep_now);
            }
        }
        for pentry in popups.values_mut() {
            if pentry.shared.redraw_requested.swap(false, Ordering::AcqRel) {
                pentry.state.pacer.request_frame(sleep_now);
            }
        }
        let min_wait = crate::pacing::compute_global_next_wake(
            windows
                .iter()
                .map(|w| &w.state.pacer)
                .chain(popups.values().map(|p| &p.state.pacer)),
            app.next_wake(),
            sleep_now,
        )
        .map(|t| t.saturating_duration_since(sleep_now));
        let _ = conn.flush();
        let has_pending = windows.iter().any(|w| !w.pending_events.is_empty());
        if !has_pending {
            crate::heartbeat::MainLoopHeartbeat::global()
                .set_phase(crate::heartbeat::MainLoopPhase::IdleSleep);
            wait_x11_or_deadline(x11_fd, wake_pipe.read_fd, min_wait);
            crate::heartbeat::MainLoopHeartbeat::global()
                .set_phase(crate::heartbeat::MainLoopPhase::EventDispatch);
        }
    }

    // 严格遵守 Vulkan 表面销毁顺序：先通知应用销毁所有 `VkSurfaceKHR`，再销毁 X11 窗口与连接。
    for (_, pentry) in popups.drain() {
        pentry.shared.destroyed.store(true, Ordering::Release);
        app.window_closing(&pentry.native_window);
        let _ = conn.destroy_window(pentry.xid);
    }
    for entry in windows.drain(..) {
        entry.shared.destroyed.store(true, Ordering::Release);
        app.window_closing(&entry.native_window);
        let _ = conn.destroy_window(entry.xid);
    }
    cursor_cache.destroy_all(&conn);
    let _ = conn.flush();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::window::{WindowRegionPoint, WindowRegionRect};

    #[test]
    fn x11_region_rectangles_none_and_all_degenerate_yield_empty() {
        assert!(build_x11_region_rectangles(None).is_empty());
        assert!(build_x11_region_rectangles(Some(&WindowRegion::default())).is_empty());

        let degenerate = WindowRegion::from_shapes([
            WindowRegionShape::Rect(WindowRegionRect::new(0, 0, 0, 100)),
            WindowRegionShape::Rect(WindowRegionRect::new(0, 0, 100, 0)),
            WindowRegionShape::Polygon(Vec::new()),
            WindowRegionShape::Polygon(vec![WindowRegionPoint::new(10, 10)]),
            WindowRegionShape::Polygon(vec![
                WindowRegionPoint::new(0, 0),
                WindowRegionPoint::new(40, 40),
            ]),
            // 水平共线（外接矩形高度为 0）与垂直共线（外接矩形宽度为 0）均应被过滤。
            WindowRegionShape::Polygon(vec![
                WindowRegionPoint::new(0, 12),
                WindowRegionPoint::new(50, 12),
                WindowRegionPoint::new(100, 12),
            ]),
            WindowRegionShape::Polygon(vec![
                WindowRegionPoint::new(8, -20),
                WindowRegionPoint::new(8, 0),
                WindowRegionPoint::new(8, 40),
            ]),
            WindowRegionShape::Polygon(vec![
                WindowRegionPoint::new(5, 5),
                WindowRegionPoint::new(5, 5),
                WindowRegionPoint::new(5, 5),
            ]),
        ]);
        assert!(build_x11_region_rectangles(Some(&degenerate)).is_empty());
    }

    #[test]
    fn x11_region_rectangles_clamps_rect_coords_and_dimensions() {
        let region = WindowRegion::from_rects([
            WindowRegionRect::new(12, -24, 300, 180),
            WindowRegionRect::new(i32::MIN, i32::MAX, u32::MAX, 100_000),
            WindowRegionRect::new(i32::from(i16::MIN) - 1, i32::from(i16::MAX) + 1, 1, 1),
        ]);

        let rects = build_x11_region_rectangles(Some(&region));
        let actual: Vec<(i16, i16, u16, u16)> = rects
            .iter()
            .map(|r| (r.x, r.y, r.width, r.height))
            .collect();
        assert_eq!(
            actual,
            vec![
                (12, -24, 300, 180),
                (i16::MIN, i16::MAX, u16::MAX, u16::MAX),
                (i16::MIN, i16::MAX, 1, 1),
            ]
        );
    }

    #[test]
    fn x11_region_rectangles_computes_polygon_bounding_box_with_i64_span_and_mixed_shapes() {
        let region = WindowRegion::from_shapes([
            WindowRegionShape::Rect(WindowRegionRect::new(0, 0, 0, 10)),
            WindowRegionShape::Rect(WindowRegionRect::new(20, 30, 80, 40)),
            WindowRegionShape::Polygon(vec![
                WindowRegionPoint::new(0, 0),
                WindowRegionPoint::new(10, 10),
            ]),
            WindowRegionShape::Polygon(vec![
                WindowRegionPoint::new(-30, 10),
                WindowRegionPoint::new(50, -15),
                WindowRegionPoint::new(10, 65),
            ]),
            // 跨越 i32::MIN 与 i32::MAX 的多边形必须通过 i64 差值避免溢出并夹逼至 u16::MAX。
            WindowRegionShape::Polygon(vec![
                WindowRegionPoint::new(i32::MIN, i32::MIN),
                WindowRegionPoint::new(i32::MAX, i32::MIN),
                WindowRegionPoint::new(0, i32::MAX),
            ]),
        ]);

        let rects = build_x11_region_rectangles(Some(&region));
        let actual: Vec<(i16, i16, u16, u16)> = rects
            .iter()
            .map(|r| (r.x, r.y, r.width, r.height))
            .collect();
        assert_eq!(
            actual,
            vec![
                (20, 30, 80, 40),
                (-30, -15, 80, 80),
                (i16::MIN, i16::MIN, u16::MAX, u16::MAX),
            ]
        );
    }

    #[test]
    fn x11_incr_chunk_size_clamps_normal_and_small_request_limits() {
        // 常规大上限夹逼至 256 KiB，中等上限按 1/4 计算，256 KiB 上限夹逼至 64 KiB。
        assert_eq!(
            compute_x11_incr_chunk_size(4 * 1024 * 1024),
            X11_INCR_MAX_CHUNK_BYTES
        );
        assert_eq!(compute_x11_incr_chunk_size(512 * 1024), 128 * 1024);
        assert_eq!(
            compute_x11_incr_chunk_size(256 * 1024),
            X11_INCR_MIN_CHUNK_BYTES
        );
        // 极端小请求上限必须预留 24 字节 ChangeProperty 协议头，最小不少于 1 字节。
        assert_eq!(compute_x11_incr_chunk_size(4096), 4096 - 24);
        assert_eq!(compute_x11_incr_chunk_size(24), 1);
        assert_eq!(compute_x11_incr_chunk_size(0), 1);
    }

    #[test]
    fn x11_incr_transfer_small_payload_uses_direct_plan() {
        let mut manager = IncrTransferManager::new();
        let now = Instant::now();
        let payload = b"short clipboard text";
        // 小于或等于分块阈值均应直写，不建立活跃 INCR 会话。
        assert_eq!(
            manager.prepare_transfer(10, 20, 30, payload, 64, now),
            IncrDispatchPlan::Direct(payload)
        );
        assert_eq!(
            manager.prepare_transfer(10, 20, 30, payload, payload.len(), now),
            IncrDispatchPlan::Direct(payload)
        );
        assert_eq!(manager.on_property_deleted(10, 20, now), None);
    }

    #[test]
    fn x11_incr_transfer_large_payload_streams_chunks_then_finishes() {
        let mut manager = IncrTransferManager::new();
        let t0 = Instant::now();
        let payload: Vec<u8> = (0u8..250).collect();
        assert_eq!(
            manager.prepare_transfer(100, 200, 300, &payload, 100, t0),
            IncrDispatchPlan::StartIncr { total_bytes: 250 }
        );

        // 连续 3 次 PropertyNotify(DELETE) 分别产出 100、100、50 字节分块，第 4 次产出 Finish。
        let mut collected = Vec::new();
        for expected_len in [100usize, 100, 50] {
            match manager.on_property_deleted(100, 200, t0 + Duration::from_millis(10)) {
                Some(IncrStep::SendChunk { target_atom, chunk }) => {
                    assert_eq!(target_atom, 300);
                    assert_eq!(chunk.len(), expected_len);
                    collected.extend_from_slice(&chunk);
                }
                other => panic!("expected SendChunk, got {other:?}"),
            }
        }
        assert_eq!(collected, payload);
        assert_eq!(
            manager.on_property_deleted(100, 200, t0 + Duration::from_millis(20)),
            Some(IncrStep::Finish { target_atom: 300 })
        );
        // 终止后再次收到 DELETE 应被忽略。
        assert_eq!(
            manager.on_property_deleted(100, 200, t0 + Duration::from_millis(30)),
            None
        );
    }

    #[test]
    fn x11_incr_transfer_purges_expired_sessions() {
        let mut manager = IncrTransferManager::new();
        let t0 = Instant::now();
        let payload = vec![b'a'; 128];
        assert_eq!(
            manager.prepare_transfer(1, 2, 3, &payload, 32, t0),
            IncrDispatchPlan::StartIncr { total_bytes: 128 }
        );
        // 未达 30 秒超时时不应被清理。
        assert_eq!(manager.purge_expired(t0 + Duration::from_secs(29)), 0);
        // 达到 30 秒超时后应被清理且后续 DELETE 返回 None。
        assert_eq!(manager.purge_expired(t0 + Duration::from_secs(30)), 1);
        assert_eq!(
            manager.on_property_deleted(1, 2, t0 + Duration::from_secs(30)),
            None
        );
    }

    #[test]
    fn x11_incr_transfer_evicts_oldest_when_max_concurrent_reached() {
        let mut manager = IncrTransferManager::new();
        let t0 = Instant::now();
        let payload = vec![b'x'; 64];
        // 填满默认 8 个并发发送槽位。
        for i in 1..=8u32 {
            assert_eq!(
                manager.prepare_transfer(
                    i,
                    10,
                    20,
                    &payload,
                    16,
                    t0 + Duration::from_millis(u64::from(i)),
                ),
                IncrDispatchPlan::StartIncr { total_bytes: 64 }
            );
        }
        // 第 9 个并发会话进入时，应淘汰最老的会话（window = 1）。
        assert_eq!(
            manager.prepare_transfer(9, 10, 20, &payload, 16, t0 + Duration::from_millis(9)),
            IncrDispatchPlan::StartIncr { total_bytes: 64 }
        );
        assert_eq!(
            manager.on_property_deleted(1, 10, t0 + Duration::from_millis(10)),
            None
        );
        assert!(matches!(
            manager.on_property_deleted(2, 10, t0 + Duration::from_millis(10)),
            Some(IncrStep::SendChunk { .. })
        ));
        assert!(matches!(
            manager.on_property_deleted(9, 10, t0 + Duration::from_millis(10)),
            Some(IncrStep::SendChunk { .. })
        ));
    }

    #[test]
    fn x11_incr_receive_reassembles_chunks_until_empty_terminator() {
        let mut receiver = IncrReceiveManager::new();
        let t0 = Instant::now();
        receiver.start_receive(7, 42, t0);
        assert!(receiver.is_active(7, 42));

        assert_eq!(
            receiver.on_chunk(7, 42, b"hello ", t0 + Duration::from_millis(5)),
            IncrReceiveOutcome::More
        );
        assert_eq!(
            receiver.on_chunk(7, 42, b"world", t0 + Duration::from_millis(10)),
            IncrReceiveOutcome::More
        );
        // 收到 0 字节终止块后输出完整字节流并结束会话。
        assert_eq!(
            receiver.on_chunk(7, 42, &[], t0 + Duration::from_millis(15)),
            IncrReceiveOutcome::Completed(b"hello world".to_vec())
        );
        assert!(!receiver.is_active(7, 42));
        assert_eq!(
            receiver.on_chunk(7, 42, b"extra", t0 + Duration::from_millis(20)),
            IncrReceiveOutcome::Ignored
        );
    }

    #[test]
    fn x11_incr_receive_aborts_when_payload_exceeds_max_bytes() {
        let mut receiver = IncrReceiveManager::with_limits(Duration::from_secs(30), 10);
        let t0 = Instant::now();
        receiver.start_receive(8, 99, t0);

        assert_eq!(
            receiver.on_chunk(8, 99, b"123456", t0 + Duration::from_millis(1)),
            IncrReceiveOutcome::More
        );
        // 累计 11 字节超过 10 字节上限，立即中止并清理会话。
        assert_eq!(
            receiver.on_chunk(8, 99, b"78901", t0 + Duration::from_millis(2)),
            IncrReceiveOutcome::AbortedOversized
        );
        assert!(!receiver.is_active(8, 99));
        assert_eq!(
            receiver.on_chunk(8, 99, &[], t0 + Duration::from_millis(3)),
            IncrReceiveOutcome::Ignored
        );
    }

    #[test]
    fn x11_incr_receive_ignores_unregistered_and_expired_sessions() {
        let mut receiver = IncrReceiveManager::new();
        let t0 = Instant::now();
        // 未注册的 (window, property) 应直接忽略。
        assert_eq!(
            receiver.on_chunk(99, 100, b"orphan", t0),
            IncrReceiveOutcome::Ignored
        );

        receiver.start_receive(99, 100, t0);
        assert!(receiver.is_active(99, 100));
        // 超过 30 秒空闲超时后，到来的分块触发清理并返回 Ignored。
        assert_eq!(
            receiver.on_chunk(99, 100, b"late", t0 + Duration::from_secs(30)),
            IncrReceiveOutcome::Ignored
        );
        assert!(!receiver.is_active(99, 100));
    }

    #[test]
    fn x11_ghost_windows_enable_override_redirect() {
        assert_eq!(x11_ghost_override_redirect(WindowRole::Ghost), 1);
        assert_eq!(x11_ghost_override_redirect(WindowRole::Standard), 0);
        assert_eq!(x11_ghost_override_redirect(WindowRole::FloatingIsland), 0);
    }

    #[test]
    fn x11_visible_no_activate_plan_sets_user_time_zero_only_on_map() {
        assert_eq!(
            plan_x11_visible_no_activate(true),
            X11NoActivateMapPlan {
                set_user_time: true,
                user_time_value: 0,
                map_window: true,
            }
        );
        assert_eq!(
            plan_x11_visible_no_activate(false),
            X11NoActivateMapPlan {
                set_user_time: false,
                user_time_value: 0,
                map_window: false,
            }
        );
    }

    #[test]
    fn x11_configure_notify_resolves_root_origin_under_reparenting_wm() {
        // bit 7 置位表示 WM 通过 SendEvent 发送的 ICCCM 合成事件：已为根坐标，直接采纳。
        assert!(is_x11_synthetic_event(0x80 | 22));
        assert!(!is_x11_synthetic_event(22));
        assert_eq!(
            resolve_x11_configure_root_origin(true, 320, 180, Some((999, 999))),
            (320, 180)
        );

        // 非合成事件在 reparenting WM 下通常上报相对父框的 (0, 0)，必须使用 translate_coordinates 结果。
        assert_eq!(
            resolve_x11_configure_root_origin(false, 0, 0, Some((640, 240))),
            (640, 240)
        );

        // 支持多屏负坐标（左侧副屏）。
        assert_eq!(
            resolve_x11_configure_root_origin(false, 2, 28, Some((-1280, 120))),
            (-1280, 120)
        );

        // translate_coordinates 失败时安全回退至事件坐标。
        assert_eq!(
            resolve_x11_configure_root_origin(false, 120, 90, None),
            (120, 90)
        );
    }

    #[test]
    fn x11_pointer_capture_state_machine_enforces_ownership_and_cleanup() {
        let mut sm = X11PointerCaptureStateMachine::default();
        assert_eq!(sm.owner(), None);
        assert!(!sm.has_capture(10));

        // 无效 XID 0 应忽略。
        assert_eq!(sm.request_capture(0), X11PointerCaptureAction::Noop);
        assert_eq!(sm.owner(), None);

        // 首次捕获成功。
        assert_eq!(sm.request_capture(10), X11PointerCaptureAction::Grab(10));
        assert!(sm.on_grab_reply(10, true));
        assert!(sm.has_capture(10));
        // 重复捕获同一窗口应幂等 Noop。
        assert_eq!(sm.request_capture(10), X11PointerCaptureAction::Noop);

        // 非持有窗口调用 release 不得误释放持有者的捕获。
        assert_eq!(sm.release_capture(20), X11PointerCaptureAction::Noop);
        assert!(sm.has_capture(10));

        // 持有窗口释放后触发 Ungrab 并清零。
        assert_eq!(sm.release_capture(10), X11PointerCaptureAction::Ungrab);
        assert!(!sm.has_capture(10));
        assert_eq!(sm.release_capture(10), X11PointerCaptureAction::Noop);

        // 服务端拒绝 grab_pointer 回执时自动回滚持有状态。
        assert_eq!(sm.request_capture(20), X11PointerCaptureAction::Grab(20));
        assert!(!sm.on_grab_reply(20, false));
        assert!(!sm.has_capture(20));
        assert_eq!(sm.owner(), None);

        // 窗口关闭/隐藏与外部抢占抓取均可安全清理。
        assert_eq!(sm.request_capture(30), X11PointerCaptureAction::Grab(30));
        assert!(sm.on_grab_reply(30, true));
        assert_eq!(
            sm.on_window_closed_or_unmapped(30),
            X11PointerCaptureAction::Ungrab
        );
        assert!(!sm.has_capture(30));

        assert_eq!(sm.request_capture(40), X11PointerCaptureAction::Grab(40));
        assert!(sm.on_grab_reply(40, true));
        assert!(!sm.on_external_grab_lost(99));
        assert!(sm.on_external_grab_lost(40));
        assert!(!sm.has_capture(40));
    }

    #[test]
    fn randr_mode_refresh_hz_computes_accurate_rates_and_clamps_invalid_values() {
        // 1920x1080@60Hz 标准 CVT: dot_clock=148_500_000, htotal=2200, vtotal=1125 -> 60.0 Hz
        let hz_60 = compute_randr_mode_refresh_hz(148_500_000, 2200, 1125, false, false)
            .expect("valid 60Hz");
        assert!((hz_60 - 60.0).abs() < 0.05, "got {hz_60}");

        // 2560x1440@144Hz: dot_clock=583_600_000, htotal=2720, vtotal=1490 -> ~144.0 Hz
        let hz_144 = compute_randr_mode_refresh_hz(583_600_000, 2720, 1490, false, false)
            .expect("valid 144Hz");
        assert!((hz_144 - 144.0).abs() < 0.2, "got {hz_144}");

        // 非法 0 参数返回 None
        assert_eq!(
            compute_randr_mode_refresh_hz(0, 2200, 1125, false, false),
            None
        );
        assert_eq!(
            compute_randr_mode_refresh_hz(148_500_000, 0, 1125, false, false),
            None
        );
    }

    #[test]
    fn x11_window_refresh_matches_covering_crtc_and_falls_back_to_60hz() {
        let crtcs = [
            X11CrtcRefreshSnapshot {
                crtc_id: 101,
                x: 0,
                y: 0,
                width: 1920,
                height: 1080,
                refresh_hz: 60.0,
            },
            X11CrtcRefreshSnapshot {
                crtc_id: 102,
                x: 1920,
                y: 0,
                width: 2560,
                height: 1440,
                refresh_hz: 165.0,
            },
        ];
        // 位于主屏（60 Hz）
        assert_eq!(
            resolve_x11_window_refresh_hz(ScreenRect::new(100, 100, 800, 600), &crtcs),
            60.0
        );
        // 拖至副屏（165 Hz）
        assert_eq!(
            resolve_x11_window_refresh_hz(ScreenRect::new(2200, 200, 800, 600), &crtcs),
            165.0
        );
        // 无 CRTC 数据时兜底 60.0 Hz
        assert_eq!(
            resolve_x11_window_refresh_hz(ScreenRect::new(0, 0, 800, 600), &[]),
            crate::pacing::DEFAULT_DISPLAY_REFRESH_HZ
        );
    }

    #[test]
    fn x11_window_monitor_distinguishes_same_refresh_rate_monitors_by_crtc_id() {
        let crtcs = [
            X11CrtcRefreshSnapshot {
                crtc_id: 41,
                x: 0,
                y: 0,
                width: 1920,
                height: 1080,
                refresh_hz: 60.0,
            },
            X11CrtcRefreshSnapshot {
                crtc_id: 42,
                x: 1920,
                y: 0,
                width: 1920,
                height: 1080,
                refresh_hz: 60.0,
            },
        ];
        let left = resolve_x11_window_monitor(ScreenRect::new(200, 100, 800, 600), &crtcs);
        let right = resolve_x11_window_monitor(ScreenRect::new(2100, 100, 800, 600), &crtcs);
        assert_eq!(left, (Some(41), 60.0));
        assert_eq!(right, (Some(42), 60.0));
        assert_ne!(
            left.0, right.0,
            "moving between two 60 Hz monitors must yield distinct real CRTC IDs"
        );
    }
}
