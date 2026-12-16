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

    // 1. 整窗标题栏拖动 win_b 移入 win_a 右缘：实时试停且隐藏 win_b，随后取消回滚复显。
    assert_eq!(
        host.begin_titlebar_drag(win_b, Point2D::new(700.0, 16.0), 0)
            .unwrap(),
        TitleBarDragAction::LiveWholeWindowDock
    );
    let _ = host.update_drag(
        Point2D::new(450.0, 200.0),
        WorkspaceDragModifiers::default(),
        16,
    );
    assert!(has_content(
        host.window_shell(win_a).unwrap().workspace().root(),
        ContentId::new(20)
    ));
    assert!(!host.is_window_visible(win_b));
    let _ = host.sync_to_coordinator(&mut mw);

    let _ = host.cancel_drag(DragCancelReason::EscapeKey);
    assert!(!has_content(
        host.window_shell(win_a).unwrap().workspace().root(),
        ContentId::new(20)
    ));
    assert!(host.is_window_visible(win_b));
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
    let mut rt = AppRuntime::new(app, Vec2::new(1000.0, 600.0));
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
    let mut rt_a = AppRuntime::new(app_a, Vec2::new(800.0, 500.0));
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
        tab0_rect.origin.x + tab0_rect.width() * 0.5,
        tab0_rect.origin.y + tab0_rect.height() * 0.5,
    );

    // 壳层仅上抛 Begin / Update / Commit 指令，不直接自建幽灵窗或 HUD。
    rt_a.pointer_down(start, PointerButton::Left);
    rt_a.pointer_move(Vec2::new(start.x + 12.0, start.y + 4.0));
    rt_a.pointer_move(Vec2::new(960.0, 22.0));
    rt_a.pointer_move(Vec2::new(980.0, 22.0));
    rt_a.pointer_up(Vec2::new(980.0, 22.0), PointerButton::Left);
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
        .expect("dock center split");
    assert!(docked.live_dock_applied);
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
        .expect("dock center quadrant split");
    assert!(docked.live_dock_applied);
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
    let mut cfg = WindowConfig::default();
    cfg.title = "Spec1875LiveQuadrantSplit".to_owned();
    cfg.width = 960;
    cfg.height = 600;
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
