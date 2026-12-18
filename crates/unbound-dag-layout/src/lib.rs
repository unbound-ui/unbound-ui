//! 零 UI、零 GPU、零文本依赖的纯 Rust 流式 DAG 泳道布局库。
//!
//! 本 crate 面向后台工作线程与虚拟化列表渲染器的解耦协作：
//! - 输入为按展示行序排列的领域无关拓扑节点切片（[`DagInputNode`]，通常为子在上、父在下的逆拓扑序）；
//! - 通过单遍流式增量引擎 [`DagLayoutEngine`] 按批推进（[`DagLayoutEngine::push_batch`]），
//!   输出紧凑的逐行几何切片（[`DagRowLayout`]）与未闭合开放尾边快照（[`DagOpenTail`]）；
//! - 支持主干首父优先继承、空槽位即时最左复用与无交叉左缩、虚线边样式、缺父节点自动降级为开放尾边，
//!   并在 [`DagEdgeSegment`] 中预留 [`DagEdgeSegment::TruncatedJump`] 扩展变体。

mod engine;
mod types;

pub use engine::DagLayoutEngine;
pub use types::{
    DEFAULT_PALETTE_SLOTS, DagEdgeSegment, DagInputNode, DagLayoutResult, DagNodeGlyph, DagNodeId,
    DagOpenTail, DagRowLayout, EdgeStyle, LaneColorSlot, LaneIndex,
};
