use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Barrier};
use std::time::{Duration, Instant};

use cosmic_text::fontdb;
use unbound_text::{FontLoadState, SharedFontDb, TextEngine, TextStyle, global_shared_font_db};

#[test]
fn process_global_shared_font_db_avoids_repeated_disk_scans_across_engines() {
    let global_a = global_shared_font_db();
    let global_b = global_shared_font_db();
    assert!(
        Arc::ptr_eq(&global_a, &global_b),
        "global_shared_font_db must return the exact same process-wide Arc"
    );

    let before = global_a.stats();
    assert_eq!(before.core_load_count, 1);
    assert!(before.core_face_count > 0);

    let mut engines: Vec<TextEngine> = (0..6).map(|_| TextEngine::new()).collect();
    let after = global_a.stats();
    assert_eq!(
        after.core_load_count, 1,
        "constructing multiple TextEngine instances must not rescan core fonts"
    );
    assert!(
        after.full_scan_count <= 1,
        "full system font scan must execute at most once per process"
    );

    let style = TextStyle::default();
    for engine in &mut engines {
        let shaped = engine.shape("Unbound UI fast startup", &style);
        assert!(
            !shaped.glyphs.is_empty(),
            "core UI fonts must shape standard Latin text immediately"
        );
    }
}

#[test]
fn background_full_load_merges_without_holding_long_lock_and_is_thread_safe_idempotent() {
    let enter_barrier = Arc::new(Barrier::new(2));
    let release_barrier = Arc::new(Barrier::new(2));
    let loader_calls = Arc::new(AtomicUsize::new(0));

    let enter_bg = Arc::clone(&enter_barrier);
    let release_bg = Arc::clone(&release_barrier);
    let calls_bg = Arc::clone(&loader_calls);

    let shared = Arc::new(SharedFontDb::with_custom_loader(
        "en-US",
        fontdb::Database::new(),
        Vec::new(),
        move |_db, _core_paths| {
            calls_bg.fetch_add(1, Ordering::SeqCst);
            enter_bg.wait();
            release_bg.wait();
        },
    ));

    let hook_count = Arc::new(AtomicUsize::new(0));
    for _ in 0..3 {
        let counter = Arc::clone(&hook_count);
        shared.on_full_fonts_ready(move || {
            counter.fetch_add(1, Ordering::SeqCst);
        });
    }

    let start_race = Arc::new(Barrier::new(4));
    let winners = Arc::new(AtomicUsize::new(0));
    let mut handles = Vec::new();
    for _ in 0..4 {
        let s = Arc::clone(&shared);
        let b = Arc::clone(&start_race);
        let w = Arc::clone(&winners);
        handles.push(std::thread::spawn(move || {
            b.wait();
            if s.trigger_background_full_load() {
                w.fetch_add(1, Ordering::SeqCst);
            }
        }));
    }
    for h in handles {
        h.join().expect("join trigger thread");
    }
    assert_eq!(
        winners.load(Ordering::SeqCst),
        1,
        "concurrent trigger_background_full_load must be strictly idempotent"
    );

    enter_barrier.wait();
    assert_eq!(shared.load_state(), FontLoadState::BackgroundLoading);

    let started = Instant::now();
    let mut engine = TextEngine::with_shared_font_db(Arc::clone(&shared));
    assert!(!engine.is_full_fonts_loaded());
    let sync_during_scan = engine.sync_shared_fonts();
    assert!(!sync_during_scan.synced);
    assert_eq!(sync_during_scan.new_epoch, 1);
    assert!(
        started.elapsed() < Duration::from_secs(1),
        "main thread must never block on background font scan"
    );

    release_barrier.wait();
    assert!(shared.wait_for_full_load(Duration::from_secs(5)));
    assert_eq!(loader_calls.load(Ordering::SeqCst), 1);
    assert_eq!(shared.stats().full_scan_count, 1);
    assert_eq!(shared.epoch(), 2);
    assert_eq!(hook_count.load(Ordering::SeqCst), 3);

    let late_counter = Arc::clone(&hook_count);
    shared.on_full_fonts_ready(move || {
        late_counter.fetch_add(1, Ordering::SeqCst);
    });
    assert_eq!(hook_count.load(Ordering::SeqCst), 4);
}

#[test]
fn core_hit_paragraphs_avoid_relayout_while_missing_glyph_paragraphs_invalidate_precisely() {
    let baseline = SharedFontDb::new_system();
    let (core_fs, _) = baseline.clone_font_system();
    let core_db = core_fs.db().clone();
    assert!(
        core_db.faces().next().is_some(),
        "test host must provide at least one core system font"
    );

    let shared = Arc::new(SharedFontDb::with_custom_loader(
        "en-US",
        core_db,
        Vec::new(),
        |_db, _core_paths| {},
    ));

    let mut engine = TextEngine::with_shared_font_db(Arc::clone(&shared));
    let style = TextStyle::default();

    let core_text = "Core UI label 123";
    let shaped_core = engine.shape(core_text, &style);
    assert!(!shaped_core.glyphs.is_empty());
    assert!(
        !shaped_core.has_missing_glyphs(),
        "standard ASCII UI label should hit core font without missing glyphs"
    );
    assert_eq!(engine.fallback_paragraph_count(), 0);

    let hits_before = engine.stats().shape_hits;
    let _ = engine.shape(core_text, &style);
    assert_eq!(engine.stats().shape_hits, hits_before + 1);

    let missing_text = "Rare glyph \u{E000}\u{F8FF} fallback";
    let shaped_missing = engine.shape(missing_text, &style);
    assert!(
        shaped_missing.has_missing_glyphs(),
        "PUA codepoints not covered by core font should report missing glyphs"
    );
    assert_eq!(
        engine.fallback_paragraph_count(),
        1,
        "only the missing-glyph paragraph should be tracked for incremental relayout"
    );

    assert!(engine.trigger_background_font_scan());
    assert!(shared.wait_for_full_load(Duration::from_secs(5)));
    assert!(engine.is_full_fonts_loaded());

    let outcome = engine.sync_shared_fonts();
    assert!(outcome.synced);
    assert_eq!(outcome.new_epoch, 2);
    assert!(!outcome.full_reload);
    assert_eq!(
        outcome.invalidated_fallback_entries, 1,
        "exactly the 1 missing-glyph paragraph must be invalidated"
    );
    assert_eq!(engine.fallback_paragraph_count(), 0);

    let hits_after_sync = engine.stats().shape_hits;
    let misses_after_sync = engine.stats().shape_misses;

    let _ = engine.shape(core_text, &style);
    assert_eq!(
        engine.stats().shape_hits,
        hits_after_sync + 1,
        "core-hit paragraph must remain cached with zero redundant relayout"
    );
    assert_eq!(engine.stats().shape_misses, misses_after_sync);

    let _ = engine.shape(missing_text, &style);
    assert_eq!(
        engine.stats().shape_misses,
        misses_after_sync + 1,
        "previously missing-glyph paragraph must be incrementally re-shaped"
    );

    let noop = engine.sync_shared_fonts();
    assert!(!noop.synced);
    assert_eq!(noop.new_epoch, 2);
    assert_eq!(noop.invalidated_fallback_entries, 0);
}
