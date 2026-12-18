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
        // 先测量完整宽度（本测试显式验证 Subtle 键帽盒体不压扁与 4 级渐进降级）
        let full_desc = ShortcutHintDesc::from_spec(base_rect, spec.clone())
            .with_dialect(KeyDisplayDialect::Windows)
            .with_size(KbdSize::Sm)
            .with_variant(KbdVariant::Subtle);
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
            .with_variant(KbdVariant::Subtle)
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

#[test]
fn issue_2080_kbd_and_shortcut_hint_dual_path_cjk_zero_overflow_and_geometric_centering() {
    use unbound_input::{KeyCapTokenIr, ShortcutBranchIr, ShortcutDisplaySpec, ShortcutStepIr};
    use unbound_text::TextStyle;
    use unbound_widgets::kbd::{CONTROL_RADIUS, emit_kbd_with_shaper};
    use unbound_widgets::shortcut_hint::emit_shortcut_hint_with_shaper;

    let samples = [
        "Ctrl",
        "Backspace",
        "↑",
        "任意字符",  // lang-ok: CJK wide keycap dual-path contract fixture
        "Ctrl+任意", // lang-ok: mixed ASCII and CJK dual-path contract fixture
    ];

    let assert_cap_and_glyphs = |path_tag: &str, size: KbdSize, label: &str, out: &WidgetOutput| {
        assert!(out.hit.is_none(), "{path_tag}: Kbd must be hit-transparent");
        assert!(!out.focusable, "{path_tag}: Kbd must not be focusable");

        let cap_prim = out
            .primitives
            .iter()
            .filter(|p| p.prim_type() == PrimType::RoundedRect)
            .nth(1)
            .expect("boxed Kbd must emit body RoundedRect");
        let cap_x = cap_prim.local_pos[0];
        let cap_y = cap_prim.local_pos[1];
        let cap_w = cap_prim.size[0];
        let cap_h = cap_prim.size[1];

        // ADR-0101: min_width >= height, corner radius == CONTROL_RADIUS (4.0)
        assert!(
            cap_w >= size.height() - 0.01,
            "{path_tag} {size:?} '{label}': cap_w={cap_w} < height={}",
            size.height()
        );
        assert!(
            (cap_prim.radii()[0] - CONTROL_RADIUS).abs() < 0.01,
            "{path_tag} {size:?} '{label}': corner radius {} != {CONTROL_RADIUS}",
            cap_prim.radii()[0]
        );

        let mut min_x = f32::INFINITY;
        let mut min_y = f32::INFINITY;
        let mut max_x = f32::NEG_INFINITY;
        let mut max_y = f32::NEG_INFINITY;
        for p in out
            .primitives
            .iter()
            .filter(|p| matches!(p.prim_type(), PrimType::Glyph | PrimType::GlyphColor))
        {
            min_x = min_x.min(p.local_pos[0]);
            min_y = min_y.min(p.local_pos[1]);
            max_x = max_x.max(p.local_pos[0] + p.size[0]);
            max_y = max_y.max(p.local_pos[1] + p.size[1]);
        }
        assert!(
            min_x.is_finite(),
            "{path_tag} {size:?} '{label}': must emit glyphs"
        );
        let ink_w = max_x - min_x;
        let pad_x = size.padding_x();
        assert!(
            cap_w >= ink_w + pad_x * 2.0 - 0.5,
            "{path_tag} {size:?} '{label}': cap_w={cap_w} < ink_w={ink_w} + 2*pad={}",
            pad_x * 2.0
        );
        assert!(
            min_x >= cap_x + pad_x - 0.6 && max_x <= cap_x + cap_w - pad_x + 0.6,
            "{path_tag} {size:?} '{label}': glyph X [{min_x}, {max_x}] overflowed padded cap [{}, {}]",
            cap_x + pad_x,
            cap_x + cap_w - pad_x
        );
        assert!(
            min_y >= cap_y - 0.6 && max_y <= cap_y + cap_h + 0.6,
            "{path_tag} {size:?} '{label}': glyph Y [{min_y}, {max_y}] overflowed cap [{cap_y}, {}]",
            cap_y + cap_h
        );

        let glyph_cx = (min_x + max_x) * 0.5;
        let glyph_cy = (min_y + max_y) * 0.5;
        let cap_cx = cap_x + cap_w * 0.5;
        let cap_cy = cap_y + cap_h * 0.5;
        assert!(
            (glyph_cx - cap_cx).abs() <= 0.6,
            "{path_tag} {size:?} '{label}': glyph_cx={glyph_cx} != cap_cx={cap_cx}"
        );
        assert!(
            (glyph_cy - cap_cy).abs() <= 0.6,
            "{path_tag} {size:?} '{label}': glyph_cy={glyph_cy} != cap_cy={cap_cy}"
        );
    };

    // 1. TextCtx 路径：单键帽 + 组合快捷键
    with_text_ctx(|ctx| {
        for size in [KbdSize::Xs, KbdSize::Sm, KbdSize::Md] {
            for label in samples {
                let content = KbdContent::Text(label.to_owned());
                let w = content.measure_width(size, Some(ctx));
                let desc = KbdDesc::new(Rect::new(16.0, 12.0, w, size.height()), label)
                    .with_size(size)
                    .with_content(content);
                let out = emit_kbd_with_text_ctx(2080, &desc, ControlState::default(), Some(ctx));
                assert_cap_and_glyphs("TextCtx", size, label, &out);
            }
        }

        let spec = ShortcutDisplaySpec {
            branches: vec![
                ShortcutBranchIr {
                    steps: vec![ShortcutStepIr {
                        tokens: vec![
                            KeyCapTokenIr::Keyboard("Ctrl".to_owned()),
                            KeyCapTokenIr::Keyboard("任意字符".to_owned()), // lang-ok: CJK wide shortcut contract fixture
                        ],
                    }],
                },
                ShortcutBranchIr {
                    steps: vec![ShortcutStepIr {
                        tokens: vec![KeyCapTokenIr::Keyboard("↑".to_owned())],
                    }],
                },
            ],
            phase: Some(TriggerPhase::Hold),
        };
        let hint_desc = ShortcutHintDesc::from_spec(
            Rect::new(12.0, 18.0, 420.0, KbdSize::Xs.height()),
            spec.clone(),
        )
        .with_dialect(KeyDisplayDialect::Windows)
        .with_size(KbdSize::Xs);

        let hint_layout = hint_desc.compute_layout(Some(ctx));
        assert_eq!(hint_layout.caps.len(), 3);
        for pair in hint_layout.caps.windows(2) {
            assert!(
                pair[0].rect.max().x < pair[1].rect.origin.x,
                "TextCtx ShortcutHint caps must not overlap"
            );
        }
        let hint_out = emit_shortcut_hint(2081, &hint_desc, ControlState::default(), Some(ctx));
        assert!(hint_out.hit.is_none() && !hint_out.focusable);
        let row_cy = 18.0 + KbdSize::Xs.height() * 0.5;
        let glyph_prims: Vec<_> = hint_out
            .primitives
            .iter()
            .filter(|p| matches!(p.prim_type(), PrimType::Glyph | PrimType::GlyphColor))
            .collect();
        assert!(!glyph_prims.is_empty());
        // 验证每个键帽内的字形组整体垂直与水平居中。
        for cap in &hint_layout.caps {
            let cap_glyphs: Vec<_> = glyph_prims
                .iter()
                .filter(|g| {
                    g.local_pos[0] >= cap.rect.origin.x - 1.0
                        && g.local_pos[0] + g.size[0] <= cap.rect.max().x + 1.0
                })
                .collect();
            assert!(!cap_glyphs.is_empty(), "cap '{}' must have glyphs", cap.key);
            let min_y = cap_glyphs
                .iter()
                .map(|g| g.local_pos[1])
                .fold(f32::INFINITY, f32::min);
            let max_y = cap_glyphs
                .iter()
                .map(|g| g.local_pos[1] + g.size[1])
                .fold(f32::NEG_INFINITY, f32::max);
            let cy = (min_y + max_y) * 0.5;
            assert!(
                (cy - row_cy).abs() <= 0.6,
                "TextCtx cap '{}' glyph_cy={cy} drifted from row_cy={row_cy}",
                cap.key
            );
        }
    });

    // 2. Shaper 路径（使用真实 TextEngine + GlyphCache 模拟 TextSystem::shape_line）
    let mut engine = TextEngine::new();
    let mut cache = GlyphCache::new();
    let mut real_shaper = |text: &str, origin: Vec2, font_size: f32| {
        let style = TextStyle::sized(font_size);
        let shaped = engine.shape(text, &style);
        cache.quads_for(&mut engine, &shaped, origin, 500, false)
    };

    for size in [KbdSize::Xs, KbdSize::Sm, KbdSize::Md] {
        for label in samples {
            let desc = KbdDesc::sized_at(Vec2::new(16.0, 12.0), label, size);
            let out = emit_kbd_with_shaper(2082, &desc, ControlState::default(), &mut real_shaper);
            assert_cap_and_glyphs("Shaper", size, label, &out);
        }
    }

    let spec = ShortcutDisplaySpec {
        branches: vec![
            ShortcutBranchIr {
                steps: vec![ShortcutStepIr {
                    tokens: vec![
                        KeyCapTokenIr::Keyboard("Ctrl".to_owned()),
                        KeyCapTokenIr::Keyboard("任意字符".to_owned()), // lang-ok: CJK wide shaper contract fixture
                    ],
                }],
            },
            ShortcutBranchIr {
                steps: vec![ShortcutStepIr {
                    tokens: vec![KeyCapTokenIr::Keyboard("↑".to_owned())],
                }],
            },
        ],
        phase: Some(TriggerPhase::Hold),
    };
    let hint_desc =
        ShortcutHintDesc::from_spec(Rect::new(12.0, 18.0, 420.0, KbdSize::Xs.height()), spec)
            .with_dialect(KeyDisplayDialect::Windows)
            .with_size(KbdSize::Xs);
    let hint_layout = hint_desc.compute_layout_with_shaper(&mut real_shaper);
    assert_eq!(hint_layout.caps.len(), 3);
    for pair in hint_layout.caps.windows(2) {
        assert!(
            pair[0].rect.max().x < pair[1].rect.origin.x,
            "Shaper ShortcutHint caps must not overlap"
        );
    }
    let hint_out =
        emit_shortcut_hint_with_shaper(2083, &hint_desc, ControlState::default(), &mut real_shaper);
    assert!(hint_out.hit.is_none() && !hint_out.focusable);
    let row_cy = 18.0 + KbdSize::Xs.height() * 0.5;
    let glyph_prims: Vec<_> = hint_out
        .primitives
        .iter()
        .filter(|p| matches!(p.prim_type(), PrimType::Glyph | PrimType::GlyphColor))
        .collect();
    assert!(!glyph_prims.is_empty());
    for cap in &hint_layout.caps {
        let cap_glyphs: Vec<_> = glyph_prims
            .iter()
            .filter(|g| {
                g.local_pos[0] >= cap.rect.origin.x - 1.0
                    && g.local_pos[0] + g.size[0] <= cap.rect.max().x + 1.0
            })
            .collect();
        assert!(
            !cap_glyphs.is_empty(),
            "Shaper cap '{}' must have glyphs",
            cap.key
        );
        let min_y = cap_glyphs
            .iter()
            .map(|g| g.local_pos[1])
            .fold(f32::INFINITY, f32::min);
        let max_y = cap_glyphs
            .iter()
            .map(|g| g.local_pos[1] + g.size[1])
            .fold(f32::NEG_INFINITY, f32::max);
        let cy = (min_y + max_y) * 0.5;
        assert!(
            (cy - row_cy).abs() <= 0.6,
            "Shaper cap '{}' glyph_cy={cy} drifted from row_cy={row_cy}",
            cap.key
        );
    }
}

#[test]
fn issue_2266_shortcut_hint_defaults_to_plain_while_kbd_stays_subtle_and_plain_focus_upgrades_foreground()
 {
    use unbound_theme::Token;
    use unbound_widgets::PointerPhase;

    // 1. 底层原子键帽原语维持 Subtle 默认，ShortcutHint 默认切换为 Plain。
    assert_eq!(KbdVariant::default(), KbdVariant::Subtle);
    let default_kbd = KbdDesc::new(Rect::new(0.0, 0.0, 28.0, KbdSize::Sm.height()), "K");
    assert_eq!(default_kbd.variant, KbdVariant::Subtle);

    let spec = parse_shortcut_str("Ctrl+Shift+P").expect("shortcut should parse");
    let default_hint = ShortcutHintDesc::from_spec(
        Rect::new(12.0, 8.0, 240.0, KbdSize::Xs.height()),
        spec.clone(),
    )
    .with_dialect(KeyDisplayDialect::Windows)
    .with_size(KbdSize::Xs);
    assert_eq!(default_hint.variant, KbdVariant::Plain);
    let parsed_hint =
        ShortcutHintDesc::parse(Rect::new(12.0, 8.0, 240.0, KbdSize::Xs.height()), "Ctrl+,")
            .expect("Ctrl+, should parse");
    assert_eq!(parsed_hint.variant, KbdVariant::Plain);

    with_text_ctx(|ctx| {
        // 2. Plain 单键帽在 24 态下图元数恒定，且 `!disabled && focused` 升级前景至 TEXT_PRIMARY。
        let plain_kbd = KbdDesc::sized_at(Vec2::new(12.0, 8.0), "Ctrl", KbdSize::Xs)
            .with_variant(KbdVariant::Plain);
        let idle_kbd_out =
            emit_kbd_with_text_ctx(2266, &plain_kbd, ControlState::default(), Some(ctx));
        let expected_kbd_count = idle_kbd_out.primitives.len();
        assert!(expected_kbd_count > 0);

        let idle_hint_out =
            emit_shortcut_hint(2267, &default_hint, ControlState::default(), Some(ctx));
        let expected_hint_count = idle_hint_out.primitives.len();
        assert!(expected_hint_count > 0);
        assert!(
            !idle_hint_out
                .primitives
                .iter()
                .any(|p| p.prim_type() == PrimType::RoundedRect),
            "default Plain ShortcutHint must emit zero RoundedRect keycap boxes"
        );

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
                        let expected_fg = if disabled {
                            u32::from(Token::TEXT_DISABLED.raw())
                        } else if focused {
                            u32::from(Token::TEXT_PRIMARY.raw())
                        } else {
                            u32::from(Token::TEXT_SECONDARY.raw())
                        };

                        let kbd_out = emit_kbd_with_text_ctx(2266, &plain_kbd, st, Some(ctx));
                        assert_eq!(
                            kbd_out.primitives.len(),
                            expected_kbd_count,
                            "Plain Kbd primitive count must stay constant in state {st:?}"
                        );
                        assert!(
                            !kbd_out
                                .primitives
                                .iter()
                                .any(|p| p.prim_type() == PrimType::RoundedRect),
                            "Plain Kbd must emit zero RoundedRect in state {st:?}"
                        );
                        for prim in kbd_out
                            .primitives
                            .iter()
                            .filter(|p| p.prim_type() == PrimType::Glyph)
                        {
                            assert_eq!(
                                prim.fill_token_or_uv, expected_fg,
                                "Plain Kbd glyph color mismatch in state {st:?}"
                            );
                        }

                        let hint_out = emit_shortcut_hint(2267, &default_hint, st, Some(ctx));
                        assert_eq!(
                            hint_out.primitives.len(),
                            expected_hint_count,
                            "default Plain ShortcutHint primitive count must stay constant in state {st:?}"
                        );
                        assert!(
                            !hint_out
                                .primitives
                                .iter()
                                .any(|p| p.prim_type() == PrimType::RoundedRect),
                            "default Plain ShortcutHint must stay box-free in state {st:?}"
                        );
                        for prim in hint_out
                            .primitives
                            .iter()
                            .filter(|p| p.prim_type() == PrimType::Glyph)
                        {
                            assert_eq!(
                                prim.fill_token_or_uv, expected_fg,
                                "default Plain ShortcutHint glyph color mismatch in state {st:?}"
                            );
                        }
                    }
                }
            }
        }
    });
}

#[test]
fn issue_2266_multi_row_menu_aligns_shortcut_column_left_and_isolates_narrow_hide() {
    use unbound_theme::Token;
    use unbound_widgets::PointerPhase;
    use unbound_widgets::menu::{
        MENU_LABEL_SHORTCUT_GAP, MENU_MIN_LABEL_WIDTH, MenuDesc, MenuItem, MenuState,
        arbitrate_row_shortcut_aligned, emit_menu_with_text_ctx, measure_shortcut_column_width,
    };

    let short_spec = parse_shortcut_str("Ctrl+,").expect("Ctrl+, should parse");
    let mid_spec = parse_shortcut_str("F2").expect("F2 should parse");
    let long_spec = parse_shortcut_str("Ctrl+Shift+P").expect("Ctrl+Shift+P should parse");

    with_text_ctx(|ctx| {
        let col_w = measure_shortcut_column_width(
            [&short_spec, &mid_spec, &long_spec],
            KeyDisplayDialect::Windows,
            KbdSize::Xs,
            KbdVariant::Plain,
            Some(ctx),
        );
        assert!(col_w > 0.0);

        let content_left = 18.0;
        let content_right = 280.0;
        let arbs: Vec<_> = [
            (&short_spec, 56.0_f32, 0.0_f32),
            (&mid_spec, 44.0_f32, 32.0_f32),
            (&long_spec, 118.0_f32, 64.0_f32),
        ]
        .into_iter()
        .map(|(spec, label_w, row_y)| {
            arbitrate_row_shortcut_aligned(
                content_left,
                content_right,
                row_y,
                32.0,
                label_w,
                Some(spec),
                KeyDisplayDialect::Windows,
                KbdSize::Xs,
                KbdVariant::Plain,
                10,
                Some(col_w),
                Some(ctx),
            )
        })
        .collect();

        let hints: Vec<_> = arbs
            .iter()
            .map(|a| a.shortcut_hint.as_ref().expect("wide row hint visible"))
            .collect();
        let expected_x = hints[0].rect.origin.x;
        for (arb, hint) in arbs.iter().zip(hints.iter()) {
            assert_eq!(
                hint.rect.origin.x, expected_x,
                "all rows in the same menu must share identical shortcut column origin.x"
            );
            assert!(
                content_left + arb.label_max_width + MENU_LABEL_SHORTCUT_GAP
                    <= hint.rect.origin.x + 0.01,
                "label must never overlap aligned shortcut column"
            );
            assert!(
                hint.rect.max().x <= content_right + 0.01,
                "shortcut hint must never overflow content_right"
            );
        }

        // 极窄容器：超长多步快捷键触发单行隐藏并回收全宽，同列短快捷键保持对齐起点不受影响。
        let chord_spec = parse_shortcut_str("Ctrl+K, Ctrl+S").expect("Ctrl+K, Ctrl+S should parse");
        let mid_compact_w = ShortcutHintDesc::from_spec(Rect::ZERO, mid_spec.clone())
            .with_dialect(KeyDisplayDialect::CompactSymbols)
            .with_size(KbdSize::Xs)
            .with_variant(KbdVariant::Plain)
            .compute_layout(Some(ctx))
            .bounds
            .width();
        let chord_compact_w = ShortcutHintDesc::from_spec(Rect::ZERO, chord_spec.clone())
            .with_dialect(KeyDisplayDialect::CompactSymbols)
            .with_size(KbdSize::Xs)
            .with_variant(KbdVariant::Plain)
            .compute_layout(Some(ctx))
            .bounds
            .width();
        assert!(chord_compact_w > mid_compact_w + 4.0);
        let slot_cap = (mid_compact_w + chord_compact_w) * 0.5;
        let narrow_col_w = measure_shortcut_column_width(
            [&mid_spec, &chord_spec],
            KeyDisplayDialect::Windows,
            KbdSize::Xs,
            KbdVariant::Plain,
            Some(ctx),
        );
        let narrow_right = content_left + MENU_MIN_LABEL_WIDTH + MENU_LABEL_SHORTCUT_GAP + slot_cap;
        let narrow_mid = arbitrate_row_shortcut_aligned(
            content_left,
            narrow_right,
            0.0,
            32.0,
            44.0,
            Some(&mid_spec),
            KeyDisplayDialect::Windows,
            KbdSize::Xs,
            KbdVariant::Plain,
            10,
            Some(narrow_col_w),
            Some(ctx),
        );
        let narrow_long = arbitrate_row_shortcut_aligned(
            content_left,
            narrow_right,
            32.0,
            32.0,
            118.0,
            Some(&chord_spec),
            KeyDisplayDialect::Windows,
            KbdSize::Xs,
            KbdVariant::Plain,
            10,
            Some(narrow_col_w),
            Some(ctx),
        );
        assert!(
            narrow_long.shortcut_hint.is_none(),
            "long shortcut must hide in ultra-narrow clamped slot"
        );
        assert!(
            (narrow_long.label_max_width - (narrow_right - content_left)).abs() < 0.01,
            "hidden row must reclaim full content span for label"
        );
        let narrow_mid_hint = narrow_mid
            .shortcut_hint
            .expect("short F2 hint should remain visible in narrow slot");
        assert!(
            (narrow_mid_hint.rect.origin.x - (narrow_right - slot_cap)).abs() < 0.01,
            "remaining visible row must stay anchored at clamped col_x"
        );
        assert!(narrow_mid_hint.rect.max().x <= narrow_right + 0.01);

        // 端到端 Menu 发射验证：不同长度快捷键（Ctrl+, vs Ctrl+Shift+P）左侧首字形严格对齐。
        let items = vec![
            MenuItem::action("Settings").with_shortcut("Ctrl+,"),
            MenuItem::action("Command Palette").with_shortcut("Ctrl+Shift+P"),
        ];
        let desc = MenuDesc::context_menu(Rect::new(0.0, 0.0, 280.0, 96.0), items);
        let state = MenuState::new();
        let phases = vec![PointerPhase::Idle; 2];
        let (out, _) = emit_menu_with_text_ctx(
            2268,
            2269,
            &desc,
            &state,
            ControlState::default(),
            &phases,
            14.0,
            ctx,
        );
        let sec_token = u32::from(Token::TEXT_SECONDARY.raw());
        let row0_rect = desc.item_rect(0);
        let row1_rect = desc.item_rect(1);
        let row0_sc_x = out
            .primitives
            .iter()
            .filter(|p| {
                p.prim_type() == PrimType::Glyph
                    && p.fill_token_or_uv == sec_token
                    && p.local_pos[1] >= row0_rect.origin.y
                    && p.local_pos[1] < row0_rect.max().y
            })
            .map(|p| p.local_pos[0])
            .fold(f32::INFINITY, f32::min);
        let row1_sc_x = out
            .primitives
            .iter()
            .filter(|p| {
                p.prim_type() == PrimType::Glyph
                    && p.fill_token_or_uv == sec_token
                    && p.local_pos[1] >= row1_rect.origin.y
                    && p.local_pos[1] < row1_rect.max().y
            })
            .map(|p| p.local_pos[0])
            .fold(f32::INFINITY, f32::min);
        assert!(row0_sc_x.is_finite() && row1_sc_x.is_finite());
        assert!(
            (row0_sc_x - row1_sc_x).abs() <= 0.6,
            "Menu shortcut rows must left-align: row0={row0_sc_x}, row1={row1_sc_x}"
        );
    });
}
