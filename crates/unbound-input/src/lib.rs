//! 输入管线。
//!
//! 本 crate 对应四级漏斗：浮层 → UI 树 → 四叉树粗筛 →
//! 解析精测。它自身不持有任何几何数据：调用方传入由布局树、画布索引和
//! Portal 浮层构建的扁平 [`HitRegion`] 列表，本 crate 确定性地回答
//! “谁拥有该坐标点”。
//!
//!
//! 确定性至关重要，因为同一次拾取同时驱动三个消费方——
//! 点击目标、悬停高亮与光标样式——三者绝不能产生分歧。
//!

#![forbid(unsafe_op_in_unsafe_fn)]

pub mod commands;
pub mod cursor;
pub mod dnd;
pub mod exploded;
pub mod focus;
pub mod hit;
pub mod ime;
pub mod keymap;
pub mod pointer;
pub mod router;
pub mod routing_pipeline;
pub mod shortcut;
pub mod shortcut_display;

pub use commands::{
    BuiltinCommandGroup, CommandId, CommandMeta, CommandRegistry, CommandSource, ConflictSeverity,
    DefaultBinding, EffectiveBinding, FocusKeyExemption, KeymapOverrideEntry, KeymapOverrideKind,
    KeymapOverrides, PointerTargetContext, ReservedFocusKeyError, ShortcutConflict,
    ShortcutContextFrame, ShortcutContextStack, builtin_commands, check_reserved_focus_key,
    contexts_overlap, detect_conflicts, is_forbidden_global_left_click,
    is_forbidden_reserved_focus_key, pointer_target_contexts, should_isolate_for_text_input,
};
pub use cursor::{
    CURSOR_ANGLE_BUCKETS, CURSOR_ANGLE_STEP_DEG, CursorKind, CursorSource, CursorStack,
    CustomCursorId, RotatedCursorKind, quantize_cursor_angle_5deg, quantize_cursor_dpr,
};
pub use dnd::{DragOver, DragPayload, PayloadArena};
pub use exploded::{
    EXPLODED_FOV_Y_DEG, EXPLODED_GRAZING_Z_EPSILON, EXPLODED_LOCKED_PLANE_BUFFER_FACTOR,
    EXPLODED_MAX_INITIAL_STACK_PX, EXPLODED_PAN_LIMIT_FACTOR, EXPLODED_PITCH_MAX_DEG,
    EXPLODED_PITCH_MIN_DEG, EXPLODED_Z_SPACING_DEFAULT_MAX, EXPLODED_Z_SPACING_MAX,
    EXPLODED_Z_SPACING_MIN, EXPLODED_ZOOM_MAX, EXPLODED_ZOOM_MIN, EXPLODED_ZOOM_STEP,
    ExplodedCamera, ExplodedCameraPreset, ExplodedInspectorHit, ExplodedLayerIndex,
    ExplodedPlaneHit, ExplodedProjection, ExplodedRay, ExplodedRaycastResolver, ExplodedRegionHit,
    Vec3, mul_mat4_vec4,
};
pub use focus::{
    ActivationPolicy, DEFAULT_LAST_FOCUSED_CAPACITY, DefaultActionPolicy,
    DirectionalNavigationMode, EscapePolicy, F6Result, FocusCause, FocusChanged, FocusConfig,
    FocusDirection, FocusId, FocusKey, FocusManager, FocusNode, FocusScope, FocusTrap,
    FocusTrapEntry, FocusTrapLevel, FocusTree, FocusVisualPolicy, FocusVisualState,
    InputSourceKind, KeyCapturePolicy, NavAction, NavOutcome, NavState, NavTopology, ReturnFocus,
    ReturnFocusEntry, ReturnFocusOutcome, RovingActivation, RovingKey, RovingOrientation,
    RovingPolicy, SCROLL_AXIS_SCALE, ScopeId, ScrollAxis, Spatial2D, Spatial2DConfig,
    SpatialNeighbors, SpatialNode, TabNavigationMode, TextInputMode, TreeNavContext, TreeNavOp,
    VirtualCollectionKind, derive_focus_id, derive_item_id, derive_scope_id,
    find_spatial_2d_candidate, find_spatial_2d_candidate_by_vector, find_xy_focus_candidate,
    step_nav, step_nav_spatial_2d, step_nav_with_custom,
};
pub use hit::{
    ClipRect, DEBUG_LAYER, HitLayer, HitPolicyFlags, HitRegion, ResizeEdge, Shape, UI_LAYER, pick,
    pick_index, pick_stack, point_in_obb, point_in_polygon, point_in_rotated_rect, resize_edge,
    rounded_rect_sdf, superellipse_rect_sdf,
};
pub use ime::{
    ImeCompositionAction, ImeCompositionInterruptPolicy, ImeCompositionPhase, ImeCompositionState,
    ImeInputEvent, ImePreedit,
};
pub use keymap::{KeyBinding, KeyChord, KeyName, Keymap};
pub use pointer::{Buttons, PointerButton, PointerConfig, PointerEvent, PointerState};
pub use router::Router;
pub use routing_pipeline::{
    InputRoutingPipeline, InputRoutingSnapshot, InputRoutingStage, RoutedKeyKind, RoutingPlan,
    WheelBoundaryPolicy, WheelRoutingPlan, WheelRoutingSnapshot, WheelRoutingStage,
    is_text_edit_protected_key_kind,
};
pub use shortcut::{
    DragDirection, InputChord, InputKey, InputSequence, ModifierKey, MouseButton, ShortcutBinding,
    ShortcutEngine, ShortcutInputEvent, ShortcutMatch, TriggerConfig, TriggerPhase, WheelDirection,
};
pub use shortcut_display::{
    KeyCapTokenIr, KeyDisplayDialect, ShortcutBranchIr, ShortcutDisplaySpec, ShortcutParseError,
    ShortcutStepIr, normalize_key_label, parse_shortcut_str,
};
