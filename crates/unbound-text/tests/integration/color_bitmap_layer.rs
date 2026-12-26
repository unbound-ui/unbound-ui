use unbound_math::Vec2;
use unbound_text::{
    AtlasTarget, DirectWriteRasterizer, EmojiPresentation, GlyphCache, TextEngine, TextStyle,
};

fn chroma_ratio(data: &[u8]) -> f32 {
    let mut opaque = 0usize;
    let mut colored = 0usize;
    for px in data.chunks_exact(4) {
        if px[3] < 32 {
            continue;
        }
        opaque += 1;
        let max = px[0].max(px[1]).max(px[2]);
        let min = px[0].min(px[1]).min(px[2]);
        if max - min > 8 {
            colored += 1;
        }
    }
    if opaque == 0 {
        0.0
    } else {
        colored as f32 / opaque as f32
    }
}

#[test]
fn bitmap_color_layer_composites_when_a_bitmap_font_is_installed() {
    let Some(rasterizer) = DirectWriteRasterizer::new() else {
        eprintln!("SKIP: DirectWrite is not available in this environment");
        return;
    };
    let Some(family) = rasterizer.find_bitmap_color_family() else {
        eprintln!(
            "SKIP: no bitmap color font (CBDT/PNG/JPEG) is installed; \
             the system fonts here only carry COLR vector layers"
        );
        return;
    };
    eprintln!("bitmap color font found: {family}");

    let mut engine = TextEngine::new();
    let mut cache = GlyphCache::new();
    let mut settings = cache.settings().clone();
    settings.emoji_presentation = EmojiPresentation::Color;
    cache.apply_settings(&settings, Some(&mut engine));

    let style = TextStyle {
        font_size: 32.0,
        family: Some(family.clone()),
        ..Default::default()
    };
    let shaped = engine.shape("\u{1F600}", &style);
    if shaped.glyphs.is_empty() {
        eprintln!("SKIP: {family} does not cover U+1F600");
        return;
    }

    let quads = cache.quads_for(&mut engine, &shaped, Vec2::ZERO, 400, false);
    assert!(!quads.is_empty(), "the bitmap cluster must emit a quad");
    assert!(
        quads.iter().any(|q| q.color),
        "a bitmap color layer must land in the RGBA atlas"
    );

    let updates = cache.take_updates();
    let rgba = updates
        .iter()
        .find(|u| matches!(u.target, AtlasTarget::Color))
        .expect("a bitmap color layer must upload RGBA");
    let ratio = chroma_ratio(&rgba.data);
    assert!(
        ratio > 0.05,
        "{family}: the composited bitmap must carry real chroma, measured {ratio}"
    );

    let report = cache.report();
    assert_eq!(
        report.fallback_count, 0,
        "{family}: a composable bitmap cluster must not record a fallback: {:?}",
        report.last_fallback_reason
    );
    assert!(report.rgba_atlas_allocated);
}

#[test]
fn bitmap_color_font_probe_reports_a_result() {
    let Some(rasterizer) = DirectWriteRasterizer::new() else {
        eprintln!("SKIP: DirectWrite is not available in this environment");
        return;
    };
    match rasterizer.find_bitmap_color_family() {
        Some(family) => eprintln!("bitmap color font: {family}"),
        None => eprintln!("bitmap color font: none (COLR-only system)"),
    }
}
