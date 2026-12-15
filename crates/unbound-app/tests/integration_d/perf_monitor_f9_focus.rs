//! `F9` 独立性能监测器动态 `FocusScope`、`FocusRing` 与键盘操作验收测试（#1607）。
//!
//! 覆盖工单 #1607 全部验收标准：
//! 1. `!click_through` 下向宿主 `FocusTree` 注册 `is_landmark = true` 单停点 `Roving` `FocusScope`，
//!    支持 `F6` 切入、双层 `SubElement::FocusRing` 发射与指针点击零闪环；
//! 2. `Roving` 方向键 + `Enter`/`Space` 完整操作紧凑/展开、暂停/继续、切换指标、切换停靠角与复制摘要；
//! 3. 焦点位于 `F9` 浮层时按 `Esc` 准确归还宿主先前焦点且保持浮层开启（含单/多地标宿主场景）；
//! 4. `click_through == true` 时发射零焦点节点，`F6`/`Tab`/鼠标完全穿透，且全程宿主 `UiWorld` 变更数为 0。

use unbound_abi::{Edges, NodeFlags, RawNodeDesc};
use unbound_app::testing::KeyboardA11yHarness;
use unbound_app::{
    AppContext, AppEvent, AppKey, Application, DirtyFlags, EventOutcome, MANAGED_PERF_MONITOR_KEY,
    Modifiers, PERF_MONITOR_FOCUS_SCOPE_ID, ViewBuilder, is_perf_monitor_focus_id,
};
use unbound_devtools::DEVTOOLS_PANEL_Z_MAX;
use unbound_input::{FocusId, TabNavigationMode};
use unbound_math::{Rect, Vec2};
use unbound_widgets::performance_monitor::{
    DEFAULT_PERF_MARGIN, PerformanceChartMetric, PerformanceMonitorCorner, PerformanceMonitorMode,
    copy_button_key, corner_button_key, expand_button_key, metric_tab_key, pause_button_key,
    place_performance_monitor, toggle_button_key,
};

const ROOT_KEY: u64 = 9101;
const CHILD_A_KEY: u64 = 9102;
const CHILD_B_KEY: u64 = 9103;
const HOST_BG_CLICK_KEY: u64 = 9104;

#[derive(Default)]
struct PerfMonitorTestState {
    host_bg_clicks: u32,
}

struct PerfMonitorHostApp {
    with_host_landmark: bool,
}

impl Application for PerfMonitorHostApp {
    type State = PerfMonitorTestState;

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
        PerfMonitorTestState::default()
    }

    fn reduce(
        &mut self,
        state: &mut Self::State,
        event: AppEvent,
        _ctx: &mut AppContext,
    ) -> EventOutcome {
        if let AppEvent::Click { node, .. } = event
            && node == HOST_BG_CLICK_KEY
        {
            state.host_bg_clicks = state.host_bg_clicks.saturating_add(1);
            return EventOutcome::new(DirtyFlags::PAINT);
        }
        EventOutcome::new(DirtyFlags::NONE)
    }

    fn view(&mut self, _state: &Self::State, ui: &mut ViewBuilder<'_>) {
        let root = RawNodeDesc::container()
            .size(1280.0, 800.0)
            .padding(Edges::all(12.0));
        ui.container(ROOT_KEY, root, |ui| {
            let build_children = |ui: &mut ViewBuilder<'_>| {
                ui.button(CHILD_A_KEY, unbound_widgets::ButtonDesc::label("Host A"));
                ui.button(CHILD_B_KEY, unbound_widgets::ButtonDesc::label("Host B"));

                // 覆盖右下角区域的宿主背景可点击块，用于验证 `click_through == true` 鼠标穿透。
                let bg = RawNodeDesc::default()
                    .size(1256.0, 690.0)
                    .flags(NodeFlags::INTERACTIVE);
                ui.container(HOST_BG_CLICK_KEY, bg, |_| {});
            };
            if self.with_host_landmark {
                ui.landmark_scope(
                    unbound_app::ScopeId::new(unbound_app::FocusId::new(9199)),
                    build_children,
                );
            } else {
                build_children(ui);
            }
        });
    }
}

fn new_harness(with_host_landmark: bool) -> KeyboardA11yHarness<PerfMonitorHostApp> {
    let mut h = KeyboardA11yHarness::new(PerfMonitorHostApp { with_host_landmark }, 1280, 800);
    h.settle_frame();
    h
}

/// 验收 1：`!click_through` 下注册 `is_landmark = true` 单停点 `Roving` `FocusScope`，
/// 支持 `F6` 切入、发射双层 `SubElement::FocusRing`、单停点 `Tab` 穿梭与鼠标点击零闪环。
#[test]
fn f9_overlay_dynamic_landmark_f6_entry_roving_and_focus_ring() {
    let mut h = new_harness(false);
    let baseline_world_nodes = h.host_world_node_count();

    // 聚焦宿主控件 A，随后按 F9 开启性能监测浮层。
    h.tab();
    h.assert_focused(Some(CHILD_A_KEY));

    let (_, consumed) = h.key_tap(AppKey::F(9), Modifiers::default());
    assert!(
        consumed,
        "F9 must be consumed to toggle performance monitor"
    );
    h.settle_frame();
    assert!(h.runtime().performance().is_overlay_visible());
    assert_eq!(
        h.host_world_node_count(),
        baseline_world_nodes,
        "opening F9 overlay must not mutate host UiWorld"
    );

    // 验证宿主 FocusTree 中已动态注册 `is_landmark = true` 且单停点 Roving 的独立 FocusScope。
    let scope = h
        .runtime()
        .focus_tree()
        .scope(PERF_MONITOR_FOCUS_SCOPE_ID)
        .expect("F9 overlay must register independent FocusScope when !click_through");
    assert!(
        scope.is_landmark,
        "F9 FocusScope must set is_landmark = true"
    );
    assert_eq!(
        scope.navigation,
        TabNavigationMode::Once,
        "F9 FocusScope must be a single Tab stop (TabNavigationMode::Once)"
    );
    assert!(
        scope.roving.is_some(),
        "F9 FocusScope must configure RovingPolicy for internal arrow navigation"
    );

    // 按 F6 切入 F9 浮层，验证焦点进入首控项并显示双层 SubElement::FocusRing。
    let (_, f6_consumed) = h.key_tap(AppKey::F(6), Modifiers::default());
    assert!(f6_consumed, "F6 must enter F9 landmark scope");
    h.settle_frame();

    let first_btn = pause_button_key(MANAGED_PERF_MONITOR_KEY);
    h.assert_focused(Some(first_btn));
    h.assert_focus_visible(true);

    let rings = KeyboardA11yHarness::<PerfMonitorHostApp>::filter_focus_ring_primitives(
        &h.runtime().scene().primitives,
    );
    assert!(
        rings.len() >= 2,
        "keyboard-focused F9 control must emit double-layer SubElement::FocusRing, got {}",
        rings.len()
    );
    let z_inner = DEVTOOLS_PANEL_Z_MAX.saturating_sub(1);
    let z_outer = DEVTOOLS_PANEL_Z_MAX;
    let inner = rings
        .iter()
        .find(|p| ((p.z_and_opacity >> 16) as u16) == z_inner)
        .expect("inner FocusRing layer must be emitted in DEBUG_LAYER");
    let outer = rings
        .iter()
        .find(|p| ((p.z_and_opacity >> 16) as u16) == z_outer)
        .expect("outer FocusRing layer must be emitted in DEBUG_LAYER");
    assert!(
        outer.size[0] >= inner.size[0]
            && outer.size[1] >= inner.size[1]
            && outer.local_pos[0] <= inner.local_pos[0]
            && outer.local_pos[1] <= inner.local_pos[1],
        "outer FocusRing must enclose inner FocusRing"
    );

    // 验证单停点契约：在 F9 浮层内按一次 Tab 直接离开 F9 回到宿主控件，绝不逐个按钮停靠。
    h.tab();
    h.settle_frame();
    let after_tab = h.focused().expect("Tab from F9 must land on a host node");
    assert!(
        !is_perf_monitor_focus_id(FocusId::new(after_tab)),
        "Tab must exit single-stop F9 scope back to host, got {after_tab}"
    );

    // 验证鼠标点击（FocusCause::Pointer）F9 控件时绝不闪出焦点环。
    let vp = Rect::new(0.0, 0.0, 1280.0, 800.0);
    let overlay_rect = place_performance_monitor(
        vp,
        h.runtime().performance().monitor_state.corner,
        PerformanceMonitorMode::Standard,
        DEFAULT_PERF_MARGIN,
    );
    // Standard 模式顶栏最右侧为 Expand 按钮。
    let expand_click = Vec2::new(overlay_rect.max().x - 20.0, overlay_rect.origin.y + 16.0);
    h.click(expand_click);
    h.settle_frame();
    assert_eq!(
        h.runtime().performance().monitor_state.mode,
        PerformanceMonitorMode::Expanded
    );
    assert!(
        !h.focus_visible(),
        "pointer click on F9 control must keep focus_visible == false"
    );
    let pointer_rings = KeyboardA11yHarness::<PerfMonitorHostApp>::filter_focus_ring_primitives(
        &h.runtime().scene().primitives,
    );
    assert!(
        pointer_rings.is_empty(),
        "pointer click on F9 control must emit zero FocusRing primitives, got {}",
        pointer_rings.len()
    );
    assert_eq!(
        h.host_world_node_count(),
        baseline_world_nodes,
        "F9 focus/ring interactions must keep host UiWorld mutations at 0"
    );
}

/// 验收 2：在 `F9` 浮层内部通过 `Roving` 方向键与 `Enter`/`Space` 完整操作全部控制项：
/// 暂停/继续、复制摘要、切换停靠角、切换指标、紧凑/标准/展开切换。
#[test]
fn f9_overlay_roving_keyboard_controls_all_actions() {
    let mut h = new_harness(false);
    let baseline_world_nodes = h.host_world_node_count();

    // 开启 F9 浮层并通过 F6 切入。
    h.key_tap(AppKey::F(9), Modifiers::default());
    h.settle_frame();
    h.key_tap(AppKey::F(6), Modifiers::default());
    h.settle_frame();

    // 1. 首项：Pause/Resume（Enter 暂停，Space 恢复）。
    h.assert_focused(Some(pause_button_key(MANAGED_PERF_MONITOR_KEY)));
    assert!(!h.runtime().performance().monitor_state.paused);
    h.enter();
    h.settle_frame();
    assert!(
        h.runtime().performance().monitor_state.paused,
        "Enter on Pause button must freeze sampling"
    );
    h.space();
    h.settle_frame();
    assert!(
        !h.runtime().performance().monitor_state.paused,
        "Space on Pause button must resume sampling"
    );

    // 2. Right -> Copy（复制快照摘要至剪贴板）。
    h.key_tap(AppKey::Right, Modifiers::default());
    h.settle_frame();
    h.assert_focused(Some(copy_button_key(MANAGED_PERF_MONITOR_KEY)));
    h.enter();
    h.settle_frame();
    let copied = h
        .runtime()
        .clipboard_get()
        .expect("Copy button must write performance summary to clipboard");
    assert!(
        copied.contains("FPS:") && copied.contains("Frame:"),
        "copied summary must match PerformanceSnapshot::format_summary, got: {copied}"
    );

    // 3. Right -> Corner（顺时针切换停靠角 BottomRight -> BottomLeft）。
    h.key_tap(AppKey::Right, Modifiers::default());
    h.settle_frame();
    h.assert_focused(Some(corner_button_key(MANAGED_PERF_MONITOR_KEY)));
    assert_eq!(
        h.runtime().performance().monitor_state.corner,
        PerformanceMonitorCorner::BottomRight
    );
    h.enter();
    h.settle_frame();
    assert_eq!(
        h.runtime().performance().monitor_state.corner,
        PerformanceMonitorCorner::BottomLeft
    );

    // 4. Right -> Collapse（切换紧凑 Compact，再按 Enter 切回 Standard）。
    h.key_tap(AppKey::Right, Modifiers::default());
    h.settle_frame();
    h.assert_focused(Some(toggle_button_key(MANAGED_PERF_MONITOR_KEY)));
    h.enter();
    h.settle_frame();
    assert_eq!(
        h.runtime().performance().monitor_state.mode,
        PerformanceMonitorMode::Compact
    );
    // Compact 态下唯一可聚焦按钮仍为 toggle_button_key，直接按 Enter 切回 Standard。
    h.assert_focused(Some(toggle_button_key(MANAGED_PERF_MONITOR_KEY)));
    h.enter();
    h.settle_frame();
    assert_eq!(
        h.runtime().performance().monitor_state.mode,
        PerformanceMonitorMode::Standard
    );

    // 5. Rove 到第二个指标标签（GPU ms）并按 Enter 切换指标。
    h.key_tap(AppKey::Right, Modifiers::default()); // -> Expand
    h.settle_frame();
    h.assert_focused(Some(expand_button_key(MANAGED_PERF_MONITOR_KEY)));
    h.key_tap(AppKey::Right, Modifiers::default()); // -> Metric tab 0 (Frame ms)
    h.key_tap(AppKey::Right, Modifiers::default()); // -> Metric tab 1 (GPU ms)
    h.settle_frame();
    h.assert_focused(Some(metric_tab_key(MANAGED_PERF_MONITOR_KEY, 1)));
    h.enter();
    h.settle_frame();
    assert_eq!(
        h.runtime().performance().monitor_state.metric,
        PerformanceChartMetric::GpuTimeMs
    );

    // 6. Left 回退到 Expand 按钮并按 Enter 切至 Expanded 完整面板态。
    h.key_tap(AppKey::Left, Modifiers::default()); // -> Metric tab 0
    h.key_tap(AppKey::Left, Modifiers::default()); // -> Expand
    h.settle_frame();
    h.assert_focused(Some(expand_button_key(MANAGED_PERF_MONITOR_KEY)));
    h.enter();
    h.settle_frame();
    assert_eq!(
        h.runtime().performance().monitor_state.mode,
        PerformanceMonitorMode::Expanded
    );
    assert_eq!(
        h.host_world_node_count(),
        baseline_world_nodes,
        "all F9 keyboard actions must preserve zero host UiWorld mutations"
    );
}

/// 验收 3：焦点位于 `F9` 浮层时按 `Esc` 准确归还宿主先前焦点且保持浮层开启（单地标与多地标双测）。
#[test]
fn f9_overlay_escape_restores_host_focus_and_keeps_overlay_open() {
    for with_host_landmark in [false, true] {
        let mut h = new_harness(with_host_landmark);
        let baseline_world_nodes = h.host_world_node_count();

        // 聚焦宿主第二个控件 CHILD_B_KEY。
        h.tab();
        h.assert_focused(Some(CHILD_A_KEY));
        h.tab();
        h.assert_focused(Some(CHILD_B_KEY));

        // 开启 F9 浮层，通过 F6 切入并在浮层内漫游至其他控制项。
        h.key_tap(AppKey::F(9), Modifiers::default());
        h.settle_frame();
        h.key_tap(AppKey::F(6), Modifiers::default());
        h.settle_frame();
        assert!(
            h.focused()
                .is_some_and(|k| is_perf_monitor_focus_id(FocusId::new(k))),
            "with_host_landmark={with_host_landmark}: F6 must enter F9 overlay"
        );
        h.key_tap(AppKey::Right, Modifiers::default());
        h.settle_frame();
        h.assert_focused(Some(copy_button_key(MANAGED_PERF_MONITOR_KEY)));

        // 按 Esc：准确归还宿主先前的 CHILD_B_KEY 焦点，同时保持 F9 浮层开启。
        let (_, esc_consumed) = h.escape();
        assert!(esc_consumed, "Esc inside F9 overlay must be consumed");
        h.settle_frame();
        h.assert_focused(Some(CHILD_B_KEY));
        assert!(
            h.runtime().performance().is_overlay_visible(),
            "with_host_landmark={with_host_landmark}: Esc must return focus without closing F9 overlay"
        );
        assert_eq!(h.host_world_node_count(), baseline_world_nodes);
    }
}

/// 验收 4：`click_through == true` 模式下发射零焦点节点，`F6`/`Tab`/鼠标完全穿透，
/// 且动态切换 `click_through` 时无悬空焦点残留、全程宿主 `UiWorld` 变更数为 0。
#[test]
fn f9_overlay_click_through_emits_zero_focus_nodes_and_full_passthrough() {
    let mut h = new_harness(false);
    let baseline_world_nodes = h.host_world_node_count();

    // 开启 F9 并切入 click_through == true。
    h.key_tap(AppKey::F(9), Modifiers::default());
    h.runtime_mut().performance_mut().click_through = true;
    h.runtime_mut().request_full_rebuild();
    h.settle_frame();
    assert!(h.runtime().performance().is_overlay_visible());

    // 1. FocusTree 绝不能注册 PERF_MONITOR_FOCUS_SCOPE_ID 或任何 F9 焦点节点。
    assert!(
        h.runtime()
            .focus_tree()
            .scope(PERF_MONITOR_FOCUS_SCOPE_ID)
            .is_none(),
        "click_through == true must not register F9 FocusScope"
    );
    assert!(
        !h.runtime()
            .focus_tree()
            .is_focusable(FocusId::new(pause_button_key(MANAGED_PERF_MONITOR_KEY))),
        "click_through == true must emit zero F9 FocusNodes"
    );

    // 2. F6 与 Tab 完全穿透，焦点绝不进入 F9 浮层。
    h.tab();
    h.assert_focused(Some(CHILD_A_KEY));
    h.key_tap(AppKey::F(6), Modifiers::default());
    h.settle_frame();
    h.assert_focused(Some(CHILD_A_KEY));

    for _ in 0..6 {
        h.tab();
        h.settle_frame();
        let focused = h.focused().expect("Tab must stay on host nodes");
        assert!(
            !is_perf_monitor_focus_id(FocusId::new(focused)),
            "click_through == true must never allow Tab into F9 overlay, got {focused}"
        );
    }

    // 3. 鼠标点击 F9 浮层区域完全穿透至下方宿主节点，不触发任何 F9 按钮。
    let vp = Rect::new(0.0, 0.0, 1280.0, 800.0);
    let overlay_rect = place_performance_monitor(
        vp,
        h.runtime().performance().monitor_state.corner,
        PerformanceMonitorMode::Standard,
        DEFAULT_PERF_MARGIN,
    );
    let click_on_overlay = Vec2::new(overlay_rect.max().x - 20.0, overlay_rect.origin.y + 16.0);
    let before_clicks = h.state().host_bg_clicks;
    h.click(click_on_overlay);
    h.settle_frame();
    assert_eq!(
        h.runtime().performance().monitor_state.mode,
        PerformanceMonitorMode::Standard,
        "click_through == true must ignore mouse clicks on F9 overlay"
    );
    assert_eq!(
        h.state().host_bg_clicks,
        before_clicks + 1,
        "click_through == true must pass mouse click through to host node underneath"
    );

    // 4. 动态热切换：关闭 click_through -> F6 切入 F9 -> 再开启 click_through -> 焦点自动对账清零且零焦点环。
    h.runtime_mut().performance_mut().click_through = false;
    h.runtime_mut().request_full_rebuild();
    h.settle_frame();
    h.key_tap(AppKey::F(6), Modifiers::default());
    h.settle_frame();
    assert!(
        h.focused()
            .is_some_and(|k| is_perf_monitor_focus_id(FocusId::new(k))),
        "disabling click_through must dynamically re-enroll F9 overlay into F6 ring"
    );

    h.runtime_mut().performance_mut().click_through = true;
    h.runtime_mut().request_full_rebuild();
    h.settle_frame();
    assert!(
        h.focused()
            .is_none_or(|k| !is_perf_monitor_focus_id(FocusId::new(k))),
        "re-enabling click_through must reconcile away F9 focus with zero dangling focus"
    );
    let overlay_rings: Vec<_> =
        KeyboardA11yHarness::<PerfMonitorHostApp>::filter_focus_ring_primitives(
            &h.runtime().scene().primitives,
        )
        .into_iter()
        .filter(|p| {
            let ox0 = overlay_rect.origin.x - 16.0;
            let oy0 = overlay_rect.origin.y - 16.0;
            let ox1 = overlay_rect.max().x + 16.0;
            let oy1 = overlay_rect.max().y + 16.0;
            p.local_pos[0] + p.size[0] > ox0
                && p.local_pos[0] < ox1
                && p.local_pos[1] + p.size[1] > oy0
                && p.local_pos[1] < oy1
        })
        .collect();
    assert!(
        overlay_rings.is_empty(),
        "re-enabling click_through must emit zero FocusRing primitives on F9 overlay"
    );
    assert_eq!(
        h.host_world_node_count(),
        baseline_world_nodes,
        "click_through lifecycle must keep host UiWorld mutations strictly at 0"
    );
}
