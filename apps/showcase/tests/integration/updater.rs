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
use std::time::Duration;

use showcase::pages::settings::build_showcase_settings_registry;
use showcase::shell::{GalleryApp, Interaction};
use showcase::state::TrayIconMode;
use showcase::target::{self, Target};
use showcase::tray::build_showcase_icon_source;
use showcase::updater::{
    SHOWCASE_APP_NAME, SHOWCASE_EXTERNAL_UPDATER_BIN, SHOWCASE_RELEASE_REPO, ShowcaseUpdater,
    update_hint_tooltip_text,
};
use unbound_app::AppRuntime;
use unbound_math::Vec2;
use unbound_platform::{TrayIconSource, TrayStatus};
use unbound_settings::{BuiltinSettingsModule, SettingsEvent, SettingsModuleId, UpdatePhaseState};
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
    let base_url = format!("https://github.com/{SHOWCASE_RELEASE_REPO}/releases/latest/download");
    let out_manifest = pack_out_dir.join(format!("update-manifest-{platform}.json"));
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
    .with_lifecycle_flags(auto_check, true);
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
        app.state.settings_controller.view_state().updates_runtime.phase,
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
        app.state.settings_controller.view_state().updates_runtime.phase,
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
