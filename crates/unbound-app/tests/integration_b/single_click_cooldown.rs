use unbound_app::{
    AppContext, AppEvent, AppRuntime, Application, DirtyFlags, EventOutcome, FlyoutDesc,
    FlyoutSizing, Modifiers, ViewBuilder,
};
use unbound_input::{CommandMeta, DefaultBinding, InputChord, MouseButton, PointerButton};
use unbound_math::{Rect, Vec2};
use unbound_widgets::overlay::Placement;
use unbound_widgets::{ButtonDesc, OverlayMotionKind};

const TRIGGER_BTN_KEY: u64 = 81_001;
const POPOVER_KEY: u64 = 81_002;
const POPOVER_BODY_KEY: u64 = 81_003;

#[derive(Default)]
struct CooldownTestApp {
    open_popover_on_click: bool,
    popover_open: bool,
    left_downs: usize,
    left_ups: usize,
    right_downs: usize,
    right_ups: usize,
    clicks: Vec<(u64, u8)>,
    double_clicks: Vec<u64>,
    overlay_dismissals: Vec<u64>,
    shortcut_hits: usize,
}

impl Application for CooldownTestApp {
    type State = ();

    fn init(&mut self, _ctx: &mut AppContext) {}

    fn view(&mut self, _state: &Self::State, ui: &mut ViewBuilder<'_>) {
        ui.button(
            TRIGGER_BTN_KEY,
            ButtonDesc::new(Rect::new(40.0, 40.0, 120.0, 36.0), "Trigger"),
        );
        if self.popover_open {
            ui.flyout_simple(
                POPOVER_KEY,
                FlyoutDesc::anchored(TRIGGER_BTN_KEY, Placement::BottomStart)
                    .with_sizing(FlyoutSizing::fixed(200.0, 120.0))
                    .with_motion(OverlayMotionKind::None),
                |pop| {
                    pop.spacer(POPOVER_BODY_KEY);
                },
            );
        }
    }

    fn reduce(
        &mut self,
        _state: &mut Self::State,
        event: AppEvent,
        _ctx: &mut AppContext,
    ) -> EventOutcome {
        match event {
            AppEvent::PointerDown {
                button: PointerButton::Left,
                ..
            } => {
                self.left_downs += 1;
                EventOutcome::new(DirtyFlags::NONE)
            }
            AppEvent::PointerUp {
                button: PointerButton::Left,
                ..
            } => {
                self.left_ups += 1;
                EventOutcome::new(DirtyFlags::NONE)
            }
            AppEvent::PointerDown {
                button: PointerButton::Right,
                ..
            } => {
                self.right_downs += 1;
                EventOutcome::new(DirtyFlags::NONE)
            }
            AppEvent::PointerUp {
                button: PointerButton::Right,
                ..
            } => {
                self.right_ups += 1;
                EventOutcome::new(DirtyFlags::NONE)
            }
            AppEvent::Click { node, count, .. } => {
                self.clicks.push((node, count));
                if self.open_popover_on_click && node == TRIGGER_BTN_KEY {
                    self.popover_open = true;
                    return EventOutcome::new(DirtyFlags::ALL);
                }
                EventOutcome::new(DirtyFlags::PAINT)
            }
            AppEvent::DoubleClick { node, .. } => {
                self.double_clicks.push(node);
                EventOutcome::new(DirtyFlags::PAINT)
            }
            AppEvent::OverlayDismissed { node } => {
                self.overlay_dismissals.push(node);
                if node == POPOVER_KEY {
                    self.popover_open = false;
                }
                EventOutcome::new(DirtyFlags::ALL)
            }
            AppEvent::Command { id, .. } if id.as_str() == "test.ctrl_left_action" => {
                self.shortcut_hits += 1;
                EventOutcome::new(DirtyFlags::PAINT)
            }
            _ => EventOutcome::new(DirtyFlags::NONE),
        }
    }
}

#[test]
fn single_click_cooldown_filters_chatter_preserves_double_click_and_hot_updates() {
    let mut rt = AppRuntime::new(CooldownTestApp::default(), Vec2::new(640.0, 400.0));
    assert_eq!(rt.single_click_cooldown_ms(), 0);
    assert_eq!(rt.context().single_click_cooldown_ms(), 0);
    let _ = rt.frame(0.016);

    let btn_center = rt
        .widget_rect(TRIGGER_BTN_KEY)
        .expect("trigger button rect must exist")
        .center();

    let _ = rt.pointer_down(btn_center, PointerButton::Left);
    let _ = rt.pointer_up(btn_center, PointerButton::Left);
    let _ = rt.pointer_down(btn_center, PointerButton::Left);
    let _ = rt.pointer_up(btn_center, PointerButton::Left);
    assert_eq!(
        rt.app().clicks,
        vec![(TRIGGER_BTN_KEY, 1), (TRIGGER_BTN_KEY, 2)]
    );
    assert_eq!(rt.app().double_clicks, vec![TRIGGER_BTN_KEY]);

    let _ = rt.frame(0.600);
    rt.context_mut().set_single_click_cooldown_ms(80);
    assert_eq!(rt.single_click_cooldown_ms(), 80);

    let downs_before = rt.app().left_downs;
    let ups_before = rt.app().left_ups;
    let clicks_before = rt.app().clicks.len();
    let dbls_before = rt.app().double_clicks.len();

    let _ = rt.pointer_down(btn_center, PointerButton::Left);
    let _ = rt.frame(0.010);
    let _ = rt.pointer_up(btn_center, PointerButton::Left);
    assert_eq!(&rt.app().clicks[clicks_before..], &[(TRIGGER_BTN_KEY, 1)]);

    let _ = rt.frame(0.030);
    let _ = rt.pointer_down(btn_center, PointerButton::Left);
    let _ = rt.frame(0.005);
    let _ = rt.pointer_up(btn_center, PointerButton::Left);
    assert_eq!(rt.app().left_downs, downs_before + 1);
    assert_eq!(rt.app().left_ups, ups_before + 1);
    assert_eq!(&rt.app().clicks[clicks_before..], &[(TRIGGER_BTN_KEY, 1)]);
    assert_eq!(rt.app().double_clicks.len(), dbls_before);

    let _ = rt.pointer_down(btn_center, PointerButton::Right);
    let _ = rt.pointer_up(btn_center, PointerButton::Right);
    assert_eq!(rt.app().right_downs, 1);
    assert_eq!(rt.app().right_ups, 1);

    let _ = rt.frame(0.600);
    let clicks_before_dbl = rt.app().clicks.len();
    let dbls_before_dbl = rt.app().double_clicks.len();

    let _ = rt.pointer_down(btn_center, PointerButton::Left);
    let _ = rt.frame(0.010);
    let _ = rt.pointer_up(btn_center, PointerButton::Left);

    let _ = rt.frame(0.025);
    let _ = rt.pointer_down(btn_center, PointerButton::Left);
    let _ = rt.frame(0.005);
    let _ = rt.pointer_up(btn_center, PointerButton::Left);

    let _ = rt.frame(0.140);
    let _ = rt.pointer_down(btn_center, PointerButton::Left);
    let _ = rt.frame(0.010);
    let _ = rt.pointer_up(btn_center, PointerButton::Left);
    assert_eq!(
        &rt.app().clicks[clicks_before_dbl..],
        &[(TRIGGER_BTN_KEY, 1), (TRIGGER_BTN_KEY, 2)]
    );
    assert_eq!(
        &rt.app().double_clicks[dbls_before_dbl..],
        &[TRIGGER_BTN_KEY]
    );

    rt.set_single_click_cooldown_ms(0);
    assert_eq!(rt.single_click_cooldown_ms(), 0);
    let clicks_before_zero = rt.app().clicks.len();
    let _ = rt.pointer_down(btn_center, PointerButton::Left);
    let _ = rt.pointer_up(btn_center, PointerButton::Left);
    assert_eq!(rt.app().clicks.len(), clicks_before_zero + 1);
}

#[test]
fn single_click_cooldown_pre_gate_protects_overlay_light_dismiss() {
    let mut rt = AppRuntime::new(
        CooldownTestApp {
            open_popover_on_click: true,
            ..CooldownTestApp::default()
        },
        Vec2::new(640.0, 400.0),
    );
    rt.set_single_click_cooldown_ms(100);
    let _ = rt.frame(0.016);

    let btn_center = rt
        .widget_rect(TRIGGER_BTN_KEY)
        .expect("trigger button rect must exist")
        .center();
    let outside_pos = Vec2::new(500.0, 320.0);

    let _ = rt.pointer_down(btn_center, PointerButton::Left);
    let _ = rt.frame(0.010);
    let _ = rt.pointer_up(btn_center, PointerButton::Left);
    let _ = rt.frame(0.016);
    assert!(rt.app().popover_open, "popover should be open after click");

    let _ = rt.frame(0.020);
    let _ = rt.pointer_down(btn_center, PointerButton::Left);
    let _ = rt.frame(0.005);
    let _ = rt.pointer_up(btn_center, PointerButton::Left);
    let _ = rt.frame(0.016);
    assert!(
        rt.app().popover_open,
        "same-target chatter within cooldown must not light-dismiss newly opened popover"
    );
    assert!(rt.app().overlay_dismissals.is_empty());

    let _ = rt.pointer_down(outside_pos, PointerButton::Left);
    let _ = rt.pointer_up(outside_pos, PointerButton::Left);
    let _ = rt.frame(0.016);
    assert!(!rt.app().popover_open);
    assert_eq!(rt.app().overlay_dismissals, vec![POPOVER_KEY]);
}

#[test]
fn single_click_cooldown_pre_gate_protects_left_mouse_shortcut() {
    let mut rt = AppRuntime::new(CooldownTestApp::default(), Vec2::new(640.0, 400.0));
    rt.register_command(
        CommandMeta::new("test.ctrl_left_action", "Test Ctrl Left Action", "Test")
            .with_default_binding(DefaultBinding::press(
                InputChord::mouse(MouseButton::Left).with_ctrl(),
            )),
    );
    rt.set_single_click_cooldown_ms(100);
    let _ = rt.frame(0.016);

    let pos = Vec2::new(100.0, 58.0);
    rt.set_modifiers(Modifiers {
        ctrl: true,
        ..Modifiers::default()
    });

    let _ = rt.pointer_down(pos, PointerButton::Left);
    let _ = rt.frame(0.010);
    let _ = rt.pointer_up(pos, PointerButton::Left);
    assert_eq!(rt.app().shortcut_hits, 1);

    let _ = rt.frame(0.030);
    let _ = rt.pointer_down(pos, PointerButton::Left);
    let _ = rt.frame(0.005);
    let _ = rt.pointer_up(pos, PointerButton::Left);
    assert_eq!(
        rt.app().shortcut_hits,
        1,
        "chatter within cooldown must not trigger left mouse shortcut a second time"
    );

    let _ = rt.frame(0.100);
    let _ = rt.pointer_down(pos, PointerButton::Left);
    let _ = rt.pointer_up(pos, PointerButton::Left);
    assert_eq!(rt.app().shortcut_hits, 2);

    rt.set_modifiers(Modifiers::default());
}
