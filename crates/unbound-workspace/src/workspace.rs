use serde::{Deserialize, Serialize};
use unbound_input::{FocusId, FocusScope, FocusTree, ScopeId};

use crate::command::BatchCloseScope;
use crate::drag::SlowDragDropOutcome;
use crate::error::WorkspaceError;
use crate::events::{
    BeforeCloseContext, BeforeCloseHook, CloneOutcome, CloneProvider, CloseDecision, CloseReason,
    CloseTabOutcome, WorkspaceLifecycleEvent,
};
use crate::id::{ColorGroupId, ContentId, IdGenerator, NodeId, SlotId, WindowId};
use crate::policy::{CloseActivationOrder, LastTabPolicy, WorkspacePolicy};
use crate::transaction::WorkspaceTransaction;
use crate::tree::{
    LayoutNode, NormalizedRect, SplitDirection, SplitNode, TabColorGroup, TabGroupColor,
    TabGroupNode, TabSlot, TabSlotKind, normalize_tree, remap_slot_subtree_ids, remap_subtree_ids,
    validate_tree,
};
use crate::undo::{TopologyChangeKind, TopologySnapshot, TopologyUndoStack};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WindowLayout {
    pub(crate) window_id: WindowId,
    pub(crate) is_main_window: bool,
    pub(crate) root: LayoutNode,
    pub(crate) focused_group_id: NodeId,
    pub(crate) zoomed_group_id: Option<NodeId>,
    pub(crate) policy: WorkspacePolicy,
    pub(crate) ids: IdGenerator,
    pub(crate) undo_stack: TopologyUndoStack,
}

pub type Workspace = WindowLayout;

impl WindowLayout {
    pub fn new(
        window_id: WindowId,
        is_main_window: bool,
        initial_content: ContentId,
        policy: WorkspacePolicy,
    ) -> Self {
        let mut ids = IdGenerator::new();
        let group_id = ids.next_node_id();
        let slot_id = ids.next_slot_id();
        let root = LayoutNode::TabGroup(TabGroupNode::new(
            group_id,
            vec![TabSlot::page(slot_id, initial_content)],
        ));
        Self {
            window_id,
            is_main_window,
            root,
            focused_group_id: group_id,
            zoomed_group_id: None,
            policy,
            ids,
            undo_stack: TopologyUndoStack::default(),
        }
    }

    pub fn from_tree(
        window_id: WindowId,
        is_main_window: bool,
        root: LayoutNode,
        policy: WorkspacePolicy,
    ) -> Result<Self, WorkspaceError> {
        let normalized = normalize_tree(root, &policy).ok_or(WorkspaceError::EmptyRoot)?;
        validate_tree(&normalized, &policy)?;
        let focused_group_id = normalized
            .first_group_id()
            .ok_or(WorkspaceError::EmptyRoot)?;
        let mut ids = IdGenerator::new();
        ids.sync_from_tree(&normalized);
        Ok(Self {
            window_id,
            is_main_window,
            root: normalized,
            focused_group_id,
            zoomed_group_id: None,
            policy,
            ids,
            undo_stack: TopologyUndoStack::default(),
        })
    }

    pub fn from_detached_slot(
        window_id: WindowId,
        mut slot: TabSlot,
        policy: WorkspacePolicy,
    ) -> Result<Self, WorkspaceError> {
        match slot.kind {
            TabSlotKind::Nested(body) => Self::from_tree(window_id, false, *body, policy),
            TabSlotKind::Page(_) => {
                slot.pinned = false;
                slot.color_group_id = None;
                let mut ids = IdGenerator::new();
                let group_id = ids.next_node_id();
                let root = LayoutNode::TabGroup(TabGroupNode::new(group_id, vec![slot]));
                Self::from_tree(window_id, false, root, policy)
            }
        }
    }

    #[must_use]
    pub fn collect_slot_content_ids(&self, slot_id: SlotId) -> Option<Vec<ContentId>> {
        let group_id = self.root.find_slot_group(slot_id)?;
        let slot = self.root.find_group(group_id)?.find_slot(slot_id)?;
        Some(slot.leaf_content_ids())
    }

    pub fn total_leaf_tab_count(&self) -> usize {
        self.root.total_leaf_tab_count()
    }

    pub fn replace_content_id(&mut self, from: ContentId, to: ContentId) -> bool {
        self.root.replace_content_id(from, to)
    }

    pub fn begin_transaction(&mut self) -> WorkspaceTransaction<'_> {
        WorkspaceTransaction::begin(self)
    }

    pub const fn window_id(&self) -> WindowId {
        self.window_id
    }

    pub const fn is_main_window(&self) -> bool {
        self.is_main_window
    }

    pub(crate) fn rebind_window(&mut self, window_id: WindowId, is_main_window: bool) {
        self.window_id = window_id;
        self.is_main_window = is_main_window;
    }

    pub fn apply_slow_drag_drop_outcome(
        &mut self,
        group_id: NodeId,
        outcome: SlowDragDropOutcome,
        new_group_title: impl Into<String>,
        new_group_color: TabGroupColor,
    ) -> Result<Option<ColorGroupId>, WorkspaceError> {
        match outcome {
            SlowDragDropOutcome::Reorder {
                dragged_slot_id,
                target_index,
            } => {
                let clamped_index = self.root.find_group(group_id).map_or(target_index, |g| {
                    target_index.min(g.slots.len().saturating_sub(1))
                });
                self.reorder_tab(group_id, dragged_slot_id, clamped_index)?;
                Ok(None)
            }
            SlowDragDropOutcome::FormNewColorGroup {
                dragged_slot_id,
                target_slot_id,
            } => {
                let cg_id = self.create_color_group(
                    group_id,
                    &[target_slot_id, dragged_slot_id],
                    new_group_title,
                    new_group_color,
                )?;
                Ok(Some(cg_id))
            }
            SlowDragDropOutcome::JoinColorGroup {
                dragged_slot_id,
                color_group_id,
                ..
            } => {
                self.add_slot_to_color_group(group_id, dragged_slot_id, color_group_id)?;
                Ok(Some(color_group_id))
            }
            SlowDragDropOutcome::LeaveColorGroup {
                dragged_slot_id,
                target_index,
                ..
            } => {
                self.remove_slot_from_color_group(group_id, dragged_slot_id)?;
                let clamped_index = self.root.find_group(group_id).map_or(target_index, |g| {
                    target_index.min(g.slots.len().saturating_sub(1))
                });
                self.reorder_tab(group_id, dragged_slot_id, clamped_index)?;
                Ok(None)
            }
        }
    }

    pub const fn root(&self) -> &LayoutNode {
        &self.root
    }

    pub const fn focused_group_id(&self) -> NodeId {
        self.focused_group_id
    }

    #[must_use]
    pub const fn group_focus_scope(scope_id: ScopeId) -> FocusScope {
        FocusScope::new(scope_id)
            .with_landmark(true)
            .with_self_focusable(true)
            .with_shortcut_context(unbound_input::commands::builtin_contexts::TAB_VIEW)
    }

    #[must_use]
    pub fn focused_group_in_focus_tree(
        &self,
        tree: &FocusTree,
        focused: Option<FocusId>,
        mut scope_of_group: impl FnMut(NodeId) -> ScopeId,
    ) -> Option<NodeId> {
        let focused = focused?;
        let mut matched = None;
        self.root.for_each_group_id(&mut |group_id| {
            let scope = scope_of_group(group_id);
            if tree.is_within_scope(focused, scope) {
                matched = Some(group_id);
            }
        });
        matched
    }

    pub fn sync_focused_group_from_focus_tree(
        &mut self,
        tree: &FocusTree,
        focused: Option<FocusId>,
        scope_of_group: impl FnMut(NodeId) -> ScopeId,
    ) -> Option<NodeId> {
        let matched = self.focused_group_in_focus_tree(tree, focused, scope_of_group)?;
        self.focused_group_id = matched;
        Some(matched)
    }

    pub const fn zoomed_group_id(&self) -> Option<NodeId> {
        self.zoomed_group_id
    }

    pub const fn policy(&self) -> &WorkspacePolicy {
        &self.policy
    }

    pub fn policy_mut(&mut self) -> &mut WorkspacePolicy {
        &mut self.policy
    }

    pub fn toggle_vertical_tabs(&mut self) -> bool {
        self.policy.vertical_tabs = !self.policy.vertical_tabs;
        self.policy.vertical_tabs
    }

    pub fn toggle_vertical_strip_pinned(&mut self) -> bool {
        self.policy.vertical_strip_pinned = !self.policy.vertical_strip_pinned;
        self.policy.vertical_strip_pinned
    }

    pub fn set_vertical_strip_width_dp(&mut self, width_dp: f32) {
        self.policy.set_vertical_strip_width_dp(width_dp);
    }

    pub const fn undo_stack(&self) -> &TopologyUndoStack {
        &self.undo_stack
    }

    pub fn focus_group(&mut self, group_id: NodeId) -> Result<(), WorkspaceError> {
        if self.root.find_group(group_id).is_none() {
            return Err(WorkspaceError::GroupNotFound(group_id));
        }
        self.focused_group_id = group_id;
        Ok(())
    }

    pub fn activate_tab(
        &mut self,
        group_id: NodeId,
        slot_id: SlotId,
    ) -> Result<(), WorkspaceError> {
        let group = self
            .root
            .find_group_mut(group_id)
            .ok_or(WorkspaceError::GroupNotFound(group_id))?;
        if group.slot_index(slot_id).is_none() {
            return Err(WorkspaceError::SlotNotFound(slot_id));
        }
        group.active_slot = Some(slot_id);
        self.focused_group_id = group_id;
        Ok(())
    }

    pub fn focus_direction(&mut self, direction: SplitDirection) -> Option<NodeId> {
        let next = self.find_adjacent_group(self.focused_group_id, direction)?;
        self.focused_group_id = next;
        Some(next)
    }

    pub fn toggle_zoom(
        &mut self,
        group_id: Option<NodeId>,
    ) -> Result<Option<NodeId>, WorkspaceError> {
        let target = group_id.unwrap_or(self.focused_group_id);
        if self.root.find_group(target).is_none() {
            return Err(WorkspaceError::GroupNotFound(target));
        }
        if self.zoomed_group_id == Some(target) {
            self.zoomed_group_id = None;
        } else {
            self.zoomed_group_id = Some(target);
            self.focused_group_id = target;
        }
        Ok(self.zoomed_group_id)
    }

    pub fn exit_zoom(&mut self) -> bool {
        self.zoomed_group_id.take().is_some()
    }

    pub fn add_tab(
        &mut self,
        group_id: NodeId,
        content_id: ContentId,
        pinned: bool,
    ) -> Result<SlotId, WorkspaceError> {
        let mut tx = self.begin_transaction();
        let slot_id = tx.ids_mut().next_slot_id();
        let slot = if pinned {
            TabSlot::pinned_page(slot_id, content_id)
        } else {
            TabSlot::page(slot_id, content_id)
        };
        let group = tx
            .draft_root_mut()
            .find_group_mut(group_id)
            .ok_or(WorkspaceError::GroupNotFound(group_id))?;
        if pinned {
            let insert_at = group.pinned_count();
            group.slots.insert(insert_at, slot);
        } else {
            group.slots.push(slot);
        }
        group.active_slot = Some(slot_id);
        tx.set_focused_group(group_id);
        tx.commit()?;
        Ok(slot_id)
    }

    pub fn add_nested_tab(
        &mut self,
        group_id: NodeId,
        nested_root: LayoutNode,
        custom_title: Option<String>,
    ) -> Result<SlotId, WorkspaceError> {
        if !self.policy.allow_nested_workbench {
            return Err(WorkspaceError::NestedWorkbenchDisabled);
        }
        let parent_depth = self
            .root
            .group_nesting_depth(group_id)
            .ok_or(WorkspaceError::GroupNotFound(group_id))?;
        let attempted_depth = parent_depth + 1 + nested_root.max_nesting_depth();
        if attempted_depth > self.policy.max_nesting_depth {
            return Err(WorkspaceError::MaxNestingDepthExceeded {
                max_depth: self.policy.max_nesting_depth,
                attempted_depth,
            });
        }

        let mut tx = self.begin_transaction();
        tx.ids_mut().sync_from_tree(&nested_root);
        let slot_id = tx.ids_mut().next_slot_id();
        let slot = TabSlot::nested(slot_id, nested_root, custom_title);
        let group = tx
            .draft_root_mut()
            .find_group_mut(group_id)
            .ok_or(WorkspaceError::GroupNotFound(group_id))?;
        group.slots.push(slot);
        group.active_slot = Some(slot_id);
        tx.set_focused_group(group_id);
        tx.commit()?;
        Ok(slot_id)
    }

    pub fn move_tab_to_nested_workbench(
        &mut self,
        group_id: NodeId,
        slot_id: SlotId,
        custom_title: Option<String>,
    ) -> Result<SlotId, WorkspaceError> {
        if !self.policy.allow_nested_workbench {
            return Err(WorkspaceError::NestedWorkbenchDisabled);
        }
        let parent_depth = self
            .root
            .group_nesting_depth(group_id)
            .ok_or(WorkspaceError::GroupNotFound(group_id))?;
        let slot_snapshot = self
            .root
            .find_group(group_id)
            .ok_or(WorkspaceError::GroupNotFound(group_id))?
            .find_slot(slot_id)
            .ok_or(WorkspaceError::SlotNotFound(slot_id))?;
        let slot_inner_depth = match &slot_snapshot.kind {
            TabSlotKind::Page(_) => 0,
            TabSlotKind::Nested(sub) => 1 + sub.max_nesting_depth(),
        };
        let attempted_depth = parent_depth + 1 + slot_inner_depth;
        if attempted_depth > self.policy.max_nesting_depth {
            return Err(WorkspaceError::MaxNestingDepthExceeded {
                max_depth: self.policy.max_nesting_depth,
                attempted_depth,
            });
        }

        let mut tx = self.begin_transaction();
        let inner_group_id = tx.ids_mut().next_node_id();
        let nested_slot_id = tx.ids_mut().next_slot_id();
        let group = tx
            .draft_root_mut()
            .find_group_mut(group_id)
            .ok_or(WorkspaceError::GroupNotFound(group_id))?;
        let idx = group
            .slot_index(slot_id)
            .ok_or(WorkspaceError::SlotNotFound(slot_id))?;
        let mut inner_slot = group.slots[idx].clone();
        let was_pinned = inner_slot.pinned;
        let was_color_group = inner_slot.color_group_id;
        inner_slot.pinned = false;
        inner_slot.color_group_id = None;

        let nested_root = LayoutNode::TabGroup(TabGroupNode::new(inner_group_id, vec![inner_slot]));
        let effective_title = custom_title.or_else(|| Some("Nested Workbench".to_owned()));
        let mut outer_slot = TabSlot::nested(nested_slot_id, nested_root, effective_title);
        outer_slot.pinned = was_pinned;
        outer_slot.color_group_id = was_color_group;
        group.slots[idx] = outer_slot;
        if group.active_slot == Some(slot_id) {
            group.active_slot = Some(nested_slot_id);
        }
        tx.set_focused_group(group_id);
        tx.record_topology_undo(TopologyChangeKind::DockWithinWindow);
        tx.commit()?;
        Ok(nested_slot_id)
    }

    pub fn set_tab_pinned(
        &mut self,
        group_id: NodeId,
        slot_id: SlotId,
        pinned: bool,
    ) -> Result<(), WorkspaceError> {
        let mut tx = self.begin_transaction();
        let group = tx
            .draft_root_mut()
            .find_group_mut(group_id)
            .ok_or(WorkspaceError::GroupNotFound(group_id))?;
        let idx = group
            .slot_index(slot_id)
            .ok_or(WorkspaceError::SlotNotFound(slot_id))?;
        if group.slots[idx].pinned == pinned {
            return Ok(());
        }
        let mut slot = group.slots.remove(idx);
        slot.pinned = pinned;
        if pinned {
            slot.color_group_id = None;
        }
        let insert_idx = group.pinned_count();
        group.slots.insert(insert_idx, slot);
        tx.commit()?;
        Ok(())
    }

    pub fn create_color_group(
        &mut self,
        group_id: NodeId,
        slot_ids: &[SlotId],
        title: impl Into<String>,
        color: TabGroupColor,
    ) -> Result<ColorGroupId, WorkspaceError> {
        let mut tx = self.begin_transaction();
        let color_group_id = tx.ids_mut().next_color_group_id();
        let group = tx
            .draft_root_mut()
            .find_group_mut(group_id)
            .ok_or(WorkspaceError::GroupNotFound(group_id))?;

        let mut assigned_any = false;
        for &sid in slot_ids {
            let slot = group
                .find_slot_mut(sid)
                .ok_or(WorkspaceError::SlotNotFound(sid))?;
            if slot.pinned {
                return Err(WorkspaceError::PinnedSlotInColorGroup {
                    group_id,
                    slot_id: sid,
                    color_group_id,
                });
            }
            slot.color_group_id = Some(color_group_id);
            assigned_any = true;
        }
        if !assigned_any {
            return Err(WorkspaceError::EmptyColorGroupSelection);
        }

        group
            .color_groups
            .push(TabColorGroup::new(color_group_id, title, color));
        tx.commit()?;
        Ok(color_group_id)
    }

    pub fn rename_color_group(
        &mut self,
        group_id: NodeId,
        color_group_id: ColorGroupId,
        title: impl Into<String>,
    ) -> Result<(), WorkspaceError> {
        let mut tx = self.begin_transaction();
        let group = tx
            .draft_root_mut()
            .find_group_mut(group_id)
            .ok_or(WorkspaceError::GroupNotFound(group_id))?;
        let cg = group
            .find_color_group_mut(color_group_id)
            .ok_or(WorkspaceError::ColorGroupNotFound(color_group_id))?;
        cg.title = title.into();
        tx.commit()?;
        Ok(())
    }

    pub fn recolor_color_group(
        &mut self,
        group_id: NodeId,
        color_group_id: ColorGroupId,
        color: TabGroupColor,
    ) -> Result<(), WorkspaceError> {
        let mut tx = self.begin_transaction();
        let group = tx
            .draft_root_mut()
            .find_group_mut(group_id)
            .ok_or(WorkspaceError::GroupNotFound(group_id))?;
        let cg = group
            .find_color_group_mut(color_group_id)
            .ok_or(WorkspaceError::ColorGroupNotFound(color_group_id))?;
        cg.color = color;
        tx.commit()?;
        Ok(())
    }

    pub fn toggle_color_group_collapsed(
        &mut self,
        group_id: NodeId,
        color_group_id: ColorGroupId,
    ) -> Result<bool, WorkspaceError> {
        let mut tx = self.begin_transaction();
        let group = tx
            .draft_root_mut()
            .find_group_mut(group_id)
            .ok_or(WorkspaceError::GroupNotFound(group_id))?;
        let cg = group
            .find_color_group_mut(color_group_id)
            .ok_or(WorkspaceError::ColorGroupNotFound(color_group_id))?;
        cg.collapsed = !cg.collapsed;
        let next = cg.collapsed;
        tx.commit()?;
        Ok(next)
    }

    pub fn set_color_group_collapsed(
        &mut self,
        group_id: NodeId,
        color_group_id: ColorGroupId,
        collapsed: bool,
    ) -> Result<(), WorkspaceError> {
        let mut tx = self.begin_transaction();
        let group = tx
            .draft_root_mut()
            .find_group_mut(group_id)
            .ok_or(WorkspaceError::GroupNotFound(group_id))?;
        let cg = group
            .find_color_group_mut(color_group_id)
            .ok_or(WorkspaceError::ColorGroupNotFound(color_group_id))?;
        if cg.collapsed == collapsed {
            return Ok(());
        }
        cg.collapsed = collapsed;
        tx.commit()?;
        Ok(())
    }

    pub fn add_slot_to_color_group(
        &mut self,
        group_id: NodeId,
        slot_id: SlotId,
        color_group_id: ColorGroupId,
    ) -> Result<(), WorkspaceError> {
        let mut tx = self.begin_transaction();
        let group = tx
            .draft_root_mut()
            .find_group_mut(group_id)
            .ok_or(WorkspaceError::GroupNotFound(group_id))?;
        if group.find_color_group(color_group_id).is_none() {
            return Err(WorkspaceError::ColorGroupNotFound(color_group_id));
        }
        let slot = group
            .find_slot_mut(slot_id)
            .ok_or(WorkspaceError::SlotNotFound(slot_id))?;
        if slot.pinned {
            return Err(WorkspaceError::PinnedSlotInColorGroup {
                group_id,
                slot_id,
                color_group_id,
            });
        }
        slot.color_group_id = Some(color_group_id);
        tx.commit()?;
        Ok(())
    }

    pub fn remove_slot_from_color_group(
        &mut self,
        group_id: NodeId,
        slot_id: SlotId,
    ) -> Result<(), WorkspaceError> {
        let mut tx = self.begin_transaction();
        let group = tx
            .draft_root_mut()
            .find_group_mut(group_id)
            .ok_or(WorkspaceError::GroupNotFound(group_id))?;
        let slot = group
            .find_slot_mut(slot_id)
            .ok_or(WorkspaceError::SlotNotFound(slot_id))?;
        if slot.color_group_id.is_none() {
            return Ok(());
        }
        slot.color_group_id = None;
        tx.commit()?;
        Ok(())
    }

    pub fn ungroup_color_group(
        &mut self,
        group_id: NodeId,
        color_group_id: ColorGroupId,
    ) -> Result<(), WorkspaceError> {
        let mut tx = self.begin_transaction();
        let group = tx
            .draft_root_mut()
            .find_group_mut(group_id)
            .ok_or(WorkspaceError::GroupNotFound(group_id))?;
        if group.find_color_group(color_group_id).is_none() {
            return Err(WorkspaceError::ColorGroupNotFound(color_group_id));
        }
        for slot in &mut group.slots {
            if slot.color_group_id == Some(color_group_id) {
                slot.color_group_id = None;
            }
        }
        group.color_groups.retain(|cg| cg.id != color_group_id);
        tx.commit()?;
        Ok(())
    }

    pub fn close_color_group<H, F>(
        &mut self,
        group_id: NodeId,
        color_group_id: ColorGroupId,
        hook: &mut H,
        mut default_content_factory: F,
    ) -> Result<Vec<CloseTabOutcome>, WorkspaceError>
    where
        H: BeforeCloseHook,
        F: FnMut() -> ContentId,
    {
        let slot_ids = {
            let group = self
                .root
                .find_group(group_id)
                .ok_or(WorkspaceError::GroupNotFound(group_id))?;
            if group.find_color_group(color_group_id).is_none() {
                return Err(WorkspaceError::ColorGroupNotFound(color_group_id));
            }
            group.color_group_slot_ids(color_group_id)
        };

        let mut outcomes = Vec::with_capacity(slot_ids.len());
        for slot_id in slot_ids {
            if self.root.find_group(group_id).is_none() {
                break;
            }
            let outcome = self.close_tab(group_id, slot_id, hook, &mut default_content_factory)?;
            outcomes.push(outcome);
        }
        Ok(outcomes)
    }

    pub fn reorder_tab(
        &mut self,
        group_id: NodeId,
        slot_id: SlotId,
        target_index: usize,
    ) -> Result<(), WorkspaceError> {
        let mut tx = self.begin_transaction();
        let group = tx
            .draft_root_mut()
            .find_group_mut(group_id)
            .ok_or(WorkspaceError::GroupNotFound(group_id))?;
        let len = group.slots.len();
        if target_index >= len {
            return Err(WorkspaceError::IndexOutOfBounds {
                index: target_index,
                len,
            });
        }
        let current_idx = group
            .slot_index(slot_id)
            .ok_or(WorkspaceError::SlotNotFound(slot_id))?;
        let pinned_count = group.pinned_count();
        let is_pinned = group.slots[current_idx].pinned;

        if is_pinned && target_index >= pinned_count {
            return Err(WorkspaceError::PinnedPartitionViolation {
                slot_id,
                target_index,
            });
        }
        if !is_pinned && target_index < pinned_count {
            return Err(WorkspaceError::PinnedPartitionViolation {
                slot_id,
                target_index,
            });
        }

        let slot = group.slots.remove(current_idx);
        group.slots.insert(target_index, slot);
        tx.commit()?;
        Ok(())
    }

    pub fn reorder_tab_with_color_group_follow(
        &mut self,
        group_id: NodeId,
        slot_id: SlotId,
        target_index: usize,
    ) -> Result<(), WorkspaceError> {
        let mut tx = self.begin_transaction();
        let group = tx
            .draft_root_mut()
            .find_group_mut(group_id)
            .ok_or(WorkspaceError::GroupNotFound(group_id))?;
        let len = group.slots.len();
        if target_index >= len {
            return Err(WorkspaceError::IndexOutOfBounds {
                index: target_index,
                len,
            });
        }
        let current_idx = group
            .slot_index(slot_id)
            .ok_or(WorkspaceError::SlotNotFound(slot_id))?;
        let pinned_count = group.pinned_count();
        let is_pinned = group.slots[current_idx].pinned;

        if is_pinned && target_index >= pinned_count {
            return Err(WorkspaceError::PinnedPartitionViolation {
                slot_id,
                target_index,
            });
        }
        if !is_pinned && target_index < pinned_count {
            return Err(WorkspaceError::PinnedPartitionViolation {
                slot_id,
                target_index,
            });
        }

        let mut slot = group.slots.remove(current_idx);
        if !slot.pinned {
            let prev_cg = target_index
                .checked_sub(1)
                .and_then(|i| group.slots.get(i))
                .filter(|s| !s.pinned)
                .and_then(|s| s.color_group_id);
            let next_cg = group
                .slots
                .get(target_index)
                .filter(|s| !s.pinned)
                .and_then(|s| s.color_group_id);
            slot.color_group_id = match (prev_cg, next_cg) {
                (Some(a), Some(b)) if a == b => Some(a),
                (Some(a), _) if current_idx < target_index => Some(a),
                (_, Some(b)) if current_idx > target_index => Some(b),
                _ => None,
            };
        }
        group.slots.insert(target_index, slot);
        tx.commit()?;
        Ok(())
    }

    pub fn reorder_color_group(
        &mut self,
        group_id: NodeId,
        color_group_id: ColorGroupId,
        target_index: usize,
    ) -> Result<(), WorkspaceError> {
        let mut tx = self.begin_transaction();
        let group = tx
            .draft_root_mut()
            .find_group_mut(group_id)
            .ok_or(WorkspaceError::GroupNotFound(group_id))?;
        if group.find_color_group(color_group_id).is_none() {
            return Err(WorkspaceError::ColorGroupNotFound(color_group_id));
        }
        let pinned_count = group.pinned_count();
        let mut group_slots = Vec::new();
        let mut remaining = Vec::with_capacity(group.slots.len());
        let mut first_old_idx = None;
        for (idx, slot) in group.slots.drain(..).enumerate() {
            if !slot.pinned && slot.color_group_id == Some(color_group_id) {
                if first_old_idx.is_none() {
                    first_old_idx = Some(idx);
                }
                group_slots.push(slot);
            } else {
                remaining.push(slot);
            }
        }
        if group_slots.is_empty() {
            group.slots = remaining;
            return Err(WorkspaceError::ColorGroupNotFound(color_group_id));
        }

        let mut insert_at = target_index.clamp(pinned_count, remaining.len());
        if insert_at > pinned_count && insert_at < remaining.len() {
            let left_cg = remaining[insert_at - 1].color_group_id;
            let right_cg = remaining[insert_at].color_group_id;
            if let (Some(lc), Some(rc)) = (left_cg, right_cg) {
                if lc == rc {
                    let old_idx = first_old_idx.unwrap_or(insert_at);
                    if old_idx < target_index {
                        while insert_at < remaining.len()
                            && remaining[insert_at].color_group_id == Some(lc)
                        {
                            insert_at += 1;
                        }
                    } else {
                        while insert_at > pinned_count
                            && remaining[insert_at - 1].color_group_id == Some(lc)
                        {
                            insert_at -= 1;
                        }
                    }
                }
            }
        }

        let mut new_slots = Vec::with_capacity(remaining.len() + group_slots.len());
        new_slots.extend(remaining.drain(..insert_at));
        new_slots.extend(group_slots);
        new_slots.extend(remaining);
        group.slots = new_slots;
        tx.commit()?;
        Ok(())
    }

    pub fn split_group(
        &mut self,
        group_id: NodeId,
        direction: SplitDirection,
        new_content_id: ContentId,
    ) -> Result<(NodeId, SlotId, Vec<WorkspaceLifecycleEvent>), WorkspaceError> {
        let mut tx = self.begin_transaction();
        let new_group_id = tx.ids_mut().next_node_id();
        let new_slot_id = tx.ids_mut().next_slot_id();
        let new_split_id = tx.ids_mut().next_node_id();
        let new_group = LayoutNode::TabGroup(TabGroupNode::new(
            new_group_id,
            vec![TabSlot::page(new_slot_id, new_content_id)],
        ));

        let replaced = replace_group_with_split(
            tx.draft_root_mut(),
            group_id,
            new_split_id,
            direction,
            new_group,
        );
        if !replaced {
            return Err(WorkspaceError::GroupNotFound(group_id));
        }

        tx.set_focused_group(new_group_id);
        tx.mark_exit_zoom();
        tx.record_topology_undo(TopologyChangeKind::Split);
        let commit = tx.commit()?;
        Ok((new_group_id, new_slot_id, commit.events))
    }

    pub fn dock_tab_within_window(
        &mut self,
        slot_id: SlotId,
        target_group_id: NodeId,
        target_index: Option<usize>,
    ) -> Result<Vec<WorkspaceLifecycleEvent>, WorkspaceError> {
        let source_group_id = self
            .root
            .find_slot_group(slot_id)
            .ok_or(WorkspaceError::SlotNotFound(slot_id))?;
        if self.root.find_group(target_group_id).is_none() {
            return Err(WorkspaceError::GroupNotFound(target_group_id));
        }

        self.validate_nested_target(source_group_id, slot_id, target_group_id)?;

        if source_group_id == target_group_id {
            if let Some(idx) = target_index {
                self.reorder_tab(target_group_id, slot_id, idx)?;
            }
            return Ok(Vec::new());
        }

        let window_id = self.window_id;
        let close_order = self.policy.close_activation_order;
        let mut tx = self.begin_transaction();
        let mut slot =
            remove_slot_from_group(tx.draft_root_mut(), source_group_id, slot_id, close_order)?;
        let mut content_ids = Vec::new();
        slot.collect_content_ids(&mut content_ids);
        let unpinned_by_drag = slot.pinned;
        if unpinned_by_drag {
            slot.pinned = false;
        }

        let target_group = tx
            .draft_root_mut()
            .find_group_mut(target_group_id)
            .ok_or(WorkspaceError::GroupNotFound(target_group_id))?;
        let effective_index = if unpinned_by_drag {
            target_index.map(|idx| {
                idx.max(target_group.pinned_count())
                    .min(target_group.slots.len())
            })
        } else {
            target_index
        };
        insert_slot_respecting_pinned(target_group, slot, effective_index)?;
        target_group.active_slot = Some(slot_id);

        tx.set_focused_group(target_group_id);
        tx.mark_exit_zoom();
        tx.record_topology_undo(TopologyChangeKind::DockWithinWindow);
        if unpinned_by_drag {
            tx.push_event(WorkspaceLifecycleEvent::UnpinnedByDrag {
                slot_id,
                content_ids: content_ids.clone(),
                window_id,
                group_id: target_group_id,
            });
        }
        tx.push_event(WorkspaceLifecycleEvent::MovedWithinWindow {
            slot_id,
            content_ids,
            from_group: source_group_id,
            to_group: target_group_id,
        });
        let commit = tx.commit()?;
        Ok(commit.events)
    }

    pub(crate) fn dock_tab_within_window_no_undo(
        &mut self,
        slot_id: SlotId,
        target_group_id: NodeId,
        target_index: Option<usize>,
    ) -> Result<Vec<WorkspaceLifecycleEvent>, WorkspaceError> {
        let source_group_id = self
            .root
            .find_slot_group(slot_id)
            .ok_or(WorkspaceError::SlotNotFound(slot_id))?;
        if self.root.find_group(target_group_id).is_none() {
            return Err(WorkspaceError::GroupNotFound(target_group_id));
        }
        self.validate_nested_target(source_group_id, slot_id, target_group_id)?;
        if source_group_id == target_group_id {
            if let Some(idx) = target_index {
                self.reorder_tab(target_group_id, slot_id, idx)?;
            }
            return Ok(Vec::new());
        }

        let window_id = self.window_id;
        let close_order = self.policy.close_activation_order;
        let mut tx = self.begin_transaction();
        let mut slot =
            remove_slot_from_group(tx.draft_root_mut(), source_group_id, slot_id, close_order)?;
        let mut content_ids = Vec::new();
        slot.collect_content_ids(&mut content_ids);
        let unpinned_by_drag = slot.pinned;
        if unpinned_by_drag {
            slot.pinned = false;
        }

        let target_group = tx
            .draft_root_mut()
            .find_group_mut(target_group_id)
            .ok_or(WorkspaceError::GroupNotFound(target_group_id))?;
        let effective_index = if unpinned_by_drag {
            target_index.map(|idx| {
                idx.max(target_group.pinned_count())
                    .min(target_group.slots.len())
            })
        } else {
            target_index
        };
        insert_slot_respecting_pinned(target_group, slot, effective_index)?;
        target_group.active_slot = Some(slot_id);

        tx.set_focused_group(target_group_id);
        tx.mark_exit_zoom();
        if unpinned_by_drag {
            tx.push_event(WorkspaceLifecycleEvent::UnpinnedByDrag {
                slot_id,
                content_ids: content_ids.clone(),
                window_id,
                group_id: target_group_id,
            });
        }
        tx.push_event(WorkspaceLifecycleEvent::MovedWithinWindow {
            slot_id,
            content_ids,
            from_group: source_group_id,
            to_group: target_group_id,
        });
        let commit = tx.commit()?;
        Ok(commit.events)
    }

    pub(crate) fn record_external_topology_undo(
        &mut self,
        before_root: LayoutNode,
        before_focused_group_id: NodeId,
        kind: TopologyChangeKind,
    ) {
        self.undo_stack.push(TopologySnapshot {
            root: before_root,
            focused_group_id: before_focused_group_id,
            kind,
        });
    }

    pub fn dock_tab_as_split(
        &mut self,
        slot_id: SlotId,
        target_group_id: NodeId,
        direction: SplitDirection,
    ) -> Result<(NodeId, Vec<WorkspaceLifecycleEvent>), WorkspaceError> {
        let source_group_id = self
            .root
            .find_slot_group(slot_id)
            .ok_or(WorkspaceError::SlotNotFound(slot_id))?;
        if self.root.find_group(target_group_id).is_none() {
            return Err(WorkspaceError::GroupNotFound(target_group_id));
        }
        self.validate_nested_target(source_group_id, slot_id, target_group_id)?;

        if source_group_id == target_group_id {
            if let Some(g) = self.root.find_group(source_group_id) {
                if g.slots.len() <= 1 {
                    return Err(WorkspaceError::EmptyRoot);
                }
            }
        }

        let window_id = self.window_id;
        let close_order = self.policy.close_activation_order;
        let mut tx = self.begin_transaction();
        let mut slot =
            remove_slot_from_group(tx.draft_root_mut(), source_group_id, slot_id, close_order)?;
        let mut content_ids = Vec::new();
        slot.collect_content_ids(&mut content_ids);
        let unpinned_by_drag = slot.pinned;
        if unpinned_by_drag {
            slot.pinned = false;
        }

        let new_group_id = tx.ids_mut().next_node_id();
        let new_split_id = tx.ids_mut().next_node_id();
        let new_group = LayoutNode::TabGroup(TabGroupNode::new(new_group_id, vec![slot]));

        let replaced = replace_group_with_split(
            tx.draft_root_mut(),
            target_group_id,
            new_split_id,
            direction,
            new_group,
        );
        if !replaced {
            return Err(WorkspaceError::GroupNotFound(target_group_id));
        }

        tx.set_focused_group(new_group_id);
        tx.mark_exit_zoom();
        tx.record_topology_undo(TopologyChangeKind::DockWithinWindow);
        if unpinned_by_drag {
            tx.push_event(WorkspaceLifecycleEvent::UnpinnedByDrag {
                slot_id,
                content_ids: content_ids.clone(),
                window_id,
                group_id: new_group_id,
            });
        }
        tx.push_event(WorkspaceLifecycleEvent::MovedWithinWindow {
            slot_id,
            content_ids,
            from_group: source_group_id,
            to_group: new_group_id,
        });
        let commit = tx.commit()?;
        Ok((new_group_id, commit.events))
    }

    pub fn move_active_tab_to_adjacent(
        &mut self,
        direction: SplitDirection,
    ) -> Result<Vec<WorkspaceLifecycleEvent>, WorkspaceError> {
        let source_group_id = self.focused_group_id;
        let active_slot = self
            .root
            .find_group(source_group_id)
            .and_then(|g| g.active_slot)
            .ok_or(WorkspaceError::GroupNotFound(source_group_id))?;

        if let Some(adjacent_group_id) = self.find_adjacent_group(source_group_id, direction) {
            self.dock_tab_within_window(active_slot, adjacent_group_id, None)
        } else {
            let (_, events) = self.dock_tab_as_split(active_slot, source_group_id, direction)?;
            Ok(events)
        }
    }

    pub fn preview_split_weights(
        &self,
        split_id: NodeId,
        divider_index: usize,
        delta: f64,
    ) -> Result<Vec<f64>, WorkspaceError> {
        if !delta.is_finite() {
            return Err(WorkspaceError::InvalidRatio { ratio: delta });
        }
        let split = self
            .root
            .find_split(split_id)
            .ok_or(WorkspaceError::SplitNotFound(split_id))?;
        compute_adjusted_pair_weights(
            &split.weights,
            divider_index,
            delta,
            self.policy.min_split_ratio,
            self.policy.max_split_ratio,
        )
    }

    pub fn commit_split_weights(
        &mut self,
        split_id: NodeId,
        divider_index: usize,
        delta: f64,
    ) -> Result<Vec<WorkspaceLifecycleEvent>, WorkspaceError> {
        let adjusted = self.preview_split_weights(split_id, divider_index, delta)?;
        let mut tx = self.begin_transaction();
        let split = tx
            .draft_root_mut()
            .find_split_mut(split_id)
            .ok_or(WorkspaceError::SplitNotFound(split_id))?;
        split.weights = adjusted;
        tx.record_topology_undo(TopologyChangeKind::ResizeCommit);
        let commit = tx.commit()?;
        Ok(commit.events)
    }

    pub fn detach_tab_for_transfer(
        &mut self,
        slot_id: SlotId,
    ) -> Result<(TabSlot, Vec<WorkspaceLifecycleEvent>, bool), WorkspaceError> {
        let source_group_id = self
            .root
            .find_slot_group(slot_id)
            .ok_or(WorkspaceError::SlotNotFound(slot_id))?;
        let close_order = self.policy.close_activation_order;

        if !self.root.has_leaf_page_other_than(slot_id) {
            let slot = self
                .root
                .find_group(source_group_id)
                .and_then(|g| g.slots.iter().find(|s| s.id == slot_id))
                .cloned()
                .ok_or(WorkspaceError::SlotNotFound(slot_id))?;
            let mut content_ids = Vec::new();
            slot.collect_content_ids(&mut content_ids);
            let event = WorkspaceLifecycleEvent::DetachedForTransfer {
                slot_id,
                content_ids,
                from_window: self.window_id,
                from_group: source_group_id,
            };
            return Ok((slot, vec![event], true));
        }

        let from_window = self.window_id;
        let mut tx = self.begin_transaction();
        let detached =
            remove_slot_from_group(tx.draft_root_mut(), source_group_id, slot_id, close_order)?;
        let mut content_ids = Vec::new();
        detached.collect_content_ids(&mut content_ids);
        tx.mark_exit_zoom();
        tx.push_event(WorkspaceLifecycleEvent::DetachedForTransfer {
            slot_id,
            content_ids,
            from_window,
            from_group: source_group_id,
        });
        let commit = tx.commit()?;
        Ok((detached, commit.events, false))
    }

    pub fn detach_color_group_for_transfer(
        &mut self,
        group_id: NodeId,
        color_group_id: ColorGroupId,
    ) -> Result<
        (
            TabColorGroup,
            Vec<TabSlot>,
            Vec<WorkspaceLifecycleEvent>,
            bool,
        ),
        WorkspaceError,
    > {
        let group = self
            .root
            .find_group(group_id)
            .ok_or(WorkspaceError::GroupNotFound(group_id))?;
        let color_group = group
            .find_color_group(color_group_id)
            .cloned()
            .ok_or(WorkspaceError::ColorGroupNotFound(color_group_id))?;
        let slot_ids = group.color_group_slot_ids(color_group_id);
        if slot_ids.is_empty() {
            return Err(WorkspaceError::ColorGroupNotFound(color_group_id));
        }

        let mut probe_root = self.root.clone();
        let close_order = self.policy.close_activation_order;
        let mut probe_slots = Vec::with_capacity(slot_ids.len());
        let mut events = Vec::with_capacity(slot_ids.len());
        for &sid in &slot_ids {
            let slot = remove_slot_from_group(&mut probe_root, group_id, sid, close_order)?;
            let mut content_ids = Vec::new();
            slot.collect_content_ids(&mut content_ids);
            events.push(WorkspaceLifecycleEvent::DetachedForTransfer {
                slot_id: sid,
                content_ids,
                from_window: self.window_id,
                from_group: group_id,
            });
            probe_slots.push(slot);
        }
        if normalize_tree(probe_root, &self.policy).is_none() {
            return Ok((color_group, probe_slots, events, true));
        }

        let mut tx = self.begin_transaction();
        let mut detached_slots = Vec::with_capacity(slot_ids.len());
        for &sid in &slot_ids {
            let slot = remove_slot_from_group(tx.draft_root_mut(), group_id, sid, close_order)?;
            detached_slots.push(slot);
        }
        if let Some(g) = tx.draft_root_mut().find_group_mut(group_id) {
            g.color_groups.retain(|cg| cg.id != color_group_id);
        }
        tx.mark_exit_zoom();
        for ev in events {
            tx.push_event(ev);
        }
        let commit = tx.commit()?;
        Ok((color_group, detached_slots, commit.events, false))
    }

    pub fn attach_color_group_from_transfer(
        &mut self,
        mut color_group: TabColorGroup,
        mut slots: Vec<TabSlot>,
        target_group_id: NodeId,
        target_index: Option<usize>,
    ) -> Result<Vec<WorkspaceLifecycleEvent>, WorkspaceError> {
        if slots.is_empty() {
            return Ok(Vec::new());
        }
        let to_window = self.window_id;
        let mut tx = self.begin_transaction();
        tx.mutate(|root, ids| ids.sync_from_tree(root));
        let new_cg_id = tx.ids_mut().next_color_group_id();
        color_group.id = new_cg_id;
        let mut events = Vec::with_capacity(slots.len());
        let mut reserved_slot_ids: std::collections::HashSet<SlotId> =
            std::collections::HashSet::new();
        for slot in &mut slots {
            slot.pinned = false;
            slot.color_group_id = Some(new_cg_id);
            if tx.draft_root().contains_slot(slot.id) || reserved_slot_ids.contains(&slot.id) {
                slot.id = tx.ids_mut().next_slot_id();
            } else {
                tx.ids_mut().observe_slot_id(slot.id);
            }
            reserved_slot_ids.insert(slot.id);
            remap_slot_subtree_ids(slot, tx.ids_mut());
        }
        let last_slot_id = slots.last().map(|s| s.id);
        let target_group = tx
            .draft_root_mut()
            .find_group_mut(target_group_id)
            .ok_or(WorkspaceError::GroupNotFound(target_group_id))?;
        let pinned_count = target_group.pinned_count();
        let insert_at = target_index
            .unwrap_or(target_group.slots.len())
            .clamp(pinned_count, target_group.slots.len());
        target_group.color_groups.push(color_group);
        for (offset, slot) in slots.into_iter().enumerate() {
            let sid = slot.id;
            let content_ids = slot.leaf_content_ids();
            target_group.slots.insert(insert_at + offset, slot);
            events.push(WorkspaceLifecycleEvent::AttachedFromTransfer {
                slot_id: sid,
                content_ids,
                to_window,
                to_group: target_group_id,
            });
        }
        if let Some(active) = last_slot_id {
            target_group.active_slot = Some(active);
        }
        tx.mutate(|root, ids| ids.sync_from_tree(root));
        tx.set_focused_group(target_group_id);
        tx.mark_exit_zoom();
        for ev in events {
            tx.push_event(ev);
        }
        let commit = tx.commit()?;
        Ok(commit.events)
    }

    pub fn attach_tab_from_transfer(
        &mut self,
        mut slot: TabSlot,
        target_group_id: NodeId,
        target_index: Option<usize>,
    ) -> Result<Vec<WorkspaceLifecycleEvent>, WorkspaceError> {
        let content_ids = slot.leaf_content_ids();
        let unpinned_by_drag = slot.pinned;
        if unpinned_by_drag {
            slot.pinned = false;
        }
        slot.color_group_id = None;

        let to_window = self.window_id;
        let mut tx = self.begin_transaction();
        tx.mutate(|root, ids| ids.sync_from_tree(root));
        if tx.draft_root().contains_slot(slot.id) {
            slot.id = tx.ids_mut().next_slot_id();
        } else {
            tx.ids_mut().observe_slot_id(slot.id);
        }
        remap_slot_subtree_ids(&mut slot, tx.ids_mut());
        let slot_id = slot.id;

        let target_group = tx
            .draft_root_mut()
            .find_group_mut(target_group_id)
            .ok_or(WorkspaceError::GroupNotFound(target_group_id))?;
        let effective_index = if unpinned_by_drag {
            target_index.map(|idx| {
                idx.max(target_group.pinned_count())
                    .min(target_group.slots.len())
            })
        } else {
            target_index
        };
        insert_slot_respecting_pinned(target_group, slot, effective_index)?;
        target_group.active_slot = Some(slot_id);
        tx.mutate(|root, ids| ids.sync_from_tree(root));

        tx.set_focused_group(target_group_id);
        tx.mark_exit_zoom();
        if unpinned_by_drag {
            tx.push_event(WorkspaceLifecycleEvent::UnpinnedByDrag {
                slot_id,
                content_ids: content_ids.clone(),
                window_id: to_window,
                group_id: target_group_id,
            });
        }
        tx.push_event(WorkspaceLifecycleEvent::AttachedFromTransfer {
            slot_id,
            content_ids,
            to_window,
            to_group: target_group_id,
        });
        let commit = tx.commit()?;
        Ok(commit.events)
    }

    pub fn attach_slot_as_split(
        &mut self,
        mut slot: TabSlot,
        target_group_id: NodeId,
        direction: SplitDirection,
    ) -> Result<(NodeId, SlotId, Vec<WorkspaceLifecycleEvent>), WorkspaceError> {
        let content_ids = slot.leaf_content_ids();
        let unpinned_by_drag = slot.pinned;
        if unpinned_by_drag {
            slot.pinned = false;
        }
        slot.color_group_id = None;

        let to_window = self.window_id;
        let mut tx = self.begin_transaction();
        tx.mutate(|root, ids| ids.sync_from_tree(root));
        if tx.draft_root().contains_slot(slot.id) {
            slot.id = tx.ids_mut().next_slot_id();
        } else {
            tx.ids_mut().observe_slot_id(slot.id);
        }
        remap_slot_subtree_ids(&mut slot, tx.ids_mut());
        let attached_slot_id = slot.id;
        let new_group_id = tx.ids_mut().next_node_id();
        let new_split_id = tx.ids_mut().next_node_id();
        let new_leaf = LayoutNode::TabGroup(TabGroupNode::new(new_group_id, vec![slot]));
        let replaced = replace_group_with_split(
            tx.draft_root_mut(),
            target_group_id,
            new_split_id,
            direction,
            new_leaf,
        );
        if !replaced {
            return Err(WorkspaceError::GroupNotFound(target_group_id));
        }
        tx.mutate(|root, ids| ids.sync_from_tree(root));
        tx.set_focused_group(new_group_id);
        tx.mark_exit_zoom();
        if unpinned_by_drag {
            tx.push_event(WorkspaceLifecycleEvent::UnpinnedByDrag {
                slot_id: attached_slot_id,
                content_ids: content_ids.clone(),
                window_id: to_window,
                group_id: new_group_id,
            });
        }
        tx.push_event(WorkspaceLifecycleEvent::AttachedFromTransfer {
            slot_id: attached_slot_id,
            content_ids,
            to_window,
            to_group: new_group_id,
        });
        let commit = tx.commit()?;
        Ok((new_group_id, attached_slot_id, commit.events))
    }

    pub fn attach_color_group_as_split(
        &mut self,
        mut color_group: TabColorGroup,
        mut slots: Vec<TabSlot>,
        target_group_id: NodeId,
        direction: SplitDirection,
    ) -> Result<(NodeId, SlotId, Vec<WorkspaceLifecycleEvent>), WorkspaceError> {
        let to_window = self.window_id;
        let mut tx = self.begin_transaction();
        tx.mutate(|root, ids| ids.sync_from_tree(root));
        let new_group_id = tx.ids_mut().next_node_id();
        let new_split_id = tx.ids_mut().next_node_id();
        let new_cg_id = tx.ids_mut().next_color_group_id();
        color_group.id = new_cg_id;
        let mut events = Vec::with_capacity(slots.len());
        let mut reserved_slot_ids: std::collections::HashSet<SlotId> =
            std::collections::HashSet::new();
        for slot in &mut slots {
            slot.pinned = false;
            slot.color_group_id = Some(new_cg_id);
            if tx.draft_root().contains_slot(slot.id) || reserved_slot_ids.contains(&slot.id) {
                slot.id = tx.ids_mut().next_slot_id();
            } else {
                tx.ids_mut().observe_slot_id(slot.id);
            }
            reserved_slot_ids.insert(slot.id);
            remap_slot_subtree_ids(slot, tx.ids_mut());
            events.push(WorkspaceLifecycleEvent::AttachedFromTransfer {
                slot_id: slot.id,
                content_ids: slot.leaf_content_ids(),
                to_window,
                to_group: new_group_id,
            });
        }
        let first_slot_id = slots
            .first()
            .map(|s| s.id)
            .ok_or(WorkspaceError::EmptyRoot)?;
        let mut new_group_node = TabGroupNode::new(new_group_id, slots);
        new_group_node.color_groups.push(color_group);
        let new_leaf = LayoutNode::TabGroup(new_group_node);
        let replaced = replace_group_with_split(
            tx.draft_root_mut(),
            target_group_id,
            new_split_id,
            direction,
            new_leaf,
        );
        if !replaced {
            return Err(WorkspaceError::GroupNotFound(target_group_id));
        }
        tx.mutate(|root, ids| ids.sync_from_tree(root));
        tx.set_focused_group(new_group_id);
        tx.mark_exit_zoom();
        for ev in events {
            tx.push_event(ev);
        }
        let commit = tx.commit()?;
        Ok((new_group_id, first_slot_id, commit.events))
    }

    pub fn attach_tab_group_flattened_from_transfer(
        &mut self,
        mut source_group: TabGroupNode,
        target_group_id: NodeId,
        target_index: Option<usize>,
    ) -> Result<(SlotId, Vec<WorkspaceLifecycleEvent>), WorkspaceError> {
        if source_group.slots.is_empty() {
            return Err(WorkspaceError::EmptyRoot);
        }
        let to_window = self.window_id;
        let mut tx = self.begin_transaction();
        tx.mutate(|root, ids| ids.sync_from_tree(root));

        let mut color_group_map: std::collections::HashMap<ColorGroupId, ColorGroupId> =
            std::collections::HashMap::new();
        for cg in &mut source_group.color_groups {
            let new_cg_id = tx.ids_mut().next_color_group_id();
            color_group_map.insert(cg.id, new_cg_id);
            cg.id = new_cg_id;
        }

        let old_active = source_group.active_slot;
        let mut new_active = None;
        let mut events = Vec::with_capacity(source_group.slots.len());
        let mut reserved_slot_ids: std::collections::HashSet<SlotId> =
            std::collections::HashSet::new();

        for slot in &mut source_group.slots {
            let old_sid = slot.id;
            let unpinned_by_drag = slot.pinned;
            if unpinned_by_drag {
                slot.pinned = false;
            }
            if let Some(old_cg_id) = slot.color_group_id {
                slot.color_group_id = color_group_map.get(&old_cg_id).copied();
            }
            if tx.draft_root().contains_slot(slot.id) || reserved_slot_ids.contains(&slot.id) {
                slot.id = tx.ids_mut().next_slot_id();
            } else {
                tx.ids_mut().observe_slot_id(slot.id);
            }
            reserved_slot_ids.insert(slot.id);
            remap_slot_subtree_ids(slot, tx.ids_mut());
            if old_active == Some(old_sid) {
                new_active = Some(slot.id);
            }
            let content_ids = slot.leaf_content_ids();
            if unpinned_by_drag {
                events.push(WorkspaceLifecycleEvent::UnpinnedByDrag {
                    slot_id: slot.id,
                    content_ids: content_ids.clone(),
                    window_id: to_window,
                    group_id: target_group_id,
                });
            }
            events.push(WorkspaceLifecycleEvent::AttachedFromTransfer {
                slot_id: slot.id,
                content_ids,
                to_window,
                to_group: target_group_id,
            });
        }

        let active_slot_id = new_active
            .or_else(|| source_group.slots.last().map(|s| s.id))
            .ok_or(WorkspaceError::EmptyRoot)?;

        let target_group = tx
            .draft_root_mut()
            .find_group_mut(target_group_id)
            .ok_or(WorkspaceError::GroupNotFound(target_group_id))?;
        let pinned_count = target_group.pinned_count();
        let insert_at = target_index
            .unwrap_or(target_group.slots.len())
            .clamp(pinned_count, target_group.slots.len());
        target_group.color_groups.extend(source_group.color_groups);
        for (offset, slot) in source_group.slots.into_iter().enumerate() {
            target_group.slots.insert(insert_at + offset, slot);
        }
        target_group.active_slot = Some(active_slot_id);

        tx.mutate(|root, ids| ids.sync_from_tree(root));
        tx.set_focused_group(target_group_id);
        tx.mark_exit_zoom();
        for ev in events {
            tx.push_event(ev);
        }
        let commit = tx.commit()?;
        Ok((active_slot_id, commit.events))
    }

    pub fn attach_subtree_as_split(
        &mut self,
        mut subtree: LayoutNode,
        target_group_id: NodeId,
        direction: SplitDirection,
    ) -> Result<(NodeId, SlotId, Vec<WorkspaceLifecycleEvent>), WorkspaceError> {
        let to_window = self.window_id;
        let mut tx = self.begin_transaction();
        tx.mutate(|root, ids| ids.sync_from_tree(root));
        remap_subtree_ids(&mut subtree, tx.ids_mut());

        let mut events = Vec::new();
        unpin_and_collect_transfer_events(&mut subtree, to_window, &mut events);

        let focused_group_id = subtree.first_group_id().ok_or(WorkspaceError::EmptyRoot)?;
        let active_slot_id = subtree
            .find_group(focused_group_id)
            .and_then(|g| g.active_slot.or_else(|| g.slots.first().map(|s| s.id)))
            .ok_or(WorkspaceError::EmptyRoot)?;

        let new_split_id = tx.ids_mut().next_node_id();
        let replaced = replace_group_with_split(
            tx.draft_root_mut(),
            target_group_id,
            new_split_id,
            direction,
            subtree,
        );
        if !replaced {
            return Err(WorkspaceError::GroupNotFound(target_group_id));
        }

        tx.mutate(|root, ids| ids.sync_from_tree(root));
        tx.set_focused_group(focused_group_id);
        tx.mark_exit_zoom();
        for ev in events {
            tx.push_event(ev);
        }
        let commit = tx.commit()?;
        Ok((focused_group_id, active_slot_id, commit.events))
    }

    pub fn attach_slot_as_nested(
        &mut self,
        mut slot: TabSlot,
        target_group_id: NodeId,
        target_slot_id: SlotId,
    ) -> Result<(SlotId, Vec<WorkspaceLifecycleEvent>), WorkspaceError> {
        if !self.policy.allow_nested_workbench {
            return Err(WorkspaceError::NestedWorkbenchDisabled);
        }
        let content_ids = slot.leaf_content_ids();
        let unpinned_by_drag = slot.pinned;
        if unpinned_by_drag {
            slot.pinned = false;
        }
        slot.color_group_id = None;

        let to_window = self.window_id;
        let mut tx = self.begin_transaction();
        tx.mutate(|root, ids| ids.sync_from_tree(root));
        if tx.draft_root().contains_slot(slot.id) {
            slot.id = tx.ids_mut().next_slot_id();
        } else {
            tx.ids_mut().observe_slot_id(slot.id);
        }
        remap_slot_subtree_ids(&mut slot, tx.ids_mut());
        let incoming_slot_id = slot.id;

        let anchor_is_nested = tx
            .draft_root()
            .find_group(target_group_id)
            .ok_or(WorkspaceError::GroupNotFound(target_group_id))?
            .find_slot(target_slot_id)
            .map(|s| matches!(s.kind, TabSlotKind::Nested(_)))
            .ok_or(WorkspaceError::SlotNotFound(target_slot_id))?;

        let result_nested_slot_id = if anchor_is_nested {
            let target_group = tx
                .draft_root_mut()
                .find_group_mut(target_group_id)
                .ok_or(WorkspaceError::GroupNotFound(target_group_id))?;
            let anchor_slot = target_group
                .find_slot_mut(target_slot_id)
                .ok_or(WorkspaceError::SlotNotFound(target_slot_id))?;
            if let TabSlotKind::Nested(sub) = &mut anchor_slot.kind {
                let first_inner_gid = sub.first_group_id().ok_or(WorkspaceError::EmptyRoot)?;
                let inner_group = sub
                    .find_group_mut(first_inner_gid)
                    .ok_or(WorkspaceError::GroupNotFound(first_inner_gid))?;
                insert_slot_respecting_pinned(inner_group, slot, None)?;
                inner_group.active_slot = Some(incoming_slot_id);
            }
            target_group.active_slot = Some(target_slot_id);
            target_slot_id
        } else {
            let inner_group_id = tx.ids_mut().next_node_id();
            let outer_nested_slot_id = tx.ids_mut().next_slot_id();
            let target_group = tx
                .draft_root_mut()
                .find_group_mut(target_group_id)
                .ok_or(WorkspaceError::GroupNotFound(target_group_id))?;
            let anchor_idx = target_group
                .slot_index(target_slot_id)
                .ok_or(WorkspaceError::SlotNotFound(target_slot_id))?;
            let mut anchor_slot = target_group.slots.remove(anchor_idx);
            let preserve_pinned = anchor_slot.pinned;
            let preserve_cg = anchor_slot.color_group_id;
            anchor_slot.pinned = false;
            anchor_slot.color_group_id = None;
            let mut inner_group = TabGroupNode::new(inner_group_id, vec![anchor_slot, slot]);
            inner_group.active_slot = Some(incoming_slot_id);
            let mut nested_slot = TabSlot::nested(
                outer_nested_slot_id,
                LayoutNode::TabGroup(inner_group),
                None,
            );
            nested_slot.pinned = preserve_pinned;
            nested_slot.color_group_id = if preserve_pinned { None } else { preserve_cg };
            target_group.slots.insert(anchor_idx, nested_slot);
            target_group.enforce_pinned_partition();
            target_group.active_slot = Some(outer_nested_slot_id);
            outer_nested_slot_id
        };

        tx.mutate(|root, ids| ids.sync_from_tree(root));
        tx.set_focused_group(target_group_id);
        tx.mark_exit_zoom();
        if unpinned_by_drag {
            tx.push_event(WorkspaceLifecycleEvent::UnpinnedByDrag {
                slot_id: incoming_slot_id,
                content_ids: content_ids.clone(),
                window_id: to_window,
                group_id: target_group_id,
            });
        }
        tx.push_event(WorkspaceLifecycleEvent::AttachedFromTransfer {
            slot_id: incoming_slot_id,
            content_ids,
            to_window,
            to_group: target_group_id,
        });
        let commit = tx.commit()?;
        Ok((result_nested_slot_id, commit.events))
    }

    pub fn close_tab<H, F>(
        &mut self,
        group_id: NodeId,
        slot_id: SlotId,
        hook: &mut H,
        mut default_content_factory: F,
    ) -> Result<CloseTabOutcome, WorkspaceError>
    where
        H: BeforeCloseHook,
        F: FnMut() -> ContentId,
    {
        let group = self
            .root
            .find_group(group_id)
            .ok_or(WorkspaceError::GroupNotFound(group_id))?;
        let tab_index = group
            .slot_index(slot_id)
            .ok_or(WorkspaceError::SlotNotFound(slot_id))?;
        let closed_slot = group.slots[tab_index].clone();
        let mut content_ids = Vec::new();
        closed_slot.collect_content_ids(&mut content_ids);

        let ctx = BeforeCloseContext {
            window_id: self.window_id,
            group_id,
            slot_id,
            content_ids: content_ids.clone(),
            reason: CloseReason::SingleTab,
        };
        if hook.before_close(&ctx) == CloseDecision::Cancel {
            return Ok(CloseTabOutcome::Cancelled { slot_id });
        }

        let close_order = self.policy.close_activation_order;
        let would_empty_window = !self.root.has_leaf_page_other_than(slot_id);

        if would_empty_window {
            match self.policy.last_tab_policy(self.is_main_window) {
                LastTabPolicy::PreventClose => {
                    return Ok(CloseTabOutcome::PreventedLastTab { slot_id });
                }
                LastTabPolicy::CloseWindow => {
                    return Ok(CloseTabOutcome::CloseWindowRequested {
                        closed_slot_id: slot_id,
                        events: vec![WorkspaceLifecycleEvent::Closed {
                            slot_id,
                            content_ids,
                            from_group: group_id,
                            tab_index,
                            closed_slot: Some(closed_slot),
                        }],
                    });
                }
                LastTabPolicy::ReplaceWithDefault => {
                    let replacement_content = default_content_factory();
                    let mut tx = self.begin_transaction();
                    let replacement_slot_id = tx.ids_mut().next_slot_id();
                    let group = tx
                        .draft_root_mut()
                        .find_group_mut(group_id)
                        .ok_or(WorkspaceError::GroupNotFound(group_id))?;
                    let idx = group
                        .slot_index(slot_id)
                        .ok_or(WorkspaceError::SlotNotFound(slot_id))?;
                    group.slots[idx] = TabSlot::page(replacement_slot_id, replacement_content);
                    group.active_slot = Some(replacement_slot_id);
                    tx.push_event(WorkspaceLifecycleEvent::Closed {
                        slot_id,
                        content_ids,
                        from_group: group_id,
                        tab_index,
                        closed_slot: Some(closed_slot),
                    });
                    let commit = tx.commit()?;
                    return Ok(CloseTabOutcome::ReplacedWithDefault {
                        closed_slot_id: slot_id,
                        replacement_slot_id,
                        events: commit.events,
                    });
                }
            }
        }

        let group_will_empty = self
            .root
            .find_group(group_id)
            .is_some_and(|g| g.slots.len() == 1);
        let zoomed_is_closing_group = self.zoomed_group_id == Some(group_id) && group_will_empty;

        let mut tx = self.begin_transaction();
        let _ = remove_slot_from_group(tx.draft_root_mut(), group_id, slot_id, close_order)?;
        if group_will_empty {
            tx.record_topology_undo(TopologyChangeKind::Merge);
        }
        if zoomed_is_closing_group {
            tx.mark_exit_zoom();
        }
        tx.push_event(WorkspaceLifecycleEvent::Closed {
            slot_id,
            content_ids,
            from_group: group_id,
            tab_index,
            closed_slot: Some(closed_slot),
        });
        let commit = tx.commit()?;
        Ok(CloseTabOutcome::Closed {
            closed_slot_id: slot_id,
            events: commit.events,
        })
    }

    pub fn batch_close_tabs<H: BeforeCloseHook>(
        &mut self,
        group_id: NodeId,
        anchor_slot_id: SlotId,
        scope: BatchCloseScope,
        hook: &mut H,
    ) -> Result<Vec<WorkspaceLifecycleEvent>, WorkspaceError> {
        let group = self
            .root
            .find_group(group_id)
            .ok_or(WorkspaceError::GroupNotFound(group_id))?;
        let anchor_idx = group
            .slot_index(anchor_slot_id)
            .ok_or(WorkspaceError::SlotNotFound(anchor_slot_id))?;

        let reason = match scope {
            BatchCloseScope::ToLeft => CloseReason::BatchLeft,
            BatchCloseScope::ToRight => CloseReason::BatchRight,
            BatchCloseScope::Others => CloseReason::BatchOthers,
        };

        let mut candidates: Vec<(SlotId, usize, TabSlot, Vec<ContentId>)> = Vec::new();
        for (idx, slot) in group.slots.iter().enumerate() {
            if slot.pinned || idx == anchor_idx {
                continue;
            }
            let in_scope = match scope {
                BatchCloseScope::ToLeft => idx < anchor_idx,
                BatchCloseScope::ToRight => idx > anchor_idx,
                BatchCloseScope::Others => idx != anchor_idx,
            };
            if !in_scope {
                continue;
            }
            let mut content_ids = Vec::new();
            slot.collect_content_ids(&mut content_ids);
            let ctx = BeforeCloseContext {
                window_id: self.window_id,
                group_id,
                slot_id: slot.id,
                content_ids: content_ids.clone(),
                reason,
            };
            if hook.before_close(&ctx) == CloseDecision::Allow {
                candidates.push((slot.id, idx, slot.clone(), content_ids));
            }
        }

        if candidates.is_empty() {
            return Ok(Vec::new());
        }

        let mut tx = self.begin_transaction();
        let group = tx
            .draft_root_mut()
            .find_group_mut(group_id)
            .ok_or(WorkspaceError::GroupNotFound(group_id))?;
        let closing_ids: std::collections::HashSet<SlotId> =
            candidates.iter().map(|(sid, _, _, _)| *sid).collect();
        let active_was_closed = group
            .active_slot
            .is_some_and(|active| closing_ids.contains(&active));
        group.slots.retain(|s| !closing_ids.contains(&s.id));
        if active_was_closed {
            group.active_slot = Some(anchor_slot_id);
        }
        for (sid, tab_index, closed_slot, content_ids) in candidates {
            tx.push_event(WorkspaceLifecycleEvent::Closed {
                slot_id: sid,
                content_ids,
                from_group: group_id,
                tab_index,
                closed_slot: Some(closed_slot),
            });
        }
        let commit = tx.commit()?;
        Ok(commit.events)
    }

    pub fn clone_tab<P: CloneProvider>(
        &mut self,
        group_id: NodeId,
        slot_id: SlotId,
        target_group_id: Option<NodeId>,
        provider: &mut P,
    ) -> Result<(CloneOutcome, Vec<WorkspaceLifecycleEvent>), WorkspaceError> {
        let dest_group_id = target_group_id.unwrap_or(group_id);
        if self.root.find_group(dest_group_id).is_none() {
            return Err(WorkspaceError::GroupNotFound(dest_group_id));
        }

        let source_slot = self
            .root
            .find_group(group_id)
            .ok_or(WorkspaceError::GroupNotFound(group_id))?
            .find_slot(slot_id)
            .ok_or(WorkspaceError::SlotNotFound(slot_id))?
            .clone();

        match source_slot.kind {
            TabSlotKind::Page(content_id) => {
                if provider.is_singleton(content_id) {
                    let events = if dest_group_id != group_id {
                        self.dock_tab_within_window(slot_id, dest_group_id, None)?
                    } else {
                        Vec::new()
                    };
                    return Ok((
                        CloneOutcome::FallbackToMoveSingleton {
                            slot_id,
                            content_id,
                        },
                        events,
                    ));
                }

                let new_content_id = provider.clone_content(content_id);
                let mut tx = self.begin_transaction();
                let new_slot_id = tx.ids_mut().next_slot_id();
                let cloned_slot = TabSlot {
                    id: new_slot_id,
                    pinned: false,
                    custom_title: source_slot.custom_title.clone(),
                    color_group_id: if dest_group_id == group_id {
                        source_slot.color_group_id
                    } else {
                        None
                    },
                    kind: TabSlotKind::Page(new_content_id),
                };

                let dest_group = tx
                    .draft_root_mut()
                    .find_group_mut(dest_group_id)
                    .ok_or(WorkspaceError::GroupNotFound(dest_group_id))?;
                if dest_group_id == group_id {
                    let insert_after = dest_group
                        .slot_index(slot_id)
                        .map(|i| (i + 1).max(dest_group.pinned_count()))
                        .unwrap_or(dest_group.slots.len());
                    dest_group.slots.insert(insert_after, cloned_slot);
                } else {
                    dest_group.slots.push(cloned_slot);
                }
                dest_group.active_slot = Some(new_slot_id);
                tx.set_focused_group(dest_group_id);
                let commit = tx.commit()?;
                Ok((
                    CloneOutcome::Cloned {
                        new_slot_id,
                        new_content_ids: vec![new_content_id],
                    },
                    commit.events,
                ))
            }
            TabSlotKind::Nested(subtree) => {
                let policy = self.policy.clone();
                let mut tx = self.begin_transaction();
                let mut new_content_ids = Vec::new();
                let Some(raw_cloned_sub) = clone_layout_filtering_singletons(
                    &subtree,
                    tx.ids_mut(),
                    provider,
                    &mut new_content_ids,
                ) else {
                    return Ok((CloneOutcome::RejectedAllSingletons { slot_id }, Vec::new()));
                };

                let Some(norm_cloned_sub) = normalize_tree(raw_cloned_sub, &policy) else {
                    return Ok((CloneOutcome::RejectedAllSingletons { slot_id }, Vec::new()));
                };

                let mut new_slot_id = tx.ids_mut().next_slot_id();
                let should_unwrap =
                    policy.auto_unwrap_single_nested && source_slot.custom_title.is_none();
                let cloned_slot = if should_unwrap {
                    if let LayoutNode::TabGroup(inner) = &norm_cloned_sub {
                        if inner.slots.len() == 1
                            && matches!(inner.slots[0].kind, TabSlotKind::Page(_))
                        {
                            let mut unwrapped = inner.slots[0].clone();
                            unwrapped.pinned = false;
                            new_slot_id = unwrapped.id;
                            unwrapped
                        } else {
                            TabSlot {
                                id: new_slot_id,
                                pinned: false,
                                custom_title: source_slot.custom_title.clone(),
                                color_group_id: None,
                                kind: TabSlotKind::Nested(Box::new(norm_cloned_sub)),
                            }
                        }
                    } else {
                        TabSlot {
                            id: new_slot_id,
                            pinned: false,
                            custom_title: source_slot.custom_title.clone(),
                            color_group_id: None,
                            kind: TabSlotKind::Nested(Box::new(norm_cloned_sub)),
                        }
                    }
                } else {
                    TabSlot {
                        id: new_slot_id,
                        pinned: false,
                        custom_title: source_slot.custom_title.clone(),
                        color_group_id: None,
                        kind: TabSlotKind::Nested(Box::new(norm_cloned_sub)),
                    }
                };

                let dest_group = tx
                    .draft_root_mut()
                    .find_group_mut(dest_group_id)
                    .ok_or(WorkspaceError::GroupNotFound(dest_group_id))?;
                if dest_group_id == group_id {
                    let insert_after = dest_group
                        .slot_index(slot_id)
                        .map(|i| (i + 1).max(dest_group.pinned_count()))
                        .unwrap_or(dest_group.slots.len());
                    dest_group.slots.insert(insert_after, cloned_slot);
                } else {
                    dest_group.slots.push(cloned_slot);
                }
                dest_group.active_slot = Some(new_slot_id);
                tx.set_focused_group(dest_group_id);
                let commit = tx.commit()?;
                Ok((
                    CloneOutcome::Cloned {
                        new_slot_id,
                        new_content_ids,
                    },
                    commit.events,
                ))
            }
        }
    }

    pub fn undo_topology(&mut self) -> Result<(), WorkspaceError> {
        let prev = self
            .undo_stack
            .undo(self.root.clone(), self.focused_group_id)
            .ok_or(WorkspaceError::NothingToUndo)?;
        self.root = prev.root;
        self.focused_group_id = prev.focused_group_id;
        self.zoomed_group_id = None;
        self.ids.sync_from_tree(&self.root);
        Ok(())
    }

    pub fn redo_topology(&mut self) -> Result<(), WorkspaceError> {
        let next = self
            .undo_stack
            .redo(self.root.clone(), self.focused_group_id)
            .ok_or(WorkspaceError::NothingToRedo)?;
        self.root = next.root;
        self.focused_group_id = next.focused_group_id;
        self.zoomed_group_id = None;
        self.ids.sync_from_tree(&self.root);
        Ok(())
    }

    fn validate_nested_target(
        &self,
        source_group_id: NodeId,
        slot_id: SlotId,
        target_group_id: NodeId,
    ) -> Result<(), WorkspaceError> {
        let slot = self
            .root
            .find_group(source_group_id)
            .and_then(|g| g.find_slot(slot_id))
            .ok_or(WorkspaceError::SlotNotFound(slot_id))?;
        if let TabSlotKind::Nested(sub) = &slot.kind {
            if sub.contains_node(target_group_id) {
                return Err(WorkspaceError::CyclicNesting { slot_id });
            }
            let target_depth = self
                .root
                .group_nesting_depth(target_group_id)
                .ok_or(WorkspaceError::GroupNotFound(target_group_id))?;
            let attempted_depth = target_depth + 1 + sub.max_nesting_depth();
            if attempted_depth > self.policy.max_nesting_depth {
                return Err(WorkspaceError::MaxNestingDepthExceeded {
                    max_depth: self.policy.max_nesting_depth,
                    attempted_depth,
                });
            }
        }
        Ok(())
    }

    fn find_adjacent_group(
        &self,
        from_group_id: NodeId,
        direction: SplitDirection,
    ) -> Option<NodeId> {
        let bounds = self.root.top_level_group_bounds();
        let src = bounds
            .iter()
            .find(|(gid, _)| *gid == from_group_id)
            .map(|(_, r)| *r)?;

        let mut best: Option<(NodeId, f64, f64)> = None;
        for &(cand_id, cand) in &bounds {
            if cand_id == from_group_id {
                continue;
            }
            let Some((primary_gap, ortho_penalty)) = directional_distance(src, cand, direction)
            else {
                continue;
            };
            let is_better = match best {
                None => true,
                Some((_, best_gap, best_ortho)) => {
                    primary_gap < best_gap - 1e-6
                        || ((primary_gap - best_gap).abs() <= 1e-6 && ortho_penalty < best_ortho)
                }
            };
            if is_better {
                best = Some((cand_id, primary_gap, ortho_penalty));
            }
        }
        best.map(|(gid, _, _)| gid)
    }
}

fn directional_distance(
    src: NormalizedRect,
    cand: NormalizedRect,
    direction: SplitDirection,
) -> Option<(f64, f64)> {
    if !src.x.is_finite()
        || !src.y.is_finite()
        || !src.w.is_finite()
        || !src.h.is_finite()
        || !cand.x.is_finite()
        || !cand.y.is_finite()
        || !cand.w.is_finite()
        || !cand.h.is_finite()
    {
        return None;
    }
    const EPS: f64 = 1e-6;
    match direction {
        SplitDirection::Right => {
            let gap = cand.x - (src.x + src.w);
            if gap < -EPS {
                return None;
            }
            let overlap = (src.y + src.h).min(cand.y + cand.h) - src.y.max(cand.y);
            let ortho = if overlap > EPS {
                (src.center_y() - cand.center_y()).abs()
            } else {
                10.0 + (src.center_y() - cand.center_y()).abs()
            };
            Some((gap.max(0.0), ortho))
        }
        SplitDirection::Left => {
            let gap = src.x - (cand.x + cand.w);
            if gap < -EPS {
                return None;
            }
            let overlap = (src.y + src.h).min(cand.y + cand.h) - src.y.max(cand.y);
            let ortho = if overlap > EPS {
                (src.center_y() - cand.center_y()).abs()
            } else {
                10.0 + (src.center_y() - cand.center_y()).abs()
            };
            Some((gap.max(0.0), ortho))
        }
        SplitDirection::Down => {
            let gap = cand.y - (src.y + src.h);
            if gap < -EPS {
                return None;
            }
            let overlap = (src.x + src.w).min(cand.x + cand.w) - src.x.max(cand.x);
            let ortho = if overlap > EPS {
                (src.center_x() - cand.center_x()).abs()
            } else {
                10.0 + (src.center_x() - cand.center_x()).abs()
            };
            Some((gap.max(0.0), ortho))
        }
        SplitDirection::Up => {
            let gap = src.y - (cand.y + cand.h);
            if gap < -EPS {
                return None;
            }
            let overlap = (src.x + src.w).min(cand.x + cand.w) - src.x.max(cand.x);
            let ortho = if overlap > EPS {
                (src.center_x() - cand.center_x()).abs()
            } else {
                10.0 + (src.center_x() - cand.center_x()).abs()
            };
            Some((gap.max(0.0), ortho))
        }
    }
}

fn compute_adjusted_pair_weights(
    weights: &[f64],
    divider_index: usize,
    delta: f64,
    min_ratio: f64,
    max_ratio: f64,
) -> Result<Vec<f64>, WorkspaceError> {
    let Some(next_index) = divider_index.checked_add(1) else {
        return Err(WorkspaceError::IndexOutOfBounds {
            index: divider_index,
            len: weights.len().saturating_sub(1),
        });
    };
    if next_index >= weights.len() {
        return Err(WorkspaceError::IndexOutOfBounds {
            index: divider_index,
            len: weights.len().saturating_sub(1),
        });
    }
    if !delta.is_finite() {
        return Err(WorkspaceError::InvalidWeight {
            split_id: NodeId::new(0),
            index: divider_index,
            weight: delta,
        });
    }
    let mut updated = weights.to_vec();
    let left = updated[divider_index];
    let right = updated[next_index];
    let pair_sum = left + right;
    if !left.is_finite() || !right.is_finite() || !pair_sum.is_finite() || pair_sum <= 0.0 {
        return Err(WorkspaceError::InvalidWeight {
            split_id: NodeId::new(0),
            index: divider_index,
            weight: pair_sum,
        });
    }
    let safe_min = if min_ratio.is_finite() {
        min_ratio.clamp(0.01, 0.49)
    } else {
        0.01
    };
    let safe_max = if max_ratio.is_finite() {
        max_ratio.clamp(0.51, 0.99)
    } else {
        0.99
    };
    let desired_ratio = (left + delta) / pair_sum;
    if !desired_ratio.is_finite() {
        return Err(WorkspaceError::InvalidWeight {
            split_id: NodeId::new(0),
            index: divider_index,
            weight: desired_ratio,
        });
    }
    let clamped_ratio = desired_ratio.clamp(safe_min, safe_max);
    let new_left = pair_sum * clamped_ratio;
    let new_right = pair_sum - new_left;
    if !new_left.is_finite() || !new_right.is_finite() || new_left <= 0.0 || new_right <= 0.0 {
        return Err(WorkspaceError::InvalidWeight {
            split_id: NodeId::new(0),
            index: divider_index,
            weight: new_left,
        });
    }
    updated[divider_index] = new_left;
    updated[next_index] = new_right;
    Ok(updated)
}

fn unpin_and_collect_transfer_events(
    node: &mut LayoutNode,
    to_window: WindowId,
    events: &mut Vec<WorkspaceLifecycleEvent>,
) {
    match node {
        LayoutNode::TabGroup(group) => {
            let gid = group.id;
            for slot in &mut group.slots {
                let content_ids = slot.leaf_content_ids();
                if slot.pinned {
                    slot.pinned = false;
                    events.push(WorkspaceLifecycleEvent::UnpinnedByDrag {
                        slot_id: slot.id,
                        content_ids: content_ids.clone(),
                        window_id: to_window,
                        group_id: gid,
                    });
                }
                events.push(WorkspaceLifecycleEvent::AttachedFromTransfer {
                    slot_id: slot.id,
                    content_ids,
                    to_window,
                    to_group: gid,
                });
                if let TabSlotKind::Nested(sub) = &mut slot.kind {
                    unpin_and_collect_transfer_events(sub, to_window, events);
                }
            }
        }
        LayoutNode::Split(split) => {
            for child in &mut split.children {
                unpin_and_collect_transfer_events(child, to_window, events);
            }
        }
    }
}

fn remove_slot_from_group(
    root: &mut LayoutNode,
    group_id: NodeId,
    slot_id: SlotId,
    order: CloseActivationOrder,
) -> Result<TabSlot, WorkspaceError> {
    let group = root
        .find_group_mut(group_id)
        .ok_or(WorkspaceError::GroupNotFound(group_id))?;
    let idx = group
        .slot_index(slot_id)
        .ok_or(WorkspaceError::SlotNotFound(slot_id))?;
    let was_active = group.active_slot == Some(slot_id);
    let removed = group.slots.remove(idx);

    if group.slots.is_empty() {
        group.active_slot = None;
    } else if was_active {
        let next_idx = match order {
            CloseActivationOrder::PreviousSibling => idx.saturating_sub(1),
            CloseActivationOrder::NextSibling => idx.min(group.slots.len() - 1),
        };
        group.active_slot = Some(group.slots[next_idx].id);
    }
    Ok(removed)
}

fn insert_slot_respecting_pinned(
    group: &mut TabGroupNode,
    slot: TabSlot,
    target_index: Option<usize>,
) -> Result<(), WorkspaceError> {
    let pinned_count = group.pinned_count();
    let len = group.slots.len();
    let insert_idx = match target_index {
        None => {
            if slot.pinned {
                pinned_count
            } else {
                len
            }
        }
        Some(idx) => {
            if idx > len {
                return Err(WorkspaceError::IndexOutOfBounds { index: idx, len });
            }
            if slot.pinned && idx > pinned_count {
                return Err(WorkspaceError::PinnedPartitionViolation {
                    slot_id: slot.id,
                    target_index: idx,
                });
            }
            if !slot.pinned && idx < pinned_count {
                return Err(WorkspaceError::PinnedPartitionViolation {
                    slot_id: slot.id,
                    target_index: idx,
                });
            }
            idx
        }
    };
    group.slots.insert(insert_idx, slot);
    Ok(())
}

fn replace_group_with_split(
    node: &mut LayoutNode,
    target_group_id: NodeId,
    new_split_id: NodeId,
    direction: SplitDirection,
    new_sibling: LayoutNode,
) -> bool {
    match node {
        LayoutNode::TabGroup(group) => {
            if group.id == target_group_id {
                let placeholder = LayoutNode::TabGroup(TabGroupNode {
                    id: NodeId(0),
                    slots: Vec::new(),
                    active_slot: None,
                    color_groups: Vec::new(),
                });
                let existing = std::mem::replace(node, placeholder);
                let children = if direction.inserts_before() {
                    vec![new_sibling, existing]
                } else {
                    vec![existing, new_sibling]
                };
                *node = LayoutNode::Split(SplitNode::new_equal(
                    new_split_id,
                    direction.orientation(),
                    children,
                ));
                return true;
            }
            let target_slot_idx = group.slots.iter().position(|slot| match &slot.kind {
                TabSlotKind::Page(_) => false,
                TabSlotKind::Nested(sub) => sub.contains_node(target_group_id),
            });
            if let Some(idx) = target_slot_idx {
                if let TabSlotKind::Nested(sub) = &mut group.slots[idx].kind {
                    return replace_group_with_split(
                        sub,
                        target_group_id,
                        new_split_id,
                        direction,
                        new_sibling,
                    );
                }
            }
            false
        }
        LayoutNode::Split(split) => {
            let target_child_idx = split
                .children
                .iter()
                .position(|c| c.contains_node(target_group_id));
            if let Some(idx) = target_child_idx {
                return replace_group_with_split(
                    &mut split.children[idx],
                    target_group_id,
                    new_split_id,
                    direction,
                    new_sibling,
                );
            }
            false
        }
    }
}

fn clone_layout_filtering_singletons<P: CloneProvider>(
    node: &LayoutNode,
    ids: &mut IdGenerator,
    provider: &mut P,
    out_content_ids: &mut Vec<ContentId>,
) -> Option<LayoutNode> {
    match node {
        LayoutNode::TabGroup(group) => {
            let new_group_id = ids.next_node_id();
            let mut cloned_slots = Vec::new();
            let mut new_active = None;
            for slot in &group.slots {
                let cloned_kind = match &slot.kind {
                    TabSlotKind::Page(cid) => {
                        if provider.is_singleton(*cid) {
                            continue;
                        }
                        let cloned_cid = provider.clone_content(*cid);
                        out_content_ids.push(cloned_cid);
                        TabSlotKind::Page(cloned_cid)
                    }
                    TabSlotKind::Nested(sub) => {
                        let Some(cloned_sub) =
                            clone_layout_filtering_singletons(sub, ids, provider, out_content_ids)
                        else {
                            continue;
                        };
                        TabSlotKind::Nested(Box::new(cloned_sub))
                    }
                };
                let new_slot_id = ids.next_slot_id();
                if group.active_slot == Some(slot.id) {
                    new_active = Some(new_slot_id);
                }
                cloned_slots.push(TabSlot {
                    id: new_slot_id,
                    pinned: slot.pinned,
                    custom_title: slot.custom_title.clone(),
                    color_group_id: None,
                    kind: cloned_kind,
                });
            }
            if cloned_slots.is_empty() {
                return None;
            }
            let active_slot = new_active.or_else(|| cloned_slots.first().map(|s| s.id));
            Some(LayoutNode::TabGroup(TabGroupNode {
                id: new_group_id,
                slots: cloned_slots,
                active_slot,
                color_groups: Vec::new(),
            }))
        }
        LayoutNode::Split(split) => {
            let new_split_id = ids.next_node_id();
            let mut children = Vec::new();
            let mut weights = Vec::new();
            for (child, &w) in split.children.iter().zip(split.weights.iter()) {
                if let Some(cloned_child) =
                    clone_layout_filtering_singletons(child, ids, provider, out_content_ids)
                {
                    children.push(cloned_child);
                    weights.push(w);
                }
            }
            if children.is_empty() {
                return None;
            }
            Some(LayoutNode::Split(SplitNode {
                id: new_split_id,
                orientation: split.orientation,
                children,
                weights,
            }))
        }
    }
}
