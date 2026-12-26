use unbound_abi::{Edges, NodeFlags, RawNodeDesc};
use unbound_app::testing::{DevToolsHarnessMode, KeyboardA11yHarness};
use unbound_app::{
    AppContext, AppEvent, AppKey, Application, DirtyFlags, EventOutcome, MANAGED_PERF_MONITOR_KEY,
    Modifiers, PERF_MONITOR_FOCUS_SCOPE_ID, ViewBuilder,
};
use unbound_devtools::{
    DEVTOOLS_CONSOLE_SEARCH_FOCUS_ID, DEVTOOLS_PANEL_FOCUS_ID, DEVTOOLS_PANEL_Z_MAX,
    DEVTOOLS_SEARCH_FOCUS_ID, DEVTOOLS_STYLE_FILTER_FOCUS_ID, DEVTOOLS_VRAM_SEARCH_FOCUS_ID,
    DevToolsAction, DevToolsPanel, EXPLODED_HUD_Z_MAX, ExplodedHudControl,
    is_exploded_hud_focus_id,
};
use unbound_input::{FocusId, TabNavigationMode};
use unbound_math::Vec2;
use unbound_widgets::performance_monitor::pause_button_key;

const ROOT_KEY: u64 = 9601;
const CHILD_A_KEY: u64 = 9602;
const CHILD_B_KEY: u64 = 9603;
const HOST_LANDMARK_SCOPE_KEY: u64 = 9699;
const UNDOCKED_VP: Vec2 = Vec2::new(720.0, 580.0);

const FOUR_PANELS: [DevToolsPanel; 4] = [
    DevToolsPanel::Elements,
    DevToolsPanel::Performance,
    DevToolsPanel::Vram,
    DevToolsPanel::Console,
];

#[derive(Default)]
struct FullMatrixHostState;

struct FullMatrixHostApp;

impl Application for FullMatrixHostApp {
    type State = FullMatrixHostState;

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
        FullMatrixHostState
    }

    fn reduce(
        &mut self,
        _state: &mut Self::State,
        _event: AppEvent,
        _ctx: &mut AppContext,
    ) -> EventOutcome {
        EventOutcome::new(DirtyFlags::NONE)
    }

    fn view(&mut self, _state: &Self::State, ui: &mut ViewBuilder<'_>) {
        let root = RawNodeDesc::container()
            .size(1280.0, 800.0)
            .padding(Edges::all(12.0));
        ui.container(ROOT_KEY, root, |ui| {
            ui.landmark_scope(
                unbound_app::ScopeId::new(FocusId::new(HOST_LANDMARK_SCOPE_KEY)),
                |ui| {
                    ui.button(CHILD_A_KEY, unbound_widgets::ButtonDesc::label("Host A"));
                    ui.button(CHILD_B_KEY, unbound_widgets::ButtonDesc::label("Host B"));
                    let bg = RawNodeDesc::default()
                        .size(160.0, 40.0)
                        .flags(NodeFlags::INTERACTIVE);
                    ui.container(9604, bg, |_| {});
                },
            );
        });
    }
}

fn new_harness() -> KeyboardA11yHarness<FullMatrixHostApp> {
    let mut h = KeyboardA11yHarness::new(FullMatrixHostApp, 1280, 800);
    h.settle_frame();
    h
}

fn pointer_click_devtools(
    h: &mut KeyboardA11yHarness<FullMatrixHostApp>,
    mode: DevToolsHarnessMode,
) {
    match mode {
        DevToolsHarnessMode::Docked => {
            let layout = h
                .runtime()
                .inspector()
                .last_panel_layout()
                .expect("docked panel layout should exist");
            let click_pos = Vec2::new(
                layout.panel_rect.origin.x + 12.0,
                layout.panel_rect.origin.y + 12.0,
            );
            let _ = h.runtime_mut().pointer_move(click_pos);
            let _ = h
                .runtime_mut()
                .pointer_down(click_pos, unbound_input::PointerButton::Left);
            let _ = h
                .runtime_mut()
                .pointer_up(click_pos, unbound_input::PointerButton::Left);
        }
        DevToolsHarnessMode::Undocked => {
            let move_evt = unbound_platform::PlatformEvent::CursorMoved { x: 12.0, y: 12.0 };
            let down = unbound_platform::PlatformEvent::MouseInput {
                button: unbound_platform::MouseButton::Left,
                state: unbound_platform::ButtonState::Pressed,
            };
            let up = unbound_platform::PlatformEvent::MouseInput {
                button: unbound_platform::MouseButton::Left,
                state: unbound_platform::ButtonState::Released,
            };
            let _ = h
                .runtime_mut()
                .handle_undocked_devtools_window_event(&move_evt, UNDOCKED_VP);
            let _ = h
                .runtime_mut()
                .handle_undocked_devtools_window_event(&down, UNDOCKED_VP);
            let _ = h
                .runtime_mut()
                .handle_undocked_devtools_window_event(&up, UNDOCKED_VP);
        }
    }
}

fn assert_valid_double_layer_focus_ring(
    rings: &[unbound_gpu::data::GpuPrimitiveInstance],
    ctx_label: &str,
) {
    assert!(
        rings.len() >= 2,
        "{ctx_label}: expected double-layer SubElement::FocusRing, got {}",
        rings.len()
    );
    let z_inner = DEVTOOLS_PANEL_Z_MAX.saturating_sub(1);
    let z_outer = DEVTOOLS_PANEL_Z_MAX;
    let mut inner_ring = None;
    let mut outer_ring = None;
    for ring in rings {
        assert!(
            ring.size[0] > 4.0 && ring.size[1] > 4.0,
            "{ctx_label}: FocusRing geometry must be valid non-zero rect, got {:?}",
            ring.size
        );
        let z = (ring.z_and_opacity >> 16) as u16;
        assert!(
            (z_inner..=z_outer).contains(&z),
            "{ctx_label}: FocusRing z-index must lie in {z_inner}..={z_outer}, got {z}"
        );
        if z == z_inner {
            inner_ring = Some(ring);
        } else if z == z_outer {
            outer_ring = Some(ring);
        }
    }
    let inner = inner_ring.expect("inner FocusRing layer should be emitted");
    let outer = outer_ring.expect("outer FocusRing layer should be emitted");
    assert!(
        outer.size[0] >= inner.size[0]
            && outer.size[1] >= inner.size[1]
            && outer.local_pos[0] <= inner.local_pos[0]
            && outer.local_pos[1] <= inner.local_pos[1],
        "{ctx_label}: outer FocusRing ({:?}, {:?}) must enclose inner FocusRing ({:?}, {:?})",
        outer.local_pos,
        outer.size,
        inner.local_pos,
        inner.size
    );
}

#[test]
fn matrix_four_panels_both_modes_six_hard_gates_and_zero_host_world_mutation() {
    for mode in [DevToolsHarnessMode::Docked, DevToolsHarnessMode::Undocked] {
        let mut h = new_harness();
        let baseline_nodes = h.host_world_node_count();
        assert!(baseline_nodes > 0, "host app should have mounted nodes");

        h.open_devtools(mode);
        let _ = h.render_devtools_primitives(mode, UNDOCKED_VP);
        assert_eq!(
            h.host_world_node_count(),
            baseline_nodes,
            "{mode:?}: opening DevTools must not mutate host UiWorld"
        );

        for panel in FOUR_PANELS {
            let label = format!("{mode:?}/{panel:?}");
            h.select_devtools_panel(panel);
            let _ = h.render_devtools_primitives(mode, UNDOCKED_VP);
            assert_eq!(
                h.host_world_node_count(),
                baseline_nodes,
                "{label}: selecting panel must not mutate host UiWorld"
            );

            pointer_click_devtools(&mut h, mode);
            let pointer_prims = h.render_devtools_primitives(mode, UNDOCKED_VP);
            let pointer_rings =
                KeyboardA11yHarness::<FullMatrixHostApp>::filter_focus_ring_primitives(
                    &pointer_prims,
                );
            assert!(
                !h.runtime().devtools_focus_visible(),
                "{label}: pointer click must keep focus_visible == false"
            );
            assert!(
                pointer_rings.is_empty(),
                "{label}: pointer click must emit zero FocusRing primitives"
            );

            h.send_devtools_key_tap(mode, AppKey::Tab, Modifiers::default(), UNDOCKED_VP);
            let kb_prims = h.render_devtools_primitives(mode, UNDOCKED_VP);
            let kb_rings =
                KeyboardA11yHarness::<FullMatrixHostApp>::filter_focus_ring_primitives(&kb_prims);
            assert!(
                h.runtime().devtools_active_focus_id().is_some(),
                "{label}: Tab navigation must keep focus inside DevTools"
            );
            assert!(
                h.runtime().devtools_focus_visible(),
                "{label}: Tab navigation must activate focus_visible"
            );
            assert_valid_double_layer_focus_ring(&kb_rings, &label);

            pointer_click_devtools(&mut h, mode);
            let after_click_prims = h.render_devtools_primitives(mode, UNDOCKED_VP);
            let after_click_rings =
                KeyboardA11yHarness::<FullMatrixHostApp>::filter_focus_ring_primitives(
                    &after_click_prims,
                );
            assert!(
                !h.runtime().devtools_focus_visible() && after_click_rings.is_empty(),
                "{label}: pointer click must extinguish active keyboard FocusRing"
            );

            let other_mode = match mode {
                DevToolsHarnessMode::Docked => DevToolsHarnessMode::Undocked,
                DevToolsHarnessMode::Undocked => DevToolsHarnessMode::Docked,
            };
            h.runtime_mut().push_devtools_return_focus_for_test();
            assert_eq!(h.runtime().devtools_return_focus_residue_count(), 1);

            h.switch_devtools_mode(other_mode);
            let _ = h.render_devtools_primitives(other_mode, UNDOCKED_VP);
            assert_eq!(
                h.runtime().devtools_return_focus_residue_count(),
                0,
                "{label}: hot switch to {other_mode:?} must clear Return-Focus Stack residue"
            );
            assert_eq!(
                h.runtime().devtools_active_focus_id(),
                Some(DEVTOOLS_PANEL_FOCUS_ID),
                "{label}: hot switch to {other_mode:?} must transfer focus to DEVTOOLS_PANEL_FOCUS_ID"
            );

            h.switch_devtools_mode(mode);
            let _ = h.render_devtools_primitives(mode, UNDOCKED_VP);
            assert_eq!(
                h.runtime().devtools_return_focus_residue_count(),
                0,
                "{label}: hot switch back to {mode:?} must keep zero Return-Focus Stack residue"
            );
            assert_eq!(
                h.host_world_node_count(),
                baseline_nodes,
                "{label}: hot-switch roundtrip must keep host UiWorld mutation count at 0"
            );
        }

        let search_cases = [
            (
                "elements_search",
                DevToolsPanel::Elements,
                DevToolsAction::FocusSearch(true),
                DEVTOOLS_SEARCH_FOCUS_ID,
            ),
            (
                "style_filter",
                DevToolsPanel::Elements,
                DevToolsAction::FocusStyleFilter(true),
                DEVTOOLS_STYLE_FILTER_FOCUS_ID,
            ),
            (
                "console_search",
                DevToolsPanel::Console,
                DevToolsAction::FocusConsoleSearch(true),
                DEVTOOLS_CONSOLE_SEARCH_FOCUS_ID,
            ),
            (
                "vram_search",
                DevToolsPanel::Vram,
                DevToolsAction::VramFocusSearch(true),
                DEVTOOLS_VRAM_SEARCH_FOCUS_ID,
            ),
        ];
        for (name, panel, focus_action, expected_fid) in search_cases {
            h.select_devtools_panel(panel);
            if name == "style_filter" {
                let first_key = h
                    .runtime()
                    .inspector()
                    .last_snapshot()
                    .and_then(|s| s.nodes.first().map(|n| n.key));
                h.runtime_mut().devtools_state_mut().selected_key = first_key;
            }
            let vp = h.runtime().context().viewport;
            h.runtime_mut().dispatch_devtools_action(focus_action, vp);
            let _ = h.render_devtools_primitives(mode, UNDOCKED_VP);
            assert_eq!(
                h.runtime().devtools_active_focus_id(),
                Some(expected_fid),
                "{mode:?}/{name}: search box must receive focus"
            );
            if mode == DevToolsHarnessMode::Undocked {
                let area = h.runtime().devtools_undocked_ime_cursor_area(2.0);
                assert!(
                    area.is_some_and(|(_, _, w, h)| w > 0 && h > 0),
                    "Undocked/{name}: must emit non-zero physical IME cursor area, got {area:?}"
                );
            }

            let selected_before = h.runtime().inspector().devtools().selected_key;
            let hidden_before = h.runtime().inspector().devtools().hidden_nodes.len();
            h.send_devtools_ime_preedit(mode, "ceshi", UNDOCKED_VP);
            for key in [
                AppKey::Enter,
                AppKey::Down,
                AppKey::Character('h'),
                AppKey::Character('r'),
                AppKey::Space,
            ] {
                h.send_devtools_key_tap(mode, key, Modifiers::default(), UNDOCKED_VP);
            }
            assert_eq!(
                h.runtime().inspector().devtools().selected_key,
                selected_before,
                "{mode:?}/{name}: IME Preedit must block ArrowDown from stealing focus/selection"
            );
            assert_eq!(
                h.runtime().inspector().devtools().hidden_nodes.len(),
                hidden_before,
                "{mode:?}/{name}: IME Preedit must block H from mutating hidden nodes"
            );

            h.send_devtools_key_tap(mode, AppKey::Escape, Modifiers::default(), UNDOCKED_VP);
            assert_eq!(
                h.runtime().devtools_active_focus_id(),
                Some(expected_fid),
                "{mode:?}/{name}: Escape during Preedit must keep search box focused"
            );

            h.send_devtools_ime_preedit(mode, "ok", UNDOCKED_VP);
            h.send_devtools_ime_commit(mode, "token", UNDOCKED_VP);
            assert!(
                h.runtime()
                    .inspector()
                    .devtools()
                    .search_edit_for_focus(expected_fid)
                    .expect("search TextEditState should exist")
                    .text()
                    .contains("token"),
                "{mode:?}/{name}: IME Commit must write text into TextEditState"
            );
            assert_eq!(
                h.host_world_node_count(),
                baseline_nodes,
                "{mode:?}/{name}: IME flow must keep host UiWorld mutation count at 0"
            );
        }
    }
}

#[test]
fn matrix_primary_mod_ctrl_and_meta_cross_platform_parity_both_modes() {
    let primary_mods = [
        (
            "ctrl",
            Modifiers {
                ctrl: true,
                ..Modifiers::default()
            },
            Modifiers {
                ctrl: true,
                shift: true,
                ..Modifiers::default()
            },
        ),
        (
            "meta",
            Modifiers {
                meta: true,
                ..Modifiers::default()
            },
            Modifiers {
                meta: true,
                shift: true,
                ..Modifiers::default()
            },
        ),
    ];

    for (mod_label, primary, primary_shift) in primary_mods {
        for mode in [DevToolsHarnessMode::Docked, DevToolsHarnessMode::Undocked] {
            let mut h = new_harness();
            let baseline_nodes = h.host_world_node_count();
            h.open_devtools(mode);
            let vp = h.runtime().context().viewport;
            h.runtime_mut()
                .dispatch_devtools_action(DevToolsAction::FocusSearch(false), vp);
            let _ = h.render_devtools_primitives(mode, UNDOCKED_VP);

            let start_panel = h.runtime().inspector().devtools().active_panel;
            let all_panels = DevToolsPanel::ALL;
            let start_idx = all_panels
                .iter()
                .position(|&p| p == start_panel)
                .expect("active panel must exist in DevToolsPanel::ALL");

            for step in 1..=all_panels.len() {
                h.send_devtools_key_tap(mode, AppKey::Character(']'), primary, UNDOCKED_VP);
                let _ = h.render_devtools_primitives(mode, UNDOCKED_VP);
                let expected = all_panels[(start_idx + step) % all_panels.len()];
                assert_eq!(
                    h.runtime().inspector().devtools().active_panel,
                    expected,
                    "{mod_label}/{mode:?}: PrimaryMod+] step {step} must cycle to {expected:?}"
                );
            }
            h.send_devtools_key_tap(mode, AppKey::Character('['), primary, UNDOCKED_VP);
            let _ = h.render_devtools_primitives(mode, UNDOCKED_VP);
            let expected_prev = all_panels[(start_idx + all_panels.len() - 1) % all_panels.len()];
            assert_eq!(
                h.runtime().inspector().devtools().active_panel,
                expected_prev,
                "{mod_label}/{mode:?}: PrimaryMod+[ must cycle backward to {expected_prev:?}"
            );

            let platform_primary = Modifiers {
                ctrl: !cfg!(target_os = "macos"),
                meta: cfg!(target_os = "macos"),
                ..Modifiers::default()
            };
            if primary == platform_primary {
                for (panel, expected_fid) in [
                    (DevToolsPanel::Elements, Some(DEVTOOLS_SEARCH_FOCUS_ID)),
                    (
                        DevToolsPanel::Console,
                        Some(DEVTOOLS_CONSOLE_SEARCH_FOCUS_ID),
                    ),
                    (DevToolsPanel::Vram, Some(DEVTOOLS_VRAM_SEARCH_FOCUS_ID)),
                    (DevToolsPanel::Performance, None),
                ] {
                    h.select_devtools_panel(panel);
                    let _ = h.render_devtools_primitives(mode, UNDOCKED_VP);
                    h.send_devtools_key_tap(
                        mode,
                        AppKey::Character('f'),
                        platform_primary,
                        UNDOCKED_VP,
                    );
                    let _ = h.render_devtools_primitives(mode, UNDOCKED_VP);
                    match expected_fid {
                        Some(fid) => assert_eq!(
                            h.runtime().devtools_active_focus_id(),
                            Some(fid),
                            "{mod_label}/{mode:?}/{panel:?}: PrimaryMod+F must focus {fid:?}"
                        ),
                        None => assert_ne!(
                            h.runtime().devtools_active_focus_id(),
                            Some(DEVTOOLS_SEARCH_FOCUS_ID),
                            "{mod_label}/{mode:?}/{panel:?}: PrimaryMod+F must not focus hidden Elements search box"
                        ),
                    }
                }
            }

            if primary == platform_primary {
                h.select_devtools_panel(DevToolsPanel::Console);
                h.runtime_mut()
                    .dispatch_devtools_action(DevToolsAction::FocusConsoleSearch(true), vp);
                let _ = h.render_devtools_primitives(mode, UNDOCKED_VP);
                h.send_devtools_text(mode, "alpha", UNDOCKED_VP);
                h.send_devtools_key_tap(mode, AppKey::Character('a'), primary, UNDOCKED_VP);
                h.send_devtools_text(mode, "beta", UNDOCKED_VP);
                assert_eq!(
                    h.runtime()
                        .inspector()
                        .devtools()
                        .search_edit_for_focus(DEVTOOLS_CONSOLE_SEARCH_FOCUS_ID)
                        .expect("console search edit should exist")
                        .text(),
                    "beta"
                );
                h.send_devtools_key_tap(mode, AppKey::Character('z'), primary, UNDOCKED_VP);
                assert_eq!(
                    h.runtime()
                        .inspector()
                        .devtools()
                        .search_edit_for_focus(DEVTOOLS_CONSOLE_SEARCH_FOCUS_ID)
                        .expect("console search edit should exist")
                        .text(),
                    "alpha",
                    "{mod_label}/{mode:?}: PrimaryMod+Z must undo"
                );
                h.send_devtools_key_tap(mode, AppKey::Character('z'), primary_shift, UNDOCKED_VP);
                assert_eq!(
                    h.runtime()
                        .inspector()
                        .devtools()
                        .search_edit_for_focus(DEVTOOLS_CONSOLE_SEARCH_FOCUS_ID)
                        .expect("console search edit should exist")
                        .text(),
                    "beta",
                    "{mod_label}/{mode:?}: PrimaryMod+Shift+Z must redo"
                );
            }

            if mode == DevToolsHarnessMode::Docked {
                h.click_node(CHILD_A_KEY);
                h.settle_frame();
                assert!(
                    h.runtime().devtools_active_focus_id().is_none(),
                    "{mod_label}: clicking host button must keep focus outside DevTools"
                );
                let (r_flags, r_consumed) = h.key_tap(AppKey::Character('r'), primary);
                assert!(
                    !r_consumed && r_flags == DirtyFlags::NONE,
                    "{mod_label}: host-focused PrimaryMod+R must not be stolen by docked DevTools"
                );
            }

            assert_eq!(
                h.host_world_node_count(),
                baseline_nodes,
                "{mod_label}/{mode:?}: cross-platform PrimaryMod matrix must not mutate host UiWorld"
            );
        }
    }
}

#[test]
fn matrix_full_panel_zero_cross_bleed_and_shell_overlay_both_modes() {
    let ctrl = Modifiers {
        ctrl: true,
        ..Modifiers::default()
    };

    for mode in [DevToolsHarnessMode::Docked, DevToolsHarnessMode::Undocked] {
        let mut h = new_harness();
        let baseline_nodes = h.host_world_node_count();
        h.open_devtools(mode);
        let vp = h.runtime().context().viewport;

        h.runtime_mut()
            .dispatch_devtools_action(DevToolsAction::SelectNode(ROOT_KEY), vp);
        h.runtime_mut()
            .dispatch_devtools_action(DevToolsAction::FocusSearch(false), vp);
        let _ = h.render_devtools_primitives(mode, UNDOCKED_VP);

        for panel in [
            DevToolsPanel::Performance,
            DevToolsPanel::Vram,
            DevToolsPanel::Console,
        ] {
            let label = format!("{mode:?}/{panel:?}");
            h.select_devtools_panel(panel);
            let _ = h.render_devtools_primitives(mode, UNDOCKED_VP);

            for (key, mods) in [
                (AppKey::Down, Modifiers::default()),
                (AppKey::Up, Modifiers::default()),
                (AppKey::Character('h'), Modifiers::default()),
                (AppKey::Character('r'), Modifiers::default()),
                (AppKey::Character('1'), Modifiers::default()),
                (AppKey::Character('b'), Modifiers::default()),
                (AppKey::Character('o'), Modifiers::default()),
                (AppKey::Character('r'), ctrl),
            ] {
                h.send_devtools_key_tap(mode, key, mods, UNDOCKED_VP);
            }
            assert_eq!(
                h.runtime().inspector().devtools().selected_key,
                Some(ROOT_KEY),
                "{label}: panel keys must not mutate hidden Elements selection"
            );
            assert!(
                h.runtime().inspector().devtools().hidden_nodes.is_empty(),
                "{label}: panel keys must not mutate hidden Elements hidden_nodes"
            );

            h.send_devtools_key_tap(
                mode,
                AppKey::Character('?'),
                Modifiers {
                    shift: true,
                    ..Modifiers::default()
                },
                UNDOCKED_VP,
            );
            let _ = h.render_devtools_primitives(mode, UNDOCKED_VP);
            assert!(
                h.runtime().inspector().devtools().shortcuts_overlay_open,
                "{label}: '?' must open shortcuts overlay"
            );
            assert!(
                h.runtime().devtools_overlay_session().is_some(),
                "{label}: opening shortcuts overlay must activate DevToolsOverlaySession"
            );

            h.send_devtools_key_tap(mode, AppKey::Escape, Modifiers::default(), UNDOCKED_VP);
            let _ = h.render_devtools_primitives(mode, UNDOCKED_VP);
            assert!(
                !h.runtime().inspector().devtools().shortcuts_overlay_open,
                "{label}: Escape must close shortcuts overlay"
            );
            assert!(
                h.runtime().devtools_overlay_session().is_none(),
                "{label}: closing shortcuts overlay must clear DevToolsOverlaySession"
            );
        }

        h.select_devtools_panel(DevToolsPanel::Elements);
        let _ = h.render_devtools_primitives(mode, UNDOCKED_VP);
        h.send_devtools_key_tap(
            mode,
            AppKey::Character('?'),
            Modifiers {
                shift: true,
                ..Modifiers::default()
            },
            UNDOCKED_VP,
        );
        let _ = h.render_devtools_primitives(mode, UNDOCKED_VP);
        assert!(h.runtime().inspector().devtools().shortcuts_overlay_open);
        h.select_devtools_panel(DevToolsPanel::Vram);
        let _ = h.render_devtools_primitives(mode, UNDOCKED_VP);
        assert!(
            !h.runtime().inspector().devtools().shortcuts_overlay_open,
            "{mode:?}: switching panel must close shortcuts overlay"
        );
        assert!(
            h.runtime().devtools_overlay_session().is_none(),
            "{mode:?}: switching panel must prune DevToolsOverlaySession"
        );
        assert_eq!(
            h.runtime().devtools_return_focus_residue_count(),
            0,
            "{mode:?}: switching panel must leave zero Return-Focus residue"
        );
        assert_eq!(
            h.host_world_node_count(),
            baseline_nodes,
            "{mode:?}: full-panel zero-bleed matrix must not mutate host UiWorld"
        );
    }
}

#[test]
fn matrix_f9_perf_monitor_coexistence_with_devtools_both_modes_and_zero_ui_world_mutation() {
    let mut h = new_harness();
    let baseline_nodes = h.host_world_node_count();

    h.tab();
    h.assert_focused(Some(CHILD_A_KEY));

    let (_, f9_consumed) = h.key_tap(
        AppKey::Character('o'),
        Modifiers {
            ctrl: true,
            shift: true,
            ..Modifiers::default()
        },
    );
    assert!(
        f9_consumed,
        "F9 must toggle independent performance monitor"
    );
    h.settle_frame();
    assert!(h.runtime().performance().is_overlay_visible());

    h.open_devtools(DevToolsHarnessMode::Docked);
    let _ = h.render_devtools_primitives(DevToolsHarnessMode::Docked, UNDOCKED_VP);
    assert_eq!(
        h.host_world_node_count(),
        baseline_nodes,
        "coexisting F9 overlay + Docked DevTools must not mutate host UiWorld"
    );

    let scope = h
        .runtime()
        .focus_tree()
        .scope(PERF_MONITOR_FOCUS_SCOPE_ID)
        .expect("F9 overlay must register PERF_MONITOR_FOCUS_SCOPE_ID when !click_through");
    assert!(scope.is_landmark);
    assert_eq!(scope.navigation, TabNavigationMode::Once);
    assert!(scope.roving.is_some());

    let pause_btn = pause_button_key(MANAGED_PERF_MONITOR_KEY);
    let mut reached_f9 = false;
    for _ in 0..12 {
        let _ = h.key_tap(AppKey::F(6), Modifiers::default());
        h.settle_frame();
        if h.focused() == Some(pause_btn) {
            reached_f9 = true;
            break;
        }
    }
    assert!(
        reached_f9,
        "F6 landmark cycle must reach F9 performance monitor while DevTools is open"
    );
    h.assert_focus_visible(true);
    let f9_rings = KeyboardA11yHarness::<FullMatrixHostApp>::filter_focus_ring_primitives(
        &h.runtime().scene().primitives,
    );
    assert_valid_double_layer_focus_ring(&f9_rings, "F9 overlay with Docked DevTools");

    let paused_before = h.runtime().performance().monitor_state.paused;
    let _ = h.enter();
    h.settle_frame();
    assert_ne!(
        h.runtime().performance().monitor_state.paused,
        paused_before,
        "Enter on F9 pause button must toggle paused state"
    );
    let _ = h.escape();
    h.settle_frame();
    assert!(
        h.runtime().performance().is_overlay_visible(),
        "Escape inside F9 overlay must keep F9 overlay open"
    );
    assert_ne!(
        h.focused(),
        Some(pause_btn),
        "Escape inside F9 overlay must restore focus out of F9 overlay"
    );

    h.switch_devtools_mode(DevToolsHarnessMode::Undocked);
    for panel in FOUR_PANELS {
        h.select_devtools_panel(panel);
        let _ = h.render_devtools_primitives(DevToolsHarnessMode::Undocked, UNDOCKED_VP);
        assert_eq!(
            h.host_world_node_count(),
            baseline_nodes,
            "Undocked/{panel:?} + F9 must keep host UiWorld mutation count at 0"
        );
    }
    assert!(
        h.runtime()
            .focus_tree()
            .scope(PERF_MONITOR_FOCUS_SCOPE_ID)
            .is_some(),
        "F9 landmark scope must remain active while DevTools is undocked"
    );

    h.runtime_mut().performance_mut().click_through = true;
    h.runtime_mut().request_full_rebuild();
    h.settle_frame();
    assert!(
        h.runtime()
            .focus_tree()
            .scope(PERF_MONITOR_FOCUS_SCOPE_ID)
            .is_none(),
        "F9 overlay must emit zero FocusScope when click_through == true"
    );
    assert!(
        h.runtime().performance().is_overlay_visible(),
        "F9 overlay remains visible in click_through mode"
    );
    assert_eq!(
        h.host_world_node_count(),
        baseline_nodes,
        "toggling F9 click_through must not mutate host UiWorld"
    );
}
#[test]
fn matrix_3d_exploded_view_hud_coexistence_with_devtools_and_f9_both_modes() {
    for mode in [DevToolsHarnessMode::Docked, DevToolsHarnessMode::Undocked] {
        let mut h = new_harness();
        let baseline_nodes = h.host_world_node_count();

        h.open_devtools(mode);
        let (_, f9_consumed) = h.key_tap(
            AppKey::Character('o'),
            Modifiers {
                ctrl: true,
                shift: true,
                ..Modifiers::default()
            },
        );
        assert!(f9_consumed, "{mode:?}: F9 must toggle performance monitor");
        h.runtime_mut().set_exploded_view_enabled(true);
        let _ = h.runtime_mut().tick(0.3);
        let _ = h.render_devtools_primitives(mode, UNDOCKED_VP);
        assert_eq!(
            h.host_world_node_count(),
            baseline_nodes,
            "{mode:?}: enabling DevTools + F9 + 3D exploded view must not mutate host UiWorld"
        );

        let filter_btn_fid = FocusId::new(ExplodedHudControl::ToggleFilterMenu.key());
        let mut reached_hud = false;
        for _ in 0..16 {
            let _ = h.key_tap(AppKey::F(6), Modifiers::default());
            h.settle_frame();
            if h.runtime()
                .focus()
                .focused()
                .is_some_and(is_exploded_hud_focus_id)
            {
                reached_hud = true;
                break;
            }
        }
        assert!(
            reached_hud,
            "{mode:?}: F6 landmark cycle must reach 3D exploded HUD scope"
        );
        let hud_prims = h.runtime().scene().primitives.clone();
        let hud_rings =
            KeyboardA11yHarness::<FullMatrixHostApp>::filter_focus_ring_primitives(&hud_prims);
        assert!(
            hud_rings.len() >= 2,
            "{mode:?}: focused 3D HUD control must emit double-layer FocusRing, got {}",
            hud_rings.len()
        );
        let z_inner = EXPLODED_HUD_Z_MAX.saturating_sub(1);
        let z_outer = EXPLODED_HUD_Z_MAX;
        for ring in &hud_rings {
            assert!(ring.size[0] > 4.0 && ring.size[1] > 4.0);
            let z = (ring.z_and_opacity >> 16) as u16;
            assert!(
                (z_inner..=z_outer).contains(&z),
                "{mode:?}: 3D HUD FocusRing z must lie in {z_inner}..={z_outer}, got {z}"
            );
        }

        let spacing_before = h.runtime().exploded_view().camera.z_spacing;
        let _ = h.key_tap(AppKey::Character(']'), Modifiers::default());
        h.settle_frame();
        assert!(
            h.runtime().exploded_view().camera.z_spacing > spacing_before,
            "{mode:?}: ']' in 3D HUD scope must increase z_spacing"
        );

        h.runtime_mut().focus_node(Some(filter_btn_fid.raw()));
        h.settle_frame();
        let _ = h.enter();
        h.settle_frame();
        assert!(
            h.runtime().exploded_view().hud.filter_menu_open,
            "{mode:?}: Enter on ToggleFilterMenu must open Filter menu"
        );
        assert!(
            h.runtime().devtools_overlay_session().is_some(),
            "{mode:?}: 3D HUD Filter menu must activate DevToolsOverlaySession"
        );

        let _ = h.escape();
        h.settle_frame();
        assert!(
            !h.runtime().exploded_view().hud.filter_menu_open,
            "{mode:?}: Escape must close 3D HUD Filter menu"
        );
        assert!(
            h.runtime().exploded_view().is_active(),
            "{mode:?}: closing Filter menu via Escape must not prematurely exit 3D exploded view"
        );

        h.select_devtools_panel(DevToolsPanel::Elements);
        let vp = h.runtime().context().viewport;
        h.runtime_mut()
            .dispatch_devtools_action(DevToolsAction::FocusSearch(true), vp);
        let _ = h.render_devtools_primitives(mode, UNDOCKED_VP);
        h.send_devtools_text(mode, "r", UNDOCKED_VP);
        assert_eq!(
            h.runtime().inspector().devtools().search_query(),
            "r",
            "{mode:?}: bare 'r' while DevTools search box is focused must write to search input"
        );

        h.runtime_mut().set_exploded_view_enabled(false);
        h.settle_frame();
        assert_eq!(
            h.host_world_node_count(),
            baseline_nodes,
            "{mode:?}: full DevTools + F9 + 3D HUD matrix must keep host UiWorld mutation count at 0"
        );
    }
}
