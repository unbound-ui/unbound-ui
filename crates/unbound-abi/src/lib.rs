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

#[doc(hidden)]
pub mod __private {
    pub use bytemuck::{Pod, Zeroable};
}
