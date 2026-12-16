//! Spec #1438（#1439 / #1440）：窗口级停靠落点准入控制、实体拒收窗 Z 序 / MRU 不穿透短路、
//! 拖拽进行中动态禁入清理、提交前二次守卫与 `WorkspaceDragCoordinator` / `MultiWindowWorkspaceHost` 对齐回归测试。

use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};

use unbound_abi::{Dim, RawNodeDesc};
use unbound_app::{
    AppContext, AppEvent, Application, EventOutcome, MultiWindowCoordinator,
    MultiWindowWorkspaceHost, ViewBuilder, WindowContentOverlayDesc, WorkspaceContentRenderContext,
    WorkspaceDelegate, WorkspaceDragCoordinator, WorkspaceDragModifiers, WorkspaceShellConfig,
    WorkspaceTabMeta, WorkspaceWindowDescriptor,
};
use unbound_math::Vec2;
use unbound_platform::{
    ScreenRect, TopLevelWindowEntry, VirtualPlatformDnD, WindowConfig, WindowId, WindowPosition,
};
use unbound_workspace::{
    ContentId, DragPolicy, LayoutRect, LiveTabDragAction, LiveTabDragPhase, LiveTabDragStartParams,
    LiveWindowEntry, OsTopmostWindowHint, Point2D, SlotId, SnapshotLayoutMetrics,
    WindowId as WorkspaceWindowId, Workspace, WorkspacePolicy,
};

const OVERLAY_NONE: u8 = 0;
const OVERLAY_OPAQUE: u8 = 1;
const OVERLAY_TRANSLUCENT: u8 = 2;

/// 最小多窗测试应用：通过原子开关控制当前帧提交的窗口级内容覆盖层类型。
struct DockEligibilityTestApp {
    overlay_mode: Arc<AtomicU8>,
}

impl DockEligibilityTestApp {
    fn new(overlay_mode: Arc<AtomicU8>) -> Self {
        Self { overlay_mode }
    }
}

impl Application for DockEligibilityTestApp {
    type State = ();

    fn init(&mut self, _ctx: &mut AppContext) {}

    fn reduce(
        &mut self,
        _state: &mut Self::State,
        _event: AppEvent,
        _ctx: &mut AppContext,
    ) -> EventOutcome {
        EventOutcome::default()
    }

    fn view(&mut self, _state: &Self::State, ui: &mut ViewBuilder<'_>) {
        ui.container(
            1,
            RawNodeDesc::container()
                .width(Dim::percent(100.0))
                .height(Dim::percent(100.0)),
            |_| {},
        );
        match self.overlay_mode.load(Ordering::Relaxed) {
            OVERLAY_OPAQUE => {
                ui.window_content_overlay(
                    WindowContentOverlayDesc::new(9001)
                        .full_window()
                        .opaque_occludes_background(true),
                    |slot, _bounds| {
                        slot.container(
                            9002,
                            RawNodeDesc::container()
                                .width(Dim::percent(100.0))
                                .height(Dim::percent(100.0)),
                            |_| {},
                        );
                    },
                );
            }
            OVERLAY_TRANSLUCENT => {
                ui.window_content_overlay(
                    WindowContentOverlayDesc::new(9001)
                        .below_title_bar()
                        .opaque_occludes_background(false),
                    |slot, _bounds| {
                        slot.container(
                            9002,
                            RawNodeDesc::container()
                                .width(Dim::percent(100.0))
                                .height(Dim::percent(100.0)),
                            |_| {},
                        );
                    },
                );
            }
            _ => {}
        }
    }
}

struct NoopWorkspaceDelegate;

impl WorkspaceDelegate for NoopWorkspaceDelegate {
    fn tab_meta(&self, content_id: ContentId) -> WorkspaceTabMeta {
        WorkspaceTabMeta::new(format!("Tab {}", content_id.raw()))
    }

    fn render_content(
        &mut self,
        _content_id: ContentId,
        _ctx: &WorkspaceContentRenderContext,
        ui: &mut ViewBuilder<'_>,
    ) {
        ui.container(
            1,
            RawNodeDesc::container()
                .width(Dim::percent(100.0))
                .height(Dim::percent(100.0)),
            |_| {},
        );
    }
}

fn standard_window_config(title: &str, x: i32, y: i32, width: u32, height: u32) -> WindowConfig {
    WindowConfig {
        title: title.to_owned(),
        width,
        height,
        position: WindowPosition::Physical { x, y },
        ..WindowConfig::default()
    }
}

fn solid_z_entry(hwnd: isize, process_id: u32, rect: ScreenRect) -> TopLevelWindowEntry {
    TopLevelWindowEntry {
        hwnd,
        process_id,
        rect,
        visible: true,
        minimized: false,
        cloaked: false,
        click_through: false,
        zero_alpha_layered: false,
    }
}

fn make_coordinator_workspace(
    win_id: u64,
    is_main: bool,
    tab_contents: &[u64],
) -> (Workspace, Vec<SlotId>) {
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
    (ws, slots)
}

#[test]
fn dock_drop_enabled_defaults_true_and_reflects_in_window_geometry_snapshot() {
    let mode_a = Arc::new(AtomicU8::new(OVERLAY_NONE));
    let mode_b = Arc::new(AtomicU8::new(OVERLAY_NONE));
    let mode_a_clone = Arc::clone(&mode_a);
    let mode_b_clone = Arc::clone(&mode_b);

    let mut coord = MultiWindowCoordinator::new(
        standard_window_config("WinA", 0, 0, 800, 600),
        move |id: WindowId, _cfg: &WindowConfig| {
            if id == WindowId(1) {
                DockEligibilityTestApp::new(Arc::clone(&mode_a_clone))
            } else {
                DockEligibilityTestApp::new(Arc::clone(&mode_b_clone))
            }
        },
    );

    let win_a = WindowId(1);
    let win_b = WindowId(2);
    coord.register_headless_window(win_a, standard_window_config("WinA", 0, 0, 800, 600));
    coord.register_headless_window(win_b, standard_window_config("WinB", 900, 0, 800, 600));

    // 默认显式开关与有效准入均为 true，且同步反映在 WindowGeometry 中。
    assert!(coord.dock_drop_enabled(win_a));
    assert!(coord.dock_drop_enabled(win_b));
    assert!(coord.accepts_dock_drop(win_a));
    assert!(coord.accepts_dock_drop(win_b));
    coord.sync_all_window_geometries_to_runtimes();
    let geoms = coord
        .registry()
        .get(win_a)
        .expect("win_a")
        .runtime
        .all_window_geometries()
        .to_vec();
    assert!(
        geoms
            .iter()
            .find(|g| g.id == win_b)
            .expect("geom b")
            .accepts_dock_drop
    );

    // 1. 显式关闭停靠准入。
    assert!(coord.set_dock_drop_enabled(win_b, false));
    assert!(!coord.dock_drop_enabled(win_b));
    assert!(!coord.accepts_dock_drop(win_b));
    assert!(coord.sync_all_window_geometries_to_runtimes_if_dirty());
    assert!(
        !coord
            .registry()
            .get(win_a)
            .expect("win_a")
            .runtime
            .all_window_geometries()
            .iter()
            .find(|g| g.id == win_b)
            .expect("geom b")
            .accepts_dock_drop
    );
    assert!(coord.set_dock_drop_enabled(win_b, true));
    assert!(coord.accepts_dock_drop(win_b));

    // 2. 不透明窗口级覆盖层自动禁入；半透明覆盖层不遮挡底层工作区仍保持允许。
    mode_b.store(OVERLAY_OPAQUE, Ordering::Relaxed);
    coord
        .registry_mut()
        .get_mut(win_b)
        .expect("win_b")
        .runtime
        .invalidate();
    let _ = coord.step_headless_frame(win_b, 0.016);
    assert!(!coord.accepts_dock_drop(win_b));
    assert!(coord.sync_all_window_geometries_to_runtimes_if_dirty());
    assert!(
        !coord
            .all_window_geometries()
            .iter()
            .find(|g| g.id == win_b)
            .expect("geom b")
            .accepts_dock_drop
    );

    mode_b.store(OVERLAY_TRANSLUCENT, Ordering::Relaxed);
    coord
        .registry_mut()
        .get_mut(win_b)
        .expect("win_b")
        .runtime
        .invalidate();
    let _ = coord.step_headless_frame(win_b, 0.016);
    assert!(coord.accepts_dock_drop(win_b));

    mode_b.store(OVERLAY_NONE, Ordering::Relaxed);
    coord
        .registry_mut()
        .get_mut(win_b)
        .expect("win_b")
        .runtime
        .invalidate();
    let _ = coord.step_headless_frame(win_b, 0.016);
    assert!(coord.accepts_dock_drop(win_b));

    // 3. 系统全屏态自动禁入，退出全屏后恢复。
    assert!(coord.set_fullscreen(win_b, true));
    assert!(!coord.accepts_dock_drop(win_b));
    assert!(coord.sync_all_window_geometries_to_runtimes_if_dirty());
    assert!(
        !coord
            .all_window_geometries()
            .iter()
            .find(|g| g.id == win_b)
            .expect("geom b")
            .accepts_dock_drop
    );
    assert!(coord.set_fullscreen(win_b, false));
    assert!(coord.accepts_dock_drop(win_b));
}

#[test]
fn ineligible_target_windows_reject_hit_test_and_os_hint() {
    let mode_b = Arc::new(AtomicU8::new(OVERLAY_NONE));
    let mode_b_clone = Arc::clone(&mode_b);
    let mut coord = MultiWindowCoordinator::new(
        standard_window_config("WinA", 0, 0, 600, 500),
        move |id: WindowId, _cfg: &WindowConfig| {
            if id == WindowId(2) {
                DockEligibilityTestApp::new(Arc::clone(&mode_b_clone))
            } else {
                DockEligibilityTestApp::new(Arc::new(AtomicU8::new(OVERLAY_NONE)))
            }
        },
    );

    let win_a = WindowId(1);
    let win_b = WindowId(2);
    coord.register_headless_window(win_a, standard_window_config("WinA", 0, 0, 600, 500));
    coord.register_headless_window(win_b, standard_window_config("WinB", 700, 0, 600, 500));
    coord.set_window_hwnd(win_a, Some(1001));
    coord.set_window_hwnd(win_b, Some(1002));
    coord.record_window_activated(win_b);
    coord.record_window_activated(win_a);

    let pid = std::process::id();
    let probe = Arc::new(VirtualPlatformDnD::new());
    probe.set_z_order_windows(Some(vec![
        solid_z_entry(1001, pid, ScreenRect::new(0, 0, 600, 500)),
        solid_z_entry(1002, pid, ScreenRect::new(700, 0, 600, 500)),
    ]));
    coord.set_drag_probe(probe);

    let target_pt = Vec2::new(900.0, 200.0);

    // 基线：正常可停靠态应命中 WinB。
    assert_eq!(
        coord.hit_test_screen_window_excluding(target_pt, Some(win_a)),
        Some((win_b, Vec2::new(200.0, 200.0)))
    );
    assert_eq!(
        coord.probe_os_topmost_window_hint(target_pt, &[win_a]),
        OsTopmostWindowHint::AppWindow(WorkspaceWindowId::new(win_b.0))
    );

    // 场景 1：不透明 WindowContentOverlay 拒收停靠。
    mode_b.store(OVERLAY_OPAQUE, Ordering::Relaxed);
    coord
        .registry_mut()
        .get_mut(win_b)
        .expect("win_b")
        .runtime
        .invalidate();
    let _ = coord.step_headless_frame(win_b, 0.016);
    assert_eq!(
        coord.hit_test_screen_window_excluding(target_pt, Some(win_a)),
        None
    );
    assert_eq!(
        coord.probe_os_topmost_window_hint(target_pt, &[win_a]),
        OsTopmostWindowHint::OccludedOrExternal
    );
    mode_b.store(OVERLAY_NONE, Ordering::Relaxed);
    coord
        .registry_mut()
        .get_mut(win_b)
        .expect("win_b")
        .runtime
        .invalidate();
    let _ = coord.step_headless_frame(win_b, 0.016);

    // 场景 2：全屏态拒收停靠。
    assert!(coord.set_fullscreen(win_b, true));
    assert_eq!(
        coord.hit_test_screen_window_excluding(target_pt, Some(win_a)),
        None
    );
    assert_eq!(
        coord.probe_os_topmost_window_hint(target_pt, &[win_a]),
        OsTopmostWindowHint::OccludedOrExternal
    );
    assert!(coord.set_fullscreen(win_b, false));

    // 场景 3：显式 set_dock_drop_enabled(false) 拒收停靠。
    assert!(coord.set_dock_drop_enabled(win_b, false));
    assert_eq!(
        coord.hit_test_screen_window_excluding(target_pt, Some(win_a)),
        None
    );
    assert_eq!(
        coord.probe_os_topmost_window_hint(target_pt, &[win_a]),
        OsTopmostWindowHint::OccludedOrExternal
    );
}

#[test]
fn opaque_dock_rejecting_window_blocks_os_z_order_penetration_to_window_behind() {
    let mut coord = MultiWindowCoordinator::new(
        standard_window_config("WinA", 0, 0, 400, 400),
        |_: WindowId, _cfg: &WindowConfig| {
            DockEligibilityTestApp::new(Arc::new(AtomicU8::new(OVERLAY_NONE)))
        },
    );

    let win_a = WindowId(1);
    let win_b = WindowId(2);
    let win_c = WindowId(3);
    coord.register_headless_window(win_a, standard_window_config("WinA", 0, 0, 400, 400));
    coord.register_headless_window(win_b, standard_window_config("WinB", 500, 0, 600, 500));
    coord.register_headless_window(win_c, standard_window_config("WinC", 500, 0, 600, 500));
    coord.set_window_hwnd(win_a, Some(2001));
    coord.set_window_hwnd(win_b, Some(2002));
    coord.set_window_hwnd(win_c, Some(2003));
    assert!(coord.set_dock_drop_enabled(win_b, false));

    // 校验过滤器契约：实体拒收窗 B 既不进入 excluded_hwnds，也不进入 app_target_hwnds。
    let filter = coord.build_z_order_probe_filter(&[win_a]);
    assert!(filter.is_excluded(2001));
    assert!(!filter.is_excluded(2002));
    assert!(!filter.app_target_hwnds.contains(&2002));
    assert!(filter.app_target_hwnds.contains(&2003));

    // 叠放顺序：顶层 B（实体拒收窗）完全覆盖底层 C（正常可停靠窗）。
    let pid = std::process::id();
    let probe = Arc::new(VirtualPlatformDnD::new());
    probe.set_z_order_windows(Some(vec![
        solid_z_entry(2001, pid, ScreenRect::new(0, 0, 400, 400)),
        solid_z_entry(2002, pid, ScreenRect::new(500, 0, 600, 500)),
        solid_z_entry(2003, pid, ScreenRect::new(500, 0, 600, 500)),
    ]));
    coord.set_drag_probe(probe);

    let overlap_pt = Vec2::new(750.0, 250.0);
    // 命中 B 时必须短路返回自由空间，绝不穿透命中后方的 C。
    assert_eq!(
        coord.hit_test_screen_window_excluding(overlap_pt, Some(win_a)),
        None
    );
    assert_eq!(
        coord.probe_os_topmost_window_hint(overlap_pt, &[win_a]),
        OsTopmostWindowHint::OccludedOrExternal
    );

    // 恢复 B 为可停靠态后，应立即命中顶层 B。
    assert!(coord.set_dock_drop_enabled(win_b, true));
    assert_eq!(
        coord.hit_test_screen_window_excluding(overlap_pt, Some(win_a)),
        Some((win_b, Vec2::new(250.0, 250.0)))
    );
    assert_eq!(
        coord.probe_os_topmost_window_hint(overlap_pt, &[win_a]),
        OsTopmostWindowHint::AppWindow(WorkspaceWindowId::new(win_b.0))
    );
}

#[test]
fn os_z_order_probe_short_circuits_opaque_rejecting_window_when_app_target_hwnds_empty() {
    let mut coord = MultiWindowCoordinator::new(
        standard_window_config("WinA", 0, 0, 400, 400),
        |_: WindowId, _cfg: &WindowConfig| {
            DockEligibilityTestApp::new(Arc::new(AtomicU8::new(OVERLAY_NONE)))
        },
    );

    let win_a = WindowId(1);
    let win_b = WindowId(2);
    coord.register_headless_window(win_a, standard_window_config("WinA", 0, 0, 400, 400));
    coord.register_headless_window(win_b, standard_window_config("WinB", 500, 0, 600, 500));
    coord.set_window_hwnd(win_a, Some(3001));
    coord.set_window_hwnd(win_b, Some(3002));
    assert!(coord.set_dock_drop_enabled(win_b, false));

    let filter = coord.build_z_order_probe_filter(&[win_a]);
    assert!(filter.app_target_hwnds.is_empty());
    assert!(!filter.is_excluded(3002));

    let pid = std::process::id();
    let probe = Arc::new(VirtualPlatformDnD::new());
    probe.set_z_order_windows(Some(vec![
        solid_z_entry(3001, pid, ScreenRect::new(0, 0, 400, 400)),
        solid_z_entry(3002, pid, ScreenRect::new(500, 0, 600, 500)),
    ]));
    coord.set_drag_probe(probe);

    let pt = Vec2::new(750.0, 250.0);
    // 即使可停靠目标集为空，只要存在实体拒收窗句柄，仍执行 OS Z 序探测并短路返回 OccludedOrExternal。
    assert_eq!(
        coord.probe_os_topmost_window_hint(pt, &[win_a]),
        OsTopmostWindowHint::OccludedOrExternal
    );
    assert_eq!(
        coord.hit_test_screen_window_excluding(pt, Some(win_a)),
        None
    );
}

#[test]
fn mru_fallback_blocks_penetration_through_opaque_dock_rejecting_window() {
    let mut coord = MultiWindowCoordinator::new(
        standard_window_config("WinA", 0, 0, 400, 400),
        |_: WindowId, _cfg: &WindowConfig| {
            DockEligibilityTestApp::new(Arc::new(AtomicU8::new(OVERLAY_NONE)))
        },
    );

    let win_a = WindowId(1);
    let win_b = WindowId(2);
    let win_c = WindowId(3);
    coord.register_headless_window(win_a, standard_window_config("WinA", 0, 0, 400, 400));
    coord.register_headless_window(win_b, standard_window_config("WinB", 500, 0, 600, 500));
    coord.register_headless_window(win_c, standard_window_config("WinC", 500, 0, 600, 500));
    assert!(coord.set_dock_drop_enabled(win_b, false));

    // MRU 序：C 先激活，随后 B 激活覆于 C 之上，最后 A 为拖拽源窗。
    coord.record_window_activated(win_c);
    coord.record_window_activated(win_b);
    coord.record_window_activated(win_a);

    // 模拟 Wayland / 无头无 OS Z 序探测支持（默认 NoopPlatformDragProbe 返回 Unsupported）。
    let overlap_pt = Vec2::new(750.0, 250.0);
    assert_eq!(
        coord.hit_test_screen_window_excluding(overlap_pt, Some(win_a)),
        None
    );

    // 若将 C 提至 B 之上（MRU 栈顶仅次于 A），则直接命中顶层正常窗 C。
    coord.record_window_activated(win_c);
    coord.record_window_activated(win_a);
    assert_eq!(
        coord.hit_test_screen_window_excluding(overlap_pt, Some(win_a)),
        Some((win_c, Vec2::new(250.0, 250.0)))
    );
}

#[test]
fn workspace_drag_coordinator_live_tab_drag_blocks_reject_window_and_no_penetration() {
    let (ws_a, slots_a) = make_coordinator_workspace(1, true, &[101, 102]);
    let (ws_b, _) = make_coordinator_workspace(2, false, &[201]);
    let (ws_c, _) = make_coordinator_workspace(3, false, &[301]);

    let bounds_a = LayoutRect::new(0.0, 0.0, 600.0, 500.0);
    let bounds_bc = LayoutRect::new(700.0, 0.0, 600.0, 500.0);
    let metrics = SnapshotLayoutMetrics::default();

    let desc_a = WorkspaceWindowDescriptor::new(
        WorkspaceWindowId::new(1),
        true,
        bounds_a,
        ws_a,
        metrics.clone(),
    )
    .with_native_handle(Some(4001));
    let desc_b = WorkspaceWindowDescriptor::new(
        WorkspaceWindowId::new(2),
        false,
        bounds_bc,
        ws_b,
        metrics.clone(),
    )
    .with_native_handle(Some(4002))
    .with_accepts_dock_drop(false);
    let desc_c =
        WorkspaceWindowDescriptor::new(WorkspaceWindowId::new(3), false, bounds_bc, ws_c, metrics)
            .with_native_handle(Some(4003));

    assert!(desc_a.accepts_dock_drop);
    assert!(!desc_b.accepts_dock_drop);
    assert!(desc_c.accepts_dock_drop);

    // 路径 1：OS Z 序探针确认顶层实体拒收窗 B 遮挡 C -> 不触发试停靠且不穿透命中 C。
    let pid = std::process::id();
    let probe = Arc::new(VirtualPlatformDnD::new());
    probe.set_z_order_windows(Some(vec![
        solid_z_entry(4001, pid, ScreenRect::new(0, 0, 600, 500)),
        solid_z_entry(4002, pid, ScreenRect::new(700, 0, 600, 500)),
        solid_z_entry(4003, pid, ScreenRect::new(700, 0, 600, 500)),
    ]));

    let mut coord = WorkspaceDragCoordinator::new();
    coord.set_drag_probe(probe);

    let start_params = LiveTabDragStartParams {
        source_window: WorkspaceWindowId::new(1),
        slot_id: slots_a[1],
        press_cursor: Point2D::new(120.0, 18.0),
        duplicate_requested: false,
        is_singleton: false,
        next_window_id: 10,
    };
    let entries_os = vec![
        desc_a.clone().into_live_entry(),
        desc_b.clone().into_live_entry(),
        desc_c.clone().into_live_entry(),
    ];
    let _ = coord
        .begin_live_tab_drag(
            entries_os,
            start_params.clone(),
            DragPolicy::default(),
            0,
            1.0,
        )
        .expect("begin live tab drag");

    // 先撕出为独立活窗。
    let _ = coord
        .update_live_tab_drag_at(
            Point2D::new(120.0, 160.0),
            WorkspaceDragModifiers::default(),
            100,
        )
        .expect("tear out");

    // 拖入重叠区域（B 覆于 C 之上），停留超过默认 80ms 迟滞时长。
    let _ = coord.update_live_tab_drag_at(
        Point2D::new(760.0, 220.0),
        WorkspaceDragModifiers::default(),
        200,
    );
    let step = coord
        .update_live_tab_drag_at(
            Point2D::new(760.0, 220.0),
            WorkspaceDragModifiers::default(),
            400,
        )
        .expect("hover over reject stack");
    match step.phase {
        Some(LiveTabDragPhase::DetachedLiveWindow {
            hover_indicator, ..
        }) => {
            assert!(
                hover_indicator.is_none(),
                "OS Z-order reject window must not trigger live dock indicator or pierce to C"
            );
        }
        other => panic!("expected DetachedLiveWindow without docking, got {other:?}"),
    }
    let (commit_step, final_windows) = coord
        .commit_live_tab_drag_with_windows()
        .expect("commit live drag");
    assert!(matches!(
        commit_step.action,
        LiveTabDragAction::CommittedInPlace {
            active_window_id,
            ..
        } if active_window_id == WorkspaceWindowId::new(10)
    ));
    // 确认 B 与 C 均未被误合并。
    assert_eq!(
        final_windows
            .iter()
            .find(|w| w.window_id == WorkspaceWindowId::new(2))
            .expect("win b")
            .workspace
            .root()
            .top_level_slot_count(),
        1
    );
    assert_eq!(
        final_windows
            .iter()
            .find(|w| w.window_id == WorkspaceWindowId::new(3))
            .expect("win c")
            .workspace
            .root()
            .top_level_slot_count(),
        1
    );

    // 路径 2：Wayland / 无头 Unconstrained 回退下，顶层实体拒收窗 B 同样阻断穿透后方正常窗 C。
    let mut coord_fallback = WorkspaceDragCoordinator::new();
    let entries_unconstrained = vec![
        desc_b.into_live_entry().with_native_handle(None),
        desc_c.into_live_entry().with_native_handle(None),
        desc_a.into_live_entry().with_native_handle(None),
    ];
    let start_params_fb = LiveTabDragStartParams {
        next_window_id: 11,
        ..start_params
    };
    let _ = coord_fallback
        .begin_live_tab_drag(
            entries_unconstrained,
            start_params_fb,
            DragPolicy::default(),
            0,
            1.0,
        )
        .expect("begin fallback live tab drag");
    let _ = coord_fallback
        .update_live_tab_drag_at(
            Point2D::new(120.0, 160.0),
            WorkspaceDragModifiers::default(),
            100,
        )
        .expect("tear out fallback");
    let _ = coord_fallback.update_live_tab_drag_at(
        Point2D::new(760.0, 220.0),
        WorkspaceDragModifiers::default(),
        200,
    );
    let step_fb = coord_fallback
        .update_live_tab_drag_at(
            Point2D::new(760.0, 220.0),
            WorkspaceDragModifiers::default(),
            400,
        )
        .expect("hover fallback over reject stack");
    match step_fb.phase {
        Some(LiveTabDragPhase::DetachedLiveWindow {
            hover_indicator, ..
        }) => {
            assert!(
                hover_indicator.is_none(),
                "Unconstrained fallback must short-circuit opaque reject window B without piercing C"
            );
        }
        other => panic!("expected DetachedLiveWindow in fallback, got {other:?}"),
    }
}

#[test]
fn workspace_drag_coordinator_empty_target_hwnds_still_probes_opaque_reject_window() {
    let (ws_a, slots_a) = make_coordinator_workspace(1, true, &[101, 102]);
    let (ws_b, _) = make_coordinator_workspace(2, false, &[201]);

    let bounds_a = LayoutRect::new(0.0, 0.0, 600.0, 500.0);
    let bounds_b = LayoutRect::new(700.0, 0.0, 600.0, 500.0);
    let metrics = SnapshotLayoutMetrics::default();

    let entry_a = LiveWindowEntry::new(
        WorkspaceWindowId::new(1),
        true,
        bounds_a,
        ws_a,
        metrics.clone(),
    )
    .with_native_handle(Some(5001));
    // 唯一非源窗口 B 为实体拒收窗（candidate_handles 为空，但存在 opaque_reject_handles）。
    let entry_b = LiveWindowEntry::new(WorkspaceWindowId::new(2), false, bounds_b, ws_b, metrics)
        .with_native_handle(Some(5002))
        .with_accepts_dock_drop(false);

    let pid = std::process::id();
    let probe = Arc::new(VirtualPlatformDnD::new());
    probe.set_z_order_windows(Some(vec![
        solid_z_entry(5001, pid, ScreenRect::new(0, 0, 600, 500)),
        solid_z_entry(5002, pid, ScreenRect::new(700, 0, 600, 500)),
    ]));

    let mut coord = WorkspaceDragCoordinator::new();
    coord.set_drag_probe(probe);

    let start_params = LiveTabDragStartParams {
        source_window: WorkspaceWindowId::new(1),
        slot_id: slots_a[1],
        press_cursor: Point2D::new(120.0, 18.0),
        duplicate_requested: false,
        is_singleton: false,
        next_window_id: 20,
    };
    let _ = coord
        .begin_live_tab_drag(
            vec![entry_a, entry_b],
            start_params,
            DragPolicy::default(),
            0,
            1.0,
        )
        .expect("begin live tab drag");
    let _ = coord.update_live_tab_drag_at(
        Point2D::new(120.0, 160.0),
        WorkspaceDragModifiers::default(),
        100,
    );
    let _ = coord.update_live_tab_drag_at(
        Point2D::new(760.0, 220.0),
        WorkspaceDragModifiers::default(),
        200,
    );
    let step = coord
        .update_live_tab_drag_at(
            Point2D::new(760.0, 220.0),
            WorkspaceDragModifiers::default(),
            400,
        )
        .expect("hover over sole reject window");
    assert!(matches!(
        step.phase,
        Some(LiveTabDragPhase::DetachedLiveWindow {
            hover_indicator: None,
            ..
        })
    ));
}

#[test]
fn workspace_drag_coordinator_live_whole_window_drag_blocks_reject_window_and_no_penetration() {
    let (ws_a, _) = make_coordinator_workspace(1, false, &[101, 102]);
    let (ws_b, _) = make_coordinator_workspace(2, false, &[201]);
    let (ws_c, _) = make_coordinator_workspace(3, true, &[301]);

    let bounds_a = LayoutRect::new(0.0, 0.0, 500.0, 400.0);
    let bounds_bc = LayoutRect::new(600.0, 0.0, 700.0, 500.0);
    let metrics = SnapshotLayoutMetrics::default();

    let entry_a = LiveWindowEntry::new(
        WorkspaceWindowId::new(1),
        false,
        bounds_a,
        ws_a,
        metrics.clone(),
    )
    .with_native_handle(Some(6001));
    let entry_b = LiveWindowEntry::new(
        WorkspaceWindowId::new(2),
        false,
        bounds_bc,
        ws_b,
        metrics.clone(),
    )
    .with_native_handle(Some(6002))
    .with_accepts_dock_drop(false);
    let entry_c = LiveWindowEntry::new(WorkspaceWindowId::new(3), true, bounds_bc, ws_c, metrics)
        .with_native_handle(Some(6003));

    let pid = std::process::id();
    let probe = Arc::new(VirtualPlatformDnD::new());
    probe.set_z_order_windows(Some(vec![
        solid_z_entry(6001, pid, ScreenRect::new(0, 0, 500, 400)),
        solid_z_entry(6002, pid, ScreenRect::new(600, 0, 700, 500)),
        solid_z_entry(6003, pid, ScreenRect::new(600, 0, 700, 500)),
    ]));

    let mut coord = WorkspaceDragCoordinator::new();
    coord.set_drag_probe(probe);

    let _ = coord
        .begin_live_whole_window_drag(
            vec![entry_a, entry_b, entry_c],
            WorkspaceWindowId::new(1),
            Point2D::new(200.0, 16.0),
            30,
            DragPolicy::default(),
            0,
            1.0,
        )
        .expect("begin whole window live drag");

    // 将整窗 A 拖到顶层实体拒收窗 B（覆于 C 之上）左边缘并驻留。
    let _ = coord.update_live_tab_drag_at(
        Point2D::new(660.0, 250.0),
        WorkspaceDragModifiers::default(),
        100,
    );
    let step = coord
        .update_live_tab_drag_at(
            Point2D::new(660.0, 250.0),
            WorkspaceDragModifiers::default(),
            350,
        )
        .expect("whole window hover over reject stack");
    assert!(matches!(
        step.phase,
        Some(LiveTabDragPhase::DetachedLiveWindow {
            hover_indicator: None,
            ..
        })
    ));

    let (commit_step, final_windows) = coord
        .commit_live_tab_drag_with_windows()
        .expect("commit whole window drag");
    assert!(matches!(
        commit_step.action,
        LiveTabDragAction::CommittedInPlace {
            active_window_id,
            ..
        } if active_window_id == WorkspaceWindowId::new(1)
    ));
    assert_eq!(final_windows.len(), 3);
}

#[test]
fn stationary_hover_reverts_live_dock_and_commit_guard_prevents_merge_on_dynamic_ineligibility() {
    let (ws_a, slots_a) = make_coordinator_workspace(1, true, &[101, 102]);
    let (ws_b, _) = make_coordinator_workspace(2, false, &[201]);

    let bounds_a = LayoutRect::new(0.0, 0.0, 600.0, 500.0);
    let bounds_b = LayoutRect::new(700.0, 0.0, 600.0, 500.0);
    let metrics = SnapshotLayoutMetrics::default();

    let entry_a = LiveWindowEntry::new(
        WorkspaceWindowId::new(1),
        true,
        bounds_a,
        ws_a,
        metrics.clone(),
    );
    let entry_b = LiveWindowEntry::new(WorkspaceWindowId::new(2), false, bounds_b, ws_b, metrics);

    let mut coord = WorkspaceDragCoordinator::new();
    let start_params = LiveTabDragStartParams {
        source_window: WorkspaceWindowId::new(1),
        slot_id: slots_a[1],
        press_cursor: Point2D::new(120.0, 18.0),
        duplicate_requested: false,
        is_singleton: false,
        next_window_id: 30,
    };
    let _ = coord
        .begin_live_tab_drag(
            vec![entry_a, entry_b],
            start_params,
            DragPolicy::default(),
            0,
            1.0,
        )
        .expect("begin live tab drag");

    // 撕出独立窗并悬停至目标窗 B 左侧边缘触发实时试停。
    let _ = coord.update_live_tab_drag_at(
        Point2D::new(120.0, 160.0),
        WorkspaceDragModifiers::default(),
        100,
    );
    let _ = coord.update_live_tab_drag_at(
        Point2D::new(760.0, 250.0),
        WorkspaceDragModifiers::default(),
        200,
    );
    let docked_step = coord
        .update_live_tab_drag_at(
            Point2D::new(760.0, 250.0),
            WorkspaceDragModifiers::default(),
            400,
        )
        .expect("enter live dock");
    assert!(matches!(
        docked_step.phase,
        Some(LiveTabDragPhase::DetachedLiveWindow {
            hover_indicator: Some(_),
            ..
        })
    ));

    // 指针静止期间目标窗 B 动态切入禁入态 -> 立即回退试停、清除悬停指示并复显拆出活窗。
    let revert_step = coord
        .set_live_window_accepts_dock_drop(WorkspaceWindowId::new(2), false)
        .expect("dynamic ineligibility must immediately revert live dock");
    assert!(matches!(
        revert_step.phase,
        Some(LiveTabDragPhase::DetachedLiveWindow {
            hover_indicator: None,
            ..
        })
    ));
    // 混合停靠下内容区悬停预览期不隐藏被拖活窗（仅半透明跟随），禁入翻转时应清除预览并取消半透明。
    assert!(!revert_step.should_dim_dragged_window());
    assert!(revert_step.shown_windows.is_empty());

    // 随后直接松手提交 -> 降级为独立拆出窗原地提交，绝不合并进目标窗 B。
    let (commit_step, final_windows) = coord
        .commit_live_tab_drag_with_windows()
        .expect("commit after dynamic ineligibility");
    assert!(matches!(
        commit_step.action,
        LiveTabDragAction::CommittedInPlace {
            active_window_id,
            ..
        } if active_window_id == WorkspaceWindowId::new(30)
    ));
    assert_eq!(
        final_windows
            .iter()
            .find(|w| w.window_id == WorkspaceWindowId::new(2))
            .expect("win b")
            .workspace
            .root()
            .top_level_slot_count(),
        1
    );
}

#[test]
fn multi_window_workspace_host_blocks_reject_window_and_reverts_on_dynamic_ineligibility() {
    let (ws_a, slots_a) = make_coordinator_workspace(1, true, &[101, 102]);
    let (ws_b, _) = make_coordinator_workspace(2, false, &[201]);

    let bounds_a = LayoutRect::new(0.0, 0.0, 600.0, 500.0);
    let bounds_b = LayoutRect::new(700.0, 0.0, 600.0, 500.0);

    let mut host = MultiWindowWorkspaceHost::new(
        WorkspaceWindowId::new(1),
        ws_a,
        bounds_a,
        WorkspaceShellConfig::default(),
        NoopWorkspaceDelegate,
    );
    host.register_window(WorkspaceWindowId::new(2), ws_b, bounds_b, false);

    assert!(host.window_accepts_dock_drop(WorkspaceWindowId::new(1)));
    assert!(host.window_accepts_dock_drop(WorkspaceWindowId::new(2)));

    // 发起实时拖拽并试停至窗口 2，随后在静止期间动态将窗口 2 切入实体拒收态。
    let _ = host
        .begin_tab_drag(
            WorkspaceWindowId::new(1),
            slots_a[1],
            Point2D::new(120.0, 18.0),
            false,
            0,
        )
        .expect("begin host tab drag");
    let _ = host.update_drag(
        Point2D::new(120.0, 160.0),
        WorkspaceDragModifiers::default(),
        100,
    );
    let _ = host.update_drag(
        Point2D::new(760.0, 250.0),
        WorkspaceDragModifiers::default(),
        200,
    );
    let _ = host.update_drag(
        Point2D::new(760.0, 250.0),
        WorkspaceDragModifiers::default(),
        400,
    );

    assert!(host.set_window_accepts_dock_drop(WorkspaceWindowId::new(2), false));
    assert!(!host.window_accepts_dock_drop(WorkspaceWindowId::new(2)));

    let commit_step = host.commit_drag().expect("commit host drag");
    assert!(matches!(
        commit_step.action,
        LiveTabDragAction::CommittedInPlace { .. }
    ));
    assert_eq!(
        host.window_shell(WorkspaceWindowId::new(2))
            .expect("win 2 shell")
            .workspace()
            .root()
            .top_level_slot_count(),
        1
    );
}
