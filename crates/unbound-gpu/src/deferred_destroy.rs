//! 面向在飞帧代次对齐的通用延迟销毁队列。
//!
//! 当 GPU 资源（图像、视图、显存、缓冲或 Bindless 槽位）在渲染过程中被替换或解绑时，
//! 不能在当前命令缓冲区仍处于在飞状态时立即销毁。本模块提供统一的纯 CPU FIFO 状态机
//! [`DeferredDestroyQueue`]，确保每个对象至少在 `frames_in_flight` 帧提交并退役后才触发回收回调。

use std::collections::VecDeque;

/// 按在飞帧代次对齐的通用延迟销毁队列（纯 CPU 状态机，便于无头单测）。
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
    /// 创建空的延迟销毁队列。
    #[must_use]
    pub const fn new() -> Self {
        Self {
            pending: VecDeque::new(),
        }
    }

    /// 将待销毁对象登记到队列中，至少在 `frames_in_flight` 帧提交并退役后才允许回收。
    pub fn defer(&mut self, current_frame: u64, frames_in_flight: u32, item: T) {
        let retire_at = current_frame.saturating_add(u64::from(frames_in_flight.max(1)));
        self.pending.push_back((retire_at, item));
    }

    /// 将当前帧命令缓冲区刚刚录制的瞬态资源登记到延迟销毁队列中，待本帧提交的围栏退役后回收。
    ///
    /// 帧初 `reclaim_deferred` 传入 `completed_generation = frame_index.saturating_add(1)`，
    /// 而录制阶段发生在 `frame_index` 递增之前；内部固定使用 `current_frame.saturating_add(1)`
    /// 与本帧提交代次精确对齐，防止 `Frame N` 录制的资源在 `Frame N+1` 帧初被提前销毁。
    pub fn defer_current_frame_submission(
        &mut self,
        current_frame: u64,
        frames_in_flight: u32,
        item: T,
    ) {
        self.defer(current_frame.saturating_add(1), frames_in_flight, item);
    }

    /// 取出全部在 `completed_frame` 代次时已安全退役的对象并交由回调销毁。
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

    /// 强制排空队列中全部对象（用于渲染器或设备空闲销毁阶段）。
    pub fn drain_all_with(&mut self, mut on_reclaim: impl FnMut(T)) {
        while let Some((_, item)) = self.pending.pop_front() {
            on_reclaim(item);
        }
    }

    /// 当前滞留等待退役的对象数量。
    #[must_use]
    pub fn len(&self) -> usize {
        self.pending.len()
    }

    /// 当前队列是否为空。
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.pending.is_empty()
    }

    /// 只读遍历当前滞留等待退役的所有对象（供显存统计汇总使用）。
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

        // 在第 1 帧解绑，frames_in_flight = 2 -> 需推进至第 3 代次方可回收。
        queue.defer(1, 2, 101);
        // 在第 2 帧解绑，frames_in_flight = 2 -> 需推进至第 4 代次方可回收。
        queue.defer(2, 2, 202);
        assert_eq!(queue.len(), 2);

        let mut reclaimed = Vec::new();
        // 第 1 次帧提交（completed_generation = 2）：均未到期。
        queue.drain_ready_with(2, |id| reclaimed.push(id));
        assert!(reclaimed.is_empty());
        assert_eq!(queue.len(), 2);

        // 第 2 次帧提交（completed_generation = 3）：仅 101 到期，202 继续保留。
        queue.drain_ready_with(3, |id| reclaimed.push(id));
        assert_eq!(reclaimed, vec![101]);
        assert_eq!(queue.len(), 1);

        // 第 3 次帧提交（completed_generation = 4）：202 到期。
        queue.drain_ready_with(4, |id| reclaimed.push(id));
        assert_eq!(reclaimed, vec![101, 202]);
        assert!(queue.is_empty());

        // `drain_all_with` 用于渲染器销毁时强制排空所有剩余条目。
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

        // Frame N 录制期间提交一次性瞬态 Staging 缓冲。
        queue.defer_current_frame_submission(frame_n, frames_in_flight, "frame-n-staging");
        assert_eq!(queue.len(), 1);

        // Frame N+1 帧初：completed_generation = (N + 1) + 1 = N + 2，Frame N 仍在飞，不得回收。
        let mut reclaimed = Vec::new();
        let frame_n_plus_1_completed = (frame_n + 1).saturating_add(1);
        queue.drain_ready_with(frame_n_plus_1_completed, |item| reclaimed.push(item));
        assert!(reclaimed.is_empty());
        assert_eq!(queue.len(), 1);

        // Frame N+2 帧初：completed_generation = (N + 2) + 1 = N + 3，Frame N 围栏已退役，精确回收。
        let frame_n_plus_2_completed = (frame_n + 2).saturating_add(1);
        queue.drain_ready_with(frame_n_plus_2_completed, |item| reclaimed.push(item));
        assert_eq!(reclaimed, vec!["frame-n-staging"]);
        assert!(queue.is_empty());

        // u64::MAX 饱和边界不得溢出。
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

        // Frame 10 帧前销毁 slot_a：仅入队，不得立即归还槽位。
        queue.defer(10, 2, (slot_a, "tex-a"));
        assert!(slots.is_allocated(slot_a));

        // 同帧/次帧新分配必须获得不同槽位，杜绝在飞帧采样到复用槽位的 UNDEFINED 图像。
        let slot_b = slots.allocate().expect("allocate slot_b");
        assert_ne!(slot_b, slot_a);
        assert!(slots.is_allocated(slot_b));

        // completed_generation = 11（上一在飞帧尚未退役）：不得解绑或归还。
        let mut events: Vec<(&'static str, u32)> = Vec::new();
        queue.drain_ready_with(11, |(slot, _)| {
            events.push(("unbind", slot));
            events.push(("destroy", slot));
            slots.release(slot);
            events.push(("release", slot));
        });
        assert!(events.is_empty());
        assert!(slots.is_allocated(slot_a));

        // completed_generation = 12（在飞帧围栏退役）：严格按 unbind -> destroy -> release 回收。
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

        // 模拟 release_drag_proxy_snapshot_slot：先登记外部槽位解绑，再登记共享快照 Arc 延迟退役。
        slot_unbinds.defer(1, 2, 7);
        snapshot_arcs.defer(1, 2, snap_1);
        slot_unbinds.defer(2, 2, 8);
        snapshot_arcs.defer(2, 2, snap_2);

        // completed_generation = 2 尚未越过 frames_in_flight = 2，两队列均不得提前回收。
        slot_unbinds.drain_ready_with(2, |slot| {
            log.lock().unwrap().push(format!("unbind:{slot}"));
        });
        snapshot_arcs.drain_ready_with(2, drop);
        assert!(log.lock().unwrap().is_empty());
        assert_eq!(slot_unbinds.len(), 2);
        assert_eq!(snapshot_arcs.len(), 2);

        // completed_generation = 3：先排空 deferred_external_slot_unbinds，再排空 deferred_shared_snapshot_arcs。
        slot_unbinds.drain_ready_with(3, |slot| {
            log.lock().unwrap().push(format!("unbind:{slot}"));
        });
        snapshot_arcs.drain_ready_with(3, drop);
        assert_eq!(*log.lock().unwrap(), vec!["unbind:7", "arc_drop:snap_1"]);
        assert_eq!(slot_unbinds.len(), 1);
        assert_eq!(snapshot_arcs.len(), 1);

        // 渲染器销毁阶段强制排空剩余条目，同样先解绑槽位再释放 Arc。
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
