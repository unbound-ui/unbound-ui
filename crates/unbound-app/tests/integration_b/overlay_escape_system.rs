use unbound_abi::{Dim, RawNodeDesc};
use unbound_app::Modifiers;
use unbound_app::{
    AppContext, AppEvent, AppKey, AppRuntime, Application, DirtyFlags, EventOutcome, FlyoutDesc,
    FlyoutSizing, ViewBuilder,
};
use unbound_input::PointerButton;
use unbound_math::{Rect, Vec2};
use unbound_widgets::address_bar::{
    AddressBarDesc, AddressBarHitKind, AddressBarState, BreadcrumbDropdownAnchor,
    BreadcrumbDropdownItem, address_bar_breadcrumb_dropdown_overlay_key,
    address_bar_dropdown_overlay_key, address_bar_sub_node, compute_layout,
};
use unbound_widgets::context_menu::ContextClose;
use unbound_widgets::overlay::{OverlayEntry, OverlayKind, OverlayLayerKind};
use unbound_widgets::{
    ButtonDesc, ContextMenuState, MenuDesc, MenuItem, Placement, SearchBoxDesc, SelectDesc,
    TextInputDesc, TooltipDesc,
};
use unbound_widgets::{
    InputDropdownFooter, InputDropdownShortcutItem, TextInputEvent,
    input_dropdown_shortcut_popover_key,
};

#[test]
fn focused_text_input_under_context_menu_and_popover_dismisses_overlay_without_leaking_escape() {
    const ROOT_KEY: u64 = 0x9440_0001;
    const INPUT_KEY: u64 = 0x9440_0002;
    const ANCHOR_KEY: u64 = 0x9440_0003;
    const MENU_KEY: u64 = 0x9440_0004;
    const POPOVER_KEY: u64 = 0x9440_0005;
    const POPOVER_BODY_KEY: u64 = 0x9440_0006;

    struct InputUnderOverlayApp {
        menu: ContextMenuState,
        popover_open: bool,
        dismissed: Vec<u64>,
        escape_keys_seen: usize,
    }

    impl Application for InputUnderOverlayApp {
        type State = ();

        fn init(&mut self, _ctx: &mut AppContext) {}

        fn reduce(
            &mut self,
            _state: &mut Self::State,
            event: AppEvent,
            _ctx: &mut AppContext,
        ) -> EventOutcome {
            match event {
                AppEvent::Key {
                    key: AppKey::Escape,
                    pressed: true,
                    ..
                } => {
                    self.escape_keys_seen += 1;
                    EventOutcome::new(DirtyFlags::NONE)
                }
                AppEvent::OverlayDismissed { node } => {
                    self.dismissed.push(node);
                    if node == MENU_KEY {
                        self.menu.close(ContextClose::Escape);
                        return EventOutcome::new(DirtyFlags::ALL);
                    }
                    if node == POPOVER_KEY {
                        self.popover_open = false;
                        return EventOutcome::new(DirtyFlags::ALL);
                    }
                    EventOutcome::new(DirtyFlags::NONE)
                }
                _ => EventOutcome::new(DirtyFlags::NONE),
            }
        }

        fn view(&mut self, _state: &Self::State, ui: &mut ViewBuilder<'_>) {
            ui.container(
                ROOT_KEY,
                RawNodeDesc::container()
                    .column()
                    .size(800.0, 600.0)
                    .gap(12.0),
                |col| {
                    col.text_input(INPUT_KEY, TextInputDesc::text("").placeholder("Type here"));
                    col.button(
                        ANCHOR_KEY,
                        ButtonDesc::new(Rect::new(20.0, 60.0, 100.0, 32.0), "Anchor"),
                    );
                },
            );
            if self.menu.is_open() {
                let menu_desc = MenuDesc::context_menu(
                    Rect::new(0.0, 0.0, 180.0, 0.0),
                    vec![MenuItem::action("Copy"), MenuItem::action("Paste")],
                );
                ui.context_menu(MENU_KEY, menu_desc, &self.menu);
            }
            if self.popover_open {
                ui.flyout_simple(
                    POPOVER_KEY,
                    FlyoutDesc::anchored(ANCHOR_KEY, Placement::BottomStart)
                        .with_sizing(FlyoutSizing::fixed(180.0, 100.0))
                        .with_auto_focus_on_open(false),
                    |pop| {
                        pop.spacer(POPOVER_BODY_KEY);
                    },
                );
            }
        }
    }

    let mut rt = AppRuntime::new(
        InputUnderOverlayApp {
            menu: ContextMenuState::new(),
            popover_open: false,
            dismissed: Vec::new(),
            escape_keys_seen: 0,
        },
        Vec2::new(800.0, 600.0),
    );
    let _ = rt.frame(0.0);

    rt.focus_node(Some(INPUT_KEY));
    let _ = rt.text("hello");
    let _ = rt.frame(0.016);
    assert_eq!(rt.context().focused_raw(), Some(INPUT_KEY));
    assert_eq!(rt.text_input_value(INPUT_KEY).as_deref(), Some("hello"));

    rt.application_mut()
        .menu
        .open_at(Vec2::new(120.0, 120.0), ANCHOR_KEY, None);
    rt.invalidate();
    let _ = rt.frame(0.032);
    assert!(rt.overlays().stack().contains(MENU_KEY));
    assert_eq!(rt.context().focused_raw(), Some(INPUT_KEY));

    let (_, consumed) =
        rt.key_with_repeat_consumed(AppKey::Escape, true, Modifiers::default(), false);
    let _ = rt.frame(0.048);
    assert!(consumed, "Escape must be consumed by top ContextMenu");
    assert!(
        !rt.app().menu.is_open(),
        "ContextMenu must close on Escape even when underlying TextInput is focused"
    );
    assert_eq!(rt.app().dismissed, vec![MENU_KEY]);
    assert_eq!(
        rt.app().escape_keys_seen,
        0,
        "Escape must not leak to app.reduce or focused TextInput"
    );
    assert_eq!(
        rt.context().focused_raw(),
        Some(INPUT_KEY),
        "underlying TextInput must retain focus after dismissing ContextMenu"
    );
    assert_eq!(
        rt.text_input_value(INPUT_KEY).as_deref(),
        Some("hello"),
        "underlying TextInput text must remain intact"
    );

    rt.application_mut().popover_open = true;
    rt.invalidate();
    let _ = rt.frame(0.064);
    assert!(rt.overlays().stack().contains(POPOVER_KEY));
    assert_eq!(rt.context().focused_raw(), Some(INPUT_KEY));

    let (_, consumed) =
        rt.key_with_repeat_consumed(AppKey::Escape, true, Modifiers::default(), false);
    let _ = rt.frame(0.080);
    assert!(consumed, "Escape must be consumed by top Popover");
    assert!(
        !rt.app().popover_open,
        "Popover must close on Escape even when underlying TextInput is focused"
    );
    assert_eq!(rt.app().dismissed, vec![MENU_KEY, POPOVER_KEY]);
    assert_eq!(
        rt.app().escape_keys_seen,
        0,
        "Escape must not leak to app.reduce after dismissing Popover"
    );
    assert_eq!(rt.context().focused_raw(), Some(INPUT_KEY));
    assert_eq!(rt.text_input_value(INPUT_KEY).as_deref(), Some("hello"));
}

#[test]
fn unfocused_overlays_close_on_escape_without_leaking_key_to_app_reduce() {
    const ANCHOR_KEY: u64 = 0x9441_0001;
    const MENU_KEY: u64 = 0x9441_0002;
    const POPOVER_KEY: u64 = 0x9441_0003;
    const POPOVER_BODY_KEY: u64 = 0x9441_0004;
    const DRAWER_SCRIM_KEY: u64 = 0x9441_0005;
    const DRAWER_PANEL_KEY: u64 = 0x9441_0006;
    const DRAWER_BODY_KEY: u64 = 0x9441_0007;
    const MODAL_SCRIM_KEY: u64 = 0x9441_0008;
    const MODAL_DLG_KEY: u64 = 0x9441_0009;
    const MODAL_BODY_KEY: u64 = 0x9441_000A;

    struct UnfocusedOverlayApp {
        menu: ContextMenuState,
        popover_open: bool,
        drawer_right_open: bool,
        modal_scrim_open: bool,
        dismissed: Vec<u64>,
        escape_keys_seen: usize,
    }

    impl Application for UnfocusedOverlayApp {
        type State = ();

        fn init(&mut self, _ctx: &mut AppContext) {}

        fn reduce(
            &mut self,
            _state: &mut Self::State,
            event: AppEvent,
            _ctx: &mut AppContext,
        ) -> EventOutcome {
            match event {
                AppEvent::Key {
                    key: AppKey::Escape,
                    pressed: true,
                    ..
                } => {
                    self.escape_keys_seen += 1;
                    EventOutcome::new(DirtyFlags::NONE)
                }
                AppEvent::OverlayDismissed { node } => {
                    self.dismissed.push(node);
                    if node == MENU_KEY {
                        self.menu.close(ContextClose::Escape);
                    } else if node == POPOVER_KEY {
                        self.popover_open = false;
                    } else if node == DRAWER_SCRIM_KEY {
                        self.drawer_right_open = false;
                    } else if node == MODAL_SCRIM_KEY {
                        self.modal_scrim_open = false;
                    }
                    EventOutcome::new(DirtyFlags::ALL)
                }
                _ => EventOutcome::new(DirtyFlags::NONE),
            }
        }

        fn view(&mut self, _state: &Self::State, ui: &mut ViewBuilder<'_>) {
            ui.button(
                ANCHOR_KEY,
                ButtonDesc::new(Rect::new(20.0, 20.0, 100.0, 32.0), "Anchor"),
            );
            if self.menu.is_open() {
                let menu_desc = MenuDesc::context_menu(
                    Rect::new(0.0, 0.0, 160.0, 0.0),
                    vec![MenuItem::action("Inspect")],
                );
                ui.context_menu(MENU_KEY, menu_desc, &self.menu);
            }
            if self.popover_open {
                ui.flyout_simple(
                    POPOVER_KEY,
                    FlyoutDesc::anchored(ANCHOR_KEY, Placement::BottomStart)
                        .with_sizing(FlyoutSizing::fixed(160.0, 80.0))
                        .with_auto_focus_on_open(false),
                    |pop| {
                        pop.spacer(POPOVER_BODY_KEY);
                    },
                );
            }
            if self.drawer_right_open {
                ui.drawer_right(DRAWER_SCRIM_KEY, DRAWER_PANEL_KEY, 320.0, |drawer| {
                    drawer.spacer(DRAWER_BODY_KEY);
                });
            }
            if self.modal_scrim_open {
                ui.modal_scrim(MODAL_SCRIM_KEY, MODAL_DLG_KEY, 360.0, 220.0, |dlg| {
                    dlg.spacer(MODAL_BODY_KEY);
                });
            }
        }
    }

    let mut rt = AppRuntime::new(
        UnfocusedOverlayApp {
            menu: ContextMenuState::new(),
            popover_open: false,
            drawer_right_open: false,
            modal_scrim_open: false,
            dismissed: Vec::new(),
            escape_keys_seen: 0,
        },
        Vec2::new(800.0, 600.0),
    );
    let _ = rt.frame(0.0);
    assert_eq!(rt.context().focused_raw(), None);

    rt.application_mut()
        .menu
        .open_at(Vec2::new(80.0, 80.0), ANCHOR_KEY, None);
    rt.invalidate();
    let _ = rt.frame(0.016);
    let (_, consumed) =
        rt.key_with_repeat_consumed(AppKey::Escape, true, Modifiers::default(), false);
    let _ = rt.frame(0.032);
    assert!(consumed);
    assert!(!rt.app().menu.is_open());
    assert_eq!(rt.app().dismissed, vec![MENU_KEY]);
    assert_eq!(
        rt.app().escape_keys_seen,
        0,
        "unfocused ContextMenu Escape must not leak to app.reduce"
    );

    rt.application_mut().popover_open = true;
    rt.invalidate();
    let _ = rt.frame(0.048);
    let (_, consumed) =
        rt.key_with_repeat_consumed(AppKey::Escape, true, Modifiers::default(), false);
    let _ = rt.frame(0.064);
    assert!(consumed);
    assert!(!rt.app().popover_open);
    assert_eq!(rt.app().dismissed, vec![MENU_KEY, POPOVER_KEY]);
    assert_eq!(
        rt.app().escape_keys_seen,
        0,
        "unfocused Popover Escape must not leak to app.reduce"
    );

    rt.application_mut().drawer_right_open = true;
    rt.invalidate();
    let _ = rt.frame(0.080);
    assert!(rt.overlays().stack().contains(DRAWER_SCRIM_KEY));
    let (_, consumed) =
        rt.key_with_repeat_consumed(AppKey::Escape, true, Modifiers::default(), false);
    let _ = rt.frame(0.096);
    assert!(consumed);
    assert!(!rt.app().drawer_right_open);
    assert_eq!(
        rt.app().dismissed,
        vec![MENU_KEY, POPOVER_KEY, DRAWER_SCRIM_KEY]
    );
    assert_eq!(
        rt.app().escape_keys_seen,
        0,
        "unfocused drawer_right Escape must not leak to app.reduce"
    );

    rt.application_mut().modal_scrim_open = true;
    rt.invalidate();
    let _ = rt.frame(0.112);
    assert!(rt.overlays().stack().contains(MODAL_SCRIM_KEY));
    let (_, consumed) =
        rt.key_with_repeat_consumed(AppKey::Escape, true, Modifiers::default(), false);
    let _ = rt.frame(0.128);
    assert!(consumed);
    assert!(!rt.app().modal_scrim_open);
    assert_eq!(
        rt.app().dismissed,
        vec![MENU_KEY, POPOVER_KEY, DRAWER_SCRIM_KEY, MODAL_SCRIM_KEY]
    );
    assert_eq!(
        rt.app().escape_keys_seen,
        0,
        "unfocused modal_scrim Escape must not leak to app.reduce"
    );
}

#[test]
fn select_popup_inside_modal_closes_before_modal_and_can_reopen() {
    const MODAL_SCRIM_KEY: u64 = 0x9442_0001;
    const MODAL_DLG_KEY: u64 = 0x9442_0002;
    const SELECT_KEY: u64 = 0x9442_0003;

    struct ModalSelectApp {
        modal_open: bool,
        dismissed: Vec<u64>,
        escape_keys_seen: usize,
    }

    impl Application for ModalSelectApp {
        type State = ();

        fn init(&mut self, _ctx: &mut AppContext) {}

        fn reduce(
            &mut self,
            _state: &mut Self::State,
            event: AppEvent,
            _ctx: &mut AppContext,
        ) -> EventOutcome {
            match event {
                AppEvent::Key {
                    key: AppKey::Escape,
                    pressed: true,
                    ..
                } => {
                    self.escape_keys_seen += 1;
                    EventOutcome::new(DirtyFlags::NONE)
                }
                AppEvent::OverlayDismissed { node } => {
                    self.dismissed.push(node);
                    if node == MODAL_SCRIM_KEY {
                        self.modal_open = false;
                        return EventOutcome::new(DirtyFlags::ALL);
                    }
                    EventOutcome::new(DirtyFlags::NONE)
                }
                _ => EventOutcome::new(DirtyFlags::NONE),
            }
        }

        fn view(&mut self, _state: &Self::State, ui: &mut ViewBuilder<'_>) {
            if self.modal_open {
                ui.modal_scrim(MODAL_SCRIM_KEY, MODAL_DLG_KEY, 360.0, 240.0, |dlg| {
                    let desc = SelectDesc::new(
                        Rect::new(0.0, 0.0, 200.0, 32.0),
                        vec!["Alpha".into(), "Beta".into(), "Gamma".into()],
                    )
                    .selected(0);
                    dlg.select(SELECT_KEY, desc);
                });
            }
        }
    }

    let mut rt = AppRuntime::new(
        ModalSelectApp {
            modal_open: true,
            dismissed: Vec::new(),
            escape_keys_seen: 0,
        },
        Vec2::new(800.0, 600.0),
    );
    let _ = rt.frame(0.0);
    assert!(rt.overlays().stack().contains(MODAL_SCRIM_KEY));

    let trigger_rect = rt
        .widget_rect(SELECT_KEY)
        .expect("select trigger must be mounted inside modal");
    let _ = rt.pointer_down(trigger_rect.center(), PointerButton::Left);
    let _ = rt.frame(0.016);
    let _ = rt.pointer_up(trigger_rect.center(), PointerButton::Left);
    let _ = rt.frame(0.032);
    assert!(rt.context().select_is_open(SELECT_KEY));

    let (_, consumed) =
        rt.key_with_repeat_consumed(AppKey::Escape, true, Modifiers::default(), false);
    let _ = rt.frame(0.048);
    assert!(consumed);
    assert!(
        !rt.context().select_is_open(SELECT_KEY),
        "first Escape must close Select popup"
    );
    assert!(
        rt.app().modal_open && rt.overlays().stack().contains(MODAL_SCRIM_KEY),
        "outer modal must stay open after closing Select popup"
    );
    assert_eq!(rt.app().escape_keys_seen, 0);

    let _ = rt.pointer_down(trigger_rect.center(), PointerButton::Left);
    let _ = rt.frame(0.064);
    let _ = rt.pointer_up(trigger_rect.center(), PointerButton::Left);
    let _ = rt.frame(0.080);
    assert!(
        rt.context().select_is_open(SELECT_KEY),
        "Select popup must be able to reopen after Escape dismiss"
    );

    let (_, consumed) =
        rt.key_with_repeat_consumed(AppKey::Escape, true, Modifiers::default(), false);
    let _ = rt.frame(0.096);
    assert!(consumed);
    assert!(!rt.context().select_is_open(SELECT_KEY));
    assert!(rt.app().modal_open);

    let (_, consumed) =
        rt.key_with_repeat_consumed(AppKey::Escape, true, Modifiers::default(), false);
    let _ = rt.frame(0.112);
    assert!(consumed);
    assert!(
        !rt.app().modal_open,
        "second Escape must dismiss outer modal"
    );
    assert!(
        rt.app().dismissed.contains(&MODAL_SCRIM_KEY),
        "OverlayDismissed must be delivered for outer modal"
    );
    assert_eq!(rt.app().escape_keys_seen, 0);
}

#[test]
fn nested_modal_popover_context_menu_dismiss_in_strict_lifo_order() {
    const MODAL_SCRIM_KEY: u64 = 0x9443_0001;
    const MODAL_DLG_KEY: u64 = 0x9443_0002;
    const MODAL_ANCHOR_KEY: u64 = 0x9443_0003;
    const POPOVER_KEY: u64 = 0x9443_0004;
    const POPOVER_ANCHOR_KEY: u64 = 0x9443_0005;
    const MENU_KEY: u64 = 0x9443_0006;
    const PERSISTENT_HUD_KEY: u64 = 0x9443_0007;

    struct NestedOverlayApp {
        modal_open: bool,
        popover_open: bool,
        menu: ContextMenuState,
        dismissed: Vec<u64>,
        escape_keys_seen: usize,
    }

    impl Application for NestedOverlayApp {
        type State = ();

        fn init(&mut self, _ctx: &mut AppContext) {}

        fn reduce(
            &mut self,
            _state: &mut Self::State,
            event: AppEvent,
            _ctx: &mut AppContext,
        ) -> EventOutcome {
            match event {
                AppEvent::Key {
                    key: AppKey::Escape,
                    pressed: true,
                    ..
                } => {
                    self.escape_keys_seen += 1;
                    EventOutcome::new(DirtyFlags::NONE)
                }
                AppEvent::OverlayDismissed { node } => {
                    self.dismissed.push(node);
                    if node == MENU_KEY {
                        self.menu.close(ContextClose::Escape);
                    } else if node == POPOVER_KEY {
                        self.popover_open = false;
                    } else if node == MODAL_SCRIM_KEY {
                        self.modal_open = false;
                    }
                    EventOutcome::new(DirtyFlags::ALL)
                }
                _ => EventOutcome::new(DirtyFlags::NONE),
            }
        }

        fn view(&mut self, _state: &Self::State, ui: &mut ViewBuilder<'_>) {
            if self.modal_open {
                ui.modal_scrim(MODAL_SCRIM_KEY, MODAL_DLG_KEY, 400.0, 280.0, |dlg| {
                    dlg.button(
                        MODAL_ANCHOR_KEY,
                        ButtonDesc::new(Rect::new(0.0, 0.0, 120.0, 32.0), "Open Popover"),
                    );
                });
            }
            if self.popover_open {
                ui.flyout_simple(
                    POPOVER_KEY,
                    FlyoutDesc::anchored(MODAL_ANCHOR_KEY, Placement::BottomStart)
                        .with_sizing(FlyoutSizing::fixed(180.0, 100.0)),
                    |pop| {
                        pop.button(
                            POPOVER_ANCHOR_KEY,
                            ButtonDesc::new(Rect::new(0.0, 0.0, 120.0, 28.0), "Menu Trigger"),
                        );
                    },
                );
            }
            if self.menu.is_open() {
                let menu_desc = MenuDesc::context_menu(
                    Rect::new(0.0, 0.0, 160.0, 0.0),
                    vec![MenuItem::action("Rename"), MenuItem::action("Delete")],
                );
                ui.context_menu(MENU_KEY, menu_desc, &self.menu);
            }
        }
    }

    let mut rt = AppRuntime::new(
        NestedOverlayApp {
            modal_open: true,
            popover_open: false,
            menu: ContextMenuState::new(),
            dismissed: Vec::new(),
            escape_keys_seen: 0,
        },
        Vec2::new(800.0, 600.0),
    );
    rt.overlays_mut()
        .register_layer_overlay(PERSISTENT_HUD_KEY, OverlayLayerKind::Persistent);
    let _ = rt.frame(0.0);
    assert!(rt.overlays().stack().contains(MODAL_SCRIM_KEY));

    rt.application_mut().popover_open = true;
    rt.invalidate();
    let _ = rt.frame(0.016);
    assert!(rt.overlays().stack().contains(POPOVER_KEY));

    rt.application_mut()
        .menu
        .open_at(Vec2::new(280.0, 220.0), POPOVER_ANCHOR_KEY, None);
    rt.invalidate();
    let _ = rt.frame(0.032);
    assert!(rt.overlays().stack().contains(MENU_KEY));

    let (_, consumed) =
        rt.key_with_repeat_consumed(AppKey::Escape, true, Modifiers::default(), false);
    let _ = rt.frame(0.048);
    assert!(consumed);
    assert!(!rt.app().menu.is_open());
    assert!(rt.app().popover_open);
    assert!(rt.app().modal_open);
    assert_eq!(rt.app().dismissed, vec![MENU_KEY]);
    assert_eq!(rt.app().escape_keys_seen, 0);

    let (_, consumed) =
        rt.key_with_repeat_consumed(AppKey::Escape, true, Modifiers::default(), false);
    let _ = rt.frame(0.064);
    assert!(consumed);
    assert!(!rt.app().popover_open);
    assert!(rt.app().modal_open);
    assert_eq!(rt.app().dismissed, vec![MENU_KEY, POPOVER_KEY]);
    assert_eq!(rt.app().escape_keys_seen, 0);

    let (_, consumed) =
        rt.key_with_repeat_consumed(AppKey::Escape, true, Modifiers::default(), false);
    let _ = rt.frame(0.080);
    assert!(consumed);
    assert!(!rt.app().modal_open);
    assert!(rt.overlays().stack().contains(PERSISTENT_HUD_KEY));
    assert_eq!(
        rt.app().dismissed,
        vec![MENU_KEY, POPOVER_KEY, MODAL_SCRIM_KEY]
    );
    assert_eq!(rt.app().escape_keys_seen, 0);

    let _ = rt.key(AppKey::Escape, true, Modifiers::default());
    assert_eq!(rt.app().escape_keys_seen, 1);
    assert!(rt.overlays().stack().contains(PERSISTENT_HUD_KEY));
}

#[test]
fn address_bar_dropdown_and_breadcrumb_dropdown_dismiss_via_overlay_manager_on_escape() {
    const ROOT_KEY: u64 = 0x9444_0001;
    const BAR_KEY: u64 = 0x9444_0002;

    struct AddressBarEscapeApp {
        bar_state: AddressBarState,
        dismissed: Vec<u64>,
        escape_keys_seen: usize,
    }

    impl Application for AddressBarEscapeApp {
        type State = ();

        fn init(&mut self, _ctx: &mut AppContext) {}

        fn reduce(
            &mut self,
            _state: &mut Self::State,
            event: AppEvent,
            _ctx: &mut AppContext,
        ) -> EventOutcome {
            match event {
                AppEvent::Key {
                    key: AppKey::Escape,
                    pressed: true,
                    ..
                } => {
                    self.escape_keys_seen += 1;
                    EventOutcome::new(DirtyFlags::NONE)
                }
                AppEvent::OverlayDismissed { node } => {
                    self.dismissed.push(node);
                    if node == address_bar_dropdown_overlay_key(BAR_KEY) {
                        self.bar_state.dropdown_open = false;
                        return EventOutcome::new(DirtyFlags::ALL);
                    }
                    if node == address_bar_breadcrumb_dropdown_overlay_key(BAR_KEY) {
                        self.bar_state.breadcrumb_dropdown_anchor = None;
                        return EventOutcome::new(DirtyFlags::ALL);
                    }
                    EventOutcome::new(DirtyFlags::NONE)
                }
                _ => EventOutcome::new(DirtyFlags::NONE),
            }
        }

        fn view(&mut self, _state: &Self::State, ui: &mut ViewBuilder<'_>) {
            let root_desc = RawNodeDesc::container()
                .column()
                .width(Dim::px(640.0))
                .height(Dim::px(420.0));
            ui.container(ROOT_KEY, root_desc, |col| {
                let desc = AddressBarDesc::new(
                    Rect::new(8.0, 8.0, 624.0, 32.0),
                    vec!["Root".into(), "Projects".into()],
                )
                .with_history_paths(vec!["/Root/Projects".into(), "/Root/Docs".into()])
                .with_breadcrumb_dropdown_items(vec![
                    BreadcrumbDropdownItem::new("Root", "/Root"),
                    BreadcrumbDropdownItem::new("Projects", "/Root/Projects"),
                ]);
                col.address_bar(BAR_KEY, desc, &self.bar_state);
            });
        }
    }

    let mut bar_state = AddressBarState::new();
    bar_state.dropdown_open = true;
    let mut rt = AppRuntime::new(
        AddressBarEscapeApp {
            bar_state,
            dismissed: Vec::new(),
            escape_keys_seen: 0,
        },
        Vec2::new(640.0, 420.0),
    );
    let _ = rt.frame(0.0);

    let dropdown_key = address_bar_dropdown_overlay_key(BAR_KEY);
    assert!(
        rt.overlays().stack().contains(dropdown_key),
        "AddressBar dropdown must be registered in OverlayManager"
    );
    let (_, consumed) =
        rt.key_with_repeat_consumed(AppKey::Escape, true, Modifiers::default(), false);
    let _ = rt.frame(0.016);
    assert!(consumed);
    assert!(!rt.app().bar_state.dropdown_open);
    assert!(!rt.overlays().stack().contains(dropdown_key));
    assert_eq!(rt.app().dismissed, vec![dropdown_key]);
    assert_eq!(rt.app().escape_keys_seen, 0);

    rt.application_mut().bar_state.breadcrumb_dropdown_anchor =
        Some(BreadcrumbDropdownAnchor::Root);
    rt.invalidate();
    let _ = rt.frame(0.032);
    let breadcrumb_key = address_bar_breadcrumb_dropdown_overlay_key(BAR_KEY);
    assert!(
        rt.overlays().stack().contains(breadcrumb_key),
        "AddressBar breadcrumb dropdown must be registered in OverlayManager"
    );
    let (_, consumed) =
        rt.key_with_repeat_consumed(AppKey::Escape, true, Modifiers::default(), false);
    let _ = rt.frame(0.048);
    assert!(consumed);
    assert_eq!(rt.app().bar_state.breadcrumb_dropdown_anchor, None);
    assert!(!rt.overlays().stack().contains(breadcrumb_key));
    assert_eq!(rt.app().dismissed, vec![dropdown_key, breadcrumb_key]);
    assert_eq!(rt.app().escape_keys_seen, 0);
}

#[test]
fn address_bar_breadcrumb_dropdown_host_filtering_empty_state_and_shortcut_popover_hover() {
    const ROOT_KEY: u64 = 0x9445_0001;
    const BAR_KEY: u64 = 0x9445_0002;
    const BDD_TEXT_OVERLAY_NODE: u64 = BAR_KEY ^ 0x4142_5458_0004;

    struct BreadcrumbHostApp {
        bar_state: AddressBarState,
        desc: AddressBarDesc,
    }

    impl Application for BreadcrumbHostApp {
        type State = ();

        fn init(&mut self, _ctx: &mut AppContext) {}

        fn reduce(
            &mut self,
            _state: &mut Self::State,
            event: AppEvent,
            _ctx: &mut AppContext,
        ) -> EventOutcome {
            if let AppEvent::OverlayDismissed { node } = event {
                let bdd_key = address_bar_breadcrumb_dropdown_overlay_key(BAR_KEY);
                if node == input_dropdown_shortcut_popover_key(bdd_key) {
                    self.bar_state.breadcrumb_dropdown_shortcut_popover.close();
                    return EventOutcome::new(DirtyFlags::ALL);
                }
                if node == bdd_key {
                    self.bar_state.close_breadcrumb_dropdown();
                    return EventOutcome::new(DirtyFlags::ALL);
                }
            }
            EventOutcome::new(DirtyFlags::NONE)
        }

        fn view(&mut self, _state: &Self::State, ui: &mut ViewBuilder<'_>) {
            let root_desc = RawNodeDesc::container()
                .column()
                .width(Dim::px(720.0))
                .height(Dim::px(480.0));
            ui.container(ROOT_KEY, root_desc, |col| {
                col.address_bar(BAR_KEY, self.desc.clone(), &self.bar_state);
            });
        }
    }

    let mut desc = AddressBarDesc::new(
        Rect::new(8.0, 8.0, 704.0, 36.0),
        vec!["Root".into(), "Projects".into()],
    )
    .with_breadcrumb_dropdown_items(vec![
        BreadcrumbDropdownItem::new("Alpha", "/Root/Alpha"),
        BreadcrumbDropdownItem::new("Projects", "/Root/Projects"),
        BreadcrumbDropdownItem::new("Reports", "/Root/Reports"),
    ])
    .with_breadcrumb_dropdown_footer(
        InputDropdownFooter::default()
            .with_caption("Type to filter")
            .with_shortcuts(vec![InputDropdownShortcutItem::new("Filter", "Ctrl+F")]),
    );
    desc.viewport = Some(Rect::new(0.0, 0.0, 720.0, 480.0));

    let mut bar_state = AddressBarState::new();
    bar_state.open_breadcrumb_dropdown(BreadcrumbDropdownAnchor::Root);

    let mut rt = AppRuntime::new(
        BreadcrumbHostApp {
            bar_state,
            desc: desc.clone(),
        },
        Vec2::new(720.0, 480.0),
    );
    let _ = rt.frame(0.0);

    assert!(
        rt.scene().node_spans.contains_key(&BDD_TEXT_OVERLAY_NODE),
        "unfiltered breadcrumb dropdown must emit host text overlay runs"
    );

    let _ = rt
        .application_mut()
        .bar_state
        .handle_text_event(&desc, &TextInputEvent::Insert("Pro".to_owned()));
    rt.invalidate();
    let _ = rt.frame(0.016);

    assert!(
        !rt.scene().node_spans.contains_key(&BDD_TEXT_OVERLAY_NODE),
        "filtered breadcrumb dropdown must not emit duplicate host text overlay runs"
    );
    let layout = compute_layout(&desc);
    let bdd_filtered = layout
        .compute_breadcrumb_dropdown_layout_for_state(&desc, &rt.app().bar_state)
        .expect("filtered breadcrumb dropdown layout");
    let sb_rect = bdd_filtered
        .search_box_rect
        .expect("filtered search box rect");
    assert_eq!(
        rt.router().pick(sb_rect.center()).map(|h| h.node),
        Some(address_bar_sub_node(
            BAR_KEY,
            AddressBarHitKind::BreadcrumbDropdownSearchBox
        )),
        "host router must hit BreadcrumbDropdownSearchBox"
    );
    assert_eq!(bdd_filtered.visible_items.len(), 1);
    let (matched_idx, matched_row_rect) = bdd_filtered.visible_items[0];
    assert_eq!(matched_idx, 1);
    assert_eq!(
        rt.router().pick(matched_row_rect.center()).map(|h| h.node),
        Some(address_bar_sub_node(
            BAR_KEY,
            AddressBarHitKind::BreadcrumbDropdownItem(1)
        )),
        "host router must hit shifted filtered breadcrumb row"
    );

    let footer_rect = bdd_filtered
        .footer_rect
        .expect("breadcrumb dropdown footer rect");
    let btn = unbound_widgets::INPUT_DROPDOWN_KEYBOARD_BUTTON_SIZE;
    let kb_rect = Rect::new(
        (footer_rect.max().x - btn - 6.0).max(footer_rect.origin.x + 4.0),
        footer_rect.origin.y + (footer_rect.height() - btn) * 0.5,
        btn,
        btn,
    );
    let _ = rt.pointer_move(kb_rect.center());
    let _ = rt.frame(0.032);
    let bdd_key = address_bar_breadcrumb_dropdown_overlay_key(BAR_KEY);
    let popover_key = input_dropdown_shortcut_popover_key(bdd_key);
    assert!(
        rt.overlays().stack().contains(popover_key),
        "hovering breadcrumb footer keyboard icon must register secondary shortcut popover"
    );

    let (_, consumed) =
        rt.key_with_repeat_consumed(AppKey::Escape, true, Modifiers::default(), false);
    let _ = rt.frame(0.048);
    assert!(consumed);
    assert!(
        !rt.overlays().stack().contains(popover_key),
        "Escape must dismiss secondary shortcut popover first"
    );
    assert!(
        rt.overlays().stack().contains(bdd_key),
        "breadcrumb dropdown must stay open after dismissing shortcut popover"
    );

    let _ = rt
        .application_mut()
        .bar_state
        .handle_text_event(&desc, &TextInputEvent::Insert("zzz".to_owned()));
    rt.invalidate();
    let _ = rt.frame(0.064);
    assert!(
        !rt.scene().node_spans.contains_key(&BDD_TEXT_OVERLAY_NODE),
        "empty filtered breadcrumb dropdown must not double-draw empty label in host"
    );
}

#[test]
fn context_menu_above_non_empty_search_box_dismisses_before_clearing_query() {
    const ROOT_KEY: u64 = 0x9449_0001;
    const SEARCH_KEY: u64 = 0x9449_0002;
    const ANCHOR_KEY: u64 = 0x9449_0003;
    const MENU_KEY: u64 = 0x9449_0004;

    struct SearchUnderContextMenuApp {
        menu: ContextMenuState,
        dismissed: Vec<u64>,
    }

    impl Application for SearchUnderContextMenuApp {
        type State = ();

        fn init(&mut self, _ctx: &mut AppContext) {}

        fn reduce(
            &mut self,
            _state: &mut Self::State,
            event: AppEvent,
            _ctx: &mut AppContext,
        ) -> EventOutcome {
            if let AppEvent::OverlayDismissed { node } = event {
                self.dismissed.push(node);
                if node == MENU_KEY {
                    self.menu.close(ContextClose::Escape);
                    return EventOutcome::new(DirtyFlags::ALL);
                }
            }
            EventOutcome::new(DirtyFlags::NONE)
        }

        fn view(&mut self, _state: &Self::State, ui: &mut ViewBuilder<'_>) {
            ui.container(
                ROOT_KEY,
                RawNodeDesc::container()
                    .column()
                    .size(800.0, 600.0)
                    .gap(12.0),
                |col| {
                    col.search_box(
                        SEARCH_KEY,
                        SearchBoxDesc::new(Rect::new(0.0, 0.0, 280.0, 32.0))
                            .with_placeholder("Search"),
                    );
                    col.button(
                        ANCHOR_KEY,
                        ButtonDesc::new(Rect::new(20.0, 60.0, 100.0, 32.0), "Anchor"),
                    );
                },
            );
            if self.menu.is_open() {
                let menu_desc = MenuDesc::context_menu(
                    Rect::new(0.0, 0.0, 180.0, 0.0),
                    vec![MenuItem::action("Copy"), MenuItem::action("Paste")],
                );
                ui.context_menu(MENU_KEY, menu_desc, &self.menu);
            }
        }
    }

    let mut rt = AppRuntime::new(
        SearchUnderContextMenuApp {
            menu: ContextMenuState::new(),
            dismissed: Vec::new(),
        },
        Vec2::new(800.0, 600.0),
    );
    let _ = rt.frame(0.0);

    rt.focus_node(Some(SEARCH_KEY));
    let _ = rt.text("rust");
    let _ = rt.frame(0.016);
    assert_eq!(rt.search_box_value(SEARCH_KEY).as_deref(), Some("rust"));

    rt.application_mut()
        .menu
        .open_at(Vec2::new(120.0, 120.0), ANCHOR_KEY, None);
    rt.invalidate();
    let _ = rt.frame(0.032);
    assert!(rt.overlays().stack().contains(MENU_KEY));

    let (_, consumed) =
        rt.key_with_repeat_consumed(AppKey::Escape, true, Modifiers::default(), false);
    let _ = rt.frame(0.048);
    assert!(consumed);
    assert!(!rt.app().menu.is_open());
    assert_eq!(rt.app().dismissed, vec![MENU_KEY]);
    assert_eq!(rt.search_box_value(SEARCH_KEY).as_deref(), Some("rust"));

    let (_, consumed_clear) =
        rt.key_with_repeat_consumed(AppKey::Escape, true, Modifiers::default(), false);
    let _ = rt.frame(0.064);
    assert!(consumed_clear);
    assert_eq!(rt.search_box_value(SEARCH_KEY).as_deref(), Some(""));
}

#[test]
fn window_overlay_and_tooltip_first_click_dispatches_click_immediately() {
    const ROOT_KEY: u64 = 0x1983_0001;
    const BTN_WRAP_KEY: u64 = 0x1983_0002;
    const BTN_KEY: u64 = 0x1983_0003;
    const WIN_OV_KEY: u64 = 0x1983_0004;
    const WIN_OV_BODY_KEY: u64 = 0x1983_0005;

    struct WindowOverlayTooltipApp {
        clicks: Vec<u64>,
        dismissed: Vec<u64>,
    }

    impl Application for WindowOverlayTooltipApp {
        type State = ();

        fn init(&mut self, _ctx: &mut AppContext) {}

        fn reduce(
            &mut self,
            _state: &mut Self::State,
            event: AppEvent,
            _ctx: &mut AppContext,
        ) -> EventOutcome {
            match event {
                AppEvent::Click { node, .. } if node == BTN_KEY => {
                    self.clicks.push(node);
                    EventOutcome::new(DirtyFlags::NONE)
                }
                AppEvent::OverlayDismissed { node } => {
                    self.dismissed.push(node);
                    EventOutcome::new(DirtyFlags::NONE)
                }
                _ => EventOutcome::new(DirtyFlags::NONE),
            }
        }

        fn view(&mut self, _state: &Self::State, ui: &mut ViewBuilder<'_>) {
            let viewport = Rect::new(0.0, 0.0, 800.0, 600.0);
            let btn_rect = Rect::new(40.0, 40.0, 120.0, 36.0);
            ui.container(
                ROOT_KEY,
                RawNodeDesc::container().column().size(800.0, 600.0),
                |root| {
                    root.container(
                        BTN_WRAP_KEY,
                        RawNodeDesc::container().absolute().bounds(
                            btn_rect.origin.x,
                            btn_rect.origin.y,
                            btn_rect.width(),
                            btn_rect.height(),
                        ),
                        |c| {
                            c.button(BTN_KEY, ButtonDesc::label("Toolbar Action"));
                        },
                    );
                },
            );
            ui.tooltip_for(
                BTN_KEY,
                TooltipDesc::labeled(btn_rect, viewport, "Toolbar action tooltip"),
            );
            let win_ov_bounds = Rect::new(500.0, 20.0, 240.0, 44.0);
            let _ = ui.overlay_layer(
                WIN_OV_KEY,
                OverlayEntry::window_overlay(WIN_OV_KEY, win_ov_bounds),
                |ov| {
                    ov.spacer(WIN_OV_BODY_KEY);
                },
            );
        }
    }

    let mut rt = AppRuntime::new(
        WindowOverlayTooltipApp {
            clicks: Vec::new(),
            dismissed: Vec::new(),
        },
        Vec2::new(800.0, 600.0),
    );
    let _ = rt.frame(0.0);
    assert!(
        rt.overlays().stack().contains(WIN_OV_KEY),
        "WindowOverlay must be mounted"
    );

    let btn_center = rt
        .widget_rect(BTN_KEY)
        .expect("toolbar button must lay out")
        .center();
    rt.pointer_move(btn_center);
    let _ = rt.tick_with_clock(0.1, 0.45);
    let _ = rt.frame(0.016);
    assert_eq!(
        rt.active_managed_tooltip(),
        Some(BTN_KEY),
        "managed tooltip must activate when WindowOverlay is present"
    );
    assert!(
        rt.overlays()
            .stack()
            .entries()
            .iter()
            .any(|e| e.kind == OverlayKind::Tooltip),
        "managed tooltip overlay must be mounted in OverlayStack before first click"
    );

    rt.pointer_down(btn_center, PointerButton::Left);
    rt.pointer_up(btn_center, PointerButton::Left);
    let _ = rt.frame(0.032);
    assert!(
        !rt.overlays()
            .stack()
            .entries()
            .iter()
            .any(|e| e.kind == OverlayKind::Tooltip),
        "first click must dismiss managed Tooltip"
    );
    assert!(
        rt.overlays().stack().contains(WIN_OV_KEY),
        "persistent WindowOverlay must remain open after clicking toolbar button"
    );
    assert!(
        !rt.app().dismissed.is_empty() && !rt.app().dismissed.contains(&WIN_OV_KEY),
        "first click must emit OverlayDismissed only for Tooltip, never for WindowOverlay"
    );
    assert_eq!(
        rt.app().clicks,
        vec![BTN_KEY],
        "first left click under WindowOverlay + Tooltip must dispatch Click immediately"
    );
}

#[test]
fn modal_button_with_tooltip_first_click_dispatches_click_immediately() {
    const ROOT_KEY: u64 = 0x1983_0101;
    const BG_BTN_WRAP_KEY: u64 = 0x1983_0102;
    const BG_BTN_KEY: u64 = 0x1983_0103;
    const MODAL_SCRIM_KEY: u64 = 0x1983_0104;
    const MODAL_DLG_KEY: u64 = 0x1983_0105;
    const MODAL_BTN_KEY: u64 = 0x1983_0106;

    struct ModalTooltipApp {
        clicks: Vec<u64>,
    }

    impl Application for ModalTooltipApp {
        type State = ();

        fn init(&mut self, _ctx: &mut AppContext) {}

        fn reduce(
            &mut self,
            _state: &mut Self::State,
            event: AppEvent,
            _ctx: &mut AppContext,
        ) -> EventOutcome {
            if let AppEvent::Click { node, .. } = event {
                if node == MODAL_BTN_KEY || node == BG_BTN_KEY {
                    self.clicks.push(node);
                }
            }
            EventOutcome::new(DirtyFlags::NONE)
        }

        fn view(&mut self, _state: &Self::State, ui: &mut ViewBuilder<'_>) {
            let viewport = Rect::new(0.0, 0.0, 800.0, 600.0);
            ui.container(
                ROOT_KEY,
                RawNodeDesc::container().column().size(800.0, 600.0),
                |root| {
                    root.container(
                        BG_BTN_WRAP_KEY,
                        RawNodeDesc::container()
                            .absolute()
                            .bounds(20.0, 20.0, 120.0, 36.0),
                        |c| {
                            c.button(BG_BTN_KEY, ButtonDesc::label("Background"));
                        },
                    );
                },
            );
            ui.modal_scrim(MODAL_SCRIM_KEY, MODAL_DLG_KEY, 360.0, 220.0, |dlg| {
                dlg.button(
                    MODAL_BTN_KEY,
                    ButtonDesc::new(Rect::new(0.0, 0.0, 140.0, 36.0), "Confirm"),
                );
            });
            ui.tooltip_for(
                MODAL_BTN_KEY,
                TooltipDesc::labeled(Rect::new(0.0, 0.0, 0.0, 0.0), viewport, "Confirm action"),
            );
        }
    }

    let mut rt = AppRuntime::new(
        ModalTooltipApp { clicks: Vec::new() },
        Vec2::new(800.0, 600.0),
    );
    let _ = rt.frame(0.0);
    assert!(rt.overlays().stack().contains(MODAL_SCRIM_KEY));

    let modal_btn_center = rt
        .widget_rect(MODAL_BTN_KEY)
        .expect("modal button must lay out")
        .center();
    rt.pointer_move(modal_btn_center);
    let _ = rt.tick_with_clock(0.1, 0.45);
    let _ = rt.frame(0.016);
    assert_eq!(
        rt.active_managed_tooltip(),
        Some(MODAL_BTN_KEY),
        "managed tooltip must activate for button inside Modal"
    );
    assert!(
        rt.overlays()
            .stack()
            .entries()
            .iter()
            .any(|e| e.kind == OverlayKind::Tooltip),
        "managed tooltip overlay must be mounted above Modal before first click"
    );

    rt.pointer_down(modal_btn_center, PointerButton::Left);
    rt.pointer_up(modal_btn_center, PointerButton::Left);
    let _ = rt.frame(0.032);
    assert!(
        !rt.overlays()
            .stack()
            .entries()
            .iter()
            .any(|e| e.kind == OverlayKind::Tooltip),
        "first click on modal button must dismiss Tooltip"
    );
    assert!(
        rt.overlays().stack().contains(MODAL_SCRIM_KEY),
        "Modal must stay open after clicking its internal button"
    );
    assert_eq!(
        rt.app().clicks,
        vec![MODAL_BTN_KEY],
        "first left click on modal button with active Tooltip must dispatch Click immediately"
    );

    let bg_center = Vec2::new(80.0, 38.0);
    rt.pointer_down(bg_center, PointerButton::Left);
    rt.pointer_up(bg_center, PointerButton::Left);
    let _ = rt.frame(0.048);
    assert_eq!(
        rt.app().clicks,
        vec![MODAL_BTN_KEY],
        "clicking outside Modal must remain blocked by modal barrier"
    );
}

#[test]
fn non_pass_through_popover_outside_first_click_still_consumes_without_clicking_underlying_button()
{
    const ROOT_KEY: u64 = 0x1983_0201;
    const BTN_WRAP_KEY: u64 = 0x1983_0202;
    const BTN_KEY: u64 = 0x1983_0203;
    const POPOVER_KEY: u64 = 0x1983_0204;
    const POPOVER_BODY_KEY: u64 = 0x1983_0205;

    struct PopoverConsumeApp {
        popover_open: bool,
        clicks: Vec<u64>,
        dismissed: Vec<u64>,
    }

    impl Application for PopoverConsumeApp {
        type State = ();

        fn init(&mut self, _ctx: &mut AppContext) {}

        fn reduce(
            &mut self,
            _state: &mut Self::State,
            event: AppEvent,
            _ctx: &mut AppContext,
        ) -> EventOutcome {
            match event {
                AppEvent::Click { node, .. } if node == BTN_KEY => {
                    self.clicks.push(node);
                    EventOutcome::new(DirtyFlags::NONE)
                }
                AppEvent::OverlayDismissed { node } => {
                    self.dismissed.push(node);
                    if node == POPOVER_KEY {
                        self.popover_open = false;
                        return EventOutcome::new(DirtyFlags::ALL);
                    }
                    EventOutcome::new(DirtyFlags::NONE)
                }
                _ => EventOutcome::new(DirtyFlags::NONE),
            }
        }

        fn view(&mut self, _state: &Self::State, ui: &mut ViewBuilder<'_>) {
            ui.container(
                ROOT_KEY,
                RawNodeDesc::container().column().size(800.0, 600.0),
                |root| {
                    root.container(
                        BTN_WRAP_KEY,
                        RawNodeDesc::container()
                            .absolute()
                            .bounds(40.0, 40.0, 120.0, 36.0),
                        |c| {
                            c.button(BTN_KEY, ButtonDesc::label("Underlying"));
                        },
                    );
                },
            );
            if self.popover_open {
                let _ = ui.flyout_simple(
                    POPOVER_KEY,
                    FlyoutDesc::floating(Vec2::new(360.0, 180.0), 200.0)
                        .with_sizing(FlyoutSizing::fixed(200.0, 120.0))
                        .with_auto_focus_on_open(false),
                    |pop| {
                        pop.spacer(POPOVER_BODY_KEY);
                    },
                );
            }
        }
    }

    let mut rt = AppRuntime::new(
        PopoverConsumeApp {
            popover_open: true,
            clicks: Vec::new(),
            dismissed: Vec::new(),
        },
        Vec2::new(800.0, 600.0),
    );
    let _ = rt.frame(0.0);
    assert!(rt.overlays().stack().contains(POPOVER_KEY));

    let btn_center = rt
        .widget_rect(BTN_KEY)
        .expect("underlying button must lay out")
        .center();

    rt.pointer_down(btn_center, PointerButton::Left);
    rt.pointer_up(btn_center, PointerButton::Left);
    let _ = rt.frame(0.016);
    assert!(!rt.app().popover_open);
    assert_eq!(rt.app().dismissed, vec![POPOVER_KEY]);
    assert!(
        rt.app().clicks.is_empty(),
        "outside first click on non-pass-through Popover must consume pointer without triggering underlying button"
    );

    rt.pointer_down(btn_center, PointerButton::Left);
    rt.pointer_up(btn_center, PointerButton::Left);
    let _ = rt.frame(0.032);
    assert_eq!(rt.app().clicks, vec![BTN_KEY]);
}

#[test]
fn hover_preview_topmost_non_blocking_cascade_and_open_overlay_contract() {
    use unbound_abi::LayerTier;

    const ROOT_KEY: u64 = 0x2113_0000;
    const BTN_WRAP_KEY: u64 = 0x2113_0005;
    const BTN_KEY: u64 = 0x2113_0001;
    const POPOVER_KEY: u64 = 0x2113_0002;
    const HOVER_PREVIEW_KEY: u64 = 0x2113_0003;
    const IMPERATIVE_HP_KEY: u64 = 0x2113_0004;

    struct HoverPreviewContractApp {
        popover_open: bool,
        show_hover_preview: bool,
        dismissed: Vec<u64>,
    }

    impl Application for HoverPreviewContractApp {
        type State = ();

        fn init(&mut self, _ctx: &mut AppContext) {}

        fn reduce(
            &mut self,
            _state: &mut Self::State,
            event: AppEvent,
            _ctx: &mut AppContext,
        ) -> EventOutcome {
            if let AppEvent::OverlayDismissed { node } = event {
                self.dismissed.push(node);
                if node == POPOVER_KEY {
                    self.popover_open = false;
                    return EventOutcome::new(DirtyFlags::ALL);
                }
            }
            EventOutcome::new(DirtyFlags::NONE)
        }

        fn view(&mut self, _state: &Self::State, ui: &mut ViewBuilder<'_>) {
            let viewport = Rect::new(0.0, 0.0, 800.0, 600.0);
            ui.container(
                ROOT_KEY,
                RawNodeDesc::container().column().size(800.0, 600.0),
                |root| {
                    root.container(
                        BTN_WRAP_KEY,
                        RawNodeDesc::container()
                            .absolute()
                            .bounds(20.0, 20.0, 140.0, 36.0),
                        |c| {
                            c.button(BTN_KEY, ButtonDesc::label("Hover Me"));
                        },
                    );
                },
            );
            ui.tooltip_for(
                BTN_KEY,
                TooltipDesc::labeled(Rect::new(0.0, 0.0, 0.0, 0.0), viewport, "Managed Tip"),
            );

            if self.popover_open {
                ui.overlay_layer(
                    POPOVER_KEY,
                    OverlayEntry::popover(
                        POPOVER_KEY,
                        unbound_widgets::overlay::OverlayAnchor::Mounted(
                            unbound_widgets::overlay::MountedKey::from_raw(BTN_KEY),
                        ),
                        Rect::new(20.0, 120.0, 180.0, 100.0),
                    ),
                    |ui| {
                        ui.container(
                            POPOVER_KEY + 10,
                            RawNodeDesc::container().size(180.0, 100.0),
                            |_| {},
                        );
                    },
                );
            }

            if self.show_hover_preview {
                ui.overlay_layer(
                    HOVER_PREVIEW_KEY,
                    OverlayEntry::hover_preview(
                        HOVER_PREVIEW_KEY,
                        BTN_KEY,
                        Rect::new(300.0, 80.0, 220.0, 140.0),
                    ),
                    |ui| {
                        ui.container(
                            HOVER_PREVIEW_KEY + 10,
                            RawNodeDesc::container().size(220.0, 140.0),
                            |_| {},
                        );
                    },
                );
            }
        }
    }

    let mut rt = AppRuntime::new(
        HoverPreviewContractApp {
            popover_open: true,
            show_hover_preview: true,
            dismissed: Vec::new(),
        },
        Vec2::new(800.0, 600.0),
    );
    let _ = rt.frame(0.0);

    assert!(rt.overlays().stack().contains(POPOVER_KEY));
    assert!(rt.overlays().stack().contains(HOVER_PREVIEW_KEY));
    assert!(rt.overlays().is_non_blocking_overlay(HOVER_PREVIEW_KEY));

    let outside = Vec2::new(700.0, 500.0);
    rt.pointer_down(outside, PointerButton::Left);
    rt.pointer_up(outside, PointerButton::Left);
    let _ = rt.frame(0.016);
    assert!(
        !rt.app().popover_open,
        "outside click must pass through HoverPreview and dismiss underlying Popover"
    );
    assert_eq!(rt.app().dismissed, vec![POPOVER_KEY]);
    assert!(
        rt.overlays().stack().contains(HOVER_PREVIEW_KEY),
        "HoverPreview lifecycle must not be closed by outside click cascade"
    );

    let (_, consumed) =
        rt.key_with_repeat_consumed(AppKey::Escape, true, Modifiers::default(), false);
    let _ = rt.frame(0.032);
    assert!(
        !consumed,
        "Escape must not be consumed by OverlayKind::HoverPreview"
    );
    assert!(
        rt.overlays().stack().contains(HOVER_PREVIEW_KEY),
        "Escape must not dismiss OverlayKind::HoverPreview"
    );

    let btn_center = rt
        .widget_rect(BTN_KEY)
        .expect("button must lay out")
        .center();
    rt.pointer_move(btn_center);
    let _ = rt.tick_with_clock(0.1, 0.50);
    let _ = rt.frame(0.048);
    assert_eq!(
        rt.active_managed_tooltip(),
        Some(BTN_KEY),
        "HoverPreview must not suppress managed Tooltip"
    );
    assert!(
        rt.overlays()
            .stack()
            .entries()
            .iter()
            .any(|e| e.kind == OverlayKind::Tooltip),
        "managed Tooltip must be mounted in TopMost high subband"
    );

    let _ = rt.open_overlay(OverlayEntry::hover_preview(
        IMPERATIVE_HP_KEY,
        BTN_KEY,
        Rect::new(400.0, 260.0, 200.0, 120.0),
    ));
    assert_eq!(
        rt.active_managed_tooltip(),
        Some(BTN_KEY),
        "AppRuntime::open_overlay with HoverPreview must not dismiss active managed Tooltip"
    );

    let _ = rt.frame(0.064);
    const {
        assert!(LayerTier::TOP_MOST_TOOLTIP_BASE > LayerTier::TOP_MOST_BASE);
    }
}

#[test]
fn address_bar_focused_two_stage_escape_controlled_and_uncontrolled_and_modal_priority() {
    use unbound_widgets::AddressBarEvent;

    const ROOT_KEY: u64 = 0x9449_0001;
    const BAR_KEY: u64 = 0x9449_0002;
    const MODAL_KEY: u64 = 0x9449_0003;

    struct TwoStageBarApp {
        show_strong_modal: bool,
        dismissed: Vec<u64>,
    }

    impl Application for TwoStageBarApp {
        type State = ();
        fn init(&mut self, _ctx: &mut AppContext) {}
        fn reduce(
            &mut self,
            _state: &mut Self::State,
            event: AppEvent,
            _ctx: &mut AppContext,
        ) -> EventOutcome {
            if let AppEvent::OverlayDismissed { node } = event {
                self.dismissed.push(node);
            }
            EventOutcome::new(DirtyFlags::NONE)
        }
        fn view(&mut self, _state: &Self::State, ui: &mut ViewBuilder<'_>) {
            let root_desc = RawNodeDesc::container()
                .column()
                .width(Dim::px(640.0))
                .height(Dim::px(420.0));
            ui.container(ROOT_KEY, root_desc, |col| {
                let desc = AddressBarDesc::new(
                    Rect::new(8.0, 8.0, 624.0, 32.0),
                    vec!["Root".into(), "Projects".into()],
                )
                .with_history_paths(vec!["/Root/Projects".into(), "/Root/Docs".into()]);
                col.add(BAR_KEY, desc);
                if self.show_strong_modal {
                    let modal = OverlayEntry::modal(
                        MODAL_KEY,
                        Rect::new(80.0, 80.0, 300.0, 180.0),
                        unbound_input::ScopeId::from_raw(MODAL_KEY),
                    )
                    .with_escape_policy(unbound_input::EscapePolicy::StrongModal);
                    col.overlay_layer(MODAL_KEY, modal, |_ov| {});
                }
            });
        }
    }

    let mut rt = AppRuntime::new(
        TwoStageBarApp {
            show_strong_modal: false,
            dismissed: Vec::new(),
        },
        Vec2::new(640.0, 420.0),
    );
    let _ = rt.frame(0.0);
    {
        let mut store = rt.context().state_store_mut();
        let st = store.entry::<AddressBarState>(BAR_KEY);
        st.begin_edit("/Root/Projects");
        let desc = AddressBarDesc::new(
            Rect::new(8.0, 8.0, 624.0, 32.0),
            vec!["Root".into(), "Projects".into()],
        )
        .with_history_paths(vec!["/Root/Projects".into(), "/Root/Docs".into()]);
        let _ = st.handle_text_event(&desc, &TextInputEvent::Insert("/Root/Draft".into()));
    }
    rt.invalidate();
    let _ = rt.frame(0.016);
    {
        let store = rt.state_store();
        let st = store
            .get::<AddressBarState>(BAR_KEY)
            .expect("AddressBarState must be mounted");
        assert!(st.editing);
        assert!(st.dropdown_open);
    }
    rt.focus_node(Some(BAR_KEY));

    let (_, consumed1) =
        rt.key_with_repeat_consumed(AppKey::Escape, true, Modifiers::default(), false);
    assert!(consumed1);
    {
        let mut store = rt.context().state_store_mut();
        let st = store
            .get_mut::<AddressBarState>(BAR_KEY)
            .expect("AddressBarState must be mounted");
        assert!(!st.dropdown_open, "first Escape must close dropdown");
        assert!(st.editing, "first Escape must preserve editing mode");
        assert_eq!(
            st.edit_buffer.as_str(),
            "/Root/Draft",
            "first Escape must preserve typed text"
        );
        let events = st.drain_events();
        assert!(
            events.contains(&AddressBarEvent::HistoryDropdownToggled(false)),
            "first Escape must emit HistoryDropdownToggled(false), got: {events:?}"
        );
    }

    let dirty2 = rt.dispatch(AppEvent::Key {
        key: AppKey::Escape,
        pressed: true,
        modifiers: Modifiers::default(),
    });
    assert!(dirty2.contains(DirtyFlags::ALL));
    assert_eq!(
        rt.context().focused_raw(),
        None,
        "second Escape on uncontrolled AddressBar must blur focus"
    );
    {
        let mut store = rt.context().state_store_mut();
        let st = store
            .get_mut::<AddressBarState>(BAR_KEY)
            .expect("AddressBarState must be mounted");
        assert!(!st.editing, "second Escape must exit editing mode");
        assert_eq!(
            st.edit_buffer.as_str(),
            "/Root/Projects",
            "second Escape must restore origin path from begin_edit"
        );
        let events = st.drain_events();
        assert!(
            events.contains(&AddressBarEvent::EditCancelled),
            "second Escape must emit EditCancelled, got: {events:?}"
        );
    }

    {
        let mut store = rt.context().state_store_mut();
        let st = store
            .get_mut::<AddressBarState>(BAR_KEY)
            .expect("AddressBarState must be mounted");
        st.begin_edit("/Root/Projects");
    }
    rt.application_mut().show_strong_modal = true;
    rt.invalidate();
    let _ = rt.frame(0.032);
    rt.focus_node(Some(BAR_KEY));
    let (_, consumed_modal) =
        rt.key_with_repeat_consumed(AppKey::Escape, true, Modifiers::default(), false);
    assert!(consumed_modal);
    assert!(
        rt.overlays().stack().contains(MODAL_KEY),
        "StrongModal must block AddressBar Escape penetration"
    );
}

#[test]
fn address_bar_unfocused_escape_closes_uncontrolled_widget_state_store_dropdown() {
    const ROOT_KEY: u64 = 0x944A_0001;
    const BAR_KEY: u64 = 0x944A_0002;

    struct UnfocusedFallbackApp {
        bar_state: AddressBarState,
    }

    impl Application for UnfocusedFallbackApp {
        type State = ();
        fn init(&mut self, _ctx: &mut AppContext) {}
        fn reduce(
            &mut self,
            _state: &mut Self::State,
            _event: AppEvent,
            _ctx: &mut AppContext,
        ) -> EventOutcome {
            EventOutcome::new(DirtyFlags::NONE)
        }
        fn view(&mut self, _state: &Self::State, ui: &mut ViewBuilder<'_>) {
            let root_desc = RawNodeDesc::container()
                .column()
                .width(Dim::px(640.0))
                .height(Dim::px(420.0));
            ui.container(ROOT_KEY, root_desc, |col| {
                let desc = AddressBarDesc::new(
                    Rect::new(8.0, 8.0, 624.0, 32.0),
                    vec!["Root".into(), "Projects".into()],
                )
                .with_history_paths(vec!["/Root/Projects".into()]);
                col.address_bar(BAR_KEY, desc, &self.bar_state);
            });
        }
    }

    let mut bar_state = AddressBarState::new();
    bar_state.dropdown_open = true;
    let mut rt = AppRuntime::new(UnfocusedFallbackApp { bar_state }, Vec2::new(640.0, 420.0));
    let _ = rt.frame(0.0);

    let dropdown_key = address_bar_dropdown_overlay_key(BAR_KEY);
    assert!(rt.overlays().stack().contains(dropdown_key));
    let (_, consumed) =
        rt.key_with_repeat_consumed(AppKey::Escape, true, Modifiers::default(), false);
    assert!(consumed);
    assert!(!rt.overlays().stack().contains(dropdown_key));

    let store = rt.state_store();
    let st = store
        .get::<AddressBarState>(BAR_KEY)
        .expect("AddressBarState must exist in WidgetStateStore");
    assert!(
        !st.dropdown_open,
        "unfocused Escape fallback must close AddressBarState.dropdown_open in WidgetStateStore"
    );
}

#[test]
fn controlled_address_bar_escape_without_dropdown_cancels_edit_restores_path_and_blurs() {
    use unbound_widgets::AddressBarEvent;

    const ROOT_KEY: u64 = 0x944B_0001;
    const BAR_KEY: u64 = 0x944B_0002;

    struct ControlledNoDropdownApp {
        bar_state: AddressBarState,
        escape_received: usize,
    }

    impl ControlledNoDropdownApp {
        fn bar_desc() -> AddressBarDesc {
            AddressBarDesc::new(
                Rect::new(8.0, 8.0, 624.0, 32.0),
                vec!["Root".into(), "Projects".into()],
            )
        }
    }

    impl Application for ControlledNoDropdownApp {
        type State = ();
        fn init(&mut self, _ctx: &mut AppContext) {}
        fn reduce(
            &mut self,
            _state: &mut Self::State,
            event: AppEvent,
            ctx: &mut AppContext,
        ) -> EventOutcome {
            if let AppEvent::Key {
                key: AppKey::Escape,
                pressed: true,
                ..
            } = event
                && self.bar_state.editing
            {
                self.escape_received += 1;
                let desc = Self::bar_desc();
                let _ = self
                    .bar_state
                    .handle_key(&desc, unbound_input::KeyChord::named("Escape"));
                if !self.bar_state.editing {
                    ctx.request_blur = true;
                }
                return EventOutcome::new(DirtyFlags::ALL);
            }
            EventOutcome::new(DirtyFlags::NONE)
        }
        fn view(&mut self, _state: &Self::State, ui: &mut ViewBuilder<'_>) {
            let root_desc = RawNodeDesc::container()
                .column()
                .width(Dim::px(640.0))
                .height(Dim::px(420.0));
            ui.container(ROOT_KEY, root_desc, |col| {
                col.address_bar(BAR_KEY, Self::bar_desc(), &self.bar_state);
            });
        }
    }

    let mut bar_state = AddressBarState::new();
    bar_state.begin_edit("/Root/Projects");
    let _ = bar_state.handle_text_event(
        &ControlledNoDropdownApp::bar_desc(),
        &TextInputEvent::Insert("/Root/Temporary".into()),
    );
    bar_state.close_dropdown();
    let _ = bar_state.drain_events();

    let mut rt = AppRuntime::new(
        ControlledNoDropdownApp {
            bar_state,
            escape_received: 0,
        },
        Vec2::new(640.0, 420.0),
    );
    let _ = rt.frame(0.0);
    rt.focus_node(Some(BAR_KEY));
    assert_eq!(rt.context().focused_raw(), Some(BAR_KEY));

    let _ = rt.key_with_repeat_consumed(AppKey::Escape, true, Modifiers::default(), false);
    let _ = rt.frame(0.016);

    assert_eq!(rt.application().escape_received, 1);
    assert!(!rt.application().bar_state.editing);
    assert_eq!(
        rt.application().bar_state.current_edit_text(),
        "/Root/Projects"
    );
    assert_eq!(
        rt.application().bar_state.edit_buffer.as_str(),
        "/Root/Projects"
    );
    assert_eq!(rt.context().focused_raw(), None);
    assert_eq!(
        rt.application_mut().bar_state.drain_events(),
        vec![AddressBarEvent::EditCancelled]
    );
}

#[test]
fn controlled_address_bar_escape_with_dropdown_two_stage_exit() {
    use unbound_widgets::AddressBarEvent;

    const ROOT_KEY: u64 = 0x944C_0001;
    const BAR_KEY: u64 = 0x944C_0002;

    struct ControlledTwoStageApp {
        bar_state: AddressBarState,
        dismissed: Vec<u64>,
        escape_keys_seen: usize,
    }

    impl ControlledTwoStageApp {
        fn bar_desc() -> AddressBarDesc {
            AddressBarDesc::new(
                Rect::new(8.0, 8.0, 624.0, 32.0),
                vec!["Root".into(), "Projects".into()],
            )
            .with_history_paths(vec!["/Root/Projects".into(), "/Root/Docs".into()])
        }
    }

    impl Application for ControlledTwoStageApp {
        type State = ();
        fn init(&mut self, _ctx: &mut AppContext) {}
        fn reduce(
            &mut self,
            _state: &mut Self::State,
            event: AppEvent,
            ctx: &mut AppContext,
        ) -> EventOutcome {
            match event {
                AppEvent::OverlayDismissed { node }
                    if node == address_bar_dropdown_overlay_key(BAR_KEY) =>
                {
                    self.dismissed.push(node);
                    let _ = self.bar_state.close_dropdown();
                    EventOutcome::new(DirtyFlags::ALL)
                }
                AppEvent::Key {
                    key: AppKey::Escape,
                    pressed: true,
                    ..
                } if self.bar_state.editing => {
                    self.escape_keys_seen += 1;
                    self.bar_state.cancel_edit();
                    ctx.request_blur = true;
                    EventOutcome::new(DirtyFlags::ALL)
                }
                _ => EventOutcome::new(DirtyFlags::NONE),
            }
        }
        fn view(&mut self, _state: &Self::State, ui: &mut ViewBuilder<'_>) {
            let root_desc = RawNodeDesc::container()
                .column()
                .width(Dim::px(640.0))
                .height(Dim::px(420.0));
            ui.container(ROOT_KEY, root_desc, |col| {
                col.address_bar(BAR_KEY, Self::bar_desc(), &self.bar_state);
            });
        }
    }

    let mut bar_state = AddressBarState::new();
    bar_state.begin_edit("/Root/Projects");
    let _ = bar_state.handle_text_event(
        &ControlledTwoStageApp::bar_desc(),
        &TextInputEvent::Insert("/Root/Draft".into()),
    );
    let _ = bar_state.drain_events();

    let mut rt = AppRuntime::new(
        ControlledTwoStageApp {
            bar_state,
            dismissed: Vec::new(),
            escape_keys_seen: 0,
        },
        Vec2::new(640.0, 420.0),
    );
    let _ = rt.frame(0.0);
    let dropdown_key = address_bar_dropdown_overlay_key(BAR_KEY);
    assert!(rt.overlays().stack().contains(dropdown_key));
    rt.focus_node(Some(BAR_KEY));

    let (_, consumed1) =
        rt.key_with_repeat_consumed(AppKey::Escape, true, Modifiers::default(), false);
    assert!(consumed1);
    let _ = rt.frame(0.016);
    assert_eq!(rt.application().dismissed, vec![dropdown_key]);
    assert_eq!(rt.application().escape_keys_seen, 0);
    assert!(!rt.application().bar_state.dropdown_open);
    assert!(rt.application().bar_state.editing);
    assert_eq!(
        rt.application().bar_state.current_edit_text(),
        "/Root/Draft"
    );
    assert_eq!(rt.context().focused_raw(), Some(BAR_KEY));

    let _ = rt.key_with_repeat_consumed(AppKey::Escape, true, Modifiers::default(), false);
    let _ = rt.frame(0.032);
    assert_eq!(rt.application().escape_keys_seen, 1);
    assert!(!rt.application().bar_state.editing);
    assert_eq!(
        rt.application().bar_state.current_edit_text(),
        "/Root/Projects"
    );
    assert_eq!(rt.context().focused_raw(), None);
    assert!(
        rt.application_mut()
            .bar_state
            .drain_events()
            .contains(&AddressBarEvent::EditCancelled)
    );
}

#[test]
fn controlled_address_bar_outside_dismiss_exits_in_one_step() {
    use unbound_widgets::AddressBarEvent;

    const ROOT_KEY: u64 = 0x944D_0001;
    const BAR_KEY: u64 = 0x944D_0002;

    struct ControlledOutsideDismissApp {
        bar_state: AddressBarState,
    }

    impl ControlledOutsideDismissApp {
        fn bar_desc() -> AddressBarDesc {
            AddressBarDesc::new(
                Rect::new(8.0, 8.0, 624.0, 32.0),
                vec!["Root".into(), "Projects".into()],
            )
            .with_history_paths(vec!["/Root/Projects".into(), "/Root/Docs".into()])
        }
    }

    impl Application for ControlledOutsideDismissApp {
        type State = ();
        fn init(&mut self, _ctx: &mut AppContext) {}
        fn reduce(
            &mut self,
            _state: &mut Self::State,
            event: AppEvent,
            ctx: &mut AppContext,
        ) -> EventOutcome {
            match event {
                AppEvent::OverlayDismissed { node }
                    if node == BAR_KEY || node == address_bar_dropdown_overlay_key(BAR_KEY) =>
                {
                    self.bar_state.cancel_edit();
                    ctx.request_blur = true;
                    EventOutcome::new(DirtyFlags::ALL)
                }
                _ => EventOutcome::new(DirtyFlags::NONE),
            }
        }
        fn view(&mut self, _state: &Self::State, ui: &mut ViewBuilder<'_>) {
            let root_desc = RawNodeDesc::container()
                .column()
                .width(Dim::px(640.0))
                .height(Dim::px(420.0));
            ui.container(ROOT_KEY, root_desc, |col| {
                col.address_bar(BAR_KEY, Self::bar_desc(), &self.bar_state);
            });
        }
    }

    let mut bar_state = AddressBarState::new();
    bar_state.begin_edit("/Root/Projects");
    let _ = bar_state.handle_text_event(
        &ControlledOutsideDismissApp::bar_desc(),
        &TextInputEvent::Insert("/Root/Unsaved".into()),
    );
    let _ = bar_state.drain_events();

    let mut rt = AppRuntime::new(
        ControlledOutsideDismissApp { bar_state },
        Vec2::new(640.0, 420.0),
    );
    let _ = rt.frame(0.0);
    let dropdown_key = address_bar_dropdown_overlay_key(BAR_KEY);
    assert!(rt.overlays().stack().contains(dropdown_key));
    rt.focus_node(Some(BAR_KEY));

    let _ = rt.pointer_down(Vec2::new(500.0, 380.0), PointerButton::Left);
    let _ = rt.pointer_up(Vec2::new(500.0, 380.0), PointerButton::Left);
    let _ = rt.frame(0.016);

    assert!(!rt.overlays().stack().contains(dropdown_key));
    assert!(!rt.application().bar_state.dropdown_open);
    assert!(!rt.application().bar_state.editing);
    assert_eq!(
        rt.application().bar_state.current_edit_text(),
        "/Root/Projects"
    );
    assert_eq!(rt.context().focused_raw(), None);
    assert!(
        rt.application_mut()
            .bar_state
            .drain_events()
            .contains(&AddressBarEvent::EditCancelled)
    );
}

#[test]
fn address_bar_editing_blocks_global_escape_shortcut_and_restores_after_exit() {
    const ROOT_KEY: u64 = 0x944E_0001;
    const BAR_KEY: u64 = 0x944E_0002;
    const GLOBAL_KEY_CMD: &str = "test.address_bar.global_single_key";

    struct ShortcutGateApp {
        bar_state: AddressBarState,
        global_escape_fires: usize,
        global_command_fires: usize,
    }

    impl ShortcutGateApp {
        fn bar_desc() -> AddressBarDesc {
            AddressBarDesc::new(
                Rect::new(8.0, 8.0, 624.0, 32.0),
                vec!["Root".into(), "Projects".into()],
            )
        }
    }

    impl Application for ShortcutGateApp {
        type State = ();
        fn init(&mut self, _ctx: &mut AppContext) {}
        fn reduce(
            &mut self,
            _state: &mut Self::State,
            event: AppEvent,
            ctx: &mut AppContext,
        ) -> EventOutcome {
            match event {
                AppEvent::Command { id, .. } if id.as_str() == GLOBAL_KEY_CMD => {
                    self.global_command_fires += 1;
                    EventOutcome::new(DirtyFlags::PAINT)
                }
                AppEvent::Key {
                    key: AppKey::Escape,
                    pressed: true,
                    ..
                } => {
                    if self.bar_state.editing {
                        self.bar_state.cancel_edit();
                        ctx.request_blur = true;
                        EventOutcome::stopping(DirtyFlags::ALL)
                    } else {
                        self.global_escape_fires += 1;
                        EventOutcome::new(DirtyFlags::PAINT)
                    }
                }
                _ => EventOutcome::new(DirtyFlags::NONE),
            }
        }
        fn view(&mut self, _state: &Self::State, ui: &mut ViewBuilder<'_>) {
            let root_desc = RawNodeDesc::container()
                .column()
                .width(Dim::px(640.0))
                .height(Dim::px(420.0));
            ui.container(ROOT_KEY, root_desc, |col| {
                col.address_bar(BAR_KEY, Self::bar_desc(), &self.bar_state);
            });
        }
    }

    let mut bar_state = AddressBarState::new();
    bar_state.begin_edit("/Root/Projects");
    bar_state.close_dropdown();

    let mut rt = AppRuntime::new(
        ShortcutGateApp {
            bar_state,
            global_escape_fires: 0,
            global_command_fires: 0,
        },
        Vec2::new(640.0, 420.0),
    );
    rt.register_command(
        unbound_input::CommandMeta::new(GLOBAL_KEY_CMD, "Global Key", "Test").with_default_binding(
            unbound_input::DefaultBinding::press(unbound_input::InputChord::character('k')),
        ),
    );
    let _ = rt.frame(0.0);
    rt.focus_node(Some(BAR_KEY));

    let _ = rt.key_with_repeat_consumed(AppKey::Character('k'), true, Modifiers::default(), false);
    assert_eq!(
        rt.application().global_command_fires,
        0,
        "single-key shortcut must not fire while AddressBar is editing"
    );

    let _ = rt.key_with_repeat_consumed(AppKey::Escape, true, Modifiers::default(), false);
    let _ = rt.key_with_repeat_consumed(AppKey::Escape, false, Modifiers::default(), false);
    let _ = rt.frame(0.016);
    assert_eq!(
        rt.application().global_escape_fires,
        0,
        "global Escape action must not fire while AddressBar is editing"
    );
    assert!(!rt.application().bar_state.editing);
    assert_eq!(rt.context().focused_raw(), None);

    let _ = rt.key_with_repeat_consumed(AppKey::Escape, true, Modifiers::default(), false);
    let _ = rt.key_with_repeat_consumed(AppKey::Escape, false, Modifiers::default(), false);
    let _ = rt.key_with_repeat_consumed(AppKey::Character('k'), true, Modifiers::default(), false);
    let _ = rt.frame(0.032);
    assert_eq!(
        rt.application().global_escape_fires,
        1,
        "global Escape action must resume firing after AddressBar exits editing"
    );
    assert_eq!(
        rt.application().global_command_fires,
        1,
        "global shortcut must resume firing after AddressBar exits editing"
    );
}
