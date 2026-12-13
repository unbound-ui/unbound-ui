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
};
use unbound_input::PointerButton;
use unbound_math::{Rect, Vec2};
use unbound_platform::{WindowConfig, WindowId as PlatformWindowId};
use unbound_workspace::{
    ActiveDragKind, ContentId, DragPolicy, LayoutNode, LayoutRect, LiveTabDragPhase,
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
        Some(LiveTabDragPhase::DetachedLiveWindow { hover_indicator: None, .. })
    ));
    let mut win_map = rustc_hash::FxHashMap::default();
    win_map.insert(WorkspaceWindowId::new(1), main_plat_id);
    let _ = coord.sync_live_tab_drag_step_to_multi_window(&stage3, &mut mw, &mut win_map, |_, _| WindowConfig::default());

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
    assert!(matches!(step_copy.phase, Some(LiveTabDragPhase::DetachedLiveWindow { hover_indicator: Some(_), .. })));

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
    assert!(matches!(step_alt.phase, Some(LiveTabDragPhase::DetachedLiveWindow { hover_indicator: Some(ref ind), .. }) if ind.is_nest));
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
        Some(LiveTabDragPhase::DetachedLiveWindow { hover_indicator: None, .. })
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
            vec![main_desc.into_live_entry(), sec_multi_desc.into_live_entry()],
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
    assert!(matches!(main_after_multi.workspace.root(), LayoutNode::Split(_)));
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
    assert!(matches!(step.phase, Some(LiveTabDragPhase::DetachedLiveWindow { hover_indicator: Some(_), .. })));
    let live_ws = &coord
        .live_tab_drag_session()
        .expect("active session")
        .windows()[0]
        .workspace;
    assert!(matches!(live_ws.root(), LayoutNode::Split(_)));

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
fn regression_589_whole_window_drag_self_exclusion_commit_sync_and_geometry_dedup() {
    use unbound_platform::WindowPosition;
    use unbound_widgets::{DockCandidatePane, DockDragSource, DockDropSemantic};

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
        position: WindowPosition::Physical { x: 200, y: 0 },
        ..WindowConfig::default()
    };
    let mut mw =
        MultiWindowCoordinator::new(cfg_a.clone(), |_: PlatformWindowId, _: &WindowConfig| {
            EmptyDummyApp
        });
    let win_a = PlatformWindowId(1);
    let win_b = PlatformWindowId(2);
    mw.register_headless_window(win_a, cfg_a);
    mw.register_headless_window(win_b, cfg_b);
    mw.registry_mut()
        .get_mut(win_b)
        .unwrap()
        .runtime
        .set_dock_candidate_panes(vec![DockCandidatePane::new(
            20,
            Rect::new(0.0, 0.0, 500.0, 400.0),
        )]);

    // 1. Whole-window Shell drag over overlapping region excludes win_a and targets win_b with Allowed semantic.
    let route = mw
        .begin_cross_window_drag(
            win_a,
            DockDragSource::Shell { window_id: win_a.0 },
            "Window A",
            Vec2::new(300.0, 200.0),
            (200, 44),
        )
        .expect("whole-window shell drag route");
    assert_eq!(route.target_window, Some(win_b));
    assert!(!route.tear_out);
    assert_ne!(
        route.target.as_ref().map(|t| t.semantic),
        Some(DockDropSemantic::Blocked)
    );

    // 2. Geometry broadcast deduplication: unchanged drag frames must not increment geometry_broadcast_count.
    let baseline_broadcasts = mw.geometry_broadcast_count();
    for step in 1..=8 {
        let _ = mw.process_cross_window_drag_move(
            win_a,
            Vec2::new(300.0 + step as f32 * 2.0, 200.0),
            1.0 / 120.0,
        );
    }
    assert_eq!(
        mw.geometry_broadcast_count(),
        baseline_broadcasts,
        "geometry_broadcast_count must not grow on unchanged frames"
    );

    // Moving a window marks geometries dirty and broadcasts once on the next move.
    assert!(mw.set_target_window_outer_position(win_a, 20, 10));
    let _ = mw.process_cross_window_drag_move(win_a, Vec2::new(320.0, 200.0), 1.0 / 120.0);
    assert_eq!(mw.geometry_broadcast_count(), baseline_broadcasts + 1);

    // 3. finish_cross_window_drag(false) preserves authoritative route on coordinator AND syncs to source & target runtimes.
    let finished = mw
        .finish_cross_window_drag(false)
        .expect("non-cancelled finish must return committed route");
    assert_eq!(finished.target_window, Some(win_b));
    assert_eq!(
        mw.take_committed_cross_window_drag()
            .and_then(|r| r.target_window),
        Some(win_b)
    );
    assert_eq!(
        mw.registry_mut()
            .get_mut(win_a)
            .unwrap()
            .runtime
            .take_committed_cross_window_drag()
            .and_then(|r| r.target_window),
        Some(win_b)
    );
    assert_eq!(
        mw.registry_mut()
            .get_mut(win_b)
            .unwrap()
            .runtime
            .take_committed_cross_window_drag()
            .and_then(|r| r.target_window),
        Some(win_b)
    );

    // 4. finish_cross_window_drag(true) cancels and clears coordinator and window contexts.
    let _ = mw.begin_cross_window_drag(
        win_a,
        DockDragSource::Shell { window_id: win_a.0 },
        "Window A",
        Vec2::new(300.0, 200.0),
        (200, 44),
    );
    assert!(mw.finish_cross_window_drag(true).is_none());
    assert!(mw.take_committed_cross_window_drag().is_none());
    assert!(
        mw.registry_mut()
            .get_mut(win_a)
            .unwrap()
            .runtime
            .take_committed_cross_window_drag()
            .is_none()
    );
    assert!(
        mw.registry_mut()
            .get_mut(win_b)
            .unwrap()
            .runtime
            .take_committed_cross_window_drag()
            .is_none()
    );
}
