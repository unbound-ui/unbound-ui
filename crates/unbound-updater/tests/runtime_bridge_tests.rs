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

use pengj_updater::{PackManifestOptions, pack_manifest};
use unbound_settings::{
    MirrorProbeStatus, MirrorRuleView, NetworkProfileMode as SettingsNetworkProfileMode,
    ProxyMode as SettingsProxyMode, SettingsEvent, SettingsState, UpdateChannel,
    UpdateInstallCapability, UpdatePhaseState,
};
use unbound_updater::{
    AppUpdaterConfig, AppUpdaterRuntime, ArtifactFetcher, BridgeEventOutcome, BridgeHostAction,
    DetectedSystemProxy, DownloadChunkCallback, ExternalUpdaterLaunchPlan, HttpDownloadResponse,
    InstallCapability, MirrorLatencyBand, MirrorProbeResult, ProcessLauncher, SharedNetworkProfile,
    UpdateBannerSnapshot, UpdateSettingsBridge, UpdateStatusBadgeSnapshot, UpdaterBackend,
    UpdaterError, UpdaterResult, UrlMirrorRule,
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
        }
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
        full_package: Some(pengj_updater::FullPackage {
            url: format!("{base_url}/demo-linux-x64.tar.gz"),
            sha256: pengj_updater::sha256_hex(b"full-pkg"),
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

    let mut settings = SettingsState::default();
    bridge.sync(&mut settings);
    assert!(matches!(
        settings.updates.phase,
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
    let mut settings = SettingsState::default();

    assert_eq!(
        bridge.handle_event(&SettingsEvent::UpdateDownloadRequested, &mut settings),
        BridgeEventOutcome::Handled
    );
    assert!(runtime.wait_for_idle(Duration::from_secs(5)));
    bridge.sync(&mut settings);

    assert_eq!(
        settings.updates.phase,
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
                apply_on_exit: false,
            },
            &mut settings
        ),
        BridgeEventOutcome::Handled
    );
    assert!(bridge.on_exit().unwrap().is_none());
    assert!(backend.launched_plans().is_empty());

    // 显式点击“立即重启”应拉起外部更新器并请求宿主退出
    let outcome = bridge.handle_event(&SettingsEvent::UpdateRestartNowRequested, &mut settings);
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
    let mut settings = SettingsState::default();

    bridge.handle_event(&SettingsEvent::UpdateDownloadRequested, &mut settings);
    let mut waited = 0;
    while !entered.load(Ordering::Acquire) && waited < 400 {
        thread::sleep(Duration::from_millis(5));
        waited += 1;
    }
    assert!(
        entered.load(Ordering::Acquire),
        "worker should enter download"
    );

    bridge.handle_event(&SettingsEvent::UpdatePauseRequested, &mut settings);
    pause_gate.store(false, Ordering::Release);
    assert!(runtime.wait_for_idle(Duration::from_secs(5)));
    bridge.sync(&mut settings);

    assert!(matches!(
        settings.updates.phase,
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
    bridge.handle_event(&SettingsEvent::UpdateResumeRequested, &mut settings);
    assert!(runtime.wait_for_idle(Duration::from_secs(5)));
    bridge.sync(&mut settings);
    assert!(matches!(
        settings.updates.phase,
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
    let mut uac_settings = SettingsState::default();
    uac_bridge.handle_event(&SettingsEvent::UpdateDownloadRequested, &mut uac_settings);
    assert!(uac_rt.wait_for_idle(Duration::from_secs(5)));
    uac_bridge.sync(&mut uac_settings);

    assert_eq!(
        uac_settings.updates.install_capability,
        UpdateInstallCapability::RequiresElevationUac
    );
    assert_eq!(
        uac_settings.updates.phase,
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
    let mut ro_settings = SettingsState::default();

    ro_bridge.handle_event(&SettingsEvent::UpdateCheckRequested, &mut ro_settings);
    assert!(ro_rt.wait_for_idle(Duration::from_secs(5)));
    ro_bridge.sync(&mut ro_settings);

    assert_eq!(
        ro_settings.updates.install_capability,
        UpdateInstallCapability::ManagedReadOnly
    );
    assert!(matches!(
        ro_settings.updates.phase,
        UpdatePhaseState::ExternallyManaged { .. }
    ));
    assert!(ro_settings.updates.download_links.has_any());
    assert!(ro_settings.updates.download_links.direct_url.is_some());
    assert!(
        ro_settings
            .updates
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
    let mut settings = SettingsState::default();
    bridge.sync(&mut settings);

    // 切至应用独立覆盖档案，避免污染系统默认共享路径
    bridge.handle_event(
        &SettingsEvent::NetworkProfileModeChanged(SettingsNetworkProfileMode::AppOverride),
        &mut settings,
    );

    // 修改草稿 -> 保存 -> 热重载生效
    let mut draft = settings.network.clone();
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
        &mut settings,
    );
    assert!(settings.network.is_dirty);

    bridge.handle_event(&SettingsEvent::NetworkSaveRequested, &mut settings);
    assert!(!settings.network.is_dirty);
    let active = runtime.active_profile();
    assert_eq!(active.proxy.manual.port, 8088);
    assert!(active.mirror_rules.iter().any(|r| r.id == "custom-mirror"));

    // 探测系统代理 + 连通性自检 + 单条/全部镜像测速
    bridge.handle_event(
        &SettingsEvent::NetworkDetectSystemProxyRequested,
        &mut settings,
    );
    bridge.handle_event(
        &SettingsEvent::NetworkTestConnectivityRequested,
        &mut settings,
    );
    bridge.handle_event(
        &SettingsEvent::NetworkProbeSingleMirrorRequested(String::from("custom-mirror")),
        &mut settings,
    );
    assert!(runtime.wait_for_idle(Duration::from_secs(5)));
    bridge.sync(&mut settings);

    assert!(
        settings
            .network
            .proxy
            .detected_system_proxy
            .as_deref()
            .unwrap()
            .contains("127.0.0.1:7890")
    );
    assert!(
        settings
            .network
            .connectivity_status
            .as_deref()
            .unwrap()
            .contains("Reachable")
    );
    let custom_rule = settings
        .network
        .mirror_rules
        .iter()
        .find(|r| r.id == "custom-mirror")
        .expect("custom-mirror rule present");
    assert_eq!(
        custom_rule.probe_status,
        MirrorProbeStatus::Reachable { latency_ms: 35 }
    );

    // 导出脱敏 TOML
    let export = bridge.handle_event(&SettingsEvent::NetworkExportProfileRequested, &mut settings);
    assert!(matches!(
        export,
        BridgeEventOutcome::HostAction(BridgeHostAction::ExportNetworkProfileFile { .. })
    ));

    // 恢复内置公开 HTTPS GitHub 镜像预设
    bridge.handle_event(
        &SettingsEvent::NetworkRestoreBuiltinMirrorsRequested,
        &mut settings,
    );
    assert!(settings.network.mirror_rules.len() >= 2);

    // 放弃草稿应回退至已持久化状态
    let mut dirty = settings.network.clone();
    dirty.proxy.port = 9999;
    bridge.handle_event(
        &SettingsEvent::NetworkSettingsDraftChanged(dirty),
        &mut settings,
    );
    assert!(settings.network.is_dirty);
    bridge.handle_event(&SettingsEvent::NetworkDiscardDraftRequested, &mut settings);
    assert!(!settings.network.is_dirty);
    assert_eq!(settings.network.proxy.port, 8088);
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
    let mut settings = SettingsState::default();

    assert_eq!(
        bridge.handle_event(
            &SettingsEvent::UpdateCopyDownloadLinkRequested(String::from("https://example.org/a")),
            &mut settings
        ),
        BridgeEventOutcome::HostAction(BridgeHostAction::CopyToClipboard(String::from(
            "https://example.org/a"
        )))
    );
    assert_eq!(
        bridge.handle_event(
            &SettingsEvent::UpdateOpenDownloadLinkRequested(String::from("https://example.org/b")),
            &mut settings
        ),
        BridgeEventOutcome::HostAction(BridgeHostAction::OpenExternalUrl(String::from(
            "https://example.org/b"
        )))
    );
    assert_eq!(
        bridge.handle_event(
            &SettingsEvent::UpdateBrowseLocalPackageRequested,
            &mut settings
        ),
        BridgeEventOutcome::HostAction(BridgeHostAction::BrowseLocalPackageFile)
    );
    assert_eq!(
        bridge.handle_event(&SettingsEvent::NetworkImportProfileRequested, &mut settings),
        BridgeEventOutcome::HostAction(BridgeHostAction::ImportNetworkProfileFile)
    );
    assert_eq!(
        bridge.handle_event(&SettingsEvent::UiScaleChanged(1.25), &mut settings),
        BridgeEventOutcome::Ignored
    );
}
