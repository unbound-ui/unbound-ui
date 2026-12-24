//! `unbound-workspace`：零 GPU、零平台、零渲染依赖的纯逻辑工作区内核。
//!
//! 提供强类型身份标识、N 路同向展平工作区布局树、五步原子布局事务（`Clone → Mutate → Normalize → Validate → Commit`）、
//! 焦点窗格与 Pane Zoom 视图态、固定标签分区隔离、尾标签与关闭激活策略、标签克隆原语、
//! 多层嵌套工作台约束与冻结基准树停靠模拟器、进程级四态关闭历史栈、多屏会话容错持久化、
//! 进程级拖拽互斥仲裁与开放式多形态载荷、精准生命周期事件、关闭前拦截钩子、单窗拓扑撤销栈、
//! 命令集、四级 `Esc` 取消链及开箱即用策略配置。

pub mod command;
pub mod dock_tree;
pub mod docking;
pub mod drag;
pub mod drag_guard;
pub mod error;
pub mod events;
pub mod history;
pub mod id;
pub mod live_tab_drag;
pub mod page_state;
pub mod persistence;
pub mod policy;
pub mod singleton;
pub mod spaces;
pub mod transaction;
pub mod tree;
pub mod undo;
pub mod workspace;

pub use command::{BatchCloseScope, EscCancelContext, EscCancelStep, WorkspaceCommand};
pub use dock_tree::{
    DEFAULT_DOCK_TREE_MAX_DEPTH, DOCK_TREE_SCHEMA_VERSION, DockTree, DockTreeRepairSummary,
    DockTreeSanitizeConfig, DockTreeValidationError,
};
pub use docking::{
    BaselineHitSnapshot, DEFAULT_HYSTERESIS_MARGIN_DP, DockCandidate, DockCandidateValidity,
    DockEdge, DockError, DockForbidReason, DockSession, DockSessionUpdate,
    DragModifiers as DockDragModifiers, DragSource, EvaluatedDockCandidate, GroupHitSnapshot,
    LayoutRect, LevelBreadcrumb, LevelStep, MAX_HYSTERESIS_MARGIN_DP, MIN_HYSTERESIS_MARGIN_DP,
    NestingAncestor, OsTopmostWindowHint, Point2D, ROOT_EDGE_THRESHOLD_DP, SnapshotLayoutMetrics,
    SnapshotTabWidthMode, TabCardHitSnapshot, WindowHitSnapshot, detect_content_quadrant_edge,
    is_group_visible_in_active_chain, is_nested_inner_page, is_target_inside_nested_body,
    is_within_content_quadrant_hysteresis, simulate_drop, wrap_tree_as_nested,
};
pub use drag::{
    ActiveDragKind, DEFAULT_DOUBLE_CLICK_GUARD_MS, DEFAULT_DRAG_START_THRESHOLD_DP,
    DEFAULT_HOLD_GATE_CHAIN_MS, DEFAULT_HOLD_GATE_CHAIN_WINDOW_MS, DEFAULT_HOLD_GATE_INITIAL_MS,
    DEFAULT_SLOW_DRAG_EDGE_REORDER_RATIO, DEFAULT_SLOW_DRAG_GROUP_DWELL_MS,
    DEFAULT_TAB_HOVER_ACTIVATE_MS, DragConflict, DragEntryKind, DragGatePhase, DragImageData,
    DragModifiers, DragMoveOutcome, DragPathEntry, DragPayload, DragPayloadSummary,
    DragReleaseOutcome, DragSessionArbitrator, DragSourceGate, DragStartSurface, DragTypeId,
    DropAcceptance, DropContext, DropEffect, DropResponse, DropSafetyClass, DropTarget,
    GlobalDragState, HoldGate, SlowDragDropOutcome, SlowDragGroupIntent, SlowDragGroupStateMachine,
    SlowDragHoverTarget, SlowDragTabZone, StandardPayload, TabHoverActivateTimer,
    TabHoverActivated, TabHoverTarget, TabStripMainAxis, VirtualFileDesc, negotiate_drop_target,
    resolve_effective_safety, resolve_file_drop_effect,
};
pub use drag_guard::{
    DEFAULT_GUARD_CHAIN_WINDOW_MS, DEFAULT_GUARD_DESTRUCTIVE_CHAIN_HOLD_MS,
    DEFAULT_GUARD_DESTRUCTIVE_HOLD_MS, DEFAULT_GUARD_DOUBLE_CLICK_EARLY_UNLOCK_DP,
    DEFAULT_GUARD_DRAG_START_DP, DEFAULT_GUARD_EXTERNAL_MUTATING_DWELL_MS,
    DEFAULT_GUARD_EXTERNAL_REVERSIBLE_DWELL_MS, DEFAULT_GUARD_INTENT_DISTANCE_DP,
    DEFAULT_GUARD_INTENT_MS, DEFAULT_GUARD_MUTATING_CHAIN_DWELL_MS,
    DEFAULT_GUARD_MUTATING_DWELL_MS, DEFAULT_GUARD_ORIGIN_CANCEL_RADIUS_DP,
    DEFAULT_GUARD_REORDER_DRAG_START_DP, DEFAULT_GUARD_REORDER_INTENT_MS,
    DEFAULT_GUARD_REVERSIBLE_CHAIN_DWELL_MS, DEFAULT_GUARD_REVERSIBLE_DWELL_MS,
    DragGuardCancelReason, DragGuardConfig, DragGuardPhase, DragGuardPreset, DragGuardProfile,
    DragGuardSession, DragGuardVisualState, DropCommitGrant, DropCommitVerdict, DropTargetId,
    MIN_GUARD_DESTRUCTIVE_CHAIN_HOLD_MS, MIN_GUARD_DESTRUCTIVE_HOLD_MS,
    MIN_GUARD_DOUBLE_CLICK_EARLY_UNLOCK_DP, MIN_GUARD_DRAG_START_DP, MIN_GUARD_INTENT_DISTANCE_DP,
    MIN_GUARD_INTENT_MS, MIN_GUARD_ORIGIN_CANCEL_RADIUS_DP, MIN_GUARD_TARGET_DWELL_MS,
};
pub use error::WorkspaceError;
pub use events::{
    AllowAllCloseHook, BeforeCloseContext, BeforeCloseHook, CloneOutcome, CloneProvider,
    CloseDecision, CloseReason, CloseTabOutcome, WorkspaceLifecycleEvent,
};
pub use history::{
    BatchRestoreItemPlan, ClosedEntry, ClosedTabCapturePolicy, ClosedTabHistory, ClosedTabItem,
    ClosedTabPayload, DEFAULT_CLOSED_HISTORY_LIMIT, ExistingTabLocation, PersistedClosedHistory,
    RestoreAnchor, RestoreContext, RestorePlan, RestoreTarget, resolve_restore_plan,
    resolve_single_item_restore_plan,
};
pub use id::{ColorGroupId, ContentId, IdGenerator, NodeId, SlotId, WindowId};
pub use live_tab_drag::{
    DEFAULT_LIVE_DOCK_DWELL_MS, DEFAULT_LIVE_DOCK_EXIT_HYSTERESIS_DP,
    DEFAULT_TAB_REATTACH_MARGIN_DP, DEFAULT_TEAR_OUT_MIN_SIZE, DEFAULT_TEAR_OUT_SIZE_RATIO,
    GroupMergePreview, LiveDockIndicator, LiveTabDragAction, LiveTabDragError, LiveTabDragPhase,
    LiveTabDragSession, LiveTabDragStartParams, LiveTabDragStep, LiveWindowEntry,
    PREVIEW_DRAGGED_WINDOW_ALPHA, TearOutWindowSizeSpec, compute_tear_out_window_size,
};
pub use page_state::{
    DEFAULT_PAGE_STATE_TTL_MS, DEFAULT_SPARE_POOL_LIMIT, PageStateEntry, PageStateStore,
};
pub use persistence::{
    MIN_VISIBLE_TITLEBAR_HEIGHT, MIN_VISIBLE_TITLEBAR_WIDTH, PrimaryClosePolicy,
    RestoredWindowSession, RestoredWorkspaceSession, SessionRestoreError, SkippedCorruptedPage,
    WORKSPACE_SESSION_SCHEMA_VERSION, WindowGeometrySnapshot, WindowSessionSnapshot, WorkAreaRect,
    WorkspaceSessionSnapshot, clamp_window_to_work_areas, restore_session_tolerant,
};
pub use policy::{
    COLLAPSED_VERTICAL_STRIP_WIDTH_DP, CloseActivationOrder, DEFAULT_VERTICAL_STRIP_WIDTH_DP,
    DragPolicy, LastTabPolicy, MAX_VERTICAL_STRIP_WIDTH_DP, MIN_VERTICAL_STRIP_WIDTH_DP,
    WorkspacePolicy,
};
pub use singleton::{SingletonLocation, SingletonMigrationDecision, resolve_singleton_migration};
pub use spaces::{
    DEFAULT_WARM_SUSPENDED_LRU_CAPACITY, DEFAULT_WORKSPACE_SPACE_NAME, OpenSpaceInNewWindowOutcome,
    RestoredWorkspaceSpaces, SkippedCorruptedSpacePage, SwitchSpaceInPlaceOutcome,
    WORKSPACE_SPACES_SCHEMA_VERSION, WorkspaceHibernationState, WorkspaceIcon, WorkspaceId,
    WorkspaceLifecycleTransition, WorkspaceManager, WorkspaceSpace,
    WorkspaceSpace as NamedWorkspace, WorkspaceSpaceError, WorkspaceSpaceIcon, WorkspaceSpaceId,
    WorkspaceSpaceManager, WorkspaceSpacesSnapshot,
};
pub use transaction::{TransactionCommit, WorkspaceTransaction};
pub use tree::{
    LayoutNode, NormalizedRect, SplitDirection, SplitNode, SplitOrientation, TabColorGroup,
    TabGroupColor, TabGroupNode, TabSlot, TabSlotKind, WEIGHT_SUM_EPSILON,
    find_nearest_surviving_group, normalize_tree, remap_slot_ids, remap_slot_subtree_ids,
    remap_subtree_ids, validate_tree,
};
pub use undo::{
    DEFAULT_TOPOLOGY_UNDO_LIMIT, TopologyChangeKind, TopologySnapshot, TopologyUndoStack,
};
pub use workspace::{WindowLayout, Workspace};

#[cfg(test)]
mod tests;
