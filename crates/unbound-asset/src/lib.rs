//! 异步资产流式加载。
//!
//! 该管线共四个阶段，本 crate 建模了位于驱动外部的前三个阶段：
//!
//!
//! 1. **Fetch（获取）** — 应用将已读取的字节交给管线，或由管线从磁盘读取。
//!    （不阻塞渲染线程。）
//! 2. **Decode（解码）** — 工作线程池将字节解码为 GPU 就绪的载荷，
//!    所有解码操作均不在渲染线程上执行。
//! 3. **Stage（暂存）** — 载荷写入多槽位 CPU 暂存环形缓冲区，
//!    传输队列通过 PCIe 从中读取。
//! 4. **Transfer（传输）** — 专用传输队列将载荷拷贝到 GPU 显存并触发时间线信号量；
//!    图形队列在采样纹理前等待该信号量值。
//!
//!
//! 贯穿整体设计的核心约束：**帧耗时绝不能受资产管线影响**。无法入队的请求会被拒绝，
//! 解码失败会上报错误，未就绪的资产则绘制占位符。任何情况都不会阻塞渲染循环。
//!
//!

#![forbid(unsafe_op_in_unsafe_fn)]

pub mod compressed;
pub mod decode;
pub mod pipeline;
pub mod ring;
pub mod transfer;
pub mod video;

pub use compressed::{
    AtlasAllocation, AtlasPageId, BC7_ATLAS_PAGE_BYTES, BC7_ATLAS_PAGE_SIZE, BC7_BLOCK_BYTES,
    BC7_BLOCK_DIM, BC7_MODE6_TRANSPARENT_BLACK_BLOCK, CompressedAtlasUploadBatch,
    CompressedPixelFormat, CompressedTextureError, CompressedTexturePayload,
    CompressedTextureRoute, CompressedUploadQueue, DEFAULT_COLUMN_WIDTHS,
    DEFAULT_COMPRESSED_ATLAS_THRESHOLD, HybridMultiPageAtlasAllocator, PendingCompressedUpload,
    UploadPacingBudget, align_up_bc7_block, bc7_solid_mode6_block, decode_bc7_to_rgba8_fallback,
    pad_rgba8_edge_replicate_for_bc7, route_compressed_texture,
};
pub use decode::{Decoder, KindDecoder, PngDecoder, RawDecoder};
pub use pipeline::{AssetPipeline, Completed, PipelineConfig};
pub use ring::{StagingError, StagingRef, StagingRing};
pub use transfer::{
    AssetError, AssetId, AssetKind, AssetStatus, DecodedAsset, ImageLayout, OwnershipTransfer,
    Placeholder, QueueFamily, TimelineGate, TransferBarrier, ownership_barrier,
};
pub use video::{
    LatestFrameMailbox, VideoColorMatrix, VideoColorRange, VideoColorSpace,
    VideoExternalHandleDesc, VideoExternalHandleKind, VideoFrameError, VideoFramePayload,
    VideoFramePlane, VideoFrameStorage, VideoPixelFormat, VideoSurfaceHandle,
    VideoTransferFunction,
};

/// 单次从磁盘读取资产文件的默认安全上限（256 MiB），防止恶意或异常超大文件导致 OOM。
pub const MAX_ASSET_FILE_BYTES: u64 = 256 * 1024 * 1024;

/// 在渲染线程之外从磁盘读取文件。
///
/// 该函数有意设计为阻塞调用——它只应在工作线程中调用，绝不可在帧循环中调用。
///
/// # Errors
/// 当路径为空、文件超过 [`MAX_ASSET_FILE_BYTES`] 上限或无法读取时返回错误。
pub fn read_file(path: impl AsRef<std::path::Path>) -> Result<Vec<u8>, AssetError> {
    use std::io::Read as _;

    let path = path.as_ref();
    if path.as_os_str().is_empty() {
        return Err(AssetError::Decode("asset file path is empty".to_owned()));
    }
    /// 初始预分配缓冲上限（16 MiB），避免超大稀疏或伪造元数据触发一次性巨额分配。
    const MAX_INITIAL_READ_CAPACITY: usize = 16 * 1024 * 1024;
    let file = std::fs::File::open(path).map_err(|error| AssetError::Decode(error.to_string()))?;
    let meta = file
        .metadata()
        .map_err(|error| AssetError::Decode(error.to_string()))?;
    if !meta.is_file() {
        return Err(AssetError::Decode(
            "asset path is not a regular file".to_owned(),
        ));
    }
    if meta.len() > MAX_ASSET_FILE_BYTES {
        return Err(AssetError::Decode(format!(
            "asset file exceeds maximum size limit ({} > {} bytes)",
            meta.len(),
            MAX_ASSET_FILE_BYTES
        )));
    }
    let initial_cap = usize::try_from(meta.len())
        .unwrap_or(0)
        .min(MAX_INITIAL_READ_CAPACITY);
    let mut bytes = Vec::with_capacity(initial_cap);
    let mut limited = file.take(MAX_ASSET_FILE_BYTES.saturating_add(1));
    limited
        .read_to_end(&mut bytes)
        .map_err(|error| AssetError::Decode(error.to_string()))?;
    if (bytes.len() as u64) > MAX_ASSET_FILE_BYTES {
        return Err(AssetError::Decode(format!(
            "asset file exceeds maximum size limit ({MAX_ASSET_FILE_BYTES} bytes)"
        )));
    }
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_missing_file_is_reported_rather_than_panicking() {
        let error = read_file("this/file/does/not/exist.bin").unwrap_err();
        assert!(matches!(error, AssetError::Decode(_)));
    }

    #[test]
    fn a_file_on_disk_is_read_into_the_pipeline() {
        let path = std::env::temp_dir().join("unbound-asset-test.bin");
        std::fs::write(&path, b"payload").unwrap();
        let bytes = read_file(&path).unwrap();
        assert_eq!(bytes, b"payload");
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn an_empty_file_path_is_rejected_without_os_probe() {
        let error = read_file("").unwrap_err();
        assert!(matches!(error, AssetError::Decode(_)));
    }

    #[test]
    fn a_directory_path_is_rejected_as_non_regular_file() {
        let error = read_file(std::env::temp_dir()).unwrap_err();
        assert!(matches!(error, AssetError::Decode(_)));
    }
}
