use std::any::Any;
use std::collections::{HashMap, VecDeque};
use std::fmt;
use std::num::NonZeroUsize;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::capability::{
    CapabilityError, CapabilityHandler, CapabilityProvider, CapabilityRegistry, CapabilityResult,
    CapabilityRisk, CapabilitySpec, ExecutionMode, InvocationContext, validate_capability_name,
};

pub const CAPABILITY_JOB_STATUS: &str = "job.status";
pub const CAPABILITY_JOB_CANCEL: &str = "job.cancel";
pub const CAPABILITY_JOB_LIST: &str = "job.list";
pub const JOB_CAPABILITY_PROVIDER_ID: &str = "unbound-app.jobs";
pub const DEFAULT_MAX_RETAINED_COMPLETED_JOBS: usize = 256;
pub const DEFAULT_COMPLETED_JOB_TTL: Duration = Duration::from_secs(600);
pub const DEFAULT_BUSY_RETRY_AFTER_MS: u64 = 500;

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct JobId(String);

impl JobId {
    pub fn new(id: impl Into<String>) -> Result<Self, CapabilityError> {
        let id = id.into();
        if id.trim().is_empty() {
            return Err(CapabilityError::invalid_input("job_id must not be empty"));
        }
        Ok(Self(id))
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for JobId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl AsRef<str> for JobId {
    fn as_ref(&self) -> &str {
        &self.0
    }
}

impl From<JobId> for String {
    fn from(value: JobId) -> Self {
        value.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum JobState {
    Pending,
    Running,
    Succeeded,
    Failed,
    Cancelled,
}

pub type JobStatus = JobState;

impl JobState {
    #[must_use]
    pub const fn is_terminal(self) -> bool {
        matches!(self, Self::Succeeded | Self::Failed | Self::Cancelled)
    }

    #[must_use]
    pub const fn is_active(self) -> bool {
        matches!(self, Self::Pending | Self::Running)
    }

    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Running => "running",
            Self::Succeeded => "succeeded",
            Self::Failed => "failed",
            Self::Cancelled => "cancelled",
        }
    }

    #[must_use]
    pub fn parse_name(raw: &str) -> Option<Self> {
        match raw {
            "pending" => Some(Self::Pending),
            "running" => Some(Self::Running),
            "succeeded" => Some(Self::Succeeded),
            "failed" => Some(Self::Failed),
            "cancelled" => Some(Self::Cancelled),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct JobSnapshot {
    pub job_id: JobId,
    pub capability: String,
    pub state: JobState,
    pub progress: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stage: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    pub cancel_requested: bool,
    pub created_at_ms: u64,
    pub updated_at_ms: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub finished_at_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub result: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<CapabilityError>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct JobHandle {
    pub job_id: JobId,
    pub capability: String,
    pub state: JobState,
    pub created_at_ms: u64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct JobListFilter {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state: Option<JobState>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub capability: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<usize>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct JobManagerConfig {
    pub max_concurrent_jobs: usize,
    pub max_retained_completed_jobs: usize,
    pub completed_job_ttl: Duration,
    pub busy_retry_after_ms: Option<u64>,
}

impl Default for JobManagerConfig {
    fn default() -> Self {
        let max_concurrent_jobs = thread::available_parallelism()
            .map_or(4, NonZeroUsize::get)
            .clamp(2, 16);
        Self {
            max_concurrent_jobs,
            max_retained_completed_jobs: DEFAULT_MAX_RETAINED_COMPLETED_JOBS,
            completed_job_ttl: DEFAULT_COMPLETED_JOB_TTL,
            busy_retry_after_ms: Some(DEFAULT_BUSY_RETRY_AFTER_MS),
        }
    }
}

impl JobManagerConfig {
    #[must_use]
    pub const fn with_max_concurrent_jobs(mut self, max_concurrent_jobs: usize) -> Self {
        self.max_concurrent_jobs = max_concurrent_jobs;
        self
    }

    #[must_use]
    pub const fn with_max_retained_completed_jobs(
        mut self,
        max_retained_completed_jobs: usize,
    ) -> Self {
        self.max_retained_completed_jobs = max_retained_completed_jobs;
        self
    }

    #[must_use]
    pub const fn with_completed_job_ttl(mut self, completed_job_ttl: Duration) -> Self {
        self.completed_job_ttl = completed_job_ttl;
        self
    }

    #[must_use]
    pub const fn with_busy_retry_after_ms(mut self, retry_after_ms: Option<u64>) -> Self {
        self.busy_retry_after_ms = retry_after_ms;
        self
    }

    pub fn validate(&self) -> Result<(), CapabilityError> {
        if self.max_concurrent_jobs == 0 {
            return Err(CapabilityError::invalid_input(
                "max_concurrent_jobs must be at least 1",
            ));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Default)]
pub struct CancellationToken {
    cancelled: Arc<AtomicBool>,
}

pub type CancelToken = CancellationToken;

impl CancellationToken {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Release);
    }

    #[must_use]
    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Acquire)
    }
}

#[derive(Clone)]
pub struct JobProgressReporter {
    job_id: JobId,
    inner: Arc<JobManagerInner>,
}

pub type ProgressReporter = JobProgressReporter;

impl fmt::Debug for JobProgressReporter {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("JobProgressReporter")
            .field("job_id", &self.job_id)
            .finish()
    }
}

impl JobProgressReporter {
    #[must_use]
    pub fn job_id(&self) -> &JobId {
        &self.job_id
    }

    pub fn report(&self, progress: f32, stage: Option<String>, message: Option<String>) {
        let normalized = normalize_progress(progress);
        let now_ms = current_unix_ms();
        let mut store = self.inner.lock_store();
        if let Some(entry) = store.entries.get_mut(&self.job_id) {
            if entry.snapshot.state.is_terminal() {
                return;
            }
            if let Some(clamped) = normalized {
                entry.snapshot.progress = clamped;
            }
            if stage.is_some() {
                entry.snapshot.stage = stage;
            }
            if message.is_some() {
                entry.snapshot.message = message;
            }
            entry.snapshot.updated_at_ms = now_ms;
        }
    }

    pub fn set_progress(&self, progress: f32) {
        self.report(progress, None, None);
    }

    pub fn set_stage(&self, stage: impl Into<String>) {
        let now_ms = current_unix_ms();
        let mut store = self.inner.lock_store();
        if let Some(entry) = store.entries.get_mut(&self.job_id) {
            if entry.snapshot.state.is_terminal() {
                return;
            }
            entry.snapshot.stage = Some(stage.into());
            entry.snapshot.updated_at_ms = now_ms;
        }
    }

    pub fn set_message(&self, message: impl Into<String>) {
        let now_ms = current_unix_ms();
        let mut store = self.inner.lock_store();
        if let Some(entry) = store.entries.get_mut(&self.job_id) {
            if entry.snapshot.state.is_terminal() {
                return;
            }
            entry.snapshot.message = Some(message.into());
            entry.snapshot.updated_at_ms = now_ms;
        }
    }
}

struct JobEntry {
    seq: u64,
    snapshot: JobSnapshot,
    cancel_token: CancellationToken,
    completed_at: Option<Instant>,
    slot_released: bool,
}

#[derive(Default)]
struct JobStore {
    entries: HashMap<JobId, JobEntry>,
    completed_order: VecDeque<JobId>,
    active_count: usize,
}

struct JobManagerInner {
    config: JobManagerConfig,
    next_seq: AtomicU64,
    store: Mutex<JobStore>,
    completion_cv: Condvar,
}

impl JobManagerInner {
    fn lock_store(&self) -> std::sync::MutexGuard<'_, JobStore> {
        self.store.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

struct ActiveSlotGuard {
    job_id: JobId,
    inner: Arc<JobManagerInner>,
    completed: bool,
}

impl ActiveSlotGuard {
    fn complete(mut self, state: JobState, result: Option<Value>, error: Option<CapabilityError>) {
        let now = Instant::now();
        let now_ms = current_unix_ms();
        let mut store = self.inner.lock_store();
        finish_job_locked(
            &mut store,
            &self.inner.config,
            &self.job_id,
            state,
            result,
            error,
            now,
            now_ms,
        );
        self.completed = true;
        self.inner.completion_cv.notify_all();
    }
}

impl Drop for ActiveSlotGuard {
    fn drop(&mut self) {
        if self.completed {
            return;
        }
        let now = Instant::now();
        let now_ms = current_unix_ms();
        let mut store = self.inner.lock_store();
        finish_job_locked(
            &mut store,
            &self.inner.config,
            &self.job_id,
            JobState::Failed,
            None,
            Some(CapabilityError::internal(format!(
                "job '{}' terminated before recording completion",
                self.job_id
            ))),
            now,
            now_ms,
        );
        self.inner.completion_cv.notify_all();
    }
}

#[derive(Clone)]
pub struct JobManager {
    inner: Arc<JobManagerInner>,
}

impl fmt::Debug for JobManager {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("JobManager")
            .field("config", &self.inner.config)
            .field("active_count", &self.active_count())
            .field("total_count", &self.total_count())
            .finish()
    }
}

impl Default for JobManager {
    fn default() -> Self {
        Self::with_defaults()
    }
}

impl JobManager {
    pub fn try_new(config: JobManagerConfig) -> Result<Self, CapabilityError> {
        config.validate()?;
        Ok(Self {
            inner: Arc::new(JobManagerInner {
                config,
                next_seq: AtomicU64::new(1),
                store: Mutex::new(JobStore::default()),
                completion_cv: Condvar::new(),
            }),
        })
    }

    #[must_use]
    pub fn with_defaults() -> Self {
        Self {
            inner: Arc::new(JobManagerInner {
                config: JobManagerConfig::default(),
                next_seq: AtomicU64::new(1),
                store: Mutex::new(JobStore::default()),
                completion_cv: Condvar::new(),
            }),
        }
    }

    #[must_use]
    pub fn config(&self) -> JobManagerConfig {
        self.inner.config
    }

    #[must_use]
    pub fn active_count(&self) -> usize {
        self.inner.lock_store().active_count
    }

    #[must_use]
    pub fn total_count(&self) -> usize {
        self.inner.lock_store().entries.len()
    }

    pub fn submit<F>(
        &self,
        capability: impl Into<String>,
        work: F,
    ) -> Result<JobHandle, CapabilityError>
    where
        F: FnOnce(CancellationToken, JobProgressReporter) -> CapabilityResult + Send + 'static,
    {
        let capability = capability.into();
        validate_capability_name(&capability)?;

        let now = Instant::now();
        let now_ms = current_unix_ms();
        let seq = self.inner.next_seq.fetch_add(1, Ordering::Relaxed);
        let job_id = JobId(format!("job_{seq:016x}"));
        let cancel_token = CancellationToken::new();

        {
            let mut store = self.inner.lock_store();
            prune_completed_locked(&mut store, &self.inner.config, now);
            if store.active_count >= self.inner.config.max_concurrent_jobs {
                return Err(CapabilityError::busy(
                    format!(
                        "job concurrency limit ({}) reached",
                        self.inner.config.max_concurrent_jobs
                    ),
                    self.inner.config.busy_retry_after_ms,
                ));
            }

            let snapshot = JobSnapshot {
                job_id: job_id.clone(),
                capability: capability.clone(),
                state: JobState::Pending,
                progress: 0.0,
                stage: None,
                message: None,
                cancel_requested: false,
                created_at_ms: now_ms,
                updated_at_ms: now_ms,
                finished_at_ms: None,
                result: None,
                error: None,
            };
            store.entries.insert(
                job_id.clone(),
                JobEntry {
                    seq,
                    snapshot,
                    cancel_token: cancel_token.clone(),
                    completed_at: None,
                    slot_released: false,
                },
            );
            store.active_count += 1;
        }

        let worker_inner = Arc::clone(&self.inner);
        let worker_job_id = job_id.clone();
        let reporter = JobProgressReporter {
            job_id: job_id.clone(),
            inner: Arc::clone(&self.inner),
        };
        let thread_name = format!("unbound-job-{seq}");
        let spawn_result = thread::Builder::new().name(thread_name).spawn(move || {
            let guard = ActiveSlotGuard {
                job_id: worker_job_id.clone(),
                inner: Arc::clone(&worker_inner),
                completed: false,
            };

            let should_run = {
                let mut store = worker_inner.lock_store();
                if let Some(entry) = store.entries.get_mut(&worker_job_id) {
                    if entry.snapshot.state.is_terminal() {
                        false
                    } else if cancel_token.is_cancelled() {
                        let ts = current_unix_ms();
                        finish_job_locked(
                            &mut store,
                            &worker_inner.config,
                            &worker_job_id,
                            JobState::Cancelled,
                            None,
                            None,
                            Instant::now(),
                            ts,
                        );
                        worker_inner.completion_cv.notify_all();
                        false
                    } else {
                        entry.snapshot.state = JobState::Running;
                        entry.snapshot.updated_at_ms = current_unix_ms();
                        true
                    }
                } else {
                    false
                }
            };

            if !should_run {
                let mut completed_guard = guard;
                completed_guard.completed = true;
                return;
            }

            let token_for_work = cancel_token.clone();
            let outcome = catch_unwind(AssertUnwindSafe(move || work(token_for_work, reporter)));

            match outcome {
                Ok(Ok(value)) => {
                    if cancel_token.is_cancelled() {
                        guard.complete(JobState::Cancelled, None, None);
                    } else {
                        guard.complete(JobState::Succeeded, Some(value), None);
                    }
                }
                Ok(Err(err)) => {
                    if cancel_token.is_cancelled() {
                        guard.complete(JobState::Cancelled, None, None);
                    } else {
                        guard.complete(JobState::Failed, None, Some(err));
                    }
                }
                Err(payload) => {
                    let panic_msg = extract_panic_message(payload.as_ref());
                    guard.complete(
                        JobState::Failed,
                        None,
                        Some(CapabilityError::internal(format!(
                            "job '{}' panicked: {panic_msg}",
                            worker_job_id
                        ))),
                    );
                }
            }
        });

        if let Err(err) = spawn_result {
            let mut store = self.inner.lock_store();
            if let Some(entry) = store.entries.remove(&job_id)
                && !entry.slot_released
            {
                store.active_count = store.active_count.saturating_sub(1);
            }
            return Err(CapabilityError::internal(format!(
                "failed to spawn worker thread for job '{job_id}': {err}"
            )));
        }

        Ok(JobHandle {
            job_id,
            capability,
            state: JobState::Pending,
            created_at_ms: now_ms,
        })
    }

    pub fn status(&self, job_id: &JobId) -> Result<JobSnapshot, CapabilityError> {
        let now = Instant::now();
        let mut store = self.inner.lock_store();
        prune_completed_locked(&mut store, &self.inner.config, now);
        store
            .entries
            .get(job_id)
            .map(|entry| entry.snapshot.clone())
            .ok_or_else(|| {
                CapabilityError::not_found(
                    format!("job '{job_id}' not found"),
                    Some(CAPABILITY_JOB_STATUS.to_owned()),
                )
            })
    }

    pub fn cancel(&self, job_id: &JobId) -> Result<JobSnapshot, CapabilityError> {
        let now = Instant::now();
        let now_ms = current_unix_ms();
        let mut store = self.inner.lock_store();
        prune_completed_locked(&mut store, &self.inner.config, now);

        let current_state = match store.entries.get_mut(job_id) {
            Some(entry) => {
                if entry.snapshot.state.is_terminal() {
                    return Ok(entry.snapshot.clone());
                }
                entry.cancel_token.cancel();
                entry.snapshot.cancel_requested = true;
                entry.snapshot.updated_at_ms = now_ms;
                entry.snapshot.state
            }
            None => {
                return Err(CapabilityError::not_found(
                    format!("job '{job_id}' not found"),
                    Some(CAPABILITY_JOB_CANCEL.to_owned()),
                ));
            }
        };

        if current_state == JobState::Pending {
            finish_job_locked(
                &mut store,
                &self.inner.config,
                job_id,
                JobState::Cancelled,
                None,
                None,
                now,
                now_ms,
            );
            self.inner.completion_cv.notify_all();
        }

        store
            .entries
            .get(job_id)
            .map(|entry| entry.snapshot.clone())
            .ok_or_else(|| {
                CapabilityError::not_found(
                    format!("job '{job_id}' not found"),
                    Some(CAPABILITY_JOB_CANCEL.to_owned()),
                )
            })
    }

    #[must_use]
    pub fn list(&self, filter: &JobListFilter) -> Vec<JobSnapshot> {
        let now = Instant::now();
        let mut store = self.inner.lock_store();
        prune_completed_locked(&mut store, &self.inner.config, now);

        let mut matched: Vec<(u64, JobSnapshot)> = store
            .entries
            .values()
            .filter(|entry| {
                if let Some(state) = filter.state
                    && entry.snapshot.state != state
                {
                    return false;
                }
                if let Some(cap) = filter.capability.as_deref()
                    && entry.snapshot.capability != cap
                {
                    return false;
                }
                true
            })
            .map(|entry| (entry.seq, entry.snapshot.clone()))
            .collect();

        matched.sort_by_key(|left| std::cmp::Reverse(left.0));
        if let Some(limit) = filter.limit {
            matched.truncate(limit);
        }
        matched.into_iter().map(|(_, snapshot)| snapshot).collect()
    }

    pub fn prune_completed(&self) -> usize {
        self.prune_completed_at(Instant::now())
    }

    pub fn prune_completed_at(&self, now: Instant) -> usize {
        let mut store = self.inner.lock_store();
        prune_completed_locked(&mut store, &self.inner.config, now)
    }

    pub fn wait_for_completion(
        &self,
        job_id: &JobId,
        timeout: Duration,
    ) -> Result<JobSnapshot, CapabilityError> {
        let deadline = Instant::now() + timeout;
        let mut store = self.inner.lock_store();
        loop {
            match store.entries.get(job_id) {
                Some(entry) if entry.snapshot.state.is_terminal() => {
                    return Ok(entry.snapshot.clone());
                }
                Some(_) => {}
                None => {
                    return Err(CapabilityError::not_found(
                        format!("job '{job_id}' not found"),
                        Some(CAPABILITY_JOB_STATUS.to_owned()),
                    ));
                }
            }

            let now = Instant::now();
            if now >= deadline {
                return Err(CapabilityError::busy(
                    format!("timed out waiting for job '{job_id}'"),
                    Some(100),
                ));
            }
            let remaining = deadline.saturating_duration_since(now);
            let (guard, wait_res) = self
                .inner
                .completion_cv
                .wait_timeout(store, remaining)
                .unwrap_or_else(PoisonError::into_inner);
            store = guard;
            if wait_res.timed_out() {
                if let Some(entry) = store.entries.get(job_id)
                    && entry.snapshot.state.is_terminal()
                {
                    return Ok(entry.snapshot.clone());
                }
                return Err(CapabilityError::busy(
                    format!("timed out waiting for job '{job_id}'"),
                    Some(100),
                ));
            }
        }
    }

    pub fn register_builtin_capabilities(
        &self,
        registry: &mut CapabilityRegistry,
    ) -> Result<(), CapabilityError> {
        registry.register_provider(&JobCapabilityProvider)
    }

    #[must_use]
    pub fn builtin_handlers(&self) -> Vec<(&'static str, Arc<dyn CapabilityHandler>)> {
        vec![
            (
                CAPABILITY_JOB_STATUS,
                Arc::new(JobStatusHandler::new(self.clone())),
            ),
            (
                CAPABILITY_JOB_CANCEL,
                Arc::new(JobCancelHandler::new(self.clone())),
            ),
            (
                CAPABILITY_JOB_LIST,
                Arc::new(JobListHandler::new(self.clone())),
            ),
        ]
    }

    pub fn invoke_builtin(
        &self,
        capability_name: &str,
        ctx: &InvocationContext,
        params: Value,
    ) -> CapabilityResult {
        match capability_name {
            CAPABILITY_JOB_STATUS => JobStatusHandler::new(self.clone()).invoke(ctx, params),
            CAPABILITY_JOB_CANCEL => JobCancelHandler::new(self.clone()).invoke(ctx, params),
            CAPABILITY_JOB_LIST => JobListHandler::new(self.clone()).invoke(ctx, params),
            _ => Err(CapabilityError::not_found(
                format!("unknown built-in job capability '{capability_name}'"),
                Some(capability_name.to_owned()),
            )),
        }
    }
}

#[derive(Debug, Default, Clone, Copy)]
pub struct JobCapabilityProvider;

impl CapabilityProvider for JobCapabilityProvider {
    fn provider_id(&self) -> &str {
        JOB_CAPABILITY_PROVIDER_ID
    }

    fn specs(&self) -> Vec<CapabilitySpec> {
        builtin_job_capability_specs()
    }
}

#[must_use]
pub fn builtin_job_capability_specs() -> Vec<CapabilitySpec> {
    let status_spec = CapabilitySpec::new(
        CAPABILITY_JOB_STATUS,
        "Query the latest status, progress, and terminal result of an asynchronous job by job_id.",
        CapabilityRisk::ReadOnly,
        json!({
            "type": "object",
            "properties": {
                "job_id": {
                    "type": "string",
                    "minLength": 1
                }
            },
            "required": ["job_id"],
            "additionalProperties": false
        }),
    )
    .map(|spec| {
        spec.with_group("jobs")
            .with_execution_mode(ExecutionMode::Sync)
    });

    let cancel_spec = CapabilitySpec::new(
        CAPABILITY_JOB_CANCEL,
        "Request cooperative cancellation for a running or pending asynchronous job by job_id.",
        CapabilityRisk::Mutating,
        json!({
            "type": "object",
            "properties": {
                "job_id": {
                    "type": "string",
                    "minLength": 1
                }
            },
            "required": ["job_id"],
            "additionalProperties": false
        }),
    )
    .map(|spec| {
        spec.with_group("jobs")
            .with_execution_mode(ExecutionMode::Sync)
    });

    let list_spec = CapabilitySpec::new(
        CAPABILITY_JOB_LIST,
        "List active and recently completed asynchronous jobs with optional state and capability filters.",
        CapabilityRisk::ReadOnly,
        json!({
            "type": "object",
            "properties": {
                "state": {
                    "type": "string",
                    "enum": ["pending", "running", "succeeded", "failed", "cancelled"]
                },
                "capability": {
                    "type": "string",
                    "minLength": 1
                },
                "limit": {
                    "type": "integer",
                    "minimum": 0
                }
            },
            "additionalProperties": false
        }),
    )
    .map(|spec| {
        spec.with_group("jobs")
            .with_execution_mode(ExecutionMode::Sync)
    });

    [status_spec, cancel_spec, list_spec]
        .into_iter()
        .flatten()
        .collect()
}

#[derive(Debug, Clone)]
pub struct JobStatusHandler {
    manager: JobManager,
}

impl JobStatusHandler {
    #[must_use]
    pub const fn new(manager: JobManager) -> Self {
        Self { manager }
    }
}

impl CapabilityHandler for JobStatusHandler {
    fn invoke(&self, _ctx: &InvocationContext, params: Value) -> CapabilityResult {
        let job_id = parse_job_id_param(&params)?;
        let snapshot = self.manager.status(&job_id)?;
        serde_json::to_value(snapshot).map_err(|err| {
            CapabilityError::internal(format!("failed to serialize job snapshot: {err}"))
        })
    }
}

#[derive(Debug, Clone)]
pub struct JobCancelHandler {
    manager: JobManager,
}

impl JobCancelHandler {
    #[must_use]
    pub const fn new(manager: JobManager) -> Self {
        Self { manager }
    }
}

impl CapabilityHandler for JobCancelHandler {
    fn invoke(&self, _ctx: &InvocationContext, params: Value) -> CapabilityResult {
        let job_id = parse_job_id_param(&params)?;
        let snapshot = self.manager.cancel(&job_id)?;
        serde_json::to_value(snapshot).map_err(|err| {
            CapabilityError::internal(format!("failed to serialize job snapshot: {err}"))
        })
    }
}

#[derive(Debug, Clone)]
pub struct JobListHandler {
    manager: JobManager,
}

impl JobListHandler {
    #[must_use]
    pub const fn new(manager: JobManager) -> Self {
        Self { manager }
    }
}

impl CapabilityHandler for JobListHandler {
    fn invoke(&self, _ctx: &InvocationContext, params: Value) -> CapabilityResult {
        let filter = parse_job_list_filter(&params)?;
        let jobs = self.manager.list(&filter);
        let active_count = self.manager.active_count();
        let total_count = self.manager.total_count();
        Ok(json!({
            "jobs": jobs,
            "activeCount": active_count,
            "totalCount": total_count,
        }))
    }
}

fn parse_job_id_param(params: &Value) -> Result<JobId, CapabilityError> {
    let Some(obj) = params.as_object() else {
        return Err(CapabilityError::invalid_input(
            "expected JSON object with 'job_id' field",
        ));
    };
    let raw = obj
        .get("job_id")
        .or_else(|| obj.get("jobId"))
        .and_then(Value::as_str)
        .ok_or_else(|| CapabilityError::invalid_input("missing required string field 'job_id'"))?;
    JobId::new(raw)
}

fn parse_job_list_filter(params: &Value) -> Result<JobListFilter, CapabilityError> {
    if params.is_null() {
        return Ok(JobListFilter::default());
    }
    let Some(obj) = params.as_object() else {
        return Err(CapabilityError::invalid_input(
            "expected JSON object or null for job.list parameters",
        ));
    };

    let state = match obj.get("state") {
        None | Some(Value::Null) => None,
        Some(Value::String(raw)) => Some(JobState::parse_name(raw).ok_or_else(|| {
            CapabilityError::invalid_input(format!("invalid job state filter '{raw}'"))
        })?),
        Some(_) => {
            return Err(CapabilityError::invalid_input(
                "field 'state' must be a string",
            ));
        }
    };

    let capability = match obj.get("capability") {
        None | Some(Value::Null) => None,
        Some(Value::String(raw)) if !raw.trim().is_empty() => Some(raw.clone()),
        Some(_) => {
            return Err(CapabilityError::invalid_input(
                "field 'capability' must be a non-empty string",
            ));
        }
    };

    let limit = match obj.get("limit") {
        None | Some(Value::Null) => None,
        Some(val) => {
            let n = val.as_u64().ok_or_else(|| {
                CapabilityError::invalid_input("field 'limit' must be a non-negative integer")
            })?;
            Some(usize::try_from(n).unwrap_or(usize::MAX))
        }
    };

    Ok(JobListFilter {
        state,
        capability,
        limit,
    })
}

#[expect(
    clippy::too_many_arguments,
    reason = "internal helper consolidating terminal job state transition under one mutex lock"
)]
fn finish_job_locked(
    store: &mut JobStore,
    config: &JobManagerConfig,
    job_id: &JobId,
    state: JobState,
    result: Option<Value>,
    error: Option<CapabilityError>,
    now: Instant,
    now_ms: u64,
) {
    let mut newly_completed = false;
    if let Some(entry) = store.entries.get_mut(job_id) {
        if !entry.slot_released {
            store.active_count = store.active_count.saturating_sub(1);
            entry.slot_released = true;
        }
        if !entry.snapshot.state.is_terminal() {
            entry.snapshot.state = state;
            if state == JobState::Succeeded {
                entry.snapshot.progress = 1.0;
            }
            entry.snapshot.updated_at_ms = now_ms;
            entry.snapshot.finished_at_ms = Some(now_ms);
            entry.snapshot.result = result;
            entry.snapshot.error = error;
            entry.completed_at = Some(now);
            newly_completed = true;
        }
    }
    if newly_completed {
        store.completed_order.push_back(job_id.clone());
        prune_completed_locked(store, config, now);
    }
}

fn prune_completed_locked(store: &mut JobStore, config: &JobManagerConfig, now: Instant) -> usize {
    let mut removed = 0usize;

    while let Some(front_id) = store.completed_order.front() {
        let should_evict = match store.entries.get(front_id) {
            Some(entry) => match entry.completed_at {
                Some(finished_at) => {
                    now.saturating_duration_since(finished_at) >= config.completed_job_ttl
                }
                None => false,
            },
            None => true,
        };
        if !should_evict {
            break;
        }
        if let Some(evicted_id) = store.completed_order.pop_front()
            && store.entries.remove(&evicted_id).is_some()
        {
            removed += 1;
        }
    }

    while store.completed_order.len() > config.max_retained_completed_jobs {
        if let Some(evicted_id) = store.completed_order.pop_front()
            && store.entries.remove(&evicted_id).is_some()
        {
            removed += 1;
        }
    }

    removed
}

fn normalize_progress(progress: f32) -> Option<f32> {
    if progress.is_finite() {
        Some(progress.clamp(0.0, 1.0))
    } else {
        None
    }
}

fn current_unix_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| {
            u64::try_from(duration.as_millis()).unwrap_or(u64::MAX)
        })
}

fn extract_panic_message(payload: &(dyn Any + Send)) -> String {
    if let Some(msg) = payload.downcast_ref::<&str>() {
        (*msg).to_owned()
    } else if let Some(msg) = payload.downcast_ref::<String>() {
        msg.clone()
    } else {
        "unknown panic payload".to_owned()
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;

    use super::*;
    use crate::capability::InvocationActor;

    fn test_ctx() -> InvocationContext {
        InvocationContext::new(InvocationActor::Agent, "req-jobs-test")
    }

    #[test]
    fn job_completes_with_progress_updates_and_result() {
        let manager = JobManager::try_new(JobManagerConfig::default().with_max_concurrent_jobs(2))
            .expect("valid config");

        let (progress_tx, progress_rx) = mpsc::channel();
        let (resume_tx, resume_rx) = mpsc::channel();

        let handle = manager
            .submit("update.download", move |_token, reporter| {
                reporter.report(
                    0.25,
                    Some("downloading".to_owned()),
                    Some("fetching chunk 1".to_owned()),
                );
                let _ = progress_tx.send(());
                let _ = resume_rx.recv_timeout(Duration::from_secs(5));
                reporter.report(1.5, Some("verifying".to_owned()), None);
                Ok(json!({ "bytes": 4096 }))
            })
            .expect("submit succeeds");

        progress_rx
            .recv_timeout(Duration::from_secs(5))
            .expect("worker reported progress");
        let mid = manager.status(&handle.job_id).expect("status exists");
        assert_eq!(mid.state, JobState::Running);
        assert!((mid.progress - 0.25).abs() < f32::EPSILON);
        assert_eq!(mid.stage.as_deref(), Some("downloading"));
        assert_eq!(mid.message.as_deref(), Some("fetching chunk 1"));

        resume_tx.send(()).expect("resume worker");
        let done = manager
            .wait_for_completion(&handle.job_id, Duration::from_secs(5))
            .expect("job finishes");
        assert_eq!(done.state, JobState::Succeeded);
        assert!((done.progress - 1.0).abs() < f32::EPSILON);
        assert_eq!(done.result, Some(json!({ "bytes": 4096 })));
        assert!(done.error.is_none());
        assert!(done.finished_at_ms.is_some());
        assert_eq!(manager.active_count(), 0);
    }

    #[test]
    fn cooperative_cancellation_transitions_job_to_cancelled() {
        let manager = JobManager::with_defaults();
        let (started_tx, started_rx) = mpsc::channel();

        let handle = manager
            .submit("audio.export", move |token, reporter| {
                reporter.set_stage("rendering");
                let _ = started_tx.send(());
                while !token.is_cancelled() {
                    thread::sleep(Duration::from_millis(5));
                }
                Ok(json!({ "aborted": true }))
            })
            .expect("submit succeeds");

        started_rx
            .recv_timeout(Duration::from_secs(5))
            .expect("worker started");
        let cancel_ack = manager.cancel(&handle.job_id).expect("cancel succeeds");
        assert!(cancel_ack.cancel_requested);

        let done = manager
            .wait_for_completion(&handle.job_id, Duration::from_secs(5))
            .expect("job cancels");
        assert_eq!(done.state, JobState::Cancelled);
        assert!(done.cancel_requested);
        assert!(done.result.is_none());
        assert!(done.error.is_none());
        assert_eq!(manager.active_count(), 0);
    }

    #[test]
    fn concurrency_limit_rejects_excess_jobs_with_busy_error() {
        let manager = JobManager::try_new(
            JobManagerConfig::default()
                .with_max_concurrent_jobs(1)
                .with_busy_retry_after_ms(Some(250)),
        )
        .expect("valid config");

        let (started_tx, started_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel();

        let handle = manager
            .submit("render.batch", move |_token, _reporter| {
                let _ = started_tx.send(());
                let _ = release_rx.recv_timeout(Duration::from_secs(5));
                Ok(json!({ "ok": true }))
            })
            .expect("first job accepted");

        started_rx
            .recv_timeout(Duration::from_secs(5))
            .expect("first job running");
        assert_eq!(manager.active_count(), 1);

        let busy_err = manager
            .submit("render.batch", |_token, _reporter| Ok(json!({})))
            .expect_err("second job rejected when at concurrency cap");
        assert_eq!(busy_err.code(), "busy");
        assert_eq!(
            busy_err,
            CapabilityError::Busy {
                message: "job concurrency limit (1) reached".to_owned(),
                retry_after_ms: Some(250),
            }
        );

        release_tx.send(()).expect("release first job");
        let done = manager
            .wait_for_completion(&handle.job_id, Duration::from_secs(5))
            .expect("first job completes");
        assert_eq!(done.state, JobState::Succeeded);
        assert_eq!(manager.active_count(), 0);

        let next = manager
            .submit("render.batch", |_token, _reporter| Ok(json!({ "slot": 2 })))
            .expect("slot reclaimed after completion");
        let next_done = manager
            .wait_for_completion(&next.job_id, Duration::from_secs(5))
            .expect("second job completes");
        assert_eq!(next_done.state, JobState::Succeeded);
    }

    #[test]
    fn worker_panic_is_isolated_and_releases_concurrency_slot() {
        let manager = JobManager::try_new(JobManagerConfig::default().with_max_concurrent_jobs(1))
            .expect("valid config");

        let handle = manager
            .submit("update.apply", |_token, _reporter| -> CapabilityResult {
                panic!("simulated worker crash");
            })
            .expect("submit succeeds");

        let done = manager
            .wait_for_completion(&handle.job_id, Duration::from_secs(5))
            .expect("panicked job finishes");
        assert_eq!(done.state, JobState::Failed);
        assert_eq!(manager.active_count(), 0);
        match done.error {
            Some(CapabilityError::Internal { ref message }) => {
                assert!(message.contains("simulated worker crash"));
            }
            other => panic!("expected internal error, got {other:?}"),
        }

        let follow_up = manager
            .submit("update.apply", |_token, _reporter| {
                Ok(json!({ "recovered": true }))
            })
            .expect("slot released after panic");
        let follow_up_done = manager
            .wait_for_completion(&follow_up.job_id, Duration::from_secs(5))
            .expect("follow-up completes");
        assert_eq!(follow_up_done.state, JobState::Succeeded);
    }

    #[test]
    fn completed_jobs_are_pruned_by_fifo_cap_and_ttl() {
        let manager = JobManager::try_new(
            JobManagerConfig::default()
                .with_max_concurrent_jobs(4)
                .with_max_retained_completed_jobs(2)
                .with_completed_job_ttl(Duration::from_secs(60)),
        )
        .expect("valid config");

        let mut ids = Vec::new();
        for idx in 0..4u32 {
            let handle = manager
                .submit("export.stem", move |_token, _reporter| {
                    Ok(json!({ "index": idx }))
                })
                .expect("submit succeeds");
            let _ = manager
                .wait_for_completion(&handle.job_id, Duration::from_secs(5))
                .expect("job completes");
            ids.push(handle.job_id);
        }

        assert_eq!(manager.total_count(), 2);
        assert!(manager.status(&ids[0]).is_err());
        assert!(manager.status(&ids[1]).is_err());
        assert!(manager.status(&ids[2]).is_ok());
        assert!(manager.status(&ids[3]).is_ok());

        let pruned = manager.prune_completed_at(Instant::now() + Duration::from_secs(61));
        assert_eq!(pruned, 2);
        assert_eq!(manager.total_count(), 0);
    }

    #[test]
    fn builtin_capabilities_register_and_execute_status_cancel_list() {
        let manager = JobManager::with_defaults();
        let mut registry = CapabilityRegistry::new();
        manager
            .register_builtin_capabilities(&mut registry)
            .expect("register job.* specs");

        assert_eq!(registry.len(), 3);
        let status_spec = registry.get(CAPABILITY_JOB_STATUS).expect("job.status");
        assert_eq!(status_spec.risk, CapabilityRisk::ReadOnly);
        assert_eq!(status_spec.execution_mode, ExecutionMode::Sync);
        assert_eq!(status_spec.mcp_tool_name(), "job_status");

        let cancel_spec = registry.get(CAPABILITY_JOB_CANCEL).expect("job.cancel");
        assert_eq!(cancel_spec.risk, CapabilityRisk::Mutating);
        assert_eq!(cancel_spec.execution_mode, ExecutionMode::Sync);
        assert_eq!(cancel_spec.mcp_tool_name(), "job_cancel");

        let list_spec = registry.get(CAPABILITY_JOB_LIST).expect("job.list");
        assert_eq!(list_spec.risk, CapabilityRisk::ReadOnly);
        assert_eq!(list_spec.execution_mode, ExecutionMode::Sync);
        assert_eq!(list_spec.mcp_tool_name(), "job_list");

        let ctx = test_ctx();
        let missing = manager
            .invoke_builtin(
                CAPABILITY_JOB_STATUS,
                &ctx,
                json!({ "job_id": "job_missing" }),
            )
            .expect_err("unknown job returns not_found");
        assert_eq!(missing.code(), "not_found");

        let bad_params = manager
            .invoke_builtin(CAPABILITY_JOB_STATUS, &ctx, json!({}))
            .expect_err("missing job_id returns invalid_input");
        assert_eq!(bad_params.code(), "invalid_input");

        let ok_job = manager
            .submit("update.check", |_token, _reporter| {
                Ok(json!({ "latest": "1.2.3" }))
            })
            .expect("submit succeeds");
        let _ = manager
            .wait_for_completion(&ok_job.job_id, Duration::from_secs(5))
            .expect("ok job finishes");

        let (started_tx, started_rx) = mpsc::channel();
        let running_job = manager
            .submit("update.download", move |token, _reporter| {
                let _ = started_tx.send(());
                while !token.is_cancelled() {
                    thread::sleep(Duration::from_millis(5));
                }
                Ok(json!({}))
            })
            .expect("submit running job");
        started_rx
            .recv_timeout(Duration::from_secs(5))
            .expect("running job started");

        let status_json = manager
            .invoke_builtin(
                CAPABILITY_JOB_STATUS,
                &ctx,
                json!({ "job_id": ok_job.job_id.as_str() }),
            )
            .expect("job.status succeeds");
        assert_eq!(status_json["state"], json!("succeeded"));
        assert_eq!(status_json["result"]["latest"], json!("1.2.3"));

        let list_filtered = manager
            .invoke_builtin(
                CAPABILITY_JOB_LIST,
                &ctx,
                json!({ "state": "running", "capability": "update.download" }),
            )
            .expect("job.list succeeds");
        let jobs_arr = list_filtered["jobs"].as_array().expect("jobs array");
        assert_eq!(jobs_arr.len(), 1);
        assert_eq!(jobs_arr[0]["jobId"], json!(running_job.job_id.as_str()));

        let cancel_json = manager
            .invoke_builtin(
                CAPABILITY_JOB_CANCEL,
                &ctx,
                json!({ "job_id": running_job.job_id.as_str() }),
            )
            .expect("job.cancel succeeds");
        assert_eq!(cancel_json["cancelRequested"], json!(true));

        let cancelled = manager
            .wait_for_completion(&running_job.job_id, Duration::from_secs(5))
            .expect("running job cancels");
        assert_eq!(cancelled.state, JobState::Cancelled);
    }

    #[test]
    fn concurrent_submissions_across_threads_are_thread_safe() {
        let manager = JobManager::try_new(
            JobManagerConfig::default()
                .with_max_concurrent_jobs(8)
                .with_max_retained_completed_jobs(64),
        )
        .expect("valid config");

        let mut join_handles = Vec::new();
        for worker_idx in 0..8usize {
            let mgr = manager.clone();
            join_handles.push(thread::spawn(move || {
                let mut completed = Vec::new();
                for step in 0..4usize {
                    let handle = mgr
                        .submit("batch.work", move |_token, reporter| {
                            reporter.set_progress(0.5);
                            Ok(json!({ "worker": worker_idx, "step": step }))
                        })
                        .expect("submit succeeds");
                    let done = mgr
                        .wait_for_completion(&handle.job_id, Duration::from_secs(5))
                        .expect("job completes");
                    assert_eq!(done.state, JobState::Succeeded);
                    completed.push(done.job_id);
                }
                completed
            }));
        }

        let mut all_ids = std::collections::BTreeSet::new();
        for handle in join_handles {
            for id in handle.join().expect("thread completes") {
                assert!(all_ids.insert(id), "job IDs must be globally unique");
            }
        }
        assert_eq!(all_ids.len(), 32);
        assert_eq!(manager.active_count(), 0);
        assert_eq!(manager.list(&JobListFilter::default()).len(), 32);
    }

    #[test]
    fn zero_concurrency_config_is_rejected() {
        let err = JobManager::try_new(JobManagerConfig::default().with_max_concurrent_jobs(0))
            .expect_err("zero concurrency must be rejected");
        assert_eq!(err.code(), "invalid_input");
    }
}
