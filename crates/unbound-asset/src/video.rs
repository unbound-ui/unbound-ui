use std::fmt;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct VideoSurfaceHandle(pub u64);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum VideoPixelFormat {
    Nv12,
    P010,
    I420,
}

impl VideoPixelFormat {
    #[must_use]
    pub const fn plane_count(self) -> usize {
        match self {
            Self::Nv12 | Self::P010 => 2,
            Self::I420 => 3,
        }
    }

    #[must_use]
    pub const fn is_10bit(self) -> bool {
        matches!(self, Self::P010)
    }

    #[must_use]
    pub const fn gpu_format_code(self) -> u32 {
        match self {
            Self::Nv12 => 0,
            Self::P010 => 1,
            Self::I420 => 2,
        }
    }

    #[must_use]
    pub const fn expected_plane_dims(
        self,
        width: u32,
        height: u32,
        plane_index: usize,
    ) -> Option<(u32, u32)> {
        match (self, plane_index) {
            (_, 0) => Some((width, height)),
            (Self::Nv12 | Self::P010, 1) | (Self::I420, 1 | 2) => Some((width / 2, height / 2)),
            _ => None,
        }
    }

    #[must_use]
    pub const fn min_stride_bytes(self, width: u32, plane_index: usize) -> Option<usize> {
        let w = width as usize;
        match (self, plane_index) {
            (Self::Nv12, 0 | 1) | (Self::I420, 0) => Some(w),
            (Self::P010, 0 | 1) => w.checked_mul(2),
            (Self::I420, 1 | 2) => Some(w / 2),
            _ => None,
        }
    }

    #[must_use]
    pub const fn estimated_source_vram_bytes(self, width: u32, height: u32) -> u64 {
        let w = width as u64;
        let h = height as u64;
        let y_samples = w.saturating_mul(h);
        let chroma_samples = (w / 2).saturating_mul(h / 2);
        match self {
            Self::Nv12 | Self::I420 => y_samples.saturating_add(chroma_samples.saturating_mul(2)),
            Self::P010 => y_samples
                .saturating_mul(2)
                .saturating_add(chroma_samples.saturating_mul(4)),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum VideoColorMatrix {
    Bt601,
    #[default]
    Bt709,
    Bt2020,
}

impl VideoColorMatrix {
    #[must_use]
    pub const fn gpu_matrix_code(self) -> u32 {
        match self {
            Self::Bt601 => 0,
            Self::Bt709 => 1,
            Self::Bt2020 => 2,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum VideoColorRange {
    #[default]
    Limited,
    Full,
}

impl VideoColorRange {
    #[must_use]
    pub const fn gpu_range_code(self) -> u32 {
        match self {
            Self::Limited => 0,
            Self::Full => 1,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum VideoTransferFunction {
    #[default]
    Sdr,
    Pq,
    Hlg,
}

impl VideoTransferFunction {
    #[must_use]
    pub const fn gpu_transfer_code(self) -> u32 {
        match self {
            Self::Sdr => 0,
            Self::Pq => 1,
            Self::Hlg => 2,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct VideoColorSpace {
    pub matrix: VideoColorMatrix,
    pub range: VideoColorRange,
    pub transfer: VideoTransferFunction,
}

impl VideoColorSpace {
    #[must_use]
    pub const fn new(
        matrix: VideoColorMatrix,
        range: VideoColorRange,
        transfer: VideoTransferFunction,
    ) -> Self {
        Self {
            matrix,
            range,
            transfer,
        }
    }

    #[must_use]
    pub const fn bt601_limited() -> Self {
        Self::new(
            VideoColorMatrix::Bt601,
            VideoColorRange::Limited,
            VideoTransferFunction::Sdr,
        )
    }

    #[must_use]
    pub const fn bt709_limited() -> Self {
        Self::new(
            VideoColorMatrix::Bt709,
            VideoColorRange::Limited,
            VideoTransferFunction::Sdr,
        )
    }

    #[must_use]
    pub const fn bt709_full() -> Self {
        Self::new(
            VideoColorMatrix::Bt709,
            VideoColorRange::Full,
            VideoTransferFunction::Sdr,
        )
    }

    #[must_use]
    pub const fn bt2020_pq() -> Self {
        Self::new(
            VideoColorMatrix::Bt2020,
            VideoColorRange::Limited,
            VideoTransferFunction::Pq,
        )
    }

    #[must_use]
    pub const fn bt2020_hlg() -> Self {
        Self::new(
            VideoColorMatrix::Bt2020,
            VideoColorRange::Limited,
            VideoTransferFunction::Hlg,
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VideoFramePlane {
    pub offset_bytes: usize,
    pub stride_bytes: usize,
    pub width: u32,
    pub height: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum VideoExternalHandleKind {
    OpaqueWin32,
    OpaqueWin32Kmt,
    D3D11Texture,
    D3D11TextureKmt,
    D3D12Resource,
    D3D12Heap,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VideoExternalHandleDesc {
    pub kind: VideoExternalHandleKind,
    pub raw_handle: isize,
    pub allocation_size: u64,
    pub subresource_index: u32,
    pub fence_value: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VideoFrameStorage {
    CpuPlanes {
        data: Arc<[u8]>,
        planes: Vec<VideoFramePlane>,
    },
    ExternalHandle {
        handle: VideoExternalHandleDesc,
        fallback_cpu: Option<(Arc<[u8]>, Vec<VideoFramePlane>)>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VideoFrameError {
    ZeroDimensions {
        width: u32,
        height: u32,
    },
    OddDimensions {
        width: u32,
        height: u32,
        format: VideoPixelFormat,
    },
    InvalidPlaneCount {
        format: VideoPixelFormat,
        expected: usize,
        actual: usize,
    },
    PlaneDimensionsMismatch {
        plane: usize,
        expected: (u32, u32),
        actual: (u32, u32),
    },
    PlaneStrideTooSmall {
        plane: usize,
        stride: usize,
        min_stride: usize,
    },
    PlaneOutOfBounds {
        plane: usize,
        end: usize,
        data_len: usize,
    },
    InvalidExternalHandle,
}

impl fmt::Display for VideoFrameError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ZeroDimensions { width, height } => {
                write!(f, "video frame has zero dimensions: {width}x{height}")
            }
            Self::OddDimensions {
                width,
                height,
                format,
            } => write!(
                f,
                "video frame format {format:?} requires even dimensions, got {width}x{height}"
            ),
            Self::InvalidPlaneCount {
                format,
                expected,
                actual,
            } => write!(
                f,
                "invalid plane count for {format:?}: expected {expected}, got {actual}"
            ),
            Self::PlaneDimensionsMismatch {
                plane,
                expected,
                actual,
            } => write!(
                f,
                "plane {plane} dimensions mismatch: expected {}x{}, got {}x{}",
                expected.0, expected.1, actual.0, actual.1
            ),
            Self::PlaneStrideTooSmall {
                plane,
                stride,
                min_stride,
            } => write!(
                f,
                "plane {plane} stride {stride} is smaller than minimum required stride {min_stride}"
            ),
            Self::PlaneOutOfBounds {
                plane,
                end,
                data_len,
            } => write!(
                f,
                "plane {plane} range ends at {end}, exceeding buffer length {data_len}"
            ),
            Self::InvalidExternalHandle => write!(f, "invalid external video handle"),
        }
    }
}

impl std::error::Error for VideoFrameError {}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VideoFramePayload {
    pub width: u32,
    pub height: u32,
    pub format: VideoPixelFormat,
    pub color_space: VideoColorSpace,
    pub pts_us: i64,
    pub storage: VideoFrameStorage,
}

impl VideoFramePayload {
    pub fn from_cpu_planes(
        width: u32,
        height: u32,
        format: VideoPixelFormat,
        color_space: VideoColorSpace,
        pts_us: i64,
        data: impl Into<Arc<[u8]>>,
        planes: Vec<VideoFramePlane>,
    ) -> Result<Self, VideoFrameError> {
        let payload = Self {
            width,
            height,
            format,
            color_space,
            pts_us,
            storage: VideoFrameStorage::CpuPlanes {
                data: data.into(),
                planes,
            },
        };
        payload.validate()?;
        Ok(payload)
    }

    pub fn from_nv12(
        width: u32,
        height: u32,
        color_space: VideoColorSpace,
        pts_us: i64,
        data: impl Into<Arc<[u8]>>,
    ) -> Result<Self, VideoFrameError> {
        validate_frame_dimensions(width, height, VideoPixelFormat::Nv12)?;
        let y_stride = width as usize;
        let y_size = y_stride.saturating_mul(height as usize);
        let planes = vec![
            VideoFramePlane {
                offset_bytes: 0,
                stride_bytes: y_stride,
                width,
                height,
            },
            VideoFramePlane {
                offset_bytes: y_size,
                stride_bytes: y_stride,
                width: width / 2,
                height: height / 2,
            },
        ];
        Self::from_cpu_planes(
            width,
            height,
            VideoPixelFormat::Nv12,
            color_space,
            pts_us,
            data,
            planes,
        )
    }

    pub fn from_p010(
        width: u32,
        height: u32,
        color_space: VideoColorSpace,
        pts_us: i64,
        data: impl Into<Arc<[u8]>>,
    ) -> Result<Self, VideoFrameError> {
        validate_frame_dimensions(width, height, VideoPixelFormat::P010)?;
        let stride = (width as usize).saturating_mul(2);
        let y_size = stride.saturating_mul(height as usize);
        let planes = vec![
            VideoFramePlane {
                offset_bytes: 0,
                stride_bytes: stride,
                width,
                height,
            },
            VideoFramePlane {
                offset_bytes: y_size,
                stride_bytes: stride,
                width: width / 2,
                height: height / 2,
            },
        ];
        Self::from_cpu_planes(
            width,
            height,
            VideoPixelFormat::P010,
            color_space,
            pts_us,
            data,
            planes,
        )
    }

    pub fn from_i420(
        width: u32,
        height: u32,
        color_space: VideoColorSpace,
        pts_us: i64,
        data: impl Into<Arc<[u8]>>,
    ) -> Result<Self, VideoFrameError> {
        validate_frame_dimensions(width, height, VideoPixelFormat::I420)?;
        let y_stride = width as usize;
        let y_size = y_stride.saturating_mul(height as usize);
        let uv_width = width / 2;
        let uv_height = height / 2;
        let uv_stride = uv_width as usize;
        let uv_size = uv_stride.saturating_mul(uv_height as usize);
        let planes = vec![
            VideoFramePlane {
                offset_bytes: 0,
                stride_bytes: y_stride,
                width,
                height,
            },
            VideoFramePlane {
                offset_bytes: y_size,
                stride_bytes: uv_stride,
                width: uv_width,
                height: uv_height,
            },
            VideoFramePlane {
                offset_bytes: y_size.saturating_add(uv_size),
                stride_bytes: uv_stride,
                width: uv_width,
                height: uv_height,
            },
        ];
        Self::from_cpu_planes(
            width,
            height,
            VideoPixelFormat::I420,
            color_space,
            pts_us,
            data,
            planes,
        )
    }

    pub fn from_external_handle(
        width: u32,
        height: u32,
        format: VideoPixelFormat,
        color_space: VideoColorSpace,
        pts_us: i64,
        handle: VideoExternalHandleDesc,
    ) -> Result<Self, VideoFrameError> {
        let payload = Self {
            width,
            height,
            format,
            color_space,
            pts_us,
            storage: VideoFrameStorage::ExternalHandle {
                handle,
                fallback_cpu: None,
            },
        };
        payload.validate()?;
        Ok(payload)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn with_external_handle_and_fallback(
        width: u32,
        height: u32,
        format: VideoPixelFormat,
        color_space: VideoColorSpace,
        pts_us: i64,
        handle: VideoExternalHandleDesc,
        fallback_data: impl Into<Arc<[u8]>>,
        fallback_planes: Vec<VideoFramePlane>,
    ) -> Result<Self, VideoFrameError> {
        let payload = Self {
            width,
            height,
            format,
            color_space,
            pts_us,
            storage: VideoFrameStorage::ExternalHandle {
                handle,
                fallback_cpu: Some((fallback_data.into(), fallback_planes)),
            },
        };
        payload.validate()?;
        Ok(payload)
    }

    pub fn validate(&self) -> Result<(), VideoFrameError> {
        validate_frame_dimensions(self.width, self.height, self.format)?;
        match &self.storage {
            VideoFrameStorage::CpuPlanes { data, planes } => {
                validate_cpu_planes(self.width, self.height, self.format, data, planes)
            }
            VideoFrameStorage::ExternalHandle {
                handle,
                fallback_cpu,
            } => {
                if handle.raw_handle == 0 || handle.raw_handle == -1 {
                    return Err(VideoFrameError::InvalidExternalHandle);
                }
                if let Some((data, planes)) = fallback_cpu {
                    validate_cpu_planes(self.width, self.height, self.format, data, planes)?;
                }
                Ok(())
            }
        }
    }

    #[must_use]
    pub const fn target_rgba_bytes(&self) -> u64 {
        (self.width as u64)
            .saturating_mul(self.height as u64)
            .saturating_mul(4)
    }

    #[must_use]
    pub const fn estimated_vram_bytes(&self) -> u64 {
        self.target_rgba_bytes().saturating_add(
            self.format
                .estimated_source_vram_bytes(self.width, self.height),
        )
    }
}

const fn validate_frame_dimensions(
    width: u32,
    height: u32,
    format: VideoPixelFormat,
) -> Result<(), VideoFrameError> {
    if width == 0 || height == 0 {
        return Err(VideoFrameError::ZeroDimensions { width, height });
    }
    if width % 2 != 0 || height % 2 != 0 {
        return Err(VideoFrameError::OddDimensions {
            width,
            height,
            format,
        });
    }
    Ok(())
}

fn validate_cpu_planes(
    width: u32,
    height: u32,
    format: VideoPixelFormat,
    data: &[u8],
    planes: &[VideoFramePlane],
) -> Result<(), VideoFrameError> {
    let expected_planes = format.plane_count();
    if planes.len() != expected_planes {
        return Err(VideoFrameError::InvalidPlaneCount {
            format,
            expected: expected_planes,
            actual: planes.len(),
        });
    }

    for (index, plane) in planes.iter().enumerate() {
        let Some(expected_dims) = format.expected_plane_dims(width, height, index) else {
            return Err(VideoFrameError::InvalidPlaneCount {
                format,
                expected: expected_planes,
                actual: planes.len(),
            });
        };
        let actual_dims = (plane.width, plane.height);
        if actual_dims != expected_dims {
            return Err(VideoFrameError::PlaneDimensionsMismatch {
                plane: index,
                expected: expected_dims,
                actual: actual_dims,
            });
        }

        let Some(min_stride) = format.min_stride_bytes(width, index) else {
            return Err(VideoFrameError::PlaneStrideTooSmall {
                plane: index,
                stride: plane.stride_bytes,
                min_stride: usize::MAX,
            });
        };
        if plane.stride_bytes < min_stride {
            return Err(VideoFrameError::PlaneStrideTooSmall {
                plane: index,
                stride: plane.stride_bytes,
                min_stride,
            });
        }

        let Some(plane_bytes) = plane.stride_bytes.checked_mul(plane.height as usize) else {
            return Err(VideoFrameError::PlaneOutOfBounds {
                plane: index,
                end: usize::MAX,
                data_len: data.len(),
            });
        };
        let Some(end) = plane.offset_bytes.checked_add(plane_bytes) else {
            return Err(VideoFrameError::PlaneOutOfBounds {
                plane: index,
                end: usize::MAX,
                data_len: data.len(),
            });
        };
        if end > data.len() {
            return Err(VideoFrameError::PlaneOutOfBounds {
                plane: index,
                end,
                data_len: data.len(),
            });
        }
    }

    Ok(())
}

#[derive(Debug, Default)]
pub struct LatestFrameMailbox {
    slot: Mutex<Option<VideoFramePayload>>,
    pending: AtomicBool,
    submitted_count: AtomicU64,
    dropped_count: AtomicU64,
    dropped_delta: AtomicU64,
}

impl LatestFrameMailbox {
    #[must_use]
    pub const fn new() -> Self {
        Self {
            slot: Mutex::new(None),
            pending: AtomicBool::new(false),
            submitted_count: AtomicU64::new(0),
            dropped_count: AtomicU64::new(0),
            dropped_delta: AtomicU64::new(0),
        }
    }

    pub fn push(&self, frame: VideoFramePayload) -> bool {
        self.submitted_count.fetch_add(1, Ordering::Relaxed);
        let replaced = {
            let mut slot = self.lock_slot();
            let prev = slot.replace(frame);
            self.pending.store(true, Ordering::Release);
            prev
        };
        let overwritten = replaced.is_some();
        drop(replaced);
        if overwritten {
            self.dropped_count.fetch_add(1, Ordering::Relaxed);
            self.dropped_delta.fetch_add(1, Ordering::Relaxed);
        }
        overwritten
    }

    #[must_use]
    pub fn take_latest(&self) -> Option<VideoFramePayload> {
        if !self.pending.load(Ordering::Acquire) {
            return None;
        }
        let mut slot = self.lock_slot();
        let frame = slot.take();
        self.pending.store(false, Ordering::Release);
        frame
    }

    #[must_use]
    pub fn has_pending(&self) -> bool {
        self.pending.load(Ordering::Acquire)
    }

    #[must_use]
    pub fn dropped_count(&self) -> u64 {
        self.dropped_count.load(Ordering::Relaxed)
    }

    #[must_use]
    pub fn submitted_count(&self) -> u64 {
        self.submitted_count.load(Ordering::Relaxed)
    }

    #[must_use]
    pub fn take_dropped_delta(&self) -> u64 {
        self.dropped_delta.swap(0, Ordering::AcqRel)
    }

    pub fn clear(&self) -> u64 {
        if !self.pending.load(Ordering::Acquire) {
            return 0;
        }
        let removed = {
            let mut slot = self.lock_slot();
            let prev = slot.take();
            self.pending.store(false, Ordering::Release);
            prev
        };
        if removed.is_some() {
            drop(removed);
            self.dropped_count.fetch_add(1, Ordering::Relaxed);
            self.dropped_delta.fetch_add(1, Ordering::Relaxed);
            1
        } else {
            0
        }
    }

    fn lock_slot(&self) -> MutexGuard<'_, Option<VideoFramePayload>> {
        self.slot.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_send_sync<T: Send + Sync>() {}

    fn sample_nv12_frame(width: u32, height: u32, pts_us: i64) -> VideoFramePayload {
        let len = (width as usize) * (height as usize) * 3 / 2;
        VideoFramePayload::from_nv12(
            width,
            height,
            VideoColorSpace::bt709_limited(),
            pts_us,
            vec![0x10u8; len],
        )
        .expect("valid NV12 frame")
    }

    #[test]
    fn pixel_format_metadata_and_vram_estimates_match_contract() {
        assert_eq!(VideoPixelFormat::Nv12.plane_count(), 2);
        assert_eq!(VideoPixelFormat::P010.plane_count(), 2);
        assert_eq!(VideoPixelFormat::I420.plane_count(), 3);

        assert!(!VideoPixelFormat::Nv12.is_10bit());
        assert!(VideoPixelFormat::P010.is_10bit());
        assert!(!VideoPixelFormat::I420.is_10bit());

        assert_eq!(VideoPixelFormat::Nv12.gpu_format_code(), 0);
        assert_eq!(VideoPixelFormat::P010.gpu_format_code(), 1);
        assert_eq!(VideoPixelFormat::I420.gpu_format_code(), 2);

        assert_eq!(
            VideoPixelFormat::Nv12.expected_plane_dims(1920, 1080, 0),
            Some((1920, 1080))
        );
        assert_eq!(
            VideoPixelFormat::Nv12.expected_plane_dims(1920, 1080, 1),
            Some((960, 540))
        );
        assert_eq!(
            VideoPixelFormat::Nv12.expected_plane_dims(1920, 1080, 2),
            None
        );

        assert_eq!(
            VideoPixelFormat::I420.expected_plane_dims(1920, 1080, 2),
            Some((960, 540))
        );
        assert_eq!(
            VideoPixelFormat::I420.expected_plane_dims(1920, 1080, 3),
            None
        );

        assert_eq!(VideoPixelFormat::Nv12.min_stride_bytes(1920, 0), Some(1920));
        assert_eq!(VideoPixelFormat::Nv12.min_stride_bytes(1920, 1), Some(1920));
        assert_eq!(VideoPixelFormat::Nv12.min_stride_bytes(1920, 2), None);

        assert_eq!(VideoPixelFormat::P010.min_stride_bytes(1920, 0), Some(3840));
        assert_eq!(VideoPixelFormat::P010.min_stride_bytes(1920, 1), Some(3840));
        assert_eq!(VideoPixelFormat::P010.min_stride_bytes(1920, 2), None);

        assert_eq!(VideoPixelFormat::I420.min_stride_bytes(1920, 0), Some(1920));
        assert_eq!(VideoPixelFormat::I420.min_stride_bytes(1920, 1), Some(960));
        assert_eq!(VideoPixelFormat::I420.min_stride_bytes(1920, 2), Some(960));
        assert_eq!(VideoPixelFormat::I420.min_stride_bytes(1920, 3), None);

        assert_eq!(
            VideoPixelFormat::Nv12.estimated_source_vram_bytes(1920, 1080),
            3_110_400
        );
        assert_eq!(
            VideoPixelFormat::P010.estimated_source_vram_bytes(1920, 1080),
            6_220_800
        );
        assert_eq!(
            VideoPixelFormat::I420.estimated_source_vram_bytes(1920, 1080),
            3_110_400
        );
    }

    #[test]
    fn color_space_presets_and_gpu_codes_are_consistent() {
        assert_eq!(VideoColorMatrix::Bt601.gpu_matrix_code(), 0);
        assert_eq!(VideoColorMatrix::Bt709.gpu_matrix_code(), 1);
        assert_eq!(VideoColorMatrix::Bt2020.gpu_matrix_code(), 2);

        assert_eq!(VideoColorRange::Limited.gpu_range_code(), 0);
        assert_eq!(VideoColorRange::Full.gpu_range_code(), 1);

        assert_eq!(VideoTransferFunction::Sdr.gpu_transfer_code(), 0);
        assert_eq!(VideoTransferFunction::Pq.gpu_transfer_code(), 1);
        assert_eq!(VideoTransferFunction::Hlg.gpu_transfer_code(), 2);

        assert_eq!(VideoColorSpace::default(), VideoColorSpace::bt709_limited());
        assert_eq!(
            VideoColorSpace::bt601_limited(),
            VideoColorSpace::new(
                VideoColorMatrix::Bt601,
                VideoColorRange::Limited,
                VideoTransferFunction::Sdr
            )
        );
        assert_eq!(
            VideoColorSpace::bt709_full(),
            VideoColorSpace::new(
                VideoColorMatrix::Bt709,
                VideoColorRange::Full,
                VideoTransferFunction::Sdr
            )
        );
        assert_eq!(
            VideoColorSpace::bt2020_pq(),
            VideoColorSpace::new(
                VideoColorMatrix::Bt2020,
                VideoColorRange::Limited,
                VideoTransferFunction::Pq
            )
        );
        assert_eq!(
            VideoColorSpace::bt2020_hlg(),
            VideoColorSpace::new(
                VideoColorMatrix::Bt2020,
                VideoColorRange::Limited,
                VideoTransferFunction::Hlg
            )
        );
    }

    #[test]
    fn packed_nv12_p010_and_i420_constructors_succeed_and_compute_vram() {
        let nv12 = VideoFramePayload::from_nv12(
            16,
            8,
            VideoColorSpace::bt709_limited(),
            1000,
            vec![0u8; 16 * 8 * 3 / 2],
        )
        .expect("valid NV12 payload");
        assert_eq!(nv12.target_rgba_bytes(), 16 * 8 * 4);
        assert_eq!(nv12.estimated_vram_bytes(), 16 * 8 * 4 + 16 * 8 * 3 / 2);

        let p010 = VideoFramePayload::from_p010(
            16,
            8,
            VideoColorSpace::bt2020_pq(),
            2000,
            vec![0u8; 16 * 8 * 3],
        )
        .expect("valid P010 payload");
        assert_eq!(p010.target_rgba_bytes(), 16 * 8 * 4);
        assert_eq!(p010.estimated_vram_bytes(), 16 * 8 * 4 + 16 * 8 * 3);

        let i420 = VideoFramePayload::from_i420(
            16,
            8,
            VideoColorSpace::bt601_limited(),
            3000,
            vec![0u8; 16 * 8 * 3 / 2],
        )
        .expect("valid I420 payload");
        assert_eq!(i420.target_rgba_bytes(), 16 * 8 * 4);
        assert_eq!(i420.estimated_vram_bytes(), 16 * 8 * 4 + 16 * 8 * 3 / 2);
    }

    #[test]
    fn padded_stride_cpu_planes_are_accepted() {
        let y_stride = 32;
        let uv_offset = y_stride * 8;
        let uv_stride = 32;
        let total_len = uv_offset + uv_stride * 4;
        let payload = VideoFramePayload::from_cpu_planes(
            16,
            8,
            VideoPixelFormat::Nv12,
            VideoColorSpace::bt709_full(),
            42,
            vec![0u8; total_len],
            vec![
                VideoFramePlane {
                    offset_bytes: 0,
                    stride_bytes: y_stride,
                    width: 16,
                    height: 8,
                },
                VideoFramePlane {
                    offset_bytes: uv_offset,
                    stride_bytes: uv_stride,
                    width: 8,
                    height: 4,
                },
            ],
        );
        assert!(payload.is_ok());
    }

    #[test]
    fn zero_and_odd_dimensions_are_rejected() {
        let zero_w =
            VideoFramePayload::from_nv12(0, 8, VideoColorSpace::bt709_limited(), 0, Vec::new());
        assert_eq!(
            zero_w.unwrap_err(),
            VideoFrameError::ZeroDimensions {
                width: 0,
                height: 8
            }
        );

        let zero_h =
            VideoFramePayload::from_p010(16, 0, VideoColorSpace::bt2020_pq(), 0, Vec::new());
        assert_eq!(
            zero_h.unwrap_err(),
            VideoFrameError::ZeroDimensions {
                width: 16,
                height: 0
            }
        );

        let odd_w = VideoFramePayload::from_i420(
            15,
            8,
            VideoColorSpace::bt709_limited(),
            0,
            vec![0u8; 256],
        );
        assert_eq!(
            odd_w.unwrap_err(),
            VideoFrameError::OddDimensions {
                width: 15,
                height: 8,
                format: VideoPixelFormat::I420,
            }
        );

        let odd_h = VideoFramePayload::from_nv12(
            16,
            9,
            VideoColorSpace::bt709_limited(),
            0,
            vec![0u8; 256],
        );
        assert_eq!(
            odd_h.unwrap_err(),
            VideoFrameError::OddDimensions {
                width: 16,
                height: 9,
                format: VideoPixelFormat::Nv12,
            }
        );
    }

    #[test]
    fn plane_count_dims_stride_and_bounds_errors_are_detected() {
        let bad_count = VideoFramePayload::from_cpu_planes(
            16,
            8,
            VideoPixelFormat::I420,
            VideoColorSpace::bt709_limited(),
            0,
            vec![0u8; 256],
            vec![
                VideoFramePlane {
                    offset_bytes: 0,
                    stride_bytes: 16,
                    width: 16,
                    height: 8,
                },
                VideoFramePlane {
                    offset_bytes: 128,
                    stride_bytes: 8,
                    width: 8,
                    height: 4,
                },
            ],
        );
        assert_eq!(
            bad_count.unwrap_err(),
            VideoFrameError::InvalidPlaneCount {
                format: VideoPixelFormat::I420,
                expected: 3,
                actual: 2,
            }
        );

        let bad_dims = VideoFramePayload::from_cpu_planes(
            16,
            8,
            VideoPixelFormat::Nv12,
            VideoColorSpace::bt709_limited(),
            0,
            vec![0u8; 256],
            vec![
                VideoFramePlane {
                    offset_bytes: 0,
                    stride_bytes: 16,
                    width: 16,
                    height: 8,
                },
                VideoFramePlane {
                    offset_bytes: 128,
                    stride_bytes: 16,
                    width: 16,
                    height: 4,
                },
            ],
        );
        assert_eq!(
            bad_dims.unwrap_err(),
            VideoFrameError::PlaneDimensionsMismatch {
                plane: 1,
                expected: (8, 4),
                actual: (16, 4),
            }
        );

        let bad_stride = VideoFramePayload::from_cpu_planes(
            16,
            8,
            VideoPixelFormat::P010,
            VideoColorSpace::bt2020_pq(),
            0,
            vec![0u8; 512],
            vec![
                VideoFramePlane {
                    offset_bytes: 0,
                    stride_bytes: 32,
                    width: 16,
                    height: 8,
                },
                VideoFramePlane {
                    offset_bytes: 256,
                    stride_bytes: 16,
                    width: 8,
                    height: 4,
                },
            ],
        );
        assert_eq!(
            bad_stride.unwrap_err(),
            VideoFrameError::PlaneStrideTooSmall {
                plane: 1,
                stride: 16,
                min_stride: 32,
            }
        );

        let oob = VideoFramePayload::from_nv12(
            16,
            8,
            VideoColorSpace::bt709_limited(),
            0,
            vec![0u8; 16 * 8 * 3 / 2 - 1],
        );
        assert_eq!(
            oob.unwrap_err(),
            VideoFrameError::PlaneOutOfBounds {
                plane: 1,
                end: 192,
                data_len: 191,
            }
        );
    }

    #[test]
    fn external_handle_validation_and_fallback_planes() {
        let invalid_null = VideoExternalHandleDesc {
            kind: VideoExternalHandleKind::D3D11Texture,
            raw_handle: 0,
            allocation_size: 4096,
            subresource_index: 0,
            fence_value: 1,
        };
        assert_eq!(
            VideoFramePayload::from_external_handle(
                16,
                8,
                VideoPixelFormat::Nv12,
                VideoColorSpace::bt709_limited(),
                10,
                invalid_null,
            )
            .unwrap_err(),
            VideoFrameError::InvalidExternalHandle
        );

        let invalid_sentinel = VideoExternalHandleDesc {
            kind: VideoExternalHandleKind::D3D12Resource,
            raw_handle: -1,
            allocation_size: 4096,
            subresource_index: 0,
            fence_value: 1,
        };
        assert_eq!(
            VideoFramePayload::from_external_handle(
                16,
                8,
                VideoPixelFormat::P010,
                VideoColorSpace::bt2020_pq(),
                20,
                invalid_sentinel,
            )
            .unwrap_err(),
            VideoFrameError::InvalidExternalHandle
        );

        let valid_handle = VideoExternalHandleDesc {
            kind: VideoExternalHandleKind::OpaqueWin32,
            raw_handle: 0x1234,
            allocation_size: 192,
            subresource_index: 0,
            fence_value: 7,
        };
        assert!(
            VideoFramePayload::from_external_handle(
                16,
                8,
                VideoPixelFormat::Nv12,
                VideoColorSpace::bt709_limited(),
                30,
                valid_handle,
            )
            .is_ok()
        );

        let bad_fallback = VideoFramePayload::with_external_handle_and_fallback(
            16,
            8,
            VideoPixelFormat::Nv12,
            VideoColorSpace::bt709_limited(),
            40,
            valid_handle,
            vec![0u8; 64],
            vec![
                VideoFramePlane {
                    offset_bytes: 0,
                    stride_bytes: 16,
                    width: 16,
                    height: 8,
                },
                VideoFramePlane {
                    offset_bytes: 128,
                    stride_bytes: 16,
                    width: 8,
                    height: 4,
                },
            ],
        );
        assert_eq!(
            bad_fallback.unwrap_err(),
            VideoFrameError::PlaneOutOfBounds {
                plane: 0,
                end: 128,
                data_len: 64,
            }
        );

        let good_fallback = VideoFramePayload::with_external_handle_and_fallback(
            16,
            8,
            VideoPixelFormat::Nv12,
            VideoColorSpace::bt709_limited(),
            50,
            valid_handle,
            vec![0u8; 192],
            vec![
                VideoFramePlane {
                    offset_bytes: 0,
                    stride_bytes: 16,
                    width: 16,
                    height: 8,
                },
                VideoFramePlane {
                    offset_bytes: 128,
                    stride_bytes: 16,
                    width: 8,
                    height: 4,
                },
            ],
        );
        assert!(good_fallback.is_ok());
    }

    #[test]
    fn latest_frame_mailbox_overwrites_unread_frames_and_tracks_drops() {
        assert_send_sync::<LatestFrameMailbox>();

        let mailbox = LatestFrameMailbox::new();
        assert!(!mailbox.has_pending());
        assert_eq!(mailbox.submitted_count(), 0);
        assert_eq!(mailbox.dropped_count(), 0);
        assert_eq!(mailbox.take_dropped_delta(), 0);
        assert!(mailbox.take_latest().is_none());

        assert!(!mailbox.push(sample_nv12_frame(16, 8, 100)));
        assert!(mailbox.push(sample_nv12_frame(16, 8, 200)));
        assert!(mailbox.push(sample_nv12_frame(16, 8, 300)));
        assert!(mailbox.push(sample_nv12_frame(16, 8, 400)));

        assert!(mailbox.has_pending());
        assert_eq!(mailbox.submitted_count(), 4);
        assert_eq!(mailbox.dropped_count(), 3);
        assert_eq!(mailbox.take_dropped_delta(), 3);
        assert_eq!(mailbox.take_dropped_delta(), 0);

        let latest = mailbox.take_latest().expect("latest frame present");
        assert_eq!(latest.pts_us, 400);
        assert!(!mailbox.has_pending());

        assert!(!mailbox.push(sample_nv12_frame(16, 8, 500)));
        assert!(mailbox.push(sample_nv12_frame(16, 8, 600)));
        assert_eq!(mailbox.submitted_count(), 6);
        assert_eq!(mailbox.dropped_count(), 4);
        assert_eq!(mailbox.take_dropped_delta(), 1);

        assert_eq!(mailbox.clear(), 1);
        assert_eq!(mailbox.clear(), 0);
        assert!(!mailbox.has_pending());
        assert_eq!(mailbox.dropped_count(), 5);
        assert_eq!(mailbox.take_dropped_delta(), 1);
    }

    #[test]
    fn error_display_messages_are_non_empty_english() {
        let err = VideoFrameError::InvalidExternalHandle;
        assert!(!err.to_string().is_empty());
        assert!(err.to_string().is_ascii());
    }

    #[test]
    fn validate_cpu_planes_rejects_stride_and_offset_overflow() {
        let data = vec![0u8; 64];
        let uv_plane = VideoFramePlane {
            offset_bytes: 16,
            stride_bytes: 4,
            width: 2,
            height: 2,
        };
        let overflow_stride = VideoFramePlane {
            offset_bytes: 0,
            stride_bytes: usize::MAX,
            width: 4,
            height: 4,
        };
        let err = VideoFramePayload::from_cpu_planes(
            4,
            4,
            VideoPixelFormat::Nv12,
            VideoColorSpace::bt709_limited(),
            0,
            data.clone(),
            vec![overflow_stride, uv_plane],
        )
        .unwrap_err();
        assert!(matches!(err, VideoFrameError::PlaneOutOfBounds { .. }));

        let overflow_offset = VideoFramePlane {
            offset_bytes: usize::MAX - 1,
            stride_bytes: 4,
            width: 4,
            height: 4,
        };
        let err2 = VideoFramePayload::from_cpu_planes(
            4,
            4,
            VideoPixelFormat::Nv12,
            VideoColorSpace::bt709_limited(),
            0,
            data,
            vec![overflow_offset, uv_plane],
        )
        .unwrap_err();
        assert!(matches!(err2, VideoFrameError::PlaneOutOfBounds { .. }));
    }
}
