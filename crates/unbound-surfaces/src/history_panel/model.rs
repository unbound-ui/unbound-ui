use std::collections::BTreeSet;
use std::fmt;

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct HistoryNodeId(pub String);

impl HistoryNodeId {
    #[must_use]
    pub fn new(id: impl Into<String>) -> Self {
        Self(id.into())
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for HistoryNodeId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl From<&str> for HistoryNodeId {
    fn from(value: &str) -> Self {
        Self::new(value)
    }
}

impl From<String> for HistoryNodeId {
    fn from(value: String) -> Self {
        Self(value)
    }
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum HistoryBadgeTone {
    #[default]
    Neutral,
    Primary,
    Success,
    Warning,
    Error,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HistoryBadge {
    pub label: String,
    pub tone: HistoryBadgeTone,
}

impl HistoryBadge {
    #[must_use]
    pub fn new(label: impl Into<String>, tone: HistoryBadgeTone) -> Self {
        Self {
            label: label.into(),
            tone,
        }
    }

    #[must_use]
    pub fn neutral(label: impl Into<String>) -> Self {
        Self::new(label, HistoryBadgeTone::Neutral)
    }

    #[must_use]
    pub fn primary(label: impl Into<String>) -> Self {
        Self::new(label, HistoryBadgeTone::Primary)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HistoryNodeProjection {
    pub id: HistoryNodeId,
    pub label: String,
    pub detail: Option<String>,
    pub badge: Option<HistoryBadge>,
    pub scope_tag: Option<String>,
    pub is_branch: bool,
    pub is_active: bool,
    pub is_redo: bool,
    pub children: Vec<HistoryNodeProjection>,
}

impl HistoryNodeProjection {
    #[must_use]
    pub fn new(id: impl Into<HistoryNodeId>, label: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            detail: None,
            badge: None,
            scope_tag: None,
            is_branch: false,
            is_active: false,
            is_redo: false,
            children: Vec::new(),
        }
    }

    #[must_use]
    pub fn with_detail(mut self, detail: impl Into<String>) -> Self {
        self.detail = Some(detail.into());
        self
    }

    #[must_use]
    pub fn with_badge(mut self, badge: HistoryBadge) -> Self {
        self.badge = Some(badge);
        self
    }

    #[must_use]
    pub fn with_scope_tag(mut self, scope_tag: impl Into<String>) -> Self {
        self.scope_tag = Some(scope_tag.into());
        self
    }

    #[must_use]
    pub const fn with_branch(mut self, is_branch: bool) -> Self {
        self.is_branch = is_branch;
        self
    }

    #[must_use]
    pub const fn with_active(mut self, is_active: bool) -> Self {
        self.is_active = is_active;
        self
    }

    #[must_use]
    pub const fn with_redo(mut self, is_redo: bool) -> Self {
        self.is_redo = is_redo;
        self
    }

    #[must_use]
    pub fn with_children(mut self, children: Vec<HistoryNodeProjection>) -> Self {
        self.children = children;
        self
    }

    #[must_use]
    pub fn is_group(&self) -> bool {
        !self.children.is_empty()
    }

    #[must_use]
    pub fn total_node_count(&self) -> usize {
        let mut count = 0usize;
        let mut stack = vec![self];
        while let Some(node) = stack.pop() {
            count = count.saturating_add(1);
            for child in &node.children {
                stack.push(child);
            }
        }
        count
    }

    fn collect_group_ids(&self, out: &mut BTreeSet<HistoryNodeId>) {
        let mut stack = vec![self];
        while let Some(node) = stack.pop() {
            if node.is_group() {
                out.insert(node.id.clone());
                for child in &node.children {
                    stack.push(child);
                }
            }
        }
    }

    fn accumulate_group_summary(
        &self,
        expanded_ids: &BTreeSet<HistoryNodeId>,
        has_groups: &mut bool,
        all_expanded: &mut bool,
        all_collapsed: &mut bool,
    ) {
        let mut stack = vec![self];
        while let Some(node) = stack.pop() {
            if !node.is_group() {
                continue;
            }
            *has_groups = true;
            if expanded_ids.contains(&node.id) {
                *all_collapsed = false;
            } else {
                *all_expanded = false;
            }
            for child in &node.children {
                stack.push(child);
            }
        }
    }

    fn find_visible_index(
        &self,
        target: &HistoryNodeId,
        expanded_ids: &BTreeSet<HistoryNodeId>,
        cursor: &mut usize,
    ) -> Option<usize> {
        let mut stack = vec![self];
        while let Some(node) = stack.pop() {
            let current = *cursor;
            *cursor = cursor.saturating_add(1);
            if &node.id == target {
                return Some(current);
            }
            if node.is_group() && expanded_ids.contains(&node.id) {
                for child in node.children.iter().rev() {
                    stack.push(child);
                }
            }
        }
        None
    }

    fn flatten_into(
        &self,
        depth: usize,
        expanded_ids: &BTreeSet<HistoryNodeId>,
        out: &mut Vec<HistoryFlatRow>,
    ) {
        let mut stack = vec![(self, depth)];
        while let Some((node, cur_depth)) = stack.pop() {
            let is_group = node.is_group();
            let is_expanded = is_group && expanded_ids.contains(&node.id);
            out.push(HistoryFlatRow {
                node_id: node.id.clone(),
                label: node.label.clone(),
                detail: node.detail.clone(),
                badge: node.badge.clone(),
                scope_tag: node.scope_tag.clone(),
                depth: cur_depth,
                is_branch: node.is_branch,
                is_active: node.is_active,
                is_redo: node.is_redo,
                is_group,
                is_expanded,
                child_count: node.children.len(),
            });
            if is_expanded {
                let next_depth = cur_depth.saturating_add(1);
                for child in node.children.iter().rev() {
                    stack.push((child, next_depth));
                }
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HistoryFlatRow {
    pub node_id: HistoryNodeId,
    pub label: String,
    pub detail: Option<String>,
    pub badge: Option<HistoryBadge>,
    pub scope_tag: Option<String>,
    pub depth: usize,
    pub is_branch: bool,
    pub is_active: bool,
    pub is_redo: bool,
    pub is_group: bool,
    pub is_expanded: bool,
    pub child_count: usize,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct HistoryTreeSnapshot {
    pub domain_id: Option<String>,
    pub roots: Vec<HistoryNodeProjection>,
    pub active_id: Option<HistoryNodeId>,
    pub undo_count: usize,
    pub redo_count: usize,
    pub dataset_epoch: u64,
}

impl HistoryTreeSnapshot {
    #[must_use]
    pub fn empty() -> Self {
        Self::default()
    }

    #[must_use]
    pub fn new(roots: Vec<HistoryNodeProjection>) -> Self {
        Self {
            roots,
            ..Self::default()
        }
    }

    #[must_use]
    pub fn with_domain_id(mut self, domain_id: impl Into<String>) -> Self {
        self.domain_id = Some(domain_id.into());
        self
    }

    #[must_use]
    pub fn with_active_id(mut self, active_id: Option<HistoryNodeId>) -> Self {
        self.active_id = active_id;
        self
    }

    #[must_use]
    pub const fn with_counts(mut self, undo_count: usize, redo_count: usize) -> Self {
        self.undo_count = undo_count;
        self.redo_count = redo_count;
        self
    }

    #[must_use]
    pub const fn with_dataset_epoch(mut self, dataset_epoch: u64) -> Self {
        self.dataset_epoch = dataset_epoch;
        self
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.roots.is_empty()
    }

    #[must_use]
    pub fn total_count(&self) -> usize {
        self.roots
            .iter()
            .map(HistoryNodeProjection::total_node_count)
            .sum()
    }

    #[must_use]
    pub const fn can_undo(&self) -> bool {
        self.undo_count > 0
    }

    #[must_use]
    pub const fn can_redo(&self) -> bool {
        self.redo_count > 0
    }

    #[must_use]
    pub fn collect_group_ids(&self) -> BTreeSet<HistoryNodeId> {
        let mut out = BTreeSet::new();
        for root in &self.roots {
            root.collect_group_ids(&mut out);
        }
        out
    }

    #[must_use]
    pub(crate) fn group_expansion_summary(
        &self,
        expanded_ids: &BTreeSet<HistoryNodeId>,
    ) -> (bool, bool, bool) {
        let mut has_groups = false;
        let mut all_expanded = true;
        let mut all_collapsed = true;
        for root in &self.roots {
            root.accumulate_group_summary(
                expanded_ids,
                &mut has_groups,
                &mut all_expanded,
                &mut all_collapsed,
            );
        }
        (has_groups, has_groups && all_expanded, all_collapsed)
    }

    #[must_use]
    pub(crate) fn visible_index_of(
        &self,
        target: &HistoryNodeId,
        expanded_ids: &BTreeSet<HistoryNodeId>,
    ) -> Option<usize> {
        let mut cursor = 0usize;
        for root in &self.roots {
            if let Some(found) = root.find_visible_index(target, expanded_ids, &mut cursor) {
                return Some(found);
            }
        }
        None
    }

    #[must_use]
    pub fn flatten_visible(&self, expanded_ids: &BTreeSet<HistoryNodeId>) -> Vec<HistoryFlatRow> {
        let mut rows = Vec::with_capacity(self.roots.len());
        for root in &self.roots {
            root.flatten_into(0, expanded_ids, &mut rows);
        }
        rows
    }
}
