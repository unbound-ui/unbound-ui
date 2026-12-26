//! L2 控制面网关集成测试：安全策略、鉴权、DNS Rebinding 防护、多窗口路由、命令、扩展、`settle` 与 `/mcp`。

use std::io::{Read, Write};
use std::net::TcpStream;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde_json::{Value, json};
use unbound_app::control_plane::{
    ControlPlaneConfig, ControlPlaneGateway, ControlPlanePolicy, ControlPlaneTransport,
    ExtensionCallback, InstanceManifest, ScreenshotCallback, TEST_INJECTORS_DISABLED_CODE,
    WindowSummary, resolve_enabled_policy, run_headless_control_host, select_manifest,
};
use unbound_app::{
    AppContext, AppEvent, AppKey, AppRuntime, Application, DirtyFlags, EventOutcome,
    GestureCancelReason, ViewBuilder,
};
use unbound_input::{CommandMeta, CommandSource};
use unbound_math::{Rect, Vec2};
use unbound_platform::{PlatformDragProbe, ProcessIntegrityLevel};
use unbound_widgets::button::emit_button;
use unbound_widgets::{ButtonDesc, ButtonVariant};

const BTN_KEY: u64 = 7001;
const STATUS_KEY: u64 = 7002;

struct ControlTestApp {
    window_tag: String,
}

impl ControlTestApp {
    fn new(tag: &str) -> Self {
        Self {
            window_tag: tag.to_owned(),
        }
    }
}

struct ControlTestState {
    clicks: u32,
    commands_run: u32,
    ext_note: String,
}

impl Application for ControlTestApp {
    type State = ControlTestState;

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
        ControlTestState {
            clicks: 0,
            commands_run: 0,
            ext_note: "initial".to_owned(),
        }
    }

    fn reduce(
        &mut self,
        state: &mut Self::State,
        event: AppEvent,
        _ctx: &mut AppContext,
    ) -> EventOutcome {
        let dirty = match event {
            AppEvent::Click { node, .. } if node == BTN_KEY => {
                state.clicks += 1;
                DirtyFlags::PAINT | DirtyFlags::A11Y
            }
            AppEvent::Command { id, .. } if id.0 == "test.increment" => {
                state.commands_run += 1;
                DirtyFlags::PAINT | DirtyFlags::A11Y
            }
            _ => DirtyFlags::NONE,
        };
        EventOutcome::new(dirty)
    }

    fn view(&mut self, state: &Self::State, ui: &mut ViewBuilder<'_>) {
        let btn_rect = Rect::new(24.0, 24.0, 180.0, 44.0);
        let label = format!("{} Action {}", self.window_tag, state.clicks);
        let mut btn = ButtonDesc::new(btn_rect, label);
        btn.variant = ButtonVariant::Primary;
        let ctrl = ui.ctx.control_state(BTN_KEY, false, false);
        let out = emit_button(BTN_KEY, &btn, ctrl, &mut []);
        ui.push(BTN_KEY, out);

        let status_rect = Rect::new(24.0, 84.0, 280.0, 32.0);
        let status_text = format!(
            "clicks={} cmds={} ext={}",
            state.clicks, state.commands_run, state.ext_note
        );
        let mut status_btn = ButtonDesc::new(status_rect, status_text);
        status_btn.variant = ButtonVariant::Secondary;
        let status_ctrl = ui.ctx.control_state(STATUS_KEY, false, false);
        let status_out = emit_button(STATUS_KEY, &status_btn, status_ctrl, &mut []);
        ui.push(STATUS_KEY, status_out);
    }
}

fn temp_runtime_dir(name: &str) -> std::path::PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    std::env::temp_dir().join(format!(
        "unbound-ctl-test-{name}-{}-{nanos}",
        std::process::id()
    ))
}

fn raw_http_request(
    addr: &str,
    method: &str,
    path: &str,
    host: Option<&str>,
    auth_header: Option<&str>,
    body: Option<&str>,
) -> (u16, String) {
    let mut stream = TcpStream::connect(addr).expect("connect loopback gateway");
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .expect("set read timeout");
    let body_bytes = body.unwrap_or("").as_bytes();
    let mut req = format!("{method} {path} HTTP/1.1\r\nConnection: close\r\n");
    if let Some(h) = host {
        req.push_str(&format!("Host: {h}\r\n"));
    }
    if let Some(a) = auth_header {
        req.push_str(&format!("Authorization: {a}\r\n"));
    }
    if !body_bytes.is_empty() || method == "POST" {
        req.push_str("Content-Type: application/json\r\n");
        req.push_str(&format!("Content-Length: {}\r\n", body_bytes.len()));
    }
    req.push_str("\r\n");
    stream.write_all(req.as_bytes()).expect("write header");
    if !body_bytes.is_empty() {
        stream.write_all(body_bytes).expect("write body");
    }
    stream.flush().expect("flush");

    let mut raw = String::new();
    stream.read_to_string(&mut raw).expect("read response");
    let (head, resp_body) = raw.split_once("\r\n\r\n").expect("http separator");
    let status = head
        .lines()
        .next()
        .and_then(|l| l.split_whitespace().nth(1))
        .and_then(|s| s.parse::<u16>().ok())
        .expect("http status code");
    (status, resp_body.to_owned())
}

#[test]
fn release_default_policy_does_not_open_port() {
    let empty_args: Vec<String> = vec!["my-app".to_owned()];
    assert!(!resolve_enabled_policy(
        ControlPlanePolicy::Auto,
        false,
        &empty_args,
        None
    ));
    assert!(resolve_enabled_policy(
        ControlPlanePolicy::Auto,
        true,
        &empty_args,
        None
    ));
    let ctl_args = vec!["my-app".to_owned(), "--ctl".to_owned()];
    assert!(resolve_enabled_policy(
        ControlPlanePolicy::Auto,
        false,
        &ctl_args,
        None
    ));
    assert!(resolve_enabled_policy(
        ControlPlanePolicy::Auto,
        false,
        &empty_args,
        Some("1")
    ));
    assert!(!resolve_enabled_policy(
        ControlPlanePolicy::Auto,
        true,
        &empty_args,
        Some("0")
    ));
    let no_ctl_args = vec!["my-app".to_owned(), "--no-ctl".to_owned()];
    assert!(!resolve_enabled_policy(
        ControlPlanePolicy::Auto,
        true,
        &no_ctl_args,
        Some("1")
    ));

    let dir = temp_runtime_dir("disabled");
    let cfg = ControlPlaneConfig::default()
        .with_policy(ControlPlanePolicy::Disabled)
        .with_runtime_dir(dir.clone());
    let gw = ControlPlaneGateway::start_if_enabled(cfg).expect("start_if_enabled");
    assert!(gw.is_none());
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn gateway_enforces_loopback_host_and_bearer_auth_with_private_manifest() {
    let dir = temp_runtime_dir("auth");
    let cfg = ControlPlaneConfig::default()
        .with_app_name("test-auth-app")
        .with_policy(ControlPlanePolicy::Enabled)
        .with_http_loopback(true)
        .with_no_auth(false)
        .with_runtime_dir(dir.clone());
    let gw = ControlPlaneGateway::start(cfg).expect("start gateway");
    assert!(gw.tcp_addr().expect("tcp addr").ip().is_loopback());
    let token = gw.token().expect("token must be generated").to_owned();
    assert!(token.len() >= 64);
    assert!(gw.manifest_path().exists());

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(gw.manifest_path())
            .expect("manifest metadata")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o600);
    }

    let addr = gw.tcp_addr().expect("tcp addr").to_string();
    let (status_no_host, _) = raw_http_request(&addr, "GET", "/health", None, None, None);
    assert_eq!(status_no_host, 403);

    let (status_evil_host, _) = raw_http_request(
        &addr,
        "GET",
        "/health",
        Some("evil.example:8080"),
        Some(&format!("Bearer {token}")),
        None,
    );
    assert_eq!(status_evil_host, 403);

    let (status_no_auth, _) = raw_http_request(&addr, "GET", "/health", Some(&addr), None, None);
    assert_eq!(status_no_auth, 401);

    let (status_bad_auth, _) = raw_http_request(
        &addr,
        "GET",
        "/health",
        Some(&addr),
        Some("Bearer wrong-token"),
        None,
    );
    assert_eq!(status_bad_auth, 401);

    let (status_ok, body_ok) = raw_http_request(
        &addr,
        "GET",
        "/health",
        Some(&addr),
        Some(&format!("Bearer {token}")),
        None,
    );
    assert_eq!(status_ok, 200);
    assert!(body_ok.contains("\"ok\":true"));

    drop(gw);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn gateway_multi_window_routing_commands_extensions_settle_and_mcp() {
    let dir = temp_runtime_dir("multiwin");
    let cfg = ControlPlaneConfig::default()
        .with_app_name("multiwin-app")
        .with_policy(ControlPlanePolicy::Enabled)
        .with_http_loopback(true)
        .with_runtime_dir(dir.clone());
    let gw = ControlPlaneGateway::start(cfg).expect("start gateway");
    let addr = gw.tcp_addr().expect("tcp addr").to_string();
    let auth = format!("Bearer {}", gw.token().expect("token"));

    let handle_main = gw.register_window(WindowSummary {
        id: 1,
        title: "Main Window".to_owned(),
        is_main: true,
        is_focused: false,
        width: 800,
        height: 600,
    });
    let handle_aux = gw.register_window(WindowSummary {
        id: 2,
        title: "Aux Window".to_owned(),
        is_main: false,
        is_focused: true,
        width: 640,
        height: 480,
    });

    let stop = Arc::new(AtomicBool::new(false));
    let stop_ui = Arc::clone(&stop);
    let ui_thread = std::thread::spawn(move || {
        let mut rt_main = AppRuntime::new(ControlTestApp::new("Main"), Vec2::new(800.0, 600.0));
        rt_main.register_command(
            CommandMeta::new("test.increment", "Increment", "Test")
                .with_source(CommandSource::Host),
        );
        let _ = rt_main.frame(0.0);

        let mut rt_aux = AppRuntime::new(ControlTestApp::new("Aux"), Vec2::new(640.0, 480.0));
        rt_aux.register_command(
            CommandMeta::new("test.increment", "Increment", "Test")
                .with_source(CommandSource::Host),
        );
        let _ = rt_aux.frame(0.0);

        let mut ext: ExtensionCallback<ControlTestApp> =
            Box::new(|rt, method, params| match method {
                "app.set_note" => {
                    let note = params
                        .get("note")
                        .and_then(Value::as_str)
                        .unwrap_or("updated")
                        .to_owned();
                    rt.state_mut().ext_note = note.clone();
                    rt.invalidate();
                    Ok(json!({ "note": note }))
                }
                other => Err(format!("unknown extension `{other}`")),
            });

        while !stop_ui.load(Ordering::Relaxed) {
            handle_main.drain(&mut rt_main, 1, Some(&mut ext), None, None);
            handle_aux.drain(&mut rt_aux, 2, Some(&mut ext), None, None);
            std::thread::sleep(Duration::from_millis(5));
        }
    });

    // 1. 多窗口列表与路由（main vs focused）
    let (st, body) = raw_http_request(&addr, "GET", "/windows", Some(&addr), Some(&auth), None);
    assert_eq!(st, 200);
    let wins: Value = serde_json::from_str(&body).expect("windows json");
    assert_eq!(wins.as_array().map(Vec::len), Some(2));

    let (st, body_main) = raw_http_request(
        &addr,
        "GET",
        "/tree?window=main",
        Some(&addr),
        Some(&auth),
        None,
    );
    assert_eq!(st, 200);
    assert!(body_main.contains("Main Action 0"));

    let (st, body_focused) = raw_http_request(
        &addr,
        "GET",
        "/tree?window=focused",
        Some(&addr),
        Some(&auth),
        None,
    );
    assert_eq!(st, 200);
    assert!(body_focused.contains("Aux Action 0"));

    // 2. 语义动作 + settle 同步验证（在窗口 2 上点击按钮）
    let (st, act_body) = raw_http_request(
        &addr,
        "POST",
        "/act",
        Some(&addr),
        Some(&auth),
        Some(
            r#"{"window":"2","settle":true,"includeTree":true,"action":{"kind":"click","node":7001}}"#,
        ),
    );
    assert_eq!(st, 200);
    assert!(act_body.contains("Aux Action 1"));
    assert!(act_body.contains("clicks=1 cmds=0 ext=initial"));

    // 3. CommandRegistry 列举与执行
    let (st, cmds_body) = raw_http_request(
        &addr,
        "GET",
        "/commands?window=main",
        Some(&addr),
        Some(&auth),
        None,
    );
    assert_eq!(st, 200);
    assert!(cmds_body.contains("test.increment"));

    let (st, _) = raw_http_request(
        &addr,
        "POST",
        "/commands/run",
        Some(&addr),
        Some(&auth),
        Some(r#"{"window":"main","id":"test.increment","settle":true}"#),
    );
    assert_eq!(st, 200);

    // 4. app.* 扩展调用与非 app.* 拒绝
    let (st, ext_body) = raw_http_request(
        &addr,
        "POST",
        "/ext",
        Some(&addr),
        Some(&auth),
        Some(
            r#"{"window":"main","method":"app.set_note","params":{"note":"from-ext"},"settle":true}"#,
        ),
    );
    assert_eq!(st, 200);
    assert!(ext_body.contains("from-ext"));

    let (st_bad_ext, _) = raw_http_request(
        &addr,
        "POST",
        "/ext",
        Some(&addr),
        Some(&auth),
        Some(r#"{"window":"main","method":"sys.forbidden"}"#),
    );
    assert_eq!(st_bad_ext, 400);

    let (st, tree_after) = raw_http_request(
        &addr,
        "GET",
        "/tree?window=main",
        Some(&addr),
        Some(&auth),
        None,
    );
    assert_eq!(st, 200);
    assert!(tree_after.contains("clicks=0 cmds=1 ext=from-ext"));

    // 5. 原生 /mcp 端点验证
    let (st, mcp_init) = raw_http_request(
        &addr,
        "POST",
        "/mcp",
        Some(&addr),
        Some(&auth),
        Some(r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}"#),
    );
    assert_eq!(st, 200);
    assert!(mcp_init.contains("protocolVersion"));

    let (st, mcp_list) = raw_http_request(
        &addr,
        "POST",
        "/mcp",
        Some(&addr),
        Some(&auth),
        Some(r#"{"jsonrpc":"2.0","id":2,"method":"tools/list","params":{}}"#),
    );
    assert_eq!(st, 200);
    assert!(mcp_list.contains("perform_action"));
    assert!(mcp_list.contains("run_command"));

    let (st, mcp_call) = raw_http_request(
        &addr,
        "POST",
        "/mcp",
        Some(&addr),
        Some(&auth),
        Some(
            r#"{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"get_tree","arguments":{"window":"focused"}}}"#,
        ),
    );
    assert_eq!(st, 200);
    assert!(mcp_call.contains("Aux Action 1"));

    stop.store(true, Ordering::Relaxed);
    ui_thread.join().expect("join ui thread");
    drop(gw);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn headless_control_host_serves_and_cleans_manifest_on_shutdown() {
    let dir = temp_runtime_dir("headless");
    let instances_dir = dir.join("instances");
    let stop = Arc::new(AtomicBool::new(false));
    let stop_bg = Arc::clone(&stop);
    let dir_bg = dir.clone();

    let host_thread = std::thread::spawn(move || {
        let cfg = ControlPlaneConfig::default()
            .with_app_name("headless-test-app")
            .with_http_loopback(true)
            .with_runtime_dir(dir_bg);
        run_headless_control_host(
            ControlTestApp::new("Headless"),
            cfg,
            800,
            600,
            None,
            None,
            Some(stop_bg),
        )
        .expect("run headless control host");
    });

    let manifest = (0..50)
        .find_map(|_| {
            std::thread::sleep(Duration::from_millis(20));
            select_manifest(&instances_dir, Some("headless-test-app"), None).ok()
        })
        .expect("discover headless manifest");
    assert!(manifest.headless);
    let auth = format!("Bearer {}", manifest.token.as_deref().expect("token"));

    let (st, status_body) = raw_http_request(
        &manifest.addr,
        "GET",
        "/status",
        Some(&manifest.addr),
        Some(&auth),
        None,
    );
    assert_eq!(st, 200);
    assert!(status_body.contains("\"headless\":true"));

    let (st, act_body) = raw_http_request(
        &manifest.addr,
        "POST",
        "/act",
        Some(&manifest.addr),
        Some(&auth),
        Some(r#"{"settle":true,"includeTree":true,"action":{"kind":"click","node":7001}}"#),
    );
    assert_eq!(st, 200);
    assert!(act_body.contains("Headless Action 1"));

    stop.store(true, Ordering::Relaxed);
    host_thread.join().expect("join headless host");
    assert!(select_manifest(&instances_dir, Some("headless-test-app"), None).is_err());
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn stale_manifest_pruned_on_closed_port_even_with_live_pid() {
    let dir = temp_runtime_dir("stale_prune");
    let instances_dir = dir.join("instances");
    std::fs::create_dir_all(&instances_dir).expect("mkdir");

    // 绑定一个临时端口后立即释放，模拟进程被强杀或 OS PID 复用后的陈旧清单
    let closed_port = {
        let l = std::net::TcpListener::bind("127.0.0.1:0").expect("bind temp");
        l.local_addr().expect("addr").port()
    };
    let stale_manifest = unbound_app::control_plane::InstanceManifest {
        app_name: "stale-test-app".to_owned(),
        pid: std::process::id(), // 故意使用当前存活 PID 模拟 OS PID 复用
        addr: format!("127.0.0.1:{closed_port}"),
        ipc_endpoint: None,
        token: Some("stale-token".to_owned()),
        no_auth: false,
        headless: false,
        started_at_ms: 1,
        executable: "stale-test-app".to_owned(),
        windows: Vec::new(),
    };
    let stale_path = instances_dir.join("stale-test-app-999999.json");
    std::fs::write(
        &stale_path,
        serde_json::to_vec(&stale_manifest).expect("json"),
    )
    .expect("write");
    assert!(stale_path.exists());

    // 启动真实存活网关
    let gw = ControlPlaneGateway::start(ControlPlaneConfig {
        app_name: "stale-test-app".to_owned(),
        policy: unbound_app::control_plane::ControlPlanePolicy::Enabled,
        transport: unbound_app::control_plane::ControlPlaneTransport::LoopbackHttp,
        no_auth: false,
        offscreen: false,
        headless: false,
        allow_test_injectors: false,
        runtime_dir: Some(dir.clone()),
    })
    .expect("start live gateway");

    // list_active_manifests 与 select_manifest 必须自动清理陈旧清单，且只选中唯一存活实例
    let selected = select_manifest(&instances_dir, Some("stale-test-app"), None)
        .expect("should auto-prune stale manifest and select live instance");
    assert_eq!(selected.addr, gw.tcp_addr().expect("tcp addr").to_string());
    assert!(!stale_path.exists(), "stale manifest file must be deleted");

    drop(gw);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn same_process_duplicate_manifest_path_rejected() {
    let dir = temp_runtime_dir("dup_guard");
    let gw1 = ControlPlaneGateway::start(ControlPlaneConfig {
        app_name: "dup-app".to_owned(),
        policy: unbound_app::control_plane::ControlPlanePolicy::Enabled,
        transport: unbound_app::control_plane::ControlPlaneTransport::LocalIpc,
        no_auth: true,
        offscreen: false,
        headless: false,
        allow_test_injectors: false,
        runtime_dir: Some(dir.clone()),
    })
    .expect("start first gateway");

    let err = ControlPlaneGateway::start(ControlPlaneConfig {
        app_name: "dup-app".to_owned(),
        policy: unbound_app::control_plane::ControlPlanePolicy::Enabled,
        transport: unbound_app::control_plane::ControlPlaneTransport::LocalIpc,
        no_auth: true,
        offscreen: false,
        headless: false,
        allow_test_injectors: false,
        runtime_dir: Some(dir.clone()),
    })
    .err()
    .expect("duplicate gateway on same manifest path must fail");
    assert_eq!(err.kind(), std::io::ErrorKind::AddrInUse);

    drop(gw1);
    // 销毁后应允许重新启动
    let gw2 = ControlPlaneGateway::start(ControlPlaneConfig {
        app_name: "dup-app".to_owned(),
        policy: unbound_app::control_plane::ControlPlanePolicy::Enabled,
        transport: unbound_app::control_plane::ControlPlaneTransport::LocalIpc,
        no_auth: true,
        offscreen: false,
        headless: false,
        allow_test_injectors: false,
        runtime_dir: Some(dir.clone()),
    })
    .expect("restart after drop must succeed");
    drop(gw2);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn staged_gesture_transient_protection_and_mcp_tools() {
    let dir = temp_runtime_dir("gesture_mcp");
    let cfg = ControlPlaneConfig::default()
        .with_app_name("gesture-mcp-app")
        .with_policy(ControlPlanePolicy::Enabled)
        .with_http_loopback(true)
        .with_test_injectors(true)
        .with_runtime_dir(dir.clone());
    let gw = ControlPlaneGateway::start(cfg).expect("start gateway");
    let addr = gw.tcp_addr().expect("tcp addr").to_string();
    let auth = format!("Bearer {}", gw.token().expect("token"));

    let handle = gw.register_window(WindowSummary {
        id: 1,
        title: "Gesture Window".to_owned(),
        is_main: true,
        is_focused: true,
        width: 800,
        height: 600,
    });

    let stop = Arc::new(AtomicBool::new(false));
    let stop_ui = Arc::clone(&stop);
    let ui_thread = std::thread::spawn(move || {
        let mut rt = AppRuntime::new(ControlTestApp::new("Gesture"), Vec2::new(800.0, 600.0));
        let _ = rt.frame(0.0);
        let mut shot: ScreenshotCallback<ControlTestApp> =
            Box::new(|_rt| Ok((2, 2, vec![200u8; 2 * 2 * 4])));

        while !stop_ui.load(Ordering::Relaxed) {
            handle.drain(&mut rt, 1, None, Some(&mut shot), None);
            std::thread::sleep(Duration::from_millis(5));
        }
    });

    // 1. 开启分阶段手势（语义锚点 + 偏移）
    let (st, begin_body) = raw_http_request(
        &addr,
        "POST",
        "/gesture",
        Some(&addr),
        Some(&auth),
        Some(
            r#"{"action":{"kind":"begin","target":{"kind":"node","node":7001,"anchor":"leftEdge","offset_dp":[2.0,0.0]}}}"#,
        ),
    );
    assert_eq!(st, 200);
    let begin_json: Value = serde_json::from_str(&begin_body).expect("begin json");
    assert_eq!(begin_json["ok"], json!(true));
    assert_eq!(begin_json["active"], json!(true));
    let session_id = begin_json["sessionId"]
        .as_str()
        .expect("sessionId")
        .to_owned();

    // 2. 手势中途只读查询 /drag/status、/gesture/status 与 /screenshot 绝不结束手势会话
    let (st, drag_body) =
        raw_http_request(&addr, "GET", "/drag/status", Some(&addr), Some(&auth), None);
    assert_eq!(st, 200);
    let drag_json: Value = serde_json::from_str(&drag_body).expect("drag json");
    assert_eq!(drag_json["sessionId"].as_str(), Some(session_id.as_str()));

    let (st, shot_body) =
        raw_http_request(&addr, "GET", "/screenshot", Some(&addr), Some(&auth), None);
    assert_eq!(st, 200);
    assert!(shot_body.contains("\"format\":\"png\""));

    let (st, status_body) = raw_http_request(
        &addr,
        "GET",
        "/gesture/status",
        Some(&addr),
        Some(&auth),
        None,
    );
    assert_eq!(st, 200);
    let status_json: Value = serde_json::from_str(&status_body).expect("status json");
    assert_eq!(status_json["active"], json!(true));
    assert_eq!(status_json["sessionId"].as_str(), Some(session_id.as_str()));

    // 3. 原始窗口坐标默认拒绝，仅在 allowRawCoords=true 时放行
    let (st_reject_raw, _) = raw_http_request(
        &addr,
        "POST",
        "/gesture",
        Some(&addr),
        Some(&auth),
        Some(
            r#"{"action":{"kind":"move","target":{"kind":"rawWindowPoint","window":1,"x":120.0,"y":60.0},"steps":2}}"#,
        ),
    );
    assert_eq!(st_reject_raw, 400);

    let (st_allow_raw, _) = raw_http_request(
        &addr,
        "POST",
        "/gesture",
        Some(&addr),
        Some(&auth),
        Some(
            r#"{"allowRawCoords":true,"action":{"kind":"move","target":{"kind":"rawWindowPoint","window":1,"x":120.0,"y":60.0},"steps":2}}"#,
        ),
    );
    assert_eq!(st_allow_raw, 200);

    // 4. hover / modifier / key / wheel / commit 全流程
    for payload in [
        r#"{"action":{"kind":"hover","ms":200}}"#,
        r#"{"action":{"kind":"modifier","alt":true,"shift":true}}"#,
        r#"{"action":{"kind":"key","key":"Tab","pressed":true}}"#,
        r#"{"action":{"kind":"wheel","dx":0.0,"dy":1.0}}"#,
    ] {
        let (st_step, body_step) = raw_http_request(
            &addr,
            "POST",
            "/gesture",
            Some(&addr),
            Some(&auth),
            Some(payload),
        );
        assert_eq!(st_step, 200, "step failed: {body_step}");
    }

    let (st_commit, commit_body) = raw_http_request(
        &addr,
        "POST",
        "/gesture",
        Some(&addr),
        Some(&auth),
        Some(r#"{"action":{"kind":"commit"}}"#),
    );
    assert_eq!(st_commit, 200);
    let commit_json: Value = serde_json::from_str(&commit_body).expect("commit json");
    assert_eq!(commit_json["active"], json!(false));

    // 5. MCP tools/list 与 4 个新增工具调用
    let (st, mcp_list) = raw_http_request(
        &addr,
        "POST",
        "/mcp",
        Some(&addr),
        Some(&auth),
        Some(r#"{"jsonrpc":"2.0","id":10,"method":"tools/list","params":{}}"#),
    );
    assert_eq!(st, 200);
    for tool_name in ["gesture", "dnd_inject", "clock_advance", "drag_status"] {
        assert!(
            mcp_list.contains(tool_name),
            "MCP tools/list missing `{tool_name}`"
        );
    }

    let (st, mcp_clock) = raw_http_request(
        &addr,
        "POST",
        "/mcp",
        Some(&addr),
        Some(&auth),
        Some(
            r#"{"jsonrpc":"2.0","id":11,"method":"tools/call","params":{"name":"clock_advance","arguments":{"ms":100}}}"#,
        ),
    );
    assert_eq!(st, 200);
    assert!(mcp_clock.contains("requestedMs"));

    let (st, mcp_drag) = raw_http_request(
        &addr,
        "POST",
        "/mcp",
        Some(&addr),
        Some(&auth),
        Some(
            r#"{"jsonrpc":"2.0","id":12,"method":"tools/call","params":{"name":"drag_status","arguments":{}}}"#,
        ),
    );
    assert_eq!(st, 200);
    assert!(mcp_drag.contains("pointerScreen"));

    stop.store(true, Ordering::Relaxed);
    ui_thread.join().expect("join ui thread");
    drop(gw);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn gesture_lease_timeout_auto_rolls_back_and_physical_preempts() {
    let dir = temp_runtime_dir("lease_preempt");
    let cfg = ControlPlaneConfig::default()
        .with_app_name("lease-preempt-app")
        .with_policy(ControlPlanePolicy::Enabled)
        .with_http_loopback(true)
        .with_test_injectors(true)
        .with_runtime_dir(dir.clone());
    let gw = ControlPlaneGateway::start(cfg).expect("start gateway");
    let addr = gw.tcp_addr().expect("tcp addr").to_string();
    let auth = format!("Bearer {}", gw.token().expect("token"));

    let handle = gw.register_window(WindowSummary {
        id: 1,
        title: "Lease Window".to_owned(),
        is_main: true,
        is_focused: true,
        width: 800,
        height: 600,
    });
    handle.set_gesture_lease_timeout_ms(500);

    let trigger_esc = Arc::new(AtomicBool::new(false));
    let trigger_ptr = Arc::new(AtomicBool::new(false));
    let esc_ui = Arc::clone(&trigger_esc);
    let ptr_ui = Arc::clone(&trigger_ptr);
    let stop = Arc::new(AtomicBool::new(false));
    let stop_ui = Arc::clone(&stop);

    let ui_thread = std::thread::spawn(move || {
        let mut rt = AppRuntime::new(ControlTestApp::new("Lease"), Vec2::new(800.0, 600.0));
        let _ = rt.frame(0.0);
        while !stop_ui.load(Ordering::Relaxed) {
            handle.drain(&mut rt, 1, None, None, None);
            if esc_ui.swap(false, Ordering::AcqRel) {
                let term = handle.preempt_physical_key_down(AppKey::Escape, &mut rt);
                assert_eq!(
                    term.map(|t| t.reason),
                    Some(GestureCancelReason::HumanEscapePreempt)
                );
            }
            if ptr_ui.swap(false, Ordering::AcqRel) {
                let term = handle.preempt_physical_pointer_down(&mut rt);
                assert_eq!(
                    term.map(|t| t.reason),
                    Some(GestureCancelReason::HumanPointerPreempt)
                );
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    });

    // 1. 开启手势后推进确定性虚拟时钟超过租约阈值 -> 自动安全回滚
    let (st, _) = raw_http_request(
        &addr,
        "POST",
        "/gesture",
        Some(&addr),
        Some(&auth),
        Some(r#"{"action":{"kind":"begin","target":{"kind":"node","node":7001}}}"#),
    );
    assert_eq!(st, 200);

    let (st, clock_body) = raw_http_request(
        &addr,
        "POST",
        "/clock/advance",
        Some(&addr),
        Some(&auth),
        Some(r#"{"ms":600}"#),
    );
    assert_eq!(st, 200);
    let clock_json: Value = serde_json::from_str(&clock_body).expect("clock json");
    assert_eq!(
        clock_json["expiredGesture"]["reason"].as_str(),
        Some("leaseExpired")
    );

    let (st, status_body) = raw_http_request(
        &addr,
        "GET",
        "/gesture/status",
        Some(&addr),
        Some(&auth),
        None,
    );
    assert_eq!(st, 200);
    let status_json: Value = serde_json::from_str(&status_body).expect("status json");
    assert_eq!(status_json["active"], json!(false));
    assert_eq!(
        status_json["lastTermination"]["reason"].as_str(),
        Some("leaseExpired")
    );

    // 2. 物理 Esc 抢占取消
    let (st, _) = raw_http_request(
        &addr,
        "POST",
        "/gesture",
        Some(&addr),
        Some(&auth),
        Some(r#"{"action":{"kind":"begin","target":{"kind":"node","node":7001}}}"#),
    );
    assert_eq!(st, 200);
    trigger_esc.store(true, Ordering::Release);
    std::thread::sleep(Duration::from_millis(40));
    let (st, status_esc) = raw_http_request(
        &addr,
        "GET",
        "/gesture/status",
        Some(&addr),
        Some(&auth),
        None,
    );
    assert_eq!(st, 200);
    let status_esc_json: Value = serde_json::from_str(&status_esc).expect("status esc");
    assert_eq!(status_esc_json["active"], json!(false));
    assert_eq!(
        status_esc_json["lastTermination"]["reason"].as_str(),
        Some("humanEscapePreempt")
    );

    // 3. 物理鼠标按下抢占取消
    let (st, _) = raw_http_request(
        &addr,
        "POST",
        "/gesture",
        Some(&addr),
        Some(&auth),
        Some(r#"{"action":{"kind":"begin","target":{"kind":"node","node":7001}}}"#),
    );
    assert_eq!(st, 200);
    trigger_ptr.store(true, Ordering::Release);
    std::thread::sleep(Duration::from_millis(40));
    let (st, status_ptr) = raw_http_request(
        &addr,
        "GET",
        "/gesture/status",
        Some(&addr),
        Some(&auth),
        None,
    );
    assert_eq!(st, 200);
    let status_ptr_json: Value = serde_json::from_str(&status_ptr).expect("status ptr");
    assert_eq!(status_ptr_json["active"], json!(false));
    assert_eq!(
        status_ptr_json["lastTermination"]["reason"].as_str(),
        Some("humanPointerPreempt")
    );

    stop.store(true, Ordering::Relaxed);
    ui_thread.join().expect("join ui thread");
    drop(gw);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn dnd_inject_drives_virtual_platform_dnd_and_release_mode_rejects_403() {
    // 1. 允许测试注入模式：验证 POST /dnd 驱动 VirtualPlatformDnD
    let dir_ok = temp_runtime_dir("dnd_ok");
    let cfg_ok = ControlPlaneConfig::default()
        .with_app_name("dnd-ok-app")
        .with_policy(ControlPlanePolicy::Enabled)
        .with_http_loopback(true)
        .with_test_injectors(true)
        .with_runtime_dir(dir_ok.clone());
    let gw_ok = ControlPlaneGateway::start(cfg_ok).expect("start ok gateway");
    let addr_ok = gw_ok.tcp_addr().expect("tcp addr").to_string();
    let auth_ok = format!("Bearer {}", gw_ok.token().expect("token"));

    let handle_ok = gw_ok.register_window(WindowSummary {
        id: 1,
        title: "DnD Window".to_owned(),
        is_main: true,
        is_focused: true,
        width: 800,
        height: 600,
    });
    let virtual_dnd = handle_ok.virtual_dnd();

    let stop = Arc::new(AtomicBool::new(false));
    let stop_ui = Arc::clone(&stop);
    let ui_thread = std::thread::spawn(move || {
        let mut rt = AppRuntime::new(ControlTestApp::new("DnD"), Vec2::new(800.0, 600.0));
        let _ = rt.frame(0.0);
        while !stop_ui.load(Ordering::Relaxed) {
            handle_ok.drain(&mut rt, 1, None, None, None);
            std::thread::sleep(Duration::from_millis(5));
        }
    });

    let (st, enter_body) = raw_http_request(
        &addr_ok,
        "POST",
        "/dnd",
        Some(&addr_ok),
        Some(&auth_ok),
        Some(
            r#"{"dnd":{"kind":"injectEnter","x":120,"y":80,"payload":{"files":["/tmp/sample.png"]},"integrity":"high","occluded":true}}"#,
        ),
    );
    assert_eq!(st, 200, "injectEnter failed: {enter_body}");
    let (st, _) = raw_http_request(
        &addr_ok,
        "POST",
        "/dnd",
        Some(&addr_ok),
        Some(&auth_ok),
        Some(r#"{"dnd":{"kind":"interrupt","interrupt":"captureLost"}}"#),
    );
    assert_eq!(st, 200);

    assert_eq!(
        virtual_dnd.current_process_integrity(),
        ProcessIntegrityLevel::High
    );
    assert!(virtual_dnd.is_occluded_by_external());
    assert_eq!(virtual_dnd.drain_external_drop_events().len(), 1);
    assert_eq!(virtual_dnd.drain_interrupts().len(), 1);

    let (st, drag_body) = raw_http_request(
        &addr_ok,
        "GET",
        "/drag/status",
        Some(&addr_ok),
        Some(&auth_ok),
        None,
    );
    assert_eq!(st, 200);
    assert!(drag_body.contains("\"occludedByExternal\":true"));

    stop.store(true, Ordering::Relaxed);
    ui_thread.join().expect("join dnd ui thread");
    drop(gw_ok);
    let _ = std::fs::remove_dir_all(dir_ok);

    // 2. Release 常规 GUI 安全模式（!headless && !allow_test_injectors）：拒绝 /dnd 与 /clock/advance 返回 403
    let dir_rel = temp_runtime_dir("release_guard");
    let cfg_rel = ControlPlaneConfig::default()
        .with_app_name("release-guard-app")
        .with_policy(ControlPlanePolicy::Enabled)
        .with_http_loopback(true)
        .with_headless(false)
        .with_test_injectors(false)
        .with_runtime_dir(dir_rel.clone());
    assert!(!cfg_rel.test_injectors_enabled());
    let gw_rel = ControlPlaneGateway::start(cfg_rel).expect("start release gateway");
    assert!(!gw_rel.test_injectors_enabled());
    let addr_rel = gw_rel.tcp_addr().expect("tcp addr").to_string();
    let auth_rel = format!("Bearer {}", gw_rel.token().expect("token"));

    for (path, body) in [
        ("/dnd", r#"{"dnd":{"kind":"injectLeave"}}"#),
        ("/dnd/inject-enter", r#"{"x":10,"y":20}"#),
        ("/clock/advance", r#"{"ms":100}"#),
    ] {
        let (st_forbidden, resp_body) = raw_http_request(
            &addr_rel,
            "POST",
            path,
            Some(&addr_rel),
            Some(&auth_rel),
            Some(body),
        );
        assert_eq!(
            st_forbidden, 403,
            "expected 403 for {path}, got {resp_body}"
        );
        assert!(
            resp_body.contains(TEST_INJECTORS_DISABLED_CODE),
            "expected error code in response: {resp_body}"
        );
    }

    // MCP 工具 dnd_inject 与 clock_advance 在 Release 常规 GUI 模式下同样拒绝
    for tool_req in [
        r#"{"jsonrpc":"2.0","id":21,"method":"tools/call","params":{"name":"dnd_inject","arguments":{"dnd":{"kind":"injectLeave"}}}}"#,
        r#"{"jsonrpc":"2.0","id":22,"method":"tools/call","params":{"name":"clock_advance","arguments":{"ms":50}}}"#,
    ] {
        let (st_mcp, mcp_body) = raw_http_request(
            &addr_rel,
            "POST",
            "/mcp",
            Some(&addr_rel),
            Some(&auth_rel),
            Some(tool_req),
        );
        assert_eq!(st_mcp, 200);
        assert!(
            mcp_body.contains(TEST_INJECTORS_DISABLED_CODE),
            "expected MCP rejection code: {mcp_body}"
        );
    }

    drop(gw_rel);
    let _ = std::fs::remove_dir_all(dir_rel);
}

const CANVAS_HOST_KEY: u64 = 8100;
const REGION_PAGE_KEY: u64 = 8101;
const REGION_SELECTION_KEY: u64 = 8102;
const REGION_BADGE_KEY: u64 = 8103;
const CURSOR_GRAB_KEY: u64 = 8104;
const TINY_INTERACTIVE_KEY: u64 = 8105;

struct PrimitivesTestApp {
    emit_tiny_violation: bool,
    emit_semantic_regions: bool,
}

impl PrimitivesTestApp {
    fn new(emit_tiny_violation: bool, emit_semantic_regions: bool) -> Self {
        Self {
            emit_tiny_violation,
            emit_semantic_regions,
        }
    }
}

struct PrimitivesTestState {
    last_resize: [f32; 2],
}

impl Application for PrimitivesTestApp {
    type State = PrimitivesTestState;

    fn init(&mut self, ctx: &mut AppContext) -> Self::State {
        PrimitivesTestState {
            last_resize: [ctx.viewport.x, ctx.viewport.y],
        }
    }

    fn reduce(
        &mut self,
        state: &mut Self::State,
        event: AppEvent,
        ctx: &mut AppContext,
    ) -> EventOutcome {
        match event {
            AppEvent::Resize { size } => {
                state.last_resize = [size.x, size.y];
                EventOutcome::new(DirtyFlags::ALL)
            }
            AppEvent::PointerMove { .. } => {
                if ctx.hovered == Some(CURSOR_GRAB_KEY) {
                    ctx.cursor = unbound_input::CursorKind::Grab;
                    EventOutcome::new(DirtyFlags::PAINT)
                } else {
                    EventOutcome::new(DirtyFlags::NONE)
                }
            }
            _ => EventOutcome::new(DirtyFlags::NONE),
        }
    }

    fn view(&mut self, state: &Self::State, ui: &mut ViewBuilder<'_>) {
        use accesskit::Role;
        use unbound_abi::RawNodeDesc;
        use unbound_app::prelude::{SemanticIntent, SemanticRegion, SemanticRegionSpace};

        // 1. 可悬停并触发 Grab 光标的交互节点
        let grab_rect = Rect::new(24.0, 24.0, 160.0, 44.0);
        let mut grab_btn = ButtonDesc::new(
            grab_rect,
            format!(
                "Viewport {:.0}x{:.0}",
                state.last_resize[0], state.last_resize[1]
            ),
        );
        grab_btn.variant = ButtonVariant::Primary;
        let ctrl = ui.ctx.control_state(CURSOR_GRAB_KEY, false, false);
        let out = emit_button(CURSOR_GRAB_KEY, &grab_btn, ctrl, &mut []);
        ui.push(CURSOR_GRAB_KEY, out);

        // 2. 带偏移的宿主容器，内部通过 register_semantic_region 上报多个逻辑子区（零额外 Taffy 节点）
        let host_desc = RawNodeDesc::container()
            .size(300.0, 200.0)
            .margin(unbound_abi::Edges {
                left: 40.0,
                top: 90.0,
                right: 0.0,
                bottom: 0.0,
            });
        ui.declare_semantics(
            CANVAS_HOST_KEY,
            SemanticIntent::new(Role::Group, "Custom Canvas Host"),
        );
        ui.container(CANVAS_HOST_KEY, host_desc, |canvas_ui| {
            if self.emit_semantic_regions {
                canvas_ui.register_semantic_region(
                    SemanticRegion::new(
                        REGION_PAGE_KEY,
                        Role::Document,
                        "Surface Layer 1",
                        Rect::new(10.0, 12.0, 220.0, 140.0),
                    )
                    .with_value("125%")
                    .with_z_index(10)
                    .with_tag("surface")
                    .with_tag("primary"),
                );
                canvas_ui.register_semantic_region(
                    SemanticRegion::new(
                        REGION_SELECTION_KEY,
                        Role::Label,
                        "Active Selection",
                        Rect::new(24.0, 32.0, 100.0, 20.0),
                    )
                    .with_parent(REGION_PAGE_KEY)
                    .with_value("Selected Text")
                    .with_z_index(20)
                    .with_tag("selection"),
                );
                canvas_ui.register_semantic_region(
                    SemanticRegion::new(
                        REGION_BADGE_KEY,
                        Role::Status,
                        "Viewport Overlay Badge",
                        Rect::new(500.0, 16.0, 80.0, 24.0),
                    )
                    .with_space(SemanticRegionSpace::Viewport)
                    .with_z_index(30)
                    .with_tag("overlay"),
                );
            }
        });

        // 3. 可选触发无头几何规则断言失败的极小交互目标（< 24x24）
        if self.emit_tiny_violation {
            let tiny_desc = RawNodeDesc::container()
                .size(12.0, 12.0)
                .flags(unbound_abi::NodeFlags::INTERACTIVE);
            ui.container(TINY_INTERACTIVE_KEY, tiny_desc, |_| {});
        }
    }
}

#[test]
fn hover_cursor_clipboard_resize_inspect_http_and_mcp_roundtrip() {
    let dir = temp_runtime_dir("five_primitives");
    let cfg = ControlPlaneConfig::default()
        .with_app_name("five-primitives-app")
        .with_policy(ControlPlanePolicy::Enabled)
        .with_http_loopback(true)
        .with_headless(true)
        .with_test_injectors(true)
        .with_runtime_dir(dir.clone());
    let gw = ControlPlaneGateway::start(cfg).expect("start gateway");
    let addr = gw.tcp_addr().expect("tcp addr").to_string();
    let token = gw.token().expect("token").to_owned();
    let auth = format!("Bearer {token}");

    let handle = gw.register_window(WindowSummary {
        id: 1,
        title: "Primitives Main".to_owned(),
        is_main: true,
        is_focused: true,
        width: 800,
        height: 600,
    });

    let stop = Arc::new(AtomicBool::new(false));
    let stop_ui = Arc::clone(&stop);
    let ui_thread = std::thread::spawn(move || {
        let mut rt = AppRuntime::new(PrimitivesTestApp::new(false, true), Vec2::new(800.0, 600.0));
        let _ = rt.frame(0.0);
        while !stop_ui.load(Ordering::Relaxed) {
            handle.drain(&mut rt, 1, None, None, None);
            std::thread::sleep(Duration::from_millis(5));
        }
    });

    // 1. 初始 GET /cursor 应为 default
    let (st, cur0_body) = raw_http_request(&addr, "GET", "/cursor", Some(&addr), Some(&auth), None);
    assert_eq!(st, 200, "initial cursor failed: {cur0_body}");
    let cur0: Value = serde_json::from_str(&cur0_body).expect("cursor json");
    assert_eq!(cur0["kind"], json!("default"));

    // 2. POST /hover 悬停到 CURSOR_GRAB_KEY（无按键、不启动手势），应切为 grab 光标并推进时钟
    let (st, hover_body) = raw_http_request(
        &addr,
        "POST",
        "/hover",
        Some(&addr),
        Some(&auth),
        Some(&format!(
            r#"{{"node":{CURSOR_GRAB_KEY},"holdMs":64,"settle":true}}"#
        )),
    );
    assert_eq!(st, 200, "hover failed: {hover_body}");
    let hover_json: Value = serde_json::from_str(&hover_body).expect("hover json");
    assert_eq!(hover_json["ok"], json!(true));
    assert_eq!(hover_json["hoveredNode"], json!(CURSOR_GRAB_KEY));
    assert_eq!(hover_json["cursor"]["kind"], json!("grab"));

    // 验证手势状态仍为非活跃（hover 不依赖 gesture begin）
    let (st, gstat_body) = raw_http_request(
        &addr,
        "GET",
        "/gesture/status",
        Some(&addr),
        Some(&auth),
        None,
    );
    assert_eq!(st, 200);
    let gstat: Value = serde_json::from_str(&gstat_body).expect("gesture status");
    assert_eq!(gstat["active"], json!(false));

    // GET /cursor 只读回读与 hover 一致
    let (st, cur1_body) = raw_http_request(&addr, "GET", "/cursor", Some(&addr), Some(&auth), None);
    assert_eq!(st, 200);
    let cur1: Value = serde_json::from_str(&cur1_body).expect("cursor1 json");
    assert_eq!(cur1["kind"], json!("grab"));
    assert_eq!(cur1["hoveredNode"], json!(CURSOR_GRAB_KEY));

    // 3. GET/POST /clipboard（读空 -> set -> get -> write -> clear -> 读空）
    let (st, clip0_body) =
        raw_http_request(&addr, "GET", "/clipboard", Some(&addr), Some(&auth), None);
    assert_eq!(st, 200, "clipboard get failed: {clip0_body}");
    let clip0: Value = serde_json::from_str(&clip0_body).expect("clip0");
    assert_eq!(clip0["ok"], json!(true));
    assert!(clip0.get("text").is_none() || clip0["text"].is_null());

    let (st, clip1_body) = raw_http_request(
        &addr,
        "POST",
        "/clipboard",
        Some(&addr),
        Some(&auth),
        Some(r#"{"op":"set","text":"alpha beta 123"}"#),
    );
    assert_eq!(st, 200, "clipboard set failed: {clip1_body}");
    let clip1: Value = serde_json::from_str(&clip1_body).expect("clip1");
    assert_eq!(clip1["text"], json!("alpha beta 123"));

    let (st, clip2_body) =
        raw_http_request(&addr, "GET", "/clipboard", Some(&addr), Some(&auth), None);
    assert_eq!(st, 200);
    let clip2: Value = serde_json::from_str(&clip2_body).expect("clip2");
    assert_eq!(clip2["text"], json!("alpha beta 123"));

    let (st, clip3_body) = raw_http_request(
        &addr,
        "POST",
        "/clipboard",
        Some(&addr),
        Some(&auth),
        Some(r#"{"op":"clear"}"#),
    );
    assert_eq!(st, 200);
    let clip3: Value = serde_json::from_str(&clip3_body).expect("clip3");
    assert!(clip3.get("text").is_none() || clip3["text"].is_null());

    // 4. POST /resize 动态修改尺寸与 scaleFactor，并验证 WindowSummary 立即同步
    let (st, resize_body) = raw_http_request(
        &addr,
        "POST",
        "/resize",
        Some(&addr),
        Some(&auth),
        Some(r#"{"width":1024,"height":768,"scaleFactor":1.5,"settle":true}"#),
    );
    assert_eq!(st, 200, "resize failed: {resize_body}");
    let resize_json: Value = serde_json::from_str(&resize_body).expect("resize json");
    assert_eq!(resize_json["ok"], json!(true));
    assert_eq!(resize_json["logicalSize"], json!([1024.0, 768.0]));
    assert_eq!(resize_json["physicalSize"], json!([1536, 1152]));
    assert_eq!(resize_json["scaleFactor"], json!(1.5));

    let (st, win_body) = raw_http_request(&addr, "GET", "/windows", Some(&addr), Some(&auth), None);
    assert_eq!(st, 200);
    let wins: Value = serde_json::from_str(&win_body).expect("windows json");
    assert_eq!(wins[0]["width"], json!(1536));
    assert_eq!(wins[0]["height"], json!(1152));

    // 5. GET /inspect 导出 7 条几何规则结果与全量语义树（含 register_semantic_region 节点）
    let (st, inspect_body) =
        raw_http_request(&addr, "GET", "/inspect", Some(&addr), Some(&auth), None);
    assert_eq!(st, 200, "inspect failed: {inspect_body}");
    let inspect_json: Value = serde_json::from_str(&inspect_body).expect("inspect json");
    assert_eq!(inspect_json["windowId"], json!(1));
    assert_eq!(inspect_json["viewport"], json!([1024.0, 768.0]));
    assert_eq!(inspect_json["physicalViewport"], json!([1536.0, 1152.0]));
    assert_eq!(inspect_json["scaleFactor"], json!(1.5));
    assert_eq!(inspect_json["clean"], json!(true));
    assert_eq!(
        inspect_json["diagnostics"].as_array().map_or(99, Vec::len),
        0
    );

    let nodes = inspect_json["tree"]["nodes"]
        .as_array()
        .expect("inspect tree nodes");
    let page_node = nodes
        .iter()
        .find(|n| n["id"] == json!(REGION_PAGE_KEY))
        .expect("REGION_PAGE_KEY visible in inspect");
    assert_eq!(page_node["role"], json!("Document"));
    assert_eq!(page_node["label"], json!("Surface Layer 1"));
    assert_eq!(page_node["value"], json!("125%"));
    assert_eq!(page_node["zIndex"], json!(10));
    assert_eq!(page_node["tags"], json!(["surface", "primary"]));
    // ParentLocal 坐标应已按宿主容器偏移 (40, 90) 平移至 (50, 102)
    assert_eq!(page_node["bounds"][0], json!(50.0));
    assert_eq!(page_node["bounds"][1], json!(102.0));
    // 子区 REGION_SELECTION_KEY 应挂在 REGION_PAGE_KEY 之下
    assert!(
        page_node["children"]
            .as_array()
            .is_some_and(|c| c.contains(&json!(REGION_SELECTION_KEY)))
    );

    let badge_node = nodes
        .iter()
        .find(|n| n["id"] == json!(REGION_BADGE_KEY))
        .expect("REGION_BADGE_KEY visible in inspect");
    assert_eq!(badge_node["bounds"], json!([500.0, 16.0, 580.0, 40.0]));
    assert_eq!(badge_node["zIndex"], json!(30));
    assert_eq!(badge_node["tags"], json!(["overlay"]));

    // 6. MCP tools/list 包含全部 5 个新工具，且 tools/call 全部打通
    let (st, list_body) = raw_http_request(
        &addr,
        "POST",
        "/mcp",
        Some(&addr),
        Some(&auth),
        Some(r#"{"jsonrpc":"2.0","id":100,"method":"tools/list","params":{}}"#),
    );
    assert_eq!(st, 200);
    let list_json: Value = serde_json::from_str(&list_body).expect("tools/list");
    let tool_names: Vec<&str> = list_json["result"]["tools"]
        .as_array()
        .expect("tools array")
        .iter()
        .filter_map(|t| t["name"].as_str())
        .collect();
    for expected in ["hover", "cursor", "clipboard", "resize", "inspect"] {
        assert!(
            tool_names.contains(&expected),
            "MCP tools/list missing `{expected}`"
        );
    }

    let (st, mcp_clip) = raw_http_request(
        &addr,
        "POST",
        "/mcp",
        Some(&addr),
        Some(&auth),
        Some(
            r#"{"jsonrpc":"2.0","id":101,"method":"tools/call","params":{"name":"clipboard","arguments":{"op":"write","text":"mcp-payload"}}}"#,
        ),
    );
    assert_eq!(st, 200);
    assert!(
        mcp_clip.contains("mcp-payload"),
        "unexpected mcp clipboard: {mcp_clip}"
    );

    let (st, mcp_inspect) = raw_http_request(
        &addr,
        "POST",
        "/mcp",
        Some(&addr),
        Some(&auth),
        Some(
            r#"{"jsonrpc":"2.0","id":102,"method":"tools/call","params":{"name":"inspect","arguments":{}}}"#,
        ),
    );
    assert_eq!(st, 200);
    assert!(
        mcp_inspect.contains("Surface Layer 1"),
        "unexpected mcp inspect: {mcp_inspect}"
    );

    // 7. ctl CLI 子命令端到端验证（hover / cursor / clipboard / resize / inspect）
    for cli_args in [
        vec!["--addr", &addr, "--token", &token, "--json", "cursor"],
        vec![
            "--addr",
            &addr,
            "--token",
            &token,
            "--json",
            "clipboard",
            "set",
            "cli-text",
        ],
        vec![
            "--addr",
            &addr,
            "--token",
            &token,
            "--json",
            "clipboard",
            "get",
        ],
        vec![
            "--addr", &addr, "--token", &token, "--json", "resize", "900", "640", "--scale", "1.0",
        ],
        vec!["--addr", &addr, "--token", &token, "--json", "inspect"],
    ] {
        let owned: Vec<String> = cli_args.into_iter().map(str::to_owned).collect();
        unbound_app::ctl::run_ctl_args(&owned, None)
            .unwrap_or_else(|e| panic!("ctl command {owned:?} failed: {e}"));
    }

    stop.store(true, Ordering::Relaxed);
    ui_thread.join().expect("join ui thread");
    drop(gw);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn hover_and_resize_error_boundaries_enforce_zero_silent_skip() {
    let dir = temp_runtime_dir("primitives_errors");
    let cfg = ControlPlaneConfig::default()
        .with_app_name("primitives-errors-app")
        .with_policy(ControlPlanePolicy::Enabled)
        .with_http_loopback(true)
        .with_headless(true)
        .with_test_injectors(true)
        .with_runtime_dir(dir.clone());
    let gw = ControlPlaneGateway::start(cfg).expect("start gateway");
    let addr = gw.tcp_addr().expect("tcp addr").to_string();
    let auth = format!("Bearer {}", gw.token().expect("token"));

    let handle = gw.register_window(WindowSummary {
        id: 1,
        title: "Boundary Main".to_owned(),
        is_main: true,
        is_focused: true,
        width: 800,
        height: 600,
    });

    let stop = Arc::new(AtomicBool::new(false));
    let stop_ui = Arc::clone(&stop);
    let ui_thread = std::thread::spawn(move || {
        let mut rt = AppRuntime::new(
            PrimitivesTestApp::new(false, false),
            Vec2::new(800.0, 600.0),
        );
        let _ = rt.frame(0.0);
        while !stop_ui.load(Ordering::Relaxed) {
            handle.drain(&mut rt, 1, None, None, None);
            std::thread::sleep(Duration::from_millis(5));
        }
    });

    // hover 缺少 node 与 target -> 必须显式报错
    let (st, body) = raw_http_request(
        &addr,
        "POST",
        "/hover",
        Some(&addr),
        Some(&auth),
        Some("{}"),
    );
    assert_eq!(st, 400, "empty hover must fail: {body}");

    // hover 原始坐标未开 allowRawCoords -> 必须显式报错
    let (st, body) = raw_http_request(
        &addr,
        "POST",
        "/hover",
        Some(&addr),
        Some(&auth),
        Some(r#"{"target":{"kind":"rawWindowPoint","window":1,"x":40.0,"y":40.0}}"#),
    );
    assert_eq!(
        st, 400,
        "raw coords without allowRawCoords must fail: {body}"
    );
    assert!(body.contains("allowRawCoords"), "unexpected error: {body}");

    // hover 开启 allowRawCoords 后允许原始坐标
    let (st, body) = raw_http_request(
        &addr,
        "POST",
        "/hover",
        Some(&addr),
        Some(&auth),
        Some(
            r#"{"target":{"kind":"rawWindowPoint","window":1,"x":40.0,"y":40.0},"allowRawCoords":true}"#,
        ),
    );
    assert_eq!(
        st, 200,
        "raw coords with allowRawCoords should succeed: {body}"
    );

    // hover 不存在的节点 -> 必须显式报错
    let (st, body) = raw_http_request(
        &addr,
        "POST",
        "/hover",
        Some(&addr),
        Some(&auth),
        Some(r#"{"node":99999999}"#),
    );
    assert_eq!(st, 400, "missing node hover must fail: {body}");

    // resize 宽高为 0 或非法缩放因子 -> 必须显式报错
    for bad_resize in [
        r#"{"width":0,"height":600}"#,
        r#"{"width":800,"height":0}"#,
        r#"{"width":800,"height":600,"scaleFactor":0.0}"#,
        r#"{"width":800,"height":600,"scaleFactor":12.0}"#,
    ] {
        let (st, body) = raw_http_request(
            &addr,
            "POST",
            "/resize",
            Some(&addr),
            Some(&auth),
            Some(bad_resize),
        );
        assert_eq!(st, 400, "bad resize {bad_resize} must fail: {body}");
    }

    stop.store(true, Ordering::Relaxed);
    ui_thread.join().expect("join ui thread");
    drop(gw);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn semantic_region_zero_layout_overhead_and_inspect_detects_geometry_violations() {
    // 1. 对比关闭 vs 开启 3 个 SemanticRegion：UiWorld 布局节点数必须严格相等（零 Taffy 重排增量）
    let mut rt_without = AppRuntime::new(
        PrimitivesTestApp::new(false, false),
        Vec2::new(800.0, 600.0),
    );
    let _ = rt_without.frame(0.0);
    let (_, rep_without) = rt_without.inspect_geometry();

    let mut rt_with = AppRuntime::new(PrimitivesTestApp::new(false, true), Vec2::new(800.0, 600.0));
    let _ = rt_with.frame(0.0);
    let (_, rep_with) = rt_with.inspect_geometry();

    assert_eq!(
        rep_without.nodes, rep_with.nodes,
        "register_semantic_region must not allocate extra UiWorld/Taffy layout nodes"
    );
    assert!(rep_with.is_clean(), "expected clean geometry report");
    assert!(rt_with.semantics().get(REGION_PAGE_KEY).is_some());
    assert!(rt_with.semantics().get(REGION_SELECTION_KEY).is_some());
    assert!(rt_with.semantics().get(REGION_BADGE_KEY).is_some());

    // 2. 开启 12x12 极小交互目标，验证 GET /inspect 捕获 AssertInteractiveTargetSize 违规
    let dir = temp_runtime_dir("inspect_violation");
    let cfg = ControlPlaneConfig::default()
        .with_app_name("inspect-violation-app")
        .with_policy(ControlPlanePolicy::Enabled)
        .with_http_loopback(true)
        .with_headless(true)
        .with_test_injectors(true)
        .with_runtime_dir(dir.clone());
    let gw = ControlPlaneGateway::start(cfg).expect("start gateway");
    let addr = gw.tcp_addr().expect("tcp addr").to_string();
    let auth = format!("Bearer {}", gw.token().expect("token"));

    let handle = gw.register_window(WindowSummary {
        id: 1,
        title: "Violation Window".to_owned(),
        is_main: true,
        is_focused: true,
        width: 800,
        height: 600,
    });

    let stop = Arc::new(AtomicBool::new(false));
    let stop_ui = Arc::clone(&stop);
    let ui_thread = std::thread::spawn(move || {
        let mut rt = AppRuntime::new(PrimitivesTestApp::new(true, true), Vec2::new(800.0, 600.0));
        let _ = rt.frame(0.0);
        while !stop_ui.load(Ordering::Relaxed) {
            handle.drain(&mut rt, 1, None, None, None);
            std::thread::sleep(Duration::from_millis(5));
        }
    });

    let (st, inspect_body) =
        raw_http_request(&addr, "GET", "/inspect", Some(&addr), Some(&auth), None);
    assert_eq!(st, 200, "inspect failed: {inspect_body}");
    let inspect_json: Value = serde_json::from_str(&inspect_body).expect("inspect json");
    assert_eq!(inspect_json["clean"], json!(false));
    let diags = inspect_json["diagnostics"].as_array().expect("diagnostics");
    assert!(
        diags
            .iter()
            .any(|d| d["rule"] == json!("AssertInteractiveTargetSize")
                && d["node"] == json!(TINY_INTERACTIVE_KEY)),
        "expected AssertInteractiveTargetSize for tiny button, got: {diags:?}"
    );

    stop.store(true, Ordering::Relaxed);
    ui_thread.join().expect("join ui thread");
    drop(gw);
    let _ = std::fs::remove_dir_all(dir);
}

/// 单元测试：`ctl key` 参数解析覆盖按键名、修饰键组合、`--no-settle` 与非法参数拒收。
#[test]
fn ctl_parse_key_args_supports_modifiers_and_no_settle() {
    use unbound_app::ctl::parse_key_args;

    let args: Vec<String> = vec!["PageDown".into()];
    let req = parse_key_args(&args).expect("parse PageDown");
    assert_eq!(req.key, "PageDown");
    assert!(
        !req.modifiers.ctrl && !req.modifiers.shift && !req.modifiers.alt && !req.modifiers.meta
    );
    assert!(req.settle);

    let args: Vec<String> = vec![
        "a".into(),
        "--modifiers".into(),
        "ctrl,shift,alt".into(),
        "--no-settle".into(),
    ];
    let req = parse_key_args(&args).expect("parse combo with modifiers");
    assert_eq!(req.key, "a");
    assert!(req.modifiers.ctrl);
    assert!(req.modifiers.shift);
    assert!(req.modifiers.alt);
    assert!(!req.modifiers.meta);
    assert!(!req.settle);

    let empty: Vec<String> = Vec::new();
    assert!(parse_key_args(&empty).is_err(), "missing key must fail");

    let bad_mod: Vec<String> = vec!["Escape".into(), "--modifiers".into(), "hyper".into()];
    assert!(
        parse_key_args(&bad_mod).is_err(),
        "unknown modifier must fail"
    );
}

/// 集成测试：顶层 `POST /key` 与 MCP `key` 原语无需启动 `gesture` 会话即可注入按键与修饰键，
/// 并正确记录复现步骤与拒绝未知按键名。
#[test]
fn control_plane_top_level_key_http_and_mcp_dispatch_without_gesture() {
    use std::sync::Mutex;
    use unbound_app::{AppKey, Modifiers};

    struct KeyRecorderApp {
        log: Arc<Mutex<Vec<(AppKey, bool, Modifiers)>>>,
    }

    impl Application for KeyRecorderApp {
        type State = ();

        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {}

        fn reduce(
            &mut self,
            _state: &mut Self::State,
            event: AppEvent,
            _ctx: &mut AppContext,
        ) -> EventOutcome {
            if let AppEvent::Key {
                key,
                pressed,
                modifiers,
            } = event
            {
                self.log
                    .lock()
                    .expect("key log lock")
                    .push((key, pressed, modifiers));
                return EventOutcome::new(DirtyFlags::PAINT);
            }
            EventOutcome::new(DirtyFlags::NONE)
        }

        fn view(&mut self, _state: &Self::State, _ui: &mut ViewBuilder<'_>) {}
    }

    let log: Arc<Mutex<Vec<(AppKey, bool, Modifiers)>>> = Arc::new(Mutex::new(Vec::new()));
    let app_log = Arc::clone(&log);

    let dir = temp_runtime_dir("top_level_key");
    let cfg = ControlPlaneConfig::default()
        .with_app_name("top-level-key-app")
        .with_policy(ControlPlanePolicy::Enabled)
        .with_http_loopback(true)
        .with_headless(true)
        .with_test_injectors(true)
        .with_runtime_dir(dir.clone());
    let gw = ControlPlaneGateway::start(cfg).expect("start gateway");
    let addr = gw.tcp_addr().expect("tcp addr").to_string();
    let auth = format!("Bearer {}", gw.token().expect("token"));

    let handle = gw.register_window(WindowSummary {
        id: 1,
        title: "Key Window".to_owned(),
        is_main: true,
        is_focused: true,
        width: 800,
        height: 600,
    });

    let stop = Arc::new(AtomicBool::new(false));
    let stop_ui = Arc::clone(&stop);
    let ui_thread = std::thread::spawn(move || {
        let mut rt = AppRuntime::new(KeyRecorderApp { log: app_log }, Vec2::new(800.0, 600.0));
        let _ = rt.frame(0.0);
        while !stop_ui.load(Ordering::Relaxed) {
            let mut steps = Vec::new();
            handle.drain(&mut rt, 1, None, None, Some(&mut steps));
            std::thread::sleep(Duration::from_millis(5));
        }
    });

    // 1. HTTP POST /key：直接发送 PageDown（无 gesture 会话）
    let (st, body) = raw_http_request(
        &addr,
        "POST",
        "/key",
        Some(&addr),
        Some(&auth),
        Some(r#"{"key":"PageDown"}"#),
    );
    assert_eq!(st, 200, "POST /key PageDown failed: {body}");
    let v: Value = serde_json::from_str(&body).expect("key outcome json");
    assert_eq!(v["ok"], json!(true));
    assert_eq!(v["key"], json!("PageDown"));

    // 2. HTTP POST /key：发送带 ctrl+shift+alt 修饰键的 'a' 且关闭 settle
    let (st, body) = raw_http_request(
        &addr,
        "POST",
        "/key",
        Some(&addr),
        Some(&auth),
        Some(r#"{"key":"a","modifiers":{"ctrl":true,"shift":true,"alt":true},"settle":false}"#),
    );
    assert_eq!(st, 200, "POST /key combo failed: {body}");
    let v: Value = serde_json::from_str(&body).expect("combo outcome json");
    assert_eq!(v["ok"], json!(true));
    assert_eq!(v["settledFrames"], json!(0));
    assert_eq!(v["modifiers"]["ctrl"], json!(true));
    assert_eq!(v["modifiers"]["shift"], json!(true));
    assert_eq!(v["modifiers"]["alt"], json!(true));

    // 3. HTTP POST /key：非法按键名返回错误
    let (st, _body) = raw_http_request(
        &addr,
        "POST",
        "/key",
        Some(&addr),
        Some(&auth),
        Some(r#"{"key":"NotARealKeyName"}"#),
    );
    assert_ne!(st, 200, "unsupported key name must fail");

    // 4. MCP tools/list 包含 `key` 且 tools/call `key` 正常派发 Escape
    let (st, list_body) = raw_http_request(
        &addr,
        "POST",
        "/mcp",
        Some(&addr),
        Some(&auth),
        Some(r#"{"jsonrpc":"2.0","id":1,"method":"tools/list","params":{}}"#),
    );
    assert_eq!(st, 200, "mcp tools/list failed: {list_body}");
    let list_json: Value = serde_json::from_str(&list_body).expect("mcp list json");
    let tools = list_json["result"]["tools"]
        .as_array()
        .expect("tools array");
    assert!(
        tools.iter().any(|t| t["name"] == json!("key")),
        "MCP tools/list must expose top-level `key` tool"
    );

    let (st, call_body) = raw_http_request(
        &addr,
        "POST",
        "/mcp",
        Some(&addr),
        Some(&auth),
        Some(
            r#"{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"key","arguments":{"key":"Escape"}}}"#,
        ),
    );
    assert_eq!(st, 200, "mcp key call failed: {call_body}");
    let call_json: Value = serde_json::from_str(&call_body).expect("mcp call json");
    assert!(
        call_json["error"].is_null(),
        "mcp key call returned error: {call_json}"
    );

    // 校验应用实际收到的按键事件序列（每次按键包含 pressed=true 与 pressed=false）
    let events = log.lock().expect("read key log").clone();
    assert_eq!(
        events.len(),
        6,
        "expected 3 key taps (6 events), got {events:?}"
    );
    assert_eq!(events[0], (AppKey::PageDown, true, Modifiers::default()));
    assert_eq!(events[1], (AppKey::PageDown, false, Modifiers::default()));
    let combo_mods = Modifiers {
        ctrl: true,
        shift: true,
        alt: true,
        meta: false,
    };
    assert_eq!(events[2], (AppKey::Character('a'), true, combo_mods));
    assert_eq!(events[3], (AppKey::Character('a'), false, combo_mods));
    assert_eq!(events[4], (AppKey::Escape, true, Modifiers::default()));
    assert_eq!(events[5], (AppKey::Escape, false, Modifiers::default()));

    stop.store(true, Ordering::Relaxed);
    ui_thread.join().expect("join ui thread");
    drop(gw);
    let _ = std::fs::remove_dir_all(dir);
}

fn raw_http_request_with_origin(
    addr: &str,
    method: &str,
    path: &str,
    host: Option<&str>,
    origin: Option<&str>,
    auth_header: Option<&str>,
    body: Option<&str>,
) -> (u16, String) {
    let mut stream = TcpStream::connect(addr).expect("connect loopback gateway");
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .expect("set read timeout");
    let body_bytes = body.unwrap_or("").as_bytes();
    let mut req = format!("{method} {path} HTTP/1.1\r\nConnection: close\r\n");
    if let Some(h) = host {
        req.push_str(&format!("Host: {h}\r\n"));
    }
    if let Some(o) = origin {
        req.push_str(&format!("Origin: {o}\r\n"));
    }
    if let Some(a) = auth_header {
        req.push_str(&format!("Authorization: {a}\r\n"));
    }
    if !body_bytes.is_empty() || method == "POST" {
        req.push_str("Content-Type: application/json\r\n");
        req.push_str(&format!("Content-Length: {}\r\n", body_bytes.len()));
    }
    req.push_str("\r\n");
    stream.write_all(req.as_bytes()).expect("write header");
    if !body_bytes.is_empty() {
        stream.write_all(body_bytes).expect("write body");
    }
    stream.flush().expect("flush");

    let mut raw = String::new();
    stream.read_to_string(&mut raw).expect("read response");
    let (head, resp_body) = raw.split_once("\r\n\r\n").expect("http separator");
    let status = head
        .lines()
        .next()
        .and_then(|l| l.split_whitespace().nth(1))
        .and_then(|s| s.parse::<u16>().ok())
        .expect("http status code");
    (status, resp_body.to_owned())
}

#[test]
fn kill_switch_priority_matrix_overrides_enabled_and_auto_policies() {
    use unbound_app::control_plane::{is_kill_switch_active, resolve_effective_enabled};

    // 1. Kill Switch 激活等价类（UNBOUND_CONTROL_PLANE 与 UNBOUND_CTL，含大小写与空白边界）
    for off_val in ["off", "0", "false", "OFF", " False ", " 0 "] {
        assert!(
            is_kill_switch_active(Some(off_val), None),
            "UNBOUND_CONTROL_PLANE={off_val:?} must activate kill switch"
        );
        assert!(
            is_kill_switch_active(Some(off_val), Some("1")),
            "UNBOUND_CONTROL_PLANE={off_val:?} must win even when UNBOUND_CTL=1"
        );
    }
    for off_val in ["0", "false", "off", "FALSE", " off "] {
        assert!(
            is_kill_switch_active(None, Some(off_val)),
            "UNBOUND_CTL={off_val:?} must activate kill switch"
        );
        assert!(
            is_kill_switch_active(Some("1"), Some(off_val)),
            "UNBOUND_CTL={off_val:?} must win even when UNBOUND_CONTROL_PLANE=1"
        );
        assert!(
            is_kill_switch_active(Some("on"), Some(off_val)),
            "UNBOUND_CTL={off_val:?} must win even when UNBOUND_CONTROL_PLANE=on"
        );
    }

    // 2. Kill Switch 非激活等价类
    for (cp, ctl) in [
        (None, None),
        (Some("1"), None),
        (Some("on"), Some("1")),
        (Some("true"), Some("true")),
        (Some(""), None),
        (Some("auto"), Some("enabled")),
    ] {
        assert!(
            !is_kill_switch_active(cp, ctl),
            "({cp:?}, {ctl:?}) must not activate kill switch"
        );
    }

    // 3. Kill Switch 压过 ControlPlanePolicy::Enabled 与 ControlPlanePolicy::Auto（含 Debug + --ctl）
    let empty_args: Vec<String> = vec!["my-app".to_owned()];
    let ctl_args: Vec<String> = vec!["my-app".to_owned(), "--ctl".to_owned()];
    for policy in [ControlPlanePolicy::Enabled, ControlPlanePolicy::Auto] {
        for is_debug in [false, true] {
            for args in [&empty_args, &ctl_args] {
                for off_val in ["off", "0", "false", "OFF"] {
                    assert!(
                        !resolve_effective_enabled(policy, is_debug, args, Some(off_val), None),
                        "UNBOUND_CONTROL_PLANE={off_val} must override {policy:?}"
                    );
                }
                for off_val in ["0", "false", "off"] {
                    assert!(
                        !resolve_effective_enabled(policy, is_debug, args, None, Some(off_val)),
                        "UNBOUND_CTL={off_val} must override {policy:?}"
                    );
                }
            }
        }
    }

    // 4. 未设置或设为 `1` 时按策略正常放行
    assert!(resolve_effective_enabled(
        ControlPlanePolicy::Enabled,
        false,
        &empty_args,
        None,
        None,
    ));
    assert!(resolve_effective_enabled(
        ControlPlanePolicy::Enabled,
        false,
        &empty_args,
        Some("1"),
        Some("1"),
    ));
    assert!(!resolve_effective_enabled(
        ControlPlanePolicy::Auto,
        false,
        &empty_args,
        None,
        None,
    ));
    assert!(resolve_effective_enabled(
        ControlPlanePolicy::Auto,
        true,
        &empty_args,
        None,
        None,
    ));
    assert!(resolve_effective_enabled(
        ControlPlanePolicy::Auto,
        false,
        &empty_args,
        Some("1"),
        None,
    ));
    assert!(resolve_effective_enabled(
        ControlPlanePolicy::Auto,
        false,
        &empty_args,
        None,
        Some("1"),
    ));
    // Disabled 策略即使设置了正向环境变量或 --ctl 也不应开启
    assert!(!resolve_effective_enabled(
        ControlPlanePolicy::Disabled,
        true,
        &ctl_args,
        Some("1"),
        Some("1"),
    ));
    assert!(!resolve_effective_enabled(
        ControlPlanePolicy::Disabled,
        true,
        &ctl_args,
        Some("on"),
        Some("true"),
    ));
}

#[test]
fn origin_validator_unit_matrix_allows_loopback_and_rejects_cross_origin() {
    use unbound_app::control_plane::is_origin_allowed;

    // 合法回环 Origin
    for allowed in [
        "http://127.0.0.1:8080",
        "http://localhost:3000",
        "http://[::1]:9000",
        "http://LOCALHOST",
        "http://127.0.0.1",
        "http://[::1]",
        "  HTTP://127.0.0.1:65535  ",
    ] {
        assert!(
            is_origin_allowed(allowed),
            "loopback origin `{allowed}` must be allowed"
        );
    }

    // 跨站、欺骗前缀、空值与非法协议/端口必须拒绝
    for rejected in [
        "https://evil.example",
        "http://127.0.0.1.evil.com",
        "http://localhost.evil.com:3000",
        "null",
        "file://",
        "file:///tmp/index.html",
        "https://127.0.0.1:8080",
        "http://127.0.0.1:8080/path",
        "http://127.0.0.1:99999",
        "http://127.0.0.1:",
        "http://127.0.0.1:abc",
        "",
        "   ",
    ] {
        assert!(
            !is_origin_allowed(rejected),
            "non-loopback or malformed origin `{rejected}` must be rejected"
        );
    }
}

#[test]
fn gateway_enforces_origin_cross_site_protection_end_to_end() {
    let dir = temp_runtime_dir("origin_guard");
    let cfg = ControlPlaneConfig::default()
        .with_app_name("origin-guard-app")
        .with_policy(ControlPlanePolicy::Enabled)
        .with_http_loopback(true)
        .with_no_auth(false)
        .with_runtime_dir(dir.clone());
    let gw = ControlPlaneGateway::start(cfg).expect("start gateway");
    let tcp_addr = gw.tcp_addr().expect("tcp addr");
    let addr = tcp_addr.to_string();
    let port = tcp_addr.port();
    let auth = format!("Bearer {}", gw.token().expect("token"));

    // 即使携带合法 Host 与 Bearer Token，跨站 Origin 也必须返回 403 Forbidden
    for evil_origin in [
        "https://evil.example",
        "http://127.0.0.1.evil.com",
        "null",
        "file://",
    ] {
        let (st, body) = raw_http_request_with_origin(
            &addr,
            "GET",
            "/health",
            Some(&addr),
            Some(evil_origin),
            Some(&auth),
            None,
        );
        assert_eq!(
            st, 403,
            "evil Origin `{evil_origin}` must return 403 Forbidden, got {st}: {body}"
        );
        assert!(
            body.contains("Origin"),
            "403 body should explain Origin rejection, got: {body}"
        );
    }

    // POST /mcp 同样受 Origin 跨站防护约束
    let (st_mcp_evil, _) = raw_http_request_with_origin(
        &addr,
        "POST",
        "/mcp",
        Some(&addr),
        Some("https://evil.example"),
        Some(&auth),
        Some(r#"{"jsonrpc":"2.0","id":1,"method":"ping","params":{}}"#),
    );
    assert_eq!(st_mcp_evil, 403);

    // 合法回环 Origin（含当前监听端口）放行返回 200 OK
    let loopback_origin = format!("http://127.0.0.1:{port}");
    let (st_ok_origin, body_ok_origin) = raw_http_request_with_origin(
        &addr,
        "GET",
        "/health",
        Some(&addr),
        Some(&loopback_origin),
        Some(&auth),
        None,
    );
    assert_eq!(
        st_ok_origin, 200,
        "loopback Origin failed: {body_ok_origin}"
    );
    assert!(body_ok_origin.contains("\"ok\":true"));

    // 无 Origin 头（CLI / 本地工具直连）放行返回 200 OK
    let (st_no_origin, body_no_origin) = raw_http_request_with_origin(
        &addr,
        "GET",
        "/health",
        Some(&addr),
        None,
        Some(&auth),
        None,
    );
    assert_eq!(st_no_origin, 200, "missing Origin failed: {body_no_origin}");
    assert!(body_no_origin.contains("\"ok\":true"));

    drop(gw);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn custom_commands_introspection_and_mcp_roundtrip() {
    use unbound_app::control_plane::{CommandRisk, ControlCommandSpec};

    let dir = temp_runtime_dir("custom_cmds_mcp");
    let cfg = ControlPlaneConfig::default()
        .with_app_name("custom-cmds-app")
        .with_policy(ControlPlanePolicy::Enabled)
        .with_http_loopback(true)
        .with_runtime_dir(dir.clone());
    let gw = ControlPlaneGateway::start(cfg).expect("start gateway");
    let addr = gw.tcp_addr().expect("tcp addr").to_string();
    let auth = format!("Bearer {}", gw.token().expect("token"));

    let stats_schema = json!({
        "type": "object",
        "properties": {}
    });
    let set_note_schema = json!({
        "type": "object",
        "properties": {
            "note": { "type": "string", "description": "Updated note text" }
        },
        "required": ["note"]
    });
    let reset_schema = json!({
        "type": "object",
        "properties": {
            "confirm": { "type": "boolean" }
        }
    });

    gw.register_custom_commands(vec![
        ControlCommandSpec {
            name: "app.get_stats".to_owned(),
            description: "Read current app counters and note".to_owned(),
            risk: CommandRisk::ReadOnly,
            params_schema: stats_schema.clone(),
        },
        ControlCommandSpec {
            name: "app.set_note".to_owned(),
            description: "Update the extension note".to_owned(),
            risk: CommandRisk::Mutating,
            params_schema: set_note_schema.clone(),
        },
        ControlCommandSpec {
            name: "app.reset_all".to_owned(),
            description: "Reset all counters and note state".to_owned(),
            risk: CommandRisk::Destructive,
            params_schema: reset_schema.clone(),
        },
    ]);
    assert_eq!(gw.custom_commands().len(), 3);

    let handle = gw.register_window(WindowSummary {
        id: 1,
        title: "Custom Cmd Window".to_owned(),
        is_main: true,
        is_focused: true,
        width: 800,
        height: 600,
    });

    let stop = Arc::new(AtomicBool::new(false));
    let stop_ui = Arc::clone(&stop);
    let ui_thread = std::thread::spawn(move || {
        let mut rt = AppRuntime::new(ControlTestApp::new("Custom"), Vec2::new(800.0, 600.0));
        let _ = rt.frame(0.0);

        let mut ext: ExtensionCallback<ControlTestApp> =
            Box::new(|rt, method, params| match method {
                "app.get_stats" => Ok(json!({
                    "clicks": rt.state().clicks,
                    "note": rt.state().ext_note,
                })),
                "app.set_note" => {
                    let note = params
                        .get("note")
                        .and_then(Value::as_str)
                        .ok_or_else(|| "missing required `note` string".to_owned())?
                        .to_owned();
                    rt.state_mut().ext_note = note.clone();
                    rt.invalidate();
                    Ok(json!({ "note": note }))
                }
                "app.reset_all" => {
                    rt.state_mut().clicks = 0;
                    rt.state_mut().ext_note = "reset".to_owned();
                    rt.invalidate();
                    Ok(json!({ "reset": true }))
                }
                other => Err(format!("unknown custom command `{other}`")),
            });

        while !stop_ui.load(Ordering::Relaxed) {
            handle.drain(&mut rt, 1, Some(&mut ext), None, None);
            std::thread::sleep(Duration::from_millis(5));
        }
    });

    // 1. GET /commands 动态包含全部自定义命令（含风险分级与 paramsSchema）
    let (st, cmds_body) =
        raw_http_request(&addr, "GET", "/commands", Some(&addr), Some(&auth), None);
    assert_eq!(st, 200, "GET /commands failed: {cmds_body}");
    let cmds: Value = serde_json::from_str(&cmds_body).expect("commands json");
    let cmds_arr = cmds.as_array().expect("commands array");

    let find_cmd = |name: &str| {
        cmds_arr
            .iter()
            .find(|c| c["name"] == json!(name))
            .unwrap_or_else(|| panic!("GET /commands missing `{name}`: {cmds_body}"))
    };
    let stats_cmd = find_cmd("app.get_stats");
    assert_eq!(stats_cmd["risk"], json!("read_only"));
    assert_eq!(stats_cmd["source"], json!("extension"));
    assert_eq!(stats_cmd["paramsSchema"], stats_schema);

    let set_note_cmd = find_cmd("app.set_note");
    assert_eq!(set_note_cmd["risk"], json!("mutating"));
    assert_eq!(set_note_cmd["paramsSchema"], set_note_schema);

    let reset_cmd = find_cmd("app.reset_all");
    assert_eq!(reset_cmd["risk"], json!("destructive"));
    assert_eq!(reset_cmd["paramsSchema"], reset_schema);

    // 2. POST /mcp (tools/list) 动态投影为带 inputSchema 与 annotations 的 MCP Tool
    let (st, mcp_list_body) = raw_http_request(
        &addr,
        "POST",
        "/mcp",
        Some(&addr),
        Some(&auth),
        Some(r#"{"jsonrpc":"2.0","id":1,"method":"tools/list","params":{}}"#),
    );
    assert_eq!(st, 200, "mcp tools/list failed: {mcp_list_body}");
    let mcp_list: Value = serde_json::from_str(&mcp_list_body).expect("mcp list json");
    let tools = mcp_list["result"]["tools"]
        .as_array()
        .expect("mcp tools array");

    let find_tool = |name: &str| {
        tools
            .iter()
            .find(|t| t["name"] == json!(name))
            .unwrap_or_else(|| panic!("MCP tools/list missing `{name}`"))
    };
    let stats_tool = find_tool("app.get_stats");
    assert_eq!(stats_tool["inputSchema"], stats_schema);
    assert_eq!(stats_tool["annotations"]["readOnlyHint"], json!(true));
    assert_eq!(stats_tool["annotations"]["destructiveHint"], json!(false));

    let set_note_tool = find_tool("app.set_note");
    assert_eq!(set_note_tool["inputSchema"], set_note_schema);
    assert_eq!(set_note_tool["annotations"]["readOnlyHint"], json!(false));
    assert_eq!(
        set_note_tool["annotations"]["destructiveHint"],
        json!(false)
    );

    let reset_tool = find_tool("app.reset_all");
    assert_eq!(reset_tool["inputSchema"], reset_schema);
    assert_eq!(reset_tool["annotations"]["readOnlyHint"], json!(false));
    assert_eq!(reset_tool["annotations"]["destructiveHint"], json!(true));

    // 3. POST /mcp (tools/call) 经 ControlBridge 往返调用自定义 app.* 工具
    let parse_mcp_tool_payload = |body: &str| -> Value {
        let rpc: Value = serde_json::from_str(body).expect("mcp rpc json");
        assert!(rpc["error"].is_null(), "unexpected mcp rpc error: {rpc}");
        assert!(
            rpc["result"]["isError"].is_null(),
            "unexpected mcp tool error: {rpc}"
        );
        let text = rpc["result"]["content"][0]["text"]
            .as_str()
            .expect("mcp text content");
        serde_json::from_str(text).expect("mcp tool json payload")
    };

    let (st, set_body) = raw_http_request(
        &addr,
        "POST",
        "/mcp",
        Some(&addr),
        Some(&auth),
        Some(
            r#"{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"app.set_note","arguments":{"note":"mcp-roundtrip"}}}"#,
        ),
    );
    assert_eq!(st, 200, "mcp app.set_note failed: {set_body}");
    let set_payload = parse_mcp_tool_payload(&set_body);
    assert_eq!(set_payload["ok"], json!(true));
    assert_eq!(set_payload["result"]["note"], json!("mcp-roundtrip"));

    let (st, get_body) = raw_http_request(
        &addr,
        "POST",
        "/mcp",
        Some(&addr),
        Some(&auth),
        Some(
            r#"{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"app.get_stats","arguments":{}}}"#,
        ),
    );
    assert_eq!(st, 200, "mcp app.get_stats failed: {get_body}");
    let get_payload = parse_mcp_tool_payload(&get_body);
    assert_eq!(get_payload["ok"], json!(true));
    assert_eq!(get_payload["result"]["note"], json!("mcp-roundtrip"));

    let (st, reset_body) = raw_http_request(
        &addr,
        "POST",
        "/mcp",
        Some(&addr),
        Some(&auth),
        Some(
            r#"{"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"app.reset_all","arguments":{"confirm":true}}}"#,
        ),
    );
    assert_eq!(st, 200, "mcp app.reset_all failed: {reset_body}");
    let reset_payload = parse_mcp_tool_payload(&reset_body);
    assert_eq!(reset_payload["ok"], json!(true));
    assert_eq!(reset_payload["result"]["reset"], json!(true));

    // 未注册的自定义工具必须返回 JSON-RPC -32601 Method Not Found
    let (st, missing_body) = raw_http_request(
        &addr,
        "POST",
        "/mcp",
        Some(&addr),
        Some(&auth),
        Some(
            r#"{"jsonrpc":"2.0","id":5,"method":"tools/call","params":{"name":"app.unregistered","arguments":{}}}"#,
        ),
    );
    assert_eq!(st, 200);
    let missing_rpc: Value = serde_json::from_str(&missing_body).expect("missing rpc json");
    assert_eq!(missing_rpc["error"]["code"], json!(-32601));

    stop.store(true, Ordering::Relaxed);
    ui_thread.join().expect("join ui thread");
    drop(gw);
    let _ = std::fs::remove_dir_all(dir);
}

fn raw_ipc_http_request(
    endpoint: &str,
    method: &str,
    path: &str,
    host: Option<&str>,
    origin: Option<&str>,
    auth_header: Option<&str>,
    body: Option<&str>,
) -> (u16, String) {
    let mut stream = unbound_app::control_plane::ipc::connect_ipc(endpoint, Duration::from_secs(2))
        .expect("connect local ipc gateway");
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .expect("set ipc read timeout");
    let body_bytes = body.unwrap_or("").as_bytes();
    let mut req = format!("{method} {path} HTTP/1.1\r\nConnection: close\r\n");
    if let Some(h) = host {
        req.push_str(&format!("Host: {h}\r\n"));
    }
    if let Some(o) = origin {
        req.push_str(&format!("Origin: {o}\r\n"));
    }
    if let Some(a) = auth_header {
        req.push_str(&format!("Authorization: {a}\r\n"));
    }
    if !body_bytes.is_empty() || method == "POST" {
        req.push_str("Content-Type: application/json\r\n");
        req.push_str(&format!("Content-Length: {}\r\n", body_bytes.len()));
    }
    req.push_str("\r\n");
    stream.write_all(req.as_bytes()).expect("write ipc header");
    if !body_bytes.is_empty() {
        stream.write_all(body_bytes).expect("write ipc body");
    }
    stream.flush().expect("flush ipc stream");

    let mut raw = String::new();
    stream.read_to_string(&mut raw).expect("read ipc response");
    let (head, resp_body) = raw.split_once("\r\n\r\n").expect("ipc http separator");
    let status = head
        .lines()
        .next()
        .and_then(|l| l.split_whitespace().nth(1))
        .and_then(|s| s.parse::<u16>().ok())
        .expect("ipc http status code");
    (status, resp_body.to_owned())
}

#[test]
fn default_local_ipc_binds_no_tcp_port_and_serves_http_and_mcp_over_ipc() {
    assert_eq!(
        ControlPlaneTransport::default(),
        ControlPlaneTransport::LocalIpc
    );
    let dir = temp_runtime_dir("default_local_ipc");
    let cfg = ControlPlaneConfig::default()
        .with_app_name("local-ipc-default")
        .with_policy(ControlPlanePolicy::Enabled)
        .with_transport(ControlPlaneTransport::LocalIpc)
        .with_runtime_dir(dir.clone());
    let gw = ControlPlaneGateway::start(cfg).expect("start local ipc gateway");

    assert!(
        gw.tcp_addr().is_none(),
        "default LocalIpc mode must not bind any TCP port"
    );
    let endpoint = gw
        .ipc_endpoint()
        .expect("default LocalIpc mode must expose ipc_endpoint")
        .to_owned();
    assert!(!endpoint.trim().is_empty());

    let manifest_path = gw.manifest_path().to_path_buf();
    assert!(manifest_path.exists());
    let manifest_bytes = std::fs::read(&manifest_path).expect("read ipc manifest");
    let manifest: InstanceManifest =
        serde_json::from_slice(&manifest_bytes).expect("parse ipc manifest");
    assert_eq!(manifest.ipc_endpoint.as_deref(), Some(endpoint.as_str()));
    assert!(
        manifest.addr.is_empty(),
        "LocalIpc manifest addr must be empty string"
    );

    let handle = gw.register_window(WindowSummary {
        id: 1,
        title: "IPC Main".to_owned(),
        is_main: true,
        is_focused: true,
        width: 640,
        height: 480,
    });
    let stop = Arc::new(AtomicBool::new(false));
    let stop_ui = Arc::clone(&stop);
    let ui_thread = std::thread::spawn(move || {
        let mut rt = AppRuntime::new(ControlTestApp::new("Ipc"), Vec2::new(640.0, 480.0));
        rt.register_command(
            CommandMeta::new("test.increment", "Increment", "Test")
                .with_source(CommandSource::Host),
        );
        let _ = rt.frame(0.0);
        while !stop_ui.load(Ordering::Relaxed) {
            handle.drain(&mut rt, 1, None, None, None);
            std::thread::sleep(Duration::from_millis(5));
        }
    });

    let token = gw.token().expect("token must be generated").to_owned();
    let auth = format!("Bearer {token}");

    let (st_health, body_health) = raw_ipc_http_request(
        &endpoint,
        "GET",
        "/health",
        Some("localhost"),
        None,
        Some(&auth),
        None,
    );
    assert_eq!(st_health, 200, "GET /health over IPC failed: {body_health}");
    assert!(body_health.contains("\"ok\":true"));

    let (st_cmds, body_cmds) = raw_ipc_http_request(
        &endpoint,
        "GET",
        "/commands",
        Some("localhost"),
        None,
        Some(&auth),
        None,
    );
    assert_eq!(st_cmds, 200, "GET /commands over IPC failed: {body_cmds}");
    assert!(body_cmds.contains("test.increment"));

    let (st_mcp_list, body_mcp_list) = raw_ipc_http_request(
        &endpoint,
        "POST",
        "/mcp",
        Some("localhost"),
        None,
        Some(&auth),
        Some(r#"{"jsonrpc":"2.0","id":1,"method":"tools/list","params":{}}"#),
    );
    assert_eq!(
        st_mcp_list, 200,
        "POST /mcp tools/list over IPC failed: {body_mcp_list}"
    );
    assert!(body_mcp_list.contains("perform_action"));
    assert!(body_mcp_list.contains("run_command"));

    let (st_mcp_call, body_mcp_call) = raw_ipc_http_request(
        &endpoint,
        "POST",
        "/mcp",
        Some("localhost"),
        None,
        Some(&auth),
        Some(
            r#"{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"get_tree","arguments":{}}}"#,
        ),
    );
    assert_eq!(
        st_mcp_call, 200,
        "POST /mcp tools/call over IPC failed: {body_mcp_call}"
    );
    assert!(body_mcp_call.contains("Ipc Action 0"));

    // 安全防护：无 Bearer Token 返回 401，跨站 Origin 返回 403
    let (st_no_auth, _) = raw_ipc_http_request(
        &endpoint,
        "GET",
        "/health",
        Some("localhost"),
        None,
        None,
        None,
    );
    assert_eq!(st_no_auth, 401);

    let (st_evil_origin, _) = raw_ipc_http_request(
        &endpoint,
        "GET",
        "/health",
        Some("localhost"),
        Some("https://evil.example"),
        Some(&auth),
        None,
    );
    assert_eq!(st_evil_origin, 403);

    stop.store(true, Ordering::Relaxed);
    ui_thread.join().expect("join ui thread");
    drop(gw);

    assert!(
        !manifest_path.exists(),
        "manifest file must be removed on gateway drop"
    );
    #[cfg(unix)]
    assert!(
        !std::path::Path::new(&endpoint).exists(),
        "unix ipc socket file must be removed on gateway drop"
    );
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn dual_transport_exposes_both_ipc_and_loopback_http() {
    let dir = temp_runtime_dir("dual_transport");
    let cfg = ControlPlaneConfig::default()
        .with_app_name("dual-transport-app")
        .with_policy(ControlPlanePolicy::Enabled)
        .with_transport(ControlPlaneTransport::Dual)
        .with_runtime_dir(dir.clone());
    let gw = ControlPlaneGateway::start(cfg).expect("start dual gateway");

    let endpoint = gw
        .ipc_endpoint()
        .expect("Dual transport must bind ipc_endpoint")
        .to_owned();
    let tcp_addr = gw
        .tcp_addr()
        .expect("Dual transport must bind loopback tcp_addr")
        .to_string();
    let auth = format!("Bearer {}", gw.token().expect("token"));

    let manifest_bytes = std::fs::read(gw.manifest_path()).expect("read dual manifest");
    let manifest: InstanceManifest =
        serde_json::from_slice(&manifest_bytes).expect("parse dual manifest");
    assert_eq!(manifest.ipc_endpoint.as_deref(), Some(endpoint.as_str()));
    assert_eq!(manifest.addr, tcp_addr);

    let (st_ipc, body_ipc) = raw_ipc_http_request(
        &endpoint,
        "GET",
        "/health",
        Some("localhost"),
        None,
        Some(&auth),
        None,
    );
    assert_eq!(st_ipc, 200, "GET /health over IPC failed: {body_ipc}");
    assert!(body_ipc.contains("\"ok\":true"));

    let (st_tcp, body_tcp) = raw_http_request(
        &tcp_addr,
        "GET",
        "/health",
        Some(&tcp_addr),
        Some(&auth),
        None,
    );
    assert_eq!(st_tcp, 200, "GET /health over TCP failed: {body_tcp}");
    assert!(body_tcp.contains("\"ok\":true"));

    drop(gw);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn gateway_extension_handles_ok_err_non_app_rejection_and_concurrent_non_blocking() {
    use std::sync::atomic::AtomicUsize;
    use std::sync::mpsc;

    let dir = temp_runtime_dir("gateway_extension_concurrent");
    let cfg = ControlPlaneConfig::default()
        .with_app_name("gw-ext-concurrent")
        .with_policy(ControlPlanePolicy::Enabled)
        .with_transport(ControlPlaneTransport::LoopbackHttp)
        .with_no_auth(true)
        .with_runtime_dir(dir.clone());
    let gw = ControlPlaneGateway::start(cfg).expect("start gateway");

    // 注册窗口但不排空 UI 主线程，验证 gateway_extension 完全在后台连接工作线程执行且不受 UI 线程阻塞。
    let _handle = gw.register_window(WindowSummary {
        id: 1,
        title: "Main".to_owned(),
        is_main: true,
        is_focused: true,
        width: 800,
        height: 600,
    });

    let slow_entered = Arc::new(AtomicBool::new(false));
    let (release_tx, release_rx) = mpsc::channel::<()>();
    let release_rx = Arc::new(std::sync::Mutex::new(release_rx));
    let non_app_calls = Arc::new(AtomicUsize::new(0));

    let slow_entered_cb = Arc::clone(&slow_entered);
    let release_rx_cb = Arc::clone(&release_rx);
    let non_app_calls_cb = Arc::clone(&non_app_calls);
    let callback: unbound_app::GatewayExtensionCallback = Arc::new(move |method, params| {
        if !method.starts_with("app.") {
            non_app_calls_cb.fetch_add(1, Ordering::SeqCst);
        }
        match method {
            "app.slow" => {
                slow_entered_cb.store(true, Ordering::SeqCst);
                let _ = release_rx_cb
                    .lock()
                    .ok()
                    .and_then(|rx| rx.recv_timeout(Duration::from_secs(3)).ok());
                Some(Ok(json!({ "kind": "slow", "echo": params })))
            }
            "app.fast" => Some(Ok(json!({ "kind": "fast", "echo": params }))),
            "app.fail" => Some(Err("background extension failed".to_owned())),
            _ => None,
        }
    });
    gw.set_gateway_extension(callback);

    let addr = gw.tcp_addr().expect("tcp addr").to_string();

    // 1. 先在后台线程发起阻塞的 app.slow 请求。
    let slow_addr = addr.clone();
    let slow_thread = std::thread::spawn(move || {
        raw_http_request(
            &slow_addr,
            "POST",
            "/ext",
            Some(&slow_addr),
            None,
            Some(r#"{"method":"app.slow","params":{"seq":1}}"#),
        )
    });

    // 等待 app.slow 进入网关扩展回调。
    let deadline = std::time::Instant::now() + Duration::from_secs(2);
    while !slow_entered.load(Ordering::SeqCst) {
        assert!(
            std::time::Instant::now() < deadline,
            "app.slow did not enter gateway_extension in time"
        );
        std::thread::sleep(Duration::from_millis(5));
    }

    // 2. 在 app.slow 仍阻塞期间并发发起 app.fast，必须立即返回且格式与 BridgeResponse::Extension 一致。
    let (fast_status, fast_body) = raw_http_request(
        &addr,
        "POST",
        "/ext",
        Some(&addr),
        None,
        Some(r#"{"method":"app.fast","params":{"n":42}}"#),
    );
    assert_eq!(fast_status, 200, "app.fast failed: {fast_body}");
    let fast_json: Value = serde_json::from_str(&fast_body).expect("parse fast json");
    assert_eq!(fast_json["ok"], json!(true));
    assert_eq!(fast_json["settledFrames"], json!(0));
    assert_eq!(
        fast_json["result"],
        json!({ "kind": "fast", "echo": { "n": 42 } })
    );

    // 3. 并发发起 app.fail，返回 400 + {"error": ...}。
    let (err_status, err_body) = raw_http_request(
        &addr,
        "POST",
        "/ext",
        Some(&addr),
        None,
        Some(r#"{"method":"app.fail","params":{}}"#),
    );
    assert_eq!(err_status, 400, "app.fail should return 400: {err_body}");
    let err_json: Value = serde_json::from_str(&err_body).expect("parse err json");
    assert_eq!(err_json["error"], json!("background extension failed"));

    // 4. 非 app. 前缀请求被直接拒绝，且绝不调用 gateway_extension。
    let (bad_status, bad_body) = raw_http_request(
        &addr,
        "POST",
        "/ext",
        Some(&addr),
        None,
        Some(r#"{"method":"sys.hack","params":{}}"#),
    );
    assert_eq!(
        bad_status, 400,
        "non-app method should return 400: {bad_body}"
    );
    assert!(
        bad_body.contains("must start with `app.`"),
        "unexpected non-app error body: {bad_body}"
    );
    assert_eq!(non_app_calls.load(Ordering::SeqCst), 0);

    // 5. 释放 app.slow 并核实其成功返回。
    let _ = release_tx.send(());
    let (slow_status, slow_body) = slow_thread.join().expect("slow thread join");
    assert_eq!(slow_status, 200, "app.slow failed: {slow_body}");
    let slow_json: Value = serde_json::from_str(&slow_body).expect("parse slow json");
    assert_eq!(slow_json["ok"], json!(true));
    assert_eq!(slow_json["settledFrames"], json!(0));
    assert_eq!(
        slow_json["result"],
        json!({ "kind": "slow", "echo": { "seq": 1 } })
    );

    drop(gw);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn gateway_extension_returns_none_falls_back_to_ui_control_extension() {
    let dir = temp_runtime_dir("gateway_extension_fallback");
    let cfg = ControlPlaneConfig::default()
        .with_app_name("gw-ext-fallback")
        .with_policy(ControlPlanePolicy::Enabled)
        .with_transport(ControlPlaneTransport::LoopbackHttp)
        .with_no_auth(true)
        .with_runtime_dir(dir.clone());
    let gw = ControlPlaneGateway::start(cfg).expect("start gateway");

    let handle = gw.register_window(WindowSummary {
        id: 1,
        title: "Main".to_owned(),
        is_main: true,
        is_focused: true,
        width: 800,
        height: 600,
    });

    // 后台扩展仅处理 app.bg，对其余方法返回 None 触发 UI 主线程回落。
    let gw_cb: unbound_app::GatewayExtensionCallback = Arc::new(|method, params| {
        if method == "app.bg" {
            Some(Ok(json!({ "handledBy": "gateway", "params": params })))
        } else {
            None
        }
    });
    gw.set_gateway_extension(gw_cb);

    let stop = Arc::new(AtomicBool::new(false));
    let stop_ui = Arc::clone(&stop);
    let ui_thread = std::thread::spawn(move || {
        let mut runtime = AppRuntime::new(ControlTestApp::new("Fallback"), Vec2::new(800.0, 600.0));
        let mut ui_ext: ExtensionCallback<ControlTestApp> =
            Box::new(|rt, method, params| match method {
                "app.ui_only" => {
                    rt.state_mut().ext_note = "from-ui-ext".to_owned();
                    Ok(json!({ "handledBy": "ui", "params": params }))
                }
                other => Err(format!("unknown ui method `{other}`")),
            });
        while !stop_ui.load(Ordering::Relaxed) {
            handle.drain(&mut runtime, 1, Some(&mut ui_ext), None, None);
            std::thread::sleep(Duration::from_millis(5));
        }
    });

    let addr = gw.tcp_addr().expect("tcp addr").to_string();

    // 命中后台扩展。
    let (bg_status, bg_body) = raw_http_request(
        &addr,
        "POST",
        "/ext",
        Some(&addr),
        None,
        Some(r#"{"method":"app.bg","params":{"v":1}}"#),
    );
    assert_eq!(bg_status, 200, "app.bg failed: {bg_body}");
    let bg_json: Value = serde_json::from_str(&bg_body).expect("parse bg json");
    assert_eq!(bg_json["ok"], json!(true));
    assert_eq!(bg_json["settledFrames"], json!(0));
    assert_eq!(bg_json["result"]["handledBy"], json!("gateway"));

    // 未命中后台扩展（返回 None）-> 回落到 UI 主线程 control_extension。
    let (ui_status, ui_body) = raw_http_request(
        &addr,
        "POST",
        "/ext",
        Some(&addr),
        None,
        Some(r#"{"method":"app.ui_only","params":{"v":2}}"#),
    );
    assert_eq!(ui_status, 200, "app.ui_only fallback failed: {ui_body}");
    let ui_json: Value = serde_json::from_str(&ui_body).expect("parse ui json");
    assert_eq!(ui_json["ok"], json!(true));
    assert_eq!(ui_json["result"]["handledBy"], json!("ui"));
    assert_eq!(ui_json["result"]["params"], json!({ "v": 2 }));

    stop.store(true, Ordering::Relaxed);
    let _ = ui_thread.join();
    drop(gw);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn multi_window_coordinator_exposes_custom_commands_and_gateway_extension_over_http() {
    use unbound_app::{CommandRisk, ControlCommandSpec, MultiWindowConfig, MultiWindowCoordinator};
    use unbound_platform::{WindowConfig, WindowId};

    let dir = temp_runtime_dir("mw_custom_commands");
    let primary_cfg = WindowConfig::default().with_title("MWControl");
    let ctl_cfg = ControlPlaneConfig::default()
        .with_app_name("mw-custom-cmds")
        .with_policy(ControlPlanePolicy::Enabled)
        .with_transport(ControlPlaneTransport::LoopbackHttp)
        .with_no_auth(true)
        .with_runtime_dir(dir.clone());
    let custom_cmds = vec![ControlCommandSpec {
        name: "app.bg_status".to_owned(),
        description: "Return background worker status".to_owned(),
        params_schema: json!({
            "type": "object",
            "properties": { "detail": { "type": "boolean" } }
        }),
        risk: CommandRisk::ReadOnly,
    }];
    let gw_ext: unbound_app::GatewayExtensionCallback = Arc::new(|method, params| {
        if method == "app.bg_status" {
            Some(Ok(json!({ "healthy": true, "params": params })))
        } else {
            None
        }
    });

    let mw_cfg = MultiWindowConfig::<ControlTestApp>::with_host(
        unbound_app::HostProfile::DesktopApp,
        primary_cfg.clone(),
    )
    .with_control_plane_config(ctl_cfg)
    .with_custom_commands(custom_cmds)
    .with_gateway_extension(gw_ext);

    let mut coord =
        MultiWindowCoordinator::new(primary_cfg.clone(), |_id: WindowId, _: &WindowConfig| {
            ControlTestApp::new("MW")
        })
        .with_control_plane_config(mw_cfg.control_plane_config)
        .with_custom_commands(mw_cfg.custom_commands);
    if let Some(ext) = mw_cfg.gateway_extension {
        coord = coord.with_gateway_extension(ext);
    }

    coord.register_headless_window(WindowId(1), primary_cfg);
    coord.register_control_window(WindowId(1), "MWControl", true, true, 800, 600);

    let gw = coord
        .control_gateway()
        .expect("gateway must be started by register_control_window");
    let addr = gw.tcp_addr().expect("tcp addr").to_string();

    // 1. GET /commands 需可见通过 MultiWindowConfig 注册的自定义命令。
    let addr_cmd = addr.clone();
    let req_thread = std::thread::spawn(move || {
        raw_http_request(&addr_cmd, "GET", "/commands", Some(&addr_cmd), None, None)
    });
    // 驱动协调器排空一次以响应 GET /commands 的窗口内建命令查询。
    let deadline = std::time::Instant::now() + Duration::from_secs(2);
    while !req_thread.is_finished() && std::time::Instant::now() < deadline {
        coord.drain_control_window(WindowId(1));
        std::thread::sleep(Duration::from_millis(5));
    }
    let (cmd_status, cmd_body) = req_thread.join().expect("GET /commands thread");
    assert_eq!(cmd_status, 200, "GET /commands failed: {cmd_body}");
    assert!(
        cmd_body.contains("app.bg_status"),
        "GET /commands must include custom command `app.bg_status`: {cmd_body}"
    );

    // 2. POST /ext 调用 app.bg_status 直接命中后台 gateway_extension（无需排空 UI 线程）。
    let (ext_status, ext_body) = raw_http_request(
        &addr,
        "POST",
        "/ext",
        Some(&addr),
        None,
        Some(r#"{"method":"app.bg_status","params":{"detail":true}}"#),
    );
    assert_eq!(
        ext_status, 200,
        "POST /ext app.bg_status failed: {ext_body}"
    );
    let ext_json: Value = serde_json::from_str(&ext_body).expect("parse ext json");
    assert_eq!(ext_json["ok"], json!(true));
    assert_eq!(ext_json["settledFrames"], json!(0));
    assert_eq!(ext_json["result"]["healthy"], json!(true));
    assert_eq!(ext_json["result"]["params"]["detail"], json!(true));

    // 3. MCP tools/call 直接调用自定义命令也命中后台 gateway_extension（无需排空 UI 线程）。
    let mcp_req = json!({
        "jsonrpc": "2.0",
        "id": 99,
        "method": "tools/call",
        "params": {
            "name": "app.bg_status",
            "arguments": { "detail": false }
        }
    })
    .to_string();
    let (mcp_status, mcp_body) =
        raw_http_request(&addr, "POST", "/mcp", Some(&addr), None, Some(&mcp_req));
    assert_eq!(mcp_status, 200, "POST /mcp custom tool failed: {mcp_body}");
    assert!(
        mcp_body.contains("healthy"),
        "MCP custom tool should hit gateway_extension: {mcp_body}"
    );

    drop(coord);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn ui_control_tool_provider_gated_by_mcp_capability_tier() {
    let dir = temp_runtime_dir("ui_control_tier_gate");
    let config = ControlPlaneConfig::default()
        .with_app_name("ui-tier-test")
        .with_policy(ControlPlanePolicy::Enabled)
        .with_transport(ControlPlaneTransport::LoopbackHttp)
        .with_no_auth(true)
        .with_runtime_dir(dir.clone());
    let gateway = ControlPlaneGateway::start(config).expect("start gateway");
    let addr = gateway.tcp_addr().expect("tcp addr").to_string();

    // 1. 关闭 UiControl 档位后，tools/list 不可见且 tools/call 被 -32001 拒绝
    gateway.set_ui_control_enabled(false);
    let (st_list_off, body_list_off) = raw_http_request(
        &addr,
        "POST",
        "/mcp",
        Some(&addr),
        None,
        Some(r#"{"jsonrpc":"2.0","id":1,"method":"tools/list"}"#),
    );
    assert_eq!(st_list_off, 200);
    let list_off_json: Value = serde_json::from_str(&body_list_off).expect("parse tools/list");
    let tools_off = list_off_json["result"]["tools"]
        .as_array()
        .expect("tools array");
    // UiControl tools (e.g. status, snapshot, click) must be hidden when UiControl tier is
    // disabled; only independently-gated Admin-tier test injectors may remain visible.
    let tool_names_off: Vec<&str> = tools_off
        .iter()
        .filter_map(|t| t["name"].as_str())
        .collect();
    assert!(
        tool_names_off
            .iter()
            .all(|name| matches!(*name, "dnd_inject" | "clock_advance")),
        "UiControl tools must be hidden when tier is disabled: {body_list_off}"
    );
    gateway
        .mcp_policy()
        .disable_tier(&unbound_mcp::McpCapabilityTier::Admin);
    let (st_list_none, body_list_none) = raw_http_request(
        &addr,
        "POST",
        "/mcp",
        Some(&addr),
        None,
        Some(r#"{"jsonrpc":"2.0","id":11,"method":"tools/list"}"#),
    );
    assert_eq!(st_list_none, 200);
    let list_none_json: Value = serde_json::from_str(&body_list_none).expect("parse tools/list");
    assert!(
        list_none_json["result"]["tools"]
            .as_array()
            .expect("tools array")
            .is_empty(),
        "all tools must be hidden once both UiControl and Admin tiers are disabled: {body_list_none}"
    );

    let (st_call_off, body_call_off) = raw_http_request(
        &addr,
        "POST",
        "/mcp",
        Some(&addr),
        None,
        Some(
            r#"{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"status","arguments":{}}}"#,
        ),
    );
    assert_eq!(st_call_off, 200);
    let call_off_json: Value = serde_json::from_str(&body_call_off).expect("parse tools/call");
    assert_eq!(
        call_off_json["error"]["code"],
        json!(unbound_mcp::ERR_UNAUTHORIZED_TIER),
        "expected ERR_UNAUTHORIZED_TIER when UiControl disabled: {body_call_off}"
    );

    // 2. 显式开启 UiControl 档位后，tools/list 恢复可见且 tools/call 正常响应
    gateway.set_ui_control_enabled(true);
    let (st_list_on, body_list_on) = raw_http_request(
        &addr,
        "POST",
        "/mcp",
        Some(&addr),
        None,
        Some(r#"{"jsonrpc":"2.0","id":3,"method":"tools/list"}"#),
    );
    assert_eq!(st_list_on, 200);
    assert!(body_list_on.contains("status"));
    assert!(body_list_on.contains("perform_action"));
    assert!(body_list_on.contains("screenshot"));

    let (st_call_on, body_call_on) = raw_http_request(
        &addr,
        "POST",
        "/mcp",
        Some(&addr),
        None,
        Some(
            r#"{"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"status","arguments":{}}}"#,
        ),
    );
    assert_eq!(st_call_on, 200);
    let call_on_json: Value = serde_json::from_str(&body_call_on).expect("parse tools/call");
    assert!(
        call_on_json["error"].is_null(),
        "unexpected error after enabling UiControl: {body_call_on}"
    );
    assert!(
        call_on_json["result"]["content"][0]["text"]
            .as_str()
            .is_some_and(|t| t.contains("ui-tier-test")),
        "unexpected status payload: {body_call_on}"
    );

    drop(gateway);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn gateway_supports_custom_business_tool_provider_and_call_guard() {
    use std::sync::atomic::{AtomicBool, Ordering};
    use unbound_mcp::{JsonRpcError, McpCapabilityTier, McpToolSpec, ToolCallResult, ToolProvider};

    struct CatalogProvider;

    impl ToolProvider for CatalogProvider {
        fn provider_id(&self) -> &str {
            "app.catalog"
        }

        fn list_tools(&self) -> Vec<McpToolSpec> {
            vec![
                McpToolSpec::new(
                    "app.catalog.list",
                    "List catalog items",
                    json!({ "type": "object", "properties": {} }),
                    McpCapabilityTier::ReadOnly,
                ),
                McpToolSpec::new(
                    "app.catalog.publish",
                    "Publish catalog item",
                    json!({ "type": "object", "properties": {} }),
                    McpCapabilityTier::custom("app.catalog.publish"),
                ),
            ]
        }

        fn call_tool(&self, name: &str, _arguments: Value) -> Result<ToolCallResult, JsonRpcError> {
            Ok(ToolCallResult::json(&json!({ "ok": true, "tool": name })))
        }
    }

    let dir = temp_runtime_dir("custom_mcp_provider");
    let config = ControlPlaneConfig::default()
        .with_app_name("custom-provider-test")
        .with_policy(ControlPlanePolicy::Enabled)
        .with_transport(ControlPlaneTransport::LoopbackHttp)
        .with_no_auth(true)
        .with_runtime_dir(dir.clone());
    let gateway = ControlPlaneGateway::start(config).expect("start gateway");
    gateway
        .register_mcp_provider(Arc::new(CatalogProvider))
        .expect("register custom business provider");
    gateway.set_ui_control_enabled(false);
    let addr = gateway.tcp_addr().expect("tcp addr").to_string();

    // ReadOnly 工具可见，自定义业务档位与 UiControl 工具不可见
    let (st_list, body_list) = raw_http_request(
        &addr,
        "POST",
        "/mcp",
        Some(&addr),
        None,
        Some(r#"{"jsonrpc":"2.0","id":1,"method":"tools/list"}"#),
    );
    assert_eq!(st_list, 200);
    assert!(body_list.contains("app.catalog.list"));
    assert!(!body_list.contains("app.catalog.publish"));
    assert!(!body_list.contains("perform_action"));

    // 开启自定义业务档位后立即可见并可调用
    gateway
        .mcp_policy()
        .enable_tier(McpCapabilityTier::custom("app.catalog.publish"));
    let (st_pub, body_pub) = raw_http_request(
        &addr,
        "POST",
        "/mcp",
        Some(&addr),
        None,
        Some(
            r#"{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"app.catalog.publish","arguments":{}}}"#,
        ),
    );
    assert_eq!(st_pub, 200);
    assert!(
        body_pub.contains("app.catalog.publish"),
        "unexpected publish resp: {body_pub}"
    );

    // 挂载隐私守卫拦截器后，调用被拒绝
    let locked = Arc::new(AtomicBool::new(true));
    let locked_flag = Arc::clone(&locked);
    gateway.set_mcp_call_guard(Some(Arc::new(move |_spec, _args| {
        if locked_flag.load(Ordering::Acquire) {
            Err("privacy lock active".to_owned())
        } else {
            Ok(())
        }
    })));
    let (st_guard, body_guard) = raw_http_request(
        &addr,
        "POST",
        "/mcp",
        Some(&addr),
        None,
        Some(
            r#"{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"app.catalog.list","arguments":{}}}"#,
        ),
    );
    assert_eq!(st_guard, 200);
    let guard_json: Value = serde_json::from_str(&body_guard).expect("parse guard resp");
    assert_eq!(
        guard_json["error"]["code"],
        json!(unbound_mcp::ERR_UNAUTHORIZED_TIER),
        "expected guard rejection: {body_guard}"
    );

    drop(gateway);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn inspect_detects_a11y_missing_semantics_and_ignores_annotated_and_builtin_containers() {
    use accesskit::Role;
    use unbound_abi::{Dim, NodeFlags, RawNodeDesc};
    use unbound_app::prelude::{SelectDesc, SemanticIntent};
    use unbound_app::{ModalSizePreset, StandardModal};
    use unbound_input::PointerButton;
    use unbound_widgets::WidgetIcon;

    const KEY_UNANNOTATED_INTERACTIVE: u64 = 0xAA11_0001;
    const KEY_UNANNOTATED_FOCUSABLE: u64 = 0xAA11_0002;
    const KEY_ANNOTATED_CARD: u64 = 0xAA11_0003;
    const KEY_EXPANDER: u64 = 0xAA11_0010;
    const KEY_NAV_ITEM: u64 = 0xAA11_0011;
    const KEY_DRILL_CARD: u64 = 0xAA11_0012;
    const KEY_SELECT: u64 = 0xAA11_0013;
    const KEY_DRAWER_SCRIM: u64 = 0xAA11_0020;
    const KEY_DRAWER_BODY: u64 = 0xAA11_0021;
    const KEY_MODAL_SCRIM: u64 = 0xAA11_0030;

    struct A11yInspectApp {
        include_unannotated: bool,
        show_drawer: bool,
        show_modal: bool,
    }

    impl Application for A11yInspectApp {
        type State = ();

        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {}

        fn reduce(
            &mut self,
            _state: &mut Self::State,
            _event: AppEvent,
            _ctx: &mut AppContext,
        ) -> EventOutcome {
            EventOutcome::new(DirtyFlags::NONE)
        }

        fn view(&mut self, _state: &Self::State, ui: &mut ViewBuilder<'_>) {
            let root_desc = RawNodeDesc::container()
                .column()
                .width(Dim::percent(100.0))
                .height(Dim::percent(100.0))
                .gap(8.0)
                .padding(unbound_abi::Edges::all(16.0));
            ui.container(0xAA11_0000, root_desc, |root| {
                if self.include_unannotated {
                    let bad_interactive = RawNodeDesc::container()
                        .size(120.0, 40.0)
                        .flags(NodeFlags::INTERACTIVE);
                    root.container(KEY_UNANNOTATED_INTERACTIVE, bad_interactive, |_| {});

                    let bad_focusable = RawNodeDesc::container()
                        .size(120.0, 40.0)
                        .flags(NodeFlags::FOCUSABLE);
                    root.container(KEY_UNANNOTATED_FOCUSABLE, bad_focusable, |_| {});
                }

                let good_desc = RawNodeDesc::container()
                    .size(120.0, 40.0)
                    .flags(NodeFlags::INTERACTIVE | NodeFlags::FOCUSABLE);
                root.container_semantic(
                    KEY_ANNOTATED_CARD,
                    good_desc,
                    SemanticIntent::new(Role::Button, "Annotated Action").with_focusable(true),
                    |_| {},
                );

                root.settings_expander(
                    KEY_EXPANDER,
                    None,
                    "Appearance",
                    "Theme settings",
                    false,
                    |_| {},
                );
                root.win11_nav_sidebar_item(KEY_NAV_ITEM, WidgetIcon::None, "General", true);
                root.win11_drill_in_card(KEY_DRILL_CARD, None, "Advanced", "More options", None);

                let mut select_desc =
                    SelectDesc::new(Rect::ZERO, vec!["Light".into(), "Dark".into()]);
                select_desc.label = "Theme".to_owned();
                select_desc.initial_selection = Some(0);
                root.select(KEY_SELECT, select_desc);

                if self.show_drawer {
                    root.drawer_left(KEY_DRAWER_SCRIM, KEY_DRAWER_BODY, 260.0, |drawer| {
                        drawer.text_primary(0xAA11_0022, "Drawer content", 14.0, 400);
                    });
                }

                if self.show_modal {
                    let modal = StandardModal::new(KEY_MODAL_SCRIM, ModalSizePreset::Sm)
                        .title("Confirm")
                        .scrim_dismissible(true);
                    root.modal(modal, |body| {
                        body.text_primary(0xAA11_0031, "Modal body", 14.0, 400);
                    });
                }
            });
        }
    }

    fn run_inspect(app: A11yInspectApp, open_select: bool) -> Value {
        let dir = temp_runtime_dir("inspect_a11y_gaps");
        let cfg = ControlPlaneConfig::default()
            .with_app_name("inspect-a11y-gaps-app")
            .with_policy(ControlPlanePolicy::Enabled)
            .with_http_loopback(true)
            .with_headless(true)
            .with_test_injectors(true)
            .with_runtime_dir(dir.clone());
        let gw = ControlPlaneGateway::start(cfg).expect("start gateway");
        let addr = gw.tcp_addr().expect("tcp addr").to_string();
        let auth = format!("Bearer {}", gw.token().expect("token"));

        let handle = gw.register_window(WindowSummary {
            id: 1,
            title: "A11y Inspect Window".to_owned(),
            is_main: true,
            is_focused: true,
            width: 800,
            height: 600,
        });

        let stop = Arc::new(AtomicBool::new(false));
        let stop_ui = Arc::clone(&stop);
        let ui_thread = std::thread::spawn(move || {
            let mut rt = AppRuntime::new(app, Vec2::new(800.0, 600.0));
            let _ = rt.frame(0.0);
            if open_select {
                if let Some(rect) = rt.widget_rect(KEY_SELECT) {
                    let center = rect.center();
                    let _ = rt.pointer_move(center);
                    let _ = rt.pointer_down(center, PointerButton::Left);
                    let _ = rt.pointer_up(center, PointerButton::Left);
                    let _ = rt.frame(0.016);
                }
            }
            while !stop_ui.load(Ordering::Relaxed) {
                handle.drain(&mut rt, 1, None, None, None);
                std::thread::sleep(Duration::from_millis(5));
            }
        });

        let (st, inspect_body) =
            raw_http_request(&addr, "GET", "/inspect", Some(&addr), Some(&auth), None);
        assert_eq!(st, 200, "GET /inspect failed: {inspect_body}");
        let inspect_json: Value = serde_json::from_str(&inspect_body).expect("parse inspect json");

        stop.store(true, Ordering::Relaxed);
        ui_thread.join().expect("join ui thread");
        drop(gw);
        let _ = std::fs::remove_dir_all(dir);
        inspect_json
    }

    // 1. 存在未标注交互/可聚焦节点时，GET /inspect 必须检出 a11y_missing_semantics 并置 clean=false，
    //    同时对已标注容器与框架内置组件零误报。
    let dirty_json = run_inspect(
        A11yInspectApp {
            include_unannotated: true,
            show_drawer: false,
            show_modal: false,
        },
        true,
    );
    assert_eq!(dirty_json["clean"], json!(false));
    let diags = dirty_json["diagnostics"].as_array().expect("diagnostics");
    let a11y_diags: Vec<&Value> = diags
        .iter()
        .filter(|d| d["rule"] == json!("a11y_missing_semantics"))
        .collect();
    assert_eq!(
        a11y_diags.len(),
        2,
        "expected exactly 2 a11y_missing_semantics violations, got: {a11y_diags:?}"
    );
    assert!(
        a11y_diags
            .iter()
            .any(|d| d["node"] == json!(KEY_UNANNOTATED_INTERACTIVE)
                && d["message"]
                    .as_str()
                    .is_some_and(|m| m.contains("Interactive node has no A11yNode"))
                && d["rect"].as_array().is_some_and(|r| r.len() == 4)
                && d["path"].as_str().is_some_and(|p| !p.is_empty())),
        "missing expected interactive violation: {a11y_diags:?}"
    );
    assert!(
        a11y_diags
            .iter()
            .any(|d| d["node"] == json!(KEY_UNANNOTATED_FOCUSABLE)
                && d["message"]
                    .as_str()
                    .is_some_and(|m| m.contains("Focusable node has no A11yNode"))),
        "missing expected focusable violation: {a11y_diags:?}"
    );
    assert!(
        !a11y_diags
            .iter()
            .any(|d| d["node"] == json!(KEY_ANNOTATED_CARD)),
        "annotated container_semantic must not trigger a11y_missing_semantics"
    );

    // 2. 仅包含已标注容器、drawer_left、Select 展开弹层等内置组件时，a11y_missing_semantics 必须清零。
    let drawer_json = run_inspect(
        A11yInspectApp {
            include_unannotated: false,
            show_drawer: true,
            show_modal: false,
        },
        true,
    );
    let drawer_a11y: Vec<&Value> = drawer_json["diagnostics"]
        .as_array()
        .expect("diagnostics")
        .iter()
        .filter(|d| d["rule"] == json!("a11y_missing_semantics"))
        .collect();
    assert!(
        drawer_a11y.is_empty(),
        "builtin drawer/select/settings/nav containers must have zero a11y_missing_semantics: {drawer_a11y:?}"
    );

    // 3. 带可点击遮罩（scrim_dismissible=true）的模态框也不应触发 a11y_missing_semantics。
    let modal_json = run_inspect(
        A11yInspectApp {
            include_unannotated: false,
            show_drawer: false,
            show_modal: true,
        },
        false,
    );
    let modal_a11y: Vec<&Value> = modal_json["diagnostics"]
        .as_array()
        .expect("diagnostics")
        .iter()
        .filter(|d| d["rule"] == json!("a11y_missing_semantics"))
        .collect();
    assert!(
        modal_a11y.is_empty(),
        "dismissible modal scrim must have zero a11y_missing_semantics: {modal_a11y:?}"
    );
}
