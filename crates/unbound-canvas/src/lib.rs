#![forbid(unsafe_op_in_unsafe_fn)]

pub mod nine_slice;
pub mod obb;
pub mod quadtree;
pub mod select;
pub mod snap;
pub mod tile_pyramid;
pub mod undo;

pub use nine_slice::{
    MAX_NINE_SLICE_TILES_PER_AXIS, NineSlice, NineSliceFillMode, NineSliceInsets, NineSliceMesh,
    NineSlicePatchRole, NineSliceQuad, NineSliceVertex,
};
pub use obb::{
    Obb, point_in_quad, quad_from_affine, quad_intersects_quad, quad_intersects_rect,
    sat_convex_polygons_intersect,
};
pub use quadtree::{Element, LooseQuadtree, MAX_DEPTH, QueryStats};
pub use select::{Handle, HandleDrag, Marquee, Modifiers, Selection, SelectionMode, Transform2};
pub use snap::{Axis, SnapConfig, SnapGuide, SnapKind, SnapResult, Snapper};
pub use tile_pyramid::{
    DEFAULT_TILE_HALO_PX, DEFAULT_TILE_SIZE, ResolvedTileDraw, TileKey, TilePyramidCache,
    TilePyramidSpec, TileSchedulePlan,
};
pub use undo::{Edit, Transaction, TransactionKind, UndoStack};
