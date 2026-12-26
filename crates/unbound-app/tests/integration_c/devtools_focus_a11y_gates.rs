use unbound_abi::{Edges, NodeFlags, RawNodeDesc};
use unbound_app::testing::{DevToolsHarnessMode, KeyboardA11yHarness};
use unbound_app::{
    AppContext, AppEvent, AppKey, Application, DirtyFlags, EventOutcome, Modifiers, ViewBuilder,
};
use unbound_devtools::{
    DEVTOOLS_CONSOLE_SEARCH_FOCUS_ID, DEVTOOLS_PANEL_FOCUS_ID, DEVTOOLS_PANEL_Z_MAX,
    DEVTOOLS_SEARCH_FOCUS_ID, DEVTOOLS_VRAM_SEARCH_FOCUS_ID, DevToolsAction, DevToolsPanel,
};
use unbound_math::Vec2;

const ROOT_KEY: u64 = 9001;
const CHILD_A_KEY: u64 = 9002;
const CHILD_B_KEY: u64 = 9003;
const UNDOCKED_VP: Vec2 = Vec2::new(640.0, 560.0);

#[derive(Default)]
struct MinimalHostState;

struct MinimalHostApp;

impl Application for MinimalHostApp {
    type State = MinimalHostState;

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
        MinimalHostState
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
            let a = RawNodeDesc::default()
                .size(140.0, 36.0)
                .flags(NodeFlags::INTERACTIVE);
            ui.container(CHILD_A_KEY, a, |_| {});

            let b = RawNodeDesc::default()
                .size(140.0, 36.0)
                .flags(NodeFlags::INTERACTIVE);
            ui.container(CHILD_B_KEY, b, |_| {});
        });
    }
}

fn new_harness() -> KeyboardA11yHarness<MinimalHostApp> {
    let mut h = KeyboardA11yHarness::new(MinimalHostApp, 1280, 800);
    h.settle_frame();
    h
}

#[test]
fn gate_1_and_2_focus_ring_geometry_and_pointer_zero_flash_both_modes() {
    for mode in [DevToolsHarnessMode::Docked, DevToolsHarnessMode::Undocked] {
        let mut h = new_harness();
        h.open_devtools(mode);

        let vp = h.runtime().context().viewport;
        h.runtime_mut()
            .dispatch_devtools_action(DevToolsAction::FocusSearch(true), vp);
        let _ = h.render_devtools_primitives(mode, UNDOCKED_VP);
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
                let down = unbound_platform::PlatformEvent::MouseInput {
                    button: unbound_platform::MouseButton::Left,
                    state: unbound_platform::ButtonState::Pressed,
                };
                let move_evt = unbound_platform::PlatformEvent::CursorMoved { x: 12.0, y: 12.0 };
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
        let pointer_prims = h.render_devtools_primitives(mode, UNDOCKED_VP);
        let pointer_rings =
            KeyboardA11yHarness::<MinimalHostApp>::filter_focus_ring_primitives(&pointer_prims);
        assert!(
            !h.runtime().devtools_focus_visible(),
            "{mode:?}: pointer click must keep focus_visible == false"
        );
        assert!(
            pointer_rings.is_empty(),
            "{mode:?}: pointer click must emit zero FocusRing primitives, got {}",
            pointer_rings.len()
        );

        h.send_devtools_key_tap(mode, AppKey::Tab, Modifiers::default(), UNDOCKED_VP);
        let kb_prims = h.render_devtools_primitives(mode, UNDOCKED_VP);
        let kb_rings =
            KeyboardA11yHarness::<MinimalHostApp>::filter_focus_ring_primitives(&kb_prims);
        assert!(
            h.runtime().devtools_active_focus_id().is_some(),
            "{mode:?}: keyboard Tab navigation must keep focus inside DevTools"
        );
        assert!(
            h.runtime().devtools_focus_visible(),
            "{mode:?}: keyboard Tab navigation must activate focus_visible"
        );
        assert!(
            kb_rings.len() >= 2,
            "{mode:?}: keyboard-focused DevTools control must emit double-layer SubElement::FocusRing, got {}",
            kb_rings.len()
        );
        let z_inner = DEVTOOLS_PANEL_Z_MAX.saturating_sub(1);
        let z_outer = DEVTOOLS_PANEL_Z_MAX;
        let mut inner_ring = None;
        let mut outer_ring = None;
        for ring in &kb_rings {
            assert!(
                ring.size[0] > 4.0 && ring.size[1] > 4.0,
                "{mode:?}: FocusRing geometry must be valid non-zero rect, got {:?}",
                ring.size
            );
            let z = (ring.z_and_opacity >> 16) as u16;
            assert!(
                (z_inner..=z_outer).contains(&z),
                "{mode:?}: FocusRing z-index must sit in DEVTOOLS_PANEL_Z_MAX-1..=DEVTOOLS_PANEL_Z_MAX, got {z}"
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
            "{mode:?}: outer FocusRing ({:?}, {:?}) must enclose inner FocusRing ({:?}, {:?})",
            outer.local_pos,
            outer.size,
            inner.local_pos,
            inner.size
        );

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
        let after_click_prims = h.render_devtools_primitives(mode, UNDOCKED_VP);
        let after_click_rings =
            KeyboardA11yHarness::<MinimalHostApp>::filter_focus_ring_primitives(&after_click_prims);
        assert!(
            !h.runtime().devtools_focus_visible(),
            "{mode:?}: pointer click while keyboard ring is visible must extinguish focus_visible"
        );
        assert!(
            after_click_rings.is_empty(),
            "{mode:?}: pointer click while keyboard ring is visible must emit zero FocusRing primitives, got {}",
            after_click_rings.len()
        );
    }
}

#[test]
fn gate_3_host_ui_world_zero_mutation_across_devtools_lifecycle() {
    let mut h = new_harness();
    let baseline_nodes = h.host_world_node_count();
    assert!(baseline_nodes > 0, "host app should have mounted nodes");

    for mode in [DevToolsHarnessMode::Docked, DevToolsHarnessMode::Undocked] {
        h.open_devtools(mode);
        assert_eq!(
            h.host_world_node_count(),
            baseline_nodes,
            "{mode:?}: opening DevTools must not mutate host UiWorld"
        );

        for panel in [
            DevToolsPanel::Elements,
            DevToolsPanel::Console,
            DevToolsPanel::Vram,
            DevToolsPanel::Performance,
            DevToolsPanel::Elements,
        ] {
            h.select_devtools_panel(panel);
            let _ = h.render_devtools_primitives(mode, UNDOCKED_VP);
            assert_eq!(
                h.host_world_node_count(),
                baseline_nodes,
                "{mode:?}/{panel:?}: rendering DevTools panel must not mutate host UiWorld"
            );
        }
    }
}

#[test]
fn gate_4_ime_preedit_zero_key_stealing_and_commit_both_modes() {
    for mode in [DevToolsHarnessMode::Docked, DevToolsHarnessMode::Undocked] {
        let mut h = new_harness();
        h.open_devtools(mode);
        let vp = h.runtime().context().viewport;

        h.runtime_mut()
            .dispatch_devtools_action(DevToolsAction::FocusSearch(true), vp);
        let _ = h.render_devtools_primitives(mode, UNDOCKED_VP);
        assert_eq!(
            h.runtime().devtools_active_focus_id(),
            Some(DEVTOOLS_SEARCH_FOCUS_ID),
            "{mode:?}: search input should be focused"
        );

        if mode == DevToolsHarnessMode::Undocked {
            let area = h.runtime().devtools_undocked_ime_cursor_area(2.0);
            assert!(
                area.is_some_and(|(_, _, w, h)| w > 0 && h > 0),
                "Undocked mode must provide non-zero physical IME cursor area for focused search box, got {area:?}"
            );
        }

        h.send_devtools_ime_preedit(mode, "zhong", UNDOCKED_VP);
        let selected_before = h.runtime().inspector().devtools().selected_key;
        let hidden_before = h.runtime().inspector().devtools().hidden_nodes.len();

        for key in [
            AppKey::Enter,
            AppKey::Down,
            AppKey::Character('h'),
            AppKey::Character('r'),
        ] {
            h.send_devtools_key_tap(mode, key, Modifiers::default(), UNDOCKED_VP);
        }
        assert_eq!(
            h.runtime().inspector().devtools().selected_key,
            selected_before,
            "{mode:?}: IME Preedit must block ArrowDown from mutating Elements selection"
        );
        assert_eq!(
            h.runtime().inspector().devtools().hidden_nodes.len(),
            hidden_before,
            "{mode:?}: IME Preedit must block H from toggling hidden nodes"
        );
        assert!(
            h.runtime().inspector().devtools().search_query().is_empty(),
            "{mode:?}: IME Preedit must not prematurely mutate search query"
        );

        h.send_devtools_key_tap(mode, AppKey::Escape, Modifiers::default(), UNDOCKED_VP);
        assert_eq!(
            h.runtime().devtools_active_focus_id(),
            Some(DEVTOOLS_SEARCH_FOCUS_ID),
            "{mode:?}: Escape during IME Preedit must cancel preedit without blurring search input"
        );

        h.send_devtools_ime_preedit(mode, "btn", UNDOCKED_VP);
        h.send_devtools_ime_commit(mode, "button", UNDOCKED_VP);
        assert_eq!(
            h.runtime().inspector().devtools().search_query(),
            "button",
            "{mode:?}: IME Commit must insert text into focused DevTools search input"
        );
    }
}

#[test]
fn gate_5_hot_switch_and_panel_switch_zero_dangling_focus_and_return_stack() {
    let mut h = new_harness();
    h.open_devtools(DevToolsHarnessMode::Docked);
    let vp = h.runtime().context().viewport;

    h.runtime_mut()
        .dispatch_devtools_action(DevToolsAction::FocusSearch(true), vp);
    let _ = h.render_devtools_primitives(DevToolsHarnessMode::Docked, UNDOCKED_VP);
    h.runtime_mut().push_devtools_return_focus_for_test();
    assert_eq!(h.runtime().devtools_return_focus_residue_count(), 1);

    h.switch_devtools_mode(DevToolsHarnessMode::Undocked);
    let _ = h.render_devtools_primitives(DevToolsHarnessMode::Undocked, UNDOCKED_VP);
    assert_eq!(
        h.runtime().devtools_return_focus_residue_count(),
        0,
        "Docked -> Undocked hot switch must clear all DevTools Return-Focus Stack residue"
    );
    assert!(
        !h.runtime()
            .focus()
            .focused()
            .is_some_and(unbound_devtools::is_devtools_focus_id),
        "Host FocusManager must not retain dangling DevTools focus after undocking"
    );
    assert_eq!(
        h.runtime().devtools_active_focus_id(),
        Some(DEVTOOLS_PANEL_FOCUS_ID),
        "Undocked FocusManager must atomically receive DEVTOOLS_PANEL_FOCUS_ID"
    );

    h.runtime_mut()
        .dispatch_devtools_action(DevToolsAction::FocusSearch(true), vp);
    let _ = h.render_devtools_primitives(DevToolsHarnessMode::Undocked, UNDOCKED_VP);
    assert_eq!(
        h.runtime().devtools_active_focus_id(),
        Some(DEVTOOLS_SEARCH_FOCUS_ID)
    );
    h.runtime_mut().push_devtools_return_focus_for_test();
    assert_eq!(h.runtime().devtools_return_focus_residue_count(), 1);

    h.select_devtools_panel(DevToolsPanel::Performance);
    let _ = h.render_devtools_primitives(DevToolsHarnessMode::Undocked, UNDOCKED_VP);
    assert_eq!(
        h.runtime().devtools_return_focus_residue_count(),
        0,
        "Panel switch must prune DevTools Return-Focus Stack residue"
    );
    assert_eq!(
        h.runtime().devtools_active_focus_id(),
        Some(DEVTOOLS_PANEL_FOCUS_ID),
        "Switching from Elements search to Performance must migrate dangling search focus to panel root"
    );
    assert!(
        !h.runtime()
            .devtools_undocked_focus_tree()
            .contains(DEVTOOLS_SEARCH_FOCUS_ID),
        "Performance panel FocusTree must not contain hidden Elements search FocusNode"
    );

    h.runtime_mut().push_devtools_return_focus_for_test();
    h.switch_devtools_mode(DevToolsHarnessMode::Docked);
    let _ = h.render_devtools_primitives(DevToolsHarnessMode::Docked, UNDOCKED_VP);
    assert_eq!(
        h.runtime().devtools_return_focus_residue_count(),
        0,
        "Undocked -> Docked hot switch must clear all Return-Focus Stack residue"
    );
    assert!(
        h.runtime().devtools_undocked_focus().focused().is_none(),
        "Undocked FocusManager must be blurred after docking back"
    );
    assert_eq!(
        h.runtime().devtools_active_focus_id(),
        Some(DEVTOOLS_PANEL_FOCUS_ID),
        "Docked FocusManager must atomically receive DEVTOOLS_PANEL_FOCUS_ID"
    );

    h.switch_devtools_mode(DevToolsHarnessMode::Undocked);
    h.select_devtools_panel(DevToolsPanel::Elements);
    h.runtime_mut()
        .dispatch_devtools_action(DevToolsAction::FocusSearch(true), vp);
    let _ = h.render_devtools_primitives(DevToolsHarnessMode::Undocked, UNDOCKED_VP);
    h.send_devtools_ime_preedit(DevToolsHarnessMode::Undocked, "abc", UNDOCKED_VP);
    h.runtime_mut().push_devtools_return_focus_for_test();
    h.runtime_mut().toggle_inspector();
    assert!(
        h.runtime().devtools_active_focus_id().is_none(),
        "toggle_inspector close must clear active DevTools focus"
    );
    assert!(
        h.runtime().devtools_undocked_focus().focused().is_none(),
        "toggle_inspector close must clear undocked FocusManager focus"
    );
    assert_eq!(
        h.runtime().devtools_return_focus_residue_count(),
        0,
        "toggle_inspector close must clear Return-Focus Stack residue on both sides"
    );
    assert!(
        !h.runtime().is_devtools_undocked_ime_preedit_active(),
        "toggle_inspector close must clear undocked IME preedit state"
    );
    assert!(
        h.runtime().devtools_undocked_ime_cursor_area(2.0).is_none(),
        "toggle_inspector close must clear undocked focused_rect / IME cursor area"
    );
}

#[test]
fn gate_6_cross_panel_shortcuts_zero_bleed_both_modes() {
    let ctrl = Modifiers {
        ctrl: true,
        ..Modifiers::default()
    };

    for mode in [DevToolsHarnessMode::Docked, DevToolsHarnessMode::Undocked] {
        let mut h = new_harness();
        h.open_devtools(mode);
        let vp = h.runtime().context().viewport;

        h.runtime_mut()
            .dispatch_devtools_action(DevToolsAction::FocusSearch(false), vp);
        h.runtime_mut()
            .dispatch_devtools_action(DevToolsAction::SelectNode(ROOT_KEY), vp);
        let _ = h.render_devtools_primitives(mode, UNDOCKED_VP);
        assert_eq!(
            h.runtime().inspector().devtools().selected_key,
            Some(ROOT_KEY)
        );
        assert!(h.runtime().inspector().devtools().hidden_nodes.is_empty());

        h.select_devtools_panel(DevToolsPanel::Performance);
        let _ = h.render_devtools_primitives(mode, UNDOCKED_VP);
        h.send_devtools_key_tap(mode, AppKey::Down, Modifiers::default(), UNDOCKED_VP);
        h.send_devtools_key_tap(
            mode,
            AppKey::Character('h'),
            Modifiers::default(),
            UNDOCKED_VP,
        );
        h.send_devtools_key_tap(mode, AppKey::Character('f'), ctrl, UNDOCKED_VP);
        h.send_devtools_key_tap(
            mode,
            AppKey::Character('r'),
            Modifiers::default(),
            UNDOCKED_VP,
        );
        h.send_devtools_key_tap(mode, AppKey::Character('r'), ctrl, UNDOCKED_VP);
        assert_eq!(
            h.runtime().inspector().devtools().selected_key,
            Some(ROOT_KEY),
            "{mode:?}: Performance ArrowDown must not bleed into Elements selection"
        );
        assert!(
            h.runtime().inspector().devtools().hidden_nodes.is_empty(),
            "{mode:?}: Performance H must not bleed into Elements hide toggle"
        );
        assert_ne!(
            h.runtime().devtools_active_focus_id(),
            Some(DEVTOOLS_SEARCH_FOCUS_ID),
            "{mode:?}: Performance Ctrl+F must not focus hidden Elements search input"
        );

        h.select_devtools_panel(DevToolsPanel::Console);
        let _ = h.render_devtools_primitives(mode, UNDOCKED_VP);
        h.send_devtools_key_tap(
            mode,
            AppKey::Character('h'),
            Modifiers::default(),
            UNDOCKED_VP,
        );
        assert!(
            h.runtime().inspector().devtools().hidden_nodes.is_empty(),
            "{mode:?}: Console H must not bleed into Elements hide toggle"
        );
        h.send_devtools_key_tap(mode, AppKey::Character('f'), ctrl, UNDOCKED_VP);
        let _ = h.render_devtools_primitives(mode, UNDOCKED_VP);
        assert_eq!(
            h.runtime().devtools_active_focus_id(),
            Some(DEVTOOLS_CONSOLE_SEARCH_FOCUS_ID),
            "{mode:?}: Console Ctrl+F must focus DEVTOOLS_CONSOLE_SEARCH_FOCUS_ID"
        );

        h.select_devtools_panel(DevToolsPanel::Vram);
        let _ = h.render_devtools_primitives(mode, UNDOCKED_VP);
        h.send_devtools_key_tap(mode, AppKey::Down, Modifiers::default(), UNDOCKED_VP);
        h.send_devtools_key_tap(
            mode,
            AppKey::Character('h'),
            Modifiers::default(),
            UNDOCKED_VP,
        );
        assert_eq!(
            h.runtime().inspector().devtools().selected_key,
            Some(ROOT_KEY),
            "{mode:?}: VRAM ArrowDown must not bleed into Elements selection"
        );
        assert!(
            h.runtime().inspector().devtools().hidden_nodes.is_empty(),
            "{mode:?}: VRAM H must not bleed into Elements hide toggle"
        );
        h.send_devtools_key_tap(mode, AppKey::Character('f'), ctrl, UNDOCKED_VP);
        let _ = h.render_devtools_primitives(mode, UNDOCKED_VP);
        assert_eq!(
            h.runtime().devtools_active_focus_id(),
            Some(DEVTOOLS_VRAM_SEARCH_FOCUS_ID),
            "{mode:?}: VRAM Ctrl+F must focus DEVTOOLS_VRAM_SEARCH_FOCUS_ID"
        );
        h.send_devtools_key_tap(
            mode,
            AppKey::Character('r'),
            Modifiers::default(),
            UNDOCKED_VP,
        );
        assert_eq!(
            h.runtime().inspector().devtools().selected_key,
            Some(ROOT_KEY),
            "{mode:?}: VRAM bare R must not bleed into Elements selection"
        );
    }

    let mut h = new_harness();
    h.open_devtools(DevToolsHarnessMode::Docked);
    let _ = h.render_devtools_primitives(DevToolsHarnessMode::Docked, UNDOCKED_VP);
    let host_click = Vec2::new(32.0, 32.0);
    let _ = h.runtime_mut().pointer_move(host_click);
    let _ = h
        .runtime_mut()
        .pointer_down(host_click, unbound_input::PointerButton::Left);
    let _ = h
        .runtime_mut()
        .pointer_up(host_click, unbound_input::PointerButton::Left);
    assert!(
        h.runtime().devtools_active_focus_id().is_none(),
        "Host click must keep focus outside DevTools panel"
    );
    let r_flags = h.runtime_mut().key(AppKey::Character('r'), true, ctrl);
    let _ = h.runtime_mut().key(AppKey::Character('r'), false, ctrl);
    assert_eq!(
        r_flags,
        DirtyFlags::NONE,
        "Host-focused PrimaryMod+R must not be stolen by docked DevTools"
    );
    let esc_flags = h
        .runtime_mut()
        .key(AppKey::Escape, true, Modifiers::default());
    let _ = h
        .runtime_mut()
        .key(AppKey::Escape, false, Modifiers::default());
    assert_eq!(
        esc_flags,
        DirtyFlags::NONE,
        "Host-focused Escape must not be stolen by docked DevTools"
    );
}

#[test]
fn gate_1603_four_search_boxes_text_edit_selection_undo_redo_and_ime_both_modes() {
    use unbound_devtools::DEVTOOLS_STYLE_FILTER_FOCUS_ID;

    let ctrl = Modifiers {
        ctrl: true,
        ..Modifiers::default()
    };
    let shift = Modifiers {
        shift: true,
        ..Modifiers::default()
    };
    let ctrl_shift = Modifiers {
        ctrl: true,
        shift: true,
        ..Modifiers::default()
    };

    let cases = [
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

    for mode in [DevToolsHarnessMode::Docked, DevToolsHarnessMode::Undocked] {
        let mut h = new_harness();
        let baseline_world = h.host_world_node_count();
        h.open_devtools(mode);
        let _ = h.render_devtools_primitives(mode, UNDOCKED_VP);

        for (label, panel, focus_action, expected_fid) in &cases {
            h.select_devtools_panel(*panel);
            if *label == "style_filter" {
                let first_key = h
                    .runtime()
                    .inspector()
                    .last_snapshot()
                    .and_then(|s| s.nodes.first().map(|n| n.key));
                h.runtime_mut().devtools_state_mut().selected_key = first_key;
            }
            let vp = h.runtime().context().viewport;
            h.runtime_mut()
                .dispatch_devtools_action(focus_action.clone(), vp);
            let _ = h.render_devtools_primitives(mode, UNDOCKED_VP);
            assert_eq!(
                h.runtime().devtools_active_focus_id(),
                Some(*expected_fid),
                "{mode:?}/{label}: must focus expected search box"
            );

            h.send_devtools_text(mode, "hello", UNDOCKED_VP);
            assert_eq!(
                h.runtime()
                    .inspector()
                    .devtools()
                    .search_edit_for_focus(*expected_fid)
                    .unwrap()
                    .text(),
                "hello",
                "{mode:?}/{label}: typing must write into TextEditState"
            );

            h.send_devtools_key_tap(mode, AppKey::Home, Modifiers::default(), UNDOCKED_VP);
            h.send_devtools_key_tap(mode, AppKey::Right, shift, UNDOCKED_VP);
            assert_eq!(
                h.runtime()
                    .inspector()
                    .devtools()
                    .search_edit_for_focus(*expected_fid)
                    .unwrap()
                    .selected_text(),
                Some("h"),
                "{mode:?}/{label}: Home + Shift+Right must select first character"
            );
            h.send_devtools_text(mode, "H", UNDOCKED_VP);
            assert_eq!(
                h.runtime()
                    .inspector()
                    .devtools()
                    .search_edit_for_focus(*expected_fid)
                    .unwrap()
                    .text(),
                "Hello",
                "{mode:?}/{label}: typing over selection must replace selected text"
            );

            h.send_devtools_key_tap(mode, AppKey::Character('a'), ctrl, UNDOCKED_VP);
            assert_eq!(
                h.runtime()
                    .inspector()
                    .devtools()
                    .search_edit_for_focus(*expected_fid)
                    .unwrap()
                    .selected_text(),
                Some("Hello"),
                "{mode:?}/{label}: PrimaryMod+A must select all text"
            );
            h.send_devtools_text(mode, "world", UNDOCKED_VP);
            assert_eq!(
                h.runtime()
                    .inspector()
                    .devtools()
                    .search_edit_for_focus(*expected_fid)
                    .unwrap()
                    .text(),
                "world"
            );
            h.send_devtools_key_tap(mode, AppKey::Character('z'), ctrl, UNDOCKED_VP);
            assert_eq!(
                h.runtime()
                    .inspector()
                    .devtools()
                    .search_edit_for_focus(*expected_fid)
                    .unwrap()
                    .text(),
                "Hello",
                "{mode:?}/{label}: PrimaryMod+Z must undo to previous buffer"
            );
            h.send_devtools_key_tap(mode, AppKey::Character('z'), ctrl_shift, UNDOCKED_VP);
            assert_eq!(
                h.runtime()
                    .inspector()
                    .devtools()
                    .search_edit_for_focus(*expected_fid)
                    .unwrap()
                    .text(),
                "world",
                "{mode:?}/{label}: PrimaryMod+Shift+Z must redo"
            );

            h.send_devtools_ime_preedit(mode, "zhong", UNDOCKED_VP);
            assert!(
                h.runtime()
                    .inspector()
                    .devtools()
                    .search_edit_for_focus(*expected_fid)
                    .unwrap()
                    .preedit()
                    .is_some(),
                "{mode:?}/{label}: IME Preedit must populate TextEditState::preedit"
            );
            h.send_devtools_key_tap(mode, AppKey::Escape, Modifiers::default(), UNDOCKED_VP);
            assert_eq!(
                h.runtime()
                    .inspector()
                    .devtools()
                    .search_edit_for_focus(*expected_fid)
                    .unwrap()
                    .preedit(),
                None
            );
            assert_eq!(
                h.runtime()
                    .inspector()
                    .devtools()
                    .search_edit_for_focus(*expected_fid)
                    .unwrap()
                    .text(),
                "world",
                "{mode:?}/{label}: Esc during Preedit must cancel composition and restore buffer"
            );
            assert_eq!(
                h.runtime().devtools_active_focus_id(),
                Some(*expected_fid),
                "{mode:?}/{label}: Esc cancelling Preedit must keep search focus"
            );

            h.send_devtools_ime_preedit(mode, "zhongwen", UNDOCKED_VP);
            h.send_devtools_ime_commit(mode, "中文", UNDOCKED_VP); // lang-ok: Chinese IME commit verification
            assert_eq!(
                h.runtime()
                    .inspector()
                    .devtools()
                    .search_edit_for_focus(*expected_fid)
                    .unwrap()
                    .text(),
                "world中文", // lang-ok: Chinese IME commit verification
                "{mode:?}/{label}: IME Commit must append committed CJK text into TextEditState"
            );

            h.send_devtools_key_tap(mode, AppKey::Escape, Modifiers::default(), UNDOCKED_VP);
            assert!(
                h.runtime()
                    .inspector()
                    .devtools()
                    .search_edit_for_focus(*expected_fid)
                    .unwrap()
                    .text()
                    .is_empty(),
                "{mode:?}/{label}: first Esc on non-empty search box must clear text"
            );
            assert_eq!(
                h.runtime().devtools_active_focus_id(),
                Some(*expected_fid),
                "{mode:?}/{label}: first Esc clearing text must keep focus in search box"
            );
        }

        assert_eq!(
            h.host_world_node_count(),
            baseline_world,
            "{mode:?}: 4 search boxes editing & IME must never mutate host UiWorld"
        );
    }
}

#[test]
fn gate_1603_six_popup_menus_overlay_session_navigation_inertia_and_return_focus_both_modes() {
    use unbound_app::DevToolsOverlayMenuKind;
    use unbound_devtools::{DevToolsDockSide, DevToolsTargetWindow, VramChannelFilter, VramSortBy};
    use unbound_input::EscapePolicy;

    for mode in [DevToolsHarnessMode::Docked, DevToolsHarnessMode::Undocked] {
        let mut h = new_harness();
        let baseline_world = h.host_world_node_count();
        h.open_devtools(mode);
        let _ = h.render_devtools_primitives(mode, UNDOCKED_VP);
        let vp = h.runtime().context().viewport;

        h.runtime_mut()
            .dispatch_devtools_action(DevToolsAction::FocusSearch(true), vp);
        let _ = h.render_devtools_primitives(mode, UNDOCKED_VP);
        h.runtime_mut()
            .dispatch_devtools_action(DevToolsAction::ToggleDockMenu, vp);
        let session = h
            .runtime()
            .devtools_overlay_session()
            .expect("DockMenu must register DevToolsOverlaySession");
        assert_eq!(session.menu_kind, DevToolsOverlayMenuKind::DockMenu);
        assert_eq!(session.escape_policy, EscapePolicy::Dismiss);
        assert_eq!(session.return_focus, Some(DEVTOOLS_SEARCH_FOCUS_ID));

        h.send_devtools_key_tap(mode, AppKey::Enter, Modifiers::default(), UNDOCKED_VP);
        assert!(
            h.runtime().inspector().devtools().dock_menu_open,
            "{mode:?}: first-frame Enter must be suppressed on DockMenu"
        );

        h.settle_frame();
        if mode == DevToolsHarnessMode::Docked {
            h.send_devtools_key_tap(mode, AppKey::Home, Modifiers::default(), UNDOCKED_VP);
            h.send_devtools_key_tap(mode, AppKey::Down, Modifiers::default(), UNDOCKED_VP);
            h.send_devtools_key_tap(mode, AppKey::Down, Modifiers::default(), UNDOCKED_VP);
            h.send_devtools_key_tap(mode, AppKey::Enter, Modifiers::default(), UNDOCKED_VP);
            assert!(
                !h.runtime().inspector().devtools().dock_menu_open,
                "{mode:?}: Enter after settle_frame must close DockMenu"
            );
            assert_eq!(
                h.runtime().inspector().devtools().dock,
                DevToolsDockSide::Bottom,
                "{mode:?}: Home+Down+Enter on DockMenu must select Bottom"
            );
            assert_eq!(
                h.runtime().devtools_active_focus_id(),
                Some(DEVTOOLS_SEARCH_FOCUS_ID),
                "{mode:?}: DockMenu confirmation must restore Return-Focus"
            );
            h.runtime_mut()
                .dispatch_devtools_action(DevToolsAction::SetDockSide(DevToolsDockSide::Right), vp);
        } else {
            assert!(
                h.runtime_mut()
                    .set_devtools_overlay_escape_policy(EscapePolicy::StrongModal)
            );
            h.send_devtools_key_tap(mode, AppKey::Escape, Modifiers::default(), UNDOCKED_VP);
            assert!(
                h.runtime().inspector().devtools().dock_menu_open,
                "{mode:?}: StrongModal must swallow Escape without dismissing menu"
            );
            assert!(
                h.runtime_mut()
                    .set_devtools_overlay_escape_policy(EscapePolicy::Dismiss)
            );
            h.send_devtools_key_tap(mode, AppKey::Escape, Modifiers::default(), UNDOCKED_VP);
            assert!(!h.runtime().inspector().devtools().dock_menu_open);
            assert_eq!(
                h.runtime().devtools_active_focus_id(),
                Some(DEVTOOLS_SEARCH_FOCUS_ID),
                "{mode:?}: Escape closing DockMenu must restore Return-Focus"
            );
        }

        h.runtime_mut()
            .inspector_mut()
            .devtools_mut()
            .target_windows = vec![
            DevToolsTargetWindow {
                id: 101,
                title: "Main".to_owned(),
                is_active: true,
                is_ghost: false,
            },
            DevToolsTargetWindow {
                id: 202,
                title: "Secondary".to_owned(),
                is_active: false,
                is_ghost: false,
            },
        ];
        h.runtime_mut()
            .dispatch_devtools_action(DevToolsAction::ToggleTargetMenu, vp);
        assert_eq!(
            h.runtime().devtools_overlay_session().map(|s| s.menu_kind),
            Some(DevToolsOverlayMenuKind::TargetWindowMenu)
        );
        h.settle_frame();
        h.send_devtools_key_tap(mode, AppKey::End, Modifiers::default(), UNDOCKED_VP);
        h.send_devtools_key_tap(mode, AppKey::Enter, Modifiers::default(), UNDOCKED_VP);
        assert!(!h.runtime().inspector().devtools().target_menu_open);
        assert_eq!(
            h.runtime().inspector().devtools().selected_target_window,
            Some(202),
            "{mode:?}: End+Enter on TargetWindowMenu must select second window"
        );
        assert!(h.runtime().devtools_overlay_session().is_none());

        let snap = h
            .runtime()
            .inspector()
            .last_snapshot()
            .cloned()
            .expect("Elements snapshot must exist after rendering DevTools");
        assert!(
            !snap.nodes.is_empty(),
            "{mode:?}: Elements snapshot must contain at least one node"
        );
        h.runtime_mut()
            .dispatch_devtools_action(DevToolsAction::FocusSearch(true), vp);
        h.send_devtools_text(mode, "keep", UNDOCKED_VP);
        assert_eq!(h.runtime().inspector().devtools().search_query(), "keep");
        let hidden_before = h.runtime().inspector().devtools().hidden_nodes.len();

        h.runtime_mut()
            .inspector_mut()
            .devtools_mut()
            .open_tree_context_menu(&snap, 0, Vec2::new(24.0, 24.0));
        h.send_devtools_key_tap(mode, AppKey::Down, Modifiers::default(), UNDOCKED_VP);
        assert_eq!(
            h.runtime().devtools_overlay_session().map(|s| s.menu_kind),
            Some(DevToolsOverlayMenuKind::ElementsContextMenu)
        );
        h.send_devtools_key_tap(mode, AppKey::Backspace, Modifiers::default(), UNDOCKED_VP);
        h.send_devtools_key_tap(
            mode,
            AppKey::Character('h'),
            Modifiers::default(),
            UNDOCKED_VP,
        );
        assert_eq!(
            h.runtime().inspector().devtools().search_query(),
            "keep",
            "{mode:?}: non-navigation keys during open menu must not mutate underlying search box"
        );
        assert_eq!(
            h.runtime().inspector().devtools().hidden_nodes.len(),
            hidden_before,
            "{mode:?}: non-navigation keys during open menu must not trigger Elements shortcuts"
        );
        h.send_devtools_key_tap(mode, AppKey::Escape, Modifiers::default(), UNDOCKED_VP);
        assert!(!h.runtime().inspector().devtools().context_menu.open);
        assert!(h.runtime().devtools_overlay_session().is_none());
        assert_eq!(
            h.runtime().devtools_active_focus_id(),
            Some(DEVTOOLS_SEARCH_FOCUS_ID),
            "{mode:?}: Esc on ElementsContextMenu must restore Return-Focus"
        );

        h.runtime_mut()
            .inspector_mut()
            .devtools_mut()
            .open_tree_context_menu(&snap, 0, Vec2::new(24.0, 24.0));
        h.send_devtools_key_tap(mode, AppKey::Home, Modifiers::default(), UNDOCKED_VP);
        assert_eq!(
            h.runtime().devtools_overlay_session().map(|s| s.menu_kind),
            Some(DevToolsOverlayMenuKind::ElementsContextMenu)
        );
        h.settle_frame();
        h.send_devtools_key_tap(mode, AppKey::Enter, Modifiers::default(), UNDOCKED_VP);
        assert!(
            !h.runtime().inspector().devtools().context_menu.open,
            "{mode:?}: Enter confirmation on ElementsContextMenu must close context_menu"
        );
        assert!(
            h.runtime().devtools_overlay_session().is_none(),
            "{mode:?}: Enter confirmation on ElementsContextMenu must clear DevToolsOverlaySession without rebuilding"
        );
        assert_eq!(
            h.runtime().devtools_active_focus_id(),
            Some(DEVTOOLS_SEARCH_FOCUS_ID),
            "{mode:?}: Enter confirmation on ElementsContextMenu must restore Return-Focus"
        );
        h.runtime_mut()
            .dispatch_devtools_action(DevToolsAction::SetSearchQuery(String::new()), vp);

        h.select_devtools_panel(DevToolsPanel::Vram);
        h.runtime_mut()
            .dispatch_devtools_action(DevToolsAction::VramFocusSearch(true), vp);
        let _ = h.render_devtools_primitives(mode, UNDOCKED_VP);

        h.runtime_mut()
            .dispatch_devtools_action(DevToolsAction::VramToggleCategoryDropdown, vp);
        assert_eq!(
            h.runtime().devtools_overlay_session().map(|s| s.menu_kind),
            Some(DevToolsOverlayMenuKind::VramCategoryDropdown)
        );
        h.settle_frame();
        h.send_devtools_key_tap(mode, AppKey::Home, Modifiers::default(), UNDOCKED_VP);
        h.send_devtools_key_tap(mode, AppKey::Down, Modifiers::default(), UNDOCKED_VP);
        h.send_devtools_key_tap(mode, AppKey::Enter, Modifiers::default(), UNDOCKED_VP);
        assert!(
            !h.runtime()
                .inspector()
                .devtools()
                .vram
                .category_dropdown_open
        );
        assert!(
            h.runtime()
                .inspector()
                .devtools()
                .vram
                .category_filter
                .is_some(),
            "{mode:?}: Home+Down+Enter on VramCategoryDropdown must select first category"
        );
        assert_eq!(
            h.runtime().devtools_active_focus_id(),
            Some(DEVTOOLS_VRAM_SEARCH_FOCUS_ID),
            "{mode:?}: VramCategoryDropdown must restore Return-Focus to VRAM search box"
        );

        h.runtime_mut()
            .dispatch_devtools_action(DevToolsAction::VramToggleSortDropdown, vp);
        assert_eq!(
            h.runtime().devtools_overlay_session().map(|s| s.menu_kind),
            Some(DevToolsOverlayMenuKind::VramSortDropdown)
        );
        h.settle_frame();
        h.send_devtools_key_tap(mode, AppKey::End, Modifiers::default(), UNDOCKED_VP);
        h.send_devtools_key_tap(mode, AppKey::Enter, Modifiers::default(), UNDOCKED_VP);
        assert!(!h.runtime().inspector().devtools().vram.sort_dropdown_open);
        assert_eq!(
            h.runtime().inspector().devtools().vram.sort_by,
            VramSortBy::Category,
            "{mode:?}: End+Enter on VramSortDropdown must select Category"
        );
        assert_eq!(
            h.runtime().devtools_active_focus_id(),
            Some(DEVTOOLS_VRAM_SEARCH_FOCUS_ID)
        );

        h.runtime_mut()
            .dispatch_devtools_action(DevToolsAction::VramToggleChannelDropdown, vp);
        assert_eq!(
            h.runtime().devtools_overlay_session().map(|s| s.menu_kind),
            Some(DevToolsOverlayMenuKind::VramChannelDropdown)
        );
        h.settle_frame();
        h.send_devtools_key_tap(mode, AppKey::Home, Modifiers::default(), UNDOCKED_VP);
        h.send_devtools_key_tap(mode, AppKey::Down, Modifiers::default(), UNDOCKED_VP);
        h.send_devtools_key_tap(mode, AppKey::Enter, Modifiers::default(), UNDOCKED_VP);
        assert!(
            !h.runtime()
                .inspector()
                .devtools()
                .vram
                .channel_dropdown_open
        );
        assert_eq!(
            h.runtime().inspector().devtools().vram.channel,
            VramChannelFilter::Rgb,
            "{mode:?}: Home+Down+Enter on VramChannelDropdown must select Rgb"
        );
        assert_eq!(
            h.runtime().devtools_active_focus_id(),
            Some(DEVTOOLS_VRAM_SEARCH_FOCUS_ID)
        );

        assert_eq!(
            h.host_world_node_count(),
            baseline_world,
            "{mode:?}: 6 popup menus via DevToolsOverlaySession must never mutate host UiWorld"
        );
    }
}

#[test]
fn gate_1603_six_level_escape_dismiss_ladder_both_modes() {
    for mode in [DevToolsHarnessMode::Docked, DevToolsHarnessMode::Undocked] {
        let mut h = new_harness();
        h.open_devtools(mode);
        let _ = h.render_devtools_primitives(mode, UNDOCKED_VP);
        let vp = h.runtime().context().viewport;

        h.runtime_mut().set_reduced_motion(true);
        h.runtime_mut().set_exploded_view_enabled(true);
        assert!(h.runtime().is_exploded_view_active());

        h.runtime_mut().inspector_mut().devtools_mut().pick_mode =
            unbound_devtools::DevToolsPickMode::Element;
        assert!(h.runtime().inspector().devtools().pick_mode.is_active());

        h.runtime_mut()
            .dispatch_devtools_action(DevToolsAction::FocusSearch(true), vp);
        let _ = h.render_devtools_primitives(mode, UNDOCKED_VP);
        h.send_devtools_text(mode, "alpha", UNDOCKED_VP);
        assert_eq!(h.runtime().inspector().devtools().search_query(), "alpha");

        h.runtime_mut()
            .dispatch_devtools_action(DevToolsAction::ToggleDockMenu, vp);
        assert!(h.runtime().inspector().devtools().dock_menu_open);

        h.set_pressed_key_session(Some(unbound_app::PressedKeySession {
            node: DEVTOOLS_PANEL_FOCUS_ID.raw(),
            key: unbound_app::ActivationKey::Space,
            policy: unbound_input::ActivationPolicy::Button,
        }));
        assert!(
            h.pressed_key_session().is_some(),
            "{mode:?}: PressedKeySession must be active before Esc 1"
        );

        h.send_devtools_ime_preedit(mode, "pin", UNDOCKED_VP);
        assert!(
            h.runtime()
                .inspector()
                .devtools()
                .search_edit
                .preedit()
                .is_some(),
            "{mode:?}: IME Preedit must be active before Esc 1"
        );

        h.send_devtools_key_tap(mode, AppKey::Escape, Modifiers::default(), UNDOCKED_VP);
        assert_eq!(
            h.runtime().inspector().devtools().search_edit.preedit(),
            None,
            "{mode:?}: Esc #1 must cancel IME Preedit"
        );
        assert!(
            h.pressed_key_session().is_some(),
            "{mode:?}: Esc #1 cancelling IME Preedit must not clear Level 2 PressedKeySession"
        );
        assert_eq!(h.runtime().inspector().devtools().search_query(), "alpha");
        assert!(h.runtime().inspector().devtools().dock_menu_open);
        assert!(h.runtime().inspector().devtools().pick_mode.is_active());
        assert!(h.runtime().is_exploded_view_active());

        h.send_devtools_key_tap(mode, AppKey::Escape, Modifiers::default(), UNDOCKED_VP);
        assert!(
            h.pressed_key_session().is_none(),
            "{mode:?}: Esc #2 must cancel active PressedKeySession"
        );
        assert!(
            h.runtime().inspector().devtools().dock_menu_open,
            "{mode:?}: Esc #2 cancelling PressedKeySession must not close Level 3 menu yet"
        );
        assert_eq!(h.runtime().inspector().devtools().search_query(), "alpha");
        assert!(h.runtime().inspector().devtools().pick_mode.is_active());
        assert!(h.runtime().is_exploded_view_active());

        h.send_devtools_key_tap(mode, AppKey::Escape, Modifiers::default(), UNDOCKED_VP);
        assert!(
            !h.runtime().inspector().devtools().dock_menu_open,
            "{mode:?}: Esc #3 must dismiss top DevTools menu"
        );
        assert!(h.runtime().devtools_overlay_session().is_none());
        assert_eq!(
            h.runtime().devtools_active_focus_id(),
            Some(DEVTOOLS_SEARCH_FOCUS_ID)
        );
        assert_eq!(h.runtime().inspector().devtools().search_query(), "alpha");
        assert!(h.runtime().inspector().devtools().pick_mode.is_active());
        assert!(h.runtime().is_exploded_view_active());

        h.send_devtools_key_tap(mode, AppKey::Escape, Modifiers::default(), UNDOCKED_VP);
        assert!(
            h.runtime().inspector().devtools().search_query().is_empty(),
            "{mode:?}: Esc #3 must clear non-empty search box text first"
        );
        assert_eq!(
            h.runtime().devtools_active_focus_id(),
            Some(DEVTOOLS_SEARCH_FOCUS_ID),
            "{mode:?}: Esc #3 clearing text must keep focus in search box"
        );
        assert!(h.runtime().inspector().devtools().pick_mode.is_active());
        assert!(h.runtime().is_exploded_view_active());

        h.send_devtools_key_tap(mode, AppKey::Escape, Modifiers::default(), UNDOCKED_VP);
        assert_eq!(
            h.runtime().devtools_active_focus_id(),
            Some(DEVTOOLS_PANEL_FOCUS_ID),
            "{mode:?}: Esc #4 on empty search box must blur back to DEVTOOLS_PANEL_FOCUS_ID"
        );
        assert!(h.runtime().inspector().devtools().pick_mode.is_active());
        assert!(h.runtime().is_exploded_view_active());

        h.send_devtools_key_tap(mode, AppKey::Escape, Modifiers::default(), UNDOCKED_VP);
        assert!(
            !h.runtime().inspector().devtools().pick_mode.is_active(),
            "{mode:?}: Esc #5 must exit Pick Mode"
        );
        assert!(
            h.runtime().is_exploded_view_active(),
            "{mode:?}: Esc #5 exiting Pick Mode must not exit 3D exploded view yet"
        );

        h.send_devtools_key_tap(mode, AppKey::Escape, Modifiers::default(), UNDOCKED_VP);
        assert!(
            !h.runtime().is_exploded_view_active(),
            "{mode:?}: Esc #6 must fallback-exit 3D exploded view"
        );
    }
}

#[test]
fn gate_1603_panel_switch_prunes_overlay_session_and_return_focus_stack_both_modes() {
    for mode in [DevToolsHarnessMode::Docked, DevToolsHarnessMode::Undocked] {
        let mut h = new_harness();
        h.open_devtools(mode);
        let _ = h.render_devtools_primitives(mode, UNDOCKED_VP);
        let vp = h.runtime().context().viewport;

        h.select_devtools_panel(DevToolsPanel::Vram);
        h.runtime_mut()
            .dispatch_devtools_action(DevToolsAction::VramFocusSearch(true), vp);
        let _ = h.render_devtools_primitives(mode, UNDOCKED_VP);
        h.runtime_mut()
            .dispatch_devtools_action(DevToolsAction::VramToggleCategoryDropdown, vp);
        h.runtime_mut().push_devtools_return_focus_for_test();
        assert!(h.runtime().devtools_overlay_session().is_some());
        assert!(h.runtime().devtools_return_focus_residue_count() > 0);

        h.select_devtools_panel(DevToolsPanel::Elements);
        let _ = h.render_devtools_primitives(mode, UNDOCKED_VP);
        assert!(
            !h.runtime()
                .inspector()
                .devtools()
                .vram
                .category_dropdown_open,
            "{mode:?}: panel switch must close open VRAM dropdown"
        );
        assert!(
            h.runtime().devtools_overlay_session().is_none(),
            "{mode:?}: panel switch must clear DevToolsOverlaySession"
        );
        assert_eq!(
            h.runtime().devtools_return_focus_residue_count(),
            0,
            "{mode:?}: panel switch must prune Return-Focus Stack"
        );
        assert_eq!(
            h.runtime().devtools_active_focus_id(),
            Some(DEVTOOLS_PANEL_FOCUS_ID),
            "{mode:?}: panel switch must migrate stale search focus to DEVTOOLS_PANEL_FOCUS_ID"
        );
    }
}

#[test]
fn gate_1605_elements_partitions_double_click_home_end_and_activation_both_modes() {
    use unbound_devtools::{
        DEVTOOLS_ELEMENTS_TREE_FOCUS_ID, DevToolsTab, PseudoStateKind,
        devtools_forced_pseudo_state_key, devtools_tab_key, devtools_tree_row_key,
    };
    use unbound_input::FocusId;

    for mode in [DevToolsHarnessMode::Docked, DevToolsHarnessMode::Undocked] {
        let mut h = new_harness();
        let baseline_world = h.host_world_node_count();
        h.open_devtools(mode);
        let _ = h.render_devtools_primitives(mode, UNDOCKED_VP);
        let vp = h.runtime().context().viewport;

        h.runtime_mut()
            .focus_devtools_for_test(DEVTOOLS_ELEMENTS_TREE_FOCUS_ID);
        let _ = h.render_devtools_primitives(mode, UNDOCKED_VP);
        h.send_devtools_key_tap(mode, AppKey::End, Modifiers::default(), UNDOCKED_VP);
        let end_key = h.runtime().inspector().devtools().selected_key;
        assert!(
            end_key.is_some(),
            "{mode:?}: End in Elements tree must select the last visible row"
        );
        let snap = h
            .runtime()
            .inspector()
            .last_snapshot()
            .cloned()
            .expect("Elements snapshot must exist");
        let end_idx = snap
            .nodes
            .iter()
            .position(|n| Some(n.key) == end_key)
            .expect("end_key must exist in snapshot");
        assert_eq!(
            h.runtime().devtools_active_descendant(),
            Some((
                DEVTOOLS_ELEMENTS_TREE_FOCUS_ID,
                FocusId::new(devtools_tree_row_key(end_idx)),
            )),
            "{mode:?}: End in Elements tree must update ActiveDescendant"
        );

        h.send_devtools_key_tap(mode, AppKey::Home, Modifiers::default(), UNDOCKED_VP);
        let home_key = h.runtime().inspector().devtools().selected_key;
        assert!(
            home_key.is_some() && home_key != end_key,
            "{mode:?}: Home in Elements tree must jump back to first visible row"
        );
        let home_idx = snap
            .nodes
            .iter()
            .position(|n| Some(n.key) == home_key)
            .expect("home_key must exist in snapshot");
        assert_eq!(
            h.runtime().devtools_active_descendant(),
            Some((
                DEVTOOLS_ELEMENTS_TREE_FOCUS_ID,
                FocusId::new(devtools_tree_row_key(home_idx)),
            )),
            "{mode:?}: Home in Elements tree must update ActiveDescendant"
        );

        h.send_devtools_key_tap(mode, AppKey::PageDown, Modifiers::default(), UNDOCKED_VP);
        assert_eq!(
            h.runtime().inspector().devtools().selected_key,
            end_key,
            "{mode:?}: PageDown in compact Elements tree must advance to last visible row"
        );
        h.send_devtools_key_tap(mode, AppKey::PageUp, Modifiers::default(), UNDOCKED_VP);
        assert_eq!(
            h.runtime().inspector().devtools().selected_key,
            home_key,
            "{mode:?}: PageUp in compact Elements tree must return to first visible row"
        );

        let _ = h.render_devtools_primitives(mode, UNDOCKED_VP);
        if let Some(layout) = h.runtime().inspector().last_panel_layout() {
            let center = Vec2::new(
                layout.tree_rect.origin.x + 60.0,
                layout.tree_rect.origin.y + 12.0,
            );
            let root_key = snap.nodes[0].key;
            let was_expanded = h
                .runtime()
                .inspector()
                .devtools()
                .expanded_keys
                .contains(&root_key);
            for _ in 0..2 {
                match mode {
                    DevToolsHarnessMode::Docked => {
                        let _ = h.runtime_mut().pointer_move(center);
                        let _ = h
                            .runtime_mut()
                            .pointer_down(center, unbound_input::PointerButton::Left);
                        let _ = h
                            .runtime_mut()
                            .pointer_up(center, unbound_input::PointerButton::Left);
                    }
                    DevToolsHarnessMode::Undocked => {
                        let mv = unbound_platform::PlatformEvent::CursorMoved {
                            x: f64::from(center.x),
                            y: f64::from(center.y),
                        };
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
                            .handle_undocked_devtools_window_event(&mv, UNDOCKED_VP);
                        let _ = h
                            .runtime_mut()
                            .handle_undocked_devtools_window_event(&down, UNDOCKED_VP);
                        let _ = h
                            .runtime_mut()
                            .handle_undocked_devtools_window_event(&up, UNDOCKED_VP);
                    }
                }
            }
            let now_expanded = h
                .runtime()
                .inspector()
                .devtools()
                .expanded_keys
                .contains(&root_key);
            assert_ne!(
                was_expanded, now_expanded,
                "{mode:?}: double-clicking 2D tree row must toggle parent expand/collapse state"
            );
            if !now_expanded {
                h.runtime_mut()
                    .dispatch_devtools_action(DevToolsAction::ToggleExpand(root_key), vp);
            }
        }

        let _ = h.render_devtools_primitives(mode, UNDOCKED_VP);
        let events_tab_fid = FocusId::new(devtools_tab_key(DevToolsTab::EventsAndHealth));
        h.runtime_mut().focus_devtools_for_test(events_tab_fid);
        h.send_devtools_key_tap(mode, AppKey::Enter, Modifiers::default(), UNDOCKED_VP);
        assert_eq!(
            h.runtime().inspector().devtools().active_tab,
            DevToolsTab::EventsAndHealth,
            "{mode:?}: Enter on detail sub-tab must switch active_tab to EventsAndHealth"
        );

        let styles_tab_fid = FocusId::new(devtools_tab_key(DevToolsTab::StylesAndLayout));
        h.runtime_mut().focus_devtools_for_test(styles_tab_fid);
        h.send_devtools_key_tap(mode, AppKey::Space, Modifiers::default(), UNDOCKED_VP);
        assert_eq!(
            h.runtime().inspector().devtools().active_tab,
            DevToolsTab::StylesAndLayout,
            "{mode:?}: Space on detail sub-tab must switch active_tab back to StylesAndLayout"
        );

        h.runtime_mut()
            .dispatch_devtools_action(DevToolsAction::ToggleForceStateBar, vp);
        let _ = h.render_devtools_primitives(mode, UNDOCKED_VP);
        let hover_fid = FocusId::new(devtools_forced_pseudo_state_key(PseudoStateKind::Hover));
        h.runtime_mut().focus_devtools_for_test(hover_fid);
        let selected_node = h
            .runtime()
            .inspector()
            .devtools()
            .selected_key
            .expect("selected node must exist");
        let before_hover = h
            .runtime()
            .inspector()
            .devtools()
            .forced_state_for(selected_node)
            .hover;
        h.send_devtools_key_tap(mode, AppKey::Space, Modifiers::default(), UNDOCKED_VP);
        let after_hover = h
            .runtime()
            .inspector()
            .devtools()
            .forced_state_for(selected_node)
            .hover;
        assert_ne!(
            before_hover, after_hover,
            "{mode:?}: Space on focused pseudo-state checkbox must toggle forced :hover"
        );

        assert_eq!(
            h.host_world_node_count(),
            baseline_world,
            "{mode:?}: Elements keyboard/mouse workflow must never mutate host UiWorld"
        );
    }
}

#[test]
fn gate_1605_performance_subview_nav_shortcuts_and_context_menu_both_modes() {
    use unbound_app::DevToolsOverlayMenuKind;
    use unbound_devtools::{
        DEVTOOLS_PERF_LIST_FOCUS_ID, PerformanceSubView, devtools_perf_subview_key,
    };
    use unbound_input::FocusId;

    for mode in [DevToolsHarnessMode::Docked, DevToolsHarnessMode::Undocked] {
        let mut h = new_harness();
        let baseline_world = h.host_world_node_count();
        h.open_devtools(mode);
        h.select_devtools_panel(DevToolsPanel::Performance);
        let _ = h.render_devtools_primitives(mode, UNDOCKED_VP);

        let mem_tab_fid = FocusId::new(devtools_perf_subview_key(PerformanceSubView::MemoryVram));
        h.runtime_mut().focus_devtools_for_test(mem_tab_fid);
        h.send_devtools_key_tap(mode, AppKey::Space, Modifiers::default(), UNDOCKED_VP);
        assert_eq!(
            h.runtime().inspector().devtools().active_perf_view,
            PerformanceSubView::MemoryVram,
            "{mode:?}: Space on MemoryVram sub-view tab must switch active_perf_view"
        );

        let primary = Modifiers {
            ctrl: true,
            ..Modifiers::default()
        };
        let rec_before = h.runtime_mut().performance_mut().is_recording();
        h.send_devtools_key_tap(mode, AppKey::Character('e'), primary, UNDOCKED_VP);
        assert_ne!(
            h.runtime_mut().performance_mut().is_recording(),
            rec_before,
            "{mode:?}: PrimaryMod+E in Performance panel must toggle recording"
        );
        h.send_devtools_key_tap(mode, AppKey::Character('e'), primary, UNDOCKED_VP);
        assert_eq!(h.runtime_mut().performance_mut().is_recording(), rec_before);

        let primary_shift = Modifiers {
            ctrl: true,
            shift: true,
            ..Modifiers::default()
        };
        h.send_devtools_key_tap(mode, AppKey::Character('f'), primary_shift, UNDOCKED_VP);
        h.send_devtools_key_tap(mode, AppKey::Character('r'), primary, UNDOCKED_VP);
        let _ = h.render_devtools_primitives(mode, UNDOCKED_VP);

        h.runtime_mut()
            .focus_devtools_for_test(DEVTOOLS_PERF_LIST_FOCUS_ID);
        h.send_devtools_key_tap(mode, AppKey::Down, Modifiers::default(), UNDOCKED_VP);
        assert!(
            h.runtime()
                .inspector()
                .devtools()
                .perf_selected_item_index
                .is_some(),
            "{mode:?}: Down in Performance list container must advance perf_selected_item_index"
        );

        let shift_only = Modifiers {
            shift: true,
            ..Modifiers::default()
        };
        h.send_devtools_key_tap(mode, AppKey::F(10), shift_only, UNDOCKED_VP);
        assert_eq!(
            h.runtime().devtools_overlay_session().map(|s| s.menu_kind),
            Some(DevToolsOverlayMenuKind::PerformanceContextMenu),
            "{mode:?}: Shift+F10 in Performance panel must open PerformanceContextMenu via DevToolsOverlaySession"
        );
        h.send_devtools_key_tap(mode, AppKey::Escape, Modifiers::default(), UNDOCKED_VP);
        assert!(
            h.runtime().devtools_overlay_session().is_none(),
            "{mode:?}: Esc must dismiss PerformanceContextMenu and clear DevToolsOverlaySession"
        );
        assert_eq!(
            h.runtime().devtools_active_focus_id(),
            Some(DEVTOOLS_PERF_LIST_FOCUS_ID),
            "{mode:?}: Esc on PerformanceContextMenu must restore Return-Focus"
        );

        h.send_devtools_key_tap(mode, AppKey::Enter, Modifiers::default(), UNDOCKED_VP);
        assert_eq!(
            h.runtime().inspector().devtools().active_panel,
            DevToolsPanel::Vram,
            "{mode:?}: Enter in MemoryVram list container must jump to Vram panel"
        );

        assert_eq!(
            h.host_world_node_count(),
            baseline_world,
            "{mode:?}: Performance keyboard/menu workflow must never mutate host UiWorld"
        );
    }
}

#[test]
fn gate_1605_console_cursor_discrete_multiselect_chips_and_context_menu_both_modes() {
    use unbound_app::DevToolsOverlayMenuKind;
    use unbound_app::console_capture::ConsoleLogStore;
    use unbound_devtools::{
        ConsoleLevel, ConsoleSource, DEVTOOLS_CONSOLE_LIST_FOCUS_ID,
        devtools_console_level_chip_key,
    };
    use unbound_input::FocusId;

    let store = ConsoleLogStore::global();
    let mut seqs = Vec::new();
    for i in 0..5 {
        store.push_entry(
            ConsoleSource::Log,
            ConsoleLevel::Info,
            "gate_1605",
            format!("console-gate-1605-entry-{i}"),
        );
        seqs.push(store.latest_seq());
    }

    for mode in [DevToolsHarnessMode::Docked, DevToolsHarnessMode::Undocked] {
        let mut h = new_harness();
        let baseline_world = h.host_world_node_count();
        h.open_devtools(mode);
        h.select_devtools_panel(DevToolsPanel::Console);
        let _ = h.render_devtools_primitives(mode, UNDOCKED_VP);
        let vp = h.runtime().context().viewport;

        h.runtime_mut()
            .focus_devtools_for_test(DEVTOOLS_CONSOLE_LIST_FOCUS_ID);
        h.send_devtools_key_tap(mode, AppKey::End, Modifiers::default(), UNDOCKED_VP);
        let end_seq = h
            .runtime()
            .inspector()
            .devtools()
            .console_selection_focus_seq
            .expect("End in Console list must select last row");
        let end_ad = h.runtime().devtools_active_descendant();
        assert_eq!(
            end_ad.map(|(container, _)| container),
            Some(DEVTOOLS_CONSOLE_LIST_FOCUS_ID),
            "{mode:?}: End in Console list must update ActiveDescendant on console list container"
        );

        h.send_devtools_key_tap(mode, AppKey::Up, Modifiers::default(), UNDOCKED_VP);
        let up_seq = h
            .runtime()
            .inspector()
            .devtools()
            .console_selection_focus_seq
            .expect("Up in Console list must select previous row");
        assert!(
            up_seq < end_seq,
            "{mode:?}: Up in Console list must move cursor to an earlier entry"
        );

        let first_seq = seqs[0];
        let mid_seq = seqs[1];
        let third_seq = seqs[2];
        h.runtime_mut().dispatch_devtools_action(
            DevToolsAction::SelectConsoleLine {
                seq: first_seq,
                extend: false,
            },
            vp,
        );
        h.runtime_mut()
            .dispatch_devtools_action(DevToolsAction::ToggleConsoleLineSelection(third_seq), vp);
        assert!(
            h.runtime()
                .inspector()
                .devtools()
                .console_is_seq_selected(first_seq),
            "{mode:?}: first discrete-selected console row must be selected"
        );
        assert!(
            !h.runtime()
                .inspector()
                .devtools()
                .console_is_seq_selected(mid_seq),
            "{mode:?}: middle non-selected console row must stay unselected"
        );
        assert!(
            h.runtime()
                .inspector()
                .devtools()
                .console_is_seq_selected(third_seq),
            "{mode:?}: third discrete-selected console row must be selected"
        );

        let info_chip_fid = FocusId::new(devtools_console_level_chip_key(ConsoleLevel::Info));
        h.runtime_mut().focus_devtools_for_test(info_chip_fid);
        let before_mask = h.runtime().inspector().devtools().console_level_mask;
        h.send_devtools_key_tap(mode, AppKey::Space, Modifiers::default(), UNDOCKED_VP);
        assert_ne!(
            h.runtime().inspector().devtools().console_level_mask,
            before_mask,
            "{mode:?}: Space on Console level filter chip must toggle level mask"
        );
        h.send_devtools_key_tap(mode, AppKey::Space, Modifiers::default(), UNDOCKED_VP);
        assert_eq!(
            h.runtime().inspector().devtools().console_level_mask,
            before_mask
        );

        h.runtime_mut()
            .focus_devtools_for_test(DEVTOOLS_CONSOLE_LIST_FOCUS_ID);
        let shift_only = Modifiers {
            shift: true,
            ..Modifiers::default()
        };
        h.send_devtools_key_tap(mode, AppKey::F(10), shift_only, UNDOCKED_VP);
        assert_eq!(
            h.runtime().devtools_overlay_session().map(|s| s.menu_kind),
            Some(DevToolsOverlayMenuKind::ConsoleContextMenu),
            "{mode:?}: Shift+F10 in Console panel must open ConsoleContextMenu via DevToolsOverlaySession"
        );
        h.send_devtools_key_tap(mode, AppKey::Escape, Modifiers::default(), UNDOCKED_VP);
        assert!(h.runtime().devtools_overlay_session().is_none());
        assert_eq!(
            h.runtime().devtools_active_focus_id(),
            Some(DEVTOOLS_CONSOLE_LIST_FOCUS_ID),
            "{mode:?}: Esc on ConsoleContextMenu must restore Return-Focus"
        );

        assert_eq!(
            h.host_world_node_count(),
            baseline_world,
            "{mode:?}: Console keyboard/menu workflow must never mutate host UiWorld"
        );
    }
}

#[test]
fn gate_1605_shell_panel_cycle_and_shortcuts_overlay_both_modes() {
    use unbound_app::DevToolsOverlayMenuKind;

    for mode in [DevToolsHarnessMode::Docked, DevToolsHarnessMode::Undocked] {
        let mut h = new_harness();
        let baseline_world = h.host_world_node_count();
        h.open_devtools(mode);
        let _ = h.render_devtools_primitives(mode, UNDOCKED_VP);
        let vp = h.runtime().context().viewport;
        h.runtime_mut()
            .focus_devtools_for_test(DEVTOOLS_PANEL_FOCUS_ID);

        let primary = Modifiers {
            ctrl: true,
            ..Modifiers::default()
        };

        assert_eq!(
            h.runtime().inspector().devtools().active_panel,
            DevToolsPanel::Elements
        );
        h.send_devtools_key_tap(mode, AppKey::Character(']'), primary, UNDOCKED_VP);
        assert_eq!(
            h.runtime().inspector().devtools().active_panel,
            DevToolsPanel::ALL[1],
            "{mode:?}: PrimaryMod+] must advance to next top-level panel"
        );
        h.send_devtools_key_tap(mode, AppKey::Character('['), primary, UNDOCKED_VP);
        assert_eq!(
            h.runtime().inspector().devtools().active_panel,
            DevToolsPanel::Elements,
            "{mode:?}: PrimaryMod+[ must return to previous top-level panel"
        );

        h.runtime_mut()
            .dispatch_devtools_action(DevToolsAction::FocusSearch(true), vp);
        let _ = h.render_devtools_primitives(mode, UNDOCKED_VP);
        let shift_only = Modifiers {
            shift: true,
            ..Modifiers::default()
        };
        h.send_devtools_key_tap(mode, AppKey::Character('?'), shift_only, UNDOCKED_VP);
        assert!(
            !h.runtime().inspector().devtools().shortcuts_overlay_open,
            "{mode:?}: '?' while text input is focused must NOT open shortcuts overlay"
        );

        h.runtime_mut()
            .focus_devtools_for_test(DEVTOOLS_PANEL_FOCUS_ID);
        h.send_devtools_key_tap(mode, AppKey::Character('?'), shift_only, UNDOCKED_VP);
        assert!(
            h.runtime().inspector().devtools().shortcuts_overlay_open,
            "{mode:?}: '?' on panel container must open shortcuts overlay"
        );
        assert_eq!(
            h.runtime().devtools_overlay_session().map(|s| s.menu_kind),
            Some(DevToolsOverlayMenuKind::ShortcutsOverlay),
            "{mode:?}: shortcuts overlay must be tracked by DevToolsOverlaySession"
        );
        let overlay_prims = h.render_devtools_primitives(mode, UNDOCKED_VP);
        assert!(
            !overlay_prims.is_empty(),
            "{mode:?}: shortcuts overlay must emit visible primitives"
        );
        h.send_devtools_key_tap(mode, AppKey::Escape, Modifiers::default(), UNDOCKED_VP);
        assert!(
            !h.runtime().inspector().devtools().shortcuts_overlay_open,
            "{mode:?}: Esc must dismiss shortcuts overlay"
        );
        assert!(h.runtime().devtools_overlay_session().is_none());
        assert_eq!(
            h.runtime().devtools_active_focus_id(),
            Some(DEVTOOLS_PANEL_FOCUS_ID),
            "{mode:?}: Esc dismissing shortcuts overlay must restore Return-Focus"
        );

        assert_eq!(
            h.host_world_node_count(),
            baseline_world,
            "{mode:?}: Shell shortcuts & overlay must never mutate host UiWorld"
        );
    }
}
