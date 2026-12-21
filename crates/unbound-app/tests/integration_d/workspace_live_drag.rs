//! L2 无头多窗与真实指针坐标流集成测试：验证单一权威无预览实时停靠（Issue #1448 / #1450）、
//! 修饰键与防抖停靠、整窗无预览实时停靠回靠、
//! `16ms` 异常中断看门狗全部 8 类回滚、`Alt+Tab` 双分流、降噪抑制与 `reduced_motion` 策略同步。

use std::cell::RefCell;

use unbound_abi::{Dim, NodeFlags, RawNodeDesc};
use unbound_anim::MotionPolicy;
use unbound_app::{
    AppContext, AppEvent, AppRuntime, Application, DEFAULT_WATCHDOG_INTERVAL_MS, DragCancelReason,
    EventOutcome, FocusSwitchTarget, MultiWindowCoordinator, TitleBarDragAction, ViewBuilder,
    WatchdogTickInput, WatchdogVerdict, WorkspaceContentRenderContext, WorkspaceDelegate,
    WorkspaceDragCoordinator, WorkspaceDragModifiers, WorkspaceShellConfig, WorkspaceTabMeta,
    WorkspaceWindowDescriptor, WorkspaceWindowShell,
    workspace_shell::{WorkspaceShellDragBridgeMode, WorkspaceShellDragCommand},
};
use unbound_input::{CursorKind, PointerButton};
use unbound_math::{Rect, Vec2};
use unbound_platform::{WindowConfig, WindowId as PlatformWindowId};
use unbound_workspace::{
    ActiveDragKind, ContentId, DockCandidate, DragPolicy, LayoutNode, LayoutRect, LiveTabDragPhase,
    LiveTabDragStartParams, NodeId as WorkspaceNodeId, Point2D, SlotId, SnapshotLayoutMetrics,
    SplitDirection, WindowId as WorkspaceWindowId, Workspace, WorkspacePolicy,
};

struct TestDelegate;

impl WorkspaceDelegate for TestDelegate {
    fn tab_meta(&self, content_id: ContentId) -> WorkspaceTabMeta {
        WorkspaceTabMeta::new(format!("Doc {}", content_id.raw()))
    }

    fn render_content(
        &mut self,
        _content_id: ContentId,
        ctx: &WorkspaceContentRenderContext,
        ui: &mut ViewBuilder<'_>,
    ) {
        let mut desc = RawNodeDesc::container()
            .width(Dim::percent(100.0))
            .height(Dim::percent(100.0))
            .flags(NodeFlags::CLIP);
        desc.min_width = Dim::px(0.0);
        desc.min_height = Dim::px(0.0);
        ui.container(ctx.mount_key ^ 0x1, desc, |_| {});
    }
}

struct ShellHostApp {
    shell: RefCell<WorkspaceWindowShell>,
    delegate: RefCell<TestDelegate>,
}

impl ShellHostApp {
    fn new(workspace: Workspace) -> Self {
        Self {
            shell: RefCell::new(WorkspaceWindowShell::new(
                workspace,
                WorkspaceShellConfig::default(),
            )),
            delegate: RefCell::new(TestDelegate),
        }
    }
}

impl Application for ShellHostApp {
    type State = ();

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {}

    fn reduce(
        &mut self,
        _state: &mut Self::State,
        event: AppEvent,
        ctx: &mut AppContext,
    ) -> EventOutcome {
        let mut shell = self.shell.borrow_mut();
        let mut delegate = self.delegate.borrow_mut();
        shell
            .handle_event(&event, ctx, &mut *delegate)
            .into_event_outcome()
    }

    fn view(&mut self, _state: &Self::State, ui: &mut ViewBuilder<'_>) {
        let mut shell = self.shell.borrow_mut();
        let mut delegate = self.delegate.borrow_mut();
        shell.render(ui, &mut *delegate);
    }
}

struct EmptyDummyApp;

impl Application for EmptyDummyApp {
    type State = ();

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {}

    fn reduce(
        &mut self,
        _state: &mut Self::State,
        _event: AppEvent,
        _ctx: &mut AppContext,
    ) -> EventOutcome {
        EventOutcome::default()
    }

    fn view(&mut self, _state: &Self::State, _ui: &mut ViewBuilder<'_>) {}
}

fn make_workspace(win_id: u64, is_main: bool, contents: &[u64]) -> (Workspace, Vec<SlotId>) {
    let mut ws = Workspace::new(
        WorkspaceWindowId::new(win_id),
        is_main,
        ContentId::new(contents[0]),
        WorkspacePolicy::default(),
    );
    let gid = ws.focused_group_id();
    let first_slot = ws.root().find_group(gid).expect("root group").slots[0].id;
    let mut slots = vec![first_slot];
    for &cid in &contents[1..] {
        let sid = ws
            .add_tab(gid, ContentId::new(cid), false)
            .expect("add tab");
        slots.push(sid);
    }
    (ws, slots)
}

#[test]
fn real_pointer_flow_three_stage_tab_drag_and_multi_window_ghost_routing() {
    let (ws_main, main_slots) = make_workspace(1, true, &[10, 20, 30]);
    let (ws_sec, _) = make_workspace(2, false, &[40, 50]);

    let mut rt = AppRuntime::new(ShellHostApp::new(ws_main), Vec2::new(1000.0, 600.0));
    rt.frame(0.0);

    // 经真实指针坐标流按下第 1 张标签并跨过起拖位移阈值。
    let fused_layout = rt
        .app()
        .shell
        .borrow()
        .last_fused_layout()
        .expect("fused title bar layout")
        .clone();
    let tab0_center = fused_layout.tab_strip.tab_rects[0].center();
    rt.pointer_move(tab0_center);
    rt.pointer_down(tab0_center, PointerButton::Left);
    let after_threshold = Vec2::new(tab0_center.x + 12.0, tab0_center.y + 4.0);
    rt.pointer_move(after_threshold);
    rt.frame(1.0 / 60.0);

    let active_shell_drag = rt
        .app()
        .shell
        .borrow()
        .active_tab_drag()
        .expect("real pointer flow must start shell tab drag");
    assert!(active_shell_drag.dragging);
    assert_eq!(active_shell_drag.slot_id, main_slots[0]);
    assert!(rt.app().shell.borrow().is_hover_preview_suppressed());

    // 启动框架唯一实时停靠拖拽协调器。
    let main_bounds = LayoutRect::new(0.0, 0.0, 1000.0, 600.0);
    let sec_bounds = LayoutRect::new(1100.0, 0.0, 800.0, 600.0);
    let main_desc = rt
        .app()
        .shell
        .borrow()
        .window_snapshot_descriptor(main_bounds);
    let sec_desc = WorkspaceWindowDescriptor::new(
        WorkspaceWindowId::new(2),
        false,
        sec_bounds,
        ws_sec,
        SnapshotLayoutMetrics::default(),
    );

    let mut coord = WorkspaceDragCoordinator::new();
    coord.set_monitor_bounds(vec![Rect::new(0.0, 0.0, 2560.0, 1440.0)]);
    let policy = DragPolicy {
        live_dock_dwell_ms: 80,
        ..DragPolicy::default()
    };

    let stage1 = coord
        .begin_live_tab_drag(
            vec![main_desc.into_live_entry(), sec_desc.into_live_entry()],
            LiveTabDragStartParams {
                source_window: WorkspaceWindowId::new(1),
                slot_id: main_slots[0],
                press_cursor: Point2D::new(f64::from(tab0_center.x), f64::from(tab0_center.y)),
                duplicate_requested: false,
                is_singleton: false,
                next_window_id: 3,
            },
            policy,
            0,
            1.0,
        )
        .expect("begin live tab drag");

    // 阶段 1：起始同组重排阶段，降噪抑制生效。
    assert!(matches!(
        stage1,
        LiveTabDragPhase::AttachedInTabStrip { .. }
    ));
    assert!(coord.is_hover_preview_suppressed());

    // 阶段 2A：拖入主窗右侧边缘并停留 >= 80ms -> 同窗真工作区实时分屏。
    let _ = coord
        .update_live_tab_drag_at(
            Point2D::new(920.0, 300.0),
            WorkspaceDragModifiers::default(),
            16,
        )
        .expect("tear out");
    let _ = coord
        .update_live_tab_drag_at(
            Point2D::new(920.0, 300.0),
            WorkspaceDragModifiers::default(),
            32,
        )
        .expect("enter same-window edge dwell");
    let stage2_same = coord
        .update_live_tab_drag_at(
            Point2D::new(920.0, 300.0),
            WorkspaceDragModifiers::default(),
            140,
        )
        .expect("same-window live dock");
    assert!(matches!(
        stage2_same.phase,
        Some(LiveTabDragPhase::DetachedLiveWindow {
            hover_indicator: Some(ref ind),
            ..
        }) if ind.target_window_id == WorkspaceWindowId::new(1)
    ));
    let frozen_at_dock = coord
        .frozen_baseline_snapshot()
        .expect("frozen snapshot")
        .clone();

    // 同热区内微移不改冻结基准快照。
    let _ = coord
        .update_live_tab_drag_at(
            Point2D::new(922.0, 305.0),
            WorkspaceDragModifiers::default(),
            140,
        )
        .expect("same-zone move");
    assert_eq!(
        coord.frozen_baseline_snapshot().expect("frozen snapshot"),
        &frozen_at_dock,
        "frozen baseline hit snapshot must never mutate during live docking"
    );

    // 阶段 2B：拖入副窗右侧边缘并停留 >= 80ms -> 跨窗实时停靠进副窗。
    let _ = coord
        .update_live_tab_drag_at(
            Point2D::new(1840.0, 300.0),
            WorkspaceDragModifiers::default(),
            160,
        )
        .expect("enter cross-window edge");
    let stage2_cross = coord
        .update_live_tab_drag_at(
            Point2D::new(1840.0, 300.0),
            WorkspaceDragModifiers::default(),
            260,
        )
        .expect("cross-window live dock");
    assert!(matches!(
        stage2_cross.phase,
        Some(LiveTabDragPhase::DetachedLiveWindow {
            hover_indicator: Some(ref ind),
            ..
        }) if ind.target_window_id == WorkspaceWindowId::new(2)
    ));

    // 阶段 3：移至窗口外自由空间 -> 实时撕出独立浮窗。
    let primary_cfg = WindowConfig::default();
    let mut mw = MultiWindowCoordinator::new(
        primary_cfg.clone(),
        |_: PlatformWindowId, _: &WindowConfig| EmptyDummyApp,
    );
    let main_plat_id = PlatformWindowId(1);
    mw.register_headless_window(main_plat_id, primary_cfg);

    let stage3 = coord
        .update_live_tab_drag_at(
            Point2D::new(2100.0, 300.0),
            WorkspaceDragModifiers::default(),
            300,
        )
        .expect("stage 3 live tear out");
    assert!(matches!(
        stage3.phase,
        Some(LiveTabDragPhase::DetachedLiveWindow {
            hover_indicator: None,
            ..
        })
    ));
    let mut win_map = rustc_hash::FxHashMap::default();
    win_map.insert(WorkspaceWindowId::new(1), main_plat_id);
    let _ =
        coord.sync_live_tab_drag_step_to_multi_window(&stage3, &mut mw, &mut win_map, |_, _| {
            WindowConfig::default()
        });

    // 松手提交：保留 3 个窗口并释放降噪抑制。
    let committed = coord.commit_live_tab_drag().expect("commit live drag");
    assert!(matches!(
        committed.action,
        unbound_workspace::LiveTabDragAction::CommittedInPlace { .. }
    ));
    assert_eq!(coord.last_live_windows().map(<[_]>::len), Some(3));
    assert!(!coord.is_hover_preview_suppressed());

    // 真实指针松手同步清理外壳拖拽状态与降噪抑制。
    rt.pointer_up(after_threshold, PointerButton::Left);
    rt.frame(1.0 / 60.0);
    assert!(!rt.app().shell.borrow().is_hover_preview_suppressed());
}

#[test]
fn ctrl_copy_singleton_alt_nest_and_live_dock_commit() {
    let (mut ws, top_slots) = make_workspace(1, true, &[1, 2]);
    let root_gid = ws.focused_group_id();
    let (_nested_slot, inner_gid) = ws
        .create_nested_workbench(
            root_gid,
            vec![ContentId::new(100), ContentId::new(101)],
            Some("Editor".to_owned()),
        )
        .expect("create nested workbench");
    let _ = ws
        .split_group(inner_gid, SplitDirection::Right, ContentId::new(102))
        .expect("split inner");

    let desc = WorkspaceWindowDescriptor::new(
        WorkspaceWindowId::new(1),
        true,
        LayoutRect::new(0.0, 0.0, 1000.0, 600.0),
        ws,
        SnapshotLayoutMetrics::default(),
    );
    let policy = DragPolicy {
        live_dock_dwell_ms: 0,
        ..DragPolicy::default()
    };

    // 1. 普通标签按住 Ctrl + 边缘停靠：实时进入 Docked 状态，Alt 切换为嵌套停靠。
    let mut coord = WorkspaceDragCoordinator::new();
    let _ = coord
        .begin_live_tab_drag(
            vec![desc.clone().into_live_entry()],
            LiveTabDragStartParams {
                source_window: WorkspaceWindowId::new(1),
                slot_id: top_slots[0],
                press_cursor: Point2D::new(80.0, 18.0),
                duplicate_requested: true,
                is_singleton: false,
                next_window_id: 2,
            },
            policy.clone(),
            0,
            1.0,
        )
        .expect("begin copy live drag");
    let _ = coord
        .update_live_tab_drag_at(
            Point2D::new(920.0, 300.0),
            WorkspaceDragModifiers {
                ctrl: true,
                alt: false,
                shift: false,
            },
            16,
        )
        .expect("tear out copy");
    let step_copy = coord
        .update_live_tab_drag_at(
            Point2D::new(920.0, 300.0),
            WorkspaceDragModifiers {
                ctrl: true,
                alt: false,
                shift: false,
            },
            32,
        )
        .expect("copy dock");
    assert!(matches!(
        step_copy.phase,
        Some(LiveTabDragPhase::DetachedLiveWindow {
            hover_indicator: Some(_),
            ..
        })
    ));

    let step_alt = coord
        .update_live_tab_drag_at(
            Point2D::new(340.0, 300.0),
            WorkspaceDragModifiers {
                ctrl: false,
                alt: true,
                shift: false,
            },
            32,
        )
        .expect("alt nest dock");
    assert!(
        matches!(step_alt.phase, Some(LiveTabDragPhase::DetachedLiveWindow { hover_indicator: Some(ref ind), .. }) if ind.is_nest)
    );
    let _ = coord.commit_live_tab_drag();

    // 2. 单例标签按住 Ctrl：禁止复制，退化为移动并保持叶标签总数不变。
    let initial_leaves = desc.workspace.total_leaf_tab_count();
    let _ = coord
        .begin_live_tab_drag(
            vec![desc.into_live_entry()],
            LiveTabDragStartParams {
                source_window: WorkspaceWindowId::new(1),
                slot_id: top_slots[0],
                press_cursor: Point2D::new(80.0, 18.0),
                duplicate_requested: true,
                is_singleton: true,
                next_window_id: 2,
            },
            policy,
            100,
            1.0,
        )
        .expect("singleton live drag");
    let _ = coord
        .update_live_tab_drag_at(
            Point2D::new(920.0, 300.0),
            WorkspaceDragModifiers {
                ctrl: true,
                alt: false,
                shift: false,
            },
            116,
        )
        .expect("singleton tear out");
    let _ = coord
        .update_live_tab_drag_at(
            Point2D::new(920.0, 300.0),
            WorkspaceDragModifiers {
                ctrl: true,
                alt: false,
                shift: false,
            },
            132,
        )
        .expect("singleton dock");
    let _ = coord.commit_live_tab_drag();
    let final_ws = &coord.last_live_windows().expect("last windows")[0].workspace;
    assert_eq!(
        final_ws.total_leaf_tab_count(),
        initial_leaves,
        "singleton tab must never be duplicated even when Ctrl is held"
    );
}

#[test]
fn whole_window_live_dock_dwell_and_single_vs_multi_packaging() {
    let (ws_main, _) = make_workspace(1, true, &[1, 2]);
    let (ws_sec_single, _) = make_workspace(2, false, &[77]);
    let (mut ws_sec_multi, _) = make_workspace(3, false, &[88, 89]);
    let g = ws_sec_multi.focused_group_id();
    let _ = ws_sec_multi
        .split_group(g, SplitDirection::Down, ContentId::new(90))
        .expect("split secondary");

    let mut shell_single =
        WorkspaceWindowShell::new(ws_main.clone(), WorkspaceShellConfig::default());
    assert_eq!(
        shell_single.title_bar_drag_action(),
        TitleBarDragAction::OsNativeMove
    );
    shell_single.set_live_window_count(2);
    assert_eq!(
        shell_single.title_bar_drag_action(),
        TitleBarDragAction::LiveWholeWindowDock
    );

    let main_desc = WorkspaceWindowDescriptor::new(
        WorkspaceWindowId::new(1),
        true,
        LayoutRect::new(0.0, 0.0, 1000.0, 600.0),
        ws_main,
        SnapshotLayoutMetrics::default(),
    );
    let sec_single_desc = WorkspaceWindowDescriptor::new(
        WorkspaceWindowId::new(2),
        false,
        LayoutRect::new(1100.0, 0.0, 600.0, 500.0),
        ws_sec_single,
        SnapshotLayoutMetrics::default(),
    );
    let sec_multi_desc = WorkspaceWindowDescriptor::new(
        WorkspaceWindowId::new(3),
        false,
        LayoutRect::new(1100.0, 0.0, 600.0, 500.0),
        ws_sec_multi,
        SnapshotLayoutMetrics::default(),
    );

    let mut coord = WorkspaceDragCoordinator::new();
    let policy = DragPolicy {
        live_dock_dwell_ms: 80,
        ..DragPolicy::default()
    };

    // 快速路过主窗（< 80ms）松手：保持独立浮窗重定位，不误合并。
    let _ = coord
        .begin_live_whole_window_drag(
            vec![
                main_desc.clone().into_live_entry(),
                sec_single_desc.clone().into_live_entry(),
            ],
            WorkspaceWindowId::new(2),
            Point2D::new(1200.0, 16.0),
            10,
            policy.clone(),
            0,
            1.0,
        )
        .expect("begin whole window pass-through");
    let pass = coord
        .update_live_tab_drag_at(
            Point2D::new(400.0, 300.0),
            WorkspaceDragModifiers::default(),
            30,
        )
        .expect("pass-through step");
    assert!(matches!(
        pass.phase,
        Some(LiveTabDragPhase::DetachedLiveWindow {
            hover_indicator: None,
            ..
        })
    ));
    let _ = coord.commit_live_tab_drag();
    assert_eq!(coord.last_live_windows().map(<[_]>::len), Some(2));

    // 悬停主窗右侧边缘满 80ms：实时停靠合并并隐藏源副窗，单 Tab 拆包进入主窗。
    let _ = coord
        .begin_live_whole_window_drag(
            vec![
                main_desc.clone().into_live_entry(),
                sec_single_desc.into_live_entry(),
            ],
            WorkspaceWindowId::new(2),
            Point2D::new(1200.0, 16.0),
            10,
            policy.clone(),
            1000,
            1.0,
        )
        .expect("begin whole window single dock");
    let _ = coord
        .update_live_tab_drag_at(
            Point2D::new(920.0, 300.0),
            WorkspaceDragModifiers::default(),
            1016,
        )
        .expect("enter edge");
    let docked = coord
        .update_live_tab_drag_at(
            Point2D::new(920.0, 300.0),
            WorkspaceDragModifiers::default(),
            1120,
        )
        .expect("dock single secondary");
    assert!(matches!(
        docked.phase,
        Some(LiveTabDragPhase::DetachedLiveWindow {
            hover_indicator: Some(ref ind),
            ..
        }) if ind.target_window_id == WorkspaceWindowId::new(1)
    ));
    let _ = coord.commit_live_tab_drag();
    let final_single = coord.last_live_windows().expect("single dock windows");
    let main_after_single = final_single
        .iter()
        .find(|w| w.window_id == WorkspaceWindowId::new(1))
        .expect("main window");
    assert_eq!(main_after_single.workspace.total_leaf_tab_count(), 3);

    // 多 Tab/分屏副窗整窗实时停靠回靠：自动打包为 Nested 工作台保留子结构。
    let _ = coord
        .begin_live_whole_window_drag(
            vec![
                main_desc.into_live_entry(),
                sec_multi_desc.into_live_entry(),
            ],
            WorkspaceWindowId::new(3),
            Point2D::new(1200.0, 16.0),
            10,
            policy,
            2000,
            1.0,
        )
        .expect("begin whole window multi dock");
    let _ = coord
        .update_live_tab_drag_at(
            Point2D::new(920.0, 300.0),
            WorkspaceDragModifiers::default(),
            2016,
        )
        .expect("enter edge multi");
    let docked_multi = coord
        .update_live_tab_drag_at(
            Point2D::new(920.0, 300.0),
            WorkspaceDragModifiers::default(),
            2120,
        )
        .expect("dock multi secondary");
    assert!(matches!(
        docked_multi.phase,
        Some(LiveTabDragPhase::DetachedLiveWindow {
            hover_indicator: Some(ref ind),
            ..
        }) if ind.target_window_id == WorkspaceWindowId::new(1)
    ));
    let _ = coord.commit_live_tab_drag();
    let final_multi = coord.last_live_windows().expect("multi dock windows");
    let main_after_multi = final_multi
        .iter()
        .find(|w| w.window_id == WorkspaceWindowId::new(1))
        .expect("main window");
    assert_eq!(main_after_multi.workspace.total_leaf_tab_count(), 5);
    assert!(matches!(
        main_after_multi.workspace.root(),
        LayoutNode::Split(_)
    ));
}

#[test]
fn watchdog_16ms_verifies_all_eight_abort_classes_and_alt_tab_split() {
    let (ws_main, main_slots) = make_workspace(1, true, &[10, 20]);
    let (ws_sec, _) = make_workspace(2, false, &[30]);
    let main_desc = WorkspaceWindowDescriptor::new(
        WorkspaceWindowId::new(1),
        true,
        LayoutRect::new(0.0, 0.0, 1000.0, 600.0),
        ws_main,
        SnapshotLayoutMetrics::default(),
    );
    let sec_desc = WorkspaceWindowDescriptor::new(
        WorkspaceWindowId::new(2),
        false,
        LayoutRect::new(1100.0, 0.0, 800.0, 600.0),
        ws_sec,
        SnapshotLayoutMetrics::default(),
    );

    let mut coord = WorkspaceDragCoordinator::new();
    assert_eq!(coord.watchdog().interval_ms(), DEFAULT_WATCHDOG_INTERVAL_MS);

    let start_tab = |c: &mut WorkspaceDragCoordinator, now_ms: u64| {
        let _ = c
            .begin_live_tab_drag(
                vec![
                    main_desc.clone().into_live_entry(),
                    sec_desc.clone().into_live_entry(),
                ],
                LiveTabDragStartParams {
                    source_window: WorkspaceWindowId::new(1),
                    slot_id: main_slots[0],
                    press_cursor: Point2D::new(80.0, 18.0),
                    duplicate_requested: false,
                    is_singleton: false,
                    next_window_id: 3,
                },
                DragPolicy::default(),
                now_ms,
                1.0,
            )
            .expect("start live tab drag");
        let _ = c
            .update_live_tab_drag_at(
                Point2D::new(1400.0, 300.0),
                WorkspaceDragModifiers::default(),
                now_ms + 100,
            )
            .expect("hover target window");
    };

    // 1. Esc 取消。
    start_tab(&mut coord, 0);
    let mut t1 = WatchdogTickInput::healthy(8);
    t1.escape_pressed = true;
    assert_eq!(
        coord.tick_watchdog(t1),
        WatchdogVerdict::CancelAndRollback(DragCancelReason::EscapeKey)
    );
    assert_eq!(coord.active_drag_kind(), ActiveDragKind::None);

    // 2. 左键拖动中点击右键取消。
    start_tab(&mut coord, 100);
    let mut t2 = WatchdogTickInput::healthy(108);
    t2.right_button_clicked = true;
    assert_eq!(
        coord.tick_watchdog(t2),
        WatchdogVerdict::CancelAndRollback(DragCancelReason::RightButtonCancel)
    );

    // 3. WM_CAPTURECHANGED 失去捕获取消。
    start_tab(&mut coord, 200);
    let mut t3 = WatchdogTickInput::healthy(208);
    t3.capture_lost = true;
    assert_eq!(
        coord.tick_watchdog(t3),
        WatchdogVerdict::CancelAndRollback(DragCancelReason::CaptureLost)
    );

    // 4. 16ms 轮询检测到物理左键已松手（补漏）。
    start_tab(&mut coord, 300);
    let mut t4_early = WatchdogTickInput::healthy(310);
    t4_early.left_button_physically_down = false;
    assert_eq!(coord.tick_watchdog(t4_early), WatchdogVerdict::KeepAlive);
    let mut t4_poll = WatchdogTickInput::healthy(316);
    t4_poll.left_button_physically_down = false;
    assert_eq!(
        coord.tick_watchdog(t4_poll),
        WatchdogVerdict::CancelAndRollback(DragCancelReason::PhysicalButtonReleased)
    );

    // 5. 目标副窗中途关闭取消。
    start_tab(&mut coord, 400);
    let mut t5 = WatchdogTickInput::healthy(408);
    t5.closed_window = Some(WorkspaceWindowId::new(2));
    assert_eq!(
        coord.tick_watchdog(t5),
        WatchdogVerdict::CancelAndRollback(DragCancelReason::TargetWindowClosed(
            WorkspaceWindowId::new(2)
        ))
    );

    // 6A. 锁屏取消。
    start_tab(&mut coord, 500);
    let mut t6a = WatchdogTickInput::healthy(508);
    t6a.screen_locked = true;
    assert_eq!(
        coord.tick_watchdog(t6a),
        WatchdogVerdict::CancelAndRollback(DragCancelReason::ScreenLocked)
    );

    // 6B. DPI 突变取消。
    start_tab(&mut coord, 600);
    let mut t6b = WatchdogTickInput::healthy(608);
    t6b.dpi_scale = Some(1.5);
    assert_eq!(
        coord.tick_watchdog(t6b),
        WatchdogVerdict::CancelAndRollback(DragCancelReason::DpiChanged {
            previous: 1.0,
            current: 1.5
        })
    );

    // 7. SplitResizeDrag 失焦立即回滚。
    coord
        .begin_split_resize(
            WorkspaceWindowId::new(1),
            WorkspaceNodeId::new(5),
            0,
            vec![0.5, 0.5],
            700,
            1.0,
        )
        .expect("begin split resize");
    coord.update_split_resize(vec![0.7, 0.3]);
    let mut t7 = WatchdogTickInput::healthy(704);
    t7.focus_switch = FocusSwitchTarget::AppWindow(WorkspaceWindowId::new(2));
    assert_eq!(
        coord.tick_watchdog(t7),
        WatchdogVerdict::CancelAndRollback(DragCancelReason::SplitResizeFocusLost)
    );
    assert!(coord.split_resize_preview_weights().is_none());

    // 8. Alt+Tab 双分流：
    // 8A. TabDrag 切至本应用其他窗口保持存活；切至第三方外部程序后松手安全取消回滚。
    start_tab(&mut coord, 800);
    let mut t8_app = WatchdogTickInput::healthy(816);
    t8_app.focus_switch = FocusSwitchTarget::AppWindow(WorkspaceWindowId::new(2));
    assert_eq!(coord.tick_watchdog(t8_app), WatchdogVerdict::KeepAlive);

    let mut t8_ext = WatchdogTickInput::healthy(832);
    t8_ext.focus_switch = FocusSwitchTarget::ExternalProcess;
    assert_eq!(coord.tick_watchdog(t8_ext), WatchdogVerdict::KeepAlive);
    assert!(coord.watchdog().is_external_focus_tainted());
    // 即使直接松手提交也强制取消回滚。
    assert!(coord.commit_live_tab_drag().is_none());
    assert_eq!(
        coord.last_cancel_reason(),
        Some(DragCancelReason::AltTabExternalCancel)
    );

    // 8B. DataDrag 切至第三方程序绝不标记污染，保持存活支持跨程序投递。
    coord
        .begin_data_drag(Some(WorkspaceWindowId::new(1)), false, 900, 1.0)
        .expect("begin data drag");
    let mut t8_data = WatchdogTickInput::healthy(916);
    t8_data.focus_switch = FocusSwitchTarget::ExternalProcess;
    assert_eq!(coord.tick_watchdog(t8_data), WatchdogVerdict::KeepAlive);
    assert!(!coord.watchdog().is_external_focus_tainted());
    assert!(coord.end_data_drag());
}

#[test]
fn preview_less_live_dock_immediate_topology_and_cancel_rollback() {
    let (ws, slots) = make_workspace(1, true, &[10, 20]);
    let desc = WorkspaceWindowDescriptor::new(
        WorkspaceWindowId::new(1),
        true,
        LayoutRect::new(0.0, 0.0, 1000.0, 600.0),
        ws,
        SnapshotLayoutMetrics::default(),
    );

    let mut coord = WorkspaceDragCoordinator::new();
    coord.set_motion_policy(MotionPolicy::reduced());
    let _ = coord
        .begin_live_tab_drag(
            vec![desc.into_live_entry()],
            LiveTabDragStartParams {
                source_window: WorkspaceWindowId::new(1),
                slot_id: slots[0],
                press_cursor: Point2D::new(80.0, 18.0),
                duplicate_requested: false,
                is_singleton: false,
                next_window_id: 2,
            },
            DragPolicy {
                live_dock_dwell_ms: 0,
                ..DragPolicy::default()
            },
            0,
            1.0,
        )
        .expect("begin live drag");
    let _ = coord
        .update_live_tab_drag_at(
            Point2D::new(920.0, 300.0),
            WorkspaceDragModifiers::default(),
            16,
        )
        .expect("tear out");
    let step = coord
        .update_live_tab_drag_at(
            Point2D::new(920.0, 300.0),
            WorkspaceDragModifiers::default(),
            32,
        )
        .expect("live dock split");
    assert!(matches!(
        step.phase,
        Some(LiveTabDragPhase::DetachedLiveWindow {
            hover_indicator: Some(_),
            ..
        })
    ));
    // 混合停靠下内容区悬停预览不提前改树，仅点亮预览与被拖窗半透明；取消后零脏树无损回滚。
    assert!(!step.live_dock_applied);
    assert!(step.should_dim_dragged_window());
    let live_ws = &coord
        .live_tab_drag_session()
        .expect("active session")
        .window(WorkspaceWindowId::new(1))
        .expect("win 1")
        .workspace;
    assert!(matches!(live_ws.root(), LayoutNode::TabGroup(_)));

    // 取消时完整回滚到起拖前单组拓扑。
    let _ = coord.cancel_live_tab_drag(DragCancelReason::EscapeKey);
    let rolled_back_ws = &coord.last_live_windows().expect("rolled back")[0].workspace;
    assert!(matches!(rolled_back_ws.root(), LayoutNode::TabGroup(_)));
    assert_eq!(rolled_back_ws.total_leaf_tab_count(), 2);
}

#[test]
fn regression_589_detach_no_activate_targeted_follow_and_single_drag_reuse() {
    use rustc_hash::FxHashMap;
    use unbound_platform::{FloatingWindowCapabilities, PlatformApp, WindowPosition, WindowRole};
    use unbound_workspace::{
        DragPolicy, LiveTabDragAction, LiveTabDragSession, LiveTabDragStartParams, LiveWindowEntry,
    };

    let (ws_main, main_slots) = make_workspace(1, true, &[10, 20, 30]);
    let main_entry = LiveWindowEntry::new(
        WorkspaceWindowId::new(1),
        true,
        LayoutRect::new(100.0, 100.0, 900.0, 600.0),
        ws_main,
        SnapshotLayoutMetrics::default(),
    );

    let mut session = LiveTabDragSession::begin(
        vec![main_entry],
        LiveTabDragStartParams {
            source_window: WorkspaceWindowId::new(1),
            slot_id: main_slots[1],
            press_cursor: Point2D::new(420.0, 118.0),
            duplicate_requested: false,
            is_singleton: false,
            next_window_id: 200,
        },
        DragPolicy::default(),
    )
    .expect("begin live tab drag");

    let mut coord = WorkspaceDragCoordinator::new();
    let main_cfg = WindowConfig {
        title: "Main".to_owned(),
        width: 900,
        height: 600,
        position: WindowPosition::Physical { x: 100, y: 100 },
        ..WindowConfig::default()
    };
    let mut mw =
        MultiWindowCoordinator::new(main_cfg.clone(), |_: PlatformWindowId, _: &WindowConfig| {
            EmptyDummyApp
        });
    mw.set_headless_capabilities(FloatingWindowCapabilities::win32_full());
    let main_plat_id = PlatformWindowId(1);
    mw.register_headless_window(main_plat_id, main_cfg);
    assert_eq!(mw.focused_window_id(), Some(main_plat_id));

    let mut window_map: FxHashMap<WorkspaceWindowId, PlatformWindowId> = FxHashMap::default();
    window_map.insert(WorkspaceWindowId::new(1), main_plat_id);

    // 1. Detach tab out of strip -> queues Standard no_activate window without stealing focus.
    let detach_1 = session
        .update(Point2D::new(420.0, 260.0), false, false)
        .expect("detach 1");
    let detached_ws_id = match &detach_1.action {
        LiveTabDragAction::DetachedToNewLiveWindow { new_window_id, .. } => *new_window_id,
        other => panic!("expected DetachedToNewLiveWindow, got {other:?}"),
    };
    let token = coord
        .sync_live_tab_drag_to_multi_window(
            &detach_1.action,
            &mut mw,
            &mut window_map,
            |ws_id, bounds| WindowConfig {
                title: format!("Detached {}", ws_id.raw()),
                width: bounds.width.round() as u32,
                height: bounds.height.round() as u32,
                ..WindowConfig::default()
            },
        )
        .expect("initial detach must allocate launch token");
    let queued = mw.take_window_request().expect("queued detached window");
    assert_eq!(queued.launch_token, Some(token));
    assert_eq!(queued.role, WindowRole::Standard);
    assert!(queued.floating_policy.no_activate);
    assert!(queued.ghost_purpose.is_none());
    assert!(queued.initial_position.is_some());

    let temp_plat_id = PlatformWindowId(2);
    mw.register_headless_window(temp_plat_id, queued);
    window_map.insert(detached_ws_id, temp_plat_id);
    assert_eq!(
        mw.focused_window_id(),
        Some(main_plat_id),
        "no_activate detached window must not steal focus from source window"
    );

    // 2. Move detached window -> targeted outer position sync follows cursor.
    let moved = session
        .update(Point2D::new(560.0, 320.0), false, false)
        .expect("move live window");
    let _ = coord.sync_live_tab_drag_to_multi_window(
        &moved.action,
        &mut mw,
        &mut window_map,
        |_, _| WindowConfig::default(),
    );
    let syncs = mw.take_pending_floating_syncs();
    assert!(
        syncs
            .iter()
            .any(|(id, sync)| *id == temp_plat_id && sync.outer_rect.is_some()),
        "moving detached live window must enqueue targeted outer rect sync"
    );

    // 3. Reattach back into main tab bar -> temporarily hides temp window for reuse.
    let reattach = session
        .update(Point2D::new(420.0, 118.0), false, false)
        .expect("reattach to strip");
    assert!(matches!(
        reattach.action,
        LiveTabDragAction::ReattachedToTabStrip { .. }
    ));
    let _ = coord.sync_live_tab_drag_to_multi_window(
        &reattach.action,
        &mut mw,
        &mut window_map,
        |_, _| WindowConfig::default(),
    );
    assert_eq!(coord.hidden_temp_window_id(), Some(temp_plat_id));
    assert_eq!(mw.window_visible(temp_plat_id), Some(false));

    // 4. Detach again within same drag -> reuses hidden temp window without queuing a new one.
    let detach_2 = session
        .update(Point2D::new(500.0, 280.0), false, false)
        .expect("detach 2");
    let token_2 = coord.sync_live_tab_drag_to_multi_window(
        &detach_2.action,
        &mut mw,
        &mut window_map,
        |_, _| WindowConfig::default(),
    );
    assert!(
        token_2.is_none(),
        "second detach in same drag must reuse hidden temporary window"
    );
    assert!(mw.take_window_request().is_none());
    assert!(coord.hidden_temp_window_id().is_none());
    assert_eq!(mw.window_visible(temp_plat_id), Some(true));

    // 5. WindowCommand routing via AppRuntime -> MultiWindowCoordinator::route_window_commands.
    let main_rt = &mut mw.registry_mut().get_mut(main_plat_id).unwrap().runtime;
    main_rt.set_target_window_outer_position(temp_plat_id, 640, 220);
    main_rt.set_target_window_visible(temp_plat_id, false);
    main_rt.activate_target_window(temp_plat_id);
    let _ = mw.route_window_commands(main_plat_id);
    assert_eq!(
        mw.outer_bounds(temp_plat_id).map(|r| (r.x, r.y)),
        Some((640, 220))
    );
    assert_eq!(mw.window_visible(temp_plat_id), Some(true));
    assert_eq!(mw.take_pending_window_activations(), vec![temp_plat_id]);
}

#[test]
fn regression_589_tab_item_node_real_rect_registration_and_query() {
    use unbound_widgets::{TabsDesc, tab_item_node};

    const TABS_KEY: u64 = 0x5890_0001;

    struct TabsHostApp;

    impl Application for TabsHostApp {
        type State = ();

        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {}

        fn reduce(
            &mut self,
            _state: &mut Self::State,
            _event: AppEvent,
            _ctx: &mut AppContext,
        ) -> EventOutcome {
            EventOutcome::default()
        }

        fn view(&mut self, _state: &Self::State, ui: &mut ViewBuilder<'_>) {
            let desc = TabsDesc::new(
                Rect::new(0.0, 0.0, 600.0, 36.0),
                &["Alpha", "Beta", "Gamma"],
            );
            ui.tabs(TABS_KEY, desc);
        }
    }

    let mut rt = AppRuntime::new(TabsHostApp, Vec2::new(800.0, 200.0));
    rt.frame(0.0);

    let r0 = rt
        .widget_rect(tab_item_node(TABS_KEY, 0))
        .expect("tab 0 rect must be registered");
    let r1 = rt
        .widget_rect(tab_item_node(TABS_KEY, 1))
        .expect("tab 1 rect must be registered");
    let r2 = rt
        .widget_rect(tab_item_node(TABS_KEY, 2))
        .expect("tab 2 rect must be registered");

    assert!(r0.size.x > 0.0 && r0.size.y > 0.0);
    assert!(r1.size.x > 0.0 && r1.size.y > 0.0);
    assert!(r2.size.x > 0.0 && r2.size.y > 0.0);
    assert!(r0.origin.x < r1.origin.x && r1.origin.x < r2.origin.x);
}

#[test]
fn regression_589_title_bar_smart_routing_and_maximized_4dp_restore() {
    use unbound_app::{
        MultiWindowTitleBarDragMode, compute_maximized_drag_restore, resolve_title_bar_drag_mode,
    };

    let (ws_main, _) = make_workspace(1, true, &[1, 2]);
    let shell = WorkspaceWindowShell::new(ws_main, WorkspaceShellConfig::default());

    assert_eq!(
        resolve_title_bar_drag_mode(1),
        MultiWindowTitleBarDragMode::OsNativeMove
    );
    assert!(
        !shell
            .title_bar_drag_mode_for_window_count(1)
            .uses_software_drag()
    );
    assert_eq!(
        shell.title_bar_drag_mode_for_window_count(2),
        MultiWindowTitleBarDragMode::WholeWindowDockDrag
    );
    assert!(
        shell
            .title_bar_drag_mode_for_window_count(2)
            .uses_software_drag()
    );

    let max_bounds = LayoutRect::new(0.0, 0.0, 1920.0, 1040.0);
    let normal_bounds = LayoutRect::new(200.0, 120.0, 960.0, 640.0);
    let press = Point2D::new(960.0, 18.0); // 50% across maximized title bar

    // Below 4dp threshold -> must not restore yet.
    assert!(compute_maximized_drag_restore(
        max_bounds,
        normal_bounds,
        press,
        Point2D::new(962.0, 20.0),
    )
    .is_none());

    // Crossing >= 4dp threshold -> restores normal size proportionally anchored to cursor X ratio (0.5).
    let restored =
        compute_maximized_drag_restore(max_bounds, normal_bounds, press, Point2D::new(960.0, 24.0))
            .expect("crossing 4dp threshold must restore maximized window");
    assert!((restored.restored_bounds.width - 960.0).abs() < 1e-3);
    assert!((restored.restored_bounds.height - 640.0).abs() < 1e-3);
    assert!((restored.grab_offset.x - 480.0).abs() < 1e-3);
    assert!((restored.restored_bounds.x - 480.0).abs() < 1e-3);
}

#[test]
fn regression_589_whole_window_live_drag_host_sync_commit_and_cancel() {
    use unbound_app::{
        MultiWindowWorkspaceHost, TitleBarDragAction, WorkspaceDelegate, WorkspaceTabMeta,
    };
    use unbound_platform::WindowPosition;
    use unbound_workspace::{
        ContentId, DragPolicy, LayoutNode, LayoutRect, Point2D, TabSlotKind,
        WindowId as WsWindowId, Workspace, WorkspacePolicy,
    };
    fn has_content(node: &LayoutNode, target: ContentId) -> bool {
        match node {
            LayoutNode::TabGroup(g) => g.slots.iter().any(|s| match &s.kind {
                TabSlotKind::Page(cid) => *cid == target,
                TabSlotKind::Nested(inner) => has_content(inner, target),
            }),
            LayoutNode::Split(sp) => sp.children.iter().any(|c| has_content(c, target)),
        }
    }

    struct DummyDelegate;
    impl WorkspaceDelegate for DummyDelegate {
        fn tab_meta(&self, content_id: ContentId) -> WorkspaceTabMeta {
            WorkspaceTabMeta::new(format!("Tab {}", content_id.raw()))
        }
        fn render_content(
            &mut self,
            _content_id: ContentId,
            _ctx: &unbound_app::WorkspaceContentRenderContext,
            _ui: &mut unbound_app::ViewBuilder<'_>,
        ) {
        }
    }

    let cfg_a = WindowConfig {
        title: "Window A".to_owned(),
        width: 500,
        height: 400,
        position: WindowPosition::Physical { x: 0, y: 0 },
        ..WindowConfig::default()
    };
    let cfg_b = WindowConfig {
        title: "Window B".to_owned(),
        width: 500,
        height: 400,
        position: WindowPosition::Physical { x: 600, y: 0 },
        ..WindowConfig::default()
    };
    let mut mw =
        MultiWindowCoordinator::new(cfg_a.clone(), |_: PlatformWindowId, _: &WindowConfig| {
            EmptyDummyApp
        });
    let plat_a = PlatformWindowId(1);
    let plat_b = PlatformWindowId(2);
    mw.register_headless_window(plat_a, cfg_a);
    mw.register_headless_window(plat_b, cfg_b);

    let win_a = WsWindowId::new(1);
    let win_b = WsWindowId::new(2);
    let ws_a = Workspace::new(win_a, true, ContentId::new(10), WorkspacePolicy::default());
    let ws_b = Workspace::new(win_b, false, ContentId::new(20), WorkspacePolicy::default());

    let policy = DragPolicy {
        live_dock_dwell_ms: 0,
        ..DragPolicy::default()
    };

    struct UnconstrainedProbe;
    impl unbound_platform::PlatformDragProbe for UnconstrainedProbe {
        fn current_process_elevation(&self) -> unbound_platform::ProcessElevationLevel {
            unbound_platform::ProcessElevationLevel::Standard
        }
        fn current_process_integrity(&self) -> unbound_platform::ProcessIntegrityLevel {
            unbound_platform::ProcessIntegrityLevel::Medium
        }
        fn probe_topmost_window_at_point(
            &self,
            _screen_x: i32,
            _screen_y: i32,
            _filter: &unbound_platform::ZOrderProbeFilter,
        ) -> unbound_platform::ZOrderHitTarget {
            unbound_platform::ZOrderHitTarget::Unsupported
        }
        fn probe_external_drag_feedback(
            &self,
            _cursor_screen: (i32, i32),
            _source_integrity: unbound_platform::ProcessIntegrityLevel,
            _negotiated_effect: unbound_platform::FileDragEffect,
            _filter: &unbound_platform::ZOrderProbeFilter,
        ) -> unbound_platform::ExternalDragFeedback {
            unbound_platform::ExternalDragFeedback {
                target_hwnd: None,
                target_process_id: None,
                target_process_name: None,
                target_integrity: unbound_platform::ProcessIntegrityLevel::Unknown,
                cursor_is_no_drop: false,
                negotiated_effect: unbound_platform::FileDragEffect::None,
                reject_reason: None,
            }
        }
        fn sample_elevated_drag_hover(
            &self,
            _filter: &unbound_platform::ZOrderProbeFilter,
        ) -> (bool, Option<isize>, (i32, i32)) {
            (false, None, (0, 0))
        }
    }

    let mut host = MultiWindowWorkspaceHost::new(
        win_a,
        ws_a,
        LayoutRect::new(0.0, 0.0, 500.0, 400.0),
        unbound_app::WorkspaceShellConfig::default(),
        DummyDelegate,
    )
    .with_drag_policy(policy)
    .with_drag_probe(std::sync::Arc::new(UnconstrainedProbe));
    host.bind_platform_window(win_a, plat_a, Some(0xA001));
    host.register_window(
        win_b,
        ws_b,
        LayoutRect::new(600.0, 0.0, 500.0, 400.0),
        false,
    );
    host.bind_platform_window(win_b, plat_b, Some(0xB002));

    // 1. 整窗标题栏拖动 win_b 移入 win_a 内容区右缘：展示 L2 悬停预览并半透明 win_b（alpha=0.65），不提前改树；取消后幂等复原。
    assert_eq!(
        host.begin_titlebar_drag(win_b, Point2D::new(700.0, 16.0), 0)
            .unwrap(),
        TitleBarDragAction::LiveWholeWindowDock
    );
    let preview_step = host
        .update_drag(
            Point2D::new(450.0, 200.0),
            WorkspaceDragModifiers::default(),
            16,
        )
        .expect("whole window content hover preview");
    assert!(preview_step.should_dim_dragged_window());
    assert!(!has_content(
        host.window_shell(win_a).unwrap().workspace().root(),
        ContentId::new(20)
    ));
    assert!(
        host.window_shell(win_a)
            .unwrap()
            .active_docking_preview_spec()
            .is_some()
    );
    assert!(host.is_window_visible(win_b));
    assert!((host.window_visual_opacity(win_b) - 0.65).abs() < 1e-3);
    let _ = host.sync_to_coordinator(&mut mw);

    let _ = host.cancel_drag(DragCancelReason::EscapeKey);
    assert!(!has_content(
        host.window_shell(win_a).unwrap().workspace().root(),
        ContentId::new(20)
    ));
    assert!(
        host.window_shell(win_a)
            .unwrap()
            .active_docking_preview_spec()
            .is_none()
    );
    assert!(host.is_window_visible(win_b));
    assert!((host.window_visual_opacity(win_b) - 1.0).abs() < 1e-3);
    let _ = host.sync_to_coordinator(&mut mw);

    // 2. 再次整窗拖动并松手提交：目标窗保留内容且 win_b 进入单窗围栏延迟回收队列。
    assert_eq!(
        host.begin_titlebar_drag(win_b, Point2D::new(700.0, 16.0), 32)
            .unwrap(),
        TitleBarDragAction::LiveWholeWindowDock
    );
    let _ = host.update_drag(
        Point2D::new(450.0, 200.0),
        WorkspaceDragModifiers::default(),
        48,
    );
    assert!(host.commit_drag().is_some());
    assert!(has_content(
        host.window_shell(win_a).unwrap().workspace().root(),
        ContentId::new(20)
    ));
    assert!(host.pending_deferred_recycles().contains(&win_b));
    assert_eq!(host.flush_deferred_recycles(), vec![win_b]);
    let _ = host.sync_to_coordinator(&mut mw);
}

#[test]
fn workspace_shell_standalone_live_tab_drag_zero_ghost_zero_hud_and_real_scale_factor() {
    use unbound_widgets::workspace_tab_card_node;

    let (ws, slots) = make_workspace(1, true, &[101, 102, 103]);
    let gid = ws.focused_group_id();
    let shell = WorkspaceWindowShell::new(ws, WorkspaceShellConfig::default());
    let coord = shell.drag_coordinator().clone();
    let app = ShellHostApp {
        shell: RefCell::new(shell),
        delegate: RefCell::new(TestDelegate),
    };
    // os_scale = 1.5 时物理尺寸 1500×900 对应逻辑视口 1000×600，确保 140dp 最小标签宽与左端搜索/滚动按钮下 3 张标签完整可见。
    let mut rt = AppRuntime::new(app, Vec2::new(1500.0, 900.0));
    rt.context_mut().os_scale = 1.5;
    rt.frame(0.0);

    // 命中第 0 个标签页并确认壳层已注入真实 scale_factor（非硬编码 1.0）。
    let group_key = rt.app().shell.borrow().group_node_key(gid);
    let tab0_key = workspace_tab_card_node(group_key, slots[0].raw());
    let tab0_rect = rt
        .router()
        .regions()
        .iter()
        .find(|r| r.node == tab0_key)
        .expect("tab 0 hit region")
        .bounds;
    let start = Vec2::new(
        tab0_rect.origin.x + tab0_rect.width() * 0.5,
        tab0_rect.origin.y + tab0_rect.height() * 0.5,
    );

    // 1. 按下并沿标签栏横向拖动：直通 LiveTabDragSession，零 HUD、零 TearOutPreview。
    rt.pointer_down(start, PointerButton::Left);
    rt.pointer_move(Vec2::new(start.x + 140.0, start.y));
    rt.frame(1.0 / 60.0);
    {
        let shell_ref = rt.app().shell.borrow();
        assert!((shell_ref.window_scale_factor() - 1.5).abs() < 1e-4);
        assert!(shell_ref.active_drag_hud().is_none());
    }
    {
        let c = coord.lock().unwrap();
        assert!(c.is_browser_live_tab_drag_active());
        assert!(c.ghost_directive().is_none());
    }

    // 2. 右键取消：LiveTabDragSession 原子回滚，零 HUD 残留。
    rt.pointer_down(Vec2::new(start.x + 140.0, start.y), PointerButton::Right);
    rt.frame(1.0 / 60.0);
    assert!(!coord.lock().unwrap().is_browser_live_tab_drag_active());
    assert_eq!(
        rt.app().shell.borrow().workspace().total_leaf_tab_count(),
        3
    );
    assert!(rt.app().shell.borrow().active_drag_hud().is_none());

    // 3. 拖出窗口外自由空间并松手：直通 LiveTabDragSession 拆出真实新窗口快照，零幽灵窗/零 HUD。
    rt.pointer_down(start, PointerButton::Left);
    let outside = Vec2::new(1240.0, 320.0);
    rt.pointer_move(outside);
    rt.frame(1.0 / 60.0);
    assert!(rt.app().shell.borrow().active_drag_hud().is_none());
    assert!(coord.lock().unwrap().ghost_directive().is_none());
    rt.pointer_up(outside, PointerButton::Left);
    rt.frame(1.0 / 60.0);

    let detached = rt.app().shell.borrow_mut().drain_detached_live_windows();
    assert_eq!(detached.len(), 1);
    assert_eq!(detached[0].workspace.total_leaf_tab_count(), 1);
    assert_eq!(
        rt.app().shell.borrow().workspace().total_leaf_tab_count(),
        2
    );
    assert!(rt.app().shell.borrow().active_drag_hud().is_none());
}

#[test]
fn workspace_shell_multi_window_host_bridge_emits_commands_and_syncs_workspace() {
    use rustc_hash::FxHashMap;
    use unbound_widgets::workspace_tab_card_node;
    use unbound_workspace::{DragPolicy, LiveTabDragStartParams};

    let (ws_a, slots_a) = make_workspace(1, true, &[201, 202]);
    let (ws_b, _) = make_workspace(2, false, &[203]);
    let gid_a = ws_a.focused_group_id();

    let mut shell_a = WorkspaceWindowShell::new(ws_a, WorkspaceShellConfig::default());
    shell_a.set_live_window_count(2);
    shell_a.set_drag_bridge_mode(WorkspaceShellDragBridgeMode::MultiWindowHostBridge);
    let mut shell_b = WorkspaceWindowShell::new(ws_b, WorkspaceShellConfig::default());
    shell_b.set_live_window_count(2);
    shell_b.set_drag_bridge_mode(WorkspaceShellDragBridgeMode::MultiWindowHostBridge);

    let app_a = ShellHostApp {
        shell: RefCell::new(shell_a),
        delegate: RefCell::new(TestDelegate),
    };
    // os_scale = 2.0 时物理尺寸 1600×1000 对应逻辑视口 800×500（与下方 bounds_a 一致），
    // 确保融合标签栏有足够空间同时容纳两个标签并命中 slots_a[0]。
    let mut rt_a = AppRuntime::new(app_a, Vec2::new(1600.0, 1000.0));
    rt_a.context_mut().os_scale = 2.0;
    rt_a.frame(0.0);

    let group_key = rt_a.app().shell.borrow().group_node_key(gid_a);
    let tab0_key = workspace_tab_card_node(group_key, slots_a[0].raw());
    let tab0_rect = rt_a
        .router()
        .regions()
        .iter()
        .find(|r| r.node == tab0_key)
        .expect("tab 0 hit region")
        .bounds;
    let start = Vec2::new(
        tab0_rect.origin.x + (tab0_rect.width() * 0.25).clamp(8.0, 20.0),
        tab0_rect.origin.y + tab0_rect.height() * 0.5,
    );

    // 壳层仅上抛 Begin / Update / Commit 指令，不直接自建幽灵窗或 HUD。
    rt_a.pointer_down(start, PointerButton::Left);
    rt_a.pointer_move(Vec2::new(start.x + 12.0, start.y + 4.0));
    rt_a.pointer_move(Vec2::new(1100.0, 22.0));
    rt_a.pointer_move(Vec2::new(1120.0, 22.0));
    rt_a.pointer_up(Vec2::new(1120.0, 22.0), PointerButton::Left);
    rt_a.frame(1.0 / 60.0);

    let cmds = rt_a.app().shell.borrow_mut().drain_drag_commands();
    assert!(cmds.len() >= 2);
    assert!(matches!(
        cmds[0],
        WorkspaceShellDragCommand::Begin {
            source_window,
            scale_factor,
            ..
        } if source_window == WorkspaceWindowId::new(1) && (scale_factor - 2.0).abs() < 1e-4
    ));
    assert!(matches!(
        cmds.last(),
        Some(WorkspaceShellDragCommand::Commit { source_window })
            if *source_window == WorkspaceWindowId::new(1)
    ));

    // 多窗宿主消费桥接指令：汇聚全量 LiveWindowEntry -> sync_live_tab_drag_step_to_multi_window -> 回写 Workspace。
    let bounds_a = LayoutRect::new(0.0, 0.0, 800.0, 500.0);
    let bounds_b = LayoutRect::new(900.0, 0.0, 800.0, 500.0);
    let mut mw = MultiWindowCoordinator::new(
        WindowConfig::default(),
        |_: PlatformWindowId, _: &WindowConfig| EmptyDummyApp,
    );
    let plat_a = PlatformWindowId(1);
    let plat_b = PlatformWindowId(2);
    mw.register_headless_window(plat_a, WindowConfig::default());
    mw.register_headless_window(plat_b, WindowConfig::default());

    let mut window_map: FxHashMap<WorkspaceWindowId, PlatformWindowId> = FxHashMap::default();
    window_map.insert(WorkspaceWindowId::new(1), plat_a);
    window_map.insert(WorkspaceWindowId::new(2), plat_b);

    let mut coord = WorkspaceDragCoordinator::new();
    for cmd in cmds {
        match cmd {
            WorkspaceShellDragCommand::Begin {
                source_window,
                slot_id,
                is_singleton,
                press_cursor_local,
                current_cursor_local,
                modifiers,
                now_ms,
                scale_factor,
                ..
            } => {
                let entry_a = rt_a
                    .app()
                    .shell
                    .borrow()
                    .build_live_window_entry(bounds_a, bounds_a, None);
                let entry_b = shell_b.build_live_window_entry(bounds_b, bounds_b, None);
                let _ = coord
                    .begin_live_tab_drag(
                        vec![entry_a, entry_b],
                        LiveTabDragStartParams {
                            source_window,
                            slot_id,
                            press_cursor: press_cursor_local,
                            duplicate_requested: modifiers.ctrl,
                            is_singleton,
                            next_window_id: 100,
                        },
                        DragPolicy::default(),
                        now_ms,
                        scale_factor,
                    )
                    .expect("host begin_live_tab_drag");
                if let Some(step) =
                    coord.update_live_tab_drag_at(current_cursor_local, modifiers, now_ms)
                {
                    let _ = coord.sync_live_tab_drag_step_to_multi_window(
                        &step,
                        &mut mw,
                        &mut window_map,
                        |_, _| WindowConfig::default(),
                    );
                }
            }
            WorkspaceShellDragCommand::Update {
                cursor_local,
                modifiers,
                now_ms,
                ..
            } => {
                if let Some(step) = coord.update_live_tab_drag_at(cursor_local, modifiers, now_ms) {
                    let _ = coord.sync_live_tab_drag_step_to_multi_window(
                        &step,
                        &mut mw,
                        &mut window_map,
                        |_, _| WindowConfig::default(),
                    );
                }
            }
            WorkspaceShellDragCommand::Commit { .. } => {
                if let Some((step, windows)) = coord.commit_live_tab_drag_with_windows() {
                    let _ = coord.sync_live_tab_drag_step_to_multi_window(
                        &step,
                        &mut mw,
                        &mut window_map,
                        |_, _| WindowConfig::default(),
                    );
                    for entry in windows {
                        if entry.window_id == WorkspaceWindowId::new(1) {
                            rt_a.app()
                                .shell
                                .borrow_mut()
                                .sync_workspace_from_live_drag(entry.workspace, false);
                        } else if entry.window_id == WorkspaceWindowId::new(2) {
                            shell_b.sync_workspace_from_live_drag(entry.workspace, false);
                        }
                    }
                }
            }
            WorkspaceShellDragCommand::Cancel { reason, .. } => {
                let _ = coord.cancel_live_tab_drag(reason);
            }
        }
    }

    assert!(mw.drag_proxy_ghost().is_none());
    assert!(rt_a.app().shell.borrow().active_drag_hud().is_none());
    assert!(shell_b.active_drag_hud().is_none());
    assert_eq!(
        rt_a.app().shell.borrow().workspace().total_leaf_tab_count(),
        1
    );
    assert_eq!(shell_b.workspace().total_leaf_tab_count(), 2);
}

#[test]
fn live_drag_content_center_splits_without_2px_insert_line_and_keeps_forbid_cursor() {
    let mut ws_a = Workspace::new(
        WorkspaceWindowId::new(1),
        true,
        ContentId::new(10),
        WorkspacePolicy::default(),
    );
    let ga = ws_a.focused_group_id();
    let s_a2 = ws_a
        .add_tab(ga, ContentId::new(20), false)
        .expect("add tab");

    let ws_b = Workspace::new(
        WorkspaceWindowId::new(2),
        false,
        ContentId::new(30),
        WorkspacePolicy::default(),
    );

    let mut shell_a = WorkspaceWindowShell::new(ws_a, WorkspaceShellConfig::default());
    let mut shell_b = WorkspaceWindowShell::new(ws_b, WorkspaceShellConfig::default());

    let entry_a = shell_a.build_live_window_entry(
        LayoutRect::new(0.0, 0.0, 800.0, 600.0),
        LayoutRect::new(0.0, 0.0, 800.0, 600.0),
        None,
    );
    let entry_b = shell_b.build_live_window_entry(
        LayoutRect::new(900.0, 0.0, 800.0, 600.0),
        LayoutRect::new(900.0, 0.0, 800.0, 600.0),
        None,
    );

    let mut coord = WorkspaceDragCoordinator::new();
    let _ = coord
        .begin_live_tab_drag(
            vec![entry_a, entry_b],
            LiveTabDragStartParams {
                source_window: WorkspaceWindowId::new(1),
                slot_id: s_a2,
                press_cursor: Point2D::new(220.0, 18.0),
                duplicate_requested: false,
                is_singleton: false,
                next_window_id: 100,
            },
            DragPolicy::default(),
            0,
            1.0,
        )
        .expect("begin live drag");

    // 1. 拆出并拖入目标窗 B 内容区正中心（80ms）：触发四向分屏而非中心合入。
    let _ = coord.update_live_tab_drag_at(
        Point2D::new(220.0, 140.0),
        WorkspaceDragModifiers::default(),
        0,
    );
    let _ = coord.update_live_tab_drag_at(
        Point2D::new(1300.0, 318.0),
        WorkspaceDragModifiers::default(),
        100,
    );
    let docked = coord
        .update_live_tab_drag_at(
            Point2D::new(1300.0, 318.0),
            WorkspaceDragModifiers::default(),
            180,
        )
        .expect("dock center split preview");
    assert!(!docked.live_dock_applied);
    assert!(docked.should_dim_dragged_window());
    assert!(matches!(
        coord.live_dock_indicator(),
        Some(ind) if matches!(ind.candidate, DockCandidate::EdgeSplit { .. })
    ));

    // 2. 同步至窗口壳层并验证禁止光标态正常传播、无任何 2px 插入线残留。
    let (_, windows) = coord
        .commit_live_tab_drag_with_windows()
        .expect("commit live drag");
    for entry in windows {
        if entry.window_id == WorkspaceWindowId::new(1) {
            shell_a.sync_workspace_from_live_drag(entry.workspace, true);
        } else if entry.window_id == WorkspaceWindowId::new(2) {
            shell_b.sync_workspace_from_live_drag(entry.workspace, false);
        }
    }
    assert!(matches!(shell_b.workspace().root(), LayoutNode::Split(_)));
    assert_eq!(shell_a.dock_cursor_override(), Some(CursorKind::NotAllowed));
    assert_eq!(shell_b.dock_cursor_override(), None);
}

#[cfg(feature = "offscreen-test")]
#[test]
fn spec_1875_offscreen_live_drag_content_center_quadrant_split_no_insert_line() {
    use std::collections::HashSet;
    use std::sync::{Arc, Mutex};
    use unbound_app::testing::VirtualDesktopHarness;
    use unbound_theme::Token;

    struct ColoredPaneDelegate;

    impl WorkspaceDelegate for ColoredPaneDelegate {
        fn tab_meta(&self, content_id: ContentId) -> WorkspaceTabMeta {
            let title = match content_id.raw() {
                20 => "Dragged Tab (Quadrant Split)",
                30 => "Target Workspace Pane",
                _ => "Workspace Doc",
            };
            WorkspaceTabMeta::new(title.to_owned())
        }

        fn render_content(
            &mut self,
            content_id: ContentId,
            ctx: &WorkspaceContentRenderContext,
            ui: &mut ViewBuilder<'_>,
        ) {
            let bg = match content_id.raw() {
                20 => Token::SURFACE_RAISED.raw(),
                30 => Token::SURFACE.raw(),
                _ => Token::HEADER_BG.raw(),
            };
            let accent = match content_id.raw() {
                20 => Token::ACCENT.raw(),
                30 => Token::SUCCESS.raw(),
                _ => Token::HEADER_BG.raw(),
            };
            let mut root = RawNodeDesc::container()
                .column()
                .width(Dim::percent(100.0))
                .height(Dim::percent(100.0))
                .fill(bg)
                .padding(unbound_abi::Edges::all(20.0))
                .flags(NodeFlags::CLIP);
            root.min_width = Dim::px(0.0);
            root.min_height = Dim::px(0.0);
            ui.container(ctx.mount_key ^ 0x1, root, |ui| {
                let card = RawNodeDesc::container()
                    .width(Dim::percent(100.0))
                    .height(Dim::px(44.0))
                    .fill(accent)
                    .radius(8.0);
                ui.container(ctx.mount_key ^ 0x2, card, |_| {});
            });
        }
    }

    struct OffscreenLiveSplitApp {
        shell: RefCell<WorkspaceWindowShell>,
        delegate: RefCell<ColoredPaneDelegate>,
    }

    impl Application for OffscreenLiveSplitApp {
        type State = ();
        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {}
        fn reduce(
            &mut self,
            _state: &mut Self::State,
            event: AppEvent,
            ctx: &mut AppContext,
        ) -> EventOutcome {
            let mut shell = self.shell.borrow_mut();
            let mut delegate = self.delegate.borrow_mut();
            shell
                .handle_event(&event, ctx, &mut *delegate)
                .into_event_outcome()
        }
        fn view(&mut self, _state: &Self::State, ui: &mut ViewBuilder<'_>) {
            let mut shell = self.shell.borrow_mut();
            let mut delegate = self.delegate.borrow_mut();
            shell.render(ui, &mut *delegate);
        }
    }

    let mut ws_a = Workspace::new(
        WorkspaceWindowId::new(1),
        true,
        ContentId::new(10),
        WorkspacePolicy::default(),
    );
    let g_a = ws_a.focused_group_id();
    let s_a2 = ws_a
        .add_tab(g_a, ContentId::new(20), true)
        .expect("add tab 20");
    let ws_b = Workspace::new(
        WorkspaceWindowId::new(2),
        false,
        ContentId::new(30),
        WorkspacePolicy::default(),
    );

    let shell_a = WorkspaceWindowShell::new(ws_a, WorkspaceShellConfig::default());
    let mut shell_b = WorkspaceWindowShell::new(ws_b, WorkspaceShellConfig::default());
    let entry_a = shell_a.build_live_window_entry(
        LayoutRect::new(0.0, 0.0, 960.0, 600.0),
        LayoutRect::new(0.0, 0.0, 960.0, 600.0),
        None,
    );
    let entry_b = shell_b.build_live_window_entry(
        LayoutRect::new(1000.0, 0.0, 960.0, 600.0),
        LayoutRect::new(1000.0, 0.0, 960.0, 600.0),
        None,
    );

    let mut coord = WorkspaceDragCoordinator::new();
    let _ = coord
        .begin_live_tab_drag(
            vec![entry_a, entry_b],
            LiveTabDragStartParams {
                source_window: WorkspaceWindowId::new(1),
                slot_id: s_a2,
                press_cursor: Point2D::new(220.0, 18.0),
                duplicate_requested: false,
                is_singleton: false,
                next_window_id: 100,
            },
            DragPolicy::default(),
            0,
            1.0,
        )
        .expect("begin live drag");

    let _ = coord.update_live_tab_drag_at(
        Point2D::new(220.0, 140.0),
        WorkspaceDragModifiers::default(),
        0,
    );
    // 拖入目标窗 B 内容区正中心（x=1480, y=318）：触发对角线四象限分屏（等距 Left 胜出）。
    let _ = coord.update_live_tab_drag_at(
        Point2D::new(1480.0, 318.0),
        WorkspaceDragModifiers::default(),
        100,
    );
    let docked = coord
        .update_live_tab_drag_at(
            Point2D::new(1480.0, 318.0),
            WorkspaceDragModifiers::default(),
            180,
        )
        .expect("dock center quadrant split preview");
    assert!(!docked.live_dock_applied);
    assert!(docked.should_dim_dragged_window());
    assert!(matches!(
        coord.live_dock_indicator(),
        Some(ind) if matches!(ind.candidate, DockCandidate::EdgeSplit { .. })
    ));

    let (_, windows) = coord
        .commit_live_tab_drag_with_windows()
        .expect("commit live drag");
    let ws_b_final = windows
        .into_iter()
        .find(|w| w.window_id == WorkspaceWindowId::new(2))
        .expect("target window B")
        .workspace;
    assert!(matches!(ws_b_final.root(), LayoutNode::Split(_)));
    shell_b.sync_workspace_from_live_drag(ws_b_final, false);

    let shared_shell = Arc::new(Mutex::new(Some(shell_b)));
    let shell_for_factory = Arc::clone(&shared_shell);
    let cfg = WindowConfig {
        title: "Spec1875LiveQuadrantSplit".to_owned(),
        width: 960,
        height: 600,
        ..WindowConfig::default()
    };
    let Ok(mut harness) = VirtualDesktopHarness::try_new_offscreen(
        cfg,
        move |_id: PlatformWindowId, _cfg: &WindowConfig| {
            let shell = shell_for_factory
                .lock()
                .expect("shell lock")
                .take()
                .unwrap_or_else(|| {
                    WorkspaceWindowShell::new(
                        Workspace::new(
                            WorkspaceWindowId::new(99),
                            false,
                            ContentId::new(99),
                            WorkspacePolicy::default(),
                        ),
                        WorkspaceShellConfig::default(),
                    )
                });
            OffscreenLiveSplitApp {
                shell: RefCell::new(shell),
                delegate: RefCell::new(ColoredPaneDelegate),
            }
        },
    ) else {
        return;
    };

    let win_id = harness.primary_window_id();
    harness.step_frame(1.0 / 60.0);
    harness.step_frame(1.0 / 60.0);

    let img = harness
        .render_window(win_id)
        .expect("offscreen live split window must render");
    assert!(img.width >= 900 && img.height >= 540);

    let bg = [img.rgba[0], img.rgba[1], img.rgba[2]];
    let mut unique_rgb: HashSet<[u8; 3]> = HashSet::new();
    let mut non_bg_pixels = 0usize;
    for px in img.rgba.chunks_exact(4) {
        if px[3] > 200 {
            unique_rgb.insert([px[0], px[1], px[2]]);
            let diff = u16::from(px[0].abs_diff(bg[0]))
                + u16::from(px[1].abs_diff(bg[1]))
                + u16::from(px[2].abs_diff(bg[2]));
            if diff >= 24 {
                non_bg_pixels += 1;
            }
        }
    }
    let total_pixels = (img.width as usize) * (img.height as usize);
    assert!(unique_rgb.len() >= 3);
    assert!(non_bg_pixels > total_pixels / 10);

    if let Ok(out_path) = std::env::var("UNBOUND_SPEC1875_VISUAL_PNG") {
        img.save_png(&out_path)
            .expect("save Spec 1875 visual evidence PNG");
    }
}

/// 递归检查布局树中是否包含指定 `ContentId`（覆盖普通页与嵌套工作台）。
fn spec_1970_tree_has_content(node: &LayoutNode, target: ContentId) -> bool {
    match node {
        LayoutNode::TabGroup(g) => g.slots.iter().any(|slot| match &slot.kind {
            unbound_workspace::TabSlotKind::Page(cid) => *cid == target,
            unbound_workspace::TabSlotKind::Nested(inner) => {
                spec_1970_tree_has_content(inner, target)
            }
        }),
        LayoutNode::Split(sp) => sp
            .children
            .iter()
            .any(|child| spec_1970_tree_has_content(child, target)),
    }
}

/// 递归检查布局树中是否存在嵌套工作台槽位。
fn spec_1970_tree_has_nested(node: &LayoutNode) -> bool {
    match node {
        LayoutNode::TabGroup(g) => g
            .slots
            .iter()
            .any(|slot| matches!(slot.kind, unbound_workspace::TabSlotKind::Nested(_))),
        LayoutNode::Split(sp) => sp.children.iter().any(spec_1970_tree_has_nested),
    }
}

/// 构造无头测试用无约束 Z 序探针（回退至窗口顶到底顺序）。
struct Spec1970UnconstrainedProbe;

impl unbound_platform::PlatformDragProbe for Spec1970UnconstrainedProbe {
    fn current_process_elevation(&self) -> unbound_platform::ProcessElevationLevel {
        unbound_platform::ProcessElevationLevel::Standard
    }

    fn current_process_integrity(&self) -> unbound_platform::ProcessIntegrityLevel {
        unbound_platform::ProcessIntegrityLevel::Medium
    }

    fn probe_topmost_window_at_point(
        &self,
        _screen_x: i32,
        _screen_y: i32,
        _filter: &unbound_platform::ZOrderProbeFilter,
    ) -> unbound_platform::ZOrderHitTarget {
        unbound_platform::ZOrderHitTarget::Unsupported
    }

    fn probe_external_drag_feedback(
        &self,
        _cursor_screen: (i32, i32),
        _source_integrity: unbound_platform::ProcessIntegrityLevel,
        _negotiated_effect: unbound_platform::FileDragEffect,
        _filter: &unbound_platform::ZOrderProbeFilter,
    ) -> unbound_platform::ExternalDragFeedback {
        unbound_platform::ExternalDragFeedback {
            target_hwnd: None,
            target_process_id: None,
            target_process_name: None,
            target_integrity: unbound_platform::ProcessIntegrityLevel::Unknown,
            cursor_is_no_drop: false,
            negotiated_effect: unbound_platform::FileDragEffect::None,
            reject_reason: None,
        }
    }

    fn sample_elevated_drag_hover(
        &self,
        _filter: &unbound_platform::ZOrderProbeFilter,
    ) -> (bool, Option<isize>, (i32, i32)) {
        (false, None, (0, 0))
    }
}

#[test]
fn spec_1970_matrix_tab_drag_tab_bar_0ms_merge_and_content_deferred_split_same_and_cross_window() {
    use std::sync::Arc;
    use unbound_app::{MultiWindowWorkspaceHost, WindowCommand};
    use unbound_workspace::{LiveTabDragAction, PREVIEW_DRAGGED_WINDOW_ALPHA};

    let win_a = WorkspaceWindowId::new(1);
    let win_b = WorkspaceWindowId::new(2);
    let (ws_a, slots_a) = make_workspace(1, true, &[101, 102]);
    let (ws_b, _slots_b) = make_workspace(2, false, &[201]);

    let mut host = MultiWindowWorkspaceHost::new(
        win_a,
        ws_a,
        LayoutRect::new(0.0, 0.0, 800.0, 600.0),
        WorkspaceShellConfig::default(),
        TestDelegate,
    )
    .with_drag_policy(DragPolicy::default())
    .with_drag_probe(Arc::new(Spec1970UnconstrainedProbe));
    host.bind_platform_window(win_a, PlatformWindowId(1), Some(0x1101));
    host.register_window(
        win_b,
        ws_b,
        LayoutRect::new(900.0, 0.0, 800.0, 600.0),
        false,
    );
    host.bind_platform_window(win_b, PlatformWindowId(2), Some(0x1102));

    // 1. 同窗 Tab 拖拽：撕出 -> 回到 A 标签栏 0ms 实时合入 -> 再次撕出悬停 A 内容区右缘预览 -> 撒手原子分屏。
    host.begin_tab_drag(win_a, slots_a[1], Point2D::new(160.0, 18.0), false, 0)
        .expect("begin same-window tab drag");
    let tear_step = host
        .update_drag(
            Point2D::new(420.0, 260.0),
            WorkspaceDragModifiers::default(),
            16,
        )
        .expect("tear out tab 102");
    let detached_1 = match tear_step.action {
        LiveTabDragAction::DetachedToNewLiveWindow { new_window_id, .. } => new_window_id,
        other => panic!("expected DetachedToNewLiveWindow, got {other:?}"),
    };
    host.bind_platform_window(detached_1, PlatformWindowId(10), Some(0x1110));
    let _ = host.drain_window_commands();

    // 1a. 回到 A 标签栏（y=18，避开左侧工作空间切换胶囊与标签列表按钮预留区）：0ms 实时合入，无预览，透明度维持 1.0。
    let reattach_same = host
        .update_drag(
            Point2D::new(220.0, 18.0),
            WorkspaceDragModifiers::default(),
            16,
        )
        .expect("0ms live merge back into same-window tab bar");
    assert!(matches!(
        reattach_same.action,
        LiveTabDragAction::ReattachedToTabStrip {
            target_window_id,
            ..
        } if target_window_id == win_a
    ));
    assert!(!reattach_same.should_dim_dragged_window());
    assert!(
        host.window_shell(win_a)
            .expect("win_a")
            .active_docking_preview_spec()
            .is_none()
    );
    assert!(spec_1970_tree_has_content(
        host.window_shell(win_a).expect("win_a").workspace().root(),
        ContentId::new(102)
    ));

    // 1b. 再次撕出并悬停 A 内容区右缘（>= 80ms 驻留）：仅点亮 L2 预览并降透明度至 0.65，绝不提前改树。
    let tear_again = host
        .update_drag(
            Point2D::new(720.0, 300.0),
            WorkspaceDragModifiers::default(),
            32,
        )
        .expect("re-tear out tab 102");
    let detached_2 = match tear_again.action {
        LiveTabDragAction::DetachedToNewLiveWindow { new_window_id, .. } => new_window_id,
        other => panic!("expected DetachedToNewLiveWindow on re-tear, got {other:?}"),
    };
    host.bind_platform_window(detached_2, PlatformWindowId(11), Some(0x1111));
    let _ = host.drain_window_commands();

    let _ = host
        .update_drag(
            Point2D::new(720.0, 300.0),
            WorkspaceDragModifiers::default(),
            48,
        )
        .expect("arm dwell on win_a right edge");
    let preview_same = host
        .update_drag(
            Point2D::new(720.0, 300.0),
            WorkspaceDragModifiers::default(),
            140,
        )
        .expect("same-window content hover preview");
    assert!(preview_same.should_dim_dragged_window());
    assert!(!preview_same.live_dock_applied);
    assert!(matches!(
        host.window_shell(win_a).expect("win_a").workspace().root(),
        LayoutNode::TabGroup(_)
    ));
    assert!(
        host.window_shell(win_a)
            .expect("win_a")
            .active_docking_preview_spec()
            .is_some()
    );
    assert!((host.window_visual_opacity(detached_2) - PREVIEW_DRAGGED_WINDOW_ALPHA).abs() < 1e-3);
    let dim_cmds = host.drain_window_commands();
    assert!(dim_cmds.iter().any(|c| matches!(
        c,
        WindowCommand::SetTargetVisualOpacity {
            target: PlatformWindowId(11),
            opacity,
        } if (*opacity - PREVIEW_DRAGGED_WINDOW_ALPHA).abs() < 1e-3
    )));

    // 1c. 撒手提交：原子分屏 A，清除 L2 预览，仅写入 1 条撤销记录。
    let undo_a_before = host
        .window_shell(win_a)
        .expect("win_a")
        .workspace()
        .undo_stack()
        .undo_len();
    let commit_same = host
        .commit_drag()
        .expect("commit same-window deferred split");
    assert!(matches!(
        commit_same.action,
        LiveTabDragAction::CommittedEdgeOrNestDock {
            target_window_id,
            ..
        } if target_window_id == win_a
    ));
    assert!(matches!(
        host.window_shell(win_a).expect("win_a").workspace().root(),
        LayoutNode::Split(_)
    ));
    assert!(
        host.window_shell(win_a)
            .expect("win_a")
            .active_docking_preview_spec()
            .is_none()
    );
    assert_eq!(
        host.window_shell(win_a)
            .expect("win_a")
            .workspace()
            .undo_stack()
            .undo_len(),
        undo_a_before + 1
    );
    let _ = host.flush_deferred_recycles();
    let _ = host.drain_window_commands();

    // 2. 跨窗 Tab 拖拽：从 A 拖出至 B 标签栏 0ms 实时合入；再从 B 拖出悬停 A/B 内容区预览并撒手原子分屏。
    let slot_in_a = host
        .window_shell(win_a)
        .expect("win_a")
        .workspace()
        .root()
        .collect_group_ids()
        .into_iter()
        .find_map(|gid| {
            host.window_shell(win_a)
                .expect("win_a")
                .workspace()
                .root()
                .find_group(gid)
                .and_then(|g| {
                    g.slots.iter().find_map(|s| match s.kind {
                        unbound_workspace::TabSlotKind::Page(cid) if cid == ContentId::new(102) => {
                            Some(s.id)
                        }
                        _ => None,
                    })
                })
        })
        .expect("slot 102 in win_a");

    host.begin_tab_drag(win_a, slot_in_a, Point2D::new(480.0, 50.0), false, 200)
        .expect("begin cross-window tab drag");
    let cross_tear = host
        .update_drag(
            Point2D::new(850.0, 200.0),
            WorkspaceDragModifiers::default(),
            216,
        )
        .expect("tear out for cross-window drag");
    let detached_cross = match cross_tear.action {
        LiveTabDragAction::DetachedToNewLiveWindow { new_window_id, .. } => new_window_id,
        other => panic!("expected DetachedToNewLiveWindow, got {other:?}"),
    };
    host.bind_platform_window(detached_cross, PlatformWindowId(12), Some(0x1112));
    let _ = host.drain_window_commands();

    // 2a. 悬停 B 内容区下缘（>= 80ms）：仅 B 点亮 L2 预览（A 为 None），被拖窗降为 0.65，B 树零变更。
    let _ = host
        .update_drag(
            Point2D::new(1300.0, 540.0),
            WorkspaceDragModifiers::default(),
            230,
        )
        .expect("arm dwell on win_b bottom edge");
    let cross_preview = host
        .update_drag(
            Point2D::new(1300.0, 540.0),
            WorkspaceDragModifiers::default(),
            330,
        )
        .expect("cross-window content hover preview");
    assert!(cross_preview.should_dim_dragged_window());
    assert!(
        host.window_shell(win_b)
            .expect("win_b")
            .active_docking_preview_spec()
            .is_some()
    );
    assert!(
        host.window_shell(win_a)
            .expect("win_a")
            .active_docking_preview_spec()
            .is_none()
    );
    assert!(!spec_1970_tree_has_content(
        host.window_shell(win_b).expect("win_b").workspace().root(),
        ContentId::new(102)
    ));
    assert!(
        (host.window_visual_opacity(detached_cross) - PREVIEW_DRAGGED_WINDOW_ALPHA).abs() < 1e-3
    );

    // 2b. 直接移入 B 标签栏（0ms）：即时清除预览、还原透明度并实时合入 B 标签栏。
    let cross_merge = host
        .update_drag(
            Point2D::new(1060.0, 18.0),
            WorkspaceDragModifiers::default(),
            330,
        )
        .expect("0ms cross-window merge into win_b tab bar");
    assert!(matches!(
        cross_merge.action,
        LiveTabDragAction::ReattachedToTabStrip {
            target_window_id,
            ..
        } if target_window_id == win_b
    ));
    assert!(
        host.window_shell(win_b)
            .expect("win_b")
            .active_docking_preview_spec()
            .is_none()
    );
    assert!((host.window_visual_opacity(detached_cross) - 1.0).abs() < 1e-3);
    assert!(spec_1970_tree_has_content(
        host.window_shell(win_b).expect("win_b").workspace().root(),
        ContentId::new(102)
    ));
    let _ = host.commit_drag().expect("commit cross-window tab merge");
    let _ = host.flush_deferred_recycles();
}

#[test]
fn spec_1970_matrix_whole_window_drag_single_group_and_split_subtree_tab_bar_and_deferred_split() {
    use std::sync::Arc;
    use unbound_app::MultiWindowWorkspaceHost;
    use unbound_workspace::{LiveTabDragAction, PREVIEW_DRAGGED_WINDOW_ALPHA};

    let win_target = WorkspaceWindowId::new(1);
    let win_single = WorkspaceWindowId::new(2);
    let win_group = WorkspaceWindowId::new(3);
    let win_split = WorkspaceWindowId::new(4);

    let (ws_target, _) = make_workspace(1, true, &[10]);
    let (ws_single, _) = make_workspace(2, false, &[20]);
    let (ws_group, _) = make_workspace(3, false, &[30, 31, 32]);
    let (mut ws_split, _) = make_workspace(4, false, &[40]);
    let split_root_gid = ws_split.focused_group_id();
    let _ = ws_split
        .split_group(split_root_gid, SplitDirection::Right, ContentId::new(41))
        .expect("build split subtree");

    let mut host = MultiWindowWorkspaceHost::new(
        win_target,
        ws_target,
        LayoutRect::new(0.0, 0.0, 800.0, 600.0),
        WorkspaceShellConfig::default(),
        TestDelegate,
    )
    .with_drag_policy(DragPolicy {
        live_dock_dwell_ms: 0,
        ..DragPolicy::default()
    })
    .with_drag_probe(Arc::new(Spec1970UnconstrainedProbe));
    host.bind_platform_window(win_target, PlatformWindowId(1), Some(0x2101));
    host.register_window(
        win_single,
        ws_single,
        LayoutRect::new(900.0, 0.0, 600.0, 480.0),
        false,
    );
    host.bind_platform_window(win_single, PlatformWindowId(2), Some(0x2102));
    host.register_window(
        win_group,
        ws_group,
        LayoutRect::new(900.0, 500.0, 600.0, 480.0),
        false,
    );
    host.bind_platform_window(win_group, PlatformWindowId(3), Some(0x2103));
    host.register_window(
        win_split,
        ws_split,
        LayoutRect::new(1550.0, 0.0, 600.0, 480.0),
        false,
    );
    host.bind_platform_window(win_split, PlatformWindowId(4), Some(0x2104));

    // A. 单标签整窗拖入目标窗标签栏：0ms 实时合入 + 保捕获视觉隐身，随后松手提交并延迟回收。
    assert_eq!(
        host.begin_titlebar_drag(win_single, Point2D::new(1050.0, 16.0), 0)
            .expect("begin single whole-window drag"),
        TitleBarDragAction::LiveWholeWindowDock
    );
    let single_bar_step = host
        .update_drag(
            Point2D::new(180.0, 16.0),
            WorkspaceDragModifiers::default(),
            16,
        )
        .expect("single whole-window merge into tab bar");
    assert!(single_bar_step.live_dock_applied);
    assert!(host.is_window_visual_stealth(win_single));
    assert!(spec_1970_tree_has_content(
        host.window_shell(win_target)
            .expect("target")
            .workspace()
            .root(),
        ContentId::new(20)
    ));
    let _ = host
        .commit_drag()
        .expect("commit single whole-window merge");
    assert!(host.pending_deferred_recycles().contains(&win_single));
    let _ = host.flush_deferred_recycles();

    // B. 多标签组整窗（3 tabs）先悬停内容区右缘预览（alpha = 0.65，零改树），再移入标签栏 0ms 展平合入。
    assert_eq!(
        host.begin_titlebar_drag(win_group, Point2D::new(1050.0, 516.0), 40)
            .expect("begin multi-tab group whole-window drag"),
        TitleBarDragAction::LiveWholeWindowDock
    );
    let group_preview = host
        .update_drag(
            Point2D::new(740.0, 300.0),
            WorkspaceDragModifiers::default(),
            56,
        )
        .expect("group whole-window content preview");
    assert!(group_preview.should_dim_dragged_window());
    assert!((host.window_visual_opacity(win_group) - PREVIEW_DRAGGED_WINDOW_ALPHA).abs() < 1e-3);
    assert!(!spec_1970_tree_has_content(
        host.window_shell(win_target)
            .expect("target")
            .workspace()
            .root(),
        ContentId::new(30)
    ));

    let group_bar = host
        .update_drag(
            Point2D::new(220.0, 16.0),
            WorkspaceDragModifiers::default(),
            72,
        )
        .expect("group whole-window 0ms tab-bar merge");
    assert!(group_bar.live_dock_applied);
    assert!((host.window_visual_opacity(win_group) - 1.0).abs() < 1e-3);
    assert!(
        host.window_shell(win_target)
            .expect("target")
            .active_docking_preview_spec()
            .is_none()
    );
    for cid in [30, 31, 32] {
        assert!(spec_1970_tree_has_content(
            host.window_shell(win_target)
                .expect("target")
                .workspace()
                .root(),
            ContentId::new(cid)
        ));
    }
    let _ = host.commit_drag().expect("commit group whole-window merge");
    assert!(host.pending_deferred_recycles().contains(&win_group));
    let _ = host.flush_deferred_recycles();

    // C. 含分屏子树整窗（40 | 41）悬停内容区右缘预览（零提前改树，alpha = 0.65）-> 撒手原子分屏提交。
    assert_eq!(
        host.begin_titlebar_drag(win_split, Point2D::new(1650.0, 16.0), 100)
            .expect("begin split-subtree whole-window drag"),
        TitleBarDragAction::LiveWholeWindowDock
    );
    let split_preview = host
        .update_drag(
            Point2D::new(740.0, 300.0),
            WorkspaceDragModifiers::default(),
            116,
        )
        .expect("split-subtree content preview");
    assert!(split_preview.should_dim_dragged_window());
    assert!((host.window_visual_opacity(win_split) - PREVIEW_DRAGGED_WINDOW_ALPHA).abs() < 1e-3);
    assert!(matches!(
        host.window_shell(win_target)
            .expect("target")
            .workspace()
            .root(),
        LayoutNode::TabGroup(_)
    ));

    let split_commit = host
        .commit_drag()
        .expect("commit split-subtree deferred split");
    assert!(matches!(
        split_commit.action,
        LiveTabDragAction::CommittedEdgeOrNestDock {
            target_window_id,
            ..
        } if target_window_id == win_target
    ));
    assert!(matches!(
        host.window_shell(win_target)
            .expect("target")
            .workspace()
            .root(),
        LayoutNode::Split(_)
    ));
    assert!(spec_1970_tree_has_content(
        host.window_shell(win_target)
            .expect("target")
            .workspace()
            .root(),
        ContentId::new(40)
    ));
    assert!(spec_1970_tree_has_content(
        host.window_shell(win_target)
            .expect("target")
            .workspace()
            .root(),
        ContentId::new(41)
    ));
    assert!(host.pending_deferred_recycles().contains(&win_split));
    let _ = host.flush_deferred_recycles();
}

#[test]
fn spec_1970_anti_preemption_pass_outer_content_into_nested_inner_tab_bar_0ms_merge() {
    use std::sync::Arc;
    use unbound_app::MultiWindowWorkspaceHost;
    use unbound_workspace::{BaselineHitSnapshot, LiveTabDragAction, PREVIEW_DRAGGED_WINDOW_ALPHA};

    let win_a = WorkspaceWindowId::new(1);
    let win_b = WorkspaceWindowId::new(2);
    let (ws_a, slots_a) = make_workspace(1, true, &[101, 102]);

    // 构造带嵌套工作台的目标窗 B：外层组拥有 1 个激活的嵌套工作台槽位，内层拥有独立 tab_bar_rect。
    let mut ws_b = Workspace::new(
        win_b,
        false,
        ContentId::new(201),
        WorkspacePolicy::default(),
    );
    let outer_gid = ws_b.focused_group_id();
    let (nested_slot, inner_gid) = ws_b
        .create_nested_workbench(
            outer_gid,
            vec![ContentId::new(202)],
            Some("Inner".to_owned()),
        )
        .expect("create nested workbench");
    ws_b.activate_tab(outer_gid, nested_slot)
        .expect("activate nested workbench");

    let bounds_b = LayoutRect::new(900.0, 0.0, 800.0, 600.0);
    let mut host = MultiWindowWorkspaceHost::new(
        win_a,
        ws_a,
        LayoutRect::new(0.0, 0.0, 800.0, 600.0),
        WorkspaceShellConfig::default(),
        TestDelegate,
    )
    .with_drag_policy(DragPolicy::default())
    .with_drag_probe(Arc::new(Spec1970UnconstrainedProbe));
    host.bind_platform_window(win_a, PlatformWindowId(1), Some(0x3101));
    host.register_window(win_b, ws_b, bounds_b, false);
    host.bind_platform_window(win_b, PlatformWindowId(2), Some(0x3102));

    // 通过权威 BaselineHitSnapshot 计算嵌套内层窗格精确 tab_bar_rect 与内容区坐标。
    let snap_b = BaselineHitSnapshot::from_workspace(
        host.window_shell(win_b).expect("win_b").workspace(),
        bounds_b,
        host.window_shell(win_b)
            .expect("win_b")
            .snapshot_layout_metrics(),
    );
    let inner_snap = snap_b.windows[0]
        .groups
        .iter()
        .find(|g| g.group_id == inner_gid)
        .expect("inner nested group snapshot");
    let inner_bar = inner_snap.tab_bar_rect;
    let inner_content = inner_snap.content_rect;

    // 1. 从 A 撕出标签 102，先悬停在 B 内容区右缘满 80ms 激活 L2 悬停预览与 alpha=0.65。
    host.begin_tab_drag(win_a, slots_a[1], Point2D::new(160.0, 18.0), false, 0)
        .expect("begin tab drag");
    let tear = host
        .update_drag(
            Point2D::new(850.0, 260.0),
            WorkspaceDragModifiers::default(),
            16,
        )
        .expect("tear out");
    let detached_id = match tear.action {
        LiveTabDragAction::DetachedToNewLiveWindow { new_window_id, .. } => new_window_id,
        other => panic!("expected DetachedToNewLiveWindow, got {other:?}"),
    };
    host.bind_platform_window(detached_id, PlatformWindowId(10), Some(0x3110));

    let hover_content_pt = Point2D::new(
        inner_content.x + inner_content.width * 0.85,
        inner_content.y + inner_content.height * 0.5,
    );
    let _ = host
        .update_drag(hover_content_pt, WorkspaceDragModifiers::default(), 40)
        .expect("arm content preview dwell");
    let preview_step = host
        .update_drag(hover_content_pt, WorkspaceDragModifiers::default(), 140)
        .expect("activate content hover preview");
    assert!(preview_step.should_dim_dragged_window());
    assert!(
        host.window_shell(win_b)
            .expect("win_b")
            .active_docking_preview_spec()
            .is_some()
    );
    assert!((host.window_visual_opacity(detached_id) - PREVIEW_DRAGGED_WINDOW_ALPHA).abs() < 1e-3);

    // 2. 零延时（+0ms）从内容区穿行进入嵌套内层窗格 tab_bar_rect：必须 0ms 清除预览并实时合入内层标签栏！
    let inner_bar_pt = Point2D::new(inner_bar.x + 60.0, inner_bar.y + inner_bar.height * 0.5);
    let merge_step = host
        .update_drag(inner_bar_pt, WorkspaceDragModifiers::default(), 140)
        .expect("0ms anti-preemption merge into nested inner tab bar");
    assert!(matches!(
        merge_step.action,
        LiveTabDragAction::ReattachedToTabStrip {
            target_window_id,
            target_group_id,
            ..
        } if target_window_id == win_b && target_group_id == inner_gid
    ));
    assert!(!merge_step.should_dim_dragged_window());
    assert!(
        host.window_shell(win_b)
            .expect("win_b")
            .active_docking_preview_spec()
            .is_none(),
        "entering nested inner tab_bar_rect must clear L2 docking preview at 0ms"
    );
    assert!((host.window_visual_opacity(detached_id) - 1.0).abs() < 1e-3);
    assert!(spec_1970_tree_has_content(
        host.window_shell(win_b).expect("win_b").workspace().root(),
        ContentId::new(102)
    ));
    let _ = host.commit_drag().expect("commit inner tab merge");
    let _ = host.flush_deferred_recycles();
}

#[test]
fn spec_1970_alt_nest_preview_and_release_atomic_commit_with_opacity_restore() {
    use std::sync::Arc;
    use unbound_app::MultiWindowWorkspaceHost;
    use unbound_workspace::{LiveTabDragAction, PREVIEW_DRAGGED_WINDOW_ALPHA};

    let win_a = WorkspaceWindowId::new(1);
    let win_b = WorkspaceWindowId::new(2);
    let (ws_a, slots_a) = make_workspace(1, true, &[101, 102]);
    let (ws_b, _) = make_workspace(2, false, &[201]);

    let mut host = MultiWindowWorkspaceHost::new(
        win_a,
        ws_a,
        LayoutRect::new(0.0, 0.0, 800.0, 600.0),
        WorkspaceShellConfig::default(),
        TestDelegate,
    )
    .with_drag_policy(DragPolicy::default())
    .with_drag_probe(Arc::new(Spec1970UnconstrainedProbe));
    host.bind_platform_window(win_a, PlatformWindowId(1), Some(0x4101));
    host.register_window(
        win_b,
        ws_b,
        LayoutRect::new(900.0, 0.0, 800.0, 600.0),
        false,
    );
    host.bind_platform_window(win_b, PlatformWindowId(2), Some(0x4102));

    let undo_b_before = host
        .window_shell(win_b)
        .expect("win_b")
        .workspace()
        .undo_stack()
        .undo_len();

    host.begin_tab_drag(win_a, slots_a[1], Point2D::new(160.0, 18.0), false, 0)
        .expect("begin tab drag");
    let tear = host
        .update_drag(
            Point2D::new(850.0, 260.0),
            WorkspaceDragModifiers::default(),
            16,
        )
        .expect("tear out");
    let detached_id = match tear.action {
        LiveTabDragAction::DetachedToNewLiveWindow { new_window_id, .. } => new_window_id,
        other => panic!("expected DetachedToNewLiveWindow, got {other:?}"),
    };
    host.bind_platform_window(detached_id, PlatformWindowId(10), Some(0x4110));

    let alt_mods = WorkspaceDragModifiers {
        ctrl: false,
        alt: true,
        shift: false,
    };
    let _ = host
        .update_drag(Point2D::new(1300.0, 300.0), alt_mods, 40)
        .expect("arm Alt nest dwell");
    let nest_preview = host
        .update_drag(Point2D::new(1300.0, 300.0), alt_mods, 140)
        .expect("activate Alt nest preview");
    assert!(nest_preview.should_dim_dragged_window());
    assert!((host.window_visual_opacity(detached_id) - PREVIEW_DRAGGED_WINDOW_ALPHA).abs() < 1e-3);
    let (_, is_nest, _) = host
        .window_shell(win_b)
        .expect("win_b")
        .active_docking_preview_spec()
        .expect("Alt nest preview spec must be active on win_b");
    assert!(is_nest, "Alt hover preview must set is_nest = true");
    assert!(!spec_1970_tree_has_nested(
        host.window_shell(win_b).expect("win_b").workspace().root()
    ));

    // 松手提交：原子写入嵌套工作台、清除预览、恢复透明度且仅 1 条撤销记录。
    let committed = host.commit_drag().expect("commit Alt nest");
    assert!(matches!(
        committed.action,
        LiveTabDragAction::CommittedEdgeOrNestDock {
            target_window_id,
            ..
        } if target_window_id == win_b
    ));
    assert!(spec_1970_tree_has_nested(
        host.window_shell(win_b).expect("win_b").workspace().root()
    ));
    assert!(spec_1970_tree_has_content(
        host.window_shell(win_b).expect("win_b").workspace().root(),
        ContentId::new(102)
    ));
    assert!(
        host.window_shell(win_b)
            .expect("win_b")
            .active_docking_preview_spec()
            .is_none()
    );
    assert_eq!(
        host.window_shell(win_b)
            .expect("win_b")
            .workspace()
            .undo_stack()
            .undo_len(),
        undo_b_before + 1
    );
    let _ = host.flush_deferred_recycles();
}

#[test]
fn spec_1970_cancel_leave_and_accepts_dock_drop_flip_zero_dirty_tree_and_undo() {
    use std::sync::Arc;
    use unbound_app::MultiWindowWorkspaceHost;
    use unbound_workspace::{LiveTabDragAction, PREVIEW_DRAGGED_WINDOW_ALPHA};

    let win_a = WorkspaceWindowId::new(1);
    let win_b = WorkspaceWindowId::new(2);
    let (ws_a, slots_a) = make_workspace(1, true, &[101, 102]);
    let (ws_b, _) = make_workspace(2, false, &[201]);

    let mut host = MultiWindowWorkspaceHost::new(
        win_a,
        ws_a,
        LayoutRect::new(0.0, 0.0, 800.0, 600.0),
        WorkspaceShellConfig::default(),
        TestDelegate,
    )
    .with_drag_policy(DragPolicy::default())
    .with_drag_probe(Arc::new(Spec1970UnconstrainedProbe));
    host.bind_platform_window(win_a, PlatformWindowId(1), Some(0x5101));
    host.register_window(
        win_b,
        ws_b,
        LayoutRect::new(900.0, 0.0, 800.0, 600.0),
        false,
    );
    host.bind_platform_window(win_b, PlatformWindowId(2), Some(0x5102));

    let root_a_before = host
        .window_shell(win_a)
        .expect("win_a")
        .workspace()
        .root()
        .clone();
    let root_b_before = host
        .window_shell(win_b)
        .expect("win_b")
        .workspace()
        .root()
        .clone();
    let undo_a_before = host
        .window_shell(win_a)
        .expect("win_a")
        .workspace()
        .undo_stack()
        .undo_len();
    let undo_b_before = host
        .window_shell(win_b)
        .expect("win_b")
        .workspace()
        .undo_stack()
        .undo_len();

    host.begin_tab_drag(win_a, slots_a[1], Point2D::new(160.0, 18.0), false, 0)
        .expect("begin tab drag");
    let tear = host
        .update_drag(
            Point2D::new(850.0, 260.0),
            WorkspaceDragModifiers::default(),
            16,
        )
        .expect("tear out");
    let detached_id = match tear.action {
        LiveTabDragAction::DetachedToNewLiveWindow { new_window_id, .. } => new_window_id,
        other => panic!("expected DetachedToNewLiveWindow, got {other:?}"),
    };
    host.bind_platform_window(detached_id, PlatformWindowId(10), Some(0x5110));

    // 1. 悬停 B 内容区右缘 -> 移出目标窗（越过 12dp 滞回带）：预览清空、透明度还原 1.0、零脏树零脏撤销。
    let _ = host.update_drag(
        Point2D::new(1620.0, 300.0),
        WorkspaceDragModifiers::default(),
        40,
    );
    let _ = host.update_drag(
        Point2D::new(1620.0, 300.0),
        WorkspaceDragModifiers::default(),
        140,
    );
    assert!((host.window_visual_opacity(detached_id) - PREVIEW_DRAGGED_WINDOW_ALPHA).abs() < 1e-3);
    assert!(
        host.window_shell(win_b)
            .expect("win_b")
            .active_docking_preview_spec()
            .is_some()
    );

    let _ = host.update_drag(
        Point2D::new(1760.0, 300.0),
        WorkspaceDragModifiers::default(),
        160,
    );
    assert!((host.window_visual_opacity(detached_id) - 1.0).abs() < 1e-3);
    assert!(
        host.window_shell(win_b)
            .expect("win_b")
            .active_docking_preview_spec()
            .is_none()
    );
    assert_eq!(
        host.window_shell(win_b).expect("win_b").workspace().root(),
        &root_b_before
    );

    // 2. 再次悬停 B 内容区右缘，静止期间翻转 accepts_dock_drop = false：立即清除预览并还原透明度 1.0。
    let _ = host.update_drag(
        Point2D::new(1620.0, 300.0),
        WorkspaceDragModifiers::default(),
        180,
    );
    let _ = host.update_drag(
        Point2D::new(1620.0, 300.0),
        WorkspaceDragModifiers::default(),
        280,
    );
    assert!((host.window_visual_opacity(detached_id) - PREVIEW_DRAGGED_WINDOW_ALPHA).abs() < 1e-3);
    assert!(host.set_window_accepts_dock_drop(win_b, false));
    assert!((host.window_visual_opacity(detached_id) - 1.0).abs() < 1e-3);
    assert!(
        host.window_shell(win_b)
            .expect("win_b")
            .active_docking_preview_spec()
            .is_none()
    );

    // 3. 恢复 accepts_dock_drop = true 后再次悬停预览，按 Esc 取消：A/B 零脏树、零脏撤销、透明度 1.0。
    assert!(host.set_window_accepts_dock_drop(win_b, true));
    let _ = host.update_drag(
        Point2D::new(1620.0, 300.0),
        WorkspaceDragModifiers::default(),
        300,
    );
    let _ = host.update_drag(
        Point2D::new(1620.0, 300.0),
        WorkspaceDragModifiers::default(),
        400,
    );
    assert!((host.window_visual_opacity(detached_id) - PREVIEW_DRAGGED_WINDOW_ALPHA).abs() < 1e-3);

    let _ = host
        .cancel_drag(DragCancelReason::EscapeKey)
        .expect("Esc cancel");
    assert!(
        host.window_shell(win_b)
            .expect("win_b")
            .active_docking_preview_spec()
            .is_none()
    );
    assert_eq!(
        host.window_shell(win_a).expect("win_a").workspace().root(),
        &root_a_before
    );
    assert_eq!(
        host.window_shell(win_b).expect("win_b").workspace().root(),
        &root_b_before
    );
    assert_eq!(
        host.window_shell(win_a)
            .expect("win_a")
            .workspace()
            .undo_stack()
            .undo_len(),
        undo_a_before
    );
    assert_eq!(
        host.window_shell(win_b)
            .expect("win_b")
            .workspace()
            .undo_stack()
            .undo_len(),
        undo_b_before
    );
    let _ = host.flush_deferred_recycles();
}

#[test]
fn spec_1970_split_narrow_pane_tab_width_adaptive_fixed_pinned_and_hit_snapshot_alignment() {
    use unbound_app::MultiWindowWorkspaceHost;
    use unbound_theme::{TabSizingSettings, TabWidthModePreference};
    use unbound_widgets::{WorkspaceTabStripLayout, WorkspaceTabVisualItem};
    use unbound_workspace::{BaselineHitSnapshot, SnapshotTabWidthMode};

    // 构造 2 路窄分屏工作区（720dp 宽窗 -> 左右各约 356dp 窄窗格），左窗格含 1 个 Pinned + 3 个普通标签。
    let win_id = WorkspaceWindowId::new(1);
    let mut ws = Workspace::new(win_id, true, ContentId::new(1), WorkspacePolicy::default());
    let left_gid = ws.focused_group_id();
    let pinned_slot = ws.root().find_group(left_gid).expect("left group").slots[0].id;
    let _ = ws.set_tab_pinned(left_gid, pinned_slot, true);
    let _ = ws
        .add_tab(left_gid, ContentId::new(2), false)
        .expect("tab 2");
    let _ = ws
        .add_tab(left_gid, ContentId::new(3), false)
        .expect("tab 3");
    let _ = ws
        .add_tab(left_gid, ContentId::new(4), false)
        .expect("tab 4");
    let _ = ws
        .split_group(left_gid, SplitDirection::Right, ContentId::new(5))
        .expect("split right");

    let window_bounds = LayoutRect::new(0.0, 0.0, 840.0, 480.0);
    let mut host = MultiWindowWorkspaceHost::new(
        win_id,
        ws,
        window_bounds,
        WorkspaceShellConfig::default(),
        TestDelegate,
    );

    let make_items = || {
        vec![
            WorkspaceTabVisualItem {
                slot_id: 1,
                title: "Pinned".to_owned(),
                pinned: true,
                active: true,
                ..WorkspaceTabVisualItem::default()
            },
            WorkspaceTabVisualItem {
                slot_id: 2,
                title: "Tab 2".to_owned(),
                ..WorkspaceTabVisualItem::default()
            },
            WorkspaceTabVisualItem {
                slot_id: 3,
                title: "Tab 3".to_owned(),
                ..WorkspaceTabVisualItem::default()
            },
            WorkspaceTabVisualItem {
                slot_id: 4,
                title: "Tab 4".to_owned(),
                ..WorkspaceTabVisualItem::default()
            },
        ]
    };

    // 1. Adaptive 模式：分屏窄窗格硬守 min_width = 100dp、Pinned 紧凑宽（56dp），并与拖拽命中快照 1:1 对齐。
    let adaptive = TabSizingSettings {
        mode: TabWidthModePreference::Adaptive,
        fixed_width: 140.0,
        min_width: 100.0,
        max_width: 240.0,
    };
    host.set_tab_sizing(adaptive);
    let shell = host.window_shell(win_id).expect("shell");
    let metrics_adaptive = shell.snapshot_layout_metrics();
    assert_eq!(
        metrics_adaptive.tab_width_mode,
        SnapshotTabWidthMode::Adaptive
    );
    assert!((metrics_adaptive.tab_min_width_dp - 100.0).abs() < 1e-4);

    let snap_adaptive =
        BaselineHitSnapshot::from_workspace(shell.workspace(), window_bounds, metrics_adaptive);
    let left_snap = snap_adaptive.windows[0]
        .groups
        .iter()
        .find(|g| g.group_id == left_gid)
        .expect("left group snapshot");
    let strip_rect = Rect::new(
        left_snap.tab_bar_rect.x as f32,
        left_snap.tab_bar_rect.y as f32,
        left_snap.tab_bar_rect.width as f32,
        left_snap.tab_bar_rect.height as f32,
    );
    let layout_adaptive = WorkspaceTabStripLayout::compute(
        strip_rect,
        &make_items(),
        0.0,
        adaptive,
        true,
        false,
        false,
        true,
    );
    assert!(layout_adaptive.is_overflowing);
    assert!((layout_adaptive.effective_tab_width - 100.0).abs() < 1e-3);
    assert!((layout_adaptive.tab_rects[0].size.x - 67.2).abs() < 1e-3);
    assert!((layout_adaptive.tab_rects[1].size.x - 100.0).abs() < 1e-3);
    assert!((left_snap.tab_cards[0].rect.width - 56.0).abs() < 1.0);
    assert!((left_snap.tab_cards[1].rect.width - 100.0).abs() < 1.0);

    // 2. Fixed 模式：锁定 fixed_width = 160dp，Pinned 自适应宽度（#2589），快照仍按紧凑基准宽 56dp 对齐。
    let fixed = TabSizingSettings {
        mode: TabWidthModePreference::Fixed,
        fixed_width: 160.0,
        min_width: 100.0,
        max_width: 240.0,
    };
    host.set_tab_sizing(fixed);
    let shell_fixed = host.window_shell(win_id).expect("shell");
    let metrics_fixed = shell_fixed.snapshot_layout_metrics();
    assert_eq!(metrics_fixed.tab_width_mode, SnapshotTabWidthMode::Fixed);
    assert!((metrics_fixed.tab_fixed_width_dp - 160.0).abs() < 1e-4);

    let snap_fixed =
        BaselineHitSnapshot::from_workspace(shell_fixed.workspace(), window_bounds, metrics_fixed);
    let left_snap_fixed = snap_fixed.windows[0]
        .groups
        .iter()
        .find(|g| g.group_id == left_gid)
        .expect("left group fixed snapshot");
    let layout_fixed = WorkspaceTabStripLayout::compute(
        strip_rect,
        &make_items(),
        0.0,
        fixed,
        true,
        false,
        false,
        true,
    );
    assert!((layout_fixed.effective_tab_width - 160.0).abs() < 1e-3);
    assert!((layout_fixed.tab_rects[0].size.x - 67.2).abs() < 1e-3);
    assert!((layout_fixed.tab_rects[1].size.x - 160.0).abs() < 1e-3);
    assert!((left_snap_fixed.tab_cards[0].rect.width - 56.0).abs() < 1.0);
    assert!((left_snap_fixed.tab_cards[1].rect.width - 160.0).abs() < 1.0);

    // 超窄视口（110dp）下 Fixed 模式必须安全钳制，不超出可用视口宽。
    let ultra_narrow = Rect::new(0.0, 0.0, 110.0, 36.0);
    let single_normal = vec![WorkspaceTabVisualItem {
        slot_id: 2,
        title: "UltraNarrow".to_owned(),
        ..WorkspaceTabVisualItem::default()
    }];
    let layout_clamped = WorkspaceTabStripLayout::compute(
        ultra_narrow,
        &single_normal,
        0.0,
        fixed,
        false,
        false,
        false,
        true,
    );
    assert!(
        layout_clamped.tab_rects[0].size.x <= ultra_narrow.size.x + 0.5,
        "ultra-narrow viewport must clamp Fixed tab width within available strip width"
    );
}

#[test]
fn spec_1970_l2_docking_overlay_fluent2_preview_primitives_and_offscreen_render() {
    use unbound_theme::Token;
    use unbound_widgets::{
        WORKSPACE_Z_DOCKING_OVERLAY, WORKSPACE_Z_FUSED_TAB_STRIP,
        WORKSPACE_Z_WINDOW_CONTENT_OVERLAY, WorkspaceDockingPreviewSpec, WorkspaceZLayer,
    };

    // 1. 校验 L1 < L2 DockingOverlay (620) < L3 WindowContentOverlay (660) 严格层级隔离。
    assert_eq!(
        WorkspaceZLayer::DockingOverlay.z_base(),
        WORKSPACE_Z_DOCKING_OVERLAY
    );
    assert_eq!(WORKSPACE_Z_DOCKING_OVERLAY, 620);
    const {
        assert!(WORKSPACE_Z_FUSED_TAB_STRIP < WORKSPACE_Z_DOCKING_OVERLAY);
        assert!(WORKSPACE_Z_DOCKING_OVERLAY < WORKSPACE_Z_WINDOW_CONTENT_OVERLAY);
    }

    let (ws, _) = make_workspace(1, true, &[10]);
    let mut rt = AppRuntime::new(ShellHostApp::new(ws), Vec2::new(800.0, 600.0));
    rt.frame(0.0);

    // 基线无预览：z = 620..=622 不应出现预览图元。
    let baseline_l2_count = rt
        .host_primitives()
        .iter()
        .filter(|p| (620..=622).contains(&p.depth_u16()))
        .count();
    assert_eq!(baseline_l2_count, 0);

    // 2. 分屏预览（is_nest = false）：单表面内渲染 Token::ACCENT_SOFT 填充（z=620）+ Token::ACCENT 描边（z=621），零浮窗。
    let preview_rect = Rect::new(400.0, 36.0, 400.0, 564.0);
    rt.app()
        .shell
        .borrow_mut()
        .set_docking_preview_target_with_policy(
            Some(WorkspaceDockingPreviewSpec {
                rect: preview_rect,
                is_nest: false,
            }),
            MotionPolicy::reduced(),
        );
    rt.invalidate();
    rt.frame(1.0 / 60.0);

    let split_l2: Vec<_> = rt
        .host_primitives()
        .iter()
        .filter(|p| (620..=622).contains(&p.depth_u16()))
        .collect();
    assert_eq!(
        split_l2.len(),
        2,
        "split preview must emit exactly 2 Fluent 2 primitives at L2 z=620..=621"
    );
    assert!(
        split_l2
            .iter()
            .any(|p| p.depth_u16() == 620
                && p.fill_token_or_uv == u32::from(Token::ACCENT_SOFT.raw())),
        "L2 z=620 fill primitive must use Token::ACCENT_SOFT"
    );
    assert!(
        split_l2.iter().any(
            |p| p.depth_u16() == 621 && p.border_token_or_tex == u32::from(Token::ACCENT.raw())
        ),
        "L2 z=621 stroke primitive must use Token::ACCENT"
    );

    // 3. Alt 嵌套预览（is_nest = true）：在 z=622 额外叠加双层内描边以区分分屏预览。
    rt.app()
        .shell
        .borrow_mut()
        .set_docking_preview_target_with_policy(
            Some(WorkspaceDockingPreviewSpec {
                rect: preview_rect,
                is_nest: true,
            }),
            MotionPolicy::reduced(),
        );
    rt.invalidate();
    rt.frame(1.0 / 60.0);

    let nest_l2: Vec<_> = rt
        .host_primitives()
        .iter()
        .filter(|p| (620..=622).contains(&p.depth_u16()))
        .collect();
    assert_eq!(
        nest_l2.len(),
        3,
        "Alt nest preview must emit 3 Fluent 2 primitives including inner stroke at z=622"
    );
    assert!(
        nest_l2.iter().any(
            |p| p.depth_u16() == 622 && p.border_token_or_tex == u32::from(Token::ACCENT.raw())
        ),
        "L2 z=622 inner nest stroke must use Token::ACCENT"
    );

    // 4. 清除预览后 L2 归零且不与 L3 冲突。
    rt.app()
        .shell
        .borrow_mut()
        .set_docking_preview_target_with_policy(None, MotionPolicy::reduced());
    rt.invalidate();
    rt.frame(1.0 / 60.0);
    assert_eq!(
        rt.host_primitives()
            .iter()
            .filter(|p| (620..=622).contains(&p.depth_u16()))
            .count(),
        0
    );

    // 5. 离屏 RGBA8 渲染验证：对比无预览、分屏预览与 Alt 嵌套预览产生可见像素差异。
    #[cfg(feature = "offscreen-test")]
    {
        use unbound_app::testing::VirtualDesktopHarness;

        let cfg = WindowConfig {
            title: "Spec1970L2DockingPreview".to_owned(),
            width: 800,
            height: 600,
            ..WindowConfig::default()
        };
        if let Ok(mut harness) = VirtualDesktopHarness::try_new_offscreen(
            cfg,
            |_id: PlatformWindowId, _cfg: &WindowConfig| {
                let (w, _) = make_workspace(1, true, &[10]);
                ShellHostApp::new(w)
            },
        ) {
            let wid = harness.primary_window_id();
            harness.step_frame(1.0 / 60.0);
            let img_base = harness.render_window(wid).expect("render baseline");

            harness
                .runtime_mut(wid)
                .expect("rt")
                .app()
                .shell
                .borrow_mut()
                .set_docking_preview_target_with_policy(
                    Some(WorkspaceDockingPreviewSpec {
                        rect: preview_rect,
                        is_nest: false,
                    }),
                    MotionPolicy::reduced(),
                );
            harness.runtime_mut(wid).expect("rt").invalidate();
            harness.step_frame(1.0 / 60.0);
            let img_split = harness.render_window(wid).expect("render split preview");

            harness
                .runtime_mut(wid)
                .expect("rt")
                .app()
                .shell
                .borrow_mut()
                .set_docking_preview_target_with_policy(
                    Some(WorkspaceDockingPreviewSpec {
                        rect: preview_rect,
                        is_nest: true,
                    }),
                    MotionPolicy::reduced(),
                );
            harness.runtime_mut(wid).expect("rt").invalidate();
            harness.step_frame(1.0 / 60.0);
            let img_nest = harness.render_window(wid).expect("render nest preview");

            let diff_base_split = img_base
                .rgba
                .chunks_exact(4)
                .zip(img_split.rgba.chunks_exact(4))
                .filter(|(a, b)| a != b)
                .count();
            let diff_split_nest = img_split
                .rgba
                .chunks_exact(4)
                .zip(img_nest.rgba.chunks_exact(4))
                .filter(|(a, b)| a != b)
                .count();
            assert!(
                diff_base_split > 1000,
                "L2 split preview must visibly tint target quadrant in offscreen RGBA8 output"
            );
            assert!(
                diff_split_nest > 50,
                "Alt nest double inner stroke must produce visible RGBA8 distinction from split preview"
            );
        }
    }
}

#[test]
fn l2_docking_preview_fades_in_and_interpolates_under_default_motion_on_tick() {
    use unbound_widgets::WorkspaceDockingPreviewSpec;

    let (ws, _) = make_workspace(1, true, &[10]);
    let mut rt = AppRuntime::new(ShellHostApp::new(ws), Vec2::new(800.0, 600.0));
    rt.frame(0.0);

    // 默认 reduced_motion = false：设置右半屏预览目标后，尚未推进 Tick 时不透明度仍为 0.0。
    let right_rect = Rect::new(400.0, 36.0, 400.0, 564.0);
    rt.app()
        .shell
        .borrow_mut()
        .set_docking_preview_target(Some(WorkspaceDockingPreviewSpec {
            rect: right_rect,
            is_nest: false,
        }));
    let (_, _, initial_alpha) = rt
        .app()
        .shell
        .borrow()
        .active_docking_preview_spec()
        .expect("preview target should be active immediately");
    assert!(
        initial_alpha <= 0.001,
        "before first Tick under reduced_motion=false, opacity starts at 0.0"
    );

    // 推进 40ms 真实 Tick（约 1/3 的 120ms 淡入时长）：无需手动 invalidate，Tick 必须主动标脏并驱动 L2 预览重绘。
    let tick_and_render = |rt: &mut AppRuntime<ShellHostApp>, dt: f32| {
        let dirty = rt.tick(dt);
        assert!(
            dirty.contains(unbound_app::DirtyFlags::PAINT),
            "active docking preview Tick must mark DirtyFlags::PAINT"
        );
        rt.frame(0.0);
    };
    tick_and_render(&mut rt, 0.04);
    let (_, _, mid_alpha) = rt
        .app()
        .shell
        .borrow()
        .active_docking_preview_spec()
        .expect("preview target should remain active mid-fade");
    assert!(
        mid_alpha > 0.2 && mid_alpha < 0.9,
        "40ms Tick must advance fade-in opacity into (0.2, 0.9), got {mid_alpha}"
    );
    let mid_l2_count = rt
        .host_primitives()
        .iter()
        .filter(|p| (620..=622).contains(&p.depth_u16()))
        .count();
    assert_eq!(
        mid_l2_count, 2,
        "reduced_motion=false mid-fade frame must emit L2 Fluent 2 fill + stroke primitives"
    );

    // 继续推进两次 50ms Tick（累计 140ms >= 120ms）：不透明度应收敛至 1.0。
    tick_and_render(&mut rt, 0.05);
    tick_and_render(&mut rt, 0.05);
    let (_, _, full_alpha) = rt
        .app()
        .shell
        .borrow()
        .active_docking_preview_spec()
        .expect("preview target should remain active at steady state");
    assert!(
        (full_alpha - 1.0).abs() < 1e-4,
        "after >=120ms of Tick frames, opacity must converge to 1.0, got {full_alpha}"
    );

    // 切换象限至左半屏并推进 40ms：预览矩形应处于 400 -> 0 的中间插值态（绝非 0ms 瞬切也绝非静止不动）。
    let left_rect = Rect::new(0.0, 36.0, 400.0, 564.0);
    rt.app()
        .shell
        .borrow_mut()
        .set_docking_preview_target(Some(WorkspaceDockingPreviewSpec {
            rect: left_rect,
            is_nest: false,
        }));
    tick_and_render(&mut rt, 0.04);
    let (interp_rect, _, _) = rt
        .app()
        .shell
        .borrow()
        .active_docking_preview_spec()
        .expect("preview target should interpolate between quadrants");
    assert!(
        interp_rect.origin.x > 10.0 && interp_rect.origin.x < 390.0,
        "40ms quadrant switch should smoothly interpolate origin.x between 0 and 400, got {}",
        interp_rect.origin.x
    );

    // 推进剩余时长收敛到左半屏，随后清除目标并经 140ms Tick 平滑淡出至 0 图元。
    tick_and_render(&mut rt, 0.10);
    let (settled_rect, _, _) = rt
        .app()
        .shell
        .borrow()
        .active_docking_preview_spec()
        .expect("preview target should settle on left quadrant");
    assert!(
        settled_rect.origin.x.abs() < 1e-3,
        "after >=120ms, quadrant rect should converge to 0.0, got {}",
        settled_rect.origin.x
    );

    rt.app().shell.borrow_mut().set_docking_preview_target(None);
    tick_and_render(&mut rt, 0.05);
    tick_and_render(&mut rt, 0.10);
    assert!(
        rt.app()
            .shell
            .borrow()
            .active_docking_preview_spec()
            .is_none()
    );
    let faded_l2_count = rt
        .host_primitives()
        .iter()
        .filter(|p| (620..=622).contains(&p.depth_u16()))
        .count();
    assert_eq!(
        faded_l2_count, 0,
        "after fade-out completes, L2 preview primitives must return to 0"
    );
}

#[test]
fn docking_preview_motion_respects_five_category_motion_policy() {
    use unbound_anim::{CategoryMotionPolicy, MotionCategory};
    use unbound_widgets::WorkspaceDockingPreviewSpec;

    let (ws, _) = make_workspace(1, true, &[10]);
    let mut shell = WorkspaceWindowShell::new(ws, WorkspaceShellConfig::default());
    let left = Rect::new(0.0, 36.0, 400.0, 564.0);
    let right = Rect::new(400.0, 36.0, 400.0, 564.0);

    // 1. 单关 Movement：透明度保持 0.0 等待淡入，矩形瞬切到目标。
    let no_movement = MotionPolicy::normal().with_category(
        MotionCategory::Movement,
        CategoryMotionPolicy::new(false, 1.0),
    );
    shell.set_docking_preview_target_with_policy(
        Some(WorkspaceDockingPreviewSpec {
            rect: left,
            is_nest: false,
        }),
        no_movement,
    );
    let (r_left, _, a_left) = shell
        .active_docking_preview_spec()
        .expect("active preview target");
    assert!((r_left.origin.x - 0.0).abs() < 1e-4);
    assert!((a_left - 0.0).abs() < 1e-4);

    // 2. 单关 SurfaceFade：透明度 0ms 瞬显为 1.0，清除时 0ms 瞬隐为 None。
    let no_fade = MotionPolicy::normal().with_category(
        MotionCategory::SurfaceFade,
        CategoryMotionPolicy::new(false, 1.0),
    );
    shell.set_docking_preview_target_with_policy(
        Some(WorkspaceDockingPreviewSpec {
            rect: right,
            is_nest: true,
        }),
        no_fade,
    );
    let (r_right, is_nest, a_right) = shell
        .active_docking_preview_spec()
        .expect("instant visible when SurfaceFade disabled");
    assert!(is_nest);
    assert!((a_right - 1.0).abs() < 1e-4);
    assert!((r_right.origin.x - 400.0).abs() < 1e-4);
    shell.set_docking_preview_target_with_policy(None, no_fade);
    assert!(shell.active_docking_preview_spec().is_none());

    // 3. reduced_motion = true：0ms 瞬显、瞬切、瞬隐。
    let reduced = MotionPolicy::reduced();
    shell.set_docking_preview_target_with_policy(
        Some(WorkspaceDockingPreviewSpec {
            rect: left,
            is_nest: false,
        }),
        reduced,
    );
    let (sr, _, sa) = shell
        .active_docking_preview_spec()
        .expect("instant show on reduced_motion");
    assert!((sa - 1.0).abs() < 1e-4);
    assert!((sr.origin.x - 0.0).abs() < 1e-4);
    shell.set_docking_preview_target_with_policy(None, reduced);
    assert!(shell.active_docking_preview_spec().is_none());
}
