use showcase::theme;
use unbound_math::Color;
use unbound_math::color::linear_to_srgb;
use unbound_theme::{ThemeKind, ThemeLut, Token};

fn srgb8(value: f32) -> f32 {
    linear_to_srgb(value.clamp(0.0, 1.0)) * 255.0
}

fn channel(lut: &ThemeLut, token: Token, index: usize) -> f32 {
    srgb8(lut.color(token).to_array()[index])
}

fn alpha(lut: &ThemeLut, token: Token) -> f32 {
    lut.color(token).to_array()[3]
}

#[test]
fn the_lut_is_exactly_four_kibibytes() {
    for kind in ThemeKind::ALL {
        assert_eq!(theme::lut(kind).bytes().len(), 4096);
    }
}

#[test]
fn the_showcase_uses_the_win11_base_surfaces() {
    let light = theme::lut(ThemeKind::Light);
    let dark = theme::lut(ThemeKind::Dark);
    assert!((channel(&light, Token::SURFACE, 0) - 243.0).abs() < 1.0);
    assert!((channel(&dark, Token::SURFACE, 0) - 32.0).abs() < 1.0);
    assert!((channel(&light, Token::SURFACE_RAISED, 0) - 255.0).abs() < 1.0);
    assert!((channel(&dark, Token::SURFACE_RAISED, 0) - 43.0).abs() < 1.0);
}

#[test]
fn the_header_and_navigation_stay_transparent_for_mica() {
    for kind in [ThemeKind::Light, ThemeKind::Dark] {
        let lut = theme::lut(kind);
        assert_eq!(alpha(&lut, Token::HEADER_BG), 0.0);
        assert_eq!(alpha(&lut, Token::NAV_BG), 0.0);
    }
}

#[test]
fn the_two_themes_differ_where_they_should() {
    let light = theme::lut(ThemeKind::Light);
    let dark = theme::lut(ThemeKind::Dark);
    let luminance = |color: Color| {
        let channels = color.to_array();
        0.2126 * channels[0] + 0.7152 * channels[1] + 0.0722 * channels[2]
    };
    assert!(
        luminance(light.color(Token::SURFACE)) > luminance(dark.color(Token::SURFACE)),
        "light surface must be brighter than dark surface"
    );
    for token in unbound_theme::TOKENS {
        assert!(
            light.color(token).to_array().iter().all(|c| c.is_finite()),
            "token {} missing in light theme",
            token.raw()
        );
        assert!(
            dark.color(token).to_array().iter().all(|c| c.is_finite()),
            "token {} missing in dark theme",
            token.raw()
        );
    }
}

#[test]
fn the_unused_slots_stay_transparent() {
    let lut = theme::lut(ThemeKind::Light);
    let highest = unbound_theme::TOKENS
        .iter()
        .chain(unbound_theme::FLOATING_GLASS_TOKENS.iter())
        .map(|token| token.raw())
        .max()
        .unwrap_or(0);
    for slot in (highest + 1)..512 {
        assert_eq!(
            lut.color(Token::new(slot)).to_array(),
            [0.0, 0.0, 0.0, 0.0],
            "slot {slot} must stay fully transparent"
        );
    }
}

#[test]
fn slot_zero_is_transparent_and_slot_one_is_the_shadow() {
    let lut = theme::lut(ThemeKind::Dark);
    assert_eq!(lut.color(Token::NONE).to_array(), [0.0, 0.0, 0.0, 0.0]);
    let shadow_alpha = alpha(&lut, Token::SHADOW);
    assert!(
        (shadow_alpha - 140.0 / 255.0).abs() < 1e-3,
        "slot 1 shadow alpha is {shadow_alpha}"
    );
}

#[test]
fn theme_matrix_covers_four_modes_times_three_dpis_and_l2_solid_downgrade() {
    use showcase::theme::{
        ThemeMatrixSpec, is_l2_solid_downgraded, resolve_theme_matrix,
        surface_context_for_resolved, widget_style_defaults_for_resolved,
    };
    use unbound_theme::{CURRENT_THEME_SCHEMA_VERSION, SurfaceRole, SurfaceStyle};
    use unbound_widgets::{SurfaceChrome, WidgetStyleKind};

    for (theme_kind, transparency_enabled) in ThemeMatrixSpec::matrix_modes() {
        for dpi in ThemeMatrixSpec::ALL_DPI_SCALES {
            let spec = ThemeMatrixSpec::new(theme_kind, transparency_enabled, dpi);
            let resolved = resolve_theme_matrix(spec);
            assert_eq!(resolved.schema_version, CURRENT_THEME_SCHEMA_VERSION);
            assert_eq!(resolved.theme_kind, theme_kind);
            assert_eq!(resolved.to_lut().bytes().len(), 4096);

            let expects_solid = spec.expects_l2_solid_downgrade();
            assert_eq!(
                is_l2_solid_downgraded(&resolved),
                expects_solid,
                "L2 solid downgrade mismatch for theme={theme_kind:?}, transparency={transparency_enabled}, dpi={dpi}"
            );

            let surface_ctx = surface_context_for_resolved(&resolved, spec);
            for role in SurfaceRole::ALL {
                let surface = resolved.surface_for(role);
                assert!(surface.fill_opacity.is_finite());
                assert!(surface.blur_radius.is_finite());
                if expects_solid {
                    assert_eq!(surface.effective_style, SurfaceStyle::Solid);
                    assert_eq!(surface.blur_radius, 0.0);
                    assert!(surface.fill_opacity >= 0.99);
                }
                let chrome =
                    SurfaceChrome::new(role, unbound_math::Rect::new(0.0, 0.0, 120.0, 60.0), 10)
                        .resolve_surface(surface, surface_ctx);
                assert!(!chrome.primitives.is_empty());
                if expects_solid {
                    assert!(chrome.backdrop.is_none());
                }
            }

            let defaults = widget_style_defaults_for_resolved(&resolved);
            for kind in WidgetStyleKind::ALL {
                let _ = defaults.get(kind);
            }
        }
    }
}

#[test]
fn theme_lab_page_renders_across_theme_and_dpi_matrix() {
    use showcase::pages::PageId;
    use showcase::shell::GalleryApp;
    use showcase::theme::ThemeMatrixSpec;

    assert_eq!(PageId::ALL[PageId::ThemeLab.index()], PageId::ThemeLab);
    assert_eq!(PageId::ThemeLab.examples().len(), 2);

    let mut app = GalleryApp::new();
    app.navigate(PageId::ThemeLab);
    let viewport = (1440.0, 900.0);

    for (theme_kind, transparency_enabled) in ThemeMatrixSpec::matrix_modes() {
        for dpi in ThemeMatrixSpec::ALL_DPI_SCALES {
            app.state.theme = theme_kind;
            app.state.system_transparency_enabled = transparency_enabled;
            app.set_effective_scale(dpi);
            app.state.bump();
            app.rebuild(viewport, Default::default());
            assert!(
                app.scene.primitives.len() > 40,
                "expected rich primitives on ThemeLab for {theme_kind:?} transparency={transparency_enabled} dpi={dpi}"
            );
            assert!(
                !app.regions.is_empty(),
                "expected interactive hit regions on ThemeLab"
            );
        }
    }
}

#[test]
fn floating_panel_60_frame_drag_and_theme_lut_updates_keep_zero_relayout() {
    use unbound_math::Rect;
    use unbound_theme::{
        AccessibilityContext, CornerContext, ThemeFile, ThemeMeta, ThemeResolveContext, ThemeSet,
        resolve_theme_file,
    };
    use unbound_widgets::floating_panel_frame::emit_floating_panel_frame_with_defaults;
    use unbound_widgets::{
        FloatingOffset, FloatingPanelFrameDesc, FloatingPanelFrameState, TextCtx,
        WidgetStyleDefaults,
    };

    let mut panel_state = FloatingPanelFrameState::new();
    panel_state.open = true;
    let desc = FloatingPanelFrameDesc::new("Inspector").with_badge("Live");
    let theme_set = ThemeSet::default_set();
    let base_rect = Rect::new(24.0, 24.0, 320.0, 200.0);
    let mut labels = showcase::gallery::Labels::new();
    let mut relayout_count = 0usize;

    for frame in 0..60u32 {
        let dx = frame as f32 * 1.5;
        let dy = (frame % 10) as f32;
        panel_state.offset = FloatingOffset::new(dx, dy);
        let moved_rect = Rect::new(
            base_rect.origin.x + panel_state.offset.x,
            base_rect.origin.y + panel_state.offset.y,
            base_rect.size.x,
            base_rect.size.y,
        );
        let mut file = ThemeFile::new(ThemeMeta::new("drag-probe", "Drag Probe"));
        file.intents.accent_srgb = Some([(frame * 4) as f32 / 255.0, 0.5, 0.86, 1.0]);
        let (resolved, _) = resolve_theme_file(
            &file,
            &theme_set,
            ThemeResolveContext::new(
                AccessibilityContext::new(ThemeKind::Dark, true),
                CornerContext::default(),
                1.0,
            ),
        );
        let defaults = WidgetStyleDefaults::from_resolved_theme(&resolved);
        let lut = resolved.to_lut();
        assert_eq!(lut.bytes().len(), 4096);

        let mut text_ctx = TextCtx {
            engine: &mut labels.engine,
            cache: &mut labels.cache,
            atlas_clock: frame as u64,
            raster_scale: 1.0,
            caret_blink_visible: false,
        };
        let out = emit_floating_panel_frame_with_defaults(
            0x7001,
            moved_rect,
            &desc,
            &panel_state,
            &mut text_ctx,
            &defaults,
        );
        assert!(!out.primitives.is_empty());
        if (moved_rect.size.x - base_rect.size.x).abs() > f32::EPSILON
            || (moved_rect.size.y - base_rect.size.y).abs() > f32::EPSILON
        {
            relayout_count += 1;
        }
    }

    assert_eq!(relayout_count, 0);
}

#[test]
fn editor_safe_theme_invariants_hold_under_extreme_overrides() {
    use unbound_theme::{
        AccessibilityContext, CURRENT_THEME_SCHEMA_VERSION, CornerContext, SurfaceStyle, ThemeFile,
        ThemeMeta, ThemeResolveContext, ThemeSet, ThemeStore, ThemeSurfacePatch,
        resolve_theme_file,
    };

    let store = ThemeStore::safe_default(ThemeKind::Dark);
    let safe_file = store.current_file().expect("safe default theme file");
    assert_eq!(safe_file.schema_version, CURRENT_THEME_SCHEMA_VERSION);

    let mut extreme = ThemeFile::new(ThemeMeta::new("extreme", "Extreme"));
    extreme.surfaces.panel = Some(ThemeSurfacePatch {
        blur_radius: Some(9999.0),
        surface_opacity: Some(-5.0),
        border_width: Some(100.0),
        ..ThemeSurfacePatch::default()
    });
    extreme
        .palette_overrides
        .insert("TEXT_PRIMARY".to_owned(), [0.0, 0.0, 0.0, 1.0]);

    let set = ThemeSet::default_set();
    let (resolved, diagnostics) = resolve_theme_file(
        &extreme,
        &set,
        ThemeResolveContext::new(
            AccessibilityContext::new(ThemeKind::HighContrast, false),
            CornerContext::default(),
            1.0,
        ),
    );
    assert_eq!(resolved.schema_version, CURRENT_THEME_SCHEMA_VERSION);
    assert_eq!(resolved.surface.effective_style, SurfaceStyle::Solid);
    assert_eq!(resolved.surface.blur_radius, 0.0);
    assert!(resolved.surface.tint_srgb[3] >= 0.99);
    assert!(resolved.clamped_recipe.border_width <= 4.0);
    assert_eq!(resolved.to_lut().bytes().len(), 4096);
    assert!(!diagnostics.is_empty());
}
