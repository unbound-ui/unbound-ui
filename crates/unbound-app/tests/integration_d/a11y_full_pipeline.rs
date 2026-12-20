//! 无障碍全链路集成验收测试（帧级增量 Diff、DPI 出口换算、托管控件两级回流与 DevTools 缺口诊断）。

use accesskit::Toggled;
use unbound_app::prelude::*;
use unbound_devtools::A11yGapKind;
use unbound_math::{Rect, Vec2};
use unbound_widgets::{
    ButtonDesc, CheckboxDesc, NumberInputDesc, SelectDesc, SliderDesc, SwitchDesc, TextInputDesc,
};

const KEY_LANDMARK_MAIN: u64 = 81_001;
const KEY_SEMANTIC_CARD: u64 = 81_002;
const KEY_UNANNOTATED_CARD: u64 = 81_003;
const KEY_BUTTON_ACTION: u64 = 81_010;
const KEY_CHECKBOX: u64 = 81_011;
const KEY_SWITCH: u64 = 81_012;
const KEY_SLIDER: u64 = 81_013;
const KEY_TEXT_INPUT: u64 = 81_014;
const KEY_NUMBER_INPUT: u64 = 81_015;
const KEY_SELECT: u64 = 81_016;
const KEY_EXPANDER: u64 = 81_017;
const KEY_CUSTOM_NODE: u64 = 81_018;
const KEY_SCROLL_WRAP: u64 = 81_019;
const KEY_SCROLL_VIEW: u64 = 81_020;
const KEY_SCROLL_SPACER: u64 = 81_021;
const KEY_SCROLL_ITEM_FAR: u64 = 81_022;
const KEY_EXPANDER_CHILD: u64 = 81_023;

#[derive(Clone, Debug, PartialEq, Eq)]
enum PipelineAction {
    TriggerPrimary,
}

#[derive(Default)]
struct PipelineState {
    switch_on: bool,
    slider_val: f32,
    text_val: String,
    select_idx: usize,
    expander_open: bool,
    primary_clicks: u32,
    passthrough_events: Vec<(u64, A11yAction, Option<String>)>,
}

#[derive(Default)]
struct A11yPipelineApp;

impl Application for A11yPipelineApp {
    type State = PipelineState;

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
        PipelineState {
            slider_val: 20.0,
            ..PipelineState::default()
        }
    }

    fn reduce(
        &mut self,
        state: &mut Self::State,
        event: AppEvent,
        ctx: &mut AppContext,
    ) -> EventOutcome {
        if let Some(PipelineAction::TriggerPrimary) = event.action::<PipelineAction>(ctx) {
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
            .width(Dim::px(640.0))
            .height(Dim::px(540.0))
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

                // 刻意不声明无障碍语义的可交互容器，用于验证防空壳红线与 DevTools 缺口诊断。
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
                    PipelineAction::TriggerPrimary,
                );
                ui.checkbox(
                    KEY_CHECKBOX,
                    CheckboxDesc::new(Rect::new(0.0, 0.0, 120.0, 28.0), "Enable"),
                );
                ui.switch_bound(
                    KEY_SWITCH,
                    SwitchDesc::new(Rect::new(0.0, 0.0, 120.0, 28.0), "Auto Sync")
                        .with_on(state.switch_on),
                    |s: &mut PipelineState, on| s.switch_on = on,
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
                    |s: &mut PipelineState, v| s.slider_val = v,
                );
                ui.text_input_bound(
                    KEY_TEXT_INPUT,
                    TextInputDesc::new(Rect::new(0.0, 0.0, 180.0, 28.0)),
                    |s: &mut PipelineState, text| s.text_val = text.to_owned(),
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
                    |s: &mut PipelineState, idx| s.select_idx = idx,
                );
                ui.settings_expander(
                    KEY_EXPANDER,
                    None,
                    "Advanced",
                    "Extra options",
                    state.expander_open,
                    |body| {
                        body.row(KEY_EXPANDER_CHILD, "Inside expander", "", |_, _| {});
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
                    KEY_SCROLL_WRAP,
                    RawNodeDesc::container()
                        .width(Dim::px(300.0))
                        .height(Dim::px(100.0)),
                    |wrap| {
                        wrap.scroll_view(KEY_SCROLL_VIEW, ScrollViewConfig::vertical(), |sv| {
                            sv.container(
                                KEY_SCROLL_SPACER,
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
fn frame_incremental_diff_and_dpi_export_preserve_root_metadata() {
    let mut rt = AppRuntime::new(A11yPipelineApp, Vec2::new(800.0, 600.0));
    rt.frame(1.0 / 60.0);

    // 声明式 landmark 与 container_semantic 正确进入唯一 Semantics 树。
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

    // 严禁为未标注的可交互容器伪造空壳 A11yNode。
    assert!(
        rt.semantics().get(KEY_UNANNOTATED_CARD).is_none(),
        "unannotated interactive container must not fabricate a shell A11yNode"
    );

    // 首次带 2.0x DPI 导出必须产出完整树，回填窗口标题与物理像素窗口边界。
    let first = rt
        .take_accessibility_update_for_window(2.0, "A11y Integration Window", (800.0, 600.0))
        .expect("first export must emit full tree");
    assert!(first.tree.is_some());
    let root_node = first
        .nodes
        .iter()
        .find(|(id, _)| id.0 == ROOT)
        .map(|(_, node)| node)
        .expect("root window node must be present");
    assert_eq!(root_node.label(), Some("A11y Integration Window"));
    let root_bounds = root_node.bounds().expect("root window bounds must be set");
    assert!((root_bounds.x1 - 1600.0).abs() < 1e-3);
    assert!((root_bounds.y1 - 1200.0).abs() < 1e-3);

    // 无状态变化的下一帧必须保持帧级增量 Diff 零冗余更新。
    rt.frame(1.0 / 60.0);
    assert!(
        rt.take_accessibility_update_for_window(2.0, "A11y Integration Window", (800.0, 600.0))
            .is_none(),
        "unchanged frame must not emit redundant TreeUpdate"
    );

    // 状态变化后应仅下发增量更新（tree 为 None）。
    let _ = rt.a11y(KEY_SWITCH, A11yAction::Click, None);
    rt.frame(1.0 / 60.0);
    let delta = rt
        .take_accessibility_update_for_window(2.0, "A11y Integration Window", (800.0, 600.0))
        .expect("mutated switch state must emit incremental update");
    assert!(
        delta.tree.is_none(),
        "subsequent update must be incremental without rebuilding full Tree"
    );
}

#[test]
fn inbound_two_tier_routing_drives_managed_controls_and_passthrough() {
    let mut rt = AppRuntime::new(A11yPipelineApp, Vec2::new(800.0, 600.0));
    rt.frame(1.0 / 60.0);

    // 1. Focus / Blur 严守 ADR-0087，经由 FocusManager 单一真相源仲裁。
    let _ = rt.a11y(KEY_SEMANTIC_CARD, A11yAction::Focus, None);
    assert_eq!(rt.context().focused_raw(), Some(KEY_SEMANTIC_CARD));
    let _ = rt.a11y(KEY_SEMANTIC_CARD, A11yAction::Blur, None);
    assert_eq!(rt.context().focused_raw(), None);

    // 2. button_action 自动派发动作且不重复透传 AppEvent::A11y。
    let prev_passthrough = rt.state().passthrough_events.len();
    let _ = rt.a11y(KEY_BUTTON_ACTION, A11yAction::Click, None);
    assert_eq!(rt.state().primary_clicks, 1);
    assert_eq!(rt.state().passthrough_events.len(), prev_passthrough);

    // 3. Checkbox 托管点击并同步 toggled 语义状态；Switch 托管切换。
    let _ = rt.a11y(KEY_CHECKBOX, A11yAction::Click, None);
    rt.frame(1.0 / 60.0);
    assert_eq!(
        rt.semantics().get(KEY_CHECKBOX).and_then(|n| n.toggled),
        Some(Toggled::True),
        "managed checkbox Click must update toggled state to True"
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

    // 9. ScrollIntoView 驱动最近祖先 ScrollView。
    let _ = rt.a11y(KEY_SCROLL_ITEM_FAR, A11yAction::ScrollIntoView, None);
    rt.frame(1.0 / 60.0);
    let scroll_y = rt.context().scroll_offset(KEY_SCROLL_VIEW).y;
    assert!(
        scroll_y > 0.0,
        "ScrollIntoView must scroll nearest ancestor ScrollView (got y={scroll_y})"
    );

    // 10. ShowContextMenu 与自定义节点动作透传为 AppEvent::A11y。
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
fn devtools_diagnostics_flag_missing_semantics_and_standalone_devtools_emits_a11y() {
    let mut rt = AppRuntime::new(A11yPipelineApp, Vec2::new(800.0, 600.0));
    rt.inspector_mut().set_enabled(true);
    rt.frame(1.0 / 60.0);

    // 选中未标注的可交互/可聚焦容器：必须报告 missing_a11y_reason 且不伪造节点。
    rt.devtools_state_mut().selected_key = Some(KEY_UNANNOTATED_CARD);
    rt.frame(1.0 / 60.0);

    let snap = rt
        .inspector()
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
        "DevTools violations must flag unannotated interactive container"
    );
    assert!(
        !snap
            .violations
            .iter()
            .any(|v| v.node_key == KEY_SEMANTIC_CARD && v.rule == "a11y_missing_semantics"),
        "annotated container_semantic must not trigger a11y_missing_semantics"
    );

    // 独立 DevTools 窗口渲染后必须产出独立的无障碍语义树更新。
    let mut text_engine = unbound_text::TextEngine::new();
    let mut glyph_cache = unbound_text::GlyphCache::new();
    let _ = rt.render_undocked_devtools_frame(
        Vec2::new(640.0, 480.0),
        1.5,
        &mut text_engine,
        &mut glyph_cache,
    );
    let dt_update = rt
        .take_devtools_accessibility_update(1.5, "DevTools - Full Pipeline", (640.0, 480.0))
        .expect("standalone DevTools window must emit accessibility TreeUpdate");
    assert!(dt_update.tree.is_some());
    assert!(
        dt_update.nodes.len() > 1,
        "standalone DevTools accessibility tree must include interactive controls"
    );
}
