//! DevTools 检查视图无头 FocusPayload 合流、Focus Adorner 与窗口无关 InputArbiter 双态门禁（#1602）。
//!
//! 参数化覆盖 `DevToolsHarnessMode::Docked` 与 `DevToolsHarnessMode::Undocked` 双模式下的 6 项 CI 硬门禁：
//! 1. 键盘聚焦 DevTools 控件后 `SubElement::FocusRing` 存在且几何矩形非零有效；
//! 2. 鼠标 `FocusCause::Pointer` 点击 DevTools 搜索框/控件绝不闪出焦点环（`focus_visible == false`）；
//! 3. 开启/切面板/热切换/渲染 DevTools 全程宿主 `UiWorld` 节点变更计数为 0；
//! 4. IME `Preedit` 组合态下 `Escape`/`Enter`/`ArrowDown`/`H`/`R` 零快捷键抢吃，且 `Commit` 正常写入；
//! 5. 停靠↔独立窗热切换与面板切换后零悬空焦点、零 `Return-Focus Stack` 残留；
//! 6. 跨面板（Performance/VRAM/Console）按下 `Arrow`/`H`/`Ctrl+F`/`R`/`PrimaryMod+R` 零跨面板串扰。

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

/// 门禁 1 + 门禁 2：双态下键盘聚焦发射非零几何 `SubElement::FocusRing`，指针点击零闪环。
#[test]
fn gate_1_and_2_focus_ring_geometry_and_pointer_zero_flash_both_modes() {
    for mode in [DevToolsHarnessMode::Docked, DevToolsHarnessMode::Undocked] {
        let mut h = new_harness();
        h.open_devtools(mode);

        // 先用鼠标点击（FocusCause::Pointer）聚焦 Elements 搜索框：绝不可闪出 FocusRing。
        let vp = h.runtime().context().viewport;
        h.runtime_mut()
            .dispatch_devtools_action(DevToolsAction::FocusSearch(true), vp);
        // 显式模拟指针聚焦（`FocusSearch(true)` 使用 Programmatic，这里用 Pointer 覆盖验证指针零闪环）。
        let _ = h.render_devtools_primitives(mode, UNDOCKED_VP);
        match mode {
            DevToolsHarnessMode::Docked => {
                // 在停靠态通过点击 DevTools 面板区域触发 Pointer 聚焦。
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

        // 随后通过键盘 Tab 导航进入 DevTools 控件：必须激活 focus_visible 并发射双层非零 FocusRing。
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

        // 面板已聚焦且键盘焦点环激活后，鼠标点击必须经 FocusCause::Pointer 立即熄灭焦点环。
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

/// 门禁 3：宿主 `UiWorld` 变更计数为 0（开启、切面板、聚焦、热切换与渲染 DevTools 绝不污染宿主世界）。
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

/// 门禁 4：双态 IME `Preedit` 组合态零快捷键抢吃，且 `Commit` 正常写入搜索框、独立窗产出合法光标区。
#[test]
fn gate_4_ime_preedit_zero_key_stealing_and_commit_both_modes() {
    for mode in [DevToolsHarnessMode::Docked, DevToolsHarnessMode::Undocked] {
        let mut h = new_harness();
        h.open_devtools(mode);
        let vp = h.runtime().context().viewport;

        // 聚焦 Elements 搜索框并完成一帧渲染以便回放 FocusPayload。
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

        // 进入 IME Preedit 组合态：Enter / ArrowDown / H / R 绝不可被面板快捷键抢吃，也不可修改搜索框文本。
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
            h.runtime().inspector().devtools().search_query.is_empty(),
            "{mode:?}: IME Preedit must not prematurely mutate search query"
        );

        // Escape 仅取消预编辑，不退出搜索框焦点。
        h.send_devtools_key_tap(mode, AppKey::Escape, Modifiers::default(), UNDOCKED_VP);
        assert_eq!(
            h.runtime().devtools_active_focus_id(),
            Some(DEVTOOLS_SEARCH_FOCUS_ID),
            "{mode:?}: Escape during IME Preedit must cancel preedit without blurring search input"
        );

        // 重新 Preedit 并 Commit：文本正确写入搜索框。
        h.send_devtools_ime_preedit(mode, "btn", UNDOCKED_VP);
        h.send_devtools_ime_commit(mode, "button", UNDOCKED_VP);
        assert_eq!(
            h.runtime().inspector().devtools().search_query,
            "button",
            "{mode:?}: IME Commit must insert text into focused DevTools search input"
        );
    }
}

/// 门禁 5：停靠↔独立窗热切换与面板切换零悬空焦点、零 `Return-Focus Stack` 残留。
#[test]
fn gate_5_hot_switch_and_panel_switch_zero_dangling_focus_and_return_stack() {
    let mut h = new_harness();
    h.open_devtools(DevToolsHarnessMode::Docked);
    let vp = h.runtime().context().viewport;

    // 停靠态下聚焦 Elements 搜索框并压入一条 Return-Focus 条目。
    h.runtime_mut()
        .dispatch_devtools_action(DevToolsAction::FocusSearch(true), vp);
    let _ = h.render_devtools_primitives(DevToolsHarnessMode::Docked, UNDOCKED_VP);
    h.runtime_mut().push_devtools_return_focus_for_test();
    assert_eq!(h.runtime().devtools_return_focus_residue_count(), 1);

    // 热切换：Docked → Undocked。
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

    // 独立窗下聚焦 Elements 搜索框并压入 Return-Focus，随后切至 Performance 面板（无搜索框）。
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

    // 热切换：Undocked → Docked。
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

    // 独立窗聚焦并处于 IME 预编辑与 Return-Focus 残留态时，toggle_inspector 关闭必须走统一清理事务。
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

/// 门禁 6：跨面板 `Arrow`/`H`/`Ctrl+F`/`R`/`PrimaryMod+R` 零串扰（双态全覆盖）。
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

        // 先聚焦 DevTools 面板并在 Elements 面板选中根节点，作为跨面板串扰基线。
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

        // 1. 切到 Performance 面板：ArrowDown / H / Ctrl+F / R 均不可串扰 Elements 或聚焦隐藏搜索框。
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

        // 2. 切到 Console 面板：Ctrl+F 必须聚焦 Console 搜索框而非 Elements，且 H 不可隐藏 Elements 节点。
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

        // 3. 切到 VRAM 面板：Ctrl+F 必须聚焦 VRAM 搜索框，ArrowDown / H 不串扰 Elements。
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

    // 4. 停靠态下焦点在宿主而非 DevTools 时，PrimaryMod+R 与 Escape 绝不可被 DevTools 抢吃。
    let mut h = new_harness();
    h.open_devtools(DevToolsHarnessMode::Docked);
    let _ = h.render_devtools_primitives(DevToolsHarnessMode::Docked, UNDOCKED_VP);
    // 点击宿主内容区（左上角）将焦点切回宿主。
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
