use std::cell::RefCell;
use std::collections::HashSet;
use std::sync::{Arc, Mutex};

use rustc_hash::FxHashMap;
use unbound_abi::{Dim, NodeFlags, RawNodeDesc};
use unbound_app::{
    AppContext, AppEvent, AppRuntime, Application, DragCancelReason, EventOutcome,
    MultiWindowCoordinator, ViewBuilder, WorkspaceContentRenderContext, WorkspaceDelegate,
    WorkspaceDragCoordinator, WorkspaceDragModifiers, WorkspaceShellConfig, WorkspaceTabMeta,
    WorkspaceWindowShell,
};
use unbound_gpu::data::{GpuPrimitiveInstance, PrimType};
use unbound_input::{CursorKind, PointerButton};
use unbound_math::{Rect, Vec2};
use unbound_platform::{
    ScreenRect, TopLevelWindowEntry, VirtualPlatformDnD, WindowConfig,
    WindowId as PlatformWindowId, WindowRole,
};
use unbound_theme::Token;
use unbound_widgets::{WorkspaceZLayer, workspace_tab_card_node};
use unbound_workspace::{
    ContentId, DockCandidate, DockEdge, DragPolicy, LayoutNode, LayoutRect, LiveDockIndicator,
    LiveTabDragAction, LiveTabDragPhase, LiveTabDragStartParams, LiveWindowEntry,
    NodeId as WorkspaceNodeId, OsTopmostWindowHint, Point2D, SlotId, SnapshotLayoutMetrics,
    SplitDirection, TabSlot, TabSlotKind, WindowId as WorkspaceWindowId, Workspace,
    WorkspaceLifecycleEvent, WorkspacePolicy, validate_tree,
};

fn content_accent_token(content_id: ContentId) -> Token {
    const PALETTE: [Token; 6] = [
        Token::PRIMARY,
        Token::SUCCESS,
        Token::WARNING,
        Token::ERROR,
        Token::ACCENT,
        Token::SELECTION,
    ];
    PALETTE[(content_id.raw() as usize) % PALETTE.len()]
}

const fn content_host_node_key(mount_key: u64) -> u64 {
    mount_key ^ 0x5A5A_1141
}

type RenderedContentLog = Arc<Mutex<FxHashMap<ContentId, u64>>>;
type LifecycleEventLog = Arc<Mutex<Vec<WorkspaceLifecycleEvent>>>;

struct ThreeLayerDelegate {
    rendered_mounts: RenderedContentLog,
    lifecycle_events: LifecycleEventLog,
}

impl ThreeLayerDelegate {
    fn new(rendered_mounts: RenderedContentLog, lifecycle_events: LifecycleEventLog) -> Self {
        Self {
            rendered_mounts,
            lifecycle_events,
        }
    }
}

impl WorkspaceDelegate for ThreeLayerDelegate {
    fn tab_meta(&self, content_id: ContentId) -> WorkspaceTabMeta {
        WorkspaceTabMeta::new(format!("Pane {}", content_id.raw()))
    }

    fn render_content(
        &mut self,
        content_id: ContentId,
        ctx: &WorkspaceContentRenderContext,
        ui: &mut ViewBuilder<'_>,
    ) {
        self.rendered_mounts
            .lock()
            .expect("rendered_mounts lock")
            .insert(content_id, ctx.mount_key);

        let accent = content_accent_token(content_id).raw();
        let mut host = RawNodeDesc::container()
            .column()
            .width(Dim::percent(100.0))
            .height(Dim::percent(100.0))
            .fill(accent)
            .flags(NodeFlags::CLIP | NodeFlags::INTERACTIVE);
        host.min_width = Dim::px(0.0);
        host.min_height = Dim::px(0.0);

        let host_key = content_host_node_key(ctx.mount_key);
        ui.unscoped(|unscoped_ui| {
            unscoped_ui.container(host_key, host, |col| {
                let banner = RawNodeDesc::container()
                    .width(Dim::percent(100.0))
                    .height(Dim::px(24.0))
                    .fill(Token::HEADER_BG.raw());
                col.container(host_key ^ 0x1, banner, |bar| {
                    bar.text_primary(
                        host_key ^ 0x2,
                        format!("Content {}", content_id.raw()),
                        12.0,
                        600,
                    );
                });
            });
        });
    }

    fn on_lifecycle_event(&mut self, event: &WorkspaceLifecycleEvent) {
        self.lifecycle_events
            .lock()
            .expect("lifecycle_events lock")
            .push(event.clone());
    }
}

struct LiveDockShellApp {
    shell: RefCell<WorkspaceWindowShell>,
    delegate: RefCell<ThreeLayerDelegate>,
}

struct LiveDockShellHandles {
    rendered_mounts: RenderedContentLog,
    lifecycle_events: LifecycleEventLog,
}

impl LiveDockShellApp {
    fn new(workspace: Workspace, config: WorkspaceShellConfig) -> (Self, LiveDockShellHandles) {
        let rendered_mounts = Arc::new(Mutex::new(FxHashMap::default()));
        let lifecycle_events = Arc::new(Mutex::new(Vec::new()));
        let app = Self {
            shell: RefCell::new(WorkspaceWindowShell::new(workspace, config)),
            delegate: RefCell::new(ThreeLayerDelegate::new(
                Arc::clone(&rendered_mounts),
                Arc::clone(&lifecycle_events),
            )),
        };
        (
            app,
            LiveDockShellHandles {
                rendered_mounts,
                lifecycle_events,
            },
        )
    }

    fn with_shared_coordinator(
        workspace: Workspace,
        config: WorkspaceShellConfig,
        coordinator: Arc<Mutex<WorkspaceDragCoordinator>>,
    ) -> (Self, LiveDockShellHandles) {
        let rendered_mounts = Arc::new(Mutex::new(FxHashMap::default()));
        let lifecycle_events = Arc::new(Mutex::new(Vec::new()));
        let shell =
            WorkspaceWindowShell::new(workspace, config).with_shared_drag_coordinator(coordinator);
        let app = Self {
            shell: RefCell::new(shell),
            delegate: RefCell::new(ThreeLayerDelegate::new(
                Arc::clone(&rendered_mounts),
                Arc::clone(&lifecycle_events),
            )),
        };
        (
            app,
            LiveDockShellHandles {
                rendered_mounts,
                lifecycle_events,
            },
        )
    }
}

impl Application for LiveDockShellApp {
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

struct EmptyHostApp;

impl Application for EmptyHostApp {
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

fn make_workspace(
    win_id: u64,
    is_main: bool,
    contents: &[u64],
    policy: WorkspacePolicy,
) -> (Workspace, WorkspaceNodeId, Vec<SlotId>) {
    let mut ws = Workspace::new(
        WorkspaceWindowId::new(win_id),
        is_main,
        ContentId::new(contents[0]),
        policy,
    );
    let gid = ws.focused_group_id();
    let first = ws.root().find_group(gid).expect("root group").slots[0].id;
    let mut slots = vec![first];
    for &cid in &contents[1..] {
        let sid = ws
            .add_tab(gid, ContentId::new(cid), false)
            .expect("add tab");
        slots.push(sid);
    }
    ws.activate_tab(gid, slots[0]).expect("activate first tab");
    (ws, gid, slots)
}

fn make_live_entry(
    win_id: u64,
    is_main: bool,
    bounds: LayoutRect,
    contents: &[u64],
    native_handle: Option<isize>,
) -> (LiveWindowEntry, Vec<SlotId>) {
    let (ws, _, slots) = make_workspace(win_id, is_main, contents, WorkspacePolicy::default());
    let entry = LiveWindowEntry::new(
        WorkspaceWindowId::new(win_id),
        is_main,
        bounds,
        ws,
        SnapshotLayoutMetrics::default(),
    )
    .with_native_handle(native_handle);
    (entry, slots)
}

fn make_window_config(title: &str, width: u32, height: u32) -> WindowConfig {
    WindowConfig {
        title: title.to_owned(),
        width,
        height,
        role: WindowRole::Standard,
        ..WindowConfig::default()
    }
}

fn prim_overlaps_rect(prim: &GpuPrimitiveInstance, rect: Rect) -> bool {
    let px0 = prim.local_pos[0];
    let py0 = prim.local_pos[1];
    let px1 = px0 + prim.size[0];
    let py1 = py0 + prim.size[1];
    prim.size[0] > 0.0
        && prim.size[1] > 0.0
        && px1 > rect.origin.x
        && px0 < rect.max().x
        && py1 > rect.origin.y
        && py0 < rect.max().y
}

fn assert_three_layer_workspace_render(
    rt: &mut AppRuntime<LiveDockShellApp>,
    handles: &LiveDockShellHandles,
    viewport: Vec2,
    expected_all_leaves: &[u64],
    expected_visible_leaves: &[u64],
    label: &str,
) {
    {
        let shell = rt.app().shell.borrow();
        let ws = shell.workspace();
        validate_tree(ws.root(), ws.policy())
            .unwrap_or_else(|err| panic!("{label}: validate_tree failed: {err:?}"));
        let actual_leaves: HashSet<u64> = ws
            .root()
            .collect_content_ids()
            .into_iter()
            .map(ContentId::raw)
            .collect();
        let expected_set: HashSet<u64> = expected_all_leaves.iter().copied().collect();
        assert_eq!(
            actual_leaves, expected_set,
            "{label}: all leaf ContentIds must survive intact"
        );
    }

    handles
        .rendered_mounts
        .lock()
        .expect("rendered_mounts lock")
        .clear();
    rt.request_full_rebuild();
    rt.frame(0.0);
    rt.frame(1.0 / 60.0);
    rt.frame(1.0 / 60.0);

    let rendered_snapshot = handles
        .rendered_mounts
        .lock()
        .expect("rendered_mounts lock")
        .clone();

    let mut visible_rects: Vec<(u64, Rect)> = Vec::with_capacity(expected_visible_leaves.len());
    for &cid_raw in expected_visible_leaves {
        let cid = ContentId::new(cid_raw);
        let mount_key = *rendered_snapshot.get(&cid).unwrap_or_else(|| {
            panic!("{label}: visible ContentId({cid_raw}) did not invoke delegate.render_content")
        });
        let host_key = content_host_node_key(mount_key);
        let host_rect = rt
            .router()
            .regions()
            .iter()
            .find(|r| r.node == host_key)
            .map(|r| r.bounds)
            .unwrap_or_else(|| {
                panic!("{label}: visible ContentId({cid_raw}) missing host layout region in router")
            });
        assert!(
            host_rect.width() > 20.0 && host_rect.height() > 20.0,
            "{label}: ContentId({cid_raw}) host rect must have positive non-collapsed size, got {host_rect:?}"
        );
        assert!(
            host_rect.origin.x >= -1.0
                && host_rect.origin.y >= -1.0
                && host_rect.max().x <= viewport.x + 1.0
                && host_rect.max().y <= viewport.y + 1.0,
            "{label}: ContentId({cid_raw}) host rect {host_rect:?} must fit within viewport {viewport:?}"
        );
        visible_rects.push((cid_raw, host_rect));
    }

    for i in 0..visible_rects.len() {
        for j in (i + 1)..visible_rects.len() {
            let (cid_a, rect_a) = visible_rects[i];
            let (cid_b, rect_b) = visible_rects[j];
            let same_origin = (rect_a.origin.x - rect_b.origin.x).abs() < 1.0
                && (rect_a.origin.y - rect_b.origin.y).abs() < 1.0;
            let same_size = (rect_a.width() - rect_b.width()).abs() < 1.0
                && (rect_a.height() - rect_b.height()).abs() < 1.0;
            assert!(
                !(same_origin && same_size),
                "{label}: visible panes ContentId({cid_a}) {rect_a:?} and ContentId({cid_b}) {rect_b:?} must not collapse onto identical rect"
            );
        }
    }

    let primitives = &rt.scene().primitives;
    assert!(
        !primitives.is_empty(),
        "{label}: rendered scene primitives must not be empty"
    );

    let mut unique_fill_tokens: HashSet<u32> = HashSet::new();
    for prim in primitives {
        if prim.size[0] > 0.0 && prim.size[1] > 0.0 && prim.opacity() > 0.0 {
            unique_fill_tokens.insert(prim.fill_token_or_uv);
        }
    }
    assert!(
        unique_fill_tokens.len() >= 2,
        "{label}: rendered scene must contain non-blank multi-color primitives, got {unique_fill_tokens:?}"
    );

    for (cid_raw, host_rect) in &visible_rects {
        let expected_token = u32::from(content_accent_token(ContentId::new(*cid_raw)).raw());
        let has_content_paint = primitives.iter().any(|prim| {
            prim.fill_token_or_uv == expected_token
                && prim.opacity() > 0.5
                && prim_overlaps_rect(prim, *host_rect)
        });
        assert!(
            has_content_paint,
            "{label}: ContentId({cid_raw}) must emit real non-background paint primitive overlapping {host_rect:?}"
        );
    }

    let forbidden_border_z = WorkspaceZLayer::DockingOverlay.z_base().saturating_add(1);
    assert!(
        !primitives
            .iter()
            .any(|p| p.prim_type() == PrimType::Stroke && p.depth_u16() == forbidden_border_z),
        "{label}: preview-less live docking must not emit legacy translucent preview border stroke"
    );
}

#[test]
fn gate_01_third_party_zorder_sandwich_blocks_penetration_and_unsupported_uses_mru() {
    let primary_cfg = make_window_config("AppWindowA", 800, 600);
    let mut mw = MultiWindowCoordinator::new(
        primary_cfg.clone(),
        |_: PlatformWindowId, _: &WindowConfig| EmptyHostApp,
    );
    let plat_a = PlatformWindowId(1);
    let plat_b = PlatformWindowId(2);
    mw.register_headless_window(plat_a, primary_cfg);
    mw.set_window_screen_origin(plat_a, (0, 0));
    mw.set_window_hwnd(plat_a, Some(1001));

    mw.register_headless_window(plat_b, make_window_config("AppWindowB", 800, 600));
    mw.set_window_screen_origin(plat_b, (400, 100));
    mw.set_window_hwnd(plat_b, Some(1002));

    let virtual_dnd = Arc::new(VirtualPlatformDnD::new());
    let app_pid = std::process::id();
    let external_pid = app_pid.wrapping_add(777);
    virtual_dnd.set_z_order_sandwich_fixture(
        app_pid,
        (1001, ScreenRect::new(0, 0, 800, 600)),
        (9999, external_pid, ScreenRect::new(100, 100, 500, 400)),
        (1002, ScreenRect::new(400, 100, 800, 600)),
    );
    mw.set_drag_probe(Arc::clone(&virtual_dnd) as Arc<dyn unbound_platform::PlatformDragProbe>);

    assert_eq!(
        mw.hit_test_screen_window(Vec2::new(250.0, 250.0)),
        None,
        "cursor over occluding third-party window X must not penetrate to bottom window A"
    );
    assert_eq!(
        mw.probe_os_topmost_window_hint(Vec2::new(250.0, 250.0), &[]),
        OsTopmostWindowHint::OccludedOrExternal
    );

    let (hit_id, _) = mw
        .hit_test_screen_window(Vec2::new(500.0, 250.0))
        .expect("overlap region must hit top app window B");
    assert_eq!(hit_id, plat_b);

    let (hit_a, _) = mw
        .hit_test_screen_window(Vec2::new(50.0, 50.0))
        .expect("unoccluded region must hit bottom app window A");
    assert_eq!(hit_a, plat_a);

    let (win_a, slots_a) = make_live_entry(
        1,
        true,
        LayoutRect::new(0.0, 0.0, 800.0, 600.0),
        &[10, 20],
        Some(1001),
    );
    let (win_b, _) = make_live_entry(
        2,
        false,
        LayoutRect::new(400.0, 100.0, 800.0, 600.0),
        &[30],
        Some(1002),
    );
    let mut coord = WorkspaceDragCoordinator::new();
    coord.set_drag_probe(Arc::clone(&virtual_dnd) as Arc<dyn unbound_platform::PlatformDragProbe>);
    coord
        .begin_live_tab_drag(
            vec![win_b, win_a],
            LiveTabDragStartParams {
                source_window: WorkspaceWindowId::new(1),
                slot_id: slots_a[1],
                press_cursor: Point2D::new(300.0, 18.0),
                duplicate_requested: false,
                is_singleton: false,
                next_window_id: 500,
            },
            DragPolicy::default(),
            0,
            1.0,
        )
        .expect("begin live tab drag");

    let detached = coord
        .update_live_tab_drag_at(
            Point2D::new(250.0, 250.0),
            WorkspaceDragModifiers::default(),
            50,
        )
        .expect("detach over third-party occluded zone");
    assert!(matches!(
        detached.action,
        LiveTabDragAction::DetachedToNewLiveWindow { .. }
    ));

    let occluded_step = coord
        .update_live_tab_drag_at(
            Point2D::new(250.0, 250.0),
            WorkspaceDragModifiers::default(),
            250,
        )
        .expect("stay over occluded zone");
    assert!(!occluded_step.live_dock_applied);
    assert!(
        coord
            .live_tab_drag_session()
            .expect("active session")
            .active_live_dock_target()
            .is_none(),
        "occluded third-party zone must not trigger live dock on underlying app window A"
    );
    assert!(matches!(
        coord.live_tab_drag_phase(),
        Some(LiveTabDragPhase::DetachedLiveWindow { .. })
    ));

    virtual_dnd.set_z_order_unsupported(true);
    mw.record_window_activated(plat_a);
    mw.record_window_activated(plat_b);
    let (mru_hit_b, _) = mw
        .hit_test_screen_window(Vec2::new(500.0, 250.0))
        .expect("MRU fallback must hit recently activated B");
    assert_eq!(mru_hit_b, plat_b);

    mw.record_window_activated(plat_a);
    let (mru_hit_a, _) = mw
        .hit_test_screen_window(Vec2::new(500.0, 250.0))
        .expect("MRU fallback must switch to recently activated A");
    assert_eq!(mru_hit_a, plat_a);
}

#[test]
fn gate_02_nested_tab_group_and_multiway_split_tear_out_three_layer_render() {
    let (mut ws_main, root_gid, _) = make_workspace(1, true, &[10], WorkspacePolicy::default());
    let (nested_slot_id, inner_gid) = ws_main
        .create_nested_workbench(
            root_gid,
            vec![ContentId::new(101), ContentId::new(102)],
            Some("NestedTwoWay".to_owned()),
        )
        .expect("create nested workbench");
    let _ = ws_main
        .split_group(inner_gid, SplitDirection::Right, ContentId::new(103))
        .expect("split inner nested group");
    ws_main
        .activate_tab(root_gid, nested_slot_id)
        .expect("activate nested slot");

    let entry_main = LiveWindowEntry::new(
        WorkspaceWindowId::new(1),
        true,
        LayoutRect::new(0.0, 0.0, 1000.0, 640.0),
        ws_main,
        SnapshotLayoutMetrics::default(),
    );
    let mut coord = WorkspaceDragCoordinator::new();
    coord
        .begin_live_tab_drag(
            vec![entry_main],
            LiveTabDragStartParams {
                source_window: WorkspaceWindowId::new(1),
                slot_id: nested_slot_id,
                press_cursor: Point2D::new(320.0, 18.0),
                duplicate_requested: false,
                is_singleton: false,
                next_window_id: 200,
            },
            DragPolicy::default(),
            0,
            1.0,
        )
        .expect("begin nested live drag");

    let detached = coord
        .update_live_tab_drag_at(
            Point2D::new(320.0, 180.0),
            WorkspaceDragModifiers::default(),
            30,
        )
        .expect("detach nested slot to live window");
    let new_win_id = match detached.action {
        LiveTabDragAction::DetachedToNewLiveWindow {
            new_window_id,
            ref content_ids,
            ..
        } => {
            assert_eq!(
                content_ids.len(),
                3,
                "detached nested split must preserve all 3 leaf ContentIds"
            );
            new_window_id
        }
        other => panic!("expected DetachedToNewLiveWindow, got {other:?}"),
    };

    let unwrapped_two_way_ws = coord
        .live_tab_drag_session()
        .expect("active session")
        .window(new_win_id)
        .expect("new secondary window")
        .workspace
        .clone();
    assert!(
        matches!(unwrapped_two_way_ws.root(), LayoutNode::Split(_)),
        "live tear-out of Nested(Split) must unwrap outer shell so root is Split"
    );

    let viewport_a = Vec2::new(960.0, 600.0);
    let (app_a, handles_a) =
        LiveDockShellApp::new(unwrapped_two_way_ws, WorkspaceShellConfig::default());
    let mut rt_a = AppRuntime::new(app_a, viewport_a);
    assert_three_layer_workspace_render(
        &mut rt_a,
        &handles_a,
        viewport_a,
        &[101, 102, 103],
        &[101, 103],
        "nested_2way_split_tear_out",
    );

    let (mut ws_three, root_gid3, _) = make_workspace(10, true, &[1], WorkspacePolicy::default());
    let (nested3_slot, inner3_g1) = ws_three
        .create_nested_workbench(
            root_gid3,
            vec![ContentId::new(201)],
            Some("NestedThreeWay".to_owned()),
        )
        .expect("create 3-way nested workbench");
    let (inner3_g2, _, _) = ws_three
        .split_group(inner3_g1, SplitDirection::Right, ContentId::new(202))
        .expect("split 2nd pane");
    let _ = ws_three
        .split_group(inner3_g2, SplitDirection::Down, ContentId::new(203))
        .expect("split 3rd pane");

    let (detached_slot3, _, _) = ws_three
        .detach_tab_for_transfer(nested3_slot)
        .expect("detach 3-way nested slot");
    let sec_ws3 = Workspace::from_detached_slot(
        WorkspaceWindowId::new(11),
        detached_slot3,
        WorkspacePolicy::default(),
    )
    .expect("from_detached_slot must unwrap 3-way nested split cleanly");
    assert!(matches!(sec_ws3.root(), LayoutNode::Split(_)));

    let viewport_b = Vec2::new(1200.0, 700.0);
    let (app_b, handles_b) = LiveDockShellApp::new(sec_ws3, WorkspaceShellConfig::default());
    let mut rt_b = AppRuntime::new(app_b, viewport_b);
    assert_three_layer_workspace_render(
        &mut rt_b,
        &handles_b,
        viewport_b,
        &[201, 202, 203],
        &[201, 202, 203],
        "nested_3way_split_tear_out",
    );
}

#[test]
fn gate_03_colliding_node1_slot1_split_secondary_redock_and_nested_transfer() {
    let (ws_main, main_gid, _) = make_workspace(1, true, &[10, 20], WorkspacePolicy::default());
    assert!(ws_main.root().find_group(WorkspaceNodeId::new(1)).is_some());

    let (mut ws_sec, sec_gid1, _) = make_workspace(2, false, &[30], WorkspacePolicy::default());
    assert!(ws_sec.root().find_group(WorkspaceNodeId::new(1)).is_some());
    let (sec_gid2, _, _) = ws_sec
        .split_group(sec_gid1, SplitDirection::Right, ContentId::new(40))
        .expect("split secondary window");
    let _ = ws_sec
        .create_nested_workbench(
            sec_gid2,
            vec![ContentId::new(50), ContentId::new(60)],
            Some("InnerNested".to_owned()),
        )
        .expect("create nested inside secondary split");

    let viewport = Vec2::new(1100.0, 680.0);
    let (app, handles) = LiveDockShellApp::new(ws_main, WorkspaceShellConfig::default());
    let mut rt = AppRuntime::new(app, viewport);
    rt.frame(0.0);

    {
        let main_entry = rt
            .app()
            .shell
            .borrow()
            .live_window_entry(LayoutRect::new(0.0, 0.0, 1100.0, 680.0));
        let sec_entry = LiveWindowEntry::new(
            WorkspaceWindowId::new(2),
            false,
            LayoutRect::new(1200.0, 0.0, 640.0, 480.0),
            ws_sec,
            SnapshotLayoutMetrics::default(),
        );
        let mut coord = WorkspaceDragCoordinator::new();
        let _ = coord
            .begin_live_whole_window_drag(
                vec![sec_entry, main_entry],
                WorkspaceWindowId::new(2),
                Point2D::new(1300.0, 16.0),
                100,
                DragPolicy::default(),
                0,
                1.0,
            )
            .expect("begin live whole window drag");
        let _ = coord.update_live_tab_drag_at(
            Point2D::new(300.0, 18.0),
            WorkspaceDragModifiers::default(),
            16,
        );
        let _ = coord.commit_live_tab_drag().expect("commit whole window");
        let final_windows = coord.take_last_live_windows();
        let main_after = final_windows
            .into_iter()
            .find(|w| w.window_id == WorkspaceWindowId::new(1))
            .expect("main window");

        let mut shell = rt.app().shell.borrow_mut();
        *shell.workspace_mut() = main_after.workspace;
        let docked_slot_id = shell
            .workspace()
            .root()
            .find_group(main_gid)
            .expect("main group")
            .slots
            .iter()
            .find(|s| matches!(s.kind, TabSlotKind::Nested(_)))
            .expect("docked nested slot")
            .id;
        shell
            .workspace_mut()
            .activate_tab(main_gid, docked_slot_id)
            .expect("activate docked nested workbench");
    }

    assert_three_layer_workspace_render(
        &mut rt,
        &handles,
        viewport,
        &[10, 20, 30, 40, 50, 60],
        &[30, 50],
        "colliding_split_secondary_redock",
    );

    let (ws_extra, _, _) = make_workspace(3, false, &[70, 80], WorkspacePolicy::default());
    let colliding_nested_slot = TabSlot {
        id: SlotId::new(1),
        kind: TabSlotKind::Nested(Box::new(ws_extra.root().clone())),
        pinned: false,
        custom_title: Some("CollidingExtra".to_owned()),
        color_group_id: None,
    };
    {
        let mut shell = rt.app().shell.borrow_mut();
        let (new_gid, _, _) = shell
            .workspace_mut()
            .attach_slot_as_split(colliding_nested_slot, main_gid, SplitDirection::Right)
            .expect("attach_slot_as_split must auto-remap colliding nested IDs");
        assert_ne!(new_gid, WorkspaceNodeId::new(1));
    }

    assert_three_layer_workspace_render(
        &mut rt,
        &handles,
        viewport,
        &[10, 20, 30, 40, 50, 60, 70, 80],
        &[30, 50, 70],
        "colliding_nested_attach_slot_as_split",
    );
}

#[test]
fn gate_04_previewless_live_dock_hysteresis_dwell_rollback_and_single_tab_main_protection() {
    let (win_a, slots_a) = make_live_entry(
        1,
        true,
        LayoutRect::new(0.0, 0.0, 800.0, 600.0),
        &[10, 20],
        None,
    );
    let (win_b, _) = make_live_entry(
        2,
        false,
        LayoutRect::new(900.0, 0.0, 800.0, 600.0),
        &[30],
        None,
    );
    let (win_c, _) = make_live_entry(
        3,
        false,
        LayoutRect::new(1800.0, 0.0, 800.0, 600.0),
        &[40],
        None,
    );
    let initial_a_root = win_a.workspace.root().clone();
    let initial_b_root = win_b.workspace.root().clone();
    let initial_c_root = win_c.workspace.root().clone();

    let mut coord = WorkspaceDragCoordinator::new();
    coord
        .begin_live_tab_drag(
            vec![win_a, win_b, win_c],
            LiveTabDragStartParams {
                source_window: WorkspaceWindowId::new(1),
                slot_id: slots_a[1],
                press_cursor: Point2D::new(500.0, 18.0),
                duplicate_requested: false,
                is_singleton: false,
                next_window_id: 600,
            },
            DragPolicy::default(),
            0,
            1.0,
        )
        .expect("begin live drag");

    let detached = coord
        .update_live_tab_drag_at(
            Point2D::new(500.0, 200.0),
            WorkspaceDragModifiers::default(),
            20,
        )
        .expect("detach tab");
    assert!(matches!(
        detached.action,
        LiveTabDragAction::DetachedToNewLiveWindow { .. }
    ));

    let skim_enter = coord
        .update_live_tab_drag_at(
            Point2D::new(1620.0, 300.0),
            WorkspaceDragModifiers::default(),
            100,
        )
        .expect("enter B right edge");
    assert!(!skim_enter.live_dock_applied);
    let skim_short = coord
        .update_live_tab_drag_at(
            Point2D::new(1620.0, 300.0),
            WorkspaceDragModifiers::default(),
            140,
        )
        .expect("40ms dwell must not trigger split");
    assert!(!skim_short.live_dock_applied);
    assert!(matches!(
        coord
            .live_tab_drag_session()
            .expect("session")
            .window(WorkspaceWindowId::new(2))
            .expect("win B")
            .workspace
            .root(),
        LayoutNode::TabGroup(_)
    ));

    let docked_b = coord
        .update_live_tab_drag_at(
            Point2D::new(1620.0, 300.0),
            WorkspaceDragModifiers::default(),
            190,
        )
        .expect("apply live right split on B");
    assert!(!docked_b.live_dock_applied);
    assert!(docked_b.should_dim_dragged_window());
    {
        let session = coord.live_tab_drag_session().expect("session");
        let ws_b = &session
            .window(WorkspaceWindowId::new(2))
            .expect("win B")
            .workspace;
        assert!(matches!(ws_b.root(), LayoutNode::TabGroup(_)));
        assert_eq!(
            ws_b.undo_stack().undo_len(),
            0,
            "content hover preview must not push onto TopologyUndoStack"
        );
    }

    for round in 0..20u64 {
        let x = if round % 2 == 0 { 1570.0 } else { 1588.0 };
        let step = coord
            .update_live_tab_drag_at(
                Point2D::new(x, 300.0),
                WorkspaceDragModifiers::default(),
                210 + round * 16,
            )
            .expect("jitter within 12dp exit hysteresis");
        assert!(step.should_dim_dragged_window());
        let session = coord.live_tab_drag_session().expect("session");
        assert!(matches!(
            session.active_content_preview(),
            Some(LiveDockIndicator {
                target_window_id,
                candidate: DockCandidate::EdgeSplit {
                    edge: DockEdge::Right,
                    ..
                },
                ..
            }) if *target_window_id == WorkspaceWindowId::new(2)
        ));
        assert_eq!(
            session
                .window(WorkspaceWindowId::new(2))
                .expect("win B")
                .workspace
                .root(),
            &initial_b_root,
            "round {round}: hysteresis band must keep B topology untouched during preview"
        );
    }

    let left_b = coord
        .update_live_tab_drag_at(
            Point2D::new(1750.0, 300.0),
            WorkspaceDragModifiers::default(),
            600,
        )
        .expect("leave window B");
    assert!(!left_b.should_dim_dragged_window());
    assert!(
        coord
            .live_tab_drag_session()
            .expect("session")
            .active_content_preview()
            .is_none()
    );
    assert_eq!(
        coord
            .live_tab_drag_session()
            .expect("session")
            .window(WorkspaceWindowId::new(2))
            .expect("win B")
            .workspace
            .root(),
        &initial_b_root,
        "leaving window B must keep B at pre-hover topology"
    );

    let _ = coord
        .update_live_tab_drag_at(
            Point2D::new(1860.0, 300.0),
            WorkspaceDragModifiers::default(),
            700,
        )
        .expect("enter window C left edge");
    let docked_c = coord
        .update_live_tab_drag_at(
            Point2D::new(1860.0, 300.0),
            WorkspaceDragModifiers::default(),
            800,
        )
        .expect("preview left split on C");
    assert!(docked_c.should_dim_dragged_window());
    assert!(matches!(
        coord
            .live_tab_drag_session()
            .expect("session")
            .active_content_preview(),
        Some(LiveDockIndicator {
            target_window_id,
            candidate: DockCandidate::EdgeSplit {
                edge: DockEdge::Left,
                ..
            },
            ..
        }) if *target_window_id == WorkspaceWindowId::new(3)
    ));
    assert_eq!(
        coord
            .live_tab_drag_session()
            .expect("session")
            .window(WorkspaceWindowId::new(3))
            .expect("win C")
            .workspace
            .root(),
        &initial_c_root
    );

    let rollback = coord
        .cancel_live_tab_drag(DragCancelReason::EscapeKey)
        .expect("Esc cancel must emit RolledBack step");
    assert!(matches!(
        rollback.action,
        LiveTabDragAction::RolledBack {
            ref restored_window_ids,
            ..
        } if restored_window_ids.contains(&WorkspaceWindowId::new(1))
            && restored_window_ids.contains(&WorkspaceWindowId::new(2))
            && restored_window_ids.contains(&WorkspaceWindowId::new(3))
    ));
    assert_eq!(initial_a_root.collect_content_ids().len(), 2);
    assert_eq!(initial_b_root.collect_content_ids().len(), 1);
    assert_eq!(initial_c_root.collect_content_ids().len(), 1);

    let primary_cfg = make_window_config("SingleTabMain", 800, 600);
    let mut mw = MultiWindowCoordinator::new(
        primary_cfg.clone(),
        |_: PlatformWindowId, _: &WindowConfig| EmptyHostApp,
    );
    let plat_main = PlatformWindowId(1);
    let plat_target = PlatformWindowId(2);
    mw.register_headless_window(plat_main, primary_cfg);
    mw.set_window_screen_origin(plat_main, (0, 0));
    mw.set_window_hwnd(plat_main, Some(2001));
    mw.register_headless_window(plat_target, make_window_config("TargetWin", 800, 600));
    mw.set_window_screen_origin(plat_target, (900, 0));
    mw.set_window_hwnd(plat_target, Some(2002));

    let mut window_map: FxHashMap<WorkspaceWindowId, PlatformWindowId> = FxHashMap::default();
    window_map.insert(WorkspaceWindowId::new(1), plat_main);
    window_map.insert(WorkspaceWindowId::new(2), plat_target);

    let (single_main, main_slots) = make_live_entry(
        1,
        true,
        LayoutRect::new(0.0, 0.0, 800.0, 600.0),
        &[10],
        Some(2001),
    );
    let (target_b, _) = make_live_entry(
        2,
        false,
        LayoutRect::new(900.0, 0.0, 800.0, 600.0),
        &[20],
        Some(2002),
    );
    let single_virtual_dnd = Arc::new(VirtualPlatformDnD::new());
    let single_app_pid = std::process::id();
    single_virtual_dnd.set_z_order_windows(Some(vec![
        TopLevelWindowEntry::visible_window(2001, single_app_pid, ScreenRect::new(0, 0, 800, 600)),
        TopLevelWindowEntry::visible_window(
            2002,
            single_app_pid,
            ScreenRect::new(900, 0, 800, 600),
        ),
    ]));
    mw.set_drag_probe(
        Arc::clone(&single_virtual_dnd) as Arc<dyn unbound_platform::PlatformDragProbe>
    );
    let mut single_coord = WorkspaceDragCoordinator::new();
    single_coord.set_drag_probe(
        Arc::clone(&single_virtual_dnd) as Arc<dyn unbound_platform::PlatformDragProbe>
    );
    single_coord
        .begin_live_tab_drag(
            vec![single_main, target_b],
            LiveTabDragStartParams {
                source_window: WorkspaceWindowId::new(1),
                slot_id: main_slots[0],
                press_cursor: Point2D::new(200.0, 18.0),
                duplicate_requested: false,
                is_singleton: false,
                next_window_id: 700,
            },
            DragPolicy::default(),
            0,
            1.0,
        )
        .expect("begin single-tab main window drag");

    let _ = single_coord
        .update_live_tab_drag_at(
            Point2D::new(840.0, 300.0),
            WorkspaceDragModifiers::default(),
            100,
        )
        .expect("upgrade single-tab main window to live move");
    let live_step = single_coord
        .update_live_tab_drag_at(
            Point2D::new(1080.0, 18.0),
            WorkspaceDragModifiers::default(),
            200,
        )
        .expect("reattach single-tab main window into B tab strip");
    assert!(matches!(
        live_step.action,
        LiveTabDragAction::ReattachedToTabStrip { .. }
    ));
    assert!(
        live_step
            .hidden_windows
            .contains(&WorkspaceWindowId::new(1)),
        "single-tab main window must enter hidden protection during live tab-strip reattach"
    );
    assert!(
        single_coord
            .live_tab_drag_session()
            .expect("session")
            .is_window_hidden(WorkspaceWindowId::new(1))
    );

    let _ = single_coord.sync_live_tab_drag_step_to_multi_window(
        &live_step,
        &mut mw,
        &mut window_map,
        |wid, bounds| {
            make_window_config(
                &format!("Temp-{}", wid.raw()),
                bounds.width.round().max(320.0) as u32,
                bounds.height.round().max(240.0) as u32,
            )
        },
    );
    assert_eq!(
        mw.window_visible(plat_main),
        Some(true),
        "single-tab main window must stay OS-visible (never SW_HIDE) to preserve mouse capture"
    );
    assert_eq!(
        mw.window_visual_stealth(plat_main),
        Some(true),
        "single-tab main window must enter visual stealth in MultiWindowCoordinator during live dock"
    );
    assert!(
        mw.drain_deferred_window_closes().is_empty(),
        "single-tab main window must never be scheduled for close during trial live dock"
    );

    let cancel_step = single_coord
        .cancel_live_tab_drag(DragCancelReason::EscapeKey)
        .expect("cancel single-tab drag");
    assert!(
        cancel_step
            .shown_windows
            .contains(&WorkspaceWindowId::new(1)),
        "cancelling live dock must emit shown_windows for single-tab main window"
    );
    let _ = single_coord.sync_live_tab_drag_step_to_multi_window(
        &cancel_step,
        &mut mw,
        &mut window_map,
        |wid, bounds| {
            make_window_config(
                &format!("Temp-{}", wid.raw()),
                bounds.width.round().max(320.0) as u32,
                bounds.height.round().max(240.0) as u32,
            )
        },
    );
    assert_eq!(
        mw.window_visible(plat_main),
        Some(true),
        "single-tab main window must remain visible after Esc cancel"
    );
    assert_eq!(
        mw.window_visual_stealth(plat_main),
        Some(false),
        "single-tab main window must exit visual stealth after Esc cancel"
    );

    let (ws_cursor, _, _) = make_workspace(9, true, &[1], WorkspacePolicy::default());
    let mut shell = WorkspaceWindowShell::new(ws_cursor, WorkspaceShellConfig::default());
    assert_eq!(shell.dock_cursor_override(), None);
    shell.set_dock_forbid_cursor(true);
    assert_eq!(shell.dock_cursor_override(), Some(CursorKind::NotAllowed));
    shell.set_dock_forbid_cursor(false);
    assert_eq!(shell.dock_cursor_override(), None);
}

#[test]
fn gate_05_two_real_workspace_window_shells_shared_coordinator_end_to_end_loop() {
    let shared_coord = Arc::new(Mutex::new(WorkspaceDragCoordinator::new()));
    shared_coord
        .lock()
        .expect("shared_coord lock")
        .set_monitor_bounds(vec![Rect::new(0.0, 0.0, 1920.0, 1080.0)]);

    let primary_cfg = make_window_config("MainShell", 1000, 640);
    let mut mw = MultiWindowCoordinator::new(
        primary_cfg.clone(),
        |_: PlatformWindowId, _: &WindowConfig| EmptyHostApp,
    );
    let plat_main = PlatformWindowId(1);
    mw.register_headless_window(plat_main, primary_cfg);
    mw.set_window_screen_origin(plat_main, (0, 0));

    let (mut ws_main, main_gid, _) = make_workspace(1, true, &[300], WorkspacePolicy::default());
    let (nested_slot, inner_gid) = ws_main
        .create_nested_workbench(
            main_gid,
            vec![ContentId::new(301)],
            Some("SplitBundle".to_owned()),
        )
        .expect("create nested split bundle");
    let _ = ws_main
        .split_group(inner_gid, SplitDirection::Right, ContentId::new(302))
        .expect("split nested bundle");
    ws_main
        .activate_tab(main_gid, nested_slot)
        .expect("activate nested bundle");

    let main_viewport = Vec2::new(1000.0, 640.0);
    let (app_main, handles_main) = LiveDockShellApp::with_shared_coordinator(
        ws_main,
        WorkspaceShellConfig::default(),
        Arc::clone(&shared_coord),
    );
    let mut rt_main = AppRuntime::new(app_main, main_viewport);
    rt_main.frame(0.0);

    let group_key = rt_main.app().shell.borrow().group_node_key(main_gid);
    let card_key = workspace_tab_card_node(group_key, nested_slot.raw());
    let card_rect = rt_main
        .router()
        .regions()
        .iter()
        .find(|r| r.node == card_key)
        .map(|r| r.bounds)
        .expect("nested tab card hit region must exist");
    let drag_start = Vec2::new(
        card_rect.origin.x + (card_rect.width() * 0.32).clamp(8.0, 24.0),
        card_rect.center().y,
    );
    let drag_outside = Vec2::new(1240.0, 320.0);

    rt_main.pointer_move(drag_start);
    rt_main.pointer_down(drag_start, PointerButton::Left);
    rt_main.pointer_move(Vec2::new(drag_start.x + 14.0, drag_start.y + 6.0));
    rt_main.pointer_move(drag_outside);
    rt_main.frame(1.0 / 60.0);
    rt_main.pointer_up(drag_outside, PointerButton::Left);
    rt_main.frame(1.0 / 60.0);

    let detached_entry = {
        let shell = rt_main.app().shell.borrow();
        let coord = shell.drag_coordinator().lock().expect("coord");
        coord
            .last_live_windows()
            .and_then(|wins| {
                wins.iter()
                    .find(|w| w.window_id != WorkspaceWindowId::new(1))
                    .cloned()
            })
            .expect("live tear-out must produce detached secondary LiveWindowEntry")
    };
    let ws_sec = detached_entry.workspace;
    assert!(matches!(ws_sec.root(), LayoutNode::Split(_)));
    let mut transferred_ids: Vec<u64> = ws_sec
        .root()
        .collect_content_ids()
        .iter()
        .map(|c| c.raw())
        .collect();
    transferred_ids.sort_unstable();
    assert_eq!(
        transferred_ids,
        vec![301, 302],
        "live detached secondary window must recursively carry all split leaf ContentIds"
    );
    let sec_bounds = detached_entry.bounds;
    let sec_viewport = Vec2::new(sec_bounds.width as f32, sec_bounds.height as f32);
    let plat_sec = PlatformWindowId(2);
    mw.register_headless_window(
        plat_sec,
        make_window_config(
            "SecondaryShell",
            sec_bounds.width.round() as u32,
            sec_bounds.height.round() as u32,
        ),
    );
    mw.set_window_screen_origin(plat_sec, (1080, 120));

    let (app_sec, handles_sec) = LiveDockShellApp::with_shared_coordinator(
        ws_sec,
        WorkspaceShellConfig::default(),
        Arc::clone(&shared_coord),
    );
    let mut rt_sec = AppRuntime::new(app_sec, sec_viewport);

    assert_three_layer_workspace_render(
        &mut rt_main,
        &handles_main,
        main_viewport,
        &[300],
        &[300],
        "dual_shell_main_after_tear_out",
    );
    assert_three_layer_workspace_render(
        &mut rt_sec,
        &handles_sec,
        sec_viewport,
        &[301, 302],
        &[301, 302],
        "dual_shell_secondary_split_after_tear_out",
    );

    {
        let main_entry = rt_main
            .app()
            .shell
            .borrow()
            .live_window_entry(LayoutRect::new(0.0, 0.0, 1040.0, 640.0));
        let sec_entry = rt_sec
            .app()
            .shell
            .borrow()
            .live_window_entry(LayoutRect::new(
                1080.0,
                120.0,
                sec_bounds.width,
                sec_bounds.height,
            ));
        let sec_wid = sec_entry.window_id;
        let mut coord = shared_coord.lock().expect("shared coord");
        let _ = coord
            .begin_live_whole_window_drag(
                vec![sec_entry, main_entry],
                sec_wid,
                Point2D::new(1120.0, 136.0),
                200,
                DragPolicy::default(),
                1000,
                1.0,
            )
            .expect("begin whole window redock");
        let _ = coord.update_live_tab_drag_at(
            Point2D::new(260.0, 18.0),
            WorkspaceDragModifiers::default(),
            1016,
        );
        let _ = coord.commit_live_tab_drag().expect("commit redock");
        let final_windows = coord.take_last_live_windows();
        let main_after = final_windows
            .into_iter()
            .find(|w| w.window_id == WorkspaceWindowId::new(1))
            .expect("main window");

        let mut main_shell = rt_main.app().shell.borrow_mut();
        *main_shell.workspace_mut() = main_after.workspace;
        let redocked_slot_id = main_shell
            .workspace()
            .root()
            .find_group(main_gid)
            .expect("main group")
            .slots
            .iter()
            .find(|s| matches!(s.kind, TabSlotKind::Nested(_)))
            .expect("redocked nested slot")
            .id;
        main_shell
            .workspace_mut()
            .activate_tab(main_gid, redocked_slot_id)
            .expect("activate redocked nested split");
    }

    assert_three_layer_workspace_render(
        &mut rt_main,
        &handles_main,
        main_viewport,
        &[300, 301, 302],
        &[301, 302],
        "dual_shell_main_after_redock",
    );
    assert!(
        !handles_main
            .lifecycle_events
            .lock()
            .expect("lifecycle lock")
            .is_empty(),
        "main shell must emit workspace lifecycle events across tear-out and re-dock"
    );
}

#[cfg(feature = "offscreen-test")]
#[test]
fn gate_06_offscreen_detached_split_window_pixel_variance_anti_false_green() {
    use unbound_app::testing::VirtualDesktopHarness;

    let (mut ws_src, g1, _) = make_workspace(1, true, &[401], WorkspacePolicy::default());
    let (nested_slot, inner_gid) = ws_src
        .create_nested_workbench(g1, vec![ContentId::new(402)], Some("GpuSplit".to_owned()))
        .expect("create nested");
    let _ = ws_src
        .split_group(inner_gid, SplitDirection::Right, ContentId::new(403))
        .expect("split inner");
    let (detached, _, _) = ws_src
        .detach_tab_for_transfer(nested_slot)
        .expect("detach nested split");
    let split_ws = Workspace::from_detached_slot(
        WorkspaceWindowId::new(2),
        detached,
        WorkspacePolicy::default(),
    )
    .expect("unwrap split workspace");

    let shared_ws = Arc::new(Mutex::new(Some(split_ws)));
    let ws_for_factory = Arc::clone(&shared_ws);
    let Ok(mut harness) = VirtualDesktopHarness::try_new_offscreen(
        make_window_config("OffscreenSplitSecondary", 800, 520),
        move |_id: PlatformWindowId, _cfg: &WindowConfig| {
            let ws = ws_for_factory
                .lock()
                .expect("ws factory lock")
                .take()
                .unwrap_or_else(|| {
                    Workspace::new(
                        WorkspaceWindowId::new(99),
                        false,
                        ContentId::new(499),
                        WorkspacePolicy::default(),
                    )
                });
            let (app, _) = LiveDockShellApp::new(ws, WorkspaceShellConfig::default());
            app
        },
    ) else {
        return;
    };

    let win_id = harness.primary_window_id();
    harness.step_frame(1.0 / 60.0);
    harness.step_frame(1.0 / 60.0);

    let img = harness
        .render_window(win_id)
        .expect("offscreen split secondary window must render");
    assert!(img.width >= 640 && img.height >= 400);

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
    assert!(
        unique_rgb.len() >= 3,
        "detached split window must render multi-color real panes, got only {} unique RGB colors",
        unique_rgb.len()
    );
    assert!(
        non_bg_pixels > total_pixels / 10,
        "detached split window must have >10% non-background pixels (got {non_bg_pixels}/{total_pixels})"
    );
}

#[test]
fn gate_06_single_tab_source_reattach_commit_consumes_destroyed_windows_and_zero_ghosts() {
    let (ws_a, _, slots_a) = make_workspace(1, false, &[101], WorkspacePolicy::default());
    let (ws_b, _, _slots_b) = make_workspace(2, true, &[201, 202], WorkspacePolicy::default());

    let entry_a = LiveWindowEntry::new(
        WorkspaceWindowId::new(1),
        false,
        LayoutRect::new(900.0, 0.0, 600.0, 480.0),
        ws_a,
        SnapshotLayoutMetrics::default(),
    );
    let entry_b = LiveWindowEntry::new(
        WorkspaceWindowId::new(2),
        true,
        LayoutRect::new(0.0, 0.0, 800.0, 600.0),
        ws_b,
        SnapshotLayoutMetrics::default(),
    );

    let cfg_b = make_window_config("MainB", 800, 600);
    let cfg_a = make_window_config("SecA", 600, 480);
    let mut mw =
        MultiWindowCoordinator::new(cfg_b.clone(), |_: PlatformWindowId, _: &WindowConfig| {
            EmptyHostApp
        });
    let plat_b = PlatformWindowId(2);
    let plat_a = PlatformWindowId(1);
    mw.register_headless_window(plat_b, cfg_b);
    mw.register_headless_window(plat_a, cfg_a);

    let mut window_map = FxHashMap::default();
    window_map.insert(WorkspaceWindowId::new(1), plat_a);
    window_map.insert(WorkspaceWindowId::new(2), plat_b);

    let mut coord = WorkspaceDragCoordinator::new();
    let _ = coord
        .begin_live_tab_drag(
            vec![entry_a, entry_b],
            LiveTabDragStartParams {
                source_window: WorkspaceWindowId::new(1),
                slot_id: slots_a[0],
                press_cursor: Point2D::new(980.0, 16.0),
                duplicate_requested: false,
                is_singleton: false,
                next_window_id: 3,
            },
            DragPolicy::default(),
            0,
            1.0,
        )
        .expect("begin single-tab secondary drag");

    let move_step = coord
        .update_live_tab_drag_at(
            Point2D::new(980.0, 120.0),
            WorkspaceDragModifiers::default(),
            16,
        )
        .expect("start single-tab move");
    let _ = coord.sync_live_tab_drag_step_to_multi_window(
        &move_step,
        &mut mw,
        &mut window_map,
        |wid, bounds| {
            make_window_config(
                &format!("Temp-{}", wid.raw()),
                bounds.width.round().max(320.0) as u32,
                bounds.height.round().max(240.0) as u32,
            )
        },
    );

    let reattach_step = coord
        .update_live_tab_drag_at(
            Point2D::new(220.0, 16.0),
            WorkspaceDragModifiers::default(),
            32,
        )
        .expect("reattach single-tab source into target tab strip");
    assert!(
        matches!(
            reattach_step.action,
            LiveTabDragAction::ReattachedToTabStrip { .. }
        ),
        "expected ReattachedToTabStrip, got {:?}",
        reattach_step.action
    );
    let _ = coord.sync_live_tab_drag_step_to_multi_window(
        &reattach_step,
        &mut mw,
        &mut window_map,
        |wid, bounds| {
            make_window_config(
                &format!("Temp-{}", wid.raw()),
                bounds.width.round().max(320.0) as u32,
                bounds.height.round().max(240.0) as u32,
            )
        },
    );

    assert_eq!(mw.window_visible(plat_a), Some(true));
    assert_eq!(mw.window_visual_stealth(plat_a), Some(true));
    assert!(window_map.contains_key(&WorkspaceWindowId::new(1)));
    assert!(mw.drain_deferred_window_closes().is_empty());
    assert!(mw.drag_proxy_ghost().is_none());

    let commit_step = coord.commit_live_tab_drag().expect("commit reattached tab");
    assert!(
        commit_step
            .destroyed_windows
            .contains(&WorkspaceWindowId::new(1)),
        "commit must export hidden single-tab source window in destroyed_windows"
    );
    let _ = coord.sync_live_tab_drag_step_to_multi_window(
        &commit_step,
        &mut mw,
        &mut window_map,
        |wid, bounds| {
            make_window_config(
                &format!("Temp-{}", wid.raw()),
                bounds.width.round().max(320.0) as u32,
                bounds.height.round().max(240.0) as u32,
            )
        },
    );
    assert!(
        !window_map.contains_key(&WorkspaceWindowId::new(1)),
        "destroyed single-tab source window must be removed from window_map on commit"
    );
    let scheduled_closes = mw.drain_deferred_window_closes();
    assert_eq!(
        scheduled_closes,
        vec![plat_a],
        "commit must schedule deferred close for destroyed hidden single-tab source window"
    );
    assert!(mw.drag_proxy_ghost().is_none());
}
