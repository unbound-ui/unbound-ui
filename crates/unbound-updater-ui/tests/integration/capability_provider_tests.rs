use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use serde_json::json;
use unbound_app::capability::{
    CapabilityError, CapabilityProvider, CapabilityRegistry, CapabilityRisk, ExecutionMode,
    InvocationActor, InvocationContext,
};
use unbound_app::control_plane::jobs::{JobHandle, JobManager, JobState};
use unbound_updater_core::{PackManifestOptions, pack_manifest};
use unbound_updater_ui::{
    AppUpdaterConfig, AppUpdaterRuntime, ArtifactFetcher, CAPABILITY_UPDATE_APPLY,
    CAPABILITY_UPDATE_CHECK, CAPABILITY_UPDATE_STATUS, DetectedSystemProxy, DownloadChunkCallback,
    ExternalUpdaterLaunchPlan, HttpDownloadResponse, InstallCapability, MirrorLatencyBand,
    MirrorProbeResult, ProcessLauncher, SharedNetworkProfile, UPDATER_CAPABILITY_PROVIDER_ID,
    UpdaterBackend, UpdaterCapabilityProvider, UpdaterError, UpdaterResult, UrlMirrorRule,
    map_updater_error_to_capability_error,
};

static CAP_TEST_SEQ: AtomicU64 = AtomicU64::new(0);

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(label: &str) -> Self {
        let seq = CAP_TEST_SEQ.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "unbound-updater-cap-{label}-{}-{seq}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).expect("create temp dir");
        Self { path }
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

struct MemoryFetcher {
    urls: BTreeMap<String, Vec<u8>>,
    pause_gate: Option<Arc<AtomicBool>>,
    entered_download: Option<Arc<AtomicBool>>,
    forced_network_error: Option<String>,
}

impl ArtifactFetcher for MemoryFetcher {
    fn fetch_bytes(
        &self,
        url: &str,
        cancel_flag: Option<Arc<AtomicBool>>,
        mut on_chunk: Option<DownloadChunkCallback<'_>>,
    ) -> UpdaterResult<HttpDownloadResponse> {
        if cancel_flag
            .as_deref()
            .is_some_and(|flag| flag.load(Ordering::Relaxed))
        {
            return Err(UpdaterError::Cancelled);
        }
        if let Some(ref gate) = self.pause_gate
            && !url.ends_with(".json")
        {
            if let Some(ref entered) = self.entered_download {
                entered.store(true, Ordering::Release);
            }
            while gate.load(Ordering::Acquire) {
                if cancel_flag
                    .as_deref()
                    .is_some_and(|flag| flag.load(Ordering::Relaxed))
                {
                    return Err(UpdaterError::Cancelled);
                }
                thread::sleep(Duration::from_millis(5));
            }
        }
        if let Some(ref msg) = self.forced_network_error {
            return Err(UpdaterError::network(format!("{msg}: {url}"), Some(503)));
        }
        let Some(bytes) = self.urls.get(url) else {
            return Err(UpdaterError::network(
                format!("404 not found: {url}"),
                Some(404),
            ));
        };
        if let Some(cb) = on_chunk.as_mut() {
            let half = bytes.len() / 2;
            if half > 0 {
                cb(half as u64, Some(bytes.len() as u64), None);
            }
            cb(bytes.len() as u64, Some(bytes.len() as u64), None);
        }
        Ok(HttpDownloadResponse {
            bytes: bytes.clone(),
            status_code: 200,
            final_url: url.to_string(),
            active_mirror_name: None,
            etag: None,
        })
    }
}

struct RecordingLauncher {
    launched: Arc<Mutex<Vec<ExternalUpdaterLaunchPlan>>>,
}

impl ProcessLauncher for RecordingLauncher {
    fn launch(&self, plan: &ExternalUpdaterLaunchPlan) -> UpdaterResult<Option<u32>> {
        self.launched.lock().unwrap().push(plan.clone());
        Ok(Some(7788))
    }
}

struct FakeBackend {
    urls: BTreeMap<String, Vec<u8>>,
    launched: Arc<Mutex<Vec<ExternalUpdaterLaunchPlan>>>,
    pause_gate: Option<Arc<AtomicBool>>,
    entered_download: Option<Arc<AtomicBool>>,
    forced_network_error: Option<String>,
}

impl FakeBackend {
    fn new(urls: BTreeMap<String, Vec<u8>>) -> Self {
        Self {
            urls,
            launched: Arc::new(Mutex::new(Vec::new())),
            pause_gate: None,
            entered_download: None,
            forced_network_error: None,
        }
    }

    fn with_network_error(msg: impl Into<String>) -> Self {
        let mut backend = Self::new(BTreeMap::new());
        backend.forced_network_error = Some(msg.into());
        backend
    }

    fn launched_plans(&self) -> Vec<ExternalUpdaterLaunchPlan> {
        self.launched.lock().unwrap().clone()
    }
}

impl UpdaterBackend for FakeBackend {
    fn build_fetcher(
        &self,
        _profile: &SharedNetworkProfile,
        _user_agent: &str,
    ) -> UpdaterResult<Arc<dyn ArtifactFetcher>> {
        Ok(Arc::new(MemoryFetcher {
            urls: self.urls.clone(),
            pause_gate: self.pause_gate.clone(),
            entered_download: self.entered_download.clone(),
            forced_network_error: self.forced_network_error.clone(),
        }))
    }

    fn probe_mirror(
        &self,
        _profile: &SharedNetworkProfile,
        _user_agent: &str,
        rule: &UrlMirrorRule,
    ) -> MirrorProbeResult {
        MirrorProbeResult {
            rule_id: rule.id.clone(),
            probed_url: rule.target.clone(),
            reachable: true,
            latency_ms: Some(12),
            status_code: Some(200),
            method_used: "HEAD",
            band: MirrorLatencyBand::Fast,
            error: None,
        }
    }

    fn test_connectivity(
        &self,
        _profile: &SharedNetworkProfile,
        _user_agent: &str,
        probe_url: &str,
    ) -> Result<String, String> {
        Ok(probe_url.to_string())
    }

    fn detect_system_proxy(&self) -> DetectedSystemProxy {
        DetectedSystemProxy::default()
    }

    fn fetch_rules_document(
        &self,
        _profile: &SharedNetworkProfile,
        _user_agent: &str,
        _url: &str,
    ) -> UpdaterResult<String> {
        Err(UpdaterError::network("no rules doc configured", None))
    }

    fn process_launcher(&self) -> Arc<dyn ProcessLauncher> {
        Arc::new(RecordingLauncher {
            launched: Arc::clone(&self.launched),
        })
    }
}

fn build_v1_to_v2_fixture(
    root: &Path,
) -> (PathBuf, PathBuf, PathBuf, String, BTreeMap<String, Vec<u8>>) {
    let app_dir = root.join("app");
    let updates_dir = root.join("updates");
    let v2_root = root.join("v2-root");
    let out_dir = root.join("release-out");
    fs::create_dir_all(&app_dir).unwrap();
    fs::create_dir_all(&updates_dir).unwrap();
    fs::create_dir_all(&v2_root).unwrap();

    let app_bin = app_dir.join("demo-app");
    fs::write(&app_bin, b"demo-app-binary-v1").unwrap();
    fs::write(app_dir.join("demo-updater"), b"external-updater-bin").unwrap();

    fs::write(v2_root.join("demo-app"), b"demo-app-binary-v2-upgraded").unwrap();
    fs::write(v2_root.join("assets.dat"), b"new-assets-v2").unwrap();

    let base_url =
        String::from("https://github.com/unbound-ui/unbound-ui/releases/download/v2.0.0");
    let report = pack_manifest(&PackManifestOptions {
        root_dir: v2_root,
        version: String::from("2.0.0"),
        channel: String::from("stable"),
        platform: String::from("linux-x64"),
        asset_base_url: base_url.clone(),
        published_at: None,
        immutable_components: Vec::new(),
        delta_targets: Vec::new(),
        prev_manifests: Vec::new(),
        prev_dirs: Vec::new(),
        patch_threshold: 0.70,
        compression: String::from("none"),
        out_dir: out_dir.clone(),
        out_manifest: out_dir.join("update-manifest-linux-x64.json"),
        full_package: Some(unbound_updater_core::FullPackage {
            url: format!("{base_url}/demo-linux-x64.tar.gz"),
            sha256: unbound_updater_core::sha256_hex(b"full-pkg"),
            size: 4096,
            compression: String::from("tar.gz"),
        }),
    })
    .expect("pack manifest");

    let mut urls = BTreeMap::new();
    for entry in fs::read_dir(&out_dir).unwrap().flatten() {
        if entry.path().is_file() {
            let name = entry.file_name().to_string_lossy().into_owned();
            let bytes = fs::read(entry.path()).unwrap();
            urls.insert(format!("{base_url}/{name}"), bytes);
        }
    }
    let manifest_url = format!(
        "{base_url}/{}",
        report.manifest_path.file_name().unwrap().to_string_lossy()
    );
    (app_dir, updates_dir, app_bin, manifest_url, urls)
}

fn build_test_runtime(
    tmp: &TempDir,
    install_capability: InstallCapability,
    backend: Arc<FakeBackend>,
) -> (Arc<AppUpdaterRuntime>, String) {
    let (app_dir, updates_dir, relaunch_exe, manifest_url, _) = build_v1_to_v2_fixture(tmp.path());
    let mut config =
        AppUpdaterConfig::new("unbound-ui/unbound-ui", "demo-app", "1.0.0", "demo-updater")
            .with_paths(app_dir, updates_dir, relaunch_exe)
            .with_install_capability(install_capability)
            .without_signature_verifier();
    config.target_platform = Some(String::from("linux-x64"));
    config.manifest_url_override = Some(manifest_url.clone());
    config.app_network_profile_path = Some(tmp.path().join("app-net.toml"));
    let runtime = Arc::new(AppUpdaterRuntime::with_backend(config, backend).unwrap());
    (runtime, manifest_url)
}

fn build_fixture_runtime_and_backend(
    tmp: &TempDir,
    install_capability: InstallCapability,
) -> (Arc<AppUpdaterRuntime>, Arc<FakeBackend>) {
    let (app_dir, updates_dir, relaunch_exe, manifest_url, urls) =
        build_v1_to_v2_fixture(tmp.path());
    let mut config =
        AppUpdaterConfig::new("unbound-ui/unbound-ui", "demo-app", "1.0.0", "demo-updater")
            .with_paths(app_dir, updates_dir, relaunch_exe)
            .with_install_capability(install_capability)
            .without_signature_verifier();
    config.target_platform = Some(String::from("linux-x64"));
    config.manifest_url_override = Some(manifest_url);
    config.app_network_profile_path = Some(tmp.path().join("app-net.toml"));
    let backend = Arc::new(FakeBackend::new(urls));
    let runtime = Arc::new(AppUpdaterRuntime::with_backend(config, backend.clone()).unwrap());
    (runtime, backend)
}

fn test_ctx(request_id: &str) -> InvocationContext {
    InvocationContext::new(InvocationActor::Agent, request_id)
}

#[test]
fn provider_registers_specs_with_valid_names_schemas_and_risk_levels() {
    let tmp = TempDir::new("register");
    let (runtime, _backend) =
        build_fixture_runtime_and_backend(&tmp, InstallCapability::WritableUserOrPortable);
    let jobs = JobManager::with_defaults();
    let provider = UpdaterCapabilityProvider::new(runtime, jobs.clone());

    assert_eq!(provider.provider_id(), UPDATER_CAPABILITY_PROVIDER_ID);
    assert_eq!(provider.check_execution_mode(), ExecutionMode::AsyncJob);

    let mut registry = CapabilityRegistry::new();
    jobs.register_builtin_capabilities(&mut registry).unwrap();
    provider.register(&mut registry).unwrap();

    let check_spec = registry.get(CAPABILITY_UPDATE_CHECK).unwrap();
    assert_eq!(check_spec.risk, CapabilityRisk::ReadOnly);
    assert_eq!(check_spec.execution_mode, ExecutionMode::AsyncJob);
    assert_eq!(check_spec.mcp_tool_name(), "update_check");
    assert!(check_spec.input_schema.is_object());
    assert!(check_spec.output_schema.is_some());

    let apply_spec = registry.get(CAPABILITY_UPDATE_APPLY).unwrap();
    assert_eq!(apply_spec.risk, CapabilityRisk::Destructive);
    assert_eq!(apply_spec.execution_mode, ExecutionMode::AsyncJob);
    assert_eq!(apply_spec.mcp_tool_name(), "update_apply");
    assert!(apply_spec.input_schema.is_object());
    assert!(apply_spec.output_schema.is_some());

    let status_spec = registry.get(CAPABILITY_UPDATE_STATUS).unwrap();
    assert_eq!(status_spec.risk, CapabilityRisk::ReadOnly);
    assert_eq!(status_spec.execution_mode, ExecutionMode::Sync);
    assert_eq!(status_spec.mcp_tool_name(), "update_status");
    assert!(status_spec.input_schema.is_object());
    assert!(status_spec.output_schema.is_some());

    assert!(registry.get_by_mcp_name("update_check").is_some());
    assert!(registry.get_by_mcp_name("update_apply").is_some());
    assert!(registry.get_by_mcp_name("update_status").is_some());

    let dup_err = provider.register(&mut registry).unwrap_err();
    assert!(matches!(dup_err, CapabilityError::InvalidInput { .. }));

    let sync_provider = provider.with_check_execution_mode(ExecutionMode::Sync);
    assert_eq!(sync_provider.check_execution_mode(), ExecutionMode::Sync);
    let mut sync_registry = CapabilityRegistry::new();
    sync_provider.register(&mut sync_registry).unwrap();
    assert_eq!(
        sync_registry
            .get(CAPABILITY_UPDATE_CHECK)
            .unwrap()
            .execution_mode,
        ExecutionMode::Sync
    );
}

#[test]
fn update_check_async_job_succeeds_and_updates_status() {
    let tmp = TempDir::new("check-async");
    let (runtime, _backend) =
        build_fixture_runtime_and_backend(&tmp, InstallCapability::WritableUserOrPortable);
    let jobs = JobManager::with_defaults();
    let provider = UpdaterCapabilityProvider::new(runtime, jobs.clone());

    let raw_handle = provider
        .invoke(CAPABILITY_UPDATE_CHECK, &test_ctx("req-check-1"), json!({}))
        .unwrap();
    let handle: JobHandle = serde_json::from_value(raw_handle).unwrap();
    assert_eq!(handle.capability, CAPABILITY_UPDATE_CHECK);

    let snapshot = jobs
        .wait_for_completion(&handle.job_id, Duration::from_secs(5))
        .unwrap();
    assert_eq!(snapshot.state, JobState::Succeeded);
    assert_eq!(snapshot.stage.as_deref(), Some("completed"));
    assert!((snapshot.progress - 1.0).abs() < f32::EPSILON);

    let result = snapshot.result.expect("check job result");
    assert_eq!(result["currentVersion"], "1.0.0");
    assert_eq!(result["targetVersion"], "2.0.0");
    assert_eq!(result["channel"], "stable");
    assert_eq!(result["updateAvailable"], true);

    let status = provider
        .invoke(
            CAPABILITY_UPDATE_STATUS,
            &test_ctx("req-status-1"),
            json!({}),
        )
        .unwrap();
    assert_eq!(status["currentVersion"], "1.0.0");
    assert_eq!(status["phase"], "available");
    assert_eq!(status["lastCheck"]["targetVersion"], "2.0.0");
    assert!(status["activeJobId"].is_null());
}

#[test]
fn update_check_sync_mode_returns_result_directly() {
    let tmp = TempDir::new("check-sync");
    let (runtime, _backend) =
        build_fixture_runtime_and_backend(&tmp, InstallCapability::WritableUserOrPortable);
    let jobs = JobManager::with_defaults();
    let provider = UpdaterCapabilityProvider::new(runtime, jobs.clone())
        .with_check_execution_mode(ExecutionMode::Sync);

    let result = provider
        .invoke(
            CAPABILITY_UPDATE_CHECK,
            &test_ctx("req-check-sync"),
            json!({ "force_refresh": true }),
        )
        .unwrap();
    assert_eq!(result["updateAvailable"], true);
    assert_eq!(result["targetVersion"], "2.0.0");
    assert_eq!(jobs.total_count(), 0);
}

#[test]
fn update_apply_async_job_stages_reports_progress_and_updates_status() {
    let tmp = TempDir::new("apply-stage");
    let (runtime, backend) =
        build_fixture_runtime_and_backend(&tmp, InstallCapability::WritableUserOrPortable);
    let jobs = JobManager::with_defaults();
    let provider = UpdaterCapabilityProvider::new(runtime, jobs.clone());

    let raw_handle = provider
        .invoke(CAPABILITY_UPDATE_APPLY, &test_ctx("req-apply-1"), json!({}))
        .unwrap();
    let handle: JobHandle = serde_json::from_value(raw_handle).unwrap();
    assert_eq!(handle.capability, CAPABILITY_UPDATE_APPLY);

    let snapshot = jobs
        .wait_for_completion(&handle.job_id, Duration::from_secs(10))
        .unwrap();
    assert_eq!(snapshot.state, JobState::Succeeded);
    assert_eq!(snapshot.stage.as_deref(), Some("ready_to_restart"));
    assert!((snapshot.progress - 1.0).abs() < f32::EPSILON);

    let result = snapshot.result.expect("apply job result");
    assert_eq!(result["targetVersion"], "2.0.0");
    assert_eq!(result["staged"], true);
    assert_eq!(result["readyToRestart"], true);
    assert_eq!(result["launched"], false);
    assert!(result["launchPlan"].is_null());
    assert!(backend.launched_plans().is_empty());

    let status = provider
        .invoke(
            CAPABILITY_UPDATE_STATUS,
            &test_ctx("req-status-after-stage"),
            json!({}),
        )
        .unwrap();
    assert_eq!(status["phase"], "ready_to_restart");
    assert_eq!(status["stagedReady"]["targetVersion"], "2.0.0");
    assert_eq!(status["stagedReady"]["channel"], "stable");
    assert!(status["activeJobId"].is_null());
}

#[test]
fn update_apply_with_launch_updater_invokes_process_launcher() {
    let tmp = TempDir::new("apply-launch");
    let (runtime, backend) =
        build_fixture_runtime_and_backend(&tmp, InstallCapability::WritableUserOrPortable);
    let jobs = JobManager::with_defaults();
    let provider = UpdaterCapabilityProvider::new(runtime, jobs.clone());

    let raw_handle = provider
        .invoke(
            CAPABILITY_UPDATE_APPLY,
            &test_ctx("req-apply-launch"),
            json!({ "launch_updater": true }),
        )
        .unwrap();
    let handle: JobHandle = serde_json::from_value(raw_handle).unwrap();

    let snapshot = jobs
        .wait_for_completion(&handle.job_id, Duration::from_secs(10))
        .unwrap();
    assert_eq!(snapshot.state, JobState::Succeeded);
    assert_eq!(snapshot.stage.as_deref(), Some("installed"));
    assert!((snapshot.progress - 1.0).abs() < f32::EPSILON);

    let result = snapshot.result.expect("apply launch result");
    assert_eq!(result["launched"], true);
    assert!(result["launchPlan"]["updaterBinary"].is_string());
    assert_eq!(backend.launched_plans().len(), 1);
}

#[test]
fn update_apply_supports_active_job_status_busy_rejection_and_cancellation() {
    let tmp = TempDir::new("apply-cancel");
    let (app_dir, updates_dir, relaunch_exe, manifest_url, urls) =
        build_v1_to_v2_fixture(tmp.path());

    let pause_gate = Arc::new(AtomicBool::new(true));
    let entered_download = Arc::new(AtomicBool::new(false));
    let mut backend = FakeBackend::new(urls);
    backend.pause_gate = Some(Arc::clone(&pause_gate));
    backend.entered_download = Some(Arc::clone(&entered_download));
    let backend = Arc::new(backend);

    let mut config =
        AppUpdaterConfig::new("unbound-ui/unbound-ui", "demo-app", "1.0.0", "demo-updater")
            .with_paths(app_dir, updates_dir, relaunch_exe)
            .with_install_capability(InstallCapability::WritableUserOrPortable)
            .without_signature_verifier();
    config.target_platform = Some(String::from("linux-x64"));
    config.manifest_url_override = Some(manifest_url);
    config.app_network_profile_path = Some(tmp.path().join("app-net.toml"));

    let runtime = Arc::new(AppUpdaterRuntime::with_backend(config, backend.clone()).unwrap());
    let jobs = JobManager::with_defaults();
    let provider = UpdaterCapabilityProvider::new(runtime, jobs.clone());

    let raw_handle = provider
        .invoke(
            CAPABILITY_UPDATE_APPLY,
            &test_ctx("req-apply-cancel"),
            json!({ "launch_updater": true }),
        )
        .unwrap();
    let handle: JobHandle = serde_json::from_value(raw_handle).unwrap();

    let wait_deadline = Instant::now() + Duration::from_secs(5);
    while !entered_download.load(Ordering::Acquire) && Instant::now() < wait_deadline {
        thread::sleep(Duration::from_millis(5));
    }
    assert!(entered_download.load(Ordering::Acquire));

    let status = provider
        .invoke(
            CAPABILITY_UPDATE_STATUS,
            &test_ctx("req-status-active"),
            json!({}),
        )
        .unwrap();
    assert_eq!(status["isBusy"], true);
    assert_eq!(status["activeJobId"], handle.job_id.as_str());
    assert_eq!(status["activeJob"]["state"], "running");

    let busy_err = provider
        .invoke(
            CAPABILITY_UPDATE_APPLY,
            &test_ctx("req-apply-dup"),
            json!({}),
        )
        .unwrap_err();
    assert!(matches!(busy_err, CapabilityError::Busy { .. }));

    let cancel_snap = jobs.cancel(&handle.job_id).unwrap();
    assert!(cancel_snap.cancel_requested);

    let terminal = jobs
        .wait_for_completion(&handle.job_id, Duration::from_secs(5))
        .unwrap();
    assert_eq!(terminal.state, JobState::Cancelled);
    assert!(backend.launched_plans().is_empty());
    assert!(provider.active_job_id().is_none());
}

#[test]
fn managed_readonly_and_network_errors_map_to_capability_errors() {
    let tmp = TempDir::new("errors");
    let (readonly_runtime, _backend) =
        build_fixture_runtime_and_backend(&tmp, InstallCapability::ManagedReadOnly);
    let jobs = JobManager::with_defaults();
    let readonly_provider = UpdaterCapabilityProvider::new(readonly_runtime, jobs.clone());

    let raw_handle = readonly_provider
        .invoke(
            CAPABILITY_UPDATE_APPLY,
            &test_ctx("req-readonly-apply"),
            json!({}),
        )
        .unwrap();
    let handle: JobHandle = serde_json::from_value(raw_handle).unwrap();
    let terminal = jobs
        .wait_for_completion(&handle.job_id, Duration::from_secs(5))
        .unwrap();
    assert_eq!(terminal.state, JobState::Failed);
    assert!(matches!(
        terminal.error,
        Some(CapabilityError::PermissionDenied {
            required_risk: Some(CapabilityRisk::Destructive),
            ..
        })
    ));

    let tmp_net = TempDir::new("net-error");
    let net_backend = Arc::new(FakeBackend::with_network_error("upstream unavailable"));
    let (net_runtime, _) = build_test_runtime(
        &tmp_net,
        InstallCapability::WritableUserOrPortable,
        net_backend,
    );
    let net_provider = UpdaterCapabilityProvider::new(net_runtime, jobs.clone());
    let raw_check = net_provider
        .invoke(
            CAPABILITY_UPDATE_CHECK,
            &test_ctx("req-net-check"),
            json!({}),
        )
        .unwrap();
    let check_handle: JobHandle = serde_json::from_value(raw_check).unwrap();
    let check_terminal = jobs
        .wait_for_completion(&check_handle.job_id, Duration::from_secs(5))
        .unwrap();
    assert_eq!(check_terminal.state, JobState::Failed);
    assert!(matches!(
        check_terminal.error,
        Some(CapabilityError::Internal { .. })
    ));

    assert!(matches!(
        map_updater_error_to_capability_error(&UpdaterError::InvalidConfig(String::from("bad"))),
        CapabilityError::InvalidInput { .. }
    ));
    assert!(matches!(
        map_updater_error_to_capability_error(&UpdaterError::InvalidUrl(String::from("bad url"))),
        CapabilityError::InvalidInput { .. }
    ));
    assert!(matches!(
        map_updater_error_to_capability_error(&UpdaterError::AlreadyInProgress {
            active_job_id: 7
        }),
        CapabilityError::Busy { .. }
    ));
    assert!(matches!(
        map_updater_error_to_capability_error(&UpdaterError::RateLimited {
            message: String::from("429"),
            status_code: 429,
        }),
        CapabilityError::Busy { .. }
    ));
    assert!(matches!(
        map_updater_error_to_capability_error(&UpdaterError::Paused),
        CapabilityError::Busy { .. }
    ));
    assert!(matches!(
        map_updater_error_to_capability_error(&UpdaterError::ManagedReadOnlyInstall {
            target_dir: String::from("/opt/app"),
        }),
        CapabilityError::PermissionDenied {
            required_risk: Some(CapabilityRisk::Destructive),
            ..
        }
    ));
    assert!(matches!(
        map_updater_error_to_capability_error(&UpdaterError::Handoff(String::from("missing"))),
        CapabilityError::Internal { .. }
    ));
}

#[test]
fn invalid_params_unknown_capability_and_handlers_work() {
    let tmp = TempDir::new("handlers");
    let (runtime, _backend) =
        build_fixture_runtime_and_backend(&tmp, InstallCapability::WritableUserOrPortable);
    let jobs = JobManager::with_defaults();
    let provider = UpdaterCapabilityProvider::new(runtime, jobs);

    let unknown_err = provider
        .invoke("update.unknown", &test_ctx("req-unknown"), json!({}))
        .unwrap_err();
    assert!(matches!(unknown_err, CapabilityError::NotFound { .. }));

    let array_err = provider
        .invoke(CAPABILITY_UPDATE_STATUS, &test_ctx("req-bad-1"), json!([1]))
        .unwrap_err();
    assert!(matches!(array_err, CapabilityError::InvalidInput { .. }));

    let unknown_field_err = provider
        .invoke(
            CAPABILITY_UPDATE_APPLY,
            &test_ctx("req-bad-2"),
            json!({ "unexpected": true }),
        )
        .unwrap_err();
    assert!(matches!(
        unknown_field_err,
        CapabilityError::InvalidInput { .. }
    ));

    let handlers = provider.handlers();
    assert_eq!(handlers.len(), 3);
    let status_handler = handlers
        .iter()
        .find(|(name, _)| *name == CAPABILITY_UPDATE_STATUS)
        .map(|(_, h)| Arc::clone(h))
        .expect("status handler");
    let status = status_handler
        .invoke(&test_ctx("req-handler-status"), serde_json::Value::Null)
        .unwrap();
    assert_eq!(status["currentVersion"], "1.0.0");
    assert_eq!(status["phase"], "idle");
}
