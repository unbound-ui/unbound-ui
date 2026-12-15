//! 操作系统真实顶层可见窗口 Z 序探测（防穿透第三方遮挡窗口）。
//!
//! 拖拽会话跨窗口移动时，仅凭本应用内部维护的窗口矩形表无法得知指针上方是否被第三方
//! 窗口遮挡。本模块提供：
//! - **平台无关纯逻辑层**：[`TopLevelWindowEntry`]、[`ZOrderProbeFilter`]、[`ZOrderHitTarget`]、
//!   [`resolve_topmost_window_at_point`] 及 X11 `_NET_CLIENT_LIST_STACKING` 解析与帧边距换算逻辑，
//!   完整可在无头环境与跨平台单测中验证过滤、不穿透及 `DesktopBlank` / `Unsupported` 语义区分；
//! - **Windows 原生采集层**：基于 `GetTopWindow(None)` + `GetWindow(GW_HWNDNEXT)` 按 OS 真实
//!   Z 序从顶到底扫描，自动跳过本应用 `Ghost` 窗、原生弹窗、被拖源窗、拆出临时窗以及
//!   不可见/最小化/`DWMWA_CLOAKED`/透明穿透窗，一旦命中第三方实体窗即刻短路返回，绝不穿透；
//! - **Linux X11 原生采集层**：基于 EWMH `_NET_CLIENT_LIST_STACKING` 按窗口管理器堆叠序从顶到底
//!   扫描顶层窗口，Wayland 与无头环境显式返回 [`ZOrderHitTarget::Unsupported`] 供上层回退至 MRU。

use crate::linux_backend::{LinuxBackendKind, LinuxDisplayEnv};
use crate::window::ScreenRect;

/// 单次 OS Z 序遍历的最大窗口扫描步数上限，防止异常窗口链表导致死循环。
pub const MAX_Z_ORDER_SCAN: usize = 512;

/// OS 顶层窗口在 Z 序快照中的单个条目描述。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TopLevelWindowEntry {
    /// 原生窗口句柄（Windows 下为 `HWND` 整数值，X11 下为顶层 `Window` XID）。
    pub hwnd: isize,
    /// 窗口所属进程 ID。
    pub process_id: u32,
    /// 窗口外框在屏幕物理坐标系中的矩形。
    pub rect: ScreenRect,
    /// 窗口是否可见（对应 Win32 `IsWindowVisible` 或 X11 `MapState::VIEWABLE`）。
    pub visible: bool,
    /// 窗口是否已最小化（对应 Win32 `IsIconic` 或 X11 `_NET_WM_STATE_HIDDEN`）。
    pub minimized: bool,
    /// 窗口是否被 DWM/桌面切换隐藏（对应 `DWMWA_CLOAKED != 0` 或 X11 非当前虚拟桌面）。
    pub cloaked: bool,
    /// 窗口是否具有鼠标穿透扩展样式（对应 `WS_EX_TRANSPARENT` 或 X11 `InputOnly`）。
    pub click_through: bool,
    /// 窗口是否为全透明分层窗（`WS_EX_LAYERED` 且 `LWA_ALPHA == 0`）。
    pub zero_alpha_layered: bool,
}

impl TopLevelWindowEntry {
    /// 构造一个常规可见、可命中的顶层窗口条目（供测试夹具与虚拟桌面注入复用）。
    #[must_use]
    pub const fn visible_window(hwnd: isize, process_id: u32, rect: ScreenRect) -> Self {
        Self {
            hwnd,
            process_id,
            rect,
            visible: true,
            minimized: false,
            cloaked: false,
            click_through: false,
            zero_alpha_layered: false,
        }
    }

    /// 设置窗口可见标志。
    #[must_use]
    pub const fn with_visible(mut self, visible: bool) -> Self {
        self.visible = visible;
        self
    }

    /// 设置窗口最小化标志。
    #[must_use]
    pub const fn with_minimized(mut self, minimized: bool) -> Self {
        self.minimized = minimized;
        self
    }

    /// 设置窗口系统遮罩隐藏标志（`cloaked` / 其他虚拟桌面）。
    #[must_use]
    pub const fn with_cloaked(mut self, cloaked: bool) -> Self {
        self.cloaked = cloaked;
        self
    }

    /// 设置窗口鼠标穿透标志。
    #[must_use]
    pub const fn with_click_through(mut self, click_through: bool) -> Self {
        self.click_through = click_through;
        self
    }

    /// 设置全透明分层窗标志。
    #[must_use]
    pub const fn with_zero_alpha_layered(mut self, zero_alpha_layered: bool) -> Self {
        self.zero_alpha_layered = zero_alpha_layered;
        self
    }

    /// 判断该条目是否具备参与真实顶层命中测试的实体资格。
    #[must_use]
    pub const fn is_hittable(&self) -> bool {
        self.hwnd != 0
            && self.visible
            && !self.minimized
            && !self.cloaked
            && !self.click_through
            && !self.zero_alpha_layered
            && !self.rect.is_empty()
    }

    /// 判断屏幕物理坐标 `(x, y)` 是否落入该窗口外框矩形内（左闭右开 `[x, x + width)`）。
    #[must_use]
    pub const fn contains_screen_point(&self, x: i32, y: i32) -> bool {
        if self.rect.is_empty() {
            return false;
        }
        let px = x as i64;
        let py = y as i64;
        let left = self.rect.x as i64;
        let top = self.rect.y as i64;
        let right = left + self.rect.width as i64;
        let bottom = top + self.rect.height as i64;
        px >= left && px < right && py >= top && py < bottom
    }
}

/// 顶层窗口 Z 序探测过滤器。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ZOrderProbeFilter {
    /// 当前应用进程 ID（用于区分本应用窗口与第三方外部窗口）。
    pub current_process_id: u32,
    /// 需要跳过的本应用窗口句柄列表（例如 `Ghost` 幽灵窗、原生弹窗、被拖源窗与拆出临时窗）。
    pub excluded_hwnds: Vec<isize>,
    /// 本应用显式登记的可接收目标窗口句柄集合；为空时按 `process_id == current_process_id` 判定。
    pub app_target_hwnds: Vec<isize>,
}

impl ZOrderProbeFilter {
    /// 以当前进程 ID 创建默认过滤器。
    #[must_use]
    pub fn for_current_process() -> Self {
        Self {
            current_process_id: std::process::id(),
            excluded_hwnds: Vec::new(),
            app_target_hwnds: Vec::new(),
        }
    }

    /// 原地追加一个需要跳过的窗口句柄（忽略 `0` 并自动去重）。
    pub fn exclude_hwnd(&mut self, hwnd: isize) {
        if hwnd != 0 && !self.excluded_hwnds.contains(&hwnd) {
            self.excluded_hwnds.push(hwnd);
        }
    }

    /// 原地批量追加需要跳过的窗口句柄（忽略 `0` 并自动去重）。
    pub fn exclude_hwnds(&mut self, hwnds: impl IntoIterator<Item = isize>) {
        for hwnd in hwnds {
            self.exclude_hwnd(hwnd);
        }
    }

    /// 追加一个需要跳过的窗口句柄（如幽灵窗、原生弹窗、被拖源窗或拆出临时窗）。
    #[must_use]
    pub fn with_excluded_hwnd(mut self, hwnd: isize) -> Self {
        self.exclude_hwnd(hwnd);
        self
    }

    /// 追加一个可选窗口句柄到排除名单（`None` 或 `Some(0)` 将被安全忽略）。
    #[must_use]
    pub fn with_excluded_optional_hwnd(mut self, hwnd: Option<isize>) -> Self {
        if let Some(raw) = hwnd {
            self.exclude_hwnd(raw);
        }
        self
    }

    /// 批量设置需要跳过的窗口句柄列表。
    #[must_use]
    pub fn with_excluded_hwnds(mut self, hwnds: impl IntoIterator<Item = isize>) -> Self {
        self.exclude_hwnds(hwnds);
        self
    }

    /// 批量追加可选窗口句柄至排除名单（跳过 `None` 与 `Some(0)`）。
    #[must_use]
    pub fn with_excluded_optional_hwnds(
        mut self,
        hwnds: impl IntoIterator<Item = Option<isize>>,
    ) -> Self {
        for hwnd in hwnds.into_iter().flatten() {
            self.exclude_hwnd(hwnd);
        }
        self
    }

    /// 批量设置本应用允许命中的目标窗口句柄列表。
    #[must_use]
    pub fn with_app_target_hwnds(mut self, hwnds: impl IntoIterator<Item = isize>) -> Self {
        for hwnd in hwnds {
            if hwnd != 0 && !self.app_target_hwnds.contains(&hwnd) {
                self.app_target_hwnds.push(hwnd);
            }
        }
        self
    }

    /// 批量追加本应用可选目标窗口句柄列表（跳过 `None` 与 `Some(0)`）。
    #[must_use]
    pub fn with_app_target_optional_hwnds(
        mut self,
        hwnds: impl IntoIterator<Item = Option<isize>>,
    ) -> Self {
        for hwnd in hwnds.into_iter().flatten() {
            if hwnd != 0 && !self.app_target_hwnds.contains(&hwnd) {
                self.app_target_hwnds.push(hwnd);
            }
        }
        self
    }

    /// 判断给定句柄是否在排除名单内。
    #[must_use]
    pub fn is_excluded(&self, hwnd: isize) -> bool {
        self.excluded_hwnds.contains(&hwnd)
    }

    /// 判断窗口条目是否归属于本应用可接收目标窗。
    #[must_use]
    pub fn is_app_window(&self, entry: &TopLevelWindowEntry) -> bool {
        if !self.app_target_hwnds.is_empty() {
            return self.app_target_hwnds.contains(&entry.hwnd);
        }
        self.current_process_id != 0 && entry.process_id == self.current_process_id
    }
}

/// 按真实 OS Z 序探测屏幕坐标点后得到的顶层命中结果。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ZOrderHitTarget {
    /// 指针命中的最顶层有效实体窗为本应用目标窗口。
    AppWindow { hwnd: isize, rect: ScreenRect },
    /// 指针命中的最顶层有效实体窗为第三方外部窗口（位于本应用窗口上方，绝不穿透）。
    ExternalWindow {
        hwnd: isize,
        process_id: u32,
        rect: ScreenRect,
    },
    /// OS 探测成功，但指针下方不存在任何可见实体窗口（桌面空白区）。
    DesktopBlank,
    /// 当前平台或运行环境不支持跨进程顶层窗口 Z 序探测（如 Wayland 或无头环境）。
    ///
    /// 上层收到该结果时应回退至进程内最近激活序（MRU），而非将其误判为桌面空白区。
    Unsupported,
}

impl ZOrderHitTarget {
    /// 若命中了未被遮挡的本应用窗口，返回其原生句柄。
    #[must_use]
    pub const fn app_hwnd(&self) -> Option<isize> {
        match self {
            Self::AppWindow { hwnd, .. } => Some(*hwnd),
            Self::ExternalWindow { .. } | Self::DesktopBlank | Self::Unsupported => None,
        }
    }

    /// 若命中了外部第三方窗口，返回其 `(hwnd, process_id)`。
    #[must_use]
    pub const fn external_window(&self) -> Option<(isize, u32)> {
        match self {
            Self::ExternalWindow {
                hwnd, process_id, ..
            } => Some((*hwnd, *process_id)),
            Self::AppWindow { .. } | Self::DesktopBlank | Self::Unsupported => None,
        }
    }

    /// 当前结果是否为确认命中的桌面空白区（无任何有效实体窗口覆盖该坐标）。
    #[must_use]
    pub const fn is_desktop_blank(&self) -> bool {
        matches!(self, Self::DesktopBlank)
    }

    /// 当前结果是否为平台不支持跨进程 Z 序探测（如 Wayland / 无头环境）。
    #[must_use]
    pub const fn is_unsupported(&self) -> bool {
        matches!(self, Self::Unsupported)
    }

    /// 当前结果是否已由 OS 明确判定为第三方遮挡或桌面空白（上层必须短路为窗外自由空间，绝不穿透）。
    #[must_use]
    pub const fn is_occluded_or_blank(&self) -> bool {
        matches!(self, Self::ExternalWindow { .. } | Self::DesktopBlank)
    }
}

/// X11 顶层窗口原始属性快照（用于平台无关解析与单测）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct X11WindowSnapshot {
    /// X11 顶层窗口 XID。
    pub xid: u32,
    /// `_NET_WM_PID` 属性值（缺失时为 `None`）。
    pub net_wm_pid: Option<u32>,
    /// 已换算至根窗口屏幕物理坐标系（并叠加 `_NET_FRAME_EXTENTS`）的外框矩形。
    pub rect: ScreenRect,
    /// `GetWindowAttributes.map_state == MapState::VIEWABLE`。
    pub mapped_viewable: bool,
    /// `_NET_WM_STATE` 是否包含 `_NET_WM_STATE_HIDDEN`（最小化/折叠隐藏）。
    pub wm_state_hidden: bool,
    /// 窗口是否位于其他虚拟桌面（`_NET_WM_DESKTOP` 与 `_NET_CURRENT_DESKTOP` 不同且非粘滞 `0xFFFF_FFFF`）。
    pub other_desktop: bool,
    /// 窗口类别是否为 `WindowClass::INPUT_ONLY`（仅输入穿透/辅助窗）。
    pub input_only: bool,
}

/// 将 EWMH `_NET_CLIENT_LIST_STACKING`（自底向上排序）解析为自顶向下、去重且受 [`MAX_Z_ORDER_SCAN`] 限制的 XID 列表。
#[must_use]
pub fn parse_x11_stacking_list_top_to_bottom(bottom_to_top_xids: &[u32]) -> Vec<u32> {
    let mut top_to_bottom = Vec::with_capacity(bottom_to_top_xids.len().min(MAX_Z_ORDER_SCAN));
    for &xid in bottom_to_top_xids.iter().rev() {
        if xid == 0 || top_to_bottom.contains(&xid) {
            continue;
        }
        top_to_bottom.push(xid);
        if top_to_bottom.len() >= MAX_Z_ORDER_SCAN {
            break;
        }
    }
    top_to_bottom
}

/// 将 EWMH `_NET_FRAME_EXTENTS`（`[left, right, top, bottom]`）叠加到客户区根坐标矩形上，得到包含装饰边框的外框矩形。
#[must_use]
pub fn apply_x11_frame_extents(client_rect: ScreenRect, extents: Option<[u32; 4]>) -> ScreenRect {
    let Some([left, right, top, bottom]) = extents else {
        return client_rect;
    };
    let x = i64::from(client_rect.x)
        .saturating_sub(i64::from(left))
        .clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32;
    let y = i64::from(client_rect.y)
        .saturating_sub(i64::from(top))
        .clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32;
    let width = client_rect.width.saturating_add(left).saturating_add(right);
    let height = client_rect
        .height
        .saturating_add(top)
        .saturating_add(bottom);
    ScreenRect::new(x, y, width, height)
}

/// 将单个 [`X11WindowSnapshot`] 转换为平台无关 [`TopLevelWindowEntry`]。
#[must_use]
pub fn x11_window_snapshot_to_entry(snapshot: &X11WindowSnapshot) -> Option<TopLevelWindowEntry> {
    if snapshot.xid == 0 {
        return None;
    }
    Some(TopLevelWindowEntry {
        hwnd: snapshot.xid as isize,
        process_id: snapshot.net_wm_pid.unwrap_or(0),
        rect: snapshot.rect,
        visible: snapshot.mapped_viewable,
        minimized: snapshot.wm_state_hidden,
        cloaked: snapshot.other_desktop,
        click_through: snapshot.input_only,
        zero_alpha_layered: false,
    })
}

/// 按 EWMH `_NET_CLIENT_LIST_STACKING` 自底向上快照列表解析指定屏幕坐标的顶层命中结果（平台无关纯逻辑）。
#[must_use]
pub fn resolve_x11_stacking_at_point(
    point: (i32, i32),
    bottom_to_top_snapshots: &[X11WindowSnapshot],
    filter: &ZOrderProbeFilter,
) -> ZOrderHitTarget {
    let mut top_to_bottom = Vec::with_capacity(bottom_to_top_snapshots.len().min(MAX_Z_ORDER_SCAN));
    let mut seen_xids = Vec::with_capacity(bottom_to_top_snapshots.len().min(MAX_Z_ORDER_SCAN));
    for snapshot in bottom_to_top_snapshots.iter().rev() {
        if snapshot.xid == 0 || seen_xids.contains(&snapshot.xid) {
            continue;
        }
        seen_xids.push(snapshot.xid);
        if let Some(entry) = x11_window_snapshot_to_entry(snapshot) {
            top_to_bottom.push(entry);
            if top_to_bottom.len() >= MAX_Z_ORDER_SCAN {
                break;
            }
        }
    }
    resolve_topmost_window_at_point(point, &top_to_bottom, filter)
}

/// 判断 Linux 运行时是否应启用 X11 `_NET_CLIENT_LIST_STACKING` 顶层窗口 Z 序探测。
///
/// - 明确运行在 Wayland 后端，或环境变量声明了 Wayland 会话（含 XWayland 共存场景）时返回 `false`（走 `Unsupported`）；
/// - 明确运行在 X11 后端，或未检测到 Wayland 且存在非空 `DISPLAY` 时返回 `true`；
/// - 无头环境（两者皆空）返回 `false`（走 `Unsupported`）。
#[must_use]
pub fn should_probe_linux_x11_z_order(
    active_backend: Option<LinuxBackendKind>,
    env: &LinuxDisplayEnv,
) -> bool {
    match active_backend {
        Some(LinuxBackendKind::Wayland) => false,
        Some(LinuxBackendKind::X11) => true,
        None => {
            let has_wayland = env
                .wayland_display
                .as_deref()
                .is_some_and(|v| !v.trim().is_empty())
                || env
                    .wayland_socket
                    .as_deref()
                    .is_some_and(|v| !v.trim().is_empty());
            if has_wayland {
                return false;
            }
            env.x11_display
                .as_deref()
                .is_some_and(|v| !v.trim().is_empty())
        }
    }
}

/// 纯逻辑 Z 序命中解析：按从顶到底顺序遍历 `z_ordered_windows`，返回首个覆盖 `point` 的有效实体窗。
///
/// 规则：
/// 1. 跳过 `filter.excluded_hwnds` 中的本应用 `Ghost` 窗、原生弹窗、被拖源窗或拆出临时窗；
/// 2. 跳过不可见、最小化、`cloaked`、点击穿透或全透明分层窗；
/// 3. 首个命中的实体窗若属于第三方进程，立即返回 [`ZOrderHitTarget::ExternalWindow`]，绝不穿透继续向下探测；
/// 4. 若无任何有效实体窗覆盖该点，返回 [`ZOrderHitTarget::DesktopBlank`]。
#[must_use]
pub fn resolve_topmost_window_at_point(
    point: (i32, i32),
    z_ordered_windows: &[TopLevelWindowEntry],
    filter: &ZOrderProbeFilter,
) -> ZOrderHitTarget {
    for entry in z_ordered_windows {
        if filter.is_excluded(entry.hwnd) || !entry.is_hittable() {
            continue;
        }
        if !entry.contains_screen_point(point.0, point.1) {
            continue;
        }
        if filter.is_app_window(entry) {
            return ZOrderHitTarget::AppWindow {
                hwnd: entry.hwnd,
                rect: entry.rect,
            };
        }
        return ZOrderHitTarget::ExternalWindow {
            hwnd: entry.hwnd,
            process_id: entry.process_id,
            rect: entry.rect,
        };
    }
    ZOrderHitTarget::DesktopBlank
}

/// 按操作系统真实顶层可见窗口 Z 序探测屏幕坐标 `(screen_x, screen_y)` 处的最顶层实体窗。
///
/// - **Windows**：从 `GetTopWindow(None)` 起沿 `GetWindow(GW_HWNDNEXT)` 从顶到底扫描，
///   跳过 `filter.excluded_hwnds`、不可见/最小化/`DWMWA_CLOAKED`/透明穿透窗，命中首个实体窗即短路返回，
///   无窗口命中返回 [`ZOrderHitTarget::DesktopBlank`]。
/// - **Linux X11**：按 EWMH `_NET_CLIENT_LIST_STACKING` 从顶到底扫描顶层窗口；
///   Wayland、无头环境或窗口管理器未提供 `_NET_CLIENT_LIST_STACKING` 时返回 [`ZOrderHitTarget::Unsupported`]。
/// - **其他不支持平台**：显式返回 [`ZOrderHitTarget::Unsupported`]。
#[must_use]
pub fn probe_topmost_window_at_point(
    screen_x: i32,
    screen_y: i32,
    filter: &ZOrderProbeFilter,
) -> ZOrderHitTarget {
    #[cfg(windows)]
    {
        win32::probe_topmost_window_at_point(screen_x, screen_y, filter)
    }
    #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
    {
        x11::probe_topmost_window_at_point(screen_x, screen_y, filter)
    }
    #[cfg(not(any(
        windows,
        all(unix, not(target_os = "macos"), not(target_os = "android"))
    )))]
    {
        let _ = (screen_x, screen_y, filter);
        ZOrderHitTarget::Unsupported
    }
}

/// 尝试枚举操作系统当前从顶到底的顶层窗口 Z 序快照（最多扫描 [`MAX_Z_ORDER_SCAN`] 层）。
///
/// - 支持跨进程探测的平台（Windows / Linux X11 且 WM 支持 `_NET_CLIENT_LIST_STACKING`）返回 `Some(entries)`；
/// - 不支持平台（Wayland、无头环境、非 Windows/X11）返回 `None`。
#[must_use]
pub fn try_enumerate_top_level_windows_z_order() -> Option<Vec<TopLevelWindowEntry>> {
    #[cfg(windows)]
    {
        Some(win32::enumerate_top_level_windows_z_order())
    }
    #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
    {
        x11::enumerate_top_level_windows_z_order()
    }
    #[cfg(not(any(
        windows,
        all(unix, not(target_os = "macos"), not(target_os = "android"))
    )))]
    {
        None
    }
}

/// 枚举操作系统当前从顶到底的顶层窗口 Z 序快照（最多扫描 [`MAX_Z_ORDER_SCAN`] 层）。
///
/// 不支持平台返回空列表；如需区分“空桌面”与“平台不支持”，请使用
/// [`try_enumerate_top_level_windows_z_order`]。
#[must_use]
pub fn enumerate_top_level_windows_z_order() -> Vec<TopLevelWindowEntry> {
    try_enumerate_top_level_windows_z_order().unwrap_or_default()
}

#[cfg(windows)]
mod win32 {
    use core::ffi::c_void;

    use ::windows::Win32::Foundation::{HWND, RECT};
    use ::windows::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute};
    use ::windows::Win32::UI::WindowsAndMessaging::{
        GW_HWNDNEXT, GWL_EXSTYLE, GetLayeredWindowAttributes, GetTopWindow, GetWindow,
        GetWindowLongW, GetWindowRect, GetWindowThreadProcessId, IsIconic, IsWindowVisible,
        LAYERED_WINDOW_ATTRIBUTES_FLAGS, LWA_ALPHA, WS_EX_LAYERED, WS_EX_TRANSPARENT,
    };

    use super::{MAX_Z_ORDER_SCAN, TopLevelWindowEntry, ZOrderHitTarget, ZOrderProbeFilter};
    use crate::window::ScreenRect;

    /// 将 Win32 `HWND` 采集为 [`TopLevelWindowEntry`]。
    fn inspect_hwnd(hwnd: HWND) -> Option<TopLevelWindowEntry> {
        let raw = hwnd.0 as isize;
        if raw == 0 {
            return None;
        }
        // SAFETY: 仅查询只读 Win32 窗口属性，不修改目标窗口状态。
        unsafe {
            let visible = IsWindowVisible(hwnd).as_bool();
            let minimized = IsIconic(hwnd).as_bool();
            let mut cloaked_val: u32 = 0;
            let cloaked = DwmGetWindowAttribute(
                hwnd,
                DWMWA_CLOAKED,
                (&raw mut cloaked_val).cast::<c_void>(),
                core::mem::size_of::<u32>() as u32,
            )
            .is_ok()
                && cloaked_val != 0;

            let ex_style = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
            let click_through = (ex_style & WS_EX_TRANSPARENT.0) != 0;
            let mut zero_alpha_layered = false;
            if (ex_style & WS_EX_LAYERED.0) != 0 {
                let mut alpha: u8 = 255;
                let mut flags = LAYERED_WINDOW_ATTRIBUTES_FLAGS(0);
                if GetLayeredWindowAttributes(hwnd, None, Some(&mut alpha), Some(&mut flags))
                    .is_ok()
                    && (flags.0 & LWA_ALPHA.0) != 0
                    && alpha == 0
                {
                    zero_alpha_layered = true;
                }
            }

            let mut rc = RECT::default();
            let rect = if GetWindowRect(hwnd, &mut rc).is_ok() {
                ScreenRect::new(
                    rc.left,
                    rc.top,
                    (rc.right - rc.left).max(0) as u32,
                    (rc.bottom - rc.top).max(0) as u32,
                )
            } else {
                ScreenRect::default()
            };

            let mut process_id: u32 = 0;
            let _ = GetWindowThreadProcessId(hwnd, Some(&mut process_id));

            Some(TopLevelWindowEntry {
                hwnd: raw,
                process_id,
                rect,
                visible,
                minimized,
                cloaked,
                click_through,
                zero_alpha_layered,
            })
        }
    }

    pub(super) fn probe_topmost_window_at_point(
        screen_x: i32,
        screen_y: i32,
        filter: &ZOrderProbeFilter,
    ) -> ZOrderHitTarget {
        // SAFETY: 从桌面 Z 序最顶层窗口起步沿 `GW_HWNDNEXT` 向下遍历，并受最大步数上限保护。
        let Ok(mut current) = (unsafe { GetTopWindow(None) }) else {
            return ZOrderHitTarget::DesktopBlank;
        };

        for _ in 0..MAX_Z_ORDER_SCAN {
            if current.0.is_null() {
                break;
            }
            let raw = current.0 as isize;
            if !filter.is_excluded(raw) {
                if let Some(entry) = inspect_hwnd(current) {
                    if entry.is_hittable() && entry.contains_screen_point(screen_x, screen_y) {
                        if filter.is_app_window(&entry) {
                            return ZOrderHitTarget::AppWindow {
                                hwnd: entry.hwnd,
                                rect: entry.rect,
                            };
                        }
                        return ZOrderHitTarget::ExternalWindow {
                            hwnd: entry.hwnd,
                            process_id: entry.process_id,
                            rect: entry.rect,
                        };
                    }
                }
            }
            let Ok(next) = (unsafe { GetWindow(current, GW_HWNDNEXT) }) else {
                break;
            };
            if next == current {
                break;
            }
            current = next;
        }
        ZOrderHitTarget::DesktopBlank
    }

    pub(super) fn enumerate_top_level_windows_z_order() -> Vec<TopLevelWindowEntry> {
        let mut entries = Vec::new();
        // SAFETY: 从 Z 序顶部沿 `GW_HWNDNEXT` 向下只读枚举顶层窗口。
        let Ok(mut current) = (unsafe { GetTopWindow(None) }) else {
            return entries;
        };
        for _ in 0..MAX_Z_ORDER_SCAN {
            if current.0.is_null() {
                break;
            }
            if let Some(entry) = inspect_hwnd(current) {
                entries.push(entry);
            }
            let Ok(next) = (unsafe { GetWindow(current, GW_HWNDNEXT) }) else {
                break;
            };
            if next == current {
                break;
            }
            current = next;
        }
        entries
    }
}

#[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
mod x11 {
    use x11rb::connection::Connection;
    use x11rb::protocol::xproto::{
        Atom, AtomEnum, ConnectionExt, MapState, Window as X11Window, WindowClass,
    };
    use x11rb::xcb_ffi::XCBConnection;

    use super::{
        TopLevelWindowEntry, X11WindowSnapshot, ZOrderHitTarget, ZOrderProbeFilter,
        apply_x11_frame_extents, parse_x11_stacking_list_top_to_bottom,
        should_probe_linux_x11_z_order, x11_window_snapshot_to_entry,
    };
    use crate::linux_backend::{LinuxDisplayEnv, active_linux_backend};
    use crate::window::ScreenRect;

    /// 单次读取 `_NET_CLIENT_LIST_STACKING` 的最大 32-bit 单元数上限（16 KiB）。
    const MAX_X11_STACKING_REPLY_LEN: u32 = 4096;

    /// X11 EWMH 粘滞桌面哨兵值（窗口在全部虚拟桌面可见）。
    const X11_ALL_DESKTOPS: u32 = 0xFFFF_FFFF;

    struct X11StackingAtoms {
        net_client_list_stacking: Atom,
        net_wm_pid: Atom,
        net_wm_state: Atom,
        net_wm_state_hidden: Atom,
        net_current_desktop: Atom,
        net_wm_desktop: Atom,
        net_frame_extents: Atom,
    }

    fn intern_atom(conn: &XCBConnection, name: &[u8]) -> Option<Atom> {
        conn.intern_atom(false, name)
            .ok()?
            .reply()
            .ok()
            .map(|r| r.atom)
            .filter(|&a| a != 0)
    }

    impl X11StackingAtoms {
        fn resolve(conn: &XCBConnection) -> Option<Self> {
            Some(Self {
                net_client_list_stacking: intern_atom(conn, b"_NET_CLIENT_LIST_STACKING")?,
                net_wm_pid: intern_atom(conn, b"_NET_WM_PID")?,
                net_wm_state: intern_atom(conn, b"_NET_WM_STATE")?,
                net_wm_state_hidden: intern_atom(conn, b"_NET_WM_STATE_HIDDEN")?,
                net_current_desktop: intern_atom(conn, b"_NET_CURRENT_DESKTOP")?,
                net_wm_desktop: intern_atom(conn, b"_NET_WM_DESKTOP")?,
                net_frame_extents: intern_atom(conn, b"_NET_FRAME_EXTENTS")?,
            })
        }
    }

    fn query_cardinal_u32(conn: &XCBConnection, window: X11Window, property: Atom) -> Option<u32> {
        let reply = conn
            .get_property(false, window, property, AtomEnum::CARDINAL, 0, 1)
            .ok()?
            .reply()
            .ok()?;
        if reply.format != 32 {
            return None;
        }
        reply.value32()?.next()
    }

    fn query_frame_extents(
        conn: &XCBConnection,
        window: X11Window,
        property: Atom,
    ) -> Option<[u32; 4]> {
        let reply = conn
            .get_property(false, window, property, AtomEnum::CARDINAL, 0, 4)
            .ok()?
            .reply()
            .ok()?;
        if reply.format != 32 {
            return None;
        }
        let mut vals = reply.value32()?;
        Some([vals.next()?, vals.next()?, vals.next()?, vals.next()?])
    }

    fn query_wm_state_hidden(
        conn: &XCBConnection,
        window: X11Window,
        net_wm_state: Atom,
        net_wm_state_hidden: Atom,
    ) -> bool {
        let Some(reply) = conn
            .get_property(false, window, net_wm_state, AtomEnum::ATOM, 0, 64)
            .ok()
            .and_then(|c| c.reply().ok())
        else {
            return false;
        };
        if reply.format != 32 {
            return false;
        }
        reply
            .value32()
            .is_some_and(|mut vals| vals.any(|atom| atom == net_wm_state_hidden))
    }

    fn read_stacking_xids_top_to_bottom(
        conn: &XCBConnection,
        root: X11Window,
        net_client_list_stacking: Atom,
    ) -> Option<Vec<u32>> {
        let reply = conn
            .get_property(
                false,
                root,
                net_client_list_stacking,
                AtomEnum::WINDOW,
                0,
                MAX_X11_STACKING_REPLY_LEN,
            )
            .ok()?
            .reply()
            .ok()?;
        // 窗口管理器未提供 `_NET_CLIENT_LIST_STACKING` 时 format 为 0，视为不支持。
        if reply.format != 32 {
            return None;
        }
        let raw_bottom_to_top: Vec<u32> = reply.value32()?.collect();
        Some(parse_x11_stacking_list_top_to_bottom(&raw_bottom_to_top))
    }

    fn inspect_x11_window(
        conn: &XCBConnection,
        root: X11Window,
        window: X11Window,
        atoms: &X11StackingAtoms,
        current_desktop: Option<u32>,
    ) -> Option<TopLevelWindowEntry> {
        let attrs = conn.get_window_attributes(window).ok()?.reply().ok()?;
        let geom = conn.get_geometry(window).ok()?.reply().ok()?;
        let translated = conn
            .translate_coordinates(window, root, 0, 0)
            .ok()?
            .reply()
            .ok()?;
        let client_rect = ScreenRect::new(
            i32::from(translated.dst_x),
            i32::from(translated.dst_y),
            u32::from(geom.width),
            u32::from(geom.height),
        );
        let frame_extents = query_frame_extents(conn, window, atoms.net_frame_extents);
        let rect = apply_x11_frame_extents(client_rect, frame_extents);
        let net_wm_pid = query_cardinal_u32(conn, window, atoms.net_wm_pid);
        let wm_state_hidden =
            query_wm_state_hidden(conn, window, atoms.net_wm_state, atoms.net_wm_state_hidden);
        let win_desktop = query_cardinal_u32(conn, window, atoms.net_wm_desktop);
        let other_desktop = match (current_desktop, win_desktop) {
            (Some(cur), Some(win_d)) => win_d != X11_ALL_DESKTOPS && win_d != cur,
            _ => false,
        };
        let snapshot = X11WindowSnapshot {
            xid: window,
            net_wm_pid,
            rect,
            mapped_viewable: attrs.map_state == MapState::VIEWABLE,
            wm_state_hidden,
            other_desktop,
            input_only: attrs.class == WindowClass::INPUT_ONLY,
        };
        x11_window_snapshot_to_entry(&snapshot)
    }

    pub(super) fn probe_topmost_window_at_point(
        screen_x: i32,
        screen_y: i32,
        filter: &ZOrderProbeFilter,
    ) -> ZOrderHitTarget {
        if !should_probe_linux_x11_z_order(active_linux_backend(), &LinuxDisplayEnv::from_process())
        {
            return ZOrderHitTarget::Unsupported;
        }
        let Ok((conn, screen_num)) = XCBConnection::connect(None) else {
            return ZOrderHitTarget::Unsupported;
        };
        let Some(screen) = conn.setup().roots.get(screen_num) else {
            return ZOrderHitTarget::Unsupported;
        };
        let root = screen.root;
        let Some(atoms) = X11StackingAtoms::resolve(&conn) else {
            return ZOrderHitTarget::Unsupported;
        };
        let Some(stacking_top_to_bottom) =
            read_stacking_xids_top_to_bottom(&conn, root, atoms.net_client_list_stacking)
        else {
            return ZOrderHitTarget::Unsupported;
        };
        let current_desktop = query_cardinal_u32(&conn, root, atoms.net_current_desktop);

        for xid in stacking_top_to_bottom {
            let raw = xid as isize;
            if filter.is_excluded(raw) {
                continue;
            }
            if let Some(entry) = inspect_x11_window(&conn, root, xid, &atoms, current_desktop)
                && entry.is_hittable()
                && entry.contains_screen_point(screen_x, screen_y)
            {
                if filter.is_app_window(&entry) {
                    return ZOrderHitTarget::AppWindow {
                        hwnd: entry.hwnd,
                        rect: entry.rect,
                    };
                }
                return ZOrderHitTarget::ExternalWindow {
                    hwnd: entry.hwnd,
                    process_id: entry.process_id,
                    rect: entry.rect,
                };
            }
        }
        ZOrderHitTarget::DesktopBlank
    }

    pub(super) fn enumerate_top_level_windows_z_order() -> Option<Vec<TopLevelWindowEntry>> {
        if !should_probe_linux_x11_z_order(active_linux_backend(), &LinuxDisplayEnv::from_process())
        {
            return None;
        }
        let (conn, screen_num) = XCBConnection::connect(None).ok()?;
        let screen = conn.setup().roots.get(screen_num)?;
        let root = screen.root;
        let atoms = X11StackingAtoms::resolve(&conn)?;
        let stacking_top_to_bottom =
            read_stacking_xids_top_to_bottom(&conn, root, atoms.net_client_list_stacking)?;
        let current_desktop = query_cardinal_u32(&conn, root, atoms.net_current_desktop);

        let mut entries = Vec::with_capacity(stacking_top_to_bottom.len());
        for xid in stacking_top_to_bottom {
            if let Some(entry) = inspect_x11_window(&conn, root, xid, &atoms, current_desktop) {
                entries.push(entry);
            }
        }
        Some(entries)
    }
}

#[cfg(test)]
mod tests {
    use super::{
        MAX_Z_ORDER_SCAN, TopLevelWindowEntry, X11WindowSnapshot, ZOrderHitTarget,
        ZOrderProbeFilter, apply_x11_frame_extents, parse_x11_stacking_list_top_to_bottom,
        resolve_topmost_window_at_point, resolve_x11_stacking_at_point,
        should_probe_linux_x11_z_order,
    };
    use crate::linux_backend::{LinuxBackendKind, LinuxDisplayEnv};
    use crate::window::ScreenRect;

    fn make_entry(hwnd: isize, pid: u32, rect: ScreenRect) -> TopLevelWindowEntry {
        TopLevelWindowEntry::visible_window(hwnd, pid, rect)
    }

    fn make_x11_snapshot(xid: u32, pid: Option<u32>, rect: ScreenRect) -> X11WindowSnapshot {
        X11WindowSnapshot {
            xid,
            net_wm_pid: pid,
            rect,
            mapped_viewable: true,
            wm_state_hidden: false,
            other_desktop: false,
            input_only: false,
        }
    }

    #[test]
    fn third_party_occluding_window_blocks_app_window_below() {
        let filter = ZOrderProbeFilter {
            current_process_id: 1000,
            excluded_hwnds: vec![10],
            app_target_hwnds: vec![20],
        };
        let z_order = vec![
            // 本应用 Ghost 窗在最顶层：应被跳过
            make_entry(10, 1000, ScreenRect::new(0, 0, 1920, 1080)),
            // 第三方遮挡窗位于本应用主窗上方：必须阻断穿透
            make_entry(99, 2000, ScreenRect::new(200, 200, 500, 400)),
            // 本应用主窗位于下方
            make_entry(20, 1000, ScreenRect::new(100, 100, 900, 700)),
        ];

        // 指针落在第三方遮挡窗区域内 -> 绝不穿透到下方 hwnd=20
        let hit_blocked = resolve_topmost_window_at_point((300, 300), &z_order, &filter);
        assert_eq!(
            hit_blocked,
            ZOrderHitTarget::ExternalWindow {
                hwnd: 99,
                process_id: 2000,
                rect: ScreenRect::new(200, 200, 500, 400),
            }
        );
        assert_eq!(hit_blocked.app_hwnd(), None);
        assert!(hit_blocked.is_occluded_or_blank());
        assert!(!hit_blocked.is_desktop_blank());
        assert!(!hit_blocked.is_unsupported());

        // 指针落在第三方遮挡窗之外、本应用主窗之内 -> 正常命中 hwnd=20
        let hit_exposed = resolve_topmost_window_at_point((150, 150), &z_order, &filter);
        assert_eq!(
            hit_exposed,
            ZOrderHitTarget::AppWindow {
                hwnd: 20,
                rect: ScreenRect::new(100, 100, 900, 700),
            }
        );
        assert_eq!(hit_exposed.app_hwnd(), Some(20));
        assert!(!hit_exposed.is_occluded_or_blank());
    }

    #[test]
    fn skips_invisible_minimized_cloaked_transparent_and_excluded_windows() {
        let filter = ZOrderProbeFilter {
            current_process_id: 1000,
            excluded_hwnds: vec![101, 102, 103, 104],
            app_target_hwnds: vec![102, 104, 200],
        };

        let hidden = make_entry(1, 2000, ScreenRect::new(0, 0, 1000, 1000)).with_visible(false);
        let minimized = make_entry(2, 2000, ScreenRect::new(0, 0, 1000, 1000)).with_minimized(true);
        let cloaked = make_entry(3, 2000, ScreenRect::new(0, 0, 1000, 1000)).with_cloaked(true);
        let click_through =
            make_entry(4, 2000, ScreenRect::new(0, 0, 1000, 1000)).with_click_through(true);
        let zero_alpha =
            make_entry(5, 2000, ScreenRect::new(0, 0, 1000, 1000)).with_zero_alpha_layered(true);

        // 幽灵窗、被拖源窗（即使同时位于 app_target_hwnds）、原生弹窗、拆出临时窗均应跳过
        let ghost = make_entry(101, 1000, ScreenRect::new(0, 0, 1000, 1000));
        let dragging_source = make_entry(102, 1000, ScreenRect::new(0, 0, 1000, 1000));
        let native_popup = make_entry(103, 1000, ScreenRect::new(0, 0, 1000, 1000));
        let ephemeral_detached = make_entry(104, 1000, ScreenRect::new(0, 0, 1000, 1000));
        let real_app = make_entry(200, 1000, ScreenRect::new(50, 50, 800, 600));

        let z_order = vec![
            hidden,
            minimized,
            cloaked,
            click_through,
            zero_alpha,
            ghost,
            dragging_source,
            native_popup,
            ephemeral_detached,
            real_app,
        ];

        let hit = resolve_topmost_window_at_point((120, 120), &z_order, &filter);
        assert_eq!(
            hit,
            ZOrderHitTarget::AppWindow {
                hwnd: 200,
                rect: ScreenRect::new(50, 50, 800, 600),
            }
        );
    }

    #[test]
    fn visual_stealth_source_window_is_naturally_skipped_without_exclusion_list() {
        let filter = ZOrderProbeFilter {
            current_process_id: 1000,
            excluded_hwnds: Vec::new(),
            app_target_hwnds: vec![102, 200],
        };
        // 保捕获视觉隐身源窗保持 visible=true（未调 SW_HIDE），同时带 click_through + zero_alpha_layered，
        // 即使不在 excluded_hwnds 中也会被 Z 序扫描自然跳过，命中下方的真实目标窗。
        let stealth_source = make_entry(102, 1000, ScreenRect::new(0, 0, 1000, 1000))
            .with_visible(true)
            .with_click_through(true)
            .with_zero_alpha_layered(true);
        let target_app = make_entry(200, 1000, ScreenRect::new(50, 50, 800, 600));

        let hit =
            resolve_topmost_window_at_point((200, 200), &[stealth_source, target_app], &filter);
        assert_eq!(
            hit,
            ZOrderHitTarget::AppWindow {
                hwnd: 200,
                rect: ScreenRect::new(50, 50, 800, 600),
            }
        );
    }

    #[test]
    fn negative_monitor_coordinates_and_half_open_bounds_return_desktop_blank() {
        let filter = ZOrderProbeFilter {
            current_process_id: 42,
            excluded_hwnds: Vec::new(),
            app_target_hwnds: Vec::new(),
        };
        let z_order = vec![make_entry(7, 42, ScreenRect::new(-1920, -200, 800, 600))];

        // 左上角闭合边界命中
        assert_eq!(
            resolve_topmost_window_at_point((-1920, -200), &z_order, &filter).app_hwnd(),
            Some(7)
        );
        // 右下角开区间边界不命中 -> 桌面空白而非平台不支持
        let right_edge = resolve_topmost_window_at_point((-1120, -200), &z_order, &filter);
        assert_eq!(right_edge, ZOrderHitTarget::DesktopBlank);
        assert!(right_edge.is_desktop_blank());
        assert!(right_edge.is_occluded_or_blank());
        assert!(!right_edge.is_unsupported());

        let bottom_edge = resolve_topmost_window_at_point((-1920, 400), &z_order, &filter);
        assert_eq!(bottom_edge, ZOrderHitTarget::DesktopBlank);
        // 内部点命中
        assert_eq!(
            resolve_topmost_window_at_point((-1121, 399), &z_order, &filter).app_hwnd(),
            Some(7)
        );
    }

    #[test]
    fn desktop_blank_and_unsupported_helpers_are_distinct() {
        let blank = ZOrderHitTarget::DesktopBlank;
        assert!(blank.is_desktop_blank());
        assert!(!blank.is_unsupported());
        assert!(blank.is_occluded_or_blank());
        assert_eq!(blank.app_hwnd(), None);
        assert_eq!(blank.external_window(), None);

        let unsupported = ZOrderHitTarget::Unsupported;
        assert!(!unsupported.is_desktop_blank());
        assert!(unsupported.is_unsupported());
        assert!(!unsupported.is_occluded_or_blank());
        assert_eq!(unsupported.app_hwnd(), None);
        assert_eq!(unsupported.external_window(), None);
    }

    #[test]
    fn filter_optional_and_in_place_builders_dedup_and_ignore_zero() {
        let mut filter = ZOrderProbeFilter::for_current_process()
            .with_excluded_optional_hwnd(None)
            .with_excluded_optional_hwnd(Some(0))
            .with_excluded_optional_hwnd(Some(10))
            .with_excluded_optional_hwnds([Some(10), Some(20), None, Some(0)])
            .with_app_target_optional_hwnds([Some(100), Some(0), None, Some(100), Some(200)]);
        filter.exclude_hwnd(0);
        filter.exclude_hwnd(20);
        filter.exclude_hwnds([30, 10, 0]);

        assert_eq!(filter.excluded_hwnds, vec![10, 20, 30]);
        assert_eq!(filter.app_target_hwnds, vec![100, 200]);
    }

    #[test]
    fn x11_stacking_list_reverses_dedups_and_caps_at_scan_limit() {
        // EWMH _NET_CLIENT_LIST_STACKING 自底向上：10(底) -> 20(中) -> 30(顶)
        let parsed = parse_x11_stacking_list_top_to_bottom(&[0, 10, 20, 10, 30, 0]);
        assert_eq!(parsed, vec![30, 10, 20]);

        // 超过上限时保留最顶层的 MAX_Z_ORDER_SCAN 扇窗
        let oversized: Vec<u32> = (1..=(MAX_Z_ORDER_SCAN as u32 + 25)).collect();
        let capped = parse_x11_stacking_list_top_to_bottom(&oversized);
        assert_eq!(capped.len(), MAX_Z_ORDER_SCAN);
        assert_eq!(capped.first().copied(), Some(MAX_Z_ORDER_SCAN as u32 + 25));
        assert_eq!(capped.last().copied(), Some(26));
    }

    #[test]
    fn x11_frame_extents_expand_client_rect_with_decoration_margins() {
        let client = ScreenRect::new(100, 80, 600, 400);
        assert_eq!(apply_x11_frame_extents(client, None), client);
        assert_eq!(
            apply_x11_frame_extents(client, Some([8, 8, 32, 8])),
            ScreenRect::new(92, 48, 616, 440)
        );
    }

    #[test]
    fn x11_stacking_resolution_handles_sandwich_and_hidden_or_other_desktop_windows() {
        let app_pid = 4000;
        let filter = ZOrderProbeFilter {
            current_process_id: app_pid,
            excluded_hwnds: vec![50],
            app_target_hwnds: vec![10, 30],
        };

        // 自底向上：底自有窗(10) -> 中第三方窗(20) -> 顶自有窗(30) -> 最小化窗(40) -> 异桌面窗(41) -> InputOnly(42) -> 排除幽灵窗(50)
        let mut hidden_win = make_x11_snapshot(40, Some(9000), ScreenRect::new(0, 0, 1000, 1000));
        hidden_win.wm_state_hidden = true;

        let mut other_desk = make_x11_snapshot(41, Some(9001), ScreenRect::new(0, 0, 1000, 1000));
        other_desk.other_desktop = true;

        let mut input_only = make_x11_snapshot(42, Some(9002), ScreenRect::new(0, 0, 1000, 1000));
        input_only.input_only = true;

        let bottom_to_top = vec![
            make_x11_snapshot(10, Some(app_pid), ScreenRect::new(0, 0, 800, 600)),
            make_x11_snapshot(20, Some(8888), ScreenRect::new(100, 100, 500, 400)),
            make_x11_snapshot(30, Some(app_pid), ScreenRect::new(250, 150, 200, 200)),
            hidden_win,
            other_desk,
            input_only,
            make_x11_snapshot(50, Some(app_pid), ScreenRect::new(0, 0, 1000, 1000)),
        ];

        // 顶自有窗区域命中 30
        assert_eq!(
            resolve_x11_stacking_at_point((300, 200), &bottom_to_top, &filter).app_hwnd(),
            Some(30)
        );
        // 中第三方遮挡窗区域命中外部窗 20，绝不穿透到底层自有窗 10
        assert_eq!(
            resolve_x11_stacking_at_point((150, 150), &bottom_to_top, &filter).external_window(),
            Some((20, 8888))
        );
        // 底自有窗裸露区命中 10
        assert_eq!(
            resolve_x11_stacking_at_point((40, 40), &bottom_to_top, &filter).app_hwnd(),
            Some(10)
        );
        // 所有窗口之外返回 DesktopBlank
        assert_eq!(
            resolve_x11_stacking_at_point((950, 950), &bottom_to_top, &filter),
            ZOrderHitTarget::DesktopBlank
        );
    }

    #[test]
    fn linux_z_order_probe_mode_distinguishes_x11_wayland_and_headless() {
        let x11_only = LinuxDisplayEnv {
            wayland_display: None,
            wayland_socket: None,
            x11_display: Some(":0".to_string()),
        };
        let wayland_with_xwayland = LinuxDisplayEnv {
            wayland_display: Some("wayland-0".to_string()),
            wayland_socket: None,
            x11_display: Some(":0".to_string()),
        };
        let wayland_socket_only = LinuxDisplayEnv {
            wayland_display: None,
            wayland_socket: Some("5".to_string()),
            x11_display: Some(":0".to_string()),
        };
        let headless = LinuxDisplayEnv::default();

        assert!(should_probe_linux_x11_z_order(
            Some(LinuxBackendKind::X11),
            &wayland_with_xwayland
        ));
        assert!(!should_probe_linux_x11_z_order(
            Some(LinuxBackendKind::Wayland),
            &x11_only
        ));
        assert!(should_probe_linux_x11_z_order(None, &x11_only));
        assert!(!should_probe_linux_x11_z_order(
            None,
            &wayland_with_xwayland
        ));
        assert!(!should_probe_linux_x11_z_order(None, &wayland_socket_only));
        assert!(!should_probe_linux_x11_z_order(None, &headless));
    }

    #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
    #[test]
    fn wayland_active_backend_returns_unsupported_for_native_probe_and_enumerate() {
        let prev = crate::linux_backend::active_linux_backend();
        crate::linux_backend::set_active_linux_backend(Some(LinuxBackendKind::Wayland));

        let filter = ZOrderProbeFilter::for_current_process();
        let hit = super::probe_topmost_window_at_point(100, 100, &filter);
        let enumerated = super::try_enumerate_top_level_windows_z_order();

        crate::linux_backend::set_active_linux_backend(prev);

        assert_eq!(hit, ZOrderHitTarget::Unsupported);
        assert_eq!(enumerated, None);
    }
}
