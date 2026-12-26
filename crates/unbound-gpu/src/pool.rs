use crate::quarantine::{EpochQuarantine, QuarantinedBlock};
use crate::tlsf::{
    AllocError, HEADER_SIZE, Tlsf, TlsfBlockSegment, TlsfBlockState, TlsfStats,
    TlsfTopologySnapshot,
};

#[repr(C)]
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct PoolHandle {
    pub index: u32,
    pub generation: u32,
}

impl PoolHandle {
    pub const INVALID: Self = Self {
        index: u32::MAX,
        generation: 0,
    };

    #[must_use]
    pub const fn is_valid(self) -> bool {
        self.index != u32::MAX
    }
}

#[derive(Copy, Clone, Debug, Default)]
struct Slot {
    offset: u32,
    len: u32,
    capacity: u32,
    generation: u32,
    state: u8,
    last_frame: u32,
}

const STATE_FREE: u8 = 0;
const STATE_LIVE: u8 = 1;
const STATE_PENDING: u8 = 2;

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct ScatterPatch {
    pub dst_offset: u32,
    pub len: u32,
    pub patch_index: u32,
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct PoolStats {
    pub live_slots: u32,
    pub pending_slots: u32,
    pub free_slots: u32,
    pub capacity_bytes: u32,
    pub live_bytes: u32,
    pub uploads_this_frame: u32,
    pub bytes_uploaded_this_frame: u32,
    pub allocs_this_frame: u32,
    pub total_uploaded_bytes: u64,
}

pub struct PersistentPool {
    tlsf: Tlsf,
    slots: Vec<Slot>,
    free_indices: Vec<u32>,
    quarantine: EpochQuarantine,
    reclaim_buffer: Vec<QuarantinedBlock>,
    pending_epoch: u64,
    patches: Vec<ScatterPatch>,
    stats: PoolStats,
    current_frame: u32,
    topology_generation: u64,
}

impl core::fmt::Debug for PersistentPool {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("PersistentPool")
            .field("capacity", &self.tlsf.capacity())
            .field("slots", &self.slots.len())
            .field("stats", &self.stats)
            .finish()
    }
}

impl PersistentPool {
    #[must_use]
    pub fn new(capacity: usize) -> Self {
        assert!(capacity >= 4096, "pool too small");
        let cap = capacity as u32;
        Self {
            tlsf: Tlsf::new(capacity),
            slots: Vec::with_capacity(1024),
            free_indices: Vec::new(),
            quarantine: EpochQuarantine::new(0),
            reclaim_buffer: Vec::with_capacity(64),
            pending_epoch: 0,
            patches: Vec::with_capacity(256),
            stats: PoolStats {
                capacity_bytes: cap,
                ..Default::default()
            },
            current_frame: 0,
            topology_generation: 0,
        }
    }

    #[must_use]
    pub fn capacity(&self) -> u32 {
        self.tlsf.capacity()
    }

    pub fn begin_frame(&mut self, timeline_epoch: u64, frame_slot: u32) {
        self.current_frame = frame_slot;
        self.stats.uploads_this_frame = 0;
        self.stats.bytes_uploaded_this_frame = 0;
        self.stats.allocs_this_frame = 0;
        self.patches.clear();
        self.pending_epoch = timeline_epoch;
    }

    #[must_use]
    pub fn current_epoch(&self) -> u64 {
        self.pending_epoch
    }

    #[must_use]
    pub fn patches(&self) -> &[ScatterPatch] {
        &self.patches
    }

    pub fn allocate(&mut self, size: u32) -> Result<PoolHandle, AllocError> {
        let offset = self.tlsf.allocate_aligned(size, 64)?;
        let capacity = self.tlsf.usable_size(offset);
        let index = match self.free_indices.pop() {
            Some(i) => {
                let slot = &mut self.slots[i as usize];
                slot.offset = offset;
                slot.len = size;
                slot.capacity = capacity;
                slot.state = STATE_LIVE;
                slot.last_frame = self.current_frame;
                i
            }
            None => {
                let Ok(i) = u32::try_from(self.slots.len()) else {
                    let _ = self.tlsf.deallocate(offset);
                    return Err(AllocError::TooLarge {
                        request: size,
                        capacity: self.tlsf.capacity(),
                    });
                };
                self.slots.push(Slot {
                    offset,
                    len: size,
                    capacity,
                    generation: 0,
                    state: STATE_LIVE,
                    last_frame: self.current_frame,
                });
                i
            }
        };
        self.stats.live_slots += 1;
        self.stats.live_bytes += size;
        self.stats.allocs_this_frame += 1;
        self.topology_generation = self.topology_generation.wrapping_add(1);
        Ok(PoolHandle {
            index,
            generation: self.slots[index as usize].generation,
        })
    }

    #[must_use]
    pub fn offset_of(&self, handle: PoolHandle) -> Option<u32> {
        let slot = self.slots.get(handle.index as usize)?;
        (slot.state == STATE_LIVE && slot.generation == handle.generation).then_some(slot.offset)
    }

    #[must_use]
    pub fn capacity_of(&self, handle: PoolHandle) -> Option<u32> {
        let slot = self.slots.get(handle.index as usize)?;
        (slot.state == STATE_LIVE && slot.generation == handle.generation).then_some(slot.capacity)
    }

    pub fn mark_dirty(&mut self, handle: PoolHandle, offset: u32, len: u32) -> bool {
        let Some(base) = self.offset_of(handle) else {
            return false;
        };
        if offset + len > self.slots[handle.index as usize].capacity {
            return false;
        }
        let patch_index = self.patches.len() as u32;
        self.patches.push(ScatterPatch {
            dst_offset: base + offset,
            len,
            patch_index,
        });
        self.stats.uploads_this_frame += 1;
        self.stats.bytes_uploaded_this_frame += len;
        self.stats.total_uploaded_bytes += u64::from(len);
        true
    }

    pub fn grow(
        &mut self,
        handle: PoolHandle,
        new_size: u32,
        epoch: u64,
    ) -> Result<PoolHandle, AllocError> {
        let Some(capacity) = self.capacity_of(handle) else {
            return Err(AllocError::TooLarge {
                request: new_size,
                capacity: 0,
            });
        };
        if new_size <= capacity {
            let old_len = self.slots[handle.index as usize].len;
            self.slots[handle.index as usize].len = new_size;
            if new_size >= old_len {
                self.stats.live_bytes += new_size - old_len;
            } else {
                self.stats.live_bytes = self.stats.live_bytes.saturating_sub(old_len - new_size);
            }
            return Ok(handle);
        }
        let new_handle = self.allocate(new_size)?;
        self.free(handle, epoch);
        Ok(new_handle)
    }

    pub fn ensure_capacity(
        &mut self,
        handle: PoolHandle,
        count: u64,
        stride: u64,
        epoch: u64,
    ) -> Result<(PoolHandle, u32), AllocError> {
        let stride = stride.max(1);
        let capacity = self.capacity_of(handle).unwrap_or(0);
        let needed = count.saturating_mul(stride).max(stride);
        if needed <= u64::from(capacity) {
            return Ok((handle, capacity));
        }
        let mut new_cap = u64::from(capacity).max(4096);
        while new_cap < needed {
            new_cap = new_cap.saturating_mul(2);
        }
        let new_handle = self.grow(handle, new_cap as u32, epoch)?;
        let new_capacity = self.capacity_of(new_handle).unwrap_or(new_cap as u32);
        Ok((new_handle, new_capacity))
    }

    pub fn free(&mut self, handle: PoolHandle, epoch: u64) {
        let Some(slot) = self.slots.get_mut(handle.index as usize) else {
            return;
        };
        if slot.state != STATE_LIVE || slot.generation != handle.generation {
            return;
        }
        slot.state = STATE_PENDING;
        slot.generation = slot.generation.wrapping_add(1);
        let block = QuarantinedBlock {
            payload: slot.offset,
            size: slot.capacity,
            frame_slot: self.current_frame,
        };
        self.stats.live_slots -= 1;
        self.stats.live_bytes = self.stats.live_bytes.saturating_sub(slot.len);
        self.stats.pending_slots += 1;
        self.quarantine.defer(epoch, block);
        self.topology_generation = self.topology_generation.wrapping_add(1);
    }

    pub fn reclaim(&mut self, completed_epoch: u64) -> usize {
        self.reclaim_buffer.clear();
        let mut buf = core::mem::take(&mut self.reclaim_buffer);
        self.quarantine.reclaim_into(completed_epoch, &mut buf);

        let mut released = 0;
        for block in buf.drain(..) {
            if let Some(idx) = self
                .slots
                .iter()
                .position(|s| s.state == STATE_PENDING && s.offset == block.payload)
            {
                self.slots[idx].state = STATE_FREE;
                self.slots[idx].len = 0;
                self.slots[idx].capacity = 0;
                self.free_indices.push(idx as u32);
                self.stats.pending_slots = self.stats.pending_slots.saturating_sub(1);
                self.stats.free_slots += 1;
                released += 1;
            }
            let _ = self.tlsf.deallocate(block.payload);
        }
        self.reclaim_buffer = buf;
        if released > 0 {
            self.topology_generation = self.topology_generation.wrapping_add(1);
        }
        released
    }

    #[must_use]
    pub fn stats(&self) -> PoolStats {
        self.stats
    }

    #[must_use]
    pub fn tlsf_stats(&mut self) -> TlsfStats {
        self.tlsf.stats()
    }

    #[must_use]
    pub fn parked_blocks(&self) -> usize {
        self.quarantine.parked()
    }

    #[must_use]
    pub fn quarantined_bytes(&self) -> u64 {
        self.quarantine.parked_bytes()
    }

    #[must_use]
    pub fn quarantine_dropped(&self) -> u64 {
        self.quarantine.dropped()
    }

    #[must_use]
    pub const fn topology_generation(&self) -> u64 {
        self.topology_generation
    }

    pub fn export_topology_into(&self, out: &mut TlsfTopologySnapshot) {
        out.segments.clear();

        let mut quarantined_payloads: Vec<u32> = if self.quarantine.parked() > 0 {
            let mut payloads = Vec::with_capacity(self.quarantine.parked());
            for block in self.quarantine.iter_parked() {
                payloads.push(block.payload);
            }
            payloads.sort_unstable();
            payloads
        } else {
            Vec::new()
        };
        quarantined_payloads.dedup();

        let mut used_bytes = 0u64;
        let mut quarantined_bytes = 0u64;
        let mut free_bytes = 0u64;
        let mut largest_free_bytes = 0u64;
        let mut block_count = 0u32;
        let mut free_block_count = 0u32;

        self.tlsf.for_each_block(|offset, size, is_free| {
            block_count = block_count.saturating_add(1);
            let size_u64 = u64::from(size);
            let state = if is_free {
                free_block_count = free_block_count.saturating_add(1);
                free_bytes = free_bytes.saturating_add(size_u64);
                if size_u64 > largest_free_bytes {
                    largest_free_bytes = size_u64;
                }
                TlsfBlockState::Free
            } else {
                let payload_offset = offset.saturating_add(HEADER_SIZE);
                if !quarantined_payloads.is_empty()
                    && quarantined_payloads.binary_search(&payload_offset).is_ok()
                {
                    quarantined_bytes = quarantined_bytes.saturating_add(size_u64);
                    TlsfBlockState::Quarantined
                } else {
                    used_bytes = used_bytes.saturating_add(size_u64);
                    TlsfBlockState::Allocated
                }
            };
            out.segments.push(TlsfBlockSegment {
                offset,
                size,
                state,
            });
        });

        let fragmentation_ratio = if free_bytes == 0 {
            0.0
        } else {
            (1.0 - (largest_free_bytes as f32 / free_bytes as f32)).clamp(0.0, 1.0)
        };

        out.generation = self.topology_generation;
        out.capacity_bytes = u64::from(self.tlsf.capacity());
        out.used_bytes = used_bytes;
        out.quarantined_bytes = quarantined_bytes;
        out.free_bytes = free_bytes;
        out.largest_free_bytes = largest_free_bytes;
        out.block_count = block_count;
        out.free_block_count = free_block_count;
        out.fragmentation_ratio = fragmentation_ratio;
    }

    pub fn reset(&mut self) {
        self.tlsf.reset();
        self.slots.clear();
        self.free_indices.clear();
        self.quarantine.clear();
        self.patches.clear();
        self.stats = PoolStats {
            capacity_bytes: self.tlsf.capacity(),
            ..Default::default()
        };
        self.topology_generation = self.topology_generation.wrapping_add(1);
    }

    #[must_use]
    pub fn is_live(&self, handle: PoolHandle) -> bool {
        self.offset_of(handle).is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn allocate_returns_aligned_distinct_blocks() {
        let mut p = PersistentPool::new(1 << 20);
        let a = p.allocate(64).unwrap();
        let b = p.allocate(64).unwrap();
        let oa = p.offset_of(a).unwrap();
        let ob = p.offset_of(b).unwrap();
        assert_eq!(oa % 64, 0);
        assert_eq!(ob % 64, 0);
        assert_ne!(oa, ob);
        assert!(p.is_live(a) && p.is_live(b));
    }

    #[test]
    fn stale_handle_is_rejected_after_free_and_reuse() {
        let mut p = PersistentPool::new(1 << 16);
        let a = p.allocate(64).unwrap();
        p.free(a, 1);
        p.reclaim(1);
        assert!(!p.is_live(a));
        let b = p.allocate(64).unwrap();
        assert_eq!(a.index, b.index, "index should be recycled");
        assert_ne!(a.generation, b.generation);
        assert!(!p.is_live(a));
        assert!(p.is_live(b));
    }

    #[test]
    fn memory_is_not_reused_before_the_epoch_completes() {
        let mut p = PersistentPool::new(1 << 16);
        let a = p.allocate(8192).unwrap();
        let base = p.offset_of(a).unwrap();
        p.free(a, 7);
        assert_eq!(p.reclaim(6), 0);
        assert_eq!(p.parked_blocks(), 1);
        let b = p.allocate(8192);
        if let Ok(b) = b {
            assert_ne!(p.offset_of(b).unwrap(), base);
        }
        assert_eq!(p.reclaim(7), 1);
        assert_eq!(p.parked_blocks(), 0);
    }

    #[test]
    fn grow_within_capacity_keeps_the_handle() {
        let mut p = PersistentPool::new(1 << 16);
        let a = p.allocate(128).unwrap();
        let cap = p.capacity_of(a).unwrap();
        let same = p.grow(a, cap, 1).unwrap();
        assert_eq!(same, a);
        assert!(p.is_live(a));
    }

    #[test]
    fn grow_beyond_capacity_moves_and_quarantines() {
        let mut p = PersistentPool::new(1 << 16);
        let a = p.allocate(64).unwrap();
        let old_off = p.offset_of(a).unwrap();
        let b = p.grow(a, 8192, 3).unwrap();
        assert_ne!(a, b);
        assert!(!p.is_live(a), "old handle must be dead");
        assert!(p.is_live(b));
        assert_ne!(p.offset_of(b).unwrap(), old_off);
        assert_eq!(p.parked_blocks(), 1);
        p.reclaim(3);
        assert_eq!(p.parked_blocks(), 0);
    }

    #[test]
    fn steady_state_frames_upload_nothing() {
        let mut p = PersistentPool::new(1 << 20);
        let handles: Vec<_> = (0..256).map(|_| p.allocate(64).unwrap()).collect();

        p.begin_frame(1, 0);
        for h in &handles {
            assert!(p.mark_dirty(*h, 0, 64));
        }
        assert_eq!(p.stats().bytes_uploaded_this_frame, 256 * 64);

        p.begin_frame(2, 1);
        assert_eq!(p.stats().uploads_this_frame, 0);
        assert_eq!(p.stats().bytes_uploaded_this_frame, 0);
        assert_eq!(p.stats().allocs_this_frame, 0);
        assert!(p.patches().is_empty());

        p.begin_frame(3, 2);
        assert!(p.mark_dirty(handles[0], 0, 64));
        assert_eq!(p.stats().bytes_uploaded_this_frame, 64);
    }

    #[test]
    fn mark_dirty_bounds_checks() {
        let mut p = PersistentPool::new(1 << 16);
        let a = p.allocate(64).unwrap();
        let cap = p.capacity_of(a).unwrap();
        assert!(p.mark_dirty(a, 0, cap));
        assert!(!p.mark_dirty(a, 0, cap + 64));
        let mut stale = a;
        stale.generation = stale.generation.wrapping_add(1);
        assert!(!p.mark_dirty(stale, 0, 8));
    }

    #[test]
    fn exhausted_pool_reports_oom_without_corrupting() {
        let mut p = PersistentPool::new(4096);
        let mut n = 0;
        while p.allocate(256).is_ok() {
            n += 1;
            assert!(n < 100);
        }
        assert!(n > 0);
        assert_eq!(p.stats().live_slots, n);
    }

    #[test]
    fn reset_invalidates_everything() {
        let mut p = PersistentPool::new(1 << 16);
        let a = p.allocate(128).unwrap();
        p.free(a, 1);
        p.reset();
        assert!(!p.is_live(a));
        assert_eq!(p.stats().live_slots, 0);
        assert_eq!(p.capacity(), 1 << 16);
        assert!(p.allocate(1 << 15).is_ok());
    }

    #[test]
    fn stats_track_live_and_pending_slots() {
        let mut p = PersistentPool::new(1 << 16);
        let a = p.allocate(100).unwrap();
        let b = p.allocate(100).unwrap();
        assert_eq!(p.stats().live_slots, 2);
        p.free(a, 1);
        assert_eq!(p.stats().live_slots, 1);
        assert_eq!(p.stats().pending_slots, 1);
        p.reclaim(1);
        assert_eq!(p.stats().pending_slots, 0);
        assert_eq!(p.stats().free_slots, 1);
        assert!(p.is_live(b));
    }

    #[test]
    fn capacity_is_measured_in_bytes_not_elements() {
        const STRIDE: u64 = 64;
        let mut p = PersistentPool::new(1 << 20);
        let prim = p.allocate(64 * 1024).unwrap();
        let transform = p.allocate(16 * 1024).unwrap();
        let clip = p.allocate(16 * 1024).unwrap();
        let payload = p.allocate(16 * 1024).unwrap();

        let (prim, prim_bytes) = p
            .ensure_capacity(prim, 2_000, STRIDE, 0)
            .expect("grow the primitive block");
        assert!(
            u64::from(prim_bytes) >= 2_000 * STRIDE,
            "the block must hold 2 000 elements of {STRIDE} bytes, got {prim_bytes}"
        );

        let prim_offset = p.offset_of(prim).unwrap();
        let write_end = prim_offset as u64 + 2_000 * STRIDE;
        for (name, handle) in [
            ("transform", transform),
            ("clip", clip),
            ("payload", payload),
        ] {
            let offset = u64::from(p.offset_of(handle).unwrap());
            assert!(
                offset < prim_offset as u64 || offset >= write_end,
                "the {name} array at {offset} lies inside the primitive write range \
                 [{prim_offset}, {write_end})"
            );
        }
    }

    #[test]
    fn ensure_capacity_is_a_no_op_when_the_block_already_fits() {
        let mut p = PersistentPool::new(1 << 20);
        let prim = p.allocate(64 * 1024).unwrap();
        let before = p.offset_of(prim).unwrap();
        let (after, bytes) = p.ensure_capacity(prim, 100, 64, 0).unwrap();
        assert_eq!(
            before,
            p.offset_of(after).unwrap(),
            "the block must not move"
        );
        assert!(u64::from(bytes) >= 100 * 64);
    }

    #[test]
    fn a_retired_block_comes_back_after_its_epoch() {
        let mut p = PersistentPool::new(1 << 20);
        p.begin_frame(1, 0);
        let epoch = p.current_epoch();
        assert_eq!(epoch, 1);
        let block = p.allocate(4096).unwrap();
        let grown = p.ensure_capacity(block, 100_000, 1, epoch).unwrap().0;
        assert_ne!(grown, block, "the block must have moved");
        assert_eq!(p.parked_blocks(), 1, "the old block must be quarantined");
        assert_eq!(p.reclaim(0), 0);
        assert_eq!(p.parked_blocks(), 1);
        assert_eq!(p.reclaim(1), 1);
        assert_eq!(p.parked_blocks(), 0, "the block must be back in the pool");
    }

    #[test]
    fn in_place_grow_updates_live_bytes_accurately() {
        let mut p = PersistentPool::new(1 << 20);
        let h = p.allocate(80).unwrap();
        assert_eq!(p.stats().live_bytes, 80);
        let h2 = p.grow(h, 100, 0).unwrap();
        assert_eq!(h, h2);
        assert_eq!(p.stats().live_bytes, 100);
        p.free(h2, 0);
        assert_eq!(p.stats().live_bytes, 0);
    }

    #[test]
    fn export_topology_into_tracks_allocated_quarantined_and_free_states() {
        let mut p = PersistentPool::new(64 * 1024);
        let mut snap = TlsfTopologySnapshot::default();
        assert_eq!(p.topology_generation(), 0);

        p.export_topology_into(&mut snap);
        assert_eq!(snap.generation, 0);
        assert_eq!(snap.capacity_bytes, 64 * 1024);
        assert_eq!(snap.used_bytes, 0);
        assert_eq!(snap.quarantined_bytes, 0);
        assert_eq!(snap.free_bytes, 64 * 1024);
        assert_eq!(snap.largest_free_bytes, 64 * 1024);
        assert_eq!(snap.block_count, 1);
        assert_eq!(snap.free_block_count, 1);
        assert_eq!(snap.fragmentation_ratio, 0.0);

        let a = p.allocate(4096).expect("alloc a");
        let b = p.allocate(8192).expect("alloc b");
        let c = p.allocate(4096).expect("alloc c");
        let gen_after_alloc = p.topology_generation();
        assert_eq!(gen_after_alloc, 3);

        p.free(b, 5);
        assert_eq!(p.topology_generation(), gen_after_alloc + 1);
        assert!(p.quarantined_bytes() >= 8192);

        p.export_topology_into(&mut snap);
        assert_eq!(snap.generation, p.topology_generation());
        assert_eq!(
            snap.used_bytes + snap.quarantined_bytes + snap.free_bytes,
            snap.capacity_bytes
        );
        assert!(snap.used_bytes > 0);
        assert!(snap.quarantined_bytes >= 8192);
        assert!(
            snap.segments
                .iter()
                .any(|seg| seg.state == TlsfBlockState::Quarantined)
        );
        assert!(
            snap.segments
                .iter()
                .any(|seg| seg.state == TlsfBlockState::Allocated)
        );
        assert!(
            snap.segments
                .iter()
                .any(|seg| seg.state == TlsfBlockState::Free)
        );

        let buckets = snap.project_buckets(16);
        assert_eq!(buckets.len(), 16);
        assert!(buckets.iter().any(|cell| cell.quarantined_ratio > 0.0));

        assert_eq!(p.reclaim(5), 1);
        assert_eq!(p.quarantined_bytes(), 0);
        p.export_topology_into(&mut snap);
        assert_eq!(snap.quarantined_bytes, 0);
        assert!(snap.free_block_count >= 2);
        assert!(snap.fragmentation_ratio > 0.0);
        assert!(snap.largest_free_bytes < snap.free_bytes);

        p.free(a, 6);
        p.free(c, 6);
        assert_eq!(p.reclaim(6), 2);
        p.export_topology_into(&mut snap);
        assert_eq!(snap.used_bytes, 0);
        assert_eq!(snap.quarantined_bytes, 0);
        assert_eq!(snap.free_bytes, snap.capacity_bytes);
        assert_eq!(snap.largest_free_bytes, snap.capacity_bytes);
        assert_eq!(snap.fragmentation_ratio, 0.0);
    }
}
