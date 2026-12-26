mod manager;
mod nav;
mod spatial;
mod tree;
mod types;

#[cfg(test)]
mod tests;

pub use manager::{FocusManager, find_xy_focus_candidate};
pub use nav::{
    NavAction, NavOutcome, NavState, NavTopology, SCROLL_AXIS_SCALE, ScrollAxis, TreeNavContext,
    TreeNavOp, VirtualCollectionKind, step_nav, step_nav_spatial_2d, step_nav_with_custom,
};
pub use spatial::{
    Spatial2D, Spatial2DConfig, SpatialNeighbors, SpatialNode, find_spatial_2d_candidate,
    find_spatial_2d_candidate_by_vector,
};
pub use tree::FocusTree;
pub use types::{
    ActivationPolicy, DEFAULT_LAST_FOCUSED_CAPACITY, DefaultActionPolicy,
    DirectionalNavigationMode, EscapePolicy, F6Result, FocusCause, FocusChanged, FocusConfig,
    FocusDirection, FocusId, FocusKey, FocusNode, FocusScope, FocusTrap, FocusTrapEntry,
    FocusTrapLevel, FocusVisualPolicy, FocusVisualState, InputSourceKind, KeyCapturePolicy,
    ReturnFocus, ReturnFocusEntry, ReturnFocusOutcome, RovingActivation, RovingKey,
    RovingOrientation, RovingPolicy, ScopeId, TabNavigationMode, TextInputMode, derive_focus_id,
    derive_item_id, derive_scope_id,
};
