#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
struct Region {
    start: u32,
    len: u32,
    cursor: u32,
    epoch: u64,
}

#[derive(Debug)]
pub struct TransientRing {
    regions: Vec<Region>,
    active: usize,
    frame_count: u32,
    high_water: u32,
    overflows: u64,
    total_allocated: u64,
}

impl TransientRing {
    #[must_use]
    pub fn new(capacity: u32, frames_in_flight: u32) -> Self {
        assert!(frames_in_flight > 0, "need at least one frame slot");
        assert!(
            capacity / frames_in_flight >= 256,
            "ring too small: {capacity}B for {frames_in_flight} frames"
        );
        let slot = (capacity / frames_in_flight) & !255;
        let mut regions = Vec::with_capacity(frames_in_flight as usize);
        for i in 0..frames_in_flight {
            regions.push(Region {
                start: i * slot,
                len: slot,
                cursor: i * slot,
                epoch: 0,
            });
        }
        Self {
            regions,
            active: frames_in_flight as usize - 1,
            frame_count: frames_in_flight,
            high_water: 0,
            overflows: 0,
            total_allocated: 0,
        }
    }

    #[must_use]
    pub fn slot_capacity(&self) -> u32 {
        self.regions.first().map_or(0, |r| r.len)
    }

    #[must_use]
    pub fn frames_in_flight(&self) -> u32 {
        self.frame_count
    }

    #[must_use]
    pub fn frame_used(&self) -> u32 {
        let r = &self.regions[self.active];
        r.cursor - r.start
    }

    #[must_use]
    pub fn high_water(&self) -> u32 {
        self.high_water
    }

    #[must_use]
    pub fn overflows(&self) -> u64 {
        self.overflows
    }

    #[must_use]
    pub fn total_allocated(&self) -> u64 {
        self.total_allocated
    }

    pub fn begin_frame(&mut self, epoch: u64) {
        self.active = (self.active + 1) % self.regions.len();
        let r = &mut self.regions[self.active];
        r.cursor = r.start;
        r.epoch = epoch;
    }

    pub fn reset_all(&mut self) {
        for r in &mut self.regions {
            r.cursor = r.start;
        }
        self.active = 0;
        self.high_water = 0;
    }

    pub fn allocate(&mut self, size: u32, align: u32) -> Option<u32> {
        if !align.is_power_of_two() {
            self.overflows = self.overflows.saturating_add(1);
            return None;
        }
        let r = &mut self.regions[self.active];
        let mask = align - 1;
        let Some(aligned) = r.cursor.checked_add(mask).map(|v| v & !mask) else {
            self.overflows = self.overflows.saturating_add(1);
            return None;
        };
        let Some(end) = aligned.checked_add(size) else {
            self.overflows = self.overflows.saturating_add(1);
            return None;
        };
        if end > r.start.saturating_add(r.len) {
            self.overflows = self.overflows.saturating_add(1);
            return None;
        }
        r.cursor = end;
        let used = r.cursor - r.start;
        if used > self.high_water {
            self.high_water = used;
        }
        self.total_allocated = self.total_allocated.saturating_add(u64::from(size));
        Some(aligned)
    }

    pub fn allocate_bytes(&mut self, data: &[u8], align: u32) -> Option<(u32, u32)> {
        let Ok(len) = u32::try_from(data.len()) else {
            self.overflows = self.overflows.saturating_add(1);
            return None;
        };
        let off = self.allocate(len, align)?;
        Some((off, len))
    }

    #[must_use]
    pub fn active_epoch(&self) -> u64 {
        self.regions[self.active].epoch
    }

    #[must_use]
    pub fn epoch_of(&self, slot: usize) -> Option<u64> {
        self.regions.get(slot).map(|r| r.epoch)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slots_do_not_overlap() {
        let ring = TransientRing::new(3 * 1024, 3);
        assert_eq!(ring.slot_capacity(), 1024);
        for (i, region) in ring.regions.iter().enumerate() {
            assert_eq!(region.start % 256, 0);
            assert_eq!(region.start, i as u32 * 1024);
        }
    }

    #[test]
    fn bump_allocation_is_aligned_and_sequential() {
        let mut ring = TransientRing::new(4096, 1);
        let a = ring.allocate(16, 16).unwrap();
        let b = ring.allocate(8, 16).unwrap();
        assert_eq!(a % 16, 0);
        assert_eq!(b % 16, 0);
        assert!(b >= a + 16);
        assert_eq!(ring.frame_used(), b + 8);
    }

    #[test]
    fn overflow_is_reported_and_does_not_wrap() {
        let mut ring = TransientRing::new(512, 1);
        let mut count = 0;
        while ring.allocate(64, 16).is_some() {
            count += 1;
            assert!(count < 100, "should have overflowed");
        }
        assert_eq!(count, 8);
        assert_eq!(ring.overflows(), 1);
        assert_eq!(ring.frame_used(), 512);
    }

    #[test]
    fn frame_advance_reclaims_the_slot() {
        let mut ring = TransientRing::new(2048, 2);
        assert!(ring.allocate(900, 16).is_some());
        assert!(ring.allocate(900, 16).is_none());
        ring.begin_frame(1);
        assert!(ring.allocate(900, 16).is_some());
        ring.begin_frame(2);
        assert!(ring.allocate(900, 16).is_some());
        assert_eq!(ring.overflows(), 1);
    }

    #[test]
    fn high_water_tracks_the_peak() {
        let mut ring = TransientRing::new(2048, 1);
        ring.allocate(64, 16).unwrap();
        ring.allocate(200, 16).unwrap();
        let peak = ring.frame_used();
        ring.begin_frame(1);
        ring.allocate(32, 16).unwrap();
        assert_eq!(ring.high_water(), peak);
        assert!(ring.frame_used() < peak);
    }

    #[test]
    fn allocation_cannot_cross_into_the_next_slot() {
        let mut ring = TransientRing::new(1024, 2);
        assert!(ring.allocate(512, 16).is_some());
        assert!(ring.allocate(16, 16).is_none());
    }

    #[test]
    fn reset_all_clears_every_slot() {
        let mut ring = TransientRing::new(2048, 2);
        ring.allocate(500, 16);
        ring.begin_frame(1);
        ring.allocate(500, 16);
        ring.reset_all();
        assert_eq!(ring.frame_used(), 0);
        assert_eq!(ring.high_water(), 0);
        assert!(ring.allocate(1000, 16).is_some());
    }

    #[test]
    fn epochs_are_recorded_per_slot() {
        let mut ring = TransientRing::new(1024, 2);
        ring.begin_frame(7);
        assert_eq!(ring.active_epoch(), 7);
        ring.begin_frame(8);
        assert_eq!(ring.active_epoch(), 8);
        assert_eq!(ring.epoch_of(0), Some(7));
        assert_eq!(ring.epoch_of(1), Some(8));
        assert_eq!(ring.epoch_of(9), None);
    }

    #[test]
    fn invalid_alignment_and_overflow_return_none_without_corrupting_ring() {
        let mut ring = TransientRing::new(1024, 2);
        ring.begin_frame(1);
        assert_eq!(ring.allocate(16, 0), None);
        assert_eq!(ring.allocate(16, 3), None);
        assert_eq!(ring.allocate(u32::MAX, 16), None);
        assert_eq!(ring.frame_used(), 0);
        assert_eq!(ring.overflows(), 3);
        assert_eq!(ring.allocate(64, 16), Some(0));
    }
}
