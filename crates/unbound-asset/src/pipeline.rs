use crossbeam_channel::{Receiver, RecvTimeoutError, Sender, TryRecvError, TrySendError};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use crate::decode::{Decoder, KindDecoder};
use crate::ring::{StagingRef, StagingRing};
use crate::transfer::{AssetError, AssetId, AssetKind, DecodedAsset};

pub const DEFAULT_IDLE_TIMEOUT: Duration = Duration::from_secs(30);

const MAX_FAILURE_HISTORY: usize = 1024;

#[derive(Clone, Debug)]
pub struct PipelineConfig {
    pub workers: usize,
    pub slot_bytes: usize,
    pub frames: usize,
    pub queue_capacity: usize,
    pub idle_timeout: Duration,
    pub stage_in_ring: bool,
}

impl Default for PipelineConfig {
    fn default() -> Self {
        Self {
            workers: 2,
            slot_bytes: 4 << 20,
            frames: 3,
            queue_capacity: 256,
            idle_timeout: DEFAULT_IDLE_TIMEOUT,
            stage_in_ring: false,
        }
    }
}

struct Job {
    id: AssetId,
    kind: AssetKind,
    bytes: Vec<u8>,
}

#[derive(Clone, Debug)]
pub struct Completed {
    pub id: AssetId,
    pub asset: Option<DecodedAsset>,
    pub location: Option<StagingRef>,
    pub error: Option<String>,
}

impl Completed {
    #[must_use]
    pub const fn is_ready(&self) -> bool {
        self.error.is_none() && (self.asset.is_some() || self.location.is_some())
    }
}

struct Shared {
    decoder: Box<dyn Decoder>,
    ring: StagingRing,
    stage_in_ring: bool,
    idle_timeout: Duration,
    max_workers: usize,
    active_workers: AtomicUsize,
    staged_in_channel: AtomicUsize,
    epoch: Instant,
    last_activity_nanos: AtomicU64,
}

impl Shared {
    fn touch_activity(&self) {
        let nanos = self.epoch.elapsed().as_nanos().min(u64::MAX as u128) as u64;
        self.last_activity_nanos.store(nanos, Ordering::Release);
    }

    fn idle_elapsed(&self) -> Duration {
        let now = self.epoch.elapsed().as_nanos().min(u64::MAX as u128) as u64;
        let last = self.last_activity_nanos.load(Ordering::Acquire);
        Duration::from_nanos(now.saturating_sub(last))
    }
}

pub struct AssetPipeline {
    jobs: Sender<Job>,
    job_rx: Receiver<Job>,
    done_tx: Sender<Completed>,
    done: Receiver<Completed>,
    shared: Arc<Shared>,
    inflight: usize,
    failures: Vec<(AssetId, String)>,
}

impl AssetPipeline {
    #[must_use]
    pub fn new(config: PipelineConfig) -> Self {
        Self::with_decoder(config, Box::new(KindDecoder::new()))
    }

    #[must_use]
    pub fn with_decoder(config: PipelineConfig, decoder: Box<dyn Decoder>) -> Self {
        let (jobs, job_rx) = crossbeam_channel::bounded(config.queue_capacity.max(1));
        let (done_tx, done) = crossbeam_channel::unbounded();
        let shared = Arc::new(Shared {
            decoder,
            ring: StagingRing::new(config.slot_bytes, config.frames),
            stage_in_ring: config.stage_in_ring,
            idle_timeout: config.idle_timeout,
            max_workers: config.workers.max(1),
            active_workers: AtomicUsize::new(0),
            staged_in_channel: AtomicUsize::new(0),
            epoch: Instant::now(),
            last_activity_nanos: AtomicU64::new(0),
        });
        Self {
            jobs,
            job_rx,
            done_tx,
            done,
            shared,
            inflight: 0,
            failures: Vec::new(),
        }
    }

    pub fn request(
        &mut self,
        id: AssetId,
        kind: AssetKind,
        bytes: Vec<u8>,
    ) -> Result<(), AssetError> {
        match self.jobs.try_send(Job { id, kind, bytes }) {
            Ok(()) => {
                self.inflight += 1;
                self.shared.touch_activity();
                self.ensure_workers();
                Ok(())
            }
            Err(TrySendError::Full(_)) => Err(AssetError::QueueFull),
            Err(TrySendError::Disconnected(_)) => Err(AssetError::WorkerGone),
        }
    }

    fn ensure_workers(&self) {
        let desired = self.inflight.min(self.shared.max_workers).max(1);
        loop {
            let current = self.shared.active_workers.load(Ordering::Acquire);
            if current >= desired {
                return;
            }
            if self
                .shared
                .active_workers
                .compare_exchange_weak(current, current + 1, Ordering::AcqRel, Ordering::Acquire)
                .is_ok()
            {
                let job_rx = self.job_rx.clone();
                let done_tx = self.done_tx.clone();
                let shared = Arc::clone(&self.shared);
                if std::thread::Builder::new()
                    .name("unbound-asset-worker".to_owned())
                    .spawn(move || worker_loop(job_rx, done_tx, shared))
                    .is_err()
                {
                    self.shared.active_workers.fetch_sub(1, Ordering::AcqRel);
                    return;
                }
            }
        }
    }

    fn record_failure(&mut self, id: AssetId, error: &str) {
        if self.failures.len() >= MAX_FAILURE_HISTORY {
            let drop_count = MAX_FAILURE_HISTORY / 2;
            self.failures.drain(..drop_count);
        }
        self.failures.push((id, error.to_owned()));
    }

    pub fn poll(&mut self) -> Result<Vec<Completed>, AssetError> {
        let mut out = Vec::new();
        let mut returned_staged = false;
        loop {
            match self.done.try_recv() {
                Ok(completed) => {
                    self.inflight = self.inflight.saturating_sub(1);
                    if completed.location.is_some() {
                        returned_staged = true;
                        self.shared.staged_in_channel.fetch_sub(1, Ordering::AcqRel);
                    }
                    if let Some(error) = &completed.error {
                        self.record_failure(completed.id, error);
                    }
                    out.push(completed);
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    if self.inflight > 0 {
                        return Err(AssetError::WorkerGone);
                    }
                    break;
                }
            }
        }
        if self.inflight == 0 && !returned_staged {
            let _ = self.reclaim_idle();
        } else if self.inflight > 0 && self.worker_count() == 0 && !self.job_rx.is_empty() {
            self.ensure_workers();
        }
        Ok(out)
    }

    pub fn drain(&mut self) -> Result<Vec<Completed>, AssetError> {
        let mut out = Vec::with_capacity(self.inflight);
        while self.inflight > 0 {
            if self.worker_count() == 0 && self.done.is_empty() {
                self.ensure_workers();
                if self.worker_count() == 0 && self.done.is_empty() {
                    return Err(AssetError::WorkerGone);
                }
            }
            match self.done.recv() {
                Ok(completed) => {
                    self.inflight = self.inflight.saturating_sub(1);
                    if completed.location.is_some() {
                        self.shared.staged_in_channel.fetch_sub(1, Ordering::AcqRel);
                    }
                    if let Some(error) = &completed.error {
                        self.record_failure(completed.id, error);
                    }
                    out.push(completed);
                }
                Err(_) => return Err(AssetError::WorkerGone),
            }
        }
        Ok(out)
    }

    #[must_use]
    pub fn staging(&self) -> &StagingRing {
        &self.shared.ring
    }

    #[must_use]
    pub fn worker_count(&self) -> usize {
        self.shared.active_workers.load(Ordering::Acquire)
    }

    #[must_use]
    pub const fn inflight(&self) -> usize {
        self.inflight
    }

    #[must_use]
    pub fn failures(&self) -> &[(AssetId, String)] {
        &self.failures
    }

    pub fn begin_frame(&self) {
        self.shared.ring.begin_frame();
        let _ = self.reclaim_idle();
    }

    pub fn reclaim_idle(&self) -> usize {
        if self.shared.ring.allocated_bytes() == 0
            || self.inflight > 0
            || self.worker_count() > 0
            || self.shared.staged_in_channel.load(Ordering::Acquire) > 0
        {
            return 0;
        }
        if self.shared.idle_elapsed() >= self.shared.idle_timeout {
            self.shared.ring.reclaim()
        } else {
            0
        }
    }
}

fn process_job(job: Job, done: &Sender<Completed>, shared: &Shared) -> bool {
    let outcome = match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        shared.decoder.decode(job.kind, &job.bytes)
    })) {
        Ok(res) => res,
        Err(_) => Err(AssetError::Decode("decode worker panicked".to_owned())),
    };
    let mut staged_location = false;
    let completed = match outcome {
        Ok(asset) if shared.stage_in_ring => {
            let location = shared.ring.write(&asset.bytes);
            staged_location = location.is_ok();
            Completed {
                id: job.id,
                asset: None,
                location: location.ok(),
                error: location.err().map(|error| error.to_string()),
            }
        }
        Ok(asset) => Completed {
            id: job.id,
            asset: Some(asset),
            location: None,
            error: None,
        },
        Err(error) => Completed {
            id: job.id,
            asset: None,
            location: None,
            error: Some(error.to_string()),
        },
    };
    if staged_location {
        shared.staged_in_channel.fetch_add(1, Ordering::AcqRel);
    }
    shared.touch_activity();
    let sent = done.send(completed).is_ok();
    if !sent && staged_location {
        shared.staged_in_channel.fetch_sub(1, Ordering::AcqRel);
    }
    sent
}

struct WorkerCountGuard<'a> {
    shared: &'a Shared,
    armed: bool,
}

impl Drop for WorkerCountGuard<'_> {
    fn drop(&mut self) {
        if self.armed {
            self.shared.active_workers.fetch_sub(1, Ordering::AcqRel);
        }
    }
}

fn worker_loop(jobs: Receiver<Job>, done: Sender<Completed>, shared: Arc<Shared>) {
    let mut guard = WorkerCountGuard {
        shared: &shared,
        armed: true,
    };
    loop {
        match jobs.recv_timeout(shared.idle_timeout) {
            Ok(job) => {
                if !process_job(job, &done, &shared) {
                    return;
                }
            }
            Err(RecvTimeoutError::Timeout) => {
                if let Ok(job) = jobs.try_recv() {
                    if !process_job(job, &done, &shared) {
                        return;
                    }
                    continue;
                }
                let prev = shared.active_workers.fetch_sub(1, Ordering::AcqRel);
                if prev == 1 && !jobs.is_empty() {
                    shared.active_workers.fetch_add(1, Ordering::AcqRel);
                    continue;
                }
                guard.armed = false;
                if prev == 1
                    && shared.active_workers.load(Ordering::Acquire) == 0
                    && shared.staged_in_channel.load(Ordering::Acquire) == 0
                    && shared.idle_elapsed() >= shared.idle_timeout
                {
                    let _ = shared.ring.reclaim();
                }
                return;
            }
            Err(RecvTimeoutError::Disconnected) => {
                return;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    struct SlowDecoder {
        delay: Duration,
    }

    impl Decoder for SlowDecoder {
        fn decode(&self, kind: AssetKind, bytes: &[u8]) -> Result<DecodedAsset, AssetError> {
            let start = Instant::now();
            while start.elapsed() < self.delay {
                std::hint::spin_loop();
            }
            Ok(DecodedAsset {
                kind,
                bytes: bytes.to_vec(),
                width: 1,
                height: 1,
            })
        }
    }

    fn config() -> PipelineConfig {
        PipelineConfig {
            workers: 2,
            slot_bytes: 64 * 1024,
            frames: 3,
            queue_capacity: 64,
            idle_timeout: Duration::from_secs(30),
            stage_in_ring: true,
        }
    }

    #[test]
    fn an_asset_is_decoded_in_the_background_and_staged() {
        let mut pipeline = AssetPipeline::new(config());
        pipeline
            .request(AssetId(1), AssetKind::Raw, b"hello".to_vec())
            .unwrap();
        let done = pipeline.drain().unwrap();
        assert_eq!(done.len(), 1);
        assert!(done[0].is_ready());
        assert!(
            done[0].asset.is_none(),
            "staged result must not duplicate bytes in Completed::asset"
        );
        let location = done[0].location.unwrap();
        assert_eq!(
            pipeline.staging().with(location, |bytes| bytes.to_vec()),
            Some(b"hello".to_vec()),
            "the decoded bytes must be in the staging ring"
        );
    }

    #[test]
    fn the_main_thread_never_waits_for_the_decode() {
        let mut pipeline = AssetPipeline::with_decoder(
            config(),
            Box::new(SlowDecoder {
                delay: Duration::from_millis(40),
            }),
        );
        let start = Instant::now();
        for index in 0..8 {
            pipeline
                .request(AssetId(index), AssetKind::Raw, vec![0u8; 16])
                .unwrap();
        }
        let elapsed = start.elapsed();
        assert!(
            elapsed < Duration::from_millis(10),
            "enqueueing blocked for {elapsed:?}"
        );
        let done = pipeline.drain().unwrap();
        assert_eq!(done.len(), 8);
    }

    #[test]
    fn a_failing_decode_is_reported_without_killing_the_worker() {
        struct FailingDecoder;
        impl Decoder for FailingDecoder {
            fn decode(&self, _kind: AssetKind, _bytes: &[u8]) -> Result<DecodedAsset, AssetError> {
                Err(AssetError::Decode("nope".into()))
            }
        }
        let mut pipeline = AssetPipeline::with_decoder(config(), Box::new(FailingDecoder));
        pipeline
            .request(AssetId(7), AssetKind::Raw, b"x".to_vec())
            .unwrap();
        let done = pipeline.drain().unwrap();
        assert_eq!(done.len(), 1);
        assert!(!done[0].is_ready());
        assert!(done[0].error.is_some());
        assert_eq!(pipeline.failures().len(), 1);
    }

    #[test]
    fn a_full_queue_refuses_work_instead_of_blocking() {
        let mut pipeline = AssetPipeline::with_decoder(
            PipelineConfig {
                workers: 1,
                slot_bytes: 1024,
                frames: 2,
                queue_capacity: 2,
                idle_timeout: Duration::from_secs(30),
                stage_in_ring: false,
            },
            Box::new(SlowDecoder {
                delay: Duration::from_millis(50),
            }),
        );
        let mut refused = 0;
        for index in 0..16 {
            if pipeline
                .request(AssetId(index), AssetKind::Raw, vec![0u8; 4])
                .is_err()
            {
                refused += 1;
            }
        }
        assert!(refused > 0, "a saturated queue must refuse work");
    }

    #[test]
    fn a_frame_advance_moves_the_staging_ring_to_the_next_slot() {
        let mut pipeline = AssetPipeline::new(config());
        pipeline
            .request(AssetId(1), AssetKind::Raw, b"a".to_vec())
            .unwrap();
        let done = pipeline.drain().unwrap();
        assert_eq!(done[0].location.unwrap().slot, 0);
        pipeline.begin_frame();
        pipeline
            .request(AssetId(2), AssetKind::Raw, b"b".to_vec())
            .unwrap();
        let done = pipeline.drain().unwrap();
        assert_eq!(done[0].location.unwrap().slot, 1);
    }

    #[test]
    fn zero_request_pipeline_allocates_zero_bytes_and_zero_workers() {
        let pipeline = AssetPipeline::new(PipelineConfig::default());
        assert_eq!(pipeline.staging().allocated_bytes(), 0);
        assert_eq!(pipeline.worker_count(), 0);
        pipeline.begin_frame();
        assert_eq!(pipeline.staging().allocated_bytes(), 0);
        assert_eq!(pipeline.worker_count(), 0);
    }

    #[test]
    fn default_mode_holds_single_copy_in_completed_asset_only() {
        let mut pipeline = AssetPipeline::new(PipelineConfig::default());
        pipeline
            .request(AssetId(42), AssetKind::Raw, b"single-copy".to_vec())
            .unwrap();
        let done = pipeline.drain().unwrap();
        assert_eq!(done.len(), 1);
        assert!(done[0].is_ready());
        assert!(done[0].location.is_none());
        assert_eq!(pipeline.staging().allocated_bytes(), 0);
        let asset = done[0].asset.as_ref().unwrap();
        assert_eq!(asset.bytes, b"single-copy");
    }

    #[test]
    fn idle_pipeline_reclaims_workers_and_staging_slots() {
        let mut pipeline = AssetPipeline::new(PipelineConfig {
            workers: 2,
            slot_bytes: 4096,
            frames: 2,
            queue_capacity: 16,
            idle_timeout: Duration::from_millis(25),
            stage_in_ring: true,
        });
        assert_eq!(pipeline.worker_count(), 0);
        assert_eq!(pipeline.staging().allocated_bytes(), 0);

        pipeline
            .request(AssetId(9), AssetKind::Raw, b"ephemeral".to_vec())
            .unwrap();
        let done = pipeline.drain().unwrap();
        assert!(done[0].is_ready());
        assert!(done[0].asset.is_none());
        assert!(done[0].location.is_some());
        assert_eq!(pipeline.staging().allocated_bytes(), 4096);

        let deadline = Instant::now() + Duration::from_secs(2);
        while Instant::now() < deadline {
            if pipeline.worker_count() == 0 && pipeline.staging().allocated_bytes() == 0 {
                break;
            }
            let _ = pipeline.reclaim_idle();
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(pipeline.worker_count(), 0);
        assert_eq!(pipeline.staging().allocated_bytes(), 0);

        pipeline
            .request(AssetId(10), AssetKind::Raw, b"respawn".to_vec())
            .unwrap();
        let done = pipeline.drain().unwrap();
        assert!(done[0].is_ready());
        let location = done[0].location.unwrap();
        assert_eq!(
            pipeline.staging().with(location, |bytes| bytes.to_vec()),
            Some(b"respawn".to_vec())
        );
    }

    #[test]
    fn idle_worker_exit_preserves_unpolled_staged_ref() {
        let mut pipeline = AssetPipeline::new(PipelineConfig {
            workers: 1,
            slot_bytes: 4096,
            frames: 2,
            queue_capacity: 16,
            idle_timeout: Duration::from_millis(25),
            stage_in_ring: true,
        });
        pipeline
            .request(AssetId(11), AssetKind::Raw, b"pending-ref".to_vec())
            .unwrap();

        let deadline = Instant::now() + Duration::from_secs(2);
        while Instant::now() < deadline && pipeline.worker_count() > 0 {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(pipeline.worker_count(), 0);
        assert_eq!(pipeline.staging().allocated_bytes(), 4096);

        let done = pipeline.poll().unwrap();
        assert_eq!(done.len(), 1);
        let location = done[0].location.unwrap();
        assert_eq!(
            pipeline.staging().with(location, |bytes| bytes.to_vec()),
            Some(b"pending-ref".to_vec())
        );
        let _ = pipeline.reclaim_idle();
        assert_eq!(pipeline.staging().allocated_bytes(), 0);
    }

    #[test]
    fn failure_history_is_bounded_to_prevent_unbounded_growth() {
        struct AlwaysFailDecoder;
        impl Decoder for AlwaysFailDecoder {
            fn decode(&self, _kind: AssetKind, _bytes: &[u8]) -> Result<DecodedAsset, AssetError> {
                Err(AssetError::Decode("bad asset".to_owned()))
            }
        }
        let mut pipeline = AssetPipeline::with_decoder(
            PipelineConfig {
                workers: 2,
                queue_capacity: 256,
                stage_in_ring: false,
                ..config()
            },
            Box::new(AlwaysFailDecoder),
        );
        for batch in 0..10u32 {
            for offset in 0..150u32 {
                let id = AssetId(batch * 150 + offset);
                pipeline.request(id, AssetKind::Raw, Vec::new()).unwrap();
            }
            let _ = pipeline.drain().unwrap();
        }
        assert!(pipeline.failures().len() <= MAX_FAILURE_HISTORY);
        assert!(!pipeline.failures().is_empty());
    }

    #[test]
    fn panicking_decoder_is_isolated_and_does_not_hang_drain() {
        struct PanicOnCommandDecoder;
        impl Decoder for PanicOnCommandDecoder {
            fn decode(&self, _kind: AssetKind, bytes: &[u8]) -> Result<DecodedAsset, AssetError> {
                assert!(bytes != b"panic", "simulated decoder panic");
                Ok(DecodedAsset::raw(bytes.to_vec()))
            }
        }
        let mut pipeline = AssetPipeline::with_decoder(
            PipelineConfig {
                workers: 1,
                stage_in_ring: false,
                ..config()
            },
            Box::new(PanicOnCommandDecoder),
        );
        pipeline
            .request(AssetId(101), AssetKind::Raw, b"panic".to_vec())
            .unwrap();
        pipeline
            .request(AssetId(102), AssetKind::Raw, b"ok".to_vec())
            .unwrap();
        let done = pipeline.drain().unwrap();
        assert_eq!(done.len(), 2);
        let failed = done.iter().find(|item| item.id == AssetId(101)).unwrap();
        assert!(!failed.is_ready());
        assert!(failed.error.is_some());
        let ok = done.iter().find(|item| item.id == AssetId(102)).unwrap();
        assert!(ok.is_ready());
        assert_eq!(pipeline.failures().len(), 1);
        assert_eq!(pipeline.failures()[0].0, AssetId(101));
    }
}
