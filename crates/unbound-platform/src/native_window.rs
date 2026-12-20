//! 跨平台原生窗口句柄抽象。
//!
//! 对外隐藏 Win32 `HWND` 或 Wayland `wl_surface` 等具体平台句柄类型，
//! 为 `unbound-app` 与上层应用提供统一的窗口控制、外观下发、`raw-window-handle`
//! 导出与 Vulkan 表面创建能力；Win32 专属底层句柄仅保留在 `#[cfg(windows)]`
//! 逃生舱方法上。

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

/// 跨平台原生窗口内部后端分派枚举。
pub(crate) enum NativeWindowInner {
    /// Win32 后端窗口句柄。
    Win32(Win32Window),
    /// Linux 原生 Wayland 后端窗口句柄。
    #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
    Wayland(crate::wayland_backend::WaylandWindowHandle),
    /// Linux 原生 X11 (XCB) 后端窗口句柄。
    #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
    X11(crate::x11_backend::X11WindowHandle),
}

/// 跨平台原生窗口句柄。
///
/// 统一承载窗口尺寸/缩放查询、光标、标题、最小化/最大化/关闭、CSD 拖拽缩放、
/// 外观属性下发、自定义无边框命中安装以及 Vulkan 表面创建。
pub struct NativeWindow {
    inner: NativeWindowInner,
}

impl NativeWindow {
    /// 从 Win32 窗口对象构造跨平台句柄。
    #[must_use]
    #[cfg_attr(not(windows), allow(dead_code))]
    pub(crate) fn from_win32(window: Win32Window) -> Self {
        Self {
            inner: NativeWindowInner::Win32(window),
        }
    }

    /// 构造无原生句柄的离线测试窗口桩（仅用于跨 crate 状态机单元测试）。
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

    /// 从 Wayland 窗口句柄构造跨平台句柄。
    #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
    #[must_use]
    pub(crate) fn from_wayland(window: crate::wayland_backend::WaylandWindowHandle) -> Self {
        Self {
            inner: NativeWindowInner::Wayland(window),
        }
    }

    /// 从 X11 窗口句柄构造跨平台句柄。
    #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
    #[must_use]
    pub(crate) fn from_x11(window: crate::x11_backend::X11WindowHandle) -> Self {
        Self {
            inner: NativeWindowInner::X11(window),
        }
    }

    /// Windows 专属逃生舱：获取底层 Win32 `HWND` 原始整数值。
    #[cfg(windows)]
    #[must_use]
    pub fn win32_hwnd(&self) -> Option<isize> {
        match &self.inner {
            NativeWindowInner::Win32(w) => Some(w.hwnd()),
        }
    }

    /// 返回可用于跨进程 OS Z 序探测与排除集过滤的原生顶层窗口句柄。
    ///
    /// - Windows 返回底层 `HWND`（非零）；
    /// - Linux X11 返回顶层 `Window` XID（非零）；
    /// - Wayland 返回 `None`（协议不暴露跨进程全局窗口句柄）。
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

    /// 供 `unbound-platform` 内部使用的 Win32 句柄访问。
    #[cfg(windows)]
    #[must_use]
    pub(crate) fn raw_win32_hwnd(&self) -> isize {
        match &self.inner {
            NativeWindowInner::Win32(w) => w.hwnd(),
        }
    }

    /// 当前窗口是否为无激活越界原生弹出窗。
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

    /// 若当前窗口为原生弹出窗，返回其绑定的业务浮层 ID。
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

    /// 返回平台窗口唯一标识。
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

    /// 获取当前选中的光标样式。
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

    /// 获取客户区物理像素尺寸。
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

    /// 获取客户区在屏幕坐标系中的物理矩形。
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

    /// 获取窗口当前 DPI 缩放因子（`1.0` 对应 96 DPI）。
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

    /// 获取窗口所在显示器的垂直刷新率（Hz）；不可用时返回 `None`。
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

    /// 窗口当前是否可见。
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

    /// 窗口当前是否处于最大化状态。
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

    /// 窗口当前是否处于最小化状态。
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

    /// 获取窗口外框左上角在屏幕物理坐标系中的位置。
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

    /// 获取窗口在非最大化普通状态下的外框物理矩形（最大化退出还原时使用）。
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

    /// 设置窗口外框左上角在屏幕物理坐标系中的位置。
    pub fn set_outer_position(&self, x: i32, y: i32) {
        match &self.inner {
            NativeWindowInner::Win32(w) => w.set_outer_position(x, y),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::Wayland(w) => w.set_outer_position(x, y),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::X11(w) => w.set_outer_position(x, y),
        }
    }

    /// 设置窗口客户区物理像素尺寸。
    pub fn set_inner_size(&self, width: u32, height: u32) {
        match &self.inner {
            NativeWindowInner::Win32(w) => w.set_inner_size(width, height),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::Wayland(w) => w.set_inner_size(width, height),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::X11(w) => w.set_inner_size(width, height),
        }
    }

    /// 恢复隐藏或最小化的窗口并将其激活置顶到前台。
    pub fn activate_foreground(&self) {
        match &self.inner {
            NativeWindowInner::Win32(w) => w.activate_foreground(),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::Wayland(w) => w.activate_foreground(),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::X11(w) => w.activate_foreground(),
        }
    }

    /// 激活窗口并将其置顶到前台（[`Self::activate_foreground`] 的便捷别名）。
    pub fn activate(&self) {
        self.activate_foreground();
    }

    /// 窗口是否使用系统原生装饰。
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

    /// 设置窗口可见性。
    pub fn set_visible(&self, visible: bool) {
        match &self.inner {
            NativeWindowInner::Win32(w) => w.set_visible(visible),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::Wayland(w) => w.set_visible(visible),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::X11(w) => w.set_visible(visible),
        }
    }

    /// 设置窗口可见性且不抢占前台焦点。
    pub fn set_visible_no_activate(&self, visible: bool) {
        match &self.inner {
            NativeWindowInner::Win32(w) => w.set_visible_no_activate(visible),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::Wayland(w) => w.set_visible_no_activate(visible),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::X11(w) => w.set_visible_no_activate(visible),
        }
    }

    /// 运行时无闪烁切换窗口是否全局置顶。
    pub fn set_always_on_top(&self, topmost: bool) {
        match &self.inner {
            NativeWindowInner::Win32(w) => w.set_always_on_top(topmost),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::Wayland(w) => w.set_always_on_top(topmost),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::X11(w) => w.set_always_on_top(topmost),
        }
    }

    /// Returns whether this window is currently pinned above other windows.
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

    /// 运行时无闪烁切换窗口鼠标穿透状态。
    pub fn set_click_through(&self, click_through: bool) {
        match &self.inner {
            NativeWindowInner::Win32(w) => w.set_click_through(click_through),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::Wayland(w) => w.set_click_through(click_through),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::X11(w) => w.set_click_through(click_through),
        }
    }

    /// 查询窗口当前是否显式启用了鼠标穿透开关。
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

    /// 切换保捕获视觉隐身状态（Win32 下通过零透明分层加穿透实现，绝不调用 `SW_HIDE`，
    /// 全程保留 `SetCapture`；X11 下通过 `_NET_WM_WINDOW_OPACITY = 0` 加空输入区域实现，
    /// 不调用 `unmap_window`；Wayland 安全维护状态机并降级）。
    pub fn set_visual_stealth(&self, stealth: bool) {
        match &self.inner {
            NativeWindowInner::Win32(w) => w.set_visual_stealth(stealth),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::Wayland(w) => w.set_visual_stealth(stealth),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::X11(w) => w.set_visual_stealth(stealth),
        }
    }

    /// 查询窗口当前是否处于保捕获视觉隐身状态。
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

    /// 设置保捕获窗口不透明度（`0.0..=1.0`，`1.0` 幂等还原原始样式与不透明度）。
    ///
    /// 与 [`Self::set_visual_stealth`] 共用同一保捕获分层通道：Win32 下经 `WS_EX_LAYERED` +
    /// `SetLayeredWindowAttributes` 保持 `WS_VISIBLE` 与 `SetCapture` 存活；X11 下经
    /// `_NET_WM_WINDOW_OPACITY` 实现且不调用 `unmap_window`；Wayland 安全维护状态机。
    pub fn set_visual_opacity(&self, opacity: f32) {
        match &self.inner {
            NativeWindowInner::Win32(w) => w.set_visual_opacity(opacity),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::Wayland(w) => w.set_visual_opacity(opacity),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::X11(w) => w.set_visual_opacity(opacity),
        }
    }

    /// 查询窗口当前保捕获不透明度（`0.0..=1.0`，默认 `1.0`）。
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

    /// 查询窗口是否在 Win32 `CreateWindowExW` 创建时启用了 `WS_EX_NOREDIRECTIONBITMAP`。
    #[must_use]
    pub fn no_redirection_bitmap(&self) -> bool {
        match &self.inner {
            NativeWindowInner::Win32(w) => w.no_redirection_bitmap(),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::Wayland(_) | NativeWindowInner::X11(_) => false,
        }
    }

    /// 安装或清除 Win32 DirectComposition 轻量回调钩子（非 Win32 平台为无操作）。
    pub fn set_composition_hook(&self, hook: Option<Arc<dyn crate::resize::Win32CompositionHook>>) {
        match &self.inner {
            NativeWindowInner::Win32(w) => w.set_composition_hook(hook),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::Wayland(_) | NativeWindowInner::X11(_) => {
                let _ = hook;
            }
        }
    }

    /// 返回与 Win32 `wnd_proc` 共享的 DirectComposition 回调钩子槽（非 Win32 平台返回 `None`）。
    #[must_use]
    pub fn composition_hook_slot(&self) -> Option<crate::resize::SharedWin32CompositionHook> {
        match &self.inner {
            NativeWindowInner::Win32(w) => Some(w.composition_hook_slot()),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::Wayland(_) | NativeWindowInner::X11(_) => None,
        }
    }

    /// 设置原生窗口的物理像素裁剪区域；传入 `None` 时清除裁剪并恢复完整窗口外形。
    pub fn set_window_region(&self, region: Option<&WindowRegion>) {
        match &self.inner {
            NativeWindowInner::Win32(w) => w.set_window_region(region),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::Wayland(w) => w.set_window_region(region),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::X11(w) => w.set_window_region(region),
        }
    }

    /// 运行时动态更新窗口最小逻辑尺寸（传入 `None` 表示取消最小尺寸限制）。
    pub fn set_min_size(&self, min_size: Option<(u32, u32)>) {
        match &self.inner {
            NativeWindowInner::Win32(w) => w.set_min_size(min_size),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::Wayland(w) => w.set_min_size(min_size),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::X11(w) => w.set_min_size(min_size),
        }
    }

    /// 运行时动态更新窗口最大逻辑尺寸（传入 `None` 表示取消最大尺寸限制）。
    pub fn set_max_size(&self, max_size: Option<(u32, u32)>) {
        match &self.inner {
            NativeWindowInner::Win32(w) => w.set_max_size(max_size),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::Wayland(w) => w.set_max_size(max_size),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::X11(w) => w.set_max_size(max_size),
        }
    }

    /// 运行时设置窗口外框在屏幕坐标系中的物理矩形（不激活窗口）。
    pub fn set_outer_rect(&self, rect: ScreenRect) {
        match &self.inner {
            NativeWindowInner::Win32(w) => w.set_outer_rect(rect),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::Wayland(w) => w.set_outer_rect(rect),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::X11(w) => w.set_outer_rect(rect),
        }
    }

    /// 查询当前窗口后端的浮窗能力描述。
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

    /// 当前窗口后端是否支持客户端显式指定全局屏幕坐标定位。
    ///
    /// - Win32 与 X11 返回 `true`；
    /// - Wayland 返回 `false`（协议不暴露全局屏幕坐标，上层应安全降级为仅尺寸调整）。
    #[must_use]
    pub fn supports_global_window_positioning(&self) -> bool {
        self.capabilities().supports_global_positioning
    }

    /// 查询当前窗口所在显示器的工作区与 DPI 信息。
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

    /// 查询当前窗口所在显示器的完整物理边界（`rcMonitor`）与工作区（`rcWork`）。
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

    /// 当前窗口是否处于系统级真全屏状态。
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

    /// 读取当前活跃的拖拽缩放不动边锚点（非 Win32 后端恒返回 [`crate::resize::ResizeAnchor::NONE`]）。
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

    /// 切换跨平台系统级真全屏状态（Win32 无边框铺满 `rcMonitor` 并支持退出无损还原）。
    pub fn set_fullscreen(&self, fullscreen: bool) {
        match &self.inner {
            NativeWindowInner::Win32(w) => w.set_fullscreen(fullscreen),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::Wayland(w) => w.set_fullscreen(fullscreen),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::X11(w) => w.set_fullscreen(fullscreen),
        }
    }

    /// 最小化或还原窗口。
    pub fn set_minimized(&self, minimized: bool) {
        match &self.inner {
            NativeWindowInner::Win32(w) => w.set_minimized(minimized),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::Wayland(w) => w.set_minimized(minimized),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::X11(w) => w.set_minimized(minimized),
        }
    }

    /// 记录窗口正常状态几何，供最大化与还原时写入平台放置信息。
    pub fn set_normal_bounds(&self, bounds: ScreenRect) {
        match &self.inner {
            NativeWindowInner::Win32(w) => w.set_normal_bounds(bounds),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::Wayland(_) | NativeWindowInner::X11(_) => {}
        }
    }

    /// 最大化或还原窗口。
    pub fn set_maximized(&self, maximized: bool) {
        match &self.inner {
            NativeWindowInner::Win32(w) => w.set_maximized(maximized),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::Wayland(w) => w.set_maximized(maximized),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::X11(w) => w.set_maximized(maximized),
        }
    }

    /// 最大化或还原窗口，并可选传入正常状态几何。
    pub fn set_maximized_with_bounds(&self, maximized: bool, normal_bounds: Option<ScreenRect>) {
        match &self.inner {
            NativeWindowInner::Win32(w) => w.set_maximized_with_bounds(maximized, normal_bounds),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::Wayland(w) => w.set_maximized(maximized),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::X11(w) => w.set_maximized(maximized),
        }
    }

    /// 更新窗口标题。
    pub fn set_title(&self, title: &str) {
        match &self.inner {
            NativeWindowInner::Win32(w) => w.set_title(title),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::Wayland(w) => w.set_title(title),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::X11(w) => w.set_title(title),
        }
    }

    /// 设置窗口光标图标。
    pub fn set_cursor(&self, cursor: CursorIcon) {
        match &self.inner {
            NativeWindowInner::Win32(w) => w.set_cursor(cursor),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::Wayland(w) => w.set_cursor(cursor),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::X11(w) => w.set_cursor(cursor),
        }
    }

    /// 请求重绘一帧。
    pub fn request_redraw(&self) {
        match &self.inner {
            NativeWindowInner::Win32(w) => w.request_redraw(),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::Wayland(w) => w.request_redraw(),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::X11(w) => w.request_redraw(),
        }
    }

    /// 请求关闭窗口。
    pub fn request_close(&self) {
        match &self.inner {
            NativeWindowInner::Win32(w) => w.request_close(),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::Wayland(w) => w.request_close(),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::X11(w) => w.request_close(),
        }
    }

    /// 窗口是否已被销毁。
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

    /// 发起自绘标题栏拖拽移动。
    ///
    /// # Errors
    /// 平台拒绝拖拽请求时返回 [`PlatformError`]。
    pub fn drag_window(&self) -> Result<(), PlatformError> {
        match &self.inner {
            NativeWindowInner::Win32(w) => w.drag_window(),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::Wayland(w) => w.drag_window(),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::X11(w) => w.drag_window(),
        }
    }

    /// 发起窗口边缘/四角拖拽缩放。
    ///
    /// # Errors
    /// 平台拒绝缩放请求时返回 [`PlatformError`]。
    pub fn drag_resize_window(&self, direction: ResizeDirection) -> Result<(), PlatformError> {
        match &self.inner {
            NativeWindowInner::Win32(w) => w.drag_resize_window(direction),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::Wayland(w) => w.drag_resize_window(direction),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::X11(w) => w.drag_resize_window(direction),
        }
    }

    /// 在指定逻辑坐标处弹出系统原生窗口菜单（Win32 弹出系统菜单，其他平台安全无操作）。
    ///
    /// 当 `logical_pos` 为 `None` 时，Win32 后端自动定位至当前鼠标屏幕位置或客户区左上角。
    pub fn show_system_menu(&self, logical_pos: Option<(f32, f32)>) {
        match &self.inner {
            NativeWindowInner::Win32(w) => w.show_system_menu(logical_pos),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::Wayland(_) | NativeWindowInner::X11(_) => {
                let _ = logical_pos;
            }
        }
    }

    /// 启用或禁用输入法组合。
    pub fn set_ime_allowed(&self, allowed: bool) {
        match &self.inner {
            NativeWindowInner::Win32(w) => w.set_ime_allowed(allowed),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::Wayland(w) => w.set_ime_allowed(allowed),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::X11(w) => w.set_ime_allowed(allowed),
        }
    }

    /// 更新输入法候选框锚点区域。
    pub fn set_ime_cursor_area(&self, position: PhysicalPosition, size: PhysicalSize) {
        match &self.inner {
            NativeWindowInner::Win32(w) => w.set_ime_cursor_area(position, size),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::Wayland(w) => w.set_ime_cursor_area(position, size),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::X11(w) => w.set_ime_cursor_area(position, size),
        }
    }

    /// 拖拽期显式启用原生鼠标捕获（Windows 下调用 `SetCapture`，X11 下调用 `grab_pointer`，
    /// Wayland 因协议限制安全降级为无操作）。
    pub fn set_mouse_capture(&self) {
        match &self.inner {
            NativeWindowInner::Win32(w) => w.set_mouse_capture(),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::X11(w) => w.set_mouse_capture(),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::Wayland(_) => {}
        }
    }

    /// 释放本窗口持有的原生鼠标捕获（Windows 下调用 `ReleaseCapture`，X11 下调用 `ungrab_pointer`）。
    pub fn release_mouse_capture(&self) {
        match &self.inner {
            NativeWindowInner::Win32(w) => w.release_mouse_capture(),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::X11(w) => w.release_mouse_capture(),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::Wayland(_) => {}
        }
    }

    /// 查询当前窗口是否正持有原生鼠标捕获（Wayland 恒返回 `false`）。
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

    /// 安装无边框自定义帧命中指标（Windows 下接管 `WM_NCHITTEST` 与 Snap Layout，Wayland 下用于 CSD 命中）。
    pub fn install_custom_frame(&self, metrics: Arc<FrameHitMetrics>) -> bool {
        match &self.inner {
            NativeWindowInner::Win32(w) => install_custom_frame(w.hwnd(), metrics),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::Wayland(w) => w.install_custom_frame(metrics),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::X11(w) => w.install_custom_frame(metrics),
        }
    }

    /// 设置原生窗口图标（Win32 通过 `WM_SETICON` 同步任务栏与系统标题栏；不支持的平台安全返回 `false`）。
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

    /// 下发沉浸式深色模式外观标记（不支持的平台安全无操作）。
    pub fn set_dark_mode(&self, dark: bool) {
        match &self.inner {
            NativeWindowInner::Win32(w) => set_window_dark_mode(w.hwnd(), dark),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::Wayland(_) | NativeWindowInner::X11(_) => {
                let _ = dark;
            }
        }
    }

    /// 禁用或恢复 Win32 无边框窗口的 DWM 帧扩展（软光栅 / 非预乘 WSI 回退时强制 `MARGINS{0,0,0,0}`）。
    ///
    /// 非 Windows 平台安全无操作。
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

    /// 在 Windows 软光栅首次可见呈帧后促使 DWM 提交 GDI 重定向表面。
    ///
    /// 非 Windows 平台安全无操作并返回 `false`。
    pub fn commit_software_present_surface(&self) -> bool {
        match &self.inner {
            NativeWindowInner::Win32(w) => commit_software_present_surface(w.hwnd()),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::Wayland(_) | NativeWindowInner::X11(_) => false,
        }
    }

    /// 下发系统后景材质（不支持的平台安全返回 `false`）。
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

    /// 运行时动态下发原生窗口圆角偏好（Windows 11 映射至 `DWMWA_WINDOW_CORNER_PREFERENCE`；
    /// 非 Windows 平台安全返回 `false`）。
    ///
    /// 若窗口当前处于 [`WindowBackdropMaterial::Transparent`] 模式，会更新每窗偏好配置以便退出
    /// 透明模式后恢复，但实际写入 DWM 的策略仍维持强制 `DoNotRound`。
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

    /// 下发系统亚克力自定义色调（不支持的平台安全返回 `false`）。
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

    /// 清除系统亚克力自定义色调（不支持的平台安全返回 `false`）。
    pub fn clear_accent_tint(&self) -> bool {
        match &self.inner {
            NativeWindowInner::Win32(w) => clear_window_accent_tint(w.hwnd()),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::Wayland(_) | NativeWindowInner::X11(_) => false,
        }
    }

    /// 切换窗口的 `DWMWA_CLOAK` 视觉隐身状态（非 Windows 平台安全无操作并返回 `false`）。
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

    /// 查询窗口当前是否由框架施加了 `DWMWA_CLOAK` 隐身标记（非 Windows 平台返回 `false`）。
    #[must_use]
    pub fn is_dwm_cloaked(&self) -> bool {
        match &self.inner {
            NativeWindowInner::Win32(w) => w.is_dwm_cloaked(),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::Wayland(_) | NativeWindowInner::X11(_) => false,
        }
    }

    /// 查询窗口当前的 `DWMWA_CLOAKED` 归因状态（非 Windows 平台返回默认全 `false`）。
    #[must_use]
    pub fn query_dwm_cloak_state(&self) -> DwmCloakState {
        match &self.inner {
            NativeWindowInner::Win32(w) => w.query_dwm_cloak_state(),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::Wayland(_) | NativeWindowInner::X11(_) => DwmCloakState::default(),
        }
    }

    /// 设置窗口的自动内容护盾触发策略（非 Windows 平台安全无操作）。
    pub fn set_content_shield_policy(&self, policy: WindowContentShieldPolicy) {
        match &self.inner {
            NativeWindowInner::Win32(w) => w.set_content_shield_policy(policy),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::Wayland(_) | NativeWindowInner::X11(_) => {
                let _ = policy;
            }
        }
    }

    /// 读取当前生效的自动内容护盾触发策略（非 Windows 平台返回默认关闭策略）。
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

    /// 查询窗口是否已被标记为「解除 Cloak 前必须先完成干净帧呈像」。
    #[must_use]
    pub fn needs_clean_present_before_uncloak(&self) -> bool {
        match &self.inner {
            NativeWindowInner::Win32(w) => w.needs_clean_present_before_uncloak(),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::Wayland(_) | NativeWindowInner::X11(_) => false,
        }
    }

    /// 显式置位或清除「解除 Cloak 前必须先完成干净帧呈像」标记（非 Windows 平台安全无操作）。
    pub fn set_needs_clean_present_before_uncloak(&self, needs: bool) {
        match &self.inner {
            NativeWindowInner::Win32(w) => w.set_needs_clean_present_before_uncloak(needs),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::Wayland(_) | NativeWindowInner::X11(_) => {
                let _ = needs;
            }
        }
    }

    /// 启用或停用窗口的 DWM Iconic 自定义占位缩略图接管（非 Windows 平台安全无操作并返回 `false`）。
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

    /// 查询窗口当前是否启用了 DWM Iconic 自定义占位缩略图（非 Windows 平台返回 `false`）。
    #[must_use]
    pub fn is_iconic_representation_enabled(&self) -> bool {
        match &self.inner {
            NativeWindowInner::Win32(w) => w.is_iconic_representation_enabled(),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::Wayland(_) | NativeWindowInner::X11(_) => false,
        }
    }

    /// 更新 Iconic 占位缩略图外观规格（非 Windows 平台安全无操作）。
    pub fn set_iconic_placeholder_spec(&self, spec: IconicPlaceholderSpec) {
        match &self.inner {
            NativeWindowInner::Win32(w) => w.set_iconic_placeholder_spec(spec),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::Wayland(_) | NativeWindowInner::X11(_) => {
                let _ = spec;
            }
        }
    }

    /// 读取当前配置的 Iconic 占位缩略图外观规格（非 Windows 平台返回默认规格）。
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

    /// 主动通知 DWM 失效窗口的 Iconic 缩略图与实时预览位图缓存（非 Windows 平台安全无操作并返回 `false`）。
    pub fn invalidate_iconic_bitmaps(&self) -> bool {
        match &self.inner {
            NativeWindowInner::Win32(w) => w.invalidate_iconic_bitmaps(),
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            NativeWindowInner::Wayland(_) | NativeWindowInner::X11(_) => false,
        }
    }

    /// 基于当前窗口的跨平台 `raw-window-handle` 句柄创建 Vulkan 呈现表面。
    ///
    /// # Errors
    /// 获取原生句柄失败、缺少实例扩展或 Vulkan 建链失败时返回错误。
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

        // 统一门面的保捕获视觉隐身与鼠标穿透状态机在无头环境下安全可控。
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

        // 内容护盾原语在无头与非 Windows 环境下状态机一致且安全降级。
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

        // 1. 默认 FloatingLiveSync 或仅移动外框（request_redraw = false）不应误触发重绘。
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

        // 2. 代理窗已可见且仅推送内容更新时（visible = None, request_redraw = true），必须主动唤醒重绘。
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

        // 3. visual_alpha 非 255 且 request_redraw = false 不触发，置位 request_redraw = true 必须触发。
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

        // 4. visual_stealth = true 且 request_redraw = true 同样不遗漏重绘请求。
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

        // 5. visible = Some(true) 仍保持原有自动唤醒重绘契约。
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

        // 1. 激活护盾并进入 Cloak / 待净帧过渡态。
        assert!(!win.set_iconic_representation(true, Some(spec)));
        assert!(win.is_iconic_representation_enabled());
        win.set_dwm_cloaked(true);
        win.set_needs_clean_present_before_uncloak(true);
        redraw_flag.store(false, Ordering::Release);

        // 2. 不变量 1：处于待净帧门控或隐身态时，收到 active = Some(false) 不得提前关闭 Iconic 占位。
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

        // 3. 即使仅置位 needs_clean_present_before_uncloak（未置位 cloaked），也必须延迟撤除 Iconic。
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

        // 4. 即使尚未 Cloak，若同批 sync 携带 arm_cloaked_reveal，同样必须延迟撤除 Iconic。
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

        // 5. 同批携带 immediate_cloak_hide 且 active = Some(false) 时，不额外触发重绘并保持 Cloak/Iconic。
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

        // 前台启用护盾（尚未 Cloak）。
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

        // 窗口进入遮挡/挂起态后收到失活指令（不变量 2）：自动补挂 Cloak 与待净帧门控，保持 Iconic 占位。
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

        // 1. 不变量 3：前台正常可见、未遮挡、未 Cloak 且无待净帧门控时，失活正常关闭 Iconic 并请求重绘。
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

        // 2. 普通未启用护盾窗口即使处于最小化/遮挡/隐藏态，收到 active = Some(false) 也保持零 Cloak、零 Iconic 与零重绘介入。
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
