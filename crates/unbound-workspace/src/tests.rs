//! `unbound-workspace` 纯逻辑内核全量单元测试。
//!
//! 覆盖强类型身份、N 路同向展平、五步原子事务与无副作用回滚、焦点就近回落、
//! Pane Zoom 视图态与自动退出、固定标签分区隔离、尾标签与关闭激活策略、
//! `clone_tab` 单例退化与嵌套过滤、生命周期事件、关闭前拦截钩子、
//! 单窗拓扑撤销栈边界、四级 `Esc` 取消链与默认策略阈值。

use std::collections::HashSet;

use crate::{
    AllowAllCloseHook, BaselineHitSnapshot, BatchCloseScope, BeforeCloseContext, CloneOutcome,
    CloneProvider, CloseActivationOrder, CloseDecision, CloseReason, CloseTabOutcome, ColorGroupId,
    ContentId, DockCandidate, DockDragModifiers, DockEdge, DockSession, DragPolicy, DragSource,
    EscCancelContext, EscCancelStep, LastTabPolicy, LayoutNode, LayoutRect, NodeId,
    OsTopmostWindowHint, Point2D, SlotId, SnapshotLayoutMetrics, SplitDirection, SplitNode,
    SplitOrientation, TabColorGroup, TabGroupColor, TabGroupNode, TabSlot, TabSlotKind,
    WEIGHT_SUM_EPSILON, WindowId, Workspace, WorkspaceCommand, WorkspaceError,
    WorkspaceLifecycleEvent, WorkspacePolicy, normalize_tree, validate_tree,
};

/// 测试用克隆提供者：记录单例集合并单调分配新的 `ContentId`。
struct MockCloneProvider {
    singletons: HashSet<ContentId>,
    next_content: u64,
}

impl MockCloneProvider {
    fn new(singletons: impl IntoIterator<Item = ContentId>, start_id: u64) -> Self {
        Self {
            singletons: singletons.into_iter().collect(),
            next_content: start_id,
        }
    }
}

impl CloneProvider for MockCloneProvider {
    fn is_singleton(&self, content_id: ContentId) -> bool {
        self.singletons.contains(&content_id)
    }

    fn clone_content(&mut self, _content_id: ContentId) -> ContentId {
        let id = ContentId::new(self.next_content);
        self.next_content += 1;
        id
    }
}

#[test]
fn strong_ids_and_serde_roundtrip() {
    let nid = NodeId::new(1);
    let sid = SlotId::new(2);
    let cid = ContentId::new(3);
    let wid = WindowId::new(4);

    assert_eq!(nid.raw(), 1);
    assert_eq!(sid.raw(), 2);
    assert_eq!(cid.raw(), 3);
    assert_eq!(wid.raw(), 4);
    assert_eq!(nid.to_string(), "node-1");
    assert_eq!(sid.to_string(), "slot-2");
    assert_eq!(cid.to_string(), "content-3");
    assert_eq!(wid.to_string(), "window-4");

    let mut ws = Workspace::new(wid, true, ContentId::new(100), WorkspacePolicy::default());
    let root_group = ws.focused_group_id();
    ws.add_tab(root_group, ContentId::new(101), true)
        .expect("add pinned tab");
    ws.split_group(root_group, SplitDirection::Right, ContentId::new(102))
        .expect("split right");

    let json = serde_json::to_string(&ws).expect("serialize workspace");
    let decoded: Workspace = serde_json::from_str(&json).expect("deserialize workspace");
    assert_eq!(ws, decoded);
}

#[test]
fn nway_split_normalization_flattens_same_orientation_proportionally() {
    let g1 = LayoutNode::TabGroup(TabGroupNode::new(
        NodeId(1),
        vec![TabSlot::page(SlotId(1), ContentId(1))],
    ));
    let g2 = LayoutNode::TabGroup(TabGroupNode::new(
        NodeId(2),
        vec![TabSlot::page(SlotId(2), ContentId(2))],
    ));
    let g3 = LayoutNode::TabGroup(TabGroupNode::new(
        NodeId(3),
        vec![TabSlot::page(SlotId(3), ContentId(3))],
    ));

    let inner_split = LayoutNode::Split(SplitNode {
        id: NodeId(10),
        orientation: SplitOrientation::Horizontal,
        children: vec![g2, g3],
        weights: vec![0.25, 0.75],
    });
    let outer_split = LayoutNode::Split(SplitNode {
        id: NodeId(11),
        orientation: SplitOrientation::Horizontal,
        children: vec![g1, inner_split],
        weights: vec![0.4, 0.6],
    });

    let policy = WorkspacePolicy::default();
    let normalized = normalize_tree(outer_split, &policy).expect("normalized tree");
    validate_tree(&normalized, &policy).expect("valid flattened tree");

    match normalized {
        LayoutNode::Split(split) => {
            assert_eq!(split.orientation, SplitOrientation::Horizontal);
            assert_eq!(split.children.len(), 3);
            assert_eq!(split.weights.len(), 3);
            assert!((split.weights[0] - 0.4).abs() < WEIGHT_SUM_EPSILON);
            assert!((split.weights[1] - 0.15).abs() < WEIGHT_SUM_EPSILON);
            assert!((split.weights[2] - 0.45).abs() < WEIGHT_SUM_EPSILON);
            let sum: f64 = split.weights.iter().sum();
            assert!((sum - 1.0).abs() < WEIGHT_SUM_EPSILON);
        }
        other => panic!("expected flattened Split, got {other:?}"),
    }
}

#[test]
fn normalize_prunes_empty_groups_and_collapses_single_child_split() {
    let empty_group = LayoutNode::TabGroup(TabGroupNode::new(NodeId(1), Vec::new()));
    let alive_group = LayoutNode::TabGroup(TabGroupNode::new(
        NodeId(2),
        vec![TabSlot::page(SlotId(2), ContentId(20))],
    ));
    let split = LayoutNode::Split(SplitNode {
        id: NodeId(3),
        orientation: SplitOrientation::Vertical,
        children: vec![empty_group, alive_group],
        weights: vec![0.3, 0.7],
    });

    let policy = WorkspacePolicy::default();
    let normalized = normalize_tree(split, &policy).expect("collapsed to single group");
    match normalized {
        LayoutNode::TabGroup(g) => assert_eq!(g.id, NodeId(2)),
        other => panic!("expected single TabGroup after collapse, got {other:?}"),
    }
}

#[test]
fn normalize_auto_unwraps_single_page_nested_unless_pinned_or_titled() {
    let policy = WorkspacePolicy::default();

    // 未固定且未命名、仅剩 1 个普通 Page 的嵌套工作台应自动拆包。
    let inner_single = LayoutNode::TabGroup(TabGroupNode::new(
        NodeId(20),
        vec![TabSlot::page(SlotId(20), ContentId(200))],
    ));
    let outer_unwrapped = LayoutNode::TabGroup(TabGroupNode {
        id: NodeId(1),
        slots: vec![TabSlot::nested(SlotId(10), inner_single, None)],
        active_slot: Some(SlotId(10)),
        color_groups: Vec::new(),
    });
    let norm = normalize_tree(outer_unwrapped, &policy).expect("normalized");
    match norm {
        LayoutNode::TabGroup(g) => {
            assert_eq!(g.slots.len(), 1);
            assert_eq!(g.slots[0].id, SlotId(20));
            assert_eq!(g.slots[0].kind, TabSlotKind::Page(ContentId(200)));
            assert_eq!(g.active_slot, Some(SlotId(20)));
        }
        other => panic!("expected TabGroup, got {other:?}"),
    }

    // 带自定义标题或已固定的嵌套工作台不得自动拆包。
    let inner_titled = LayoutNode::TabGroup(TabGroupNode::new(
        NodeId(21),
        vec![TabSlot::page(SlotId(21), ContentId(201))],
    ));
    let outer_titled = LayoutNode::TabGroup(TabGroupNode::new(
        NodeId(2),
        vec![TabSlot::nested(
            SlotId(11),
            inner_titled,
            Some("Project Desk".to_string()),
        )],
    ));
    let norm_titled = normalize_tree(outer_titled, &policy).expect("normalized titled");
    match norm_titled {
        LayoutNode::TabGroup(g) => {
            assert!(matches!(g.slots[0].kind, TabSlotKind::Nested(_)));
            assert_eq!(g.slots[0].custom_title.as_deref(), Some("Project Desk"));
        }
        other => panic!("expected TabGroup, got {other:?}"),
    }
}

#[test]
fn transaction_rollback_on_empty_root_or_duplicate_ids_has_zero_side_effects() {
    let mut ws = Workspace::new(WindowId(1), true, ContentId(10), WorkspacePolicy::default());
    let snapshot_before = ws.clone();

    // 1. 尝试清空根节点：事务必须返回 EmptyRoot 且零副作用回滚。
    {
        let mut tx = ws.begin_transaction();
        let gid = tx.draft_root().first_group_id().expect("group id");
        tx.draft_root_mut()
            .find_group_mut(gid)
            .expect("group")
            .slots
            .clear();
        let err = tx.commit().expect_err("empty root must fail");
        assert_eq!(err, WorkspaceError::EmptyRoot);
    }
    assert_eq!(ws, snapshot_before);

    // 2. 尝试注入重复 ContentId：事务必须返回 DuplicateContentId 且零副作用回滚。
    {
        let mut tx = ws.begin_transaction();
        let new_slot = tx.ids_mut().next_slot_id();
        let gid = tx.draft_root().first_group_id().expect("group id");
        tx.draft_root_mut()
            .find_group_mut(gid)
            .expect("group")
            .slots
            .push(TabSlot::page(new_slot, ContentId(10)));
        let err = tx.commit().expect_err("duplicate content id must fail");
        assert_eq!(err, WorkspaceError::DuplicateContentId(ContentId(10)));
    }
    assert_eq!(ws, snapshot_before);

    // 3. 尝试注入重复 SlotId：事务必须返回 DuplicateSlotId 且零副作用回滚。
    {
        let mut tx = ws.begin_transaction();
        let gid = tx.draft_root().first_group_id().expect("group id");
        let existing_slot = tx.draft_root().find_group(gid).expect("group").slots[0].id;
        tx.draft_root_mut()
            .find_group_mut(gid)
            .expect("group")
            .slots
            .push(TabSlot::page(existing_slot, ContentId(11)));
        let err = tx.commit().expect_err("duplicate slot id must fail");
        assert_eq!(err, WorkspaceError::DuplicateSlotId(existing_slot));
    }
    assert_eq!(ws, snapshot_before);
}

#[test]
fn validate_tree_rejects_malformed_weights_and_nesting_depth() {
    let policy = WorkspacePolicy::default();
    let g1 = LayoutNode::TabGroup(TabGroupNode::new(
        NodeId(1),
        vec![TabSlot::page(SlotId(1), ContentId(1))],
    ));
    let g2 = LayoutNode::TabGroup(TabGroupNode::new(
        NodeId(2),
        vec![TabSlot::page(SlotId(2), ContentId(2))],
    ));

    // 权重长度不匹配。
    let bad_len = LayoutNode::Split(SplitNode {
        id: NodeId(3),
        orientation: SplitOrientation::Horizontal,
        children: vec![g1.clone(), g2.clone()],
        weights: vec![1.0],
    });
    assert_eq!(
        validate_tree(&bad_len, &policy),
        Err(WorkspaceError::WeightsLengthMismatch {
            split_id: NodeId(3),
            children: 2,
            weights: 1,
        })
    );

    // 权重包含非正值。
    let bad_weight = LayoutNode::Split(SplitNode {
        id: NodeId(4),
        orientation: SplitOrientation::Horizontal,
        children: vec![g1.clone(), g2.clone()],
        weights: vec![0.0, 1.0],
    });
    assert_eq!(
        validate_tree(&bad_weight, &policy),
        Err(WorkspaceError::InvalidWeight {
            split_id: NodeId(4),
            index: 0,
            weight: 0.0,
        })
    );

    // 权重总和不等于 1.0。
    let bad_sum = LayoutNode::Split(SplitNode {
        id: NodeId(5),
        orientation: SplitOrientation::Horizontal,
        children: vec![g1.clone(), g2.clone()],
        weights: vec![0.3, 0.3],
    });
    assert!(matches!(
        validate_tree(&bad_sum, &policy),
        Err(WorkspaceError::InvalidWeightSum {
            split_id: NodeId(5),
            ..
        })
    ));

    // 单子节点 Split。
    let single_child = LayoutNode::Split(SplitNode {
        id: NodeId(6),
        orientation: SplitOrientation::Horizontal,
        children: vec![g1],
        weights: vec![1.0],
    });
    assert_eq!(
        validate_tree(&single_child, &policy),
        Err(WorkspaceError::InvalidSplitChildrenCount {
            split_id: NodeId(6),
            count: 1,
        })
    );
}

#[test]
fn focused_group_falls_back_to_nearest_sibling_when_closed() {
    let mut ws = Workspace::new(WindowId(1), true, ContentId(1), WorkspacePolicy::default());
    let g1 = ws.focused_group_id();
    let (g2, s2, _) = ws
        .split_group(g1, SplitDirection::Right, ContentId(2))
        .expect("split g2");
    let (g3, _s3, _) = ws
        .split_group(g2, SplitDirection::Right, ContentId(3))
        .expect("split g3");

    // 当前为三栏水平布局 [g1, g2, g3]；聚焦中间栏 g2 并关闭其唯一标签。
    ws.focus_group(g2).expect("focus g2");
    assert_eq!(ws.focused_group_id(), g2);

    let outcome = ws
        .close_tab(g2, s2, &mut AllowAllCloseHook, || ContentId(999))
        .expect("close g2");
    assert!(matches!(outcome, CloseTabOutcome::Closed { .. }));
    // 关闭 g2 后优先回落至紧邻的前兄弟 g1（而非远端或失效 ID）。
    assert_eq!(ws.focused_group_id(), g1);
    assert!(ws.root().find_group(g3).is_some());
}

#[test]
fn pane_zoom_is_pure_view_state_and_auto_exits_on_split_dock_or_close() {
    let mut ws = Workspace::new(WindowId(1), true, ContentId(1), WorkspacePolicy::default());
    let g1 = ws.focused_group_id();
    let (g2, s2, _) = ws
        .split_group(g1, SplitDirection::Right, ContentId(2))
        .expect("split g2");

    let tree_before_zoom = ws.root().clone();
    let undo_len_before = ws.undo_stack().undo_len();

    // 开启与切换 Zoom 不改动布局树也不写入拓扑撤销栈。
    assert_eq!(ws.toggle_zoom(Some(g1)).expect("zoom g1"), Some(g1));
    assert_eq!(ws.zoomed_group_id(), Some(g1));
    assert_eq!(ws.root(), &tree_before_zoom);
    assert_eq!(ws.undo_stack().undo_len(), undo_len_before);

    // 执行新分屏自动退出 Zoom。
    let (g3, _s3, _) = ws
        .split_group(g1, SplitDirection::Down, ContentId(3))
        .expect("split while zoomed");
    assert_eq!(ws.zoomed_group_id(), None);

    // 重新放大 g2，执行停靠时自动退出 Zoom。
    ws.toggle_zoom(Some(g2)).expect("zoom g2");
    assert_eq!(ws.zoomed_group_id(), Some(g2));
    ws.dock_tab_within_window(s2, g3, None)
        .expect("dock while zoomed");
    assert_eq!(ws.zoomed_group_id(), None);

    // 重新放大 g3 并关闭 g3 内全部标签导致该组坍缩，自动退出 Zoom。
    ws.toggle_zoom(Some(g3)).expect("zoom g3");
    let g3_slots: Vec<SlotId> = ws
        .root()
        .find_group(g3)
        .expect("g3")
        .slots
        .iter()
        .map(|s| s.id)
        .collect();
    for sid in g3_slots {
        ws.close_tab(g3, sid, &mut AllowAllCloseHook, || ContentId(999))
            .expect("close g3 slot");
    }
    assert_eq!(ws.zoomed_group_id(), None);
}

#[test]
fn pinned_tab_partition_isolation_and_batch_close_skips_pinned() {
    let mut ws = Workspace::new(WindowId(1), true, ContentId(1), WorkspacePolicy::default());
    let gid = ws.focused_group_id();
    let s_reg1 = ws.root().find_group(gid).expect("group").slots[0].id;
    let s_pin1 = ws.add_tab(gid, ContentId(2), true).expect("pin 1");
    let s_pin2 = ws.add_tab(gid, ContentId(3), true).expect("pin 2");
    let s_reg2 = ws.add_tab(gid, ContentId(4), false).expect("reg 2");
    let s_reg3 = ws.add_tab(gid, ContentId(5), false).expect("reg 3");

    // 固定区强制锁定最左侧：[s_pin1, s_pin2 | s_reg1, s_reg2, s_reg3]。
    let order: Vec<SlotId> = ws
        .root()
        .find_group(gid)
        .expect("group")
        .slots
        .iter()
        .map(|s| s.id)
        .collect();
    assert_eq!(order, vec![s_pin1, s_pin2, s_reg1, s_reg2, s_reg3]);

    // 禁止把普通标签重排到固定区前。
    assert_eq!(
        ws.reorder_tab(gid, s_reg2, 0),
        Err(WorkspaceError::PinnedPartitionViolation {
            slot_id: s_reg2,
            target_index: 0,
        })
    );
    // 禁止把固定标签重排到普通区。
    assert_eq!(
        ws.reorder_tab(gid, s_pin1, 2),
        Err(WorkspaceError::PinnedPartitionViolation {
            slot_id: s_pin1,
            target_index: 2,
        })
    );
    // 同分区内重排允许。
    ws.reorder_tab(gid, s_pin2, 0).expect("reorder pinned");
    ws.reorder_tab(gid, s_reg3, 2).expect("reorder regular");

    // 批量关闭其他标签（以 s_reg2 为锚点）：严格跳过 s_pin2 和 s_pin1，仅关闭 s_reg3 和 s_reg1。
    let events = ws
        .batch_close_tabs(gid, s_reg2, BatchCloseScope::Others, &mut AllowAllCloseHook)
        .expect("batch close others");
    assert_eq!(events.len(), 2);

    let remaining: Vec<SlotId> = ws
        .root()
        .find_group(gid)
        .expect("group")
        .slots
        .iter()
        .map(|s| s.id)
        .collect();
    assert_eq!(remaining, vec![s_pin2, s_pin1, s_reg2]);
}

#[test]
fn last_tab_policy_main_prevent_secondary_close_and_replace_default() {
    // 1. 默认主窗：PreventClose。
    let mut main_ws = Workspace::new(WindowId(1), true, ContentId(1), WorkspacePolicy::default());
    let mg = main_ws.focused_group_id();
    let ms = main_ws.root().find_group(mg).expect("mg").slots[0].id;
    let outcome = main_ws
        .close_tab(mg, ms, &mut AllowAllCloseHook, || ContentId(99))
        .expect("main close");
    assert_eq!(outcome, CloseTabOutcome::PreventedLastTab { slot_id: ms });
    assert_eq!(main_ws.root().top_level_slot_count(), 1);

    // 2. 默认副窗：CloseWindow。
    let mut sec_ws = Workspace::new(WindowId(2), false, ContentId(2), WorkspacePolicy::default());
    let sg = sec_ws.focused_group_id();
    let ss = sec_ws.root().find_group(sg).expect("sg").slots[0].id;
    let outcome = sec_ws
        .close_tab(sg, ss, &mut AllowAllCloseHook, || ContentId(99))
        .expect("secondary close");
    assert!(matches!(
        outcome,
        CloseTabOutcome::CloseWindowRequested {
            closed_slot_id,
            ..
        } if closed_slot_id == ss
    ));

    // 3. ReplaceWithDefault 策略。
    let replace_policy = WorkspacePolicy {
        main_window_last_tab_policy: LastTabPolicy::ReplaceWithDefault,
        ..WorkspacePolicy::default()
    };
    let mut rep_ws = Workspace::new(WindowId(3), true, ContentId(10), replace_policy);
    let rg = rep_ws.focused_group_id();
    let rs = rep_ws.root().find_group(rg).expect("rg").slots[0].id;
    let outcome = rep_ws
        .close_tab(rg, rs, &mut AllowAllCloseHook, || ContentId(777))
        .expect("replace close");
    match outcome {
        CloseTabOutcome::ReplacedWithDefault {
            closed_slot_id,
            replacement_slot_id,
            events,
        } => {
            assert_eq!(closed_slot_id, rs);
            assert_ne!(replacement_slot_id, rs);
            assert_eq!(
                events,
                vec![WorkspaceLifecycleEvent::Closed {
                    slot_id: rs,
                    content_ids: vec![ContentId(10)],
                    from_group: rg,
                    tab_index: 0,
                    closed_slot: Some(TabSlot::page(rs, ContentId(10))),
                }]
            );
            assert_eq!(rep_ws.root().collect_content_ids(), vec![ContentId(777)]);
        }
        other => panic!("expected ReplacedWithDefault, got {other:?}"),
    }
}

#[test]
fn close_activation_order_previous_and_next_sibling() {
    // 默认 PreviousSibling：关闭 index 2 激活 index 1；关闭 index 0 激活新 index 0。
    let mut ws = Workspace::new(WindowId(1), true, ContentId(1), WorkspacePolicy::default());
    let gid = ws.focused_group_id();
    let s0 = ws.root().find_group(gid).expect("g").slots[0].id;
    let s1 = ws.add_tab(gid, ContentId(2), false).expect("s1");
    let s2 = ws.add_tab(gid, ContentId(3), false).expect("s2");
    let s3 = ws.add_tab(gid, ContentId(4), false).expect("s3");

    ws.activate_tab(gid, s2).expect("activate s2");
    ws.close_tab(gid, s2, &mut AllowAllCloseHook, || ContentId(99))
        .expect("close s2");
    assert_eq!(ws.root().find_group(gid).expect("g").active_slot, Some(s1));

    // 关闭第 0 项 s0 时激活新的第 0 项 s1。
    ws.activate_tab(gid, s0).expect("activate s0");
    ws.close_tab(gid, s0, &mut AllowAllCloseHook, || ContentId(99))
        .expect("close s0");
    assert_eq!(ws.root().find_group(gid).expect("g").active_slot, Some(s1));

    // 切换为 NextSibling：关闭第 0 项 s1 激活后继 s3。
    ws.policy_mut().close_activation_order = CloseActivationOrder::NextSibling;
    ws.close_tab(gid, s1, &mut AllowAllCloseHook, || ContentId(99))
        .expect("close s1");
    assert_eq!(ws.root().find_group(gid).expect("g").active_slot, Some(s3));
}

#[test]
fn clone_tab_page_singleton_fallback_and_nested_filtering() {
    let mut ws = Workspace::new(WindowId(1), true, ContentId(1), WorkspacePolicy::default());
    let g1 = ws.focused_group_id();
    let s_normal = ws.root().find_group(g1).expect("g1").slots[0].id;
    let s_singleton = ws.add_tab(g1, ContentId(50), false).expect("singleton");
    let (g2, _s2, _) = ws
        .split_group(g1, SplitDirection::Right, ContentId(2))
        .expect("split g2");

    let mut provider = MockCloneProvider::new([ContentId(50), ContentId(60)], 1000);

    // 1. 普通 Page 克隆：生成新 ContentId 与新 SlotId。
    let (outcome, _) = ws
        .clone_tab(g1, s_normal, None, &mut provider)
        .expect("clone normal page");
    assert!(matches!(
        outcome,
        CloneOutcome::Cloned {
            ref new_content_ids,
            ..
        } if new_content_ids == &vec![ContentId(1000)]
    ));

    // 2. 全局单例在同组克隆：禁止复制，退化返回 FallbackToMoveSingleton。
    let (outcome, events) = ws
        .clone_tab(g1, s_singleton, None, &mut provider)
        .expect("singleton same group");
    assert_eq!(
        outcome,
        CloneOutcome::FallbackToMoveSingleton {
            slot_id: s_singleton,
            content_id: ContentId(50),
        }
    );
    assert!(events.is_empty());

    // 3. 全局单例跨组克隆：退化为移动至目标组并产出 MovedWithinWindow。
    let (outcome, events) = ws
        .clone_tab(g1, s_singleton, Some(g2), &mut provider)
        .expect("singleton cross group");
    assert_eq!(
        outcome,
        CloneOutcome::FallbackToMoveSingleton {
            slot_id: s_singleton,
            content_id: ContentId(50),
        }
    );
    assert_eq!(
        events,
        vec![WorkspaceLifecycleEvent::MovedWithinWindow {
            slot_id: s_singleton,
            content_ids: vec![ContentId(50)],
            from_group: g1,
            to_group: g2,
        }]
    );

    // 4. Nested 混合普通页 + 单例页：递归克隆并自动过滤内部单例。
    let mixed_nested = LayoutNode::TabGroup(TabGroupNode::new(
        NodeId(500),
        vec![
            TabSlot::page(SlotId(501), ContentId(60)), // 单例，应被过滤
            TabSlot::page(SlotId(502), ContentId(61)), // 普通页，应被克隆
            TabSlot::page(SlotId(503), ContentId(62)), // 普通页，应被克隆
        ],
    ));
    let s_nested_mixed = ws
        .add_nested_tab(g1, mixed_nested, Some("Mixed Desk".to_string()))
        .expect("add mixed nested");
    let (outcome, _) = ws
        .clone_tab(g1, s_nested_mixed, None, &mut provider)
        .expect("clone mixed nested");
    match outcome {
        CloneOutcome::Cloned {
            new_content_ids, ..
        } => {
            assert_eq!(new_content_ids, vec![ContentId(1001), ContentId(1002)]);
        }
        other => panic!("expected Cloned, got {other:?}"),
    }

    // 5. Nested 内部全为单例：拒绝克隆且零副作用。
    let only_singleton_nested = LayoutNode::TabGroup(TabGroupNode::new(
        NodeId(600),
        vec![TabSlot::page(SlotId(601), ContentId(70))],
    ));
    provider.singletons.insert(ContentId(70));
    let s_nested_all_single = ws
        .add_nested_tab(
            g1,
            only_singleton_nested,
            Some("Singleton Only".to_string()),
        )
        .expect("add singleton-only nested");
    let before = ws.clone();
    let (outcome, events) = ws
        .clone_tab(g1, s_nested_all_single, None, &mut provider)
        .expect("clone all-singleton nested");
    assert_eq!(
        outcome,
        CloneOutcome::RejectedAllSingletons {
            slot_id: s_nested_all_single,
        }
    );
    assert!(events.is_empty());
    assert_eq!(ws, before);
}

#[test]
fn lifecycle_events_cover_move_transfer_close_and_pruned_orphans() {
    let mut win_a = Workspace::new(WindowId(1), true, ContentId(1), WorkspacePolicy::default());
    let ga1 = win_a.focused_group_id();
    let s_move = win_a.add_tab(ga1, ContentId(2), false).expect("s_move");
    let (ga2, _sa2, _) = win_a
        .split_group(ga1, SplitDirection::Right, ContentId(3))
        .expect("split ga2");

    // 1. MovedWithinWindow
    let move_events = win_a
        .dock_tab_within_window(s_move, ga2, None)
        .expect("move within window");
    assert_eq!(
        move_events,
        vec![WorkspaceLifecycleEvent::MovedWithinWindow {
            slot_id: s_move,
            content_ids: vec![ContentId(2)],
            from_group: ga1,
            to_group: ga2,
        }]
    );

    // 2. DetachedForTransfer -> AttachedFromTransfer
    let (detached_slot, detach_events, empty) = win_a
        .detach_tab_for_transfer(s_move)
        .expect("detach for transfer");
    assert!(!empty);
    assert_eq!(
        detach_events,
        vec![WorkspaceLifecycleEvent::DetachedForTransfer {
            slot_id: s_move,
            content_ids: vec![ContentId(2)],
            from_window: WindowId(1),
            from_group: ga2,
        }]
    );

    let mut win_b = Workspace::new(
        WindowId(2),
        false,
        ContentId(20),
        WorkspacePolicy::default(),
    );
    let gb1 = win_b.focused_group_id();
    let attach_events = win_b
        .attach_tab_from_transfer(detached_slot, gb1, None)
        .expect("attach from transfer");
    assert_eq!(
        attach_events,
        vec![WorkspaceLifecycleEvent::AttachedFromTransfer {
            slot_id: s_move,
            content_ids: vec![ContentId(2)],
            to_window: WindowId(2),
            to_group: gb1,
        }]
    );

    // 3. PrunedOrphans：通过自定义事务直接丢弃槽位而未声明 Closed 时自动检测孤儿。
    let mut tx = win_b.begin_transaction();
    tx.draft_root_mut()
        .find_group_mut(gb1)
        .expect("gb1")
        .slots
        .retain(|s| s.id != s_move);
    let commit = tx.commit().expect("commit orphan prune");
    assert_eq!(
        commit.events,
        vec![WorkspaceLifecycleEvent::PrunedOrphans {
            content_ids: vec![ContentId(2)],
        }]
    );
}

#[test]
fn before_close_hook_cancels_single_and_selective_batch_close() {
    let mut ws = Workspace::new(WindowId(1), true, ContentId(1), WorkspacePolicy::default());
    let gid = ws.focused_group_id();
    let s1 = ws.root().find_group(gid).expect("g").slots[0].id;
    let s2 = ws.add_tab(gid, ContentId(2), false).expect("s2");
    let s3 = ws.add_tab(gid, ContentId(3), false).expect("s3");

    // 拦截 s2 的单标签关闭。
    let mut cancel_s2 = |ctx: &BeforeCloseContext| {
        if ctx.slot_id == s2 {
            assert_eq!(ctx.reason, CloseReason::SingleTab);
            CloseDecision::Cancel
        } else {
            CloseDecision::Allow
        }
    };
    let outcome = ws
        .close_tab(gid, s2, &mut cancel_s2, || ContentId(99))
        .expect("cancelled close");
    assert_eq!(outcome, CloseTabOutcome::Cancelled { slot_id: s2 });
    assert_eq!(ws.root().find_group(gid).expect("g").slots.len(), 3);

    // 批量关闭 s1 右侧时，钩子仅拦截 s2、放行 s3。
    let mut protect_s2 = |ctx: &BeforeCloseContext| {
        if ctx.slot_id == s2 {
            CloseDecision::Cancel
        } else {
            CloseDecision::Allow
        }
    };
    let events = ws
        .batch_close_tabs(gid, s1, BatchCloseScope::ToRight, &mut protect_s2)
        .expect("selective batch close");
    assert_eq!(
        events,
        vec![WorkspaceLifecycleEvent::Closed {
            slot_id: s3,
            content_ids: vec![ContentId(3)],
            from_group: gid,
            tab_index: 2,
            closed_slot: Some(TabSlot::page(s3, ContentId(3))),
        }]
    );
    let remaining: Vec<SlotId> = ws
        .root()
        .find_group(gid)
        .expect("g")
        .slots
        .iter()
        .map(|s| s.id)
        .collect();
    assert_eq!(remaining, vec![s1, s2]);
}

#[test]
fn topology_undo_stack_records_only_topology_and_ignores_view_preview_and_transfer() {
    let mut ws = Workspace::new(WindowId(1), true, ContentId(1), WorkspacePolicy::default());
    let g1 = ws.focused_group_id();
    let s1 = ws.root().find_group(g1).expect("g1").slots[0].id;
    let s2 = ws.add_tab(g1, ContentId(2), false).expect("s2");
    assert_eq!(ws.undo_stack().undo_len(), 0);

    // 1. 分屏记录 1 条拓扑撤销。
    let (g2, s3, _) = ws
        .split_group(g1, SplitDirection::Right, ContentId(3))
        .expect("split");
    assert_eq!(ws.undo_stack().undo_len(), 1);

    // 2. 切换激活标签、切换聚焦窗格、方向聚焦、Zoom 切换均不写入撤销栈。
    ws.activate_tab(g1, s1).expect("activate s1");
    ws.activate_tab(g1, s2).expect("activate s2");
    ws.focus_group(g2).expect("focus g2");
    let _ = ws.focus_direction(SplitDirection::Left);
    ws.toggle_zoom(Some(g1)).expect("zoom");
    ws.exit_zoom();
    assert_eq!(ws.undo_stack().undo_len(), 1);

    // 3. 拖动预览偏移不写入撤销栈；松手提交权重才写入 1 条。
    let split_id = ws.root().id();
    let preview = ws
        .preview_split_weights(split_id, 0, 0.15)
        .expect("preview weights");
    assert!((preview[0] - 0.65).abs() < WEIGHT_SUM_EPSILON);
    assert_eq!(ws.undo_stack().undo_len(), 1);

    ws.commit_split_weights(split_id, 0, 0.15)
        .expect("commit weights");
    assert_eq!(ws.undo_stack().undo_len(), 2);

    // 4. 跨窗摘离/挂载明确不写入撤销栈，避免跨窗反向拉回。
    let (detached, _, _) = ws.detach_tab_for_transfer(s2).expect("detach");
    assert_eq!(ws.undo_stack().undo_len(), 2);
    ws.attach_tab_from_transfer(detached, g1, None)
        .expect("attach");
    assert_eq!(ws.undo_stack().undo_len(), 2);

    // 5. 连续撤销权重提交与分屏，再重做恢复。
    ws.undo_topology().expect("undo resize");
    if let LayoutNode::Split(split) = ws.root() {
        assert!((split.weights[0] - 0.5).abs() < WEIGHT_SUM_EPSILON);
    } else {
        panic!("expected Split after undoing resize");
    }
    ws.undo_topology().expect("undo split");
    assert!(matches!(ws.root(), LayoutNode::TabGroup(_)));
    assert_eq!(ws.undo_topology(), Err(WorkspaceError::NothingToUndo));

    ws.redo_topology().expect("redo split");
    assert!(ws.root().find_slot_group(s3).is_some());
}

#[test]
fn split_weight_adjustment_only_affects_adjacent_pair_and_clamps_ratio() {
    let mut ws = Workspace::new(WindowId(1), true, ContentId(1), WorkspacePolicy::default());
    let g1 = ws.focused_group_id();
    let (g2, _, _) = ws
        .split_group(g1, SplitDirection::Right, ContentId(2))
        .expect("split 2");
    let (_g3, _, _) = ws
        .split_group(g2, SplitDirection::Right, ContentId(3))
        .expect("split 3");

    // 初始展平三栏权重为 [0.5, 0.25, 0.25]。
    let split_id = ws.root().id();
    // 极大正向偏移拖动第 0 根分隔条：第 2 栏 0.25 保持不动，前两栏总和 0.75 按 max_split_ratio(0.80) 钳制为 [0.60, 0.15]。
    ws.commit_split_weights(split_id, 0, 10.0)
        .expect("commit clamped weights");

    match ws.root() {
        LayoutNode::Split(split) => {
            assert_eq!(split.weights.len(), 3);
            assert!((split.weights[0] - 0.60).abs() < WEIGHT_SUM_EPSILON);
            assert!((split.weights[1] - 0.15).abs() < WEIGHT_SUM_EPSILON);
            assert!((split.weights[2] - 0.25).abs() < WEIGHT_SUM_EPSILON);
        }
        other => panic!("expected 3-way Split, got {other:?}"),
    }
}

#[test]
fn directional_focus_and_move_active_tab_to_adjacent() {
    let mut ws = Workspace::new(WindowId(1), true, ContentId(1), WorkspacePolicy::default());
    let g1 = ws.focused_group_id();
    let s1_extra = ws.add_tab(g1, ContentId(10), false).expect("add extra");
    let (g2, _, _) = ws
        .split_group(g1, SplitDirection::Right, ContentId(2))
        .expect("split right");

    // 从 g2 向左切换焦点回到 g1。
    assert_eq!(ws.focused_group_id(), g2);
    assert_eq!(ws.focus_direction(SplitDirection::Left), Some(g1));
    assert_eq!(ws.focused_group_id(), g1);

    // 将 g1 当前激活标签 s1_extra 向右移至相邻窗格 g2。
    ws.activate_tab(g1, s1_extra).expect("activate s1_extra");
    let events = ws
        .move_active_tab_to_adjacent(SplitDirection::Right)
        .expect("move right");
    assert_eq!(
        events,
        vec![WorkspaceLifecycleEvent::MovedWithinWindow {
            slot_id: s1_extra,
            content_ids: vec![ContentId(10)],
            from_group: g1,
            to_group: g2,
        }]
    );
    assert_eq!(ws.focused_group_id(), g2);
}

#[test]
fn esc_cancel_step_four_tier_priority_chain() {
    // 全部激活：优先 CancelActiveDrag。
    assert_eq!(
        EscCancelStep::resolve(&EscCancelContext {
            has_active_drag: true,
            has_open_popup: true,
            has_window_overlay: true,
            has_pane_zoom: true,
        }),
        Some(EscCancelStep::CancelActiveDrag)
    );
    // 无拖拽：优先 CloseTopPopup。
    assert_eq!(
        EscCancelStep::resolve(&EscCancelContext {
            has_active_drag: false,
            has_open_popup: true,
            has_window_overlay: true,
            has_pane_zoom: true,
        }),
        Some(EscCancelStep::CloseTopPopup)
    );
    // 无拖拽与弹窗：优先 DismissWindowOverlay。
    assert_eq!(
        EscCancelStep::resolve(&EscCancelContext {
            has_active_drag: false,
            has_open_popup: false,
            has_window_overlay: true,
            has_pane_zoom: true,
        }),
        Some(EscCancelStep::DismissWindowOverlay)
    );
    // 仅剩 Pane Zoom：ExitPaneZoom。
    assert_eq!(
        EscCancelStep::resolve(&EscCancelContext {
            has_active_drag: false,
            has_open_popup: false,
            has_window_overlay: false,
            has_pane_zoom: true,
        }),
        Some(EscCancelStep::ExitPaneZoom)
    );
    // 全部关闭：返回 None。
    assert_eq!(EscCancelStep::resolve(&EscCancelContext::default()), None);

    // 验证命令枚举可正常构造与序列化。
    let cmd = WorkspaceCommand::ToggleZoom(None);
    let encoded = serde_json::to_string(&cmd).expect("serialize command");
    let decoded: WorkspaceCommand = serde_json::from_str(&encoded).expect("deserialize command");
    assert_eq!(cmd, decoded);
}

#[test]
fn default_workspace_and_drag_policies_match_exact_thresholds() {
    let policy = WorkspacePolicy::default();
    assert!((policy.min_split_ratio - 0.20).abs() < f64::EPSILON);
    assert!((policy.max_split_ratio - 0.80).abs() < f64::EPSILON);
    assert!((policy.min_pane_extent - 180.0).abs() < f64::EPSILON);
    assert_eq!(policy.max_nesting_depth, 3);
    assert!(policy.auto_unwrap_single_nested);
    assert!(policy.shell_fusion);
    assert!(policy.allow_nested_workbench);
    assert!(policy.allow_chrome_collapse);
    assert_eq!(policy.closed_history_limit, 50);
    assert_eq!(
        policy.main_window_last_tab_policy,
        LastTabPolicy::PreventClose
    );
    assert_eq!(
        policy.secondary_window_last_tab_policy,
        LastTabPolicy::CloseWindow
    );
    assert_eq!(
        policy.close_activation_order,
        CloseActivationOrder::PreviousSibling
    );

    let drag = DragPolicy::default();
    assert_eq!(policy.drag, drag);
    assert!((drag.drag_start_threshold - 5.0).abs() < f64::EPSILON);
    assert!((drag.tab_tear_out_threshold - 36.0).abs() < f64::EPSILON);
    assert_eq!(drag.file_hover_activate_tab_ms, 500);
    assert!((drag.level_reset_distance_dp - 72.0).abs() < f64::EPSILON);
}

#[test]
fn nested_workbench_cyclic_nesting_and_max_depth_rejected() {
    let mut ws = Workspace::new(WindowId(1), true, ContentId(1), WorkspacePolicy::default());
    let g_root = ws.focused_group_id();

    let inner_group_id = NodeId(50);
    let inner_tree = LayoutNode::TabGroup(TabGroupNode::new(
        inner_group_id,
        vec![
            TabSlot::page(SlotId(50), ContentId(50)),
            TabSlot::page(SlotId(51), ContentId(51)),
        ],
    ));
    let nested_slot = ws
        .add_nested_tab(g_root, inner_tree, Some("Desk L1".to_string()))
        .expect("add L1 nested");

    // 1. 禁止把嵌套槽位停靠到其自身子树内部（防循环自嵌套）。
    assert_eq!(
        ws.dock_tab_within_window(nested_slot, inner_group_id, None),
        Err(WorkspaceError::CyclicNesting {
            slot_id: nested_slot,
        })
    );

    // 2. 超出默认 max_nesting_depth = 3 时拒绝创建。
    let l4 = LayoutNode::TabGroup(TabGroupNode::new(
        NodeId(400),
        vec![
            TabSlot::page(SlotId(401), ContentId(401)),
            TabSlot::page(SlotId(402), ContentId(402)),
        ],
    ));
    let l3 = LayoutNode::TabGroup(TabGroupNode::new(
        NodeId(300),
        vec![TabSlot::nested(SlotId(301), l4, Some("L4".to_string()))],
    ));
    let l2 = LayoutNode::TabGroup(TabGroupNode::new(
        NodeId(200),
        vec![TabSlot::nested(SlotId(201), l3, Some("L3".to_string()))],
    ));
    assert_eq!(
        ws.add_nested_tab(inner_group_id, l2, Some("L2".to_string())),
        Err(WorkspaceError::MaxNestingDepthExceeded {
            max_depth: 3,
            attempted_depth: 4,
        })
    );
}

#[test]
fn recursive_leaf_count_and_last_tab_policy_inside_sole_nested_workbench() {
    let inner_group_id = NodeId(20);
    let inner_s1 = SlotId(21);
    let inner_s2 = SlotId(22);
    let inner = LayoutNode::TabGroup(TabGroupNode::new(
        inner_group_id,
        vec![
            TabSlot::page(inner_s1, ContentId(201)),
            TabSlot::page(inner_s2, ContentId(202)),
        ],
    ));
    let root = LayoutNode::TabGroup(TabGroupNode::new(
        NodeId(1),
        vec![TabSlot::nested(
            SlotId(10),
            inner,
            Some("Named Desk".to_string()),
        )],
    ));
    let policy = WorkspacePolicy {
        main_window_last_tab_policy: LastTabPolicy::PreventClose,
        ..WorkspacePolicy::default()
    };
    let mut ws = Workspace::from_tree(WindowId(1), true, root, policy).expect("ws");
    assert_eq!(ws.root().top_level_slot_count(), 1);
    assert_eq!(ws.total_leaf_tab_count(), 2);

    // 顶层仅 1 个嵌套工作台但内部有 2 个叶子 Tab：关闭第 1 个内部 Tab 应正常成功，不触发 LastTabPolicy。
    let first_close = ws
        .close_tab(inner_group_id, inner_s1, &mut AllowAllCloseHook, || {
            ContentId(999)
        })
        .expect("close first inner tab");
    assert!(matches!(first_close, CloseTabOutcome::Closed { .. }));
    assert_eq!(ws.total_leaf_tab_count(), 1);

    // 关闭全窗最后 1 个叶子 Tab 时触发 LastTabPolicy::PreventClose。
    let last_close = ws
        .close_tab(inner_group_id, inner_s2, &mut AllowAllCloseHook, || {
            ContentId(999)
        })
        .expect("prevent last leaf close");
    assert_eq!(
        last_close,
        CloseTabOutcome::PreventedLastTab { slot_id: inner_s2 }
    );
}

#[test]
fn tab_slot_is_all_singletons_and_from_detached_slot_unwraps_nested_and_unpins_page() {
    let singleton_page = TabSlot::pinned_page(SlotId(1), ContentId(100));
    assert!(singleton_page.is_all_singletons(|cid| cid == ContentId(100)));
    assert!(!singleton_page.is_all_singletons(|cid| cid == ContentId(200)));

    let nested_mixed = TabSlot::nested(
        SlotId(2),
        LayoutNode::TabGroup(TabGroupNode::new(
            NodeId(50),
            vec![
                TabSlot::page(SlotId(51), ContentId(100)),
                TabSlot::page(SlotId(52), ContentId(101)),
            ],
        )),
        Some("Desk".to_string()),
    );
    assert!(!nested_mixed.is_all_singletons(|cid| cid == ContentId(100)));
    assert!(nested_mixed.is_all_singletons(|cid| cid == ContentId(100) || cid == ContentId(101)));

    // from_detached_slot(Page): 自动清除 pinned 并构建单组单页副窗。
    let ws_page =
        Workspace::from_detached_slot(WindowId(10), singleton_page, WorkspacePolicy::default())
            .expect("detached page workspace");
    assert!(!ws_page.is_main_window());
    let g_page = ws_page
        .root()
        .find_group(ws_page.focused_group_id())
        .expect("page group");
    assert_eq!(g_page.slots.len(), 1);
    assert!(!g_page.slots[0].pinned);

    // from_detached_slot(Nested): 自动拆去外层嵌套壳，直接以 body 作为新副窗根。
    let ws_nested =
        Workspace::from_detached_slot(WindowId(11), nested_mixed, WorkspacePolicy::default())
            .expect("detached nested workspace");
    assert!(!ws_nested.is_main_window());
    assert_eq!(ws_nested.root().max_nesting_depth(), 0);
    assert_eq!(ws_nested.total_leaf_tab_count(), 2);
}

#[test]
fn pinned_tab_auto_unpins_with_event_on_cross_group_split_and_transfer() {
    let mut win_a = Workspace::new(WindowId(1), true, ContentId(1), WorkspacePolicy::default());
    let g1 = win_a.focused_group_id();
    let pinned_s1 = win_a.add_tab(g1, ContentId(2), true).expect("pin s1");
    let pinned_s2 = win_a.add_tab(g1, ContentId(3), true).expect("pin s2");
    let (g2, _, _) = win_a
        .split_group(g1, SplitDirection::Right, ContentId(4))
        .expect("split g2");

    // 1. 跨组移动固定标签 -> 自动解固并发出 UnpinnedByDrag。
    let move_events = win_a
        .dock_tab_within_window(pinned_s1, g2, None)
        .expect("cross group move");
    assert!(
        move_events
            .iter()
            .any(WorkspaceLifecycleEvent::is_unpinned_by_drag)
    );
    assert!(
        !win_a
            .root()
            .find_group(g2)
            .and_then(|g| g.find_slot(pinned_s1))
            .expect("moved slot")
            .pinned
    );

    // 2. 分屏停靠固定标签 -> 自动解固并发出 UnpinnedByDrag。
    let (g3, split_events) = win_a
        .dock_tab_as_split(pinned_s2, g2, SplitDirection::Down)
        .expect("split pinned");
    assert!(
        split_events
            .iter()
            .any(WorkspaceLifecycleEvent::is_unpinned_by_drag)
    );
    assert!(
        !win_a
            .root()
            .find_group(g3)
            .and_then(|g| g.find_slot(pinned_s2))
            .expect("split slot")
            .pinned
    );

    // 3. 跨窗挂载固定标签 -> 自动解固并发出 UnpinnedByDrag。
    let mut win_b = Workspace::new(
        WindowId(2),
        false,
        ContentId(10),
        WorkspacePolicy::default(),
    );
    let gb = win_b.focused_group_id();
    let attach_events = win_b
        .attach_tab_from_transfer(TabSlot::pinned_page(SlotId(99), ContentId(99)), gb, None)
        .expect("attach pinned");
    assert!(
        attach_events
            .iter()
            .any(WorkspaceLifecycleEvent::is_unpinned_by_drag)
    );
    assert!(
        !win_b
            .root()
            .find_group(gb)
            .and_then(|g| g.find_slot(SlotId(99)))
            .expect("attached slot")
            .pinned
    );
}

#[test]
fn color_group_create_compact_collapse_active_and_ungroup() {
    let mut ws = Workspace::new(WindowId(1), true, ContentId(1), WorkspacePolicy::default());
    let gid = ws.focused_group_id();
    let s1 = ws.root().find_group(gid).unwrap().slots[0].id;
    let s2 = ws.add_tab(gid, ContentId(2), false).unwrap();
    let s3 = ws.add_tab(gid, ContentId(3), false).unwrap();

    // 选择非相邻的 s1 与 s3 建组，归一化后应自动收拢为连续块 [s1, s3, s2]。
    let cg_id = ws
        .create_color_group(gid, &[s1, s3], "Research", TabGroupColor::Teal)
        .unwrap();
    let group = ws.root().find_group(gid).unwrap();
    let ids: Vec<SlotId> = group.slots.iter().map(|s| s.id).collect();
    assert_eq!(ids, vec![s1, s3, s2]);
    assert_eq!(group.color_groups.len(), 1);
    assert_eq!(group.color_groups[0].title, "Research");
    assert_eq!(group.color_groups[0].color, TabGroupColor::Teal);
    assert!(!group.color_groups[0].collapsed);

    // 激活 s3（组内标签）并折叠色彩组，允许折叠且不强行切走当前激活页。
    ws.activate_tab(gid, s3).unwrap();
    let collapsed = ws.toggle_color_group_collapsed(gid, cg_id).unwrap();
    assert!(collapsed);
    let group = ws.root().find_group(gid).unwrap();
    assert_eq!(group.active_slot, Some(s3));
    assert!(group.find_color_group(cg_id).unwrap().collapsed);

    // 重命名、改色与解散分组（保留全部标签）。
    ws.rename_color_group(gid, cg_id, "Docs").unwrap();
    ws.recolor_color_group(gid, cg_id, TabGroupColor::Purple)
        .unwrap();
    let group = ws.root().find_group(gid).unwrap();
    assert_eq!(group.find_color_group(cg_id).unwrap().title, "Docs");
    assert_eq!(
        group.find_color_group(cg_id).unwrap().color,
        TabGroupColor::Purple
    );

    ws.ungroup_color_group(gid, cg_id).unwrap();
    let group = ws.root().find_group(gid).unwrap();
    assert!(group.color_groups.is_empty());
    assert_eq!(group.slots.len(), 3);
    assert!(group.slots.iter().all(|s| s.color_group_id.is_none()));
}

#[test]
fn color_group_rejects_pinned_slot_and_prunes_when_last_member_removed() {
    let mut ws = Workspace::new(WindowId(1), true, ContentId(1), WorkspacePolicy::default());
    let gid = ws.focused_group_id();
    let s1 = ws.root().find_group(gid).unwrap().slots[0].id;
    let s2 = ws.add_tab(gid, ContentId(2), false).unwrap();
    ws.set_tab_pinned(gid, s1, true).unwrap();

    // 固定标签不允许加入色彩组。
    let err = ws
        .create_color_group(gid, &[s1], "PinnedGroup", TabGroupColor::Blue)
        .unwrap_err();
    assert!(matches!(err, WorkspaceError::PinnedSlotInColorGroup { .. }));

    // 为非固定标签建组，固定该标签后应自动脱组并清理空色彩组。
    let cg_id = ws
        .create_color_group(gid, &[s2], "Work", TabGroupColor::Orange)
        .unwrap();
    assert_eq!(ws.root().find_group(gid).unwrap().color_groups.len(), 1);
    ws.set_tab_pinned(gid, s2, true).unwrap();
    let group = ws.root().find_group(gid).unwrap();
    assert!(group.color_groups.is_empty());
    assert!(group.find_color_group(cg_id).is_none());
}

#[test]
fn color_group_validate_catches_non_contiguous_and_palette_adapts_theme() {
    let policy = WorkspacePolicy::default();
    let cg_id = ColorGroupId::new(1);
    let mut s1 = TabSlot::page(SlotId(1), ContentId(1));
    s1.color_group_id = Some(cg_id);
    let s2 = TabSlot::page(SlotId(2), ContentId(2));
    let mut s3 = TabSlot::page(SlotId(3), ContentId(3));
    s3.color_group_id = Some(cg_id);

    let broken = LayoutNode::TabGroup(TabGroupNode {
        id: NodeId(1),
        slots: vec![s1, s2, s3],
        active_slot: Some(SlotId(1)),
        color_groups: vec![TabColorGroup::new(cg_id, "Split", TabGroupColor::Red)],
    });
    let err = validate_tree(&broken, &policy).unwrap_err();
    assert_eq!(
        err,
        WorkspaceError::NonContiguousColorGroup {
            group_id: NodeId(1),
            color_group_id: cg_id,
        }
    );

    // 语义色盘在深浅色主题下均返回不透明颜色，且 Custom 原样透传。
    for preset in TabGroupColor::presets() {
        assert_eq!(preset.rgba(false)[3], 0xFF);
        assert_eq!(preset.rgba(true)[3], 0xFF);
    }
    let custom = TabGroupColor::Custom([10, 20, 30, 255]);
    assert_eq!(custom.rgba(false), [10, 20, 30, 255]);
    assert_eq!(custom.rgba(true), [10, 20, 30, 255]);
}

#[test]
fn move_tab_to_nested_workbench_wraps_slot_and_respects_policy() {
    let mut ws = Workspace::new(
        WindowId::new(1),
        true,
        ContentId::new(100),
        WorkspacePolicy::default(),
    );
    let gid = ws.focused_group_id();
    let s1 = ws.root().find_group(gid).unwrap().slots[0].id;
    let s2 = ws.add_tab(gid, ContentId::new(200), false).unwrap();

    let nested_slot = ws
        .move_tab_to_nested_workbench(gid, s2, Some("Sub Project".to_owned()))
        .unwrap();
    let group = ws.root().find_group(gid).unwrap();
    assert_eq!(group.slots.len(), 2);
    assert_eq!(group.active_slot, Some(nested_slot));
    let wrapped = group.find_slot(nested_slot).unwrap();
    assert_eq!(wrapped.custom_title.as_deref(), Some("Sub Project"));
    assert!(matches!(wrapped.kind, TabSlotKind::Nested(_)));
    assert_eq!(
        group.find_slot(s1).unwrap().kind,
        TabSlotKind::Page(ContentId::new(100))
    );

    ws.policy_mut().allow_nested_workbench = false;
    let err = ws.move_tab_to_nested_workbench(gid, s1, None).unwrap_err();
    assert!(matches!(err, WorkspaceError::NestedWorkbenchDisabled));
}

#[test]
fn vertical_tab_policy_defaults_clamping_and_command_roundtrip() {
    let mut policy = WorkspacePolicy::default();
    assert!(!policy.vertical_tabs);
    assert!(policy.vertical_strip_pinned);
    assert!((policy.vertical_strip_width_dp - 240.0).abs() < 1e-6);
    assert!((policy.effective_vertical_strip_width_dp() - 0.0).abs() < 1e-6);

    policy.vertical_tabs = true;
    assert!((policy.effective_vertical_strip_width_dp() - 240.0).abs() < 1e-6);

    policy.set_vertical_strip_width_dp(80.0);
    assert!((policy.clamped_vertical_strip_width_dp() - 160.0).abs() < 1e-6);
    policy.set_vertical_strip_width_dp(500.0);
    assert!((policy.clamped_vertical_strip_width_dp() - 360.0).abs() < 1e-6);

    policy.vertical_strip_pinned = false;
    assert!((policy.effective_vertical_strip_width_dp() - 48.0).abs() < 1e-6);

    let cmd = WorkspaceCommand::ToggleVerticalTabs;
    let encoded = serde_json::to_string(&cmd).expect("serialize ToggleVerticalTabs");
    let decoded: WorkspaceCommand = serde_json::from_str(&encoded).expect("deserialize");
    assert_eq!(decoded, WorkspaceCommand::ToggleVerticalTabs);
}

#[test]
fn from_detached_slot_returns_error_on_empty_nested_subtree() {
    let empty_nested = TabSlot::nested(
        SlotId::new(10),
        LayoutNode::TabGroup(TabGroupNode {
            id: NodeId::new(1),
            slots: Vec::new(),
            active_slot: None,
            color_groups: Vec::new(),
        }),
        Some("EmptyDesk".to_string()),
    );
    let err =
        Workspace::from_detached_slot(WindowId::new(2), empty_nested, WorkspacePolicy::default())
            .expect_err("empty nested subtree must fail instead of returning empty window");
    assert_eq!(err, WorkspaceError::EmptyRoot);
}

#[test]
fn remap_subtree_ids_and_cross_window_attach_avoid_node_id_1_collision() {
    // 目标窗口内部已有 NodeId(1) 与 SlotId(1)。
    let mut target_ws = Workspace::new(
        WindowId::new(1),
        true,
        ContentId::new(100),
        WorkspacePolicy::default(),
    );
    let target_gid = target_ws.focused_group_id();

    // 构造同样包含 NodeId(1)、NodeId(2)、SlotId(1)、SlotId(2) 的分屏嵌套槽位。
    let nested_split = LayoutNode::Split(SplitNode::new_equal(
        NodeId::new(1),
        SplitOrientation::Horizontal,
        vec![
            LayoutNode::TabGroup(TabGroupNode::new(
                NodeId::new(2),
                vec![TabSlot::page(SlotId::new(1), ContentId::new(201))],
            )),
            LayoutNode::TabGroup(TabGroupNode::new(
                NodeId::new(3),
                vec![TabSlot::page(SlotId::new(2), ContentId::new(202))],
            )),
        ],
    ));
    let incoming_slot =
        TabSlot::nested(SlotId::new(1), nested_split, Some("WorkBench".to_string()));
    assert_eq!(
        incoming_slot.leaf_content_ids(),
        vec![ContentId::new(201), ContentId::new(202)]
    );

    // 1. attach_tab_from_transfer 自动重映射冲突外层 SlotId 与全部内层 NodeId/SlotId，保留 ContentId。
    let mut ws_attach = target_ws.clone();
    let _events = ws_attach
        .attach_tab_from_transfer(incoming_slot.clone(), target_gid, None)
        .expect("cross-window attach must remap colliding nested ids");
    validate_tree(ws_attach.root(), ws_attach.policy()).expect("valid tree after attach");
    let attached_sid = ws_attach
        .root()
        .find_group(target_gid)
        .and_then(|g| g.active_slot)
        .expect("active attached slot");
    assert_eq!(
        ws_attach.collect_slot_content_ids(attached_sid),
        Some(vec![ContentId::new(201), ContentId::new(202)])
    );
    assert_eq!(ws_attach.total_leaf_tab_count(), 3);

    // 2. attach_slot_as_split 同样零冲突通过并保留业务 ContentId。
    let mut ws_split = target_ws.clone();
    let (new_gid, split_sid, _) = ws_split
        .attach_slot_as_split(incoming_slot.clone(), target_gid, SplitDirection::Right)
        .expect("cross-window split attach must remap colliding nested ids");
    validate_tree(ws_split.root(), ws_split.policy()).expect("valid tree after split attach");
    assert!(ws_split.root().find_group(new_gid).is_some());
    assert_eq!(
        ws_split.collect_slot_content_ids(split_sid),
        Some(vec![ContentId::new(201), ContentId::new(202)])
    );

    // 3. attach_slot_as_nested 零硬编码 NodeId(1) 碰撞。
    let anchor_sid = target_ws
        .root()
        .find_group(target_gid)
        .expect("target group")
        .slots[0]
        .id;
    let (nested_sid, _) = target_ws
        .attach_slot_as_nested(
            TabSlot::page(SlotId::new(1), ContentId::new(301)),
            target_gid,
            anchor_sid,
        )
        .expect("cross-window nest must not collide with NodeId(1)");
    validate_tree(target_ws.root(), target_ws.policy()).expect("valid tree after nest attach");
    assert_eq!(
        target_ws.collect_slot_content_ids(nested_sid),
        Some(vec![ContentId::new(100), ContentId::new(301)])
    );
}

#[test]
fn dock_session_os_topmost_hint_short_circuits_external_and_locks_app_window() {
    let mut ws_a = Workspace::new(
        WindowId::new(1),
        true,
        ContentId::new(10),
        WorkspacePolicy::default(),
    );
    let ga = ws_a.focused_group_id();
    let tab_a2 = ws_a.add_tab(ga, ContentId::new(11), false).expect("tab_a2");

    let ws_b = Workspace::new(
        WindowId::new(2),
        false,
        ContentId::new(20),
        WorkspacePolicy::default(),
    );
    let bounds = LayoutRect::new(0.0, 0.0, 800.0, 600.0);
    let metrics = SnapshotLayoutMetrics::default();

    let snap_a = BaselineHitSnapshot::from_workspace(&ws_a, bounds, metrics.clone())
        .windows
        .into_iter()
        .next()
        .expect("snap_a")
        .with_native_handle(Some(0x1001));
    let snap_b = BaselineHitSnapshot::from_workspace(&ws_b, bounds, metrics)
        .windows
        .into_iter()
        .next()
        .expect("snap_b")
        .with_native_handle(Some(0x2002));
    assert_eq!(snap_a.native_handle, Some(0x1001));
    assert_eq!(snap_b.native_handle, Some(0x2002));

    let combined = BaselineHitSnapshot::from_windows(vec![snap_a, snap_b]);
    let source = DragSource::from_workspace(&ws_a, tab_a2).expect("source");
    let mut session = DockSession::new(&ws_a, combined, source);

    // 重叠坐标 (760, 300) 位于右边缘：虽然 snap_a 在列表前面，但 OS Z 序锁定 Window 2。
    let hit_b = session.update_pointer_with_os_topmost(
        Point2D::new(760.0, 300.0),
        DockDragModifiers::default(),
        OsTopmostWindowHint::AppWindow(WindowId::new(2)),
    );
    assert!(matches!(
        hit_b.hit.candidate,
        DockCandidate::EdgeSplit { window_id, edge: DockEdge::Right, .. }
            if window_id == WindowId::new(2)
    ));

    // 注入第三方窗口遮挡：立即短路为 TearOut 自由空间，绝不被滞回粘滞在 Window 2 上。
    let occluded = session.update_pointer_with_os_topmost(
        Point2D::new(760.0, 300.0),
        DockDragModifiers::default(),
        OsTopmostWindowHint::OccludedOrExternal,
    );
    assert_eq!(occluded.hit.candidate, DockCandidate::TearOut);
}

#[test]
fn wave22_non_finite_split_weights_and_ratios_hardening() {
    let mut ws = Workspace::new(
        WindowId::new(1),
        true,
        ContentId::new(1),
        WorkspacePolicy::default(),
    );
    let root_gid = ws.focused_group_id();
    let (_, _, _) = ws
        .split_group(root_gid, SplitDirection::Right, ContentId::new(2))
        .expect("split right");
    let split_id = ws.root().id();

    // Non-finite delta must be rejected cleanly without panicking or mutating weights.
    for bad_delta in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        let err = ws.commit_split_weights(split_id, 0, bad_delta);
        assert!(err.is_err(), "expected error for delta={bad_delta}");
    }

    // Overflowing divider_index (usize::MAX) must return IndexOutOfBounds rather than panicking.
    let err = ws.commit_split_weights(split_id, usize::MAX, 0.1);
    assert!(matches!(err, Err(WorkspaceError::IndexOutOfBounds { .. })));

    // Policy with NaN min/max split ratio must not panic inside f64::clamp.
    let bad_policy = WorkspacePolicy {
        min_split_ratio: f64::NAN,
        max_split_ratio: f64::NAN,
        ..WorkspacePolicy::default()
    };
    let mut ws_nan_policy = Workspace::new(WindowId::new(2), true, ContentId::new(1), bad_policy);
    let g2 = ws_nan_policy.focused_group_id();
    let (_, _, _) = ws_nan_policy
        .split_group(g2, SplitDirection::Right, ContentId::new(2))
        .expect("split right");
    let split_id_2 = ws_nan_policy.root().id();
    ws_nan_policy
        .commit_split_weights(split_id_2, 0, 0.25)
        .expect("fallback safe ratio clamps should succeed");

    // normalize_tree and collect_group_bounds must recover safely from NaN/Inf/subnormal weights.
    let bad_split = LayoutNode::Split(SplitNode {
        id: NodeId::new(10),
        orientation: SplitOrientation::Horizontal,
        children: vec![
            LayoutNode::TabGroup(TabGroupNode::new(
                NodeId::new(11),
                vec![TabSlot::page(SlotId::new(11), ContentId::new(11))],
            )),
            LayoutNode::TabGroup(TabGroupNode::new(
                NodeId::new(12),
                vec![TabSlot::page(SlotId::new(12), ContentId::new(12))],
            )),
        ],
        weights: vec![f64::NAN, f64::INFINITY],
    });
    let bounds = bad_split.top_level_group_bounds();
    assert_eq!(bounds.len(), 2);
    for (_, rect) in &bounds {
        assert!(rect.x.is_finite() && rect.y.is_finite());
        assert!(rect.w.is_finite() && rect.h.is_finite());
        assert!(rect.w > 0.0 && rect.h > 0.0);
    }

    let normalized = normalize_tree(bad_split, &WorkspacePolicy::default()).expect("normalized");
    validate_tree(&normalized, &WorkspacePolicy::default()).expect("valid normalized split");

    // Subnormal weights that would underflow on division must normalize cleanly.
    let subnormal_split = LayoutNode::Split(SplitNode {
        id: NodeId::new(20),
        orientation: SplitOrientation::Vertical,
        children: vec![
            LayoutNode::TabGroup(TabGroupNode::new(
                NodeId::new(21),
                vec![TabSlot::page(SlotId::new(21), ContentId::new(21))],
            )),
            LayoutNode::TabGroup(TabGroupNode::new(
                NodeId::new(22),
                vec![TabSlot::page(SlotId::new(22), ContentId::new(22))],
            )),
        ],
        weights: vec![f64::MIN_POSITIVE * 1e-10, f64::MIN_POSITIVE * 1e-10],
    });
    let normalized_sub =
        normalize_tree(subnormal_split, &WorkspacePolicy::default()).expect("normalized subnormal");
    validate_tree(&normalized_sub, &WorkspacePolicy::default()).expect("valid subnormal split");
}

#[test]
fn wave22_structural_depth_cap_protects_validate_normalize_bounds_and_prune() {
    use crate::persistence::prune_layout_slots;
    use crate::tree::MAX_LAYOUT_TREE_DEPTH;

    // Build an alternating Split chain deeper than MAX_LAYOUT_TREE_DEPTH so it cannot flatten.
    let mut next_id = 1u64;
    let mut node = LayoutNode::TabGroup(TabGroupNode::new(
        NodeId::new(next_id),
        vec![TabSlot::page(SlotId::new(next_id), ContentId::new(next_id))],
    ));
    for level in 0..(MAX_LAYOUT_TREE_DEPTH + 4) {
        next_id += 1;
        let sibling = LayoutNode::TabGroup(TabGroupNode::new(
            NodeId::new(next_id),
            vec![TabSlot::page(SlotId::new(next_id), ContentId::new(next_id))],
        ));
        next_id += 1;
        let orientation = if level % 2 == 0 {
            SplitOrientation::Horizontal
        } else {
            SplitOrientation::Vertical
        };
        node = LayoutNode::Split(SplitNode {
            id: NodeId::new(next_id),
            orientation,
            children: vec![node, sibling],
            weights: vec![0.5, 0.5],
        });
    }

    // validate_tree rejects trees exceeding MAX_LAYOUT_TREE_DEPTH without stack overflow.
    let validation = validate_tree(&node, &WorkspacePolicy::default());
    assert!(matches!(
        validation,
        Err(WorkspaceError::MaxNestingDepthExceeded { .. })
    ));

    // collect_group_bounds terminates safely within the depth guard and emits only finite rects.
    let bounds = node.top_level_group_bounds();
    assert!(!bounds.is_empty());
    assert!(
        bounds
            .iter()
            .all(|(_, r)| r.w.is_finite() && r.h.is_finite())
    );

    // normalize_tree and prune_layout_slots terminate safely without stack overflow.
    let _ = normalize_tree(node.clone(), &WorkspacePolicy::default());
    let _ = prune_layout_slots(node, &mut |_| false);
}

#[test]
fn wave22_zero_clone_empty_window_check_and_color_group_compaction() {
    let mut ws = Workspace::new(
        WindowId::new(1),
        true,
        ContentId::new(10),
        WorkspacePolicy::default(),
    );
    let gid = ws.focused_group_id();
    let s1 = ws.root().find_group(gid).unwrap().slots[0].id;
    let s2 = ws.add_tab(gid, ContentId::new(20), false).unwrap();
    let s3 = ws.add_tab(gid, ContentId::new(30), false).unwrap();
    let s4 = ws.add_tab(gid, ContentId::new(40), false).unwrap();

    // Form a color group on s2 and s4 (non-contiguous initially) and verify compaction.
    let cg = ws
        .create_color_group(gid, &[s2, s4], "Group", crate::TabGroupColor::Blue)
        .expect("create color group");
    let group = ws.root().find_group(gid).unwrap();
    let cg_positions: Vec<usize> = group
        .slots
        .iter()
        .enumerate()
        .filter_map(|(i, s)| (s.color_group_id == Some(cg)).then_some(i))
        .collect();
    assert_eq!(cg_positions.len(), 2);
    assert_eq!(cg_positions[1], cg_positions[0] + 1);

    // Detaching non-last tabs keeps window non-empty; detaching the final tab signals empty.
    let (_, _, empty1) = ws.detach_tab_for_transfer(s1).unwrap();
    assert!(!empty1);
    let (_, _, empty2) = ws.detach_tab_for_transfer(s2).unwrap();
    assert!(!empty2);
    let (_, _, empty3) = ws.detach_tab_for_transfer(s3).unwrap();
    assert!(!empty3);
    let (_, _, empty4) = ws.detach_tab_for_transfer(s4).unwrap();
    assert!(empty4);
}
