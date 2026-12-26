use bytemuck::{Pod, Zeroable};

pub const MIN_BLOCK: u32 = 128;

const SL_SHIFT: u32 = 4;
const SL_COUNT: usize = 1 << SL_SHIFT;
const FL_COUNT: usize = 32;

const NONE: u32 = u32::MAX;

#[repr(C)]
#[derive(Copy, Clone, Debug, Default, Pod, Zeroable)]
struct BlockHeader {
    size: u32,
    prev_size: u32,
    next_free: u32,
    prev_free: u32,
    flags: u32,
    _pad: [u32; 11],
}

pub(crate) const HEADER_SIZE: u32 = 64;
const FLAG_FREE: u32 = 1;

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum AllocError {
    OutOfMemory { request: u32, largest_free: u32 },
    TooLarge { request: u32, capacity: u32 },
    InvalidAlignment(usize),
}

impl core::fmt::Display for AllocError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::OutOfMemory {
                request,
                largest_free,
            } => write!(
                f,
                "TLSF out of memory: requested {request}B, largest free block {largest_free}B"
            ),
            Self::TooLarge { request, capacity } => {
                write!(
                    f,
                    "TLSF request {request}B exceeds arena capacity {capacity}B"
                )
            }
            Self::InvalidAlignment(a) => write!(f, "invalid alignment {a}"),
        }
    }
}

impl std::error::Error for AllocError {}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct TlsfStats {
    pub capacity: u32,
    pub allocated: u32,
    pub free: u32,
    pub largest_free: u32,
    pub block_count: u32,
    pub free_block_count: u32,
    pub successful_allocations: u64,
    pub failed_allocations: u64,
}

impl TlsfStats {
    #[must_use]
    pub fn fragmentation(&self) -> f32 {
        if self.free == 0 {
            0.0
        } else {
            1.0 - (self.largest_free as f32 / self.free as f32)
        }
    }

    #[must_use]
    pub fn utilisation(&self) -> f32 {
        if self.capacity == 0 {
            0.0
        } else {
            self.allocated as f32 / self.capacity as f32
        }
    }
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum TlsfBlockState {
    Allocated,
    Quarantined,
    #[default]
    Free,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct TlsfBlockSegment {
    pub offset: u32,
    pub size: u32,
    pub state: TlsfBlockState,
}

#[derive(Copy, Clone, Debug, Default, PartialEq)]
pub struct TlsfBucketCell {
    pub allocated_ratio: f32,
    pub quarantined_ratio: f32,
    pub free_ratio: f32,
    pub dominant_state: TlsfBlockState,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct TlsfTopologySnapshot {
    pub generation: u64,
    pub capacity_bytes: u64,
    pub used_bytes: u64,
    pub quarantined_bytes: u64,
    pub free_bytes: u64,
    pub largest_free_bytes: u64,
    pub block_count: u32,
    pub free_block_count: u32,
    pub fragmentation_ratio: f32,
    pub segments: Vec<TlsfBlockSegment>,
}

impl TlsfTopologySnapshot {
    #[must_use]
    pub fn project_buckets(&self, bucket_count: usize) -> Vec<TlsfBucketCell> {
        if bucket_count == 0 {
            return Vec::new();
        }
        if self.capacity_bytes == 0 || self.segments.is_empty() {
            return vec![
                TlsfBucketCell {
                    allocated_ratio: 0.0,
                    quarantined_ratio: 0.0,
                    free_ratio: 1.0,
                    dominant_state: TlsfBlockState::Free,
                };
                bucket_count
            ];
        }

        let cap = u128::from(self.capacity_bytes);
        let n = bucket_count as u128;
        let denom = cap as f32;
        let mut cells = Vec::with_capacity(bucket_count);
        let mut seg_idx = 0usize;

        for bucket in 0..bucket_count {
            let b_start = (bucket as u128).saturating_mul(cap);
            let b_end = ((bucket + 1) as u128).saturating_mul(cap);
            let mut alloc_w = 0u128;
            let mut quar_w = 0u128;
            let mut free_w = 0u128;

            while seg_idx < self.segments.len() {
                let seg = self.segments[seg_idx];
                let s_start = u128::from(seg.offset).saturating_mul(n);
                let s_end = u128::from(seg.offset)
                    .saturating_add(u128::from(seg.size))
                    .saturating_mul(n);
                if s_end <= b_start {
                    seg_idx += 1;
                    continue;
                }
                if s_start >= b_end {
                    break;
                }
                let overlap_start = s_start.max(b_start);
                let overlap_end = s_end.min(b_end);
                let overlap = overlap_end.saturating_sub(overlap_start);
                match seg.state {
                    TlsfBlockState::Allocated => alloc_w = alloc_w.saturating_add(overlap),
                    TlsfBlockState::Quarantined => quar_w = quar_w.saturating_add(overlap),
                    TlsfBlockState::Free => free_w = free_w.saturating_add(overlap),
                }
                if s_end <= b_end {
                    seg_idx += 1;
                } else {
                    break;
                }
            }

            let allocated_ratio = (alloc_w as f32 / denom).clamp(0.0, 1.0);
            let quarantined_ratio = (quar_w as f32 / denom).clamp(0.0, 1.0);
            let free_ratio = (free_w as f32 / denom).clamp(0.0, 1.0);
            let dominant_state = if alloc_w >= quar_w && alloc_w >= free_w && alloc_w > 0 {
                TlsfBlockState::Allocated
            } else if quar_w >= free_w && quar_w > 0 {
                TlsfBlockState::Quarantined
            } else {
                TlsfBlockState::Free
            };

            cells.push(TlsfBucketCell {
                allocated_ratio,
                quarantined_ratio,
                free_ratio,
                dominant_state,
            });
        }

        cells
    }
}

struct FreeLists {
    fl_bitmap: u32,
    sl_bitmap: [u32; FL_COUNT],
    heads: [[u32; SL_COUNT]; FL_COUNT],
}

impl FreeLists {
    fn new() -> Self {
        Self {
            fl_bitmap: 0,
            sl_bitmap: [0; FL_COUNT],
            heads: [[NONE; SL_COUNT]; FL_COUNT],
        }
    }

    fn clear(&mut self) {
        self.fl_bitmap = 0;
        self.sl_bitmap = [0; FL_COUNT];
        self.heads = [[NONE; SL_COUNT]; FL_COUNT];
    }
}

#[inline]
fn mapping(size: u32) -> (usize, usize) {
    let size = size.max(MIN_BLOCK);
    let fl = 31 - size.leading_zeros();
    let fl_usize = (fl as usize).min(FL_COUNT - 1);
    if fl < SL_SHIFT {
        return (0, (size as usize) & (SL_COUNT - 1));
    }
    let sl = ((size >> (fl - SL_SHIFT)) & (SL_COUNT as u32 - 1)) as usize;
    (fl_usize, sl)
}

#[inline]
const fn align_up(v: u32, a: u32) -> u32 {
    (v + a - 1) & !(a - 1)
}

#[inline]
fn read_header(arena: &[u8], off: u32) -> BlockHeader {
    let start = off as usize;
    *bytemuck::from_bytes::<BlockHeader>(&arena[start..start + HEADER_SIZE as usize])
}

#[inline]
fn write_header(arena: &mut [u8], off: u32, h: BlockHeader) {
    let start = off as usize;
    arena[start..start + HEADER_SIZE as usize].copy_from_slice(bytemuck::bytes_of(&h));
}

#[inline]
fn patch_header(arena: &mut [u8], off: u32, f: impl FnOnce(&mut BlockHeader)) {
    let mut h = read_header(arena, off);
    f(&mut h);
    write_header(arena, off, h);
}

fn list_insert(arena: &mut [u8], lists: &mut FreeLists, off: u32) {
    let h = read_header(arena, off);
    let (fl, sl) = mapping(h.size);
    let head = lists.heads[fl][sl];
    patch_header(arena, off, |b| {
        b.next_free = head;
        b.prev_free = NONE;
        b.flags |= FLAG_FREE;
    });
    if head != NONE {
        patch_header(arena, head, |b| b.prev_free = off);
    }
    lists.heads[fl][sl] = off;
    lists.sl_bitmap[fl] |= 1 << sl;
    lists.fl_bitmap |= 1 << fl;
}

fn list_remove(arena: &mut [u8], lists: &mut FreeLists, off: u32) {
    let h = read_header(arena, off);
    let (fl, sl) = mapping(h.size);
    let (next, prev) = (h.next_free, h.prev_free);

    if prev != NONE {
        patch_header(arena, prev, |b| b.next_free = next);
    } else {
        debug_assert_eq!(lists.heads[fl][sl], off);
        lists.heads[fl][sl] = next;
    }
    if next != NONE {
        patch_header(arena, next, |b| b.prev_free = prev);
    }

    if lists.heads[fl][sl] == NONE {
        lists.sl_bitmap[fl] &= !(1 << sl);
        if lists.sl_bitmap[fl] == 0 {
            lists.fl_bitmap &= !(1 << fl);
        }
    }
}

fn bucket_lower_bound(fl: usize, sl: usize) -> u32 {
    if fl < SL_SHIFT as usize {
        return sl as u32;
    }
    let shift = fl as u32 - SL_SHIFT;
    (1u32 << fl as u32) + ((sl as u32) << shift)
}

fn first_block_at_least(arena: &[u8], head: u32, size: u32) -> Option<u32> {
    let mut off = head;
    while off != NONE {
        let h = read_header(arena, off);
        if h.size >= size {
            return Some(off);
        }
        off = h.next_free;
    }
    None
}

fn list_find(arena: &[u8], lists: &FreeLists, size: u32) -> Option<u32> {
    let (fl, sl) = mapping(size);
    debug_assert!(
        bucket_lower_bound(fl, sl) <= size,
        "the request must not be below its bucket's lower bound"
    );
    if let Some(off) = first_block_at_least(arena, lists.heads[fl][sl], size) {
        return Some(off);
    }
    let sl_map = lists.sl_bitmap[fl] & (!0u32 << (sl + 1));
    if sl_map != 0 {
        let bucket = sl_map.trailing_zeros() as usize;
        let off = lists.heads[fl][bucket];
        return (off != NONE).then_some(off);
    }
    if fl + 1 >= FL_COUNT {
        return None;
    }
    let fl_map = lists.fl_bitmap & (!0u32 << (fl + 1));
    if fl_map == 0 {
        return None;
    }
    let next_fl = fl_map.trailing_zeros() as usize;
    let sl_map = lists.sl_bitmap[next_fl];
    if sl_map == 0 {
        return None;
    }
    let bucket = sl_map.trailing_zeros() as usize;
    let off = lists.heads[next_fl][bucket];
    (off != NONE).then_some(off)
}

fn largest_free(arena: &[u8], lists: &FreeLists) -> u32 {
    if lists.fl_bitmap == 0 {
        return 0;
    }
    let fl = 31 - lists.fl_bitmap.leading_zeros();
    let sl_map = lists.sl_bitmap[fl as usize];
    if sl_map == 0 {
        return 0;
    }
    let sl = 31 - sl_map.leading_zeros();
    let mut off = lists.heads[fl as usize][sl as usize];
    let mut max_size = 0u32;
    while off != NONE {
        let h = read_header(arena, off);
        if h.size > max_size {
            max_size = h.size;
        }
        off = h.next_free;
    }
    max_size
}

fn split_block(arena: &mut [u8], lists: &mut FreeLists, off: u32, want: u32) {
    let h = read_header(arena, off);
    debug_assert!(h.size >= want);
    let rest = h.size - want;
    if rest < MIN_BLOCK {
        return;
    }
    let rest_off = off + want;
    patch_header(arena, off, |b| b.size = want);
    write_header(
        arena,
        rest_off,
        BlockHeader {
            size: rest,
            prev_size: want,
            next_free: NONE,
            prev_free: NONE,
            flags: FLAG_FREE,
            _pad: [0; 11],
        },
    );
    let after = rest_off + rest;
    if (after as usize) < arena.len() {
        patch_header(arena, after, |b| b.prev_size = rest);
    }
    list_insert(arena, lists, rest_off);
}

pub struct Tlsf {
    storage: Vec<u128>,
    len: u32,
    lists: FreeLists,
    stats: TlsfStats,
    topology_generation: u64,
}

impl core::fmt::Debug for Tlsf {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("Tlsf")
            .field("capacity", &self.len)
            .field("stats", &self.stats)
            .field("topology_generation", &self.topology_generation)
            .finish()
    }
}

impl Tlsf {
    #[must_use]
    pub fn new(capacity: usize) -> Self {
        assert!(capacity >= MIN_BLOCK as usize, "arena too small");
        let len = align_up_checked(capacity);
        let mut storage = vec![0u128; (len as usize).div_ceil(16)];
        {
            let bytes: &mut [u8] = bytemuck::cast_slice_mut(&mut storage);
            let bytes = &mut bytes[..len as usize];
            write_header(
                bytes,
                0,
                BlockHeader {
                    size: len,
                    prev_size: 0,
                    next_free: NONE,
                    prev_free: NONE,
                    flags: FLAG_FREE,
                    _pad: [0; 11],
                },
            );
            let mut lists = FreeLists::new();
            list_insert(bytes, &mut lists, 0);
            Self {
                storage,
                len,
                lists,
                stats: TlsfStats {
                    capacity: len,
                    free: len,
                    largest_free: len,
                    block_count: 1,
                    free_block_count: 1,
                    ..Default::default()
                },
                topology_generation: 0,
            }
        }
    }

    #[inline]
    fn bytes(&self) -> &[u8] {
        let all: &[u8] = bytemuck::cast_slice(&self.storage);
        &all[..self.len as usize]
    }

    #[must_use]
    pub fn capacity(&self) -> u32 {
        self.len
    }

    #[must_use]
    pub const fn topology_generation(&self) -> u64 {
        self.topology_generation
    }

    #[must_use]
    pub fn stats(&mut self) -> TlsfStats {
        self.refresh_stats();
        self.stats
    }

    fn refresh_stats(&mut self) {
        let len = self.len;
        let (block_count, free_block_count, free_bytes, largest) = {
            let arena = self.bytes();
            let mut off = 0u32;
            let mut block_count = 0u32;
            let mut free_block_count = 0u32;
            let mut free_bytes = 0u32;
            let mut max_free = 0u32;
            while (off as usize) + HEADER_SIZE as usize <= arena.len() {
                let h = read_header(arena, off);
                if h.size == 0 {
                    break;
                }
                block_count += 1;
                if h.flags & FLAG_FREE != 0 {
                    free_block_count += 1;
                    free_bytes += h.size;
                    if h.size > max_free {
                        max_free = h.size;
                    }
                }
                off += h.size;
            }
            (block_count, free_block_count, free_bytes, max_free)
        };
        self.stats.block_count = block_count;
        self.stats.free_block_count = free_block_count;
        self.stats.free = free_bytes;
        self.stats.allocated = len - free_bytes;
        self.stats.largest_free = largest;
    }

    pub fn allocate(&mut self, size: u32) -> Result<u32, AllocError> {
        self.allocate_aligned(size, 16)
    }

    pub fn allocate_aligned(&mut self, size: u32, align: usize) -> Result<u32, AllocError> {
        if !align.is_power_of_two() {
            self.stats.failed_allocations += 1;
            return Err(AllocError::InvalidAlignment(align));
        }
        if size > self.len {
            self.stats.failed_allocations += 1;
            return Err(AllocError::TooLarge {
                request: size,
                capacity: self.len,
            });
        }
        let len = self.len;
        let align32 = align as u32;
        let slack = if align32 > HEADER_SIZE {
            align32.saturating_add(MIN_BLOCK)
        } else {
            0
        };
        let total =
            align_up(size.saturating_add(HEADER_SIZE).saturating_add(slack), 64).max(MIN_BLOCK);

        let result = {
            let Self { storage, lists, .. } = &mut *self;
            let all: &mut [u8] = bytemuck::cast_slice_mut(storage);
            let arena = &mut all[..len as usize];

            match list_find(arena, lists, total) {
                None => Err(AllocError::OutOfMemory {
                    request: size,
                    largest_free: largest_free(arena, lists),
                }),
                Some(block) => {
                    list_remove(arena, lists, block);
                    patch_header(arena, block, |b| b.flags &= !FLAG_FREE);
                    split_block(arena, lists, block, total);

                    let cur_size = read_header(arena, block).size;
                    let mut payload = block + HEADER_SIZE;

                    if align32 > HEADER_SIZE {
                        let mut aligned = align_up(payload, align32);
                        if aligned > payload {
                            while aligned - HEADER_SIZE - block < MIN_BLOCK {
                                aligned = aligned.saturating_add(align32);
                            }
                        }
                        let lead = aligned - HEADER_SIZE - block;
                        if lead >= MIN_BLOCK && cur_size > lead + MIN_BLOCK {
                            patch_header(arena, block, |b| b.size = lead);
                            let new_block = block + lead;
                            let new_size = cur_size - lead;
                            write_header(
                                arena,
                                new_block,
                                BlockHeader {
                                    size: new_size,
                                    prev_size: lead,
                                    next_free: NONE,
                                    prev_free: NONE,
                                    flags: 0,
                                    _pad: [0; 11],
                                },
                            );
                            let after = new_block + new_size;
                            if (after as usize) < arena.len() {
                                patch_header(arena, after, |b| b.prev_size = new_size);
                            }
                            list_insert(arena, lists, block);
                            payload = new_block + HEADER_SIZE;
                        }
                    }

                    let start = payload as usize;
                    let end = (start + size as usize).min(arena.len());
                    arena[start..end].fill(0);
                    Ok(payload)
                }
            }
        };

        match result {
            Ok(p) => {
                self.stats.successful_allocations += 1;
                self.topology_generation = self.topology_generation.wrapping_add(1);
                Ok(p)
            }
            Err(e) => {
                self.stats.failed_allocations += 1;
                Err(e)
            }
        }
    }

    pub fn deallocate(&mut self, payload: u32) -> bool {
        if payload < HEADER_SIZE || payload as usize >= self.len as usize {
            debug_assert!(false, "deallocate with out-of-range offset {payload}");
            return false;
        }
        let len = self.len;
        let Self { storage, lists, .. } = &mut *self;
        let all: &mut [u8] = bytemuck::cast_slice_mut(storage);
        let arena = &mut all[..len as usize];

        let block = payload - HEADER_SIZE;
        let h = read_header(arena, block);
        if h.flags & FLAG_FREE != 0 {
            debug_assert!(false, "double free of block at {block}");
            return false;
        }

        patch_header(arena, block, |b| b.flags |= FLAG_FREE);
        let mut cur = block;
        let mut cur_size = h.size;

        if h.prev_size != 0 {
            let prev = block - h.prev_size;
            let ph = read_header(arena, prev);
            if ph.flags & FLAG_FREE != 0 {
                list_remove(arena, lists, prev);
                cur = prev;
                cur_size += ph.size;
                patch_header(arena, cur, |b| b.size = cur_size);
            }
        }

        let next = cur + cur_size;
        if (next as usize) + HEADER_SIZE as usize <= arena.len() {
            let nh = read_header(arena, next);
            if nh.size != 0 && nh.flags & FLAG_FREE != 0 {
                list_remove(arena, lists, next);
                cur_size += nh.size;
                patch_header(arena, cur, |b| b.size = cur_size);
            }
        }

        let after = cur + cur_size;
        if (after as usize) < arena.len() {
            patch_header(arena, after, |b| b.prev_size = cur_size);
        }

        list_insert(arena, lists, cur);
        self.topology_generation = self.topology_generation.wrapping_add(1);
        true
    }

    #[must_use]
    pub fn usable_size(&self, payload: u32) -> u32 {
        if payload < HEADER_SIZE || payload as usize >= self.len as usize {
            return 0;
        }
        let arena = self.bytes();
        let h = read_header(arena, payload - HEADER_SIZE);
        h.size.saturating_sub(HEADER_SIZE)
    }

    pub(crate) fn for_each_block(&self, mut f: impl FnMut(u32, u32, bool)) {
        let arena = self.bytes();
        let mut off = 0u32;
        while (off as usize) + HEADER_SIZE as usize <= arena.len() {
            let h = read_header(arena, off);
            if h.size == 0 {
                break;
            }
            f(off, h.size, h.flags & FLAG_FREE != 0);
            off += h.size;
        }
    }

    #[must_use]
    pub fn blocks(&self) -> Vec<(u32, u32, bool)> {
        let mut out = Vec::new();
        self.for_each_block(|off, size, is_free| out.push((off, size, is_free)));
        out
    }

    pub fn reset(&mut self) {
        let len = self.len;
        let successful = self.stats.successful_allocations;
        let failed = self.stats.failed_allocations;
        {
            let Self {
                storage,
                lists,
                stats,
                ..
            } = &mut *self;
            let all: &mut [u8] = bytemuck::cast_slice_mut(storage);
            let arena = &mut all[..len as usize];
            arena.fill(0);
            write_header(
                arena,
                0,
                BlockHeader {
                    size: len,
                    prev_size: 0,
                    next_free: NONE,
                    prev_free: NONE,
                    flags: FLAG_FREE,
                    _pad: [0; 11],
                },
            );
            lists.clear();
            list_insert(arena, lists, 0);
            *stats = TlsfStats {
                capacity: len,
                allocated: 0,
                free: len,
                largest_free: len,
                block_count: 1,
                free_block_count: 1,
                successful_allocations: successful,
                failed_allocations: failed,
            };
        }
        self.topology_generation = self.topology_generation.wrapping_add(1);
    }
}

#[inline]
fn align_up_checked(capacity: usize) -> u32 {
    assert!(
        capacity <= u32::MAX as usize - 16,
        "arena must fit in u32 (4 GiB)"
    );
    align_up(capacity as u32, 16)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn is_aligned(v: u32, align: u32) -> bool {
        v % align == 0
    }

    #[test]
    fn fresh_arena_is_one_free_block() {
        let mut t = Tlsf::new(4096);
        assert_eq!(t.capacity(), 4096);
        let s = t.stats();
        assert_eq!(s.free, 4096);
        assert_eq!(s.block_count, 1);
        assert_eq!(s.fragmentation(), 0.0);
        assert_eq!(t.blocks(), vec![(0, 4096, true)]);
    }

    #[test]
    fn allocate_then_free_returns_to_single_block() {
        let mut t = Tlsf::new(8192);
        let a = t.allocate(1000).unwrap();
        let b = t.allocate(2000).unwrap();
        let c = t.allocate(3000).unwrap();
        assert!(is_aligned(a, 16) && is_aligned(b, 16) && is_aligned(c, 16));
        assert!(t.deallocate(b));
        assert!(t.deallocate(a));
        assert!(t.deallocate(c));
        let s = t.stats();
        assert_eq!(
            s.block_count,
            1,
            "blocks must fully coalesce: {:?}",
            t.blocks()
        );
        assert_eq!(s.free, 8192);
        assert_eq!(s.fragmentation(), 0.0);
    }

    #[test]
    fn allocations_never_overlap() {
        let mut t = Tlsf::new(1 << 20);
        let mut ranges: Vec<(u32, u32)> = Vec::new();
        let mut order: Vec<u32> = Vec::new();
        let mut seed = 0x1234_5678u32;
        for i in 0..500 {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let size = 16 + (seed % 4000);
            match t.allocate(size) {
                Ok(p) => {
                    let end = p + size;
                    for (s, e) in &ranges {
                        assert!(
                            end <= *s || p >= *e,
                            "allocation {i} [{p},{end}) overlaps [{s},{e})"
                        );
                    }
                    ranges.push((p, end));
                    order.push(p);
                }
                Err(_) => break,
            }
        }
        assert!(order.len() > 100, "only {} allocations fit", order.len());
        for (i, p) in order.iter().enumerate() {
            if i % 3 == 0 {
                assert!(t.deallocate(*p));
            }
        }
        let total: u32 = t.blocks().iter().map(|b| b.1).sum();
        assert_eq!(total, 1 << 20, "block chain must tile the arena");
        let mut reused = 0;
        for _ in 0..10 {
            if t.allocate(64).is_ok() {
                reused += 1;
            }
        }
        assert!(reused > 0, "freed holes should accept new allocations");
        assert!(t.stats().largest_free > 0);
    }

    #[test]
    fn alignment_is_respected_for_large_alignments() {
        let mut t = Tlsf::new(64 * 1024);
        let _pad = t.allocate(40).unwrap();
        for align in [32usize, 64, 256, 4096] {
            let p = t.allocate_aligned(256, align).unwrap();
            assert_eq!(p % align as u32, 0, "align {align} -> {p}");
            assert!(t.usable_size(p) >= 256);
        }
    }

    #[test]
    fn oom_is_reported_with_largest_free() {
        let mut t = Tlsf::new(1024);
        let _a = t.allocate(900).unwrap();
        let err = t.allocate(900).unwrap_err();
        match err {
            AllocError::OutOfMemory {
                request,
                largest_free,
            } => {
                assert_eq!(request, 900);
                assert!(largest_free < 900);
            }
            other => panic!("unexpected {other:?}"),
        }
        assert_eq!(t.stats().failed_allocations, 1);
    }

    #[test]
    fn too_large_is_rejected_before_searching() {
        let mut t = Tlsf::new(1024);
        assert!(matches!(t.allocate(4096), Err(AllocError::TooLarge { .. })));
        assert!(matches!(
            t.allocate_aligned(16, 3),
            Err(AllocError::InvalidAlignment(3))
        ));
    }

    #[test]
    fn freed_memory_is_zeroed_on_reuse() {
        let mut t = Tlsf::new(4096);
        let p = t.allocate(64).unwrap();
        {
            let Tlsf { storage, .. } = &mut t;
            let bytes: &mut [u8] = bytemuck::cast_slice_mut(storage);
            bytes[p as usize..p as usize + 64].fill(0xAB);
        }
        assert!(t.deallocate(p));
        let q = t.allocate(64).unwrap();
        let arena = t.bytes();
        assert!(arena[q as usize..q as usize + 64].iter().all(|b| *b == 0));
    }

    #[test]
    fn alternating_free_keeps_fragmentation_bounded() {
        let mut t = Tlsf::new(256 * 1024);
        let ptrs: Vec<u32> = (0..64).map(|_| t.allocate(1024).unwrap()).collect();
        for (i, p) in ptrs.iter().enumerate() {
            if i % 2 == 0 {
                assert!(t.deallocate(*p));
            }
        }
        let s = t.stats();
        assert!(s.fragmentation() > 0.0, "expected holes");
        assert!(
            s.fragmentation() < 0.5,
            "fragmentation too high: {}",
            s.fragmentation()
        );
        for (i, p) in ptrs.iter().enumerate() {
            if i % 2 == 1 {
                assert!(t.deallocate(*p));
            }
        }
        assert_eq!(t.stats().block_count, 1);
    }

    #[test]
    fn many_small_allocations_are_exact() {
        let mut t = Tlsf::new(8 << 20);
        let mut ps = Vec::new();
        for _ in 0..10_000 {
            ps.push(t.allocate(48).unwrap());
        }
        for p in ps {
            assert!(t.deallocate(p));
        }
        assert_eq!(t.stats().block_count, 1);
        assert_eq!(t.stats().successful_allocations, 10_000);
    }

    #[test]
    fn usable_size_is_at_least_requested() {
        let mut t = Tlsf::new(1 << 16);
        for size in [1u32, 17, 64, 1000, 4096] {
            let p = t.allocate(size).unwrap();
            assert!(t.usable_size(p) >= size, "size {size}");
            t.deallocate(p);
        }
    }

    #[test]
    fn reset_restores_a_pristine_arena() {
        let mut t = Tlsf::new(4096);
        for _ in 0..4 {
            t.allocate(512).unwrap();
        }
        t.reset();
        assert_eq!(t.blocks(), vec![(0, 4096, true)]);
        assert_eq!(t.stats().free, 4096);
        assert!(t.allocate(4000).is_ok());
    }

    #[test]
    fn every_payload_is_64_byte_aligned() {
        let mut t = Tlsf::new(64 * 1024);
        for i in 0..64 {
            let p = t.allocate(1 + (i * 37) % 500).unwrap();
            assert_eq!(p % 64, 0, "payload {p} not 64B aligned");
        }
    }

    #[test]
    fn a_request_bigger_than_the_free_hole_is_refused() {
        let block = 16384u32;
        let total = (block as usize + 64).next_multiple_of(64) as u32;
        let mut t = Tlsf::new(3 * total as usize);
        let a = t.allocate(block).expect("first block");
        let b = t.allocate(block).expect("second block");
        let c = t.allocate(block).expect("third block");
        assert!(t.deallocate(b));

        let result = t.allocate(block + 80);
        assert!(
            result.is_err(),
            "a request that does not fit must fail, not overflow the hole: {result:?}"
        );

        assert_eq!(t.allocate(block).expect("the hole is still free"), b);
        assert!(t.deallocate(a));
        assert!(t.deallocate(c));
    }

    #[test]
    fn a_bucket_never_serves_a_request_it_cannot_hold() {
        for size in [MIN_BLOCK, 1024, 16384, 65536, 1 << 20] {
            let (fl, sl) = mapping(size);
            assert!(
                bucket_lower_bound(fl, sl) <= size,
                "the request {size} must not be below its bucket's lower bound"
            );
            let (next_fl, next_sl) = if sl + 1 < SL_COUNT {
                (fl, sl + 1)
            } else {
                (fl + 1, 0)
            };
            assert!(
                bucket_lower_bound(next_fl, next_sl) > size,
                "the next bucket must be strictly above the request {size}"
            );
        }
    }

    #[test]
    fn mapping_is_monotonic() {
        let mut prev = (0usize, 0usize);
        let mut size = MIN_BLOCK;
        while size < (1 << 28) {
            let m = mapping(size);
            assert!(
                m >= prev,
                "mapping not monotonic at {size}: {m:?} < {prev:?}"
            );
            prev = m;
            size *= 2;
        }
    }

    #[test]
    fn over_aligned_allocations_always_honor_alignment_across_small_leads() {
        let mut t = Tlsf::new(1 << 20);
        let first = t.allocate(64).expect("first block");
        for align in [128usize, 256, 512, 1024] {
            let alloc = t.allocate_aligned(256, align).expect("aligned allocation");
            assert_eq!(
                alloc as usize % align,
                0,
                "payload offset {} is not aligned to {align}",
                alloc
            );
            assert!(t.deallocate(alloc));
        }
        assert!(t.deallocate(first));
    }

    #[test]
    fn topology_generation_increments_on_alloc_free_and_reset() {
        let mut t = Tlsf::new(4096);
        assert_eq!(t.topology_generation(), 0);
        let a = t.allocate(128).expect("alloc a");
        assert_eq!(t.topology_generation(), 1);
        let b = t.allocate(128).expect("alloc b");
        assert_eq!(t.topology_generation(), 2);
        assert!(t.allocate(8192).is_err());
        assert_eq!(t.topology_generation(), 2);
        assert!(t.deallocate(a));
        assert_eq!(t.topology_generation(), 3);
        assert!(t.deallocate(b));
        assert_eq!(t.topology_generation(), 4);
        t.reset();
        assert_eq!(t.topology_generation(), 5);
    }

    #[test]
    fn largest_free_is_exact_even_with_unordered_blocks_in_same_bucket() {
        let mut t = Tlsf::new(64 * 1024);
        let a = t.allocate(16_384).expect("alloc a");
        let guard1 = t.allocate(64).expect("guard1");
        let b = t.allocate(17_000).expect("alloc b");
        let guard2 = t.allocate(64).expect("guard2");
        let tail = t.allocate(24 * 1024).expect("tail");

        let size_a = t.usable_size(a) + HEADER_SIZE;
        let size_b = t.usable_size(b) + HEADER_SIZE;
        assert_eq!(
            mapping(size_a),
            mapping(size_b),
            "must share same TLSF bucket"
        );
        assert!(size_b > size_a);

        assert!(t.deallocate(b));
        assert!(t.deallocate(a));

        let stats = t.stats();
        assert_eq!(
            stats.largest_free, size_b,
            "largest_free must report exact maximum in bucket, not bucket head"
        );
        match t.allocate(32 * 1024) {
            Err(AllocError::OutOfMemory { largest_free, .. }) => {
                assert_eq!(largest_free, size_b);
            }
            other => panic!("expected OutOfMemory, got {other:?}"),
        }

        assert!(t.deallocate(guard1));
        assert!(t.deallocate(guard2));
        assert!(t.deallocate(tail));
    }

    #[test]
    fn project_buckets_maps_segments_deterministically() {
        let snap = TlsfTopologySnapshot {
            generation: 3,
            capacity_bytes: 1000,
            used_bytes: 500,
            quarantined_bytes: 250,
            free_bytes: 250,
            largest_free_bytes: 250,
            block_count: 3,
            free_block_count: 1,
            fragmentation_ratio: 0.0,
            segments: vec![
                TlsfBlockSegment {
                    offset: 0,
                    size: 500,
                    state: TlsfBlockState::Allocated,
                },
                TlsfBlockSegment {
                    offset: 500,
                    size: 250,
                    state: TlsfBlockState::Quarantined,
                },
                TlsfBlockSegment {
                    offset: 750,
                    size: 250,
                    state: TlsfBlockState::Free,
                },
            ],
        };

        assert!(snap.project_buckets(0).is_empty());

        let four = snap.project_buckets(4);
        assert_eq!(four.len(), 4);
        assert_eq!(four[0].dominant_state, TlsfBlockState::Allocated);
        assert!((four[0].allocated_ratio - 1.0).abs() < 1e-5);
        assert_eq!(four[1].dominant_state, TlsfBlockState::Allocated);
        assert_eq!(four[2].dominant_state, TlsfBlockState::Quarantined);
        assert!((four[2].quarantined_ratio - 1.0).abs() < 1e-5);
        assert_eq!(four[3].dominant_state, TlsfBlockState::Free);
        assert!((four[3].free_ratio - 1.0).abs() < 1e-5);

        let three = snap.project_buckets(3);
        assert_eq!(three.len(), 3);
        for cell in &three {
            let sum = cell.allocated_ratio + cell.quarantined_ratio + cell.free_ratio;
            assert!(
                (sum - 1.0).abs() < 1e-4,
                "bucket ratios must sum to 1.0, got {sum}"
            );
        }
    }
}
