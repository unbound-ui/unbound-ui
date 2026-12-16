//! Windows 平台原生多实例系统托盘、暗色原生菜单、外壳自愈、心跳急救与任务栏进度条实现。
//!
//! 核心架构要点：
//! - **零进程级全局静态单例**：所有多实例状态、`uID` 映射、事件队列、唤醒器与分锁急救回调表
//!   均由 [`Win32TrayBackend`] 持有的 `Arc<Win32TrayInner>` 独占管理；
//! - **独立后台消息线程 `"unbound-tray"`**：首次创建托盘实例时按需惰性拉起，运行独立
//!   `GetMessageW` 循环并托管隐藏消息窗口；通过 `GWLP_USERDATA` 安全绑定上下文，
//!   在 `Drop` 时发送关闭消息并清理全部 `NOTIFYICONDATAW` 与 GDI 句柄；
//! - **多 DPI RGBA 图标转换与默认回退**：经 `CreateDIBSection` + 单色掩码 + `CreateIconIndirect`
//!   生成 32-bit BGRA 原生 `HICON`，未指定或转换失败时回退可执行文件图标或 `IDI_APPLICATION`；
//! - **声明式原生 `HMENU` 与动态 `uxtheme.dll` 深浅色适配**：支持操作项、禁用态、快捷键提示、
//!   勾选、单选、多级子菜单、分隔线与预乘 BGRA 菜单图标，通过序号 `#135`/`#136` 动态切换菜单主题；
//! - **`TaskbarCreated` 多实例自愈与零锁同步急救回调**：任务栏重启后自动重挂全部存活实例并派发
//!   `TrayEvent::Reattached`；主线程心跳停滞时切换渲染急救菜单并在托盘线程零主状态锁执行急救回调。

use core::cell::{Cell, RefCell};
use core::ffi::c_void;
use core::mem::size_of;
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::thread::{self, JoinHandle};
use std::time::Instant;

use ::windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, POINT, WPARAM};
use ::windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateBitmap, CreateDIBSection, DIB_RGB_COLORS,
    DeleteObject, GetMonitorInfoW, HBITMAP, HGDIOBJ, MONITOR_DEFAULTTONEAREST, MONITORINFO,
    MonitorFromPoint,
};
use ::windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
};
use ::windows::Win32::System::LibraryLoader::{
    GetModuleFileNameW, GetModuleHandleW, GetProcAddress, LoadLibraryW,
};
use ::windows::Win32::UI::HiDpi::{GetDpiForMonitor, GetDpiForWindow, MDT_EFFECTIVE_DPI};
use ::windows::Win32::UI::Shell::{
    ExtractIconExW, ITaskbarList3, NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_STATE, NIF_TIP, NIIF_ERROR,
    NIIF_INFO, NIIF_WARNING, NIM_ADD, NIM_DELETE, NIM_MODIFY, NIS_HIDDEN, NOTIFY_ICON_STATE,
    NOTIFYICONDATAW, NOTIFYICONIDENTIFIER, Shell_NotifyIconGetRect, Shell_NotifyIconW, TBPF_ERROR,
    TBPF_INDETERMINATE, TBPF_NOPROGRESS, TBPF_NORMAL, TBPF_PAUSED, TaskbarList,
};
use ::windows::Win32::UI::WindowsAndMessaging::{
    CreateIconIndirect, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyIcon, DestroyMenu,
    DestroyWindow, DispatchMessageW, GWLP_USERDATA, GetCursorPos, GetMessageW, GetSystemMetrics,
    GetWindowLongPtrW, HICON, HMENU, ICONINFO, IDI_APPLICATION, InsertMenuItemW, KillTimer,
    LoadIconW, MENUITEMINFOW, MFS_CHECKED, MFS_ENABLED, MFS_GRAYED, MFS_UNCHECKED, MFT_RADIOCHECK,
    MFT_SEPARATOR, MFT_STRING, MIIM_BITMAP, MIIM_FTYPE, MIIM_ID, MIIM_STATE, MIIM_STRING,
    MIIM_SUBMENU, MSG, PostMessageW, PostQuitMessage, RegisterClassExW, RegisterWindowMessageW,
    SM_CXSMICON, SetForegroundWindow, SetTimer, SetWindowLongPtrW, TPM_BOTTOMALIGN, TPM_LEFTALIGN,
    TPM_NONOTIFY, TPM_RETURNCMD, TPM_RIGHTBUTTON, TrackPopupMenuEx, TranslateMessage,
    UnregisterClassW, WINDOW_EX_STYLE, WM_APP, WM_CONTEXTMENU, WM_DESTROY, WM_LBUTTONDBLCLK,
    WM_LBUTTONUP, WM_MBUTTONUP, WM_NULL, WM_RBUTTONUP, WM_TIMER, WNDCLASSEXW, WS_EX_TOOLWINDOW,
    WS_POPUP,
};
use ::windows::core::{BOOL, GUID, PCSTR, PCWSTR, PWSTR, w};

use super::menu::{
    TrayMenuDiff, TrayMenuIcon, TrayMenuModel, TrayMenuNode, TrayMenuTracker, select_active_menu,
};
use super::model::{
    RescueCallback, TrayActivationPolicy, TrayConfig, TrayCustomMenuRequest, TrayEvent,
    TrayHeartbeatState, TrayIconSource, TrayId, TrayMenuAnchor, TrayMenuClaimState,
    TrayMenuClaimTracker, TrayMenuDispatchKind, TrayMenuId, TrayMenuPresentationPolicy,
    TrayMenuRequestId, TrayRgbaFrame, TrayStatus, TrayThemeMode, TrayWaker, decide_menu_dispatch,
    resolve_activation_event, resolve_effective_stalled, select_best_frame,
};
use super::{TaskbarProgressState, TrayBackend, TrayNotificationSeverity};
use crate::ScreenRect;

/// 同进程内托盘实例递增 `uID` 的起始编号。
const INITIAL_TRAY_UID: u32 = 1001;

/// 系统托盘图标鼠标交互回调消息。
const WM_TRAY_CALLBACK: u32 = WM_APP + 1;

/// 通知后台消息线程排空并执行待处理托盘命令队列。
const WM_TRAY_COMMAND: u32 = WM_APP + 2;

/// 通知后台消息线程注销全部托盘图标并退出消息循环。
const WM_TRAY_SHUTDOWN: u32 = WM_APP + 3;

/// `uxtheme.dll` 未公开序号 `#135`：`SetPreferredAppMode`。
const UXTHEME_ORDINAL_SET_PREFERRED_APP_MODE: usize = 135;

/// `uxtheme.dll` 未公开序号 `#136`：`FlushMenuThemes`。
const UXTHEME_ORDINAL_FLUSH_MENU_THEMES: usize = 136;

/// 当系统指标无法读取时的默认小托盘图标边长（像素）。
const FALLBACK_SMALL_ICON_PX: u32 = 16;

/// 容忍 Win32 系统时钟粒度导致 `WM_TIMER` 提前到达的宽限窗口（毫秒）。
const TIMER_EARLY_TOLERANCE_MS: u64 = 16;

type SetPreferredAppModeFn = unsafe extern "system" fn(i32) -> i32;
type FlushMenuThemesFn = unsafe extern "system" fn();

#[inline]
fn hwnd_from_isize(raw: isize) -> HWND {
    HWND(raw as *mut c_void)
}

/// 更新指定 Win32 窗口的任务栏进度条状态与进度值。
pub(super) fn update_taskbar_progress(
    hwnd: isize,
    completed: u64,
    total: u64,
    state: TaskbarProgressState,
) {
    // SAFETY: 在当前线程初始化 STA COM 后通过 `ITaskbarList3` 更新指定窗口的任务栏进度。
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let Ok(taskbar): Result<ITaskbarList3, _> =
            CoCreateInstance(&TaskbarList, None, CLSCTX_INPROC_SERVER)
        else {
            return;
        };
        let _ = taskbar.HrInit();

        let hwnd_ptr = hwnd_from_isize(hwnd);
        let flag = match state {
            TaskbarProgressState::NoProgress => TBPF_NOPROGRESS,
            TaskbarProgressState::Indeterminate => TBPF_INDETERMINATE,
            TaskbarProgressState::Normal => TBPF_NORMAL,
            TaskbarProgressState::Error => TBPF_ERROR,
            TaskbarProgressState::Paused => TBPF_PAUSED,
        };

        let _ = taskbar.SetProgressState(hwnd_ptr, flag);
        if state != TaskbarProgressState::NoProgress && state != TaskbarProgressState::Indeterminate
        {
            let _ = taskbar.SetProgressValue(hwnd_ptr, completed, total.max(1));
        }
    }
}

/// Windows `uxtheme.dll` 未公开序号 `#135`（`SetPreferredAppMode`）模式枚举。
#[repr(i32)]
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum PreferredAppMode {
    /// 跟随操作系统明暗主题（`AllowDark = 1`）。
    AllowDark = 1,
    /// 强制深色原生菜单（`ForceDark = 2`）。
    ForceDark = 2,
    /// 强制浅色原生菜单（`ForceLight = 3`）。
    ForceLight = 3,
}

/// 将跨平台托盘主题模式映射为 Windows `SetPreferredAppMode` 枚举值。
#[must_use]
const fn theme_mode_to_preferred_app_mode(theme: TrayThemeMode) -> PreferredAppMode {
    match theme {
        TrayThemeMode::System | TrayThemeMode::HighContrast => PreferredAppMode::AllowDark,
        TrayThemeMode::Dark => PreferredAppMode::ForceDark,
        TrayThemeMode::Light => PreferredAppMode::ForceLight,
    }
}

/// 判定托盘实例在 Windows 通知区域中是否应标记 `NIS_HIDDEN`。
#[must_use]
const fn is_tray_hidden(visible: bool, status: TrayStatus) -> bool {
    !visible || matches!(status, TrayStatus::Passive)
}

/// 将未预乘 RGBA8 像素序列转换为 Win32 32-bit BGRA 像素序列（供 `HICON` 使用）。
///
/// 尾部不足 4 字节的残留数据会被安全忽略。
#[must_use]
fn rgba_to_bgra(rgba: &[u8]) -> Vec<u8> {
    let pixel_count = rgba.len() / 4;
    let mut out = Vec::with_capacity(pixel_count * 4);
    for px in rgba.chunks_exact(4) {
        out.push(px[2]);
        out.push(px[1]);
        out.push(px[0]);
        out.push(px[3]);
    }
    out
}

/// 将未预乘 RGBA8 像素序列转换为预乘 Alpha 的 32-bit BGRA 像素序列（供 `HMENU` 位图图标使用）。
///
/// Windows 原生菜单在绘制带 Alpha 通道的 `hbmpItem` 位图时依赖预乘格式。
#[must_use]
fn rgba_to_premultiplied_bgra(rgba: &[u8]) -> Vec<u8> {
    let pixel_count = rgba.len() / 4;
    let mut out = Vec::with_capacity(pixel_count * 4);
    for px in rgba.chunks_exact(4) {
        let a = u16::from(px[3]);
        let b = ((u16::from(px[2]) * a + 127) / 255) as u8;
        let g = ((u16::from(px[1]) * a + 127) / 255) as u8;
        let r = ((u16::from(px[0]) * a + 127) / 255) as u8;
        out.push(b);
        out.push(g);
        out.push(r);
        out.push(px[3]);
    }
    out
}

/// 按 Win32 菜单惯例拼接菜单项标题与可选快捷键提示（使用 `KeyDisplayDialect::Windows` 统一格式化）。
#[must_use]
fn format_menu_label(label: &str, shortcut_hint: Option<&str>) -> String {
    match shortcut_hint.map(str::trim).filter(|s| !s.is_empty()) {
        Some(shortcut) => {
            let formatted = super::menu::format_shortcut_hint_for_dialect(
                shortcut,
                unbound_input::KeyDisplayDialect::Windows,
            );
            format!("{label}\t{formatted}")
        }
        None => label.to_owned(),
    }
}

/// 将 UTF-8 字符串编码为以 `\0` 结尾的 UTF-16 宽字符缓冲区。
#[must_use]
fn encode_wide_null(text: &str) -> Vec<u16> {
    let mut wide: Vec<u16> = text.encode_utf16().collect();
    wide.push(0);
    wide
}

/// 将 UTF-8 字符串截断写入固定长度的 UTF-16 缓冲区，始终保留末尾 `\0` 终止符。
fn write_wide_truncated(src: &str, dst: &mut [u16]) {
    dst.fill(0);
    if dst.len() <= 1 {
        return;
    }
    let max_units = dst.len() - 1;
    for (slot, unit) in dst.iter_mut().take(max_units).zip(src.encode_utf16()) {
        *slot = unit;
    }
}

/// 将 Win32 托盘 `uID` 映射为 `SetTimer` / `KillTimer` 使用的定时器标识。
#[must_use]
const fn timer_id_for_uid(uid: u32) -> usize {
    uid as usize
}

/// 将 `WM_TIMER` 的 `wParam` 还原为托盘 `uID`（超出 `u32` 范围或为 `0` 时返回 `None`）。
#[must_use]
fn uid_from_timer_id(timer_id: usize) -> Option<u32> {
    u32::try_from(timer_id).ok().filter(|&uid| uid != 0)
}

/// 将自定义菜单认领超时毫秒数钳制到 Win32 `SetTimer` 合法区间 `1..=u32::MAX`。
#[must_use]
fn clamp_timer_timeout_ms(timeout_ms: u64) -> u32 {
    timeout_ms.clamp(1, u64::from(u32::MAX)) as u32
}

/// 将 Win32 左右上下像素边界转换为非空 [`ScreenRect`]（无效或零面积矩形返回 `None`）。
#[must_use]
fn screen_rect_from_ltrb(left: i32, top: i32, right: i32, bottom: i32) -> Option<ScreenRect> {
    let width = right
        .checked_sub(left)
        .and_then(|w| u32::try_from(w).ok())?;
    let height = bottom
        .checked_sub(top)
        .and_then(|h| u32::try_from(h).ok())?;
    let rect = ScreenRect::new(left, top, width, height);
    (!rect.is_empty()).then_some(rect)
}

/// 计算用于查询目标显示器的参考点：优先取托盘图标几何中心，缺失时回退光标坐标。
#[must_use]
fn anchor_probe_point(icon_rect: Option<ScreenRect>, cursor_pos: (i32, i32)) -> (i32, i32) {
    match icon_rect {
        Some(rect) if !rect.is_empty() => {
            let half_w = i32::try_from(rect.width / 2).unwrap_or(0);
            let half_h = i32::try_from(rect.height / 2).unwrap_or(0);
            (rect.x.saturating_add(half_w), rect.y.saturating_add(half_h))
        }
        _ => cursor_pos,
    }
}

/// 将 Win32 DPI 值换算为缩放因子（96 DPI 对应 `1.0`，非法零值安全回退 `1.0`）。
#[must_use]
fn dpi_to_scale_factor(dpi: u32) -> f32 {
    if dpi == 0 { 1.0 } else { dpi as f32 / 96.0 }
}

/// 组装托盘菜单弹出锚点，对无效矩形或非正/非有限缩放因子执行安全回退。
#[must_use]
fn build_tray_anchor(
    cursor_pos: (i32, i32),
    icon_rect: Option<ScreenRect>,
    work_area: Option<ScreenRect>,
    scale_factor: f32,
) -> TrayMenuAnchor {
    let mut anchor = TrayMenuAnchor::new(cursor_pos);
    if let Some(rect) = icon_rect.filter(|r| !r.is_empty()) {
        anchor = anchor.with_icon_rect(rect);
    }
    if let Some(area) = work_area.filter(|r| !r.is_empty()) {
        anchor = anchor.with_work_area(area);
    }
    let safe_scale = if scale_factor.is_finite() && scale_factor > 0.0 {
        scale_factor
    } else {
        1.0
    };
    anchor.with_scale_factor(safe_scale)
}

/// `WM_TIMER` 触发时对自定义菜单票据认领状态机的纯逻辑判定结果。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum TimerExpireOutcome {
    /// 票据已原子切为 `FallbackToNative`，应立即弹出原生常规菜单。
    FallbackNative(TrayMenuRequestId),
    /// 存在更新且尚未到期的待决票据，需按剩余毫秒重新武装定时器。
    Rearm(u32),
    /// 无待决票据（已被认领、主动退票或取消），忽略此次定时触发。
    Ignore,
}

/// 在 `WM_TIMER` 到达时对票据认领状态机执行原子超时判定。
fn evaluate_timer_expiration(
    tracker: &mut TrayMenuClaimTracker,
    now_ms: u64,
) -> TimerExpireOutcome {
    let TrayMenuClaimState::Pending {
        request_id,
        deadline_ms,
    } = tracker.state()
    else {
        return TimerExpireOutcome::Ignore;
    };
    if now_ms.saturating_add(TIMER_EARLY_TOLERANCE_MS) >= deadline_ms {
        let effective_now = now_ms.max(deadline_ms);
        if tracker.expire_if_due(request_id, effective_now) {
            return TimerExpireOutcome::FallbackNative(request_id);
        }
        return TimerExpireOutcome::Ignore;
    }
    let remaining_ms = deadline_ms.saturating_sub(now_ms);
    TimerExpireOutcome::Rearm(clamp_timer_timeout_ms(remaining_ms))
}

/// 托盘实例 `TrayId` 与 Win32 `NOTIFYICONDATAW.uID` 的双向映射注册表。
#[derive(Debug)]
struct TrayUidRegistry {
    next_uid: u32,
    id_to_uid: HashMap<TrayId, u32>,
    uid_to_id: HashMap<u32, TrayId>,
}

impl Default for TrayUidRegistry {
    fn default() -> Self {
        Self::new()
    }
}

impl TrayUidRegistry {
    #[must_use]
    fn new() -> Self {
        Self {
            next_uid: INITIAL_TRAY_UID,
            id_to_uid: HashMap::new(),
            uid_to_id: HashMap::new(),
        }
    }

    /// 为指定 `TrayId` 分配并记录唯一递增的 `uID`（若已存在则直接返回原值）。
    fn register(&mut self, id: TrayId) -> u32 {
        if let Some(&existing) = self.id_to_uid.get(&id) {
            return existing;
        }
        let mut candidate = self.next_uid;
        while self.uid_to_id.contains_key(&candidate) || candidate == 0 {
            candidate = candidate.wrapping_add(1).max(INITIAL_TRAY_UID);
        }
        self.next_uid = candidate.wrapping_add(1).max(INITIAL_TRAY_UID);
        self.id_to_uid.insert(id, candidate);
        self.uid_to_id.insert(candidate, id);
        candidate
    }

    /// 注销指定 `TrayId` 的双向映射并返回其曾绑定的 `uID`。
    fn unregister(&mut self, id: TrayId) -> Option<u32> {
        let uid = self.id_to_uid.remove(&id)?;
        self.uid_to_id.remove(&uid);
        Some(uid)
    }

    /// 根据 `TrayId` 查询对应的 Win32 `uID`。
    #[must_use]
    fn uid_for(&self, id: TrayId) -> Option<u32> {
        self.id_to_uid.get(&id).copied()
    }

    /// 根据 Win32 `uID` 反向查询对应的 `TrayId`。
    #[must_use]
    fn id_for(&self, uid: u32) -> Option<TrayId> {
        self.uid_to_id.get(&uid).copied()
    }
}

/// Win32 菜单命令编号（`1..`）到声明式 [`TrayMenuId`] 的纯逻辑映射表。
///
/// 因 `TrackPopupMenuEx` 以 `0` 表示用户取消菜单，所有可执行菜单项均分配从 `1` 起的
/// 递增命令编号，从而安全支持 `TrayMenuId(0)` 以及任意嵌套子菜单。
#[derive(Debug, Default)]
struct MenuCommandTable {
    next_cmd_id: u32,
    cmd_to_menu_id: HashMap<u32, TrayMenuId>,
}

impl MenuCommandTable {
    #[must_use]
    fn new() -> Self {
        Self {
            next_cmd_id: 1,
            cmd_to_menu_id: HashMap::new(),
        }
    }

    /// 为单个可点击菜单节点分配唯一的非零 Win32 命令 ID。
    fn allocate(&mut self, menu_id: TrayMenuId) -> u32 {
        let cmd_id = self.next_cmd_id;
        self.next_cmd_id = self.next_cmd_id.saturating_add(1);
        self.cmd_to_menu_id.insert(cmd_id, menu_id);
        cmd_id
    }

    /// 根据 Win32 返回的命令 ID 查找对应的声明式 [`TrayMenuId`]。
    #[must_use]
    fn resolve(&self, cmd_id: u32) -> Option<TrayMenuId> {
        self.cmd_to_menu_id.get(&cmd_id).copied()
    }

    /// 纯逻辑遍历整棵菜单树并构建完整命令映射表（用于 L1 单元测试校验）。
    #[cfg(test)]
    #[must_use]
    fn from_model(model: &TrayMenuModel) -> Self {
        let mut table = Self::new();
        table.collect_nodes(&model.items);
        table
    }

    #[cfg(test)]
    fn collect_nodes(&mut self, nodes: &[TrayMenuNode]) {
        for node in nodes {
            match node {
                TrayMenuNode::Action { id, .. }
                | TrayMenuNode::CheckItem { id, .. }
                | TrayMenuNode::RadioItem { id, .. } => {
                    let _ = self.allocate(*id);
                }
                TrayMenuNode::Submenu { children, .. } => {
                    self.collect_nodes(children);
                }
                TrayMenuNode::Separator => {}
            }
        }
    }
}

/// 单个托盘实例在内存中的状态快照。
struct Win32TrayInstance {
    uid: u32,
    tooltip: String,
    icon: TrayIconSource,
    status: TrayStatus,
    visible: bool,
    menu_tracker: TrayMenuTracker,
    rescue_menu_tracker: TrayMenuTracker,
    activation_policy: TrayActivationPolicy,
    theme: TrayThemeMode,
    heartbeat: TrayHeartbeatState,
    menu_presentation_policy: TrayMenuPresentationPolicy,
    custom_menu_timeout_ms: u64,
    claim_tracker: TrayMenuClaimTracker,
    pending_custom_anchor: Option<(TrayMenuRequestId, TrayMenuAnchor)>,
}

/// 渲染或更新系统托盘图标所需的只读快照。
struct TrayVisualSnapshot {
    id: TrayId,
    uid: u32,
    tooltip: String,
    icon: TrayIconSource,
    status: TrayStatus,
    visible: bool,
}

/// 由主线程/业务线程发往 `"unbound-tray"` 后台消息线程的指令。
enum TrayCommand {
    /// 首次注册托盘图标（`NIM_ADD`）。
    Add(TrayId),
    /// 注销指定 `TrayId` 与对应 `uID` 的托盘图标（`NIM_DELETE`）。
    Remove { id: TrayId, uid: u32 },
    /// 仅更新悬停提示文案（`NIM_MODIFY` + `NIF_TIP`）。
    UpdateTooltip(TrayId),
    /// 重建并替换图标句柄（`NIM_MODIFY` + `NIF_ICON`）。
    UpdateIcon(TrayId),
    /// 更新可见性与状态标记（`NIM_MODIFY` + `NIF_STATE`）。
    UpdateState(TrayId),
    /// 立即向 `uxtheme.dll` 应用最新深浅色菜单模式。
    ApplyTheme(TrayThemeMode),
    /// 通过指定托盘实例弹出气泡通知（`NIM_MODIFY` + `NIF_INFO`）。
    ShowNotification {
        id: TrayId,
        title: String,
        body: String,
        severity: TrayNotificationSeverity,
    },
    /// 取消指定托盘实例正在等待的自定义菜单认领超时定时器。
    CancelCustomTimer(TrayId),
    /// 宿主主动退回自定义菜单票据后，在后台线程 0ms 零等待回退弹出原生常规菜单。
    FallbackNativeMenu {
        id: TrayId,
        request_id: TrayMenuRequestId,
        cursor_pos: Option<(i32, i32)>,
    },
}

struct Win32TrayState {
    epoch: Instant,
    uids: TrayUidRegistry,
    instances: BTreeMap<TrayId, Win32TrayInstance>,
    events: VecDeque<TrayEvent>,
    custom_menu_requests: VecDeque<TrayCustomMenuRequest>,
}

impl Default for Win32TrayState {
    fn default() -> Self {
        Self {
            epoch: Instant::now(),
            uids: TrayUidRegistry::new(),
            instances: BTreeMap::new(),
            events: VecDeque::new(),
            custom_menu_requests: VecDeque::new(),
        }
    }
}

impl Win32TrayState {
    fn now_ms(&self) -> u64 {
        u64::try_from(self.epoch.elapsed().as_millis()).unwrap_or(u64::MAX)
    }

    fn visual_snapshot(&self, id: TrayId) -> Option<TrayVisualSnapshot> {
        let inst = self.instances.get(&id)?;
        Some(TrayVisualSnapshot {
            id,
            uid: inst.uid,
            tooltip: inst.tooltip.clone(),
            icon: inst.icon.clone(),
            status: inst.status,
            visible: inst.visible,
        })
    }

    fn all_visual_snapshots(&self) -> Vec<TrayVisualSnapshot> {
        self.instances
            .iter()
            .map(|(&id, inst)| TrayVisualSnapshot {
                id,
                uid: inst.uid,
                tooltip: inst.tooltip.clone(),
                icon: inst.icon.clone(),
                status: inst.status,
                visible: inst.visible,
            })
            .collect()
    }
}

/// 跨线程共享的后端内部状态（由每个 [`Win32TrayBackend`] 独立持有，零全局单例）。
struct Win32TrayInner {
    next_id: AtomicU64,
    taskbar_created_msg: AtomicU32,
    state: Mutex<Win32TrayState>,
    waker: Mutex<Option<TrayWaker>>,
    /// 独立物理分锁存储急救回调，保证触发急救回调时零主状态锁依赖。
    rescue_callbacks: Mutex<HashMap<(TrayId, TrayMenuId), RescueCallback>>,
    commands: Mutex<VecDeque<TrayCommand>>,
}

impl Win32TrayInner {
    fn new() -> Self {
        Self {
            next_id: AtomicU64::new(1),
            taskbar_created_msg: AtomicU32::new(0),
            state: Mutex::new(Win32TrayState::default()),
            waker: Mutex::new(None),
            rescue_callbacks: Mutex::new(HashMap::new()),
            commands: Mutex::new(VecDeque::new()),
        }
    }

    fn lock_state(&self) -> std::sync::MutexGuard<'_, Win32TrayState> {
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn push_event_and_wake(&self, event: TrayEvent) {
        {
            let mut state = self.lock_state();
            state.events.push_back(event);
        }
        self.notify_waker();
    }

    fn notify_waker(&self) {
        let waker = self
            .waker
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();
        if let Some(cb) = waker {
            cb();
        }
    }

    fn lookup_rescue_callback(&self, id: TrayId, menu_id: TrayMenuId) -> Option<RescueCallback> {
        let callbacks = self
            .rescue_callbacks
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        callbacks.get(&(id, menu_id)).cloned()
    }
}

/// 后台 `"unbound-tray"` 线程的运行句柄。
struct WorkerHandle {
    hwnd: isize,
    join_handle: Option<JoinHandle<()>>,
}

/// Windows 平台原生多实例托管系统托盘后端（零进程级全局静态单例）。
pub struct Win32TrayBackend {
    inner: Arc<Win32TrayInner>,
    worker: Mutex<Option<WorkerHandle>>,
}

impl Default for Win32TrayBackend {
    fn default() -> Self {
        Self::new()
    }
}

impl core::fmt::Debug for Win32TrayBackend {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        let count = self.inner.lock_state().instances.len();
        f.debug_struct("Win32TrayBackend")
            .field("instance_count", &count)
            .finish_non_exhaustive()
    }
}

impl Win32TrayBackend {
    /// 创建独立的 Windows 托盘后端实例（后台消息线程在首次 `create` 时按需惰性拉起）。
    #[must_use]
    pub fn new() -> Self {
        Self {
            inner: Arc::new(Win32TrayInner::new()),
            worker: Mutex::new(None),
        }
    }

    /// 惰性启动 `"unbound-tray"` 独立后台消息线程并返回隐藏消息窗口句柄。
    fn ensure_worker_started(&self) -> Result<isize, String> {
        let mut guard = self
            .worker
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(existing) = guard.as_ref() {
            return Ok(existing.hwnd);
        }

        let (ready_tx, ready_rx) = mpsc::sync_channel::<Result<isize, String>>(1);
        let thread_inner = Arc::clone(&self.inner);
        let join_handle = thread::Builder::new()
            .name("unbound-tray".to_owned())
            .spawn(move || {
                run_tray_worker_thread(thread_inner, ready_tx);
            })
            .map_err(|err| format!("failed to spawn unbound-tray thread: {err}"))?;

        match ready_rx.recv() {
            Ok(Ok(hwnd)) => {
                *guard = Some(WorkerHandle {
                    hwnd,
                    join_handle: Some(join_handle),
                });
                Ok(hwnd)
            }
            Ok(Err(err)) => {
                let _ = join_handle.join();
                Err(err)
            }
            Err(_) => {
                let _ = join_handle.join();
                Err("unbound-tray thread exited before initializing message window".to_owned())
            }
        }
    }

    /// 将指令入队并唤醒后台消息线程（若线程尚未启动则静默忽略）。
    fn enqueue_command(&self, command: TrayCommand) {
        let hwnd = {
            let guard = self
                .worker
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            guard.as_ref().map(|w| w.hwnd)
        };
        let Some(raw_hwnd) = hwnd else {
            return;
        };
        {
            let mut queue = self
                .inner
                .commands
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            queue.push_back(command);
        }
        // SAFETY: `raw_hwnd` 为后台线程持有的有效隐藏消息窗口句柄。
        unsafe {
            let _ = PostMessageW(
                Some(hwnd_from_isize(raw_hwnd)),
                WM_TRAY_COMMAND,
                WPARAM(0),
                LPARAM(0),
            );
        }
    }
}

impl Drop for Win32TrayBackend {
    fn drop(&mut self) {
        let worker = {
            let mut guard = self
                .worker
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            guard.take()
        };
        if let Some(mut handle) = worker {
            if handle.hwnd != 0 {
                // SAFETY: 向后台消息窗口发送关闭消息以执行全量 `NIM_DELETE` 与窗口销毁。
                unsafe {
                    let _ = PostMessageW(
                        Some(hwnd_from_isize(handle.hwnd)),
                        WM_TRAY_SHUTDOWN,
                        WPARAM(0),
                        LPARAM(0),
                    );
                }
            }
            if let Some(join_handle) = handle.join_handle.take() {
                // 防止在托盘急救回调线程内析构自身导致自连接死锁。
                if thread::current().id() != join_handle.thread().id() {
                    let _ = join_handle.join();
                }
            }
        }
    }
}

impl TrayBackend for Win32TrayBackend {
    fn name(&self) -> &'static str {
        "win32"
    }

    fn set_waker(&self, waker: Option<TrayWaker>) {
        let mut guard = self
            .inner
            .waker
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        *guard = waker;
    }

    fn create(&self, config: TrayConfig) -> Result<TrayId, String> {
        if !config.icon.is_valid() {
            return Err("invalid tray icon source".to_owned());
        }
        let _hwnd = self.ensure_worker_started()?;
        let id = TrayId(self.inner.next_id.fetch_add(1, Ordering::Relaxed));
        let initial_theme = config.theme;
        {
            let mut state = self.inner.lock_state();
            let uid = state.uids.register(id);
            state.instances.insert(
                id,
                Win32TrayInstance {
                    uid,
                    tooltip: config.tooltip,
                    icon: config.icon,
                    status: config.status,
                    visible: config.visible,
                    menu_tracker: TrayMenuTracker::with_initial(config.menu),
                    rescue_menu_tracker: TrayMenuTracker::with_initial(config.rescue_menu),
                    activation_policy: config.activation_policy,
                    theme: config.theme,
                    heartbeat: TrayHeartbeatState::new(config.heartbeat_timeout_ms),
                    menu_presentation_policy: config.menu_presentation_policy,
                    custom_menu_timeout_ms: config.custom_menu_timeout_ms,
                    claim_tracker: TrayMenuClaimTracker::new(),
                    pending_custom_anchor: None,
                },
            );
        }
        self.enqueue_command(TrayCommand::ApplyTheme(initial_theme));
        self.enqueue_command(TrayCommand::Add(id));
        Ok(id)
    }

    fn destroy(&self, id: TrayId) -> bool {
        let removed_uid = {
            let mut state = self.inner.lock_state();
            let removed = state.instances.remove(&id);
            if removed.is_some() {
                state.custom_menu_requests.retain(|req| req.tray_id != id);
            }
            let uid = state.uids.unregister(id);
            removed.map(|inst| uid.unwrap_or(inst.uid))
        };
        let Some(uid) = removed_uid else {
            return false;
        };
        {
            let mut callbacks = self
                .inner
                .rescue_callbacks
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            callbacks.retain(|(tray_id, _), _| *tray_id != id);
        }
        self.enqueue_command(TrayCommand::Remove { id, uid });
        true
    }

    fn set_tooltip(&self, id: TrayId, tooltip: String) -> bool {
        {
            let mut state = self.inner.lock_state();
            let Some(inst) = state.instances.get_mut(&id) else {
                return false;
            };
            inst.tooltip = tooltip;
        }
        self.enqueue_command(TrayCommand::UpdateTooltip(id));
        true
    }

    fn set_icon(&self, id: TrayId, icon: TrayIconSource) -> bool {
        if !icon.is_valid() {
            return false;
        }
        {
            let mut state = self.inner.lock_state();
            let Some(inst) = state.instances.get_mut(&id) else {
                return false;
            };
            inst.icon = icon;
        }
        self.enqueue_command(TrayCommand::UpdateIcon(id));
        true
    }

    fn set_status(&self, id: TrayId, status: TrayStatus) -> bool {
        {
            let mut state = self.inner.lock_state();
            let Some(inst) = state.instances.get_mut(&id) else {
                return false;
            };
            inst.status = status;
        }
        self.enqueue_command(TrayCommand::UpdateState(id));
        true
    }

    fn set_visible(&self, id: TrayId, visible: bool) -> bool {
        {
            let mut state = self.inner.lock_state();
            let Some(inst) = state.instances.get_mut(&id) else {
                return false;
            };
            inst.visible = visible;
        }
        self.enqueue_command(TrayCommand::UpdateState(id));
        true
    }

    fn set_menu(&self, id: TrayId, menu: TrayMenuModel) -> Option<TrayMenuDiff> {
        let mut state = self.inner.lock_state();
        let inst = state.instances.get_mut(&id)?;
        Some(inst.menu_tracker.submit(menu))
    }

    fn set_rescue_menu(&self, id: TrayId, menu: TrayMenuModel) -> Option<TrayMenuDiff> {
        let mut state = self.inner.lock_state();
        let inst = state.instances.get_mut(&id)?;
        Some(inst.rescue_menu_tracker.submit(menu))
    }

    fn set_activation_policy(&self, id: TrayId, policy: TrayActivationPolicy) -> bool {
        let mut state = self.inner.lock_state();
        let Some(inst) = state.instances.get_mut(&id) else {
            return false;
        };
        inst.activation_policy = policy;
        true
    }

    fn set_theme(&self, id: TrayId, theme: TrayThemeMode) -> bool {
        {
            let mut state = self.inner.lock_state();
            let Some(inst) = state.instances.get_mut(&id) else {
                return false;
            };
            inst.theme = theme;
        }
        self.enqueue_command(TrayCommand::ApplyTheme(theme));
        true
    }

    fn register_rescue_callback(
        &self,
        id: TrayId,
        menu_id: TrayMenuId,
        callback: RescueCallback,
    ) -> bool {
        if !self.inner.lock_state().instances.contains_key(&id) {
            return false;
        }
        let mut callbacks = self
            .inner
            .rescue_callbacks
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        callbacks.insert((id, menu_id), callback);
        true
    }

    fn unregister_rescue_callback(&self, id: TrayId, menu_id: TrayMenuId) -> bool {
        let mut callbacks = self
            .inner
            .rescue_callbacks
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        callbacks.remove(&(id, menu_id)).is_some()
    }

    fn report_heartbeat(&self, id: TrayId) -> bool {
        let mut state = self.inner.lock_state();
        let now_ms = state.now_ms();
        let Some(inst) = state.instances.get_mut(&id) else {
            return false;
        };
        inst.heartbeat.record_heartbeat(now_ms);
        true
    }

    fn set_heartbeat_timeout_ms(&self, id: TrayId, timeout_ms: u64) -> bool {
        let mut state = self.inner.lock_state();
        let Some(inst) = state.instances.get_mut(&id) else {
            return false;
        };
        inst.heartbeat.set_timeout_ms(timeout_ms);
        true
    }

    fn set_heartbeat_stalled_override(&self, id: TrayId, stalled: Option<bool>) -> bool {
        let mut state = self.inner.lock_state();
        let Some(inst) = state.instances.get_mut(&id) else {
            return false;
        };
        inst.heartbeat.set_forced_stalled(stalled);
        true
    }

    fn is_heartbeat_stalled(&self, id: TrayId) -> bool {
        let state = self.inner.lock_state();
        let Some(inst) = state.instances.get(&id) else {
            return false;
        };
        resolve_effective_stalled(
            &inst.heartbeat,
            state.now_ms(),
            crate::heartbeat::MainLoopHeartbeat::global().snapshot(),
            crate::heartbeat::monotonic_now_ms(),
        )
    }

    fn show_notification(
        &self,
        id: TrayId,
        title: &str,
        body: &str,
        severity: TrayNotificationSeverity,
    ) -> bool {
        if !self.inner.lock_state().instances.contains_key(&id) {
            return false;
        }
        self.enqueue_command(TrayCommand::ShowNotification {
            id,
            title: title.to_owned(),
            body: body.to_owned(),
            severity,
        });
        true
    }

    fn drain_events(&self) -> Vec<TrayEvent> {
        let mut state = self.inner.lock_state();
        state.events.drain(..).collect()
    }

    fn supports_custom_menu(&self) -> bool {
        true
    }

    fn set_menu_presentation_policy(&self, id: TrayId, policy: TrayMenuPresentationPolicy) -> bool {
        let mut state = self.inner.lock_state();
        let Some(inst) = state.instances.get_mut(&id) else {
            return false;
        };
        inst.menu_presentation_policy = policy;
        true
    }

    fn set_custom_menu_timeout_ms(&self, id: TrayId, timeout_ms: u64) -> bool {
        let mut state = self.inner.lock_state();
        let Some(inst) = state.instances.get_mut(&id) else {
            return false;
        };
        inst.custom_menu_timeout_ms = timeout_ms;
        true
    }

    fn drain_custom_menu_requests(&self) -> Vec<TrayCustomMenuRequest> {
        let mut state = self.inner.lock_state();
        state.custom_menu_requests.drain(..).collect()
    }

    fn claim_custom_menu(&self, id: TrayId, request_id: TrayMenuRequestId) -> bool {
        let claimed = {
            let mut state = self.inner.lock_state();
            let Some(inst) = state.instances.get_mut(&id) else {
                return false;
            };
            if !inst.claim_tracker.claim(request_id) {
                return false;
            }
            inst.pending_custom_anchor = None;
            true
        };
        if claimed {
            self.enqueue_command(TrayCommand::CancelCustomTimer(id));
        }
        claimed
    }

    fn reject_custom_menu(&self, id: TrayId, request_id: TrayMenuRequestId) -> bool {
        let fallback_cursor = {
            let mut state = self.inner.lock_state();
            let Some(inst) = state.instances.get_mut(&id) else {
                return false;
            };
            if !inst.claim_tracker.reject(request_id) {
                return false;
            }
            let cursor_pos = inst
                .pending_custom_anchor
                .take()
                .filter(|(pending_id, _)| *pending_id == request_id)
                .map(|(_, anchor)| anchor.cursor_pos);
            Some(cursor_pos)
        };
        if let Some(cursor_pos) = fallback_cursor {
            self.enqueue_command(TrayCommand::FallbackNativeMenu {
                id,
                request_id,
                cursor_pos,
            });
            true
        } else {
            false
        }
    }

    fn dispatch_custom_menu_command(&self, id: TrayId, menu_id: TrayMenuId) -> bool {
        if !self.inner.lock_state().instances.contains_key(&id) {
            return false;
        }
        if let Some(callback) = self.inner.lookup_rescue_callback(id, menu_id) {
            callback();
            return true;
        }
        self.inner
            .push_event_and_wake(TrayEvent::MenuCommand { id, menu_id });
        true
    }
}

/// 包装原生 `HICON` 及其所有权标记（仅销毁自行创建的图标，避免误毁系统共享图标）。
#[derive(Copy, Clone)]
struct OwnedIcon {
    handle: HICON,
    owned: bool,
}

impl OwnedIcon {
    fn destroy(self) {
        if self.owned && !self.handle.is_invalid() {
            // SAFETY: 该图标句柄由 `CreateIconIndirect` 或 `ExtractIconExW` 创建并归本实例独占。
            unsafe {
                let _ = DestroyIcon(self.handle);
            }
        }
    }
}

/// 动态解析的 `uxtheme.dll` 深浅色菜单导出函数表。
#[derive(Copy, Clone)]
struct UxThemeApi {
    set_preferred_app_mode: SetPreferredAppModeFn,
    flush_menu_themes: FlushMenuThemesFn,
}

impl UxThemeApi {
    /// 动态尝试加载 `uxtheme.dll` 并按序号解析 `#135` 与 `#136`；低版本或加载失败安全返回 `None`。
    fn load() -> Option<Self> {
        // SAFETY: 仅查询系统 DLL `uxtheme.dll` 的已知未公开序号导出；缺失时返回 `None` 安全降级。
        unsafe {
            let module = GetModuleHandleW(w!("uxtheme.dll"))
                .or_else(|_| LoadLibraryW(w!("uxtheme.dll")))
                .ok()?;
            let set_mode_raw = GetProcAddress(
                module,
                PCSTR(UXTHEME_ORDINAL_SET_PREFERRED_APP_MODE as *const u8),
            )?;
            let flush_raw = GetProcAddress(
                module,
                PCSTR(UXTHEME_ORDINAL_FLUSH_MENU_THEMES as *const u8),
            )?;
            let set_preferred_app_mode: SetPreferredAppModeFn = core::mem::transmute(set_mode_raw);
            let flush_menu_themes: FlushMenuThemesFn = core::mem::transmute(flush_raw);
            Some(Self {
                set_preferred_app_mode,
                flush_menu_themes,
            })
        }
    }

    fn apply(self, theme: TrayThemeMode) {
        let mode = theme_mode_to_preferred_app_mode(theme) as i32;
        // SAFETY: 函数指针已通过 `GetProcAddress` 解析且遵循 Windows `stdcall`/`system` 调用约定。
        unsafe {
            let _ = (self.set_preferred_app_mode)(mode);
            (self.flush_menu_themes)();
        }
    }
}

/// 独立 `"unbound-tray"` 后台消息线程持有的窗口上下文（经 `GWLP_USERDATA` 绑定）。
struct WorkerContext {
    inner: Arc<Win32TrayInner>,
    /// 各托盘实例当前活跃的原生图标与 `uID` 映射（仅在消息线程访问，绝不跨模态调用持有借用）。
    live_icons: RefCell<HashMap<TrayId, (u32, OwnedIcon)>>,
    uxtheme: Cell<Option<UxThemeApi>>,
    uxtheme_probed: Cell<bool>,
    window_destroyed: Cell<bool>,
    native_menu_active: Cell<bool>,
}

impl WorkerContext {
    fn new(inner: Arc<Win32TrayInner>) -> Self {
        Self {
            inner,
            live_icons: RefCell::new(HashMap::new()),
            uxtheme: Cell::new(None),
            uxtheme_probed: Cell::new(false),
            window_destroyed: Cell::new(false),
            native_menu_active: Cell::new(false),
        }
    }

    fn apply_theme(&self, theme: TrayThemeMode) {
        if !self.uxtheme_probed.get() {
            self.uxtheme.set(UxThemeApi::load());
            self.uxtheme_probed.set(true);
        }
        if let Some(api) = self.uxtheme.get() {
            api.apply(theme);
        }
    }
}

/// `"unbound-tray"` 独立后台线程入口：注册唯一窗口类、创建隐藏消息窗口并运行 `GetMessageW` 循环。
fn run_tray_worker_thread(
    inner: Arc<Win32TrayInner>,
    ready_tx: mpsc::SyncSender<Result<isize, String>>,
) {
    let hmodule = match unsafe { GetModuleHandleW(None) } {
        Ok(module) => module,
        Err(err) => {
            let _ = ready_tx.send(Err(format!("GetModuleHandleW failed: {err}")));
            return;
        }
    };
    let hinstance = HINSTANCE(hmodule.0);

    // 注册 TaskbarCreated 广播消息编号用于 explorer.exe 重启后多实例自愈。
    let taskbar_msg = unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) };
    inner
        .taskbar_created_msg
        .store(taskbar_msg, Ordering::Release);

    // 为每个后端实例生成唯一窗口类名，避免同进程多 Win32TrayBackend 冲突。
    let class_name_str = format!("UnboundTrayMsgWnd_{:p}", Arc::as_ptr(&inner));
    let class_name_wide = encode_wide_null(&class_name_str);

    let wc = WNDCLASSEXW {
        cbSize: size_of::<WNDCLASSEXW>() as u32,
        lpfnWndProc: Some(tray_wnd_proc),
        hInstance: hinstance,
        lpszClassName: PCWSTR(class_name_wide.as_ptr()),
        ..Default::default()
    };
    // SAFETY: `wc` 字段完整初始化且 `class_name_wide` 在函数返回前持续存活。
    let atom = unsafe { RegisterClassExW(&wc) };
    if atom == 0 {
        let _ = ready_tx.send(Err(
            "RegisterClassExW failed for tray message window".to_owned()
        ));
        return;
    }

    let ctx = WorkerContext::new(Arc::clone(&inner));
    let ctx_ptr = (&ctx as *const WorkerContext) as isize;

    // 使用隐藏顶层工具弹出窗口（不传入 `HWND_MESSAGE`）以接收 `HWND_BROADCAST` 的
    // `TaskbarCreated` 广播；严禁设置 `WS_EX_NOACTIVATE`，否则按 KB Q135788 调用
    // `SetForegroundWindow(hwnd)` + `TrackPopupMenuEx` 弹出原生急救菜单时会激活失败。
    let hwnd = match unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(WS_EX_TOOLWINDOW.0),
            PCWSTR(class_name_wide.as_ptr()),
            PCWSTR::null(),
            WS_POPUP,
            0,
            0,
            0,
            0,
            None,
            None,
            Some(hinstance),
            None,
        )
    } {
        Ok(hwnd) => hwnd,
        Err(err) => {
            unsafe {
                let _ = UnregisterClassW(PCWSTR(class_name_wide.as_ptr()), Some(hinstance));
            }
            let _ = ready_tx.send(Err(format!("CreateWindowExW failed: {err}")));
            return;
        }
    };

    // SAFETY: `ctx` 位于当前线程栈上并在 `GetMessageW` 退出且 `WM_DESTROY` 清空指针前始终有效。
    unsafe {
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, ctx_ptr);
    }

    let _ = ready_tx.send(Ok(hwnd.0 as isize));

    let mut msg = MSG::default();
    // SAFETY: 标准 Win32 线程消息循环；`GetMessageW` 返回 `0`（`WM_QUIT`）或 `-1`（错误）时退出。
    while unsafe { GetMessageW(&mut msg, None, 0, 0) }.0 > 0 {
        unsafe {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }

    // 兜底释放任何残留的原生图标句柄；若窗口尚未经历 `WM_DESTROY` 则先清零 `GWLP_USERDATA` 并销毁窗口，再注销窗口类。
    cleanup_all_icons(hwnd, &ctx);
    if !ctx.window_destroyed.get() {
        // SAFETY: 消息循环退出后若窗口仍存活，先摘除栈上下文指针再销毁窗口，避免悬挂指针与 `UnregisterClassW` 失败。
        unsafe {
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
            let _ = DestroyWindow(hwnd);
        }
    }
    unsafe {
        let _ = UnregisterClassW(PCWSTR(class_name_wide.as_ptr()), Some(hinstance));
    }
}

/// 隐藏消息窗口过程函数：处理托盘鼠标回调、命令队列、`TaskbarCreated` 自愈与安全关闭。
unsafe extern "system" fn tray_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    crate::crash_guard::guard_ffi_callback(
        "tray_wnd_proc",
        || format!("hwnd=0x{:X} msg=0x{msg:04X}", hwnd.0 as usize),
        || {
            // SAFETY: 参数由 Win32 托盘隐藏消息窗口循环直接传入。
            unsafe { tray_wnd_proc_inner(hwnd, msg, wparam, lparam) }
        },
        || LRESULT(0),
    )
}

unsafe fn tray_wnd_proc_inner(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    // SAFETY: 读取此前由 `SetWindowLongPtrW` 写入的 `WorkerContext` 指针。
    let ctx_ptr = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *const WorkerContext;
    if ctx_ptr.is_null() {
        // SAFETY: 尚无上下文或已注销时交回默认窗口过程。
        return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
    }
    // SAFETY: `ctx_ptr` 指向仍在消息循环栈帧上存活的 `WorkerContext`。
    let ctx = unsafe { &*ctx_ptr };

    if msg == WM_TRAY_COMMAND {
        process_pending_commands(hwnd, ctx);
        return LRESULT(0);
    }

    if msg == WM_TRAY_CALLBACK {
        let uid = wparam.0 as u32;
        let mouse_msg = (lparam.0 & 0xFFFF) as u32;
        handle_tray_callback(hwnd, ctx, uid, mouse_msg);
        return LRESULT(0);
    }

    if msg == WM_TIMER {
        handle_custom_menu_timer(hwnd, ctx, wparam.0);
        return LRESULT(0);
    }

    if msg == WM_TRAY_SHUTDOWN {
        cleanup_all_icons(hwnd, ctx);
        // SAFETY: 销毁隐藏消息窗口，触发 `WM_DESTROY` 结束消息循环。
        unsafe {
            let _ = DestroyWindow(hwnd);
        }
        return LRESULT(0);
    }

    let taskbar_created = ctx.inner.taskbar_created_msg.load(Ordering::Acquire);
    if taskbar_created != 0 && msg == taskbar_created {
        handle_taskbar_created(hwnd, ctx);
        return LRESULT(0);
    }

    if msg == WM_DESTROY {
        ctx.window_destroyed.set(true);
        // SAFETY: 窗口销毁前立即清零 `GWLP_USERDATA` 并退出消息循环。
        unsafe {
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
            PostQuitMessage(0);
        }
        return LRESULT(0);
    }

    // SAFETY: 其余未处理消息交给系统默认窗口过程。
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

/// 排空并顺序执行来自外部线程的全部托盘命令。
fn process_pending_commands(hwnd: HWND, ctx: &WorkerContext) {
    let drained: Vec<TrayCommand> = {
        let mut queue = ctx
            .inner
            .commands
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        queue.drain(..).collect()
    };

    for cmd in drained {
        match cmd {
            TrayCommand::Add(id) => {
                if let Some(snap) = ctx.inner.lock_state().visual_snapshot(id) {
                    add_or_reattach_icon(hwnd, ctx, &snap);
                }
            }
            TrayCommand::Remove { id, uid } => {
                remove_tray_icon(hwnd, ctx, id, uid);
            }
            TrayCommand::UpdateTooltip(id) => {
                if let Some(snap) = ctx.inner.lock_state().visual_snapshot(id) {
                    modify_tray_tooltip(hwnd, snap.uid, &snap.tooltip);
                }
            }
            TrayCommand::UpdateIcon(id) => {
                if let Some(snap) = ctx.inner.lock_state().visual_snapshot(id) {
                    replace_tray_icon(hwnd, ctx, &snap);
                }
            }
            TrayCommand::UpdateState(id) => {
                if let Some(snap) = ctx.inner.lock_state().visual_snapshot(id) {
                    modify_tray_state(hwnd, snap.uid, snap.visible, snap.status);
                }
            }
            TrayCommand::ApplyTheme(theme) => {
                ctx.apply_theme(theme);
            }
            TrayCommand::ShowNotification {
                id,
                title,
                body,
                severity,
            } => {
                let uid = ctx.inner.lock_state().uids.uid_for(id);
                if let Some(uid) = uid {
                    show_balloon_notification(hwnd, uid, &title, &body, severity);
                }
            }
            TrayCommand::CancelCustomTimer(id) => {
                let uid = ctx.inner.lock_state().uids.uid_for(id);
                if let Some(uid) = uid {
                    kill_custom_menu_timer(hwnd, uid);
                }
            }
            TrayCommand::FallbackNativeMenu {
                id,
                request_id,
                cursor_pos,
            } => {
                let fallback_uid = {
                    let state = ctx.inner.lock_state();
                    state.instances.get(&id).and_then(|inst| {
                        (inst.claim_tracker.state()
                            == TrayMenuClaimState::FallbackToNative(request_id))
                        .then_some(inst.uid)
                    })
                };
                if let Some(uid) = fallback_uid {
                    kill_custom_menu_timer(hwnd, uid);
                    show_native_context_menu(hwnd, ctx, id, false, cursor_pos);
                }
            }
        }
    }
}

/// 收到 `TaskbarCreated` 广播后重挂全部存活托盘实例并派发 `TrayEvent::Reattached`。
fn handle_taskbar_created(hwnd: HWND, ctx: &WorkerContext) {
    let snapshots = ctx.inner.lock_state().all_visual_snapshots();
    if snapshots.is_empty() {
        return;
    }

    let mut reattached_ids = Vec::with_capacity(snapshots.len());
    for snap in &snapshots {
        if add_or_reattach_icon(hwnd, ctx, snap) {
            reattached_ids.push(snap.id);
        }
    }

    if !reattached_ids.is_empty() {
        {
            let mut state = ctx.inner.lock_state();
            for id in reattached_ids {
                state.events.push_back(TrayEvent::Reattached { id });
            }
        }
        ctx.inner.notify_waker();
    }
}

/// 取消指定 `uID` 关联的自定义菜单超时定时器（若未启动则静默忽略）。
fn kill_custom_menu_timer(hwnd: HWND, uid: u32) {
    // SAFETY: `hwnd` 为当前后台消息线程持有的有效消息窗口句柄。
    unsafe {
        let _ = KillTimer(Some(hwnd), timer_id_for_uid(uid));
    }
}

/// 采集托盘自定义菜单弹出所需的锚点、图标矩形、目标显示器工作区与 DPI 缩放因子。
fn capture_tray_anchor(hwnd: HWND, uid: u32) -> TrayMenuAnchor {
    let mut cursor_pt = POINT::default();
    // SAFETY: 读取当前光标在虚拟桌面坐标系中的物理像素坐标。
    let cursor_pos = if unsafe { GetCursorPos(&mut cursor_pt) }.is_ok() {
        (cursor_pt.x, cursor_pt.y)
    } else {
        (0, 0)
    };

    let identifier = NOTIFYICONIDENTIFIER {
        cbSize: size_of::<NOTIFYICONIDENTIFIER>() as u32,
        hWnd: hwnd,
        uID: uid,
        guidItem: GUID::zeroed(),
    };
    // SAFETY: `identifier` 已按 `cbSize` 完整初始化，查询失败时安全回退 `None`。
    let icon_rect = unsafe { Shell_NotifyIconGetRect(&identifier) }
        .ok()
        .and_then(|rc| screen_rect_from_ltrb(rc.left, rc.top, rc.right, rc.bottom));

    let (probe_x, probe_y) = anchor_probe_point(icon_rect, cursor_pos);
    // SAFETY: 按图标中心或光标坐标查找最近显示器以获取工作区与有效 DPI。
    let hmonitor = unsafe {
        MonitorFromPoint(
            POINT {
                x: probe_x,
                y: probe_y,
            },
            MONITOR_DEFAULTTONEAREST,
        )
    };

    let mut work_area = None;
    let scale_factor = if !hmonitor.is_invalid() {
        let mut mi = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        // SAFETY: `mi.cbSize` 已初始化，`hmonitor` 为有效显示器句柄。
        if unsafe { GetMonitorInfoW(hmonitor, &mut mi) }.as_bool() {
            work_area = screen_rect_from_ltrb(
                mi.rcWork.left,
                mi.rcWork.top,
                mi.rcWork.right,
                mi.rcWork.bottom,
            );
        }
        let mut dpi_x = 0u32;
        let mut dpi_y = 0u32;
        // SAFETY: 查询目标显示器有效 DPI，失败时回退窗口 DPI 或默认 `1.0`。
        if unsafe { GetDpiForMonitor(hmonitor, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y) }.is_ok()
            && dpi_x > 0
        {
            dpi_to_scale_factor(dpi_x)
        } else {
            let win_dpi = unsafe { GetDpiForWindow(hwnd) };
            dpi_to_scale_factor(win_dpi)
        }
    } else {
        // SAFETY: 无有效显示器句柄时回退窗口 DPI。
        let win_dpi = unsafe { GetDpiForWindow(hwnd) };
        dpi_to_scale_factor(win_dpi)
    };

    build_tray_anchor(cursor_pos, icon_rect, work_area, scale_factor)
}

/// 处理 `WM_TIMER` 超时消息：仅当票据原子切为 `FallbackToNative` 时弹出原生常规菜单。
fn handle_custom_menu_timer(hwnd: HWND, ctx: &WorkerContext, timer_id: usize) {
    // SAFETY: 定时器触发后立即销毁，确保单次触发语义。
    unsafe {
        let _ = KillTimer(Some(hwnd), timer_id);
    }
    let Some(uid) = uid_from_timer_id(timer_id) else {
        return;
    };

    enum TimerAction {
        FallbackNative {
            id: TrayId,
            cursor_override: Option<(i32, i32)>,
        },
        Rearm(u32),
        Ignore,
    }

    let action = {
        let mut state = ctx.inner.lock_state();
        let now_ms = state.now_ms();
        match state.uids.id_for(uid) {
            Some(id) => match state.instances.get_mut(&id) {
                Some(inst) => match evaluate_timer_expiration(&mut inst.claim_tracker, now_ms) {
                    TimerExpireOutcome::FallbackNative(request_id) => {
                        let cursor_override = inst
                            .pending_custom_anchor
                            .take()
                            .filter(|(pending_id, _)| *pending_id == request_id)
                            .map(|(_, anchor)| anchor.cursor_pos);
                        TimerAction::FallbackNative {
                            id,
                            cursor_override,
                        }
                    }
                    TimerExpireOutcome::Rearm(remaining_ms) => TimerAction::Rearm(remaining_ms),
                    TimerExpireOutcome::Ignore => TimerAction::Ignore,
                },
                None => TimerAction::Ignore,
            },
            None => TimerAction::Ignore,
        }
    };

    match action {
        TimerAction::FallbackNative {
            id,
            cursor_override,
        } => {
            // 主线程未在 `custom_menu_timeout_ms` 内认领自定义菜单，说明主循环已卡顿或无响应：
            // 优先弹出原生急救菜单（若未配置急救菜单则由 `select_active_menu` 自动回退常规菜单）。
            show_native_context_menu(hwnd, ctx, id, true, cursor_override);
        }
        TimerAction::Rearm(remaining_ms) => {
            // SAFETY: 按剩余截止时间重新武装单次超时定时器。
            unsafe {
                let _ = SetTimer(Some(hwnd), timer_id, remaining_ms, None);
            }
        }
        TimerAction::Ignore => {}
    }
}

/// 处理托盘图标鼠标交互消息并按需弹出自定义/原生菜单或派发事件唤醒主循环。
fn handle_tray_callback(hwnd: HWND, ctx: &WorkerContext, uid: u32, mouse_msg: u32) {
    let resolved = {
        let state = ctx.inner.lock_state();
        state.uids.id_for(uid).and_then(|id| {
            state
                .instances
                .get(&id)
                .map(|inst| (id, inst.activation_policy))
        })
    };
    let Some((id, policy)) = resolved else {
        return;
    };

    match mouse_msg {
        WM_LBUTTONUP => {
            if policy != TrayActivationPolicy::MenuOnly {
                kill_custom_menu_timer(hwnd, uid);
                let mut state = ctx.inner.lock_state();
                if let Some(inst) = state.instances.get_mut(&id) {
                    inst.claim_tracker.cancel_pending();
                    inst.pending_custom_anchor = None;
                }
            }
            let event = resolve_activation_event(id, policy, true);
            ctx.inner.push_event_and_wake(event);
            if policy == TrayActivationPolicy::MenuOnly {
                show_context_menu(hwnd, ctx, id, uid, false);
            }
        }
        WM_LBUTTONDBLCLK => {
            ctx.inner
                .push_event_and_wake(TrayEvent::DoubleClicked { id });
        }
        WM_MBUTTONUP => {
            ctx.inner
                .push_event_and_wake(TrayEvent::SecondaryActivated { id });
        }
        WM_RBUTTONUP | WM_CONTEXTMENU => {
            show_context_menu(hwnd, ctx, id, uid, true);
        }
        _ => {}
    }
}

/// 依据心跳停滞态与菜单呈现策略执行双模分流：0ms 急救/原生直弹，或签发票据请求自定义菜单。
fn show_context_menu(
    hwnd: HWND,
    ctx: &WorkerContext,
    id: TrayId,
    uid: u32,
    emit_request_when_empty: bool,
) {
    let decision = {
        let mut state = ctx.inner.lock_state();
        let now_ms = state.now_ms();
        state.instances.get_mut(&id).map(|inst| {
            let stalled = resolve_effective_stalled(
                &inst.heartbeat,
                now_ms,
                crate::heartbeat::MainLoopHeartbeat::global().snapshot(),
                crate::heartbeat::monotonic_now_ms(),
            );
            let normal_empty = inst.menu_tracker.current().is_empty();
            let rescue_empty = inst.rescue_menu_tracker.current().is_empty();
            let kind = decide_menu_dispatch(
                stalled,
                inst.menu_presentation_policy,
                true,
                normal_empty,
                rescue_empty,
            );
            if matches!(
                kind,
                TrayMenuDispatchKind::ImmediateNativeRescue
                    | TrayMenuDispatchKind::ImmediateNativeNormal
            ) {
                inst.claim_tracker.cancel_pending();
                inst.pending_custom_anchor = None;
            }
            kind
        })
    };
    let Some(kind) = decision else {
        return;
    };

    match kind {
        TrayMenuDispatchKind::Empty => {
            if emit_request_when_empty {
                ctx.inner
                    .push_event_and_wake(TrayEvent::ContextMenuRequested { id });
            }
        }
        TrayMenuDispatchKind::ImmediateNativeRescue => {
            kill_custom_menu_timer(hwnd, uid);
            show_native_context_menu(hwnd, ctx, id, true, None);
        }
        TrayMenuDispatchKind::ImmediateNativeNormal => {
            kill_custom_menu_timer(hwnd, uid);
            show_native_context_menu(hwnd, ctx, id, false, None);
        }
        TrayMenuDispatchKind::RequestCustom => {
            let anchor = capture_tray_anchor(hwnd, uid);
            let (request_id, scheduled_timeout_ms) = {
                let mut state = ctx.inner.lock_state();
                let now_ms = state.now_ms();
                let Some(inst) = state.instances.get_mut(&id) else {
                    return;
                };
                let timeout_ms = inst.custom_menu_timeout_ms;
                let request_id = inst.claim_tracker.begin_request(now_ms, timeout_ms);
                inst.pending_custom_anchor = Some((request_id, anchor));
                let request = TrayCustomMenuRequest {
                    tray_id: id,
                    request_id,
                    anchor,
                    menu: inst.menu_tracker.current().clone(),
                    theme: inst.theme,
                };
                state.custom_menu_requests.push_back(request);
                (request_id, timeout_ms)
            };
            let elapse_ms = clamp_timer_timeout_ms(scheduled_timeout_ms);
            // SAFETY: 先于 `notify_waker` 以 `uid` 启动非阻塞超时回退定时器，重复调用会覆盖重置旧定时器；
            // 若 `SetTimer` 返回 0，则立即原子退票转入 `FallbackToNative` 并直弹原生菜单。
            let timer_ok =
                unsafe { SetTimer(Some(hwnd), timer_id_for_uid(uid), elapse_ms, None) != 0 };
            if timer_ok {
                ctx.inner.notify_waker();
            } else {
                let should_fallback = {
                    let mut state = ctx.inner.lock_state();
                    if let Some(inst) = state.instances.get_mut(&id) {
                        let rejected = inst.claim_tracker.reject(request_id);
                        if rejected {
                            if inst
                                .pending_custom_anchor
                                .is_some_and(|(req, _)| req == request_id)
                            {
                                inst.pending_custom_anchor = None;
                            }
                            state
                                .custom_menu_requests
                                .retain(|req| !(req.tray_id == id && req.request_id == request_id));
                        }
                        rejected
                    } else {
                        false
                    }
                };
                if should_fallback {
                    show_native_context_menu(hwnd, ctx, id, false, Some(anchor.cursor_pos));
                }
            }
        }
    }
}

/// 构建原生 `HMENU`、应用 `uxtheme` 深浅色并弹出模态上下文菜单。
fn show_native_context_menu(
    hwnd: HWND,
    ctx: &WorkerContext,
    id: TrayId,
    force_rescue: bool,
    cursor_override: Option<(i32, i32)>,
) {
    if ctx.native_menu_active.replace(true) {
        return;
    }
    struct ActiveMenuReset<'a>(&'a Cell<bool>);
    impl Drop for ActiveMenuReset<'_> {
        fn drop(&mut self) {
            self.0.set(false);
        }
    }
    let _active_guard = ActiveMenuReset(&ctx.native_menu_active);

    // 仅短暂持有主状态锁以读取菜单快照与主题模式，随后立即释放锁。
    let snapshot = {
        let state = ctx.inner.lock_state();
        state.instances.get(&id).map(|inst| {
            let menu = if force_rescue {
                select_active_menu(
                    true,
                    inst.menu_tracker.current(),
                    inst.rescue_menu_tracker.current(),
                )
                .clone()
            } else {
                inst.menu_tracker.current().clone()
            };
            (menu, inst.theme)
        })
    };
    let Some((menu_model, theme)) = snapshot else {
        return;
    };

    if menu_model.is_empty() {
        return;
    }

    // 弹菜单前刷新深浅色原生菜单外观（失败静默降级）。
    ctx.apply_theme(theme);

    let Ok(root_menu) = (unsafe { CreatePopupMenu() }) else {
        return;
    };

    let mut cmd_table = MenuCommandTable::new();
    let mut temp_bitmaps: Vec<HBITMAP> = Vec::new();
    populate_hmenu(
        root_menu,
        &menu_model.items,
        &mut cmd_table,
        &mut temp_bitmaps,
    );

    let pt = match cursor_override {
        Some((x, y)) => POINT { x, y },
        None => {
            let mut cursor = POINT::default();
            // SAFETY: 读取当前鼠标屏幕坐标作为原生菜单弹出位置。
            unsafe {
                let _ = GetCursorPos(&mut cursor);
            }
            cursor
        }
    };
    // SAFETY: 按 KB Q135788 惯例前置窗口后弹出模态菜单，结束后投递 `WM_NULL` 复位菜单状态。
    let selected = unsafe {
        let _ = SetForegroundWindow(hwnd);
        let flags =
            (TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON | TPM_LEFTALIGN | TPM_BOTTOMALIGN).0;
        let cmd = TrackPopupMenuEx(root_menu, flags, pt.x, pt.y, hwnd, None);
        let _ = PostMessageW(Some(hwnd), WM_NULL, WPARAM(0), LPARAM(0));
        cmd
    };

    // 菜单关闭后立即释放原生菜单与全部临时位图，防止 USER/GDI 句柄泄漏。
    // SAFETY: `root_menu` 会连同挂接的子菜单一并销毁，随后逐一释放菜单项临时位图。
    unsafe {
        let _ = DestroyMenu(root_menu);
        for hbmp in temp_bitmaps {
            if !hbmp.is_invalid() {
                let _ = DeleteObject(HGDIOBJ(hbmp.0));
            }
        }
    }

    if selected.0 > 0 {
        let cmd_id = selected.0 as u32;
        if let Some(menu_id) = cmd_table.resolve(cmd_id) {
            // 先查物理分锁的急救回调表：命中时在托盘后台线程零主状态锁同步执行。
            if let Some(callback) = ctx.inner.lookup_rescue_callback(id, menu_id) {
                callback();
            } else {
                ctx.inner
                    .push_event_and_wake(TrayEvent::MenuCommand { id, menu_id });
            }
        }
    }
}

/// 递归将声明式 [`TrayMenuNode`] 列表写入原生 Win32 `HMENU`。
fn populate_hmenu(
    hmenu: HMENU,
    nodes: &[TrayMenuNode],
    cmd_table: &mut MenuCommandTable,
    temp_bitmaps: &mut Vec<HBITMAP>,
) {
    for (index, node) in nodes.iter().enumerate() {
        let pos = index as u32;
        match node {
            TrayMenuNode::Separator => {
                let mii = MENUITEMINFOW {
                    cbSize: size_of::<MENUITEMINFOW>() as u32,
                    fMask: MIIM_FTYPE,
                    fType: MFT_SEPARATOR,
                    ..Default::default()
                };
                // SAFETY: `hmenu` 为有效弹出菜单，`mii` 已按 `cbSize` 完整初始化。
                unsafe {
                    let _ = InsertMenuItemW(hmenu, pos, true, &mii);
                }
            }
            TrayMenuNode::Action {
                id,
                label,
                enabled,
                shortcut_hint,
                icon,
            } => {
                let cmd_id = cmd_table.allocate(*id);
                let text = format_menu_label(label, shortcut_hint.as_deref());
                insert_leaf_menu_item(
                    hmenu,
                    pos,
                    cmd_id,
                    &text,
                    *enabled,
                    false,
                    false,
                    icon.as_ref(),
                    temp_bitmaps,
                );
            }
            TrayMenuNode::CheckItem {
                id,
                label,
                enabled,
                checked,
                shortcut_hint,
                icon,
            } => {
                let cmd_id = cmd_table.allocate(*id);
                let text = format_menu_label(label, shortcut_hint.as_deref());
                insert_leaf_menu_item(
                    hmenu,
                    pos,
                    cmd_id,
                    &text,
                    *enabled,
                    *checked,
                    false,
                    icon.as_ref(),
                    temp_bitmaps,
                );
            }
            TrayMenuNode::RadioItem {
                id,
                label,
                enabled,
                checked,
                shortcut_hint,
                icon,
                ..
            } => {
                let cmd_id = cmd_table.allocate(*id);
                let text = format_menu_label(label, shortcut_hint.as_deref());
                insert_leaf_menu_item(
                    hmenu,
                    pos,
                    cmd_id,
                    &text,
                    *enabled,
                    *checked,
                    true,
                    icon.as_ref(),
                    temp_bitmaps,
                );
            }
            TrayMenuNode::Submenu {
                label,
                enabled,
                icon,
                children,
                ..
            } => {
                let Ok(sub_hmenu) = (unsafe { CreatePopupMenu() }) else {
                    continue;
                };
                populate_hmenu(sub_hmenu, children, cmd_table, temp_bitmaps);

                let mut wide_label = encode_wide_null(label);
                let mut f_mask = MIIM_FTYPE | MIIM_STATE | MIIM_STRING | MIIM_SUBMENU;
                let f_state = if *enabled { MFS_ENABLED } else { MFS_GRAYED };
                let mut hbmp_item = HBITMAP::default();
                if let Some(hbmp) = create_menu_icon_bitmap(icon.as_ref()) {
                    f_mask |= MIIM_BITMAP;
                    hbmp_item = hbmp;
                    temp_bitmaps.push(hbmp);
                }

                let mii = MENUITEMINFOW {
                    cbSize: size_of::<MENUITEMINFOW>() as u32,
                    fMask: f_mask,
                    fType: MFT_STRING,
                    fState: f_state,
                    hSubMenu: sub_hmenu,
                    dwTypeData: PWSTR(wide_label.as_mut_ptr()),
                    hbmpItem: hbmp_item,
                    ..Default::default()
                };
                // SAFETY: `sub_hmenu` 挂接成功后将随父 `hmenu` 的 `DestroyMenu` 递归销毁；失败时主动销毁防泄漏。
                let inserted = unsafe { InsertMenuItemW(hmenu, pos, true, &mii) };
                if inserted.is_err() {
                    unsafe {
                        let _ = DestroyMenu(sub_hmenu);
                    }
                }
            }
        }
    }
}

/// 向原生 `HMENU` 插入单个叶节点条目（Action / CheckItem / RadioItem）。
#[expect(
    clippy::too_many_arguments,
    reason = "centralizes Win32 MENUITEMINFOW construction for leaf menu items"
)]
fn insert_leaf_menu_item(
    hmenu: HMENU,
    pos: u32,
    cmd_id: u32,
    text: &str,
    enabled: bool,
    checked: bool,
    is_radio: bool,
    icon: Option<&TrayMenuIcon>,
    temp_bitmaps: &mut Vec<HBITMAP>,
) {
    let mut wide_label = encode_wide_null(text);
    let mut f_mask = MIIM_FTYPE | MIIM_STATE | MIIM_ID | MIIM_STRING;
    let f_type = if is_radio {
        MFT_STRING | MFT_RADIOCHECK
    } else {
        MFT_STRING
    };
    let enabled_state = if enabled { MFS_ENABLED } else { MFS_GRAYED };
    let checked_state = if checked { MFS_CHECKED } else { MFS_UNCHECKED };
    let f_state = enabled_state | checked_state;

    let mut hbmp_item = HBITMAP::default();
    if let Some(hbmp) = create_menu_icon_bitmap(icon) {
        f_mask |= MIIM_BITMAP;
        hbmp_item = hbmp;
        temp_bitmaps.push(hbmp);
    }

    let mii = MENUITEMINFOW {
        cbSize: size_of::<MENUITEMINFOW>() as u32,
        fMask: f_mask,
        fType: f_type,
        fState: f_state,
        wID: cmd_id,
        dwTypeData: PWSTR(wide_label.as_mut_ptr()),
        hbmpItem: hbmp_item,
        ..Default::default()
    };
    // SAFETY: `wide_label` 与 `mii` 在调用期间有效，`hbmp_item` 由 `temp_bitmaps` 延后统一释放。
    unsafe {
        let _ = InsertMenuItemW(hmenu, pos, true, &mii);
    }
}

/// 将可选菜单项图标转换为 32-bit 预乘 BGRA 顶向下 `HBITMAP`。
fn create_menu_icon_bitmap(icon: Option<&TrayMenuIcon>) -> Option<HBITMAP> {
    let TrayMenuIcon::Rgba(frame) = icon? else {
        return None;
    };
    if !frame.is_valid() {
        return None;
    }
    let premul_bgra = rgba_to_premultiplied_bgra(&frame.rgba);
    create_bgra_dib_bitmap(frame.width, frame.height, &premul_bgra)
}

/// 根据图标来源创建或回退加载原生 `HICON`。
fn resolve_tray_icon(source: &TrayIconSource) -> OwnedIcon {
    if let TrayIconSource::Rgba { frames, .. } = source {
        let target_px = query_system_small_icon_px();
        if let Some(frame) = select_best_frame(frames, target_px) {
            if let Some(hicon) = create_hicon_from_rgba_frame(frame) {
                return OwnedIcon {
                    handle: hicon,
                    owned: true,
                };
            }
        }
    }
    load_default_app_icon()
}

/// 读取当前系统托盘小图标推荐像素边长（`SM_CXSMICON`），失败时回退 16px。
fn query_system_small_icon_px() -> u32 {
    // SAFETY: `GetSystemMetrics` 为无副作用系统指标查询。
    let metric = unsafe { GetSystemMetrics(SM_CXSMICON) };
    u32::try_from(metric)
        .ok()
        .filter(|&px| px > 0)
        .unwrap_or(FALLBACK_SMALL_ICON_PX)
}

/// 创建 32-bit BGRA 顶向下 DIB 位图（调用方负责通过 `DeleteObject` 释放）。
fn create_bgra_dib_bitmap(width: u32, height: u32, bgra: &[u8]) -> Option<HBITMAP> {
    let expected_len = (width as usize)
        .checked_mul(height as usize)?
        .checked_mul(4)?;
    if width == 0 || height == 0 || bgra.len() != expected_len {
        return None;
    }
    let width_i32 = i32::try_from(width).ok()?;
    let height_i32 = i32::try_from(height).ok()?;

    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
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
    let hbm =
        unsafe { CreateDIBSection(None, &info, DIB_RGB_COLORS, &mut bits_ptr, None, 0) }.ok()?;
    if hbm.is_invalid() || bits_ptr.is_null() {
        if !hbm.is_invalid() {
            // SAFETY: 释放无效指针对应的临时 GDI 位图防止泄漏。
            unsafe {
                let _ = DeleteObject(HGDIOBJ(hbm.0));
            }
        }
        return None;
    }

    // SAFETY: `CreateDIBSection` 已按 `expected_len` 字节分配连续可写像素缓冲。
    let dst = unsafe { core::slice::from_raw_parts_mut(bits_ptr.cast::<u8>(), expected_len) };
    dst.copy_from_slice(bgra);
    Some(hbm)
}

/// 将单帧 RGBA8 像素数据转换为原生 `HICON`（函数内部即时释放两个临时 `HBITMAP`）。
fn create_hicon_from_rgba_frame(frame: &TrayRgbaFrame) -> Option<HICON> {
    if !frame.is_valid() {
        return None;
    }
    let width_i32 = i32::try_from(frame.width).ok()?;
    let height_i32 = i32::try_from(frame.height).ok()?;
    let bgra = rgba_to_bgra(&frame.rgba);
    let hbm_color = create_bgra_dib_bitmap(frame.width, frame.height, &bgra)?;

    // 创建 1bpp 单色掩码位图（全 0 表示透明度由 32-bit 彩色位图的 Alpha 通道控制）。
    // SAFETY: `width_i32` 与 `height_i32` 为正整数。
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
    // SAFETY: `icon_info` 持有两个有效临时位图；`CreateIconIndirect` 复制像素后立即销毁临时位图。
    let hicon = unsafe { CreateIconIndirect(&icon_info) }.ok();
    unsafe {
        let _ = DeleteObject(HGDIOBJ(hbm_mask.0));
        let _ = DeleteObject(HGDIOBJ(hbm_color.0));
    }

    hicon.filter(|icon| !icon.is_invalid())
}

/// 加载当前可执行文件内嵌小图标，失败时回退系统默认 `IDI_APPLICATION`。
fn load_default_app_icon() -> OwnedIcon {
    let mut path_buf = vec![0u16; 1024];
    // SAFETY: 查询当前进程可执行文件完整路径，并从索引 0 提取首个小图标。
    let len = unsafe { GetModuleFileNameW(None, &mut path_buf) } as usize;
    if len > 0 && len < path_buf.len() {
        path_buf[len] = 0;
        let mut small_icon = HICON::default();
        let extracted =
            unsafe { ExtractIconExW(PCWSTR(path_buf.as_ptr()), 0, None, Some(&mut small_icon), 1) };
        if extracted > 0 && !small_icon.is_invalid() {
            return OwnedIcon {
                handle: small_icon,
                owned: true,
            };
        }
    }

    // SAFETY: 加载系统共享默认应用图标，不转移所有权（无需 `DestroyIcon`）。
    let fallback = unsafe { LoadIconW(None, IDI_APPLICATION) }.unwrap_or_default();
    OwnedIcon {
        handle: fallback,
        owned: false,
    }
}

/// 向系统托盘注册或重挂单个托盘实例（`NIM_ADD`）。
fn add_or_reattach_icon(hwnd: HWND, ctx: &WorkerContext, snap: &TrayVisualSnapshot) -> bool {
    let new_icon = resolve_tray_icon(&snap.icon);
    let mut nid = NOTIFYICONDATAW {
        cbSize: size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hwnd,
        uID: snap.uid,
        uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP | NIF_STATE,
        uCallbackMessage: WM_TRAY_CALLBACK,
        hIcon: new_icon.handle,
        dwStateMask: NIS_HIDDEN,
        dwState: if is_tray_hidden(snap.visible, snap.status) {
            NIS_HIDDEN
        } else {
            NOTIFY_ICON_STATE(0)
        },
        ..Default::default()
    };
    write_wide_truncated(&snap.tooltip, &mut nid.szTip);

    // SAFETY: `nid` 完整初始化且 `hwnd` 属于当前后台消息线程。
    let ok = unsafe { Shell_NotifyIconW(NIM_ADD, &nid) }.as_bool();
    let old_entry = ctx
        .live_icons
        .borrow_mut()
        .insert(snap.id, (snap.uid, new_icon));
    if let Some((_, old_icon)) = old_entry {
        old_icon.destroy();
    }
    ok
}

/// 替换已有托盘实例的原生图标句柄（先 `NIM_MODIFY` 再销毁旧图标，防止 Shell 引用悬空句柄）。
fn replace_tray_icon(hwnd: HWND, ctx: &WorkerContext, snap: &TrayVisualSnapshot) {
    let new_icon = resolve_tray_icon(&snap.icon);
    let nid = NOTIFYICONDATAW {
        cbSize: size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hwnd,
        uID: snap.uid,
        uFlags: NIF_ICON,
        hIcon: new_icon.handle,
        ..Default::default()
    };
    // SAFETY: 新 `HICON` 在调用期间及之后由 `ctx.live_icons` 持有直至下一次替换或注销。
    unsafe {
        let _ = Shell_NotifyIconW(NIM_MODIFY, &nid);
    }
    let old_entry = ctx
        .live_icons
        .borrow_mut()
        .insert(snap.id, (snap.uid, new_icon));
    if let Some((_, old_icon)) = old_entry {
        old_icon.destroy();
    }
}

/// 更新指定托盘实例的悬停提示文案（`NIM_MODIFY` + `NIF_TIP`）。
fn modify_tray_tooltip(hwnd: HWND, uid: u32, tooltip: &str) {
    let mut nid = NOTIFYICONDATAW {
        cbSize: size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hwnd,
        uID: uid,
        uFlags: NIF_TIP,
        ..Default::default()
    };
    write_wide_truncated(tooltip, &mut nid.szTip);
    // SAFETY: `nid` 完整初始化且 `szTip` 已以 `\0` 终止。
    unsafe {
        let _ = Shell_NotifyIconW(NIM_MODIFY, &nid);
    }
}

/// 更新指定托盘实例的隐藏/显示状态（`NIM_MODIFY` + `NIF_STATE`）。
fn modify_tray_state(hwnd: HWND, uid: u32, visible: bool, status: TrayStatus) {
    let nid = NOTIFYICONDATAW {
        cbSize: size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hwnd,
        uID: uid,
        uFlags: NIF_STATE,
        dwStateMask: NIS_HIDDEN,
        dwState: if is_tray_hidden(visible, status) {
            NIS_HIDDEN
        } else {
            NOTIFY_ICON_STATE(0)
        },
        ..Default::default()
    };
    // SAFETY: `nid` 完整初始化。
    unsafe {
        let _ = Shell_NotifyIconW(NIM_MODIFY, &nid);
    }
}

/// 通过指定托盘实例弹出系统托盘气泡通知（`NIM_MODIFY` + `NIF_INFO`）。
fn show_balloon_notification(
    hwnd: HWND,
    uid: u32,
    title: &str,
    body: &str,
    severity: TrayNotificationSeverity,
) {
    let info_flags = match severity {
        TrayNotificationSeverity::Info => NIIF_INFO,
        TrayNotificationSeverity::Warning => NIIF_WARNING,
        TrayNotificationSeverity::Error => NIIF_ERROR,
    };
    let mut nid = NOTIFYICONDATAW {
        cbSize: size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hwnd,
        uID: uid,
        uFlags: NIF_INFO,
        dwInfoFlags: info_flags,
        ..Default::default()
    };
    write_wide_truncated(title, &mut nid.szInfoTitle);
    write_wide_truncated(body, &mut nid.szInfo);
    // SAFETY: `nid` 完整初始化且标题/正文均以 `\0` 终止。
    unsafe {
        let _ = Shell_NotifyIconW(NIM_MODIFY, &nid);
    }
}

/// 注销单个托盘实例并释放其关联的原生 `HICON` 与自定义菜单定时器。
fn remove_tray_icon(hwnd: HWND, ctx: &WorkerContext, id: TrayId, uid: u32) {
    kill_custom_menu_timer(hwnd, uid);
    let nid = NOTIFYICONDATAW {
        cbSize: size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hwnd,
        uID: uid,
        ..Default::default()
    };
    // SAFETY: 先从通知区域移除图标，再销毁对应的 `HICON` 句柄。
    unsafe {
        let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
    }
    if let Some((_, old_icon)) = ctx.live_icons.borrow_mut().remove(&id) {
        old_icon.destroy();
    }
}

/// 清理当前后端实例残留的全部托盘图标与原生 `HICON` 句柄。
fn cleanup_all_icons(hwnd: HWND, ctx: &WorkerContext) {
    let entries: Vec<(u32, OwnedIcon)> = ctx
        .live_icons
        .borrow_mut()
        .drain()
        .map(|(_, entry)| entry)
        .collect();
    for (uid, icon) in entries {
        kill_custom_menu_timer(hwnd, uid);
        let nid = NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: hwnd,
            uID: uid,
            ..Default::default()
        };
        // SAFETY: 退出阶段逐一执行 `NIM_DELETE` 并销毁独占 `HICON`。
        unsafe {
            let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
        }
        icon.destroy();
    }
}

#[cfg(test)]
mod tests {
    use super::{
        INITIAL_TRAY_UID, MenuCommandTable, PreferredAppMode, TIMER_EARLY_TOLERANCE_MS,
        TimerExpireOutcome, TrayUidRegistry, anchor_probe_point, build_tray_anchor,
        clamp_timer_timeout_ms, dpi_to_scale_factor, evaluate_timer_expiration, format_menu_label,
        is_tray_hidden, rgba_to_bgra, rgba_to_premultiplied_bgra, screen_rect_from_ltrb,
        theme_mode_to_preferred_app_mode, timer_id_for_uid, uid_from_timer_id,
        write_wide_truncated,
    };
    use crate::ScreenRect;
    use crate::tray::{
        TrayId, TrayMenuClaimState, TrayMenuClaimTracker, TrayMenuId, TrayMenuModel, TrayMenuNode,
        TrayStatus, TrayThemeMode,
    };

    #[test]
    fn rgba_to_bgra_swaps_red_and_blue_and_ignores_trailing_bytes() {
        let rgba = [0x10, 0x20, 0x30, 0xFF, 0xAA, 0xBB, 0xCC, 0x40, 0x99];
        let bgra = rgba_to_bgra(&rgba);
        assert_eq!(bgra, vec![0x30, 0x20, 0x10, 0xFF, 0xCC, 0xBB, 0xAA, 0x40]);
    }

    #[test]
    fn rgba_to_premultiplied_bgra_scales_rgb_channels_by_alpha() {
        // 像素 0: 完全透明 -> RGB 归零；
        // 像素 1: 完全不透明 -> RGB 原值保留并转为 BGRA；
        // 像素 2: 半透明 (alpha=128) -> 按 (c * 128 + 127) / 255 四舍五入预乘。
        let rgba = [
            0xFF, 0x80, 0x40, 0x00, // transparent
            0x12, 0x34, 0x56, 0xFF, // opaque
            0xFF, 0x80, 0x00, 0x80, // half-transparent
        ];
        let premul = rgba_to_premultiplied_bgra(&rgba);
        assert_eq!(
            premul,
            vec![
                0x00, 0x00, 0x00, 0x00, // transparent
                0x56, 0x34, 0x12, 0xFF, // opaque
                0x00, 0x40, 0x80, 0x80, // half-transparent
            ]
        );
    }

    #[test]
    fn format_menu_label_appends_tab_shortcut_only_when_non_empty() {
        assert_eq!(format_menu_label("Open", None), "Open");
        assert_eq!(format_menu_label("Open", Some("")), "Open");
        assert_eq!(format_menu_label("Open", Some("   ")), "Open");
        assert_eq!(
            format_menu_label("Show Window", Some("Ctrl+Shift+U")),
            "Show Window\tCtrl+Shift+U"
        );
        assert_eq!(
            format_menu_label("Quit", Some("  Ctrl+Q  ")),
            "Quit\tCtrl+Q"
        );
    }

    #[test]
    fn menu_command_table_maps_flat_and_nested_items_skipping_separators_and_submenus() {
        let model = TrayMenuModel::new(vec![
            TrayMenuNode::action(0, "Show"),
            TrayMenuNode::check_item(2, "Auto Sync", true),
            TrayMenuNode::separator(),
            TrayMenuNode::submenu(
                10,
                "Theme",
                vec![
                    TrayMenuNode::radio_item(11, "System", "theme", true),
                    TrayMenuNode::radio_item(12, "Dark", "theme", false),
                    TrayMenuNode::submenu(
                        20,
                        "Advanced",
                        vec![TrayMenuNode::action(21, "Reset Layout").with_enabled(false)],
                    ),
                ],
            ),
            TrayMenuNode::action(99, "Quit"),
        ]);

        let table = MenuCommandTable::from_model(&model);
        // 0 保留给取消菜单，所有可执行节点从 1 起连续递增且支持 TrayMenuId(0)。
        assert_eq!(table.resolve(0), None);
        assert_eq!(table.resolve(1), Some(TrayMenuId(0)));
        assert_eq!(table.resolve(2), Some(TrayMenuId(2)));
        assert_eq!(table.resolve(3), Some(TrayMenuId(11)));
        assert_eq!(table.resolve(4), Some(TrayMenuId(12)));
        assert_eq!(table.resolve(5), Some(TrayMenuId(21)));
        assert_eq!(table.resolve(6), Some(TrayMenuId(99)));
        assert_eq!(table.resolve(7), None);
    }

    #[test]
    fn theme_mode_maps_to_expected_preferred_app_mode_ordinals() {
        assert_eq!(
            theme_mode_to_preferred_app_mode(TrayThemeMode::System) as i32,
            1
        );
        assert_eq!(
            theme_mode_to_preferred_app_mode(TrayThemeMode::Dark),
            PreferredAppMode::ForceDark
        );
        assert_eq!(
            theme_mode_to_preferred_app_mode(TrayThemeMode::Dark) as i32,
            2
        );
        assert_eq!(
            theme_mode_to_preferred_app_mode(TrayThemeMode::Light),
            PreferredAppMode::ForceLight
        );
        assert_eq!(
            theme_mode_to_preferred_app_mode(TrayThemeMode::Light) as i32,
            3
        );
        assert_eq!(
            theme_mode_to_preferred_app_mode(TrayThemeMode::HighContrast),
            PreferredAppMode::AllowDark
        );
        assert_eq!(
            theme_mode_to_preferred_app_mode(TrayThemeMode::HighContrast) as i32,
            1
        );
    }

    #[test]
    fn uid_registry_maintains_unique_bidirectional_multi_instance_mapping() {
        let mut reg = TrayUidRegistry::new();
        let id_a = TrayId(1);
        let id_b = TrayId(2);
        let id_c = TrayId(3);

        let uid_a = reg.register(id_a);
        let uid_b = reg.register(id_b);
        assert_eq!(uid_a, INITIAL_TRAY_UID);
        assert_eq!(uid_b, INITIAL_TRAY_UID + 1);
        // 重复注册同一 TrayId 幂等返回原 uID。
        assert_eq!(reg.register(id_a), uid_a);

        assert_eq!(reg.uid_for(id_a), Some(uid_a));
        assert_eq!(reg.id_for(uid_a), Some(id_a));
        assert_eq!(reg.uid_for(id_b), Some(uid_b));
        assert_eq!(reg.id_for(uid_b), Some(id_b));

        assert_eq!(reg.unregister(id_a), Some(uid_a));
        assert_eq!(reg.uid_for(id_a), None);
        assert_eq!(reg.id_for(uid_a), None);
        assert_eq!(reg.unregister(id_a), None);

        // 注销旧实例后新实例继续单调递增分配唯一 uID。
        let uid_c = reg.register(id_c);
        assert_eq!(uid_c, INITIAL_TRAY_UID + 2);
        assert_eq!(reg.id_for(uid_c), Some(id_c));
    }

    #[test]
    fn tray_hidden_and_wide_truncation_preserve_invariants() {
        assert!(!is_tray_hidden(true, TrayStatus::Active));
        assert!(!is_tray_hidden(true, TrayStatus::NeedsAttention));
        assert!(is_tray_hidden(true, TrayStatus::Passive));
        assert!(is_tray_hidden(false, TrayStatus::Active));

        let mut buf = [0xFFFFu16; 5];
        write_wide_truncated("UnboundUI", &mut buf);
        assert_eq!(buf[4], 0);
        assert_eq!(String::from_utf16_lossy(&buf[..4]), "Unbo");
    }

    #[test]
    fn timer_id_mapping_and_timeout_clamping_handle_boundaries() {
        assert_eq!(
            timer_id_for_uid(INITIAL_TRAY_UID),
            INITIAL_TRAY_UID as usize
        );
        assert_eq!(uid_from_timer_id(0), None);
        assert_eq!(
            uid_from_timer_id(timer_id_for_uid(INITIAL_TRAY_UID)),
            Some(INITIAL_TRAY_UID)
        );
        assert_eq!(uid_from_timer_id(u32::MAX as usize), Some(u32::MAX));
        #[cfg(target_pointer_width = "64")]
        assert_eq!(uid_from_timer_id((u32::MAX as usize) + 1), None);

        assert_eq!(clamp_timer_timeout_ms(0), 1);
        assert_eq!(clamp_timer_timeout_ms(200), 200);
        assert_eq!(clamp_timer_timeout_ms(u64::MAX), u32::MAX);
    }

    #[test]
    fn anchor_helpers_build_geometry_and_fallback_safely() {
        assert_eq!(
            screen_rect_from_ltrb(100, 200, 132, 224),
            Some(ScreenRect::new(100, 200, 32, 24))
        );
        assert_eq!(screen_rect_from_ltrb(100, 200, 100, 224), None);
        assert_eq!(screen_rect_from_ltrb(120, 200, 100, 224), None);

        let icon = ScreenRect::new(1800, 1040, 24, 40);
        let work = ScreenRect::new(0, 0, 1920, 1040);
        assert_eq!(anchor_probe_point(Some(icon), (10, 20)), (1812, 1060));
        assert_eq!(anchor_probe_point(None, (10, 20)), (10, 20));
        assert_eq!(
            anchor_probe_point(Some(ScreenRect::new(50, 50, 0, 24)), (10, 20)),
            (10, 20)
        );

        assert!((dpi_to_scale_factor(0) - 1.0).abs() < f32::EPSILON);
        assert!((dpi_to_scale_factor(96) - 1.0).abs() < f32::EPSILON);
        assert!((dpi_to_scale_factor(144) - 1.5).abs() < f32::EPSILON);

        let anchor = build_tray_anchor((1815, 1055), Some(icon), Some(work), 1.5);
        assert_eq!(anchor.cursor_pos, (1815, 1055));
        assert_eq!(anchor.icon_rect, Some(icon));
        assert_eq!(anchor.work_area, Some(work));
        assert!((anchor.scale_factor - 1.5).abs() < f32::EPSILON);

        // 非法空矩形与非正/NaN 缩放因子应安全回退。
        let fallback = build_tray_anchor(
            (300, 400),
            Some(ScreenRect::new(0, 0, 0, 0)),
            Some(ScreenRect::new(0, 0, 100, 0)),
            f32::NAN,
        );
        assert_eq!(fallback.cursor_pos, (300, 400));
        assert_eq!(fallback.icon_rect, None);
        assert_eq!(fallback.work_area, None);
        assert!((fallback.scale_factor - 1.0).abs() < f32::EPSILON);
    }

    #[test]
    fn timer_expiration_transitions_atomically_and_guards_against_stale_fires() {
        let mut tracker = TrayMenuClaimTracker::new();
        assert_eq!(
            evaluate_timer_expiration(&mut tracker, 1_000),
            TimerExpireOutcome::Ignore
        );

        // 尚未到截止时间且超出提前宽限窗口时，要求按剩余时间重新武装定时器。
        let req1 = tracker.begin_request(1_000, 200);
        assert_eq!(
            evaluate_timer_expiration(&mut tracker, 1_050),
            TimerExpireOutcome::Rearm(150)
        );
        assert_eq!(tracker.pending_request_id(), Some(req1));

        // 落在 OS 定时器提前宽限窗口内时，原子转为 FallbackToNative。
        assert_eq!(
            evaluate_timer_expiration(&mut tracker, 1_200 - TIMER_EARLY_TOLERANCE_MS),
            TimerExpireOutcome::FallbackNative(req1)
        );
        assert_eq!(tracker.state(), TrayMenuClaimState::FallbackToNative(req1));

        // 重复触发定时回调时幂等忽略，绝不二次回退。
        assert_eq!(
            evaluate_timer_expiration(&mut tracker, 1_300),
            TimerExpireOutcome::Ignore
        );

        // 已被宿主认领的票据即使定时器延迟到达也必须忽略。
        let req2 = tracker.begin_request(2_000, 200);
        assert!(tracker.claim(req2));
        assert_eq!(
            evaluate_timer_expiration(&mut tracker, 2_500),
            TimerExpireOutcome::Ignore
        );
        assert_eq!(tracker.state(), TrayMenuClaimState::ClaimedByCustom(req2));
    }

    static LIVE_WIN32_TRAY_TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    #[test]
    fn win32_tray_live_healthy_custom_vs_unresponsive_native_rescue() {
        let _guard = LIVE_WIN32_TRAY_TEST_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        use super::*;
        use ::windows::Win32::UI::WindowsAndMessaging::{
            EndMenu, FindWindowW, GWL_EXSTYLE, GetMenuItemCount, GetMenuStringW, GetWindowLongW,
            MF_BYPOSITION, SendMessageW, WM_KEYDOWN, WM_KEYUP, WS_EX_NOACTIVATE,
        };
        use std::sync::atomic::AtomicBool;
        use std::time::{Duration, Instant};

        const MN_GETHMENU: u32 = 0x01E1;
        const VK_DOWN: usize = 0x28;
        const VK_RETURN: usize = 0x0D;

        let backend = Win32TrayBackend::new();
        let normal_menu = TrayMenuModel::new(vec![
            TrayMenuNode::action(TrayMenuId::new(1), "Normal Open"),
            TrayMenuNode::action(TrayMenuId::new(2), "Normal Quit"),
        ]);
        let rescue_menu = TrayMenuModel::new(vec![
            TrayMenuNode::action(TrayMenuId::new(901), "Rescue Export Dump"),
            TrayMenuNode::action(TrayMenuId::new(902), "Rescue Force Quit"),
        ]);
        let config = TrayConfig::new("Win32 Live Tray Test")
            .with_menu(normal_menu)
            .with_rescue_menu(rescue_menu)
            .with_menu_presentation_policy(TrayMenuPresentationPolicy::CustomWithNativeFallback)
            .with_custom_menu_timeout_ms(120)
            .with_heartbeat_timeout_ms(3_000);

        let id = backend
            .create(config)
            .expect("Win32TrayBackend::create should succeed");
        let rescue_fired = Arc::new(AtomicBool::new(false));
        let rescue_flag = Arc::clone(&rescue_fired);
        assert!(backend.register_rescue_callback(
            id,
            TrayMenuId::new(901),
            Arc::new(move || {
                rescue_flag.store(true, Ordering::SeqCst);
            }),
        ));

        let (hwnd_raw, uid) = {
            let state = backend.inner.lock_state();
            let uid = state.uids.uid_for(id).expect("uid should be allocated");
            let worker = backend
                .worker
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let hwnd_raw = worker.as_ref().expect("worker should be running").hwnd;
            (hwnd_raw, uid)
        };
        let hwnd = HWND(hwnd_raw as *mut c_void);

        // 1. 验证隐藏托盘消息窗绝未设置 WS_EX_NOACTIVATE
        let ex_style = unsafe { GetWindowLongW(hwnd, GWL_EXSTYLE) } as u32;
        assert_eq!(
            ex_style & WS_EX_NOACTIVATE.0,
            0,
            "tray message window must not have WS_EX_NOACTIVATE, got ex_style=0x{ex_style:08x}"
        );

        // 2. 健康空闲态（MainLoopHeartbeat 处于 IdleSleep）即使心跳阈值设极小，仍应走自定义菜单请求
        crate::heartbeat::MainLoopHeartbeat::global()
            .set_phase(crate::heartbeat::MainLoopPhase::IdleSleep);
        assert!(backend.set_heartbeat_timeout_ms(id, 50));
        assert!(backend.report_heartbeat(id));
        std::thread::sleep(Duration::from_millis(80));
        assert!(
            !backend.is_heartbeat_stalled(id),
            "IdleSleep must never be misclassified as stalled"
        );
        unsafe {
            let _ = PostMessageW(
                Some(hwnd),
                WM_TRAY_CALLBACK,
                WPARAM(uid as usize),
                LPARAM(WM_RBUTTONUP as isize),
            );
        }
        let deadline = Instant::now() + Duration::from_secs(2);
        let req = loop {
            let reqs = backend.drain_custom_menu_requests();
            if let Some(r) = reqs.into_iter().next() {
                break r;
            }
            assert!(
                Instant::now() < deadline,
                "healthy idle tray right-click should emit custom menu request"
            );
            std::thread::sleep(Duration::from_millis(5));
        };
        assert!(
            backend.claim_custom_menu(id, req.request_id),
            "healthy main thread should claim custom menu request before timeout"
        );

        let wait_native_popup = |timeout: Duration| -> Option<(HWND, i32, String)> {
            let end = Instant::now() + timeout;
            while Instant::now() < end {
                let menu_hwnd = unsafe { FindWindowW(w!("#32768"), PCWSTR::null()) }.ok();
                if let Some(mh) = menu_hwnd {
                    let hmenu_raw =
                        unsafe { SendMessageW(mh, MN_GETHMENU, Some(WPARAM(0)), Some(LPARAM(0))) }
                            .0;
                    if hmenu_raw != 0 {
                        let hmenu = HMENU(hmenu_raw as *mut c_void);
                        let count = unsafe { GetMenuItemCount(Some(hmenu)) };
                        let mut buf = [0u16; 128];
                        let len = unsafe { GetMenuStringW(hmenu, 0, Some(&mut buf), MF_BYPOSITION) }
                            as usize;
                        let first_label = String::from_utf16_lossy(&buf[..len]);
                        return Some((mh, count, first_label));
                    }
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            None
        };

        // 3. 主线程未响应场景 A（超时回退：< 3s 卡顿，未认领自定义菜单票据 -> 120ms 后自动弹出原生急救菜单）
        assert!(backend.set_heartbeat_timeout_ms(id, 3_000));
        unsafe {
            let _ = PostMessageW(
                Some(hwnd),
                WM_TRAY_CALLBACK,
                WPARAM(uid as usize),
                LPARAM(WM_RBUTTONUP as isize),
            );
        }
        let (menu_hwnd, count, first_label) = wait_native_popup(Duration::from_secs(2))
            .expect("unclaimed custom menu timeout must open real Win32 native popup (#32768)");
        assert_eq!(
            count, 2,
            "timeout fallback must show rescue menu with 2 items"
        );
        assert!(
            first_label.contains("Rescue Export Dump"),
            "timeout fallback must display RESCUE menu, got first item: {first_label:?}"
        );
        unsafe {
            let _ = PostMessageW(Some(menu_hwnd), WM_KEYDOWN, WPARAM(VK_DOWN), LPARAM(0));
            let _ = PostMessageW(Some(menu_hwnd), WM_KEYUP, WPARAM(VK_DOWN), LPARAM(0));
            let _ = PostMessageW(Some(menu_hwnd), WM_KEYDOWN, WPARAM(VK_RETURN), LPARAM(0));
            let _ = PostMessageW(Some(menu_hwnd), WM_KEYUP, WPARAM(VK_RETURN), LPARAM(0));
        }
        let cb_deadline = Instant::now() + Duration::from_secs(2);
        while !rescue_fired.load(Ordering::SeqCst) && Instant::now() < cb_deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        if !rescue_fired.load(Ordering::SeqCst) {
            unsafe {
                let _ = EndMenu();
            }
        }
        assert!(
            rescue_fired.load(Ordering::SeqCst),
            "selecting item in timeout-fallback native rescue menu must invoke zero-lock rescue callback"
        );
        let _ = backend.drain_custom_menu_requests();

        // 4. 主线程未响应场景 B（心跳已停滞 >= 3s：右键必须 0ms 直弹原生急救菜单且不签发自定义请求）
        rescue_fired.store(false, Ordering::SeqCst);
        assert!(backend.set_heartbeat_stalled_override(id, Some(true)));
        assert!(backend.is_heartbeat_stalled(id));
        unsafe {
            let _ = PostMessageW(
                Some(hwnd),
                WM_TRAY_CALLBACK,
                WPARAM(uid as usize),
                LPARAM(WM_RBUTTONUP as isize),
            );
        }
        let (menu_hwnd2, count2, first_label2) = wait_native_popup(Duration::from_secs(2))
            .expect("stalled tray right-click must immediately open real Win32 native rescue menu");
        assert_eq!(count2, 2);
        assert!(
            first_label2.contains("Rescue Export Dump"),
            "stalled immediate fallback must display RESCUE menu, got: {first_label2:?}"
        );
        assert!(
            backend.drain_custom_menu_requests().is_empty(),
            "stalled immediate fallback must NOT enqueue custom menu requests"
        );
        unsafe {
            let _ = PostMessageW(Some(menu_hwnd2), WM_KEYDOWN, WPARAM(VK_DOWN), LPARAM(0));
            let _ = PostMessageW(Some(menu_hwnd2), WM_KEYUP, WPARAM(VK_DOWN), LPARAM(0));
            let _ = PostMessageW(Some(menu_hwnd2), WM_KEYDOWN, WPARAM(VK_RETURN), LPARAM(0));
            let _ = PostMessageW(Some(menu_hwnd2), WM_KEYUP, WPARAM(VK_RETURN), LPARAM(0));
        }
        let cb_deadline2 = Instant::now() + Duration::from_secs(2);
        while !rescue_fired.load(Ordering::SeqCst) && Instant::now() < cb_deadline2 {
            std::thread::sleep(Duration::from_millis(10));
        }
        if !rescue_fired.load(Ordering::SeqCst) {
            unsafe {
                let _ = EndMenu();
            }
        }
        assert!(
            rescue_fired.load(Ordering::SeqCst),
            "selecting item in stalled immediate native rescue menu must invoke zero-lock rescue callback"
        );

        assert!(backend.destroy(id));
    }

    #[test]
    fn win32_tray_live_with_frozen_foreground_window_and_heartbeat_recovery() {
        let _guard = LIVE_WIN32_TRAY_TEST_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        use super::*;
        use ::windows::Win32::UI::WindowsAndMessaging::{
            CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, EndMenu, FindWindowW,
            GetMenuItemCount, GetMenuStringW, MF_BYPOSITION, PM_REMOVE, PeekMessageW,
            RegisterClassW, SW_SHOW, SendMessageW, SetForegroundWindow, ShowWindow,
            TranslateMessage, WM_KEYDOWN, WM_KEYUP, WNDCLASSW, WS_EX_APPWINDOW,
            WS_OVERLAPPEDWINDOW, WS_VISIBLE,
        };
        use std::sync::atomic::AtomicBool;
        use std::sync::mpsc;
        use std::time::{Duration, Instant};

        const MN_GETHMENU: u32 = 0x01E1;
        const VK_DOWN: usize = 0x28;
        const VK_RETURN: usize = 0x0D;

        unsafe extern "system" fn dummy_ui_wndproc(
            hwnd: HWND,
            msg: u32,
            wparam: WPARAM,
            lparam: LPARAM,
        ) -> LRESULT {
            crate::crash_guard::guard_ffi_callback(
                "dummy_ui_wndproc",
                || format!("hwnd=0x{:X} msg=0x{msg:04X}", hwnd.0 as usize),
                || {
                    // SAFETY: 测试用模拟主窗口过程，直接透传至默认窗口过程。
                    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
                },
                || LRESULT(0),
            )
        }

        // 1. 在独立线程上创建一个真实的可见前景窗口，模拟主 UI 线程在未响应时彻底停止泵消息
        let (ready_tx, ready_rx) = mpsc::channel::<isize>();
        let (unfreeze_tx, unfreeze_rx) = mpsc::channel::<()>();
        let ui_thread = std::thread::spawn(move || {
            let class_name = w!("UnboundTrayFrozenMainWindowTest");
            let wc = WNDCLASSW {
                lpfnWndProc: Some(dummy_ui_wndproc),
                lpszClassName: class_name,
                ..Default::default()
            };
            unsafe {
                let _ = RegisterClassW(&wc);
            }
            let ui_hwnd = unsafe {
                CreateWindowExW(
                    WS_EX_APPWINDOW,
                    class_name,
                    w!("Simulated Frozen Main Window"),
                    WS_OVERLAPPEDWINDOW | WS_VISIBLE,
                    80,
                    80,
                    320,
                    200,
                    None,
                    None,
                    None,
                    None,
                )
            }
            .expect("simulated main window creation should succeed");
            unsafe {
                let _ = ShowWindow(ui_hwnd, SW_SHOW);
                let _ = SetForegroundWindow(ui_hwnd);
                let mut msg = MSG::default();
                while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            }
            let _ = ready_tx.send(ui_hwnd.0 as isize);
            // 真实卡死：阻塞等待解除信号，期间完全不泵任何 Win32 消息！
            let _ = unfreeze_rx.recv();
            unsafe {
                let _ = DestroyWindow(ui_hwnd);
            }
        });

        let _ui_hwnd_raw = ready_rx
            .recv_timeout(Duration::from_secs(5))
            .expect("simulated foreground main window should become ready");

        let backend = Win32TrayBackend::new();
        let normal_menu = TrayMenuModel::new(vec![TrayMenuNode::action(
            TrayMenuId::new(10),
            "Healthy Open",
        )]);
        let rescue_menu = TrayMenuModel::new(vec![
            TrayMenuNode::action(TrayMenuId::new(910), "Rescue Frozen App"),
            TrayMenuNode::action(TrayMenuId::new(911), "Force Kill App"),
        ]);
        let config = TrayConfig::new("Frozen Foreground Tray Test")
            .with_menu(normal_menu)
            .with_rescue_menu(rescue_menu)
            .with_menu_presentation_policy(TrayMenuPresentationPolicy::CustomWithNativeFallback)
            .with_custom_menu_timeout_ms(120)
            .with_heartbeat_timeout_ms(100);

        let id = backend
            .create(config)
            .expect("Win32TrayBackend::create should succeed");
        let rescue_fired = Arc::new(AtomicBool::new(false));
        let rescue_flag = Arc::clone(&rescue_fired);
        assert!(backend.register_rescue_callback(
            id,
            TrayMenuId::new(910),
            Arc::new(move || {
                rescue_flag.store(true, Ordering::SeqCst);
            }),
        ));

        let (hwnd_raw, uid) = {
            let state = backend.inner.lock_state();
            let uid = state.uids.uid_for(id).expect("uid should be allocated");
            let worker = backend
                .worker
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let hwnd_raw = worker.as_ref().expect("worker should be running").hwnd;
            (hwnd_raw, uid)
        };
        let hwnd = HWND(hwnd_raw as *mut c_void);

        let wait_native_popup = |timeout: Duration| -> Option<(HWND, i32, String)> {
            let end = Instant::now() + timeout;
            while Instant::now() < end {
                let menu_hwnd = unsafe { FindWindowW(w!("#32768"), PCWSTR::null()) }.ok();
                if let Some(mh) = menu_hwnd {
                    let hmenu_raw =
                        unsafe { SendMessageW(mh, MN_GETHMENU, Some(WPARAM(0)), Some(LPARAM(0))) }
                            .0;
                    if hmenu_raw != 0 {
                        let hmenu = HMENU(hmenu_raw as *mut c_void);
                        let count = unsafe { GetMenuItemCount(Some(hmenu)) };
                        let mut buf = [0u16; 128];
                        let len = unsafe { GetMenuStringW(hmenu, 0, Some(&mut buf), MF_BYPOSITION) }
                            as usize;
                        let first_label = String::from_utf16_lossy(&buf[..len]);
                        return Some((mh, count, first_label));
                    }
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            None
        };

        // 2. 通过真实的 MainLoopHeartbeat::global() 进入 EventDispatch 并超过 100ms 阈值（不使用 override）
        crate::heartbeat::MainLoopHeartbeat::global()
            .set_phase(crate::heartbeat::MainLoopPhase::EventDispatch);
        std::thread::sleep(Duration::from_millis(140));
        assert!(
            backend.is_heartbeat_stalled(id),
            "EventDispatch exceeding heartbeat_timeout_ms must be detected as stalled"
        );

        // 3. 在同进程前景窗口真实卡死的情况下右键托盘：必须立即弹出原生急救菜单且零死锁执行急救回调
        unsafe {
            let _ = PostMessageW(
                Some(hwnd),
                WM_TRAY_CALLBACK,
                WPARAM(uid as usize),
                LPARAM(WM_RBUTTONUP as isize),
            );
        }
        let (menu_hwnd, count, first_label) = wait_native_popup(Duration::from_secs(2))
            .expect("native rescue popup must appear even while foreground UI window is frozen");
        assert_eq!(count, 2);
        assert!(
            first_label.contains("Rescue Frozen App"),
            "expected rescue menu under real EventDispatch hang, got: {first_label:?}"
        );
        assert!(
            backend.drain_custom_menu_requests().is_empty(),
            "stalled EventDispatch must bypass custom menu request completely"
        );
        // 给 Win32 原生 #32768 弹出菜单短暂就绪时间，并在等待窗口内周期性重试方向键+回车，
        // 避免高负载 Windows CI Runner 上首次 PostMessage 早于 TrackPopupMenuEx 模态泵就绪被丢弃。
        std::thread::sleep(Duration::from_millis(30));
        let cb_deadline = Instant::now() + Duration::from_secs(3);
        let mut last_send = Instant::now() - Duration::from_secs(1);
        while !rescue_fired.load(Ordering::SeqCst) && Instant::now() < cb_deadline {
            if last_send.elapsed() >= Duration::from_millis(200) {
                unsafe {
                    let _ = PostMessageW(Some(menu_hwnd), WM_KEYDOWN, WPARAM(VK_DOWN), LPARAM(0));
                    let _ = PostMessageW(Some(menu_hwnd), WM_KEYUP, WPARAM(VK_DOWN), LPARAM(0));
                    std::thread::sleep(Duration::from_millis(20));
                    let _ = PostMessageW(Some(menu_hwnd), WM_KEYDOWN, WPARAM(VK_RETURN), LPARAM(0));
                    let _ = PostMessageW(Some(menu_hwnd), WM_KEYUP, WPARAM(VK_RETURN), LPARAM(0));
                }
                last_send = Instant::now();
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        if !rescue_fired.load(Ordering::SeqCst) {
            unsafe {
                let _ = EndMenu();
            }
        }
        assert!(
            rescue_fired.load(Ordering::SeqCst),
            "rescue callback must execute while foreground UI window is still frozen"
        );

        // 4. 恢复健康：主循环切回 IdleSleep，再次右键必须恢复走自定义 Fluent UI 菜单
        crate::heartbeat::MainLoopHeartbeat::global()
            .set_phase(crate::heartbeat::MainLoopPhase::IdleSleep);
        assert!(
            !backend.is_heartbeat_stalled(id),
            "returning to IdleSleep must immediately clear stalled state"
        );
        unsafe {
            let _ = PostMessageW(
                Some(hwnd),
                WM_TRAY_CALLBACK,
                WPARAM(uid as usize),
                LPARAM(WM_RBUTTONUP as isize),
            );
        }
        let req_deadline = Instant::now() + Duration::from_secs(2);
        let req = loop {
            if let Some(r) = backend.drain_custom_menu_requests().into_iter().next() {
                break r;
            }
            assert!(
                Instant::now() < req_deadline,
                "after recovery to IdleSleep, tray right-click must resume emitting custom menu requests"
            );
            std::thread::sleep(Duration::from_millis(5));
        };
        assert!(
            backend.claim_custom_menu(id, req.request_id),
            "recovered main thread must be able to claim custom menu request"
        );

        let _ = unfreeze_tx.send(());
        let _ = ui_thread.join();
        assert!(backend.destroy(id));
    }
}
