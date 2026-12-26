use std::collections::VecDeque;

#[derive(Debug)]
pub struct DeferredDestroyQueue<T> {
    pending: VecDeque<(u64, T)>,
}

impl<T> Default for DeferredDestroyQueue<T> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T> DeferredDestroyQueue<T> {
    #[must_use]
    pub const fn new() -> Self {
        Self {
            pending: VecDeque::new(),
        }
    }

    pub fn defer(&mut self, current_frame: u64, frames_in_flight: u32, item: T) {
        let retire_at = current_frame.saturating_add(u64::from(frames_in_flight.max(1)));
        self.pending.push_back((retire_at, item));
    }

    pub fn defer_current_frame_submission(
        &mut self,
        current_frame: u64,
        frames_in_flight: u32,
        item: T,
    ) {
        self.defer(current_frame.saturating_add(1), frames_in_flight, item);
    }

    pub fn drain_ready_with(&mut self, completed_frame: u64, mut on_reclaim: impl FnMut(T)) {
        while let Some((retire_at, _)) = self.pending.front() {
            if *retire_at > completed_frame {
                break;
            }
            if let Some((_, item)) = self.pending.pop_front() {
                on_reclaim(item);
            }
        }
    }

    pub fn drain_all_with(&mut self, mut on_reclaim: impl FnMut(T)) {
        while let Some((_, item)) = self.pending.pop_front() {
            on_reclaim(item);
        }
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.pending.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.pending.is_empty()
    }

    pub fn iter(&self) -> impl Iterator<Item = &T> {
        self.pending.iter().map(|(_, item)| item)
    }
}

#[cfg(test)]
mod tests {
    use super::DeferredDestroyQueue;
    use crate::video::VideoDeferredDestroyQueue;

    #[test]
    fn deferred_destroy_queue_respects_frames_in_flight_generations() {
        let mut queue: DeferredDestroyQueue<u32> = DeferredDestroyQueue::new();
        assert!(queue.is_empty());

        queue.defer(1, 2, 101);
        queue.defer(2, 2, 202);
        assert_eq!(queue.len(), 2);

        let mut reclaimed = Vec::new();
        queue.drain_ready_with(2, |id| reclaimed.push(id));
        assert!(reclaimed.is_empty());
        assert_eq!(queue.len(), 2);

        queue.drain_ready_with(3, |id| reclaimed.push(id));
        assert_eq!(reclaimed, vec![101]);
        assert_eq!(queue.len(), 1);

        queue.drain_ready_with(4, |id| reclaimed.push(id));
        assert_eq!(reclaimed, vec![101, 202]);
        assert!(queue.is_empty());

        queue.defer(10, 3, 303);
        queue.defer(11, 3, 404);
        let mut flushed = Vec::new();
        queue.drain_all_with(|id| flushed.push(id));
        assert_eq!(flushed, vec![303, 404]);
        assert!(queue.is_empty());
    }

    #[test]
    fn video_deferred_destroy_queue_retires_after_frames_in_flight() {
        let mut queue = VideoDeferredDestroyQueue::new();
        assert!(queue.is_empty());

        queue.defer(10, 2, "frame10-surface");
        queue.defer(11, 2, "frame11-imported");
        assert_eq!(queue.len(), 2);

        let mut reclaimed = Vec::new();
        queue.drain_ready_with(11, |item| reclaimed.push(item));
        assert!(reclaimed.is_empty());
        assert_eq!(queue.len(), 2);

        queue.drain_ready_with(12, |item| reclaimed.push(item));
        assert_eq!(reclaimed, vec!["frame10-surface"]);
        assert_eq!(queue.len(), 1);

        queue.drain_all_with(|item| reclaimed.push(item));
        assert_eq!(reclaimed, vec!["frame10-surface", "frame11-imported"]);
        assert!(queue.is_empty());
    }

    #[test]
    fn frames_in_flight_zero_clamps_to_at_least_one_frame() {
        let mut queue = DeferredDestroyQueue::default();
        queue.defer(5, 0, "zero-flight");

        let mut reclaimed = Vec::new();
        queue.drain_ready_with(5, |item| reclaimed.push(item));
        assert!(reclaimed.is_empty());
        assert_eq!(queue.len(), 1);

        queue.drain_ready_with(6, |item| reclaimed.push(item));
        assert_eq!(reclaimed, vec!["zero-flight"]);
        assert!(queue.is_empty());
    }

    #[test]
    fn retire_generation_saturates_at_u64_max() {
        let mut queue = DeferredDestroyQueue::new();
        queue.defer(u64::MAX - 1, 4, "near-max");
        queue.defer(u64::MAX, 2, "at-max");

        let mut reclaimed = Vec::new();
        queue.drain_ready_with(u64::MAX - 1, |item| reclaimed.push(item));
        assert!(reclaimed.is_empty());
        assert_eq!(queue.len(), 2);

        queue.drain_ready_with(u64::MAX, |item| reclaimed.push(item));
        assert_eq!(reclaimed, vec!["near-max", "at-max"]);
        assert!(queue.is_empty());
    }

    #[test]
    fn partial_and_full_drain_preserve_fifo_order() {
        let mut queue = DeferredDestroyQueue::new();
        queue.defer(0, 1, 1);
        queue.defer(0, 1, 2);
        queue.defer(2, 2, 3);
        queue.defer(5, 2, 4);

        let mut reclaimed = Vec::new();
        queue.drain_ready_with(1, |item| reclaimed.push(item));
        assert_eq!(reclaimed, vec![1, 2]);
        assert_eq!(queue.len(), 2);

        queue.drain_ready_with(4, |item| reclaimed.push(item));
        assert_eq!(reclaimed, vec![1, 2, 3]);
        assert_eq!(queue.len(), 1);

        queue.drain_all_with(|item| reclaimed.push(item));
        assert_eq!(reclaimed, vec![1, 2, 3, 4]);
        assert!(queue.is_empty());
    }

    #[test]
    fn defer_current_frame_submission_aligns_with_frame_start_completed_generation() {
        let mut queue = DeferredDestroyQueue::new();
        let frame_n: u64 = 10;
        let frames_in_flight: u32 = 2;

        queue.defer_current_frame_submission(frame_n, frames_in_flight, "frame-n-staging");
        assert_eq!(queue.len(), 1);

        let mut reclaimed = Vec::new();
        let frame_n_plus_1_completed = (frame_n + 1).saturating_add(1);
        queue.drain_ready_with(frame_n_plus_1_completed, |item| reclaimed.push(item));
        assert!(reclaimed.is_empty());
        assert_eq!(queue.len(), 1);

        let frame_n_plus_2_completed = (frame_n + 2).saturating_add(1);
        queue.drain_ready_with(frame_n_plus_2_completed, |item| reclaimed.push(item));
        assert_eq!(reclaimed, vec!["frame-n-staging"]);
        assert!(queue.is_empty());

        queue.defer_current_frame_submission(u64::MAX, 2, "at-max");
        queue.drain_ready_with(u64::MAX - 1, |item| reclaimed.push(item));
        assert_eq!(queue.len(), 1);
        queue.drain_ready_with(u64::MAX, |item| reclaimed.push(item));
        assert_eq!(reclaimed, vec!["frame-n-staging", "at-max"]);
        assert!(queue.is_empty());
    }

    #[test]
    fn deferred_bindless_slot_retirement_prevents_reuse_until_fence_retires() {
        use crate::pipeline::ExternalTextureSlots;

        let mut slots = ExternalTextureSlots::new();
        let mut queue: DeferredDestroyQueue<(u32, &'static str)> = DeferredDestroyQueue::new();

        let slot_a = slots.allocate().expect("allocate slot_a");
        assert!(slots.is_allocated(slot_a));
        assert!(!slots.is_allocated(0));

        queue.defer(10, 2, (slot_a, "tex-a"));
        assert!(slots.is_allocated(slot_a));

        let slot_b = slots.allocate().expect("allocate slot_b");
        assert_ne!(slot_b, slot_a);
        assert!(slots.is_allocated(slot_b));

        let mut events: Vec<(&'static str, u32)> = Vec::new();
        queue.drain_ready_with(11, |(slot, _)| {
            events.push(("unbind", slot));
            events.push(("destroy", slot));
            slots.release(slot);
            events.push(("release", slot));
        });
        assert!(events.is_empty());
        assert!(slots.is_allocated(slot_a));

        queue.drain_ready_with(12, |(slot, _)| {
            events.push(("unbind", slot));
            events.push(("destroy", slot));
            assert!(slots.release(slot));
            events.push(("release", slot));
        });
        assert_eq!(
            events,
            vec![("unbind", slot_a), ("destroy", slot_a), ("release", slot_a)]
        );
        assert!(!slots.is_allocated(slot_a));
        assert_eq!(slots.allocate(), Some(slot_a));
    }

    #[test]
    fn external_texture_deferred_shared_snapshot_arc_retires_after_slot_unbind() {
        use std::sync::{Arc, Mutex};

        struct DropProbe {
            label: &'static str,
            log: Arc<Mutex<Vec<String>>>,
        }

        impl Drop for DropProbe {
            fn drop(&mut self) {
                self.log
                    .lock()
                    .unwrap()
                    .push(format!("arc_drop:{}", self.label));
            }
        }

        let log = Arc::new(Mutex::new(Vec::new()));
        let mut slot_unbinds: DeferredDestroyQueue<u32> = DeferredDestroyQueue::new();
        let mut snapshot_arcs: DeferredDestroyQueue<Arc<DropProbe>> = DeferredDestroyQueue::new();

        let snap_1 = Arc::new(DropProbe {
            label: "snap_1",
            log: Arc::clone(&log),
        });
        let snap_2 = Arc::new(DropProbe {
            label: "snap_2",
            log: Arc::clone(&log),
        });

        slot_unbinds.defer(1, 2, 7);
        snapshot_arcs.defer(1, 2, snap_1);
        slot_unbinds.defer(2, 2, 8);
        snapshot_arcs.defer(2, 2, snap_2);

        slot_unbinds.drain_ready_with(2, |slot| {
            log.lock().unwrap().push(format!("unbind:{slot}"));
        });
        snapshot_arcs.drain_ready_with(2, drop);
        assert!(log.lock().unwrap().is_empty());
        assert_eq!(slot_unbinds.len(), 2);
        assert_eq!(snapshot_arcs.len(), 2);

        slot_unbinds.drain_ready_with(3, |slot| {
            log.lock().unwrap().push(format!("unbind:{slot}"));
        });
        snapshot_arcs.drain_ready_with(3, drop);
        assert_eq!(*log.lock().unwrap(), vec!["unbind:7", "arc_drop:snap_1"]);
        assert_eq!(slot_unbinds.len(), 1);
        assert_eq!(snapshot_arcs.len(), 1);

        slot_unbinds.drain_all_with(|slot| {
            log.lock().unwrap().push(format!("unbind:{slot}"));
        });
        snapshot_arcs.drain_all_with(drop);
        assert_eq!(
            *log.lock().unwrap(),
            vec!["unbind:7", "arc_drop:snap_1", "unbind:8", "arc_drop:snap_2"]
        );
        assert!(slot_unbinds.is_empty());
        assert!(snapshot_arcs.is_empty());
    }
}
