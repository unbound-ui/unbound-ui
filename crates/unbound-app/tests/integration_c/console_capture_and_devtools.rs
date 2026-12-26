use std::io::Write;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use unbound_app::console_capture::{
    ConsoleLogStore, ConsoleTracingWriter, DEFAULT_WAKE_COALESCE_MS, tracing_make_writer,
};
#[cfg(feature = "control-plane")]
use unbound_app::control_plane::{DevToolsNavigateRequest, DevToolsPanelTarget};
#[cfg(feature = "control-plane")]
use unbound_app::ctl::{ConsoleCtlArgs, parse_console_args, parse_devtools_navigate_args};
use unbound_devtools::{ConsoleLevel, ConsoleSource};
use unbound_platform::StdioStream;

#[test]
fn console_log_store_dual_bound_eviction_and_utf8_safe_truncation() {
    let store_by_count = ConsoleLogStore::with_capacity(5, 256 * 1024);
    for i in 0..12 {
        store_by_count.push_entry(
            ConsoleSource::Stdout,
            ConsoleLevel::Info,
            "test::count",
            format!("line {i}"),
        );
    }
    let entries = store_by_count.snapshot_entries();
    assert_eq!(entries.len(), 5);
    assert_eq!(entries[0].plain_text, "line 7");
    assert_eq!(entries[4].plain_text, "line 11");
    let stats = store_by_count.stats(0);
    assert_eq!(stats.total_entries, 5);
    assert_eq!(stats.dropped_entries, 7);
    assert_eq!(stats.latest_seq, 12);

    let store_by_bytes = ConsoleLogStore::with_capacity(1_000, 4_096);
    for i in 0..40 {
        store_by_bytes.push_entry(
            ConsoleSource::Log,
            ConsoleLevel::Warn,
            "test::bytes",
            format!("payload-{i:02}-{}", "a".repeat(200)),
        );
    }
    let byte_entries = store_by_bytes.snapshot_entries();
    assert!(byte_entries.len() < 40);
    assert!(!byte_entries.is_empty());
    assert!(store_by_bytes.stats(0).dropped_entries > 0);

    let store_trunc = ConsoleLogStore::with_capacity(16, 4_096);
    let oversized_utf8 = "\u{1F680}".repeat(1_500);
    store_trunc.push_entry(
        ConsoleSource::Stderr,
        ConsoleLevel::Error,
        "test::utf8",
        oversized_utf8,
    );
    let trunc_entries = store_trunc.snapshot_entries();
    assert_eq!(trunc_entries.len(), 1);
    let text = &trunc_entries[0].raw_text;
    assert!(text.len() <= 1_024);
    assert!(text.ends_with("... [truncated]"));
    assert!(text.is_char_boundary(text.len()));
}

#[test]
fn console_log_store_zero_power_idle_wake_and_burst_coalescing() {
    let store = Arc::new(ConsoleLogStore::with_capacity(256, 256 * 1024));
    let wake_count = Arc::new(AtomicUsize::new(0));
    let wake_counter = Arc::clone(&wake_count);
    let waker: Arc<dyn Fn() + Send + Sync> = Arc::new(move || {
        wake_counter.fetch_add(1, Ordering::AcqRel);
    });
    store.register_waker(Arc::downgrade(&waker));

    assert_eq!(store.subscriber_count(), 0);
    for i in 0..100 {
        store.push_entry(
            ConsoleSource::Stdout,
            ConsoleLevel::Info,
            "idle",
            format!("idle msg {i}"),
        );
    }
    assert_eq!(wake_count.load(Ordering::Acquire), 0);

    let guard = store.subscribe();
    assert_eq!(store.subscriber_count(), 1);
    for i in 0..50 {
        store.push_entry(
            ConsoleSource::Stdout,
            ConsoleLevel::Info,
            "burst",
            format!("burst msg {i}"),
        );
    }
    let wakes_after_burst = wake_count.load(Ordering::Acquire);
    assert!(
        (1..=5).contains(&wakes_after_burst),
        "expected coalesced wake count in 1..=5, got {wakes_after_burst}"
    );

    std::thread::sleep(Duration::from_millis(DEFAULT_WAKE_COALESCE_MS + 4));
    drop(guard);
    assert_eq!(store.subscriber_count(), 0);
    let baseline = wake_count.load(Ordering::Acquire);
    for i in 0..100 {
        store.push_entry(
            ConsoleSource::Stderr,
            ConsoleLevel::Error,
            "after-drop",
            format!("silent msg {i}"),
        );
    }
    assert_eq!(wake_count.load(Ordering::Acquire), baseline);
}

#[test]
fn console_tracing_writer_line_framing_level_inference_and_make_writer() {
    let store = Arc::new(ConsoleLogStore::with_capacity(64, 64 * 1024));
    {
        let mut writer = ConsoleTracingWriter::new(Arc::clone(&store));
        writer
            .write_all(b"2026-12-09 WARN shader ")
            .expect("write partial warn");
        writer
            .write_all(b"fallback active\nERROR pipeline failed\r\nDEBUG detail\ntrailing info")
            .expect("write framed lines");
        writer.flush().expect("flush trailing line");
    }

    let entries = store.snapshot_entries();
    assert_eq!(entries.len(), 4);
    assert_eq!(entries[0].source, ConsoleSource::Tracing);
    assert_eq!(entries[0].level, ConsoleLevel::Warn);
    assert_eq!(
        entries[0].plain_text,
        "2026-12-09 WARN shader fallback active"
    );

    assert_eq!(entries[1].level, ConsoleLevel::Error);
    assert_eq!(entries[1].plain_text, "ERROR pipeline failed");

    assert_eq!(entries[2].level, ConsoleLevel::Debug);
    assert_eq!(entries[2].plain_text, "DEBUG detail");

    assert_eq!(entries[3].level, ConsoleLevel::Info);
    assert_eq!(entries[3].plain_text, "trailing info");

    let make_writer = tracing_make_writer();
    let seq_before = ConsoleLogStore::global().latest_seq();
    let mut global_writer = make_writer();
    global_writer
        .write_all(b"TRACE make_writer smoke check\n")
        .expect("write via tracing_make_writer");
    assert!(ConsoleLogStore::global().latest_seq() > seq_before);
}

#[test]
fn console_log_store_push_stdio_chunk_cr_overwrite_and_query_filters() {
    let store = ConsoleLogStore::with_capacity(64, 64 * 1024);
    store.push_stdio_chunk(
        StdioStream::Stdout,
        "download 10%\rdownload 50%\rdownload 100%\n",
    );
    store.push_stdio_chunk(StdioStream::Stderr, "WARN disk slow\n");
    store.push_stdio_chunk(StdioStream::Stderr, "ERROR write timeout\n");

    let entries = store.snapshot_entries();
    assert_eq!(entries.len(), 3);
    assert_eq!(entries[0].source, ConsoleSource::Stdout);
    assert_eq!(entries[0].plain_text, "download 100%");
    assert_eq!(entries[1].level, ConsoleLevel::Warn);
    assert_eq!(entries[2].level, ConsoleLevel::Error);

    let (filtered, stats) = store.query_entries(
        None,
        Some(10),
        Some(ConsoleLevel::Warn),
        Some(ConsoleSource::Stderr),
        Some("timeout"),
    );
    assert_eq!(filtered.len(), 1);
    assert_eq!(filtered[0].plain_text, "ERROR write timeout");
    assert_eq!(stats.error_count, 1);
    assert_eq!(stats.warn_count, 1);
}

#[cfg(feature = "control-plane")]
#[test]
fn devtools_panel_target_console_serde_and_ctl_arg_parsing() {
    let json_val =
        serde_json::to_string(&DevToolsPanelTarget::Console).expect("serialize Console target");
    assert_eq!(json_val, "\"console\"");
    let decoded: DevToolsPanelTarget =
        serde_json::from_str("\"console\"").expect("deserialize Console target");
    assert_eq!(decoded, DevToolsPanelTarget::Console);

    let nav_args: Vec<String> = ["--open", "--panel", "console"]
        .iter()
        .map(|s| (*s).to_owned())
        .collect();
    let nav_req: DevToolsNavigateRequest =
        parse_devtools_navigate_args(&nav_args).expect("parse --panel console");
    assert_eq!(nav_req.open, Some(true));
    assert_eq!(nav_req.panel, Some(DevToolsPanelTarget::Console));

    let bad_nav: Vec<String> = ["--panel", "unknown"]
        .iter()
        .map(|s| (*s).to_owned())
        .collect();
    assert!(parse_devtools_navigate_args(&bad_nav).is_err());

    let console_args: Vec<String> = ["--level", "warn", "--limit", "50"]
        .iter()
        .map(|s| (*s).to_owned())
        .collect();
    let parsed: ConsoleCtlArgs = parse_console_args(&console_args).expect("parse ctl console args");
    assert!(!parsed.clear);
    assert_eq!(parsed.level.as_deref(), Some("warn"));
    assert_eq!(parsed.limit.as_deref(), Some("50"));
    assert_eq!(parsed.source, None);
    assert_eq!(parsed.since, None);
    assert_eq!(parsed.search, None);

    let missing_val: Vec<String> = ["--level"].iter().map(|s| (*s).to_owned()).collect();
    assert!(parse_console_args(&missing_val).is_err());
    let unknown_flag: Vec<String> = ["--bogus"].iter().map(|s| (*s).to_owned()).collect();
    assert!(parse_console_args(&unknown_flag).is_err());
}
