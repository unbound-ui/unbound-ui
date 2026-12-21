//! `AppUpdaterRuntime` 与 `UpdateSettingsBridge` 离线端到端集成测试。
//!
//! 通过 [`UpdaterBackend`] 高层策略接缝隔离真实网络与进程启动，确定性验证：
//! - 启动 `auto_check` 幂等触发与唤醒回调；
//! - 完整增量检查 -> 下载暂存 -> 重启交接 / `on_exit` 延迟交接闭环；
//! - 下载暂停、断点保留与恢复续传；
//! - 三类安装权限边界（`WritableUserOrPortable` / `RequiresElevationUac` / `ManagedReadOnly`）；
//! - 全部 `SettingsEvent::Network*` 与 `SettingsEvent::Update*` 事件分发及代理热重载。

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use unbound_settings::{
    MirrorProbeStatus, MirrorRuleView, NetworkProfileMode as SettingsNetworkProfileMode,
    ProxyMode as SettingsProxyMode, SettingsEvent, SettingsStore, SettingsViewState, UpdateChannel,
    UpdateInstallCapability, UpdatePhaseState,
};
use unbound_updater_core::{PackManifestOptions, pack_manifest};
use unbound_updater_ui::{
    AppUpdaterConfig, AppUpdaterRuntime, ArtifactFetcher, BridgeEventOutcome, BridgeHostAction,
    ConnectivityCheckResult, ConnectivityCheckStatus, DetectedSystemProxy, DownloadChunkCallback,
    ExternalUpdaterLaunchPlan, HttpDownloadResponse, InstallCapability, MirrorLatencyBand,
    MirrorProbeResult, ProcessLauncher, SharedNetworkProfile, UpdateBannerSnapshot,
    UpdateSettingsBridge, UpdateStatusBadgeSnapshot, UpdaterBackend, UpdaterError, UpdaterResult,
    UrlMirrorRule,
};

static RT_TEST_SEQ: AtomicU64 = AtomicU64::new(0);

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(label: &str) -> Self {
        let seq = RT_TEST_SEQ.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "unbound-updater-rt-{label}-{}-{seq}",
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
    manifest_fetch_count: Arc<AtomicUsize>,
}

impl ArtifactFetcher for MemoryFetcher {
    fn fetch_bytes(
        &self,
        url: &str,
        cancel_flag: Option<Arc<AtomicBool>>,
        mut on_chunk: Option<DownloadChunkCallback<'_>>,
    ) -> UpdaterResult<HttpDownloadResponse> {
        if url.ends_with(".json") {
            self.manifest_fetch_count.fetch_add(1, Ordering::SeqCst);
        }
        if cancel_flag
            .as_deref()
            .is_some_and(|f| f.load(Ordering::Relaxed))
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
                    .is_some_and(|f| f.load(Ordering::Relaxed))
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
        Ok(Some(5566))
    }
}

struct FakeBackend {
    urls: BTreeMap<String, Vec<u8>>,
    launched: Arc<Mutex<Vec<ExternalUpdaterLaunchPlan>>>,
    pause_gate: Option<Arc<AtomicBool>>,
    entered_download: Option<Arc<AtomicBool>>,
    probe_latencies: BTreeMap<String, Result<u32, String>>,
    rules_doc: Option<String>,
    forced_network_error: Option<String>,
    manifest_fetch_count: Arc<AtomicUsize>,
}

impl FakeBackend {
    fn new(urls: BTreeMap<String, Vec<u8>>) -> Self {
        Self {
            urls,
            launched: Arc::new(Mutex::new(Vec::new())),
            pause_gate: None,
            entered_download: None,
            probe_latencies: BTreeMap::new(),
            rules_doc: None,
            forced_network_error: None,
            manifest_fetch_count: Arc::new(AtomicUsize::new(0)),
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
            manifest_fetch_count: Arc::clone(&self.manifest_fetch_count),
        }))
    }

    fn probe_mirror(
        &self,
        _profile: &SharedNetworkProfile,
        _user_agent: &str,
        rule: &UrlMirrorRule,
    ) -> MirrorProbeResult {
        match self.probe_latencies.get(&rule.id) {
            Some(Ok(ms)) => MirrorProbeResult {
                rule_id: rule.id.clone(),
                probed_url: rule.target.clone(),
                reachable: true,
                latency_ms: Some(u64::from(*ms)),
                status_code: Some(200),
                method_used: "HEAD",
                band: MirrorLatencyBand::from_latency(Some(u64::from(*ms))),
                error: None,
            },
            Some(Err(err)) => MirrorProbeResult {
                rule_id: rule.id.clone(),
                probed_url: rule.target.clone(),
                reachable: false,
                latency_ms: None,
                status_code: None,
                method_used: "HEAD",
                band: MirrorLatencyBand::SlowOrFailed,
                error: Some(err.clone()),
            },
            None => MirrorProbeResult {
                rule_id: rule.id.clone(),
                probed_url: rule.target.clone(),
                reachable: true,
                latency_ms: Some(42),
                status_code: Some(200),
                method_used: "HEAD",
                band: MirrorLatencyBand::Fast,
                error: None,
            },
        }
    }

    fn test_connectivity(
        &self,
        _profile: &SharedNetworkProfile,
        _user_agent: &str,
        _probe_url: &str,
    ) -> Result<String, String> {
        Ok(String::from("Reachable via direct (HTTP 200, 18 ms)"))
    }

    fn detect_system_proxy(&self) -> DetectedSystemProxy {
        DetectedSystemProxy {
            http_proxy: Some(String::from("http://127.0.0.1:7890")),
            https_proxy: Some(String::from("http://127.0.0.1:7890")),
            all_proxy: None,
            no_proxy: None,
            auto_config_url: None,
        }
    }

    fn fetch_rules_document(
        &self,
        _profile: &SharedNetworkProfile,
        _user_agent: &str,
        _url: &str,
    ) -> UpdaterResult<String> {
        self.rules_doc
            .clone()
            .ok_or_else(|| UpdaterError::network("no rules doc configured", None))
    }

    fn process_launcher(&self) -> Arc<dyn ProcessLauncher> {
        Arc::new(RecordingLauncher {
            launched: Arc::clone(&self.launched),
        })
    }
}

/// 构造一套真实的 v1 -> v2 增量发布资产并装入内存 URL 映射表。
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

#[test]
fn startup_auto_check_fires_once_projects_available_and_banner_badge() {
    let tmp = TempDir::new("auto-check");
    let (app_dir, updates_dir, relaunch_exe, manifest_url, urls) =
        build_v1_to_v2_fixture(tmp.path());
    let wakes = Arc::new(AtomicUsize::new(0));
    let wakes_clone = Arc::clone(&wakes);

    let mut config =
        AppUpdaterConfig::new("unbound-ui/unbound-ui", "demo-app", "1.0.0", "demo-updater")
            .with_paths(app_dir, updates_dir, relaunch_exe)
            .with_install_capability(InstallCapability::WritableUserOrPortable)
            .with_wake(Arc::new(move || {
                wakes_clone.fetch_add(1, Ordering::Relaxed);
            }));
    config.target_platform = Some(String::from("linux-x64"));
    config.manifest_url_override = Some(manifest_url);
    config.app_network_profile_path = Some(tmp.path().join("app-net.toml"));

    let backend = Arc::new(FakeBackend::new(urls));
    let runtime = Arc::new(AppUpdaterRuntime::with_backend(config, backend).unwrap());
    let bridge = UpdateSettingsBridge::new(Arc::clone(&runtime));

    assert!(bridge.maybe_trigger_startup_auto_check());
    // 第二次调用应保持幂等不重复触发
    assert!(!bridge.maybe_trigger_startup_auto_check());
    assert!(runtime.wait_for_idle(Duration::from_secs(5)));
    assert!(wakes.load(Ordering::Relaxed) >= 1);

    let mut view_state = SettingsViewState::default();
    bridge.sync(&mut view_state);
    assert!(matches!(
        view_state.updates_runtime.phase,
        UpdatePhaseState::Available { ref target_version, .. } if target_version == "2.0.0"
    ));
    assert!(matches!(
        bridge.banner_snapshot(),
        UpdateBannerSnapshot::Available {
            ref target_version,
            managed_readonly: false,
            ..
        } if target_version == "2.0.0"
    ));
    assert_eq!(
        bridge.badge_snapshot(),
        UpdateStatusBadgeSnapshot::AvailableDot {
            target_version: String::from("2.0.0")
        }
    );
}

#[test]
fn full_download_stage_commit_restart_and_exit_handoff_lifecycle() {
    let tmp = TempDir::new("full-lifecycle");
    let (app_dir, updates_dir, relaunch_exe, manifest_url, urls) =
        build_v1_to_v2_fixture(tmp.path());

    let mut config =
        AppUpdaterConfig::new("unbound-ui/unbound-ui", "demo-app", "1.0.0", "demo-updater")
            .with_paths(app_dir, updates_dir, relaunch_exe)
            .with_install_capability(InstallCapability::WritableUserOrPortable);
    config.target_platform = Some(String::from("linux-x64"));
    config.manifest_url_override = Some(manifest_url);
    config.app_network_profile_path = Some(tmp.path().join("app-net.toml"));

    let backend = Arc::new(FakeBackend::new(urls));
    let runtime =
        Arc::new(AppUpdaterRuntime::with_backend(config, Arc::clone(&backend) as _).unwrap());
    let bridge = UpdateSettingsBridge::new(Arc::clone(&runtime));
    let mut store = SettingsStore::new();
    let mut view_state = SettingsViewState::default();

    assert_eq!(
        bridge.handle_event(
            &SettingsEvent::UpdateDownloadRequested,
            &mut store,
            &mut view_state
        ),
        BridgeEventOutcome::Handled
    );
    assert!(runtime.wait_for_idle(Duration::from_secs(5)));
    bridge.sync(&mut view_state);

    assert_eq!(
        view_state.updates_runtime.phase,
        UpdatePhaseState::ReadyToRestart {
            target_version: String::from("2.0.0"),
            requires_elevation: false,
        }
    );
    assert_eq!(
        bridge.banner_snapshot(),
        UpdateBannerSnapshot::ReadyToRestart {
            target_version: String::from("2.0.0"),
            requires_elevation: false,
        }
    );
    assert_eq!(
        bridge.badge_snapshot(),
        UpdateStatusBadgeSnapshot::ReadyToRestart {
            requires_elevation: false
        }
    );
    // 暂存完成时绝不提前拉起外部更新器
    assert!(backend.launched_plans().is_empty());

    // 关闭 apply_on_exit 时退出钩子不拉起更新器
    assert_eq!(
        bridge.handle_event(
            &SettingsEvent::UpdateSettingsChanged {
                channel: UpdateChannel::Stable,
                auto_check: true,
                auto_download: false,
                apply_on_exit: false,
            },
            &mut store,
            &mut view_state
        ),
        BridgeEventOutcome::Handled
    );
    assert!(bridge.on_exit().unwrap().is_none());
    assert!(backend.launched_plans().is_empty());

    // 显式点击“立即重启”应拉起外部更新器并请求宿主退出
    let outcome = bridge.handle_event(
        &SettingsEvent::UpdateRestartNowRequested,
        &mut store,
        &mut view_state,
    );
    assert!(matches!(
        outcome,
        BridgeEventOutcome::HostAction(BridgeHostAction::RequestAppExitAfterHandoff(_))
    ));
    assert_eq!(backend.launched_plans().len(), 1);
}

#[test]
fn pause_and_resume_preserves_partial_download_and_completes() {
    let tmp = TempDir::new("pause-resume");
    let (app_dir, updates_dir, relaunch_exe, manifest_url, urls) =
        build_v1_to_v2_fixture(tmp.path());

    let pause_gate = Arc::new(AtomicBool::new(true));
    let entered = Arc::new(AtomicBool::new(false));
    let mut backend = FakeBackend::new(urls);
    backend.pause_gate = Some(Arc::clone(&pause_gate));
    backend.entered_download = Some(Arc::clone(&entered));
    let backend = Arc::new(backend);

    let mut config =
        AppUpdaterConfig::new("unbound-ui/unbound-ui", "demo-app", "1.0.0", "demo-updater")
            .with_paths(app_dir, updates_dir, relaunch_exe)
            .with_install_capability(InstallCapability::WritableUserOrPortable);
    config.target_platform = Some(String::from("linux-x64"));
    config.manifest_url_override = Some(manifest_url);
    config.app_network_profile_path = Some(tmp.path().join("app-net.toml"));

    let runtime = Arc::new(AppUpdaterRuntime::with_backend(config, backend).unwrap());
    let bridge = UpdateSettingsBridge::new(Arc::clone(&runtime));
    let mut store = SettingsStore::new();
    let mut view_state = SettingsViewState::default();

    bridge.handle_event(
        &SettingsEvent::UpdateDownloadRequested,
        &mut store,
        &mut view_state,
    );
    let mut waited = 0;
    while !entered.load(Ordering::Acquire) && waited < 400 {
        thread::sleep(Duration::from_millis(5));
        waited += 1;
    }
    assert!(
        entered.load(Ordering::Acquire),
        "worker should enter download"
    );

    bridge.handle_event(
        &SettingsEvent::UpdatePauseRequested,
        &mut store,
        &mut view_state,
    );
    pause_gate.store(false, Ordering::Release);
    assert!(runtime.wait_for_idle(Duration::from_secs(5)));
    bridge.sync(&mut view_state);

    assert!(matches!(
        view_state.updates_runtime.phase,
        UpdatePhaseState::Paused { .. }
    ));
    assert!(matches!(
        bridge.banner_snapshot(),
        UpdateBannerSnapshot::Downloading { paused: true, .. }
    ));
    assert!(matches!(
        bridge.badge_snapshot(),
        UpdateStatusBadgeSnapshot::Progress { paused: true, .. }
    ));

    // 恢复下载应完成并进入 ReadyToRestart
    bridge.handle_event(
        &SettingsEvent::UpdateResumeRequested,
        &mut store,
        &mut view_state,
    );
    assert!(runtime.wait_for_idle(Duration::from_secs(5)));
    bridge.sync(&mut view_state);
    assert!(matches!(
        view_state.updates_runtime.phase,
        UpdatePhaseState::ReadyToRestart { .. }
    ));
}

#[test]
fn install_capability_three_boundaries_uac_and_managed_readonly() {
    let tmp = TempDir::new("capabilities");
    let (app_dir, updates_dir, relaunch_exe, manifest_url, urls) =
        build_v1_to_v2_fixture(tmp.path());

    // 1. RequiresElevationUac：允许增量暂存，且 ReadyToRestart 标记 requires_elevation = true
    let mut uac_cfg =
        AppUpdaterConfig::new("unbound-ui/unbound-ui", "demo-app", "1.0.0", "demo-updater")
            .with_paths(app_dir.clone(), updates_dir.clone(), relaunch_exe.clone())
            .with_install_capability(InstallCapability::RequiresElevationUac);
    uac_cfg.target_platform = Some(String::from("linux-x64"));
    uac_cfg.manifest_url_override = Some(manifest_url.clone());
    uac_cfg.app_network_profile_path = Some(tmp.path().join("uac-net.toml"));

    let uac_rt = Arc::new(
        AppUpdaterRuntime::with_backend(uac_cfg, Arc::new(FakeBackend::new(urls.clone()))).unwrap(),
    );
    let uac_bridge = UpdateSettingsBridge::new(Arc::clone(&uac_rt));
    let mut uac_store = SettingsStore::new();
    let mut uac_view = SettingsViewState::default();
    uac_bridge.handle_event(
        &SettingsEvent::UpdateDownloadRequested,
        &mut uac_store,
        &mut uac_view,
    );
    assert!(uac_rt.wait_for_idle(Duration::from_secs(5)));
    uac_bridge.sync(&mut uac_view);

    assert_eq!(
        uac_view.updates_runtime.install_capability,
        UpdateInstallCapability::RequiresElevationUac
    );
    assert_eq!(
        uac_view.updates_runtime.phase,
        UpdatePhaseState::ReadyToRestart {
            target_version: String::from("2.0.0"),
            requires_elevation: true,
        }
    );
    assert_eq!(
        uac_bridge.banner_snapshot(),
        UpdateBannerSnapshot::ReadyToRestart {
            target_version: String::from("2.0.0"),
            requires_elevation: true,
        }
    );

    // 2. ManagedReadOnly：允许检查更新并展示手动下载链接，严格阻断原地下载与交接
    let mut ro_cfg =
        AppUpdaterConfig::new("unbound-ui/unbound-ui", "demo-app", "1.0.0", "demo-updater")
            .with_paths(app_dir, tmp.path().join("updates-ro"), relaunch_exe)
            .with_install_capability(InstallCapability::ManagedReadOnly);
    ro_cfg.target_platform = Some(String::from("linux-x64"));
    ro_cfg.manifest_url_override = Some(manifest_url);
    ro_cfg.app_network_profile_path = Some(tmp.path().join("ro-net.toml"));

    let ro_rt = Arc::new(
        AppUpdaterRuntime::with_backend(ro_cfg, Arc::new(FakeBackend::new(urls))).unwrap(),
    );
    let ro_bridge = UpdateSettingsBridge::new(Arc::clone(&ro_rt));
    let mut ro_store = SettingsStore::new();
    let mut ro_view = SettingsViewState::default();

    ro_bridge.handle_event(
        &SettingsEvent::UpdateCheckRequested,
        &mut ro_store,
        &mut ro_view,
    );
    assert!(ro_rt.wait_for_idle(Duration::from_secs(5)));
    ro_bridge.sync(&mut ro_view);

    assert_eq!(
        ro_view.updates_runtime.install_capability,
        UpdateInstallCapability::ManagedReadOnly
    );
    assert!(matches!(
        ro_view.updates_runtime.phase,
        UpdatePhaseState::ExternallyManaged { .. }
    ));
    assert!(ro_view.updates_runtime.download_links.has_any());
    assert!(ro_view.updates_runtime.download_links.direct_url.is_some());
    assert!(
        ro_view
            .updates_runtime
            .download_links
            .release_page_url
            .is_some()
    );
    assert!(!ro_rt.download_update());
    assert!(ro_rt.commit_and_restart().is_err());
    assert!(ro_rt.on_exit().unwrap().is_none());
}

#[test]
fn network_settings_events_save_hot_reload_discard_probe_connectivity_and_restore() {
    let tmp = TempDir::new("network-events");
    let app_dir = tmp.path().join("app");
    let updates_dir = tmp.path().join("updates");
    fs::create_dir_all(&app_dir).unwrap();
    fs::create_dir_all(&updates_dir).unwrap();

    let mut config =
        AppUpdaterConfig::new("unbound-ui/unbound-ui", "demo-app", "1.0.0", "demo-updater")
            .with_paths(app_dir.clone(), updates_dir, app_dir.join("demo-app"))
            .with_install_capability(InstallCapability::WritableUserOrPortable);
    config.network_namespace = Some(format!("test-ns-{}", std::process::id()));
    config.app_network_profile_path = Some(tmp.path().join("app-override.toml"));

    let mut backend = FakeBackend::new(BTreeMap::new());
    backend
        .probe_latencies
        .insert(String::from("custom-mirror"), Ok(35));
    let runtime = Arc::new(AppUpdaterRuntime::with_backend(config, Arc::new(backend)).unwrap());
    let bridge = UpdateSettingsBridge::new(Arc::clone(&runtime));
    let mut store = SettingsStore::new();
    let mut view_state = SettingsViewState::default();
    bridge.sync(&mut view_state);

    // 切至应用独立覆盖档案，避免污染系统默认共享路径
    bridge.handle_event(
        &SettingsEvent::NetworkProfileModeChanged(SettingsNetworkProfileMode::Independent),
        &mut store,
        &mut view_state,
    );

    // 修改草稿 -> 保存 -> 热重载生效
    let mut draft = view_state.network_draft.clone();
    draft.proxy.mode = SettingsProxyMode::Manual;
    draft.proxy.host = String::from("127.0.0.1");
    draft.proxy.port = 8088;
    draft.mirror_rules.push(MirrorRuleView {
        id: String::from("custom-mirror"),
        name: String::from("Custom Mirror"),
        enabled: true,
        source_hosts: vec![String::from("github.com")],
        target: String::from("https://mirror.example.org"),
        priority: 10,
        ..MirrorRuleView::default()
    });
    bridge.handle_event(
        &SettingsEvent::NetworkSettingsDraftChanged(draft),
        &mut store,
        &mut view_state,
    );
    assert!(view_state.network_draft.is_dirty);

    bridge.handle_event(
        &SettingsEvent::NetworkSaveRequested,
        &mut store,
        &mut view_state,
    );
    assert!(!view_state.network_draft.is_dirty);
    let active = runtime.active_profile();
    assert_eq!(active.proxy.manual.port, 8088);
    assert!(active.mirror_rules.iter().any(|r| r.id == "custom-mirror"));

    // 探测系统代理 + 连通性自检 + 单条/全部镜像测速
    bridge.handle_event(
        &SettingsEvent::NetworkDetectSystemProxyRequested,
        &mut store,
        &mut view_state,
    );
    bridge.handle_event(
        &SettingsEvent::NetworkTestConnectivityRequested,
        &mut store,
        &mut view_state,
    );
    bridge.handle_event(
        &SettingsEvent::NetworkProbeSingleMirrorRequested(String::from("custom-mirror")),
        &mut store,
        &mut view_state,
    );
    assert!(runtime.wait_for_idle(Duration::from_secs(5)));
    bridge.sync(&mut view_state);

    assert!(
        view_state
            .network_draft
            .proxy
            .detected_system_proxy
            .as_deref()
            .unwrap()
            .contains("127.0.0.1:7890")
    );
    assert!(
        view_state
            .network_draft
            .connectivity_status
            .as_deref()
            .unwrap()
            .contains("Reachable")
    );
    let custom_rule = view_state
        .network_draft
        .mirror_rules
        .iter()
        .find(|r| r.id == "custom-mirror")
        .expect("custom-mirror rule present");
    assert_eq!(
        custom_rule.probe_status,
        MirrorProbeStatus::Reachable { latency_ms: 35 }
    );

    // 导出脱敏 TOML
    let export = bridge.handle_event(
        &SettingsEvent::NetworkExportProfileRequested,
        &mut store,
        &mut view_state,
    );
    assert!(matches!(
        export,
        BridgeEventOutcome::HostAction(BridgeHostAction::ExportNetworkProfileFile { .. })
    ));

    // 恢复内置公开 HTTPS GitHub 镜像预设
    bridge.handle_event(
        &SettingsEvent::NetworkRestoreBuiltinMirrorsRequested,
        &mut store,
        &mut view_state,
    );
    assert!(view_state.network_draft.mirror_rules.len() >= 2);

    // 放弃草稿应回退至已持久化状态
    let mut dirty = view_state.network_draft.clone();
    dirty.proxy.port = 9999;
    bridge.handle_event(
        &SettingsEvent::NetworkSettingsDraftChanged(dirty),
        &mut store,
        &mut view_state,
    );
    assert!(view_state.network_draft.is_dirty);
    bridge.handle_event(
        &SettingsEvent::NetworkDiscardDraftRequested,
        &mut store,
        &mut view_state,
    );
    assert!(!view_state.network_draft.is_dirty);
    assert_eq!(view_state.network_draft.proxy.port, 8088);
}

#[test]
fn host_boundary_events_and_unrelated_events_dispatch_correctly() {
    let tmp = TempDir::new("host-boundary");
    let app_dir = tmp.path().join("app");
    fs::create_dir_all(&app_dir).unwrap();

    let mut config =
        AppUpdaterConfig::new("unbound-ui/unbound-ui", "demo-app", "1.0.0", "demo-updater")
            .with_paths(
                app_dir.clone(),
                tmp.path().join("updates"),
                app_dir.join("demo-app"),
            )
            .with_install_capability(InstallCapability::WritableUserOrPortable);
    config.app_network_profile_path = Some(tmp.path().join("app.toml"));

    let runtime = Arc::new(
        AppUpdaterRuntime::with_backend(config, Arc::new(FakeBackend::new(BTreeMap::new())))
            .unwrap(),
    );
    let bridge = UpdateSettingsBridge::new(runtime);
    let mut store = SettingsStore::new();
    let mut view_state = SettingsViewState::default();

    assert_eq!(
        bridge.handle_event(
            &SettingsEvent::UpdateCopyDownloadLinkRequested(String::from("https://example.org/a")),
            &mut store,
            &mut view_state
        ),
        BridgeEventOutcome::HostAction(BridgeHostAction::CopyToClipboard(String::from(
            "https://example.org/a"
        )))
    );
    assert_eq!(
        bridge.handle_event(
            &SettingsEvent::UpdateOpenDownloadLinkRequested(String::from("https://example.org/b")),
            &mut store,
            &mut view_state
        ),
        BridgeEventOutcome::HostAction(BridgeHostAction::OpenExternalUrl(String::from(
            "https://example.org/b"
        )))
    );
    assert_eq!(
        bridge.handle_event(
            &SettingsEvent::UpdateBrowseLocalPackageRequested,
            &mut store,
            &mut view_state
        ),
        BridgeEventOutcome::HostAction(BridgeHostAction::BrowseLocalPackageFile)
    );
    assert_eq!(
        bridge.handle_event(
            &SettingsEvent::NetworkImportProfileRequested,
            &mut store,
            &mut view_state
        ),
        BridgeEventOutcome::HostAction(BridgeHostAction::ImportNetworkProfileFile)
    );
    assert_eq!(
        bridge.handle_event(
            &SettingsEvent::UiScaleChanged(1.25),
            &mut store,
            &mut view_state
        ),
        BridgeEventOutcome::Ignored
    );
}

#[test]
fn startup_auto_check_failure_suppresses_global_banner_and_badge_while_preserving_diagnostics() {
    let tmp = TempDir::new("silent-auto-check-fail");
    let app_dir = tmp.path().join("app");
    let updates_dir = tmp.path().join("updates");
    fs::create_dir_all(&app_dir).unwrap();
    fs::create_dir_all(&updates_dir).unwrap();

    let mut config =
        AppUpdaterConfig::new("unbound-ui/unbound-ui", "demo-app", "1.0.0", "demo-updater")
            .with_paths(app_dir.clone(), updates_dir, app_dir.join("demo-app"))
            .with_install_capability(InstallCapability::WritableUserOrPortable);
    config.target_platform = Some(String::from("linux-x64"));
    config.app_network_profile_path = Some(tmp.path().join("app-net.toml"));

    // 模拟真实上游网络故障（HTTP 503）：检查更新应进入 Failed（区别于 404 资产未就绪的静默 UpToDate）
    let backend = Arc::new(FakeBackend::with_network_error(
        "upstream 503 service unavailable",
    ));
    let runtime = Arc::new(AppUpdaterRuntime::with_backend(config, backend).unwrap());
    let bridge = UpdateSettingsBridge::new(Arc::clone(&runtime));
    let mut store = SettingsStore::new();
    let mut view_state = SettingsViewState::default();

    // 1. 启动后台自动检查失败：保留设置页 Failed 诊断详情，但静默抑制全局横幅与错误徽标
    assert!(bridge.maybe_trigger_startup_auto_check());
    assert!(runtime.wait_for_idle(Duration::from_secs(5)));
    bridge.sync(&mut view_state);

    assert!(matches!(
        view_state.updates_runtime.phase,
        UpdatePhaseState::Failed {
            ref summary,
            diagnostic_detail: Some(_),
            is_network_related: true,
            ..
        } if !summary.is_empty()
    ));
    assert_eq!(bridge.banner_snapshot(), UpdateBannerSnapshot::Hidden);
    assert_eq!(bridge.badge_snapshot(), UpdateStatusBadgeSnapshot::None);

    // 2. 用户主动点击「检查更新」失败：恢复展示顶部全局横幅并点亮 Error 徽标
    assert_eq!(
        bridge.handle_event(
            &SettingsEvent::UpdateCheckRequested,
            &mut store,
            &mut view_state
        ),
        BridgeEventOutcome::Handled
    );
    assert!(runtime.wait_for_idle(Duration::from_secs(5)));
    bridge.sync(&mut view_state);

    assert!(matches!(
        bridge.banner_snapshot(),
        UpdateBannerSnapshot::Failed {
            is_network_related: true,
            ..
        }
    ));
    assert_eq!(bridge.badge_snapshot(), UpdateStatusBadgeSnapshot::Error);

    // 3. 用户主动下载更新失败：照常展示失败横幅与 Error 徽标
    assert_eq!(
        bridge.handle_event(
            &SettingsEvent::UpdateDownloadRequested,
            &mut store,
            &mut view_state
        ),
        BridgeEventOutcome::Handled
    );
    assert!(runtime.wait_for_idle(Duration::from_secs(5)));
    bridge.sync(&mut view_state);
    assert!(matches!(
        bridge.banner_snapshot(),
        UpdateBannerSnapshot::Failed { .. }
    ));
    assert_eq!(bridge.badge_snapshot(), UpdateStatusBadgeSnapshot::Error);

    // 4. 用户主动暂存本地安装包失败：照常展示失败横幅与 Error 徽标
    assert_eq!(
        bridge.handle_event(
            &SettingsEvent::UpdateInstallLocalPackageRequested {
                path: String::new(),
                expected_sha256: None,
            },
            &mut store,
            &mut view_state
        ),
        BridgeEventOutcome::Handled
    );
    assert!(matches!(
        bridge.banner_snapshot(),
        UpdateBannerSnapshot::Failed { .. }
    ));
    assert_eq!(bridge.badge_snapshot(), UpdateStatusBadgeSnapshot::Error);

    // 5. 用户主动重启应用更新（尚无暂存事务）失败：照常展示失败横幅与 Error 徽标
    assert_eq!(
        bridge.handle_event(
            &SettingsEvent::UpdateRestartNowRequested,
            &mut store,
            &mut view_state
        ),
        BridgeEventOutcome::Handled
    );
    assert!(matches!(
        bridge.banner_snapshot(),
        UpdateBannerSnapshot::Failed { .. }
    ));
    assert_eq!(bridge.badge_snapshot(), UpdateStatusBadgeSnapshot::Error);
}

type RecordedProbeOrigins = Arc<Mutex<Vec<(String, Option<String>)>>>;

struct RecordingProbeBackend {
    inner: FakeBackend,
    recorded_origins: RecordedProbeOrigins,
}

impl UpdaterBackend for RecordingProbeBackend {
    fn build_fetcher(
        &self,
        profile: &SharedNetworkProfile,
        user_agent: &str,
    ) -> UpdaterResult<Arc<dyn ArtifactFetcher>> {
        self.inner.build_fetcher(profile, user_agent)
    }

    fn probe_mirror(
        &self,
        profile: &SharedNetworkProfile,
        user_agent: &str,
        rule: &UrlMirrorRule,
    ) -> MirrorProbeResult {
        self.inner.probe_mirror(profile, user_agent, rule)
    }

    fn probe_mirror_with_origin(
        &self,
        profile: &SharedNetworkProfile,
        user_agent: &str,
        rule: &UrlMirrorRule,
        probe_origin_url: Option<&str>,
    ) -> MirrorProbeResult {
        self.recorded_origins
            .lock()
            .unwrap()
            .push((rule.id.clone(), probe_origin_url.map(str::to_owned)));
        self.inner.probe_mirror(profile, user_agent, rule)
    }

    fn test_connectivity(
        &self,
        profile: &SharedNetworkProfile,
        user_agent: &str,
        probe_url: &str,
    ) -> Result<String, String> {
        self.inner.test_connectivity(profile, user_agent, probe_url)
    }

    fn detect_system_proxy(&self) -> DetectedSystemProxy {
        self.inner.detect_system_proxy()
    }

    fn fetch_rules_document(
        &self,
        profile: &SharedNetworkProfile,
        user_agent: &str,
        url: &str,
    ) -> UpdaterResult<String> {
        self.inner.fetch_rules_document(profile, user_agent, url)
    }

    fn process_launcher(&self) -> Arc<dyn ProcessLauncher> {
        self.inner.process_launcher()
    }
}

#[test]
fn mirror_probe_routes_manifest_url_only_when_valid_and_matching_rule() {
    let tmp = TempDir::new("probe-origin-routing");
    let app_dir = tmp.path().join("app");
    let updates_dir = tmp.path().join("updates");
    fs::create_dir_all(&app_dir).unwrap();
    fs::create_dir_all(&updates_dir).unwrap();

    let expected_manifest_url = String::from(
        "https://github.com/unbound-ui/unbound-ui/releases/update-manifest-linux-x64.json",
    );

    let mut config =
        AppUpdaterConfig::new("unbound-ui/unbound-ui", "demo-app", "1.0.0", "demo-updater")
            .with_paths(
                app_dir.clone(),
                updates_dir.clone(),
                app_dir.join("demo-app"),
            )
            .with_install_capability(InstallCapability::WritableUserOrPortable);
    config.target_platform = Some(String::from("linux-x64"));
    config.app_network_profile_path = Some(tmp.path().join("app-override.toml"));

    let recorded = Arc::new(Mutex::new(Vec::new()));
    let backend = Arc::new(RecordingProbeBackend {
        inner: FakeBackend::new(BTreeMap::new()),
        recorded_origins: Arc::clone(&recorded),
    });
    let runtime = Arc::new(AppUpdaterRuntime::with_backend(config, backend).unwrap());
    let bridge = UpdateSettingsBridge::new(Arc::clone(&runtime));
    let mut store = SettingsStore::new();
    let mut view_state = SettingsViewState::default();
    bridge.sync(&mut view_state);

    bridge.handle_event(
        &SettingsEvent::NetworkProfileModeChanged(SettingsNetworkProfileMode::Independent),
        &mut store,
        &mut view_state,
    );

    let mut draft = view_state.network_draft.clone();
    draft.mirror_rules = vec![
        MirrorRuleView {
            id: String::from("gh-match"),
            name: String::from("GitHub Match"),
            enabled: true,
            source_hosts: vec![String::from("github.com")],
            target: String::from("https://gh-proxy.com/"),
            priority: 10,
            ..MirrorRuleView::default()
        },
        MirrorRuleView {
            id: String::from("other-host"),
            name: String::from("Other Host"),
            enabled: true,
            source_hosts: vec![String::from("cdn.example.org")],
            target: String::from("https://mirror.example.org/"),
            priority: 20,
            ..MirrorRuleView::default()
        },
    ];
    bridge.handle_event(
        &SettingsEvent::NetworkSettingsDraftChanged(draft),
        &mut store,
        &mut view_state,
    );
    bridge.handle_event(
        &SettingsEvent::NetworkSaveRequested,
        &mut store,
        &mut view_state,
    );

    // 1. 批量测速：命中规则传真实 manifest_url，未命中规则传 None
    bridge.handle_event(
        &SettingsEvent::NetworkProbeMirrorsRequested,
        &mut store,
        &mut view_state,
    );
    assert!(runtime.wait_for_idle(Duration::from_secs(5)));

    {
        let calls = recorded.lock().unwrap();
        assert_eq!(
            *calls,
            vec![
                (
                    String::from("gh-match"),
                    Some(expected_manifest_url.clone())
                ),
                (String::from("other-host"), None),
            ]
        );
    }

    // 2. 单条测速：同样严格遵循 manifest_url 匹配路由
    recorded.lock().unwrap().clear();
    bridge.handle_event(
        &SettingsEvent::NetworkProbeSingleMirrorRequested(String::from("gh-match")),
        &mut store,
        &mut view_state,
    );
    assert!(runtime.wait_for_idle(Duration::from_secs(5)));
    bridge.handle_event(
        &SettingsEvent::NetworkProbeSingleMirrorRequested(String::from("other-host")),
        &mut store,
        &mut view_state,
    );
    assert!(runtime.wait_for_idle(Duration::from_secs(5)));
    {
        let calls = recorded.lock().unwrap();
        assert_eq!(
            *calls,
            vec![
                (String::from("gh-match"), Some(expected_manifest_url)),
                (String::from("other-host"), None),
            ]
        );
    }

    // 3. 无效 manifest_url 时回退 None
    let mut bad_cfg =
        AppUpdaterConfig::new("unbound-ui/unbound-ui", "demo-app", "1.0.0", "demo-updater")
            .with_paths(app_dir.clone(), updates_dir, app_dir.join("demo-app"))
            .with_install_capability(InstallCapability::WritableUserOrPortable);
    bad_cfg.target_platform = Some(String::from("linux-x64"));
    bad_cfg.manifest_url_override = Some(String::from("://invalid-manifest-url"));
    bad_cfg.app_network_profile_path = Some(tmp.path().join("app-override.toml"));

    let bad_recorded = Arc::new(Mutex::new(Vec::new()));
    let bad_backend = Arc::new(RecordingProbeBackend {
        inner: FakeBackend::new(BTreeMap::new()),
        recorded_origins: Arc::clone(&bad_recorded),
    });
    let bad_rt = Arc::new(AppUpdaterRuntime::with_backend(bad_cfg, bad_backend).unwrap());
    let bad_bridge = UpdateSettingsBridge::new(Arc::clone(&bad_rt));
    let mut bad_store = SettingsStore::new();
    let mut bad_view = SettingsViewState::default();
    bad_bridge.handle_event(
        &SettingsEvent::NetworkProfileModeChanged(SettingsNetworkProfileMode::Independent),
        &mut bad_store,
        &mut bad_view,
    );
    bad_bridge.handle_event(
        &SettingsEvent::NetworkProbeSingleMirrorRequested(String::from("gh-match")),
        &mut bad_store,
        &mut bad_view,
    );
    assert!(bad_rt.wait_for_idle(Duration::from_secs(5)));
    assert_eq!(
        *bad_recorded.lock().unwrap(),
        vec![(String::from("gh-match"), None)]
    );
}

#[test]
fn default_updater_backend_forwards_probe_origin_url_to_http_client() {
    use std::io::{Read, Write};
    use std::net::TcpListener;

    let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback");
    let addr = listener.local_addr().unwrap();
    let seen_path = Arc::new(Mutex::new(String::new()));
    let seen_path_clone = Arc::clone(&seen_path);

    let handle = thread::spawn(move || {
        let (mut stream, _) = listener.accept().expect("accept");
        let mut buf = [0u8; 2048];
        let n = stream.read(&mut buf).unwrap_or(0);
        let req = String::from_utf8_lossy(&buf[..n]);
        if let Some(first_line) = req.lines().next() {
            *seen_path_clone.lock().unwrap() = first_line.to_string();
        }
        let resp = b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
        let _ = stream.write_all(resp);
    });

    let mut profile = SharedNetworkProfile::default();
    profile.proxy.mode = unbound_updater_ui::ProxyMode::Direct;
    let rule = UrlMirrorRule {
        id: String::from("default-backend-probe"),
        name: String::from("Default Backend Probe"),
        enabled: true,
        mode: unbound_updater_ui::MirrorRuleMode::HostReplace,
        match_patterns: vec![String::from("origin.invalid")],
        target: format!("http://{addr}"),
        priority: 10,
        bypass_proxy: true,
        fallback_to_origin: true,
        last_latency_ms: None,
        builtin: false,
    };

    let backend = unbound_updater_ui::DefaultUpdaterBackend;
    let res = backend.probe_mirror_with_origin(
        &profile,
        "unbound-updater-test/0.1",
        &rule,
        Some("http://origin.invalid/releases/update-manifest-linux-x64.json"),
    );
    handle.join().unwrap();

    assert!(res.reachable, "probe should succeed: {res:?}");
    assert_eq!(res.status_code, Some(200));
    assert!(
        seen_path
            .lock()
            .unwrap()
            .contains("/releases/update-manifest-linux-x64.json"),
        "expected forwarded manifest path, got: {}",
        seen_path.lock().unwrap()
    );
}

#[test]
fn bridge_mirror_presets_path_template_edit_validation_preview_and_undo_delete() {
    use unbound_updater_ui::network::{MirrorRuleMode, MirrorRuleValidationCode};
    use unbound_updater_ui::runtime::MirrorRulePatch;

    let tmp = TempDir::new("mirror-presets-bridge");
    let app_dir = tmp.path().join("app");
    let updates_dir = tmp.path().join("updates");
    fs::create_dir_all(&app_dir).unwrap();
    fs::create_dir_all(&updates_dir).unwrap();

    let mut config =
        AppUpdaterConfig::new("unbound-ui/unbound-ui", "demo-app", "1.0.0", "demo-updater")
            .with_paths(app_dir.clone(), updates_dir, app_dir.join("demo-app"))
            .with_install_capability(InstallCapability::WritableUserOrPortable);
    config.app_network_profile_path = Some(tmp.path().join("app-override.toml"));

    let runtime = Arc::new(
        AppUpdaterRuntime::with_backend(config, Arc::new(FakeBackend::new(BTreeMap::new())))
            .unwrap(),
    );
    let bridge = UpdateSettingsBridge::new(Arc::clone(&runtime));
    let mut store = SettingsStore::new();
    let mut view_state = SettingsViewState::default();
    bridge.sync(&mut view_state);

    // 切到应用覆盖档案避免影响默认共享路径
    bridge.handle_event(
        &SettingsEvent::NetworkProfileModeChanged(SettingsNetworkProfileMode::Independent),
        &mut store,
        &mut view_state,
    );

    // 1. 预设库非空且包含常见多源预设
    let presets = bridge.mirror_source_presets();
    assert!(
        presets
            .iter()
            .any(|p| p.preset_id == "preset-crates-rsproxy")
    );
    assert!(
        presets
            .iter()
            .any(|p| p.preset_id == "preset-huggingface-hf-mirror")
    );
    assert!(presets.iter().any(|p| p.preset_id == "preset-pypi-tuna"));

    // 2. 一键添加 Crates.io PathTemplate 预设并实时预览
    let added = bridge
        .add_mirror_rule_from_preset("preset-crates-rsproxy", &mut view_state)
        .expect("add crates preset");
    assert_eq!(added.mode, MirrorRuleMode::PathTemplate);
    assert!(view_state.network_draft.is_dirty);
    assert_eq!(
        bridge.mirror_rule_mode(&added.id, &view_state),
        Some(MirrorRuleMode::PathTemplate)
    );
    assert_eq!(
        view_state
            .network_draft
            .mirror_rules
            .iter()
            .find(|r| r.id == added.id)
            .map(|r| r.mode),
        Some(unbound_settings::MirrorRewriteMode::PathTemplate)
    );
    let preview = bridge
        .preview_mirror_rule_in_draft(
            &added.id,
            Some("https://crates.io/api/v1/crates/serde/1.0.210/download?sig=1"),
            &view_state,
        )
        .expect("preview crates PathTemplate");
    assert_eq!(
        preview,
        "https://rsproxy.cn/api/v1/crates/serde/1.0.210/download?sig=1"
    );

    // 3. 编辑规则为非法模板时，草稿校验与保存均应明确拦截
    bridge
        .edit_mirror_rule(
            &added.id,
            MirrorRulePatch {
                name: Some(String::from("Edited Crates Template")),
                match_patterns: Some(vec![
                    String::from("crates.io"),
                    String::from("static.crates.io"),
                ]),
                mode: Some(MirrorRuleMode::PathTemplate),
                target: Some(String::from("https://rsproxy.cn/{bad_var}")),
                enabled: Some(true),
                ..MirrorRulePatch::default()
            },
            &mut view_state,
        )
        .expect("edit rule");

    let err = bridge
        .validate_mirror_rule_in_draft(&added.id, &view_state)
        .unwrap_err();
    assert_eq!(
        err.code,
        MirrorRuleValidationCode::UnknownTemplatePlaceholder
    );
    assert_eq!(err.detail.as_deref(), Some("bad_var"));

    let draft_errors = bridge.validate_network_draft(&view_state.network_draft);
    assert_eq!(draft_errors.len(), 1);
    assert_eq!(draft_errors[0].0, added.id);

    // 保存应被拦截且保留 is_dirty = true 与错误提示
    bridge.handle_event(
        &SettingsEvent::NetworkSaveRequested,
        &mut store,
        &mut view_state,
    );
    assert!(view_state.network_draft.is_dirty);
    assert!(
        view_state
            .network_draft
            .connectivity_status
            .as_deref()
            .unwrap_or_default()
            .contains("Failed to save network profile")
    );

    // 4. 修复为合法模板后保存，PathTemplate 模式应无损持久化
    bridge
        .edit_mirror_rule(
            &added.id,
            MirrorRulePatch {
                target: Some(String::from(
                    "https://rsproxy.cn/crates/{host}/{path_trim}?{query}",
                )),
                ..MirrorRulePatch::default()
            },
            &mut view_state,
        )
        .expect("fix template");
    assert!(
        bridge
            .validate_mirror_rule_in_draft(&added.id, &view_state)
            .is_ok()
    );
    let fixed_preview = bridge
        .preview_mirror_rule_in_draft(
            &added.id,
            Some("https://crates.io/api/v1/crates/serde/1.0.210/download"),
            &view_state,
        )
        .expect("fixed preview");
    assert_eq!(
        fixed_preview,
        "https://rsproxy.cn/crates/crates.io/api/v1/crates/serde/1.0.210/download"
    );

    bridge.handle_event(
        &SettingsEvent::NetworkSaveRequested,
        &mut store,
        &mut view_state,
    );
    assert!(!view_state.network_draft.is_dirty);
    let active = runtime.active_profile();
    let saved_rule = active
        .mirror_rules
        .iter()
        .find(|r| r.id == added.id)
        .expect("saved PathTemplate rule");
    assert_eq!(saved_rule.mode, MirrorRuleMode::PathTemplate);
    assert_eq!(saved_rule.name, "Edited Crates Template");

    // 5. 防误删与撤销恢复：删除后恢复原索引且保留 PathTemplate 模式
    let original_idx = view_state
        .network_draft
        .mirror_rules
        .iter()
        .position(|r| r.id == added.id)
        .unwrap();
    let deleted = bridge
        .remove_mirror_rule(&added.id, &mut view_state)
        .expect("remove rule");
    assert_eq!(deleted.original_index, original_idx);
    assert_eq!(deleted.rule.mode, MirrorRuleMode::PathTemplate);
    assert!(
        view_state
            .network_draft
            .mirror_rules
            .iter()
            .all(|r| r.id != added.id)
    );
    assert!(bridge.last_deleted_mirror_rule().is_some());

    let restored = bridge
        .undo_remove_mirror_rule(&mut view_state)
        .expect("undo remove");
    assert_eq!(restored.id, added.id);
    assert_eq!(restored.mode, MirrorRuleMode::PathTemplate);
    assert_eq!(
        view_state.network_draft.mirror_rules[original_idx].id,
        added.id
    );
    assert_eq!(
        view_state.network_draft.mirror_rules[original_idx].mode,
        unbound_settings::MirrorRewriteMode::PathTemplate
    );
    assert_eq!(
        bridge.mirror_rule_mode(&added.id, &view_state),
        Some(MirrorRuleMode::PathTemplate)
    );
    assert!(bridge.last_deleted_mirror_rule().is_none());

    // 6. 直接修改 UI 草稿中的 MirrorRewriteMode（如设置页下拉框切换）并保存，应无损持久化
    view_state.network_draft.mirror_rules[original_idx].mode =
        unbound_settings::MirrorRewriteMode::HostReplace;
    view_state.network_draft.mirror_rules[original_idx].target = String::from("https://rsproxy.cn");
    bridge.handle_event(
        &SettingsEvent::NetworkSaveRequested,
        &mut store,
        &mut view_state,
    );
    assert!(!view_state.network_draft.is_dirty);
    let toggled = runtime
        .active_profile()
        .mirror_rules
        .into_iter()
        .find(|r| r.id == added.id)
        .expect("toggled rule");
    assert_eq!(toggled.mode, MirrorRuleMode::HostReplace);
    assert_eq!(
        view_state
            .network_draft
            .mirror_rules
            .iter()
            .find(|r| r.id == added.id)
            .map(|r| r.mode),
        Some(unbound_settings::MirrorRewriteMode::HostReplace)
    );
}

#[test]
fn channel_switch_discovers_preview_release_and_skips_unready_platform_assets_silently() {
    let tmp = TempDir::new("channel-discovery-and-unready");
    let app_dir = tmp.path().join("app");
    let updates_dir = tmp.path().join("updates");
    let pkg_src_dir = tmp.path().join("pkg-src");
    let pack_out_dir = tmp.path().join("pack-out");
    fs::create_dir_all(&app_dir).unwrap();
    fs::create_dir_all(&updates_dir).unwrap();
    fs::create_dir_all(&pkg_src_dir).unwrap();
    fs::create_dir_all(&pack_out_dir).unwrap();

    let relaunch_exe = app_dir.join("demo-app");
    fs::write(&relaunch_exe, b"demo-v1").unwrap();
    fs::write(app_dir.join("demo-updater"), b"updater-bin").unwrap();
    fs::write(pkg_src_dir.join("demo-app"), b"demo-v2-preview").unwrap();

    let repo = "unbound-ui/unbound-ui";
    let platform = "linux-x64";
    let preview_base = format!("https://github.com/{repo}/releases/download/v2.0.0-rc.1");
    let manifest_name = format!("update-manifest-{platform}.json");
    let out_manifest = pack_out_dir.join(&manifest_name);
    let _ = pack_manifest(&PackManifestOptions {
        root_dir: pkg_src_dir,
        version: String::from("2.0.0-rc.1"),
        channel: String::from("preview"),
        platform: platform.to_owned(),
        asset_base_url: preview_base.clone(),
        published_at: Some(String::from("2026-12-18T00:00:00Z")),
        immutable_components: Vec::new(),
        delta_targets: Vec::new(),
        prev_manifests: Vec::new(),
        prev_dirs: Vec::new(),
        patch_threshold: 0.70,
        compression: String::from("none"),
        out_dir: pack_out_dir.clone(),
        out_manifest,
        full_package: None,
    })
    .unwrap();

    // 构造 GitHub Releases API 响应：
    // - v2.1.0（stable）仅上传了 windows-x64 资产，linux-x64 尚未就绪
    // - v2.0.0-rc.1（prerelease）已上传 linux-x64 清单资产
    let releases_json = format!(
        r#"[
            {{
                "tag_name": "v2.1.0",
                "draft": false,
                "prerelease": false,
                "assets": [
                    {{
                        "name": "update-manifest-windows-x64.json",
                        "browser_download_url": "https://github.com/{repo}/releases/download/v2.1.0/update-manifest-windows-x64.json",
                        "size": 128
                    }}
                ]
            }},
            {{
                "tag_name": "v2.0.0-rc.1",
                "draft": false,
                "prerelease": true,
                "assets": [
                    {{
                        "name": "{manifest_name}",
                        "browser_download_url": "{preview_base}/{manifest_name}",
                        "size": 256
                    }}
                ]
            }}
        ]"#
    );

    let mut urls = BTreeMap::new();
    urls.insert(
        format!("https://api.github.com/repos/{repo}/releases?per_page=20"),
        releases_json.into_bytes(),
    );
    for entry in fs::read_dir(&pack_out_dir).unwrap() {
        let entry = entry.unwrap();
        let path = entry.path();
        if path.is_file() {
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            urls.insert(format!("{preview_base}/{name}"), fs::read(&path).unwrap());
        }
    }

    let mut config = AppUpdaterConfig::new(repo, "demo-app", "1.0.0", "demo-updater")
        .with_paths(app_dir, updates_dir, relaunch_exe)
        .with_install_capability(InstallCapability::WritableUserOrPortable);
    config.target_platform = Some(platform.to_owned());
    config.app_network_profile_path = Some(tmp.path().join("app-net.toml"));

    let backend = Arc::new(FakeBackend::new(urls));
    let runtime = Arc::new(AppUpdaterRuntime::with_backend(config, backend).unwrap());
    let bridge = UpdateSettingsBridge::new(Arc::clone(&runtime));

    // 1. Stable 通道：v2.1.0 的 linux-x64 资产尚未就绪，应静默返回 UpToDate 而非 Failed
    assert!(runtime.check_for_updates());
    assert!(runtime.wait_for_idle(Duration::from_secs(5)));
    let mut view_state = SettingsViewState::default();
    bridge.sync(&mut view_state);
    assert_eq!(
        view_state.updates_runtime.phase,
        UpdatePhaseState::UpToDate,
        "unready platform asset on Stable must silently report UpToDate"
    );

    // 2. 切换至 Preview 通道：应发现资产齐备的 v2.0.0-rc.1
    runtime.update_preferences(UpdateChannel::Preview, true, false, true);
    assert!(runtime.check_for_updates());
    assert!(runtime.wait_for_idle(Duration::from_secs(5)));
    bridge.sync(&mut view_state);
    assert!(matches!(
        view_state.updates_runtime.phase,
        UpdatePhaseState::Available { ref target_version, .. } if target_version == "2.0.0-rc.1"
    ));
}

#[test]
fn manifest_404_silently_reports_up_to_date_without_network_error() {
    let tmp = TempDir::new("manifest-404-up-to-date");
    let app_dir = tmp.path().join("app");
    let updates_dir = tmp.path().join("updates");
    fs::create_dir_all(&app_dir).unwrap();
    fs::create_dir_all(&updates_dir).unwrap();
    let relaunch_exe = app_dir.join("demo-app");
    fs::write(&relaunch_exe, b"demo-v1").unwrap();

    let mut config =
        AppUpdaterConfig::new("unbound-ui/unbound-ui", "demo-app", "1.0.0", "demo-updater")
            .with_paths(app_dir, updates_dir, relaunch_exe)
            .with_install_capability(InstallCapability::WritableUserOrPortable);
    config.target_platform = Some(String::from("linux-x64"));
    config.manifest_url_override = Some(String::from(
        "https://github.com/unbound-ui/unbound-ui/releases/download/v2.0.0/update-manifest-linux-x64.json",
    ));
    config.app_network_profile_path = Some(tmp.path().join("app-net.toml"));

    // 空 URL 映射表会返回 HTTP 404
    let backend = Arc::new(FakeBackend::new(BTreeMap::new()));
    let runtime = Arc::new(AppUpdaterRuntime::with_backend(config, backend).unwrap());
    let bridge = UpdateSettingsBridge::new(Arc::clone(&runtime));

    assert!(runtime.check_for_updates());
    assert!(runtime.wait_for_idle(Duration::from_secs(5)));
    let mut view_state = SettingsViewState::default();
    bridge.sync(&mut view_state);
    assert_eq!(
        view_state.updates_runtime.phase,
        UpdatePhaseState::UpToDate,
        "HTTP 404 on manifest must silently report UpToDate"
    );
}

struct LayeredConnectivityBackend {
    result: ConnectivityCheckResult,
}

impl UpdaterBackend for LayeredConnectivityBackend {
    fn build_fetcher(
        &self,
        _profile: &SharedNetworkProfile,
        _user_agent: &str,
    ) -> UpdaterResult<Arc<dyn ArtifactFetcher>> {
        Err(UpdaterError::network("unused in connectivity test", None))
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
            reachable: false,
            latency_ms: None,
            status_code: None,
            method_used: "NONE",
            band: MirrorLatencyBand::SlowOrFailed,
            error: None,
        }
    }

    fn test_connectivity(
        &self,
        _profile: &SharedNetworkProfile,
        _user_agent: &str,
        _probe_url: &str,
    ) -> Result<String, String> {
        panic!("test_connectivity_async must call check_connectivity instead of test_connectivity")
    }

    fn check_connectivity(
        &self,
        _profile: &SharedNetworkProfile,
        _user_agent: &str,
        _probe_url: &str,
    ) -> ConnectivityCheckResult {
        self.result.clone()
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
        Err(UpdaterError::network("unused", None))
    }

    fn process_launcher(&self) -> Arc<dyn ProcessLauncher> {
        Arc::new(RecordingLauncher {
            launched: Arc::new(Mutex::new(Vec::new())),
        })
    }
}

#[test]
fn test_connectivity_async_separates_manifest_404_summary_and_technical_detail() {
    let tmp = TempDir::new("layered-connectivity");
    let app_dir = tmp.path().join("app");
    let updates_dir = tmp.path().join("updates");
    fs::create_dir_all(&app_dir).unwrap();
    fs::create_dir_all(&updates_dir).unwrap();
    let relaunch_exe = app_dir.join("demo-app");
    fs::write(&relaunch_exe, b"demo-v1").unwrap();

    let mut config =
        AppUpdaterConfig::new("unbound-ui/unbound-ui", "demo-app", "1.0.0", "demo-updater")
            .with_paths(app_dir, updates_dir, relaunch_exe)
            .with_install_capability(InstallCapability::WritableUserOrPortable);
    config.target_platform = Some(String::from("linux-x64"));
    config.app_network_profile_path = Some(tmp.path().join("app-net.toml"));

    let backend = Arc::new(LayeredConnectivityBackend {
        result: ConnectivityCheckResult {
            status: ConnectivityCheckStatus::NetworkReachableManifestNotFound,
            latency_ms: Some(85),
            primary_url: String::from(
                "https://github.com/unbound-ui/unbound-ui/releases/latest/download/update-manifest-linux-x64.json",
            ),
            primary_status_code: Some(404),
            primary_error: Some(String::from("HTTP 404 Not Found")),
            fallback_url: Some(String::from(
                "https://github.com/unbound-ui/unbound-updater",
            )),
            fallback_status_code: Some(200),
            fallback_error: None,
            active_mirror_name: Some(String::from("v4.gh-proxy.org")),
            final_url: Some(String::from("https://v4.gh-proxy.org/probe")),
            api_probe: None,
            mirror_probe: None,
            custom_discovery_probe: None,
        },
    });
    let runtime = Arc::new(AppUpdaterRuntime::with_backend(config, backend).unwrap());
    let bridge = UpdateSettingsBridge::new(Arc::clone(&runtime));
    let mut store = SettingsStore::new();
    let mut view_state = SettingsViewState::default();

    bridge.handle_event(
        &SettingsEvent::NetworkTestConnectivityRequested,
        &mut store,
        &mut view_state,
    );
    assert!(runtime.wait_for_idle(Duration::from_secs(5)));
    bridge.sync(&mut view_state);

    let status_text = view_state
        .network_draft
        .connectivity_status
        .expect("connectivity_status should be populated");
    assert!(status_text.contains("reachable"));
    assert!(status_text.contains("HTTP 404"));

    let diagnostic = bridge
        .last_connectivity_diagnostic()
        .expect("structured diagnostic should be stored");
    assert_eq!(
        diagnostic.status,
        ConnectivityCheckStatus::NetworkReachableManifestNotFound
    );
    assert_eq!(diagnostic.summary, status_text);
    assert!(diagnostic.technical_detail.contains("primary_status=404"));
    assert!(diagnostic.technical_detail.contains("fallback_status=200"));
    assert!(diagnostic.technical_detail.contains("v4.gh-proxy.org"));
}

#[test]
fn network_download_concurrency_profile_bridge_roundtrip_and_normalize() {
    use unbound_settings::{DownloadConcurrencyMode as SettingsMode, NetworkSettingsState};
    use unbound_updater::network::{
        DownloadConcurrencyMode as ProfileMode, NetworkDownloadConfig,
        NetworkProfileMode as ProfileInheritMode,
    };
    use unbound_updater_ui::{network_settings_to_profile, profile_to_network_settings};

    let base_profile = SharedNetworkProfile::default();

    // 1. Default: Adaptive, 1 manual thread, adaptive max 0 (auto).
    let default_view =
        profile_to_network_settings(&base_profile, ProfileInheritMode::InheritShared);
    assert_eq!(
        default_view.download_concurrency_mode,
        SettingsMode::Adaptive
    );
    assert_eq!(default_view.download_manual_threads, 1);
    assert_eq!(default_view.download_adaptive_max_threads, 0);
    let back_default = network_settings_to_profile(&default_view, &base_profile);
    assert_eq!(back_default.download, NetworkDownloadConfig::default());

    // 2. Manual 8 threads roundtrip.
    let mut manual_profile = base_profile.clone();
    manual_profile.download = NetworkDownloadConfig {
        mode: ProfileMode::Manual,
        manual_threads: 8,
        adaptive_max_threads: 0,
    };
    let manual_view =
        profile_to_network_settings(&manual_profile, ProfileInheritMode::InheritShared);
    assert_eq!(manual_view.download_concurrency_mode, SettingsMode::Manual);
    assert_eq!(manual_view.download_manual_threads, 8);
    assert_eq!(manual_view.download_adaptive_max_threads, 0);
    let back_manual = network_settings_to_profile(&manual_view, &base_profile);
    assert_eq!(back_manual.download, manual_profile.download);

    // 3. Adaptive auto (0) roundtrip.
    let mut adaptive_auto_profile = base_profile.clone();
    adaptive_auto_profile.download = NetworkDownloadConfig {
        mode: ProfileMode::Adaptive,
        manual_threads: 1,
        adaptive_max_threads: 0,
    };
    let adaptive_auto_view =
        profile_to_network_settings(&adaptive_auto_profile, ProfileInheritMode::AppOverride);
    assert_eq!(
        adaptive_auto_view.download_concurrency_mode,
        SettingsMode::Adaptive
    );
    assert_eq!(adaptive_auto_view.download_adaptive_max_threads, 0);
    let back_adaptive_auto = network_settings_to_profile(&adaptive_auto_view, &base_profile);
    assert_eq!(back_adaptive_auto.download, adaptive_auto_profile.download);

    // 4. Adaptive explicit cap 16 roundtrip.
    let mut adaptive_16_profile = base_profile.clone();
    adaptive_16_profile.download = NetworkDownloadConfig {
        mode: ProfileMode::Adaptive,
        manual_threads: 4,
        adaptive_max_threads: 16,
    };
    let adaptive_16_view =
        profile_to_network_settings(&adaptive_16_profile, ProfileInheritMode::AppOverride);
    assert_eq!(
        adaptive_16_view.download_concurrency_mode,
        SettingsMode::Adaptive
    );
    assert_eq!(adaptive_16_view.download_manual_threads, 4);
    assert_eq!(adaptive_16_view.download_adaptive_max_threads, 16);
    let back_adaptive_16 = network_settings_to_profile(&adaptive_16_view, &base_profile);
    assert_eq!(back_adaptive_16.download, adaptive_16_profile.download);

    // 5. Boundary normalization (out-of-range values clamped safely).
    let out_of_range_view = NetworkSettingsState {
        download_concurrency_mode: SettingsMode::Manual,
        download_manual_threads: 0,
        download_adaptive_max_threads: 1,
        ..NetworkSettingsState::default()
    };
    let clamped_low = network_settings_to_profile(&out_of_range_view, &base_profile);
    assert_eq!(clamped_low.download.manual_threads, 1);
    assert_eq!(clamped_low.download.adaptive_max_threads, 2);

    let out_of_range_high = NetworkSettingsState {
        download_concurrency_mode: SettingsMode::Adaptive,
        download_manual_threads: 99,
        download_adaptive_max_threads: 99,
        ..NetworkSettingsState::default()
    };
    let clamped_high = network_settings_to_profile(&out_of_range_high, &base_profile);
    assert_eq!(clamped_high.download.manual_threads, 16);
    assert_eq!(clamped_high.download.adaptive_max_threads, 16);
}

struct StubSignatureVerifier;

impl unbound_updater_core::ManifestSignatureVerifier for StubSignatureVerifier {
    fn verify(
        &self,
        _canonical_payload: &[u8],
        _signature_hex: &str,
    ) -> unbound_updater_core::UpdateResult<()> {
        Ok(())
    }
}

struct ResilientCheckBackend {
    manifest_url: String,
    manifest_bytes: Vec<u8>,
    failures_before_success: usize,
    build_fetcher_calls: Arc<AtomicUsize>,
    mirror_refresh_calls: Arc<AtomicUsize>,
    last_mirror_url: Arc<Mutex<Option<String>>>,
    fail_mirror_refresh: bool,
}

impl UpdaterBackend for ResilientCheckBackend {
    fn build_fetcher(
        &self,
        _profile: &SharedNetworkProfile,
        _user_agent: &str,
    ) -> UpdaterResult<Arc<dyn ArtifactFetcher>> {
        let call_idx = self.build_fetcher_calls.fetch_add(1, Ordering::SeqCst);
        if call_idx < self.failures_before_success {
            return Err(UpdaterError::network("simulated transient offline", None));
        }
        let mut urls = BTreeMap::new();
        urls.insert(self.manifest_url.clone(), self.manifest_bytes.clone());
        Ok(Arc::new(MemoryFetcher {
            urls,
            pause_gate: None,
            entered_download: None,
            forced_network_error: None,
            manifest_fetch_count: Arc::new(AtomicUsize::new(0)),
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
            latency_ms: Some(10),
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
        _probe_url: &str,
    ) -> Result<String, String> {
        Ok(String::from("Reachable"))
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
        Err(UpdaterError::network("not used", Some(404)))
    }

    fn fetch_and_apply_signed_mirrors(
        &self,
        profile: &SharedNetworkProfile,
        _user_agent: &str,
        url: &str,
        _verifier: &dyn unbound_updater_core::ManifestSignatureVerifier,
    ) -> UpdaterResult<(SharedNetworkProfile, usize)> {
        self.mirror_refresh_calls.fetch_add(1, Ordering::SeqCst);
        *self
            .last_mirror_url
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(url.to_string());
        if self.fail_mirror_refresh {
            return Err(UpdaterError::network(
                "mirror catalog unavailable",
                Some(503),
            ));
        }
        Ok((profile.clone(), 0))
    }

    fn process_launcher(&self) -> Arc<dyn ProcessLauncher> {
        Arc::new(NoopLauncher)
    }
}

struct NoopLauncher;

impl ProcessLauncher for NoopLauncher {
    fn launch(&self, _plan: &ExternalUpdaterLaunchPlan) -> UpdaterResult<Option<u32>> {
        Ok(None)
    }
}

fn build_up_to_date_manifest_bytes(
    app_dir: &Path,
    version: &str,
    signature_hex: Option<String>,
) -> Vec<u8> {
    let tmp = TempDir::new("up-to-date-manifest");
    let src_dir = tmp.path().join("src");
    let out_dir = tmp.path().join("out");
    fs::create_dir_all(&src_dir).expect("create manifest src dir");
    fs::create_dir_all(&out_dir).expect("create manifest out dir");
    let payload = b"app-binary";
    fs::write(src_dir.join("app"), payload).expect("write dummy app in src");
    fs::write(app_dir.join("app"), payload).expect("write dummy app in app_dir");
    let mut report = pack_manifest(&PackManifestOptions {
        root_dir: src_dir,
        version: version.to_string(),
        channel: String::from("stable"),
        platform: String::from("linux-x64"),
        asset_base_url: String::from("https://example.invalid/releases"),
        published_at: Some(String::from("2026-12-21T00:00:00Z")),
        immutable_components: Vec::new(),
        delta_targets: Vec::new(),
        prev_manifests: Vec::new(),
        prev_dirs: Vec::new(),
        patch_threshold: 0.70,
        compression: String::from("none"),
        out_dir: out_dir.clone(),
        out_manifest: out_dir.join("update-manifest-linux-x64.json"),
        full_package: None,
    })
    .expect("pack manifest");
    if let Some(sig) = signature_hex {
        report.manifest.signature_ed25519_hex = Some(sig);
    }
    report.manifest.to_json_pretty().into_bytes()
}

#[test]
fn startup_auto_check_retries_with_backoff_and_recovers_silently() {
    let tmp = TempDir::new("auto-check-backoff");
    let app_dir = tmp.path().join("app");
    let updates_dir = tmp.path().join("updates");
    fs::create_dir_all(&app_dir).expect("create app dir");
    fs::create_dir_all(&updates_dir).expect("create updates dir");
    let manifest_url = String::from("https://example.invalid/update-manifest-linux-x64.json");
    let calls = Arc::new(AtomicUsize::new(0));
    let mirror_calls = Arc::new(AtomicUsize::new(0));
    let last_mirror_url = Arc::new(Mutex::new(None));

    let mut config = AppUpdaterConfig::new("owner/repo", "App", "1.0.0", "app-updater")
        .with_paths(app_dir.clone(), updates_dir, app_dir.join("app"))
        .with_channel_index_urls(vec![String::from(
            "  https://example.invalid/update-channels.json  ",
        )])
        .with_auto_check_retry_delays(vec![Duration::from_millis(10), Duration::from_millis(15)])
        .with_periodic_check_interval(Some(Duration::from_secs(3600)))
        .without_signature_verifier();
    config.target_platform = Some(String::from("linux-x64"));
    config.manifest_url_override = Some(manifest_url.clone());
    config.app_network_profile_path = Some(tmp.path().join("app-net.toml"));
    config.install_capability_override = Some(InstallCapability::WritableUserOrPortable);
    assert_eq!(
        config.channel_index_urls,
        vec![String::from("https://example.invalid/update-channels.json")]
    );

    let backend = Arc::new(ResilientCheckBackend {
        manifest_url,
        manifest_bytes: build_up_to_date_manifest_bytes(&app_dir, "1.0.0", None),
        failures_before_success: 2,
        build_fetcher_calls: Arc::clone(&calls),
        mirror_refresh_calls: Arc::clone(&mirror_calls),
        last_mirror_url,
        fail_mirror_refresh: false,
    });
    let runtime = Arc::new(AppUpdaterRuntime::with_backend(config, backend).unwrap());
    assert!(runtime.maybe_trigger_startup_auto_check());
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    while calls.load(Ordering::SeqCst) < 3 && std::time::Instant::now() < deadline {
        thread::sleep(Duration::from_millis(5));
    }
    assert!(runtime.wait_for_idle(Duration::from_secs(5)));
    assert_eq!(calls.load(Ordering::SeqCst), 3);

    let mut view = SettingsViewState::default();
    UpdateSettingsBridge::new(Arc::clone(&runtime)).sync(&mut view);
    assert_eq!(view.updates_runtime.phase, UpdatePhaseState::UpToDate);
    assert!(matches!(
        runtime.banner_snapshot(),
        UpdateBannerSnapshot::Hidden
    ));
}

#[test]
fn notify_network_recovered_triggers_recheck_after_exhausted_backoff() {
    let tmp = TempDir::new("net-recovered");
    let app_dir = tmp.path().join("app");
    let updates_dir = tmp.path().join("updates");
    fs::create_dir_all(&app_dir).expect("create app dir");
    fs::create_dir_all(&updates_dir).expect("create updates dir");
    let manifest_url = String::from("https://example.invalid/update-manifest-linux-x64.json");
    let calls = Arc::new(AtomicUsize::new(0));
    let mirror_calls = Arc::new(AtomicUsize::new(0));
    let last_mirror_url = Arc::new(Mutex::new(None));

    let mut config = AppUpdaterConfig::new("owner/repo", "App", "1.0.0", "app-updater")
        .with_paths(app_dir.clone(), updates_dir, app_dir.join("app"))
        .with_auto_check_retry_delays(Vec::new())
        .without_signature_verifier();
    config.target_platform = Some(String::from("linux-x64"));
    config.manifest_url_override = Some(manifest_url.clone());
    config.app_network_profile_path = Some(tmp.path().join("app-net.toml"));
    config.install_capability_override = Some(InstallCapability::WritableUserOrPortable);

    let backend = Arc::new(ResilientCheckBackend {
        manifest_url,
        manifest_bytes: build_up_to_date_manifest_bytes(&app_dir, "1.0.0", None),
        failures_before_success: 1,
        build_fetcher_calls: Arc::clone(&calls),
        mirror_refresh_calls: Arc::clone(&mirror_calls),
        last_mirror_url,
        fail_mirror_refresh: false,
    });
    let runtime = Arc::new(AppUpdaterRuntime::with_backend(config, backend).unwrap());
    assert!(runtime.maybe_trigger_startup_auto_check());
    assert!(runtime.wait_for_idle(Duration::from_secs(5)));
    assert_eq!(calls.load(Ordering::SeqCst), 1);

    assert!(runtime.notify_network_recovered());
    assert!(runtime.wait_for_idle(Duration::from_secs(5)));
    assert_eq!(calls.load(Ordering::SeqCst), 2);
    assert!(!runtime.notify_network_recovered());
}

#[test]
fn startup_auto_check_silently_refreshes_remote_mirrors_without_blocking_updates() {
    let tmp = TempDir::new("silent-mirror-refresh");
    let app_dir = tmp.path().join("app");
    let updates_dir = tmp.path().join("updates");
    fs::create_dir_all(&app_dir).expect("create app dir");
    fs::create_dir_all(&updates_dir).expect("create updates dir");
    let manifest_url = String::from("https://example.invalid/update-manifest-linux-x64.json");
    let mirrors_url = String::from("https://example.invalid/mirrors.json");
    let calls = Arc::new(AtomicUsize::new(0));
    let mirror_calls = Arc::new(AtomicUsize::new(0));
    let last_mirror_url = Arc::new(Mutex::new(None));

    let mut config = AppUpdaterConfig::new("owner/repo", "App", "1.0.0", "app-updater")
        .with_paths(app_dir.clone(), updates_dir, app_dir.join("app"))
        .with_remote_mirrors_url(mirrors_url.clone())
        .with_signature_verifier(Arc::new(StubSignatureVerifier));
    config.target_platform = Some(String::from("linux-x64"));
    config.manifest_url_override = Some(manifest_url.clone());
    config.app_network_profile_path = Some(tmp.path().join("app-net.toml"));
    config.install_capability_override = Some(InstallCapability::WritableUserOrPortable);

    let backend = Arc::new(ResilientCheckBackend {
        manifest_url,
        manifest_bytes: build_up_to_date_manifest_bytes(&app_dir, "1.0.0", Some("00".repeat(64))),
        failures_before_success: 0,
        build_fetcher_calls: Arc::clone(&calls),
        mirror_refresh_calls: Arc::clone(&mirror_calls),
        last_mirror_url: Arc::clone(&last_mirror_url),
        fail_mirror_refresh: true,
    });
    let runtime = Arc::new(AppUpdaterRuntime::with_backend(config, backend).unwrap());
    assert!(runtime.maybe_trigger_startup_auto_check());
    assert!(runtime.wait_for_idle(Duration::from_secs(5)));

    assert_eq!(mirror_calls.load(Ordering::SeqCst), 1);
    assert_eq!(
        last_mirror_url
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_deref(),
        Some(mirrors_url.as_str())
    );
    let mut view = SettingsViewState::default();
    UpdateSettingsBridge::new(Arc::clone(&runtime)).sync(&mut view);
    assert_eq!(view.updates_runtime.phase, UpdatePhaseState::UpToDate);
}

#[test]
fn structured_error_messages_map_rate_limit_hijack_404_and_offline_cleanly() {
    use unbound_settings::Locale;
    use unbound_updater_ui::{
        format_friendly_error_summary, format_friendly_error_summary_for_locale,
    };

    let rate_limited = UpdaterError::rate_limited("API rate limit exceeded", 429);
    let hijack = UpdaterError::suspected_hijack(
        "expected JSON but got HTML",
        Some(200),
        Some(String::from("text/html")),
    );
    let not_found = UpdaterError::http_status("missing asset", 404);
    let offline = UpdaterError::network("connection refused", None);

    let en_rate = format_friendly_error_summary(&rate_limited);
    let en_hijack = format_friendly_error_summary(&hijack);
    let en_404 = format_friendly_error_summary(&not_found);
    let en_offline = format_friendly_error_summary(&offline);

    assert!(en_rate.to_ascii_lowercase().contains("rate-limit"));
    assert!(en_hijack.to_ascii_lowercase().contains("web page"));
    assert!(en_404.contains("404"));
    assert!(en_offline.to_ascii_lowercase().contains("connection"));

    for msg in [
        &en_rate,
        &en_hijack,
        &en_404,
        &en_offline,
        &format_friendly_error_summary_for_locale(&rate_limited, Locale::ZhCn),
        &format_friendly_error_summary_for_locale(&hijack, Locale::ZhCn),
        &format_friendly_error_summary_for_locale(&not_found, Locale::ZhCn),
        &format_friendly_error_summary_for_locale(&offline, Locale::ZhCn),
    ] {
        for forbidden in [
            "ADR-",
            "PR #",
            "crates/",
            ".rs",
            "SuspectedHijack",
            "RateLimited",
        ] {
            assert!(
                !msg.contains(forbidden),
                "user-facing message leaked internal term `{forbidden}`: {msg}"
            );
        }
    }
}

#[test]
fn resume_download_hits_manifest_cache_and_channel_switch_invalidates_it() {
    let tmp = TempDir::new("manifest-cache-fast-resume");
    let (app_dir, updates_dir, relaunch_exe, manifest_url, urls) =
        build_v1_to_v2_fixture(tmp.path());

    let pause_gate = Arc::new(AtomicBool::new(true));
    let entered = Arc::new(AtomicBool::new(false));
    let mut backend = FakeBackend::new(urls);
    backend.pause_gate = Some(Arc::clone(&pause_gate));
    backend.entered_download = Some(Arc::clone(&entered));
    let manifest_fetches = Arc::clone(&backend.manifest_fetch_count);
    let backend = Arc::new(backend);

    let mut config =
        AppUpdaterConfig::new("unbound-ui/unbound-ui", "demo-app", "1.0.0", "demo-updater")
            .with_paths(app_dir, updates_dir, relaunch_exe)
            .with_install_capability(InstallCapability::WritableUserOrPortable);
    config.target_platform = Some(String::from("linux-x64"));
    config.manifest_url_override = Some(manifest_url);
    config.app_network_profile_path = Some(tmp.path().join("app-net.toml"));

    let runtime = Arc::new(AppUpdaterRuntime::with_backend(config, backend).unwrap());
    let bridge = UpdateSettingsBridge::new(Arc::clone(&runtime));
    let mut view_state = SettingsViewState::default();

    // 1. 首次检查拉取并验签清单，写入内存缓存。
    assert!(runtime.check_for_updates());
    assert!(runtime.wait_for_idle(Duration::from_secs(5)));
    bridge.sync(&mut view_state);
    assert!(matches!(
        view_state.updates_runtime.phase,
        UpdatePhaseState::Available { .. }
    ));
    assert_eq!(manifest_fetches.load(Ordering::SeqCst), 1);

    // 2. 启动下载后暂停：命中缓存不应重复拉取清单。
    assert!(runtime.download_update());
    let mut waited = 0;
    while !entered.load(Ordering::Acquire) && waited < 400 {
        thread::sleep(Duration::from_millis(5));
        waited += 1;
    }
    assert!(
        entered.load(Ordering::Acquire),
        "worker should enter download"
    );
    assert!(runtime.pause_download());
    pause_gate.store(false, Ordering::Release);
    assert!(runtime.wait_for_idle(Duration::from_secs(5)));
    bridge.sync(&mut view_state);
    assert!(matches!(
        view_state.updates_runtime.phase,
        UpdatePhaseState::Paused { .. }
    ));
    assert_eq!(manifest_fetches.load(Ordering::SeqCst), 1);

    // 3. 调用 resume_download() 续传：命中已验签清单缓存直接完成暂存，不重复拉取清单。
    assert!(runtime.resume_download());
    assert!(runtime.wait_for_idle(Duration::from_secs(5)));
    bridge.sync(&mut view_state);
    assert!(matches!(
        view_state.updates_runtime.phase,
        UpdatePhaseState::ReadyToRestart { .. }
    ));
    assert_eq!(
        manifest_fetches.load(Ordering::SeqCst),
        1,
        "resume_download must reuse verified manifest cache without re-fetching"
    );

    // 4. 切换渠道应显式清空缓存；再切回原渠道检查时必须重新拉取清单（防 A -> B -> A 误命中）。
    runtime.update_preferences(UpdateChannel::Preview, true, false, true);
    assert!(runtime.check_for_updates());
    assert!(runtime.wait_for_idle(Duration::from_secs(5)));
    let after_preview = manifest_fetches.load(Ordering::SeqCst);
    assert!(
        after_preview >= 2,
        "channel switch to Preview must invalidate cache and re-fetch manifest (got {after_preview})"
    );

    runtime.update_preferences(UpdateChannel::Stable, true, false, true);
    assert!(runtime.check_for_updates());
    assert!(runtime.wait_for_idle(Duration::from_secs(5)));
    assert!(
        manifest_fetches.load(Ordering::SeqCst) > after_preview,
        "round-trip switch back to Stable must not hit stale manifest cache"
    );
}
