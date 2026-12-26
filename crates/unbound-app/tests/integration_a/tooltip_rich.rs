use unbound_app::prelude::*;
use unbound_input::PointerButton;
use unbound_widgets::button::emit_button;
use unbound_widgets::kbd::{KbdDesc, KbdSize, emit_kbd};

const ANCHOR_BTN: u64 = 3001;
const UNDERLYING_BTN: u64 = 3002;
const RICH_TOOLTIP_KEY: u64 = 3010;
const INNER_ROGUE_BTN: u64 = 3011;
const INNER_KBD_KEY: u64 = 3012;
const PLAIN_TOOLTIP_KEY: u64 = 3020;

struct RichTooltipAppState {
    show_anchor: bool,
    show_tooltip: bool,
    underlying_clicks: u32,
}

#[derive(Default)]
struct RichTooltipApp;

impl Application for RichTooltipApp {
    type State = RichTooltipAppState;

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
        RichTooltipAppState {
            show_anchor: true,
            show_tooltip: true,
            underlying_clicks: 0,
        }
    }

    fn reduce(
        &mut self,
        state: &mut Self::State,
        event: AppEvent,
        _ctx: &mut AppContext,
    ) -> EventOutcome {
        match event {
            AppEvent::Click { node, .. } if node == UNDERLYING_BTN => {
                state.underlying_clicks += 1;
                EventOutcome::new(DirtyFlags::PAINT)
            }
            _ => EventOutcome::new(DirtyFlags::NONE),
        }
    }

    fn view(&mut self, state: &Self::State, view: &mut ViewBuilder) {
        let viewport = Rect::new(0.0, 0.0, 800.0, 600.0);
        let anchor_rect = Rect::new(200.0, 260.0, 120.0, 32.0);
        let underlying_rect = Rect::new(160.0, 180.0, 200.0, 76.0);

        if state.show_anchor {
            view.container(
                ui_key!("anchor_slot"),
                RawNodeDesc::container().absolute().bounds(
                    anchor_rect.origin.x,
                    anchor_rect.origin.y,
                    anchor_rect.width(),
                    anchor_rect.height(),
                ),
                |c| {
                    c.button(ANCHOR_BTN, ButtonDesc::label("Trigger"));
                },
            );
        }

        let underlying_desc = ButtonDesc::new(underlying_rect, "Underlying");
        let underlying_ctrl = view.ctx.control_state(UNDERLYING_BTN, false, false);
        view.push(
            UNDERLYING_BTN,
            emit_button(UNDERLYING_BTN, &underlying_desc, underlying_ctrl, &mut []),
        );

        if state.show_tooltip {
            let desc = TooltipDesc::rich(anchor_rect, viewport, Vec2::new(180.0, 56.0))
                .with_label("Command Palette Ctrl+K")
                .with_placement(Placement::Top);
            let kbd_origin = desc.content_rect().origin;
            view.tooltip_with(RICH_TOOLTIP_KEY, ANCHOR_BTN, desc, |tip| {
                tip.text_primary(ui_key!("tip_title"), "Command Palette", 12.0, 600);
                let kbd = KbdDesc::sized_at(kbd_origin, "Ctrl", KbdSize::Sm);
                tip.push(
                    INNER_KBD_KEY,
                    emit_kbd(INNER_KBD_KEY, &kbd, ControlState::default(), &[]),
                );
                tip.button(INNER_ROGUE_BTN, ButtonDesc::label("Must Not Focus"));
            });
        }

        view.tooltip(
            PLAIN_TOOLTIP_KEY,
            TooltipDesc::labeled(
                Rect::new(500.0, 260.0, 80.0, 32.0),
                viewport,
                "Plain text tooltip",
            ),
        );
    }
}

#[test]
fn tooltip_with_mounts_tooltip_overlay_and_keeps_pointer_passthrough_and_non_focusable() {
    let mut rt = AppRuntime::new(RichTooltipApp, Vec2::new(800.0, 600.0));
    rt.frame(0.0);

    let entry = rt
        .overlays()
        .stack()
        .entries()
        .iter()
        .find(|e| e.node == RICH_TOOLTIP_KEY)
        .expect("rich tooltip should be mounted on OverlayStack");
    assert_eq!(entry.kind, OverlayKind::Tooltip);
    assert_eq!(entry.geometry_anchor, Some(ANCHOR_BTN));
    assert_eq!(entry.lifecycle_anchor, Some(ANCHOR_BTN));
    assert!(!rt.overlays().is_modal_active());

    let probe = entry.bounds.center();
    rt.pointer_move(probe);
    assert_eq!(
        rt.context().hovered,
        Some(UNDERLYING_BTN),
        "pointer inside tooltip bounds must pass through to underlying widget"
    );
    rt.pointer_down(probe, PointerButton::Left);
    rt.pointer_up(probe, PointerButton::Left);
    assert_eq!(
        rt.state().underlying_clicks,
        1,
        "clicking through tooltip must still activate the underlying button"
    );

    for _ in 0..6 {
        rt.key(AppKey::Tab, true, Modifiers::default());
        let focused = rt.context().focused_raw();
        assert_ne!(focused, Some(RICH_TOOLTIP_KEY));
        assert_ne!(focused, Some(INNER_ROGUE_BTN));
        assert_ne!(focused, Some(INNER_KBD_KEY));
        assert!(
            matches!(focused, Some(ANCHOR_BTN) | Some(UNDERLYING_BTN)),
            "unexpected focused node: {focused:?}"
        );
    }

    rt.state_mut().show_anchor = false;
    rt.frame(1.0 / 60.0);
    assert!(
        !rt.overlays().stack().contains(RICH_TOOLTIP_KEY),
        "tooltip overlay should be pruned when its anchor vanishes"
    );
}

const MANAGED_BTN_A: u64 = 3101;
const MANAGED_BTN_B: u64 = 3102;

struct ManagedTooltipState {
    rich_builds: std::rc::Rc<std::cell::Cell<u32>>,
}

#[derive(Default)]
struct ManagedTooltipApp;

impl Application for ManagedTooltipApp {
    type State = ManagedTooltipState;

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
        ManagedTooltipState {
            rich_builds: std::rc::Rc::new(std::cell::Cell::new(0)),
        }
    }

    fn reduce(
        &mut self,
        _state: &mut Self::State,
        _event: AppEvent,
        _ctx: &mut AppContext,
    ) -> EventOutcome {
        EventOutcome::new(DirtyFlags::NONE)
    }

    fn view(&mut self, state: &Self::State, view: &mut ViewBuilder) {
        let viewport = Rect::new(0.0, 0.0, 800.0, 600.0);
        let rect_a = Rect::new(80.0, 200.0, 100.0, 32.0);
        let rect_b = Rect::new(220.0, 200.0, 100.0, 32.0);

        view.container(
            ui_key!("managed_slot_a"),
            RawNodeDesc::container().absolute().bounds(
                rect_a.origin.x,
                rect_a.origin.y,
                rect_a.width(),
                rect_a.height(),
            ),
            |c| {
                c.button(MANAGED_BTN_A, ButtonDesc::label("Action A"));
            },
        );

        view.container(
            ui_key!("managed_slot_b"),
            RawNodeDesc::container().absolute().bounds(
                rect_b.origin.x,
                rect_b.origin.y,
                rect_b.width(),
                rect_b.height(),
            ),
            |c| {
                c.button(MANAGED_BTN_B, ButtonDesc::label("Action B"));
            },
        );

        view.tooltip_for(
            MANAGED_BTN_A,
            TooltipDesc::labeled(rect_a, viewport, "Tooltip A"),
        );

        let builds = std::rc::Rc::clone(&state.rich_builds);
        let rich_desc =
            TooltipDesc::rich(rect_b, viewport, Vec2::new(140.0, 32.0)).with_label("Tooltip B");
        view.tooltip_for_with(MANAGED_BTN_B, rich_desc, move |tip| {
            builds.set(builds.get() + 1);
            tip.text_primary(ui_key!("managed_b_title"), "Tooltip B", 12.0, 600);
        });
    }
}

#[test]
fn managed_tooltip_waits_for_timer_wake_uses_warmup_and_builds_rich_lazily() {
    let mut rt = AppRuntime::new(ManagedTooltipApp, Vec2::new(800.0, 600.0));
    rt.frame(0.0);

    assert_eq!(rt.active_managed_tooltip(), None);
    assert_eq!(rt.state().rich_builds.get(), 0);
    assert!(rt.next_wake_in().is_none());

    rt.pointer_move(Vec2::new(120.0, 216.0));
    assert_eq!(rt.active_managed_tooltip(), None);
    let wake = rt
        .next_wake_in()
        .expect("hovering a managed tooltip anchor must schedule TimerQueue wake");
    assert!(wake >= std::time::Duration::from_millis(390));
    assert!(wake <= std::time::Duration::from_millis(410));

    let dirty = rt.tick_with_clock(0.1, 0.4);
    assert_ne!(dirty, DirtyFlags::NONE);
    assert_eq!(rt.active_managed_tooltip(), Some(MANAGED_BTN_A));
    rt.frame(0.0);
    assert!(
        rt.overlays()
            .stack()
            .entries()
            .iter()
            .any(|e| e.kind == OverlayKind::Tooltip && e.geometry_anchor == Some(MANAGED_BTN_A))
    );
    assert_eq!(rt.state().rich_builds.get(), 0);

    rt.pointer_move(Vec2::new(260.0, 216.0));
    assert_eq!(rt.active_managed_tooltip(), Some(MANAGED_BTN_B));
    rt.frame(0.0);
    assert_eq!(rt.state().rich_builds.get(), 1);

    rt.wheel(Vec2::new(260.0, 216.0), Vec2::new(0.0, -1.0));
    assert_eq!(rt.active_managed_tooltip(), None);
}

#[test]
fn managed_tooltip_keyboard_focus_shows_immediately_and_escape_suppresses_reopen() {
    let mut rt = AppRuntime::new(ManagedTooltipApp, Vec2::new(800.0, 600.0));
    rt.frame(0.0);

    rt.key(AppKey::Tab, true, Modifiers::default());
    assert_eq!(rt.context().focused_raw(), Some(MANAGED_BTN_A));
    assert!(
        rt.focus()
            .focus_visual(unbound_input::FocusId::new(MANAGED_BTN_A))
            .show_focus_ring
    );
    assert_eq!(rt.active_managed_tooltip(), Some(MANAGED_BTN_A));

    rt.key(AppKey::Enter, true, Modifiers::default());
    assert_eq!(rt.active_managed_tooltip(), None);
    rt.frame(0.0);
    assert_eq!(rt.active_managed_tooltip(), None);

    rt.key(AppKey::Tab, true, Modifiers::default());
    assert_eq!(rt.context().focused_raw(), Some(MANAGED_BTN_B));
    assert_eq!(rt.active_managed_tooltip(), Some(MANAGED_BTN_B));

    rt.set_window_focused(false);
    assert_eq!(rt.active_managed_tooltip(), None);
}
