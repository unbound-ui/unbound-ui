//! ADR-0064 统一快捷键展示 IR、安全解析器、方言、命令联动与读屏契约测试（L1）。

use unbound_input::{
    CommandId, CommandMeta, CommandRegistry, DefaultBinding, InputChord, InputKey, InputSequence,
    KeyCapTokenIr, KeyDisplayDialect, KeymapOverrides, MouseButton, ShortcutDisplaySpec,
    ShortcutParseError, TriggerPhase, WheelDirection, parse_shortcut_str,
};

#[test]
fn q3_dialect_unifies_meta_and_differentiates_platforms() {
    // 同一输入和弦：Meta + Shift + ArrowUp
    let chord = InputChord::named("ArrowUp").with_meta().with_shift();
    let spec = ShortcutDisplaySpec::from_chord(chord);

    let win = spec.plain_text(KeyDisplayDialect::Windows);
    let linux = spec.plain_text(KeyDisplayDialect::Linux);
    let mac = spec.plain_text(KeyDisplayDialect::MacOs);
    let compact = spec.plain_text(KeyDisplayDialect::CompactSymbols);

    // 彻底消除 Meta 分裂：任何方言均不得再暴露裸 "Meta"
    for rendered in [&win, &linux, &mac, &compact] {
        assert!(
            !rendered.contains("Meta"),
            "rendered dialect text must not leak raw 'Meta': {rendered}"
        );
    }

    // Windows: Win + Shift + Up
    assert!(win.contains("Win"), "Windows should use Win: {win}");
    assert!(win.contains("Shift"), "Windows should use Shift: {win}");
    assert!(
        win.contains("Up"),
        "Windows should shorten ArrowUp to Up: {win}"
    );
    assert!(
        win.contains('+'),
        "Windows full mode should join with '+': {win}"
    );

    // Linux: Super + Shift + Up
    assert!(linux.contains("Super"), "Linux should use Super: {linux}");
    assert!(linux.contains("Shift"), "Linux should use Shift: {linux}");
    assert!(
        linux.contains("Up"),
        "Linux should shorten ArrowUp to Up: {linux}"
    );

    // MacOs 与 CompactSymbols 使用苹果/紧凑符号且不混入 Win/Super
    assert!(
        !mac.contains("Win") && !mac.contains("Super"),
        "MacOs must not contain Win/Super: {mac}"
    );
    assert!(
        compact.contains('⌘') && compact.contains('⇧') && compact.contains('↑'),
        "CompactSymbols should render compact symbols (⌘⇧↑): {compact}"
    );
    assert!(
        !compact.contains('+'),
        "CompactSymbols chord should pack symbols without '+' separator: {compact}"
    );
}

#[test]
fn q2_safe_parser_handles_valid_chords_sequences_branches_and_pointer_tokens() {
    // 1. 正常组合键 Ctrl+Shift+P
    let normal = parse_shortcut_str("Ctrl+Shift+P").expect("Ctrl+Shift+P should parse");
    assert_eq!(normal.branches.len(), 1);
    assert_eq!(normal.branches[0].steps.len(), 1);
    assert_eq!(
        normal.branches[0].steps[0].tokens,
        vec![
            KeyCapTokenIr::Keyboard("Ctrl".to_owned()),
            KeyCapTokenIr::Keyboard("Shift".to_owned()),
            KeyCapTokenIr::Keyboard("P".to_owned()),
        ]
    );

    // 2. 加号作为主键：Ctrl++ 与 Shift++
    let ctrl_plus = parse_shortcut_str("Ctrl++").expect("Ctrl++ should parse");
    assert_eq!(
        ctrl_plus.branches[0].steps[0].tokens,
        vec![
            KeyCapTokenIr::Keyboard("Ctrl".to_owned()),
            KeyCapTokenIr::Keyboard("+".to_owned()),
        ]
    );
    let shift_plus = parse_shortcut_str("Shift++").expect("Shift++ should parse");
    assert_eq!(
        shift_plus.branches[0].steps[0].tokens,
        vec![
            KeyCapTokenIr::Keyboard("Shift".to_owned()),
            KeyCapTokenIr::Keyboard("+".to_owned()),
        ]
    );

    // 3. 逗号作为主键 Ctrl+, vs 两步连击序列 Ctrl+K, Ctrl+S
    let ctrl_comma = parse_shortcut_str("Ctrl+,").expect("Ctrl+, should parse as single chord");
    assert_eq!(ctrl_comma.branches.len(), 1);
    assert_eq!(ctrl_comma.branches[0].steps.len(), 1);
    assert_eq!(
        ctrl_comma.branches[0].steps[0].tokens,
        vec![
            KeyCapTokenIr::Keyboard("Ctrl".to_owned()),
            KeyCapTokenIr::Keyboard(",".to_owned()),
        ]
    );

    let two_step = parse_shortcut_str("Ctrl+K, Ctrl+S").expect("Ctrl+K, Ctrl+S should parse");
    assert_eq!(two_step.branches.len(), 1);
    assert_eq!(two_step.branches[0].steps.len(), 2);
    assert_eq!(
        two_step.branches[0].steps[0].tokens,
        vec![
            KeyCapTokenIr::Keyboard("Ctrl".to_owned()),
            KeyCapTokenIr::Keyboard("K".to_owned()),
        ]
    );
    assert_eq!(
        two_step.branches[0].steps[1].tokens,
        vec![
            KeyCapTokenIr::Keyboard("Ctrl".to_owned()),
            KeyCapTokenIr::Keyboard("S".to_owned()),
        ]
    );

    // 4. 备选分支 'Space / Enter' 与 'Ctrl+Shift+P / Cmd+Shift+P'
    let alt_keys = parse_shortcut_str("Space / Enter").expect("Space / Enter should parse");
    assert_eq!(alt_keys.branches.len(), 2);
    assert_eq!(
        alt_keys.branches[0].steps[0].tokens,
        vec![KeyCapTokenIr::Keyboard("Space".to_owned())]
    );
    assert_eq!(
        alt_keys.branches[1].steps[0].tokens,
        vec![KeyCapTokenIr::Keyboard("Enter".to_owned())]
    );

    let alt_chords = parse_shortcut_str("Ctrl+Shift+P / Cmd+Shift+P")
        .expect("Ctrl+Shift+P / Cmd+Shift+P should parse");
    assert_eq!(alt_chords.branches.len(), 2);
    assert_eq!(alt_chords.branches[0].steps.len(), 1);
    assert_eq!(alt_chords.branches[1].steps.len(), 1);
    assert_eq!(
        alt_chords.branches[1].steps[0].tokens[0],
        KeyCapTokenIr::Keyboard("Meta".to_owned())
    );

    // 5. 鼠标与滚轮混合及动作后缀
    let drag = parse_shortcut_str("mouse-left:Drag").expect("mouse-left:Drag should parse");
    assert_eq!(
        drag.branches[0].steps[0].tokens,
        vec![KeyCapTokenIr::Mouse {
            button: MouseButton::Left,
            action_label: Some("Drag".to_owned()),
        }]
    );

    let ctrl_right = parse_shortcut_str("Ctrl+mouse-right").expect("Ctrl+mouse-right should parse");
    assert_eq!(
        ctrl_right.branches[0].steps[0].tokens,
        vec![
            KeyCapTokenIr::Keyboard("Ctrl".to_owned()),
            KeyCapTokenIr::Mouse {
                button: MouseButton::Right,
                action_label: None,
            },
        ]
    );

    let wheel_zoom = parse_shortcut_str("wheel-up:Zoom").expect("wheel-up:Zoom should parse");
    assert_eq!(
        wheel_zoom.branches[0].steps[0].tokens,
        vec![KeyCapTokenIr::Wheel {
            direction: WheelDirection::Up,
            action_label: Some("Zoom".to_owned()),
        }]
    );

    let mouse_back = parse_shortcut_str("mouse-back").expect("mouse-back should parse");
    assert_eq!(
        mouse_back.branches[0].steps[0].tokens,
        vec![KeyCapTokenIr::Mouse {
            button: MouseButton::X1,
            action_label: None,
        }]
    );
}

#[test]
fn q2_safe_parser_rejects_malformed_inputs_without_panicking() {
    assert!(matches!(
        parse_shortcut_str(""),
        Err(ShortcutParseError::Empty)
    ));
    assert!(matches!(
        parse_shortcut_str("   \t\n "),
        Err(ShortcutParseError::Empty)
    ));
    assert!(
        matches!(
            parse_shortcut_str("Ctrl+"),
            Err(ShortcutParseError::EmptyToken)
        ),
        "dangling '+' must fail with EmptyToken"
    );
    assert!(
        matches!(
            parse_shortcut_str("+P"),
            Err(ShortcutParseError::EmptyToken)
        ),
        "leading '+' must fail with EmptyToken"
    );
    assert!(
        parse_shortcut_str("Ctrl+P /  / Ctrl+S").is_err(),
        "empty middle branch must fail with Err(ShortcutParseError)"
    );
    let _ = parse_shortcut_str("Ctrl+P / ");
    assert!(
        matches!(
            parse_shortcut_str("Ctrl+K, "),
            Err(ShortcutParseError::EmptyStep)
        ),
        "empty trailing step must fail with EmptyStep"
    );
    assert!(
        matches!(
            parse_shortcut_str("mouse-left:"),
            Err(ShortcutParseError::EmptyActionLabel)
        ),
        "empty action suffix must fail with EmptyActionLabel"
    );
    assert!(
        matches!(
            parse_shortcut_str("Ctrl+\x00P"),
            Err(ShortcutParseError::InvalidToken(_))
        ),
        "control character token must fail with InvalidToken"
    );
    assert!(
        matches!(
            parse_shortcut_str("Ctrl+\x1b"),
            Err(ShortcutParseError::InvalidToken(_))
        ),
        "ESC control character token must fail with InvalidToken"
    );

    let oversized = "Ctrl+".repeat(256) + "P";
    assert!(
        matches!(
            parse_shortcut_str(&oversized),
            Err(ShortcutParseError::TooLong { .. })
        ),
        "oversized input must fail with TooLong without panic"
    );

    // 其他未知或畸形组合绝不 panic
    for weird in ["///", ",,,", "+++", "Ctrl+++Shift", "mouse-unknown:Foo"] {
        let _ = parse_shortcut_str(weird);
    }
}

#[test]
fn q12_command_registry_display_spec_tracks_overrides_and_unbind() {
    let cmd_id = CommandId::new("test.palette.open");
    let mut registry = CommandRegistry::new();
    registry.register(
        CommandMeta::new(cmd_id.clone(), "Open Command Palette", "Navigation")
            .with_default_binding(DefaultBinding::press(
                InputChord::character('p').with_ctrl().with_shift(),
            )),
    );

    let mut overrides = KeymapOverrides::new();

    // 默认绑定
    let default_spec = registry
        .display_spec_for(&cmd_id, &overrides)
        .expect("default binding should produce ShortcutDisplaySpec");
    let default_text = default_spec.plain_text(KeyDisplayDialect::Windows);
    assert!(
        default_text.contains("Ctrl")
            && default_text.contains("Shift")
            && default_text.contains('P'),
        "unexpected default spec text: {default_text}"
    );

    // 覆盖改键为两步连击 + Hold 阶段
    let new_seq = InputSequence::from_chords([
        InputChord::character('k').with_ctrl(),
        InputChord::character('s').with_ctrl(),
    ]);
    overrides.set_binding(cmd_id.clone(), new_seq, TriggerPhase::Hold, None);
    let rebound_spec = registry
        .display_spec_for(&cmd_id, &overrides)
        .expect("overridden binding should produce ShortcutDisplaySpec");
    let rebound_text = rebound_spec.plain_text(KeyDisplayDialect::Windows);
    assert!(
        rebound_text.contains('K') && rebound_text.contains('S'),
        "rebound spec should reflect Ctrl+K, Ctrl+S: {rebound_text}"
    );
    assert_eq!(rebound_spec.phase, Some(TriggerPhase::Hold));

    // 解绑后应返回 None
    overrides.unbind(cmd_id.clone());
    assert!(
        registry.display_spec_for(&cmd_id, &overrides).is_none(),
        "unbound command must return None from display_spec_for"
    );

    // 恢复默认后再次返回默认规格
    overrides.reset_command(&cmd_id);
    let restored = registry
        .display_spec_for(&cmd_id, &overrides)
        .expect("reset command should restore default spec");
    assert_eq!(
        restored.plain_text(KeyDisplayDialect::Windows),
        default_text
    );
}

#[test]
fn q13_compact_symbols_a11y_label_remains_full_readable_english() {
    // 组合：键盘修饰键 + 序列 + 鼠标动作 + Hold 触发阶段
    let seq = InputSequence::from_chords([
        InputChord::character('k').with_ctrl().with_shift(),
        InputChord::new(InputKey::Mouse(MouseButton::Left)),
    ]);
    let spec = ShortcutDisplaySpec::from_sequence(&seq).with_phase(Some(TriggerPhase::Hold));

    let compact_visual = spec.plain_text(KeyDisplayDialect::CompactSymbols);
    let compact_a11y = spec.a11y_label(KeyDisplayDialect::CompactSymbols);

    // 视觉输出为紧凑符号，但无障碍朗读不得直接输出裸符号
    assert!(
        compact_visual.contains('⌃') && compact_visual.contains('⇧'),
        "compact visual should contain compact symbols: {compact_visual}"
    );
    for raw_symbol in ['⌘', '⌃', '⇧', '⌥', '↑', '↓', '←', '→'] {
        assert!(
            !compact_a11y.contains(raw_symbol),
            "a11y_label must not emit raw symbol '{raw_symbol}': {compact_a11y}"
        );
    }

    assert!(
        compact_a11y.contains("Control"),
        "a11y_label should spell out Control: {compact_a11y}"
    );
    assert!(
        compact_a11y.contains("Shift"),
        "a11y_label should spell out Shift: {compact_a11y}"
    );
    assert!(
        compact_a11y.contains("then"),
        "a11y_label should use 'then' for multi-step sequence: {compact_a11y}"
    );
    assert!(
        compact_a11y.contains("Left Mouse Button"),
        "a11y_label should spell out Left Mouse Button: {compact_a11y}"
    );
    assert!(
        compact_a11y.contains("Hold"),
        "a11y_label should include Hold phase: {compact_a11y}"
    );

    // 带动作标签的鼠标拖拽：mouse-left:Drag
    let drag_spec = parse_shortcut_str("mouse-left:Drag").expect("mouse-left:Drag should parse");
    let drag_a11y = drag_spec.a11y_label(KeyDisplayDialect::CompactSymbols);
    assert!(
        drag_a11y.contains("Left Mouse Button") && drag_a11y.contains("Drag"),
        "mouse action a11y_label should contain button & action: {drag_a11y}"
    );
}
