//! 统一原生无头启动与运行器分流集成测试（ADR-0082 / #1019）。
//!
//! 覆盖：
//! 1. 纯服务无头宿主（`run_headless_service_host`）：IPC `/status`、`/commands`、`/ext` 与退出后清理发现清单；
//! 2. 无头冒烟自检（`smoke_frames`）：执行 `on_before_render` 并继承视口尺寸后自动返回 `Ok(())`；
//! 3. 多窗无头宿主钩子同构：`on_before_render`、`control_extension`、`custom_commands`、`gateway_extension` 与视口继承。

use std::io::{Read, Write};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde_json::{Value, json};
use unbound_app::control_plane::{
    CommandRisk, ControlCommandSpec, ControlPlaneConfig, ControlPlaneTransport,
    HeadlessMultiWindowHooks, ipc::connect_ipc, run_headless_multi_window_host_with_hooks,
    run_headless_service_host, select_manifest_with_path,
};
use unbound_app::{AppContext, AppEvent, Application, DirtyFlags, EventOutcome, ViewBuilder};
use unbound_math::Rect;
use unbound_platform::{WindowConfig, WindowId};
use unbound_widgets::button::emit_button;
use unbound_widgets::{ButtonDesc, ButtonVariant};

const DEMO_BTN_KEY: u64 = 9101;

struct HeadlessHookApp {
    before_render_seen: u32,
}

impl Application for HeadlessHookApp {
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

    fn view(&mut self, _state: &Self::State, ui: &mut ViewBuilder<'_>) {
        let rect = Rect::new(16.0, 16.0, 160.0, 36.0);
        let mut btn = ButtonDesc::new(rect, format!("Rendered {}", self.before_render_seen));
        btn.variant = ButtonVariant::Primary;
        let ctrl = ui.ctx.control_state(DEMO_BTN_KEY, false, false);
        let out = emit_button(DEMO_BTN_KEY, &btn, ctrl, &mut []);
        ui.push(DEMO_BTN_KEY, out);
    }
}

fn temp_runtime_dir(tag: &str) -> std::path::PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let dir = std::env::temp_dir().join(format!(
        "unbound-headless-launch-{tag}-{}-{nanos}",
        std::process::id()
    ));
    std::fs::create_dir_all(&dir).expect("create temp runtime dir");
    dir
}

fn ipc_json_request(
    endpoint: &str,
    method: &str,
    path: &str,
    token: Option<&str>,
    body: Option<&str>,
) -> (u16, Value) {
    let mut stream = connect_ipc(endpoint, Duration::from_secs(2)).expect("connect ipc");
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .expect("set read timeout");
    let body_bytes = body.unwrap_or("").as_bytes();
    let mut req = format!("{method} {path} HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n");
    if let Some(tok) = token {
        req.push_str(&format!("Authorization: Bearer {tok}\r\n"));
    }
    if !body_bytes.is_empty() {
        req.push_str("Content-Type: application/json\r\n");
        req.push_str(&format!("Content-Length: {}\r\n", body_bytes.len()));
    }
    req.push_str("\r\n");
    stream
        .write_all(req.as_bytes())
        .expect("write request head");
    if !body_bytes.is_empty() {
        stream.write_all(body_bytes).expect("write request body");
    }
    let mut raw = String::new();
    stream.read_to_string(&mut raw).expect("read ipc response");
    let (head, resp_body) = raw.split_once("\r\n\r\n").unwrap_or((&raw, ""));
    let status = head
        .lines()
        .next()
        .and_then(|line| line.split_whitespace().nth(1))
        .and_then(|code| code.parse::<u16>().ok())
        .unwrap_or(0);
    let json = serde_json::from_str(resp_body).unwrap_or_else(|_| json!({ "raw": resp_body }));
    (status, json)
}

#[test]
fn headless_service_host_serves_status_ext_and_cleans_manifest_on_stop() {
    let runtime_dir = temp_runtime_dir("service");
    let stop = Arc::new(AtomicBool::new(false));
    let stop_bg = Arc::clone(&stop);
    let dir_bg = runtime_dir.clone();

    let host_thread = std::thread::spawn(move || {
        let cfg = ControlPlaneConfig::default()
            .with_app_name("svc-test")
            .with_runtime_dir(dir_bg)
            .with_transport(ControlPlaneTransport::LocalIpc);
        let commands = vec![ControlCommandSpec {
            name: "app.service_ping".to_owned(),
            description: "Ping background service host".to_owned(),
            risk: CommandRisk::ReadOnly,
            params_schema: json!({ "type": "object" }),
        }];
        let gw_ext = Arc::new(|method: &str, params: Value| match method {
            "app.service_ping" => Some(Ok(json!({
                "ok": true,
                "echo": params.get("echo").cloned().unwrap_or(Value::Null),
            }))),
            _ => None,
        });
        run_headless_service_host(cfg, commands, Some(gw_ext), Some(stop_bg))
            .expect("run_headless_service_host");
    });

    let (manifest, manifest_path) = (0..100)
        .find_map(|_| {
            if let Ok(found) =
                select_manifest_with_path(&runtime_dir.join("instances"), Some("svc-test"), None)
            {
                return Some(found);
            }
            std::thread::sleep(Duration::from_millis(20));
            None
        })
        .expect("service host manifest discovered");

    let endpoint = manifest
        .ipc_endpoint
        .as_deref()
        .expect("service host ipc endpoint");
    let token = manifest.token.as_deref();

    let (st_code, st_json) = ipc_json_request(endpoint, "GET", "/status", token, None);
    assert_eq!(st_code, 200);
    assert_eq!(st_json["appName"], "svc-test");
    assert_eq!(st_json["headless"], true);
    assert!(st_json["windows"].as_array().is_some_and(Vec::is_empty));

    let (ext_code, ext_json) = ipc_json_request(
        endpoint,
        "POST",
        "/ext",
        token,
        Some(r#"{"method":"app.service_ping","params":{"echo":42}}"#),
    );
    assert_eq!(ext_code, 200);
    assert_eq!(ext_json["result"]["ok"], true);
    assert_eq!(ext_json["result"]["echo"], 42);

    stop.store(true, Ordering::SeqCst);
    host_thread.join().expect("join service host");

    assert!(
        !manifest_path.exists(),
        "manifest should be removed after graceful shutdown"
    );
    let _ = std::fs::remove_dir_all(&runtime_dir);
}

#[test]
fn headless_smoke_multi_window_executes_before_render_and_inherits_viewport() {
    let calls = Arc::new(AtomicU32::new(0));
    let calls_hook = Arc::clone(&calls);
    let seen_size = Arc::new(std::sync::Mutex::new((0u32, 0u32)));
    let seen_size_hook = Arc::clone(&seen_size);

    let primary_cfg = WindowConfig {
        title: "Smoke Test".to_owned(),
        width: 1024,
        height: 640,
        ..WindowConfig::default()
    };
    let hooks = HeadlessMultiWindowHooks {
        on_before_render: Some(Box::new(
            move |_id: WindowId, rt: &mut unbound_app::AppRuntime<HeadlessHookApp>| {
                calls_hook.fetch_add(1, Ordering::SeqCst);
                let phys = rt.context().physical_viewport();
                if let Ok(mut guard) = seen_size_hook.lock() {
                    *guard = (phys.x.round() as u32, phys.y.round() as u32);
                }
                rt.application_mut().before_render_seen += 1;
                DirtyFlags::NONE
            },
        )),
        smoke_frames: Some(2),
        ..HeadlessMultiWindowHooks::default()
    };

    run_headless_multi_window_host_with_hooks(
        primary_cfg,
        |_id: WindowId, _cfg: &WindowConfig| HeadlessHookApp {
            before_render_seen: 0,
        },
        ControlPlaneConfig::default().with_app_name("smoke-test"),
        hooks,
        None,
    )
    .expect("headless smoke should exit Ok");

    assert!(
        calls.load(Ordering::SeqCst) >= 2,
        "on_before_render should run for each smoke frame"
    );
    assert_eq!(*seen_size.lock().expect("size lock"), (1024, 640));
}

#[test]
fn headless_multi_window_host_preserves_hooks_extensions_and_viewport() {
    let runtime_dir = temp_runtime_dir("mw-hooks");
    let stop = Arc::new(AtomicBool::new(false));
    let stop_bg = Arc::clone(&stop);
    let dir_bg = runtime_dir.clone();

    let host_thread = std::thread::spawn(move || {
        let primary_cfg = WindowConfig {
            title: "MW Hook Host".to_owned(),
            width: 1111,
            height: 777,
            ..WindowConfig::default()
        };
        let cfg = ControlPlaneConfig::default()
            .with_app_name("mw-hooks-test")
            .with_runtime_dir(dir_bg)
            .with_transport(ControlPlaneTransport::LocalIpc);
        let hooks = HeadlessMultiWindowHooks {
            on_before_render_context: None,
            on_before_render: Some(Box::new(
                |_id: WindowId, rt: &mut unbound_app::AppRuntime<HeadlessHookApp>| {
                    rt.application_mut().before_render_seen += 1;
                    DirtyFlags::NONE
                },
            )),
            control_extension: Some(Box::new(|rt, method, _params| match method {
                "app.ui_ping" => Ok(json!({
                    "beforeRenderSeen": rt.app().before_render_seen,
                })),
                other => Err(format!("unknown ui extension: {other}")),
            })),
            custom_commands: vec![ControlCommandSpec {
                name: "app.gw_ping".to_owned(),
                description: "Gateway level ping".to_owned(),
                risk: CommandRisk::ReadOnly,
                params_schema: json!({ "type": "object" }),
            }],
            gateway_extension: Some(Arc::new(|method: &str, _params: Value| match method {
                "app.gw_ping" => Some(Ok(json!({ "layer": "gateway" }))),
                _ => None,
            })),
            on_harness_ready: None,
            smoke_frames: None,
            ..HeadlessMultiWindowHooks::default()
        };
        run_headless_multi_window_host_with_hooks(
            primary_cfg,
            |_id: WindowId, _cfg: &WindowConfig| HeadlessHookApp {
                before_render_seen: 0,
            },
            cfg,
            hooks,
            Some(stop_bg),
        )
        .expect("run_headless_multi_window_host_with_hooks");
    });

    let (manifest, manifest_path) = (0..100)
        .find_map(|_| {
            if let Ok(found) = select_manifest_with_path(
                &runtime_dir.join("instances"),
                Some("mw-hooks-test"),
                None,
            ) {
                return Some(found);
            }
            std::thread::sleep(Duration::from_millis(20));
            None
        })
        .expect("mw hooks host manifest discovered");

    let endpoint = manifest.ipc_endpoint.as_deref().expect("ipc endpoint");
    let token = manifest.token.as_deref();

    let (st_code, st_json) = ipc_json_request(endpoint, "GET", "/status", token, None);
    assert_eq!(st_code, 200);
    assert_eq!(st_json["headless"], true);
    let win0 = &st_json["windows"][0];
    assert_eq!(win0["width"], 1111);
    assert_eq!(win0["height"], 777);

    let (gw_code, gw_json) = ipc_json_request(
        endpoint,
        "POST",
        "/ext",
        token,
        Some(r#"{"method":"app.gw_ping","params":{}}"#),
    );
    assert_eq!(gw_code, 200);
    assert_eq!(gw_json["result"]["layer"], "gateway");

    let (ui_code, ui_json) = ipc_json_request(
        endpoint,
        "POST",
        "/ext",
        token,
        Some(r#"{"method":"app.ui_ping","params":{}}"#),
    );
    assert_eq!(ui_code, 200);
    assert!(
        ui_json["result"]["beforeRenderSeen"]
            .as_u64()
            .is_some_and(|n| n >= 1),
        "on_before_render should have run before ui.ping: {ui_json}"
    );

    stop.store(true, Ordering::SeqCst);
    host_thread.join().expect("join mw hooks host");
    assert!(!manifest_path.exists());
    let _ = std::fs::remove_dir_all(&runtime_dir);
}

#[test]
fn headless_multi_window_step_frame_preserves_glyph_atlas_uploads_for_render() {
    use unbound_app::testing::VirtualDesktopHarness;

    struct DynamicTextApp {
        label: String,
    }
    impl Application for DynamicTextApp {
        type State = ();
        fn init(&mut self, _ctx: &mut AppContext) {}
        fn reduce(
            &mut self,
            _state: &mut Self::State,
            _event: AppEvent,
            _ctx: &mut AppContext,
        ) -> unbound_app::EventOutcome {
            unbound_app::EventOutcome::default()
        }
        fn view(&mut self, _state: &Self::State, ui: &mut ViewBuilder<'_>) {
            ui.text_primary(1, self.label.clone(), 14.0, 400);
        }
    }

    let primary_cfg = WindowConfig {
        title: "Atlas Preserve".to_owned(),
        width: 800,
        height: 600,
        ..WindowConfig::default()
    };
    let mut harness =
        VirtualDesktopHarness::new(primary_cfg, |_id: WindowId, _cfg: &WindowConfig| {
            DynamicTextApp {
                label: "initial".to_owned(),
            }
        });
    let win_id = harness.primary_window_id();

    // 模拟首帧已被 GPU 渲染消费。
    let _ = harness
        .runtime_mut(win_id)
        .expect("primary runtime")
        .frame(0.0);

    // 切换为全新 ASCII 字符后，由 `step_frame` 推进逻辑帧（不带 GPU 消费方）。
    {
        let rt = harness.runtime_mut(win_id).expect("primary runtime");
        rt.application_mut().label = "sample_animated_apng_xyz123".to_owned();
        rt.invalidate();
    }
    let _ = harness.step_frame(1.0 / 60.0);

    // 随后的真实渲染帧调用 `runtime.frame(0.0)` 必须仍能取到新光栅化字形的图集上传批次。
    let render_report = harness
        .runtime_mut(win_id)
        .expect("primary runtime")
        .frame(0.0);
    assert!(
        !render_report.atlas_uploads.is_empty(),
        "step_frame must preserve newly rasterized glyph atlas_uploads for offscreen rendering"
    );
}

#[test]
fn headless_multi_window_host_resize_updates_window_summary_bounds() {
    let runtime_dir = temp_runtime_dir("mw-resize");
    let stop = Arc::new(AtomicBool::new(false));
    let stop_bg = Arc::clone(&stop);
    let dir_bg = runtime_dir.clone();

    let host_thread = std::thread::spawn(move || {
        let primary_cfg = WindowConfig {
            title: "MW Resize Host".to_owned(),
            width: 1280,
            height: 800,
            ..WindowConfig::default()
        };
        let cfg = ControlPlaneConfig::default()
            .with_app_name("mw-resize-test")
            .with_runtime_dir(dir_bg)
            .with_transport(ControlPlaneTransport::LocalIpc);
        run_headless_multi_window_host_with_hooks(
            primary_cfg,
            |_id: WindowId, _cfg: &WindowConfig| HeadlessHookApp {
                before_render_seen: 0,
            },
            cfg,
            HeadlessMultiWindowHooks::default(),
            Some(stop_bg),
        )
        .expect("run_headless_multi_window_host_with_hooks");
    });

    let (manifest, manifest_path) = (0..100)
        .find_map(|_| {
            if let Ok(found) = select_manifest_with_path(
                &runtime_dir.join("instances"),
                Some("mw-resize-test"),
                None,
            ) {
                return Some(found);
            }
            std::thread::sleep(Duration::from_millis(20));
            None
        })
        .expect("mw resize host manifest discovered");

    let endpoint = manifest.ipc_endpoint.as_deref().expect("ipc endpoint");
    let token = manifest.token.as_deref();

    let (rz_code, _rz_json) = ipc_json_request(
        endpoint,
        "POST",
        "/resize",
        token,
        Some(r#"{"width":640,"height":480}"#),
    );
    assert_eq!(rz_code, 200);

    // 等待宿主循环同步窗口外框尺寸至控制面状态。
    let mut synced = false;
    for _ in 0..50 {
        let (st_code, st_json) = ipc_json_request(endpoint, "GET", "/status", token, None);
        if st_code == 200
            && st_json["windows"][0]["width"] == 640
            && st_json["windows"][0]["height"] == 480
        {
            synced = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(15));
    }
    assert!(
        synced,
        "multi-window headless host must sync physical window size to 640x480 after /resize"
    );

    stop.store(true, Ordering::SeqCst);
    host_thread.join().expect("mw resize host thread join");
    let _ = std::fs::remove_file(manifest_path);
    let _ = std::fs::remove_dir_all(runtime_dir);
}
