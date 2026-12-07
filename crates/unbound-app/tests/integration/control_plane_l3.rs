//! L3 控制面网关离屏截图与 `settle` 像素/语义树一致性集成测试。

#![cfg(all(feature = "control-plane", feature = "offscreen-test"))]

use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde_json::Value;
use unbound_app::control_plane::{
    ControlPlaneConfig, ControlPlaneGateway, ControlPlanePolicy, DesktopScreenshotResult,
    InstanceManifest, ScreenshotCallback, WindowSummary, decode_base64, resolve_instances_dir,
    run_headless_control_host, run_headless_multi_window_control_host, select_manifest,
};
use unbound_app::ctl::run_ctl_args;
use unbound_app::testing::{
    DesktopCompositeMetadata, OffscreenInitError, OffscreenTestHarness, shared_offscreen_gpu,
};
use unbound_app::{
    AppContext, AppEvent, AppRuntime, Application, DirtyFlags, EventOutcome, ViewBuilder,
};
use unbound_math::{Color, Rect};
use unbound_platform::{GhostPurpose, ScreenRect, WindowConfig, WindowPosition};
use unbound_widgets::button::emit_button;
use unbound_widgets::{ButtonDesc, ButtonVariant};

const TOGGLE_KEY: u64 = 8001;
const SWATCH_KEY: u64 = 8002;

#[derive(Default)]
struct VisualToggleApp;

struct VisualToggleState {
    active: bool,
}

impl Application for VisualToggleApp {
    type State = VisualToggleState;

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
        VisualToggleState { active: false }
    }

    fn reduce(
        &mut self,
        state: &mut Self::State,
        event: AppEvent,
        _ctx: &mut AppContext,
    ) -> EventOutcome {
        let dirty = match event {
            AppEvent::Click { node, .. } if node == TOGGLE_KEY => {
                state.active = !state.active;
                DirtyFlags::PAINT | DirtyFlags::A11Y
            }
            _ => DirtyFlags::NONE,
        };
        EventOutcome::new(dirty)
    }

    fn view(&mut self, state: &Self::State, ui: &mut ViewBuilder<'_>) {
        let btn_rect = Rect::new(20.0, 20.0, 160.0, 44.0);
        let label = if state.active {
            "Active ON"
        } else {
            "Active OFF"
        };
        let mut btn = ButtonDesc::new(btn_rect, label);
        btn.variant = if state.active {
            ButtonVariant::Primary
        } else {
            ButtonVariant::Secondary
        };
        let ctrl = ui.ctx.control_state(TOGGLE_KEY, false, false);
        let out = emit_button(TOGGLE_KEY, &btn, ctrl, &mut []);
        ui.push(TOGGLE_KEY, out);

        let swatch_rect = Rect::new(20.0, 90.0, 160.0, 120.0);
        let color = if state.active {
            Color::from_srgb8(32, 180, 96, 255)
        } else {
            Color::from_srgb8(200, 64, 64, 255)
        };
        let mut swatch_btn =
            ButtonDesc::new(swatch_rect, if state.active { "green" } else { "red" });
        swatch_btn.variant = if state.active {
            ButtonVariant::Primary
        } else {
            ButtonVariant::Secondary
        };
        let _ = color;
        let sw_ctrl = ui.ctx.control_state(SWATCH_KEY, false, false);
        let sw_out = emit_button(SWATCH_KEY, &swatch_btn, sw_ctrl, &mut []);
        ui.push(SWATCH_KEY, sw_out);
    }
}

fn http_req(addr: &str, auth: &str, method: &str, path: &str, body: Option<&str>) -> (u16, String) {
    let mut stream = TcpStream::connect(addr).expect("connect");
    stream
        .set_read_timeout(Some(Duration::from_secs(10)))
        .expect("timeout");
    let body_bytes = body.unwrap_or("").as_bytes();
    let mut req = format!(
        "{method} {path} HTTP/1.1\r\nHost: {addr}\r\nAuthorization: {auth}\r\nConnection: close\r\n"
    );
    if !body_bytes.is_empty() || method == "POST" {
        req.push_str("Content-Type: application/json\r\n");
        req.push_str(&format!("Content-Length: {}\r\n", body_bytes.len()));
    }
    req.push_str("\r\n");
    stream.write_all(req.as_bytes()).expect("write");
    if !body_bytes.is_empty() {
        stream.write_all(body_bytes).expect("write body");
    }
    stream.flush().expect("flush");
    let mut raw = String::new();
    stream.read_to_string(&mut raw).expect("read");
    let (head, b) = raw.split_once("\r\n\r\n").expect("sep");
    let code = head
        .lines()
        .next()
        .and_then(|l| l.split_whitespace().nth(1))
        .and_then(|s| s.parse::<u16>().ok())
        .expect("status");
    (code, b.to_owned())
}

#[test]
fn control_plane_settle_keeps_tree_and_offscreen_screenshot_consistent() {
    let mut harness = match OffscreenTestHarness::try_new(VisualToggleApp, 320, 260) {
        Ok(h) => h,
        Err(OffscreenInitError::NoVulkanDevice(reason)) => {
            eprintln!("[skip L3 control_plane_l3] {reason}");
            return;
        }
        Err(err) => panic!("OffscreenTestHarness init failed: {err}"),
    };
    let _ = harness.render_frame(0.0);

    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let dir = std::env::temp_dir().join(format!("unbound-ctl-l3-{}-{nanos}", std::process::id()));
    let cfg = ControlPlaneConfig::default()
        .with_app_name("l3-visual-app")
        .with_policy(ControlPlanePolicy::Enabled)
        .with_http_loopback(true)
        .with_runtime_dir(dir.clone());
    let gw = ControlPlaneGateway::start(cfg).expect("start gateway");
    let addr = gw.tcp_addr().expect("tcp addr").to_string();
    let auth = format!("Bearer {}", gw.token().expect("token"));

    let handle = gw.register_window(WindowSummary {
        id: 1,
        title: "L3 Offscreen".to_owned(),
        is_main: true,
        is_focused: true,
        width: 320,
        height: 260,
    });

    let stop = Arc::new(AtomicBool::new(false));
    let stop_bg = Arc::clone(&stop);
    let addr_bg = addr.clone();
    let auth_bg = auth.clone();

    struct StopOnDrop(Arc<AtomicBool>);
    impl Drop for StopOnDrop {
        fn drop(&mut self) {
            self.0.store(true, Ordering::Relaxed);
        }
    }

    let client = std::thread::spawn(move || {
        let _guard = StopOnDrop(stop_bg);
        // 1. 初始树与初始截图
        let (st, tree_before) = http_req(&addr_bg, &auth_bg, "GET", "/tree", None);
        assert_eq!(st, 200);
        assert!(tree_before.contains("Active OFF"));

        let (st, shot_before_json) = http_req(&addr_bg, &auth_bg, "GET", "/screenshot", None);
        assert_eq!(st, 200);
        let shot_before: Value = serde_json::from_str(&shot_before_json).expect("shot before json");
        let png_before =
            decode_base64(shot_before["base64"].as_str().expect("base64")).expect("decode png");

        // 2. 点击切换按钮并等待 settle 帧稳定
        let (st, act_res) = http_req(
            &addr_bg,
            &auth_bg,
            "POST",
            "/act",
            Some(r#"{"settle":true,"includeTree":true,"action":{"kind":"click","node":8001}}"#),
        );
        assert_eq!(st, 200);
        assert!(act_res.contains("Active ON"));

        std::thread::sleep(Duration::from_millis(50));
        // 3. 再次截图（通过 MCP tools/call 验证）
        let (st, mcp_shot) = http_req(
            &addr_bg,
            &auth_bg,
            "POST",
            "/mcp",
            Some(
                r#"{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"screenshot","arguments":{}}}"#,
            ),
        );
        assert_eq!(st, 200);
        let mcp_val: Value = serde_json::from_str(&mcp_shot).expect("mcp json");
        let b64_after = mcp_val["result"]["content"][0]["data"]
            .as_str()
            .expect("mcp image data");
        let png_after = decode_base64(b64_after).expect("decode after png");

        assert_ne!(
            png_before, png_after,
            "settled screenshot pixels must reflect semantic action state change"
        );
    });

    // 在当前线程用 OffscreenTestHarness 驱动运行时并响应截图回读
    let latest_frame = std::sync::Arc::new(std::sync::Mutex::new(
        harness.render_frame(0.0).expect("initial render_frame"),
    ));
    let mut last_active = harness.runtime().state().active;
    while !stop.load(Ordering::Relaxed) {
        let cur_active = harness.runtime().state().active;
        if cur_active != last_active {
            last_active = cur_active;
            harness.runtime_mut().invalidate();
            let img = harness.render_frame(0.0).expect("render_frame");
            *latest_frame.lock().expect("frame lock") = img;
        }

        let frame_ref = std::sync::Arc::clone(&latest_frame);
        let mut local_shot: ScreenshotCallback<VisualToggleApp> = Box::new(move |_rt| {
            let guard = frame_ref.lock().expect("frame lock");
            Ok((guard.width, guard.height, guard.rgba.clone()))
        });

        let rt_mut: &mut AppRuntime<VisualToggleApp> = harness.runtime_mut();
        handle.drain(rt_mut, 1, None, Some(&mut local_shot), None);
        std::thread::sleep(Duration::from_millis(10));
    }

    client.join().expect("join client");
    drop(gw);
    let _ = std::fs::remove_dir_all(dir);
}

fn temp_l3_dir(tag: &str) -> std::path::PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    std::env::temp_dir().join(format!(
        "unbound-ctl-l3-{tag}-{}-{nanos}",
        std::process::id()
    ))
}

fn wait_for_manifest(runtime_dir: &Path, app_name: &str) -> InstanceManifest {
    let instances_dir = resolve_instances_dir(Some(runtime_dir));
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        if let Ok(manifest) = select_manifest(&instances_dir, Some(app_name), None) {
            return manifest;
        }
        assert!(
            Instant::now() < deadline,
            "timed out waiting for control plane manifest for `{app_name}`"
        );
        std::thread::sleep(Duration::from_millis(25));
    }
}

fn assert_valid_png_bytes(bytes: &[u8], expected_w: u32, expected_h: u32) {
    assert!(
        bytes.len() > 64,
        "PNG payload too small ({} bytes)",
        bytes.len()
    );
    assert_eq!(
        &bytes[..8],
        b"\x89PNG\r\n\x1a\n",
        "PNG signature header mismatch"
    );
    assert_eq!(&bytes[12..16], b"IHDR", "PNG missing IHDR chunk");
    let width = u32::from_be_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]);
    let height = u32::from_be_bytes([bytes[20], bytes[21], bytes[22], bytes[23]]);
    assert_eq!(width, expected_w, "PNG IHDR width mismatch");
    assert_eq!(height, expected_h, "PNG IHDR height mismatch");
    assert!(
        bytes.windows(4).any(|w| w == b"IDAT"),
        "PNG missing IDAT pixel data chunk"
    );
    assert!(
        bytes.windows(4).any(|w| w == b"IEND"),
        "PNG missing IEND terminator chunk"
    );
}

#[test]
fn headless_offscreen_single_window_staged_gesture_and_ctl_screenshots() {
    match shared_offscreen_gpu() {
        Ok(_) => {}
        Err(OffscreenInitError::NoVulkanDevice(reason)) => {
            eprintln!("[skip L3 headless_offscreen_single_window] {reason}");
            return;
        }
        Err(err) => panic!("shared_offscreen_gpu failed: {err}"),
    }

    let runtime_dir = temp_l3_dir("single_offscreen");
    let dump_dir = runtime_dir.join("evidence");
    let out_png = runtime_dir.join("desktop_shot.png");
    let stop = Arc::new(AtomicBool::new(false));
    let stop_host = Arc::clone(&stop);
    let dir_host = runtime_dir.clone();

    let host = std::thread::spawn(move || {
        let cfg = ControlPlaneConfig::default()
            .with_app_name("l3-headless-single")
            .with_http_loopback(true)
            .with_runtime_dir(dir_host)
            .with_offscreen(true);
        run_headless_control_host(VisualToggleApp, cfg, 320, 260, None, None, Some(stop_host))
            .expect("run_headless_control_host offscreen");
    });

    let manifest = wait_for_manifest(&runtime_dir, "l3-headless-single");
    let addr = manifest.addr.clone();
    let token = manifest.token.clone().expect("bearer token");
    let auth = format!("Bearer {token}");

    // 1. 校验 /status 正确暴露 headless 与 offscreen 状态
    let (st, status_body) = http_req(&addr, &auth, "GET", "/status", None);
    assert_eq!(st, 200);
    let status_json: Value = serde_json::from_str(&status_body).expect("status json");
    assert_eq!(status_json["headless"], Value::Bool(true));
    assert_eq!(status_json["offscreen"], Value::Bool(true));

    // 2. 通过 ctl 执行分阶段手势：begin -> move（中途保持手势活跃并落盘 --desktop 证据）
    let begin_args: Vec<String> = vec![
        "--addr",
        &addr,
        "--token",
        &token,
        "gesture",
        "begin",
        "--node",
        "8001",
        "--dump-dir",
        dump_dir.to_str().expect("dump dir str"),
    ]
    .into_iter()
    .map(str::to_owned)
    .collect();
    run_ctl_args(&begin_args, Some("l3-headless-single")).expect("ctl gesture begin");

    let move_args: Vec<String> = vec![
        "--addr",
        &addr,
        "--token",
        &token,
        "gesture",
        "move",
        "--node",
        "8002",
        "--steps",
        "4",
        "--dump-dir",
        dump_dir.to_str().expect("dump dir str"),
        "--desktop",
    ]
    .into_iter()
    .map(str::to_owned)
    .collect();
    run_ctl_args(&move_args, Some("l3-headless-single")).expect("ctl gesture move");

    // 3. 在拖拽中途分别抓取单窗截屏与 --desktop 虚拟桌面合成截屏
    let (st, win_shot_body) = http_req(&addr, &auth, "GET", "/screenshot", None);
    assert_eq!(st, 200);
    let win_shot: DesktopScreenshotResult =
        serde_json::from_str(&win_shot_body).expect("window screenshot json");
    assert_eq!(win_shot.scope, "window");
    assert!(win_shot.desktop_metadata.is_none());
    let win_png = decode_base64(&win_shot.base64).expect("decode window png");
    assert_valid_png_bytes(&win_png, 320, 260);

    let (st, desktop_shot_body) = http_req(&addr, &auth, "GET", "/screenshot?desktop=true", None);
    assert_eq!(st, 200);
    let desktop_shot: DesktopScreenshotResult =
        serde_json::from_str(&desktop_shot_body).expect("desktop screenshot json");
    assert_eq!(desktop_shot.scope, "desktop");
    let desktop_png = decode_base64(&desktop_shot.base64).expect("decode desktop png");
    assert_valid_png_bytes(&desktop_png, 320, 260);
    let meta = desktop_shot
        .desktop_metadata
        .expect("desktop metadata present");
    assert_eq!(meta.canvas_width, 320);
    assert_eq!(meta.canvas_height, 260);
    assert_eq!(meta.windows.len(), 1);
    assert_eq!(meta.windows[0].role, "standard");
    assert_eq!(meta.windows[0].purpose, "main");
    assert!(meta.windows[0].visible);

    // 4. 通过 ctl screenshot --desktop 落盘 PNG 并校验头与尺寸
    let shot_cli_args: Vec<String> = vec![
        "--addr",
        &addr,
        "--token",
        &token,
        "screenshot",
        "--desktop",
        out_png.to_str().expect("out png str"),
    ]
    .into_iter()
    .map(str::to_owned)
    .collect();
    run_ctl_args(&shot_cli_args, Some("l3-headless-single")).expect("ctl screenshot --desktop");
    let disk_png = std::fs::read(&out_png).expect("read saved desktop png");
    assert_valid_png_bytes(&disk_png, 320, 260);

    // 5. 校验 MCP screenshot 工具支持 desktop=true 并返回图像与元数据 JSON
    let (st, mcp_body) = http_req(
        &addr,
        &auth,
        "POST",
        "/mcp",
        Some(
            r#"{"jsonrpc":"2.0","id":7,"method":"tools/call","params":{"name":"screenshot","arguments":{"desktop":true}}}"#,
        ),
    );
    assert_eq!(st, 200);
    let mcp_val: Value = serde_json::from_str(&mcp_body).expect("mcp desktop shot json");
    let mcp_b64 = mcp_val["result"]["content"][0]["data"]
        .as_str()
        .expect("mcp image base64");
    let mcp_png = decode_base64(mcp_b64).expect("decode mcp png");
    assert_valid_png_bytes(&mcp_png, 320, 260);
    let mcp_meta_text = mcp_val["result"]["content"][1]["text"]
        .as_str()
        .expect("mcp desktop metadata text");
    let mcp_meta: DesktopCompositeMetadata =
        serde_json::from_str(mcp_meta_text).expect("parse mcp desktop metadata");
    assert_eq!(mcp_meta.windows.len(), 1);

    // 6. 校验 --dump-dir --desktop 落盘的合成截图与诊断 JSON
    let move_png = std::fs::read(dump_dir.join("step-002-move.png")).expect("read dump png");
    assert_valid_png_bytes(&move_png, 320, 260);
    let move_json_text =
        std::fs::read_to_string(dump_dir.join("step-002-move.json")).expect("read dump json");
    let move_json: Value = serde_json::from_str(&move_json_text).expect("parse dump json");
    assert_eq!(move_json["active"], Value::Bool(true));
    assert_eq!(
        move_json["screenshotScope"],
        Value::String("desktop".to_owned())
    );
    assert!(move_json["desktopMetadata"]["windows"].is_array());

    // 7. 提交手势并清理宿主线程
    let commit_args: Vec<String> = vec!["--addr", &addr, "--token", &token, "gesture", "commit"]
        .into_iter()
        .map(str::to_owned)
        .collect();
    run_ctl_args(&commit_args, Some("l3-headless-single")).expect("ctl gesture commit");

    stop.store(true, Ordering::Relaxed);
    host.join().expect("join headless offscreen host");
    let _ = std::fs::remove_dir_all(runtime_dir);
}

#[test]
fn headless_offscreen_multi_window_virtual_desktop_composite_screenshot() {
    match shared_offscreen_gpu() {
        Ok(_) => {}
        Err(OffscreenInitError::NoVulkanDevice(reason)) => {
            eprintln!("[skip L3 headless_offscreen_multi_window] {reason}");
            return;
        }
        Err(err) => panic!("shared_offscreen_gpu failed: {err}"),
    }

    let runtime_dir = temp_l3_dir("multi_offscreen");
    let stop = Arc::new(AtomicBool::new(false));
    let stop_host = Arc::clone(&stop);
    let dir_host = runtime_dir.clone();

    let host = std::thread::spawn(move || {
        let primary = WindowConfig {
            title: "Main Workspace".to_owned(),
            width: 320,
            height: 240,
            position: WindowPosition::Physical { x: 0, y: 0 },
            ..WindowConfig::default()
        };
        let cfg = ControlPlaneConfig::default()
            .with_app_name("l3-headless-multi")
            .with_http_loopback(true)
            .with_runtime_dir(dir_host)
            .with_offscreen(true);
        run_headless_multi_window_control_host(
            primary,
            move |_: unbound_platform::WindowId, _: &WindowConfig| VisualToggleApp,
            cfg,
            Some(Box::new(|harness| {
                let secondary = WindowConfig {
                    title: "Secondary Tool".to_owned(),
                    width: 240,
                    height: 200,
                    position: WindowPosition::Physical { x: 360, y: 40 },
                    ..WindowConfig::default()
                };
                let _ = harness.open_window(secondary);
                let _ = harness.spawn_ghost_window(
                    GhostPurpose::TearOutPreview,
                    "TearOut Ghost",
                    ScreenRect::new(180, 100, 160, 120),
                );
            })),
            Some(stop_host),
        )
        .expect("run_headless_multi_window_control_host offscreen");
    });

    let manifest = wait_for_manifest(&runtime_dir, "l3-headless-multi");
    let addr = manifest.addr.clone();
    let token = manifest.token.clone().expect("bearer token");
    let auth = format!("Bearer {token}");

    // 等待多窗宿主完成全部 3 个虚拟桌面窗口向网关的初始同步注册。
    let mut status_json: Value = Value::Null;
    for _ in 0..80 {
        let (st, status_body) = http_req(&addr, &auth, "GET", "/status", None);
        assert_eq!(st, 200);
        status_json = serde_json::from_str(&status_body).expect("status json");
        if status_json["windows"].as_array().map(Vec::len) == Some(3) {
            break;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    assert_eq!(status_json["headless"], Value::Bool(true));
    assert_eq!(status_json["offscreen"], Value::Bool(true));
    assert_eq!(
        status_json["windows"].as_array().map(Vec::len),
        Some(3),
        "all 3 virtual desktop windows must be registered"
    );

    // 启动分阶段手势并在拖拽中途抓取单窗与多窗 Z 序虚拟桌面合成图
    let (st, _) = http_req(
        &addr,
        &auth,
        "POST",
        "/gesture",
        Some(
            r#"{"action":{"kind":"begin","target":{"kind":"node","node":8001,"anchor":"center"}}}"#,
        ),
    );
    assert_eq!(st, 200);

    let (st, move_body) = http_req(
        &addr,
        &auth,
        "POST",
        "/gesture",
        Some(
            r#"{"action":{"kind":"move","target":{"kind":"node","node":8002,"anchor":"center"},"steps":4}}"#,
        ),
    );
    assert_eq!(st, 200);
    let move_json: Value = serde_json::from_str(&move_body).expect("move json");
    assert_eq!(move_json["active"], Value::Bool(true));

    // 单窗截屏（320x240）
    let (st, single_body) = http_req(&addr, &auth, "GET", "/screenshot?window=main", None);
    assert_eq!(st, 200);
    let single_shot: DesktopScreenshotResult =
        serde_json::from_str(&single_body).expect("single window screenshot");
    assert_eq!(single_shot.scope, "window");
    let single_png = decode_base64(&single_shot.base64).expect("decode single png");
    assert_valid_png_bytes(&single_png, 320, 240);

    // POST /screenshot scope="desktop" 多窗 Z 序虚拟桌面合成截屏（画布应为 600x240）
    let (st, comp_body) = http_req(
        &addr,
        &auth,
        "POST",
        "/screenshot",
        Some(r#"{"scope":"desktop"}"#),
    );
    assert_eq!(st, 200);
    let comp_shot: DesktopScreenshotResult =
        serde_json::from_str(&comp_body).expect("desktop composite screenshot");
    assert_eq!(comp_shot.scope, "desktop");
    let comp_png = decode_base64(&comp_shot.base64).expect("decode composite png");
    assert_valid_png_bytes(&comp_png, 600, 240);

    let meta = comp_shot
        .desktop_metadata
        .expect("multi-window desktop metadata present");
    assert_eq!(meta.canvas_width, 600);
    assert_eq!(meta.canvas_height, 240);
    assert_eq!(meta.origin_x, 0);
    assert_eq!(meta.origin_y, 0);
    assert_eq!(meta.windows.len(), 3);
    assert!(
        meta.windows
            .iter()
            .any(|w| w.purpose == "main" && w.role == "standard" && w.visible)
    );
    assert!(
        meta.windows
            .iter()
            .any(|w| w.purpose == "secondary" && w.role == "standard" && w.visible)
    );
    let ghost = meta
        .windows
        .iter()
        .find(|w| w.purpose == "tearOutPreview")
        .expect("tearOutPreview ghost window metadata");
    assert_eq!(ghost.role, "ghost");
    assert!(ghost.visible);
    assert_eq!(
        ghost.z_index, 2,
        "ghost tearOutPreview window must composite above standard windows"
    );

    let (st, _) = http_req(
        &addr,
        &auth,
        "POST",
        "/gesture",
        Some(r#"{"action":{"kind":"cancel"}}"#),
    );
    assert_eq!(st, 200);

    stop.store(true, Ordering::Relaxed);
    host.join().expect("join headless multi-window host");
    let _ = std::fs::remove_dir_all(runtime_dir);
}
