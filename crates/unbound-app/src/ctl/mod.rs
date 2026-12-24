//! 内嵌单二进制自托管 `<app> ctl` 控制端与 stdio MCP 桥接。
//!
//! 在宿主应用 `main()` 入口调用 [`maybe_run_ctl`] 或 [`maybe_run_ctl_for`]：
//! 当首个命令行参数为 `ctl` 时，直接跳过窗口创建与 GPU 初始化，作为轻量 CLI 客户端
//! 读取用户私有运行时目录中的实例发现清单并操控运行中的同应用主实例。

mod render_cli;

pub use render_cli::{
    parse_render_capture_args, parse_render_diag_args, parse_render_diff_args,
    parse_render_events_args, parse_render_inspect_args, parse_render_pixel_args,
    parse_render_readback_args,
};

use std::io::{BufRead, Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::control_plane::ipc::{IpcStream, cleanup_stale_ipc_endpoint, connect_ipc};
use crate::control_plane::{
    ClipboardOutcome, ClipboardRequest, ConsoleQueryResponse, ControlStatus, CursorSnapshot,
    DevToolsNavigateRequest, DevToolsNavigateResponse, DevToolsPanelTarget, DndInjectSpec,
    DndIntegrityLevelSpec, DndInterruptSpec, DndPayloadSpec, HoverOutcome, HoverRequest,
    InspectJson, InstanceManifest, KeyOutcome, KeyRequest, NodeSnapshot, PerfDiffAction,
    PerfDiffRequest, PerfDiffResponse, PerfMemoryResponse, PerfRecordStartResponse,
    PerfRecordStopResponse, PerfSnapshotResponse, PerfVramResourcesResponse,
    PerformanceSubViewTarget, ResizeOutcome, ResizeRequest, TreeSnapshot, WindowSummary,
    decode_base64, list_active_manifests, remove_manifest, resolve_instances_dir,
    select_manifest_with_path,
};
use crate::gesture::{
    DragDiagnosticsSnapshot, DragModifiersSnapshot, GesturePointerButton, SemanticAnchor,
    SemanticAnchorTarget, StagedGestureAction,
};

/// 控制端连接选项。
#[derive(Clone, Debug, Default)]
pub struct CtlConnectionOptions {
    /// 目标应用名（`None` 表示不限应用名，由发现清单自动匹配）。
    pub app_name: Option<String>,
    /// 显式指定目标进程 PID。
    pub pid: Option<u32>,
    /// 目标窗口路由（`main` / `focused` / 窗口 ID）。
    pub window: Option<String>,
    /// 显式指定网关地址（跳过清单发现）。
    pub addr: Option<String>,
    /// 显式指定 Bearer 令牌。
    pub token: Option<String>,
    /// 是否不携带鉴权头（仅用于 `--ctl-no-auth` 调试实例）。
    pub no_auth: bool,
    /// 若目标应用尚未运行，自动以后台模式拉起主实例并等待就绪。
    pub launch: bool,
    /// 是否以机器可读 JSON 输出结果。
    pub json: bool,
    /// 可选覆盖运行时目录（测试隔离用）。
    pub runtime_dir: Option<PathBuf>,
}

/// 在应用 `main()` 最顶部拦截 `<app> ctl ...` 入口。
///
/// 若首个参数不是 `ctl`，立即返回 `None` 以便正常启动窗口或子命令；
/// 若命中 `ctl`，则执行控制端逻辑并返回退出码（不创建任何窗口或 GPU 上下文）。
#[must_use]
pub fn maybe_run_ctl() -> Option<i32> {
    let default_app = std::env::current_exe()
        .ok()
        .and_then(|p| p.file_stem().and_then(|s| s.to_str()).map(str::to_owned));
    maybe_run_ctl_with_default_app(default_app.as_deref())
}

/// 在指定默认应用名的宿主 `main()` 最顶部拦截 `<app> ctl ...` 入口。
#[must_use]
pub fn maybe_run_ctl_for(app_name: &str) -> Option<i32> {
    maybe_run_ctl_with_default_app(Some(app_name))
}

#[cfg(windows)]
fn attach_parent_console_if_needed() {
    const ATTACH_PARENT_PROCESS: u32 = u32::MAX;
    unsafe extern "system" {
        fn AttachConsole(dwProcessId: u32) -> i32;
    }
    // SAFETY: 仅在 CLI 子命令入口尝试附着父控制台；若已附着或无父控制台则忽略返回值。
    unsafe {
        let _ = AttachConsole(ATTACH_PARENT_PROCESS);
    }
}

#[cfg(not(windows))]
fn attach_parent_console_if_needed() {}

fn maybe_run_ctl_with_default_app(default_app: Option<&str>) -> Option<i32> {
    let args: Vec<String> = std::env::args().collect();
    if args.get(1).map(String::as_str) != Some("ctl") {
        return None;
    }
    attach_parent_console_if_needed();
    let code = match run_ctl_args(&args[2..], default_app) {
        Ok(()) => 0,
        Err(err) => {
            eprintln!("ctl error: {err}");
            1
        }
    };
    Some(code)
}

/// 供独立多应用开发工具（如 `unbound-ctl`）调用的 CLI 入口。
pub fn run_ctl_cli_from_env(default_app: Option<&str>) -> i32 {
    attach_parent_console_if_needed();
    let args: Vec<String> = std::env::args().collect();
    let slice = args.get(1..).unwrap_or_default();
    match run_ctl_args(slice, default_app) {
        Ok(()) => 0,
        Err(err) => {
            eprintln!("ctl error: {err}");
            1
        }
    }
}

/// 执行解析后的 `ctl` 参数序列（不依赖全局 `env::args`，便于测试调用）。
pub fn run_ctl_args(args: &[String], default_app: Option<&str>) -> Result<(), String> {
    let (opts, rest) = parse_global_options(args, default_app)?;
    if rest.is_empty() || matches!(rest[0].as_str(), "help" | "--help" | "-h") {
        print_usage();
        return Ok(());
    }

    let mut last_err = None;
    for attempt in 0..4 {
        let endpoint = resolve_endpoint(&opts)?;
        match execute_ctl_subcommand(&endpoint, &opts, &rest) {
            Ok(()) => return Ok(()),
            Err(err) if err.is_connection_refused && opts.addr.is_none() && attempt < 3 => {
                if let Some(ref path) = endpoint.manifest_path {
                    remove_manifest(path);
                }
                if let Some(ref ipc) = endpoint.ipc_endpoint {
                    cleanup_stale_ipc_endpoint(ipc);
                }
                last_err = Some(err.message);
                continue;
            }
            Err(err) => return Err(err.message),
        }
    }
    Err(last_err.unwrap_or_else(|| "failed to connect to control plane".to_owned()))
}

struct CtlCallError {
    message: String,
    is_connection_refused: bool,
}

impl From<String> for CtlCallError {
    fn from(message: String) -> Self {
        Self {
            message,
            is_connection_refused: false,
        }
    }
}

impl From<CtlCallError> for String {
    fn from(err: CtlCallError) -> Self {
        err.message
    }
}

fn execute_ctl_subcommand(
    endpoint: &ResolvedEndpoint,
    opts: &CtlConnectionOptions,
    rest: &[String],
) -> Result<(), CtlCallError> {
    let cmd = rest[0].as_str();
    let tail = &rest[1..];

    match cmd {
        "status" => {
            let val = http_call(endpoint, "GET", "/status", None)?;
            if opts.json {
                println!("{}", serde_json::to_string_pretty(&val).unwrap_or_default());
            } else {
                let status: ControlStatus =
                    serde_json::from_value(val).map_err(|e| format!("invalid status: {e}"))?;
                let ipc = status.ipc_endpoint.as_deref().filter(|s| !s.is_empty());
                let addr = status.addr.as_str();
                let endpoint_part = match ipc {
                    Some(ep) if !addr.is_empty() => format!("ipc={ep} addr={addr}"),
                    Some(ep) => format!("ipc={ep}"),
                    None => format!("addr={addr}"),
                };
                println!(
                    "app={} pid={} {} headless={} offscreen={} auth={} windows={} uptime_ms={}",
                    status.app_name,
                    status.pid,
                    endpoint_part,
                    status.headless,
                    status.offscreen,
                    !status.no_auth,
                    status.windows.len(),
                    status.uptime_ms
                );
            }
        }
        "windows" => {
            let val = http_call(endpoint, "GET", "/windows", None)?;
            if opts.json {
                println!("{}", serde_json::to_string_pretty(&val).unwrap_or_default());
            } else {
                let windows: Vec<WindowSummary> =
                    serde_json::from_value(val).map_err(|e| format!("invalid windows: {e}"))?;
                for w in windows {
                    println!(
                        "id={} title={:?} main={} focused={} size={}x{}",
                        w.id, w.title, w.is_main, w.is_focused, w.width, w.height
                    );
                }
            }
        }
        "tree" => {
            let path = with_window_query("/tree", opts.window.as_deref());
            let val = http_call(endpoint, "GET", &path, None)?;
            if opts.json {
                println!("{}", serde_json::to_string_pretty(&val).unwrap_or_default());
            } else {
                let tree: TreeSnapshot =
                    serde_json::from_value(val).map_err(|e| format!("invalid tree: {e}"))?;
                println!(
                    "root={} focus={} nodes={}",
                    tree.root,
                    tree.focus,
                    tree.nodes.len()
                );
                for node in &tree.nodes {
                    print_node_line(node);
                }
            }
        }
        "find" => {
            let query = parse_find_query(tail).map_err(CtlCallError::from)?;
            let mut body = json!({ "query": query });
            if let Some(ref w) = opts.window {
                body["window"] = json!(w);
            }
            let val = http_call(endpoint, "POST", "/find", Some(&body))?;
            if opts.json {
                println!("{}", serde_json::to_string_pretty(&val).unwrap_or_default());
            } else {
                let nodes: Vec<NodeSnapshot> =
                    serde_json::from_value(val).map_err(|e| format!("invalid find result: {e}"))?;
                for node in &nodes {
                    print_node_line(node);
                }
            }
        }
        "act" => {
            let action = parse_act_args(tail).map_err(CtlCallError::from)?;
            run_action(endpoint, opts, action)?;
        }
        "click" => {
            let node = parse_node_id(tail.first()).map_err(CtlCallError::from)?;
            run_action(endpoint, opts, json!({ "kind": "click", "node": node }))?;
        }
        "type" => {
            let node = parse_node_id(tail.first()).map_err(CtlCallError::from)?;
            let text = tail.get(1..).unwrap_or_default().join(" ");
            run_action(
                endpoint,
                opts,
                json!({ "kind": "setText", "node": node, "text": text }),
            )?;
        }
        "scroll" => {
            let node = parse_node_id(tail.first()).map_err(CtlCallError::from)?;
            let dx = tail
                .get(1)
                .and_then(|s| s.parse::<f32>().ok())
                .unwrap_or(0.0);
            let dy = tail
                .get(2)
                .and_then(|s| s.parse::<f32>().ok())
                .ok_or_else(|| "usage: ctl scroll <node> <dx> <dy>".to_owned())?;
            run_action(
                endpoint,
                opts,
                json!({ "kind": "scroll", "node": node, "dx": dx, "dy": dy }),
            )?;
        }
        "wait" => {
            let (condition, timeout_ms) = parse_wait_args(tail)?;
            let mut body = json!({ "condition": condition, "timeoutMs": timeout_ms });
            if let Some(ref w) = opts.window {
                body["window"] = json!(w);
            }
            let val = http_call(endpoint, "POST", "/wait", Some(&body))?;
            if opts.json {
                println!("{}", serde_json::to_string_pretty(&val).unwrap_or_default());
            } else {
                println!("ok elapsed_ms={}", val["elapsedMs"].as_u64().unwrap_or(0));
            }
        }
        "cmd" => {
            let sub = tail.first().map(String::as_str).unwrap_or("");
            match sub {
                "list" => {
                    let path = with_window_query("/commands", opts.window.as_deref());
                    let val = http_call(endpoint, "GET", &path, None)?;
                    if opts.json {
                        println!("{}", serde_json::to_string_pretty(&val).unwrap_or_default());
                    } else if let Some(arr) = val.as_array() {
                        for item in arr {
                            let id = item["id"].as_str().unwrap_or("");
                            let title = item["title"].as_str().unwrap_or("");
                            let shortcut = item["shortcut"].as_str().unwrap_or("-");
                            println!("{id}\t{title}\t[{shortcut}]");
                        }
                    }
                }
                "run" => {
                    let id = tail
                        .get(1)
                        .ok_or_else(|| "usage: ctl cmd run <command-id>".to_owned())?;
                    let mut body = json!({ "id": id, "settle": true });
                    if let Some(ref w) = opts.window {
                        body["window"] = json!(w);
                    }
                    let val = http_call(endpoint, "POST", "/commands/run", Some(&body))?;
                    if opts.json {
                        println!("{}", serde_json::to_string_pretty(&val).unwrap_or_default());
                    } else {
                        println!(
                            "ok settled_frames={}",
                            val["settledFrames"].as_u64().unwrap_or(0)
                        );
                    }
                }
                _ => {
                    return Err(CtlCallError::from(
                        "usage: ctl cmd <list|run> [command-id]".to_owned(),
                    ));
                }
            }
        }
        "ext" => {
            let method = tail
                .first()
                .ok_or_else(|| "usage: ctl ext <app.method> [json-params]".to_owned())?;
            let params = match tail.get(1) {
                Some(raw) => {
                    serde_json::from_str(raw).map_err(|e| format!("invalid JSON params: {e}"))?
                }
                None => Value::Null,
            };
            let mut body = json!({ "method": method, "params": params, "settle": true });
            if let Some(ref w) = opts.window {
                body["window"] = json!(w);
            }
            let val = http_call(endpoint, "POST", "/ext", Some(&body))?;
            println!("{}", serde_json::to_string_pretty(&val).unwrap_or_default());
        }
        "screenshot" => {
            let parsed = parse_screenshot_args(tail).map_err(CtlCallError::from)?;
            let path = build_screenshot_path(opts.window.as_deref(), parsed.desktop);
            let val = http_call(endpoint, "GET", &path, None)?;
            if let Some(ref file_path) = parsed.out_file {
                let b64 = val["base64"]
                    .as_str()
                    .ok_or_else(|| "missing base64 screenshot data".to_owned())?;
                let bytes = decode_base64(b64)?;
                if let Some(parent) = Path::new(file_path).parent() {
                    if !parent.as_os_str().is_empty() {
                        std::fs::create_dir_all(parent).map_err(|e| {
                            format!(
                                "failed to create screenshot dir `{}`: {e}",
                                parent.display()
                            )
                        })?;
                    }
                }
                std::fs::write(file_path, bytes)
                    .map_err(|e| format!("failed to write screenshot `{file_path}`: {e}"))?;
            }
            if opts.json {
                println!("{}", serde_json::to_string_pretty(&val).unwrap_or_default());
            } else {
                let w = val["width"].as_u64().unwrap_or(0);
                let h = val["height"].as_u64().unwrap_or(0);
                let scope_tag = if parsed.desktop { "desktop png" } else { "png" };
                match parsed.out_file.as_deref() {
                    Some(p) => println!("saved {w}x{h} {scope_tag} -> {p}"),
                    None => println!(
                        "captured {w}x{h} {scope_tag} ({} bytes base64)",
                        val["base64"].as_str().map_or(0, str::len)
                    ),
                }
            }
        }
        "gesture" => {
            let parsed = parse_gesture_args(tail).map_err(CtlCallError::from)?;
            let val = if matches!(parsed.action, StagedGestureAction::Status) {
                let path = with_window_query("/gesture/status", opts.window.as_deref());
                http_call(endpoint, "GET", &path, None)?
            } else {
                let mut body = json!({
                    "action": parsed.action,
                    "allowRawCoords": parsed.allow_raw_coords,
                });
                if let Some(ref w) = opts.window {
                    body["window"] = json!(w);
                }
                http_call(endpoint, "POST", "/gesture", Some(&body))?
            };
            if let Some(ref dump_dir) = parsed.dump_dir {
                dump_gesture_evidence(
                    endpoint,
                    opts,
                    dump_dir,
                    parsed.subcommand,
                    parsed.desktop,
                    &val,
                )
                .map_err(CtlCallError::from)?;
            }
            if opts.json {
                println!("{}", serde_json::to_string_pretty(&val).unwrap_or_default());
            } else {
                let action = val["action"].as_str().unwrap_or(parsed.subcommand);
                let session = val["sessionId"].as_str().unwrap_or("-");
                let active = val["active"].as_bool().unwrap_or(false);
                let px = val["pointer"][0].as_f64().unwrap_or(0.0);
                let py = val["pointer"][1].as_f64().unwrap_or(0.0);
                let frames = val["framesStepped"].as_u64().unwrap_or(0);
                println!(
                    "ok action={action} session={session} active={active} pointer=[{px:.1},{py:.1}] frames={frames}"
                );
            }
        }
        "dnd" => {
            let spec = parse_dnd_args(tail).map_err(CtlCallError::from)?;
            let mut body = json!({ "dnd": spec });
            if let Some(ref w) = opts.window {
                body["window"] = json!(w);
            }
            let val = http_call(endpoint, "POST", "/dnd", Some(&body))?;
            if opts.json {
                println!("{}", serde_json::to_string_pretty(&val).unwrap_or_default());
            } else {
                println!(
                    "ok kind={} il={} occluded={} pending_drops={} pending_interrupts={}",
                    val["kind"].as_str().unwrap_or("-"),
                    val["processIntegrity"].as_str().unwrap_or("-"),
                    val["occludedByExternal"].as_bool().unwrap_or(false),
                    val["pendingDropEvents"].as_u64().unwrap_or(0),
                    val["pendingInterrupts"].as_u64().unwrap_or(0),
                );
            }
        }
        "clock" => {
            let ms = parse_clock_args(tail).map_err(CtlCallError::from)?;
            let mut body = json!({ "ms": ms });
            if let Some(ref w) = opts.window {
                body["window"] = json!(w);
            }
            let val = http_call(endpoint, "POST", "/clock/advance", Some(&body))?;
            if opts.json {
                println!("{}", serde_json::to_string_pretty(&val).unwrap_or_default());
            } else {
                println!(
                    "ok mode={} requested_ms={} steps={} now_ms={}",
                    val["mode"].as_str().unwrap_or("-"),
                    val["requestedMs"].as_u64().unwrap_or(ms),
                    val["steps"].as_u64().unwrap_or(0),
                    val["nowMs"].as_u64().unwrap_or(0),
                );
            }
        }
        "drag" => {
            let sub = tail.first().map(String::as_str).unwrap_or("");
            if sub != "status" {
                return Err(CtlCallError::from("usage: ctl drag status".to_owned()));
            }
            let path = with_window_query("/drag/status", opts.window.as_deref());
            let val = http_call(endpoint, "GET", &path, None)?;
            if opts.json {
                println!("{}", serde_json::to_string_pretty(&val).unwrap_or_default());
            } else {
                let snap: DragDiagnosticsSnapshot =
                    serde_json::from_value(val).map_err(|e| format!("invalid drag status: {e}"))?;
                println!(
                    "session={} drag={} pointer=[{:.1},{:.1}] hit_window={} occluded={}",
                    snap.session_id.as_deref().unwrap_or("-"),
                    snap.active_drag_kind.as_deref().unwrap_or("-"),
                    snap.pointer_screen[0],
                    snap.pointer_screen[1],
                    snap.hit_window
                        .map_or_else(|| "-".to_owned(), |id| id.to_string()),
                    snap.occluded_by_external,
                );
            }
        }
        "hover" => {
            let req = parse_hover_args(tail).map_err(CtlCallError::from)?;
            let mut body =
                serde_json::to_value(&req).map_err(|e| format!("serialize hover request: {e}"))?;
            if let Some(ref w) = opts.window {
                body["window"] = json!(w);
            }
            let val = http_call(endpoint, "POST", "/hover", Some(&body))?;
            if opts.json {
                println!("{}", serde_json::to_string_pretty(&val).unwrap_or_default());
            } else {
                let outcome: HoverOutcome = serde_json::from_value(val)
                    .map_err(|e| format!("invalid hover response: {e}"))?;
                println!(
                    "ok pointer=[{:.1},{:.1}] hovered={} cursor={} frames={}",
                    outcome.pointer[0],
                    outcome.pointer[1],
                    outcome
                        .hovered_node
                        .map_or_else(|| "-".to_owned(), |id| id.to_string()),
                    outcome.cursor.kind,
                    outcome.settled_frames,
                );
            }
        }
        "cursor" => {
            let path = with_window_query("/cursor", opts.window.as_deref());
            let val = http_call(endpoint, "GET", &path, None)?;
            if opts.json {
                println!("{}", serde_json::to_string_pretty(&val).unwrap_or_default());
            } else {
                let snap: CursorSnapshot = serde_json::from_value(val)
                    .map_err(|e| format!("invalid cursor response: {e}"))?;
                let custom = snap
                    .custom_id
                    .map_or_else(String::new, |id| format!(" custom_id={id}"));
                println!(
                    "cursor={}{} pointer=[{:.1},{:.1}] hovered={}",
                    snap.kind,
                    custom,
                    snap.pointer[0],
                    snap.pointer[1],
                    snap.hovered_node
                        .map_or_else(|| "-".to_owned(), |id| id.to_string()),
                );
            }
        }
        "clipboard" => {
            let req = parse_clipboard_args(tail).map_err(CtlCallError::from)?;
            let val = match req {
                ClipboardRequest::Read => {
                    let path = with_window_query("/clipboard", opts.window.as_deref());
                    http_call(endpoint, "GET", &path, None)?
                }
                other => {
                    let mut body = serde_json::to_value(&other)
                        .map_err(|e| format!("serialize clipboard request: {e}"))?;
                    if let Some(ref w) = opts.window {
                        body["window"] = json!(w);
                    }
                    http_call(endpoint, "POST", "/clipboard", Some(&body))?
                }
            };
            if opts.json {
                println!("{}", serde_json::to_string_pretty(&val).unwrap_or_default());
            } else {
                let outcome: ClipboardOutcome = serde_json::from_value(val)
                    .map_err(|e| format!("invalid clipboard response: {e}"))?;
                match outcome.text {
                    Some(text) => println!("{text}"),
                    None => println!("<empty>"),
                }
            }
        }
        "resize" => {
            let req = parse_resize_args(tail).map_err(CtlCallError::from)?;
            let mut body =
                serde_json::to_value(&req).map_err(|e| format!("serialize resize request: {e}"))?;
            if let Some(ref w) = opts.window {
                body["window"] = json!(w);
            }
            let val = http_call(endpoint, "POST", "/resize", Some(&body))?;
            if opts.json {
                println!("{}", serde_json::to_string_pretty(&val).unwrap_or_default());
            } else {
                let outcome: ResizeOutcome = serde_json::from_value(val)
                    .map_err(|e| format!("invalid resize response: {e}"))?;
                println!(
                    "ok logical={:.0}x{:.0} physical={}x{} scale={:.2} frames={}",
                    outcome.logical_size[0],
                    outcome.logical_size[1],
                    outcome.physical_size[0],
                    outcome.physical_size[1],
                    outcome.scale_factor,
                    outcome.settled_frames,
                );
            }
        }
        "key" => {
            let req = parse_key_args(tail).map_err(CtlCallError::from)?;
            let mut body =
                serde_json::to_value(&req).map_err(|e| format!("serialize key request: {e}"))?;
            if let Some(ref w) = opts.window {
                body["window"] = json!(w);
            }
            let val = http_call(endpoint, "POST", "/key", Some(&body))?;
            if opts.json {
                println!("{}", serde_json::to_string_pretty(&val).unwrap_or_default());
            } else {
                let outcome: KeyOutcome = serde_json::from_value(val)
                    .map_err(|e| format!("invalid key response: {e}"))?;
                let mut mods = Vec::new();
                if outcome.modifiers.ctrl {
                    mods.push("ctrl");
                }
                if outcome.modifiers.shift {
                    mods.push("shift");
                }
                if outcome.modifiers.alt {
                    mods.push("alt");
                }
                if outcome.modifiers.meta {
                    mods.push("meta");
                }
                let mods_str = if mods.is_empty() {
                    "none".to_owned()
                } else {
                    mods.join("+")
                };
                println!(
                    "ok key={} modifiers={} frames={}",
                    outcome.key, mods_str, outcome.settled_frames,
                );
            }
        }
        "inspect" => {
            let path = with_window_query("/inspect", opts.window.as_deref());
            let val = http_call(endpoint, "GET", &path, None)?;
            if opts.json {
                println!("{}", serde_json::to_string_pretty(&val).unwrap_or_default());
            } else {
                let report: InspectJson = serde_json::from_value(val)
                    .map_err(|e| format!("invalid inspect response: {e}"))?;
                println!(
                    "window={} viewport={:.0}x{:.0} scale={:.2} cursor={} layout_nodes={} semantic_nodes={} clean={} diagnostics={} elapsed_us={}",
                    report.window_id,
                    report.viewport[0],
                    report.viewport[1],
                    report.scale_factor,
                    report.cursor.kind,
                    report.layout_nodes,
                    report.tree.nodes.len(),
                    report.clean,
                    report.diagnostics.len(),
                    report.elapsed_us,
                );
                for diag in &report.diagnostics {
                    println!(
                        "  [{}] node=#{} path={} {}",
                        diag.rule, diag.node, diag.path, diag.message
                    );
                }
            }
        }
        "perf" => {
            execute_perf_subcommand(endpoint, opts, tail)?;
        }
        "devtools" => {
            execute_devtools_subcommand(endpoint, opts, tail)?;
        }
        "render" => {
            render_cli::execute_render_subcommand(endpoint, opts, tail)?;
        }
        "console" => {
            execute_console_subcommand(endpoint, opts, tail)?;
        }
        "repro" => {
            let val = http_call(endpoint, "GET", "/repro", None)?;
            println!("{}", serde_json::to_string_pretty(&val).unwrap_or_default());
        }
        "mcp" => {
            run_stdio_mcp_bridge(endpoint)?;
        }
        other => {
            return Err(CtlCallError::from(format!(
                "unknown ctl subcommand `{other}`"
            )));
        }
    }

    Ok(())
}

struct ParsedScreenshotCli {
    desktop: bool,
    out_file: Option<String>,
}

fn parse_screenshot_args(args: &[String]) -> Result<ParsedScreenshotCli, String> {
    let mut desktop = false;
    let mut out_file: Option<String> = None;
    for arg in args {
        match arg.as_str() {
            "--desktop" => desktop = true,
            other if other.starts_with('-') => {
                return Err(format!("unknown screenshot flag `{other}`"));
            }
            other if out_file.is_none() => out_file = Some(other.to_owned()),
            other => {
                return Err(format!(
                    "unexpected extra argument `{other}` (usage: ctl screenshot [--desktop] [<out.png>])"
                ));
            }
        }
    }
    Ok(ParsedScreenshotCli { desktop, out_file })
}

struct ParsedGestureCli {
    subcommand: &'static str,
    action: StagedGestureAction,
    allow_raw_coords: bool,
    dump_dir: Option<PathBuf>,
    desktop: bool,
}

fn parse_gesture_args(args: &[String]) -> Result<ParsedGestureCli, String> {
    let sub = args.first().map(String::as_str).unwrap_or("");
    let flags = args.get(1..).unwrap_or_default();

    let mut dump_dir: Option<PathBuf> = None;
    let mut desktop = false;
    let mut allow_raw_coords = false;
    let mut node_id: Option<u64> = None;
    let mut anchor = SemanticAnchor::Center;
    let mut offset_dp = [0.0f32, 0.0f32];
    let mut outside_window: Option<u64> = None;
    let mut raw_window: Option<u64> = None;
    let mut dx: Option<f32> = None;
    let mut dy: Option<f32> = None;
    let mut x: Option<f32> = None;
    let mut y: Option<f32> = None;
    let mut steps: usize = 4;
    let mut ms: Option<u64> = None;
    let mut button = GesturePointerButton::Left;
    let mut alt = false;
    let mut ctrl = false;
    let mut shift = false;
    let mut meta = false;
    let mut key: Option<String> = None;
    let mut pressed = true;
    let mut wheel: Option<[f32; 2]> = None;

    let mut i = 0;
    while i < flags.len() {
        match flags[i].as_str() {
            "--dump-dir" => {
                i += 1;
                let v = flags.get(i).ok_or("--dump-dir requires a directory path")?;
                dump_dir = Some(PathBuf::from(v));
            }
            "--desktop" => desktop = true,
            "--allow-raw-coords" => allow_raw_coords = true,
            "--node" => {
                i += 1;
                let v = flags.get(i).ok_or("--node requires a node id")?;
                node_id = Some(
                    v.parse::<u64>()
                        .map_err(|_| format!("invalid --node `{v}`"))?,
                );
            }
            "--anchor" => {
                i += 1;
                let v = flags.get(i).ok_or("--anchor requires a value")?;
                anchor = SemanticAnchor::parse(v)?;
            }
            "--offset" => {
                i += 1;
                let v = flags.get(i).ok_or("--offset requires `dx,dy`")?;
                offset_dp = parse_f32_pair(v, "--offset")?;
            }
            "--outside-window" => {
                i += 1;
                let v = flags
                    .get(i)
                    .ok_or("--outside-window requires a window id")?;
                outside_window = Some(
                    v.parse::<u64>()
                        .map_err(|_| format!("invalid --outside-window `{v}`"))?,
                );
            }
            "--raw-window" => {
                i += 1;
                let v = flags.get(i).ok_or("--raw-window requires a window id")?;
                raw_window = Some(
                    v.parse::<u64>()
                        .map_err(|_| format!("invalid --raw-window `{v}`"))?,
                );
            }
            "--dx" => {
                i += 1;
                let v = flags.get(i).ok_or("--dx requires a number")?;
                dx = Some(
                    v.parse::<f32>()
                        .map_err(|_| format!("invalid --dx `{v}`"))?,
                );
            }
            "--dy" => {
                i += 1;
                let v = flags.get(i).ok_or("--dy requires a number")?;
                dy = Some(
                    v.parse::<f32>()
                        .map_err(|_| format!("invalid --dy `{v}`"))?,
                );
            }
            "--x" => {
                i += 1;
                let v = flags.get(i).ok_or("--x requires a number")?;
                x = Some(v.parse::<f32>().map_err(|_| format!("invalid --x `{v}`"))?);
            }
            "--y" => {
                i += 1;
                let v = flags.get(i).ok_or("--y requires a number")?;
                y = Some(v.parse::<f32>().map_err(|_| format!("invalid --y `{v}`"))?);
            }
            "--steps" => {
                i += 1;
                let v = flags.get(i).ok_or("--steps requires an integer")?;
                steps = v
                    .parse::<usize>()
                    .map_err(|_| format!("invalid --steps `{v}`"))?;
            }
            "--ms" => {
                i += 1;
                let v = flags.get(i).ok_or("--ms requires an integer")?;
                ms = Some(
                    v.parse::<u64>()
                        .map_err(|_| format!("invalid --ms `{v}`"))?,
                );
            }
            "--button" => {
                i += 1;
                let v = flags
                    .get(i)
                    .ok_or("--button requires `left|right|middle`")?;
                button = match v.to_ascii_lowercase().as_str() {
                    "left" => GesturePointerButton::Left,
                    "right" => GesturePointerButton::Right,
                    "middle" => GesturePointerButton::Middle,
                    _ => return Err(format!("invalid --button `{v}`")),
                };
            }
            "--alt" => {
                let (val, consumed) = parse_optional_bool_flag(flags.get(i + 1));
                alt = val;
                if consumed {
                    i += 1;
                }
            }
            "--ctrl" => {
                let (val, consumed) = parse_optional_bool_flag(flags.get(i + 1));
                ctrl = val;
                if consumed {
                    i += 1;
                }
            }
            "--shift" => {
                let (val, consumed) = parse_optional_bool_flag(flags.get(i + 1));
                shift = val;
                if consumed {
                    i += 1;
                }
            }
            "--meta" => {
                let (val, consumed) = parse_optional_bool_flag(flags.get(i + 1));
                meta = val;
                if consumed {
                    i += 1;
                }
            }
            "--key" => {
                i += 1;
                key = Some(flags.get(i).ok_or("--key requires a key name")?.clone());
            }
            "--pressed" => {
                i += 1;
                let v = flags.get(i).ok_or("--pressed requires `true|false`")?;
                pressed = parse_bool_strict(v, "--pressed")?;
            }
            "--wheel" => {
                i += 1;
                let v = flags.get(i).ok_or("--wheel requires `dx,dy`")?;
                wheel = Some(parse_f32_pair(v, "--wheel")?);
            }
            other => return Err(format!("unknown gesture flag `{other}`")),
        }
        i += 1;
    }

    let build_target = || -> Result<SemanticAnchorTarget, String> {
        let mut count = 0u8;
        if node_id.is_some() {
            count += 1;
        }
        if outside_window.is_some() {
            count += 1;
        }
        if raw_window.is_some() {
            count += 1;
        }
        if count == 0 {
            return Err(
                "missing gesture target: provide `--node <id>`, `--outside-window <id>`, or `--raw-window <id> --x <x> --y <y> --allow-raw-coords`"
                    .to_owned(),
            );
        }
        if count > 1 {
            return Err(
                "ambiguous gesture target: specify only one of `--node`, `--outside-window`, or `--raw-window`"
                    .to_owned(),
            );
        }
        if let Some(node) = node_id {
            return Ok(SemanticAnchorTarget::Node {
                node,
                anchor,
                offset_dp,
                window: None,
            });
        }
        if let Some(win) = outside_window {
            return Ok(SemanticAnchorTarget::OutsideWindow {
                window: win,
                dx: dx.unwrap_or(0.0),
                dy: dy.unwrap_or(0.0),
            });
        }
        let Some(win) = raw_window else {
            return Err("missing required --raw-window value".to_owned());
        };
        let px = x.ok_or("--raw-window requires `--x <x>`")?;
        let py = y.ok_or("--raw-window requires `--y <y>`")?;
        Ok(SemanticAnchorTarget::RawWindowPoint {
            window: win,
            x: px,
            y: py,
        })
    };

    let (subcommand, action) = match sub {
        "begin" => (
            "begin",
            StagedGestureAction::Begin {
                target: build_target()?,
                button,
            },
        ),
        "move" => (
            "move",
            StagedGestureAction::Move {
                target: build_target()?,
                steps,
            },
        ),
        "hover" => {
            let duration = ms.ok_or("usage: ctl gesture hover --ms <N>")?;
            ("hover", StagedGestureAction::Hover { ms: duration })
        }
        "modifier" => (
            "modifier",
            StagedGestureAction::Modifier {
                alt,
                ctrl,
                shift,
                meta,
            },
        ),
        "key" => {
            let k = key.ok_or("usage: ctl gesture key --key <k> [--pressed <bool>]")?;
            ("key", StagedGestureAction::Key { key: k, pressed })
        }
        "wheel" => {
            let [wx, wy] = wheel.unwrap_or([dx.unwrap_or(0.0), dy.unwrap_or(0.0)]);
            ("wheel", StagedGestureAction::Wheel { dx: wx, dy: wy })
        }
        "commit" => ("commit", StagedGestureAction::Commit),
        "cancel" => ("cancel", StagedGestureAction::Cancel),
        "status" => ("status", StagedGestureAction::Status),
        _ => {
            return Err(
                "usage: ctl gesture <begin|move|hover|modifier|key|wheel|commit|cancel|status> [flags...]"
                    .to_owned(),
            );
        }
    };

    Ok(ParsedGestureCli {
        subcommand,
        action,
        allow_raw_coords,
        dump_dir,
        desktop,
    })
}

fn dump_gesture_evidence(
    endpoint: &ResolvedEndpoint,
    opts: &CtlConnectionOptions,
    dump_dir: &Path,
    subcommand: &str,
    desktop: bool,
    step_json: &Value,
) -> Result<(), String> {
    std::fs::create_dir_all(dump_dir)
        .map_err(|e| format!("failed to create dump dir `{}`: {e}", dump_dir.display()))?;
    let next_index = next_dump_step_index(dump_dir);
    let stem = format!("step-{next_index:03}-{subcommand}");
    let mut dump_json = step_json.clone();

    // 若目标窗口/离屏宿主支持帧回读截图，同步落盘同序号瞬态截图（不支持时静默跳过，不阻塞诊断 JSON）。
    let shot_path = build_screenshot_path(opts.window.as_deref(), desktop);
    if let Ok(shot_val) = http_call(endpoint, "GET", &shot_path, None) {
        if let Some(b64) = shot_val["base64"].as_str() {
            if let Ok(png_bytes) = decode_base64(b64) {
                let png_name = format!("{stem}.png");
                let png_path = dump_dir.join(&png_name);
                if std::fs::write(&png_path, png_bytes).is_ok() {
                    if let Some(obj) = dump_json.as_object_mut() {
                        obj.insert("pngFile".to_owned(), json!(png_name));
                    }
                }
            }
        }
        if let Some(obj) = dump_json.as_object_mut() {
            if let Some(scope) = shot_val.get("scope").and_then(Value::as_str) {
                obj.insert("screenshotScope".to_owned(), json!(scope));
            }
            if let Some(meta) = shot_val.get("desktopMetadata").filter(|v| !v.is_null()) {
                obj.insert("desktopMetadata".to_owned(), meta.clone());
            }
        }
    }

    let json_path = dump_dir.join(format!("{stem}.json"));
    let serialized = serde_json::to_string_pretty(&dump_json).unwrap_or_else(|_| "{}".to_owned());
    std::fs::write(&json_path, serialized).map_err(|e| {
        format!(
            "failed to write gesture dump `{}`: {e}",
            json_path.display()
        )
    })?;
    Ok(())
}

fn next_dump_step_index(dump_dir: &Path) -> usize {
    let Ok(entries) = std::fs::read_dir(dump_dir) else {
        return 1;
    };
    let mut max_idx = 0usize;
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(name_str) = name.to_str() else {
            continue;
        };
        if let Some(rest) = name_str.strip_prefix("step-") {
            if let Some((num_part, _)) = rest.split_once('-') {
                if let Ok(idx) = num_part.parse::<usize>() {
                    max_idx = max_idx.max(idx);
                }
            }
        }
    }
    max_idx + 1
}

fn parse_dnd_args(args: &[String]) -> Result<DndInjectSpec, String> {
    let sub = args.first().map(String::as_str).unwrap_or("");
    let flags = args.get(1..).unwrap_or_default();

    let mut files: Vec<String> = Vec::new();
    let mut text: Option<String> = None;
    let mut url: Option<String> = None;
    let mut integrity: Option<DndIntegrityLevelSpec> = None;
    let mut occluded: Option<bool> = None;
    let mut x: i32 = 0;
    let mut y: i32 = 0;
    let mut modifiers = DragModifiersSnapshot::default();
    let mut interrupt: Option<DndInterruptSpec> = None;
    let mut to_external_process = true;
    let mut target_process_id: Option<u32> = None;

    let mut i = 0;
    while i < flags.len() {
        match flags[i].as_str() {
            "--files" => {
                i += 1;
                let v = flags
                    .get(i)
                    .ok_or("--files requires comma-separated paths")?;
                for part in v.split(',') {
                    let trimmed = part.trim();
                    if !trimmed.is_empty() {
                        files.push(trimmed.to_owned());
                    }
                }
            }
            "--text" => {
                i += 1;
                text = Some(flags.get(i).ok_or("--text requires a value")?.clone());
            }
            "--url" => {
                i += 1;
                url = Some(flags.get(i).ok_or("--url requires a value")?.clone());
            }
            "--il" => {
                i += 1;
                let v = flags
                    .get(i)
                    .ok_or("--il requires `low|medium|high|system`")?;
                integrity = Some(DndIntegrityLevelSpec::parse(v)?);
            }
            "--occluded" => {
                let (val, consumed) = parse_optional_bool_flag(flags.get(i + 1));
                occluded = Some(val);
                if consumed {
                    i += 1;
                }
            }
            "--x" => {
                i += 1;
                let v = flags.get(i).ok_or("--x requires an integer")?;
                x = parse_i32_or_rounded(v, "--x")?;
            }
            "--y" => {
                i += 1;
                let v = flags.get(i).ok_or("--y requires an integer")?;
                y = parse_i32_or_rounded(v, "--y")?;
            }
            "--alt" => {
                let (val, consumed) = parse_optional_bool_flag(flags.get(i + 1));
                modifiers.alt = val;
                if consumed {
                    i += 1;
                }
            }
            "--ctrl" => {
                let (val, consumed) = parse_optional_bool_flag(flags.get(i + 1));
                modifiers.ctrl = val;
                if consumed {
                    i += 1;
                }
            }
            "--shift" => {
                let (val, consumed) = parse_optional_bool_flag(flags.get(i + 1));
                modifiers.shift = val;
                if consumed {
                    i += 1;
                }
            }
            "--meta" => {
                let (val, consumed) = parse_optional_bool_flag(flags.get(i + 1));
                modifiers.meta = val;
                if consumed {
                    i += 1;
                }
            }
            "--alt-tab" => interrupt = Some(DndInterruptSpec::AltTab),
            "--target-switched" => interrupt = Some(DndInterruptSpec::TargetSwitched),
            "--capture-lost" => interrupt = Some(DndInterruptSpec::CaptureLost),
            "--right-click" => interrupt = Some(DndInterruptSpec::RightClick),
            "--lock" => interrupt = Some(DndInterruptSpec::Lock),
            "--internal" => to_external_process = false,
            "--target-pid" => {
                i += 1;
                let v = flags.get(i).ok_or("--target-pid requires a pid")?;
                target_process_id = Some(
                    v.parse::<u32>()
                        .map_err(|_| format!("invalid --target-pid `{v}`"))?,
                );
            }
            other => return Err(format!("unknown dnd flag `{other}`")),
        }
        i += 1;
    }

    let payload = DndPayloadSpec { files, text, url };
    match sub {
        "inject-enter" => Ok(DndInjectSpec::InjectEnter {
            x,
            y,
            payload,
            integrity,
            occluded,
            modifiers,
        }),
        "inject-move" => Ok(DndInjectSpec::InjectMove {
            x,
            y,
            integrity,
            occluded,
            modifiers,
        }),
        "inject-drop" => Ok(DndInjectSpec::InjectDrop {
            x,
            y,
            payload,
            integrity,
            occluded,
            modifiers,
        }),
        "inject-leave" => Ok(DndInjectSpec::InjectLeave),
        "interrupt" => {
            let kind = interrupt.ok_or(
                "usage: ctl dnd interrupt <--alt-tab|--target-switched|--capture-lost|--right-click|--lock>",
            )?;
            Ok(DndInjectSpec::Interrupt {
                interrupt: kind,
                to_external_process,
                target_process_id,
            })
        }
        _ => Err(
            "usage: ctl dnd <inject-enter|inject-move|inject-drop|inject-leave|interrupt> [flags...]"
                .to_owned(),
        ),
    }
}

fn parse_clock_args(args: &[String]) -> Result<u64, String> {
    let sub = args.first().map(String::as_str).unwrap_or("");
    if sub != "advance" {
        return Err("usage: ctl clock advance --ms <N>".to_owned());
    }
    let flags = args.get(1..).unwrap_or_default();
    let mut ms: Option<u64> = None;
    let mut i = 0;
    while i < flags.len() {
        match flags[i].as_str() {
            "--ms" => {
                i += 1;
                let v = flags.get(i).ok_or("--ms requires an integer")?;
                ms = Some(
                    v.parse::<u64>()
                        .map_err(|_| format!("invalid --ms `{v}`"))?,
                );
            }
            other if ms.is_none() => {
                ms = Some(
                    other
                        .parse::<u64>()
                        .map_err(|_| format!("unknown clock flag `{other}`"))?,
                );
            }
            other => return Err(format!("unknown clock flag `{other}`")),
        }
        i += 1;
    }
    ms.ok_or_else(|| "usage: ctl clock advance --ms <N>".to_owned())
}

fn parse_f32_pair(raw: &str, flag: &str) -> Result<[f32; 2], String> {
    let (a, b) = raw
        .split_once(',')
        .ok_or_else(|| format!("invalid {flag} `{raw}` (expected `dx,dy`)"))?;
    let x = a
        .trim()
        .parse::<f32>()
        .map_err(|_| format!("invalid {flag} x `{a}`"))?;
    let y = b
        .trim()
        .parse::<f32>()
        .map_err(|_| format!("invalid {flag} y `{b}`"))?;
    Ok([x, y])
}

fn parse_i32_or_rounded(raw: &str, flag: &str) -> Result<i32, String> {
    if let Ok(v) = raw.parse::<i32>() {
        return Ok(v);
    }
    raw.parse::<f32>()
        .map(|f| f.round() as i32)
        .map_err(|_| format!("invalid {flag} `{raw}`"))
}

fn parse_bool_strict(raw: &str, flag: &str) -> Result<bool, String> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "true" | "1" | "yes" => Ok(true),
        "false" | "0" | "no" => Ok(false),
        _ => Err(format!(
            "invalid {flag} `{raw}` (expected `true` or `false`)"
        )),
    }
}

fn parse_optional_bool_flag(next: Option<&String>) -> (bool, bool) {
    let Some(raw) = next else {
        return (true, false);
    };
    match raw.trim().to_ascii_lowercase().as_str() {
        "true" | "1" => (true, true),
        "false" | "0" => (false, true),
        _ => (true, false),
    }
}

/// 运行 stdio ↔ 本地控制面 `/mcp` 桥接循环（供 MCP 客户端零配置接入，底层复用 `unbound-mcp`）。
pub fn run_stdio_mcp_bridge(endpoint: &ResolvedEndpoint) -> Result<(), String> {
    let stdin = std::io::stdin();
    let stdout = std::io::stdout();
    run_stdio_mcp_bridge_with_io(stdin.lock(), stdout.lock(), endpoint)
}

/// 使用自定义读写流运行 stdio ↔ 本地控制面 `/mcp` 桥接循环（底层委托给 `unbound_mcp::run_stdio_bridge`）。
pub fn run_stdio_mcp_bridge_with_io<R, W>(
    reader: R,
    writer: W,
    endpoint: &ResolvedEndpoint,
) -> Result<(), String>
where
    R: BufRead,
    W: Write,
{
    unbound_mcp::run_stdio_bridge(reader, writer, |req| {
        let is_notification = req.get("id").is_none()
            || req.get("method").and_then(Value::as_str) == Some("notifications/initialized");
        let resp = http_call(endpoint, "POST", "/mcp", Some(&req)).map_err(String::from)?;
        if is_notification {
            Ok(None)
        } else {
            Ok(Some(resp))
        }
    })
}

/// 解析后的目标网关连接信息。
#[derive(Clone, Debug)]
pub struct ResolvedEndpoint {
    /// 回环 TCP 地址（`127.0.0.1:<port>`；纯本地 IPC 模式下为空串）。
    pub addr: String,
    /// 本地无端口 IPC 端点（Unix `.sock` 路径或 Windows `\\.\pipe\...`）。
    pub ipc_endpoint: Option<String>,
    /// 可选 Bearer 令牌。
    pub token: Option<String>,
    pub manifest_path: Option<std::path::PathBuf>,
}

fn parse_global_options(
    args: &[String],
    default_app: Option<&str>,
) -> Result<(CtlConnectionOptions, Vec<String>), String> {
    let mut opts = CtlConnectionOptions {
        app_name: default_app.map(str::to_owned),
        ..Default::default()
    };
    let mut positional = Vec::new();
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--pid" => {
                i += 1;
                let v = args.get(i).ok_or("--pid requires a value")?;
                opts.pid = Some(
                    v.parse::<u32>()
                        .map_err(|_| format!("invalid --pid `{v}`"))?,
                );
            }
            "--window" => {
                i += 1;
                let v = args.get(i).ok_or("--window requires a value")?;
                opts.window = Some(v.clone());
            }
            "--addr" => {
                i += 1;
                let v = args.get(i).ok_or("--addr requires a value")?;
                opts.addr = Some(v.clone());
            }
            "--token" => {
                i += 1;
                let v = args.get(i).ok_or("--token requires a value")?;
                opts.token = Some(v.clone());
            }
            "--app" => {
                i += 1;
                let v = args.get(i).ok_or("--app requires a value")?;
                opts.app_name = Some(v.clone());
            }
            "--no-auth" => opts.no_auth = true,
            "--launch" => opts.launch = true,
            "--json" => opts.json = true,
            other => positional.push(other.to_owned()),
        }
        i += 1;
    }
    Ok((opts, positional))
}

fn resolve_endpoint(opts: &CtlConnectionOptions) -> Result<ResolvedEndpoint, String> {
    if let Some(ref addr) = opts.addr {
        return Ok(ResolvedEndpoint {
            addr: addr.clone(),
            ipc_endpoint: None,
            token: if opts.no_auth {
                None
            } else {
                opts.token.clone()
            },
            manifest_path: None,
        });
    }

    let instances_dir = resolve_instances_dir(opts.runtime_dir.as_deref());
    let found = select_manifest_with_path(&instances_dir, opts.app_name.as_deref(), opts.pid);
    let (manifest, manifest_path): (InstanceManifest, Option<std::path::PathBuf>) = match found {
        Ok((m, p)) => (m, Some(p)),
        Err(_err) if opts.launch => {
            let exe = std::env::current_exe()
                .map_err(|e| format!("cannot locate current executable for --launch: {e}"))?;
            let mut cmd = std::process::Command::new(exe);
            cmd.arg("--ctl");
            if opts.no_auth {
                cmd.arg("--ctl-no-auth");
            }
            cmd.stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .spawn()
                .map_err(|e| format!("failed to launch instance: {e}"))?;

            let deadline = Instant::now() + Duration::from_secs(10);
            loop {
                let list = list_active_manifests(&instances_dir, opts.app_name.as_deref());
                if let Some(m) = list.into_iter().next() {
                    let p = crate::control_plane::discovery::manifest_path(
                        &instances_dir,
                        &m.app_name,
                        m.pid,
                    );
                    break (m, Some(p));
                }
                if Instant::now() >= deadline {
                    return Err("timed out waiting for launched instance manifest".to_owned());
                }
                std::thread::sleep(Duration::from_millis(50));
            }
        }
        Err(err) => return Err(err),
    };

    Ok(ResolvedEndpoint {
        addr: manifest.addr,
        ipc_endpoint: manifest.ipc_endpoint,
        token: if opts.no_auth {
            None
        } else {
            opts.token.clone().or(manifest.token)
        },
        manifest_path,
    })
}

enum CtlStream {
    Tcp(TcpStream),
    Ipc(IpcStream),
}

impl CtlStream {
    fn set_read_timeout(&self, timeout: Option<Duration>) -> std::io::Result<()> {
        match self {
            Self::Tcp(s) => s.set_read_timeout(timeout),
            Self::Ipc(s) => s.set_read_timeout(timeout),
        }
    }
}

impl Read for CtlStream {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        match self {
            Self::Tcp(s) => s.read(buf),
            Self::Ipc(s) => s.read(buf),
        }
    }
}

impl Write for CtlStream {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        match self {
            Self::Tcp(s) => s.write(buf),
            Self::Ipc(s) => s.write(buf),
        }
    }

    fn flush(&mut self) -> std::io::Result<()> {
        match self {
            Self::Tcp(s) => s.flush(),
            Self::Ipc(s) => s.flush(),
        }
    }
}

fn http_call(
    endpoint: &ResolvedEndpoint,
    method: &str,
    path: &str,
    body: Option<&Value>,
) -> Result<Value, CtlCallError> {
    let (mut stream, host_header) = match endpoint
        .ipc_endpoint
        .as_deref()
        .filter(|s| !s.trim().is_empty())
    {
        Some(ipc) => {
            let s = connect_ipc(ipc, Duration::from_secs(5)).map_err(|e| CtlCallError {
                is_connection_refused: matches!(
                    e.kind(),
                    std::io::ErrorKind::ConnectionRefused | std::io::ErrorKind::NotFound
                ),
                message: format!("failed to connect to ipc {ipc}: {e}"),
            })?;
            (CtlStream::Ipc(s), "localhost".to_owned())
        }
        None => {
            let s = TcpStream::connect(&endpoint.addr).map_err(|e| CtlCallError {
                is_connection_refused: e.kind() == std::io::ErrorKind::ConnectionRefused,
                message: format!("failed to connect to {}: {e}", endpoint.addr),
            })?;
            (CtlStream::Tcp(s), endpoint.addr.clone())
        }
    };
    stream
        .set_read_timeout(Some(Duration::from_secs(15)))
        .map_err(|e| e.to_string())?;

    let body_bytes = body
        .map(serde_json::to_vec)
        .transpose()
        .map_err(|e| e.to_string())?
        .unwrap_or_default();

    let mut req =
        format!("{method} {path} HTTP/1.1\r\nHost: {host_header}\r\nConnection: close\r\n");
    if let Some(ref tok) = endpoint.token {
        req.push_str(&format!("Authorization: Bearer {tok}\r\n"));
    }
    if !body_bytes.is_empty() || method == "POST" {
        req.push_str("Content-Type: application/json\r\n");
        req.push_str(&format!("Content-Length: {}\r\n", body_bytes.len()));
    }
    req.push_str("\r\n");
    stream
        .write_all(req.as_bytes())
        .map_err(|e| format!("http write failed: {e}"))?;
    if !body_bytes.is_empty() {
        stream
            .write_all(&body_bytes)
            .map_err(|e| format!("http body write failed: {e}"))?;
    }
    stream.flush().map_err(|e| e.to_string())?;

    let (head, resp_body_bytes) = read_http_response(&mut stream)?;
    let resp_body = String::from_utf8_lossy(&resp_body_bytes);
    let status = head
        .lines()
        .next()
        .and_then(|l| l.split_whitespace().nth(1))
        .and_then(|s| s.parse::<u16>().ok())
        .ok_or_else(|| "missing HTTP status code".to_owned())?;

    let parsed: Value =
        serde_json::from_str(&resp_body).unwrap_or_else(|_| json!({ "raw": resp_body }));
    if status >= 400 {
        let msg = parsed["error"]
            .as_str()
            .map(str::to_owned)
            .unwrap_or_else(|| resp_body.into_owned());
        return Err(CtlCallError::from(format!("HTTP {status}: {msg}")));
    }
    Ok(parsed)
}

/// 读取完整 HTTP 响应：先读取至 `\r\n\r\n` 响应头结束，若存在 `Content-Length`
/// 则按精确字节数读取响应体，避免多余 EOF 往返与大响应截断；缺失时回退 `read_to_end`。
fn read_http_response<R: Read>(stream: &mut R) -> Result<(String, Vec<u8>), String> {
    let mut buf = Vec::new();
    let mut chunk = [0u8; 4096];
    let header_end = loop {
        if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            break pos;
        }
        match stream.read(&mut chunk) {
            Ok(0) => return Err("malformed HTTP response".to_owned()),
            Ok(n) => buf.extend_from_slice(&chunk[..n]),
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(format!("http read failed: {e}")),
        }
    };

    let head = String::from_utf8_lossy(&buf[..header_end]).into_owned();
    let mut body = buf[header_end + 4..].to_vec();

    let content_length = head.lines().skip(1).find_map(|line| {
        let (name, value) = line.split_once(':')?;
        if name.trim().eq_ignore_ascii_case("content-length") {
            value.trim().parse::<usize>().ok()
        } else {
            None
        }
    });

    match content_length {
        Some(expected_len) => match body.len().cmp(&expected_len) {
            std::cmp::Ordering::Less => {
                let already_read = body.len();
                body.resize(expected_len, 0);
                stream
                    .read_exact(&mut body[already_read..])
                    .map_err(|e| format!("http read failed: {e}"))?;
            }
            std::cmp::Ordering::Greater => {
                body.truncate(expected_len);
            }
            std::cmp::Ordering::Equal => {}
        },
        None => {
            stream
                .read_to_end(&mut body)
                .map_err(|e| format!("http read failed: {e}"))?;
        }
    }

    Ok((head, body))
}

fn with_window_query(base: &str, window: Option<&str>) -> String {
    match window {
        Some(w) if !w.trim().is_empty() => format!("{base}?window={w}"),
        _ => base.to_owned(),
    }
}

fn build_perf_memory_path(window: Option<&str>, buckets: Option<usize>) -> String {
    let mut params = Vec::new();
    if let Some(w) = window {
        let trimmed = w.trim();
        if !trimmed.is_empty() {
            params.push(format!("window={trimmed}"));
        }
    }
    if let Some(n) = buckets {
        params.push(format!("buckets={n}"));
    }
    if params.is_empty() {
        "/perf/memory".to_owned()
    } else {
        format!("/perf/memory?{}", params.join("&"))
    }
}

fn build_perf_vram_path(
    window: Option<&str>,
    category: Option<&str>,
    resource_id: Option<u64>,
    include_sub_items: bool,
    offset: usize,
    limit: Option<usize>,
) -> String {
    let mut params = Vec::new();
    if let Some(w) = window {
        let trimmed = w.trim();
        if !trimmed.is_empty() {
            params.push(format!("window={trimmed}"));
        }
    }
    if let Some(cat) = category {
        let trimmed = cat.trim();
        if !trimmed.is_empty() {
            params.push(format!("category={trimmed}"));
        }
    }
    if let Some(id) = resource_id {
        params.push(format!("resourceId={id}"));
    }
    if include_sub_items {
        params.push("includeSubItems=true".to_owned());
    }
    if offset > 0 {
        params.push(format!("offset={offset}"));
    }
    if let Some(lim) = limit {
        params.push(format!("limit={lim}"));
    }
    if params.is_empty() {
        "/perf/vram/resources".to_owned()
    } else {
        format!("/perf/vram/resources?{}", params.join("&"))
    }
}

fn execute_perf_subcommand(
    endpoint: &ResolvedEndpoint,
    opts: &CtlConnectionOptions,
    tail: &[String],
) -> Result<(), CtlCallError> {
    let sub = tail.first().map(String::as_str).unwrap_or("");
    let flags = tail.get(1..).unwrap_or_default();
    match sub {
        "snapshot" => {
            let path = with_window_query("/perf/snapshot", opts.window.as_deref());
            let val = http_call(endpoint, "GET", &path, None)?;
            if opts.json {
                println!("{}", serde_json::to_string_pretty(&val).unwrap_or_default());
            } else {
                let snap: PerfSnapshotResponse = serde_json::from_value(val)
                    .map_err(|e| format!("invalid perf snapshot response: {e}"))?;
                let gpu_str = snap
                    .gpu_total_ms
                    .map_or_else(|| "n/a".to_owned(), |ms| format!("{ms:.2}"));
                let ram_str = snap
                    .ram_working_set_bytes
                    .map_or_else(|| "n/a".to_owned(), |b| b.to_string());
                println!(
                    "mode={:?} recording={} fps={:.1} p1_low={:.1} avg_ms={:.2} p95_ms={:.2} gpu_ms={} budget_ms={:.2} dropped={} visible={} draws={} indirect={} ram_bytes={} vram_bytes={}",
                    snap.telemetry_mode,
                    snap.is_recording,
                    snap.fps,
                    snap.fps_1_percent_low,
                    snap.avg_work_ms,
                    snap.p95_work_ms,
                    gpu_str,
                    snap.budget_ms,
                    snap.dropped_frames,
                    snap.visible_primitives,
                    snap.recorded_draw_calls,
                    snap.indirect_draw_runs,
                    ram_str,
                    snap.vram_tracked_bytes,
                );
            }
        }
        "memory" => {
            let mut buckets: Option<usize> = None;
            let mut idx = 0;
            while idx < flags.len() {
                match flags[idx].as_str() {
                    "--buckets" => {
                        let raw = flags
                            .get(idx + 1)
                            .ok_or_else(|| "missing value after `--buckets`".to_owned())?;
                        let parsed = raw
                            .parse::<usize>()
                            .map_err(|_| format!("invalid `--buckets` value `{raw}`"))?;
                        buckets = Some(parsed);
                        idx += 2;
                    }
                    other => {
                        return Err(CtlCallError::from(format!(
                            "unknown perf memory flag `{other}` (usage: ctl perf memory [--buckets <N>])"
                        )));
                    }
                }
            }
            let path = build_perf_memory_path(opts.window.as_deref(), buckets);
            let val = http_call(endpoint, "GET", &path, None)?;
            if opts.json {
                println!("{}", serde_json::to_string_pretty(&val).unwrap_or_default());
            } else {
                let mem: PerfMemoryResponse = serde_json::from_value(val)
                    .map_err(|e| format!("invalid perf memory response: {e}"))?;
                let ram_str = mem
                    .ram
                    .working_set_bytes
                    .map_or_else(|| "n/a".to_owned(), |b| b.to_string());
                let tlsf_str = mem.tlsf.as_ref().map_or_else(
                    || "none".to_owned(),
                    |t| {
                        format!(
                            "gen={} used={}/{} frag={:.3} buckets={}",
                            t.generation,
                            t.used_bytes,
                            t.capacity_bytes,
                            t.fragmentation_ratio,
                            t.buckets.len()
                        )
                    },
                );
                println!(
                    "ram_working_set={} ram_framework={} vram_tracked={} tlsf=({})",
                    ram_str,
                    mem.ram.framework_tracked_total_bytes(),
                    mem.vram.tracked_total_bytes(),
                    tlsf_str,
                );
            }
        }
        "record-start" => {
            let mut label: Option<String> = None;
            let mut idx = 0;
            while idx < flags.len() {
                match flags[idx].as_str() {
                    "--label" => {
                        let raw = flags
                            .get(idx + 1)
                            .ok_or_else(|| "missing value after `--label`".to_owned())?;
                        label = Some(raw.clone());
                        idx += 2;
                    }
                    other => {
                        return Err(CtlCallError::from(format!(
                            "unknown perf record-start flag `{other}` (usage: ctl perf record-start [--label <text>])"
                        )));
                    }
                }
            }
            let mut body = json!({ "label": label });
            if let Some(ref w) = opts.window {
                body["window"] = json!(w);
            }
            let val = http_call(endpoint, "POST", "/perf/record/start", Some(&body))?;
            if opts.json {
                println!("{}", serde_json::to_string_pretty(&val).unwrap_or_default());
            } else {
                let resp: PerfRecordStartResponse = serde_json::from_value(val)
                    .map_err(|e| format!("invalid perf record-start response: {e}"))?;
                println!(
                    "recording={} started_at_ms={:.1} label={}",
                    resp.recording,
                    resp.started_at_ms,
                    resp.label.as_deref().unwrap_or("-"),
                );
            }
        }
        "record-stop" => {
            let mut body = json!({});
            if let Some(ref w) = opts.window {
                body["window"] = json!(w);
            }
            let val = http_call(endpoint, "POST", "/perf/record/stop", Some(&body))?;
            if opts.json {
                println!("{}", serde_json::to_string_pretty(&val).unwrap_or_default());
            } else {
                let resp: PerfRecordStopResponse = serde_json::from_value(val)
                    .map_err(|e| format!("invalid perf record-stop response: {e}"))?;
                match resp.summary {
                    Some(s) => println!(
                        "label={} frames={} active={} dropped={} duration_ms={:.1} avg_fps={:.1} p1_low={:.1} avg_work_ms={:.2} p95_work_ms={:.2}",
                        s.label.as_deref().unwrap_or("-"),
                        s.frame_count,
                        s.active_frame_count,
                        s.dropped_frame_count,
                        s.duration_ms,
                        s.avg_fps,
                        s.fps_1_percent_low,
                        s.avg_work_ms,
                        s.p95_work_ms,
                    ),
                    None => println!("not_recording"),
                }
            }
        }
        "diff" => {
            let req = parse_perf_diff_args(flags).map_err(CtlCallError::from)?;
            let mut body = serde_json::to_value(&req)
                .map_err(|e| format!("serialize perf diff request: {e}"))?;
            if let Some(ref w) = opts.window {
                body["window"] = json!(w);
            }
            let val = http_call(endpoint, "POST", "/perf/diff", Some(&body))?;
            if opts.json {
                println!("{}", serde_json::to_string_pretty(&val).unwrap_or_default());
            } else {
                let resp: PerfDiffResponse = serde_json::from_value(val)
                    .map_err(|e| format!("invalid perf diff response: {e}"))?;
                if let Some(ref saved) = resp.saved_baseline {
                    println!("saved_baseline={saved}");
                }
                if let Some(ref report) = resp.report {
                    println!(
                        "baseline={} fps_delta={:+.2} avg_ms_delta={:+.2} p95_ms_delta={:+.2} vram_delta={:+.0}",
                        report.baseline_name,
                        report.fps.delta,
                        report.frame_ms_avg.delta,
                        report.frame_ms_p95.delta,
                        report.vram_tracked_bytes.delta,
                    );
                } else if resp.saved_baseline.is_none() {
                    println!("baseline_not_found");
                }
            }
        }
        "vram" => {
            let mut category: Option<String> = None;
            let mut resource_id: Option<u64> = None;
            let mut include_sub_items = false;
            let mut offset = 0usize;
            let mut limit: Option<usize> = None;
            let mut idx = 0;
            while idx < flags.len() {
                match flags[idx].as_str() {
                    "--category" => {
                        let raw = flags
                            .get(idx + 1)
                            .ok_or_else(|| "missing value after `--category`".to_owned())?;
                        category = Some(raw.clone());
                        idx += 2;
                    }
                    "--resource-id" => {
                        let raw = flags
                            .get(idx + 1)
                            .ok_or_else(|| "missing value after `--resource-id`".to_owned())?;
                        let parsed = if let Some(hex) =
                            raw.strip_prefix("0x").or_else(|| raw.strip_prefix("0X"))
                        {
                            u64::from_str_radix(hex, 16)
                        } else {
                            raw.parse::<u64>()
                        }
                        .map_err(|_| format!("invalid `--resource-id` value `{raw}`"))?;
                        resource_id = Some(parsed);
                        idx += 2;
                    }
                    "--include-sub-items" => {
                        include_sub_items = true;
                        idx += 1;
                    }
                    "--offset" => {
                        let raw = flags
                            .get(idx + 1)
                            .ok_or_else(|| "missing value after `--offset`".to_owned())?;
                        offset = raw
                            .parse::<usize>()
                            .map_err(|_| format!("invalid `--offset` value `{raw}`"))?;
                        idx += 2;
                    }
                    "--limit" => {
                        let raw = flags
                            .get(idx + 1)
                            .ok_or_else(|| "missing value after `--limit`".to_owned())?;
                        limit = Some(
                            raw.parse::<usize>()
                                .map_err(|_| format!("invalid `--limit` value `{raw}`"))?,
                        );
                        idx += 2;
                    }
                    other => {
                        return Err(CtlCallError::from(format!(
                            "unknown perf vram flag `{other}` (usage: ctl perf vram [--category <name>] [--resource-id <id>] [--include-sub-items] [--offset <N>] [--limit <N>])"
                        )));
                    }
                }
            }
            let path = build_perf_vram_path(
                opts.window.as_deref(),
                category.as_deref(),
                resource_id,
                include_sub_items,
                offset,
                limit,
            );
            let val = http_call(endpoint, "GET", &path, None)?;
            if opts.json {
                println!("{}", serde_json::to_string_pretty(&val).unwrap_or_default());
            } else {
                let resp: PerfVramResourcesResponse = serde_json::from_value(val)
                    .map_err(|e| format!("invalid perf vram response: {e}"))?;
                println!(
                    "tracked_total_bytes={} pipeline_internal_bytes={} total_resources={} returned={} offset={} limit={}",
                    resp.tracked_total_bytes,
                    resp.pipeline_internal_bytes,
                    resp.total_resources,
                    resp.resources.len(),
                    resp.offset,
                    resp.limit,
                );
            }
        }
        _ => {
            return Err(CtlCallError::from(
                "usage: ctl perf <snapshot|memory|vram|record-start|record-stop|diff> [flags...]"
                    .to_owned(),
            ));
        }
    }
    Ok(())
}

fn parse_perf_diff_args(args: &[String]) -> Result<PerfDiffRequest, String> {
    let mut baseline_name = String::new();
    let mut save_current_as: Option<String> = None;
    let mut action_kind: Option<String> = None;
    let mut idx = 0;
    while idx < args.len() {
        match args[idx].as_str() {
            "--baseline" => {
                let raw = args
                    .get(idx + 1)
                    .ok_or_else(|| "missing value after `--baseline`".to_owned())?;
                baseline_name = raw.clone();
                idx += 2;
            }
            "--save" => {
                let raw = args
                    .get(idx + 1)
                    .ok_or_else(|| "missing value after `--save`".to_owned())?;
                save_current_as = Some(raw.clone());
                idx += 2;
            }
            "--action" => {
                let raw = args
                    .get(idx + 1)
                    .ok_or_else(|| "missing value after `--action`".to_owned())?;
                action_kind = Some(raw.clone());
                idx += 2;
            }
            other => {
                return Err(format!(
                    "unknown perf diff flag `{other}` (usage: ctl perf diff [--baseline <name>] [--save <name>] [--action <save|compare>])"
                ));
            }
        }
    }
    let action = match action_kind.as_deref() {
        Some("save" | "save-baseline" | "saveBaseline") => {
            let name = save_current_as
                .take()
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| baseline_name.clone());
            if name.trim().is_empty() {
                return Err(
                    "`--action save` requires `--save <name>` or `--baseline <name>`".to_owned(),
                );
            }
            Some(PerfDiffAction::SaveBaseline { name })
        }
        Some("compare" | "compare-baseline" | "compareBaseline") => {
            if baseline_name.trim().is_empty() {
                return Err("`--action compare` requires `--baseline <name>`".to_owned());
            }
            Some(PerfDiffAction::CompareBaseline {
                name: baseline_name.clone(),
            })
        }
        Some(other) => {
            return Err(format!(
                "invalid `--action` value `{other}` (expected `save` or `compare`)"
            ));
        }
        None => None,
    };
    if action.is_none() && baseline_name.trim().is_empty() && save_current_as.is_none() {
        return Err(
            "usage: ctl perf diff [--baseline <name>] [--save <name>] [--action <save|compare>]"
                .to_owned(),
        );
    }
    Ok(PerfDiffRequest {
        baseline_name,
        save_current_as,
        action,
    })
}

fn execute_devtools_subcommand(
    endpoint: &ResolvedEndpoint,
    opts: &CtlConnectionOptions,
    tail: &[String],
) -> Result<(), CtlCallError> {
    let sub = tail.first().map(String::as_str).unwrap_or("");
    if sub != "navigate" {
        return Err(CtlCallError::from(
            "usage: ctl devtools navigate [--open|--close] [--panel <elements|console|performance|frame|vram>] [--perf-view <timeline|memory-vram>] [--highlight-node <id>] [--highlight-primitive <idx>] [--capture-id <id>] [--event-id <id>] [--pixel <x,y>]" 
                .to_owned(),
        ));
    }
    let flags = tail.get(1..).unwrap_or_default();
    let req = parse_devtools_navigate_args(flags).map_err(CtlCallError::from)?;
    let mut body = serde_json::to_value(&req)
        .map_err(|e| format!("serialize devtools navigate request: {e}"))?;
    if let Some(ref w) = opts.window {
        body["window"] = json!(w);
    }
    let val = http_call(endpoint, "POST", "/devtools/navigate", Some(&body))?;
    if opts.json {
        println!("{}", serde_json::to_string_pretty(&val).unwrap_or_default());
    } else {
        let resp: DevToolsNavigateResponse = serde_json::from_value(val)
            .map_err(|e| format!("invalid devtools navigate response: {e}"))?;
        println!(
            "open={} panel={:?} perf_view={:?}",
            resp.open, resp.panel, resp.perf_view,
        );
    }
    Ok(())
}

/// 解析后的 `ctl console` 子命令参数。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ConsoleCtlArgs {
    /// 是否执行清空操作（`--clear`）。
    pub clear: bool,
    /// 可选起始序列号（`--since`）。
    pub since: Option<String>,
    /// 可选最大返回条数（`--limit`）。
    pub limit: Option<String>,
    /// 可选最低日志级别（`--level`）。
    pub level: Option<String>,
    /// 可选来源通道过滤（`--source`）。
    pub source: Option<String>,
    /// 可选子串检索关键字（`--search`）。
    pub search: Option<String>,
}

/// 解析 `ctl console` 子命令参数列表。
pub fn parse_console_args(args: &[String]) -> Result<ConsoleCtlArgs, String> {
    let mut parsed = ConsoleCtlArgs::default();
    let mut idx = 0usize;
    while idx < args.len() {
        match args[idx].as_str() {
            "--clear" => {
                parsed.clear = true;
                idx += 1;
            }
            "--since" => {
                let raw = args
                    .get(idx + 1)
                    .ok_or_else(|| "missing value after `--since`".to_owned())?;
                parsed.since = Some(raw.clone());
                idx += 2;
            }
            "--limit" => {
                let raw = args
                    .get(idx + 1)
                    .ok_or_else(|| "missing value after `--limit`".to_owned())?;
                parsed.limit = Some(raw.clone());
                idx += 2;
            }
            "--level" => {
                let raw = args
                    .get(idx + 1)
                    .ok_or_else(|| "missing value after `--level`".to_owned())?;
                parsed.level = Some(raw.clone());
                idx += 2;
            }
            "--source" => {
                let raw = args
                    .get(idx + 1)
                    .ok_or_else(|| "missing value after `--source`".to_owned())?;
                parsed.source = Some(raw.clone());
                idx += 2;
            }
            "--search" => {
                let raw = args
                    .get(idx + 1)
                    .ok_or_else(|| "missing value after `--search`".to_owned())?;
                parsed.search = Some(raw.clone());
                idx += 2;
            }
            other => {
                return Err(format!("unknown `ctl console` flag `{other}`"));
            }
        }
    }
    Ok(parsed)
}

fn execute_console_subcommand(
    endpoint: &ResolvedEndpoint,
    opts: &CtlConnectionOptions,
    args: &[String],
) -> Result<(), CtlCallError> {
    let ConsoleCtlArgs {
        clear,
        since,
        limit,
        level,
        source,
        search,
    } = parse_console_args(args).map_err(CtlCallError::from)?;

    if clear {
        let val = http_call(endpoint, "POST", "/console/clear", Some(&json!({})))?;
        if opts.json {
            println!("{}", serde_json::to_string_pretty(&val).unwrap_or_default());
        } else {
            println!("cleared=true");
        }
        return Ok(());
    }

    let mut params: Vec<String> = Vec::new();
    if let Some(v) = since {
        params.push(format!("since_seq={}", percent_encode_query(&v)));
    }
    if let Some(v) = limit {
        params.push(format!("limit={}", percent_encode_query(&v)));
    }
    if let Some(v) = level {
        params.push(format!("level={}", percent_encode_query(&v)));
    }
    if let Some(v) = source {
        params.push(format!("source={}", percent_encode_query(&v)));
    }
    if let Some(v) = search {
        params.push(format!("search={}", percent_encode_query(&v)));
    }
    let path = if params.is_empty() {
        "/console".to_owned()
    } else {
        format!("/console?{}", params.join("&"))
    };
    let val = http_call(endpoint, "GET", &path, None)?;
    if opts.json {
        println!("{}", serde_json::to_string_pretty(&val).unwrap_or_default());
    } else {
        let resp: ConsoleQueryResponse =
            serde_json::from_value(val).map_err(|e| format!("invalid console response: {e}"))?;
        for entry in &resp.entries {
            println!(
                "#{} [{}][{}] {}",
                entry.seq, entry.level, entry.source, entry.text
            );
        }
        if resp.entries.is_empty() {
            println!(
                "entries=0 dropped={} capture_active={}",
                resp.stats.dropped_entries, resp.stats.capture_active
            );
        }
    }
    Ok(())
}

fn percent_encode_query(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for b in raw.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// 解析 `ctl devtools` 面板导航子命令参数列表。
pub fn parse_devtools_navigate_args(args: &[String]) -> Result<DevToolsNavigateRequest, String> {
    let mut req = DevToolsNavigateRequest::default();
    let mut idx = 0;
    while idx < args.len() {
        match args[idx].as_str() {
            "--open" => {
                req.open = Some(true);
                idx += 1;
            }
            "--close" => {
                req.open = Some(false);
                idx += 1;
            }
            "--panel" => {
                let raw = args
                    .get(idx + 1)
                    .ok_or_else(|| "missing value after `--panel`".to_owned())?;
                req.panel = Some(match raw.to_ascii_lowercase().as_str() {
                    "elements" => DevToolsPanelTarget::Elements,
                    "console" => DevToolsPanelTarget::Console,
                    "performance" | "perf" => DevToolsPanelTarget::Performance,
                    "frame" => DevToolsPanelTarget::Frame,
                    "vram" => DevToolsPanelTarget::Vram,
                    _ => {
                        return Err(format!(
                            "invalid `--panel` value `{raw}` (expected `elements`, `console`, `performance`, `frame`, or `vram`)"
                        ));
                    }
                });
                idx += 2;
            }
            "--perf-view" => {
                let raw = args
                    .get(idx + 1)
                    .ok_or_else(|| "missing value after `--perf-view`".to_owned())?;
                req.perf_view = Some(match raw.to_ascii_lowercase().as_str() {
                    "timeline" => PerformanceSubViewTarget::Timeline,
                    "memory-vram" | "memory_vram" | "memoryvram" => {
                        PerformanceSubViewTarget::MemoryVram
                    }
                    _ => {
                        return Err(format!(
                            "invalid `--perf-view` value `{raw}` (expected `timeline` or `memory-vram`)"
                        ));
                    }
                });
                idx += 2;
            }
            "--highlight-node" => {
                let raw = args
                    .get(idx + 1)
                    .ok_or_else(|| "missing value after `--highlight-node`".to_owned())?;
                let key = raw
                    .parse::<u64>()
                    .map_err(|_| format!("invalid `--highlight-node` value `{raw}`"))?;
                req.highlight_node_key = Some(key);
                idx += 2;
            }
            "--highlight-primitive" => {
                let raw = args
                    .get(idx + 1)
                    .ok_or_else(|| "missing value after `--highlight-primitive`".to_owned())?;
                let prim = raw
                    .parse::<u32>()
                    .map_err(|_| format!("invalid `--highlight-primitive` value `{raw}`"))?;
                req.highlight_primitive = Some(prim);
                idx += 2;
            }
            "--capture-id" => {
                let raw = args
                    .get(idx + 1)
                    .ok_or_else(|| "missing value after `--capture-id`".to_owned())?;
                let cid = raw
                    .parse::<u64>()
                    .map_err(|_| format!("invalid `--capture-id` value `{raw}`"))?;
                req.capture_id = Some(cid);
                idx += 2;
            }
            "--event-id" => {
                let raw = args
                    .get(idx + 1)
                    .ok_or_else(|| "missing value after `--event-id`".to_owned())?;
                let eid = raw
                    .parse::<u32>()
                    .map_err(|_| format!("invalid `--event-id` value `{raw}`"))?;
                req.event_id = Some(eid);
                idx += 2;
            }
            "--pixel" => {
                let raw = args
                    .get(idx + 1)
                    .ok_or_else(|| "missing value after `--pixel`".to_owned())?;
                let (xs, ys) = raw
                    .split_once(',')
                    .ok_or_else(|| format!("invalid `--pixel` value `{raw}` (expected `x,y`)"))?;
                let x = xs
                    .trim()
                    .parse::<u32>()
                    .map_err(|_| format!("invalid `--pixel` x coordinate `{raw}`"))?;
                let y = ys
                    .trim()
                    .parse::<u32>()
                    .map_err(|_| format!("invalid `--pixel` y coordinate `{raw}`"))?;
                req.pixel = Some([x, y]);
                idx += 2;
            }
            other => {
                return Err(format!("unknown devtools navigate flag `{other}`"));
            }
        }
    }
    Ok(req)
}

fn build_screenshot_path(window: Option<&str>, desktop: bool) -> String {
    let mut params = Vec::new();
    if let Some(w) = window {
        let trimmed = w.trim();
        if !trimmed.is_empty() {
            params.push(format!("window={trimmed}"));
        }
    }
    if desktop {
        params.push("desktop=true".to_owned());
    }
    if params.is_empty() {
        "/screenshot".to_owned()
    } else {
        format!("/screenshot?{}", params.join("&"))
    }
}

fn run_action(
    endpoint: &ResolvedEndpoint,
    opts: &CtlConnectionOptions,
    action: Value,
) -> Result<(), String> {
    let mut body = json!({ "action": action, "settle": true, "includeTree": false });
    if let Some(ref w) = opts.window {
        body["window"] = json!(w);
    }
    let val = http_call(endpoint, "POST", "/act", Some(&body))?;
    if opts.json {
        println!("{}", serde_json::to_string_pretty(&val).unwrap_or_default());
    } else {
        println!(
            "ok settled_frames={}",
            val["settledFrames"].as_u64().unwrap_or(0)
        );
    }
    Ok(())
}

fn parse_node_id(raw: Option<&String>) -> Result<u64, String> {
    let s = raw.ok_or_else(|| "missing node id".to_owned())?;
    s.parse::<u64>()
        .map_err(|_| format!("invalid node id `{s}`"))
}

fn parse_find_query(args: &[String]) -> Result<Value, String> {
    let mut role = None;
    let mut name = None;
    let mut name_contains = None;
    let mut value = None;
    let mut focused_only = false;
    let mut within = None;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--role" => {
                i += 1;
                role = Some(args.get(i).ok_or("--role requires a value")?.clone());
            }
            "--name" => {
                i += 1;
                name = Some(args.get(i).ok_or("--name requires a value")?.clone());
            }
            "--name-contains" => {
                i += 1;
                name_contains = Some(
                    args.get(i)
                        .ok_or("--name-contains requires a value")?
                        .clone(),
                );
            }
            "--value" => {
                i += 1;
                value = Some(args.get(i).ok_or("--value requires a value")?.clone());
            }
            "--focused" => focused_only = true,
            "--within" => {
                i += 1;
                let v = args.get(i).ok_or("--within requires a node id")?;
                within = Some(
                    v.parse::<u64>()
                        .map_err(|_| format!("invalid --within `{v}`"))?,
                );
            }
            other => return Err(format!("unknown find flag `{other}`")),
        }
        i += 1;
    }
    Ok(json!({
        "role": role,
        "name": name,
        "nameContains": name_contains,
        "value": value,
        "focusedOnly": focused_only,
        "within": within,
    }))
}

fn parse_act_args(args: &[String]) -> Result<Value, String> {
    let node = parse_node_id(args.first())?;
    let kind = args
        .get(1)
        .map(String::as_str)
        .ok_or_else(|| "usage: ctl act <node> <action> [args...]".to_owned())?;
    match kind {
        "click" => Ok(json!({ "kind": "click", "node": node })),
        "focus" => Ok(json!({ "kind": "focus", "node": node })),
        "toggle" => Ok(json!({ "kind": "toggle", "node": node })),
        "scroll-into-view" => Ok(json!({ "kind": "scrollIntoView", "node": node })),
        "set-text" => {
            let text = args.get(2..).unwrap_or_default().join(" ");
            Ok(json!({ "kind": "setText", "node": node, "text": text }))
        }
        "select-option" => {
            let option = args
                .get(2)
                .ok_or_else(|| "usage: ctl act <node> select-option <option>".to_owned())?;
            Ok(json!({ "kind": "selectOption", "node": node, "option": option }))
        }
        "set-value" => {
            let v: f32 = args
                .get(2)
                .and_then(|s| s.parse().ok())
                .ok_or_else(|| "usage: ctl act <node> set-value <number>".to_owned())?;
            Ok(json!({ "kind": "setValue", "node": node, "value": v }))
        }
        "expand" => {
            let expanded = args
                .get(2)
                .map(|s| s != "false" && s != "0")
                .unwrap_or(true);
            Ok(json!({ "kind": "expand", "node": node, "expanded": expanded }))
        }
        "scroll" => {
            let dx: f32 = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(0.0);
            let dy: f32 = args
                .get(3)
                .and_then(|s| s.parse().ok())
                .ok_or_else(|| "usage: ctl act <node> scroll <dx> <dy>".to_owned())?;
            Ok(json!({ "kind": "scroll", "node": node, "dx": dx, "dy": dy }))
        }
        other => Err(format!("unknown action `{other}`")),
    }
}

fn parse_wait_args(args: &[String]) -> Result<(Value, u64), String> {
    let mut timeout_ms = 5000u64;
    let mut filtered = Vec::new();
    let mut i = 0;
    while i < args.len() {
        if args[i] == "--timeout-ms" {
            i += 1;
            let v = args.get(i).ok_or("--timeout-ms requires a value")?;
            timeout_ms = v
                .parse::<u64>()
                .map_err(|_| format!("invalid --timeout-ms `{v}`"))?;
        } else {
            filtered.push(args[i].clone());
        }
        i += 1;
    }

    let kind = filtered.first().map(String::as_str).unwrap_or("settled");
    let cond = match kind {
        "settled" => json!({ "kind": "settled" }),
        "node-exists" => {
            let name = filtered.get(1).cloned();
            json!({ "kind": "nodeExists", "query": { "name": name } })
        }
        "node-absent" => {
            let name = filtered.get(1).cloned();
            json!({ "kind": "nodeAbsent", "query": { "name": name } })
        }
        "node-value" => {
            let node = parse_node_id(filtered.get(1))?;
            let value = filtered
                .get(2)
                .ok_or_else(|| "usage: ctl wait node-value <node> <value>".to_owned())?;
            json!({ "kind": "nodeHasValue", "node": node, "value": value })
        }
        "node-focused" => {
            let node = parse_node_id(filtered.get(1))?;
            json!({ "kind": "nodeFocused", "node": node })
        }
        other => return Err(format!("unknown wait condition `{other}`")),
    };
    Ok((cond, timeout_ms))
}

fn parse_hover_args(args: &[String]) -> Result<HoverRequest, String> {
    let mut node_id: Option<u64> = None;
    let mut anchor = SemanticAnchor::Center;
    let mut offset_dp = [0.0f32, 0.0f32];
    let mut x: Option<f32> = None;
    let mut y: Option<f32> = None;
    let mut allow_raw_coords = false;
    let mut hold_ms = 0u64;
    let mut settle = true;

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--node" => {
                i += 1;
                let v = args.get(i).ok_or("--node requires a node id")?;
                node_id = Some(
                    v.parse::<u64>()
                        .map_err(|_| format!("invalid --node `{v}`"))?,
                );
            }
            "--anchor" => {
                i += 1;
                let v = args.get(i).ok_or("--anchor requires a value")?;
                anchor = SemanticAnchor::parse(v)?;
            }
            "--offset" => {
                i += 1;
                let v = args.get(i).ok_or("--offset requires `dx,dy`")?;
                offset_dp = parse_f32_pair(v, "--offset")?;
            }
            "--x" => {
                i += 1;
                let v = args.get(i).ok_or("--x requires a number")?;
                x = Some(v.parse::<f32>().map_err(|_| format!("invalid --x `{v}`"))?);
            }
            "--y" => {
                i += 1;
                let v = args.get(i).ok_or("--y requires a number")?;
                y = Some(v.parse::<f32>().map_err(|_| format!("invalid --y `{v}`"))?);
            }
            "--allow-raw-coords" => allow_raw_coords = true,
            "--hold-ms" => {
                i += 1;
                let v = args.get(i).ok_or("--hold-ms requires an integer")?;
                hold_ms = v
                    .parse::<u64>()
                    .map_err(|_| format!("invalid --hold-ms `{v}`"))?;
            }
            "--no-settle" => settle = false,
            other if node_id.is_none() && !other.starts_with('-') => {
                node_id = Some(
                    other
                        .parse::<u64>()
                        .map_err(|_| format!("invalid node id `{other}`"))?,
                );
            }
            other => return Err(format!("unknown hover flag `{other}`")),
        }
        i += 1;
    }

    let target = if let (Some(px), Some(py)) = (x, y) {
        Some(SemanticAnchorTarget::RawWindowPoint {
            x: px,
            y: py,
            window: 1,
        })
    } else if let Some(node) = node_id {
        Some(SemanticAnchorTarget::Node {
            node,
            anchor,
            offset_dp,
            window: None,
        })
    } else {
        return Err(
            "usage: ctl hover (--node <id> | --x <f32> --y <f32> --allow-raw-coords) [--anchor <a>] [--offset <dx,dy>] [--hold-ms <ms>] [--no-settle]".to_owned(),
        );
    };

    Ok(HoverRequest {
        node: node_id,
        target,
        allow_raw_coords,
        hold_ms,
        settle,
    })
}

fn parse_clipboard_args(args: &[String]) -> Result<ClipboardRequest, String> {
    let sub = args.first().map(String::as_str).unwrap_or("get");
    match sub {
        "get" | "read" => Ok(ClipboardRequest::Read),
        "set" | "write" => {
            if args.len() < 2 {
                return Err("usage: ctl clipboard <get|set <text>|clear>".to_owned());
            }
            Ok(ClipboardRequest::Write {
                text: args[1..].join(" "),
            })
        }
        "clear" => Ok(ClipboardRequest::Clear),
        other => Err(format!(
            "unknown clipboard subcommand `{other}` (expected `get`, `set`, or `clear`)"
        )),
    }
}

fn parse_resize_args(args: &[String]) -> Result<ResizeRequest, String> {
    let mut width: Option<u32> = None;
    let mut height: Option<u32> = None;
    let mut scale_factor: Option<f32> = None;
    let mut settle = true;

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--scale" | "--scale-factor" => {
                i += 1;
                let v = args.get(i).ok_or("--scale requires a number")?;
                scale_factor = Some(
                    v.parse::<f32>()
                        .map_err(|_| format!("invalid --scale `{v}`"))?,
                );
            }
            "--no-settle" => settle = false,
            other if other.starts_with('-') => {
                return Err(format!("unknown resize flag `{other}`"));
            }
            other if width.is_none() => {
                width = Some(
                    other
                        .parse::<u32>()
                        .map_err(|_| format!("invalid width `{other}`"))?,
                );
            }
            other if height.is_none() => {
                height = Some(
                    other
                        .parse::<u32>()
                        .map_err(|_| format!("invalid height `{other}`"))?,
                );
            }
            other => {
                return Err(format!("unexpected extra resize argument `{other}`"));
            }
        }
        i += 1;
    }

    let (Some(width), Some(height)) = (width, height) else {
        return Err("usage: ctl resize <width> <height> [--scale <f32>] [--no-settle]".to_owned());
    };

    Ok(ResizeRequest {
        width,
        height,
        scale_factor,
        settle,
    })
}

/// 解析顶层 `ctl key <key> [--modifiers ctrl,shift,alt,meta] [--no-settle]` 参数。
pub fn parse_key_args(args: &[String]) -> Result<KeyRequest, String> {
    let mut key: Option<String> = None;
    let mut modifiers = DragModifiersSnapshot::default();
    let mut settle = true;

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--modifiers" | "--mod" => {
                i += 1;
                let raw = args
                    .get(i)
                    .ok_or("--modifiers requires comma-separated names (e.g. ctrl,shift,alt)")?;
                for token in raw.split([',', '+']) {
                    match token.trim().to_ascii_lowercase().as_str() {
                        "" => {}
                        "ctrl" | "control" => modifiers.ctrl = true,
                        "shift" => modifiers.shift = true,
                        "alt" | "option" => modifiers.alt = true,
                        "meta" | "super" | "cmd" | "win" => modifiers.meta = true,
                        other => {
                            return Err(format!(
                                "unknown modifier `{other}` (expected ctrl, shift, alt, meta)"
                            ));
                        }
                    }
                }
            }
            "--no-settle" => settle = false,
            other if other.starts_with('-') => {
                return Err(format!("unknown key flag `{other}`"));
            }
            other if key.is_none() => {
                key = Some(other.to_owned());
            }
            other => {
                return Err(format!("unexpected extra key argument `{other}`"));
            }
        }
        i += 1;
    }

    let Some(key) = key else {
        return Err(
            "usage: ctl key <key> [--modifiers ctrl,shift,alt,meta] [--no-settle]".to_owned(),
        );
    };

    Ok(KeyRequest {
        key,
        modifiers,
        settle,
    })
}

fn print_node_line(node: &NodeSnapshot) {
    let val_part = if node.value.is_empty() {
        String::new()
    } else {
        format!(" value={:?}", node.value)
    };
    let z_part = if node.z_index == 0 {
        String::new()
    } else {
        format!(" z={}", node.z_index)
    };
    let tags_part = if node.tags.is_empty() {
        String::new()
    } else {
        format!(" tags=[{}]", node.tags.join(","))
    };
    println!(
        "#{} [{}] {:?}{}{}{}",
        node.id, node.role, node.label, val_part, z_part, tags_part
    );
}

fn print_usage() {
    println!(
        "usage: <app> ctl [--pid <pid>] [--window <main|focused|id>] [--addr <host:port>] [--launch] [--json] [--no-auth] <subcommand>\n\
         subcommands:\n\
         \x20 status | windows\n\
         \x20 tree | find [--role <r>] [--name <n>] [--name-contains <s>] [--value <v>] [--focused]\n\
         \x20 act <node> <click|focus|toggle|set-text|select-option|set-value|expand|scroll-into-view|scroll> ...\n\
         \x20 click <node> | type <node> <text> | scroll <node> <dx> <dy> | wait <condition>\n\
         \x20 gesture <begin|move|hover|modifier|key|wheel|commit|cancel|status> [flags...] [--dump-dir <dir>] [--desktop]\n\
         \x20 dnd <inject-enter|inject-move|inject-drop|inject-leave|interrupt> [flags...]\n\
         \x20 clock advance --ms <N>\n\
         \x20 hover (--node <id> | --x <f32> --y <f32> --allow-raw-coords) [--hold-ms <ms>]\n\
         \x20 cursor | clipboard [get|set <text>|clear] | resize <w> <h> [--scale <f32>] | key <key> [--modifiers ctrl,shift,alt] [--no-settle] | inspect\n\
         \x20 drag status\n\
         \x20 cmd list | cmd run <command-id>\n\
         \x20 ext <app.method> [json-params]\n\
         \x20 perf <snapshot|memory|vram|record-start|record-stop|diff> [flags...]\n\
          render <capture|list|events|inspect|pixel|readback|diff|diag> [flags...]\n\
         \x20 devtools navigate [--open|--close] [--panel <elements|console|performance|frame|vram>] [--perf-view <timeline|memory-vram>] [--highlight-node <id>] [--highlight-primitive <idx>] [--capture-id <id>] [--event-id <id>] [--pixel <x,y>]\n\
         \x20 screenshot [--desktop] [<out.png>] | repro | mcp"
    );
}

#[cfg(test)]
mod tests {
    use std::io::{self, Cursor, Read};

    use super::read_http_response;

    /// 模拟带固定响应后立即报 OS 错误的流，用于验证带 Content-Length 时不再触发多余 EOF 读取。
    struct FailAfterPayload {
        payload: Vec<u8>,
        offset: usize,
        chunk_size: usize,
    }

    impl Read for FailAfterPayload {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            if self.offset >= self.payload.len() {
                return Err(io::Error::from_raw_os_error(233));
            }
            let remaining = self.payload.len() - self.offset;
            let to_copy = remaining.min(self.chunk_size).min(buf.len());
            buf[..to_copy].copy_from_slice(&self.payload[self.offset..self.offset + to_copy]);
            self.offset += to_copy;
            Ok(to_copy)
        }
    }

    #[test]
    fn read_http_response_exact_content_length_skips_eof_probe() {
        let body = b"{\"ok\":true}";
        let raw = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n",
            body.len()
        );
        let mut payload = raw.into_bytes();
        payload.extend_from_slice(body);

        let mut reader = FailAfterPayload {
            payload,
            offset: 0,
            chunk_size: 4096,
        };
        let (head, got_body) = read_http_response(&mut reader).expect("read with content-length");
        assert!(head.starts_with("HTTP/1.1 200 OK"));
        assert_eq!(got_body, body);
    }

    #[test]
    fn read_http_response_large_chunked_body_by_content_length() {
        let body: Vec<u8> = (0..(128 * 1024)).map(|i| b'a' + (i % 26) as u8).collect();
        let raw = format!("HTTP/1.1 200 OK\r\ncontent-length: {}\r\n\r\n", body.len());
        let mut payload = raw.into_bytes();
        payload.extend_from_slice(&body);

        let mut reader = FailAfterPayload {
            payload,
            offset: 0,
            chunk_size: 1024,
        };
        let (_head, got_body) = read_http_response(&mut reader).expect("read large response");
        assert_eq!(got_body.len(), body.len());
        assert_eq!(got_body, body);
    }

    #[test]
    fn read_http_response_falls_back_to_eof_without_content_length() {
        let raw = b"HTTP/1.1 200 OK\r\nConnection: close\r\n\r\n{\"fallback\":1}";
        let mut cursor = Cursor::new(raw.as_slice());
        let (head, got_body) = read_http_response(&mut cursor).expect("fallback read_to_end");
        assert!(head.starts_with("HTTP/1.1 200 OK"));
        assert_eq!(got_body, b"{\"fallback\":1}");
    }
}
