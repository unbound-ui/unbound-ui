//! Wave-5 shortcut routing and IME composition state machine hardening tests.
//!
//! Covers:
//! 1. Modifier combination normalization (ASCII case folding, self-modifier stripping,
//!    cross-modifier preservation, and normalized conflict detection).
//! 2. Deterministic priority arbitration for duplicate/conflicting shortcuts
//!    (`Press` vs `PressRepeat` mutual exclusion, `Drag` context + direction specificity,
//!    `Wheel` context priority, and `Keymap` two-chord sequence scope precedence).
//! 3. Disabled / invisible target filtering across `ShortcutContextStack` and pointer targets.
//! 4. Auto-repeat boundaries (context liveness mid-hold, non-finite/rollback timestamps,
//!    competition gating, and spurious repeats after release/clear).
//! 5. IME composition state machine hardening (empty preedit, idle update/commit/cancel
//!    idempotency, UTF-8 cursor sanitization, mid-composition focus switch & window blur
//!    forced cancel/commit cleanup, and integration with `InputRoutingPipeline`).
//! 6. Double-run determinism verification across the full combined scenario.

use unbound_input::{
    CommandId, CommandMeta, CommandRegistry, ConflictSeverity, DragDirection, ImeCompositionAction,
    ImeCompositionInterruptPolicy, ImeCompositionPhase, ImeCompositionState, ImeInputEvent,
    InputChord, InputRoutingPipeline, InputRoutingSnapshot, InputRoutingStage, InputSequence,
    KeyChord, Keymap, KeymapOverrides, ModifierKey, MouseButton, PointerTargetContext,
    RoutedKeyKind, ShortcutBinding, ShortcutContextStack, ShortcutEngine, ShortcutInputEvent,
    TriggerPhase, WheelDirection, WheelRoutingSnapshot, WheelRoutingStage, detect_conflicts,
    should_isolate_for_text_input,
};
use unbound_math::Vec2;

#[test]
fn w5_modifier_combination_normalization_and_conflict_detection() {
    // 1. ASCII case normalization on InputChord / InputSequence / KeyChord.
    let upper_chord = InputChord::character('P').with_ctrl().with_shift();
    let lower_chord = InputChord::character('p').with_ctrl().with_shift();
    assert_eq!(upper_chord.normalized(), lower_chord);
    assert_eq!(
        KeyChord::character('S').with_ctrl().normalized(),
        KeyChord::character('s').with_ctrl()
    );

    // 2. Self-referential modifier bit is stripped while cross-modifiers are preserved.
    assert_eq!(
        InputChord::modifier(ModifierKey::Ctrl)
            .with_ctrl()
            .normalized(),
        InputChord::modifier(ModifierKey::Ctrl)
    );
    assert_eq!(
        InputChord::modifier(ModifierKey::Shift)
            .with_ctrl()
            .with_shift()
            .normalized(),
        InputChord::modifier(ModifierKey::Shift).with_ctrl()
    );

    // 3. ShortcutEngine matches uppercase press and self-modifier press against normalized bindings.
    let mut engine = ShortcutEngine::<&'static str>::new();
    engine.bind(ShortcutBinding::press(lower_chord, None, "palette.open"));
    engine.bind(ShortcutBinding::press(
        InputChord::modifier(ModifierKey::Shift).with_ctrl(),
        None,
        "layout.switch",
    ));
    engine.bind(ShortcutBinding::new(
        [
            InputChord::character('k').with_ctrl(),
            InputChord::character('s').with_ctrl(),
        ],
        TriggerPhase::Press,
        None,
        "shortcuts.open",
    ));

    let m1 = engine.process(
        ShortcutInputEvent::Press {
            chord: upper_chord,
            position: Vec2::ZERO,
            now: 0.0,
        },
        &[],
    );
    assert_eq!(m1.len(), 1);
    assert_eq!(m1[0].action, "palette.open");
    assert_eq!(m1[0].chord, lower_chord);

    let m2 = engine.process(
        ShortcutInputEvent::Press {
            chord: InputChord::modifier(ModifierKey::Shift)
                .with_ctrl()
                .with_shift(),
            position: Vec2::ZERO,
            now: 0.1,
        },
        &[],
    );
    assert_eq!(m2.len(), 1);
    assert_eq!(m2[0].action, "layout.switch");

    // Multi-step sequence with mixed uppercase/lowercase inputs.
    assert!(
        engine
            .process(
                ShortcutInputEvent::Press {
                    chord: InputChord::character('K').with_ctrl(),
                    position: Vec2::ZERO,
                    now: 0.2,
                },
                &[],
            )
            .is_empty()
    );
    let seq_hit = engine.process(
        ShortcutInputEvent::Press {
            chord: InputChord::character('S').with_ctrl(),
            position: Vec2::ZERO,
            now: 0.3,
        },
        &[],
    );
    assert_eq!(seq_hit.len(), 1);
    assert_eq!(seq_hit[0].action, "shortcuts.open");

    // 4. detect_conflicts catches uppercase and self-modifier duplicates deterministically.
    let registry = CommandRegistry::with_builtin_defaults();
    let existing = registry.resolve_effective_bindings(&KeymapOverrides::new());
    let conflicts = detect_conflicts(
        &CommandId::new("host.duplicate_palette"),
        &InputSequence::single(InputChord::character('P').with_ctrl().with_shift()),
        TriggerPhase::Press,
        None,
        &existing,
    );
    assert!(
        conflicts
            .iter()
            .any(|c| c.severity == ConflictSeverity::Hard),
        "uppercase Ctrl+Shift+P must collide with builtin Ctrl+Shift+p"
    );

    let prefix_conflicts = detect_conflicts(
        &CommandId::new("host.upper_prefix"),
        &InputSequence::single(InputChord::character('K').with_ctrl()),
        TriggerPhase::Press,
        None,
        &existing,
    );
    assert!(
        prefix_conflicts
            .iter()
            .any(|c| c.severity == ConflictSeverity::CoexistHint),
        "uppercase Ctrl+K must detect prefix coexistence with Ctrl+K, Ctrl+S"
    );
}

#[test]
fn w5_duplicate_and_conflicting_shortcuts_arbitrate_deterministically() {
    // 1. Press vs PressRepeat mutual exclusion: inner context wins over later-registered global,
    //    and same-scope later registration wins; never double-fires on one press.
    let mut engine = ShortcutEngine::<&'static str>::new();
    let arrow = InputChord::named("ArrowDown");
    engine.bind(ShortcutBinding::new(
        arrow,
        TriggerPhase::PressRepeat,
        Some("List"),
        "list.down.repeat",
    ));
    engine.bind(ShortcutBinding::press(arrow, None, "global.down.press"));

    let in_list = engine.process(
        ShortcutInputEvent::Press {
            chord: arrow,
            position: Vec2::ZERO,
            now: 0.0,
        },
        &["Window", "List"],
    );
    assert_eq!(
        in_list.len(),
        1,
        "Press and PressRepeat must not double-fire"
    );
    assert_eq!(in_list[0].action, "list.down.repeat");
    assert_eq!(in_list[0].phase, TriggerPhase::PressRepeat);

    // Same-scope tie-break: later registration wins between Press and PressRepeat.
    let mut tie_engine = ShortcutEngine::<&'static str>::new();
    let key = InputChord::character('j');
    tie_engine.bind(ShortcutBinding::new(
        key,
        TriggerPhase::PressRepeat,
        Some("Editor"),
        "first.repeat",
    ));
    tie_engine.bind(ShortcutBinding::press(key, Some("Editor"), "second.press"));
    let tie_hit = tie_engine.process(
        ShortcutInputEvent::Press {
            chord: key,
            position: Vec2::ZERO,
            now: 0.0,
        },
        &["Editor"],
    );
    assert_eq!(tie_hit.len(), 1);
    assert_eq!(tie_hit[0].action, "second.press");
    assert_eq!(tie_hit[0].phase, TriggerPhase::Press);

    // 2. Drag specificity & context priority: inner Drag(Right) beats later-registered global Drag(Any),
    //    and same-scope cardinal Drag(Right) beats Horizontal and Any regardless of registration order.
    let mut drag_engine = ShortcutEngine::<&'static str>::new();
    let right_btn = InputChord::mouse(MouseButton::Right);
    drag_engine.bind(ShortcutBinding::new(
        right_btn,
        TriggerPhase::Drag(DragDirection::Right),
        Some("Canvas"),
        "canvas.drag.right",
    ));
    drag_engine.bind(ShortcutBinding::new(
        right_btn,
        TriggerPhase::Drag(DragDirection::Horizontal),
        Some("Canvas"),
        "canvas.drag.horiz",
    ));
    drag_engine.bind(ShortcutBinding::new(
        right_btn,
        TriggerPhase::Drag(DragDirection::Any),
        None,
        "global.drag.any",
    ));

    drag_engine.process(
        ShortcutInputEvent::Press {
            chord: right_btn,
            position: Vec2::new(10.0, 10.0),
            now: 1.0,
        },
        &["Window", "Canvas"],
    );
    let drag_hit = drag_engine.process(
        ShortcutInputEvent::Move {
            position: Vec2::new(30.0, 11.0),
            now: 1.05,
        },
        &["Window", "Canvas"],
    );
    assert_eq!(drag_hit.len(), 1);
    assert_eq!(drag_hit[0].action, "canvas.drag.right");
    assert_eq!(drag_hit[0].phase, TriggerPhase::Drag(DragDirection::Right));

    // 3. Wheel priority: inner context Press beats later-registered global Click.
    let mut wheel_engine = ShortcutEngine::<&'static str>::new();
    let wheel_up = InputChord::wheel(WheelDirection::Up).with_ctrl();
    wheel_engine.bind(ShortcutBinding::press(
        wheel_up,
        Some("Canvas"),
        "canvas.zoom.in",
    ));
    wheel_engine.bind(ShortcutBinding::new(
        wheel_up,
        TriggerPhase::Click,
        None,
        "global.zoom.click",
    ));
    let wheel_hit = wheel_engine.process(
        ShortcutInputEvent::Wheel {
            chord: wheel_up,
            position: Vec2::ZERO,
            now: 2.0,
        },
        &["Window", "Canvas"],
    );
    assert_eq!(wheel_hit.len(), 1);
    assert_eq!(wheel_hit[0].action, "canvas.zoom.in");

    // 4. Keymap two-chord sequence: exact context beats later-registered global sequence,
    //    and matches regardless of ASCII letter case.
    let mut km = Keymap::new();
    let p = KeyChord::character('k').with_ctrl();
    let c = KeyChord::character('s').with_ctrl();
    km.bind_sequence(p, c, Some("Modal"), 200);
    km.bind_sequence(p, c, None, 100);

    assert_eq!(
        km.feed(KeyChord::character('K').with_ctrl(), Some("Modal"), 0.0),
        None
    );
    assert_eq!(
        km.feed(KeyChord::character('S').with_ctrl(), Some("Modal"), 0.2),
        Some(200),
        "exact context two-chord sequence must win over later-registered global sequence"
    );
}

#[test]
fn w5_disabled_and_invisible_target_filtering() {
    let mut raw_stack = ShortcutContextStack::new();
    assert!(raw_stack.push_if_interactive("Window", Some(1), true, true));
    assert!(raw_stack.push_if_interactive("Pane", Some(10), true, true));
    // Disabled target is rejected at push time.
    assert!(!raw_stack.push_if_interactive("TextInput", Some(20), false, true));
    // Invisible target is rejected at push time.
    assert!(!raw_stack.push_if_interactive("TextInput", Some(21), true, false));
    assert_eq!(raw_stack.context_names(), vec!["Window", "Pane"]);

    // Dynamic filtering when a previously pushed target becomes disabled/invisible.
    raw_stack.push("TextInput", Some(30));
    raw_stack.push("InlineEdit", Some(40));
    let is_interactive = |node: u64| matches!(node, 1 | 10);
    let filtered = raw_stack.filtered_by_target(is_interactive);
    assert_eq!(filtered.context_names(), vec!["Window", "Pane"]);
    assert!(!filtered.is_text_input_active());
    assert_eq!(
        raw_stack.resolve_target_for_context_filtered(None, is_interactive),
        Some(10)
    );
    assert_eq!(
        raw_stack.resolve_target_for_context_filtered(Some("TextInput"), is_interactive),
        None
    );

    // Pointer target filtering: disabled or invisible TabItem must not attach TAB_ITEM context.
    let disabled_tab = PointerTargetContext::tab_item(99);
    let merged_disabled = filtered.with_pointer_target_if(Some(&disabled_tab), false, true);
    let merged_invisible = filtered.with_pointer_target_if(Some(&disabled_tab), true, false);
    assert_eq!(merged_disabled.context_names(), vec!["Window", "Pane"]);
    assert_eq!(merged_invisible.context_names(), vec!["Window", "Pane"]);

    // End-to-end check: shortcut bound to inner disabled context falls back to outer active context.
    let mut registry = CommandRegistry::new();
    registry.register(
        CommandMeta::new("pane.action", "Pane Action", "Test")
            .with_context("Pane")
            .with_default_binding(unbound_input::DefaultBinding::press(
                InputChord::character('r').with_ctrl(),
            )),
    );
    registry.register(
        CommandMeta::new("text.action", "Text Action", "Test")
            .with_context("TextInput")
            .with_default_binding(unbound_input::DefaultBinding::press(
                InputChord::character('r').with_ctrl(),
            )),
    );
    let mut engine = registry.build_engine(&KeymapOverrides::new());
    let hit = engine.process(
        ShortcutInputEvent::Press {
            chord: InputChord::character('r').with_ctrl(),
            position: Vec2::ZERO,
            now: 0.0,
        },
        &filtered.context_names(),
    );
    assert_eq!(hit.len(), 1);
    assert_eq!(hit[0].action, CommandId::new("pane.action"));
    assert_eq!(
        filtered.resolve_target_for_context(hit[0].context.as_deref()),
        Some(10)
    );
}

#[test]
fn w5_auto_repeat_boundaries_context_liveness_and_timestamp_guards() {
    let mut engine = ShortcutEngine::<&'static str>::new();
    let down = InputChord::named("ArrowDown");
    engine.bind(ShortcutBinding::new(
        down,
        TriggerPhase::PressRepeat,
        Some("List"),
        "list.down",
    ));

    // Initial press in List fires once.
    let p = engine.process(
        ShortcutInputEvent::Press {
            chord: down,
            position: Vec2::ZERO,
            now: 1.0,
        },
        &["Window", "List"],
    );
    assert_eq!(p.len(), 1);
    assert_eq!(p[0].action, "list.down");

    // Valid repeat in List fires.
    let r1 = engine.process(
        ShortcutInputEvent::Repeat {
            chord: down,
            position: Vec2::ZERO,
            now: 1.1,
        },
        &["Window", "List"],
    );
    assert_eq!(r1.len(), 1);

    // Non-finite timestamp or clock rollback must not fire repeat.
    assert!(
        engine
            .process(
                ShortcutInputEvent::Repeat {
                    chord: down,
                    position: Vec2::ZERO,
                    now: f64::NAN,
                },
                &["Window", "List"],
            )
            .is_empty()
    );
    assert!(
        engine
            .process(
                ShortcutInputEvent::Repeat {
                    chord: down,
                    position: Vec2::ZERO,
                    now: 0.5,
                },
                &["Window", "List"],
            )
            .is_empty()
    );

    // Context change mid-hold (List dismissed/disabled -> Modal active) blocks out-of-scope repeat.
    assert!(
        engine
            .process(
                ShortcutInputEvent::Repeat {
                    chord: down,
                    position: Vec2::ZERO,
                    now: 1.2,
                },
                &["Window", "Modal"],
            )
            .is_empty()
    );

    // PressRepeat competing with Hold must not prematurely fire Repeat before Hold resolves.
    let mut compete_engine = ShortcutEngine::<&'static str>::new();
    let key_a = InputChord::character('a').with_ctrl();
    compete_engine.bind(ShortcutBinding::new(
        key_a,
        TriggerPhase::PressRepeat,
        None,
        "a.repeat",
    ));
    compete_engine.bind(ShortcutBinding::new(
        key_a,
        TriggerPhase::Hold,
        None,
        "a.hold",
    ));

    assert!(
        compete_engine
            .process(
                ShortcutInputEvent::Press {
                    chord: key_a,
                    position: Vec2::ZERO,
                    now: 2.0,
                },
                &[],
            )
            .is_empty()
    );
    assert!(
        compete_engine
            .process(
                ShortcutInputEvent::Repeat {
                    chord: InputChord::character('A').with_ctrl(),
                    position: Vec2::ZERO,
                    now: 2.2,
                },
                &[],
            )
            .is_empty()
    );
    let hold_hit = compete_engine.process(
        ShortcutInputEvent::Repeat {
            chord: InputChord::character('A').with_ctrl(),
            position: Vec2::ZERO,
            now: 2.5,
        },
        &[],
    );
    assert_eq!(hold_hit.len(), 1);
    assert_eq!(hold_hit[0].phase, TriggerPhase::Hold);
    assert_eq!(hold_hit[0].action, "a.hold");
}

#[test]
fn w5_ime_composition_state_machine_boundaries_and_routing_integration() {
    let mut ime = ImeCompositionState::new();
    let mut stack = ShortcutContextStack::new();
    stack.push("Window", Some(1));
    stack.push("TextInput", Some(100));

    // 1. Idle idempotency: Cancel / empty Preedit / empty Commit / Disabled / Blur are all Noop.
    assert_eq!(ime.phase(), ImeCompositionPhase::Idle);
    assert_eq!(ime.apply(ImeInputEvent::Cancel), ImeCompositionAction::Noop);
    assert_eq!(
        ime.apply(ImeInputEvent::Preedit {
            text: String::new(),
            cursor: Some((0, 0)),
        }),
        ImeCompositionAction::Noop
    );
    assert_eq!(
        ime.apply(ImeInputEvent::Commit(String::new())),
        ImeCompositionAction::Noop
    );
    assert!(!ime.is_preedit_active());

    // 2. Focus on TextInput(100), start composition, update preedit with malformed UTF-8 offsets.
    assert_eq!(
        ime.apply(ImeInputEvent::FocusChanged {
            new_target: Some(100),
            ime_allowed: true,
        }),
        ImeCompositionAction::Noop
    );
    assert_eq!(
        ime.apply(ImeInputEvent::Start),
        ImeCompositionAction::Started { target: Some(100) }
    );
    // Redundant Start while composing is idempotent.
    assert_eq!(ime.apply(ImeInputEvent::Start), ImeCompositionAction::Noop);

    let preedit_action = ime.apply(ImeInputEvent::Preedit {
        text: "\u{4E2D}\u{6587}\u{8F93}\u{5165}".to_owned(),
        cursor: Some((10, 2)), // reversed + mid-codepoint bytes
    });
    assert!(matches!(
        preedit_action,
        ImeCompositionAction::Updated {
            target: Some(100),
            ..
        }
    ));
    let sanitized = ime.preedit().expect("preedit must exist");
    let (start, end) = sanitized.cursor.expect("cursor must exist");
    assert!(start <= end && end <= sanitized.text.len());
    assert!(sanitized.text.is_char_boundary(start));
    assert!(sanitized.text.is_char_boundary(end));
    assert!(ime.is_preedit_active());

    // Verify routing pipeline and text isolation honor active IME preedit.
    let active_snap = InputRoutingSnapshot {
        ime_preedit_active: ime.is_preedit_active(),
        text_input_focused: true,
        shortcut_scope_active: true,
        ..InputRoutingSnapshot::default()
    };
    assert_eq!(
        InputRoutingPipeline::plan(&active_snap, RoutedKeyKind::ShortcutChord).primary,
        InputRoutingStage::ImeCapture
    );
    assert!(should_isolate_for_text_input(
        InputChord::character('c').with_ctrl(),
        ime.is_preedit_active(),
        &stack,
    ));
    let wheel_during_ime = InputRoutingPipeline::plan_wheel(&WheelRoutingSnapshot {
        ime_preedit_active: ime.is_preedit_active(),
        shortcuts_active: true,
        ..WheelRoutingSnapshot::default()
    });
    assert!(!wheel_during_ime.allows_stage(WheelRoutingStage::ShortcutMatch));

    // Same-target focus refresh does not disturb active composition.
    assert_eq!(
        ime.apply(ImeInputEvent::FocusChanged {
            new_target: Some(100),
            ime_allowed: true,
        }),
        ImeCompositionAction::Noop
    );
    assert!(ime.is_preedit_active());

    // 3. Empty preedit exits composition cleanly without dirty state.
    assert_eq!(
        ime.apply(ImeInputEvent::Preedit {
            text: String::new(),
            cursor: None,
        }),
        ImeCompositionAction::Cancelled {
            target: Some(100),
            discarded_text: "\u{4E2D}\u{6587}\u{8F93}\u{5165}".to_owned(),
            forced: false,
        }
    );
    assert!(!ime.is_composing());
    assert!(!ime.is_preedit_active());
    assert!(ime.preedit().is_none());

    // Routing immediately resumes normal stages after composition clears.
    let cleared_snap = InputRoutingSnapshot {
        ime_preedit_active: ime.is_preedit_active(),
        text_input_focused: true,
        shortcut_scope_active: true,
        shortcut_exempt_in_text_input: true,
        ..InputRoutingSnapshot::default()
    };
    assert_eq!(
        InputRoutingPipeline::plan(&cleared_snap, RoutedKeyKind::ShortcutChord).primary,
        InputRoutingStage::ShortcutScope
    );

    // 4. Mid-composition focus switch to PasswordBox (ime_allowed = false) forces Cancel cleanup.
    ime.apply(ImeInputEvent::Preedit {
        text: "secret_draft".to_owned(),
        cursor: Some((0, 12)),
    });
    assert_eq!(
        ime.apply(ImeInputEvent::FocusChanged {
            new_target: Some(200),
            ime_allowed: false,
        }),
        ImeCompositionAction::Cancelled {
            target: Some(100),
            discarded_text: "secret_draft".to_owned(),
            forced: true,
        }
    );
    assert!(!ime.is_composing());
    assert!(!ime.is_preedit_active());
    assert_eq!(ime.active_target(), Some(200));
    // PasswordBox rejects subsequent IME preedit/start.
    assert_eq!(ime.apply(ImeInputEvent::Start), ImeCompositionAction::Noop);
    assert_eq!(
        ime.apply(ImeInputEvent::Preedit {
            text: "abc".to_owned(),
            cursor: None,
        }),
        ImeCompositionAction::Noop
    );

    // 5. CommitPreedit policy: window blur force-commits non-empty preedit, and bare Start
    //    force-cancels instead of emitting an empty commit.
    ime.set_interrupt_policy(ImeCompositionInterruptPolicy::CommitPreedit);
    ime.apply(ImeInputEvent::FocusChanged {
        new_target: Some(100),
        ime_allowed: true,
    });
    ime.apply(ImeInputEvent::Preedit {
        text: "\u{5F85}\u{63D0}\u{4EA4}".to_owned(),
        cursor: None,
    });
    assert_eq!(
        ime.apply(ImeInputEvent::WindowFocusChanged { active: false }),
        ImeCompositionAction::Committed {
            target: Some(100),
            text: "\u{5F85}\u{63D0}\u{4EA4}".to_owned(),
            forced: true,
        }
    );
    assert!(!ime.is_composing());
    assert!(ime.preedit().is_none());

    // Re-activate window, enter bare Start (empty preedit), then blur -> Cancelled (never empty commit).
    ime.apply(ImeInputEvent::WindowFocusChanged { active: true });
    assert_eq!(
        ime.apply(ImeInputEvent::Start),
        ImeCompositionAction::Started { target: Some(100) }
    );
    assert_eq!(
        ime.apply(ImeInputEvent::WindowFocusChanged { active: false }),
        ImeCompositionAction::Cancelled {
            target: Some(100),
            discarded_text: String::new(),
            forced: true,
        }
    );
    assert!(!ime.is_composing());
    assert!(ime.preedit().is_none());
}

#[test]
fn w5_double_run_determinism_for_shortcuts_and_ime() {
    fn run_trace() -> (Vec<String>, Vec<ImeCompositionAction>, bool, bool) {
        let mut engine = ShortcutEngine::<&'static str>::new();
        let ctrl_s = InputChord::character('s').with_ctrl();
        engine.bind(ShortcutBinding::press(ctrl_s, None, "global.save"));
        engine.bind(ShortcutBinding::new(
            ctrl_s,
            TriggerPhase::PressRepeat,
            Some("Editor"),
            "editor.save.repeat",
        ));
        engine.bind(ShortcutBinding::new(
            [
                InputChord::character('k').with_ctrl(),
                InputChord::character('c').with_ctrl(),
            ],
            TriggerPhase::Press,
            Some("Editor"),
            "editor.comment",
        ));

        let mut stack = ShortcutContextStack::new();
        stack.push_if_interactive("Window", Some(1), true, true);
        stack.push_if_interactive("Editor", Some(2), true, true);
        stack.push_if_interactive("DisabledChild", Some(3), false, true);
        let ctx = stack.context_names();

        let mut shortcut_trace = Vec::new();
        for ev in [
            ShortcutInputEvent::Press {
                chord: InputChord::character('S').with_ctrl(),
                position: Vec2::ZERO,
                now: 0.0,
            },
            ShortcutInputEvent::Repeat {
                chord: InputChord::character('S').with_ctrl(),
                position: Vec2::ZERO,
                now: 0.1,
            },
            ShortcutInputEvent::Release {
                chord: InputChord::character('s').with_ctrl(),
                position: Vec2::ZERO,
                now: 0.2,
            },
            ShortcutInputEvent::Press {
                chord: InputChord::character('K').with_ctrl(),
                position: Vec2::ZERO,
                now: 0.3,
            },
            ShortcutInputEvent::Press {
                chord: InputChord::character('C').with_ctrl(),
                position: Vec2::ZERO,
                now: 0.4,
            },
        ] {
            for m in engine.process(ev, &ctx) {
                shortcut_trace.push(format!("{}:{:?}:{:?}", m.action, m.phase, m.context));
            }
        }

        let mut ime = ImeCompositionState::new()
            .with_interrupt_policy(ImeCompositionInterruptPolicy::CommitPreedit);
        let ime_events = [
            ImeInputEvent::Cancel,
            ImeInputEvent::FocusChanged {
                new_target: Some(2),
                ime_allowed: true,
            },
            ImeInputEvent::Preedit {
                text: "\u{6C49}\u{5B57}".to_owned(),
                cursor: Some((5, 1)),
            },
            ImeInputEvent::FocusChanged {
                new_target: Some(9),
                ime_allowed: true,
            },
            ImeInputEvent::Preedit {
                text: "tmp".to_owned(),
                cursor: None,
            },
            ImeInputEvent::Preedit {
                text: String::new(),
                cursor: None,
            },
            ImeInputEvent::WindowFocusChanged { active: false },
        ];
        let ime_trace: Vec<ImeCompositionAction> =
            ime_events.into_iter().map(|e| ime.apply(e)).collect();

        (
            shortcut_trace,
            ime_trace,
            ime.is_composing(),
            ime.is_preedit_active(),
        )
    }

    let run1 = run_trace();
    let run2 = run_trace();
    assert_eq!(
        run1, run2,
        "double-run traces must be bit-for-bit identical"
    );
    assert_eq!(
        run1.0,
        vec![
            "editor.save.repeat:PressRepeat:Some(\"Editor\")",
            "editor.save.repeat:PressRepeat:Some(\"Editor\")",
            "editor.comment:Press:Some(\"Editor\")",
        ]
    );
    assert!(!run1.2);
    assert!(!run1.3);
}
