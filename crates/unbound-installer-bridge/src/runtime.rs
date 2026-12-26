use std::fmt;
use std::path::PathBuf;
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use unbound_settings::{
    InstallArtifactAction, InstallArtifactOperation, InstallArtifactsPhase, InstallArtifactsState,
    SettingsEvent, SettingsRegistry, SettingsViewState,
};

use crate::backend::{
    DefaultInstallArtifactsBackend, InstallArtifactsBackend, InstallArtifactsError,
};
use crate::protocol::{
    ArtifactOperationOutcome, ArtifactsApplyPlan, ArtifactsApplyResult, ArtifactsApplyStatus,
    ArtifactsQueryResponse, MAX_PROTOCOL_OPERATIONS, is_valid_artifact_id,
};

pub type WakeCallback = Arc<dyn Fn() + Send + Sync>;

#[derive(Clone, Default)]
pub struct InstallArtifactsConfig {
    pub install_dir: Option<PathBuf>,
    pub maintenance_stub_name: Option<String>,
    pub temp_root: Option<PathBuf>,
    pub on_wake: Option<WakeCallback>,
}

impl fmt::Debug for InstallArtifactsConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("InstallArtifactsConfig")
            .field("install_dir", &self.install_dir)
            .field("maintenance_stub_name", &self.maintenance_stub_name)
            .field("temp_root", &self.temp_root)
            .field("has_wake", &self.on_wake.is_some())
            .finish()
    }
}

impl InstallArtifactsConfig {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    #[must_use]
    pub fn with_install_dir(mut self, install_dir: impl Into<PathBuf>) -> Self {
        self.install_dir = Some(install_dir.into());
        self
    }

    #[must_use]
    pub fn with_maintenance_stub_name(mut self, name: impl Into<String>) -> Self {
        self.maintenance_stub_name = Some(name.into());
        self
    }

    #[must_use]
    pub fn with_temp_root(mut self, temp_root: impl Into<PathBuf>) -> Self {
        self.temp_root = Some(temp_root.into());
        self
    }

    #[must_use]
    pub fn with_wake(mut self, on_wake: WakeCallback) -> Self {
        self.on_wake = Some(on_wake);
        self
    }

    #[must_use]
    pub fn build_default_backend(&self) -> DefaultInstallArtifactsBackend {
        let mut backend = match &self.install_dir {
            Some(dir) => DefaultInstallArtifactsBackend::for_install_dir(dir),
            None => DefaultInstallArtifactsBackend::new(),
        };
        if let Some(ref stub_name) = self.maintenance_stub_name {
            backend = backend.with_maintenance_stub_name(stub_name);
        }
        if let Some(ref temp_root) = self.temp_root {
            backend = backend.with_temp_root(temp_root);
        }
        backend
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum InstallArtifactsBridgeOutcome {
    Handled,
    Ignored,
}

#[derive(Debug, Default)]
struct RuntimeSharedState {
    state: InstallArtifactsState,
    revision: u64,
    in_flight_workers: usize,
}

struct RuntimeInner {
    backend: Arc<dyn InstallArtifactsBackend>,
    shared: Mutex<RuntimeSharedState>,
    idle_cv: Condvar,
    wake: Mutex<Option<WakeCallback>>,
}

impl RuntimeInner {
    fn notify_wake(&self) {
        let cb = self
            .wake
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        if let Some(cb) = cb {
            cb();
        }
    }

    fn finish_worker(&self, shared: &mut RuntimeSharedState) {
        shared.in_flight_workers = shared.in_flight_workers.saturating_sub(1);
        if shared.in_flight_workers == 0 {
            self.idle_cv.notify_all();
        }
    }
}

struct WorkerGuard {
    inner: Arc<RuntimeInner>,
}

impl Drop for WorkerGuard {
    fn drop(&mut self) {
        let mut guard = self
            .inner
            .shared
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        self.inner.finish_worker(&mut guard);
    }
}

pub struct InstallArtifactsRuntime {
    inner: Arc<RuntimeInner>,
}

impl fmt::Debug for InstallArtifactsRuntime {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let guard = self
            .inner
            .shared
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        f.debug_struct("InstallArtifactsRuntime")
            .field("available", &guard.state.is_available())
            .field("phase", &guard.state.phase)
            .field("revision", &guard.revision)
            .field("in_flight_workers", &guard.in_flight_workers)
            .finish()
    }
}

impl InstallArtifactsRuntime {
    #[must_use]
    pub fn new(config: InstallArtifactsConfig) -> Self {
        let backend: Arc<dyn InstallArtifactsBackend> = Arc::new(config.build_default_backend());
        Self::with_backend(backend, config.on_wake)
    }

    #[must_use]
    pub fn with_backend(
        backend: Arc<dyn InstallArtifactsBackend>,
        on_wake: Option<WakeCallback>,
    ) -> Self {
        Self {
            inner: Arc::new(RuntimeInner {
                backend,
                shared: Mutex::new(RuntimeSharedState::default()),
                idle_cv: Condvar::new(),
                wake: Mutex::new(on_wake),
            }),
        }
    }

    pub fn set_wake_callback(&self, on_wake: Option<WakeCallback>) {
        let mut guard = self
            .inner
            .wake
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        *guard = on_wake;
    }

    #[must_use]
    pub fn snapshot(&self) -> InstallArtifactsState {
        self.inner
            .shared
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .state
            .clone()
    }

    pub fn sync_to_settings(&self, view_state: &mut SettingsViewState) {
        view_state.install_artifacts = self.snapshot();
    }

    #[must_use]
    pub fn revision(&self) -> u64 {
        self.inner
            .shared
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .revision
    }

    #[must_use]
    pub fn is_busy(&self) -> bool {
        self.inner
            .shared
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .in_flight_workers
            > 0
    }

    pub fn start_probe(&self) -> bool {
        self.spawn_query_worker(false)
    }

    pub fn refresh(&self) -> bool {
        self.spawn_query_worker(true)
    }

    pub fn stage_toggle(&self, id: &str, enabled: bool) {
        let mut guard = self
            .inner
            .shared
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if !guard.state.uses_staged_batch_mode() {
            return;
        }
        guard.state.stage_toggle(id, enabled);
        if matches!(guard.state.phase, InstallArtifactsPhase::ElevationCancelled) {
            guard.state.phase = InstallArtifactsPhase::Ready;
        }
        guard.revision = guard.revision.saturating_add(1);
    }

    pub fn stage_repair(&self, id: &str) {
        let mut guard = self
            .inner
            .shared
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if !guard.state.uses_staged_batch_mode() {
            return;
        }
        guard.state.stage_repair(id);
        if matches!(guard.state.phase, InstallArtifactsPhase::ElevationCancelled) {
            guard.state.phase = InstallArtifactsPhase::Ready;
        }
        guard.revision = guard.revision.saturating_add(1);
    }

    pub fn discard_pending(&self) {
        let mut guard = self
            .inner
            .shared
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        guard.state.discard_pending();
        guard.revision = guard.revision.saturating_add(1);
    }

    pub fn apply_operations(&self, operations: Vec<InstallArtifactOperation>) -> bool {
        if operations.is_empty()
            || operations.len() > MAX_PROTOCOL_OPERATIONS
            || operations.iter().any(|op| !is_valid_artifact_id(&op.id))
        {
            return false;
        }
        {
            let mut guard = self
                .inner
                .shared
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            if guard.state.is_read_only() {
                return false;
            }
            let staged_mode = guard.state.uses_staged_batch_mode();
            guard.state.phase = InstallArtifactsPhase::Applying;
            guard.state.last_message = None;
            for op in &operations {
                guard.state.artifact_errors.remove(&op.id);
                if !staged_mode {
                    guard.state.busy_artifact_ids.insert(op.id.clone());
                }
            }
            guard.in_flight_workers = guard.in_flight_workers.saturating_add(1);
            guard.revision = guard.revision.saturating_add(1);
        }

        let inner = Arc::clone(&self.inner);
        let plan = ArtifactsApplyPlan::v1(operations);
        let spawn_res = thread::Builder::new()
            .name("unbound-artifacts-apply".to_owned())
            .spawn(move || {
                let _worker_guard = WorkerGuard {
                    inner: Arc::clone(&inner),
                };
                let outcome = inner.backend.apply(&plan);
                {
                    let mut guard = inner.shared.lock().unwrap_or_else(PoisonError::into_inner);
                    reconcile_apply_outcome(&mut guard.state, &plan.operations, outcome);
                    guard.revision = guard.revision.saturating_add(1);
                }
                inner.notify_wake();
            });

        if let Err(err) = spawn_res {
            let mut guard = self
                .inner
                .shared
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            guard.state.busy_artifact_ids.clear();
            let msg = format!("failed to spawn artifacts worker thread: {err}");
            guard.state.phase = InstallArtifactsPhase::Failed(msg.clone());
            guard.state.last_message = Some(msg);
            guard.revision = guard.revision.saturating_add(1);
            self.inner.finish_worker(&mut guard);
            return false;
        }
        true
    }

    #[must_use]
    pub fn wait_idle(&self, timeout: Duration) -> bool {
        let deadline = Instant::now() + timeout;
        let mut guard = self
            .inner
            .shared
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        while guard.in_flight_workers > 0 {
            let now = Instant::now();
            if now >= deadline {
                return false;
            }
            let remaining = deadline.saturating_duration_since(now);
            let (next_guard, wait_res) = self
                .inner
                .idle_cv
                .wait_timeout(guard, remaining)
                .unwrap_or_else(PoisonError::into_inner);
            guard = next_guard;
            if wait_res.timed_out() && guard.in_flight_workers > 0 {
                return false;
            }
        }
        true
    }

    fn spawn_query_worker(&self, mark_refreshing: bool) -> bool {
        {
            let mut guard = self
                .inner
                .shared
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            if mark_refreshing && guard.state.is_available() {
                guard.state.phase = InstallArtifactsPhase::Refreshing;
                guard.state.last_message = None;
            }
            guard.in_flight_workers = guard.in_flight_workers.saturating_add(1);
            guard.revision = guard.revision.saturating_add(1);
        }

        let inner = Arc::clone(&self.inner);
        let spawn_res = thread::Builder::new()
            .name("unbound-artifacts-query".to_owned())
            .spawn(move || {
                let _worker_guard = WorkerGuard {
                    inner: Arc::clone(&inner),
                };
                let outcome = inner.backend.query();
                {
                    let mut guard = inner.shared.lock().unwrap_or_else(PoisonError::into_inner);
                    reconcile_query_outcome(&mut guard.state, outcome);
                    guard.revision = guard.revision.saturating_add(1);
                }
                inner.notify_wake();
            });

        if let Err(err) = spawn_res {
            let mut guard = self
                .inner
                .shared
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            if guard.state.is_available() {
                let msg = format!("failed to spawn artifacts probe thread: {err}");
                guard.state.phase = InstallArtifactsPhase::Failed(msg.clone());
                guard.state.last_message = Some(msg);
            }
            guard.revision = guard.revision.saturating_add(1);
            self.inner.finish_worker(&mut guard);
            return false;
        }
        true
    }
}

#[derive(Clone, Debug)]
pub struct InstallArtifactsSettingsBridge {
    runtime: Arc<InstallArtifactsRuntime>,
}

impl InstallArtifactsSettingsBridge {
    #[must_use]
    pub fn new(runtime: Arc<InstallArtifactsRuntime>) -> Self {
        Self { runtime }
    }

    #[must_use]
    pub fn from_config(config: InstallArtifactsConfig) -> Self {
        Self::new(Arc::new(InstallArtifactsRuntime::new(config)))
    }

    #[must_use]
    pub fn default_for_current_exe(on_wake: Option<WakeCallback>) -> Self {
        let mut cfg = InstallArtifactsConfig::new();
        if let Some(cb) = on_wake {
            cfg = cfg.with_wake(cb);
        }
        let bridge = Self::from_config(cfg);
        let _ = bridge.start_probe();
        bridge
    }

    #[must_use]
    pub fn runtime(&self) -> &Arc<InstallArtifactsRuntime> {
        &self.runtime
    }

    pub fn set_wake_callback(&self, on_wake: Option<WakeCallback>) {
        self.runtime.set_wake_callback(on_wake);
    }

    pub fn start_probe(&self) -> bool {
        self.runtime.start_probe()
    }

    pub fn sync(&self, view_state: &mut SettingsViewState) {
        self.runtime.sync_to_settings(view_state);
    }

    #[must_use]
    pub fn revision(&self) -> u64 {
        self.runtime.revision()
    }

    #[must_use]
    pub fn wait_idle(&self, timeout: Duration) -> bool {
        self.runtime.wait_idle(timeout)
    }

    pub fn handle_event(
        &self,
        event: &SettingsEvent,
        settings: &mut SettingsViewState,
    ) -> InstallArtifactsBridgeOutcome {
        match event {
            SettingsEvent::InstallArtifactRefresh => {
                let _ = self.runtime.refresh();
                self.runtime.sync_to_settings(settings);
                InstallArtifactsBridgeOutcome::Handled
            }
            SettingsEvent::InstallArtifactSetEnabled { id, enabled } => {
                enum ToggleDecision {
                    Skip,
                    Staged,
                    Immediate,
                }
                let decision = {
                    let mut guard = self
                        .runtime
                        .inner
                        .shared
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner);
                    if guard.state.is_read_only() {
                        ToggleDecision::Skip
                    } else if let Some(artifact) = guard.state.find_artifact(id)
                        && artifact.is_toggleable()
                    {
                        if guard.state.uses_staged_batch_mode() {
                            guard.state.stage_toggle(id, *enabled);
                            if matches!(
                                guard.state.phase,
                                InstallArtifactsPhase::ElevationCancelled
                            ) {
                                guard.state.phase = InstallArtifactsPhase::Ready;
                            }
                            guard.revision = guard.revision.saturating_add(1);
                            ToggleDecision::Staged
                        } else {
                            ToggleDecision::Immediate
                        }
                    } else {
                        ToggleDecision::Skip
                    }
                };
                match decision {
                    ToggleDecision::Skip => return InstallArtifactsBridgeOutcome::Handled,
                    ToggleDecision::Staged => {}
                    ToggleDecision::Immediate => {
                        let action = if *enabled {
                            InstallArtifactAction::Enable
                        } else {
                            InstallArtifactAction::Disable
                        };
                        let _ = self
                            .runtime
                            .apply_operations(vec![InstallArtifactOperation::new(
                                id.clone(),
                                action,
                            )]);
                    }
                }
                self.runtime.sync_to_settings(settings);
                InstallArtifactsBridgeOutcome::Handled
            }
            SettingsEvent::InstallArtifactRepair { id } => {
                enum RepairDecision {
                    Skip,
                    Staged,
                    Immediate,
                }
                let decision = {
                    let mut guard = self
                        .runtime
                        .inner
                        .shared
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner);
                    if guard.state.is_read_only() {
                        RepairDecision::Skip
                    } else if let Some(artifact) = guard.state.find_artifact(id)
                        && artifact.can_repair()
                    {
                        if guard.state.uses_staged_batch_mode() {
                            guard.state.stage_repair(id);
                            if matches!(
                                guard.state.phase,
                                InstallArtifactsPhase::ElevationCancelled
                            ) {
                                guard.state.phase = InstallArtifactsPhase::Ready;
                            }
                            guard.revision = guard.revision.saturating_add(1);
                            RepairDecision::Staged
                        } else {
                            RepairDecision::Immediate
                        }
                    } else {
                        RepairDecision::Skip
                    }
                };
                match decision {
                    RepairDecision::Skip => return InstallArtifactsBridgeOutcome::Handled,
                    RepairDecision::Staged => {}
                    RepairDecision::Immediate => {
                        let _ = self
                            .runtime
                            .apply_operations(vec![InstallArtifactOperation::new(
                                id.clone(),
                                InstallArtifactAction::Repair,
                            )]);
                    }
                }
                self.runtime.sync_to_settings(settings);
                InstallArtifactsBridgeOutcome::Handled
            }
            SettingsEvent::InstallArtifactApplyBatch { operations } => {
                let effective_ops = {
                    let guard = self
                        .runtime
                        .inner
                        .shared
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner);
                    if guard.state.is_read_only() {
                        return InstallArtifactsBridgeOutcome::Handled;
                    }
                    if operations.is_empty() {
                        guard.state.pending_operations_vec()
                    } else {
                        operations.clone()
                    }
                };
                if !effective_ops.is_empty() {
                    let _ = self.runtime.apply_operations(effective_ops);
                }
                self.runtime.sync_to_settings(settings);
                InstallArtifactsBridgeOutcome::Handled
            }
            SettingsEvent::InstallArtifactDiscardPending => {
                self.runtime.discard_pending();
                self.runtime.sync_to_settings(settings);
                InstallArtifactsBridgeOutcome::Handled
            }
            _ => InstallArtifactsBridgeOutcome::Ignored,
        }
    }

    pub fn poll_view_enter_refresh(
        &self,
        view_state: &mut SettingsViewState,
        registry: &SettingsRegistry,
        now_ms: u64,
    ) -> bool {
        if let Some(event) = view_state.poll_install_artifacts_enter_refresh(registry, now_ms) {
            let _ = self.handle_event(&event, view_state);
            return true;
        }
        false
    }
}

fn apply_protocol_snapshot(state: &mut InstallArtifactsState, response: ArtifactsQueryResponse) {
    let ArtifactsQueryResponse {
        app_id,
        scope,
        elevation_required,
        elevation_supported,
        artifacts,
        readonly_command_hint,
        ..
    } = response;
    let descriptors = artifacts
        .into_iter()
        .map(crate::protocol::ProtocolArtifactDescriptor::into_settings_descriptor)
        .collect();
    state.apply_snapshot(
        app_id,
        scope,
        elevation_required,
        elevation_supported,
        descriptors,
    );
    state.readonly_command_hint = readonly_command_hint;
}

fn reconcile_query_outcome(
    state: &mut InstallArtifactsState,
    outcome: Result<Option<ArtifactsQueryResponse>, InstallArtifactsError>,
) {
    match outcome {
        Ok(Some(response)) => {
            apply_protocol_snapshot(state, response);
            state.last_message = None;
        }
        Ok(None) => {
            state.clear_unavailable();
        }
        Err(err) => {
            if state.is_available() {
                state.busy_artifact_ids.clear();
                let msg = err.to_string();
                state.phase = InstallArtifactsPhase::Failed(msg.clone());
                state.last_message = Some(msg);
            } else {
                state.clear_unavailable();
            }
        }
    }
}

fn reconcile_apply_outcome(
    state: &mut InstallArtifactsState,
    submitted: &[InstallArtifactOperation],
    outcome: Result<ArtifactsApplyResult, InstallArtifactsError>,
) {
    match outcome {
        Ok(result) => match result.status {
            ArtifactsApplyStatus::Ok => {
                if let Some(snapshot) = result.snapshot {
                    apply_protocol_snapshot(state, snapshot);
                } else {
                    apply_item_states_fallback(state, &result.results);
                    state.busy_artifact_ids.clear();
                    state.phase = if state.is_available() {
                        InstallArtifactsPhase::Ready
                    } else {
                        InstallArtifactsPhase::Unavailable
                    };
                }
                for op in submitted {
                    state.pending_operations.remove(&op.id);
                    state.artifact_errors.remove(&op.id);
                }
                state.last_message = result.message;
            }
            ArtifactsApplyStatus::Partial => {
                if let Some(snapshot) = result.snapshot {
                    apply_protocol_snapshot(state, snapshot);
                } else {
                    apply_item_states_fallback(state, &result.results);
                    state.busy_artifact_ids.clear();
                }
                let mut failed_count = 0usize;
                for item in result.results {
                    match item.outcome {
                        ArtifactOperationOutcome::Applied | ArtifactOperationOutcome::Unchanged => {
                            state.pending_operations.remove(&item.id);
                            state.artifact_errors.remove(&item.id);
                        }
                        ArtifactOperationOutcome::Failed => {
                            failed_count = failed_count.saturating_add(1);
                            let err_msg = item
                                .error
                                .filter(|s| !s.trim().is_empty())
                                .unwrap_or_else(|| "Artifact operation failed".to_owned());
                            state.artifact_errors.insert(item.id, err_msg);
                        }
                    }
                }
                let summary = result.message.unwrap_or_else(|| {
                    if failed_count > 0 {
                        format!("{failed_count} installation artifact change(s) failed to apply")
                    } else {
                        "Some installation artifact changes failed to apply".to_owned()
                    }
                });
                state.phase = InstallArtifactsPhase::Failed(summary.clone());
                state.last_message = Some(summary);
            }
            ArtifactsApplyStatus::ElevationCancelled => {
                if let Some(snapshot) = result.snapshot {
                    apply_protocol_snapshot(state, snapshot);
                }
                state.mark_elevation_cancelled(result.message);
            }
            ArtifactsApplyStatus::Failed => {
                if let Some(snapshot) = result.snapshot {
                    apply_protocol_snapshot(state, snapshot);
                } else {
                    apply_item_states_fallback(state, &result.results);
                    state.busy_artifact_ids.clear();
                }
                let mut first_item_error: Option<String> = None;
                for item in result.results {
                    if item.outcome == ArtifactOperationOutcome::Failed {
                        let err_msg = item
                            .error
                            .filter(|s| !s.trim().is_empty())
                            .unwrap_or_else(|| "Artifact operation failed".to_owned());
                        if first_item_error.is_none() {
                            first_item_error = Some(err_msg.clone());
                        }
                        state.artifact_errors.insert(item.id, err_msg);
                    }
                }
                let summary = result
                    .message
                    .or(first_item_error)
                    .unwrap_or_else(|| "Failed to apply installation changes".to_owned());
                state.phase = InstallArtifactsPhase::Failed(summary.clone());
                state.last_message = Some(summary);
            }
        },
        Err(err) => {
            state.busy_artifact_ids.clear();
            let msg = err.to_string();
            state.phase = InstallArtifactsPhase::Failed(msg.clone());
            state.last_message = Some(msg);
        }
    }
}

fn apply_item_states_fallback(
    state: &mut InstallArtifactsState,
    results: &[crate::protocol::ArtifactOperationResult],
) {
    for item in results {
        if let Some(artifact) = state.artifacts.iter_mut().find(|a| a.id == item.id) {
            artifact.state = item.new_state;
        }
    }
}
