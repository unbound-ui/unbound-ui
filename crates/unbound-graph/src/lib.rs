#![forbid(unsafe_op_in_unsafe_fn)]

pub mod graph;
pub mod pool;

pub use graph::{
    CompiledGraph, GraphError, Lifetime, Pass, PassKind, RenderGraph, Texture, TextureId,
    TextureRole,
};
pub use pool::{
    OffscreenPool, PooledTexture, TextureDesc, TextureFormat, box_blur_passes, gaussian_kernel,
    kernel_weight,
};
