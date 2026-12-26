use serde::{Deserialize, Serialize};

use crate::id::NodeId;
use crate::tree::LayoutNode;

pub const DEFAULT_TOPOLOGY_UNDO_LIMIT: usize = 64;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum TopologyChangeKind {
    Split,
    Merge,
    DockWithinWindow,
    ResizeCommit,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TopologySnapshot {
    pub root: LayoutNode,
    pub focused_group_id: NodeId,
    pub kind: TopologyChangeKind,
}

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
    pub fn new(max_depth: usize) -> Self {
        Self {
            undo_entries: Vec::new(),
            redo_entries: Vec::new(),
            max_depth: max_depth.max(1),
        }
    }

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

    pub fn can_undo(&self) -> bool {
        !self.undo_entries.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo_entries.is_empty()
    }

    pub fn undo_len(&self) -> usize {
        self.undo_entries.len()
    }

    pub fn redo_len(&self) -> usize {
        self.redo_entries.len()
    }

    pub fn undo_entries(&self) -> &[TopologySnapshot] {
        &self.undo_entries
    }

    pub fn redo_entries(&self) -> &[TopologySnapshot] {
        &self.redo_entries
    }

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

        let redone = stack.redo(sample_root(30), NodeId::new(30));
        assert_eq!(redone.as_ref(), Some(&expected_redo_2));
        let expected_undo_after_redo = sample_snapshot(30, TopologyChangeKind::DockWithinWindow);
        assert_eq!(
            stack.undo_entries(),
            &[s1.clone(), expected_undo_after_redo]
        );
        assert_eq!(stack.redo_entries(), &[expected_redo_1]);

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
