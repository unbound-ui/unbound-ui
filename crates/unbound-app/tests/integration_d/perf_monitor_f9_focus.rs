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

#[test]
fn f9_overlay_dynamic_landmark_f6_entry_roving_and_focus_ring() {
    let mut h = new_harness(false);
    let baseline_world_nodes = h.host_world_node_count();

    h.tab();
    h.assert_focused(Some(CHILD_A_KEY));

    let (_, consumed) = h.key_tap(
        AppKey::Character('o'),
        Modifiers {
            ctrl: true,
            shift: true,
            ..Modifiers::default()
        },
    );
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

    h.tab();
    h.settle_frame();
    let after_tab = h.focused().expect("Tab from F9 must land on a host node");
    assert!(
        !is_perf_monitor_focus_id(FocusId::new(after_tab)),
        "Tab must exit single-stop F9 scope back to host, got {after_tab}"
    );

    let vp = Rect::new(0.0, 0.0, 1280.0, 800.0);
    let overlay_rect = place_performance_monitor(
        vp,
        h.runtime().performance().monitor_state.corner,
        PerformanceMonitorMode::Standard,
        DEFAULT_PERF_MARGIN,
    );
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

#[test]
fn f9_overlay_roving_keyboard_controls_all_actions() {
    let mut h = new_harness(false);
    let baseline_world_nodes = h.host_world_node_count();

    h.key_tap(
        AppKey::Character('o'),
        Modifiers {
            ctrl: true,
            shift: true,
            ..Modifiers::default()
        },
    );
    h.settle_frame();
    h.key_tap(AppKey::F(6), Modifiers::default());
    h.settle_frame();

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

    h.key_tap(AppKey::Right, Modifiers::default());
    h.settle_frame();
    h.assert_focused(Some(toggle_button_key(MANAGED_PERF_MONITOR_KEY)));
    h.enter();
    h.settle_frame();
    assert_eq!(
        h.runtime().performance().monitor_state.mode,
        PerformanceMonitorMode::Compact
    );
    h.assert_focused(Some(toggle_button_key(MANAGED_PERF_MONITOR_KEY)));
    h.enter();
    h.settle_frame();
    assert_eq!(
        h.runtime().performance().monitor_state.mode,
        PerformanceMonitorMode::Standard
    );

    h.key_tap(AppKey::Right, Modifiers::default());
    h.settle_frame();
    h.assert_focused(Some(expand_button_key(MANAGED_PERF_MONITOR_KEY)));
    h.key_tap(AppKey::Right, Modifiers::default());
    h.key_tap(AppKey::Right, Modifiers::default());
    h.settle_frame();
    h.assert_focused(Some(metric_tab_key(MANAGED_PERF_MONITOR_KEY, 1)));
    h.enter();
    h.settle_frame();
    assert_eq!(
        h.runtime().performance().monitor_state.metric,
        PerformanceChartMetric::GpuTimeMs
    );

    h.key_tap(AppKey::Left, Modifiers::default());
    h.key_tap(AppKey::Left, Modifiers::default());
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

#[test]
fn f9_overlay_escape_restores_host_focus_and_keeps_overlay_open() {
    for with_host_landmark in [false, true] {
        let mut h = new_harness(with_host_landmark);
        let baseline_world_nodes = h.host_world_node_count();

        h.tab();
        h.assert_focused(Some(CHILD_A_KEY));
        h.tab();
        h.assert_focused(Some(CHILD_B_KEY));

        h.key_tap(
            AppKey::Character('o'),
            Modifiers {
                ctrl: true,
                shift: true,
                ..Modifiers::default()
            },
        );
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

#[test]
fn f9_overlay_click_through_emits_zero_focus_nodes_and_full_passthrough() {
    let mut h = new_harness(false);
    let baseline_world_nodes = h.host_world_node_count();

    h.key_tap(
        AppKey::Character('o'),
        Modifiers {
            ctrl: true,
            shift: true,
            ..Modifiers::default()
        },
    );
    h.runtime_mut().performance_mut().click_through = true;
    h.runtime_mut().request_full_rebuild();
    h.settle_frame();
    assert!(h.runtime().performance().is_overlay_visible());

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

#[test]
fn f9_overlay_backdrop_and_solid_surface_survival_without_host_pollution() {
    use unbound_gpu::data::PrimType;
    use unbound_theme::{SurfaceStyle, ThemeKind};

    let mut h = new_harness(false);
    h.runtime_mut().context_mut().set_transparency_enabled(true);
    h.runtime_mut()
        .context_mut()
        .set_surface_style(SurfaceStyle::Acrylic);
    h.runtime_mut().request_full_rebuild();
    h.settle_frame();
    assert_eq!(h.runtime().host_backdrop_count(), 0);

    h.key_tap(
        AppKey::Character('o'),
        Modifiers {
            ctrl: true,
            shift: true,
            ..Modifiers::default()
        },
    );
    let report = h.runtime_mut().frame(0.016);
    assert!(
        !report.backdrops.is_empty(),
        "Acrylic F9 overlay must keep its BackdropRequest in FrameReport.backdrops"
    );
    assert_eq!(
        h.runtime().host_backdrop_count(),
        0,
        "F9 overlay backdrop must not pollute host_backdrop_count"
    );

    let vp = Rect::new(0.0, 0.0, 1280.0, 800.0);
    let overlay_rect = h
        .runtime()
        .performance()
        .effective_overlay_rect(vp, h.runtime().context().title_bar_safe_insets());
    let has_shadow = h.runtime().scene().primitives.iter().any(|p| {
        (p.prim_type() == PrimType::Shadow || p.shadow_blur > 0)
            && p.local_pos[0] + p.size[0] >= overlay_rect.origin.x
            && p.local_pos[0] <= overlay_rect.max().x
            && p.local_pos[1] + p.size[1] >= overlay_rect.origin.y
            && p.local_pos[1] <= overlay_rect.max().y
    });
    assert!(
        has_shadow,
        "Acrylic F9 overlay must resolve elevation shadow from out.surfaces"
    );

    h.runtime_mut().set_theme(ThemeKind::HighContrast);
    h.runtime_mut().request_full_rebuild();
    let hc_report = h.runtime_mut().frame(0.016);
    assert!(
        hc_report.backdrops.is_empty(),
        "HighContrast F9 overlay must fall back to solid with zero backdrop requests"
    );
    let none_tok = u32::from(unbound_theme::Token::NONE.raw());
    let has_solid_fill = h.runtime().scene().primitives.iter().any(|p| {
        let z = (p.z_and_opacity >> 16) as u16;
        z >= unbound_abi::PERF_MONITOR_Z_BASE
            && p.prim_type() == PrimType::RoundedRect
            && (p.local_pos[0] - overlay_rect.origin.x).abs() <= 1.0
            && (p.local_pos[1] - overlay_rect.origin.y).abs() <= 1.0
            && (p.size[0] - overlay_rect.size.x).abs() <= 1.0
            && (p.size[1] - overlay_rect.size.y).abs() <= 1.0
            && p.fill_token_or_uv != none_tok
    });
    assert!(
        has_solid_fill,
        "HighContrast/Solid F9 overlay must emit a filled background primitive"
    );
}

#[test]
fn f9_overlay_z_order_monotonic_above_topmost_and_below_focus_ring() {
    let mut h = new_harness(false);
    h.key_tap(
        AppKey::Character('o'),
        Modifiers {
            ctrl: true,
            shift: true,
            ..Modifiers::default()
        },
    );
    h.settle_frame();
    h.key_tap(AppKey::F(6), Modifiers::default());
    h.settle_frame();

    let vp = Rect::new(0.0, 0.0, 1280.0, 800.0);
    let overlay_rect = h
        .runtime()
        .performance()
        .effective_overlay_rect(vp, h.runtime().context().title_bar_safe_insets());
    let z_ring_inner = DEVTOOLS_PANEL_Z_MAX.saturating_sub(1);

    let overlay_zs: Vec<u16> = h
        .runtime()
        .scene()
        .primitives
        .iter()
        .filter(|p| {
            let z = (p.z_and_opacity >> 16) as u16;
            z >= unbound_abi::DEVTOOLS_Z_BASE
                && z < z_ring_inner
                && p.local_pos[0] + p.size[0] > overlay_rect.origin.x - 40.0
                && p.local_pos[0] < overlay_rect.max().x + 40.0
                && p.local_pos[1] + p.size[1] > overlay_rect.origin.y - 40.0
                && p.local_pos[1] < overlay_rect.max().y + 40.0
        })
        .map(|p| (p.z_and_opacity >> 16) as u16)
        .collect();

    assert!(
        !overlay_zs.is_empty(),
        "F9 overlay must emit primitives inside DEVTOOLS_Z_BASE band"
    );
    for z in overlay_zs {
        assert!(
            z > unbound_abi::LAYER_Z_BUSINESS_MAX,
            "F9 primitive z={z} must be strictly above LayerTier::TopMost ({})",
            unbound_abi::LAYER_Z_BUSINESS_MAX
        );
        assert!(
            z >= unbound_abi::PERF_MONITOR_Z_BASE.saturating_sub(1),
            "F9 primitive z={z} must sit in PERF_MONITOR_Z_BASE band ({})",
            unbound_abi::PERF_MONITOR_Z_BASE
        );
        assert!(
            z < z_ring_inner,
            "F9 primitive z={z} must be strictly below FocusRing ({z_ring_inner})"
        );
    }
}

#[test]
fn f9_overlay_top_dock_avoids_title_bar_safe_insets_ltr_rtl_and_no_chrome() {
    use unbound_widgets::place_performance_monitor_with_safe_insets;

    let vp = Rect::new(0.0, 0.0, 1280.0, 800.0);
    for corner in [
        PerformanceMonitorCorner::TopLeft,
        PerformanceMonitorCorner::TopRight,
    ] {
        let no_chrome = place_performance_monitor_with_safe_insets(
            vp,
            corner,
            PerformanceMonitorMode::Standard,
            DEFAULT_PERF_MARGIN,
            Edges::ZERO,
        );
        assert!(
            (no_chrome.origin.y - (vp.origin.y + DEFAULT_PERF_MARGIN)).abs() < 1e-3,
            "without custom title bar, {corner:?} must have zero extra top offset"
        );

        let ltr_insets = Edges::ltrb(0.0, 38.0, 138.0, 0.0);
        let ltr_rect = place_performance_monitor_with_safe_insets(
            vp,
            corner,
            PerformanceMonitorMode::Standard,
            DEFAULT_PERF_MARGIN,
            ltr_insets,
        );
        assert!(
            ltr_rect.origin.y >= vp.origin.y + ltr_insets.top + DEFAULT_PERF_MARGIN - 1e-3,
            "LTR {corner:?} top edge {} must clear title bar safe inset",
            ltr_rect.origin.y
        );

        let rtl_insets = Edges::ltrb(138.0, 42.0, 0.0, 0.0);
        let rtl_rect = place_performance_monitor_with_safe_insets(
            vp,
            corner,
            PerformanceMonitorMode::Standard,
            DEFAULT_PERF_MARGIN,
            rtl_insets,
        );
        assert!(
            rtl_rect.origin.y >= vp.origin.y + rtl_insets.top + DEFAULT_PERF_MARGIN - 1e-3,
            "RTL {corner:?} top edge {} must clear title bar safe inset",
            rtl_rect.origin.y
        );
    }

    struct CustomChromeApp {
        title_bar_height: f32,
    }
    impl Application for CustomChromeApp {
        type State = ();
        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {}
        fn reduce(
            &mut self,
            _state: &mut Self::State,
            _event: AppEvent,
            _ctx: &mut AppContext,
        ) -> EventOutcome {
            EventOutcome::new(DirtyFlags::NONE)
        }
        fn view(&mut self, _state: &Self::State, ui: &mut ViewBuilder<'_>) {
            ui.set_devtools_top_inset(self.title_bar_height);
            ui.container(9201, RawNodeDesc::container().size(1280.0, 800.0), |_| {});
        }
    }

    let title_bar_height = 56.0;
    let mut h = KeyboardA11yHarness::new(CustomChromeApp { title_bar_height }, 1280, 800);
    h.settle_frame();
    h.key_tap(
        AppKey::Character('o'),
        Modifiers {
            ctrl: true,
            shift: true,
            ..Modifiers::default()
        },
    );
    h.settle_frame();

    for corner in [
        PerformanceMonitorCorner::TopLeft,
        PerformanceMonitorCorner::TopRight,
    ] {
        h.runtime_mut().performance_mut().monitor_state.corner = corner;
        h.runtime_mut().request_full_rebuild();
        h.settle_frame();
        let rect = h
            .runtime()
            .performance()
            .effective_overlay_rect(vp, h.runtime().perf_monitor_safe_insets());
        assert!(
            rect.origin.y >= title_bar_height + DEFAULT_PERF_MARGIN - 1e-3,
            "custom title bar {corner:?} top edge {} must be >= {}",
            rect.origin.y,
            title_bar_height + DEFAULT_PERF_MARGIN
        );
    }
}

#[test]
fn f9_overlay_pointer_hover_consumes_clicks_and_drag_clamps_with_blur_downgrade() {
    use unbound_input::pointer::PointerButton;
    use unbound_theme::SurfaceStyle;

    let mut h = new_harness(false);
    h.runtime_mut().context_mut().set_transparency_enabled(true);
    h.runtime_mut()
        .context_mut()
        .set_surface_style(SurfaceStyle::Acrylic);
    h.key_tap(
        AppKey::Character('o'),
        Modifiers {
            ctrl: true,
            shift: true,
            ..Modifiers::default()
        },
    );
    h.settle_frame();

    let vp = Rect::new(0.0, 0.0, 1280.0, 800.0);
    let initial_rect = h
        .runtime()
        .performance()
        .effective_overlay_rect(vp, h.runtime().context().title_bar_safe_insets());

    let drag_start = Vec2::new(initial_rect.origin.x + 60.0, initial_rect.origin.y + 14.0);
    let before_clicks = h.state().host_bg_clicks;
    h.runtime_mut().pointer_move(drag_start);
    h.settle_frame();
    h.runtime_mut()
        .pointer_down(drag_start, PointerButton::Left);
    assert!(h.runtime().performance().is_dragging());

    let drag_mid = Vec2::new(drag_start.x - 120.0, drag_start.y - 100.0);
    h.runtime_mut().pointer_move(drag_mid);
    let drag_report = h.runtime_mut().frame(0.016);
    assert!(
        drag_report.backdrops.is_empty(),
        "dragging frame must downgrade surface and skip blur pass"
    );

    h.runtime_mut()
        .pointer_up(Vec2::new(-500.0, -500.0), PointerButton::Left);
    assert!(!h.runtime().performance().is_dragging());
    let clamped_rect = h
        .runtime()
        .performance()
        .effective_overlay_rect(vp, h.runtime().context().title_bar_safe_insets());
    assert!(
        clamped_rect.origin.x >= vp.origin.x + DEFAULT_PERF_MARGIN - 1e-3,
        "clamped left edge must stay within safe margin"
    );
    assert!(
        clamped_rect.origin.y >= vp.origin.y + DEFAULT_PERF_MARGIN - 1e-3,
        "clamped top edge must stay within safe margin"
    );
    assert!(
        h.runtime().performance().drag_offset != Vec2::ZERO,
        "drag must produce a non-zero in-memory offset"
    );
    assert_eq!(
        h.state().host_bg_clicks,
        before_clicks,
        "non-click-through F9 body click/drag must be fully consumed"
    );

    let corner_key = corner_button_key(MANAGED_PERF_MONITOR_KEY);
    let action = h.runtime_mut().performance_mut().handle_action(corner_key);
    assert!(matches!(
        action,
        unbound_widgets::PerformanceMonitorAction::CornerChanged(_)
    ));
    assert_eq!(
        h.runtime().performance().drag_offset,
        Vec2::ZERO,
        "Corner button must clear custom drag offset"
    );
}

#[test]
fn f9_overlay_tooltip_hover_z_order_passthrough_and_click_through_zero() {
    let mut h = new_harness(false);
    let baseline_world_nodes = h.host_world_node_count();

    h.tab();
    h.assert_focused(Some(CHILD_A_KEY));
    h.key_tap(
        AppKey::Character('o'),
        Modifiers {
            ctrl: true,
            shift: true,
            ..Modifiers::default()
        },
    );
    h.settle_frame();

    let all_control_keys = [
        pause_button_key(MANAGED_PERF_MONITOR_KEY),
        copy_button_key(MANAGED_PERF_MONITOR_KEY),
        corner_button_key(MANAGED_PERF_MONITOR_KEY),
        toggle_button_key(MANAGED_PERF_MONITOR_KEY),
        expand_button_key(MANAGED_PERF_MONITOR_KEY),
        metric_tab_key(MANAGED_PERF_MONITOR_KEY, 0),
        metric_tab_key(MANAGED_PERF_MONITOR_KEY, 1),
        metric_tab_key(MANAGED_PERF_MONITOR_KEY, 2),
        metric_tab_key(MANAGED_PERF_MONITOR_KEY, 3),
    ];

    for key in all_control_keys {
        let (text, rect) = h
            .runtime()
            .performance()
            .tooltip_anchor(key)
            .expect("all 5 F9 buttons and 4 metric tabs must register tooltip anchors");
        assert!(!text.is_empty(), "tooltip text must be non-empty for {key}");
        assert!(rect.size.x > 0.0 && rect.size.y > 0.0);
    }

    let (_, pause_rect) = h
        .runtime()
        .performance()
        .tooltip_anchor(all_control_keys[0])
        .unwrap();
    h.runtime_mut().pointer_move(pause_rect.center());
    assert_eq!(h.runtime().active_managed_tooltip(), None);
    let dirty = h.runtime_mut().tick_with_clock(0.1, 0.4);
    assert_ne!(dirty, DirtyFlags::NONE);
    assert_eq!(
        h.runtime().active_managed_tooltip(),
        Some(all_control_keys[0])
    );
    h.settle_frame();
    h.assert_focused(Some(CHILD_A_KEY));

    let z_ring_inner = DEVTOOLS_PANEL_Z_MAX.saturating_sub(1);
    let tip_zs: Vec<u16> = h
        .runtime()
        .scene()
        .primitives
        .iter()
        .map(|p| (p.z_and_opacity >> 16) as u16)
        .filter(|&z| z >= unbound_abi::PERF_MONITOR_TOOLTIP_Z_BASE && z < z_ring_inner)
        .collect();
    assert!(
        !tip_zs.is_empty(),
        "active F9 tooltip must emit primitives at >= PERF_MONITOR_TOOLTIP_Z_BASE ({})",
        unbound_abi::PERF_MONITOR_TOOLTIP_Z_BASE
    );
    for z in tip_zs {
        assert!(
            z > unbound_abi::PERF_MONITOR_Z_BASE + 10,
            "F9 tooltip z={z} must sit strictly above F9 overlay body"
        );
        assert!(
            z < z_ring_inner,
            "F9 tooltip z={z} must sit strictly below FocusRing ({z_ring_inner})"
        );
    }

    for key in &all_control_keys[1..] {
        let (_, rect) = h.runtime().performance().tooltip_anchor(*key).unwrap();
        h.runtime_mut().pointer_move(rect.center());
        assert_eq!(
            h.runtime().active_managed_tooltip(),
            Some(*key),
            "hovering F9 control {key} during warmup must immediately show its tooltip"
        );
    }
    h.settle_frame();
    h.assert_focused(Some(CHILD_A_KEY));

    h.runtime_mut().performance_mut().click_through = true;
    h.runtime_mut().request_full_rebuild();
    h.settle_frame();
    assert_eq!(h.runtime().active_managed_tooltip(), None);
    for key in all_control_keys {
        assert!(
            h.runtime().performance().tooltip_anchor(key).is_none(),
            "click_through == true must emit zero F9 tooltip anchors"
        );
    }
    let lingering_tip_prims = h
        .runtime()
        .scene()
        .primitives
        .iter()
        .map(|p| (p.z_and_opacity >> 16) as u16)
        .filter(|&z| z >= unbound_abi::PERF_MONITOR_TOOLTIP_Z_BASE && z < z_ring_inner)
        .count();
    assert_eq!(
        lingering_tip_prims, 0,
        "click_through == true must emit zero F9 tooltip primitives"
    );
    assert_eq!(h.host_world_node_count(), baseline_world_nodes);
}
