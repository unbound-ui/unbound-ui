//! 受管多窗工作区宿主门面（[`MultiWindowWorkspaceHost`]，ADR-0050 / ADR-0054 / ADR-0067）。
//!
//! 将共享 [`WorkspaceDragCoordinator`]、各窗口 [`WorkspaceWindowShell`] 映射与共享
//! [`WorkspaceDelegate`] 统一收口至单一受管宿主，自动编排：
//! - 多窗标题栏空白区智能分流（单可见窗走 `OsNativeMove`，`≥2` 窗走 `LiveWholeWindowDock`）；
//! - 跨窗标签拆出（`SW_SHOWNOACTIVATE` 无激活真窗）、定向 `SetTargetOuterPosition` 逐帧跟随、
//!   标签栏 `0ms` 吸回与内容区实时分屏/中心合入/`Alt` 嵌套；
//! - 跨窗同 `ContentId` 实时业务内容渲染；
//! - 试停期捕获源窗保捕获视觉隐身（`SetTargetVisualStealth`）与临时活窗穿透/复用及 `excluded_native_handles` 同步；
//! - 移出 `12dp` 退出滞回带、命中第三方遮挡窗或 `Esc`/右键/`WM_CAPTURECHANGED`/看门狗超时
//!   的 100% 原子回滚与原窗复显；
//! - 松手提交仅写入 1 条原子撤销记录，并通过单窗围栏延迟回收已隐藏临时或空副窗。

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use rustc_hash::FxHashMap;
use unbound_anim::MotionPolicy;
use unbound_math::Rect;
use unbound_platform::{
    PlatformDragProbe, WindowConfig, WindowId as PlatformWindowId, WindowLaunchToken, WindowRole,
};
use unbound_theme::TabSizingSettings;
use unbound_widgets::WorkspaceDockingPreviewSpec;
use unbound_workspace::{
    ColorGroupId, DragPolicy, LayoutRect, LiveTabDragAction, LiveTabDragPhase,
    LiveTabDragStartParams, LiveTabDragStep, LiveWindowEntry, PREVIEW_DRAGGED_WINDOW_ALPHA,
    Point2D, SlotId, WindowId as WorkspaceWindowId, Workspace,
};

use crate::workspace_delegate::WorkspaceDelegate;
use crate::workspace_drag::{
    DragCancelReason, DragDpiConverter, TitleBarDragAction, WatchdogTickInput, WatchdogVerdict,
    WorkspaceDragCoordinator, WorkspaceDragModifiers, WorkspaceDragStartError,
};
use crate::workspace_shell::{
    WorkspaceShellConfig, WorkspaceShellEventOutcome, WorkspaceWindowShell,
};
use crate::{
    AppContext, AppEvent, Application, MultiWindowCoordinator, ViewBuilder, WindowCommand,
};

/// 受管多窗宿主中单个工作区窗口的运行时状态。
struct ManagedWorkspaceWindow {
    shell: WorkspaceWindowShell,
    platform_id: Option<PlatformWindowId>,
    is_main_window: bool,
    bounds: LayoutRect,
    visible: bool,
    visual_stealth: bool,
    visual_opacity: f32,
    click_through: bool,
    native_handle: Option<isize>,
    accepts_dock_drop: bool,
    is_ephemeral: bool,
    z_order: u64,
}

/// 一等受管多窗工作区宿主门面（ADR-0050 / ADR-0054 / ADR-0067）。
///
/// 统一持有共享 [`WorkspaceDragCoordinator`]、各窗口 [`WorkspaceWindowShell`] 映射与共享
/// [`WorkspaceDelegate`]，自动驱动多窗实时停靠、跨窗同 `ContentId` 渲染、试停隐藏复用、
/// 原子回滚与单窗围栏异步回收。
pub struct MultiWindowWorkspaceHost<D: WorkspaceDelegate> {
    drag_coordinator: Arc<Mutex<WorkspaceDragCoordinator>>,
    windows: BTreeMap<WorkspaceWindowId, ManagedWorkspaceWindow>,
    delegate: D,
    shell_config: WorkspaceShellConfig,
    drag_policy: DragPolicy,
    next_window_id: u64,
    z_order_counter: u64,
    pending_commands: Vec<WindowCommand>,
    pending_deferred_recycles: Vec<WorkspaceWindowId>,
    pending_launch_tokens: FxHashMap<WindowLaunchToken, WorkspaceWindowId>,
    reusable_ephemeral_window: Option<WorkspaceWindowId>,
    /// 当前活跃拖拽会话中持有 OS 鼠标捕获（`SetCapture`）的源窗口 ID。
    capture_source_window: Option<WorkspaceWindowId>,
    dpi_scale: f32,
}

impl<D: WorkspaceDelegate> MultiWindowWorkspaceHost<D> {
    /// 创建受管多窗工作区宿主并注册主窗口。
    #[must_use]
    pub fn new(
        main_window_id: WorkspaceWindowId,
        main_workspace: Workspace,
        main_bounds: LayoutRect,
        shell_config: WorkspaceShellConfig,
        delegate: D,
    ) -> Self {
        let drag_coordinator = Arc::new(Mutex::new(WorkspaceDragCoordinator::new()));
        let mut host = Self {
            drag_coordinator,
            windows: BTreeMap::new(),
            delegate,
            shell_config,
            drag_policy: DragPolicy::default(),
            next_window_id: main_window_id.raw().saturating_add(1).max(2),
            z_order_counter: 0,
            pending_commands: Vec::new(),
            pending_deferred_recycles: Vec::new(),
            pending_launch_tokens: FxHashMap::default(),
            reusable_ephemeral_window: None,
            capture_source_window: None,
            dpi_scale: 1.0,
        };
        host.register_window(main_window_id, main_workspace, main_bounds, true);
        host
    }

    /// 配置实时停靠拖拽策略（含 `live_dock_dwell_ms` 与 `tear_out_threshold_dp` 等参数）。
    #[must_use]
    pub fn with_drag_policy(mut self, policy: DragPolicy) -> Self {
        self.drag_policy = policy;
        self
    }

    /// 注入平台顶层 Z 序探测器（用于真实或测试环境下第三方窗口遮挡短路）。
    #[must_use]
    pub fn with_drag_probe(self, probe: Arc<dyn PlatformDragProbe>) -> Self {
        if let Ok(mut coord) = self.drag_coordinator.lock() {
            coord.set_drag_probe(probe);
        }
        self
    }

    /// 动态替换平台顶层 Z 序探测器。
    pub fn set_drag_probe(&mut self, probe: Arc<dyn PlatformDragProbe>) {
        if let Ok(mut coord) = self.drag_coordinator.lock() {
            coord.set_drag_probe(probe);
        }
    }

    /// 更新当前实时停靠拖拽策略。
    pub fn set_drag_policy(&mut self, policy: DragPolicy) {
        self.drag_policy = policy;
    }

    /// 获取当前实时停靠拖拽策略。
    #[must_use]
    pub const fn drag_policy(&self) -> &DragPolicy {
        &self.drag_policy
    }

    /// 更新全部受管窗口与后续新建窗口的标签页宽度策略（自适应 / 固定宽度）。
    pub fn set_tab_sizing(&mut self, tab_sizing: TabSizingSettings) {
        let sanitized = tab_sizing.sanitized();
        self.shell_config.tab_sizing = sanitized;
        for win in self.windows.values_mut() {
            win.shell.set_tab_sizing(sanitized);
        }
    }

    /// 只读查询指定受管窗口当前的视觉不透明度（`1.0` 为完全不透明）。
    #[must_use]
    pub fn window_visual_opacity(&self, window_id: WorkspaceWindowId) -> f32 {
        self.windows
            .get(&window_id)
            .map_or(1.0, |w| w.visual_opacity)
    }

    /// 更新主机当前显示器 DPI 缩放比（供看门狗比对 DPI 突变）。
    pub const fn set_dpi_scale(&mut self, dpi_scale: f32) {
        self.dpi_scale = dpi_scale;
    }

    /// 注入多屏混合 DPI 换算器至共享 [`WorkspaceDragCoordinator`]（物理 `screen_px` ↔ 逻辑 `dp`）。
    pub fn set_dpi_converter(&mut self, converter: DragDpiConverter) {
        if let Ok(mut coord) = self.drag_coordinator.lock() {
            coord.set_dpi_converter(converter);
        }
    }

    /// 注册一个受管工作区窗口并绑定共享 [`WorkspaceDragCoordinator`]。
    pub fn register_window(
        &mut self,
        window_id: WorkspaceWindowId,
        workspace: Workspace,
        bounds: LayoutRect,
        is_main_window: bool,
    ) -> &mut WorkspaceWindowShell {
        self.z_order_counter = self.z_order_counter.saturating_add(1);
        let z_order = self.z_order_counter;
        let shell = WorkspaceWindowShell::new(workspace, self.shell_config.clone())
            .with_shared_drag_coordinator(Arc::clone(&self.drag_coordinator));
        self.next_window_id = self.next_window_id.max(window_id.raw().saturating_add(1));
        self.windows.insert(
            window_id,
            ManagedWorkspaceWindow {
                shell,
                platform_id: None,
                is_main_window,
                bounds,
                visible: true,
                visual_stealth: false,
                visual_opacity: 1.0,
                click_through: false,
                native_handle: None,
                accepts_dock_drop: true,
                is_ephemeral: false,
                z_order,
            },
        );
        self.sync_live_window_counts();
        &mut self
            .windows
            .get_mut(&window_id)
            .expect("registered window must exist")
            .shell
    }

    /// 将工作区窗口与原生平台窗口 ID 及可选 OS 原生句柄（`HWND` / `X11 Window`）配对，
    /// 并同步动态绑定原生句柄至 [`WorkspaceDragCoordinator`]（阶段 1 临时活窗自动纳入 Z 序排除集）。
    pub fn bind_platform_window(
        &mut self,
        window_id: WorkspaceWindowId,
        platform_id: PlatformWindowId,
        native_handle: Option<isize>,
    ) {
        let mut emit_click_through = false;
        let mut emit_visual_stealth = false;
        let mut emit_visual_opacity: Option<f32> = None;
        if let Some(win) = self.windows.get_mut(&window_id) {
            let prev_plat = win.platform_id;
            win.platform_id = Some(platform_id);
            win.native_handle = native_handle;
            if prev_plat != Some(platform_id) {
                emit_click_through = win.click_through;
                emit_visual_stealth = win.visual_stealth;
                if win.visual_opacity < 1.0 - 1e-4 {
                    emit_visual_opacity = Some(win.visual_opacity);
                }
            }
        }
        if let Ok(mut coord) = self.drag_coordinator.lock() {
            let _ = coord.bind_live_window_native_handle(window_id, native_handle);
        }
        if emit_click_through {
            self.pending_commands
                .push(WindowCommand::SetTargetClickThrough {
                    target: platform_id,
                    click_through: true,
                });
        }
        if emit_visual_stealth {
            self.pending_commands
                .push(WindowCommand::SetTargetVisualStealth {
                    target: platform_id,
                    stealth: true,
                });
        }
        if let Some(opacity) = emit_visual_opacity {
            self.pending_commands
                .push(WindowCommand::SetTargetVisualOpacity {
                    target: platform_id,
                    opacity,
                });
        }
    }

    /// 通过 `WindowLaunchToken` 完成异步拆出新窗的原生窗口配对。
    pub fn complete_window_launch(
        &mut self,
        token: WindowLaunchToken,
        platform_id: PlatformWindowId,
        native_handle: Option<isize>,
    ) -> Option<WorkspaceWindowId> {
        let ws_id = self.pending_launch_tokens.remove(&token)?;
        self.bind_platform_window(ws_id, platform_id, native_handle);
        Some(ws_id)
    }

    /// 更新指定窗口的逻辑屏幕外框矩形。
    pub fn update_window_bounds(&mut self, window_id: WorkspaceWindowId, bounds: LayoutRect) {
        if let Some(win) = self.windows.get_mut(&window_id) {
            win.bounds = bounds;
        }
    }

    /// 将指定窗口提升到逻辑 Z 序最前。
    pub fn bring_to_front(&mut self, window_id: WorkspaceWindowId) {
        if let Some(win) = self.windows.get_mut(&window_id) {
            self.z_order_counter = self.z_order_counter.saturating_add(1);
            win.z_order = self.z_order_counter;
        }
    }

    /// 查询当前可见工作区窗口总数。
    #[must_use]
    pub fn visible_window_count(&self) -> usize {
        self.windows.values().filter(|w| w.visible).count()
    }

    /// 查询全部受管窗口 ID（按升序排列）。
    #[must_use]
    pub fn window_ids(&self) -> Vec<WorkspaceWindowId> {
        self.windows.keys().copied().collect()
    }

    /// 只读访问指定窗口的 [`WorkspaceWindowShell`]。
    #[must_use]
    pub fn window_shell(&self, window_id: WorkspaceWindowId) -> Option<&WorkspaceWindowShell> {
        self.windows.get(&window_id).map(|w| &w.shell)
    }

    /// 可变访问指定窗口的 [`WorkspaceWindowShell`]。
    pub fn window_shell_mut(
        &mut self,
        window_id: WorkspaceWindowId,
    ) -> Option<&mut WorkspaceWindowShell> {
        self.windows.get_mut(&window_id).map(|w| &mut w.shell)
    }

    /// 查询指定窗口的当前屏幕逻辑外框矩形。
    #[must_use]
    pub fn window_bounds(&self, window_id: WorkspaceWindowId) -> Option<LayoutRect> {
        self.windows.get(&window_id).map(|w| w.bounds)
    }

    /// 查询指定窗口当前是否可见。
    #[must_use]
    pub fn is_window_visible(&self, window_id: WorkspaceWindowId) -> bool {
        self.windows.get(&window_id).is_some_and(|w| w.visible)
    }

    /// 查询指定窗口当前是否处于保捕获视觉隐身状态。
    #[must_use]
    pub fn is_window_visual_stealth(&self, window_id: WorkspaceWindowId) -> bool {
        self.windows
            .get(&window_id)
            .is_some_and(|w| w.visual_stealth)
    }

    /// 查询指定窗口当前是否开启鼠标穿透（如阶段 1 未落定临时活窗）。
    #[must_use]
    pub fn is_window_click_through(&self, window_id: WorkspaceWindowId) -> bool {
        self.windows
            .get(&window_id)
            .is_some_and(|w| w.click_through)
    }

    /// 查询当前活跃拖拽会话持有鼠标捕获的源窗口 ID。
    #[must_use]
    pub const fn capture_source_window(&self) -> Option<WorkspaceWindowId> {
        self.capture_source_window
    }

    /// 查询指定窗口绑定的平台窗口 ID。
    #[must_use]
    pub fn platform_window_id(&self, window_id: WorkspaceWindowId) -> Option<PlatformWindowId> {
        self.windows.get(&window_id).and_then(|w| w.platform_id)
    }

    /// 只读访问共享 [`WorkspaceDelegate`]。
    #[must_use]
    pub const fn delegate(&self) -> &D {
        &self.delegate
    }

    /// 可变访问共享 [`WorkspaceDelegate`]。
    pub fn delegate_mut(&mut self) -> &mut D {
        &mut self.delegate
    }

    /// 获取进程级共享 [`WorkspaceDragCoordinator`] 句柄。
    #[must_use]
    pub fn drag_coordinator(&self) -> &Arc<Mutex<WorkspaceDragCoordinator>> {
        &self.drag_coordinator
    }

    /// 取出全部待执行的跨窗 [`WindowCommand`] 队列。
    pub fn drain_window_commands(&mut self) -> Vec<WindowCommand> {
        std::mem::take(&mut self.pending_commands)
    }

    /// 查询待单窗围栏延迟回收的窗口 ID 列表。
    #[must_use]
    pub fn pending_deferred_recycles(&self) -> &[WorkspaceWindowId] {
        &self.pending_deferred_recycles
    }

    /// 标题栏空白区拖拽智能分流（ADR-0054 / ADR-0067）：
    /// - 仅剩单个可见窗口时返回 [`TitleBarDragAction::OsNativeMove`]（交由 OS 原生拖动与 Snap Layout）；
    /// - 存在 `≥2` 个可见窗口时直接启动整窗实时停靠并返回 [`TitleBarDragAction::LiveWholeWindowDock`]。
    pub fn begin_titlebar_drag(
        &mut self,
        source_window: WorkspaceWindowId,
        press_cursor: Point2D,
        now_ms: u64,
    ) -> Result<TitleBarDragAction, WorkspaceDragStartError> {
        let visible_count = self.visible_window_count();
        let action = {
            let coord = self
                .drag_coordinator
                .lock()
                .map_err(|_| WorkspaceDragStartError::WindowNotFound(source_window))?;
            coord.begin_titlebar_blank_drag(source_window, visible_count)
        };
        if action == TitleBarDragAction::OsNativeMove {
            return Ok(TitleBarDragAction::OsNativeMove);
        }

        let entries = self.build_live_window_entries_top_to_bottom();
        let next_win_id = self.next_window_id;
        let policy = self.drag_policy.clone();
        let dpi_scale = self.dpi_scale;
        let mut coord = self
            .drag_coordinator
            .lock()
            .map_err(|_| WorkspaceDragStartError::WindowNotFound(source_window))?;
        coord.begin_live_whole_window_drag(
            entries,
            source_window,
            press_cursor,
            next_win_id,
            policy,
            now_ms,
            dpi_scale,
        )?;
        drop(coord);
        self.capture_source_window = Some(source_window);
        Ok(TitleBarDragAction::LiveWholeWindowDock)
    }

    /// 启动多窗实时标签拖拽会话（自动查询 `delegate.is_singleton` 并同步全部可见窗口拓扑）。
    pub fn begin_tab_drag(
        &mut self,
        source_window: WorkspaceWindowId,
        slot_id: SlotId,
        press_cursor: Point2D,
        duplicate_requested: bool,
        now_ms: u64,
    ) -> Result<LiveTabDragPhase, WorkspaceDragStartError> {
        let is_singleton = self.windows.get(&source_window).is_some_and(|w| {
            w.shell
                .workspace()
                .collect_slot_content_ids(slot_id)
                .into_iter()
                .flatten()
                .any(|cid| self.delegate.is_singleton(cid))
        });
        let entries = self.build_live_window_entries_top_to_bottom();
        let params = LiveTabDragStartParams {
            source_window,
            slot_id,
            press_cursor,
            next_window_id: self.next_window_id,
            duplicate_requested,
            is_singleton,
        };
        let policy = self.drag_policy.clone();
        let dpi_scale = self.dpi_scale;
        let mut coord = self
            .drag_coordinator
            .lock()
            .map_err(|_| WorkspaceDragStartError::WindowNotFound(source_window))?;
        let phase = coord.begin_live_tab_drag(entries, params, policy, now_ms, dpi_scale)?;
        drop(coord);
        self.capture_source_window = Some(source_window);
        Ok(phase)
    }

    /// 启动多窗色彩组实时拖拽会话。
    pub fn begin_color_group_drag(
        &mut self,
        source_window: WorkspaceWindowId,
        color_group_id: ColorGroupId,
        cursor: Point2D,
        now_ms: u64,
    ) -> Result<LiveTabDragPhase, WorkspaceDragStartError> {
        let entries = self.build_live_window_entries_top_to_bottom();
        let next_win_id = self.next_window_id;
        let policy = self.drag_policy.clone();
        let dpi_scale = self.dpi_scale;
        let mut coord = self
            .drag_coordinator
            .lock()
            .map_err(|_| WorkspaceDragStartError::WindowNotFound(source_window))?;
        let phase = coord.begin_live_color_group_drag(
            entries,
            source_window,
            color_group_id,
            cursor,
            next_win_id,
            policy,
            now_ms,
            dpi_scale,
        )?;
        drop(coord);
        self.capture_source_window = Some(source_window);
        Ok(phase)
    }

    /// 推进多窗实时停靠拖拽：
    /// - 同步全部受管窗口工作区（确保跨窗试停瞬间目标窗以同 `ContentId` 实时渲染真实业务内容）；
    /// - 处理 `DetachedToNewLiveWindow`（`SW_SHOWNOACTIVATE` 无激活真窗或复用已隐藏临时窗）；
    /// - 处理 `MovedLiveWindow` / `StartedSingleTabWindowMove`（定向 `SetTargetOuterPosition`）；
    /// - 处理 `hidden_windows` / `shown_windows`（试停隐藏复用、`excluded_native_handles` 同步、
    ///   以及移出 `12dp` 退出滞回带或第三方遮挡时的原子复显）；
    /// - 转发 `step.lifecycle_events` 至共享 [`WorkspaceDelegate`]。
    pub fn update_drag(
        &mut self,
        cursor: Point2D,
        modifiers: WorkspaceDragModifiers,
        now_ms: u64,
    ) -> Option<LiveTabDragStep> {
        let (step, live_entries) = {
            let mut coord = self.drag_coordinator.lock().ok()?;
            let step = coord.update_live_tab_drag_at(cursor, modifiers, now_ms)?;
            let entries = coord
                .live_tab_drag_session()
                .map(|s| s.windows().to_vec())
                .unwrap_or_default();
            (step, entries)
        };

        self.apply_step_and_entries(&step, &live_entries);
        for ev in &step.lifecycle_events {
            self.delegate.on_lifecycle_event(ev);
        }
        Some(step)
    }

    /// 显式传入物理屏幕像素坐标推进多窗实时停靠拖拽（混合 DPI 多屏首选入口）：
    /// `cursor_logical_dp` 专供工作区热区与拓扑命中，`cursor_screen_px` 专供 OS 顶层 Z 序探测。
    pub fn update_drag_with_screen_px(
        &mut self,
        cursor_logical_dp: Point2D,
        cursor_screen_px: (i32, i32),
        modifiers: WorkspaceDragModifiers,
        now_ms: u64,
    ) -> Option<LiveTabDragStep> {
        let (step, live_entries) = {
            let mut coord = self.drag_coordinator.lock().ok()?;
            let step = coord.update_live_tab_drag_at_with_screen_px(
                cursor_logical_dp,
                cursor_screen_px,
                modifiers,
                now_ms,
            )?;
            let entries = coord
                .live_tab_drag_session()
                .map(|s| s.windows().to_vec())
                .unwrap_or_default();
            (step, entries)
        };

        self.apply_step_and_entries(&step, &live_entries);
        for ev in &step.lifecycle_events {
            self.delegate.on_lifecycle_event(ev);
        }
        Some(step)
    }

    /// 正常松手提交多窗实时停靠：
    /// - 写入 1 条原子撤销记录并同步全部受管窗口最终工作区；
    /// - 清空 `excluded_native_handles` 并激活目标窗口；
    /// - 将已隐藏的临时拆出窗与空副窗送入延迟回收队列（由 [`Self::flush_deferred_recycles`] 经单窗围栏异步回收）。
    pub fn commit_drag(&mut self) -> Option<LiveTabDragStep> {
        let (step_opt, rollback_opt, final_entries) = {
            let mut coord = self.drag_coordinator.lock().ok()?;
            let step = coord.commit_live_tab_drag();
            if step.is_none() {
                let rb = coord.take_last_live_rollback();
                let entries = coord.take_last_live_windows();
                (None, rb, entries)
            } else {
                let entries = coord.take_last_live_windows();
                (step, None, entries)
            }
        };

        let Some(step) = step_opt else {
            if let Some(rb) = rollback_opt {
                self.apply_rollback(&rb, &final_entries);
            }
            return None;
        };

        self.sync_entries_into_shells(&final_entries);
        self.clear_excluded_native_handles();

        match &step.action {
            LiveTabDragAction::CommittedInPlace {
                active_window_id, ..
            } => {
                // 阶段 1 临时活窗原地落定转为正式窗口时，必须立即清除鼠标穿透再激活前景。
                if let Some(win) = self.windows.get_mut(active_window_id) {
                    let had_ct = win.click_through;
                    win.is_ephemeral = false;
                    win.click_through = false;
                    if had_ct && let Some(plat_id) = win.platform_id {
                        self.pending_commands
                            .push(WindowCommand::SetTargetClickThrough {
                                target: plat_id,
                                click_through: false,
                            });
                    }
                }
                if let Some(plat_id) = self.platform_window_id(*active_window_id) {
                    self.pending_commands
                        .push(WindowCommand::ActivateTargetWindow { target: plat_id });
                }
            }
            LiveTabDragAction::CommittedEdgeOrNestDock {
                target_window_id,
                destroyed_window_id,
                ..
            } => {
                if let Some(plat_id) = self.platform_window_id(*target_window_id) {
                    self.pending_commands
                        .push(WindowCommand::ActivateTargetWindow { target: plat_id });
                }
                self.mark_window_hidden_and_queue_recycle(*destroyed_window_id);
            }
            _ => {}
        }

        // 将所有已隐藏的临时拆出窗或空非主副窗纳入单窗围栏延迟回收队列。
        let recycle_candidates: Vec<WorkspaceWindowId> = self
            .windows
            .iter()
            .filter_map(|(&id, win)| {
                let is_empty_secondary =
                    !win.is_main_window && win.shell.workspace().total_leaf_tab_count() == 0;
                let is_hidden_ephemeral = win.is_ephemeral && !win.visible;
                let is_hidden_secondary = !win.is_main_window && !win.visible;
                if is_empty_secondary || is_hidden_ephemeral || is_hidden_secondary {
                    Some(id)
                } else {
                    None
                }
            })
            .collect();
        for id in recycle_candidates {
            self.enqueue_deferred_recycle(id);
        }
        if let Some(reusable) = self.reusable_ephemeral_window.take()
            && self.windows.get(&reusable).is_some_and(|w| !w.visible)
        {
            self.enqueue_deferred_recycle(reusable);
        }

        self.clear_all_docking_previews();
        // 会话结束时，对所有未进入延迟回收队列的存活窗口 100% 幂等退出保捕获视觉隐身、半透明与穿透态。
        let surviving_ids: Vec<WorkspaceWindowId> = self
            .windows
            .keys()
            .copied()
            .filter(|id| !self.pending_deferred_recycles.contains(id))
            .collect();
        for id in surviving_ids {
            self.restore_window_stealth_and_click_through(id);
        }
        self.capture_source_window = None;

        for ev in &step.lifecycle_events {
            self.delegate.on_lifecycle_event(ev);
        }
        self.sync_live_window_counts();
        Some(step)
    }

    /// 主动取消当前实时停靠拖拽并执行 100% 原子回滚与原窗复显（零撤销栈污染）。
    pub fn cancel_drag(&mut self, reason: DragCancelReason) -> Option<LiveTabDragStep> {
        let (rollback, entries) = {
            let mut coord = self.drag_coordinator.lock().ok()?;
            let rb = coord.cancel_live_tab_drag(reason)?;
            let entries = coord.take_last_live_windows();
            (rb, entries)
        };
        self.apply_rollback(&rollback, &entries);
        Some(rollback)
    }

    /// 执行 `16ms` 异常中断看门狗巡检；若触发取消则自动完成全多窗原子回滚与复显。
    pub fn tick_watchdog(&mut self, input: WatchdogTickInput) -> WatchdogVerdict {
        let (verdict, rollback, entries) = {
            let Ok(mut coord) = self.drag_coordinator.lock() else {
                return WatchdogVerdict::KeepAlive;
            };
            let verdict = coord.tick_watchdog(input);
            if matches!(verdict, WatchdogVerdict::CancelAndRollback(_)) {
                let rb = coord.take_last_live_rollback();
                let entries = coord.take_last_live_windows();
                (verdict, rb, entries)
            } else {
                (verdict, None, Vec::new())
            }
        };
        if let Some(rb) = rollback {
            self.apply_rollback(&rb, &entries);
        }
        verdict
    }

    /// 在单窗围栏保护下异步回收已隐藏临时窗或空副窗：
    /// 若关闭某个窗口会导致进程仅剩 `0` 个存活窗口，则保留该窗口绝不误杀。
    pub fn flush_deferred_recycles(&mut self) -> Vec<WorkspaceWindowId> {
        let pending = std::mem::take(&mut self.pending_deferred_recycles);
        let mut recycled = Vec::new();
        for id in pending {
            if self.windows.len() <= 1 {
                break;
            }
            let can_recycle = self.windows.get(&id).is_some_and(|w| {
                let remaining_visible = self
                    .windows
                    .iter()
                    .filter(|&(&other_id, other)| other_id != id && other.visible)
                    .count();
                remaining_visible >= 1 && (!w.is_main_window || w.is_ephemeral)
            });
            if !can_recycle {
                // 单窗围栏保活的窗口必须 100% 退出隐身与穿透态，严禁遗留透明/穿透僵尸窗。
                self.restore_window_stealth_and_click_through(id);
                continue;
            }
            if let Some(removed) = self.windows.remove(&id) {
                if let Some(plat_id) = removed.platform_id {
                    self.pending_commands
                        .push(WindowCommand::CloseWindow(plat_id));
                }
                if self.reusable_ephemeral_window == Some(id) {
                    self.reusable_ephemeral_window = None;
                }
                recycled.push(id);
            }
        }
        if !recycled.is_empty() {
            self.sync_live_window_counts();
        }
        recycled
    }

    /// 将当前待执行 [`WindowCommand`] 队列直接同步下发至 [`MultiWindowCoordinator`]。
    ///
    /// 返回本次新入队拆窗所分配的 [`WindowLaunchToken`] 列表，调用方可在原生窗口创建完成回调中
    /// 调用 [`Self::complete_window_launch`] 完成配对。
    pub fn sync_to_coordinator<A: Application>(
        &mut self,
        coordinator: &mut MultiWindowCoordinator<A>,
    ) -> Vec<WindowLaunchToken> {
        let commands = std::mem::take(&mut self.pending_commands);
        let mut tokens = Vec::new();
        for cmd in commands {
            match cmd {
                WindowCommand::OpenWindow(mut cfg) => {
                    let token = cfg
                        .launch_token
                        .unwrap_or_else(|| coordinator.allocate_launch_token());
                    cfg.launch_token = Some(token);
                    coordinator.queue_window(cfg);
                    tokens.push(token);
                }
                WindowCommand::CloseWindow(target) => {
                    let _ = coordinator.schedule_deferred_window_close(target);
                }
                WindowCommand::ExitApp => {
                    coordinator.request_app_exit();
                }
                WindowCommand::SetTargetOuterPosition { target, x, y } => {
                    let _ = coordinator.set_target_window_outer_position(target, x, y);
                }
                WindowCommand::SetTargetVisible { target, visible } => {
                    let _ = coordinator.set_target_window_visible(target, visible);
                }
                WindowCommand::SetTargetVisualStealth { target, stealth } => {
                    let _ = coordinator.set_target_window_visual_stealth(target, stealth);
                }
                WindowCommand::SetTargetVisualOpacity { target, opacity } => {
                    let _ = coordinator.set_target_window_visual_opacity(target, opacity);
                }
                WindowCommand::SetTargetClickThrough {
                    target,
                    click_through,
                } => {
                    let _ = coordinator.set_target_window_click_through(target, click_through);
                }
                WindowCommand::ActivateTargetWindow { target } => {
                    let _ = coordinator.activate_target_window(target);
                }
                _ => {}
            }
        }
        tokens
    }

    /// 将输入事件分发至指定受管窗口的工作区外壳（跨窗共享同一 [`WorkspaceDelegate`]）。
    pub fn handle_window_event(
        &mut self,
        window_id: WorkspaceWindowId,
        event: &AppEvent,
        ctx: &mut AppContext,
    ) -> WorkspaceShellEventOutcome {
        let Some(win) = self.windows.get_mut(&window_id) else {
            return WorkspaceShellEventOutcome::default();
        };
        win.shell.handle_event(event, ctx, &mut self.delegate)
    }

    /// 渲染指定受管窗口的工作区外壳（跨窗共享同一 [`WorkspaceDelegate`]，
    /// 试停瞬间即以同一 `ContentId` 渲染真实业务内容）。
    pub fn render_window(
        &mut self,
        window_id: WorkspaceWindowId,
        ui: &mut ViewBuilder<'_>,
    ) -> bool {
        let Some(win) = self.windows.get_mut(&window_id) else {
            return false;
        };
        win.shell.render(ui, &mut self.delegate);
        true
    }

    // ========================================================================
    // 内部编排辅助方法
    // ========================================================================

    /// 设置指定受管窗口是否接受停靠落点；若当前正处于活跃拖拽且该窗为试停目标，立即回退试停。
    pub fn set_window_accepts_dock_drop(
        &mut self,
        window_id: WorkspaceWindowId,
        accepts_dock_drop: bool,
    ) -> bool {
        let Some(win) = self.windows.get_mut(&window_id) else {
            return false;
        };
        win.accepts_dock_drop = accepts_dock_drop;
        let maybe_reconcile = if let Ok(mut coord) = self.drag_coordinator.lock() {
            coord
                .set_live_window_accepts_dock_drop(window_id, accepts_dock_drop)
                .map(|step| {
                    let entries = coord
                        .live_tab_drag_session()
                        .map(|s| s.windows().to_vec())
                        .unwrap_or_default();
                    (step, entries)
                })
        } else {
            None
        };
        if let Some((step, entries)) = maybe_reconcile {
            self.apply_step_and_entries(&step, &entries);
        }
        true
    }

    /// 查询指定受管窗口当前是否接受停靠落点。
    #[must_use]
    pub fn window_accepts_dock_drop(&self, window_id: WorkspaceWindowId) -> bool {
        self.windows
            .get(&window_id)
            .is_some_and(|w| w.accepts_dock_drop)
    }

    fn build_live_window_entries_top_to_bottom(&self) -> Vec<LiveWindowEntry> {
        let mut visible: Vec<&ManagedWorkspaceWindow> =
            self.windows.values().filter(|w| w.visible).collect();
        visible.sort_by_key(|a| std::cmp::Reverse(a.z_order));
        visible
            .into_iter()
            .map(|w| {
                w.shell
                    .live_window_entry(w.bounds)
                    .with_native_handle(w.native_handle)
                    .with_accepts_dock_drop(w.accepts_dock_drop)
            })
            .collect()
    }

    fn apply_step_and_entries(&mut self, step: &LiveTabDragStep, entries: &[LiveWindowEntry]) {
        self.sync_entries_into_shells(entries);

        // 1. 处理试停期隐藏窗口：仅隐藏不销毁 Swapchain，并将原生句柄写入 OS Z 序排除集。
        for &hidden_id in &step.hidden_windows {
            self.set_window_visibility(hidden_id, false, true);
        }

        // 2. 处理退出 12dp 滞回带或第三方遮挡时的复显窗口：复显并移出排除集。
        for &shown_id in &step.shown_windows {
            self.set_window_visibility(shown_id, true, true);
        }

        // 3. 分发实时动作。
        match &step.action {
            LiveTabDragAction::DetachedToNewLiveWindow {
                new_window_id,
                new_window_bounds,
                ..
            } => {
                self.next_window_id = self
                    .next_window_id
                    .max(new_window_id.raw().saturating_add(1));
                let Some(detached_ws) = entries
                    .iter()
                    .find(|e| e.window_id == *new_window_id)
                    .map(|e| e.workspace.clone())
                else {
                    return;
                };

                let x = new_window_bounds.x.round() as i32;
                let y = new_window_bounds.y.round() as i32;

                if self.windows.contains_key(new_window_id) {
                    // 复显此前吸回标签栏时隐身停泊的非临时单标签源窗：保持既有平台窗口与捕获归属，仅更新几何并移至顶层。
                    self.z_order_counter = self.z_order_counter.saturating_add(1);
                    let z_order = self.z_order_counter;
                    if let Some(existing) = self.windows.get_mut(new_window_id) {
                        *existing.shell.workspace_mut() = detached_ws;
                        existing.bounds = *new_window_bounds;
                        existing.z_order = z_order;
                        if let Some(plat_id) = existing.platform_id {
                            self.pending_commands
                                .push(WindowCommand::SetTargetOuterPosition {
                                    target: plat_id,
                                    x,
                                    y,
                                });
                        }
                    }
                    self.set_window_visibility(*new_window_id, true, true);
                } else if let Some(reused_id) = self.reusable_ephemeral_window.take()
                    && let Some(mut reused) = self.windows.remove(&reused_id)
                {
                    *reused.shell.workspace_mut() = detached_ws;
                    reused.bounds = *new_window_bounds;
                    reused.visible = true;
                    reused.visual_stealth = false;
                    reused.visual_opacity = 1.0;
                    reused.is_ephemeral = true;
                    reused.click_through = true;
                    self.z_order_counter = self.z_order_counter.saturating_add(1);
                    reused.z_order = self.z_order_counter;
                    let reused_hwnd = reused.native_handle;
                    if let Some(plat_id) = reused.platform_id {
                        self.pending_commands
                            .push(WindowCommand::SetTargetClickThrough {
                                target: plat_id,
                                click_through: true,
                            });
                        self.pending_commands
                            .push(WindowCommand::SetTargetOuterPosition {
                                target: plat_id,
                                x,
                                y,
                            });
                        self.pending_commands.push(WindowCommand::SetTargetVisible {
                            target: plat_id,
                            visible: true,
                        });
                    }
                    self.windows.insert(*new_window_id, reused);
                    // 复用阶段 1 临时活窗时重新绑定其原生句柄至协调器，自动维持 Z 序排除防自遮挡。
                    if let Ok(mut coord) = self.drag_coordinator.lock() {
                        let _ = coord.bind_live_window_native_handle(*new_window_id, reused_hwnd);
                    }
                } else {
                    self.z_order_counter = self.z_order_counter.saturating_add(1);
                    let z_order = self.z_order_counter;
                    let shell = WorkspaceWindowShell::new(detached_ws, self.shell_config.clone())
                        .with_shared_drag_coordinator(Arc::clone(&self.drag_coordinator));
                    let token = WindowLaunchToken::next();
                    self.pending_launch_tokens.insert(token, *new_window_id);
                    self.windows.insert(
                        *new_window_id,
                        ManagedWorkspaceWindow {
                            shell,
                            platform_id: None,
                            is_main_window: false,
                            bounds: *new_window_bounds,
                            visible: true,
                            visual_stealth: false,
                            visual_opacity: 1.0,
                            click_through: true,
                            native_handle: None,
                            accepts_dock_drop: true,
                            is_ephemeral: true,
                            z_order,
                        },
                    );
                    let mut cfg = WindowConfig {
                        title: "Workspace".to_owned(),
                        width: new_window_bounds.width.round().max(320.0) as u32,
                        height: new_window_bounds.height.round().max(240.0) as u32,
                        ..WindowConfig::default()
                    }
                    .with_role(WindowRole::Standard)
                    .with_launch_token(token)
                    .with_initial_position(Some((x, y)));
                    // 阶段 1 拆出活窗严格采用无激活 + 鼠标穿透语义，未落定前不抢焦且防自遮挡。
                    cfg.floating_policy.no_activate = true;
                    cfg.floating_policy.click_through = true;
                    self.pending_commands.push(WindowCommand::OpenWindow(cfg));
                }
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
                if let Some(win) = self.windows.get_mut(window_id) {
                    win.bounds = *window_bounds;
                    if let Some(plat_id) = win.platform_id {
                        self.pending_commands
                            .push(WindowCommand::SetTargetOuterPosition {
                                target: plat_id,
                                x: window_bounds.x.round() as i32,
                                y: window_bounds.y.round() as i32,
                            });
                    }
                }
            }
            LiveTabDragAction::ReattachedToTabStrip {
                destroyed_window_id,
                ..
            } => {
                self.set_window_visibility(*destroyed_window_id, false, true);
                if self
                    .windows
                    .get(destroyed_window_id)
                    .is_some_and(|w| w.is_ephemeral)
                {
                    self.reusable_ephemeral_window = Some(*destroyed_window_id);
                }
            }
            _ => {}
        }

        // 4. 分发目标窗口 L2 分屏预览叠加层（映射至目标窗本地逻辑坐标，仅分发给 `indicator.target_window_id`）。
        self.sync_docking_preview_and_dragged_opacity(step);
        self.sync_live_window_counts();
    }

    fn sync_docking_preview_and_dragged_opacity(&mut self, step: &LiveTabDragStep) {
        let is_terminal = matches!(
            step.action,
            LiveTabDragAction::CommittedInPlace { .. }
                | LiveTabDragAction::CommittedEdgeOrNestDock { .. }
                | LiveTabDragAction::RolledBack { .. }
        );
        let dimmed_window_id = if !is_terminal && step.should_dim_dragged_window() {
            match &step.phase {
                Some(LiveTabDragPhase::DetachedLiveWindow { live_window_id, .. }) => {
                    Some(*live_window_id)
                }
                Some(LiveTabDragPhase::AttachedInTabStrip { .. }) | None => None,
            }
        } else {
            None
        };
        let all_ids: Vec<WorkspaceWindowId> = self.windows.keys().copied().collect();
        for id in all_ids {
            let target_alpha = if Some(id) == dimmed_window_id {
                PREVIEW_DRAGGED_WINDOW_ALPHA
            } else {
                1.0
            };
            self.set_window_visual_opacity(id, target_alpha);
        }

        // 仅在内容区延迟预览态（`should_dim_dragged_window()` 为真）分发目标窗 L2 预览；
        // 整窗标签栏 0ms 实时合入（`live_dock_applied == true`）直接改树，严禁残留 L2 预览叠加层。
        let preview_dispatch = if is_terminal || !step.should_dim_dragged_window() {
            None
        } else if let Some(LiveTabDragPhase::DetachedLiveWindow {
            hover_indicator: Some(indicator),
            ..
        }) = &step.phase
        {
            self.windows
                .get(&indicator.target_window_id)
                .map(|target_win| {
                    let local_rect = Rect::new(
                        (indicator.indicator_rect.x - target_win.bounds.x) as f32,
                        (indicator.indicator_rect.y - target_win.bounds.y) as f32,
                        indicator.indicator_rect.width as f32,
                        indicator.indicator_rect.height as f32,
                    );
                    (
                        indicator.target_window_id,
                        WorkspaceDockingPreviewSpec {
                            rect: local_rect,
                            is_nest: indicator.is_nest,
                        },
                    )
                })
        } else {
            None
        };

        for (&id, win) in &mut self.windows {
            if let Some((target_id, spec)) = preview_dispatch
                && id == target_id
            {
                win.shell.set_docking_preview_target(Some(spec));
            } else {
                win.shell.set_docking_preview_target(None);
            }
        }
    }

    fn clear_all_docking_previews(&mut self) {
        for win in self.windows.values_mut() {
            win.shell
                .set_docking_preview_target_with_policy(None, MotionPolicy::disabled());
        }
    }

    fn set_window_visual_opacity(&mut self, window_id: WorkspaceWindowId, opacity: f32) {
        let Some(win) = self.windows.get_mut(&window_id) else {
            return;
        };
        let clamped = if opacity.is_finite() {
            opacity.clamp(0.05, 1.0)
        } else {
            1.0
        };
        if (win.visual_opacity - clamped).abs() <= 1e-4 {
            return;
        }
        win.visual_opacity = clamped;
        if let Some(target) = win.platform_id {
            self.pending_commands
                .push(WindowCommand::SetTargetVisualOpacity {
                    target,
                    opacity: clamped,
                });
        }
    }

    fn apply_rollback(&mut self, rollback: &LiveTabDragStep, entries: &[LiveWindowEntry]) {
        self.sync_entries_into_shells(entries);
        self.clear_excluded_native_handles();

        if let LiveTabDragAction::RolledBack {
            restored_window_ids,
            destroyed_temp_windows,
        } = &rollback.action
        {
            for &temp_id in destroyed_temp_windows {
                self.mark_window_hidden_and_queue_recycle(temp_id);
            }
            for &restored_id in restored_window_ids {
                self.set_window_visibility(restored_id, true, false);
                if let Some(entry) = entries.iter().find(|e| e.window_id == restored_id)
                    && let Some(win) = self.windows.get_mut(&restored_id)
                {
                    win.bounds = entry.bounds;
                    if let Some(plat_id) = win.platform_id {
                        self.pending_commands
                            .push(WindowCommand::SetTargetOuterPosition {
                                target: plat_id,
                                x: entry.bounds.x.round() as i32,
                                y: entry.bounds.y.round() as i32,
                            });
                    }
                }
            }
        }
        for &shown_id in &rollback.shown_windows {
            self.set_window_visibility(shown_id, true, false);
        }
        if let Some(reusable) = self.reusable_ephemeral_window.take() {
            self.mark_window_hidden_and_queue_recycle(reusable);
        }
        self.clear_all_docking_previews();
        // 取消/看门狗中断回滚后，对所有非待回收窗口 100% 幂等退出保捕获视觉隐身、半透明与穿透态。
        let surviving_ids: Vec<WorkspaceWindowId> = self
            .windows
            .keys()
            .copied()
            .filter(|id| !self.pending_deferred_recycles.contains(id))
            .collect();
        for id in surviving_ids {
            self.restore_window_stealth_and_click_through(id);
        }
        self.capture_source_window = None;
        self.sync_live_window_counts();
    }

    fn sync_entries_into_shells(&mut self, entries: &[LiveWindowEntry]) {
        for entry in entries {
            if let Some(win) = self.windows.get_mut(&entry.window_id) {
                *win.shell.workspace_mut() = entry.workspace.clone();
                win.bounds = entry.bounds;
            }
        }
    }

    fn set_window_visibility(
        &mut self,
        window_id: WorkspaceWindowId,
        visible: bool,
        sync_excluded_handles: bool,
    ) {
        let is_capture_source = self.capture_source_window == Some(window_id);
        let Some(win) = self.windows.get_mut(&window_id) else {
            return;
        };
        let prev = win.visible;
        let was_stealth = win.visual_stealth;
        let is_ephemeral = win.is_ephemeral;
        win.visible = visible;
        let plat_id = win.platform_id;
        let hwnd = win.native_handle;
        if is_capture_source || was_stealth {
            // 持有鼠标捕获的源窗在试停期严格走保捕获视觉隐身通道，绝不发 SetTargetVisible(false) / SW_HIDE。
            let target_stealth = !visible;
            win.visual_stealth = target_stealth;
            if (prev != visible || was_stealth != target_stealth)
                && let Some(target) = plat_id
            {
                self.pending_commands
                    .push(WindowCommand::SetTargetVisualStealth {
                        target,
                        stealth: target_stealth,
                    });
            }
        } else if prev != visible
            && let Some(target) = plat_id
        {
            self.pending_commands
                .push(WindowCommand::SetTargetVisible { target, visible });
        }
        if sync_excluded_handles && let Some(handle) = hwnd {
            if !visible {
                self.add_excluded_native_handle(handle);
            } else if !is_ephemeral {
                self.remove_excluded_native_handle(handle);
            }
        }
    }

    fn restore_window_stealth_and_click_through(&mut self, window_id: WorkspaceWindowId) {
        let Some(win) = self.windows.get_mut(&window_id) else {
            return;
        };
        let plat_id = win.platform_id;
        if win.visual_stealth {
            win.visual_stealth = false;
            win.visible = true;
            if let Some(target) = plat_id {
                self.pending_commands
                    .push(WindowCommand::SetTargetVisualStealth {
                        target,
                        stealth: false,
                    });
            }
        }
        if win.visual_opacity < 1.0 - 1e-4 {
            win.visual_opacity = 1.0;
            if let Some(target) = plat_id {
                self.pending_commands
                    .push(WindowCommand::SetTargetVisualOpacity {
                        target,
                        opacity: 1.0,
                    });
            }
        }
        if win.click_through && !win.is_ephemeral {
            win.click_through = false;
            if let Some(target) = plat_id {
                self.pending_commands
                    .push(WindowCommand::SetTargetClickThrough {
                        target,
                        click_through: false,
                    });
            }
        }
    }

    fn mark_window_hidden_and_queue_recycle(&mut self, window_id: WorkspaceWindowId) {
        self.set_window_visibility(window_id, false, false);
        self.enqueue_deferred_recycle(window_id);
    }

    fn enqueue_deferred_recycle(&mut self, window_id: WorkspaceWindowId) {
        if !self.pending_deferred_recycles.contains(&window_id) {
            self.pending_deferred_recycles.push(window_id);
        }
    }

    fn add_excluded_native_handle(&mut self, hwnd: isize) {
        if let Ok(mut coord) = self.drag_coordinator.lock() {
            let mut handles = coord.excluded_native_handles().to_vec();
            if !handles.contains(&hwnd) {
                handles.push(hwnd);
                coord.set_excluded_native_handles(handles);
            }
        }
    }

    fn remove_excluded_native_handle(&mut self, hwnd: isize) {
        if let Ok(mut coord) = self.drag_coordinator.lock() {
            let mut handles = coord.excluded_native_handles().to_vec();
            let before = handles.len();
            handles.retain(|&h| h != hwnd);
            if handles.len() != before {
                coord.set_excluded_native_handles(handles);
            }
        }
    }

    fn clear_excluded_native_handles(&mut self) {
        if let Ok(mut coord) = self.drag_coordinator.lock() {
            coord.set_excluded_native_handles(Vec::new());
        }
    }

    fn sync_live_window_counts(&mut self) {
        let count = self.visible_window_count().max(1);
        for win in self.windows.values_mut() {
            win.shell.set_live_window_count(count);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workspace_delegate::{WorkspaceContentRenderContext, WorkspaceTabMeta};
    use unbound_platform::{ZOrderHitTarget, ZOrderProbeFilter};
    use unbound_workspace::{ContentId, LayoutNode, TabSlotKind, WorkspacePolicy};

    struct TestDelegate {
        rendered: Vec<(WorkspaceWindowId, ContentId)>,
        lifecycle_count: usize,
    }

    impl TestDelegate {
        fn new() -> Self {
            Self {
                rendered: Vec::new(),
                lifecycle_count: 0,
            }
        }
    }

    impl WorkspaceDelegate for TestDelegate {
        fn tab_meta(&self, content_id: ContentId) -> WorkspaceTabMeta {
            WorkspaceTabMeta::new(format!("Tab {}", content_id.raw()))
        }

        fn render_content(
            &mut self,
            content_id: ContentId,
            ctx: &WorkspaceContentRenderContext,
            _ui: &mut ViewBuilder<'_>,
        ) {
            self.rendered.push((ctx.window_id, content_id));
        }

        fn on_lifecycle_event(&mut self, _event: &unbound_workspace::WorkspaceLifecycleEvent) {
            self.lifecycle_count += 1;
        }
    }

    struct OccludingProbe {
        external_hwnd: isize,
        occlude_rect: LayoutRect,
    }

    impl PlatformDragProbe for OccludingProbe {
        fn current_process_elevation(&self) -> unbound_platform::ProcessElevationLevel {
            unbound_platform::ProcessElevationLevel::Standard
        }

        fn current_process_integrity(&self) -> unbound_platform::ProcessIntegrityLevel {
            unbound_platform::ProcessIntegrityLevel::Medium
        }

        fn probe_topmost_window_at_point(
            &self,
            x: i32,
            y: i32,
            _filter: &ZOrderProbeFilter,
        ) -> ZOrderHitTarget {
            let fx = x as f64;
            let fy = y as f64;
            if fx >= self.occlude_rect.x
                && fx <= self.occlude_rect.x + self.occlude_rect.width
                && fy >= self.occlude_rect.y
                && fy <= self.occlude_rect.y + self.occlude_rect.height
            {
                ZOrderHitTarget::ExternalWindow {
                    hwnd: self.external_hwnd,
                    process_id: 9999,
                    rect: unbound_platform::ScreenRect::new(
                        self.occlude_rect.x as i32,
                        self.occlude_rect.y as i32,
                        self.occlude_rect.width as u32,
                        self.occlude_rect.height as u32,
                    ),
                }
            } else {
                ZOrderHitTarget::Unsupported
            }
        }

        fn probe_external_drag_feedback(
            &self,
            _cursor_screen: (i32, i32),
            _source_integrity: unbound_platform::ProcessIntegrityLevel,
            _negotiated_effect: unbound_platform::FileDragEffect,
            _filter: &ZOrderProbeFilter,
        ) -> unbound_platform::ExternalDragFeedback {
            unbound_platform::ExternalDragFeedback {
                target_hwnd: None,
                target_process_id: None,
                target_process_name: None,
                target_integrity: unbound_platform::ProcessIntegrityLevel::Medium,
                cursor_is_no_drop: false,
                negotiated_effect: unbound_platform::FileDragEffect::None,
                reject_reason: None,
            }
        }

        fn sample_elevated_drag_hover(
            &self,
            _filter: &ZOrderProbeFilter,
        ) -> (bool, Option<isize>, (i32, i32)) {
            (true, None, (0, 0))
        }
    }

    fn contains_content_id(node: &LayoutNode, target: ContentId) -> bool {
        match node {
            LayoutNode::TabGroup(g) => g.slots.iter().any(|slot| match &slot.kind {
                TabSlotKind::Page(cid) => *cid == target,
                TabSlotKind::Nested(inner) => contains_content_id(inner, target),
            }),
            LayoutNode::Split(split) => split
                .children
                .iter()
                .any(|child| contains_content_id(child, target)),
        }
    }

    fn workspace_has_content(ws: &Workspace, target: ContentId) -> bool {
        contains_content_id(ws.root(), target)
    }

    fn make_two_tab_workspace(win_id: u64, c1: u64, c2: u64) -> (Workspace, SlotId, SlotId) {
        let mut ws = Workspace::new(
            WorkspaceWindowId::new(win_id),
            win_id == 1,
            ContentId::new(c1),
            WorkspacePolicy::default(),
        );
        let root_group = ws.root().id();
        let LayoutNode::TabGroup(g) = ws.root() else {
            panic!("expected root TabGroup");
        };
        let s1 = g.slots[0].id;
        let s2 = ws
            .add_tab(root_group, ContentId::new(c2), false)
            .expect("open c2");
        (ws, s1, s2)
    }

    fn make_single_tab_workspace(win_id: u64, c1: u64) -> (Workspace, SlotId) {
        let ws = Workspace::new(
            WorkspaceWindowId::new(win_id),
            win_id == 1,
            ContentId::new(c1),
            WorkspacePolicy::default(),
        );
        let LayoutNode::TabGroup(g) = ws.root() else {
            panic!("expected root TabGroup");
        };
        let s1 = g.slots[0].id;
        (ws, s1)
    }

    #[test]
    fn titlebar_drag_splits_between_single_window_os_move_and_multi_window_live_dock() {
        let win1 = WorkspaceWindowId::new(1);
        let (ws1, _s1) = make_single_tab_workspace(1, 101);
        let mut host = MultiWindowWorkspaceHost::new(
            win1,
            ws1,
            LayoutRect::new(0.0, 0.0, 800.0, 600.0),
            WorkspaceShellConfig::default(),
            TestDelegate::new(),
        );

        // 单可见窗必须走 OS 原生拖动。
        let action = host
            .begin_titlebar_drag(win1, Point2D::new(200.0, 16.0), 0)
            .expect("single window titlebar drag");
        assert_eq!(action, TitleBarDragAction::OsNativeMove);

        // 注册第 2 个可见窗后，标题栏拖拽必须切换为整窗实时停靠。
        let win2 = WorkspaceWindowId::new(2);
        let (ws2, _s2) = make_single_tab_workspace(2, 201);
        host.register_window(win2, ws2, LayoutRect::new(900.0, 0.0, 800.0, 600.0), false);
        let action2 = host
            .begin_titlebar_drag(win2, Point2D::new(1100.0, 16.0), 10)
            .expect("multi window titlebar drag");
        assert_eq!(action2, TitleBarDragAction::LiveWholeWindowDock);

        let _ = host.cancel_drag(DragCancelReason::EscapeKey);
    }

    #[test]
    fn tear_out_cross_window_live_dock_hides_source_renders_same_content_and_recycles_with_fence() {
        let win1 = WorkspaceWindowId::new(1);
        let win2 = WorkspaceWindowId::new(2);
        let (ws1, _s1, s2) = make_two_tab_workspace(1, 101, 102);
        let (ws2, _s3) = make_single_tab_workspace(2, 201);

        let policy = DragPolicy {
            live_dock_dwell_ms: 0,
            ..DragPolicy::default()
        };

        let mut host = MultiWindowWorkspaceHost::new(
            win1,
            ws1,
            LayoutRect::new(0.0, 0.0, 800.0, 600.0),
            WorkspaceShellConfig::default(),
            TestDelegate::new(),
        )
        .with_drag_policy(policy)
        .with_drag_probe(Arc::new(OccludingProbe {
            external_hwnd: 0,
            occlude_rect: LayoutRect::new(-1000.0, -1000.0, 0.0, 0.0),
        }));
        host.bind_platform_window(win1, PlatformWindowId(1), Some(0x1001));
        host.register_window(win2, ws2, LayoutRect::new(900.0, 0.0, 800.0, 600.0), false);
        host.bind_platform_window(win2, PlatformWindowId(2), Some(0x2002));

        let undo_before = host
            .window_shell(win2)
            .unwrap()
            .workspace()
            .undo_stack()
            .undo_len();

        // 1. 从 win1 拖出标签 102，越过 36dp 阈值触发 SW_SHOWNOACTIVATE 无激活拆窗。
        host.begin_tab_drag(win1, s2, Point2D::new(220.0, 16.0), false, 0)
            .expect("begin tab drag");

        let step_tear = host
            .update_drag(
                Point2D::new(500.0, 300.0),
                WorkspaceDragModifiers::default(),
                16,
            )
            .expect("tear out step");
        let detached_id = match step_tear.action {
            LiveTabDragAction::DetachedToNewLiveWindow { new_window_id, .. } => new_window_id,
            other => panic!("expected DetachedToNewLiveWindow, got {other:?}"),
        };
        let cmds = host.drain_window_commands();
        let opened_cfg = cmds
            .iter()
            .find_map(|c| match c {
                WindowCommand::OpenWindow(cfg) => Some(cfg),
                _ => None,
            })
            .expect("must emit OpenWindow for detached live window");
        assert!(
            opened_cfg.floating_policy.no_activate,
            "detached live window must use SW_SHOWNOACTIVATE (no_activate = true)"
        );

        // 绑定新拆出窗的平台 ID 与原生句柄，模拟原生建窗完成。
        host.bind_platform_window(detached_id, PlatformWindowId(3), Some(0x3003));

        // 2. 移入 win2 内容区右缘：混合停靠下仅触发 L2 悬停预览与被拖窗半透明（alpha = 0.65），绝不提前改树。
        let step_dock = host
            .update_drag(
                Point2D::new(1650.0, 300.0),
                WorkspaceDragModifiers::default(),
                48,
            )
            .expect("content hover preview step");
        assert!(step_dock.should_dim_dragged_window());
        assert!(
            !workspace_has_content(
                host.window_shell(win2).unwrap().workspace(),
                ContentId::new(102)
            ),
            "target window must not mutate layout tree during content-area hover preview"
        );
        assert!(
            host.window_shell(win2)
                .unwrap()
                .active_docking_preview_spec()
                .is_some(),
            "target window must display L2 docking preview during content-area hover"
        );
        assert!(
            host.is_window_visible(detached_id),
            "detached window must remain visible (translucent alpha=0.65) during hover preview"
        );
        assert!(
            (host.window_visual_opacity(detached_id) - PREVIEW_DRAGGED_WINDOW_ALPHA).abs() < 1e-3,
            "detached window opacity must dim to 0.65 during content-area hover preview"
        );
        let preview_cmds = host.drain_window_commands();
        assert!(
            preview_cmds.iter().any(|c| matches!(
                c,
                WindowCommand::SetTargetVisualOpacity {
                    target: PlatformWindowId(3),
                    opacity,
                } if (*opacity - PREVIEW_DRAGGED_WINDOW_ALPHA).abs() < 1e-3
            )),
            "must emit SetTargetVisualOpacity(0.65) rather than hiding/destroying swapchain mid-drag"
        );

        // 3. 松手提交：原子写入分屏拓扑、清除 L2 预览，仅写入 1 条撤销记录并将临时窗排入延迟回收队列。
        let _committed = host.commit_drag().expect("commit drag");
        assert!(
            workspace_has_content(
                host.window_shell(win2).unwrap().workspace(),
                ContentId::new(102)
            ),
            "commit must atomically apply deferred split into win2"
        );
        assert!(
            host.window_shell(win2)
                .unwrap()
                .active_docking_preview_spec()
                .is_none(),
            "commit must clear L2 docking preview on win2"
        );
        assert_eq!(
            host.window_shell(win2)
                .unwrap()
                .workspace()
                .undo_stack()
                .undo_len(),
            undo_before + 1,
            "commit must record exactly 1 atomic undo entry on target window"
        );
        assert!(
            host.pending_deferred_recycles().contains(&detached_id),
            "hidden ephemeral window must be queued for deferred recycle"
        );
        let recycled = host.flush_deferred_recycles();
        assert!(recycled.contains(&detached_id));
        assert!(host.window_shell(detached_id).is_none());
        let close_cmds = host.drain_window_commands();
        assert!(
            close_cmds
                .iter()
                .any(|c| matches!(c, WindowCommand::CloseWindow(PlatformWindowId(3))))
        );
    }

    #[test]
    fn exit_hysteresis_external_occlusion_and_watchdog_cancel_all_rollback_atomically() {
        let win1 = WorkspaceWindowId::new(1);
        let win2 = WorkspaceWindowId::new(2);
        let (ws1, _s1) = make_single_tab_workspace(1, 101);
        let (ws2, _s2) = make_single_tab_workspace(2, 201);

        let policy = DragPolicy {
            live_dock_dwell_ms: 0,
            ..DragPolicy::default()
        };

        let mut host = MultiWindowWorkspaceHost::new(
            win1,
            ws1,
            LayoutRect::new(0.0, 0.0, 800.0, 600.0),
            WorkspaceShellConfig::default(),
            TestDelegate::new(),
        )
        .with_drag_policy(policy)
        .with_drag_probe(Arc::new(OccludingProbe {
            external_hwnd: 0xDEAD,
            // 仅遮挡 win1 左半区
            occlude_rect: LayoutRect::new(0.0, 0.0, 300.0, 600.0),
        }));
        host.bind_platform_window(win1, PlatformWindowId(1), Some(0x1001));
        host.register_window(win2, ws2, LayoutRect::new(900.0, 0.0, 800.0, 600.0), false);
        host.bind_platform_window(win2, PlatformWindowId(2), Some(0x2002));

        // 整窗拖动 win2 实时合入 win1 右侧未遮挡标签栏（x=480, y=16），验证保捕获视觉隐身。
        let action = host
            .begin_titlebar_drag(win2, Point2D::new(1100.0, 16.0), 0)
            .expect("begin whole window drag");
        assert_eq!(action, TitleBarDragAction::LiveWholeWindowDock);

        let _ = host
            .update_drag(
                Point2D::new(480.0, 16.0),
                WorkspaceDragModifiers::default(),
                16,
            )
            .expect("live reattach to win1 unoccluded tab bar");
        assert!(workspace_has_content(
            host.window_shell(win1).unwrap().workspace(),
            ContentId::new(201)
        ));
        assert!(!host.is_window_visible(win2));

        // 移入第三方遮挡区（x=100, y=300）：必须自动原子回滚并复显 win2。
        let _ = host
            .update_drag(
                Point2D::new(100.0, 300.0),
                WorkspaceDragModifiers::default(),
                32,
            )
            .expect("external occlusion must rollback tentative dock");
        assert!(
            !workspace_has_content(
                host.window_shell(win1).unwrap().workspace(),
                ContentId::new(201),
            ),
            "external occlusion must rollback win1 to baseline"
        );
        assert!(
            !host.is_window_visual_stealth(win2),
            "external occlusion rollback must exit visual stealth on capture source"
        );
        let stealth_cmds = host.drain_window_commands();
        assert!(
            !stealth_cmds.iter().any(|c| matches!(
                c,
                WindowCommand::SetTargetVisible {
                    target: PlatformWindowId(2),
                    visible: false
                }
            )),
            "capture source win2 must never receive SetTargetVisible(false) / SW_HIDE"
        );
        assert!(
            stealth_cmds.iter().any(|c| matches!(
                c,
                WindowCommand::SetTargetVisualStealth {
                    target: PlatformWindowId(2),
                    stealth: true
                }
            )),
            "capture source win2 must enter capture-preserving visual stealth on tentative dock"
        );
        assert!(
            stealth_cmds.iter().any(|c| matches!(
                c,
                WindowCommand::SetTargetVisualStealth {
                    target: PlatformWindowId(2),
                    stealth: false
                }
            )),
            "capture source win2 must idempotently exit visual stealth on rollback"
        );
        assert!(
            host.is_window_visible(win2),
            "external occlusion must re-show win2"
        );

        // 再次悬停至 win1 内容区右缘触发预览（alpha = 0.65），随后用看门狗 Esc 取消：零脏树、零撤销污染且幂等复原透明度。
        let undo_before = host
            .window_shell(win1)
            .unwrap()
            .workspace()
            .undo_stack()
            .undo_len();
        let _ = host.update_drag(
            Point2D::new(720.0, 300.0),
            WorkspaceDragModifiers::default(),
            48,
        );
        assert!(host.is_window_visible(win2));
        assert!((host.window_visual_opacity(win2) - PREVIEW_DRAGGED_WINDOW_ALPHA).abs() < 1e-3);
        assert!(
            host.window_shell(win1)
                .unwrap()
                .active_docking_preview_spec()
                .is_some()
        );

        let mut esc_input = WatchdogTickInput::healthy(64);
        esc_input.escape_pressed = true;
        let verdict = host.tick_watchdog(esc_input);
        assert_eq!(
            verdict,
            WatchdogVerdict::CancelAndRollback(DragCancelReason::EscapeKey)
        );
        assert!(host.is_window_visible(win2));
        assert!((host.window_visual_opacity(win2) - 1.0).abs() < 1e-3);
        assert!(
            host.window_shell(win1)
                .unwrap()
                .active_docking_preview_spec()
                .is_none()
        );
        assert!(!workspace_has_content(
            host.window_shell(win1).unwrap().workspace(),
            ContentId::new(201),
        ));
        assert_eq!(
            host.window_shell(win1)
                .unwrap()
                .workspace()
                .undo_stack()
                .undo_len(),
            undo_before,
            "cancel rollback must not pollute undo stack"
        );
    }
}
