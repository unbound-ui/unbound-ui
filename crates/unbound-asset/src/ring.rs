use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum StagingError {
    SlotFull { requested: usize, available: usize },
    SlotClosed,
}

impl core::fmt::Display for StagingError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::SlotFull {
                requested,
                available,
            } => write!(
                f,
                "staging slot is full: {requested} bytes requested, {available} available"
            ),
            Self::SlotClosed => write!(f, "the staging slot is closed"),
        }
    }
}

impl std::error::Error for StagingError {}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct StagingRef {
    pub slot: usize,
    pub offset: usize,
    pub size: usize,
}

#[derive(Debug)]
struct Inner {
    slots: Vec<Vec<u8>>,
    active: usize,
    cursor: usize,
    frame: u64,
}

pub const INITIAL_SLOT_GROWTH_BYTES: usize = 64 * 1024;

#[derive(Debug)]
pub struct StagingRing {
    inner: Mutex<Inner>,
    has_allocated: AtomicBool,
    pub slot_bytes: usize,
    pub frames: usize,
}

impl StagingRing {
    #[must_use]
    pub fn new(slot_bytes: usize, frames: usize) -> Self {
        let frames = frames.max(1);
        Self {
            inner: Mutex::new(Inner {
                slots: Vec::new(),
                active: 0,
                cursor: 0,
                frame: 0,
            }),
            has_allocated: AtomicBool::new(false),
            slot_bytes,
            frames,
        }
    }

    #[must_use]
    pub const fn slot_capacity(&self) -> usize {
        self.slot_bytes
    }

    #[must_use]
    pub const fn frame_count(&self) -> usize {
        self.frames
    }

    #[must_use]
    pub fn allocated_bytes(&self) -> usize {
        if !self.has_allocated.load(Ordering::Acquire) {
            return 0;
        }
        let inner = self.lock();
        inner.slots.iter().map(Vec::capacity).sum()
    }

    pub fn reclaim(&self) -> usize {
        if !self.has_allocated.load(Ordering::Acquire) {
            return 0;
        }
        let mut inner = self.lock();
        let freed = inner.slots.iter().map(Vec::capacity).sum();
        inner.slots.clear();
        inner.slots.shrink_to_fit();
        inner.cursor = 0;
        self.has_allocated.store(false, Ordering::Release);
        freed
    }

    pub fn begin_frame(&self) {
        let mut inner = self.lock();
        inner.active = (inner.active + 1) % self.frames;
        inner.cursor = 0;
        inner.frame = inner.frame.wrapping_add(1);
    }

    #[must_use]
    pub fn available(&self) -> usize {
        let inner = self.lock();
        self.slot_bytes.saturating_sub(inner.cursor)
    }

    #[must_use]
    pub fn active_slot(&self) -> usize {
        self.lock().active
    }

    pub fn write(&self, bytes: &[u8]) -> Result<StagingRef, StagingError> {
        let mut inner = self.lock();
        let available = self.slot_bytes.saturating_sub(inner.cursor);
        if bytes.len() > available {
            return Err(StagingError::SlotFull {
                requested: bytes.len(),
                available,
            });
        }
        let slot = inner.active;
        let offset = inner.cursor;
        if bytes.is_empty() {
            return Ok(StagingRef {
                slot,
                offset,
                size: 0,
            });
        }
        if inner.slots.is_empty() {
            inner.slots.resize_with(self.frames, Vec::new);
        }
        {
            let buffer = &mut inner.slots[slot];
            let required = offset + bytes.len();
            if buffer.len() < required {
                let min_target = if buffer.is_empty() {
                    required.max(INITIAL_SLOT_GROWTH_BYTES)
                } else {
                    buffer.len().saturating_mul(2).max(required)
                };
                let target = min_target
                    .checked_next_power_of_two()
                    .unwrap_or(self.slot_bytes)
                    .min(self.slot_bytes);
                buffer.resize(target, 0u8);
            }
            buffer[offset..required].copy_from_slice(bytes);
        }
        self.has_allocated.store(true, Ordering::Release);
        inner.cursor += bytes.len();
        Ok(StagingRef {
            slot,
            offset,
            size: bytes.len(),
        })
    }

    #[must_use]
    pub fn with<R>(&self, reference: StagingRef, f: impl FnOnce(&[u8]) -> R) -> Option<R> {
        if reference.size == 0 {
            if reference.slot < self.frames && reference.offset <= self.slot_bytes {
                return Some(f(&[]));
            }
            return None;
        }
        let inner = self.lock();
        let buffer = inner.slots.get(reference.slot)?;
        let end = reference.offset.checked_add(reference.size)?;
        let slice = buffer.get(reference.offset..end)?;
        Some(f(slice))
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|error| error.into_inner())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn data_lands_in_the_active_slot() {
        let ring = StagingRing::new(1024, 3);
        let reference = ring.write(b"hello").unwrap();
        assert_eq!(reference.slot, 0);
        assert_eq!(reference.offset, 0);
        assert_eq!(reference.size, 5);
        assert_eq!(
            ring.with(reference, |bytes| bytes.to_vec()),
            Some(b"hello".to_vec())
        );
    }

    #[test]
    fn successive_writes_are_contiguous() {
        let ring = StagingRing::new(1024, 3);
        let a = ring.write(b"abc").unwrap();
        let b = ring.write(b"de").unwrap();
        assert_eq!(b.offset, a.offset + a.size);
        assert_eq!(ring.available(), 1024 - 5);
    }

    #[test]
    fn a_full_slot_reports_the_shortfall_instead_of_overflowing() {
        let ring = StagingRing::new(8, 2);
        ring.write(&[0u8; 6]).unwrap();
        let error = ring.write(&[0u8; 4]).unwrap_err();
        assert_eq!(
            error,
            StagingError::SlotFull {
                requested: 4,
                available: 2
            }
        );
    }

    #[test]
    fn a_new_frame_starts_a_fresh_slot() {
        let ring = StagingRing::new(64, 3);
        ring.write(b"first").unwrap();
        ring.begin_frame();
        assert_eq!(ring.active_slot(), 1);
        assert_eq!(ring.available(), 64);
        let reference = ring.write(b"second").unwrap();
        assert_eq!(reference.slot, 1);
        assert_eq!(reference.offset, 0);
    }

    #[test]
    fn a_slot_is_recycled_only_after_the_full_ring_lapped() {
        let ring = StagingRing::new(64, 3);
        let first = ring.write(b"first").unwrap();
        assert_eq!(first.slot, 0);
        for _ in 0..2 {
            ring.begin_frame();
        }
        assert_eq!(ring.active_slot(), 2);
        ring.begin_frame();
        assert_eq!(ring.active_slot(), 0);
    }

    #[test]
    fn the_ring_is_safe_to_share_between_threads() {
        use std::sync::Arc;
        let ring = Arc::new(StagingRing::new(4096, 4));
        let mut handles = Vec::new();
        for worker in 0..4u32 {
            let ring = Arc::clone(&ring);
            handles.push(std::thread::spawn(move || {
                for i in 0..16u8 {
                    let payload = [worker as u8; 8];
                    let _ = ring.write(&payload);
                    let _ = i;
                }
            }));
        }
        for handle in handles {
            handle.join().unwrap();
        }
        assert!(ring.available() <= 4096);
    }

    #[test]
    fn lazy_init_allocates_zero_bytes_until_first_write() {
        let ring = StagingRing::new(4096, 3);
        assert_eq!(ring.allocated_bytes(), 0);
        ring.begin_frame();
        assert_eq!(ring.allocated_bytes(), 0);
        ring.write(b"hi").unwrap();
        assert_eq!(ring.allocated_bytes(), 4096);
    }

    #[test]
    fn reclaim_frees_allocated_slots_and_allows_reuse() {
        let ring = StagingRing::new(1024, 3);
        let first = ring.write(b"payload").unwrap();
        assert_eq!(ring.allocated_bytes(), 1024);
        let freed = ring.reclaim();
        assert_eq!(freed, 1024);
        assert_eq!(ring.allocated_bytes(), 0);
        assert!(ring.with(first, |bytes| bytes.to_vec()).is_none());
        let second = ring.write(b"again").unwrap();
        assert_eq!(ring.allocated_bytes(), 1024);
        assert_eq!(
            ring.with(second, |bytes| bytes.to_vec()),
            Some(b"again".to_vec())
        );
    }

    #[test]
    fn small_write_starts_at_64kib_and_doubles_up_to_slot_bytes() {
        let max_slot = 4 << 20;
        let ring = StagingRing::new(max_slot, 3);
        assert_eq!(ring.allocated_bytes(), 0);

        let tiny = ring.write(b"tiny").unwrap();
        assert_eq!(ring.allocated_bytes(), INITIAL_SLOT_GROWTH_BYTES);
        assert_eq!(
            ring.with(tiny, |bytes| bytes.to_vec()),
            Some(b"tiny".to_vec())
        );

        let grow = vec![7u8; INITIAL_SLOT_GROWTH_BYTES];
        let second = ring.write(&grow).unwrap();
        assert_eq!(ring.allocated_bytes(), INITIAL_SLOT_GROWTH_BYTES * 2);
        assert_eq!(
            ring.with(second, |bytes| bytes.len()),
            Some(INITIAL_SLOT_GROWTH_BYTES)
        );
    }

    #[test]
    fn empty_write_allocates_zero_bytes_and_reads_back_empty_slice() {
        let ring = StagingRing::new(4096, 3);
        let empty = ring.write(&[]).unwrap();
        assert_eq!(empty.size, 0);
        assert_eq!(ring.allocated_bytes(), 0);
        assert_eq!(ring.with(empty, |bytes| bytes.len()), Some(0));
        assert_eq!(ring.reclaim(), 0);
    }
}
