use std::time::Instant;
use unbound_math::Vec2;
use unbound_text::{
    AtlasConfig, CapabilityStatus, GlyphAtlas, GlyphCache, GlyphKey, InvalidationTier, PhaseMode,
    RasterBackend, TextCapabilities, TextEngine, TextRenderSettings, TextStyle,
};

static ENV_MUTEX: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn generate_3500_cjk_characters() -> String {
    (0..3500)
        .filter_map(|i| char::from_u32(0x4E00 + i))
        .collect()
}

#[cfg(any(
    feature = "backend-swash",
    all(windows, feature = "backend-directwrite")
))]
const TYPICAL_UI_100_GLYPHS: &str = "确定 取消 应用 设置 文件 编辑 查看 帮助 搜索 窗口 终端 运行 调试 提交 0123456789 OK Cancel Save Edit Find Run Debug Status Ready!"; // lang-ok: CJK UI sample text for cold start benchmark

#[test]
fn baseline_features_matrix_isolation() {
    let caps = TextCapabilities::probe();

    #[cfg(all(windows, feature = "backend-directwrite"))]
    {
        assert_ne!(
            caps.directwrite,
            CapabilityStatus::NotCompiled,
            "DirectWrite must be compiled in when backend-directwrite is active"
        );
    }

    #[cfg(not(all(windows, feature = "backend-directwrite")))]
    {
        assert_eq!(
            caps.directwrite,
            CapabilityStatus::NotCompiled,
            "DirectWrite must be NotCompiled when backend-directwrite is disabled"
        );
    }

    #[cfg(feature = "backend-swash")]
    {
        assert_eq!(
            caps.cosmic,
            CapabilityStatus::Available,
            "Cosmic must be Available when backend-swash is active"
        );
        assert_eq!(
            caps.color_glyphs,
            CapabilityStatus::Available,
            "Color glyphs must be Available when backend-swash is active"
        );
    }

    #[cfg(not(feature = "backend-swash"))]
    {
        assert_eq!(
            caps.cosmic,
            CapabilityStatus::NotCompiled,
            "Cosmic must be NotCompiled when backend-swash is disabled"
        );
        assert_eq!(
            caps.color_glyphs,
            if caps.color_directwrite.is_available() {
                CapabilityStatus::Available
            } else {
                CapabilityStatus::NotCompiled
            },
            "color glyphs must follow the DirectWrite layer path when swash is absent"
        );
    }
}

#[test]
fn baseline_vram_peak_chinese_characters_phase_ladder() {
    let _guard = ENV_MUTEX.lock().unwrap_or_else(|p| p.into_inner());

    {
        let config = AtlasConfig {
            page_size: 2048,
            ..AtlasConfig::default()
        };
        let mut atlas = GlyphAtlas::new(config);
        let mut evicted = Vec::new();

        for glyph_id in 1..=3500u16 {
            let key = GlyphKey::styled_with_mode(
                glyph_id,
                14.0,
                0,
                false,
                1,
                400,
                false,
                PhaseMode::One,
                0,
                0,
            );
            let slot = atlas.allocate_coverage(key, 18, 18, &mut evicted);
            assert!(slot.is_some(), "allocation for 1-phase slot must succeed");
        }

        const EXPECTED_1_PHASE_BYTES: u64 = 4 * 1024 * 1024;
        assert_eq!(
            atlas.allocated_bytes(),
            EXPECTED_1_PHASE_BYTES,
            "1-phase 3500 CJK glyphs must strictly occupy 1 page (4 MiB)"
        );
        assert_eq!(
            atlas.allocated_bytes() / (4 * 1024 * 1024),
            1,
            "1-phase 3500 CJK glyphs must occupy 1 page"
        );
        assert!(
            !atlas.has_rgba(),
            "RGBA atlas must NOT be allocated for grayscale CJK text"
        );
    }

    {
        let config = AtlasConfig {
            page_size: 2048,
            ..AtlasConfig::default()
        };
        let mut atlas = GlyphAtlas::new(config);
        let mut evicted = Vec::new();

        for glyph_id in 1..=3500u16 {
            for phase in 0..4u8 {
                let key = GlyphKey::styled_with_mode(
                    glyph_id,
                    16.0,
                    phase,
                    false,
                    1,
                    400,
                    false,
                    PhaseMode::Four,
                    0,
                    0,
                );
                let slot = atlas.allocate_coverage(key, 18, 18, &mut evicted);
                assert!(slot.is_some(), "allocation for 4-phase slot must succeed");
            }
        }

        const EXPECTED_4_PHASE_BYTES: u64 = 8 * 1024 * 1024;
        assert_eq!(
            atlas.allocated_bytes(),
            EXPECTED_4_PHASE_BYTES,
            "4-phase 3500 CJK glyphs (14,000 slots) must strictly occupy 2 pages (8 MiB)"
        );
        assert_eq!(
            atlas.allocated_bytes() / (4 * 1024 * 1024),
            2,
            "4-phase 3500 CJK glyphs must occupy 2 pages"
        );
        assert!(
            !atlas.has_rgba(),
            "RGBA atlas must NOT be allocated for grayscale CJK text"
        );
    }

    {
        let config = AtlasConfig {
            page_size: 2048,
            ..AtlasConfig::default()
        };
        let mut atlas = GlyphAtlas::new(config);
        let mut evicted = Vec::new();

        for glyph_id in 1..=3500u16 {
            for phase in 0..8u8 {
                let key = GlyphKey::styled_with_mode(
                    glyph_id,
                    16.0,
                    phase,
                    false,
                    1,
                    400,
                    false,
                    PhaseMode::Eight,
                    0,
                    0,
                );
                let slot = atlas.allocate_coverage(key, 18, 18, &mut evicted);
                assert!(slot.is_some(), "allocation for 8-phase slot must succeed");
            }
        }

        const EXPECTED_8_PHASE_BYTES: u64 = 12 * 1024 * 1024;
        assert_eq!(
            atlas.allocated_bytes(),
            EXPECTED_8_PHASE_BYTES,
            "8-phase 3500 CJK glyphs (28,000 slots) must strictly occupy 3 pages (12 MiB)"
        );
        assert_eq!(
            atlas.allocated_bytes() / (4 * 1024 * 1024),
            3,
            "8-phase 3500 CJK glyphs must occupy 3 pages"
        );
        assert!(
            !atlas.has_rgba(),
            "RGBA atlas must NOT be allocated for grayscale CJK text"
        );
    }

    {
        let cjk_text = generate_3500_cjk_characters();
        let mut engine = TextEngine::new();
        let mut cache = GlyphCache::new();

        let style = TextStyle::sized(14.0);
        let shaped = engine.shape(&cjk_text, &style);
        let quads = cache.quads_for(&mut engine, &shaped, Vec2::ZERO, 400, false);

        assert!(!quads.is_empty(), "CJK quads should not be empty");
        assert!(
            !cache.atlas.has_rgba(),
            "End-to-end rendering of 3500 CJK characters must not allocate RGBA atlas"
        );
        assert!(
            !cache.report().rgba_atlas_allocated,
            "Report must show RGBA atlas is not allocated"
        );
    }
}

#[test]
fn baseline_first_frame_cold_start_latency() {
    let _guard = ENV_MUTEX.lock().unwrap_or_else(|p| p.into_inner());
    let caps = TextCapabilities::probe();
    let _ = &caps;

    {
        let mut warm_engine = TextEngine::new();
        let _ = warm_engine.shape("warmup", &TextStyle::sized(14.0));
    }

    #[cfg(all(windows, feature = "backend-directwrite"))]
    if caps.directwrite.is_available() {
        let mut dw_engine = TextEngine::new();
        let mut dw_cache = GlyphCache::with_backend(RasterBackend::DirectWrite);

        let shape_start = Instant::now();
        let shaped = dw_engine.shape(TYPICAL_UI_100_GLYPHS, &TextStyle::sized(14.0));
        let shape_elapsed = shape_start.elapsed();

        let raster_start = Instant::now();
        let quads = dw_cache.quads_for(&mut dw_engine, &shaped, Vec2::ZERO, 400, false);
        let updates = dw_cache.take_updates();
        let raster_elapsed = raster_start.elapsed();

        let total_elapsed = shape_elapsed + raster_elapsed;

        assert!(!quads.is_empty(), "DirectWrite must produce quads");
        assert!(!updates.is_empty(), "DirectWrite must emit updates");

        let shape_ms = shape_elapsed.as_secs_f64() * 1000.0;
        let raster_ms = raster_elapsed.as_secs_f64() * 1000.0;
        let total_ms = total_elapsed.as_secs_f64() * 1000.0;
        eprintln!(
            "[Benchmark Baseline] DirectWrite cold start: total {:.3} ms (shape: {:.3} ms, raster+upload: {:.3} ms; target <= 3.0 ms for raster)",
            total_ms, shape_ms, raster_ms
        );

        #[cfg(not(debug_assertions))]
        assert!(
            raster_ms <= 3.0,
            "DirectWrite rasterization and upload must be <= 3.0 ms, got {:.3} ms",
            raster_ms
        );
    }

    #[cfg(feature = "backend-swash")]
    if caps.cosmic.is_available() {
        let mut swash_engine = TextEngine::new();
        let mut swash_cache = GlyphCache::with_backend(RasterBackend::Cosmic);

        let shape_start = Instant::now();
        let shaped = swash_engine.shape(TYPICAL_UI_100_GLYPHS, &TextStyle::sized(14.0));
        let shape_elapsed = shape_start.elapsed();

        let raster_start = Instant::now();
        let quads = swash_cache.quads_for(&mut swash_engine, &shaped, Vec2::ZERO, 400, false);
        let updates = swash_cache.take_updates();
        let raster_elapsed = raster_start.elapsed();

        let total_elapsed = shape_elapsed + raster_elapsed;

        assert!(!quads.is_empty(), "Swash must produce quads");
        assert!(!updates.is_empty(), "Swash must emit updates");

        let shape_ms = shape_elapsed.as_secs_f64() * 1000.0;
        let raster_ms = raster_elapsed.as_secs_f64() * 1000.0;
        let total_ms = total_elapsed.as_secs_f64() * 1000.0;
        eprintln!(
            "[Benchmark Baseline] Swash (Cosmic) cold start: total {:.3} ms (shape: {:.3} ms, raster+upload: {:.3} ms; target <= 5.0 ms for raster)",
            total_ms, shape_ms, raster_ms
        );

        #[cfg(not(debug_assertions))]
        assert!(
            raster_ms <= 5.0,
            "Swash rasterization and upload must be <= 5.0 ms, got {:.3} ms",
            raster_ms
        );
    }
}

#[test]
fn baseline_runtime_switch_throughput_and_leak_freedom() {
    let _guard = ENV_MUTEX.lock().unwrap_or_else(|p| p.into_inner());
    let caps = TextCapabilities::probe();

    let mut engine = TextEngine::new();
    let mut cache = GlyphCache::new();

    let text = "Benchmark throughput: 100 consecutive backend switches.";
    let style = TextStyle::sized(14.0);

    let start = Instant::now();
    const SWITCH_COUNT: usize = 100;

    for i in 0..SWITCH_COUNT {
        let target_backend = if i % 2 == 0 {
            RasterBackend::DirectWrite
        } else {
            RasterBackend::Cosmic
        };

        let prev_backend = cache.backend();
        let mut settings = cache.settings().clone();
        settings.raster_backend = target_backend;

        let tier = cache.apply_settings(&settings, Some(&mut engine));

        if prev_backend != target_backend
            && caps.directwrite.is_available()
            && caps.cosmic.is_available()
        {
            assert_eq!(
                tier,
                InvalidationTier::Bitmap,
                "switching between available backends must trigger Bitmap tier"
            );
        }

        let shaped = engine.shape(text, &style);
        let quads = cache.quads_for(&mut engine, &shaped, Vec2::ZERO, 400, false);
        assert!(!quads.is_empty());
        let _ = cache.take_updates();

        assert!(
            cache.atlas.allocated_bytes() <= 4 * 1024 * 1024,
            "Memory after switch must stay within 4 MiB for short text"
        );
        assert!(
            !cache.atlas.has_rgba(),
            "Switches between backends must not leak RGBA atlas"
        );
    }

    let elapsed = start.elapsed();
    let total_ms = elapsed.as_secs_f64() * 1000.0;
    let avg_us = (elapsed.as_secs_f64() * 1_000_000.0) / SWITCH_COUNT as f64;

    eprintln!(
        "[Benchmark Baseline] 100 consecutive backend switches: total {:.3} ms, avg {:.1} µs/switch",
        total_ms, avg_us
    );

    #[cfg(not(debug_assertions))]
    assert!(
        total_ms <= 50.0,
        "100 consecutive switches must complete within 50 ms in Release mode, got {:.3} ms",
        total_ms
    );
}

#[test]
fn regression_letter_spacing_px_to_em_conversion() {
    let _guard = ENV_MUTEX.lock().unwrap_or_else(|p| p.into_inner());

    let mut engine = TextEngine::new();
    let style = TextStyle::sized(20.0);
    let sample = "ABCDE";

    let base_shape = engine.shape(sample, &style);
    let base_wrapped = engine.shape_wrapped(sample, &style, 1000.0);
    let base_laid_out = engine
        .shape_laid_out(sample, &style)
        .expect("shape_laid_out must return Some for ASCII sample");

    assert!(base_shape.glyphs.len() >= 5, "expected at least 5 glyphs");

    let old_settings = engine.settings().clone();
    let spaced_settings = TextRenderSettings {
        letter_spacing: 1.0,
        ..Default::default()
    };
    engine.apply_settings(&old_settings, &spaced_settings);

    let spaced_shape = engine.shape(sample, &style);
    let spaced_wrapped = engine.shape_wrapped(sample, &style, 1000.0);
    let spaced_laid_out = engine
        .shape_laid_out(sample, &style)
        .expect("shape_laid_out must return Some with letter_spacing");

    for (label, base, spaced) in [
        ("shape", base_shape, spaced_shape),
        ("shape_wrapped", base_wrapped, spaced_wrapped),
        ("shape_laid_out", base_laid_out, spaced_laid_out),
    ] {
        assert_eq!(
            spaced.glyphs.len(),
            base.glyphs.len(),
            "{label}: glyph count must not change with letter_spacing"
        );
        let n = base.glyphs.len() as f32;
        let width_delta = spaced.width - base.width;
        assert!(
            width_delta >= (n - 1.0) * 0.5 && width_delta <= n * 2.0,
            "{label}: 1 px letter_spacing at 20 px font_size must increase width by ~1 px/glyph (got delta={width_delta:.3}, n={n})"
        );

        for idx in 1..base.glyphs.len() {
            let x_delta = spaced.glyphs[idx].x - base.glyphs[idx].x;
            let expected_min = (idx as f32) * 0.5;
            let expected_max = (idx as f32) * 2.0;
            assert!(
                x_delta >= expected_min && x_delta <= expected_max,
                "{label}: glyph[{idx}] x delta must be ~{idx} px (not 20*{idx} px!), got {x_delta:.3}"
            );
        }
    }
}

#[test]
fn regression_text_engine_settings_isolation() {
    let _guard = ENV_MUTEX.lock().unwrap_or_else(|p| p.into_inner());

    let mut engine_a = TextEngine::new();
    let mut engine_b = TextEngine::new();
    let mut baseline_engine = TextEngine::new();

    let style = TextStyle::sized(20.0);
    let sample = "Isolation";

    let prev = engine_a.settings().clone();
    let modified = TextRenderSettings {
        letter_spacing: 2.0,
        ..Default::default()
    };
    engine_a.apply_settings(&prev, &modified);

    assert_eq!(engine_a.settings().letter_spacing, 2.0);
    assert_eq!(engine_b.settings().letter_spacing, 0.0);

    let shaped_a = engine_a.shape(sample, &style);
    let shaped_b = engine_b.shape(sample, &style);
    let shaped_baseline = baseline_engine.shape(sample, &style);

    assert!(
        shaped_a.width > shaped_b.width,
        "engine_a with 2 px letter_spacing must be wider than isolated engine_b"
    );
    assert!(
        (shaped_b.width - shaped_baseline.width).abs() < 1e-4,
        "engine_b width must remain identical to untouched baseline engine"
    );
}

#[test]
fn baseline_default_slot_padding_improves_small_glyph_density() {
    let config = AtlasConfig::default();
    assert_eq!(config.page_size, 512);
    assert_eq!(
        config.padding, 1,
        "AtlasConfig::default().padding must be 1 px per ADR-0120"
    );

    #[expect(
        deprecated,
        reason = "verify legacy GlyphCache::padding invariant remains 2 px"
    )]
    {
        let cache = GlyphCache::new();
        assert_eq!(
            cache.padding, 2,
            "GlyphCache glyph-level padding must remain 2 px"
        );
    }

    let mut atlas = GlyphAtlas::new(AtlasConfig {
        page_size: 2048,
        ..config
    });
    let mut evicted = Vec::new();
    const SINGLE_PAGE_TARGET: u16 = 11_449;
    for glyph_id in 1..=SINGLE_PAGE_TARGET {
        let key = GlyphKey::new(glyph_id, 14.0, 0, false, 1);
        let slot = atlas.allocate_coverage(key, 18, 18, &mut evicted);
        assert!(slot.is_some(), "slot {glyph_id} must fit in default atlas");
    }
    assert_eq!(
        atlas.r8.layer_count(),
        1,
        "11,449 18x18 glyphs must fit within a single 2048x2048 R8 page with 1 px slot padding"
    );
    assert_eq!(
        atlas.allocated_bytes(),
        4 * 1024 * 1024,
        "single R8 page must occupy exactly 4 MiB"
    );
}
