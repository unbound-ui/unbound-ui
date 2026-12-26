use serde::{Deserialize, Serialize};

use crate::id::{NodeId, SlotId};
use crate::tree::SplitDirection;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum BatchCloseScope {
    ToLeft,
    ToRight,
    Others,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum WorkspaceCommand {
    FocusDirection(SplitDirection),
    SplitGroup {
        group_id: Option<NodeId>,
        direction: SplitDirection,
    },
    MoveActiveTabToAdjacent {
        direction: SplitDirection,
    },
    AdjustSplitWeight {
        split_id: NodeId,
        divider_index: usize,
        delta: f64,
    },
    ToggleZoom(Option<NodeId>),
    CloseActiveTab,
    CloseTab {
        group_id: NodeId,
        slot_id: SlotId,
    },
    BatchCloseTabs {
        group_id: NodeId,
        anchor_slot_id: SlotId,
        scope: BatchCloseScope,
    },
    RestoreLastClosed,
    UndoTopology,
    RedoTopology,
    ToggleVerticalTabs,
    ToggleVerticalStripPinned,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum EscCancelStep {
    CancelActiveDrag,
    CloseTopPopup,
    DismissWindowOverlay,
    ExitPaneZoom,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct EscCancelContext {
    pub has_active_drag: bool,
    pub has_open_popup: bool,
    pub has_window_overlay: bool,
    pub has_pane_zoom: bool,
}

impl EscCancelStep {
    pub const fn resolve(ctx: &EscCancelContext) -> Option<Self> {
        if ctx.has_active_drag {
            Some(Self::CancelActiveDrag)
        } else if ctx.has_open_popup {
            Some(Self::CloseTopPopup)
        } else if ctx.has_window_overlay {
            Some(Self::DismissWindowOverlay)
        } else if ctx.has_pane_zoom {
            Some(Self::ExitPaneZoom)
        } else {
            None
        }
    }
}
