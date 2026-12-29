use unbound_abi::{Dim, RawNodeDesc};
use unbound_app::{
    AppContext, AppEvent, AppKey, AppRuntime, Application, DirtyFlags, EventOutcome, Modifiers,
    TitleBarSlots, ViewBuilder, WindowCommand, ui_key,
};
use unbound_input::{FocusScope, HitRegion, PointerButton, ScopeId};
use unbound_math::{Rect, Vec2};
use unbound_widgets::ergonomics::{TextCtx, UiWidget};
use unbound_widgets::{
    BadgeDesc, ButtonDesc, ButtonVariant, CheckboxDesc, ControlState, OverlayEntry, OverlayKind,
    TITLE_BAR_CLOSE_ID, TITLE_BAR_MAXIMIZE_ID, TITLE_BAR_MINIMIZE_ID, TextInputDesc, TitleBarDesc,
    WidgetOutput,
};

const BG_PAGE: u64 = 100;
const CARD: u64 = 101;
const INNER_BTN: u64 = 102;
const PORTAL_ROOT: u64 = 200;
const PORTAL_PANEL: u64 = 201;
const PORTAL_INPUT: u64 = 202;
const SUB_WIDGET: u64 = 300;
const SUB_HIT: u64 = SUB_WIDGET ^ (1 << 63);

#[derive(Clone, Debug)]
struct SubHitWidget;

impl UiWidget for SubHitWidget {
    type State = ();

    const FOCUS_CONTRACT: unbound_widgets::ergonomics::FocusContract =
        unbound_widgets::ergonomics::FocusContract::LeafAction {
            activation: unbound_input::ActivationPolicy::Button,
        };

    fn intrinsic_size(&self, _text_ctx: &mut TextCtx<'_>) -> Vec2 {
        Vec2::new(200.0, 60.0)
    }

    fn emit_laid_out(
        &self,
        node: u64,
        rect: Rect,
        _control: ControlState,
        _state: &Self::State,
        _text_ctx: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        let mut out = WidgetOutput {
            hit: Some(HitRegion::ui(node, 1, rect)),
            ..Default::default()
        };
        let child = Rect::new(rect.origin.x, rect.origin.y, 80.0, rect.size.y);
        out.sub_hits.push(HitRegion::ui(node ^ (1 << 63), 2, child));
        out
    }
}

#[derive(Default)]
struct BubbleProbe {
    stop_at_inner_click: bool,
    stop_escape_in_input: bool,
    show_portal: bool,
    portal_is_boundary: bool,
    show_sub_hit: bool,
    clicks: Vec<u64>,
    pointer_downs: Vec<Option<u64>>,
    wheels: Vec<Option<u64>>,
    keys: Vec<(Option<u64>, AppKey)>,
}

struct BubbleApp;

impl Application for BubbleApp {
    type State = BubbleProbe;

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
        BubbleProbe::default()
    }

    fn reduce(
        &mut self,
        state: &mut Self::State,
        event: AppEvent,
        ctx: &mut AppContext,
    ) -> EventOutcome {
        match event {
            AppEvent::PointerDown { target, .. } => {
                state.pointer_downs.push(target);
                EventOutcome::new(DirtyFlags::NONE)
            }
            AppEvent::Click { node, .. } => {
                state.clicks.push(node);
                if node == INNER_BTN && state.stop_at_inner_click {
                    return EventOutcome::stopping(DirtyFlags::PAINT);
                }
                EventOutcome::new(DirtyFlags::PAINT)
            }
            AppEvent::Wheel { target, .. } => {
                state.wheels.push(target);
                EventOutcome::new(DirtyFlags::NONE)
            }
            AppEvent::Key { key, pressed, .. } if pressed => {
                state.keys.push((ctx.event_target(), key));
                if ctx.event_target() == Some(PORTAL_INPUT)
                    && key == AppKey::Escape
                    && state.stop_escape_in_input
                {
                    return EventOutcome::stopping(DirtyFlags::PAINT);
                }
                EventOutcome::new(DirtyFlags::NONE)
            }
            _ => EventOutcome::new(DirtyFlags::NONE),
        }
    }

    fn view(&mut self, state: &Self::State, view: &mut ViewBuilder<'_>) {
        view.container(
            BG_PAGE,
            RawNodeDesc::container()
                .column()
                .width(Dim::px(600.0))
                .height(Dim::px(400.0)),
            |page| {
                page.container(
                    CARD,
                    RawNodeDesc::container()
                        .column()
                        .width(Dim::px(300.0))
                        .height(Dim::px(200.0))
                        .padding(unbound_abi::Edges::all(16.0)),
                    |card| {
                        card.checkbox(INNER_BTN, CheckboxDesc::labeled("Inner", false));
                    },
                );

                if state.show_sub_hit {
                    page.add_with_layout(
                        SUB_WIDGET,
                        RawNodeDesc::container()
                            .width(Dim::px(200.0))
                            .height(Dim::px(60.0)),
                        SubHitWidget,
                    );
                }

                if state.show_portal {
                    let portal_desc = RawNodeDesc::container()
                        .absolute()
                        .size(600.0, 400.0)
                        .z_index(unbound_abi::LayerDepth::from_packed(unbound_abi::PackedZ(
                            1_200,
                        )));
                    let portal_desc = if state.portal_is_boundary {
                        portal_desc.portal_root()
                    } else {
                        portal_desc
                    };
                    page.focus_scope(FocusScope::new(ScopeId::from_raw(PORTAL_ROOT)), |scope| {
                        scope.container(PORTAL_ROOT, portal_desc, |portal| {
                            portal.container(
                                PORTAL_PANEL,
                                RawNodeDesc::container()
                                    .column()
                                    .width(Dim::px(240.0))
                                    .height(Dim::px(140.0)),
                                |panel| {
                                    panel.button(
                                        PORTAL_INPUT,
                                        ButtonDesc::label("ModalAction")
                                            .variant(ButtonVariant::Secondary),
                                    );
                                },
                            );
                        });
                    });
                }
            },
        );
    }
}

#[test]
fn click_bubbles_along_logical_parents_and_respects_stop() {
    let mut rt = AppRuntime::new(BubbleApp, Vec2::new(600.0, 400.0));
    rt.frame(0.0);

    let btn_pos = Vec2::new(32.0, 32.0);
    rt.pointer_move(btn_pos);
    rt.pointer_down(btn_pos, PointerButton::Left);
    rt.pointer_up(btn_pos, PointerButton::Left);
    assert_eq!(rt.state().clicks, vec![INNER_BTN, CARD, BG_PAGE]);

    assert_eq!(rt.state().pointer_downs, vec![Some(INNER_BTN)]);

    rt.state_mut().clicks.clear();
    rt.state_mut().pointer_downs.clear();
    rt.state_mut().stop_at_inner_click = true;
    rt.pointer_down(btn_pos, PointerButton::Left);
    rt.pointer_up(btn_pos, PointerButton::Left);
    assert_eq!(rt.state().clicks, vec![INNER_BTN]);
}

#[test]
fn portal_boundary_blocks_bubbling_to_background_page() {
    let mut rt = AppRuntime::new(BubbleApp, Vec2::new(600.0, 400.0));
    rt.state_mut().show_portal = true;
    rt.state_mut().portal_is_boundary = true;
    rt.invalidate();
    rt.frame(0.0);

    let pos = Vec2::new(32.0, 32.0);
    rt.pointer_move(pos);
    rt.pointer_down(pos, PointerButton::Left);
    rt.pointer_up(pos, PointerButton::Left);

    assert_eq!(
        rt.state().clicks,
        vec![PORTAL_INPUT, PORTAL_PANEL, PORTAL_ROOT]
    );

    rt.wheel(pos, Vec2::new(0.0, 1.0));
    assert_eq!(
        rt.state().wheels,
        vec![Some(PORTAL_INPUT), Some(PORTAL_PANEL), Some(PORTAL_ROOT)]
    );
}

#[test]
fn high_z_container_without_portal_flag_does_not_block_bubbling() {
    let mut rt = AppRuntime::new(BubbleApp, Vec2::new(600.0, 400.0));
    rt.state_mut().show_portal = true;
    rt.invalidate();
    rt.frame(0.0);

    let pos = Vec2::new(32.0, 32.0);
    rt.pointer_move(pos);
    rt.pointer_down(pos, PointerButton::Left);
    rt.pointer_up(pos, PointerButton::Left);

    assert_eq!(
        rt.state().clicks,
        vec![PORTAL_INPUT, PORTAL_PANEL, PORTAL_ROOT, BG_PAGE]
    );
}

#[test]
fn sub_hit_key_bubbles_through_owner_and_ancestors() {
    let mut rt = AppRuntime::new(BubbleApp, Vec2::new(600.0, 400.0));
    rt.state_mut().show_sub_hit = true;
    rt.invalidate();
    rt.frame(0.0);

    let pos = rt
        .router()
        .regions()
        .iter()
        .find(|r| r.node == SUB_HIT)
        .map(|r| r.bounds.center())
        .expect("sub-hit region must be registered in the router");
    rt.pointer_move(pos);
    rt.pointer_down(pos, PointerButton::Left);
    rt.pointer_up(pos, PointerButton::Left);

    assert!(
        rt.state().clicks.starts_with(&[SUB_HIT, SUB_WIDGET]),
        "synthetic sub-key must hit itself first, then bubble to its owner; actual path: {:?}",
        rt.state().clicks
    );
    assert!(
        rt.state().clicks.contains(&BG_PAGE),
        "sub-hit region must keep bubbling to logical ancestors; actual path: {:?}",
        rt.state().clicks
    );
}

#[test]
fn key_bubbles_before_overlay_escape_and_exposes_event_target() {
    let mut rt = AppRuntime::new(BubbleApp, Vec2::new(600.0, 400.0));
    rt.state_mut().show_portal = true;
    rt.state_mut().portal_is_boundary = true;
    rt.state_mut().stop_escape_in_input = true;
    rt.invalidate();
    rt.frame(0.0);

    rt.open_overlay(OverlayEntry {
        node: PORTAL_ROOT,
        geometry_anchor: None,
        lifecycle_anchor: None,
        exclusive_group: None,
        kind: OverlayKind::Modal,
        bounds: Rect::new(0.0, 0.0, 240.0, 140.0),
        focus_scope: Some(ScopeId::from_raw(PORTAL_ROOT)),
        pass_through_outside_pointer: false,
        anchor_clipped: false,
        prefer_native_popup: false,
        parent_overlay: None,
        default_action: unbound_input::DefaultActionPolicy::None,
        escape_policy: unbound_input::EscapePolicy::Dismiss,
        blur_on_dismiss: true,
    });
    rt.focus_node(Some(PORTAL_INPUT));
    assert_eq!(rt.context().focused_raw(), Some(PORTAL_INPUT));

    rt.key(AppKey::Escape, true, Modifiers::default());
    assert_eq!(rt.state().keys, vec![(Some(PORTAL_INPUT), AppKey::Escape)]);
    assert!(rt.overlays_mut().stack().contains(PORTAL_ROOT));

    rt.state_mut().keys.clear();
    rt.state_mut().stop_escape_in_input = false;
    rt.key(AppKey::Escape, true, Modifiers::default());
    assert_eq!(
        rt.state().keys,
        vec![
            (Some(PORTAL_INPUT), AppKey::Escape),
            (Some(PORTAL_PANEL), AppKey::Escape),
            (Some(PORTAL_ROOT), AppKey::Escape),
        ]
    );
    assert!(!rt.overlays_mut().stack().contains(PORTAL_ROOT));
}

#[test]
fn inspector_records_event_trace_when_enabled() {
    let mut rt = AppRuntime::new(BubbleApp, Vec2::new(600.0, 400.0));
    rt.state_mut().stop_at_inner_click = true;
    rt.frame(0.0);

    rt.key(AppKey::F(12), true, Modifiers::default());
    let btn_pos = Vec2::new(32.0, 32.0);
    rt.pointer_move(btn_pos);
    rt.pointer_down(btn_pos, PointerButton::Left);
    rt.pointer_up(btn_pos, PointerButton::Left);

    let trace = rt.last_event_trace().expect("event trace must be recorded");
    assert_eq!(trace.kind, "Click");
    assert_eq!(trace.path, vec![INNER_BTN]);
    assert_eq!(trace.stopped_at, Some(INNER_BTN));
}

#[test]
fn inspector_traces_key_and_wheel_after_unified_dispatch() {
    let mut rt = AppRuntime::new(BubbleApp, Vec2::new(600.0, 400.0));
    rt.frame(0.0);
    rt.key(AppKey::F(12), true, Modifiers::default());
    rt.focus_node(Some(INNER_BTN));

    rt.key(AppKey::Character('a'), true, Modifiers::default());
    assert_eq!(rt.last_event_trace().map(|t| t.kind), Some("Key"));
    assert!(rt.last_event_trace().is_some_and(|t| !t.path.is_empty()));

    rt.wheel(Vec2::new(32.0, 32.0), Vec2::new(0.0, 1.0));
    assert_eq!(rt.last_event_trace().map(|t| t.kind), Some("Wheel"));
}

const TB_BADGE: u64 = 900_001;
const TB_INPUT: u64 = 900_002;
const TB_ACTION_BTN: u64 = 900_003;
const TB_SECOND_ROOT: u64 = 900_100;
const TB_SECOND_MIN: u64 = 900_101;
const TB_SECOND_MAX: u64 = 900_102;
const TB_SECOND_CLOSE: u64 = 900_103;
const TB_MODAL_ROOT: u64 = 900_200;
const TB_MODAL_SHIELD: u64 = 900_201;

#[derive(Clone, Debug)]
struct ModalShield;

impl UiWidget for ModalShield {
    type State = ();

    const FOCUS_CONTRACT: unbound_widgets::ergonomics::FocusContract =
        unbound_widgets::ergonomics::FocusContract::OverlayHost;

    fn intrinsic_size(&self, _text_ctx: &mut TextCtx<'_>) -> Vec2 {
        Vec2::new(1000.0, 600.0)
    }

    fn emit_laid_out(
        &self,
        node: u64,
        rect: Rect,
        _control: ControlState,
        _state: &Self::State,
        _text_ctx: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        WidgetOutput {
            hit: Some(HitRegion::ui(node, 1, rect)),
            ..Default::default()
        }
    }
}

#[derive(Default)]
struct TitleBarProbe {
    block_close: bool,
    show_modal: bool,
    two_title_bars: bool,
    close_blocked: bool,
    second_close_clicked: bool,
}

struct TitleBarBubbleApp {
    block_close: bool,
}

impl TitleBarBubbleApp {
    fn new() -> Self {
        Self { block_close: false }
    }
}

impl Application for TitleBarBubbleApp {
    type State = TitleBarProbe;

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
        TitleBarProbe {
            block_close: self.block_close,
            ..Default::default()
        }
    }

    fn reduce(
        &mut self,
        state: &mut Self::State,
        event: AppEvent,
        _ctx: &mut AppContext,
    ) -> EventOutcome {
        if let AppEvent::Click { node, .. } = event {
            if node == TITLE_BAR_CLOSE_ID && state.block_close {
                state.close_blocked = true;
                return EventOutcome::stopping(DirtyFlags::NONE);
            }
            if node == TB_SECOND_CLOSE {
                state.second_close_clicked = true;
                return EventOutcome::stopping(DirtyFlags::NONE);
            }
        }
        EventOutcome::new(DirtyFlags::NONE)
    }

    fn view(&mut self, state: &Self::State, view: &mut ViewBuilder<'_>) {
        let two_title_bars = state.two_title_bars;
        let show_modal = state.show_modal;
        view.column(ui_key!("tb_bubble_page"), |col| {
            col.title_bar_custom(
                TitleBarDesc::new("Bubble Title"),
                TitleBarSlots::default()
                    .left(|left| {
                        left.badge(TB_BADGE, BadgeDesc::label("Online"));
                    })
                    .center(|center| {
                        center.text_input(TB_INPUT, TextInputDesc::text("").placeholder("Search"));
                    })
                    .actions(|actions| {
                        actions.button(TB_ACTION_BTN, ButtonDesc::label("Action"));
                    }),
            );
            if two_title_bars {
                col.title_bar_with(
                    TitleBarDesc::new("Second Bar")
                        .id(TB_SECOND_ROOT)
                        .minimize_id(TB_SECOND_MIN)
                        .maximize_id(TB_SECOND_MAX)
                        .close_id(TB_SECOND_CLOSE),
                );
            }
            if show_modal {
                let modal_desc = RawNodeDesc::container()
                    .absolute()
                    .inset(unbound_abi::Edges::all(0.0))
                    .size(1000.0, 600.0)
                    .z_index(unbound_abi::LayerDepth::from_packed(unbound_abi::PackedZ(
                        1_200,
                    )))
                    .portal_root();
                col.container(TB_MODAL_ROOT, modal_desc, |portal| {
                    portal.add_with_layout(
                        TB_MODAL_SHIELD,
                        RawNodeDesc::container()
                            .absolute()
                            .inset(unbound_abi::Edges::all(0.0))
                            .size(1000.0, 600.0),
                        ModalShield,
                    );
                });
            }
        });
    }
}

fn title_bar_blank_point(rt: &AppRuntime<TitleBarBubbleApp>) -> Vec2 {
    let badge_right = rt
        .widget_rect(TB_BADGE)
        .expect("badge must be mounted")
        .max()
        .x;
    let search_left = rt
        .widget_rect(TB_INPUT)
        .expect("search input must be mounted")
        .origin
        .x;
    assert!(
        search_left > badge_right,
        "left slot and center slot must leave a gap: badge right {badge_right}, search left {search_left}"
    );
    Vec2::new((badge_right + search_left) * 0.5, 18.0)
}

fn new_title_bar_runtime() -> AppRuntime<TitleBarBubbleApp> {
    let mut rt = AppRuntime::new(TitleBarBubbleApp::new(), Vec2::new(1000.0, 600.0));
    rt.frame(0.0);
    rt
}

#[test]
fn title_bar_blank_and_badge_bubble_into_drag_and_double_click_toggles_maximize() {
    let mut rt = new_title_bar_runtime();
    let blank = title_bar_blank_point(&rt);

    rt.pointer_down(blank, PointerButton::Left);
    assert_eq!(rt.drain_window_commands(), vec![WindowCommand::StartDrag]);
    rt.pointer_up(blank, PointerButton::Left);
    let _ = rt.drain_window_commands();

    let badge_point = rt
        .widget_rect(TB_BADGE)
        .expect("badge must be mounted")
        .center();
    rt.frame(0.05);
    rt.pointer_down(badge_point, PointerButton::Left);
    assert_eq!(rt.drain_window_commands(), vec![WindowCommand::StartDrag]);
    rt.pointer_up(badge_point, PointerButton::Left);
    let _ = rt.drain_window_commands();

    rt.frame(0.05);
    rt.pointer_down(blank, PointerButton::Left);
    let _ = rt.drain_window_commands();
    rt.pointer_up(blank, PointerButton::Left);
    rt.frame(0.05);
    rt.pointer_down(blank, PointerButton::Left);
    assert_eq!(
        rt.drain_window_commands(),
        vec![WindowCommand::ToggleMaximize],
        "double-clicking the blank title bar area must toggle maximize instead of dragging again"
    );
    rt.pointer_up(blank, PointerButton::Left);
}

#[test]
fn interactive_widgets_and_caption_buttons_do_not_emit_drag_on_press() {
    let mut rt = new_title_bar_runtime();
    let interactive_widgets = [
        ("global search input", TB_INPUT),
        ("action button", TB_ACTION_BTN),
        ("minimize button", TITLE_BAR_MINIMIZE_ID),
        ("maximize button", TITLE_BAR_MAXIMIZE_ID),
        ("close button", TITLE_BAR_CLOSE_ID),
    ];
    for (label, key) in interactive_widgets {
        let point = rt
            .widget_rect(key)
            .unwrap_or_else(|| panic!("{label} must be mounted"))
            .center();
        rt.pointer_down(point, PointerButton::Left);
        assert!(
            rt.drain_window_commands().is_empty(),
            "pressing the {label} must not emit any window command (especially not a drag)"
        );
        rt.pointer_up(point, PointerButton::Left);
        let _ = rt.drain_window_commands();
    }
}

#[test]
fn title_bar_close_requires_press_and_release_on_the_same_button() {
    let mut rt = new_title_bar_runtime();
    let blank = title_bar_blank_point(&rt);
    let close_point = rt
        .widget_rect(TITLE_BAR_CLOSE_ID)
        .expect("close button must be mounted")
        .center();

    rt.pointer_down(blank, PointerButton::Left);
    let _ = rt.drain_window_commands();
    rt.pointer_up(close_point, PointerButton::Left);
    assert!(
        !rt.drain_window_commands()
            .iter()
            .any(|cmd| matches!(cmd, WindowCommand::RequestClose | WindowCommand::Close)),
        "pressing on blank title bar space and releasing on the close button must never close the window"
    );

    rt.pointer_down(close_point, PointerButton::Left);
    let _ = rt.drain_window_commands();
    rt.pointer_up(blank, PointerButton::Left);
    assert!(
        !rt.drain_window_commands()
            .iter()
            .any(|cmd| matches!(cmd, WindowCommand::RequestClose | WindowCommand::Close)),
        "pressing the close button and releasing outside it must cancel the close"
    );
}

#[test]
fn app_can_block_close_while_minimize_still_passes_through() {
    let mut app = TitleBarBubbleApp::new();
    app.block_close = true;
    let mut rt = AppRuntime::new(app, Vec2::new(1000.0, 600.0));
    rt.frame(0.0);

    let close_point = rt
        .widget_rect(TITLE_BAR_CLOSE_ID)
        .expect("close button must be mounted")
        .center();
    rt.pointer_down(close_point, PointerButton::Left);
    rt.pointer_up(close_point, PointerButton::Left);
    assert!(
        rt.state().close_blocked,
        "the app must receive the close button Click inside reduce"
    );
    assert!(
        !rt.drain_window_commands()
            .iter()
            .any(|cmd| matches!(cmd, WindowCommand::RequestClose | WindowCommand::Close)),
        "after the app returns Propagation::Stop no close window command may be queued"
    );

    let minimize_point = rt
        .widget_rect(TITLE_BAR_MINIMIZE_ID)
        .expect("minimize button must be mounted")
        .center();
    rt.pointer_down(minimize_point, PointerButton::Left);
    rt.pointer_up(minimize_point, PointerButton::Left);
    assert_eq!(
        rt.drain_window_commands(),
        vec![WindowCommand::Minimize],
        "an unblocked minimize button must fall back to the bubbling default and emit Minimize"
    );
}

#[test]
fn modal_overlay_blocks_caption_buttons_from_responding() {
    let mut rt = new_title_bar_runtime();
    let minimize_point = rt
        .widget_rect(TITLE_BAR_MINIMIZE_ID)
        .expect("minimize button must be mounted")
        .center();

    rt.pointer_down(minimize_point, PointerButton::Left);
    rt.pointer_up(minimize_point, PointerButton::Left);
    assert_eq!(rt.drain_window_commands(), vec![WindowCommand::Minimize]);

    rt.state_mut().show_modal = true;
    rt.invalidate();
    rt.frame(0.016);
    rt.pointer_down(minimize_point, PointerButton::Left);
    rt.pointer_up(minimize_point, PointerButton::Left);
    assert!(
        rt.drain_window_commands().is_empty(),
        "with a modal overlay in place, clicking the top-right corner must not leak into window commands"
    );
}

#[test]
fn multiple_title_bars_hit_independently_and_route_custom_close_keys() {
    let mut rt = new_title_bar_runtime();
    rt.state_mut().two_title_bars = true;
    rt.invalidate();
    rt.frame(0.016);

    let second_close_point = rt
        .widget_rect(TB_SECOND_CLOSE)
        .expect("second title bar close button must be mounted")
        .center();
    rt.pointer_down(second_close_point, PointerButton::Left);
    rt.pointer_up(second_close_point, PointerButton::Left);
    assert!(rt.state().second_close_clicked);
    assert!(
        rt.drain_window_commands().is_empty(),
        "the app already blocked the second title bar close, so no Close may be emitted"
    );

    let first_close_point = rt
        .widget_rect(TITLE_BAR_CLOSE_ID)
        .expect("first title bar close button must be mounted")
        .center();
    rt.pointer_down(first_close_point, PointerButton::Left);
    rt.pointer_up(first_close_point, PointerButton::Left);
    assert_eq!(
        rt.drain_window_commands(),
        vec![WindowCommand::RequestClose]
    );

    let second_bar_y = rt
        .widget_rect(TB_SECOND_MIN)
        .expect("second title bar minimize button must be mounted")
        .center()
        .y;
    let second_bar_blank = Vec2::new(300.0, second_bar_y);
    rt.pointer_down(second_bar_blank, PointerButton::Left);
    assert_eq!(rt.drain_window_commands(), vec![WindowCommand::StartDrag]);
    rt.pointer_up(second_bar_blank, PointerButton::Left);
}

#[test]
fn custom_title_bar_software_drag_emits_drag_start_on_root_key() {
    const CUSTOM_SOFT_TB_ROOT: u64 = 900_300;
    const CUSTOM_SOFT_TB_BADGE: u64 = 900_301;
    const CUSTOM_SOFT_TB_INPUT: u64 = 900_302;
    const CUSTOM_SOFT_TB_ACTION: u64 = 900_303;
    const CUSTOM_SOFT_TB_CLOSE: u64 = 900_304;

    #[derive(Default)]
    struct SoftDragProbe {
        drag_starts: Vec<u64>,
        drags: Vec<u64>,
        drag_ends: Vec<u64>,
    }

    struct SoftDragTitleBarApp;

    impl Application for SoftDragTitleBarApp {
        type State = SoftDragProbe;

        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
            SoftDragProbe::default()
        }

        fn reduce(
            &mut self,
            state: &mut Self::State,
            event: AppEvent,
            _ctx: &mut AppContext,
        ) -> EventOutcome {
            match event {
                AppEvent::DragStart { node, .. } => state.drag_starts.push(node),
                AppEvent::Drag { node, .. } => state.drags.push(node),
                AppEvent::DragEnd { node, .. } => state.drag_ends.push(node),
                _ => {}
            }
            EventOutcome::new(DirtyFlags::NONE)
        }

        fn view(&mut self, _state: &Self::State, view: &mut ViewBuilder<'_>) {
            view.column(ui_key!("custom_soft_tb_page"), |col| {
                col.title_bar_custom(
                    TitleBarDesc::new("Custom Soft Drag")
                        .id(CUSTOM_SOFT_TB_ROOT)
                        .close_id(CUSTOM_SOFT_TB_CLOSE)
                        .software_drag(true),
                    TitleBarSlots::default()
                        .left(|left| {
                            left.badge(CUSTOM_SOFT_TB_BADGE, BadgeDesc::label("Online"));
                        })
                        .center(|center| {
                            center.text_input(
                                CUSTOM_SOFT_TB_INPUT,
                                TextInputDesc::text("").placeholder("Search"),
                            );
                        })
                        .actions(|actions| {
                            actions.button(CUSTOM_SOFT_TB_ACTION, ButtonDesc::label("Action"));
                        }),
                );
            });
        }
    }

    let mut rt = AppRuntime::new(SoftDragTitleBarApp, Vec2::new(1000.0, 600.0));
    rt.frame(0.0);

    let badge_right = rt
        .widget_rect(CUSTOM_SOFT_TB_BADGE)
        .expect("badge must be mounted")
        .max()
        .x;
    let search_left = rt
        .widget_rect(CUSTOM_SOFT_TB_INPUT)
        .expect("search input must be mounted")
        .origin
        .x;
    assert!(
        search_left > badge_right,
        "left slot and center slot must leave a blank drag gap"
    );
    let blank = Vec2::new((badge_right + search_left) * 0.5, 18.0);

    rt.pointer_down(blank, PointerButton::Left);
    assert!(
        !rt.drain_window_commands()
            .contains(&WindowCommand::StartDrag),
        "software_drag(true) must not emit WindowCommand::StartDrag"
    );

    let drag_start_pos = Vec2::new(blank.x + 24.0, blank.y + 12.0);
    rt.pointer_move(drag_start_pos);
    assert_eq!(
        rt.state().drag_starts,
        vec![CUSTOM_SOFT_TB_ROOT],
        "DragStart must fire with node == root_key"
    );

    let drag_move_pos = Vec2::new(blank.x + 48.0, blank.y + 24.0);
    rt.pointer_move(drag_move_pos);
    assert!(
        rt.state().drags.contains(&CUSTOM_SOFT_TB_ROOT),
        "Drag must fire with node == root_key"
    );

    rt.pointer_up(drag_move_pos, PointerButton::Left);
    assert_eq!(
        rt.state().drag_ends,
        vec![CUSTOM_SOFT_TB_ROOT],
        "DragEnd must fire with node == root_key"
    );

    let close_point = rt
        .widget_rect(CUSTOM_SOFT_TB_CLOSE)
        .expect("close button must be mounted")
        .center();
    rt.pointer_down(close_point, PointerButton::Left);
    rt.pointer_up(close_point, PointerButton::Left);
    assert_eq!(
        rt.drain_window_commands(),
        vec![WindowCommand::RequestClose]
    );
}

#[test]
fn window_initial_cursor_is_default() {
    struct EmptyApp;

    impl Application for EmptyApp {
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
            ui.container(
                1,
                RawNodeDesc::container()
                    .width(Dim::percent(100.0))
                    .height(Dim::percent(100.0)),
                |_| {},
            );
        }
    }

    let rt = AppRuntime::new(EmptyApp, Vec2::new(400.0, 300.0));
    assert_eq!(rt.cursor(), unbound_input::CursorKind::Default);
}

#[test]
fn cross_child_double_click_bubbles_while_isolated_control_stops() {
    const ROW_KEY: u64 = 9_100;
    const CHILD_A_KEY: u64 = 9_101;
    const CHILD_B_KEY: u64 = 9_102;
    const ISOLATED_BTN_KEY: u64 = 9_103;

    #[derive(Default)]
    struct DblClickState {
        swapped: bool,
        row_double_clicks: usize,
        btn_double_clicks: usize,
    }

    struct DblClickApp;

    impl Application for DblClickApp {
        type State = DblClickState;

        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
            DblClickState::default()
        }

        fn reduce(
            &mut self,
            state: &mut Self::State,
            event: AppEvent,
            _ctx: &mut AppContext,
        ) -> EventOutcome {
            match event {
                AppEvent::Click { node, .. } if node == CHILD_A_KEY => {
                    state.swapped = true;
                    EventOutcome::stopping(DirtyFlags::ALL)
                }
                AppEvent::DoubleClick { node, .. } if node == ROW_KEY => {
                    state.row_double_clicks += 1;
                    EventOutcome::stopping(DirtyFlags::PAINT)
                }
                AppEvent::DoubleClick { node, .. } if node == ISOLATED_BTN_KEY => {
                    state.btn_double_clicks += 1;
                    EventOutcome::new(DirtyFlags::PAINT)
                }
                _ => EventOutcome::new(DirtyFlags::NONE),
            }
        }

        fn view(&mut self, state: &Self::State, ui: &mut ViewBuilder<'_>) {
            ui.container(
                ROW_KEY,
                RawNodeDesc::container()
                    .row()
                    .width(Dim::px(320.0))
                    .height(Dim::px(48.0))
                    .flags(unbound_abi::NodeFlags::INTERACTIVE),
                |row| {
                    let active_child = if state.swapped {
                        CHILD_B_KEY
                    } else {
                        CHILD_A_KEY
                    };
                    row.container(
                        active_child,
                        RawNodeDesc::container()
                            .width(Dim::px(160.0))
                            .height(Dim::px(48.0))
                            .flags(unbound_abi::NodeFlags::INTERACTIVE),
                        |_| {},
                    );
                    row.add_with_layout(
                        ISOLATED_BTN_KEY,
                        RawNodeDesc::container()
                            .width(Dim::px(80.0))
                            .height(Dim::px(32.0))
                            .flags(
                                unbound_abi::NodeFlags::INTERACTIVE
                                    | unbound_abi::NodeFlags::FOCUSABLE,
                            ),
                        ButtonDesc::new(Rect::ZERO, "Action"),
                    );
                },
            );
        }
    }

    let mut rt = AppRuntime::new(DblClickApp, Vec2::new(400.0, 200.0));
    rt.frame(0.0);

    let child_a_center = rt
        .widget_rect(CHILD_A_KEY)
        .expect("child A must be mounted")
        .center();
    rt.pointer_down(child_a_center, PointerButton::Left);
    rt.pointer_up(child_a_center, PointerButton::Left);
    rt.frame(0.016);
    assert!(rt.state().swapped, "first click must swap active child");

    rt.pointer_down(child_a_center, PointerButton::Left);
    rt.pointer_up(child_a_center, PointerButton::Left);
    assert_eq!(
        rt.state().row_double_clicks,
        1,
        "second click on sibling child must still bubble DoubleClick to row"
    );

    let btn_center = rt
        .widget_rect(ISOLATED_BTN_KEY)
        .expect("isolated button must be mounted")
        .center();
    rt.frame(0.6);
    rt.pointer_down(btn_center, PointerButton::Left);
    rt.pointer_up(btn_center, PointerButton::Left);
    rt.frame(0.05);
    rt.pointer_down(btn_center, PointerButton::Left);
    rt.pointer_up(btn_center, PointerButton::Left);
    assert_eq!(
        rt.state().btn_double_clicks,
        1,
        "isolated button should receive its own DoubleClick"
    );
    assert_eq!(
        rt.state().row_double_clicks,
        1,
        "isolated button DoubleClick must not bubble to row"
    );
}

#[test]
fn pointer_down_child_rebuild_preserves_first_double_click() {
    const LIST_KEY: u64 = 9_200;
    const ROW_A_KEY: u64 = 9_201;
    const ROW_B_KEY: u64 = 9_202;
    const LEAF_A_KEY: u64 = 9_203;
    const LEAF_B_KEY: u64 = 9_204;
    const CHECKBOX_KEY: u64 = 9_205;

    #[derive(Default)]
    struct RebuildDoubleClickState {
        selected_a: bool,
        row_a_clicks: usize,
        row_a_double_clicks: usize,
        list_clicks: usize,
        checkbox_checked: bool,
    }

    struct RebuildDoubleClickApp;

    impl Application for RebuildDoubleClickApp {
        type State = RebuildDoubleClickState;

        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
            RebuildDoubleClickState::default()
        }

        fn reduce(
            &mut self,
            state: &mut Self::State,
            event: AppEvent,
            _ctx: &mut AppContext,
        ) -> EventOutcome {
            match event {
                AppEvent::PointerDown {
                    target: Some(node),
                    button: PointerButton::Left,
                    ..
                } if node == ROW_A_KEY && !state.selected_a => {
                    state.selected_a = true;
                    EventOutcome::new(DirtyFlags::ALL)
                }
                AppEvent::Click { node, .. } if node == ROW_A_KEY => {
                    state.row_a_clicks += 1;
                    EventOutcome::stopping(DirtyFlags::PAINT)
                }
                AppEvent::Click { node, .. } if node == LIST_KEY => {
                    state.list_clicks += 1;
                    EventOutcome::new(DirtyFlags::NONE)
                }
                AppEvent::Click { node, .. } if node == CHECKBOX_KEY => {
                    state.checkbox_checked = !state.checkbox_checked;
                    EventOutcome::stopping(DirtyFlags::ALL)
                }
                AppEvent::DoubleClick { node, .. } if node == ROW_A_KEY => {
                    state.row_a_double_clicks += 1;
                    EventOutcome::stopping(DirtyFlags::PAINT)
                }
                _ => EventOutcome::new(DirtyFlags::NONE),
            }
        }

        fn view(&mut self, state: &Self::State, ui: &mut ViewBuilder<'_>) {
            ui.container(
                LIST_KEY,
                RawNodeDesc::container()
                    .column()
                    .width(Dim::px(360.0))
                    .height(Dim::px(120.0))
                    .flags(unbound_abi::NodeFlags::INTERACTIVE),
                |list| {
                    list.container(
                        ROW_A_KEY,
                        RawNodeDesc::container()
                            .row()
                            .width(Dim::px(360.0))
                            .height(Dim::px(48.0))
                            .flags(unbound_abi::NodeFlags::INTERACTIVE),
                        |row| {
                            let active_leaf = if state.selected_a {
                                LEAF_B_KEY
                            } else {
                                LEAF_A_KEY
                            };
                            row.container(
                                active_leaf,
                                RawNodeDesc::container()
                                    .width(Dim::px(200.0))
                                    .height(Dim::px(48.0))
                                    .flags(unbound_abi::NodeFlags::INTERACTIVE),
                                |_| {},
                            );
                            row.add_with_layout(
                                CHECKBOX_KEY,
                                RawNodeDesc::container()
                                    .width(Dim::px(80.0))
                                    .height(Dim::px(32.0))
                                    .flags(
                                        unbound_abi::NodeFlags::INTERACTIVE
                                            | unbound_abi::NodeFlags::FOCUSABLE,
                                    ),
                                unbound_widgets::CheckboxDesc::new(Rect::ZERO, "Select")
                                    .checked(state.checkbox_checked),
                            );
                        },
                    );
                    list.container(
                        ROW_B_KEY,
                        RawNodeDesc::container()
                            .row()
                            .width(Dim::px(360.0))
                            .height(Dim::px(48.0))
                            .flags(unbound_abi::NodeFlags::INTERACTIVE),
                        |_| {},
                    );
                },
            );
        }
    }

    let mut rt = AppRuntime::new(RebuildDoubleClickApp, Vec2::new(400.0, 200.0));
    rt.frame(0.0);

    let leaf_pos = rt
        .widget_rect(LEAF_A_KEY)
        .expect("leaf A must be mounted")
        .center();
    rt.pointer_down(leaf_pos, PointerButton::Left);
    rt.frame(0.016);
    assert!(
        rt.state().selected_a,
        "PointerDown must select row A and swap leaf"
    );
    rt.pointer_up(leaf_pos, PointerButton::Left);
    assert_eq!(
        rt.state().row_a_clicks,
        1,
        "first click must still reach row A after PointerDown child rebuild"
    );

    rt.frame(0.05);
    rt.pointer_down(leaf_pos, PointerButton::Left);
    rt.pointer_up(leaf_pos, PointerButton::Left);
    assert_eq!(
        rt.state().row_a_double_clicks,
        1,
        "first double-click must open row A without requiring a second double-click"
    );

    let row_b_pos = rt
        .widget_rect(ROW_B_KEY)
        .expect("row B must be mounted")
        .center();
    rt.frame(0.6);
    rt.pointer_down(leaf_pos, PointerButton::Left);
    rt.pointer_up(row_b_pos, PointerButton::Left);
    assert_eq!(
        rt.state().list_clicks,
        0,
        "sliding release onto sibling row must not synthesize container click"
    );

    let cb_pos = rt
        .widget_rect(CHECKBOX_KEY)
        .expect("checkbox must be mounted")
        .center();
    rt.frame(0.6);
    rt.pointer_down(cb_pos, PointerButton::Left);
    rt.pointer_up(cb_pos, PointerButton::Left);
    rt.frame(0.05);
    rt.pointer_down(cb_pos, PointerButton::Left);
    rt.pointer_up(cb_pos, PointerButton::Left);
    assert_eq!(
        rt.state().row_a_double_clicks,
        1,
        "double-clicking nested checkbox must not bubble DoubleClick to row A"
    );
}

#[test]
fn pointer_event_click_after_pointer_down_rebuild_does_not_suppress_double_click() {
    const ROW_KEY: u64 = 9_300;
    const LEAF_A_KEY: u64 = 9_301;
    const LEAF_B_KEY: u64 = 9_302;

    #[derive(Default)]
    struct DirectClickState {
        selected: bool,
        clicks: usize,
        double_clicks: usize,
    }

    struct DirectClickApp;

    impl Application for DirectClickApp {
        type State = DirectClickState;

        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
            DirectClickState::default()
        }

        fn reduce(
            &mut self,
            state: &mut Self::State,
            event: AppEvent,
            _ctx: &mut AppContext,
        ) -> EventOutcome {
            match event {
                AppEvent::PointerDown {
                    target: Some(node),
                    button: PointerButton::Left,
                    ..
                } if node == ROW_KEY && !state.selected => {
                    state.selected = true;
                    EventOutcome::new(DirtyFlags::ALL)
                }
                AppEvent::Click { node, .. } if node == ROW_KEY => {
                    state.clicks += 1;
                    EventOutcome::stopping(DirtyFlags::PAINT)
                }
                AppEvent::DoubleClick { node, .. } if node == ROW_KEY => {
                    state.double_clicks += 1;
                    EventOutcome::stopping(DirtyFlags::PAINT)
                }
                _ => EventOutcome::new(DirtyFlags::NONE),
            }
        }

        fn view(&mut self, state: &Self::State, ui: &mut ViewBuilder<'_>) {
            ui.container(
                ROW_KEY,
                RawNodeDesc::container()
                    .row()
                    .width(Dim::px(240.0))
                    .height(Dim::px(40.0))
                    .flags(unbound_abi::NodeFlags::INTERACTIVE),
                |row| {
                    let leaf = if state.selected {
                        LEAF_B_KEY
                    } else {
                        LEAF_A_KEY
                    };
                    row.container(
                        leaf,
                        RawNodeDesc::container()
                            .width(Dim::px(240.0))
                            .height(Dim::px(40.0))
                            .flags(unbound_abi::NodeFlags::INTERACTIVE),
                        |_| {},
                    );
                },
            );
        }
    }

    let mut rt = AppRuntime::new(DirectClickApp, Vec2::new(320.0, 120.0));
    rt.frame(0.0);

    let pos = rt
        .widget_rect(LEAF_A_KEY)
        .expect("leaf A must be mounted")
        .center();
    rt.pointer_down(pos, PointerButton::Left);
    rt.frame(0.016);
    assert!(rt.state().selected);
    rt.pointer_up(pos, PointerButton::Left);
    assert_eq!(rt.state().clicks, 1);

    rt.frame(0.05);
    rt.pointer_down(pos, PointerButton::Left);
    rt.pointer_up(pos, PointerButton::Left);
    assert_eq!(rt.state().double_clicks, 1);
}

#[test]
fn idle_wake_sync_wall_clock_preserves_first_double_click_without_double_advancing_time() {
    const ITEM_KEY: u64 = 0x5101;

    struct FolderDoubleClickApp;

    #[derive(Default)]
    struct FolderDoubleClickState {
        clicks: usize,
        double_clicks: usize,
        drags: usize,
    }

    impl Application for FolderDoubleClickApp {
        type State = FolderDoubleClickState;

        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
            Self::State::default()
        }

        fn reduce(
            &mut self,
            state: &mut Self::State,
            event: AppEvent,
            _ctx: &mut AppContext,
        ) -> EventOutcome {
            match event {
                AppEvent::Click { node: ITEM_KEY, .. } => {
                    state.clicks += 1;
                    EventOutcome::stopping(DirtyFlags::PAINT)
                }
                AppEvent::DoubleClick { node: ITEM_KEY, .. } => {
                    state.double_clicks += 1;
                    EventOutcome::stopping(DirtyFlags::PAINT)
                }
                AppEvent::DragStart { node: ITEM_KEY, .. } => {
                    state.drags += 1;
                    EventOutcome::stopping(DirtyFlags::PAINT)
                }
                _ => EventOutcome::new(DirtyFlags::NONE),
            }
        }

        fn view(&mut self, _state: &Self::State, view: &mut ViewBuilder<'_>) {
            view.container(
                ITEM_KEY,
                RawNodeDesc::container()
                    .width(Dim::px(240.0))
                    .height(Dim::px(48.0))
                    .flags(unbound_abi::NodeFlags::INTERACTIVE),
                |_| {},
            );
        }
    }

    let mut rt = AppRuntime::new(FolderDoubleClickApp, Vec2::new(320.0, 120.0));
    rt.frame(0.0);
    let pos = rt
        .widget_rect(ITEM_KEY)
        .expect("item must be mounted")
        .center();

    rt.sync_wall_clock(2.5);
    rt.pointer_down(pos, PointerButton::Left);
    let _ = rt.tick_with_clock(1.0 / 60.0, 2.51);
    rt.frame(0.0);
    assert!(
        (rt.context().time - 2.51).abs() < 1e-4,
        "tick_with_clock must not double-count wall clock already synced on input: {}",
        rt.context().time
    );

    rt.sync_wall_clock(0.04);
    rt.pointer_up(pos, PointerButton::Left);
    assert_eq!(rt.state().clicks, 1);

    rt.sync_wall_clock(0.12);
    rt.pointer_down(pos, PointerButton::Left);
    rt.pointer_move(pos + Vec2::new(3.4, 0.0));
    rt.sync_wall_clock(0.03);
    rt.pointer_up(pos + Vec2::new(3.4, 0.0), PointerButton::Left);

    assert_eq!(
        rt.state().drags,
        0,
        "sub-double-click-slop jitter on second click must not turn into drag"
    );
    assert_eq!(
        rt.state().double_clicks,
        1,
        "first double-click after >0.5s idle must fire reliably"
    );
}
