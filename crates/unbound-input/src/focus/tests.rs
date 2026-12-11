//! 焦点架构（`FocusTree`、`FocusScope`、`FocusManager`）无头单元测试矩阵。

use super::{
    F6Result, FocusCause, FocusConfig, FocusId, FocusKey, FocusManager, FocusNode, FocusScope,
    FocusTrapLevel, FocusTree, FocusVisualPolicy, ReturnFocusEntry, RovingKey, RovingOrientation,
    RovingPolicy, ScopeId, TabNavigationMode, TextInputMode,
};

const fn fid(raw: u64) -> FocusId {
    FocusId::new(raw)
}

const fn sid(raw: u64) -> ScopeId {
    ScopeId::from_raw(raw)
}

fn build_linear_tree(ids: &[u64]) -> FocusTree {
    let mut tree = FocusTree::new();
    for &id in ids {
        tree.push_node(FocusNode::new(fid(id)));
    }
    tree
}

#[test]
fn arena_clear_reuses_capacity_across_frames() {
    let mut tree = FocusTree::new();
    for round in 0..3 {
        tree.clear();
        tree.begin_scope(FocusScope::new(sid(100)));
        for i in 1..=32 {
            tree.push_node(FocusNode::new(fid(i)));
        }
        tree.end_scope();
        assert_eq!(tree.node_count(), 32);
        assert_eq!(tree.scope_count(), 2);
        if round == 0 {
            assert!(tree.node_capacity() >= 32);
            assert!(tree.scope_capacity() >= 2);
        }
    }
    let cap_nodes = tree.node_capacity();
    let cap_scopes = tree.scope_capacity();
    tree.clear();
    tree.begin_scope(FocusScope::new(sid(100)));
    for i in 1..=32 {
        tree.push_node(FocusNode::new(fid(i)));
    }
    tree.end_scope();
    assert_eq!(tree.node_capacity(), cap_nodes);
    assert_eq!(tree.scope_capacity(), cap_scopes);
}

#[test]
fn reconcile_o1_fast_path_skips_when_unchanged() {
    let mut tree = build_linear_tree(&[1, 2, 3]);
    let mut manager = FocusManager::default();
    assert!(
        manager
            .request_focus_in_tree(&tree, fid(2), FocusCause::Keyboard)
            .is_some()
    );

    assert!(manager.reconcile(&tree).is_none());
    assert!(!manager.last_reconcile_was_fast_path());

    // 拓扑、陷阱与挂起请求均未变化时命中 O(1) 快速跳过。
    assert!(manager.reconcile(&tree).is_none());
    assert!(manager.last_reconcile_was_fast_path());

    // 拓扑变化后必须退出快速路径。
    tree.clear();
    tree.push_node(FocusNode::new(fid(1)));
    tree.push_node(FocusNode::new(fid(2)));
    tree.push_node(FocusNode::new(fid(3)).with_enabled(false));
    assert!(manager.reconcile(&tree).is_none());
    assert!(!manager.last_reconcile_was_fast_path());

    // 稳定帧再次命中快速路径。
    assert!(manager.reconcile(&tree).is_none());
    assert!(manager.last_reconcile_was_fast_path());
}

#[test]
fn tab_and_shift_tab_cycle_in_root_scope() {
    let tree = build_linear_tree(&[10, 20, 30]);
    let mut manager = FocusManager::default();

    assert_eq!(
        manager
            .handle_key(&tree, FocusKey::Tab)
            .and_then(|ev| ev.to),
        Some(fid(10))
    );
    assert_eq!(
        manager
            .handle_key(&tree, FocusKey::Tab)
            .and_then(|ev| ev.to),
        Some(fid(20))
    );
    assert_eq!(
        manager
            .handle_key(&tree, FocusKey::Tab)
            .and_then(|ev| ev.to),
        Some(fid(30))
    );
    assert_eq!(
        manager
            .handle_key(&tree, FocusKey::Tab)
            .and_then(|ev| ev.to),
        Some(fid(10))
    );
    assert_eq!(
        manager
            .handle_key(&tree, FocusKey::ShiftTab)
            .and_then(|ev| ev.to),
        Some(fid(30))
    );
}

#[test]
fn tab_skips_disabled_and_non_tab_stop_nodes() {
    let mut tree = FocusTree::new();
    tree.push_node(FocusNode::new(fid(1)));
    tree.push_node(FocusNode::new(fid(2)).with_enabled(false));
    tree.push_node(FocusNode::new(fid(3)).with_tab_stop(false));
    tree.push_node(
        FocusNode::new(fid(4))
            .with_enabled(false)
            .with_focusable_when_disabled(true),
    );
    tree.begin_scope(FocusScope::new(sid(50)).with_enabled(false));
    tree.push_node(FocusNode::new(fid(5)).with_focusable_when_disabled(true));
    tree.end_scope();
    tree.push_node(FocusNode::new(fid(6)));

    assert!(!tree.is_focusable(fid(2)));
    assert!(tree.is_focusable(fid(3)));
    assert!(!tree.is_tab_stop(fid(3)));
    assert!(tree.is_focusable(fid(4)));
    assert!(!tree.is_focusable(fid(5)));

    let mut manager = FocusManager::default();
    assert_eq!(
        manager.handle_tab(&tree, false).and_then(|e| e.to),
        Some(fid(1))
    );
    assert_eq!(
        manager.handle_tab(&tree, false).and_then(|e| e.to),
        Some(fid(4))
    );
    assert_eq!(
        manager.handle_tab(&tree, false).and_then(|e| e.to),
        Some(fid(6))
    );
    assert_eq!(
        manager.handle_tab(&tree, false).and_then(|e| e.to),
        Some(fid(1))
    );
}

#[test]
fn tab_from_non_tab_stop_moves_to_adjacent_tab_stop() {
    let mut tree = FocusTree::new();
    tree.push_node(FocusNode::new(fid(1)));
    tree.push_node(FocusNode::new(fid(2)).with_tab_stop(false));
    tree.push_node(FocusNode::new(fid(3)));

    let mut manager = FocusManager::default();
    manager.request_focus_in_tree(&tree, fid(2), FocusCause::Pointer);
    assert_eq!(manager.focused(), Some(fid(2)));

    assert_eq!(
        manager.handle_tab(&tree, false).and_then(|e| e.to),
        Some(fid(3))
    );

    manager.request_focus_in_tree(&tree, fid(2), FocusCause::Pointer);
    assert_eq!(
        manager.handle_tab(&tree, true).and_then(|e| e.to),
        Some(fid(1))
    );
}

#[test]
fn local_tab_index_stable_sort_and_zero_fast_path() {
    let mut tree = FocusTree::new();
    tree.begin_scope(FocusScope::new(sid(100)));
    tree.push_node(FocusNode::new(fid(1)).with_tab_index(2));
    tree.push_node(FocusNode::new(fid(2)).with_tab_index(0));
    tree.push_node(FocusNode::new(fid(3)).with_tab_index(-1));
    tree.push_node(FocusNode::new(fid(4)).with_tab_index(0));
    tree.push_node(FocusNode::new(fid(5)).with_tab_index(2));
    tree.end_scope();

    tree.begin_scope(FocusScope::new(sid(200)));
    tree.push_node(FocusNode::new(fid(10)));
    tree.push_node(FocusNode::new(fid(11)));
    tree.end_scope();

    let mut manager = FocusManager::default();
    let mut visited = Vec::new();
    for _ in 0..7 {
        let next = manager
            .handle_tab(&tree, false)
            .and_then(|e| e.to)
            .expect("tab stop should exist");
        visited.push(next.raw());
    }
    assert_eq!(visited, vec![3, 2, 4, 1, 5, 10, 11]);
}

#[test]
fn tab_navigation_mode_local_vs_cycle() {
    let mut tree = FocusTree::new();
    tree.push_node(FocusNode::new(fid(1)));
    tree.begin_scope(FocusScope::new(sid(100)).with_navigation(TabNavigationMode::Local));
    tree.push_node(FocusNode::new(fid(2)));
    tree.push_node(FocusNode::new(fid(3)));
    tree.end_scope();
    tree.begin_scope(FocusScope::new(sid(200)).with_navigation(TabNavigationMode::Cycle));
    tree.push_node(FocusNode::new(fid(4)));
    tree.push_node(FocusNode::new(fid(5)));
    tree.end_scope();

    let mut manager = FocusManager::default();
    // 从 1 经 Local 作用域顺延进入 Cycle 作用域的 4。
    assert_eq!(
        manager.handle_tab(&tree, false).and_then(|e| e.to),
        Some(fid(1))
    );
    assert_eq!(
        manager.handle_tab(&tree, false).and_then(|e| e.to),
        Some(fid(2))
    );
    assert_eq!(
        manager.handle_tab(&tree, false).and_then(|e| e.to),
        Some(fid(3))
    );
    assert_eq!(
        manager.handle_tab(&tree, false).and_then(|e| e.to),
        Some(fid(4))
    );
    // 进入 Cycle 作用域后在 4 <-> 5 闭环循环。
    assert_eq!(
        manager.handle_tab(&tree, false).and_then(|e| e.to),
        Some(fid(5))
    );
    assert_eq!(
        manager.handle_tab(&tree, false).and_then(|e| e.to),
        Some(fid(4))
    );
    assert_eq!(
        manager.handle_tab(&tree, true).and_then(|e| e.to),
        Some(fid(5))
    );
}

#[test]
fn tab_navigation_mode_once_collapses_scope_and_restores_last_focused() {
    let mut tree = FocusTree::new();
    tree.push_node(FocusNode::new(fid(1)));
    tree.begin_scope(FocusScope::new(sid(100)).with_navigation(TabNavigationMode::Once));
    tree.push_node(FocusNode::new(fid(10)));
    tree.push_node(FocusNode::new(fid(11)));
    tree.push_node(FocusNode::new(fid(12)));
    tree.end_scope();
    tree.push_node(FocusNode::new(fid(2)));

    let mut manager = FocusManager::default();
    // 先记录 Once 作用域内的上次聚焦节点为 11。
    manager.request_focus_in_tree(&tree, fid(11), FocusCause::Pointer);
    manager.request_focus_in_tree(&tree, fid(1), FocusCause::Keyboard);

    // Tab 进入 Once 作用域直接落到记忆项 11。
    assert_eq!(
        manager.handle_tab(&tree, false).and_then(|e| e.to),
        Some(fid(11))
    );
    // 再次 Tab 直接离开 Once 作用域到 2。
    assert_eq!(
        manager.handle_tab(&tree, false).and_then(|e| e.to),
        Some(fid(2))
    );
    // Shift+Tab 回到 Once 作用域的记忆项 11。
    assert_eq!(
        manager.handle_tab(&tree, true).and_then(|e| e.to),
        Some(fid(11))
    );
}

#[test]
fn self_focusable_scope_receives_focus_and_participates_in_tab() {
    let mut tree = FocusTree::new();
    tree.begin_scope(FocusScope::new(sid(100)).with_self_focusable(true));
    tree.push_node(FocusNode::new(fid(101)));
    tree.end_scope();
    tree.push_node(FocusNode::new(fid(200)));

    assert!(tree.contains(fid(100)));
    assert!(tree.is_focusable(fid(100)));
    assert_eq!(
        tree.ancestors(fid(100)).as_slice(),
        &[sid(100), ScopeId::ROOT]
    );

    let mut manager = FocusManager::default();
    assert_eq!(
        manager.handle_tab(&tree, false).and_then(|e| e.to),
        Some(fid(100))
    );
    assert_eq!(
        manager.handle_tab(&tree, false).and_then(|e| e.to),
        Some(fid(101))
    );
    assert_eq!(
        manager.handle_tab(&tree, false).and_then(|e| e.to),
        Some(fid(200))
    );
}

#[test]
fn f6_non_modal_cycles_landmarks_and_restores_last_focused() {
    let mut tree = FocusTree::new();
    tree.begin_scope(FocusScope::new(sid(10)).with_landmark(true));
    tree.push_node(FocusNode::new(fid(11)));
    tree.push_node(FocusNode::new(fid(12)));
    tree.end_scope();
    tree.begin_scope(FocusScope::new(sid(20)).with_landmark(true));
    tree.push_node(FocusNode::new(fid(21)));
    tree.push_node(FocusNode::new(fid(22)));
    tree.end_scope();

    let mut manager = FocusManager::default();
    // 预先记忆第二个地标上次停留在 22，第一个地标停留在 12。
    manager.request_focus_in_tree(&tree, fid(22), FocusCause::Pointer);
    manager.request_focus_in_tree(&tree, fid(12), FocusCause::Pointer);

    let res = manager.handle_f6(&tree, false);
    assert!(matches!(res, F6Result::Moved(ref ev) if ev.to == Some(fid(22))));
    assert!(manager.focus_visual(fid(22)).show_focus_ring);

    let res_back = manager.handle_f6(&tree, true);
    assert!(matches!(res_back, F6Result::Moved(ref ev) if ev.to == Some(fid(12))));
}

#[test]
fn f6_non_modal_passthrough_when_single_or_zero_landmarks() {
    let mut tree = FocusTree::new();
    tree.begin_scope(FocusScope::new(sid(10)).with_landmark(true));
    tree.push_node(FocusNode::new(fid(11)));
    tree.end_scope();

    let mut manager = FocusManager::default();
    manager.request_focus_in_tree(&tree, fid(11), FocusCause::Keyboard);
    assert_eq!(manager.handle_f6(&tree, false), F6Result::PassThrough);
    assert_eq!(manager.handle_f6(&tree, true), F6Result::PassThrough);
}

#[test]
fn f6_modal_isolates_landmarks_and_consumes_when_single() {
    let mut tree = FocusTree::new();
    tree.begin_scope(FocusScope::new(sid(10)).with_landmark(true));
    tree.push_node(FocusNode::new(fid(11)));
    tree.end_scope();
    tree.begin_scope(FocusScope::new(sid(20)).with_landmark(true));
    tree.push_node(FocusNode::new(fid(21)));
    tree.end_scope();
    // 模态对话框内仅有 1 个地标。
    tree.begin_scope(FocusScope::new(sid(300)));
    tree.begin_scope(FocusScope::new(sid(310)).with_landmark(true));
    tree.push_node(FocusNode::new(fid(311)));
    tree.end_scope();
    tree.end_scope();

    let mut manager = FocusManager::default();
    manager.push_trap(sid(300), FocusTrapLevel::Modal);
    manager.request_focus_in_tree(&tree, fid(311), FocusCause::Keyboard);

    // 模态内 <= 1 个地标必须原地消费，禁止逃逸到背景地标或 Step 5。
    assert_eq!(manager.handle_f6(&tree, false), F6Result::Consumed);
    assert_eq!(manager.focused(), Some(fid(311)));

    // 模态内存在 2 个地标时，仅在模态子树内环切。
    tree.clear();
    tree.begin_scope(FocusScope::new(sid(10)).with_landmark(true));
    tree.push_node(FocusNode::new(fid(11)));
    tree.end_scope();
    tree.begin_scope(FocusScope::new(sid(300)));
    tree.begin_scope(FocusScope::new(sid(310)).with_landmark(true));
    tree.push_node(FocusNode::new(fid(311)));
    tree.end_scope();
    tree.begin_scope(FocusScope::new(sid(320)).with_landmark(true));
    tree.push_node(FocusNode::new(fid(321)));
    tree.end_scope();
    tree.end_scope();

    let res1 = manager.handle_f6(&tree, false);
    assert!(matches!(res1, F6Result::Moved(ref ev) if ev.to == Some(fid(321))));
    let res2 = manager.handle_f6(&tree, false);
    assert!(matches!(res2, F6Result::Moved(ref ev) if ev.to == Some(fid(311))));
}

#[test]
fn roving_linear_horizontal_vertical_both_and_wrap() {
    let mut tree = FocusTree::new();
    tree.begin_scope(
        FocusScope::new(sid(100))
            .with_roving(RovingPolicy::linear(RovingOrientation::Horizontal, true)),
    );
    tree.push_node(FocusNode::new(fid(1)));
    tree.push_node(FocusNode::new(fid(2)));
    tree.push_node(FocusNode::new(fid(3)));
    tree.end_scope();

    tree.begin_scope(
        FocusScope::new(sid(200))
            .with_roving(RovingPolicy::linear(RovingOrientation::Vertical, false)),
    );
    tree.push_node(FocusNode::new(fid(10)));
    tree.push_node(FocusNode::new(fid(11)));
    tree.end_scope();

    let mut manager = FocusManager::default();
    manager.request_focus_in_tree(&tree, fid(1), FocusCause::Keyboard);
    // 水平漫游忽略 Up/Down。
    assert!(manager.handle_roving(&tree, RovingKey::Down).is_none());
    assert_eq!(
        manager
            .handle_roving(&tree, RovingKey::Right)
            .and_then(|e| e.to),
        Some(fid(2))
    );
    assert_eq!(
        manager
            .handle_roving(&tree, RovingKey::End)
            .and_then(|e| e.to),
        Some(fid(3))
    );
    assert_eq!(
        manager
            .handle_roving(&tree, RovingKey::Right)
            .and_then(|e| e.to),
        Some(fid(1))
    );
    assert_eq!(
        manager
            .handle_roving(&tree, RovingKey::Left)
            .and_then(|e| e.to),
        Some(fid(3))
    );

    // 垂直不回绕漫游。
    manager.request_focus_in_tree(&tree, fid(10), FocusCause::Keyboard);
    assert!(manager.handle_roving(&tree, RovingKey::Up).is_none());
    assert_eq!(
        manager
            .handle_roving(&tree, RovingKey::Down)
            .and_then(|e| e.to),
        Some(fid(11))
    );
    assert!(manager.handle_roving(&tree, RovingKey::Down).is_none());
}

#[test]
fn roving_grid_navigation_and_wrap() {
    let mut tree = FocusTree::new();
    tree.begin_scope(FocusScope::new(sid(100)).with_roving(RovingPolicy::grid(2, false)));
    tree.push_node(FocusNode::new(fid(10)));
    tree.push_node(FocusNode::new(fid(11)));
    tree.push_node(FocusNode::new(fid(12)));
    tree.push_node(FocusNode::new(fid(13)));
    tree.end_scope();

    let mut manager = FocusManager::default();
    manager.request_focus_in_tree(&tree, fid(10), FocusCause::Keyboard);
    assert_eq!(
        manager
            .handle_roving(&tree, RovingKey::Down)
            .and_then(|e| e.to),
        Some(fid(12))
    );
    assert_eq!(
        manager
            .handle_roving(&tree, RovingKey::Right)
            .and_then(|e| e.to),
        Some(fid(13))
    );
    assert!(manager.handle_roving(&tree, RovingKey::Right).is_none());
    assert_eq!(
        manager
            .handle_roving(&tree, RovingKey::Up)
            .and_then(|e| e.to),
        Some(fid(11))
    );
    assert_eq!(
        manager
            .handle_roving(&tree, RovingKey::Home)
            .and_then(|e| e.to),
        Some(fid(10))
    );
}

#[test]
fn roving_tree_returns_none_for_left_right() {
    let mut tree = FocusTree::new();
    tree.begin_scope(FocusScope::new(sid(100)).with_roving(RovingPolicy::tree(true)));
    tree.push_node(FocusNode::new(fid(1)));
    tree.push_node(FocusNode::new(fid(2)));
    tree.push_node(FocusNode::new(fid(3)));
    tree.end_scope();

    let mut manager = FocusManager::default();
    manager.request_focus_in_tree(&tree, fid(1), FocusCause::Keyboard);

    assert!(manager.handle_roving(&tree, RovingKey::Left).is_none());
    assert!(manager.handle_roving(&tree, RovingKey::Right).is_none());
    assert_eq!(
        manager
            .handle_roving(&tree, RovingKey::Down)
            .and_then(|e| e.to),
        Some(fid(2))
    );
    assert_eq!(
        manager
            .handle_roving(&tree, RovingKey::End)
            .and_then(|e| e.to),
        Some(fid(3))
    );
    assert_eq!(
        manager
            .handle_roving(&tree, RovingKey::Down)
            .and_then(|e| e.to),
        Some(fid(1))
    );
}

#[test]
fn roving_combined_with_once_scope_workflow() {
    let mut tree = FocusTree::new();
    tree.push_node(FocusNode::new(fid(1)));
    tree.begin_scope(
        FocusScope::new(sid(100))
            .with_navigation(TabNavigationMode::Once)
            .with_roving(RovingPolicy::linear(RovingOrientation::Horizontal, true)),
    );
    tree.push_node(FocusNode::new(fid(10)));
    tree.push_node(FocusNode::new(fid(11)));
    tree.push_node(FocusNode::new(fid(12)));
    tree.end_scope();
    tree.push_node(FocusNode::new(fid(2)));

    let mut manager = FocusManager::default();
    assert_eq!(
        manager.handle_tab(&tree, false).and_then(|e| e.to),
        Some(fid(1))
    );
    assert_eq!(
        manager.handle_tab(&tree, false).and_then(|e| e.to),
        Some(fid(10))
    );
    assert_eq!(
        manager
            .handle_roving(&tree, RovingKey::Right)
            .and_then(|e| e.to),
        Some(fid(11))
    );
    assert_eq!(
        manager.handle_tab(&tree, false).and_then(|e| e.to),
        Some(fid(2))
    );
    assert_eq!(
        manager.handle_tab(&tree, true).and_then(|e| e.to),
        Some(fid(11))
    );
}

#[test]
fn focus_next_and_prev_outside_scope() {
    let mut tree = FocusTree::new();
    tree.push_node(FocusNode::new(fid(1)));
    tree.begin_scope(FocusScope::new(sid(100)).with_navigation(TabNavigationMode::Cycle));
    tree.push_node(FocusNode::new(fid(10)));
    tree.push_node(FocusNode::new(fid(11)));
    tree.end_scope();
    tree.push_node(FocusNode::new(fid(2)));

    let mut manager = FocusManager::default();
    manager.request_focus_in_tree(&tree, fid(10), FocusCause::Keyboard);

    assert_eq!(
        manager.focus_next_outside_scope(&tree).and_then(|e| e.to),
        Some(fid(2))
    );
    manager.request_focus_in_tree(&tree, fid(11), FocusCause::Keyboard);
    assert_eq!(
        manager.focus_prev_outside_scope(&tree).and_then(|e| e.to),
        Some(fid(1))
    );
}

#[test]
fn same_frame_request_focus_and_pending_focus_reconcile() {
    let mut tree = build_linear_tree(&[1, 2]);
    let mut manager = FocusManager::default();

    // 节点已存在时同帧立即生效。
    let ev = manager
        .request_focus_in_tree(&tree, fid(1), FocusCause::Pointer)
        .expect("node 1 exists in current frame");
    assert_eq!(ev.to, Some(fid(1)));
    assert!(manager.pending_focus().is_none());

    // 节点尚未挂载时记入单帧 PendingFocus。
    assert!(
        manager
            .request_focus_in_tree(&tree, fid(99), FocusCause::Keyboard)
            .is_none()
    );
    assert_eq!(
        manager.pending_focus(),
        Some((fid(99), FocusCause::Keyboard))
    );

    // 下一帧挂载后在 reconcile 兑现。
    tree.clear();
    tree.push_node(FocusNode::new(fid(1)));
    tree.push_node(FocusNode::new(fid(2)));
    tree.push_node(FocusNode::new(fid(99)));
    let reconciled = manager
        .reconcile(&tree)
        .expect("pending focus should materialize");
    assert_eq!(reconciled.from, Some(fid(1)));
    assert_eq!(reconciled.to, Some(fid(99)));
    assert_eq!(reconciled.cause, FocusCause::Keyboard);
    assert!(manager.pending_focus().is_none());

    // 仅单帧有效：若下一帧仍不存在则被消耗且不滞留。
    manager.request_focus(fid(888), FocusCause::Programmatic);
    assert!(manager.reconcile(&tree).is_none());
    assert!(manager.pending_focus().is_none());
    assert_eq!(manager.focused(), Some(fid(99)));
}

#[test]
fn fallback_level_1_prefers_next_then_prev_sibling_and_inherits_visual() {
    let mut tree = build_linear_tree(&[1, 2, 3]);
    let mut manager = FocusManager::default();
    manager.request_focus_in_tree(&tree, fid(2), FocusCause::Keyboard);
    assert_eq!(manager.prev_sibling(), Some(fid(1)));
    assert_eq!(manager.next_sibling(), Some(fid(3)));
    assert!(manager.focus_visual(fid(2)).show_focus_ring);

    // 移除 2：优先落到 next_sibling(3)，原因为 Fallback 且继承 visual_active = true。
    tree.clear();
    tree.push_node(FocusNode::new(fid(1)));
    tree.push_node(FocusNode::new(fid(3)));
    let ev = manager.reconcile(&tree).expect("should fallback to 3");
    assert_eq!(ev.from, Some(fid(2)));
    assert_eq!(ev.to, Some(fid(3)));
    assert_eq!(ev.cause, FocusCause::Fallback);
    assert!(manager.focus_visual(fid(3)).show_focus_ring);

    // 再移除 3（此时无 next_sibling）：落到 prev_sibling(1)。
    tree.clear();
    tree.push_node(FocusNode::new(fid(1)));
    let ev2 = manager.reconcile(&tree).expect("should fallback to 1");
    assert_eq!(ev2.to, Some(fid(1)));
    assert_eq!(ev2.cause, FocusCause::Fallback);
    assert!(manager.focus_visual(fid(1)).show_focus_ring);
}

#[test]
fn fallback_level_2_uses_direct_scope_self_focusable() {
    let mut tree = FocusTree::new();
    tree.begin_scope(FocusScope::new(sid(100)).with_self_focusable(true));
    tree.push_node(FocusNode::new(fid(101)));
    tree.end_scope();
    tree.push_node(FocusNode::new(fid(200)));

    let mut manager = FocusManager::default();
    manager.request_focus_in_tree(&tree, fid(101), FocusCause::Pointer);

    // 101 被移除，无同域兄弟 -> Level 2 落到自聚焦的所属域 100，且继承 visual_active = false。
    tree.clear();
    tree.begin_scope(FocusScope::new(sid(100)).with_self_focusable(true));
    tree.end_scope();
    tree.push_node(FocusNode::new(fid(200)));

    let ev = manager
        .reconcile(&tree)
        .expect("should fallback to scope 100");
    assert_eq!(ev.to, Some(fid(100)));
    assert_eq!(ev.cause, FocusCause::Fallback);
    assert!(!manager.focus_visual(fid(100)).show_focus_ring);
}

#[test]
fn fallback_level_3_climbs_ancestor_scopes() {
    let mut tree = FocusTree::new();
    tree.begin_scope(FocusScope::new(sid(10)));
    tree.push_node(FocusNode::new(fid(11)));
    tree.begin_scope(FocusScope::new(sid(20)));
    tree.push_node(FocusNode::new(fid(21)));
    tree.end_scope();
    tree.end_scope();

    let mut manager = FocusManager::default();
    manager.request_focus_in_tree(&tree, fid(21), FocusCause::Keyboard);

    // 整个子域 20 被卸载 -> Level 3 沿祖先链回退到父域 10 的可用子节点 11。
    tree.clear();
    tree.begin_scope(FocusScope::new(sid(10)));
    tree.push_node(FocusNode::new(fid(11)));
    tree.end_scope();

    let ev = manager
        .reconcile(&tree)
        .expect("should climb to ancestor scope 10");
    assert_eq!(ev.to, Some(fid(11)));
    assert_eq!(ev.cause, FocusCause::Fallback);
    assert!(ev.left_scopes.contains(&sid(20)));
}

#[test]
fn fallback_level_3_truncates_at_active_modal_boundary() {
    let mut tree = FocusTree::new();
    tree.push_node(FocusNode::new(fid(1)));
    tree.begin_scope(FocusScope::new(sid(300)));
    tree.push_node(FocusNode::new(fid(301)));
    tree.end_scope();

    let mut manager = FocusManager::default();
    manager.push_trap(sid(300), FocusTrapLevel::Modal);
    manager.request_focus_in_tree(&tree, fid(301), FocusCause::Keyboard);

    // 模态内唯一节点 301 被卸载，背景节点 1 仍存活，但严禁穿透出模态 -> Level 4 归 None。
    tree.clear();
    tree.push_node(FocusNode::new(fid(1)));
    tree.begin_scope(FocusScope::new(sid(300)));
    tree.end_scope();

    let ev = manager
        .reconcile(&tree)
        .expect("should drop to None inside empty modal");
    assert_eq!(ev.from, Some(fid(301)));
    assert_eq!(ev.to, None);
    assert_eq!(ev.cause, FocusCause::Fallback);
}

#[test]
fn fallback_level_4_drops_to_none_when_tree_empty() {
    let mut tree = build_linear_tree(&[1]);
    let mut manager = FocusManager::default();
    manager.request_focus_in_tree(&tree, fid(1), FocusCause::Keyboard);

    tree.clear();
    let ev = manager.reconcile(&tree).expect("should drop to None");
    assert_eq!(ev.to, None);
    assert_eq!(ev.cause, FocusCause::Fallback);
    assert!(!manager.visual_active());
}

#[test]
fn explicit_blur_does_not_trigger_fallback() {
    let tree = build_linear_tree(&[1, 2]);
    let mut manager = FocusManager::default();
    manager.request_focus_in_tree(&tree, fid(1), FocusCause::Keyboard);

    let ev = manager.blur().expect("blur should emit event");
    assert_eq!(ev.from, Some(fid(1)));
    assert_eq!(ev.to, None);
    assert_eq!(ev.cause, FocusCause::Programmatic);

    assert!(manager.reconcile(&tree).is_none());
    assert_eq!(manager.focused(), None);
}

#[test]
fn modal_trap_blocks_pointer_and_programmatic_escape() {
    let mut tree = FocusTree::new();
    tree.push_node(FocusNode::new(fid(1)));
    tree.begin_scope(FocusScope::new(sid(500)));
    tree.push_node(FocusNode::new(fid(501)));
    tree.push_node(FocusNode::new(fid(502)));
    tree.end_scope();

    let mut manager = FocusManager::default();
    manager.request_focus_in_tree(&tree, fid(1), FocusCause::Keyboard);
    manager.push_trap(sid(500), FocusTrapLevel::Modal);

    assert!(!manager.is_allowed_by_trap(&tree, fid(1)));
    assert!(manager.is_allowed_by_trap(&tree, fid(501)));

    // 模态开启后 reconcile 将原本在外部的焦点迁入模态内。
    let ev = manager
        .reconcile(&tree)
        .expect("focus should move into modal");
    assert_eq!(ev.to, Some(fid(501)));

    // 外部指针点击被拒绝。
    assert!(
        manager
            .request_focus_in_tree(&tree, fid(1), FocusCause::Pointer)
            .is_none()
    );
    assert_eq!(manager.focused(), Some(fid(501)));

    // Tab 仅在模态内循环。
    assert_eq!(
        manager.handle_tab(&tree, false).and_then(|e| e.to),
        Some(fid(502))
    );
    assert_eq!(
        manager.handle_tab(&tree, false).and_then(|e| e.to),
        Some(fid(501))
    );
}

#[test]
fn light_dismiss_trap_clears_on_deactivate_without_removing_modal() {
    let mut manager = FocusManager::default();
    manager.push_trap(sid(100), FocusTrapLevel::Modal);
    manager.push_trap(sid(200), FocusTrapLevel::LightDismiss);
    manager.push_trap(sid(201), FocusTrapLevel::LightDismiss);

    assert_eq!(manager.active_modal_scope(), Some(sid(100)));
    let removed = manager.clear_light_dismiss_traps();
    assert_eq!(removed.as_slice(), &[sid(200), sid(201)]);
    assert_eq!(manager.trap_stack().len(), 1);
    assert_eq!(manager.active_modal_scope(), Some(sid(100)));
}

#[test]
fn return_focus_restores_target_and_visual_state_or_skips() {
    let mut tree = FocusTree::new();
    tree.push_node(FocusNode::new(fid(1)));
    tree.begin_scope(FocusScope::new(sid(400)));
    tree.push_node(FocusNode::new(fid(401)));
    tree.end_scope();

    let mut manager = FocusManager::default();
    manager.request_focus_in_tree(&tree, fid(1), FocusCause::Keyboard);
    manager.push_return_focus_for(sid(400));
    manager.push_trap(sid(400), FocusTrapLevel::Modal);
    manager.request_focus_in_tree(&tree, fid(401), FocusCause::Pointer);

    manager.pop_trap(sid(400));
    let ev = manager
        .restore_return_focus(&tree, sid(400), false)
        .expect("should restore focus to 1");
    assert_eq!(ev.to, Some(fid(1)));
    assert_eq!(
        ev.cause,
        FocusCause::Restoration {
            inherit_visible: true
        }
    );
    assert!(manager.focus_visual(fid(1)).show_focus_ring);

    // skip_restore == true 时仅出栈，不覆盖新焦点。
    manager.push_return_focus(ReturnFocusEntry {
        overlay_scope: sid(400),
        target: Some(fid(1)),
        fallback_scope: Some(ScopeId::ROOT),
        prior_visual_active: true,
    });
    manager.request_focus_in_tree(&tree, fid(401), FocusCause::Pointer);
    assert!(
        manager
            .restore_return_focus(&tree, sid(400), true)
            .is_none()
    );
    assert_eq!(manager.focused(), Some(fid(401)));
    assert!(manager.return_focus_stack().is_empty());
}

#[test]
fn return_focus_falls_back_when_original_target_removed() {
    let mut tree = FocusTree::new();
    tree.begin_scope(FocusScope::new(sid(10)));
    tree.push_node(FocusNode::new(fid(11)));
    tree.push_node(FocusNode::new(fid(12)));
    tree.end_scope();
    tree.begin_scope(FocusScope::new(sid(400)));
    tree.push_node(FocusNode::new(fid(401)));
    tree.end_scope();

    let mut manager = FocusManager::default();
    manager.request_focus_in_tree(&tree, fid(11), FocusCause::Pointer);
    manager.push_return_focus_for(sid(400));
    manager.push_trap(sid(400), FocusTrapLevel::Modal);
    manager.request_focus_in_tree(&tree, fid(401), FocusCause::Keyboard);

    // 关闭浮层时原触发按钮 11 已被卸载，回退到同域剩余节点 12，且保持 Restoration 原因与原视觉态 false。
    tree.clear();
    tree.begin_scope(FocusScope::new(sid(10)));
    tree.push_node(FocusNode::new(fid(12)));
    tree.end_scope();

    manager.pop_trap(sid(400));
    let ev = manager
        .restore_return_focus(&tree, sid(400), false)
        .expect("should fallback to 12");
    assert_eq!(ev.to, Some(fid(12)));
    assert_eq!(
        ev.cause,
        FocusCause::Restoration {
            inherit_visible: false
        }
    );
    assert!(!manager.focus_visual(fid(12)).show_focus_ring);
}

#[test]
fn bounded_lru_evicts_oldest_scope_entries() {
    let mut manager = FocusManager::new(FocusConfig {
        visual_policy: FocusVisualPolicy::Auto,
        last_focused_capacity: 3,
    });
    assert_eq!(manager.last_focused_capacity(), 3);

    let mut tree = FocusTree::new();
    for s in 1..=4_u64 {
        tree.begin_scope(FocusScope::new(sid(s * 100)));
        tree.push_node(FocusNode::new(fid(s)));
        tree.end_scope();
    }

    // 每次聚焦都会同时写入该子域与 ROOT，验证总条目不超过上限 3 且最久未使用者被淘汰。
    manager.request_focus_in_tree(&tree, fid(1), FocusCause::Pointer);
    manager.request_focus_in_tree(&tree, fid(2), FocusCause::Pointer);
    manager.request_focus_in_tree(&tree, fid(3), FocusCause::Pointer);
    assert_eq!(manager.last_focused_len(), 3);
    assert_eq!(manager.last_focused_for(sid(100)), None);
    assert_eq!(manager.last_focused_for(sid(200)), Some(fid(2)));
    assert_eq!(manager.last_focused_for(sid(300)), Some(fid(3)));
    assert_eq!(manager.last_focused_for(ScopeId::ROOT), Some(fid(3)));
}

#[test]
fn window_active_preserves_logical_focus_and_hides_ring_and_ime() {
    let mut tree = FocusTree::new();
    tree.push_node(
        FocusNode::new(fid(1)).with_text_input(TextInputMode::active_with_cursor_area(
            true,
            [1.0, 2.0, 3.0, 4.0],
        )),
    );

    let mut manager = FocusManager::default();
    manager.request_focus_in_tree(&tree, fid(1), FocusCause::Keyboard);
    assert!(manager.window_active());
    assert!(manager.focus_visual(fid(1)).focused);
    assert!(manager.focus_visual(fid(1)).show_focus_ring);
    assert!(manager.is_ime_allowed(&tree));

    // 窗口失活：保留逻辑焦点，隐藏焦点环并暂停 IME。
    assert!(manager.set_window_active(false));
    assert_eq!(manager.focused(), Some(fid(1)));
    assert!(manager.focus_visual(fid(1)).focused);
    assert!(!manager.focus_visual(fid(1)).show_focus_ring);
    assert!(manager.is_text_input_active(&tree));
    assert!(!manager.is_ime_allowed(&tree));

    // 窗口重新激活：焦点环与 IME 恢复。
    assert!(manager.set_window_active(true));
    assert!(manager.focus_visual(fid(1)).show_focus_ring);
    assert!(manager.is_ime_allowed(&tree));
}

#[test]
fn focus_visual_policy_auto_always_never() {
    let tree = build_linear_tree(&[1, 2]);
    let mut manager = FocusManager::default();

    manager.request_focus_in_tree(&tree, fid(1), FocusCause::Pointer);
    assert!(!manager.focus_visual(fid(1)).show_focus_ring);

    manager.set_visual_policy(FocusVisualPolicy::Always);
    assert!(manager.focus_visual(fid(1)).show_focus_ring);

    manager.set_window_active(false);
    assert!(!manager.focus_visual(fid(1)).show_focus_ring);
    manager.set_window_active(true);

    manager.set_visual_policy(FocusVisualPolicy::Never);
    manager.request_focus_in_tree(&tree, fid(2), FocusCause::Keyboard);
    assert!(!manager.focus_visual(fid(2)).show_focus_ring);
}

#[test]
fn text_input_mode_decouples_text_protection_from_ime_allowed() {
    let mut tree = FocusTree::new();
    // 密码框：保护单键快捷键，但禁用 IME。
    tree.push_node(FocusNode::new(fid(1)).with_text_input(TextInputMode::active(false)));
    // 普通文本框：同时启用文本保护与 IME，附带光标矩形。
    tree.push_node(
        FocusNode::new(fid(2)).with_text_input(TextInputMode::active_with_cursor_area(
            true,
            [10.0, 20.0, 2.0, 16.0],
        )),
    );
    // 禁用态只读框（focusable_when_disabled）：文本输入态直出 None。
    tree.push_node(
        FocusNode::new(fid(3))
            .with_enabled(false)
            .with_focusable_when_disabled(true)
            .with_text_input(TextInputMode::active(true)),
    );

    let mut manager = FocusManager::default();
    manager.request_focus_in_tree(&tree, fid(1), FocusCause::Pointer);
    assert!(manager.is_text_input_active(&tree));
    assert!(!manager.is_ime_allowed(&tree));

    manager.request_focus_in_tree(&tree, fid(2), FocusCause::Pointer);
    assert!(manager.is_text_input_active(&tree));
    assert!(manager.is_ime_allowed(&tree));
    assert_eq!(
        manager.text_input_mode(&tree).cursor_area(),
        Some([10.0, 20.0, 2.0, 16.0])
    );

    manager.request_focus_in_tree(&tree, fid(3), FocusCause::Pointer);
    assert!(!manager.is_text_input_active(&tree));
    assert!(!manager.is_ime_allowed(&tree));
    assert_eq!(manager.text_input_mode(&tree), TextInputMode::None);
}

#[test]
fn focus_changed_reports_exact_left_and_entered_scopes() {
    let mut tree = FocusTree::new();
    tree.begin_scope(FocusScope::new(sid(10)));
    tree.begin_scope(FocusScope::new(sid(11)));
    tree.push_node(FocusNode::new(fid(1)));
    tree.end_scope();
    tree.begin_scope(FocusScope::new(sid(12)));
    tree.push_node(FocusNode::new(fid(2)));
    tree.end_scope();
    tree.end_scope();

    let mut manager = FocusManager::default();
    let ev1 = manager
        .request_focus_in_tree(&tree, fid(1), FocusCause::Keyboard)
        .expect("should focus 1");
    assert!(ev1.left_scopes.is_empty());
    assert_eq!(
        ev1.entered_scopes.as_slice(),
        &[ScopeId::ROOT, sid(10), sid(11)]
    );

    let ev2 = manager
        .request_focus_in_tree(&tree, fid(2), FocusCause::Keyboard)
        .expect("should move to 2");
    assert_eq!(ev2.left_scopes.as_slice(), &[sid(11)]);
    assert_eq!(ev2.entered_scopes.as_slice(), &[sid(12)]);
    assert!(manager.is_focus_within(&tree, sid(10)));
    assert!(!manager.is_focus_within(&tree, sid(11)));
    assert!(manager.is_focus_within(&tree, sid(12)));
}

#[test]
fn duplicate_nodes_and_scopes_are_deduplicated_safely() {
    let mut tree = FocusTree::new();
    tree.begin_scope(FocusScope::new(sid(10)));
    tree.push_node(FocusNode::new(fid(1)));
    tree.push_node(FocusNode::new(fid(1)).with_enabled(false));
    tree.begin_scope(FocusScope::new(sid(10)));
    tree.push_node(FocusNode::new(fid(99)));
    tree.end_scope();
    tree.push_node(FocusNode::new(fid(2)));
    tree.end_scope();

    assert_eq!(tree.scope_count(), 2);
    assert_eq!(tree.node_count(), 3);
    assert!(tree.is_focusable(fid(1)));
    assert!(tree.is_focusable(fid(2)));
    assert!(tree.is_focusable(fid(99)));
}
