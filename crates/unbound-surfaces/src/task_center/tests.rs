//! `task_center` 单元测试：覆盖同源借用零漂移、筛选/搜索、动作编解码、空态/历史态与 7 语种文案。

use unbound_i18n::Locale;
use unbound_widgets::{
    ScrollPersistence, TaskAction, TaskActivityItem, TaskFilter, TaskHudState, TaskStatus,
    TaskTransferStats,
};

use crate::i18n::SurfaceStrings;

use super::*;

fn sample_state() -> TaskHudState {
    let mut state = TaskHudState::new();
    state.upsert_task(
        TaskActivityItem::new(1, "Download archive", 0.45)
            .with_stage_label("Downloading")
            .with_transfer(TaskTransferStats {
                transferred_bytes: 45 * 1024 * 1024,
                total_bytes: Some(100 * 1024 * 1024),
                bytes_per_sec: 5 * 1024 * 1024,
            })
            .with_detail("Mirror A")
            .with_badge("Network"),
    );
    state.upsert_task(
        TaskActivityItem::new(2, "Index assets", 0.0)
            .with_status(TaskStatus::Queued, None)
            .with_cancellable(true),
    );
    state.upsert_task(
        TaskActivityItem::new(3, "Export bundle", 0.8)
            .with_status(TaskStatus::Failed, Some("Disk full".to_string()))
            .with_retryable(true)
            .with_badge("IO"),
    );
    state.upsert_task(
        TaskActivityItem::new(4, "Validate cache", 1.0)
            .with_status(TaskStatus::Warning, Some("2 skipped".to_string())),
    );
    state.upsert_task(
        TaskActivityItem::new(5, "Generate report", 1.0).with_status(TaskStatus::Completed, None),
    );
    state.upsert_task(
        TaskActivityItem::new(6, "Sync metadata", 0.2)
            .with_status(TaskStatus::Cancelled, None)
            .with_retryable(true),
    );
    // 将任务 5 移入历史归档，验证活跃区与历史区同源隔离。
    assert!(state.dismiss_task(5));
    state
}

#[test]
fn borrows_task_hud_state_without_drift() {
    let mut state = TaskHudState::new();
    let view_state = TaskCenterViewState::new();

    assert!(view_state.filtered_active_tasks(&state).is_empty());
    assert!(view_state.filtered_history_tasks(&state).is_empty());

    state.upsert_task(TaskActivityItem::new(10, "Build index", 0.3));
    let counts = view_state.counts(&state);
    assert_eq!(counts.active_total, 1);
    assert_eq!(counts.active_visible, 1);
    assert_eq!(counts.history_total, 0);

    // 通过 TaskAction::Dismiss 归档后，同帧立即从活跃区转入历史区。
    let _ = state.apply_action(TaskAction::Dismiss(10));
    let counts_after = view_state.counts(&state);
    assert_eq!(counts_after.active_total, 0);
    assert_eq!(counts_after.history_total, 1);
    assert_eq!(view_state.filtered_history_tasks(&state)[0].id, 10);

    // 清空历史后立即归零。
    let _ = state.apply_action(TaskAction::ClearHistory);
    assert!(view_state.filtered_history_tasks(&state).is_empty());
}

#[test]
fn filter_variants_match_expected_active_and_history_items() {
    let state = sample_state();
    let cases = [
        (TaskFilter::All, vec![1, 2, 3, 4, 6], vec![5]),
        (TaskFilter::Active, vec![1, 2], vec![]),
        (TaskFilter::Warning, vec![4], vec![]),
        (TaskFilter::Completed, vec![], vec![5]),
        (TaskFilter::Failed, vec![3], vec![]),
        (TaskFilter::Cancelled, vec![6], vec![]),
    ];

    for (filter, expected_active, expected_history) in cases {
        let view_state = TaskCenterViewState::new().with_filter(filter);
        let active_ids: Vec<u64> = view_state
            .filtered_active_tasks(&state)
            .into_iter()
            .map(|t| t.id)
            .collect();
        let history_ids: Vec<u64> = view_state
            .filtered_history_tasks(&state)
            .into_iter()
            .map(|t| t.id)
            .collect();
        assert_eq!(
            active_ids, expected_active,
            "active mismatch for {filter:?}"
        );
        assert_eq!(
            history_ids, expected_history,
            "history mismatch for {filter:?}"
        );
    }
}

#[test]
fn search_query_matches_title_stage_message_detail_and_badge_case_insensitively() {
    let state = sample_state();

    let by_title = TaskCenterViewState::new().with_search_query("ARCHIVE");
    assert_eq!(
        by_title
            .filtered_active_tasks(&state)
            .iter()
            .map(|t| t.id)
            .collect::<Vec<_>>(),
        vec![1]
    );

    let by_stage = TaskCenterViewState::new().with_search_query("downloading");
    assert_eq!(by_stage.filtered_active_tasks(&state).len(), 1);

    let by_message = TaskCenterViewState::new().with_search_query("disk full");
    assert_eq!(by_message.filtered_active_tasks(&state)[0].id, 3);

    let by_detail = TaskCenterViewState::new().with_search_query("mirror a");
    assert_eq!(by_detail.filtered_active_tasks(&state)[0].id, 1);

    let by_badge = TaskCenterViewState::new().with_search_query("network");
    assert_eq!(by_badge.filtered_active_tasks(&state)[0].id, 1);

    let by_history = TaskCenterViewState::new().with_search_query("REPORT");
    assert!(by_history.filtered_active_tasks(&state).is_empty());
    assert_eq!(by_history.filtered_history_tasks(&state)[0].id, 5);
}

#[test]
fn action_decoder_roundtrips_and_guards_invalid_transitions() {
    let mut state = sample_state();
    let mut view_state = TaskCenterViewState::new();

    // 外来动作键必须安全返回 None。
    assert_eq!(
        TaskCenterActionDecoder::decode(0x1234, &state, &view_state),
        None
    );

    // 筛选键解码并归约。
    for filter in TASK_FILTER_ORDER {
        let key = TaskCenterActionDecoder::filter_key(filter);
        let event = TaskCenterActionDecoder::decode(key, &state, &view_state)
            .expect("filter key should decode");
        assert_eq!(event, TaskCenterEvent::SelectFilter(filter));
        assert_eq!(apply_task_center_event(&mut view_state, event), None);
        assert_eq!(view_state.filter, filter);
    }

    // 分区标签键与历史折叠键。
    let tab_event = TaskCenterActionDecoder::decode(
        TaskCenterActionDecoder::tab_key(TaskCenterTab::History),
        &state,
        &view_state,
    )
    .unwrap();
    assert_eq!(
        tab_event,
        TaskCenterEvent::SelectTab(TaskCenterTab::History)
    );
    assert_eq!(apply_task_center_event(&mut view_state, tab_event), None);
    assert_eq!(view_state.active_tab, TaskCenterTab::History);

    let toggle_event = TaskCenterActionDecoder::decode(
        TaskCenterActionDecoder::toggle_history_key(),
        &state,
        &view_state,
    )
    .unwrap();
    assert_eq!(toggle_event, TaskCenterEvent::ToggleHistory(false));
    assert_eq!(apply_task_center_event(&mut view_state, toggle_event), None);
    assert!(!view_state.show_history);

    // Cancel 仅对活跃且可取消任务有效。
    let cancel_active = TaskCenterActionDecoder::decode(
        TaskCenterActionDecoder::cancel_key(1),
        &state,
        &view_state,
    );
    assert_eq!(
        cancel_active,
        Some(TaskCenterEvent::TriggerAction(TaskAction::Cancel(1)))
    );
    assert_eq!(
        TaskCenterActionDecoder::decode(
            TaskCenterActionDecoder::cancel_key(3),
            &state,
            &view_state,
        ),
        None
    );

    // Retry 仅对终态且 retryable 任务有效。
    let retry_failed =
        TaskCenterActionDecoder::decode(TaskCenterActionDecoder::retry_key(3), &state, &view_state);
    assert_eq!(
        retry_failed,
        Some(TaskCenterEvent::TriggerAction(TaskAction::Retry(3)))
    );
    assert_eq!(
        TaskCenterActionDecoder::decode(TaskCenterActionDecoder::retry_key(1), &state, &view_state,),
        None
    );

    // Dismiss 与 ClearHistory 透传为 TaskAction。
    let dismiss_event = TaskCenterActionDecoder::decode(
        TaskCenterActionDecoder::dismiss_key(4),
        &state,
        &view_state,
    )
    .unwrap();
    assert_eq!(
        apply_task_center_event(&mut view_state, dismiss_event),
        Some(TaskAction::Dismiss(4))
    );

    let clear_event = TaskCenterActionDecoder::decode(
        TaskCenterActionDecoder::clear_history_key(),
        &state,
        &view_state,
    )
    .unwrap();
    let clear_action = apply_task_center_event(&mut view_state, clear_event).unwrap();
    assert_eq!(clear_action, TaskAction::ClearHistory);
    let _ = state.apply_action(clear_action);
    assert_eq!(
        TaskCenterActionDecoder::decode(
            TaskCenterActionDecoder::clear_history_key(),
            &state,
            &view_state,
        ),
        None
    );
}

#[test]
fn scroll_persistence_is_explicit_and_configurable() {
    let default_state = TaskCenterViewState::new();
    assert_eq!(
        default_state.content_scroll.persistence,
        ScrollPersistence::Ephemeral
    );

    let persisted = TaskCenterViewState::with_scroll_persistence(ScrollPersistence::persist(
        "host.task_center.scroll",
    ));
    assert!(matches!(
        persisted.content_scroll.persistence,
        ScrollPersistence::Persist(_)
    ));
}

#[test]
fn history_list_orders_newest_first_and_respects_section_visibility() {
    let mut state = TaskHudState::new();
    state.upsert_task(
        TaskActivityItem::new(1, "First", 1.0).with_status(TaskStatus::Completed, None),
    );
    state.upsert_task(
        TaskActivityItem::new(2, "Second", 1.0).with_status(TaskStatus::Completed, None),
    );
    assert!(state.dismiss_task(1));
    assert!(state.dismiss_task(2));

    let view_state = TaskCenterViewState::new();
    let ids: Vec<u64> = view_state
        .filtered_history_tasks(&state)
        .into_iter()
        .map(|t| t.id)
        .collect();
    assert_eq!(ids, vec![2, 1]);

    assert!(view_state.shows_active_section());
    assert!(view_state.shows_history_section(true));
    assert!(!view_state.shows_history_section(false));
}

#[test]
fn all_seven_locales_provide_non_empty_task_center_and_status_strings() {
    for locale in Locale::ALL {
        let s = SurfaceStrings::for_locale(locale);
        assert!(!s.task_center_title.trim().is_empty());
        assert!(!s.task_center_filter_all.trim().is_empty());
        assert!(!s.task_center_filter_active.trim().is_empty());
        assert!(!s.task_center_filter_warning.trim().is_empty());
        assert!(!s.task_center_filter_completed.trim().is_empty());
        assert!(!s.task_center_filter_failed.trim().is_empty());
        assert!(!s.task_center_filter_cancelled.trim().is_empty());
        assert!(!s.task_center_action_cancel.trim().is_empty());
        assert!(!s.task_center_action_retry.trim().is_empty());
        assert!(!s.task_center_action_dismiss.trim().is_empty());
        assert!(!s.task_center_action_clear_history.trim().is_empty());
        assert!(!s.task_center_search_placeholder.trim().is_empty());
        assert!(!s.task_center_empty.trim().is_empty());
        assert!(!s.task_center_history_empty.trim().is_empty());
        assert!(!s.task_center_active_section.trim().is_empty());
        assert!(!s.task_center_history_section.trim().is_empty());
        assert!(!s.fmt_task_center_count(0).trim().is_empty());
        assert!(!s.fmt_task_center_count(1).trim().is_empty());
        assert!(!s.fmt_task_center_count(5).trim().is_empty());

        for status in TaskStatus::ALL {
            assert!(!status.localized_label(locale).trim().is_empty());
        }
    }
}

#[test]
fn u64_task_ids_above_32_bits_do_not_collide_in_action_decoder() {
    let id_low: u64 = 1;
    let id_high: u64 = (1_u64 << 32) | 1;
    let mut state = TaskHudState::new();
    let view_state = TaskCenterViewState::new();

    state.upsert_task(TaskActivityItem::new(id_low, "Low task", 0.2).with_cancellable(true));
    state.upsert_task(TaskActivityItem::new(id_high, "High task", 0.5).with_cancellable(true));

    assert_ne!(
        TaskCenterActionDecoder::cancel_key(id_low),
        TaskCenterActionDecoder::cancel_key(id_high)
    );
    assert_eq!(
        TaskCenterActionDecoder::decode(
            TaskCenterActionDecoder::cancel_key(id_low),
            &state,
            &view_state,
        ),
        Some(TaskCenterEvent::TriggerAction(TaskAction::Cancel(id_low)))
    );
    assert_eq!(
        TaskCenterActionDecoder::decode(
            TaskCenterActionDecoder::cancel_key(id_high),
            &state,
            &view_state,
        ),
        Some(TaskCenterEvent::TriggerAction(TaskAction::Cancel(id_high)))
    );
    assert_ne!(
        task_center_search_key(TASK_CENTER_DEFAULT_KEY),
        TASK_CENTER_DEFAULT_KEY
    );
}

#[test]
fn clear_completed_archives_only_terminal_tasks() {
    let mut state = sample_state();
    let view_state = TaskCenterViewState::new();
    assert!(view_state.has_terminal_active_tasks(&state));

    let event = TaskCenterActionDecoder::decode(
        TaskCenterActionDecoder::clear_completed_key(),
        &state,
        &view_state,
    )
    .expect("clear_completed_key should decode when terminal tasks exist");
    assert_eq!(
        event,
        TaskCenterEvent::TriggerAction(TaskAction::ClearCompleted)
    );

    let mut vs = view_state.clone();
    let action = apply_task_center_event(&mut vs, event).unwrap();
    assert_eq!(action, TaskAction::ClearCompleted);
    let _ = state.apply_action(action);

    // 仅活跃任务 (1, 2) 保留在活跃列表，终态任务 (3, 4, 6) 已归档进历史。
    let remaining_ids: Vec<u64> = view_state
        .filtered_active_tasks(&state)
        .into_iter()
        .map(|t| t.id)
        .collect();
    assert_eq!(remaining_ids, vec![1, 2]);
    assert!(!view_state.has_terminal_active_tasks(&state));
    assert_eq!(
        TaskCenterActionDecoder::decode(
            TaskCenterActionDecoder::clear_completed_key(),
            &state,
            &view_state,
        ),
        None
    );
}

#[test]
fn dismiss_blocks_running_non_cancellable_tasks() {
    let mut state = TaskHudState::new();
    state.upsert_task(TaskActivityItem::new(100, "Critical write", 0.5).with_cancellable(false));
    state.upsert_task(TaskActivityItem::new(101, "Cancellable sync", 0.5).with_cancellable(true));
    let view_state = TaskCenterViewState::new();

    // BG-TC-04：运行中且不可取消的任务不可直接 Dismiss。
    assert_eq!(
        TaskCenterActionDecoder::decode(
            TaskCenterActionDecoder::dismiss_key(100),
            &state,
            &view_state,
        ),
        None
    );
    // 可取消任务允许 Dismiss。
    assert_eq!(
        TaskCenterActionDecoder::decode(
            TaskCenterActionDecoder::dismiss_key(101),
            &state,
            &view_state,
        ),
        Some(TaskCenterEvent::TriggerAction(TaskAction::Dismiss(101)))
    );
}

#[test]
fn unicode_search_and_filter_counts_and_reset_work() {
    let mut state = TaskHudState::new();
    state.upsert_task(TaskActivityItem::new(200, "Überprüfung läuft", 0.3));
    let mut view_state = TaskCenterViewState::new()
        .with_search_query("überprüfung")
        .with_filter(TaskFilter::Active);

    // BG-TC-05：Unicode 大小写折叠匹配。
    assert_eq!(view_state.filtered_active_tasks(&state).len(), 1);
    assert_eq!(view_state.filter_count(&state, TaskFilter::All), 1);
    assert_eq!(view_state.filter_count(&state, TaskFilter::Active), 1);
    assert_eq!(view_state.filter_count(&state, TaskFilter::Failed), 0);

    // BG-TC-02：ClearSearch 与 ResetFilters。
    let clear_search = TaskCenterActionDecoder::decode(
        TaskCenterActionDecoder::clear_search_key(),
        &state,
        &view_state,
    )
    .unwrap();
    assert_eq!(clear_search, TaskCenterEvent::SetSearchQuery(String::new()));
    assert_eq!(apply_task_center_event(&mut view_state, clear_search), None);
    assert!(view_state.search_query.is_empty());

    let reset = TaskCenterActionDecoder::decode(
        TaskCenterActionDecoder::reset_filters_key(),
        &state,
        &view_state,
    )
    .unwrap();
    assert_eq!(reset, TaskCenterEvent::ResetFilters);
    assert_eq!(apply_task_center_event(&mut view_state, reset), None);
    assert_eq!(view_state.filter, TaskFilter::All);
    assert!(!view_state.has_active_filters());
}

#[test]
fn task_center_new_i18n_keys_cover_all_seven_locales() {
    for locale in Locale::ALL {
        let s = SurfaceStrings::for_locale(locale);
        for text in [
            s.task_center_tab_both,
            s.task_center_tab_active,
            s.task_center_tab_history,
            s.task_center_action_clear_completed,
            s.task_center_action_clear_search,
            s.task_center_action_reset_filters,
            s.task_center_action_toggle_history_show,
            s.task_center_action_toggle_history_hide,
            s.task_center_no_match,
            s.task_center_dismiss_blocked_running,
        ] {
            assert!(!text.trim().is_empty(), "empty key for {locale:?}");
        }
    }
}

#[test]
fn render_projection_matches_individual_queries_across_tabs_and_filters() {
    let mut state = TaskHudState::new();
    state.upsert_task(TaskActivityItem::new(1, "Alpha Build", 0.5));
    let mut done = TaskActivityItem::new(2, "Beta Done", 1.0);
    done.status = TaskStatus::Completed;
    state.upsert_task(done);
    let mut archived = TaskActivityItem::new(3, "Alpha Archived", 1.0);
    archived.status = TaskStatus::Failed;
    state.upsert_task(archived);
    state.dismiss_task(3);

    for tab in TaskCenterTab::ALL {
        for filter in super::event::TASK_FILTER_ORDER {
            let view_state = TaskCenterViewState::new()
                .with_tab(tab)
                .with_filter(filter)
                .with_search_query("alpha");
            let proj =
                view_state.collect_render_projection(&state, &super::event::TASK_FILTER_ORDER);
            let counts = view_state.counts(&state);
            assert_eq!(proj.active_items.len(), counts.active_visible);
            assert_eq!(proj.history_items.len(), counts.history_visible);
            assert_eq!(proj.active_total, counts.active_total);
            assert_eq!(proj.history_total, counts.history_total);
            assert_eq!(
                proj.has_terminal_active,
                view_state.has_terminal_active_tasks(&state)
            );
            for (idx, f) in super::event::TASK_FILTER_ORDER.into_iter().enumerate() {
                assert_eq!(proj.filter_counts[idx], view_state.filter_count(&state, f));
            }
        }
    }
}
