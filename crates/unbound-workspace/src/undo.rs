//! 单窗拓扑撤销栈（`TopologyUndoStack`）。
//!
//! 仅记录分屏、合并、同窗停靠与松手提交的分割比例等拓扑变更；
//! 明确不记录切换激活标签、切换聚焦窗格、拖动预览偏移，且跨窗迁移不做跨窗反向拉回。

use serde::{Deserialize, Serialize};

use crate::id::NodeId;
use crate::tree::LayoutNode;

/// 拓扑撤销栈默认最大深度。
pub const DEFAULT_TOPOLOGY_UNDO_LIMIT: usize = 64;

/// 触发拓扑撤销记录的变更类别。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum TopologyChangeKind {
    /// 分屏新增窗格。
    Split,
    /// 合并或关闭窗格导致拓扑坍缩。
    Merge,
    /// 同窗内标签停靠迁移。
    DockWithinWindow,
    /// 分隔条拖动松手后的权重提交。
    ResizeCommit,
}

/// 单窗拓扑快照。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TopologySnapshot {
    /// 变更前的完整布局树。
    pub root: LayoutNode,
    /// 变更前的聚焦标签组标识。
    pub focused_group_id: NodeId,
    /// 本条快照对应的拓扑变更类型。
    pub kind: TopologyChangeKind,
}

/// 单窗拓扑撤销/重做栈。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TopologyUndoStack {
    undo_entries: Vec<TopologySnapshot>,
    redo_entries: Vec<TopologySnapshot>,
    max_depth: usize,
}

impl Default for TopologyUndoStack {
    fn default() -> Self {
        Self::new(DEFAULT_TOPOLOGY_UNDO_LIMIT)
    }
}

impl TopologyUndoStack {
    /// 创建指定最大容量的拓扑撤销栈。
    pub fn new(max_depth: usize) -> Self {
        Self {
            undo_entries: Vec::new(),
            redo_entries: Vec::new(),
            max_depth: max_depth.max(1),
        }
    }

    /// 压入一条新的拓扑变更快照，并清空已失效的重做分支。
    pub fn push(&mut self, snapshot: TopologySnapshot) {
        self.redo_entries.clear();
        let effective_max = self.max_depth.max(1);
        if self.undo_entries.len() >= effective_max {
            let overflow = self
                .undo_entries
                .len()
                .saturating_add(1)
                .saturating_sub(effective_max)
                .min(self.undo_entries.len());
            self.undo_entries.drain(0..overflow);
        }
        self.undo_entries.push(snapshot);
    }

    /// 执行一次撤销：弹出最近快照并将当前状态压入重做栈。
    pub fn undo(
        &mut self,
        current_root: LayoutNode,
        current_focused: NodeId,
    ) -> Option<TopologySnapshot> {
        let prev = self.undo_entries.pop()?;
        self.redo_entries.push(TopologySnapshot {
            root: current_root,
            focused_group_id: current_focused,
            kind: prev.kind,
        });
        Some(prev)
    }

    /// 执行一次重做：弹出重做快照并将当前状态压回撤销栈。
    pub fn redo(
        &mut self,
        current_root: LayoutNode,
        current_focused: NodeId,
    ) -> Option<TopologySnapshot> {
        let next = self.redo_entries.pop()?;
        self.undo_entries.push(TopologySnapshot {
            root: current_root,
            focused_group_id: current_focused,
            kind: next.kind,
        });
        Some(next)
    }

    /// 判断当前是否存在可撤销记录。
    pub fn can_undo(&self) -> bool {
        !self.undo_entries.is_empty()
    }

    /// 判断当前是否存在可重做记录。
    pub fn can_redo(&self) -> bool {
        !self.redo_entries.is_empty()
    }

    /// 返回撤销栈当前条目数。
    pub fn undo_len(&self) -> usize {
        self.undo_entries.len()
    }

    /// 返回重做栈当前条目数。
    pub fn redo_len(&self) -> usize {
        self.redo_entries.len()
    }

    /// 返回撤销栈当前条目的只读切片（按入栈顺序，从最旧到最新）。
    pub fn undo_entries(&self) -> &[TopologySnapshot] {
        &self.undo_entries
    }

    /// 返回重做栈当前条目的只读切片（按压入顺序，从最旧到最新）。
    pub fn redo_entries(&self) -> &[TopologySnapshot] {
        &self.redo_entries
    }

    /// 清空全部撤销与重做历史。
    pub fn clear(&mut self) {
        self.undo_entries.clear();
        self.redo_entries.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tree::TabGroupNode;

    fn sample_root(id: u64) -> LayoutNode {
        LayoutNode::TabGroup(TabGroupNode::new(NodeId::new(id), Vec::new()))
    }

    fn sample_snapshot(id: u64, kind: TopologyChangeKind) -> TopologySnapshot {
        TopologySnapshot {
            root: sample_root(id),
            focused_group_id: NodeId::new(id),
            kind,
        }
    }

    #[test]
    fn empty_stack_returns_empty_slices() {
        let stack = TopologyUndoStack::default();
        assert_eq!(DEFAULT_TOPOLOGY_UNDO_LIMIT, 64);
        assert!(stack.undo_entries().is_empty());
        assert!(stack.redo_entries().is_empty());
        assert_eq!(stack.undo_len(), 0);
        assert_eq!(stack.redo_len(), 0);
        assert!(!stack.can_undo());
        assert!(!stack.can_redo());
    }

    #[test]
    fn push_undo_redo_preserve_order() {
        let mut stack = TopologyUndoStack::default();
        let s1 = sample_snapshot(1, TopologyChangeKind::Split);
        let s2 = sample_snapshot(2, TopologyChangeKind::DockWithinWindow);
        let s3 = sample_snapshot(3, TopologyChangeKind::ResizeCommit);

        stack.push(s1.clone());
        stack.push(s2.clone());
        stack.push(s3.clone());

        assert_eq!(stack.undo_entries(), &[s1.clone(), s2.clone(), s3.clone()]);
        assert!(stack.redo_entries().is_empty());

        // 撤销两次：最近快照弹出，当前状态按撤销顺序压入重做栈
        let undone1 = stack.undo(sample_root(10), NodeId::new(10));
        assert_eq!(undone1.as_ref(), Some(&s3));
        assert_eq!(stack.undo_entries(), &[s1.clone(), s2.clone()]);
        let expected_redo_1 = sample_snapshot(10, TopologyChangeKind::ResizeCommit);
        assert_eq!(stack.redo_entries(), std::slice::from_ref(&expected_redo_1));

        let undone2 = stack.undo(sample_root(20), NodeId::new(20));
        assert_eq!(undone2.as_ref(), Some(&s2));
        assert_eq!(stack.undo_entries(), std::slice::from_ref(&s1));
        let expected_redo_2 = sample_snapshot(20, TopologyChangeKind::DockWithinWindow);
        assert_eq!(
            stack.redo_entries(),
            &[expected_redo_1.clone(), expected_redo_2.clone()]
        );

        // 重做一次：弹出最新重做快照，并将当前状态压回撤销栈
        let redone = stack.redo(sample_root(30), NodeId::new(30));
        assert_eq!(redone.as_ref(), Some(&expected_redo_2));
        let expected_undo_after_redo = sample_snapshot(30, TopologyChangeKind::DockWithinWindow);
        assert_eq!(
            stack.undo_entries(),
            &[s1.clone(), expected_undo_after_redo]
        );
        assert_eq!(stack.redo_entries(), &[expected_redo_1]);

        // 新 push 应清空残留重做分支
        let s4 = sample_snapshot(4, TopologyChangeKind::Merge);
        stack.push(s4.clone());
        assert!(stack.redo_entries().is_empty());
        assert_eq!(stack.undo_entries().last(), Some(&s4));
        assert_eq!(stack.undo_len(), 3);
    }

    #[test]
    fn overflow_truncates_oldest_entries() {
        let mut stack = TopologyUndoStack::new(2);
        let s1 = sample_snapshot(1, TopologyChangeKind::Split);
        let s2 = sample_snapshot(2, TopologyChangeKind::Merge);
        let s3 = sample_snapshot(3, TopologyChangeKind::ResizeCommit);

        stack.push(s1);
        stack.push(s2.clone());
        stack.push(s3.clone());

        assert_eq!(stack.undo_len(), 2);
        assert_eq!(stack.undo_entries(), &[s2, s3]);
    }

    #[test]
    fn clear_empties_both_slices() {
        let mut stack = TopologyUndoStack::default();
        stack.push(sample_snapshot(1, TopologyChangeKind::Split));
        stack.push(sample_snapshot(2, TopologyChangeKind::Merge));
        let _ = stack.undo(sample_root(9), NodeId::new(9));

        assert!(!stack.undo_entries().is_empty());
        assert!(!stack.redo_entries().is_empty());

        stack.clear();

        assert!(stack.undo_entries().is_empty());
        assert!(stack.redo_entries().is_empty());
        assert_eq!(stack.undo_len(), 0);
        assert_eq!(stack.redo_len(), 0);
    }

    #[test]
    fn wave40_deserialized_zero_max_depth_push_does_not_panic() {
        let mut stack: TopologyUndoStack =
            serde_json::from_str(r#"{"undo_entries":[],"redo_entries":[],"max_depth":0}"#)
                .expect("deserialize zero max_depth undo stack");
        stack.push(sample_snapshot(1, TopologyChangeKind::Split));
        assert_eq!(stack.undo_len(), 1);
        stack.push(sample_snapshot(2, TopologyChangeKind::Merge));
        assert_eq!(stack.undo_len(), 1);
    }
}
