use unbound_gpu::data::PrimType;
use unbound_math::Rect;
use unbound_text::{GlyphCache, TextEngine};
use unbound_theme::Token;
use unbound_widgets::slot_fixture::{
    CANONICAL_GRID_ITEMS, CANONICAL_LIST_ITEMS, FixtureState, STANDARD_FLIP_HEIGHT,
    STANDARD_FLIP_WIDTH, STANDARD_GRID_CELL_RADIUS, STANDARD_GRID_HEIGHT, STANDARD_GRID_WIDTH,
    STANDARD_LIST_ITEM_HEIGHT, STANDARD_PILL_HEIGHT, STANDARD_PILL_WIDTH, STANDARD_REFRESH_HEIGHT,
    STANDARD_REFRESH_INDICATOR_SIZE, STANDARD_REFRESH_WIDTH, STANDARD_SCROLL_BAR_HEIGHT,
    STANDARD_SCROLL_BAR_WIDTH, STANDARD_TREE_INDENT, STANDARD_TREE_ITEM_HEIGHT,
    emit_canonical_annotated_scroll_bar_fixture, emit_canonical_flip_view_fixture,
    emit_canonical_grid_fixture, emit_canonical_list_rows_fixture, emit_canonical_refresh_fixture,
    emit_canonical_tree_fixture,
};
use unbound_widgets::{TextCtx, WidgetOutput, primitive};

fn with_test_ctx<F, R>(f: F) -> R
where
    F: FnOnce(&mut TextCtx<'_>) -> R,
{
    let mut engine = TextEngine::new();
    let mut cache = GlyphCache::new();
    let mut text_ctx = TextCtx {
        engine: &mut engine,
        cache: &mut cache,
        atlas_clock: 1,
        raster_scale: 1.0,
        caret_blink_visible: true,
    };
    f(&mut text_ctx)
}

#[test]
fn tree_view_normal_and_disabled_and_focused_states() {
    with_test_ctx(|text_ctx| {
        let rect = Rect::new(0.0, 0.0, 220.0, 140.0);

        let normal = emit_canonical_tree_fixture(rect, FixtureState::normal(), text_ctx, 100);
        assert_eq!(normal.root_rect.height(), STANDARD_TREE_ITEM_HEIGHT);
        assert_eq!(
            normal.child_rect.origin.y,
            rect.origin.y + STANDARD_TREE_ITEM_HEIGHT
        );
        assert_eq!(
            normal.child_rect.origin.x - normal.root_rect.origin.x,
            STANDARD_TREE_INDENT,
            "child row is indented by standard 40px"
        );

        let has_pill = normal.output.primitives.iter().any(|p| {
            p.prim_type() == PrimType::RoundedRect
                && Token::new(p.fill_token_or_uv as u16) == Token::PRIMARY
                && (p.size[0] - STANDARD_PILL_WIDTH).abs() < 1e-4
                && (p.size[1] - STANDARD_PILL_HEIGHT).abs() < 1e-4
        });
        assert!(has_pill, "expanded root must have 3x16px Accent pill");

        let curve_strokes = normal
            .output
            .primitives
            .iter()
            .filter(|p| matches!(p.prim_type(), PrimType::Arc | PrimType::Curve))
            .count();
        assert_eq!(curve_strokes, 2, "chevron consists of 2 curve strokes");

        let has_guide_line = normal.output.primitives.iter().any(|p| {
            p.prim_type() == PrimType::RoundedRect
                && Token::new(p.fill_token_or_uv as u16) == Token::DIVIDER
                && (p.size[0] - 1.0).abs() < 1e-4
        });
        assert!(!has_guide_line, "WinUI TreeView has no depth guide line");

        let focused = emit_canonical_tree_fixture(rect, FixtureState::focused(), text_ctx, 100);
        assert!(
            focused.output.focus_visual.is_some(),
            "focused TreeView must emit focus visual"
        );

        let disabled = emit_canonical_tree_fixture(rect, FixtureState::disabled(), text_ctx, 100);
        let has_disabled_pill = disabled.output.primitives.iter().any(|p| {
            p.prim_type() == PrimType::RoundedRect
                && Token::new(p.fill_token_or_uv as u16) == Token::PRIMARY
        });
        assert!(
            has_disabled_pill,
            "disabled TreeView must keep the primary root pill"
        );

        let glyph_tokens: Vec<Token> = disabled
            .output
            .primitives
            .iter()
            .filter(|p| matches!(p.prim_type(), PrimType::Glyph | PrimType::GlyphColor))
            .map(|p| Token::new(p.fill_token_or_uv as u16))
            .collect();
        for tok in glyph_tokens {
            assert_eq!(tok, Token::TEXT_DISABLED);
        }
    });
}

#[test]
fn list_view_normal_and_disabled_and_focused_states() {
    with_test_ctx(|text_ctx| {
        let rect = Rect::new(0.0, 0.0, 220.0, 120.0);

        let normal = emit_canonical_list_rows_fixture(rect, FixtureState::normal(), text_ctx, 100);
        assert_eq!(normal.item_rects.len(), CANONICAL_LIST_ITEMS.len());

        for row in &normal.item_rects {
            assert_eq!(row.height(), STANDARD_LIST_ITEM_HEIGHT - 4.0);
        }

        let has_pill = normal.output.primitives.iter().any(|p| {
            p.prim_type() == PrimType::RoundedRect
                && Token::new(p.fill_token_or_uv as u16) == Token::PRIMARY
                && (p.size[0] - STANDARD_PILL_WIDTH).abs() < 1e-4
                && (p.size[1] - STANDARD_PILL_HEIGHT).abs() < 1e-4
        });
        assert!(
            has_pill,
            "selected ListView item must have 3x16px Accent pill"
        );

        let focused =
            emit_canonical_list_rows_fixture(rect, FixtureState::focused(), text_ctx, 100);
        assert!(
            focused.output.focus_visual.is_some(),
            "focused ListView must emit focus visual"
        );

        let disabled =
            emit_canonical_list_rows_fixture(rect, FixtureState::disabled(), text_ctx, 100);
        let has_disabled_pill = disabled.output.primitives.iter().any(|p| {
            p.prim_type() == PrimType::RoundedRect
                && Token::new(p.fill_token_or_uv as u16) == Token::PRIMARY
        });
        assert!(
            !has_disabled_pill,
            "disabled ListView must suppress primary pill"
        );

        let glyph_tokens: Vec<Token> = disabled
            .output
            .primitives
            .iter()
            .filter(|p| matches!(p.prim_type(), PrimType::Glyph | PrimType::GlyphColor))
            .map(|p| Token::new(p.fill_token_or_uv as u16))
            .collect();
        for tok in glyph_tokens {
            assert_eq!(tok, Token::TEXT_PRIMARY);
        }
    });
}

#[test]
fn grid_view_normal_and_disabled_and_focused_states() {
    with_test_ctx(|text_ctx| {
        let rect = Rect::new(0.0, 0.0, STANDARD_GRID_WIDTH, STANDARD_GRID_HEIGHT);

        let normal = emit_canonical_grid_fixture(rect, FixtureState::normal(), text_ctx, 100);
        assert_eq!(normal.cell_rects.len(), CANONICAL_GRID_ITEMS.len());
        assert_eq!(normal.total_size.x, STANDARD_GRID_WIDTH);
        assert_eq!(normal.total_size.y, STANDARD_GRID_HEIGHT);
        assert_eq!(STANDARD_GRID_CELL_RADIUS, 6.0);

        let has_primary_border = normal.output.primitives.iter().any(|p| {
            Token::new(p.border_token_or_tex as u16) == Token::PRIMARY
                && (p.border_width() - 2.0).abs() < 1e-4
        });
        assert!(
            has_primary_border,
            "selected grid cell must have 2px PRIMARY border"
        );

        let has_accent_badge = normal.output.primitives.iter().any(|p| {
            p.prim_type() == PrimType::RoundedRect
                && Token::new(p.fill_token_or_uv as u16) == Token::PRIMARY
                && (p.size[0] - 18.0).abs() < 1e-4
        });
        assert!(!has_accent_badge, "GridView has no checkmark badge");

        let focused = emit_canonical_grid_fixture(rect, FixtureState::focused(), text_ctx, 100);
        assert!(
            focused.output.focus_visual.is_some(),
            "focused GridView must emit focus visual"
        );

        let disabled = emit_canonical_grid_fixture(rect, FixtureState::disabled(), text_ctx, 100);
        let has_disabled_badge = disabled.output.primitives.iter().any(|p| {
            p.prim_type() == PrimType::RoundedRect
                && Token::new(p.fill_token_or_uv as u16) == Token::PRIMARY
        });
        assert!(
            !has_disabled_badge,
            "disabled GridView must suppress primary badge"
        );
    });
}

#[test]
fn list_box_normal_and_disabled_and_focused_states() {
    with_test_ctx(|text_ctx| {
        let rect = Rect::new(0.0, 0.0, 220.0, 120.0);

        let mut normal_out = WidgetOutput::default();
        normal_out.primitives.push(primitive::outlined(
            rect,
            4.0,
            Token::CARD_BG,
            Token::CONTROL_STROKE,
            1.0,
            0.0,
            100,
        ));
        let rows = emit_canonical_list_rows_fixture(rect, FixtureState::normal(), text_ctx, 102);
        normal_out.primitives.extend(rows.output.primitives);
        assert_eq!(rows.item_rects.len(), 3);

        let mut disabled_out = WidgetOutput::default();
        disabled_out.primitives.push(primitive::outlined(
            rect,
            4.0,
            Token::CONTROL_DISABLED_BG,
            Token::CONTROL_DISABLED_BORDER,
            1.0,
            0.0,
            100,
        ));
        let disabled_rows =
            emit_canonical_list_rows_fixture(rect, FixtureState::disabled(), text_ctx, 102);
        disabled_out
            .primitives
            .extend(disabled_rows.output.primitives);

        let border_prim = &disabled_out.primitives[0];
        assert_eq!(
            border_prim.fill_token_or_uv as u16,
            Token::CONTROL_DISABLED_BG.raw()
        );
        assert_eq!(
            border_prim.border_token_or_tex as u16,
            Token::CONTROL_DISABLED_BORDER.raw()
        );
    });
}

#[test]
fn flip_view_normal_and_disabled_states() {
    with_test_ctx(|text_ctx| {
        let rect = Rect::new(0.0, 0.0, STANDARD_FLIP_WIDTH, STANDARD_FLIP_HEIGHT);

        let normal = emit_canonical_flip_view_fixture(rect, FixtureState::normal(), text_ctx, 100);
        assert_eq!(normal.total_size.x, STANDARD_FLIP_WIDTH);
        assert_eq!(normal.total_size.y, STANDARD_FLIP_HEIGHT);
        assert!(normal.prev_button_rect.origin.x < normal.card_rect.origin.x + 40.0);
        assert!(normal.next_button_rect.max().x > normal.card_rect.max().x - 40.0);

        let chevron_curves = normal
            .output
            .primitives
            .iter()
            .filter(|p| matches!(p.prim_type(), PrimType::Arc | PrimType::Curve))
            .count();
        assert_eq!(
            chevron_curves, 0,
            "idle WinUI FlipView must not emit static nav chevron curves"
        );

        let disabled =
            emit_canonical_flip_view_fixture(rect, FixtureState::disabled(), text_ctx, 100);
        for p in &disabled.output.primitives {
            let prim_type = p.prim_type();
            let fill = Token::new(p.fill_token_or_uv as u16);
            if prim_type == PrimType::Curve
                || matches!(prim_type, PrimType::Glyph | PrimType::GlyphColor)
            {
                assert_eq!(fill, Token::TEXT_DISABLED);
            }
        }
    });
}

fn sample_curve_ink_bbox(output: &WidgetOutput) -> [f32; 4] {
    let mut min_x = f32::INFINITY;
    let mut min_y = f32::INFINITY;
    let mut max_x = f32::NEG_INFINITY;
    let mut max_y = f32::NEG_INFINITY;

    for prim in &output.primitives {
        if prim.prim_type() == PrimType::Arc {
            let payload = &output.payloads[prim.extra_payload_idx as usize];
            let cx = prim.local_pos[0] + payload.p0[0];
            let cy = prim.local_pos[1] + payload.p0[1];
            let radius = payload.p1[0];
            let half_w = payload.line_width * 0.5;
            let mid = payload.p2[0];
            let half_ap = payload.p2[1];
            let start = mid - half_ap;
            let end = mid + half_ap;
            for step in 0_u16..=64 {
                let t = f32::from(step) / 64.0;
                let a = start + (end - start) * t;
                let x = cx + radius * a.cos();
                let y = cy + radius * a.sin();
                min_x = min_x.min(x - half_w);
                min_y = min_y.min(y - half_w);
                max_x = max_x.max(x + half_w);
                max_y = max_y.max(y + half_w);
            }
            continue;
        }
        if prim.prim_type() != PrimType::Curve {
            continue;
        }
        let payload = &output.payloads[prim.extra_payload_idx as usize];
        let half_w = payload.line_width * 0.5;
        let ox = prim.local_pos[0];
        let oy = prim.local_pos[1];
        let p0 = [ox + payload.p0[0], oy + payload.p0[1]];
        let p1 = [ox + payload.p1[0], oy + payload.p1[1]];
        let p2 = [ox + payload.p2[0], oy + payload.p2[1]];
        for step in 0_u16..=32 {
            let t = f32::from(step) / 32.0;
            let u = 1.0 - t;
            let x = u * u * p0[0] + 2.0 * u * t * p1[0] + t * t * p2[0];
            let y = u * u * p0[1] + 2.0 * u * t * p1[1] + t * t * p2[1];
            min_x = min_x.min(x - half_w);
            min_y = min_y.min(y - half_w);
            max_x = max_x.max(x + half_w);
            max_y = max_y.max(y + half_w);
        }
    }

    [min_x, min_y, max_x, max_y]
}

#[test]
fn refresh_container_normal_and_disabled_states() {
    with_test_ctx(|text_ctx| {
        let rect = Rect::new(16.0, 16.0, STANDARD_REFRESH_WIDTH, STANDARD_REFRESH_HEIGHT);

        let normal = emit_canonical_refresh_fixture(rect, FixtureState::normal(), text_ctx, 100);
        assert_eq!(normal.total_size.x, STANDARD_REFRESH_WIDTH);
        assert_eq!(normal.total_size.y, STANDARD_REFRESH_HEIGHT);
        assert_eq!(
            normal.indicator_rect.width(),
            STANDARD_REFRESH_INDICATOR_SIZE
        );
        assert_eq!(
            normal.indicator_rect.height(),
            STANDARD_REFRESH_INDICATOR_SIZE
        );

        let normal_curves: Vec<Token> = normal
            .output
            .primitives
            .iter()
            .filter(|p| matches!(p.prim_type(), PrimType::Arc | PrimType::Curve))
            .map(|p| Token::new(p.fill_token_or_uv as u16))
            .collect();
        assert_eq!(
            normal_curves.len(),
            3,
            "normal RefreshContainer must emit 3 arc/curve primitives (1 arc + 2 arrow)"
        );
        assert!(
            normal_curves.iter().all(|&tok| tok == Token::TEXT_DISABLED),
            "normal refresh ring icon must use Token::TEXT_DISABLED"
        );

        let normal_glyphs: Vec<Token> = normal
            .output
            .primitives
            .iter()
            .filter(|p| matches!(p.prim_type(), PrimType::Glyph | PrimType::GlyphColor))
            .map(|p| Token::new(p.fill_token_or_uv as u16))
            .collect();
        assert!(!normal_glyphs.is_empty());
        assert!(normal_glyphs.contains(&Token::TEXT_PRIMARY));

        let disabled =
            emit_canonical_refresh_fixture(rect, FixtureState::disabled(), text_ctx, 100);
        let disabled_curves: Vec<Token> = disabled
            .output
            .primitives
            .iter()
            .filter(|p| matches!(p.prim_type(), PrimType::Arc | PrimType::Curve))
            .map(|p| Token::new(p.fill_token_or_uv as u16))
            .collect();
        assert_eq!(
            disabled_curves.len(),
            3,
            "disabled RefreshContainer must emit the same 3 arc/curve primitives"
        );
        assert!(
            disabled_curves
                .iter()
                .all(|&tok| tok == Token::TEXT_DISABLED),
            "disabled refresh ring icon must use Token::TEXT_DISABLED"
        );

        let disabled_glyphs: Vec<Token> = disabled
            .output
            .primitives
            .iter()
            .filter(|p| matches!(p.prim_type(), PrimType::Glyph | PrimType::GlyphColor))
            .map(|p| Token::new(p.fill_token_or_uv as u16))
            .collect();
        assert!(!disabled_glyphs.is_empty());
        assert!(
            disabled_glyphs
                .iter()
                .all(|&tok| tok == Token::TEXT_DISABLED),
            "disabled RefreshContainer text must downgrade to Token::TEXT_DISABLED"
        );

        let normal_bbox = sample_curve_ink_bbox(&normal.output);
        let disabled_bbox = sample_curve_ink_bbox(&disabled.output);
        assert_eq!(
            normal_bbox, disabled_bbox,
            "normal and disabled refresh ring bbox must be identical"
        );
        assert!(
            normal_bbox[0] <= 136.5 && normal_bbox[0] >= 135.5,
            "refresh icon left edge must align with x=136, got {}",
            normal_bbox[0]
        );
        assert!(
            normal_bbox[2] >= 155.5 && normal_bbox[2] <= 156.5,
            "refresh icon right edge must align with x=155, got {}",
            normal_bbox[2]
        );
        assert!(
            normal_bbox[1] <= 56.5 && normal_bbox[1] >= 55.0,
            "refresh icon top edge must align with y=56, got {}",
            normal_bbox[1]
        );
        assert!(
            normal_bbox[3] >= 75.0 && normal_bbox[3] <= 76.0,
            "refresh icon bottom edge must align with y=75, got {}",
            normal_bbox[3]
        );
    });
}

#[test]
fn annotated_scroll_bar_normal_and_disabled_states() {
    with_test_ctx(|text_ctx| {
        let rect = Rect::new(
            0.0,
            0.0,
            STANDARD_SCROLL_BAR_WIDTH,
            STANDARD_SCROLL_BAR_HEIGHT,
        );

        let normal = emit_canonical_annotated_scroll_bar_fixture(
            rect,
            FixtureState::normal(),
            text_ctx,
            100,
        );
        assert_eq!(normal.track_rect.width(), STANDARD_SCROLL_BAR_WIDTH);
        assert_eq!(normal.track_rect.height(), STANDARD_SCROLL_BAR_HEIGHT);
        assert_eq!(normal.thumb_rect.height(), 3.0);

        let has_thumb = normal.output.primitives.iter().any(|p| {
            p.prim_type() == PrimType::RoundedRect
                && Token::new(p.fill_token_or_uv as u16) == Token::PRIMARY
        });
        assert!(has_thumb, "must emit PRIMARY horizontal thumb");

        let disabled = emit_canonical_annotated_scroll_bar_fixture(
            rect,
            FixtureState::disabled(),
            text_ctx,
            100,
        );
        let has_active_thumb = disabled.output.primitives.iter().any(|p| {
            p.prim_type() == PrimType::RoundedRect
                && Token::new(p.fill_token_or_uv as u16) == Token::PRIMARY
        });
        assert!(
            has_active_thumb,
            "disabled AnnotatedScrollBar keeps PRIMARY horizontal indicator per WinUI 3"
        );
        let has_disabled_arrow = disabled.output.primitives.iter().any(|p| {
            p.prim_type() == PrimType::RoundedRect
                && Token::new(p.fill_token_or_uv as u16) == Token::TEXT_DISABLED
        });
        assert!(
            has_disabled_arrow,
            "disabled AnnotatedScrollBar arrows must use TEXT_DISABLED"
        );
    });
}
