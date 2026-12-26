use serde::{Deserialize, Serialize};

use crate::id::{ContentId, NodeId, SlotId, WindowId};
use crate::tree::TabSlot;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum WorkspaceLifecycleEvent {
    MovedWithinWindow {
        slot_id: SlotId,
        content_ids: Vec<ContentId>,
        from_group: NodeId,
        to_group: NodeId,
    },
    DetachedForTransfer {
        slot_id: SlotId,
        content_ids: Vec<ContentId>,
        from_window: WindowId,
        from_group: NodeId,
    },
    AttachedFromTransfer {
        slot_id: SlotId,
        content_ids: Vec<ContentId>,
        to_window: WindowId,
        to_group: NodeId,
    },
    Closed {
        slot_id: SlotId,
        content_ids: Vec<ContentId>,
        from_group: NodeId,
        #[serde(default)]
        tab_index: usize,
        #[serde(default)]
        closed_slot: Option<TabSlot>,
    },
    UnpinnedByDrag {
        slot_id: SlotId,
        content_ids: Vec<ContentId>,
        window_id: WindowId,
        group_id: NodeId,
    },
    PrunedOrphans {
        content_ids: Vec<ContentId>,
    },
}

impl WorkspaceLifecycleEvent {
    pub const fn is_unpinned_by_drag(&self) -> bool {
        matches!(self, Self::UnpinnedByDrag { .. })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum CloseDecision {
    Allow,
    Cancel,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum CloseReason {
    SingleTab,
    BatchLeft,
    BatchRight,
    BatchOthers,
    CloseGroup,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BeforeCloseContext {
    pub window_id: WindowId,
    pub group_id: NodeId,
    pub slot_id: SlotId,
    pub content_ids: Vec<ContentId>,
    pub reason: CloseReason,
}

pub trait BeforeCloseHook {
    fn before_close(&mut self, ctx: &BeforeCloseContext) -> CloseDecision;
}

impl<F> BeforeCloseHook for F
where
    F: FnMut(&BeforeCloseContext) -> CloseDecision,
{
    fn before_close(&mut self, ctx: &BeforeCloseContext) -> CloseDecision {
        self(ctx)
    }
}

#[derive(Debug, Default, Clone, Copy)]
pub struct AllowAllCloseHook;

impl BeforeCloseHook for AllowAllCloseHook {
    fn before_close(&mut self, _ctx: &BeforeCloseContext) -> CloseDecision {
        CloseDecision::Allow
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum CloseTabOutcome {
    Closed {
        closed_slot_id: SlotId,
        events: Vec<WorkspaceLifecycleEvent>,
    },
    ReplacedWithDefault {
        closed_slot_id: SlotId,
        replacement_slot_id: SlotId,
        events: Vec<WorkspaceLifecycleEvent>,
    },
    CloseWindowRequested {
        closed_slot_id: SlotId,
        events: Vec<WorkspaceLifecycleEvent>,
    },
    Cancelled {
        slot_id: SlotId,
    },
    PreventedLastTab {
        slot_id: SlotId,
    },
}

pub trait CloneProvider {
    fn is_singleton(&self, content_id: ContentId) -> bool;

    fn clone_content(&mut self, content_id: ContentId) -> ContentId;
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum CloneOutcome {
    Cloned {
        new_slot_id: SlotId,
        new_content_ids: Vec<ContentId>,
    },
    FallbackToMoveSingleton {
        slot_id: SlotId,
        content_id: ContentId,
    },
    RejectedAllSingletons {
        slot_id: SlotId,
    },
}
