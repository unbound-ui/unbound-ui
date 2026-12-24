//! `history_panel` 单元测试：覆盖投影展平、折叠展开、拓扑栈适配、虚拟窗口、悬浮钳制与事件编解码。

use std::collections::BTreeSet;

use unbound_i18n::Locale;
use unbound_widgets::{PersistKey, ScrollPersistence};
use unbound_workspace::{
    LayoutNode, NodeId as WorkspaceNodeId, TabGroupNode, TopologyChangeKind, TopologySnapshot,
    TopologyUndoStack,
};

use crate::i18n::SurfaceStrings;

use super::*;

fn sample_topology_snapshot(id: u64, kind: TopologyChangeKind) -> TopologySnapshot {
    let root = LayoutNode::TabGroup(TabGroupNode::new(WorkspaceNodeId::new(id), Vec::new()));
    TopologySnapshot {
        root,
        focused_group_id: WorkspaceNodeId::new(id),
        kind,
    }
}

fn sample_tree_snapshot() -> HistoryTreeSnapshot {
    let child_a = HistoryNodeProjection::new("group-1/a", "Child A").with_scope_tag("#2");
    let child_b = HistoryNodeProjection::new("group-1/b", "Child B")
        .with_branch(true)
        .with_badge(HistoryBadge::primary("Current"));
    let group = HistoryNodeProjection::new("group-1", "Group 1")
        .with_children(vec![child_a, child_b])
        .with_detail("2 steps");
    let leaf = HistoryNodeProjection::new("leaf-1", "Leaf 1").with_active(true);

    HistoryTreeSnapshot::new(vec![group, leaf])
        .with_domain_id("test.domain")
        .with_active_id(Some(HistoryNodeId::new("leaf-1")))
        .with_counts(3, 1)
        .with_dataset_epoch(7)
}

#[test]
fn flatten_visible_respects_group_expansion_state() {
    let snapshot = sample_tree_snapshot();
    assert_eq!(snapshot.total_count(), 4);
    assert!(snapshot.can_undo());
    assert!(snapshot.can_redo());

    let mut expanded = BTreeSet::new();
    let collapsed_rows = snapshot.flatten_visible(&expanded);
    assert_eq!(collapsed_rows.len(), 2);
    assert_eq!(collapsed_rows[0].node_id.as_str(), "group-1");
    assert!(collapsed_rows[0].is_group);
    assert!(!collapsed_rows[0].is_expanded);
    assert_eq!(collapsed_rows[0].child_count, 2);
    assert_eq!(collapsed_rows[0].depth, 0);
    assert_eq!(collapsed_rows[1].node_id.as_str(), "leaf-1");

    expanded.insert(HistoryNodeId::new("group-1"));
    let expanded_rows = snapshot.flatten_visible(&expanded);
    assert_eq!(expanded_rows.len(), 4);
    assert!(expanded_rows[0].is_expanded);
    assert_eq!(expanded_rows[1].node_id.as_str(), "group-1/a");
    assert_eq!(expanded_rows[1].depth, 1);
    assert_eq!(expanded_rows[1].scope_tag.as_deref(), Some("#2"));
    assert_eq!(expanded_rows[2].node_id.as_str(), "group-1/b");
    assert!(expanded_rows[2].is_branch);
    assert_eq!(
        expanded_rows[2].badge.as_ref().map(|b| b.label.as_str()),
        Some("Current")
    );
    assert_eq!(expanded_rows[3].node_id.as_str(), "leaf-1");
    assert!(expanded_rows[3].is_active);
}

#[test]
fn topology_undo_adapter_maps_undo_and_redo_slices_readonly() {
    let mut stack = TopologyUndoStack::default();
    stack.push(sample_topology_snapshot(1, TopologyChangeKind::Split));
    stack.push(sample_topology_snapshot(
        2,
        TopologyChangeKind::DockWithinWindow,
    ));
    stack.push(sample_topology_snapshot(
        3,
        TopologyChangeKind::ResizeCommit,
    ));

    let current_root =
        LayoutNode::TabGroup(TabGroupNode::new(WorkspaceNodeId::new(99), Vec::new()));
    let _ = stack.undo(current_root.clone(), WorkspaceNodeId::new(99));
    let _ = stack.undo(current_root, WorkspaceNodeId::new(88));

    let snapshot =
        topology_undo_to_history_snapshot(&stack, Locale::ZhCn, TOPOLOGY_HISTORY_DOMAIN_ID, 42);
    let strings = SurfaceStrings::for_locale(Locale::ZhCn);

    assert_eq!(
        snapshot.domain_id.as_deref(),
        Some(TOPOLOGY_HISTORY_DOMAIN_ID)
    );
    assert_eq!(snapshot.undo_count, 1);
    assert_eq!(snapshot.redo_count, 2);
    assert_eq!(snapshot.dataset_epoch, 42);
    assert_eq!(snapshot.roots.len(), 3);

    assert_eq!(snapshot.roots[0].id.as_str(), "undo:0");
    assert_eq!(snapshot.roots[0].label, strings.history_panel_kind_split);
    assert_eq!(snapshot.roots[0].scope_tag.as_deref(), Some("#1"));
    assert!(snapshot.roots[0].is_active);
    assert!(!snapshot.roots[0].is_redo);
    assert_eq!(
        snapshot.active_id.as_ref().map(HistoryNodeId::as_str),
        Some("undo:0")
    );

    // redo_entries 在栈内按压入顺序存储，适配器逆序展示以保持最近重做紧随当前节点。
    assert_eq!(snapshot.roots[1].id.as_str(), "redo:0");
    assert_eq!(snapshot.roots[1].scope_tag.as_deref(), Some("#88"));
    assert!(snapshot.roots[1].is_redo);
    assert_eq!(snapshot.roots[2].id.as_str(), "redo:1");
    assert_eq!(snapshot.roots[2].scope_tag.as_deref(), Some("#99"));
    assert!(snapshot.roots[2].is_redo);
}

#[test]
fn virtual_window_computes_overscan_spacers_and_dataset_epoch_guard() {
    let config = VirtualScrollConfig {
        row_height: 30.0,
        overscan_rows: 2,
    };

    // 首次渲染（无历史代际）：禁止 Ghost 动画。
    let initial = compute_virtual_window(100, 300.0, 150.0, &config, 1, None);
    assert_eq!(initial.start_index, 8);
    assert_eq!(initial.end_index, 17);
    assert_eq!(initial.rendered_len(), 9);
    assert_eq!(initial.top_spacer_px, 240.0);
    assert_eq!(initial.bottom_spacer_px, 83.0 * 30.0);
    assert!(!initial.animate_transitions);

    // 相同代际：允许平滑过渡。
    let steady = compute_virtual_window(100, 300.0, 150.0, &config, 1, Some(1));
    assert!(steady.animate_transitions);

    // 代际变化：强制抑制 Ghost 动画。
    let reset = compute_virtual_window(100, 0.0, 150.0, &config, 2, Some(1));
    assert_eq!(reset.start_index, 0);
    assert_eq!(reset.end_index, 7);
    assert!(!reset.animate_transitions);

    // 空数据集边界。
    let empty = compute_virtual_window(0, 120.0, 150.0, &config, 3, Some(3));
    assert!(empty.is_empty());
    assert_eq!(empty.top_spacer_px, 0.0);
    assert_eq!(empty.bottom_spacer_px, 0.0);
}

#[test]
fn clamp_floating_offset_respects_safe_insets_and_small_viewports() {
    let config = FloatingPlacementConfig {
        panel_width: 300.0,
        panel_height: 400.0,
        safe_insets: SafeInsets {
            top: 32.0,
            right: 16.0,
            bottom: 24.0,
            left: 8.0,
        },
        margin: 10.0,
    };
    let viewport = ViewportSize::new(1280.0, 720.0);

    let clamped_low = clamp_floating_offset(FloatingOffset::new(-50.0, -20.0), viewport, &config);
    assert_eq!(clamped_low, FloatingOffset::new(18.0, 42.0));

    let clamped_high =
        clamp_floating_offset(FloatingOffset::new(2000.0, 2000.0), viewport, &config);
    assert_eq!(clamped_high, FloatingOffset::new(954.0, 286.0));

    let clamped_nan = clamp_floating_offset(
        FloatingOffset::new(f32::NAN, f32::INFINITY),
        viewport,
        &config,
    );
    assert_eq!(clamped_nan, FloatingOffset::new(18.0, 42.0));

    // 小视口不 panic，回退至左/上安全起点。
    let tiny = clamp_floating_offset(
        FloatingOffset::new(500.0, 500.0),
        ViewportSize::new(200.0, 200.0),
        &config,
    );
    assert_eq!(tiny, FloatingOffset::new(18.0, 42.0));
}

#[test]
fn action_decoder_and_reducer_handle_all_history_events() {
    let snapshot = sample_tree_snapshot();
    let mut state = HistoryPanelViewState::floating()
        .with_scroll_persistence(ScrollPersistence::Persist(PersistKey::new("history.test")));
    assert_eq!(state.mode, HistoryPanelMode::Floating);
    assert_eq!(
        state.scroll_persistence(),
        &ScrollPersistence::Persist(PersistKey::new("history.test"))
    );

    let rows = snapshot.flatten_visible(&state.expanded_ids);
    assert_eq!(
        HistoryPanelActionDecoder::decode(HISTORY_UNDO_KEY, &rows),
        Some(HistoryPanelEvent::Undo)
    );
    assert_eq!(
        HistoryPanelActionDecoder::decode(HISTORY_REDO_KEY, &rows),
        Some(HistoryPanelEvent::Redo)
    );
    assert_eq!(
        HistoryPanelActionDecoder::decode(HISTORY_CLEAR_KEY, &rows),
        Some(HistoryPanelEvent::Clear)
    );
    assert_eq!(
        HistoryPanelActionDecoder::decode(HISTORY_EXPAND_ALL_KEY, &rows),
        Some(HistoryPanelEvent::ExpandAll)
    );
    assert_eq!(
        HistoryPanelActionDecoder::decode(HISTORY_COLLAPSE_ALL_KEY, &rows),
        Some(HistoryPanelEvent::CollapseAll)
    );
    assert_eq!(
        HistoryPanelActionDecoder::decode(HISTORY_CLOSE_KEY, &rows),
        Some(HistoryPanelEvent::Close)
    );
    assert_eq!(
        HistoryPanelActionDecoder::decode(HistoryPanelActionDecoder::jump_to_key(1), &rows),
        Some(HistoryPanelEvent::JumpTo(HistoryNodeId::new("leaf-1")))
    );
    assert_eq!(
        HistoryPanelActionDecoder::decode(HistoryPanelActionDecoder::toggle_group_key(0), &rows),
        Some(HistoryPanelEvent::ToggleGroup(HistoryNodeId::new(
            "group-1"
        )))
    );
    // 非分组行与越界索引必须安全返回 None。
    assert_eq!(
        HistoryPanelActionDecoder::decode(HistoryPanelActionDecoder::toggle_group_key(1), &rows),
        None
    );
    assert_eq!(
        HistoryPanelActionDecoder::decode(HistoryPanelActionDecoder::jump_to_key(99), &rows),
        None
    );
    assert_eq!(HistoryPanelActionDecoder::decode(0x1234_5678, &rows), None);

    let viewport = ViewportSize::new(1024.0, 768.0);
    assert!(apply_history_panel_event(
        &mut state,
        &snapshot,
        &HistoryPanelEvent::ExpandAll,
        viewport
    ));
    assert!(state.is_expanded(&HistoryNodeId::new("group-1")));
    assert!(!apply_history_panel_event(
        &mut state,
        &snapshot,
        &HistoryPanelEvent::ExpandAll,
        viewport
    ));
    assert!(apply_history_panel_event(
        &mut state,
        &snapshot,
        &HistoryPanelEvent::CollapseAll,
        viewport
    ));
    assert!(state.expanded_ids.is_empty());
    assert!(apply_history_panel_event(
        &mut state,
        &snapshot,
        &HistoryPanelEvent::SetFloatingOffset(FloatingOffset::new(-10.0, 20.0)),
        viewport
    ));
    assert!(state.floating_offset.x >= state.floating_config.margin);
    assert!(!apply_history_panel_event(
        &mut state,
        &snapshot,
        &HistoryPanelEvent::Undo,
        viewport
    ));
    assert!(state.sync_dataset_epoch(snapshot.dataset_epoch));
    assert!(!state.sync_dataset_epoch(snapshot.dataset_epoch));
}

#[test]
fn history_panel_i18n_covers_all_seven_locales() {
    for locale in Locale::ALL {
        let s = SurfaceStrings::for_locale(locale);
        for text in [
            s.history_panel_title,
            s.history_panel_action_undo,
            s.history_panel_action_redo,
            s.history_panel_action_jump,
            s.history_panel_action_clear,
            s.history_panel_action_expand_all,
            s.history_panel_action_collapse_all,
            s.history_panel_action_close,
            s.history_panel_mode_embedded,
            s.history_panel_mode_floating,
            s.history_panel_empty,
            s.history_panel_badge_active,
            s.history_panel_badge_redo,
            s.history_panel_badge_branch,
            s.history_panel_kind_split,
            s.history_panel_kind_merge,
            s.history_panel_kind_dock,
            s.history_panel_kind_resize,
            s.history_panel_landmark_label,
            s.history_panel_action_expand_group,
            s.history_panel_action_collapse_group,
            s.history_panel_action_switch_embedded,
            s.history_panel_action_switch_floating,
            s.history_panel_action_locate_current,
            s.history_panel_action_clear_search,
            s.history_panel_search_placeholder,
            s.history_panel_no_match,
        ] {
            assert!(
                !text.trim().is_empty(),
                "empty locale string for {locale:?}"
            );
        }
    }
}

#[test]
fn history_panel_group_expansion_helpers_and_mode_toggle_and_locate() {
    let snapshot = sample_tree_snapshot();
    let mut state = HistoryPanelViewState::embedded();
    let viewport = ViewportSize::new(1280.0, 720.0);

    assert!(state.are_all_groups_collapsed(&snapshot));
    assert!(!state.are_all_groups_expanded(&snapshot));

    assert!(apply_history_panel_event(
        &mut state,
        &snapshot,
        &HistoryPanelEvent::ExpandAll,
        viewport
    ));
    assert!(state.are_all_groups_expanded(&snapshot));
    assert!(!state.are_all_groups_collapsed(&snapshot));

    assert!(apply_history_panel_event(
        &mut state,
        &snapshot,
        &HistoryPanelEvent::ToggleMode,
        viewport
    ));
    assert_eq!(state.mode, HistoryPanelMode::Floating);
    assert!(apply_history_panel_event(
        &mut state,
        &snapshot,
        &HistoryPanelEvent::ToggleMode,
        viewport
    ));
    assert_eq!(state.mode, HistoryPanelMode::Embedded);

    assert!(apply_history_panel_event(
        &mut state,
        &snapshot,
        &HistoryPanelEvent::LocateCurrent,
        viewport
    ));
    assert_eq!(
        state.selected_node_id.as_ref().map(HistoryNodeId::as_str),
        Some("leaf-1")
    );
    assert!(!apply_history_panel_event(
        &mut state,
        &snapshot,
        &HistoryPanelEvent::LocateCurrent,
        viewport
    ));
}

#[test]
fn history_panel_stable_node_keys_and_escape_event() {
    let snapshot = sample_tree_snapshot();
    let mut state = HistoryPanelViewState::embedded();
    state.expanded_ids.insert(HistoryNodeId::new("group-1"));
    let rows = snapshot.flatten_visible(&state.expanded_ids);

    let jump_key = HistoryPanelActionDecoder::jump_to_node_key(&HistoryNodeId::new("group-1/b"));
    assert_eq!(
        HistoryPanelActionDecoder::decode(jump_key, &rows),
        Some(HistoryPanelEvent::JumpTo(HistoryNodeId::new("group-1/b")))
    );
    let toggle_key =
        HistoryPanelActionDecoder::toggle_group_node_key(&HistoryNodeId::new("group-1"));
    assert_eq!(
        HistoryPanelActionDecoder::decode(toggle_key, &rows),
        Some(HistoryPanelEvent::ToggleGroup(HistoryNodeId::new(
            "group-1"
        )))
    );
    assert_eq!(
        HistoryPanelActionDecoder::decode(HISTORY_TOGGLE_MODE_KEY, &rows),
        Some(HistoryPanelEvent::ToggleMode)
    );
    assert_eq!(
        HistoryPanelActionDecoder::decode(HISTORY_LOCATE_CURRENT_KEY, &rows),
        Some(HistoryPanelEvent::LocateCurrent)
    );
    assert_eq!(
        HistoryPanelActionDecoder::decode(HISTORY_CLEAR_SEARCH_KEY, &rows),
        Some(HistoryPanelEvent::SetSearchQuery(String::new()))
    );

    // Embedded 模式下 Escape 仅在有搜索过滤时清空搜索；Floating 模式下关闭面板。
    assert_eq!(HistoryPanelActionDecoder::escape_event(&state), None);
    state.search_query = "child".to_owned();
    assert_eq!(
        HistoryPanelActionDecoder::escape_event(&state),
        Some(HistoryPanelEvent::SetSearchQuery(String::new()))
    );
    state.search_query.clear();
    state.mode = HistoryPanelMode::Floating;
    assert_eq!(
        HistoryPanelActionDecoder::escape_event(&state),
        Some(HistoryPanelEvent::Close)
    );
}

#[test]
fn history_panel_search_filter_and_keyboard_selection() {
    let snapshot = sample_tree_snapshot();
    let mut state = HistoryPanelViewState::embedded();
    state.expanded_ids.insert(HistoryNodeId::new("group-1"));
    let all_rows = snapshot.flatten_visible(&state.expanded_ids);
    let viewport = ViewportSize::new(1280.0, 720.0);

    assert!(apply_history_panel_event(
        &mut state,
        &snapshot,
        &HistoryPanelEvent::SetSearchQuery("CHILD b".to_owned()),
        viewport
    ));
    let filtered = state.filter_rows(all_rows.clone());
    assert_eq!(filtered.len(), 1);
    assert_eq!(filtered[0].node_id.as_str(), "group-1/b");

    state.selected_node_id = None;
    assert_eq!(
        move_history_selection(&mut state, &all_rows, 1)
            .as_ref()
            .map(HistoryNodeId::as_str),
        Some("group-1")
    );
    state.selected_node_id = Some(HistoryNodeId::new("group-1"));
    assert_eq!(
        move_history_selection(&mut state, &all_rows, 1)
            .as_ref()
            .map(HistoryNodeId::as_str),
        Some("group-1/a")
    );
    state.selected_node_id = Some(HistoryNodeId::new("group-1"));
    assert_eq!(
        move_history_selection(&mut state, &all_rows, -1)
            .as_ref()
            .map(HistoryNodeId::as_str),
        Some("group-1")
    );
    state.selected_node_id = None;
    assert_eq!(move_history_selection(&mut state, &[], 1), None);
}

#[test]
fn non_finite_and_extreme_virtual_window_and_locate_bounds_stay_finite() {
    let extreme_cfg = VirtualScrollConfig {
        row_height: 1.0e38,
        overscan_rows: 2,
    };
    let win = compute_virtual_window(100, f32::NAN, f32::INFINITY, &extreme_cfg, 1, Some(1));
    assert!(win.top_spacer_px.is_finite());
    assert!(win.bottom_spacer_px.is_finite());
    assert!(win.start_index <= win.end_index && win.end_index <= 100);

    let neg_win = compute_virtual_window(
        50,
        -200.0,
        -100.0,
        &VirtualScrollConfig {
            row_height: -12.0,
            overscan_rows: 1,
        },
        2,
        Some(1),
    );
    assert_eq!(neg_win.start_index, 0);
    assert!(neg_win.top_spacer_px.is_finite());
    assert!(neg_win.bottom_spacer_px.is_finite());

    let mut state = HistoryPanelViewState::embedded().with_virtual_config(extreme_cfg);
    let _ = state.floating_layout_mode(f32::NAN);
    let _ = state.floating_layout_mode(-50.0);
    let snapshot = sample_tree_snapshot();
    state.expanded_ids.insert(HistoryNodeId::new("group-1"));
    assert!(apply_history_panel_event(
        &mut state,
        &snapshot,
        &HistoryPanelEvent::LocateCurrent,
        ViewportSize::new(1280.0, 720.0),
    ));
    assert!(state.scroll_offset_y.is_finite());
}

#[test]
fn group_expansion_summary_matches_empty_collapsed_partial_and_expanded_states() {
    let empty = HistoryTreeSnapshot::empty();
    let state = HistoryPanelViewState::embedded();
    assert_eq!(
        empty.group_expansion_summary(&state.expanded_ids),
        (false, false, true)
    );

    let snapshot = sample_tree_snapshot();
    assert_eq!(
        snapshot.group_expansion_summary(&state.expanded_ids),
        (true, false, true)
    );
    assert!(!state.are_all_groups_expanded(&snapshot));
    assert!(state.are_all_groups_collapsed(&snapshot));

    let mut expanded_state = state;
    assert!(expanded_state.expand_all(&snapshot));
    assert_eq!(
        snapshot.group_expansion_summary(&expanded_state.expanded_ids),
        (true, true, false)
    );
    assert!(expanded_state.are_all_groups_expanded(&snapshot));
    assert!(!expanded_state.are_all_groups_collapsed(&snapshot));
}

#[test]
fn deep_nested_history_tree_traversals_do_not_stack_overflow() {
    const DEPTH: usize = 12_000;
    let mut node = HistoryNodeProjection::new(format!("n-{DEPTH}"), "leaf");
    let mut expanded = BTreeSet::new();
    for depth in (0..DEPTH).rev() {
        let id = HistoryNodeId::new(format!("n-{depth}"));
        expanded.insert(id.clone());
        node = HistoryNodeProjection::new(id, format!("g-{depth}")).with_children(vec![node]);
    }
    let mut snapshot = HistoryTreeSnapshot::new(vec![node]);
    assert_eq!(snapshot.total_count(), DEPTH + 1);
    assert_eq!(snapshot.collect_group_ids().len(), DEPTH);
    assert_eq!(
        snapshot.group_expansion_summary(&expanded),
        (true, true, false)
    );
    let leaf_id = HistoryNodeId::new(format!("n-{DEPTH}"));
    assert_eq!(snapshot.visible_index_of(&leaf_id, &expanded), Some(DEPTH));
    let flat = snapshot.flatten_visible(&expanded);
    assert_eq!(flat.len(), DEPTH + 1);
    assert_eq!(flat[DEPTH].node_id, leaf_id);
    assert_eq!(flat[DEPTH].depth, DEPTH);

    // 显式迭代析构深层节点链，避免默认递归 Drop 在调试态耗尽测试线程栈。
    let mut cur = snapshot.roots.pop();
    while let Some(mut item) = cur {
        cur = item.children.pop();
    }
}

#[test]
fn virtual_window_huge_row_height_clamps_spacer_instead_of_collapsing_to_zero() {
    let cfg = VirtualScrollConfig {
        row_height: f32::MAX,
        overscan_rows: 0,
    };
    let win = compute_virtual_window(10, 0.0, 100.0, &cfg, 1, Some(1));
    assert_eq!(win.start_index, 0);
    assert_eq!(win.end_index, 1);
    assert_eq!(win.top_spacer_px, 0.0);
    assert_eq!(win.bottom_spacer_px, f32::MAX);
}

#[test]
fn history_unicode_filter_matches_case_insensitively_without_false_negatives() {
    let snapshot = HistoryTreeSnapshot::new(vec![
        HistoryNodeProjection::new("u1", "Café Render").with_detail("Über pass"),
        HistoryNodeProjection::new("u2", "Plain ASCII"),
    ]);
    let rows = snapshot.flatten_visible(&BTreeSet::new());
    let mut state = HistoryPanelViewState::embedded();
    state.search_query = "CAFÉ".to_owned();
    let matched = state.filter_rows(rows.clone());
    assert_eq!(matched.len(), 1);
    assert_eq!(matched[0].node_id.as_str(), "u1");

    state.search_query = "über".to_owned();
    let matched_detail = state.filter_rows(rows);
    assert_eq!(matched_detail.len(), 1);
    assert_eq!(matched_detail[0].node_id.as_str(), "u1");
}
