use std::fmt;

use serde::{Deserialize, Serialize};

use crate::id::{ColorGroupId, ContentId, NodeId, SlotId};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum WorkspaceError {
    EmptyRoot,
    DuplicateNodeId(NodeId),
    DuplicateSlotId(SlotId),
    DuplicateContentId(ContentId),
    InvalidSplitChildrenCount {
        split_id: NodeId,
        count: usize,
    },
    WeightsLengthMismatch {
        split_id: NodeId,
        children: usize,
        weights: usize,
    },
    InvalidWeight {
        split_id: NodeId,
        index: usize,
        weight: f64,
    },
    InvalidWeightSum {
        split_id: NodeId,
        sum: f64,
    },
    InvalidActiveSlot {
        group_id: NodeId,
        active_slot: Option<SlotId>,
    },
    InvalidPinnedOrder {
        group_id: NodeId,
        slot_id: SlotId,
    },
    GroupNotFound(NodeId),
    SlotNotFound(SlotId),
    SplitNotFound(NodeId),
    IndexOutOfBounds {
        index: usize,
        len: usize,
    },
    PinnedPartitionViolation {
        slot_id: SlotId,
        target_index: usize,
    },
    NestedWorkbenchDisabled,
    MaxNestingDepthExceeded {
        max_depth: usize,
        attempted_depth: usize,
    },
    CyclicNesting {
        slot_id: SlotId,
    },
    InvalidRatio {
        ratio: f64,
    },
    NothingToUndo,
    NothingToRedo,
    DuplicateColorGroupId(ColorGroupId),
    ColorGroupNotFound(ColorGroupId),
    PinnedSlotInColorGroup {
        group_id: NodeId,
        slot_id: SlotId,
        color_group_id: ColorGroupId,
    },
    NonContiguousColorGroup {
        group_id: NodeId,
        color_group_id: ColorGroupId,
    },
    EmptyColorGroupSelection,
}

impl fmt::Display for WorkspaceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyRoot => write!(f, "workspace root cannot be empty"),
            Self::DuplicateNodeId(id) => write!(f, "duplicate node id: {id}"),
            Self::DuplicateSlotId(id) => write!(f, "duplicate slot id: {id}"),
            Self::DuplicateContentId(id) => write!(f, "duplicate content id: {id}"),
            Self::InvalidSplitChildrenCount { split_id, count } => {
                write!(
                    f,
                    "split {split_id} must have at least 2 children, found {count}"
                )
            }
            Self::WeightsLengthMismatch {
                split_id,
                children,
                weights,
            } => {
                write!(
                    f,
                    "split {split_id} has {children} children but {weights} weights"
                )
            }
            Self::InvalidWeight {
                split_id,
                index,
                weight,
            } => {
                write!(
                    f,
                    "split {split_id} has invalid weight {weight} at index {index}"
                )
            }
            Self::InvalidWeightSum { split_id, sum } => {
                write!(f, "split {split_id} weights sum to {sum}, expected 1.0")
            }
            Self::InvalidActiveSlot {
                group_id,
                active_slot,
            } => {
                write!(
                    f,
                    "group {group_id} has invalid active slot: {active_slot:?}"
                )
            }
            Self::InvalidPinnedOrder { group_id, slot_id } => {
                write!(
                    f,
                    "group {group_id} violates pinned partition order at slot {slot_id}"
                )
            }
            Self::GroupNotFound(id) => write!(f, "tab group not found: {id}"),
            Self::SlotNotFound(id) => write!(f, "tab slot not found: {id}"),
            Self::SplitNotFound(id) => write!(f, "split node not found: {id}"),
            Self::IndexOutOfBounds { index, len } => {
                write!(f, "index {index} out of bounds for length {len}")
            }
            Self::PinnedPartitionViolation {
                slot_id,
                target_index,
            } => {
                write!(
                    f,
                    "moving slot {slot_id} to index {target_index} violates pinned partition boundary"
                )
            }
            Self::NestedWorkbenchDisabled => write!(f, "nested workbench is disabled by policy"),
            Self::MaxNestingDepthExceeded {
                max_depth,
                attempted_depth,
            } => {
                write!(
                    f,
                    "nesting depth {attempted_depth} exceeds policy max_nesting_depth {max_depth}"
                )
            }
            Self::CyclicNesting { slot_id } => {
                write!(f, "cyclic nesting detected for slot {slot_id}")
            }
            Self::InvalidRatio { ratio } => write!(f, "invalid split ratio or delta: {ratio}"),
            Self::NothingToUndo => write!(f, "topology undo stack is empty"),
            Self::NothingToRedo => write!(f, "topology redo stack is empty"),
            Self::DuplicateColorGroupId(id) => write!(f, "duplicate color group id: {id}"),
            Self::ColorGroupNotFound(id) => write!(f, "tab color group not found: {id}"),
            Self::PinnedSlotInColorGroup {
                group_id,
                slot_id,
                color_group_id,
            } => {
                write!(
                    f,
                    "pinned slot {slot_id} in group {group_id} cannot belong to color group {color_group_id}"
                )
            }
            Self::NonContiguousColorGroup {
                group_id,
                color_group_id,
            } => {
                write!(
                    f,
                    "color group {color_group_id} in group {group_id} must form a contiguous block"
                )
            }
            Self::EmptyColorGroupSelection => {
                write!(f, "cannot create a color group without unpinned slots")
            }
        }
    }
}

impl std::error::Error for WorkspaceError {}
