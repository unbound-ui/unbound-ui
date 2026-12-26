use rustc_hash::FxHashMap;

use unbound_asset::{LatestFrameMailbox, VideoFrameError, VideoFramePayload, VideoPixelFormat};
use unbound_gpu::{ImageChannelMask, TextureBlurParams, VideoUploadTier};
use unbound_math::{Rect, Vec2};
use unbound_theme::Token;
use unbound_widgets::ObjectFit;

pub const DEFAULT_VIDEO_VRAM_BUDGET_BYTES: u64 = 256 * 1024 * 1024;

pub use unbound_asset::VideoSurfaceHandle;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VideoSurfaceState {
    PendingFirstFrame,
    Ready {
        slot: u32,
        width: u32,
        height: u32,
        format: VideoPixelFormat,
        vram_bytes: u64,
    },
    Resizing {
        prev_slot: u32,
        prev_width: u32,
        prev_height: u32,
        prev_format: VideoPixelFormat,
        pending_width: u32,
        pending_height: u32,
        pending_format: VideoPixelFormat,
        vram_bytes: u64,
    },
    Evicted {
        last_width: u32,
        last_height: u32,
        last_format: VideoPixelFormat,
    },
    UploadFailed {
        width: u32,
        height: u32,
        format: VideoPixelFormat,
    },
    Released,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VideoSurfaceOp {
    UploadFrame {
        handle: VideoSurfaceHandle,
        frame: VideoFramePayload,
        target_slot: Option<u32>,
    },
    Evict {
        handle: VideoSurfaceHandle,
        slot: u32,
    },
    Release {
        handle: VideoSurfaceHandle,
        slot: Option<u32>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VideoSurfaceMetrics {
    pub frame_upload_count: u64,
    pub frame_dropped_count: u64,
    pub active_surfaces: usize,
    pub vram_bytes: u64,
    pub eviction_count: u64,
    pub upload_failure_count: u64,
    pub upload_tier: VideoUploadTier,
}

#[derive(Clone, Debug, PartialEq)]
pub struct VideoSurfaceDesc {
    pub handle: VideoSurfaceHandle,
    pub size: Vec2,
    pub fit: ObjectFit,
    pub radius: [f32; 4],
    pub sample_uv: Option<Rect>,
    pub border_width: f32,
    pub border_color: Token,
    pub tint: Token,
    pub opacity: f32,
    pub placeholder_color: Token,
    pub alt: Option<String>,
    pub z: u16,
    pub channel_mask: ImageChannelMask,
    pub enable_alpha: bool,
    pub interactive: bool,
    pub rotation: f32,
    pub flip_x: bool,
    pub flip_y: bool,
    pub blur: TextureBlurParams,
    pub tiling_mode: unbound_widgets::TilingMode,
    pub tiling_viewport: Option<Rect>,
    pub tile_rect: Option<Rect>,
    pub compare_diff: Option<crate::CompareDiffBinding>,
    pub no_aa: bool,
}

impl VideoSurfaceDesc {
    #[must_use]
    pub fn new(handle: VideoSurfaceHandle, size: Vec2) -> Self {
        Self {
            handle,
            size,
            fit: ObjectFit::Contain,
            radius: [0.0; 4],
            sample_uv: None,
            border_width: 0.0,
            border_color: Token::NONE,
            tint: Token::NONE,
            opacity: 1.0,
            placeholder_color: Token::SURFACE_SUNKEN,
            alt: None,
            z: 690,
            channel_mask: ImageChannelMask::Rgba,
            enable_alpha: true,
            interactive: false,
            rotation: 0.0,
            flip_x: false,
            flip_y: false,
            blur: TextureBlurParams::NONE,
            tiling_mode: unbound_widgets::TilingMode::None,
            tiling_viewport: None,
            tile_rect: None,
            compare_diff: None,
            no_aa: false,
        }
    }

    #[must_use]
    pub const fn with_fit(mut self, fit: ObjectFit) -> Self {
        self.fit = fit;
        self
    }

    #[must_use]
    pub const fn with_tiling_mode(mut self, mode: unbound_widgets::TilingMode) -> Self {
        self.tiling_mode = mode;
        self
    }

    #[must_use]
    pub const fn with_tiling_viewport(mut self, viewport: Rect) -> Self {
        self.tiling_viewport = Some(viewport);
        self
    }

    #[must_use]
    pub const fn with_tile_rect(mut self, tile_rect: Rect) -> Self {
        self.tile_rect = Some(tile_rect);
        self
    }

    #[must_use]
    pub const fn with_radius(mut self, radius: f32) -> Self {
        self.radius = [radius; 4];
        self
    }

    #[must_use]
    pub const fn with_radii(mut self, radii: [f32; 4]) -> Self {
        self.radius = radii;
        self
    }

    #[must_use]
    pub const fn with_sample_uv(mut self, uv: Rect) -> Self {
        self.sample_uv = Some(uv);
        self
    }

    #[must_use]
    pub const fn with_border(mut self, width: f32, color: Token) -> Self {
        self.border_width = width;
        self.border_color = color;
        self
    }

    #[must_use]
    pub const fn with_tint(mut self, tint: Token) -> Self {
        self.tint = tint;
        self
    }

    #[must_use]
    pub const fn with_opacity(mut self, opacity: f32) -> Self {
        self.opacity = opacity;
        self
    }

    #[must_use]
    pub const fn with_placeholder_color(mut self, color: Token) -> Self {
        self.placeholder_color = color;
        self
    }

    #[must_use]
    pub fn with_alt(mut self, alt: impl Into<String>) -> Self {
        self.alt = Some(alt.into());
        self
    }

    #[must_use]
    pub const fn with_z(mut self, z: u16) -> Self {
        self.z = z;
        self
    }

    #[must_use]
    pub const fn with_channel_mask(mut self, mask: ImageChannelMask) -> Self {
        self.channel_mask = mask;
        self
    }

    #[must_use]
    pub const fn channel_mask(self, mask: ImageChannelMask) -> Self {
        self.with_channel_mask(mask)
    }

    #[must_use]
    pub const fn with_enable_alpha(mut self, enable: bool) -> Self {
        self.enable_alpha = enable;
        self
    }

    #[must_use]
    pub const fn enable_alpha(self, enable: bool) -> Self {
        self.with_enable_alpha(enable)
    }

    #[must_use]
    pub const fn with_interactive(mut self, interactive: bool) -> Self {
        self.interactive = interactive;
        self
    }

    #[must_use]
    pub const fn with_blur(mut self, blur: TextureBlurParams) -> Self {
        self.blur = blur;
        self
    }

    #[must_use]
    pub const fn with_blur_radius(mut self, radius: f32) -> Self {
        self.blur.radius = radius;
        self
    }

    #[must_use]
    pub const fn with_rotation(mut self, radians: f32) -> Self {
        self.rotation = radians;
        self
    }

    #[must_use]
    pub const fn with_flip(mut self, flip_x: bool, flip_y: bool) -> Self {
        self.flip_x = flip_x;
        self.flip_y = flip_y;
        self
    }

    #[must_use]
    pub const fn with_blur_darken(mut self, alpha: f32, color: [u8; 4]) -> Self {
        self.blur.darken_alpha = alpha;
        self.blur.darken_color = color;
        self
    }

    #[must_use]
    pub const fn with_compare_diff(
        mut self,
        secondary: crate::CompareSecondarySource,
        params: unbound_gpu::CompareDiffParams,
    ) -> Self {
        self.compare_diff = Some(crate::CompareDiffBinding { secondary, params });
        self
    }

    #[must_use]
    pub const fn compare_diff(mut self, binding: Option<crate::CompareDiffBinding>) -> Self {
        self.compare_diff = binding;
        self
    }

    #[must_use]
    pub const fn with_no_aa(mut self, no_aa: bool) -> Self {
        self.no_aa = no_aa;
        self
    }
}

#[derive(Debug)]
struct VideoSurfaceRecord {
    state: VideoSurfaceState,
    mailbox: LatestFrameMailbox,
    last_visible_frame: u64,
    created_seq: u64,
}

#[derive(Debug)]
pub(crate) struct VideoSurfaceManager {
    surfaces: FxHashMap<VideoSurfaceHandle, VideoSurfaceRecord>,
    pending_ops: Vec<VideoSurfaceOp>,
    next_handle_id: u64,
    next_created_seq: u64,
    vram_budget_bytes: u64,
    upload_tier: VideoUploadTier,
    frame_upload_count: u64,
    frame_dropped_count: u64,
    eviction_count: u64,
    upload_failure_count: u64,
    last_frame_index: u64,
    pending_dirty: bool,
}

impl Default for VideoSurfaceManager {
    fn default() -> Self {
        Self::new()
    }
}

impl VideoSurfaceManager {
    #[must_use]
    pub(crate) fn new() -> Self {
        Self {
            surfaces: FxHashMap::default(),
            pending_ops: Vec::new(),
            next_handle_id: 1,
            next_created_seq: 1,
            vram_budget_bytes: DEFAULT_VIDEO_VRAM_BUDGET_BYTES,
            upload_tier: VideoUploadTier::HeadlessStub,
            frame_upload_count: 0,
            frame_dropped_count: 0,
            eviction_count: 0,
            upload_failure_count: 0,
            last_frame_index: 0,
            pending_dirty: false,
        }
    }

    pub(crate) fn take_dirty(&mut self) -> bool {
        core::mem::take(&mut self.pending_dirty)
    }

    pub(crate) fn create_surface(&mut self) -> VideoSurfaceHandle {
        let handle = VideoSurfaceHandle(self.next_handle_id);
        self.next_handle_id = self.next_handle_id.wrapping_add(1).max(1);
        let created_seq = self.next_created_seq;
        self.next_created_seq = self.next_created_seq.wrapping_add(1);
        self.surfaces.insert(
            handle,
            VideoSurfaceRecord {
                state: VideoSurfaceState::PendingFirstFrame,
                mailbox: LatestFrameMailbox::new(),
                last_visible_frame: 0,
                created_seq,
            },
        );
        handle
    }

    pub(crate) fn submit_frame(
        &mut self,
        handle: VideoSurfaceHandle,
        frame: VideoFramePayload,
    ) -> Result<(), VideoFrameError> {
        frame.validate()?;
        let Some(record) = self.surfaces.get_mut(&handle) else {
            return Ok(());
        };
        if matches!(record.state, VideoSurfaceState::Released) {
            return Ok(());
        }
        let _ = record.mailbox.push(frame);
        self.pending_dirty = true;
        Ok(())
    }

    pub(crate) fn release_surface(&mut self, handle: VideoSurfaceHandle) {
        let Some(record) = self.surfaces.get_mut(&handle) else {
            return;
        };
        if matches!(record.state, VideoSurfaceState::Released) {
            return;
        }
        self.frame_dropped_count = self
            .frame_dropped_count
            .saturating_add(record.mailbox.take_dropped_delta());
        let _ = record.mailbox.take_latest();
        let active_slot = match record.state {
            VideoSurfaceState::Ready { slot, .. } => Some(slot),
            VideoSurfaceState::Resizing { prev_slot, .. } => Some(prev_slot),
            VideoSurfaceState::PendingFirstFrame
            | VideoSurfaceState::Evicted { .. }
            | VideoSurfaceState::UploadFailed { .. }
            | VideoSurfaceState::Released => None,
        };
        record.state = VideoSurfaceState::Released;
        self.pending_ops.push(VideoSurfaceOp::Release {
            handle,
            slot: active_slot,
        });
        self.pending_dirty = true;
    }

    #[must_use]
    pub(crate) fn state(&self, handle: VideoSurfaceHandle) -> Option<&VideoSurfaceState> {
        self.surfaces.get(&handle).map(|record| &record.state)
    }

    #[must_use]
    pub(crate) fn slot(&self, handle: VideoSurfaceHandle) -> Option<(u32, u32, u32)> {
        match self.surfaces.get(&handle)?.state {
            VideoSurfaceState::Ready {
                slot,
                width,
                height,
                ..
            } => Some((slot, width, height)),
            VideoSurfaceState::Resizing {
                prev_slot,
                prev_width,
                prev_height,
                ..
            } => Some((prev_slot, prev_width, prev_height)),
            VideoSurfaceState::PendingFirstFrame
            | VideoSurfaceState::Evicted { .. }
            | VideoSurfaceState::UploadFailed { .. }
            | VideoSurfaceState::Released => None,
        }
    }

    pub(crate) fn mark_visible(&mut self, handle: VideoSurfaceHandle, frame_index: u64) {
        self.last_frame_index = self.last_frame_index.max(frame_index);
        if let Some(record) = self.surfaces.get_mut(&handle) {
            if !matches!(record.state, VideoSurfaceState::Released) {
                record.last_visible_frame = record.last_visible_frame.max(frame_index);
            }
        }
    }

    pub(crate) fn set_vram_budget_bytes(&mut self, budget: u64) {
        self.vram_budget_bytes = budget;
        if self.total_vram_bytes() > self.vram_budget_bytes {
            self.pending_dirty = true;
        }
    }

    #[must_use]
    pub(crate) const fn vram_budget_bytes(&self) -> u64 {
        self.vram_budget_bytes
    }

    pub(crate) fn set_upload_tier(&mut self, tier: VideoUploadTier) {
        self.upload_tier = tier;
    }

    pub(crate) fn drain_ops(&mut self, frame_index: u64) -> Vec<VideoSurfaceOp> {
        self.last_frame_index = self.last_frame_index.max(frame_index);
        let mut ops = core::mem::take(&mut self.pending_ops);

        let mut handles: Vec<VideoSurfaceHandle> = self.surfaces.keys().copied().collect();
        handles.sort_by_key(|handle| handle.0);

        for handle in handles {
            let Some(record) = self.surfaces.get_mut(&handle) else {
                continue;
            };
            self.frame_dropped_count = self
                .frame_dropped_count
                .saturating_add(record.mailbox.take_dropped_delta());
            if matches!(record.state, VideoSurfaceState::Released) {
                continue;
            }
            let Some(frame) = record.mailbox.take_latest() else {
                continue;
            };

            let target_slot = match record.state {
                VideoSurfaceState::PendingFirstFrame
                | VideoSurfaceState::Evicted { .. }
                | VideoSurfaceState::UploadFailed { .. } => None,
                VideoSurfaceState::Ready {
                    slot,
                    width,
                    height,
                    format,
                    vram_bytes,
                } => {
                    if width == frame.width && height == frame.height && format == frame.format {
                        Some(slot)
                    } else {
                        record.state = VideoSurfaceState::Resizing {
                            prev_slot: slot,
                            prev_width: width,
                            prev_height: height,
                            prev_format: format,
                            pending_width: frame.width,
                            pending_height: frame.height,
                            pending_format: frame.format,
                            vram_bytes,
                        };
                        None
                    }
                }
                VideoSurfaceState::Resizing {
                    prev_slot,
                    prev_width,
                    prev_height,
                    prev_format,
                    vram_bytes,
                    ..
                } => {
                    record.state = VideoSurfaceState::Resizing {
                        prev_slot,
                        prev_width,
                        prev_height,
                        prev_format,
                        pending_width: frame.width,
                        pending_height: frame.height,
                        pending_format: frame.format,
                        vram_bytes,
                    };
                    None
                }
                VideoSurfaceState::Released => continue,
            };

            self.frame_upload_count = self.frame_upload_count.saturating_add(1);
            ops.push(VideoSurfaceOp::UploadFrame {
                handle,
                frame,
                target_slot,
            });
        }

        self.evict_over_budget(frame_index, &mut ops);
        ops
    }

    pub(crate) fn commit_slot(
        &mut self,
        handle: VideoSurfaceHandle,
        slot: u32,
        width: u32,
        height: u32,
        format: VideoPixelFormat,
        vram_bytes: u64,
    ) -> Option<u32> {
        let record = self.surfaces.get_mut(&handle)?;
        if matches!(record.state, VideoSurfaceState::Released) {
            return Some(slot);
        }

        let (old_slot, visual_binding_changed) = match record.state {
            VideoSurfaceState::Ready {
                slot: prev_slot,
                width: prev_width,
                height: prev_height,
                ..
            } => {
                let stale = (prev_slot != slot).then_some(prev_slot);
                let changed = prev_slot != slot || prev_width != width || prev_height != height;
                (stale, changed)
            }
            VideoSurfaceState::Resizing { prev_slot, .. } => {
                let stale = (prev_slot != slot).then_some(prev_slot);
                (stale, true)
            }
            VideoSurfaceState::PendingFirstFrame
            | VideoSurfaceState::Evicted { .. }
            | VideoSurfaceState::UploadFailed { .. } => (None, true),
            VideoSurfaceState::Released => return Some(slot),
        };

        record.state = VideoSurfaceState::Ready {
            slot,
            width,
            height,
            format,
            vram_bytes,
        };
        if visual_binding_changed {
            self.pending_dirty = true;
        }

        let frame_index = self.last_frame_index;
        let prev_ops_len = self.pending_ops.len();
        let mut evicted_ops = Vec::new();
        self.evict_over_budget(frame_index, &mut evicted_ops);
        if !evicted_ops.is_empty() {
            self.pending_ops.extend(evicted_ops);
            if self.pending_ops.len() > prev_ops_len {
                self.pending_dirty = true;
            }
        }

        old_slot
    }

    pub(crate) fn mark_upload_failed(
        &mut self,
        handle: VideoSurfaceHandle,
        width: u32,
        height: u32,
        format: VideoPixelFormat,
    ) -> Option<u32> {
        self.upload_failure_count = self.upload_failure_count.saturating_add(1);
        let record = self.surfaces.get_mut(&handle)?;
        if matches!(record.state, VideoSurfaceState::Released) {
            return None;
        }
        let stale_slot = match record.state {
            VideoSurfaceState::Ready { slot, .. } => Some(slot),
            VideoSurfaceState::Resizing { prev_slot, .. } => Some(prev_slot),
            VideoSurfaceState::PendingFirstFrame
            | VideoSurfaceState::Evicted { .. }
            | VideoSurfaceState::UploadFailed { .. }
            | VideoSurfaceState::Released => None,
        };
        record.state = VideoSurfaceState::UploadFailed {
            width,
            height,
            format,
        };
        self.pending_dirty = true;
        stale_slot
    }

    #[must_use]
    pub(crate) fn metrics(&self) -> VideoSurfaceMetrics {
        let mut active_surfaces = 0usize;
        let mut vram_bytes = 0u64;
        for record in self.surfaces.values() {
            match record.state {
                VideoSurfaceState::Ready {
                    vram_bytes: bytes, ..
                }
                | VideoSurfaceState::Resizing {
                    vram_bytes: bytes, ..
                } => {
                    active_surfaces += 1;
                    vram_bytes = vram_bytes.saturating_add(bytes);
                }
                VideoSurfaceState::PendingFirstFrame
                | VideoSurfaceState::Evicted { .. }
                | VideoSurfaceState::UploadFailed { .. }
                | VideoSurfaceState::Released => {}
            }
        }
        VideoSurfaceMetrics {
            frame_upload_count: self.frame_upload_count,
            frame_dropped_count: self.frame_dropped_count,
            active_surfaces,
            vram_bytes,
            eviction_count: self.eviction_count,
            upload_failure_count: self.upload_failure_count,
            upload_tier: self.upload_tier,
        }
    }

    pub(crate) fn invalidate_all(&mut self) {
        self.pending_ops.clear();
        for record in self.surfaces.values_mut() {
            let _ = record.mailbox.take_latest();
            match record.state {
                VideoSurfaceState::Ready {
                    width,
                    height,
                    format,
                    ..
                } => {
                    record.state = VideoSurfaceState::Evicted {
                        last_width: width,
                        last_height: height,
                        last_format: format,
                    };
                }
                VideoSurfaceState::Resizing {
                    prev_width,
                    prev_height,
                    prev_format,
                    ..
                } => {
                    record.state = VideoSurfaceState::Evicted {
                        last_width: prev_width,
                        last_height: prev_height,
                        last_format: prev_format,
                    };
                }
                VideoSurfaceState::PendingFirstFrame
                | VideoSurfaceState::Evicted { .. }
                | VideoSurfaceState::UploadFailed { .. }
                | VideoSurfaceState::Released => {}
            }
        }
        self.pending_dirty = true;
    }

    fn total_vram_bytes(&self) -> u64 {
        let mut total = 0u64;
        for record in self.surfaces.values() {
            match record.state {
                VideoSurfaceState::Ready { vram_bytes, .. }
                | VideoSurfaceState::Resizing { vram_bytes, .. } => {
                    total = total.saturating_add(vram_bytes);
                }
                VideoSurfaceState::PendingFirstFrame
                | VideoSurfaceState::Evicted { .. }
                | VideoSurfaceState::UploadFailed { .. }
                | VideoSurfaceState::Released => {}
            }
        }
        total
    }

    fn evict_over_budget(&mut self, frame_index: u64, ops: &mut Vec<VideoSurfaceOp>) {
        let mut total = self.total_vram_bytes();
        if total <= self.vram_budget_bytes {
            return;
        }

        let mut candidates: Vec<(u64, u64, VideoSurfaceHandle)> = self
            .surfaces
            .iter()
            .filter_map(|(&handle, record)| {
                let is_resident = matches!(
                    record.state,
                    VideoSurfaceState::Ready { .. } | VideoSurfaceState::Resizing { .. }
                );
                if is_resident && record.last_visible_frame < frame_index {
                    Some((record.last_visible_frame, record.created_seq, handle))
                } else {
                    None
                }
            })
            .collect();
        candidates.sort_by_key(|&(last_visible, seq, handle)| (last_visible, seq, handle.0));

        for (_, _, handle) in candidates {
            if total <= self.vram_budget_bytes {
                break;
            }
            let Some(record) = self.surfaces.get_mut(&handle) else {
                continue;
            };
            let evicted = match record.state {
                VideoSurfaceState::Ready {
                    slot,
                    width,
                    height,
                    format,
                    vram_bytes,
                } => Some((slot, width, height, format, vram_bytes)),
                VideoSurfaceState::Resizing {
                    prev_slot,
                    prev_width,
                    prev_height,
                    prev_format,
                    vram_bytes,
                    ..
                } => Some((prev_slot, prev_width, prev_height, prev_format, vram_bytes)),
                VideoSurfaceState::PendingFirstFrame
                | VideoSurfaceState::Evicted { .. }
                | VideoSurfaceState::UploadFailed { .. }
                | VideoSurfaceState::Released => None,
            };
            if let Some((slot, last_width, last_height, last_format, vram_bytes)) = evicted {
                record.state = VideoSurfaceState::Evicted {
                    last_width,
                    last_height,
                    last_format,
                };
                total = total.saturating_sub(vram_bytes);
                self.eviction_count = self.eviction_count.saturating_add(1);
                ops.push(VideoSurfaceOp::Evict { handle, slot });
            }
        }
    }
}
