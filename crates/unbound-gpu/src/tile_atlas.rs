use std::collections::HashMap;
use std::hash::Hash;

use ash::vk;

use crate::data::ExternalTextureFilter;
use crate::deferred_destroy::DeferredDestroyQueue;
use crate::device::{Buffer, Gpu, GpuError, MemoryKind};
use crate::frame::align_up;
use crate::inspector::{
    ExternalHeapCache, ExternalImageDesc, ExternalMemoryImporter, HeapLeaseId, SampledFormatSupport,
};
use crate::pipeline::{ExternalTextureSlots, Pipelines};
use crate::shader;
use crate::staging_policy::{AdaptiveStagingTracker, StagingDecision, StagingShrinkPolicy};

pub const DEFAULT_TILE_PX: u32 = 512;

pub const DEFAULT_TILE_HALO_PX: u32 = 4;

pub const DEFAULT_CELL_PX: u32 = DEFAULT_TILE_PX + DEFAULT_TILE_HALO_PX * 2;

pub const THUMBNAIL128_TILE_PX: u32 = 128;

pub const THUMBNAIL128_HALO_PX: u32 = 0;

pub const THUMBNAIL128_CELL_PX: u32 = THUMBNAIL128_TILE_PX + THUMBNAIL128_HALO_PX * 2;

pub const THUMBNAIL128_GRID_DIM: u32 = 16;

pub const MIN_LANCZOS3_HALO_PX: u32 = 3;

pub const RGBA8_BYTES_PER_PIXEL: usize = 4;

pub const DEFAULT_COLD_PAGE_RETAIN_FRAMES: u64 = 60;

pub const MAX_TILE_GRID_DIM: u32 = 16;

pub const MAX_TILE_PAGE_DIM: u32 = 16384;

const DEFAULT_STAGING_MIN_RESIDENT_BYTES: u64 = 2 << 20;

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum TileAtlasPagePreset {
    #[default]
    Standard2080,
    Large4160,
    Thumbnail128,
}

impl TileAtlasPagePreset {
    #[inline]
    #[must_use]
    pub const fn grid_dim(self) -> u32 {
        match self {
            Self::Standard2080 => 4,
            Self::Large4160 => 8,
            Self::Thumbnail128 => THUMBNAIL128_GRID_DIM,
        }
    }

    #[inline]
    #[must_use]
    pub const fn tile_px(self) -> u32 {
        match self {
            Self::Standard2080 | Self::Large4160 => DEFAULT_TILE_PX,
            Self::Thumbnail128 => THUMBNAIL128_TILE_PX,
        }
    }

    #[inline]
    #[must_use]
    pub const fn halo_px(self) -> u32 {
        match self {
            Self::Standard2080 | Self::Large4160 => DEFAULT_TILE_HALO_PX,
            Self::Thumbnail128 => THUMBNAIL128_HALO_PX,
        }
    }

    #[inline]
    #[must_use]
    pub const fn uses_halo_uv(self) -> bool {
        self.halo_px() > 0
    }

    #[inline]
    #[must_use]
    pub const fn cell_px(self) -> u32 {
        self.tile_px() + self.halo_px() * 2
    }

    #[inline]
    #[must_use]
    pub const fn cells_per_page(self) -> u32 {
        let d = self.grid_dim();
        d * d
    }

    #[inline]
    #[must_use]
    pub const fn page_size_for_cell(self, cell_px: u32) -> u32 {
        self.grid_dim().saturating_mul(cell_px)
    }

    #[inline]
    #[must_use]
    pub const fn to_layout(self) -> TileAtlasLayout {
        TileAtlasLayout {
            tile_px: self.tile_px(),
            halo_px: self.halo_px(),
            grid_dim: self.grid_dim(),
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct TileAtlasLayout {
    pub tile_px: u32,
    pub halo_px: u32,
    pub grid_dim: u32,
}

impl Default for TileAtlasLayout {
    fn default() -> Self {
        TileAtlasPagePreset::Standard2080.to_layout()
    }
}

impl TileAtlasLayout {
    #[inline]
    #[must_use]
    pub const fn from_preset(preset: TileAtlasPagePreset) -> Self {
        preset.to_layout()
    }

    pub fn from_preset_with_tile(
        preset: TileAtlasPagePreset,
        tile_px: u32,
        halo_px: u32,
    ) -> Result<Self, GpuError> {
        Self::custom(tile_px, halo_px, preset.grid_dim())
    }

    pub fn custom(tile_px: u32, halo_px: u32, grid_dim: u32) -> Result<Self, GpuError> {
        if tile_px == 0 {
            return Err(GpuError::InvalidArgument(
                "tile_px must be greater than 0".into(),
            ));
        }
        if grid_dim == 0 || grid_dim > MAX_TILE_GRID_DIM {
            return Err(GpuError::InvalidArgument(format!(
                "grid_dim must be in 1..={MAX_TILE_GRID_DIM}, got {grid_dim}"
            )));
        }
        let halo_total = halo_px.checked_mul(2).ok_or_else(|| {
            GpuError::InvalidArgument(format!("halo_px * 2 overflows u32: {halo_px}"))
        })?;
        let cell_px = tile_px.checked_add(halo_total).ok_or_else(|| {
            GpuError::InvalidArgument(format!("cell_px overflows u32: {tile_px} + 2 * {halo_px}"))
        })?;
        let page_px = cell_px.checked_mul(grid_dim).ok_or_else(|| {
            GpuError::InvalidArgument(format!("page_px overflows u32: {cell_px} * {grid_dim}"))
        })?;
        if page_px > MAX_TILE_PAGE_DIM {
            return Err(GpuError::InvalidArgument(format!(
                "tile atlas page dimension {page_px} exceeds limit {MAX_TILE_PAGE_DIM}"
            )));
        }
        Ok(Self {
            tile_px,
            halo_px,
            grid_dim,
        })
    }

    #[inline]
    #[must_use]
    pub const fn cell_px(self) -> u32 {
        self.tile_px + self.halo_px * 2
    }

    #[inline]
    #[must_use]
    pub const fn page_px(self) -> u32 {
        self.cell_px() * self.grid_dim
    }

    #[inline]
    #[must_use]
    pub const fn cells_per_page(self) -> u32 {
        self.grid_dim * self.grid_dim
    }

    #[inline]
    #[must_use]
    pub const fn cell_byte_len(self) -> usize {
        let cell = self.cell_px() as usize;
        cell * cell * RGBA8_BYTES_PER_PIXEL
    }

    #[inline]
    #[must_use]
    pub const fn uses_halo_uv(self) -> bool {
        self.halo_px > 0
    }

    pub fn validate_sampling_filter(
        self,
        halo_uv: bool,
        filter: ExternalTextureFilter,
    ) -> Result<(), GpuError> {
        validate_tile_sampling_filter(self.halo_px, halo_uv, filter)
    }

    #[inline]
    #[must_use]
    pub const fn page_vram_bytes(self) -> u64 {
        let page = self.page_px() as u64;
        page * page * (RGBA8_BYTES_PER_PIXEL as u64)
    }

    #[inline]
    #[must_use]
    pub const fn cell_origin(self, cell_index: u32) -> Option<(u32, u32)> {
        if cell_index >= self.cells_per_page() {
            return None;
        }
        let col = cell_index % self.grid_dim;
        let row = cell_index / self.grid_dim;
        let cell = self.cell_px();
        Some((col * cell, row * cell))
    }

    #[inline]
    #[must_use]
    pub fn cell_uv_bounds(self, cell_index: u32) -> Option<[f32; 4]> {
        self.cell_uv_bounds_subrect(cell_index, self.tile_px, self.tile_px)
    }

    #[inline]
    #[must_use]
    pub fn cell_uv_bounds_subrect(
        self,
        cell_index: u32,
        content_w: u32,
        content_h: u32,
    ) -> Option<[f32; 4]> {
        if content_w > self.tile_px || content_h > self.tile_px {
            return None;
        }
        let (ox, oy) = self.cell_origin(cell_index)?;
        let page_f = self.page_px() as f32;
        if page_f <= 0.0 {
            return None;
        }
        let u0 = (ox + self.halo_px) as f32 / page_f;
        let v0 = (oy + self.halo_px) as f32 / page_f;
        let u1 = (ox + self.halo_px + content_w) as f32 / page_f;
        let v1 = (oy + self.halo_px + content_h) as f32 / page_f;
        Some([u0, v0, u1, v1])
    }
}

#[inline]
#[must_use]
pub fn compute_tile_cell_uv(layout: TileAtlasLayout, cell_index: u32) -> Option<[f32; 4]> {
    layout.cell_uv_bounds(cell_index)
}

pub fn validate_tile_sampling_filter(
    halo_px: u32,
    halo_uv: bool,
    filter: ExternalTextureFilter,
) -> Result<(), GpuError> {
    if halo_uv
        && matches!(filter, ExternalTextureFilter::Lanczos3)
        && halo_px < MIN_LANCZOS3_HALO_PX
    {
        return Err(GpuError::InvalidArgument(format!(
            "tile atlas sampling with halo_uv=true and ExternalTextureFilter::Lanczos3 requires halo_px >= {MIN_LANCZOS3_HALO_PX}, got {halo_px}"
        )));
    }
    Ok(())
}

#[inline]
#[must_use]
pub fn tile_atlas_page_image_usage(
    srgb: bool,
    enable_storage: bool,
) -> (vk::ImageUsageFlags, vk::ImageCreateFlags) {
    let mut usage = vk::ImageUsageFlags::SAMPLED | vk::ImageUsageFlags::TRANSFER_DST;
    let mut flags = vk::ImageCreateFlags::empty();
    if enable_storage {
        usage |= vk::ImageUsageFlags::STORAGE;
        if srgb {
            flags |= vk::ImageCreateFlags::MUTABLE_FORMAT | vk::ImageCreateFlags::EXTENDED_USAGE;
        }
    }
    (usage, flags)
}

pub fn validate_tile_rgba8_bytes(
    layout: TileAtlasLayout,
    rgba_bytes: &[u8],
) -> Result<(), GpuError> {
    let expected = layout.cell_byte_len();
    if rgba_bytes.len() != expected {
        return Err(GpuError::InvalidArgument(format!(
            "tile cell {}x{} RGBA8 expects {} bytes, got {}",
            layout.cell_px(),
            layout.cell_px(),
            expected,
            rgba_bytes.len()
        )));
    }
    Ok(())
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct TileCellLocation {
    pub page_id: u32,
    pub cell_index: u32,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct TileAtlasConfig {
    pub layout: TileAtlasLayout,
    pub max_pages: usize,
    pub cold_page_retain_frames: u64,
    pub srgb: bool,
}

impl Default for TileAtlasConfig {
    fn default() -> Self {
        Self {
            layout: TileAtlasPagePreset::Standard2080.to_layout(),
            max_pages: 16,
            cold_page_retain_frames: DEFAULT_COLD_PAGE_RETAIN_FRAMES,
            srgb: false,
        }
    }
}

impl TileAtlasConfig {
    #[must_use]
    pub const fn from_preset(preset: TileAtlasPagePreset, max_pages: usize) -> Self {
        Self {
            layout: preset.to_layout(),
            max_pages,
            cold_page_retain_frames: DEFAULT_COLD_PAGE_RETAIN_FRAMES,
            srgb: false,
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct TileAllocOutcome<K = u64> {
    pub location: TileCellLocation,
    pub created_page: bool,
    pub evicted: Option<K>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TilePageTrimOutcome<K = u64> {
    pub evicted_pages: Vec<u32>,
    pub evicted_keys: Vec<K>,
}

#[derive(Clone, Debug)]
struct TilePageState<K> {
    occupied: [u64; 4],
    owners: Vec<Option<K>>,
    occupied_count: u32,
    empty_since_frame: Option<u64>,
}

impl<K> TilePageState<K> {
    fn new(cells_per_page: u32) -> Self {
        let mut owners = Vec::with_capacity(cells_per_page as usize);
        owners.resize_with(cells_per_page as usize, || None);
        Self {
            occupied: [0; 4],
            owners,
            occupied_count: 0,
            empty_since_frame: None,
        }
    }

    fn allocate_first_free(&mut self, cells_per_page: u32, key: K) -> Option<u32> {
        if self.occupied_count >= cells_per_page {
            return None;
        }
        for (word_idx, word) in self.occupied.iter_mut().enumerate() {
            if *word != u64::MAX {
                let bit = (!*word).trailing_zeros();
                let cell_index = (word_idx as u32) * 64 + bit;
                if cell_index >= cells_per_page {
                    return None;
                }
                *word |= 1u64 << bit;
                self.owners[cell_index as usize] = Some(key);
                self.occupied_count += 1;
                self.empty_since_frame = None;
                return Some(cell_index);
            }
        }
        None
    }

    fn release_cell(&mut self, cell_index: u32, current_frame: u64) -> Option<K> {
        let idx = cell_index as usize;
        if idx >= self.owners.len() {
            return None;
        }
        let word_idx = (cell_index / 64) as usize;
        let bit = cell_index % 64;
        let mask = 1u64 << bit;
        if self.occupied[word_idx] & mask == 0 {
            return None;
        }
        self.occupied[word_idx] &= !mask;
        self.occupied_count = self.occupied_count.saturating_sub(1);
        if self.occupied_count == 0 {
            self.empty_since_frame = Some(current_frame);
        }
        self.owners[idx].take()
    }

    fn replace_cell(&mut self, cell_index: u32, new_key: K) -> Option<K> {
        let idx = cell_index as usize;
        if idx >= self.owners.len() {
            return None;
        }
        self.empty_since_frame = None;
        self.owners[idx].replace(new_key)
    }

    fn is_empty(&self) -> bool {
        self.occupied_count == 0
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
struct TileResidentEntry {
    location: TileCellLocation,
    last_used_frame: u64,
    lru_seq: u64,
}

#[derive(Debug)]
pub struct TileAtlasAllocator<K = u64>
where
    K: Copy + Eq + Hash,
{
    layout: TileAtlasLayout,
    max_pages: usize,
    cold_page_retain_frames: u64,
    next_page_id: u32,
    pages: HashMap<u32, TilePageState<K>>,
    resident: HashMap<K, TileResidentEntry>,
    lru_clock: u64,
    current_frame: u64,
}

impl<K> TileAtlasAllocator<K>
where
    K: Copy + Eq + Hash,
{
    #[must_use]
    pub fn new(layout: TileAtlasLayout, max_pages: usize, cold_page_retain_frames: u64) -> Self {
        Self {
            layout,
            max_pages: max_pages.max(1),
            cold_page_retain_frames,
            next_page_id: 0,
            pages: HashMap::new(),
            resident: HashMap::new(),
            lru_clock: 0,
            current_frame: 0,
        }
    }

    #[inline]
    #[must_use]
    pub const fn layout(&self) -> TileAtlasLayout {
        self.layout
    }

    #[inline]
    #[must_use]
    pub const fn max_pages(&self) -> usize {
        self.max_pages
    }

    pub fn set_max_pages(&mut self, max_pages: usize) {
        let _ = self.set_max_pages_and_evict(max_pages);
    }

    pub fn set_max_pages_and_evict(&mut self, max_pages: usize) -> TilePageTrimOutcome<K> {
        self.max_pages = max_pages.max(1);
        let mut outcome = TilePageTrimOutcome {
            evicted_pages: Vec::new(),
            evicted_keys: Vec::new(),
        };

        while self.pages.len() > self.max_pages {
            let empty_victim = self
                .pages
                .iter()
                .filter(|(_, page)| page.is_empty())
                .map(|(&page_id, _)| page_id)
                .min();

            let victim_page_id = if let Some(page_id) = empty_victim {
                page_id
            } else {
                let mut coldest: Option<(u64, u64, u32)> = None;
                for (&page_id, page) in &self.pages {
                    let mut max_frame = 0u64;
                    let mut max_seq = 0u64;
                    for owner in page.owners.iter().flatten() {
                        if let Some(entry) = self.resident.get(owner)
                            && (entry.last_used_frame, entry.lru_seq) > (max_frame, max_seq)
                        {
                            max_frame = entry.last_used_frame;
                            max_seq = entry.lru_seq;
                        }
                    }
                    let rank = (max_frame, max_seq, page_id);
                    if coldest.is_none_or(|best| rank < best) {
                        coldest = Some(rank);
                    }
                }
                let Some((_, _, page_id)) = coldest else {
                    break;
                };
                page_id
            };

            let evicted_keys = self.remove_page(victim_page_id);
            outcome.evicted_pages.push(victim_page_id);
            outcome.evicted_keys.extend(evicted_keys);
        }

        outcome
    }

    #[inline]
    #[must_use]
    pub const fn cold_page_retain_frames(&self) -> u64 {
        self.cold_page_retain_frames
    }

    pub fn set_cold_page_retain_frames(&mut self, frames: u64) {
        self.cold_page_retain_frames = frames;
    }

    #[inline]
    #[must_use]
    pub const fn current_frame(&self) -> u64 {
        self.current_frame
    }

    pub fn advance_frame(&mut self) -> u64 {
        self.current_frame = self.current_frame.saturating_add(1);
        self.current_frame
    }

    fn next_lru_seq(&mut self) -> u64 {
        self.lru_clock = self.lru_clock.saturating_add(1);
        self.lru_clock
    }

    pub fn touch(&mut self, key: &K) -> Option<TileCellLocation> {
        let seq = self.next_lru_seq();
        let entry = self.resident.get_mut(key)?;
        entry.last_used_frame = self.current_frame;
        entry.lru_seq = seq;
        Some(entry.location)
    }

    #[must_use]
    pub fn locate(&self, key: &K) -> Option<TileCellLocation> {
        self.resident.get(key).map(|entry| entry.location)
    }

    #[must_use]
    pub fn uv_bounds(&self, key: &K) -> Option<[f32; 4]> {
        let loc = self.locate(key)?;
        self.layout.cell_uv_bounds(loc.cell_index)
    }

    pub fn allocate_or_evict(&mut self, key: K) -> Result<TileAllocOutcome<K>, GpuError> {
        self.allocate_or_evict_matching_page(key, |_| true)
    }

    pub fn allocate_or_evict_matching_page<F>(
        &mut self,
        key: K,
        mut page_allowed: F,
    ) -> Result<TileAllocOutcome<K>, GpuError>
    where
        F: FnMut(u32) -> bool,
    {
        if let Some(entry) = self.resident.get(&key) {
            if !page_allowed(entry.location.page_id) {
                return Err(GpuError::InvalidArgument(format!(
                    "tile atlas page {} does not satisfy allocation filter",
                    entry.location.page_id
                )));
            }
            let location = entry.location;
            let seq = self.next_lru_seq();
            if let Some(entry_mut) = self.resident.get_mut(&key) {
                entry_mut.last_used_frame = self.current_frame;
                entry_mut.lru_seq = seq;
            }
            return Ok(TileAllocOutcome {
                location,
                created_page: false,
                evicted: None,
            });
        }

        let seq = self.next_lru_seq();
        let cells_per_page = self.layout.cells_per_page();

        let mut partial_page: Option<u32> = None;
        let mut empty_page: Option<u32> = None;
        for (&page_id, page) in &self.pages {
            if page.occupied_count < cells_per_page && page_allowed(page_id) {
                if page.occupied_count > 0 {
                    if partial_page.is_none_or(|best| page_id < best) {
                        partial_page = Some(page_id);
                    }
                } else if empty_page.is_none_or(|best| page_id < best) {
                    empty_page = Some(page_id);
                }
            }
        }

        if let Some(page_id) = partial_page.or(empty_page) {
            let page = self
                .pages
                .get_mut(&page_id)
                .ok_or_else(|| GpuError::Allocation("selected tile atlas page missing".into()))?;
            let cell_index = page
                .allocate_first_free(cells_per_page, key)
                .ok_or_else(|| GpuError::Allocation("tile atlas page bitmap full".into()))?;
            let location = TileCellLocation {
                page_id,
                cell_index,
            };
            self.resident.insert(
                key,
                TileResidentEntry {
                    location,
                    last_used_frame: self.current_frame,
                    lru_seq: seq,
                },
            );
            return Ok(TileAllocOutcome {
                location,
                created_page: false,
                evicted: None,
            });
        }

        if self.pages.len() < self.max_pages {
            let page_id = self.allocate_page_id()?;
            let mut page = TilePageState::new(cells_per_page);
            let cell_index = page
                .allocate_first_free(cells_per_page, key)
                .ok_or_else(|| {
                    GpuError::Allocation("fresh tile atlas page allocation failed".into())
                })?;
            self.pages.insert(page_id, page);
            let location = TileCellLocation {
                page_id,
                cell_index,
            };
            self.resident.insert(
                key,
                TileResidentEntry {
                    location,
                    last_used_frame: self.current_frame,
                    lru_seq: seq,
                },
            );
            return Ok(TileAllocOutcome {
                location,
                created_page: true,
                evicted: None,
            });
        }

        if self.resident.is_empty() {
            return Err(GpuError::Allocation(
                "tile atlas full with no evictable resident entry".into(),
            ));
        }
        let victim_key = self
            .resident
            .iter()
            .filter(|(_, entry)| page_allowed(entry.location.page_id))
            .min_by_key(|(_, entry)| (entry.last_used_frame, entry.lru_seq))
            .map(|(&k, _)| k)
            .ok_or_else(|| {
                GpuError::InvalidArgument(
                    "no eligible tile atlas page available for allocation".into(),
                )
            })?;
        let victim_entry = self
            .resident
            .remove(&victim_key)
            .ok_or_else(|| GpuError::Allocation("tile atlas victim disappeared".into()))?;
        let location = victim_entry.location;
        let page = self
            .pages
            .get_mut(&location.page_id)
            .ok_or_else(|| GpuError::Allocation("tile atlas victim page missing".into()))?;
        page.replace_cell(location.cell_index, key);
        self.resident.insert(
            key,
            TileResidentEntry {
                location,
                last_used_frame: self.current_frame,
                lru_seq: seq,
            },
        );
        Ok(TileAllocOutcome {
            location,
            created_page: false,
            evicted: Some(victim_key),
        })
    }

    fn allocate_page_id(&mut self) -> Result<u32, GpuError> {
        for _ in 0..=u32::MAX {
            let candidate = self.next_page_id;
            self.next_page_id = self.next_page_id.wrapping_add(1);
            if !self.pages.contains_key(&candidate) {
                return Ok(candidate);
            }
        }
        Err(GpuError::Allocation(
            "exhausted all tile atlas page IDs".into(),
        ))
    }

    pub fn release(&mut self, key: &K) -> Option<TileCellLocation> {
        let entry = self.resident.remove(key)?;
        if let Some(page) = self.pages.get_mut(&entry.location.page_id) {
            let _ = page.release_cell(entry.location.cell_index, self.current_frame);
        }
        Some(entry.location)
    }

    pub fn remove_page(&mut self, page_id: u32) -> Vec<K> {
        let Some(page) = self.pages.remove(&page_id) else {
            return Vec::new();
        };
        let mut removed = Vec::new();
        for owner in page.owners.into_iter().flatten() {
            if self.resident.remove(&owner).is_some() {
                removed.push(owner);
            }
        }
        removed
    }

    pub fn reclaim_cold_pages(&mut self) -> Vec<u32> {
        let mut reclaimed: Vec<u32> = self
            .pages
            .iter()
            .filter_map(|(&page_id, page)| {
                if !page.is_empty() {
                    return None;
                }
                let empty_since = page.empty_since_frame.unwrap_or(self.current_frame);
                if self.current_frame.saturating_sub(empty_since) >= self.cold_page_retain_frames {
                    Some(page_id)
                } else {
                    None
                }
            })
            .collect();
        reclaimed.sort_unstable();
        for &page_id in &reclaimed {
            self.pages.remove(&page_id);
        }
        reclaimed
    }

    pub fn reclaim_all_empty_pages(&mut self) -> Vec<u32> {
        let mut reclaimed: Vec<u32> = self
            .pages
            .iter()
            .filter_map(|(&page_id, page)| page.is_empty().then_some(page_id))
            .collect();
        reclaimed.sort_unstable();
        for &page_id in &reclaimed {
            self.pages.remove(&page_id);
        }
        reclaimed
    }

    #[inline]
    #[must_use]
    pub fn page_count(&self) -> usize {
        self.pages.len()
    }

    #[inline]
    #[must_use]
    pub fn resident_count(&self) -> usize {
        self.resident.len()
    }

    #[inline]
    #[must_use]
    pub fn vram_bytes(&self) -> u64 {
        (self.pages.len() as u64).saturating_mul(self.layout.page_vram_bytes())
    }

    #[must_use]
    pub fn page_occupied_count(&self, page_id: u32) -> Option<u32> {
        self.pages.get(&page_id).map(|p| p.occupied_count)
    }

    #[must_use]
    pub fn page_ids(&self) -> Vec<u32> {
        let mut ids: Vec<u32> = self.pages.keys().copied().collect();
        ids.sort_unstable();
        ids
    }

    pub fn clear(&mut self) {
        self.pages.clear();
        self.resident.clear();
    }
}

#[derive(Debug)]
struct TileAtlasImage {
    image: vk::Image,
    memory: vk::DeviceMemory,
    view: vk::ImageView,
    storage_view: Option<vk::ImageView>,
    storage_view_owned: bool,
    storage_enabled: bool,
    width: u32,
    height: u32,
    format: vk::Format,
    layout: TileAtlasLayout,
    bindless_slot: u32,
    image_layout: vk::ImageLayout,
    allocation_bytes: u64,
}

impl TileAtlasImage {
    fn create(
        gpu: &Gpu,
        layout: TileAtlasLayout,
        format: vk::Format,
        bindless_slot: u32,
        enable_storage: bool,
    ) -> Result<Self, GpuError> {
        let width = layout.page_px();
        let height = width;
        let is_srgb = format == vk::Format::R8G8B8A8_SRGB;
        let (usage, create_flags) = tile_atlas_page_image_usage(is_srgb, enable_storage);
        // SAFETY: 顺序创建图像、设备本地显存与图像视图；任一步骤失败均完整回滚。
        unsafe {
            let device = &gpu.device;
            let image = device
                .create_image(
                    &vk::ImageCreateInfo::default()
                        .flags(create_flags)
                        .image_type(vk::ImageType::TYPE_2D)
                        .format(format)
                        .extent(vk::Extent3D {
                            width,
                            height,
                            depth: 1,
                        })
                        .mip_levels(1)
                        .array_layers(1)
                        .samples(vk::SampleCountFlags::TYPE_1)
                        .tiling(vk::ImageTiling::OPTIMAL)
                        .usage(usage)
                        .initial_layout(vk::ImageLayout::UNDEFINED),
                    None,
                )
                .map_err(GpuError::from)?;
            let requirements = device.get_image_memory_requirements(image);
            let type_index = match gpu
                .memory_type_index_for_bits(requirements.memory_type_bits, MemoryKind::DeviceLocal)
            {
                Some(index) => index,
                None => {
                    device.destroy_image(image, None);
                    return Err(GpuError::Allocation(
                        "no device-local memory for RGBA8 tile atlas page".into(),
                    ));
                }
            };
            let memory = match device.allocate_memory(
                &vk::MemoryAllocateInfo::default()
                    .allocation_size(requirements.size)
                    .memory_type_index(type_index),
                None,
            ) {
                Ok(mem) => mem,
                Err(err) => {
                    device.destroy_image(image, None);
                    return Err(GpuError::from(err));
                }
            };
            if let Err(err) = device.bind_image_memory(image, memory, 0) {
                device.destroy_image(image, None);
                device.free_memory(memory, None);
                return Err(GpuError::from(err));
            }
            let mut sampled_usage = vk::ImageViewUsageCreateInfo::default()
                .usage(vk::ImageUsageFlags::SAMPLED | vk::ImageUsageFlags::TRANSFER_DST);
            let mut view_info = vk::ImageViewCreateInfo::default()
                .image(image)
                .view_type(vk::ImageViewType::TYPE_2D)
                .format(format)
                .subresource_range(
                    vk::ImageSubresourceRange::default()
                        .aspect_mask(vk::ImageAspectFlags::COLOR)
                        .level_count(1)
                        .layer_count(1),
                );
            if enable_storage && is_srgb {
                view_info = view_info.push_next(&mut sampled_usage);
            }
            let view = match device.create_image_view(&view_info, None) {
                Ok(view) => view,
                Err(err) => {
                    device.destroy_image(image, None);
                    device.free_memory(memory, None);
                    return Err(GpuError::from(err));
                }
            };
            let (storage_view, storage_view_owned) = if !enable_storage {
                (None, false)
            } else if is_srgb {
                let mut storage_usage =
                    vk::ImageViewUsageCreateInfo::default().usage(vk::ImageUsageFlags::STORAGE);
                let storage_info = vk::ImageViewCreateInfo::default()
                    .image(image)
                    .view_type(vk::ImageViewType::TYPE_2D)
                    .format(vk::Format::R8G8B8A8_UNORM)
                    .subresource_range(
                        vk::ImageSubresourceRange::default()
                            .aspect_mask(vk::ImageAspectFlags::COLOR)
                            .level_count(1)
                            .layer_count(1),
                    )
                    .push_next(&mut storage_usage);
                match device.create_image_view(&storage_info, None) {
                    Ok(sv) => (Some(sv), true),
                    Err(err) => {
                        device.destroy_image_view(view, None);
                        device.destroy_image(image, None);
                        device.free_memory(memory, None);
                        return Err(GpuError::from(err));
                    }
                }
            } else {
                (Some(view), false)
            };
            Ok(Self {
                image,
                memory,
                view,
                storage_view,
                storage_view_owned,
                storage_enabled: enable_storage,
                width,
                height,
                format,
                layout,
                bindless_slot,
                image_layout: vk::ImageLayout::UNDEFINED,
                allocation_bytes: requirements.size,
            })
        }
    }

    unsafe fn destroy(self, gpu: &Gpu) {
        // SAFETY: 由调用方保证无在飞引用。
        unsafe {
            if self.storage_view_owned
                && let Some(storage_view) = self.storage_view
            {
                gpu.device.destroy_image_view(storage_view, None);
            }
            gpu.device.destroy_image_view(self.view, None);
            gpu.device.destroy_image(self.image, None);
            gpu.device.free_memory(self.memory, None);
        }
    }
}

#[derive(Debug)]
enum PendingTileUploadData {
    ClearPageZero,
    Bytes(Vec<u8>),
}

impl PendingTileUploadData {
    fn byte_len(&self) -> usize {
        match self {
            Self::ClearPageZero => 0,
            Self::Bytes(bytes) => bytes.len(),
        }
    }

    fn is_clear(&self) -> bool {
        matches!(self, Self::ClearPageZero)
    }
}

#[derive(Debug)]
struct PendingTileUpload {
    page_id: u32,
    x: u32,
    y: u32,
    width: u32,
    height: u32,
    data: PendingTileUploadData,
}

#[derive(Debug)]
struct TileStagingSlot {
    buffer: Option<Buffer>,
    tracker: AdaptiveStagingTracker,
    used_this_frame: bool,
}

impl TileStagingSlot {
    fn new() -> Self {
        Self {
            buffer: None,
            tracker: AdaptiveStagingTracker::new(StagingShrinkPolicy::with_min_resident(
                DEFAULT_STAGING_MIN_RESIDENT_BYTES,
            )),
            used_this_frame: false,
        }
    }
}

#[repr(C)]
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
struct TileAtlasBlitPush {
    dst_x: u32,
    dst_y: u32,
    tile_px: u32,
    halo_px: u32,
    flags: u32,
    content_width: u32,
    content_height: u32,
    _pad0: u32,
}

const TILE_BLIT_FLAG_IS_DEPTH: u32 = 1 << 0;
const TILE_BLIT_FLAG_ENCODE_SRGB: u32 = 1 << 1;

#[inline]
const fn clamp_blit_content_size(
    content_width: u32,
    content_height: u32,
    tile_px: u32,
) -> (u32, u32) {
    let max_px = if tile_px == 0 { 1 } else { tile_px };
    let w = if content_width == 0 {
        1
    } else if content_width > max_px {
        max_px
    } else {
        content_width
    };
    let h = if content_height == 0 {
        1
    } else if content_height > max_px {
        max_px
    } else {
        content_height
    };
    (w, h)
}

#[inline]
const fn compute_tile_blit_flags(
    src_is_depth: bool,
    src_is_srgb: bool,
    dst_page_format: vk::Format,
    dst_storage_view_is_srgb: bool,
) -> u32 {
    let mut flags = 0u32;
    if src_is_depth {
        flags |= TILE_BLIT_FLAG_IS_DEPTH;
    }
    let dst_page_is_srgb = dst_page_format.as_raw() == vk::Format::R8G8B8A8_SRGB.as_raw();
    if !dst_storage_view_is_srgb && (src_is_srgb || dst_page_is_srgb) {
        flags |= TILE_BLIT_FLAG_ENCODE_SRGB;
    }
    flags
}

#[derive(Copy, Clone, Debug)]
enum TransientExternalMemory {
    Owned(vk::DeviceMemory),
    CachedHeap(HeapLeaseId),
    Borrowed,
}

#[derive(Debug)]
struct TransientExternalBlitSource {
    image: vk::Image,
    view: vk::ImageView,
    memory: TransientExternalMemory,
    owns_image_and_view: bool,
    external_queue_transfer: bool,
    old_layout: vk::ImageLayout,
    support: SampledFormatSupport,
    mip_levels: u32,
    array_layers: u32,
}

impl TransientExternalBlitSource {
    unsafe fn destroy(self, gpu: &Gpu, heap_cache: &mut ExternalHeapCache) {
        // SAFETY: 调用方保证无在飞引用。
        unsafe {
            if self.owns_image_and_view {
                gpu.device.destroy_image_view(self.view, None);
                gpu.device.destroy_image(self.image, None);
            }
            match self.memory {
                TransientExternalMemory::Owned(mem) => {
                    gpu.device.free_memory(mem, None);
                }
                TransientExternalMemory::CachedHeap(lease_id) => {
                    if let Some(freed_mem) = heap_cache.release_lease(lease_id) {
                        gpu.device.free_memory(freed_mem, None);
                    }
                }
                TransientExternalMemory::Borrowed => {}
            }
        }
    }
}

#[derive(Debug)]
struct PendingExternalBlit {
    page_id: u32,
    dst_x: u32,
    dst_y: u32,
    tile_px: u32,
    halo_px: u32,
    content_width: u32,
    content_height: u32,
    source: TransientExternalBlitSource,
}

#[derive(Debug)]
struct TileAtlasBlitPipeline {
    descriptor_set_layout: vk::DescriptorSetLayout,
    pipeline_layout: vk::PipelineLayout,
    pipeline: vk::Pipeline,
    sampler_linear: vk::Sampler,
    sampler_nearest: vk::Sampler,
    frame_pools: Vec<(vk::DescriptorPool, u32)>,
}

const DEFAULT_BLIT_DESCRIPTOR_POOL_CAPACITY: u32 = 128;

impl TileAtlasBlitPipeline {
    fn create(gpu: &Gpu, frames_in_flight: usize) -> Result<Self, GpuError> {
        let device = &gpu.device;
        let bindings = [
            vk::DescriptorSetLayoutBinding::default()
                .binding(0)
                .descriptor_type(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
                .descriptor_count(1)
                .stage_flags(vk::ShaderStageFlags::COMPUTE),
            vk::DescriptorSetLayoutBinding::default()
                .binding(1)
                .descriptor_type(vk::DescriptorType::STORAGE_IMAGE)
                .descriptor_count(1)
                .stage_flags(vk::ShaderStageFlags::COMPUTE),
        ];
        // SAFETY: 按顺序创建描述符布局、管线布局、计算管线、采样器与帧描述符池，失败时完整回滚。
        unsafe {
            let descriptor_set_layout = device
                .create_descriptor_set_layout(
                    &vk::DescriptorSetLayoutCreateInfo::default().bindings(&bindings),
                    None,
                )
                .map_err(GpuError::from)?;
            let push_ranges = [vk::PushConstantRange::default()
                .stage_flags(vk::ShaderStageFlags::COMPUTE)
                .offset(0)
                .size(core::mem::size_of::<TileAtlasBlitPush>() as u32)];
            let set_layouts = [descriptor_set_layout];
            let pipeline_layout = match device.create_pipeline_layout(
                &vk::PipelineLayoutCreateInfo::default()
                    .set_layouts(&set_layouts)
                    .push_constant_ranges(&push_ranges),
                None,
            ) {
                Ok(pl) => pl,
                Err(err) => {
                    device.destroy_descriptor_set_layout(descriptor_set_layout, None);
                    return Err(GpuError::from(err));
                }
            };
            let words = shader::tile_atlas_blit()
                .words()
                .map_err(|msg| GpuError::InvalidArgument(msg.to_string()))?;
            let module = match device
                .create_shader_module(&vk::ShaderModuleCreateInfo::default().code(&words), None)
            {
                Ok(m) => m,
                Err(err) => {
                    device.destroy_pipeline_layout(pipeline_layout, None);
                    device.destroy_descriptor_set_layout(descriptor_set_layout, None);
                    return Err(GpuError::from(err));
                }
            };
            let entry = c"main";
            let stage_info = vk::PipelineShaderStageCreateInfo::default()
                .stage(vk::ShaderStageFlags::COMPUTE)
                .module(module)
                .name(entry);
            let pipeline_info = [vk::ComputePipelineCreateInfo::default()
                .stage(stage_info)
                .layout(pipeline_layout)];
            let pipeline = match device.create_compute_pipelines(
                vk::PipelineCache::null(),
                &pipeline_info,
                None,
            ) {
                Ok(mut pipes) => pipes.remove(0),
                Err((_, err)) => {
                    device.destroy_shader_module(module, None);
                    device.destroy_pipeline_layout(pipeline_layout, None);
                    device.destroy_descriptor_set_layout(descriptor_set_layout, None);
                    return Err(GpuError::from(err));
                }
            };
            device.destroy_shader_module(module, None);

            let sampler_linear = match device.create_sampler(
                &vk::SamplerCreateInfo::default()
                    .mag_filter(vk::Filter::LINEAR)
                    .min_filter(vk::Filter::LINEAR)
                    .mipmap_mode(vk::SamplerMipmapMode::NEAREST)
                    .address_mode_u(vk::SamplerAddressMode::CLAMP_TO_EDGE)
                    .address_mode_v(vk::SamplerAddressMode::CLAMP_TO_EDGE)
                    .address_mode_w(vk::SamplerAddressMode::CLAMP_TO_EDGE)
                    .max_lod(0.0),
                None,
            ) {
                Ok(s) => s,
                Err(err) => {
                    device.destroy_pipeline(pipeline, None);
                    device.destroy_pipeline_layout(pipeline_layout, None);
                    device.destroy_descriptor_set_layout(descriptor_set_layout, None);
                    return Err(GpuError::from(err));
                }
            };
            let sampler_nearest = match device.create_sampler(
                &vk::SamplerCreateInfo::default()
                    .mag_filter(vk::Filter::NEAREST)
                    .min_filter(vk::Filter::NEAREST)
                    .mipmap_mode(vk::SamplerMipmapMode::NEAREST)
                    .address_mode_u(vk::SamplerAddressMode::CLAMP_TO_EDGE)
                    .address_mode_v(vk::SamplerAddressMode::CLAMP_TO_EDGE)
                    .address_mode_w(vk::SamplerAddressMode::CLAMP_TO_EDGE)
                    .max_lod(0.0),
                None,
            ) {
                Ok(s) => s,
                Err(err) => {
                    device.destroy_sampler(sampler_linear, None);
                    device.destroy_pipeline(pipeline, None);
                    device.destroy_pipeline_layout(pipeline_layout, None);
                    device.destroy_descriptor_set_layout(descriptor_set_layout, None);
                    return Err(GpuError::from(err));
                }
            };

            let slot_count = frames_in_flight.max(1);
            let mut frame_pools = Vec::with_capacity(slot_count);
            for _ in 0..slot_count {
                match Self::create_descriptor_pool(gpu, DEFAULT_BLIT_DESCRIPTOR_POOL_CAPACITY) {
                    Ok(pool) => frame_pools.push((pool, DEFAULT_BLIT_DESCRIPTOR_POOL_CAPACITY)),
                    Err(err) => {
                        for (p, _) in frame_pools {
                            device.destroy_descriptor_pool(p, None);
                        }
                        device.destroy_sampler(sampler_nearest, None);
                        device.destroy_sampler(sampler_linear, None);
                        device.destroy_pipeline(pipeline, None);
                        device.destroy_pipeline_layout(pipeline_layout, None);
                        device.destroy_descriptor_set_layout(descriptor_set_layout, None);
                        return Err(err);
                    }
                }
            }

            Ok(Self {
                descriptor_set_layout,
                pipeline_layout,
                pipeline,
                sampler_linear,
                sampler_nearest,
                frame_pools,
            })
        }
    }

    fn create_descriptor_pool(gpu: &Gpu, max_sets: u32) -> Result<vk::DescriptorPool, GpuError> {
        let cap = max_sets.max(16);
        let pool_sizes = [
            vk::DescriptorPoolSize::default()
                .ty(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
                .descriptor_count(cap),
            vk::DescriptorPoolSize::default()
                .ty(vk::DescriptorType::STORAGE_IMAGE)
                .descriptor_count(cap),
        ];
        // SAFETY: 参数均有效且非零。
        unsafe {
            gpu.device
                .create_descriptor_pool(
                    &vk::DescriptorPoolCreateInfo::default()
                        .max_sets(cap)
                        .pool_sizes(&pool_sizes),
                    None,
                )
                .map_err(GpuError::from)
        }
    }

    fn acquire_reset_pool(
        &mut self,
        gpu: &Gpu,
        frame_slot: usize,
        required_sets: u32,
        current_frame: u64,
        frames_in_flight: u32,
        deferred_pools: &mut DeferredDestroyQueue<vk::DescriptorPool>,
    ) -> Result<vk::DescriptorPool, GpuError> {
        let idx = frame_slot % self.frame_pools.len().max(1);
        let (pool, cap) = self.frame_pools[idx];
        if required_sets > cap {
            let new_cap = required_sets
                .checked_next_power_of_two()
                .unwrap_or(required_sets)
                .max(DEFAULT_BLIT_DESCRIPTOR_POOL_CAPACITY);
            let new_pool = Self::create_descriptor_pool(gpu, new_cap)?;
            let old_pool = core::mem::replace(&mut self.frame_pools[idx], (new_pool, new_cap)).0;
            deferred_pools.defer(current_frame, frames_in_flight, old_pool);
            Ok(new_pool)
        } else {
            // SAFETY: 当前 `frame_slot` 对应前序帧围栏已退役，可安全整池重置。
            unsafe {
                gpu.device
                    .reset_descriptor_pool(pool, vk::DescriptorPoolResetFlags::empty())
                    .map_err(GpuError::from)?;
            }
            Ok(pool)
        }
    }

    unsafe fn destroy(self, gpu: &Gpu) {
        // SAFETY: 设备已空闲。
        unsafe {
            for (pool, _) in self.frame_pools {
                gpu.device.destroy_descriptor_pool(pool, None);
            }
            gpu.device.destroy_sampler(self.sampler_nearest, None);
            gpu.device.destroy_sampler(self.sampler_linear, None);
            gpu.device.destroy_pipeline(self.pipeline, None);
            gpu.device
                .destroy_pipeline_layout(self.pipeline_layout, None);
            gpu.device
                .destroy_descriptor_set_layout(self.descriptor_set_layout, None);
        }
    }
}

#[derive(Debug)]
pub struct TileAtlasManager {
    config: TileAtlasConfig,
    pages: HashMap<u32, TileAtlasImage>,
    staging_slots: Vec<TileStagingSlot>,
    pending_uploads: Vec<PendingTileUpload>,
    pending_blits: Vec<PendingExternalBlit>,
    blit_pipeline: Option<TileAtlasBlitPipeline>,
    deferred_images: DeferredDestroyQueue<TileAtlasImage>,
    deferred_staging: DeferredDestroyQueue<Buffer>,
    deferred_transient_blits: DeferredDestroyQueue<TransientExternalBlitSource>,
    deferred_descriptor_pools: DeferredDestroyQueue<vk::DescriptorPool>,
}

impl TileAtlasManager {
    #[must_use]
    pub fn new(config: TileAtlasConfig, frames_in_flight: usize) -> Self {
        let slot_count = frames_in_flight.max(1);
        let mut staging_slots = Vec::with_capacity(slot_count);
        for _ in 0..slot_count {
            staging_slots.push(TileStagingSlot::new());
        }
        Self {
            config,
            pages: HashMap::new(),
            staging_slots,
            pending_uploads: Vec::new(),
            pending_blits: Vec::new(),
            blit_pipeline: None,
            deferred_images: DeferredDestroyQueue::new(),
            deferred_staging: DeferredDestroyQueue::new(),
            deferred_transient_blits: DeferredDestroyQueue::new(),
            deferred_descriptor_pools: DeferredDestroyQueue::new(),
        }
    }

    #[inline]
    #[must_use]
    pub const fn layout(&self) -> TileAtlasLayout {
        self.config.layout
    }

    #[inline]
    #[must_use]
    pub const fn config(&self) -> TileAtlasConfig {
        self.config
    }

    #[inline]
    const fn vk_format_for_srgb(srgb: bool) -> vk::Format {
        if srgb {
            vk::Format::R8G8B8A8_SRGB
        } else {
            vk::Format::R8G8B8A8_UNORM
        }
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "Vulkan page creation requires explicit device/pipeline/slot contexts and page flags"
    )]
    pub fn create_page_with_layout_and_storage(
        &mut self,
        gpu: &Gpu,
        pipelines: &Pipelines,
        external_slots: &mut ExternalTextureSlots,
        page_id: u32,
        layout: TileAtlasLayout,
        srgb: bool,
        enable_storage: bool,
    ) -> Result<u32, GpuError> {
        let layout = TileAtlasLayout::custom(layout.tile_px, layout.halo_px, layout.grid_dim)?;
        if self.pages.contains_key(&page_id) {
            return Err(GpuError::InvalidArgument(format!(
                "RGBA8 tile atlas page {page_id} already exists"
            )));
        }
        let slot = external_slots.allocate().ok_or_else(|| {
            GpuError::InvalidArgument(format!(
                "all {} external bindless slots are in use",
                crate::pipeline::EXTERNAL_TEXTURE_SLOTS
            ))
        })?;
        let page_px = layout.page_px();
        let format = Self::vk_format_for_srgb(srgb);
        let image = match TileAtlasImage::create(gpu, layout, format, slot, enable_storage) {
            Ok(img) => img,
            Err(err) => {
                external_slots.release(slot);
                return Err(err);
            }
        };
        if let Err(err) = pipelines.bind_external_texture(gpu, slot, image.view, pipelines.sampler)
        {
            // SAFETY: 描述符绑定失败，尚无任何在飞帧引用该图像。
            unsafe { image.destroy(gpu) };
            external_slots.release(slot);
            return Err(err);
        }
        self.pages.insert(page_id, image);
        self.pending_uploads.push(PendingTileUpload {
            page_id,
            x: 0,
            y: 0,
            width: page_px,
            height: page_px,
            data: PendingTileUploadData::ClearPageZero,
        });
        Ok(slot)
    }

    pub fn create_page_with_layout(
        &mut self,
        gpu: &Gpu,
        pipelines: &Pipelines,
        external_slots: &mut ExternalTextureSlots,
        page_id: u32,
        layout: TileAtlasLayout,
        srgb: bool,
    ) -> Result<u32, GpuError> {
        self.create_page_with_layout_and_storage(
            gpu,
            pipelines,
            external_slots,
            page_id,
            layout,
            srgb,
            false,
        )
    }

    pub fn create_page(
        &mut self,
        gpu: &Gpu,
        pipelines: &Pipelines,
        external_slots: &mut ExternalTextureSlots,
        page_id: u32,
    ) -> Result<u32, GpuError> {
        self.create_page_with_layout(
            gpu,
            pipelines,
            external_slots,
            page_id,
            self.config.layout,
            self.config.srgb,
        )
    }

    pub fn stage_cell_rgba8(
        &mut self,
        page_id: u32,
        cell_index: u32,
        rgba_bytes: &[u8],
    ) -> Result<(), GpuError> {
        let Some(page) = self.pages.get(&page_id) else {
            return Err(GpuError::InvalidArgument(format!(
                "RGBA8 tile atlas page {page_id} does not exist"
            )));
        };
        let page_layout = page.layout;
        let Some((x, y)) = page_layout.cell_origin(cell_index) else {
            return Err(GpuError::InvalidArgument(format!(
                "tile cell_index {cell_index} out of range (max {})",
                page_layout.cells_per_page()
            )));
        };
        let cell_px = page_layout.cell_px();
        if x + cell_px > page.width || y + cell_px > page.height {
            return Err(GpuError::InvalidArgument(format!(
                "tile cell ({x}, {y}, {cell_px}x{cell_px}) exceeds page bounds {}x{}",
                page.width, page.height
            )));
        }
        validate_tile_rgba8_bytes(page_layout, rgba_bytes)?;
        self.pending_uploads.push(PendingTileUpload {
            page_id,
            x,
            y,
            width: cell_px,
            height: cell_px,
            data: PendingTileUploadData::Bytes(rgba_bytes.to_vec()),
        });
        Ok(())
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "maps subrect bounds and RGBA8 payload"
    )]
    pub fn stage_cell_subrect_rgba8(
        &mut self,
        page_id: u32,
        cell_index: u32,
        x: u32,
        y: u32,
        width: u32,
        height: u32,
        rgba: Vec<u8>,
    ) -> Result<(), GpuError> {
        let Some(page) = self.pages.get(&page_id) else {
            return Err(GpuError::InvalidArgument(format!(
                "RGBA8 tile atlas page {page_id} does not exist"
            )));
        };
        if width == 0 || height == 0 {
            return Err(GpuError::InvalidArgument(format!(
                "tile subrect dimensions must be non-zero, got {width}x{height}"
            )));
        }
        let page_layout = page.layout;
        let Some((cell_x, cell_y)) = page_layout.cell_origin(cell_index) else {
            return Err(GpuError::InvalidArgument(format!(
                "tile cell_index {cell_index} out of range (max {})",
                page_layout.cells_per_page()
            )));
        };
        let cell_px = page_layout.cell_px();
        let cell_max_x = cell_x.saturating_add(cell_px);
        let cell_max_y = cell_y.saturating_add(cell_px);
        let right = x.checked_add(width).ok_or_else(|| {
            GpuError::InvalidArgument(format!(
                "tile subrect x + width overflows u32: {x} + {width}"
            ))
        })?;
        let bottom = y.checked_add(height).ok_or_else(|| {
            GpuError::InvalidArgument(format!(
                "tile subrect y + height overflows u32: {y} + {height}"
            ))
        })?;
        if x < cell_x || y < cell_y || right > cell_max_x || bottom > cell_max_y {
            return Err(GpuError::InvalidArgument(format!(
                "tile subrect ({x}, {y}, {width}x{height}) exceeds cell {cell_index} bounds ({cell_x}, {cell_y}, {cell_px}x{cell_px})"
            )));
        }
        if right > page.width || bottom > page.height {
            return Err(GpuError::InvalidArgument(format!(
                "tile subrect ({x}, {y}, {width}x{height}) exceeds page bounds {}x{}",
                page.width, page.height
            )));
        }
        let expected = (width as usize)
            .checked_mul(height as usize)
            .and_then(|pixels| pixels.checked_mul(RGBA8_BYTES_PER_PIXEL))
            .ok_or_else(|| {
                GpuError::InvalidArgument(format!(
                    "tile subrect byte size overflows usize for {width}x{height}"
                ))
            })?;
        if rgba.len() != expected {
            return Err(GpuError::InvalidArgument(format!(
                "tile subrect {width}x{height} RGBA8 expects {expected} bytes, got {}",
                rgba.len()
            )));
        }
        self.pending_uploads.push(PendingTileUpload {
            page_id,
            x,
            y,
            width,
            height,
            data: PendingTileUploadData::Bytes(rgba),
        });
        Ok(())
    }

    pub fn stage_cell_blit_from_external(
        &mut self,
        gpu: &Gpu,
        heap_cache: &mut ExternalHeapCache,
        page_id: u32,
        cell_index: u32,
        desc: ExternalImageDesc,
    ) -> Result<(), GpuError> {
        let Some(page) = self.pages.get(&page_id) else {
            return Err(GpuError::InvalidArgument(format!(
                "RGBA8 tile atlas page {page_id} does not exist"
            )));
        };
        let tile_px = page.layout.tile_px;
        self.stage_cell_blit_from_external_with_content_size(
            gpu, heap_cache, page_id, cell_index, tile_px, tile_px, desc,
        )
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "forwards external image blit inputs"
    )]
    pub fn stage_cell_blit_from_external_with_content_size(
        &mut self,
        gpu: &Gpu,
        heap_cache: &mut ExternalHeapCache,
        page_id: u32,
        cell_index: u32,
        content_width: u32,
        content_height: u32,
        desc: ExternalImageDesc,
    ) -> Result<(), GpuError> {
        let Some(page) = self.pages.get(&page_id) else {
            return Err(GpuError::InvalidArgument(format!(
                "RGBA8 tile atlas page {page_id} does not exist"
            )));
        };
        if !page.storage_enabled || page.storage_view.is_none() {
            return Err(GpuError::InvalidArgument(format!(
                "RGBA8 tile atlas page {page_id} was created without STORAGE_BIT and cannot accept external compute blit"
            )));
        }
        let page_layout = page.layout;
        let Some((dst_x, dst_y)) = page_layout.cell_origin(cell_index) else {
            return Err(GpuError::InvalidArgument(format!(
                "tile cell_index {cell_index} out of range (max {})",
                page_layout.cells_per_page()
            )));
        };
        let (content_width, content_height) =
            clamp_blit_content_size(content_width, content_height, page_layout.tile_px);
        let imported = ExternalMemoryImporter::import_win32_sampled_image_non_blocking(
            gpu, &desc, heap_cache,
        )?;
        let memory = match imported.heap_lease {
            Some(lease_id) => TransientExternalMemory::CachedHeap(lease_id),
            None => TransientExternalMemory::Owned(imported.memory),
        };
        self.pending_blits.push(PendingExternalBlit {
            page_id,
            dst_x,
            dst_y,
            tile_px: page_layout.tile_px,
            halo_px: page_layout.halo_px,
            content_width,
            content_height,
            source: TransientExternalBlitSource {
                image: imported.image,
                view: imported.view,
                memory,
                owns_image_and_view: true,
                external_queue_transfer: true,
                old_layout: vk::ImageLayout::UNDEFINED,
                support: imported.support,
                mip_levels: imported.mip_levels,
                array_layers: imported.array_layers,
            },
        });
        Ok(())
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "forwards borrowed image blit inputs"
    )]
    pub fn stage_cell_blit_from_borrowed_image(
        &mut self,
        gpu: &Gpu,
        page_id: u32,
        cell_index: u32,
        image: vk::Image,
        view: vk::ImageView,
        format: vk::Format,
        old_layout: vk::ImageLayout,
    ) -> Result<(), GpuError> {
        let Some(page) = self.pages.get(&page_id) else {
            return Err(GpuError::InvalidArgument(format!(
                "RGBA8 tile atlas page {page_id} does not exist"
            )));
        };
        let tile_px = page.layout.tile_px;
        self.stage_cell_blit_from_borrowed_image_with_content_size(
            gpu, page_id, cell_index, tile_px, tile_px, image, view, format, old_layout,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn stage_cell_blit_from_borrowed_image_with_content_size(
        &mut self,
        gpu: &Gpu,
        page_id: u32,
        cell_index: u32,
        content_width: u32,
        content_height: u32,
        image: vk::Image,
        view: vk::ImageView,
        format: vk::Format,
        old_layout: vk::ImageLayout,
    ) -> Result<(), GpuError> {
        let Some(page) = self.pages.get(&page_id) else {
            return Err(GpuError::InvalidArgument(format!(
                "RGBA8 tile atlas page {page_id} does not exist"
            )));
        };
        if !page.storage_enabled || page.storage_view.is_none() {
            return Err(GpuError::InvalidArgument(format!(
                "RGBA8 tile atlas page {page_id} was created without STORAGE_BIT and cannot accept compute blit"
            )));
        }
        let page_layout = page.layout;
        let Some((dst_x, dst_y)) = page_layout.cell_origin(cell_index) else {
            return Err(GpuError::InvalidArgument(format!(
                "tile cell_index {cell_index} out of range (max {})",
                page_layout.cells_per_page()
            )));
        };
        let (content_width, content_height) =
            clamp_blit_content_size(content_width, content_height, page_layout.tile_px);
        let support = ExternalMemoryImporter::probe_sampled_format_support(gpu, format);
        if !support.sampled_image {
            return Err(GpuError::InvalidArgument(format!(
                "physical device does not support OPTIMAL SAMPLED_IMAGE for format {format:?}"
            )));
        }
        self.pending_blits.push(PendingExternalBlit {
            page_id,
            dst_x,
            dst_y,
            tile_px: page_layout.tile_px,
            halo_px: page_layout.halo_px,
            content_width,
            content_height,
            source: TransientExternalBlitSource {
                image,
                view,
                memory: TransientExternalMemory::Borrowed,
                owns_image_and_view: false,
                external_queue_transfer: false,
                old_layout,
                support,
                mip_levels: 1,
                array_layers: 1,
            },
        });
        Ok(())
    }

    #[must_use]
    pub fn pending_blit_count(&self) -> usize {
        self.pending_blits.len()
    }

    #[must_use]
    pub fn deferred_transient_blit_count(&self) -> usize {
        self.deferred_transient_blits.len()
    }

    pub fn destroy_page(
        &mut self,
        page_id: u32,
        current_frame: u64,
        frames_in_flight: u32,
    ) -> Result<(), GpuError> {
        let Some(page) = self.pages.remove(&page_id) else {
            return Err(GpuError::InvalidArgument(format!(
                "RGBA8 tile atlas page {page_id} does not exist"
            )));
        };
        self.pending_uploads.retain(|u| u.page_id != page_id);
        let mut kept_blits = Vec::with_capacity(self.pending_blits.len());
        for blit in self.pending_blits.drain(..) {
            if blit.page_id == page_id {
                self.deferred_transient_blits
                    .defer(current_frame, frames_in_flight, blit.source);
            } else {
                kept_blits.push(blit);
            }
        }
        self.pending_blits = kept_blits;
        self.deferred_images
            .defer(current_frame, frames_in_flight, page);
        Ok(())
    }

    #[must_use]
    pub fn active_page_ids(&self) -> Vec<u32> {
        let mut ids: Vec<u32> = self.pages.keys().copied().collect();
        ids.sort_unstable();
        ids
    }

    pub fn reclaim_empty_pages(
        &mut self,
        empty_page_ids: &[u32],
        current_frame: u64,
        frames_in_flight: u32,
    ) -> usize {
        let mut reclaimed = 0usize;
        for &page_id in empty_page_ids {
            if self.pages.contains_key(&page_id)
                && self
                    .destroy_page(page_id, current_frame, frames_in_flight)
                    .is_ok()
            {
                reclaimed = reclaimed.saturating_add(1);
            }
        }
        reclaimed
    }

    pub fn record_pending_uploads(
        &mut self,
        gpu: &Gpu,
        cmd: vk::CommandBuffer,
        frame_slot: usize,
        current_frame: u64,
        frames_in_flight: u32,
    ) -> Result<(), GpuError> {
        if self.pending_uploads.is_empty() && self.pending_blits.is_empty() {
            return Ok(());
        }
        if !self.pending_uploads.is_empty() {
            self.record_pending_cpu_uploads(gpu, cmd, frame_slot, current_frame, frames_in_flight)?;
        }
        if !self.pending_blits.is_empty() {
            self.record_pending_external_blits(
                gpu,
                cmd,
                frame_slot,
                current_frame,
                frames_in_flight,
            )?;
        }
        Ok(())
    }

    fn record_pending_cpu_uploads(
        &mut self,
        gpu: &Gpu,
        cmd: vk::CommandBuffer,
        frame_slot: usize,
        current_frame: u64,
        frames_in_flight: u32,
    ) -> Result<(), GpuError> {
        let copy_align = gpu
            .properties
            .limits
            .optimal_buffer_copy_offset_alignment
            .max(RGBA8_BYTES_PER_PIXEL as u64);

        let mut planned: Vec<(usize, u32, vk::Image, u64)> =
            Vec::with_capacity(self.pending_uploads.len());
        let mut cursor: u64 = 0;

        for (idx, upload) in self.pending_uploads.iter().enumerate() {
            let Some(page) = self.pages.get(&upload.page_id) else {
                continue;
            };
            let byte_len = upload.data.byte_len() as u64;
            let offset = if byte_len > 0 {
                let aligned_offset = align_up(cursor, copy_align);
                let next_cursor = aligned_offset.checked_add(byte_len).ok_or_else(|| {
                    GpuError::Allocation("RGBA8 tile atlas staging batch size overflow".into())
                })?;
                cursor = next_cursor;
                aligned_offset
            } else {
                0
            };
            planned.push((idx, upload.page_id, page.image, offset));
        }

        if planned.is_empty() {
            self.pending_uploads.clear();
            return Ok(());
        }

        let slot_idx = frame_slot % self.staging_slots.len().max(1);
        let mut oneshot_staging: Option<Buffer> = None;

        if cursor > 0 {
            let old_cap = self.staging_slots[slot_idx]
                .buffer
                .as_ref()
                .map_or(0, |buf| buf.size);
            match self.staging_slots[slot_idx]
                .tracker
                .evaluate(old_cap, cursor)
            {
                StagingDecision::Reuse => {}
                StagingDecision::Grow { target_bytes }
                | StagingDecision::Shrink { target_bytes } => {
                    let new_buf = gpu.create_buffer(
                        target_bytes,
                        vk::BufferUsageFlags::TRANSFER_SRC,
                        MemoryKind::HostVisible,
                        "tile-atlas-async-staging",
                    )?;
                    if let Some(old_buf) = self.staging_slots[slot_idx].buffer.replace(new_buf) {
                        self.deferred_staging
                            .defer(current_frame, frames_in_flight, old_buf);
                    }
                }
                StagingDecision::OneShot { bytes } => {
                    let tmp_buf = gpu.create_buffer(
                        bytes,
                        vk::BufferUsageFlags::TRANSFER_SRC,
                        MemoryKind::HostVisible,
                        "tile-atlas-oneshot-staging",
                    )?;
                    oneshot_staging = Some(tmp_buf);
                }
            }

            let staging = if let Some(ref tmp) = oneshot_staging {
                tmp
            } else {
                self.staging_slots[slot_idx]
                    .buffer
                    .as_ref()
                    .ok_or_else(|| GpuError::Allocation("tile atlas staging slot missing".into()))?
            };
            for &(idx, _, _, offset) in &planned {
                if !self.pending_uploads[idx].data.is_clear() && staging.host_ptr(offset).is_none()
                {
                    if let Some(tmp) = oneshot_staging.take() {
                        // SAFETY: 临时缓冲尚未提交给任何命令缓冲区。
                        unsafe { gpu.destroy_buffer(&tmp) };
                    }
                    return Err(GpuError::Allocation(
                        "tile atlas staging buffer not mapped".into(),
                    ));
                }
            }
        }

        let pending = core::mem::take(&mut self.pending_uploads);
        let mut pending_slots: Vec<Option<PendingTileUpload>> =
            pending.into_iter().map(Some).collect();
        let mut resolved: Vec<(u32, vk::Image, PendingTileUpload, u64)> =
            Vec::with_capacity(planned.len());
        for (idx, page_id, image, offset) in planned {
            if let Some(upload) = pending_slots[idx].take() {
                resolved.push((page_id, image, upload, offset));
            }
        }

        let mut staging_raw = vk::Buffer::null();
        if cursor > 0 {
            self.staging_slots[slot_idx].used_this_frame = true;
            let staging = if let Some(ref tmp) = oneshot_staging {
                tmp
            } else {
                self.staging_slots[slot_idx]
                    .buffer
                    .as_ref()
                    .ok_or_else(|| GpuError::Allocation("tile atlas staging slot missing".into()))?
            };
            staging_raw = staging.raw;

            // SAFETY: `frame_slot` 对应的前序帧围栏已退役（或为一次性新缓冲），且 `staging.size >= cursor`。
            unsafe {
                for (_, _, upload, offset) in &resolved {
                    if let PendingTileUploadData::Bytes(bytes) = &upload.data {
                        let ptr = staging.host_ptr(*offset).ok_or_else(|| {
                            GpuError::Allocation("tile atlas staging buffer not mapped".into())
                        })?;
                        core::ptr::copy_nonoverlapping(bytes.as_ptr(), ptr, bytes.len());
                    }
                }
                gpu.flush(staging, 0, cursor);
            }
        }

        let mut touched_pages: Vec<(u32, vk::Image, vk::ImageLayout)> = Vec::new();
        for (page_id, image, _, _) in &resolved {
            if !touched_pages.iter().any(|(id, _, _)| id == page_id) {
                let old_layout = self.pages[page_id].image_layout;
                touched_pages.push((*page_id, *image, old_layout));
            }
        }

        let pre_barriers: Vec<vk::ImageMemoryBarrier2<'_>> = touched_pages
            .iter()
            .map(|&(_, image, old_layout)| {
                let (src_stage, src_access) = if old_layout == vk::ImageLayout::UNDEFINED {
                    (vk::PipelineStageFlags2::TOP_OF_PIPE, vk::AccessFlags2::NONE)
                } else {
                    (
                        vk::PipelineStageFlags2::FRAGMENT_SHADER,
                        vk::AccessFlags2::SHADER_SAMPLED_READ,
                    )
                };
                vk::ImageMemoryBarrier2::default()
                    .src_stage_mask(src_stage)
                    .src_access_mask(src_access)
                    .dst_stage_mask(vk::PipelineStageFlags2::CLEAR | vk::PipelineStageFlags2::COPY)
                    .dst_access_mask(vk::AccessFlags2::TRANSFER_WRITE)
                    .old_layout(old_layout)
                    .new_layout(vk::ImageLayout::TRANSFER_DST_OPTIMAL)
                    .image(image)
                    .subresource_range(
                        vk::ImageSubresourceRange::default()
                            .aspect_mask(vk::ImageAspectFlags::COLOR)
                            .level_count(1)
                            .layer_count(1),
                    )
            })
            .collect();

        // SAFETY: 向当前帧独占命令缓冲区录制管线屏障。
        unsafe {
            gpu.device.cmd_pipeline_barrier2(
                cmd,
                &vk::DependencyInfo::default().image_memory_barriers(&pre_barriers),
            );
        }

        let mut clear_images: Vec<vk::Image> = Vec::new();
        let mut update_groups: Vec<(vk::Image, Vec<vk::BufferImageCopy>)> = Vec::new();

        for (_, image, upload, offset) in &resolved {
            if upload.data.is_clear() {
                if !clear_images.contains(image) {
                    clear_images.push(*image);
                }
                continue;
            }
            let region = vk::BufferImageCopy::default()
                .buffer_offset(*offset)
                .buffer_row_length(0)
                .buffer_image_height(0)
                .image_subresource(
                    vk::ImageSubresourceLayers::default()
                        .aspect_mask(vk::ImageAspectFlags::COLOR)
                        .mip_level(0)
                        .base_array_layer(0)
                        .layer_count(1),
                )
                .image_offset(vk::Offset3D {
                    x: upload.x as i32,
                    y: upload.y as i32,
                    z: 0,
                })
                .image_extent(vk::Extent3D {
                    width: upload.width,
                    height: upload.height,
                    depth: 1,
                });

            if let Some((_, regions)) = update_groups.iter_mut().find(|(img, _)| *img == *image) {
                regions.push(region);
            } else {
                update_groups.push((*image, vec![region]));
            }
        }

        let has_overlap = clear_images
            .iter()
            .any(|img| update_groups.iter().any(|(u_img, _)| u_img == img));

        let clear_color = vk::ClearColorValue {
            float32: [0.0, 0.0, 0.0, 0.0],
        };
        let clear_range = vk::ImageSubresourceRange::default()
            .aspect_mask(vk::ImageAspectFlags::COLOR)
            .base_mip_level(0)
            .level_count(1)
            .base_array_layer(0)
            .layer_count(1);

        // SAFETY: 所有目标图像均已转换至 `TRANSFER_DST_OPTIMAL`，清页与拷贝区域均已校验。
        unsafe {
            for &image in &clear_images {
                gpu.device.cmd_clear_color_image(
                    cmd,
                    image,
                    vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                    &clear_color,
                    &[clear_range],
                );
            }
            if has_overlap {
                let clear_to_copy = [vk::MemoryBarrier2::default()
                    .src_stage_mask(vk::PipelineStageFlags2::CLEAR)
                    .src_access_mask(vk::AccessFlags2::TRANSFER_WRITE)
                    .dst_stage_mask(vk::PipelineStageFlags2::COPY)
                    .dst_access_mask(vk::AccessFlags2::TRANSFER_WRITE)];
                gpu.device.cmd_pipeline_barrier2(
                    cmd,
                    &vk::DependencyInfo::default().memory_barriers(&clear_to_copy),
                );
            }
            if !update_groups.is_empty() {
                for (image, regions) in &update_groups {
                    gpu.device.cmd_copy_buffer_to_image(
                        cmd,
                        staging_raw,
                        *image,
                        vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                        regions,
                    );
                }
            }
        }

        let post_barriers: Vec<vk::ImageMemoryBarrier2<'_>> = touched_pages
            .iter()
            .map(|&(_, image, _)| {
                vk::ImageMemoryBarrier2::default()
                    .src_stage_mask(vk::PipelineStageFlags2::CLEAR | vk::PipelineStageFlags2::COPY)
                    .src_access_mask(vk::AccessFlags2::TRANSFER_WRITE)
                    .dst_stage_mask(vk::PipelineStageFlags2::FRAGMENT_SHADER)
                    .dst_access_mask(vk::AccessFlags2::SHADER_SAMPLED_READ)
                    .old_layout(vk::ImageLayout::TRANSFER_DST_OPTIMAL)
                    .new_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)
                    .image(image)
                    .subresource_range(
                        vk::ImageSubresourceRange::default()
                            .aspect_mask(vk::ImageAspectFlags::COLOR)
                            .level_count(1)
                            .layer_count(1),
                    )
            })
            .collect();

        // SAFETY: 所有清页与拷贝命令均已录制，转换为片元着色器只读采样布局。
        unsafe {
            gpu.device.cmd_pipeline_barrier2(
                cmd,
                &vk::DependencyInfo::default().image_memory_barriers(&post_barriers),
            );
        }

        for (page_id, _, _) in touched_pages {
            if let Some(page) = self.pages.get_mut(&page_id) {
                page.image_layout = vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL;
            }
        }

        if let Some(tmp_buf) = oneshot_staging {
            self.deferred_staging.defer_current_frame_submission(
                current_frame,
                frames_in_flight,
                tmp_buf,
            );
        }

        Ok(())
    }

    fn record_pending_external_blits(
        &mut self,
        gpu: &Gpu,
        cmd: vk::CommandBuffer,
        frame_slot: usize,
        current_frame: u64,
        frames_in_flight: u32,
    ) -> Result<(), GpuError> {
        let pending = core::mem::take(&mut self.pending_blits);
        let mut active: Vec<PendingExternalBlit> = Vec::with_capacity(pending.len());
        for blit in pending {
            if self
                .pages
                .get(&blit.page_id)
                .is_some_and(|p| p.storage_enabled && p.storage_view.is_some())
            {
                active.push(blit);
            } else {
                self.deferred_transient_blits
                    .defer(current_frame, frames_in_flight, blit.source);
            }
        }
        if active.is_empty() {
            return Ok(());
        }

        if self.blit_pipeline.is_none() {
            self.blit_pipeline = Some(TileAtlasBlitPipeline::create(
                gpu,
                self.staging_slots.len(),
            )?);
        }
        let Some(blit_pipe) = self.blit_pipeline.as_mut() else {
            return Err(GpuError::Allocation(
                "tile atlas blit compute pipeline unavailable".into(),
            ));
        };
        let pool = blit_pipe.acquire_reset_pool(
            gpu,
            frame_slot,
            active.len() as u32,
            current_frame,
            frames_in_flight,
            &mut self.deferred_descriptor_pools,
        )?;

        let set_layouts = vec![blit_pipe.descriptor_set_layout; active.len()];
        // SAFETY: `pool` 刚刚重置且容量 >= `active.len()`。
        let descriptor_sets = unsafe {
            gpu.device
                .allocate_descriptor_sets(
                    &vk::DescriptorSetAllocateInfo::default()
                        .descriptor_pool(pool)
                        .set_layouts(&set_layouts),
                )
                .map_err(GpuError::from)?
        };

        let mut touched_pages: Vec<(u32, vk::Image, vk::ImageLayout)> = Vec::new();
        for blit in &active {
            if !touched_pages.iter().any(|(id, _, _)| *id == blit.page_id) {
                let page = &self.pages[&blit.page_id];
                touched_pages.push((blit.page_id, page.image, page.image_layout));
            }
        }

        let mut pre_barriers: Vec<vk::ImageMemoryBarrier2<'_>> =
            Vec::with_capacity(active.len() + touched_pages.len());

        for blit in &active {
            let src = &blit.source;
            if src.external_queue_transfer
                || src.old_layout != vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL
            {
                let mut barrier = vk::ImageMemoryBarrier2::default()
                    .src_stage_mask(vk::PipelineStageFlags2::TOP_OF_PIPE)
                    .src_access_mask(vk::AccessFlags2::NONE)
                    .dst_stage_mask(vk::PipelineStageFlags2::COMPUTE_SHADER)
                    .dst_access_mask(vk::AccessFlags2::SHADER_SAMPLED_READ)
                    .old_layout(src.old_layout)
                    .new_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)
                    .image(src.image)
                    .subresource_range(
                        vk::ImageSubresourceRange::default()
                            .aspect_mask(src.support.aspect_mask())
                            .level_count(src.mip_levels.max(1))
                            .layer_count(src.array_layers.max(1)),
                    );
                if src.external_queue_transfer {
                    barrier = barrier
                        .src_queue_family_index(vk::QUEUE_FAMILY_EXTERNAL)
                        .dst_queue_family_index(gpu.families.graphics);
                }
                pre_barriers.push(barrier);
            }
        }

        for &(_, image, old_layout) in &touched_pages {
            let (src_stage, src_access) = if old_layout == vk::ImageLayout::UNDEFINED {
                (vk::PipelineStageFlags2::TOP_OF_PIPE, vk::AccessFlags2::NONE)
            } else {
                (
                    vk::PipelineStageFlags2::FRAGMENT_SHADER
                        | vk::PipelineStageFlags2::CLEAR
                        | vk::PipelineStageFlags2::COPY,
                    vk::AccessFlags2::SHADER_SAMPLED_READ | vk::AccessFlags2::TRANSFER_WRITE,
                )
            };
            pre_barriers.push(
                vk::ImageMemoryBarrier2::default()
                    .src_stage_mask(src_stage)
                    .src_access_mask(src_access)
                    .dst_stage_mask(vk::PipelineStageFlags2::COMPUTE_SHADER)
                    .dst_access_mask(vk::AccessFlags2::SHADER_STORAGE_WRITE)
                    .old_layout(old_layout)
                    .new_layout(vk::ImageLayout::GENERAL)
                    .image(image)
                    .subresource_range(
                        vk::ImageSubresourceRange::default()
                            .aspect_mask(vk::ImageAspectFlags::COLOR)
                            .level_count(1)
                            .layer_count(1),
                    ),
            );
        }

        // SAFETY: 向当前帧命令缓冲区录制前置屏障、Compute Dispatch 与后置屏障。
        unsafe {
            if !pre_barriers.is_empty() {
                gpu.device.cmd_pipeline_barrier2(
                    cmd,
                    &vk::DependencyInfo::default().image_memory_barriers(&pre_barriers),
                );
            }

            gpu.device
                .cmd_bind_pipeline(cmd, vk::PipelineBindPoint::COMPUTE, blit_pipe.pipeline);

            for (blit, &desc_set) in active.iter().zip(descriptor_sets.iter()) {
                let page = &self.pages[&blit.page_id];
                let sampler = if blit.source.support.is_depth || !blit.source.support.linear_filter
                {
                    blit_pipe.sampler_nearest
                } else {
                    blit_pipe.sampler_linear
                };
                let src_info = [vk::DescriptorImageInfo::default()
                    .sampler(sampler)
                    .image_view(blit.source.view)
                    .image_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)];
                let Some(storage_view) = page.storage_view else {
                    continue;
                };
                let dst_info = [vk::DescriptorImageInfo::default()
                    .image_view(storage_view)
                    .image_layout(vk::ImageLayout::GENERAL)];
                let writes = [
                    vk::WriteDescriptorSet::default()
                        .dst_set(desc_set)
                        .dst_binding(0)
                        .descriptor_type(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
                        .image_info(&src_info),
                    vk::WriteDescriptorSet::default()
                        .dst_set(desc_set)
                        .dst_binding(1)
                        .descriptor_type(vk::DescriptorType::STORAGE_IMAGE)
                        .image_info(&dst_info),
                ];
                gpu.device.update_descriptor_sets(&writes, &[]);

                let flags = compute_tile_blit_flags(
                    blit.source.support.is_depth,
                    blit.source.support.is_srgb,
                    page.format,
                    false,
                );
                let push = TileAtlasBlitPush {
                    dst_x: blit.dst_x,
                    dst_y: blit.dst_y,
                    tile_px: blit.tile_px,
                    halo_px: blit.halo_px,
                    flags,
                    content_width: blit.content_width,
                    content_height: blit.content_height,
                    _pad0: 0,
                };
                let push_bytes = core::slice::from_raw_parts(
                    (&raw const push).cast::<u8>(),
                    core::mem::size_of::<TileAtlasBlitPush>(),
                );

                gpu.device.cmd_bind_descriptor_sets(
                    cmd,
                    vk::PipelineBindPoint::COMPUTE,
                    blit_pipe.pipeline_layout,
                    0,
                    &[desc_set],
                    &[],
                );
                gpu.device.cmd_push_constants(
                    cmd,
                    blit_pipe.pipeline_layout,
                    vk::ShaderStageFlags::COMPUTE,
                    0,
                    push_bytes,
                );
                let cell_px = blit.tile_px.saturating_add(blit.halo_px.saturating_mul(2));
                let groups = cell_px.div_ceil(8).max(1);
                gpu.device.cmd_dispatch(cmd, groups, groups, 1);
            }

            let post_barriers: Vec<vk::ImageMemoryBarrier2<'_>> = touched_pages
                .iter()
                .map(|&(_, image, _)| {
                    vk::ImageMemoryBarrier2::default()
                        .src_stage_mask(vk::PipelineStageFlags2::COMPUTE_SHADER)
                        .src_access_mask(vk::AccessFlags2::SHADER_STORAGE_WRITE)
                        .dst_stage_mask(vk::PipelineStageFlags2::FRAGMENT_SHADER)
                        .dst_access_mask(vk::AccessFlags2::SHADER_SAMPLED_READ)
                        .old_layout(vk::ImageLayout::GENERAL)
                        .new_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)
                        .image(image)
                        .subresource_range(
                            vk::ImageSubresourceRange::default()
                                .aspect_mask(vk::ImageAspectFlags::COLOR)
                                .level_count(1)
                                .layer_count(1),
                        )
                })
                .collect();
            gpu.device.cmd_pipeline_barrier2(
                cmd,
                &vk::DependencyInfo::default().image_memory_barriers(&post_barriers),
            );
        }

        for (page_id, _, _) in touched_pages {
            if let Some(page) = self.pages.get_mut(&page_id) {
                page.image_layout = vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL;
            }
        }

        for blit in active {
            self.deferred_transient_blits
                .defer_current_frame_submission(current_frame, frames_in_flight, blit.source);
        }

        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    pub fn reclaim_deferred(
        &mut self,
        gpu: &Gpu,
        pipelines: &Pipelines,
        external_slots: &mut ExternalTextureSlots,
        heap_cache: &mut ExternalHeapCache,
        completed_generation: u64,
        frame_slot: usize,
        current_frame: u64,
        frames_in_flight: u32,
    ) {
        self.deferred_images
            .drain_ready_with(completed_generation, |image| {
                let slot = image.bindless_slot;
                let _ = pipelines.unbind_external_texture(gpu, slot);
                // SAFETY: 对应在飞帧围栏已退役且描述符已解绑，GPU 不再引用该图像。
                unsafe { image.destroy(gpu) };
                external_slots.release(slot);
            });
        self.deferred_staging
            .drain_ready_with(completed_generation, |buffer| {
                // SAFETY: 对应在飞帧围栏已退役，GPU 不再引用该旧 Staging 缓冲。
                unsafe { gpu.destroy_buffer(&buffer) };
            });
        self.deferred_transient_blits
            .drain_ready_with(completed_generation, |source| {
                // SAFETY: 对应在飞帧围栏已退役，GPU 不再引用该瞬态外部源图像。
                unsafe { source.destroy(gpu, heap_cache) };
            });
        self.deferred_descriptor_pools
            .drain_ready_with(completed_generation, |pool| {
                // SAFETY: 对应在飞帧围栏已退役，GPU 不再引用该旧描述符池。
                unsafe { gpu.device.destroy_descriptor_pool(pool, None) };
            });

        if !self.staging_slots.is_empty() {
            let slot_idx = frame_slot % self.staging_slots.len();
            let slot = &mut self.staging_slots[slot_idx];
            if !slot.used_this_frame
                && let Some(cap) = slot.buffer.as_ref().map(|b| b.size)
                && slot.tracker.record_idle_frame(cap).is_some()
                && let Some(old_buf) = slot.buffer.take()
            {
                self.deferred_staging
                    .defer(current_frame, frames_in_flight, old_buf);
            }
            slot.used_this_frame = false;
        }
    }

    #[must_use]
    pub fn staging_bytes(&self) -> u64 {
        let active = self.staging_slots.iter().fold(0u64, |acc, slot| {
            acc.saturating_add(slot.buffer.as_ref().map_or(0, |b| b.size))
        });
        active.saturating_add(self.deferred_staging_bytes())
    }

    #[must_use]
    pub fn deferred_staging_bytes(&self) -> u64 {
        self.deferred_staging
            .iter()
            .fold(0u64, |acc, buf| acc.saturating_add(buf.size))
    }

    #[must_use]
    pub fn deferred_image_bytes(&self) -> u64 {
        self.deferred_images
            .iter()
            .fold(0u64, |acc, img| acc.saturating_add(img.allocation_bytes))
    }

    pub fn trim_staging(&mut self, current_frame: u64, frames_in_flight: u32) -> u64 {
        let mut reclaimed = 0u64;
        for slot in &mut self.staging_slots {
            if let Some(cap) = slot.buffer.as_ref().map(|b| b.size)
                && slot.tracker.force_trim_target(cap).is_some()
                && let Some(old_buf) = slot.buffer.take()
            {
                reclaimed = reclaimed.saturating_add(old_buf.size);
                self.deferred_staging
                    .defer(current_frame, frames_in_flight, old_buf);
            }
        }
        reclaimed
    }

    pub unsafe fn destroy_all(&mut self, gpu: &Gpu, heap_cache: &mut ExternalHeapCache) {
        self.pending_uploads.clear();
        for blit in self.pending_blits.drain(..) {
            // SAFETY: 设备已空闲。
            unsafe { blit.source.destroy(gpu, heap_cache) };
        }
        self.deferred_transient_blits.drain_all_with(|source| {
            // SAFETY: 设备已空闲。
            unsafe { source.destroy(gpu, heap_cache) };
        });
        self.deferred_descriptor_pools.drain_all_with(|pool| {
            // SAFETY: 设备已空闲。
            unsafe { gpu.device.destroy_descriptor_pool(pool, None) };
        });
        if let Some(blit_pipe) = self.blit_pipeline.take() {
            // SAFETY: 设备已空闲。
            unsafe { blit_pipe.destroy(gpu) };
        }
        for (_, page) in self.pages.drain() {
            // SAFETY: 设备已空闲。
            unsafe { page.destroy(gpu) };
        }
        self.deferred_images.drain_all_with(|image| {
            // SAFETY: 设备已空闲。
            unsafe { image.destroy(gpu) };
        });
        self.deferred_staging.drain_all_with(|buffer| {
            // SAFETY: 设备已空闲。
            unsafe { gpu.destroy_buffer(&buffer) };
        });
        for slot in &mut self.staging_slots {
            if let Some(buffer) = slot.buffer.take() {
                // SAFETY: 设备已空闲。
                unsafe { gpu.destroy_buffer(&buffer) };
            }
            slot.tracker.reset();
            slot.used_this_frame = false;
        }
    }

    #[must_use]
    pub(crate) fn slot_view(&self, slot: u32) -> Option<vk::ImageView> {
        self.pages
            .values()
            .find(|p| p.bindless_slot == slot)
            .map(|p| p.view)
    }

    pub fn page_bindless_slot(&self, page_id: u32) -> Option<u32> {
        self.pages.get(&page_id).map(|p| p.bindless_slot)
    }

    #[must_use]
    pub fn active_page_count(&self) -> usize {
        self.pages.len()
    }

    #[must_use]
    pub fn deferred_destroy_count(&self) -> usize {
        self.deferred_images.len()
    }

    #[must_use]
    pub fn pending_upload_count(&self) -> usize {
        self.pending_uploads.len()
    }

    #[must_use]
    pub fn vram_bytes(&self) -> u64 {
        let active = self
            .pages
            .values()
            .fold(0u64, |acc, page| acc.saturating_add(page.allocation_bytes));
        active.saturating_add(self.deferred_image_bytes())
    }

    #[must_use]
    pub fn page_allocation_bytes(&self, page_id: u32) -> Option<u64> {
        self.pages.get(&page_id).map(|page| page.allocation_bytes)
    }

    #[must_use]
    pub fn page_info(&self, page_id: u32) -> Option<TileAtlasPageInfo> {
        self.pages.get(&page_id).map(|page| TileAtlasPageInfo {
            page_id,
            width: page.width,
            height: page.height,
            format: page.format,
            bindless_slot: page.bindless_slot,
            allocation_bytes: page.allocation_bytes,
            estimated_bytes: page.layout.page_vram_bytes(),
            is_srgb: page.format == vk::Format::R8G8B8A8_SRGB,
            storage_enabled: page.storage_enabled,
        })
    }

    #[must_use]
    pub fn page_infos(&self) -> Vec<TileAtlasPageInfo> {
        let mut infos: Vec<TileAtlasPageInfo> = self
            .pages
            .iter()
            .map(|(&page_id, page)| TileAtlasPageInfo {
                page_id,
                width: page.width,
                height: page.height,
                format: page.format,
                bindless_slot: page.bindless_slot,
                allocation_bytes: page.allocation_bytes,
                estimated_bytes: page.layout.page_vram_bytes(),
                is_srgb: page.format == vk::Format::R8G8B8A8_SRGB,
                storage_enabled: page.storage_enabled,
            })
            .collect();
        infos.sort_unstable_by_key(|info| info.page_id);
        infos
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct TileAtlasPageInfo {
    pub page_id: u32,
    pub width: u32,
    pub height: u32,
    pub format: vk::Format,
    pub bindless_slot: u32,
    pub allocation_bytes: u64,
    pub estimated_bytes: u64,
    pub is_srgb: bool,
    pub storage_enabled: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fake_page(layout: TileAtlasLayout, bindless_slot: u32) -> TileAtlasImage {
        let page_px = layout.page_px();
        TileAtlasImage {
            image: vk::Image::null(),
            memory: vk::DeviceMemory::null(),
            view: vk::ImageView::null(),
            storage_view: None,
            storage_view_owned: false,
            storage_enabled: false,
            width: page_px,
            height: page_px,
            format: vk::Format::R8G8B8A8_UNORM,
            layout,
            bindless_slot,
            image_layout: vk::ImageLayout::UNDEFINED,
            allocation_bytes: layout.page_vram_bytes(),
        }
    }

    #[test]
    fn dynamic_page_layouts_stage_and_accumulate_vram_independently() {
        let mut manager = TileAtlasManager::new(TileAtlasConfig::default(), 2);
        let std_layout = TileAtlasLayout::from_preset(TileAtlasPagePreset::Standard2080);
        let custom_layout = TileAtlasLayout::custom(128, 2, 2).expect("valid custom layout");

        manager.pages.insert(0, fake_page(std_layout, 48));
        manager.pages.insert(1, fake_page(custom_layout, 49));

        assert_eq!(manager.active_page_count(), 2);
        assert_eq!(
            manager.vram_bytes(),
            std_layout.page_vram_bytes() + custom_layout.page_vram_bytes()
        );

        let custom_cell = vec![0xAAu8; custom_layout.cell_byte_len()];
        manager
            .stage_cell_rgba8(1, 3, &custom_cell)
            .expect("custom layout cell must stage");
        assert!(
            manager.stage_cell_rgba8(1, 4, &custom_cell).is_err(),
            "out-of-range cell index on custom 2x2 page must fail"
        );
        assert!(
            manager.stage_cell_rgba8(1, 0, &[0u8; 16]).is_err(),
            "mismatched byte length must fail"
        );

        let (cx, cy) = custom_layout.cell_origin(2).expect("cell 2 origin");
        let cell_px = custom_layout.cell_px();
        manager
            .stage_cell_subrect_rgba8(1, 2, cx, cy, cell_px, cell_px, custom_cell.clone())
            .expect("full cell subrect must stage");
        assert!(
            manager
                .stage_cell_subrect_rgba8(1, 2, cx + 1, cy, cell_px, cell_px, custom_cell)
                .is_err(),
            "subrect overflowing cell boundary must fail"
        );
        assert_eq!(manager.pending_upload_count(), 2);
    }

    #[test]
    fn set_max_pages_and_evict_prefers_empty_pages_then_coldest_active_pages() {
        let layout = TileAtlasLayout::custom(64, 0, 1).expect("1x1 cell per page");
        let mut alloc: TileAtlasAllocator<u64> = TileAtlasAllocator::new(layout, 4, 60);

        let o0 = alloc.allocate_or_evict(10).expect("page 0");
        alloc.advance_frame();
        let o1 = alloc.allocate_or_evict(20).expect("page 1");
        alloc.advance_frame();
        let o2 = alloc.allocate_or_evict(30).expect("page 2");
        alloc.advance_frame();
        let o3 = alloc.allocate_or_evict(40).expect("page 3");
        assert_eq!(alloc.page_count(), 4);

        alloc.advance_frame();
        assert!(alloc.release(&30).is_some());
        assert!(alloc.touch(&10).is_some());

        let trim = alloc.set_max_pages_and_evict(2);
        assert_eq!(
            trim.evicted_pages,
            vec![o2.location.page_id, o1.location.page_id]
        );
        assert_eq!(trim.evicted_keys, vec![20]);
        assert_eq!(alloc.page_count(), 2);
        assert!(alloc.locate(&10).is_some());
        assert!(alloc.locate(&40).is_some());
        assert!(alloc.locate(&20).is_none());
        assert_eq!(
            alloc.page_ids(),
            vec![o0.location.page_id, o3.location.page_id]
        );
    }

    #[test]
    fn clear_page_zero_has_zero_staging_byte_len() {
        let clear = PendingTileUploadData::ClearPageZero;
        assert_eq!(clear.byte_len(), 0);
        assert!(clear.is_clear());

        let bytes = PendingTileUploadData::Bytes(vec![1, 2, 3, 4]);
        assert_eq!(bytes.byte_len(), 4);
        assert!(!bytes.is_clear());
    }

    #[test]
    fn oneshot_staging_defer_generation_waits_full_frames_in_flight() {
        let mut queue: DeferredDestroyQueue<&str> = DeferredDestroyQueue::new();
        let frames_in_flight = 2u32;

        let frame0_index = 0u64;
        queue.defer(
            frame0_index.saturating_add(1),
            frames_in_flight,
            "frame0-oneshot",
        );

        let mut reclaimed = Vec::new();
        queue.drain_ready_with(2, |buf| reclaimed.push(buf));
        assert!(reclaimed.is_empty());
        assert_eq!(queue.len(), 1);

        queue.drain_ready_with(3, |buf| reclaimed.push(buf));
        assert_eq!(reclaimed, vec!["frame0-oneshot"]);
        assert!(queue.is_empty());
    }
    #[test]
    fn thumbnail128_preset_geometry_capacity_and_default_preserved() {
        assert_eq!(
            TileAtlasPagePreset::default(),
            TileAtlasPagePreset::Standard2080
        );
        assert!(TileAtlasPagePreset::Standard2080.uses_halo_uv());
        assert!(TileAtlasPagePreset::Large4160.uses_halo_uv());

        let thumb = TileAtlasPagePreset::Thumbnail128;
        assert_eq!(thumb.tile_px(), 128);
        assert_eq!(thumb.halo_px(), 0);
        assert_eq!(thumb.cell_px(), 128);
        assert_eq!(thumb.grid_dim(), 16);
        assert_eq!(thumb.cells_per_page(), 256);
        assert!(!thumb.uses_halo_uv());

        let layout = thumb.to_layout();
        assert_eq!(layout.tile_px, 128);
        assert_eq!(layout.halo_px, 0);
        assert_eq!(layout.cell_px(), 128);
        assert_eq!(layout.grid_dim, 16);
        assert_eq!(layout.cells_per_page(), 256);
        assert_eq!(layout.page_px(), 2048);
        assert_eq!(layout.cell_byte_len(), 128 * 128 * 4);
        assert_eq!(layout.page_vram_bytes(), 2048 * 2048 * 4);
        assert!(!layout.uses_halo_uv());

        let mut alloc: TileAtlasAllocator<u32> = TileAtlasAllocator::new(layout, 1, 60);
        for key in 0..256u32 {
            let outcome = alloc.allocate_or_evict(key).expect("allocate cell");
            assert_eq!(outcome.location.page_id, 0);
            assert_eq!(outcome.location.cell_index, key);
            assert_eq!(outcome.created_page, key == 0);
            assert_eq!(outcome.evicted, None);
        }
        assert_eq!(alloc.page_count(), 1);
        assert_eq!(alloc.resident_count(), 256);
        assert_eq!(layout.cell_origin(255), Some((15 * 128, 15 * 128)));
        assert_eq!(layout.cell_origin(256), None);

        let uv0 = layout.cell_uv_bounds(0).expect("cell 0 uv");
        assert!((uv0[0] - 0.0).abs() < 1e-6);
        assert!((uv0[1] - 0.0).abs() < 1e-6);
        assert!((uv0[2] - 128.0 / 2048.0).abs() < 1e-6);
        assert!((uv0[3] - 128.0 / 2048.0).abs() < 1e-6);

        let uv255 = layout.cell_uv_bounds(255).expect("cell 255 uv");
        assert!((uv255[0] - 15.0 * 128.0 / 2048.0).abs() < 1e-6);
        assert!((uv255[1] - 15.0 * 128.0 / 2048.0).abs() < 1e-6);
        assert!((uv255[2] - 1.0).abs() < 1e-6);
        assert!((uv255[3] - 1.0).abs() < 1e-6);
    }

    #[test]
    fn page_image_usage_omits_storage_bit_for_non_blit_pages() {
        let (unorm_usage, unorm_flags) = tile_atlas_page_image_usage(false, false);
        assert!(unorm_usage.contains(vk::ImageUsageFlags::SAMPLED));
        assert!(unorm_usage.contains(vk::ImageUsageFlags::TRANSFER_DST));
        assert!(!unorm_usage.contains(vk::ImageUsageFlags::STORAGE));
        assert_eq!(unorm_flags, vk::ImageCreateFlags::empty());

        let (srgb_usage, srgb_flags) = tile_atlas_page_image_usage(true, false);
        assert!(!srgb_usage.contains(vk::ImageUsageFlags::STORAGE));
        assert_eq!(srgb_flags, vk::ImageCreateFlags::empty());

        let (blit_unorm_usage, blit_unorm_flags) = tile_atlas_page_image_usage(false, true);
        assert!(blit_unorm_usage.contains(vk::ImageUsageFlags::STORAGE));
        assert_eq!(blit_unorm_flags, vk::ImageCreateFlags::empty());

        let (blit_srgb_usage, blit_srgb_flags) = tile_atlas_page_image_usage(true, true);
        assert!(blit_srgb_usage.contains(vk::ImageUsageFlags::STORAGE));
        assert!(blit_srgb_flags.contains(vk::ImageCreateFlags::MUTABLE_FORMAT));
        assert!(blit_srgb_flags.contains(vk::ImageCreateFlags::EXTENDED_USAGE));
    }

    #[test]
    fn sampling_filter_guard_rejects_narrow_halo_with_lanczos3_and_allows_safe_combos() {
        for halo_px in 0..MIN_LANCZOS3_HALO_PX {
            assert!(
                validate_tile_sampling_filter(halo_px, true, ExternalTextureFilter::Lanczos3)
                    .is_err(),
                "halo_px={halo_px} with halo_uv=true and Lanczos3 must be rejected"
            );
            assert!(
                validate_tile_sampling_filter(halo_px, false, ExternalTextureFilter::Lanczos3)
                    .is_ok(),
                "halo_uv=false enables half-texel clamp and must be allowed"
            );
            assert!(
                validate_tile_sampling_filter(halo_px, true, ExternalTextureFilter::Bilinear)
                    .is_ok()
            );
        }
        assert!(validate_tile_sampling_filter(3, true, ExternalTextureFilter::Lanczos3).is_ok());
        assert!(validate_tile_sampling_filter(4, true, ExternalTextureFilter::Lanczos3).is_ok());

        let thumb = TileAtlasLayout::from_preset(TileAtlasPagePreset::Thumbnail128);
        assert!(
            thumb
                .validate_sampling_filter(true, ExternalTextureFilter::Lanczos3)
                .is_err()
        );
        assert!(
            thumb
                .validate_sampling_filter(false, ExternalTextureFilter::Lanczos3)
                .is_ok()
        );
        let std_layout = TileAtlasLayout::from_preset(TileAtlasPagePreset::Standard2080);
        assert!(
            std_layout
                .validate_sampling_filter(true, ExternalTextureFilter::Lanczos3)
                .is_ok()
        );
    }

    #[test]
    fn reclaim_all_empty_pages_destroys_zero_occupancy_pages_immediately() {
        let layout = TileAtlasLayout::from_preset(TileAtlasPagePreset::Standard2080);
        let mut alloc = TileAtlasAllocator::new(layout, 4, 1_000);
        alloc.advance_frame();
        let cap = layout.cells_per_page();
        for k in 0u64..u64::from(cap) {
            let _ = alloc.allocate_or_evict(k).expect("fill page 0");
        }
        let extra = alloc
            .allocate_or_evict(u64::from(cap))
            .expect("allocate on page 1");
        let page1_id = extra.location.page_id;
        assert_eq!(alloc.page_count(), 2);
        assert!(alloc.release(&u64::from(cap)).is_some());
        assert_eq!(alloc.page_count(), 2);
        assert!(alloc.reclaim_cold_pages().is_empty());
        let reclaimed = alloc.reclaim_all_empty_pages();
        assert_eq!(reclaimed, vec![page1_id]);
        assert_eq!(alloc.page_count(), 1);
        assert!(alloc.reclaim_all_empty_pages().is_empty());
    }

    #[test]
    fn tile_atlas_blit_push_is_32_bytes() {
        assert_eq!(core::mem::size_of::<TileAtlasBlitPush>(), 32);
        assert_eq!(core::mem::offset_of!(TileAtlasBlitPush, dst_x), 0);
        assert_eq!(core::mem::offset_of!(TileAtlasBlitPush, dst_y), 4);
        assert_eq!(core::mem::offset_of!(TileAtlasBlitPush, tile_px), 8);
        assert_eq!(core::mem::offset_of!(TileAtlasBlitPush, halo_px), 12);
        assert_eq!(core::mem::offset_of!(TileAtlasBlitPush, flags), 16);
        assert_eq!(core::mem::offset_of!(TileAtlasBlitPush, content_width), 20);
        assert_eq!(core::mem::offset_of!(TileAtlasBlitPush, content_height), 24);
    }

    #[test]
    fn clamp_blit_content_size_clamps_to_tile_bounds() {
        assert_eq!(clamp_blit_content_size(128, 39, 128), (128, 39));
        assert_eq!(clamp_blit_content_size(0, 0, 128), (1, 1));
        assert_eq!(clamp_blit_content_size(256, 300, 128), (128, 128));
        assert_eq!(clamp_blit_content_size(0, 50, 64), (1, 50));
    }

    #[test]
    fn compute_tile_blit_flags_avoids_srgb_double_encoding() {
        assert_eq!(
            compute_tile_blit_flags(false, true, vk::Format::R8G8B8A8_SRGB, false),
            TILE_BLIT_FLAG_ENCODE_SRGB
        );
        assert_eq!(
            compute_tile_blit_flags(false, false, vk::Format::R8G8B8A8_SRGB, false),
            TILE_BLIT_FLAG_ENCODE_SRGB
        );
        assert_eq!(
            compute_tile_blit_flags(false, true, vk::Format::R8G8B8A8_UNORM, false),
            TILE_BLIT_FLAG_ENCODE_SRGB
        );
        assert_eq!(
            compute_tile_blit_flags(false, false, vk::Format::R8G8B8A8_UNORM, false),
            0
        );
        assert_eq!(
            compute_tile_blit_flags(true, false, vk::Format::R8G8B8A8_UNORM, false),
            TILE_BLIT_FLAG_IS_DEPTH
        );
        assert_eq!(
            compute_tile_blit_flags(true, false, vk::Format::R8G8B8A8_SRGB, false),
            TILE_BLIT_FLAG_IS_DEPTH | TILE_BLIT_FLAG_ENCODE_SRGB
        );
        assert_eq!(
            compute_tile_blit_flags(false, true, vk::Format::R8G8B8A8_SRGB, true),
            0
        );
        assert_eq!(
            compute_tile_blit_flags(false, false, vk::Format::R8G8B8A8_SRGB, true),
            0
        );
        assert_eq!(
            compute_tile_blit_flags(true, false, vk::Format::R8G8B8A8_SRGB, true),
            TILE_BLIT_FLAG_IS_DEPTH
        );
    }

    #[test]
    fn page_size_for_cell_saturates_instead_of_overflowing() {
        assert_eq!(
            TileAtlasPagePreset::Thumbnail128.page_size_for_cell(u32::MAX),
            u32::MAX
        );
        assert_eq!(
            TileAtlasPagePreset::Standard2080.page_size_for_cell(520),
            2080
        );
    }
}
