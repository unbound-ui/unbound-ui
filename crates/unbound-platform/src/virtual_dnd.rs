//! 无窗可编程虚拟平台拖拽双替（`VirtualPlatformDnD`）与系统异常中断注入器。
//!
//! 本模块落地 ADR-0052 第 5 条架构裁决，与 [`crate::drag_bridge::PlatformDragProbe`] 协同：
//! 1. **权限与完整性模拟**：可编程切换模拟本进程的 [`ProcessElevationLevel`] 与
//!    [`ProcessIntegrityLevel`]（如 Medium IL / High IL），驱动真实 `select_inbound_drop_strategy`；
//! 2. **光标、按键、外部目标与遮挡窗模拟**：可编程设定模拟光标坐标、左键状态、修饰键、
//!    外部目标窗口完整性级别及第三方遮挡窗（`occluded_by_external` 或显式 Z 序列表），
//!    驱动真实 `classify_external_drag_feedback`、`ElevatedDropHoverPoller` 与 `InProcessFileDragSession`；
//! 3. **外部进程拖入事件注入**：支持注入 `Enter` / `Move` / `Drop` / `Leave` 生命周期事件
//!    （携带 `Files` / `Text` / `Url` 等 [`PlatformDragPayload`] 载荷）并通过队列排空消费；
//! 4. **系统级异常中断注入与分流判定**：支持注入 `AltTab`、`TargetProcessSwitched`、
//!    `CaptureChanged`、`RightClickCancel`、`SessionLocked` 五类系统中断，并提供遵循 ADR-0051
//!    的按拖拽类型分流回滚判定辅助函数。

use std::collections::VecDeque;
use std::sync::{Arc, Mutex, MutexGuard};

use crate::drag_bridge::{
    ExternalDragFeedback, PlatformDragPayload, PlatformDragProbe, ProcessElevationLevel,
    ProcessIntegrityLevel, classify_external_drag_feedback,
};
use crate::overlay_host::FileDragEffect;
use crate::window::{Modifiers, ScreenRect};
use crate::z_order::{
    TopLevelWindowEntry, ZOrderHitTarget, ZOrderProbeFilter, resolve_topmost_window_at_point,
};

/// 未显式指定第三方遮挡窗口句柄时的默认虚拟外部窗口句柄。
pub const VIRTUAL_EXTERNAL_OCCLUDER_HWND: isize = 0x7FFF_0001;
/// 未显式指定第三方遮挡进程 ID 时的默认虚拟外部进程 ID。
pub const VIRTUAL_EXTERNAL_OCCLUDER_PID: u32 = 90_001;

/// 虚拟外部目标窗口描述，用于模拟跨程序外拖目标或第三方遮挡窗口。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VirtualExternalTarget {
    /// 外部目标窗口句柄（`None` 表示指针未命中外部实体窗口）。
    pub hwnd: Option<isize>,
    /// 外部目标进程 ID。
    pub process_id: Option<u32>,
    /// 外部目标进程可执行文件名（如 `"explorer.exe"`、`"admin_tool.exe"`）。
    pub process_name: Option<String>,
    /// 外部目标进程的强制完整性级别。
    pub integrity: ProcessIntegrityLevel,
    /// 外部目标窗口在屏幕物理坐标系中的矩形。
    pub rect: ScreenRect,
    /// 模拟系统全局光标当前是否为禁止图标（`IDC_NO`）。
    pub cursor_is_no_drop: bool,
}

impl Default for VirtualExternalTarget {
    fn default() -> Self {
        Self {
            hwnd: None,
            process_id: None,
            process_name: None,
            integrity: ProcessIntegrityLevel::Unknown,
            rect: ScreenRect::new(0, 0, 800, 600),
            cursor_is_no_drop: false,
        }
    }
}

/// 编程注入的外部进程拖入生命周期事件。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum VirtualExternalDropEvent {
    /// 外部拖拽载荷首次进入目标窗口。
    Enter {
        /// 目标本应用窗口句柄。
        target_hwnd: isize,
        /// 屏幕物理坐标。
        cursor_screen: (i32, i32),
        /// 修饰键状态。
        modifiers: Modifiers,
        /// 多形态拖拽载荷（`Files` / `Text` / `Url` 等）。
        payload: PlatformDragPayload,
    },
    /// 外部拖拽载荷在目标窗口上方移动。
    Move {
        /// 目标本应用窗口句柄。
        target_hwnd: isize,
        /// 屏幕物理坐标。
        cursor_screen: (i32, i32),
        /// 修饰键状态。
        modifiers: Modifiers,
    },
    /// 外部拖拽载荷在目标窗口上松手投递。
    Drop {
        /// 目标本应用窗口句柄。
        target_hwnd: isize,
        /// 屏幕物理坐标。
        cursor_screen: (i32, i32),
        /// 修饰键状态。
        modifiers: Modifiers,
        /// 多形态拖拽载荷（`Files` / `Text` / `Url` 等）。
        payload: PlatformDragPayload,
    },
    /// 外部拖拽载荷离开目标窗口。
    Leave {
        /// 先前悬停的目标本应用窗口句柄。
        target_hwnd: isize,
    },
}

/// 系统级拖拽异常中断事件（覆盖 ADR-0051 / ADR-0052 全部 5 类系统中断）。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum PlatformDragInterrupt {
    /// 用户按下 `Alt+Tab` 切换焦点窗口。
    AltTab {
        /// 切换后的前台目标窗口是否属于第三方外部进程。
        to_external_process: bool,
    },
    /// 前台活动目标进程发生切换（如任务栏点击或外部弹窗抢焦点）。
    TargetProcessSwitched {
        /// 切换后的前台目标窗口是否属于第三方外部进程。
        to_external_process: bool,
        /// 可选目标进程 ID。
        target_process_id: Option<u32>,
    },
    /// 系统发送 `WM_CAPTURECHANGED`，当前窗口失去鼠标捕获。
    CaptureChanged,
    /// 左键拖拽期间用户点击鼠标右键触发取消。
    RightClickCancel,
    /// 系统会话锁屏（`WTS_SESSION_LOCK`）。
    SessionLocked,
}

/// 平台层中断分流判定所使用的活跃拖拽类型分类（对应 ADR-0051 `ActiveDragKind`）。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum PlatformDragCategory {
    /// 文件/文本/URL 等数据拖拽（`ActiveDragKind::DataDrag`）。
    FileData,
    /// 工作区标签页拖拽（`ActiveDragKind::TabDrag`）。
    Tab,
    /// 副窗整窗拖拽（`ActiveDragKind::WindowDrag`）。
    Window,
    /// 分屏分隔条拖动（`ActiveDragKind::SplitResizeDrag`）。
    SplitResize,
}

/// 系统级异常中断事件按拖拽类型分流后的回滚裁决结果。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum PlatformDragInterruptAction {
    /// 保持当前拖拽会话存活（不取消）。
    KeepAlive,
    /// 立即取消当前拖拽会话并回滚至起拖前基准态。
    CancelAndRollback(PlatformDragInterrupt),
}

impl PlatformDragInterruptAction {
    /// 裁决结果是否要求取消并回滚当前拖拽会话。
    #[must_use]
    pub const fn should_cancel(self) -> bool {
        matches!(self, Self::CancelAndRollback(_))
    }
}

/// 按 ADR-0051 规则判定指定拖拽类型在收到系统异常中断后是否应取消回滚。
///
/// 分流规则：
/// - `RightClickCancel`、`CaptureChanged`、`SessionLocked`：所有拖拽类型一律取消回滚；
/// - `AltTab` 与 `TargetProcessSwitched`：
///   - `FileData`（文件/数据拖拽）：绝不取消，以支持 `Alt+Tab` 切窗跨程序投递；
///   - `Tab` / `Window`（Tab 与副窗拖拽）：切至第三方程序取消回滚，切至本应用其他窗口保持存活；
///   - `SplitResize`（分屏拖动）：任何切窗失焦一律取消回滚。
#[must_use]
pub const fn evaluate_drag_interrupt(
    category: PlatformDragCategory,
    interrupt: PlatformDragInterrupt,
) -> PlatformDragInterruptAction {
    match interrupt {
        PlatformDragInterrupt::CaptureChanged
        | PlatformDragInterrupt::RightClickCancel
        | PlatformDragInterrupt::SessionLocked => {
            PlatformDragInterruptAction::CancelAndRollback(interrupt)
        }
        PlatformDragInterrupt::AltTab {
            to_external_process,
        }
        | PlatformDragInterrupt::TargetProcessSwitched {
            to_external_process,
            ..
        } => match category {
            PlatformDragCategory::FileData => PlatformDragInterruptAction::KeepAlive,
            PlatformDragCategory::Tab | PlatformDragCategory::Window => {
                if to_external_process {
                    PlatformDragInterruptAction::CancelAndRollback(interrupt)
                } else {
                    PlatformDragInterruptAction::KeepAlive
                }
            }
            PlatformDragCategory::SplitResize => {
                PlatformDragInterruptAction::CancelAndRollback(interrupt)
            }
        },
    }
}

/// `VirtualPlatformDnD` 内部共享状态。
#[derive(Clone, Debug)]
struct VirtualPlatformDnDState {
    process_elevation: ProcessElevationLevel,
    process_integrity: ProcessIntegrityLevel,
    cursor_screen: (i32, i32),
    left_button_down: bool,
    modifiers: Modifiers,
    hovered_app_hwnd: Option<isize>,
    hovered_app_rect: ScreenRect,
    occluded_by_external: bool,
    external_target: VirtualExternalTarget,
    z_order_windows: Option<Vec<TopLevelWindowEntry>>,
    z_order_unsupported: bool,
    external_drop_events: VecDeque<VirtualExternalDropEvent>,
    interrupts: VecDeque<PlatformDragInterrupt>,
}

impl Default for VirtualPlatformDnDState {
    fn default() -> Self {
        Self {
            process_elevation: ProcessElevationLevel::Standard,
            process_integrity: ProcessIntegrityLevel::Medium,
            cursor_screen: (0, 0),
            left_button_down: false,
            modifiers: Modifiers::default(),
            hovered_app_hwnd: None,
            hovered_app_rect: ScreenRect::new(0, 0, 1280, 720),
            occluded_by_external: false,
            external_target: VirtualExternalTarget::default(),
            z_order_windows: None,
            z_order_unsupported: false,
            external_drop_events: VecDeque::new(),
            interrupts: VecDeque::new(),
        }
    }
}

/// 无窗可编程平台拖拽注入双替（线程安全、可克隆共享句柄）。
///
/// 实现 [`PlatformDragProbe`]，可在 Linux 与 Windows 无头环境中直接驱动真实 `drag_bridge`
/// 的权限分流、UIPI 外部反馈分类、管理员 `30ms` 悬停轮询状态机及本进程内直通路由。
#[derive(Clone, Debug)]
pub struct VirtualPlatformDnD {
    state: Arc<Mutex<VirtualPlatformDnDState>>,
}

impl Default for VirtualPlatformDnD {
    fn default() -> Self {
        Self::new()
    }
}

impl VirtualPlatformDnD {
    /// 创建默认虚拟平台拖拽双替（标准用户权限 `Standard` / `Medium IL`）。
    #[must_use]
    pub fn new() -> Self {
        Self {
            state: Arc::new(Mutex::new(VirtualPlatformDnDState::default())),
        }
    }

    /// 创建模拟普通标准用户（`Standard` / `Medium IL`）的虚拟平台拖拽双替。
    #[must_use]
    pub fn medium_il() -> Self {
        Self::new()
    }

    /// 创建模拟管理员提权进程（`Elevated` / `High IL`）的虚拟平台拖拽双替。
    #[must_use]
    pub fn high_il() -> Self {
        let dnd = Self::new();
        dnd.set_process_privilege(ProcessElevationLevel::Elevated, ProcessIntegrityLevel::High);
        dnd
    }

    fn lock_state(&self) -> MutexGuard<'_, VirtualPlatformDnDState> {
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// 重置全部模拟状态与待处理事件队列至默认初始态（`Standard` / `Medium IL`）。
    pub fn reset(&self) {
        *self.lock_state() = VirtualPlatformDnDState::default();
    }

    /// 设定模拟本进程的权限提权状态。
    pub fn set_process_elevation(&self, elevation: ProcessElevationLevel) {
        self.lock_state().process_elevation = elevation;
    }

    /// 设定模拟本进程的强制完整性级别。
    pub fn set_process_integrity(&self, integrity: ProcessIntegrityLevel) {
        self.lock_state().process_integrity = integrity;
    }

    /// 同时设定模拟本进程的权限提权状态与强制完整性级别。
    pub fn set_process_privilege(
        &self,
        elevation: ProcessElevationLevel,
        integrity: ProcessIntegrityLevel,
    ) {
        let mut guard = self.lock_state();
        guard.process_elevation = elevation;
        guard.process_integrity = integrity;
    }

    /// 设定模拟全局指针屏幕物理坐标。
    pub fn set_cursor_screen(&self, cursor_screen: (i32, i32)) {
        self.lock_state().cursor_screen = cursor_screen;
    }

    /// 读取当前模拟全局指针屏幕物理坐标。
    #[must_use]
    pub fn cursor_screen(&self) -> (i32, i32) {
        self.lock_state().cursor_screen
    }

    /// 设定模拟全局鼠标左键按下状态（供 `sample_elevated_drag_hover` 读取）。
    pub fn set_left_button_down(&self, down: bool) {
        self.lock_state().left_button_down = down;
    }

    /// 读取当前模拟全局鼠标左键按下状态。
    #[must_use]
    pub fn left_button_down(&self) -> bool {
        self.lock_state().left_button_down
    }

    /// 设定模拟键盘修饰键状态。
    pub fn set_modifiers(&self, modifiers: Modifiers) {
        self.lock_state().modifiers = modifiers;
    }

    /// 读取当前模拟键盘修饰键状态。
    #[must_use]
    pub fn modifiers(&self) -> Modifiers {
        self.lock_state().modifiers
    }

    /// 设定指针下方模拟命中的本应用窗口句柄（在未配置显式 Z 序表且未被第三方遮挡时生效）。
    pub fn set_hovered_app_window(&self, hwnd: Option<isize>) {
        self.lock_state().hovered_app_hwnd = hwnd;
    }

    /// 设定指针下方模拟命中的本应用窗口句柄及其屏幕矩形。
    pub fn set_hovered_app_window_with_rect(&self, hwnd: Option<isize>, rect: ScreenRect) {
        let mut guard = self.lock_state();
        guard.hovered_app_hwnd = hwnd;
        guard.hovered_app_rect = rect;
    }

    /// 设定当前位置是否被第三方外部窗口遮挡（为 `true` 时强制短路返回外部窗口，绝不穿透）。
    pub fn set_occluded_by_external(&self, occluded: bool) {
        self.lock_state().occluded_by_external = occluded;
    }

    /// 读取当前第三方外部遮挡窗开关状态。
    #[must_use]
    pub fn is_occluded_by_external(&self) -> bool {
        self.lock_state().occluded_by_external
    }

    /// 设定模拟外部目标窗口配置（用于外拖 UIPI 反馈探测与遮挡窗信息填充）。
    pub fn set_external_target(&self, target: VirtualExternalTarget) {
        self.lock_state().external_target = target;
    }

    /// 读取当前模拟外部目标窗口配置快照。
    #[must_use]
    pub fn external_target(&self) -> VirtualExternalTarget {
        self.lock_state().external_target.clone()
    }

    /// 快捷设定模拟外部目标窗口的强制完整性级别。
    pub fn set_external_target_integrity(&self, integrity: ProcessIntegrityLevel) {
        self.lock_state().external_target.integrity = integrity;
    }

    /// 快捷设定模拟系统光标是否为禁止态（`IDC_NO`）。
    pub fn set_external_cursor_no_drop(&self, no_drop: bool) {
        self.lock_state().external_target.cursor_is_no_drop = no_drop;
    }

    /// 设定显式模拟顶层窗口 Z 序快照（按从顶到底排序），覆盖默认的快捷单窗命中逻辑。
    ///
    /// 传入 `None` 恢复使用 `hovered_app_hwnd` + `external_target` 快捷模式。
    pub fn set_z_order_windows(&self, windows: Option<Vec<TopLevelWindowEntry>>) {
        self.lock_state().z_order_windows = windows;
    }

    /// 清除显式模拟顶层窗口 Z 序快照，恢复快捷单窗命中模式。
    pub fn clear_z_order_windows(&self) {
        self.lock_state().z_order_windows = None;
    }

    /// 读取当前配置的显式模拟顶层窗口 Z 序快照（按从顶到底排序）。
    #[must_use]
    pub fn z_order_windows(&self) -> Option<Vec<TopLevelWindowEntry>> {
        self.lock_state().z_order_windows.clone()
    }

    /// 设定当前虚拟平台是否模拟“不支持跨进程 Z 序探测”（如 Wayland / 无头环境）。
    ///
    /// 开启后 [`PlatformDragProbe::probe_topmost_window_at_point`] 稳定返回
    /// [`ZOrderHitTarget::Unsupported`]，[`PlatformDragProbe::enumerate_top_level_windows_z_order`]
    /// 返回 `None`。
    pub fn set_z_order_unsupported(&self, unsupported: bool) {
        self.lock_state().z_order_unsupported = unsupported;
    }

    /// 查询当前虚拟平台是否处于 Z 序探测不支持模式。
    #[must_use]
    pub fn is_z_order_unsupported(&self) -> bool {
        self.lock_state().z_order_unsupported
    }

    /// 快捷构造“底自有窗 + 中第三方遮挡窗 + 顶自有窗”三层堆叠测试夹具（自动按自顶向下写入 Z 序表）。
    ///
    /// 写入后自动关闭 `z_order_unsupported` 与 `occluded_by_external` 全局覆盖开关，
    /// 使各坐标点按真实几何重叠与排除集合精确仲裁。
    pub fn set_z_order_sandwich_fixture(
        &self,
        app_process_id: u32,
        bottom_app: (isize, ScreenRect),
        middle_external: (isize, u32, ScreenRect),
        top_app: (isize, ScreenRect),
    ) {
        let mut guard = self.lock_state();
        guard.z_order_unsupported = false;
        guard.occluded_by_external = false;
        guard.z_order_windows = Some(vec![
            TopLevelWindowEntry::visible_window(top_app.0, app_process_id, top_app.1),
            TopLevelWindowEntry::visible_window(
                middle_external.0,
                middle_external.1,
                middle_external.2,
            ),
            TopLevelWindowEntry::visible_window(bottom_app.0, app_process_id, bottom_app.1),
        ]);
    }

    /// 编程注入一条外部进程拖入生命周期事件至待消费队列尾部。
    pub fn push_external_drop_event(&self, event: VirtualExternalDropEvent) {
        self.lock_state().external_drop_events.push_back(event);
    }

    /// 快捷注入外部拖拽进入事件（`Enter`）。
    pub fn inject_external_enter(
        &self,
        target_hwnd: isize,
        cursor_screen: (i32, i32),
        modifiers: Modifiers,
        payload: PlatformDragPayload,
    ) {
        self.push_external_drop_event(VirtualExternalDropEvent::Enter {
            target_hwnd,
            cursor_screen,
            modifiers,
            payload,
        });
    }

    /// 快捷注入外部拖拽移动事件（`Move`）。
    pub fn inject_external_move(
        &self,
        target_hwnd: isize,
        cursor_screen: (i32, i32),
        modifiers: Modifiers,
    ) {
        self.push_external_drop_event(VirtualExternalDropEvent::Move {
            target_hwnd,
            cursor_screen,
            modifiers,
        });
    }

    /// 快捷注入外部拖拽释放投递事件（`Drop`）。
    pub fn inject_external_drop(
        &self,
        target_hwnd: isize,
        cursor_screen: (i32, i32),
        modifiers: Modifiers,
        payload: PlatformDragPayload,
    ) {
        self.push_external_drop_event(VirtualExternalDropEvent::Drop {
            target_hwnd,
            cursor_screen,
            modifiers,
            payload,
        });
    }

    /// 快捷注入外部拖拽离开事件（`Leave`）。
    pub fn inject_external_leave(&self, target_hwnd: isize) {
        self.push_external_drop_event(VirtualExternalDropEvent::Leave { target_hwnd });
    }

    /// 按 FIFO 顺序排空并返回当前队列中所有已注入的外部进程拖入事件。
    #[must_use]
    pub fn drain_external_drop_events(&self) -> Vec<VirtualExternalDropEvent> {
        self.lock_state().external_drop_events.drain(..).collect()
    }

    /// 查询当前队列中尚未排空的外部拖入事件条数。
    #[must_use]
    pub fn pending_external_drop_event_count(&self) -> usize {
        self.lock_state().external_drop_events.len()
    }

    /// 编程注入一条系统级异常中断事件至待消费队列尾部。
    pub fn inject_interrupt(&self, interrupt: PlatformDragInterrupt) {
        self.lock_state().interrupts.push_back(interrupt);
    }

    /// 按 FIFO 顺序排空并返回当前队列中所有已注入的系统级异常中断事件。
    #[must_use]
    pub fn drain_interrupts(&self) -> Vec<PlatformDragInterrupt> {
        self.lock_state().interrupts.drain(..).collect()
    }

    /// 查询当前队列中尚未排空的系统级异常中断事件条数。
    #[must_use]
    pub fn pending_interrupt_count(&self) -> usize {
        self.lock_state().interrupts.len()
    }

    /// 排空全部待处理系统级中断事件并按 ADR-0051 规则执行分流判定。
    ///
    /// 返回首个触发 [`PlatformDragInterruptAction::CancelAndRollback`] 的裁决；
    /// 若队列为空或所有事件均允许继续存活，则返回 [`PlatformDragInterruptAction::KeepAlive`]。
    #[must_use]
    pub fn drain_and_evaluate_interrupts(
        &self,
        category: PlatformDragCategory,
    ) -> PlatformDragInterruptAction {
        let events = self.drain_interrupts();
        for event in events {
            let action = evaluate_drag_interrupt(category, event);
            if action.should_cancel() {
                return action;
            }
        }
        PlatformDragInterruptAction::KeepAlive
    }

    fn resolve_z_order_locked(
        state: &VirtualPlatformDnDState,
        screen_x: i32,
        screen_y: i32,
        filter: &ZOrderProbeFilter,
    ) -> ZOrderHitTarget {
        if state.z_order_unsupported {
            return ZOrderHitTarget::Unsupported;
        }
        if state.occluded_by_external {
            let hwnd = state
                .external_target
                .hwnd
                .unwrap_or(VIRTUAL_EXTERNAL_OCCLUDER_HWND);
            let process_id = state
                .external_target
                .process_id
                .unwrap_or(VIRTUAL_EXTERNAL_OCCLUDER_PID);
            return ZOrderHitTarget::ExternalWindow {
                hwnd,
                process_id,
                rect: state.external_target.rect,
            };
        }

        if let Some(ref windows) = state.z_order_windows {
            return resolve_topmost_window_at_point((screen_x, screen_y), windows, filter);
        }

        if let Some(hwnd) = state.hovered_app_hwnd {
            let allowed = !filter.is_excluded(hwnd)
                && (filter.app_target_hwnds.is_empty() || filter.app_target_hwnds.contains(&hwnd));
            if allowed {
                return ZOrderHitTarget::AppWindow {
                    hwnd,
                    rect: state.hovered_app_rect,
                };
            }
        }

        if let Some(hwnd) = state.external_target.hwnd {
            if !filter.is_excluded(hwnd) {
                return ZOrderHitTarget::ExternalWindow {
                    hwnd,
                    process_id: state
                        .external_target
                        .process_id
                        .unwrap_or(VIRTUAL_EXTERNAL_OCCLUDER_PID),
                    rect: state.external_target.rect,
                };
            }
        }

        ZOrderHitTarget::DesktopBlank
    }
}

impl PlatformDragProbe for VirtualPlatformDnD {
    fn current_process_elevation(&self) -> ProcessElevationLevel {
        self.lock_state().process_elevation
    }

    fn current_process_integrity(&self) -> ProcessIntegrityLevel {
        self.lock_state().process_integrity
    }

    fn probe_topmost_window_at_point(
        &self,
        screen_x: i32,
        screen_y: i32,
        filter: &ZOrderProbeFilter,
    ) -> ZOrderHitTarget {
        let guard = self.lock_state();
        Self::resolve_z_order_locked(&guard, screen_x, screen_y, filter)
    }

    fn probe_external_drag_feedback(
        &self,
        cursor_screen: (i32, i32),
        source_integrity: ProcessIntegrityLevel,
        negotiated_effect: FileDragEffect,
        filter: &ZOrderProbeFilter,
    ) -> ExternalDragFeedback {
        let guard = self.lock_state();
        let hit = Self::resolve_z_order_locked(&guard, cursor_screen.0, cursor_screen.1, filter);
        let cursor_is_no_drop = guard.external_target.cursor_is_no_drop;
        match hit {
            ZOrderHitTarget::ExternalWindow {
                hwnd, process_id, ..
            } => classify_external_drag_feedback(
                source_integrity,
                Some(hwnd),
                Some(process_id),
                guard.external_target.process_name.clone(),
                guard.external_target.integrity,
                cursor_is_no_drop,
                negotiated_effect,
            ),
            ZOrderHitTarget::AppWindow { .. }
            | ZOrderHitTarget::DesktopBlank
            | ZOrderHitTarget::Unsupported => {
                classify_external_drag_feedback(
                    source_integrity,
                    None,
                    None,
                    None,
                    ProcessIntegrityLevel::Unknown,
                    cursor_is_no_drop,
                    negotiated_effect,
                )
            }
        }
    }

    fn sample_elevated_drag_hover(
        &self,
        filter: &ZOrderProbeFilter,
    ) -> (bool, Option<isize>, (i32, i32)) {
        let guard = self.lock_state();
        let left_down = guard.left_button_down;
        let cursor = guard.cursor_screen;
        let hovered_app = if left_down {
            Self::resolve_z_order_locked(&guard, cursor.0, cursor.1, filter).app_hwnd()
        } else {
            None
        };
        (left_down, hovered_app, cursor)
    }

    fn enumerate_top_level_windows_z_order(&self) -> Option<Vec<TopLevelWindowEntry>> {
        let guard = self.lock_state();
        if guard.z_order_unsupported {
            return None;
        }
        guard.z_order_windows.clone()
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::time::{Duration, Instant};

    use super::*;
    use crate::drag_bridge::{
        ElevatedDropHoverPoller, ElevatedHoverPollGate, ElevatedHoverTransition,
        ExternalDropRejectReason, InProcessDragRoute, InProcessFileDragSession,
        InboundDropStrategy, NativePlatformDragProbe, select_inbound_drop_strategy,
    };

    #[test]
    fn native_probe_preserves_direct_function_behavior() {
        let probe = NativePlatformDragProbe;
        assert_eq!(
            probe.current_process_elevation(),
            crate::drag_bridge::current_process_elevation()
        );
        assert_eq!(
            probe.current_process_integrity(),
            crate::drag_bridge::current_process_integrity()
        );
        assert_eq!(
            probe.inbound_drop_strategy(),
            select_inbound_drop_strategy(crate::drag_bridge::current_process_elevation())
        );
    }

    #[test]
    fn virtual_dnd_in_process_fast_path_works_across_same_cross_and_occluded_windows() {
        let dnd = VirtualPlatformDnD::high_il();
        let filter = ZOrderProbeFilter::for_current_process().with_app_target_hwnds([100, 200]);

        let mut session = InProcessFileDragSession::new();
        let payload = PlatformDragPayload::from_files(vec![PathBuf::from("/tmp/sample.png")]);
        assert!(session.begin(100, payload.clone(), 1, (50, 50)));

        // 无论高权限还是低权限，只要命中本应用窗口，一律走进程内直通路由
        dnd.set_hovered_app_window(Some(100));
        let route_same =
            session.update_pointer_with_probe(&dnd, (80, 90), Modifiers::default(), &filter);
        assert_eq!(
            route_same,
            Some(InProcessDragRoute::SameWindow { window_hwnd: 100 })
        );
        assert!(!session.should_handoff_to_external_ole());

        // 跨窗口移动至另一扇未被遮挡的本应用窗口（hwnd=200）
        dnd.set_hovered_app_window(Some(200));
        let route_cross =
            session.update_pointer_with_probe(&dnd, (520, 180), Modifiers::default(), &filter);
        assert_eq!(
            route_cross,
            Some(InProcessDragRoute::CrossWindow {
                source_hwnd: 100,
                target_hwnd: 200,
            })
        );
        assert!(!session.should_handoff_to_external_ole());

        // 第三方遮挡窗覆盖在 hwnd=200 上方：立即切入 External，绝不穿透
        dnd.set_external_target(VirtualExternalTarget {
            hwnd: Some(9001),
            process_id: Some(4242),
            process_name: Some("third_party.exe".to_string()),
            integrity: ProcessIntegrityLevel::Medium,
            rect: ScreenRect::new(400, 0, 600, 600),
            cursor_is_no_drop: false,
        });
        dnd.set_occluded_by_external(true);
        let route_occluded =
            session.update_pointer_with_probe(&dnd, (520, 180), Modifiers::default(), &filter);
        assert_eq!(
            route_occluded,
            Some(InProcessDragRoute::External {
                target_hwnd: Some(9001),
                target_process_id: Some(4242),
            })
        );
        assert!(session.should_handoff_to_external_ole());

        // 遮挡移除后拖回本应用目标窗并释放，直通交付完整载荷
        dnd.set_occluded_by_external(false);
        let _ = session.update_pointer_with_probe(
            &dnd,
            (540, 200),
            Modifiers {
                control: true,
                ..Modifiers::default()
            },
            &filter,
        );
        let dropped = session.finish_drop().expect("in-process drop succeeds");
        assert_eq!(dropped.source_hwnd, 100);
        assert_eq!(dropped.target_hwnd, 200);
        assert!(dropped.modifiers.control);
        assert_eq!(dropped.payload, payload);
    }

    #[test]
    fn virtual_dnd_switches_medium_il_native_ole_and_high_il_wm_dropfiles() {
        let dnd = VirtualPlatformDnD::medium_il();
        assert_eq!(
            dnd.current_process_elevation(),
            ProcessElevationLevel::Standard
        );
        assert_eq!(
            dnd.current_process_integrity(),
            ProcessIntegrityLevel::Medium
        );
        assert_eq!(
            select_inbound_drop_strategy(dnd.current_process_elevation()),
            InboundDropStrategy::NativeOleDropTarget
        );
        assert_eq!(
            dnd.inbound_drop_strategy(),
            InboundDropStrategy::NativeOleDropTarget
        );

        // 切换至管理员 High IL -> 必须切到 WM_DROPFILES 降级策略
        dnd.set_process_privilege(ProcessElevationLevel::Elevated, ProcessIntegrityLevel::High);
        assert_eq!(
            select_inbound_drop_strategy(dnd.current_process_elevation()),
            InboundDropStrategy::ElevatedWmDropFilesFallback
        );
        assert_eq!(
            dnd.inbound_drop_strategy(),
            InboundDropStrategy::ElevatedWmDropFilesFallback
        );
    }

    #[test]
    fn virtual_dnd_detects_uipi_elevation_blocked_and_normal_external_feedback() {
        let dnd = VirtualPlatformDnD::medium_il();
        let filter = ZOrderProbeFilter::for_current_process();

        // 1. 非管理员（Medium IL）向管理员（High IL）外部窗外拖且光标为 IDC_NO -> UIPI 拒绝
        dnd.set_external_target(VirtualExternalTarget {
            hwnd: Some(7701),
            process_id: Some(8801),
            process_name: Some("elevated_editor.exe".to_string()),
            integrity: ProcessIntegrityLevel::High,
            rect: ScreenRect::new(100, 100, 800, 600),
            cursor_is_no_drop: true,
        });
        let uipi_feedback = dnd.probe_external_drag_feedback(
            (250, 250),
            dnd.current_process_integrity(),
            FileDragEffect::None,
            &filter,
        );
        assert_eq!(uipi_feedback.target_hwnd, Some(7701));
        assert_eq!(uipi_feedback.target_process_id, Some(8801));
        assert_eq!(
            uipi_feedback.target_process_name.as_deref(),
            Some("elevated_editor.exe")
        );
        assert_eq!(uipi_feedback.target_integrity, ProcessIntegrityLevel::High);
        assert!(uipi_feedback.cursor_is_no_drop);
        assert_eq!(
            uipi_feedback.reject_reason,
            Some(ExternalDropRejectReason::UipiElevationBlocked)
        );

        // 2. 同权限（Medium -> Medium）目标拒绝 -> TargetRejected
        dnd.set_external_target_integrity(ProcessIntegrityLevel::Medium);
        let normal_reject = dnd.probe_external_drag_feedback(
            (250, 250),
            dnd.current_process_integrity(),
            FileDragEffect::None,
            &filter,
        );
        assert_eq!(
            normal_reject.reject_reason,
            Some(ExternalDropRejectReason::TargetRejected)
        );

        // 3. 管理员（High -> Medium）外拖且目标接受 -> reject_reason 为 None
        dnd.set_process_privilege(ProcessElevationLevel::Elevated, ProcessIntegrityLevel::High);
        dnd.set_external_cursor_no_drop(false);
        let allowed = dnd.probe_external_drag_feedback(
            (250, 250),
            dnd.current_process_integrity(),
            FileDragEffect::Copy,
            &filter,
        );
        assert_eq!(allowed.reject_reason, None);
        assert_eq!(allowed.negotiated_effect, FileDragEffect::Copy);
    }

    #[test]
    fn virtual_dnd_drives_elevated_hover_poller_30ms_gate_and_occlusion_guard() {
        let dnd = VirtualPlatformDnD::high_il();
        let filter = ZOrderProbeFilter::for_current_process().with_app_target_hwnds([300]);
        let mut poller = ElevatedDropHoverPoller::new();
        let t0 = Instant::now();

        dnd.set_left_button_down(true);
        dnd.set_hovered_app_window(Some(300));
        dnd.set_cursor_screen((120, 140));

        // 门禁关闭（mouse_down_inside == true）时绝不进入悬停
        assert_eq!(
            poller.step_with_probe(
                &dnd,
                t0,
                ElevatedHoverPollGate {
                    mouse_down_inside: true,
                    internal_drag_active: false,
                },
                &filter,
            ),
            ElevatedHoverTransition::None
        );

        let open_gate = ElevatedHoverPollGate {
            mouse_down_inside: false,
            internal_drag_active: false,
        };

        // Releasing left button and pressing outside app windows arms a genuine external drag.
        dnd.set_left_button_down(false);
        dnd.set_hovered_app_window(None);
        assert_eq!(
            poller.step_with_probe(&dnd, t0 + Duration::from_millis(10), open_gate, &filter),
            ElevatedHoverTransition::None
        );
        dnd.set_left_button_down(true);
        assert_eq!(
            poller.step_with_probe(&dnd, t0 + Duration::from_millis(40), open_gate, &filter),
            ElevatedHoverTransition::None
        );

        // Moving into hwnd=300 after arming outside enters hover.
        dnd.set_hovered_app_window(Some(300));
        dnd.set_cursor_screen((120, 140));
        assert_eq!(
            poller.step_with_probe(&dnd, t0 + Duration::from_millis(75), open_gate, &filter),
            ElevatedHoverTransition::HoverEntered {
                target_hwnd: 300,
                cursor_screen: (120, 140),
            }
        );

        // 20ms later is still inside the 30ms throttle interval.
        dnd.set_cursor_screen((180, 200));
        assert_eq!(
            poller.step_with_probe(&dnd, t0 + Duration::from_millis(95), open_gate, &filter),
            ElevatedHoverTransition::None
        );

        // After 30ms -> HoverMoved.
        assert_eq!(
            poller.step_with_probe(&dnd, t0 + Duration::from_millis(110), open_gate, &filter),
            ElevatedHoverTransition::HoverMoved {
                target_hwnd: 300,
                cursor_screen: (180, 200),
            }
        );

        // Occlusion by a third-party window emits HoverLeft after 30ms.
        dnd.set_occluded_by_external(true);
        assert_eq!(
            poller.step_with_probe(&dnd, t0 + Duration::from_millis(145), open_gate, &filter),
            ElevatedHoverTransition::HoverLeft { previous_hwnd: 300 }
        );
        assert_eq!(poller.active_hover_hwnd(), None);
    }

    #[test]
    fn virtual_dnd_explicit_z_order_prevents_penetration_through_third_party_window() {
        let dnd = VirtualPlatformDnD::medium_il();
        let app_pid = 1000;
        let filter = ZOrderProbeFilter {
            current_process_id: app_pid,
            excluded_hwnds: vec![50],
            app_target_hwnds: vec![100],
        };

        // 从顶到底：Ghost 窗（被排除） -> 第三方实体窗（遮挡） -> 本应用目标窗
        dnd.set_z_order_windows(Some(vec![
            TopLevelWindowEntry {
                hwnd: 50,
                process_id: app_pid,
                rect: ScreenRect::new(0, 0, 500, 500),
                visible: true,
                minimized: false,
                cloaked: false,
                click_through: false,
                zero_alpha_layered: false,
            },
            TopLevelWindowEntry {
                hwnd: 888,
                process_id: 2222,
                rect: ScreenRect::new(100, 100, 300, 300),
                visible: true,
                minimized: false,
                cloaked: false,
                click_through: false,
                zero_alpha_layered: false,
            },
            TopLevelWindowEntry {
                hwnd: 100,
                process_id: app_pid,
                rect: ScreenRect::new(0, 0, 800, 600),
                visible: true,
                minimized: false,
                cloaked: false,
                click_through: false,
                zero_alpha_layered: false,
            },
        ]));

        // 落点在第三方遮挡窗区域内：命中外部窗，绝不穿透至后方 hwnd=100
        let hit_occluded = dnd.probe_topmost_window_at_point(200, 200, &filter);
        assert_eq!(hit_occluded.app_hwnd(), None);
        assert_eq!(hit_occluded.external_window(), Some((888, 2222)));

        // 落点在第三方窗外但仍在本应用窗内：跳过被排除的 Ghost 窗并命中 hwnd=100
        let hit_app = dnd.probe_topmost_window_at_point(50, 50, &filter);
        assert_eq!(hit_app.app_hwnd(), Some(100));
    }

    #[test]
    fn virtual_dnd_injects_and_drains_external_drop_lifecycle_for_files_text_and_url() {
        let dnd = VirtualPlatformDnD::medium_il();
        let cloned_handle = dnd.clone();

        let files_payload = PlatformDragPayload::from_files(vec![
            PathBuf::from("/tmp/doc_a.pdf"),
            PathBuf::from("/tmp/img_b.png"),
        ]);
        let text_payload = PlatformDragPayload::from_text("hello virtual dnd");
        let url_payload = PlatformDragPayload::from_url("https://example.com/item/404");

        // 通过克隆共享句柄注入完整生命周期事件，验证线程安全共享语义
        cloned_handle.inject_external_enter(
            101,
            (20, 30),
            Modifiers::default(),
            files_payload.clone(),
        );
        cloned_handle.inject_external_move(101, (40, 50), Modifiers::default());
        cloned_handle.inject_external_drop(
            101,
            (40, 50),
            Modifiers::default(),
            files_payload.clone(),
        );
        cloned_handle.inject_external_enter(
            102,
            (60, 70),
            Modifiers::default(),
            text_payload.clone(),
        );
        cloned_handle.inject_external_leave(102);
        cloned_handle.inject_external_drop(
            103,
            (80, 90),
            Modifiers::default(),
            url_payload.clone(),
        );

        assert_eq!(dnd.pending_external_drop_event_count(), 6);
        let drained = dnd.drain_external_drop_events();
        assert_eq!(drained.len(), 6);
        assert_eq!(dnd.pending_external_drop_event_count(), 0);

        assert_eq!(
            drained[0],
            VirtualExternalDropEvent::Enter {
                target_hwnd: 101,
                cursor_screen: (20, 30),
                modifiers: Modifiers::default(),
                payload: files_payload.clone(),
            }
        );
        assert_eq!(
            drained[1],
            VirtualExternalDropEvent::Move {
                target_hwnd: 101,
                cursor_screen: (40, 50),
                modifiers: Modifiers::default(),
            }
        );
        assert_eq!(
            drained[2],
            VirtualExternalDropEvent::Drop {
                target_hwnd: 101,
                cursor_screen: (40, 50),
                modifiers: Modifiers::default(),
                payload: files_payload,
            }
        );
        assert_eq!(
            drained[3],
            VirtualExternalDropEvent::Enter {
                target_hwnd: 102,
                cursor_screen: (60, 70),
                modifiers: Modifiers::default(),
                payload: text_payload,
            }
        );
        assert_eq!(
            drained[4],
            VirtualExternalDropEvent::Leave { target_hwnd: 102 }
        );
        assert_eq!(
            drained[5],
            VirtualExternalDropEvent::Drop {
                target_hwnd: 103,
                cursor_screen: (80, 90),
                modifiers: Modifiers::default(),
                payload: url_payload,
            }
        );
    }

    #[test]
    fn virtual_dnd_enforces_adr0051_interrupt_rollback_semantics_for_all_five_variants() {
        let dnd = VirtualPlatformDnD::medium_il();

        // 1. Alt+Tab 切至第三方程序：文件拖拽绝不取消，Tab / 副窗 / 分屏必须取消回滚
        let alt_tab_ext = PlatformDragInterrupt::AltTab {
            to_external_process: true,
        };
        assert_eq!(
            evaluate_drag_interrupt(PlatformDragCategory::FileData, alt_tab_ext),
            PlatformDragInterruptAction::KeepAlive
        );
        assert_eq!(
            evaluate_drag_interrupt(PlatformDragCategory::Tab, alt_tab_ext),
            PlatformDragInterruptAction::CancelAndRollback(alt_tab_ext)
        );
        assert_eq!(
            evaluate_drag_interrupt(PlatformDragCategory::Window, alt_tab_ext),
            PlatformDragInterruptAction::CancelAndRollback(alt_tab_ext)
        );
        assert_eq!(
            evaluate_drag_interrupt(PlatformDragCategory::SplitResize, alt_tab_ext),
            PlatformDragInterruptAction::CancelAndRollback(alt_tab_ext)
        );

        // Alt+Tab 切至本应用其他窗口：文件 / Tab / 副窗保持存活，分屏回滚
        let alt_tab_app = PlatformDragInterrupt::AltTab {
            to_external_process: false,
        };
        assert_eq!(
            evaluate_drag_interrupt(PlatformDragCategory::FileData, alt_tab_app),
            PlatformDragInterruptAction::KeepAlive
        );
        assert_eq!(
            evaluate_drag_interrupt(PlatformDragCategory::Tab, alt_tab_app),
            PlatformDragInterruptAction::KeepAlive
        );
        assert_eq!(
            evaluate_drag_interrupt(PlatformDragCategory::Window, alt_tab_app),
            PlatformDragInterruptAction::KeepAlive
        );
        assert_eq!(
            evaluate_drag_interrupt(PlatformDragCategory::SplitResize, alt_tab_app),
            PlatformDragInterruptAction::CancelAndRollback(alt_tab_app)
        );

        // 2. TargetProcessSwitched 切至第三方程序：文件拖拽不取消，Tab / 副窗 / 分屏取消
        let proc_switch_ext = PlatformDragInterrupt::TargetProcessSwitched {
            to_external_process: true,
            target_process_id: Some(5555),
        };
        assert_eq!(
            evaluate_drag_interrupt(PlatformDragCategory::FileData, proc_switch_ext),
            PlatformDragInterruptAction::KeepAlive
        );
        assert_eq!(
            evaluate_drag_interrupt(PlatformDragCategory::Tab, proc_switch_ext),
            PlatformDragInterruptAction::CancelAndRollback(proc_switch_ext)
        );
        assert_eq!(
            evaluate_drag_interrupt(PlatformDragCategory::Window, proc_switch_ext),
            PlatformDragInterruptAction::CancelAndRollback(proc_switch_ext)
        );

        // 3/4/5. CaptureChanged / RightClickCancel / SessionLocked：所有拖拽类型一律取消回滚
        for interrupt in [
            PlatformDragInterrupt::CaptureChanged,
            PlatformDragInterrupt::RightClickCancel,
            PlatformDragInterrupt::SessionLocked,
        ] {
            for category in [
                PlatformDragCategory::FileData,
                PlatformDragCategory::Tab,
                PlatformDragCategory::Window,
                PlatformDragCategory::SplitResize,
            ] {
                assert_eq!(
                    evaluate_drag_interrupt(category, interrupt),
                    PlatformDragInterruptAction::CancelAndRollback(interrupt)
                );
            }
        }

        // 队列注入、排空与综合裁决：文件拖拽忽略 AltTab + TargetProcessSwitched，但被 SessionLocked 取消
        dnd.inject_interrupt(alt_tab_ext);
        dnd.inject_interrupt(proc_switch_ext);
        assert_eq!(dnd.pending_interrupt_count(), 2);
        assert_eq!(
            dnd.drain_and_evaluate_interrupts(PlatformDragCategory::FileData),
            PlatformDragInterruptAction::KeepAlive
        );
        assert_eq!(dnd.pending_interrupt_count(), 0);

        dnd.inject_interrupt(alt_tab_ext);
        dnd.inject_interrupt(PlatformDragInterrupt::SessionLocked);
        assert_eq!(
            dnd.drain_and_evaluate_interrupts(PlatformDragCategory::FileData),
            PlatformDragInterruptAction::CancelAndRollback(PlatformDragInterrupt::SessionLocked)
        );
    }

    #[test]
    fn virtual_dnd_sandwich_fixture_resolves_top_middle_bottom_blank_and_exclusions() {
        let dnd = VirtualPlatformDnD::medium_il();
        let app_pid = 3000;
        let ext_pid = 9000;
        let bottom_rect = ScreenRect::new(0, 0, 900, 700);
        let middle_rect = ScreenRect::new(150, 150, 500, 400);
        let top_rect = ScreenRect::new(300, 200, 250, 250);

        dnd.set_z_order_sandwich_fixture(
            app_pid,
            (100, bottom_rect),
            (555, ext_pid, middle_rect),
            (200, top_rect),
        );

        let filter = ZOrderProbeFilter {
            current_process_id: app_pid,
            excluded_hwnds: Vec::new(),
            app_target_hwnds: vec![100, 200],
        };

        // 枚举接口返回自顶向下完整三层堆叠：顶自有窗(200) -> 中第三方窗(555) -> 底自有窗(100)
        let enumerated = dnd.enumerate_top_level_windows_z_order();
        let enumerated_hwnds: Vec<isize> = enumerated
            .unwrap_or_default()
            .into_iter()
            .map(|entry| entry.hwnd)
            .collect();
        assert_eq!(enumerated_hwnds, vec![200, 555, 100]);

        // 1. 三窗公共重叠区：命中视觉最顶层自有窗 200
        assert_eq!(
            dnd.probe_topmost_window_at_point(350, 250, &filter),
            ZOrderHitTarget::AppWindow {
                hwnd: 200,
                rect: top_rect,
            }
        );

        // 2. 中第三方窗遮挡底自有窗区域：立即短路返回外部窗 555，绝不穿透到 100
        assert_eq!(
            dnd.probe_topmost_window_at_point(200, 200, &filter),
            ZOrderHitTarget::ExternalWindow {
                hwnd: 555,
                process_id: ext_pid,
                rect: middle_rect,
            }
        );

        // 3. 底自有窗裸露区：命中 100
        assert_eq!(
            dnd.probe_topmost_window_at_point(50, 50, &filter),
            ZOrderHitTarget::AppWindow {
                hwnd: 100,
                rect: bottom_rect,
            }
        );

        // 4. 所有窗口外空白区域：明确返回 DesktopBlank（非 Unsupported）
        assert_eq!(
            dnd.probe_topmost_window_at_point(1200, 900, &filter),
            ZOrderHitTarget::DesktopBlank
        );

        // 5. 将顶自有窗 200（如拆出临时窗/被拖源窗）加入排除集后，重叠区落到中层第三方遮挡窗 555
        let filter_excluding_top = filter.with_excluded_hwnd(200);
        assert_eq!(
            dnd.probe_topmost_window_at_point(350, 250, &filter_excluding_top),
            ZOrderHitTarget::ExternalWindow {
                hwnd: 555,
                process_id: ext_pid,
                rect: middle_rect,
            }
        );
    }

    #[test]
    fn virtual_dnd_unsupported_mode_distinguishes_from_desktop_blank() {
        let dnd = VirtualPlatformDnD::medium_il();
        let filter = ZOrderProbeFilter::for_current_process();

        // 默认无窗口配置时探测返回 DesktopBlank
        assert_eq!(
            dnd.probe_topmost_window_at_point(50, 50, &filter),
            ZOrderHitTarget::DesktopBlank
        );
        assert!(!dnd.is_z_order_unsupported());

        // 开启不支持模式（模拟 Wayland / 无头环境）后返回 Unsupported，枚举返回 None
        dnd.set_z_order_unsupported(true);
        assert!(dnd.is_z_order_unsupported());
        assert_eq!(
            dnd.probe_topmost_window_at_point(50, 50, &filter),
            ZOrderHitTarget::Unsupported
        );
        assert_eq!(dnd.enumerate_top_level_windows_z_order(), None);

        // 重置恢复默认态
        dnd.reset();
        assert!(!dnd.is_z_order_unsupported());
        assert_eq!(
            dnd.probe_topmost_window_at_point(50, 50, &filter),
            ZOrderHitTarget::DesktopBlank
        );
    }
}
