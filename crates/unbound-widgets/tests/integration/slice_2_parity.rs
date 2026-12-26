use unbound_gpu::data::PrimType;
use unbound_math::Rect;
use unbound_text::{GlyphCache, TextEngine};
use unbound_theme::Token;
use unbound_widgets::slot_fixture::{
    CANONICAL_COMMAND_ITEMS, CANONICAL_MENU_ITEMS, CANONICAL_PATH_ITEMS, CANONICAL_PIPS_COUNT,
    CANONICAL_PIPS_SELECTED_INDEX, CANONICAL_TAB_ITEMS, FixtureState, STANDARD_PILL_HEIGHT,
    STANDARD_PILL_WIDTH, emit_canonical_command_bar_fixture, emit_canonical_menu_bar_fixture,
    emit_canonical_path_fixture, emit_canonical_pips_pager_fixture,
    emit_canonical_segmented_fixture, emit_canonical_tab_view_fixture,
    emit_canonical_title_bar_fixture,
};
use unbound_widgets::{
    ControlState, FluentIcon, NavigationViewDesc, NavigationViewItem, NavigationViewMenuItem,
    NavigationViewPaneDisplayMode, NavigationViewState, TextCtx, emit_navigation_view,
};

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
fn breadcrumb_bar_normal_and_disabled_and_focused_states() {
    with_test_ctx(|text_ctx| {
        let rect = Rect::new(0.0, 0.0, 320.0, 32.0);

        let normal = emit_canonical_path_fixture(rect, FixtureState::normal(), text_ctx, 100);
        assert_eq!(normal.item_rects.len(), CANONICAL_PATH_ITEMS.len());
        assert_eq!(normal.separator_rects.len(), CANONICAL_PATH_ITEMS.len() - 1);
        assert_eq!(normal.total_size.y, 32.0);

        let glyph_tokens: Vec<Token> = normal
            .output
            .primitives
            .iter()
            .filter(|p| matches!(p.prim_type(), PrimType::Glyph | PrimType::GlyphColor))
            .map(|p| Token::new(p.fill_token_or_uv as u16))
            .collect();
        assert!(!glyph_tokens.is_empty());
        for tok in &glyph_tokens {
            assert_eq!(*tok, Token::TEXT_PRIMARY);
        }

        let focused = emit_canonical_path_fixture(
            rect,
            FixtureState::focused().with_selected(2),
            text_ctx,
            100,
        );
        assert!(
            focused.output.focus_visual.is_some(),
            "focused BreadcrumbBar must emit focus visual"
        );

        let disabled = emit_canonical_path_fixture(rect, FixtureState::disabled(), text_ctx, 100);
        let disabled_tokens: Vec<Token> = disabled
            .output
            .primitives
            .iter()
            .filter(|p| matches!(p.prim_type(), PrimType::Glyph | PrimType::GlyphColor))
            .map(|p| Token::new(p.fill_token_or_uv as u16))
            .collect();
        assert!(!disabled_tokens.is_empty());
        assert!(
            disabled_tokens.contains(&Token::TEXT_DISABLED),
            "ancestor items must downgrade to TEXT_DISABLED when disabled"
        );
        assert!(
            disabled_tokens.contains(&Token::TEXT_PRIMARY),
            "last item and separators keep TEXT_PRIMARY when disabled"
        );
        assert!(
            disabled_tokens
                .iter()
                .all(|t| matches!(*t, Token::TEXT_DISABLED | Token::TEXT_PRIMARY)),
            "disabled state must only emit TEXT_DISABLED or TEXT_PRIMARY"
        );
    });
}

#[test]
fn selector_bar_normal_and_disabled_states() {
    with_test_ctx(|text_ctx| {
        let rect = Rect::new(0.0, 0.0, 320.0, 40.0);

        let normal = emit_canonical_segmented_fixture(
            rect,
            FixtureState::normal().with_selected(1),
            text_ctx,
            100,
        );
        let has_accent_pill = normal.primitives.iter().any(|p| {
            p.prim_type() == PrimType::RoundedRect
                && p.fill_token_or_uv as u16 == Token::PRIMARY.raw()
                && (p.size[0] - STANDARD_PILL_WIDTH).abs() < 1e-2
                && (p.size[1] - STANDARD_PILL_HEIGHT).abs() < 1e-2
        });
        assert!(
            has_accent_pill,
            "normal SelectorBar must have selection pill"
        );

        let disabled = emit_canonical_segmented_fixture(
            rect,
            FixtureState::disabled().with_selected(1),
            text_ctx,
            100,
        );
        let has_disabled_pill = disabled.primitives.iter().any(|p| {
            p.prim_type() == PrimType::RoundedRect
                && p.fill_token_or_uv as u16 == Token::PRIMARY.raw()
        });
        assert!(
            !has_disabled_pill,
            "disabled SelectorBar must suppress pill"
        );

        let glyph_tokens: Vec<Token> = disabled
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
fn pips_pager_normal_and_disabled_and_focused_states() {
    let rect = Rect::new(0.0, 0.0, 320.0, 32.0);

    let normal = emit_canonical_pips_pager_fixture(rect, FixtureState::normal(), 100);
    assert_eq!(normal.pip_rects.len(), CANONICAL_PIPS_COUNT);
    assert_eq!(normal.selected_index, CANONICAL_PIPS_SELECTED_INDEX);

    let circles: Vec<&unbound_gpu::data::GpuPrimitiveInstance> = normal
        .output
        .primitives
        .iter()
        .filter(|p| p.prim_type() == PrimType::RoundedRect)
        .collect();
    assert_eq!(circles.len(), CANONICAL_PIPS_COUNT);

    let focused = emit_canonical_pips_pager_fixture(rect, FixtureState::focused(), 100);
    assert!(
        focused.output.focus_visual.is_some(),
        "focused PipsPager must emit focus visual"
    );

    let disabled = emit_canonical_pips_pager_fixture(rect, FixtureState::disabled(), 100);
    for p in &disabled.output.primitives {
        if p.prim_type() == PrimType::RoundedRect {
            assert_eq!(
                p.fill_token_or_uv as u16,
                Token::SLIDER_TRACK_DISABLED.raw()
            );
        }
    }
}

#[test]
fn command_bar_normal_and_disabled_and_focused_states() {
    with_test_ctx(|text_ctx| {
        let rect = Rect::new(0.0, 0.0, 320.0, 48.0);

        let normal =
            emit_canonical_command_bar_fixture(rect, FixtureState::normal(), text_ctx, 100);
        assert_eq!(normal.button_rects.len(), CANONICAL_COMMAND_ITEMS.len());
        assert_eq!(normal.total_size.y, 48.0);

        let focused =
            emit_canonical_command_bar_fixture(rect, FixtureState::focused(), text_ctx, 100);
        assert!(
            focused.output.focus_visual.is_some(),
            "focused CommandBar must emit focus visual"
        );

        let disabled =
            emit_canonical_command_bar_fixture(rect, FixtureState::disabled(), text_ctx, 100);
        let icon_tokens: Vec<Token> = disabled
            .output
            .primitives
            .iter()
            .map(|p| Token::new(p.fill_token_or_uv as u16))
            .chain(
                disabled
                    .output
                    .icons
                    .iter()
                    .map(|c| c.options.effective_color()),
            )
            .collect();
        assert!(icon_tokens.contains(&Token::TEXT_DISABLED));
        assert!(!icon_tokens.contains(&Token::TEXT_PRIMARY));
    });
}

#[test]
fn menu_bar_normal_and_disabled_and_focused_states() {
    with_test_ctx(|text_ctx| {
        let rect = Rect::new(0.0, 0.0, 320.0, 40.0);

        let normal = emit_canonical_menu_bar_fixture(rect, FixtureState::normal(), text_ctx, 100);
        assert_eq!(normal.item_rects.len(), CANONICAL_MENU_ITEMS.len());
        assert_eq!(normal.total_size.y, 40.0);

        let focused = emit_canonical_menu_bar_fixture(rect, FixtureState::focused(), text_ctx, 100);
        assert!(
            focused.output.focus_visual.is_some(),
            "focused MenuBar must emit focus visual"
        );

        let disabled =
            emit_canonical_menu_bar_fixture(rect, FixtureState::disabled(), text_ctx, 100);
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
fn title_bar_normal_and_disabled_and_focused_states() {
    with_test_ctx(|text_ctx| {
        let rect = Rect::new(0.0, 0.0, 420.0, 32.0);

        let normal = emit_canonical_title_bar_fixture(rect, FixtureState::normal(), text_ctx, 100);
        assert_eq!(normal.caption_rects.len(), 3);
        assert_eq!(normal.total_size.y, 32.0);
        assert!(normal.title_rect.width() > 0.0);
        assert!(normal.subtitle_rect.width() > 0.0);

        let normal_state = FixtureState::from_control_state(
            unbound_widgets::ControlState {
                focused: false,
                disabled: false,
                ..Default::default()
            },
            false,
        );
        assert!(
            !normal_state.focused,
            "TitleBar normal state must not be forced to focused"
        );

        let focused_state = FixtureState::from_control_state(
            unbound_widgets::ControlState {
                focused: true,
                disabled: false,
                ..Default::default()
            },
            false,
        );
        assert!(
            focused_state.focused,
            "TitleBar focused state must preserve focused flag"
        );

        let disabled =
            emit_canonical_title_bar_fixture(rect, FixtureState::disabled(), text_ctx, 100);
        let glyph_tokens: Vec<Token> = disabled
            .output
            .primitives
            .iter()
            .filter(|p| matches!(p.prim_type(), PrimType::Glyph | PrimType::GlyphColor))
            .map(|p| Token::new(p.fill_token_or_uv as u16))
            .collect();
        assert!(!glyph_tokens.is_empty());
        for tok in glyph_tokens {
            assert_eq!(tok, Token::TEXT_DISABLED);
        }
    });
}

#[test]
fn navigation_view_normal_and_disabled_and_focused_states() {
    with_test_ctx(|text_ctx| {
        let rect = Rect::new(0.0, 0.0, 360.0, 280.0);
        let desc = NavigationViewDesc::new(
            rect,
            vec![
                NavigationViewMenuItem::item(
                    NavigationViewItem::new(1, "Home").with_icon(FluentIcon::Grid),
                ),
                NavigationViewMenuItem::item(
                    NavigationViewItem::new(2, "Library").with_icon(FluentIcon::Layers),
                ),
            ],
        )
        .pane_display_mode(NavigationViewPaneDisplayMode::Left)
        .selected_item(Some(1));
        let mut nav_state = NavigationViewState::from_desc(&desc);
        nav_state.set_animations_enabled(false, &desc);

        let normal =
            emit_navigation_view(100, &desc, ControlState::default(), &nav_state, text_ctx);
        assert!(normal.layout.rows.len() >= 3);

        let focused = emit_navigation_view(
            100,
            &desc,
            ControlState {
                focused: true,
                focus_visible: true,
                ..ControlState::default()
            },
            &nav_state,
            text_ctx,
        );
        assert!(focused.output.focus_visual.is_some());

        let disabled = emit_navigation_view(
            100,
            &desc,
            ControlState {
                disabled: true,
                ..ControlState::default()
            },
            &nav_state,
            text_ctx,
        );
        assert_eq!(
            disabled.output.primitives.len(),
            normal.output.primitives.len()
        );
    });
}

#[test]
fn tab_view_normal_and_disabled_and_focused_states() {
    with_test_ctx(|text_ctx| {
        let rect = Rect::new(0.0, 0.0, 360.0, 120.0);

        let normal = emit_canonical_tab_view_fixture(rect, FixtureState::normal(), text_ctx, 100);
        assert_eq!(normal.tab_rects.len(), CANONICAL_TAB_ITEMS.len());
        assert!(normal.content_rect.width() > 0.0);

        let focused = emit_canonical_tab_view_fixture(rect, FixtureState::focused(), text_ctx, 100);
        assert!(
            focused.output.focus_visual.is_some(),
            "focused TabView must emit focus visual"
        );

        let disabled =
            emit_canonical_tab_view_fixture(rect, FixtureState::disabled(), text_ctx, 100);
        let glyph_tokens: Vec<Token> = disabled
            .output
            .primitives
            .iter()
            .filter(|p| matches!(p.prim_type(), PrimType::Glyph | PrimType::GlyphColor))
            .map(|p| Token::new(p.fill_token_or_uv as u16))
            .collect();
        assert!(!glyph_tokens.is_empty());
        for tok in glyph_tokens {
            assert_eq!(tok, Token::TEXT_DISABLED);
        }
    });
}
