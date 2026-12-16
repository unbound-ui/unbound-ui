//! Spec #1818 / 工单 #1821：L1 高保真 OS 仿真无头回归矩阵。
//!
//! 本套件通过高保真 OS 仿真底座（`HighFidelityOsSim`）彻底消除传统无头测试盲区：
//! - 强制为全部窗口分配非零 `HWND`，严禁 `native_handle = None` 短路；
//! - 支持 100% / 150% / 200% 混合 DPI 双屏物理 `screen_px` 精确校验；
//! - 阶段 1 临时活窗真实占据最顶层 Z 序，若未开启 `click_through` 或未排除句柄必然自遮挡；
//! - 对持有 `SetCapture` 的捕获源窗误调 `SetTargetVisible(false)`（`SW_HIDE`）自动触发
//!   `Focused(false) + CaptureLost` 陷阱并由看门狗强制回滚；
//! - 同步驱动 `MultiWindowCoordinator`，逐帧校验 `window_visual_stealth` / `window_click_through`
//!   离屏状态表与 `FloatingLiveSync` 队列零残留。

use std::sync::{Arc, Mutex};

use rustc_hash::FxHashMap;
use unbound_app::{
    AppContext, AppEvent, Application, DirtyFlags, DragCancelReason, DragDpiConverter,
    EventOutcome, FocusSwitchTarget, MultiWindowCoordinator, MultiWindowWorkspaceHost, ViewBuilder,
    WatchdogTickInput, WatchdogVerdict, WindowCommand, WorkspaceContentRenderContext,
    WorkspaceDelegate, WorkspaceDragModifiers, WorkspaceShellConfig, WorkspaceTabMeta,
};
use unbound_platform::{
    FloatingWindowCapabilities, MonitorWorkArea, PlatformDragProbe, ScreenRect, WindowConfig,
    WindowId as PlatformWindowId, ZOrderHitTarget, ZOrderProbeFilter,
};
use unbound_workspace::{
    ContentId, DragPolicy, LayoutNode, LayoutRect, LiveTabDragAction, Point2D, SlotId, TabSlotKind,
    WindowId as WorkspaceWindowId, Workspace, WorkspacePolicy,
};

#[derive(Default)]
struct DummyApp;

impl Application for DummyApp {
    type State = ();

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {}

    fn reduce(
        &mut self,
        _state: &mut Self::State,
        _event: AppEvent,
        _ctx: &mut AppContext,
    ) -> EventOutcome {
        EventOutcome::new(DirtyFlags::NONE)
    }

    fn view(&mut self, _state: &Self::State, _view: &mut ViewBuilder<'_>) {}
}

struct SimDelegate;

impl WorkspaceDelegate for SimDelegate {
    fn tab_meta(&self, content_id: ContentId) -> WorkspaceTabMeta {
        WorkspaceTabMeta::new(format!("Tab {}", content_id.raw()))
    }

    fn render_content(
        &mut self,
        _content_id: ContentId,
        _ctx: &WorkspaceContentRenderContext,
        _ui: &mut ViewBuilder<'_>,
    ) {
    }
}

/// 仿真 OS 单个原生窗口状态记录。
#[derive(Clone, Debug)]
struct SimOsWindow {
    plat_id: PlatformWindowId,
    hwnd: isize,
    outer_rect_px: ScreenRect,
    visible: bool,
    visual_stealth: bool,
    click_through: bool,
    z_order: u64,
    has_capture: bool,
}

/// 仿真第三方外部应用窗口。
#[derive(Clone, Debug)]
struct SimExternalWindow {
    hwnd: isize,
    process_id: u32,
    rect_px: ScreenRect,
    z_order: u64,
}

/// 高保真 OS 仿真共享状态，同时作为 `PlatformDragProbe` 真源。
#[derive(Default)]
struct OsSimState {
    windows: FxHashMap<PlatformWindowId, SimOsWindow>,
    external_windows: Vec<SimExternalWindow>,
    next_z_order: u64,
    probe_points_px: Vec<(i32, i32)>,
    sw_hide_capture_trap_hits: usize,
    sw_hide_trap_pending: bool,
}

impl OsSimState {
    fn next_z(&mut self) -> u64 {
        self.next_z_order = self.next_z_order.saturating_add(1);
        self.next_z_order
    }
}

struct HighFidelityOsProbe {
    state: Arc<Mutex<OsSimState>>,
}

impl PlatformDragProbe for HighFidelityOsProbe {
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
        filter: &ZOrderProbeFilter,
    ) -> ZOrderHitTarget {
        let mut guard = self.state.lock().expect("os sim state lock");
        guard.probe_points_px.push((x, y));

        let contains = |r: ScreenRect| -> bool {
            let x64 = i64::from(x);
            let y64 = i64::from(y);
            let left = i64::from(r.x);
            let top = i64::from(r.y);
            let right = left + i64::from(r.width);
            let bottom = top + i64::from(r.height);
            x64 >= left && x64 < right && y64 >= top && y64 < bottom
        };

        let mut best_z = 0u64;
        let mut best_target = ZOrderHitTarget::DesktopBlank;

        // 扫描自有窗口（按真实 Win32 z_order.rs 语义跳过隐藏/隐身/穿透/排除集，否则真实参与 Z 序占位）。
        for win in guard.windows.values() {
            assert_ne!(win.hwnd, 0, "L1 OS sim forbids zero/null HWND shortcut");
            if !win.visible || win.visual_stealth || win.click_through {
                continue;
            }
            if filter.excluded_hwnds.contains(&win.hwnd) {
                continue;
            }
            if contains(win.outer_rect_px) && win.z_order >= best_z {
                best_z = win.z_order;
                if filter.app_target_hwnds.contains(&win.hwnd) {
                    best_target = ZOrderHitTarget::AppWindow {
                        hwnd: win.hwnd,
                        rect: win.outer_rect_px,
                    };
                } else {
                    best_target = ZOrderHitTarget::ExternalWindow {
                        hwnd: win.hwnd,
                        process_id: 1,
                        rect: win.outer_rect_px,
                    };
                }
            }
        }

        // 扫描第三方外部应用窗口（绝不穿透）。
        for ext in &guard.external_windows {
            if contains(ext.rect_px) && ext.z_order >= best_z {
                best_z = ext.z_order;
                best_target = ZOrderHitTarget::ExternalWindow {
                    hwnd: ext.hwnd,
                    process_id: ext.process_id,
                    rect: ext.rect_px,
                };
            }
        }

        best_target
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

/// 综合驱动 `MultiWindowWorkspaceHost` + `MultiWindowCoordinator` + `HighFidelityOsSim` 的 L1 测试夹具。
struct L1DragRig {
    host: MultiWindowWorkspaceHost<SimDelegate>,
    coord: MultiWindowCoordinator<DummyApp>,
    sim: Arc<Mutex<OsSimState>>,
    dpi_converter: DragDpiConverter,
    next_plat_id: u64,
    next_hwnd: isize,
}

impl L1DragRig {
    fn new(
        main_ws: Workspace,
        main_bounds_dp: LayoutRect,
        policy: DragPolicy,
        monitors: Option<&[MonitorWorkArea]>,
    ) -> Self {
        let sim = Arc::new(Mutex::new(OsSimState::default()));
        let probe: Arc<dyn PlatformDragProbe> = Arc::new(HighFidelityOsProbe {
            state: Arc::clone(&sim),
        });
        let dpi_converter = monitors
            .map(DragDpiConverter::from_monitors)
            .unwrap_or_else(|| DragDpiConverter::from_uniform_scale(1.0));

        let mut host = MultiWindowWorkspaceHost::new(
            WorkspaceWindowId::new(1),
            main_ws,
            main_bounds_dp,
            WorkspaceShellConfig::default(),
            SimDelegate,
        )
        .with_drag_policy(policy)
        .with_drag_probe(probe);
        host.set_dpi_converter(dpi_converter.clone());

        let mut coord = MultiWindowCoordinator::new(
            WindowConfig::default(),
            |_: PlatformWindowId, _: &WindowConfig| DummyApp,
        );
        coord.set_headless_capabilities(FloatingWindowCapabilities::win32_full());
        if let Some(m) = monitors {
            coord.set_headless_work_areas(m.to_vec());
        }

        let mut rig = Self {
            host,
            coord,
            sim,
            dpi_converter,
            next_plat_id: 100,
            next_hwnd: 0x10_0000,
        };
        rig.bind_new_os_window(WorkspaceWindowId::new(1), main_bounds_dp, false);
        rig
    }

    fn add_window(
        &mut self,
        ws_id: WorkspaceWindowId,
        ws: Workspace,
        bounds_dp: LayoutRect,
    ) -> (PlatformWindowId, isize) {
        self.host.register_window(ws_id, ws, bounds_dp, false);
        self.bind_new_os_window(ws_id, bounds_dp, false)
    }

    fn add_external_window(&mut self, hwnd: isize, rect_px: ScreenRect) {
        let mut s = self.sim.lock().expect("os sim lock");
        let z = s.next_z();
        s.external_windows.push(SimExternalWindow {
            hwnd,
            process_id: 9999,
            rect_px,
            z_order: z,
        });
    }

    fn bind_new_os_window(
        &mut self,
        ws_id: WorkspaceWindowId,
        bounds_dp: LayoutRect,
        click_through: bool,
    ) -> (PlatformWindowId, isize) {
        self.next_plat_id += 1;
        self.next_hwnd += 0x100;
        let plat_id = PlatformWindowId(self.next_plat_id);
        let hwnd = self.next_hwnd;
        let rect_px = self.dpi_converter.logical_rect_to_screen_rect(bounds_dp);

        let mut cfg = WindowConfig {
            width: rect_px.width.max(1),
            height: rect_px.height.max(1),
            ..WindowConfig::default()
        }
        .with_initial_position(Some((rect_px.x, rect_px.y)));
        cfg.floating_policy.click_through = click_through;
        self.coord.register_headless_window(plat_id, cfg);
        self.coord.set_window_hwnd(plat_id, Some(hwnd));

        self.host.bind_platform_window(ws_id, plat_id, Some(hwnd));
        {
            let mut s = self.sim.lock().expect("os sim lock");
            let z = s.next_z();
            s.windows.insert(
                plat_id,
                SimOsWindow {
                    plat_id,
                    hwnd,
                    outer_rect_px: rect_px,
                    visible: true,
                    visual_stealth: false,
                    click_through,
                    z_order: z,
                    has_capture: false,
                },
            );
        }
        (plat_id, hwnd)
    }

    fn set_capture_owner(&mut self, ws_id: Option<WorkspaceWindowId>) {
        let target_plat = ws_id.and_then(|id| self.host.platform_window_id(id));
        let mut s = self.sim.lock().expect("os sim lock");
        for win in s.windows.values_mut() {
            win.has_capture = Some(win.plat_id) == target_plat;
        }
    }

    /// 排空宿主 `WindowCommand`：同步推进高保真仿真 OS（含 `SW_HIDE` 捕获取消陷阱）与 `MultiWindowCoordinator`。
    fn flush_commands(&mut self) -> Vec<WindowCommand> {
        let cmds = self.host.drain_window_commands();
        for cmd in &cmds {
            self.apply_cmd_to_sim_and_coord(cmd);
        }
        // 清理协调器本轮挂起的同步，避免跨步堆积。
        let _ = self.coord.take_pending_floating_syncs();
        let _ = self.coord.take_pending_window_activations();
        cmds
    }

    fn apply_cmd_to_sim_and_coord(&mut self, cmd: &WindowCommand) {
        match cmd {
            WindowCommand::OpenWindow(cfg) => {
                let Some(token) = cfg.launch_token else {
                    return;
                };
                self.next_plat_id += 1;
                self.next_hwnd += 0x100;
                let plat_id = PlatformWindowId(self.next_plat_id);
                let hwnd = self.next_hwnd;
                self.coord.register_headless_window(plat_id, cfg.clone());
                self.coord.set_window_hwnd(plat_id, Some(hwnd));
                let _ = self
                    .coord
                    .set_target_window_click_through(plat_id, cfg.floating_policy.click_through);
                let (x, y) = cfg.initial_position.unwrap_or((0, 0));
                let rect_px = ScreenRect::new(x, y, cfg.width.max(1), cfg.height.max(1));
                {
                    let mut s = self.sim.lock().expect("os sim lock");
                    let z = s.next_z();
                    // 阶段 1 临时活窗真实以最高 Z 序占位，验证穿透与句柄排除是否防自遮挡。
                    s.windows.insert(
                        plat_id,
                        SimOsWindow {
                            plat_id,
                            hwnd,
                            outer_rect_px: rect_px,
                            visible: true,
                            visual_stealth: false,
                            click_through: cfg.floating_policy.click_through,
                            z_order: z,
                            has_capture: false,
                        },
                    );
                }
                let _ = self.host.complete_window_launch(token, plat_id, Some(hwnd));
                // 排空 complete_window_launch 可能追加的穿透命令。
                let followups = self.host.drain_window_commands();
                for f in &followups {
                    self.apply_cmd_to_sim_and_coord(f);
                }
            }
            WindowCommand::SetTargetOuterPosition { target, x, y } => {
                let _ = self.coord.set_target_window_outer_position(*target, *x, *y);
                let mut s = self.sim.lock().expect("os sim lock");
                if let Some(w) = s.windows.get_mut(target) {
                    w.outer_rect_px.x = *x;
                    w.outer_rect_px.y = *y;
                }
            }
            WindowCommand::SetTargetVisible { target, visible } => {
                let _ = self.coord.set_target_window_visible(*target, *visible);
                let mut s = self.sim.lock().expect("os sim lock");
                if let Some(w) = s.windows.get_mut(target) {
                    w.visible = *visible;
                    // SW_HIDE 捕获取消陷阱：对持有 SetCapture 的窗口调 SW_HIDE 必触发失焦+失捕！
                    if !*visible && w.has_capture {
                        w.has_capture = false;
                        s.sw_hide_capture_trap_hits += 1;
                        s.sw_hide_trap_pending = true;
                    }
                }
            }
            WindowCommand::SetTargetVisualStealth { target, stealth } => {
                let _ = self
                    .coord
                    .set_target_window_visual_stealth(*target, *stealth);
                let mut s = self.sim.lock().expect("os sim lock");
                if let Some(w) = s.windows.get_mut(target) {
                    // 保捕获视觉隐身绝不修改 w.visible，也绝不破坏 w.has_capture！
                    w.visual_stealth = *stealth;
                }
            }
            WindowCommand::SetTargetClickThrough {
                target,
                click_through,
            } => {
                let _ = self
                    .coord
                    .set_target_window_click_through(*target, *click_through);
                let mut s = self.sim.lock().expect("os sim lock");
                if let Some(w) = s.windows.get_mut(target) {
                    w.click_through = *click_through;
                }
            }
            WindowCommand::ActivateTargetWindow { target } => {
                let _ = self.coord.activate_target_window(*target);
                let mut s = self.sim.lock().expect("os sim lock");
                let z = s.next_z();
                if let Some(w) = s.windows.get_mut(target) {
                    w.visible = true;
                    w.z_order = z;
                }
            }
            WindowCommand::CloseWindow(target) => {
                let _ = self.coord.schedule_deferred_window_close(*target);
                let _ = self.coord.close_window(*target);
                let mut s = self.sim.lock().expect("os sim lock");
                s.windows.remove(target);
            }
            _ => {}
        }
    }

    fn take_sw_hide_trap_and_tick_watchdog(&mut self, now_ms: u64) -> Option<WatchdogVerdict> {
        let triggered = {
            let mut s = self.sim.lock().expect("os sim lock");
            let flag = s.sw_hide_trap_pending;
            s.sw_hide_trap_pending = false;
            flag
        };
        if !triggered {
            return None;
        }
        let mut input = WatchdogTickInput::healthy(now_ms);
        input.focus_switch = FocusSwitchTarget::ExternalProcess;
        input.capture_lost = true;
        Some(self.host.tick_watchdog(input))
    }

    fn assert_zero_stealth_or_click_through_leaks(&self) {
        for ws_id in self.host.window_ids() {
            assert!(
                !self.host.is_window_visual_stealth(ws_id),
                "window {ws_id:?} leaked visual_stealth=true in host"
            );
            assert!(
                !self.host.is_window_click_through(ws_id),
                "window {ws_id:?} leaked click_through=true in host"
            );
            if let Some(plat_id) = self.host.platform_window_id(ws_id) {
                assert_eq!(
                    self.coord.window_visual_stealth(plat_id),
                    Some(false),
                    "window {plat_id:?} leaked visual_stealth=true in MultiWindowCoordinator"
                );
                assert_eq!(
                    self.coord.window_click_through(plat_id),
                    Some(false),
                    "window {plat_id:?} leaked click_through=true in MultiWindowCoordinator"
                );
                let s = self.sim.lock().expect("os sim lock");
                if let Some(os_win) = s.windows.get(&plat_id) {
                    assert!(
                        !os_win.visual_stealth && !os_win.click_through && os_win.visible,
                        "OS window {plat_id:?} leaked stealth/click_through/hidden state: {os_win:?}"
                    );
                }
            }
        }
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
        .expect("add c2");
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
fn l1_full_continuous_drag_cycle_tear_out_reattach_redetach_80ms_split_12dp_exit_and_cross_commit()
{
    let win1 = WorkspaceWindowId::new(1);
    let win2 = WorkspaceWindowId::new(2);
    let (ws1, _s1, s2) = make_two_tab_workspace(1, 101, 102);
    let (ws2, _s3) = make_single_tab_workspace(2, 201);

    // 真实 80ms 边缘防掠过驻留 + 12dp 退出滞回带。
    let policy = DragPolicy::default();
    assert_eq!(policy.live_dock_dwell_ms, 80);

    let mut rig = L1DragRig::new(ws1, LayoutRect::new(0.0, 0.0, 800.0, 600.0), policy, None);
    rig.add_window(win2, ws2, LayoutRect::new(900.0, 0.0, 800.0, 600.0));

    // 1. 起拖并撕出为阶段 1 临时活窗（开启穿透 + 非零 HWND 排除，绝不自遮挡）。
    rig.host
        .begin_tab_drag(win1, s2, Point2D::new(220.0, 16.0), false, 0)
        .expect("begin tab drag");
    rig.set_capture_owner(Some(win1));

    let step_tear = rig
        .host
        .update_drag(
            Point2D::new(500.0, 300.0),
            WorkspaceDragModifiers::default(),
            16,
        )
        .expect("tear out");
    let temp1 = match step_tear.action {
        LiveTabDragAction::DetachedToNewLiveWindow { new_window_id, .. } => new_window_id,
        other => panic!("expected DetachedToNewLiveWindow, got {other:?}"),
    };
    let _ = rig.flush_commands();
    let temp1_plat = rig
        .host
        .platform_window_id(temp1)
        .expect("temp1 platform id bound");
    assert!(rig.host.is_window_click_through(temp1));
    assert_eq!(rig.coord.window_click_through(temp1_plat), Some(true));

    // 2. 不断手拖回原窗 W1 标签栏（±8dp 磁吸带 0ms 即时吸回）。
    let step_reattach = rig
        .host
        .update_drag(
            Point2D::new(180.0, 16.0),
            WorkspaceDragModifiers::default(),
            32,
        )
        .expect("reattach to win1 tab strip");
    assert!(
        matches!(
            step_reattach.action,
            LiveTabDragAction::ReattachedToTabStrip {
                target_window_id,
                ..
            } if target_window_id == win1
        ),
        "expected 0ms reattach to win1 tab strip, got {:?}",
        step_reattach.action
    );
    assert!(workspace_has_content(
        rig.host.window_shell(win1).unwrap().workspace(),
        ContentId::new(102)
    ));
    let _ = rig.flush_commands();

    // 3. 不断手再次撕出（复用临时窗，仍保持穿透与 Z 序排除）。
    let step_redetach = rig
        .host
        .update_drag(
            Point2D::new(850.0, 300.0),
            WorkspaceDragModifiers::default(),
            48,
        )
        .expect("redetach");
    let temp2 = match step_redetach.action {
        LiveTabDragAction::DetachedToNewLiveWindow { new_window_id, .. } => new_window_id,
        other => panic!("expected DetachedToNewLiveWindow on redetach, got {other:?}"),
    };
    assert!(rig.host.is_window_click_through(temp2));
    let _ = rig.flush_commands();

    // 4. 移至他窗 W2 右缘：未满 80ms 不应提前分屏；满 80ms 后实时分屏。
    let _ = rig
        .host
        .update_drag(
            Point2D::new(1650.0, 300.0),
            WorkspaceDragModifiers::default(),
            100,
        )
        .expect("enter win2 right edge t=100");
    assert!(
        !workspace_has_content(
            rig.host.window_shell(win2).unwrap().workspace(),
            ContentId::new(102)
        ),
        "must not dock before 80ms dwell elapsed"
    );
    let _ = rig.flush_commands();

    let preview_step = rig
        .host
        .update_drag(
            Point2D::new(1650.0, 300.0),
            WorkspaceDragModifiers::default(),
            190,
        )
        .expect("dwell >= 80ms triggers content hover preview");
    assert!(preview_step.should_dim_dragged_window());
    assert!(
        !workspace_has_content(
            rig.host.window_shell(win2).unwrap().workspace(),
            ContentId::new(102)
        ),
        "content-area hover preview must not prematurely mutate win2"
    );
    assert!(
        rig.host
            .window_shell(win2)
            .unwrap()
            .active_docking_preview_spec()
            .is_some(),
        "win2 must display L2 docking preview after 80ms dwell"
    );
    assert!(rig.host.is_window_visible(temp2));
    assert!((rig.host.window_visual_opacity(temp2) - 0.65).abs() < 1e-3);
    let _ = rig.flush_commands();

    // 5. 拖出 12dp 滞回带（移到 W2 右侧外部自由空间 x=1740）：清除预览并幂等复原临时窗透明度 1.0。
    let exit_step = rig
        .host
        .update_drag(
            Point2D::new(1740.0, 300.0),
            WorkspaceDragModifiers::default(),
            220,
        )
        .expect("exit 12dp hysteresis band");
    assert!(!exit_step.should_dim_dragged_window());
    assert!(
        rig.host
            .window_shell(win2)
            .unwrap()
            .active_docking_preview_spec()
            .is_none(),
        "exiting 12dp hysteresis must clear L2 docking preview on win2"
    );
    assert!(
        rig.host.is_window_visible(temp2)
            && (rig.host.window_visual_opacity(temp2) - 1.0).abs() < 1e-3,
        "exiting 12dp hysteresis must restore ephemeral window opacity to 1.0"
    );
    let _ = rig.flush_commands();

    // 6. 拖入 W2 标签栏 0ms 吸回并松手落定。
    let _ = rig
        .host
        .update_drag(
            Point2D::new(1080.0, 16.0),
            WorkspaceDragModifiers::default(),
            240,
        )
        .expect("reattach to win2 tab strip");
    assert!(workspace_has_content(
        rig.host.window_shell(win2).unwrap().workspace(),
        ContentId::new(102)
    ));
    let _ = rig.flush_commands();

    let _committed = rig.host.commit_drag().expect("commit cross-window dock");
    rig.set_capture_owner(None);
    let _ = rig.flush_commands();
    let _ = rig.host.flush_deferred_recycles();
    let _ = rig.flush_commands();

    assert!(workspace_has_content(
        rig.host.window_shell(win2).unwrap().workspace(),
        ContentId::new(102)
    ));
    assert_eq!(
        rig.sim.lock().unwrap().sw_hide_capture_trap_hits,
        0,
        "SW_HIDE capture trap must never fire"
    );
    rig.assert_zero_stealth_or_click_through_leaks();
}

#[test]
fn l1_ephemeral_window_commit_in_place_clears_click_through_and_activates() {
    let win1 = WorkspaceWindowId::new(1);
    let (ws1, _s1, s2) = make_two_tab_workspace(1, 101, 102);

    let mut rig = L1DragRig::new(
        ws1,
        LayoutRect::new(0.0, 0.0, 800.0, 600.0),
        DragPolicy::default(),
        None,
    );
    rig.host
        .begin_tab_drag(win1, s2, Point2D::new(220.0, 16.0), false, 0)
        .expect("begin tab drag");
    rig.set_capture_owner(Some(win1));

    let step_tear = rig
        .host
        .update_drag(
            Point2D::new(920.0, 320.0),
            WorkspaceDragModifiers::default(),
            16,
        )
        .expect("tear out to free space");
    let temp_id = match step_tear.action {
        LiveTabDragAction::DetachedToNewLiveWindow { new_window_id, .. } => new_window_id,
        other => panic!("expected DetachedToNewLiveWindow, got {other:?}"),
    };
    let _ = rig.flush_commands();
    let temp_plat = rig.host.platform_window_id(temp_id).expect("temp plat id");
    assert!(rig.host.is_window_click_through(temp_id));
    assert_eq!(rig.coord.window_click_through(temp_plat), Some(true));

    // 松手原地落定：必须发出 SetTargetClickThrough(false) 并清除穿透后激活。
    let committed = rig.host.commit_drag().expect("commit in place");
    assert!(matches!(
        committed.action,
        LiveTabDragAction::CommittedInPlace {
            active_window_id,
            ..
        } if active_window_id == temp_id
    ));
    rig.set_capture_owner(None);
    let cmds = rig.flush_commands();
    assert!(
        cmds.iter().any(|c| matches!(
            c,
            WindowCommand::SetTargetClickThrough {
                target,
                click_through: false
            } if *target == temp_plat
        )),
        "CommittedInPlace must emit SetTargetClickThrough(false) for promoted ephemeral window"
    );
    assert!(
        cmds.iter().any(|c| matches!(
            c,
            WindowCommand::ActivateTargetWindow { target } if *target == temp_plat
        )),
        "CommittedInPlace must activate promoted window"
    );
    rig.assert_zero_stealth_or_click_through_leaks();
}

#[test]
fn l1_single_tab_window_tentative_dock_uses_visual_stealth_never_sw_hide() {
    let win1 = WorkspaceWindowId::new(1);
    let win2 = WorkspaceWindowId::new(2);
    let (ws1, _s1) = make_single_tab_workspace(1, 101);
    let (ws2, s2) = make_single_tab_workspace(2, 201);

    let policy = DragPolicy {
        live_dock_dwell_ms: 0,
        ..DragPolicy::default()
    };
    let mut rig = L1DragRig::new(ws1, LayoutRect::new(0.0, 0.0, 800.0, 600.0), policy, None);
    let (win2_plat, _win2_hwnd) =
        rig.add_window(win2, ws2, LayoutRect::new(900.0, 0.0, 800.0, 600.0));

    // 独立单标签窗 W2 持有鼠标捕获起拖。
    rig.host
        .begin_tab_drag(win2, s2, Point2D::new(1020.0, 16.0), false, 0)
        .expect("begin single tab window drag");
    rig.set_capture_owner(Some(win2));

    // 先越过脱离阈值进入单标签整窗拖动（StartedSingleTabWindowMove），再拖入 W1 右缘试停。
    let _ = rig
        .host
        .update_drag(
            Point2D::new(860.0, 300.0),
            WorkspaceDragModifiers::default(),
            8,
        )
        .expect("start single tab window move");
    let _ = rig.flush_commands();

    // 1. 拖入 W1 内容区右缘悬停预览：W2 进入保捕获半透明（alpha = 0.65），绝不触发 SW_HIDE 陷阱。
    let _ = rig
        .host
        .update_drag(
            Point2D::new(720.0, 300.0),
            WorkspaceDragModifiers::default(),
            12,
        )
        .expect("single tab window content hover preview");
    let cmds_preview = rig.flush_commands();
    assert!(
        cmds_preview.iter().any(|c| matches!(
            c,
            WindowCommand::SetTargetVisualOpacity {
                target,
                opacity,
            } if *target == win2_plat && (*opacity - 0.65).abs() < 1e-3
        )),
        "capture source W2 must dim to 0.65 during content-area hover preview"
    );
    assert_eq!(rig.sim.lock().unwrap().sw_hide_capture_trap_hits, 0);

    // 2. 拖入 W1 标签栏 0ms 实时合入：W2 必须走保捕获视觉隐身，绝不触发 SW_HIDE 陷阱。
    let _ = rig
        .host
        .update_drag(
            Point2D::new(180.0, 16.0),
            WorkspaceDragModifiers::default(),
            16,
        )
        .expect("single tab window live tab-bar reattach");
    let cmds_dock = rig.flush_commands();
    assert!(
        cmds_dock.iter().any(|c| matches!(
            c,
            WindowCommand::SetTargetVisualStealth {
                target,
                stealth: true
            } if *target == win2_plat
        )),
        "capture source W2 must enter visual stealth on live tab-bar reattach"
    );
    assert!(
        !cmds_dock.iter().any(|c| matches!(
            c,
            WindowCommand::SetTargetVisible {
                target,
                visible: false
            } if *target == win2_plat
        )),
        "capture source W2 must NEVER receive SetTargetVisible(false) / SW_HIDE"
    );
    assert_eq!(rig.coord.window_visual_stealth(win2_plat), Some(true));
    assert_eq!(rig.coord.window_visible(win2_plat), Some(true));
    assert_eq!(rig.sim.lock().unwrap().sw_hide_capture_trap_hits, 0);
    assert!(rig.take_sw_hide_trap_and_tick_watchdog(20).is_none());

    // 拖出至 W1 右侧外部 x=840：W2 瞬时退出隐身复显且捕获存活。
    let _ = rig
        .host
        .update_drag(
            Point2D::new(840.0, 300.0),
            WorkspaceDragModifiers::default(),
            32,
        )
        .expect("detach out of W1 tab strip");
    let cmds_exit = rig.flush_commands();
    assert!(
        cmds_exit.iter().any(|c| matches!(
            c,
            WindowCommand::SetTargetVisualStealth {
                target,
                stealth: false
            } if *target == win2_plat
        )),
        "exiting 12dp hysteresis must restore W2 from visual stealth"
    );
    assert!(!rig.host.is_window_visual_stealth(win2));
    assert_eq!(rig.coord.window_visual_stealth(win2_plat), Some(false));

    // 再次拖入 W1 标签栏并松手合并，验证 W2 安全延迟回收且零陷阱触发。
    let _ = rig
        .host
        .update_drag(
            Point2D::new(180.0, 16.0),
            WorkspaceDragModifiers::default(),
            48,
        )
        .expect("re-enter win1 tab strip");
    let _ = rig.flush_commands();
    let _ = rig.host.commit_drag().expect("commit single tab merge");
    rig.set_capture_owner(None);
    let _ = rig.flush_commands();
    let recycled = rig.host.flush_deferred_recycles();
    assert!(recycled.contains(&win2));
    let _ = rig.flush_commands();

    assert!(workspace_has_content(
        rig.host.window_shell(win1).unwrap().workspace(),
        ContentId::new(201)
    ));
    assert_eq!(rig.sim.lock().unwrap().sw_hide_capture_trap_hits, 0);
    rig.assert_zero_stealth_or_click_through_leaks();
}

#[test]
fn l1_whole_window_dock_visual_stealth_and_sw_hide_trap_counterproof() {
    let win1 = WorkspaceWindowId::new(1);
    let win2 = WorkspaceWindowId::new(2);
    let (ws1, _s1) = make_single_tab_workspace(1, 101);
    let (ws2, _s2) = make_single_tab_workspace(2, 201);

    let policy = DragPolicy {
        live_dock_dwell_ms: 0,
        ..DragPolicy::default()
    };
    let mut rig = L1DragRig::new(ws1, LayoutRect::new(0.0, 0.0, 800.0, 600.0), policy, None);
    let (win2_plat, _win2_hwnd) =
        rig.add_window(win2, ws2, LayoutRect::new(900.0, 0.0, 800.0, 600.0));

    // 整窗标题栏拖拽 W2 实时合入 W1 标签栏：正常走保捕获视觉隐身，陷阱 0 触发。
    let _ = rig
        .host
        .begin_titlebar_drag(win2, Point2D::new(1100.0, 16.0), 0)
        .expect("begin whole window drag");
    rig.set_capture_owner(Some(win2));

    let _ = rig
        .host
        .update_drag(
            Point2D::new(180.0, 16.0),
            WorkspaceDragModifiers::default(),
            16,
        )
        .expect("whole window live tab-bar reattach");
    let _ = rig.flush_commands();
    assert!(rig.host.is_window_visual_stealth(win2));
    assert_eq!(rig.sim.lock().unwrap().sw_hide_capture_trap_hits, 0);

    // 陷阱反证：模拟错误下发 SetTargetVisible(false) 给持有 SetCapture 的 W2，
    // 仿真 OS 必须触发 Focused(false)+CaptureLost 并由看门狗强制原子回滚！
    rig.apply_cmd_to_sim_and_coord(&WindowCommand::SetTargetVisible {
        target: win2_plat,
        visible: false,
    });
    assert_eq!(rig.sim.lock().unwrap().sw_hide_capture_trap_hits, 1);
    let verdict = rig
        .take_sw_hide_trap_and_tick_watchdog(32)
        .expect("SW_HIDE trap must fire watchdog verdict");
    assert_eq!(
        verdict,
        WatchdogVerdict::CancelAndRollback(DragCancelReason::CaptureLost)
    );
    let _ = rig.flush_commands();
    assert!(!workspace_has_content(
        rig.host.window_shell(win1).unwrap().workspace(),
        ContentId::new(201)
    ));
    assert!(!rig.host.is_window_visual_stealth(win2));
}

#[test]
fn l1_mixed_dpi_100_150_200_physical_screen_px_probe_alignment() {
    // 构造 100%（主屏 0..1920x1080）+ 150%（副屏 1920..3840x1080）+ 200%（三屏 3840..5760x1080）混合 DPI 拓扑。
    let monitors = [
        MonitorWorkArea {
            monitor_bounds: ScreenRect::new(0, 0, 1920, 1080),
            work_area: ScreenRect::new(0, 0, 1920, 1040),
            scale_factor: 1.0,
            is_primary: true,
        },
        MonitorWorkArea {
            monitor_bounds: ScreenRect::new(1920, 0, 1920, 1080),
            work_area: ScreenRect::new(1920, 0, 1920, 1040),
            scale_factor: 1.5,
            is_primary: false,
        },
        MonitorWorkArea {
            monitor_bounds: ScreenRect::new(3840, 0, 1920, 1080),
            work_area: ScreenRect::new(3840, 0, 1920, 1040),
            scale_factor: 2.0,
            is_primary: false,
        },
    ];
    let converter = DragDpiConverter::from_monitors(&monitors);

    // 逻辑坐标：主屏 [0, 1920), 150% 副屏 [1920, 3200), 200% 三屏 [3200, 4160)。
    let win1 = WorkspaceWindowId::new(1);
    let win2 = WorkspaceWindowId::new(2);
    let win3 = WorkspaceWindowId::new(3);
    let (ws1, _s1, s2) = make_two_tab_workspace(1, 101, 102);
    let (ws2, _s3) = make_single_tab_workspace(2, 201);
    let (ws3, _s4) = make_single_tab_workspace(3, 301);

    let policy = DragPolicy {
        live_dock_dwell_ms: 0,
        ..DragPolicy::default()
    };
    let mut rig = L1DragRig::new(
        ws1,
        LayoutRect::new(100.0, 100.0, 800.0, 600.0),
        policy,
        Some(&monitors),
    );
    rig.add_window(win2, ws2, LayoutRect::new(2000.0, 100.0, 800.0, 600.0));
    rig.add_window(win3, ws3, LayoutRect::new(3300.0, 100.0, 700.0, 500.0));

    rig.host
        .begin_tab_drag(win1, s2, Point2D::new(300.0, 116.0), false, 0)
        .expect("begin drag on 100% primary");
    rig.set_capture_owner(Some(win1));

    // 先在主屏自由空间越过 36dp 阈值撕出阶段 1 临时活窗，再跨屏拖入 150% / 200% 副屏。
    let _ = rig
        .host
        .update_drag(
            Point2D::new(1200.0, 400.0),
            WorkspaceDragModifiers::default(),
            8,
        )
        .expect("tear out on primary monitor");
    let _ = rig.flush_commands();

    // 1. 经 DragDpiConverter 自动换算跨入 150% 副屏 W2 右缘（逻辑 2740, 400 -> 物理 1920 + 820*1.5 = 3150, 600）。
    let dp_150 = Point2D::new(2740.0, 400.0);
    let px_150_pt = converter.logical_dp_to_screen_px(dp_150);
    let expected_px_150 = (px_150_pt.x.round() as i32, px_150_pt.y.round() as i32);
    assert_eq!(expected_px_150, (3150, 600));

    let _ = rig
        .host
        .update_drag(dp_150, WorkspaceDragModifiers::default(), 16)
        .expect("drag into 150% monitor");
    let _ = rig.flush_commands();
    let last_px_150 = *rig
        .sim
        .lock()
        .unwrap()
        .probe_points_px
        .last()
        .expect("probe must be invoked");
    assert_eq!(
        last_px_150, expected_px_150,
        "PlatformDragProbe must receive exact physical screen_px on 150% monitor"
    );
    assert!(
        rig.host
            .window_shell(win2)
            .unwrap()
            .active_docking_preview_spec()
            .is_some(),
        "150% monitor W2 must display L2 docking preview on content edge hover"
    );

    // 2. 经 update_drag_with_screen_px 显式物理坐标跨入 200% 三屏 W3 右缘（逻辑 3940, 350 -> 物理 3840 + 740*2 = 5320, 700）。
    let dp_200 = Point2D::new(3940.0, 350.0);
    let px_200_pt = converter.logical_dp_to_screen_px(dp_200);
    let expected_px_200 = (px_200_pt.x.round() as i32, px_200_pt.y.round() as i32);
    assert_eq!(expected_px_200, (5320, 700));

    let _ = rig
        .host
        .update_drag_with_screen_px(
            dp_200,
            expected_px_200,
            WorkspaceDragModifiers::default(),
            32,
        )
        .expect("drag into 200% monitor with explicit screen_px");
    let _ = rig.flush_commands();
    let last_px_200 = *rig
        .sim
        .lock()
        .unwrap()
        .probe_points_px
        .last()
        .expect("probe must be invoked");
    assert_eq!(
        last_px_200, expected_px_200,
        "PlatformDragProbe must receive exact physical screen_px on 200% monitor"
    );
    assert!(
        rig.host
            .window_shell(win3)
            .unwrap()
            .active_docking_preview_spec()
            .is_some(),
        "200% monitor W3 must display L2 docking preview on content edge hover"
    );

    let _ = rig.host.cancel_drag(DragCancelReason::EscapeKey);
    rig.set_capture_owner(None);
    let _ = rig.flush_commands();
    let _ = rig.host.flush_deferred_recycles();
    let _ = rig.flush_commands();
    rig.assert_zero_stealth_or_click_through_leaks();
}

#[test]
fn l1_external_occlusion_and_abort_paths_rollback_with_zero_stealth_or_click_through_leak() {
    let win1 = WorkspaceWindowId::new(1);
    let win2 = WorkspaceWindowId::new(2);
    let (ws1, _s1) = make_single_tab_workspace(1, 101);
    let (ws2, _s2) = make_single_tab_workspace(2, 201);

    let policy = DragPolicy {
        live_dock_dwell_ms: 0,
        ..DragPolicy::default()
    };
    let mut rig = L1DragRig::new(ws1, LayoutRect::new(0.0, 0.0, 800.0, 600.0), policy, None);
    rig.add_window(win2, ws2, LayoutRect::new(900.0, 0.0, 800.0, 600.0));
    // 在 W1 左半区（0..350）叠加第三方外部进程窗口，验证绝不穿透。
    rig.add_external_window(0x00DE_AD01, ScreenRect::new(0, 0, 350, 600));

    let undo_before = rig
        .host
        .window_shell(win1)
        .unwrap()
        .workspace()
        .undo_stack()
        .undo_len();

    // 场景 A：第三方外部窗遮挡不穿透，并验证右缘试停 → 外部窗遮挡回滚。
    let _ = rig
        .host
        .begin_titlebar_drag(win2, Point2D::new(1100.0, 16.0), 0)
        .expect("begin whole window drag");
    rig.set_capture_owner(Some(win2));

    let _ = rig
        .host
        .update_drag(
            Point2D::new(500.0, 16.0),
            WorkspaceDragModifiers::default(),
            16,
        )
        .expect("live reattach to unoccluded tab bar");
    let _ = rig.flush_commands();
    assert!(workspace_has_content(
        rig.host.window_shell(win1).unwrap().workspace(),
        ContentId::new(201)
    ));
    assert!(rig.host.is_window_visual_stealth(win2));

    // 移入第三方外部窗区域 (150, 300)：不穿透且原子回滚、退出隐身。
    let _ = rig
        .host
        .update_drag(
            Point2D::new(150.0, 300.0),
            WorkspaceDragModifiers::default(),
            32,
        )
        .expect("occluded by external window");
    let _ = rig.flush_commands();
    assert!(!workspace_has_content(
        rig.host.window_shell(win1).unwrap().workspace(),
        ContentId::new(201)
    ));
    assert!(!rig.host.is_window_visual_stealth(win2));

    // 场景 B：依次验证 Esc / 右键 / 外部进程 Alt+Tab 失焦 / 真实外部 CaptureLost 均原子回滚且零残留。
    let abort_cases: [(&str, WatchdogTickInput, DragCancelReason); 4] = [
        (
            "escape",
            {
                let mut i = WatchdogTickInput::healthy(64);
                i.escape_pressed = true;
                i
            },
            DragCancelReason::EscapeKey,
        ),
        (
            "right_click",
            {
                let mut i = WatchdogTickInput::healthy(128);
                i.right_button_clicked = true;
                i
            },
            DragCancelReason::RightButtonCancel,
        ),
        (
            "external_alt_tab",
            {
                let mut i = WatchdogTickInput::healthy(192);
                i.focus_switch = FocusSwitchTarget::ExternalProcess;
                i.left_button_physically_down = false;
                i
            },
            DragCancelReason::AltTabExternalCancel,
        ),
        (
            "capture_lost",
            {
                let mut i = WatchdogTickInput::healthy(256);
                i.capture_lost = true;
                i
            },
            DragCancelReason::CaptureLost,
        ),
    ];

    for (idx, (label, input, expected_reason)) in abort_cases.into_iter().enumerate() {
        let base_t = (idx as u64) * 100 + 400;
        if idx > 0 {
            let _ = rig
                .host
                .begin_titlebar_drag(win2, Point2D::new(1100.0, 16.0), base_t)
                .expect("re-begin whole window drag");
            rig.set_capture_owner(Some(win2));
        }
        let _ = rig
            .host
            .update_drag(
                Point2D::new(500.0, 16.0),
                WorkspaceDragModifiers::default(),
                base_t + 16,
            )
            .expect("live tab-bar reattach before abort");
        let _ = rig.flush_commands();
        assert!(
            rig.host.is_window_visual_stealth(win2),
            "case {label}: W2 must be in visual stealth before abort"
        );

        let verdict = rig.host.tick_watchdog(input);
        assert_eq!(
            verdict,
            WatchdogVerdict::CancelAndRollback(expected_reason),
            "case {label}: unexpected watchdog verdict"
        );
        rig.set_capture_owner(None);
        let _ = rig.flush_commands();
        let _ = rig.host.flush_deferred_recycles();
        let _ = rig.flush_commands();

        assert!(
            !workspace_has_content(
                rig.host.window_shell(win1).unwrap().workspace(),
                ContentId::new(201)
            ),
            "case {label}: win1 must rollback to baseline"
        );
        assert_eq!(
            rig.host
                .window_shell(win1)
                .unwrap()
                .workspace()
                .undo_stack()
                .undo_len(),
            undo_before,
            "case {label}: abort must not pollute undo stack"
        );
        rig.assert_zero_stealth_or_click_through_leaks();
    }

    assert_eq!(rig.sim.lock().unwrap().sw_hide_capture_trap_hits, 0);
}
