use std::fmt;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use serde::Deserialize;
use serde_json::{Value, json};
use unbound_app::capability::{
    CapabilityError, CapabilityHandler, CapabilityProvider, CapabilityRegistry, CapabilityResult,
    CapabilityRisk, CapabilitySpec, ExecutionMode, InvocationContext,
};
use unbound_app::control_plane::jobs::{
    CancellationToken, DEFAULT_BUSY_RETRY_AFTER_MS, JobId, JobManager, JobProgressReporter,
};
use unbound_settings::{UpdateChannel, UpdatePhaseState};
use unbound_updater::engine::{
    StagedUpdateReport, UpdateCheckSummary, UpdateDeltaMetrics, UpdateDownloadLinks,
};
use unbound_updater::error::UpdaterError;
use unbound_updater::handoff::{ExternalUpdaterLaunchPlan, InstallCapability};
use unbound_updater::progress::{UpdateProgressPhase, UpdateProgressSnapshot};

use crate::runtime::{AppUpdaterRuntime, StagedReadyRecord};

pub const UPDATER_CAPABILITY_PROVIDER_ID: &str = "unbound-updater-ui.updater";
pub const CAPABILITY_UPDATE_CHECK: &str = "update.check";
pub const CAPABILITY_UPDATE_APPLY: &str = "update.apply";
pub const CAPABILITY_UPDATE_STATUS: &str = "update.status";

const CANCEL_BRIDGE_POLL_INTERVAL: Duration = Duration::from_millis(10);

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct UpdateCheckParams {
    #[serde(default, alias = "forceRefresh")]
    force_refresh: bool,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct UpdateApplyParams {
    #[serde(default, alias = "launchUpdater")]
    launch_updater: bool,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct UpdateStatusParams {}

struct UpdaterCapabilityState {
    runtime: Arc<AppUpdaterRuntime>,
    jobs: JobManager,
    check_mode: ExecutionMode,
    active_job: Mutex<Option<JobId>>,
}

#[derive(Clone)]
pub struct UpdaterCapabilityProvider {
    state: Arc<UpdaterCapabilityState>,
}

impl fmt::Debug for UpdaterCapabilityProvider {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("UpdaterCapabilityProvider")
            .field("provider_id", &UPDATER_CAPABILITY_PROVIDER_ID)
            .field("check_mode", &self.state.check_mode)
            .field("active_job_id", &self.active_job_id())
            .finish()
    }
}

impl UpdaterCapabilityProvider {
    #[must_use]
    pub fn new(runtime: Arc<AppUpdaterRuntime>, jobs: JobManager) -> Self {
        Self {
            state: Arc::new(UpdaterCapabilityState {
                runtime,
                jobs,
                check_mode: ExecutionMode::AsyncJob,
                active_job: Mutex::new(None),
            }),
        }
    }

    #[must_use]
    pub fn with_check_execution_mode(self, mode: ExecutionMode) -> Self {
        Self {
            state: Arc::new(UpdaterCapabilityState {
                runtime: Arc::clone(&self.state.runtime),
                jobs: self.state.jobs.clone(),
                check_mode: mode,
                active_job: Mutex::new(self.active_job_id()),
            }),
        }
    }

    #[must_use]
    pub fn check_execution_mode(&self) -> ExecutionMode {
        self.state.check_mode
    }

    #[must_use]
    pub fn runtime(&self) -> &Arc<AppUpdaterRuntime> {
        &self.state.runtime
    }

    #[must_use]
    pub fn job_manager(&self) -> &JobManager {
        &self.state.jobs
    }

    #[must_use]
    pub fn active_job_id(&self) -> Option<JobId> {
        let mut slot = self
            .state
            .active_job
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        prune_inactive_job_slot(&mut slot, &self.state.jobs)
    }

    pub fn register(&self, registry: &mut CapabilityRegistry) -> Result<(), CapabilityError> {
        registry.register_provider(self)
    }

    #[must_use]
    pub fn handlers(&self) -> Vec<(&'static str, Arc<dyn CapabilityHandler>)> {
        vec![
            (
                CAPABILITY_UPDATE_CHECK,
                Arc::new(UpdateCheckHandler {
                    provider: self.clone(),
                }),
            ),
            (
                CAPABILITY_UPDATE_APPLY,
                Arc::new(UpdateApplyHandler {
                    provider: self.clone(),
                }),
            ),
            (
                CAPABILITY_UPDATE_STATUS,
                Arc::new(UpdateStatusHandler {
                    provider: self.clone(),
                }),
            ),
        ]
    }

    pub fn invoke(
        &self,
        capability_name: &str,
        ctx: &InvocationContext,
        params: Value,
    ) -> CapabilityResult {
        match capability_name {
            CAPABILITY_UPDATE_CHECK => self.invoke_check(ctx, params),
            CAPABILITY_UPDATE_APPLY => self.invoke_apply(ctx, params),
            CAPABILITY_UPDATE_STATUS => self.invoke_status(ctx, params),
            _ => Err(CapabilityError::not_found(
                format!("unknown updater capability '{capability_name}'"),
                Some(capability_name.to_owned()),
            )),
        }
    }

    fn invoke_check(&self, _ctx: &InvocationContext, params: Value) -> CapabilityResult {
        let parsed: UpdateCheckParams = parse_params(params, CAPABILITY_UPDATE_CHECK)?;
        if self.state.check_mode == ExecutionMode::Sync {
            if let Some(active_id) = self.active_job_id() {
                return Err(CapabilityError::busy(
                    format!("updater job '{active_id}' is already in progress"),
                    Some(DEFAULT_BUSY_RETRY_AFTER_MS),
                ));
            }
            let summary = self
                .state
                .runtime
                .check_for_updates_blocking(parsed.force_refresh)
                .map_err(|err| map_updater_error_to_capability_error(&err))?;
            return Ok(serialize_check_result(&self.state.runtime, &summary));
        }

        let mut active_slot = self
            .state
            .active_job
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if let Some(active_id) = prune_inactive_job_slot(&mut active_slot, &self.state.jobs) {
            return Err(CapabilityError::busy(
                format!("updater job '{active_id}' is already in progress"),
                Some(DEFAULT_BUSY_RETRY_AFTER_MS),
            ));
        }
        if self.state.runtime.coordinator().is_busy() {
            return Err(CapabilityError::busy(
                "updater runtime is currently busy",
                Some(DEFAULT_BUSY_RETRY_AFTER_MS),
            ));
        }

        let state = Arc::clone(&self.state);
        let handle =
            self.state
                .jobs
                .submit(CAPABILITY_UPDATE_CHECK, move |cancel_token, reporter| {
                    let job_id = reporter.job_id().clone();
                    let _clear_guard = ActiveJobClearGuard {
                        state: Arc::clone(&state),
                        job_id,
                    };
                    run_check_job(
                        &state.runtime,
                        parsed.force_refresh,
                        &cancel_token,
                        &reporter,
                    )
                })?;
        *active_slot = Some(handle.job_id.clone());
        drop(active_slot);

        serde_json::to_value(handle).map_err(|err| {
            CapabilityError::internal(format!("failed to serialize job handle: {err}"))
        })
    }

    fn invoke_apply(&self, _ctx: &InvocationContext, params: Value) -> CapabilityResult {
        let parsed: UpdateApplyParams = parse_params(params, CAPABILITY_UPDATE_APPLY)?;
        let mut active_slot = self
            .state
            .active_job
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if let Some(active_id) = prune_inactive_job_slot(&mut active_slot, &self.state.jobs) {
            return Err(CapabilityError::busy(
                format!("updater job '{active_id}' is already in progress"),
                Some(DEFAULT_BUSY_RETRY_AFTER_MS),
            ));
        }
        if self.state.runtime.coordinator().is_busy() {
            return Err(CapabilityError::busy(
                "updater runtime is currently busy",
                Some(DEFAULT_BUSY_RETRY_AFTER_MS),
            ));
        }

        let state = Arc::clone(&self.state);
        let handle =
            self.state
                .jobs
                .submit(CAPABILITY_UPDATE_APPLY, move |cancel_token, reporter| {
                    let job_id = reporter.job_id().clone();
                    let _clear_guard = ActiveJobClearGuard {
                        state: Arc::clone(&state),
                        job_id,
                    };
                    run_apply_job(
                        &state.runtime,
                        parsed.launch_updater,
                        &cancel_token,
                        &reporter,
                    )
                })?;
        *active_slot = Some(handle.job_id.clone());
        drop(active_slot);

        serde_json::to_value(handle).map_err(|err| {
            CapabilityError::internal(format!("failed to serialize job handle: {err}"))
        })
    }

    fn invoke_status(&self, _ctx: &InvocationContext, params: Value) -> CapabilityResult {
        let _parsed: UpdateStatusParams = parse_params(params, CAPABILITY_UPDATE_STATUS)?;
        let status = self.state.runtime.status_snapshot();
        let active_job_id = self.active_job_id();
        let active_job = active_job_id
            .as_ref()
            .and_then(|id| self.state.jobs.status(id).ok());
        let (phase_name, phase_detail) = serialize_phase(&status.phase);

        Ok(json!({
            "currentVersion": status.current_version,
            "channel": channel_name(&status.channel),
            "phase": phase_name,
            "phaseDetail": phase_detail,
            "installCapability": install_capability_name(status.install_capability),
            "hydrated": status.hydrated,
            "isBusy": status.is_busy || active_job_id.is_some(),
            "stagedReady": status.staged_ready.as_ref().map(serialize_staged_ready),
            "lastCheck": status.last_check.as_ref().map(serialize_check_summary),
            "activeTargetVersion": status.active_target_version,
            "activeMirrorName": status.active_mirror_name,
            "activeJobId": active_job_id.map(|id| id.as_str().to_owned()),
            "activeJob": active_job,
        }))
    }
}

impl CapabilityProvider for UpdaterCapabilityProvider {
    fn provider_id(&self) -> &str {
        UPDATER_CAPABILITY_PROVIDER_ID
    }

    fn specs(&self) -> Vec<CapabilitySpec> {
        updater_capability_specs(self.state.check_mode)
    }
}

struct UpdateCheckHandler {
    provider: UpdaterCapabilityProvider,
}

impl CapabilityHandler for UpdateCheckHandler {
    fn invoke(&self, ctx: &InvocationContext, params: Value) -> CapabilityResult {
        self.provider.invoke_check(ctx, params)
    }
}

struct UpdateApplyHandler {
    provider: UpdaterCapabilityProvider,
}

impl CapabilityHandler for UpdateApplyHandler {
    fn invoke(&self, ctx: &InvocationContext, params: Value) -> CapabilityResult {
        self.provider.invoke_apply(ctx, params)
    }
}

struct UpdateStatusHandler {
    provider: UpdaterCapabilityProvider,
}

impl CapabilityHandler for UpdateStatusHandler {
    fn invoke(&self, ctx: &InvocationContext, params: Value) -> CapabilityResult {
        self.provider.invoke_status(ctx, params)
    }
}

struct ActiveJobClearGuard {
    state: Arc<UpdaterCapabilityState>,
    job_id: JobId,
}

impl Drop for ActiveJobClearGuard {
    fn drop(&mut self) {
        let mut slot = self
            .state
            .active_job
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if slot.as_ref() == Some(&self.job_id) {
            *slot = None;
        }
    }
}

struct CancellationBridgeGuard {
    done: Arc<(Mutex<bool>, Condvar)>,
    handle: Option<JoinHandle<()>>,
}

impl CancellationBridgeGuard {
    fn spawn(runtime: Arc<AppUpdaterRuntime>, cancel_token: CancellationToken) -> Self {
        let done = Arc::new((Mutex::new(false), Condvar::new()));
        let done_worker = Arc::clone(&done);
        let cancel_sent = AtomicBool::new(false);
        let handle = thread::Builder::new()
            .name(String::from("unbound-updater-cancel-bridge"))
            .spawn(move || {
                let (lock, cv) = &*done_worker;
                let mut finished = lock.lock().unwrap_or_else(PoisonError::into_inner);
                while !*finished {
                    if cancel_token.is_cancelled() && !cancel_sent.swap(true, Ordering::AcqRel) {
                        let _ = runtime.cancel_active();
                    }
                    let (guard, _) = cv
                        .wait_timeout(finished, CANCEL_BRIDGE_POLL_INTERVAL)
                        .unwrap_or_else(PoisonError::into_inner);
                    finished = guard;
                }
            })
            .ok();
        Self { done, handle }
    }
}

impl Drop for CancellationBridgeGuard {
    fn drop(&mut self) {
        let (lock, cv) = &*self.done;
        {
            let mut finished = lock.lock().unwrap_or_else(PoisonError::into_inner);
            *finished = true;
        }
        cv.notify_all();
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

fn run_check_job(
    runtime: &Arc<AppUpdaterRuntime>,
    force_refresh: bool,
    cancel_token: &CancellationToken,
    reporter: &JobProgressReporter,
) -> CapabilityResult {
    reporter.report(
        0.0,
        Some(String::from("checking")),
        Some(String::from("checking remote update metadata")),
    );
    if cancel_token.is_cancelled() {
        return Err(CapabilityError::internal("update.check cancelled"));
    }

    let progress_reporter = reporter.clone();
    let _progress_guard = runtime.attach_progress_listener(Arc::new(move |snap| {
        forward_progress_snapshot(&progress_reporter, snap, false);
    }));
    let _cancel_guard = CancellationBridgeGuard::spawn(Arc::clone(runtime), cancel_token.clone());

    let summary = runtime
        .check_for_updates_blocking(force_refresh)
        .map_err(|err| map_updater_error_to_capability_error(&err))?;

    if cancel_token.is_cancelled() {
        return Err(CapabilityError::internal("update.check cancelled"));
    }

    reporter.report(
        1.0,
        Some(String::from("completed")),
        Some(if summary.update_available {
            format!("update {} available", summary.target_version)
        } else {
            String::from("application is up to date")
        }),
    );

    Ok(serialize_check_result(runtime, &summary))
}

fn run_apply_job(
    runtime: &Arc<AppUpdaterRuntime>,
    launch_updater: bool,
    cancel_token: &CancellationToken,
    reporter: &JobProgressReporter,
) -> CapabilityResult {
    reporter.report(
        0.0,
        Some(String::from("preparing")),
        Some(String::from("preparing update download and verification")),
    );
    if cancel_token.is_cancelled() {
        return Err(CapabilityError::internal("update.apply cancelled"));
    }

    let progress_reporter = reporter.clone();
    let _progress_guard = runtime.attach_progress_listener(Arc::new(move |snap| {
        forward_progress_snapshot(&progress_reporter, snap, launch_updater);
    }));
    let _cancel_guard = CancellationBridgeGuard::spawn(Arc::clone(runtime), cancel_token.clone());

    let report = runtime
        .stage_update_blocking()
        .map_err(|err| map_updater_error_to_capability_error(&err))?;

    if cancel_token.is_cancelled() {
        return Err(CapabilityError::internal("update.apply cancelled"));
    }

    let launch_plan = if launch_updater {
        reporter.report(
            0.98,
            Some(String::from("installing")),
            Some(format!(
                "launching external updater for {}",
                report.target_version
            )),
        );
        let plan = runtime
            .commit_and_restart()
            .map_err(|err| map_updater_error_to_capability_error(&err))?;
        reporter.report(
            1.0,
            Some(String::from("installed")),
            Some(format!(
                "external updater launched for {}",
                report.target_version
            )),
        );
        Some(plan)
    } else {
        reporter.report(
            1.0,
            Some(String::from("ready_to_restart")),
            Some(format!(
                "update {} staged and ready to restart",
                report.target_version
            )),
        );
        None
    };

    Ok(serialize_apply_result(
        runtime,
        &report,
        launch_plan.as_ref(),
    ))
}

fn forward_progress_snapshot(
    reporter: &JobProgressReporter,
    snap: &UpdateProgressSnapshot,
    launch_updater: bool,
) {
    let message = (!snap.stage_detail.trim().is_empty()).then(|| snap.stage_detail.clone());
    match snap.phase {
        UpdateProgressPhase::Checking => {
            reporter.report(0.05, Some(String::from("checking")), message);
        }
        UpdateProgressPhase::Downloading => {
            let ratio = snap
                .progress
                .filter(|v| v.is_finite())
                .map_or(0.10, |v| 0.05 + v.clamp(0.0, 1.0) * 0.80);
            reporter.report(ratio, Some(String::from("downloading")), message);
        }
        UpdateProgressPhase::Paused => {
            let ratio = snap
                .progress
                .filter(|v| v.is_finite())
                .map_or(0.10, |v| 0.05 + v.clamp(0.0, 1.0) * 0.80);
            reporter.report(ratio, Some(String::from("paused")), message);
        }
        UpdateProgressPhase::Verifying => {
            reporter.report(0.88, Some(String::from("verifying")), message);
        }
        UpdateProgressPhase::Staging => {
            reporter.report(0.94, Some(String::from("staging")), message);
        }
        UpdateProgressPhase::ReadyToRestart => {
            let ratio = if launch_updater { 0.96 } else { 1.0 };
            reporter.report(ratio, Some(String::from("ready_to_restart")), message);
        }
        UpdateProgressPhase::UpToDate => {
            reporter.report(1.0, Some(String::from("up_to_date")), message);
        }
        UpdateProgressPhase::Failed => {
            reporter.set_stage("failed");
            if let Some(msg) = message {
                reporter.set_message(msg);
            }
        }
        UpdateProgressPhase::Cancelled => {
            reporter.set_stage("cancelled");
            if let Some(msg) = message {
                reporter.set_message(msg);
            }
        }
    }
}

fn prune_inactive_job_slot(slot: &mut Option<JobId>, jobs: &JobManager) -> Option<JobId> {
    let current = slot.clone()?;
    match jobs.status(&current) {
        Ok(snapshot) if snapshot.state.is_active() => Some(current),
        _ => {
            *slot = None;
            None
        }
    }
}

fn parse_params<T>(params: Value, capability_name: &str) -> Result<T, CapabilityError>
where
    T: for<'de> Deserialize<'de>,
{
    let normalized = if params.is_null() { json!({}) } else { params };
    if !normalized.is_object() {
        return Err(CapabilityError::invalid_input(format!(
            "'{capability_name}' parameters must be a JSON object"
        )));
    }
    serde_json::from_value(normalized).map_err(|err| {
        CapabilityError::invalid_input(format!("invalid parameters for '{capability_name}': {err}"))
    })
}

#[must_use]
pub fn map_updater_error_to_capability_error(err: &UpdaterError) -> CapabilityError {
    match err {
        UpdaterError::InvalidConfig(msg) | UpdaterError::InvalidUrl(msg) => {
            CapabilityError::invalid_input(msg.clone())
        }
        UpdaterError::AlreadyInProgress { active_job_id } => CapabilityError::busy(
            format!("updater operation already in progress (active_job_id={active_job_id})"),
            Some(DEFAULT_BUSY_RETRY_AFTER_MS),
        ),
        UpdaterError::RateLimited { message, .. } => {
            CapabilityError::busy(message.clone(), Some(DEFAULT_BUSY_RETRY_AFTER_MS))
        }
        UpdaterError::Paused => CapabilityError::busy(
            "updater operation was paused",
            Some(DEFAULT_BUSY_RETRY_AFTER_MS),
        ),
        UpdaterError::ManagedReadOnlyInstall { target_dir } => CapabilityError::permission_denied(
            format!(
                "installation directory '{target_dir}' is managed read-only; in-place update is not permitted"
            ),
            Some(CapabilityRisk::Destructive),
        ),
        UpdaterError::Cancelled => CapabilityError::internal("updater operation was cancelled"),
        UpdaterError::Network { .. }
        | UpdaterError::SuspectedHijack { .. }
        | UpdaterError::RedirectLoop(_)
        | UpdaterError::Handoff(_)
        | UpdaterError::CoreUpdate(_)
        | UpdaterError::Io(_) => CapabilityError::internal(err.to_string()),
    }
}

#[must_use]
pub fn updater_capability_specs(check_mode: ExecutionMode) -> Vec<CapabilitySpec> {
    let job_handle_schema = json!({
        "type": "object",
        "properties": {
            "jobId": { "type": "string", "minLength": 1 },
            "capability": { "type": "string", "minLength": 1 },
            "state": {
                "type": "string",
                "enum": ["pending", "running", "succeeded", "failed", "cancelled"]
            },
            "createdAtMs": { "type": "integer", "minimum": 0 }
        },
        "required": ["jobId", "capability", "state", "createdAtMs"],
        "additionalProperties": false
    });

    let check_result_schema = json!({
        "type": "object",
        "properties": {
            "currentVersion": { "type": "string" },
            "targetVersion": { "type": "string" },
            "channel": { "type": "string" },
            "updateAvailable": { "type": "boolean" },
            "publishedAt": { "type": "string" },
            "installCapability": { "type": "string" },
            "delta": {
                "type": "object",
                "properties": {
                    "downloadBytes": { "type": "integer", "minimum": 0 },
                    "fullPackageBytes": { "type": "integer", "minimum": 0 },
                    "skippedComponents": { "type": "integer", "minimum": 0 },
                    "isIncremental": { "type": "boolean" }
                },
                "required": ["downloadBytes", "fullPackageBytes", "skippedComponents", "isIncremental"]
            },
            "downloadLinks": {
                "type": "object",
                "properties": {
                    "mirrorUrl": { "type": ["string", "null"] },
                    "directUrl": { "type": ["string", "null"] },
                    "releasePageUrl": { "type": ["string", "null"] }
                }
            },
            "stagedReady": { "type": ["object", "null"] }
        },
        "required": [
            "currentVersion",
            "targetVersion",
            "channel",
            "updateAvailable",
            "publishedAt",
            "installCapability",
            "delta",
            "downloadLinks"
        ]
    });

    let check_output_schema = match check_mode {
        ExecutionMode::AsyncJob => job_handle_schema.clone(),
        ExecutionMode::Sync => check_result_schema,
    };

    let check_spec = CapabilitySpec::new(
        CAPABILITY_UPDATE_CHECK,
        "Check remote release metadata and determine whether a newer application version is available.",
        CapabilityRisk::ReadOnly,
        json!({
            "type": "object",
            "properties": {
                "force_refresh": {
                    "type": "boolean",
                    "default": false
                }
            },
            "additionalProperties": false
        }),
    )
    .map(|spec| {
        spec.with_group("update")
            .with_execution_mode(check_mode)
            .with_output_schema(check_output_schema)
    });

    let apply_spec = CapabilitySpec::new(
        CAPABILITY_UPDATE_APPLY,
        "Download, verify, and stage an available update asynchronously, optionally launching the external updater.",
        CapabilityRisk::Destructive,
        json!({
            "type": "object",
            "properties": {
                "launch_updater": {
                    "type": "boolean",
                    "default": false
                }
            },
            "additionalProperties": false
        }),
    )
    .map(|spec| {
        spec.with_group("update")
            .with_execution_mode(ExecutionMode::AsyncJob)
            .with_output_schema(job_handle_schema)
    });

    let status_spec = CapabilitySpec::new(
        CAPABILITY_UPDATE_STATUS,
        "Query current AppUpdaterRuntime phase, staged update record, last check summary, and active updater job_id.",
        CapabilityRisk::ReadOnly,
        json!({
            "type": "object",
            "properties": {},
            "additionalProperties": false
        }),
    )
    .map(|spec| {
        spec.with_group("update")
            .with_execution_mode(ExecutionMode::Sync)
            .with_output_schema(json!({
                "type": "object",
                "properties": {
                    "currentVersion": { "type": "string" },
                    "channel": { "type": "string" },
                    "phase": { "type": "string" },
                    "phaseDetail": { "type": "object" },
                    "installCapability": { "type": "string" },
                    "hydrated": { "type": "boolean" },
                    "isBusy": { "type": "boolean" },
                    "stagedReady": { "type": ["object", "null"] },
                    "lastCheck": { "type": ["object", "null"] },
                    "activeTargetVersion": { "type": ["string", "null"] },
                    "activeMirrorName": { "type": ["string", "null"] },
                    "activeJobId": { "type": ["string", "null"] },
                    "activeJob": { "type": ["object", "null"] }
                },
                "required": [
                    "currentVersion",
                    "channel",
                    "phase",
                    "phaseDetail",
                    "installCapability",
                    "hydrated",
                    "isBusy"
                ]
            }))
    });

    [check_spec, apply_spec, status_spec]
        .into_iter()
        .flatten()
        .collect()
}

fn serialize_check_result(runtime: &AppUpdaterRuntime, summary: &UpdateCheckSummary) -> Value {
    let status = runtime.status_snapshot();
    json!({
        "currentVersion": status.current_version,
        "targetVersion": summary.target_version,
        "channel": channel_name(&status.channel),
        "updateAvailable": summary.update_available,
        "publishedAt": summary.published_at,
        "installCapability": install_capability_name(summary.install_capability),
        "delta": serialize_delta_metrics(&summary.delta),
        "downloadLinks": serialize_download_links(&summary.download_links),
        "stagedReady": status.staged_ready.as_ref().map(serialize_staged_ready),
    })
}

fn serialize_apply_result(
    runtime: &AppUpdaterRuntime,
    report: &StagedUpdateReport,
    launch_plan: Option<&ExternalUpdaterLaunchPlan>,
) -> Value {
    let requires_elevation =
        report.handoff.requires_elevation || runtime.install_capability().requires_elevation();
    json!({
        "targetVersion": report.target_version,
        "staged": true,
        "readyToRestart": true,
        "launched": launch_plan.is_some(),
        "requiresElevation": requires_elevation,
        "stagingDir": report.staging_dir.to_string_lossy(),
        "skippedCount": report.skipped_count,
        "delta": serialize_delta_metrics(&report.delta),
        "launchPlan": launch_plan.map(|plan| json!({
            "updaterBinary": plan.updater_binary.to_string_lossy(),
            "args": plan.args,
            "requiresElevation": plan.requires_elevation,
        })),
    })
}

fn serialize_check_summary(summary: &UpdateCheckSummary) -> Value {
    json!({
        "targetVersion": summary.target_version,
        "publishedAt": summary.published_at,
        "updateAvailable": summary.update_available,
        "installCapability": install_capability_name(summary.install_capability),
        "delta": serialize_delta_metrics(&summary.delta),
        "downloadLinks": serialize_download_links(&summary.download_links),
    })
}

fn serialize_staged_ready(record: &StagedReadyRecord) -> Value {
    json!({
        "targetVersion": record.target_version,
        "requiresElevation": record.requires_elevation,
        "channel": channel_name(&record.channel),
    })
}

fn serialize_delta_metrics(delta: &UpdateDeltaMetrics) -> Value {
    json!({
        "downloadBytes": delta.download_bytes,
        "fullPackageBytes": delta.full_package_bytes,
        "skippedComponents": delta.skipped_components,
        "isIncremental": delta.is_incremental,
    })
}

fn serialize_download_links(links: &UpdateDownloadLinks) -> Value {
    json!({
        "mirrorUrl": links.mirror_url,
        "directUrl": links.direct_url,
        "releasePageUrl": links.release_page_url,
    })
}

fn channel_name(channel: &UpdateChannel) -> String {
    match channel {
        UpdateChannel::Stable => String::from("stable"),
        UpdateChannel::Preview => String::from("preview"),
        UpdateChannel::Custom(name) => name.clone(),
    }
}

const fn install_capability_name(capability: InstallCapability) -> &'static str {
    match capability {
        InstallCapability::WritableUserOrPortable => "writable_user_or_portable",
        InstallCapability::RequiresElevationUac => "requires_elevation_uac",
        InstallCapability::ManagedReadOnly => "managed_read_only",
    }
}

fn serialize_phase(phase: &UpdatePhaseState) -> (&'static str, Value) {
    match phase {
        UpdatePhaseState::Idle => ("idle", json!({})),
        UpdatePhaseState::Checking => ("checking", json!({})),
        UpdatePhaseState::UpToDate => ("up_to_date", json!({})),
        UpdatePhaseState::Available {
            target_version,
            published_date,
            delta,
            ..
        } => (
            "available",
            json!({
                "targetVersion": target_version,
                "publishedDate": published_date,
                "downloadBytes": delta.download_bytes,
                "fullPackageBytes": delta.full_package_bytes,
                "isIncremental": delta.is_incremental,
            }),
        ),
        UpdatePhaseState::Downloading {
            target_version,
            downloaded_bytes,
            total_bytes,
            bytes_per_sec,
            progress_percent,
            stage_detail,
            active_mirror_name,
            active_source_count,
        } => (
            "downloading",
            json!({
                "targetVersion": target_version,
                "downloadedBytes": downloaded_bytes,
                "totalBytes": total_bytes,
                "bytesPerSec": bytes_per_sec,
                "progressPercent": progress_percent,
                "stageDetail": stage_detail,
                "activeMirrorName": active_mirror_name,
                "activeSourceCount": active_source_count,
            }),
        ),
        UpdatePhaseState::Paused {
            target_version,
            downloaded_bytes,
            total_bytes,
            progress_percent,
            active_mirror_name,
        } => (
            "paused",
            json!({
                "targetVersion": target_version,
                "downloadedBytes": downloaded_bytes,
                "totalBytes": total_bytes,
                "progressPercent": progress_percent,
                "activeMirrorName": active_mirror_name,
            }),
        ),
        UpdatePhaseState::Verifying { target_version } => (
            "verifying",
            json!({
                "targetVersion": target_version,
            }),
        ),
        UpdatePhaseState::Staging { target_version } => (
            "staging",
            json!({
                "targetVersion": target_version,
            }),
        ),
        UpdatePhaseState::ReadyToRestart {
            target_version,
            requires_elevation,
        } => (
            "ready_to_restart",
            json!({
                "targetVersion": target_version,
                "requiresElevation": requires_elevation,
            }),
        ),
        UpdatePhaseState::ExternallyManaged { manager_hint } => (
            "externally_managed",
            json!({
                "managerHint": manager_hint,
            }),
        ),
        UpdatePhaseState::Failed {
            summary,
            diagnostic_detail,
            is_network_related,
            can_resume,
            retry_count,
            active_mirror_name,
        } => (
            "failed",
            json!({
                "summary": summary,
                "diagnosticDetail": diagnostic_detail,
                "isNetworkRelated": is_network_related,
                "canResume": can_resume,
                "retryCount": retry_count,
                "activeMirrorName": active_mirror_name,
            }),
        ),
        UpdatePhaseState::Cancelled => ("cancelled", json!({})),
    }
}
