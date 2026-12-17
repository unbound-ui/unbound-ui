//! 全局低级指针追踪器、DPI 感知光标重定位与物理按键看门狗。
//!
//! 本模块拆分为**纯逻辑策略层**（完整支持无头单元测试）与**原生平台适配层**（Windows 走
//! `WH_MOUSE_LL` / `SetCursorPos` / `GetAsyncKeyState`，非 Windows 提供干净降级桩）：
//!
//! * [`PointerWrapFilter`]：滤除 `LLMHF_INJECTED` 软件注入包与穿屏在飞旧包，仅输出纯硬件位移增量；
//! * [`GlobalPointerTracker`]：封装穿屏滤除状态机与低级鼠标钩子生命周期；
//! * [`set_cursor_pos_physical`] / [`set_cursor_pos_logical`]：基于 [`MonitorBounds::scale_factor`] 的
//!   跨显示器 DPI 感知物理像素光标重定位；
//! * [`is_key_physical_down`] / [`KeyHoldWatchdog`]：独立于 UI 脏帧的 `50ms` 物理按键状态轮询与失焦自愈。

#![forbid(unsafe_op_in_unsafe_fn)]

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use crate::floating::MonitorBounds;

/// Win32 `MSLLHOOKSTRUCT.flags` 注入事件标志位（`LLMHF_INJECTED`）。
pub const WIN32_LLMHF_INJECTED: u32 = 0x0000_0001;

/// 默认穿屏目标到达判定的物理像素容差（兼容 DPI 舍入与高回报率微小漂移）。
pub const DEFAULT_WRAP_TOLERANCE_PX: i32 = 2;

/// 默认在飞旧包最大丢弃次数，超过后自动重新校准以防极端情况下状态机卡死。
pub const DEFAULT_MAX_STALE_PACKETS: u32 = 8;

/// 物理按键按住看门狗的默认轮询周期（`50ms`，独立于 UI 脏帧驱动）。
pub const DEFAULT_KEY_HOLD_WATCHDOG_INTERVAL: Duration = Duration::from_millis(50);

/// 低级指针原始采样包（屏幕物理像素坐标）。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct RawPointerSample {
    /// 屏幕物理像素 X 坐标。
    pub x: i32,
    /// 屏幕物理像素 Y 坐标。
    pub y: i32,
    /// 是否由软件注入（对应 Win32 `MSLLHOOKSTRUCT.flags & LLMHF_INJECTED != 0`）。
    pub injected: bool,
}

impl RawPointerSample {
    /// 构造硬件原始指针采样。
    #[must_use]
    pub const fn hardware(x: i32, y: i32) -> Self {
        Self {
            x,
            y,
            injected: false,
        }
    }

    /// 构造软件注入指针采样（如 `SetCursorPos` 触发的回环消息）。
    #[must_use]
    pub const fn injected(x: i32, y: i32) -> Self {
        Self {
            x,
            y,
            injected: true,
        }
    }

    /// 从 Win32 `MSLLHOOKSTRUCT` 坐标与标志位构造原始采样。
    #[must_use]
    pub const fn from_win32_ll(x: i32, y: i32, flags: u32) -> Self {
        Self {
            x,
            y,
            injected: (flags & WIN32_LLMHF_INJECTED) != 0,
        }
    }
}

/// 经过穿屏与注入包滤除后的纯物理像素位移增量。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct PointerDelta {
    /// 物理像素水平增量。
    pub dx: i32,
    /// 物理像素垂直增量。
    pub dy: i32,
}

impl PointerDelta {
    /// 构造位移增量。
    #[must_use]
    pub const fn new(dx: i32, dy: i32) -> Self {
        Self { dx, dy }
    }

    /// 增量是否为零。
    #[must_use]
    pub const fn is_zero(self) -> bool {
        self.dx == 0 && self.dy == 0
    }
}

/// 纯逻辑穿屏滤除状态机。
///
/// 在无限拖拽或边缘穿屏场景中，调用 `SetCursorPos` 会向系统输入流注入一次巨幅坐标跳变，
/// 且在重定位完成前仍可能有若干硬件旧包滞留在消息队列中。本状态机通过 `pending_wrap` 与
/// `wrap_origin` 精确吞掉软件注入包和在飞旧包，仅向业务层发射干净的纯硬件位移 `(dx, dy)`。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PointerWrapFilter {
    last_pos: Option<(i32, i32)>,
    pending_wrap: Option<(i32, i32)>,
    wrap_origin: Option<(i32, i32)>,
    wrap_tolerance_px: i32,
    max_stale_packets: u32,
    stale_packets_dropped: u32,
}

impl Default for PointerWrapFilter {
    fn default() -> Self {
        Self::new()
    }
}

impl PointerWrapFilter {
    /// 创建默认配置的穿屏滤除状态机。
    #[must_use]
    pub const fn new() -> Self {
        Self {
            last_pos: None,
            pending_wrap: None,
            wrap_origin: None,
            wrap_tolerance_px: DEFAULT_WRAP_TOLERANCE_PX,
            max_stale_packets: DEFAULT_MAX_STALE_PACKETS,
            stale_packets_dropped: 0,
        }
    }

    /// 自定义穿屏目标到达容差（物理像素，负值将钳制为 `0`）。
    #[must_use]
    pub const fn with_tolerance(mut self, tolerance_px: i32) -> Self {
        self.wrap_tolerance_px = if tolerance_px < 0 { 0 } else { tolerance_px };
        self
    }

    /// 自定义在飞旧包最大丢弃次数（至少为 `1`）。
    #[must_use]
    pub const fn with_max_stale_packets(mut self, max_packets: u32) -> Self {
        self.max_stale_packets = if max_packets == 0 { 1 } else { max_packets };
        self
    }

    /// 重置全部追踪基准与挂起的穿屏状态。
    pub fn reset(&mut self) {
        self.last_pos = None;
        self.pending_wrap = None;
        self.wrap_origin = None;
        self.stale_packets_dropped = 0;
    }

    /// 显式设定当前锚点物理坐标（不产生增量）。
    pub fn set_anchor(&mut self, x: i32, y: i32) {
        self.last_pos = Some((x, y));
    }

    /// 返回最近一次已确认的物理坐标基准。
    #[must_use]
    pub const fn last_pos(&self) -> Option<(i32, i32)> {
        self.last_pos
    }

    /// 返回当前等待同步的穿屏目标物理坐标。
    #[must_use]
    pub const fn pending_wrap(&self) -> Option<(i32, i32)> {
        self.pending_wrap
    }

    /// 返回发起穿屏前的源物理坐标。
    #[must_use]
    pub const fn wrap_origin(&self) -> Option<(i32, i32)> {
        self.wrap_origin
    }

    /// 返回当前穿屏周期已丢弃的在飞旧包计数。
    #[must_use]
    pub const fn stale_packets_dropped(&self) -> u32 {
        self.stale_packets_dropped
    }

    /// 登记即将执行的一次穿屏重定位（从 `(origin_x, origin_y)` 跳转至 `(target_x, target_y)`）。
    pub fn begin_wrap(&mut self, origin_x: i32, origin_y: i32, target_x: i32, target_y: i32) {
        self.wrap_origin = Some((origin_x, origin_y));
        self.pending_wrap = Some((target_x, target_y));
        self.stale_packets_dropped = 0;
    }

    /// 取消挂起的穿屏状态（例如底层 `SetCursorPos` 调用失败时回滚）。
    pub fn cancel_wrap(&mut self) {
        self.pending_wrap = None;
        self.wrap_origin = None;
        self.stale_packets_dropped = 0;
    }

    /// 投喂一帧原始低级指针采样，返回滤除穿屏跳变与注入包后的纯硬件增量。
    pub fn feed(&mut self, sample: RawPointerSample) -> Option<PointerDelta> {
        let pos = (sample.x, sample.y);

        // 1. 严格忽略软件注入包；若恰好命中挂起穿屏目标，则顺势完成基准校准并清除挂起态。
        if sample.injected {
            if let Some(target) = self.pending_wrap {
                if self.within_tolerance(pos, target) {
                    self.last_pos = Some(pos);
                    self.pending_wrap = None;
                    self.wrap_origin = None;
                    self.stale_packets_dropped = 0;
                }
            }
            return None;
        }

        // 2. 若正处于穿屏等待窗口，滤除在飞旧包并识别目标到达。
        if let Some(target) = self.pending_wrap {
            if self.within_tolerance(pos, target) {
                self.last_pos = Some(pos);
                self.pending_wrap = None;
                self.wrap_origin = None;
                self.stale_packets_dropped = 0;
                return None;
            }

            if let Some(origin) = self.wrap_origin {
                let dist_to_origin = manhattan_distance_i64(pos, origin);
                let dist_to_target = manhattan_distance_i64(pos, target);
                if dist_to_origin <= dist_to_target {
                    self.stale_packets_dropped = self.stale_packets_dropped.saturating_add(1);
                    if self.stale_packets_dropped > self.max_stale_packets {
                        // 超出容忍上限：视为底层重定位丢失，以当前坐标自愈重锚。
                        self.last_pos = Some(pos);
                        self.pending_wrap = None;
                        self.wrap_origin = None;
                        self.stale_packets_dropped = 0;
                    }
                    return None;
                }
            }

            // 当前硬件包已明确位于新目标附近（穿屏后紧接高速位移越过容差圈），
            // 直接以 `target` 为起点计算纯增量，避免整屏跳变或首帧吞位移。
            self.pending_wrap = None;
            self.wrap_origin = None;
            self.stale_packets_dropped = 0;
            self.last_pos = Some(pos);
            let delta = PointerDelta::new(
                sample.x.saturating_sub(target.0),
                sample.y.saturating_sub(target.1),
            );
            return (!delta.is_zero()).then_some(delta);
        }

        // 3. 常规硬件位移增量计算。
        let Some((lx, ly)) = self.last_pos else {
            self.last_pos = Some(pos);
            return None;
        };
        self.last_pos = Some(pos);
        let delta = PointerDelta::new(sample.x.saturating_sub(lx), sample.y.saturating_sub(ly));
        (!delta.is_zero()).then_some(delta)
    }

    #[inline]
    fn within_tolerance(&self, a: (i32, i32), b: (i32, i32)) -> bool {
        let dx = (i64::from(a.0) - i64::from(b.0)).abs();
        let dy = (i64::from(a.1) - i64::from(b.1)).abs();
        let tol = i64::from(self.wrap_tolerance_px);
        dx <= tol && dy <= tol
    }
}

#[inline]
fn manhattan_distance_i64(a: (i32, i32), b: (i32, i32)) -> i64 {
    (i64::from(a.0) - i64::from(b.0)).abs() + (i64::from(a.1) - i64::from(b.1)).abs()
}

/// 将全局逻辑像素坐标按目标显示器的 `scale_factor` 换算为物理像素坐标。
///
/// 与 [`MonitorBounds::logical_monitor_edges`] 保持互逆一致：非有限或非正缩放因子安全回退至 `1.0`。
#[must_use]
pub fn logical_to_physical_cursor_pos(
    logical_x: f32,
    logical_y: f32,
    monitor: &MonitorBounds,
) -> (i32, i32) {
    let scale = sanitize_scale_factor(monitor.scale_factor);
    let px = round_clamped_i32(f64::from(logical_x) * scale);
    let py = round_clamped_i32(f64::from(logical_y) * scale);
    (px, py)
}

/// 将相对指定显示器左上角的局部逻辑像素坐标换算为全局物理像素坐标。
#[must_use]
pub fn monitor_local_logical_to_physical(
    local_x: f32,
    local_y: f32,
    monitor: &MonitorBounds,
) -> (i32, i32) {
    let scale = sanitize_scale_factor(monitor.scale_factor);
    let ox = f64::from(monitor.monitor_rect.x);
    let oy = f64::from(monitor.monitor_rect.y);
    let px = round_clamped_i32(ox + f64::from(local_x) * scale);
    let py = round_clamped_i32(oy + f64::from(local_y) * scale);
    (px, py)
}

#[inline]
fn sanitize_scale_factor(scale_factor: f64) -> f64 {
    if scale_factor.is_finite() && scale_factor > 0.0 {
        scale_factor
    } else {
        1.0
    }
}

#[inline]
fn round_clamped_i32(value: f64) -> i32 {
    if !value.is_finite() {
        return 0;
    }
    let rounded = value.round();
    if rounded <= f64::from(i32::MIN) {
        i32::MIN
    } else if rounded >= f64::from(i32::MAX) {
        i32::MAX
    } else {
        rounded as i32
    }
}

/// 将操作系统光标重定位到指定屏幕物理像素坐标 `(x, y)`。
///
/// Windows 后端直接调用 Win32 `SetCursorPos`；非 Windows 平台安全降级并返回 `false`。
#[must_use]
pub fn set_cursor_pos_physical(x: i32, y: i32) -> bool {
    #[cfg(windows)]
    {
        use windows::Win32::UI::WindowsAndMessaging::SetCursorPos;
        // SAFETY: `SetCursorPos` 仅接收纯值坐标，无指针悬空或内存安全风险。
        unsafe { SetCursorPos(x, y) }.is_ok()
    }
    #[cfg(not(windows))]
    {
        let _ = (x, y);
        false
    }
}

/// 基于显示器 [`MonitorBounds::scale_factor`] 将全局逻辑坐标换算为物理像素并重定位光标。
#[must_use]
pub fn set_cursor_pos_logical(logical_x: f32, logical_y: f32, monitor: &MonitorBounds) -> bool {
    let (px, py) = logical_to_physical_cursor_pos(logical_x, logical_y, monitor);
    set_cursor_pos_physical(px, py)
}

#[cfg(windows)]
mod win32_hook {
    use std::sync::{Mutex, OnceLock};

    use windows::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
    use windows::Win32::UI::WindowsAndMessaging::{
        CallNextHookEx, HHOOK, LLMHF_INJECTED, MSLLHOOKSTRUCT, SetWindowsHookExW,
        UnhookWindowsHookEx, WH_MOUSE_LL, WM_MOUSEMOVE,
    };

    use super::{PointerDelta, PointerWrapFilter, RawPointerSample};

    /// 低级钩子共享状态（通过 `try_lock` 访问，确保系统鼠标回调永不阻塞死锁）。
    struct SharedHookState {
        filter: PointerWrapFilter,
        deltas: Vec<PointerDelta>,
        active_refs: usize,
        hook_raw: usize,
    }

    impl SharedHookState {
        const fn new() -> Self {
            Self {
                filter: PointerWrapFilter::new(),
                deltas: Vec::new(),
                active_refs: 0,
                hook_raw: 0,
            }
        }
    }

    static SHARED: OnceLock<Mutex<SharedHookState>> = OnceLock::new();

    fn shared() -> &'static Mutex<SharedHookState> {
        SHARED.get_or_init(|| Mutex::new(SharedHookState::new()))
    }

    unsafe extern "system" fn low_level_mouse_proc(
        code: i32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        crate::crash_guard::guard_ffi_callback(
            "low_level_mouse_proc",
            || format!("code={code} wparam=0x{:X}", wparam.0),
            || {
                if code >= 0 && wparam.0 as u32 == WM_MOUSEMOVE && lparam.0 != 0 {
                    // SAFETY: 当 `code >= 0` 且消息为 `WM_MOUSEMOVE` 时，Win32 保证 `lparam` 指向有效的 `MSLLHOOKSTRUCT`。
                    let info = unsafe { *(lparam.0 as *const MSLLHOOKSTRUCT) };
                    let sample = RawPointerSample {
                        x: info.pt.x,
                        y: info.pt.y,
                        injected: (info.flags & LLMHF_INJECTED) != 0,
                    };
                    if let Ok(mut guard) = shared().try_lock() {
                        if let Some(delta) = guard.filter.feed(sample) {
                            guard.deltas.push(delta);
                        }
                    }
                }
                // SAFETY: 透传给钩子链中的下一个处理程序，符合 Win32 `WH_MOUSE_LL` 规范。
                unsafe { CallNextHookEx(None, code, wparam, lparam) }
            },
            || LRESULT(0),
        )
    }

    pub fn install() -> bool {
        let Ok(mut guard) = shared().lock() else {
            return false;
        };
        if guard.hook_raw != 0 {
            guard.active_refs = guard.active_refs.saturating_add(1);
            return true;
        }
        // SAFETY: `WH_MOUSE_LL` 允许传入 `None` 作为模块句柄且线程 ID 为 `0`，回调为静态 `extern "system"` 函数。
        let Ok(hook) =
            (unsafe { SetWindowsHookExW(WH_MOUSE_LL, Some(low_level_mouse_proc), None, 0) })
        else {
            return false;
        };
        guard.hook_raw = hook.0 as usize;
        guard.active_refs = 1;
        true
    }

    pub fn uninstall() {
        let Ok(mut guard) = shared().lock() else {
            return;
        };
        if guard.active_refs == 0 {
            return;
        }
        guard.active_refs -= 1;
        if guard.active_refs == 0 && guard.hook_raw != 0 {
            let raw = guard.hook_raw;
            guard.hook_raw = 0;
            guard.filter.reset();
            guard.deltas.clear();
            let hook = HHOOK(raw as *mut core::ffi::c_void);
            // SAFETY: `hook` 由此前 `SetWindowsHookExW` 成功返回且仅在此处卸载一次。
            let _ = unsafe { UnhookWindowsHookEx(hook) };
        }
    }

    pub fn begin_wrap(origin_x: i32, origin_y: i32, target_x: i32, target_y: i32) {
        if let Ok(mut guard) = shared().lock() {
            guard
                .filter
                .begin_wrap(origin_x, origin_y, target_x, target_y);
        }
    }

    pub fn cancel_wrap() {
        if let Ok(mut guard) = shared().lock() {
            guard.filter.cancel_wrap();
        }
    }

    pub fn drain_deltas(out: &mut Vec<PointerDelta>) {
        if let Ok(mut guard) = shared().lock() {
            out.append(&mut guard.deltas);
        }
    }
}

/// 全局低级指针追踪器。
///
/// 结合 [`PointerWrapFilter`] 与平台低级指针钩子（Windows 下为 `WH_MOUSE_LL`，非 Windows 提供
/// 干净降级桩），支持无头采样注入、DPI 感知穿屏重定位以及增量批量排空。
#[derive(Debug)]
pub struct GlobalPointerTracker {
    filter: PointerWrapFilter,
    pending_deltas: Vec<PointerDelta>,
    hook_installed: bool,
}

impl Default for GlobalPointerTracker {
    fn default() -> Self {
        Self::new()
    }
}

impl GlobalPointerTracker {
    /// 创建新的全局低级指针追踪器（默认不自动安装系统钩子）。
    #[must_use]
    pub fn new() -> Self {
        Self {
            filter: PointerWrapFilter::new(),
            pending_deltas: Vec::new(),
            hook_installed: false,
        }
    }

    /// 使用自定义 [`PointerWrapFilter`] 配置创建追踪器。
    #[must_use]
    pub fn with_filter(filter: PointerWrapFilter) -> Self {
        Self {
            filter,
            pending_deltas: Vec::new(),
            hook_installed: false,
        }
    }

    /// 安装底层系统鼠标钩子（Windows 启用 `WH_MOUSE_LL`；非 Windows 降级返回 `false`）。
    #[allow(clippy::needless_bool)]
    pub fn install_system_hook(&mut self) -> bool {
        if self.hook_installed {
            return true;
        }
        #[cfg(windows)]
        {
            let installed = win32_hook::install();
            self.hook_installed = installed;
            installed
        }
        #[cfg(not(windows))]
        {
            false
        }
    }

    /// 卸载底层系统鼠标钩子。
    pub fn uninstall_system_hook(&mut self) {
        if !self.hook_installed {
            return;
        }
        #[cfg(windows)]
        {
            win32_hook::uninstall();
        }
        self.hook_installed = false;
    }

    /// 当前是否已安装系统级低级鼠标钩子。
    #[must_use]
    pub const fn is_hook_installed(&self) -> bool {
        self.hook_installed
    }

    /// 只读借用内部穿屏滤除状态机。
    #[must_use]
    pub const fn filter(&self) -> &PointerWrapFilter {
        &self.filter
    }

    /// 可变借用内部穿屏滤除状态机。
    pub fn filter_mut(&mut self) -> &mut PointerWrapFilter {
        &mut self.filter
    }

    /// 向追踪器投喂一帧原始指针采样；若产生有效纯增量则同步记入缓冲区并返回。
    pub fn feed_sample(&mut self, sample: RawPointerSample) -> Option<PointerDelta> {
        let delta = self.filter.feed(sample)?;
        self.pending_deltas.push(delta);
        Some(delta)
    }

    /// 发起物理像素穿屏重定位：先登记穿屏状态机，再调用 [`set_cursor_pos_physical`]。
    ///
    /// 若系统光标重定位失败，将自动回滚穿屏挂起状态并返回 `false`。
    pub fn request_wrap_physical(
        &mut self,
        origin_x: i32,
        origin_y: i32,
        target_x: i32,
        target_y: i32,
    ) -> bool {
        self.filter
            .begin_wrap(origin_x, origin_y, target_x, target_y);
        #[cfg(windows)]
        if self.hook_installed {
            win32_hook::begin_wrap(origin_x, origin_y, target_x, target_y);
        }
        if set_cursor_pos_physical(target_x, target_y) {
            true
        } else {
            self.filter.cancel_wrap();
            #[cfg(windows)]
            if self.hook_installed {
                win32_hook::cancel_wrap();
            }
            false
        }
    }

    /// 基于显示器 [`MonitorBounds`] 发起逻辑坐标穿屏重定位。
    pub fn request_wrap_logical(
        &mut self,
        origin_x: i32,
        origin_y: i32,
        logical_x: f32,
        logical_y: f32,
        monitor: &MonitorBounds,
    ) -> bool {
        let (target_x, target_y) = logical_to_physical_cursor_pos(logical_x, logical_y, monitor);
        self.request_wrap_physical(origin_x, origin_y, target_x, target_y)
    }

    /// 排空自上次调用以来累积的全部纯硬件位移增量。
    pub fn drain_deltas(&mut self) -> Vec<PointerDelta> {
        #[cfg(windows)]
        if self.hook_installed {
            win32_hook::drain_deltas(&mut self.pending_deltas);
        }
        core::mem::take(&mut self.pending_deltas)
    }
}

impl Drop for GlobalPointerTracker {
    fn drop(&mut self) {
        self.uninstall_system_hook();
    }
}

/// 跨平台物理按键标识（用于实时硬件态查询与看门狗监控）。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum PhysicalKey {
    /// 鼠标左键（`VK_LBUTTON`）。
    MouseLeft,
    /// 鼠标右键（`VK_RBUTTON`）。
    MouseRight,
    /// 鼠标中键（`VK_MBUTTON`）。
    MouseMiddle,
    /// 鼠标侧键 X1（`VK_XBUTTON1`）。
    MouseX1,
    /// 鼠标侧键 X2（`VK_XBUTTON2`）。
    MouseX2,
    /// 任意 Shift 键（`VK_SHIFT`）。
    Shift,
    /// 左 Shift 键（`VK_LSHIFT`）。
    LeftShift,
    /// 右 Shift 键（`VK_RSHIFT`）。
    RightShift,
    /// 任意 Control 键（`VK_CONTROL`）。
    Control,
    /// 左 Control 键（`VK_LCONTROL`）。
    LeftControl,
    /// 右 Control 键（`VK_RCONTROL`）。
    RightControl,
    /// 任意 Alt 键（`VK_MENU`）。
    Alt,
    /// 左 Alt 键（`VK_LMENU`）。
    LeftAlt,
    /// 右 Alt 键（`VK_RMENU`）。
    RightAlt,
    /// 任意系统 Super/Win 键（`VK_LWIN` 或 `VK_RWIN`）。
    Super,
    /// 左系统 Super/Win 键（`VK_LWIN`）。
    LeftSuper,
    /// 右系统 Super/Win 键（`VK_RWIN`）。
    RightSuper,
    /// 空格键（`VK_SPACE`）。
    Space,
    /// Esc 键（`VK_ESCAPE`）。
    Escape,
    /// Tab 键（`VK_TAB`）。
    Tab,
    /// Enter 键（`VK_RETURN`）。
    Enter,
    /// 自定义 Win32 虚拟键码（`VK_*`）。
    VirtualKey(u16),
}

impl PhysicalKey {
    /// 映射为 Win32 虚拟键码（`VK_*`）。
    #[must_use]
    pub const fn to_win32_vk(self) -> u16 {
        match self {
            Self::MouseLeft => 0x01,
            Self::MouseRight => 0x02,
            Self::MouseMiddle => 0x04,
            Self::MouseX1 => 0x05,
            Self::MouseX2 => 0x06,
            Self::Shift => 0x10,
            Self::LeftShift => 0xA0,
            Self::RightShift => 0xA1,
            Self::Control => 0x11,
            Self::LeftControl => 0xA2,
            Self::RightControl => 0xA3,
            Self::Alt => 0x12,
            Self::LeftAlt => 0xA4,
            Self::RightAlt => 0xA5,
            Self::Super | Self::LeftSuper => 0x5B,
            Self::RightSuper => 0x5C,
            Self::Space => 0x20,
            Self::Escape => 0x1B,
            Self::Tab => 0x09,
            Self::Enter => 0x0D,
            Self::VirtualKey(vk) => vk,
        }
    }
}

/// 实时查询指定物理按键当前是否处于硬件按下状态。
///
/// Windows 后端调用 Win32 `GetAsyncKeyState` 检测最高位 `0x8000`；
/// 非 Windows 平台无法安全进行全局无焦点物理轮询，返回 `None`。
#[must_use]
pub fn is_key_physical_down(key: PhysicalKey) -> Option<bool> {
    #[cfg(windows)]
    {
        use windows::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState;
        let query = |vk: u16| -> bool {
            // SAFETY: `GetAsyncKeyState` 为纯只读系统状态查询，接受任意 `i32` 键码且无内存安全风险。
            let state = unsafe { GetAsyncKeyState(i32::from(vk)) };
            ((state as u16) & 0x8000) != 0
        };
        let down = match key {
            PhysicalKey::Super => query(0x5B) || query(0x5C),
            other => query(other.to_win32_vk()),
        };
        Some(down)
    }
    #[cfg(not(windows))]
    {
        let _ = key;
        None
    }
}

/// 看门狗触发物理按键自动释放的原因。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum KeyReleaseReason {
    /// 周期性硬件探测发现按键在操作系统层面已经松开。
    PhysicalKeyUp,
    /// 宿主窗口失去前台焦点，强制释放以防止拖拽或临时工具态卡死。
    WindowFocusLost,
}

/// 独立于 UI 脏帧的物理按键按住看门狗（默认 `50ms` 轮询间隔）。
///
/// 同时提供两套使用方式：
///
/// * **确定性轮询模式**：调用 [`Self::poll`] 或 [`Self::poll_with_probe`]，适合无头测试与自定义时钟循环；
/// * **独立后台线程模式**：调用 [`Self::spawn_thread`] 启动脱离 UI 脏帧的 `50ms` 后台线程，
///   在检测到物理按键松开或窗口失焦时立即触发释放回调。
#[derive(Clone, Debug)]
pub struct KeyHoldWatchdog {
    interval: Duration,
    held_keys: Vec<PhysicalKey>,
    last_poll: Option<Instant>,
    window_focused: bool,
}

impl Default for KeyHoldWatchdog {
    fn default() -> Self {
        Self::new()
    }
}

impl KeyHoldWatchdog {
    /// 创建默认 `50ms` 轮询周期的看门狗实例。
    #[must_use]
    pub fn new() -> Self {
        Self::with_interval(DEFAULT_KEY_HOLD_WATCHDOG_INTERVAL)
    }

    /// 创建指定轮询周期的看门狗实例（零时长将钳制为 `1ms` 以避免忙等）。
    #[must_use]
    pub fn with_interval(interval: Duration) -> Self {
        let clamped = if interval.is_zero() {
            Duration::from_millis(1)
        } else {
            interval
        };
        Self {
            interval: clamped,
            held_keys: Vec::new(),
            last_poll: None,
            window_focused: true,
        }
    }

    /// 返回当前配置的轮询周期。
    #[must_use]
    pub const fn interval(&self) -> Duration {
        self.interval
    }

    /// 返回当前是否仍有被监控的按住按键。
    #[must_use]
    pub fn is_watching(&self) -> bool {
        !self.held_keys.is_empty()
    }

    /// 返回当前正在监控的按住按键切片。
    #[must_use]
    pub fn held_keys(&self) -> &[PhysicalKey] {
        &self.held_keys
    }

    /// 登记一个物理按键进入按住监控状态（幂等去重）。
    pub fn track_key_down(&mut self, key: PhysicalKey) {
        if !self.held_keys.contains(&key) {
            self.held_keys.push(key);
        }
    }

    /// 正常收到按键释放事件时将其移出监控列表。
    pub fn mark_key_up(&mut self, key: PhysicalKey) {
        self.held_keys.retain(|&k| k != key);
        if self.held_keys.is_empty() {
            self.last_poll = None;
        }
    }

    /// 更新当前窗口聚焦状态；若切为失焦，下一次轮询（或直接调用 [`Self::on_window_focus_changed`]）
    /// 会立即释放全部挂起按键。
    pub fn set_window_focused(&mut self, focused: bool) {
        self.window_focused = focused;
    }

    /// 窗口聚焦状态变化时立即响应：若失焦则清空全部按住按键并立刻触发释放回调。
    pub fn on_window_focus_changed<C>(
        &mut self,
        focused: bool,
        mut on_release: C,
    ) -> Vec<(PhysicalKey, KeyReleaseReason)>
    where
        C: FnMut(PhysicalKey, KeyReleaseReason),
    {
        self.window_focused = focused;
        if focused || self.held_keys.is_empty() {
            return Vec::new();
        }
        let released: Vec<(PhysicalKey, KeyReleaseReason)> = self
            .held_keys
            .drain(..)
            .map(|key| {
                on_release(key, KeyReleaseReason::WindowFocusLost);
                (key, KeyReleaseReason::WindowFocusLost)
            })
            .collect();
        self.last_poll = None;
        released
    }

    /// 使用默认平台硬件探测函数 [`is_key_physical_down`] 执行一次看门狗步进。
    pub fn poll<C>(&mut self, now: Instant, on_release: C) -> Vec<(PhysicalKey, KeyReleaseReason)>
    where
        C: FnMut(PhysicalKey, KeyReleaseReason),
    {
        let focused = self.window_focused;
        self.poll_with_probe(now, focused, is_key_physical_down, on_release)
    }

    /// 使用自定义硬件探测闭包执行一次看门狗步进（便于确定性单元测试）。
    pub fn poll_with_probe<F, C>(
        &mut self,
        now: Instant,
        window_focused: bool,
        mut probe: F,
        mut on_release: C,
    ) -> Vec<(PhysicalKey, KeyReleaseReason)>
    where
        F: FnMut(PhysicalKey) -> Option<bool>,
        C: FnMut(PhysicalKey, KeyReleaseReason),
    {
        self.window_focused = window_focused;
        if self.held_keys.is_empty() {
            return Vec::new();
        }

        // 窗口失焦时无需等待轮询间隔，立即触发释放回调防止卡死。
        if !window_focused {
            return self.on_window_focus_changed(false, on_release);
        }

        if let Some(last) = self.last_poll {
            if now.saturating_duration_since(last) < self.interval {
                return Vec::new();
            }
        }
        self.last_poll = Some(now);

        let mut released = Vec::new();
        let mut idx = 0;
        while idx < self.held_keys.len() {
            let key = self.held_keys[idx];
            if probe(key) == Some(false) {
                self.held_keys.remove(idx);
                on_release(key, KeyReleaseReason::PhysicalKeyUp);
                released.push((key, KeyReleaseReason::PhysicalKeyUp));
            } else {
                idx += 1;
            }
        }
        if self.held_keys.is_empty() {
            self.last_poll = None;
        }
        released
    }

    /// 启动独立于 UI 脏帧的后台看门狗线程，按 `interval`（默认 `50ms`）定期探测物理按键与聚焦态。
    #[must_use]
    pub fn spawn_thread<C>(interval: Duration, on_release: C) -> KeyHoldWatchdogHandle
    where
        C: Fn(PhysicalKey, KeyReleaseReason) + Send + 'static,
    {
        Self::spawn_thread_with_probe(interval, is_key_physical_down, on_release)
    }

    /// 启动带自定义探测函数的独立后台看门狗线程（便于跨平台测试线程生命周期与异步自愈）。
    #[must_use]
    pub fn spawn_thread_with_probe<F, C>(
        interval: Duration,
        mut probe: F,
        on_release: C,
    ) -> KeyHoldWatchdogHandle
    where
        F: FnMut(PhysicalKey) -> Option<bool> + Send + 'static,
        C: Fn(PhysicalKey, KeyReleaseReason) + Send + 'static,
    {
        let clamped_interval = if interval.is_zero() {
            Duration::from_millis(1)
        } else {
            interval
        };
        let stop = Arc::new(AtomicBool::new(false));
        let focused = Arc::new(AtomicBool::new(true));
        let held = Arc::new(Mutex::new(Vec::<PhysicalKey>::new()));

        let stop_bg = Arc::clone(&stop);
        let focused_bg = Arc::clone(&focused);
        let held_bg = Arc::clone(&held);

        let join = thread::Builder::new()
            .name("unbound-key-watchdog".to_string())
            .spawn(move || {
                while !stop_bg.load(Ordering::Acquire) {
                    thread::sleep(clamped_interval);
                    if stop_bg.load(Ordering::Acquire) {
                        break;
                    }
                    let is_focused = focused_bg.load(Ordering::Acquire);
                    let mut to_release = Vec::new();
                    if let Ok(mut keys) = held_bg.lock() {
                        if keys.is_empty() {
                            continue;
                        }
                        if !is_focused {
                            for key in keys.drain(..) {
                                to_release.push((key, KeyReleaseReason::WindowFocusLost));
                            }
                        } else {
                            let mut idx = 0;
                            while idx < keys.len() {
                                let key = keys[idx];
                                if probe(key) == Some(false) {
                                    keys.remove(idx);
                                    to_release.push((key, KeyReleaseReason::PhysicalKeyUp));
                                } else {
                                    idx += 1;
                                }
                            }
                        }
                    }
                    for (key, reason) in to_release {
                        on_release(key, reason);
                    }
                }
            })
            .ok();

        KeyHoldWatchdogHandle {
            stop,
            focused,
            held,
            join,
        }
    }
}

/// 独立后台看门狗线程的控制句柄，离开作用域时自动停止并回收线程。
pub struct KeyHoldWatchdogHandle {
    stop: Arc<AtomicBool>,
    focused: Arc<AtomicBool>,
    held: Arc<Mutex<Vec<PhysicalKey>>>,
    join: Option<JoinHandle<()>>,
}

impl core::fmt::Debug for KeyHoldWatchdogHandle {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("KeyHoldWatchdogHandle")
            .field("stopped", &self.stop.load(Ordering::Relaxed))
            .field("focused", &self.focused.load(Ordering::Relaxed))
            .finish_non_exhaustive()
    }
}

impl KeyHoldWatchdogHandle {
    /// 将物理按键加入后台看门狗监控集合。
    pub fn track_key_down(&self, key: PhysicalKey) {
        if let Ok(mut keys) = self.held.lock() {
            if !keys.contains(&key) {
                keys.push(key);
            }
        }
    }

    /// 将已正常释放的按键移出后台监控集合。
    pub fn mark_key_up(&self, key: PhysicalKey) {
        if let Ok(mut keys) = self.held.lock() {
            keys.retain(|&k| k != key);
        }
    }

    /// 更新窗口聚焦状态标志；失焦后后台线程将在下一个周期内触发释放回调。
    pub fn set_window_focused(&self, focused: bool) {
        self.focused.store(focused, Ordering::Release);
    }

    /// 主动停止并等待后台看门狗线程退出。
    pub fn stop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(handle) = self.join.take() {
            let _ = handle.join();
        }
    }
}

impl Drop for KeyHoldWatchdogHandle {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::window::ScreenRect;

    fn sample_monitor(x: i32, y: i32, w: u32, h: u32, scale_factor: f64) -> MonitorBounds {
        let rect = ScreenRect::new(x, y, w, h);
        MonitorBounds {
            monitor_rect: rect,
            work_area: rect,
            scale_factor,
            is_primary: x == 0 && y == 0,
        }
    }

    #[test]
    fn wrap_filter_ignores_injected_packets_and_emits_pure_deltas() {
        let mut filter = PointerWrapFilter::new();

        // 首帧建立锚点，不发射增量。
        assert_eq!(filter.feed(RawPointerSample::hardware(100, 200)), None);
        assert_eq!(filter.last_pos(), Some((100, 200)));

        // 正常硬件位移输出纯增量。
        assert_eq!(
            filter.feed(RawPointerSample::hardware(115, 192)),
            Some(PointerDelta::new(15, -8))
        );

        // 任意独立软件注入包均被忽略且不污染基准锚点。
        assert_eq!(filter.feed(RawPointerSample::injected(500, 500)), None);
        assert_eq!(filter.last_pos(), Some((115, 192)));

        // 后续硬件包仍基于旧硬件基准计算。
        assert_eq!(
            filter.feed(RawPointerSample::hardware(120, 200)),
            Some(PointerDelta::new(5, 8))
        );
    }

    #[test]
    fn wrap_filter_drops_in_flight_stale_packets_and_calibrates_on_target() {
        let mut filter = PointerWrapFilter::new();
        assert_eq!(filter.feed(RawPointerSample::hardware(1910, 540)), None);

        // 靠近右边缘触发穿屏回卷至左侧 (10, 540)。
        filter.begin_wrap(1910, 540, 10, 540);
        assert_eq!(filter.pending_wrap(), Some((10, 540)));
        assert_eq!(filter.wrap_origin(), Some((1910, 540)));

        // 穿屏前滞留在消息队列的在飞旧包应被静默丢弃。
        assert_eq!(filter.feed(RawPointerSample::hardware(1915, 542)), None);
        assert_eq!(filter.feed(RawPointerSample::hardware(1919, 543)), None);
        assert_eq!(filter.stale_packets_dropped(), 2);
        assert_eq!(filter.pending_wrap(), Some((10, 540)));

        // SetCursorPos 产生的注入包命中目标容差圈：校准锚点并解除挂起，但不发射巨幅跳变。
        assert_eq!(filter.feed(RawPointerSample::injected(10, 540)), None);
        assert_eq!(filter.pending_wrap(), None);
        assert_eq!(filter.wrap_origin(), None);
        assert_eq!(filter.last_pos(), Some((10, 540)));

        // 穿屏后的真实硬件移动产出干净纯增量。
        assert_eq!(
            filter.feed(RawPointerSample::hardware(18, 536)),
            Some(PointerDelta::new(8, -4))
        );
    }

    #[test]
    fn wrap_filter_handles_fast_hardware_move_right_after_wrap() {
        let mut filter = PointerWrapFilter::new().with_tolerance(2);
        assert_eq!(filter.feed(RawPointerSample::hardware(1900, 500)), None);

        filter.begin_wrap(1900, 500, 20, 500);
        // 假设注入包被系统合并，首个硬件包已从目标 (20, 500) 向右移动 12px 到达 (32, 505)。
        assert_eq!(
            filter.feed(RawPointerSample::hardware(32, 505)),
            Some(PointerDelta::new(12, 5))
        );
        assert_eq!(filter.pending_wrap(), None);
        assert_eq!(filter.last_pos(), Some((32, 505)));
    }

    #[test]
    fn wrap_filter_self_heals_when_stale_packet_limit_exceeded() {
        let mut filter = PointerWrapFilter::new().with_max_stale_packets(2);
        assert_eq!(filter.feed(RawPointerSample::hardware(1900, 500)), None);
        filter.begin_wrap(1900, 500, 20, 500);

        assert_eq!(filter.feed(RawPointerSample::hardware(1901, 500)), None);
        assert_eq!(filter.feed(RawPointerSample::hardware(1902, 500)), None);
        assert_eq!(filter.pending_wrap(), Some((20, 500)));

        // 第 3 个在飞旧包超过上限 2，触发自愈并重新锚定。
        assert_eq!(filter.feed(RawPointerSample::hardware(1905, 500)), None);
        assert_eq!(filter.pending_wrap(), None);
        assert_eq!(filter.last_pos(), Some((1905, 500)));
        assert_eq!(
            filter.feed(RawPointerSample::hardware(1910, 504)),
            Some(PointerDelta::new(5, 4))
        );
    }

    #[test]
    fn dpi_logical_to_physical_conversion_handles_fractional_and_negative_monitors() {
        let m100 = sample_monitor(0, 0, 1920, 1080, 1.0);
        assert_eq!(
            logical_to_physical_cursor_pos(100.0, 200.0, &m100),
            (100, 200)
        );

        let m150 = sample_monitor(0, 0, 3840, 2160, 1.5);
        assert_eq!(
            logical_to_physical_cursor_pos(100.0, 201.0, &m150),
            (150, 302)
        );

        let m125_left = sample_monitor(-1920, 0, 1920, 1080, 1.25);
        assert_eq!(
            logical_to_physical_cursor_pos(-400.0, 80.0, &m125_left),
            (-500, 100)
        );
        assert_eq!(
            monitor_local_logical_to_physical(100.0, 80.0, &m125_left),
            (-1795, 100)
        );

        // 非法缩放因子安全回退为 1.0。
        let invalid_scale = sample_monitor(0, 0, 1920, 1080, f64::NAN);
        assert_eq!(
            logical_to_physical_cursor_pos(50.4, 50.6, &invalid_scale),
            (50, 51)
        );
    }

    #[test]
    fn key_hold_watchdog_polls_at_50ms_and_releases_on_physical_key_up() {
        let mut watchdog = KeyHoldWatchdog::new();
        assert_eq!(watchdog.interval(), Duration::from_millis(50));

        watchdog.track_key_down(PhysicalKey::Space);
        watchdog.track_key_down(PhysicalKey::MouseLeft);
        assert!(watchdog.is_watching());

        let t0 = Instant::now();
        let mut events = Vec::new();
        // 首次轮询：两键均处于物理按下态，不应误释放。
        let first = watchdog.poll_with_probe(
            t0,
            true,
            |_| Some(true),
            |key, reason| events.push((key, reason)),
        );
        assert!(first.is_empty());
        assert!(events.is_empty());

        // 未满 50ms（仅过 30ms）：即使底层探测会返回 false，也不应提前轮询。
        let too_soon = watchdog.poll_with_probe(
            t0 + Duration::from_millis(30),
            true,
            |_| Some(false),
            |key, reason| events.push((key, reason)),
        );
        assert!(too_soon.is_empty());
        assert_eq!(watchdog.held_keys().len(), 2);

        // 达到 50ms：Space 物理松开，MouseLeft 仍按住。
        let at_50ms = watchdog.poll_with_probe(
            t0 + Duration::from_millis(50),
            true,
            |key| Some(key != PhysicalKey::Space),
            |key, reason| events.push((key, reason)),
        );
        assert_eq!(
            at_50ms,
            vec![(PhysicalKey::Space, KeyReleaseReason::PhysicalKeyUp)]
        );
        assert_eq!(watchdog.held_keys(), &[PhysicalKey::MouseLeft]);
        assert_eq!(
            events,
            vec![(PhysicalKey::Space, KeyReleaseReason::PhysicalKeyUp)]
        );
    }

    #[test]
    fn key_hold_watchdog_releases_immediately_on_window_focus_loss() {
        let mut watchdog = KeyHoldWatchdog::new();
        watchdog.track_key_down(PhysicalKey::Shift);
        watchdog.track_key_down(PhysicalKey::MouseMiddle);

        let t0 = Instant::now();
        let _ = watchdog.poll_with_probe(t0, true, |_| Some(true), |_, _| {});

        // 仅过 5ms 即失焦：无需等待 50ms 间隔，立即全部释放。
        let mut released = Vec::new();
        let result = watchdog.poll_with_probe(
            t0 + Duration::from_millis(5),
            false,
            |_| Some(true),
            |key, reason| released.push((key, reason)),
        );
        assert_eq!(result.len(), 2);
        assert_eq!(released, result);
        assert!(
            released
                .iter()
                .all(|(_, reason)| *reason == KeyReleaseReason::WindowFocusLost)
        );
        assert!(!watchdog.is_watching());
    }

    #[test]
    fn key_hold_watchdog_keeps_key_when_platform_probe_returns_none() {
        let mut watchdog = KeyHoldWatchdog::new();
        watchdog.track_key_down(PhysicalKey::Alt);

        let t0 = Instant::now();
        let released = watchdog.poll_with_probe(t0, true, |_| None, |_, _| {});
        assert!(released.is_empty());
        assert_eq!(watchdog.held_keys(), &[PhysicalKey::Alt]);
    }

    #[test]
    fn key_hold_watchdog_background_thread_self_heals_independently_of_ui_frames() {
        let released = Arc::new(Mutex::new(Vec::<(PhysicalKey, KeyReleaseReason)>::new()));
        let released_bg = Arc::clone(&released);
        let physical_down = Arc::new(AtomicBool::new(true));
        let physical_down_bg = Arc::clone(&physical_down);

        let mut handle = KeyHoldWatchdog::spawn_thread_with_probe(
            Duration::from_millis(10),
            move |_| Some(physical_down_bg.load(Ordering::Acquire)),
            move |key, reason| {
                if let Ok(mut guard) = released_bg.lock() {
                    guard.push((key, reason));
                }
            },
        );

        handle.track_key_down(PhysicalKey::Space);
        physical_down.store(false, Ordering::Release);

        // 等待后台线程独立触发释放，最多轮询 300ms。
        let deadline = Instant::now() + Duration::from_millis(300);
        while Instant::now() < deadline {
            if let Ok(guard) = released.lock() {
                if !guard.is_empty() {
                    break;
                }
            }
            thread::sleep(Duration::from_millis(5));
        }

        handle.stop();
        let guard = released.lock().expect("lock released events");
        assert_eq!(
            *guard,
            vec![(PhysicalKey::Space, KeyReleaseReason::PhysicalKeyUp)]
        );
    }

    #[test]
    fn global_pointer_tracker_accumulates_and_drains_filtered_deltas() {
        let mut tracker = GlobalPointerTracker::new();
        assert_eq!(
            tracker.feed_sample(RawPointerSample::hardware(50, 50)),
            None
        );
        assert_eq!(
            tracker.feed_sample(RawPointerSample::hardware(60, 45)),
            Some(PointerDelta::new(10, -5))
        );
        assert_eq!(
            tracker.feed_sample(RawPointerSample::from_win32_ll(
                900,
                900,
                WIN32_LLMHF_INJECTED
            )),
            None
        );
        assert_eq!(
            tracker.feed_sample(RawPointerSample::hardware(64, 50)),
            Some(PointerDelta::new(4, 5))
        );

        let drained = tracker.drain_deltas();
        assert_eq!(
            drained,
            vec![PointerDelta::new(10, -5), PointerDelta::new(4, 5)]
        );
        assert!(tracker.drain_deltas().is_empty());
    }

    #[test]
    fn physical_key_win32_vk_mapping_covers_mouse_and_modifiers() {
        assert_eq!(PhysicalKey::MouseLeft.to_win32_vk(), 0x01);
        assert_eq!(PhysicalKey::MouseRight.to_win32_vk(), 0x02);
        assert_eq!(PhysicalKey::MouseMiddle.to_win32_vk(), 0x04);
        assert_eq!(PhysicalKey::Shift.to_win32_vk(), 0x10);
        assert_eq!(PhysicalKey::Control.to_win32_vk(), 0x11);
        assert_eq!(PhysicalKey::Alt.to_win32_vk(), 0x12);
        assert_eq!(PhysicalKey::Space.to_win32_vk(), 0x20);
        assert_eq!(PhysicalKey::VirtualKey(0x41).to_win32_vk(), 0x41);
    }
}
