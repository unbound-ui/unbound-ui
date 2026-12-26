use std::collections::VecDeque;

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct QuarantinedBlock {
    pub payload: u32,
    pub size: u32,
    pub frame_slot: u32,
}

#[derive(Debug, Default)]
pub struct EpochQuarantine {
    pending: VecDeque<(u64, Vec<QuarantinedBlock>)>,
    completed_epoch: u64,
    parked: usize,
    peak_parked: usize,
    reclaimed: u64,
    parked_bytes: u64,
    dropped: u64,
}

impl EpochQuarantine {
    pub const MAX_PENDING_EPOCHS: usize = 8;

    #[must_use]
    pub fn new(completed_epoch: u64) -> Self {
        Self {
            completed_epoch,
            ..Default::default()
        }
    }

    #[must_use]
    pub fn completed_epoch(&self) -> u64 {
        self.completed_epoch
    }

    #[must_use]
    pub fn parked(&self) -> usize {
        self.parked
    }

    #[must_use]
    pub fn peak_parked(&self) -> usize {
        self.peak_parked
    }

    #[must_use]
    pub fn parked_bytes(&self) -> u64 {
        self.parked_bytes
    }

    #[must_use]
    pub fn reclaimed(&self) -> u64 {
        self.reclaimed
    }

    #[must_use]
    pub fn pending_buckets(&self) -> usize {
        self.pending.len()
    }

    #[must_use]
    pub fn is_saturated(&self) -> bool {
        self.pending.len() >= Self::MAX_PENDING_EPOCHS
    }

    pub fn defer(&mut self, epoch: u64, block: QuarantinedBlock) -> bool {
        if self.is_saturated() && self.pending.back().map(|(e, _)| *e) != Some(epoch) {
            self.dropped += 1;
            return false;
        }
        match self.pending.back_mut() {
            Some((e, bucket)) if *e == epoch => bucket.push(block),
            _ => self.pending.push_back((epoch, vec![block])),
        }
        self.parked += 1;
        self.parked_bytes += u64::from(block.size);
        if self.parked > self.peak_parked {
            self.peak_parked = self.parked;
        }
        debug_assert!(
            {
                let mut ok = true;
                let mut prev = 0u64;
                for (i, (e, _)) in self.pending.iter().enumerate() {
                    if i > 0 && *e < prev {
                        ok = false;
                    }
                    prev = *e;
                }
                ok
            },
            "epoch buckets must stay sorted: defer() requires monotonically \
             non-decreasing epochs"
        );
        true
    }

    pub fn reclaim(&mut self, epoch: u64) -> Vec<QuarantinedBlock> {
        let mut out = Vec::new();
        self.reclaim_into(epoch, &mut out);
        out
    }

    pub fn reclaim_into(&mut self, epoch: u64, out: &mut Vec<QuarantinedBlock>) {
        self.completed_epoch = self.completed_epoch.max(epoch);
        while let Some((bucket_epoch, _)) = self.pending.front() {
            if *bucket_epoch > self.completed_epoch {
                break;
            }
            let Some((_, blocks)) = self.pending.pop_front() else {
                break;
            };
            for b in blocks {
                self.parked -= 1;
                self.parked_bytes -= u64::from(b.size);
                self.reclaimed += 1;
                out.push(b);
            }
        }
    }

    #[must_use]
    pub fn dropped(&self) -> u64 {
        self.dropped
    }

    pub fn iter_parked(&self) -> impl Iterator<Item = &QuarantinedBlock> {
        self.pending.iter().flat_map(|(_, bucket)| bucket.iter())
    }

    pub fn clear(&mut self) {
        self.pending.clear();
        self.parked = 0;
        self.parked_bytes = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn block(payload: u32, size: u32) -> QuarantinedBlock {
        QuarantinedBlock {
            payload,
            size,
            frame_slot: 0,
        }
    }

    #[test]
    fn blocks_stay_parked_until_their_epoch_completes() {
        let mut q = EpochQuarantine::new(0);
        q.defer(5, block(100, 64));
        q.defer(6, block(200, 64));
        assert_eq!(q.parked(), 2);

        assert!(q.reclaim(4).is_empty());
        assert_eq!(q.parked(), 2);

        let freed = q.reclaim(5);
        assert_eq!(freed.len(), 1);
        assert_eq!(freed[0].payload, 100);
        assert_eq!(q.parked(), 1);
        assert_eq!(q.parked_bytes(), 64);
    }

    #[test]
    fn reclaim_is_oldest_first_and_monotonic() {
        let mut q = EpochQuarantine::new(0);
        for e in 1..=4u64 {
            q.defer(e, block(e as u32 * 10, 16));
        }
        let freed = q.reclaim(3);
        assert_eq!(
            freed.iter().map(|b| b.payload).collect::<Vec<_>>(),
            vec![10, 20, 30]
        );
        assert_eq!(q.completed_epoch(), 3);
        assert_eq!(q.reclaimed(), 3);
    }

    #[test]
    fn same_epoch_is_batched_into_one_bucket() {
        let mut q = EpochQuarantine::new(0);
        for i in 0..100 {
            assert!(q.defer(9, block(i, 32)));
        }
        assert_eq!(q.pending_buckets(), 1);
        assert_eq!(q.reclaim(9).len(), 100);
        assert_eq!(q.pending_buckets(), 0);
    }

    #[test]
    fn saturation_refuses_new_blocks_instead_of_growing_unbounded() {
        let mut q = EpochQuarantine::new(0);
        for e in 0..EpochQuarantine::MAX_PENDING_EPOCHS as u64 {
            assert!(q.defer(e, block(e as u32, 8)));
        }
        assert!(q.is_saturated());
        assert!(!q.defer(999, block(1, 8)));
        assert_eq!(q.dropped(), 1);
        assert_eq!(q.parked(), EpochQuarantine::MAX_PENDING_EPOCHS);
    }

    #[test]
    fn reclaim_into_is_allocation_free_for_the_caller() {
        let mut q = EpochQuarantine::new(0);
        q.defer(1, block(1, 16));
        q.defer(2, block(2, 16));
        let mut out = Vec::with_capacity(4);
        q.reclaim_into(2, &mut out);
        assert_eq!(out.len(), 2);
        assert_eq!(q.parked(), 0);
    }

    #[test]
    fn clear_drops_everything_for_device_lost() {
        let mut q = EpochQuarantine::new(0);
        q.defer(1, block(1, 16));
        q.clear();
        assert_eq!(q.parked(), 0);
        assert_eq!(q.parked_bytes(), 0);
        assert!(q.reclaim(100).is_empty());
    }

    #[test]
    fn peak_tracks_the_high_water_mark() {
        let mut q = EpochQuarantine::new(0);
        for i in 0..10 {
            q.defer(1, block(i, 16));
        }
        q.reclaim(1);
        q.defer(2, block(99, 16));
        assert_eq!(q.peak_parked(), 10);
        assert_eq!(q.parked(), 1);
    }
}
