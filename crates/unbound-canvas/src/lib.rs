//! 无限画布的空间领域层。
//!
//! 本 crate 负责所有与*空间*（而非布局）相关的逻辑：用于回答“此矩形附近有哪些元素”的
//! 松散四叉树（LooseQuadtree）、将拖拽转换为像素对齐坐标并生成临时参考线的智能吸附求解器、
//! 框选/变换选择模型、精确 OBB/SAT 旋转几何判定、让每次编辑都可撤销的写时复制事务栈、
//! 9-slice（九宫格）缩放/平铺几何与 UV 分割原语，
//! 以及面向超高分辨率图像的多级瓦片金字塔（Tile Pyramid）LOD 调度器。
//!
//! 本 crate 完全基于纯 CPU 且严格控制内存分配：可在无头测试套件（§7.2）与 GPU 驱动渲染器中
//! 原样运行。
//! （本 crate 不包含任何平台或图形后端依赖。）
//!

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
