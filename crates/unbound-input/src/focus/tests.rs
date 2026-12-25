//! 焦点架构（`FocusTree`、`FocusScope`、`FocusManager`）无头单元测试矩阵。

use super::{
    ActivationPolicy, DefaultActionPolicy, DirectionalNavigationMode, EscapePolicy, F6Result,
    FocusCause, FocusChanged, FocusConfig, FocusDirection, FocusId, FocusKey, FocusManager,
    FocusNode, FocusScope, FocusTrap, FocusTrapLevel, FocusTree, FocusVisualPolicy,
    InputSourceKind, KeyCapturePolicy, NavAction, NavState, NavTopology, ReturnFocus,
    ReturnFocusEntry, ReturnFocusOutcome, RovingActivation, RovingKey, RovingOrientation,
    RovingPolicy, ScopeId, ScrollAxis, Spatial2D, Spatial2DConfig, SpatialNeighbors, SpatialNode,
    TabNavigationMode, TextInputMode, TreeNavContext, TreeNavOp, VirtualCollectionKind,
    derive_focus_id, derive_item_id, derive_scope_id, find_spatial_2d_candidate,
    find_spatial_2d_candidate_by_vector, step_nav, step_nav_spatial_2d, step_nav_with_custom,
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

// =========================================================================
// M1 #2884: 纯语义手柄导航、Spatial2D 空间寻路与嵌套 FocusTrap 记忆恢复
// =========================================================================

#[test]
fn nav_action_semantic_cancel_tab_switch_and_scroll_axis() {
    // 1. Cancel 在非空与空集合均输出 cancelled = true 且不移动焦点。
    let non_empty_cancel = step_nav(
        NavTopology::Linear {
            orientation: RovingOrientation::Horizontal,
            wrap: false,
        },
        NavState {
            focused_index: Some(1),
            selected_index: Some(0),
            count: 3,
            page_size: 2,
        },
        NavAction::Cancel,
        RovingActivation::FollowFocus,
        None,
    );
    assert!(non_empty_cancel.cancelled);
    assert!(!non_empty_cancel.moved);
    assert!(!non_empty_cancel.activated);
    assert_eq!(non_empty_cancel.focused_index, Some(1));
    assert_eq!(non_empty_cancel.selected_index, Some(0));

    let empty_cancel = step_nav(
        NavTopology::Linear {
            orientation: RovingOrientation::Vertical,
            wrap: false,
        },
        NavState::default(),
        NavAction::Cancel,
        RovingActivation::ManualActivate,
        None,
    );
    assert!(empty_cancel.cancelled);
    assert_eq!(empty_cancel.focused_index, None);

    // 2. TabPrev / TabNext 在线性与网格拓扑均支持步进与回绕。
    let next_tab = step_nav(
        NavTopology::Linear {
            orientation: RovingOrientation::Vertical,
            wrap: true,
        },
        NavState {
            focused_index: Some(2),
            selected_index: Some(2),
            count: 3,
            page_size: 1,
        },
        NavAction::TabNext,
        RovingActivation::FollowFocus,
        None,
    );
    assert!(next_tab.moved);
    assert_eq!(next_tab.focused_index, Some(0));
    assert_eq!(next_tab.selected_index, Some(0));

    let prev_tab = step_nav(
        NavTopology::FixedGrid {
            columns: 2,
            wrap: true,
        },
        NavState {
            focused_index: Some(0),
            selected_index: None,
            count: 4,
            page_size: 2,
        },
        NavAction::TabPrev,
        RovingActivation::ManualActivate,
        None,
    );
    assert!(prev_tab.moved);
    assert_eq!(prev_tab.focused_index, Some(3));
    assert_eq!(prev_tab.selected_index, None);

    // 3. ScrollAxis 支持 1D/2D、死区过滤与非有限值清洗。
    let axis_2d = ScrollAxis::from_f32(0.5, -0.75);
    assert_eq!(axis_2d, ScrollAxis::new(500, -750));
    assert!((axis_2d.x() - 0.5).abs() < 1e-6);
    assert!((axis_2d.y() + 0.75).abs() < 1e-6);
    assert!(!axis_2d.is_zero());

    let axis_1d = ScrollAxis::vertical(1.25);
    assert_eq!(axis_1d, ScrollAxis::new(0, 1250));
    let axis_h = ScrollAxis::horizontal(-0.25);
    assert_eq!(axis_h, ScrollAxis::new(-250, 0));

    let stick_dead = ScrollAxis::from_normalized_stick(0.1, -0.1, 0.2);
    assert!(stick_dead.is_zero());
    let stick_live = ScrollAxis::from_normalized_stick(1.0, 0.0, 0.2);
    assert_eq!(stick_live, ScrollAxis::new(1000, 0));
    let stick_nan = ScrollAxis::from_f32(f32::NAN, f32::INFINITY);
    assert!(stick_nan.is_zero());

    let scroll_outcome = step_nav(
        NavTopology::Linear {
            orientation: RovingOrientation::Vertical,
            wrap: false,
        },
        NavState {
            focused_index: Some(1),
            selected_index: Some(1),
            count: 4,
            page_size: 2,
        },
        NavAction::ScrollAxis(axis_2d),
        RovingActivation::ManualActivate,
        None,
    );
    assert_eq!(scroll_outcome.scroll_axis, Some(axis_2d));
    assert!(!scroll_outcome.moved);
    assert!(!scroll_outcome.cancelled);

    let zero_scroll_outcome = step_nav(
        NavTopology::Linear {
            orientation: RovingOrientation::Vertical,
            wrap: false,
        },
        NavState::default(),
        NavAction::ScrollAxis(ScrollAxis::ZERO),
        RovingActivation::ManualActivate,
        None,
    );
    assert_eq!(zero_scroll_outcome.scroll_axis, None);
    assert!(NavAction::Cancel.is_cancel());
    assert!(NavAction::TabPrev.is_tab_switch());
    assert!(NavAction::TabNext.is_tab_switch());
    assert_eq!(NavAction::ScrollAxis(axis_2d).scroll_axis(), Some(axis_2d));
}

#[test]
fn input_source_kind_focus_ring_policy_and_manager_tracking() {
    assert!(InputSourceKind::Keyboard.shows_focus_ring());
    assert!(InputSourceKind::Gamepad.shows_focus_ring());
    assert!(!InputSourceKind::Mouse.shows_focus_ring());
    assert!(!InputSourceKind::Touch.shows_focus_ring());
    assert!(InputSourceKind::Gamepad.is_gamepad());
    assert!(InputSourceKind::Mouse.is_pointer());
    assert!(InputSourceKind::Touch.is_pointer());
    assert_eq!(
        InputSourceKind::Gamepad.to_focus_cause(),
        FocusCause::Gamepad
    );

    let tree = build_linear_tree(&[1, 2]);
    let mut mgr = FocusManager::new(FocusConfig::default());

    let ev = mgr
        .request_focus_in_tree(&tree, fid(1), FocusCause::Gamepad)
        .expect("gamepad focus should succeed");
    assert_eq!(ev.cause, FocusCause::Gamepad);
    assert_eq!(mgr.last_input_source(), InputSourceKind::Gamepad);
    assert!(mgr.focus_visual(fid(1)).show_focus_ring);

    // 切换为鼠标来源时，Auto 策略隐藏焦点环；切回手柄时恢复显示。
    assert!(mgr.set_input_source(InputSourceKind::Mouse));
    assert_eq!(mgr.last_input_source(), InputSourceKind::Mouse);
    assert!(!mgr.focus_visual(fid(1)).show_focus_ring);

    assert!(mgr.set_input_source(InputSourceKind::Touch));
    assert!(!mgr.focus_visual(fid(1)).show_focus_ring);

    assert!(mgr.set_input_source(InputSourceKind::Gamepad));
    assert!(mgr.focus_visual(fid(1)).show_focus_ring);
}

#[test]
fn spatial_2d_regular_grid_all_four_directions() {
    // 3x3 常规网格：节点 1..=9
    let mut nodes = Vec::new();
    for row in 0..3_u64 {
        for col in 0..3_u64 {
            let id = fid(row * 3 + col + 1);
            let rect = [col as f32 * 100.0, row as f32 * 60.0, 80.0, 40.0];
            nodes.push(SpatialNode::new(id, rect));
        }
    }
    let spatial = Spatial2D::default();
    let center = &nodes[4]; // id = 5, (row=1, col=1)

    assert_eq!(
        spatial.find_next(center, FocusDirection::Up, &nodes),
        Some(fid(2))
    );
    assert_eq!(
        spatial.find_next(center, FocusDirection::Down, &nodes),
        Some(fid(8))
    );
    assert_eq!(
        spatial.find_next(center, FocusDirection::Left, &nodes),
        Some(fid(4))
    );
    assert_eq!(
        spatial.find_next(center, FocusDirection::Right, &nodes),
        Some(fid(6))
    );
}

#[test]
fn spatial_2d_staggered_non_grid_hud_overlap_and_angle_cone() {
    let origin = SpatialNode::new(fid(1), [0.0, 100.0, 80.0, 40.0]);
    // 候选 2：侧轴（Y）有重叠，虽主轴稍远，应严格优于无重叠的候选 3。
    let aligned_overlap = SpatialNode::new(fid(2), [180.0, 110.0, 80.0, 40.0]);
    // 候选 3：主轴更近，但 Y 轴完全无重叠（错位偏下）。
    let closer_no_overlap = SpatialNode::new(fid(3), [100.0, 180.0, 80.0, 40.0]);

    let spatial = Spatial2D::default();
    assert_eq!(
        spatial.find_next(
            &origin,
            FocusDirection::Right,
            &[closer_no_overlap, aligned_overlap]
        ),
        Some(fid(2))
    );

    // 仅剩无重叠错位候选时，角度更贴近方向轴者优先，超出角度锥者被过滤。
    let gentle_stagger = SpatialNode::new(fid(10), [140.0, 160.0, 60.0, 30.0]);
    let steep_outside_cone = SpatialNode::new(fid(11), [20.0, 500.0, 60.0, 30.0]);
    let strict_spatial = Spatial2D::new(Spatial2DConfig {
        min_direction_cos: 0.5,
        ..Spatial2DConfig::default()
    });
    assert_eq!(
        strict_spatial.find_next(&origin, FocusDirection::Right, &[steep_outside_cone]),
        None
    );
    assert_eq!(
        strict_spatial.find_next(
            &origin,
            FocusDirection::Right,
            &[steep_outside_cone, gentle_stagger],
        ),
        Some(fid(10))
    );
}

#[test]
fn spatial_2d_boundary_no_target_and_invalid_rects() {
    let top_left = SpatialNode::new(fid(1), [0.0, 0.0, 60.0, 40.0]);
    let right_node = SpatialNode::new(fid(2), [100.0, 0.0, 60.0, 40.0]);
    let nan_node = SpatialNode::new(fid(3), [f32::NAN, 0.0, 60.0, 40.0]);
    let zero_node = SpatialNode::new(fid(4), [-80.0, 0.0, 0.0, 40.0]);

    let spatial = Spatial2D::default();
    let all = [top_left, right_node, nan_node, zero_node];

    assert_eq!(
        spatial.find_next(&top_left, FocusDirection::Left, &all),
        None
    );
    assert_eq!(spatial.find_next(&top_left, FocusDirection::Up, &all), None);
    assert_eq!(
        spatial.find_next(&right_node, FocusDirection::Right, &all),
        None
    );
    assert_eq!(
        spatial.find_next(&top_left, FocusDirection::Right, &all),
        Some(fid(2))
    );
    assert_eq!(
        spatial.find_next(&nan_node, FocusDirection::Right, &all),
        None
    );
}

#[test]
fn spatial_2d_tie_breaking_is_deterministic_and_order_independent() {
    // 源节点中心 (40, 120)，两个对称候选分别位于 (140, 60) 与 (140, 180)，
    // 相对源节点向右的几何距离、重叠与角度完全相等，按 FocusId::raw() 升序确定性决胜。
    let origin = SpatialNode::new(fid(1), [0.0, 100.0, 80.0, 40.0]);
    let low_id = SpatialNode::new(fid(10), [100.0, 40.0, 80.0, 40.0]);
    let high_id = SpatialNode::new(fid(20), [100.0, 160.0, 80.0, 40.0]);

    let config = Spatial2DConfig::default();
    let res_a =
        find_spatial_2d_candidate(&origin, FocusDirection::Right, &[low_id, high_id], config);
    let res_b =
        find_spatial_2d_candidate(&origin, FocusDirection::Right, &[high_id, low_id], config);
    assert_eq!(res_a, Some(fid(10)));
    assert_eq!(res_b, Some(fid(10)));
}

#[test]
fn spatial_2d_explicit_neighbor_override_and_fallback() {
    // 显式邻居覆写可直接指向任意合法目标（例如跨区快捷键回绕），缺失时回退几何寻路。
    let origin = SpatialNode::new(fid(1), [0.0, 0.0, 60.0, 40.0]).with_neighbors(
        SpatialNeighbors::new()
            .with_right(fid(99))
            .with_left(fid(404)),
    );
    let geo_right = SpatialNode::new(fid(2), [80.0, 0.0, 60.0, 40.0]);
    let explicit_far = SpatialNode::new(fid(99), [400.0, 300.0, 60.0, 40.0]);
    let geo_left = SpatialNode::new(fid(3), [-100.0, 0.0, 60.0, 40.0]);

    let spatial = Spatial2D::default();
    let all = [origin, geo_right, explicit_far, geo_left];
    assert_eq!(
        spatial.find_next(&origin, FocusDirection::Right, &all),
        Some(fid(99))
    );
    // 左向显式邻居 404 不在候选中，自动回退至几何左侧候选 3。
    assert_eq!(
        spatial.find_next(&origin, FocusDirection::Left, &all),
        Some(fid(3))
    );
}

#[test]
fn spatial_2d_analog_vector_and_step_nav_spatial_2d() {
    let nodes = [
        SpatialNode::new(fid(1), [0.0, 0.0, 50.0, 50.0]),
        SpatialNode::new(fid(2), [100.0, 0.0, 50.0, 50.0]),
        SpatialNode::new(fid(3), [0.0, 100.0, 50.0, 50.0]),
        SpatialNode::new(fid(4), [100.0, 100.0, 50.0, 50.0]),
    ];
    let config = Spatial2DConfig::default();

    // 左摇杆对角向量 (1, 1) 精准命中右下节点 4；零向量或 NaN 返回 None。
    assert_eq!(
        find_spatial_2d_candidate_by_vector(&nodes[0], [1.0, 1.0], &nodes, config),
        Some(fid(4))
    );
    assert_eq!(
        find_spatial_2d_candidate_by_vector(&nodes[0], [0.0, 0.0], &nodes, config),
        None,
    );
    assert_eq!(
        find_spatial_2d_candidate_by_vector(&nodes[0], [f32::NAN, 1.0], &nodes, config),
        None
    );

    // step_nav_spatial_2d 与 NavTopology::Spatial2D 状态机集成。
    let right = step_nav_spatial_2d(
        NavState {
            focused_index: Some(0),
            selected_index: None,
            count: nodes.len(),
            page_size: 2,
        },
        NavAction::Right,
        RovingActivation::FollowFocus,
        &nodes,
        Spatial2D::default(),
    );
    assert!(right.moved);
    assert_eq!(right.focused_index, Some(1));
    assert_eq!(right.selected_index, Some(1));

    let down = step_nav_spatial_2d(
        NavState {
            focused_index: right.focused_index,
            selected_index: right.selected_index,
            count: nodes.len(),
            page_size: 2,
        },
        NavAction::Down,
        RovingActivation::ManualActivate,
        &nodes,
        Spatial2D::default(),
    );
    assert!(down.moved);
    assert_eq!(down.focused_index, Some(3));
    assert_eq!(down.selected_index, Some(1));
}

#[test]
fn focus_manager_handle_spatial_2d_respects_modal_trap_and_gamepad_source() {
    let mut tree = FocusTree::new();
    tree.begin_scope(
        FocusScope::new(sid(100)).with_directional_navigation(DirectionalNavigationMode::enabled()),
    );
    tree.push_node(FocusNode::new(fid(1)));
    tree.begin_scope(
        FocusScope::new(sid(200)).with_directional_navigation(DirectionalNavigationMode::enabled()),
    );
    tree.push_node(FocusNode::new(fid(2)));
    tree.push_node(FocusNode::new(fid(3)));
    tree.end_scope();
    tree.end_scope();

    let nodes = [
        SpatialNode::new(fid(1), [0.0, 0.0, 60.0, 40.0]),
        SpatialNode::new(fid(2), [100.0, 0.0, 60.0, 40.0]),
        SpatialNode::new(fid(3), [200.0, 0.0, 60.0, 40.0]),
    ];

    let mut mgr = FocusManager::default();
    mgr.enter_focus_trap(
        &tree,
        FocusTrap::modal(sid(200)).with_initial_focus(fid(2)),
        FocusCause::Gamepad,
    );
    assert_eq!(mgr.focused(), Some(fid(2)));

    // 向左的 fid(1) 位于模态陷阱之外，禁止跳出。
    assert_eq!(
        mgr.handle_spatial_2d(
            &tree,
            FocusDirection::Left,
            &nodes,
            Spatial2D::default(),
            InputSourceKind::Gamepad,
        ),
        None
    );
    // 向右的 fid(3) 位于模态陷阱内，正常跳焦并维持手柄来源与焦点环。
    let moved = mgr
        .handle_spatial_2d(
            &tree,
            FocusDirection::Right,
            &nodes,
            Spatial2D::default(),
            InputSourceKind::Gamepad,
        )
        .expect("should move to fid(3) inside modal");
    assert_eq!(moved.to, Some(fid(3)));
    assert_eq!(moved.cause, FocusCause::Gamepad);
    assert_eq!(mgr.last_input_source(), InputSourceKind::Gamepad);
    assert!(mgr.focus_visual(fid(3)).show_focus_ring);
}

#[test]
fn focus_trap_nested_modal_and_popup_push_pop_exact_restore() {
    let mut tree = FocusTree::new();
    tree.push_node(FocusNode::new(fid(1)));
    tree.push_node(FocusNode::new(fid(2)));
    tree.begin_scope(FocusScope::new(sid(10)).with_navigation(TabNavigationMode::Cycle));
    tree.push_node(FocusNode::new(fid(11)));
    tree.push_node(FocusNode::new(fid(12)));
    tree.end_scope();
    tree.begin_scope(FocusScope::new(sid(20)).with_navigation(TabNavigationMode::Cycle));
    tree.push_node(FocusNode::new(fid(21)));
    tree.push_node(FocusNode::new(fid(22)));
    tree.end_scope();
    tree.begin_scope(FocusScope::new(sid(30)));
    tree.push_node(FocusNode::new(fid(31)));
    tree.end_scope();

    let mut mgr = FocusManager::default();
    mgr.request_focus_in_tree(&tree, fid(2), FocusCause::Gamepad);
    assert!(mgr.visual_active());

    // 压入 Modal 1 -> 焦点捕获至 fid(11)，Tab 严格限制在 Modal 1 内。
    let c1 = mgr
        .enter_focus_trap(&tree, FocusTrap::modal(sid(10)), FocusCause::Gamepad)
        .expect("modal 1 should capture focus");
    assert_eq!(c1.to, Some(fid(11)));
    let tab1 = mgr
        .handle_key(&tree, FocusKey::Tab)
        .expect("tab in modal 1");
    assert_eq!(tab1.to, Some(fid(12)));

    // 嵌套压入 Modal 2（指定初始焦点 fid(22)）。
    let c2 = mgr
        .enter_focus_trap(
            &tree,
            FocusTrap::modal(sid(20)).with_initial_focus(fid(22)),
            FocusCause::Gamepad,
        )
        .expect("modal 2 should capture initial focus");
    assert_eq!(c2.to, Some(fid(22)));

    // 在 Modal 2 之上再压入轻关闭 Popup 3。
    let c3 = mgr
        .enter_focus_trap(
            &tree,
            FocusTrap::light_dismiss(sid(30)),
            FocusCause::Gamepad,
        )
        .expect("popup 3 should capture focus");
    assert_eq!(c3.to, Some(fid(31)));

    // 依次退栈：Popup 3 -> Modal 2 (fid(22)) -> Modal 1 (fid(12)) -> Base (fid(2))。
    let r3 = mgr
        .exit_top_focus_trap(&tree, false)
        .expect("popup 3 exit report");
    assert_eq!(r3.overlay_scope, sid(30));
    assert_eq!(r3.outcome, ReturnFocusOutcome::Exact(fid(22)));
    assert_eq!(mgr.focused(), Some(fid(22)));

    let r2 = mgr
        .exit_top_focus_trap(&tree, false)
        .expect("modal 2 exit report");
    assert_eq!(r2.overlay_scope, sid(20));
    assert_eq!(r2.outcome, ReturnFocusOutcome::Exact(fid(12)));
    assert_eq!(mgr.focused(), Some(fid(12)));

    let r1 = mgr
        .exit_top_focus_trap(&tree, false)
        .expect("modal 1 exit report");
    assert_eq!(r1.overlay_scope, sid(10));
    assert_eq!(r1.outcome, ReturnFocusOutcome::Exact(fid(2)));
    assert_eq!(mgr.focused(), Some(fid(2)));
    assert!(mgr.focus_visual(fid(2)).show_focus_ring);
    assert!(mgr.trap_stack().is_empty());
    assert!(mgr.return_focus_stack().is_empty());
}

#[test]
fn focus_trap_destroyed_target_and_direct_scope_recovers_nearest_ancestor() {
    // Frame 1: ROOT -> ScopeA(100) -> [fid(101), SubScopeB(110) -> fid(111)], Modal(200) -> fid(201)
    let mut tree1 = FocusTree::new();
    tree1.push_node(FocusNode::new(fid(1)));
    tree1.begin_scope(FocusScope::new(sid(100)));
    tree1.push_node(FocusNode::new(fid(101)));
    tree1.begin_scope(FocusScope::new(sid(110)));
    tree1.push_node(FocusNode::new(fid(111)));
    tree1.end_scope();
    tree1.end_scope();
    tree1.begin_scope(FocusScope::new(sid(200)));
    tree1.push_node(FocusNode::new(fid(201)));
    tree1.end_scope();

    let mut mgr = FocusManager::default();
    mgr.request_focus_in_tree(&tree1, fid(111), FocusCause::Keyboard);
    mgr.enter_focus_trap(&tree1, FocusTrap::modal(sid(200)), FocusCause::Keyboard);
    assert_eq!(mgr.focused(), Some(fid(201)));

    // Frame 2: 原目标 fid(111) 与其直接作用域 SubScopeB(110) 均已销毁，仅祖父域 ScopeA(100) 存活。
    let mut tree2 = FocusTree::new();
    tree2.push_node(FocusNode::new(fid(1)));
    tree2.begin_scope(FocusScope::new(sid(100)));
    tree2.push_node(FocusNode::new(fid(101)));
    tree2.end_scope();

    let report = mgr
        .exit_focus_trap(&tree2, sid(200), false)
        .expect("should return fallback report");
    assert_eq!(
        report.outcome,
        ReturnFocusOutcome::NearestAncestor {
            scope: sid(100),
            target: fid(101),
        }
    );
    assert_eq!(mgr.focused(), Some(fid(101)));
}

#[test]
fn focus_trap_nested_modal_destroyed_outer_target_stays_within_outer_modal() {
    let mut tree1 = FocusTree::new();
    tree1.push_node(FocusNode::new(fid(1)));
    tree1.begin_scope(FocusScope::new(sid(10)));
    tree1.push_node(FocusNode::new(fid(11)));
    tree1.push_node(FocusNode::new(fid(12)));
    tree1.end_scope();
    tree1.begin_scope(FocusScope::new(sid(20)));
    tree1.push_node(FocusNode::new(fid(21)));
    tree1.end_scope();

    let mut mgr = FocusManager::default();
    mgr.request_focus_in_tree(&tree1, fid(1), FocusCause::Gamepad);
    mgr.enter_focus_trap(&tree1, FocusTrap::modal(sid(10)), FocusCause::Gamepad);
    assert_eq!(mgr.focused(), Some(fid(11)));
    mgr.enter_focus_trap(&tree1, FocusTrap::modal(sid(20)), FocusCause::Gamepad);
    assert_eq!(mgr.focused(), Some(fid(21)));

    // 内层 Modal 2 关闭前，外层 Modal 1 原先聚焦的 fid(11) 已被销毁，仅剩 fid(12)。
    let mut tree2 = FocusTree::new();
    tree2.push_node(FocusNode::new(fid(1)));
    tree2.begin_scope(FocusScope::new(sid(10)));
    tree2.push_node(FocusNode::new(fid(12)));
    tree2.end_scope();

    let report = mgr
        .exit_focus_trap(&tree2, sid(20), false)
        .expect("modal 2 exit report");
    assert_eq!(
        report.outcome,
        ReturnFocusOutcome::NearestAncestor {
            scope: sid(10),
            target: fid(12),
        }
    );
    assert_eq!(mgr.focused(), Some(fid(12)));
    assert_eq!(mgr.active_modal_scope(), Some(sid(10)));
}

#[test]
fn focus_trap_destroyed_target_and_ancestors_falls_back_to_default_or_cleared() {
    let mut tree1 = FocusTree::new();
    tree1.push_node(FocusNode::new(fid(1)));
    tree1.begin_scope(FocusScope::new(sid(100)));
    tree1.push_node(FocusNode::new(fid(101)));
    tree1.end_scope();
    tree1.begin_scope(FocusScope::new(sid(200)));
    tree1.push_node(FocusNode::new(fid(201)));
    tree1.end_scope();

    let mut mgr = FocusManager::default();
    mgr.request_focus_in_tree(&tree1, fid(101), FocusCause::Keyboard);
    mgr.enter_focus_trap(&tree1, FocusTrap::modal(sid(200)), FocusCause::Keyboard);

    // 原节点与 ScopeA(100) 全部销毁，应回退至根作用域默认焦点 fid(1)。
    let mut tree2 = FocusTree::new();
    tree2.push_node(FocusNode::new(fid(1)));

    let report = mgr
        .exit_focus_trap(&tree2, sid(200), false)
        .expect("default fallback report");
    assert_eq!(report.outcome, ReturnFocusOutcome::DefaultFallback(fid(1)));
    assert_eq!(mgr.focused(), Some(fid(1)));

    // skip_restore = true 时仅出栈不覆盖当前焦点。
    mgr.enter_focus_trap(
        &tree1,
        FocusTrap::light_dismiss(sid(200)),
        FocusCause::Pointer,
    );
    let skipped = mgr
        .exit_focus_trap(&tree1, sid(200), true)
        .expect("skipped report");
    assert_eq!(skipped.outcome, ReturnFocusOutcome::Skipped);
    assert_eq!(skipped.changed, None);

    // 整树无任何可聚焦节点时，合法清焦并返回 Cleared。
    mgr.request_focus_in_tree(&tree1, fid(1), FocusCause::Keyboard);
    mgr.enter_focus_trap(&tree1, FocusTrap::modal(sid(200)), FocusCause::Keyboard);
    let empty_tree = FocusTree::new();
    let cleared = mgr
        .exit_focus_trap(&empty_tree, sid(200), false)
        .expect("cleared report");
    assert_eq!(cleared.outcome, ReturnFocusOutcome::Cleared);
    assert_eq!(mgr.focused(), None);
}

#[test]
fn focus_changed_and_return_focus_serde_roundtrip() {
    // 构造超过 SmallVec 内联容量（4）的作用域链，验证堆溢出场景下的往返序列化。
    let changed = FocusChanged {
        from: Some(fid(10)),
        to: Some(fid(20)),
        cause: FocusCause::Gamepad,
        left_scopes: smallvec::smallvec![sid(1), sid(2), sid(3), sid(4), sid(5)],
        entered_scopes: smallvec::smallvec![sid(6), sid(7)],
    };
    let bytes = postcard::to_allocvec(&changed).expect("serialize FocusChanged");
    let decoded: FocusChanged = postcard::from_bytes(&bytes).expect("deserialize FocusChanged");
    assert_eq!(decoded, changed);

    let report = ReturnFocus {
        overlay_scope: sid(200),
        outcome: ReturnFocusOutcome::NearestAncestor {
            scope: sid(100),
            target: fid(101),
        },
        changed: Some(changed.clone()),
    };
    let report_bytes = postcard::to_allocvec(&report).expect("serialize ReturnFocus");
    let decoded_report: ReturnFocus =
        postcard::from_bytes(&report_bytes).expect("deserialize ReturnFocus");
    assert_eq!(decoded_report, report);

    let skipped = ReturnFocus {
        overlay_scope: sid(201),
        outcome: ReturnFocusOutcome::Skipped,
        changed: None,
    };
    let skipped_bytes = postcard::to_allocvec(&skipped).expect("serialize skipped ReturnFocus");
    let decoded_skipped: ReturnFocus =
        postcard::from_bytes(&skipped_bytes).expect("deserialize skipped ReturnFocus");
    assert_eq!(decoded_skipped, skipped);

    let f6_moved = F6Result::Moved(changed);
    let f6_bytes = postcard::to_allocvec(&f6_moved).expect("serialize F6Result");
    let decoded_f6: F6Result = postcard::from_bytes(&f6_bytes).expect("deserialize F6Result");
    assert_eq!(decoded_f6, f6_moved);
}

#[test]
fn spatial_2d_wall_hit_updates_input_source_and_focus_ring() {
    let mut tree = FocusTree::new();
    tree.begin_scope(
        FocusScope::new(sid(100)).with_directional_navigation(DirectionalNavigationMode::enabled()),
    );
    tree.push_node(FocusNode::new(fid(1)));
    tree.push_node(FocusNode::new(fid(2)));
    tree.end_scope();

    let nodes = [
        SpatialNode::new(fid(1), [0.0, 0.0, 60.0, 40.0]),
        SpatialNode::new(fid(2), [100.0, 0.0, 60.0, 40.0]),
    ];

    let mut mgr = FocusManager::default();
    mgr.request_focus_in_tree(&tree, fid(1), FocusCause::Pointer);
    assert_eq!(mgr.last_input_source(), InputSourceKind::Mouse);
    assert!(!mgr.focus_visual(fid(1)).show_focus_ring);

    // 最左节点继续向左撞墙返回 None，但必须切换输入源为 Gamepad 并显露焦点环。
    assert_eq!(
        mgr.handle_spatial_2d(
            &tree,
            FocusDirection::Left,
            &nodes,
            Spatial2D::default(),
            InputSourceKind::Gamepad,
        ),
        None
    );
    assert_eq!(mgr.last_input_source(), InputSourceKind::Gamepad);
    assert!(mgr.focus_visual(fid(1)).show_focus_ring);

    // 重置为鼠标输入源后，验证连续向量寻路撞墙同样切换输入源。
    mgr.set_input_source(InputSourceKind::Mouse);
    assert!(!mgr.focus_visual(fid(1)).show_focus_ring);
    assert_eq!(
        mgr.handle_spatial_2d_vector(
            &tree,
            [-1.0, 0.0],
            &nodes,
            Spatial2D::default(),
            InputSourceKind::Gamepad,
        ),
        None
    );
    assert_eq!(mgr.last_input_source(), InputSourceKind::Gamepad);
    assert!(mgr.focus_visual(fid(1)).show_focus_ring);

    // 零向量或非有限向量不应误切输入源。
    mgr.set_input_source(InputSourceKind::Mouse);
    assert_eq!(
        mgr.handle_spatial_2d_vector(
            &tree,
            [0.0, 0.0],
            &nodes,
            Spatial2D::default(),
            InputSourceKind::Gamepad,
        ),
        None
    );
    assert_eq!(
        mgr.handle_spatial_2d_vector(
            &tree,
            [f32::NAN, 0.0],
            &nodes,
            Spatial2D::default(),
            InputSourceKind::Gamepad,
        ),
        None
    );
    assert_eq!(mgr.last_input_source(), InputSourceKind::Mouse);
}

#[test]
fn spatial_2d_and_xy_focus_reject_non_finite_rects() {
    let mut tree = FocusTree::new();
    tree.begin_scope(
        FocusScope::new(sid(100)).with_directional_navigation(DirectionalNavigationMode::enabled()),
    );
    tree.push_node(FocusNode::new(fid(1)));
    tree.push_node(FocusNode::new(fid(2)));
    tree.push_node(FocusNode::new(fid(3)));
    tree.end_scope();

    let mut mgr = FocusManager::default();
    mgr.request_focus_in_tree(&tree, fid(1), FocusCause::Keyboard);

    // 起点宽为 NaN（NaN <= 0.0 为 false）必须被前置过滤。
    let bad_origin_spatial = [
        SpatialNode::new(fid(1), [0.0, 0.0, f32::NAN, 40.0]),
        SpatialNode::new(fid(2), [100.0, 0.0, 60.0, 40.0]),
    ];
    assert_eq!(
        mgr.handle_spatial_2d(
            &tree,
            FocusDirection::Right,
            &bad_origin_spatial,
            Spatial2D::default(),
            InputSourceKind::Gamepad,
        ),
        None
    );

    let bad_origin_xy = [
        (fid(1), [0.0, 0.0, f32::NAN, 40.0]),
        (fid(2), [100.0, 0.0, 60.0, 40.0]),
    ];
    assert_eq!(
        mgr.handle_xy_focus(&tree, RovingKey::Right, &bad_origin_xy),
        None
    );

    // 候选含 NaN/Inf 矩形时跳过非法候选并命中合法候选 fid(3)。
    let mixed_spatial = [
        SpatialNode::new(fid(1), [0.0, 0.0, 60.0, 40.0]),
        SpatialNode::new(fid(2), [80.0, 0.0, f32::NAN, 40.0]),
        SpatialNode::new(fid(3), [160.0, 0.0, 60.0, 40.0]),
    ];
    let moved = mgr
        .handle_spatial_2d(
            &tree,
            FocusDirection::Right,
            &mixed_spatial,
            Spatial2D::default(),
            InputSourceKind::Gamepad,
        )
        .expect("should skip non-finite candidate and focus fid(3)");
    assert_eq!(moved.to, Some(fid(3)));
}

#[test]
fn enter_focus_trap_reentry_preserves_external_return_target_and_stack_order() {
    let mut tree = FocusTree::new();
    tree.push_node(FocusNode::new(fid(1)));
    tree.begin_scope(FocusScope::new(sid(200)).with_navigation(TabNavigationMode::Cycle));
    tree.push_node(FocusNode::new(fid(201)));
    tree.push_node(FocusNode::new(fid(202)));
    tree.end_scope();
    tree.begin_scope(FocusScope::new(sid(300)));
    tree.push_node(FocusNode::new(fid(301)));
    tree.end_scope();

    let mut mgr = FocusManager::default();
    mgr.request_focus_in_tree(&tree, fid(1), FocusCause::Gamepad);

    // 首次进入 Modal(200)，捕获外部恢复目标 fid(1)，焦点落至 fid(201)。
    let entered = mgr
        .enter_focus_trap(
            &tree,
            FocusTrap::modal(sid(200)).with_initial_focus(fid(201)),
            FocusCause::Gamepad,
        )
        .expect("initial modal entry");
    assert_eq!(entered.to, Some(fid(201)));

    // 用户在模态内导航到 fid(202)。
    mgr.handle_key(&tree, FocusKey::Tab)
        .expect("tab to fid(202)");
    assert_eq!(mgr.focused(), Some(fid(202)));

    // 同 ScopeId 重入 enter_focus_trap：不得覆写外部恢复目标 fid(1)，也不打断模态内当前焦点 fid(202)。
    assert_eq!(
        mgr.enter_focus_trap(
            &tree,
            FocusTrap::modal(sid(200)).with_initial_focus(fid(201)),
            FocusCause::Programmatic,
        ),
        None
    );
    assert_eq!(mgr.focused(), Some(fid(202)));
    assert_eq!(mgr.return_focus_stack().len(), 1);
    assert_eq!(mgr.return_focus_stack()[0].target, Some(fid(1)));

    // 在 Modal(200) 之上压入 Popup(300)，再重入 Modal(200) 不得破坏既有陷阱栈顺序或抢占顶层焦点。
    mgr.enter_focus_trap(
        &tree,
        FocusTrap::light_dismiss(sid(300)),
        FocusCause::Gamepad,
    );
    assert_eq!(
        mgr.enter_focus_trap(&tree, FocusTrap::modal(sid(200)), FocusCause::Programmatic),
        None
    );
    assert_eq!(mgr.focused(), Some(fid(301)));
    assert_eq!(mgr.trap_stack().len(), 2);
    assert_eq!(mgr.trap_stack()[0].scope, sid(200));
    assert_eq!(mgr.trap_stack()[1].scope, sid(300));

    let _ = mgr.exit_top_focus_trap(&tree, false);
    assert_eq!(mgr.focused(), Some(fid(202)));

    let exited = mgr
        .exit_focus_trap(&tree, sid(200), false)
        .expect("exit modal 200");
    assert_eq!(exited.outcome, ReturnFocusOutcome::Exact(fid(1)));
    assert_eq!(mgr.focused(), Some(fid(1)));
}

#[test]
fn enter_focus_trap_unmounted_first_frame_sets_pending_and_clears_external_focus() {
    // Frame 1：仅挂载外部节点 fid(1)，模态作用域 sid(200) 尚未入树。
    let mut tree1 = FocusTree::new();
    tree1.push_node(FocusNode::new(fid(1)));

    let mut mgr = FocusManager::default();
    mgr.request_focus_in_tree(&tree1, fid(1), FocusCause::Gamepad);
    assert_eq!(mgr.focused(), Some(fid(1)));

    let cleared = mgr
        .enter_focus_trap(
            &tree1,
            FocusTrap::modal(sid(200)).with_initial_focus(fid(201)),
            FocusCause::Gamepad,
        )
        .expect("unmounted modal should clear disallowed external focus");
    assert_eq!(cleared.from, Some(fid(1)));
    assert_eq!(cleared.to, None);
    assert_eq!(mgr.focused(), None);
    assert_eq!(mgr.pending_focus(), Some((fid(201), FocusCause::Gamepad)));

    // Frame 2：模态入树后 reconcile 兑现 pending_focus，聚焦至 fid(201)。
    let mut tree2 = FocusTree::new();
    tree2.push_node(FocusNode::new(fid(1)));
    tree2.begin_scope(FocusScope::new(sid(200)));
    tree2.push_node(FocusNode::new(fid(201)));
    tree2.end_scope();

    let reconciled = mgr
        .reconcile(&tree2)
        .expect("reconcile should fulfill pending initial focus");
    assert_eq!(reconciled.to, Some(fid(201)));
    assert_eq!(reconciled.cause, FocusCause::Gamepad);
    assert_eq!(mgr.focused(), Some(fid(201)));
    assert_eq!(mgr.pending_focus(), None);

    // 退出模态后，应准确恢复到 Frame 1 进入模态前的外部焦点 fid(1)。
    let exited = mgr
        .exit_focus_trap(&tree2, sid(200), false)
        .expect("exit modal should restore external focus");
    assert_eq!(exited.outcome, ReturnFocusOutcome::Exact(fid(1)));
    assert_eq!(mgr.focused(), Some(fid(1)));
}

#[test]
fn empty_containers_and_disabled_once_focus_do_not_deadlock_tab_switching() {
    let mut tree = FocusTree::new();
    tree.push_node(FocusNode::new(fid(1)));
    // 空 Local 容器。
    tree.begin_scope(FocusScope::new(sid(10)));
    tree.end_scope();
    // 空 Cycle 容器。
    tree.begin_scope(FocusScope::new(sid(20)).with_navigation(TabNavigationMode::Cycle));
    tree.end_scope();
    // 仅包含禁用节点的 Once 容器。
    tree.begin_scope(FocusScope::new(sid(30)).with_navigation(TabNavigationMode::Once));
    tree.push_node(FocusNode::new(fid(31)).with_enabled(false));
    tree.end_scope();
    // 自聚焦作用域与同名禁用叶子节点冲突时，应视为不可聚焦。
    tree.begin_scope(FocusScope::new(sid(40)).with_self_focusable(true));
    tree.push_node(FocusNode::new(sid(40).as_focus_id()).with_enabled(false));
    tree.end_scope();
    tree.push_node(FocusNode::new(fid(2)));

    assert!(!tree.is_focusable(sid(40).as_focus_id()));
    assert_eq!(tree.first_focusable_in_scope(sid(40)), None);

    let mut mgr = FocusManager::default();
    mgr.request_focus_in_tree(&tree, fid(1), FocusCause::Keyboard);

    // Tab 与 Shift+Tab 必须平滑越过所有空容器与失活容器。
    let next = mgr
        .handle_key(&tree, FocusKey::Tab)
        .expect("tab should skip empty containers");
    assert_eq!(next.to, Some(fid(2)));
    let prev = mgr
        .handle_key(&tree, FocusKey::ShiftTab)
        .expect("shift-tab should skip empty containers");
    assert_eq!(prev.to, Some(fid(1)));

    // 若焦点停留在内层非模态 Cycle 容器的 `tab_stop == false` 节点（该容器无任何 Tab 停点），
    // Tab 应安全回退到外层有效根而不死锁。
    let mut tree_cycle = FocusTree::new();
    tree_cycle.push_node(FocusNode::new(fid(1)));
    tree_cycle.begin_scope(FocusScope::new(sid(50)).with_navigation(TabNavigationMode::Cycle));
    tree_cycle.push_node(FocusNode::new(fid(51)).with_tab_stop(false));
    tree_cycle.end_scope();
    tree_cycle.push_node(FocusNode::new(fid(2)));

    mgr.request_focus_in_tree(&tree_cycle, fid(51), FocusCause::Programmatic);
    let escaped = mgr
        .handle_key(&tree_cycle, FocusKey::Tab)
        .expect("empty non-modal cycle container must not deadlock tab");
    assert_eq!(escaped.to, Some(fid(2)));

    // Once 容器内当前焦点节点在 reconcile 前变为禁用态时，Tab 不得滞留于该禁用节点。
    let mut tree_once_a = FocusTree::new();
    tree_once_a.push_node(FocusNode::new(fid(1)));
    tree_once_a.begin_scope(FocusScope::new(sid(60)).with_navigation(TabNavigationMode::Once));
    tree_once_a.push_node(FocusNode::new(fid(61)));
    tree_once_a.end_scope();
    tree_once_a.push_node(FocusNode::new(fid(2)));
    mgr.request_focus_in_tree(&tree_once_a, fid(61), FocusCause::Keyboard);

    let mut tree_once_b = FocusTree::new();
    tree_once_b.push_node(FocusNode::new(fid(1)));
    tree_once_b.begin_scope(FocusScope::new(sid(60)).with_navigation(TabNavigationMode::Once));
    tree_once_b.push_node(FocusNode::new(fid(61)).with_enabled(false));
    tree_once_b.end_scope();
    tree_once_b.push_node(FocusNode::new(fid(2)));
    let moved = mgr
        .handle_key(&tree_once_b, FocusKey::Tab)
        .expect("tab must leave disabled node inside once container");
    assert_eq!(moved.to, Some(fid(2)));

    // 空模态容器内按 Tab/Shift+Tab 必须消费为 None，严禁逃逸至背景节点。
    let mut tree_empty_modal = FocusTree::new();
    tree_empty_modal.push_node(FocusNode::new(fid(1)));
    tree_empty_modal.begin_scope(FocusScope::new(sid(70)));
    tree_empty_modal.end_scope();
    mgr.enter_focus_trap(
        &tree_empty_modal,
        FocusTrap::modal(sid(70)),
        FocusCause::Keyboard,
    );
    assert_eq!(mgr.focused(), None);
    assert_eq!(mgr.handle_key(&tree_empty_modal, FocusKey::Tab), None);
    assert_eq!(mgr.handle_key(&tree_empty_modal, FocusKey::ShiftTab), None);
}

#[test]
fn dangling_focus_fallback_survives_removed_or_disabled_ancestors_inside_modal() {
    // 模态内三层嵌套：Modal(100) -> OuterSection(110) -> InnerSection(120) -> SubSection(130) -> fid(131)。
    let mut tree1 = FocusTree::new();
    tree1.push_node(FocusNode::new(fid(1)));
    tree1.begin_scope(FocusScope::new(sid(100)));
    tree1.push_node(FocusNode::new(fid(101)));
    tree1.begin_scope(FocusScope::new(sid(110)));
    tree1.push_node(FocusNode::new(fid(111)));
    tree1.begin_scope(FocusScope::new(sid(120)));
    tree1.begin_scope(FocusScope::new(sid(130)));
    tree1.push_node(FocusNode::new(fid(131)));
    tree1.end_scope();
    tree1.end_scope();
    tree1.end_scope();
    tree1.end_scope();

    let mut mgr = FocusManager::default();
    mgr.request_focus_in_tree(&tree1, fid(1), FocusCause::Keyboard);
    mgr.enter_focus_trap(
        &tree1,
        FocusTrap::modal(sid(100)).with_initial_focus(fid(131)),
        FocusCause::Keyboard,
    );
    assert_eq!(mgr.focused(), Some(fid(131)));

    // Frame 2：InnerSection(120) 与 SubSection(130) 同被移除，应就近回退到 OuterSection(110) 的 fid(111)，
    // 而不是越级跳到 Modal(100) 的 fid(101) 或泄漏至背景 fid(1)。
    let mut tree2 = FocusTree::new();
    tree2.push_node(FocusNode::new(fid(1)));
    tree2.begin_scope(FocusScope::new(sid(100)));
    tree2.push_node(FocusNode::new(fid(101)));
    tree2.begin_scope(FocusScope::new(sid(110)));
    tree2.push_node(FocusNode::new(fid(111)));
    tree2.end_scope();
    tree2.end_scope();

    let fb = mgr
        .reconcile(&tree2)
        .expect("removed nested scopes inside modal must fall back to nearest surviving ancestor");
    assert_eq!(fb.from, Some(fid(131)));
    assert_eq!(fb.to, Some(fid(111)));
    assert_eq!(fb.cause, FocusCause::Fallback);

    // Frame 3：同样验证中间作用域被禁用（未移除）时，依然沿父链回退至 OuterSection(110) 内的存活节点。
    mgr.request_focus_in_tree(&tree1, fid(131), FocusCause::Keyboard);
    let mut tree3 = FocusTree::new();
    tree3.push_node(FocusNode::new(fid(1)));
    tree3.begin_scope(FocusScope::new(sid(100)));
    tree3.push_node(FocusNode::new(fid(101)));
    tree3.begin_scope(FocusScope::new(sid(110)));
    tree3.push_node(FocusNode::new(fid(111)));
    tree3.begin_scope(FocusScope::new(sid(120)).with_enabled(false));
    tree3.begin_scope(FocusScope::new(sid(130)));
    tree3.push_node(FocusNode::new(fid(131)));
    tree3.end_scope();
    tree3.end_scope();
    tree3.end_scope();
    tree3.end_scope();

    let fb_disabled = mgr
        .reconcile(&tree3)
        .expect("disabled intermediate ancestor inside modal must fall back to outer section");
    assert_eq!(fb_disabled.to, Some(fid(111)));
}

#[test]
fn dangling_focus_fallback_scans_past_excluded_child_and_prunes_stale_active_descendant() {
    let mut tree1 = FocusTree::new();
    tree1.begin_scope(FocusScope::new(sid(10)));
    tree1.push_node(FocusNode::new(fid(101)));
    tree1.push_node(FocusNode::new(fid(102)));
    tree1.end_scope();

    let mut mgr = FocusManager::default();
    mgr.request_focus_in_tree(&tree1, fid(101), FocusCause::Keyboard);
    assert!(mgr.set_active_descendant(fid(101), fid(9001)));

    // 仅移除 fid(101) 及其宿主：焦点回退至 fid(102)，且悬空 active_descendant 必须自动清零。
    let mut tree2 = FocusTree::new();
    tree2.begin_scope(FocusScope::new(sid(10)));
    tree2.push_node(FocusNode::new(fid(102)));
    tree2.end_scope();

    let fb = mgr
        .reconcile(&tree2)
        .expect("removed focused node must fall back");
    assert_eq!(fb.to, Some(fid(102)));
    assert_eq!(mgr.active_descendant(), None);
}

#[test]
fn nested_modal_out_of_order_close_splices_return_chain_and_preserves_foreground_focus() {
    let mut tree_all = FocusTree::new();
    tree_all.push_node(FocusNode::new(fid(1)));
    tree_all.push_node(FocusNode::new(fid(2)));
    tree_all.begin_scope(FocusScope::new(sid(10)).with_navigation(TabNavigationMode::Cycle));
    tree_all.push_node(FocusNode::new(fid(11)));
    tree_all.push_node(FocusNode::new(fid(12)));
    tree_all.end_scope();
    tree_all.begin_scope(FocusScope::new(sid(20)).with_navigation(TabNavigationMode::Cycle));
    tree_all.push_node(FocusNode::new(fid(21)));
    tree_all.push_node(FocusNode::new(fid(22)));
    tree_all.end_scope();

    let mut mgr = FocusManager::default();
    mgr.request_focus_in_tree(&tree_all, fid(2), FocusCause::Keyboard);
    mgr.enter_focus_trap(&tree_all, FocusTrap::modal(sid(10)), FocusCause::Keyboard);
    assert_eq!(mgr.focused(), Some(fid(11)));
    mgr.enter_focus_trap(&tree_all, FocusTrap::modal(sid(20)), FocusCause::Keyboard);
    assert_eq!(mgr.focused(), Some(fid(21)));
    mgr.handle_key(&tree_all, FocusKey::Tab)
        .expect("tab to fid(22) in modal B");
    assert_eq!(mgr.focused(), Some(fid(22)));

    // 乱序关闭下层 Modal A，此时上层 Modal B 仍在前景活跃。
    let mut tree_only_b = FocusTree::new();
    tree_only_b.push_node(FocusNode::new(fid(1)));
    tree_only_b.push_node(FocusNode::new(fid(2)));
    tree_only_b.begin_scope(FocusScope::new(sid(20)).with_navigation(TabNavigationMode::Cycle));
    tree_only_b.push_node(FocusNode::new(fid(21)));
    tree_only_b.push_node(FocusNode::new(fid(22)));
    tree_only_b.end_scope();

    let r_a = mgr
        .exit_focus_trap(&tree_only_b, sid(10), false)
        .expect("closing lower modal A returns report");
    assert_eq!(r_a.outcome, ReturnFocusOutcome::Skipped);
    assert_eq!(r_a.changed, None);
    // 前景 Modal B 中的当前焦点 fid(22) 必须完全不受干扰。
    assert_eq!(mgr.focused(), Some(fid(22)));
    assert_eq!(mgr.active_modal_scope(), Some(sid(20)));

    // 随后关闭上层 Modal B：必须通过拼接后的恢复链精确归还至原始触发点 fid(2)。
    let mut tree_main = FocusTree::new();
    tree_main.push_node(FocusNode::new(fid(1)));
    tree_main.push_node(FocusNode::new(fid(2)));

    let r_b = mgr
        .exit_focus_trap(&tree_main, sid(20), false)
        .expect("closing top modal B must restore spliced return target");
    assert_eq!(r_b.outcome, ReturnFocusOutcome::Exact(fid(2)));
    assert_eq!(mgr.focused(), Some(fid(2)));
    assert!(mgr.trap_stack().is_empty());
    assert!(mgr.return_focus_stack().is_empty());
}

#[test]
fn three_level_nested_modal_middle_close_restores_full_chain_in_order() {
    let mut tree = FocusTree::new();
    tree.push_node(FocusNode::new(fid(1)));
    tree.begin_scope(FocusScope::new(sid(10)));
    tree.push_node(FocusNode::new(fid(11)));
    tree.push_node(FocusNode::new(fid(12)));
    tree.end_scope();
    tree.begin_scope(FocusScope::new(sid(20)));
    tree.push_node(FocusNode::new(fid(21)));
    tree.end_scope();
    tree.begin_scope(FocusScope::new(sid(30)));
    tree.push_node(FocusNode::new(fid(31)));
    tree.end_scope();

    let mut mgr = FocusManager::default();
    mgr.request_focus_in_tree(&tree, fid(1), FocusCause::Gamepad);
    mgr.enter_focus_trap(
        &tree,
        FocusTrap::modal(sid(10)).with_initial_focus(fid(12)),
        FocusCause::Gamepad,
    );
    mgr.enter_focus_trap(&tree, FocusTrap::modal(sid(20)), FocusCause::Gamepad);
    mgr.enter_focus_trap(&tree, FocusTrap::modal(sid(30)), FocusCause::Gamepad);
    assert_eq!(mgr.focused(), Some(fid(31)));

    // 乱序关闭中间层 Modal B（sid(20)），前景 Modal C 保持焦点 fid(31)。
    let mid = mgr
        .exit_focus_trap(&tree, sid(20), false)
        .expect("middle modal close report");
    assert_eq!(mid.outcome, ReturnFocusOutcome::Skipped);
    assert_eq!(mgr.focused(), Some(fid(31)));

    // 关闭顶层 Modal C：通过拼接链回到 Modal A 的 fid(12)。
    let top = mgr
        .exit_focus_trap(&tree, sid(30), false)
        .expect("top modal close report");
    assert_eq!(top.outcome, ReturnFocusOutcome::Exact(fid(12)));
    assert_eq!(mgr.focused(), Some(fid(12)));

    // 最后关闭 Modal A：精确回到主界面 fid(1)。
    let base = mgr
        .exit_focus_trap(&tree, sid(10), false)
        .expect("outer modal close report");
    assert_eq!(base.outcome, ReturnFocusOutcome::Exact(fid(1)));
    assert_eq!(mgr.focused(), Some(fid(1)));
    assert!(mgr.trap_stack().is_empty());
    assert!(mgr.return_focus_stack().is_empty());
}

#[test]
fn input_passthrough_scope_and_node_inheritance_and_hash() {
    let mut tree = FocusTree::new();
    tree.push_node(FocusNode::new(fid(1)));
    tree.push_node(FocusNode::new(fid(2)).with_input_passthrough(true));
    tree.begin_scope(FocusScope::new(sid(100)).with_input_passthrough(true));
    tree.push_node(FocusNode::new(fid(101)));
    tree.begin_scope(FocusScope::new(sid(102)));
    tree.push_node(FocusNode::new(fid(103)));
    tree.end_scope();
    tree.end_scope();
    tree.begin_scope(FocusScope::new(sid(200)));
    tree.push_node(FocusNode::new(fid(201)));
    tree.end_scope();

    assert!(!tree.is_node_in_input_passthrough(fid(1)));
    assert!(tree.is_node_in_input_passthrough(fid(2)));
    assert!(tree.is_scope_in_input_passthrough(sid(100)));
    assert!(tree.is_node_in_input_passthrough(fid(101)));
    assert!(tree.is_scope_in_input_passthrough(sid(102)));
    assert!(tree.is_node_in_input_passthrough(fid(103)));
    assert!(!tree.is_scope_in_input_passthrough(sid(200)));
    assert!(!tree.is_node_in_input_passthrough(fid(201)));

    let hash_with_passthrough = tree.fingerprint();

    let mut plain_tree = FocusTree::new();
    plain_tree.push_node(FocusNode::new(fid(1)));
    plain_tree.push_node(FocusNode::new(fid(2)));
    plain_tree.begin_scope(FocusScope::new(sid(100)));
    plain_tree.push_node(FocusNode::new(fid(101)));
    plain_tree.begin_scope(FocusScope::new(sid(102)));
    plain_tree.push_node(FocusNode::new(fid(103)));
    plain_tree.end_scope();
    plain_tree.end_scope();
    plain_tree.begin_scope(FocusScope::new(sid(200)));
    plain_tree.push_node(FocusNode::new(fid(201)));
    plain_tree.end_scope();

    assert_ne!(hash_with_passthrough, plain_tree.fingerprint());

    let encoded_scope =
        postcard::to_allocvec(&FocusScope::new(sid(100)).with_input_passthrough(true))
            .expect("encode scope");
    let decoded_scope: FocusScope = postcard::from_bytes(&encoded_scope).expect("decode scope");
    assert!(decoded_scope.input_passthrough);

    let encoded_node = postcard::to_allocvec(&FocusNode::new(fid(2)).with_input_passthrough(true))
        .expect("encode node");
    let decoded_node: FocusNode = postcard::from_bytes(&encoded_node).expect("decode node");
    assert!(decoded_node.input_passthrough);
}
