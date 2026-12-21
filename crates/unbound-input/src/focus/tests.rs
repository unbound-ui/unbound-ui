//! 焦点架构（`FocusTree`、`FocusScope`、`FocusManager`）无头单元测试矩阵。

use super::{
    ActivationPolicy, DefaultActionPolicy, DirectionalNavigationMode, EscapePolicy, F6Result,
    FocusCause, FocusConfig, FocusId, FocusKey, FocusManager, FocusNode, FocusScope,
    FocusTrapLevel, FocusTree, FocusVisualPolicy, KeyCapturePolicy, NavAction, NavState,
    NavTopology, ReturnFocusEntry, RovingActivation, RovingKey, RovingOrientation, RovingPolicy,
    ScopeId, TabNavigationMode, TextInputMode, TreeNavContext, TreeNavOp, VirtualCollectionKind,
    derive_focus_id, derive_item_id, derive_scope_id, step_nav, step_nav_with_custom,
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

#[test]
fn keyboard_policy_defaults_are_backward_compatible() {
    assert_eq!(ActivationPolicy::default(), ActivationPolicy::None);
    assert_eq!(
        RovingActivation::default(),
        RovingActivation::ManualActivate
    );
    assert_eq!(KeyCapturePolicy::default(), KeyCapturePolicy::EMPTY);
    assert!(KeyCapturePolicy::default().is_empty());
    assert_eq!(DefaultActionPolicy::default(), DefaultActionPolicy::None);
    assert_eq!(DefaultActionPolicy::None.target(), None);
    assert_eq!(EscapePolicy::default(), EscapePolicy::Dismiss);

    let node = FocusNode::new(fid(1));
    assert_eq!(node.activation, ActivationPolicy::None);

    let scope = FocusScope::new(sid(10));
    assert_eq!(scope.key_capture, KeyCapturePolicy::EMPTY);
    assert!(scope.key_capture.is_empty());

    assert_eq!(
        RovingPolicy::linear(RovingOrientation::Horizontal, true).activation(),
        RovingActivation::ManualActivate
    );
    assert_eq!(
        RovingPolicy::grid(3, false).activation(),
        RovingActivation::ManualActivate
    );
    assert_eq!(
        RovingPolicy::tree(true).activation(),
        RovingActivation::ManualActivate
    );
}

#[test]
fn key_capture_policy_bitflag_operations_and_truncation() {
    let mut flags = KeyCapturePolicy::CAPTURE_TAB | KeyCapturePolicy::CAPTURE_ARROWS;
    assert!(!flags.is_empty());
    assert!(flags.contains(KeyCapturePolicy::CAPTURE_TAB));
    assert!(flags.contains(KeyCapturePolicy::CAPTURE_ARROWS));
    assert!(!flags.contains(KeyCapturePolicy::CAPTURE_SPACE));
    assert!(flags.intersects(KeyCapturePolicy::CAPTURE_TAB | KeyCapturePolicy::TYPE_TO_FILTER));

    flags |= KeyCapturePolicy::TYPE_TO_FILTER;
    assert!(flags.contains(KeyCapturePolicy::TYPE_TO_FILTER));
    assert_eq!(
        flags & (KeyCapturePolicy::CAPTURE_ARROWS | KeyCapturePolicy::CAPTURE_SPACE),
        KeyCapturePolicy::CAPTURE_ARROWS
    );

    flags -= KeyCapturePolicy::CAPTURE_ARROWS;
    assert!(!flags.contains(KeyCapturePolicy::CAPTURE_ARROWS));
    assert_eq!(
        flags,
        KeyCapturePolicy::CAPTURE_TAB.union(KeyCapturePolicy::TYPE_TO_FILTER)
    );

    let toggled = flags ^ KeyCapturePolicy::CAPTURE_SPACE;
    assert!(toggled.contains(KeyCapturePolicy::CAPTURE_SPACE));
    assert_eq!(toggled.difference(KeyCapturePolicy::CAPTURE_SPACE), flags);

    let mut mutable = KeyCapturePolicy::empty();
    mutable.insert(KeyCapturePolicy::CAPTURE_SPACE);
    mutable &= KeyCapturePolicy::ALL;
    mutable ^= KeyCapturePolicy::CAPTURE_TAB;
    assert!(mutable.contains(KeyCapturePolicy::CAPTURE_SPACE | KeyCapturePolicy::CAPTURE_TAB));
    mutable.remove(KeyCapturePolicy::CAPTURE_SPACE);
    assert_eq!(mutable, KeyCapturePolicy::CAPTURE_TAB);

    assert!(KeyCapturePolicy::ALL.contains(KeyCapturePolicy::CAPTURE_PAGE_KEYS));
    let with_page = flags | KeyCapturePolicy::CAPTURE_PAGE_KEYS;
    assert!(with_page.contains(KeyCapturePolicy::CAPTURE_PAGE_KEYS));
    assert_eq!(
        with_page.difference(KeyCapturePolicy::CAPTURE_PAGE_KEYS),
        flags
    );

    // 高位未定义标志位必须被截断。
    let truncated = KeyCapturePolicy::from_bits_truncate(0xFF);
    assert_eq!(truncated, KeyCapturePolicy::ALL);
    assert_eq!(truncated.bits(), KeyCapturePolicy::ALL.bits());
}

#[test]
fn roving_activation_and_scope_node_policies_roundtrip_and_invalidate_fingerprint() {
    let follow_linear = RovingPolicy::linear(RovingOrientation::Horizontal, true)
        .with_activation(RovingActivation::FollowFocus);
    let follow_grid = RovingPolicy::grid(2, false).with_activation(RovingActivation::FollowFocus);
    let follow_tree = RovingPolicy::tree(true).with_activation(RovingActivation::FollowFocus);

    assert_eq!(follow_linear.activation(), RovingActivation::FollowFocus);
    assert_eq!(follow_grid.activation(), RovingActivation::FollowFocus);
    assert_eq!(follow_tree.activation(), RovingActivation::FollowFocus);

    let mut tree = FocusTree::new();
    tree.begin_scope(
        FocusScope::new(sid(100))
            .with_roving(follow_linear)
            .with_key_capture(KeyCapturePolicy::CAPTURE_ARROWS | KeyCapturePolicy::TYPE_TO_FILTER),
    );
    tree.push_node(FocusNode::new(fid(1)).with_activation(ActivationPolicy::Button));
    tree.push_node(FocusNode::new(fid(2)).with_activation(ActivationPolicy::Toggle));
    tree.push_node(FocusNode::new(fid(3)).with_activation(ActivationPolicy::Link));
    tree.push_node(FocusNode::new(fid(4)).with_activation(ActivationPolicy::Custom));
    tree.end_scope();

    let scope = tree.scope(sid(100)).expect("scope 100 should exist");
    assert_eq!(scope.roving, Some(follow_linear));
    assert_eq!(
        scope.key_capture,
        KeyCapturePolicy::CAPTURE_ARROWS | KeyCapturePolicy::TYPE_TO_FILTER
    );
    assert_eq!(
        tree.node(fid(1)).map(|n| n.activation),
        Some(ActivationPolicy::Button)
    );
    assert_eq!(
        tree.node(fid(2)).map(|n| n.activation),
        Some(ActivationPolicy::Toggle)
    );
    assert_eq!(
        tree.node(fid(3)).map(|n| n.activation),
        Some(ActivationPolicy::Link)
    );
    assert_eq!(
        tree.node(fid(4)).map(|n| n.activation),
        Some(ActivationPolicy::Custom)
    );

    let fp_initial = tree.fingerprint();

    // 仅改变节点 ActivationPolicy 应刷新拓扑指纹。
    tree.clear();
    tree.begin_scope(
        FocusScope::new(sid(100))
            .with_roving(follow_linear)
            .with_key_capture(KeyCapturePolicy::CAPTURE_ARROWS | KeyCapturePolicy::TYPE_TO_FILTER),
    );
    tree.push_node(FocusNode::new(fid(1)).with_activation(ActivationPolicy::Toggle));
    tree.push_node(FocusNode::new(fid(2)).with_activation(ActivationPolicy::Toggle));
    tree.push_node(FocusNode::new(fid(3)).with_activation(ActivationPolicy::Link));
    tree.push_node(FocusNode::new(fid(4)).with_activation(ActivationPolicy::Custom));
    tree.end_scope();
    let fp_activation_changed = tree.fingerprint();
    assert_ne!(fp_initial, fp_activation_changed);

    // 仅改变作用域 KeyCapturePolicy 或 RovingActivation 亦应刷新拓扑指纹。
    tree.clear();
    tree.begin_scope(
        FocusScope::new(sid(100))
            .with_roving(RovingPolicy::linear(RovingOrientation::Horizontal, true))
            .with_key_capture(KeyCapturePolicy::CAPTURE_TAB),
    );
    tree.push_node(FocusNode::new(fid(1)).with_activation(ActivationPolicy::Toggle));
    tree.push_node(FocusNode::new(fid(2)).with_activation(ActivationPolicy::Toggle));
    tree.push_node(FocusNode::new(fid(3)).with_activation(ActivationPolicy::Link));
    tree.push_node(FocusNode::new(fid(4)).with_activation(ActivationPolicy::Custom));
    tree.end_scope();
    assert_ne!(fp_activation_changed, tree.fingerprint());
}

#[test]
fn default_action_and_escape_policy_variants() {
    assert_eq!(DefaultActionPolicy::Confirm(42).target(), Some(42));
    assert_eq!(DefaultActionPolicy::CancelSafe(99).target(), Some(99));
    assert_eq!(DefaultActionPolicy::None.target(), None);
    assert_ne!(
        DefaultActionPolicy::Confirm(42),
        DefaultActionPolicy::CancelSafe(42)
    );
    assert_ne!(EscapePolicy::Dismiss, EscapePolicy::StrongModal);
}

#[test]
fn active_descendant_set_query_and_clear_lifecycle() {
    let mut manager = FocusManager::default();
    assert_eq!(manager.active_descendant(), None);
    assert_eq!(manager.active_descendant_for(fid(10)), None);
    assert!(!manager.clear_active_descendant());

    // 首次设置返回 true，重复设置相同对返回 false。
    assert!(manager.set_active_descendant(fid(10), fid(101)));
    assert!(!manager.set_active_descendant(fid(10), fid(101)));
    assert_eq!(manager.active_descendant(), Some((fid(10), fid(101))));
    assert_eq!(manager.active_descendant_for(fid(10)), Some(fid(101)));
    assert_eq!(manager.active_descendant_for(fid(20)), None);

    // 切换虚拟活动子项返回 true。
    assert!(manager.set_active_descendant(fid(10), fid(102)));
    assert_eq!(manager.active_descendant_for(fid(10)), Some(fid(102)));

    // 定向按宿主清除仅在宿主匹配时生效。
    assert!(!manager.clear_active_descendant_for(fid(20)));
    assert_eq!(manager.active_descendant(), Some((fid(10), fid(102))));
    assert!(manager.clear_active_descendant_for(fid(10)));
    assert_eq!(manager.active_descendant(), None);
}

#[test]
fn active_descendant_clears_on_blur_focus_leave_and_host_unmount() {
    let mut tree = FocusTree::new();
    tree.push_node(FocusNode::new(fid(10)));
    tree.push_node(FocusNode::new(fid(20)));

    let mut manager = FocusManager::default();
    manager.request_focus_in_tree(&tree, fid(10), FocusCause::Keyboard);
    assert!(manager.set_active_descendant(fid(10), fid(101)));

    // 焦点移至其他节点（离开宿主 10）时自动清零。
    manager.request_focus_in_tree(&tree, fid(20), FocusCause::Keyboard);
    assert_eq!(manager.active_descendant(), None);

    // 重新聚焦宿主 10 并设置活动后代，显式 blur 时自动清零。
    manager.request_focus_in_tree(&tree, fid(10), FocusCause::Keyboard);
    assert!(manager.set_active_descendant(fid(10), fid(102)));
    assert!(manager.blur().is_some());
    assert_eq!(manager.active_descendant(), None);

    // 作用域宿主持焦并在域内子节点间移动时保留，离开作用域后清零。
    tree.clear();
    tree.begin_scope(FocusScope::new(sid(100)).with_self_focusable(true));
    tree.push_node(FocusNode::new(fid(101)));
    tree.push_node(FocusNode::new(fid(102)));
    tree.end_scope();
    tree.push_node(FocusNode::new(fid(200)));

    manager.request_focus_in_tree(&tree, fid(101), FocusCause::Keyboard);
    assert!(manager.set_active_descendant(fid(100), fid(101)));
    manager.request_focus_in_tree(&tree, fid(102), FocusCause::Keyboard);
    assert_eq!(manager.active_descendant(), Some((fid(100), fid(101))));
    manager.request_focus_in_tree(&tree, fid(200), FocusCause::Keyboard);
    assert_eq!(manager.active_descendant(), None);

    // 宿主节点在下一帧被卸载时，reconcile 自动清零且不产生悬空 ID。
    manager.request_focus_in_tree(&tree, fid(200), FocusCause::Keyboard);
    assert!(manager.set_active_descendant(fid(100), fid(101)));
    tree.clear();
    tree.push_node(FocusNode::new(fid(200)));
    assert!(manager.reconcile(&tree).is_none());
    assert_eq!(manager.active_descendant(), None);
}

#[test]
fn active_descendant_clears_on_trap_pop_and_overlay_close() {
    let mut tree = FocusTree::new();
    tree.push_node(FocusNode::new(fid(1)));
    tree.begin_scope(FocusScope::new(sid(300)));
    tree.push_node(FocusNode::new(fid(301)));
    tree.end_scope();

    let mut manager = FocusManager::default();
    manager.request_focus_in_tree(&tree, fid(1), FocusCause::Keyboard);

    // 1. pop_trap 清零。
    manager.push_trap(sid(300), FocusTrapLevel::LightDismiss);
    assert!(manager.set_active_descendant(fid(300), fid(301)));
    assert!(manager.pop_trap(sid(300)).is_some());
    assert_eq!(manager.active_descendant(), None);

    // 2. pop_top_trap 清零。
    manager.push_trap(sid(300), FocusTrapLevel::Modal);
    assert!(manager.set_active_descendant(fid(300), fid(301)));
    assert!(manager.pop_top_trap().is_some());
    assert_eq!(manager.active_descendant(), None);

    // 3. clear_light_dismiss_traps 清零。
    manager.push_trap(sid(300), FocusTrapLevel::LightDismiss);
    assert!(manager.set_active_descendant(fid(300), fid(301)));
    let removed = manager.clear_light_dismiss_traps();
    assert_eq!(removed.as_slice(), &[sid(300)]);
    assert_eq!(manager.active_descendant(), None);

    // 4. restore_return_focus（含 skip_restore == true）亦清零。
    manager.push_return_focus_for(sid(300));
    assert!(manager.set_active_descendant(fid(300), fid(301)));
    assert!(
        manager
            .restore_return_focus(&tree, sid(300), true)
            .is_none()
    );
    assert_eq!(manager.active_descendant(), None);
}

#[test]
fn landmarks_fold_nested_parents_and_degrade_empty_children() {
    let mut tree = FocusTree::new();

    // 1. 父地标含直属可聚焦节点 + 有效子地标（含经由非地标中间层嵌套）：父地标折叠，仅保留有效子地标。
    tree.begin_scope(FocusScope::new(sid(100)).with_landmark(true));
    tree.push_node(FocusNode::new(fid(101)));
    tree.begin_scope(FocusScope::new(sid(110)).with_landmark(true));
    tree.push_node(FocusNode::new(fid(111)));
    tree.end_scope();
    tree.begin_scope(FocusScope::new(sid(115))); // 非地标中间容器
    tree.begin_scope(FocusScope::new(sid(120)).with_landmark(true));
    tree.push_node(FocusNode::new(fid(121)));
    tree.end_scope();
    tree.end_scope();
    // 空或禁用的子地标不影响父地标折叠结果。
    tree.begin_scope(FocusScope::new(sid(130)).with_landmark(true));
    tree.end_scope();
    tree.end_scope();

    // 2. 父地标仅含空/禁用子地标，但自身含直属可聚焦节点：退化为有效叶子地标。
    tree.begin_scope(FocusScope::new(sid(200)).with_landmark(true));
    tree.push_node(FocusNode::new(fid(201)));
    tree.begin_scope(FocusScope::new(sid(210)).with_landmark(true));
    tree.end_scope();
    tree.begin_scope(
        FocusScope::new(sid(220))
            .with_landmark(true)
            .with_enabled(false),
    );
    tree.push_node(FocusNode::new(fid(221)));
    tree.end_scope();
    tree.end_scope();

    // 3. 父地标完全无有效可聚焦目标：不输出。
    tree.begin_scope(FocusScope::new(sid(300)).with_landmark(true));
    tree.begin_scope(FocusScope::new(sid(310)).with_landmark(true));
    tree.end_scope();
    tree.end_scope();

    // 4. 自聚焦空地标：保留为有效叶子地标。
    tree.begin_scope(
        FocusScope::new(sid(400))
            .with_landmark(true)
            .with_self_focusable(true),
    );
    tree.end_scope();

    assert_eq!(
        tree.landmarks(None).as_slice(),
        &[sid(110), sid(120), sid(200), sid(400)]
    );
}

#[test]
fn landmarks_modal_trap_root_folds_and_sorts_identically() {
    let mut tree = FocusTree::new();

    // 背景地标不应出现在模态 trap_root 查询中。
    tree.begin_scope(
        FocusScope::new(sid(10))
            .with_landmark(true)
            .with_landmark_order(-10),
    );
    tree.push_node(FocusNode::new(fid(11)));
    tree.end_scope();

    // 模态子树：父地标折叠，叶子按 landmark_order 升序稳定排序。
    tree.begin_scope(FocusScope::new(sid(500)));
    tree.begin_scope(FocusScope::new(sid(510)).with_landmark(true));
    tree.push_node(FocusNode::new(fid(511)));
    tree.begin_scope(
        FocusScope::new(sid(520))
            .with_landmark(true)
            .with_landmark_order(20),
    );
    tree.push_node(FocusNode::new(fid(521)));
    tree.end_scope();
    tree.begin_scope(
        FocusScope::new(sid(530))
            .with_landmark(true)
            .with_landmark_order(5),
    );
    tree.push_node(FocusNode::new(fid(531)));
    tree.end_scope();
    tree.begin_scope(
        FocusScope::new(sid(540))
            .with_landmark(true)
            .with_landmark_order(5),
    );
    tree.push_node(FocusNode::new(fid(541)));
    tree.end_scope();
    tree.end_scope();
    tree.end_scope();

    assert_eq!(
        tree.landmarks(Some(sid(500))).as_slice(),
        &[sid(530), sid(540), sid(520)]
    );
}

#[test]
fn landmarks_sort_stably_by_landmark_order_and_default_zero() {
    let mut tree = FocusTree::new();

    tree.begin_scope(
        FocusScope::new(sid(1))
            .with_landmark(true)
            .with_landmark_order(10),
    );
    tree.push_node(FocusNode::new(fid(11)));
    tree.end_scope();

    tree.begin_scope(FocusScope::new(sid(2)).with_landmark(true));
    tree.push_node(FocusNode::new(fid(21)));
    tree.end_scope();

    tree.begin_scope(
        FocusScope::new(sid(3))
            .with_landmark(true)
            .with_landmark_order(-5),
    );
    tree.push_node(FocusNode::new(fid(31)));
    tree.end_scope();

    tree.begin_scope(FocusScope::new(sid(4)).with_landmark(true));
    tree.push_node(FocusNode::new(fid(41)));
    tree.end_scope();

    tree.begin_scope(
        FocusScope::new(sid(5))
            .with_landmark(true)
            .with_landmark_order(10),
    );
    tree.push_node(FocusNode::new(fid(51)));
    tree.end_scope();

    assert_eq!(
        tree.landmarks(None).as_slice(),
        &[sid(3), sid(2), sid(4), sid(1), sid(5)]
    );
    assert_eq!(FocusScope::new(sid(99)).landmark_order, 0);

    // 验证 postcard 序列化与反序列化往返保持 landmark_order。
    let scope = FocusScope::new(sid(99))
        .with_landmark(true)
        .with_landmark_order(42);
    let bytes = postcard::to_allocvec(&scope).expect("serialize FocusScope");
    let decoded: FocusScope = postcard::from_bytes(&bytes).expect("deserialize FocusScope");
    assert_eq!(decoded.landmark_order, 42);
}

#[test]
fn xy_focus_disabled_by_default_and_navigates_in_four_directions() {
    let grid_scope = ScopeId::from_raw(50);
    let n_tl = fid(101);
    let n_tr = fid(102);
    let n_bl = fid(103);
    let n_br = fid(104);
    let rects = [
        (n_tl, [10.0, 10.0, 80.0, 32.0]),
        (n_tr, [110.0, 10.0, 80.0, 32.0]),
        (n_bl, [10.0, 60.0, 80.0, 32.0]),
        (n_br, [110.0, 60.0, 80.0, 32.0]),
    ];

    // 默认关闭（opt-in）。
    let mut default_tree = FocusTree::new();
    default_tree.begin_scope(FocusScope::new(grid_scope));
    for &(id, _) in &rects {
        default_tree.push_node(FocusNode::new(id));
    }
    default_tree.end_scope();
    let mut mgr = FocusManager::default();
    let _ = mgr.reconcile(&default_tree);
    mgr.request_focus(n_tl, FocusCause::Programmatic);
    assert!(
        mgr.handle_xy_focus(&default_tree, RovingKey::Right, &rects)
            .is_none()
    );

    // 显式启用 XYFocus。
    let mut tree = FocusTree::new();
    tree.begin_scope(
        FocusScope::new(grid_scope)
            .with_directional_navigation(DirectionalNavigationMode::enabled()),
    );
    for &(id, _) in &rects {
        tree.push_node(FocusNode::new(id));
    }
    tree.end_scope();
    let _ = mgr.reconcile(&tree);
    mgr.request_focus(n_tl, FocusCause::Programmatic);

    let r1 = mgr
        .handle_xy_focus(&tree, RovingKey::Right, &rects)
        .expect("Right should move to top-right");
    assert_eq!(r1.to, Some(n_tr));
    assert_eq!(r1.cause, FocusCause::Keyboard);

    let r2 = mgr
        .handle_xy_focus(&tree, RovingKey::Down, &rects)
        .expect("Down should move to bottom-right");
    assert_eq!(r2.to, Some(n_br));

    let r3 = mgr
        .handle_xy_focus(&tree, RovingKey::Left, &rects)
        .expect("Left should move to bottom-left");
    assert_eq!(r3.to, Some(n_bl));

    let r4 = mgr
        .handle_xy_focus(&tree, RovingKey::Up, &rects)
        .expect("Up should move back to top-left");
    assert_eq!(r4.to, Some(n_tl));

    // Home/End 不由 XYFocus 处理。
    assert!(
        mgr.handle_xy_focus(&tree, RovingKey::Home, &rects)
            .is_none()
    );
    assert!(mgr.handle_xy_focus(&tree, RovingKey::End, &rects).is_none());
}

#[test]
fn xy_focus_skips_active_text_input_and_disabled_nodes() {
    let scope = ScopeId::from_raw(60);
    let n_text = fid(201);
    let n_disabled = fid(202);
    let n_target = fid(203);
    let rects = [
        (n_text, [10.0, 10.0, 80.0, 32.0]),
        (n_disabled, [110.0, 10.0, 80.0, 32.0]),
        (n_target, [210.0, 10.0, 80.0, 32.0]),
    ];

    let mut tree = FocusTree::new();
    tree.begin_scope(
        FocusScope::new(scope).with_directional_navigation(DirectionalNavigationMode::enabled()),
    );
    tree.push_node(FocusNode::new(n_text).with_text_input(TextInputMode::active(true)));
    tree.push_node(FocusNode::new(n_disabled).with_enabled(false));
    tree.push_node(FocusNode::new(n_target));
    tree.end_scope();

    let mut mgr = FocusManager::default();
    let _ = mgr.reconcile(&tree);
    mgr.request_focus(n_text, FocusCause::Programmatic);
    assert!(
        mgr.handle_xy_focus(&tree, RovingKey::Right, &rects)
            .is_none(),
        "active text input must keep arrow keys"
    );

    // 非文本输入且启用方向导航时，自动跳过 disabled 节点。
    let mut tree2 = FocusTree::new();
    tree2.begin_scope(
        FocusScope::new(scope).with_directional_navigation(DirectionalNavigationMode::enabled()),
    );
    tree2.push_node(FocusNode::new(n_text));
    tree2.push_node(FocusNode::new(n_disabled).with_enabled(false));
    tree2.push_node(FocusNode::new(n_target));
    tree2.end_scope();

    let _ = mgr.reconcile(&tree2);
    mgr.request_focus(n_text, FocusCause::Programmatic);
    let changed = mgr
        .handle_xy_focus(&tree2, RovingKey::Right, &rects)
        .expect("should jump over disabled node to n_target");
    assert_eq!(changed.to, Some(n_target));
}

#[test]
fn step_nav_handles_empty_collection() {
    let state = NavState {
        focused_index: Some(2),
        selected_index: None,
        count: 0,
        page_size: 4,
    };
    let out = step_nav(
        NavTopology::Linear {
            orientation: RovingOrientation::Vertical,
            wrap: true,
        },
        state,
        NavAction::Down,
        RovingActivation::FollowFocus,
        None,
    );
    assert_eq!(out.focused_index, None);
    assert_eq!(out.selected_index, None);
    assert!(!out.moved);
    assert!(!out.activated);
    assert_eq!(out.scroll_to, None);
    assert_eq!(out.tree_op, None);
}

#[test]
fn step_nav_decouples_focus_and_selection() {
    let state = NavState {
        focused_index: Some(1),
        selected_index: Some(0),
        count: 5,
        page_size: 2,
    };
    let topo = NavTopology::Linear {
        orientation: RovingOrientation::Horizontal,
        wrap: false,
    };

    // ManualActivate 下方向键仅移动焦点，不更新 selected_index。
    let moved = step_nav(
        topo,
        state,
        NavAction::Right,
        RovingActivation::ManualActivate,
        None,
    );
    assert_eq!(moved.focused_index, Some(2));
    assert_eq!(moved.selected_index, Some(0));
    assert!(moved.moved);
    assert!(!moved.activated);
    assert_eq!(moved.scroll_to, Some(2));

    // Confirm 显式提交 selected_index = focused_index 并置 activated。
    let confirmed = step_nav(
        topo,
        NavState {
            focused_index: moved.focused_index,
            selected_index: moved.selected_index,
            ..state
        },
        NavAction::Confirm,
        RovingActivation::ManualActivate,
        None,
    );
    assert_eq!(confirmed.focused_index, Some(2));
    assert_eq!(confirmed.selected_index, Some(2));
    assert!(!confirmed.moved);
    assert!(confirmed.activated);
    assert_eq!(confirmed.scroll_to, Some(2));

    // FollowFocus 下移动同步更新 selected_index。
    let followed = step_nav(
        topo,
        state,
        NavAction::Right,
        RovingActivation::FollowFocus,
        None,
    );
    assert_eq!(followed.focused_index, Some(2));
    assert_eq!(followed.selected_index, Some(2));
    assert!(followed.moved);
    assert!(!followed.activated);
}

#[test]
fn step_nav_linear_wrap_clamp_and_paging() {
    let topo_wrap = NavTopology::Linear {
        orientation: RovingOrientation::Vertical,
        wrap: true,
    };
    let topo_clamp = NavTopology::Linear {
        orientation: RovingOrientation::Vertical,
        wrap: false,
    };
    let start = NavState {
        focused_index: Some(0),
        selected_index: None,
        count: 5,
        page_size: 3,
    };
    assert_eq!(
        step_nav(
            topo_wrap,
            start,
            NavAction::Up,
            RovingActivation::ManualActivate,
            None
        )
        .focused_index,
        Some(4)
    );
    assert_eq!(
        step_nav(
            topo_clamp,
            start,
            NavAction::Up,
            RovingActivation::ManualActivate,
            None
        )
        .focused_index,
        Some(0)
    );
    assert_eq!(
        step_nav(
            topo_clamp,
            start,
            NavAction::PageDown,
            RovingActivation::ManualActivate,
            None
        )
        .focused_index,
        Some(3)
    );
    assert_eq!(
        step_nav(
            topo_clamp,
            start,
            NavAction::End,
            RovingActivation::ManualActivate,
            None
        )
        .focused_index,
        Some(4)
    );
    assert_eq!(
        step_nav(
            topo_clamp,
            NavState {
                focused_index: Some(4),
                ..start
            },
            NavAction::PageUp,
            RovingActivation::ManualActivate,
            None
        )
        .focused_index,
        Some(1)
    );
    assert_eq!(
        step_nav(
            topo_clamp,
            NavState {
                focused_index: Some(4),
                ..start
            },
            NavAction::Home,
            RovingActivation::ManualActivate,
            None
        )
        .focused_index,
        Some(0)
    );
}

#[test]
fn step_nav_grid_and_virtual_collection() {
    let grid = NavTopology::FixedGrid {
        columns: 3,
        wrap: true,
    };
    let s0 = NavState {
        focused_index: Some(1),
        selected_index: None,
        count: 7,
        page_size: 3,
    };
    // 7 项 3 列：末行仅索引 6（列 0），列 1 向上回绕落在倒数第二行索引 4。
    assert_eq!(
        step_nav(
            grid,
            s0,
            NavAction::Up,
            RovingActivation::ManualActivate,
            None
        )
        .focused_index,
        Some(4)
    );
    assert_eq!(
        step_nav(
            grid,
            s0,
            NavAction::Down,
            RovingActivation::ManualActivate,
            None
        )
        .focused_index,
        Some(4)
    );
    // 虚拟网格复用相同二维算法。
    let vgrid = NavTopology::VirtualCollection {
        kind: VirtualCollectionKind::Grid { columns: 3 },
        wrap: false,
    };
    assert_eq!(
        step_nav(
            vgrid,
            s0,
            NavAction::Up,
            RovingActivation::ManualActivate,
            None
        )
        .focused_index,
        Some(1)
    );
    assert_eq!(
        step_nav(
            vgrid,
            s0,
            NavAction::Down,
            RovingActivation::ManualActivate,
            None
        )
        .focused_index,
        Some(4)
    );
    // 虚拟列表复用垂直线性算法。
    let vlist = NavTopology::VirtualCollection {
        kind: VirtualCollectionKind::List,
        wrap: false,
    };
    assert_eq!(
        step_nav(
            vlist,
            s0,
            NavAction::Down,
            RovingActivation::ManualActivate,
            None
        )
        .focused_index,
        Some(2)
    );
    assert!(
        !step_nav(
            vlist,
            s0,
            NavAction::Right,
            RovingActivation::ManualActivate,
            None
        )
        .moved
    );
}

#[test]
fn step_nav_tree_expand_collapse_and_parent() {
    let tree = NavTopology::Tree { wrap: false };
    let state = NavState {
        focused_index: Some(2),
        selected_index: None,
        count: 6,
        page_size: 3,
    };

    // 折叠但有子节点：Right 请求 Expand。
    let collapsed = TreeNavContext {
        is_expanded: false,
        has_children: true,
        parent_index: Some(0),
    };
    let exp = step_nav(
        tree,
        state,
        NavAction::Right,
        RovingActivation::ManualActivate,
        Some(collapsed),
    );
    assert_eq!(exp.focused_index, Some(2));
    assert_eq!(exp.tree_op, Some(TreeNavOp::Expand));

    // 已展开且有子节点：Right 移向首个子节点。
    let expanded = TreeNavContext {
        is_expanded: true,
        has_children: true,
        parent_index: Some(0),
    };
    let child = step_nav(
        tree,
        state,
        NavAction::Right,
        RovingActivation::ManualActivate,
        Some(expanded),
    );
    assert_eq!(child.focused_index, Some(3));
    assert_eq!(child.tree_op, Some(TreeNavOp::FocusFirstChild));

    // 已展开且有子节点：Left 请求 Collapse。
    let col = step_nav(
        tree,
        state,
        NavAction::Left,
        RovingActivation::ManualActivate,
        Some(expanded),
    );
    assert_eq!(col.focused_index, Some(2));
    assert_eq!(col.tree_op, Some(TreeNavOp::Collapse));

    // 叶子节点：Left 跳回父节点。
    let leaf = TreeNavContext {
        is_expanded: false,
        has_children: false,
        parent_index: Some(0),
    };
    let parent = step_nav(
        tree,
        state,
        NavAction::Left,
        RovingActivation::ManualActivate,
        Some(leaf),
    );
    assert_eq!(parent.focused_index, Some(0));
    assert_eq!(parent.tree_op, Some(TreeNavOp::FocusParent(0)));
}

#[test]
fn step_nav_exclusive_view_and_custom_geometry() {
    let state = NavState {
        focused_index: Some(1),
        selected_index: Some(1),
        count: 5,
        page_size: 2,
    };
    let exclusive = step_nav(
        NavTopology::ExclusiveView {
            capture: KeyCapturePolicy::CAPTURE_ARROWS,
        },
        state,
        NavAction::Right,
        RovingActivation::FollowFocus,
        None,
    );
    assert_eq!(exclusive.focused_index, Some(1));
    assert!(!exclusive.moved);
    assert!(!exclusive.activated);

    let custom = step_nav_with_custom(
        NavTopology::CustomGeometry,
        state,
        NavAction::Down,
        RovingActivation::ManualActivate,
        None,
        |s, a| match (s.focused_index, a) {
            (Some(1), NavAction::Down) => Some(4),
            _ => None,
        },
    );
    assert_eq!(custom.focused_index, Some(4));
    assert_eq!(custom.selected_index, Some(1));
    assert!(custom.moved);
    assert_eq!(custom.scroll_to, Some(4));
}

#[test]
fn derive_ids_are_deterministic_nonzero_and_domain_separated() {
    let parent = fid(0x1234_5678_9abc_def0);
    let s1 = derive_scope_id(parent, 1);
    let s2 = derive_scope_id(parent, 1);
    let s3 = derive_scope_id(parent, 2);
    let f1 = derive_focus_id(parent, 1);
    let i1 = derive_item_id(parent, 1);

    assert_eq!(s1, s2);
    assert_ne!(s1, s3);
    assert_ne!(s1, ScopeId::ROOT);
    assert_ne!(f1.raw(), 0);
    assert_ne!(i1.raw(), 0);
    // 相同 (parent, salt) 跨作用域/节点/条目域亦互不碰撞。
    assert_ne!(s1.raw(), f1.raw());
    assert_ne!(f1.raw(), i1.raw());
    assert_ne!(s1.raw(), i1.raw());

    // 批量检查零碰撞。
    let mut seen = std::collections::HashSet::new();
    for idx in 0_u64..128 {
        assert!(seen.insert(derive_scope_id(parent, idx).raw()));
        assert!(seen.insert(derive_focus_id(parent, idx).raw()));
        assert!(seen.insert(derive_item_id(parent, idx).raw()));
    }
}

#[test]
fn step_nav_out_of_bounds_ignored_action_does_not_mark_moved_or_mutate_selection() {
    let outcome = step_nav(
        NavTopology::Linear {
            orientation: RovingOrientation::Vertical,
            wrap: false,
        },
        NavState {
            focused_index: Some(99),
            selected_index: Some(1),
            count: 3,
            page_size: 2,
        },
        NavAction::Left,
        RovingActivation::FollowFocus,
        None,
    );
    assert_eq!(outcome.focused_index, Some(2));
    assert!(!outcome.moved);
    assert_eq!(outcome.selected_index, Some(1));
    assert_eq!(outcome.scroll_to, None);
}

#[test]
fn step_grid_down_handles_usize_max_columns_without_overflow() {
    let outcome = step_nav(
        NavTopology::FixedGrid {
            columns: usize::MAX,
            wrap: false,
        },
        NavState {
            focused_index: Some(1),
            selected_index: Some(1),
            count: 3,
            page_size: 2,
        },
        NavAction::Down,
        RovingActivation::FollowFocus,
        None,
    );
    assert_eq!(outcome.focused_index, Some(1));
    assert!(!outcome.moved);
}

#[test]
fn step_tree_explicit_expand_collapse_does_not_jump_focus() {
    let expanded_parent = TreeNavContext {
        has_children: true,
        is_expanded: true,
        parent_index: None,
    };
    let expand_again = step_nav(
        NavTopology::Tree { wrap: false },
        NavState {
            focused_index: Some(0),
            selected_index: Some(0),
            count: 3,
            page_size: 2,
        },
        NavAction::Expand,
        RovingActivation::ManualActivate,
        Some(expanded_parent),
    );
    assert_eq!(expand_again.focused_index, Some(0));
    assert_eq!(expand_again.tree_op, None);
    assert!(!expand_again.moved);

    let collapsed_child = TreeNavContext {
        has_children: false,
        is_expanded: false,
        parent_index: Some(0),
    };
    let collapse_leaf = step_nav(
        NavTopology::Tree { wrap: false },
        NavState {
            focused_index: Some(1),
            selected_index: Some(1),
            count: 3,
            page_size: 2,
        },
        NavAction::Collapse,
        RovingActivation::ManualActivate,
        Some(collapsed_child),
    );
    assert_eq!(collapse_leaf.focused_index, Some(1));
    assert_eq!(collapse_leaf.tree_op, None);
    assert!(!collapse_leaf.moved);
}

#[test]
fn step_nav_with_custom_passes_clamped_focus() {
    let mut seen_focus = None;
    let outcome = step_nav_with_custom(
        NavTopology::CustomGeometry,
        NavState {
            focused_index: Some(50),
            selected_index: Some(0),
            count: 4,
            page_size: 2,
        },
        NavAction::Down,
        RovingActivation::FollowFocus,
        None,
        |state, _| {
            seen_focus = state.focused_index;
            state.focused_index
        },
    );
    assert_eq!(seen_focus, Some(3));
    assert_eq!(outcome.focused_index, Some(3));
    assert!(!outcome.moved);
}
