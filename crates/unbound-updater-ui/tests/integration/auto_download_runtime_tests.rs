//! `AppUpdaterRuntime` 与 `UpdateSettingsBridge` 自动下载状态机、影子保底追新、
//! 有界可中断退避、冷启动水合/交接前同源复验与静默投影分层的离线集成测试。

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use unbound_settings::{
    BuiltinSettingsModule, SettingsEvent, SettingsStore, SettingsViewState, UpdateChannel,
    UpdatePhaseState,
};
use unbound_updater_core::{PackManifestOptions, UpdateError, pack_manifest};
use unbound_updater_ui::{
    AppUpdaterConfig, AppUpdaterRuntime, ArtifactFetcher, BridgeEventOutcome, DetectedSystemProxy,
    DownloadChunkCallback, ExternalUpdaterLaunchPlan, HttpDownloadResponse, InstallCapability,
    MirrorLatencyBand, MirrorProbeResult, PendingUpdateHandoff, ProcessLauncher,
    SharedNetworkProfile, StagedMeta, UpdateBannerSnapshot, UpdateSettingsBridge,
    UpdateStatusBadgeSnapshot, UpdaterBackend, UpdaterError, UpdaterProcessLock, UpdaterResult,
    UrlMirrorRule,
};

static AUTO_DL_TEST_SEQ: AtomicU64 = AtomicU64::new(0);

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(label: &str) -> Self {
        let seq = AUTO_DL_TEST_SEQ.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "unbound-updater-autodl-{label}-{}-{seq}",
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

#[derive(Clone)]
enum AssetFaultMode {
    None,
    RecoverableNetwork,
    PermanentSignature,
}

struct ControlledFetcher {
    urls: Arc<Mutex<BTreeMap<String, Vec<u8>>>>,
    pause_gate: Option<Arc<AtomicBool>>,
    entered_download: Option<Arc<AtomicBool>>,
    asset_fetch_count: Arc<AtomicUsize>,
    fault_mode: Arc<Mutex<AssetFaultMode>>,
    mirror_name: Option<String>,
}

impl ArtifactFetcher for ControlledFetcher {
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

        let is_manifest = url.ends_with(".json");
        if !is_manifest {
            self.asset_fetch_count.fetch_add(1, Ordering::SeqCst);
            if let Some(ref entered) = self.entered_download {
                entered.store(true, Ordering::Release);
            }
            if let Some(ref gate) = self.pause_gate {
                while gate.load(Ordering::Acquire) {
                    if cancel_flag
                        .as_deref()
                        .is_some_and(|f| f.load(Ordering::Relaxed))
                    {
                        return Err(UpdaterError::Cancelled);
                    }
                    thread::sleep(Duration::from_millis(2));
                }
            }
            if cancel_flag
                .as_deref()
                .is_some_and(|f| f.load(Ordering::Relaxed))
            {
                return Err(UpdaterError::Cancelled);
            }
            let mode = self.fault_mode.lock().unwrap().clone();
            match mode {
                AssetFaultMode::None => {}
                AssetFaultMode::RecoverableNetwork => {
                    if let Some(cb) = on_chunk.as_mut() {
                        cb(1, Some(100), self.mirror_name.as_deref());
                    }
                    return Err(UpdaterError::network(
                        format!("transient network timeout for {url}"),
                        Some(503),
                    ));
                }
                AssetFaultMode::PermanentSignature => {
                    return Err(UpdaterError::CoreUpdate(UpdateError::Signature(
                        String::from("invalid ed25519 signature"),
                    )));
                }
            }
        }

        let bytes = {
            let guard = self.urls.lock().unwrap();
            guard.get(url).cloned()
        };
        let Some(bytes) = bytes else {
            return Err(UpdaterError::network(
                format!("404 not found: {url}"),
                Some(404),
            ));
        };
        if let Some(cb) = on_chunk.as_mut() {
            cb(
                bytes.len() as u64,
                Some(bytes.len() as u64),
                self.mirror_name.as_deref(),
            );
        }
        Ok(HttpDownloadResponse {
            bytes,
            status_code: 200,
            final_url: url.to_string(),
            active_mirror_name: self.mirror_name.clone(),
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

struct ControlledBackend {
    urls: Arc<Mutex<BTreeMap<String, Vec<u8>>>>,
    launched: Arc<Mutex<Vec<ExternalUpdaterLaunchPlan>>>,
    pause_gate: Option<Arc<AtomicBool>>,
    entered_download: Option<Arc<AtomicBool>>,
    asset_fetch_count: Arc<AtomicUsize>,
    fault_mode: Arc<Mutex<AssetFaultMode>>,
    mirror_name: Option<String>,
    fail_staged_meta_write: Arc<AtomicBool>,
}

impl ControlledBackend {
    fn new(urls: BTreeMap<String, Vec<u8>>) -> Self {
        Self {
            urls: Arc::new(Mutex::new(urls)),
            launched: Arc::new(Mutex::new(Vec::new())),
            pause_gate: None,
            entered_download: None,
            asset_fetch_count: Arc::new(AtomicUsize::new(0)),
            fault_mode: Arc::new(Mutex::new(AssetFaultMode::None)),
            mirror_name: None,
            fail_staged_meta_write: Arc::new(AtomicBool::new(false)),
        }
    }

    fn set_fail_staged_meta_write(&self, fail: bool) {
        self.fail_staged_meta_write.store(fail, Ordering::Release);
    }

    fn swap_urls(&self, next_urls: BTreeMap<String, Vec<u8>>) {
        *self.urls.lock().unwrap() = next_urls;
    }

    fn set_fault(&self, mode: AssetFaultMode) {
        *self.fault_mode.lock().unwrap() = mode;
    }

    fn asset_fetches(&self) -> usize {
        self.asset_fetch_count.load(Ordering::SeqCst)
    }

    fn reset_asset_fetches(&self) {
        self.asset_fetch_count.store(0, Ordering::SeqCst);
    }

    fn launched_plans(&self) -> Vec<ExternalUpdaterLaunchPlan> {
        self.launched.lock().unwrap().clone()
    }
}

impl UpdaterBackend for ControlledBackend {
    fn build_fetcher(
        &self,
        _profile: &SharedNetworkProfile,
        _user_agent: &str,
    ) -> UpdaterResult<Arc<dyn ArtifactFetcher>> {
        Ok(Arc::new(ControlledFetcher {
            urls: Arc::clone(&self.urls),
            pause_gate: self.pause_gate.clone(),
            entered_download: self.entered_download.clone(),
            asset_fetch_count: Arc::clone(&self.asset_fetch_count),
            fault_mode: Arc::clone(&self.fault_mode),
            mirror_name: self.mirror_name.clone(),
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
            latency_ms: Some(20),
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
        Ok(String::from("Reachable via direct (HTTP 200, 12 ms)"))
    }

    fn detect_system_proxy(&self) -> DetectedSystemProxy {
        DetectedSystemProxy {
            http_proxy: None,
            https_proxy: None,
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
        Err(UpdaterError::Io(io::Error::new(
            io::ErrorKind::NotFound,
            "not configured",
        )))
    }

    fn process_launcher(&self) -> Arc<dyn ProcessLauncher> {
        Arc::new(RecordingLauncher {
            launched: Arc::clone(&self.launched),
        })
    }

    fn write_staged_meta(
        &self,
        updates_dir: &Path,
        channel: &UpdateChannel,
        handoff: &PendingUpdateHandoff,
    ) -> UpdaterResult<StagedMeta> {
        if self.fail_staged_meta_write.load(Ordering::Acquire) {
            return Err(UpdaterError::Io(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "injected staged-meta write failure",
            )));
        }
        StagedMeta::write_from_handoff(updates_dir, channel, handoff)
    }
}

/// 构造指定目标版本的增量发布资产并装入 URL 映射表（复用固定 `manifest_url` 便于同实例版本演进测试）。
fn pack_release_version(
    root: &Path,
    version: &str,
    manifest_url_base: &str,
) -> (String, BTreeMap<String, Vec<u8>>) {
    let payload_root = root.join(format!("payload-{version}"));
    let out_dir = root.join(format!("release-out-{version}"));
    let _ = fs::remove_dir_all(&payload_root);
    let _ = fs::remove_dir_all(&out_dir);
    fs::create_dir_all(&payload_root).unwrap();

    fs::write(
        payload_root.join("demo-app"),
        format!("demo-app-binary-v{version}").as_bytes(),
    )
    .unwrap();
    fs::write(
        payload_root.join("assets.dat"),
        format!("assets-payload-v{version}").as_bytes(),
    )
    .unwrap();

    let report = pack_manifest(&PackManifestOptions {
        root_dir: payload_root,
        version: version.to_owned(),
        channel: String::from("stable"),
        platform: String::from("linux-x64"),
        asset_base_url: manifest_url_base.to_owned(),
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
            url: format!("{manifest_url_base}/demo-linux-x64.tar.gz"),
            sha256: unbound_updater_core::sha256_hex(b"full-pkg"),
            size: 4096,
            compression: String::from("tar.gz"),
        }),
    })
    .expect("pack release manifest");

    let mut urls = BTreeMap::new();
    for entry in fs::read_dir(&out_dir).unwrap().flatten() {
        if entry.path().is_file() {
            let name = entry.file_name().to_string_lossy().into_owned();
            let bytes = fs::read(entry.path()).unwrap();
            urls.insert(format!("{manifest_url_base}/{name}"), bytes);
        }
    }
    let manifest_url = format!(
        "{manifest_url_base}/{}",
        report.manifest_path.file_name().unwrap().to_string_lossy()
    );
    (manifest_url, urls)
}

fn setup_app_dirs(root: &Path) -> (PathBuf, PathBuf, PathBuf) {
    let app_dir = root.join("app");
    let updates_dir = root.join("updates");
    fs::create_dir_all(&app_dir).unwrap();
    fs::create_dir_all(&updates_dir).unwrap();
    let app_bin = app_dir.join("demo-app");
    fs::write(&app_bin, b"demo-app-binary-v1.0.0").unwrap();
    fs::write(app_dir.join("demo-updater"), b"external-updater-bin").unwrap();
    (app_dir, updates_dir, app_bin)
}

fn wait_until(flag: &AtomicBool, timeout: Duration) -> bool {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if flag.load(Ordering::Acquire) {
            return true;
        }
        thread::sleep(Duration::from_millis(2));
    }
    flag.load(Ordering::Acquire)
}

#[test]
fn auto_download_default_off_and_orthogonal_manual_check_silent_projection() {
    let tmp = TempDir::new("default-off-and-silent");
    let (app_dir, updates_dir, relaunch_exe) = setup_app_dirs(tmp.path());
    let base_url = "https://github.com/unbound-ui/unbound-ui/releases/latest/download";
    let (manifest_url, urls) = pack_release_version(tmp.path(), "2.0.0", base_url);

    // 1. 默认关闭 auto_download：发现新版本仅停在 Available，不自动下载。
    let mut default_cfg =
        AppUpdaterConfig::new("unbound-ui/unbound-ui", "demo-app", "1.0.0", "demo-updater")
            .with_paths(app_dir.clone(), updates_dir.clone(), relaunch_exe.clone())
            .with_install_capability(InstallCapability::WritableUserOrPortable);
    assert!(!default_cfg.auto_download);
    default_cfg.target_platform = Some(String::from("linux-x64"));
    default_cfg.manifest_url_override = Some(manifest_url.clone());
    default_cfg.app_network_profile_path = Some(tmp.path().join("net-default.toml"));

    let default_backend = Arc::new(ControlledBackend::new(urls.clone()));
    let default_rt = Arc::new(
        AppUpdaterRuntime::with_backend(default_cfg, Arc::clone(&default_backend) as _).unwrap(),
    );
    assert!(default_rt.maybe_trigger_startup_auto_check());
    assert!(default_rt.wait_for_idle(Duration::from_secs(5)));
    assert_eq!(default_backend.asset_fetches(), 0);
    assert!(matches!(
        default_rt.banner_snapshot(),
        UpdateBannerSnapshot::Available { ref target_version, .. } if target_version == "2.0.0"
    ));

    // 2. 正交组合 auto_check == false && auto_download == true：
    // 启动不自动检查，用户手动检查命中后自动静默后台下载，期间横幅 Hidden、徽标 Progress，就绪放行横幅。
    let pause_gate = Arc::new(AtomicBool::new(true));
    let entered = Arc::new(AtomicBool::new(false));
    let mut backend = ControlledBackend::new(urls);
    backend.pause_gate = Some(Arc::clone(&pause_gate));
    backend.entered_download = Some(Arc::clone(&entered));
    let backend = Arc::new(backend);

    let mut cfg =
        AppUpdaterConfig::new("unbound-ui/unbound-ui", "demo-app", "1.0.0", "demo-updater")
            .with_paths(app_dir, updates_dir.clone(), relaunch_exe)
            .with_install_capability(InstallCapability::WritableUserOrPortable)
            .with_lifecycle_flags(false, true, true)
            .with_auto_download_retry_delays(vec![
                Duration::from_millis(5),
                Duration::from_millis(5),
            ]);
    cfg.target_platform = Some(String::from("linux-x64"));
    cfg.manifest_url_override = Some(manifest_url);
    cfg.app_network_profile_path = Some(tmp.path().join("net-ortho.toml"));

    let rt = Arc::new(AppUpdaterRuntime::with_backend(cfg, Arc::clone(&backend) as _).unwrap());
    let bridge = UpdateSettingsBridge::new(Arc::clone(&rt));

    // auto_check == false：启动不触发自动检查
    assert!(!bridge.maybe_trigger_startup_auto_check());

    // 手动触发检查 -> 命中 2.0.0 自动无缝衔接静默后台下载
    assert!(rt.check_for_updates());
    assert!(wait_until(&entered, Duration::from_secs(5)));

    // 后台下载期间：ADR-0121 静默声量分层
    assert!(bridge.is_background_download());
    assert_eq!(bridge.banner_snapshot(), UpdateBannerSnapshot::Hidden);
    assert!(matches!(
        bridge.badge_snapshot(),
        UpdateStatusBadgeSnapshot::Progress { paused: false, .. }
    ));

    // 放行完成 -> 落盘 staged-meta.json，进入 ReadyToRestart 且放行横幅
    pause_gate.store(false, Ordering::Release);
    assert!(rt.wait_for_idle(Duration::from_secs(5)));
    assert!(!bridge.is_background_download());
    assert!(StagedMeta::file_path(&updates_dir).is_file());
    assert!(PendingUpdateHandoff::file_path(&updates_dir).is_file());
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
            requires_elevation: false,
        }
    );
}

#[test]
fn bounded_retry_backoff_silent_failure_permanent_error_and_manual_retry() {
    let tmp = TempDir::new("bounded-retry");
    let (app_dir, updates_dir, relaunch_exe) = setup_app_dirs(tmp.path());
    let base_url = "https://github.com/unbound-ui/unbound-ui/releases/latest/download";
    let (manifest_url, urls) = pack_release_version(tmp.path(), "2.0.0", base_url);

    // 1. 可恢复网络错误：执行首次 + 2 次可注入短延迟退避（共 3 次尝试），
    // 终态为静默失败（横幅 Hidden、徽标 AvailableDot、设置页保留真实 retry_count=2 与 active_mirror_name）。
    let mut backend = ControlledBackend::new(urls.clone());
    backend.mirror_name = Some(String::from("Mirror Alpha"));
    backend.set_fault(AssetFaultMode::RecoverableNetwork);
    let backend = Arc::new(backend);

    let mut cfg =
        AppUpdaterConfig::new("unbound-ui/unbound-ui", "demo-app", "1.0.0", "demo-updater")
            .with_paths(app_dir.clone(), updates_dir.clone(), relaunch_exe.clone())
            .with_install_capability(InstallCapability::WritableUserOrPortable)
            .with_auto_download(true)
            .with_auto_download_retry_delays(vec![
                Duration::from_millis(5),
                Duration::from_millis(5),
            ]);
    cfg.target_platform = Some(String::from("linux-x64"));
    cfg.manifest_url_override = Some(manifest_url.clone());
    cfg.app_network_profile_path = Some(tmp.path().join("net-retry.toml"));
    cfg.max_concurrent_downloads = 1;

    let rt = Arc::new(AppUpdaterRuntime::with_backend(cfg, Arc::clone(&backend) as _).unwrap());
    let bridge = UpdateSettingsBridge::new(Arc::clone(&rt));
    let mut view_state = SettingsViewState::default();

    assert!(bridge.maybe_trigger_startup_auto_check());
    assert!(rt.wait_for_idle(Duration::from_secs(5)));
    bridge.sync(&mut view_state);

    assert_eq!(
        backend.asset_fetches(),
        3,
        "initial attempt + 2 backoff retries = 3 total attempts"
    );
    assert_eq!(bridge.banner_snapshot(), UpdateBannerSnapshot::Hidden);
    assert_eq!(
        bridge.badge_snapshot(),
        UpdateStatusBadgeSnapshot::AvailableDot {
            target_version: String::from("2.0.0"),
        }
    );
    assert!(matches!(
        view_state.updates_runtime.phase,
        UpdatePhaseState::Failed {
            is_network_related: true,
            retry_count: 2,
            ref active_mirror_name,
            ..
        } if active_mirror_name.as_deref() == Some("Mirror Alpha")
    ));

    // 同会话再次检查同版本不应无限重试
    backend.reset_asset_fetches();
    assert!(rt.check_for_updates());
    assert!(rt.wait_for_idle(Duration::from_secs(5)));
    assert_eq!(backend.asset_fetches(), 0);

    // 用户手动重试：清零抑制并切前台显式下载（恢复网络后成功进入 ReadyToRestart）
    backend.set_fault(AssetFaultMode::None);
    assert!(rt.download_update());
    assert!(rt.wait_for_idle(Duration::from_secs(5)));
    assert_eq!(
        bridge.banner_snapshot(),
        UpdateBannerSnapshot::ReadyToRestart {
            target_version: String::from("2.0.0"),
            requires_elevation: false,
        }
    );

    // 2. 永久错误（签名校验失败）：0 次退避重试（仅 1 次尝试，retry_count == 0）。
    let perm_updates = tmp.path().join("updates-perm");
    fs::create_dir_all(&perm_updates).unwrap();
    let perm_backend = ControlledBackend::new(urls);
    perm_backend.set_fault(AssetFaultMode::PermanentSignature);
    let perm_backend = Arc::new(perm_backend);

    let mut perm_cfg =
        AppUpdaterConfig::new("unbound-ui/unbound-ui", "demo-app", "1.0.0", "demo-updater")
            .with_paths(app_dir, perm_updates, relaunch_exe)
            .with_install_capability(InstallCapability::WritableUserOrPortable)
            .with_auto_download(true)
            .with_auto_download_retry_delays(vec![
                Duration::from_millis(5),
                Duration::from_millis(5),
            ]);
    perm_cfg.target_platform = Some(String::from("linux-x64"));
    perm_cfg.manifest_url_override = Some(manifest_url);
    perm_cfg.app_network_profile_path = Some(tmp.path().join("net-perm.toml"));
    perm_cfg.max_concurrent_downloads = 1;

    let perm_rt = Arc::new(
        AppUpdaterRuntime::with_backend(perm_cfg, Arc::clone(&perm_backend) as _).unwrap(),
    );
    let perm_bridge = UpdateSettingsBridge::new(Arc::clone(&perm_rt));
    let mut perm_view = SettingsViewState::default();

    assert!(perm_bridge.maybe_trigger_startup_auto_check());
    assert!(perm_rt.wait_for_idle(Duration::from_secs(5)));
    perm_bridge.sync(&mut perm_view);

    assert_eq!(
        perm_backend.asset_fetches(),
        1,
        "permanent signature error must not retry"
    );
    assert!(matches!(
        perm_view.updates_runtime.phase,
        UpdatePhaseState::Failed { retry_count: 0, .. }
    ));
}

#[test]
fn shadow_fallback_v1_1_chase_v1_2_fail_cancel_inflight_handoff_and_atomic_upgrade() {
    let tmp = TempDir::new("shadow-fallback");
    let (app_dir, updates_dir, relaunch_exe) = setup_app_dirs(tmp.path());
    let base_url = "https://github.com/unbound-ui/unbound-ui/releases/latest/download";
    let (manifest_url, urls_v11) = pack_release_version(tmp.path(), "1.1.0", base_url);
    let (_, urls_v12) = pack_release_version(tmp.path(), "1.2.0", base_url);

    let pause_gate = Arc::new(AtomicBool::new(false));
    let entered = Arc::new(AtomicBool::new(false));
    let mut backend = ControlledBackend::new(urls_v11);
    backend.pause_gate = Some(Arc::clone(&pause_gate));
    backend.entered_download = Some(Arc::clone(&entered));
    let backend = Arc::new(backend);

    let mut cfg =
        AppUpdaterConfig::new("unbound-ui/unbound-ui", "demo-app", "1.0.0", "demo-updater")
            .with_paths(app_dir, updates_dir.clone(), relaunch_exe)
            .with_install_capability(InstallCapability::WritableUserOrPortable)
            .with_auto_download(true)
            .with_auto_download_retry_delays(vec![Duration::from_millis(5)]);
    cfg.target_platform = Some(String::from("linux-x64"));
    cfg.manifest_url_override = Some(manifest_url);
    cfg.app_network_profile_path = Some(tmp.path().join("net-shadow.toml"));

    let rt = Arc::new(AppUpdaterRuntime::with_backend(cfg, Arc::clone(&backend) as _).unwrap());
    let bridge = UpdateSettingsBridge::new(Arc::clone(&rt));

    // 1. 先自动暂存 v1.1.0 就绪
    assert!(bridge.maybe_trigger_startup_auto_check());
    assert!(rt.wait_for_idle(Duration::from_secs(5)));
    assert_eq!(
        rt.staged_ready().map(|s| s.target_version),
        Some(String::from("1.1.0"))
    );

    // 2. 再次检查命中同版本 1.1.0：直接复用 ReadyToRestart，绝不重复下载
    backend.reset_asset_fetches();
    assert!(rt.check_for_updates());
    assert!(rt.wait_for_idle(Duration::from_secs(5)));
    assert_eq!(backend.asset_fetches(), 0);
    assert_eq!(
        bridge.banner_snapshot(),
        UpdateBannerSnapshot::ReadyToRestart {
            target_version: String::from("1.1.0"),
            requires_elevation: false,
        }
    );

    // 3. 远端升至 1.2.0 且下载失败：无损回退 ReadyToRestart(1.1.0)，且 pending-update.json 仍指向 1.1.0
    backend.swap_urls(urls_v12.clone());
    backend.set_fault(AssetFaultMode::RecoverableNetwork);
    assert!(rt.check_for_updates());
    assert!(rt.wait_for_idle(Duration::from_secs(5)));
    assert_eq!(
        bridge.banner_snapshot(),
        UpdateBannerSnapshot::ReadyToRestart {
            target_version: String::from("1.1.0"),
            requires_elevation: false,
        }
    );
    let pending_after_fail = PendingUpdateHandoff::load_if_present(&updates_dir)
        .unwrap()
        .expect("v1.1.0 handoff must remain intact");
    assert_eq!(pending_after_fail.target_version, "1.1.0");

    // 4. 恢复网络、重置抑制（通过开关重开），在 1.2.0 在途下载时取消：无损回退 ReadyToRestart(1.1.0)
    backend.set_fault(AssetFaultMode::None);
    pause_gate.store(true, Ordering::Release);
    entered.store(false, Ordering::Release);
    rt.update_preferences(UpdateChannel::Stable, true, false, true);
    rt.update_preferences(UpdateChannel::Stable, true, true, true);
    assert!(wait_until(&entered, Duration::from_secs(5)));
    // 追新在途期间横幅维持保底 ReadyToRestart(1.1.0) 不闪烁
    assert_eq!(
        bridge.banner_snapshot(),
        UpdateBannerSnapshot::ReadyToRestart {
            target_version: String::from("1.1.0"),
            requires_elevation: false,
        }
    );
    assert!(rt.cancel_active());
    pause_gate.store(false, Ordering::Release);
    assert!(rt.wait_for_idle(Duration::from_secs(5)));
    assert_eq!(
        bridge.banner_snapshot(),
        UpdateBannerSnapshot::ReadyToRestart {
            target_version: String::from("1.1.0"),
            requires_elevation: false,
        }
    );
    // 取消后同版本 1.2.0 不应被自动检查重拉
    backend.reset_asset_fetches();
    assert!(rt.check_for_updates());
    assert!(rt.wait_for_idle(Duration::from_secs(5)));
    assert_eq!(backend.asset_fetches(), 0);

    // 5. 1.2.0 在途期间触发 on_exit：先取消 1.2.0，再安全交接已就绪的 1.1.0
    pause_gate.store(true, Ordering::Release);
    entered.store(false, Ordering::Release);
    rt.update_preferences(UpdateChannel::Stable, true, false, true);
    rt.update_preferences(UpdateChannel::Stable, true, true, true);
    assert!(wait_until(&entered, Duration::from_secs(5)));
    let exit_plan = rt
        .on_exit()
        .expect("on_exit should succeed")
        .expect("on_exit should launch v1.1.0 handoff");
    assert!(
        exit_plan.args.iter().any(|arg| arg.contains("1.1.0")),
        "expected v1.1.0 handoff args, got: {:?}",
        exit_plan.args
    );
    assert_eq!(backend.launched_plans().len(), 1);

    // 6. 放行 1.2.0 完成：原子切换至 1.2.0 并持锁清理 1.1.0 旧 staging 与 downloads 目录
    pause_gate.store(false, Ordering::Release);
    rt.update_preferences(UpdateChannel::Stable, true, false, true);
    rt.update_preferences(UpdateChannel::Stable, true, true, true);
    assert!(rt.wait_for_idle(Duration::from_secs(5)));
    assert_eq!(
        rt.staged_ready().map(|s| s.target_version),
        Some(String::from("1.2.0"))
    );
    assert_eq!(
        PendingUpdateHandoff::load_if_present(&updates_dir)
            .unwrap()
            .unwrap()
            .target_version,
        "1.2.0"
    );
    assert!(!updates_dir.join("staging").join("1.1.0").exists());
    assert!(!updates_dir.join("downloads").join("1.1.0").exists());
}

#[test]
fn cold_start_hydration_and_pre_handoff_revalidation_cleanup_tampered_staging() {
    let tmp = TempDir::new("hydration-revalidation");
    let (app_dir, updates_dir, relaunch_exe) = setup_app_dirs(tmp.path());
    let base_url = "https://github.com/unbound-ui/unbound-ui/releases/latest/download";
    let (manifest_url, urls) = pack_release_version(tmp.path(), "2.0.0", base_url);

    // 1. 先通过首实例完成 2.0.0 暂存，并伪造一个历史孤儿目录 0.9.0
    let mut cfg1 =
        AppUpdaterConfig::new("unbound-ui/unbound-ui", "demo-app", "1.0.0", "demo-updater")
            .with_paths(app_dir.clone(), updates_dir.clone(), relaunch_exe.clone())
            .with_install_capability(InstallCapability::WritableUserOrPortable);
    cfg1.target_platform = Some(String::from("linux-x64"));
    cfg1.manifest_url_override = Some(manifest_url.clone());
    cfg1.app_network_profile_path = Some(tmp.path().join("net-h1.toml"));

    let rt1 = AppUpdaterRuntime::with_backend(cfg1, Arc::new(ControlledBackend::new(urls.clone())))
        .unwrap();
    assert!(rt1.download_update());
    assert!(rt1.wait_for_idle(Duration::from_secs(5)));
    fs::create_dir_all(updates_dir.join("staging").join("0.9.0")).unwrap();
    fs::create_dir_all(updates_dir.join("downloads").join("0.9.0")).unwrap();
    drop(rt1);

    // 2. 冷启动新实例：自动水合 ReadyToRestart("2.0.0") 并持锁清理 0.9.0 孤儿目录
    let mut cfg2 =
        AppUpdaterConfig::new("unbound-ui/unbound-ui", "demo-app", "1.0.0", "demo-updater")
            .with_paths(app_dir.clone(), updates_dir.clone(), relaunch_exe.clone())
            .with_install_capability(InstallCapability::WritableUserOrPortable);
    cfg2.target_platform = Some(String::from("linux-x64"));
    cfg2.manifest_url_override = Some(manifest_url.clone());
    cfg2.app_network_profile_path = Some(tmp.path().join("net-h2.toml"));

    let backend2 = Arc::new(ControlledBackend::new(urls.clone()));
    let rt2 = AppUpdaterRuntime::with_backend(cfg2, Arc::clone(&backend2) as _).unwrap();
    assert_eq!(
        rt2.staged_ready().map(|s| s.target_version),
        Some(String::from("2.0.0"))
    );
    assert_eq!(
        rt2.banner_snapshot(),
        UpdateBannerSnapshot::ReadyToRestart {
            target_version: String::from("2.0.0"),
            requires_elevation: false,
        }
    );
    assert!(!updates_dir.join("staging").join("0.9.0").exists());
    assert!(!updates_dir.join("downloads").join("0.9.0").exists());

    // 3. 运行期外部截断暂存文件 -> commit_and_restart 复验失败并清理现场，绝不拉起更新器
    let staged_demo_app = updates_dir
        .join("staging")
        .join("2.0.0")
        .join("files")
        .join("demo-app");
    fs::write(&staged_demo_app, b"x").unwrap();
    let restart_err = rt2
        .commit_and_restart()
        .expect_err("tampered staged file must fail pre-handoff revalidation");
    assert!(restart_err.to_string().contains("integrity check"));
    assert!(backend2.launched_plans().is_empty());
    assert!(rt2.staged_ready().is_none());
    assert!(!PendingUpdateHandoff::file_path(&updates_dir).exists());
    assert!(!StagedMeta::file_path(&updates_dir).exists());

    // 4. 重新暂存后运行期删除暂存文件 -> on_exit 安全跳过清理且不崩溃
    assert!(rt2.download_update());
    assert!(rt2.wait_for_idle(Duration::from_secs(5)));
    fs::remove_file(&staged_demo_app).unwrap();
    assert!(rt2.on_exit().unwrap().is_none());
    assert!(backend2.launched_plans().is_empty());
    assert!(!PendingUpdateHandoff::file_path(&updates_dir).exists());

    // 5. 冷启动遇到已损坏/缺失侧车时自动清理回落 Idle
    fs::write(
        PendingUpdateHandoff::file_path(&updates_dir),
        b"{not-valid-json",
    )
    .unwrap();
    let mut cfg3 =
        AppUpdaterConfig::new("unbound-ui/unbound-ui", "demo-app", "1.0.0", "demo-updater")
            .with_paths(app_dir, updates_dir.clone(), relaunch_exe)
            .with_install_capability(InstallCapability::WritableUserOrPortable);
    cfg3.target_platform = Some(String::from("linux-x64"));
    cfg3.manifest_url_override = Some(manifest_url);
    cfg3.app_network_profile_path = Some(tmp.path().join("net-h3.toml"));

    let rt3 =
        AppUpdaterRuntime::with_backend(cfg3, Arc::new(ControlledBackend::new(urls))).unwrap();
    assert!(rt3.staged_ready().is_none());
    assert_eq!(rt3.banner_snapshot(), UpdateBannerSnapshot::Hidden);
    assert!(!PendingUpdateHandoff::file_path(&updates_dir).exists());
}

#[test]
fn cross_process_lock_contention_bg_skips_silently_and_manual_reports_readable_error() {
    let tmp = TempDir::new("lock-contention");
    let (app_dir, updates_dir, relaunch_exe) = setup_app_dirs(tmp.path());
    let base_url = "https://github.com/unbound-ui/unbound-ui/releases/latest/download";
    let (manifest_url, urls) = pack_release_version(tmp.path(), "2.0.0", base_url);

    let mut cfg =
        AppUpdaterConfig::new("unbound-ui/unbound-ui", "demo-app", "1.0.0", "demo-updater")
            .with_paths(app_dir, updates_dir.clone(), relaunch_exe)
            .with_install_capability(InstallCapability::WritableUserOrPortable)
            .with_auto_download(true)
            .with_auto_download_retry_delays(vec![Duration::from_millis(5)]);
    cfg.target_platform = Some(String::from("linux-x64"));
    cfg.manifest_url_override = Some(manifest_url);
    cfg.app_network_profile_path = Some(tmp.path().join("net-lock.toml"));

    let backend = Arc::new(ControlledBackend::new(urls));
    let rt = Arc::new(AppUpdaterRuntime::with_backend(cfg, Arc::clone(&backend) as _).unwrap());
    let bridge = UpdateSettingsBridge::new(Arc::clone(&rt));
    let mut view_state = SettingsViewState::default();

    // 模拟另一实例持有 updates/.updater.lock
    let external_lock = UpdaterProcessLock::try_acquire(&updates_dir).expect("acquire lock");

    // 1. 后台自动下载拿锁失败：静默跳过，不报错、不消耗退避次数，维持 Available
    assert!(bridge.maybe_trigger_startup_auto_check());
    assert!(rt.wait_for_idle(Duration::from_secs(5)));
    assert_eq!(backend.asset_fetches(), 0);
    assert!(matches!(
        bridge.banner_snapshot(),
        UpdateBannerSnapshot::Available { ref target_version, .. } if target_version == "2.0.0"
    ));

    // 2. 用户手动下载拿锁失败：返回清晰可读错误提示
    assert!(rt.download_update());
    assert!(rt.wait_for_idle(Duration::from_secs(5)));
    bridge.sync(&mut view_state);
    assert!(matches!(
        view_state.updates_runtime.phase,
        UpdatePhaseState::Failed { ref summary, .. } if summary.contains("Another instance")
    ));

    // 3. 释放外部锁后手动下载恢复成功
    drop(external_lock);
    assert!(rt.download_update());
    assert!(rt.wait_for_idle(Duration::from_secs(5)));
    assert_eq!(
        bridge.banner_snapshot(),
        UpdateBannerSnapshot::ReadyToRestart {
            target_version: String::from("2.0.0"),
            requires_elevation: false,
        }
    );
}

#[test]
fn dynamic_toggle_channel_switch_interruptible_backoff_reset_and_managed_readonly() {
    let tmp = TempDir::new("dynamic-interactions");
    let (app_dir, updates_dir, relaunch_exe) = setup_app_dirs(tmp.path());
    let base_url = "https://github.com/unbound-ui/unbound-ui/releases/latest/download";
    let (manifest_url, urls) = pack_release_version(tmp.path(), "2.0.0", base_url);

    // 1. 退避等待期间关闭 auto_download：毫秒级唤醒终止，绝不阻塞 wait_for_idle
    let mut backoff_backend = ControlledBackend::new(urls.clone());
    backoff_backend.set_fault(AssetFaultMode::RecoverableNetwork);
    let entered_backoff = Arc::new(AtomicBool::new(false));
    backoff_backend.entered_download = Some(Arc::clone(&entered_backoff));
    let backoff_backend = Arc::new(backoff_backend);

    let mut backoff_cfg =
        AppUpdaterConfig::new("unbound-ui/unbound-ui", "demo-app", "1.0.0", "demo-updater")
            .with_paths(app_dir.clone(), updates_dir.clone(), relaunch_exe.clone())
            .with_install_capability(InstallCapability::WritableUserOrPortable)
            .with_auto_download(true)
            // 故意注入长退避 30s 验证 Condvar 毫秒级可中断
            .with_auto_download_retry_delays(vec![Duration::from_secs(30)]);
    backoff_cfg.target_platform = Some(String::from("linux-x64"));
    backoff_cfg.manifest_url_override = Some(manifest_url.clone());
    backoff_cfg.app_network_profile_path = Some(tmp.path().join("net-backoff.toml"));

    let backoff_rt = Arc::new(
        AppUpdaterRuntime::with_backend(backoff_cfg, Arc::clone(&backoff_backend) as _).unwrap(),
    );
    assert!(backoff_rt.maybe_trigger_startup_auto_check());
    assert!(wait_until(&entered_backoff, Duration::from_secs(5)));
    // 稍等工作线程进入退避等待后关闭 auto_download
    thread::sleep(Duration::from_millis(20));
    let started = Instant::now();
    backoff_rt.update_preferences(UpdateChannel::Stable, true, false, true);
    assert!(backoff_rt.wait_for_idle(Duration::from_secs(2)));
    assert!(
        started.elapsed() < Duration::from_secs(2),
        "backoff Condvar must interrupt in milliseconds"
    );

    // 2. 在 Available 态开启 auto_download 立即拉起后台下载；关闭 auto_download 不打断手动下载
    let pause_gate = Arc::new(AtomicBool::new(true));
    let entered_manual = Arc::new(AtomicBool::new(false));
    let mut dyn_backend = ControlledBackend::new(urls.clone());
    dyn_backend.pause_gate = Some(Arc::clone(&pause_gate));
    dyn_backend.entered_download = Some(Arc::clone(&entered_manual));
    let dyn_backend = Arc::new(dyn_backend);

    let mut dyn_cfg =
        AppUpdaterConfig::new("unbound-ui/unbound-ui", "demo-app", "1.0.0", "demo-updater")
            .with_paths(app_dir.clone(), updates_dir.clone(), relaunch_exe.clone())
            .with_install_capability(InstallCapability::WritableUserOrPortable)
            .with_auto_download(false);
    dyn_cfg.target_platform = Some(String::from("linux-x64"));
    dyn_cfg.manifest_url_override = Some(manifest_url.clone());
    dyn_cfg.app_network_profile_path = Some(tmp.path().join("net-dyn.toml"));

    let dyn_rt =
        Arc::new(AppUpdaterRuntime::with_backend(dyn_cfg, Arc::clone(&dyn_backend) as _).unwrap());
    let dyn_bridge = UpdateSettingsBridge::new(Arc::clone(&dyn_rt));
    let mut store = SettingsStore::new();
    let mut view_state = SettingsViewState::default();

    // 手动下载在途时关闭 auto_download（或先开再关）：绝不打断手动下载
    assert!(dyn_rt.download_update());
    assert!(wait_until(&entered_manual, Duration::from_secs(5)));
    dyn_rt.update_preferences(UpdateChannel::Stable, true, true, true);
    dyn_rt.update_preferences(UpdateChannel::Stable, true, false, true);
    pause_gate.store(false, Ordering::Release);
    assert!(dyn_rt.wait_for_idle(Duration::from_secs(5)));
    assert_eq!(
        dyn_bridge.banner_snapshot(),
        UpdateBannerSnapshot::ReadyToRestart {
            target_version: String::from("2.0.0"),
            requires_elevation: false,
        }
    );

    // 3. 切换渠道：失效并清理旧通道 pending-update.json / staged-meta.json / staging 并归位 Idle
    dyn_rt.update_preferences(UpdateChannel::Preview, true, false, true);
    assert!(dyn_rt.staged_ready().is_none());
    assert!(!PendingUpdateHandoff::file_path(&updates_dir).exists());
    assert!(!StagedMeta::file_path(&updates_dir).exists());
    assert_eq!(dyn_bridge.banner_snapshot(), UpdateBannerSnapshot::Hidden);

    // 4. 在 Available 态通过事件开启 auto_download 立即自动下载
    assert!(dyn_rt.check_for_updates());
    assert!(dyn_rt.wait_for_idle(Duration::from_secs(5)));
    assert!(matches!(
        dyn_bridge.banner_snapshot(),
        UpdateBannerSnapshot::Available { .. }
    ));
    assert_eq!(
        dyn_bridge.handle_event(
            &SettingsEvent::UpdateSettingsChanged {
                channel: UpdateChannel::Preview,
                auto_check: true,
                auto_download: true,
                apply_on_exit: false,
            },
            &mut store,
            &mut view_state,
        ),
        BridgeEventOutcome::Handled
    );
    assert!(dyn_rt.wait_for_idle(Duration::from_secs(5)));
    assert_eq!(
        dyn_bridge.banner_snapshot(),
        UpdateBannerSnapshot::ReadyToRestart {
            target_version: String::from("2.0.0"),
            requires_elevation: false,
        }
    );

    // 5. ResetRequested(Updates) / ResetAllConfirmed 同步回推默认偏好至 AppUpdaterRuntime
    assert_eq!(
        dyn_bridge.handle_event(
            &SettingsEvent::ResetRequested(Some(BuiltinSettingsModule::Updates)),
            &mut store,
            &mut view_state,
        ),
        BridgeEventOutcome::Handled
    );
    assert_eq!(view_state.updates_runtime.channel, UpdateChannel::Stable);
    assert!(view_state.updates_runtime.auto_check);
    assert!(!view_state.updates_runtime.auto_download);
    assert!(view_state.updates_runtime.apply_on_exit);

    // 再次改成非默认后走 ResetAllConfirmed
    dyn_bridge.handle_event(
        &SettingsEvent::UpdateSettingsChanged {
            channel: UpdateChannel::Preview,
            auto_check: false,
            auto_download: true,
            apply_on_exit: false,
        },
        &mut store,
        &mut view_state,
    );
    assert_eq!(
        dyn_bridge.handle_event(
            &SettingsEvent::ResetAllConfirmed,
            &mut store,
            &mut view_state,
        ),
        BridgeEventOutcome::Handled
    );
    assert_eq!(view_state.updates_runtime.channel, UpdateChannel::Stable);
    assert!(view_state.updates_runtime.auto_check);
    assert!(!view_state.updates_runtime.auto_download);
    assert!(view_state.updates_runtime.apply_on_exit);

    // 6. ManagedReadOnly 硬门控：即使 auto_download == true 也绝不自动下载或交接
    let ro_updates = tmp.path().join("updates-ro");
    fs::create_dir_all(&ro_updates).unwrap();
    let ro_backend = Arc::new(ControlledBackend::new(urls));
    let mut ro_cfg =
        AppUpdaterConfig::new("unbound-ui/unbound-ui", "demo-app", "1.0.0", "demo-updater")
            .with_paths(app_dir, ro_updates, relaunch_exe)
            .with_install_capability(InstallCapability::ManagedReadOnly)
            .with_lifecycle_flags(true, true, true);
    ro_cfg.target_platform = Some(String::from("linux-x64"));
    ro_cfg.manifest_url_override = Some(manifest_url);
    ro_cfg.app_network_profile_path = Some(tmp.path().join("net-ro.toml"));

    let ro_rt = AppUpdaterRuntime::with_backend(ro_cfg, Arc::clone(&ro_backend) as _).unwrap();
    assert!(ro_rt.maybe_trigger_startup_auto_check());
    assert!(ro_rt.wait_for_idle(Duration::from_secs(5)));
    assert_eq!(ro_backend.asset_fetches(), 0);
    assert!(ro_rt.commit_and_restart().is_err());
    assert!(ro_rt.on_exit().unwrap().is_none());
}

#[test]
fn p1_1_lock_contended_skips_destructive_cleanup_on_startup_handoff_and_channel_switch() {
    let tmp = TempDir::new("p1-1-lock-contended-cleanup");
    let (app_dir, updates_dir, relaunch_exe) = setup_app_dirs(tmp.path());
    let base_url = "https://github.com/unbound-ui/unbound-ui/releases/latest/download";
    let (manifest_url, urls_v11) = pack_release_version(tmp.path(), "1.1.0", base_url);

    let make_cfg = |profile_name: &str| {
        let mut cfg =
            AppUpdaterConfig::new("unbound-ui/unbound-ui", "demo-app", "1.0.0", "demo-updater")
                .with_paths(app_dir.clone(), updates_dir.clone(), relaunch_exe.clone())
                .with_install_capability(InstallCapability::WritableUserOrPortable)
                .with_lifecycle_flags(true, true, true);
        cfg.target_platform = Some(String::from("linux-x64"));
        cfg.manifest_url_override = Some(manifest_url.clone());
        cfg.app_network_profile_path = Some(tmp.path().join(profile_name));
        cfg
    };

    // 1. 先完整暂存 v1.1.0
    let backend = Arc::new(ControlledBackend::new(urls_v11));
    let rt_setup =
        AppUpdaterRuntime::with_backend(make_cfg("net-setup.toml"), Arc::clone(&backend) as _)
            .unwrap();
    assert!(rt_setup.maybe_trigger_startup_auto_check());
    assert!(rt_setup.wait_for_idle(Duration::from_secs(5)));

    let pending_path = PendingUpdateHandoff::file_path(&updates_dir);
    let meta_path = StagedMeta::file_path(&updates_dir);
    let staging_v11 = updates_dir.join("staging").join("1.1.0");
    assert!(pending_path.is_file());
    assert!(meta_path.is_file());
    assert!(staging_v11.is_dir());

    // 2. 模拟另一实例正处于写入窗口：pending-update.json 已覆写为 1.2.0 而 staged-meta.json 仍为 1.1.0，
    //    同时另一实例持有 updates/.updater.lock。
    let mut handoff = PendingUpdateHandoff::load_if_present(&updates_dir)
        .unwrap()
        .expect("v1.1.0 handoff must exist");
    handoff.target_version = String::from("1.2.0");
    handoff.persist_atomic(&updates_dir).unwrap();
    let external_lock = UpdaterProcessLock::try_acquire(&updates_dir).expect("acquire lock");

    // 3. 实例 B 冷启动水合：拿锁失败仅只读校验，绝不删除磁盘暂存文件。
    let rt_b =
        AppUpdaterRuntime::with_backend(make_cfg("net-b.toml"), Arc::clone(&backend) as _).unwrap();
    assert!(rt_b.staged_ready().is_none());
    assert!(
        pending_path.is_file(),
        "startup must not delete pending-update.json while locked"
    );
    assert!(
        meta_path.is_file(),
        "startup must not delete staged-meta.json while locked"
    );
    assert!(
        staging_v11.is_dir(),
        "startup must not delete staging dir while locked"
    );

    // 4. 实例 B commit_and_restart：拿锁失败报错避让，绝不删除磁盘暂存文件。
    let commit_err = rt_b.commit_and_restart().unwrap_err();
    assert!(
        commit_err
            .to_string()
            .contains("another instance holds the updater lock"),
        "unexpected error: {commit_err}"
    );
    assert!(pending_path.is_file());
    assert!(meta_path.is_file());
    assert!(staging_v11.is_dir());

    // 5. 实例 B on_exit：拿锁失败安全跳过，绝不删除磁盘暂存文件。
    assert!(rt_b.on_exit().unwrap().is_none());
    assert!(pending_path.is_file());
    assert!(meta_path.is_file());
    assert!(staging_v11.is_dir());

    // 6. 实例 B 切换渠道：拿锁失败静默跳过清理，绝不删除磁盘暂存文件。
    rt_b.update_preferences(UpdateChannel::Preview, true, false, true);
    assert!(pending_path.is_file());
    assert!(meta_path.is_file());
    assert!(staging_v11.is_dir());

    // 7. 释放外部锁后，再次冷启动或切渠道即可正常持锁清理失效暂存。
    drop(external_lock);
    let _rt_after =
        AppUpdaterRuntime::with_backend(make_cfg("net-after.toml"), Arc::clone(&backend) as _)
            .unwrap();
    assert!(!pending_path.exists());
    assert!(!meta_path.exists());
}

#[test]
fn p1_2_staged_meta_write_failure_atomically_rolls_back_pending_handoff_v1_1() {
    let tmp = TempDir::new("p1-2-meta-rollback");
    let (app_dir, updates_dir, relaunch_exe) = setup_app_dirs(tmp.path());
    let base_url = "https://github.com/unbound-ui/unbound-ui/releases/latest/download";
    let (manifest_url, urls_v11) = pack_release_version(tmp.path(), "1.1.0", base_url);
    let (_, urls_v12) = pack_release_version(tmp.path(), "1.2.0", base_url);

    let backend = Arc::new(ControlledBackend::new(urls_v11));
    let mut cfg =
        AppUpdaterConfig::new("unbound-ui/unbound-ui", "demo-app", "1.0.0", "demo-updater")
            .with_paths(app_dir, updates_dir.clone(), relaunch_exe)
            .with_install_capability(InstallCapability::WritableUserOrPortable)
            .with_lifecycle_flags(true, true, true)
            .with_auto_download_retry_delays(vec![Duration::from_millis(5)]);
    cfg.target_platform = Some(String::from("linux-x64"));
    cfg.manifest_url_override = Some(manifest_url);
    cfg.app_network_profile_path = Some(tmp.path().join("net-p1-2.toml"));

    let rt = Arc::new(AppUpdaterRuntime::with_backend(cfg, Arc::clone(&backend) as _).unwrap());
    let bridge = UpdateSettingsBridge::new(Arc::clone(&rt));

    // 1. 先完整暂存 v1.1.0 并确认就绪
    assert!(rt.maybe_trigger_startup_auto_check());
    assert!(rt.wait_for_idle(Duration::from_secs(5)));
    assert_eq!(
        rt.staged_ready()
            .as_ref()
            .map(|s| s.target_version.as_str()),
        Some("1.1.0")
    );
    assert_eq!(
        PendingUpdateHandoff::load_if_present(&updates_dir)
            .unwrap()
            .expect("v1.1.0 handoff must exist")
            .target_version,
        "1.1.0"
    );

    // 2. 注入 staged-meta.json 落盘失败，切换远端至 v1.2.0 触发后台追新
    backend.set_fail_staged_meta_write(true);
    backend.swap_urls(urls_v12);
    assert!(rt.check_for_updates());
    // 同步验证 P2-4：已有 staged_ready(v1.1) 时 Checking 态横幅不闪烁隐藏
    assert_eq!(
        bridge.banner_snapshot(),
        UpdateBannerSnapshot::ReadyToRestart {
            target_version: String::from("1.1.0"),
            requires_elevation: false,
        }
    );
    assert!(rt.wait_for_idle(Duration::from_secs(5)));

    // 3. 验证内存与磁盘 100% 一致回滚到 v1.1.0，且失败的 staging/1.2.0 已清理
    assert_eq!(
        rt.staged_ready()
            .as_ref()
            .map(|s| s.target_version.as_str()),
        Some("1.1.0")
    );
    assert_eq!(
        bridge.banner_snapshot(),
        UpdateBannerSnapshot::ReadyToRestart {
            target_version: String::from("1.1.0"),
            requires_elevation: false,
        }
    );
    assert_eq!(
        PendingUpdateHandoff::load_if_present(&updates_dir)
            .unwrap()
            .expect("v1.1.0 handoff must remain intact")
            .target_version,
        "1.1.0",
        "pending-update.json must be atomically rolled back to v1.1.0"
    );
    assert_eq!(
        StagedMeta::load_strict(&updates_dir)
            .unwrap()
            .target_version,
        "1.1.0"
    );
    assert!(!updates_dir.join("staging").join("1.2.0").exists());

    // 4. 随后执行 commit_and_restart，同源 5 步复验必须无损通过并交接 v1.1.0
    let plan = rt.commit_and_restart().expect("commit_and_restart v1.1.0");
    assert!(
        plan.args.iter().any(|arg| arg.contains("1.1.0")),
        "expected v1.1.0 handoff args, got: {:?}",
        plan.args
    );
    assert_eq!(backend.launched_plans().len(), 1);
}

#[test]
fn p1_3_channel_switch_cancels_active_manual_download_and_cleans_orphans() {
    let tmp = TempDir::new("p1-3-channel-switch-manual");
    let (app_dir, updates_dir, relaunch_exe) = setup_app_dirs(tmp.path());
    let base_url = "https://github.com/unbound-ui/unbound-ui/releases/latest/download";
    let (manifest_url, urls) = pack_release_version(tmp.path(), "2.0.0", base_url);

    // 预先放置历史孤儿目录
    let orphan_staging = updates_dir.join("staging").join("0.9.0");
    let orphan_downloads = updates_dir.join("downloads").join("0.9.0");
    fs::create_dir_all(&orphan_staging).unwrap();
    fs::create_dir_all(&orphan_downloads).unwrap();

    let pause_gate = Arc::new(AtomicBool::new(true));
    let entered_manual = Arc::new(AtomicBool::new(false));
    let mut backend = ControlledBackend::new(urls);
    backend.pause_gate = Some(Arc::clone(&pause_gate));
    backend.entered_download = Some(Arc::clone(&entered_manual));
    let backend = Arc::new(backend);

    let mut cfg =
        AppUpdaterConfig::new("unbound-ui/unbound-ui", "demo-app", "1.0.0", "demo-updater")
            .with_paths(app_dir, updates_dir.clone(), relaunch_exe)
            .with_install_capability(InstallCapability::WritableUserOrPortable)
            .with_auto_download(false);
    cfg.target_platform = Some(String::from("linux-x64"));
    cfg.manifest_url_override = Some(manifest_url);
    cfg.app_network_profile_path = Some(tmp.path().join("net-p1-3.toml"));

    let rt = Arc::new(AppUpdaterRuntime::with_backend(cfg, Arc::clone(&backend) as _).unwrap());
    let bridge = UpdateSettingsBridge::new(Arc::clone(&rt));
    let mut view_state = SettingsViewState::default();

    // 1. 启动手动下载并确认其已进入下载阶段持有 .updater.lock
    assert!(rt.download_update());
    assert!(wait_until(&entered_manual, Duration::from_secs(5)));

    // 2. 在手动下载在途期间切换更新渠道：必须取消手动下载、等待锁释放并持锁清理孤儿目录
    rt.update_preferences(UpdateChannel::Preview, true, false, true);
    assert!(rt.wait_for_idle(Duration::from_secs(2)));
    assert!(
        !orphan_staging.exists(),
        "orphan staging dir must be cleaned"
    );
    assert!(
        !orphan_downloads.exists(),
        "orphan downloads dir must be cleaned"
    );

    // 3. 确认旧手动下载回调未覆盖 Idle 状态
    bridge.sync(&mut view_state);
    assert_eq!(view_state.updates_runtime.channel, UpdateChannel::Preview);
    assert_eq!(view_state.updates_runtime.phase, UpdatePhaseState::Idle);
    assert_eq!(bridge.banner_snapshot(), UpdateBannerSnapshot::Hidden);
}

#[test]
fn p1_4_stale_worker_exit_never_overwrites_new_download_generation_and_declarative_reset_syncs() {
    let tmp = TempDir::new("p1-4-stale-gen");
    let (app_dir, updates_dir, relaunch_exe) = setup_app_dirs(tmp.path());
    let base_url = "https://github.com/unbound-ui/unbound-ui/releases/latest/download";
    let (manifest_url, urls) = pack_release_version(tmp.path(), "2.0.0", base_url);

    let entered_first_attempt = Arc::new(AtomicBool::new(false));
    let pause_gate = Arc::new(AtomicBool::new(false));
    let mut backend = ControlledBackend::new(urls);
    backend.set_fault(AssetFaultMode::RecoverableNetwork);
    backend.entered_download = Some(Arc::clone(&entered_first_attempt));
    backend.pause_gate = Some(Arc::clone(&pause_gate));
    let backend = Arc::new(backend);

    let mut cfg =
        AppUpdaterConfig::new("unbound-ui/unbound-ui", "demo-app", "1.0.0", "demo-updater")
            .with_paths(app_dir, updates_dir, relaunch_exe)
            .with_install_capability(InstallCapability::WritableUserOrPortable)
            .with_auto_download(true)
            // 注入长退避让旧 worker 停在 Condvar 等待区
            .with_auto_download_retry_delays(vec![Duration::from_secs(30)]);
    cfg.target_platform = Some(String::from("linux-x64"));
    cfg.manifest_url_override = Some(manifest_url);
    cfg.app_network_profile_path = Some(tmp.path().join("net-p1-4.toml"));

    let rt = Arc::new(AppUpdaterRuntime::with_backend(cfg, Arc::clone(&backend) as _).unwrap());
    let bridge = UpdateSettingsBridge::new(Arc::clone(&rt));
    let mut store = SettingsStore::new();
    let mut view_state = SettingsViewState::default();

    // 1. 触发后台自动下载，首次网络失败后进入退避等待
    assert!(rt.maybe_trigger_startup_auto_check());
    assert!(wait_until(&entered_first_attempt, Duration::from_secs(5)));
    // 等旧 worker 退出 coordinator 进入退避等待态（coordinator.is_busy() 变为 false）
    let wait_deadline = Instant::now() + Duration::from_secs(2);
    while rt.coordinator().is_busy() && Instant::now() < wait_deadline {
        thread::sleep(Duration::from_millis(2));
    }
    assert!(!rt.coordinator().is_busy());

    // 2. 切换为正常下载并卡住新下载进度，同时立刻关闭 auto_download 并紧接着启动手动下载（新代际 worker）
    backend.set_fault(AssetFaultMode::None);
    entered_first_attempt.store(false, Ordering::Release);
    pause_gate.store(true, Ordering::Release);
    rt.update_preferences(UpdateChannel::Stable, true, false, true);
    assert!(rt.download_update());
    assert!(wait_until(&entered_first_attempt, Duration::from_secs(5)));

    // 给旧退避线程充足时间完成退出路径，确认新下载的 Downloading 态未被覆盖为 Cancelled/Available
    thread::sleep(Duration::from_millis(30));
    bridge.sync(&mut view_state);
    assert!(
        matches!(
            view_state.updates_runtime.phase,
            UpdatePhaseState::Downloading { .. }
        ),
        "stale worker exit must not overwrite active manual download phase, got {:?}",
        view_state.updates_runtime.phase
    );

    // 3. 放行新手动下载，顺利完成至 ReadyToRestart
    pause_gate.store(false, Ordering::Release);
    assert!(rt.wait_for_idle(Duration::from_secs(5)));
    assert_eq!(
        bridge.banner_snapshot(),
        UpdateBannerSnapshot::ReadyToRestart {
            target_version: String::from("2.0.0"),
            requires_elevation: false,
        }
    );

    // 4. 顺带验证 P2-3：DeclarativeItemResetRequested("updates.auto_download") 回推至 AppUpdaterRuntime
    bridge.handle_event(
        &SettingsEvent::UpdateSettingsChanged {
            channel: UpdateChannel::Stable,
            auto_check: true,
            auto_download: true,
            apply_on_exit: true,
        },
        &mut store,
        &mut view_state,
    );
    assert!(view_state.updates_runtime.auto_download);
    assert_eq!(
        bridge.handle_event(
            &SettingsEvent::DeclarativeItemResetRequested(String::from("updates.auto_download")),
            &mut store,
            &mut view_state,
        ),
        BridgeEventOutcome::Handled
    );
    assert!(!view_state.updates_runtime.auto_download);
}
