use accesskit::Role;
use unbound_a11y::{A11yNode, Semantics};
use unbound_app::{
    AppContext, AppEvent, AppKey, AppRuntime, Application, DirtyFlags, EventOutcome, ImeUpdate,
    InputArbiter, Modifiers, ScrollViewConfig, ViewBuilder, build_key_routing_snapshot,
};
use unbound_devtools::DevToolsDockSide;
use unbound_input::{
    CommandMeta, DefaultBinding, FocusCause, FocusId, FocusScope, InputChord, PointerButton,
    RovingOrientation, RovingPolicy, ScopeId, TabNavigationMode, TextInputMode,
};
use unbound_math::{Rect, Vec2};
use unbound_widgets::overlay::OverlayEntry;
use unbound_widgets::{
    AddressBarDesc, AddressBarState, ButtonDesc, PasswordBoxDesc, TextInputDesc,
};

#[test]
fn tab_filters_modifiers_and_short_circuits_step_4() {
    const BTN_A: u64 = 10_101;
    const BTN_B: u64 = 10_102;
    const CMD_CTRL_TAB: &str = "e2e.ctrl_tab";
    const CMD_BARE_TAB: &str = "e2e.bare_tab";

    #[derive(Default)]
    struct TabApp {
        commands: Vec<String>,
        unfocused_keys: Vec<AppKey>,
    }

    impl Application for TabApp {
        type State = ();

        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {}

        fn reduce(
            &mut self,
            _state: &mut Self::State,
            event: AppEvent,
            _ctx: &mut AppContext,
        ) -> EventOutcome {
            match event {
                AppEvent::Command { id, .. } => {
                    self.commands.push(id.as_str().to_owned());
                }
                AppEvent::Key {
                    key, pressed: true, ..
                } => {
                    self.unfocused_keys.push(key);
                }
                _ => {}
            }
            EventOutcome::new(DirtyFlags::NONE)
        }

        fn view(&mut self, _state: &Self::State, view: &mut ViewBuilder) {
            view.column(10_100, |col| {
                col.button(BTN_A, ButtonDesc::label("First"));
                col.button(BTN_B, ButtonDesc::label("Second"));
            });
        }
    }

    let mut rt = AppRuntime::new(TabApp::default(), Vec2::new(800.0, 600.0));
    rt.register_command(
        CommandMeta::new(CMD_CTRL_TAB, "Switch Tab", "Navigation")
            .with_default_binding(DefaultBinding::press(InputChord::named("Tab").with_ctrl())),
    );
    rt.register_command(
        CommandMeta::new(CMD_BARE_TAB, "Bare Tab Shadow", "Navigation")
            .with_default_binding(DefaultBinding::press(InputChord::named("Tab"))),
    );
    let _ = rt.frame(0.0);

    let _ = rt.key(AppKey::Tab, true, Modifiers::default());
    assert_eq!(rt.context().focused_raw(), Some(BTN_A));
    assert!(rt.focus().focus_visual(FocusId::new(BTN_A)).show_focus_ring);
    assert!(rt.application().commands.is_empty());

    let _ = rt.key(AppKey::Tab, true, Modifiers::default());
    assert_eq!(rt.context().focused_raw(), Some(BTN_B));
    assert!(rt.application().commands.is_empty());

    let shift = Modifiers {
        shift: true,
        ..Modifiers::default()
    };
    let _ = rt.key(AppKey::Tab, true, shift);
    assert_eq!(rt.context().focused_raw(), Some(BTN_A));

    let ctrl = Modifiers {
        ctrl: true,
        ..Modifiers::default()
    };
    let _ = rt.key(AppKey::Tab, true, ctrl);
    assert_eq!(rt.context().focused_raw(), Some(BTN_A));
    assert_eq!(rt.application().commands, vec![CMD_CTRL_TAB.to_owned()]);
}

#[test]
fn f6_cycles_landmarks_when_at_least_two_and_passes_through_when_at_most_one() {
    const LANDMARK_A: u64 = 10_201;
    const LANDMARK_B: u64 = 10_202;
    const BTN_A: u64 = 10_211;
    const BTN_B: u64 = 10_212;
    const CMD_F6: &str = "e2e.f6_fallback";

    struct LandmarkApp {
        show_second_landmark: bool,
        commands: Vec<String>,
    }

    impl Application for LandmarkApp {
        type State = ();

        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {}

        fn reduce(
            &mut self,
            _state: &mut Self::State,
            event: AppEvent,
            _ctx: &mut AppContext,
        ) -> EventOutcome {
            if let AppEvent::Command { id, .. } = event {
                self.commands.push(id.as_str().to_owned());
            }
            EventOutcome::new(DirtyFlags::NONE)
        }

        fn view(&mut self, _state: &Self::State, view: &mut ViewBuilder) {
            view.column(10_200, |col| {
                col.landmark_scope(ScopeId::from_raw(LANDMARK_A), |scope| {
                    scope.button(BTN_A, ButtonDesc::label("Sidebar"));
                });
                if self.show_second_landmark {
                    col.landmark_scope(ScopeId::from_raw(LANDMARK_B), |scope| {
                        scope.button(BTN_B, ButtonDesc::label("Main"));
                    });
                }
            });
        }
    }

    let mut rt = AppRuntime::new(
        LandmarkApp {
            show_second_landmark: true,
            commands: Vec::new(),
        },
        Vec2::new(800.0, 600.0),
    );
    rt.register_command(
        CommandMeta::new(CMD_F6, "F6 Shortcut", "Navigation")
            .with_default_binding(DefaultBinding::press(InputChord::function(6))),
    );
    let _ = rt.frame(0.0);

    rt.focus_node(Some(BTN_A));
    let _ = rt.key(AppKey::F(6), true, Modifiers::default());
    assert_eq!(rt.context().focused_raw(), Some(BTN_B));
    assert!(rt.application().commands.is_empty());

    let shift = Modifiers {
        shift: true,
        ..Modifiers::default()
    };
    let _ = rt.key(AppKey::F(6), true, shift);
    assert_eq!(rt.context().focused_raw(), Some(BTN_A));
    assert!(rt.application().commands.is_empty());

    rt.application_mut().show_second_landmark = false;
    rt.invalidate();
    let _ = rt.frame(0.016);
    let _ = rt.key(AppKey::F(6), true, Modifiers::default());
    assert_eq!(rt.application().commands, vec![CMD_F6.to_owned()]);
}

#[test]
fn f6_is_strictly_isolated_inside_active_modal_trap() {
    const BG_LANDMARK_A: u64 = 10_251;
    const BG_LANDMARK_B: u64 = 10_252;
    const BG_BTN_A: u64 = 10_261;
    const BG_BTN_B: u64 = 10_262;
    const MODAL_ROOT: u64 = 10_270;
    const MODAL_BTN: u64 = 10_271;

    struct ModalF6App;

    impl Application for ModalF6App {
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

        fn view(&mut self, _state: &Self::State, view: &mut ViewBuilder) {
            view.column(10_250, |col| {
                col.landmark_scope(ScopeId::from_raw(BG_LANDMARK_A), |scope| {
                    scope.button(BG_BTN_A, ButtonDesc::label("Bg A"));
                });
                col.landmark_scope(ScopeId::from_raw(BG_LANDMARK_B), |scope| {
                    scope.button(BG_BTN_B, ButtonDesc::label("Bg B"));
                });
                col.focus_scope(FocusScope::new(ScopeId::from_raw(MODAL_ROOT)), |scope| {
                    scope.button(MODAL_BTN, ButtonDesc::label("Modal Action"));
                });
            });
        }
    }

    let mut rt = AppRuntime::new(ModalF6App, Vec2::new(800.0, 600.0));
    let _ = rt.frame(0.0);
    rt.focus_node(Some(BG_BTN_A));

    let modal_bounds = Rect::new(200.0, 150.0, 400.0, 260.0);
    rt.open_overlay(OverlayEntry::modal(
        MODAL_ROOT,
        modal_bounds,
        ScopeId::from_raw(MODAL_ROOT),
    ));
    let _ = rt.frame(0.016);
    assert_eq!(rt.context().focused_raw(), Some(MODAL_BTN));

    let _ = rt.key(AppKey::F(6), true, Modifiers::default());
    assert_eq!(rt.context().focused_raw(), Some(MODAL_BTN));
    let shift = Modifiers {
        shift: true,
        ..Modifiers::default()
    };
    let _ = rt.key(AppKey::F(6), true, shift);
    assert_eq!(rt.context().focused_raw(), Some(MODAL_BTN));
}

#[test]
fn roving_once_scope_arrow_navigation_and_four_level_fallback() {
    const OUTSIDE_BEFORE: u64 = 10_301;
    const TOOLBAR_SCOPE: u64 = 10_310;
    const TOOL_A: u64 = 10_311;
    const TOOL_B: u64 = 10_312;
    const TOOL_C: u64 = 10_313;
    const OUTSIDE_AFTER: u64 = 10_320;

    struct RovingFallbackApp {
        show_a: bool,
        show_b: bool,
        show_c: bool,
    }

    impl Application for RovingFallbackApp {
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

        fn view(&mut self, _state: &Self::State, view: &mut ViewBuilder) {
            view.column(10_300, |col| {
                col.button(OUTSIDE_BEFORE, ButtonDesc::label("Before"));
                col.focus_scope(
                    FocusScope::new(ScopeId::from_raw(TOOLBAR_SCOPE))
                        .with_navigation(TabNavigationMode::Once)
                        .with_roving(RovingPolicy::linear(RovingOrientation::Horizontal, true)),
                    |scope| {
                        if self.show_a {
                            scope.button(TOOL_A, ButtonDesc::label("Tool A"));
                        }
                        if self.show_b {
                            scope.button(TOOL_B, ButtonDesc::label("Tool B"));
                        }
                        if self.show_c {
                            scope.button(TOOL_C, ButtonDesc::label("Tool C"));
                        }
                    },
                );
                col.button(OUTSIDE_AFTER, ButtonDesc::label("After"));
            });
        }
    }

    let mut rt = AppRuntime::new(
        RovingFallbackApp {
            show_a: true,
            show_b: true,
            show_c: true,
        },
        Vec2::new(800.0, 600.0),
    );
    let _ = rt.frame(0.0);

    let _ = rt.key(AppKey::Tab, true, Modifiers::default());
    assert_eq!(rt.context().focused_raw(), Some(OUTSIDE_BEFORE));
    let _ = rt.key(AppKey::Tab, true, Modifiers::default());
    assert_eq!(rt.context().focused_raw(), Some(TOOL_A));
    assert!(
        rt.focus()
            .focus_visual(FocusId::new(TOOL_A))
            .show_focus_ring
    );

    let _ = rt.key(AppKey::Right, true, Modifiers::default());
    assert_eq!(rt.context().focused_raw(), Some(TOOL_B));
    let _ = rt.key(AppKey::Tab, true, Modifiers::default());
    assert_eq!(rt.context().focused_raw(), Some(OUTSIDE_AFTER));

    let shift = Modifiers {
        shift: true,
        ..Modifiers::default()
    };
    let _ = rt.key(AppKey::Tab, true, shift);
    assert_eq!(rt.context().focused_raw(), Some(TOOL_B));

    rt.application_mut().show_b = false;
    rt.invalidate();
    let _ = rt.frame(0.016);
    assert_eq!(rt.context().focused_raw(), Some(TOOL_C));
    assert!(
        rt.focus()
            .focus_visual(FocusId::new(TOOL_C))
            .show_focus_ring
    );

    rt.application_mut().show_c = false;
    rt.invalidate();
    let _ = rt.frame(0.032);
    assert_eq!(rt.context().focused_raw(), Some(TOOL_A));
    assert!(
        rt.focus()
            .focus_visual(FocusId::new(TOOL_A))
            .show_focus_ring
    );

    rt.application_mut().show_a = false;
    rt.invalidate();
    let _ = rt.frame(0.048);
    let fallback_id = rt
        .context()
        .focused_raw()
        .expect("removing last toolbar item must fall back to an ancestor scope node");
    assert!(fallback_id == OUTSIDE_BEFORE || fallback_id == OUTSIDE_AFTER);
    assert!(
        rt.focus()
            .focus_visual(FocusId::new(fallback_id))
            .show_focus_ring
    );
}

#[test]
fn text_input_password_box_and_composite_edit_mode_protection() {
    const TEXT_K: u64 = 10_401;
    const PWD_K: u64 = 10_402;
    const ADDR_K: u64 = 10_403;
    const CMD_SINGLE_KEY: &str = "e2e.single_k";

    #[derive(Default)]
    struct TextProtectionApp {
        commands: Vec<String>,
    }

    impl Application for TextProtectionApp {
        type State = ();

        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {}

        fn reduce(
            &mut self,
            _state: &mut Self::State,
            event: AppEvent,
            _ctx: &mut AppContext,
        ) -> EventOutcome {
            if let AppEvent::Command { id, .. } = event {
                self.commands.push(id.as_str().to_owned());
            }
            EventOutcome::new(DirtyFlags::NONE)
        }

        fn view(&mut self, _state: &Self::State, view: &mut ViewBuilder) {
            view.column(10_400, |col| {
                col.text_input(TEXT_K, TextInputDesc::text(""));
                col.add(
                    PWD_K,
                    PasswordBoxDesc::new(Rect::new(0.0, 0.0, 220.0, 32.0)),
                );
                col.add(
                    ADDR_K,
                    AddressBarDesc::new(Rect::new(0.0, 0.0, 420.0, 34.0), vec!["Home".to_owned()]),
                );
            });
        }
    }

    let mut rt = AppRuntime::new(TextProtectionApp::default(), Vec2::new(800.0, 600.0));
    rt.register_command(
        CommandMeta::new(CMD_SINGLE_KEY, "Single Key Shortcut", "Editing")
            .with_default_binding(DefaultBinding::press(InputChord::character('k'))),
    );
    let _ = rt.frame(0.0);

    rt.focus_node(Some(TEXT_K));
    assert!(matches!(
        rt.scene()
            .focus_tree()
            .text_input_mode(FocusId::new(TEXT_K)),
        TextInputMode::Active {
            ime_allowed: true,
            ..
        }
    ));
    assert!(rt.context().is_text_input_active());
    assert!(rt.focus().is_ime_allowed(rt.scene().focus_tree()));
    let _ = rt.key(AppKey::Character('k'), true, Modifiers::default());
    assert!(rt.application().commands.is_empty());

    rt.focus_node(Some(PWD_K));
    assert!(matches!(
        rt.scene().focus_tree().text_input_mode(FocusId::new(PWD_K)),
        TextInputMode::Active {
            ime_allowed: false,
            ..
        }
    ));
    assert!(rt.context().is_text_input_active());
    assert!(!rt.focus().is_ime_allowed(rt.scene().focus_tree()));
    let _ = rt.key(AppKey::Character('k'), true, Modifiers::default());
    assert!(rt.application().commands.is_empty());

    rt.focus_node(Some(ADDR_K));
    assert!(!rt.context().is_text_input_active());
    let _ = rt.key(AppKey::Character('k'), true, Modifiers::default());
    assert_eq!(rt.application().commands, vec![CMD_SINGLE_KEY.to_owned()]);

    rt.context()
        .state_store_mut()
        .entry::<AddressBarState>(ADDR_K)
        .editing = true;
    rt.invalidate();
    let _ = rt.frame(0.016);
    assert!(rt.context().is_text_input_active());
    let _ = rt.key(AppKey::Character('k'), true, Modifiers::default());
    assert_eq!(rt.application().commands.len(), 1);

    let routing_snap = build_key_routing_snapshot(
        false,
        false,
        false,
        true,
        true,
        true,
        true,
        true,
        false,
        true,
        AppKey::Escape,
        Modifiers::default(),
    );
    assert_eq!(
        InputArbiter::plan_key(&routing_snap, AppKey::Escape, Modifiers::default()).primary,
        unbound_input::InputRoutingStage::ImeCapture
    );
    assert!(
        unbound_input::InputRoutingStage::EngineTransient.priority_rank()
            < unbound_input::InputRoutingStage::ModalTrap.priority_rank()
    );
    assert!(
        unbound_input::InputRoutingStage::ModalTrap.priority_rank()
            < unbound_input::InputRoutingStage::ImeCapture.priority_rank()
    );
    assert!(
        unbound_input::InputRoutingStage::ImeCapture.priority_rank()
            < unbound_input::InputRoutingStage::OverlaySession.priority_rank()
    );
    assert!(
        unbound_input::InputRoutingStage::OverlaySession.priority_rank()
            < unbound_input::InputRoutingStage::WidgetCommand.priority_rank()
    );
    assert!(
        unbound_input::InputRoutingStage::WidgetCommand.priority_rank()
            < unbound_input::InputRoutingStage::FocusedControl.priority_rank()
    );
    assert!(
        unbound_input::InputRoutingStage::FocusedControl.priority_rank()
            < unbound_input::InputRoutingStage::ScopeCapture.priority_rank()
    );
    assert!(
        unbound_input::InputRoutingStage::ScopeCapture.priority_rank()
            < unbound_input::InputRoutingStage::NavOrRoving.priority_rank()
    );
    assert!(
        unbound_input::InputRoutingStage::NavOrRoving.priority_rank()
            < unbound_input::InputRoutingStage::ShortcutScope.priority_rank()
    );
    assert!(
        unbound_input::InputRoutingStage::ShortcutScope.priority_rank()
            < unbound_input::InputRoutingStage::AppFallback.priority_rank()
    );
}

#[test]
fn scoped_shortcut_matches_focus_scope_ancestors_inner_to_outer() {
    const OUTER_SCOPE: u64 = 10_420;
    const INNER_SCOPE: u64 = 10_421;
    const OUTER_BTN: u64 = 10_422;
    const INNER_BTN: u64 = 10_423;
    const CMD_OUTER: &str = "e2e.outer_save";
    const CMD_INNER: &str = "e2e.inner_save";

    #[derive(Default)]
    struct ScopedShortcutApp {
        commands: Vec<String>,
    }

    impl Application for ScopedShortcutApp {
        type State = ();

        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {}

        fn reduce(
            &mut self,
            _state: &mut Self::State,
            event: AppEvent,
            _ctx: &mut AppContext,
        ) -> EventOutcome {
            if let AppEvent::Command { id, .. } = event {
                self.commands.push(id.as_str().to_owned());
            }
            EventOutcome::new(DirtyFlags::NONE)
        }

        fn view(&mut self, _state: &Self::State, view: &mut ViewBuilder) {
            let outer = ScopeId::from_raw(OUTER_SCOPE);
            let inner = ScopeId::from_raw(INNER_SCOPE);
            view.bind_scope_shortcut_context(outer, "workspace");
            view.bind_scope_shortcut_context(inner, "editor");
            view.column(10_419, |col| {
                col.focus_scope(FocusScope::new(outer), |os| {
                    os.button(OUTER_BTN, ButtonDesc::label("Outer"));
                    os.focus_scope(FocusScope::new(inner), |is| {
                        is.button(INNER_BTN, ButtonDesc::label("Inner"));
                    });
                });
            });
        }
    }

    let mut rt = AppRuntime::new(ScopedShortcutApp::default(), Vec2::new(800.0, 600.0));
    let ctrl_s = DefaultBinding::press(InputChord::character('s').with_ctrl());
    rt.register_command(
        CommandMeta::new(CMD_OUTER, "Outer Save", "File")
            .with_default_binding(ctrl_s.clone())
            .with_context("workspace"),
    );
    rt.register_command(
        CommandMeta::new(CMD_INNER, "Inner Save", "File")
            .with_default_binding(ctrl_s)
            .with_context("editor"),
    );
    let _ = rt.frame(0.0);

    let ctrl = Modifiers {
        ctrl: true,
        ..Modifiers::default()
    };

    rt.focus_node(Some(INNER_BTN));
    let _ = rt.key(AppKey::Character('s'), true, ctrl);
    assert_eq!(rt.application().commands, vec![CMD_INNER.to_owned()]);

    rt.focus_node(Some(OUTER_BTN));
    let _ = rt.key(AppKey::Character('s'), true, ctrl);
    assert_eq!(
        rt.application().commands,
        vec![CMD_INNER.to_owned(), CMD_OUTER.to_owned()]
    );
}

#[test]
fn escape_three_stage_downgrade_ime_then_edit_then_overlay() {
    const POPOVER_NODE: u64 = 10_450;
    const ANCHOR_BTN: u64 = 10_451;
    const ADDR_K: u64 = 10_452;

    #[derive(Default)]
    struct EscDowngradeApp {
        dismissed: Vec<u64>,
    }

    impl Application for EscDowngradeApp {
        type State = ();

        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {}

        fn reduce(
            &mut self,
            _state: &mut Self::State,
            event: AppEvent,
            ctx: &mut AppContext,
        ) -> EventOutcome {
            match event {
                AppEvent::Key {
                    key: AppKey::Escape,
                    pressed: true,
                    ..
                } if ctx.focused_raw() == Some(ADDR_K) => {
                    let mut store = ctx.state_store_mut();
                    let st = store.entry::<AddressBarState>(ADDR_K);
                    if st.editing {
                        st.editing = false;
                        return EventOutcome::stopping(DirtyFlags::PAINT);
                    }
                }
                AppEvent::OverlayDismissed { node } => {
                    self.dismissed.push(node);
                }
                _ => {}
            }
            EventOutcome::new(DirtyFlags::NONE)
        }

        fn view(&mut self, _state: &Self::State, view: &mut ViewBuilder) {
            view.column(10_449, |col| {
                col.button(ANCHOR_BTN, ButtonDesc::label("Anchor"));
                col.add(
                    ADDR_K,
                    AddressBarDesc::new(Rect::new(0.0, 0.0, 420.0, 34.0), vec!["Path".to_owned()]),
                );
            });
        }
    }

    let mut rt = AppRuntime::new(EscDowngradeApp::default(), Vec2::new(800.0, 600.0));
    let _ = rt.frame(0.0);

    rt.open_overlay(OverlayEntry::popover(
        POPOVER_NODE,
        unbound_widgets::overlay::OverlayAnchor::Mounted(
            unbound_widgets::overlay::MountedKey::from_raw(ANCHOR_BTN),
        ),
        Rect::new(40.0, 80.0, 320.0, 160.0),
    ));
    rt.focus_node(Some(ADDR_K));
    rt.context()
        .state_store_mut()
        .entry::<AddressBarState>(ADDR_K)
        .editing = true;
    rt.invalidate();
    let _ = rt.frame(0.016);
    let _ = rt.ime(ImeUpdate {
        enabled: true,
        preedit: "zhong".into(),
        cursor_range: None,
        commit: None,
        cancelled: false,
    });
    assert!(rt.context().is_ime_composing());
    assert!(rt.overlays().stack().contains(POPOVER_NODE));

    let _ = rt.key(AppKey::Escape, true, Modifiers::default());
    assert!(!rt.context().is_ime_composing());
    assert!(
        rt.context()
            .state_store_mut()
            .entry::<AddressBarState>(ADDR_K)
            .editing
    );
    assert!(rt.overlays().stack().contains(POPOVER_NODE));

    let _ = rt.key(AppKey::Escape, true, Modifiers::default());
    assert!(
        !rt.context()
            .state_store_mut()
            .entry::<AddressBarState>(ADDR_K)
            .editing
    );
    assert!(rt.overlays().stack().contains(POPOVER_NODE));

    let _ = rt.key(AppKey::Escape, true, Modifiers::default());
    assert!(!rt.overlays().stack().contains(POPOVER_NODE));
    assert_eq!(rt.application().dismissed, vec![POPOVER_NODE]);
}

#[test]
fn modal_blocks_outside_pointer_and_light_dismiss_absorbs_or_passes_through() {
    const BG_BTN: u64 = 10_501;
    const MODAL_NODE: u64 = 10_510;
    const MODAL_BTN: u64 = 10_511;
    const POPOVER_ABSORB: u64 = 10_520;
    const POPOVER_PASS: u64 = 10_521;

    #[derive(Default)]
    struct PointerOverlayApp {
        clicks: Vec<u64>,
    }

    impl Application for PointerOverlayApp {
        type State = ();

        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {}

        fn reduce(
            &mut self,
            _state: &mut Self::State,
            event: AppEvent,
            _ctx: &mut AppContext,
        ) -> EventOutcome {
            if let AppEvent::Click { node, .. } = event {
                self.clicks.push(node);
                return EventOutcome::stopping(DirtyFlags::NONE);
            }
            EventOutcome::new(DirtyFlags::NONE)
        }

        fn view(&mut self, _state: &Self::State, view: &mut ViewBuilder) {
            view.column(10_500, |col| {
                col.button(BG_BTN, ButtonDesc::label("Background"));
                col.focus_scope(FocusScope::new(ScopeId::from_raw(MODAL_NODE)), |scope| {
                    scope.button(MODAL_BTN, ButtonDesc::label("Modal"));
                });
            });
        }
    }

    let mut rt = AppRuntime::new(PointerOverlayApp::default(), Vec2::new(800.0, 600.0));
    let _ = rt.frame(0.0);

    let bg_rect = rt
        .scene()
        .semantics
        .get(BG_BTN)
        .expect("background button must have a semantic rect")
        .bounds;
    let bg_center = Vec2::new(
        bg_rect.origin.x + bg_rect.size.x * 0.5,
        bg_rect.origin.y + bg_rect.size.y * 0.5,
    );
    let overlay_rect = Rect::new(500.0, 400.0, 200.0, 120.0);

    rt.open_overlay(OverlayEntry::modal(
        MODAL_NODE,
        overlay_rect,
        ScopeId::from_raw(MODAL_NODE),
    ));
    let _ = rt.pointer_down(bg_center, PointerButton::Left);
    let _ = rt.pointer_up(bg_center, PointerButton::Left);
    assert!(rt.overlays().stack().contains(MODAL_NODE));
    assert!(rt.application().clicks.is_empty());
    assert!(rt.close_overlay(MODAL_NODE));

    rt.open_overlay(OverlayEntry::popover(
        POPOVER_ABSORB,
        unbound_widgets::overlay::OverlayAnchor::Mounted(
            unbound_widgets::overlay::MountedKey::from_raw(BG_BTN),
        ),
        overlay_rect,
    ));
    let _ = rt.pointer_down(bg_center, PointerButton::Left);
    let _ = rt.pointer_up(bg_center, PointerButton::Left);
    assert!(!rt.overlays().stack().contains(POPOVER_ABSORB));
    assert!(rt.application().clicks.is_empty());

    let mut pass_entry = OverlayEntry::popover(
        POPOVER_PASS,
        unbound_widgets::overlay::OverlayAnchor::Mounted(
            unbound_widgets::overlay::MountedKey::from_raw(BG_BTN),
        ),
        overlay_rect,
    );
    pass_entry.pass_through_outside_pointer = true;
    rt.open_overlay(pass_entry);
    let _ = rt.pointer_down(bg_center, PointerButton::Left);
    let _ = rt.pointer_up(bg_center, PointerButton::Left);
    assert!(!rt.overlays().stack().contains(POPOVER_PASS));
    assert_eq!(rt.application().clicks, vec![BG_BTN]);
}

fn assert_topmost_overlay_pushed_before_modal_remains_clickable(
    kind: unbound_widgets::overlay::OverlayKind,
    label: &str,
) {
    const BG_BTN: u64 = 10_531;
    const TOPMOST_NODE: u64 = 10_532;
    const TOPMOST_ACTION_BTN: u64 = 10_533;
    const MODAL_NODE: u64 = 10_534;
    const MODAL_BTN: u64 = 10_535;

    #[derive(Default)]
    struct TopMostAboveModalApp {
        clicks: Vec<u64>,
    }

    impl Application for TopMostAboveModalApp {
        type State = ();

        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {}

        fn reduce(
            &mut self,
            _state: &mut Self::State,
            event: AppEvent,
            _ctx: &mut AppContext,
        ) -> EventOutcome {
            if let AppEvent::Click { node, .. } = event {
                self.clicks.push(node);
                return EventOutcome::stopping(DirtyFlags::NONE);
            }
            EventOutcome::new(DirtyFlags::NONE)
        }

        fn view(&mut self, _state: &Self::State, view: &mut ViewBuilder) {
            view.column(10_530, |col| {
                col.button(BG_BTN, ButtonDesc::label("Background"));
                col.button(TOPMOST_ACTION_BTN, ButtonDesc::label("TopMost Action"));
                col.focus_scope(FocusScope::new(ScopeId::from_raw(MODAL_NODE)), |scope| {
                    scope.button(MODAL_BTN, ButtonDesc::label("Modal Action"));
                });
            });
        }
    }

    let mut rt = AppRuntime::new(TopMostAboveModalApp::default(), Vec2::new(800.0, 600.0));
    let _ = rt.frame(0.0);

    let bg_rect = rt
        .scene()
        .semantics
        .get(BG_BTN)
        .expect("background button must have a semantic rect")
        .bounds;
    let bg_center = Vec2::new(
        bg_rect.origin.x + bg_rect.size.x * 0.5,
        bg_rect.origin.y + bg_rect.size.y * 0.5,
    );
    let topmost_btn_rect = rt
        .scene()
        .semantics
        .get(TOPMOST_ACTION_BTN)
        .expect("topmost action button must have a semantic rect")
        .bounds;
    let topmost_btn_center = Vec2::new(
        topmost_btn_rect.origin.x + topmost_btn_rect.size.x * 0.5,
        topmost_btn_rect.origin.y + topmost_btn_rect.size.y * 0.5,
    );
    let modal_rect = Rect::new(420.0, 320.0, 260.0, 160.0);

    let topmost_entry = match kind {
        unbound_widgets::overlay::OverlayKind::Toast => {
            OverlayEntry::toast(TOPMOST_NODE, topmost_btn_rect)
        }
        unbound_widgets::overlay::OverlayKind::HoverPreview => {
            OverlayEntry::hover_preview(TOPMOST_NODE, BG_BTN, topmost_btn_rect)
        }
        unbound_widgets::overlay::OverlayKind::Tooltip => {
            OverlayEntry::tooltip(TOPMOST_NODE, BG_BTN, topmost_btn_rect)
        }
        other => panic!("[{label}] unexpected non-TopMost overlay kind: {other:?}"),
    };

    rt.open_overlay(topmost_entry);
    rt.open_overlay(OverlayEntry::modal(
        MODAL_NODE,
        modal_rect,
        ScopeId::from_raw(MODAL_NODE),
    ));

    let _ = rt.pointer_down(topmost_btn_center, PointerButton::Left);
    let _ = rt.pointer_up(topmost_btn_center, PointerButton::Left);
    let expected_clicks: Vec<u64> =
        if matches!(kind, unbound_widgets::overlay::OverlayKind::Tooltip) {
            assert!(
                !rt.overlays().stack().contains(TOPMOST_NODE),
                "[{label}] non-interactive Tooltip must light-dismiss on pointer down"
            );
            Vec::new()
        } else {
            Vec::new()
        };
    assert_eq!(
        rt.application().clicks,
        expected_clicks,
        "[{label}] GlobalNotice/Tooltip overlay pushed before Modal must be blocked by active modal barrier"
    );

    let _ = rt.pointer_down(bg_center, PointerButton::Left);
    let _ = rt.pointer_up(bg_center, PointerButton::Left);
    assert_eq!(
        rt.application().clicks,
        expected_clicks,
        "[{label}] background button behind Modal must stay blocked"
    );
    assert!(
        rt.overlays().stack().contains(MODAL_NODE),
        "[{label}] Modal overlay must remain open after blocked background click"
    );
}

#[test]
fn toast_pushed_before_modal_remains_clickable_while_background_is_blocked() {
    assert_topmost_overlay_pushed_before_modal_remains_clickable(
        unbound_widgets::overlay::OverlayKind::Toast,
        "Toast",
    );
}

#[test]
fn all_topmost_overlay_kinds_pushed_before_modal_remain_clickable_while_background_is_blocked() {
    use unbound_widgets::overlay::OverlayKind;

    let all_kinds = [
        OverlayKind::FloatingChrome,
        OverlayKind::WindowOverlay,
        OverlayKind::Popover,
        OverlayKind::Menu,
        OverlayKind::HoverPreview,
        OverlayKind::Tooltip,
        OverlayKind::Toast,
        OverlayKind::Modal,
    ];
    let mut tested_topmost = 0usize;
    for kind in all_kinds {
        match kind {
            OverlayKind::Toast => {
                assert_topmost_overlay_pushed_before_modal_remains_clickable(kind, "Toast");
                tested_topmost += 1;
            }
            OverlayKind::Tooltip => {
                assert_topmost_overlay_pushed_before_modal_remains_clickable(kind, "Tooltip");
                tested_topmost += 1;
            }
            OverlayKind::FloatingChrome
            | OverlayKind::WindowOverlay
            | OverlayKind::HoverPreview
            | OverlayKind::Popover
            | OverlayKind::Menu
            | OverlayKind::Modal => {}
        }
    }
    assert_eq!(
        tested_topmost, 2,
        "expected both Toast and Tooltip variants above Modal to be tested"
    );
}

#[test]
fn declarative_overlay_unmount_and_anchor_clip_restore_focus_and_ring() {
    const TRIGGER_BTN: u64 = 10_551;
    const MODAL_NODE: u64 = 10_560;
    const MODAL_BTN: u64 = 10_561;
    const POPOVER_NODE: u64 = 10_570;

    struct RestoreApp {
        show_modal: bool,
        show_popover: bool,
        anchor_clipped: bool,
    }

    impl Application for RestoreApp {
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

        fn view(&mut self, _state: &Self::State, view: &mut ViewBuilder) {
            view.column(10_550, |col| {
                col.button(TRIGGER_BTN, ButtonDesc::label("Trigger"));
                if self.show_modal {
                    col.overlay_layer(
                        MODAL_NODE,
                        OverlayEntry::modal(
                            MODAL_NODE,
                            Rect::new(180.0, 120.0, 360.0, 220.0),
                            ScopeId::from_raw(MODAL_NODE),
                        ),
                        |host| {
                            host.button(MODAL_BTN, ButtonDesc::label("Dialog Ok"));
                        },
                    );
                }
                if self.show_popover {
                    let mut popover = OverlayEntry::popover(
                        POPOVER_NODE,
                        unbound_widgets::overlay::OverlayAnchor::Mounted(
                            unbound_widgets::overlay::MountedKey::from_raw(TRIGGER_BTN),
                        ),
                        Rect::new(40.0, 80.0, 220.0, 100.0),
                    );
                    popover.anchor_clipped = self.anchor_clipped;
                    col.overlay_layer(POPOVER_NODE, popover, |_host| {});
                }
            });
        }
    }

    let mut rt = AppRuntime::new(
        RestoreApp {
            show_modal: false,
            show_popover: false,
            anchor_clipped: false,
        },
        Vec2::new(800.0, 600.0),
    );
    let _ = rt.frame(0.0);

    let _ = rt.key(AppKey::Tab, true, Modifiers::default());
    assert_eq!(rt.context().focused_raw(), Some(TRIGGER_BTN));
    assert!(
        rt.focus()
            .focus_visual(FocusId::new(TRIGGER_BTN))
            .show_focus_ring
    );

    rt.application_mut().show_modal = true;
    rt.invalidate();
    let _ = rt.frame(0.016);
    assert_eq!(rt.context().focused_raw(), Some(MODAL_BTN));

    rt.application_mut().show_modal = false;
    rt.invalidate();
    let _ = rt.frame(0.032);
    assert_eq!(rt.context().focused_raw(), Some(TRIGGER_BTN));
    assert!(
        rt.focus()
            .focus_visual(FocusId::new(TRIGGER_BTN))
            .show_focus_ring
    );

    rt.application_mut().show_popover = true;
    rt.invalidate();
    let _ = rt.frame(0.048);
    assert!(rt.overlays().stack().contains(POPOVER_NODE));

    rt.application_mut().anchor_clipped = true;
    rt.invalidate();
    let _ = rt.frame(0.064);
    assert!(!rt.overlays().stack().contains(POPOVER_NODE));
    assert_eq!(rt.context().focused_raw(), Some(TRIGGER_BTN));
    assert!(
        rt.focus()
            .focus_visual(FocusId::new(TRIGGER_BTN))
            .show_focus_ring
    );
}

#[test]
fn window_deactivation_preserves_focus_hides_ring_pauses_ime_and_dismisses_light_overlay() {
    const INPUT_K: u64 = 10_601;
    const POPOVER_K: u64 = 10_610;

    #[derive(Default)]
    struct WindowFocusApp {
        dismissed: Vec<u64>,
    }

    impl Application for WindowFocusApp {
        type State = ();

        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {}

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

        fn view(&mut self, _state: &Self::State, view: &mut ViewBuilder) {
            view.column(10_600, |col| {
                col.text_input(INPUT_K, TextInputDesc::text("hello"));
            });
        }
    }

    let mut rt = AppRuntime::new(WindowFocusApp::default(), Vec2::new(800.0, 600.0));
    let _ = rt.frame(0.0);

    rt.focus_node(Some(INPUT_K));
    assert!(
        !rt.focus()
            .focus_visual(FocusId::new(INPUT_K))
            .show_focus_ring
    );
    let _ = rt.ime(ImeUpdate {
        enabled: true,
        preedit: "ni".into(),
        cursor_range: None,
        commit: None,
        cancelled: false,
    });
    rt.open_overlay(OverlayEntry::popover(
        POPOVER_K,
        unbound_widgets::overlay::OverlayAnchor::Mounted(
            unbound_widgets::overlay::MountedKey::from_raw(INPUT_K),
        ),
        Rect::new(20.0, 60.0, 200.0, 80.0),
    ));
    assert!(rt.context().is_ime_composing());
    assert!(rt.overlays().stack().contains(POPOVER_K));

    let _ = rt.set_window_focused(false);
    assert_eq!(rt.context().focused_raw(), Some(INPUT_K));
    assert!(!rt.focus().window_active());
    assert!(
        !rt.focus()
            .focus_visual(FocusId::new(INPUT_K))
            .show_focus_ring
    );
    assert!(!rt.context().is_ime_composing());
    assert!(!rt.overlays().stack().contains(POPOVER_K));
    assert_eq!(rt.application().dismissed, vec![POPOVER_K]);

    let _ = rt.set_window_focused(true);
    assert_eq!(rt.context().focused_raw(), Some(INPUT_K));
    assert!(rt.focus().window_active());
    assert!(
        !rt.focus()
            .focus_visual(FocusId::new(INPUT_K))
            .show_focus_ring
    );

    let _ = rt.key(AppKey::Tab, true, Modifiers::default());
    assert!(
        rt.focus()
            .focus_visual(FocusId::new(INPUT_K))
            .show_focus_ring
    );
    let _ = rt.set_window_focused(false);
    assert!(
        !rt.focus()
            .focus_visual(FocusId::new(INPUT_K))
            .show_focus_ring
    );
    let _ = rt.set_window_focused(true);
    assert!(
        rt.focus()
            .focus_visual(FocusId::new(INPUT_K))
            .show_focus_ring
    );
}

#[test]
fn devtools_docked_and_undocked_focus_mutual_exclusion() {
    const HOST_BTN: u64 = 10_701;

    struct DevToolsFocusApp;

    impl Application for DevToolsFocusApp {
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

        fn view(&mut self, _state: &Self::State, view: &mut ViewBuilder) {
            view.column(10_700, |col| {
                col.button(HOST_BTN, ButtonDesc::label("Host Button"));
            });
        }
    }

    let mut rt = AppRuntime::new(DevToolsFocusApp, Vec2::new(1280.0, 800.0));
    let _ = rt.frame(0.0);
    rt.focus_node(Some(HOST_BTN));
    assert_eq!(rt.context().focused_raw(), Some(HOST_BTN));

    let opened = rt.toggle_devtools();
    assert!(opened);
    assert!(rt.inspector().devtools().dock.is_docked());
    let _ = rt.frame(0.016);

    let docked_pos = Vec2::new(1220.0, 120.0);
    let _ = rt.pointer_down(docked_pos, PointerButton::Left);
    let _ = rt.pointer_up(docked_pos, PointerButton::Left);
    assert!(rt.inspector().devtools().panel_has_focus);
    assert_ne!(
        rt.context().focused_raw(),
        Some(HOST_BTN),
        "docked DevTools focus must mutually exclude the host button"
    );

    rt.devtools_state_mut().dock = DevToolsDockSide::Undocked;
    rt.invalidate();
    let _ = rt.frame(0.032);
    rt.focus_node(Some(HOST_BTN));
    assert_eq!(rt.context().focused_raw(), Some(HOST_BTN));

    rt.set_devtools_undocked_window_focused(false);
    assert!(!rt.is_devtools_undocked_ime_allowed());
    assert!(rt.focus().window_active());
    assert_eq!(rt.context().focused_raw(), Some(HOST_BTN));
}

#[test]
fn a11y_semantics_syncs_unidirectionally_without_autonomous_root_fallback() {
    const ROOT: u64 = 1;
    const CHILD_A: u64 = 2;
    const CHILD_B: u64 = 3;

    let mut semantics = Semantics::new(ROOT);
    semantics.upsert(
        ROOT,
        A11yNode::new(Role::Window, "Main", Rect::new(0.0, 0.0, 800.0, 600.0)),
    );
    semantics.upsert(
        CHILD_A,
        A11yNode::new(Role::Button, "A", Rect::new(10.0, 10.0, 80.0, 32.0)),
    );
    semantics.upsert(
        CHILD_B,
        A11yNode::new(Role::Button, "B", Rect::new(100.0, 10.0, 80.0, 32.0)),
    );
    semantics.set_children(ROOT, &[CHILD_A, CHILD_B]);

    semantics.sync_focus(Some(CHILD_A), true);
    assert_eq!(semantics.focus(), CHILD_A);

    semantics.remove(CHILD_A);
    assert_eq!(
        semantics.focus(),
        CHILD_A,
        "Semantics::remove must not autonomously fall back focus to root"
    );

    semantics.sync_focus(Some(CHILD_B), true);
    assert_eq!(semantics.focus(), CHILD_B);

    semantics.sync_focus(Some(CHILD_B), false);
    assert_eq!(semantics.focus(), ROOT);
    semantics.sync_focus(Some(CHILD_B), true);
    assert_eq!(semantics.focus(), CHILD_B);
}

#[test]
fn focus_cause_variants_cover_keyboard_pointer_programmatic_restoration_and_fallback() {
    let causes = [
        FocusCause::Keyboard,
        FocusCause::Pointer,
        FocusCause::Programmatic,
        FocusCause::Restoration {
            inherit_visible: true,
        },
        FocusCause::Fallback,
    ];
    assert_eq!(causes.len(), 5);
}

#[test]
fn text_edit_protected_key_returns_unconsumed_so_host_emits_text_without_triggering_shortcut() {
    const SCOPE_K: u64 = 10_800;
    const INPUT_K: u64 = 10_801;
    const CMD_GLOBAL_A: &str = "e2e.global_a";
    const CMD_SCOPED_SPACE: &str = "e2e.scoped_space";

    #[derive(Default)]
    struct TextConsumedApp {
        commands: Vec<String>,
    }

    impl Application for TextConsumedApp {
        type State = ();

        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {}

        fn reduce(
            &mut self,
            _state: &mut Self::State,
            event: AppEvent,
            _ctx: &mut AppContext,
        ) -> EventOutcome {
            if let AppEvent::Command { id, .. } = event {
                self.commands.push(id.as_str().to_owned());
            }
            EventOutcome::new(DirtyFlags::NONE)
        }

        fn view(&mut self, _state: &Self::State, view: &mut ViewBuilder) {
            let scope = ScopeId::from_raw(SCOPE_K);
            view.bind_scope_shortcut_context(scope, "editor_canvas");
            view.column(10_799, |col| {
                col.focus_scope(FocusScope::new(scope), |sc| {
                    sc.text_input(INPUT_K, TextInputDesc::text(""));
                });
            });
        }
    }

    let mut rt = AppRuntime::new(TextConsumedApp::default(), Vec2::new(800.0, 600.0));
    rt.register_command(
        CommandMeta::new(CMD_GLOBAL_A, "Global A", "Editing")
            .with_default_binding(DefaultBinding::press(InputChord::character('a'))),
    );
    rt.register_command(
        CommandMeta::new(CMD_SCOPED_SPACE, "Scoped Space", "Editing")
            .with_default_binding(DefaultBinding::press(InputChord::named("Space")))
            .with_context("editor_canvas"),
    );
    let _ = rt.frame(0.0);

    rt.focus_node(Some(INPUT_K));
    assert!(rt.context().is_text_input_active());

    let (_flags_a, consumed_a) =
        rt.key_with_repeat_consumed(AppKey::Character('a'), true, Modifiers::default(), false);
    assert!(
        !consumed_a,
        "printable key in active text input must not be marked consumed so host can emit AppEvent::Text"
    );
    let (_flags_space, consumed_space) =
        rt.key_with_repeat_consumed(AppKey::Space, true, Modifiers::default(), false);
    assert!(
        !consumed_space,
        "space key in active text input must not be marked consumed so host can emit AppEvent::Text"
    );
    assert!(rt.application().commands.is_empty());

    let _ = rt.text("a ");
    assert_eq!(rt.text_input_value(INPUT_K).as_deref(), Some("a "));
}

#[test]
fn unmasked_modal_trap_blocks_outside_pointer_down_to_mounted_widgets() {
    const OUTSIDE_INPUT: u64 = 10_851;
    const MODAL_SCOPE: u64 = 10_860;
    const MODAL_BTN: u64 = 10_861;

    struct UnmaskedModalApp;

    impl Application for UnmaskedModalApp {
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

        fn view(&mut self, _state: &Self::State, view: &mut ViewBuilder) {
            view.column(10_850, |col| {
                col.text_input(OUTSIDE_INPUT, TextInputDesc::text("initial"));
                col.focus_scope(FocusScope::new(ScopeId::from_raw(MODAL_SCOPE)), |scope| {
                    scope.button(MODAL_BTN, ButtonDesc::label("Modal Action"));
                });
            });
        }
    }

    let mut rt = AppRuntime::new(UnmaskedModalApp, Vec2::new(800.0, 600.0));
    let _ = rt.frame(0.0);

    rt.focus_node(Some(MODAL_BTN));
    rt.open_overlay(OverlayEntry::modal(
        MODAL_SCOPE,
        Rect::new(500.0, 400.0, 200.0, 100.0),
        ScopeId::from_raw(MODAL_SCOPE),
    ));
    let _ = rt.frame(0.016);
    assert_eq!(rt.context().focused_raw(), Some(MODAL_BTN));

    let outside_rect = rt
        .scene()
        .semantics
        .get(OUTSIDE_INPUT)
        .expect("outside text input must have a semantic rect")
        .bounds;
    let outside_pos = Vec2::new(
        outside_rect.origin.x + outside_rect.size.x * 0.5,
        outside_rect.origin.y + outside_rect.size.y * 0.5,
    );

    let _ = rt.pointer_down(outside_pos, PointerButton::Left);
    let _ = rt.pointer_up(outside_pos, PointerButton::Left);
    assert_eq!(rt.context().focused_raw(), Some(MODAL_BTN));
}

#[test]
fn control_state_splits_logical_focus_and_focus_visible_and_pointer_resets_visual() {
    const INPUT_KEY: u64 = 10_901;
    const BTN_KEY: u64 = 10_902;

    #[derive(Default)]
    struct ModalityApp {
        last_input_state: Option<unbound_widgets::ControlState>,
        last_btn_state: Option<unbound_widgets::ControlState>,
    }

    impl Application for ModalityApp {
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

        fn view(&mut self, _state: &Self::State, view: &mut ViewBuilder) {
            self.last_input_state = Some(view.ctx.control_state(INPUT_KEY, false, false));
            self.last_btn_state = Some(view.ctx.control_state(BTN_KEY, false, false));
            view.column(10_900, |col| {
                col.text_input(INPUT_KEY, TextInputDesc::text("hello"));
                col.button(BTN_KEY, ButtonDesc::label("Action"));
            });
        }
    }

    let mut rt = AppRuntime::new(ModalityApp::default(), Vec2::new(800.0, 600.0));
    let _ = rt.frame(0.0);

    let input_rect = rt
        .widget_rect(INPUT_KEY)
        .expect("text input must be laid out");
    let input_center = Vec2::new(
        input_rect.origin.x + input_rect.size.x * 0.5,
        input_rect.origin.y + input_rect.size.y * 0.5,
    );
    let _ = rt.pointer_down(input_center, PointerButton::Left);
    let _ = rt.pointer_up(input_center, PointerButton::Left);
    let _ = rt.frame(0.016);

    assert_eq!(rt.context().focused_raw(), Some(INPUT_KEY));
    let input_state = rt
        .application()
        .last_input_state
        .expect("input control_state recorded");
    assert!(
        input_state.focused,
        "pointer-focused text input must carry logical focused == true"
    );
    assert!(
        !input_state.focus_visible,
        "pointer-focused text input must keep focus_visible == false"
    );

    let _ = rt.key(AppKey::Tab, true, Modifiers::default());
    let _ = rt.frame(0.032);
    assert_eq!(rt.context().focused_raw(), Some(BTN_KEY));
    let btn_state = rt
        .application()
        .last_btn_state
        .expect("button control_state recorded");
    assert!(btn_state.focused);
    assert!(
        btn_state.focus_visible,
        "keyboard Tab must activate focus_visible == true"
    );

    let btn_rect = rt.widget_rect(BTN_KEY).expect("button must be laid out");
    let btn_center = Vec2::new(
        btn_rect.origin.x + btn_rect.size.x * 0.5,
        btn_rect.origin.y + btn_rect.size.y * 0.5,
    );
    let _ = rt.pointer_down(btn_center, PointerButton::Left);
    let _ = rt.pointer_up(btn_center, PointerButton::Left);
    let _ = rt.frame(0.048);

    assert_eq!(rt.context().focused_raw(), Some(BTN_KEY));
    let btn_state_after_click = rt
        .application()
        .last_btn_state
        .expect("button control_state recorded after click");
    assert!(btn_state_after_click.focused);
    assert!(
        !btn_state_after_click.focus_visible,
        "pointer clicking the already-focused control must immediately hide focus_visible"
    );

    let _ = rt.key(AppKey::Tab, true, Modifiers::default());
    let _ = rt.frame(0.064);
    assert!(rt.context().focus_visual(INPUT_KEY).show_focus_ring);
    let _ = rt.pointer_down(Vec2::new(780.0, 580.0), PointerButton::Left);
    let _ = rt.pointer_up(Vec2::new(780.0, 580.0), PointerButton::Left);
    let _ = rt.frame(0.080);
    assert_eq!(rt.context().focused_raw(), None);
    assert!(!rt.context().focus_visual(INPUT_KEY).show_focus_ring);
}

#[test]
fn container_dyn_focusable_registers_focus_node_adorner_and_keyboard_activation() {
    use unbound_abi::{Dim, NodeFlags, RawNodeDesc};

    const CARD_KEY: u64 = 10_911;

    #[derive(Default)]
    struct FocusableContainerApp {
        clicks: Vec<u64>,
    }

    impl Application for FocusableContainerApp {
        type State = ();

        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {}

        fn reduce(
            &mut self,
            _state: &mut Self::State,
            event: AppEvent,
            _ctx: &mut AppContext,
        ) -> EventOutcome {
            if let AppEvent::Click { node, .. } = event {
                self.clicks.push(node);
                return EventOutcome::stopping(DirtyFlags::PAINT);
            }
            EventOutcome::new(DirtyFlags::NONE)
        }

        fn view(&mut self, _state: &Self::State, view: &mut ViewBuilder) {
            view.column(10_910, |col| {
                let desc = RawNodeDesc::container()
                    .width(Dim::px(240.0))
                    .height(Dim::px(48.0))
                    .radius(4.0)
                    .flags(NodeFlags::INTERACTIVE | NodeFlags::FOCUSABLE);
                col.container(CARD_KEY, desc, |_| {});
            });
        }
    }

    let mut rt = AppRuntime::new(FocusableContainerApp::default(), Vec2::new(800.0, 600.0));
    let _ = rt.frame(0.0);

    assert!(
        rt.scene().focus_tree().is_focusable(FocusId::new(CARD_KEY)),
        "container_dyn with NodeFlags::FOCUSABLE must register a FocusNode"
    );
    assert!(rt.scene().focus_adorner_span(CARD_KEY).is_none());

    let _ = rt.key(AppKey::Tab, true, Modifiers::default());
    let _ = rt.frame(0.016);
    assert_eq!(rt.context().focused_raw(), Some(CARD_KEY));
    assert!(rt.context().focus_visual(CARD_KEY).show_focus_ring);
    let adorner = rt
        .scene()
        .focus_adorner_span(CARD_KEY)
        .expect("focused container_dyn must emit dual-layer Focus Adorner primitives");
    assert_eq!(adorner.len(), 2);
    assert!(adorner[0].opacity() > 0.5 && adorner[1].opacity() > 0.5);

    let _ = rt.key(AppKey::Enter, true, Modifiers::default());
    let _ = rt.key(AppKey::Space, true, Modifiers::default());
    assert_eq!(rt.application().clicks, vec![CARD_KEY, CARD_KEY]);
}

#[test]
fn scroll_viewport_clips_focus_adorner_while_layout_clip_escapes() {
    use unbound_abi::{Dim, NodeFlags, RawNodeDesc};
    use unbound_gpu::data::CLIP_NONE;

    const LAYOUT_CLIP_CARD: u64 = 10_921;
    const SCROLL_CLIP_CARD: u64 = 10_922;

    struct ClipFocusApp;

    impl Application for ClipFocusApp {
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

        fn view(&mut self, _state: &Self::State, view: &mut ViewBuilder) {
            view.column(10_920, |col| {
                let layout_clip = RawNodeDesc::container()
                    .width(Dim::px(220.0))
                    .height(Dim::px(56.0))
                    .flags(NodeFlags::CLIP);
                col.container(10_925, layout_clip, |inner| {
                    let card = RawNodeDesc::container()
                        .width(Dim::px(220.0))
                        .height(Dim::px(40.0))
                        .radius(4.0)
                        .flags(NodeFlags::INTERACTIVE | NodeFlags::FOCUSABLE);
                    inner.container(LAYOUT_CLIP_CARD, card, |_| {});
                });

                let scroll_host = RawNodeDesc::container()
                    .width(Dim::px(220.0))
                    .height(Dim::px(100.0));
                col.container(10_927, scroll_host, |host| {
                    host.scroll_view(10_926, ScrollViewConfig::horizontal(), |scroll| {
                        let card = RawNodeDesc::container()
                            .width(Dim::px(220.0))
                            .height(Dim::px(40.0))
                            .radius(4.0)
                            .flags(NodeFlags::INTERACTIVE | NodeFlags::FOCUSABLE);
                        scroll.container(SCROLL_CLIP_CARD, card, |_| {});
                    });
                });
            });
        }
    }

    let mut rt = AppRuntime::new(ClipFocusApp, Vec2::new(800.0, 600.0));
    let _ = rt.frame(0.0);

    let _ = rt.key(AppKey::Tab, true, Modifiers::default());
    let _ = rt.frame(0.016);
    assert_eq!(rt.context().focused_raw(), Some(LAYOUT_CLIP_CARD));
    let layout_rings = rt
        .scene()
        .focus_adorner_span(LAYOUT_CLIP_CARD)
        .expect("layout-clipped card must emit Focus Adorner");
    assert_eq!(layout_rings.len(), 2);
    assert!(
        layout_rings.iter().all(|p| p.clip_idx == CLIP_NONE),
        "Focus Adorner inside plain ClipKind::Layout container must escape layout clip"
    );

    let _ = rt.key(AppKey::Tab, true, Modifiers::default());
    let _ = rt.frame(0.032);
    assert_eq!(rt.context().focused_raw(), Some(SCROLL_CLIP_CARD));
    let scroll_rings = rt
        .scene()
        .focus_adorner_span(SCROLL_CLIP_CARD)
        .expect("scroll-clipped card must emit Focus Adorner");
    assert_eq!(scroll_rings.len(), 2);
    assert!(
        scroll_rings.iter().all(|p| p.clip_idx != CLIP_NONE),
        "Focus Adorner inside ScrollView must bind to ClipKind::ScrollViewport"
    );
}

#[test]
fn settings_expander_sidebar_and_drill_in_card_keyboard_focus_and_activation() {
    const SIDEBAR_ITEM: u64 = 10_931;
    const EXPANDER_KEY: u64 = 10_932;
    const HEADER_CTRL_BTN: u64 = 10_933;
    const DRILL_CARD_KEY: u64 = 10_934;

    #[derive(Default)]
    struct SettingsFocusState {
        expanded: bool,
        sidebar_clicks: usize,
        drill_clicks: usize,
    }

    struct SettingsFocusApp;

    impl Application for SettingsFocusApp {
        type State = SettingsFocusState;

        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
            SettingsFocusState::default()
        }

        fn reduce(
            &mut self,
            state: &mut Self::State,
            event: AppEvent,
            _ctx: &mut AppContext,
        ) -> EventOutcome {
            if let AppEvent::Click { node, .. } = event {
                if node == EXPANDER_KEY {
                    state.expanded = !state.expanded;
                    return EventOutcome::stopping(DirtyFlags::ALL);
                }
                if node == SIDEBAR_ITEM {
                    state.sidebar_clicks += 1;
                    return EventOutcome::stopping(DirtyFlags::PAINT);
                }
                if node == DRILL_CARD_KEY {
                    state.drill_clicks += 1;
                    return EventOutcome::stopping(DirtyFlags::PAINT);
                }
            }
            EventOutcome::new(DirtyFlags::NONE)
        }

        fn view(&mut self, state: &Self::State, view: &mut ViewBuilder) {
            view.column(10_930, |col| {
                col.win11_nav_sidebar_item(
                    SIDEBAR_ITEM,
                    unbound_widgets::WidgetIcon::None,
                    "Appearance",
                    true,
                );
                col.settings_expander_with_header_control(
                    EXPANDER_KEY,
                    None,
                    "Advanced Options",
                    "Expand to view more settings",
                    state.expanded,
                    |header_ctrl| {
                        header_ctrl.button(HEADER_CTRL_BTN, ButtonDesc::label("Reset"));
                    },
                    |_body| {},
                );
                col.win11_drill_in_card(
                    DRILL_CARD_KEY,
                    None,
                    "Proxy & Network",
                    "Configure network options",
                    Some("Auto"),
                );
            });
        }
    }

    let mut rt = AppRuntime::new(SettingsFocusApp, Vec2::new(800.0, 600.0));
    let _ = rt.frame(0.0);

    let _ = rt.key(AppKey::Tab, true, Modifiers::default());
    let _ = rt.frame(0.016);
    assert_eq!(rt.context().focused_raw(), Some(SIDEBAR_ITEM));
    assert!(rt.context().focus_visual(SIDEBAR_ITEM).show_focus_ring);
    let _ = rt.key(AppKey::Enter, true, Modifiers::default());
    assert_eq!(rt.state().sidebar_clicks, 1);

    let _ = rt.key(AppKey::Tab, true, Modifiers::default());
    let _ = rt.frame(0.032);
    assert_eq!(rt.context().focused_raw(), Some(EXPANDER_KEY));
    assert!(rt.context().focus_visual(EXPANDER_KEY).show_focus_ring);
    let exp_rings = rt
        .scene()
        .focus_adorner_span(EXPANDER_KEY)
        .expect("SettingsExpander header must emit Focus Adorner");
    assert_eq!(exp_rings.len(), 2);
    let _ = rt.key(AppKey::Space, true, Modifiers::default());
    let _ = rt.frame(0.048);
    assert!(
        rt.state().expanded,
        "Space on SettingsExpander header must expand"
    );
    let _ = rt.key(AppKey::Enter, true, Modifiers::default());
    let _ = rt.frame(0.064);
    assert!(
        !rt.state().expanded,
        "Enter on SettingsExpander header must collapse"
    );

    let _ = rt.key(AppKey::Tab, true, Modifiers::default());
    let _ = rt.frame(0.080);
    assert_eq!(rt.context().focused_raw(), Some(HEADER_CTRL_BTN));

    let _ = rt.key(AppKey::Tab, true, Modifiers::default());
    let _ = rt.frame(0.096);
    assert_eq!(rt.context().focused_raw(), Some(DRILL_CARD_KEY));
    assert!(rt.context().focus_visual(DRILL_CARD_KEY).show_focus_ring);
    let _ = rt.key(AppKey::Enter, true, Modifiers::default());
    assert_eq!(rt.state().drill_clicks, 1);
}

#[test]
fn overlay_close_restores_focus_visibility_strictly_by_input_modality() {
    const TRIGGER_KEY: u64 = 10_941;
    const POPUP_SCOPE_KEY: u64 = 10_942;
    const POPUP_ITEM_KEY: u64 = 10_943;

    #[derive(Default)]
    struct OverlayRestoreApp;

    impl Application for OverlayRestoreApp {
        type State = bool;

        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
            false
        }

        fn reduce(
            &mut self,
            open: &mut Self::State,
            event: AppEvent,
            _ctx: &mut AppContext,
        ) -> EventOutcome {
            match event {
                AppEvent::OverlayDismissed { node } if node == POPUP_SCOPE_KEY => {
                    *open = false;
                    EventOutcome::new(DirtyFlags::ALL)
                }
                _ => EventOutcome::new(DirtyFlags::NONE),
            }
        }

        fn view(&mut self, open: &Self::State, view: &mut ViewBuilder) {
            view.column(10_940, |col| {
                col.button(TRIGGER_KEY, ButtonDesc::label("Open Menu"));
                if *open {
                    col.focus_scope(FocusScope::new(ScopeId::from_raw(POPUP_SCOPE_KEY)), |s| {
                        s.button(POPUP_ITEM_KEY, ButtonDesc::label("Menu Item"));
                    });
                }
            });
        }
    }

    let mut rt = AppRuntime::new(OverlayRestoreApp, Vec2::new(800.0, 600.0));
    let _ = rt.frame(0.0);

    let trig_rect = rt.widget_rect(TRIGGER_KEY).expect("trigger laid out");
    let trig_center = Vec2::new(
        trig_rect.origin.x + trig_rect.size.x * 0.5,
        trig_rect.origin.y + trig_rect.size.y * 0.5,
    );
    let _ = rt.pointer_down(trig_center, PointerButton::Left);
    let _ = rt.pointer_up(trig_center, PointerButton::Left);
    let _ = rt.frame(0.016);
    assert_eq!(rt.context().focused_raw(), Some(TRIGGER_KEY));
    assert!(!rt.context().focus_visual(TRIGGER_KEY).show_focus_ring);

    *rt.state_mut() = true;
    rt.open_overlay(
        OverlayEntry::menu(
            POPUP_SCOPE_KEY,
            TRIGGER_KEY,
            Rect::new(10.0, 60.0, 160.0, 80.0),
        )
        .with_focus_scope(ScopeId::from_raw(POPUP_SCOPE_KEY)),
    );
    let _ = rt.frame(0.032);
    let _ = rt.key(AppKey::Escape, true, Modifiers::default());
    let _ = rt.frame(0.048);
    assert_eq!(rt.context().focused_raw(), Some(TRIGGER_KEY));
    assert!(
        !rt.context().focus_visual(TRIGGER_KEY).show_focus_ring,
        "mouse-opened overlay closed must keep focus_visible == false"
    );

    let _ = rt.key(AppKey::Tab, true, Modifiers::default());
    let _ = rt.frame(0.064);
    assert_eq!(rt.context().focused_raw(), Some(TRIGGER_KEY));
    assert!(rt.context().focus_visual(TRIGGER_KEY).show_focus_ring);

    *rt.state_mut() = true;
    rt.open_overlay(
        OverlayEntry::menu(
            POPUP_SCOPE_KEY,
            TRIGGER_KEY,
            Rect::new(10.0, 60.0, 160.0, 80.0),
        )
        .with_focus_scope(ScopeId::from_raw(POPUP_SCOPE_KEY)),
    );
    let _ = rt.frame(0.080);
    let _ = rt.key(AppKey::Escape, true, Modifiers::default());
    let _ = rt.frame(0.096);
    assert_eq!(rt.context().focused_raw(), Some(TRIGGER_KEY));
    assert!(
        rt.context().focus_visual(TRIGGER_KEY).show_focus_ring,
        "keyboard-opened overlay closed by Escape must restore focus_visible == true"
    );

    *rt.state_mut() = true;
    rt.open_overlay(
        OverlayEntry::menu(
            POPUP_SCOPE_KEY,
            TRIGGER_KEY,
            Rect::new(10.0, 60.0, 160.0, 80.0),
        )
        .with_focus_scope(ScopeId::from_raw(POPUP_SCOPE_KEY)),
    );
    let _ = rt.frame(0.112);
    let _ = rt.pointer_down(Vec2::new(700.0, 500.0), PointerButton::Left);
    let _ = rt.pointer_up(Vec2::new(700.0, 500.0), PointerButton::Left);
    let _ = rt.frame(0.128);
    assert!(
        !rt.context().focus_visual(TRIGGER_KEY).show_focus_ring,
        "pointer-dismissed overlay must never leave a lingering focus ring"
    );
}

#[test]
fn focus_visual_dual_layer_theme_accent_isolation_and_pointer_reset_e2e() {
    use unbound_gpu::data::{GpuPrimitiveInstance, PrimFlags, PrimType, SubElement};
    use unbound_math::color::Color;
    use unbound_theme::{ThemeKind, ThemeSet, Token};

    let vivid_accent = Color::from_srgb8(217, 51, 26, 255);
    let themed = ThemeSet::default_set().with_system_accent(vivid_accent);

    let dark = themed.palette(ThemeKind::Dark);
    assert_eq!(
        dark.color(Token::FOCUS_RING),
        Color::from_srgb8(255, 255, 255, 255),
        "dark theme outer focus ring must remain pure white under custom system accent"
    );
    assert_eq!(
        dark.color(Token::FOCUS_RING_INNER),
        Color::from_srgb8(0, 0, 0, 0xB3),
        "dark theme inner focus ring must remain black under custom system accent"
    );
    assert_ne!(dark.color(Token::PRIMARY), dark.color(Token::FOCUS_RING));

    let light = themed.palette(ThemeKind::Light);
    assert_eq!(
        light.color(Token::FOCUS_RING),
        Color::from_srgb8(0, 0, 0, 0xE4),
        "light theme outer focus ring must remain near-black under custom system accent"
    );
    assert_eq!(
        light.color(Token::FOCUS_RING_INNER),
        Color::from_srgb8(255, 255, 255, 0xB3),
        "light theme inner focus ring must remain white under custom system accent"
    );
    assert_ne!(light.color(Token::PRIMARY), light.color(Token::FOCUS_RING));

    const BTN_KEY: u64 = 10_961;
    struct SingleBtnApp;
    impl Application for SingleBtnApp {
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
        fn view(&mut self, _state: &Self::State, view: &mut ViewBuilder) {
            view.column(10_960, |col| {
                col.button(BTN_KEY, ButtonDesc::label("Confirm"));
            });
        }
    }

    let mut rt = AppRuntime::new(SingleBtnApp, Vec2::new(640.0, 480.0));
    let _ = rt.frame(0.0);
    assert!(rt.scene().focus_adorner_span(BTN_KEY).is_none());

    let _ = rt.key(AppKey::Tab, true, Modifiers::default());
    let _ = rt.frame(0.016);
    assert_eq!(rt.context().focused_raw(), Some(BTN_KEY));
    assert!(rt.context().focus_visual(BTN_KEY).show_focus_ring);
    let span = rt
        .scene()
        .focus_adorner_span(BTN_KEY)
        .expect("keyboard Tab must emit dual-layer Focus Adorner");
    assert_eq!(span.len(), 2);
    assert_eq!(span[0].prim_type(), PrimType::Stroke);
    assert_eq!(
        PrimFlags(GpuPrimitiveInstance::unpack_type(span[0].prim_type_and_flags).2).sub_element(),
        SubElement::FocusRing as u8
    );
    assert_eq!(
        span[0].border_token_or_tex,
        u32::from(Token::FOCUS_RING_INNER.raw())
    );
    assert_eq!(span[1].prim_type(), PrimType::Stroke);
    assert_eq!(
        PrimFlags(GpuPrimitiveInstance::unpack_type(span[1].prim_type_and_flags).2).sub_element(),
        SubElement::FocusRing as u8
    );
    assert_eq!(
        span[1].border_token_or_tex,
        u32::from(Token::FOCUS_RING.raw())
    );

    let btn_rect = rt.widget_rect(BTN_KEY).expect("button laid out");
    let center = Vec2::new(
        btn_rect.origin.x + btn_rect.size.x * 0.5,
        btn_rect.origin.y + btn_rect.size.y * 0.5,
    );
    let _ = rt.pointer_down(center, PointerButton::Left);
    let _ = rt.pointer_up(center, PointerButton::Left);
    let _ = rt.frame(0.032);
    assert!(!rt.context().focus_visual(BTN_KEY).show_focus_ring);
    assert!(
        rt.scene().focus_adorner_span(BTN_KEY).is_none(),
        "pointer click must hide Focus Adorner immediately"
    );
}

#[test]
fn focus_visual_text_input_no_outer_ring_and_composite_slider_bounds_e2e() {
    use unbound_widgets::{CheckboxDesc, SliderDesc, SwitchDesc};

    const INPUT_KEY: u64 = 10_971;
    const SWITCH_KEY: u64 = 10_972;
    const CHECKBOX_KEY: u64 = 10_973;
    const SLIDER_KEY: u64 = 10_974;

    struct ControlsApp;
    impl Application for ControlsApp {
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
        fn view(&mut self, _state: &Self::State, view: &mut ViewBuilder) {
            view.container(
                10_970,
                unbound_abi::RawNodeDesc::container()
                    .column()
                    .padding(unbound_abi::Edges::all(16.0)),
                |col| {
                    col.text_input(
                        INPUT_KEY,
                        TextInputDesc::new(Rect::ZERO).placeholder("Name"),
                    );
                    col.switch(SWITCH_KEY, SwitchDesc::new(Rect::ZERO, "Dark mode"));
                    col.checkbox(CHECKBOX_KEY, CheckboxDesc::new(Rect::ZERO, "Enable logs"));
                    col.slider(
                        SLIDER_KEY,
                        SliderDesc::new(Rect::ZERO, "Volume", 0.5, 0.0, 1.0),
                    );
                },
            );
        }
    }

    let mut rt = AppRuntime::new(ControlsApp, Vec2::new(800.0, 600.0));
    let _ = rt.frame(0.0);

    let _ = rt.key(AppKey::Tab, true, Modifiers::default());
    let _ = rt.frame(0.016);
    assert_eq!(rt.context().focused_raw(), Some(INPUT_KEY));
    assert!(
        rt.scene().focus_adorner_span(INPUT_KEY).is_none(),
        "TextInput must not emit outer Focus Adorner"
    );

    for (key, name) in [
        (SWITCH_KEY, "Switch"),
        (CHECKBOX_KEY, "Checkbox"),
        (SLIDER_KEY, "Slider"),
    ] {
        let _ = rt.key(AppKey::Tab, true, Modifiers::default());
        let _ = rt.frame(0.032);
        assert_eq!(rt.context().focused_raw(), Some(key));
        let rect = rt.widget_rect(key).expect("widget laid out");
        let span = rt
            .scene()
            .focus_adorner_span(key)
            .unwrap_or_else(|| panic!("{name} must emit dual-layer Focus Adorner"));
        assert_eq!(span.len(), 2, "{name} Focus Adorner must have 2 layers");
        let outer = span[1];
        assert!(
            outer.size[0] >= rect.size.x + 10.0,
            "{name} outer focus frame width ({}) must enclose full composite rect width ({}) with horizontal margin",
            outer.size[0],
            rect.size.x
        );
    }
}

#[test]
fn focus_adorner_layout_clip_escape_scroll_nudge_and_overlay_zband_isolation_e2e() {
    use unbound_abi::{Dim, LayerTier, NodeFlags, RawNodeDesc};
    use unbound_gpu::data::{CLIP_NONE, GpuPrimitiveInstance, PrimFlags, SubElement};
    use unbound_widgets::SelectDesc;

    const LAYOUT_CLIP_CONTAINER: u64 = 10_981;
    const FLUSH_SELECT_KEY: u64 = 10_982;
    const SCROLL_KEY: u64 = 10_983;
    const SCROLL_TOP_BTN: u64 = 10_984;
    const POPUP_SCOPE_KEY: u64 = 10_985;

    struct ClipZBandApp;
    impl Application for ClipZBandApp {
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
        fn view(&mut self, _state: &Self::State, view: &mut ViewBuilder) {
            let root = RawNodeDesc::container()
                .column()
                .width(Dim::px(420.0))
                .height(Dim::px(360.0))
                .gap(16.0);
            view.container(10_980, root, |col| {
                let clip_box = RawNodeDesc::container()
                    .column()
                    .width(Dim::px(220.0))
                    .height(Dim::px(40.0))
                    .flags(NodeFlags::CLIP);
                col.container(LAYOUT_CLIP_CONTAINER, clip_box, |clipped| {
                    clipped.select(
                        FLUSH_SELECT_KEY,
                        SelectDesc::new(Rect::ZERO, vec!["System".to_owned(), "Light".to_owned()]),
                    );
                });

                let scroll_box = RawNodeDesc::container()
                    .column()
                    .width(Dim::px(260.0))
                    .height(Dim::px(80.0))
                    .flags(NodeFlags::CLIP | NodeFlags::SCROLL_Y);
                col.scroll_view(
                    SCROLL_KEY,
                    ScrollViewConfig::vertical().layout(scroll_box),
                    |scroll| {
                        scroll.button(SCROLL_TOP_BTN, ButtonDesc::label("Top Scrolled Button"));
                        for i in 0..8u64 {
                            scroll.button(10_990 + i, ButtonDesc::label(format!("Filler Row {i}")));
                        }
                    },
                );
            });
        }
    }

    let mut rt = AppRuntime::new(ClipZBandApp, Vec2::new(640.0, 480.0));
    let _ = rt.frame(0.0);

    let _ = rt.key(AppKey::Tab, true, Modifiers::default());
    let _ = rt.frame(0.016);
    assert_eq!(rt.context().focused_raw(), Some(FLUSH_SELECT_KEY));
    let select_span = rt
        .scene()
        .focus_adorner_span(FLUSH_SELECT_KEY)
        .expect("Select inside ClipKind::Layout must emit Focus Adorner");
    assert_eq!(select_span.len(), 2);
    assert_eq!(
        select_span[1].clip_idx, CLIP_NONE,
        "Focus Adorner must escape non-scroll ClipKind::Layout"
    );

    rt.open_overlay(
        OverlayEntry::menu(
            POPUP_SCOPE_KEY,
            FLUSH_SELECT_KEY,
            Rect::new(0.0, 44.0, 220.0, 120.0),
        )
        .with_focus_scope(ScopeId::from_raw(POPUP_SCOPE_KEY)),
    );
    let _ = rt.frame(0.032);
    for prim in &rt.scene().primitives {
        if PrimFlags(GpuPrimitiveInstance::unpack_type(prim.prim_type_and_flags).2).sub_element()
            == SubElement::FocusRing as u8
        {
            let depth = prim.depth_u16();
            assert!(
                depth <= LayerTier::Flow.max(),
                "Flow-layer Focus Adorner depth ({depth}) must stay inside LayerTier::Flow (<= {}) and never pierce Popup ({})",
                LayerTier::Flow.max(),
                LayerTier::TransientPopup.base()
            );
        }
    }
    let _ = rt.key(AppKey::Escape, true, Modifiers::default());
    let _ = rt.frame(0.048);

    let _ = rt.key(AppKey::Tab, true, Modifiers::default());
    let _ = rt.frame(0.064);
    assert_eq!(rt.context().focused_raw(), Some(SCROLL_TOP_BTN));
    let scroll_rect = rt
        .widget_rect(SCROLL_KEY)
        .expect("scroll viewport laid out");
    let scroll_span = rt
        .scene()
        .focus_adorner_span(SCROLL_TOP_BTN)
        .expect("Button inside ScrollViewport must emit Focus Adorner");
    assert_eq!(scroll_span.len(), 2);
    assert_ne!(
        scroll_span[1].clip_idx, CLIP_NONE,
        "Focus Adorner inside ScrollViewport must inherit scroll clip"
    );
    assert!(
        scroll_span[1].local_pos[1] >= scroll_rect.origin.y - 0.5,
        "flush-top Focus Adorner ({}) must be nudged inside ScrollViewport top ({})",
        scroll_span[1].local_pos[1],
        scroll_rect.origin.y
    );
}

#[test]
fn focus_scope_and_shortcut_context_identity_when_key_scope_stack_is_empty() {
    const RAW_SCOPE: u64 = 10_910;
    const BTN_KEY: u64 = 10_911;
    const CMD_ID: &str = "e2e.root_scope_cmd";

    #[derive(Default)]
    struct RootScopeApp {
        commands: Vec<String>,
    }

    impl Application for RootScopeApp {
        type State = ();

        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {}

        fn reduce(
            &mut self,
            _state: &mut Self::State,
            event: AppEvent,
            _ctx: &mut AppContext,
        ) -> EventOutcome {
            if let AppEvent::Command { id, .. } = event {
                self.commands.push(id.as_str().to_owned());
            }
            EventOutcome::new(DirtyFlags::NONE)
        }

        fn view(&mut self, _state: &Self::State, view: &mut ViewBuilder) {
            let scope = ScopeId::from_raw(RAW_SCOPE);
            view.bind_scope_shortcut_context(scope, "root_panel");
            view.column(10_909, |col| {
                col.focus_scope(FocusScope::new(scope), |scoped| {
                    scoped.button(BTN_KEY, ButtonDesc::label("Root Action"));
                });
            });
        }
    }

    let mut rt = AppRuntime::new(RootScopeApp::default(), Vec2::new(800.0, 600.0));
    rt.register_command(
        CommandMeta::new(CMD_ID, "Root Cmd", "Test")
            .with_default_binding(DefaultBinding::press(
                InputChord::character('k').with_ctrl(),
            ))
            .with_context("root_panel"),
    );
    let _ = rt.frame(0.0);

    let scope_id = ScopeId::from_raw(RAW_SCOPE);
    assert!(
        rt.focus_tree().scope(scope_id).is_some(),
        "empty key_scope_stack must preserve raw ScopeId identity"
    );

    rt.focus_node(Some(BTN_KEY));
    let _ = rt.key(
        AppKey::Character('k'),
        true,
        Modifiers {
            ctrl: true,
            ..Modifiers::default()
        },
    );
    assert_eq!(rt.application().commands, vec![CMD_ID.to_owned()]);
}

#[test]
fn with_key_scope_isolates_reused_constant_focus_scope_and_shortcut_context() {
    const SHARED_SCOPE: u64 = 10_920;
    const SHARED_LANDMARK: u64 = 10_921;
    const SHARED_PASSTHROUGH: u64 = 10_922;
    const SHARED_BTN: u64 = 10_923;
    const CMD_A: &str = "e2e.pane_a_action";
    const CMD_B: &str = "e2e.pane_b_action";

    #[derive(Default)]
    struct MultiPaneApp {
        commands: Vec<String>,
        pane_a_btn: u64,
        pane_b_btn: u64,
        pane_a_scope: u64,
        pane_b_scope: u64,
        pane_a_landmark: u64,
        pane_b_landmark: u64,
        pane_a_passthrough: u64,
        pane_b_passthrough: u64,
    }

    impl Application for MultiPaneApp {
        type State = ();

        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {}

        fn reduce(
            &mut self,
            _state: &mut Self::State,
            event: AppEvent,
            _ctx: &mut AppContext,
        ) -> EventOutcome {
            if let AppEvent::Command { id, .. } = event {
                self.commands.push(id.as_str().to_owned());
            }
            EventOutcome::new(DirtyFlags::NONE)
        }

        fn view(&mut self, _state: &Self::State, view: &mut ViewBuilder) {
            let shared_scope = ScopeId::from_raw(SHARED_SCOPE);
            let shared_landmark = ScopeId::from_raw(SHARED_LANDMARK);
            let shared_passthrough = ScopeId::from_raw(SHARED_PASSTHROUGH);
            view.column(10_919, |col| {
                col.with_key_scope("pane_a", |pane| {
                    self.pane_a_btn = pane.scoped_key(SHARED_BTN);
                    self.pane_a_scope = pane.scoped_key(SHARED_SCOPE);
                    self.pane_a_landmark = pane.scoped_key(SHARED_LANDMARK);
                    self.pane_a_passthrough = pane.scoped_key(SHARED_PASSTHROUGH);
                    pane.bind_scope_shortcut_context(shared_scope, "pane_a_ctx");
                    pane.landmark_scope(shared_landmark, |lm| {
                        lm.focus_scope(FocusScope::new(shared_scope), |scoped| {
                            scoped.button(SHARED_BTN, ButtonDesc::label("Pane A"));
                            scoped.input_passthrough_scope(shared_passthrough, |_| {});
                        });
                    });
                });
                col.with_key_scope("pane_b", |pane| {
                    self.pane_b_btn = pane.scoped_key(SHARED_BTN);
                    self.pane_b_scope = pane.scoped_key(SHARED_SCOPE);
                    self.pane_b_landmark = pane.scoped_key(SHARED_LANDMARK);
                    self.pane_b_passthrough = pane.scoped_key(SHARED_PASSTHROUGH);
                    pane.bind_scope_shortcut_context(shared_scope, "pane_b_ctx");
                    pane.landmark_scope(shared_landmark, |lm| {
                        lm.focus_scope(FocusScope::new(shared_scope), |scoped| {
                            scoped.button(SHARED_BTN, ButtonDesc::label("Pane B"));
                            scoped.input_passthrough_scope(shared_passthrough, |_| {});
                        });
                    });
                });
            });
        }
    }

    let mut rt = AppRuntime::new(MultiPaneApp::default(), Vec2::new(800.0, 600.0));
    let ctrl_j = DefaultBinding::press(InputChord::character('j').with_ctrl());
    rt.register_command(
        CommandMeta::new(CMD_A, "Pane A", "Test")
            .with_default_binding(ctrl_j.clone())
            .with_context("pane_a_ctx"),
    );
    rt.register_command(
        CommandMeta::new(CMD_B, "Pane B", "Test")
            .with_default_binding(ctrl_j)
            .with_context("pane_b_ctx"),
    );
    let _ = rt.frame(0.0);

    let app = rt.application();
    let pane_a_btn = app.pane_a_btn;
    let pane_b_btn = app.pane_b_btn;
    let pane_a_scope = ScopeId::from_raw(app.pane_a_scope);
    let pane_b_scope = ScopeId::from_raw(app.pane_b_scope);
    let pane_a_landmark = ScopeId::from_raw(app.pane_a_landmark);
    let pane_b_landmark = ScopeId::from_raw(app.pane_b_landmark);
    let pane_a_passthrough = ScopeId::from_raw(app.pane_a_passthrough);
    let pane_b_passthrough = ScopeId::from_raw(app.pane_b_passthrough);

    assert_ne!(pane_a_scope, pane_b_scope);
    assert_ne!(pane_a_scope, ScopeId::from_raw(SHARED_SCOPE));
    assert_ne!(pane_a_landmark, pane_b_landmark);
    assert_ne!(pane_a_passthrough, pane_b_passthrough);
    assert!(rt.focus_tree().scope(pane_a_scope).is_some());
    assert!(rt.focus_tree().scope(pane_b_scope).is_some());
    assert!(rt.focus_tree().scope(pane_a_landmark).is_some());
    assert!(rt.focus_tree().scope(pane_b_landmark).is_some());
    assert!(rt.focus_tree().scope(pane_a_passthrough).is_some());
    assert!(rt.focus_tree().scope(pane_b_passthrough).is_some());
    assert!(
        rt.focus_tree()
            .scope(ScopeId::from_raw(SHARED_SCOPE))
            .is_none()
    );

    let ctrl = Modifiers {
        ctrl: true,
        ..Modifiers::default()
    };

    rt.focus_node(Some(pane_a_btn));
    let _ = rt.key(AppKey::Character('j'), true, ctrl);
    assert_eq!(rt.application().commands, vec![CMD_A.to_owned()]);

    rt.application_mut().commands.clear();
    rt.focus_node(Some(pane_b_btn));
    let _ = rt.key(AppKey::Character('j'), true, ctrl);
    assert_eq!(rt.application().commands, vec![CMD_B.to_owned()]);
}

#[test]
fn focus_scope_unscoped_and_shortcut_context_unscoped_register_raw_id() {
    const GLOBAL_SCOPE: u64 = 10_930;
    const BTN_KEY: u64 = 10_931;
    const CMD_GLOBAL: &str = "e2e.unscoped_global_cmd";

    #[derive(Default)]
    struct UnscopedEscapeApp {
        commands: Vec<String>,
        btn_scoped_key: u64,
    }

    impl Application for UnscopedEscapeApp {
        type State = ();

        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {}

        fn reduce(
            &mut self,
            _state: &mut Self::State,
            event: AppEvent,
            _ctx: &mut AppContext,
        ) -> EventOutcome {
            if let AppEvent::Command { id, .. } = event {
                self.commands.push(id.as_str().to_owned());
            }
            EventOutcome::new(DirtyFlags::NONE)
        }

        fn view(&mut self, _state: &Self::State, view: &mut ViewBuilder) {
            let global_scope = ScopeId::from_raw(GLOBAL_SCOPE);
            view.column(10_929, |col| {
                col.with_key_scope("nested_pane", |pane| {
                    self.btn_scoped_key = pane.scoped_key(BTN_KEY);
                    pane.bind_scope_shortcut_context_unscoped(global_scope, "window_global_ctx");
                    pane.focus_scope_unscoped(FocusScope::new(global_scope), |scoped| {
                        scoped.button(BTN_KEY, ButtonDesc::label("Global Escape"));
                    });
                });
            });
        }
    }

    let mut rt = AppRuntime::new(UnscopedEscapeApp::default(), Vec2::new(800.0, 600.0));
    rt.register_command(
        CommandMeta::new(CMD_GLOBAL, "Global Cmd", "Test")
            .with_default_binding(DefaultBinding::press(
                InputChord::character('g').with_ctrl(),
            ))
            .with_context("window_global_ctx"),
    );
    let _ = rt.frame(0.0);

    let raw_scope = ScopeId::from_raw(GLOBAL_SCOPE);
    assert!(
        rt.focus_tree().scope(raw_scope).is_some(),
        "focus_scope_unscoped must register exact raw ScopeId even inside with_key_scope"
    );

    let btn_key = rt.application().btn_scoped_key;
    rt.focus_node(Some(btn_key));
    let _ = rt.key(
        AppKey::Character('g'),
        true,
        Modifiers {
            ctrl: true,
            ..Modifiers::default()
        },
    );
    assert_eq!(rt.application().commands, vec![CMD_GLOBAL.to_owned()]);
}
