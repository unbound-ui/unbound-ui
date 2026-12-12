//! L1 无头多屏回归测试：标准窗原子几何落位、无闪烁退最大化直落、动态尺寸约束与全局定位能力查询。

use unbound_app::testing::{VirtualDesktopHarness, VirtualMonitor};
use unbound_app::{
    AppContext, AppEvent, Application, DirtyFlags, EventOutcome, ViewBuilder, WindowCommand,
};
use unbound_platform::{
    FloatingWindowCapabilities, ScreenRect, TopologySolveRequest, WindowConfig, WindowId,
    WindowPosition, is_rect_contained_in_work_areas, solve_window_topology,
};

struct BoundsTestApp;

impl Application for BoundsTestApp {
    type State = ();

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {}

    fn reduce(
        &mut self,
        _state: &mut Self::State,
        event: AppEvent,
        ctx: &mut AppContext,
    ) -> EventOutcome {
        if let AppEvent::Custom { id: 1, .. } = event {
            ctx.set_window_outer_rect_current(ScreenRect::new(150, 120, 1024, 640));
            ctx.set_window_min_size(Some((480, 320)));
            ctx.set_window_max_size(Some((1600, 900)));
        }
        EventOutcome::new(DirtyFlags::NONE)
    }

    fn view(&mut self, _state: &Self::State, _view: &mut ViewBuilder<'_>) {}
}

fn bounds_app_factory(_id: WindowId, _cfg: &WindowConfig) -> BoundsTestApp {
    BoundsTestApp
}

fn default_standard_config(x: i32, y: i32, width: u32, height: u32) -> WindowConfig {
    WindowConfig {
        title: "AtomicBounds".to_owned(),
        width,
        height,
        position: WindowPosition::Physical { x, y },
        ..WindowConfig::default()
    }
}

#[test]
fn single_monitor_topology_and_atomic_outer_rect() {
    let mut harness = VirtualDesktopHarness::new(
        default_standard_config(100, 100, 800, 600),
        bounds_app_factory,
    )
    .with_monitors([VirtualMonitor::new(0, 0, 1920, 1080)
        .primary()
        .with_work_area(ScreenRect::new(0, 0, 1920, 1040))
        .into()]);
    harness.set_capabilities(FloatingWindowCapabilities::win32_full());

    let primary = harness.primary_window_id();
    assert!(
        harness
            .primary_runtime()
            .supports_global_window_positioning()
    );

    let monitors = harness.monitor_bounds();
    let solved = solve_window_topology(
        &monitors,
        TopologySolveRequest::centered(1400, 900, 960, 520),
    )
    .expect("single monitor topology must solve");
    assert!(is_rect_contained_in_work_areas(
        solved.outer_rect,
        &monitors
    ));

    harness
        .primary_runtime_mut()
        .set_window_outer_rect_current(solved.outer_rect);
    let _ = harness.pump_pending_windows();

    assert_eq!(harness.window_outer_rect(primary), Some(solved.outer_rect));
    assert_eq!(
        harness.window_normal_bounds(primary),
        Some(solved.outer_rect)
    );
}

#[test]
fn horizontal_dual_monitor_cross_screen_rect_not_single_monitor_clamped() {
    let mut harness = VirtualDesktopHarness::new(
        default_standard_config(100, 100, 1000, 700),
        bounds_app_factory,
    )
    .with_monitors([
        VirtualMonitor::new(0, 0, 1920, 1080)
            .primary()
            .with_work_area(ScreenRect::new(0, 0, 1920, 1040))
            .into(),
        VirtualMonitor::new(1920, 0, 1920, 1080)
            .with_work_area(ScreenRect::new(1920, 0, 1920, 1040))
            .into(),
    ]);
    harness.set_capabilities(FloatingWindowCapabilities::win32_full());

    let primary = harness.primary_window_id();
    let monitors = harness.monitor_bounds();

    // 请求跨双屏 2600x900 外框，多屏拓扑求解器应给出合法跨屏矩形，无头宿主不得强行单屏裁切。
    let solved = solve_window_topology(
        &monitors,
        TopologySolveRequest::centered(2600, 900, 1920, 520),
    )
    .expect("horizontal dual monitor topology must solve");
    assert!(solved.outer_rect.width > 1920);
    assert!(is_rect_contained_in_work_areas(
        solved.outer_rect,
        &monitors
    ));

    harness
        .primary_runtime_mut()
        .set_window_outer_rect_current(solved.outer_rect);
    let _ = harness.pump_pending_windows();
    assert_eq!(harness.window_outer_rect(primary), Some(solved.outer_rect));

    // 通过 SetWindowOuterRect 定向下发同样不得对合法跨屏矩形执行单屏裁切。
    let cross_rect = ScreenRect::new(1200, 60, 2200, 800);
    assert!(is_rect_contained_in_work_areas(cross_rect, &monitors));
    harness
        .primary_runtime_mut()
        .set_window_outer_rect(primary, cross_rect);
    let _ = harness.pump_pending_windows();
    assert_eq!(harness.window_outer_rect(primary), Some(cross_rect));
}

#[test]
fn vertical_stacked_dual_monitor_and_negative_coordinates() {
    let mut harness = VirtualDesktopHarness::new(
        default_standard_config(100, 100, 900, 600),
        bounds_app_factory,
    )
    .with_monitors([
        VirtualMonitor::new(0, 0, 1920, 1080)
            .primary()
            .with_work_area(ScreenRect::new(0, 0, 1920, 1040))
            .into(),
        VirtualMonitor::new(0, -1080, 1920, 1080)
            .with_work_area(ScreenRect::new(0, -1080, 1920, 1080))
            .into(),
        VirtualMonitor::new(-1920, 0, 1920, 1080)
            .with_work_area(ScreenRect::new(-1920, 0, 1920, 1040))
            .into(),
    ]);
    harness.set_capabilities(FloatingWindowCapabilities::win32_full());

    let primary = harness.primary_window_id();
    let monitors = harness.monitor_bounds();

    // 落位至上方负 Y 副屏。
    let top_solved = solve_window_topology(
        &monitors,
        TopologySolveRequest::centered(1200, 700, 960, -540),
    )
    .expect("top stacked monitor solve");
    assert!(top_solved.outer_rect.y < 0);
    assert!(is_rect_contained_in_work_areas(
        top_solved.outer_rect,
        &monitors
    ));

    harness
        .primary_runtime_mut()
        .set_window_outer_rect_current(top_solved.outer_rect);
    let _ = harness.pump_pending_windows();
    assert_eq!(
        harness.window_outer_rect(primary),
        Some(top_solved.outer_rect)
    );

    // 落位至左侧负 X 副屏。
    let left_solved = solve_window_topology(
        &monitors,
        TopologySolveRequest::centered(1280, 720, -960, 520),
    )
    .expect("left negative-x monitor solve");
    assert!(left_solved.outer_rect.x < 0);
    assert!(is_rect_contained_in_work_areas(
        left_solved.outer_rect,
        &monitors
    ));

    harness
        .primary_runtime_mut()
        .set_window_outer_rect_current(left_solved.outer_rect);
    let _ = harness.pump_pending_windows();
    assert_eq!(
        harness.window_outer_rect(primary),
        Some(left_solved.outer_rect)
    );
}

#[test]
fn l_shaped_dead_zone_avoidance_and_mixed_dpi_constraints() {
    let mut harness = VirtualDesktopHarness::new(
        default_standard_config(100, 100, 800, 600),
        bounds_app_factory,
    )
    .with_monitors([
        // 主屏 1920x1080 @ 100%
        VirtualMonitor::new(0, 0, 1920, 1080)
            .primary()
            .with_work_area(ScreenRect::new(0, 0, 1920, 1040))
            .with_scale_factor(1.0)
            .into(),
        // 右侧高位副屏 1600x900 @ 150%，底部 [1920..3520, 900..1080] 为 L 型死区
        VirtualMonitor::new(1920, 0, 1600, 900)
            .with_work_area(ScreenRect::new(1920, 0, 1600, 860))
            .with_scale_factor(1.5)
            .into(),
    ]);
    harness.set_capabilities(FloatingWindowCapabilities::win32_full());

    let primary = harness.primary_window_id();
    let monitors = harness.monitor_bounds();

    let solved = solve_window_topology(
        &monitors,
        TopologySolveRequest::centered(2400, 960, 1920, 480),
    )
    .expect("L-shaped dead zone solve");
    assert!(is_rect_contained_in_work_areas(
        solved.outer_rect,
        &monitors
    ));

    harness
        .primary_runtime_mut()
        .set_window_outer_rect_current(solved.outer_rect);
    let _ = harness.pump_pending_windows();
    assert_eq!(harness.window_outer_rect(primary), Some(solved.outer_rect));

    // 迁入 150% DPI 副屏后设置动态逻辑 min/max 约束，按 1.5x 物理像素钳制。
    harness
        .primary_runtime_mut()
        .set_window_min_size(Some((600, 400)));
    harness
        .primary_runtime_mut()
        .set_window_max_size(Some((1000, 500)));
    harness
        .primary_runtime_mut()
        .set_window_outer_rect_current(ScreenRect::new(2000, 40, 500, 900));
    let _ = harness.pump_pending_windows();

    let applied = harness.window_outer_rect(primary).expect("window exists");
    assert_eq!(applied.x, 2000);
    assert_eq!(applied.y, 40);
    // 1.5x 下 min=(900, 600), max=(1500, 750) -> 请求 (500, 900) 钳制为 (900, 750)
    assert_eq!(applied.width, 900);
    assert_eq!(applied.height, 750);
    assert!((harness.primary_runtime().context().os_scale - 1.5).abs() < 1e-4);
    assert_eq!(harness.window_min_size(primary), Some((600, 400)));
    assert_eq!(
        harness.window_max_size(primary),
        Some((Some(1000), Some(500)))
    );

    // 清除 min/max 约束后恢复自由尺寸。
    harness.primary_runtime_mut().set_window_min_size(None);
    harness.primary_runtime_mut().set_window_max_size(None);
    harness
        .primary_runtime_mut()
        .set_window_outer_rect_current(ScreenRect::new(2000, 40, 420, 820));
    let _ = harness.pump_pending_windows();
    assert_eq!(
        harness.window_outer_rect(primary),
        Some(ScreenRect::new(2000, 40, 420, 820))
    );
    assert_eq!(harness.window_min_size(primary), Some((0, 0)));
    assert_eq!(harness.window_max_size(primary), Some((None, None)));
}

#[test]
fn flicker_free_unmaximize_lands_directly_on_target_normal_bounds() {
    let mut harness = VirtualDesktopHarness::new(
        default_standard_config(100, 80, 960, 640),
        bounds_app_factory,
    )
    .with_monitors([
        VirtualMonitor::new(0, 0, 1920, 1080)
            .primary()
            .with_work_area(ScreenRect::new(0, 0, 1920, 1040))
            .into(),
        VirtualMonitor::new(1920, 0, 1920, 1080)
            .with_work_area(ScreenRect::new(1920, 0, 1920, 1040))
            .into(),
    ]);
    harness.set_capabilities(FloatingWindowCapabilities::win32_full());

    let primary = harness.primary_window_id();

    // 1. 最大化至主屏工作区。
    harness.primary_runtime_mut().set_window_maximized(true);
    let _ = harness.pump_pending_windows();
    assert!(harness.is_window_maximized(primary));
    assert_eq!(
        harness.window_outer_rect(primary),
        Some(ScreenRect::new(0, 0, 1920, 1040))
    );
    assert_eq!(
        harness.window_normal_bounds(primary),
        Some(ScreenRect::new(100, 80, 960, 640))
    );

    // 2. 带 normal_bounds 原子退最大化直落副屏目标外框，一步到位且不回退旧坐标。
    let target = ScreenRect::new(2100, 120, 1280, 760);
    harness
        .primary_runtime_mut()
        .set_window_maximized_with_bounds(false, Some(target));
    let _ = harness.pump_pending_windows();
    assert!(!harness.is_window_maximized(primary));
    assert_eq!(harness.window_outer_rect(primary), Some(target));
    assert_eq!(harness.window_normal_bounds(primary), Some(target));
}

#[test]
fn wayland_capability_degrades_global_positioning_to_resize_only() {
    let mut harness = VirtualDesktopHarness::new(
        default_standard_config(120, 90, 800, 600),
        bounds_app_factory,
    )
    .with_monitors([VirtualMonitor::new(0, 0, 1920, 1080)
        .primary()
        .with_work_area(ScreenRect::new(0, 0, 1920, 1040))
        .into()]);

    let primary = harness.primary_window_id();

    harness.set_capabilities(FloatingWindowCapabilities::x11_default());
    assert!(
        harness
            .primary_runtime()
            .supports_global_window_positioning()
    );

    // 切换至 Wayland 能力矩阵：supports_global_window_positioning() 返回 false，
    // SetOuterRect 与 SetMaximized 仅更新尺寸、保留当前原点。
    harness.set_capabilities(FloatingWindowCapabilities::wayland_xdg_fallback());
    assert!(
        !harness
            .primary_runtime()
            .supports_global_window_positioning()
    );

    harness
        .primary_runtime_mut()
        .set_window_outer_rect_current(ScreenRect::new(500, 300, 1100, 700));
    let _ = harness.pump_pending_windows();
    assert_eq!(
        harness.window_outer_rect(primary),
        Some(ScreenRect::new(120, 90, 1100, 700))
    );

    // 验证 SetOuterPosition 在 Wayland 降级下静默忽略，SetInnerSize 仍生效。
    harness
        .primary_runtime_mut()
        .set_window_outer_position(640, 480);
    harness
        .primary_runtime_mut()
        .context_mut()
        .set_window_bounds(640, 480, 960, 540);
    let _ = harness.pump_pending_windows();
    assert_eq!(
        harness.window_outer_rect(primary),
        Some(ScreenRect::new(120, 90, 960, 540))
    );
}

#[test]
fn app_context_reduce_commands_flow_through_headless_harness() {
    let mut harness =
        VirtualDesktopHarness::new(default_standard_config(0, 0, 800, 600), bounds_app_factory);
    harness.set_capabilities(FloatingWindowCapabilities::win32_full());
    let primary = harness.primary_window_id();

    let _ = harness.primary_runtime_mut().dispatch(AppEvent::Custom {
        id: 1,
        payload: String::new(),
    });
    let _ = harness.pump_pending_windows();

    assert_eq!(
        harness.window_outer_rect(primary),
        Some(ScreenRect::new(150, 120, 1024, 640))
    );
    assert_eq!(harness.window_min_size(primary), Some((480, 320)));
    assert_eq!(
        harness.window_max_size(primary),
        Some((Some(1600), Some(900)))
    );

    // 验证 SetMaximized 结构化变体可直接构造。
    let cmd = WindowCommand::SetMaximized {
        maximized: false,
        normal_bounds: Some(ScreenRect::new(10, 20, 800, 600)),
    };
    assert!(matches!(
        cmd,
        WindowCommand::SetMaximized {
            maximized: false,
            normal_bounds: Some(_)
        }
    ));
}
