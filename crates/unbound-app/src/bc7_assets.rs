use std::cell::RefCell;
use std::collections::VecDeque;

use rustc_hash::{FxHashMap, FxHashSet};
use unbound_asset::{
    AssetError, AssetId, AtlasAllocation, AtlasPageId, CompressedTexturePayload,
    CompressedTextureRoute, CompressedUploadQueue, DEFAULT_COMPRESSED_ATLAS_THRESHOLD,
    HybridMultiPageAtlasAllocator, UploadPacingBudget, route_compressed_texture,
};
use unbound_gpu::device::{CompressedTextureBackend, CompressedTextureCapabilities};
use unbound_gpu::pipeline::{EXTERNAL_TEXTURE_BASE, EXTERNAL_TEXTURE_SLOTS};
use unbound_math::{Rect, Vec2};
use unbound_widgets::ResolvedImage;

use crate::DirtyFlags;
use crate::assets::{AssetResidency, ContentHash128, ContentHasher128};

pub(crate) const BC7_ATLAS_PAGE_VRAM_BYTES: u64 = 2048 * 2048;

fn hash_bc7_payload(payload: &CompressedTexturePayload) -> ContentHash128 {
    let (stored_w, stored_h) = payload.stored_content_size();
    let mut h = ContentHasher128::new(b"bc7-unorm-v1");
    h.write_u32(payload.width());
    h.write_u32(payload.height());
    h.write_u32(payload.logical_width());
    h.write_u32(payload.logical_height());
    h.write_u32(stored_w);
    h.write_u32(stored_h);
    h.write_bool(payload.pre_rotated_cw90());
    h.write_bytes(payload.bytes());
    h.finish()
}

pub const DEFAULT_BC7_VRAM_BUDGET_BYTES: u64 = 128 * 1024 * 1024;

pub const DEFAULT_BC7_COLD_PAGE_RETAIN_FRAMES: u64 = 60;

const FALLBACK_PAGE_SLOT_COUNT: u32 = EXTERNAL_TEXTURE_SLOTS / 2;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Bc7GpuOp {
    CreateAtlasPage {
        page_id: AtlasPageId,
    },
    UploadAtlasRegion {
        page_id: AtlasPageId,
        x: u32,
        y: u32,
        width: u32,
        height: u32,
        bytes: Vec<u8>,
    },
    DestroyAtlasPage {
        page_id: AtlasPageId,
    },
    UploadStandalone {
        asset_id: AssetId,
        width: u32,
        height: u32,
        bytes: Vec<u8>,
    },
    DestroyStandalone {
        asset_id: AssetId,
        slot: u32,
    },
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum Bc7PageSlotState {
    Pending,
    Ready(u32),
    Failed,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum CompressedAssetState {
    Missing,
    Queued,
    PendingGpu,
    Ready,
    Evicted,
    Failed,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum Bc7EntryStorage {
    Queued,
    Atlas(AtlasAllocation),
    Standalone { slot: Option<u32> },
    Evicted,
    Failed,
}

#[derive(Clone, Debug)]
struct Bc7Entry {
    width: u32,
    height: u32,
    logical_width: u32,
    logical_height: u32,
    stored_content_width: u32,
    stored_content_height: u32,
    pre_rotated_cw90: bool,
    vram_bytes: u64,
    storage: Bc7EntryStorage,
    content_key: Option<ContentHash128>,
    last_used_frame: u64,
}

#[derive(Clone, Debug)]
struct Bc7ContentEntry {
    owner_id: AssetId,
    storage: Bc7EntryStorage,
    vram_bytes: u64,
    ref_count: usize,
    zero_ref_since: Option<u64>,
    holders: Vec<AssetId>,
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) struct Bc7PoolPackingItem {
    pub(crate) asset_id: AssetId,
    pub(crate) x: u32,
    pub(crate) y: u32,
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) uv_bounds: [f32; 4],
    pub(crate) vram_bytes: u64,
}

#[derive(Debug)]
pub(crate) struct Bc7AssetPool {
    capabilities: CompressedTextureCapabilities,
    gpu_backed: bool,
    vram_budget_bytes: u64,
    upload_pacing: UploadPacingBudget,
    atlas_threshold_px: u32,
    allocator: HybridMultiPageAtlasAllocator,
    upload_queue: CompressedUploadQueue,
    entries: FxHashMap<AssetId, Bc7Entry>,
    page_slots: FxHashMap<AtlasPageId, Bc7PageSlotState>,
    cold_page_retain_frames: u64,
    empty_page_since: FxHashMap<AtlasPageId, u64>,
    pending_ops: Vec<Bc7GpuOp>,
    current_frame: u64,
    vram_bytes: u64,
    standalone_vram_bytes: u64,
    zero_ref_retain_frames: u64,
    content_cache: FxHashMap<ContentHash128, Bc7ContentEntry>,
    pending_standalone_uploads: FxHashMap<AssetId, VecDeque<ContentHash128>>,
    uploads_this_frame: usize,
    eviction_count: u64,
    dirty: bool,
    view_touched: RefCell<FxHashSet<AssetId>>,
    explicit_touched: RefCell<FxHashSet<AssetId>>,
    uploaded_this_frame: FxHashSet<AssetId>,
    next_fallback_standalone_offset: u32,
    newly_ready: Vec<AssetId>,
}

impl Default for Bc7AssetPool {
    fn default() -> Self {
        Self::new()
    }
}

impl Bc7AssetPool {
    #[must_use]
    pub(crate) fn new() -> Self {
        Self {
            capabilities: CompressedTextureCapabilities {
                supports_bc7: false,
                active_backend: CompressedTextureBackend::Rgba8Fallback,
            },
            gpu_backed: false,
            vram_budget_bytes: DEFAULT_BC7_VRAM_BUDGET_BYTES,
            upload_pacing: UploadPacingBudget::default(),
            atlas_threshold_px: DEFAULT_COMPRESSED_ATLAS_THRESHOLD,
            allocator: HybridMultiPageAtlasAllocator::new(),
            upload_queue: CompressedUploadQueue::default(),
            entries: FxHashMap::default(),
            page_slots: FxHashMap::default(),
            cold_page_retain_frames: DEFAULT_BC7_COLD_PAGE_RETAIN_FRAMES,
            empty_page_since: FxHashMap::default(),
            pending_ops: Vec::new(),
            current_frame: 0,
            vram_bytes: 0,
            standalone_vram_bytes: 0,
            zero_ref_retain_frames: DEFAULT_BC7_COLD_PAGE_RETAIN_FRAMES,
            content_cache: FxHashMap::default(),
            pending_standalone_uploads: FxHashMap::default(),
            uploads_this_frame: 0,
            eviction_count: 0,
            dirty: false,
            view_touched: RefCell::new(FxHashSet::default()),
            explicit_touched: RefCell::new(FxHashSet::default()),
            uploaded_this_frame: FxHashSet::default(),
            next_fallback_standalone_offset: 0,
            newly_ready: Vec::new(),
        }
    }

    pub(crate) fn set_capabilities(&mut self, caps: CompressedTextureCapabilities) {
        self.capabilities = caps;
    }

    pub(crate) fn set_gpu_backed(&mut self, gpu_backed: bool) {
        self.gpu_backed = gpu_backed;
    }

    #[must_use]
    pub(crate) const fn capabilities(&self) -> CompressedTextureCapabilities {
        self.capabilities
    }

    pub(crate) fn set_vram_budget_bytes(&mut self, budget_bytes: u64) {
        self.vram_budget_bytes = budget_bytes;
        if self.physical_vram_bytes() > budget_bytes || self.vram_bytes > budget_bytes {
            self.dirty = true;
        }
    }

    pub(crate) fn set_zero_ref_retain_frames(&mut self, frames: u64) {
        self.zero_ref_retain_frames = frames;
        if frames == 0 {
            self.reclaim_expired_zero_ref_entries();
        }
    }

    #[must_use]
    pub(crate) const fn vram_budget_bytes(&self) -> u64 {
        self.vram_budget_bytes
    }

    pub(crate) fn set_upload_pacing(&mut self, budget: UploadPacingBudget) {
        self.upload_pacing = budget;
    }

    #[must_use]
    pub(crate) const fn upload_pacing(&self) -> UploadPacingBudget {
        self.upload_pacing
    }

    pub(crate) fn set_atlas_threshold(&mut self, threshold_px: u32) {
        self.atlas_threshold_px = threshold_px;
    }

    pub(crate) fn set_cold_page_retain_frames(&mut self, frames: u64) {
        self.cold_page_retain_frames = frames;
    }

    #[must_use]
    pub(crate) const fn cold_page_retain_frames(&self) -> u64 {
        self.cold_page_retain_frames
    }

    pub(crate) fn submit_for(
        &mut self,
        id: AssetId,
        payload: CompressedTexturePayload,
    ) -> Result<AssetId, AssetError> {
        let width = payload.width();
        let height = payload.height();
        let logical_width = payload.logical_width();
        let logical_height = payload.logical_height();
        let (stored_content_width, stored_content_height) = payload.stored_content_size();
        let pre_rotated_cw90 = payload.pre_rotated_cw90();
        let content_key = hash_bc7_payload(&payload);

        if self.content_cache.contains_key(&content_key) {
            let _ = self.upload_queue.cancel(id);
            let already_same_key = self
                .entries
                .get(&id)
                .is_some_and(|e| e.content_key == Some(content_key));
            if !already_same_key {
                self.detach_entry_from_content(id);
            }
            if let Some(shared) = self.content_cache.get_mut(&content_key) {
                if !shared.holders.contains(&id) {
                    shared.holders.push(id);
                    shared.ref_count = shared.ref_count.saturating_add(1);
                }
                shared.zero_ref_since = None;
                let storage = shared.storage;
                let is_ready = match storage {
                    Bc7EntryStorage::Atlas(alloc) => matches!(
                        self.page_slots.get(&alloc.page),
                        Some(Bc7PageSlotState::Ready(_))
                    ),
                    Bc7EntryStorage::Standalone { slot: Some(_) } => true,
                    _ => false,
                };
                self.entries.insert(
                    id,
                    Bc7Entry {
                        width,
                        height,
                        logical_width,
                        logical_height,
                        stored_content_width,
                        stored_content_height,
                        pre_rotated_cw90,
                        vram_bytes: 0,
                        storage,
                        content_key: Some(content_key),
                        last_used_frame: self.current_frame,
                    },
                );
                if is_ready {
                    self.newly_ready.push(id);
                }
                self.dirty = true;
                return Ok(id);
            }
        }

        self.upload_queue.enqueue(id, payload)?;

        match self.entries.get_mut(&id) {
            Some(entry) => {
                if !matches!(
                    entry.storage,
                    Bc7EntryStorage::Atlas(_) | Bc7EntryStorage::Standalone { .. }
                ) {
                    entry.width = width;
                    entry.height = height;
                    entry.logical_width = logical_width;
                    entry.logical_height = logical_height;
                    entry.stored_content_width = stored_content_width;
                    entry.stored_content_height = stored_content_height;
                    entry.pre_rotated_cw90 = pre_rotated_cw90;
                    entry.storage = Bc7EntryStorage::Queued;
                    entry.content_key = None;
                }
            }
            None => {
                self.entries.insert(
                    id,
                    Bc7Entry {
                        width,
                        height,
                        logical_width,
                        logical_height,
                        stored_content_width,
                        stored_content_height,
                        pre_rotated_cw90,
                        vram_bytes: 0,
                        storage: Bc7EntryStorage::Queued,
                        content_key: None,
                        last_used_frame: self.current_frame,
                    },
                );
            }
        }
        self.dirty = true;
        Ok(id)
    }

    pub(crate) fn release_asset(&mut self, id: AssetId) -> bool {
        let cancelled_queued = self.upload_queue.cancel(id);
        if !self.entries.contains_key(&id) {
            return cancelled_queued;
        }
        self.detach_entry_from_content(id);
        if let Some(entry) = self.entries.get_mut(&id) {
            entry.storage = Bc7EntryStorage::Evicted;
            entry.vram_bytes = 0;
            entry.content_key = None;
        }
        self.dirty = true;
        true
    }

    pub(crate) fn cancel_upload(&mut self, id: AssetId) -> bool {
        if !self.upload_queue.cancel(id) {
            return false;
        }
        if let Some(entry) = self.entries.get_mut(&id) {
            if entry.storage == Bc7EntryStorage::Queued {
                entry.storage = Bc7EntryStorage::Evicted;
            }
        }
        self.dirty = true;
        true
    }

    pub(crate) fn touch_explicit(&self, id: AssetId) {
        self.explicit_touched.borrow_mut().insert(id);
    }

    pub(crate) fn begin_view_pass(&mut self) {
        self.view_touched.borrow_mut().clear();
    }

    pub(crate) fn poll_frame(&mut self) -> DirtyFlags {
        self.current_frame = self.current_frame.wrapping_add(1).max(1);
        self.uploads_this_frame = 0;
        self.uploaded_this_frame.clear();

        self.reclaim_expired_zero_ref_entries();

        let batch = self.upload_queue.drain_batch(self.upload_pacing);
        for item in batch.items {
            let id = item.id;
            let payload = item.payload;
            let width = payload.width();
            let height = payload.height();
            let logical_width = payload.logical_width();
            let logical_height = payload.logical_height();
            let (stored_content_width, stored_content_height) = payload.stored_content_size();
            let pre_rotated_cw90 = payload.pre_rotated_cw90();
            let entry_vram = payload.vram_bytes();
            let content_key = hash_bc7_payload(&payload);

            self.detach_entry_from_content(id);

            if let Some(shared) = self.content_cache.get_mut(&content_key) {
                if !shared.holders.contains(&id) {
                    shared.holders.push(id);
                    shared.ref_count = shared.ref_count.saturating_add(1);
                }
                shared.zero_ref_since = None;
                let storage = shared.storage;
                let is_ready = match storage {
                    Bc7EntryStorage::Atlas(alloc) => matches!(
                        self.page_slots.get(&alloc.page),
                        Some(Bc7PageSlotState::Ready(_))
                    ),
                    Bc7EntryStorage::Standalone { slot: Some(_) } => true,
                    _ => false,
                };
                self.entries.insert(
                    id,
                    Bc7Entry {
                        width,
                        height,
                        logical_width,
                        logical_height,
                        stored_content_width,
                        stored_content_height,
                        pre_rotated_cw90,
                        vram_bytes: 0,
                        storage,
                        content_key: Some(content_key),
                        last_used_frame: self.current_frame,
                    },
                );
                self.uploaded_this_frame.insert(id);
                if is_ready {
                    self.newly_ready.push(id);
                }
                self.dirty = true;
                continue;
            }

            match route_compressed_texture(width, height, self.atlas_threshold_px) {
                CompressedTextureRoute::AtlasPage => match self.allocator.allocate(width, height) {
                    Ok((alloc, created_page)) => {
                        self.empty_page_since.remove(&alloc.page);
                        if created_page {
                            self.pending_ops.push(Bc7GpuOp::CreateAtlasPage {
                                page_id: alloc.page,
                            });
                            let initial_state = if self.gpu_backed || self.capabilities.supports_bc7
                            {
                                Bc7PageSlotState::Pending
                            } else {
                                Bc7PageSlotState::Ready(
                                    self.allocate_fallback_page_slot(alloc.page),
                                )
                            };
                            self.page_slots.insert(alloc.page, initial_state);
                        }
                        self.pending_ops.push(Bc7GpuOp::UploadAtlasRegion {
                            page_id: alloc.page,
                            x: alloc.x,
                            y: alloc.y,
                            width,
                            height,
                            bytes: payload.into_bytes(),
                        });
                        let storage = Bc7EntryStorage::Atlas(alloc);
                        self.entries.insert(
                            id,
                            Bc7Entry {
                                width,
                                height,
                                logical_width,
                                logical_height,
                                stored_content_width,
                                stored_content_height,
                                pre_rotated_cw90,
                                vram_bytes: entry_vram,
                                storage,
                                content_key: Some(content_key),
                                last_used_frame: self.current_frame,
                            },
                        );
                        self.content_cache.insert(
                            content_key,
                            Bc7ContentEntry {
                                owner_id: id,
                                storage,
                                vram_bytes: entry_vram,
                                ref_count: 1,
                                zero_ref_since: None,
                                holders: vec![id],
                            },
                        );
                        self.vram_bytes = self.vram_bytes.saturating_add(entry_vram);
                        self.uploaded_this_frame.insert(id);
                        self.uploads_this_frame += 1;
                        if matches!(
                            self.page_slots.get(&alloc.page),
                            Some(Bc7PageSlotState::Ready(_))
                        ) {
                            self.newly_ready.push(id);
                        }
                        self.dirty = true;
                    }
                    Err(_) => {
                        self.entries.insert(
                            id,
                            Bc7Entry {
                                width,
                                height,
                                logical_width,
                                logical_height,
                                stored_content_width,
                                stored_content_height,
                                pre_rotated_cw90,
                                vram_bytes: 0,
                                storage: Bc7EntryStorage::Failed,
                                content_key: None,
                                last_used_frame: self.current_frame,
                            },
                        );
                        self.dirty = true;
                    }
                },
                CompressedTextureRoute::ExternalStandalone => {
                    let initial_slot = if self.gpu_backed || self.capabilities.supports_bc7 {
                        None
                    } else {
                        Some(self.allocate_fallback_standalone_slot())
                    };
                    self.pending_ops.push(Bc7GpuOp::UploadStandalone {
                        asset_id: id,
                        width,
                        height,
                        bytes: payload.into_bytes(),
                    });
                    if initial_slot.is_none() {
                        self.pending_standalone_uploads
                            .entry(id)
                            .or_default()
                            .push_back(content_key);
                    }
                    let storage = Bc7EntryStorage::Standalone { slot: initial_slot };
                    self.entries.insert(
                        id,
                        Bc7Entry {
                            width,
                            height,
                            logical_width,
                            logical_height,
                            stored_content_width,
                            stored_content_height,
                            pre_rotated_cw90,
                            vram_bytes: entry_vram,
                            storage,
                            content_key: Some(content_key),
                            last_used_frame: self.current_frame,
                        },
                    );
                    self.content_cache.insert(
                        content_key,
                        Bc7ContentEntry {
                            owner_id: id,
                            storage,
                            vram_bytes: entry_vram,
                            ref_count: 1,
                            zero_ref_since: None,
                            holders: vec![id],
                        },
                    );
                    self.vram_bytes = self.vram_bytes.saturating_add(entry_vram);
                    self.standalone_vram_bytes =
                        self.standalone_vram_bytes.saturating_add(entry_vram);
                    self.uploaded_this_frame.insert(id);
                    self.uploads_this_frame += 1;
                    if initial_slot.is_some() {
                        self.newly_ready.push(id);
                    }
                    self.dirty = true;
                }
            }
        }

        let mut expired_pages: Vec<AtlasPageId> = self
            .empty_page_since
            .iter()
            .filter_map(|(&page_id, &since_frame)| {
                if self.allocator.is_page_empty(page_id)
                    && self.current_frame.saturating_sub(since_frame)
                        >= self.cold_page_retain_frames
                {
                    Some(page_id)
                } else {
                    None
                }
            })
            .collect();
        expired_pages.sort_unstable_by_key(|page_id| page_id.0);
        for page_id in expired_pages {
            self.empty_page_since.remove(&page_id);
            let _ = self.allocator.remove_empty_page(page_id);
            self.page_slots.remove(&page_id);
            self.pending_ops
                .push(Bc7GpuOp::DestroyAtlasPage { page_id });
            self.dirty = true;
        }

        if core::mem::take(&mut self.dirty) {
            DirtyFlags::PAINT
        } else {
            DirtyFlags::NONE
        }
    }

    pub(crate) fn finish_frame_lru(&mut self) -> bool {
        let mut protected = FxHashSet::default();
        protected.extend(self.view_touched.borrow().iter().copied());
        protected.extend(self.explicit_touched.borrow().iter().copied());
        protected.extend(self.uploaded_this_frame.iter().copied());
        self.explicit_touched.borrow_mut().clear();

        for &id in &protected {
            if let Some(entry) = self.entries.get_mut(&id) {
                if matches!(
                    entry.storage,
                    Bc7EntryStorage::Atlas(_) | Bc7EntryStorage::Standalone { .. }
                ) {
                    entry.last_used_frame = self.current_frame;
                }
            }
        }

        if self.physical_vram_bytes() <= self.vram_budget_bytes
            && self.vram_bytes <= self.vram_budget_bytes
        {
            return false;
        }

        let mut evicted_any = false;

        let mut zero_ref_candidates: Vec<(u64, u128, ContentHash128)> = self
            .content_cache
            .iter()
            .filter_map(|(&key, entry)| {
                (entry.ref_count == 0).then_some((entry.zero_ref_since.unwrap_or(0), key.0, key))
            })
            .collect();
        zero_ref_candidates.sort_unstable();
        for (_, _, key) in zero_ref_candidates {
            if !self.is_over_budget_for_eviction() {
                break;
            }
            if self.destroy_content_entry(key) > 0 {
                evicted_any = true;
            }
        }

        if !self.is_over_budget_for_eviction() {
            return evicted_any;
        }

        let mut candidates: Vec<(u64, u32, ContentHash128)> = self
            .content_cache
            .iter()
            .filter_map(|(&key, shared)| {
                if shared.ref_count == 0 {
                    return None;
                }
                if shared.holders.iter().any(|h| protected.contains(h)) {
                    return None;
                }
                let latest_used = shared
                    .holders
                    .iter()
                    .filter_map(|h| self.entries.get(h).map(|e| e.last_used_frame))
                    .max()
                    .unwrap_or(0);
                Some((latest_used, shared.owner_id.raw(), key))
            })
            .collect();
        candidates.sort_unstable();

        for (_, _, key) in candidates {
            if !self.is_over_budget_for_eviction() {
                break;
            }
            let evicted_holders = self.destroy_content_entry(key);
            if evicted_holders > 0 {
                self.eviction_count = self.eviction_count.saturating_add(evicted_holders as u64);
                self.dirty = true;
                evicted_any = true;
            }
        }

        evicted_any
    }

    #[inline]
    fn occupied_page_count(&self) -> usize {
        self.allocator
            .active_page_count()
            .saturating_sub(self.empty_page_since.len())
    }

    #[inline]
    fn budget_pressure_vram_bytes(&self) -> u64 {
        (self.occupied_page_count() as u64)
            .saturating_mul(BC7_ATLAS_PAGE_VRAM_BYTES)
            .saturating_add(self.standalone_vram_bytes)
    }

    #[inline]
    fn is_over_budget_for_eviction(&self) -> bool {
        self.budget_pressure_vram_bytes() > self.vram_budget_bytes
            || self.vram_bytes > self.vram_budget_bytes
    }

    fn reclaim_expired_zero_ref_entries(&mut self) {
        let mut expired: Vec<(u64, u128, ContentHash128)> = self
            .content_cache
            .iter()
            .filter_map(|(&key, entry)| {
                if entry.ref_count == 0
                    && entry.zero_ref_since.is_some_and(|since| {
                        self.current_frame.saturating_sub(since) >= self.zero_ref_retain_frames
                    })
                {
                    Some((entry.zero_ref_since.unwrap_or(0), key.0, key))
                } else {
                    None
                }
            })
            .collect();
        expired.sort_unstable();
        for (_, _, key) in expired {
            let _ = self.destroy_content_entry(key);
        }
    }

    fn detach_entry_from_content(&mut self, id: AssetId) {
        let Some(content_key) = self.entries.get_mut(&id).and_then(|e| e.content_key.take()) else {
            return;
        };
        let mut destroy_now = false;
        if let Some(shared) = self.content_cache.get_mut(&content_key) {
            let prev_len = shared.holders.len();
            shared.holders.retain(|h| *h != id);
            if shared.holders.len() != prev_len {
                shared.ref_count = shared.ref_count.saturating_sub(1);
            }
            if shared.ref_count == 0 {
                if self.zero_ref_retain_frames == 0 {
                    destroy_now = true;
                } else {
                    shared.zero_ref_since = Some(self.current_frame);
                }
            }
        }
        if destroy_now {
            let _ = self.destroy_content_entry(content_key);
        }
    }

    fn destroy_content_entry(&mut self, content_key: ContentHash128) -> usize {
        let Some(shared) = self.content_cache.remove(&content_key) else {
            return 0;
        };
        let evicted_holders = shared.holders.len();
        for holder in shared.holders {
            if let Some(entry) = self.entries.get_mut(&holder) {
                entry.storage = Bc7EntryStorage::Evicted;
                entry.vram_bytes = 0;
                entry.content_key = None;
            }
        }
        self.vram_bytes = self.vram_bytes.saturating_sub(shared.vram_bytes);
        match shared.storage {
            Bc7EntryStorage::Atlas(alloc) => {
                let _ = self.allocator.free(alloc);
                if self.allocator.is_page_empty(alloc.page) {
                    if self.cold_page_retain_frames == 0 {
                        let _ = self.allocator.remove_empty_page(alloc.page);
                        self.page_slots.remove(&alloc.page);
                        self.empty_page_since.remove(&alloc.page);
                        self.pending_ops.push(Bc7GpuOp::DestroyAtlasPage {
                            page_id: alloc.page,
                        });
                    } else {
                        self.empty_page_since
                            .entry(alloc.page)
                            .or_insert(self.current_frame);
                    }
                }
            }
            Bc7EntryStorage::Standalone { slot } => {
                self.standalone_vram_bytes =
                    self.standalone_vram_bytes.saturating_sub(shared.vram_bytes);
                if let Some(slot) = slot {
                    self.pending_ops.push(Bc7GpuOp::DestroyStandalone {
                        asset_id: shared.owner_id,
                        slot,
                    });
                }
            }
            Bc7EntryStorage::Queued | Bc7EntryStorage::Evicted | Bc7EntryStorage::Failed => {}
        }
        self.dirty = true;
        evicted_holders
    }

    pub(crate) fn take_ops(&mut self) -> Vec<Bc7GpuOp> {
        core::mem::take(&mut self.pending_ops)
    }

    pub(crate) fn commit_page_slot(&mut self, page_id: AtlasPageId, slot: Result<u32, String>) {
        let Some(state) = self.page_slots.get_mut(&page_id) else {
            return;
        };
        match slot {
            Ok(bound_slot) => {
                let was_ready = matches!(*state, Bc7PageSlotState::Ready(_));
                *state = Bc7PageSlotState::Ready(bound_slot);
                if !was_ready {
                    for (&id, entry) in &self.entries {
                        if matches!(entry.storage, Bc7EntryStorage::Atlas(alloc) if alloc.page == page_id)
                        {
                            self.newly_ready.push(id);
                        }
                    }
                }
            }
            Err(_) => {
                *state = Bc7PageSlotState::Failed;
                self.empty_page_since.remove(&page_id);
                let _ = self.allocator.remove_page(page_id);
                let failed_keys: Vec<ContentHash128> = self
                    .content_cache
                    .iter()
                    .filter_map(|(&key, shared)| {
                        matches!(shared.storage, Bc7EntryStorage::Atlas(alloc) if alloc.page == page_id)
                            .then_some(key)
                    })
                    .collect();
                for key in failed_keys {
                    if let Some(shared) = self.content_cache.remove(&key) {
                        self.vram_bytes = self.vram_bytes.saturating_sub(shared.vram_bytes);
                        for holder in shared.holders {
                            if let Some(entry) = self.entries.get_mut(&holder) {
                                entry.vram_bytes = 0;
                                entry.storage = Bc7EntryStorage::Failed;
                                entry.content_key = None;
                            }
                        }
                    }
                }
            }
        }
        self.dirty = true;
    }

    pub(crate) fn commit_standalone_slot(&mut self, asset_id: AssetId, slot: Result<u32, String>) {
        let queued_key = if let Some(queue) = self.pending_standalone_uploads.get_mut(&asset_id) {
            let key = queue.pop_front();
            if queue.is_empty() {
                self.pending_standalone_uploads.remove(&asset_id);
            }
            key
        } else {
            None
        };
        let from_pending_queue = queued_key.is_some();
        let content_key = queued_key.or_else(|| {
            self.entries
                .get(&asset_id)
                .and_then(|entry| entry.content_key)
        });
        let Some(content_key) = content_key else {
            return;
        };
        match slot {
            Ok(bound_slot) => {
                let Some(shared) = self.content_cache.get_mut(&content_key) else {
                    if from_pending_queue {
                        self.pending_ops.push(Bc7GpuOp::DestroyStandalone {
                            asset_id,
                            slot: bound_slot,
                        });
                        self.dirty = true;
                    }
                    return;
                };
                if shared.owner_id != asset_id
                    || !matches!(shared.storage, Bc7EntryStorage::Standalone { .. })
                {
                    if from_pending_queue {
                        self.pending_ops.push(Bc7GpuOp::DestroyStandalone {
                            asset_id,
                            slot: bound_slot,
                        });
                        self.dirty = true;
                    }
                    return;
                }
                let was_ready = matches!(
                    shared.storage,
                    Bc7EntryStorage::Standalone { slot: Some(_) }
                );
                shared.storage = Bc7EntryStorage::Standalone {
                    slot: Some(bound_slot),
                };
                for &holder in &shared.holders {
                    if let Some(entry) = self.entries.get_mut(&holder) {
                        entry.storage = Bc7EntryStorage::Standalone {
                            slot: Some(bound_slot),
                        };
                        if !was_ready {
                            self.newly_ready.push(holder);
                        }
                    }
                }
            }
            Err(_) => {
                let is_matching_owner = self.content_cache.get(&content_key).is_some_and(|s| {
                    s.owner_id == asset_id
                        && matches!(s.storage, Bc7EntryStorage::Standalone { .. })
                });
                if !is_matching_owner {
                    return;
                }
                if let Some(shared) = self.content_cache.remove(&content_key) {
                    self.vram_bytes = self.vram_bytes.saturating_sub(shared.vram_bytes);
                    self.standalone_vram_bytes =
                        self.standalone_vram_bytes.saturating_sub(shared.vram_bytes);
                    for holder in shared.holders {
                        if let Some(entry) = self.entries.get_mut(&holder) {
                            entry.vram_bytes = 0;
                            entry.storage = Bc7EntryStorage::Failed;
                            entry.content_key = None;
                        }
                    }
                }
            }
        }
        self.dirty = true;
    }

    pub(crate) fn invalidate_all_pages(&mut self) {
        self.upload_queue.clear();
        self.pending_ops.clear();
        self.allocator.clear();
        self.page_slots.clear();
        self.empty_page_since.clear();
        self.content_cache.clear();
        self.pending_standalone_uploads.clear();
        self.uploaded_this_frame.clear();
        self.newly_ready.clear();
        self.view_touched.borrow_mut().clear();
        self.explicit_touched.borrow_mut().clear();
        self.vram_bytes = 0;
        self.standalone_vram_bytes = 0;
        self.uploads_this_frame = 0;
        for entry in self.entries.values_mut() {
            entry.storage = Bc7EntryStorage::Evicted;
            entry.vram_bytes = 0;
            entry.content_key = None;
        }
        self.dirty = true;
    }

    #[must_use]
    pub(crate) fn resolve(&self, id: AssetId) -> Option<ResolvedImage> {
        let entry = self.entries.get(&id)?;
        match entry.storage {
            Bc7EntryStorage::Atlas(alloc) => {
                let Bc7PageSlotState::Ready(layer) = self.page_slots.get(&alloc.page).copied()?
                else {
                    return None;
                };
                self.view_touched.borrow_mut().insert(id);
                let [u0, v0, u1, v1] = alloc.uv_bounds();
                let u_scale = (entry.stored_content_width as f32) / (alloc.width.max(1) as f32);
                let v_scale = (entry.stored_content_height as f32) / (alloc.height.max(1) as f32);
                Some(ResolvedImage {
                    layer,
                    uv: Rect::new(u0, v0, (u1 - u0) * u_scale, (v1 - v0) * v_scale),
                    size: Vec2::new(entry.logical_width as f32, entry.logical_height as f32),
                    rotate_ccw90: entry.pre_rotated_cw90,
                })
            }
            Bc7EntryStorage::Standalone { slot: Some(layer) } => {
                self.view_touched.borrow_mut().insert(id);
                let u_scale = (entry.stored_content_width as f32) / (entry.width.max(1) as f32);
                let v_scale = (entry.stored_content_height as f32) / (entry.height.max(1) as f32);
                Some(ResolvedImage {
                    layer,
                    uv: Rect::new(0.0, 0.0, u_scale, v_scale),
                    size: Vec2::new(entry.logical_width as f32, entry.logical_height as f32),
                    rotate_ccw90: entry.pre_rotated_cw90,
                })
            }
            Bc7EntryStorage::Queued
            | Bc7EntryStorage::Standalone { slot: None }
            | Bc7EntryStorage::Evicted
            | Bc7EntryStorage::Failed => None,
        }
    }

    #[must_use]
    pub(crate) fn residency(&self, id: AssetId) -> Option<AssetResidency> {
        let entry = self.entries.get(&id)?;
        match entry.storage {
            Bc7EntryStorage::Queued | Bc7EntryStorage::Evicted => Some(AssetResidency::Loading),
            Bc7EntryStorage::Atlas(alloc) => match self.page_slots.get(&alloc.page).copied() {
                Some(Bc7PageSlotState::Ready(layer)) => {
                    let [u0, v0, u1, v1] = alloc.uv_bounds();
                    Some(AssetResidency::Ready {
                        layer,
                        uv: Rect::new(u0, v0, u1 - u0, v1 - v0),
                        size: Vec2::new(alloc.width as f32, alloc.height as f32),
                    })
                }
                Some(Bc7PageSlotState::Pending) | None => Some(AssetResidency::Loading),
                Some(Bc7PageSlotState::Failed) => Some(AssetResidency::Failed),
            },
            Bc7EntryStorage::Standalone { slot: Some(layer) } => Some(AssetResidency::Ready {
                layer,
                uv: Rect::new(0.0, 0.0, 1.0, 1.0),
                size: Vec2::new(entry.width as f32, entry.height as f32),
            }),
            Bc7EntryStorage::Standalone { slot: None } => Some(AssetResidency::Loading),
            Bc7EntryStorage::Failed => Some(AssetResidency::Failed),
        }
    }

    #[must_use]
    pub(crate) fn active_pages(&self) -> usize {
        self.allocator.active_page_count()
    }

    #[must_use]
    pub(crate) const fn vram_bytes(&self) -> u64 {
        self.vram_bytes
    }

    #[must_use]
    pub(crate) fn physical_vram_bytes(&self) -> u64 {
        (self.allocator.active_page_count() as u64)
            .saturating_mul(BC7_ATLAS_PAGE_VRAM_BYTES)
            .saturating_add(self.standalone_vram_bytes)
    }

    #[must_use]
    pub(crate) fn unique_resident_count(&self) -> usize {
        self.content_cache.len()
    }

    #[must_use]
    pub(crate) const fn uploads_this_frame(&self) -> usize {
        self.uploads_this_frame
    }

    #[must_use]
    pub(crate) fn pending_uploads(&self) -> usize {
        self.upload_queue.len()
    }

    #[must_use]
    pub(crate) const fn eviction_count(&self) -> u64 {
        self.eviction_count
    }

    #[must_use]
    pub(crate) const fn fallback_active(&self) -> bool {
        !self.capabilities.supports_bc7
            || matches!(
                self.capabilities.active_backend,
                CompressedTextureBackend::Rgba8Fallback
            )
    }

    #[must_use]
    pub(crate) fn asset_state(&self, id: AssetId) -> CompressedAssetState {
        let Some(entry) = self.entries.get(&id) else {
            return CompressedAssetState::Missing;
        };
        match entry.storage {
            Bc7EntryStorage::Queued => CompressedAssetState::Queued,
            Bc7EntryStorage::Atlas(alloc) => match self.page_slots.get(&alloc.page).copied() {
                Some(Bc7PageSlotState::Ready(_)) => CompressedAssetState::Ready,
                Some(Bc7PageSlotState::Pending) | None => CompressedAssetState::PendingGpu,
                Some(Bc7PageSlotState::Failed) => CompressedAssetState::Failed,
            },
            Bc7EntryStorage::Standalone { slot: Some(_) } => CompressedAssetState::Ready,
            Bc7EntryStorage::Standalone { slot: None } => CompressedAssetState::PendingGpu,
            Bc7EntryStorage::Evicted => CompressedAssetState::Evicted,
            Bc7EntryStorage::Failed => CompressedAssetState::Failed,
        }
    }

    #[must_use]
    pub(crate) fn is_ready(&self, id: AssetId) -> bool {
        self.asset_state(id) == CompressedAssetState::Ready
    }

    pub(crate) fn take_newly_ready(&mut self) -> Vec<AssetId> {
        core::mem::take(&mut self.newly_ready)
    }

    #[must_use]
    pub(crate) fn standalone_asset_by_slot(&self, slot: u32) -> Option<AssetId> {
        self.entries
            .iter()
            .find_map(|(&id, entry)| match entry.storage {
                Bc7EntryStorage::Standalone { slot: Some(s) } if s == slot => Some(id),
                _ => None,
            })
    }

    #[must_use]
    pub(crate) fn page_items_by_slot(&self, slot: u32) -> Vec<Bc7PoolPackingItem> {
        let Some((&page_id, _)) = self
            .page_slots
            .iter()
            .find(|(_, state)| matches!(state, Bc7PageSlotState::Ready(s) if *s == slot))
        else {
            return Vec::new();
        };
        let mut items: Vec<_> = self
            .entries
            .iter()
            .filter_map(|(&id, entry)| match entry.storage {
                Bc7EntryStorage::Atlas(alloc) if alloc.page == page_id => {
                    Some(Bc7PoolPackingItem {
                        asset_id: id,
                        x: alloc.x,
                        y: alloc.y,
                        width: alloc.width,
                        height: alloc.height,
                        uv_bounds: alloc.uv_bounds(),
                        vram_bytes: entry.vram_bytes,
                    })
                }
                _ => None,
            })
            .collect();
        items.sort_by_key(|item| (item.y, item.x, item.asset_id.raw()));
        items
    }

    #[must_use]
    pub(crate) fn is_standalone(&self, id: AssetId) -> bool {
        matches!(
            self.entries.get(&id).map(|e| e.storage),
            Some(Bc7EntryStorage::Standalone { .. })
        )
    }

    fn allocate_fallback_page_slot(&self, page_id: AtlasPageId) -> u32 {
        EXTERNAL_TEXTURE_BASE + (page_id.0 % FALLBACK_PAGE_SLOT_COUNT)
    }

    fn allocate_fallback_standalone_slot(&mut self) -> u32 {
        let base = EXTERNAL_TEXTURE_BASE + FALLBACK_PAGE_SLOT_COUNT;
        let span = EXTERNAL_TEXTURE_SLOTS - FALLBACK_PAGE_SLOT_COUNT;
        let slot = base + (self.next_fallback_standalone_offset % span);
        self.next_fallback_standalone_offset = self.next_fallback_standalone_offset.wrapping_add(1);
        slot
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use unbound_gpu::BC7_MODE6_TRANSPARENT_BLACK;

    fn make_bc7_payload(width: u32, height: u32) -> CompressedTexturePayload {
        let blocks = ((width / 4) as usize) * ((height / 4) as usize);
        let mut bytes = Vec::with_capacity(blocks * 16);
        for _ in 0..blocks {
            bytes.extend_from_slice(&BC7_MODE6_TRANSPARENT_BLACK);
        }
        CompressedTexturePayload::bc7_unorm(width, height, bytes).expect("valid BC7 payload")
    }

    #[test]
    fn empty_page_waits_for_60_frame_cooldown_before_destruction() {
        let mut pool = Bc7AssetPool::new();
        assert_eq!(
            pool.cold_page_retain_frames(),
            DEFAULT_BC7_COLD_PAGE_RETAIN_FRAMES
        );
        pool.set_upload_pacing(UploadPacingBudget::unlimited());

        let id = AssetId(1);
        pool.submit_for(id, make_bc7_payload(256, 256))
            .expect("submit bc7");
        let _ = pool.poll_frame();
        let _ = pool.take_ops();
        assert_eq!(pool.active_pages(), 1);

        pool.set_vram_budget_bytes(0);
        let _ = pool.poll_frame();
        assert!(pool.finish_frame_lru());

        assert_eq!(pool.active_pages(), 1);
        assert!(pool.take_ops().is_empty());

        for _ in 0..59 {
            let _ = pool.poll_frame();
            assert_eq!(pool.active_pages(), 1);
            assert!(pool.take_ops().is_empty());
        }

        let _ = pool.poll_frame();
        assert_eq!(pool.active_pages(), 0);
        assert_eq!(
            pool.take_ops(),
            vec![Bc7GpuOp::DestroyAtlasPage {
                page_id: AtlasPageId(0)
            }]
        );
    }

    #[test]
    fn reallocating_into_cooling_empty_page_cancels_destruction() {
        let mut pool = Bc7AssetPool::new();
        pool.set_upload_pacing(UploadPacingBudget::unlimited());

        let id1 = AssetId(10);
        pool.submit_for(id1, make_bc7_payload(256, 256))
            .expect("submit 1");
        let _ = pool.poll_frame();
        let _ = pool.take_ops();

        pool.set_vram_budget_bytes(0);
        let _ = pool.poll_frame();
        assert!(pool.finish_frame_lru());
        assert_eq!(pool.active_pages(), 1);

        for _ in 0..30 {
            let _ = pool.poll_frame();
        }
        pool.set_vram_budget_bytes(DEFAULT_BC7_VRAM_BUDGET_BYTES);
        let id2 = AssetId(11);
        pool.submit_for(id2, make_bc7_payload(256, 256))
            .expect("submit 2");
        let _ = pool.poll_frame();
        let ops = pool.take_ops();
        assert!(
            !ops.iter()
                .any(|op| matches!(op, Bc7GpuOp::DestroyAtlasPage { .. })),
            "reused page must not be destroyed"
        );

        for _ in 0..60 {
            let _ = pool.poll_frame();
        }
        assert_eq!(pool.active_pages(), 1);
        assert!(
            !pool
                .take_ops()
                .iter()
                .any(|op| matches!(op, Bc7GpuOp::DestroyAtlasPage { .. }))
        );
    }

    #[test]
    fn invalidate_all_pages_clears_empty_page_cooldown_map() {
        let mut pool = Bc7AssetPool::new();
        pool.set_upload_pacing(UploadPacingBudget::unlimited());

        let id = AssetId(20);
        pool.submit_for(id, make_bc7_payload(256, 256))
            .expect("submit");
        let _ = pool.poll_frame();
        pool.set_vram_budget_bytes(0);
        let _ = pool.poll_frame();
        assert!(pool.finish_frame_lru());
        assert!(!pool.empty_page_since.is_empty());

        pool.invalidate_all_pages();
        assert!(pool.empty_page_since.is_empty());
        assert_eq!(pool.active_pages(), 0);
    }

    fn make_bc7_payload_filled(width: u32, height: u32, seed: u8) -> CompressedTexturePayload {
        let blocks = ((width / 4) as usize) * ((height / 4) as usize);
        let mut bytes = Vec::with_capacity(blocks * 16);
        let mut block = BC7_MODE6_TRANSPARENT_BLACK;
        block[15] = seed;
        for _ in 0..blocks {
            bytes.extend_from_slice(&block);
        }
        CompressedTexturePayload::bc7_unorm(width, height, bytes).expect("valid BC7 payload")
    }

    #[test]
    fn bc7_content_dedup_shares_single_upload_and_reclaims_after_release() {
        let mut pool = Bc7AssetPool::new();
        pool.set_upload_pacing(UploadPacingBudget::unlimited());
        pool.set_cold_page_retain_frames(0);
        pool.set_zero_ref_retain_frames(0);

        let payload = make_bc7_payload_filled(256, 256, 0x42);
        pool.submit_for(AssetId(1), payload.clone()).expect("s1");
        pool.submit_for(AssetId(2), payload.clone()).expect("s2");
        let _ = pool.poll_frame();
        assert_eq!(pool.uploads_this_frame(), 1);
        assert_eq!(pool.unique_resident_count(), 1);
        let ops = pool.take_ops();
        let upload_ops = ops
            .iter()
            .filter(|op| matches!(op, Bc7GpuOp::UploadAtlasRegion { .. }))
            .count();
        assert_eq!(upload_ops, 1);

        pool.submit_for(AssetId(3), payload).expect("s3");
        assert!(pool.take_ops().is_empty());
        assert_eq!(pool.resolve(AssetId(1)), pool.resolve(AssetId(2)));
        assert_eq!(pool.resolve(AssetId(1)), pool.resolve(AssetId(3)));
        assert_eq!(pool.unique_resident_count(), 1);

        assert!(pool.release_asset(AssetId(1)));
        assert_eq!(pool.unique_resident_count(), 1);
        assert!(pool.release_asset(AssetId(2)));
        assert_eq!(pool.unique_resident_count(), 1);
        assert!(pool.release_asset(AssetId(3)));
        assert_eq!(pool.unique_resident_count(), 0);
        assert_eq!(pool.active_pages(), 0);
        assert_eq!(pool.physical_vram_bytes(), 0);
    }

    #[test]
    fn bc7_fragmented_pages_trigger_lru_eviction_by_physical_page_bytes() {
        let mut pool = Bc7AssetPool::new();
        pool.set_upload_pacing(UploadPacingBudget::unlimited());
        pool.set_cold_page_retain_frames(0);
        pool.set_zero_ref_retain_frames(0);

        for i in 0..16u32 {
            pool.submit_for(AssetId(100 + i), make_bc7_payload_filled(512, 512, i as u8))
                .expect("submit page0");
        }
        let _ = pool.poll_frame();
        pool.submit_for(AssetId(200), make_bc7_payload_filled(512, 512, 0xEE))
            .expect("submit page1");
        let _ = pool.poll_frame();
        assert_eq!(pool.active_pages(), 2);

        for i in 1..16u32 {
            assert!(pool.release_asset(AssetId(100 + i)));
        }
        assert_eq!(pool.active_pages(), 2);
        assert_eq!(pool.vram_bytes(), 2 * 512 * 512);
        assert_eq!(pool.physical_vram_bytes(), 2 * BC7_ATLAS_PAGE_VRAM_BYTES);

        pool.set_vram_budget_bytes(6 * 1024 * 1024);
        let _ = pool.poll_frame();
        pool.touch_explicit(AssetId(200));
        assert!(
            pool.finish_frame_lru(),
            "fragmented 2-page pool (8 MiB physical) must trigger LRU eviction under 6 MiB budget"
        );
        assert_eq!(pool.active_pages(), 1);
        assert_eq!(pool.physical_vram_bytes(), BC7_ATLAS_PAGE_VRAM_BYTES);
        assert!(pool.resolve(AssetId(200)).is_some());
        assert!(pool.resolve(AssetId(100)).is_none());
    }

    #[test]
    fn standalone_commit_after_releasing_owner_still_readies_shared_holder() {
        let mut pool = Bc7AssetPool::new();
        pool.set_gpu_backed(true);
        pool.set_upload_pacing(UploadPacingBudget::unlimited());
        pool.set_zero_ref_retain_frames(0);

        let payload = make_bc7_payload_filled(1024, 1024, 0x33);
        let owner = AssetId(1);
        let shared = AssetId(2);

        pool.submit_for(owner, payload.clone())
            .expect("submit owner");
        let _ = pool.poll_frame();
        let ops = pool.take_ops();
        assert_eq!(ops.len(), 1);
        assert!(matches!(
            ops[0],
            Bc7GpuOp::UploadStandalone {
                asset_id: AssetId(1),
                width: 1024,
                height: 1024,
                ..
            }
        ));
        assert_eq!(pool.asset_state(owner), CompressedAssetState::PendingGpu);

        pool.submit_for(shared, payload).expect("submit shared");
        assert!(pool.take_ops().is_empty());
        assert_eq!(pool.asset_state(shared), CompressedAssetState::PendingGpu);

        assert!(pool.release_asset(owner));
        assert_eq!(pool.asset_state(owner), CompressedAssetState::Evicted);
        assert!(pool.take_ops().is_empty());

        pool.commit_standalone_slot(owner, Ok(99));
        assert_eq!(pool.asset_state(shared), CompressedAssetState::Ready);
        let resolved = pool.resolve(shared).expect("shared holder must resolve");
        assert_eq!(resolved.layer, 99);
        assert_eq!(pool.take_newly_ready(), vec![shared]);
        assert!(pool.take_ops().is_empty());

        assert!(pool.release_asset(shared));
        assert_eq!(pool.unique_resident_count(), 0);
        assert_eq!(pool.physical_vram_bytes(), 0);
        assert_eq!(
            pool.take_ops(),
            vec![Bc7GpuOp::DestroyStandalone {
                asset_id: owner,
                slot: 99,
            }]
        );
    }

    #[test]
    fn standalone_commit_after_full_release_emits_destroy_standalone() {
        let mut pool = Bc7AssetPool::new();
        pool.set_gpu_backed(true);
        pool.set_upload_pacing(UploadPacingBudget::unlimited());
        pool.set_zero_ref_retain_frames(0);

        let payload = make_bc7_payload_filled(1024, 1024, 0x77);
        let id = AssetId(10);
        pool.submit_for(id, payload).expect("submit standalone");
        let _ = pool.poll_frame();
        let _ = pool.take_ops();

        assert!(pool.release_asset(id));
        assert_eq!(pool.unique_resident_count(), 0);
        assert!(pool.take_ops().is_empty());

        pool.commit_standalone_slot(id, Ok(105));
        assert_eq!(pool.unique_resident_count(), 0);
        assert_eq!(pool.physical_vram_bytes(), 0);
        assert_eq!(
            pool.take_ops(),
            vec![Bc7GpuOp::DestroyStandalone {
                asset_id: id,
                slot: 105,
            }]
        );
    }

    #[test]
    fn standalone_commit_during_zero_ref_retention_destroys_slot_on_expiry() {
        let mut pool = Bc7AssetPool::new();
        pool.set_gpu_backed(true);
        pool.set_upload_pacing(UploadPacingBudget::unlimited());
        pool.set_zero_ref_retain_frames(2);

        let payload = make_bc7_payload_filled(1024, 1024, 0x99);
        let id = AssetId(20);
        pool.submit_for(id, payload).expect("submit standalone");
        let _ = pool.poll_frame();
        let _ = pool.take_ops();

        assert!(pool.release_asset(id));
        pool.commit_standalone_slot(id, Ok(112));
        assert!(pool.take_ops().is_empty());

        let _ = pool.poll_frame();
        assert!(pool.take_ops().is_empty());
        let _ = pool.poll_frame();
        assert_eq!(
            pool.take_ops(),
            vec![Bc7GpuOp::DestroyStandalone {
                asset_id: id,
                slot: 112,
            }]
        );
    }
}
