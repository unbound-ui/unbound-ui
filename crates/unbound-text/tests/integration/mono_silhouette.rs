use unbound_math::Vec2;
use unbound_text::{
    AtlasTarget, EmojiBackend, EmojiPresentation, GlyphCache, RasterBackend, TextEngine,
    TextRenderReport, TextStyle,
};

fn cache_with(backend: RasterBackend, presentation: EmojiPresentation) -> (TextEngine, GlyphCache) {
    let mut engine = TextEngine::new();
    let mut cache = GlyphCache::with_backend(backend);
    let mut settings = cache.settings().clone();
    settings.emoji_presentation = presentation;
    cache.apply_settings(&settings, Some(&mut engine));
    (engine, cache)
}

fn render_mono(backend: RasterBackend, text: &str) -> (Vec<u8>, u32, u32) {
    let (mut engine, mut cache) = cache_with(backend, EmojiPresentation::Mono);
    let style = TextStyle {
        font_size: 32.0,
        ..Default::default()
    };
    let shaped = engine.shape(text, &style);
    let quads = cache.quads_for(&mut engine, &shaped, Vec2::ZERO, 400, false);
    assert_eq!(quads.len(), 1, "{text} must shape into one cluster");

    let updates = cache.take_updates();
    assert!(
        updates
            .iter()
            .all(|u| matches!(u.target, AtlasTarget::Coverage)),
        "the mono path may only write the R8 atlas"
    );
    let update = updates.first().expect("mono path must upload coverage");
    (update.data.clone(), update.width, update.height)
}

fn coverage_stats(data: &[u8]) -> (f32, f32) {
    let sum: u64 = data.iter().map(|v| u64::from(*v)).sum();
    let non_zero = data.iter().filter(|v| **v > 0).count();
    let len = data.len().max(1) as f32;
    (sum as f32 / (255.0 * len), non_zero as f32 / len)
}

#[cfg(windows)]
#[test]
fn mono_presentation_draws_a_solid_silhouette_for_dark_emoji() {
    for text in ["\u{1F5A4}", "\u{1F3B1}"] {
        let (data, _, _) = render_mono(RasterBackend::default(), text);
        let (mean, non_zero) = coverage_stats(&data);
        println!("{text}: mean={mean:.3} non_zero={non_zero:.3}");
        assert!(
            mean > 0.40,
            "{text}: a base-outline silhouette must be mostly filled, \
             luminance conversion would stay near zero; mean coverage {mean}"
        );
        assert!(
            non_zero > 0.40,
            "{text}: silhouette must cover the glyph box; non-zero ratio {non_zero}"
        );
    }
}

#[test]
fn mono_bitmap_shape_matches_across_backends() {
    if !cfg!(all(windows, feature = "backend-directwrite")) || !cfg!(feature = "backend-swash") {
        return;
    }
    let (dw_data, dw_w, dw_h) = render_mono(RasterBackend::DirectWrite, "\u{1F600}");
    let (sw_data, sw_w, sw_h) = render_mono(RasterBackend::Cosmic, "\u{1F600}");

    let (dw_mean, _) = coverage_stats(&dw_data);
    let (sw_mean, _) = coverage_stats(&sw_data);
    let dw_ratio = dw_w as f32 / dw_h as f32;
    let sw_ratio = sw_w as f32 / sw_h as f32;

    println!("directwrite {dw_w}x{dw_h} mean={dw_mean:.3}; swash {sw_w}x{sw_h} mean={sw_mean:.3}");
    assert!(
        (dw_ratio - sw_ratio).abs() < 0.25,
        "silhouette aspect ratios must agree: directwrite {dw_ratio:.3}, swash {sw_ratio:.3}"
    );
    assert!(
        (dw_mean - sw_mean).abs() < 0.25,
        "silhouette fill ratios must agree: directwrite {dw_mean:.3}, swash {sw_mean:.3}"
    );
}

#[test]
fn mono_report_has_no_cross_backend_deviation() {
    let (mut engine, mut cache) = cache_with(RasterBackend::default(), EmojiPresentation::Mono);
    let style = TextStyle {
        font_size: 32.0,
        ..Default::default()
    };
    let shaped = engine.shape("\u{1F680}", &style);
    let _ = cache.quads_for(&mut engine, &shaped, Vec2::ZERO, 400, false);

    let report = cache.report();
    assert!(
        !report.rgba_atlas_allocated,
        "the mono path must not allocate the RGBA atlas"
    );
    #[cfg(windows)]
    assert_eq!(
        report.fallback_count, 0,
        "the emoji font must not record a fallback in mono mode"
    );
    #[cfg(not(windows))]
    if report.fallback_count > 0 {
        assert!(
            report
                .last_fallback_reason
                .as_deref()
                .is_some_and(|r| r.contains("no base outline")),
            "unexpected fallback in mono mode: {:?}",
            report.last_fallback_reason
        );
    }
    if cfg!(feature = "backend-swash") {
        assert_eq!(report.known_deviation, None);
    }
    assert!(
        report.emoji_path == TextRenderReport::EMOJI_PATH_SWASH_MONO
            || report.emoji_path == TextRenderReport::EMOJI_PATH_DIRECTWRITE_MONO,
        "unexpected mono path: {}",
        report.emoji_path
    );
    assert_eq!(cache.settings().emoji_backend, EmojiBackend::Follow);
}

#[test]
fn mono_bitmap_is_independent_of_emoji_fallback_policy() {
    use unbound_text::EmojiFallback;

    let render = |fallback: EmojiFallback| {
        let mut engine = TextEngine::new();
        let mut cache = GlyphCache::new();
        let mut settings = cache.settings().clone();
        settings.emoji_presentation = EmojiPresentation::Mono;
        settings.emoji_fallback = fallback;
        cache.apply_settings(&settings, Some(&mut engine));
        let style = TextStyle {
            font_size: 32.0,
            ..Default::default()
        };
        let shaped = engine.shape("\u{1F5A4}", &style);
        let _ = cache.quads_for(&mut engine, &shaped, Vec2::ZERO, 400, false);
        cache
            .take_updates()
            .into_iter()
            .find(|u| matches!(u.target, AtlasTarget::Coverage))
            .expect("mono path must upload coverage")
            .data
    };

    assert_eq!(
        render(EmojiFallback::Swash),
        render(EmojiFallback::Mono),
        "the mono bitmap must not depend on the color fallback policy"
    );
}
