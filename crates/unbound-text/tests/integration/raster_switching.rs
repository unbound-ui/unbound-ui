use unbound_math::Vec2;
#[cfg(all(windows, feature = "backend-directwrite"))]
use unbound_text::AtlasTarget;
use unbound_text::{GlyphCache, InvalidationTier, RasterBackend, TextEngine, TextStyle};

use super::ENV_MUTEX;

fn create_engine() -> TextEngine {
    TextEngine::new()
}

#[test]
fn switching_rasterizer_twenty_times_no_leak_no_growth() {
    let _guard = ENV_MUTEX.lock().unwrap_or_else(|p| p.into_inner());
    let caps = unbound_text::TextCapabilities::probe();
    if !caps.cosmic.is_available() || !caps.directwrite.is_available() {
        return;
    }
    let mut engine = create_engine();
    let mut cache = GlyphCache::new();

    let text = "The quick brown fox jumps over the lazy dog";
    let style = TextStyle::sized(14.0);

    let mut dw_settings = cache.settings().clone();
    dw_settings.raster_backend = RasterBackend::DirectWrite;

    let mut cosmic_settings = cache.settings().clone();
    cosmic_settings.raster_backend = RasterBackend::Cosmic;

    let mut initial_page_count = 0;

    for i in 0..20 {
        #[cfg_attr(not(windows), allow(unused_variables))]
        let target_backend = if i % 2 == 0 {
            RasterBackend::Cosmic
        } else {
            RasterBackend::DirectWrite
        };
        let target_settings = if i % 2 == 0 {
            &cosmic_settings
        } else {
            &dw_settings
        };

        let tier = cache.apply_settings(target_settings, Some(&mut engine));
        assert_eq!(
            tier,
            InvalidationTier::Bitmap,
            "switching backend must trigger Bitmap tier invalidation"
        );

        assert_eq!(
            cache.resident_glyphs(),
            0,
            "glyph cache must be empty immediately after switching"
        );

        let shaped = engine.shape(text, &style);
        let quads = cache.quads_for(&mut engine, &shaped, Vec2::ZERO, 400, false);
        assert!(
            !quads.is_empty(),
            "quads must be generated for test specimen"
        );

        let updates = cache.take_updates();
        assert!(
            !updates.is_empty(),
            "updates must be generated after clearing"
        );

        let r8_pages = cache.atlas.r8.page_count();
        if i == 0 {
            initial_page_count = r8_pages;
        } else {
            assert_eq!(
                r8_pages, initial_page_count,
                "atlas r8 page count must not grow across switching iterations"
            );
        }

        #[cfg(windows)]
        {
            let report = cache.report();
            assert_eq!(report.backend, target_backend);
        }
    }
}

#[cfg(windows)]
#[test]
fn switching_coverage_distribution_matches_target_backend() {
    let _guard = ENV_MUTEX.lock().unwrap_or_else(|p| p.into_inner());
    let caps = unbound_text::TextCapabilities::probe();
    if !caps.cosmic.is_available() || !caps.directwrite.is_available() {
        return;
    }
    if std::env::var("UNBOUND_TEXT_BACKEND").is_ok_and(|v| v == "cosmic") {
        return;
    }

    let mut engine = create_engine();
    let mut cache = GlyphCache::new();

    let text = "Hamburgefonstiv AXVW 0123456789";
    let style = TextStyle::sized(16.0);

    let mut dw_settings = cache.settings().clone();
    dw_settings.raster_backend = RasterBackend::DirectWrite;
    cache.apply_settings(&dw_settings, Some(&mut engine));

    let shaped_dw = engine.shape(text, &style);
    cache.quads_for(&mut engine, &shaped_dw, Vec2::new(0.25, 0.0), 400, false);

    let mut hist_dw = [0u32; 256];
    for u in cache.take_updates() {
        if u.target == AtlasTarget::Coverage {
            for &b in &u.data {
                hist_dw[b as usize] += 1;
            }
        }
    }
    let total_dw: u32 = hist_dw.iter().sum();
    assert!(total_dw > 0);
    let mid_dw: u32 = hist_dw[1..255].iter().sum();
    let ratio_dw = f64::from(mid_dw) / f64::from(total_dw);

    let mut cosmic_settings = cache.settings().clone();
    cosmic_settings.raster_backend = RasterBackend::Cosmic;
    cache.apply_settings(&cosmic_settings, Some(&mut engine));

    let shaped_cosmic = engine.shape(text, &style);
    cache.quads_for(
        &mut engine,
        &shaped_cosmic,
        Vec2::new(0.25, 0.0),
        400,
        false,
    );

    let mut hist_cosmic = [0u32; 256];
    for u in cache.take_updates() {
        if u.target == AtlasTarget::Coverage {
            for &b in &u.data {
                hist_cosmic[b as usize] += 1;
            }
        }
    }
    let total_cosmic: u32 = hist_cosmic.iter().sum();
    assert!(total_cosmic > 0);
    let mid_cosmic: u32 = hist_cosmic[1..255].iter().sum();
    let ratio_cosmic = f64::from(mid_cosmic) / f64::from(total_cosmic);

    assert!(ratio_dw > 0.10, "DirectWrite coverage must be antialiased");
    assert!(ratio_cosmic > 0.10, "Cosmic coverage must be antialiased");
    assert_ne!(
        hist_dw, hist_cosmic,
        "coverage distribution must differ between backends"
    );
}

#[cfg(all(windows, feature = "backend-directwrite"))]
#[test]
fn directwrite_init_failure_fallback_and_monotonic_counter() {
    let _guard = ENV_MUTEX.lock().unwrap_or_else(|p| p.into_inner());
    let caps = unbound_text::TextCapabilities::probe();
    if !caps.cosmic.is_available() || !caps.directwrite.is_available() {
        return;
    }
    let mut engine = create_engine();
    let mut cache = GlyphCache::with_backend(RasterBackend::Cosmic);

    let initial_fallback_count = cache.fallback_count();

    struct ForceDwInitFailGuard;
    impl Drop for ForceDwInitFailGuard {
        fn drop(&mut self) {
            // SAFETY: 测试内单线程受控清理专用环境变量。
            unsafe {
                std::env::remove_var("UNBOUND_TEXT_FORCE_DW_INIT_FAIL");
            }
        }
    }
    // SAFETY: 测试内单线程受控注入专用环境变量，并由 RAII 守卫清理。
    unsafe {
        std::env::set_var("UNBOUND_TEXT_FORCE_DW_INIT_FAIL", "1");
    }
    let _dw_fail_guard = ForceDwInitFailGuard;

    let mut dw_settings = cache.settings().clone();
    dw_settings.raster_backend = RasterBackend::DirectWrite;

    let tier = cache.apply_settings(&dw_settings, Some(&mut engine));
    assert_eq!(tier, InvalidationTier::Bitmap);

    drop(_dw_fail_guard);

    let report = cache.report();
    assert_eq!(
        report.backend,
        RasterBackend::Cosmic,
        "must fallback to Cosmic backend on init failure"
    );
    assert_eq!(
        report.fallback_count,
        initial_fallback_count + 1,
        "fallback count must increment"
    );
    assert!(
        report.last_fallback_reason.is_some(),
        "last fallback reason must be recorded"
    );
    assert!(
        report
            .last_fallback_reason
            .as_ref()
            .unwrap()
            .contains("initialization failed"),
        "reason should explain initialization failure"
    );

    cache.clear();
    let after_clear_report = cache.report();
    assert_eq!(
        after_clear_report.fallback_count,
        initial_fallback_count + 1,
        "fallback counter must not reset upon clear"
    );
}
