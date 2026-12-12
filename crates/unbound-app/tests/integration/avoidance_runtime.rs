//! `AvoidanceSession` 运行时接线、P0/P1 避让根治与拖拽障碍快照多帧无头集成测试。

use unbound_abi::{Align, Dim, Justify, RawNodeDesc};
use unbound_app::prelude::{ButtonDesc, TextStyle};
use unbound_app::{
    AppContext, AppEvent, AppRuntime, Application, DirtyFlags, EventOutcome, FlyoutAvoidanceConfig,
    FlyoutDesc, FlyoutPadding, FlyoutScrollBody, FlyoutSizing, ViewBuilder,
};
use unbound_input::PointerButton;
use unbound_math::{Rect, Vec2};
use unbound_widgets::avoidance::{
    AvoidanceLayerId, AvoidanceRole, DragBarrierPolicy, ExclusionZone, OverflowPolicy,
    solve_drag_constraint,
};

const BOTTOM_BAR_KEY: u64 = 51_001;
const FLYOUT_MAIN_KEY: u64 = 52_001;
const FLYOUT_FIXED_A_KEY: u64 = 52_002;
const FLYOUT_FIXED_B_KEY: u64 = 52_003;
const FLYOUT_DRAG_KEY: u64 = 52_004;
const SUSPENDED_BTN_KEY: u64 = 53_001;

#[derive(Default)]
struct AvoidanceIntegrationState {
    mode: Mode,
    with_frame_exclusion: bool,
    frame_exclusion_rect: Rect,
    clicked_keys: Vec<u64>,
    safe_margin: f32,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Mode {
    #[default]
    SuspendWhenBlocked,
    DualTrackExclusions,
    LiveNodeKeyExclusion,
    AnimatedAvoidance,
    SafeMarginNoDoubleSubtract,
    SnapshotConsistency,
    EmptyContainerOnly,
}

struct AvoidanceIntegrationApp;

impl Application for AvoidanceIntegrationApp {
    type State = AvoidanceIntegrationState;

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
        Self::State {
            safe_margin: 8.0,
            ..Self::State::default()
        }
    }

    fn reduce(
        &mut self,
        state: &mut Self::State,
        event: AppEvent,
        _ctx: &mut AppContext,
    ) -> EventOutcome {
        if let AppEvent::Click { node, .. } = event {
            state.clicked_keys.push(node);
            return EventOutcome::new(DirtyFlags::PAINT);
        }
        EventOutcome::default()
    }

    fn view(&mut self, state: &Self::State, ui: &mut ViewBuilder<'_>) {
        match state.mode {
            Mode::SuspendWhenBlocked => {
                if state.with_frame_exclusion {
                    ui.register_avoidance_exclusion_zone(
                        ExclusionZone::new(state.frame_exclusion_rect).with_gap(8.0),
                    );
                }
                let avoid = FlyoutAvoidanceConfig {
                    layer: AvoidanceLayerId::CHROME,
                    overflow_policy: OverflowPolicy::Suspend,
                    ..Default::default()
                };
                let desc = FlyoutDesc::floating(Rect::new(100.0, 100.0, 200.0, 120.0))
                    .with_sizing(FlyoutSizing::fixed(200.0, 120.0))
                    .with_padding(FlyoutPadding::None)
                    .with_scroll(FlyoutScrollBody::None)
                    .with_avoidance(avoid);
                ui.flyout_simple(FLYOUT_MAIN_KEY, desc, |body| {
                    body.button(
                        SUSPENDED_BTN_KEY,
                        ButtonDesc::new(Rect::new(0.0, 0.0, 160.0, 40.0), "Suspended Action"),
                    );
                });
            }
            Mode::DualTrackExclusions => {
                if state.with_frame_exclusion {
                    ui.register_avoidance_exclusion_zone(
                        ExclusionZone::new(Rect::new(0.0, 480.0, 800.0, 120.0)).with_gap(8.0),
                    );
                }
                let avoid = FlyoutAvoidanceConfig {
                    layer: AvoidanceLayerId::CHROME,
                    ..Default::default()
                };
                let desc = FlyoutDesc::floating(Rect::new(100.0, 500.0, 160.0, 60.0))
                    .with_sizing(FlyoutSizing::fixed(160.0, 60.0))
                    .with_padding(FlyoutPadding::None)
                    .with_scroll(FlyoutScrollBody::None)
                    .with_avoidance(avoid);
                ui.flyout_simple(FLYOUT_MAIN_KEY, desc, |body| {
                    body.text(90_001, "Floating", TextStyle::default());
                });
            }
            Mode::LiveNodeKeyExclusion => {
                // 使用 Taffy Flex 布局自动贴底的 80dp 底栏，测试窗口缩放同帧零滞后解析。
                let root_col = RawNodeDesc::container()
                    .width(Dim::percent(100.0))
                    .height(Dim::percent(100.0))
                    .column()
                    .justify(Justify::FlexEnd)
                    .align(Align::Stretch);
                ui.container(50_001, root_col, |col| {
                    let bar_desc = RawNodeDesc::container()
                        .width(Dim::percent(100.0))
                        .height(Dim::px(80.0));
                    col.container(BOTTOM_BAR_KEY, bar_desc, |_| {});
                });
                ui.register_avoidance_exclusion_node(BOTTOM_BAR_KEY, Some(8.0));

                let avoid = FlyoutAvoidanceConfig {
                    layer: AvoidanceLayerId::CHROME,
                    ..Default::default()
                };
                // 期望位置在窗口底部，迫使其实时避开 BOTTOM_BAR_KEY。
                let desired_y = (ui.ctx.viewport.y - 60.0).max(0.0);
                let desc = FlyoutDesc::floating(Rect::new(120.0, desired_y, 180.0, 50.0))
                    .with_sizing(FlyoutSizing::fixed(180.0, 50.0))
                    .with_padding(FlyoutPadding::None)
                    .with_scroll(FlyoutScrollBody::None)
                    .with_avoidance(avoid);
                ui.flyout_simple(FLYOUT_MAIN_KEY, desc, |body| {
                    body.text(90_002, "Panel", TextStyle::default());
                });
            }
            Mode::AnimatedAvoidance => {
                if state.with_frame_exclusion {
                    ui.register_avoidance_exclusion_zone(
                        ExclusionZone::new(Rect::new(80.0, 260.0, 240.0, 120.0)).with_gap(8.0),
                    );
                }
                let avoid = FlyoutAvoidanceConfig {
                    layer: AvoidanceLayerId::CHROME,
                    ..Default::default()
                };
                let desc = FlyoutDesc::floating(Rect::new(100.0, 280.0, 160.0, 60.0))
                    .with_sizing(FlyoutSizing::fixed(160.0, 60.0))
                    .with_padding(FlyoutPadding::None)
                    .with_scroll(FlyoutScrollBody::None)
                    .with_avoidance(avoid);
                ui.flyout_simple(FLYOUT_MAIN_KEY, desc, |body| {
                    body.text(90_003, "Animated", TextStyle::default());
                });
            }
            Mode::SafeMarginNoDoubleSubtract => {
                // 底部居中 400x60 排除区（位于 x=200..600），左侧 x=0..200 保持空闲。
                ui.register_avoidance_exclusion_zone(
                    ExclusionZone::new(Rect::new(200.0, 540.0, 400.0, 60.0)).with_gap(8.0),
                );
                let avoid = FlyoutAvoidanceConfig {
                    layer: AvoidanceLayerId::CHROME,
                    ..Default::default()
                };
                let desc = FlyoutDesc::floating(Rect::new(0.0, 520.0, 120.0, 50.0))
                    .with_sizing(FlyoutSizing::fixed(120.0, 50.0))
                    .with_padding(FlyoutPadding::None)
                    .with_scroll(FlyoutScrollBody::None)
                    .with_safe_margin(state.safe_margin)
                    .with_avoidance(avoid);
                ui.flyout_simple(FLYOUT_MAIN_KEY, desc, |body| {
                    body.text(90_004, "LeftCorner", TextStyle::default());
                });
            }
            Mode::SnapshotConsistency => {
                let bar_desc = RawNodeDesc::container()
                    .absolute()
                    .bounds(0.0, 540.0, 800.0, 60.0);
                ui.container(BOTTOM_BAR_KEY, bar_desc, |_| {});
                ui.register_avoidance_exclusion_node(BOTTOM_BAR_KEY, Some(8.0));

                let fixed_a = FlyoutAvoidanceConfig {
                    layer: AvoidanceLayerId::CHROME,
                    role: AvoidanceRole::Fixed,
                    priority: 100,
                    ..Default::default()
                };

                let fixed_b = FlyoutAvoidanceConfig {
                    layer: AvoidanceLayerId::CHROME,
                    role: AvoidanceRole::Fixed,
                    priority: 90,
                    ..Default::default()
                };

                let dragging = FlyoutAvoidanceConfig {
                    layer: AvoidanceLayerId::CHROME,
                    role: AvoidanceRole::Dragging,
                    ..Default::default()
                };

                let mk = |rect: Rect, avoid: FlyoutAvoidanceConfig| {
                    FlyoutDesc::floating(rect)
                        .with_sizing(FlyoutSizing::fixed(rect.width(), rect.height()))
                        .with_padding(FlyoutPadding::None)
                        .with_scroll(FlyoutScrollBody::None)
                        .with_avoidance(avoid)
                };

                ui.flyout_simple(
                    FLYOUT_FIXED_A_KEY,
                    mk(Rect::new(20.0, 60.0, 120.0, 40.0), fixed_a),
                    |body| {
                        body.text(90_010, "FixedA", TextStyle::default());
                    },
                );
                ui.flyout_simple(
                    FLYOUT_FIXED_B_KEY,
                    mk(Rect::new(620.0, 60.0, 120.0, 40.0), fixed_b),
                    |body| {
                        body.text(90_011, "FixedB", TextStyle::default());
                    },
                );
                ui.flyout_simple(
                    FLYOUT_DRAG_KEY,
                    mk(Rect::new(300.0, 200.0, 120.0, 60.0), dragging),
                    |body| {
                        body.text(90_012, "Dragging", TextStyle::default());
                    },
                );
            }
            Mode::EmptyContainerOnly => {
                // 纯容器帧（无 pending 控件、无浮层），用于验证 layout_pending 早退路径仍能同步刷新/清空帧级排除区。
                if state.with_frame_exclusion {
                    ui.register_avoidance_exclusion_zone(
                        ExclusionZone::new(Rect::new(0.0, 500.0, 800.0, 100.0)).with_gap(8.0),
                    );
                }
                let root = RawNodeDesc::container()
                    .width(Dim::percent(100.0))
                    .height(Dim::percent(100.0));
                ui.container(50_099, root, |_| {});
            }
        }
    }
}

fn overlay_bounds(rt: &AppRuntime<AvoidanceIntegrationApp>, key: u64) -> Rect {
    rt.overlays()
        .stack()
        .entries()
        .iter()
        .find(|e| e.node == key)
        .expect("overlay entry registered")
        .bounds
}

#[test]
fn auto_suspended_flyout_emits_zero_primitives_and_zero_hits() {
    let mut rt = AppRuntime::new(AvoidanceIntegrationApp, Vec2::new(800.0, 600.0));
    rt.set_reduced_motion(true);
    rt.state_mut().mode = Mode::SuspendWhenBlocked;
    rt.state_mut().with_frame_exclusion = false;
    rt.invalidate();
    let visible_report = rt.frame(0.016);
    assert!(visible_report.primitives > 0);
    let visible_bounds = overlay_bounds(&rt, FLYOUT_MAIN_KEY);
    assert!(!visible_bounds.is_empty());

    // 用覆盖全视口的排除区迫使浮层进入 AutoSuspended。
    rt.state_mut().with_frame_exclusion = true;
    rt.state_mut().frame_exclusion_rect = Rect::new(0.0, 0.0, 800.0, 600.0);
    rt.invalidate();
    let suspended_report = rt.frame(0.016);

    assert_eq!(
        suspended_report.primitives, 0,
        "AutoSuspended flyout must emit zero primitives"
    );
    let suspended_bounds = overlay_bounds(&rt, FLYOUT_MAIN_KEY);
    assert_eq!(
        suspended_bounds,
        Rect::ZERO,
        "AutoSuspended flyout bounds must be zeroed"
    );

    // 在挂起浮层原期望位置中心点击，不得触发内部按钮的 Click。
    let center = Vec2::new(
        visible_bounds.origin.x + visible_bounds.width() * 0.5,
        visible_bounds.origin.y + visible_bounds.height() * 0.5,
    );
    rt.pointer_move(center);
    rt.pointer_down(center, PointerButton::Left);
    rt.pointer_up(center, PointerButton::Left);
    assert!(
        rt.state().clicked_keys.is_empty(),
        "AutoSuspended flyout must not register hit targets"
    );
}

#[test]
fn frame_exclusion_zone_clears_immediately_and_preserves_persistent_zone() {
    let mut rt = AppRuntime::new(AvoidanceIntegrationApp, Vec2::new(800.0, 600.0));
    rt.set_reduced_motion(true);
    let persistent_top = ExclusionZone::new(Rect::new(0.0, 0.0, 800.0, 40.0)).with_gap(4.0);
    rt.avoidance_session_mut()
        .register_exclusion_zone(persistent_top);

    rt.state_mut().mode = Mode::DualTrackExclusions;
    rt.state_mut().with_frame_exclusion = true;
    rt.invalidate();
    rt.frame(0.016);

    assert_eq!(rt.avoidance_session().frame_exclusion_zones().len(), 1);
    assert_eq!(rt.avoidance_session().persistent_exclusion_zones().len(), 1);
    let pushed_bounds = overlay_bounds(&rt, FLYOUT_MAIN_KEY);
    assert!(
        pushed_bounds.max().y <= 472.5,
        "expected flyout pushed above bottom bar (<= 472), got {pushed_bounds:?}"
    );

    // 下一帧不再声明帧级排除区：帧级排除区必须立即清空，持久排除区保持不变，浮层回到期望底部位置。
    rt.state_mut().with_frame_exclusion = false;
    rt.invalidate();
    rt.frame(0.016);

    assert!(rt.avoidance_session().frame_exclusion_zones().is_empty());
    assert_eq!(
        rt.avoidance_session().persistent_exclusion_zones(),
        &[persistent_top]
    );
    let restored_bounds = overlay_bounds(&rt, FLYOUT_MAIN_KEY);
    assert!(
        (restored_bounds.origin.y - 500.0).abs() < 1.0,
        "expected flyout restored to y=500 after frame exclusion cleared, got {restored_bounds:?}"
    );
}

#[test]
fn node_key_exclusion_zone_resolves_live_world_rect_with_zero_frame_lag() {
    let mut rt = AppRuntime::new(AvoidanceIntegrationApp, Vec2::new(800.0, 600.0));
    rt.set_reduced_motion(true);
    rt.state_mut().mode = Mode::LiveNodeKeyExclusion;
    rt.invalidate();
    rt.frame(0.016);

    // 首帧（800x600）：底栏位于 y=520..600，浮层首帧即避让至 max.y <= 512。
    let zones_1 = rt.avoidance_session().frame_exclusion_zones();
    assert_eq!(zones_1.len(), 1);
    assert!((zones_1[0].rect.origin.y - 520.0).abs() < 1.0);
    let bounds_1 = overlay_bounds(&rt, FLYOUT_MAIN_KEY);
    assert!(
        bounds_1.max().y <= 512.5,
        "frame 1 flyout should clear y=520 bar with 8dp gap, got {bounds_1:?}"
    );

    // 窗口缩放至 800x400 的同一帧：底栏实时解析为 y=320..400，浮层同帧即避让至 max.y <= 312（零帧滞后）。
    rt.resize(Vec2::new(800.0, 400.0));
    rt.frame(0.016);
    let zones_2 = rt.avoidance_session().frame_exclusion_zones();
    assert_eq!(zones_2.len(), 1);
    assert!(
        (zones_2[0].rect.origin.y - 320.0).abs() < 1.0,
        "expected live y=320 after resize, got {:?}",
        zones_2[0].rect
    );
    let bounds_2 = overlay_bounds(&rt, FLYOUT_MAIN_KEY);
    assert!(
        bounds_2.max().y <= 312.5,
        "frame 2 flyout must clear resized y=320 bar with zero frame lag, got {bounds_2:?}"
    );
}

#[test]
fn avoidance_animation_respects_reduced_motion_and_wakes_until_settled() {
    // 1. 普通模式（reduced_motion = false）：障碍出现后平滑过渡并调度唤醒，收敛后停止空转。
    let mut rt = AppRuntime::new(AvoidanceIntegrationApp, Vec2::new(800.0, 600.0));
    rt.set_reduced_motion(false);
    rt.state_mut().mode = Mode::AnimatedAvoidance;
    rt.state_mut().with_frame_exclusion = false;
    rt.invalidate();
    rt.frame(0.016);

    let start_bounds = overlay_bounds(&rt, FLYOUT_MAIN_KEY);
    assert!((start_bounds.origin.y - 280.0).abs() < 1.0);

    rt.state_mut().with_frame_exclusion = true;
    rt.invalidate();
    rt.frame(0.016);
    let mid_bounds = overlay_bounds(&rt, FLYOUT_MAIN_KEY);
    assert!(
        rt.next_wake_in().is_some(),
        "active avoidance animation must request frame wake"
    );
    assert!(
        mid_bounds.origin.y < start_bounds.origin.y && mid_bounds.origin.y > 192.0,
        "expected intermediate animated y between 192 and 280, got {mid_bounds:?}"
    );

    // 推进若干帧直至动画收敛，随后 next_wake_in 必须恢复 None。
    for _ in 0..40 {
        rt.frame(0.05);
    }
    let settled_bounds = overlay_bounds(&rt, FLYOUT_MAIN_KEY);
    assert!(
        settled_bounds.max().y <= 252.5,
        "expected settled flyout above y=260 obstacle, got {settled_bounds:?}"
    );
    assert_eq!(
        rt.next_wake_in(),
        None,
        "settled avoidance animation must not keep waking"
    );

    // 2. 减弱动态效果（reduced_motion = true）：障碍出现当帧即瞬切至目标位，不产生持续唤醒。
    let mut rt_rm = AppRuntime::new(AvoidanceIntegrationApp, Vec2::new(800.0, 600.0));
    rt_rm.set_reduced_motion(true);
    rt_rm.state_mut().mode = Mode::AnimatedAvoidance;
    rt_rm.state_mut().with_frame_exclusion = false;
    rt_rm.invalidate();
    rt_rm.frame(0.016);

    rt_rm.state_mut().with_frame_exclusion = true;
    rt_rm.invalidate();
    rt_rm.frame(0.016);
    let snapped_bounds = overlay_bounds(&rt_rm, FLYOUT_MAIN_KEY);
    assert!(
        snapped_bounds.max().y <= 252.5,
        "reduced_motion must snap immediately on the first frame, got {snapped_bounds:?}"
    );
    assert_eq!(rt_rm.next_wake_in(), None);
}

#[test]
fn runtime_resize_drives_avoidance_resizing_lock_and_auto_settles() {
    let mut rt = AppRuntime::new(AvoidanceIntegrationApp, Vec2::new(800.0, 600.0));
    rt.frame(0.016);
    assert!(!rt.avoidance_session().is_resizing());

    rt.resize(Vec2::new(640.0, 480.0));
    assert!(
        rt.avoidance_session().is_resizing(),
        "AppRuntime::resize must engage AvoidanceSession resizing lock"
    );
    assert!(
        rt.next_wake_in().is_some(),
        "active resize settle timer must schedule wake"
    );

    // 超过 180ms 静默期后自动解除缩放锁。
    rt.frame(0.20);
    assert!(
        !rt.avoidance_session().is_resizing(),
        "resizing lock must auto-clear after settle window"
    );

    // 显式接口同样可即时切换。
    rt.set_viewport_resizing(true);
    assert!(rt.avoidance_session().is_resizing());
    rt.set_viewport_resizing(false);
    assert!(!rt.avoidance_session().is_resizing());
}

#[test]
fn floating_avoidance_respects_safe_margin_without_double_subtracting_exclusion() {
    let mut rt = AppRuntime::new(AvoidanceIntegrationApp, Vec2::new(800.0, 600.0));
    rt.set_reduced_motion(true);
    rt.state_mut().mode = Mode::SafeMarginNoDoubleSubtract;
    rt.state_mut().safe_margin = 20.0;
    rt.invalidate();
    rt.frame(0.016);

    let bounds = overlay_bounds(&rt, FLYOUT_MAIN_KEY);
    // 尊重节点 safe_margin = 20.0（左缘被钳制到 x >= 20.0）。
    assert!(
        (bounds.origin.x - 20.0).abs() < 1.0,
        "expected x=20 respecting safe_margin, got {bounds:?}"
    );
    // 底部居中排除区在 x=200..600，左侧空位不应被 compute_safe_viewport 全宽切掉造成双重扣减。
    assert!(
        (bounds.origin.y - 520.0).abs() < 1.0,
        "expected y=520 in left side of bottom bar without double subtraction, got {bounds:?}"
    );
}

#[test]
fn runtime_drag_barrier_snapshot_matches_live_frame_obstacles() {
    let mut rt = AppRuntime::new(AvoidanceIntegrationApp, Vec2::new(800.0, 600.0));
    rt.set_reduced_motion(true);
    let persistent_top = ExclusionZone::new(Rect::new(0.0, 0.0, 800.0, 36.0)).with_gap(4.0);
    rt.avoidance_session_mut()
        .register_exclusion_zone(persistent_top);

    rt.state_mut().mode = Mode::SnapshotConsistency;
    rt.invalidate();
    rt.frame(0.016);

    let snap = rt.drag_barrier_snapshot(AvoidanceLayerId::CHROME, Some(FLYOUT_FIXED_A_KEY));
    assert_eq!(snap.safe_area, Rect::new(8.0, 8.0, 784.0, 584.0));
    assert_eq!(snap.exclusion_zones.len(), 2);
    // 仅包含同层 Fixed B（排除 Fixed A，且不含 Dragging）。
    assert_eq!(snap.fixed_obstacles.len(), 1);
    assert!((snap.fixed_obstacles[0].origin.x - 620.0).abs() < 1.0);

    // 将快照直接喂给 solve_drag_constraint：试图把 Dragging 浮层拖进底栏排除区应被硬阻挡在 y + h <= 540 - 8。
    let prev = Rect::new(300.0, 400.0, 120.0, 60.0);
    let desired_into_bar = Vec2::new(300.0, 520.0);
    let hard = snap.hard_obstacles();
    let res = solve_drag_constraint(
        prev,
        desired_into_bar,
        snap.safe_area,
        snap.default_gap,
        &hard,
        DragBarrierPolicy::HardSlide,
    );
    assert!(res.blocked_y);
    assert!(
        res.rect.max().y <= 532.0 + 1e-3,
        "drag must be hard-blocked before bottom bar with gap, got {:?}",
        res.rect
    );
}

#[test]
fn pure_container_early_return_frame_clears_stale_frame_exclusion_zones() {
    let mut rt = AppRuntime::new(AvoidanceIntegrationApp, Vec2::new(800.0, 600.0));
    rt.state_mut().mode = Mode::EmptyContainerOnly;
    rt.state_mut().with_frame_exclusion = true;
    rt.invalidate();
    rt.frame(0.016);
    assert_eq!(rt.avoidance_session().frame_exclusion_zones().len(), 1);

    // 下一帧不再声明任何排除区且走纯容器早退分支：旧帧级排除区必须立即清空。
    rt.state_mut().with_frame_exclusion = false;
    rt.invalidate();
    rt.frame(0.016);
    assert!(
        rt.avoidance_session().frame_exclusion_zones().is_empty(),
        "early-return pure container frame must clear stale frame exclusion zones"
    );
}
