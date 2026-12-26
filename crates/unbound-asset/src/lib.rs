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

pub const MAX_ASSET_FILE_BYTES: u64 = 256 * 1024 * 1024;

pub fn read_file(path: impl AsRef<std::path::Path>) -> Result<Vec<u8>, AssetError> {
    use std::io::Read as _;

    let path = path.as_ref();
    if path.as_os_str().is_empty() {
        return Err(AssetError::Decode("asset file path is empty".to_owned()));
    }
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
