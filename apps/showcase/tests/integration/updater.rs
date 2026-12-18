//! Showcase 真实自更新闭环与组件沙箱严格隔离集成测试。
//!
//! 通过确定性离线 [`UpdaterBackend`] 接缝验证：
//! - 设置注册表已包含全部 7 大内置模块（含 `Network` 与 `Updates`），且彻底清理旧占位项 `showcase_custom.auto_updates`；
//! - 主壳层 `GalleryApp` 真实更新闭环：检查更新 -> 可用阶段仅投影克制 `UpdateStatusBadge`（不出横幅）-> 从设置中心发起下载 -> 就绪阶段投影 `UpdateBanner` -> `on_app_exit` 幂等延迟交接；
//! - `Components` 页更新沙箱（`UpdateBanner` / `UpdateStatusBadge` 预览旋钮）与主壳层真实更新状态 100% 物理隔离、互不污染；
//! - Linux 托盘主题图标与 `.desktop` 桌面入口统一对齐 `unbound-ui`。

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use showcase::pages::settings::build_showcase_settings_registry;
use showcase::shell::{GalleryApp, Interaction};
use showcase::state::TrayIconMode;
use showcase::target::{self, Target};
use showcase::tray::build_showcase_icon_source;
use showcase::updater::{
    SHOWCASE_APP_NAME, SHOWCASE_EXTERNAL_UPDATER_BIN, SHOWCASE_RELEASE_REPO, ShowcaseUpdater,
    UpdateBadgeTooltipLabels, update_hint_tooltip_text,
};
use unbound_app::AppRuntime;
use unbound_math::Vec2;
use unbound_platform::{TrayIconSource, TrayStatus};
use unbound_settings::{
    BuiltinSettingsModule, SettingsEvent, SettingsModuleId, UpdateChannel, UpdatePhaseState,
};
use unbound_updater_core::{PackManifestOptions, pack_manifest};
use unbound_updater_ui::{
    AppUpdaterConfig, ArtifactFetcher, DetectedSystemProxy, DownloadChunkCallback,
    ExternalUpdaterLaunchPlan, HttpDownloadResponse, InstallCapability, MirrorLatencyBand,
    MirrorProbeResult, ProcessLauncher, SharedNetworkProfile, UpdaterBackend, UpdaterError,
    UpdaterResult, UrlMirrorRule,
};
use unbound_widgets::{
    UpdateBannerState, UpdateStatusBadgeState, WidgetCatalogId, update_banner_primary_node,
};

static SHOWCASE_UPDATER_TEST_SEQ: AtomicU64 = AtomicU64::new(0);

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(label: &str) -> Self {
        let seq = SHOWCASE_UPDATER_TEST_SEQ.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "showcase-updater-{label}-{}-{seq}",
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
        Ok(Some(4242))
    }
}

struct StubBackend {
    urls: BTreeMap<String, Vec<u8>>,
    launched: Arc<Mutex<Vec<ExternalUpdaterLaunchPlan>>>,
}

impl UpdaterBackend for StubBackend {
    fn build_fetcher(
        &self,
        _profile: &SharedNetworkProfile,
        _user_agent: &str,
    ) -> UpdaterResult<Arc<dyn ArtifactFetcher>> {
        Ok(Arc::new(MemoryFetcher {
            urls: self.urls.clone(),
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
            latency_ms: Some(32),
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
        Ok(String::from("Reachable via stub (HTTP 200, 12 ms)"))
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
        Ok(String::new())
    }

    fn process_launcher(&self) -> Arc<dyn ProcessLauncher> {
        Arc::new(RecordingLauncher {
            launched: Arc::clone(&self.launched),
        })
    }
}

fn build_test_updater(
    temp: &TempDir,
    target_version: &str,
    auto_check: bool,
) -> (ShowcaseUpdater, Arc<Mutex<Vec<ExternalUpdaterLaunchPlan>>>) {
    let app_dir = temp.path().join("app");
    let updates_dir = temp.path().join("updates");
    let pkg_src_dir = temp.path().join("pkg-src");
    let pack_out_dir = temp.path().join("pack-out");
    fs::create_dir_all(&app_dir).unwrap();
    fs::create_dir_all(&updates_dir).unwrap();
    fs::create_dir_all(&pkg_src_dir).unwrap();
    fs::create_dir_all(&pack_out_dir).unwrap();

    let exe_name = if cfg!(windows) {
        "showcase.exe"
    } else {
        "showcase"
    };
    let relaunch_exe = app_dir.join(exe_name);
    fs::write(&relaunch_exe, b"old-showcase-binary").unwrap();
    fs::write(
        app_dir.join(SHOWCASE_EXTERNAL_UPDATER_BIN),
        b"fake-showcase-updater-binary",
    )
    .unwrap();

    fs::write(pkg_src_dir.join(exe_name), b"new-showcase-binary-v9.9.0").unwrap();
    let platform = "linux-x64";
    let tag_name = format!("v{target_version}");
    let base_url =
        format!("https://github.com/{SHOWCASE_RELEASE_REPO}/releases/download/{tag_name}");
    let manifest_name = format!("update-manifest-{platform}.json");
    let out_manifest = pack_out_dir.join(&manifest_name);
    let _pack_report = pack_manifest(&PackManifestOptions {
        root_dir: pkg_src_dir,
        version: target_version.to_owned(),
        channel: String::from("stable"),
        platform: platform.to_owned(),
        asset_base_url: base_url.clone(),
        published_at: Some(String::from("2026-12-11T00:00:00Z")),
        immutable_components: Vec::new(),
        delta_targets: Vec::new(),
        prev_manifests: Vec::new(),
        prev_dirs: Vec::new(),
        patch_threshold: 0.70,
        compression: String::from("none"),
        out_dir: pack_out_dir.clone(),
        out_manifest: out_manifest.clone(),
        full_package: Some(unbound_updater_core::FullPackage {
            url: format!("{base_url}/showcase-{platform}.tar.gz"),
            sha256: unbound_updater_core::sha256_hex(b"full-showcase-pkg"),
            size: 4096,
            compression: String::from("tar.gz"),
        }),
    })
    .expect("pack test release manifest");

    let mut urls = BTreeMap::new();
    let releases_json = format!(
        r#"[{{"tag_name":"{tag_name}","draft":false,"prerelease":false,"assets":[{{"name":"{manifest_name}","browser_download_url":"{base_url}/{manifest_name}","size":256}}]}}]"#
    );
    urls.insert(
        format!("https://api.github.com/repos/{SHOWCASE_RELEASE_REPO}/releases?per_page=20"),
        releases_json.into_bytes(),
    );
    for entry in fs::read_dir(&pack_out_dir).unwrap() {
        let entry = entry.unwrap();
        let path = entry.path();
        if path.is_file() {
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            urls.insert(format!("{base_url}/{name}"), fs::read(&path).unwrap());
        }
    }

    let launched = Arc::new(Mutex::new(Vec::new()));
    let backend = Arc::new(StubBackend {
        urls,
        launched: Arc::clone(&launched),
    });

    let mut config = AppUpdaterConfig::new(
        SHOWCASE_RELEASE_REPO,
        SHOWCASE_APP_NAME,
        "0.1.0",
        SHOWCASE_EXTERNAL_UPDATER_BIN,
    )
    .with_paths(app_dir, updates_dir, relaunch_exe)
    .with_install_capability(InstallCapability::WritableUserOrPortable)
    .with_lifecycle_flags(auto_check, false, true);
    config.target_platform = Some(platform.to_owned());
    config.app_network_profile_path = Some(temp.path().join("network-profile.toml"));

    let updater =
        ShowcaseUpdater::with_backend(config, backend).expect("create test ShowcaseUpdater");
    (updater, launched)
}

#[test]
fn settings_registry_exposes_seven_builtin_modules_and_removes_placeholder_auto_updates() {
    let registry = build_showcase_settings_registry();
    let modules = registry.modules();
    assert!(
        modules.len() >= 8,
        "expected 7 builtin modules + 1 showcase custom module, got {}",
        modules.len()
    );
    assert!(
        modules
            .iter()
            .any(|m| m.id == SettingsModuleId::Builtin(BuiltinSettingsModule::Network)),
        "Network builtin module must be present"
    );
    assert!(
        modules
            .iter()
            .any(|m| m.id == SettingsModuleId::Builtin(BuiltinSettingsModule::Updates)),
        "Updates builtin module must be present"
    );
    let has_legacy_placeholder = modules
        .iter()
        .flat_map(|m| m.items.iter())
        .any(|item| item.item_id == "showcase_custom.auto_updates");
    assert!(
        !has_legacy_placeholder,
        "legacy showcase_custom.auto_updates placeholder must be removed"
    );
}

#[test]
fn live_updater_check_download_banner_badge_and_on_exit_handoff() {
    let temp = TempDir::new("live-loop");
    let (updater, launched) = build_test_updater(&temp, "9.9.0", false);

    let mut app = GalleryApp::new();
    app.set_updater(updater);

    // 1. 触发真实更新检查
    {
        let (store, view_state, _) = app.state.settings_controller.parts_mut();
        let _ = app.updater.handle_settings_event(
            &SettingsEvent::UpdateCheckRequested,
            store,
            view_state,
        );
    }
    assert!(
        app.updater.runtime().wait_for_idle(Duration::from_secs(5)),
        "check_for_updates worker should settle"
    );
    let _ = app
        .updater
        .sync_to_settings(app.state.settings_controller.view_state_mut());

    assert!(matches!(
        app.state
            .settings_controller
            .view_state()
            .updates_runtime
            .phase,
        UpdatePhaseState::Available {
            ref target_version,
            ..
        } if target_version == "9.9.0"
    ));
    // 「仅发现可用更新」阶段必须保持克制（ADR-0121）：不插入全宽横幅，
    // 只留侧边栏小圆点，并把目标版本号交给悬停 Tooltip 展示。
    assert!(
        app.updater.active_banner_state().is_none(),
        "Available phase must not raise the full-width banner"
    );
    assert_eq!(
        app.updater.available_version_tag().as_deref(),
        Some("v9.9.0"),
        "tooltip version tag must reuse the banner version formatting"
    );
    assert_eq!(
        update_hint_tooltip_text(
            app.updater.available_version_tag().as_deref(),
            "update available",
            "update status",
        ),
        "v9.9.0 · update available"
    );
    assert_eq!(
        update_hint_tooltip_text(None, "update available", "update status"),
        "update status",
        "non-available phases must fall back to the generic tooltip"
    );
    assert_eq!(
        app.updater.active_badge_state(0.0),
        UpdateStatusBadgeState::AvailableDot
    );

    // 2. 重建主壳层场景：可用更新阶段只有 UpdateStatusBadge 进入命中区，横幅不得出现
    app.rebuild((1280.0, 800.0), Interaction::default());
    let banner_root = target::id(Target::ShellUpdateBanner);
    let primary_node = update_banner_primary_node(banner_root);
    let badge_node = target::id(Target::ShellUpdateBadge);
    assert!(
        !app.regions.iter().any(|r| r.node == primary_node),
        "quiet available phase must not lay out banner action buttons"
    );
    assert!(
        app.regions.iter().any(|r| r.node == badge_node),
        "global UpdateStatusBadge must be hittable"
    );

    // 3. 用户从设置中心发起下载后，横幅才接管「需要行动」的阶段
    {
        let (store, view_state, _) = app.state.settings_controller.parts_mut();
        let _ = app.updater.handle_settings_event(
            &SettingsEvent::UpdateDownloadRequested,
            store,
            view_state,
        );
    }
    assert!(
        app.updater.runtime().wait_for_idle(Duration::from_secs(5)),
        "download_update worker should settle"
    );
    assert!(
        app.updater
            .sync_to_settings(app.state.settings_controller.view_state_mut())
    );

    assert!(matches!(
        app.state
            .settings_controller
            .view_state()
            .updates_runtime
            .phase,
        UpdatePhaseState::ReadyToRestart {
            ref target_version,
            ..
        } if target_version == "9.9.0"
    ));
    assert!(matches!(
        app.updater.active_banner_state(),
        Some(UpdateBannerState::ReadyToRestart { ref version }) if version == "v9.9.0"
    ));
    assert_eq!(
        app.updater.active_badge_state(0.0),
        UpdateStatusBadgeState::ReadyToRestart
    );
    assert!(
        app.updater.available_version_tag().is_none(),
        "quiet hint version must clear once the phase leaves Available"
    );

    // 4. 应用退出时触发延迟交接（且第二次调用保持幂等，不重复拉起）
    let first_exit = app.on_app_exit().expect("on_app_exit should succeed");
    assert!(
        first_exit.is_some(),
        "on_app_exit should launch external updater when update is staged"
    );
    assert_eq!(launched.lock().unwrap().len(), 1);

    let second_exit = app
        .on_app_exit()
        .expect("second on_app_exit should be idempotent");
    assert!(second_exit.is_none());
    assert_eq!(launched.lock().unwrap().len(), 1);
}

#[test]
fn live_updater_strictly_isolated_from_components_update_sandbox() {
    let temp = TempDir::new("sandbox-isolation");
    let (updater, _launched) = build_test_updater(&temp, "9.9.0", false);

    let mut app = GalleryApp::new();
    app.set_updater(updater);

    // 1. 在 Components 页更新沙箱修改旋钮与点击交互，不得污染真实更新器状态
    app.state.active_page = showcase::pages::PageId::Components;
    app.state.active_component = Some(WidgetCatalogId::Banner);
    let knobs_before = app.state.knobs.clone();
    assert_eq!(
        app.state
            .settings_controller
            .view_state()
            .updates_runtime
            .phase,
        UpdatePhaseState::Idle
    );
    assert!(app.updater.active_banner_state().is_none());

    // 模拟在 UpdateBanner 沙箱页调整状态旋钮（card 0, knob 0 -> Failed = 3.0）
    let mut rt = AppRuntime::new(app, Vec2::new(1280.0, 800.0));
    rt.application_mut()
        .state
        .set_knob(showcase::pages::PageId::Components, 0, 3, 3.0);
    assert_ne!(rt.application().state.knobs, knobs_before);
    assert_eq!(
        rt.application()
            .state
            .settings_controller
            .view_state()
            .updates_runtime
            .phase,
        UpdatePhaseState::Idle,
        "mutating Components update_sandbox knobs must not pollute live updater state"
    );
    assert!(rt.application().updater.active_banner_state().is_none());

    // 2. 反方向：真实更新器发现新版本，不得污染 Components 更新沙箱的旋钮状态
    let sandbox_knobs_snapshot = rt.application().state.knobs.clone();
    {
        let app_mut = rt.application_mut();
        {
            let (store, view_state, _) = app_mut.state.settings_controller.parts_mut();
            let _ = app_mut.updater.handle_settings_event(
                &SettingsEvent::UpdateCheckRequested,
                store,
                view_state,
            );
        }
        assert!(
            app_mut
                .updater
                .runtime()
                .wait_for_idle(Duration::from_secs(5))
        );
        let _ = app_mut
            .updater
            .sync_to_settings(app_mut.state.settings_controller.view_state_mut());
    }
    assert!(matches!(
        rt.application()
            .state
            .settings_controller
            .view_state()
            .updates_runtime
            .phase,
        UpdatePhaseState::Available { .. }
    ));
    assert_eq!(
        rt.application().state.knobs,
        sandbox_knobs_snapshot,
        "live updater transitions must not mutate Components update_sandbox state"
    );
}

#[test]
fn linux_tray_theme_icon_and_desktop_entry_align_with_unbound_ui() {
    let icon = build_showcase_icon_source(TrayIconMode::ThemeName, TrayStatus::Active);
    assert_eq!(icon, TrayIconSource::theme_name("unbound-ui"));

    let desktop_path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("assets")
        .join("unbound-ui-showcase.desktop");
    let desktop_content =
        fs::read_to_string(&desktop_path).expect("read unbound-ui-showcase.desktop");
    assert!(desktop_content.contains("Icon=unbound-ui"));
    assert!(desktop_content.contains("Exec=showcase"));
}

fn stage_update_to_ready_to_restart(app: &mut GalleryApp) {
    {
        let (store, vs, _) = app.state.settings_controller.parts_mut();
        let _ = app
            .updater
            .handle_settings_event(&SettingsEvent::UpdateCheckRequested, store, vs);
    }
    assert!(
        app.updater.runtime().wait_for_idle(Duration::from_secs(5)),
        "check_for_updates worker should settle"
    );
    let _ = app
        .updater
        .sync_to_settings(app.state.settings_controller.view_state_mut());
    assert!(matches!(
        app.state
            .settings_controller
            .view_state()
            .updates_runtime
            .phase,
        UpdatePhaseState::Available { .. }
    ));

    {
        let (store, vs, _) = app.state.settings_controller.parts_mut();
        let _ =
            app.updater
                .handle_settings_event(&SettingsEvent::UpdateDownloadRequested, store, vs);
    }
    assert!(
        app.updater.runtime().wait_for_idle(Duration::from_secs(5)),
        "download_update worker should settle"
    );
    let _ = app
        .updater
        .sync_to_settings(app.state.settings_controller.view_state_mut());
    assert!(matches!(
        app.state
            .settings_controller
            .view_state()
            .updates_runtime
            .phase,
        UpdatePhaseState::ReadyToRestart { .. }
    ));
}

#[test]
fn showcase_updater_restart_entrypoints_enqueue_exit_app_and_multi_window_gallery_runs_on_app_exit()
{
    use std::sync::Arc;
    use unbound_app::prelude::{
        AppEvent, AppRuntime, MockTrayBackend, MultiWindowCoordinator, Vec2, WindowCommand,
        WindowConfig, WindowId,
    };

    // 1. 设置页更新「立即重启」（BridgeHostAction::RequestAppExitAfterHandoff）后置位幂等标记，
    //    随后的 on_app_exit 钩子不得重复拉起第二个外部更新器。
    let temp_settings = TempDir::new("settings-restart-exit-app");
    let (updater_settings, launched_settings) = build_test_updater(&temp_settings, "9.9.1", false);
    let mut app_settings = GalleryApp::new();
    app_settings.set_updater(updater_settings);
    stage_update_to_ready_to_restart(&mut app_settings);

    let mut rt_settings = AppRuntime::with_tray_backend(
        app_settings,
        Vec2::new(1280.0, 820.0),
        Arc::new(MockTrayBackend::new()),
    );
    rt_settings.application_mut().state.active_page = showcase::pages::PageId::Settings;
    let _ = rt_settings.frame(0.0);
    let restart_outcome = {
        let app = rt_settings.application_mut();
        let (store, vs, _) = app.state.settings_controller.parts_mut();
        app.updater
            .handle_settings_event(&SettingsEvent::UpdateRestartNowRequested, store, vs)
    };
    assert!(matches!(
        restart_outcome,
        unbound_updater_ui::BridgeEventOutcome::HostAction(
            unbound_updater_ui::BridgeHostAction::RequestAppExitAfterHandoff(_)
        )
    ));
    assert_eq!(launched_settings.lock().unwrap().len(), 1);
    rt_settings.invoke_on_app_exit();
    assert_eq!(launched_settings.lock().unwrap().len(), 1);

    // 2. 横幅「立即重启」（BannerActionOutcome::RequestAppExit）在真实点击路径下发出 ExitApp。
    let temp_banner = TempDir::new("banner-restart-exit-app");
    let (updater_banner, launched_banner) = build_test_updater(&temp_banner, "9.9.2", false);
    let mut app_banner = GalleryApp::new();
    app_banner.set_updater(updater_banner);
    stage_update_to_ready_to_restart(&mut app_banner);

    let mut rt_banner = AppRuntime::with_tray_backend(
        app_banner,
        Vec2::new(1280.0, 820.0),
        Arc::new(MockTrayBackend::new()),
    );
    let _ = rt_banner.frame(0.0);
    let banner_primary_node = update_banner_primary_node(target::id(Target::ShellUpdateBanner));
    let _ = rt_banner.dispatch(AppEvent::Click {
        node: banner_primary_node,
        pos: Vec2::new(640.0, 64.0),
        count: 1,
    });
    let banner_cmds = rt_banner.drain_window_commands();
    assert!(
        banner_cmds.contains(&WindowCommand::ExitApp),
        "update banner Restart Now must enqueue WindowCommand::ExitApp"
    );
    assert!(
        !banner_cmds.contains(&WindowCommand::Close),
        "update banner Restart Now must not enqueue single-window WindowCommand::Close"
    );
    assert_eq!(launched_banner.lock().unwrap().len(), 1);

    // 3. 多窗口 ShowcaseWindowApp::Gallery 在协调器收到 ExitApp 时，经 Application::on_app_exit
    //    接通 apply_on_exit 延迟更新交接并关闭全部窗口。
    let temp_mw = TempDir::new("mw-gallery-on-app-exit");
    let (updater_mw, launched_mw) = build_test_updater(&temp_mw, "9.9.3", true);
    let mut gallery = GalleryApp::new();
    gallery.set_updater(updater_mw);
    stage_update_to_ready_to_restart(&mut gallery);

    let mut primary_opt = Some(gallery);
    let primary_cfg = WindowConfig::default().with_title("Showcase Primary");
    let mut coord = MultiWindowCoordinator::new(
        primary_cfg.clone(),
        move |_: WindowId, _cfg: &WindowConfig| {
            let app = primary_opt.take().expect("primary gallery app");
            showcase::runtime_app::ShowcaseWindowApp::Gallery(Box::new(app))
        },
    );
    let main_id = WindowId(1);
    coord.register_headless_window(main_id, primary_cfg);
    assert_eq!(launched_mw.lock().unwrap().len(), 0);

    coord
        .registry_mut()
        .get_mut(main_id)
        .expect("main")
        .runtime
        .exit_app();
    let closed = coord.route_window_commands(main_id);
    assert_eq!(closed, vec![main_id]);
    assert!(coord.registry().is_empty());
    assert_eq!(
        launched_mw.lock().unwrap().len(),
        1,
        "multi-window ShowcaseWindowApp::Gallery must trigger apply_on_exit handoff via on_app_exit"
    );
}

struct ControlledAutoDownloadFetcher {
    urls: BTreeMap<String, Vec<u8>>,
    pause_gate: Option<Arc<AtomicBool>>,
    entered_download: Option<Arc<AtomicBool>>,
    fail_asset_downloads: bool,
}

impl ArtifactFetcher for ControlledAutoDownloadFetcher {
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
        let Some(bytes) = self.urls.get(url) else {
            return Err(UpdaterError::network(
                format!("404 not found: {url}"),
                Some(404),
            ));
        };

        let is_metadata = url.ends_with(".json") || url.contains("/releases?");
        if !is_metadata {
            if self.fail_asset_downloads {
                return Err(UpdaterError::network(
                    format!("simulated transient network failure for {url}"),
                    Some(503),
                ));
            }
            if let Some(cb) = on_chunk.as_mut() {
                let half = (bytes.len() as u64 / 2).max(1);
                cb(half, Some(bytes.len() as u64), None);
            }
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
        }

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

struct ControlledAutoDownloadBackend {
    urls: BTreeMap<String, Vec<u8>>,
    launched: Arc<Mutex<Vec<ExternalUpdaterLaunchPlan>>>,
    pause_gate: Option<Arc<AtomicBool>>,
    entered_download: Option<Arc<AtomicBool>>,
    fail_asset_downloads: bool,
}

impl UpdaterBackend for ControlledAutoDownloadBackend {
    fn build_fetcher(
        &self,
        _profile: &SharedNetworkProfile,
        _user_agent: &str,
    ) -> UpdaterResult<Arc<dyn ArtifactFetcher>> {
        Ok(Arc::new(ControlledAutoDownloadFetcher {
            urls: self.urls.clone(),
            pause_gate: self.pause_gate.clone(),
            entered_download: self.entered_download.clone(),
            fail_asset_downloads: self.fail_asset_downloads,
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
            latency_ms: Some(28),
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
        Ok(String::from("Reachable via stub (HTTP 200, 12 ms)"))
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
        Ok(String::new())
    }

    fn process_launcher(&self) -> Arc<dyn ProcessLauncher> {
        Arc::new(RecordingLauncher {
            launched: Arc::clone(&self.launched),
        })
    }
}

fn build_controlled_auto_download_updater(
    temp: &TempDir,
    target_version: &str,
    auto_check: bool,
    auto_download: bool,
    pause_gate: Option<Arc<AtomicBool>>,
    entered_download: Option<Arc<AtomicBool>>,
    fail_asset_downloads: bool,
) -> (ShowcaseUpdater, Arc<Mutex<Vec<ExternalUpdaterLaunchPlan>>>) {
    let app_dir = temp.path().join("app");
    let updates_dir = temp.path().join("updates");
    let pkg_src_dir = temp.path().join("pkg-src");
    let pack_out_dir = temp.path().join("pack-out");
    fs::create_dir_all(&app_dir).unwrap();
    fs::create_dir_all(&updates_dir).unwrap();
    fs::create_dir_all(&pkg_src_dir).unwrap();
    fs::create_dir_all(&pack_out_dir).unwrap();

    let exe_name = if cfg!(windows) {
        "showcase.exe"
    } else {
        "showcase"
    };
    let relaunch_exe = app_dir.join(exe_name);
    fs::write(&relaunch_exe, b"old-showcase-binary").unwrap();
    fs::write(
        app_dir.join(SHOWCASE_EXTERNAL_UPDATER_BIN),
        b"fake-showcase-updater-binary",
    )
    .unwrap();
    fs::write(
        pkg_src_dir.join(exe_name),
        format!("new-showcase-binary-v{target_version}").as_bytes(),
    )
    .unwrap();

    let platform = "linux-x64";
    let tag_name = format!("v{target_version}");
    let base_url =
        format!("https://github.com/{SHOWCASE_RELEASE_REPO}/releases/download/{tag_name}");
    let manifest_name = format!("update-manifest-{platform}.json");
    let out_manifest = pack_out_dir.join(&manifest_name);
    let _pack_report = pack_manifest(&PackManifestOptions {
        root_dir: pkg_src_dir,
        version: target_version.to_owned(),
        channel: String::from("stable"),
        platform: platform.to_owned(),
        asset_base_url: base_url.clone(),
        published_at: Some(String::from("2026-12-18T00:00:00Z")),
        immutable_components: Vec::new(),
        delta_targets: Vec::new(),
        prev_manifests: Vec::new(),
        prev_dirs: Vec::new(),
        patch_threshold: 0.70,
        compression: String::from("none"),
        out_dir: pack_out_dir.clone(),
        out_manifest,
        full_package: Some(unbound_updater_core::FullPackage {
            url: format!("{base_url}/showcase-{platform}.tar.gz"),
            sha256: unbound_updater_core::sha256_hex(b"full-showcase-pkg"),
            size: 4096,
            compression: String::from("tar.gz"),
        }),
    })
    .expect("pack test release manifest");

    let mut urls = BTreeMap::new();
    let releases_json = format!(
        r#"[{{"tag_name":"{tag_name}","draft":false,"prerelease":false,"assets":[{{"name":"{manifest_name}","browser_download_url":"{base_url}/{manifest_name}","size":256}}]}}]"#
    );
    urls.insert(
        format!("https://api.github.com/repos/{SHOWCASE_RELEASE_REPO}/releases?per_page=20"),
        releases_json.into_bytes(),
    );
    for entry in fs::read_dir(&pack_out_dir).unwrap() {
        let entry = entry.unwrap();
        let path = entry.path();
        if path.is_file() {
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            urls.insert(format!("{base_url}/{name}"), fs::read(&path).unwrap());
        }
    }

    let launched = Arc::new(Mutex::new(Vec::new()));
    let backend = Arc::new(ControlledAutoDownloadBackend {
        urls,
        launched: Arc::clone(&launched),
        pause_gate,
        entered_download,
        fail_asset_downloads,
    });

    let mut config = AppUpdaterConfig::new(
        SHOWCASE_RELEASE_REPO,
        SHOWCASE_APP_NAME,
        "0.1.0",
        SHOWCASE_EXTERNAL_UPDATER_BIN,
    )
    .with_paths(app_dir, updates_dir, relaunch_exe)
    .with_install_capability(InstallCapability::WritableUserOrPortable)
    .with_lifecycle_flags(auto_check, auto_download, true)
    .with_auto_download_retry_delays(vec![Duration::from_millis(1)]);
    config.target_platform = Some(platform.to_owned());
    config.app_network_profile_path = Some(temp.path().join("network-profile.toml"));

    let updater =
        ShowcaseUpdater::with_backend(config, backend).expect("create controlled ShowcaseUpdater");
    (updater, launched)
}

const TEST_BADGE_TOOLTIP_LABELS: UpdateBadgeTooltipLabels<'static> = UpdateBadgeTooltipLabels {
    available: "Update available — click to review",
    downloading_background: "Downloading update in background — click to review",
    downloading_manual: "Downloading update — click to review",
    ready_to_restart: "Update ready — click to restart",
    generic: "Update status — click to review",
};

#[test]
fn default_config_disables_auto_download_and_stays_available_until_user_acts() {
    assert!(
        !ShowcaseUpdater::default_config().auto_download,
        "ShowcaseUpdater::default_config() must default auto_download to false"
    );

    let temp = TempDir::new("default-auto-download-off");
    let (updater, _launched) =
        build_controlled_auto_download_updater(&temp, "9.10.0", false, false, None, None, false);

    let mut app = GalleryApp::new();
    app.set_updater(updater);

    assert!(
        !app.state
            .settings_controller
            .view_state()
            .updates_runtime
            .auto_download,
        "synced Updates view state must start with auto_download == false"
    );

    {
        let (store, view_state, _) = app.state.settings_controller.parts_mut();
        let _ = app.updater.handle_settings_event(
            &SettingsEvent::UpdateCheckRequested,
            store,
            view_state,
        );
    }
    assert!(
        app.updater.runtime().wait_for_idle(Duration::from_secs(5)),
        "check_for_updates should settle"
    );
    let _ = app
        .updater
        .sync_to_settings(app.state.settings_controller.view_state_mut());

    assert!(matches!(
        app.state
            .settings_controller
            .view_state()
            .updates_runtime
            .phase,
        UpdatePhaseState::Available {
            ref target_version,
            ..
        } if target_version == "9.10.0"
    ));
    assert!(!app.updater.is_background_download());
    assert!(app.updater.active_banner_state().is_none());
    assert_eq!(
        app.updater.active_badge_state(0.0),
        UpdateStatusBadgeState::AvailableDot
    );
}

#[test]
fn background_auto_download_suppresses_banner_shows_progress_badge_tooltip_and_promotes_ready_banner()
 {
    let temp = TempDir::new("bg-autodl-layering");
    let pause_gate = Arc::new(AtomicBool::new(true));
    let entered_download = Arc::new(AtomicBool::new(false));
    let (updater, _launched) = build_controlled_auto_download_updater(
        &temp,
        "9.11.0",
        false,
        true,
        Some(Arc::clone(&pause_gate)),
        Some(Arc::clone(&entered_download)),
        false,
    );

    let mut app = GalleryApp::new();
    app.set_updater(updater);

    // 1. 触发检查，命中新版本后因 auto_download == true 自动进入后台静默下载
    {
        let (store, view_state, _) = app.state.settings_controller.parts_mut();
        let _ = app.updater.handle_settings_event(
            &SettingsEvent::UpdateCheckRequested,
            store,
            view_state,
        );
    }

    let deadline = Instant::now() + Duration::from_secs(5);
    while !entered_download.load(Ordering::Acquire) && Instant::now() < deadline {
        thread::sleep(Duration::from_millis(5));
    }
    assert!(
        entered_download.load(Ordering::Acquire),
        "auto_download should enter background asset download"
    );
    let _ = app
        .updater
        .sync_to_settings(app.state.settings_controller.view_state_mut());

    // 2. ADR-0121 后台自动下载分层断言：横幅必须隐藏，侧栏展示轻量 Progress 徽标与版本+百分比 Tooltip
    assert!(
        app.updater.is_background_download(),
        "runtime should report active background auto-download"
    );
    assert!(
        app.updater.active_banner_state().is_none(),
        "ADR-0121: background auto-download must suppress the full-width banner"
    );
    assert!(matches!(
        app.updater.active_badge_state(0.25),
        UpdateStatusBadgeState::Downloading { .. }
    ));

    let tooltip = app.updater.badge_tooltip_text(
        &app.state
            .settings_controller
            .view_state()
            .updates_runtime
            .phase,
        TEST_BADGE_TOOLTIP_LABELS,
    );
    assert!(
        tooltip.contains("v9.11.0"),
        "background progress tooltip must include version tag, got: {tooltip}"
    );
    assert!(
        tooltip.contains(TEST_BADGE_TOOLTIP_LABELS.downloading_background),
        "background progress tooltip must use background download label, got: {tooltip}"
    );
    assert!(
        tooltip.contains('%'),
        "background progress tooltip must include download percentage, got: {tooltip}"
    );

    // 3. 重建壳层场景：仅侧栏徽标进入命中区，横幅主按钮不得出现
    app.rebuild((1280.0, 800.0), Interaction::default());
    let banner_primary_node = update_banner_primary_node(target::id(Target::ShellUpdateBanner));
    let badge_node = target::id(Target::ShellUpdateBadge);
    assert!(
        !app.regions.iter().any(|r| r.node == banner_primary_node),
        "background auto-download must not lay out full-width banner action buttons"
    );
    assert!(
        app.regions.iter().any(|r| r.node == badge_node),
        "sidebar UpdateStatusBadge must remain hittable during background auto-download"
    );

    // 4. 放行下载直至 ReadyToRestart：全宽横幅与成功色徽标同时放行
    pause_gate.store(false, Ordering::Release);
    assert!(
        app.updater.runtime().wait_for_idle(Duration::from_secs(5)),
        "background auto-download should finish staging"
    );
    let _ = app
        .updater
        .sync_to_settings(app.state.settings_controller.view_state_mut());

    assert!(matches!(
        app.state
            .settings_controller
            .view_state()
            .updates_runtime
            .phase,
        UpdatePhaseState::ReadyToRestart {
            ref target_version,
            ..
        } if target_version == "9.11.0"
    ));
    assert!(matches!(
        app.updater.active_banner_state(),
        Some(UpdateBannerState::ReadyToRestart { ref version }) if version == "v9.11.0"
    ));
    assert_eq!(
        app.updater.active_badge_state(0.0),
        UpdateStatusBadgeState::ReadyToRestart
    );
    let ready_tooltip = app.updater.badge_tooltip_text(
        &app.state
            .settings_controller
            .view_state()
            .updates_runtime
            .phase,
        TEST_BADGE_TOOLTIP_LABELS,
    );
    assert_eq!(ready_tooltip, "v9.11.0 · Update ready — click to restart");
}

#[test]
fn background_auto_download_silent_failure_downgrades_badge_to_available_dot_with_version_tooltip()
{
    let temp = TempDir::new("bg-autodl-silent-fail");
    let (updater, _launched) =
        build_controlled_auto_download_updater(&temp, "9.12.0", false, true, None, None, true);

    let mut app = GalleryApp::new();
    app.set_updater(updater);

    {
        let (store, view_state, _) = app.state.settings_controller.parts_mut();
        let _ = app.updater.handle_settings_event(
            &SettingsEvent::UpdateCheckRequested,
            store,
            view_state,
        );
    }
    assert!(
        app.updater.runtime().wait_for_idle(Duration::from_secs(5)),
        "background auto-download retries should settle"
    );
    let _ = app
        .updater
        .sync_to_settings(app.state.settings_controller.view_state_mut());

    // 静默失败：不弹全宽错误横幅，侧栏降级回克制的 AvailableDot（绝非红点 Failed），Tooltip 仍展示版本号
    assert!(
        app.updater.active_banner_state().is_none(),
        "silent background auto-download failure must keep banner hidden"
    );
    assert_eq!(
        app.updater.active_badge_state(0.0),
        UpdateStatusBadgeState::AvailableDot,
        "silent background failure must downgrade badge to AvailableDot instead of Failed"
    );
    assert_eq!(
        app.updater.available_version_tag().as_deref(),
        Some("v9.12.0"),
        "downgraded AvailableDot must preserve target version tag for tooltip"
    );
    let tooltip = app.updater.badge_tooltip_text(
        &app.state
            .settings_controller
            .view_state()
            .updates_runtime
            .phase,
        TEST_BADGE_TOOLTIP_LABELS,
    );
    assert_eq!(tooltip, "v9.12.0 · Update available — click to review");
}

#[test]
fn auto_download_dynamic_toggle_and_settings_reset_sync_runtime_preferences() {
    let temp = TempDir::new("bg-autodl-toggle-reset");
    let (updater, _launched) =
        build_controlled_auto_download_updater(&temp, "9.13.0", false, false, None, None, false);

    let mut app = GalleryApp::new();
    app.set_updater(updater);

    // 1. auto_download == false 时检查仅停留在 Available
    {
        let (store, view_state, _) = app.state.settings_controller.parts_mut();
        let _ = app.updater.handle_settings_event(
            &SettingsEvent::UpdateCheckRequested,
            store,
            view_state,
        );
    }
    assert!(app.updater.runtime().wait_for_idle(Duration::from_secs(5)));
    let _ = app
        .updater
        .sync_to_settings(app.state.settings_controller.view_state_mut());
    assert!(matches!(
        app.state
            .settings_controller
            .view_state()
            .updates_runtime
            .phase,
        UpdatePhaseState::Available {
            ref target_version,
            ..
        } if target_version == "9.13.0"
    ));

    // 2. 在 Available 态动态开启 auto_download -> 立即拉起后台自动下载并推进至 ReadyToRestart
    {
        let (store, view_state, _) = app.state.settings_controller.parts_mut();
        let _ = app.updater.handle_settings_event(
            &SettingsEvent::UpdateSettingsChanged {
                channel: UpdateChannel::Stable,
                auto_check: false,
                auto_download: true,
                apply_on_exit: true,
            },
            store,
            view_state,
        );
    }
    assert!(
        app.updater.runtime().wait_for_idle(Duration::from_secs(5)),
        "enabling auto_download from Available should auto-stage update"
    );
    let _ = app
        .updater
        .sync_to_settings(app.state.settings_controller.view_state_mut());
    assert!(
        app.state
            .settings_controller
            .view_state()
            .updates_runtime
            .auto_download
    );
    assert!(matches!(
        app.state
            .settings_controller
            .view_state()
            .updates_runtime
            .phase,
        UpdatePhaseState::ReadyToRestart {
            ref target_version,
            ..
        } if target_version == "9.13.0"
    ));

    // 3. 触发 Updates 模块重置：auto_download 同步复位回 false 并回推至运行时
    {
        let (store, view_state, _) = app.state.settings_controller.parts_mut();
        let _ = app.updater.handle_settings_event(
            &SettingsEvent::ResetRequested(Some(BuiltinSettingsModule::Updates)),
            store,
            view_state,
        );
    }
    let _ = app
        .updater
        .sync_to_settings(app.state.settings_controller.view_state_mut());
    assert!(
        !app.state
            .settings_controller
            .view_state()
            .updates_runtime
            .auto_download,
        "resetting Updates module must sync auto_download == false back to runtime"
    );
}
