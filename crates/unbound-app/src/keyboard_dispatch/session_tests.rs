use accesskit::Role;
use unbound_a11y::{A11yAction, A11yNode};
use unbound_abi::{Dim, Edges, RawNodeDesc};
use unbound_input::{
    ActivationPolicy, DefaultActionPolicy, EscapePolicy, FocusId, FocusNode, TextInputMode,
};
use unbound_math::{Rect, Vec2};
use unbound_widgets::{
    ContextClose, ContextMenuState, ControlState, FocusEmit, MenuDesc, MenuItem, ScrollPersistence,
    ScrollableArea, TextCtx, UiWidget, WidgetInputEvent, WidgetOutput, WidgetReduceCtx,
    WidgetReduceOutcome, overlay::OverlayEntry,
};

use crate::{
    AppContext, AppEvent, AppKey, AppRuntime, Application, DirtyFlags, EventOutcome,
    ModalSizePreset, Modifiers, StandardAlertDialog, StandardModal, ViewBuilder,
};

#[derive(Clone, Debug)]
struct FocusableFixture {
    policy: ActivationPolicy,
    text_input: TextInputMode,
    role: Role,
    label: &'static str,
    size: Vec2,
}

impl FocusableFixture {
    fn button(label: &'static str) -> Self {
        Self {
            policy: ActivationPolicy::Button,
            text_input: TextInputMode::None,
            role: Role::Button,
            label,
            size: Vec2::new(120.0, 32.0),
        }
    }

    fn text_input(label: &'static str, multiline: bool) -> Self {
        Self {
            policy: ActivationPolicy::None,
            text_input: TextInputMode::Active {
                ime_allowed: true,
                cursor_area: None,
            },
            role: if multiline {
                Role::MultilineTextInput
            } else {
                Role::TextInput
            },
            label,
            size: Vec2::new(200.0, if multiline { 80.0 } else { 32.0 }),
        }
    }
}

impl UiWidget for FocusableFixture {
    type State = ();

    const FOCUS_CONTRACT: unbound_widgets::ergonomics::FocusContract =
        unbound_widgets::ergonomics::FocusContract::LeafAction {
            activation: unbound_input::ActivationPolicy::Button,
        };

    fn intrinsic_size(&self, _text_ctx: &mut TextCtx<'_>) -> Vec2 {
        self.size
    }

    fn reduce(
        &self,
        _state: &mut Self::State,
        _rect: Rect,
        _event: &WidgetInputEvent,
        _ctx: &WidgetReduceCtx,
    ) -> WidgetReduceOutcome {
        WidgetReduceOutcome::ignored()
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
            focusable: true,
            text_input_mode: self.text_input,
            a11y: Some(A11yNode::new(self.role, self.label, rect)),
            ..Default::default()
        };
        out.focus_emits.push(FocusEmit::Node(
            FocusNode::new(FocusId::new(node))
                .with_activation(self.policy)
                .with_text_input(self.text_input),
        ));
        out
    }
}

fn overlay_contains<A: Application>(rt: &AppRuntime<A>, key: u64) -> bool {
    rt.overlays.stack().entries().iter().any(|e| e.node == key)
}

#[test]
fn strong_modal_swallows_escape_without_penetrating_lower_overlay() {
    const ROOT_COL: u64 = 710_000;
    const POPOVER_KEY: u64 = 710_001;
    const DIALOG_KEY: u64 = 710_002;
    const CANCEL_KEY: u64 = 710_003;
    const CONFIRM_KEY: u64 = 710_004;

    struct State {
        popover_open: bool,
        dialog_open: bool,
        dismissed: Vec<u64>,
        clicks: Vec<u64>,
    }

    struct App;
    impl Application for App {
        type State = State;

        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
            State {
                popover_open: true,
                dialog_open: true,
                dismissed: Vec::new(),
                clicks: Vec::new(),
            }
        }

        fn reduce(
            &mut self,
            state: &mut Self::State,
            event: AppEvent,
            _ctx: &mut AppContext,
        ) -> EventOutcome {
            match event {
                AppEvent::OverlayDismissed { node } => {
                    state.dismissed.push(node);
                    if node == POPOVER_KEY {
                        state.popover_open = false;
                    }
                    if node == DIALOG_KEY {
                        state.dialog_open = false;
                    }
                    EventOutcome::new(DirtyFlags::ALL)
                }
                AppEvent::Click { node, .. } => {
                    state.clicks.push(node);
                    EventOutcome::stopping(DirtyFlags::PAINT)
                }
                _ => EventOutcome::default(),
            }
        }

        fn view(&mut self, state: &Self::State, ui: &mut ViewBuilder<'_>) {
            ui.column(ROOT_COL, |col| {
                if state.popover_open {
                    let pop = OverlayEntry::popover(
                        POPOVER_KEY,
                        unbound_widgets::overlay::OverlayAnchor::Mounted(
                            unbound_widgets::overlay::MountedKey::from_raw(ROOT_COL),
                        ),
                        Rect::new(20.0, 20.0, 160.0, 100.0),
                    );
                    col.overlay_layer(POPOVER_KEY, pop, |ov| {
                        ov.add(710_010, FocusableFixture::button("Popover Item"));
                    });
                }
                if state.dialog_open {
                    let dialog = StandardAlertDialog::new(
                        DIALOG_KEY,
                        "Delete Workspace",
                        "This action cannot be undone.",
                    )
                    .destructive()
                    .cancel_action(CANCEL_KEY, "Cancel")
                    .confirm_action(CONFIRM_KEY, "Delete")
                    .escape_policy(EscapePolicy::StrongModal);
                    col.alert_dialog(dialog);
                }
            });
        }
    }

    let bare = Modifiers::default();
    let mut rt = AppRuntime::new(App, Vec2::new(640.0, 480.0));
    let _ = rt.frame(0.0);
    assert!(overlay_contains(&rt, POPOVER_KEY));
    assert!(overlay_contains(&rt, DIALOG_KEY));

    let (_, consumed) = rt.key_with_repeat_consumed(AppKey::Escape, true, bare, false);
    assert!(
        consumed,
        "StrongModal must swallow Escape to prevent penetration"
    );
    assert!(
        rt.state().dismissed.is_empty(),
        "Escape must not penetrate to dismiss underlying Popover or StrongModal"
    );
    assert!(overlay_contains(&rt, POPOVER_KEY));
    assert!(overlay_contains(&rt, DIALOG_KEY));

    let _ = rt.frame(0.016);
    rt.focus_node(None);
    let (_, enter_consumed) = rt.key_with_repeat_consumed(AppKey::Enter, true, bare, false);
    assert!(enter_consumed);
    assert_eq!(
        rt.state().clicks,
        vec![CANCEL_KEY],
        "Destructive dialog default action must target CancelSafe rather than Confirm"
    );
}

#[test]
fn modal_default_action_first_frame_suppressed_and_respects_button_and_multiline() {
    const MODAL_KEY: u64 = 720_001;
    const SINGLE_INPUT: u64 = 720_002;
    const MULTI_INPUT: u64 = 720_003;
    const OTHER_BTN: u64 = 720_004;
    const CONFIRM_BTN: u64 = 720_005;

    struct State {
        clicks: Vec<u64>,
    }

    struct App;
    impl Application for App {
        type State = State;

        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
            State { clicks: Vec::new() }
        }

        fn reduce(
            &mut self,
            state: &mut Self::State,
            event: AppEvent,
            _ctx: &mut AppContext,
        ) -> EventOutcome {
            if let AppEvent::Click { node, .. } = event {
                state.clicks.push(node);
                return EventOutcome::stopping(DirtyFlags::PAINT);
            }
            EventOutcome::default()
        }

        fn view(&mut self, _state: &Self::State, ui: &mut ViewBuilder<'_>) {
            let modal = StandardModal::new(MODAL_KEY, ModalSizePreset::Md)
                .title("Confirm Settings")
                .default_action(DefaultActionPolicy::Confirm(CONFIRM_BTN));
            ui.modal(modal, |body| {
                body.add(SINGLE_INPUT, FocusableFixture::text_input("Name", false));
                body.add(MULTI_INPUT, FocusableFixture::text_input("Notes", true));
                body.add(OTHER_BTN, FocusableFixture::button("Secondary"));
                body.add(CONFIRM_BTN, FocusableFixture::button("Confirm"));
            });
        }
    }

    let bare = Modifiers::default();
    let mut rt = AppRuntime::new(App, Vec2::new(640.0, 480.0));
    let _ = rt.frame(0.0);
    rt.focus_node(Some(SINGLE_INPUT));
    let (_, ff_consumed) = rt.key_with_repeat_consumed(AppKey::Enter, true, bare, false);
    assert!(
        ff_consumed,
        "suppressed first-frame Enter must return consumed == true"
    );
    assert!(
        rt.state().clicks.is_empty(),
        "Enter on modal opening frame must be suppressed by first-frame inertia guard"
    );

    let _ = rt.key_with_repeat_consumed(AppKey::Enter, false, bare, false);
    let _ = rt.frame(0.016);
    rt.focus_node(Some(SINGLE_INPUT));
    let (_, consumed) = rt.key_with_repeat_consumed(AppKey::Enter, true, bare, false);
    assert!(consumed);
    assert_eq!(rt.state().clicks, vec![CONFIRM_BTN]);
    let _ = rt.key_with_repeat_consumed(AppKey::Enter, false, bare, false);

    let _ = rt.key_with_repeat_consumed(AppKey::Enter, true, bare, true);
    assert_eq!(rt.state().clicks, vec![CONFIRM_BTN]);
    let _ = rt.key_with_repeat_consumed(AppKey::Enter, false, bare, false);

    rt.focus_node(Some(MULTI_INPUT));
    let _ = rt.key_with_repeat_consumed(AppKey::Enter, true, bare, false);
    assert_eq!(rt.state().clicks, vec![CONFIRM_BTN]);
    let _ = rt.key_with_repeat_consumed(AppKey::Enter, false, bare, false);

    rt.focus_node(Some(OTHER_BTN));
    let _ = rt.key_with_repeat_consumed(AppKey::Enter, true, bare, false);
    assert_eq!(rt.state().clicks, vec![CONFIRM_BTN, OTHER_BTN]);
}

#[test]
fn step25_context_menu_keyboard_session_navigates_submenu_typeahead_and_activates() {
    const MENU_KEY: u64 = 730_001;

    struct State {
        menu: ContextMenuState,
        clicks: Vec<u64>,
        dismissed: Vec<u64>,
    }

    struct App;
    impl Application for App {
        type State = State;

        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
            let mut menu = ContextMenuState::new();
            menu.open_at(Vec2::new(40.0, 40.0), 0, None);
            State {
                menu,
                clicks: Vec::new(),
                dismissed: Vec::new(),
            }
        }

        fn reduce(
            &mut self,
            state: &mut Self::State,
            event: AppEvent,
            _ctx: &mut AppContext,
        ) -> EventOutcome {
            match event {
                AppEvent::Click { node, .. } => {
                    state.clicks.push(node);
                    EventOutcome::stopping(DirtyFlags::PAINT)
                }
                AppEvent::OverlayDismissed { node } => {
                    state.dismissed.push(node);
                    if node == MENU_KEY {
                        state.menu.close(ContextClose::Escape);
                    }
                    EventOutcome::new(DirtyFlags::ALL)
                }
                _ => EventOutcome::default(),
            }
        }

        fn view(&mut self, state: &Self::State, ui: &mut ViewBuilder<'_>) {
            let items = vec![
                MenuItem::action("More").with_submenu(vec![
                    MenuItem::action("Sub Item A"),
                    MenuItem::action("Sub Item B"),
                ]),
                MenuItem::action("Beta Action"),
                MenuItem::action("Gamma Action"),
            ];
            let desc = MenuDesc::context_menu(Rect::new(0.0, 0.0, 180.0, 0.0), items);
            ui.context_menu(MENU_KEY, desc, &state.menu);
        }
    }

    let bare = Modifiers::default();
    let mut rt = AppRuntime::new(App, Vec2::new(640.0, 480.0));
    let _ = rt.frame(0.0);
    assert!(overlay_contains(&rt, MENU_KEY));

    let (_, c1) = rt.key_with_repeat_consumed(AppKey::Down, true, bare, false);
    assert!(c1);
    let (_, c2) = rt.key_with_repeat_consumed(AppKey::Right, true, bare, false);
    assert!(c2);
    assert!(rt.focus.active_descendant().is_some());
    assert_eq!(
        rt.context_menu_submenu_paths.get(&MENU_KEY).cloned(),
        Some(vec![0])
    );

    let (_, c3) = rt.key_with_repeat_consumed(AppKey::Left, true, bare, false);
    assert!(c3);
    assert!(!rt.context_menu_submenu_paths.contains_key(&MENU_KEY));

    let (_, c4) = rt.key_with_repeat_consumed(AppKey::Character('b'), true, bare, false);
    assert!(c4);
    let (_, c5) = rt.key_with_repeat_consumed(AppKey::Enter, true, bare, false);
    assert!(c5);
    assert!(!rt.state().clicks.is_empty());
    assert!(rt.state().dismissed.contains(&MENU_KEY));
}

#[test]
fn bring_into_view_scrolls_on_a11y_and_step4_paging_works() {
    const ROOT_COL: u64 = 740_000;
    const SCROLL_KEY: u64 = 740_001;
    const ITEM_FAR: u64 = 740_002;

    struct State {
        scroll_events: Vec<(u64, Vec2)>,
    }

    struct App;
    impl Application for App {
        type State = State;

        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
            State {
                scroll_events: Vec::new(),
            }
        }

        fn reduce(
            &mut self,
            state: &mut Self::State,
            event: AppEvent,
            _ctx: &mut AppContext,
        ) -> EventOutcome {
            if let AppEvent::ScrollChanged { target, offset } = event {
                state.scroll_events.push((target, offset));
                return EventOutcome::new(DirtyFlags::ALL);
            }
            EventOutcome::default()
        }

        fn view(&mut self, _state: &Self::State, ui: &mut ViewBuilder<'_>) {
            let mut area = ScrollableArea::vertical(
                SCROLL_KEY,
                Rect::new(0.0, 0.0, 300.0, 200.0),
                1000.0,
                ScrollPersistence::Ephemeral,
            );
            area.sticky_insets = Edges {
                left: 0.0,
                top: 20.0,
                right: 0.0,
                bottom: 10.0,
            };
            ui.register_scroll_area(area);
            ui.column(ROOT_COL, |col| {
                let scroll_desc = RawNodeDesc::container()
                    .width(Dim::px(300.0))
                    .height(Dim::px(200.0));
                col.container(SCROLL_KEY, scroll_desc, |inner| {
                    let item_desc = RawNodeDesc::container()
                        .absolute()
                        .inset(Edges {
                            left: 0.0,
                            top: 500.0,
                            right: 0.0,
                            bottom: 0.0,
                        })
                        .width(Dim::px(120.0))
                        .height(Dim::px(32.0));
                    inner.add_with_layout(
                        ITEM_FAR,
                        item_desc,
                        FocusableFixture::button("Far Button"),
                    );
                });
            });
        }
    }

    let mut rt = AppRuntime::new(App, Vec2::new(640.0, 480.0));
    let _ = rt.frame(0.0);
    assert!(rt.state().scroll_events.is_empty());

    let _ = rt.a11y(ITEM_FAR, A11yAction::ScrollIntoView, None);
    let _ = rt.frame(0.016);
    let last_offset = rt
        .state()
        .scroll_events
        .last()
        .map(|(_, off)| *off)
        .unwrap_or(Vec2::ZERO);
    assert!(
        (last_offset.y - 346.0).abs() < 1.0,
        "expected BringIntoView scroll offset ~346.0, got {:?}",
        last_offset
    );

    rt.focus_node(Some(ITEM_FAR));
    let (_, c_home) = rt.key_with_repeat_consumed(AppKey::Home, true, Modifiers::default(), false);
    assert!(c_home);
    assert!((rt.state().scroll_events.last().unwrap().1.y - 0.0).abs() < 0.5);

    let (_, c_pgdn) =
        rt.key_with_repeat_consumed(AppKey::PageDown, true, Modifiers::default(), false);
    assert!(c_pgdn);
    assert!((rt.state().scroll_events.last().unwrap().1.y - 170.0).abs() < 0.5);

    let (_, c_end) = rt.key_with_repeat_consumed(AppKey::End, true, Modifiers::default(), false);
    assert!(c_end);
    assert!((rt.state().scroll_events.last().unwrap().1.y - 800.0).abs() < 0.5);
}

#[test]
fn a11y_modal_projection_prunes_background_and_gates_actions() {
    const ROOT_COL: u64 = 750_000;
    const BG_BTN: u64 = 750_001;
    const MODAL_KEY: u64 = 750_002;
    const MODAL_BTN: u64 = 750_003;

    struct State {
        clicks: Vec<u64>,
    }

    struct App;
    impl Application for App {
        type State = State;

        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
            State { clicks: Vec::new() }
        }

        fn reduce(
            &mut self,
            state: &mut Self::State,
            event: AppEvent,
            _ctx: &mut AppContext,
        ) -> EventOutcome {
            if let AppEvent::Click { node, .. } = event {
                state.clicks.push(node);
                return EventOutcome::stopping(DirtyFlags::PAINT);
            }
            EventOutcome::default()
        }

        fn view(&mut self, _state: &Self::State, ui: &mut ViewBuilder<'_>) {
            ui.column(ROOT_COL, |col| {
                col.add(BG_BTN, FocusableFixture::button("Background"));
                let modal =
                    StandardModal::new(MODAL_KEY, ModalSizePreset::Md).title("Active Dialog");
                col.modal(modal, |body| {
                    body.add(MODAL_BTN, FocusableFixture::button("Modal OK"));
                });
            });
        }
    }

    let mut rt = AppRuntime::new(App, Vec2::new(640.0, 480.0));
    let _ = rt.frame(0.0);

    let update = rt
        .take_accessibility_update()
        .expect("expected initial AccessKit TreeUpdate");
    let root_id = accesskit::NodeId(rt.semantics().root());
    let root_node = update
        .nodes
        .iter()
        .find(|(id, _)| *id == root_id)
        .map(|(_, node)| node)
        .expect("expected root node in TreeUpdate");
    assert!(
        !root_node.children().contains(&accesskit::NodeId(BG_BTN)),
        "background button must be pruned by Semantics::active_modal_root while modal is active"
    );

    let _ = rt.a11y(BG_BTN, A11yAction::Click, None);
    assert!(
        rt.state().clicks.is_empty(),
        "A11yAction::Click on background node must be blocked while modal is active"
    );

    let _ = rt.a11y(MODAL_BTN, A11yAction::Click, None);
    assert_eq!(rt.state().clicks, vec![MODAL_BTN]);
}

#[test]
fn modal_first_frame_and_residual_enter_suppressed_when_button_focused() {
    const ROOT_COL: u64 = 760_000;
    const OPEN_BTN: u64 = 760_001;
    const MODAL_KEY: u64 = 760_002;
    const MODAL_BTN: u64 = 760_003;
    const CONFIRM_BTN: u64 = 760_004;

    struct State {
        modal_open: bool,
        clicks: Vec<u64>,
    }

    struct App;
    impl Application for App {
        type State = State;

        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
            State {
                modal_open: false,
                clicks: Vec::new(),
            }
        }

        fn reduce(
            &mut self,
            state: &mut Self::State,
            event: AppEvent,
            _ctx: &mut AppContext,
        ) -> EventOutcome {
            if let AppEvent::Click { node, .. } = event {
                state.clicks.push(node);
                if node == OPEN_BTN {
                    state.modal_open = true;
                    return EventOutcome::stopping(DirtyFlags::ALL);
                }
                return EventOutcome::stopping(DirtyFlags::PAINT);
            }
            EventOutcome::default()
        }

        fn view(&mut self, state: &Self::State, ui: &mut ViewBuilder<'_>) {
            ui.column(ROOT_COL, |col| {
                col.add(OPEN_BTN, FocusableFixture::button("Open Modal"));
                if state.modal_open {
                    let modal = StandardModal::new(MODAL_KEY, ModalSizePreset::Md)
                        .title("Guard Modal")
                        .default_action(DefaultActionPolicy::Confirm(CONFIRM_BTN));
                    col.modal(modal, |body| {
                        body.add(MODAL_BTN, FocusableFixture::button("Modal Action"));
                        body.add(CONFIRM_BTN, FocusableFixture::button("Confirm"));
                    });
                }
            });
        }
    }

    let bare = Modifiers::default();
    let mut rt = AppRuntime::new(App, Vec2::new(640.0, 480.0));
    let _ = rt.frame(0.0);

    rt.focus_node(Some(OPEN_BTN));
    let (_, open_consumed) = rt.key_with_repeat_consumed(AppKey::Enter, true, bare, false);
    assert!(open_consumed);
    assert_eq!(rt.state().clicks, vec![OPEN_BTN]);

    let _ = rt.frame(0.016);
    assert!(overlay_contains(&rt, MODAL_KEY));
    rt.focus_node(Some(MODAL_BTN));

    let (_, first_frame_consumed) = rt.key_with_repeat_consumed(AppKey::Enter, true, bare, false);
    assert!(
        first_frame_consumed,
        "first-frame Enter on modal button must return consumed == true"
    );
    assert_eq!(
        rt.state().clicks,
        vec![OPEN_BTN],
        "first-frame Enter must not activate focused modal button"
    );

    let _ = rt.frame(0.032);
    rt.focus_node(Some(MODAL_BTN));
    let (_, residual_consumed) = rt.key_with_repeat_consumed(AppKey::Enter, true, bare, true);
    assert!(
        residual_consumed,
        "residual Enter on modal button must return consumed == true"
    );
    assert_eq!(
        rt.state().clicks,
        vec![OPEN_BTN],
        "residual Enter must not activate focused modal button before release"
    );

    let _ = rt.key_with_repeat_consumed(AppKey::Enter, false, bare, false);
    let (_, fresh_consumed) = rt.key_with_repeat_consumed(AppKey::Enter, true, bare, false);
    assert!(fresh_consumed);
    assert_eq!(
        rt.state().clicks,
        vec![OPEN_BTN, MODAL_BTN],
        "fresh Enter after release must activate focused modal button"
    );
}

#[test]
fn capture_space_scope_allows_typing_space_in_focused_text_input() {
    use unbound_input::{FocusScope, KeyCapturePolicy, ScopeId};

    const ROOT_COL: u64 = 770_000;
    const CAPTURE_SCOPE: u64 = 770_001;
    const TEXT_INPUT_KEY: u64 = 770_002;

    struct State {
        captured_keys: Vec<AppKey>,
        typed_text: String,
    }

    struct App;
    impl Application for App {
        type State = State;

        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
            State {
                captured_keys: Vec::new(),
                typed_text: String::new(),
            }
        }

        fn reduce(
            &mut self,
            state: &mut Self::State,
            event: AppEvent,
            ctx: &mut AppContext,
        ) -> EventOutcome {
            match event {
                AppEvent::Key {
                    key, pressed: true, ..
                } if ctx.event_target == Some(CAPTURE_SCOPE) => {
                    state.captured_keys.push(key);
                    EventOutcome::stopping(DirtyFlags::PAINT)
                }
                AppEvent::Text { ref text } => {
                    state.typed_text.push_str(text);
                    EventOutcome::stopping(DirtyFlags::PAINT)
                }
                _ => EventOutcome::default(),
            }
        }

        fn view(&mut self, _state: &Self::State, ui: &mut ViewBuilder<'_>) {
            ui.column(ROOT_COL, |col| {
                col.focus_scope(
                    FocusScope::new(ScopeId::from_raw(CAPTURE_SCOPE)).with_key_capture(
                        KeyCapturePolicy::CAPTURE_SPACE | KeyCapturePolicy::CAPTURE_ARROWS,
                    ),
                    |scope| {
                        scope.add(
                            TEXT_INPUT_KEY,
                            FocusableFixture::text_input("Search Query", false),
                        );
                    },
                );
            });
        }
    }

    let bare = Modifiers::default();
    let mut rt = AppRuntime::new(App, Vec2::new(640.0, 480.0));
    let _ = rt.frame(0.0);
    rt.focus_node(Some(TEXT_INPUT_KEY));

    let (_, space_consumed) = rt.key_with_repeat_consumed(AppKey::Space, true, bare, false);
    assert!(
        !space_consumed,
        "Space inside focused TextInput must not be intercepted by CAPTURE_SPACE"
    );
    assert!(
        rt.state().captured_keys.is_empty(),
        "CAPTURE_SPACE scope must not receive Space while TextInput is active"
    );

    let _ = rt.text(" ");
    assert_eq!(
        rt.state().typed_text,
        " ",
        "focused TextInput must receive typed space text normally"
    );
}
