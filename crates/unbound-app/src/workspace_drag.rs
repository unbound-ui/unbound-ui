//! 框架唯一工作区拖拽协调器（[`WorkspaceDragCoordinator`]）、单一权威实时停靠状态机
//! （[`LiveTabDragSession`]）与 `16ms` 异常中断看门狗（ADR-0050 / ADR-0054 / ADR-0067）。
//!
//! 本模块将标签拖拽、色彩组拖拽、整窗标题栏实时停靠、分屏分隔条拖动与非工作区幽灵窗驱动收口至单一协调器：
//! 1. **单一权威实时停靠状态机（[`LiveTabDragSession`]）**：
//!    - 同组与跨组标签栏重排/吸回严格 `0ms` 即时改树；
//!    - 超出撕出阈值立即拆出 100% 不透明无激活真窗跟随光标，试停期间隐藏复用而非销毁交换链；
//!    - 内容区四边分屏、中心合入与 `Alt` 嵌套按 `DragPolicy::live_dock_dwell_ms`（默认 `80ms`，可配 `0ms`）
//!      叠加 `12dp` 退出滞回带与冻结 `BaselineHitSnapshot` 实时改树；
//!    - 整窗标题栏拖拽经由 [`WorkspaceDragCoordinator::begin_live_whole_window_drag`] 直接合流。
//! 2. **`16ms` 异常中断看门狗（[`DragWatchdog`]）**：
//!    - 覆盖 `Esc`、左键拖动中点击右键取消、`WM_CAPTURECHANGED`、左键物理松手补漏、
//!      目标副窗中途关闭、锁屏/DPI 突变、`SplitResizeDrag` 失焦立即回滚及 `Alt+Tab` 双分流。

use std::fmt;
use std::sync::Arc;

use rustc_hash::FxHashMap;
use unbound_anim::MotionPolicy;
use unbound_math::Rect;
use unbound_platform::{
    GhostPurpose, NativePlatformDragProbe, PlatformDragProbe, ScreenRect, WindowConfig,
    WindowId as PlatformWindowId, WindowLaunchToken, WindowRole, ZOrderHitTarget,
    ZOrderProbeFilter,
};
use unbound_widgets::{DragFeedbackHudLayout, DragFeedbackHudSpec};
use unbound_workspace::{
    ActiveDragKind, BaselineHitSnapshot, ColorGroupId, DockDragModifiers, DragConflict, DragPolicy,
    DragSessionArbitrator, LayoutRect, LiveDockIndicator, LiveTabDragAction, LiveTabDragError,
    LiveTabDragPhase, LiveTabDragSession, LiveTabDragStartParams, LiveTabDragStep, LiveWindowEntry,
    NodeId as WorkspaceNodeId, OsTopmostWindowHint, Point2D, SlotId, SnapshotLayoutMetrics,
    WindowId as WorkspaceWindowId, Workspace, WorkspaceError,
};

use crate::{Application, MultiWindowCoordinator};

/// 异常中断看门狗默认轮询周期（`16ms`）。
pub const DEFAULT_WATCHDOG_INTERVAL_MS: u64 = 16;

/// 拖出瞬间捕获的源视图真实帧 RGBA8 像素快照（供外部宿主可选使用）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TearOutFrameSnapshot {
    /// 快照像素宽度（px）。
    pub width: u32,
    /// 快照像素高度（px）。
    pub height: u32,
    /// RGBA8 紧凑像素缓冲（长度应不少于 `width * height * 4`）。
    pub rgba: Vec<u8>,
}

impl TearOutFrameSnapshot {
    /// 构造并校验 RGBA8 帧快照；当尺寸为 0 或缓冲长度不足时返回 `None`。
    #[must_use]
    pub fn new(width: u32, height: u32, rgba: Vec<u8>) -> Option<Self> {
        let expected = (width as usize)
            .checked_mul(height as usize)?
            .checked_mul(4)?;
        if expected == 0 || rgba.len() < expected {
            return None;
        }
        Some(Self {
            width,
            height,
            rgba,
        })
    }
}

/// 拖拽过程中的实时修饰键状态。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct WorkspaceDragModifiers {
    /// 是否按住 `Ctrl` 键（复制模式；单例目标自动退化为移动）。
    pub ctrl: bool,
    /// 是否按住 `Alt` 键（嵌套工作台停靠模式）。
    pub alt: bool,
    /// 是否按住 `Shift` 键。
    pub shift: bool,
}

impl WorkspaceDragModifiers {
    /// 转换为底层停靠会话使用的 [`DockDragModifiers`]。
    #[must_use]
    pub const fn to_dock_modifiers(self) -> DockDragModifiers {
        DockDragModifiers { alt: self.alt }
    }
}

/// 参与多窗实时停靠会话的单个窗口描述。
#[derive(Clone, Debug)]
pub struct WorkspaceWindowDescriptor {
    /// 窗口唯一标识。
    pub window_id: WorkspaceWindowId,
    /// 是否为主窗口。
    pub is_main_window: bool,
    /// 窗口在统一逻辑坐标系下的外框矩形（dp）。
    pub bounds: LayoutRect,
    /// 窗口当前工作区快照。
    pub workspace: Workspace,
    /// 窗口布局度量（标签栏高度与嵌套内缩）。
    pub metrics: SnapshotLayoutMetrics,
    /// 可选的 OS 原生窗口句柄（Windows `HWND` / X11 `Window`，供 OS Z 序短路校验）。
    pub native_handle: Option<isize>,
}

impl WorkspaceWindowDescriptor {
    /// 构造标准窗口描述。
    #[must_use]
    pub fn new(
        window_id: WorkspaceWindowId,
        is_main_window: bool,
        bounds: LayoutRect,
        workspace: Workspace,
        metrics: SnapshotLayoutMetrics,
    ) -> Self {
        Self {
            window_id,
            is_main_window,
            bounds,
            workspace,
            metrics,
            native_handle: None,
        }
    }

    /// 绑定 OS 原生窗口句柄（用于 OS 顶层 Z 序探测与遮挡短路）。
    #[must_use]
    pub const fn with_native_handle(mut self, native_handle: Option<isize>) -> Self {
        self.native_handle = native_handle;
        self
    }

    /// 转换为实时停靠引擎使用的 [`LiveWindowEntry`]。
    #[must_use]
    pub fn into_live_entry(self) -> LiveWindowEntry {
        LiveWindowEntry::new(
            self.window_id,
            self.is_main_window,
            self.bounds,
            self.workspace,
            self.metrics,
        )
        .with_native_handle(self.native_handle)
    }
}

/// 框架唯一拖拽协调器下发给非工作区幽灵窗宿主的结构化指令（供 ADR-0105 `DragProxy` 使用）。
#[derive(Clone, Debug, PartialEq)]
pub struct GhostWindowDirective {
    /// 强类型幽灵窗用途（`DragProxy`）。
    pub purpose: GhostPurpose,
    /// 是否显示。
    pub visible: bool,
    /// 目标屏幕逻辑矩形（dp）。
    pub rect: LayoutRect,
    /// 幽灵窗标题。
    pub title: String,
    /// 关联的无焦点拖拽反馈胶囊规格。
    pub hud_spec: Option<DragFeedbackHudSpec>,
    /// 编译后的胶囊布局。
    pub hud_layout: Option<DragFeedbackHudLayout>,
    /// 可选真实帧像素快照。
    pub snapshot: Option<TearOutFrameSnapshot>,
}

/// 标题栏空白区拖动的分流结论（ADR-0054 / ADR-0067）。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TitleBarDragAction {
    /// 仅剩单窗时：交由 OS 原生移动，保留系统贴边分屏与 Snap Layout。
    OsNativeMove,
    /// 存在多个工作区窗口时：走应用内指针捕获并直连 `LiveTabDragSession::begin_whole_window` 实时停靠。
    LiveWholeWindowDock,
}

/// `Alt+Tab` 或焦点切换的目标分类。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum FocusSwitchTarget {
    /// 焦点未切换，仍停留在当前窗口。
    #[default]
    SameWindow,
    /// 焦点切换至本应用的其他存活窗口（Tab/整窗/数据拖拽均保持存活）。
    AppWindow(WorkspaceWindowId),
    /// 焦点切换至第三方外部程序（数据拖拽保持存活；Tab/整窗松手安全取消回滚）。
    ExternalProcess,
}

/// 拖拽被异常看门狗中断并回滚的具体原因。
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum DragCancelReason {
    /// 用户按下 `Esc` 键取消。
    EscapeKey,
    /// 左键拖动期间点击鼠标右键取消。
    RightButtonCancel,
    /// 收到 `WM_CAPTURECHANGED` 失去原生指针捕获。
    CaptureLost,
    /// `16ms` 轮询检测到物理左键已松手（补漏丢弃的 `WM_LBUTTONUP`）。
    PhysicalButtonReleased,
    /// 来源窗口或目标副窗在拖拽中途被关闭。
    TargetWindowClosed(WorkspaceWindowId),
    /// 系统发生锁屏。
    ScreenLocked,
    /// 显示器 DPI 缩放比发生突变。
    DpiChanged {
        /// 起拖时基准 DPI 缩放比。
        previous: f32,
        /// 突变后的当前 DPI 缩放比。
        current: f32,
    },
    /// `SplitResizeDrag` 期间窗口失焦，立即回滚分屏权重。
    SplitResizeFocusLost,
    /// `Alt+Tab` 切换至第三方外部程序后松手，安全取消并回滚。
    AltTabExternalCancel,
}

/// `16ms` 异常中断看门狗单次轮询输入。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WatchdogTickInput {
    /// 当前单调时间戳（毫秒）。
    pub now_ms: u64,
    /// 是否按下 `Esc`。
    pub escape_pressed: bool,
    /// 左键拖动中是否点击了右键。
    pub right_button_clicked: bool,
    /// 是否收到 `WM_CAPTURECHANGED`。
    pub capture_lost: bool,
    /// 物理左键当前是否仍处于按下状态（默认 `true`）。
    pub left_button_physically_down: bool,
    /// 若某窗口中途关闭，传入被关闭窗口标识。
    pub closed_window: Option<WorkspaceWindowId>,
    /// 系统是否锁屏。
    pub screen_locked: bool,
    /// 当前显示器 DPI 缩放比（若变化超过容差则触发取消）。
    pub dpi_scale: Option<f32>,
    /// 当前焦点切换状态（驱动 `Alt+Tab` 双分流与 `SplitResizeDrag` 失焦回滚）。
    pub focus_switch: FocusSwitchTarget,
}

impl WatchdogTickInput {
    /// 构造一切正常的看门狗采样输入（默认物理左键按住、无异常信号）。
    #[must_use]
    pub const fn healthy(now_ms: u64) -> Self {
        Self {
            now_ms,
            escape_pressed: false,
            right_button_clicked: false,
            capture_lost: false,
            left_button_physically_down: true,
            closed_window: None,
            screen_locked: false,
            dpi_scale: None,
            focus_switch: FocusSwitchTarget::SameWindow,
        }
    }
}

/// 看门狗单次巡检裁决结果。
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum WatchdogVerdict {
    /// 拖拽会话健康，继续保持存活。
    KeepAlive,
    /// 检测到异常中断，立即取消并回滚至冻结基准态。
    CancelAndRollback(DragCancelReason),
}

/// `16ms` 异常中断看门狗状态机。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DragWatchdog {
    interval_ms: u64,
    last_poll_ms: u64,
    baseline_dpi_scale: f32,
    external_focus_tainted: bool,
}

impl Default for DragWatchdog {
    fn default() -> Self {
        Self::new(DEFAULT_WATCHDOG_INTERVAL_MS)
    }
}

impl DragWatchdog {
    /// 以指定轮询周期（默认 `16ms`）构造看门狗。
    #[must_use]
    pub const fn new(interval_ms: u64) -> Self {
        Self {
            interval_ms: if interval_ms == 0 {
                DEFAULT_WATCHDOG_INTERVAL_MS
            } else {
                interval_ms
            },
            last_poll_ms: 0,
            baseline_dpi_scale: 1.0,
            external_focus_tainted: false,
        }
    }

    /// 返回看门狗轮询周期（毫秒，默认 `16`）。
    #[must_use]
    pub const fn interval_ms(&self) -> u64 {
        self.interval_ms
    }

    /// 重置看门狗基准状态（每次开启新拖拽会话时调用）。
    pub fn arm(&mut self, now_ms: u64, dpi_scale: f32) {
        self.last_poll_ms = now_ms;
        self.baseline_dpi_scale = if dpi_scale.is_finite() && dpi_scale > 0.0 {
            dpi_scale
        } else {
            1.0
        };
        self.external_focus_tainted = false;
    }

    /// 清除看门狗状态（拖拽结束或取消时调用）。
    pub fn disarm(&mut self) {
        self.external_focus_tainted = false;
    }

    /// 当前是否因 `Alt+Tab` 切至第三方进程而被标记为松手安全取消态。
    #[must_use]
    pub const fn is_external_focus_tainted(&self) -> bool {
        self.external_focus_tainted
    }

    /// 判断距上次巡检是否已到达 `16ms` 轮询窗口。
    #[must_use]
    pub const fn should_poll(&self, now_ms: u64) -> bool {
        now_ms.saturating_sub(self.last_poll_ms) >= self.interval_ms
    }

    /// 执行异常中断巡检，覆盖全部 8 类异常与 `Alt+Tab` 双分流规则。
    pub fn poll(
        &mut self,
        active: ActiveDragKind,
        source_window: Option<WorkspaceWindowId>,
        target_window: Option<WorkspaceWindowId>,
        input: WatchdogTickInput,
    ) -> WatchdogVerdict {
        if !active.is_active() {
            return WatchdogVerdict::KeepAlive;
        }

        // 1. Esc 键立即取消。
        if input.escape_pressed {
            return WatchdogVerdict::CancelAndRollback(DragCancelReason::EscapeKey);
        }

        // 2. 左键拖动中点击右键立即取消。
        if input.right_button_clicked {
            return WatchdogVerdict::CancelAndRollback(DragCancelReason::RightButtonCancel);
        }

        // 3. WM_CAPTURECHANGED 失去捕获立即取消。
        if input.capture_lost {
            return WatchdogVerdict::CancelAndRollback(DragCancelReason::CaptureLost);
        }

        // 4. 锁屏立即取消。
        if input.screen_locked {
            return WatchdogVerdict::CancelAndRollback(DragCancelReason::ScreenLocked);
        }

        // 5. DPI 突变立即取消。
        if let Some(current_dpi) = input.dpi_scale
            && current_dpi.is_finite()
            && current_dpi > 0.0
            && (current_dpi - self.baseline_dpi_scale).abs() > 1e-3
        {
            return WatchdogVerdict::CancelAndRollback(DragCancelReason::DpiChanged {
                previous: self.baseline_dpi_scale,
                current: current_dpi,
            });
        }

        // 6. 来源窗口或目标副窗中途关闭立即取消。
        if let Some(closed_id) = input.closed_window
            && (source_window == Some(closed_id) || target_window == Some(closed_id))
        {
            return WatchdogVerdict::CancelAndRollback(DragCancelReason::TargetWindowClosed(
                closed_id,
            ));
        }

        // 7. SplitResizeDrag 与 MarqueeSelect 任何失焦均立即回滚，绝不保留半拖分隔条或卡框。
        if matches!(
            active,
            ActiveDragKind::SplitResizeDrag { .. } | ActiveDragKind::MarqueeSelect { .. }
        ) && input.focus_switch != FocusSwitchTarget::SameWindow
        {
            return WatchdogVerdict::CancelAndRollback(DragCancelReason::SplitResizeFocusLost);
        }

        // 8. Alt+Tab 焦点切换双分流：
        // - 切至本应用其他窗口：清除外部污染标记，保持存活；
        // - 切至第三方程序：DataDrag 保持存活以支持跨程序投递；TabDrag / WindowDrag 标记污染，松手安全取消回滚。
        match input.focus_switch {
            FocusSwitchTarget::SameWindow | FocusSwitchTarget::AppWindow(_) => {
                self.external_focus_tainted = false;
            }
            FocusSwitchTarget::ExternalProcess => {
                if matches!(
                    active,
                    ActiveDragKind::TabDrag { .. } | ActiveDragKind::WindowDrag { .. }
                ) {
                    self.external_focus_tainted = true;
                }
            }
        }

        // 16ms 左键物理松手补漏（若已被第三方 Alt+Tab 污染则以 AltTabExternalCancel 归因）。
        if self.should_poll(input.now_ms) {
            self.last_poll_ms = input.now_ms;
            if !input.left_button_physically_down {
                if self.external_focus_tainted {
                    return WatchdogVerdict::CancelAndRollback(
                        DragCancelReason::AltTabExternalCancel,
                    );
                }
                return WatchdogVerdict::CancelAndRollback(
                    DragCancelReason::PhysicalButtonReleased,
                );
            }
        } else if self.external_focus_tainted && !input.left_button_physically_down {
            return WatchdogVerdict::CancelAndRollback(DragCancelReason::AltTabExternalCancel);
        }

        WatchdogVerdict::KeepAlive
    }
}

/// 活跃分屏分隔条拖拽内部会话状态（供看门狗失焦立即回滚）。
#[derive(Clone, Debug)]
struct ActiveSplitResizeSession {
    window_id: WorkspaceWindowId,
    split_id: WorkspaceNodeId,
    divider_index: usize,
    baseline_weights: Vec<f64>,
    preview_weights: Vec<f64>,
}

/// 框架唯一工作区拖拽协调器。
///
/// 统一驱动进程级 [`DragSessionArbitrator`]、单一权威实时停靠状态机 [`LiveTabDragSession`]
/// （覆盖标签页、色彩组与整窗标题栏停靠）、分屏分隔条回滚、非工作区 `GhostPurpose::DragProxy`
/// 与 `16ms` 异常中断看门狗（[`DragWatchdog`]）。
pub struct WorkspaceDragCoordinator {
    arbitrator: DragSessionArbitrator,
    motion_policy: MotionPolicy,
    monitor_bounds: Vec<Rect>,
    watchdog: DragWatchdog,
    /// OS 顶层窗口 Z 序探测后端（默认真实平台，支持测试注入 `VirtualPlatformDnD`）。
    drag_probe: Arc<dyn PlatformDragProbe>,
    /// 拖拽期间需排除在 OS Z 序探测之外的原生句柄（源窗、拆出临时窗、幽灵窗与隐藏复用窗）。
    excluded_native_handles: Vec<isize>,
    live_tab_drag: Option<LiveTabDragSession>,
    last_live_rollback: Option<LiveTabDragStep>,
    /// 最近一次实时停靠提交或取消回滚后的最终多窗工作区快照（含松手写入的 1 条原子撤销记录）。
    last_live_windows: Option<Vec<LiveWindowEntry>>,
    split_resize: Option<ActiveSplitResizeSession>,
    last_ghost_directive: Option<GhostWindowDirective>,
    last_cancel_reason: Option<DragCancelReason>,
    tear_out_snapshot: Option<TearOutFrameSnapshot>,
    /// 单次实时拖拽内吸回后暂隐藏挂起的临时拆出原生窗口 ID（再次拉出直接复显复用）。
    hidden_temp_window_id: Option<PlatformWindowId>,
    /// 当前实时拖拽会话中已拆出（或复显）的临时工作区窗口 ID（用于松手停留在拆出态时激活新窗）。
    detached_temp_workspace_window: Option<WorkspaceWindowId>,
}

impl fmt::Debug for WorkspaceDragCoordinator {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("WorkspaceDragCoordinator")
            .field("arbitrator", &self.arbitrator)
            .field("motion_policy", &self.motion_policy)
            .field("monitor_bounds", &self.monitor_bounds)
            .field("watchdog", &self.watchdog)
            .field("excluded_native_handles", &self.excluded_native_handles)
            .field("live_tab_drag", &self.live_tab_drag.is_some())
            .field("split_resize", &self.split_resize.is_some())
            .field("hidden_temp_window_id", &self.hidden_temp_window_id)
            .field(
                "detached_temp_workspace_window",
                &self.detached_temp_workspace_window,
            )
            .finish()
    }
}

impl Default for WorkspaceDragCoordinator {
    fn default() -> Self {
        Self::new()
    }
}

impl WorkspaceDragCoordinator {
    /// 创建处于空闲态的框架唯一拖拽协调器。
    #[must_use]
    pub fn new() -> Self {
        Self {
            arbitrator: DragSessionArbitrator::new(),
            motion_policy: MotionPolicy::normal(),
            monitor_bounds: Vec::new(),
            watchdog: DragWatchdog::default(),
            drag_probe: Arc::new(NativePlatformDragProbe),
            excluded_native_handles: Vec::new(),
            live_tab_drag: None,
            last_live_rollback: None,
            last_live_windows: None,
            split_resize: None,
            last_ghost_directive: None,
            last_cancel_reason: None,
            tear_out_snapshot: None,
            hidden_temp_window_id: None,
            detached_temp_workspace_window: None,
        }
    }

    /// 注入自定义 OS Z 序与拖拽探测后端（默认走 `NativePlatformDragProbe`，测试可注入 `VirtualPlatformDnD`）。
    pub fn set_drag_probe(&mut self, probe: Arc<dyn PlatformDragProbe>) {
        self.drag_probe = probe;
    }

    /// 读取当前绑定的 OS Z 序探测后端。
    #[must_use]
    pub fn drag_probe(&self) -> &Arc<dyn PlatformDragProbe> {
        &self.drag_probe
    }

    /// 设置需在 OS Z 序探测中跳过的原生窗口句柄列表（如幽灵窗、原生弹窗、拆出临时窗、隐藏复用窗）。
    pub fn set_excluded_native_handles(&mut self, handles: Vec<isize>) {
        self.excluded_native_handles = handles;
    }

    /// 读取当前 OS Z 序探测排除的原生窗口句柄列表。
    #[must_use]
    pub fn excluded_native_handles(&self) -> &[isize] {
        &self.excluded_native_handles
    }

    /// 设置全局动效策略。
    pub fn set_motion_policy(&mut self, policy: MotionPolicy) {
        self.motion_policy = policy;
    }

    /// 获取当前动效策略。
    #[must_use]
    pub const fn motion_policy(&self) -> MotionPolicy {
        self.motion_policy
    }

    /// 设置多显示器工作区矩形列表。
    pub fn set_monitor_bounds(&mut self, bounds: Vec<Rect>) {
        self.monitor_bounds = bounds;
    }

    /// 返回当前进程级唯一激活拖拽类别。
    #[must_use]
    pub const fn active_drag_kind(&self) -> ActiveDragKind {
        self.arbitrator.active()
    }

    /// 返回进程级拖拽互斥仲裁器只读引用。
    #[must_use]
    pub const fn arbitrator(&self) -> &DragSessionArbitrator {
        &self.arbitrator
    }

    /// 返回看门狗状态只读引用。
    #[must_use]
    pub const fn watchdog(&self) -> &DragWatchdog {
        &self.watchdog
    }

    /// 拖拽期间是否应自动暂停悬停预览与试听（降噪状态）。
    #[must_use]
    pub const fn is_hover_preview_suppressed(&self) -> bool {
        self.arbitrator.is_active()
    }

    /// 返回最近一次驱动非工作区 `DragProxy` 的幽灵窗指令。
    #[must_use]
    pub fn ghost_directive(&self) -> Option<&GhostWindowDirective> {
        self.last_ghost_directive.as_ref()
    }

    /// 注入或清除拖出瞬间捕获的源视图真实帧快照。
    pub fn set_tear_out_frame_snapshot(&mut self, snapshot: Option<TearOutFrameSnapshot>) {
        self.tear_out_snapshot = snapshot;
    }

    /// 查询当前缓存的源视图真实帧快照。
    #[must_use]
    pub fn tear_out_frame_snapshot(&self) -> Option<&TearOutFrameSnapshot> {
        self.tear_out_snapshot.as_ref()
    }

    /// 返回最近一次异常看门狗触发的取消原因（正常完成或未取消时为 `None`）。
    #[must_use]
    pub const fn last_cancel_reason(&self) -> Option<DragCancelReason> {
        self.last_cancel_reason
    }

    /// 返回当前实时停靠会话中冻结的目标基准快照（用于断言基准树永不随试停变形）。
    #[must_use]
    pub fn frozen_baseline_snapshot(&self) -> Option<&BaselineHitSnapshot> {
        self.live_tab_drag
            .as_ref()
            .and_then(LiveTabDragSession::frozen_target_snapshot)
    }

    /// 启动数据拖拽会话（与工作区拖拽严格进程级互斥）。
    pub fn begin_data_drag(
        &mut self,
        source_window: Option<WorkspaceWindowId>,
        is_external: bool,
        now_ms: u64,
        dpi_scale: f32,
    ) -> Result<(), DragConflict> {
        let kind = ActiveDragKind::DataDrag {
            source_window,
            is_external,
        };
        self.arbitrator.try_begin(kind)?;
        self.last_cancel_reason = None;
        self.watchdog.arm(now_ms, dpi_scale);
        Ok(())
    }

    /// 结束当前数据拖拽会话。
    pub fn end_data_drag(&mut self) -> bool {
        let kind = self.arbitrator.active();
        if kind.is_data_drag() {
            let ended = self.arbitrator.end(kind);
            if ended {
                self.watchdog.disarm();
            }
            ended
        } else {
            false
        }
    }

    /// 启动容器内二维橡皮筋框选会话（与数据拖拽及工作区停靠严格互斥，受看门狗保护）。
    pub fn begin_marquee_select(
        &mut self,
        window_id: WorkspaceWindowId,
        region_id: u64,
        now_ms: u64,
        dpi_scale: f32,
    ) -> Result<(), DragConflict> {
        self.arbitrator.begin_marquee_select(window_id, region_id)?;
        self.last_cancel_reason = None;
        self.watchdog.arm(now_ms, dpi_scale);
        Ok(())
    }

    /// 正常提交结束当前橡皮筋框选会话并解除看门狗武装。
    pub fn finish_marquee_select(&mut self, window_id: WorkspaceWindowId, region_id: u64) -> bool {
        let ended = self.arbitrator.finish_marquee_select(window_id, region_id);
        if ended {
            self.watchdog.disarm();
        }
        ended
    }

    /// 取消当前活跃的橡皮筋框选会话并记录取消原因。
    pub fn cancel_marquee_select(&mut self, reason: DragCancelReason) -> bool {
        if self.arbitrator.active().is_marquee_select() {
            let _ = self.cancel_with_reason(reason);
            true
        } else {
            false
        }
    }

    /// 启动分屏分隔条拖动会话并记录冻结基准权重，供看门狗失焦立即回滚。
    pub fn begin_split_resize(
        &mut self,
        window_id: WorkspaceWindowId,
        split_id: WorkspaceNodeId,
        divider_index: usize,
        baseline_weights: Vec<f64>,
        now_ms: u64,
        dpi_scale: f32,
    ) -> Result<(), DragConflict> {
        let kind = ActiveDragKind::SplitResizeDrag {
            window_id,
            split_id,
            divider_index,
        };
        self.arbitrator.try_begin(kind)?;
        self.last_cancel_reason = None;
        self.watchdog.arm(now_ms, dpi_scale);
        self.split_resize = Some(ActiveSplitResizeSession {
            window_id,
            split_id,
            divider_index,
            preview_weights: baseline_weights.clone(),
            baseline_weights,
        });
        Ok(())
    }

    /// 更新分屏分隔条拖动中的预览权重。
    pub fn update_split_resize(&mut self, preview_weights: Vec<f64>) {
        if let Some(session) = self.split_resize.as_mut() {
            session.preview_weights = preview_weights;
        }
    }

    /// 返回当前分屏拖拽会话的基线权重（供失焦或取消时回滚恢复）。
    #[must_use]
    pub fn split_resize_baseline_weights(&self) -> Option<&[f64]> {
        self.split_resize
            .as_ref()
            .map(|s| s.baseline_weights.as_slice())
    }

    /// 查询当前分屏拖动中的生效权重（取消回滚后返回 `None`）。
    #[must_use]
    pub fn split_resize_preview_weights(&self) -> Option<&[f64]> {
        self.split_resize
            .as_ref()
            .map(|s| s.preview_weights.as_slice())
    }

    /// 正常松手提交分屏分隔条拖动，返回最终提交的权重向量。
    pub fn commit_split_resize(&mut self) -> Option<Vec<f64>> {
        let session = self.split_resize.take()?;
        let _ = self.arbitrator.end(ActiveDragKind::SplitResizeDrag {
            window_id: session.window_id,
            split_id: session.split_id,
            divider_index: session.divider_index,
        });
        self.watchdog.disarm();
        Some(session.preview_weights)
    }

    /// 执行 `16ms` 看门狗巡检；一旦裁决取消则立即回滚全部会话状态并清理幽灵窗指令。
    pub fn tick_watchdog(&mut self, input: WatchdogTickInput) -> WatchdogVerdict {
        let active = self.arbitrator.active();
        if !active.is_active() {
            return WatchdogVerdict::KeepAlive;
        }
        let (source_window, mut target_window) = self.active_source_and_target_windows();
        if let Some(closed_id) = input.closed_window
            && self
                .live_tab_drag
                .as_ref()
                .is_some_and(|live| live.windows().iter().any(|w| w.window_id == closed_id))
            && source_window != Some(closed_id)
        {
            target_window = Some(closed_id);
        }
        let verdict = self
            .watchdog
            .poll(active, source_window, target_window, input);
        if let WatchdogVerdict::CancelAndRollback(reason) = verdict {
            let _ = self.cancel_with_reason(reason);
        }
        verdict
    }

    /// 主动取消当前任意活跃拖拽并回滚全部实时停靠与幽灵窗状态，返回被取消前的会话类别。
    pub fn cancel_active_drag(&mut self, reason: DragCancelReason) -> ActiveDragKind {
        self.cancel_with_reason(reason)
    }

    /// 将非工作区通用元素拖拽产出的幽灵窗指令同步到 [`MultiWindowCoordinator`]（ADR-0105 `DragProxy`）。
    pub fn sync_ghost_to_multi_window<A: Application>(
        &self,
        source_window: PlatformWindowId,
        coordinator: &mut MultiWindowCoordinator<A>,
    ) {
        let Some(directive) = &self.last_ghost_directive else {
            coordinator.clear_drag_feedback_hud();
            coordinator.close_drag_proxy_ghost_window();
            return;
        };
        if !directive.visible {
            coordinator.clear_drag_feedback_hud();
            return;
        }
        let screen_rect = ScreenRect::new(
            directive.rect.x.round() as i32,
            directive.rect.y.round() as i32,
            directive.rect.width.round().max(1.0) as u32,
            directive.rect.height.round().max(1.0) as u32,
        );
        coordinator.set_active_drag_hud(directive.hud_spec.clone());
        coordinator.set_active_tear_out_snapshot(directive.snapshot.clone());
        coordinator.sync_drag_proxy_ghost_state_with_purpose(
            source_window,
            &directive.title,
            screen_rect,
            true,
            directive.purpose,
        );
    }

    // ========================================================================
    // 单一权威实时停靠状态机入口（ADR-0050 / ADR-0054 / ADR-0067）
    // ========================================================================

    /// 启动浏览器式实时 Tab 拆窗/吸回与无预览实时停靠会话。
    pub fn begin_live_tab_drag(
        &mut self,
        windows_top_to_bottom: Vec<LiveWindowEntry>,
        params: LiveTabDragStartParams,
        policy: DragPolicy,
        now_ms: u64,
        dpi_scale: f32,
    ) -> Result<LiveTabDragPhase, WorkspaceDragStartError> {
        let kind = ActiveDragKind::TabDrag {
            source_window: params.source_window,
            slot_id: params.slot_id,
            duplicate: params.duplicate_requested && !params.is_singleton,
        };
        self.arbitrator
            .try_begin(kind)
            .map_err(WorkspaceDragStartError::Conflict)?;

        let session = match LiveTabDragSession::begin(windows_top_to_bottom, params, policy) {
            Ok(session) => session,
            Err(LiveTabDragError::WindowNotFound(w)) => {
                let _ = self.arbitrator.force_cancel();
                return Err(WorkspaceDragStartError::WindowNotFound(w));
            }
            Err(LiveTabDragError::SlotNotFound(slot)) => {
                let _ = self.arbitrator.force_cancel();
                return Err(WorkspaceDragStartError::Workspace(
                    WorkspaceError::SlotNotFound(slot),
                ));
            }
            Err(LiveTabDragError::Workspace(err)) => {
                let _ = self.arbitrator.force_cancel();
                return Err(WorkspaceDragStartError::Workspace(err));
            }
        };

        let initial_phase = session
            .phase()
            .cloned()
            .expect("live tab drag session must start with a phase");
        self.split_resize = None;
        self.last_ghost_directive = None;
        self.last_cancel_reason = None;
        self.last_live_rollback = None;
        self.last_live_windows = None;
        self.watchdog.arm(now_ms, dpi_scale);
        self.live_tab_drag = Some(session);
        Ok(initial_phase)
    }

    /// 启动整组标签色彩组实时重排、拆窗与跨窗/同窗停靠会话。
    #[expect(
        clippy::too_many_arguments,
        reason = "keep public drag entry signature aligned with session begin"
    )]
    pub fn begin_live_color_group_drag(
        &mut self,
        windows_top_to_bottom: Vec<LiveWindowEntry>,
        source_window: WorkspaceWindowId,
        color_group_id: ColorGroupId,
        cursor: Point2D,
        next_window_id: u64,
        policy: DragPolicy,
        now_ms: u64,
        dpi_scale: f32,
    ) -> Result<LiveTabDragPhase, WorkspaceDragStartError> {
        let kind = ActiveDragKind::TabDrag {
            source_window,
            slot_id: SlotId::new(color_group_id.raw()),
            duplicate: false,
        };
        self.arbitrator
            .try_begin(kind)
            .map_err(WorkspaceDragStartError::Conflict)?;

        let session = match LiveTabDragSession::begin_color_group(
            windows_top_to_bottom,
            source_window,
            color_group_id,
            cursor,
            next_window_id,
            policy,
        ) {
            Ok(session) => session,
            Err(LiveTabDragError::WindowNotFound(w)) => {
                let _ = self.arbitrator.force_cancel();
                return Err(WorkspaceDragStartError::WindowNotFound(w));
            }
            Err(LiveTabDragError::SlotNotFound(slot)) => {
                let _ = self.arbitrator.force_cancel();
                return Err(WorkspaceDragStartError::Workspace(
                    WorkspaceError::SlotNotFound(slot),
                ));
            }
            Err(LiveTabDragError::Workspace(err)) => {
                let _ = self.arbitrator.force_cancel();
                return Err(WorkspaceDragStartError::Workspace(err));
            }
        };

        let initial_phase = session
            .phase()
            .cloned()
            .expect("live color group drag session must start with a phase");
        self.split_resize = None;
        self.last_ghost_directive = None;
        self.last_cancel_reason = None;
        self.last_live_rollback = None;
        self.last_live_windows = None;
        self.watchdog.arm(now_ms, dpi_scale);
        self.live_tab_drag = Some(session);
        Ok(initial_phase)
    }

    /// 启动整窗标题栏实时停靠会话（ADR-0067）。
    ///
    /// 直接进入 [`LiveTabDragPhase::DetachedLiveWindow`] 阶段，复用冻结基准树、
    /// `12dp` 退出滞回带、试停期隐藏复用与整窗多形态打包规则，无 `500ms` 延迟与半透明遮罩。
    #[expect(
        clippy::too_many_arguments,
        reason = "keep public drag entry signature aligned with session begin"
    )]
    pub fn begin_live_whole_window_drag(
        &mut self,
        windows_top_to_bottom: Vec<LiveWindowEntry>,
        source_window: WorkspaceWindowId,
        press_cursor: Point2D,
        next_window_id: u64,
        policy: DragPolicy,
        now_ms: u64,
        dpi_scale: f32,
    ) -> Result<LiveTabDragPhase, WorkspaceDragStartError> {
        let kind = ActiveDragKind::WindowDrag { source_window, dockable: true };
        self.arbitrator
            .try_begin(kind)
            .map_err(WorkspaceDragStartError::Conflict)?;

        let session = match LiveTabDragSession::begin_whole_window(
            windows_top_to_bottom,
            source_window,
            press_cursor,
            next_window_id,
            policy,
        ) {
            Ok(session) => session,
            Err(LiveTabDragError::WindowNotFound(w)) => {
                let _ = self.arbitrator.force_cancel();
                return Err(WorkspaceDragStartError::WindowNotFound(w));
            }
            Err(LiveTabDragError::SlotNotFound(slot)) => {
                let _ = self.arbitrator.force_cancel();
                return Err(WorkspaceDragStartError::Workspace(
                    WorkspaceError::SlotNotFound(slot),
                ));
            }
            Err(LiveTabDragError::Workspace(err)) => {
                let _ = self.arbitrator.force_cancel();
                return Err(WorkspaceDragStartError::Workspace(err));
            }
        };

        let initial_phase = session
            .phase()
            .cloned()
            .expect("live whole window drag session must start with a phase");
        self.split_resize = None;
        self.last_ghost_directive = None;
        self.last_cancel_reason = None;
        self.last_live_rollback = None;
        self.last_live_windows = None;
        self.watchdog.arm(now_ms, dpi_scale);
        self.live_tab_drag = Some(session);
        Ok(initial_phase)
    }

    /// 构造实时拖拽期间的 OS 顶层窗口约束提示，自动排除拆出活窗与试停期隐藏窗口句柄。
    fn compute_live_tab_drag_os_hint(
        drag_probe: &dyn PlatformDragProbe,
        excluded_native_handles: &[isize],
        session: &LiveTabDragSession,
        cursor: Point2D,
    ) -> OsTopmostWindowHint {
        let detached_win_id = match session.phase() {
            Some(LiveTabDragPhase::DetachedLiveWindow { live_window_id, .. }) => {
                Some(*live_window_id)
            }
            _ => None,
        };
        let hidden_ids = session.hidden_window_ids();
        let mut extra_excluded = Vec::new();
        for &hidden_id in &hidden_ids {
            if let Some(hidden_entry) = session.hidden_window(hidden_id)
                && let Some(h) = hidden_entry.native_handle
            {
                extra_excluded.push(h);
            }
        }
        let mut candidate_handles = Vec::new();
        for entry in session.windows() {
            if detached_win_id == Some(entry.window_id) || hidden_ids.contains(&entry.window_id) {
                if let Some(h) = entry.native_handle {
                    extra_excluded.push(h);
                }
            } else {
                candidate_handles.push((entry.window_id, entry.native_handle));
            }
        }
        resolve_os_topmost_hint_with_probe(
            drag_probe,
            excluded_native_handles,
            cursor,
            &candidate_handles,
            &extra_excluded,
        )
    }

    /// 推进实时停靠拖拽（无外部时钟时启用即时驻留）。
    pub fn update_live_tab_drag(
        &mut self,
        cursor: Point2D,
        modifiers: WorkspaceDragModifiers,
    ) -> Option<LiveTabDragStep> {
        let session = self.live_tab_drag.as_mut()?;
        self.last_ghost_directive = None;

        let os_hint = Self::compute_live_tab_drag_os_hint(
            self.drag_probe.as_ref(),
            &self.excluded_native_handles,
            session,
            cursor,
        );
        session.set_os_topmost_hint(os_hint);
        session.update(cursor, modifiers.ctrl, modifiers.alt).ok()
    }

    /// 带单调时间戳推进实时停靠拖拽（支持可配置 `live_dock_dwell_ms` 防掠过迟滞与 OS Z 序短路）。
    pub fn update_live_tab_drag_at(
        &mut self,
        cursor: Point2D,
        modifiers: WorkspaceDragModifiers,
        now_ms: u64,
    ) -> Option<LiveTabDragStep> {
        let session = self.live_tab_drag.as_mut()?;
        self.last_ghost_directive = None;

        let os_hint = Self::compute_live_tab_drag_os_hint(
            self.drag_probe.as_ref(),
            &self.excluded_native_handles,
            session,
            cursor,
        );
        session
            .update_with_context(cursor, modifiers.ctrl, modifiers.alt, now_ms, os_hint)
            .ok()
    }

    /// 正常松手提交实时停靠拖拽，并保留最终多窗工作区快照（含 1 条原子撤销记录）供宿主同步。
    /// 若拖拽期间曾切至外部进程（Alt+Tab 污染），强制取消并原子回滚，返回 `None`。
    pub fn commit_live_tab_drag(&mut self) -> Option<LiveTabDragStep> {
        if self.watchdog.is_external_focus_tainted() {
            let _ = self.cancel_with_reason(DragCancelReason::AltTabExternalCancel);
            return None;
        }
        let mut session = self.live_tab_drag.take()?;
        let _ = self.arbitrator.force_cancel();
        self.watchdog.disarm();
        self.last_ghost_directive = None;
        let step = session.commit().ok()?;
        self.last_live_windows = Some(session.windows().to_vec());
        Some(step)
    }

    /// 主动取消实时停靠拖拽并原子回滚到起拖前完整多窗拓扑快照。
    pub fn cancel_live_tab_drag(&mut self, reason: DragCancelReason) -> Option<LiveTabDragStep> {
        let _ = self.cancel_with_reason(reason);
        self.last_live_rollback.take()
    }

    /// 取出最近一次由取消/看门狗触发的实时拖拽原子回滚结果。
    pub fn take_last_live_rollback(&mut self) -> Option<LiveTabDragStep> {
        self.last_live_rollback.take()
    }

    /// 只读查询最近一次实时停靠提交或取消回滚后的多窗工作区快照。
    #[must_use]
    pub fn last_live_windows(&self) -> Option<&[LiveWindowEntry]> {
        self.last_live_windows.as_deref()
    }

    /// 取出最近一次实时停靠提交或取消回滚后的多窗工作区快照。
    pub fn take_last_live_windows(&mut self) -> Option<Vec<LiveWindowEntry>> {
        self.last_live_windows.take()
    }

    /// 只读访问当前活跃的实时停靠拖拽会话。
    #[must_use]
    pub fn live_tab_drag_session(&self) -> Option<&LiveTabDragSession> {
        self.live_tab_drag.as_ref()
    }

    /// 返回当前实时停靠拖拽阶段。
    #[must_use]
    pub fn live_tab_drag_phase(&self) -> Option<&LiveTabDragPhase> {
        self.live_tab_drag
            .as_ref()
            .and_then(LiveTabDragSession::phase)
    }

    /// 返回当前目标窗口内部的极简边缘分屏 / 中心合入 / `Alt` 嵌套落点描述（无任何预览遮罩）。
    #[must_use]
    pub fn live_dock_indicator(&self) -> Option<&LiveDockIndicator> {
        match self.live_tab_drag_phase()? {
            LiveTabDragPhase::DetachedLiveWindow {
                hover_indicator, ..
            } => hover_indicator.as_ref(),
            LiveTabDragPhase::AttachedInTabStrip { .. } => None,
        }
    }

    /// 返回当前贴附态标签栏内的 `2px` 插入线逻辑矩形（垂直栏返回水平 `2px` 插入线）。
    #[must_use]
    pub fn live_insert_indicator(&self) -> Option<LayoutRect> {
        self.live_tab_drag
            .as_ref()
            .and_then(LiveTabDragSession::insert_indicator_rect)
    }

    /// 当前是否正处于实时停靠拖拽中。
    #[must_use]
    pub fn is_browser_live_tab_drag_active(&self) -> bool {
        self.live_tab_drag.is_some()
    }

    /// 按当前存活工作区窗口总数返回标题栏空白区拖动分流结论（ADR-0054 / ADR-0067）。
    #[must_use]
    pub const fn begin_titlebar_blank_drag(
        &self,
        _source_window: WorkspaceWindowId,
        live_window_count: usize,
    ) -> TitleBarDragAction {
        if live_window_count <= 1 {
            TitleBarDragAction::OsNativeMove
        } else {
            TitleBarDragAction::LiveWholeWindowDock
        }
    }

    /// 查询当前实时停靠会话中暂隐藏挂起待复用的临时原生窗口 ID。
    #[must_use]
    pub const fn hidden_temp_window_id(&self) -> Option<PlatformWindowId> {
        self.hidden_temp_window_id
    }

    /// 将包含隐藏/复显窗口指令的完整 [`LiveTabDragStep`] 同步到 [`MultiWindowCoordinator`]：
    /// - 执行 `step.hidden_windows`：仅隐藏（不销毁 Swapchain），并将对应 `hwnd` 加入 OS Z 序排除集；
    /// - 执行 `step.shown_windows`：复显对应窗口，并将对应 `hwnd` 移出 OS Z 序排除集；
    /// - 继续分发 `step.action`（新建/复用拆出窗、位移跟随、最终 commit/rollback 统一清理）。
    pub fn sync_live_tab_drag_step_to_multi_window<A: Application>(
        &mut self,
        step: &LiveTabDragStep,
        coordinator: &mut MultiWindowCoordinator<A>,
        window_map: &mut FxHashMap<WorkspaceWindowId, PlatformWindowId>,
        make_window_config: impl FnMut(WorkspaceWindowId, LayoutRect) -> WindowConfig,
    ) -> Option<WindowLaunchToken> {
        for ws_win_id in &step.hidden_windows {
            if let Some(&plat_id) = window_map.get(ws_win_id) {
                let _ = coordinator.set_target_window_visible(plat_id, false);
                if let Some(hwnd) = coordinator.window_hwnd(plat_id)
                    && !self.excluded_native_handles.contains(&hwnd)
                {
                    self.excluded_native_handles.push(hwnd);
                }
            }
        }
        for ws_win_id in &step.shown_windows {
            if let Some(&plat_id) = window_map.get(ws_win_id) {
                let _ = coordinator.set_target_window_visible(plat_id, true);
                if let Some(hwnd) = coordinator.window_hwnd(plat_id) {
                    self.excluded_native_handles.retain(|&h| h != hwnd);
                }
            }
        }
        let token = self.sync_live_tab_drag_to_multi_window(
            &step.action,
            coordinator,
            window_map,
            make_window_config,
        );
        if matches!(
            step.action,
            LiveTabDragAction::CommittedInPlace { .. }
                | LiveTabDragAction::CommittedEdgeOrNestDock { .. }
                | LiveTabDragAction::RolledBack { .. }
        ) {
            self.excluded_native_handles.clear();
        }
        token
    }

    /// 将单步 [`LiveTabDragAction`] 同步到 [`MultiWindowCoordinator`]。
    pub fn sync_live_tab_drag_to_multi_window<A: Application>(
        &mut self,
        action: &LiveTabDragAction,
        coordinator: &mut MultiWindowCoordinator<A>,
        window_map: &mut FxHashMap<WorkspaceWindowId, PlatformWindowId>,
        mut make_window_config: impl FnMut(WorkspaceWindowId, LayoutRect) -> WindowConfig,
    ) -> Option<WindowLaunchToken> {
        coordinator.clear_drag_feedback_hud();
        match action {
            LiveTabDragAction::DetachedToNewLiveWindow {
                new_window_id,
                new_window_bounds,
                ..
            } => {
                let x = new_window_bounds.x.round() as i32;
                let y = new_window_bounds.y.round() as i32;
                self.detached_temp_workspace_window = Some(*new_window_id);
                if let Some(reused_plat_id) = self.hidden_temp_window_id.take() {
                    window_map.insert(*new_window_id, reused_plat_id);
                    let _ = coordinator.set_target_window_outer_position(reused_plat_id, x, y);
                    let _ = coordinator.set_target_window_visible(reused_plat_id, true);
                    coordinator.set_cross_window_drag_excluded_window(Some(reused_plat_id));
                    return None;
                }
                let token = coordinator.allocate_launch_token();
                let mut cfg = make_window_config(*new_window_id, *new_window_bounds);
                cfg.launch_token = Some(token);
                cfg.ghost_purpose = None;
                cfg.role = WindowRole::Standard;
                cfg.floating_policy.no_activate = true;
                cfg.initial_position = Some((x, y));
                coordinator.queue_window(cfg);
                Some(token)
            }
            LiveTabDragAction::StartedSingleTabWindowMove {
                window_id,
                window_bounds,
                ..
            }
            | LiveTabDragAction::MovedLiveWindow {
                window_id,
                new_bounds: window_bounds,
                ..
            } => {
                if let Some(&plat_id) = window_map.get(window_id) {
                    let x = window_bounds.x.round() as i32;
                    let y = window_bounds.y.round() as i32;
                    let _ = coordinator.set_target_window_outer_position(plat_id, x, y);
                    coordinator.set_cross_window_drag_excluded_window(Some(plat_id));
                }
                None
            }
            LiveTabDragAction::ReattachedToTabStrip {
                destroyed_window_id,
                ..
            } => {
                if self.detached_temp_workspace_window == Some(*destroyed_window_id) {
                    self.detached_temp_workspace_window = None;
                    if let Some(plat_id) = window_map.remove(destroyed_window_id) {
                        if let Some(prev_hidden) = self.hidden_temp_window_id.replace(plat_id)
                            && prev_hidden != plat_id
                        {
                            let _ = coordinator.schedule_deferred_window_close(prev_hidden);
                        }
                        let _ = coordinator.set_target_window_visible(plat_id, false);
                    }
                } else if let Some(&plat_id) = window_map.get(destroyed_window_id) {
                    // 基线源窗试停期仅隐藏挂起复用，绝不移出 window_map 或加入延迟关窗队列。
                    let _ = coordinator.set_target_window_visible(plat_id, false);
                }
                coordinator.set_cross_window_drag_excluded_window(None);
                None
            }
            LiveTabDragAction::CommittedInPlace {
                active_window_id, ..
            } => {
                if let Some(hidden_plat_id) = self.hidden_temp_window_id.take() {
                    let _ = coordinator.schedule_deferred_window_close(hidden_plat_id);
                }
                let was_detached = self.detached_temp_workspace_window.take();
                if was_detached == Some(*active_window_id)
                    && let Some(&plat_id) = window_map.get(active_window_id)
                {
                    let _ = coordinator.activate_target_window(plat_id);
                }
                coordinator.set_cross_window_drag_excluded_window(None);
                None
            }
            LiveTabDragAction::CommittedEdgeOrNestDock {
                destroyed_window_id,
                ..
            } => {
                if let Some(hidden_plat_id) = self.hidden_temp_window_id.take() {
                    let _ = coordinator.schedule_deferred_window_close(hidden_plat_id);
                }
                self.detached_temp_workspace_window = None;
                if let Some(plat_id) = window_map.remove(destroyed_window_id) {
                    let _ = coordinator.schedule_deferred_window_close(plat_id);
                }
                coordinator.set_cross_window_drag_excluded_window(None);
                None
            }
            LiveTabDragAction::RolledBack {
                restored_window_ids,
                destroyed_temp_windows,
            } => {
                if let Some(hidden_plat_id) = self.hidden_temp_window_id.take() {
                    let _ = coordinator.schedule_deferred_window_close(hidden_plat_id);
                }
                self.detached_temp_workspace_window = None;
                for ws_win_id in destroyed_temp_windows {
                    if let Some(plat_id) = window_map.remove(ws_win_id) {
                        let _ = coordinator.schedule_deferred_window_close(plat_id);
                    }
                }
                for ws_win_id in restored_window_ids {
                    if let Some(&plat_id) = window_map.get(ws_win_id) {
                        let _ = coordinator.set_target_window_visible(plat_id, true);
                    }
                }
                coordinator.set_cross_window_drag_excluded_window(None);
                None
            }
            LiveTabDragAction::None | LiveTabDragAction::ReorderedInTabStrip { .. } => None,
        }
    }

    fn cancel_with_reason(&mut self, reason: DragCancelReason) -> ActiveDragKind {
        let prev = self.arbitrator.force_cancel();
        self.watchdog.disarm();
        if let Some(mut live) = self.live_tab_drag.take() {
            self.last_live_rollback = Some(live.cancel());
            self.last_live_windows = Some(live.windows().to_vec());
        }
        self.split_resize = None;
        self.last_ghost_directive = None;
        self.tear_out_snapshot = None;
        self.detached_temp_workspace_window = None;
        self.last_cancel_reason = Some(reason);
        prev
    }

    fn active_source_and_target_windows(
        &self,
    ) -> (Option<WorkspaceWindowId>, Option<WorkspaceWindowId>) {
        if let Some(live) = &self.live_tab_drag {
            let source = match self.arbitrator.active() {
                ActiveDragKind::TabDrag { source_window, .. }
                | ActiveDragKind::WindowDrag { source_window, .. } => Some(source_window),
                _ => None,
            };
            let target = live
                .active_live_dock_target()
                .map(|ind| ind.target_window_id)
                .or_else(|| match live.phase() {
                    Some(LiveTabDragPhase::AttachedInTabStrip { window_id, .. }) => {
                        Some(*window_id)
                    }
                    Some(LiveTabDragPhase::DetachedLiveWindow {
                        hover_indicator, ..
                    }) => hover_indicator.as_ref().map(|ind| ind.target_window_id),
                    None => None,
                });
            return (source, target);
        }
        if let Some(split) = &self.split_resize {
            return (Some(split.window_id), Some(split.window_id));
        }
        match self.arbitrator.active() {
            ActiveDragKind::DataDrag { source_window, .. } => (source_window, None),
            ActiveDragKind::MarqueeSelect { window_id, .. } => (Some(window_id), Some(window_id)),
            _ => (None, None),
        }
    }
}

/// 启动工作区拖拽会话时可能返回的错误。
#[derive(Clone, Debug, PartialEq)]
pub enum WorkspaceDragStartError {
    /// 指定的来源窗口未在窗口描述列表中注册。
    WindowNotFound(WorkspaceWindowId),
    /// 进程级拖拽互斥仲裁冲突（已有其他拖拽会话正在运行）。
    Conflict(DragConflict),
    /// 底层工作区拓扑查询失败（如源槽位不存在）。
    Workspace(WorkspaceError),
}

/// 使用给定 `PlatformDragProbe` 与排除句柄集解析当前指针下的 OS 顶层窗口约束提示。
fn resolve_os_topmost_hint_with_probe(
    drag_probe: &dyn PlatformDragProbe,
    base_excluded: &[isize],
    cursor: Point2D,
    candidate_handles: &[(WorkspaceWindowId, Option<isize>)],
    extra_excluded: &[isize],
) -> OsTopmostWindowHint {
    let mut filter = ZOrderProbeFilter::for_current_process();
    filter.exclude_hwnds(base_excluded.iter().copied());
    filter.exclude_hwnds(extra_excluded.iter().copied());
    for &(_, hwnd) in candidate_handles {
        if let Some(h) = hwnd
            && !filter.is_excluded(h)
        {
            filter.app_target_hwnds.push(h);
        }
    }
    if filter.app_target_hwnds.is_empty() {
        return OsTopmostWindowHint::Unconstrained;
    }
    let screen_pt = (cursor.x.round() as i32, cursor.y.round() as i32);
    match drag_probe.probe_topmost_window_at_point(screen_pt.0, screen_pt.1, &filter) {
        ZOrderHitTarget::AppWindow { hwnd, .. } => candidate_handles
            .iter()
            .find_map(|&(wid, h)| (h == Some(hwnd)).then_some(OsTopmostWindowHint::AppWindow(wid)))
            .unwrap_or(OsTopmostWindowHint::OccludedOrExternal),
        ZOrderHitTarget::ExternalWindow { .. } | ZOrderHitTarget::DesktopBlank => {
            OsTopmostWindowHint::OccludedOrExternal
        }
        ZOrderHitTarget::Unsupported => OsTopmostWindowHint::Unconstrained,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use unbound_workspace::{ContentId, SplitDirection, WorkspacePolicy};

    fn make_live_window(
        win_id: u64,
        is_main: bool,
        bounds: LayoutRect,
        tab_contents: &[u64],
    ) -> (LiveWindowEntry, Vec<SlotId>) {
        let mut ws = Workspace::new(
            WorkspaceWindowId::new(win_id),
            is_main,
            ContentId::new(tab_contents[0]),
            WorkspacePolicy::default(),
        );
        let root_gid = ws.focused_group_id();
        let first_slot = ws.root().find_group(root_gid).expect("root group").slots[0].id;
        let mut slots = vec![first_slot];
        for &cid in &tab_contents[1..] {
            let sid = ws
                .add_tab(root_gid, ContentId::new(cid), false)
                .expect("add tab");
            slots.push(sid);
        }
        let entry = LiveWindowEntry::new(
            WorkspaceWindowId::new(win_id),
            is_main,
            bounds,
            ws,
            SnapshotLayoutMetrics::default(),
        );
        (entry, slots)
    }

    #[test]
    fn live_whole_window_drag_docks_immediately_without_500ms_delay() {
        let (main_win, _) =
            make_live_window(1, true, LayoutRect::new(0.0, 0.0, 1000.0, 600.0), &[1, 2]);
        let (sec_single, _) =
            make_live_window(2, false, LayoutRect::new(1100.0, 0.0, 600.0, 500.0), &[99]);

        let mut coord = WorkspaceDragCoordinator::new();
        assert_eq!(
            coord.begin_titlebar_blank_drag(WorkspaceWindowId::new(1), 1),
            TitleBarDragAction::OsNativeMove
        );
        assert_eq!(
            coord.begin_titlebar_blank_drag(WorkspaceWindowId::new(2), 2),
            TitleBarDragAction::LiveWholeWindowDock
        );

        let phase = coord
            .begin_live_whole_window_drag(
                vec![sec_single, main_win],
                WorkspaceWindowId::new(2),
                Point2D::new(1200.0, 16.0),
                100,
                DragPolicy::default(),
                0,
                1.0,
            )
            .expect("begin live whole window drag");
        assert!(matches!(
            phase,
            LiveTabDragPhase::DetachedLiveWindow {
                live_window_id,
                is_ephemeral_window: false,
                ..
            } if live_window_id == WorkspaceWindowId::new(2)
        ));

        // 进入目标窗标签栏：0ms 即时合入且副窗进入试停隐藏复用态。
        let step = coord
            .update_live_tab_drag_at(
                Point2D::new(300.0, 18.0),
                WorkspaceDragModifiers::default(),
                16,
            )
            .expect("dock into target tab bar");
        assert!(step.live_dock_applied);
        assert!(matches!(
            step.action,
            LiveTabDragAction::MovedLiveWindow {
                indicator: Some(ref ind),
                ..
            } if matches!(ind.candidate, unbound_workspace::DockCandidate::TabBarInsert { .. })
        ));

        let commit = coord.commit_live_tab_drag().expect("commit whole window");
        assert!(matches!(
            commit.action,
            LiveTabDragAction::CommittedEdgeOrNestDock {
                destroyed_window_id,
                target_window_id,
                ..
            } if destroyed_window_id == WorkspaceWindowId::new(2)
                && target_window_id == WorkspaceWindowId::new(1)
        ));
        let final_windows = coord.take_last_live_windows().expect("final windows");
        let main_after = final_windows
            .iter()
            .find(|w| w.window_id == WorkspaceWindowId::new(1))
            .expect("main window");
        assert!(main_after.workspace.root().collect_content_ids().contains(&ContentId::new(99)));
        assert!(main_after.workspace.undo_stack().can_undo());
    }

    #[test]
    fn live_whole_window_drag_packs_split_window_as_nested_on_tab_bar() {
        let (main_win, _) =
            make_live_window(1, true, LayoutRect::new(0.0, 0.0, 1000.0, 600.0), &[1, 2]);
        let (mut sec_split, _) = make_live_window(
            3,
            false,
            LayoutRect::new(1100.0, 0.0, 600.0, 500.0),
            &[50, 51],
        );
        let g = sec_split.workspace.focused_group_id();
        let _ = sec_split
            .workspace
            .split_group(g, SplitDirection::Right, ContentId::new(52))
            .expect("split secondary");

        let mut coord = WorkspaceDragCoordinator::new();
        let _ = coord
            .begin_live_whole_window_drag(
                vec![sec_split, main_win],
                WorkspaceWindowId::new(3),
                Point2D::new(1200.0, 16.0),
                100,
                DragPolicy::default(),
                1000,
                1.0,
            )
            .expect("begin split whole window");
        let _ = coord.update_live_tab_drag_at(
            Point2D::new(300.0, 18.0),
            WorkspaceDragModifiers::default(),
            1016,
        );
        let _ = coord.commit_live_tab_drag().expect("commit");
        let final_windows = coord.take_last_live_windows().expect("final windows");
        let main_after = final_windows
            .iter()
            .find(|w| w.window_id == WorkspaceWindowId::new(1))
            .expect("main window");
        let content_ids = main_after.workspace.root().collect_content_ids();
        assert!(content_ids.contains(&ContentId::new(50)));
        assert!(content_ids.contains(&ContentId::new(51)));
        assert!(content_ids.contains(&ContentId::new(52)));
    }

    #[test]
    fn watchdog_covers_all_abort_classes_and_alt_tab_routing() {
        let (win1, slots1) =
            make_live_window(1, true, LayoutRect::new(0.0, 0.0, 1000.0, 600.0), &[10, 20]);
        let mut coord = WorkspaceDragCoordinator::new();

        // 1. Alt+Tab 切本应用另一窗口：保持存活。
        let _ = coord
            .begin_live_tab_drag(
                vec![win1],
                LiveTabDragStartParams {
                    source_window: WorkspaceWindowId::new(1),
                    slot_id: slots1[0],
                    press_cursor: Point2D::new(100.0, 18.0),
                    duplicate_requested: false,
                    is_singleton: false,
                    next_window_id: 100,
                },
                DragPolicy::default(),
                0,
                1.0,
            )
            .expect("begin live tab drag");
        let mut tick = WatchdogTickInput::healthy(16);
        tick.focus_switch = FocusSwitchTarget::AppWindow(WorkspaceWindowId::new(2));
        assert_eq!(coord.tick_watchdog(tick), WatchdogVerdict::KeepAlive);
        assert!(coord.active_drag_kind().is_active());

        // 2. Alt+Tab 切第三方程序后松手：安全取消回滚。
        let mut ext_tick = WatchdogTickInput::healthy(32);
        ext_tick.focus_switch = FocusSwitchTarget::ExternalProcess;
        assert_eq!(coord.tick_watchdog(ext_tick), WatchdogVerdict::KeepAlive);
        let mut ext_release = WatchdogTickInput::healthy(48);
        ext_release.focus_switch = FocusSwitchTarget::ExternalProcess;
        ext_release.left_button_physically_down = false;
        assert_eq!(
            coord.tick_watchdog(ext_release),
            WatchdogVerdict::CancelAndRollback(DragCancelReason::AltTabExternalCancel)
        );
        assert!(!coord.active_drag_kind().is_active());
        assert!(coord.take_last_live_rollback().is_some());

        // 3. SplitResizeDrag 失焦立即回滚。
        coord
            .begin_split_resize(
                WorkspaceWindowId::new(1),
                WorkspaceNodeId::new(9),
                0,
                vec![0.5, 0.5],
                100,
                1.0,
            )
            .expect("begin split resize");
        let mut split_blur = WatchdogTickInput::healthy(108);
        split_blur.focus_switch = FocusSwitchTarget::AppWindow(WorkspaceWindowId::new(2));
        assert_eq!(
            coord.tick_watchdog(split_blur),
            WatchdogVerdict::CancelAndRollback(DragCancelReason::SplitResizeFocusLost)
        );
        assert!(coord.split_resize_preview_weights().is_none());
    }

    #[test]
    fn live_tab_drag_sync_uses_no_activate_spawn_hides_on_reattach_reuses_and_activates_on_commit()
    {
        use unbound_platform::PlatformApp;

        struct DummyApp;
        impl Application for DummyApp {
            type State = ();
            fn init(&mut self, _ctx: &mut crate::AppContext) -> Self::State {}
            fn reduce(
                &mut self,
                _state: &mut Self::State,
                _event: crate::AppEvent,
                _ctx: &mut crate::AppContext,
            ) -> crate::EventOutcome {
                crate::EventOutcome::default()
            }
            fn view(&mut self, _state: &Self::State, _ui: &mut crate::ViewBuilder<'_>) {}
        }

        let mut drag = WorkspaceDragCoordinator::new();
        let mut mw = MultiWindowCoordinator::new(
            WindowConfig::default(),
            |_: PlatformWindowId, _: &WindowConfig| DummyApp,
        );
        mw.set_headless_capabilities(unbound_platform::FloatingWindowCapabilities::win32_full());
        let src_plat = PlatformWindowId(1);
        let temp_plat = PlatformWindowId(2);
        mw.register_headless_window(src_plat, WindowConfig::default());

        let mut window_map = FxHashMap::default();
        window_map.insert(WorkspaceWindowId::new(1), src_plat);

        // 1. 首次拆出：以 no_activate = true 排队创建 100% 不透明 Standard 真窗。
        let detach_1 = LiveTabDragAction::DetachedToNewLiveWindow {
            source_window: WorkspaceWindowId::new(1),
            new_window_id: WorkspaceWindowId::new(2),
            new_window_bounds: LayoutRect::new(240.0, 120.0, 640.0, 480.0),
            slot_id: SlotId::new(10),
            content_ids: vec![ContentId::new(100)],
            source_window_became_empty: false,
            duplicated: false,
            singleton_degraded: false,
        };
        let token = drag.sync_live_tab_drag_to_multi_window(
            &detach_1,
            &mut mw,
            &mut window_map,
            |_, bounds| WindowConfig {
                title: "Detached Tab".to_owned(),
                width: bounds.width.round() as u32,
                height: bounds.height.round() as u32,
                ..WindowConfig::default()
            },
        );
        assert!(token.is_some());
        let queued = mw.take_window_request().expect("detached window queued");
        assert_eq!(queued.role, WindowRole::Standard);
        assert!(queued.floating_policy.no_activate);
        assert_eq!(queued.initial_position, Some((240, 120)));

        // 模拟原生窗口创建完成并绑定映射。
        mw.register_headless_window(temp_plat, queued);
        window_map.insert(WorkspaceWindowId::new(2), temp_plat);

        // 2. 拖动活窗：下发定向外框位移命令同步原生窗口。
        let move_action = LiveTabDragAction::MovedLiveWindow {
            window_id: WorkspaceWindowId::new(2),
            new_bounds: LayoutRect::new(360.0, 190.0, 640.0, 480.0),
            indicator: None,
        };
        assert!(
            drag.sync_live_tab_drag_to_multi_window(
                &move_action,
                &mut mw,
                &mut window_map,
                |_, _| { WindowConfig::default() },
            )
            .is_none()
        );
        let syncs = mw.take_pending_floating_syncs();
        assert!(syncs.iter().any(
            |(id, s)| *id == temp_plat && s.outer_rect.map(|r| (r.x, r.y)) == Some((360, 190))
        ));

        // 3. 吸回标签栏：先隐藏挂起复用，不立刻销毁。
        let reattach = LiveTabDragAction::ReattachedToTabStrip {
            destroyed_window_id: WorkspaceWindowId::new(2),
            target_window_id: WorkspaceWindowId::new(1),
            target_group_id: WorkspaceNodeId::new(1),
            slot_id: SlotId::new(10),
            insert_index: 0,
            target_tab_bar_rect: LayoutRect::new(0.0, 0.0, 600.0, 36.0),
        };
        let _ =
            drag.sync_live_tab_drag_to_multi_window(&reattach, &mut mw, &mut window_map, |_, _| {
                WindowConfig::default()
            });
        assert_eq!(drag.hidden_temp_window_id(), Some(temp_plat));
        assert_eq!(mw.window_visible(temp_plat), Some(false));
        assert!(mw.take_window_close_requests().is_empty());

        // 4. 单次拖拽内再次拆出：直接复显并定向位移复用，不再新建窗口。
        let detach_2 = LiveTabDragAction::DetachedToNewLiveWindow {
            source_window: WorkspaceWindowId::new(1),
            new_window_id: WorkspaceWindowId::new(3),
            new_window_bounds: LayoutRect::new(420.0, 210.0, 640.0, 480.0),
            slot_id: SlotId::new(10),
            content_ids: vec![ContentId::new(100)],
            source_window_became_empty: false,
            duplicated: false,
            singleton_degraded: false,
        };
        let token_2 =
            drag.sync_live_tab_drag_to_multi_window(&detach_2, &mut mw, &mut window_map, |_, _| {
                WindowConfig::default()
            });
        assert!(token_2.is_none());
        assert!(mw.take_window_request().is_none());
        assert_eq!(window_map.get(&WorkspaceWindowId::new(3)), Some(&temp_plat));
        assert_eq!(mw.window_visible(temp_plat), Some(true));
        let reuse_syncs = mw.take_pending_floating_syncs();
        assert!(reuse_syncs.iter().any(|(id, s)| {
            *id == temp_plat
                && s.visible == Some(true)
                && s.outer_rect.map(|r| (r.x, r.y)) == Some((420, 210))
        }));

        // 5. 松手停留在拆出态：激活新窗置顶到前台。
        let commit = LiveTabDragAction::CommittedInPlace {
            active_window_id: WorkspaceWindowId::new(3),
            slot_id: SlotId::new(10),
        };
        let _ =
            drag.sync_live_tab_drag_to_multi_window(&commit, &mut mw, &mut window_map, |_, _| {
                WindowConfig::default()
            });
        assert_eq!(mw.take_pending_window_activations(), vec![temp_plat]);
    }
}
