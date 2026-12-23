//! 载体无关的历史记录面板子模块（`HistoryPanel`）。
//!
//! 本模块遵循四件套契约（零磁盘 I/O、零默认占领壳层、零下游业务枚举耦合）：
//! - [`model`]：域名无关的只读历史树投影与可见行展平；
//! - [`adapter`]：基于 `TopologyUndoStack::undo_entries` / `redo_entries` 的只读适配器；
//! - [`state`]：[`HistoryPanelMode`] 双形态、悬浮安全区钳制、虚拟滚动窗口与 `dataset_epoch` 防 Ghost；
//! - [`event`]：[`HistoryPanelEvent`]、确定性动作键编解码器与纯函数归约器；
//! - [`view`]：[`render_history_panel_view`] 声明式视图渲染器（显式声明 `ScrollPersistence`）。

pub mod adapter;
pub mod event;
pub mod model;
pub mod state;
pub mod view;

#[cfg(test)]
mod tests;

pub use adapter::{TOPOLOGY_HISTORY_DOMAIN_ID, topology_undo_to_history_snapshot};
pub use event::{
    HISTORY_CLEAR_KEY, HISTORY_CLEAR_SEARCH_KEY, HISTORY_CLOSE_KEY, HISTORY_COLLAPSE_ALL_KEY,
    HISTORY_EXPAND_ALL_KEY, HISTORY_LOCATE_CURRENT_KEY, HISTORY_REDO_KEY, HISTORY_TOGGLE_MODE_KEY,
    HISTORY_UNDO_KEY, HistoryPanelActionDecoder, HistoryPanelEvent, apply_history_panel_event,
    decode_action_key, encode_action_key, history_node_id_payload, move_history_selection,
};
pub use model::{
    HistoryBadge, HistoryBadgeTone, HistoryFlatRow, HistoryNodeId, HistoryNodeProjection,
    HistoryTreeSnapshot,
};
pub use state::{
    DEFAULT_FLOATING_MARGIN, DEFAULT_FLOATING_PANEL_HEIGHT, DEFAULT_FLOATING_PANEL_WIDTH,
    DEFAULT_HISTORY_OVERSCAN_ROWS, DEFAULT_HISTORY_ROW_HEIGHT, FloatingOffset,
    FloatingPlacementConfig, HistoryPanelMode, HistoryPanelViewState, SafeInsets, ViewportSize,
    VirtualScrollConfig, VirtualWindow, clamp_floating_offset, compute_virtual_window,
};
pub use view::{
    HistoryPanelViewConfig, render_history_panel_view, render_history_panel_view_synced,
};
