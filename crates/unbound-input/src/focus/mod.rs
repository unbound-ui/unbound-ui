//! 框架级键盘焦点拓扑与状态机（单一真相源）。
//!
//! 本模块采用帧态 [`FocusTree`]（扁平 Arena，跨帧容量复用 + O(1) 脏跳过）
//! 与每窗口持久 [`FocusManager`]（有界 LRU 作用域记忆、4 级确定性失焦回退链、
//! `Tab`/`F6`/`Roving` 遍历、作用域焦点陷阱、`ReturnFocusEntry` 恢复栈与
//! `ActiveDescendant` 虚拟活动后代真源）双层分离架构。
//!
//! 全模块零控件与零渲染依赖，使 `unbound-input` 保持位于 `unbound-widgets` 之下。

mod manager;
mod nav;
mod tree;
mod types;

#[cfg(test)]
mod tests;

pub use manager::FocusManager;
pub use nav::{
    NavAction, NavOutcome, NavState, NavTopology, TreeNavContext, TreeNavOp,
    VirtualCollectionKind, step_nav, step_nav_with_custom,
};
pub use tree::FocusTree;
pub use types::{
    ActivationPolicy, DEFAULT_LAST_FOCUSED_CAPACITY, DefaultActionPolicy,
    DirectionalNavigationMode, EscapePolicy, F6Result, FocusCause, FocusChanged, FocusConfig,
    FocusDirection, FocusId, FocusKey, FocusNode, FocusScope, FocusTrapEntry, FocusTrapLevel,
    FocusVisualPolicy, FocusVisualState, KeyCapturePolicy, ReturnFocusEntry, RovingActivation,
    RovingKey, RovingOrientation, RovingPolicy, ScopeId, TabNavigationMode, TextInputMode,
    derive_focus_id, derive_item_id, derive_scope_id,
};
