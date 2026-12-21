//! 悬浮亚克力浮层内 `ScrollView` 滚轮滚动与声明式 `search_box` 交互无头集成测试。

use unbound_abi::{Dim, Edges, NodeFlags, RawNodeDesc};
use unbound_app::{
    AppContext, AppEvent, AppRuntime, Application, DirtyFlags, EventOutcome, FlyoutDesc,
    FlyoutPadding, ScrollViewConfig, ViewBuilder,
};
use unbound_input::PointerButton;
use unbound_math::{Rect, Vec2};
use unbound_widgets::{SearchBoxDesc, SearchBoxMode};

const STAGE_KEY: u64 = 0x9130_0001;
const STAGE_SCROLL_KEY: u64 = 0x9130_0002;
const PANEL_KEY: u64 = 0x9130_0011;
const SEARCH_KEY: u64 = 0x9130_0012;
const LIST_BOX_KEY: u64 = 0x9130_0013;
const LIST_SCROLL_KEY: u64 = 0x9130_0014;
const ROW_KEY_BASE: u64 = 0x9130_0100;

#[derive(Default)]
struct OverlayPanelState {
    query: String,
    stage_clicks: usize,
}

struct OverlayPanelApp;

impl Application for OverlayPanelApp {
    type State = OverlayPanelState;

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
        OverlayPanelState::default()
    }

    fn reduce(
        &mut self,
        state: &mut Self::State,
        event: AppEvent,
        _ctx: &mut AppContext,
    ) -> EventOutcome {
        if let AppEvent::Click { node, .. } = event {
            if node == STAGE_KEY {
                state.stage_clicks += 1;
                return EventOutcome::new(DirtyFlags::PAINT);
            }
        }
        EventOutcome::new(DirtyFlags::NONE)
    }

    fn view(&mut self, _state: &Self::State, view: &mut ViewBuilder<'_>) {
        // 底层舞台：包含可点击背景与底层滚动区，用于验证悬浮面板不穿透。
        view.container(
            STAGE_KEY,
            RawNodeDesc::container()
                .column()
                .width(Dim::percent(100.0))
                .height(Dim::percent(100.0))
                .flags(NodeFlags::INTERACTIVE),
            |stage| {
                stage.container(
                    0x9130_0003,
                    RawNodeDesc::container()
                        .column()
                        .width(Dim::px(420.0))
                        .height(Dim::px(360.0)),
                    |wrap| {
                        wrap.scroll_view(STAGE_SCROLL_KEY, ScrollViewConfig::vertical(), |sc| {
                            sc.container(
                                0x9130_0004,
                                RawNodeDesc::container()
                                    .width(Dim::px(400.0))
                                    .height(Dim::px(1400.0)),
                                |_| {},
                            );
                        });
                    },
                );
            },
        );

        // 顶层浮层：统一 Flyout + search_box + ScrollView（纯文本列表项）。
        let panel_rect = Rect::new(40.0, 32.0, 320.0, 300.0);
        view.flyout_simple(
            PANEL_KEY,
            FlyoutDesc::floating(panel_rect.origin, panel_rect.width())
                .with_height(unbound_app::FlyoutExtent::fixed(panel_rect.height()))
                .with_lifecycle_anchor(Some(STAGE_KEY))
                .with_padding(FlyoutPadding::Comfortable)
                .with_gap(8.0),
            |col| {
                col.search_box(
                    SEARCH_KEY,
                    SearchBoxDesc::new(Rect::new(0.0, 0.0, 296.0, 32.0))
                        .with_placeholder("Filter items...")
                        .with_mode(SearchBoxMode::InlineFilter),
                );
                col.bind_text(SEARCH_KEY, |st: &mut OverlayPanelState, txt| {
                    st.query = txt.to_owned();
                });
                col.container(
                    LIST_BOX_KEY,
                    RawNodeDesc::container()
                        .column()
                        .width(Dim::px(296.0))
                        .height(Dim::px(200.0)),
                    |list_wrap| {
                        list_wrap.scroll_view(
                            LIST_SCROLL_KEY,
                            ScrollViewConfig::vertical(),
                            |sc| {
                                for idx in 0..24u64 {
                                    // 纯文本列表项（无独立交互热区），用于复现父容器背景热区遮挡滚轮的场景。
                                    sc.text_primary(
                                        ROW_KEY_BASE + idx,
                                        format!("Plain text item #{idx}"),
                                        13.0,
                                        400,
                                    );
                                }
                            },
                        );
                    },
                );
            },
        );
    }
}

#[test]
fn floating_acrylic_overlay_scroll_view_scrolls_over_plain_text_without_leaking_to_stage() {
    let mut rt = AppRuntime::new(OverlayPanelApp, Vec2::new(800.0, 600.0));
    rt.frame(0.0);

    let list_rect = rt
        .widget_rect(LIST_SCROLL_KEY)
        .expect("LIST_SCROLL_KEY viewport rect must exist");
    let list_center = Vec2::new(
        list_rect.origin.x + list_rect.width() * 0.5,
        list_rect.origin.y + list_rect.height() * 0.5,
    );

    // 1. 滚轮停留在浮层 ScrollView 内的纯文本条目上：浮层 ScrollView 必须成功向下滚动，
    //    且底层舞台的 ScrollView 不得被穿透滚动。
    assert_eq!(rt.context().scroll_offset(LIST_SCROLL_KEY), Vec2::ZERO);
    assert_eq!(rt.context().scroll_offset(STAGE_SCROLL_KEY), Vec2::ZERO);

    rt.wheel(list_center, Vec2::new(0.0, -3.0));
    rt.frame(0.016);

    assert!(
        rt.context().scroll_offset(LIST_SCROLL_KEY).y > 0.0,
        "ScrollView inside Flyout must scroll on wheel"
    );
    assert_eq!(
        rt.context().scroll_offset(STAGE_SCROLL_KEY),
        Vec2::ZERO,
        "wheel inside overlay ScrollView must not leak to underlying stage ScrollView"
    );

    // 2. 点击浮层亚克力面板内边距留白区：不得穿透触发底层舞台点击。
    let panel_rect = rt
        .widget_rect(PANEL_KEY)
        .expect("PANEL_KEY rect must exist");
    let panel_padding_pt = Vec2::new(panel_rect.origin.x + 6.0, panel_rect.origin.y + 20.0);
    rt.pointer_down(panel_padding_pt, PointerButton::Left);
    rt.pointer_up(panel_padding_pt, PointerButton::Left);
    rt.frame(0.016);
    assert_eq!(
        rt.state().stage_clicks,
        0,
        "floating acrylic panel barrier must block clicks from reaching underlying stage"
    );
}

#[test]
fn floating_acrylic_overlay_search_box_focuses_types_and_clears() {
    let mut rt = AppRuntime::new(OverlayPanelApp, Vec2::new(800.0, 600.0));
    rt.frame(0.0);

    let search_rect = rt
        .widget_rect(SEARCH_KEY)
        .expect("SEARCH_KEY rect must exist");
    let search_center = Vec2::new(
        search_rect.origin.x + search_rect.width() * 0.5,
        search_rect.origin.y + search_rect.height() * 0.5,
    );

    // 1. 点击搜索框应立即聚焦并进入可编辑态，避免宿主单键快捷键误触发。
    rt.pointer_down(search_center, PointerButton::Left);
    rt.pointer_up(search_center, PointerButton::Left);
    rt.frame(0.016);

    assert_eq!(rt.context().focused_raw(), Some(SEARCH_KEY));
    assert!(
        rt.context().is_text_input_active(),
        "focused declarative search_box must report is_text_input_active() == true"
    );

    // 2. 键盘输入更新搜索词，AppRuntime 与双向绑定均可读取最新值。
    rt.text("palette");
    rt.frame(0.016);

    assert_eq!(rt.search_box_value(SEARCH_KEY).as_deref(), Some("palette"));
    assert_eq!(rt.text_input_value(SEARCH_KEY).as_deref(), Some("palette"));
    assert_eq!(rt.state().query, "palette");

    // 3. 点击右侧一键清除按钮：立即清空搜索词并保持焦点在搜索框，后续输入无缝继续。
    let clear_rect = SearchBoxDesc::new(search_rect).clear_button_rect();
    let clear_center = Vec2::new(
        clear_rect.origin.x + clear_rect.width() * 0.5,
        clear_rect.origin.y + clear_rect.height() * 0.5,
    );
    rt.pointer_down(clear_center, PointerButton::Left);
    rt.pointer_up(clear_center, PointerButton::Left);
    rt.frame(0.016);

    assert_eq!(rt.search_box_value(SEARCH_KEY).as_deref(), Some(""));
    assert_eq!(rt.state().query, "");
    assert_eq!(rt.context().focused_raw(), Some(SEARCH_KEY));
    assert!(rt.context().is_text_input_active());

    // 4. 清空后继续输入，以及程序化写入均正常工作。
    rt.text("zoom");
    rt.frame(0.016);
    assert_eq!(rt.search_box_value(SEARCH_KEY).as_deref(), Some("zoom"));

    rt.set_search_box_value(SEARCH_KEY, "reset-query");
    assert_eq!(
        rt.search_box_value(SEARCH_KEY).as_deref(),
        Some("reset-query")
    );
}

#[test]
fn scroll_view_items_with_stop_pointer_bubble_still_scroll_parent_while_stop_wheel_bubble_blocks() {
    const ROOT_STAGE_KEY: u64 = 0x9131_0001;
    const DRAWER_KEY: u64 = 0x9131_0002;
    const LIST_SCROLL_KEY_LOCAL: u64 = 0x9131_0003;
    const ITEM_BASE: u64 = 0x9131_0100;
    const WHEEL_GUARD_KEY: u64 = 0x9131_0200;

    #[derive(Default)]
    struct DrawerScrollState {
        stage_wheels: usize,
        stage_clicks: usize,
        item_clicks: usize,
    }

    struct DrawerScrollApp;

    impl Application for DrawerScrollApp {
        type State = DrawerScrollState;

        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
            DrawerScrollState::default()
        }

        fn reduce(
            &mut self,
            state: &mut Self::State,
            event: AppEvent,
            _ctx: &mut AppContext,
        ) -> EventOutcome {
            match event {
                AppEvent::Wheel {
                    target: Some(node), ..
                } if node == ROOT_STAGE_KEY => {
                    state.stage_wheels += 1;
                }
                AppEvent::Click { node, .. } if node == ROOT_STAGE_KEY => {
                    state.stage_clicks += 1;
                }
                AppEvent::Click { node, .. } if (ITEM_BASE..ITEM_BASE + 32).contains(&node) => {
                    state.item_clicks += 1;
                }
                _ => {}
            }
            EventOutcome::new(DirtyFlags::NONE)
        }

        fn view(&mut self, _state: &Self::State, view: &mut ViewBuilder<'_>) {
            view.container(
                ROOT_STAGE_KEY,
                RawNodeDesc::container()
                    .size(800.0, 600.0)
                    .flags(NodeFlags::INTERACTIVE),
                |stage| {
                    // 悬浮抽屉：声明 stop_pointer_bubble + stop_wheel_bubble，内部含 ScrollView。
                    stage.container(
                        DRAWER_KEY,
                        RawNodeDesc::container()
                            .column()
                            .absolute()
                            .bounds(24.0, 24.0, 220.0, 260.0)
                            .fill_rgba([32, 32, 36, 240])
                            .stop_pointer_bubble()
                            .stop_wheel_bubble(),
                        |drawer| {
                            let mut sc_desc = RawNodeDesc::container()
                                .column()
                                .width(Dim::percent(100.0))
                                .height(Dim::px(200.0));
                            sc_desc.flex_shrink = 0.0;
                            drawer.scroll_view(
                                LIST_SCROLL_KEY_LOCAL,
                                ScrollViewConfig::vertical().layout(sc_desc),
                                |sc| {
                                    for idx in 0..20u64 {
                                        // 列表项自身声明 stop_pointer_bubble，验证不得阻断外层 ScrollView 滚轮。
                                        sc.container(
                                            ITEM_BASE + idx,
                                            RawNodeDesc::container()
                                                .width(Dim::px(200.0))
                                                .height(Dim::px(40.0))
                                                .fill_rgba([52, 52, 58, 255])
                                                .flags(NodeFlags::INTERACTIVE)
                                                .stop_pointer_bubble(),
                                            |_| {},
                                        );
                                    }
                                },
                            );
                            // 抽屉底部显式声明 stop_wheel_bubble 的子区：滚轮不得路由到抽屉或底层舞台。
                            drawer.container(
                                WHEEL_GUARD_KEY,
                                RawNodeDesc::container()
                                    .width(Dim::px(200.0))
                                    .height(Dim::px(50.0))
                                    .fill_rgba([44, 44, 50, 255])
                                    .flags(NodeFlags::INTERACTIVE)
                                    .stop_wheel_bubble(),
                                |_| {},
                            );
                        },
                    );
                },
            );
        }
    }

    let mut rt = AppRuntime::new(DrawerScrollApp, Vec2::new(800.0, 600.0));
    rt.frame(0.0);

    // 1. 悬停在带 stop_pointer_bubble 的列表项上滚轮：外层 ScrollView 必须真实滚动且不穿透底层舞台。
    let item_pt = Vec2::new(100.0, 80.0);
    let _ = rt.wheel(item_pt, Vec2::new(0.0, -3.0));
    rt.frame(0.016);

    let scroll_y = rt.context().scroll_offset(LIST_SCROLL_KEY_LOCAL).y;
    assert!(
        scroll_y > 1.0,
        "ScrollView must scroll when wheel hits a child with STOP_POINTER_BUBBLE, got y={scroll_y}"
    );
    assert_eq!(
        rt.state().stage_wheels,
        0,
        "wheel inside drawer must not leak to underlying stage"
    );

    // 2. 点击带 stop_pointer_bubble 的列表项：仍正常命中列表项，且不冒泡至底层舞台。
    let _ = rt.pointer_down(item_pt, PointerButton::Left);
    let _ = rt.pointer_up(item_pt, PointerButton::Left);
    rt.frame(0.016);
    assert_eq!(rt.state().item_clicks, 1);
    assert_eq!(rt.state().stage_clicks, 0);

    // 3. 在显式 stop_wheel_bubble 子区滚轮：不得穿透至底层舞台。
    let guard_pt = Vec2::new(100.0, 250.0);
    let _ = rt.wheel(guard_pt, Vec2::new(0.0, -3.0));
    rt.frame(0.016);
    assert_eq!(
        rt.state().stage_wheels,
        0,
        "STOP_WHEEL_BUBBLE must prevent wheel from leaking to underlying stage"
    );
}

#[test]
fn double_clicking_nested_checkbox_or_button_does_not_bubble_double_click_to_parent_card() {
    use unbound_widgets::{ButtonDesc, CheckboxDesc};

    const CARD_KEY: u64 = 0x9132_0001;
    const CHECKBOX_KEY: u64 = 0x9132_0002;
    const BUTTON_KEY: u64 = 0x9132_0003;

    #[derive(Default)]
    struct NestedControlState {
        card_double_clicks: usize,
        checkbox_clicks: usize,
        button_clicks: usize,
    }

    struct NestedControlApp;

    impl Application for NestedControlApp {
        type State = NestedControlState;

        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
            NestedControlState::default()
        }

        fn reduce(
            &mut self,
            state: &mut Self::State,
            event: AppEvent,
            _ctx: &mut AppContext,
        ) -> EventOutcome {
            match event {
                AppEvent::Click { node, .. } if node == CHECKBOX_KEY => {
                    state.checkbox_clicks += 1;
                    // 故意不返回 EventOutcome::stopping，验证框架层对复选框双击冒泡的默认隔离。
                }
                AppEvent::Click { node, .. } if node == BUTTON_KEY => {
                    state.button_clicks += 1;
                }
                AppEvent::DoubleClick { node, .. } if node == CARD_KEY => {
                    state.card_double_clicks += 1;
                }
                _ => {}
            }
            EventOutcome::new(DirtyFlags::NONE)
        }

        fn view(&mut self, _state: &Self::State, view: &mut ViewBuilder<'_>) {
            view.container(
                CARD_KEY,
                RawNodeDesc::container()
                    .row()
                    .absolute()
                    .bounds(20.0, 20.0, 240.0, 120.0)
                    .padding(Edges::all(12.0))
                    .gap(16.0)
                    .fill_rgba([38, 38, 42, 255])
                    .flags(NodeFlags::INTERACTIVE),
                |card| {
                    card.checkbox(
                        CHECKBOX_KEY,
                        CheckboxDesc::new(Rect::new(0.0, 0.0, 24.0, 24.0), ""),
                    );
                    card.button(BUTTON_KEY, ButtonDesc::label("Action"));
                },
            );
        }
    }

    let mut rt = AppRuntime::new(NestedControlApp, Vec2::new(600.0, 400.0));
    rt.frame(0.0);

    // 1. 双击卡片内的 Checkbox：复选框收到两次点击，但父卡片绝不得收到 DoubleClick。
    let cb_rect = rt
        .widget_rect(CHECKBOX_KEY)
        .expect("CHECKBOX_KEY rect must exist");
    let cb_center = cb_rect.center();
    let _ = rt.pointer_down(cb_center, PointerButton::Left);
    let _ = rt.pointer_up(cb_center, PointerButton::Left);
    rt.frame(0.05);
    let _ = rt.pointer_down(cb_center, PointerButton::Left);
    let _ = rt.pointer_up(cb_center, PointerButton::Left);
    rt.frame(0.016);

    assert_eq!(rt.state().checkbox_clicks, 2);
    assert_eq!(
        rt.state().card_double_clicks,
        0,
        "double-clicking nested Checkbox must not bubble DoubleClick to parent card"
    );

    // 2. 双击卡片内的 Button：同样绝不得向父卡片冒泡 DoubleClick。
    let btn_rect = rt
        .widget_rect(BUTTON_KEY)
        .expect("BUTTON_KEY rect must exist");
    let btn_center = btn_rect.center();
    let _ = rt.pointer_down(btn_center, PointerButton::Left);
    let _ = rt.pointer_up(btn_center, PointerButton::Left);
    rt.frame(0.05);
    let _ = rt.pointer_down(btn_center, PointerButton::Left);
    let _ = rt.pointer_up(btn_center, PointerButton::Left);
    rt.frame(0.016);

    assert_eq!(rt.state().button_clicks, 2);
    assert_eq!(
        rt.state().card_double_clicks,
        0,
        "double-clicking nested Button must not bubble DoubleClick to parent card"
    );

    // 3. 直接双击卡片空白表面：父卡片仍正常收到 DoubleClick。
    let card_blank = Vec2::new(220.0, 110.0);
    let _ = rt.pointer_down(card_blank, PointerButton::Left);
    let _ = rt.pointer_up(card_blank, PointerButton::Left);
    rt.frame(0.05);
    let _ = rt.pointer_down(card_blank, PointerButton::Left);
    let _ = rt.pointer_up(card_blank, PointerButton::Left);
    rt.frame(0.016);

    assert_eq!(
        rt.state().card_double_clicks,
        1,
        "double-clicking card body itself must still trigger card DoubleClick"
    );
}
