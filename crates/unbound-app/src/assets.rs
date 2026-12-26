use std::sync::Arc;

use rustc_hash::{FxHashMap, FxHashSet};
use unbound_icons::ICON_RGBA8_BASE_LAYER;

use unbound_asset::{
    AssetError, AssetId, AssetKind, AssetPipeline, AtlasPageId, Completed,
    CompressedTexturePayload, PipelineConfig, UploadPacingBudget, VideoFrameError,
    VideoFramePayload, VideoPixelFormat,
};
use unbound_gpu::atlas::{
    AtlasKind, AtlasUpload, INITIAL_PAGE_SIZE, PAGE_SIZE, page_size_tier_for_extent,
};
use unbound_gpu::device::{CompressedTextureCapabilities, GpuError};
use unbound_gpu::frame::{ExternalTextureFormat, ManagedExternalTextureDesc};
#[cfg(test)]
use unbound_gpu::pipeline::EXTERNAL_TEXTURE_BASE;
use unbound_gpu::{
    ExternalImageDesc, ExternalTextureFilter, MAX_SUB_REGION_BLUR_SLOTS, TextureAddressMode,
    TextureBlurParams, TextureBlurSourceKey, TileAtlasPagePreset, VideoUploadTier,
};
use unbound_math::{Rect, Vec2};
use unbound_text::TextEngine;
use unbound_widgets::{ImageAssetResolver, ResolvedImage};

use crate::DirtyFlags;
use crate::bc7_assets::{Bc7AssetPool, Bc7GpuOp, CompressedAssetState};
use crate::tile_assets::{TileAtlasHandle, TileAtlasOp, TileAtlasPool};
use crate::video::{
    VideoSurfaceHandle, VideoSurfaceManager, VideoSurfaceMetrics, VideoSurfaceOp, VideoSurfaceState,
};

pub const DEFAULT_DEDUP_ZERO_REF_RETAIN_FRAMES: u64 = 60;

pub const SHELF_ATLAS_MAX_LAYERS: u32 = ICON_RGBA8_BASE_LAYER;

#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct ContentHash128(pub(crate) u128);

pub(crate) struct ContentHasher128 {
    h1: u64,
    h2: u64,
    total_len: u64,
    buf: [u8; 16],
    buf_len: usize,
}

impl ContentHasher128 {
    const C1: u64 = 0x87c3_7b91_1142_53d5;
    const C2: u64 = 0x4cf5_ad43_2745_937f;

    #[must_use]
    pub(crate) fn new(domain: &[u8]) -> Self {
        let mut hasher = Self {
            h1: 0x9e37_79b9_7f4a_7c15,
            h2: 0xc2b2_ae3d_27d4_eb4f,
            total_len: 0,
            buf: [0u8; 16],
            buf_len: 0,
        };
        hasher.write_bytes(domain);
        hasher
    }

    #[inline]
    fn fmix64(mut k: u64) -> u64 {
        k ^= k >> 33;
        k = k.wrapping_mul(0xff51_afd7_ed55_8ccd);
        k ^= k >> 33;
        k = k.wrapping_mul(0xc4ce_b9fe_1a85_ec53);
        k ^= k >> 33;
        k
    }

    #[inline]
    fn mix_block(&mut self, block: [u8; 16]) {
        let mut k1 = u64::from_le_bytes([
            block[0], block[1], block[2], block[3], block[4], block[5], block[6], block[7],
        ]);
        let mut k2 = u64::from_le_bytes([
            block[8], block[9], block[10], block[11], block[12], block[13], block[14], block[15],
        ]);

        k1 = k1
            .wrapping_mul(Self::C1)
            .rotate_left(31)
            .wrapping_mul(Self::C2);
        self.h1 ^= k1;
        self.h1 = self
            .h1
            .rotate_left(27)
            .wrapping_add(self.h2)
            .wrapping_mul(5)
            .wrapping_add(0x52dc_e729);

        k2 = k2
            .wrapping_mul(Self::C2)
            .rotate_left(33)
            .wrapping_mul(Self::C1);
        self.h2 ^= k2;
        self.h2 = self
            .h2
            .rotate_left(31)
            .wrapping_add(self.h1)
            .wrapping_mul(5)
            .wrapping_add(0x3849_5ab5);
    }

    fn write_raw(&mut self, mut bytes: &[u8]) {
        self.total_len = self.total_len.wrapping_add(bytes.len() as u64);
        if self.buf_len > 0 {
            let need = 16 - self.buf_len;
            if bytes.len() < need {
                self.buf[self.buf_len..self.buf_len + bytes.len()].copy_from_slice(bytes);
                self.buf_len += bytes.len();
                return;
            }
            self.buf[self.buf_len..16].copy_from_slice(&bytes[..need]);
            let block = self.buf;
            self.buf_len = 0;
            self.mix_block(block);
            bytes = &bytes[need..];
        }
        let mut chunks = bytes.chunks_exact(16);
        for chunk in &mut chunks {
            let mut block = [0u8; 16];
            block.copy_from_slice(chunk);
            self.mix_block(block);
        }
        let rem = chunks.remainder();
        if !rem.is_empty() {
            self.buf[..rem.len()].copy_from_slice(rem);
            self.buf_len = rem.len();
        }
    }

    #[inline]
    pub(crate) fn write_u8(&mut self, value: u8) {
        self.write_raw(&[value]);
    }

    #[inline]
    pub(crate) fn write_bool(&mut self, value: bool) {
        self.write_u8(u8::from(value));
    }

    #[inline]
    pub(crate) fn write_u32(&mut self, value: u32) {
        self.write_raw(&value.to_le_bytes());
    }

    #[inline]
    pub(crate) fn write_u64(&mut self, value: u64) {
        self.write_raw(&value.to_le_bytes());
    }

    #[inline]
    pub(crate) fn write_bytes(&mut self, bytes: &[u8]) {
        self.write_u64(bytes.len() as u64);
        self.write_raw(bytes);
    }

    #[must_use]
    pub(crate) fn finish(mut self) -> ContentHash128 {
        if self.buf_len > 0 {
            let mut k1 = 0u64;
            let mut k2 = 0u64;
            let rem = &self.buf[..self.buf_len];
            for (i, &b) in rem.iter().enumerate() {
                if i < 8 {
                    k1 |= u64::from(b) << (i * 8);
                } else {
                    k2 |= u64::from(b) << ((i - 8) * 8);
                }
            }
            if self.buf_len > 8 {
                k2 = k2
                    .wrapping_mul(Self::C2)
                    .rotate_left(33)
                    .wrapping_mul(Self::C1);
                self.h2 ^= k2;
            }
            k1 = k1
                .wrapping_mul(Self::C1)
                .rotate_left(31)
                .wrapping_mul(Self::C2);
            self.h1 ^= k1;
        }

        self.h1 ^= self.total_len;
        self.h2 ^= self.total_len;
        self.h1 = self.h1.wrapping_add(self.h2);
        self.h2 = self.h2.wrapping_add(self.h1);
        self.h1 = Self::fmix64(self.h1);
        self.h2 = Self::fmix64(self.h2);
        self.h1 = self.h1.wrapping_add(self.h2);
        self.h2 = self.h2.wrapping_add(self.h1);
        ContentHash128((u128::from(self.h2) << 64) | u128::from(self.h1))
    }
}

fn external_format_tag(format: ExternalTextureFormat) -> u8 {
    match format {
        ExternalTextureFormat::Rgba8Unorm => 1,
        ExternalTextureFormat::Rgba16Float => 2,
        ExternalTextureFormat::R32Float => 3,
        ExternalTextureFormat::Bgra8Unorm => 4,
    }
}

fn external_filter_tag(filter: ExternalTextureFilter) -> u8 {
    match filter {
        ExternalTextureFilter::Linear => 1,
        ExternalTextureFilter::Nearest => 2,
        ExternalTextureFilter::Trilinear => 3,
        ExternalTextureFilter::Bicubic => 4,
        ExternalTextureFilter::Mitchell => 5,
        ExternalTextureFilter::Lanczos2 => 6,
        ExternalTextureFilter::Lanczos3 => 7,
    }
}

fn address_mode_tag(mode: TextureAddressMode) -> u8 {
    match mode {
        TextureAddressMode::ClampToEdge => 1,
        TextureAddressMode::Repeat => 2,
        TextureAddressMode::MirroredRepeat => 3,
    }
}

fn hash_png_encoded(bytes: &[u8]) -> ContentHash128 {
    let mut h = ContentHasher128::new(b"png-encoded-v1");
    h.write_bytes(bytes);
    h.finish()
}

fn hash_png_decoded(width: u32, height: u32, rgba: &[u8]) -> ContentHash128 {
    let mut h = ContentHasher128::new(b"png-rgba8-v1");
    h.write_u8(external_format_tag(ExternalTextureFormat::Rgba8Unorm));
    h.write_u32(width);
    h.write_u32(height);
    h.write_bytes(rgba);
    h.finish()
}

#[expect(
    clippy::too_many_arguments,
    reason = "content key must bind full format, extent, mip, color space and sampler tuple"
)]
fn hash_external_texture_content(
    format: ExternalTextureFormat,
    width: u32,
    height: u32,
    mip_levels: u32,
    srgb: bool,
    filter: ExternalTextureFilter,
    address_mode: TextureAddressMode,
    data: &[u8],
) -> ContentHash128 {
    let mut h = ContentHasher128::new(b"external-texture-v1");
    h.write_u8(external_format_tag(format));
    h.write_u32(width);
    h.write_u32(height);
    h.write_u32(mip_levels);
    h.write_bool(srgb);
    h.write_u8(external_filter_tag(filter));
    h.write_u8(address_mode_tag(address_mode));
    h.write_bytes(data);
    h.finish()
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct ExternalTextureHandle(pub u64);

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum ExternalTextureState {
    Pending,
    Ready { slot: u32, width: u32, height: u32 },
    Failed,
    Released,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct StaticSdrPreviewSlot {
    pub handle: ExternalTextureHandle,
    pub slot: u32,
    pub width: u32,
    pub height: u32,
    pub srgb: bool,
    pub hardware_srgb: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ExternalTextureOp {
    Upload {
        handle: ExternalTextureHandle,
        width: u32,
        height: u32,
        srgb: bool,
        filter: ExternalTextureFilter,
        address_mode: TextureAddressMode,
        rgba: Vec<u8>,
    },
    Update {
        handle: ExternalTextureHandle,
        width: u32,
        height: u32,
        rgba: Vec<u8>,
    },
    SetSampler {
        handle: ExternalTextureHandle,
        filter: ExternalTextureFilter,
        address_mode: TextureAddressMode,
    },
    Release {
        handle: ExternalTextureHandle,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ManagedExternalTextureOp {
    Upload {
        handle: ExternalTextureHandle,
        desc: ManagedExternalTextureDesc,
        data: Vec<u8>,
    },
    Update {
        handle: ExternalTextureHandle,
        desc: ManagedExternalTextureDesc,
        data: Vec<u8>,
    },
    ImportWin32 {
        handle: ExternalTextureHandle,
        desc: ExternalImageDesc,
    },
    RegisterView {
        handle: ExternalTextureHandle,
        raw_image_view: u64,
        raw_sampler: u64,
        width: u32,
        height: u32,
    },
    BindSnapshot {
        handle: ExternalTextureHandle,
        snapshot_id: u64,
        width: u32,
        height: u32,
        in_place: bool,
    },
    Release {
        handle: ExternalTextureHandle,
    },
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub struct TextureBlurRequest {
    pub source_slot: u32,
    pub source_uv_rect: [f32; 4],
    pub width: u32,
    pub height: u32,
    pub logical_size: Option<(u32, u32)>,
    pub source_generation: u64,
    pub params: TextureBlurParams,
}

impl TextureBlurRequest {
    #[must_use]
    pub fn source_key(&self) -> TextureBlurSourceKey {
        TextureBlurSourceKey::sub_rect_with_radius_and_tier(
            self.source_slot,
            self.source_uv_rect,
            self.params.radius,
            self.params.quality_tier,
        )
    }
}

#[derive(Copy, Clone, Debug)]
struct ExternalTextureRecord {
    state: ExternalTextureState,
    width: u32,
    height: u32,
    srgb: bool,
    hardware_srgb: bool,
    format: ExternalTextureFormat,
    mip_levels: u32,
    filter: ExternalTextureFilter,
    address_mode: TextureAddressMode,
    managed_pipeline: bool,
    physical_handle: ExternalTextureHandle,
    content_key: Option<ContentHash128>,
}

#[derive(Copy, Clone, Debug)]
struct ExternalContentEntry {
    physical_handle: ExternalTextureHandle,
    state: ExternalTextureState,
}

#[derive(Clone, Debug)]
struct PngContentEntry {
    allocation: Allocation,
    ref_count: usize,
    zero_ref_since: Option<u64>,
    encoded_hashes: Vec<ContentHash128>,
}

impl ExternalTextureRecord {
    #[must_use]
    const fn total_bytes(&self) -> u64 {
        ManagedExternalTextureDesc::new_with_format(self.width, self.height, self.format)
            .with_mip_levels(self.mip_levels)
            .total_bytes()
    }
}

fn validate_rgba8_len(width: u32, height: u32, len: usize) -> bool {
    if width == 0 || height == 0 {
        return false;
    }
    let expected = (width as usize)
        .checked_mul(height as usize)
        .and_then(|pixels| pixels.checked_mul(4));
    expected == Some(len)
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub enum AssetResidency {
    Loading,
    Ready { layer: u32, uv: Rect, size: Vec2 },
    Failed,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
struct Allocation {
    layer: u32,
    x: u32,
    y: u32,
    width: u32,
    height: u32,
}

impl Allocation {
    fn uv_for_page_size(self, page_size: u32) -> Rect {
        let page = page_size.max(1) as f32;
        Rect::new(
            self.x as f32 / page,
            self.y as f32 / page,
            self.width as f32 / page,
            self.height as f32 / page,
        )
    }
}

#[derive(Debug, Default)]
struct ShelfAtlas {
    layer: u32,
    shelf_y: u32,
    shelf_height: u32,
    cursor_x: u32,
    page_sizes: Vec<u32>,
    free_rects: Vec<Allocation>,
    live_count: usize,
    active_pages_count: u32,
}

impl ShelfAtlas {
    const PADDING: u32 = 1;

    fn page_size(&self, layer: u32) -> u32 {
        self.page_sizes
            .get(layer as usize)
            .copied()
            .unwrap_or(INITIAL_PAGE_SIZE)
    }

    fn uv_for_allocation(&self, allocation: Allocation) -> Rect {
        allocation.uv_for_page_size(self.page_size(allocation.layer))
    }

    fn ensure_layer_size(&mut self, layer: u32, min_size: u32) -> bool {
        let idx = layer as usize;
        let target = page_size_tier_for_extent(min_size).unwrap_or(PAGE_SIZE);
        let existed = idx < self.page_sizes.len();
        if self.page_sizes.len() <= idx {
            self.page_sizes.resize(idx + 1, INITIAL_PAGE_SIZE);
        }
        let current = self.page_sizes[idx];
        if target > current {
            self.page_sizes[idx] = target;
            existed
        } else {
            false
        }
    }

    fn total_estimated_vram_bytes(&self) -> u64 {
        (0..self.active_pages_count).fold(0u64, |acc, layer| {
            let size = u64::from(self.page_size(layer));
            acc.saturating_add(size.saturating_mul(size).saturating_mul(4))
        })
    }

    #[cfg(test)]
    fn allocate(&mut self, width: u32, height: u32) -> Option<Allocation> {
        self.allocate_tracked(width, height)
            .map(|(allocation, _)| allocation)
    }

    fn allocate_tracked(&mut self, width: u32, height: u32) -> Option<(Allocation, Option<u32>)> {
        if width == 0 || height == 0 || width > PAGE_SIZE || height > PAGE_SIZE {
            return None;
        }

        if let Some((best_idx, _)) = self
            .free_rects
            .iter()
            .enumerate()
            .filter(|(_, rect)| rect.width >= width && rect.height >= height)
            .min_by_key(|(_, rect)| {
                (
                    u64::from(rect.width) * u64::from(rect.height),
                    rect.layer,
                    rect.y,
                    rect.x,
                )
            })
        {
            let free = self.free_rects.swap_remove(best_idx);
            let allocation = Allocation {
                layer: free.layer,
                x: free.x,
                y: free.y,
                width,
                height,
            };
            if free.width > width.saturating_add(Self::PADDING) {
                self.free_rects.push(Allocation {
                    layer: free.layer,
                    x: free.x + width + Self::PADDING,
                    y: free.y,
                    width: free.width - width - Self::PADDING,
                    height: free.height,
                });
            }
            if free.height > height.saturating_add(Self::PADDING) {
                self.free_rects.push(Allocation {
                    layer: free.layer,
                    x: free.x,
                    y: free.y + height + Self::PADDING,
                    width,
                    height: free.height - height - Self::PADDING,
                });
            }
            self.live_count = self.live_count.saturating_add(1);
            self.active_pages_count = self
                .active_pages_count
                .max(allocation.layer.saturating_add(1));
            return Some((allocation, None));
        }

        let mut next_layer = self.layer;
        let mut next_shelf_y = self.shelf_y;
        let mut next_shelf_height = self.shelf_height;
        let mut next_cursor_x = self.cursor_x;
        let mut resized_layer = None;

        let current_page_size = self.page_size(next_layer);
        let fits_same_shelf = next_cursor_x.saturating_add(width) <= current_page_size
            && next_shelf_y.saturating_add(height) <= current_page_size;
        let wrapped_y = next_shelf_y.saturating_add(next_shelf_height);
        let fits_next_shelf =
            width <= current_page_size && wrapped_y.saturating_add(height) <= current_page_size;

        if fits_same_shelf {
            let _ = self.ensure_layer_size(next_layer, current_page_size);
        } else if fits_next_shelf {
            next_shelf_y = wrapped_y;
            next_shelf_height = 0;
            next_cursor_x = 0;
            let _ = self.ensure_layer_size(next_layer, current_page_size);
        } else {
            let same_shelf_req = next_cursor_x
                .saturating_add(width)
                .max(next_shelf_y.saturating_add(height));
            let wrap_req = width.max(wrapped_y.saturating_add(height));
            let same_tier = page_size_tier_for_extent(same_shelf_req);
            let wrap_tier = page_size_tier_for_extent(wrap_req);

            let chosen = match (same_tier, wrap_tier) {
                (Some(s), Some(w)) if s <= w => Some((false, s)),
                (_, Some(w)) => Some((true, w)),
                (Some(s), None) => Some((false, s)),
                (None, None) => None,
            };

            if let Some((should_wrap, target_tier)) = chosen {
                if should_wrap {
                    next_shelf_y = wrapped_y;
                    next_shelf_height = 0;
                    next_cursor_x = 0;
                }
                if self.ensure_layer_size(next_layer, target_tier) {
                    resized_layer = Some(next_layer);
                }
            } else {
                next_layer = next_layer.saturating_add(1);
                next_shelf_y = 0;
                next_shelf_height = 0;
                next_cursor_x = 0;
                if next_layer >= SHELF_ATLAS_MAX_LAYERS {
                    return None;
                }
                let _ = self.ensure_layer_size(next_layer, width.max(height));
            }
        }

        let allocation = Allocation {
            layer: next_layer,
            x: next_cursor_x,
            y: next_shelf_y,
            width,
            height,
        };
        self.layer = next_layer;
        self.shelf_y = next_shelf_y;
        self.cursor_x = next_cursor_x.saturating_add(width + Self::PADDING);
        self.shelf_height = next_shelf_height.max(height + Self::PADDING);
        self.live_count = self.live_count.saturating_add(1);
        self.active_pages_count = self.active_pages_count.max(next_layer.saturating_add(1));
        Some((allocation, resized_layer))
    }

    fn free(&mut self, allocation: Allocation) {
        if self.live_count == 0 {
            return;
        }
        self.live_count -= 1;
        if self.live_count == 0 {
            self.layer = 0;
            self.shelf_y = 0;
            self.shelf_height = 0;
            self.cursor_x = 0;
            self.page_sizes.clear();
            self.free_rects.clear();
            self.active_pages_count = 0;
            return;
        }
        let mut merged = allocation;
        let mut changed = true;
        while changed {
            changed = false;
            if let Some(idx) = self.free_rects.iter().position(|other| {
                other.layer == merged.layer
                    && other.y == merged.y
                    && other.height == merged.height
                    && (other
                        .x
                        .saturating_add(other.width)
                        .saturating_add(Self::PADDING)
                        == merged.x
                        || merged
                            .x
                            .saturating_add(merged.width)
                            .saturating_add(Self::PADDING)
                            == other.x)
            }) {
                let other = self.free_rects.swap_remove(idx);
                let min_x = merged.x.min(other.x);
                let max_x = (merged.x + merged.width).max(other.x + other.width);
                merged = Allocation {
                    layer: merged.layer,
                    x: min_x,
                    y: merged.y,
                    width: max_x - min_x,
                    height: merged.height,
                };
                changed = true;
            }
        }
        self.free_rects.push(merged);
    }

    const fn active_pages(&self) -> u32 {
        self.active_pages_count
    }

    const fn live_allocations(&self) -> usize {
        self.live_count
    }
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub struct Bc7PagePackingItem<'a> {
    pub asset_id: AssetId,
    pub label: Option<&'a str>,
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
    pub uv_bounds: [f32; 4],
    pub vram_bytes: u64,
}

pub struct AssetHub {
    pipeline: AssetPipeline,
    residency: FxHashMap<AssetId, AssetResidency>,
    atlas: ShelfAtlas,
    uploads: Vec<AtlasUpload>,
    next_id: u32,
    external_textures: FxHashMap<ExternalTextureHandle, ExternalTextureRecord>,
    external_texture_labels: FxHashMap<ExternalTextureHandle, Arc<str>>,
    video_surface_labels: FxHashMap<VideoSurfaceHandle, Arc<str>>,
    asset_labels: FxHashMap<AssetId, Arc<str>>,
    external_ops: Vec<ExternalTextureOp>,
    managed_external_ops: Vec<ManagedExternalTextureOp>,
    next_external_id: u64,
    external_dirty: bool,
    blurred_slots: FxHashMap<TextureBlurSourceKey, u32>,
    last_blurred_slots: FxHashMap<u32, u32>,
    blurred_region_lru: Vec<TextureBlurSourceKey>,
    slot_generations: FxHashMap<u32, u64>,
    video_surfaces: VideoSurfaceManager,
    bc7: Bc7AssetPool,
    tile_atlas: TileAtlasPool,
    gpu_device_luid: Option<[u8; 8]>,
    staging_trim_requested: bool,
    frame_clock: u64,
    png_zero_ref_retain_frames: u64,
    png_content_cache: FxHashMap<ContentHash128, PngContentEntry>,
    png_encoded_to_content: FxHashMap<ContentHash128, ContentHash128>,
    png_pending_encoded_hashes: FxHashMap<AssetId, ContentHash128>,
    png_asset_keys: FxHashMap<AssetId, ContentHash128>,
    png_dirty: bool,
    external_content_cache: FxHashMap<ContentHash128, ExternalContentEntry>,
    external_physical_refs: FxHashMap<ExternalTextureHandle, Vec<ExternalTextureHandle>>,
    next_snapshot_id: u64,
    pending_snapshots: FxHashMap<u64, Arc<unbound_gpu::SharedSnapshotTexture>>,
    dirty_in_place_handles: Vec<ExternalTextureHandle>,
}

impl std::fmt::Debug for AssetHub {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AssetHub")
            .field("residency_len", &self.residency.len())
            .field("next_id", &self.next_id)
            .finish_non_exhaustive()
    }
}

impl Default for AssetHub {
    fn default() -> Self {
        Self::new()
    }
}

impl AssetHub {
    #[must_use]
    pub fn new() -> Self {
        Self::with_config(PipelineConfig::default())
    }

    #[must_use]
    pub fn with_config(config: PipelineConfig) -> Self {
        Self {
            pipeline: AssetPipeline::new(config),
            residency: FxHashMap::default(),
            atlas: ShelfAtlas::default(),
            uploads: Vec::new(),
            next_id: 1,
            external_textures: FxHashMap::default(),
            external_texture_labels: FxHashMap::default(),
            video_surface_labels: FxHashMap::default(),
            asset_labels: FxHashMap::default(),
            external_ops: Vec::new(),
            managed_external_ops: Vec::new(),
            next_external_id: 1,
            external_dirty: false,
            blurred_slots: FxHashMap::default(),
            last_blurred_slots: FxHashMap::default(),
            blurred_region_lru: Vec::new(),
            slot_generations: FxHashMap::default(),
            video_surfaces: VideoSurfaceManager::new(),
            bc7: Bc7AssetPool::new(),
            tile_atlas: TileAtlasPool::default(),
            gpu_device_luid: None,
            staging_trim_requested: false,
            frame_clock: 0,
            png_zero_ref_retain_frames: DEFAULT_DEDUP_ZERO_REF_RETAIN_FRAMES,
            png_content_cache: FxHashMap::default(),
            png_encoded_to_content: FxHashMap::default(),
            png_pending_encoded_hashes: FxHashMap::default(),
            png_asset_keys: FxHashMap::default(),
            png_dirty: false,
            external_content_cache: FxHashMap::default(),
            external_physical_refs: FxHashMap::default(),
            next_snapshot_id: 1,
            pending_snapshots: FxHashMap::default(),
            dirty_in_place_handles: Vec::new(),
        }
    }

    #[must_use]
    pub(crate) fn has_pending_external_redraw(&self) -> bool {
        self.external_dirty
            || !self.external_ops.is_empty()
            || !self.managed_external_ops.is_empty()
            || !self.dirty_in_place_handles.is_empty()
    }

    pub fn set_asset_label(&mut self, id: AssetId, label: impl Into<Arc<str>>) {
        let label: Arc<str> = label.into();
        if label.is_empty() {
            self.asset_labels.remove(&id);
        } else {
            self.asset_labels.insert(id, label);
        }
    }

    #[must_use]
    pub fn asset_label(&self, id: AssetId) -> Option<&str> {
        self.asset_labels.get(&id).map(AsRef::as_ref)
    }

    pub fn request_png(&mut self, bytes: Vec<u8>) -> AssetId {
        let encoded_hash = hash_png_encoded(&bytes);
        if let Some(&content_key) = self.png_encoded_to_content.get(&encoded_hash) {
            if let Some(entry) = self.png_content_cache.get_mut(&content_key) {
                let id = AssetId(self.next_id);
                self.next_id = self.next_id.wrapping_add(1).max(1);
                entry.ref_count = entry.ref_count.saturating_add(1);
                entry.zero_ref_since = None;
                let allocation = entry.allocation;
                self.png_asset_keys.insert(id, content_key);
                self.residency.insert(
                    id,
                    AssetResidency::Ready {
                        layer: allocation.layer,
                        uv: self.atlas.uv_for_allocation(allocation),
                        size: Vec2::new(allocation.width as f32, allocation.height as f32),
                    },
                );
                self.png_dirty = true;
                return id;
            }
        }
        let id = self.request(AssetKind::Image, bytes);
        if self.residency.get(&id) == Some(&AssetResidency::Loading) {
            self.png_pending_encoded_hashes.insert(id, encoded_hash);
        }
        id
    }

    pub fn release_asset(&mut self, id: AssetId) -> bool {
        self.png_pending_encoded_hashes.remove(&id);
        if let Some(content_key) = self.png_asset_keys.remove(&id) {
            self.residency.remove(&id);
            self.asset_labels.remove(&id);
            let mut should_evict_now = false;
            if let Some(entry) = self.png_content_cache.get_mut(&content_key) {
                entry.ref_count = entry.ref_count.saturating_sub(1);
                if entry.ref_count == 0 {
                    if self.png_zero_ref_retain_frames == 0 {
                        should_evict_now = true;
                    } else {
                        entry.zero_ref_since = Some(self.frame_clock);
                    }
                }
            }
            if should_evict_now {
                self.evict_png_content_entry(content_key);
            }
            self.png_dirty = true;
            return true;
        }
        if self.bc7.release_asset(id) {
            self.asset_labels.remove(&id);
            return true;
        }
        if self.residency.remove(&id).is_some() {
            self.asset_labels.remove(&id);
            return true;
        }
        false
    }

    pub fn set_png_zero_ref_retain_frames(&mut self, frames: u64) {
        self.png_zero_ref_retain_frames = frames;
        if frames == 0 {
            let _ = self.reclaim_zero_ref_png_assets();
        }
    }

    pub fn reclaim_zero_ref_png_assets(&mut self) -> usize {
        let keys: Vec<ContentHash128> = self
            .png_content_cache
            .iter()
            .filter_map(|(&k, entry)| (entry.ref_count == 0).then_some(k))
            .collect();
        let count = keys.len();
        for key in keys {
            self.evict_png_content_entry(key);
        }
        count
    }

    fn evict_png_content_entry(&mut self, content_key: ContentHash128) -> bool {
        let Some(entry) = self.png_content_cache.remove(&content_key) else {
            return false;
        };
        for encoded in entry.encoded_hashes {
            if self.png_encoded_to_content.get(&encoded) == Some(&content_key) {
                self.png_encoded_to_content.remove(&encoded);
            }
        }
        self.atlas.free(entry.allocation);
        true
    }

    fn evict_oldest_zero_ref_png(&mut self) -> bool {
        let oldest = self
            .png_content_cache
            .iter()
            .filter_map(|(&key, entry)| {
                (entry.ref_count == 0).then_some((entry.zero_ref_since.unwrap_or(0), key.0, key))
            })
            .min_by_key(|&(since, hash, _)| (since, hash))
            .map(|(_, _, key)| key);
        match oldest {
            Some(key) => self.evict_png_content_entry(key),
            None => false,
        }
    }

    fn sync_residency_uvs_for_layer(&mut self, layer: u32) {
        let page_size = self.atlas.page_size(layer);
        for (&id, &content_key) in &self.png_asset_keys {
            let Some(entry) = self.png_content_cache.get(&content_key) else {
                continue;
            };
            if entry.allocation.layer != layer {
                continue;
            }
            if let Some(AssetResidency::Ready { uv, .. }) = self.residency.get_mut(&id) {
                *uv = entry.allocation.uv_for_page_size(page_size);
                self.png_dirty = true;
            }
        }
    }

    fn allocate_png_with_lru_reclaim(&mut self, width: u32, height: u32) -> Option<Allocation> {
        loop {
            if let Some((allocation, resized_layer)) = self.atlas.allocate_tracked(width, height) {
                if let Some(layer) = resized_layer {
                    self.sync_residency_uvs_for_layer(layer);
                }
                return Some(allocation);
            }
            if !self.evict_oldest_zero_ref_png() {
                return None;
            }
        }
    }

    pub fn request_png_labeled(&mut self, label: impl Into<Arc<str>>, bytes: Vec<u8>) -> AssetId {
        let id = self.request_png(bytes);
        self.set_asset_label(id, label);
        id
    }

    pub fn request_font(&mut self, bytes: Vec<u8>) -> AssetId {
        self.request(AssetKind::Font, bytes)
    }

    pub fn request_font_labeled(&mut self, label: impl Into<Arc<str>>, bytes: Vec<u8>) -> AssetId {
        let id = self.request_font(bytes);
        self.set_asset_label(id, label);
        id
    }

    fn request(&mut self, kind: AssetKind, bytes: Vec<u8>) -> AssetId {
        let id = AssetId(self.next_id);
        self.next_id += 1;
        let state = match self.pipeline.request(id, kind, bytes) {
            Ok(()) => AssetResidency::Loading,
            Err(_) => AssetResidency::Failed,
        };
        self.residency.insert(id, state);
        id
    }

    pub fn poll(&mut self, text: &mut TextEngine) -> DirtyFlags {
        self.frame_clock = self.frame_clock.wrapping_add(1).max(1);
        let expired_png_keys: Vec<ContentHash128> = self
            .png_content_cache
            .iter()
            .filter_map(|(&key, entry)| {
                if entry.ref_count == 0
                    && entry.zero_ref_since.is_some_and(|since| {
                        self.frame_clock.saturating_sub(since) >= self.png_zero_ref_retain_frames
                    })
                {
                    Some(key)
                } else {
                    None
                }
            })
            .collect();
        for key in expired_png_keys {
            self.evict_png_content_entry(key);
        }

        self.pipeline.begin_frame();
        let completed = match self.pipeline.poll() {
            Ok(completed) => completed,
            Err(_) => {
                for state in self.residency.values_mut() {
                    if *state == AssetResidency::Loading {
                        *state = AssetResidency::Failed;
                    }
                }
                return DirtyFlags::PAINT;
            }
        };
        let mut dirty = DirtyFlags::NONE;
        for completed in completed {
            dirty = dirty.merge(self.accept(completed, text));
        }
        if core::mem::take(&mut self.png_dirty) {
            dirty = dirty.merge(DirtyFlags::PAINT);
        }
        if core::mem::take(&mut self.external_dirty) {
            dirty = dirty.merge(DirtyFlags::PAINT);
        }
        if self.video_surfaces.take_dirty() {
            dirty = dirty.merge(DirtyFlags::PAINT);
        }
        dirty = dirty.merge(self.bc7.poll_frame());
        let _ = self.tile_atlas.advance_frame();
        if self.tile_atlas.take_dirty() {
            dirty = dirty.merge(DirtyFlags::PAINT);
        }
        dirty
    }

    fn accept(&mut self, completed: Completed, text: &mut TextEngine) -> DirtyFlags {
        let Some(asset) = completed.asset else {
            self.residency.insert(completed.id, AssetResidency::Failed);
            return DirtyFlags::PAINT;
        };
        match asset.kind {
            AssetKind::Font => {
                if text.load_font_bytes(asset.bytes) == 0 {
                    self.residency.insert(completed.id, AssetResidency::Failed);
                    return DirtyFlags::NONE;
                }
                self.residency.insert(
                    completed.id,
                    AssetResidency::Ready {
                        layer: 0,
                        uv: Rect::ZERO,
                        size: Vec2::ZERO,
                    },
                );
                DirtyFlags::LAYOUT.merge(DirtyFlags::TEXT)
            }
            _ => {
                let encoded_hash = self.png_pending_encoded_hashes.remove(&completed.id);
                if !self.residency.contains_key(&completed.id) {
                    return DirtyFlags::NONE;
                }
                if asset.width == 0 || asset.height == 0 {
                    self.residency.insert(completed.id, AssetResidency::Failed);
                    return DirtyFlags::PAINT;
                }
                let Some(expected) = (asset.width as usize)
                    .checked_mul(asset.height as usize)
                    .and_then(|pixels| pixels.checked_mul(4))
                else {
                    self.residency.insert(completed.id, AssetResidency::Failed);
                    return DirtyFlags::PAINT;
                };
                if asset.bytes.len() < expected {
                    self.residency.insert(completed.id, AssetResidency::Failed);
                    return DirtyFlags::PAINT;
                }
                let rgba = &asset.bytes[..expected];
                let content_key = hash_png_decoded(asset.width, asset.height, rgba);

                if let Some(entry) = self.png_content_cache.get_mut(&content_key) {
                    entry.ref_count = entry.ref_count.saturating_add(1);
                    entry.zero_ref_since = None;
                    if let Some(eh) = encoded_hash {
                        self.png_encoded_to_content.insert(eh, content_key);
                        if !entry.encoded_hashes.contains(&eh) {
                            entry.encoded_hashes.push(eh);
                        }
                    }
                    let allocation = entry.allocation;
                    self.png_asset_keys.insert(completed.id, content_key);
                    self.residency.insert(
                        completed.id,
                        AssetResidency::Ready {
                            layer: allocation.layer,
                            uv: self.atlas.uv_for_allocation(allocation),
                            size: Vec2::new(allocation.width as f32, allocation.height as f32),
                        },
                    );
                    return DirtyFlags::PAINT;
                }

                let Some(allocation) =
                    self.allocate_png_with_lru_reclaim(asset.width, asset.height)
                else {
                    self.residency.insert(completed.id, AssetResidency::Failed);
                    return DirtyFlags::PAINT;
                };
                self.uploads.push(AtlasUpload {
                    kind: AtlasKind::Rgba8,
                    layer: allocation.layer,
                    x: allocation.x,
                    y: allocation.y,
                    width: allocation.width,
                    height: allocation.height,
                    data: rgba.to_vec(),
                });
                let mut encoded_hashes = Vec::new();
                if let Some(eh) = encoded_hash {
                    self.png_encoded_to_content.insert(eh, content_key);
                    encoded_hashes.push(eh);
                }
                self.png_content_cache.insert(
                    content_key,
                    PngContentEntry {
                        allocation,
                        ref_count: 1,
                        zero_ref_since: None,
                        encoded_hashes,
                    },
                );
                self.png_asset_keys.insert(completed.id, content_key);
                self.residency.insert(
                    completed.id,
                    AssetResidency::Ready {
                        layer: allocation.layer,
                        uv: self.atlas.uv_for_allocation(allocation),
                        size: Vec2::new(allocation.width as f32, allocation.height as f32),
                    },
                );
                DirtyFlags::PAINT
            }
        }
    }

    pub fn take_uploads(&mut self) -> Vec<AtlasUpload> {
        core::mem::take(&mut self.uploads)
    }

    #[must_use]
    pub fn residency(&self, id: AssetId) -> Option<AssetResidency> {
        self.residency
            .get(&id)
            .copied()
            .or_else(|| self.bc7.residency(id))
    }

    #[must_use]
    pub const fn inflight(&self) -> usize {
        self.pipeline.inflight()
    }

    #[must_use]
    pub fn failures(&self) -> &[(AssetId, String)] {
        self.pipeline.failures()
    }

    pub fn set_external_texture_label(
        &mut self,
        handle: ExternalTextureHandle,
        label: impl Into<Arc<str>>,
    ) {
        let label: Arc<str> = label.into();
        if label.is_empty() {
            self.external_texture_labels.remove(&handle);
        } else {
            self.external_texture_labels.insert(handle, label);
        }
    }

    #[must_use]
    pub fn external_texture_label(&self, handle: ExternalTextureHandle) -> Option<&str> {
        self.external_texture_labels.get(&handle).map(AsRef::as_ref)
    }

    pub fn upload_external_rgba8(
        &mut self,
        width: u32,
        height: u32,
        srgb: bool,
        rgba: Vec<u8>,
    ) -> ExternalTextureHandle {
        self.upload_external_rgba8_with_sampler(
            width,
            height,
            srgb,
            ExternalTextureFilter::Linear,
            TextureAddressMode::ClampToEdge,
            rgba,
        )
    }

    pub fn upload_external_rgba8_labeled(
        &mut self,
        label: impl Into<Arc<str>>,
        width: u32,
        height: u32,
        srgb: bool,
        rgba: Vec<u8>,
    ) -> ExternalTextureHandle {
        let handle = self.upload_external_rgba8(width, height, srgb, rgba);
        self.set_external_texture_label(handle, label);
        handle
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "convenience wrapper forwarding full sampler and extent parameters"
    )]
    pub fn upload_external_rgba8_with_sampler_labeled(
        &mut self,
        label: impl Into<Arc<str>>,
        width: u32,
        height: u32,
        srgb: bool,
        filter: ExternalTextureFilter,
        address_mode: TextureAddressMode,
        rgba: Vec<u8>,
    ) -> ExternalTextureHandle {
        let handle = self.upload_external_rgba8_with_sampler(
            width,
            height,
            srgb,
            filter,
            address_mode,
            rgba,
        );
        self.set_external_texture_label(handle, label);
        handle
    }

    fn alloc_external_handle_id(&mut self) -> ExternalTextureHandle {
        let handle = ExternalTextureHandle(self.next_external_id);
        self.next_external_id = self.next_external_id.wrapping_add(1).max(1);
        handle
    }

    pub fn upload_external_rgba8_dedup(
        &mut self,
        width: u32,
        height: u32,
        srgb: bool,
        rgba: Vec<u8>,
    ) -> ExternalTextureHandle {
        self.upload_external_rgba8_with_sampler_dedup(
            width,
            height,
            srgb,
            ExternalTextureFilter::Linear,
            TextureAddressMode::ClampToEdge,
            rgba,
        )
    }

    pub fn upload_external_rgba8_dedup_labeled(
        &mut self,
        label: impl Into<Arc<str>>,
        width: u32,
        height: u32,
        srgb: bool,
        rgba: Vec<u8>,
    ) -> ExternalTextureHandle {
        let handle = self.upload_external_rgba8_dedup(width, height, srgb, rgba);
        self.set_external_texture_label(handle, label);
        handle
    }

    pub fn upload_external_rgba8_with_sampler_dedup(
        &mut self,
        width: u32,
        height: u32,
        srgb: bool,
        filter: ExternalTextureFilter,
        address_mode: TextureAddressMode,
        rgba: Vec<u8>,
    ) -> ExternalTextureHandle {
        let handle = self.alloc_external_handle_id();
        if !validate_rgba8_len(width, height, rgba.len()) {
            self.external_textures.insert(
                handle,
                ExternalTextureRecord {
                    state: ExternalTextureState::Failed,
                    width,
                    height,
                    srgb,
                    hardware_srgb: false,
                    format: ExternalTextureFormat::Rgba8Unorm,
                    mip_levels: 1,
                    filter,
                    address_mode,
                    managed_pipeline: false,
                    physical_handle: handle,
                    content_key: None,
                },
            );
            self.external_dirty = true;
            return handle;
        }
        let content_key = hash_external_texture_content(
            ExternalTextureFormat::Rgba8Unorm,
            width,
            height,
            1,
            srgb,
            filter,
            address_mode,
            &rgba,
        );
        if let Some(entry) = self.external_content_cache.get(&content_key).copied() {
            let phys = entry.physical_handle;
            self.external_physical_refs
                .entry(phys)
                .or_default()
                .push(handle);
            self.external_textures.insert(
                handle,
                ExternalTextureRecord {
                    state: entry.state,
                    width,
                    height,
                    srgb,
                    hardware_srgb: false,
                    format: ExternalTextureFormat::Rgba8Unorm,
                    mip_levels: 1,
                    filter,
                    address_mode,
                    managed_pipeline: false,
                    physical_handle: phys,
                    content_key: Some(content_key),
                },
            );
            self.external_dirty = true;
            return handle;
        }

        self.external_textures.insert(
            handle,
            ExternalTextureRecord {
                state: ExternalTextureState::Pending,
                width,
                height,
                srgb,
                hardware_srgb: false,
                format: ExternalTextureFormat::Rgba8Unorm,
                mip_levels: 1,
                filter,
                address_mode,
                managed_pipeline: false,
                physical_handle: handle,
                content_key: Some(content_key),
            },
        );
        self.external_physical_refs.insert(handle, vec![handle]);
        self.external_content_cache.insert(
            content_key,
            ExternalContentEntry {
                physical_handle: handle,
                state: ExternalTextureState::Pending,
            },
        );
        self.external_ops.push(ExternalTextureOp::Upload {
            handle,
            width,
            height,
            srgb,
            filter,
            address_mode,
            rgba,
        });
        self.external_dirty = true;
        handle
    }

    pub fn upload_external_texture_dedup(
        &mut self,
        desc: ManagedExternalTextureDesc,
        data: Vec<u8>,
    ) -> ExternalTextureHandle {
        if desc.format == ExternalTextureFormat::Rgba8Unorm && desc.mip_levels == 1 {
            return self.upload_external_rgba8_with_sampler_dedup(
                desc.width,
                desc.height,
                desc.srgb,
                desc.filter,
                desc.address_mode,
                data,
            );
        }
        let handle = self.alloc_external_handle_id();
        if desc.validate_bytes(&data).is_err() {
            self.external_textures.insert(
                handle,
                ExternalTextureRecord {
                    state: ExternalTextureState::Failed,
                    width: desc.width,
                    height: desc.height,
                    srgb: desc.srgb,
                    hardware_srgb: false,
                    format: desc.format,
                    mip_levels: desc.mip_levels,
                    filter: desc.filter,
                    address_mode: desc.address_mode,
                    managed_pipeline: true,
                    physical_handle: handle,
                    content_key: None,
                },
            );
            self.external_dirty = true;
            return handle;
        }
        let content_key = hash_external_texture_content(
            desc.format,
            desc.width,
            desc.height,
            desc.mip_levels,
            desc.srgb,
            desc.filter,
            desc.address_mode,
            &data,
        );
        if let Some(entry) = self.external_content_cache.get(&content_key).copied() {
            let phys = entry.physical_handle;
            self.external_physical_refs
                .entry(phys)
                .or_default()
                .push(handle);
            self.external_textures.insert(
                handle,
                ExternalTextureRecord {
                    state: entry.state,
                    width: desc.width,
                    height: desc.height,
                    srgb: desc.srgb,
                    hardware_srgb: false,
                    format: desc.format,
                    mip_levels: desc.mip_levels,
                    filter: desc.filter,
                    address_mode: desc.address_mode,
                    managed_pipeline: true,
                    physical_handle: phys,
                    content_key: Some(content_key),
                },
            );
            self.external_dirty = true;
            return handle;
        }
        self.external_textures.insert(
            handle,
            ExternalTextureRecord {
                state: ExternalTextureState::Pending,
                width: desc.width,
                height: desc.height,
                srgb: desc.srgb,
                hardware_srgb: false,
                format: desc.format,
                mip_levels: desc.mip_levels,
                filter: desc.filter,
                address_mode: desc.address_mode,
                managed_pipeline: true,
                physical_handle: handle,
                content_key: Some(content_key),
            },
        );
        self.external_physical_refs.insert(handle, vec![handle]);
        self.external_content_cache.insert(
            content_key,
            ExternalContentEntry {
                physical_handle: handle,
                state: ExternalTextureState::Pending,
            },
        );
        self.managed_external_ops
            .push(ManagedExternalTextureOp::Upload { handle, desc, data });
        self.external_dirty = true;
        handle
    }

    pub fn upload_external_texture_mips_dedup(
        &mut self,
        desc: ManagedExternalTextureDesc,
        mips: &[&[u8]],
    ) -> ExternalTextureHandle {
        let Ok(packed) = desc.pack_mip_slices(mips) else {
            let handle = self.alloc_external_handle_id();
            self.external_textures.insert(
                handle,
                ExternalTextureRecord {
                    state: ExternalTextureState::Failed,
                    width: desc.width,
                    height: desc.height,
                    srgb: desc.srgb,
                    hardware_srgb: false,
                    format: desc.format,
                    mip_levels: desc.mip_levels,
                    filter: desc.filter,
                    address_mode: desc.address_mode,
                    managed_pipeline: true,
                    physical_handle: handle,
                    content_key: None,
                },
            );
            self.external_dirty = true;
            return handle;
        };
        self.upload_external_texture_dedup(desc, packed)
    }

    #[must_use]
    pub fn external_texture_ref_count(&self, handle: ExternalTextureHandle) -> usize {
        let Some(record) = self.external_textures.get(&handle) else {
            return 0;
        };
        if matches!(
            record.state,
            ExternalTextureState::Failed | ExternalTextureState::Released
        ) {
            return 0;
        }
        self.external_physical_refs
            .get(&record.physical_handle)
            .map_or(1, Vec::len)
    }

    #[must_use]
    pub fn active_physical_external_texture_count(&self) -> usize {
        self.external_physical_refs.len()
    }

    pub fn upload_external_rgba8_with_sampler(
        &mut self,
        width: u32,
        height: u32,
        srgb: bool,
        filter: ExternalTextureFilter,
        address_mode: TextureAddressMode,
        rgba: Vec<u8>,
    ) -> ExternalTextureHandle {
        let handle = self.alloc_external_handle_id();
        if !validate_rgba8_len(width, height, rgba.len()) {
            self.external_textures.insert(
                handle,
                ExternalTextureRecord {
                    state: ExternalTextureState::Failed,
                    width,
                    height,
                    srgb,
                    hardware_srgb: false,
                    format: ExternalTextureFormat::Rgba8Unorm,
                    mip_levels: 1,
                    filter,
                    address_mode,
                    managed_pipeline: false,
                    physical_handle: handle,
                    content_key: None,
                },
            );
            self.external_dirty = true;
            return handle;
        }
        self.external_textures.insert(
            handle,
            ExternalTextureRecord {
                state: ExternalTextureState::Pending,
                width,
                height,
                srgb,
                hardware_srgb: false,
                format: ExternalTextureFormat::Rgba8Unorm,
                mip_levels: 1,
                filter,
                address_mode,
                managed_pipeline: false,
                physical_handle: handle,
                content_key: None,
            },
        );
        self.external_physical_refs.insert(handle, vec![handle]);
        self.external_ops.push(ExternalTextureOp::Upload {
            handle,
            width,
            height,
            srgb,
            filter,
            address_mode,
            rgba,
        });
        self.external_dirty = true;
        handle
    }

    pub fn set_external_texture_sampler(
        &mut self,
        handle: ExternalTextureHandle,
        filter: ExternalTextureFilter,
        address_mode: TextureAddressMode,
    ) -> bool {
        let Some(record) = self.external_textures.get(&handle).copied() else {
            return false;
        };
        let phys = record.physical_handle;
        let ref_count = self.external_physical_refs.get(&phys).map_or(1, Vec::len);
        if ref_count > 1 {
            return false;
        }
        match record.state {
            ExternalTextureState::Pending | ExternalTextureState::Ready { .. } => {
                if let Some(old_key) = record.content_key {
                    self.external_content_cache.remove(&old_key);
                }
                if let Some(rec) = self.external_textures.get_mut(&handle) {
                    rec.filter = filter;
                    rec.address_mode = address_mode;
                    rec.content_key = None;
                }
                self.external_ops.push(ExternalTextureOp::SetSampler {
                    handle: phys,
                    filter,
                    address_mode,
                });
                self.external_dirty = true;
                true
            }
            ExternalTextureState::Failed | ExternalTextureState::Released => false,
        }
    }

    pub fn ensure_external_texture_sampler(
        &mut self,
        handle: ExternalTextureHandle,
        filter: ExternalTextureFilter,
        address_mode: TextureAddressMode,
    ) -> bool {
        let Some(record) = self.external_textures.get(&handle) else {
            return false;
        };
        if record.filter == filter && record.address_mode == address_mode {
            return false;
        }
        self.set_external_texture_sampler(handle, filter, address_mode)
    }

    #[must_use]
    pub fn external_texture_sampler(
        &self,
        handle: ExternalTextureHandle,
    ) -> Option<(ExternalTextureFilter, TextureAddressMode)> {
        let record = self.external_textures.get(&handle)?;
        Some((record.filter, record.address_mode))
    }

    pub fn upload_external_texture_labeled(
        &mut self,
        label: impl Into<Arc<str>>,
        desc: ManagedExternalTextureDesc,
        data: Vec<u8>,
    ) -> ExternalTextureHandle {
        let handle = self.upload_external_texture(desc, data);
        self.set_external_texture_label(handle, label);
        handle
    }

    pub fn upload_external_texture(
        &mut self,
        desc: ManagedExternalTextureDesc,
        data: Vec<u8>,
    ) -> ExternalTextureHandle {
        if desc.format == ExternalTextureFormat::Rgba8Unorm && desc.mip_levels == 1 {
            return self.upload_external_rgba8_with_sampler(
                desc.width,
                desc.height,
                desc.srgb,
                desc.filter,
                desc.address_mode,
                data,
            );
        }
        let handle = self.alloc_external_handle_id();
        if desc.validate_bytes(&data).is_err() {
            self.external_textures.insert(
                handle,
                ExternalTextureRecord {
                    state: ExternalTextureState::Failed,
                    width: desc.width,
                    height: desc.height,
                    srgb: desc.srgb,
                    hardware_srgb: false,
                    format: desc.format,
                    mip_levels: desc.mip_levels,
                    filter: desc.filter,
                    address_mode: desc.address_mode,
                    managed_pipeline: true,
                    physical_handle: handle,
                    content_key: None,
                },
            );
            self.external_dirty = true;
            return handle;
        }
        self.external_textures.insert(
            handle,
            ExternalTextureRecord {
                state: ExternalTextureState::Pending,
                width: desc.width,
                height: desc.height,
                srgb: desc.srgb,
                hardware_srgb: false,
                format: desc.format,
                mip_levels: desc.mip_levels,
                filter: desc.filter,
                address_mode: desc.address_mode,
                managed_pipeline: true,
                physical_handle: handle,
                content_key: None,
            },
        );
        self.external_physical_refs.insert(handle, vec![handle]);
        self.managed_external_ops
            .push(ManagedExternalTextureOp::Upload { handle, desc, data });
        self.external_dirty = true;
        handle
    }

    pub fn upload_external_texture_mips(
        &mut self,
        desc: ManagedExternalTextureDesc,
        mips: &[&[u8]],
    ) -> ExternalTextureHandle {
        let Ok(packed) = desc.pack_mip_slices(mips) else {
            let handle = self.alloc_external_handle_id();
            self.external_textures.insert(
                handle,
                ExternalTextureRecord {
                    state: ExternalTextureState::Failed,
                    width: desc.width,
                    height: desc.height,
                    srgb: desc.srgb,
                    hardware_srgb: false,
                    format: desc.format,
                    mip_levels: desc.mip_levels,
                    filter: desc.filter,
                    address_mode: desc.address_mode,
                    managed_pipeline: true,
                    physical_handle: handle,
                    content_key: None,
                },
            );
            self.external_dirty = true;
            return handle;
        };
        self.upload_external_texture(desc, packed)
    }

    pub fn update_external_texture(
        &mut self,
        handle: ExternalTextureHandle,
        desc: ManagedExternalTextureDesc,
        data: Vec<u8>,
    ) -> bool {
        if desc.validate_bytes(&data).is_err() {
            return false;
        }
        let Some(record) = self.external_textures.get(&handle).copied() else {
            return false;
        };
        if !record.managed_pipeline
            && desc.format == ExternalTextureFormat::Rgba8Unorm
            && desc.mip_levels == 1
        {
            return self.update_external_rgba8(handle, desc.width, desc.height, data);
        }
        match record.state {
            ExternalTextureState::Pending | ExternalTextureState::Ready { .. } => {
                let old_phys = record.physical_handle;
                let ref_count = self
                    .external_physical_refs
                    .get(&old_phys)
                    .map_or(1, Vec::len);
                if ref_count > 1 {
                    if let Some(holders) = self.external_physical_refs.get_mut(&old_phys) {
                        holders.retain(|h| *h != handle);
                    }
                    let new_phys = self.alloc_external_handle_id();
                    self.external_physical_refs.insert(new_phys, vec![handle]);
                    let use_managed =
                        desc.format != ExternalTextureFormat::Rgba8Unorm || desc.mip_levels != 1;
                    if let Some(rec) = self.external_textures.get_mut(&handle) {
                        rec.state = ExternalTextureState::Pending;
                        rec.width = desc.width;
                        rec.height = desc.height;
                        rec.srgb = desc.srgb;
                        rec.format = desc.format;
                        rec.mip_levels = desc.mip_levels;
                        rec.filter = desc.filter;
                        rec.address_mode = desc.address_mode;
                        rec.managed_pipeline = use_managed;
                        rec.physical_handle = new_phys;
                        rec.content_key = None;
                    }
                    if use_managed {
                        self.managed_external_ops
                            .push(ManagedExternalTextureOp::Upload {
                                handle: new_phys,
                                desc,
                                data,
                            });
                    } else {
                        self.external_ops.push(ExternalTextureOp::Upload {
                            handle: new_phys,
                            width: desc.width,
                            height: desc.height,
                            srgb: desc.srgb,
                            filter: desc.filter,
                            address_mode: desc.address_mode,
                            rgba: data,
                        });
                    }
                    self.external_dirty = true;
                    return true;
                }

                if let Some(old_key) = record.content_key {
                    self.external_content_cache.remove(&old_key);
                }
                if let Some(rec) = self.external_textures.get_mut(&handle) {
                    rec.width = desc.width;
                    rec.height = desc.height;
                    rec.format = desc.format;
                    rec.mip_levels = desc.mip_levels;
                    rec.content_key = None;
                    if let ExternalTextureState::Ready { slot, .. } = rec.state {
                        rec.state = ExternalTextureState::Ready {
                            slot,
                            width: desc.width,
                            height: desc.height,
                        };
                        let generation = self.slot_generations.entry(slot).or_insert(0);
                        *generation = generation.saturating_add(1).max(1);
                    }
                }
                self.managed_external_ops
                    .push(ManagedExternalTextureOp::Update {
                        handle: old_phys,
                        desc,
                        data,
                    });
                self.external_dirty = true;
                true
            }
            ExternalTextureState::Failed | ExternalTextureState::Released => false,
        }
    }

    pub fn update_external_texture_mips(
        &mut self,
        handle: ExternalTextureHandle,
        desc: ManagedExternalTextureDesc,
        mips: &[&[u8]],
    ) -> bool {
        let Ok(packed) = desc.pack_mip_slices(mips) else {
            return false;
        };
        self.update_external_texture(handle, desc, packed)
    }

    pub fn import_external_image_win32(
        &mut self,
        desc: ExternalImageDesc,
    ) -> ExternalTextureHandle {
        let handle = self.alloc_external_handle_id();
        if desc.validate().is_err() {
            self.external_textures.insert(
                handle,
                ExternalTextureRecord {
                    state: ExternalTextureState::Failed,
                    width: desc.width,
                    height: desc.height,
                    srgb: false,
                    hardware_srgb: false,
                    format: ExternalTextureFormat::Rgba8Unorm,
                    mip_levels: desc.mip_levels,
                    filter: ExternalTextureFilter::Linear,
                    address_mode: TextureAddressMode::ClampToEdge,
                    managed_pipeline: true,
                    physical_handle: handle,
                    content_key: None,
                },
            );
            self.external_dirty = true;
            return handle;
        }
        self.external_textures.insert(
            handle,
            ExternalTextureRecord {
                state: ExternalTextureState::Pending,
                width: desc.width,
                height: desc.height,
                srgb: false,
                hardware_srgb: false,
                format: ExternalTextureFormat::Rgba8Unorm,
                mip_levels: desc.mip_levels,
                filter: ExternalTextureFilter::Linear,
                address_mode: TextureAddressMode::ClampToEdge,
                managed_pipeline: true,
                physical_handle: handle,
                content_key: None,
            },
        );
        self.external_physical_refs.insert(handle, vec![handle]);
        self.managed_external_ops
            .push(ManagedExternalTextureOp::ImportWin32 { handle, desc });
        self.external_dirty = true;
        handle
    }

    pub fn register_external_image_view(
        &mut self,
        raw_image_view: u64,
        raw_sampler: u64,
        width: u32,
        height: u32,
    ) -> ExternalTextureHandle {
        let handle = self.alloc_external_handle_id();
        if raw_image_view == 0 || raw_sampler == 0 || width == 0 || height == 0 {
            self.external_textures.insert(
                handle,
                ExternalTextureRecord {
                    state: ExternalTextureState::Failed,
                    width,
                    height,
                    srgb: false,
                    hardware_srgb: false,
                    format: ExternalTextureFormat::Rgba8Unorm,
                    mip_levels: 1,
                    filter: ExternalTextureFilter::Linear,
                    address_mode: TextureAddressMode::ClampToEdge,
                    managed_pipeline: true,
                    physical_handle: handle,
                    content_key: None,
                },
            );
            self.external_dirty = true;
            return handle;
        }
        self.external_textures.insert(
            handle,
            ExternalTextureRecord {
                state: ExternalTextureState::Pending,
                width,
                height,
                srgb: false,
                hardware_srgb: false,
                format: ExternalTextureFormat::Rgba8Unorm,
                mip_levels: 1,
                filter: ExternalTextureFilter::Linear,
                address_mode: TextureAddressMode::ClampToEdge,
                managed_pipeline: true,
                physical_handle: handle,
                content_key: None,
            },
        );
        self.external_physical_refs.insert(handle, vec![handle]);
        self.managed_external_ops
            .push(ManagedExternalTextureOp::RegisterView {
                handle,
                raw_image_view,
                raw_sampler,
                width,
                height,
            });
        self.external_dirty = true;
        handle
    }

    pub fn bind_shared_snapshot_texture_labeled(
        &mut self,
        label: impl Into<Arc<str>>,
        snapshot: unbound_gpu::SharedSnapshotTexture,
    ) -> ExternalTextureHandle {
        let handle = self.bind_shared_snapshot_texture(snapshot);
        self.set_external_texture_label(handle, label);
        handle
    }

    pub fn bind_shared_snapshot_texture(
        &mut self,
        snapshot: unbound_gpu::SharedSnapshotTexture,
    ) -> ExternalTextureHandle {
        self.bind_shared_snapshot_texture_arc(Arc::new(snapshot))
    }

    pub fn bind_shared_snapshot_texture_arc(
        &mut self,
        snapshot: Arc<unbound_gpu::SharedSnapshotTexture>,
    ) -> ExternalTextureHandle {
        let handle = self.alloc_external_handle_id();
        let (width, height) = snapshot.physical_size();
        let snapshot_id = self.next_snapshot_id;
        self.next_snapshot_id = self.next_snapshot_id.wrapping_add(1).max(1);
        self.pending_snapshots.insert(snapshot_id, snapshot);
        self.external_textures.insert(
            handle,
            ExternalTextureRecord {
                state: ExternalTextureState::Pending,
                width,
                height,
                srgb: true,
                hardware_srgb: true,
                format: ExternalTextureFormat::Rgba8Unorm,
                mip_levels: 1,
                filter: ExternalTextureFilter::Linear,
                address_mode: TextureAddressMode::ClampToEdge,
                managed_pipeline: true,
                physical_handle: handle,
                content_key: None,
            },
        );
        self.external_physical_refs.insert(handle, vec![handle]);
        self.managed_external_ops
            .push(ManagedExternalTextureOp::BindSnapshot {
                handle,
                snapshot_id,
                width,
                height,
                in_place: false,
            });
        self.external_dirty = true;
        handle
    }

    pub fn overwrite_shared_snapshot_texture(
        &mut self,
        handle: ExternalTextureHandle,
        snapshot: unbound_gpu::SharedSnapshotTexture,
    ) -> bool {
        self.overwrite_shared_snapshot_texture_arc(handle, Arc::new(snapshot))
    }

    pub fn overwrite_shared_snapshot_texture_arc(
        &mut self,
        handle: ExternalTextureHandle,
        snapshot: Arc<unbound_gpu::SharedSnapshotTexture>,
    ) -> bool {
        let Some(record) = self.external_textures.get(&handle).copied() else {
            return false;
        };
        if !record.managed_pipeline {
            return false;
        }
        let phys = record.physical_handle;
        let (width, height) = snapshot.physical_size();
        let mut coalesced_in_place = matches!(record.state, ExternalTextureState::Ready { .. });
        match record.state {
            ExternalTextureState::Pending | ExternalTextureState::Ready { .. } => {
                if let Some(rec) = self.external_textures.get_mut(&handle) {
                    rec.width = width;
                    rec.height = height;
                    if let ExternalTextureState::Ready { slot, .. } = rec.state {
                        rec.state = ExternalTextureState::Ready {
                            slot,
                            width,
                            height,
                        };
                    }
                }
                let mut dropped_ids = Vec::new();
                self.managed_external_ops.retain(|op| {
                    if let ManagedExternalTextureOp::BindSnapshot {
                        handle: h,
                        snapshot_id,
                        in_place,
                        ..
                    } = op
                    {
                        if *h == phys {
                            coalesced_in_place = *in_place;
                            dropped_ids.push(*snapshot_id);
                            return false;
                        }
                    }
                    true
                });
                for id in dropped_ids {
                    self.pending_snapshots.remove(&id);
                }
                let snapshot_id = self.next_snapshot_id;
                self.next_snapshot_id = self.next_snapshot_id.wrapping_add(1).max(1);
                self.pending_snapshots.insert(snapshot_id, snapshot);
                self.managed_external_ops
                    .push(ManagedExternalTextureOp::BindSnapshot {
                        handle: phys,
                        snapshot_id,
                        width,
                        height,
                        in_place: coalesced_in_place,
                    });
                if matches!(record.state, ExternalTextureState::Ready { .. })
                    && !self.dirty_in_place_handles.contains(&handle)
                {
                    self.dirty_in_place_handles.push(handle);
                }
                self.external_dirty = true;
                true
            }
            ExternalTextureState::Failed | ExternalTextureState::Released => false,
        }
    }

    pub fn take_pending_snapshot(
        &mut self,
        snapshot_id: u64,
    ) -> Option<Arc<unbound_gpu::SharedSnapshotTexture>> {
        self.pending_snapshots.remove(&snapshot_id)
    }

    pub(crate) fn take_dirty_in_place_external_handles(&mut self) -> Vec<ExternalTextureHandle> {
        core::mem::take(&mut self.dirty_in_place_handles)
    }

    pub fn take_managed_external_texture_ops(&mut self) -> Vec<ManagedExternalTextureOp> {
        core::mem::take(&mut self.managed_external_ops)
    }

    pub fn update_external_rgba8(
        &mut self,
        handle: ExternalTextureHandle,
        width: u32,
        height: u32,
        rgba: Vec<u8>,
    ) -> bool {
        if !validate_rgba8_len(width, height, rgba.len()) {
            return false;
        }
        let Some(record) = self.external_textures.get(&handle).copied() else {
            return false;
        };
        match record.state {
            ExternalTextureState::Pending | ExternalTextureState::Ready { .. } => {
                let old_phys = record.physical_handle;
                let ref_count = self
                    .external_physical_refs
                    .get(&old_phys)
                    .map_or(1, Vec::len);
                if ref_count > 1 {
                    if let Some(holders) = self.external_physical_refs.get_mut(&old_phys) {
                        holders.retain(|h| *h != handle);
                    }
                    let new_phys = self.alloc_external_handle_id();
                    self.external_physical_refs.insert(new_phys, vec![handle]);
                    if let Some(rec) = self.external_textures.get_mut(&handle) {
                        rec.state = ExternalTextureState::Pending;
                        rec.width = width;
                        rec.height = height;
                        rec.format = ExternalTextureFormat::Rgba8Unorm;
                        rec.mip_levels = 1;
                        rec.managed_pipeline = false;
                        rec.physical_handle = new_phys;
                        rec.content_key = None;
                    }
                    self.external_ops.push(ExternalTextureOp::Upload {
                        handle: new_phys,
                        width,
                        height,
                        srgb: record.srgb,
                        filter: record.filter,
                        address_mode: record.address_mode,
                        rgba,
                    });
                    self.external_dirty = true;
                    return true;
                }

                if let Some(old_key) = record.content_key {
                    self.external_content_cache.remove(&old_key);
                }
                if let Some(rec) = self.external_textures.get_mut(&handle) {
                    rec.width = width;
                    rec.height = height;
                    rec.content_key = None;
                    if let ExternalTextureState::Ready { slot, .. } = rec.state {
                        rec.state = ExternalTextureState::Ready {
                            slot,
                            width,
                            height,
                        };
                        let generation = self.slot_generations.entry(slot).or_insert(0);
                        *generation = generation.saturating_add(1).max(1);
                    }
                }
                self.external_ops.push(ExternalTextureOp::Update {
                    handle: old_phys,
                    width,
                    height,
                    rgba,
                });
                self.external_dirty = true;
                true
            }
            ExternalTextureState::Failed | ExternalTextureState::Released => false,
        }
    }

    pub fn release_external_texture(&mut self, handle: ExternalTextureHandle) -> bool {
        let Some(record) = self.external_textures.get(&handle).copied() else {
            return false;
        };
        if record.state == ExternalTextureState::Released {
            return false;
        }
        let phys = record.physical_handle;
        let is_managed_pipeline = record.managed_pipeline;
        let prev_slot = match record.state {
            ExternalTextureState::Ready { slot, .. } => Some(slot),
            _ => None,
        };
        let was_failed = record.state == ExternalTextureState::Failed;

        if let Some(rec) = self.external_textures.get_mut(&handle) {
            rec.state = ExternalTextureState::Released;
            rec.content_key = None;
        }
        self.external_texture_labels.remove(&handle);

        let last_ref = if let Some(holders) = self.external_physical_refs.get_mut(&phys) {
            holders.retain(|h| *h != handle);
            if holders.is_empty() {
                self.external_physical_refs.remove(&phys);
                true
            } else {
                false
            }
        } else {
            true
        };

        if !last_ref {
            self.external_dirty = true;
            return true;
        }

        if let Some(content_key) = record.content_key {
            if self
                .external_content_cache
                .get(&content_key)
                .is_some_and(|e| e.physical_handle == phys)
            {
                self.external_content_cache.remove(&content_key);
            }
        }

        let had_pending_upload = if is_managed_pipeline {
            self.managed_external_ops.iter().any(|op| {
                matches!(
                    op,
                    ManagedExternalTextureOp::Upload { handle: h, .. }
                        | ManagedExternalTextureOp::ImportWin32 { handle: h, .. }
                        | ManagedExternalTextureOp::RegisterView { handle: h, .. }
                        | ManagedExternalTextureOp::BindSnapshot {
                            handle: h,
                            in_place: false,
                            ..
                        }
                        if *h == phys
                )
            })
        } else {
            self.external_ops.iter().any(|op| {
                matches!(
                    op,
                    ExternalTextureOp::Upload { handle: h, .. } if *h == phys
                )
            })
        };
        self.external_ops.retain(|op| match op {
            ExternalTextureOp::Upload { handle: h, .. }
            | ExternalTextureOp::Update { handle: h, .. }
            | ExternalTextureOp::SetSampler { handle: h, .. } => *h != phys,
            ExternalTextureOp::Release { .. } => true,
        });
        let mut dropped_snapshot_ids = Vec::new();
        self.managed_external_ops.retain(|op| match op {
            ManagedExternalTextureOp::Upload { handle: h, .. }
            | ManagedExternalTextureOp::Update { handle: h, .. }
            | ManagedExternalTextureOp::ImportWin32 { handle: h, .. }
            | ManagedExternalTextureOp::RegisterView { handle: h, .. } => *h != phys,
            ManagedExternalTextureOp::BindSnapshot {
                handle: h,
                snapshot_id,
                ..
            } => {
                if *h == phys {
                    dropped_snapshot_ids.push(*snapshot_id);
                    false
                } else {
                    true
                }
            }
            ManagedExternalTextureOp::Release { .. } => true,
        });
        for id in dropped_snapshot_ids {
            self.pending_snapshots.remove(&id);
        }
        self.dirty_in_place_handles.retain(|h| *h != handle);
        if let Some(slot) = prev_slot {
            self.remove_blurred_slots_for_source(slot);
            self.slot_generations.remove(&slot);
        }
        if !had_pending_upload && !was_failed {
            if is_managed_pipeline {
                self.managed_external_ops
                    .push(ManagedExternalTextureOp::Release { handle: phys });
            } else {
                self.external_ops
                    .push(ExternalTextureOp::Release { handle: phys });
            }
        }
        self.external_dirty = true;
        true
    }

    #[must_use]
    pub fn external_texture_slot(&self, handle: ExternalTextureHandle) -> Option<(u32, u32, u32)> {
        match self.external_textures.get(&handle)?.state {
            ExternalTextureState::Ready {
                slot,
                width,
                height,
            } => Some((slot, width, height)),
            ExternalTextureState::Pending
            | ExternalTextureState::Failed
            | ExternalTextureState::Released => None,
        }
    }

    #[must_use]
    pub fn external_texture_state(
        &self,
        handle: ExternalTextureHandle,
    ) -> Option<ExternalTextureState> {
        self.external_textures.get(&handle).map(|r| r.state)
    }

    #[must_use]
    pub fn external_texture_format(
        &self,
        handle: ExternalTextureHandle,
    ) -> Option<ExternalTextureFormat> {
        self.external_textures.get(&handle).map(|r| r.format)
    }

    #[must_use]
    pub fn external_texture_is_linear_float(&self, handle: ExternalTextureHandle) -> bool {
        matches!(
            self.external_texture_format(handle),
            Some(ExternalTextureFormat::Rgba16Float | ExternalTextureFormat::R32Float)
        )
    }

    #[must_use]
    pub fn external_texture_is_hardware_srgb(&self, handle: ExternalTextureHandle) -> bool {
        self.external_textures
            .get(&handle)
            .is_some_and(|r| r.hardware_srgb)
    }

    #[must_use]
    pub fn query_static_sdr_preview_slot(
        &self,
        handle: ExternalTextureHandle,
    ) -> Option<StaticSdrPreviewSlot> {
        let record = self.external_textures.get(&handle)?;
        let ExternalTextureState::Ready {
            slot,
            width,
            height,
        } = record.state
        else {
            return None;
        };
        if !matches!(
            record.format,
            ExternalTextureFormat::Rgba8Unorm | ExternalTextureFormat::Bgra8Unorm
        ) {
            return None;
        }
        Some(StaticSdrPreviewSlot {
            handle,
            slot,
            width,
            height,
            srgb: record.srgb,
            hardware_srgb: record.hardware_srgb,
        })
    }

    pub fn take_external_texture_ops(&mut self) -> Vec<ExternalTextureOp> {
        core::mem::take(&mut self.external_ops)
    }

    pub fn commit_external_texture_slot(
        &mut self,
        handle: ExternalTextureHandle,
        slot: Result<u32, String>,
    ) {
        let holders: Vec<ExternalTextureHandle> = self
            .external_physical_refs
            .get(&handle)
            .cloned()
            .unwrap_or_else(|| vec![handle]);
        let mut content_key_to_update = None;
        let mut committed_state = None;
        let mut updated_any = false;

        for logical in holders {
            let Some(record) = self.external_textures.get_mut(&logical) else {
                continue;
            };
            if record.state == ExternalTextureState::Released {
                continue;
            }
            if content_key_to_update.is_none() {
                content_key_to_update = record.content_key;
            }
            match &slot {
                Ok(bound_slot) => {
                    let next_state = ExternalTextureState::Ready {
                        slot: *bound_slot,
                        width: record.width,
                        height: record.height,
                    };
                    record.state = next_state;
                    committed_state = Some(next_state);
                }
                Err(_) => {
                    record.state = ExternalTextureState::Failed;
                    record.content_key = None;
                }
            }
            updated_any = true;
        }

        if !updated_any {
            return;
        }
        match slot {
            Ok(bound_slot) => {
                let generation = self.slot_generations.entry(bound_slot).or_insert(0);
                *generation = generation.saturating_add(1).max(1);
                if let (Some(key), Some(next_state)) = (content_key_to_update, committed_state) {
                    if let Some(entry) = self.external_content_cache.get_mut(&key) {
                        if entry.physical_handle == handle {
                            entry.state = next_state;
                        }
                    }
                }
            }
            Err(_) => {
                self.external_physical_refs.remove(&handle);
                if let Some(key) = content_key_to_update {
                    if self
                        .external_content_cache
                        .get(&key)
                        .is_some_and(|e| e.physical_handle == handle)
                    {
                        self.external_content_cache.remove(&key);
                    }
                }
            }
        }
        self.external_dirty = true;
    }

    pub fn invalidate_all_external_textures(&mut self) {
        self.external_ops.clear();
        self.managed_external_ops.clear();
        self.blurred_slots.clear();
        self.last_blurred_slots.clear();
        self.blurred_region_lru.clear();
        self.slot_generations.clear();
        self.external_content_cache.clear();
        self.external_physical_refs.clear();
        for record in self.external_textures.values_mut() {
            record.content_key = None;
            match record.state {
                ExternalTextureState::Pending | ExternalTextureState::Ready { .. } => {
                    record.state = ExternalTextureState::Failed;
                }
                ExternalTextureState::Failed | ExternalTextureState::Released => {}
            }
        }
        self.external_dirty = true;
    }

    pub fn set_video_surface_label(
        &mut self,
        handle: VideoSurfaceHandle,
        label: impl Into<Arc<str>>,
    ) {
        let label: Arc<str> = label.into();
        if label.is_empty() {
            self.video_surface_labels.remove(&handle);
        } else {
            self.video_surface_labels.insert(handle, label);
        }
    }

    #[must_use]
    pub fn video_surface_label(&self, handle: VideoSurfaceHandle) -> Option<&str> {
        self.video_surface_labels.get(&handle).map(AsRef::as_ref)
    }

    pub fn create_video_surface(&mut self) -> VideoSurfaceHandle {
        self.video_surfaces.create_surface()
    }

    pub fn create_video_surface_labeled(
        &mut self,
        label: impl Into<Arc<str>>,
    ) -> VideoSurfaceHandle {
        let handle = self.create_video_surface();
        self.set_video_surface_label(handle, label);
        handle
    }

    pub fn submit_video_frame(
        &mut self,
        handle: VideoSurfaceHandle,
        frame: VideoFramePayload,
    ) -> Result<(), VideoFrameError> {
        self.video_surfaces.submit_frame(handle, frame)
    }

    pub fn release_video_surface(&mut self, handle: VideoSurfaceHandle) {
        self.video_surfaces.release_surface(handle);
        self.video_surface_labels.remove(&handle);
    }

    #[must_use]
    pub fn video_surface_state(&self, handle: VideoSurfaceHandle) -> Option<&VideoSurfaceState> {
        self.video_surfaces.state(handle)
    }

    #[must_use]
    pub fn video_surface_slot(&self, handle: VideoSurfaceHandle) -> Option<(u32, u32, u32)> {
        self.video_surfaces.slot(handle)
    }

    pub fn mark_video_surface_visible(&mut self, handle: VideoSurfaceHandle, frame_index: u64) {
        self.video_surfaces.mark_visible(handle, frame_index);
    }

    pub fn set_video_vram_budget_bytes(&mut self, budget: u64) {
        self.video_surfaces.set_vram_budget_bytes(budget);
    }

    #[must_use]
    pub const fn video_vram_budget_bytes(&self) -> u64 {
        self.video_surfaces.vram_budget_bytes()
    }

    pub fn set_video_upload_tier(&mut self, tier: VideoUploadTier) {
        self.video_surfaces.set_upload_tier(tier);
    }

    pub fn drain_video_surface_ops(&mut self, frame_index: u64) -> Vec<VideoSurfaceOp> {
        self.video_surfaces.drain_ops(frame_index)
    }

    pub fn commit_video_surface_slot(
        &mut self,
        handle: VideoSurfaceHandle,
        slot: u32,
        width: u32,
        height: u32,
        format: VideoPixelFormat,
        vram_bytes: u64,
    ) -> Option<u32> {
        let old = self
            .video_surfaces
            .commit_slot(handle, slot, width, height, format, vram_bytes);
        if let Some(stale) = old {
            self.remove_blurred_slots_for_source(stale);
            self.slot_generations.remove(&stale);
        }
        let generation = self.slot_generations.entry(slot).or_insert(0);
        *generation = generation.saturating_add(1).max(1);
        old
    }

    pub fn mark_video_surface_upload_failed(
        &mut self,
        handle: VideoSurfaceHandle,
        width: u32,
        height: u32,
        format: VideoPixelFormat,
    ) -> Option<u32> {
        let stale = self
            .video_surfaces
            .mark_upload_failed(handle, width, height, format);
        if let Some(slot) = stale {
            self.remove_blurred_slots_for_source(slot);
            self.slot_generations.remove(&slot);
        }
        stale
    }

    fn remove_blurred_slots_for_source(&mut self, source_slot: u32) {
        self.blurred_slots
            .retain(|key, _| key.source_slot != source_slot);
        self.last_blurred_slots.remove(&source_slot);
        self.blurred_region_lru
            .retain(|key| key.source_slot != source_slot);
    }

    fn deterministic_fallback_blurred_slot_for_source(&self, source_slot: u32) -> Option<u32> {
        self.blurred_slots
            .iter()
            .filter(|(k, _)| k.source_slot == source_slot)
            .max_by_key(|(k, slot)| {
                (
                    k.is_full(),
                    k.quality_tier,
                    k.radius_centipx,
                    k.uv_rect_bits,
                    **slot,
                )
            })
            .map(|(_, &slot)| slot)
    }

    fn refresh_last_blurred_slot_for_source(&mut self, source_slot: u32) {
        let replacement = self.deterministic_fallback_blurred_slot_for_source(source_slot);
        match replacement {
            Some(slot) => {
                self.last_blurred_slots.insert(source_slot, slot);
            }
            None => {
                self.last_blurred_slots.remove(&source_slot);
            }
        }
    }

    pub fn clear_blurred_texture_slots_for_source(&mut self, source_slot: u32) {
        self.remove_blurred_slots_for_source(source_slot);
    }

    #[must_use]
    pub fn blurred_texture_slot(&self, source_slot: u32) -> Option<u32> {
        self.blurred_texture_region_slot(source_slot, TextureBlurSourceKey::FULL_UV_RECT)
    }

    #[must_use]
    pub fn blurred_texture_slot_with_radius(&self, source_slot: u32, radius: f32) -> Option<u32> {
        self.blurred_texture_slot_for_key(TextureBlurSourceKey::full_with_radius(
            source_slot,
            radius,
        ))
    }

    #[must_use]
    pub fn blurred_texture_slot_with_radius_and_tier(
        &self,
        source_slot: u32,
        radius: f32,
        quality_tier: unbound_gpu::BlurQualityTier,
    ) -> Option<u32> {
        self.blurred_texture_slot_for_key(TextureBlurSourceKey::full_with_radius_and_tier(
            source_slot,
            radius,
            quality_tier,
        ))
    }

    #[must_use]
    pub fn previous_blurred_texture_slot_for_source(&self, source_slot: u32) -> Option<u32> {
        self.last_blurred_slots
            .get(&source_slot)
            .copied()
            .or_else(|| self.deterministic_fallback_blurred_slot_for_source(source_slot))
    }

    #[must_use]
    pub fn blurred_texture_region_slot(
        &self,
        source_slot: u32,
        source_uv_rect: [f32; 4],
    ) -> Option<u32> {
        let key = TextureBlurSourceKey::sub_rect(source_slot, source_uv_rect);
        self.blurred_slots.get(&key).copied()
    }

    #[must_use]
    pub fn blurred_texture_region_slot_with_radius(
        &self,
        source_slot: u32,
        source_uv_rect: [f32; 4],
        radius: f32,
    ) -> Option<u32> {
        self.blurred_texture_slot_for_key(TextureBlurSourceKey::sub_rect_with_radius(
            source_slot,
            source_uv_rect,
            radius,
        ))
    }

    #[must_use]
    pub fn blurred_texture_slot_for_key(&self, key: TextureBlurSourceKey) -> Option<u32> {
        self.blurred_slots.get(&key).copied()
    }

    pub fn commit_blurred_texture_slot(&mut self, source_slot: u32, output_slot: Option<u32>) {
        let _ = self.commit_blurred_texture_region_slot(
            source_slot,
            TextureBlurSourceKey::FULL_UV_RECT,
            output_slot,
        );
    }

    pub fn commit_blurred_texture_region_slot(
        &mut self,
        source_slot: u32,
        source_uv_rect: [f32; 4],
        output_slot: Option<u32>,
    ) -> Option<u32> {
        self.commit_blurred_texture_slot_for_key(
            TextureBlurSourceKey::sub_rect(source_slot, source_uv_rect),
            output_slot,
        )
    }

    pub fn commit_blurred_texture_slot_for_key(
        &mut self,
        key: TextureBlurSourceKey,
        output_slot: Option<u32>,
    ) -> Option<u32> {
        match output_slot {
            Some(out) => {
                self.blurred_slots.insert(key, out);
                if key.is_full() || !self.last_blurred_slots.contains_key(&key.source_slot) {
                    self.last_blurred_slots.insert(key.source_slot, out);
                }
                if !key.is_full() {
                    if let Some(pos) = self.blurred_region_lru.iter().position(|k| *k == key) {
                        self.blurred_region_lru.remove(pos);
                    }
                    self.blurred_region_lru.push(key);
                    if self.blurred_region_lru.len() > MAX_SUB_REGION_BLUR_SLOTS {
                        let evicted_key = self.blurred_region_lru.remove(0);
                        let removed = self.blurred_slots.remove(&evicted_key);
                        if removed.is_some()
                            && self.last_blurred_slots.get(&evicted_key.source_slot)
                                == removed.as_ref()
                        {
                            self.refresh_last_blurred_slot_for_source(evicted_key.source_slot);
                        }
                        return removed;
                    }
                }
                None
            }
            None => {
                if !key.is_full() {
                    self.blurred_region_lru.retain(|k| *k != key);
                }
                let removed = self.blurred_slots.remove(&key);
                if removed.is_some()
                    && self.last_blurred_slots.get(&key.source_slot) == removed.as_ref()
                {
                    self.refresh_last_blurred_slot_for_source(key.source_slot);
                }
                removed
            }
        }
    }

    #[must_use]
    pub fn source_slot_generation(&self, source_slot: u32) -> u64 {
        self.slot_generations
            .get(&source_slot)
            .copied()
            .unwrap_or(1)
    }

    pub fn bump_slot_generation(&mut self, source_slot: u32) -> u64 {
        let generation = self.slot_generations.entry(source_slot).or_insert(0);
        *generation = generation.saturating_add(1).max(1);
        *generation
    }

    #[must_use]
    pub fn video_surface_metrics(&self) -> VideoSurfaceMetrics {
        self.video_surfaces.metrics()
    }

    pub fn invalidate_all_video_surfaces(&mut self) {
        self.video_surfaces.invalidate_all();
        self.blurred_slots.clear();
        self.last_blurred_slots.clear();
        self.blurred_region_lru.clear();
        self.slot_generations.clear();
    }

    pub fn set_bc7_capabilities(&mut self, caps: CompressedTextureCapabilities) {
        self.bc7.set_capabilities(caps);
    }

    pub fn set_bc7_gpu_backed(&mut self, gpu_backed: bool) {
        self.bc7.set_gpu_backed(gpu_backed);
    }

    #[must_use]
    pub const fn bc7_capabilities(&self) -> CompressedTextureCapabilities {
        self.bc7.capabilities()
    }

    pub fn set_vram_budget_bytes(&mut self, budget_bytes: u64) {
        self.bc7.set_vram_budget_bytes(budget_bytes);
    }

    #[must_use]
    pub const fn vram_budget_bytes(&self) -> u64 {
        self.bc7.vram_budget_bytes()
    }

    pub fn set_bc7_upload_pacing(&mut self, budget: UploadPacingBudget) {
        self.bc7.set_upload_pacing(budget);
    }

    #[must_use]
    pub const fn bc7_upload_pacing(&self) -> UploadPacingBudget {
        self.bc7.upload_pacing()
    }

    pub fn set_bc7_atlas_threshold(&mut self, threshold_px: u32) {
        self.bc7.set_atlas_threshold(threshold_px);
    }

    pub fn submit_compressed_bc7(
        &mut self,
        payload: CompressedTexturePayload,
    ) -> Result<AssetId, AssetError> {
        let id = AssetId(self.next_id);
        self.next_id = self.next_id.wrapping_add(1).max(1);
        let label = payload.debug_label().map(str::to_owned);
        let res = self.bc7.submit_for(id, payload)?;
        if let Some(label) = label {
            self.set_asset_label(res, label);
        }
        Ok(res)
    }

    pub fn submit_compressed_bc7_for(
        &mut self,
        id: AssetId,
        payload: CompressedTexturePayload,
    ) -> Result<AssetId, AssetError> {
        if id.raw() >= self.next_id {
            self.next_id = id.raw().saturating_add(1).max(1);
        }
        let label = payload.debug_label().map(str::to_owned);
        let res = self.bc7.submit_for(id, payload)?;
        if let Some(label) = label {
            self.set_asset_label(res, label);
        }
        Ok(res)
    }

    pub fn cancel_compressed_upload(&mut self, id: AssetId) -> bool {
        self.bc7.cancel_upload(id)
    }

    pub fn touch(&self, id: AssetId) {
        self.bc7.touch_explicit(id);
    }

    pub fn take_bc7_ops(&mut self) -> Vec<Bc7GpuOp> {
        self.bc7.take_ops()
    }

    pub fn commit_bc7_page_slot(&mut self, page_id: AtlasPageId, slot: Result<u32, String>) {
        self.bc7.commit_page_slot(page_id, slot);
    }

    pub fn commit_bc7_standalone_slot(&mut self, asset_id: AssetId, slot: Result<u32, String>) {
        self.bc7.commit_standalone_slot(asset_id, slot);
    }

    pub fn invalidate_all_bc7_pages(&mut self) {
        self.bc7.invalidate_all_pages();
        self.blurred_slots.clear();
        self.last_blurred_slots.clear();
        self.blurred_region_lru.clear();
    }

    #[must_use]
    pub const fn tile_atlas(&self) -> &TileAtlasPool {
        &self.tile_atlas
    }

    pub fn tile_atlas_mut(&mut self) -> &mut TileAtlasPool {
        &mut self.tile_atlas
    }

    pub fn set_tile_atlas_gpu_backed(&mut self, gpu_backed: bool) {
        self.tile_atlas.set_gpu_backed(gpu_backed);
    }

    #[must_use]
    pub const fn gpu_device_luid(&self) -> Option<[u8; 8]> {
        self.gpu_device_luid
    }

    pub fn set_gpu_device_luid(&mut self, luid: Option<[u8; 8]>) {
        self.gpu_device_luid = luid;
    }

    pub fn configure_tile_atlas_preset(&mut self, preset: TileAtlasPagePreset) {
        self.tile_atlas.reconfigure_preset(preset);
    }

    pub fn set_tile_atlas_upload_budget_per_frame(&mut self, budget: usize) {
        self.tile_atlas.set_upload_budget_per_frame(budget);
    }

    pub fn set_tile_atlas_gpu_blit_budget_per_frame(&mut self, budget: usize) {
        self.tile_atlas.set_gpu_blit_budget_per_frame(budget);
    }

    pub fn blit_tile_from_external(
        &mut self,
        source: ExternalImageDesc,
    ) -> Result<TileAtlasHandle, GpuError> {
        self.tile_atlas.blit_tile_from_external(source)
    }

    pub fn blit_tile_from_external_with_content_size(
        &mut self,
        content_width: u32,
        content_height: u32,
        source: ExternalImageDesc,
    ) -> Result<TileAtlasHandle, GpuError> {
        self.tile_atlas.blit_tile_from_external_with_content_size(
            content_width,
            content_height,
            source,
        )
    }

    pub fn update_tile_from_external(
        &mut self,
        handle: TileAtlasHandle,
        source: ExternalImageDesc,
    ) -> Result<(), GpuError> {
        self.tile_atlas.update_tile_from_external(handle, source)
    }

    pub fn evict_external_heaps(&mut self, keys: Vec<u64>) {
        self.tile_atlas.evict_external_heaps(keys);
    }

    pub fn take_tile_atlas_ops(&mut self) -> Vec<TileAtlasOp> {
        self.tile_atlas.take_ops()
    }

    pub fn commit_tile_atlas_page_slot(&mut self, page_id: u32, slot: Result<u32, String>) {
        self.tile_atlas.commit_page_slot(page_id, slot);
    }

    pub fn commit_tile_atlas_page_slot_with_allocation(
        &mut self,
        page_id: u32,
        slot: Result<u32, String>,
        allocation_bytes: Option<u64>,
    ) {
        self.tile_atlas
            .commit_page_slot_with_allocation(page_id, slot, allocation_bytes);
    }

    pub fn invalidate_all_tile_atlas(&mut self) {
        self.tile_atlas.invalidate_all();
    }

    pub fn invalidate_all_rgba_atlas(&mut self) {
        self.uploads.clear();
        self.atlas = ShelfAtlas::default();
        self.png_content_cache.clear();
        self.png_encoded_to_content.clear();
        self.png_pending_encoded_hashes.clear();
        self.png_asset_keys.clear();
        self.png_dirty = false;
        for state in self.residency.values_mut() {
            if matches!(state, AssetResidency::Ready { size, .. } if *size != Vec2::ZERO) {
                *state = AssetResidency::Failed;
            }
        }
    }

    pub fn set_bc7_cold_page_retain_frames(&mut self, frames: u64) {
        self.bc7.set_cold_page_retain_frames(frames);
    }

    #[must_use]
    pub const fn bc7_cold_page_retain_frames(&self) -> u64 {
        self.bc7.cold_page_retain_frames()
    }

    pub fn request_trim_staging(&mut self) {
        self.staging_trim_requested = true;
    }

    pub fn take_staging_trim_requested(&mut self) -> bool {
        core::mem::take(&mut self.staging_trim_requested)
    }

    pub fn reclaim_all_empty_tile_atlas_pages(&mut self) -> Vec<u32> {
        self.tile_atlas.reclaim_all_empty_pages()
    }

    #[must_use]
    pub const fn rgba_atlas_pages(&self) -> u32 {
        self.atlas.active_pages()
    }

    #[must_use]
    pub const fn rgba_atlas_live_allocations(&self) -> usize {
        self.atlas.live_allocations()
    }

    #[must_use]
    pub fn ready_external_texture_count(&self) -> u32 {
        self.external_textures
            .values()
            .filter(|record| matches!(record.state, ExternalTextureState::Ready { .. }))
            .count() as u32
    }

    #[must_use]
    pub fn atlas_page_size(&self, layer: u32) -> u32 {
        self.atlas.page_size(layer)
    }

    #[must_use]
    pub fn estimated_tracked_vram_bytes(&self) -> u64 {
        let rgba_atlas_bytes = self.atlas.total_estimated_vram_bytes();
        let mut counted_physical = FxHashSet::default();
        let external_bytes = self
            .external_textures
            .values()
            .fold(0u64, |acc, record| match record.state {
                ExternalTextureState::Ready { .. } => {
                    if counted_physical.insert(record.physical_handle) {
                        acc.saturating_add(record.total_bytes())
                    } else {
                        acc
                    }
                }
                ExternalTextureState::Pending
                | ExternalTextureState::Failed
                | ExternalTextureState::Released => acc,
            });
        rgba_atlas_bytes
            .saturating_add(self.bc7.physical_vram_bytes())
            .saturating_add(self.tile_atlas.vram_bytes())
            .saturating_add(self.video_surfaces.metrics().vram_bytes)
            .saturating_add(external_bytes)
    }

    #[must_use]
    pub fn bc7_active_pages(&self) -> usize {
        self.bc7.active_pages()
    }

    #[must_use]
    pub const fn bc7_vram_bytes(&self) -> u64 {
        self.bc7.vram_bytes()
    }

    #[must_use]
    pub fn bc7_physical_vram_bytes(&self) -> u64 {
        self.bc7.physical_vram_bytes()
    }

    pub fn set_bc7_zero_ref_retain_frames(&mut self, frames: u64) {
        self.bc7.set_zero_ref_retain_frames(frames);
    }

    #[must_use]
    pub fn bc7_unique_resident_count(&self) -> usize {
        self.bc7.unique_resident_count()
    }

    #[must_use]
    pub const fn bc7_uploads_this_frame(&self) -> usize {
        self.bc7.uploads_this_frame()
    }

    #[must_use]
    pub fn bc7_pending_uploads(&self) -> usize {
        self.bc7.pending_uploads()
    }

    #[must_use]
    pub const fn bc7_eviction_count(&self) -> u64 {
        self.bc7.eviction_count()
    }

    #[must_use]
    pub const fn bc7_fallback_active(&self) -> bool {
        self.bc7.fallback_active()
    }

    #[must_use]
    pub fn bc7_asset_state(&self, id: AssetId) -> CompressedAssetState {
        self.bc7.asset_state(id)
    }

    #[must_use]
    pub fn is_bc7_ready(&self, id: AssetId) -> bool {
        self.bc7.is_ready(id)
    }

    pub fn take_newly_ready_bc7_assets(&mut self) -> Vec<AssetId> {
        self.bc7.take_newly_ready()
    }

    #[must_use]
    pub fn is_bc7_standalone(&self, id: AssetId) -> bool {
        self.bc7.is_standalone(id)
    }

    pub(crate) fn begin_bc7_view_pass(&mut self) {
        self.bc7.begin_view_pass();
    }

    #[must_use]
    pub fn slot_debug_label(&self, slot: u32) -> Option<&str> {
        for (handle, record) in &self.external_textures {
            if matches!(record.state, ExternalTextureState::Ready { slot: s, .. } if s == slot) {
                if let Some(label) = self.external_texture_label(*handle) {
                    return Some(label);
                }
            }
        }
        for (handle, label) in &self.video_surface_labels {
            if matches!(self.video_surfaces.slot(*handle), Some((s, _, _)) if s == slot) {
                return Some(label.as_ref());
            }
        }
        if let Some(asset_id) = self.bc7.standalone_asset_by_slot(slot) {
            return self.asset_label(asset_id);
        }
        None
    }

    #[must_use]
    pub fn rgba_atlas_items_on_layer(
        &self,
        layer: u32,
    ) -> Vec<(AssetId, Option<&str>, Rect, Vec2)> {
        let mut items: Vec<_> = self
            .residency
            .iter()
            .filter_map(|(&id, state)| match *state {
                AssetResidency::Ready {
                    layer: item_layer,
                    uv,
                    size,
                } if item_layer == layer && size != Vec2::ZERO => {
                    Some((id, self.asset_label(id), uv, size))
                }
                _ => None,
            })
            .collect();
        items.sort_by_key(|item| item.0.raw());
        items
    }

    #[must_use]
    pub fn bc7_page_items_by_slot(&self, slot: u32) -> Vec<Bc7PagePackingItem<'_>> {
        self.bc7
            .page_items_by_slot(slot)
            .into_iter()
            .map(|item| Bc7PagePackingItem {
                asset_id: item.asset_id,
                label: self.asset_label(item.asset_id),
                x: item.x,
                y: item.y,
                width: item.width,
                height: item.height,
                uv_bounds: item.uv_bounds,
                vram_bytes: item.vram_bytes,
            })
            .collect()
    }

    pub(crate) fn finish_bc7_frame_lru(&mut self) -> bool {
        self.bc7.finish_frame_lru()
    }
}

impl ImageAssetResolver for AssetHub {
    fn resolve(&self, id: AssetId) -> Option<ResolvedImage> {
        if let Some(residency) = self.residency.get(&id) {
            return match residency {
                AssetResidency::Ready { layer, uv, size } => Some(ResolvedImage {
                    layer: *layer,
                    uv: *uv,
                    size: *size,
                    rotate_ccw90: false,
                }),
                AssetResidency::Loading | AssetResidency::Failed => None,
            };
        }
        self.bc7.resolve(id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tiny_png(width: u32, height: u32) -> Vec<u8> {
        let mut bytes = Vec::new();
        {
            let mut encoder = png::Encoder::new(&mut bytes, width, height);
            encoder.set_color(png::ColorType::Rgba);
            encoder.set_depth(png::BitDepth::Eight);
            let mut writer = encoder.write_header().unwrap();
            writer
                .write_image_data(&vec![128u8; (width * height * 4) as usize])
                .unwrap();
        }
        bytes
    }

    #[test]
    fn the_shelf_packer_advances_shelves_and_pages_without_overlapping() {
        let mut atlas = ShelfAtlas::default();
        let first = atlas.allocate(2000, 10).expect("first shelf");
        assert_eq!((first.layer, first.x, first.y), (0, 0, 0));
        let second = atlas.allocate(2000, 10).expect("second shelf");
        assert_eq!((second.layer, second.x, second.y), (0, 0, 11));
        let third = atlas.allocate(4, 2040).expect("next page");
        assert_eq!(third.layer, 1);
        assert_eq!((third.x, third.y), (0, 0));
    }

    #[test]
    fn an_oversized_image_is_refused() {
        let mut atlas = ShelfAtlas::default();
        assert!(atlas.allocate(PAGE_SIZE + 1, 1).is_none());
        assert!(atlas.allocate(1, 0).is_none());
    }

    #[test]
    fn shelf_atlas_starts_at_512_grows_to_1024_and_2048_with_exact_uvs() {
        let mut atlas = ShelfAtlas::default();
        assert_eq!(atlas.page_size(0), 512);
        assert_eq!(atlas.total_estimated_vram_bytes(), 0);

        let (first, resized0) = atlas.allocate_tracked(300, 300).expect("first 300x300");
        assert_eq!(resized0, None);
        assert_eq!((first.layer, first.x, first.y), (0, 0, 0));
        assert_eq!(atlas.page_size(0), 512);
        assert_eq!(atlas.total_estimated_vram_bytes(), 512 * 512 * 4);
        assert_eq!(
            atlas.uv_for_allocation(first),
            Rect::new(0.0, 0.0, 300.0 / 512.0, 300.0 / 512.0)
        );

        let (second, resized1) = atlas.allocate_tracked(300, 300).expect("second 300x300");
        assert_eq!(resized1, Some(0));
        assert_eq!((second.layer, second.x, second.y), (0, 301, 0));
        assert_eq!(atlas.page_size(0), 1024);
        assert_eq!(atlas.total_estimated_vram_bytes(), 1024 * 1024 * 4);
        assert_eq!(
            atlas.uv_for_allocation(first),
            Rect::new(0.0, 0.0, 300.0 / 1024.0, 300.0 / 1024.0)
        );
        assert_eq!(
            atlas.uv_for_allocation(second),
            Rect::new(301.0 / 1024.0, 0.0, 300.0 / 1024.0, 300.0 / 1024.0)
        );

        let (third, resized2) = atlas.allocate_tracked(1200, 100).expect("third 1200x100");
        assert_eq!(resized2, Some(0));
        assert_eq!((third.layer, third.x, third.y), (0, 602, 0));
        assert_eq!(atlas.page_size(0), 2048);
        assert_eq!(atlas.total_estimated_vram_bytes(), 2048 * 2048 * 4);
        assert_eq!(
            atlas.uv_for_allocation(first),
            Rect::new(0.0, 0.0, 300.0 / 2048.0, 300.0 / 2048.0)
        );
        assert_eq!(
            atlas.uv_for_allocation(third),
            Rect::new(602.0 / 2048.0, 0.0, 1200.0 / 2048.0, 100.0 / 2048.0)
        );

        atlas.free(first);
        atlas.free(second);
        atlas.free(third);
        assert_eq!(atlas.active_pages(), 0);
        assert_eq!(atlas.page_size(0), 512);
        assert_eq!(atlas.total_estimated_vram_bytes(), 0);
    }

    #[test]
    fn a_png_becomes_ready_with_an_atlas_rect_and_an_upload() {
        let mut hub = AssetHub::new();
        let mut text = TextEngine::new();
        let id = hub.request_png(tiny_png(4, 3));
        assert_eq!(hub.residency(id), Some(AssetResidency::Loading));
        let mut dirty = DirtyFlags::NONE;
        for _ in 0..200 {
            dirty = dirty.merge(hub.poll(&mut text));
            if hub.residency(id) != Some(AssetResidency::Loading) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert!(dirty.contains(DirtyFlags::PAINT));
        let Some(AssetResidency::Ready { layer, uv, size }) = hub.residency(id) else {
            panic!("the asset never became ready: {:?}", hub.failures());
        };
        assert_eq!(layer, 0);
        assert_eq!(size, Vec2::new(4.0, 3.0));
        assert_eq!(
            uv,
            Rect::new(
                0.0,
                0.0,
                4.0 / INITIAL_PAGE_SIZE as f32,
                3.0 / INITIAL_PAGE_SIZE as f32
            )
        );
        let uploads = hub.take_uploads();
        assert_eq!(uploads.len(), 1);
        assert_eq!(uploads[0].data.len(), 4 * 3 * 4);
        let resolved = hub.resolve(id).expect("a ready asset resolves");
        assert_eq!(resolved.layer, layer);
    }

    #[test]
    fn a_malformed_png_fails_without_retrying() {
        let mut hub = AssetHub::new();
        let mut text = TextEngine::new();
        let id = hub.request_png(b"not a png".to_vec());
        for _ in 0..200 {
            hub.poll(&mut text);
            if hub.residency(id) != Some(AssetResidency::Loading) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert_eq!(hub.residency(id), Some(AssetResidency::Failed));
        assert_eq!(hub.inflight(), 0);
    }

    #[test]
    fn shelf_atlas_never_spills_into_icon_or_external_texture_slots() {
        let mut atlas = ShelfAtlas::default();
        assert_eq!(SHELF_ATLAS_MAX_LAYERS, 40);
        const {
            assert!(SHELF_ATLAS_MAX_LAYERS < EXTERNAL_TEXTURE_BASE);
        }
        let mut allocs = Vec::new();
        for expected_layer in 0..SHELF_ATLAS_MAX_LAYERS {
            let slot = atlas
                .allocate(PAGE_SIZE, PAGE_SIZE)
                .expect("layer fits in RGBA8 shelf pool below IconAtlas");
            assert_eq!(slot.layer, expected_layer);
            assert!(slot.layer < ICON_RGBA8_BASE_LAYER);
            allocs.push(slot);
        }
        assert!(
            atlas.allocate(16, 16).is_none(),
            "layer >= SHELF_ATLAS_MAX_LAYERS (40) must be refused"
        );
        assert_eq!(atlas.active_pages(), SHELF_ATLAS_MAX_LAYERS);

        atlas.free(allocs[5]);
        let reused = atlas
            .allocate(PAGE_SIZE, PAGE_SIZE)
            .expect("freed layer 5 must be reusable");
        assert_eq!(reused.layer, 5);
        assert_eq!((reused.x, reused.y), (0, 0));

        for (idx, alloc) in allocs.into_iter().enumerate() {
            if idx != 5 {
                atlas.free(alloc);
            }
        }
        atlas.free(reused);
        assert_eq!(atlas.live_allocations(), 0);
        assert_eq!(atlas.active_pages(), 0);
    }

    #[test]
    fn external_texture_upload_update_release_lifecycle() {
        let mut hub = AssetHub::new();
        let rgba = vec![255u8; 4 * 4 * 4];
        let handle = hub.upload_external_rgba8(4, 4, true, rgba.clone());
        assert_eq!(
            hub.external_texture_state(handle),
            Some(ExternalTextureState::Pending)
        );
        assert_eq!(hub.external_texture_slot(handle), None);

        let ops = hub.take_external_texture_ops();
        assert_eq!(ops.len(), 1);
        assert!(matches!(
            &ops[0],
            ExternalTextureOp::Upload {
                handle: h,
                width: 4,
                height: 4,
                srgb: true,
                filter: ExternalTextureFilter::Linear,
                address_mode: TextureAddressMode::ClampToEdge,
                rgba: data,
            } if *h == handle && data.len() == 64
        ));

        hub.commit_external_texture_slot(handle, Ok(48));
        assert_eq!(hub.external_texture_slot(handle), Some((48, 4, 4)));

        let updated = vec![128u8; 4 * 4 * 4];
        assert!(hub.update_external_rgba8(handle, 4, 4, updated));
        let ops = hub.take_external_texture_ops();
        assert_eq!(ops.len(), 1);
        assert!(matches!(
            &ops[0],
            ExternalTextureOp::Update {
                handle: h,
                width: 4,
                height: 4,
                ..
            } if *h == handle
        ));

        assert!(hub.release_external_texture(handle));
        assert_eq!(
            hub.external_texture_state(handle),
            Some(ExternalTextureState::Released)
        );
        assert_eq!(hub.external_texture_slot(handle), None);
        assert!(!hub.update_external_rgba8(handle, 4, 4, rgba));

        let ops = hub.take_external_texture_ops();
        assert_eq!(ops, vec![ExternalTextureOp::Release { handle }]);
    }

    #[test]
    fn same_frame_upload_and_release_coalesces_to_noop() {
        let mut hub = AssetHub::new();
        let rgba = vec![42u8; 2 * 2 * 4];
        let handle = hub.upload_external_rgba8(2, 2, false, rgba.clone());
        assert!(hub.update_external_rgba8(handle, 2, 2, rgba.clone()));
        assert!(hub.release_external_texture(handle));
        assert_eq!(
            hub.external_texture_state(handle),
            Some(ExternalTextureState::Released)
        );
        assert!(
            hub.take_external_texture_ops().is_empty(),
            "same-frame upload + release must coalesce without GPU ops"
        );
        assert!(!hub.update_external_rgba8(handle, 2, 2, rgba));
    }

    #[test]
    fn invalidate_all_external_textures_clears_stale_slots() {
        let mut hub = AssetHub::new();
        let h1 = hub.upload_external_rgba8(2, 2, true, vec![1u8; 16]);
        let _ = hub.take_external_texture_ops();
        hub.commit_external_texture_slot(h1, Ok(49));
        let h2 = hub.upload_external_rgba8(2, 2, true, vec![2u8; 16]);
        assert_eq!(hub.external_texture_slot(h1), Some((49, 2, 2)));

        hub.invalidate_all_external_textures();
        assert_eq!(hub.external_texture_slot(h1), None);
        assert_eq!(
            hub.external_texture_state(h1),
            Some(ExternalTextureState::Failed)
        );
        assert_eq!(
            hub.external_texture_state(h2),
            Some(ExternalTextureState::Failed)
        );
        assert!(hub.take_external_texture_ops().is_empty());
    }

    #[test]
    fn external_texture_sampler_filter_and_repeat_mode_propagate_through_ops() {
        let mut hub = AssetHub::new();
        let h = hub.upload_external_rgba8_with_sampler(
            2,
            2,
            true,
            ExternalTextureFilter::Nearest,
            TextureAddressMode::Repeat,
            vec![255u8; 16],
        );
        let ops = hub.take_external_texture_ops();
        assert_eq!(ops.len(), 1);
        assert!(matches!(
            &ops[0],
            ExternalTextureOp::Upload {
                handle,
                filter: ExternalTextureFilter::Nearest,
                address_mode: TextureAddressMode::Repeat,
                ..
            } if *handle == h
        ));

        hub.commit_external_texture_slot(h, Ok(50));
        assert!(hub.set_external_texture_sampler(
            h,
            ExternalTextureFilter::Linear,
            TextureAddressMode::ClampToEdge,
        ));
        let ops2 = hub.take_external_texture_ops();
        assert_eq!(
            ops2,
            vec![ExternalTextureOp::SetSampler {
                handle: h,
                filter: ExternalTextureFilter::Linear,
                address_mode: TextureAddressMode::ClampToEdge,
            }]
        );
    }

    #[test]
    fn tile_atlas_ops_commit_and_invalidate_flow_through_asset_hub() {
        use crate::tile_assets::TileAtlasEntryState;

        let mut hub = AssetHub::new();
        hub.set_tile_atlas_gpu_backed(true);

        let cell_bytes = hub.tile_atlas().layout().cell_byte_len();
        let handle = hub
            .tile_atlas_mut()
            .upload_tile(vec![0x55u8; cell_bytes])
            .expect("upload tile into asset hub pool");
        assert!(matches!(
            hub.tile_atlas().state(handle),
            Some(TileAtlasEntryState::PendingPage {
                page_id: 0,
                cell_index: 0
            })
        ));
        assert!(hub.tile_atlas().resolve(handle).is_none());

        let ops = hub.take_tile_atlas_ops();
        assert_eq!(ops.len(), 2);
        assert!(matches!(
            ops[0],
            TileAtlasOp::CreatePage {
                page_id: 0,
                srgb: false,
                enable_storage: false,
                ..
            }
        ));
        assert!(matches!(
            ops[1],
            TileAtlasOp::UploadCell {
                page_id: 0,
                cell_index: 0,
                ..
            }
        ));
        assert!(hub.take_tile_atlas_ops().is_empty());

        hub.commit_tile_atlas_page_slot(0, Ok(72));
        let resolved = hub
            .tile_atlas()
            .resolve(handle)
            .expect("tile resolves after slot commit");
        assert_eq!(resolved.bindless_slot, 72);
        assert_eq!(resolved.page_id, 0);

        assert_eq!(hub.gpu_device_luid(), None);
        hub.set_gpu_device_luid(Some([1, 2, 3, 4, 5, 6, 7, 8]));
        assert_eq!(hub.gpu_device_luid(), Some([1, 2, 3, 4, 5, 6, 7, 8]));
        hub.configure_tile_atlas_preset(TileAtlasPagePreset::Thumbnail128);
        assert_eq!(hub.tile_atlas().layout().tile_px, 128);
        assert_eq!(hub.tile_atlas().layout().halo_px, 0);
        assert_eq!(hub.tile_atlas().layout().cells_per_page(), 256);
        hub.set_tile_atlas_upload_budget_per_frame(16);
        hub.set_tile_atlas_gpu_blit_budget_per_frame(56);
        assert_eq!(hub.tile_atlas().upload_budget().budget_per_frame(), 16);
        assert_eq!(hub.tile_atlas().gpu_blit_budget().budget_per_frame(), 56);
        let ext_desc = ExternalImageDesc::from_format(
            128,
            128,
            ExternalTextureFormat::Rgba8Unorm,
            unbound_gpu::ExternalMemoryHandleKind::OpaqueWin32,
            0x9999,
            128 * 128 * 4,
        )
        .with_heap_cache_key(77);
        let _ext_handle = hub
            .blit_tile_from_external(ext_desc)
            .expect("blit tile from external through AssetHub");
        hub.evict_external_heaps(vec![77]);
        let ext_ops = hub.take_tile_atlas_ops();
        assert!(ext_ops.iter().any(|op| matches!(
            op,
            TileAtlasOp::CreatePage {
                enable_storage: true,
                ..
            }
        )));
        assert!(
            ext_ops
                .iter()
                .any(|op| matches!(op, TileAtlasOp::BlitCellFromExternal { source, .. } if *source == ext_desc))
        );
        assert!(
            ext_ops.iter().any(
                |op| matches!(op, TileAtlasOp::EvictExternalHeaps { keys } if keys == &vec![77])
            )
        );
        assert_eq!(resolved.cell_index, 0);

        hub.invalidate_all_tile_atlas();
        assert!(hub.tile_atlas().resolve(handle).is_none());
        assert_eq!(
            hub.tile_atlas().state(handle),
            Some(TileAtlasEntryState::Evicted)
        );
        assert!(hub.take_tile_atlas_ops().is_empty());
    }

    #[test]
    fn invalidate_all_rgba_atlas_invalidates_images_resets_packer_and_preserves_fonts() {
        let mut hub = AssetHub::new();
        let mut text = TextEngine::new();

        let image_id = hub.request_png(tiny_png(4, 3));
        for _ in 0..200 {
            let _ = hub.poll(&mut text);
            if hub.residency(image_id) != Some(AssetResidency::Loading) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert!(matches!(
            hub.residency(image_id),
            Some(AssetResidency::Ready { layer: 0, size, .. }) if size == Vec2::new(4.0, 3.0)
        ));
        assert_eq!(hub.uploads.len(), 1);
        assert_eq!(hub.rgba_atlas_pages(), 1);
        assert!(hub.resolve(image_id).is_some());

        let font_id = AssetId(90_001);
        let loading_id = AssetId(90_002);
        let failed_id = AssetId(90_003);
        let font_residency = AssetResidency::Ready {
            layer: 0,
            uv: Rect::ZERO,
            size: Vec2::ZERO,
        };
        hub.residency.insert(font_id, font_residency);
        hub.residency.insert(loading_id, AssetResidency::Loading);
        hub.residency.insert(failed_id, AssetResidency::Failed);

        hub.invalidate_all_rgba_atlas();
        assert_eq!(hub.residency(image_id), Some(AssetResidency::Failed));
        assert!(hub.resolve(image_id).is_none());
        assert!(hub.take_uploads().is_empty());
        assert_eq!(hub.rgba_atlas_pages(), 0);
        assert_eq!(hub.residency(font_id), Some(font_residency));
        assert_eq!(hub.residency(loading_id), Some(AssetResidency::Loading));
        assert_eq!(hub.residency(failed_id), Some(AssetResidency::Failed));

        hub.invalidate_all_rgba_atlas();
        assert_eq!(hub.residency(image_id), Some(AssetResidency::Failed));
        assert_eq!(hub.residency(font_id), Some(font_residency));
        assert_eq!(hub.residency(loading_id), Some(AssetResidency::Loading));
        assert_eq!(hub.residency(failed_id), Some(AssetResidency::Failed));
        assert!(hub.take_uploads().is_empty());
        assert_eq!(hub.rgba_atlas_pages(), 0);

        let reloaded_id = hub.request_png(tiny_png(4, 3));
        for _ in 0..200 {
            let _ = hub.poll(&mut text);
            if hub.residency(reloaded_id) != Some(AssetResidency::Loading) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert_eq!(
            hub.residency(reloaded_id),
            Some(AssetResidency::Ready {
                layer: 0,
                uv: Rect::new(
                    0.0,
                    0.0,
                    4.0 / INITIAL_PAGE_SIZE as f32,
                    3.0 / INITIAL_PAGE_SIZE as f32,
                ),
                size: Vec2::new(4.0, 3.0),
            })
        );
        assert_eq!(hub.rgba_atlas_pages(), 1);
        assert_eq!(hub.take_uploads().len(), 1);
    }

    #[test]
    fn managed_external_texture_hdr_mip_and_import_ops_round_trip() {
        let mut hub = AssetHub::new();
        let hdr_desc =
            ManagedExternalTextureDesc::new_with_format(2, 2, ExternalTextureFormat::Rgba16Float)
                .with_mip_levels(2);
        let mip0 = vec![0u8; 2 * 2 * 8];
        let mip1 = vec![1u8; 8];
        let hdr_handle = hub.upload_external_texture_mips(hdr_desc, &[&mip0, &mip1]);
        assert_eq!(
            hub.external_texture_state(hdr_handle),
            Some(ExternalTextureState::Pending)
        );
        let ops = hub.take_managed_external_texture_ops();
        assert_eq!(ops.len(), 1);
        assert!(matches!(
            &ops[0],
            ManagedExternalTextureOp::Upload { handle, desc, data }
            if *handle == hdr_handle && *desc == hdr_desc && data.len() == 40
        ));

        hub.commit_external_texture_slot(hdr_handle, Ok(52));
        assert!(hub.update_external_texture_mips(hdr_handle, hdr_desc, &[&mip0, &mip1]));
        let update_ops = hub.take_managed_external_texture_ops();
        assert!(matches!(
            &update_ops[0],
            ManagedExternalTextureOp::Update { handle, .. } if *handle == hdr_handle
        ));
        assert!(hub.release_external_texture(hdr_handle));
        let rel_ops = hub.take_managed_external_texture_ops();
        assert_eq!(
            rel_ops,
            vec![ManagedExternalTextureOp::Release { handle: hdr_handle }]
        );

        let view_handle = hub.register_external_image_view(0x100, 0x200, 64, 64);
        assert_eq!(
            hub.external_texture_state(view_handle),
            Some(ExternalTextureState::Pending)
        );
        let invalid_view = hub.register_external_image_view(0, 0x200, 64, 64);
        assert_eq!(
            hub.external_texture_state(invalid_view),
            Some(ExternalTextureState::Failed)
        );

        let win32_desc = ExternalImageDesc::from_vk_format(
            32,
            32,
            ash::vk::Format::from_raw(97),
            unbound_gpu::ExternalMemoryHandleKind::D3D12Resource,
            0x1234,
            32 * 32 * 8,
        );
        let win32_handle = hub.import_external_image_win32(win32_desc);
        assert_eq!(
            hub.external_texture_state(win32_handle),
            Some(ExternalTextureState::Pending)
        );
        let reg_ops = hub.take_managed_external_texture_ops();
        assert_eq!(reg_ops.len(), 2);
        assert!(matches!(
            reg_ops[0],
            ManagedExternalTextureOp::RegisterView {
                handle,
                raw_image_view: 0x100,
                raw_sampler: 0x200,
                width: 64,
                height: 64,
            } if handle == view_handle
        ));
        assert!(matches!(
            reg_ops[1],
            ManagedExternalTextureOp::ImportWin32 { handle, .. } if handle == win32_handle
        ));
    }

    #[test]
    fn debug_label_side_tables_and_slot_lookup_work() {
        let mut hub = AssetHub::new();

        let ext =
            hub.upload_external_rgba8_labeled("preview://photo-1", 2, 2, true, vec![255u8; 16]);
        assert_eq!(hub.external_texture_label(ext), Some("preview://photo-1"));
        hub.commit_external_texture_slot(ext, Ok(52));
        assert_eq!(hub.slot_debug_label(52), Some("preview://photo-1"));
        hub.set_external_texture_label(ext, "preview://photo-1-updated");
        assert_eq!(hub.slot_debug_label(52), Some("preview://photo-1-updated"));
        assert!(hub.release_external_texture(ext));
        assert_eq!(hub.external_texture_label(ext), None);
        assert_eq!(hub.slot_debug_label(52), None);

        let video = hub.create_video_surface_labeled("video://player-main");
        assert_eq!(hub.video_surface_label(video), Some("video://player-main"));
        hub.release_video_surface(video);
        assert_eq!(hub.video_surface_label(video), None);

        let payload =
            unbound_asset::CompressedTexturePayload::bc7_unorm(1024, 1024, vec![0u8; 1024 * 1024])
                .expect("valid bc7 payload")
                .with_debug_label("bc7://hero-banner");
        let bc7_id = hub.submit_compressed_bc7(payload).expect("submit bc7");
        assert_eq!(hub.asset_label(bc7_id), Some("bc7://hero-banner"));
    }

    #[test]
    fn estimated_tracked_vram_bytes_accounts_for_external_formats_and_mipmaps() {
        let mut hub = AssetHub::new();
        assert_eq!(hub.estimated_tracked_vram_bytes(), 0);

        let rgba8_handle = hub.upload_external_rgba8(4, 3, false, vec![0u8; 48]);
        assert_eq!(hub.estimated_tracked_vram_bytes(), 0);
        hub.commit_external_texture_slot(rgba8_handle, Ok(48));
        assert_eq!(hub.estimated_tracked_vram_bytes(), 48);

        let hdr_desc =
            ManagedExternalTextureDesc::new_with_format(4, 4, ExternalTextureFormat::Rgba16Float)
                .with_mip_levels(3);
        let hdr_handle =
            hub.upload_external_texture_mips(hdr_desc, &[&[0u8; 128], &[0u8; 32], &[0u8; 8]]);
        hub.commit_external_texture_slot(hdr_handle, Ok(49));
        assert_eq!(hub.estimated_tracked_vram_bytes(), 48 + 168);

        let r32f_desc =
            ManagedExternalTextureDesc::new_with_format(4, 2, ExternalTextureFormat::R32Float)
                .with_mip_levels(3);
        let r32f_handle =
            hub.upload_external_texture_mips(r32f_desc, &[&[0u8; 32], &[0u8; 8], &[0u8; 4]]);
        hub.commit_external_texture_slot(r32f_handle, Ok(50));
        assert_eq!(hub.estimated_tracked_vram_bytes(), 48 + 168 + 44);

        assert!(hub.release_external_texture(rgba8_handle));
        assert!(hub.release_external_texture(hdr_handle));
        assert!(hub.release_external_texture(r32f_handle));
        assert_eq!(hub.estimated_tracked_vram_bytes(), 0);

        let hdr_8k_handle = ExternalTextureHandle(9001);
        hub.external_textures.insert(
            hdr_8k_handle,
            ExternalTextureRecord {
                state: ExternalTextureState::Ready {
                    slot: 51,
                    width: 7680,
                    height: 4320,
                },
                width: 7680,
                height: 4320,
                srgb: false,
                hardware_srgb: false,
                format: ExternalTextureFormat::Rgba16Float,
                mip_levels: 1,
                filter: ExternalTextureFilter::Linear,
                address_mode: TextureAddressMode::ClampToEdge,
                managed_pipeline: true,
                physical_handle: hdr_8k_handle,
                content_key: None,
            },
        );
        assert_eq!(hub.estimated_tracked_vram_bytes(), 265_420_800);

        if let Some(record) = hub.external_textures.get_mut(&hdr_8k_handle) {
            record.mip_levels = 2;
        }
        assert_eq!(hub.estimated_tracked_vram_bytes(), 331_776_000);
    }

    fn solid_png(width: u32, height: u32, rgba_pixel: [u8; 4]) -> Vec<u8> {
        let mut bytes = Vec::new();
        {
            let mut encoder = png::Encoder::new(&mut bytes, width, height);
            encoder.set_color(png::ColorType::Rgba);
            encoder.set_depth(png::BitDepth::Eight);
            let mut writer = encoder.write_header().unwrap();
            let mut pixels = Vec::with_capacity((width * height * 4) as usize);
            for _ in 0..(width * height) {
                pixels.extend_from_slice(&rgba_pixel);
            }
            writer.write_image_data(&pixels).unwrap();
        }
        bytes
    }

    #[test]
    fn shelf_atlas_free_splits_and_reuses_partial_regions() {
        let mut atlas = ShelfAtlas::default();
        let a = atlas.allocate(200, 100).expect("alloc a");
        let b = atlas.allocate(200, 100).expect("alloc b");
        assert_eq!((a.layer, a.x, a.y), (0, 0, 0));
        assert_eq!((b.layer, b.x, b.y), (0, 201, 0));

        atlas.free(a);
        let c = atlas.allocate(80, 100).expect("reuse left of a");
        assert_eq!((c.layer, c.x, c.y), (0, 0, 0));
        let d = atlas.allocate(80, 100).expect("reuse right remainder of a");
        assert_eq!((d.layer, d.x, d.y), (0, 81, 0));
        assert_eq!(atlas.live_allocations(), 3);
    }

    #[test]
    fn png_content_dedup_shares_single_upload_and_reclaims_after_release() {
        let mut hub = AssetHub::new();
        hub.set_png_zero_ref_retain_frames(0);
        let mut text = TextEngine::new();
        let png_bytes = solid_png(16, 16, [10, 20, 30, 255]);

        let id1 = hub.request_png(png_bytes.clone());
        let id2 = hub.request_png(png_bytes.clone());
        for _ in 0..200 {
            let _ = hub.poll(&mut text);
            if hub.residency(id1) != Some(AssetResidency::Loading)
                && hub.residency(id2) != Some(AssetResidency::Loading)
            {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert_eq!(hub.residency(id1), hub.residency(id2));
        assert_eq!(hub.rgba_atlas_live_allocations(), 1);
        assert_eq!(hub.take_uploads().len(), 1);

        let id3 = hub.request_png(png_bytes);
        assert_eq!(hub.residency(id3), hub.residency(id1));
        assert_eq!(hub.rgba_atlas_live_allocations(), 1);
        assert!(hub.take_uploads().is_empty());

        assert!(hub.release_asset(id1));
        assert_eq!(hub.rgba_atlas_live_allocations(), 1);
        assert!(hub.release_asset(id2));
        assert_eq!(hub.rgba_atlas_live_allocations(), 1);
        assert!(hub.release_asset(id3));
        assert_eq!(hub.rgba_atlas_live_allocations(), 0);
        assert_eq!(hub.rgba_atlas_pages(), 0);
    }

    #[test]
    fn external_texture_dedup_shares_slot_and_triggers_cow_on_update() {
        let mut hub = AssetHub::new();
        let red = [255u8, 0, 0, 255].repeat(4);
        let blue = [0u8, 0, 255, 255].repeat(4);

        let h1 = hub.upload_external_rgba8_dedup(2, 2, true, red.clone());
        let h2 = hub.upload_external_rgba8_dedup(2, 2, true, red.clone());
        assert_ne!(h1, h2);
        assert_eq!(hub.active_physical_external_texture_count(), 1);
        assert_eq!(hub.external_texture_ref_count(h1), 2);
        assert_eq!(hub.external_texture_ref_count(h2), 2);

        let ops = hub.take_external_texture_ops();
        assert_eq!(ops.len(), 1);
        let phys1 = match &ops[0] {
            ExternalTextureOp::Upload { handle, rgba, .. } => {
                assert_eq!(rgba, &red);
                *handle
            }
            other => panic!("expected single Upload op, got {other:?}"),
        };

        hub.commit_external_texture_slot(phys1, Ok(48));
        assert_eq!(hub.external_texture_slot(h1), Some((48, 2, 2)));
        assert_eq!(hub.external_texture_slot(h2), Some((48, 2, 2)));
        assert_eq!(hub.estimated_tracked_vram_bytes(), 16);

        let h_linear = hub.upload_external_rgba8_dedup(2, 2, false, red.clone());
        assert_eq!(hub.active_physical_external_texture_count(), 2);
        let ops_lin = hub.take_external_texture_ops();
        assert_eq!(ops_lin.len(), 1);
        assert!(hub.release_external_texture(h_linear));
        let rel_lin = hub.take_external_texture_ops();
        assert_eq!(rel_lin.len(), 1);
        assert!(matches!(rel_lin[0], ExternalTextureOp::Release { handle } if handle == h_linear));
        assert_eq!(hub.active_physical_external_texture_count(), 1);

        assert!(hub.update_external_rgba8(h1, 2, 2, blue.clone()));
        assert_eq!(hub.active_physical_external_texture_count(), 2);
        assert_eq!(hub.external_texture_ref_count(h1), 1);
        assert_eq!(hub.external_texture_ref_count(h2), 1);
        assert_eq!(hub.external_texture_slot(h2), Some((48, 2, 2)));
        assert_eq!(
            hub.external_texture_state(h1),
            Some(ExternalTextureState::Pending)
        );

        let cow_ops = hub.take_external_texture_ops();
        assert_eq!(cow_ops.len(), 1);
        let phys2 = match &cow_ops[0] {
            ExternalTextureOp::Upload { handle, rgba, .. } => {
                assert_ne!(*handle, phys1);
                assert_eq!(rgba, &blue);
                *handle
            }
            other => panic!("COW must emit Upload for new physical handle, got {other:?}"),
        };
        hub.commit_external_texture_slot(phys2, Ok(49));
        assert_eq!(hub.external_texture_slot(h1), Some((49, 2, 2)));
        assert_eq!(hub.external_texture_slot(h2), Some((48, 2, 2)));
        assert_eq!(hub.estimated_tracked_vram_bytes(), 32);

        assert!(hub.release_external_texture(h1));
        assert!(hub.release_external_texture(h2));
        assert_eq!(hub.active_physical_external_texture_count(), 0);
        assert_eq!(hub.estimated_tracked_vram_bytes(), 0);
        let rel_ops = hub.take_external_texture_ops();
        assert_eq!(
            rel_ops,
            vec![
                ExternalTextureOp::Release { handle: phys2 },
                ExternalTextureOp::Release { handle: phys1 },
            ]
        );
    }

    #[test]
    fn managed_external_texture_dedup_and_mips_cow_isolation() {
        let mut hub = AssetHub::new();
        let desc =
            ManagedExternalTextureDesc::new_with_format(2, 2, ExternalTextureFormat::Rgba16Float)
                .with_mip_levels(2);
        let mip0_a = vec![1u8; 2 * 2 * 8];
        let mip1_a = vec![2u8; 8];
        let mip0_b = vec![9u8; 2 * 2 * 8];
        let mip1_b = vec![8u8; 8];

        let h1 = hub.upload_external_texture_mips_dedup(desc, &[&mip0_a, &mip1_a]);
        let h2 = hub.upload_external_texture_mips_dedup(desc, &[&mip0_a, &mip1_a]);
        assert_eq!(hub.active_physical_external_texture_count(), 1);
        let ops = hub.take_managed_external_texture_ops();
        assert_eq!(ops.len(), 1);
        let phys1 = match &ops[0] {
            ManagedExternalTextureOp::Upload { handle, .. } => *handle,
            other => panic!("expected managed Upload, got {other:?}"),
        };
        hub.commit_external_texture_slot(phys1, Ok(60));
        assert_eq!(hub.external_texture_slot(h1), Some((60, 2, 2)));
        assert_eq!(hub.external_texture_slot(h2), Some((60, 2, 2)));

        assert!(hub.update_external_texture_mips(h2, desc, &[&mip0_b, &mip1_b]));
        let cow_ops = hub.take_managed_external_texture_ops();
        assert_eq!(cow_ops.len(), 1);
        let phys2 = match &cow_ops[0] {
            ManagedExternalTextureOp::Upload { handle, .. } => {
                assert_ne!(*handle, phys1);
                *handle
            }
            other => panic!("expected COW managed Upload, got {other:?}"),
        };
        hub.commit_external_texture_slot(phys2, Ok(61));
        assert_eq!(hub.external_texture_slot(h1), Some((60, 2, 2)));
        assert_eq!(hub.external_texture_slot(h2), Some((61, 2, 2)));

        assert!(hub.release_external_texture(h1));
        assert!(hub.release_external_texture(h2));
        assert_eq!(hub.active_physical_external_texture_count(), 0);
    }
}
