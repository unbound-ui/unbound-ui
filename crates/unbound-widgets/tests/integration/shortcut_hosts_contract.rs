//! ADR-0064 宿主集成（#550 / #551 / #552 / #553）独立黑盒/灰盒契约测试。

use unbound_gpu::data::{GpuPrimitiveInstance, PrimType};
use unbound_input::{
    CommandId, CommandMeta, CommandRegistry, DefaultBinding, InputChord, InputSequence,
    KeyDisplayDialect, KeymapOverrides, MouseButton, TriggerPhase, WheelDirection,
    parse_shortcut_str,
};
use unbound_math::Rect;
use unbound_platform::tray::menu::format_shortcut_hint_for_dialect;
use unbound_text::{GlyphCache, TextEngine};
use unbound_widgets::button::ButtonDesc;
use unbound_widgets::canvas_toolbar::{CanvasTool, CanvasToolbarDesc};
use unbound_widgets::command_palette::{
    CommandPaletteDesc, CommandPaletteState, CommandPaletteTokens, emit_command_row_with_text_ctx,
    emit_command_row_with_text_ctx_aligned,
};
use unbound_widgets::hotkey_input::{HotkeyInputDesc, emit_hotkey_input_with_text_ctx};
use unbound_widgets::list_box::{
    LIST_BOX_ROW_HEIGHT, ListBoxDesc, ListBoxItem, emit_list_box_with_text_ctx,
};
use unbound_widgets::menu::{
    MENU_LABEL_SHORTCUT_GAP, MENU_MIN_LABEL_WIDTH, MenuDesc, MenuItem, MenuState,
    arbitrate_row_shortcut, emit_menu_with_text_ctx,
};
use unbound_widgets::navigation_view::NavigationViewItem;
use unbound_widgets::search_box::{
    SearchBoxDesc, SearchBoxState, SearchBoxVisual, emit_search_box_with_shaper,
};
use unbound_widgets::shortcut_bar::{
    ShortcutBarDesc, ShortcutBarStage, ShortcutBarState, ShortcutEntry, ShortcutItemMode,
    emit_shortcut_bar_with_state,
};
use unbound_widgets::shortcut_manager::{
    ConflictResolution, ShortcutCommitOutcome, ShortcutManagerDesc, ShortcutManagerState,
    emit_shortcut_manager,
};
use unbound_widgets::split_menu_flyout_item::{
    SplitMenuFlyoutItemDesc, emit_split_menu_flyout_item_with_shaper,
};
use unbound_widgets::toolbar::ToolbarItem;
use unbound_widgets::tooltip::{TOOLTIP_MAX_WIDTH, TooltipDesc, emit_tooltip};
use unbound_widgets::tree_view::{
    TREE_FONT_SIZE, TREE_ROW, TreeRowIcon, TreeRowOptions, TreeViewDesc, TreeViewRow,
    TreeViewTokens, emit_tree_row_with_options_and_text_ctx, tree_row_label_max_width_with_options,
    tree_row_label_x,
};
use unbound_widgets::{
    AlignX, AlignY, ControlState, TextCtx, WidgetInputEvent,
    kbd::{KbdSize, KbdVariant},
};
use unbound_world::virtualize::TreeRow;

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

/// 从图元列表中提取快捷键键帽的独立包围盒（去重同一键帽的底边阴影/高亮双层 RoundedRect）。
fn keycap_rects(primitives: &[GpuPrimitiveInstance], row_width: f32) -> Vec<Rect> {
    let mut rects: Vec<Rect> = Vec::new();
    for p in primitives {
        if p.prim_type() == PrimType::RoundedRect
            && p.size[1] >= 16.0
            && p.size[1] <= 26.0
            && p.size[0] >= 16.0
            && p.size[0] < row_width * 0.75
        {
            let cand = Rect::new(p.local_pos[0], p.local_pos[1], p.size[0], p.size[1]);
            // 同一键帽可能发射顶面与底唇两层 RoundedRect（x/w 相同、y 差 ~1px），予以合并去重。
            let is_duplicate = rects.iter().any(|existing| {
                (existing.origin.x - cand.origin.x).abs() < 0.5
                    && (existing.size.x - cand.size.x).abs() < 0.5
                    && (existing.origin.y - cand.origin.y).abs() <= 2.5
            });
            if !is_duplicate {
                rects.push(cand);
            }
        }
    }
    rects
}

/// 断言所有图元均不越出容器边界（允许 1.5px 子像素容差，外框 Stroke 允许 3.0px 焦点环外扩）。
fn assert_primitives_within_rect(primitives: &[GpuPrimitiveInstance], bounds: Rect, context: &str) {
    for (idx, p) in primitives.iter().enumerate() {
        let eps = if p.prim_type() == PrimType::Stroke {
            3.0
        } else {
            1.5
        };
        let x0 = p.local_pos[0];
        let y0 = p.local_pos[1];
        let x1 = x0 + p.size[0].max(0.0);
        let y1 = y0 + p.size[1].max(0.0);
        assert!(
            x0 >= bounds.origin.x - eps
                && x1 <= bounds.origin.x + bounds.size.x + eps
                && y0 >= bounds.origin.y - eps
                && y1 <= bounds.origin.y + bounds.size.y + eps,
            "{context}: primitive #{idx} ({:?}) [{x0:.2}..{x1:.2}, {y0:.2}..{y1:.2}] exceeds bounds [{:.2}..{:.2}, {:.2}..{:.2}]",
            p.prim_type(),
            bounds.origin.x,
            bounds.origin.x + bounds.size.x,
            bounds.origin.y,
            bounds.origin.y + bounds.size.y
        );
    }
}

/// 断言外侧字形（主文案等）与键帽矩形零水平重叠，且同行键帽之间零水平重叠。
fn assert_glyphs_disjoint_from_keycaps(
    primitives: &[GpuPrimitiveInstance],
    row_width: f32,
    context: &str,
) {
    let caps = keycap_rects(primitives, row_width);
    if caps.is_empty() {
        return;
    }

    // 检查同一行上的键帽之间不相互重叠。
    for i in 0..caps.len() {
        for j in (i + 1)..caps.len() {
            let a = caps[i];
            let b = caps[j];
            let same_row = (a.origin.y - b.origin.y).abs() < 6.0;
            if same_row {
                let h_overlap = a.origin.x < b.origin.x + b.size.x - 0.5
                    && b.origin.x < a.origin.x + a.size.x - 0.5;
                assert!(
                    !h_overlap,
                    "{context}: keycaps overlap horizontally: {a:?} vs {b:?}"
                );
            }
        }
    }

    // 检查每个 Glyph 要么完整落在某个键帽内，要么与所有键帽水平/垂直完全不相交。
    for (idx, p) in primitives
        .iter()
        .enumerate()
        .filter(|(_, p)| p.prim_type() == PrimType::Glyph)
    {
        let gx0 = p.local_pos[0];
        let gy0 = p.local_pos[1];
        let gx1 = gx0 + p.size[0].max(0.0);
        let gy1 = gy0 + p.size[1].max(0.0);
        let inside_some_cap = caps.iter().any(|c| {
            gx0 >= c.origin.x - 1.5
                && gx1 <= c.origin.x + c.size.x + 1.5
                && gy0 >= c.origin.y - 2.0
                && gy1 <= c.origin.y + c.size.y + 2.0
        });
        if inside_some_cap {
            continue;
        }
        for c in &caps {
            let v_overlap = gy0 < c.origin.y + c.size.y - 0.5 && c.origin.y < gy1 - 0.5;
            let h_overlap = gx0 < c.origin.x + c.size.x - 0.5 && c.origin.x < gx1 - 0.5;
            assert!(
                !(v_overlap && h_overlap),
                "{context}: non-keycap glyph #{idx} [{gx0:.2}..{gx1:.2}, {gy0:.2}..{gy1:.2}] overlaps keycap {c:?}"
            );
        }
    }
}

// ============================================================================
// #550: Tooltip 与静态宿主
// ============================================================================

#[test]
fn issue_550_tooltip_with_shortcut_respects_max_width_no_overlap_and_passive_a11y() {
    let viewport = Rect::new(0.0, 0.0, 1280.0, 720.0);
    let anchor = Rect::new(100.0, 100.0, 36.0, 36.0);

    with_text_ctx(|ctx| {
        for (label, shortcut_raw) in [
            ("Save Document", "Ctrl+S"),
            (
                "Toggle Secondary Command Palette and Workspace Diagnostics",
                "Ctrl+Shift+Alt+P / F12",
            ),
        ] {
            let spec = parse_shortcut_str(shortcut_raw).expect("valid shortcut spec");
            let desc = TooltipDesc::labeled(anchor, viewport, label).with_shortcut(spec);
            let measured = desc.measured_with_text_ctx(ctx);

            assert!(
                measured.rect().size.x <= TOOLTIP_MAX_WIDTH + 0.01,
                "tooltip width {} must not exceed TOOLTIP_MAX_WIDTH ({TOOLTIP_MAX_WIDTH})",
                measured.rect().size.x
            );

            let shortcut_layout = measured
                .shortcut_layout(Some(ctx))
                .expect("tooltip with shortcut must produce shortcut_layout");
            let text_rect = shortcut_layout.text_rect;
            let hint_rect = shortcut_layout.hint_layout.bounds;
            if shortcut_layout.stacked_below {
                assert!(
                    text_rect.origin.y + text_rect.size.y <= hint_rect.origin.y + 0.01,
                    "stacked tooltip text {text_rect:?} must not overlap hint {hint_rect:?}"
                );
            } else {
                assert!(
                    text_rect.origin.x + text_rect.size.x <= hint_rect.origin.x + 0.01,
                    "inline tooltip text {text_rect:?} must not overlap hint {hint_rect:?}"
                );
            }

            let (out, _overlay) = emit_tooltip(100, 10, &measured, ControlState::default());
            assert!(out.hit.is_none(), "tooltip must be hit-transparent");
            assert!(out.sub_hits.is_empty(), "tooltip must not emit sub_hits");
            assert!(!out.focusable, "tooltip must have focusable == false");

            let a11y_text = measured.a11y_label();
            assert!(
                a11y_text.contains(label),
                "a11y_label '{a11y_text}' must contain tooltip label '{label}'"
            );
            assert!(
                a11y_text.contains("Control") || a11y_text.contains("Ctrl"),
                "a11y_label '{a11y_text}' must include shortcut key description"
            );

            let (rendered_out, rendered_overlay) =
                measured.render_with_text_ctx(101, 10, ControlState::default(), ctx);
            assert!(rendered_out.hit.is_none());
            assert!(rendered_out.sub_hits.is_empty());
            assert!(!rendered_out.focusable);
            assert_primitives_within_rect(
                &rendered_out.primitives,
                rendered_overlay.bounds,
                "tooltip overlay",
            );
        }
    });
}

#[test]
fn issue_550_static_hosts_resolve_shortcut_and_unbind_returns_none() {
    let mut registry = CommandRegistry::new();
    let cmd_id = CommandId::new("test.host.save");
    registry.register(
        CommandMeta::new(cmd_id.clone(), "Save", "File").with_default_binding(
            DefaultBinding::press(InputChord::character('s').with_ctrl()),
        ),
    );
    let mut overrides = KeymapOverrides::new();

    let button = ButtonDesc::new(Rect::new(0.0, 0.0, 96.0, 32.0), "Save")
        .with_shortcut_command(cmd_id.clone());
    let toolbar_item = ToolbarItem::button(1, "Save").with_shortcut_command(cmd_id.clone());
    let nav_item = NavigationViewItem::new(1, "Save").with_shortcut_command(cmd_id.clone());

    assert!(
        button
            .resolved_tooltip_shortcut(&registry, &overrides)
            .is_some()
    );
    assert!(
        toolbar_item
            .resolved_tooltip_shortcut(&registry, &overrides)
            .is_some()
    );
    assert!(
        nav_item
            .resolved_tooltip_shortcut(&registry, &overrides)
            .is_some()
    );

    // 显式静态字符串声明也应可解析。
    let static_btn = ButtonDesc::new(Rect::new(0.0, 0.0, 96.0, 32.0), "Paste")
        .with_tooltip_shortcut_str("Ctrl+V");
    assert!(
        static_btn
            .resolved_tooltip_shortcut(&registry, &overrides)
            .is_some()
    );

    // 解绑命令后，command-bound 静态宿主均返回 None。
    overrides.unbind(cmd_id);
    assert!(
        button
            .resolved_tooltip_shortcut(&registry, &overrides)
            .is_none()
    );
    assert!(
        toolbar_item
            .resolved_tooltip_shortcut(&registry, &overrides)
            .is_none()
    );
    assert!(
        nav_item
            .resolved_tooltip_shortcut(&registry, &overrides)
            .is_none()
    );

    // CanvasToolbarDesc::all_tool_tooltip_metas 应覆盖全部 6 个工具且附带有效锚点与快捷键。
    let canvas_toolbar = CanvasToolbarDesc::new(Rect::new(0.0, 0.0, 1280.0, 720.0));
    let metas = canvas_toolbar.all_tool_tooltip_metas();
    assert_eq!(metas.len(), CanvasTool::ALL.len());
    for (idx, tool) in CanvasTool::ALL.iter().enumerate() {
        let meta = &metas[idx];
        assert_eq!(meta.tool, *tool);
        assert!(!meta.label.is_empty());
        assert!(!meta.command_id.as_str().is_empty());
        assert!(!meta.shortcut.is_empty());
        assert!(meta.anchor.size.x > 0.0 && meta.anchor.size.y > 0.0);
        let tip = canvas_toolbar.tool_tooltip_desc(*tool);
        assert!(tip.shortcut.is_some());
    }
}

// ============================================================================
// #551: Menu / CommandPalette / SplitMenuFlyoutItem / TrayMenu
// ============================================================================

#[test]
fn issue_551_menu_narrow_width_preserves_label_degrades_shortcut_zero_overlap() {
    let spec = parse_shortcut_str("Ctrl+Shift+S / F12").expect("valid menu shortcut");

    with_text_ctx(|ctx| {
        // 先验证行仲裁在窄宽度下优先保护左侧最小可读文案宽度，再让右侧 ShortcutHint 逐级降级。
        let full_label_w = ctx.measure_line("Save Project As...", 14.0, 400).x;
        let wide_arb = arbitrate_row_shortcut(
            12.0,
            348.0,
            0.0,
            32.0,
            full_label_w,
            Some(&spec),
            KeyDisplayDialect::Windows,
            KbdSize::Xs,
            KbdVariant::Plain,
            1,
            Some(ctx),
        );
        let narrow_arb = arbitrate_row_shortcut(
            12.0,
            132.0,
            0.0,
            32.0,
            full_label_w,
            Some(&spec),
            KeyDisplayDialect::Windows,
            KbdSize::Xs,
            KbdVariant::Plain,
            1,
            Some(ctx),
        );
        assert!(
            narrow_arb.label_max_width >= MENU_MIN_LABEL_WIDTH - 0.01,
            "narrow menu must preserve at least MENU_MIN_LABEL_WIDTH ({MENU_MIN_LABEL_WIDTH}), got {}",
            narrow_arb.label_max_width
        );
        if let Some(ref hint) = narrow_arb.shortcut_hint {
            let layout = hint.compute_layout(Some(ctx));
            assert!(
                layout.bounds.origin.x
                    >= 12.0 + narrow_arb.label_max_width + MENU_LABEL_SHORTCUT_GAP - 1.0,
                "shortcut hint must stay to the right of reserved label width"
            );
        }
        assert!(
            wide_arb.shortcut_hint.is_some(),
            "wide menu row must retain shortcut hint"
        );

        for width in [340.0_f32, 200.0, 150.0, 110.0] {
            let items = vec![
                MenuItem::action("Save Project As...").with_shortcut_spec(spec.clone()),
                MenuItem::action("Copy").with_shortcut("Ctrl+C"),
            ];
            let desc = MenuDesc::new(Rect::new(0.0, 0.0, width, 96.0), items);
            let state = MenuState::new();
            let (out, _overlay) = emit_menu_with_text_ctx(
                1,
                0,
                &desc,
                &state,
                ControlState::default(),
                &[],
                14.0,
                ctx,
            );
            assert!(
                !out.primitives.is_empty(),
                "menu width {width} must emit primitives"
            );
            assert_primitives_within_rect(
                &out.primitives,
                desc.rect,
                &format!("menu width={width}"),
            );
            assert!(
                keycap_rects(&out.primitives, width).is_empty(),
                "menu width={width} must render Plain weak-text shortcuts without keycap boxes"
            );
            assert_glyphs_disjoint_from_keycaps(
                &out.primitives,
                width,
                &format!("menu width={width}"),
            );
        }
    });
}

#[test]
fn issue_551_command_palette_from_registry_narrow_width_degrades_zero_overlap() {
    let mut registry = CommandRegistry::new();
    registry.register(
        CommandMeta::new(
            "test.palette.devtools",
            "Toggle Developer Tools and Inspector",
            "View",
        )
        .with_default_binding(DefaultBinding::press(
            InputChord::character('i').with_ctrl().with_shift(),
        )),
    );
    let overrides = KeymapOverrides::new();
    let state = CommandPaletteState::from_registry(&registry, &overrides);
    assert_eq!(state.commands.len(), 1);

    with_text_ctx(|ctx| {
        for width in [420.0_f32, 240.0, 160.0, 120.0] {
            let desc = CommandPaletteDesc::new(Rect::new(0.0, 0.0, width, 160.0));
            let row_rect = desc.row_rect(0);
            let out = emit_command_row_with_text_ctx(
                &desc,
                &state,
                0,
                ControlState::default(),
                13.0,
                CommandPaletteTokens::standard(),
                ctx,
            );
            assert!(!out.primitives.is_empty());
            assert_primitives_within_rect(
                &out.primitives,
                row_rect,
                &format!("command_palette row width={width}"),
            );
            assert_glyphs_disjoint_from_keycaps(
                &out.primitives,
                width,
                &format!("command_palette row width={width}"),
            );
        }
    });
}

#[test]
fn issue_551_split_menu_flyout_item_narrow_width_zero_overlap_and_bounds() {
    with_text_ctx(|ctx| {
        for width in [340.0_f32, 210.0, 140.0] {
            let desc = SplitMenuFlyoutItemDesc::new(
                Rect::new(0.0, 0.0, width, 36.0),
                "Open With Default Editor",
            )
            .with_shortcut_str("Ctrl+Shift+O / F4");

            let out = emit_split_menu_flyout_item_with_shaper(
                1,
                &desc,
                ControlState::default(),
                |text, pos, size| {
                    let main_r = desc.main_rect();
                    let max_w = (main_r.origin.x + main_r.size.x - pos.x).max(0.0);
                    ctx.shape_line_ellipsized(
                        text,
                        Rect::new(pos.x, pos.y, max_w, size * 1.4),
                        size,
                        400,
                        AlignX::Left,
                        AlignY::Middle,
                    )
                },
            );
            assert!(!out.primitives.is_empty());
            assert_primitives_within_rect(
                &out.primitives,
                desc.rect,
                &format!("split_menu_flyout_item width={width}"),
            );
            assert!(
                keycap_rects(&out.primitives, width).is_empty(),
                "split_menu_flyout_item width={width} must render Plain weak-text shortcuts without keycap boxes"
            );
            assert_glyphs_disjoint_from_keycaps(
                &out.primitives,
                width,
                &format!("split_menu_flyout_item width={width}"),
            );
        }
    });
}

#[test]
fn issue_551_tray_menu_format_shortcut_hint_for_dialect_windows_vs_linux() {
    let win = format_shortcut_hint_for_dialect("Meta+Shift+S", KeyDisplayDialect::Windows);
    assert!(
        win.contains("Win"),
        "Windows dialect must format Meta as 'Win', got '{win}'"
    );
    assert!(!win.contains("Super") && !win.contains("Meta"));

    let linux = format_shortcut_hint_for_dialect("Meta+Shift+S", KeyDisplayDialect::Linux);
    assert!(
        linux.contains("Super"),
        "Linux dialect must format Meta as 'Super', got '{linux}'"
    );
    assert!(!linux.contains("Win") && !linux.contains("Meta"));
}

// ============================================================================
// #552: ListBox / TreeView / ShortcutManager / HotkeyInput
// ============================================================================

#[test]
fn issue_552_list_box_narrow_row_zero_overlap_and_bounds() {
    let s1 = parse_shortcut_str("Ctrl+Shift+E / F9").expect("valid list shortcut 1");
    let s2 = parse_shortcut_str("F2").expect("valid list shortcut 2");

    with_text_ctx(|ctx| {
        for width in [360.0_f32, 210.0, 140.0] {
            let desc = ListBoxDesc::from_items(
                Rect::new(0.0, 0.0, width, LIST_BOX_ROW_HEIGHT * 2.0 + 8.0),
                [
                    ListBoxItem::new("Export High Resolution Asset")
                        .with_shortcut(Some(s1.clone())),
                    ListBoxItem::new("Rename").with_shortcut(Some(s2.clone())),
                ],
            );

            let max_w0 = desc.row_label_max_width(0, Some(ctx));
            let row0 = desc.row_rect(0).expect("row 0 rect");
            let mut glyphs = ctx.shape_line_ellipsized(
                "Export High Resolution Asset",
                Rect::new(row0.origin.x + 12.0, row0.origin.y, max_w0, row0.size.y),
                14.0,
                400,
                AlignX::Left,
                AlignY::Middle,
            );

            let out = emit_list_box_with_text_ctx(
                1,
                &desc,
                ControlState::default(),
                &mut glyphs,
                Some(ctx),
            );
            assert!(!out.primitives.is_empty());
            assert_primitives_within_rect(
                &out.primitives,
                desc.rect,
                &format!("list_box width={width}"),
            );
            assert_glyphs_disjoint_from_keycaps(
                &out.primitives,
                width,
                &format!("list_box width={width}"),
            );
        }
    });
}

#[test]
fn issue_552_tree_view_row_narrow_width_zero_overlap_and_bounds() {
    let spec = parse_shortcut_str("Ctrl+Alt+Right / F3").expect("valid tree shortcut");

    with_text_ctx(|ctx| {
        for width in [360.0_f32, 200.0, 140.0] {
            let desc = TreeViewDesc::new(Rect::new(0.0, 0.0, width, 160.0));
            let row = TreeViewRow {
                row: TreeRow {
                    id: 1,
                    logical_id: 1,
                    depth: 2,
                    has_children: true,
                    expanded: false,
                    is_loaded: true,
                    is_loading: false,
                },
                item: 0,
                rect: Rect::new(0.0, 0.0, width, TREE_ROW),
            };
            let options = TreeRowOptions::new().with_shortcut(Some(spec.clone()));
            let label_x = tree_row_label_x(&desc, row.row.depth, false);
            let max_label_w = tree_row_label_max_width_with_options(
                &desc,
                row.row.depth,
                false,
                &options,
                Some(ctx),
            );
            let label_glyphs = ctx.shape_line_ellipsized(
                "Workspace Configuration Root Node",
                Rect::new(label_x, row.rect.origin.y, max_label_w, row.rect.size.y),
                TREE_FONT_SIZE,
                400,
                AlignX::Left,
                AlignY::Middle,
            );

            let out = emit_tree_row_with_options_and_text_ctx(
                &desc,
                &row,
                TreeRowIcon::None,
                options,
                false,
                ControlState::default(),
                &label_glyphs,
                TreeViewTokens::standard(),
                Some(ctx),
            );
            assert!(!out.primitives.is_empty());
            assert_primitives_within_rect(
                &out.primitives,
                row.rect,
                &format!("tree_row width={width}"),
            );
            assert_glyphs_disjoint_from_keycaps(
                &out.primitives,
                width,
                &format!("tree_row width={width}"),
            );
        }
    });
}

#[test]
fn issue_552_shortcut_manager_long_chord_double_tap_unbound_and_conflict() {
    let mut registry = CommandRegistry::new();
    let long_cmd = CommandId::new("test.sm.long_double_tap");
    let unbound_cmd = CommandId::new("test.sm.unbound");
    let conflict_a = CommandId::new("test.sm.conflict_a");
    let conflict_b = CommandId::new("test.sm.conflict_b");

    let long_seq = InputSequence::from_chords([
        InputChord::character('k').with_ctrl(),
        InputChord::character('d').with_ctrl(),
        InputChord::character('w').with_alt(),
    ]);
    registry.register(
        CommandMeta::new(long_cmd, "Format Workspace Tree", "Editor")
            .with_default_binding(DefaultBinding::new(long_seq, TriggerPhase::DoubleTap)),
    );
    registry.register(CommandMeta::new(unbound_cmd, "Unbound Action", "Editor"));
    registry.register(
        CommandMeta::new(conflict_a, "Primary Save", "File").with_default_binding(
            DefaultBinding::press(InputChord::character('s').with_ctrl()),
        ),
    );
    registry.register(
        CommandMeta::new(conflict_b, "Secondary Action", "File").with_default_binding(
            DefaultBinding::press(InputChord::character('f').with_ctrl()),
        ),
    );

    let mut overrides = KeymapOverrides::new();
    let desc = ShortcutManagerDesc::new(Rect::new(0.0, 0.0, 320.0, 420.0));

    with_text_ctx(|ctx| {
        let base_state = ShortcutManagerState::new();
        let base_out = emit_shortcut_manager(
            1,
            &desc,
            &base_state,
            &registry,
            &overrides,
            ControlState::default(),
            ctx,
        );
        assert!(!base_out.primitives.is_empty());
        assert_primitives_within_rect(
            &base_out.primitives,
            desc.rect,
            "shortcut_manager narrow bounds",
        );

        // 触发冲突态：将 Secondary Action 录制为与 Primary Save 相同的 Ctrl+S。
        let mut conflict_state = ShortcutManagerState::new();
        conflict_state.begin_edit_command(
            CommandId::new("test.sm.conflict_b"),
            &registry,
            &overrides,
        );
        let all_eff = registry.resolve_effective_bindings(&overrides);
        let outcome = conflict_state.recorder.handle_input(
            InputChord::character('s').with_ctrl(),
            None,
            &all_eff,
            &CommandId::new("test.sm.conflict_b"),
        );
        assert!(matches!(
            outcome,
            unbound_widgets::hotkey_input::HotkeyRecordOutcome::Recorded { .. }
        ));
        let commit = conflict_state.commit_recording(&registry, &mut overrides);
        assert!(matches!(commit, ShortcutCommitOutcome::NeedsArbitration(_)));
        assert!(!conflict_state.pending_conflicts.is_empty());

        let conflict_out = emit_shortcut_manager(
            1,
            &desc,
            &conflict_state,
            &registry,
            &overrides,
            ControlState::default(),
            ctx,
        );
        assert_primitives_within_rect(
            &conflict_out.primitives,
            desc.rect,
            "shortcut_manager conflict bounds",
        );
        assert_ne!(
            conflict_out.primitives.len(),
            base_out.primitives.len(),
            "conflict state must produce observable rendering difference"
        );

        // 仲裁取消后恢复正常状态，且确认 Unbound 项仍可被过滤和渲染。
        conflict_state.resolve_conflict(ConflictResolution::Cancel, &mut overrides);
        assert!(conflict_state.pending_conflicts.is_empty());
        let unbound_count = conflict_state
            .filtered_bindings(&registry, &overrides)
            .iter()
            .filter(|b| b.sequence.is_none())
            .count();
        assert_eq!(unbound_count, 1);
    });
}

#[test]
fn issue_552_hotkey_input_from_sequence_multi_step_and_mouse_wheel_keycaps() {
    let seq = InputSequence::from_chords([
        InputChord::character('k').with_ctrl(),
        InputChord::mouse(MouseButton::Left).with_shift(),
        InputChord::wheel(WheelDirection::Up).with_alt(),
    ]);
    let desc = HotkeyInputDesc::from_sequence(Rect::new(0.0, 0.0, 420.0, 36.0), seq);
    let spec = desc
        .resolve_display_spec()
        .expect("from_sequence must resolve display spec");
    assert_eq!(spec.branches.len(), 1);
    assert_eq!(spec.branches[0].steps.len(), 3);

    with_text_ctx(|ctx| {
        let out =
            emit_hotkey_input_with_text_ctx(1, &desc, ControlState::default(), &[], Some(ctx));
        assert!(!out.primitives.is_empty());
        assert_primitives_within_rect(&out.primitives, desc.rect, "hotkey_input multi-step");
        let caps = keycap_rects(&out.primitives, desc.rect.size.x);
        assert!(
            caps.is_empty(),
            "HotkeyInput must render Plain shortcuts without keycap boxes, got {caps:?}"
        );
        let secondary_glyphs = out
            .primitives
            .iter()
            .filter(|p| {
                p.prim_type() == PrimType::Glyph
                    && p.fill_token_or_uv == u32::from(unbound_theme::Token::TEXT_SECONDARY.raw())
            })
            .count();
        assert!(
            secondary_glyphs >= 4,
            "3-step Plain chord must emit TEXT_SECONDARY glyphs, got {secondary_glyphs}"
        );
        assert!(out.a11y.is_some());
    });
}

// ============================================================================
// #553: ShortcutBar 五阶段与浮层
// ============================================================================

#[test]
fn issue_553_shortcut_bar_five_stages_and_reflow_enlarges_high_priority() {
    let entries = vec![
        ShortcutEntry::new("save", "Save", "Ctrl+S")
            .with_short_label("Sv")
            .with_priority(1),
        ShortcutEntry::new("find", "Find", "Ctrl+F")
            .with_short_label("Fd")
            .with_priority(2),
        ShortcutEntry::new(
            "inspect",
            "Toggle Secondary Inspector Panel",
            "Ctrl+Shift+Alt+P / F12",
        )
        .with_short_label("Insp")
        .with_priority(10),
    ];

    with_text_ctx(|ctx| {
        let probe = ShortcutBarDesc::new(Rect::new(0.0, 0.0, 900.0, 32.0), entries.clone());
        let full_w = probe.measure_full_width(Some(ctx));

        let mut saw_full = false;
        let mut saw_squeezed_rtl = false;
        let mut saw_compact = false;
        let mut saw_collapsed_with_enlarged_high_prio = false;
        let mut saw_icon = false;

        let mut width = full_w + 40.0;
        while width >= 24.0 {
            let desc = ShortcutBarDesc::new(Rect::new(0.0, 0.0, width, 32.0), entries.clone());
            let layout = desc.compute_layout(Some(ctx));
            match layout.stage {
                ShortcutBarStage::Full => {
                    saw_full = true;
                    assert_eq!(layout.visible_items.len(), 3);
                    assert!(
                        layout
                            .visible_items
                            .iter()
                            .all(|item| item.mode == ShortcutItemMode::Full)
                    );
                }
                ShortcutBarStage::Squeezed => {
                    // 校验从右向左挤压：右侧项先进入 Squeezed，不会出现左侧已 Squeezed 而右侧仍为 Full。
                    let mut seen_full_after_squeezed = false;
                    let mut seen_squeezed = false;
                    for item in &layout.visible_items {
                        if item.mode == ShortcutItemMode::Squeezed {
                            seen_squeezed = true;
                        } else if seen_squeezed && item.mode == ShortcutItemMode::Full {
                            seen_full_after_squeezed = true;
                        }
                    }
                    assert!(
                        !seen_full_after_squeezed,
                        "squeezing must progress right-to-left at width {width}"
                    );
                    if seen_squeezed {
                        saw_squeezed_rtl = true;
                    }
                }
                ShortcutBarStage::Compact => {
                    saw_compact = true;
                }
                ShortcutBarStage::Collapsed => {
                    assert!(!layout.overflow_indices.is_empty());
                    assert!(
                        layout
                            .overflow_label
                            .as_deref()
                            .is_some_and(|l| l.starts_with('+'))
                    );
                    // 折叠低优宽项后，剩余高优项应有机会重新放大回 Full。
                    if layout
                        .visible_items
                        .iter()
                        .any(|item| item.mode == ShortcutItemMode::Full)
                    {
                        saw_collapsed_with_enlarged_high_prio = true;
                    }
                }
                ShortcutBarStage::Icon => {
                    saw_icon = true;
                    assert!(layout.overflow_rect.is_some());
                }
            }
            width -= 4.0;
        }

        assert!(saw_full, "must observe Full stage");
        assert!(
            saw_squeezed_rtl,
            "must observe right-to-left Squeezed stage"
        );
        assert!(saw_compact, "must observe Compact stage");
        assert!(
            saw_collapsed_with_enlarged_high_prio,
            "must observe Collapsed(+N) stage where remaining high-priority item re-enlarges to Full"
        );
        assert!(saw_icon, "must observe Icon stage at extreme narrow width");
    });
}

#[test]
fn issue_553_shortcut_bar_cjk_labels_no_overlap_no_oob() {
    let entries = vec![
        ShortcutEntry::new("save", "保存文档", "Ctrl+S") // lang-ok: CJK layout test fixture
            .with_short_label("保存") // lang-ok: CJK layout test fixture
            .with_priority(10),
        ShortcutEntry::new("find", "查找替换", "Ctrl+H") // lang-ok: CJK layout test fixture
            .with_short_label("查找") // lang-ok: CJK layout test fixture
            .with_priority(8),
        ShortcutEntry::new("palette", "打开命令面板", "Ctrl+Shift+P") // lang-ok: CJK layout test fixture
            .with_short_label("命令") // lang-ok: CJK layout test fixture
            .with_priority(3),
    ];

    with_text_ctx(|ctx| {
        let state = ShortcutBarState::default();
        for width in [640.0_f32, 420.0, 280.0, 180.0] {
            let desc = ShortcutBarDesc::new(Rect::new(0.0, 0.0, width, 32.0), entries.clone());
            let layout = desc.compute_layout(Some(ctx));

            // 校验可见项之间互不水平重叠。
            for i in 1..layout.visible_items.len() {
                let prev = layout.visible_items[i - 1].item_rect;
                let curr = layout.visible_items[i].item_rect;
                assert!(
                    prev.origin.x + prev.size.x <= curr.origin.x + 0.5,
                    "CJK shortcut bar items overlap at width {width}: {prev:?} vs {curr:?}"
                );
            }

            let out =
                emit_shortcut_bar_with_state(1, &desc, ControlState::default(), &state, Some(ctx));
            assert_primitives_within_rect(
                &out.primitives,
                desc.rect,
                &format!("cjk shortcut_bar width={width}"),
            );
            assert_glyphs_disjoint_from_keycaps(
                &out.primitives,
                width,
                &format!("cjk shortcut_bar width={width}"),
            );
        }
    });
}

#[test]
fn issue_553_shortcut_bar_overlays_and_esc_close() {
    let entries = vec![
        ShortcutEntry::new("save", "Save", "Ctrl+S").with_priority(10),
        ShortcutEntry::new("find", "Find", "Ctrl+F").with_priority(8),
        ShortcutEntry::new("inspect", "Toggle Inspector", "Ctrl+Shift+I").with_priority(1),
    ];

    with_text_ctx(|ctx| {
        let probe = ShortcutBarDesc::new(Rect::new(0.0, 0.0, 900.0, 32.0), entries.clone());
        let mut width = probe.measure_full_width(Some(ctx));
        let mut collapsed_desc = None;
        while width >= 32.0 {
            let candidate = ShortcutBarDesc::new(Rect::new(0.0, 0.0, width, 32.0), entries.clone())
                .with_viewport(Rect::new(0.0, 0.0, 1280.0, 720.0));
            let layout = candidate.compute_layout(Some(ctx));
            if layout.stage == ShortcutBarStage::Collapsed {
                collapsed_desc = Some((candidate, layout));
                break;
            }
            width -= 8.0;
        }
        let (desc, layout) = collapsed_desc.expect("must find a width that enters Collapsed stage");
        let overflow_rect = layout
            .overflow_rect
            .expect("collapsed shortcut bar must have overflow_rect");

        let mut state = ShortcutBarState::default();
        let clicked = state.reduce(
            &desc,
            desc.rect,
            &WidgetInputEvent::PointerDown {
                button: unbound_input::PointerButton::Left,
                pos: overflow_rect.center(),
                click_count: 1,
                shift: false,
            },
            Some(ctx),
        );
        assert!(clicked);
        assert!(state.overflow_open, "clicking +N must open overflow drawer");

        let out_drawer =
            emit_shortcut_bar_with_state(1, &desc, ControlState::default(), &state, Some(ctx));
        assert!(
            !out_drawer.overlays.is_empty(),
            "overflow drawer must be emitted via WidgetOutput::overlays (ADR-0060)"
        );

        let esc_handled = state.reduce(
            &desc,
            desc.rect,
            &WidgetInputEvent::Command {
                id: unbound_input::commands::CommandId::new(
                    unbound_input::commands::builtin_commands::NAV_CANCEL,
                ),
                phase: unbound_input::TriggerPhase::Press,
            },
            Some(ctx),
        );
        assert!(esc_handled);
        assert!(!state.overflow_open, "Esc must close overflow drawer");

        // 验证聚焦提示也通过 overlays 发射。
        state.focused_entry = Some(layout.visible_items[0].entry_index);
        let focused_ctrl = ControlState {
            focused: true,
            ..ControlState::default()
        };
        let out_focus = emit_shortcut_bar_with_state(1, &desc, focused_ctrl, &state, Some(ctx));
        assert!(
            !out_focus.overlays.is_empty(),
            "focused item tooltip must be emitted via WidgetOutput::overlays (ADR-0060)"
        );
    });
}

#[test]
fn issue_553_shortcut_bar_from_registry_ignores_unbound_commands() {
    let mut registry = CommandRegistry::new();
    let bound_id = CommandId::new("test.bar.bound");
    let unbound_id = CommandId::new("test.bar.unbound");
    registry.register(
        CommandMeta::new(bound_id.clone(), "Bound Cmd", "Test").with_default_binding(
            DefaultBinding::press(InputChord::character('b').with_ctrl()),
        ),
    );
    registry.register(
        CommandMeta::new(unbound_id.clone(), "Unbound Cmd", "Test").with_default_binding(
            DefaultBinding::press(InputChord::character('u').with_ctrl()),
        ),
    );

    let mut overrides = KeymapOverrides::new();
    overrides.unbind(unbound_id);

    let desc = ShortcutBarDesc::from_registry(
        Rect::new(0.0, 0.0, 600.0, 32.0),
        &registry,
        &overrides,
        None,
    );
    assert!(
        desc.entries.iter().any(|e| e.id() == bound_id.as_str()),
        "bound command must be included in ShortcutBarDesc::from_registry"
    );
    assert!(
        desc.entries.iter().all(|e| e.id() != "test.bar.unbound"),
        "unbound command must be ignored by ShortcutBarDesc::from_registry"
    );
}

// ============================================================================
// #2267: 全仓宿主 Plain 统一与多行右侧快捷键列左对齐契约
// ============================================================================

fn leftmost_secondary_glyph_x(primitives: &[GpuPrimitiveInstance], min_x: f32) -> Option<f32> {
    primitives
        .iter()
        .filter(|p| {
            p.prim_type() == PrimType::Glyph
                && p.fill_token_or_uv == u32::from(unbound_theme::Token::TEXT_SECONDARY.raw())
                && p.local_pos[0] >= min_x
        })
        .map(|p| p.local_pos[0])
        .reduce(f32::min)
}

#[test]
fn issue_2267_multi_row_hosts_align_plain_shortcut_column_left_edges() {
    let short_spec = parse_shortcut_str("Ctrl+,").expect("valid short shortcut");
    let long_spec = parse_shortcut_str("Ctrl+Shift+P").expect("valid long shortcut");

    with_text_ctx(|ctx| {
        // 1. CommandPalette: 基于 results() 过滤全集共享列宽，长短快捷键起始 X 严格对齐且滚动不抖动。
        let mut registry = CommandRegistry::new();
        registry.register(
            CommandMeta::new("test.align.settings", "Open Settings", "General")
                .with_default_binding(DefaultBinding::press(
                    InputChord::character(',').with_ctrl(),
                )),
        );
        registry.register(
            CommandMeta::new("test.align.palette", "Show Command Palette", "General")
                .with_default_binding(DefaultBinding::press(
                    InputChord::character('p').with_ctrl().with_shift(),
                )),
        );
        let overrides = KeymapOverrides::new();
        let cp_state = CommandPaletteState::from_registry(&registry, &overrides);
        let cp_desc = CommandPaletteDesc::new(Rect::new(0.0, 0.0, 420.0, 160.0));
        let cp_row0 = emit_command_row_with_text_ctx(
            &cp_desc,
            &cp_state,
            0,
            ControlState::default(),
            13.0,
            CommandPaletteTokens::standard(),
            ctx,
        );
        let cp_row1 = emit_command_row_with_text_ctx(
            &cp_desc,
            &cp_state,
            1,
            ControlState::default(),
            13.0,
            CommandPaletteTokens::standard(),
            ctx,
        );
        assert!(keycap_rects(&cp_row0.primitives, 420.0).is_empty());
        assert!(keycap_rects(&cp_row1.primitives, 420.0).is_empty());
        let cp_x0 = leftmost_secondary_glyph_x(&cp_row0.primitives, 200.0)
            .expect("command palette row 0 shortcut glyphs");
        let cp_x1 = leftmost_secondary_glyph_x(&cp_row1.primitives, 200.0)
            .expect("command palette row 1 shortcut glyphs");
        assert!(
            (cp_x0 - cp_x1).abs() <= 0.5,
            "CommandPalette shortcut column left edge must align: row0={cp_x0:.2} vs row1={cp_x1:.2}"
        );

        // 1b. CommandPalette 滚动不抖动：最长快捷键滚出可见视口后，其余行的快捷键列起始 X 必须严格不变。
        let mut scroll_registry = CommandRegistry::new();
        scroll_registry.register(
            CommandMeta::new("test.scroll.0", "Run Long Action", "General").with_default_binding(
                DefaultBinding::press(
                    InputChord::character('p')
                        .with_ctrl()
                        .with_alt()
                        .with_shift(),
                ),
            ),
        );
        scroll_registry.register(
            CommandMeta::new("test.scroll.1", "Open Settings", "General").with_default_binding(
                DefaultBinding::press(InputChord::character(',').with_ctrl()),
            ),
        );
        scroll_registry.register(
            CommandMeta::new("test.scroll.2", "Open File", "General").with_default_binding(
                DefaultBinding::press(InputChord::character('o').with_ctrl()),
            ),
        );
        scroll_registry.register(
            CommandMeta::new("test.scroll.3", "Save File", "General").with_default_binding(
                DefaultBinding::press(InputChord::character('s').with_ctrl()),
            ),
        );
        let mut scroll_state = CommandPaletteState::from_registry(&scroll_registry, &overrides);
        let mut scroll_desc = CommandPaletteDesc::new(Rect::new(0.0, 0.0, 420.0, 124.0));
        scroll_desc.max_rows = 2;
        assert_eq!(scroll_state.visible_results(&scroll_desc), vec![0, 1]);
        let col_w_top = scroll_state.shortcut_column_width(Some(ctx));
        let top_row1 = emit_command_row_with_text_ctx_aligned(
            &scroll_desc,
            &scroll_state,
            1,
            ControlState::default(),
            13.0,
            CommandPaletteTokens::standard(),
            (col_w_top > 0.0).then_some(col_w_top),
            ctx,
        );
        let top_x_short = leftmost_secondary_glyph_x(&top_row1.primitives, 200.0)
            .expect("top viewport short shortcut glyphs");
        scroll_state.set_scroll_y(&scroll_desc, scroll_desc.row_height * 2.0);
        let scrolled_visible = scroll_state.visible_results(&scroll_desc);
        assert!(
            !scrolled_visible.contains(&0),
            "longest shortcut row must scroll out of viewport: visible={scrolled_visible:?}"
        );
        let col_w_scrolled = scroll_state.shortcut_column_width(Some(ctx));
        assert!(
            (col_w_top - col_w_scrolled).abs() <= 0.5,
            "CommandPalette shortcut_column_width must not jitter on scroll: top={col_w_top:.2} vs scrolled={col_w_scrolled:.2}"
        );
        let scrolled_row0 = emit_command_row_with_text_ctx(
            &scroll_desc,
            &scroll_state,
            0,
            ControlState::default(),
            13.0,
            CommandPaletteTokens::standard(),
            ctx,
        );
        let scrolled_x_short = leftmost_secondary_glyph_x(&scrolled_row0.primitives, 200.0)
            .expect("scrolled viewport short shortcut glyphs");
        assert!(
            (top_x_short - scrolled_x_short).abs() <= 0.5,
            "CommandPalette shortcut column left edge must not jitter on scroll: top={top_x_short:.2} vs scrolled={scrolled_x_short:.2}"
        );

        // 2. ListBox: 仅遍历已配置快捷键全集求 col_w，长短快捷键列左对齐且无键帽框。
        let lb_desc = ListBoxDesc::from_items(
            Rect::new(0.0, 0.0, 320.0, LIST_BOX_ROW_HEIGHT * 2.0),
            [
                ListBoxItem::new("Settings").with_shortcut(Some(short_spec.clone())),
                ListBoxItem::new("Command Palette").with_shortcut(Some(long_spec.clone())),
            ],
        );
        let lb_out =
            emit_list_box_with_text_ctx(1, &lb_desc, ControlState::default(), &mut [], Some(ctx));
        assert!(keycap_rects(&lb_out.primitives, 320.0).is_empty());
        let row0_rect = lb_desc.row_rect(0).expect("row 0");
        let row1_rect = lb_desc.row_rect(1).expect("row 1");
        let lb_x0 = lb_out
            .primitives
            .iter()
            .filter(|p| {
                p.prim_type() == PrimType::Glyph
                    && p.fill_token_or_uv == u32::from(unbound_theme::Token::TEXT_SECONDARY.raw())
                    && p.local_pos[1] >= row0_rect.origin.y
                    && p.local_pos[1] < row0_rect.max().y
            })
            .map(|p| p.local_pos[0])
            .reduce(f32::min)
            .expect("list_box row 0 shortcut glyphs");
        let lb_x1 = lb_out
            .primitives
            .iter()
            .filter(|p| {
                p.prim_type() == PrimType::Glyph
                    && p.fill_token_or_uv == u32::from(unbound_theme::Token::TEXT_SECONDARY.raw())
                    && p.local_pos[1] >= row1_rect.origin.y
                    && p.local_pos[1] < row1_rect.max().y
            })
            .map(|p| p.local_pos[0])
            .reduce(f32::min)
            .expect("list_box row 1 shortcut glyphs");
        assert!(
            (lb_x0 - lb_x1).abs() <= 0.5,
            "ListBox shortcut column left edge must align: row0={lb_x0:.2} vs row1={lb_x1:.2}"
        );

        // 3. TreeView: 传入 shortcut_column_width 时长短快捷键列左对齐且无键帽框。
        let tree_desc = TreeViewDesc::new(Rect::new(0.0, 0.0, 320.0, TREE_ROW * 2.0));
        let col_w = unbound_widgets::menu::measure_shortcut_column_width(
            [&short_spec, &long_spec],
            tree_desc.shortcut_dialect,
            KbdSize::Xs,
            KbdVariant::Plain,
            Some(ctx),
        );
        let mk_row = |id: u64, y: f32| TreeViewRow {
            row: TreeRow {
                id,
                logical_id: id,
                depth: 0,
                has_children: false,
                expanded: false,
                is_loaded: true,
                is_loading: false,
            },
            item: id as usize,
            rect: Rect::new(0.0, y, 320.0, TREE_ROW),
        };
        let tv_row0 = mk_row(1, 0.0);
        let tv_row1 = mk_row(2, TREE_ROW);
        let tv_out0 = emit_tree_row_with_options_and_text_ctx(
            &tree_desc,
            &tv_row0,
            TreeRowIcon::None,
            TreeRowOptions::new()
                .with_shortcut(Some(short_spec.clone()))
                .with_shortcut_column_width(Some(col_w)),
            false,
            ControlState::default(),
            &[],
            TreeViewTokens::standard(),
            Some(ctx),
        );
        let tv_out1 = emit_tree_row_with_options_and_text_ctx(
            &tree_desc,
            &tv_row1,
            TreeRowIcon::None,
            TreeRowOptions::new()
                .with_shortcut(Some(long_spec.clone()))
                .with_shortcut_column_width(Some(col_w)),
            false,
            ControlState::default(),
            &[],
            TreeViewTokens::standard(),
            Some(ctx),
        );
        assert!(keycap_rects(&tv_out0.primitives, 320.0).is_empty());
        assert!(keycap_rects(&tv_out1.primitives, 320.0).is_empty());
        let tv_x0 = leftmost_secondary_glyph_x(&tv_out0.primitives, 120.0)
            .expect("tree_view row 0 shortcut glyphs");
        let tv_x1 = leftmost_secondary_glyph_x(&tv_out1.primitives, 120.0)
            .expect("tree_view row 1 shortcut glyphs");
        assert!(
            (tv_x0 - tv_x1).abs() <= 0.5,
            "TreeView shortcut column left edge must align: row0={tv_x0:.2} vs row1={tv_x1:.2}"
        );
    });
}

#[test]
fn issue_2267_shortcut_bar_focused_contrast_and_search_box_plain_contract() {
    with_text_ctx(|ctx| {
        // 1. ShortcutBar 聚焦项使用 Plain（TEXT_PRIMARY 升级），聚焦浮层使用 Fluent 2 SURFACE_RAISED + CONTROL_STROKE。
        let rect = Rect::new(0.0, 0.0, 480.0, 32.0);
        let desc = ShortcutBarDesc::new(
            rect,
            vec![
                ShortcutEntry::new("save", "Save", "Ctrl+S"),
                ShortcutEntry::new("find", "Find", "Ctrl+F"),
            ],
        );
        let state = ShortcutBarState {
            focused_entry: Some(0),
            ..ShortcutBarState::default()
        };
        let out = emit_shortcut_bar_with_state(
            1,
            &desc,
            ControlState {
                focused: true,
                focus_visible: true,
                ..ControlState::default()
            },
            &state,
            Some(ctx),
        );
        assert!(
            keycap_rects(&out.primitives, rect.width()).is_empty(),
            "ShortcutBar must emit Plain shortcuts without keycap boxes even when focused"
        );
        assert!(
            !out.primitives
                .iter()
                .any(|p| p.fill_token_or_uv == u32::from(unbound_theme::Token::ON_SURFACE.raw())),
            "ShortcutBar focused item must not emit dark ON_SURFACE Inverted fill"
        );
        assert_eq!(out.overlays.len(), 1);
        let tip = &out.overlays[0];
        assert_eq!(
            tip.primitives[0].fill_token_or_uv,
            u32::from(unbound_theme::Token::SURFACE_RAISED.raw())
        );
        assert_eq!(
            tip.primitives[0].border_token_or_tex,
            u32::from(unbound_theme::Token::CONTROL_STROKE.raw())
        );
        assert!(
            !tip.primitives
                .iter()
                .any(|p| p.fill_token_or_uv == u32::from(unbound_theme::Token::ON_SURFACE.raw())),
            "ShortcutBar focused tooltip must not use dark ON_SURFACE fill"
        );

        // 2. SearchBox 尾置快捷键提示统一走 ShortcutHint(Plain, Sm)，无单胶囊底板。
        let sb_rect = Rect::new(0.0, 0.0, 280.0, 32.0);
        let sb_desc = SearchBoxDesc::new(sb_rect).with_shortcut_badge(Some("Ctrl+K".to_owned()));
        let mut sb_state = SearchBoxState::new();
        let sb_out = emit_search_box_with_shaper(
            2,
            &sb_desc,
            &mut sb_state,
            ControlState::default(),
            Rect::new(0.0, 0.0, 1280.0, 720.0),
            &SearchBoxVisual::default(),
            |text, pos, font_size| {
                ctx.shape_line(
                    text,
                    Rect::new(pos.x, pos.y, 160.0, font_size + 4.0),
                    font_size,
                    400,
                    AlignX::Left,
                    AlignY::Top,
                )
            },
        );
        assert!(
            keycap_rects(&sb_out.primitives, sb_rect.width()).is_empty(),
            "SearchBox shortcut badge must render as Plain ShortcutHint without keycap box"
        );
        assert!(
            sb_out.primitives.iter().any(|p| {
                p.prim_type() == PrimType::Glyph
                    && p.fill_token_or_uv == u32::from(unbound_theme::Token::TEXT_SECONDARY.raw())
            }),
            "SearchBox Plain ShortcutHint must emit TEXT_SECONDARY glyphs"
        );
    });
}
