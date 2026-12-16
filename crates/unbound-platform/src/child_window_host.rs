//! 安全区嵌入式原生子窗口宿主、主窗焦点与中文 IME 让渡状态机及 Airspace 避让协同。
//!
//! 为 WebView2 子窗口直显模式与离屏焦点输入提供平台层支撑：
//!
//! * **安全区子窗口宿主（[`ChildWindowHost`]）**：按逻辑或物理像素矩形严格裁剪至舞台安全区
//!   （自动避开顶部融合标题栏、右上角触发区与底部导航栏），支持即时显隐切换、父窗口尺寸与
//!   DPI 联动，以及销毁 / `Drop` 时的零窗口句柄泄漏保证；
//! * **焦点与中文 IME 让渡（[`ChildFocusYieldState`]）**：当嵌入式子窗口持焦时，主窗口消息循环
//!   主动让渡键盘消息与全部 `WM_IME_*` 输入法消息，失焦、切回画布或子窗口隐藏/销毁后恢复；
//! * **Airspace 避让协同（[`ChildAirspaceCoordinator`]）**：与既有 [`PopupHostRegistry`] 协同，
//!   在存在活跃子窗口时强制原生弹出窗置顶（`WS_EX_TOPMOST` / `HWND_TOPMOST`）、产出置顶重申动作，
//!   并按策略支持重叠期临时挂起与恢复，消除原生子窗口 Airspace 遮挡残留。

use std::sync::atomic::{AtomicU64, Ordering};

use crate::popup_host::{PopupHostEntry, PopupHostRegistry, PopupSyncAction, PopupWindowConfig};
use crate::window::{PlatformError, ScreenRect};
use crate::windows::WindowId;

/// Win32 嵌入式子窗口样式位常量（独立于目标平台暴露，便于跨平台无头单测验证）。
pub mod child_window_style_bits {
    /// 子窗口主样式（`WS_CHILD`）。
    pub const WS_CHILD: u32 = 0x4000_0000;
    /// 裁剪子窗口区域以减少重绘闪烁（`WS_CLIPCHILDREN`）。
    pub const WS_CLIPCHILDREN: u32 = 0x0200_0000;
    /// 裁剪同级兄弟子窗口（`WS_CLIPSIBLINGS`）。
    pub const WS_CLIPSIBLINGS: u32 = 0x0400_0000;
    /// 初始可见样式（`WS_VISIBLE`）。
    pub const WS_VISIBLE: u32 = 0x1000_0000;
    /// 禁止向父窗口发送 `WM_PARENTNOTIFY`（`WS_EX_NOPARENTNOTIFY`）。
    pub const WS_EX_NOPARENTNOTIFY: u32 = 0x0000_0004;
    /// 保持窗口当前尺寸（`SWP_NOSIZE`）。
    pub const SWP_NOSIZE: u32 = 0x0001;
    /// 保持窗口当前位置（`SWP_NOMOVE`）。
    pub const SWP_NOMOVE: u32 = 0x0002;
    /// 保持窗口当前 Z 序（`SWP_NOZORDER`）。
    pub const SWP_NOZORDER: u32 = 0x0004;
    /// 不激活或抢占窗口焦点（`SWP_NOACTIVATE`）。
    pub const SWP_NOACTIVATE: u32 = 0x0010;
    /// 刷新窗口样式缓存与非客户区框架（`SWP_FRAMECHANGED`）。
    pub const SWP_FRAMECHANGED: u32 = 0x0020;
    /// 事后补加父窗口样式位后刷新 Win32 样式缓存所需的 `SetWindowPos` 标志组合。
    pub const PARENT_STYLE_REFRESH_SWP_FLAGS: u32 =
        SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED;
}

/// 计算为父窗口补加 `WS_CLIPCHILDREN` 后的目标样式位。
///
/// 若原样式尚未包含 `WS_CLIPCHILDREN`，返回叠加后的新样式位（调用方须随即携带
/// [`child_window_style_bits::PARENT_STYLE_REFRESH_SWP_FLAGS`] 调用 `SetWindowPos` 刷新样式缓存）；
/// 若已包含则返回 `None` 表示无需变更。
#[must_use]
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) const fn resolve_parent_clip_children_style_update(current_style: u32) -> Option<u32> {
    if (current_style & child_window_style_bits::WS_CLIPCHILDREN) == 0 {
        Some(current_style | child_window_style_bits::WS_CLIPCHILDREN)
    } else {
        None
    }
}

/// 嵌入式子窗口唯一逻辑标识。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ChildWindowId(pub u64);

static NEXT_CHILD_WINDOW_ID: AtomicU64 = AtomicU64::new(1);

impl ChildWindowId {
    /// 分配一个进程内单调递增的子窗口逻辑 ID。
    #[must_use]
    pub fn next() -> Self {
        Self(NEXT_CHILD_WINDOW_ID.fetch_add(1, Ordering::Relaxed))
    }
}

/// 相对父窗口客户区原点的物理像素矩形。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct ChildWindowRect {
    /// 相对父窗口客户区左上角的物理 X 偏移。
    pub x: i32,
    /// 相对父窗口客户区左上角的物理 Y 偏移。
    pub y: i32,
    /// 物理像素宽度。
    pub width: u32,
    /// 物理像素高度。
    pub height: u32,
}

impl ChildWindowRect {
    /// 构造一个相对父窗口客户区的物理像素矩形。
    #[must_use]
    pub const fn new(x: i32, y: i32, width: u32, height: u32) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    /// 构造一个空矩形（宽高为 0）。
    #[must_use]
    pub const fn empty() -> Self {
        Self {
            x: 0,
            y: 0,
            width: 0,
            height: 0,
        }
    }

    /// 按逻辑像素与 DPI 缩放因子换算为客户区物理像素矩形。
    #[must_use]
    pub fn from_logical(x: f64, y: f64, width: f64, height: f64, scale_factor: f64) -> Self {
        logical_rect_to_physical(x, y, width, height, scale_factor)
    }

    /// 判断矩形是否为空（宽度或高度为 `0`）。
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.width == 0 || self.height == 0
    }

    /// 结合父窗口客户区屏幕原点，换算为全局屏幕物理矩形。
    #[must_use]
    pub const fn to_screen_rect(&self, parent_client_origin: (i32, i32)) -> ScreenRect {
        ScreenRect::new(
            parent_client_origin.0.saturating_add(self.x),
            parent_client_origin.1.saturating_add(self.y),
            self.width,
            self.height,
        )
    }

    /// 判断两个客户区矩形是否存在非空交集。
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

/// 将逻辑像素矩形按有效缩放因子换算为物理像素矩形（负宽高自动钳制为 `0`）。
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

/// 舞台安全区四周保留边距（用于避开顶部融合标题栏、右上角触发区与底部导航栏）。
#[derive(Copy, Clone, Debug, Default, PartialEq)]
pub struct SafeAreaInsets {
    /// 顶部保留边距（例如融合标题栏高度）。
    pub top: f64,
    /// 右侧保留边距（例如右上角触发区或右侧工具栏宽度）。
    pub right: f64,
    /// 底部保留边距（例如底部导航栏高度）。
    pub bottom: f64,
    /// 左侧保留边距（例如左侧导航栏宽度）。
    pub left: f64,
    /// 是否以物理像素表示；为 `false` 时按逻辑像素并在换算时乘以 `scale_factor`。
    pub is_physical: bool,
}

impl SafeAreaInsets {
    /// 构造以逻辑像素计量的舞台安全区边距。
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

    /// 构造以物理像素计量的舞台安全区边距。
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

    /// 结合父窗口客户区物理尺寸与 DPI 缩放因子，计算最终舞台安全区物理矩形。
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

/// 将期望的子窗口客户区矩形严格裁剪至舞台安全区之内（取几何交集）。
///
/// 当期望矩形与安全区无交集或任一矩形为空时，返回 [`ChildWindowRect::empty()`]。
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

/// 原生弹出窗与活跃子窗口重叠时的 Airspace 避让策略。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum ChildAirspacePolicy {
    /// 默认策略：原生 `WS_POPUP` 强制置顶（`WS_EX_TOPMOST` / `HWND_TOPMOST`）浮于子窗口之上，
    /// 子窗口保持可见，同时每次子窗口更新时重申弹出窗置顶 Z 序。
    #[default]
    FloatPopupTopmost,
    /// 严格避让策略：除强制弹出窗置顶外，当存在与子窗口区域重叠的活跃弹出窗时临时隐藏子窗口，
    /// 弹出窗全部关闭或移出重叠区后自动恢复显示。
    SuspendChildOnOverlap,
}

/// 创建 [`ChildWindowHost`] 所需的完整配置。
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct ChildWindowConfig {
    /// 所属父窗口逻辑 ID。
    pub parent_window: WindowId,
    /// 父窗口原生句柄（Win32 下为 `HWND` 整数值；无头或非 Windows 下可为 `0`）。
    pub parent_hwnd: isize,
    /// 父窗口当前客户区物理宽度。
    pub parent_width: u32,
    /// 父窗口当前客户区物理高度。
    pub parent_height: u32,
    /// 父窗口当前 DPI 缩放因子（`1.0` 对应 96 DPI）。
    pub scale_factor: f64,
    /// 舞台安全区保留边距。
    pub safe_area_insets: SafeAreaInsets,
    /// 期望的子窗口客户区物理矩形（将自动裁剪至安全区内）。
    pub desired_rect: ChildWindowRect,
    /// 创建后是否立即显示。
    pub visible: bool,
    /// 与原生弹出窗协同的 Airspace 避让策略。
    pub airspace_policy: ChildAirspacePolicy,
}

impl ChildWindowConfig {
    /// 构造默认子窗口配置（初始可见、采用 `FloatPopupTopmost` 策略）。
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

    /// 设置 DPI 缩放因子。
    #[must_use]
    pub const fn with_scale_factor(mut self, scale_factor: f64) -> Self {
        self.scale_factor = scale_factor;
        self
    }

    /// 设置舞台安全区边距。
    #[must_use]
    pub const fn with_safe_area_insets(mut self, insets: SafeAreaInsets) -> Self {
        self.safe_area_insets = insets;
        self
    }

    /// 设置初始可见性。
    #[must_use]
    pub const fn with_visible(mut self, visible: bool) -> Self {
        self.visible = visible;
        self
    }

    /// 设置 Airspace 避让策略。
    #[must_use]
    pub const fn with_airspace_policy(mut self, policy: ChildAirspacePolicy) -> Self {
        self.airspace_policy = policy;
        self
    }

    /// 计算对应的 Win32 子窗口基础样式位（恒含 `WS_CHILD | WS_CLIPCHILDREN | WS_CLIPSIBLINGS`）。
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

    /// 计算对应的 Win32 扩展窗口样式位（`WS_EX_NOPARENTNOTIFY`）。
    #[must_use]
    pub const fn win32_ex_style_bits(&self) -> u32 {
        child_window_style_bits::WS_EX_NOPARENTNOTIFY
    }
}

/// 底层子窗口原生操作接缝（供 Win32 原生后端与跨平台无头测试桩共同实现）。
pub trait ChildWindowOps {
    /// 创建子窗口并返回原生句柄值（非零表示有效句柄）。
    fn create_child(
        &mut self,
        parent_hwnd: isize,
        rect: ChildWindowRect,
        visible: bool,
        style_bits: u32,
        ex_style_bits: u32,
    ) -> Result<isize, PlatformError>;

    /// 更新子窗口客户区几何矩形（不改变焦点与 Z 序）。
    fn set_bounds(&mut self, child_hwnd: isize, rect: ChildWindowRect);

    /// 立即切换子窗口可见性（`false` 时立刻隐藏）。
    fn set_visible(&mut self, child_hwnd: isize, visible: bool);

    /// 销毁子窗口并释放系统句柄。
    fn destroy_child(&mut self, child_hwnd: isize);

    /// 将键盘焦点归还至父窗口（子窗口隐藏或销毁时调用）。
    fn restore_parent_focus(&mut self, parent_hwnd: isize);
}

/// 跨平台默认子窗口操作实现：Windows 下调用真实 Win32 API，非 Windows 下为安全无头空实现。
#[derive(Debug, Default)]
pub struct PlatformChildWindowOps {
    #[cfg(not(windows))]
    next_fake_hwnd: isize,
}

impl PlatformChildWindowOps {
    /// 创建当前平台默认的子窗口操作后端。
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

    // 编译期校验跨平台样式刷新标志常量与 Win32 绑定常量完全一致。
    const _: () = assert!(
        (SWP_NOMOVE.0 | SWP_NOSIZE.0 | SWP_NOZORDER.0 | SWP_NOACTIVATE.0 | SWP_FRAMECHANGED.0)
            == super::child_window_style_bits::PARENT_STYLE_REFRESH_SWP_FLAGS
    );

    /// 确保父窗口具备 `WS_CLIPCHILDREN` 样式，避免父窗口绘制覆盖嵌入式子窗口表面。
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

    /// 重申指定原生弹出窗位于 `HWND_TOPMOST` Z 序顶部且不抢占焦点，消除子窗口 Airspace 遮挡。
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

/// 跨平台重申原生弹出窗位于子窗口之上的辅助入口（Windows 调用 `SetWindowPos(HWND_TOPMOST)`）。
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

/// 可观测的无头子窗口操作记录（供单测与集成测试验证显隐、几何更新与零句柄泄漏）。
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

/// 零依赖内存子窗口后端桩：精确跟踪存活句柄集合与全部调用轨迹。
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
    /// 创建新的内存子窗口后端桩。
    #[must_use]
    pub const fn new() -> Self {
        Self {
            next_hwnd: 0x2000,
            live_handles: Vec::new(),
            events: Vec::new(),
        }
    }

    /// 返回当前尚未销毁的活跃句柄数量（销毁后应恒为 `0`）。
    #[must_use]
    pub fn live_handle_count(&self) -> usize {
        self.live_handles.len()
    }

    /// 返回当前存活句柄切片。
    #[must_use]
    pub fn live_handles(&self) -> &[isize] {
        &self.live_handles
    }

    /// 返回按时间顺序记录的全部后端操作事件。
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

/// 共享句柄计数器测试桩：用于在 `ChildWindowHost` 离开作用域执行 `Drop` 后验证零句柄泄漏。
#[derive(Clone, Debug, Default)]
pub struct SharedMockChildWindowOps {
    inner: std::rc::Rc<std::cell::RefCell<MockChildWindowOps>>,
}

impl SharedMockChildWindowOps {
    /// 创建可共享观测的测试桩实例。
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// 查询当前未释放的子窗口句柄数量。
    #[must_use]
    pub fn live_handle_count(&self) -> usize {
        self.inner.borrow().live_handle_count()
    }

    /// 复制并返回当前记录的全部操作事件。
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

/// 嵌入式安全区原生子窗口宿主。
///
/// 负责维护子窗口生命周期、舞台安全区裁剪、父窗口尺寸与 DPI 联动、即时显隐控制，
/// 并在 `destroy()` 或 `Drop` 时无条件释放底层窗口句柄，保证零泄漏。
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
    /// 使用当前平台默认后端创建安全区子窗口宿主。
    pub fn create(config: ChildWindowConfig) -> Result<Self, PlatformError> {
        Self::create_with_ops(config, PlatformChildWindowOps::new())
    }
}

impl<O: ChildWindowOps> ChildWindowHost<O> {
    /// 使用指定子窗口后端创建安全区子窗口宿主（支持无头单测与集成测试注入桩）。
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

    /// 返回子窗口逻辑 ID。
    #[must_use]
    pub const fn id(&self) -> ChildWindowId {
        self.id
    }

    /// 返回所属父窗口逻辑 ID。
    #[must_use]
    pub const fn parent_window(&self) -> WindowId {
        self.parent_window
    }

    /// 返回父窗口原生句柄值。
    #[must_use]
    pub const fn parent_hwnd(&self) -> isize {
        self.parent_hwnd
    }

    /// 返回当前有效的子窗口原生句柄；销毁后返回 `None`。
    #[must_use]
    pub const fn hwnd(&self) -> Option<isize> {
        if self.destroyed || self.child_hwnd == 0 {
            None
        } else {
            Some(self.child_hwnd)
        }
    }

    /// 是否已经销毁。
    #[must_use]
    pub const fn is_destroyed(&self) -> bool {
        self.destroyed
    }

    /// 调用方请求的显隐意图。
    #[must_use]
    pub const fn is_requested_visible(&self) -> bool {
        self.requested_visible
    }

    /// 当前是否处于 Airspace 重叠临时挂起态。
    #[must_use]
    pub const fn is_airspace_suppressed(&self) -> bool {
        self.airspace_suppressed
    }

    /// 子窗口当前实际可见状态（未销毁、请求可见、未被 Airspace 挂起且裁剪后矩形非空）。
    #[must_use]
    pub const fn is_visible(&self) -> bool {
        !self.destroyed && self.effective_visible
    }

    /// 返回当前父窗口客户区物理尺寸。
    #[must_use]
    pub const fn parent_size(&self) -> (u32, u32) {
        self.parent_size
    }

    /// 返回当前生效的 DPI 缩放因子。
    #[must_use]
    pub const fn scale_factor(&self) -> f64 {
        self.scale_factor
    }

    /// 返回调用方期望的客户区物理矩形。
    #[must_use]
    pub const fn desired_rect(&self) -> ChildWindowRect {
        self.desired_rect
    }

    /// 返回当前计算出的舞台安全区物理矩形。
    #[must_use]
    pub const fn safe_area_rect(&self) -> ChildWindowRect {
        self.safe_area_rect
    }

    /// 返回严格裁剪至安全区内的最终子窗口客户区物理矩形。
    #[must_use]
    pub const fn clipped_rect(&self) -> ChildWindowRect {
        self.clipped_rect
    }

    /// 返回与原生弹出窗协同的 Airspace 策略。
    #[must_use]
    pub const fn airspace_policy(&self) -> ChildAirspacePolicy {
        self.airspace_policy
    }

    /// 结合父窗口客户区屏幕原点，返回当前裁剪后子窗口的全局屏幕矩形。
    #[must_use]
    pub const fn screen_rect(&self, parent_client_origin: (i32, i32)) -> ScreenRect {
        self.clipped_rect.to_screen_rect(parent_client_origin)
    }

    /// 读取底层后端操作引用（便于测试检视）。
    #[must_use]
    pub const fn ops(&self) -> &O {
        &self.ops
    }

    /// 更新期望的物理像素矩形，并立即按当前安全区重新裁剪与同步。
    pub fn set_desired_rect(&mut self, desired_rect: ChildWindowRect) {
        if self.destroyed {
            return;
        }
        self.desired_rect = desired_rect;
        self.recompute_layout_and_sync();
    }

    /// 按逻辑像素矩形更新期望区域（使用当前 `scale_factor` 换算为物理像素并裁剪至安全区）。
    pub fn set_desired_logical_rect(&mut self, x: f64, y: f64, width: f64, height: f64) {
        let physical = logical_rect_to_physical(x, y, width, height, self.scale_factor);
        self.set_desired_rect(physical);
    }

    /// 更新舞台安全区保留边距，并重新裁剪子窗口矩形。
    pub fn set_safe_area_insets(&mut self, insets: SafeAreaInsets) {
        if self.destroyed {
            return;
        }
        self.safe_area_insets = insets;
        self.recompute_layout_and_sync();
    }

    /// 响应父窗口尺寸或 DPI 变化，重算安全区并联动更新子窗口裁剪矩形与可见态。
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

    /// 立即切换子窗口显隐状态：`visible = false` 立即隐藏底层子窗口句柄。
    pub fn set_visible(&mut self, visible: bool) {
        if self.destroyed {
            return;
        }
        self.requested_visible = visible;
        self.sync_effective_visibility();
    }

    /// 由 Airspace 协同器设置临时挂起态：挂起时立即隐藏子窗口，解除后按原显隐意图恢复。
    pub fn set_airspace_suppressed(&mut self, suppressed: bool) {
        if self.destroyed {
            return;
        }
        self.airspace_suppressed = suppressed;
        self.sync_effective_visibility();
    }

    /// 主动将键盘焦点归还至父窗口（通常在子窗口隐藏、失焦或切回画布时调用）。
    pub fn restore_parent_focus(&mut self) {
        if !self.destroyed {
            self.ops.restore_parent_focus(self.parent_hwnd);
        }
    }

    /// 销毁子窗口并释放原生句柄（幂等，重复调用安全无副作用）。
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

// ============================================================================
// 主窗口焦点与中文 IME (`WM_IME_*`) 让渡状态机
// ============================================================================

/// 键盘与 IME 焦点的当前归属方。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum FocusOwner {
    /// 主窗口画布持焦，常规快捷键、文本输入与主窗 IME 生效。
    #[default]
    Parent,
    /// 指定嵌入式子窗口持焦，主窗口主动让渡键盘与 `WM_IME_*` 消息。
    Child(ChildWindowId),
}

/// 主窗口消息循环收到的输入消息分类。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum MainWindowMessageKind {
    /// 键盘按键消息（`WM_KEYDOWN` / `WM_KEYUP` / `WM_SYSKEYDOWN` / `WM_SYSKEYUP`）。
    KeyInput,
    /// 字符消息（`WM_CHAR` / `WM_SYSCHAR` / `WM_DEADCHAR` / `WM_SYSDEADCHAR`）。
    CharInput,
    /// 输入法消息（全部 `WM_IME_*`）。
    Ime,
    /// 其他非键盘/非 IME 消息。
    Other,
}

/// 主窗口消息处理处置结论。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum MessageDisposition {
    /// 由主窗口正常消费并派发至应用画布。
    HandleInParent,
    /// 主动让渡给持焦子窗口（透传 `DefWindowProcW`，主窗口绝不吞噬或产出画布输入事件）。
    YieldToChild,
}

/// 焦点状态迁移结果。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct FocusYieldTransition {
    /// 迁移前的焦点归属。
    pub previous: FocusOwner,
    /// 迁移后的焦点归属。
    pub current: FocusOwner,
    /// 是否需要调用底层 `SetFocus(parent_hwnd)` 将原生焦点主动归还父窗口。
    pub should_restore_parent_focus: bool,
}

impl FocusYieldTransition {
    /// 焦点归属是否实际发生了变化。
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

/// 判定给定 Win32 消息号是否为 `WM_IME_*` 输入法消息。
#[must_use]
pub const fn is_win32_ime_message(msg: u32) -> bool {
    // Win32 标准常量：
    // WM_IME_STARTCOMPOSITION = 0x010D, WM_IME_ENDCOMPOSITION = 0x010E, WM_IME_COMPOSITION = 0x010F
    // WM_IME_SETCONTEXT = 0x0281 ..= WM_IME_CHAR = 0x0286, WM_IME_REQUEST = 0x0288
    // WM_IME_KEYDOWN = 0x0290, WM_IME_KEYUP = 0x0291
    matches!(
        msg,
        0x010D..=0x010F | 0x0281..=0x0286 | 0x0288 | 0x0290..=0x0291
    )
}

/// 判定给定 Win32 消息号是否为键盘或字符输入消息。
#[must_use]
pub const fn is_win32_keyboard_message(msg: u32) -> bool {
    // WM_KEYDOWN = 0x0100, WM_KEYUP = 0x0101, WM_CHAR = 0x0102, WM_DEADCHAR = 0x0103
    // WM_SYSKEYDOWN = 0x0104, WM_SYSKEYUP = 0x0105, WM_SYSCHAR = 0x0106, WM_SYSDEADCHAR = 0x0107
    matches!(msg, 0x0100..=0x0107)
}

/// 将 Win32 消息号映射为 [`MainWindowMessageKind`]。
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

/// 快捷纯逻辑判定：当子窗口持焦让渡态激活时，主窗口是否应让渡该 Win32 消息。
#[must_use]
pub const fn should_yield_parent_message_to_child(child_focus_yielded: bool, msg: u32) -> bool {
    child_focus_yielded && (is_win32_keyboard_message(msg) || is_win32_ime_message(msg))
}

/// 主窗口与嵌入式子窗口之间的焦点与 IME 让渡状态机。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct ChildFocusYieldState {
    owner: FocusOwner,
}

impl ChildFocusYieldState {
    /// 创建默认由主窗口持焦的让渡状态机。
    #[must_use]
    pub const fn new() -> Self {
        Self {
            owner: FocusOwner::Parent,
        }
    }

    /// 返回当前焦点归属方。
    #[must_use]
    pub const fn owner(&self) -> FocusOwner {
        self.owner
    }

    /// 当前是否正处于向嵌入式子窗口让渡焦点与 IME 的状态。
    #[must_use]
    pub const fn is_yielded_to_child(&self) -> bool {
        matches!(self.owner, FocusOwner::Child(_))
    }

    /// 查询当前持焦的子窗口 ID（若主窗口持焦则返回 `None`）。
    #[must_use]
    pub const fn focused_child(&self) -> Option<ChildWindowId> {
        match self.owner {
            FocusOwner::Child(id) => Some(id),
            FocusOwner::Parent => None,
        }
    }

    /// 嵌入式子窗口获得焦点：主窗口进入键盘与 `WM_IME_*` 让渡态。
    pub fn on_child_focus_gained(&mut self, child_id: ChildWindowId) -> FocusYieldTransition {
        let previous = self.owner;
        self.owner = FocusOwner::Child(child_id);
        FocusYieldTransition {
            previous,
            current: self.owner,
            should_restore_parent_focus: false,
        }
    }

    /// 嵌入式子窗口失去焦点：若其正是当前持焦子窗口，则归还主窗口常规输入路径。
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

    /// 用户切回主窗口画布（主窗口收到 `WM_SETFOCUS` 或点击主画布）：立即恢复主窗口快捷键与 IME。
    pub fn on_parent_focus_gained(&mut self) -> FocusYieldTransition {
        let previous = self.owner;
        self.owner = FocusOwner::Parent;
        FocusYieldTransition {
            previous,
            current: self.owner,
            should_restore_parent_focus: false,
        }
    }

    /// 指定子窗口被隐藏或销毁：若该子窗口当前持焦，则撤销让渡并要求恢复父窗口原生焦点。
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

    /// 判定主窗口消息循环对指定输入消息的处置策略。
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

    /// 直接按 Win32 消息号判定主窗口消息循环的处置策略。
    #[must_use]
    pub const fn classify_win32_message(&self, msg: u32) -> MessageDisposition {
        self.classify_parent_message(classify_win32_message_kind(msg))
    }
}

// ============================================================================
// 与 `PopupHostRegistry` 的 Airspace 避让协同
// ============================================================================

/// 活跃子窗口快照（供 [`ChildAirspaceCoordinator`] 在无借用冲突下计算避让计划）。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct ActiveChildSnapshot {
    /// 子窗口逻辑 ID。
    pub id: ChildWindowId,
    /// 所属父窗口逻辑 ID。
    pub parent_window: WindowId,
    /// 子窗口当前在屏幕坐标系中的裁剪物理矩形。
    pub screen_rect: ScreenRect,
    /// 调用方是否请求其可见（含当前被 Airspace 临时挂起的子窗口，以便弹出窗关闭后恢复）。
    pub active_or_suspended: bool,
    /// Airspace 避让策略。
    pub policy: ChildAirspacePolicy,
}

/// 面向平台执行层的 Airspace 避让同步动作。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum AirspaceSyncAction {
    /// 强制重申原生弹出窗置顶（`HWND_TOPMOST` + `SWP_NOACTIVATE`），确保浮于子窗口之上。
    RaisePopupTopmost { popup_id: u64, window_id: WindowId },
    /// 临时挂起隐藏与弹出窗重叠的子窗口（仅在 `SuspendChildOnOverlap` 策略下产出）。
    SuspendChild { child_id: ChildWindowId },
    /// 解除子窗口的 Airspace 临时挂起态，恢复原显隐状态。
    ResumeChild { child_id: ChildWindowId },
}

/// 单轮 Airspace 协同计算出的确定性避让计划。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AirspaceCoordinationPlan {
    /// 本轮与活跃子窗口存在交互关联（需保持置顶）的弹出窗条目列表。
    pub elevated_popups: Vec<PopupHostEntry>,
    /// 本轮需要执行的 Airspace 同步动作列表。
    pub actions: Vec<AirspaceSyncAction>,
}

/// `ChildWindowHost` 与 [`PopupHostRegistry`] 的 Airspace 避让协同器。
#[derive(Copy, Clone, Debug, Default)]
pub struct ChildAirspaceCoordinator;

impl ChildAirspaceCoordinator {
    /// 在存在活跃子窗口时同步原生弹出窗：自动强制 `topmost = true`，防止弹出窗落入子窗口下方。
    pub fn sync_popup_with_children(
        registry: &mut PopupHostRegistry,
        popup_id: u64,
        config: PopupWindowConfig,
        owner_has_active_child: bool,
    ) -> Option<PopupSyncAction> {
        registry.sync_popup_above_child_windows(popup_id, config, owner_has_active_child)
    }

    /// 综合当前归属父窗口的全部活跃弹出窗与子窗口快照，生成确定性 Airspace 避让计划。
    ///
    /// 规则：
    /// 1. 若存在任何活跃子窗口，归属同一父窗口的全部原生弹出窗均产出 `RaisePopupTopmost`，
    ///    确保弹出窗稳定浮于 `WS_CHILD` 表面之上；
    /// 2. 对采用 [`ChildAirspacePolicy::SuspendChildOnOverlap`] 的子窗口，若存在与其屏幕矩形相交的
    ///    活跃弹出窗则产出 `SuspendChild`，否则产出 `ResumeChild` 以消除遮挡残留；
    /// 3. 对采用 [`ChildAirspacePolicy::FloatPopupTopmost`] 的子窗口，始终确保产出 `ResumeChild`
    ///    （不额外隐藏子窗口，由置顶原生弹出窗安全覆盖）。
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
            // 无活跃子窗口时无需提升弹出窗，但若调用方传入了待恢复的挂起子窗口仍需解除挂起。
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

    /// 将 [`AirspaceCoordinationPlan`] 中针对子窗口的挂起/恢复动作直接应用到宿主实例。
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
        // 1920x1080 物理窗口，1.5x DPI，顶部标题栏 40lp(60px)、右侧触发区 48lp(72px)、底部导航 56lp(84px)
        let insets = SafeAreaInsets::logical(40.0, 48.0, 56.0, 0.0);
        let safe = insets.resolve_safe_area(1920, 1080, 1.5);
        assert_eq!(safe, ChildWindowRect::new(0, 60, 1848, 936));

        // 期望铺满整个窗口 -> 严格裁剪至安全区
        let full = ChildWindowRect::new(0, 0, 1920, 1080);
        assert_eq!(clip_rect_to_safe_area(full, safe), safe);

        // 期望落入顶部标题栏内且与安全区无交集 -> 空矩形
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

            // 立即隐藏
            host.set_visible(false);
            assert!(!host.is_visible());

            // 恢复显示并随父窗口缩小联动裁剪
            host.set_visible(true);
            assert!(host.is_visible());
            host.on_parent_resized(800, 600, 1.0);
            assert_eq!(host.clipped_rect(), ChildWindowRect::new(0, 44, 736, 508));

            // 父窗口缩小至安全区归零 -> 自动隐藏
            host.on_parent_resized(40, 40, 1.0);
            assert!(host.clipped_rect().is_empty());
            assert!(!host.is_visible());
        }

        // 离开作用域自动 Drop 销毁，零句柄泄漏
        assert_eq!(shared.live_handle_count(), 0);
    }

    #[test]
    fn focus_yield_state_machine_yields_keyboard_and_ime_and_restores_on_blur_or_hide() {
        let mut focus = ChildFocusYieldState::new();
        let child = ChildWindowId(42);

        // 初始主窗口持焦：键盘与 IME 均在主窗口处理
        assert_eq!(focus.owner(), FocusOwner::Parent);
        assert_eq!(
            focus.classify_win32_message(0x0100), // WM_KEYDOWN
            MessageDisposition::HandleInParent
        );
        assert_eq!(
            focus.classify_win32_message(0x010F), // WM_IME_COMPOSITION
            MessageDisposition::HandleInParent
        );

        // 子窗口持焦：键盘与全部 WM_IME_* 均让渡给子窗口
        let gained = focus.on_child_focus_gained(child);
        assert!(gained.changed());
        assert!(focus.is_yielded_to_child());
        for msg in [
            0x0100, // WM_KEYDOWN
            0x0101, // WM_KEYUP
            0x0102, // WM_CHAR
            0x0104, // WM_SYSKEYDOWN
            0x010D, // WM_IME_STARTCOMPOSITION
            0x010E, // WM_IME_ENDCOMPOSITION
            0x010F, // WM_IME_COMPOSITION
            0x0281, // WM_IME_SETCONTEXT
            0x0282, // WM_IME_NOTIFY
            0x0288, // WM_IME_REQUEST
        ] {
            assert_eq!(
                focus.classify_win32_message(msg),
                MessageDisposition::YieldToChild,
                "expected msg 0x{msg:04X} to yield to child"
            );
        }

        // 子窗口隐藏或销毁 -> 自动恢复主窗口焦点并要求原生归还焦点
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
