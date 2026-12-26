use unbound_text::{
    CapabilityStatus, EmojiFallback, EmojiPresentation, GlyphCache, GlyphKey, InvalidationTier,
    PhaseMode, TextCapabilities, TextEngine, TextRenderSettings, TextStyle,
};

use super::ENV_MUTEX;

#[test]
fn emoji_presentation_triggers_bitmap_invalidation() {
    let _guard = ENV_MUTEX.lock().unwrap_or_else(|p| p.into_inner());
    let mut engine = TextEngine::new();
    let mut cache = GlyphCache::new();

    let mut settings = cache.settings().clone();

    assert_eq!(settings.emoji_presentation, EmojiPresentation::Color);

    settings.emoji_presentation = EmojiPresentation::Mono;

    let tier = cache.apply_settings(&settings, Some(&mut engine));

    assert_eq!(
        tier,
        InvalidationTier::Bitmap,
        "switching emoji presentation must trigger Bitmap tier invalidation"
    );
}

#[test]
fn emoji_cache_key_includes_presentation_and_palette() {
    let key_color =
        GlyphKey::styled_with_mode(1, 16.0, 0, false, 0, 400, false, PhaseMode::Eight, 0, 0);
    let key_mono =
        GlyphKey::styled_with_mode(1, 16.0, 0, false, 0, 400, false, PhaseMode::Eight, 1, 0);
    let key_palette1 =
        GlyphKey::styled_with_mode(1, 16.0, 0, false, 0, 400, false, PhaseMode::Eight, 0, 1);

    assert_ne!(
        key_color, key_mono,
        "color and mono presentations must produce different GlyphKeys"
    );
    assert_ne!(
        key_color, key_palette1,
        "different palette indices must produce different GlyphKeys"
    );
}

#[test]
fn emoji_glyph_color_flag_and_atlas_allocation() {
    let _guard = ENV_MUTEX.lock().unwrap_or_else(|p| p.into_inner());
    let mut engine = TextEngine::new();
    let mut cache = GlyphCache::new();

    let style = TextStyle {
        font_size: 20.0,
        ..Default::default()
    };

    let mut settings = cache.settings().clone();
    settings.emoji_presentation = EmojiPresentation::Color;
    cache.apply_settings(&settings, Some(&mut engine));

    let shaped_color = engine.shape("🚀", &style);
    let quads_color = cache.quads_for(
        &mut engine,
        &shaped_color,
        unbound_math::Vec2::ZERO,
        400,
        false,
    );

    if let Some(quad) = quads_color.first() {
        if quad.rect.size.x > 0.0 && quad.rect.size.y > 0.0 {
            #[cfg(windows)]
            assert!(
                quad.color,
                "emoji glyph in color mode must have color == true"
            );
            #[cfg(not(windows))]
            if unbound_text::TextCapabilities::probe()
                .color_glyphs
                .is_available()
                && cache.atlas.has_rgba()
            {
                assert!(
                    quad.color,
                    "emoji glyph in color mode must have color == true"
                );
            }
        }
    }

    settings.emoji_presentation = EmojiPresentation::Mono;
    cache.apply_settings(&settings, Some(&mut engine));

    let shaped_mono = engine.shape("🚀", &style);
    let quads_mono = cache.quads_for(
        &mut engine,
        &shaped_mono,
        unbound_math::Vec2::ZERO,
        400,
        false,
    );

    if let Some(quad) = quads_mono.first() {
        if quad.rect.size.x > 0.0 && quad.rect.size.y > 0.0 {
            assert!(
                !quad.color,
                "emoji glyph in mono mode must have color == false"
            );
        }
    }
}

#[test]
fn emoji_color_directwrite_capability_tracks_directwrite() {
    let caps = TextCapabilities::probe();
    match caps.color_directwrite {
        CapabilityStatus::Available => {
            assert_eq!(
                caps.directwrite,
                CapabilityStatus::Available,
                "color traversal cannot be available without DirectWrite"
            );
            assert!(
                caps.color_glyphs.is_available(),
                "an available color path must make color glyphs available"
            );
        }
        CapabilityStatus::Unavailable(reason) => {
            assert_eq!(
                reason, "DirectWrite initialization failed",
                "the only remaining reason is a failed factory init"
            );
        }
        CapabilityStatus::NotCompiled => {
            #[cfg(all(windows, feature = "backend-directwrite"))]
            panic!("color traversal must be compiled on windows");
        }
    }
}

#[test]
fn emoji_color_glyphs_available_without_swash() {
    let caps = TextCapabilities::probe();
    if cfg!(feature = "backend-swash") {
        assert_eq!(caps.color_glyphs, CapabilityStatus::Available);
    } else if caps.color_directwrite.is_available() {
        assert_eq!(
            caps.color_glyphs,
            CapabilityStatus::Available,
            "DirectWrite color traversal alone must unlock color glyphs"
        );
    } else {
        assert!(!caps.color_glyphs.is_available());
    }
}

#[test]
fn emoji_fallback_default_follows_build_capability() {
    let caps = TextCapabilities::probe();
    let settings = TextRenderSettings::default();
    if !caps.cosmic.is_available() {
        assert_eq!(
            settings.emoji_fallback,
            EmojiFallback::Mono,
            "a build without swash must default to the mono silhouette"
        );
    }
}
