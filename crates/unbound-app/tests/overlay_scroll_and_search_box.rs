//! 悬浮亚克力浮层内 `ScrollView` 滚轮滚动与声明式 `search_box` 交互无头集成测试。

use unbound_abi::{Dim, Edges, NodeFlags, RawNodeDesc};
use unbound_app::{
    AppContext, AppEvent, AppRuntime, Application, DirtyFlags, EventOutcome, ViewBuilder,
};
use unbound_input::PointerButton;
use unbound_math::{Rect, Vec2};
use unbound_theme::AcrylicPreset;
use unbound_widgets::{OverlayEntry, SearchBoxDesc, SearchBoxMode};

const STAGE_KEY: u64 = 0x9130_0001;
const STAGE_SCROLL_KEY: u64 = 0x9130_0002;
const OVERLAY_KEY: u64 = 0x9130_0010;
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
                        wrap.scroll_view(STAGE_SCROLL_KEY, true, |sc| {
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

        // 顶层浮层：overlay_layer + floating_acrylic_column + search_box + ScrollView（纯文本列表项）。
        let panel_rect = Rect::new(40.0, 32.0, 320.0, 300.0);
        let entry = OverlayEntry::popover(OVERLAY_KEY, STAGE_KEY, panel_rect);
        view.overlay_layer(OVERLAY_KEY, entry, |host| {
            host.floating_acrylic_column(
                PANEL_KEY,
                Rect::new(0.0, 0.0, panel_rect.width(), panel_rect.height()),
                Edges::all(12.0),
                8.0,
                AcrylicPreset::Transient,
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
                            list_wrap.scroll_view(LIST_SCROLL_KEY, true, |sc| {
                                for idx in 0..24u64 {
                                    // 纯文本列表项（无独立交互热区），用于复现父容器背景热区遮挡滚轮的场景。
                                    sc.text_primary(
                                        ROW_KEY_BASE + idx,
                                        format!("Plain text item #{idx}"),
                                        13.0,
                                        400,
                                    );
                                }
                            });
                        },
                    );
                },
            );
        });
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
        "ScrollView inside overlay_layer + floating_acrylic_column must scroll on wheel"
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

    assert_eq!(rt.context().focused, Some(SEARCH_KEY));
    assert!(
        rt.is_focused_text_editable(),
        "focused declarative search_box must report is_focused_text_editable() == true"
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
    assert_eq!(rt.context().focused, Some(SEARCH_KEY));
    assert!(rt.is_focused_text_editable());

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
