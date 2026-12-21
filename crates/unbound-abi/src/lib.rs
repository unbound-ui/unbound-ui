//! `unbound-abi` —— host 进程与可热重载 guest UI 逻辑之间的稳定边界。
//!
//! 仅以下核心契约驻留于此，因为它们必须在 `guest_gen_N.dll` 切换
//! 过程中保持二进制稳定：
//!
//! 1. [`desc`] —— guest 发出的扁平 POD 视图树描述符。
//! 2. [`action`] —— 可序列化的动作记录（树中不含闭包）。
//! 3. [`plugin`] —— 分配器与插件调用的 `#[repr(C)]` 虚表。
//! 4. [`layer`] —— 8 档 `LayerTier × LocalSlot -> PackedZ(u16)` 分层契约。
//!
//! 本 crate 不依赖任何图形、布局或文本模块，因此 `app_guest` 可在
//! 毫秒级内完成编译。
//!

#![deny(unsafe_op_in_unsafe_fn)]
#![warn(missing_debug_implementations)]

#[macro_use]
mod macros;

pub mod action;
pub mod desc;
pub mod layer;
pub mod migration;
pub mod plugin;
pub mod schema;

pub use action::{ActionKind, RawAction};
pub use desc::{
    Align, Dim, DimUnit, Display, Edges, FillColor, FlexDirection, Justify, NO_NODE,
    NodeCursorIcon, NodeFlags, NodeTag, OUTLINE_Z_ELEVATED, OUTLINE_Z_MAX, OUTLINE_Z_NORMAL,
    PORTAL_Z_BASE, Position, RawNodeDesc, RawNodeId, pack_rgba8, unpack_rgba8,
};
pub use layer::{
    DEVTOOLS_Z_BASE, DecodedLayerZ, DismissPolicy, EscapePolicy, INSPECTOR_Z_BASE,
    LAYER_Z_BUSINESS_MAX, LayerDepth, LayerOverflow, LayerSpec, LayerTier, LocalSlot,
    PERF_MONITOR_TOOLTIP_Z_BASE, PERF_MONITOR_Z_BASE, PackedZ, decode_layer_z, pack_layer_z,
};
pub use migration::{
    ENVELOPE_VERSION, Field, FieldSpec, MAGIC, MigratedField, MigrationError, decode, encode,
    migrate,
};
pub use plugin::{
    ABI_VERSION, AbiCompat, GUEST_ENTRY_SYMBOL, GuestEntryFn, GuestPluginVTable, GuestState,
    HostAllocatorVTable, HostRenderContext, StateHandoff, check_abi, classify_handoff,
};
pub use schema::{FNV_OFFSET_BASIS, StateSchema};

/// 为 `bitflags_like!` 宏重导出符号，使调用方无需直接依赖 `bytemuck`。
///
#[doc(hidden)]
pub mod __private {
    pub use bytemuck::{Pod, Zeroable};
}
