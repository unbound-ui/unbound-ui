//! 回环 HTTP/JSON 与原生 `/mcp`（Model Context Protocol）控制面网关服务器。
//!
//! 仅绑定 `127.0.0.1:<动态空闲端口>`，强制校验 `Host` 头防 DNS Rebinding，
//! 并在非 `--no-auth` 模式下强制校验随机 Bearer Token。
//! Release 常规 GUI 模式下默认拒绝 `/dnd/*` 与 `/clock/*` 测试注入请求（HTTP 403）。

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpListener};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::gesture::StagedGestureAction;
use crate::testing::{DesktopCompositeMetadata, DesktopWindowCompositeEntry};

use super::bridge::{
    BridgeCommand, BridgeResponse, ControlBridge, DEFAULT_BRIDGE_TIMEOUT, encode_rgba_png,
};
use super::ipc::IpcListener;
use super::protocol::{
    ClipboardRequest, CommandRisk, ConsoleEntryJson, ConsoleQueryRequest, ConsoleQueryResponse,
    ControlCommandSpec, ControlStatus, DesktopScreenshotResult, DevToolsNavigateRequest,
    DndInjectSpec, HoverRequest, KeyRequest, NodeQuerySpec, PerfDiffRequest,
    PerfRecordStartRequest, PerfVramResourcesResponse, ReproBundle, ReproStep, ResizeRequest, ScreenshotResult,
    ScreenshotScope, SemanticActionSpec, TEST_INJECTORS_DISABLED_CODE, WaitConditionSpec,
    WindowSummary, WindowTarget, encode_base64,
};

/// 网关级虚拟桌面全景合成截屏回调（返回 `(width, height, rgba8_bytes, metadata)`）。
pub type DesktopScreenshotCallback =
    Arc<dyn Fn() -> Result<(u32, u32, Vec<u8>, DesktopCompositeMetadata), String> + Send + Sync>;

/// 并发无锁的网关后台扩展回调（在连接工作线程直接执行，不阻塞 UI 主线程）。
///
/// 返回 `Some(Ok(value))` 或 `Some(Err(err))` 时直接响应客户端；返回 `None` 时
/// 无缝回落至 UI 主线程的 `BridgeCommand::CallExtension`（`control_extension`）。
pub type GatewayExtensionCallback = Arc<
    dyn Fn(&str, serde_json::Value) -> Option<Result<serde_json::Value, String>>
        + Send
        + Sync
        + 'static,
>;

/// 注册在网关内的单窗口端点。
#[derive(Clone)]
pub(crate) struct GatewayWindowEntry {
    pub(crate) summary: WindowSummary,
    pub(crate) bridge: ControlBridge,
}

/// 连接来源传输类型，用于区分 TCP DNS Rebinding 校验与本地无端口 IPC 校验。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TransportPeer {
    /// 回环 TCP 监听端口。
    Tcp(u16),
    /// 本地无端口 IPC（Unix Domain Socket / Windows Named Pipe）。
    LocalIpc,
}

/// 网关共享状态（多窗口路由、令牌、测试注入开关、唤醒器与复现记录）。
pub(crate) struct GatewayState {
    pub(crate) app_name: String,
    pub(crate) addr: Option<SocketAddr>,
    pub(crate) ipc_endpoint: Option<String>,
    pub(crate) token: Option<String>,
    pub(crate) headless: bool,
    pub(crate) offscreen: bool,
    pub(crate) allow_test_injectors: bool,
    pub(crate) started_at: Instant,
    pub(crate) windows: Mutex<HashMap<u64, GatewayWindowEntry>>,
    pub(crate) waker: Mutex<Option<Arc<dyn Fn() + Send + Sync>>>,
    pub(crate) desktop_screenshot: Mutex<Option<DesktopScreenshotCallback>>,
    pub(crate) gateway_extension: RwLock<Option<GatewayExtensionCallback>>,
    pub(crate) custom_commands: Arc<RwLock<Vec<ControlCommandSpec>>>,
    pub(crate) repro_steps: Mutex<Vec<ReproStep>>,
    pub(crate) shutdown: AtomicBool,
}

impl GatewayState {
    /// 当前网关是否允许测试注入接口（`/dnd/*` 与 `/clock/*`）。
    pub(crate) fn test_injectors_enabled(&self) -> bool {
        self.headless || self.allow_test_injectors
    }

    fn wake(&self) {
        if let Some(cb) = self.waker.lock().ok().and_then(|g| g.clone()) {
            cb();
        }
    }

    pub(crate) fn gateway_extension(&self) -> Option<GatewayExtensionCallback> {
        self.gateway_extension
            .read()
            .ok()
            .and_then(|guard| guard.clone())
    }

    pub(crate) fn custom_commands_snapshot(&self) -> Vec<ControlCommandSpec> {
        self.custom_commands
            .read()
            .map(|g| g.clone())
            .unwrap_or_default()
    }

    pub(crate) fn windows_snapshot(&self) -> Vec<WindowSummary> {
        let guard = self.windows.lock().expect("windows lock poisoned");
        let mut list: Vec<WindowSummary> = guard.values().map(|e| e.summary.clone()).collect();
        list.sort_by_key(|w| (!w.is_main, w.id));
        list
    }

    pub(crate) fn resolve_window(
        &self,
        target: &WindowTarget,
    ) -> Result<GatewayWindowEntry, String> {
        let guard = self.windows.lock().expect("windows lock poisoned");
        if guard.is_empty() {
            return Err("no active windows registered in control plane".to_owned());
        }
        match target {
            WindowTarget::Id(id) => guard
                .get(id)
                .cloned()
                .ok_or_else(|| format!("window {id} not found")),
            WindowTarget::Focused => guard
                .values()
                .find(|w| w.summary.is_focused)
                .or_else(|| guard.values().find(|w| w.summary.is_main))
                .or_else(|| guard.values().next())
                .cloned()
                .ok_or_else(|| "no active window available".to_owned()),
            WindowTarget::Main => guard
                .values()
                .find(|w| w.summary.is_main)
                .or_else(|| guard.values().next())
                .cloned()
                .ok_or_else(|| "no main window available".to_owned()),
        }
    }
}

/// 启动回环 TCP 监听线程并返回后台线程句柄。
pub(crate) fn spawn_gateway_server(
    listener: TcpListener,
    state: Arc<GatewayState>,
) -> std::io::Result<JoinHandle<()>> {
    let port = listener.local_addr()?.port();
    listener.set_nonblocking(true)?;

    let server_state = Arc::clone(&state);
    let handle = std::thread::Builder::new()
        .name("unbound-ctl-gateway".to_owned())
        .spawn(move || {
            while !server_state.shutdown.load(Ordering::Relaxed) {
                match listener.accept() {
                    Ok((stream, _peer)) => {
                        let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
                        let conn_state = Arc::clone(&server_state);
                        std::thread::spawn(move || {
                            let _ =
                                handle_connection(stream, TransportPeer::Tcp(port), &conn_state);
                        });
                    }
                    Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(Duration::from_millis(10));
                    }
                    Err(_) => break,
                }
            }
        })?;
    Ok(handle)
}

/// 启动本地无端口 IPC 监听线程并返回后台线程句柄。
pub(crate) fn spawn_ipc_gateway_server(
    listener: Arc<IpcListener>,
    state: Arc<GatewayState>,
    ipc_stopped: Arc<AtomicBool>,
) -> std::io::Result<JoinHandle<()>> {
    let server_state = Arc::clone(&state);
    let handle = std::thread::Builder::new()
        .name("unbound-ctl-ipc-gateway".to_owned())
        .spawn(move || {
            while !server_state.shutdown.load(Ordering::Relaxed) {
                match listener.accept(&server_state.shutdown) {
                    Ok(Some(stream)) => {
                        let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
                        let conn_state = Arc::clone(&server_state);
                        std::thread::spawn(move || {
                            let _ = handle_connection(stream, TransportPeer::LocalIpc, &conn_state);
                        });
                    }
                    Ok(None) => break,
                    Err(_) => {
                        if server_state.shutdown.load(Ordering::Relaxed) {
                            break;
                        }
                        std::thread::sleep(Duration::from_millis(10));
                    }
                }
            }
            ipc_stopped.store(true, Ordering::Release);
        })?;
    Ok(handle)
}

struct HttpRequest {
    method: String,
    target: String,
    headers: HashMap<String, String>,
    body: Vec<u8>,
}

fn read_http_request<R: Read>(stream: &mut R) -> Result<HttpRequest, String> {
    let mut reader = BufReader::new(stream);
    let mut request_line = String::new();
    let n = reader
        .read_line(&mut request_line)
        .map_err(|e| format!("read request line failed: {e}"))?;
    if n == 0 {
        return Err("empty connection".to_owned());
    }
    let parts: Vec<&str> = request_line.split_whitespace().collect();
    if parts.len() < 2 {
        return Err("malformed HTTP request line".to_owned());
    }
    let method = parts[0].to_ascii_uppercase();
    let target = parts[1].to_owned();

    let mut headers = HashMap::new();
    loop {
        let mut line = String::new();
        let read = reader
            .read_line(&mut line)
            .map_err(|e| format!("read header failed: {e}"))?;
        if read == 0 {
            break;
        }
        let trimmed = line.trim_end_matches(['\r', '\n']);
        if trimmed.is_empty() {
            break;
        }
        if let Some((k, v)) = trimmed.split_once(':') {
            headers.insert(k.trim().to_ascii_lowercase(), v.trim().to_owned());
        }
    }

    let content_length = headers
        .get("content-length")
        .and_then(|v| v.parse::<usize>().ok())
        .unwrap_or(0);
    if content_length > 16 * 1024 * 1024 {
        return Err("request body too large".to_owned());
    }
    let mut body = vec![0u8; content_length];
    if content_length > 0 {
        reader
            .read_exact(&mut body)
            .map_err(|e| format!("read body failed: {e}"))?;
    }

    Ok(HttpRequest {
        method,
        target,
        headers,
        body,
    })
}

fn write_http_response<W: Write>(stream: &mut W, status: u16, reason: &str, body: &[u8]) {
    let header = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: application/json; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\nCache-Control: no-store\r\n\r\n",
        body.len()
    );
    let _ = stream.write_all(header.as_bytes());
    let _ = stream.write_all(body);
    let _ = stream.flush();
}

fn write_json<W: Write>(stream: &mut W, status: u16, reason: &str, value: &Value) {
    let bytes = serde_json::to_vec(value).unwrap_or_else(|_| b"{}".to_vec());
    write_http_response(stream, status, reason, &bytes);
}

/// 严格校验 `Host` 请求头，防止 DNS Rebinding 攻击。
fn is_valid_loopback_host(host_header: Option<&str>, expected_port: u16) -> bool {
    let Some(raw) = host_header else {
        return false;
    };
    let expected_ip = format!("127.0.0.1:{expected_port}");
    let expected_lh = format!("localhost:{expected_port}");
    raw == expected_ip || raw.eq_ignore_ascii_case(&expected_lh)
}

/// 校验本地 IPC 请求的 `Host` 请求头（允许 `localhost`、`127.0.0.1`、`unbound-ipc`，免 TCP 端口校验）。
fn is_valid_ipc_host(host_header: Option<&str>) -> bool {
    let Some(raw) = host_header else {
        return false;
    };
    let trimmed = raw.trim();
    let host_only = trimmed.split(':').next().unwrap_or(trimmed);
    host_only.eq_ignore_ascii_case("localhost")
        || host_only == "127.0.0.1"
        || host_only.eq_ignore_ascii_case("unbound-ipc")
}

/// 校验 HTTP `Origin` 请求头是否属于本机回环源，防止浏览器跨站 CSRF/探测。
///
/// 仅允许 `http://127.0.0.1(:port)?`、`http://localhost(:port)?` 与 `http://[::1](:port)?`
/// （忽略大小写，拒绝路径、用户信息或非数字端口）。
#[must_use]
pub fn is_origin_allowed(origin: &str) -> bool {
    let trimmed = origin.trim();
    if trimmed.is_empty() {
        return false;
    }
    let lower = trimmed.to_ascii_lowercase();
    let Some(rest) = lower.strip_prefix("http://") else {
        return false;
    };
    let port_part = if let Some(after) = rest.strip_prefix("127.0.0.1") {
        after
    } else if let Some(after) = rest.strip_prefix("localhost") {
        after
    } else if let Some(after) = rest.strip_prefix("[::1]") {
        after
    } else {
        return false;
    };
    if port_part.is_empty() {
        return true;
    }
    let Some(port_str) = port_part.strip_prefix(':') else {
        return false;
    };
    !port_str.is_empty()
        && port_str.bytes().all(|b| b.is_ascii_digit())
        && port_str.parse::<u16>().is_ok()
}

/// 常量时间字节比较，防止时序侧信道泄露 Bearer 令牌。
fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (&x, &y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

fn is_authorized(headers: &HashMap<String, String>, expected_token: Option<&str>) -> bool {
    let Some(token) = expected_token else {
        return true;
    };
    let Some(auth) = headers.get("authorization") else {
        return false;
    };
    let Some(provided) = auth
        .strip_prefix("Bearer ")
        .or_else(|| auth.strip_prefix("bearer "))
    else {
        return false;
    };
    constant_time_eq(provided.trim().as_bytes(), token.as_bytes())
}

fn is_test_injector_path(path: &str) -> bool {
    path == "/dnd" || path.starts_with("/dnd/") || path == "/clock" || path.starts_with("/clock/")
}

fn handle_connection<S: Read + Write>(
    mut stream: S,
    peer: TransportPeer,
    state: &GatewayState,
) -> Result<(), String> {
    let req = match read_http_request(&mut stream) {
        Ok(r) => r,
        Err(err) => {
            write_json(&mut stream, 400, "Bad Request", &json!({ "error": err }));
            return Ok(());
        }
    };

    let host_header = req.headers.get("host").map(String::as_str);
    let host_valid = match peer {
        TransportPeer::Tcp(port) => is_valid_loopback_host(host_header, port),
        TransportPeer::LocalIpc => is_valid_ipc_host(host_header),
    };
    if !host_valid {
        write_json(
            &mut stream,
            403,
            "Forbidden",
            &json!({ "error": "invalid or missing Host header (DNS rebinding protection)" }),
        );
        return Ok(());
    }

    if req
        .headers
        .get("origin")
        .map(String::as_str)
        .is_some_and(|origin| !is_origin_allowed(origin))
    {
        write_json(
            &mut stream,
            403,
            "Forbidden",
            &json!({ "error": "disallowed Origin header (cross-origin protection)" }),
        );
        return Ok(());
    }

    if !is_authorized(&req.headers, state.token.as_deref()) {
        write_json(
            &mut stream,
            401,
            "Unauthorized",
            &json!({ "error": "missing or invalid Bearer token" }),
        );
        return Ok(());
    }

    let (path, query_str) = req
        .target
        .split_once('?')
        .unwrap_or((req.target.as_str(), ""));
    let query_window = parse_query_param(query_str, "window");

    if is_test_injector_path(path) && !state.test_injectors_enabled() {
        write_json(
            &mut stream,
            403,
            "Forbidden",
            &json!({
                "code": TEST_INJECTORS_DISABLED_CODE,
                "error": format!("{TEST_INJECTORS_DISABLED_CODE}: test injectors (/dnd/* and /clock/*) are disabled in release GUI mode")
            }),
        );
        return Ok(());
    }

    if path == "/mcp" && req.method == "POST" {
        let resp = handle_mcp_request(&req.body, state);
        match resp {
            Some(val) => write_json(&mut stream, 200, "OK", &val),
            None => write_http_response(&mut stream, 202, "Accepted", b"{}"),
        }
        return Ok(());
    }

    match (req.method.as_str(), path) {
        ("GET", "/health") => write_json(&mut stream, 200, "OK", &json!({ "ok": true })),
        ("GET", "/status") => {
            let status = ControlStatus {
                pid: std::process::id(),
                app_name: state.app_name.clone(),
                addr: state.addr.map(|a| a.to_string()).unwrap_or_default(),
                ipc_endpoint: state.ipc_endpoint.clone(),
                headless: state.headless,
                offscreen: state.offscreen,
                no_auth: state.token.is_none(),
                windows: state.windows_snapshot(),
                uptime_ms: state.started_at.elapsed().as_millis() as u64,
            };
            write_json(
                &mut stream,
                200,
                "OK",
                &serde_json::to_value(status).unwrap_or(Value::Null),
            );
        }
        ("GET", "/windows") => {
            let windows = state.windows_snapshot();
            write_json(
                &mut stream,
                200,
                "OK",
                &serde_json::to_value(windows).unwrap_or(Value::Null),
            );
        }
        ("GET", "/repro") => {
            let steps = state
                .repro_steps
                .lock()
                .expect("repro lock poisoned")
                .clone();
            let bundle = ReproBundle {
                app_name: state.app_name.clone(),
                steps,
            };
            write_json(
                &mut stream,
                200,
                "OK",
                &serde_json::to_value(bundle).unwrap_or(Value::Null),
            );
        }
        ("GET", "/tree") => {
            let target = match query_window.as_deref().map(WindowTarget::parse).transpose() {
                Ok(t) => t.unwrap_or_default(),
                Err(err) => {
                    write_json(&mut stream, 400, "Bad Request", &json!({ "error": err }));
                    return Ok(());
                }
            };
            dispatch_window_json(&mut stream, state, &target, BridgeCommand::QueryTree);
        }
        ("POST", "/find") => {
            let body: Value = parse_json_body(&req.body).unwrap_or_else(|_| json!({}));
            let target = match extract_window_target(&body, query_window.as_deref()) {
                Ok(t) => t,
                Err(err) => {
                    write_json(&mut stream, 400, "Bad Request", &json!({ "error": err }));
                    return Ok(());
                }
            };
            let query_val = body.get("query").cloned().unwrap_or(body);
            let query: NodeQuerySpec = match serde_json::from_value(query_val) {
                Ok(q) => q,
                Err(err) => {
                    write_json(
                        &mut stream,
                        400,
                        "Bad Request",
                        &json!({ "error": format!("invalid query: {err}") }),
                    );
                    return Ok(());
                }
            };
            dispatch_window_json(
                &mut stream,
                state,
                &target,
                BridgeCommand::FindNodes { query },
            );
        }
        ("POST", "/act") => {
            let body: Value = match parse_json_body(&req.body) {
                Ok(v) => v,
                Err(err) => {
                    write_json(&mut stream, 400, "Bad Request", &json!({ "error": err }));
                    return Ok(());
                }
            };
            let target = match extract_window_target(&body, query_window.as_deref()) {
                Ok(t) => t,
                Err(err) => {
                    write_json(&mut stream, 400, "Bad Request", &json!({ "error": err }));
                    return Ok(());
                }
            };
            let settle = body.get("settle").and_then(Value::as_bool).unwrap_or(true);
            let include_tree = body
                .get("includeTree")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let action_val = body.get("action").cloned().unwrap_or(body);
            let action: SemanticActionSpec = match serde_json::from_value(action_val) {
                Ok(a) => a,
                Err(err) => {
                    write_json(
                        &mut stream,
                        400,
                        "Bad Request",
                        &json!({ "error": format!("invalid action: {err}") }),
                    );
                    return Ok(());
                }
            };
            dispatch_window_json(
                &mut stream,
                state,
                &target,
                BridgeCommand::PerformAction {
                    action,
                    settle,
                    include_tree,
                },
            );
        }
        ("POST", "/wait") => {
            let body: Value = match parse_json_body(&req.body) {
                Ok(v) => v,
                Err(err) => {
                    write_json(&mut stream, 400, "Bad Request", &json!({ "error": err }));
                    return Ok(());
                }
            };
            let target = match extract_window_target(&body, query_window.as_deref()) {
                Ok(t) => t,
                Err(err) => {
                    write_json(&mut stream, 400, "Bad Request", &json!({ "error": err }));
                    return Ok(());
                }
            };
            let timeout_ms = body
                .get("timeoutMs")
                .and_then(Value::as_u64)
                .unwrap_or(5000);
            let cond_val = body.get("condition").cloned().unwrap_or(body);
            let condition: WaitConditionSpec = match serde_json::from_value(cond_val) {
                Ok(c) => c,
                Err(err) => {
                    write_json(
                        &mut stream,
                        400,
                        "Bad Request",
                        &json!({ "error": format!("invalid wait condition: {err}") }),
                    );
                    return Ok(());
                }
            };
            dispatch_window_json(
                &mut stream,
                state,
                &target,
                BridgeCommand::WaitCondition {
                    condition,
                    timeout_ms,
                },
            );
        }
        ("GET", "/commands") => {
            let target = match query_window.as_deref().map(WindowTarget::parse).transpose() {
                Ok(t) => t.unwrap_or_default(),
                Err(err) => {
                    write_json(&mut stream, 400, "Bad Request", &json!({ "error": err }));
                    return Ok(());
                }
            };
            match list_commands_with_custom(state, &target) {
                Ok(val) => write_json(&mut stream, 200, "OK", &val),
                Err(err) => write_json(&mut stream, 400, "Bad Request", &json!({ "error": err })),
            }
        }
        ("POST", "/commands/run") => {
            let body: Value = match parse_json_body(&req.body) {
                Ok(v) => v,
                Err(err) => {
                    write_json(&mut stream, 400, "Bad Request", &json!({ "error": err }));
                    return Ok(());
                }
            };
            let target = match extract_window_target(&body, query_window.as_deref()) {
                Ok(t) => t,
                Err(err) => {
                    write_json(&mut stream, 400, "Bad Request", &json!({ "error": err }));
                    return Ok(());
                }
            };
            let Some(id) = body.get("id").and_then(Value::as_str).map(str::to_owned) else {
                write_json(
                    &mut stream,
                    400,
                    "Bad Request",
                    &json!({ "error": "missing command `id`" }),
                );
                return Ok(());
            };
            let settle = body.get("settle").and_then(Value::as_bool).unwrap_or(true);
            dispatch_window_json(
                &mut stream,
                state,
                &target,
                BridgeCommand::RunCommand { id, settle },
            );
        }
        ("POST", p) if p == "/ext" || p.starts_with("/ext/") => {
            let body: Value = parse_json_body(&req.body).unwrap_or_else(|_| json!({}));
            let target = match extract_window_target(&body, query_window.as_deref()) {
                Ok(t) => t,
                Err(err) => {
                    write_json(&mut stream, 400, "Bad Request", &json!({ "error": err }));
                    return Ok(());
                }
            };
            let method = p.strip_prefix("/ext/").map(str::to_owned).or_else(|| {
                body.get("method")
                    .and_then(Value::as_str)
                    .map(str::to_owned)
            });
            let Some(method) = method else {
                write_json(
                    &mut stream,
                    400,
                    "Bad Request",
                    &json!({ "error": "missing `method` (e.g. `app.ping`)" }),
                );
                return Ok(());
            };
            let params = body.get("params").cloned().unwrap_or(Value::Null);
            let settle = body.get("settle").and_then(Value::as_bool).unwrap_or(true);
            if let Some(outcome) = try_call_gateway_extension(state, &method, &params) {
                match outcome {
                    Ok(val) => write_json(&mut stream, 200, "OK", &val),
                    Err(err) => {
                        write_json(&mut stream, 400, "Bad Request", &json!({ "error": err }));
                    }
                }
                return Ok(());
            }
            dispatch_window_json(
                &mut stream,
                state,
                &target,
                BridgeCommand::CallExtension {
                    method,
                    params,
                    settle,
                },
            );
        }
        ("GET" | "POST", "/screenshot") => {
            let body: Value = if req.body.is_empty() {
                json!({})
            } else {
                parse_json_body(&req.body).unwrap_or_else(|_| json!({}))
            };
            let target = match extract_window_target(&body, query_window.as_deref()) {
                Ok(t) => t,
                Err(err) => {
                    write_json(&mut stream, 400, "Bad Request", &json!({ "error": err }));
                    return Ok(());
                }
            };
            let scope = match extract_screenshot_scope(&body, query_str) {
                Ok(s) => s,
                Err(err) => {
                    write_json(&mut stream, 400, "Bad Request", &json!({ "error": err }));
                    return Ok(());
                }
            };
            match execute_screenshot(state, &target, scope) {
                Ok(result) => write_json(
                    &mut stream,
                    200,
                    "OK",
                    &serde_json::to_value(result).unwrap_or(Value::Null),
                ),
                Err(err) => write_json(&mut stream, 400, "Bad Request", &json!({ "error": err })),
            }
        }
        ("POST", "/gesture") => {
            let body: Value = match parse_json_body(&req.body) {
                Ok(v) => v,
                Err(err) => {
                    write_json(&mut stream, 400, "Bad Request", &json!({ "error": err }));
                    return Ok(());
                }
            };
            let target = match extract_window_target(&body, query_window.as_deref()) {
                Ok(t) => t,
                Err(err) => {
                    write_json(&mut stream, 400, "Bad Request", &json!({ "error": err }));
                    return Ok(());
                }
            };
            let allow_raw_coords = body
                .get("allowRawCoords")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let action_val = body.get("action").cloned().unwrap_or(body);
            let action: StagedGestureAction = match serde_json::from_value(action_val) {
                Ok(a) => a,
                Err(err) => {
                    write_json(
                        &mut stream,
                        400,
                        "Bad Request",
                        &json!({ "error": format!("invalid gesture action: {err}") }),
                    );
                    return Ok(());
                }
            };
            dispatch_window_json(
                &mut stream,
                state,
                &target,
                BridgeCommand::Gesture {
                    action,
                    allow_raw_coords,
                },
            );
        }
        ("GET", "/gesture/status") => {
            let target = match query_window.as_deref().map(WindowTarget::parse).transpose() {
                Ok(t) => t.unwrap_or_default(),
                Err(err) => {
                    write_json(&mut stream, 400, "Bad Request", &json!({ "error": err }));
                    return Ok(());
                }
            };
            dispatch_window_json(&mut stream, state, &target, BridgeCommand::GestureStatus);
        }
        ("GET", "/drag/status") => {
            let target = match query_window.as_deref().map(WindowTarget::parse).transpose() {
                Ok(t) => t.unwrap_or_default(),
                Err(err) => {
                    write_json(&mut stream, 400, "Bad Request", &json!({ "error": err }));
                    return Ok(());
                }
            };
            dispatch_window_json(&mut stream, state, &target, BridgeCommand::DragStatus);
        }
        ("POST", p) if p == "/dnd" || p.starts_with("/dnd/") => {
            let body: Value = match parse_json_body(&req.body) {
                Ok(v) => v,
                Err(err) => {
                    write_json(&mut stream, 400, "Bad Request", &json!({ "error": err }));
                    return Ok(());
                }
            };
            let target = match extract_window_target(&body, query_window.as_deref()) {
                Ok(t) => t,
                Err(err) => {
                    write_json(&mut stream, 400, "Bad Request", &json!({ "error": err }));
                    return Ok(());
                }
            };
            let mut dnd_val = body.get("dnd").cloned().unwrap_or(body);
            if let Some(sub) = p.strip_prefix("/dnd/") {
                if let Some(obj) = dnd_val.as_object_mut() {
                    if !obj.contains_key("kind") {
                        if let Some(kind) = dnd_path_subaction_to_kind(sub) {
                            obj.insert("kind".to_owned(), json!(kind));
                        }
                    }
                }
            }
            let spec: DndInjectSpec = match serde_json::from_value(dnd_val) {
                Ok(s) => s,
                Err(err) => {
                    write_json(
                        &mut stream,
                        400,
                        "Bad Request",
                        &json!({ "error": format!("invalid dnd payload: {err}") }),
                    );
                    return Ok(());
                }
            };
            dispatch_window_json(
                &mut stream,
                state,
                &target,
                BridgeCommand::DndInject { spec },
            );
        }
        ("POST", "/clock/advance") => {
            let body: Value = match parse_json_body(&req.body) {
                Ok(v) => v,
                Err(err) => {
                    write_json(&mut stream, 400, "Bad Request", &json!({ "error": err }));
                    return Ok(());
                }
            };
            let target = match extract_window_target(&body, query_window.as_deref()) {
                Ok(t) => t,
                Err(err) => {
                    write_json(&mut stream, 400, "Bad Request", &json!({ "error": err }));
                    return Ok(());
                }
            };
            let Some(ms) = body.get("ms").and_then(Value::as_u64) else {
                write_json(
                    &mut stream,
                    400,
                    "Bad Request",
                    &json!({ "error": "missing integer `ms` for /clock/advance" }),
                );
                return Ok(());
            };
            dispatch_window_json(
                &mut stream,
                state,
                &target,
                BridgeCommand::ClockAdvance { ms },
            );
        }
        ("POST", "/hover") => {
            let body: Value = match parse_json_body(&req.body) {
                Ok(v) => v,
                Err(err) => {
                    write_json(&mut stream, 400, "Bad Request", &json!({ "error": err }));
                    return Ok(());
                }
            };
            let target = match extract_window_target(&body, query_window.as_deref()) {
                Ok(t) => t,
                Err(err) => {
                    write_json(&mut stream, 400, "Bad Request", &json!({ "error": err }));
                    return Ok(());
                }
            };
            let request: HoverRequest = match serde_json::from_value(body) {
                Ok(r) => r,
                Err(err) => {
                    write_json(
                        &mut stream,
                        400,
                        "Bad Request",
                        &json!({ "error": format!("invalid hover request: {err}") }),
                    );
                    return Ok(());
                }
            };
            dispatch_window_json(
                &mut stream,
                state,
                &target,
                BridgeCommand::Hover { request },
            );
        }
        ("GET", "/cursor") => {
            let target = match query_window.as_deref().map(WindowTarget::parse).transpose() {
                Ok(t) => t.unwrap_or_default(),
                Err(err) => {
                    write_json(&mut stream, 400, "Bad Request", &json!({ "error": err }));
                    return Ok(());
                }
            };
            dispatch_window_json(&mut stream, state, &target, BridgeCommand::Cursor);
        }
        ("GET", "/clipboard") => {
            let target = match query_window.as_deref().map(WindowTarget::parse).transpose() {
                Ok(t) => t.unwrap_or_default(),
                Err(err) => {
                    write_json(&mut stream, 400, "Bad Request", &json!({ "error": err }));
                    return Ok(());
                }
            };
            dispatch_window_json(
                &mut stream,
                state,
                &target,
                BridgeCommand::Clipboard {
                    request: ClipboardRequest::Read,
                },
            );
        }
        ("POST", "/clipboard") => {
            let body: Value = match parse_json_body(&req.body) {
                Ok(v) => v,
                Err(err) => {
                    write_json(&mut stream, 400, "Bad Request", &json!({ "error": err }));
                    return Ok(());
                }
            };
            let target = match extract_window_target(&body, query_window.as_deref()) {
                Ok(t) => t,
                Err(err) => {
                    write_json(&mut stream, 400, "Bad Request", &json!({ "error": err }));
                    return Ok(());
                }
            };
            let request = match parse_clipboard_request(body) {
                Ok(r) => r,
                Err(err) => {
                    write_json(
                        &mut stream,
                        400,
                        "Bad Request",
                        &json!({ "error": format!("invalid clipboard request: {err}") }),
                    );
                    return Ok(());
                }
            };
            dispatch_window_json(
                &mut stream,
                state,
                &target,
                BridgeCommand::Clipboard { request },
            );
        }
        ("POST", "/resize") => {
            let body: Value = match parse_json_body(&req.body) {
                Ok(v) => v,
                Err(err) => {
                    write_json(&mut stream, 400, "Bad Request", &json!({ "error": err }));
                    return Ok(());
                }
            };
            let target = match extract_window_target(&body, query_window.as_deref()) {
                Ok(t) => t,
                Err(err) => {
                    write_json(&mut stream, 400, "Bad Request", &json!({ "error": err }));
                    return Ok(());
                }
            };
            let request: ResizeRequest = match serde_json::from_value(body) {
                Ok(r) => r,
                Err(err) => {
                    write_json(
                        &mut stream,
                        400,
                        "Bad Request",
                        &json!({ "error": format!("invalid resize request: {err}") }),
                    );
                    return Ok(());
                }
            };
            dispatch_window_json(
                &mut stream,
                state,
                &target,
                BridgeCommand::Resize { request },
            );
        }
        ("POST", "/key") => {
            let body: Value = match parse_json_body(&req.body) {
                Ok(v) => v,
                Err(err) => {
                    write_json(&mut stream, 400, "Bad Request", &json!({ "error": err }));
                    return Ok(());
                }
            };
            let target = match extract_window_target(&body, query_window.as_deref()) {
                Ok(t) => t,
                Err(err) => {
                    write_json(&mut stream, 400, "Bad Request", &json!({ "error": err }));
                    return Ok(());
                }
            };
            let request: KeyRequest = match serde_json::from_value(body) {
                Ok(r) => r,
                Err(err) => {
                    write_json(
                        &mut stream,
                        400,
                        "Bad Request",
                        &json!({ "error": format!("invalid key request: {err}") }),
                    );
                    return Ok(());
                }
            };
            dispatch_window_json(&mut stream, state, &target, BridgeCommand::Key { request });
        }
        ("GET", "/inspect") => {
            let target = match query_window.as_deref().map(WindowTarget::parse).transpose() {
                Ok(t) => t.unwrap_or_default(),
                Err(err) => {
                    write_json(&mut stream, 400, "Bad Request", &json!({ "error": err }));
                    return Ok(());
                }
            };
            dispatch_window_json(&mut stream, state, &target, BridgeCommand::Inspect);
        }
        ("GET", "/perf/snapshot") => {
            let target = match query_window.as_deref().map(WindowTarget::parse).transpose() {
                Ok(t) => t.unwrap_or_default(),
                Err(err) => {
                    write_json(&mut stream, 400, "Bad Request", &json!({ "error": err }));
                    return Ok(());
                }
            };
            dispatch_window_json(&mut stream, state, &target, BridgeCommand::PerfSnapshot);
        }
        ("GET", "/perf/memory") => {
            let target = match query_window.as_deref().map(WindowTarget::parse).transpose() {
                Ok(t) => t.unwrap_or_default(),
                Err(err) => {
                    write_json(&mut stream, 400, "Bad Request", &json!({ "error": err }));
                    return Ok(());
                }
            };
            let raw_buckets = parse_query_param(query_str, "buckets")
                .or_else(|| parse_query_param(query_str, "includeTlsfBuckets"));
            let include_tlsf_buckets = match raw_buckets {
                Some(raw) => match raw.parse::<usize>() {
                    Ok(n) => Some(n),
                    Err(_) => {
                        write_json(
                            &mut stream,
                            400,
                            "Bad Request",
                            &json!({ "error": format!("invalid `buckets` query value `{raw}`") }),
                        );
                        return Ok(());
                    }
                },
                None => None,
            };
            dispatch_window_json(
                &mut stream,
                state,
                &target,
                BridgeCommand::PerfMemory {
                    include_tlsf_buckets,
                },
            );
        }
        ("GET", "/perf/vram/resources") => {
            let target = match query_window.as_deref().map(WindowTarget::parse).transpose() {
                Ok(t) => t.unwrap_or_default(),
                Err(err) => {
                    write_json(&mut stream, 400, "Bad Request", &json!({ "error": err }));
                    return Ok(());
                }
            };
            let category = parse_query_param(query_str, "category")
                .map(|s| s.trim().to_owned())
                .filter(|s| !s.is_empty());
            let include_sub_items = match parse_query_param(query_str, "includeSubItems")
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                Some("true" | "1") => true,
                Some("false" | "0") | None => false,
                Some(raw) => {
                    write_json(
                        &mut stream,
                        400,
                        "Bad Request",
                        &json!({ "error": format!("invalid `includeSubItems` query value `{raw}`") }),
                    );
                    return Ok(());
                }
            };
            let resource_id = match parse_query_param(query_str, "resourceId")
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                Some(raw) => {
                    let parsed = if let Some(hex) =
                        raw.strip_prefix("0x").or_else(|| raw.strip_prefix("0X"))
                    {
                        u64::from_str_radix(hex, 16)
                    } else {
                        raw.parse::<u64>()
                    };
                    match parsed {
                        Ok(id) => Some(id),
                        Err(_) => {
                            write_json(
                                &mut stream,
                                400,
                                "Bad Request",
                                &json!({ "error": format!("invalid `resourceId` query value `{raw}`") }),
                            );
                            return Ok(());
                        }
                    }
                }
                None => None,
            };
            let offset = match parse_query_param(query_str, "offset")
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                Some(raw) => match raw.parse::<usize>() {
                    Ok(n) => n,
                    Err(_) => {
                        write_json(
                            &mut stream,
                            400,
                            "Bad Request",
                            &json!({ "error": format!("invalid `offset` query value `{raw}`") }),
                        );
                        return Ok(());
                    }
                },
                None => 0,
            };
            let limit = match parse_query_param(query_str, "limit")
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                Some(raw) => match raw.parse::<usize>() {
                    Ok(n) => Some(n),
                    Err(_) => {
                        write_json(
                            &mut stream,
                            400,
                            "Bad Request",
                            &json!({ "error": format!("invalid `limit` query value `{raw}`") }),
                        );
                        return Ok(());
                    }
                },
                None => Some(200),
            };
            dispatch_window_json(
                &mut stream,
                state,
                &target,
                BridgeCommand::PerfVramResources(PerfVramResourcesQuery {
                    category,
                    include_sub_items,
                    resource_id,
                    offset,
                    limit,
                }),
            );
        }
        ("POST", "/perf/record/start") => {
            let body: Value = match parse_json_body(&req.body) {
                Ok(v) => v,
                Err(err) => {
                    write_json(&mut stream, 400, "Bad Request", &json!({ "error": err }));
                    return Ok(());
                }
            };
            let target = match extract_window_target(&body, query_window.as_deref()) {
                Ok(t) => t,
                Err(err) => {
                    write_json(&mut stream, 400, "Bad Request", &json!({ "error": err }));
                    return Ok(());
                }
            };
            let request: PerfRecordStartRequest = match serde_json::from_value(body) {
                Ok(r) => r,
                Err(err) => {
                    write_json(
                        &mut stream,
                        400,
                        "Bad Request",
                        &json!({ "error": format!("invalid perf record start request: {err}") }),
                    );
                    return Ok(());
                }
            };
            dispatch_window_json(
                &mut stream,
                state,
                &target,
                BridgeCommand::PerfRecordStart {
                    label: request.label,
                },
            );
        }
        ("POST", "/perf/record/stop") => {
            let body: Value = match parse_json_body(&req.body) {
                Ok(v) => v,
                Err(err) => {
                    write_json(&mut stream, 400, "Bad Request", &json!({ "error": err }));
                    return Ok(());
                }
            };
            let target = match extract_window_target(&body, query_window.as_deref()) {
                Ok(t) => t,
                Err(err) => {
                    write_json(&mut stream, 400, "Bad Request", &json!({ "error": err }));
                    return Ok(());
                }
            };
            dispatch_window_json(&mut stream, state, &target, BridgeCommand::PerfRecordStop);
        }
        ("POST", "/perf/capture-frame") => {
            let body: Value = match parse_json_body(&req.body) {
                Ok(v) => v,
                Err(err) => {
                    write_json(&mut stream, 400, "Bad Request", &json!({ "error": err }));
                    return Ok(());
                }
            };
            let target = match extract_window_target(&body, query_window.as_deref()) {
                Ok(t) => t,
                Err(err) => {
                    write_json(&mut stream, 400, "Bad Request", &json!({ "error": err }));
                    return Ok(());
                }
            };
            dispatch_window_json(&mut stream, state, &target, BridgeCommand::PerfCaptureFrame);
        }
        ("POST", "/perf/diff") => {
            let body: Value = match parse_json_body(&req.body) {
                Ok(v) => v,
                Err(err) => {
                    write_json(&mut stream, 400, "Bad Request", &json!({ "error": err }));
                    return Ok(());
                }
            };
            let target = match extract_window_target(&body, query_window.as_deref()) {
                Ok(t) => t,
                Err(err) => {
                    write_json(&mut stream, 400, "Bad Request", &json!({ "error": err }));
                    return Ok(());
                }
            };
            let request: PerfDiffRequest = match serde_json::from_value(body) {
                Ok(r) => r,
                Err(err) => {
                    write_json(
                        &mut stream,
                        400,
                        "Bad Request",
                        &json!({ "error": format!("invalid perf diff request: {err}") }),
                    );
                    return Ok(());
                }
            };
            dispatch_window_json(
                &mut stream,
                state,
                &target,
                BridgeCommand::PerfDiff(request),
            );
        }
        ("GET", "/console") => {
            // 非阻塞只读查询：直接读取进程级 ConsoleLogStore，严禁调用 settle_runtime（ADR-0080）。
            let since_seq = parse_query_param(query_str, "since_seq")
                .or_else(|| parse_query_param(query_str, "sinceSeq"))
                .and_then(|v| v.parse::<u64>().ok());
            let limit = parse_query_param(query_str, "limit").and_then(|v| v.parse::<usize>().ok());
            let min_level = parse_query_param(query_str, "level")
                .or_else(|| parse_query_param(query_str, "minLevel"))
                .and_then(|v| crate::console_capture::ConsoleLevel::from_str_loose(&v));
            let source = parse_query_param(query_str, "source")
                .and_then(|v| crate::console_capture::ConsoleSource::from_str_loose(&v));
            let search = parse_query_param(query_str, "search");
            let include_ansi = parse_query_param(query_str, "include_ansi")
                .or_else(|| parse_query_param(query_str, "includeAnsi"))
                .is_some_and(|v| v == "1" || v.eq_ignore_ascii_case("true"));
            let (raw_entries, stats) = crate::console_capture::ConsoleLogStore::global()
                .query_entries(since_seq, limit, min_level, source, search.as_deref());
            let entries = raw_entries
                .into_iter()
                .map(|e| ConsoleEntryJson {
                    seq: e.seq,
                    timestamp_ms: e.timestamp_ms,
                    source: e.source.as_str().to_owned(),
                    level: e.level.as_str().to_owned(),
                    target: e.target.clone(),
                    text: if include_ansi {
                        e.raw_text.clone()
                    } else {
                        e.plain_text.clone()
                    },
                })
                .collect();
            let resp = ConsoleQueryResponse { entries, stats };
            write_json(
                &mut stream,
                200,
                "OK",
                &serde_json::to_value(&resp).unwrap_or(Value::Null),
            );
        }
        ("POST", "/console/clear") => {
            crate::console_capture::ConsoleLogStore::global().clear();
            write_json(&mut stream, 200, "OK", &json!({ "cleared": true }));
        }
        ("POST", "/devtools/navigate") => {
            let body: Value = match parse_json_body(&req.body) {
                Ok(v) => v,
                Err(err) => {
                    write_json(&mut stream, 400, "Bad Request", &json!({ "error": err }));
                    return Ok(());
                }
            };
            let target = match extract_window_target(&body, query_window.as_deref()) {
                Ok(t) => t,
                Err(err) => {
                    write_json(&mut stream, 400, "Bad Request", &json!({ "error": err }));
                    return Ok(());
                }
            };
            let request: DevToolsNavigateRequest = match serde_json::from_value(body) {
                Ok(r) => r,
                Err(err) => {
                    write_json(
                        &mut stream,
                        400,
                        "Bad Request",
                        &json!({ "error": format!("invalid devtools navigate request: {err}") }),
                    );
                    return Ok(());
                }
            };
            dispatch_window_json(
                &mut stream,
                state,
                &target,
                BridgeCommand::DevToolsNavigate(request),
            );
        }
        _ => write_json(
            &mut stream,
            404,
            "Not Found",
            &json!({ "error": format!("unknown endpoint `{} {path}`", req.method) }),
        ),
    }
    Ok(())
}

fn dnd_path_subaction_to_kind(sub: &str) -> Option<&'static str> {
    match sub {
        "inject-enter" | "injectEnter" => Some("injectEnter"),
        "inject-move" | "injectMove" => Some("injectMove"),
        "inject-drop" | "injectDrop" => Some("injectDrop"),
        "inject-leave" | "injectLeave" => Some("injectLeave"),
        "interrupt" => Some("interrupt"),
        _ => None,
    }
}

fn list_commands_with_custom(state: &GatewayState, target: &WindowTarget) -> Result<Value, String> {
    let mut val = execute_on_window(state, target, BridgeCommand::ListCommands)?;
    let custom = state.custom_commands_snapshot();
    if let Some(arr) = val.as_array_mut() {
        for spec in custom {
            arr.push(json!({
                "id": spec.name,
                "name": spec.name,
                "title": spec.description,
                "description": spec.description,
                "group": "app",
                "shortcut": Value::Null,
                "context": Value::Null,
                "source": "extension",
                "risk": spec.risk,
                "paramsSchema": spec.params_schema,
            }));
        }
    }
    Ok(val)
}

/// 尝试在当前连接工作线程直接执行后台网关扩展处理器。
///
/// - 非 `app.` 前缀直接返回 `Some(Err(...))`，与既有 UI Bridge 校验保持一致；
/// - 已注册 `gateway_extension` 且返回 `Some(...)` 时直接产出 JSON 响应（`settledFrames: 0`）；
/// - 返回 `None` 时由调用方回落至 UI 主线程的 `BridgeCommand::CallExtension`。
fn try_call_gateway_extension(
    state: &GatewayState,
    method: &str,
    params: &Value,
) -> Option<Result<Value, String>> {
    if !method.starts_with("app.") {
        return Some(Err(format!(
            "extension method `{method}` must start with `app.`"
        )));
    }
    let cb = state.gateway_extension()?;
    match cb(method, params.clone()) {
        Some(Ok(result)) => Some(Ok(json!({
            "ok": true,
            "result": result,
            "settledFrames": 0
        }))),
        Some(Err(err)) => Some(Err(err)),
        None => None,
    }
}

fn dispatch_window_json<W: Write>(
    stream: &mut W,
    state: &GatewayState,
    target: &WindowTarget,
    command: BridgeCommand,
) {
    match execute_on_window(state, target, command) {
        Ok(val) => write_json(stream, 200, "OK", &val),
        Err(err) => write_json(stream, 400, "Bad Request", &json!({ "error": err })),
    }
}

fn execute_on_window(
    state: &GatewayState,
    target: &WindowTarget,
    command: BridgeCommand,
) -> Result<Value, String> {
    let entry = state.resolve_window(target)?;
    let timeout = match &command {
        BridgeCommand::WaitCondition { timeout_ms, .. } => {
            Duration::from_millis(timeout_ms.saturating_add(1000))
        }
        _ => DEFAULT_BRIDGE_TIMEOUT,
    };
    state.wake();
    let reply = entry.bridge.send_and_wait(command, timeout)?;
    match reply {
        BridgeResponse::Tree(t) => Ok(serde_json::to_value(t).unwrap_or(Value::Null)),
        BridgeResponse::Nodes(n) => Ok(serde_json::to_value(n).unwrap_or(Value::Null)),
        BridgeResponse::Action(a) => Ok(serde_json::to_value(a).unwrap_or(Value::Null)),
        BridgeResponse::Waited { elapsed_ms } => Ok(json!({ "ok": true, "elapsedMs": elapsed_ms })),
        BridgeResponse::Commands(c) => Ok(serde_json::to_value(c).unwrap_or(Value::Null)),
        BridgeResponse::CommandRan { settled_frames } => {
            Ok(json!({ "ok": true, "settledFrames": settled_frames }))
        }
        BridgeResponse::Extension {
            result,
            settled_frames,
        } => Ok(json!({ "ok": true, "result": result, "settledFrames": settled_frames })),
        BridgeResponse::Screenshot(s) => Ok(serde_json::to_value(s).unwrap_or(Value::Null)),
        BridgeResponse::Gesture(g) => Ok(serde_json::to_value(g).unwrap_or(Value::Null)),
        BridgeResponse::DragStatus(d) => Ok(serde_json::to_value(d).unwrap_or(Value::Null)),
        BridgeResponse::DndInject(d) => Ok(serde_json::to_value(d).unwrap_or(Value::Null)),
        BridgeResponse::ClockAdvance(c) => Ok(serde_json::to_value(c).unwrap_or(Value::Null)),
        BridgeResponse::Hover(h) => Ok(serde_json::to_value(h).unwrap_or(Value::Null)),
        BridgeResponse::Cursor(c) => Ok(serde_json::to_value(c).unwrap_or(Value::Null)),
        BridgeResponse::Clipboard(c) => Ok(serde_json::to_value(c).unwrap_or(Value::Null)),
        BridgeResponse::Resize(r) => {
            if let Ok(mut guard) = state.windows.lock() {
                if let Some(win) = guard.get_mut(&entry.summary.id) {
                    win.summary.width = r.physical_size[0].max(1);
                    win.summary.height = r.physical_size[1].max(1);
                }
            }
            Ok(serde_json::to_value(r).unwrap_or(Value::Null))
        }
        BridgeResponse::Key(k) => Ok(serde_json::to_value(k).unwrap_or(Value::Null)),
        BridgeResponse::Inspect(i) => Ok(serde_json::to_value(i).unwrap_or(Value::Null)),
        BridgeResponse::PerfSnapshot(p) => Ok(serde_json::to_value(p).unwrap_or(Value::Null)),
        BridgeResponse::PerfMemory(m) => Ok(serde_json::to_value(*m).unwrap_or(Value::Null)),
        BridgeResponse::PerfVramResources(v) => Ok(serde_json::to_value(*v).unwrap_or(Value::Null)),
        BridgeResponse::PerfRecordStart(r) => Ok(serde_json::to_value(r).unwrap_or(Value::Null)),
        BridgeResponse::PerfRecordStop(r) => Ok(serde_json::to_value(*r).unwrap_or(Value::Null)),
        BridgeResponse::PerfCaptureFrame(c) => Ok(serde_json::to_value(*c).unwrap_or(Value::Null)),
        BridgeResponse::PerfDiff(d) => Ok(serde_json::to_value(*d).unwrap_or(Value::Null)),
        BridgeResponse::DevToolsNavigate(n) => Ok(serde_json::to_value(n).unwrap_or(Value::Null)),
        BridgeResponse::Error(err) => Err(err),
    }
}

/// 处理原生 Model Context Protocol (JSON-RPC 2.0) 请求。
fn handle_mcp_request(body: &[u8], state: &GatewayState) -> Option<Value> {
    let req: Value = match serde_json::from_slice(body) {
        Ok(v) => v,
        Err(err) => {
            return Some(json!({
                "jsonrpc": "2.0",
                "id": Value::Null,
                "error": { "code": -32700, "message": format!("parse error: {err}") }
            }));
        }
    };
    let id = req.get("id").cloned();
    let method = req.get("method").and_then(Value::as_str).unwrap_or("");
    let params = req.get("params").cloned().unwrap_or_else(|| json!({}));

    if id.is_none() || method == "notifications/initialized" {
        return None;
    }
    let id = id.unwrap_or(Value::Null);

    let result = match method {
        "initialize" => Ok(json!({
            "protocolVersion": "2024-11-05",
            "capabilities": { "tools": {} },
            "serverInfo": {
                "name": format!("{}-control-plane", state.app_name),
                "version": env!("CARGO_PKG_VERSION")
            }
        })),
        "ping" => Ok(json!({})),
        "tools/list" => Ok(json!({ "tools": mcp_tools_schema(state) })),
        "tools/call" => {
            let name = params.get("name").and_then(Value::as_str).unwrap_or("");
            let args = params
                .get("arguments")
                .cloned()
                .unwrap_or_else(|| json!({}));
            call_mcp_tool(name, args, state)
        }
        other => Err((-32601, format!("method `{other}` not found"))),
    };

    Some(match result {
        Ok(res) => json!({ "jsonrpc": "2.0", "id": id, "result": res }),
        Err((code, msg)) => json!({
            "jsonrpc": "2.0",
            "id": id,
            "error": { "code": code, "message": msg }
        }),
    })
}

fn mcp_tools_schema(state: &GatewayState) -> Value {
    let mut tools = json!([
        {
            "name": "status",
            "description": "Get control plane status and active window list",
            "inputSchema": { "type": "object", "properties": {} }
        },
        {
            "name": "list_windows",
            "description": "List all windows in the running application",
            "inputSchema": { "type": "object", "properties": {} }
        },
        {
            "name": "get_tree",
            "description": "Read the settled semantic accessibility tree for a window",
            "inputSchema": {
                "type": "object",
                "properties": { "window": { "type": "string", "description": "main, focused, or numeric window id" } }
            }
        },
        {
            "name": "find_nodes",
            "description": "Find semantic nodes matching role, label, or value filters",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "window": { "type": "string" },
                    "role": { "type": "string" },
                    "name": { "type": "string" },
                    "nameContains": { "type": "string" },
                    "value": { "type": "string" }
                }
            }
        },
        {
            "name": "perform_action",
            "description": "Execute a semantic action (click, focus, toggle, setText, setValue, expand, scroll) on a node id",
            "inputSchema": {
                "type": "object",
                "required": ["action"],
                "properties": {
                    "window": { "type": "string" },
                    "settle": { "type": "boolean" },
                    "action": { "type": "object" }
                }
            }
        },
        {
            "name": "wait_condition",
            "description": "Wait for a semantic or settle condition",
            "inputSchema": {
                "type": "object",
                "required": ["condition"],
                "properties": {
                    "window": { "type": "string" },
                    "timeoutMs": { "type": "integer" },
                    "condition": { "type": "object" }
                }
            }
        },
        {
            "name": "list_commands",
            "description": "List registered CommandRegistry commands and active shortcuts",
            "inputSchema": {
                "type": "object",
                "properties": { "window": { "type": "string" } }
            }
        },
        {
            "name": "run_command",
            "description": "Execute a CommandRegistry command by id",
            "inputSchema": {
                "type": "object",
                "required": ["id"],
                "properties": {
                    "window": { "type": "string" },
                    "id": { "type": "string" },
                    "settle": { "type": "boolean" }
                }
            }
        },
        {
            "name": "call_extension",
            "description": "Call a host-registered app.* extension handler",
            "inputSchema": {
                "type": "object",
                "required": ["method"],
                "properties": {
                    "window": { "type": "string" },
                    "method": { "type": "string" },
                    "params": {}
                }
            }
        },
        {
            "name": "screenshot",
            "description": "Capture a PNG frame readback of the target window or Z-ordered virtual desktop composite (preserves transient preview when a gesture is active)",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "window": { "type": "string", "description": "main, focused, or numeric window id" },
                    "desktop": { "type": "boolean", "description": "Capture Z-ordered virtual desktop composite PNG with window bounds metadata" },
                    "scope": { "type": "string", "enum": ["window", "desktop"], "description": "Screenshot scope: single window or virtual desktop composite" }
                }
            }
        },
        {
            "name": "gesture",
            "description": "Execute a staged stateful gesture step (begin, move, hover, modifier, key, wheel, status, commit, cancel)",
            "inputSchema": {
                "type": "object",
                "required": ["action"],
                "properties": {
                    "window": { "type": "string" },
                    "allowRawCoords": { "type": "boolean" },
                    "action": { "type": "object" }
                }
            }
        },
        {
            "name": "dnd_inject",
            "description": "Inject virtual platform drag-and-drop events or system interrupts (headless/test mode only)",
            "inputSchema": {
                "type": "object",
                "required": ["dnd"],
                "properties": {
                    "window": { "type": "string" },
                    "dnd": { "type": "object" }
                }
            }
        },
        {
            "name": "clock_advance",
            "description": "Deterministically advance the virtual test clock by fixed frame steps (headless/test mode only)",
            "inputSchema": {
                "type": "object",
                "required": ["ms"],
                "properties": {
                    "window": { "type": "string" },
                    "ms": { "type": "integer" }
                }
            }
        },
        {
            "name": "drag_status",
            "description": "Read the read-only DragDiagnosticsSnapshot without settling or ending any active gesture",
            "inputSchema": {
                "type": "object",
                "properties": { "window": { "type": "string" } }
            }
        },
        {
            "name": "hover",
            "description": "Move the pointer without pressing any mouse button to inspect hover state and cursor changes",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "window": { "type": "string", "description": "main, focused, or numeric window id" },
                    "node": { "type": "integer", "description": "Semantic node id to hover at center" },
                    "target": { "type": "object", "description": "SemanticAnchorTarget (node, outsideWindow, or rawWindowPoint)" },
                    "allowRawCoords": { "type": "boolean" },
                    "holdMs": { "type": "integer" },
                    "settle": { "type": "boolean" }
                }
            }
        },
        {
            "name": "cursor",
            "description": "Read the current logical cursor kind, pointer coordinates, and hovered node without settling",
            "inputSchema": {
                "type": "object",
                "properties": { "window": { "type": "string" } }
            }
        },
        {
            "name": "clipboard",
            "description": "Read, write, or clear the runtime clipboard (uses in-memory clipboard in headless/test mode)",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "window": { "type": "string" },
                    "op": { "type": "string", "enum": ["read", "get", "write", "set", "clear"] },
                    "text": { "type": "string" }
                }
            }
        },
        {
            "name": "resize",
            "description": "Dynamically resize the logical viewport and optional DPI scale factor",
            "inputSchema": {
                "type": "object",
                "required": ["width", "height"],
                "properties": {
                    "window": { "type": "string" },
                    "width": { "type": "integer", "minimum": 1 },
                    "height": { "type": "integer", "minimum": 1 },
                    "scaleFactor": { "type": "number" },
                    "settle": { "type": "boolean" }
                }
            }
        },
        {
            "name": "key",
            "description": "Inject a standalone keyboard key press and release (e.g. PageDown, Escape, Tab, Enter, a, F5) with optional modifiers without starting a gesture session",
            "inputSchema": {
                "type": "object",
                "required": ["key"],
                "properties": {
                    "window": { "type": "string" },
                    "key": { "type": "string", "description": "Key name such as PageDown, Escape, Tab, Enter, Space, ArrowDown, F5, or single character" },
                    "modifiers": {
                        "type": "object",
                        "properties": {
                            "shift": { "type": "boolean" },
                            "ctrl": { "type": "boolean" },
                            "alt": { "type": "boolean" },
                            "meta": { "type": "boolean" }
                        }
                    },
                    "settle": { "type": "boolean" }
                }
            }
        },
        {
            "name": "inspect",
            "description": "Run the 7 pure headless layout geometry rules on the current frame and return InspectJson with diagnostics and active semantic nodes",
            "inputSchema": {
                "type": "object",
                "properties": { "window": { "type": "string" } }
            }
        },
        {
            "name": "perf_snapshot",
            "description": "Read a read-only performance telemetry snapshot (FPS, work time, GPU timing, RAM/VRAM availability) without triggering settle or redraw",
            "inputSchema": {
                "type": "object",
                "properties": { "window": { "type": "string" } }
            },
            "annotations": {
                "readOnlyHint": true,
                "destructiveHint": false
            }
        },
        {
            "name": "perf_memory",
            "description": "Read cross-platform RAM ledger, GPU VRAM ledger, and on-demand TLSF pool topology bucket projection without triggering settle or redraw",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "window": { "type": "string" },
                    "includeTlsfBuckets": { "type": "integer", "minimum": 0, "maximum": 1024 }
                }
            },
            "annotations": {
                "readOnlyHint": true,
                "destructiveHint": false
            }
        },
        {
            "name": "perf_vram_resources",
            "description": "Read-only L1/L2 GPU VRAM resource inventory, 12-category breakdown, staging breakdown, and hardware budget availability without triggering settle or redraw",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "window": { "type": "string" },
                    "category": { "type": "string" },
                    "includeSubItems": { "type": "boolean" },
                    "resourceId": { "type": "integer", "minimum": 0 },
                    "offset": { "type": "integer", "minimum": 0 },
                    "limit": { "type": "integer", "minimum": 0, "maximum": 1000 }
                }
            },
            "annotations": {
                "readOnlyHint": true,
                "destructiveHint": false
            }
        },
        {
            "name": "perf_record_start",
            "description": "Start a non-blocking two-stage performance recording session and activate the ControlPlane telemetry consumer",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "window": { "type": "string" },
                    "label": { "type": "string" }
                }
            },
            "annotations": {
                "readOnlyHint": false,
                "destructiveHint": false
            }
        },
        {
            "name": "perf_record_stop",
            "description": "Stop the active performance recording session and return the structured PerformanceRecordingSummary",
            "inputSchema": {
                "type": "object",
                "properties": { "window": { "type": "string" } }
            },
            "annotations": {
                "readOnlyHint": false,
                "destructiveHint": false
            }
        },
        {
            "name": "perf_capture_frame",
            "description": "Capture a deterministic CPU-side FrameCaptureSnapshot from the frozen host scene or queue a capture for the next frame",
            "inputSchema": {
                "type": "object",
                "properties": { "window": { "type": "string" } }
            },
            "annotations": {
                "readOnlyHint": false,
                "destructiveHint": false
            }
        },
        {
            "name": "perf_diff",
            "description": "Save a named performance baseline or compute a deterministic PerformanceDiffReport against a saved baseline",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "window": { "type": "string" },
                    "baselineName": { "type": "string" },
                    "saveCurrentAs": { "type": "string" },
                    "action": {
                        "type": "object",
                        "properties": {
                            "kind": { "type": "string", "enum": ["saveBaseline", "compareBaseline"] },
                            "name": { "type": "string" }
                        },
                        "required": ["kind", "name"]
                    }
                }
            },
            "annotations": {
                "readOnlyHint": false,
                "destructiveHint": false
            }
        },
        {
            "name": "devtools_navigate",
            "description": "Control DevTools open state, top-level panel, performance sub-view, and optional node or primitive highlighting",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "window": { "type": "string" },
                    "open": { "type": "boolean" },
                    "panel": { "type": "string", "enum": ["elements", "console", "performance", "vram"] },
                    "perfView": { "type": "string", "enum": ["timeline", "memoryVram", "frameCapture"] },
                    "highlightNodeKey": { "type": "integer" },
                    "highlightPrimitive": { "type": "integer" }
                }
            },
            "annotations": {
                "readOnlyHint": false,
                "destructiveHint": false
            }
        },
        {
            "name": "console_read",
            "description": "Read captured console logs (stdout, stderr, log, tracing) non-blockingly without disturbing idle rendering",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "sinceSeq": { "type": "integer" },
                    "limit": { "type": "integer" },
                    "minLevel": { "type": "string", "enum": ["trace", "debug", "info", "warn", "error"] },
                    "source": { "type": "string", "enum": ["stdout", "stderr", "log", "tracing"] },
                    "search": { "type": "string" },
                    "includeAnsi": { "type": "boolean" }
                }
            },
            "annotations": {
                "readOnlyHint": true,
                "destructiveHint": false
            }
        },
        {
            "name": "console_clear",
            "description": "Clear the in-memory captured console log ring buffer",
            "inputSchema": { "type": "object", "properties": {} },
            "annotations": {
                "readOnlyHint": false,
                "destructiveHint": false
            }
        },
        {
            "name": "export_repro",
            "description": "Export recorded control plane actions as a minimal reproduction bundle",
            "inputSchema": { "type": "object", "properties": {} }
        }
    ]);
    let custom = state.custom_commands_snapshot();
    if let Some(arr) = tools.as_array_mut() {
        for spec in custom {
            let input_schema = if spec.params_schema.is_object() {
                spec.params_schema
            } else {
                json!({ "type": "object", "properties": {} })
            };
            arr.push(json!({
                "name": spec.name,
                "description": format!("[risk: {}] {}", spec.risk.as_str(), spec.description),
                "inputSchema": input_schema,
                "annotations": {
                    "readOnlyHint": spec.risk == CommandRisk::ReadOnly,
                    "destructiveHint": spec.risk == CommandRisk::Destructive,
                }
            }));
        }
    }
    tools
}

fn call_mcp_tool(name: &str, args: Value, state: &GatewayState) -> Result<Value, (i32, String)> {
    let target = extract_window_target(&args, None).map_err(|e| (-32602, e))?;
    match name {
        "status" => {
            let status = ControlStatus {
                pid: std::process::id(),
                app_name: state.app_name.clone(),
                addr: state.addr.map(|a| a.to_string()).unwrap_or_default(),
                ipc_endpoint: state.ipc_endpoint.clone(),
                headless: state.headless,
                offscreen: state.offscreen,
                no_auth: state.token.is_none(),
                windows: state.windows_snapshot(),
                uptime_ms: state.started_at.elapsed().as_millis() as u64,
            };
            let text = serde_json::to_string_pretty(&status).unwrap_or_default();
            Ok(json!({ "content": [{ "type": "text", "text": text }] }))
        }
        "list_windows" => {
            let text = serde_json::to_string_pretty(&state.windows_snapshot()).unwrap_or_default();
            Ok(json!({ "content": [{ "type": "text", "text": text }] }))
        }
        "get_tree" => mcp_window_call(state, &target, BridgeCommand::QueryTree),
        "find_nodes" => {
            let query: NodeQuerySpec = serde_json::from_value(args)
                .map_err(|e| (-32602, format!("invalid query: {e}")))?;
            mcp_window_call(state, &target, BridgeCommand::FindNodes { query })
        }
        "perform_action" => {
            let settle = args.get("settle").and_then(Value::as_bool).unwrap_or(true);
            let action_val = args.get("action").cloned().unwrap_or(args);
            let action: SemanticActionSpec = serde_json::from_value(action_val)
                .map_err(|e| (-32602, format!("invalid action: {e}")))?;
            mcp_window_call(
                state,
                &target,
                BridgeCommand::PerformAction {
                    action,
                    settle,
                    include_tree: true,
                },
            )
        }
        "wait_condition" => {
            let timeout_ms = args
                .get("timeoutMs")
                .and_then(Value::as_u64)
                .unwrap_or(5000);
            let cond_val = args.get("condition").cloned().unwrap_or(args);
            let condition: WaitConditionSpec = serde_json::from_value(cond_val)
                .map_err(|e| (-32602, format!("invalid condition: {e}")))?;
            mcp_window_call(
                state,
                &target,
                BridgeCommand::WaitCondition {
                    condition,
                    timeout_ms,
                },
            )
        }
        "list_commands" => match list_commands_with_custom(state, &target) {
            Ok(val) => {
                let text = serde_json::to_string_pretty(&val).unwrap_or_default();
                Ok(json!({ "content": [{ "type": "text", "text": text }] }))
            }
            Err(err) => Ok(json!({
                "isError": true,
                "content": [{ "type": "text", "text": err }]
            })),
        },
        "run_command" => {
            let id = args
                .get("id")
                .and_then(Value::as_str)
                .map(str::to_owned)
                .ok_or_else(|| (-32602, "missing `id`".to_owned()))?;
            let settle = args.get("settle").and_then(Value::as_bool).unwrap_or(true);
            mcp_window_call(state, &target, BridgeCommand::RunCommand { id, settle })
        }
        "call_extension" => {
            let method = args
                .get("method")
                .and_then(Value::as_str)
                .map(str::to_owned)
                .ok_or_else(|| (-32602, "missing `method`".to_owned()))?;
            let params = args.get("params").cloned().unwrap_or(Value::Null);
            let settle = args.get("settle").and_then(Value::as_bool).unwrap_or(true);
            if let Some(outcome) = try_call_gateway_extension(state, &method, &params) {
                return Ok(mcp_json_outcome(outcome));
            }
            mcp_window_call(
                state,
                &target,
                BridgeCommand::CallExtension {
                    method,
                    params,
                    settle,
                },
            )
        }
        "screenshot" => {
            let scope = extract_screenshot_scope(&args, "").map_err(|e| (-32602, e))?;
            let shot = execute_screenshot(state, &target, scope).map_err(|e| (-32000, e))?;
            let mut content = vec![json!({
                "type": "image",
                "data": shot.base64,
                "mimeType": "image/png"
            })];
            if let Some(ref meta) = shot.desktop_metadata {
                let text = serde_json::to_string_pretty(meta).unwrap_or_default();
                content.push(json!({
                    "type": "text",
                    "text": text
                }));
            }
            Ok(json!({ "content": content }))
        }
        "gesture" => {
            let allow_raw_coords = args
                .get("allowRawCoords")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let action_val = args.get("action").cloned().unwrap_or(args);
            let action: StagedGestureAction = serde_json::from_value(action_val)
                .map_err(|e| (-32602, format!("invalid gesture action: {e}")))?;
            mcp_window_call(
                state,
                &target,
                BridgeCommand::Gesture {
                    action,
                    allow_raw_coords,
                },
            )
        }
        "dnd_inject" => {
            if !state.test_injectors_enabled() {
                return Err((
                    -32003,
                    format!(
                        "{TEST_INJECTORS_DISABLED_CODE}: dnd_inject is disabled in release GUI mode"
                    ),
                ));
            }
            let dnd_val = args.get("dnd").cloned().unwrap_or(args);
            let spec: DndInjectSpec = serde_json::from_value(dnd_val)
                .map_err(|e| (-32602, format!("invalid dnd payload: {e}")))?;
            mcp_window_call(state, &target, BridgeCommand::DndInject { spec })
        }
        "clock_advance" => {
            if !state.test_injectors_enabled() {
                return Err((
                    -32003,
                    format!(
                        "{TEST_INJECTORS_DISABLED_CODE}: clock_advance is disabled in release GUI mode"
                    ),
                ));
            }
            let ms = args
                .get("ms")
                .and_then(Value::as_u64)
                .ok_or_else(|| (-32602, "missing integer `ms`".to_owned()))?;
            mcp_window_call(state, &target, BridgeCommand::ClockAdvance { ms })
        }
        "drag_status" => mcp_window_call(state, &target, BridgeCommand::DragStatus),
        "hover" => {
            let request: HoverRequest = serde_json::from_value(args)
                .map_err(|e| (-32602, format!("invalid hover request: {e}")))?;
            mcp_window_call(state, &target, BridgeCommand::Hover { request })
        }
        "cursor" => mcp_window_call(state, &target, BridgeCommand::Cursor),
        "clipboard" => {
            let request = parse_clipboard_request(args)
                .map_err(|e| (-32602, format!("invalid clipboard request: {e}")))?;
            mcp_window_call(state, &target, BridgeCommand::Clipboard { request })
        }
        "resize" => {
            let request: ResizeRequest = serde_json::from_value(args)
                .map_err(|e| (-32602, format!("invalid resize request: {e}")))?;
            mcp_window_call(state, &target, BridgeCommand::Resize { request })
        }
        "key" => {
            let request: KeyRequest = serde_json::from_value(args)
                .map_err(|e| (-32602, format!("invalid key request: {e}")))?;
            mcp_window_call(state, &target, BridgeCommand::Key { request })
        }
        "inspect" => mcp_window_call(state, &target, BridgeCommand::Inspect),
        "perf_snapshot" => mcp_window_call(state, &target, BridgeCommand::PerfSnapshot),
        "perf_memory" => {
            let include_tlsf_buckets = match args
                .get("includeTlsfBuckets")
                .or_else(|| args.get("buckets"))
            {
                None | Some(Value::Null) => None,
                Some(raw) => Some(
                    raw.as_u64()
                        .and_then(|v| usize::try_from(v).ok())
                        .ok_or_else(|| {
                            (
                                -32602,
                                "invalid `includeTlsfBuckets`: expected non-negative integer"
                                    .to_owned(),
                            )
                        })?,
                ),
            };
            mcp_window_call(
                state,
                &target,
                BridgeCommand::PerfMemory {
                    include_tlsf_buckets,
                },
            )
        }
        "perf_vram_resources" => {
            let query: PerfVramResourcesQuery = serde_json::from_value(args)
                .map_err(|e| (-32602, format!("invalid perf vram resources query: {e}")))?;
            mcp_window_call(state, &target, BridgeCommand::PerfVramResources(query))
        }
        "perf_record_start" => {
            let request: PerfRecordStartRequest = serde_json::from_value(args)
                .map_err(|e| (-32602, format!("invalid perf record start request: {e}")))?;
            mcp_window_call(
                state,
                &target,
                BridgeCommand::PerfRecordStart {
                    label: request.label,
                },
            )
        }
        "perf_record_stop" => mcp_window_call(state, &target, BridgeCommand::PerfRecordStop),
        "perf_capture_frame" => mcp_window_call(state, &target, BridgeCommand::PerfCaptureFrame),
        "perf_diff" => {
            let request: PerfDiffRequest = serde_json::from_value(args)
                .map_err(|e| (-32602, format!("invalid perf diff request: {e}")))?;
            mcp_window_call(state, &target, BridgeCommand::PerfDiff(request))
        }
        "console_read" => {
            let request: ConsoleQueryRequest = serde_json::from_value(args)
                .map_err(|e| (-32602, format!("invalid console read request: {e}")))?;
            let min_level = request
                .min_level
                .as_deref()
                .and_then(crate::console_capture::ConsoleLevel::from_str_loose);
            let source = request
                .source
                .as_deref()
                .and_then(crate::console_capture::ConsoleSource::from_str_loose);
            let (raw_entries, stats) = crate::console_capture::ConsoleLogStore::global()
                .query_entries(
                    request.since_seq,
                    request.limit,
                    min_level,
                    source,
                    request.search.as_deref(),
                );
            let entries = raw_entries
                .into_iter()
                .map(|e| ConsoleEntryJson {
                    seq: e.seq,
                    timestamp_ms: e.timestamp_ms,
                    source: e.source.as_str().to_owned(),
                    level: e.level.as_str().to_owned(),
                    target: e.target.clone(),
                    text: if request.include_ansi {
                        e.raw_text.clone()
                    } else {
                        e.plain_text.clone()
                    },
                })
                .collect();
            let resp = ConsoleQueryResponse { entries, stats };
            let text = serde_json::to_string_pretty(&resp).unwrap_or_default();
            Ok(json!({ "content": [{ "type": "text", "text": text }] }))
        }
        "console_clear" => {
            crate::console_capture::ConsoleLogStore::global().clear();
            let text =
                serde_json::to_string_pretty(&json!({ "cleared": true })).unwrap_or_default();
            Ok(json!({ "content": [{ "type": "text", "text": text }] }))
        }
        "devtools_navigate" => {
            let request: DevToolsNavigateRequest = serde_json::from_value(args)
                .map_err(|e| (-32602, format!("invalid devtools navigate request: {e}")))?;
            mcp_window_call(state, &target, BridgeCommand::DevToolsNavigate(request))
        }
        "export_repro" => {
            let steps = state
                .repro_steps
                .lock()
                .expect("repro lock poisoned")
                .clone();
            let bundle = ReproBundle {
                app_name: state.app_name.clone(),
                steps,
            };
            let text = serde_json::to_string_pretty(&bundle).unwrap_or_default();
            Ok(json!({ "content": [{ "type": "text", "text": text }] }))
        }
        other => {
            let custom_spec = state
                .custom_commands_snapshot()
                .into_iter()
                .find(|spec| spec.name == other);
            if let Some(spec) = custom_spec {
                let has_settle_prop = schema_declares_property(&spec.params_schema, "settle");
                let has_window_prop = schema_declares_property(&spec.params_schema, "window");
                let has_params_prop = schema_declares_property(&spec.params_schema, "params");
                let settle = if has_settle_prop {
                    true
                } else {
                    args.get("settle").and_then(Value::as_bool).unwrap_or(true)
                };
                let is_envelope_only = args.as_object().is_some_and(|map| {
                    map.contains_key("params")
                        && map
                            .keys()
                            .all(|k| k == "params" || k == "window" || k == "settle")
                });
                let params = if !has_params_prop && is_envelope_only {
                    args.get("params").cloned().unwrap_or(Value::Null)
                } else {
                    let mut obj = args;
                    if let Some(map) = obj.as_object_mut() {
                        if !has_window_prop {
                            map.remove("window");
                        }
                        if !has_settle_prop {
                            map.remove("settle");
                        }
                    }
                    obj
                };
                if let Some(outcome) = try_call_gateway_extension(state, other, &params) {
                    return Ok(mcp_json_outcome(outcome));
                }
                mcp_window_call(
                    state,
                    &target,
                    BridgeCommand::CallExtension {
                        method: other.to_owned(),
                        params,
                        settle,
                    },
                )
            } else {
                Err((-32601, format!("unknown tool `{other}`")))
            }
        }
    }
}

fn schema_declares_property(schema: &Value, key: &str) -> bool {
    schema
        .get("properties")
        .and_then(Value::as_object)
        .is_some_and(|props| props.contains_key(key))
}

fn mcp_json_outcome(outcome: Result<Value, String>) -> Value {
    match outcome {
        Ok(val) => {
            let text = serde_json::to_string_pretty(&val).unwrap_or_default();
            json!({ "content": [{ "type": "text", "text": text }] })
        }
        Err(err) => json!({
            "isError": true,
            "content": [{ "type": "text", "text": err }]
        }),
    }
}

fn mcp_window_call(
    state: &GatewayState,
    target: &WindowTarget,
    command: BridgeCommand,
) -> Result<Value, (i32, String)> {
    Ok(mcp_json_outcome(execute_on_window(state, target, command)))
}

fn parse_clipboard_request(body: Value) -> Result<ClipboardRequest, String> {
    if body.get("op").is_none() {
        if let Some(text) = body.get("text").and_then(Value::as_str) {
            return Ok(ClipboardRequest::Write {
                text: text.to_owned(),
            });
        }
        return Ok(ClipboardRequest::Read);
    }
    serde_json::from_value(body).map_err(|e| e.to_string())
}

fn parse_json_body(bytes: &[u8]) -> Result<Value, String> {
    if bytes.is_empty() {
        return Ok(json!({}));
    }
    serde_json::from_slice(bytes).map_err(|e| format!("invalid JSON body: {e}"))
}

fn parse_query_param(query: &str, key: &str) -> Option<String> {
    for pair in query.split('&') {
        if let Some((k, v)) = pair.split_once('=') {
            if k == key {
                return Some(percent_decode_query(v));
            }
        }
    }
    None
}

fn percent_decode_query(raw: &str) -> String {
    let bytes = raw.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut idx = 0usize;
    while idx < bytes.len() {
        match bytes[idx] {
            b'%' if idx + 2 < bytes.len() => {
                let hi = (bytes[idx + 1] as char).to_digit(16);
                let lo = (bytes[idx + 2] as char).to_digit(16);
                if let (Some(h), Some(l)) = (hi, lo) {
                    out.push(((h << 4) | l) as u8);
                    idx += 3;
                    continue;
                }
                out.push(b'%');
                idx += 1;
            }
            b'+' => {
                out.push(b' ');
                idx += 1;
            }
            b => {
                out.push(b);
                idx += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn extract_window_target(body: &Value, query_window: Option<&str>) -> Result<WindowTarget, String> {
    if let Some(raw) = query_window {
        return WindowTarget::parse(raw);
    }
    if let Some(val) = body.get("window") {
        if let Some(s) = val.as_str() {
            return WindowTarget::parse(s);
        }
        if let Some(id) = val.as_u64() {
            return Ok(WindowTarget::Id(id));
        }
    }
    Ok(WindowTarget::Main)
}

fn parse_query_bool(raw: &str) -> Result<bool, String> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "true" | "1" | "yes" => Ok(true),
        "false" | "0" | "no" => Ok(false),
        other => Err(format!(
            "invalid boolean query parameter `{other}` (expected `true` or `false`)"
        )),
    }
}

fn extract_screenshot_scope(body: &Value, query_str: &str) -> Result<ScreenshotScope, String> {
    if let Some(raw_scope) = parse_query_param(query_str, "scope") {
        return ScreenshotScope::parse(&raw_scope);
    }
    if let Some(raw_desktop) = parse_query_param(query_str, "desktop") {
        return Ok(if parse_query_bool(&raw_desktop)? {
            ScreenshotScope::Desktop
        } else {
            ScreenshotScope::Window
        });
    }
    if let Some(scope_val) = body.get("scope").and_then(Value::as_str) {
        return ScreenshotScope::parse(scope_val);
    }
    if let Some(desktop_val) = body.get("desktop").and_then(Value::as_bool) {
        return Ok(if desktop_val {
            ScreenshotScope::Desktop
        } else {
            ScreenshotScope::Window
        });
    }
    Ok(ScreenshotScope::Window)
}

fn execute_screenshot(
    state: &GatewayState,
    target: &WindowTarget,
    scope: ScreenshotScope,
) -> Result<DesktopScreenshotResult, String> {
    match scope {
        ScreenshotScope::Window => {
            let val = execute_on_window(state, target, BridgeCommand::Screenshot)?;
            let single: ScreenshotResult = serde_json::from_value(val)
                .map_err(|e| format!("invalid screenshot response: {e}"))?;
            Ok(single.into_scoped())
        }
        ScreenshotScope::Desktop => {
            let desktop_cb = state.desktop_screenshot.lock().ok().and_then(|g| g.clone());
            if let Some(cb) = desktop_cb {
                state.wake();
                let (width, height, rgba, metadata) = cb()?;
                let png_bytes = encode_rgba_png(width, height, &rgba)?;
                return Ok(DesktopScreenshotResult {
                    scope: ScreenshotScope::Desktop.as_str().to_owned(),
                    window_id: 0,
                    width,
                    height,
                    format: "png".to_owned(),
                    base64: encode_base64(&png_bytes),
                    desktop_metadata: Some(metadata),
                });
            }

            // 未注册多窗合成回调时，回退至主窗帧回读并生成单窗虚拟桌面元数据。
            let val = execute_on_window(state, &WindowTarget::Main, BridgeCommand::Screenshot)?;
            let single: ScreenshotResult = serde_json::from_value(val)
                .map_err(|e| format!("invalid screenshot response: {e}"))?;
            let windows_snap = state.windows_snapshot();
            let main_title = windows_snap
                .iter()
                .find(|w| w.id == single.window_id)
                .map(|w| w.title.clone())
                .unwrap_or_else(|| "Main".to_owned());
            let metadata = DesktopCompositeMetadata {
                canvas_width: single.width,
                canvas_height: single.height,
                origin_x: 0,
                origin_y: 0,
                windows: vec![DesktopWindowCompositeEntry {
                    id: single.window_id,
                    title: main_title,
                    role: "standard".to_owned(),
                    purpose: "main".to_owned(),
                    bounds: [0, 0, single.width as i32, single.height as i32],
                    canvas_rect: [0, 0, single.width, single.height],
                    visible: true,
                    z_index: 0,
                }],
            };
            Ok(DesktopScreenshotResult {
                scope: ScreenshotScope::Desktop.as_str().to_owned(),
                window_id: single.window_id,
                width: single.width,
                height: single.height,
                format: single.format,
                base64: single.base64,
                desktop_metadata: Some(metadata),
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::net::SocketAddr;
    use std::sync::atomic::AtomicBool;
    use std::sync::{Arc, Mutex, RwLock};
    use std::time::Instant;

    use super::{GatewayState, mcp_tools_schema};

    fn dummy_gateway_state() -> GatewayState {
        GatewayState {
            app_name: "test-app".to_owned(),
            addr: Some(SocketAddr::from(([127, 0, 0, 1], 0))),
            ipc_endpoint: None,
            token: None,
            headless: true,
            offscreen: false,
            allow_test_injectors: true,
            started_at: Instant::now(),
            windows: Mutex::new(HashMap::new()),
            waker: Mutex::new(None),
            desktop_screenshot: Mutex::new(None),
            gateway_extension: RwLock::new(None),
            custom_commands: Arc::new(RwLock::new(Vec::new())),
            repro_steps: Mutex::new(Vec::new()),
            shutdown: AtomicBool::new(false),
        }
    }

    #[test]
    fn mcp_tools_schema_exposes_perf_and_devtools_tools_with_hints() {
        let state = dummy_gateway_state();
        let tools = mcp_tools_schema(&state);
        let arr = tools.as_array().expect("mcp tools schema must be array");

        let expected = [
            ("perf_snapshot", true),
            ("perf_memory", true),
            ("perf_vram_resources", true),
            ("perf_record_start", false),
            ("perf_record_stop", false),
            ("perf_capture_frame", false),
            ("perf_diff", false),
            ("devtools_navigate", false),
        ];

        for (name, expect_read_only) in expected {
            let tool = arr
                .iter()
                .find(|entry| entry.get("name").and_then(serde_json::Value::as_str) == Some(name))
                .unwrap_or_else(|| panic!("missing MCP tool `{name}`"));
            let ann = tool
                .get("annotations")
                .unwrap_or_else(|| panic!("missing annotations for MCP tool `{name}`"));
            assert_eq!(
                ann.get("readOnlyHint").and_then(serde_json::Value::as_bool),
                Some(expect_read_only),
                "unexpected readOnlyHint for `{name}`"
            );
            assert_eq!(
                ann.get("destructiveHint")
                    .and_then(serde_json::Value::as_bool),
                Some(false),
                "unexpected destructiveHint for `{name}`"
            );
        }
    }
}
