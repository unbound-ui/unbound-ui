//! 入站无障碍动作两级回流、声明式容器 API、多窗/DevTools 语义出口与缺口诊断单元测试。

use crate::prelude::*;
use unbound_devtools::A11yGapKind;
use unbound_math::{Rect, Vec2};
use unbound_widgets::{
    ButtonDesc, CheckState, CheckboxDesc, NumberInputDesc, SelectDesc, SliderDesc, SwitchDesc,
    TextInputDesc,
};

const KEY_LANDMARK_MAIN: u64 = 1001;
const KEY_SEMANTIC_CARD: u64 = 1002;
const KEY_UNANNOTATED_CARD: u64 = 1003;
const KEY_BUTTON_ACTION: u64 = 1010;
const KEY_CHECKBOX: u64 = 1011;
const KEY_SWITCH: u64 = 1012;
const KEY_SLIDER: u64 = 1013;
const KEY_TEXT_INPUT: u64 = 1014;
const KEY_NUMBER_INPUT: u64 = 1015;
const KEY_SELECT: u64 = 1016;
const KEY_EXPANDER: u64 = 1017;
const KEY_CUSTOM_NODE: u64 = 1018;
const KEY_SCROLL_VIEW: u64 = 1020;
const KEY_SCROLL_ITEM_FAR: u64 = 1021;

#[derive(Clone, Debug, PartialEq, Eq)]
enum DemoAction {
    RunPrimary,
}

#[derive(Default)]
struct DemoState {
    switch_on: bool,
    slider_val: f32,
    text_val: String,
    select_idx: usize,
    expander_open: bool,
    primary_clicks: u32,
    passthrough_events: Vec<(u64, A11yAction, Option<String>)>,
}

#[derive(Default)]
struct A11yDemoApp;

impl Application for A11yDemoApp {
    type State = DemoState;

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
        DemoState {
            slider_val: 20.0,
            ..DemoState::default()
        }
    }

    fn reduce(
        &mut self,
        state: &mut Self::State,
        event: AppEvent,
        ctx: &mut AppContext,
    ) -> EventOutcome {
        if let Some(DemoAction::RunPrimary) = event.action::<DemoAction>(ctx) {
            state.primary_clicks += 1;
            return EventOutcome::new(DirtyFlags::PAINT);
        }
        match event {
            AppEvent::Click { node, .. } if node == KEY_EXPANDER => {
                state.expander_open = !state.expander_open;
                EventOutcome::new(DirtyFlags::ALL)
            }
            AppEvent::A11y {
                target,
                action,
                value,
            } => {
                state.passthrough_events.push((target, action, value));
                EventOutcome::new(DirtyFlags::PAINT)
            }
            _ => EventOutcome::new(DirtyFlags::NONE),
        }
    }

    fn view(&mut self, state: &Self::State, ui: &mut ViewBuilder<'_>) {
        let main_desc = RawNodeDesc::container()
            .column()
            .width(Dim::px(600.0))
            .height(Dim::px(500.0))
            .gap(4.0);
        ui.landmark(
            KEY_LANDMARK_MAIN,
            Role::Main,
            "Main Workspace",
            main_desc,
            |ui| {
                ui.container_semantic(
                    KEY_SEMANTIC_CARD,
                    RawNodeDesc::container()
                        .width(Dim::px(200.0))
                        .height(Dim::px(40.0))
                        .flags(NodeFlags::INTERACTIVE | NodeFlags::FOCUSABLE),
                    SemanticIntent::new(Role::Button, "Annotated Card")
                        .with_focusable(true)
                        .with_actions(A11yActions::single(A11yAction::Click)),
                    |_card| {},
                );

                ui.container(
                    KEY_UNANNOTATED_CARD,
                    RawNodeDesc::container()
                        .width(Dim::px(200.0))
                        .height(Dim::px(40.0))
                        .flags(NodeFlags::INTERACTIVE | NodeFlags::FOCUSABLE),
                    |_card| {},
                );

                ui.button_action(
                    KEY_BUTTON_ACTION,
                    ButtonDesc::new(Rect::new(0.0, 0.0, 120.0, 28.0), "Run"),
                    DemoAction::RunPrimary,
                );
                ui.checkbox(
                    KEY_CHECKBOX,
                    CheckboxDesc::new(Rect::new(0.0, 0.0, 120.0, 28.0), "Enable"),
                );
                ui.switch_bound(
                    KEY_SWITCH,
                    SwitchDesc::new(Rect::new(0.0, 0.0, 120.0, 28.0), "Auto Sync")
                        .with_on(state.switch_on),
                    |s: &mut DemoState, on| s.switch_on = on,
                );
                ui.slider_bound(
                    KEY_SLIDER,
                    SliderDesc::new(
                        Rect::new(0.0, 0.0, 180.0, 28.0),
                        "Volume",
                        state.slider_val,
                        0.0,
                        100.0,
                    )
                    .with_step(5.0),
                    |s: &mut DemoState, v| s.slider_val = v,
                );
                ui.text_input_bound(
                    KEY_TEXT_INPUT,
                    TextInputDesc::new(Rect::new(0.0, 0.0, 180.0, 28.0)),
                    |s: &mut DemoState, text| s.text_val = text.to_owned(),
                );
                ui.number_input(
                    KEY_NUMBER_INPUT,
                    NumberInputDesc::new(Rect::new(0.0, 0.0, 140.0, 28.0), 0.0, 100.0)
                        .with_step(2.0),
                );
                ui.select_bound(
                    KEY_SELECT,
                    {
                        let mut desc = SelectDesc::new(
                            Rect::new(0.0, 0.0, 160.0, 28.0),
                            vec!["Alpha".into(), "Beta".into(), "Gamma".into()],
                        );
                        desc.initial_selection = Some(state.select_idx);
                        desc
                    },
                    |s: &mut DemoState, idx| s.select_idx = idx,
                );
                ui.settings_expander(
                    KEY_EXPANDER,
                    None,
                    "Advanced",
                    "Extra options",
                    state.expander_open,
                    |body| {
                        body.row(9901, "Inside expander", "", |_, _| {});
                    },
                );
                ui.container_semantic(
                    KEY_CUSTOM_NODE,
                    RawNodeDesc::container()
                        .width(Dim::px(120.0))
                        .height(Dim::px(30.0))
                        .flags(NodeFlags::INTERACTIVE),
                    SemanticIntent::new(Role::Button, "Custom Node"),
                    |_| {},
                );
                ui.container(
                    101999,
                    RawNodeDesc::container()
                        .width(Dim::px(300.0))
                        .height(Dim::px(100.0)),
                    |wrap| {
                        wrap.scroll_view(KEY_SCROLL_VIEW, ScrollViewConfig::vertical(), |sv| {
                            sv.container(
                                102001,
                                RawNodeDesc::container()
                                    .width(Dim::px(280.0))
                                    .height(Dim::px(320.0)),
                                |_| {},
                            );
                            sv.container_semantic(
                                KEY_SCROLL_ITEM_FAR,
                                RawNodeDesc::container()
                                    .width(Dim::px(280.0))
                                    .height(Dim::px(40.0)),
                                SemanticIntent::new(Role::ListItem, "Far Row"),
                                |_| {},
                            );
                        });
                    },
                );
            },
        );
    }
}

#[test]
fn container_semantic_and_landmark_populate_semantics_and_dpi_export_works() {
    let mut rt = AppRuntime::new(A11yDemoApp, Vec2::new(800.0, 600.0));
    rt.frame(1.0 / 60.0);

    let main_node = rt
        .semantics()
        .get(KEY_LANDMARK_MAIN)
        .expect("landmark must register A11yNode");
    assert_eq!(main_node.role, Role::Main);
    assert_eq!(main_node.label, "Main Workspace");

    let card_node = rt
        .semantics()
        .get(KEY_SEMANTIC_CARD)
        .expect("container_semantic must register A11yNode");
    assert_eq!(card_node.role, Role::Button);
    assert_eq!(card_node.label, "Annotated Card");
    assert!(card_node.focusable);
    assert!(card_node.actions.contains(A11yAction::Click));

    // 严禁为未标注的可交互容器伪造空壳节点。
    assert!(
        rt.semantics().get(KEY_UNANNOTATED_CARD).is_none(),
        "unannotated interactive container must not fabricate a shell A11yNode"
    );

    // 首次带 DPI 导出应生成完整树，回填窗口标题，且物理边界按 2.0x 换算。
    let u1 = rt
        .take_accessibility_update_for_window(2.0, "Demo Window", (800.0, 600.0))
        .expect("first export must emit full tree");
    assert!(u1.tree.is_some());
    let root_ak = u1
        .nodes
        .iter()
        .find(|(id, _)| id.0 == ROOT)
        .map(|(_, n)| n)
        .expect("root window node present");
    assert_eq!(root_ak.label(), Some("Demo Window"));

    // 下一帧无变化时增量导出应为 None。
    rt.frame(1.0 / 60.0);
    assert!(
        rt.take_accessibility_update_for_window(2.0, "Demo Window", (800.0, 600.0))
            .is_none(),
        "unchanged frame must not emit redundant accessibility update"
    );
}

#[test]
fn a11y_inbound_two_tier_routing_drives_managed_controls_and_passthrough() {
    let mut rt = AppRuntime::new(A11yDemoApp, Vec2::new(800.0, 600.0));
    rt.frame(1.0 / 60.0);

    // 1. Focus / Blur 仅经由 FocusManager 仲裁生效。
    let _ = rt.a11y(KEY_SEMANTIC_CARD, A11yAction::Focus, None);
    assert_eq!(rt.context().focused_raw(), Some(KEY_SEMANTIC_CARD));
    let _ = rt.a11y(KEY_SEMANTIC_CARD, A11yAction::Blur, None);
    assert_eq!(rt.context().focused_raw(), None);

    // 2. button_action / bind_action 自动派发点击动作，不重复触发 AppEvent::A11y。
    let prev_passthrough = rt.state().passthrough_events.len();
    let _ = rt.a11y(KEY_BUTTON_ACTION, A11yAction::Click, None);
    assert_eq!(rt.state().primary_clicks, 1);
    assert_eq!(rt.state().passthrough_events.len(), prev_passthrough);

    // 3. Checkbox / Switch 托管切换。
    let _ = rt.a11y(KEY_CHECKBOX, A11yAction::Click, None);
    assert_eq!(
        rt.widget_state
            .borrow()
            .get::<CheckState>(KEY_CHECKBOX)
            .copied(),
        Some(CheckState::Checked)
    );
    let _ = rt.a11y(KEY_SWITCH, A11yAction::Click, None);
    assert!(rt.state().switch_on);

    // 4. Slider SetValue / Increment / Decrement。
    let _ = rt.a11y(KEY_SLIDER, A11yAction::SetValue, Some("40".to_owned()));
    assert!((rt.state().slider_val - 40.0).abs() < 1e-3);
    let _ = rt.a11y(KEY_SLIDER, A11yAction::Increment, None);
    assert!((rt.state().slider_val - 45.0).abs() < 1e-3);
    let _ = rt.a11y(KEY_SLIDER, A11yAction::Decrement, None);
    assert!((rt.state().slider_val - 40.0).abs() < 1e-3);

    // 5. TextInput SetValue。
    let _ = rt.a11y(
        KEY_TEXT_INPUT,
        A11yAction::SetValue,
        Some("hello a11y".to_owned()),
    );
    assert_eq!(rt.state().text_val, "hello a11y");

    // 6. NumberInput SetValue / Increment / Decrement。
    let _ = rt.a11y(
        KEY_NUMBER_INPUT,
        A11yAction::SetValue,
        Some("10".to_owned()),
    );
    assert_eq!(
        rt.context().number_input_value(KEY_NUMBER_INPUT),
        Some(10.0)
    );
    let _ = rt.a11y(KEY_NUMBER_INPUT, A11yAction::Increment, None);
    assert_eq!(
        rt.context().number_input_value(KEY_NUMBER_INPUT),
        Some(12.0)
    );
    let _ = rt.a11y(KEY_NUMBER_INPUT, A11yAction::Decrement, None);
    assert_eq!(
        rt.context().number_input_value(KEY_NUMBER_INPUT),
        Some(10.0)
    );

    // 7. Select Expand / Collapse / SetValue。
    let _ = rt.a11y(KEY_SELECT, A11yAction::Expand, None);
    assert!(rt.context().select_is_open(KEY_SELECT));
    let _ = rt.a11y(KEY_SELECT, A11yAction::Collapse, None);
    assert!(!rt.context().select_is_open(KEY_SELECT));
    let _ = rt.a11y(KEY_SELECT, A11yAction::SetValue, Some("Gamma".to_owned()));
    assert_eq!(rt.state().select_idx, 2);

    // 8. SettingsExpander Expand / Collapse。
    let _ = rt.a11y(KEY_EXPANDER, A11yAction::Expand, None);
    assert!(rt.state().expander_open);
    rt.frame(1.0 / 60.0);
    let _ = rt.a11y(KEY_EXPANDER, A11yAction::Collapse, None);
    assert!(!rt.state().expander_open);

    // 9. ScrollIntoView 驱动最近祖先滚动容器。
    let _ = rt.a11y(KEY_SCROLL_ITEM_FAR, A11yAction::ScrollIntoView, None);
    rt.frame(1.0 / 60.0);
    let scroll_y = rt
        .widget_state
        .borrow()
        .get::<unbound_widgets::ScrollState>(KEY_SCROLL_VIEW)
        .map(|s| s.offset().y)
        .unwrap_or(0.0);
    assert!(
        scroll_y > 0.0,
        "ScrollIntoView must scroll ancestor ScrollView (got y={scroll_y})"
    );

    // 10. 未命中托管控件与 ShowContextMenu 透传为 AppEvent::A11y。
    let _ = rt.a11y(KEY_CUSTOM_NODE, A11yAction::ShowContextMenu, None);
    assert!(
        rt.state()
            .passthrough_events
            .iter()
            .any(|(k, a, _)| *k == KEY_CUSTOM_NODE && *a == A11yAction::ShowContextMenu)
    );
    let _ = rt.a11y(KEY_CUSTOM_NODE, A11yAction::Click, None);
    assert!(
        rt.state()
            .passthrough_events
            .iter()
            .any(|(k, a, _)| *k == KEY_CUSTOM_NODE && *a == A11yAction::Click)
    );
}

#[test]
fn devtools_inspector_flags_unannotated_interactive_container_and_standalone_devtools_emits_a11y() {
    let mut rt = AppRuntime::new(A11yDemoApp, Vec2::new(800.0, 600.0));
    rt.inspector_mut().set_enabled(true);
    rt.frame(1.0 / 60.0);

    // 选中未标注的可交互/可聚焦容器：DevTools 必须报 missing_a11y_reason，且不伪造 A11yNode。
    rt.devtools_state_mut().selected_key = Some(KEY_UNANNOTATED_CARD);
    rt.frame(1.0 / 60.0);
    let snap = rt
        .inspector
        .last_snapshot()
        .expect("DevTools snapshot must exist");
    let sel = snap.selected.as_ref().expect("selected detail must exist");
    assert_eq!(sel.key, KEY_UNANNOTATED_CARD);
    assert!(sel.a11y.is_none());
    assert_eq!(
        sel.missing_a11y_reason,
        Some(A11yGapKind::InteractiveAndFocusable)
    );
    assert!(
        snap.violations
            .iter()
            .any(|v| v.node_key == KEY_UNANNOTATED_CARD && v.rule == "a11y_missing_semantics"),
        "DevTools violations must include a11y_missing_semantics for unannotated interactive container"
    );

    // 已标注容器不应触发 a11y_missing_semantics。
    assert!(
        !snap
            .violations
            .iter()
            .any(|v| v.node_key == KEY_SEMANTIC_CARD && v.rule == "a11y_missing_semantics"),
        "annotated container_semantic must not trigger a11y_missing_semantics"
    );

    // 独立 DevTools 窗口渲染后应产出独立的增量语义更新。
    let mut text_engine = unbound_text::TextEngine::new();
    let mut glyph_cache = unbound_text::GlyphCache::new();
    let _ = rt.render_undocked_devtools_frame(
        Vec2::new(640.0, 480.0),
        1.5,
        &mut text_engine,
        &mut glyph_cache,
    );
    let dt_update = rt
        .take_devtools_accessibility_update(1.5, "DevTools - Demo", (640.0, 480.0))
        .expect("standalone DevTools window must emit accessibility TreeUpdate");
    assert!(dt_update.tree.is_some());
    assert!(
        dt_update.nodes.len() > 1,
        "standalone DevTools accessibility tree must include interactive controls"
    );
}

#[test]
fn interactive_canvas_draw_list_emits_default_a11y_and_respects_override() {
    const KEY_DEFAULT_CANVAS: u64 = 0xA11_0091;
    const KEY_CUSTOM_CANVAS: u64 = 0xA11_0092;

    struct CanvasA11yApp;
    impl Application for CanvasA11yApp {
        type State = ();
        fn init(&mut self, _: &mut AppContext) -> Self::State {}
        fn reduce(&mut self, _: &mut Self::State, _: AppEvent, _: &mut AppContext) -> EventOutcome {
            EventOutcome::new(DirtyFlags::NONE)
        }
        fn view(&mut self, _: &Self::State, view: &mut ViewBuilder<'_>) {
            let desc = RawNodeDesc::container()
                .width(Dim::px(240.0))
                .height(Dim::px(80.0))
                .flags(NodeFlags::INTERACTIVE);
            view.canvas_draw_list_with_layout(
                KEY_DEFAULT_CANVAS,
                desc,
                Some(Vec2::new(240.0, 80.0)),
                Vec::new(),
            );
            view.declare_semantics(
                KEY_CUSTOM_CANVAS,
                SemanticIntent::new(Role::Slider, "Audio waveform"),
            );
            view.canvas_draw_list_with_layout(
                KEY_CUSTOM_CANVAS,
                desc,
                Some(Vec2::new(240.0, 80.0)),
                Vec::new(),
            );
        }
    }

    let mut rt = AppRuntime::new(CanvasA11yApp, Vec2::new(800.0, 600.0));
    rt.frame(1.0 / 60.0);

    let default_node = rt
        .semantics()
        .get(KEY_DEFAULT_CANVAS)
        .expect("interactive CanvasDrawList must emit a default A11yNode");
    assert_eq!(default_node.role, Role::Region);
    assert_eq!(default_node.label, "Canvas");
    assert!(default_node.actions.contains(A11yAction::Click));

    let custom_node = rt
        .semantics()
        .get(KEY_CUSTOM_CANVAS)
        .expect("overridden CanvasDrawList must have A11yNode");
    assert_eq!(custom_node.role, Role::Slider);
    assert_eq!(custom_node.label, "Audio waveform");

    let gaps = crate::inspector::collect_a11y_gap_diagnostics(&rt.world, rt.semantics());
    assert!(
        gaps.is_empty(),
        "interactive CanvasDrawList must not trigger a11y_missing_semantics, got: {gaps:?}"
    );
}

#[test]
fn undocked_devtools_dock_close_and_reset_cycles_always_emit_full_root_tree() {
    use unbound_devtools::DevToolsDockSide;

    struct MinimalDevToolsApp;
    impl Application for MinimalDevToolsApp {
        type State = ();
        fn init(&mut self, _: &mut AppContext) -> Self::State {}
        fn reduce(&mut self, _: &mut Self::State, _: AppEvent, _: &mut AppContext) -> EventOutcome {
            EventOutcome::new(DirtyFlags::NONE)
        }
        fn view(&mut self, _: &Self::State, view: &mut ViewBuilder<'_>) {
            view.button(
                0xD001,
                ButtonDesc::new(Rect::new(0.0, 0.0, 120.0, 28.0), "Hello"),
            );
        }
    }

    // 校验每次独立 DevTools 窗口首帧导出均满足 accesskit_consumer::Tree::new 完整根树契约。
    fn assert_valid_initial_root_update(update: &accesskit::TreeUpdate, expected_title: &str) {
        let tree_info = update
            .tree
            .as_ref()
            .expect("first update after undocked lifecycle reset must carry tree: Some(...)");
        assert_eq!(tree_info.root, accesskit::NodeId(ROOT));
        assert!(
            update.nodes.len() > 1,
            "initial undocked DevTools tree must contain interactive controls, got {} nodes",
            update.nodes.len()
        );
        let root_node = update
            .nodes
            .iter()
            .find(|(id, _)| *id == accesskit::NodeId(ROOT))
            .map(|(_, node)| node)
            .expect("root node ROOT(1) must be present in initial TreeUpdate");
        assert_eq!(root_node.role(), Role::Window);
        assert_eq!(root_node.label(), Some(expected_title));
        assert!(
            update.nodes.iter().any(|(id, _)| *id == update.focus),
            "focus node {:?} must be present in initial TreeUpdate",
            update.focus
        );
        for child_id in root_node.children() {
            assert!(
                update.nodes.iter().any(|(id, _)| id == child_id),
                "child node {child_id:?} referenced by root must exist in initial TreeUpdate"
            );
        }
    }

    let viewport = Vec2::new(960.0, 640.0);
    let mut rt = AppRuntime::new(MinimalDevToolsApp, viewport);
    rt.inspector.set_enabled(true);
    rt.frame(1.0 / 60.0);

    let mut text_engine = unbound_text::TextEngine::new();
    let mut glyph_cache = unbound_text::GlyphCache::new();

    // 第 1 轮：停靠 → 独立窗口，首帧必须产出完整根树。
    rt.transition_devtools_dock_mode(DevToolsDockSide::Undocked, viewport);
    let _ = rt.render_undocked_devtools_frame(viewport, 1.0, &mut text_engine, &mut glyph_cache);
    let first = rt
        .take_devtools_accessibility_update(1.0, "DevTools - Cycle 1", (960.0, 640.0))
        .expect("cycle 1 must emit initial TreeUpdate");
    assert_valid_initial_root_update(&first, "DevTools - Cycle 1");

    // 同一窗口生命周期内的后续无变化帧应为增量态（None 或 tree: None）。
    let _ = rt.render_undocked_devtools_frame(viewport, 1.0, &mut text_engine, &mut glyph_cache);
    if let Some(incremental) =
        rt.take_devtools_accessibility_update(1.0, "DevTools - Cycle 1", (960.0, 640.0))
    {
        assert!(
            incremental.tree.is_none(),
            "subsequent frame in same undocked window must remain incremental"
        );
    }

    // 第 2 轮：独立 → 停靠 → 再次独立，新窗口首帧必须重新产出 tree: Some(...) 完整根树。
    rt.transition_devtools_dock_mode(DevToolsDockSide::Right, viewport);
    rt.transition_devtools_dock_mode(DevToolsDockSide::Undocked, viewport);
    let _ = rt.render_undocked_devtools_frame(viewport, 1.0, &mut text_engine, &mut glyph_cache);
    let second = rt
        .take_devtools_accessibility_update(1.0, "DevTools - Cycle 2", (960.0, 640.0))
        .expect("cycle 2 after dock round-trip must emit full initial TreeUpdate");
    assert_valid_initial_root_update(&second, "DevTools - Cycle 2");

    // 第 3 轮：关闭清理后重新打开独立窗口，首帧必须再次产出 tree: Some(...)。
    rt.cleanup_devtools_on_close();
    rt.inspector.set_enabled(true);
    rt.devtools_state_mut().dock = DevToolsDockSide::Undocked;
    let _ = rt.render_undocked_devtools_frame(viewport, 1.0, &mut text_engine, &mut glyph_cache);
    let third = rt
        .take_devtools_accessibility_update(1.0, "DevTools - Cycle 3", (960.0, 640.0))
        .expect("cycle 3 after close/reopen must emit full initial TreeUpdate");
    assert_valid_initial_root_update(&third, "DevTools - Cycle 3");

    // 第 4 轮：模拟多窗口/单窗口宿主关闭或跨宿主迁移时调用 reset_undocked_devtools_accessibility。
    rt.reset_undocked_devtools_accessibility();
    let _ = rt.render_undocked_devtools_frame(viewport, 1.0, &mut text_engine, &mut glyph_cache);
    let fourth = rt
        .take_devtools_accessibility_update(1.0, "DevTools - Cycle 4", (960.0, 640.0))
        .expect("cycle 4 after explicit reset must emit full initial TreeUpdate");
    assert_valid_initial_root_update(&fourth, "DevTools - Cycle 4");
}
