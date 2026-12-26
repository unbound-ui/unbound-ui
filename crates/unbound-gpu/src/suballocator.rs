use std::collections::HashMap;

pub const DEFAULT_INITIAL_BLOCK_BYTES: u64 = 4 * 1024 * 1024;

pub const DEFAULT_MAX_BLOCK_BYTES: u64 = 16 * 1024 * 1024;

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum SubAllocResourceClass {
    Buffer,
    Image,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct SubAllocBucketKey {
    pub memory_type_index: u32,
    pub device_address: bool,
    pub resource_class: SubAllocResourceClass,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct SubAllocation<H: Copy> {
    pub memory: H,
    pub offset: u64,
    pub size: u64,
    pub mapped: *mut u8,
    pub bucket_key: SubAllocBucketKey,
    pub block_id: u64,
    pub block_size: u64,
    pub host_visible: bool,
    pub dedicated: bool,
}

// SAFETY: `mapped` 仅为不透明宿主映射指针，外部同步由持有 `SubAllocator` 的互斥锁及调用方保证。
unsafe impl<H: Copy + Send> Send for SubAllocation<H> {}
unsafe impl<H: Copy + Sync> Sync for SubAllocation<H> {}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct SubAllocatorStats {
    pub active_blocks: usize,
    pub total_capacity_bytes: u64,
    pub used_bytes: u64,
    pub total_vk_allocations: u64,
    pub total_vk_frees: u64,
}

impl SubAllocatorStats {
    #[must_use]
    pub const fn slack_bytes(&self) -> u64 {
        self.total_capacity_bytes.saturating_sub(self.used_bytes)
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum SubAllocError<E> {
    ZeroSize,
    Backend(E),
}

pub trait MemoryBackend {
    type Handle: Copy + Eq + core::fmt::Debug;
    type Error: core::fmt::Debug;

    fn allocate(
        &mut self,
        size: u64,
        memory_type_index: u32,
        device_address: bool,
        host_visible: bool,
    ) -> Result<(Self::Handle, *mut u8), Self::Error>;

    fn free(&mut self, handle: Self::Handle, size: u64, host_visible: bool);
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
struct FreeRange {
    offset: u64,
    size: u64,
}

#[derive(Debug)]
struct SlabBlock<H: Copy> {
    id: u64,
    memory: H,
    mapped: *mut u8,
    capacity: u64,
    used_bytes: u64,
    live_allocations: u64,
    host_visible: bool,
    dedicated: bool,
    free_ranges: Vec<FreeRange>,
}

impl<H: Copy> SlabBlock<H> {
    fn new_slab(id: u64, memory: H, mapped: *mut u8, capacity: u64, host_visible: bool) -> Self {
        Self {
            id,
            memory,
            mapped,
            capacity,
            used_bytes: 0,
            live_allocations: 0,
            host_visible,
            dedicated: false,
            free_ranges: vec![FreeRange {
                offset: 0,
                size: capacity,
            }],
        }
    }

    fn new_dedicated(
        id: u64,
        memory: H,
        mapped: *mut u8,
        capacity: u64,
        host_visible: bool,
    ) -> Self {
        Self {
            id,
            memory,
            mapped,
            capacity,
            used_bytes: capacity,
            live_allocations: 1,
            host_visible,
            dedicated: true,
            free_ranges: Vec::new(),
        }
    }

    fn try_alloc(&mut self, size: u64, alignment: u64) -> Option<u64> {
        if self.dedicated {
            return None;
        }
        let align = alignment.max(1);
        for index in 0..self.free_ranges.len() {
            let range = self.free_ranges[index];
            let aligned_offset = align_up(range.offset, align)?;
            let padding = aligned_offset.saturating_sub(range.offset);
            let required = padding.checked_add(size)?;
            if range.size < required {
                continue;
            }
            let range_end = range.offset.checked_add(range.size)?;
            let alloc_end = aligned_offset.checked_add(size)?;
            let tail_size = range_end.saturating_sub(alloc_end);

            match (padding > 0, tail_size > 0) {
                (false, false) => {
                    self.free_ranges.remove(index);
                }
                (true, false) => {
                    self.free_ranges[index] = FreeRange {
                        offset: range.offset,
                        size: padding,
                    };
                }
                (false, true) => {
                    self.free_ranges[index] = FreeRange {
                        offset: alloc_end,
                        size: tail_size,
                    };
                }
                (true, true) => {
                    self.free_ranges[index] = FreeRange {
                        offset: range.offset,
                        size: padding,
                    };
                    self.free_ranges.insert(
                        index + 1,
                        FreeRange {
                            offset: alloc_end,
                            size: tail_size,
                        },
                    );
                }
            }

            self.used_bytes = self.used_bytes.saturating_add(size);
            self.live_allocations = self.live_allocations.saturating_add(1);
            return Some(aligned_offset);
        }
        None
    }

    fn free_range(&mut self, offset: u64, size: u64) -> FreeRangeOutcome {
        if size == 0 {
            eprintln!(
                "[unbound-gpu:warn] suballocator ignored zero-sized free on block {} (offset={offset})",
                self.id
            );
            return FreeRangeOutcome::IgnoredInvalid;
        }
        if self.live_allocations == 0 {
            eprintln!(
                "[unbound-gpu:warn] suballocator ignored free on empty block {} (offset={offset}, size={size})",
                self.id
            );
            return FreeRangeOutcome::IgnoredInvalid;
        }
        let Some(end) = offset.checked_add(size) else {
            eprintln!(
                "[unbound-gpu:warn] suballocator ignored overflowing free on block {} (offset={offset}, size={size})",
                self.id
            );
            return FreeRangeOutcome::IgnoredInvalid;
        };
        if end > self.capacity {
            eprintln!(
                "[unbound-gpu:warn] suballocator ignored out-of-bounds free on block {} (offset={offset}, size={size}, capacity={})",
                self.id, self.capacity
            );
            return FreeRangeOutcome::IgnoredInvalid;
        }
        if self.dedicated {
            if offset != 0 || size != self.capacity || self.live_allocations != 1 {
                eprintln!(
                    "[unbound-gpu:warn] suballocator ignored mismatched dedicated free on block {} (offset={offset}, size={size}, capacity={}, live={})",
                    self.id, self.capacity, self.live_allocations
                );
                return FreeRangeOutcome::IgnoredInvalid;
            }
            self.used_bytes = 0;
            self.live_allocations = 0;
            return FreeRangeOutcome::Freed { block_empty: true };
        }
        if self.used_bytes < size {
            eprintln!(
                "[unbound-gpu:warn] suballocator ignored over-sized free on block {} (offset={offset}, size={size}, used={})",
                self.id, self.used_bytes
            );
            return FreeRangeOutcome::IgnoredInvalid;
        }

        let insert_pos = self
            .free_ranges
            .partition_point(|range| range.offset < offset);

        if insert_pos > 0 {
            let prev = self.free_ranges[insert_pos - 1];
            let prev_end = prev.offset.saturating_add(prev.size);
            if prev_end > offset {
                eprintln!(
                    "[unbound-gpu:warn] suballocator ignored overlapping/duplicate free on block {} (offset={offset}, size={size}, prev=[{}, {prev_end}))",
                    self.id, prev.offset
                );
                return FreeRangeOutcome::IgnoredInvalid;
            }
        }

        if insert_pos < self.free_ranges.len() {
            let next = self.free_ranges[insert_pos];
            if end > next.offset {
                eprintln!(
                    "[unbound-gpu:warn] suballocator ignored overlapping/duplicate free on block {} (offset={offset}, size={size}, next=[{}, {}))",
                    self.id,
                    next.offset,
                    next.offset.saturating_add(next.size)
                );
                return FreeRangeOutcome::IgnoredInvalid;
            }
        }

        self.used_bytes -= size;
        self.live_allocations -= 1;

        let mut new_range = FreeRange { offset, size };

        if insert_pos > 0 {
            let prev = self.free_ranges[insert_pos - 1];
            if prev.offset.saturating_add(prev.size) == new_range.offset {
                new_range.offset = prev.offset;
                new_range.size = prev.size.saturating_add(new_range.size);
                self.free_ranges.remove(insert_pos - 1);
                let adjusted_pos = insert_pos - 1;
                if adjusted_pos < self.free_ranges.len() {
                    let next = self.free_ranges[adjusted_pos];
                    if new_range.offset.saturating_add(new_range.size) == next.offset {
                        new_range.size = new_range.size.saturating_add(next.size);
                        self.free_ranges[adjusted_pos] = new_range;
                        return FreeRangeOutcome::Freed {
                            block_empty: self.live_allocations == 0,
                        };
                    }
                }
                self.free_ranges.insert(adjusted_pos, new_range);
                return FreeRangeOutcome::Freed {
                    block_empty: self.live_allocations == 0,
                };
            }
        }

        if insert_pos < self.free_ranges.len() {
            let next = self.free_ranges[insert_pos];
            if new_range.offset.saturating_add(new_range.size) == next.offset {
                new_range.size = new_range.size.saturating_add(next.size);
                self.free_ranges[insert_pos] = new_range;
                return FreeRangeOutcome::Freed {
                    block_empty: self.live_allocations == 0,
                };
            }
        }

        self.free_ranges.insert(insert_pos, new_range);
        FreeRangeOutcome::Freed {
            block_empty: self.live_allocations == 0,
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum FreeRangeOutcome {
    Freed { block_empty: bool },
    IgnoredInvalid,
}

#[derive(Debug)]
struct Bucket<H: Copy> {
    blocks: Vec<SlabBlock<H>>,
    next_block_bytes: u64,
}

impl<H: Copy> Bucket<H> {
    fn new(initial_block_bytes: u64) -> Self {
        Self {
            blocks: Vec::new(),
            next_block_bytes: initial_block_bytes,
        }
    }

    fn choose_slab_size(&mut self, request_size: u64, max_block_bytes: u64) -> u64 {
        let mut chosen = self.next_block_bytes.clamp(1, max_block_bytes);
        while chosen < request_size && chosen < max_block_bytes {
            chosen = chosen.saturating_mul(2).min(max_block_bytes);
        }
        self.next_block_bytes = chosen.saturating_mul(2).min(max_block_bytes);
        chosen
    }
}

#[must_use]
fn align_up(value: u64, alignment: u64) -> Option<u64> {
    if alignment <= 1 {
        return Some(value);
    }
    if alignment.is_power_of_two() {
        let mask = alignment - 1;
        value.checked_add(mask).map(|v| v & !mask)
    } else {
        let rem = value % alignment;
        if rem == 0 {
            Some(value)
        } else {
            value.checked_add(alignment - rem)
        }
    }
}

#[derive(Debug)]
pub struct SubAllocator<H: Copy> {
    initial_block_bytes: u64,
    max_block_bytes: u64,
    next_block_id: u64,
    buckets: HashMap<SubAllocBucketKey, Bucket<H>>,
    buffer_allocs: HashMap<u64, SubAllocation<H>>,
    total_vk_allocations: u64,
    total_vk_frees: u64,
}

// SAFETY: 内部所有指针均为底层映射基址，由外部 `Mutex` 串行化访问。
unsafe impl<H: Copy + Send> Send for SubAllocator<H> {}
unsafe impl<H: Copy + Sync> Sync for SubAllocator<H> {}

impl<H: Copy> Default for SubAllocator<H> {
    fn default() -> Self {
        Self::new(DEFAULT_INITIAL_BLOCK_BYTES, DEFAULT_MAX_BLOCK_BYTES)
    }
}

impl<H: Copy> SubAllocator<H> {
    #[must_use]
    pub fn new(initial_block_bytes: u64, max_block_bytes: u64) -> Self {
        let initial = initial_block_bytes.max(1);
        let max = max_block_bytes.max(initial);
        Self {
            initial_block_bytes: initial,
            max_block_bytes: max,
            next_block_id: 1,
            buckets: HashMap::new(),
            buffer_allocs: HashMap::new(),
            total_vk_allocations: 0,
            total_vk_frees: 0,
        }
    }

    pub fn allocate<B: MemoryBackend<Handle = H>>(
        &mut self,
        backend: &mut B,
        key: SubAllocBucketKey,
        size: u64,
        alignment: u64,
        host_visible: bool,
    ) -> Result<SubAllocation<H>, SubAllocError<B::Error>> {
        if size == 0 {
            return Err(SubAllocError::ZeroSize);
        }

        if size > self.max_block_bytes {
            let (memory, mapped) = backend
                .allocate(
                    size,
                    key.memory_type_index,
                    key.device_address,
                    host_visible,
                )
                .map_err(SubAllocError::Backend)?;
            self.total_vk_allocations = self.total_vk_allocations.saturating_add(1);
            let block_id = self.next_block_id;
            self.next_block_id = self.next_block_id.saturating_add(1);

            let bucket = self
                .buckets
                .entry(key)
                .or_insert_with(|| Bucket::new(self.initial_block_bytes));
            bucket.blocks.push(SlabBlock::new_dedicated(
                block_id,
                memory,
                mapped,
                size,
                host_visible,
            ));

            return Ok(SubAllocation {
                memory,
                offset: 0,
                size,
                mapped,
                bucket_key: key,
                block_id,
                block_size: size,
                host_visible,
                dedicated: true,
            });
        }

        if let Some(bucket) = self.buckets.get_mut(&key) {
            for block in &mut bucket.blocks {
                if let Some(offset) = block.try_alloc(size, alignment) {
                    return Ok(SubAllocation {
                        memory: block.memory,
                        offset,
                        size,
                        mapped: block.mapped,
                        bucket_key: key,
                        block_id: block.id,
                        block_size: block.capacity,
                        host_visible: block.host_visible,
                        dedicated: false,
                    });
                }
            }
        }

        let next_size = {
            let bucket = self
                .buckets
                .entry(key)
                .or_insert_with(|| Bucket::new(self.initial_block_bytes));
            let mut candidate = bucket.next_block_bytes.clamp(1, self.max_block_bytes);
            while candidate < size && candidate < self.max_block_bytes {
                candidate = candidate.saturating_mul(2).min(self.max_block_bytes);
            }
            candidate
        };

        let (memory, mapped) = backend
            .allocate(
                next_size,
                key.memory_type_index,
                key.device_address,
                host_visible,
            )
            .map_err(SubAllocError::Backend)?;
        self.total_vk_allocations = self.total_vk_allocations.saturating_add(1);

        let block_id = self.next_block_id;
        self.next_block_id = self.next_block_id.saturating_add(1);

        let bucket = self
            .buckets
            .entry(key)
            .or_insert_with(|| Bucket::new(self.initial_block_bytes));
        let _ = bucket.choose_slab_size(size, self.max_block_bytes);

        let mut block = SlabBlock::new_slab(block_id, memory, mapped, next_size, host_visible);
        let Some(offset) = block.try_alloc(size, alignment) else {
            backend.free(memory, next_size, host_visible);
            self.total_vk_frees = self.total_vk_frees.saturating_add(1);
            return Err(SubAllocError::ZeroSize);
        };
        let block_size = block.capacity;
        bucket.blocks.push(block);

        Ok(SubAllocation {
            memory,
            offset,
            size,
            mapped,
            bucket_key: key,
            block_id,
            block_size,
            host_visible,
            dedicated: false,
        })
    }

    pub fn free<B: MemoryBackend<Handle = H>>(
        &mut self,
        backend: &mut B,
        alloc: SubAllocation<H>,
    ) -> bool {
        let mut accepted = false;
        let remove_bucket = if let Some(bucket) = self.buckets.get_mut(&alloc.bucket_key) {
            if let Some(pos) = bucket
                .blocks
                .iter()
                .position(|block| block.id == alloc.block_id)
            {
                let metadata_ok = bucket.blocks[pos].capacity == alloc.block_size
                    && bucket.blocks[pos].dedicated == alloc.dedicated
                    && bucket.blocks[pos].host_visible == alloc.host_visible;
                if !metadata_ok {
                    eprintln!(
                        "[unbound-gpu:warn] suballocator ignored mismatched metadata free on block {} (expected cap={}, dedicated={}, host_visible={}; got cap={}, dedicated={}, host_visible={})",
                        alloc.block_id,
                        bucket.blocks[pos].capacity,
                        bucket.blocks[pos].dedicated,
                        bucket.blocks[pos].host_visible,
                        alloc.block_size,
                        alloc.dedicated,
                        alloc.host_visible
                    );
                } else {
                    match bucket.blocks[pos].free_range(alloc.offset, alloc.size) {
                        FreeRangeOutcome::IgnoredInvalid => {}
                        FreeRangeOutcome::Freed { block_empty } => {
                            accepted = true;
                            if block_empty {
                                let block = bucket.blocks.swap_remove(pos);
                                let removed_dedicated = block.dedicated;
                                backend.free(block.memory, block.capacity, block.host_visible);
                                self.total_vk_frees = self.total_vk_frees.saturating_add(1);
                                if !removed_dedicated {
                                    let remaining_slabs =
                                        bucket.blocks.iter().filter(|b| !b.dedicated).count();
                                    if remaining_slabs <= 1 {
                                        bucket.next_block_bytes = self.initial_block_bytes;
                                    } else if bucket.next_block_bytes > self.initial_block_bytes {
                                        bucket.next_block_bytes = (bucket.next_block_bytes / 2)
                                            .max(self.initial_block_bytes);
                                    }
                                }
                            }
                        }
                    }
                }
            } else {
                eprintln!(
                    "[unbound-gpu:warn] suballocator ignored free for unknown or already-freed block {} (offset={}, size={})",
                    alloc.block_id, alloc.offset, alloc.size
                );
            }
            bucket.blocks.is_empty()
        } else {
            eprintln!(
                "[unbound-gpu:warn] suballocator ignored free for unknown bucket {:?} (block={}, offset={}, size={})",
                alloc.bucket_key, alloc.block_id, alloc.offset, alloc.size
            );
            false
        };

        if remove_bucket {
            self.buckets.remove(&alloc.bucket_key);
        }
        accepted
    }

    pub fn track_buffer(&mut self, raw_buffer: u64, alloc: SubAllocation<H>) {
        self.buffer_allocs.insert(raw_buffer, alloc);
    }

    pub fn take_buffer(&mut self, raw_buffer: u64) -> Option<SubAllocation<H>> {
        self.buffer_allocs.remove(&raw_buffer)
    }

    #[must_use]
    pub fn buffer_range(&self, raw_buffer: u64) -> Option<(u64, u64)> {
        self.buffer_allocs
            .get(&raw_buffer)
            .map(|alloc| (alloc.offset, alloc.block_size))
    }

    #[must_use]
    pub fn slack_and_capacity_bytes(&self) -> (u64, u64) {
        let stats = self.stats();
        (stats.slack_bytes(), stats.total_capacity_bytes)
    }

    #[cfg(test)]
    pub fn drain_leaked<B: MemoryBackend<Handle = H>>(&mut self, backend: &mut B) -> (usize, u64) {
        self.buffer_allocs.clear();
        let mut leaked_blocks = 0usize;
        let mut leaked_bytes = 0u64;
        for (_, bucket) in self.buckets.drain() {
            for block in bucket.blocks {
                leaked_blocks = leaked_blocks.saturating_add(1);
                leaked_bytes = leaked_bytes.saturating_add(block.capacity);
                backend.free(block.memory, block.capacity, block.host_visible);
                self.total_vk_frees = self.total_vk_frees.saturating_add(1);
            }
        }
        (leaked_blocks, leaked_bytes)
    }

    #[must_use]
    pub fn stats(&self) -> SubAllocatorStats {
        let mut active_blocks = 0usize;
        let mut total_capacity_bytes = 0u64;
        let mut used_bytes = 0u64;
        for bucket in self.buckets.values() {
            active_blocks = active_blocks.saturating_add(bucket.blocks.len());
            for block in &bucket.blocks {
                total_capacity_bytes = total_capacity_bytes.saturating_add(block.capacity);
                used_bytes = used_bytes.saturating_add(block.used_bytes);
            }
        }
        SubAllocatorStats {
            active_blocks,
            total_capacity_bytes,
            used_bytes,
            total_vk_allocations: self.total_vk_allocations,
            total_vk_frees: self.total_vk_frees,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Debug, Default)]
    struct MockBackend {
        next_handle: u64,
        allocated_sizes: Vec<u64>,
        freed_handles: Vec<(u64, u64, bool)>,
        fail_next: bool,
    }

    impl MemoryBackend for MockBackend {
        type Handle = u64;
        type Error = &'static str;

        fn allocate(
            &mut self,
            size: u64,
            _memory_type_index: u32,
            _device_address: bool,
            _host_visible: bool,
        ) -> Result<(Self::Handle, *mut u8), Self::Error> {
            if self.fail_next {
                self.fail_next = false;
                return Err("simulated OOM");
            }
            self.next_handle += 1;
            self.allocated_sizes.push(size);
            Ok((self.next_handle, core::ptr::null_mut()))
        }

        fn free(&mut self, handle: Self::Handle, size: u64, host_visible: bool) {
            self.freed_handles.push((handle, size, host_visible));
        }
    }

    #[test]
    fn allocating_16_textures_32x32_uses_single_block_and_frees_on_zero_live() {
        let mut allocator = SubAllocator::<u64>::default();
        let mut backend = MockBackend::default();
        let key = SubAllocBucketKey {
            memory_type_index: 0,
            device_address: false,
            resource_class: SubAllocResourceClass::Image,
        };
        let tex_bytes = 32 * 32 * 4;
        let mut allocs = Vec::with_capacity(16);

        for _ in 0..16 {
            let alloc = allocator
                .allocate(&mut backend, key, tex_bytes, 4096, false)
                .ok();
            assert!(alloc.is_some());
            if let Some(a) = alloc {
                assert!(!a.dedicated);
                allocs.push(a);
            }
        }

        let stats = allocator.stats();
        assert_eq!(stats.active_blocks, 1);
        assert_eq!(stats.total_capacity_bytes, DEFAULT_INITIAL_BLOCK_BYTES);
        assert_eq!(stats.used_bytes, 16 * tex_bytes);
        assert_eq!(stats.total_vk_allocations, 1);
        assert_eq!(stats.total_vk_frees, 0);

        for alloc in allocs.into_iter().rev() {
            allocator.free(&mut backend, alloc);
        }

        let after = allocator.stats();
        assert_eq!(after.active_blocks, 0);
        assert_eq!(after.total_capacity_bytes, 0);
        assert_eq!(after.used_bytes, 0);
        assert_eq!(after.total_vk_allocations, 1);
        assert_eq!(after.total_vk_frees, 1);
        assert_eq!(backend.freed_handles.len(), 1);
    }

    #[test]
    fn block_size_doubles_from_4mib_up_to_16mib_and_resets_when_empty() {
        let mut allocator = SubAllocator::<u64>::default();
        let mut backend = MockBackend::default();
        let key = SubAllocBucketKey {
            memory_type_index: 1,
            device_address: false,
            resource_class: SubAllocResourceClass::Buffer,
        };

        let a1 = allocator
            .allocate(&mut backend, key, 4 * 1024 * 1024, 256, true)
            .ok();
        let a2 = allocator
            .allocate(&mut backend, key, 8 * 1024 * 1024, 256, true)
            .ok();
        let a3 = allocator
            .allocate(&mut backend, key, 16 * 1024 * 1024, 256, true)
            .ok();
        let a4 = allocator
            .allocate(&mut backend, key, 16 * 1024 * 1024, 256, true)
            .ok();

        assert_eq!(
            backend.allocated_sizes,
            vec![
                4 * 1024 * 1024,
                8 * 1024 * 1024,
                16 * 1024 * 1024,
                16 * 1024 * 1024
            ]
        );

        for a in [a1, a2, a3, a4].into_iter().flatten() {
            allocator.free(&mut backend, a);
        }
        assert_eq!(allocator.stats().active_blocks, 0);
        assert_eq!(allocator.stats().total_vk_frees, 4);

        let a5 = allocator.allocate(&mut backend, key, 4096, 256, true).ok();
        assert_eq!(
            backend.allocated_sizes.last().copied(),
            Some(4 * 1024 * 1024)
        );
        if let Some(a) = a5 {
            allocator.free(&mut backend, a);
        }
        assert_eq!(allocator.stats().active_blocks, 0);
    }

    #[test]
    fn oversized_allocation_uses_dedicated_block_and_frees_immediately() {
        let mut allocator = SubAllocator::<u64>::default();
        let mut backend = MockBackend::default();
        let key = SubAllocBucketKey {
            memory_type_index: 0,
            device_address: false,
            resource_class: SubAllocResourceClass::Buffer,
        };
        let huge = 20 * 1024 * 1024;
        let alloc = allocator.allocate(&mut backend, key, huge, 256, false).ok();
        assert!(alloc.is_some());
        if let Some(a) = alloc {
            assert!(a.dedicated);
            assert_eq!(a.offset, 0);
            assert_eq!(allocator.stats().active_blocks, 1);
            assert_eq!(allocator.stats().total_capacity_bytes, huge);
            allocator.free(&mut backend, a);
        }
        let stats = allocator.stats();
        assert_eq!(stats.active_blocks, 0);
        assert_eq!(stats.total_capacity_bytes, 0);
        assert_eq!(stats.total_vk_allocations, 1);
        assert_eq!(stats.total_vk_frees, 1);
    }

    #[test]
    fn different_memory_types_and_flags_are_bucketed_separately() {
        let mut allocator = SubAllocator::<u64>::default();
        let mut backend = MockBackend::default();
        let keys = [
            SubAllocBucketKey {
                memory_type_index: 0,
                device_address: false,
                resource_class: SubAllocResourceClass::Image,
            },
            SubAllocBucketKey {
                memory_type_index: 0,
                device_address: false,
                resource_class: SubAllocResourceClass::Buffer,
            },
            SubAllocBucketKey {
                memory_type_index: 0,
                device_address: true,
                resource_class: SubAllocResourceClass::Buffer,
            },
            SubAllocBucketKey {
                memory_type_index: 1,
                device_address: false,
                resource_class: SubAllocResourceClass::Buffer,
            },
        ];

        let mut allocs = Vec::new();
        for key in keys {
            if let Ok(a) =
                allocator.allocate(&mut backend, key, 1024, 256, key.memory_type_index == 1)
            {
                allocs.push(a);
            }
        }
        assert_eq!(allocator.stats().active_blocks, 4);
        assert_eq!(allocator.stats().total_vk_allocations, 4);

        for a in allocs {
            allocator.free(&mut backend, a);
        }
        assert_eq!(allocator.stats().active_blocks, 0);
        assert_eq!(allocator.stats().total_vk_frees, 4);
    }

    #[test]
    fn alignment_and_free_range_coalescing_reuse_single_block() {
        let mut allocator = SubAllocator::<u64>::new(16 * 1024, 64 * 1024);
        let mut backend = MockBackend::default();
        let key = SubAllocBucketKey {
            memory_type_index: 0,
            device_address: false,
            resource_class: SubAllocResourceClass::Buffer,
        };

        let a = allocator.allocate(&mut backend, key, 1000, 256, false).ok();
        let b = allocator.allocate(&mut backend, key, 2000, 512, false).ok();
        let c = allocator
            .allocate(&mut backend, key, 3000, 4096, false)
            .ok();
        assert!(a.is_some() && b.is_some() && c.is_some());
        if let (Some(a), Some(b), Some(c)) = (a, b, c) {
            assert_eq!(a.offset, 0);
            assert_eq!(b.offset % 512, 0);
            assert_eq!(c.offset % 4096, 0);
            allocator.free(&mut backend, b);
            allocator.free(&mut backend, a);
            allocator.free(&mut backend, c);
        }
        assert_eq!(allocator.stats().active_blocks, 0);

        let full = allocator
            .allocate(&mut backend, key, 16 * 1024, 4096, false)
            .ok();
        assert!(full.is_some());
        assert_eq!(allocator.stats().active_blocks, 1);
        if let Some(f) = full {
            allocator.free(&mut backend, f);
        }
    }

    #[test]
    fn backend_allocation_failure_does_not_corrupt_stats() {
        let mut allocator = SubAllocator::<u64>::default();
        let mut backend = MockBackend {
            fail_next: true,
            ..Default::default()
        };
        let key = SubAllocBucketKey {
            memory_type_index: 0,
            device_address: false,
            resource_class: SubAllocResourceClass::Image,
        };
        let res = allocator.allocate(&mut backend, key, 4096, 4096, false);
        assert!(matches!(res, Err(SubAllocError::Backend("simulated OOM"))));
        let stats = allocator.stats();
        assert_eq!(stats.active_blocks, 0);
        assert_eq!(stats.total_capacity_bytes, 0);
        assert_eq!(stats.total_vk_allocations, 0);
        assert_eq!(stats.total_vk_frees, 0);
    }

    #[test]
    fn double_free_is_ignored_and_does_not_free_active_block() {
        let mut allocator = SubAllocator::<u64>::new(16 * 1024, 64 * 1024);
        let mut backend = MockBackend::default();
        let key = SubAllocBucketKey {
            memory_type_index: 0,
            device_address: false,
            resource_class: SubAllocResourceClass::Buffer,
        };

        let a = allocator.allocate(&mut backend, key, 4096, 256, false).ok();
        let b = allocator.allocate(&mut backend, key, 4096, 256, false).ok();
        assert!(a.is_some() && b.is_some());
        if let (Some(a), Some(b)) = (a, b) {
            assert!(allocator.free(&mut backend, a));
            assert!(!allocator.free(&mut backend, a));
            let stats = allocator.stats();
            assert_eq!(stats.active_blocks, 1);
            assert_eq!(stats.used_bytes, 4096);
            assert_eq!(stats.total_vk_frees, 0);
            assert!(backend.freed_handles.is_empty());

            assert!(allocator.free(&mut backend, b));
            assert_eq!(allocator.stats().active_blocks, 0);
            assert_eq!(allocator.stats().total_vk_frees, 1);
            assert_eq!(backend.freed_handles.len(), 1);
        }
    }

    #[test]
    fn out_of_bounds_and_invalid_free_are_ignored() {
        let mut allocator = SubAllocator::<u64>::new(16 * 1024, 64 * 1024);
        let mut backend = MockBackend::default();
        let key = SubAllocBucketKey {
            memory_type_index: 0,
            device_address: false,
            resource_class: SubAllocResourceClass::Buffer,
        };

        let alloc = allocator.allocate(&mut backend, key, 4096, 256, false).ok();
        assert!(alloc.is_some());
        if let Some(a) = alloc {
            let mut oob = a;
            oob.offset = 16 * 1024;
            assert!(!allocator.free(&mut backend, oob));

            let mut zero = a;
            zero.size = 0;
            assert!(!allocator.free(&mut backend, zero));

            let mut mismatched_cap = a;
            mismatched_cap.block_size = 32 * 1024;
            assert!(!allocator.free(&mut backend, mismatched_cap));

            let mut overflow = a;
            overflow.offset = u64::MAX - 16;
            overflow.size = 64;
            assert!(!allocator.free(&mut backend, overflow));

            assert_eq!(allocator.stats().active_blocks, 1);
            assert_eq!(allocator.stats().used_bytes, 4096);
            assert_eq!(allocator.stats().total_vk_frees, 0);

            assert!(allocator.free(&mut backend, a));
            assert_eq!(allocator.stats().active_blocks, 0);
            assert_eq!(allocator.stats().total_vk_frees, 1);
        }
    }

    #[test]
    fn next_block_bytes_decays_after_peak_even_with_pinned_small_allocation() {
        let mut allocator = SubAllocator::<u64>::default();
        let mut backend = MockBackend::default();
        let key = SubAllocBucketKey {
            memory_type_index: 1,
            device_address: false,
            resource_class: SubAllocResourceClass::Buffer,
        };

        let pinned = allocator.allocate(&mut backend, key, 4096, 256, true).ok();
        let peak_1 = allocator
            .allocate(&mut backend, key, 4 * 1024 * 1024, 256, true)
            .ok();
        let peak_2 = allocator
            .allocate(&mut backend, key, 8 * 1024 * 1024, 256, true)
            .ok();
        let peak_3 = allocator
            .allocate(&mut backend, key, 16 * 1024 * 1024, 256, true)
            .ok();
        assert_eq!(
            backend.allocated_sizes,
            vec![
                4 * 1024 * 1024,
                8 * 1024 * 1024,
                16 * 1024 * 1024,
                16 * 1024 * 1024,
            ]
        );

        for a in [peak_1, peak_2, peak_3].into_iter().flatten() {
            assert!(allocator.free(&mut backend, a));
        }
        assert_eq!(allocator.stats().active_blocks, 1);

        let after_decay = allocator
            .allocate(&mut backend, key, 4 * 1024 * 1024, 256, true)
            .ok();
        assert_eq!(
            backend.allocated_sizes.last().copied(),
            Some(4 * 1024 * 1024)
        );

        for a in [after_decay, pinned].into_iter().flatten() {
            assert!(allocator.free(&mut backend, a));
        }
        assert_eq!(allocator.stats().active_blocks, 0);
    }

    #[test]
    fn slack_bytes_matches_capacity_minus_used_and_drain_leaked_frees_all() {
        let mut allocator = SubAllocator::<u64>::default();
        let mut backend = MockBackend::default();
        let key = SubAllocBucketKey {
            memory_type_index: 0,
            device_address: false,
            resource_class: SubAllocResourceClass::Buffer,
        };

        let a = allocator.allocate(&mut backend, key, 1024, 256, false).ok();
        assert!(a.is_some());
        let (slack, capacity) = allocator.slack_and_capacity_bytes();
        assert_eq!(capacity, DEFAULT_INITIAL_BLOCK_BYTES);
        assert_eq!(slack, DEFAULT_INITIAL_BLOCK_BYTES - 1024);
        assert_eq!(allocator.stats().slack_bytes(), slack);

        let (drained_blocks, drained_bytes) = allocator.drain_leaked(&mut backend);
        assert_eq!(drained_blocks, 1);
        assert_eq!(drained_bytes, DEFAULT_INITIAL_BLOCK_BYTES);
        assert_eq!(allocator.stats().active_blocks, 0);
        assert_eq!(allocator.stats().total_vk_frees, 1);
        assert_eq!(backend.freed_handles.len(), 1);
    }
}
