use std::collections::HashSet;

use crate::error::WorkspaceError;
use crate::events::WorkspaceLifecycleEvent;
use crate::id::{ContentId, IdGenerator, NodeId};
use crate::tree::{
    LayoutNode, find_nearest_surviving_group, normalize_tree, validate_tree_and_collect_contents,
};
use crate::undo::{TopologyChangeKind, TopologySnapshot};
use crate::workspace::Workspace;

#[derive(Debug, Clone, PartialEq)]
pub struct TransactionCommit {
    pub events: Vec<WorkspaceLifecycleEvent>,
}

pub struct WorkspaceTransaction<'a> {
    workspace: &'a mut Workspace,
    draft_root: LayoutNode,
    draft_ids: IdGenerator,
    draft_focused_group_id: NodeId,
    draft_zoomed_group_id: Option<NodeId>,
    events: Vec<WorkspaceLifecycleEvent>,
    topology_change: Option<TopologyChangeKind>,
    exit_zoom_on_commit: bool,
}

impl<'a> WorkspaceTransaction<'a> {
    pub fn begin(workspace: &'a mut Workspace) -> Self {
        let draft_root = workspace.root.clone();
        let draft_ids = workspace.ids.clone();
        let draft_focused_group_id = workspace.focused_group_id;
        let draft_zoomed_group_id = workspace.zoomed_group_id;
        Self {
            workspace,
            draft_root,
            draft_ids,
            draft_focused_group_id,
            draft_zoomed_group_id,
            events: Vec::new(),
            topology_change: None,
            exit_zoom_on_commit: false,
        }
    }

    pub fn draft_root_mut(&mut self) -> &mut LayoutNode {
        &mut self.draft_root
    }

    pub fn draft_root(&self) -> &LayoutNode {
        &self.draft_root
    }

    pub fn ids_mut(&mut self) -> &mut IdGenerator {
        &mut self.draft_ids
    }

    pub fn mutate<R, F>(&mut self, f: F) -> R
    where
        F: FnOnce(&mut LayoutNode, &mut IdGenerator) -> R,
    {
        f(&mut self.draft_root, &mut self.draft_ids)
    }

    pub fn set_focused_group(&mut self, group_id: NodeId) {
        self.draft_focused_group_id = group_id;
    }

    pub fn mark_exit_zoom(&mut self) {
        self.exit_zoom_on_commit = true;
    }

    pub fn record_topology_undo(&mut self, kind: TopologyChangeKind) {
        self.topology_change = Some(kind);
    }

    pub fn push_event(&mut self, event: WorkspaceLifecycleEvent) {
        self.events.push(event);
    }

    pub fn commit(mut self) -> Result<TransactionCommit, WorkspaceError> {
        let normalized_root = normalize_tree(self.draft_root, &self.workspace.policy)
            .ok_or(WorkspaceError::EmptyRoot)?;

        let new_focused_group_id = find_nearest_surviving_group(
            &self.workspace.root,
            self.draft_focused_group_id,
            &normalized_root,
        )
        .ok_or(WorkspaceError::EmptyRoot)?;

        let new_zoomed_group_id = if self.exit_zoom_on_commit {
            None
        } else {
            self.draft_zoomed_group_id
                .filter(|&zid| normalized_root.find_group(zid).is_some())
        };

        let new_content_set =
            validate_tree_and_collect_contents(&normalized_root, &self.workspace.policy)?;

        let mut accounted_removed: Option<HashSet<ContentId>> = None;
        for event in &self.events {
            match event {
                WorkspaceLifecycleEvent::Closed { content_ids, .. }
                | WorkspaceLifecycleEvent::DetachedForTransfer { content_ids, .. } => {
                    let set = accounted_removed.get_or_insert_with(HashSet::new);
                    set.extend(content_ids.iter().copied());
                }
                WorkspaceLifecycleEvent::MovedWithinWindow { .. }
                | WorkspaceLifecycleEvent::AttachedFromTransfer { .. }
                | WorkspaceLifecycleEvent::UnpinnedByDrag { .. }
                | WorkspaceLifecycleEvent::PrunedOrphans { .. } => {}
            }
        }
        let mut orphans = Vec::new();
        self.workspace.root.for_each_content_id(&mut |cid| {
            let accounted = accounted_removed
                .as_ref()
                .is_some_and(|set| set.contains(&cid));
            if !new_content_set.contains(&cid) && !accounted {
                orphans.push(cid);
            }
        });
        if !orphans.is_empty() {
            self.events.push(WorkspaceLifecycleEvent::PrunedOrphans {
                content_ids: orphans,
            });
        }

        let previous_root = std::mem::replace(&mut self.workspace.root, normalized_root);
        if let Some(kind) = self.topology_change {
            self.workspace.undo_stack.push(TopologySnapshot {
                root: previous_root,
                focused_group_id: self.workspace.focused_group_id,
                kind,
            });
        }
        self.workspace.ids = self.draft_ids;
        self.workspace.focused_group_id = new_focused_group_id;
        self.workspace.zoomed_group_id = new_zoomed_group_id;

        Ok(TransactionCommit {
            events: self.events,
        })
    }
}
