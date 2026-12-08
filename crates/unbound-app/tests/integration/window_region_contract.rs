//! 原生窗口裁剪区域（`set_window_region`）命令派发与多窗口无头协调器公开契约集成测试。

use unbound_app::{
    AppContext, AppEvent, AppRuntime, Application, DirtyFlags, EventOutcome,
    MultiWindowCoordinator, ViewBuilder, WindowCommand, WindowRegion, WindowRegionPoint,
    WindowRegionRect, WindowRegionShape,
};
use unbound_math::Vec2;
use unbound_platform::{PlatformApp, WindowConfig, WindowId};

struct RegionTestApp {
    initial_region: Option<WindowRegion>,
}

impl RegionTestApp {
    fn sample_mixed_region() -> WindowRegion {
        WindowRegion::from_shapes([
            WindowRegionShape::Rect(WindowRegionRect::new(16, 24, 240, 160)),
            WindowRegionShape::Polygon(vec![
                WindowRegionPoint::new(0, 0),
                WindowRegionPoint::new(120, 0),
                WindowRegionPoint::new(60, 90),
            ]),
        ])
    }

    fn sample_degenerate_region() -> WindowRegion {
        WindowRegion::from_shapes([
            WindowRegionShape::Rect(WindowRegionRect::new(0, 0, 0, 50)),
            WindowRegionShape::Polygon(vec![
                WindowRegionPoint::new(0, 0),
                WindowRegionPoint::new(10, 10),
            ]),
        ])
    }
}

impl Application for RegionTestApp {
    type State = ();

    fn init(&mut self, ctx: &mut AppContext) {
        if let Some(region) = self.initial_region.clone() {
            ctx.set_window_region(Some(region));
        }
    }

    fn reduce(&mut self, _: &mut (), event: AppEvent, ctx: &mut AppContext) -> EventOutcome {
        if let AppEvent::Custom { id, .. } = event {
            match id {
                1 => ctx.set_window_region(Some(Self::sample_mixed_region())),
                2 => ctx.set_window_region(None),
                3 => ctx.set_window_region(Some(Self::sample_degenerate_region())),
                _ => {}
            }
        }
        EventOutcome::new(DirtyFlags::NONE)
    }

    fn view(&mut self, _: &(), _: &mut ViewBuilder<'_>) {}
}

#[test]
fn reexports_window_region_types_at_crate_root_and_prelude() {
    let rect: unbound_app::prelude::WindowRegionRect = WindowRegionRect::new(-10, 20, 300, 120);
    let point: unbound_app::prelude::WindowRegionPoint = WindowRegionPoint::new(40, 50);
    let shape: unbound_app::prelude::WindowRegionShape = WindowRegionShape::Rect(rect);
    let region: unbound_app::prelude::WindowRegion = WindowRegion::from_shapes([
        shape,
        WindowRegionShape::Polygon(vec![
            point,
            WindowRegionPoint::new(100, 50),
            WindowRegionPoint::new(70, 110),
        ]),
    ]);

    assert!(!region.is_empty());
    assert_eq!(region.shapes.len(), 2);
}

#[test]
fn app_context_set_window_region_enqueues_set_and_clear_commands() {
    let init_region = WindowRegion::from_rects([WindowRegionRect::new(0, 0, 400, 300)]);
    let mut runtime = AppRuntime::new(
        RegionTestApp {
            initial_region: Some(init_region.clone()),
        },
        Vec2::new(800.0, 600.0),
    );

    // init 阶段入队的裁剪区域应能被 drain_window_commands 精确取出，且消费后不再残留。
    assert_eq!(
        runtime.drain_window_commands(),
        vec![WindowCommand::SetWindowRegion(Some(init_region))]
    );
    assert!(runtime.drain_window_commands().is_empty());

    // reduce 阶段按顺序执行设置（Some）→ 退化图形载荷（Some）→ 清除还原（None）。
    let _ = runtime.dispatch(AppEvent::Custom {
        id: 1,
        payload: "apply".into(),
    });
    let _ = runtime.dispatch(AppEvent::Custom {
        id: 3,
        payload: "degenerate".into(),
    });
    let _ = runtime.dispatch(AppEvent::Custom {
        id: 2,
        payload: "clear".into(),
    });

    assert_eq!(
        runtime.drain_window_commands(),
        vec![
            WindowCommand::SetWindowRegion(Some(RegionTestApp::sample_mixed_region())),
            WindowCommand::SetWindowRegion(Some(RegionTestApp::sample_degenerate_region())),
            WindowCommand::SetWindowRegion(None),
        ]
    );
    assert!(runtime.drain_window_commands().is_empty());
}

#[test]
fn app_runtime_set_window_region_merges_with_context_commands_and_clears() {
    let mut runtime = AppRuntime::new(
        RegionTestApp {
            initial_region: None,
        },
        Vec2::new(800.0, 600.0),
    );
    assert!(runtime.drain_window_commands().is_empty());

    let direct_region = WindowRegion::from_rects([
        WindowRegionRect::new(8, 8, 128, 64),
        WindowRegionRect::new(200, 100, 320, 240),
    ]);
    runtime.set_window_region(Some(direct_region.clone()));
    let _ = runtime.dispatch(AppEvent::Custom {
        id: 1,
        payload: "from-ctx".into(),
    });
    runtime.set_window_region(None);

    // `AppRuntime::drain_window_commands` 先排出 runtime 队列，再追加 AppContext 队列。
    assert_eq!(
        runtime.drain_window_commands(),
        vec![
            WindowCommand::SetWindowRegion(Some(direct_region)),
            WindowCommand::SetWindowRegion(None),
            WindowCommand::SetWindowRegion(Some(RegionTestApp::sample_mixed_region())),
        ]
    );
    assert!(runtime.drain_window_commands().is_empty());
}

#[test]
fn multi_window_coordinator_headless_route_consumes_window_region_without_side_effects() {
    let primary_cfg = WindowConfig::default().with_title("Primary");
    let secondary_cfg = WindowConfig::default().with_title("Secondary");
    let mut coord =
        MultiWindowCoordinator::new(primary_cfg.clone(), |_: WindowId, _: &WindowConfig| {
            RegionTestApp {
                initial_region: None,
            }
        });

    let win1 = WindowId(1);
    let win2 = WindowId(2);
    coord.register_headless_window(win1, primary_cfg);
    coord.register_headless_window(win2, secondary_cfg);

    let win1_region = WindowRegion::from_rects([WindowRegionRect::new(0, 0, 360, 240)]);
    let win2_region = WindowRegion::from_rects([WindowRegionRect::new(32, 32, 180, 96)]);

    {
        let ctx1 = coord
            .registry_mut()
            .get_mut(win1)
            .expect("win1 must be registered");
        ctx1.runtime.set_window_region(Some(win1_region));
        ctx1.runtime
            .open_window(WindowConfig::default().with_title("AuxAfterRegion"));
        let _ = ctx1.runtime.dispatch(AppEvent::Custom {
            id: 1,
            payload: "ctx-region".into(),
        });
        ctx1.runtime.set_window_region(None);
    }

    {
        let ctx2 = coord
            .registry_mut()
            .get_mut(win2)
            .expect("win2 must be registered");
        ctx2.runtime.set_window_region(Some(win2_region.clone()));
    }

    // 路由窗口 1：无头消费 SetWindowRegion（含 Some 与 None）不误触关窗，也不阻断同批 OpenWindow。
    let closes_1 = coord.route_window_commands(win1);
    assert!(closes_1.is_empty());
    assert!(
        coord
            .registry_mut()
            .get_mut(win1)
            .expect("win1 remains registered")
            .runtime
            .drain_window_commands()
            .is_empty()
    );
    let opened = coord
        .take_window_request()
        .expect("OpenWindow queued alongside SetWindowRegion must still be routed");
    assert_eq!(opened.title, "AuxAfterRegion");

    // 窗口 2 的命令队列保持隔离，直至显式路由窗口 2。
    assert_eq!(
        coord
            .registry_mut()
            .get_mut(win2)
            .expect("win2 remains registered")
            .runtime
            .drain_window_commands(),
        vec![WindowCommand::SetWindowRegion(Some(win2_region.clone()))]
    );

    // 再次向窗口 2 入队并走无头路由消费路径，验证排空行为与未知窗口 ID 安全性。
    coord
        .registry_mut()
        .get_mut(win2)
        .expect("win2 remains registered")
        .runtime
        .set_window_region(Some(win2_region));
    assert!(coord.route_window_commands(win2).is_empty());
    assert!(
        coord
            .registry_mut()
            .get_mut(win2)
            .expect("win2 remains registered")
            .runtime
            .drain_window_commands()
            .is_empty()
    );
    assert!(coord.route_window_commands(WindowId(999)).is_empty());
}
