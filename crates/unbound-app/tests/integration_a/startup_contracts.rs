//! 工单 #1322 独立回归测试：`unbound-app` 默认零白屏直出主壳、显式 opt-in 启动画面
//! 在不透明 `SplashPhase::Showing` 阶段跳过底层 `runtime.frame(0.0)`、`AppIcon` 按主题按需解码、
//! 以及 `StartupTrace` 禁用零开销、单调 8 字段 JSON 契约与 `--headless` / `ControlPlaneGateway` 正交兼容。

use std::cell::Cell;
use std::collections::BTreeMap;
use std::rc::Rc;
use std::time::{Duration, Instant};

use unbound_app::icon::AppIcon;
use unbound_app::launch::{LaunchMode, parse_launch_options_from, strip_framework_args};
use unbound_app::splash::{SplashConfig, SplashController, SplashPhase, StartupHandle, WakeHandle};
use unbound_app::startup_trace::{
    ENV_EXIT_AFTER_FIRST_PRESENT, ENV_STARTUP_TRACE, StartupClock, StartupMilestone, StartupTrace,
    StartupTraceConfig, StartupTraceReport, linux_process_elapsed_duration,
    parse_linux_proc_stat_starttime_ticks, parse_linux_proc_uptime_secs,
    parse_startup_trace_config_from, strip_startup_trace_args, windows_filetime_elapsed_duration,
};
use unbound_app::{
    AppContext, AppEvent, AppRuntime, Application, DirtyFlags, EventOutcome, FrameReport,
    ViewBuilder,
};
use unbound_math::Vec2;
use unbound_platform::WindowConfig;

struct CountingApp {
    view_calls: Rc<Cell<usize>>,
}

impl Application for CountingApp {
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

    fn view(&mut self, _state: &Self::State, _ui: &mut ViewBuilder<'_>) {
        self.view_calls.set(self.view_calls.get() + 1);
    }
}

/// 可控测试时钟：支持检验零调用与非单调时钟抖动下的钳制行为。
struct ScriptedClock {
    offset: Duration,
    elapsed_ms: Rc<Cell<u64>>,
    offset_calls: Rc<Cell<usize>>,
    elapsed_calls: Rc<Cell<usize>>,
}

impl StartupClock for ScriptedClock {
    fn process_start_offset(&self) -> Duration {
        self.offset_calls.set(self.offset_calls.get() + 1);
        self.offset
    }

    fn elapsed_since_init(&self) -> Duration {
        self.elapsed_calls.set(self.elapsed_calls.get() + 1);
        Duration::from_millis(self.elapsed_ms.get())
    }
}

#[test]
fn splash_default_is_disabled_and_opt_in_skips_underlying_runtime_frame_while_showing() {
    // 1. ADR-0070 演进契约：默认配置直接关闭强制启动画面，首帧直出真实主壳。
    let default_cfg = SplashConfig::default();
    assert!(!default_cfg.enabled);
    assert_eq!(default_cfg, SplashConfig::disabled());

    let t0 = Instant::now();
    let default_ctrl = SplashController::new(default_cfg, t0, unbound_anim::MotionPolicy::normal());
    assert_eq!(default_ctrl.phase(), SplashPhase::Done);
    assert!(!default_ctrl.is_active());
    assert!(!default_ctrl.is_showing());
    assert!(!default_ctrl.should_skip_underlying_frame());
    assert!((default_ctrl.opacity(t0) - 0.0).abs() < f32::EPSILON);
    assert!(default_ctrl.next_wake_delay(t0).is_none());

    // 2. 显式 opt-in `SplashConfig::enabled()` 在不透明 `SplashPhase::Showing` 阶段
    //    必须跳过底层 `runtime.frame(0.0)`，避免不可见的视图构建、布局与排版浪费。
    let view_calls = Rc::new(Cell::new(0usize));
    let mut runtime = AppRuntime::new(
        CountingApp {
            view_calls: Rc::clone(&view_calls),
        },
        Vec2::new(800.0, 600.0),
    );

    let mut opt_in_cfg = SplashConfig::enabled();
    opt_in_cfg.min_duration = Duration::from_millis(120);
    opt_in_cfg.fade_duration = Duration::from_millis(100);
    let mut ctrl = SplashController::new(opt_in_cfg, t0, unbound_anim::MotionPolicy::normal());
    let handle = StartupHandle::new(WakeHandle::new());

    assert_eq!(ctrl.phase(), SplashPhase::Showing);
    assert!(ctrl.should_skip_underlying_frame());
    assert!((ctrl.opacity(t0) - 1.0).abs() < f32::EPSILON);

    // 模拟宿主帧循环：`should_skip_underlying_frame()` 为 true 时走 `FrameReport::empty()`。
    let showing_report = if ctrl.should_skip_underlying_frame() {
        FrameReport::empty()
    } else {
        runtime.frame(0.0)
    };
    assert_eq!(
        view_calls.get(),
        0,
        "opaque SplashPhase::Showing must skip underlying runtime.frame(0.0)"
    );
    assert_eq!(showing_report.primitives, 0);

    // 窗口延迟显窗后重置最短驻留起点。
    let t_reveal = t0 + Duration::from_millis(50);
    ctrl.on_window_revealed(t_reveal);
    handle.mark_ready();

    // 仅过 60ms（< 120ms）：仍处于 Showing，继续跳过底层渲染。
    let tick_mid = ctrl.tick(
        t_reveal + Duration::from_millis(60),
        handle.is_ready(),
        false,
    );
    assert!(!tick_mid.just_timed_out);
    assert_eq!(ctrl.phase(), SplashPhase::Showing);
    assert!(ctrl.should_skip_underlying_frame());

    // 达到最短驻留时长（120ms）：切入 FadingOut，立即恢复底层 `runtime.frame(0.0)`。
    let tick_fade = ctrl.tick(
        t_reveal + Duration::from_millis(120),
        handle.is_ready(),
        false,
    );
    assert!(tick_fade.needs_redraw);
    assert_eq!(ctrl.phase(), SplashPhase::FadingOut);
    assert!(!ctrl.should_skip_underlying_frame());

    if !ctrl.should_skip_underlying_frame() {
        let _ = runtime.frame(0.0);
    }
    assert_eq!(
        view_calls.get(),
        1,
        "FadingOut must resume underlying runtime.frame(0.0) so real UI fades in"
    );

    // 减弱动态效果模式下直接从 Showing 跳至 Done，不施加淡出延迟。
    let mut rm_ctrl = SplashController::new(
        SplashConfig::enabled(),
        t0,
        unbound_anim::MotionPolicy::reduced(),
    );
    assert!(rm_ctrl.should_skip_underlying_frame());
    let _ = rm_ctrl.tick(t0 + Duration::from_millis(200), true, false);
    assert_eq!(rm_ctrl.phase(), SplashPhase::Done);
    assert!(!rm_ctrl.should_skip_underlying_frame());
}

#[test]
fn app_icon_framework_default_decodes_lazily_per_active_theme() {
    // 1. 浅色启动路径：构造期双态均未解码，写入浅色 WindowConfig 后仅浅色解码。
    let icon_light = AppIcon::framework_default();
    assert!(icon_light.has_dark_variant());
    assert!(!icon_light.is_empty());
    assert!(!icon_light.is_theme_decoded(false));
    assert!(!icon_light.is_theme_decoded(true));

    let light_cfg = icon_light.apply_to_window_config_for_theme(WindowConfig::default(), false);
    assert!(light_cfg.window_icon.is_some());
    assert!(light_cfg.dark_window_icon.is_none());
    assert!(icon_light.is_theme_decoded(false));
    assert!(
        !icon_light.is_theme_decoded(true),
        "light-theme startup must not decode dark PNG assets"
    );

    // 2. 深色启动路径：独立实例写入深色 WindowConfig 后仅深色解码。
    let icon_dark = AppIcon::framework_default();
    let dark_cfg = icon_dark.apply_to_window_config_for_theme(WindowConfig::default(), true);
    assert!(dark_cfg.window_icon.is_none());
    assert!(dark_cfg.dark_window_icon.is_some());
    assert!(
        !icon_dark.is_theme_decoded(false),
        "dark-theme startup must not decode light PNG assets"
    );
    assert!(icon_dark.is_theme_decoded(true));

    // 3. 分辨率选择契约：16px 选 32x32，128px 选 256x256，超出最大尺寸 512px 回退 256x256。
    let small = icon_light
        .best_frame_for_theme(16, false)
        .expect("light 32px frame");
    assert_eq!((small.width, small.height), (32, 32));
    assert!(!icon_light.is_theme_decoded(true));

    let large = icon_dark
        .best_frame_for_theme(128, true)
        .expect("dark 256px frame");
    assert_eq!((large.width, large.height), (256, 256));
    assert!(!icon_dark.is_theme_decoded(false));

    let oversized = icon_dark
        .best_frame_for_theme(512, true)
        .expect("fallback largest frame");
    assert_eq!((oversized.width, oversized.height), (256, 256));
}

#[test]
fn startup_trace_disabled_is_zero_overhead_and_enabled_enforces_monotonic_eight_field_json() {
    // 1. 禁用态：绝不调用时钟工厂、OS 偏移查询或写入任何输出字节。
    let factory_calls = Rc::new(Cell::new(0usize));
    let factory_calls_clone = Rc::clone(&factory_calls);
    let mut disabled = StartupTrace::from_config_with_clock_factory(
        StartupTraceConfig {
            enabled: false,
            exit_after_first_present: false,
        },
        move || -> ScriptedClock {
            factory_calls_clone.set(factory_calls_clone.get() + 1);
            unreachable!("disabled StartupTrace must never invoke clock factory");
        },
    );
    assert!(!disabled.is_enabled());
    assert_eq!(factory_calls.get(), 0);
    assert!(disabled.mark_main_entry().is_none());
    assert!(disabled.mark_first_present().is_none());
    disabled.set_pipeline_cache_hit(true);
    assert!(disabled.report().is_none());
    let mut sink = Vec::new();
    assert!(!disabled.emit_to(&mut sink).expect("emit disabled"));
    assert!(sink.is_empty());

    // 2. 启用态：即使跳过中间里程碑或时钟发生微回拨，报告仍严格单调非递减并包含全部 8 字段。
    let elapsed_ms = Rc::new(Cell::new(2u64));
    let offset_calls = Rc::new(Cell::new(0usize));
    let elapsed_calls = Rc::new(Cell::new(0usize));
    let clock = ScriptedClock {
        offset: Duration::from_millis(10),
        elapsed_ms: Rc::clone(&elapsed_ms),
        offset_calls: Rc::clone(&offset_calls),
        elapsed_calls: Rc::clone(&elapsed_calls),
    };
    let mut trace = StartupTrace::from_config_with_clock(
        StartupTraceConfig {
            enabled: true,
            exit_after_first_present: true,
        },
        clock,
    );
    assert!(trace.is_enabled());
    assert!(trace.exit_after_first_present());
    assert_eq!(offset_calls.get(), 1);

    assert_eq!(trace.mark_main_entry(), Some(12.0));
    elapsed_ms.set(15);
    assert_eq!(trace.mark_gpu_ready(), Some(25.0));
    // 故意模拟时钟回拨（15 -> 12）：必须钳制不低于前驱。
    elapsed_ms.set(12);
    assert_eq!(trace.mark_text_ready(), Some(25.0));
    elapsed_ms.set(30);
    assert_eq!(trace.mark(StartupMilestone::FirstPresent), Some(40.0));
    trace.set_pipeline_cache_hit(true);

    let mut out = Vec::new();
    assert!(trace.emit_once_to(&mut out).expect("first emit_once_to"));
    // 幂等防重：第二次 emit_once_to 不得重复输出。
    let len_after_first = out.len();
    assert!(!trace.emit_once_to(&mut out).expect("second emit_once_to"));
    assert_eq!(out.len(), len_after_first);

    let text = String::from_utf8(out).expect("valid utf8 json line");
    assert!(text.ends_with('\n'));
    let line = text.trim_end_matches('\n');
    assert!(!line.contains('\n'), "report must be a single JSON line");

    let map: BTreeMap<String, serde_json::Value> =
        serde_json::from_str(line).expect("parse json object");
    let expected_keys = [
        "main_entry_ms",
        "window_created_ms",
        "gpu_ready_ms",
        "text_ready_ms",
        "first_frame_cpu_ms",
        "first_present_ms",
        "interactive_ready_ms",
        "pipeline_cache_hit",
    ];
    assert_eq!(map.len(), expected_keys.len());
    for key in expected_keys {
        assert!(map.contains_key(key), "missing required JSON key: {key}");
    }

    let report: StartupTraceReport = serde_json::from_str(line).expect("deserialize report");
    assert!(report.is_monotonic_non_decreasing());
    assert!(report.pipeline_cache_hit);
    assert_eq!(report.main_entry_ms, 12.0);
    assert_eq!(report.window_created_ms, 12.0);
    assert_eq!(report.gpu_ready_ms, 25.0);
    assert_eq!(report.text_ready_ms, 25.0);
    assert_eq!(report.first_frame_cpu_ms, 25.0);
    assert_eq!(report.first_present_ms, 40.0);
    assert_eq!(report.interactive_ready_ms, 40.0);

    // 3. OS 进程时间解析边界（时钟回拨、含括号进程名、无效 clk_tck）。
    assert_eq!(windows_filetime_elapsed_duration(200, 100), Duration::ZERO);
    let stat = "42 (my (weird) app) S 1 42 42 0 -1 4194304 10 0 0 0 1 0 0 0 20 0 1 0 54321 0 0";
    assert_eq!(parse_linux_proc_stat_starttime_ticks(stat), Some(54321));
    assert_eq!(
        parse_linux_proc_uptime_secs("1234.56 4321.00\n"),
        Some(1234.56)
    );
    assert_eq!(parse_linux_proc_uptime_secs("-1.0 0.0"), None);
    assert_eq!(linux_process_elapsed_duration(100, 5.0, 0), None);
    assert_eq!(
        linux_process_elapsed_duration(500, 1.0, 100),
        Some(Duration::ZERO)
    );
}

#[test]
fn startup_trace_flags_are_orthogonal_to_headless_and_control_plane_launch_options() {
    let argv = [
        "demo-app",
        "--headless",
        "--headless-size",
        "1024x640",
        "--ctl",
        "--startup-trace",
        "--exit-after-first-present=1",
        "--app-flag",
        "value",
        "--",
        "--startup-trace=0",
        "--headless=service",
    ];

    // 1. LaunchOptions 解析不受 StartupTrace 旗标干扰。
    let launch = parse_launch_options_from(argv.iter().skip(1), |_| None);
    assert_eq!(launch.mode, LaunchMode::HeadlessUi);
    assert_eq!(launch.headless_size, Some((1024, 640)));
    assert!(launch.ctl);

    // 2. StartupTraceConfig 解析不受 headless/ctl 旗标干扰，且严格止于 `--`。
    let trace_cfg = parse_startup_trace_config_from(argv.iter().skip(1), |key| match key {
        ENV_STARTUP_TRACE | ENV_EXIT_AFTER_FIRST_PRESENT => Some("0".to_owned()),
        _ => None,
    });
    assert!(trace_cfg.enabled);
    assert!(trace_cfg.exit_after_first_present);

    // 3. 串联剥离框架旗标与启动追踪旗标后，完整保留业务参数与 `--` 后透传参数。
    let app_only = strip_startup_trace_args(strip_framework_args(argv));
    assert_eq!(
        app_only,
        vec![
            "demo-app",
            "--app-flag",
            "value",
            "--",
            "--startup-trace=0",
            "--headless=service",
        ]
    );
}

#[cfg(feature = "control-plane")]
#[test]
fn startup_trace_coexists_with_headless_control_plane_gateway() {
    use std::io::{Read, Write};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::{SystemTime, UNIX_EPOCH};

    use unbound_app::control_plane::{
        ControlPlaneConfig, ControlPlaneTransport, ipc::connect_ipc, run_headless_service_host,
        select_manifest_with_path,
    };

    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let runtime_dir = std::env::temp_dir().join(format!(
        "unbound-1322-cp-trace-{}-{nanos}",
        std::process::id()
    ));
    std::fs::create_dir_all(&runtime_dir).expect("create runtime dir");

    // 进程内同时启用 StartupTrace 与无头 ControlPlaneGateway，互不阻塞干扰。
    let mut trace = StartupTrace::from_config(StartupTraceConfig {
        enabled: true,
        exit_after_first_present: false,
    });
    trace.mark_main_entry();

    let stop = Arc::new(AtomicBool::new(false));
    let stop_bg = Arc::clone(&stop);
    let dir_bg = runtime_dir.clone();
    let host_thread = std::thread::spawn(move || {
        let cfg = ControlPlaneConfig::default()
            .with_app_name("startup-trace-ortho")
            .with_runtime_dir(dir_bg)
            .with_transport(ControlPlaneTransport::LocalIpc);
        run_headless_service_host(cfg, Vec::new(), None, Some(stop_bg))
            .expect("run_headless_service_host");
    });

    let (manifest, _manifest_path) = (0..100)
        .find_map(|_| {
            if let Ok(found) = select_manifest_with_path(
                &runtime_dir.join("instances"),
                Some("startup-trace-ortho"),
                None,
            ) {
                return Some(found);
            }
            std::thread::sleep(Duration::from_millis(20));
            None
        })
        .expect("discover headless control plane manifest");

    let endpoint = manifest.ipc_endpoint.as_deref().expect("ipc endpoint");
    let mut stream = connect_ipc(endpoint, Duration::from_secs(2)).expect("connect ipc");
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .expect("read timeout");
    let mut req = String::from("GET /status HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n");
    if let Some(tok) = manifest.token.as_deref() {
        req.push_str(&format!("Authorization: Bearer {tok}\r\n"));
    }
    req.push_str("\r\n");
    stream.write_all(req.as_bytes()).expect("write request");
    let mut raw = String::new();
    stream.read_to_string(&mut raw).expect("read response");
    assert!(raw.starts_with("HTTP/1.1 200"), "unexpected status: {raw}");
    assert!(raw.contains("\"headless\":true"));

    trace.mark_interactive_ready();
    let mut json_buf = Vec::new();
    assert!(trace.emit_once_to(&mut json_buf).expect("emit json"));
    let report: StartupTraceReport =
        serde_json::from_slice(&json_buf).expect("valid startup trace report");
    assert!(report.is_monotonic_non_decreasing());

    stop.store(true, Ordering::Release);
    host_thread.join().expect("join headless host");
    let _ = std::fs::remove_dir_all(&runtime_dir);
}
