//! 适用于 Windows 10 与 11 的 Win32 无边框窗口、贴靠布局（Snap Layouts）与 DWM 集成。
//!
//! 基于官方 `windows = "0.62.2"` crate 提供以下能力：
//! - 无缝无边框窗口，通过 `WM_NCCALCSIZE` 钳制到显示器工作区（最大化零溢出）。
//! - 原生 `WM_NCHITTEST` 子类化：
//!   - 在自定义最大化按钮上映射 `HTMAXBUTTON`，激活 Windows 11 贴靠布局悬停菜单。
//!   - 严格禁止返回 `HTCAPTION`（最大化与标题栏空白区一律返回 `HTCLIENT`，标题栏拖动权收归 UI 命中层）。
//!   - 按 DPI 缩放比例映射 `HTLEFT..HTBOTTOMRIGHT` 实现窗口四边与四角拖拽调整大小。
//! - DWM 窗口属性：
//!   - Windows 11 圆角窗口（`DWMWA_WINDOW_CORNER_PREFERENCE = DWMWCP_ROUND`）。
//!   - 沉浸式深色模式同步（`DWMWA_USE_IMMERSIVE_DARK_MODE`）。
//!   - Windows 10 / 11 窗口阴影恢复（`DwmExtendFrameIntoClientArea`）。

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU8, AtomicU32, Ordering};

pub use unbound_math::Rect;

/// Windows 11 DWM 窗口背景材质。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum WindowBackdropMaterial {
    /// 跟随系统默认策略（`DWMSBT_AUTO`）。
    #[default]
    System,
    /// 标准云母材质（`DWMSBT_MAINWINDOW`）。
    Mica,
    /// 高浓度云母标签页材质（`DWMSBT_TABBEDWINDOW`）。
    Tabbed,
    /// 亚克力毛玻璃材质（`DWMSBT_TRANSIENTWINDOW`）。
    Acrylic,
    /// 禁用背景材质，回退至纯色不透明背景（`DWMSBT_NONE`）。
    None,
    /// 纯透明无系统材质（`DWMSBT_NONE` + 全客户区 DWM 帧扩展 + 关闭系统圆角），
    /// 供按像素 Alpha 合成透视桌面的自定义透明与异形窗口使用。
    Transparent,
}

impl WindowBackdropMaterial {
    /// 转换为 Win32 `DWM_SYSTEMBACKDROP_TYPE` 整数常量。
    #[must_use]
    pub const fn dwm_backdrop_type_raw(self) -> i32 {
        match self {
            Self::System => 0,      // DWMSBT_AUTO
            Self::None => 1,        // DWMSBT_NONE
            Self::Transparent => 1, // DWMSBT_NONE（无系统材质，保留全客户区帧扩展透视桌面）
            Self::Mica => 2,        // DWMSBT_MAINWINDOW
            Self::Acrylic => 3,     // DWMSBT_TRANSIENTWINDOW
            Self::Tabbed => 4,      // DWMSBT_TABBEDWINDOW
        }
    }
}

/// 无边框窗口的每窗 DWM 外观配置（圆角偏好与 1px 顶边阴影开关）。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct BorderlessDwmConfig {
    /// 窗口圆角偏好（映射至 Win11 `DWMWA_WINDOW_CORNER_PREFERENCE`）。
    pub corner_preference: crate::window::WindowCornerPreference,
    /// 未启用系统背景材质时是否扩展 1px 顶边帧以恢复无边框阴影。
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

/// 用于自定义标题栏与窗口按钮命中测试的原子指标。
#[derive(Default)]
pub struct FrameHitMetrics {
    /// 标题栏高度（单位：逻辑像素）。为 `0` 时标题栏拖拽交由客户端逻辑判断。
    pub title_bar_height: AtomicI32,
    /// 最大化按钮包围盒（单位：逻辑像素）。
    pub max_btn_left: AtomicI32,
    pub max_btn_top: AtomicI32,
    pub max_btn_right: AtomicI32,
    pub max_btn_bottom: AtomicI32,
    /// 最小化按钮包围盒（单位：逻辑像素）。
    pub min_btn_left: AtomicI32,
    pub min_btn_top: AtomicI32,
    pub min_btn_right: AtomicI32,
    pub min_btn_bottom: AtomicI32,
    /// 关闭按钮包围盒（单位：逻辑像素）。
    pub close_btn_left: AtomicI32,
    pub close_btn_top: AtomicI32,
    pub close_btn_right: AtomicI32,
    pub close_btn_bottom: AtomicI32,
    /// DPI 缩放因子乘以 1000（例如 1.5x 缩放对应 1500）。
    pub scale_permille: AtomicU32,
    /// 自定义边框钩子是否处于激活状态。
    pub active: AtomicBool,
    /// Whether full-client-area DWM backdrop frame extension `(-1, -1, -1, -1)` is active.
    pub backdrop_extended: AtomicBool,
    /// Cached `DWMWA_SYSTEMBACKDROP_TYPE` value when `backdrop_extended` is `true`.
    pub backdrop_material_raw: AtomicI32,
    /// Tracks whether the first `WM_SHOWWINDOW` DWM backdrop refresh has already run.
    pub first_show_refreshed: AtomicBool,
    /// 当前活跃的拖拽缩放不动边锚点位标志（[`crate::resize::ResizeAnchor`]）。
    pub resize_anchor: AtomicU8,
    /// 透明覆盖层模式下的动态鼠标穿透策略（为 `Some` 时非交互区返回 `HTTRANSPARENT`）。
    pub pass_through_policy:
        std::sync::RwLock<Option<crate::overlay_host::HitTestPassThroughPolicy>>,
    /// 与 `Window` / `WindowUserData` 共享的 DirectComposition 轻量回调钩子槽。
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

    /// 绑定与 `Window` 共享的 DirectComposition 轻量回调钩子槽。
    #[must_use]
    pub fn with_composition_hook(
        mut self,
        composition_hook: crate::resize::SharedWin32CompositionHook,
    ) -> Self {
        self.composition_hook = composition_hook;
        self
    }

    /// 在当前指标的回调槽中安装或清除 [`crate::resize::Win32CompositionHook`]。
    pub fn set_composition_hook(
        &self,
        hook: Option<std::sync::Arc<dyn crate::resize::Win32CompositionHook>>,
    ) {
        crate::resize::store_composition_hook(&self.composition_hook, hook);
    }

    /// 更新覆盖层窗口的动态鼠标穿透策略。
    pub fn set_pass_through_policy(
        &self,
        policy: Option<crate::overlay_host::HitTestPassThroughPolicy>,
    ) {
        if let Ok(mut guard) = self.pass_through_policy.write() {
            *guard = policy;
        }
    }

    /// 更新缩放因子（非有限或非正值安全回退为 `1.0`）。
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

    /// 读取缩放因子（异常零值时安全回退为 `1.0`）。
    #[must_use]
    pub fn scale_factor(&self) -> f32 {
        let permille = self.scale_permille.load(Ordering::Acquire);
        if permille == 0 {
            1.0
        } else {
            permille as f32 / 1000.0
        }
    }

    /// 更新标题栏高度（逻辑像素）。
    pub fn set_title_bar_height(&self, height: f32) {
        self.title_bar_height
            .store(finite_round_i32(height), Ordering::Release);
    }

    /// 更新最大化按钮矩形（逻辑像素）。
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

    /// 更新最小化按钮矩形（逻辑像素）。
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

    /// 更新关闭按钮矩形（逻辑像素）。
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

    /// 应用统一窗口控制按钮热区契约（ADR-0029）。
    ///
    /// 仅将最大化按钮矩形换算至系统逻辑像素并写入 `HTMAXBUTTON`（支持 Win11 Snap Layout），
    /// 同时强制将 `title_bar_height`、最小化与关闭按钮矩形清零，确保标题栏拖拽、
    /// 最小化与关闭始终经框架事件层分发。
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

    /// 测试逻辑坐标点是否落入以原子 i32 存储的矩形内。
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

    /// 把 UI 逻辑像素包围盒换算为 `WM_NCHITTEST` 使用的 Win32 逻辑像素。
    ///
    /// UI 坐标系已被 [`crate::backend`] 按 `ui_scale` 压缩过（`widget_rect` 处于该空间），
    /// 因此需要先乘 `ui_scale` 还原物理像素，再除以窗口 DPI 缩放得到 Win32 逻辑像素。
    /// 两者混用会让 `HTMAXBUTTON` 等热区在高 DPI 且 `ui_scale != 1.0` 时二次偏移，
    /// 直接破坏 Win11 贴靠布局的悬停对齐。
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

/// 跨平台纯几何 `WM_NCHITTEST` 命中结果（刻意不包含 `HTCAPTION`，从类型层杜绝原生标题栏劫持）。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum FrameHitResult {
    /// 常规客户区（`HTCLIENT`）。
    Client,
    /// 最大化按钮（`HTMAXBUTTON`，用于激活 Win11 Snap Layout）。
    MaxButton,
    /// 最小化按钮（`HTMINBUTTON`）。
    MinButton,
    /// 关闭按钮（`HTCLOSE`）。
    CloseButton,
    /// 外圈左边框缩放热区（`HTLEFT`）。
    Left,
    /// 外圈右边框缩放热区（`HTRIGHT`）。
    Right,
    /// 外圈顶边框缩放热区（`HTTOP`）。
    Top,
    /// 外圈底边框缩放热区（`HTBOTTOM`）。
    Bottom,
    /// 外圈左上角缩放热区（`HTTOPLEFT`）。
    TopLeft,
    /// 外圈右上角缩放热区（`HTTOPRIGHT`）。
    TopRight,
    /// 外圈左下角缩放热区（`HTBOTTOMLEFT`）。
    BottomLeft,
    /// 外圈右下角缩放热区（`HTBOTTOMRIGHT`）。
    BottomRight,
    /// 透明覆盖层鼠标穿透区域（`HTTRANSPARENT`）。
    Transparent,
}

/// 纯几何评估无边框窗口的 `WM_NCHITTEST` 命中结果。
///
/// 遵循 ADR-0051 裁决：
/// - 严禁返回 `HTCAPTION`（即使 `metrics.title_bar_height > 0` 也一律交由客户区 UI 命中层仲裁）；
/// - 最大化时跳过外圈四边/四角缩放热区（非按钮区域一律返回 [`FrameHitResult::Client`]）；
/// - 非最大化且允许缩放时，仅窗口外圈缩放边框返回对应方向，窗口按钮优先于边框缩放。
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

    // 1. 窗口按钮优先于外圈缩放边框（最大化按钮用于触发 Win11 Snap Layout）。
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

    // 2. 非最大化且可缩放窗口：检查外圈缩放边框（四角采用 corner_extent 扩大热区）。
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

    // 3. 透明覆盖层穿透策略：非交互空白区返回 HTTRANSPARENT。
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

    // 4. 最大化或常规标题栏空白区一律返回 HTCLIENT，绝不返回 HTCAPTION。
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

    const SUBCLASS_ID: usize = 0x554E42; // "UNB" in hex
    /// 未公开的 Aero/Classic 非客户区标题栏绘制消息。
    const WM_NCUAHDRAWCAPTION: u32 = 0x00AE;
    /// 未公开的 Aero/Classic 非客户区边框绘制消息。
    const WM_NCUAHDRAWFRAME: u32 = 0x00AF;

    /// 在临时摘除 `WS_CAPTION` 样式位期间调用默认窗口过程，随后立即恢复原样式。
    ///
    /// 仅修改内存中的 `GWL_STYLE`（绝不翻转 `WS_VISIBLE`，绝不调用 `SetWindowPos(..., SWP_FRAMECHANGED)`），
    /// 既保证 `DefWindowProcW`/`DefSubclassProc` 正常写入内核激活帧位 `WFACTIVEFRAME`、更新标题与任务栏图标，
    /// 又彻底阻止 `user32` 绕过 `WM_NCPAINT` 在 GDI 重定向表面绘制经典标题栏与三按钮。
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

    /// `DWMWA_SYSTEMBACKDROP_TYPE` 的属性编号。
    const DWMWA_SYSTEMBACKDROP_TYPE_ID: i32 = 38;

    /// 沉浸式后景的未公开系统取值候选。
    ///
    /// 公开头文件（Windows SDK 10.0.26100）里的 `DWM_SYSTEMBACKDROP_TYPE` 只定义了
    /// 0..=4；沉浸式后景若真有系统取值，只能落在公开区间之外的这几个数上。这里只放
    /// 候选，不代表它们被系统接受——是否接受由 [`probe_immersive_backdrop`] 实测。
    const IMMERSIVE_BACKDROP_CANDIDATES: [i32; 3] = [5, 6, 7];

    /// 回读探测的负对照哨兵：几个必然非法的取值。
    ///
    /// 本机实测（Windows 11 build 26100）证明 `DwmSetWindowAttribute` 对 0..=4 之外的
    /// 任意整数都返回 `S_OK`，而 `DwmGetWindowAttribute` 会原样回读，包括 `999` 与
    /// `65536`。所以「读回等于写入」本身没有判别力；只有先确认哨兵会被系统拒绝，
    /// 候选值的回读相等才可能有意义。这里避开了 `0x7FFFFFFF` 这类极端值：实测写入它
    /// 会让 `dwmapi` 在进程内触发访问冲突，探测代码绝不能拿它当探针。
    const BACKDROP_PROBE_SENTINELS: [i32; 2] = [999, 0x0001_0000];

    /// `WCA_ACCENT_POLICY`：`SetWindowCompositionAttribute` 的 accent policy 属性编号。
    ///
    /// 该枚举从未出现在公开头文件里，取值来自社区逆向资料（与 `windows` crate 里
    /// 未收录的 `WINDOWCOMPOSITIONATTRIB` 一致）。
    const WCA_ACCENT_POLICY: u32 = 19;

    /// `ACCENT_ENABLE_ACRYLICBLURBEHIND`：亚克力模糊后景。
    ///
    /// 公开资料普遍记载为 Windows 10 1803（build 17134）引入。未公开意味着不能
    /// 把它当稳定契约：系统可能静默忽略，宿主必须按返回值判断是否真正生效。
    const ACCENT_ENABLE_ACRYLICBLURBEHIND: u32 = 4;

    /// `ACCENT_ENABLE_NONE`：关闭 accent policy，恢复默认合成。
    const ACCENT_ENABLE_NONE: u32 = 0;

    /// 社区逆向资料里的 `ACCENT_POLICY` 布局（4 个 32 位字段）。
    #[repr(C)]
    #[derive(Copy, Clone, Debug, Default)]
    struct AccentPolicy {
        /// `ACCENT_STATE` 取值。
        accent_state: u32,
        /// 额外的绘制标志位；保持 0 使用默认行为。
        accent_flags: u32,
        /// 亚克力色调，ABGR 顺序，alpha 分量参与半透明。
        gradient_color: u32,
        /// 动画编号；保持 0 表示不使用动画。
        animation_id: u32,
    }

    /// `WINDOWCOMPOSITIONATTRIBDATA` 布局：属性编号、数据指针与字节长度。
    #[repr(C)]
    struct WindowCompositionAttributeData {
        /// `WINDOWCOMPOSITIONATTRIB` 取值。
        attrib: u32,
        /// 指向具体属性结构体的指针。
        data: *mut c_void,
        /// 属性结构体的字节长度。
        size: usize,
    }

    /// 未公开导出 `SetWindowCompositionAttribute` 的函数签名。
    type SetWindowCompositionAttributeFn =
        unsafe extern "system" fn(HWND, *mut WindowCompositionAttributeData) -> BOOL;

    /// 动态解析 `SetWindowCompositionAttribute`。
    ///
    /// 该导出不在任何公开头文件与导入库里，因此只能用 `GetProcAddress` 运行时解析，
    /// 绝不能写成硬依赖导入。解析失败返回 `None`，调用方据此判定该通道不可用。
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

    /// 下发一次 accent policy。语义见外层 [`super::set_window_accent_tint`]。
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

    /// 亚克力自定义色调：开启 `ACCENT_ENABLE_ACRYLICBLURBEHIND` 并写入色调。
    pub fn set_accent_tint(hwnd: isize, argb: u32) -> bool {
        set_accent_policy(hwnd, ACCENT_ENABLE_ACRYLICBLURBEHIND, argb)
    }

    /// 关闭 accent policy，把窗口交还给默认合成（含 DWM 材质通道）。
    pub fn clear_accent_tint(hwnd: isize) -> bool {
        set_accent_policy(hwnd, ACCENT_ENABLE_NONE, 0)
    }

    /// 运行时能否解析出该未公开导出。语义见外层
    /// [`super::accent_policy_export_available`]。
    pub fn accent_policy_export_available() -> bool {
        resolve_set_window_composition_attribute().is_some()
    }

    #[inline]
    fn hwnd_from_isize(raw: isize) -> HWND {
        HWND(raw as *mut c_void)
    }

    /// 探测沉浸式后景的系统取值（Win32 实现）。语义见外层
    /// [`super::probe_immersive_backdrop`]。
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

        // 负对照：只要任一非法哨兵被原样回读，就说明该属性只做整数存储、不做取值
        // 校验，回读相等毫无证据价值——直接判定为「无法确认」，绝不猜数字。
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

        // 恢复原值，避免探测把窗口留在非法材质上。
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
                            // 最小化图标态交还默认非客户区计算，避免恢复首帧异常。
                            DefSubclassProc(hwnd, msg, wparam, lparam)
                        }
                        super::SubclassNcCalcSizeAction::ReturnZero => {
                            // 无边框模式 wparam == 0 时统一按零非客户区返回 0，避免透传默认标题栏区域。
                            LRESULT(0)
                        }
                        super::SubclassNcCalcSizeAction::AdjustAndReturn { wvr_flags } => {
                            let params = &mut *(lparam.0 as *mut NCCALCSIZE_PARAMS);
                            if is_zoomed {
                                // 最大化模式：钳制到显示器工作区以消除 8px 溢出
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
                0x0214 /* WM_SIZING */ => {
                    if let Some(anchor) = crate::resize::ResizeAnchor::from_wmsz(wparam.0) {
                        metrics
                            .resize_anchor
                            .store(anchor.to_bits(), Ordering::Release);
                    }
                    DefSubclassProc(hwnd, msg, wparam, lparam)
                }
                0x0232 /* WM_EXITSIZEMOVE */
                | 0x001F /* WM_CANCELMODE */
                | 0x0215 /* WM_CAPTURECHANGED */
                | 0x00A2 /* WM_NCLBUTTONUP */
                | 0x0008 /* WM_KILLFOCUS */ => {
                    metrics.resize_anchor.store(
                        crate::resize::ResizeAnchor::NONE.to_bits(),
                        Ordering::Release,
                    );
                    DefSubclassProc(hwnd, msg, wparam, lparam)
                }
                WM_NCHITTEST => {
                    // 低 16 位 = X，高 16 位 = Y（屏幕坐标）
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
                WM_NCPAINT
                | WM_ERASEBKGND
                | WM_NCACTIVATE
                | WM_SETTEXT
                | WM_SETICON
                | WM_NCUAHDRAWCAPTION
                | WM_NCUAHDRAWFRAME => {
                    // 无边框窗口非客户区消息分发：
                    // - WM_NCPAINT / WM_NCUAHDRAWCAPTION / WM_NCUAHDRAWFRAME 返回 0，WM_ERASEBKGND 返回 1；
                    // - WM_NCACTIVATE 必须透传 DefSubclassProc 以同步 DWM 激活帧位 WFACTIVEFRAME，
                    //   同时临时摘除 WS_CAPTION 并传入 LPARAM(-1) 防止经典标题栏 GDI 穿帮；
                    // - WM_SETTEXT / WM_SETICON 临时摘除 WS_CAPTION 透传，保留标题/图标更新并跳过 RedrawTitle。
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
                        // 窗口隐藏时复位首显刷新标记，确保下次隐藏→显示过渡重新同步 DWM 帧状态。
                        metrics.first_show_refreshed.store(false, Ordering::Release);
                    } else if !metrics.first_show_refreshed.swap(true, Ordering::AcqRel) {
                        match super::resolve_first_show_dwm_action(
                            is_dwm_frame_extension_disabled(hwnd.0 as isize),
                            metrics.backdrop_extended.load(Ordering::Acquire),
                        ) {
                            super::FirstShowDwmAction::EnforceZeroMarginsAndCommit => {
                                // 软光栅窗口此前在隐藏态调用的 MARGINS{0,0,0,0} 可能未触发可见重定向表面提交；
                                // 首次显窗时显式重刷零边距并通知 DWM 更新非客户区帧。
                                let none_val =
                                    WindowBackdropMaterial::None.dwm_backdrop_type_raw();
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
                0x031E /* WM_DWMCOMPOSITIONCHANGED */ => {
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

    /// 进程内窗口子类化度量注册表。
    ///
    /// 避免静态导入仅 Common Controls v6.0 导出的 `comctl32!GetWindowSubclass`，
    /// 防止未嵌入 v6 应用清单的宿主在 Windows 加载器阶段触发 `0xc0000139`。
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

    /// 进程内无边框窗口 DWM 配置注册表（按窗口记录圆角偏好与 1px 阴影开关）。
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

    /// 禁止任何非零 `DwmExtendFrameIntoClientArea` 边距的窗口集合（软光栅 / GDI WSI 兼容模式）。
    fn dwm_frame_extension_disabled_registry() -> &'static Mutex<HashSet<isize>> {
        static REGISTRY: OnceLock<Mutex<HashSet<isize>>> = OnceLock::new();
        REGISTRY.get_or_init(|| Mutex::new(HashSet::new()))
    }

    /// 记录曾设置过非零 `DwmExtendFrameIntoClientArea` 边距的窗口，便于后续准确重置回 `(0, 0, 0, 0)`。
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

    /// 切换指定窗口的 DWM 帧扩展禁用开关；开启时立即将系统材质归零并重置 `MARGINS{0,0,0,0}`。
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
                // 隐藏态设置禁用时复位首显标记，保证随后的 ShowWindow 必定执行可见态零边距重刷。
                metrics.first_show_refreshed.store(false, Ordering::Release);
            }
        }
    }

    type PrintWindowFn = unsafe extern "system" fn(HWND, HDC, u32) -> BOOL;

    /// `PrintWindow` 完整内容提交标志（Windows 8.1+）：促使 `win32kfull` / DWM 实现并提交窗口重定向表面。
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

    /// 在 Windows 软光栅（如 Mesa Lavapipe GDI WSI）首次可见呈帧后，主动促使 DWM 实现并提交重定向位图。
    ///
    /// 无边框窗口拦截了 `WM_NCPAINT`/`WM_ERASEBKGND` 且类背景画刷为空；硬件 GPU 通过 DXGI 交换链直接绕过
    /// GDI 重定向表面，而 Lavapipe 通过 `GetDC` + `StretchDIBits` 写入重定向位图，冷启动可见后 DWM 可能
    /// 长期停留在未提交的全透明状态。此函数仅在禁用 DWM 帧扩展且窗口可见时执行一次：
    /// 1. 再次确认 `DWMSBT_NONE`、`MARGINS{0,0,0,0}` 与 `SWP_FRAMECHANGED`；
    /// 2. 触发 `RedrawWindow` 刷新帧态；
    /// 3. 通过 1x1 兼容位图执行一次 `PrintWindow(..., PW_RENDERFULLCONTENT)` 并 `DwmFlush`，
    ///    在不修改任何 DWM 视觉属性的前提下唤醒重定向表面合成。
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

    /// 单独为窗口应用 Win11 DWM 圆角偏好，并同步更新每窗配置记录。
    ///
    /// 若窗口当前处于 [`WindowBackdropMaterial::Transparent`] 模式，仍会更新每窗配置
    /// 以便退出透明模式后恢复，但实际写入 DWM 的圆角策略保持强制
    /// [`crate::window::WindowCornerPreference::DoNotRound`]。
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

    /// 按显式每窗配置为无边框窗口应用 DWM 圆角与阴影（不涉及消息子类化）。
    ///
    /// 仅当 `borderless_shadow == true` 或存在活跃后景材质（`has_backdrop` / `backdrop_extended`）时
    /// 调用 `DwmExtendFrameIntoClientArea`；当无阴影且无后景时不扩展 1px 顶边帧。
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

            // 若自定义边框子类或窗口配置已启用 DWM 系统背景材质，则保留全客户区扩展边距；
            // 软光栅等禁用帧扩展模式强制重置为 (0,0,0,0)；若窗口此前曾扩展过边距，也显式归零避免残留。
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

            // 触发非客户区重新计算。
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

    /// 按已记录的每窗配置为无边框窗口应用 DWM 圆角与阴影（未记录时沿用 [`BorderlessDwmConfig::default`]）。
    pub fn apply_borderless_dwm(hwnd: isize) {
        let cfg = borderless_dwm_config(hwnd);
        let has_backdrop = subclass_metrics(hwnd)
            .is_some_and(|metrics| metrics.backdrop_extended.load(Ordering::Acquire));
        apply_borderless_dwm_with_config(hwnd, cfg, has_backdrop);
    }

    /// 重刷无边框窗口的 DWM 圆角、帧扩展（含活跃后景材质）与 `SWP_FRAMECHANGED`。
    ///
    /// 用于 `WM_DWMCOMPOSITIONCHANGED` 及清除 `SetWindowRgn` 后恢复现代 DWM 合成帧，
    /// 绝不设置会破坏 Windows 11 Mica/Acrylic 材质与阴影的 `DWMNCRP_DISABLED`。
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

    /// 在 `WM_DPICHANGED` 或从最小化恢复时幂等重刷 DWM 全客户区玻璃边距。
    ///
    /// 仅当窗口已开启系统后景扩展（`backdrop_extended == true`）且未禁用 DWM 帧扩展
    /// （如非软光栅路径）时，调用 `DwmExtendFrameIntoClientArea(hwnd, &MARGINS(-1, -1, -1, -1))`；
    /// 刻意不发送 `SWP_FRAMECHANGED`，避免触发非客户区重算导致闪烁或重入。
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

    /// 安装 Win32 自定义边框子类化并启用 DWM 属性。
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

    /// 更新窗口标题栏/边框的沉浸式深色模式。
    pub fn set_dark_mode(hwnd: isize, dark: bool) {
        let hwnd_ptr = hwnd_from_isize(hwnd);
        // windows 0.62.2 未公开 BOOL 类型；DWM 深色模式属性需要的是 32 位布尔值，直接用 i32。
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

    /// 进程内窗口已分配的原生 `HICON` 注册表（小图标、大图标），用于在替换或销毁时释放 GDI 资源。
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

    /// 将多分辨率窗口图标写入指定 `HWND` 的大小图标槽位（`WM_SETICON`）。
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

    /// 读取 Windows 注册表 `AppsUseLightTheme` 判断当前系统是否偏好深色模式。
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

    /// 读取 Windows 注册表 `EnableTransparency` 判断当前系统是否开启透明效果。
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

/// 在给定 HWND 上安装自定义边框处理。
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

/// 根据后景扩展态与无边框阴影开关计算 `DwmExtendFrameIntoClientArea` 边距。
///
/// - 存在活跃后景材质（`backdrop_extended == true`）时返回 `Some((-1, -1, -1, -1))`；
/// - 否则若 `borderless_shadow == true` 返回 `Some((0, 0, 1, 0))` 恢复无边框阴影；
/// - 当 `borderless_shadow == false` 且无后景材质时返回 `None`（跳过 1px 顶边扩展）。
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

/// 计算考虑「禁用 DWM 帧扩展」约束后的最终 `DwmExtendFrameIntoClientArea` 边距。
///
/// 当 `disable_frame_extension == true`（例如 Windows 软光栅 / Lavapipe GDI WSI 路径）时，
/// 无论是否请求后景材质或无边框阴影，始终返回 `(0, 0, 0, 0)`，防止 DWM 将 alpha=0 的
/// GDI 重定向表面合成为整窗全透明隐形。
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

/// 结合「禁用帧扩展」与「历史是否曾扩展过非零边距」计算无边框 DWM 边距调用决策。
///
/// - `disable_frame_extension == true`：始终返回 `Some((0, 0, 0, 0))`，强制撤销可能残留的非零玻璃边距；
/// - `backdrop_extended == true`：返回 `Some((-1, -1, -1, -1))`；
/// - `borderless_shadow == true`：返回 `Some((0, 0, 1, 0))`；
/// - 两者皆为 `false` 但 `previously_extended == true`：返回 `Some((0, 0, 0, 0))` 显式归零；
/// - 两者皆为 `false` 且从未扩展过（如幽灵覆盖窗）：返回 `None` 跳过调用。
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

/// 禁用或恢复指定窗口的 DWM 帧扩展（`DwmExtendFrameIntoClientArea`）。
///
/// 在 Windows 软光栅（如 Mesa Lavapipe）或非预乘 GDI WSI 路径下调用 `disabled = true`，
/// 会立即将 `DWMWA_SYSTEMBACKDROP_TYPE` 设为 `None` 并将帧边距重置为 `MARGINS{0,0,0,0}`，
/// 同时阻止后续子类化、后景同步或 `WM_DWMCOMPOSITIONCHANGED` 重新写入非零玻璃边距。
/// 非 Windows 平台或空句柄安全无操作。
/// 窗口首次进入可见态（`WM_SHOWWINDOW`）时的 DWM 帧处理动作。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum FirstShowDwmAction {
    /// 无需额外 DWM 操作。
    None,
    /// 硬件 GPU 且启用了系统后景材质：重刷全客户区玻璃扩展边距。
    RestoreBackdrop,
    /// 软光栅禁用 DWM 帧扩展：在窗口变为可见后显式重刷 `DWMSBT_NONE` 与 `MARGINS{0,0,0,0}`。
    EnforceZeroMarginsAndCommit,
}

/// 决策窗口首次显示（`WM_SHOWWINDOW`）时应执行的 DWM 帧同步策略。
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

/// 触发幂等重刷全客户区 DWM 玻璃边距（`MARGINS(-1, -1, -1, -1)`）的窗口事件来源。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum DwmMarginResyncTrigger {
    /// 跨显示器或系统缩放变更（`WM_DPICHANGED`）。
    DpiChanged,
    /// 窗口尺寸消息（`WM_SIZE`），携带此前是否处于最小化态以及 Win32 `SIZE_*` 类型值。
    SizeEvent {
        /// 本次 `WM_SIZE` 到达前窗口是否处于最小化状态。
        was_minimized: bool,
        /// Win32 `WM_SIZE` 的 `wparam` 类型（`0 = SIZE_RESTORED`、`1 = SIZE_MINIMIZED`、`2 = SIZE_MAXIMIZED`）。
        size_type: u32,
    },
}

/// 决策在 `WM_DPICHANGED` 或 `WM_SIZE` 路径中是否应幂等重刷 DWM 全客户区玻璃边距。
///
/// 仅当同时满足以下条件时返回 `Some((-1, -1, -1, -1))`：
/// - 窗口已启用后景玻璃扩展（`backdrop_extended == true`）且未禁用 DWM 帧扩展（`!frame_ext_disabled`）；
/// - 触发源为 `WM_DPICHANGED`，或为从最小化态（`was_minimized == true`）恢复至
///   `SIZE_RESTORED (0)` / `SIZE_MAXIMIZED (2)` 的 `WM_SIZE`。
///
/// 常规高频拖拽缩放（`was_minimized == false`）与进入最小化（`SIZE_MINIMIZED`）一律返回 `None`，
/// 且调用方仅执行幂等 `DwmExtendFrameIntoClientArea` 而**不发送 `SWP_FRAMECHANGED`**，避免重入闪烁。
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

/// 在 Windows 软光栅首次可见呈帧后促使 DWM 提交 GDI 重定向表面。
///
/// 仅在已禁用 DWM 帧扩展且窗口处于可见态时生效；非 Windows 平台或空句柄安全返回 `false`。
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

/// 为指定原生窗口应用 Win11 DWM 圆角偏好（`DWMWA_WINDOW_CORNER_PREFERENCE`）。
///
/// 非 Windows 平台或空句柄安全返回 `false`，从不 panic。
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

/// 按显式每窗配置为无边框窗口应用 DWM 圆角与阴影，并持久化记录该窗口配置供子类化与
/// `WM_DWMCOMPOSITIONCHANGED` 复用。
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

/// 清理指定原生窗口在进程内缓存的无边框 DWM 配置记录（窗口销毁时调用）。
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

/// 按已记录的每窗配置为无边框窗口应用 DWM 圆角与阴影。
///
/// 若窗口尚未记录每窗配置，则回退至 [`BorderlessDwmConfig::default`]。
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

/// 无边框子类化窗口过程对非客户区绘制/擦除/激活/标题图标消息的处理决策。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) enum SubclassNcAction {
    /// 直接返回指定 `LRESULT`，不进入 `DefSubclassProc`。
    Return(isize),
    /// 临时摘除 `WS_CAPTION` 后透传 `DefSubclassProc` 并立即恢复原样式
    /// （用于 `WM_NCACTIVATE`、`WM_SETTEXT`、`WM_SETICON`）。
    PassThroughWithoutCaption,
    /// 未命中非客户区拦截，由调用方继续处理。
    Unhandled,
}

/// 判定无边框子类化窗口过程对非客户区及标题/图标消息的分发结果。
#[must_use]
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) const fn resolve_subclass_nc_action(msg: u32) -> SubclassNcAction {
    // Win32 常量：
    // WM_SETTEXT = 0x000C, WM_ERASEBKGND = 0x0014, WM_SETICON = 0x0080,
    // WM_NCPAINT = 0x0085, WM_NCACTIVATE = 0x0086,
    // WM_NCUAHDRAWCAPTION = 0x00AE, WM_NCUAHDRAWFRAME = 0x00AF。
    match msg {
        0x0085 | 0x00AE | 0x00AF => SubclassNcAction::Return(0),
        0x0014 => SubclassNcAction::Return(1),
        0x000C | 0x0080 | 0x0086 => SubclassNcAction::PassThroughWithoutCaption,
        _ => SubclassNcAction::Unhandled,
    }
}

/// 无边框子类化窗口过程对 `WM_NCCALCSIZE` 的处理决策（复用共享 [`crate::resize::NcCalcSizeAction`]）。
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) type SubclassNcCalcSizeAction = crate::resize::NcCalcSizeAction;

/// 判定无边框子类化窗口过程对 `WM_NCCALCSIZE` 的处理策略。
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

/// 重刷无边框窗口的 DWM 圆角、帧扩展（含活跃后景材质）与 `SWP_FRAMECHANGED`。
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

/// 设置 DWM 深色模式属性。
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

/// 将跨平台多分辨率 [`crate::window::WindowIcon`] 应用到指定原生窗口（Win32 `WM_SETICON`）。
///
/// 在非 Windows 平台或空句柄/空图标下安全返回 `false`，从不 panic。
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

/// 查询操作系统当前是否偏好深色主题（Windows 读取 `AppsUseLightTheme`；不支持的平台返回 `None`）。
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

/// 查询操作系统当前是否开启窗口透明效果（Windows 读取 `EnableTransparency`；其他平台返回 `None`）。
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

/// 计算不同 DWM 系统背景材质所需的 `DwmExtendFrameIntoClientArea` 边距 `(left, right, top, bottom)`。
///
/// Windows 11 的 `DWMWA_SYSTEMBACKDROP_TYPE`（Mica / Tabbed / Acrylic）要求通过 `-1` 将 DWM 帧
/// 扩展至整块客户区，否则 DWM 不会向无边框窗口的客户区绘制背景材质，预乘透明清屏区域会透出纯白底面；
/// 关闭材质（[`WindowBackdropMaterial::None`]）时则恢复顶部 1px 阴影边距 `(0, 0, 1, 0)`。
#[must_use]
pub const fn backdrop_dwm_frame_margins(material: WindowBackdropMaterial) -> (i32, i32, i32, i32) {
    backdrop_dwm_frame_margins_with_shadow(material, true)
}

/// 按后景材质与无边框阴影开关计算 `DwmExtendFrameIntoClientArea` 边距 `(left, right, top, bottom)`。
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

/// 将无边框窗口的圆角偏好解析为实际写入 `DWMWA_WINDOW_CORNER_PREFERENCE` 的显式策略。
///
/// 在无边框窗口上将 [`crate::window::WindowCornerPreference::Default`] 显式解析为
/// [`crate::window::WindowCornerPreference::Round`]（`DWMWCP_ROUND`），避免 DWM 在
/// `WM_NCCALCSIZE` 归零或 `SetWindowRgn` 清除后按默认启发式退化为直角；
/// 其他显式偏好值（`Round` / `RoundSmall` / `DoNotRound`）原样返回。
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

/// 解析给定后景材质下应写入 `DWMWA_WINDOW_CORNER_PREFERENCE` 的圆角偏好。
///
/// [`WindowBackdropMaterial::Transparent`] 强制使用 [`crate::window::WindowCornerPreference::DoNotRound`]
/// 避免 DWM 系统圆角遮罩裁切透明异形窗口；切回其他材质时通过
/// [`resolve_borderless_corner_preference`] 恢复无边框窗口的显式圆角策略。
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

/// 解析运行时动态设置窗口圆角偏好时实际应写入 DWM 的策略。
///
/// 当窗口处于 [`WindowBackdropMaterial::Transparent`] 模式时强制维持
/// [`crate::window::WindowCornerPreference::DoNotRound`]，避免系统圆角遮罩裁切透明异形窗口；
/// 非透明模式下按请求原样下发。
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

/// 设置 Windows 11 DWM 系统背景材质（`DWMWA_SYSTEMBACKDROP_TYPE = 38`），
/// 并同步调整 `DwmExtendFrameIntoClientArea` 边距以确保材质真正覆盖客户区。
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

/// 探测沉浸式后景的系统取值，返回被系统真正接受的取值。
///
/// 做法是「写入后回读」：向真实窗口写入候选 `DWMWA_SYSTEMBACKDROP_TYPE`，再读回
/// 同一属性；只有读回值等于写入值才认为该取值被接受。
///
/// 但回读相等并不充分。本机实测（Windows 11 build 26100）：该属性其实只是一个整数
/// 存储，`DwmSetWindowAttribute` 对 0..=4 之外的任意值（含 `999`、`65536`）都返回
/// `S_OK`，`DwmGetWindowAttribute` 原样回读。因此探测先写入必然非法的哨兵值作负对照：
/// 一旦哨兵也被原样回读，就说明回读通道没有判别力，本函数返回 `None`，绝不猜测。
///
/// 返回 `Some(value)` 表示某候选值通过了「可判别」的写入回读校验；返回 `None` 表示
/// 无法确认（非 Windows、窗口句柄为 0、系统不改写属性、哨兵被回显）。
///
/// 本函数从不 panic，可在无头环境安全调用（`hwnd == 0` 直接返回 `None`）。探测会
/// 临时改写窗口材质并在结束时恢复原值。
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

/// 运行时能否解析出未公开导出 `user32.dll!SetWindowCompositionAttribute`。
///
/// 这是亚克力自定义色调子档的专属能力探测：该导出不在导入库里，只能运行时
/// `GetProcAddress`；解析失败就说明这条通道在这台机器上不存在，界面必须禁用该
/// 子档。函数本身不做窗口级写入，因此可在创建窗口之前调用，且从不 panic。
///
/// 「冒烟探测」由宿主在真正下发时通过 [`set_window_accent_tint`] 的返回值完成：
/// 这里只保证导出存在，返回值才代表系统接受了这次写入。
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

/// 通过未公开的 accent policy 通道设置亚克力自定义色调。
///
/// 该函数与 [`set_window_backdrop`] 是两条平行的写入路径，宿主必须按实际生效的
/// 材质二选一，绝不能同时下发。`argb` 是 ABGR 顺序的色调（alpha 分量参与半透明）。
///
/// 返回 `true` 表示调用成功且系统接受了本次写入；导出解析失败、窗口句柄为 0、
/// 或系统拒绝时返回 `false`。本函数从不 panic。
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

/// 关闭 accent policy 通道，把窗口交还给默认合成。
///
/// 从亚克力自定义色调切到其它材质时必须调用一次，避免上一档的亚克力继续叠加在
/// 新的系统材质之上。返回 `false` 表示没有可用的通道或系统拒绝；从不 panic。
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
        // 无头 / 尚未创建窗口时探测必须安静地返回「无法确认」，不能 panic。
        assert_eq!(
            probe_immersive_backdrop(0),
            None,
            "a headless probe must never confirm a system value"
        );
    }

    #[test]
    fn accent_policy_resolution_is_headless_safe() {
        // 导出解析可能成功也可能失败，取决于运行环境；两种结果都合法，但绝不能 panic。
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
        // UI 逻辑矩形 (900, 0, 46, 38) → 物理像素 (1125..1182.5, 0..47.5)
        // → Win32 逻辑像素 (750..788.33, 0..31.67)。
        let frame_rect = FrameHitMetrics::ui_rect_to_frame_logical(
            Rect::new(900.0, 0.0, 46.0, 38.0),
            ui_scale,
            dpi_scale,
        );
        assert!((frame_rect.origin.x - 750.0).abs() < 0.01, "{frame_rect:?}");
        assert!((frame_rect.origin.y - 0.0).abs() < 0.01);
        assert!((frame_rect.size.x - 46.0 * ui_scale / dpi_scale).abs() < 0.01);
        assert!((frame_rect.size.y - 38.0 * ui_scale / dpi_scale).abs() < 0.01);

        // UI 逻辑 (1.0, 1.0) 缩放下必须与旧口径（rect / dpi_scale）完全一致。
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
        // 先写入脏数据模拟旧实现误填全部三枚按钮与标题栏高度。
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

        // `WM_NCHITTEST` 收到的物理客户区坐标先除以 DPI 缩放，再与热区比较。
        // 物理像素 (920 * 1.25 = 1150, 15 * 1.25 = 18.75) → Win32 逻辑 (767, 13)。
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

        // 旧实现漏乘 `ui_scale`，会把热区压到 (600..630)，同一点将落在区外；
        // 这里显式复算旧口径，确保该回归一旦复活能被本测试捕获。
        let legacy_right = ((900.0 + 46.0) / dpi_scale).round() as i32;
        assert!(
            inside_x > legacy_right,
            "the probe point must fall outside the legacy hot zone so the two conversions really differ"
        );
        // 左侧边界同样必须精确：热区左沿减一像素点在区外。
        assert!(!hit(749, inside_y));
        // 上边界为 0：负坐标必然在外。
        assert!(!hit(inside_x, -1));
    }

    #[test]
    fn evaluate_nchittest_never_returns_caption_and_returns_client_when_maximized() {
        let metrics = FrameHitMetrics::new();
        metrics.set_scale_factor(1.0);
        // 即使调用方写入了 title_bar_height，WM_NCHITTEST 也绝不返回 HTCAPTION。
        metrics.set_title_bar_height(48.0);
        metrics.set_maximize_button_rect(Rect::new(900.0, 0.0, 46.0, 32.0));

        // 标题栏空白区（非外圈 6px 缩放边框）必须返回 Client
        assert_eq!(
            evaluate_frame_nchittest(&metrics, 200, 20, 1000, 700, false, true),
            FrameHitResult::Client
        );
        // 非最大化下外圈四边与四角返回缩放方向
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
        // 最大化按钮优先于顶边缩放
        assert_eq!(
            evaluate_frame_nchittest(&metrics, 910, 2, 1000, 700, false, true),
            FrameHitResult::MaxButton
        );
        // 最大化状态下四边与四角均返回 Client（不再触发外圈缩放）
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

        // WM_NCPAINT 与未公开 WM_NCUAH* 返回 0，WM_ERASEBKGND 返回 1。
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

        // WM_NCACTIVATE / WM_SETTEXT / WM_SETICON 必须临时摘除 WS_CAPTION 透传默认过程。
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

        // 其他消息不命中非客户区拦截。
        assert_eq!(
            resolve_subclass_nc_action(WM_PAINT_RAW),
            SubclassNcAction::Unhandled
        );

        // WM_NCCALCSIZE：最小化透传，wparam == 0 返回 0，最大化忽略锚点，非最大化按不动边返回 WVR_ALIGN*。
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
        // 空句柄在任何平台下都必须安全早退，不得 panic。
        refresh_borderless_dwm_frame(0);
        set_window_dwm_frame_extension_disabled(0, true);
        set_window_dwm_frame_extension_disabled(0, false);
    }

    #[test]
    fn resolve_dwm_frame_margins_forces_zero_when_frame_extension_disabled() {
        // 软光栅（如 Windows + Mesa Lavapipe）下，无论后景或无边框阴影开关状态，一律归零边距。
        assert_eq!(resolve_dwm_frame_margins(true, true, true), (0, 0, 0, 0));
        assert_eq!(resolve_dwm_frame_margins(true, false, true), (0, 0, 0, 0));
        assert_eq!(resolve_dwm_frame_margins(false, true, true), (0, 0, 0, 0));
        assert_eq!(resolve_dwm_frame_margins(false, false, true), (0, 0, 0, 0));
        // 硬件 GPU 常规路径保持原有边距语义。
        assert_eq!(
            resolve_dwm_frame_margins(true, true, false),
            (-1, -1, -1, -1)
        );
        assert_eq!(resolve_dwm_frame_margins(false, true, false), (0, 0, 1, 0));
        assert_eq!(resolve_dwm_frame_margins(false, false, false), (0, 0, 0, 0));
    }

    #[test]
    fn resolve_borderless_dwm_margins_with_history_resets_prior_extension_and_skips_ghost() {
        // 禁用帧扩展时始终返回 Some((0,0,0,0)) 以显式撤销建窗阶段可能已写入的非零边距。
        assert_eq!(
            resolve_borderless_dwm_margins_with_history(true, true, true, false),
            Some((0, 0, 0, 0))
        );
        assert_eq!(
            resolve_borderless_dwm_margins_with_history(false, true, true, true),
            Some((0, 0, 0, 0))
        );
        // 曾扩展过边距的窗口在关闭后景与阴影时必须显式重置为 (0,0,0,0)。
        assert_eq!(
            resolve_borderless_dwm_margins_with_history(false, false, false, true),
            Some((0, 0, 0, 0))
        );
        // 从未扩展过的无阴影幽灵窗保持跳过调用（ADR-0076）。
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

        // 模拟进入透明裁剪态：切至 Transparent 后景并施加 GDI 裁剪区域。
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

        // 模拟退出透明裁剪态：清除区域、恢复 Tabbed 后景并重刷无边框 DWM 帧。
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

        // 开启后景扩展且未禁用帧扩展时：DPI 变更与从最小化恢复（还原/最大化）返回全客户区玻璃边距。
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

        // 高频常规缩放（非最小化恢复）与进入最小化绝不触发重刷。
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

        // 未启用后景扩展或已禁用帧扩展（软光栅路径）一律跳过。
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
