//! ADR-0064 原子键帽 `Kbd`、渐进降级 `ShortcutHint` 与 `ShortcutKeyVisual` 契约测试。

use std::collections::HashSet;

use unbound_gpu::data::{GpuPrimitiveInstance, PrimFlags, PrimType};
use unbound_input::{
    KeyDisplayDialect, MouseButton, TriggerPhase, WheelDirection, parse_shortcut_str,
};
use unbound_math::{Rect, Vec2};
use unbound_text::{GlyphCache, TextEngine};
use unbound_widgets::kbd::{KbdContent, KbdDesc, KbdSize, KbdVariant, emit_kbd_with_text_ctx};
use unbound_widgets::shortcut_hint::{
    OverflowPolicy, ShortcutHintDegradeLevel, ShortcutHintDesc, emit_shortcut_hint,
};
use unbound_widgets::shortcut_key_visual::{ShortcutKeyVisualDesc, emit_shortcut_key_visual};
use unbound_widgets::{ControlState, TextCtx, WidgetOutput};

fn with_text_ctx<R>(f: impl FnOnce(&mut TextCtx<'_>) -> R) -> R {
    let mut engine = TextEngine::new();
    let mut cache = GlyphCache::new();
    let mut ctx = TextCtx {
        engine: &mut engine,
        cache: &mut cache,
        atlas_clock: 1,
        raster_scale: 1.0,
        caret_blink_visible: true,
    };
    f(&mut ctx)
}

fn primitives_x_bounds(primitives: &[GpuPrimitiveInstance]) -> Option<(f32, f32)> {
    let mut min_x = f32::INFINITY;
    let mut max_x = f32::NEG_INFINITY;
    for prim in primitives {
        let x0 = prim.local_pos[0];
        let x1 = x0 + prim.size[0].max(0.0);
        min_x = min_x.min(x0);
        max_x = max_x.max(x1);
    }
    if min_x.is_finite() && max_x.is_finite() {
        Some((min_x, max_x))
    } else {
        None
    }
}

fn variant_signature(output: &WidgetOutput) -> Vec<(u8, u8, u16)> {
    output
        .primitives
        .iter()
        .map(|p| {
            let flags = PrimFlags((p.prim_type_and_flags >> 16) as u16);
            (
                p.prim_type() as u8,
                flags.sub_element(),
                p.fill_token_or_uv as u16,
            )
        })
        .collect()
}

#[test]
fn q5_q9_kbd_single_char_min_width_and_long_key_expansion() {
    with_text_ctx(|ctx| {
        for (size, expected_h) in [
            (KbdSize::Xs, 18.0_f32),
            (KbdSize::Sm, 20.0_f32),
            (KbdSize::Md, 24.0_f32),
        ] {
            assert!((size.height() - expected_h).abs() < 0.01);

            // 单字符键帽：width >= height
            let single = KbdContent::Text("A".to_owned());
            let single_w = single.measure_width(size, Some(ctx));
            assert!(
                single_w >= size.height() - 0.01,
                "single-char Kbd ({size:?}) width {single_w} must be >= height {}",
                size.height()
            );

            // 长功能键：Backspace 与 PageUp 宽度自然撑开且显著大于单字符，且不截断
            for long_key in ["Backspace", "PageUp"] {
                let content = KbdContent::Text(long_key.to_owned());
                let long_w = content.measure_width(size, Some(ctx));
                assert!(
                    long_w > single_w + 10.0,
                    "long key '{long_key}' ({size:?}) width {long_w} should expand beyond single char {single_w}"
                );

                let desc = KbdDesc::new(Rect::new(10.0, 10.0, long_w, size.height()), long_key)
                    .with_size(size)
                    .with_content(content);

                let out = emit_kbd_with_text_ctx(1, &desc, ControlState::default(), Some(ctx));
                assert!(out.hit.is_none(), "Kbd must be hit-transparent");
                assert!(!out.focusable, "Kbd must not be focusable");

                let (min_x, max_x) =
                    primitives_x_bounds(&out.primitives).expect("Kbd must emit primitives");
                assert!(
                    min_x >= 10.0 - 1.0 && max_x <= 10.0 + long_w + 1.0,
                    "Kbd '{long_key}' glyphs/primitives [{min_x}, {max_x}] must fit inside measured width {long_w}"
                );

                let glyph_count = out
                    .primitives
                    .iter()
                    .filter(|p| p.prim_type() == PrimType::Glyph)
                    .count();
                assert!(
                    glyph_count >= long_key.len().min(4),
                    "Kbd '{long_key}' should emit readable glyph primitives without truncation, got {glyph_count}"
                );
            }
        }
    });
}

#[test]
fn q5_q9_kbd_mouse_and_wheel_micro_primitives_emit_and_stay_passive() {
    let mouse_buttons = [
        MouseButton::Left,
        MouseButton::Right,
        MouseButton::Middle,
        MouseButton::X1,
        MouseButton::X2,
    ];
    let wheel_dirs = [
        WheelDirection::Up,
        WheelDirection::Down,
        WheelDirection::Left,
        WheelDirection::Right,
    ];

    with_text_ctx(|ctx| {
        for button in mouse_buttons {
            let content = KbdContent::Mouse {
                button,
                action_label: Some("Drag".to_owned()),
            };
            let w = content.measure_width(KbdSize::Sm, Some(ctx));
            assert!(
                w >= KbdSize::Sm.height(),
                "mouse Kbd {button:?} width {w} must be >= height"
            );
            let desc = KbdDesc::new(Rect::new(0.0, 0.0, w, KbdSize::Sm.height()), "")
                .with_size(KbdSize::Sm)
                .with_content(content);
            let out = emit_kbd_with_text_ctx(10, &desc, ControlState::default(), Some(ctx));
            assert!(
                !out.primitives.is_empty(),
                "mouse Kbd {button:?} must emit primitives"
            );
            assert!(out.hit.is_none(), "mouse Kbd must have hit.is_none()");
            assert!(!out.focusable, "mouse Kbd must have focusable == false");
        }

        for direction in wheel_dirs {
            let content = KbdContent::Wheel {
                direction,
                action_label: Some("Zoom".to_owned()),
            };
            let w = content.measure_width(KbdSize::Sm, Some(ctx));
            assert!(
                w >= KbdSize::Sm.height(),
                "wheel Kbd {direction:?} width {w} must be >= height"
            );
            let desc = KbdDesc::new(Rect::new(0.0, 0.0, w, KbdSize::Sm.height()), "")
                .with_size(KbdSize::Sm)
                .with_content(content);
            let out = emit_kbd_with_text_ctx(11, &desc, ControlState::default(), Some(ctx));
            assert!(
                !out.primitives.is_empty(),
                "wheel Kbd {direction:?} must emit primitives"
            );
            assert!(out.hit.is_none(), "wheel Kbd must have hit.is_none()");
            assert!(!out.focusable, "wheel Kbd must have focusable == false");
        }
    });
}

#[test]
fn q5_q9_kbd_four_variants_produce_observable_visual_differences() {
    let variants = [
        KbdVariant::Subtle,
        KbdVariant::Outline,
        KbdVariant::Solid,
        KbdVariant::Inverted,
        KbdVariant::Plain,
    ];

    with_text_ctx(|ctx| {
        let mut distinct_signatures = HashSet::new();
        for variant in variants {
            let desc = KbdDesc::sized_at(Vec2::ZERO, "K", KbdSize::Md).with_variant(variant);
            let out = emit_kbd_with_text_ctx(20, &desc, ControlState::default(), Some(ctx));
            assert!(
                !out.primitives.is_empty(),
                "variant {variant:?} must emit primitives"
            );
            let sig = variant_signature(&out);
            assert!(
                distinct_signatures.insert(sig),
                "variant {variant:?} visual signature must differ from other variants"
            );
        }
        assert_eq!(distinct_signatures.len(), 5);
    });
}

#[test]
fn issue_1985_kbd_flat_fluent2_and_plain_shortcut_hint_contract() {
    use unbound_theme::Token;
    use unbound_widgets::PointerPhase;

    // 1. Subtle 与 Outline 移除 OUTLINE_STRONG 3D 唇边，改用 CONTROL_STROKE 细描边与 TEXT_SECONDARY 文本。
    for variant in [KbdVariant::Subtle, KbdVariant::Outline] {
        let (_fill, border, lip, text) = variant.resolve_tokens(false);
        assert_eq!(
            border,
            Token::CONTROL_STROKE,
            "{variant:?} border must be CONTROL_STROKE"
        );
        assert_eq!(lip, Token::NONE, "{variant:?} must remove 3D lip");
        assert_eq!(
            text,
            Token::TEXT_SECONDARY,
            "{variant:?} text must be TEXT_SECONDARY"
        );
        assert_ne!(lip, Token::OUTLINE_STRONG);
        assert_ne!(border, Token::OUTLINE_STRONG);
    }

    // 2. Plain 变体在 ShortcutHint 中渲染纯 TEXT_SECONDARY 弱文本（无键帽外框/底板），
    //    并完整保留 4 级 available_width 渐进降级、英文 A11yNode 与 24 态图元数恒定。
    let spec = parse_shortcut_str("Ctrl+K, Ctrl+S / Ctrl+Shift+P")
        .expect("complex shortcut should parse")
        .with_phase(Some(TriggerPhase::Hold));
    let origin = Vec2::new(16.0, 8.0);
    let base_rect = Rect::new(origin.x, origin.y, 600.0, KbdSize::Xs.height());

    with_text_ctx(|ctx| {
        let full_desc = ShortcutHintDesc::from_spec(base_rect, spec.clone())
            .with_dialect(KeyDisplayDialect::Windows)
            .with_size(KbdSize::Xs)
            .with_variant(KbdVariant::Plain);
        let full_layout = full_desc.compute_layout(Some(ctx));
        assert_eq!(full_layout.level, ShortcutHintDegradeLevel::Full);

        let full_out = emit_shortcut_hint(1985, &full_desc, ControlState::default(), Some(ctx));
        assert!(
            !full_out
                .primitives
                .iter()
                .any(|p| p.prim_type() == PrimType::RoundedRect),
            "Plain ShortcutHint must emit zero RoundedRect keycap backgrounds or borders"
        );
        assert!(
            full_out
                .primitives
                .iter()
                .any(|p| p.prim_type() == PrimType::Glyph
                    && p.fill_token_or_uv == u32::from(Token::TEXT_SECONDARY.raw())),
            "Plain ShortcutHint must emit TEXT_SECONDARY glyphs"
        );
        let a11y_label = full_out
            .a11y
            .as_ref()
            .expect("Plain ShortcutHint must emit A11yNode")
            .label
            .as_str();
        assert!(
            a11y_label.contains("Control")
                && a11y_label.contains("then")
                && a11y_label.contains("Hold")
        );

        // 24 态图元数恒定校验（含启用与禁用态）。
        let expected_count = full_out.primitives.len();
        for phase in [
            PointerPhase::Idle,
            PointerPhase::Hovered,
            PointerPhase::Pressed,
        ] {
            for focused in [false, true] {
                for disabled in [false, true] {
                    for selected in [false, true] {
                        let st = ControlState {
                            phase,
                            focused,
                            focus_visible: focused,
                            disabled,
                            selected,
                        };
                        let st_out = emit_shortcut_hint(1985, &full_desc, st, Some(ctx));
                        assert_eq!(st_out.primitives.len(), expected_count);
                        assert!(
                            !st_out
                                .primitives
                                .iter()
                                .any(|p| p.prim_type() == PrimType::RoundedRect),
                            "Plain ShortcutHint must stay box-free in state {st:?}"
                        );
                    }
                }
            }
        }

        // 连续缩小 available_width，验证 Plain 完整经过 4 级渐进降级。
        let mut observed_levels = Vec::new();
        let mut w = full_layout.bounds.size.x + 12.0;
        while w >= 0.0 {
            let probe = full_desc
                .clone()
                .with_available_width(Some(w))
                .with_overflow_policy(OverflowPolicy::Hide);
            let layout = probe.compute_layout(Some(ctx));
            if observed_levels.last() != Some(&layout.level) {
                observed_levels.push(layout.level);
            }
            w -= 4.0;
        }
        assert_eq!(
            observed_levels,
            vec![
                ShortcutHintDegradeLevel::Full,
                ShortcutHintDegradeLevel::CompactSymbols,
                ShortcutHintDegradeLevel::PrimaryOnly,
                ShortcutHintDegradeLevel::Hidden,
            ],
            "Plain ShortcutHint must step through all four degradation levels"
        );
    });
}

#[test]
fn q4_q8_q10_shortcut_hint_four_stage_degradation_and_no_overflow_or_overlap() {
    // 复杂提示：多组备选 + 多步连击 + TriggerPhase::Hold
    let spec = parse_shortcut_str("Ctrl+K, Ctrl+S / Ctrl+Shift+P")
        .expect("complex shortcut should parse")
        .with_phase(Some(TriggerPhase::Hold));

    let origin = Vec2::new(24.0, 12.0);
    let base_rect = Rect::new(origin.x, origin.y, 600.0, KbdSize::Sm.height());

    with_text_ctx(|ctx| {
        // 先测量完整宽度
        let full_desc = ShortcutHintDesc::from_spec(base_rect, spec.clone())
            .with_dialect(KeyDisplayDialect::Windows)
            .with_size(KbdSize::Sm);
        let full_layout = full_desc.compute_layout(Some(ctx));
        assert_eq!(full_layout.level, ShortcutHintDegradeLevel::Full);
        let full_width = full_layout.bounds.size.x;

        // 连续缩小 available_width，验证严格单调演进 Full -> CompactSymbols -> PrimaryOnly -> Hidden
        let mut observed_levels = Vec::new();
        let mut representative_widths: [Option<f32>; 4] = [None, None, None, None];

        let mut w = full_width + 20.0;
        while w >= 0.0 {
            let probe_desc = ShortcutHintDesc::from_spec(
                Rect::new(origin.x, origin.y, w.max(1.0), KbdSize::Sm.height()),
                spec.clone(),
            )
            .with_dialect(KeyDisplayDialect::Windows)
            .with_size(KbdSize::Sm)
            .with_available_width(Some(w))
            .with_overflow_policy(OverflowPolicy::Hide);

            let layout = probe_desc.compute_layout(Some(ctx));
            if observed_levels.last() != Some(&layout.level) {
                observed_levels.push(layout.level);
            }
            match layout.level {
                ShortcutHintDegradeLevel::Full if representative_widths[0].is_none() => {
                    representative_widths[0] = Some(w);
                }
                ShortcutHintDegradeLevel::CompactSymbols if representative_widths[1].is_none() => {
                    representative_widths[1] = Some(w);
                }
                ShortcutHintDegradeLevel::PrimaryOnly if representative_widths[2].is_none() => {
                    representative_widths[2] = Some(w);
                }
                ShortcutHintDegradeLevel::Hidden if representative_widths[3].is_none() => {
                    representative_widths[3] = Some(w);
                }
                _ => {}
            }

            // 在非 Hidden 状态下，校验几何不超宽、无压扁、无重叠
            if !layout.is_hidden() {
                let out = emit_shortcut_hint(30, &probe_desc, ControlState::default(), Some(ctx));
                assert!(out.hit.is_none(), "ShortcutHint must be hit-transparent");
                assert!(!out.focusable, "ShortcutHint must not be focusable");

                if let Some((min_x, max_x)) = primitives_x_bounds(&out.primitives) {
                    assert!(
                        min_x >= origin.x - 1.0,
                        "primitives left edge {min_x} must not precede origin {}",
                        origin.x
                    );
                    assert!(
                        max_x <= origin.x + w + 1.0,
                        "primitives right edge {max_x} overflowed available_width {w} at level {:?}",
                        layout.level
                    );
                }

                // 独立校验每个键帽未被压扁且两两水平不重叠
                for cap in &layout.caps {
                    assert!(
                        cap.rect.size.x >= cap.size.height() - 0.01,
                        "keycap '{}' squished: width={} < height={}",
                        cap.key,
                        cap.rect.size.x,
                        cap.size.height()
                    );
                }
                for pair in layout.caps.windows(2) {
                    let left = &pair[0].rect;
                    let right = &pair[1].rect;
                    let left_end = left.origin.x + left.size.x;
                    assert!(
                        left_end <= right.origin.x + 0.01,
                        "adjacent keycaps '{}' (end={left_end}) and '{}' (start={}) overlap at level {:?}",
                        pair[0].key,
                        pair[1].key,
                        right.origin.x,
                        layout.level
                    );
                }
            }

            w -= 4.0;
        }

        assert_eq!(
            observed_levels,
            vec![
                ShortcutHintDegradeLevel::Full,
                ShortcutHintDegradeLevel::CompactSymbols,
                ShortcutHintDegradeLevel::PrimaryOnly,
                ShortcutHintDegradeLevel::Hidden,
            ],
            "degradation ladder must progress strictly Full -> CompactSymbols -> PrimaryOnly -> Hidden"
        );

        // 验证 4 个代表性宽度均已命中
        for (idx, rw) in representative_widths.iter().enumerate() {
            assert!(
                rw.is_some(),
                "representative width for stage {idx} must be discovered"
            );
        }

        // 验证极窄时 OverflowPolicy::Hide vs OverflowPolicy::Visible 与 A11yNode 完整性
        let narrow = 8.0_f32;
        let hide_desc = ShortcutHintDesc::from_spec(
            Rect::new(origin.x, origin.y, narrow, KbdSize::Sm.height()),
            spec.clone(),
        )
        .with_dialect(KeyDisplayDialect::Windows)
        .with_size(KbdSize::Sm)
        .with_available_width(Some(narrow))
        .with_overflow_policy(OverflowPolicy::Hide);
        let hide_out = emit_shortcut_hint(31, &hide_desc, ControlState::default(), Some(ctx));
        assert!(
            hide_out.primitives.is_empty(),
            "OverflowPolicy::Hide at ultra-narrow width must emit 0 primitives"
        );
        assert!(hide_out.hit.is_none());
        assert!(!hide_out.focusable);

        let visible_desc = hide_desc
            .clone()
            .with_overflow_policy(OverflowPolicy::Visible);
        let visible_out = emit_shortcut_hint(32, &visible_desc, ControlState::default(), Some(ctx));
        assert!(
            !visible_out.primitives.is_empty(),
            "OverflowPolicy::Visible at ultra-narrow width must still emit primitives"
        );
        assert!(visible_out.hit.is_none());
        assert!(!visible_out.focusable);

        let a11y_label = visible_out
            .a11y
            .as_ref()
            .expect("ShortcutHint should provide A11yNode")
            .label
            .clone();
        assert!(
            a11y_label.contains("Control")
                && a11y_label.contains("then")
                && a11y_label.contains("Hold"),
            "A11yNode label must be complete readable English: {a11y_label}"
        );
        for raw_symbol in ['⌘', '⌃', '⇧', '⌥', '↑'] {
            assert!(
                !a11y_label.contains(raw_symbol),
                "A11yNode label must not contain raw symbol '{raw_symbol}': {a11y_label}"
            );
        }
    });
}

#[test]
fn q1_shortcut_key_visual_new_with_dialect_normalizes_key_names() {
    let rect = Rect::new(0.0, 0.0, 260.0, 48.0);
    let raw_keys = vec!["Meta".to_owned(), "Shift".to_owned(), "ArrowUp".to_owned()];

    let win =
        ShortcutKeyVisualDesc::new_with_dialect(rect, raw_keys.clone(), KeyDisplayDialect::Windows);
    let linux =
        ShortcutKeyVisualDesc::new_with_dialect(rect, raw_keys.clone(), KeyDisplayDialect::Linux);
    let mac = ShortcutKeyVisualDesc::new_with_dialect(rect, raw_keys, KeyDisplayDialect::MacOs);

    assert_eq!(win.keys, vec!["Win", "Shift", "Up"]);
    assert_eq!(linux.keys, vec!["Super", "Shift", "Up"]);
    assert!(
        !mac.keys.iter().any(|k| k == "Meta" || k == "Win"),
        "MacOs keys must not contain Meta or Win: {:?}",
        mac.keys
    );

    let out = emit_shortcut_key_visual(40, &win, ControlState::default());
    assert!(
        !out.primitives.is_empty(),
        "ShortcutKeyVisual must emit visual primitives"
    );
}

#[test]
fn issue_694_shortcut_hint_rebases_glyph_payload_indices_across_caps() {
    use unbound_gpu::data::PrimType;

    let spec = parse_shortcut_str("Ctrl+Alt+L").expect("Ctrl+Alt+L should parse");
    let desc = ShortcutHintDesc::from_spec(Rect::new(0.0, 0.0, 240.0, KbdSize::Xs.height()), spec)
        .with_dialect(KeyDisplayDialect::Windows)
        .with_size(KbdSize::Xs);

    with_text_ctx(|ctx| {
        let out = emit_shortcut_hint(694, &desc, ControlState::default(), Some(ctx));
        let glyph_indices: Vec<u32> = out
            .primitives
            .iter()
            .filter(|p| matches!(p.prim_type(), PrimType::Glyph | PrimType::GlyphColor))
            .map(|p| p.extra_payload_idx)
            .collect();
        assert!(
            glyph_indices.len() >= 8,
            "Ctrl+Alt+L should emit at least 8 glyph primitives, got {}",
            glyph_indices.len()
        );
        let unique: HashSet<u32> = glyph_indices.iter().copied().collect();
        assert_eq!(
            unique.len(),
            glyph_indices.len(),
            "every glyph in ShortcutHint must point to a distinct payload index, got {glyph_indices:?}"
        );
        for &idx in &glyph_indices {
            assert!(
                (idx as usize) < out.payloads.len(),
                "payload index {idx} out of bounds (len={})",
                out.payloads.len()
            );
        }
    });
}

#[test]
fn issue_694_menu_shortcut_hint_rebases_glyph_payload_indices_after_labels() {
    use unbound_gpu::data::PrimType;
    use unbound_widgets::PointerPhase;
    use unbound_widgets::menu::{MenuDesc, MenuItem, MenuState, emit_menu_with_text_ctx};

    let items = vec![
        MenuItem::action("Hide to Tray"),
        MenuItem::action("Privacy Mask").with_shortcut("Ctrl+Alt+L"),
        MenuItem::action("Quit").with_shortcut("Ctrl+Q"),
    ];
    let desc = MenuDesc::context_menu(Rect::new(0.0, 0.0, 260.0, 120.0), items);
    let state = MenuState::new();
    let phases = vec![PointerPhase::Idle; 3];

    with_text_ctx(|ctx| {
        let (out, _) = emit_menu_with_text_ctx(
            6940,
            6941,
            &desc,
            &state,
            ControlState::default(),
            &phases,
            14.0,
            ctx,
        );
        let glyph_indices: Vec<u32> = out
            .primitives
            .iter()
            .filter(|p| matches!(p.prim_type(), PrimType::Glyph | PrimType::GlyphColor))
            .map(|p| p.extra_payload_idx)
            .collect();
        assert!(
            glyph_indices.len() > 20,
            "menu with labels and shortcuts must emit >20 glyph primitives, got {}",
            glyph_indices.len()
        );
        let unique: HashSet<u32> = glyph_indices.iter().copied().collect();
        assert_eq!(
            unique.len(),
            glyph_indices.len(),
            "menu shortcut glyphs must not alias earlier label payload indices: {glyph_indices:?}"
        );
        for &idx in &glyph_indices {
            assert!(
                (idx as usize) < out.payloads.len(),
                "payload index {idx} out of bounds (len={})",
                out.payloads.len()
            );
        }
    });
}
