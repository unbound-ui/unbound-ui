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
pub mod focus;
pub mod hit;
pub mod keymap;
pub mod pointer;
pub mod router;
pub mod shortcut;
pub mod shortcut_display;

pub use commands::{
    CommandId, CommandMeta, CommandRegistry, CommandSource, ConflictSeverity, DefaultBinding,
    EffectiveBinding, KeymapOverrideEntry, KeymapOverrideKind, KeymapOverrides, ShortcutConflict,
    ShortcutContextFrame, ShortcutContextStack, builtin_commands, contexts_overlap,
    detect_conflicts, is_forbidden_global_left_click, should_isolate_for_text_input,
};
pub use cursor::{
    CURSOR_ANGLE_BUCKETS, CURSOR_ANGLE_STEP_DEG, CursorKind, CursorSource, CursorStack,
    CustomCursorId, RotatedCursorKind, quantize_cursor_angle_5deg, quantize_cursor_dpr,
};
pub use dnd::{DragOver, DragPayload, PayloadArena};
pub use focus::{
    ActivationPolicy, DEFAULT_LAST_FOCUSED_CAPACITY, DefaultActionPolicy, EscapePolicy, F6Result,
    FocusCause, FocusChanged, FocusConfig, FocusId, FocusKey, FocusManager, FocusNode, FocusScope,
    FocusTrapEntry, FocusTrapLevel, FocusTree, FocusVisualPolicy, FocusVisualState,
    KeyCapturePolicy, ReturnFocusEntry, RovingActivation, RovingKey, RovingOrientation,
    RovingPolicy, ScopeId, TabNavigationMode, TextInputMode,
};
pub use hit::{
    ClipRect, DEBUG_LAYER, HitRegion, PORTAL_LAYER, ResizeEdge, Shape, UI_LAYER, pick, pick_index,
    pick_stack, point_in_obb, point_in_polygon, point_in_rotated_rect, resize_edge,
    rounded_rect_sdf, superellipse_rect_sdf,
};
pub use keymap::{KeyBinding, KeyChord, KeyName, Keymap};
pub use pointer::{Buttons, PointerButton, PointerConfig, PointerEvent, PointerState};
pub use router::Router;
pub use shortcut::{
    DragDirection, InputChord, InputKey, InputSequence, ModifierKey, MouseButton, ShortcutBinding,
    ShortcutEngine, ShortcutInputEvent, ShortcutMatch, TriggerConfig, TriggerPhase, WheelDirection,
};
pub use shortcut_display::{
    KeyCapTokenIr, KeyDisplayDialect, ShortcutBranchIr, ShortcutDisplaySpec, ShortcutParseError,
    ShortcutStepIr, normalize_key_label, parse_shortcut_str,
};
