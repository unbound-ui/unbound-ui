//! L2 `<app> ctl` 控制端 CLI 参数解析、6 组子命令、截图落盘与 stdio MCP 桥接测试。

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde_json::{Value, json};
use unbound_app::control_plane::{
    ControlPlaneConfig, ControlPlaneGateway, ControlPlanePolicy, ControlPlaneTransport,
    ExtensionCallback, ScreenshotCallback, run_headless_control_host, select_manifest,
};
use unbound_app::ctl::run_ctl_args;
use unbound_app::{AppContext, AppEvent, Application, DirtyFlags, EventOutcome, ViewBuilder};
use unbound_math::Rect;
use unbound_widgets::button::emit_button;
use unbound_widgets::{ButtonDesc, ButtonVariant};

const CTL_BTN_KEY: u64 = 9101;

#[derive(Default)]
struct CtlDemoApp;

struct CtlDemoState {
    count: u32,
    note: String,
}

impl Application for CtlDemoApp {
    type State = CtlDemoState;

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
        CtlDemoState {
            count: 0,
            note: "ready".to_owned(),
        }
    }

    fn reduce(
        &mut self,
        state: &mut Self::State,
        event: AppEvent,
        _ctx: &mut AppContext,
    ) -> EventOutcome {
        let dirty = match event {
            AppEvent::Click { node, .. } if node == CTL_BTN_KEY => {
                state.count += 1;
                DirtyFlags::PAINT | DirtyFlags::A11Y
            }
            _ => DirtyFlags::NONE,
        };
        EventOutcome::new(dirty)
    }

    fn view(&mut self, state: &Self::State, ui: &mut ViewBuilder<'_>) {
        let rect = Rect::new(24.0, 24.0, 180.0, 44.0);
        let mut btn = ButtonDesc::new(rect, format!("Ctl Count {} {}", state.count, state.note));
        btn.variant = ButtonVariant::Primary;
        let ctrl = ui.ctx.control_state(CTL_BTN_KEY, false, false);
        let out = emit_button(CTL_BTN_KEY, &btn, ctrl, &mut []);
        ui.push(CTL_BTN_KEY, out);
    }
}

#[test]
fn ctl_cli_executes_all_subcommands_against_headless_host() {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let dir = std::env::temp_dir().join(format!("unbound-ctl-cli-{}-{nanos}", std::process::id()));
    let instances_dir = dir.join("instances");
    let shot_path = dir.join("shot.png");
    let stop = Arc::new(AtomicBool::new(false));
    let stop_bg = Arc::clone(&stop);
    let dir_bg = dir.clone();

    let host = std::thread::spawn(move || {
        let cfg = ControlPlaneConfig::default()
            .with_app_name("ctl-cli-test")
            .with_http_loopback(true)
            .with_runtime_dir(dir_bg);
        let ext: ExtensionCallback<CtlDemoApp> = Box::new(|rt, method, params| match method {
            "app.set_note" => {
                let note = params
                    .get("note")
                    .and_then(Value::as_str)
                    .unwrap_or("ok")
                    .to_owned();
                rt.state_mut().note = note.clone();
                rt.invalidate();
                Ok(json!({ "note": note }))
            }
            other => Err(format!("unknown extension `{other}`")),
        });
        let shot: ScreenshotCallback<CtlDemoApp> = Box::new(|_rt| {
            // 2x2 纯色 RGBA8 像素用于验证 PNG 编码与落盘闭环
            Ok((2, 2, vec![255u8; 2 * 2 * 4]))
        });
        run_headless_control_host(
            CtlDemoApp,
            cfg,
            400,
            300,
            Some(ext),
            Some(shot),
            Some(stop_bg),
        )
        .expect("run headless host");
    });

    let manifest = (0..50)
        .find_map(|_| {
            std::thread::sleep(Duration::from_millis(20));
            select_manifest(&instances_dir, Some("ctl-cli-test"), None).ok()
        })
        .expect("discover manifest");
    let addr = manifest.addr;
    let tok = manifest.token.expect("token");

    let run = |extra: &[&str]| {
        let mut args = vec![
            "--addr".to_owned(),
            addr.clone(),
            "--token".to_owned(),
            tok.clone(),
        ];
        args.extend(extra.iter().map(|s| (*s).to_owned()));
        run_ctl_args(&args, Some("ctl-cli-test"))
    };

    run(&["--json", "status"]).expect("ctl status");
    run(&["windows"]).expect("ctl windows");
    run(&["tree"]).expect("ctl tree");
    run(&["find", "--name-contains", "Ctl Count"]).expect("ctl find");
    run(&["click", "9101"]).expect("ctl click");
    run(&["wait", "settled"]).expect("ctl wait");
    run(&["cmd", "list"]).expect("ctl cmd list");
    run(&["ext", "app.set_note", r#"{"note":"updated"}"#]).expect("ctl ext");
    run(&["repro"]).expect("ctl repro");
    run(&["screenshot", shot_path.to_str().expect("shot path")]).expect("ctl screenshot");
    assert!(shot_path.exists());
    let png_bytes = std::fs::read(&shot_path).expect("read png");
    assert!(png_bytes.starts_with(b"\x89PNG\r\n\x1a\n"));

    stop.store(true, Ordering::Relaxed);
    host.join().expect("join host");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn ctl_cli_executes_enhanced_gesture_dnd_clock_and_drag_status_with_dump_dir() {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let dir = std::env::temp_dir().join(format!(
        "unbound-ctl-cli-enhanced-{}-{nanos}",
        std::process::id()
    ));
    let instances_dir = dir.join("instances");
    let dump_dir = dir.join("gesture-dump");
    let stop = Arc::new(AtomicBool::new(false));
    let stop_bg = Arc::clone(&stop);
    let dir_bg = dir.clone();

    let host = std::thread::spawn(move || {
        let cfg = ControlPlaneConfig::default()
            .with_app_name("ctl-cli-enhanced")
            .with_http_loopback(true)
            .with_runtime_dir(dir_bg);
        let shot: ScreenshotCallback<CtlDemoApp> =
            Box::new(|_rt| Ok((2, 2, vec![128u8; 2 * 2 * 4])));
        run_headless_control_host(CtlDemoApp, cfg, 400, 300, None, Some(shot), Some(stop_bg))
            .expect("run headless host");
    });

    let manifest = (0..50)
        .find_map(|_| {
            std::thread::sleep(Duration::from_millis(20));
            select_manifest(&instances_dir, Some("ctl-cli-enhanced"), None).ok()
        })
        .expect("discover manifest");
    let addr = manifest.addr;
    let tok = manifest.token.expect("token");
    let dump_str = dump_dir.to_str().expect("dump dir str").to_owned();

    let run = |extra: &[&str]| {
        let mut args = vec![
            "--addr".to_owned(),
            addr.clone(),
            "--token".to_owned(),
            tok.clone(),
        ];
        args.extend(extra.iter().map(|s| (*s).to_owned()));
        run_ctl_args(&args, Some("ctl-cli-enhanced"))
    };

    // 1. 分阶段手势 + --dump-dir 编号落盘
    run(&[
        "gesture",
        "begin",
        "--node",
        "9101",
        "--anchor",
        "center",
        "--offset",
        "2,-1",
        "--dump-dir",
        &dump_str,
    ])
    .expect("gesture begin");
    run(&[
        "gesture",
        "move",
        "--node",
        "9101",
        "--anchor",
        "right-edge",
        "--steps",
        "3",
        "--dump-dir",
        &dump_str,
    ])
    .expect("gesture move");
    run(&["gesture", "hover", "--ms", "120", "--dump-dir", &dump_str]).expect("gesture hover");
    run(&["gesture", "modifier", "--alt", "--shift"]).expect("gesture modifier");
    run(&["gesture", "key", "--key", "Tab", "--pressed", "true"]).expect("gesture key");
    run(&["gesture", "wheel", "--wheel", "0,2"]).expect("gesture wheel");
    run(&["--json", "drag", "status"]).expect("drag status mid-gesture");
    run(&["gesture", "status"]).expect("gesture status");
    run(&[
        "gesture",
        "move",
        "--outside-window",
        "1",
        "--dx",
        "40",
        "--dy",
        "0",
    ])
    .expect("gesture move outside-window");

    // 原始坐标缺少 --allow-raw-coords 必须被拒绝
    assert!(
        run(&[
            "gesture",
            "move",
            "--raw-window",
            "1",
            "--x",
            "50",
            "--y",
            "50"
        ])
        .is_err(),
        "raw coords without --allow-raw-coords must fail"
    );
    run(&[
        "gesture",
        "move",
        "--raw-window",
        "1",
        "--x",
        "50",
        "--y",
        "50",
        "--allow-raw-coords",
    ])
    .expect("gesture move raw-window with flag");
    run(&["gesture", "commit", "--dump-dir", &dump_str]).expect("gesture commit");

    // 验证 cancel
    run(&["gesture", "begin", "--node", "9101"]).expect("gesture begin for cancel");
    run(&["gesture", "cancel"]).expect("gesture cancel");

    // 验证 --dump-dir 落盘了编号 JSON 与 PNG 截图
    assert!(dump_dir.join("step-001-begin.json").exists());
    assert!(dump_dir.join("step-001-begin.png").exists());
    assert!(dump_dir.join("step-002-move.json").exists());
    assert!(dump_dir.join("step-003-hover.json").exists());
    assert!(dump_dir.join("step-004-commit.json").exists());
    let png_bytes = std::fs::read(dump_dir.join("step-001-begin.png")).expect("read step png");
    assert!(png_bytes.starts_with(b"\x89PNG\r\n\x1a\n"));

    // 2. 虚拟平台拖拽注入与全部 5 类系统中断
    run(&[
        "dnd",
        "inject-enter",
        "--files",
        "/tmp/a.png,/tmp/b.png",
        "--il",
        "high",
        "--occluded",
        "true",
        "--x",
        "120",
        "--y",
        "80",
    ])
    .expect("dnd inject-enter");
    run(&[
        "dnd",
        "inject-move",
        "--x",
        "140",
        "--y",
        "90",
        "--occluded",
        "false",
    ])
    .expect("dnd inject-move");
    run(&[
        "dnd",
        "inject-drop",
        "--text",
        "hello",
        "--url",
        "https://example.com",
        "--x",
        "140",
        "--y",
        "90",
    ])
    .expect("dnd inject-drop");
    run(&["dnd", "inject-leave"]).expect("dnd inject-leave");
    run(&["dnd", "interrupt", "--alt-tab"]).expect("dnd interrupt alt-tab");
    run(&["dnd", "interrupt", "--target-switched"]).expect("dnd interrupt target-switched");
    run(&["dnd", "interrupt", "--capture-lost"]).expect("dnd interrupt capture-lost");
    run(&["dnd", "interrupt", "--right-click"]).expect("dnd interrupt right-click");
    run(&["dnd", "interrupt", "--lock"]).expect("dnd interrupt lock");

    // 3. 虚拟时钟推进与只读拖拽状态
    run(&["--json", "clock", "advance", "--ms", "250"]).expect("clock advance");
    run(&["drag", "status"]).expect("drag status");

    stop.store(true, Ordering::Relaxed);
    host.join().expect("join host");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn ctl_cli_connects_transparently_over_default_local_ipc() {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let app_name = format!("ctl-ipc-auto-{}-{nanos}", std::process::id());
    let cfg = ControlPlaneConfig::default()
        .with_app_name(app_name.clone())
        .with_policy(ControlPlanePolicy::Enabled)
        .with_transport(ControlPlaneTransport::LocalIpc);
    let gw = ControlPlaneGateway::start(cfg).expect("start local ipc gateway");
    assert!(
        gw.tcp_addr().is_none(),
        "default LocalIpc gateway must not open TCP port"
    );
    let endpoint = gw
        .ipc_endpoint()
        .expect("default LocalIpc gateway must expose ipc_endpoint")
        .to_owned();
    assert!(!endpoint.trim().is_empty());
    let manifest_path = gw.manifest_path().to_path_buf();

    let json_status_args = vec!["--json".to_owned(), "status".to_owned()];
    run_ctl_args(&json_status_args, Some(&app_name))
        .expect("ctl --json status should auto-discover and connect over local ipc");

    let plain_status_args = vec!["status".to_owned()];
    run_ctl_args(&plain_status_args, Some(&app_name))
        .expect("ctl status should auto-discover and connect over local ipc");

    drop(gw);
    assert!(
        !manifest_path.exists(),
        "manifest must be removed on gateway drop"
    );
    #[cfg(unix)]
    assert!(
        !std::path::Path::new(&endpoint).exists(),
        "unix ipc socket must be removed on gateway drop"
    );
}
