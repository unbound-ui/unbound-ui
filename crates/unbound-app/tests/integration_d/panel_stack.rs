//! L2 无头集成测试：`ViewBuilder::panel_stack` 托管面板栈容器全链路验收（ADR-0141 / #2095）。
//!
//! 覆盖验收范围：
//! 1. `WidgetReduceCtx.modifiers` 修饰键注入与 `Alt + LeftClick` Solo / 严格反转；
//! 2. 标题栏物理分槽零穿透（右侧 `header_trailing` 按钮不触发折叠/拖拽）与整行右键上下文菜单
//!    （内置动作自动吸收、`Single-Expand Mode` `keep_open` 保活开关、宿主扩展项回调与转发）；
//! 3. 混合高度布局（`Intrinsic` + `Flex` 加权瓜分、高度不足外层滚动兜底、折叠进度 `< 0.01` 跳过构建 `body`）；
//! 4. 拖拽重排顶层浮层（`OverlayManager` `LayerTier::TopMost` 插入指示线 + 幽灵条）、`24dp` 边缘自动滚动、
//!    `Esc` 零脏标取消与 3 条严格隔离边界（仅标题栏主热区起手、外拖活跃禁启并零脏标取消、`Dragging` 独占捕获）；
//! 5. `PersistedUiStateSnapshot::panel_stacks` 强类型持久化往返、`schema_version = 1` 向后兼容与零脏标水合。

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use unbound_app::prelude::*;
use unbound_app::{
    ActiveDragKind, AppContext, AppEvent, AppKey, AppRuntime, Application, DirtyFlags,
    EventOutcome, Modifiers, PersistedUiStateSnapshot, ViewBuilder, panel_stack_body_slot_key,
    panel_stack_context_menu_key, panel_stack_ghost_overlay_key, panel_stack_header_main_key,
    panel_stack_header_row_key, panel_stack_header_trailing_key, panel_stack_insertion_line_key,
    panel_stack_item_key, panel_stack_scroll_key,
};
use unbound_input::PointerButton;
use unbound_widgets::{
    ButtonDesc, MenuItem, MenuItemId, PANEL_STACK_MENU_COLLAPSE_ALL, PANEL_STACK_MENU_EXCLUSIVE,
    PANEL_STACK_MENU_EXPAND_ALL, PANEL_STACK_MENU_RESET_ORDER, PanelSizing, PanelStackDensity,
    PanelStackItem, PanelStackVariant, PersistKey, ScrollPersistence,
};

const STACK_KEY: u64 = 77_000;
const TRAILING_BTN_KEY: u64 = 77_100;
const BODY_BTN_A_KEY: u64 = 77_201;
const BODY_BTN_B_KEY: u64 = 77_202;
const HOST_MENU_ITEM_ID: &str = "host.export_panel";

#[derive(Default)]
struct TestState {
    trailing_clicks: usize,
    body_a_clicks: usize,
    body_b_clicks: usize,
    body_hovered_during_events: Vec<u64>,
    host_menu_callbacks: Arc<std::sync::Mutex<Vec<(String, String)>>>,
    body_a_builds: Arc<AtomicUsize>,
    body_b_builds: Arc<AtomicUsize>,
    body_c_builds: Arc<AtomicUsize>,
}

struct PanelStackTestApp {
    scope: UiStateScope,
    variant: PanelStackVariant,
    show_dividers: bool,
    sizing_mode: SizingMode,
    allow_reorder: bool,
}

#[derive(Copy, Clone)]
enum SizingMode {
    Hybrid,
    OverflowFlex,
}

impl PanelStackTestApp {
    fn new(scope: UiStateScope) -> Self {
        Self {
            scope,
            variant: PanelStackVariant::Sidebar,
            show_dividers: true,
            sizing_mode: SizingMode::Hybrid,
            allow_reorder: true,
        }
    }

    fn with_sizing_mode(mut self, mode: SizingMode) -> Self {
        self.sizing_mode = mode;
        self
    }

    fn with_variant(mut self, variant: PanelStackVariant) -> Self {
        self.variant = variant;
        self
    }

    fn with_dividers(mut self, show_dividers: bool) -> Self {
        self.show_dividers = show_dividers;
        self
    }

    fn with_allow_reorder(mut self, allow_reorder: bool) -> Self {
        self.allow_reorder = allow_reorder;
        self
    }
}

impl Application for PanelStackTestApp {
    type State = TestState;

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
        TestState::default()
    }

    fn reduce(
        &mut self,
        state: &mut Self::State,
        event: AppEvent,
        _ctx: &mut AppContext,
    ) -> EventOutcome {
        match event {
            AppEvent::Click { node, .. } => {
                if node == TRAILING_BTN_KEY {
                    state.trailing_clicks += 1;
                    return EventOutcome::stopping(DirtyFlags::PAINT);
                }
                if node == BODY_BTN_A_KEY {
                    state.body_a_clicks += 1;
                    return EventOutcome::stopping(DirtyFlags::PAINT);
                }
                if node == BODY_BTN_B_KEY {
                    state.body_b_clicks += 1;
                    return EventOutcome::stopping(DirtyFlags::PAINT);
                }
                EventOutcome::new(DirtyFlags::NONE)
            }
            AppEvent::PointerMove {
                hovered: Some(node),
                ..
            } => {
                if node == BODY_BTN_A_KEY || node == BODY_BTN_B_KEY {
                    state.body_hovered_during_events.push(node);
                }
                EventOutcome::new(DirtyFlags::NONE)
            }
            _ => EventOutcome::new(DirtyFlags::NONE),
        }
    }

    fn view(&mut self, state: &Self::State, ui: &mut ViewBuilder<'_>) {
        let cb_log = Arc::clone(&state.host_menu_callbacks);
        let config = PanelStackConfig::new(
            self.scope.clone(),
            ScrollPersistence::Persist(PersistKey::new("test.panel_stack.scroll")),
        )
        .with_variant(self.variant)
        .with_dividers(self.show_dividers)
        .with_density(PanelStackDensity::Balanced)
        .with_allow_reorder(self.allow_reorder)
        .with_on_context_menu_items(|_ctx| {
            vec![MenuItem::action("Export Panel").with_id(MenuItemId::new(HOST_MENU_ITEM_ID))]
        })
        .with_on_context_menu_action(move |panel_id, item_id| {
            if let Ok(mut guard) = cb_log.lock() {
                guard.push((panel_id.to_owned(), item_id.to_owned()));
            }
        });

        let a_builds = Arc::clone(&state.body_a_builds);
        let b_builds = Arc::clone(&state.body_b_builds);
        let c_builds = Arc::clone(&state.body_c_builds);

        let (sizing_a, sizing_b, sizing_c) = match self.sizing_mode {
            SizingMode::Hybrid => (
                PanelSizing::intrinsic(),
                PanelSizing::flex_weighted(1.0, 80.0),
                PanelSizing::flex_weighted(2.0, 80.0),
            ),
            SizingMode::OverflowFlex => (
                PanelSizing::intrinsic_clamped(Some(120.0), None),
                PanelSizing::flex_weighted(1.0, 180.0),
                PanelSizing::flex_weighted(1.0, 180.0),
            ),
        };

        let mut root_desc = RawNodeDesc::container()
            .column()
            .width(Dim::percent(100.0))
            .height(Dim::percent(100.0));
        root_desc.flex_shrink = 0.0;

        ui.container(10, root_desc, |root| {
            root.panel_stack(STACK_KEY, config, |stack| {
                stack.panel_with_trailing(
                    PanelStackItem::new("alpha", "Alpha")
                        .with_sizing(sizing_a)
                        .with_default_expanded(true),
                    |trailing| {
                        trailing.add_with_layout(
                            TRAILING_BTN_KEY,
                            RawNodeDesc::container()
                                .width(Dim::px(28.0))
                                .height(Dim::px(24.0)),
                            ButtonDesc::new(Rect::ZERO, "+"),
                        );
                    },
                    move |body| {
                        a_builds.fetch_add(1, Ordering::SeqCst);
                        body.add_with_layout(
                            BODY_BTN_A_KEY,
                            RawNodeDesc::container()
                                .width(Dim::percent(100.0))
                                .height(Dim::px(100.0)),
                            ButtonDesc::new(Rect::ZERO, "Alpha Body"),
                        );
                    },
                );

                stack.panel(
                    PanelStackItem::new("beta", "Beta")
                        .with_sizing(sizing_b)
                        .with_default_expanded(true),
                    move |body| {
                        b_builds.fetch_add(1, Ordering::SeqCst);
                        body.add_with_layout(
                            BODY_BTN_B_KEY,
                            RawNodeDesc::container()
                                .width(Dim::percent(100.0))
                                .height(Dim::px(80.0)),
                            ButtonDesc::new(Rect::ZERO, "Beta Body"),
                        );
                    },
                );

                stack.panel(
                    PanelStackItem::new("gamma", "Gamma")
                        .with_sizing(sizing_c)
                        .with_default_expanded(true),
                    move |body| {
                        c_builds.fetch_add(1, Ordering::SeqCst);
                        body.container(
                            77_203,
                            RawNodeDesc::container()
                                .width(Dim::percent(100.0))
                                .height(Dim::px(80.0)),
                            |_| {},
                        );
                    },
                );
            });
        });
    }
}

fn new_runtime(app: PanelStackTestApp, size: Vec2) -> AppRuntime<PanelStackTestApp> {
    let mut rt = AppRuntime::new(app, size);
    rt.set_motion_policy(MotionPolicy::reduced());
    rt.resize(size);
    let _ = rt.frame(0.016);
    let _ = rt.frame(0.016);
    rt
}

fn rect_center(r: Rect) -> Vec2 {
    Vec2::new(r.origin.x + r.width() * 0.5, r.origin.y + r.height() * 0.5)
}

fn click_at<A: Application>(rt: &mut AppRuntime<A>, pos: Vec2, button: PointerButton) {
    let _ = rt.pointer_move(pos);
    let _ = rt.pointer_down(pos, button);
    let _ = rt.pointer_up(pos, button);
    let _ = rt.frame(0.016);
    let _ = rt.frame(0.016);
}

#[test]
fn header_split_zero_bleed_through_and_alt_click_solo_invert() {
    let mut rt = new_runtime(
        PanelStackTestApp::new(UiStateScope::Persistent(PersistKey::new(
            "test.stack.split",
        ))),
        Vec2::new(320.0, 600.0),
    );

    // 1. 点击右侧 header_trailing 按钮：触发按钮点击，绝不穿透折叠 Alpha 面板。
    let trailing_rect = rt
        .widget_rect(TRAILING_BTN_KEY)
        .expect("trailing button should be laid out");
    click_at(&mut rt, rect_center(trailing_rect), PointerButton::Left);
    assert_eq!(rt.state().trailing_clicks, 1);
    assert!(
        rt.widget_rect(panel_stack_body_slot_key(STACK_KEY, "alpha"))
            .is_some(),
        "clicking header_trailing must not collapse panel alpha"
    );

    // 2. 左键点击左侧主热区：折叠 Alpha，跳过构建 Alpha body 闭包（进度 < 0.01）。
    let alpha_header = rt
        .widget_rect(panel_stack_header_main_key(STACK_KEY, "alpha"))
        .expect("alpha header should be laid out");
    click_at(&mut rt, rect_center(alpha_header), PointerButton::Left);
    assert!(
        rt.widget_rect(panel_stack_body_slot_key(STACK_KEY, "alpha"))
            .is_none(),
        "collapsed panel body slot must be skipped"
    );
    let builds_before = rt.state().body_a_builds.load(Ordering::SeqCst);
    let _ = rt.frame(0.016);
    assert_eq!(
        rt.state().body_a_builds.load(Ordering::SeqCst),
        builds_before,
        "collapsed panel body closure must not be invoked when progress < 0.01"
    );

    // 3. Alt + LeftClick（验证 Modifiers 注入 WidgetReduceCtx 与 Solo / 严格反转）：
    //    当前 beta、gamma 展开，alpha 折叠 -> Alt+Click beta 使其 Solo（仅 beta 展开）。
    let beta_header = rt
        .widget_rect(panel_stack_header_main_key(STACK_KEY, "beta"))
        .expect("beta header should be laid out");
    let _ = rt.notify_modifiers_changed(Modifiers {
        alt: true,
        ..Modifiers::default()
    });
    click_at(&mut rt, rect_center(beta_header), PointerButton::Left);
    assert!(
        rt.widget_rect(panel_stack_body_slot_key(STACK_KEY, "beta"))
            .is_some(),
        "beta should remain expanded in solo mode"
    );
    assert!(
        rt.widget_rect(panel_stack_body_slot_key(STACK_KEY, "gamma"))
            .is_none(),
        "gamma should collapse when beta is soloed via Alt+Click"
    );
    assert!(
        rt.widget_rect(panel_stack_body_slot_key(STACK_KEY, "alpha"))
            .is_none(),
        "alpha should remain collapsed"
    );

    // 再次 Alt+Click 已 Solo 的 beta -> 严格反转：beta 折叠，alpha 与 gamma 展开。
    let beta_header_after = rt
        .widget_rect(panel_stack_header_main_key(STACK_KEY, "beta"))
        .expect("beta header should be laid out");
    click_at(&mut rt, rect_center(beta_header_after), PointerButton::Left);
    assert!(
        rt.widget_rect(panel_stack_body_slot_key(STACK_KEY, "beta"))
            .is_none(),
        "beta should collapse on strict invert"
    );
    assert!(
        rt.widget_rect(panel_stack_body_slot_key(STACK_KEY, "alpha"))
            .is_some(),
        "alpha should expand on strict invert"
    );
    assert!(
        rt.widget_rect(panel_stack_body_slot_key(STACK_KEY, "gamma"))
            .is_some(),
        "gamma should expand on strict invert"
    );
    let _ = rt.notify_modifiers_changed(Modifiers::default());
}

#[test]
fn right_click_context_menu_routes_builtin_keep_open_and_host_items() {
    let mut rt = new_runtime(
        PanelStackTestApp::new(UiStateScope::Persistent(PersistKey::new("test.stack.menu"))),
        Vec2::new(320.0, 600.0),
    );

    // 右键点击右侧未消费右键的 trailing 按钮，也能呼出整行标题栏的右键菜单。
    let trailing_rect = rt
        .widget_rect(TRAILING_BTN_KEY)
        .expect("trailing button rect");
    click_at(&mut rt, rect_center(trailing_rect), PointerButton::Right);
    assert!(
        rt.has_active_context_menu(),
        "right-clicking unconsumed trailing button should open panel stack context menu"
    );

    // 通过 ContextMenuAction 触发内置 Collapse All（菜单自动吸收并关闭）。
    let menu_key = panel_stack_context_menu_key(STACK_KEY);
    let collapse_idx = {
        let store = rt.state_store();
        let ps = store
            .get::<PanelStackRuntimeState>(STACK_KEY)
            .expect("panel stack runtime state");
        ps.context_menu
            .items()
            .iter()
            .position(|it| {
                it.id.as_ref().map(|id| id.as_str()) == Some(PANEL_STACK_MENU_COLLAPSE_ALL)
            })
            .expect("collapse all item should exist")
    };
    let _ = rt.dispatch(AppEvent::ContextMenuAction {
        menu: menu_key,
        path: vec![collapse_idx],
    });
    let _ = rt.frame(0.016);
    assert!(
        rt.widget_rect(panel_stack_body_slot_key(STACK_KEY, "alpha"))
            .is_none()
            && rt
                .widget_rect(panel_stack_body_slot_key(STACK_KEY, "beta"))
                .is_none()
            && rt
                .widget_rect(panel_stack_body_slot_key(STACK_KEY, "gamma"))
                .is_none(),
        "Collapse All must collapse every panel"
    );

    // 再次右键标题栏主热区，触发 Single-Expand Mode（keep_open = true 开关行），菜单保持打开！
    let alpha_header = rt
        .widget_rect(panel_stack_header_main_key(STACK_KEY, "alpha"))
        .expect("alpha header rect");
    click_at(&mut rt, rect_center(alpha_header), PointerButton::Right);
    let (exclusive_idx, expand_idx, host_idx, reset_idx) = {
        let store = rt.state_store();
        let ps = store
            .get::<PanelStackRuntimeState>(STACK_KEY)
            .expect("panel stack runtime state");
        let items = ps.context_menu.items();
        let find = |id: &str| {
            items
                .iter()
                .position(|it| it.id.as_ref().map(|m| m.as_str()) == Some(id))
                .expect("expected menu item")
        };
        (
            find(PANEL_STACK_MENU_EXCLUSIVE),
            find(PANEL_STACK_MENU_EXPAND_ALL),
            find(HOST_MENU_ITEM_ID),
            find(PANEL_STACK_MENU_RESET_ORDER),
        )
    };
    let _ = reset_idx;
    let _ = rt.dispatch(AppEvent::ContextMenuAction {
        menu: menu_key,
        path: vec![exclusive_idx],
    });
    let _ = rt.frame(0.016);
    assert!(
        rt.has_active_context_menu(),
        "Single-Expand Mode switch must keep_open=true and keep context menu open"
    );
    {
        let store = rt.state_store();
        let ps = store
            .get::<PanelStackRuntimeState>(STACK_KEY)
            .expect("panel stack runtime state");
        assert!(
            ps.state.exclusive_mode,
            "exclusive_mode should be toggled on"
        );
    }

    // 触发 Expand All（关闭菜单并展开全部面板，同时退出互斥模式）。
    let _ = rt.dispatch(AppEvent::ContextMenuAction {
        menu: menu_key,
        path: vec![expand_idx],
    });
    let _ = rt.frame(0.016);
    assert!(
        rt.widget_rect(panel_stack_body_slot_key(STACK_KEY, "alpha"))
            .is_some()
            && rt
                .widget_rect(panel_stack_body_slot_key(STACK_KEY, "gamma"))
                .is_some(),
        "Expand All must expand every panel"
    );

    // 再次打开菜单并触发宿主自定义项：回调与 pending_host_menu_action 均收到 `(target_panel_id, item_id)`。
    let beta_header = rt
        .widget_rect(panel_stack_header_main_key(STACK_KEY, "beta"))
        .expect("beta header rect");
    click_at(&mut rt, rect_center(beta_header), PointerButton::Right);
    let _ = rt.dispatch(AppEvent::ContextMenuAction {
        menu: menu_key,
        path: vec![host_idx],
    });
    let _ = rt.frame(0.016);
    assert_eq!(
        rt.take_panel_stack_host_menu_action(STACK_KEY),
        Some(("beta".to_owned(), HOST_MENU_ITEM_ID.to_owned()))
    );
    let recorded = rt
        .state()
        .host_menu_callbacks
        .lock()
        .expect("mutex")
        .clone();
    assert_eq!(
        recorded,
        vec![("beta".to_owned(), HOST_MENU_ITEM_ID.to_owned())]
    );
}

#[test]
fn hybrid_height_layout_allocates_weighted_flex_and_falls_back_to_outer_scroll() {
    // 1. 充裕视口（600px）：Intrinsic(100) + Flex(1:2) 填满剩余空间，不溢出外层滚动。
    let rt = new_runtime(
        PanelStackTestApp::new(UiStateScope::Ephemeral).with_sizing_mode(SizingMode::Hybrid),
        Vec2::new(320.0, 600.0),
    );
    let beta_body = rt
        .widget_rect(panel_stack_body_slot_key(STACK_KEY, "beta"))
        .expect("beta body slot");
    let gamma_body = rt
        .widget_rect(panel_stack_body_slot_key(STACK_KEY, "gamma"))
        .expect("gamma body slot");
    assert!(
        gamma_body.height() > beta_body.height() * 1.8,
        "Flex weight 2.0 ({}) should be ~2x weight 1.0 ({})",
        gamma_body.height(),
        beta_body.height()
    );

    // 2. 紧凑视口（260px）：最小高度总和 > 260px，Flex 保持 min_height 且外层 ScrollableArea 兜底滚动。
    let rt_small = new_runtime(
        PanelStackTestApp::new(UiStateScope::Ephemeral)
            .with_sizing_mode(SizingMode::OverflowFlex)
            .with_variant(PanelStackVariant::Card),
        Vec2::new(320.0, 260.0),
    );
    let beta_small = rt_small
        .widget_rect(panel_stack_body_slot_key(STACK_KEY, "beta"))
        .expect("beta small body slot");
    assert!(
        beta_small.height() >= 179.0,
        "Flex min_height 180 should be preserved on overflow, got {}",
        beta_small.height()
    );
    let scroll_key = panel_stack_scroll_key(STACK_KEY);
    let scroll_area = rt_small
        .scroll_areas()
        .iter()
        .find(|a| a.id == scroll_key)
        .expect("outer scroll area should be registered");
    assert!(
        scroll_area.content_size.y > scroll_area.viewport.height(),
        "outer ScrollableArea must overflow and scroll when min heights exceed viewport"
    );
}

#[test]
fn drag_reorder_overlays_esc_cancel_and_three_isolation_boundaries() {
    let mut rt = new_runtime(
        PanelStackTestApp::new(UiStateScope::Persistent(PersistKey::new("test.stack.drag"))),
        Vec2::new(320.0, 600.0),
    );

    // 隔离边界 1：在 body 内按下并拖拽绝不触发面板栈重排拖拽。
    let body_a_rect = rt.widget_rect(BODY_BTN_A_KEY).expect("body a rect");
    let body_start = rect_center(body_a_rect);
    let _ = rt.pointer_move(body_start);
    let _ = rt.pointer_down(body_start, PointerButton::Left);
    let _ = rt.pointer_move(Vec2::new(body_start.x, body_start.y + 40.0));
    let _ = rt.frame(0.016);
    assert_eq!(rt.active_drag_kind(), ActiveDragKind::None);
    let _ = rt.pointer_up(
        Vec2::new(body_start.x, body_start.y + 40.0),
        PointerButton::Left,
    );
    let _ = rt.frame(0.016);

    // 正常从 Alpha 标题栏主热区起手拖拽 > 4dp 至 Gamma 下方：
    // 验证顶层浮层（插入线 + 幽灵条）、24dp 边缘自动滚动租约、以及隔离边界 3（不向 body 派发悬停）。
    let alpha_hdr = rt
        .widget_rect(panel_stack_header_main_key(STACK_KEY, "alpha"))
        .expect("alpha header");
    let gamma_item = rt
        .widget_rect(panel_stack_item_key(STACK_KEY, "gamma"))
        .expect("gamma item");
    let start = rect_center(alpha_hdr);
    let near_bottom_edge = Vec2::new(start.x, gamma_item.max().y - 8.0);

    let rev_before_drag = rt.panel_stack_persistent_revision();
    let _ = rt.pointer_move(start);
    let _ = rt.pointer_down(start, PointerButton::Left);
    let _ = rt.pointer_move(Vec2::new(start.x, start.y + 20.0));
    let _ = rt.frame(0.016);
    assert!(
        matches!(rt.active_drag_kind(), ActiveDragKind::ItemReorder { .. }),
        "dragging past 4dp must acquire ItemReorder lock"
    );

    // 移动至 body 与底部边缘，验证 Dragging 期间不向 body 派发悬停且挂载顶层浮层与 24dp 边缘滚屏。
    let body_hover_before = rt.state().body_hovered_during_events.len();
    let _ = rt.pointer_move(near_bottom_edge);
    let _ = rt.frame(0.016);
    assert_eq!(
        rt.state().body_hovered_during_events.len(),
        body_hover_before,
        "Isolation boundary 3: Dragging must not dispatch hover events to panel body"
    );
    assert!(
        rt.overlays()
            .stack()
            .entries()
            .iter()
            .any(|e| e.node == panel_stack_ghost_overlay_key(STACK_KEY)),
        "ghost bar overlay must be registered in OverlayManager"
    );
    assert!(
        rt.overlays()
            .stack()
            .entries()
            .iter()
            .any(|e| e.node == panel_stack_insertion_line_key(STACK_KEY)),
        "insertion line overlay must be registered in OverlayManager"
    );
    let lease = rt
        .edge_autoscroll()
        .expect("edge autoscroll lease should be active during drag");
    assert!((lease.config.edge_margin_dp - 24.0).abs() < f32::EPSILON);

    // Esc 取消拖拽：零脏标、版本号不变、顺序不改变。
    let _ = rt.key(AppKey::Escape, true, Modifiers::default());
    let _ = rt.frame(0.016);
    assert_eq!(rt.active_drag_kind(), ActiveDragKind::None);
    assert!(!rt.is_panel_stack_persistent_dirty());
    assert_eq!(rt.panel_stack_persistent_revision(), rev_before_drag);

    // 隔离边界 2：拖拽途中原生外拖悬停介入 -> 立即零脏标取消；外拖活跃时禁止新起手。
    let _ = rt.pointer_move(start);
    let _ = rt.pointer_down(start, PointerButton::Left);
    let _ = rt.pointer_move(Vec2::new(start.x, start.y + 20.0));
    let _ = rt.frame(0.016);
    assert!(matches!(
        rt.active_drag_kind(),
        ActiveDragKind::ItemReorder { .. }
    ));
    let _ = rt.file_hover_at(
        vec![PathBuf::from("sample.txt")],
        Vec2::new(100.0, 100.0),
        Modifiers::default(),
    );
    let _ = rt.frame(0.016);
    assert_eq!(
        rt.active_drag_kind(),
        ActiveDragKind::None,
        "external OS drag hover must cancel active panel stack drag"
    );
    assert!(!rt.is_panel_stack_persistent_dirty());

    // 外拖活跃期间按标题栏无法起手拖拽。
    let _ = rt.pointer_down(start, PointerButton::Left);
    let _ = rt.pointer_move(Vec2::new(start.x, start.y + 24.0));
    let _ = rt.frame(0.016);
    assert_eq!(rt.active_drag_kind(), ActiveDragKind::None);
    let _ = rt.file_hover_cancelled();
    let _ = rt.pointer_up(Vec2::new(start.x, start.y + 24.0), PointerButton::Left);
    let _ = rt.frame(0.016);

    // 完整拖拽 Alpha 到 Gamma 下方并松手：顺序变为 [beta, gamma, alpha]，且置脏标。
    let alpha_hdr = rt
        .widget_rect(panel_stack_header_main_key(STACK_KEY, "alpha"))
        .expect("alpha header");
    let gamma_item = rt
        .widget_rect(panel_stack_item_key(STACK_KEY, "gamma"))
        .expect("gamma item");
    let start = rect_center(alpha_hdr);
    let drop_pos = Vec2::new(start.x, gamma_item.max().y - 4.0);
    let _ = rt.pointer_move(start);
    let _ = rt.pointer_down(start, PointerButton::Left);
    let _ = rt.pointer_move(drop_pos);
    let _ = rt.frame(0.25);
    let _ = rt.pointer_up(drop_pos, PointerButton::Left);
    let _ = rt.frame(0.016);

    assert!(rt.is_panel_stack_persistent_dirty());
    let store = rt.state_store();
    let ps = store
        .get::<PanelStackRuntimeState>(STACK_KEY)
        .expect("panel stack state");
    assert_eq!(
        ps.state.ordered_ids(&ps.items),
        vec!["beta".to_owned(), "gamma".to_owned(), "alpha".to_owned()]
    );
}

#[test]
fn persistence_roundtrip_backward_compat_and_zero_dirty_hydration() {
    let persist_key = PersistKey::new("test.stack.persist");
    let mut rt = new_runtime(
        PanelStackTestApp::new(UiStateScope::Persistent(persist_key.clone())),
        Vec2::new(320.0, 600.0),
    );

    // 折叠 alpha 并导出快照。
    let alpha_hdr = rt
        .widget_rect(panel_stack_header_main_key(STACK_KEY, "alpha"))
        .expect("alpha header");
    click_at(&mut rt, rect_center(alpha_hdr), PointerButton::Left);
    assert!(rt.is_panel_stack_persistent_dirty());

    let snapshot = rt.export_persisted_ui_state();
    assert_eq!(snapshot.schema_version, 1);
    let persisted = snapshot
        .panel_stacks
        .get(&persist_key)
        .expect("panel stack state should be exported");
    assert_eq!(persisted.expanded.get("alpha"), Some(&false));

    // JSON 序列化往返 + 旧版本无 panel_stacks 字段的向后兼容验证。
    let json = serde_json::to_string(&snapshot).expect("serialize snapshot");
    let roundtripped: PersistedUiStateSnapshot =
        serde_json::from_str(&json).expect("deserialize snapshot");
    assert_eq!(roundtripped.panel_stacks, snapshot.panel_stacks);

    let legacy_json = r#"{"schema_version":1}"#;
    let legacy: PersistedUiStateSnapshot =
        serde_json::from_str(legacy_json).expect("legacy v1 json must deserialize");
    assert_eq!(legacy.schema_version, 1);
    assert!(legacy.panel_stacks.is_empty());

    // 水合到全新运行时：零脏标且恢复折叠态。
    let mut rt2 = AppRuntime::new(
        PanelStackTestApp::new(UiStateScope::Persistent(persist_key)),
        Vec2::new(320.0, 600.0),
    );
    rt2.set_motion_policy(MotionPolicy::reduced());
    rt2.resize(Vec2::new(320.0, 600.0));
    rt2.hydrate_persisted_ui_state(roundtripped);
    let _ = rt2.frame(0.016);
    let _ = rt2.frame(0.016);

    assert!(
        !rt2.is_panel_stack_persistent_dirty(),
        "hydration must be zero-dirty"
    );
    assert!(
        rt2.widget_rect(panel_stack_body_slot_key(STACK_KEY, "alpha"))
            .is_none(),
        "hydrated collapsed panel alpha must stay collapsed"
    );
    assert!(
        rt2.widget_rect(panel_stack_body_slot_key(STACK_KEY, "beta"))
            .is_some(),
        "beta should remain expanded after hydration"
    );
}

#[test]
fn keyboard_reorder_moves_panel_keeps_focus_and_updates_live_region() {
    let mut rt = new_runtime(
        PanelStackTestApp::new(UiStateScope::Persistent(PersistKey::new(
            "test.stack.keyboard_reorder",
        ))),
        Vec2::new(320.0, 600.0),
    );
    rt.register_builtin_commands();
    let _ = rt.frame(0.016);

    let alpha_hdr_key = panel_stack_header_main_key(STACK_KEY, "alpha");
    rt.focus_node(Some(alpha_hdr_key));
    let _ = rt.frame(0.016);
    assert_eq!(
        rt.focus().focused().map(FocusId::raw),
        Some(alpha_hdr_key),
        "alpha header should hold focus before keyboard reorder"
    );

    let ctrl_shift = Modifiers {
        ctrl: true,
        shift: true,
        ..Modifiers::default()
    };

    // Ctrl+Shift+Down (REORDER_MOVE_DOWN): alpha 0 -> 1，焦点始终锁定同一 panel_id 且 LiveRegion 更新。
    let _ = rt.key(AppKey::Down, true, ctrl_shift);
    let _ = rt.frame(0.016);
    {
        let store = rt.state_store();
        let ps = store
            .get::<PanelStackRuntimeState>(STACK_KEY)
            .expect("panel stack runtime state");
        assert_eq!(
            ps.state.ordered_ids(&ps.items),
            vec!["beta".to_owned(), "alpha".to_owned(), "gamma".to_owned()]
        );
        let msg = ps
            .state
            .live_announcement()
            .expect("LiveRegion announcement must be populated after keyboard reorder");
        assert!(
            msg.contains("Alpha") && msg.contains('2') && msg.contains('3'),
            "unexpected LiveRegion announcement: {msg}"
        );
    }
    assert_eq!(
        rt.focus().focused().map(FocusId::raw),
        Some(alpha_hdr_key),
        "focus must remain pinned to the moved panel's header_main_key"
    );
    assert!(rt.is_panel_stack_persistent_dirty());

    // Ctrl+Shift+Up (REORDER_MOVE_UP): alpha 1 -> 0，焦点依旧跟随且 LiveRegion 更新。
    let _ = rt.key(AppKey::Up, true, ctrl_shift);
    let _ = rt.frame(0.016);
    {
        let store = rt.state_store();
        let ps = store
            .get::<PanelStackRuntimeState>(STACK_KEY)
            .expect("panel stack runtime state");
        assert_eq!(
            ps.state.ordered_ids(&ps.items),
            vec!["alpha".to_owned(), "beta".to_owned(), "gamma".to_owned()]
        );
        let msg = ps
            .state
            .live_announcement()
            .expect("LiveRegion announcement must update on REORDER_MOVE_UP");
        assert!(
            msg.contains("Alpha") && msg.contains('1') && msg.contains('3'),
            "unexpected LiveRegion announcement after move up: {msg}"
        );
    }
    assert_eq!(
        rt.focus().focused().map(FocusId::raw),
        Some(alpha_hdr_key),
        "focus must remain pinned to alpha header after moving back up"
    );
}

#[test]
fn non_draggable_pointer_up_outside_header_cancels_without_toggling() {
    let mut rt = new_runtime(
        PanelStackTestApp::new(UiStateScope::Persistent(PersistKey::new(
            "test.stack.static_escape",
        )))
        .with_allow_reorder(false),
        Vec2::new(320.0, 600.0),
    );

    let alpha_hdr = rt
        .widget_rect(panel_stack_header_main_key(STACK_KEY, "alpha"))
        .expect("alpha header");
    let start = rect_center(alpha_hdr);
    let far_outside = Vec2::new(start.x, alpha_hdr.max().y + 220.0);

    let _ = rt.pointer_move(start);
    let _ = rt.pointer_down(start, PointerButton::Left);
    let _ = rt.pointer_move(far_outside);
    let _ = rt.frame(0.016);
    let _ = rt.pointer_up(far_outside, PointerButton::Left);
    let _ = rt.frame(0.016);

    assert!(
        rt.widget_rect(panel_stack_body_slot_key(STACK_KEY, "alpha"))
            .is_some(),
        "releasing pointer far outside a non-draggable header must not toggle collapse"
    );
    assert!(
        !rt.is_panel_stack_persistent_dirty(),
        "cancelled press outside header must remain zero-dirty"
    );
}

#[test]
fn drag_beyond_last_panel_bounds_clamps_to_bottom_and_commits() {
    let mut rt = new_runtime(
        PanelStackTestApp::new(UiStateScope::Persistent(PersistKey::new(
            "test.stack.clamp_bounds",
        ))),
        Vec2::new(320.0, 600.0),
    );

    let alpha_hdr = rt
        .widget_rect(panel_stack_header_main_key(STACK_KEY, "alpha"))
        .expect("alpha header");
    let gamma_item = rt
        .widget_rect(panel_stack_item_key(STACK_KEY, "gamma"))
        .expect("gamma item");
    let start = rect_center(alpha_hdr);
    let beyond_bottom = Vec2::new(start.x, gamma_item.max().y + 40.0);

    let _ = rt.pointer_move(start);
    let _ = rt.pointer_down(start, PointerButton::Left);
    let _ = rt.pointer_move(beyond_bottom);
    let _ = rt.frame(0.25);
    assert!(
        rt.overlays()
            .stack()
            .entries()
            .iter()
            .any(|e| e.node == panel_stack_insertion_line_key(STACK_KEY)),
        "insertion line must remain visible when pointer is clamped below last panel"
    );
    let _ = rt.pointer_up(beyond_bottom, PointerButton::Left);
    let _ = rt.frame(0.016);

    let store = rt.state_store();
    let ps = store
        .get::<PanelStackRuntimeState>(STACK_KEY)
        .expect("panel stack state");
    assert_eq!(
        ps.state.ordered_ids(&ps.items),
        vec!["beta".to_owned(), "gamma".to_owned(), "alpha".to_owned()]
    );
}

#[test]
fn panel_stack_context_menu_mounts_default_footer_and_preserves_across_exclusive_toggle() {
    // 1. allow_reorder = true 默认挂载 3 条快捷键页脚，且切换 Single-Expand Mode 后完整保活。
    let mut rt = new_runtime(
        PanelStackTestApp::new(UiStateScope::Persistent(PersistKey::new(
            "test.stack.footer_preserve",
        ))),
        Vec2::new(420.0, 600.0),
    );
    let alpha_hdr = rt
        .widget_rect(panel_stack_header_main_key(STACK_KEY, "alpha"))
        .expect("alpha header rect");
    let pos = rect_center(alpha_hdr);
    let _ = rt.pointer_move(pos);
    let _ = rt.pointer_down(pos, PointerButton::Right);
    let _ = rt.pointer_up(pos, PointerButton::Right);
    let _ = rt.frame(0.016);

    let menu_key = panel_stack_context_menu_key(STACK_KEY);
    let desc = rt
        .context_menu_desc(menu_key)
        .expect("PanelStack context menu must be open")
        .clone();
    let footer = desc
        .footer
        .as_ref()
        .expect("PanelStack context menu must mount default MenuFooter");
    assert_eq!(
        footer.shortcuts.len(),
        4,
        "allow_reorder=true must expose 4 shortcut hints including drag-header reorder"
    );
    assert!(
        footer
            .shortcuts
            .iter()
            .any(|s| s.chord == "mouse-left:Drag"),
        "allow_reorder=true footer must include mouse-left:Drag hint"
    );

    // 悬停页脚键盘图标展开快捷键提示弹窗。
    let kb_rect = desc.footer_keyboard_rect().expect("footer keyboard rect");
    let _ = rt.pointer_move(rect_center(kb_rect));
    let _ = rt.frame(0.016);
    assert!(
        rt.context_menu_hover_popover(menu_key)
            .is_some_and(|st| st.open),
        "hovering PanelStack footer keyboard icon must open ShortcutHintPopover"
    );

    // 定位并点击 Single-Expand Mode 保活开关项：菜单保持开启且页脚 3 条快捷键完整保留。
    let excl_idx = desc
        .items
        .iter()
        .position(|item| {
            item.id
                .as_ref()
                .is_some_and(|id| id.as_str() == PANEL_STACK_MENU_EXCLUSIVE)
        })
        .expect("Single-Expand Mode item");
    let excl_pos = rect_center(desc.item_rect(excl_idx));
    let _ = rt.pointer_move(excl_pos);
    let _ = rt.pointer_down(excl_pos, PointerButton::Left);
    let _ = rt.pointer_up(excl_pos, PointerButton::Left);
    let _ = rt.frame(0.016);

    let desc_after = rt
        .context_menu_desc(menu_key)
        .expect("context menu must stay open after Single-Expand Mode toggle");
    let footer_after = desc_after
        .footer
        .as_ref()
        .expect("patch_items must preserve PanelStack context menu footer");
    assert_eq!(
        footer_after.shortcuts.len(),
        4,
        "preserved footer must retain all 4 shortcut hints"
    );

    // 2. allow_reorder = false 时默认挂载 2 条快捷键页脚。
    let mut rt_no_reorder = new_runtime(
        PanelStackTestApp::new(UiStateScope::Persistent(PersistKey::new(
            "test.stack.footer_no_reorder",
        )))
        .with_allow_reorder(false),
        Vec2::new(420.0, 600.0),
    );
    let alpha_hdr = rt_no_reorder
        .widget_rect(panel_stack_header_main_key(STACK_KEY, "alpha"))
        .expect("alpha header rect");
    let pos = rect_center(alpha_hdr);
    let _ = rt_no_reorder.pointer_move(pos);
    let _ = rt_no_reorder.pointer_down(pos, PointerButton::Right);
    let _ = rt_no_reorder.pointer_up(pos, PointerButton::Right);
    let _ = rt_no_reorder.frame(0.016);

    let desc_no_reorder = rt_no_reorder
        .context_menu_desc(menu_key)
        .expect("no-reorder PanelStack context menu must be open");
    let footer_no_reorder = desc_no_reorder
        .footer
        .as_ref()
        .expect("no-reorder PanelStack context menu must mount default MenuFooter");
    assert_eq!(
        footer_no_reorder.shortcuts.len(),
        2,
        "allow_reorder=false must expose 2 shortcut hints"
    );
}

#[test]
fn panel_stack_chevron_rotates_ninety_degrees_when_expanded_and_resets_on_collapse() {
    let mut rt = new_runtime(
        PanelStackTestApp::new(UiStateScope::Persistent(PersistKey::new(
            "test.stack.chevron_rotation",
        ))),
        Vec2::new(360.0, 600.0),
    );
    // 切换为常规动效策略以验证状态切换后的稳态与平滑旋转。
    rt.set_motion_policy(MotionPolicy::normal());
    let _ = rt.frame(0.016);

    let alpha_hdr = rt
        .widget_rect(panel_stack_header_main_key(STACK_KEY, "alpha"))
        .expect("alpha header rect");

    let chevron_rotation_deg = |rt: &AppRuntime<PanelStackTestApp>, hdr: Rect| -> Option<f32> {
        let chevron_probe_max_x = hdr.origin.x + 32.0;
        let prim = rt.host_primitives().iter().find(|p| {
            p.size[0] >= 8.0
                && p.size[0] <= 20.0
                && p.size[1] >= 8.0
                && p.size[1] <= 20.0
                && p.local_pos[0] >= hdr.origin.x - 1.0
                && p.local_pos[0] + p.size[0] <= chevron_probe_max_x
                && p.local_pos[1] >= hdr.origin.y - 1.0
                && p.local_pos[1] + p.size[1] <= hdr.max().y + 1.0
        })?;
        let idx = (prim.transform_idx & unbound_gpu::data::TRANSFORM_INDEX_MASK) as usize;
        if idx == 0 {
            return Some(0.0);
        }
        let tf = rt.scene().transforms.get(idx)?;
        Some(tf.linear[1].atan2(tf.linear[0]).to_degrees())
    };

    // 1. 初始展开态：chevron 必须顺时针旋转至 +90°（朝下 v）。
    let initial_deg = chevron_rotation_deg(&rt, alpha_hdr)
        .expect("expanded PanelStack chevron quad must be emitted");
    assert!(
        (initial_deg - 90.0).abs() < 1.5,
        "expanded chevron must point down (+90 deg), got {initial_deg} deg"
    );

    // 2. 点击标题栏折叠：收敛后 chevron 回到 0°（朝右 >）。
    click_at(&mut rt, rect_center(alpha_hdr), PointerButton::Left);
    for _ in 0..45 {
        let _ = rt.frame(0.016);
    }
    let collapsed_hdr = rt
        .widget_rect(panel_stack_header_main_key(STACK_KEY, "alpha"))
        .expect("collapsed alpha header rect");
    let collapsed_deg = chevron_rotation_deg(&rt, collapsed_hdr)
        .expect("collapsed PanelStack chevron quad must be emitted");
    assert!(
        collapsed_deg.abs() < 1.5,
        "collapsed chevron must return to 0 deg (>), got {collapsed_deg} deg"
    );

    // 3. 再次点击展开：收敛后重新回到 +90°（朝下 v）。
    click_at(&mut rt, rect_center(collapsed_hdr), PointerButton::Left);
    for _ in 0..45 {
        let _ = rt.frame(0.016);
    }
    let reexpanded_hdr = rt
        .widget_rect(panel_stack_header_main_key(STACK_KEY, "alpha"))
        .expect("re-expanded alpha header rect");
    let final_deg = chevron_rotation_deg(&rt, reexpanded_hdr)
        .expect("re-expanded chevron must carry +90 deg GpuTransform");
    assert!(
        (final_deg - 90.0).abs() < 1.5,
        "re-expanded chevron must point down (+90 deg), got {final_deg} deg"
    );
}

#[test]
fn panel_stack_header_hover_backdrop_covers_trailing_controls_without_bleed_through() {
    let mut rt = new_runtime(
        PanelStackTestApp::new(UiStateScope::Persistent(PersistKey::new(
            "test.stack.header_hover_full_row",
        ))),
        Vec2::new(360.0, 600.0),
    );

    let row_rect = rt
        .widget_rect(panel_stack_header_row_key(STACK_KEY, "alpha"))
        .expect("alpha header row rect");
    let main_rect = rt
        .widget_rect(panel_stack_header_main_key(STACK_KEY, "alpha"))
        .expect("alpha header main rect");
    let trailing_rect = rt
        .widget_rect(panel_stack_header_trailing_key(STACK_KEY, "alpha"))
        .expect("alpha header trailing rect");
    let trailing_btn_rect = rt
        .widget_rect(TRAILING_BTN_KEY)
        .expect("trailing + button rect");

    // 整行 header_row 必须完整包住左侧主热区与右侧 trailing 动作按钮。
    assert!(row_rect.width() > main_rect.width() + 20.0);
    assert!(trailing_rect.max().x <= row_rect.max().x + 0.5);
    assert!(trailing_btn_rect.max().x <= row_rect.max().x + 0.5);

    let has_full_row_hover_backdrop = |rt: &AppRuntime<PanelStackTestApp>| -> bool {
        rt.host_primitives().iter().any(|p| {
            (p.local_pos[0] - row_rect.origin.x).abs() < 1.0
                && (p.local_pos[1] - row_rect.origin.y).abs() < 1.0
                && (p.size[0] - row_rect.width()).abs() < 1.0
                && (p.size[1] - row_rect.height()).abs() < 1.0
                && p.corner_radii[0] > 0
        })
    };

    // 1. 悬停左侧主热区时，整行悬停底板必须覆盖整行全宽（含 trailing 区域）。
    let _ = rt.pointer_move(rect_center(main_rect));
    let _ = rt.frame(0.016);
    assert!(
        has_full_row_hover_backdrop(&rt),
        "hovering header_main must render full-row rounded hover backdrop covering trailing controls"
    );

    // 2. 悬停右侧 `+` 按钮时，整行悬停底板依然覆盖全宽，且点击 `+` 不误触折叠。
    let _ = rt.pointer_move(rect_center(trailing_btn_rect));
    let _ = rt.frame(0.016);
    assert!(
        has_full_row_hover_backdrop(&rt),
        "hovering trailing + button must keep full-row rounded hover backdrop active"
    );
    click_at(&mut rt, rect_center(trailing_btn_rect), PointerButton::Left);
    assert!(
        rt.widget_rect(panel_stack_body_slot_key(STACK_KEY, "alpha"))
            .is_some(),
        "clicking trailing + button must NOT collapse alpha panel"
    );
}

#[test]
fn panel_stack_headers_emit_zero_a11y_missing_semantics_diagnostics() {
    let rt = new_runtime(
        PanelStackTestApp::new(UiStateScope::Persistent(PersistKey::new(
            "test.stack.zero_a11y_gaps",
        ))),
        Vec2::new(360.0, 600.0),
    );

    let gaps = rt.inspect_a11y_gaps();
    assert!(
        gaps.is_empty(),
        "PanelStack header rows and controls must not emit a11y_missing_semantics diagnostics, got: {gaps:?}"
    );
    let all_diags = rt.inspect_all_diagnostics();
    assert!(
        all_diags.is_empty(),
        "PanelStack default layout must produce zero inspect diagnostics, got: {all_diags:?}"
    );
}

#[test]
fn sidebar_show_dividers_toggle_switches_between_1px_rule_and_4px_group_spacing() {
    // 1. 默认 show_dividers = true：Sidebar 变体在非末面板底部绘制 1px DividerDesc::rule()，面板项紧邻无 4px 间距。
    let rt_with_div = new_runtime(
        PanelStackTestApp::new(UiStateScope::Persistent(PersistKey::new(
            "test.stack.dividers_default_on",
        ))),
        Vec2::new(360.0, 600.0),
    );
    let alpha_div_key = unbound_app::mix_key(panel_stack_item_key(STACK_KEY, "alpha"), 0xD171_0001);
    let beta_div_key = unbound_app::mix_key(panel_stack_item_key(STACK_KEY, "beta"), 0xD171_0001);
    let gamma_div_key = unbound_app::mix_key(panel_stack_item_key(STACK_KEY, "gamma"), 0xD171_0001);

    let alpha_div_rect = rt_with_div
        .widget_rect(alpha_div_key)
        .expect("default Sidebar must emit 1px divider below alpha");
    assert!((alpha_div_rect.height() - 1.0).abs() < 0.1);
    assert!(
        rt_with_div.widget_rect(beta_div_key).is_some(),
        "default Sidebar must emit 1px divider below beta"
    );
    assert!(
        rt_with_div.widget_rect(gamma_div_key).is_none(),
        "last panel gamma must never emit trailing divider"
    );
    let alpha_item_on = rt_with_div
        .widget_rect(panel_stack_item_key(STACK_KEY, "alpha"))
        .expect("alpha item rect");
    let beta_item_on = rt_with_div
        .widget_rect(panel_stack_item_key(STACK_KEY, "beta"))
        .expect("beta item rect");
    assert!(
        (beta_item_on.origin.y - alpha_item_on.max().y).abs() < 0.5,
        "default Sidebar with dividers must have 0px inter-panel gap, got {}",
        beta_item_on.origin.y - alpha_item_on.max().y
    );

    let beta_body_on = rt_with_div
        .widget_rect(panel_stack_body_slot_key(STACK_KEY, "beta"))
        .expect("beta body slot with dividers");
    let gamma_body_on = rt_with_div
        .widget_rect(panel_stack_body_slot_key(STACK_KEY, "gamma"))
        .expect("gamma body slot with dividers");

    // 2. show_dividers = false：跳过 1px 分割线绘制，改以精确 4px 组间垂直呼吸间距替代，且高度求解精确扣除 2 * 4px = 8px。
    let mut rt_no_div = new_runtime(
        PanelStackTestApp::new(UiStateScope::Persistent(PersistKey::new(
            "test.stack.dividers_off",
        )))
        .with_dividers(false),
        Vec2::new(360.0, 600.0),
    );
    assert!(
        rt_no_div.widget_rect(alpha_div_key).is_none(),
        "show_dividers = false must skip 1px divider below alpha"
    );
    assert!(
        rt_no_div.widget_rect(beta_div_key).is_none(),
        "show_dividers = false must skip 1px divider below beta"
    );

    let alpha_item_off = rt_no_div
        .widget_rect(panel_stack_item_key(STACK_KEY, "alpha"))
        .expect("alpha item rect without dividers");
    let beta_item_off = rt_no_div
        .widget_rect(panel_stack_item_key(STACK_KEY, "beta"))
        .expect("beta item rect without dividers");
    let gamma_item_off = rt_no_div
        .widget_rect(panel_stack_item_key(STACK_KEY, "gamma"))
        .expect("gamma item rect without dividers");
    let beta_body_off = rt_no_div
        .widget_rect(panel_stack_body_slot_key(STACK_KEY, "beta"))
        .expect("beta body slot without dividers");
    let gamma_body_off = rt_no_div
        .widget_rect(panel_stack_body_slot_key(STACK_KEY, "gamma"))
        .expect("gamma body slot without dividers");

    assert!(
        (beta_item_off.origin.y - alpha_item_off.max().y - 4.0).abs() < 0.5,
        "show_dividers = false must separate alpha and beta by 4px, got {}",
        beta_item_off.origin.y - alpha_item_off.max().y
    );
    assert!(
        (gamma_item_off.origin.y - beta_item_off.max().y - 4.0).abs() < 0.5,
        "show_dividers = false must separate beta and gamma by 4px, got {}",
        gamma_item_off.origin.y - beta_item_off.max().y
    );
    // Flex 求解器必须精确扣除分割线（2 * 1px = 2px）与组间间距（2 * 4px = 8px）：总 Flex 高度差严格为 6.0px。
    let flex_sum_on = beta_body_on.height() + gamma_body_on.height();
    let flex_sum_off = beta_body_off.height() + gamma_body_off.height();
    assert!(
        ((flex_sum_on - flex_sum_off) - 6.0).abs() < 0.5,
        "Flex height budget must deduct 2 * 1px dividers vs 2 * 4px gap (diff 6px): on={flex_sum_on}, off={flex_sum_off}"
    );

    // 折叠 alpha 后（无 Intrinsic 首次测量差），三面板总底边须精确贴合 600px 视口（零滚动高度偏移）。
    let alpha_hdr_off = rt_no_div
        .widget_rect(panel_stack_header_main_key(STACK_KEY, "alpha"))
        .expect("alpha header rect");
    click_at(
        &mut rt_no_div,
        rect_center(alpha_hdr_off),
        PointerButton::Left,
    );
    let gamma_after_collapse = rt_no_div
        .widget_rect(panel_stack_item_key(STACK_KEY, "gamma"))
        .expect("gamma item rect after collapsing alpha");
    assert!(
        (gamma_after_collapse.max().y - 600.0).abs() < 0.5,
        "collapsed alpha + Flex layout with 4px spacing must fit 600px viewport exactly, bottom={}",
        gamma_after_collapse.max().y
    );
    // 回归门禁：脱离文档流的 0x0 LiveRegion 不得在末面板后触发额外 4px flex gap 导致外层滚动条误现。
    let stack_rect_after = rt_no_div
        .widget_rect(STACK_KEY)
        .expect("panel stack container rect after collapsing alpha");
    assert!(
        stack_rect_after.height() <= 600.5,
        "panel stack container must not include phantom trailing gap from LiveRegion, height={}",
        stack_rect_after.height()
    );
    let scroll_key = panel_stack_scroll_key(STACK_KEY);
    let scroll_area = rt_no_div
        .scroll_areas()
        .iter()
        .find(|a| a.id == scroll_key)
        .expect("panel stack outer scroll area");
    assert!(
        scroll_area.content_size.y <= scroll_area.viewport.size.y + 0.5,
        "outer scroll view must not overflow when panels fit viewport: content_y={}, viewport_y={}",
        scroll_area.content_size.y,
        scroll_area.viewport.size.y
    );
}

#[test]
fn resizable_panels_inserts_splitter_only_between_expanded_flex_pairs() {
    let app = PanelStackTestApp::new(UiStateScope::Ephemeral).with_dividers(false);
    // 默认 resizable_panels == false 时不渲染分割条。
    let rt = new_runtime(app, Vec2::new(320.0, 600.0));
    let splitter_ab = unbound_app::panel_stack_splitter_key(STACK_KEY, "alpha", "beta");
    let splitter_bc = unbound_app::panel_stack_splitter_key(STACK_KEY, "beta", "gamma");
    assert!(rt.widget_rect(splitter_ab).is_none());
    assert!(rt.widget_rect(splitter_bc).is_none());
    drop(rt);

    // 验证开启后仅在相邻展开 Flex 面板（beta, gamma）间插入分割条，折叠 beta 后消失。
    struct ResizableApp;
    impl Application for ResizableApp {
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
            let mut root_desc = RawNodeDesc::container()
                .column()
                .width(Dim::percent(100.0))
                .height(Dim::percent(100.0));
            root_desc.flex_shrink = 0.0;
            ui.container(10, root_desc, |root| {
                let config =
                    PanelStackConfig::new(UiStateScope::Ephemeral, ScrollPersistence::Ephemeral)
                        .with_dividers(false)
                        .with_resizable_panels(true);
                root.panel_stack(STACK_KEY, config, |stack| {
                    stack.panel(
                        PanelStackItem::new("alpha", "Alpha")
                            .with_sizing(PanelSizing::intrinsic())
                            .with_default_expanded(true),
                        |body| {
                            body.container(
                                99_101,
                                RawNodeDesc::container()
                                    .width(Dim::percent(100.0))
                                    .height(Dim::px(40.0)),
                                |_| {},
                            );
                        },
                    );
                    stack.panel(
                        PanelStackItem::new("beta", "Beta")
                            .with_sizing(PanelSizing::flex_weighted(1.0, 72.0))
                            .with_default_expanded(true),
                        |_| {},
                    );
                    stack.panel(
                        PanelStackItem::new("gamma", "Gamma")
                            .with_sizing(PanelSizing::flex_weighted(2.0, 72.0))
                            .with_default_expanded(true),
                        |_| {},
                    );
                });
            });
        }
    }
    let mut rt = AppRuntime::new(ResizableApp, Vec2::new(320.0, 600.0));
    rt.set_motion_policy(MotionPolicy::reduced());
    rt.resize(Vec2::new(320.0, 600.0));
    let _ = rt.frame(0.016);
    let _ = rt.frame(0.016);

    assert!(
        rt.widget_rect(splitter_ab).is_none(),
        "Intrinsic <-> Flex must not render a splitter bar"
    );
    assert!(
        rt.widget_rect(splitter_bc).is_some(),
        "Expanded Flex <-> Flex must render a SplitterBar"
    );

    // 折叠 beta 后，相邻展开 Flex 对消失，分割条必须被跳过。
    let beta_hdr = rt
        .widget_rect(panel_stack_header_main_key(STACK_KEY, "beta"))
        .expect("beta header");
    click_at(&mut rt, rect_center(beta_hdr), PointerButton::Left);
    assert!(
        rt.widget_rect(splitter_bc).is_none(),
        "collapsed Flex panel must skip splitter bar"
    );
}

#[test]
fn refresh_panel_stack_context_menu_updates_open_keep_open_menu() {
    let flag = Arc::new(std::sync::atomic::AtomicBool::new(true));
    let flag_for_items = Arc::clone(&flag);
    let flag_for_action = Arc::clone(&flag);

    struct KeepOpenMenuApp {
        flag_items: Arc<std::sync::atomic::AtomicBool>,
        flag_action: Arc<std::sync::atomic::AtomicBool>,
    }
    impl Application for KeepOpenMenuApp {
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
            let fi = Arc::clone(&self.flag_items);
            let fa = Arc::clone(&self.flag_action);
            let mut root_desc = RawNodeDesc::container()
                .column()
                .width(Dim::percent(100.0))
                .height(Dim::percent(100.0));
            root_desc.flex_shrink = 0.0;
            ui.container(10, root_desc, |root| {
                let config =
                    PanelStackConfig::new(UiStateScope::Ephemeral, ScrollPersistence::Ephemeral)
                        .with_on_context_menu_items(move |_| {
                            let is_on = fi.load(Ordering::SeqCst);
                            vec![
                                unbound_widgets::MenuItem::action(if is_on {
                                    "Hide All"
                                } else {
                                    "Show All"
                                })
                                .with_id("host_all")
                                .keep_open(true),
                                unbound_widgets::MenuItem::action("Item A")
                                    .with_id("host_toggle")
                                    .checked(is_on)
                                    .keep_open(true),
                            ]
                        })
                        .with_on_context_menu_action(move |_, id| {
                            if id == "host_toggle" {
                                let prev = fa.load(Ordering::SeqCst);
                                fa.store(!prev, Ordering::SeqCst);
                            }
                        });
                root.panel_stack(STACK_KEY, config, |stack| {
                    stack.panel(PanelStackItem::new("alpha", "Alpha"), |_| {});
                });
            });
        }
    }

    let mut rt = AppRuntime::new(
        KeepOpenMenuApp {
            flag_items: flag_for_items,
            flag_action: flag_for_action,
        },
        Vec2::new(320.0, 400.0),
    );
    rt.set_motion_policy(MotionPolicy::reduced());
    rt.resize(Vec2::new(320.0, 400.0));
    let _ = rt.frame(0.016);
    let _ = rt.frame(0.016);

    // 右键标题栏打开菜单。
    let alpha_hdr = rt
        .widget_rect(panel_stack_header_main_key(STACK_KEY, "alpha"))
        .expect("alpha header");
    click_at(&mut rt, rect_center(alpha_hdr), PointerButton::Right);

    // 翻转外部状态后调用 refresh_panel_stack_context_menu，菜单必须保持开启并刷新派生文案。
    flag.store(false, Ordering::SeqCst);
    assert!(rt.refresh_panel_stack_context_menu(STACK_KEY));
    let _ = rt.frame(0.016);

    let (is_open, has_show_all) = rt.with_state::<PanelStackRuntimeState, _>(STACK_KEY, |ps| {
        let open = ps.context_menu.is_open();
        let show_all = ps
            .context_menu
            .current_desc(180.0, 280.0, Rect::new(0.0, 0.0, 320.0, 400.0))
            .is_some_and(|desc| desc.items.iter().any(|it| it.label == "Show All"));
        (open, show_all)
    });
    assert!(is_open, "keep-open menu must stay open");
    assert!(
        has_show_all,
        "refreshed menu must reflect updated derived label"
    );
}

struct ResizableThreeFlexApp {
    scope: UiStateScope,
    show_dividers: bool,
    gamma_default_expanded: bool,
    beta_default_expanded: bool,
}

impl ResizableThreeFlexApp {
    fn new(scope: UiStateScope) -> Self {
        Self {
            scope,
            show_dividers: false,
            beta_default_expanded: true,
            gamma_default_expanded: true,
        }
    }

    fn with_beta_expanded(mut self, expanded: bool) -> Self {
        self.beta_default_expanded = expanded;
        self
    }

    fn with_gamma_expanded(mut self, expanded: bool) -> Self {
        self.gamma_default_expanded = expanded;
        self
    }
}

impl Application for ResizableThreeFlexApp {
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
        let mut root_desc = RawNodeDesc::container()
            .column()
            .width(Dim::percent(100.0))
            .height(Dim::percent(100.0));
        root_desc.flex_shrink = 0.0;
        ui.container(10, root_desc, |root| {
            let config = PanelStackConfig::new(self.scope.clone(), ScrollPersistence::Ephemeral)
                .with_dividers(self.show_dividers)
                .with_resizable_panels(true);
            root.panel_stack(STACK_KEY, config, |stack| {
                stack.panel(
                    PanelStackItem::new("alpha", "Alpha")
                        .with_sizing(PanelSizing::flex_weighted(1.0, 60.0))
                        .with_default_expanded(true),
                    |body| {
                        body.add_with_layout(
                            BODY_BTN_A_KEY,
                            RawNodeDesc::container()
                                .width(Dim::percent(100.0))
                                .height(Dim::percent(100.0)),
                            ButtonDesc::new(Rect::ZERO, "Alpha Body"),
                        );
                    },
                );
                stack.panel(
                    PanelStackItem::new("beta", "Beta")
                        .with_sizing(PanelSizing::flex_weighted(1.0, 60.0))
                        .with_default_expanded(self.beta_default_expanded),
                    |body| {
                        body.add_with_layout(
                            BODY_BTN_B_KEY,
                            RawNodeDesc::container()
                                .width(Dim::percent(100.0))
                                .height(Dim::percent(100.0)),
                            ButtonDesc::new(Rect::ZERO, "Beta Body"),
                        );
                    },
                );
                stack.panel(
                    PanelStackItem::new("gamma", "Gamma")
                        .with_sizing(PanelSizing::flex_weighted(1.0, 60.0))
                        .with_default_expanded(self.gamma_default_expanded),
                    |_| {},
                );
            });
        });
    }
}

fn drag_vertical<A: Application>(rt: &mut AppRuntime<A>, start: Vec2, end_y: f32) {
    let end = Vec2::new(start.x, end_y);
    let _ = rt.pointer_move(start);
    let _ = rt.pointer_down(start, PointerButton::Left);
    let _ = rt.pointer_move(end);
    let _ = rt.frame(0.016);
    let _ = rt.pointer_up(end, PointerButton::Left);
    let _ = rt.frame(0.016);
    let _ = rt.frame(0.016);
}

#[test]
fn splitter_real_pointer_drag_resizes_adjacent_flex_panels() {
    let mut rt = AppRuntime::new(
        ResizableThreeFlexApp::new(UiStateScope::Persistent(PersistKey::new(
            "test.stack.splitter_drag",
        ))),
        Vec2::new(320.0, 600.0),
    );
    rt.set_motion_policy(MotionPolicy::reduced());
    rt.resize(Vec2::new(320.0, 600.0));
    let _ = rt.frame(0.016);
    let _ = rt.frame(0.016);

    let splitter_ab = unbound_app::panel_stack_splitter_key(STACK_KEY, "alpha", "beta");
    let splitter_rect = rt
        .widget_rect(splitter_ab)
        .expect("splitter between expanded Flex alpha and beta must exist");
    let alpha_before = rt
        .widget_rect(panel_stack_body_slot_key(STACK_KEY, "alpha"))
        .expect("alpha body before drag")
        .height();
    let beta_before = rt
        .widget_rect(panel_stack_body_slot_key(STACK_KEY, "beta"))
        .expect("beta body before drag")
        .height();

    // 真实 pointer_down -> drag(+48px) -> pointer_up 拖拽后，上方 alpha 增高、下方 beta 降低。
    let start = rect_center(splitter_rect);
    drag_vertical(&mut rt, start, start.y + 48.0);

    let alpha_after = rt
        .widget_rect(panel_stack_body_slot_key(STACK_KEY, "alpha"))
        .expect("alpha body after drag")
        .height();
    let beta_after = rt
        .widget_rect(panel_stack_body_slot_key(STACK_KEY, "beta"))
        .expect("beta body after drag")
        .height();

    assert!(
        alpha_after > alpha_before + 30.0,
        "dragging splitter down must grow alpha body: before={alpha_before}, after={alpha_after}"
    );
    assert!(
        beta_after < beta_before - 30.0,
        "dragging splitter down must shrink beta body: before={beta_before}, after={beta_after}"
    );
    assert!(
        rt.is_panel_stack_persistent_dirty(),
        "dragging splitter must mark panel stack persistent state dirty"
    );
}

#[test]
fn splitter_8px_hit_zone_wins_over_overlapping_header_top_and_body_bottom() {
    let mut rt = AppRuntime::new(
        ResizableThreeFlexApp::new(UiStateScope::Persistent(PersistKey::new(
            "test.stack.splitter_overlap_z",
        ))),
        Vec2::new(320.0, 600.0),
    );
    rt.set_motion_policy(MotionPolicy::reduced());
    rt.resize(Vec2::new(320.0, 600.0));
    let _ = rt.frame(0.016);
    let _ = rt.frame(0.016);

    let splitter_ab = unbound_app::panel_stack_splitter_key(STACK_KEY, "alpha", "beta");
    let splitter_rect = rt.widget_rect(splitter_ab).expect("splitter_ab rect");
    let beta_header_rect = rt
        .widget_rect(panel_stack_header_row_key(STACK_KEY, "beta"))
        .expect("beta header_row rect");
    let alpha_body_rect = rt
        .widget_rect(panel_stack_body_slot_key(STACK_KEY, "alpha"))
        .expect("alpha body slot rect");

    // 1. 侵入下方 header_row 顶部 2px 的重叠点：拖拽归属 SplitterBar，不折叠 beta、不启动重排。
    let alpha_before = alpha_body_rect.height();
    let header_overlap = Vec2::new(
        splitter_rect.origin.x + splitter_rect.width() * 0.5,
        (beta_header_rect.origin.y + 1.0).min(splitter_rect.max().y - 0.5),
    );
    drag_vertical(&mut rt, header_overlap, header_overlap.y + 32.0);
    assert_eq!(
        rt.active_drag_kind(),
        ActiveDragKind::None,
        "overlapping header top drag must not start panel reorder"
    );
    assert!(
        rt.widget_rect(panel_stack_body_slot_key(STACK_KEY, "beta"))
            .is_some(),
        "overlapping header top drag must not collapse beta panel"
    );
    let alpha_after_header_drag = rt
        .widget_rect(panel_stack_body_slot_key(STACK_KEY, "alpha"))
        .expect("alpha body slot after header overlap drag")
        .height();
    assert!(
        alpha_after_header_drag > alpha_before + 15.0,
        "splitter must win hit ownership over lower header_row top 2px: before={alpha_before}, after={alpha_after_header_drag}"
    );

    // 2. 侵入上方正文底部 2px 的重叠点：拖拽归属 SplitterBar，调整高度而非被正文控件吞掉。
    let splitter_rect2 = rt.widget_rect(splitter_ab).expect("splitter_ab rect 2");
    let alpha_body_rect2 = rt
        .widget_rect(panel_stack_body_slot_key(STACK_KEY, "alpha"))
        .expect("alpha body slot rect 2");
    let body_overlap = Vec2::new(
        splitter_rect2.origin.x + splitter_rect2.width() * 0.5,
        (alpha_body_rect2.max().y - 1.0).max(splitter_rect2.origin.y + 0.5),
    );
    drag_vertical(&mut rt, body_overlap, body_overlap.y - 32.0);
    let alpha_after_body_drag = rt
        .widget_rect(panel_stack_body_slot_key(STACK_KEY, "alpha"))
        .expect("alpha body slot after body overlap drag")
        .height();
    assert!(
        alpha_after_body_drag < alpha_after_header_drag - 15.0,
        "splitter must win hit ownership over upper body bottom 2px: before={alpha_after_header_drag}, after={alpha_after_body_drag}"
    );
}

#[test]
fn splitter_pairs_across_collapsed_panel_and_omits_above_bottom_collapsed() {
    // 场景 A：alpha(展开 Flex) + beta(折叠 Flex) + gamma(展开 Flex)
    // 应生成跨折叠分割条 (alpha, gamma)，标签为 "Resize alpha and gamma"，拖拽调整 alpha/gamma 且 beta 保持折叠。
    let mut rt = AppRuntime::new(
        ResizableThreeFlexApp::new(UiStateScope::Ephemeral).with_beta_expanded(false),
        Vec2::new(320.0, 600.0),
    );
    rt.set_motion_policy(MotionPolicy::reduced());
    rt.resize(Vec2::new(320.0, 600.0));
    let _ = rt.frame(0.016);
    let _ = rt.frame(0.016);

    let splitter_ag = unbound_app::panel_stack_splitter_key(STACK_KEY, "alpha", "gamma");
    let splitter_ab = unbound_app::panel_stack_splitter_key(STACK_KEY, "alpha", "beta");
    let splitter_bg = unbound_app::panel_stack_splitter_key(STACK_KEY, "beta", "gamma");
    assert!(
        rt.widget_rect(splitter_ab).is_none() && rt.widget_rect(splitter_bg).is_none(),
        "collapsed beta must not form splitter pairs"
    );
    let splitter_rect = rt
        .widget_rect(splitter_ag)
        .expect("expanded alpha and gamma must form cross-collapsed splitter pair");
    let a11y_node = rt
        .semantics()
        .get(splitter_ag)
        .expect("cross-collapsed splitter must emit a11y node");
    assert_eq!(a11y_node.label, "Resize alpha and gamma");

    let alpha_before = rt
        .widget_rect(panel_stack_body_slot_key(STACK_KEY, "alpha"))
        .expect("alpha body before drag")
        .height();
    let gamma_before = rt
        .widget_rect(panel_stack_body_slot_key(STACK_KEY, "gamma"))
        .expect("gamma body before drag")
        .height();
    let start = rect_center(splitter_rect);
    drag_vertical(&mut rt, start, start.y + 40.0);

    let alpha_after = rt
        .widget_rect(panel_stack_body_slot_key(STACK_KEY, "alpha"))
        .expect("alpha body after drag")
        .height();
    let gamma_after = rt
        .widget_rect(panel_stack_body_slot_key(STACK_KEY, "gamma"))
        .expect("gamma body after drag")
        .height();
    assert!(
        alpha_after > alpha_before + 20.0 && gamma_after < gamma_before - 20.0,
        "dragging cross-collapsed splitter must resize alpha and gamma: alpha {alpha_before}->{alpha_after}, gamma {gamma_before}->{gamma_after}"
    );
    assert!(
        rt.widget_rect(panel_stack_body_slot_key(STACK_KEY, "beta"))
            .is_none(),
        "dragging cross-collapsed splitter must keep beta collapsed"
    );

    // 场景 B：最底部折叠面板（alpha 展开 Flex + beta 折叠 Flex + gamma 折叠 Flex）不生成分割条。
    let mut rt_bottom_collapsed = AppRuntime::new(
        ResizableThreeFlexApp::new(UiStateScope::Ephemeral)
            .with_beta_expanded(false)
            .with_gamma_expanded(false),
        Vec2::new(320.0, 600.0),
    );
    rt_bottom_collapsed.set_motion_policy(MotionPolicy::reduced());
    rt_bottom_collapsed.resize(Vec2::new(320.0, 600.0));
    let _ = rt_bottom_collapsed.frame(0.016);
    let _ = rt_bottom_collapsed.frame(0.016);

    assert!(
        rt_bottom_collapsed.widget_rect(splitter_ab).is_none()
            && rt_bottom_collapsed.widget_rect(splitter_ag).is_none()
            && rt_bottom_collapsed.widget_rect(splitter_bg).is_none(),
        "no splitter bar must be emitted when only collapsed panels remain below"
    );
}

#[test]
fn splitter_double_click_reset_keyboard_nudge_and_flex_weights_persistence_roundtrip() {
    let persist_key = PersistKey::new("test.stack.splitter_persist");
    let mut rt = AppRuntime::new(
        ResizableThreeFlexApp::new(UiStateScope::Persistent(persist_key.clone())),
        Vec2::new(320.0, 600.0),
    );
    rt.set_motion_policy(MotionPolicy::reduced());
    rt.register_builtin_commands();
    rt.resize(Vec2::new(320.0, 600.0));
    let _ = rt.frame(0.016);
    let _ = rt.frame(0.016);

    let splitter_ab = unbound_app::panel_stack_splitter_key(STACK_KEY, "alpha", "beta");
    let splitter_rect = rt.widget_rect(splitter_ab).expect("splitter_ab rect");

    // 1. 拖拽改变 alpha / beta 权重，并验证持久化导出与 JSON 往返水合。
    let start = rect_center(splitter_rect);
    drag_vertical(&mut rt, start, start.y + 48.0);
    let (alpha_w_dragged, beta_w_dragged) = {
        let store = rt.state_store();
        let ps = store
            .get::<PanelStackRuntimeState>(STACK_KEY)
            .expect("panel stack state");
        (
            ps.state.effective_flex_weight("alpha", 1.0),
            ps.state.effective_flex_weight("beta", 1.0),
        )
    };
    assert!(
        alpha_w_dragged > beta_w_dragged,
        "alpha weight ({alpha_w_dragged}) should exceed beta weight ({beta_w_dragged}) after dragging down"
    );

    let snapshot = rt.export_persisted_ui_state();
    let json = serde_json::to_string(&snapshot).expect("serialize snapshot");
    let roundtripped: PersistedUiStateSnapshot =
        serde_json::from_str(&json).expect("deserialize snapshot");
    let persisted = roundtripped
        .panel_stacks
        .get(&persist_key)
        .expect("persisted panel stack state");
    assert!(
        persisted.flex_weights.contains_key("alpha") && persisted.flex_weights.contains_key("beta"),
        "persisted snapshot must store resized flex_weights"
    );

    // 水合到全新运行时：零脏标且精确恢复权重。
    let mut rt2 = AppRuntime::new(
        ResizableThreeFlexApp::new(UiStateScope::Persistent(persist_key)),
        Vec2::new(320.0, 600.0),
    );
    rt2.set_motion_policy(MotionPolicy::reduced());
    rt2.resize(Vec2::new(320.0, 600.0));
    rt2.hydrate_persisted_ui_state(roundtripped);
    let _ = rt2.frame(0.016);
    let _ = rt2.frame(0.016);
    assert!(
        !rt2.is_panel_stack_persistent_dirty(),
        "hydrating flex_weights must be zero-dirty"
    );
    {
        let store = rt2.state_store();
        let ps = store
            .get::<PanelStackRuntimeState>(STACK_KEY)
            .expect("hydrated panel stack state");
        assert!(
            (ps.state.effective_flex_weight("alpha", 1.0) - alpha_w_dragged).abs() < 1e-3
                && (ps.state.effective_flex_weight("beta", 1.0) - beta_w_dragged).abs() < 1e-3,
            "hydrated flex_weights must match exported weights"
        );
    }

    // 2. 双击分割条复位 alpha / beta 默认权重。
    let splitter_rect_reset = rt.widget_rect(splitter_ab).expect("splitter_ab rect");
    let dbl_pos = rect_center(splitter_rect_reset);
    click_at(&mut rt, dbl_pos, PointerButton::Left);
    click_at(&mut rt, dbl_pos, PointerButton::Left);
    let _ = rt.frame(0.016);
    {
        let store = rt.state_store();
        let ps = store
            .get::<PanelStackRuntimeState>(STACK_KEY)
            .expect("panel stack state after reset");
        assert!(
            (ps.state.effective_flex_weight("alpha", 1.0) - 1.0).abs() < 1e-3
                && (ps.state.effective_flex_weight("beta", 1.0) - 1.0).abs() < 1e-3,
            "double-clicking splitter must reset alpha/beta weights to default"
        );
    }

    // 3. 键盘聚焦分割条并按 Down / Up 微调高度权重。
    rt.focus_node(Some(splitter_ab));
    let _ = rt.frame(0.016);
    let alpha_before_key = rt
        .widget_rect(panel_stack_body_slot_key(STACK_KEY, "alpha"))
        .expect("alpha body before key nudge")
        .height();
    let _ = rt.key(AppKey::Down, true, Modifiers::default());
    let _ = rt.frame(0.016);
    let _ = rt.frame(0.016);
    let alpha_after_down = rt
        .widget_rect(panel_stack_body_slot_key(STACK_KEY, "alpha"))
        .expect("alpha body after Down nudge")
        .height();
    assert!(
        alpha_after_down > alpha_before_key + 5.0,
        "ArrowDown on focused splitter must grow alpha: before={alpha_before_key}, after={alpha_after_down}"
    );
    let _ = rt.key(AppKey::Up, true, Modifiers::default());
    let _ = rt.frame(0.016);
    let _ = rt.frame(0.016);
    let alpha_after_up = rt
        .widget_rect(panel_stack_body_slot_key(STACK_KEY, "alpha"))
        .expect("alpha body after Up nudge")
        .height();
    assert!(
        alpha_after_up < alpha_after_down - 5.0,
        "ArrowUp on focused splitter must shrink alpha back: down={alpha_after_down}, up={alpha_after_up}"
    );
}

struct OverflowWeightedFlexApp {
    scope: UiStateScope,
}

impl Application for OverflowWeightedFlexApp {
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
        let mut root_desc = RawNodeDesc::container()
            .column()
            .width(Dim::percent(100.0))
            .height(Dim::percent(100.0));
        root_desc.flex_shrink = 0.0;
        ui.container(10, root_desc, |root| {
            let config = PanelStackConfig::new(self.scope.clone(), ScrollPersistence::Ephemeral)
                .with_dividers(false)
                .with_resizable_panels(true);
            root.panel_stack(STACK_KEY, config, |stack| {
                stack.panel(
                    PanelStackItem::new("alpha", "Alpha")
                        .with_sizing(PanelSizing::flex_weighted(2.0, 60.0))
                        .with_default_expanded(true),
                    |_| {},
                );
                stack.panel(
                    PanelStackItem::new("beta", "Beta")
                        .with_sizing(PanelSizing::flex_weighted(1.0, 60.0))
                        .with_default_expanded(true),
                    |_| {},
                );
                stack.panel(
                    PanelStackItem::new("gamma", "Gamma")
                        .with_sizing(PanelSizing::flex_weighted(1.0, 60.0))
                        .with_default_expanded(true),
                    |_| {},
                );
            });
        });
    }
}

#[test]
fn overflow_splitter_drag_resizes_flex_panels() {
    let mut rt = AppRuntime::new(
        OverflowWeightedFlexApp {
            scope: UiStateScope::Ephemeral,
        },
        Vec2::new(320.0, 200.0),
    );
    rt.set_motion_policy(MotionPolicy::reduced());
    rt.resize(Vec2::new(320.0, 200.0));
    let _ = rt.frame(0.016);
    let _ = rt.frame(0.016);

    let scroll_key = panel_stack_scroll_key(STACK_KEY);
    let scroll_area = rt
        .scroll_areas()
        .iter()
        .find(|a| a.id == scroll_key)
        .expect("outer scroll area must exist");
    assert!(
        scroll_area.content_size.y > scroll_area.viewport.height(),
        "viewport 200px must trigger overflow scroll mode"
    );

    let splitter_ab = unbound_app::panel_stack_splitter_key(STACK_KEY, "alpha", "beta");
    let splitter_rect = rt
        .widget_rect(splitter_ab)
        .expect("splitter between alpha and beta must exist in overflow mode");
    let alpha_before = rt
        .widget_rect(panel_stack_body_slot_key(STACK_KEY, "alpha"))
        .expect("alpha body before overflow drag")
        .height();
    let beta_before = rt
        .widget_rect(panel_stack_body_slot_key(STACK_KEY, "beta"))
        .expect("beta body before overflow drag")
        .height();
    assert!(
        alpha_before > beta_before + 10.0,
        "unequal flex weights must take effect in overflow mode: alpha={alpha_before}, beta={beta_before}"
    );

    let start = rect_center(splitter_rect);
    drag_vertical(&mut rt, start, start.y - 25.0);

    let alpha_after = rt
        .widget_rect(panel_stack_body_slot_key(STACK_KEY, "alpha"))
        .expect("alpha body after overflow drag")
        .height();
    let beta_after = rt
        .widget_rect(panel_stack_body_slot_key(STACK_KEY, "beta"))
        .expect("beta body after overflow drag")
        .height();
    assert!(
        alpha_after < alpha_before - 10.0,
        "overflow viewport must still allow resizing adjacent flex panels via splitter drag: alpha {alpha_before}->{alpha_after}, beta {beta_before}->{beta_after}"
    );
}

struct SplitterLeakProbeApp {
    leaked_events: Vec<&'static str>,
}

impl Application for SplitterLeakProbeApp {
    type State = Vec<&'static str>;

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
        std::mem::take(&mut self.leaked_events)
    }

    fn reduce(
        &mut self,
        state: &mut Self::State,
        event: AppEvent,
        _ctx: &mut AppContext,
    ) -> EventOutcome {
        match event {
            AppEvent::PointerDown { .. } => state.push("PointerDown"),
            AppEvent::DragStart { .. } => state.push("DragStart"),
            AppEvent::Drag { .. } => state.push("Drag"),
            AppEvent::PointerUp { .. } => state.push("PointerUp"),
            _ => {}
        }
        EventOutcome::new(DirtyFlags::NONE)
    }

    fn view(&mut self, _state: &Self::State, ui: &mut ViewBuilder<'_>) {
        let mut root_desc = RawNodeDesc::container()
            .column()
            .width(Dim::percent(100.0))
            .height(Dim::percent(100.0));
        root_desc.flex_shrink = 0.0;
        ui.container(10, root_desc, |root| {
            let config =
                PanelStackConfig::new(UiStateScope::Ephemeral, ScrollPersistence::Ephemeral)
                    .with_dividers(false)
                    .with_resizable_panels(true);
            root.panel_stack(STACK_KEY, config, |stack| {
                stack.panel(
                    PanelStackItem::new("alpha", "Alpha")
                        .with_sizing(PanelSizing::flex_weighted(1.0, 60.0))
                        .with_default_expanded(true),
                    |_| {},
                );
                stack.panel(
                    PanelStackItem::new("beta", "Beta")
                        .with_sizing(PanelSizing::flex_weighted(1.0, 60.0))
                        .with_default_expanded(true),
                    |_| {},
                );
            });
        });
    }
}

#[test]
fn splitter_drag_absorbs_gesture_and_tracks_is_split_dragging() {
    let mut rt = AppRuntime::new(
        SplitterLeakProbeApp {
            leaked_events: Vec::new(),
        },
        Vec2::new(320.0, 600.0),
    );
    rt.set_motion_policy(MotionPolicy::reduced());
    rt.resize(Vec2::new(320.0, 600.0));
    let _ = rt.frame(0.016);
    let _ = rt.frame(0.016);

    assert!(!rt.is_split_dragging());

    let splitter_ab = unbound_app::panel_stack_splitter_key(STACK_KEY, "alpha", "beta");
    let splitter_rect = rt.widget_rect(splitter_ab).expect("splitter_ab rect");
    let start = rect_center(splitter_rect);
    let outside_end = Vec2::new(start.x, start.y + 80.0);

    let _ = rt.pointer_move(start);
    let _ = rt.pointer_down(start, PointerButton::Left);
    assert!(
        rt.is_split_dragging(),
        "is_split_dragging() must become true immediately after PointerDown on SplitterBar"
    );

    let _ = rt.pointer_move(Vec2::new(start.x, start.y + 30.0));
    assert!(
        rt.is_split_dragging(),
        "is_split_dragging() must remain true during SplitterBar drag"
    );

    let _ = rt.pointer_move(outside_end);
    let _ = rt.pointer_up(outside_end, PointerButton::Left);
    let _ = rt.frame(0.016);

    assert!(
        !rt.is_split_dragging(),
        "is_split_dragging() must reset to false after releasing outside 8px hit zone"
    );
    assert!(
        rt.state().is_empty(),
        "SplitterBar drag must not leak PointerDown/DragStart/Drag/PointerUp to Application::reduce, got: {:?}",
        rt.state()
    );
    let bar_state = rt
        .state_store()
        .get::<unbound_widgets::SplitterBarState>(splitter_ab)
        .copied()
        .expect("SplitterBarState must exist");
    assert!(!bar_state.dragging);
    assert!(!bar_state.snapped);
    assert_eq!(bar_state.drag_origin, None);
}

struct NavPaneScrollReproApp {
    show_dividers: bool,
    resizable_panels: bool,
    nav_tree_expanded: bool,
    with_chrome: bool,
    use_key_scope: bool,
}

impl Application for NavPaneScrollReproApp {
    type State = ();

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {}

    fn reduce(
        &mut self,
        _state: &mut Self::State,
        event: AppEvent,
        _ctx: &mut AppContext,
    ) -> EventOutcome {
        match event {
            AppEvent::PointerMove { .. } => {
                EventOutcome::new(DirtyFlags::LAYOUT | DirtyFlags::PAINT)
            }
            _ => EventOutcome::new(DirtyFlags::NONE),
        }
    }

    fn view(&mut self, _state: &Self::State, ui: &mut ViewBuilder<'_>) {
        let mut root_desc = RawNodeDesc::container()
            .column()
            .width(Dim::percent(100.0))
            .height(Dim::percent(100.0));
        root_desc.flex_shrink = 0.0;
        ui.container(10, root_desc, |root| {
            if self.with_chrome {
                let mut top = RawNodeDesc::container()
                    .width(Dim::percent(100.0))
                    .height(Dim::px(110.0));
                top.flex_shrink = 0.0;
                root.container(11, top, |_| {});
            }
            let mut mid = RawNodeDesc::container()
                .column()
                .width(Dim::px(240.0))
                .flex_grow(1.0)
                .flags(NodeFlags::CLIP);
            mid.flex_shrink = 1.0;
            mid.min_height = Dim::px(0.0);
            root.container(12, mid, |nav| {
                let build_stack = |parent: &mut ViewBuilder<'_>| {
                    let config = PanelStackConfig::new(
                        UiStateScope::Ephemeral,
                        ScrollPersistence::Ephemeral,
                    )
                    .with_variant(PanelStackVariant::Sidebar)
                    .with_dividers(self.show_dividers)
                    .with_resizable_panels(self.resizable_panels)
                    .with_density(PanelStackDensity::Balanced);
                    parent.panel_stack(STACK_KEY, config, |stack| {
                        stack.panel(
                            PanelStackItem::new("volumes", "Drives & Volumes")
                                .with_sizing(PanelSizing::flex_weighted(0.8, 48.0))
                                .with_default_expanded(true),
                            |body| {
                                let mut sv_layout = RawNodeDesc::container()
                                    .column()
                                    .width(Dim::percent(100.0))
                                    .height(Dim::percent(100.0))
                                    .flex_grow(1.0);
                                sv_layout.flex_shrink = 1.0;
                                sv_layout.min_height = Dim::px(0.0);
                                body.scroll_view(
                                    88_001,
                                    ScrollViewConfig::vertical()
                                        .layout(sv_layout)
                                        .persistence(ScrollPersistence::Ephemeral),
                                    |sv| {
                                        for i in 0..4 {
                                            let mut row = RawNodeDesc::container()
                                                .width(Dim::percent(100.0))
                                                .height(Dim::px(28.0));
                                            row.flex_shrink = 0.0;
                                            sv.container(88_100 + i, row, |_| {});
                                        }
                                    },
                                );
                            },
                        );
                        stack.panel(
                            PanelStackItem::new("nav_tree", "Navigation")
                                .with_sizing(PanelSizing::flex_weighted(2.8, 96.0))
                                .with_default_expanded(self.nav_tree_expanded),
                            |_| {},
                        );
                        stack.panel(
                            PanelStackItem::new("favorites", "Favorites")
                                .with_sizing(PanelSizing::flex_weighted(0.8, 48.0))
                                .with_default_expanded(true),
                            |body| {
                                let mut sv_layout = RawNodeDesc::container()
                                    .column()
                                    .width(Dim::percent(100.0))
                                    .height(Dim::percent(100.0))
                                    .flex_grow(1.0);
                                sv_layout.flex_shrink = 1.0;
                                sv_layout.min_height = Dim::px(0.0);
                                body.scroll_view(
                                    88_002,
                                    ScrollViewConfig::vertical()
                                        .layout(sv_layout)
                                        .persistence(ScrollPersistence::Ephemeral),
                                    |sv| {
                                        let mut row = RawNodeDesc::container()
                                            .width(Dim::percent(100.0))
                                            .height(Dim::px(28.0));
                                        row.flex_shrink = 0.0;
                                        sv.container(88_200, row, |_| {});
                                    },
                                );
                            },
                        );
                        stack.panel(
                            PanelStackItem::new("smart_folders", "Smart Folders")
                                .with_sizing(PanelSizing::flex_weighted(0.8, 48.0))
                                .with_default_expanded(true),
                            |body| {
                                let mut sv_layout = RawNodeDesc::container()
                                    .column()
                                    .width(Dim::percent(100.0))
                                    .height(Dim::percent(100.0))
                                    .flex_grow(1.0);
                                sv_layout.flex_shrink = 1.0;
                                sv_layout.min_height = Dim::px(0.0);
                                body.scroll_view(
                                    88_003,
                                    ScrollViewConfig::vertical()
                                        .layout(sv_layout)
                                        .persistence(ScrollPersistence::Ephemeral),
                                    |_| {},
                                );
                            },
                        );
                    });
                };
                if self.use_key_scope {
                    nav.with_key_scope(999_u64, build_stack);
                } else {
                    build_stack(nav);
                }
            });
            if self.with_chrome {
                let mut bottom = RawNodeDesc::container()
                    .width(Dim::percent(100.0))
                    .height(Dim::px(24.0));
                bottom.flex_shrink = 0.0;
                root.container(13, bottom, |_| {});
            }
        });
    }
}

#[test]
fn panel_stack_no_spurious_scrollbar_on_first_frame_resize_scoped_and_dividers() {
    let cases = [
        ("first_frame_with_chrome", false, true, false, true, false),
        ("all_expanded_with_chrome", false, true, true, true, false),
        ("key_scoped_with_chrome", false, true, false, true, true),
        ("sidebar_with_dividers", true, true, false, true, false),
        (
            "sidebar_with_dividers_no_chrome",
            true,
            true,
            false,
            false,
            false,
        ),
    ];

    for (name, show_dividers, resizable_panels, nav_tree_expanded, with_chrome, use_key_scope) in
        cases
    {
        let mut rt = AppRuntime::new(
            NavPaneScrollReproApp {
                show_dividers,
                resizable_panels,
                nav_tree_expanded,
                with_chrome,
                use_key_scope,
            },
            Vec2::new(1280.0, 900.0),
        );
        rt.set_motion_policy(MotionPolicy::reduced());
        rt.resize(Vec2::new(1280.0, 900.0));
        // Frame 1 alone must converge in-frame with zero spurious scrollbar.
        let _ = rt.frame(0.016);
        let assert_no_scrollbar = |rt: &AppRuntime<NavPaneScrollReproApp>, phase: &str| {
            let expected_vp = if with_chrome {
                rt.full_viewport().y - 134.0
            } else {
                rt.full_viewport().y
            };
            let outer = rt
                .scroll_areas()
                .iter()
                .find(|a| (a.viewport.height() - expected_vp).abs() < 2.0)
                .unwrap_or_else(|| panic!("[{name}/{phase}] outer PanelStack scroll area missing"));
            let ov_y = outer.content_size.y - outer.viewport.height();
            let thumb_v =
                rt.scrollbar_thumb_rect(outer.id, unbound_widgets::ScrollbarAxis::Vertical);
            assert!(
                ov_y <= 0.5 && thumb_v.is_none(),
                "[{name}/{phase}] spurious vertical scrollbar: vp={} content={} ov_y={ov_y:.2} thumb_v={thumb_v:?}",
                outer.viewport.height(),
                outer.content_size.y
            );
        };
        assert_no_scrollbar(&rt, "frame1");

        // Trigger a view rebuild and verify it remains converged.
        let _ = rt.pointer_move(Vec2::new(12.0, 12.0));
        let _ = rt.frame(0.016);
        assert_no_scrollbar(&rt, "after_rebuild");

        // Shrink window height and verify immediate same-frame convergence with no spurious scrollbar.
        rt.resize(Vec2::new(1280.0, 700.0));
        let _ = rt.frame(0.016);
        assert_no_scrollbar(&rt, "after_shrink_resize");
    }
}

#[derive(Default)]
struct TrailingHoverState {
    trailing_clicks: usize,
}

struct TrailingHoverTestApp {
    scope: UiStateScope,
}

impl TrailingHoverTestApp {
    fn new(scope: UiStateScope) -> Self {
        Self { scope }
    }
}

const TRAILING_COUNT_KEY: u64 = 77_301;
const TRAILING_ADD_BTN_KEY: u64 = 77_302;

impl Application for TrailingHoverTestApp {
    type State = TrailingHoverState;

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
        TrailingHoverState::default()
    }

    fn reduce(
        &mut self,
        state: &mut Self::State,
        event: AppEvent,
        _ctx: &mut AppContext,
    ) -> EventOutcome {
        if let AppEvent::Click { node, .. } = event
            && node == TRAILING_ADD_BTN_KEY
        {
            state.trailing_clicks += 1;
            return EventOutcome::stopping(DirtyFlags::PAINT);
        }
        EventOutcome::new(DirtyFlags::NONE)
    }

    fn view(&mut self, _state: &Self::State, ui: &mut ViewBuilder<'_>) {
        let config = PanelStackConfig::new(self.scope.clone(), ScrollPersistence::Ephemeral)
            .with_density(PanelStackDensity::Balanced)
            .with_chevron_placement(ChevronPlacement::Trailing)
            .with_chevron_visibility(ChevronVisibility::OnHover)
            .with_header_trailing_visibility(HeaderTrailingVisibility::OnHover);

        let mut root_desc = RawNodeDesc::container()
            .column()
            .width(Dim::percent(100.0))
            .height(Dim::percent(100.0));
        root_desc.flex_shrink = 0.0;

        ui.container(20, root_desc, |root| {
            root.panel_stack(STACK_KEY, config, |stack| {
                stack.panel_with_trailing(
                    PanelStackItem::new("alpha", "Alpha")
                        .with_icon(unbound_widgets::WidgetIcon::Source(
                            unbound_icons::IconSource::fluent(unbound_icons::FluentIcon::Folder),
                        ))
                        .with_sizing(PanelSizing::intrinsic())
                        .with_default_expanded(true),
                    |trailing| {
                        trailing.text_muted(TRAILING_COUNT_KEY, "3", 11.0);
                        trailing.add_with_layout(
                            TRAILING_ADD_BTN_KEY,
                            RawNodeDesc::container()
                                .width(Dim::px(24.0))
                                .height(Dim::px(24.0))
                                .flags(NodeFlags::INTERACTIVE | NodeFlags::FOCUSABLE),
                            ButtonDesc::new(Rect::ZERO, "+"),
                        );
                    },
                    |body| {
                        body.add_with_layout(
                            BODY_BTN_A_KEY,
                            RawNodeDesc::container()
                                .width(Dim::px(120.0))
                                .height(Dim::px(28.0)),
                            ButtonDesc::new(Rect::ZERO, "Body A"),
                        );
                    },
                );
                stack.panel(
                    PanelStackItem::new("beta", "Beta")
                        .with_sizing(PanelSizing::intrinsic())
                        .with_default_expanded(false),
                    |body| {
                        body.add_with_layout(
                            BODY_BTN_B_KEY,
                            RawNodeDesc::container()
                                .width(Dim::px(120.0))
                                .height(Dim::px(28.0)),
                            ButtonDesc::new(Rect::ZERO, "Body B"),
                        );
                    },
                );
            });
        });
    }
}

fn node_primitives_max_opacity(rt: &AppRuntime<TrailingHoverTestApp>, key: u64) -> Option<f32> {
    let (start, end) = rt.scene().node_spans.get(&key).copied()?;
    if start >= end {
        return None;
    }
    rt.scene()
        .primitives
        .get(start as usize..end as usize)?
        .iter()
        .map(unbound_gpu::data::GpuPrimitiveInstance::opacity)
        .reduce(f32::max)
}

#[test]
fn panel_stack_trailing_hover_visibility_geometry_and_zero_leading_indent() {
    let mut rt = AppRuntime::new(
        TrailingHoverTestApp::new(UiStateScope::Ephemeral),
        Vec2::new(360.0, 480.0),
    );
    rt.set_motion_policy(MotionPolicy::reduced());
    let _ = rt.frame(0.016);

    let main_key = panel_stack_header_main_key(STACK_KEY, "alpha");
    let trailing_key = panel_stack_header_trailing_key(STACK_KEY, "alpha");
    let chevron_key = unbound_app::panel_stack_header_chevron_key(STACK_KEY, "alpha");
    let beta_chevron_key = unbound_app::panel_stack_header_chevron_key(STACK_KEY, "beta");

    let main_rect = rt.widget_rect(main_key).expect("alpha header_main rect");
    let trailing_rect = rt
        .widget_rect(trailing_key)
        .expect("alpha header_trailing rect");
    let chevron_rect = rt
        .widget_rect(chevron_key)
        .expect("alpha trailing_chevron rect");
    let add_btn_rect = rt
        .widget_rect(TRAILING_ADD_BTN_KEY)
        .expect("alpha trailing + button rect");

    // 1. 几何顺序：header_main <= header_trailing <= trailing_chevron。
    assert!(
        main_rect.max().x <= trailing_rect.origin.x + 0.5,
        "header_main ({main_rect:?}) must precede header_trailing ({trailing_rect:?})"
    );
    assert!(
        trailing_rect.max().x <= chevron_rect.origin.x + 0.5,
        "header_trailing ({trailing_rect:?}) must precede trailing_chevron ({chevron_rect:?})"
    );

    // 2. Trailing 模式下前置业务图标从 rect.origin.x + pad_x 起绘（无左侧 chevron 缩进）。
    let pad_x = PanelStackDensity::Balanced.horizontal_padding();
    let (main_start, main_end) = rt
        .scene()
        .node_spans
        .get(&main_key)
        .copied()
        .expect("alpha header_main primitives span");
    let icon_prim = rt.scene().primitives[main_start as usize..main_end as usize]
        .iter()
        .find(|p| {
            p.size[0] >= 10.0
                && p.size[0] <= 20.0
                && p.size[1] >= 10.0
                && p.size[1] <= 20.0
                && p.local_pos[0] >= main_rect.origin.x - 0.5
                && p.local_pos[0] < main_rect.origin.x + pad_x + 8.0
        })
        .expect("leading business icon primitive must be emitted");
    assert!(
        (icon_prim.local_pos[0] - (main_rect.origin.x + pad_x)).abs() < 2.5,
        "Trailing mode must place leading icon at origin.x + pad_x ({}), got {}",
        main_rect.origin.x + pad_x,
        icon_prim.local_pos[0]
    );

    // 3. 展开态与折叠态静息时：trailing_chevron 与 header_trailing 子树（文本 + 按钮）opacity 均为 0.0。
    assert_eq!(
        node_primitives_max_opacity(&rt, chevron_key).unwrap_or(1.0),
        0.0,
        "expanded trailing_chevron must be hidden (opacity == 0.0) at rest"
    );
    assert_eq!(
        node_primitives_max_opacity(&rt, beta_chevron_key).unwrap_or(1.0),
        0.0,
        "collapsed trailing_chevron must also be hidden (opacity == 0.0) at rest under OnHover"
    );
    assert_eq!(
        node_primitives_max_opacity(&rt, TRAILING_COUNT_KEY).unwrap_or(1.0),
        0.0,
        "header_trailing count text must propagate opacity == 0.0 at rest"
    );
    assert_eq!(
        node_primitives_max_opacity(&rt, TRAILING_ADD_BTN_KEY).unwrap_or(1.0),
        0.0,
        "header_trailing + button must propagate opacity == 0.0 at rest"
    );

    // 4. 悬停 header_main、header_trailing `+` 按钮、trailing_chevron 均保持可见（opacity == 1.0）。
    for (label, target_pos) in [
        ("header_main", rect_center(main_rect)),
        ("header_trailing +", rect_center(add_btn_rect)),
        ("trailing_chevron", rect_center(chevron_rect)),
    ] {
        let _ = rt.pointer_move(target_pos);
        let _ = rt.frame(0.016);
        assert!(
            (node_primitives_max_opacity(&rt, chevron_key).unwrap_or(0.0) - 1.0).abs() < 1e-3,
            "hovering {label} must reveal trailing_chevron (opacity == 1.0)"
        );
        assert!(
            (node_primitives_max_opacity(&rt, TRAILING_COUNT_KEY).unwrap_or(0.0) - 1.0).abs()
                < 1e-3,
            "hovering {label} must reveal header_trailing count text (opacity == 1.0)"
        );
        assert!(
            (node_primitives_max_opacity(&rt, TRAILING_ADD_BTN_KEY).unwrap_or(0.0) - 1.0).abs()
                < 1e-3,
            "hovering {label} must reveal header_trailing + button (opacity == 1.0)"
        );
    }

    // 移开指针后恢复静息隐藏。
    let _ = rt.pointer_move(Vec2::new(180.0, 420.0));
    let _ = rt.frame(0.016);
    assert_eq!(
        node_primitives_max_opacity(&rt, chevron_key).unwrap_or(1.0),
        0.0
    );
    assert_eq!(
        node_primitives_max_opacity(&rt, TRAILING_ADD_BTN_KEY).unwrap_or(1.0),
        0.0
    );

    // 5. 键盘聚焦到 header_main 或 header_trailing 子按钮时保持显现。
    rt.context_mut()
        .set_focus_visual_policy(unbound_input::FocusVisualPolicy::Always);
    rt.focus_node(Some(TRAILING_ADD_BTN_KEY));
    let _ = rt.frame(0.016);
    assert!(
        (node_primitives_max_opacity(&rt, chevron_key).unwrap_or(0.0) - 1.0).abs() < 1e-3,
        "focusing + button inside header_trailing must keep trailing_chevron visible"
    );
    assert!(
        (node_primitives_max_opacity(&rt, TRAILING_ADD_BTN_KEY).unwrap_or(0.0) - 1.0).abs() < 1e-3,
        "focusing + button inside header_trailing must keep header_trailing visible"
    );
    rt.focus_node(None);
    let _ = rt.frame(0.016);

    // 6. 点击 `+` 按钮不穿透折叠；点击 trailing_chevron 正确折叠/展开。
    click_at(&mut rt, rect_center(add_btn_rect), PointerButton::Left);
    assert_eq!(rt.state().trailing_clicks, 1);
    assert!(
        rt.widget_rect(panel_stack_body_slot_key(STACK_KEY, "alpha"))
            .is_some(),
        "clicking + button must NOT collapse alpha panel"
    );

    click_at(&mut rt, rect_center(chevron_rect), PointerButton::Left);
    let _ = rt.frame(0.016);
    assert!(
        rt.widget_rect(panel_stack_body_slot_key(STACK_KEY, "alpha"))
            .is_none(),
        "clicking trailing_chevron must collapse alpha panel"
    );

    let chevron_rect_collapsed = rt
        .widget_rect(chevron_key)
        .expect("collapsed trailing_chevron rect");
    click_at(
        &mut rt,
        rect_center(chevron_rect_collapsed),
        PointerButton::Left,
    );
    let _ = rt.frame(0.016);
    assert!(
        rt.widget_rect(panel_stack_body_slot_key(STACK_KEY, "alpha"))
            .is_some(),
        "clicking trailing_chevron again must expand alpha panel"
    );

    // 6b. 双向切换验证：点击 header_main 折叠，再点击 trailing_chevron 展开，确保 header_main_keys 一对多不随机取消。
    let main_rect_open = rt.widget_rect(main_key).expect("open header_main rect");
    click_at(&mut rt, rect_center(main_rect_open), PointerButton::Left);
    let _ = rt.frame(0.016);
    assert!(
        rt.widget_rect(panel_stack_body_slot_key(STACK_KEY, "alpha"))
            .is_none(),
        "clicking header_main must collapse alpha panel in Trailing mode"
    );
    let chevron_rect_after_main = rt
        .widget_rect(chevron_key)
        .expect("trailing_chevron rect after main collapse");
    click_at(
        &mut rt,
        rect_center(chevron_rect_after_main),
        PointerButton::Left,
    );
    let _ = rt.frame(0.016);
    assert!(
        rt.widget_rect(panel_stack_body_slot_key(STACK_KEY, "alpha"))
            .is_some(),
        "clicking trailing_chevron must expand alpha panel after header_main collapse"
    );

    // 7. Alt+Click trailing_chevron 与 header_main 共享 Solo / 反转语义。
    let _ = rt.notify_modifiers_changed(Modifiers {
        alt: true,
        ..Modifiers::default()
    });
    let beta_chevron_rect = rt
        .widget_rect(beta_chevron_key)
        .expect("beta trailing_chevron rect");
    click_at(&mut rt, rect_center(beta_chevron_rect), PointerButton::Left);
    let _ = rt.frame(0.016);
    assert!(
        rt.widget_rect(panel_stack_body_slot_key(STACK_KEY, "beta"))
            .is_some(),
        "Alt+Click beta trailing_chevron must solo beta"
    );
    assert!(
        rt.widget_rect(panel_stack_body_slot_key(STACK_KEY, "alpha"))
            .is_none(),
        "Alt+Click beta trailing_chevron must collapse alpha"
    );
    let _ = rt.notify_modifiers_changed(Modifiers::default());

    // 8. 无障碍缺口守卫。
    assert!(
        rt.inspect_a11y_gaps().is_empty(),
        "trailing chevron header must emit zero a11y_missing_semantics diagnostics"
    );
}
