pub mod action;
pub mod assert;
pub mod bridge;
pub mod gesture;
pub mod log;
pub mod pixel;
pub mod query;
pub mod replay;
pub mod session;
pub mod snapshot;
pub mod theme_verify;
pub mod view;
pub mod wait;

pub use action::SemanticAction;
pub use assert::{Assertion, AssertionFailure, BoundsExpect};
pub use bridge::{AgentBridge, AgentBridgeHandle, AgentReply, AgentRequest, srgb8};
pub use gesture::{
    DEFAULT_GESTURE_LEASE_TIMEOUT_MS, DockCandidateSnapshot, DragDiagnosticsSnapshot,
    DragModifiersSnapshot, DragWindowSummary, DropNegotiationSnapshot, GestureCancelReason,
    GestureLeaseState, GestureLeaseVerdict, GesturePointerButton, SemanticAnchor,
    SemanticAnchorTarget, StagedGestureAction, resolve_anchor_point, resolve_outside_window_point,
    resolve_target_in_view,
};
pub use log::{ActionLog, RecordedEvent, RecordedStep};
pub use pixel::{
    CapturedFrame, OffscreenPixelSource, PixelSource, build_golden_backdrop_primitives,
};
pub use query::{
    AgentCommandBinding, NodePredicate, NodeQuery, SpatialRelation, discover_command_shortcuts,
};
pub use replay::{
    MinimalReproduction, ctl_script_of_events, minimize_failing_events, minimize_failing_steps,
    rust_regression_skeleton_of_events, script_of,
};
pub use session::{ActionError, AgentSession};
pub use snapshot::{SemanticsEntry, SessionSnapshot, SnapshotError};
pub use theme_verify::{OffscreenThemeVerifyBackend, register_offscreen_theme_verify_visual};
pub use view::{AgentView, NodeSnapshot, TreeSnapshot};
pub use wait::{WaitCondition, WaitTimeout};

pub use accesskit::Role;
pub use unbound_a11y::{A11yAction, A11yNode, Semantics};
