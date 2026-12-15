//! `DevToolsPanel::Console` 纯 UI 发射器回归测试。

use std::sync::Arc;
use unbound_devtools::{
    ConsoleLevel, ConsoleSource, ConsoleSourceFilter, DevToolsConsoleEntry, DevToolsConsoleStats,
    DevToolsHitTarget, DevToolsLocale, DevToolsPanel, DevToolsSnapshot, DevToolsState,
    DevToolsStrings, decode_devtools_key, devtools_console_clear_key,
    devtools_console_copy_all_key, devtools_console_follow_tail_key,
    devtools_console_level_chip_key, devtools_console_row_key, devtools_console_scroll_key,
    devtools_console_search_box_key, devtools_console_search_clear_key,
    devtools_console_source_chip_key, devtools_console_timestamps_key, devtools_console_wrap_key,
    emit_console_panel_standalone, emit_devtools_panel, is_devtools_key,
};

use unbound_math::{Rect, Vec2};
use unbound_text::ansi::parse_ansi_single_line;
use unbound_theme::Token;
use unbound_widgets::scroll::ScrollPersistence;

// ============================================================================
// 三、`DevToolsPanel::Console` 纯 UI 发射器回归测试
// ============================================================================

#[test]
fn devtools_panel_console_keys_roundtrip_and_bilingual_strings() {
    assert!(DevToolsPanel::ALL.contains(&DevToolsPanel::Console));

    // 1. 验证 `KIND_CONSOLE_ROW` 与全部 `STATIC_CONSOLE_*` 热区键编解码往返。
    let static_cases: [(u64, DevToolsHitTarget); 17] = [
        (
            devtools_console_clear_key(),
            DevToolsHitTarget::ConsoleClearButton,
        ),
        (
            devtools_console_follow_tail_key(),
            DevToolsHitTarget::ConsoleFollowTailButton,
        ),
        (
            devtools_console_wrap_key(),
            DevToolsHitTarget::ConsoleWrapButton,
        ),
        (
            devtools_console_timestamps_key(),
            DevToolsHitTarget::ConsoleTimestampsButton,
        ),
        (
            devtools_console_search_box_key(),
            DevToolsHitTarget::ConsoleSearchBox,
        ),
        (
            devtools_console_search_clear_key(),
            DevToolsHitTarget::ConsoleSearchClearButton,
        ),
        (
            devtools_console_copy_all_key(),
            DevToolsHitTarget::ConsoleCopyAllButton,
        ),
        (
            devtools_console_level_chip_key(ConsoleLevel::Trace),
            DevToolsHitTarget::ConsoleLevelChip(ConsoleLevel::Trace),
        ),
        (
            devtools_console_level_chip_key(ConsoleLevel::Debug),
            DevToolsHitTarget::ConsoleLevelChip(ConsoleLevel::Debug),
        ),
        (
            devtools_console_level_chip_key(ConsoleLevel::Info),
            DevToolsHitTarget::ConsoleLevelChip(ConsoleLevel::Info),
        ),
        (
            devtools_console_level_chip_key(ConsoleLevel::Warn),
            DevToolsHitTarget::ConsoleLevelChip(ConsoleLevel::Warn),
        ),
        (
            devtools_console_level_chip_key(ConsoleLevel::Error),
            DevToolsHitTarget::ConsoleLevelChip(ConsoleLevel::Error),
        ),
        (
            devtools_console_source_chip_key(ConsoleSourceFilter::All),
            DevToolsHitTarget::ConsoleSourceChip(ConsoleSourceFilter::All),
        ),
        (
            devtools_console_source_chip_key(ConsoleSourceFilter::Stdout),
            DevToolsHitTarget::ConsoleSourceChip(ConsoleSourceFilter::Stdout),
        ),
        (
            devtools_console_source_chip_key(ConsoleSourceFilter::Stderr),
            DevToolsHitTarget::ConsoleSourceChip(ConsoleSourceFilter::Stderr),
        ),
        (
            devtools_console_source_chip_key(ConsoleSourceFilter::Log),
            DevToolsHitTarget::ConsoleSourceChip(ConsoleSourceFilter::Log),
        ),
        (
            devtools_console_source_chip_key(ConsoleSourceFilter::Tracing),
            DevToolsHitTarget::ConsoleSourceChip(ConsoleSourceFilter::Tracing),
        ),
    ];

    for (key, expected) in static_cases {
        assert!(is_devtools_key(key));
        assert_eq!(decode_devtools_key(key), Some(expected));
    }

    assert!(is_devtools_key(devtools_console_scroll_key()));

    for row_idx in [0usize, 1, 42, 4_999] {
        let row_key = devtools_console_row_key(row_idx);
        assert!(is_devtools_key(row_key));
        assert_eq!(
            decode_devtools_key(row_key),
            Some(DevToolsHitTarget::ConsoleRow(row_idx))
        );
    }

    // 2. 双语 `DevToolsStrings`（en-US / zh-CN）Console 相关文案全量非空且有本地化差异。
    let en = DevToolsStrings::for_locale(DevToolsLocale::EnUs);
    let zh = DevToolsStrings::for_locale(DevToolsLocale::ZhCn);
    for s in [en, zh] {
        assert!(!s.panel_console.is_empty());
        assert!(!s.console_clear.is_empty());
        assert!(!s.console_follow_tail.is_empty());
        assert!(!s.console_wrap.is_empty());
        assert!(!s.console_timestamps.is_empty());
        assert!(!s.console_copy_all.is_empty());
        assert!(!s.console_search_placeholder.is_empty());
        assert!(!s.console_empty.is_empty());
        assert!(!s.console_capture_inactive.is_empty());
        assert!(!s.console_level_error.is_empty());
        assert!(!s.console_level_warn.is_empty());
        assert!(!s.console_level_info.is_empty());
        assert!(!s.console_level_debug.is_empty());
        assert!(!s.console_level_trace.is_empty());
        assert!(!s.console_source_all.is_empty());
        assert!(!s.console_source_stdout.is_empty());
        assert!(!s.console_source_stderr.is_empty());
        assert!(!s.console_source_log.is_empty());
        assert!(!s.console_source_tracing.is_empty());
    }
    assert_ne!(en.console_clear, zh.console_clear);
    assert_ne!(en.console_empty, zh.console_empty);
}

#[test]
fn devtools_console_emit_5k_entries_virtualization_and_unread_badges() {
    let entries: Vec<Arc<DevToolsConsoleEntry>> = (0u64..5_000)
        .map(|i| {
            let raw = format!("\x1b[33m[WARN]\x1b[0m message #{i}");
            let parsed = parse_ansi_single_line(&raw);
            Arc::new(DevToolsConsoleEntry {
                seq: i + 1,
                timestamp_ms: i * 10,
                source: if i % 2 == 0 {
                    ConsoleSource::Stdout
                } else {
                    ConsoleSource::Tracing
                },
                level: if i % 10 == 0 {
                    ConsoleLevel::Error
                } else {
                    ConsoleLevel::Warn
                },
                target: "unbound_app::render".to_owned(),
                raw_text: raw,
                plain_text: parsed.plain,
                spans: parsed.spans,
            })
        })
        .collect();

    let mut snapshot = DevToolsSnapshot {
        viewport: Vec2::new(1280.0, 800.0),
        console_entries: entries,
        console_stats: DevToolsConsoleStats {
            total_entries: 5_000,
            dropped_entries: 0,
            latest_seq: 5_000,
            error_count: 500,
            warn_count: 4_500,
            unread_error_count: 0,
            unread_warn_count: 0,
            capture_active: true,
        },
        ..DevToolsSnapshot::default()
    };

    let mut state = DevToolsState::new();
    state.open = true;
    state.active_panel = DevToolsPanel::Console;

    // 1. 独立 Console 抽屉在 5,000 条日志下必须满足 O(visible) 虚拟化上界。
    let standalone = emit_console_panel_standalone(
        Rect::new(0.0, 0.0, 800.0, 320.0),
        &snapshot,
        &state,
        |_, _, _, _, _, _| Vec::new(),
    );
    assert!(
        standalone.output.primitives.len() < 1_000,
        "expected O(visible) primitives < 1000 for 5000 console entries, got {}",
        standalone.output.primitives.len()
    );
    assert!(
        standalone
            .output
            .scroll_areas
            .iter()
            .any(|s| s.id == devtools_console_scroll_key()
                && s.persistence == ScrollPersistence::Ephemeral)
    );

    // 2. 完整 DevTools 面板切回 Elements 时验证 Console Tab 未读 Error / Warn 徽标颜色发射。
    state.active_panel = DevToolsPanel::Elements;

    let base_out = emit_devtools_panel(&snapshot, &state);
    let base_err_count = base_out
        .output
        .primitives
        .iter()
        .filter(|p| p.fill_token_or_uv == u32::from(Token::ERROR.raw()))
        .count();
    let base_warn_count = base_out
        .output
        .primitives
        .iter()
        .filter(|p| p.fill_token_or_uv == u32::from(Token::WARNING.raw()))
        .count();

    snapshot.console_stats.unread_warn_count = 3;
    let warn_out = emit_devtools_panel(&snapshot, &state);
    let warn_count = warn_out
        .output
        .primitives
        .iter()
        .filter(|p| p.fill_token_or_uv == u32::from(Token::WARNING.raw()))
        .count();
    assert!(
        warn_count > base_warn_count,
        "unread_warn_count > 0 must emit Token::WARNING badge"
    );

    snapshot.console_stats.unread_error_count = 2;
    let err_out = emit_devtools_panel(&snapshot, &state);
    let err_count = err_out
        .output
        .primitives
        .iter()
        .filter(|p| p.fill_token_or_uv == u32::from(Token::ERROR.raw()))
        .count();
    assert!(
        err_count > base_err_count,
        "unread_error_count > 0 must emit Token::ERROR badge"
    );
}
