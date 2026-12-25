//! 单窗与多窗运行器按单窗粒度宿主能力装配与控制面边界集成测试（Spec #2910 / #2917）。
//!
//! 覆盖：
//! 1. 单窗 `WindowedRunOptions` / `WindowedRunner` 显式宿主装配：尊重 `decorations`、
//!    `BareSurface` 跳过默认图标/桌面预热/托管拖拽 HUD/跨窗停靠，以及 `platform_file_drop`
//!    与 `external_drag_hud` 独立解耦；
//! 2. 多窗纯多屏 `BareSurface` 与混合拓扑（`BareSurface` 主窗 + `DesktopApp` 次窗/独立调试窗）
//!    的按单窗粒度能力装配；
//! 3. `allow_headless_routing` 与 `ControlPlanePolicy::Disabled` 在单窗/多窗无头宿主下的
//!    零监听强制拦截与启动/停机生命周期校验。

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use unbound_app::control_plane_types::ControlPlanePolicy;
use unbound_app::devtools_window::{devtools_window_config, devtools_window_host_capabilities};
use unbound_app::host_capabilities::{HostCapabilities, HostProfile};
use unbound_app::launch::{LaunchMode, LaunchOptions};
use unbound_app::multi_window::{MultiWindowConfig, MultiWindowFactory};
use unbound_app::testing::VirtualDesktopHarness;
use unbound_app::window_runner::{WindowedRunOptions, WindowedRunner};
use unbound_app::{AppContext, AppEvent, Application, DirtyFlags, EventOutcome, ViewBuilder};
use unbound_platform::{WindowConfig, WindowId};

struct DummyHostApp;

impl Application for DummyHostApp {
    type State = ();

    fn init(&mut self, _ctx: &mut AppContext) {}

    fn reduce(
        &mut self,
        _state: &mut Self::State,
        _event: AppEvent,
        _ctx: &mut AppContext,
    ) -> EventOutcome {
        EventOutcome::new(DirtyFlags::NONE)
    }

    fn view(&mut self, _state: &Self::State, _ui: &mut ViewBuilder<'_>) {}
}

struct PureBareFactory;

impl MultiWindowFactory<DummyHostApp> for PureBareFactory {
    fn create(&mut self, _id: WindowId, _config: &WindowConfig) -> DummyHostApp {
        DummyHostApp
    }
}

struct HybridMultiWindowFactory;

impl MultiWindowFactory<DummyHostApp> for HybridMultiWindowFactory {
    fn create(&mut self, _id: WindowId, _config: &WindowConfig) -> DummyHostApp {
        DummyHostApp
    }

    fn host_capabilities(&self, _id: WindowId, config: &WindowConfig) -> Option<HostCapabilities> {
        if config.title == "Desktop Inspector" {
            Some(HostCapabilities::desktop_app())
        } else {
            None
        }
    }
}

#[test]
fn single_window_options_preserve_decorations_and_apply_host_capabilities() {
    let bare_decorated = WindowConfig {
        title: "Bare Decorated".to_owned(),
        decorations: true,
        enable_file_drop: true,
        enable_a11y: true,
        ..WindowConfig::default()
    };
    let bare_opts = WindowedRunOptions::new(HostProfile::BareSurface, bare_decorated, DummyHostApp);
    let resolved_bare = bare_opts.resolve_window_config();
    assert!(
        resolved_bare.decorations,
        "BareSurface must respect caller decorations=true"
    );
    assert!(
        !resolved_bare.enable_file_drop,
        "BareSurface must disable platform file drop"
    );
    assert!(
        !resolved_bare.enable_a11y,
        "BareSurface must disable platform a11y"
    );
    assert!(!bare_opts.should_run_desktop_startup_warmup());

    let desktop_decorated = WindowConfig {
        title: "Desktop Decorated".to_owned(),
        decorations: true,
        ..WindowConfig::default()
    };
    let desktop_opts =
        WindowedRunOptions::new(HostProfile::DesktopApp, desktop_decorated, DummyHostApp);
    let resolved_desktop = desktop_opts.resolve_window_config();
    assert!(
        resolved_desktop.decorations,
        "DesktopApp must respect caller decorations=true without unconditional override"
    );
    assert!(resolved_desktop.enable_file_drop);
    assert!(resolved_desktop.enable_a11y);
    assert!(desktop_opts.should_run_desktop_startup_warmup());

    let borderless_cfg = WindowConfig {
        title: "Custom Chrome".to_owned(),
        decorations: false,
        ..WindowConfig::default()
    };
    let borderless_opts =
        WindowedRunOptions::new(HostProfile::DesktopApp, borderless_cfg, DummyHostApp);
    assert!(
        !borderless_opts.resolve_window_config().decorations,
        "Explicit decorations=false must remain false"
    );

    // 单调合取：调用方显式关闭 file_drop/a11y 时，DesktopApp 不得强行重开。
    let caller_opted_out = WindowConfig::default()
        .with_file_drop(false)
        .with_a11y(false);
    let applied_opted_out =
        HostCapabilities::desktop_app().apply_to_window_config(caller_opted_out);
    assert!(!applied_opted_out.enable_file_drop);
    assert!(!applied_opted_out.enable_a11y);
}

#[test]
fn single_window_runner_bare_surface_disables_icon_hud_docking_and_decouples_file_drop() {
    let bare_cfg = WindowConfig::default();
    let bare_runner = WindowedRunner::with_host_capabilities(
        DummyHostApp,
        &bare_cfg,
        HostCapabilities::bare_surface(),
    );
    assert_eq!(bare_runner.host_profile(), HostProfile::BareSurface);
    assert!(
        !bare_runner.has_app_icon(),
        "BareSurface must not inject framework default icon"
    );
    assert!(!bare_runner.host_capabilities().external_drag_hud);
    assert!(!bare_runner.host_capabilities().cross_window_docking);
    assert!(
        !bare_runner.runtime().runtime_accepts_dock_drop(),
        "BareSurface runtime must not accept cross-window dock drops"
    );

    let desktop_runner = WindowedRunner::with_host_capabilities(
        DummyHostApp,
        &bare_cfg,
        HostCapabilities::desktop_app(),
    );
    assert_eq!(desktop_runner.host_profile(), HostProfile::DesktopApp);
    assert!(desktop_runner.has_app_icon());
    assert!(desktop_runner.runtime().runtime_accepts_dock_drop());

    // 独立解耦：开启平台文件拖放但禁用托管外部拖拽 HUD。
    let decoupled_caps = HostCapabilities::bare_surface()
        .with_platform_file_drop(true)
        .with_external_drag_hud(false);
    let decoupled_cfg = decoupled_caps.apply_to_window_config(WindowConfig {
        enable_file_drop: true,
        decorations: true,
        ..WindowConfig::default()
    });
    assert!(decoupled_cfg.enable_file_drop);
    assert!(decoupled_cfg.decorations);
    let decoupled_runner =
        WindowedRunner::with_host_capabilities(DummyHostApp, &decoupled_cfg, decoupled_caps);
    assert!(decoupled_runner.host_capabilities().platform_file_drop);
    assert!(!decoupled_runner.host_capabilities().external_drag_hud);
}

#[test]
fn headless_routing_and_control_plane_policy_obey_host_capabilities() {
    let headless_launch = LaunchOptions {
        mode: LaunchMode::HeadlessUi,
        ctl: true,
        ..LaunchOptions::default()
    };

    let bare_default_single = WindowedRunOptions::new(
        HostProfile::BareSurface,
        WindowConfig::default(),
        DummyHostApp,
    );
    assert!(
        bare_default_single.should_route_headless(headless_launch),
        "BareSurface default preserves allow_headless_routing=true"
    );

    let strict_bare_caps = HostCapabilities::bare_surface()
        .with_allow_headless_routing(false)
        .with_control_plane_policy(ControlPlanePolicy::Disabled);

    let bare_single = WindowedRunOptions::with_capabilities(
        strict_bare_caps,
        WindowConfig::default(),
        DummyHostApp,
    );
    assert!(
        !bare_single.should_route_headless(headless_launch),
        "BareSurface with allow_headless_routing=false must refuse headless routing"
    );

    let desktop_single = WindowedRunOptions::new(
        HostProfile::DesktopApp,
        WindowConfig::default(),
        DummyHostApp,
    );
    assert!(desktop_single.should_route_headless(headless_launch));

    let bare_multi = MultiWindowConfig::<DummyHostApp>::with_host_capabilities(
        strict_bare_caps,
        WindowConfig::default(),
    );
    assert!(!bare_multi.should_route_headless(headless_launch));
    assert!(!bare_multi.should_run_desktop_startup_warmup());
    assert!(bare_multi.resolve_primary_window_config().decorations);

    let desktop_multi = MultiWindowConfig::<DummyHostApp>::with_host(
        HostProfile::DesktopApp,
        WindowConfig::default(),
    );
    assert!(desktop_multi.should_route_headless(headless_launch));
    assert!(desktop_multi.should_run_desktop_startup_warmup());

    #[cfg(feature = "control-plane")]
    {
        let bare_ctl = bare_single.resolve_control_plane_config(headless_launch);
        assert_eq!(bare_ctl.policy, ControlPlanePolicy::Disabled);
        assert!(
            !bare_ctl.should_enable(),
            "ControlPlanePolicy::Disabled must never be overridden by --headless/--ctl"
        );
        let bare_multi_ctl = bare_multi.resolve_control_plane_config(headless_launch);
        assert_eq!(bare_multi_ctl.policy, ControlPlanePolicy::Disabled);
        assert!(
            !bare_multi_ctl.should_enable(),
            "Multi-window BareSurface ControlPlanePolicy::Disabled must remain disabled"
        );

        let auto_bare_regular =
            bare_default_single.resolve_control_plane_config(LaunchOptions::default());
        assert_eq!(auto_bare_regular.policy, ControlPlanePolicy::Auto);
    }
}

#[test]
fn multi_window_pure_bare_surface_and_hybrid_devtools_assembly() {
    // 1. 纯多屏 BareSurface：主窗与次窗均无默认图标、禁用跨窗停靠，且保留 decorations。
    let primary_cfg = WindowConfig {
        title: "Primary Bare".to_owned(),
        decorations: true,
        ..WindowConfig::default()
    };
    let mut pure_harness = VirtualDesktopHarness::new_with_host(
        primary_cfg.clone(),
        HostCapabilities::bare_surface(),
        PureBareFactory,
    );
    let primary_id = pure_harness.primary_window_id();
    let secondary_bare_id = pure_harness.open_window_with_host(
        WindowConfig {
            title: "Secondary Monitor Bare".to_owned(),
            decorations: true,
            ..WindowConfig::default()
        },
        HostCapabilities::bare_surface(),
    );

    let coord = pure_harness.coordinator();
    assert_eq!(
        coord.window_host_profile(primary_id),
        Some(HostProfile::BareSurface)
    );
    assert_eq!(
        coord.window_host_profile(secondary_bare_id),
        Some(HostProfile::BareSurface)
    );
    assert_eq!(coord.window_has_app_icon(primary_id), Some(false));
    assert_eq!(coord.window_has_app_icon(secondary_bare_id), Some(false));
    assert!(!coord.has_any_cross_window_docking_window());
    assert!(!coord.allows_workspace_docking());
    assert!(
        !pure_harness
            .runtime(primary_id)
            .expect("primary runtime")
            .runtime_accepts_dock_drop()
    );
    assert!(
        !pure_harness
            .runtime(secondary_bare_id)
            .expect("secondary runtime")
            .runtime_accepts_dock_drop()
    );

    // 2. 混合拓扑：BareSurface 主窗 + DesktopApp 次窗（通过 Factory 覆写）+ 独立调试窗。
    let mut hybrid_harness = VirtualDesktopHarness::new_with_host(
        primary_cfg,
        HostCapabilities::bare_surface(),
        HybridMultiWindowFactory,
    );
    let hybrid_primary = hybrid_harness.primary_window_id();
    let inspector_id = hybrid_harness.open_window(WindowConfig {
        title: "Desktop Inspector".to_owned(),
        decorations: true,
        ..WindowConfig::default()
    });
    let devtools_cfg = devtools_window_config("Bare Primary");
    let devtools_caps = devtools_window_host_capabilities();
    assert_eq!(devtools_caps.profile(), HostProfile::DesktopApp);
    assert!(devtools_cfg.decorations);
    assert!(devtools_cfg.enable_file_drop);
    assert!(devtools_cfg.enable_a11y);
    let devtools_id = hybrid_harness.open_window_with_host(devtools_cfg, devtools_caps);

    let hybrid_coord = hybrid_harness.coordinator();
    assert_eq!(
        hybrid_coord.window_host_profile(hybrid_primary),
        Some(HostProfile::BareSurface)
    );
    assert_eq!(
        hybrid_coord.window_host_profile(inspector_id),
        Some(HostProfile::DesktopApp)
    );
    assert_eq!(
        hybrid_coord.window_host_profile(devtools_id),
        Some(HostProfile::DesktopApp)
    );
    assert_eq!(
        hybrid_coord.window_has_app_icon(hybrid_primary),
        Some(false)
    );
    assert_eq!(hybrid_coord.window_has_app_icon(inspector_id), Some(true));
    assert_eq!(hybrid_coord.window_has_app_icon(devtools_id), Some(true));
    assert!(
        !hybrid_harness
            .runtime(hybrid_primary)
            .expect("hybrid primary runtime")
            .runtime_accepts_dock_drop()
    );
    assert!(
        hybrid_harness
            .runtime(inspector_id)
            .expect("hybrid inspector runtime")
            .runtime_accepts_dock_drop()
    );
    assert!(
        hybrid_harness
            .runtime(devtools_id)
            .expect("hybrid devtools runtime")
            .runtime_accepts_dock_drop()
    );
    assert!(
        hybrid_harness
            .coordinator()
            .has_any_cross_window_docking_window()
    );
}

#[cfg(feature = "control-plane")]
mod control_plane_host_profile_tests {
    use super::*;
    use std::io::ErrorKind;
    use std::time::{Duration, SystemTime, UNIX_EPOCH};
    use unbound_app::control_plane::{
        ControlPlaneConfig, ControlPlaneTransport, HeadlessMultiWindowHooks,
        HeadlessSingleWindowHooks, run_headless_control_host_with_hooks,
        run_headless_multi_window_host_with_hooks, select_manifest_with_path,
    };

    fn temp_runtime_dir(tag: &str) -> std::path::PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir = std::env::temp_dir().join(format!(
            "unbound-host-profile-{tag}-{}-{nanos}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).expect("create temp runtime dir");
        dir
    }

    #[test]
    fn headless_single_and_multi_window_hosts_refuse_listen_when_control_plane_disabled() {
        let dir_single = temp_runtime_dir("single-disabled");
        let launch = LaunchOptions {
            mode: LaunchMode::HeadlessUi,
            ctl: true,
            ..LaunchOptions::default()
        };

        let disabled_caps = HostCapabilities::bare_surface()
            .with_control_plane_policy(ControlPlanePolicy::Disabled);

        let disabled_cfg = ControlPlaneConfig::default()
            .with_app_name("bare-single-disabled")
            .with_runtime_dir(dir_single.clone())
            .with_transport(ControlPlaneTransport::LocalIpc)
            .apply_launch_options_for_host(launch, &disabled_caps);
        assert_eq!(disabled_cfg.policy, ControlPlanePolicy::Disabled);
        assert!(!disabled_cfg.should_enable());

        let err_single = run_headless_control_host_with_hooks(
            DummyHostApp,
            disabled_cfg,
            800,
            600,
            HeadlessSingleWindowHooks {
                host_capabilities: disabled_caps,
                ..HeadlessSingleWindowHooks::default()
            },
            None,
        )
        .expect_err("Disabled control plane must fail closed without listening");
        assert_eq!(err_single.kind(), ErrorKind::PermissionDenied);
        assert!(
            std::fs::read_dir(&dir_single)
                .expect("read runtime dir")
                .next()
                .is_none(),
            "Disabled single-window host must not create any discovery manifest"
        );
        let _ = std::fs::remove_dir_all(&dir_single);

        let dir_multi = temp_runtime_dir("multi-disabled");
        let disabled_multi_cfg = ControlPlaneConfig::default()
            .with_app_name("bare-multi-disabled")
            .with_runtime_dir(dir_multi.clone())
            .with_transport(ControlPlaneTransport::LocalIpc)
            .apply_launch_options_for_host(launch, &disabled_caps);
        assert_eq!(disabled_multi_cfg.policy, ControlPlanePolicy::Disabled);

        let err_multi = run_headless_multi_window_host_with_hooks(
            WindowConfig::default(),
            PureBareFactory,
            disabled_multi_cfg,
            HeadlessMultiWindowHooks {
                host_capabilities: disabled_caps,
                ..HeadlessMultiWindowHooks::default()
            },
            None,
        )
        .expect_err("Disabled multi-window control plane must fail closed without listening");
        assert_eq!(err_multi.kind(), ErrorKind::PermissionDenied);
        assert!(
            std::fs::read_dir(&dir_multi)
                .expect("read runtime dir")
                .next()
                .is_none(),
            "Disabled multi-window host must not create any discovery manifest"
        );
        let _ = std::fs::remove_dir_all(&dir_multi);
    }

    #[test]
    fn headless_multi_window_host_starts_stops_and_preserves_per_window_capabilities() {
        let runtime_dir = temp_runtime_dir("multi-hybrid-live");
        let stop = Arc::new(AtomicBool::new(false));
        let stop_bg = Arc::clone(&stop);
        let dir_bg = runtime_dir.clone();
        let verified_caps = Arc::new(AtomicBool::new(false));
        let verified_caps_bg = Arc::clone(&verified_caps);

        let custom_caps = HostCapabilities::bare_surface()
            .with_allow_headless_routing(true)
            .with_control_plane_policy(ControlPlanePolicy::Auto);

        let host_thread = std::thread::spawn(move || {
            let launch = LaunchOptions {
                mode: LaunchMode::HeadlessUi,
                ctl: true,
                ..LaunchOptions::default()
            };
            let cfg = ControlPlaneConfig::default()
                .with_app_name("hybrid-host-profile")
                .with_runtime_dir(dir_bg)
                .with_transport(ControlPlaneTransport::LocalIpc)
                .apply_launch_options_for_host(launch, &custom_caps);
            let hooks = HeadlessMultiWindowHooks {
                host_capabilities: custom_caps,
                on_harness_ready: Some(Box::new(move |harness| {
                    let primary = harness.primary_window_id();
                    let secondary = harness.open_window_with_host(
                        devtools_window_config("Hybrid Primary"),
                        devtools_window_host_capabilities(),
                    );
                    let coord = harness.coordinator();
                    let ok = coord.window_host_profile(primary) == Some(HostProfile::BareSurface)
                        && coord.window_host_profile(secondary) == Some(HostProfile::DesktopApp)
                        && coord.window_has_app_icon(primary) == Some(false)
                        && coord.window_has_app_icon(secondary) == Some(true);
                    verified_caps_bg.store(ok, Ordering::SeqCst);
                })),
                ..HeadlessMultiWindowHooks::default()
            };
            run_headless_multi_window_host_with_hooks(
                WindowConfig {
                    title: "Hybrid Headless".to_owned(),
                    decorations: true,
                    ..WindowConfig::default()
                },
                PureBareFactory,
                cfg,
                hooks,
                Some(stop_bg),
            )
            .expect("hybrid headless host exits cleanly");
        });

        let instances_dir = runtime_dir.join("instances");
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        let mut found_manifest = false;
        while std::time::Instant::now() < deadline {
            if select_manifest_with_path(&instances_dir, Some("hybrid-host-profile"), None).is_ok()
            {
                found_manifest = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        assert!(
            found_manifest,
            "hybrid headless host should publish discovery manifest"
        );
        assert!(
            verified_caps.load(Ordering::SeqCst),
            "on_harness_ready should observe BareSurface primary + DesktopApp secondary"
        );

        stop.store(true, Ordering::SeqCst);
        host_thread.join().expect("join hybrid headless host");

        assert!(
            select_manifest_with_path(&instances_dir, Some("hybrid-host-profile"), None).is_err(),
            "discovery manifest should be removed after shutdown"
        );
        let _ = std::fs::remove_dir_all(&runtime_dir);
    }
}
