//! L2 无头多窗与真实指针坐标流集成测试：验证 Issue #382 三阶段 Tab 实时布局预览、
//! 修饰键与嵌套层级导航、副窗 `1.0` 不透明整窗跟随与即时回靠、
//! `16ms` 异常中断看门狗全部 8 类回滚、`Alt+Tab` 双分流、降噪抑制与 `reduced_motion` 瞬切。

use std::cell::RefCell;

use unbound_abi::{Dim, NodeFlags, RawNodeDesc};
use unbound_anim::MotionPolicy;
use unbound_app::{
    AppContext, AppEvent, AppRuntime, Application, DEFAULT_SECONDARY_DRAG_OPACITY,
    DEFAULT_WATCHDOG_INTERVAL_MS, DragCancelReason, EventOutcome, FocusSwitchTarget, GhostPurpose,
    LivePreviewRenderMode, MultiWindowCoordinator, SecondaryDockPackaging, TabDragPhase,
    TabDragStartParams, TitleBarDragAction, ViewBuilder, WatchdogTickInput, WatchdogVerdict,
    WindowDragStartParams, WorkspaceContentRenderContext, WorkspaceDelegate, WorkspaceDragCommit,
    WorkspaceDragCoordinator, WorkspaceDragModifiers, WorkspaceShellConfig,
    WorkspaceShellDragBridgeMode, WorkspaceShellDragCommand, WorkspaceTabMeta,
    WorkspaceWindowDescriptor, WorkspaceWindowShell,
};
use unbound_input::PointerButton;
use unbound_math::{Rect, Vec2};
use unbound_platform::{WindowConfig, WindowId as PlatformWindowId};
use unbound_theme::Token;
use unbound_widgets::DragHudTone;
use unbound_workspace::{
    ActiveDragKind, ContentId, DockCandidate, LayoutRect, LevelStep, NodeId as WorkspaceNodeId,
    Point2D, SlotId, SnapshotLayoutMetrics, SplitDirection, WindowId as WorkspaceWindowId,
    Workspace, WorkspacePolicy,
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

    // 启动框架唯一拖拽协调器并冻结双窗快照。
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

    let stage1 = coord
        .begin_tab_drag(
            TabDragStartParams {
                source_window: WorkspaceWindowId::new(1),
                slot_id: main_slots[0],
                tab_title: "Doc 10".to_owned(),
                is_singleton: false,
                all_singletons: false,
                pinned: false,
                press_cursor: Point2D::new(f64::from(tab0_center.x), f64::from(tab0_center.y)),
                current_cursor: Point2D::new(
                    f64::from(after_threshold.x),
                    f64::from(after_threshold.y),
                ),
                modifiers: WorkspaceDragModifiers::default(),
                tear_out_size: Some((720.0, 480.0)),
                now_ms: 0,
                dpi_scale: 1.0,
            },
            vec![main_desc, sec_desc],
        )
        .expect("begin tab drag");

    // 阶段 1：垂向偏离 < 36dp -> 同组重排，零布局重算。
    assert!(matches!(
        stage1.tab_phase,
        Some(TabDragPhase::SameGroupReorder { .. })
    ));
    assert_eq!(coord.recompute_count(), 0);
    assert!(coord.is_hover_preview_suppressed());

    // 记录冻结基准快照，验证后续预览变形不会改变基准树。
    let frozen_at_start = coord
        .frozen_baseline_snapshot()
        .expect("frozen snapshot")
        .clone();

    // 阶段 2A：拖入主窗右侧边缘 -> 同窗真内容零重建实时预览 + 淡强调色边框。
    let stage2_same = coord
        .update_tab_drag(
            Point2D::new(920.0, 300.0),
            WorkspaceDragModifiers::default(),
            1.0 / 60.0,
        )
        .expect("same-window preview");
    assert!(stage2_same.layout_recomputed);
    assert_eq!(coord.recompute_count(), 1);
    assert!(matches!(
        stage2_same.live_preview,
        Some(LivePreviewRenderMode::SameWindowLiveContent {
            preview_border_token: Token::PRIMARY,
            ..
        })
    ));
    assert_eq!(
        coord.frozen_baseline_snapshot().expect("frozen snapshot"),
        &frozen_at_start,
        "frozen baseline hit snapshot must never mutate during live preview"
    );

    // 同热区内连续多帧微移：simulate_drop 重算次数严格为 0 增量，仅更新胶囊坐标。
    let prev_hud_rect = stage2_same.ghost_directive.expect("hud").rect;
    for step in 1..=5 {
        let same_zone = coord
            .update_tab_drag(
                Point2D::new(920.0 + f64::from(step), 300.0 + f64::from(step) * 3.0),
                WorkspaceDragModifiers::default(),
                1.0 / 60.0,
            )
            .expect("same-zone move");
        assert!(!same_zone.layout_recomputed);
        assert_eq!(coord.recompute_count(), 1);
        let cur_rect = same_zone.ghost_directive.expect("hud").rect;
        assert!(cur_rect.y > prev_hud_rect.y);
    }

    // 阶段 2B：拖入副窗右侧边缘 -> 跨窗高保真结构预览。
    let stage2_cross = coord
        .update_tab_drag(
            Point2D::new(1840.0, 300.0),
            WorkspaceDragModifiers::default(),
            1.0 / 60.0,
        )
        .expect("cross-window structural preview");
    assert!(stage2_cross.layout_recomputed);
    assert_eq!(coord.recompute_count(), 2);
    assert!(matches!(
        stage2_cross.live_preview,
        Some(LivePreviewRenderMode::CrossWindowStructuralPreview {
            target_window_id,
            ..
        }) if target_window_id == WorkspaceWindowId::new(2)
    ));

    // 同步至 MultiWindowCoordinator 验证 GhostPurpose::DragProxy -> TearOutPreview 路由。
    let primary_cfg = WindowConfig::default();
    let mut mw = MultiWindowCoordinator::new(
        primary_cfg.clone(),
        |_: PlatformWindowId, _: &WindowConfig| EmptyDummyApp,
    );
    let main_plat_id = PlatformWindowId(1);
    mw.register_headless_window(main_plat_id, primary_cfg);
    coord.sync_ghost_to_multi_window(main_plat_id, &mut mw);
    assert_eq!(
        mw.drag_proxy_ghost().map(|g| g.purpose),
        Some(GhostPurpose::DragProxy)
    );

    // 阶段 3：移至窗口外自由空间 -> 等大轮廓 TearOutPreview 幽灵窗。
    let stage3 = coord
        .update_tab_drag(
            Point2D::new(2100.0, 300.0),
            WorkspaceDragModifiers::default(),
            1.0 / 60.0,
        )
        .expect("stage 3 tear out");
    assert!(matches!(
        stage3.tab_phase,
        Some(TabDragPhase::TearOutPreview { outline_rect })
            if (outline_rect.width - 720.0).abs() < 1e-3 && (outline_rect.height - 480.0).abs() < 1e-3
    ));
    coord.sync_ghost_to_multi_window(main_plat_id, &mut mw);
    assert_eq!(
        mw.drag_proxy_ghost().map(|g| g.purpose),
        Some(GhostPurpose::TearOutPreview)
    );

    // 松手发出创建真副窗与 SlotTransfer 请求，并释放降噪抑制。
    let commit = coord.commit_tab_drag();
    match commit {
        WorkspaceDragCommit::TearOutNewWindow(req) => {
            assert_eq!(req.source_window, WorkspaceWindowId::new(1));
            assert_eq!(req.slot_id, main_slots[0]);
            assert_eq!(req.candidate, DockCandidate::TearOut);
            assert!(req.launch_token.is_some());
            assert!(req.desired_window_bounds.is_some());
        }
        other => panic!("expected TearOutNewWindow commit, got {other:?}"),
    }
    assert!(!coord.is_hover_preview_suppressed());

    // 真实指针松手同步清理外壳拖拽状态与降噪抑制。
    rt.pointer_up(after_threshold, PointerButton::Left);
    rt.frame(1.0 / 60.0);
    assert!(!rt.app().shell.borrow().is_hover_preview_suppressed());
}

#[test]
fn ctrl_copy_singleton_alt_nest_and_wheel_arrow_level_navigation_with_72dp_reset() {
    // 构造含 2 层嵌套的工作区以便验证滚轮与四方向键层级切换及面包屑联动。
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

    // 1. 普通标签按住 Ctrl：展示 `+ Copy` 角标与 Copy 色调。
    let mut coord = WorkspaceDragCoordinator::new();
    let u_copy = coord
        .begin_tab_drag(
            TabDragStartParams {
                source_window: WorkspaceWindowId::new(1),
                slot_id: top_slots[0],
                tab_title: "Doc 1".to_owned(),
                is_singleton: false,
                all_singletons: false,
                pinned: false,
                press_cursor: Point2D::new(80.0, 18.0),
                current_cursor: Point2D::new(250.0, 300.0),
                modifiers: WorkspaceDragModifiers {
                    ctrl: true,
                    alt: false,
                    shift: false,
                },
                tear_out_size: None,
                now_ms: 0,
                dpi_scale: 1.0,
            },
            vec![desc.clone()],
        )
        .expect("begin copy drag");
    let copy_hud = u_copy
        .ghost_directive
        .as_ref()
        .and_then(|g| g.hud_layout.as_ref())
        .expect("copy hud");
    assert_eq!(copy_hud.badge_label.as_deref(), Some("+ Copy"));
    assert_eq!(copy_hud.tone, DragHudTone::Copy);

    // 2. 滚轮与四方向键在多层嵌套间切换并同步面包屑高亮与预测布局。
    let initial_bc = u_copy.breadcrumb.expect("breadcrumb");
    assert!(initial_bc.total_levels >= 2);
    assert_eq!(initial_bc.active_index, 0);

    let up_wheel = coord
        .step_level(LevelStep::WheelUp, 1.0 / 60.0)
        .expect("wheel up");
    assert_eq!(up_wheel.breadcrumb.as_ref().expect("bc").active_index, 1);
    let up_hud = up_wheel
        .ghost_directive
        .as_ref()
        .and_then(|g| g.hud_layout.as_ref())
        .expect("hud");
    assert!(
        up_hud
            .secondary_label
            .as_deref()
            .is_some_and(|s| s.contains('[')),
        "active level segment must be highlighted in breadcrumb"
    );

    let down_arrow = coord
        .step_level(LevelStep::ArrowDown, 1.0 / 60.0)
        .expect("arrow down");
    assert_eq!(down_arrow.breadcrumb.as_ref().expect("bc").active_index, 0);

    let left_arrow = coord
        .step_level(LevelStep::ArrowLeft, 1.0 / 60.0)
        .expect("arrow left");
    assert_eq!(left_arrow.breadcrumb.as_ref().expect("bc").active_index, 1);

    let right_arrow = coord
        .step_level(LevelStep::ArrowRight, 1.0 / 60.0)
        .expect("arrow right");
    assert_eq!(right_arrow.breadcrumb.as_ref().expect("bc").active_index, 0);

    let up_arrow = coord
        .step_level(LevelStep::ArrowUp, 1.0 / 60.0)
        .expect("arrow up");
    assert_eq!(up_arrow.breadcrumb.as_ref().expect("bc").active_index, 1);

    // 指针移动超过 72dp：自动复位回最深活跃层（active_index == 0）。
    let reset_update = coord
        .update_tab_drag(
            Point2D::new(340.0, 300.0),
            WorkspaceDragModifiers::default(),
            1.0 / 60.0,
        )
        .expect("reset after >72dp");
    assert_eq!(
        reset_update.breadcrumb.as_ref().expect("bc").active_index,
        0
    );

    // 3. Alt 嵌套：触发紫色/次级强调色胶囊（DragHudTone::Nest）与 Token::ACCENT 预览边框。
    let alt_update = coord
        .update_tab_drag(
            Point2D::new(340.0, 300.0),
            WorkspaceDragModifiers {
                ctrl: false,
                alt: true,
                shift: false,
            },
            1.0 / 60.0,
        )
        .expect("alt nest");
    let alt_hud = alt_update
        .ghost_directive
        .as_ref()
        .and_then(|g| g.hud_layout.as_ref())
        .expect("alt hud");
    assert_eq!(alt_hud.tone, DragHudTone::Nest);
    let _ = coord.commit_tab_drag();

    // 4. 单例标签按住 Ctrl：自动退化为移动并诚实提示。
    let singleton_u = coord
        .begin_tab_drag(
            TabDragStartParams {
                source_window: WorkspaceWindowId::new(1),
                slot_id: top_slots[0],
                tab_title: "Singleton".to_owned(),
                is_singleton: true,
                all_singletons: false,
                pinned: false,
                press_cursor: Point2D::new(80.0, 18.0),
                current_cursor: Point2D::new(920.0, 300.0),
                modifiers: WorkspaceDragModifiers {
                    ctrl: true,
                    alt: false,
                    shift: false,
                },
                tear_out_size: None,
                now_ms: 100,
                dpi_scale: 1.0,
            },
            vec![desc],
        )
        .expect("singleton drag");
    let shud = singleton_u
        .ghost_directive
        .as_ref()
        .and_then(|g| g.hud_layout.as_ref())
        .expect("singleton hud");
    assert!(shud.badge_label.is_none());
    assert!(shud.primary_label.contains("Singleton"));
    let commit = coord.commit_tab_drag();
    assert!(matches!(
        commit,
        WorkspaceDragCommit::SameWindowDock {
            duplicate: false,
            singleton_degraded: true,
            ..
        }
    ));
}

#[test]
fn secondary_window_translucent_debounce_and_single_vs_multi_packaging() {
    let (ws_main, _) = make_workspace(1, true, &[1, 2]);
    let (ws_sec_single, _) = make_workspace(2, false, &[77]);
    let (mut ws_sec_multi, _) = make_workspace(3, false, &[88, 89]);
    let g = ws_sec_multi.focused_group_id();
    let _ = ws_sec_multi
        .split_group(g, SplitDirection::Down, ContentId::new(90))
        .expect("split secondary");

    let mut shell_main =
        WorkspaceWindowShell::new(ws_main.clone(), WorkspaceShellConfig::default());
    let mut shell_sec =
        WorkspaceWindowShell::new(ws_sec_single.clone(), WorkspaceShellConfig::default());
    // 唯一真源 resolve_title_bar_drag_mode：单窗均走 OS 原生移动，多窗统一走 100% 不透明整窗停靠拖拽。
    assert_eq!(
        shell_main.title_bar_drag_action(),
        TitleBarDragAction::OsNativeMove
    );
    assert_eq!(
        shell_sec.title_bar_drag_action(),
        TitleBarDragAction::OsNativeMove
    );
    shell_main.set_live_window_count(2);
    shell_sec.set_live_window_count(2);
    assert_eq!(
        shell_main.title_bar_drag_action(),
        TitleBarDragAction::WholeWindowDockDrag
    );
    assert_eq!(
        shell_sec.title_bar_drag_action(),
        TitleBarDragAction::WholeWindowDockDrag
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

    // 移至自由空间松手：未命中目标窗口，仅重定位且不误合并。
    let _ = coord
        .begin_window_drag(
            WindowDragStartParams {
                source_window: WorkspaceWindowId::new(2),
                cursor: Point2D::new(1200.0, 16.0),
                window_title: "Sec Single".to_owned(),
                now_ms: 0,
                dpi_scale: 1.0,
            },
            vec![main_desc.clone(), sec_single_desc.clone()],
        )
        .expect("begin secondary");
    assert!((coord.secondary_window_opacity() - DEFAULT_SECONDARY_DRAG_OPACITY).abs() < 1e-4);
    let free_space = coord
        .update_window_drag(Point2D::new(1500.0, 300.0), 16)
        .expect("free space not armed");
    assert!(!free_space.secondary_dock_armed);
    assert!(matches!(
        coord.commit_window_drag(),
        WorkspaceDragCommit::SecondaryWindowReposition { .. }
    ));
    assert!((coord.secondary_window_opacity() - 1.0).abs() < 1e-4);

    // 已移除旧 500ms / 12dp 驻留门控：进入目标窗即刻武装 + 武装后大幅微调保持武装 + 单 Tab 拆包。
    let _ = coord
        .begin_window_drag(
            WindowDragStartParams {
                source_window: WorkspaceWindowId::new(2),
                cursor: Point2D::new(1200.0, 16.0),
                window_title: "Sec Single".to_owned(),
                now_ms: 1000,
                dpi_scale: 1.0,
            },
            vec![main_desc.clone(), sec_single_desc],
        )
        .expect("begin secondary single");
    let _ = coord.update_window_drag(Point2D::new(400.0, 300.0), 0);
    assert!(coord.is_secondary_dock_armed());
    // 武装后移动 > 100dp 选目标热区，绝不重置武装态。
    let tuned = coord
        .update_window_drag(Point2D::new(920.0, 300.0), 16)
        .expect("fine tune after arm");
    assert!(tuned.secondary_dock_armed);
    assert!(matches!(
        coord.commit_window_drag(),
        WorkspaceDragCommit::SecondaryWindowDock {
            packaging: SecondaryDockPackaging::UnwrappedSingleTab(_),
            ..
        }
    ));

    // 多 Tab/分屏副窗回靠自动包成 Nested 工作台。
    let _ = coord
        .begin_window_drag(
            WindowDragStartParams {
                source_window: WorkspaceWindowId::new(3),
                cursor: Point2D::new(1200.0, 16.0),
                window_title: "Sec Multi".to_owned(),
                now_ms: 2000,
                dpi_scale: 1.0,
            },
            vec![main_desc, sec_multi_desc],
        )
        .expect("begin secondary multi");
    let _ = coord.update_window_drag(Point2D::new(500.0, 300.0), 0);
    let _ = coord.update_window_drag(Point2D::new(504.0, 304.0), 500);
    assert!(coord.is_secondary_dock_armed());
    assert!(matches!(
        coord.commit_window_drag(),
        WorkspaceDragCommit::SecondaryWindowDock {
            packaging: SecondaryDockPackaging::WrappedNestedWorkbench(_),
            ..
        }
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
            .begin_tab_drag(
                TabDragStartParams {
                    source_window: WorkspaceWindowId::new(1),
                    slot_id: main_slots[0],
                    tab_title: "Doc 10".to_owned(),
                    is_singleton: false,
                    all_singletons: false,
                    pinned: false,
                    press_cursor: Point2D::new(80.0, 18.0),
                    current_cursor: Point2D::new(1400.0, 300.0),
                    modifiers: WorkspaceDragModifiers::default(),
                    tear_out_size: None,
                    now_ms,
                    dpi_scale: 1.0,
                },
                vec![main_desc.clone(), sec_desc.clone()],
            )
            .expect("start tab drag");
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
    assert_eq!(coord.commit_tab_drag(), WorkspaceDragCommit::NoOp);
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
fn smooth_layout_animation_and_reduced_motion_instant_snap() {
    let (ws, slots) = make_workspace(1, true, &[10, 20]);
    let desc = WorkspaceWindowDescriptor::new(
        WorkspaceWindowId::new(1),
        true,
        LayoutRect::new(0.0, 0.0, 1000.0, 600.0),
        ws,
        SnapshotLayoutMetrics::default(),
    );

    // 1. 常规动效策略：单步 16ms 产出平滑中间态，随后收敛到终态。
    let mut normal_coord = WorkspaceDragCoordinator::new();
    normal_coord.set_motion_policy(MotionPolicy::normal());
    let u_normal = normal_coord
        .begin_tab_drag(
            TabDragStartParams {
                source_window: WorkspaceWindowId::new(1),
                slot_id: slots[0],
                tab_title: "Doc 10".to_owned(),
                is_singleton: false,
                all_singletons: false,
                pinned: false,
                press_cursor: Point2D::new(80.0, 18.0),
                current_cursor: Point2D::new(920.0, 300.0),
                modifiers: WorkspaceDragModifiers::default(),
                tear_out_size: None,
                now_ms: 0,
                dpi_scale: 1.0,
            },
            vec![desc.clone()],
        )
        .expect("begin normal drag");
    let still_moving = normal_coord.step_preview_animation(1.0 / 60.0);
    assert!(still_moving, "normal motion must animate across frames");
    if let Some(LivePreviewRenderMode::SameWindowLiveContent { animated_panes, .. }) =
        normal_coord.live_preview()
    {
        assert!(animated_panes.len() >= 2);
        let p0 = &animated_panes[0];
        assert!(
            (p0.current_rect.width - p0.target_rect.width).abs() > 1.0,
            "intermediate frame should be between baseline (1000) and target (500)"
        );
    } else {
        panic!("expected live preview in normal mode: {u_normal:?}");
    }
    // 推进至收敛。
    assert!(!normal_coord.step_preview_animation(0.5));

    // 2. reduced_motion 策略：单步瞬切至终态，零中间动画帧。
    let mut reduced_coord = WorkspaceDragCoordinator::new();
    reduced_coord.set_motion_policy(MotionPolicy::reduced());
    let u_reduced = reduced_coord
        .begin_tab_drag(
            TabDragStartParams {
                source_window: WorkspaceWindowId::new(1),
                slot_id: slots[0],
                tab_title: "Doc 10".to_owned(),
                is_singleton: false,
                all_singletons: false,
                pinned: false,
                press_cursor: Point2D::new(80.0, 18.0),
                current_cursor: Point2D::new(920.0, 300.0),
                modifiers: WorkspaceDragModifiers::default(),
                tear_out_size: None,
                now_ms: 0,
                dpi_scale: 1.0,
            },
            vec![desc],
        )
        .expect("begin reduced drag");
    assert!(
        !reduced_coord.step_preview_animation(1.0 / 240.0),
        "reduced_motion must snap immediately with zero moving frames"
    );
    if let Some(LivePreviewRenderMode::SameWindowLiveContent { animated_panes, .. }) =
        u_reduced.live_preview
    {
        for pane in &animated_panes {
            assert!((pane.current_rect.x - pane.target_rect.x).abs() < 1e-3);
            assert!((pane.current_rect.y - pane.target_rect.y).abs() < 1e-3);
            assert!((pane.current_rect.width - pane.target_rect.width).abs() < 1e-3);
            assert!((pane.current_rect.height - pane.target_rect.height).abs() < 1e-3);
        }
    } else {
        panic!("expected live preview in reduced_motion mode");
    }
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
        assert!(shell_ref.live_preview_mode().is_none());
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
                            rt_a.app().shell.borrow_mut().sync_workspace_from_live_drag(
                                entry.workspace,
                                None,
                                false,
                            );
                        } else if entry.window_id == WorkspaceWindowId::new(2) {
                            shell_b.sync_workspace_from_live_drag(entry.workspace, None, false);
                        }
                    }
                }
            }
            WorkspaceShellDragCommand::Cancel { reason, .. } => {
                let _ = coord.cancel_live_tab_drag(reason);
            }
        }
    }

    assert!(
        mw.ghosts_by_purpose(GhostPurpose::TearOutPreview)
            .is_empty()
    );
    assert!(rt_a.app().shell.borrow().active_drag_hud().is_none());
    assert!(shell_b.active_drag_hud().is_none());
    assert_eq!(
        rt_a.app().shell.borrow().workspace().total_leaf_tab_count(),
        1
    );
    assert_eq!(shell_b.workspace().total_leaf_tab_count(), 2);
}
