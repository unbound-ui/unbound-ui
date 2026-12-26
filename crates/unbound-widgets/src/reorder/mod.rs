pub mod drag;
pub mod keys;
pub mod menu;
pub mod overlay;
pub mod reconcile;

#[cfg(test)]
mod tests;

pub use drag::{
    DragFinish, DragPhase, DragUpdate, DropPlacement, LinearDropPosition,
    REORDER_AUTO_SCROLL_EDGE_DP, REORDER_AUTO_SCROLL_MAX_SPEED_DP_PER_SEC,
    REORDER_DRAG_THRESHOLD_DP, REORDER_DROP_AFTER_RATIO, REORDER_DROP_BEFORE_RATIO,
    REORDER_INSERTION_LINE_THICKNESS_DP, ReorderAutoScrollConfig, ReorderAxis, ReorderDragSession,
    ReorderDropTarget, ReorderMoveDirection, compute_drop_placement,
    compute_drop_placement_in_rect, compute_edge_auto_scroll_delta,
    compute_edge_auto_scroll_velocity,
};
pub use keys::{
    ITEM_KEY_PREFIX, USER_GROUP_PREFIX, USER_SEPARATOR_PREFIX, UserNodeIdAllocator,
    derive_disambiguated_keys, derive_item_key, format_user_group_id, format_user_separator_id,
    is_user_group_id, is_user_node_id, is_user_separator_id, isolate_business_key,
    parse_user_group_seq, parse_user_separator_seq,
};
pub use menu::{
    ReorderMenuAction, ReorderMenuEntry, ReorderMenuLabels, ReorderMenuTargetKind,
    build_reorder_context_menu,
};
pub use overlay::{
    LinearOrderNode, LinearOrderOverlay, PersistedReorderLayout, ReorderLayoutOverlay, ReorderNode,
    UserGroupKind,
};
pub use reconcile::{
    DEFAULT_GROUP_FALLBACK_TITLE, LinearReconcileResult, LinearReconciledNode,
    MAX_USER_NODES_PER_CONTAINER, NAV_MAX_USER_GROUP_DEPTH, ReconcileResult, ReconciledNode,
    SETTINGS_MAX_USER_GROUP_DEPTH, SanitizeConfig, SourceItem, reconcile_hierarchical,
    reconcile_linear, sanitize_linear_overlay, sanitize_reorder_overlay, sanitize_title,
};
