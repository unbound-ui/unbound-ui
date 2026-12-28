use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpListener};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use unbound_mcp::{
    McpDispatcher, McpPolicyStore, McpToolRegistry, constant_time_eq, is_valid_ipc_host,
};

use crate::capability::{
    CapabilityError, CapabilityHandler, CapabilityRegistry, CapabilityResult, CapabilitySpec,
    ExecutionMode, InvocationActor, InvocationContext,
};
use crate::gesture::StagedGestureAction;
use crate::testing::{DesktopCompositeMetadata, DesktopWindowCompositeEntry};

use super::bridge::{
    BridgeCommand, BridgeResponse, ControlBridge, DEFAULT_BRIDGE_TIMEOUT, encode_rgba_png,
};
use super::ipc::IpcListener;
use super::jobs::{CancellationToken, JobManager, JobProgressReporter};
use super::mcp_provider::parse_clipboard_request;
use super::protocol::{
    ClipboardRequest, ConsoleEntryJson, ConsoleQueryResponse, ControlCommandSpec, ControlStatus,
    DesktopScreenshotResult, DevToolsNavigateRequest, DndInjectSpec, HoverRequest, KeyRequest,
    NodeQuerySpec, PerfDiffRequest, PerfRecordStartRequest, PerfVramResourcesQuery, ReproBundle,
    ReproStep, ResizeRequest, ScreenshotResult, ScreenshotScope, SemanticActionSpec,
    TEST_INJECTORS_DISABLED_CODE, WaitConditionSpec, WindowSummary, WindowTarget, encode_base64,
};
use super::render_protocol::{
    ERR_CODE_PNG_PATH_DISABLED_CROSS_DEVICE, RenderCaptureApiRequest, RenderDiffCapturesRequest,
    RenderErrorPayload, RenderInspectEventRequest, RenderListEventsRequest,
    RenderPixelHistoryRequest, RenderReadbackFormat, RenderReadbackTargetRequest,
    RenderSetDiagnosticModeRequest,
};

pub type DesktopScreenshotCallback =
    Arc<dyn Fn() -> Result<(u32, u32, Vec<u8>, DesktopCompositeMetadata), String> + Send + Sync>;

pub type GatewayExtensionCallback = Arc<
    dyn Fn(&str, serde_json::Value) -> Option<Result<serde_json::Value, String>>
        + Send
        + Sync
        + 'static,
>;

pub type AsyncCapabilityHandler = Arc<
    dyn Fn(&InvocationContext, Value, CancellationToken, JobProgressReporter) -> CapabilityResult
        + Send
        + Sync
        + 'static,
>;

#[derive(Clone)]
pub(crate) enum RegisteredCapabilityHandler {
    Sync(Arc<dyn CapabilityHandler>),
    Async(AsyncCapabilityHandler),
}

#[derive(Clone)]
pub(crate) struct GatewayWindowEntry {
    pub(crate) summary: WindowSummary,
    pub(crate) bridge: ControlBridge,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TransportPeer {
    Tcp(u16),
    LocalIpc,
}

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
    pub(crate) capability_registry: RwLock<CapabilityRegistry>,
    pub(crate) capability_handlers: RwLock<HashMap<String, RegisteredCapabilityHandler>>,
    pub(crate) job_manager: JobManager,
    pub(crate) next_invocation_id: AtomicU64,
    pub(crate) repro_steps: Mutex<Vec<ReproStep>>,
    pub(crate) mcp_registry: Arc<McpToolRegistry>,
    pub(crate) mcp_policy: McpPolicyStore,
    pub(crate) mcp_dispatcher: Arc<McpDispatcher>,
    pub(crate) capture_window_index: Mutex<HashMap<u64, u64>>,
    pub(crate) undocked_devtools_hosts: Mutex<HashMap<u64, u64>>,
    pub(crate) last_focused_window: Mutex<Option<u64>>,
    pub(crate) cross_device_http: AtomicBool,
    pub(crate) shutdown: AtomicBool,
}

impl GatewayState {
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

    pub(crate) fn init_builtin_jobs(
        registry: &mut CapabilityRegistry,
        handlers: &mut HashMap<String, RegisteredCapabilityHandler>,
        job_manager: &JobManager,
    ) {
        let _ = job_manager.register_builtin_capabilities(registry);
        for (name, handler) in job_manager.builtin_handlers() {
            handlers.insert(name.to_owned(), RegisteredCapabilityHandler::Sync(handler));
        }
    }

    pub(crate) fn custom_commands_snapshot(&self) -> Vec<ControlCommandSpec> {
        self.custom_commands
            .read()
            .map(|g| g.clone())
            .unwrap_or_default()
    }

    pub(crate) fn capability_specs_snapshot(&self) -> Vec<CapabilitySpec> {
        self.capability_registry
            .read()
            .map(|reg| reg.list().into_iter().cloned().collect())
            .unwrap_or_default()
    }

    pub(crate) fn mcp_capability_entries(&self) -> Vec<(String, CapabilitySpec)> {
        self.capability_registry
            .read()
            .map(|reg| {
                reg.mcp_tool_entries()
                    .into_iter()
                    .map(|(mcp_name, spec)| (mcp_name, spec.clone()))
                    .collect()
            })
            .unwrap_or_default()
    }

    pub(crate) fn resolve_capability(&self, name: &str) -> Option<CapabilitySpec> {
        self.capability_registry
            .read()
            .ok()
            .and_then(|reg| reg.get(name).cloned())
    }

    pub(crate) fn resolve_capability_for_mcp(&self, name: &str) -> Option<CapabilitySpec> {
        self.capability_registry.read().ok().and_then(|reg| {
            reg.get_by_mcp_name(name)
                .or_else(|| reg.get(name))
                .filter(|spec| spec.exposure.mcp)
                .cloned()
        })
    }

    pub(crate) fn resolve_mcp_tool_alias(&self, name: &str) -> Option<String> {
        self.resolve_capability_for_mcp(name)
            .map(|spec| spec.mcp_tool_name())
    }

    pub(crate) fn next_invocation_context(
        &self,
        actor: InvocationActor,
        expected_revision: Option<u64>,
    ) -> InvocationContext {
        let seq = self.next_invocation_id.fetch_add(1, Ordering::Relaxed) + 1;
        let ctx = InvocationContext::new(actor, format!("inv-{seq}"));
        match expected_revision {
            Some(rev) => ctx.with_expected_revision(rev),
            None => ctx,
        }
    }

    pub(crate) fn windows_snapshot(&self) -> Vec<WindowSummary> {
        let guard = self
            .windows
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut list: Vec<WindowSummary> = guard.values().map(|e| e.summary.clone()).collect();
        list.sort_by_key(|w| (!w.is_main, w.id));
        list
    }

    pub(crate) fn resolve_window(
        &self,
        target: &WindowTarget,
    ) -> Result<GatewayWindowEntry, String> {
        let guard = self
            .windows
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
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

    pub(crate) fn is_cross_device_http(&self) -> bool {
        self.cross_device_http.load(Ordering::Relaxed)
    }

    pub(crate) fn record_capture_window(&self, capture_id: u64, window_id: u64) {
        if let Ok(mut guard) = self.capture_window_index.lock() {
            guard.insert(capture_id, window_id);
        }
    }

    pub(crate) fn forget_window_captures(&self, window_id: u64) {
        if let Ok(mut guard) = self.capture_window_index.lock() {
            guard.retain(|_, &mut owner| owner != window_id);
        }
    }

    pub(crate) fn resolve_render_window(
        &self,
        target: &WindowTarget,
    ) -> Result<GatewayWindowEntry, String> {
        if matches!(target, WindowTarget::Focused) {
            let focused_id = self
                .last_focused_window
                .lock()
                .ok()
                .and_then(|g| *g)
                .or_else(|| {
                    self.windows.lock().ok().and_then(|g| {
                        g.values()
                            .find(|w| w.summary.is_focused)
                            .map(|w| w.summary.id)
                    })
                });
            if let Some(fid) = focused_id {
                let host_id = self
                    .undocked_devtools_hosts
                    .lock()
                    .ok()
                    .and_then(|g| g.get(&fid).copied());
                if let Some(hid) = host_id {
                    return self.resolve_window(&WindowTarget::Id(hid));
                }
            }
        }
        self.resolve_window(target)
    }

    pub(crate) fn lookup_capture_owner(&self, capture_id: u64) -> Option<u64> {
        if let Ok(guard) = self.capture_window_index.lock()
            && let Some(&owner) = guard.get(&capture_id)
        {
            return Some(owner);
        }
        let entries: Vec<GatewayWindowEntry> = self
            .windows
            .lock()
            .ok()
            .map(|g| g.values().cloned().collect())
            .unwrap_or_default();
        for entry in entries {
            self.wake();
            if let Ok(BridgeResponse::RenderHasCapture(true)) = entry.bridge.send_and_wait(
                BridgeCommand::RenderHasCapture { capture_id },
                DEFAULT_BRIDGE_TIMEOUT,
            ) {
                self.record_capture_window(capture_id, entry.summary.id);
                return Some(entry.summary.id);
            }
        }
        None
    }

    pub(crate) fn resolve_capture_window(
        &self,
        explicit_window: Option<&WindowTarget>,
        capture_id: u64,
    ) -> Result<GatewayWindowEntry, Box<RenderErrorPayload>> {
        let owner = self.lookup_capture_owner(capture_id);
        match explicit_window {
            Some(target) => {
                let requested = self
                    .resolve_render_window(target)
                    .map_err(|err| Box::new(RenderErrorPayload::new("WINDOW_NOT_FOUND", err)))?;
                if let Some(owner_id) = owner
                    && owner_id != requested.summary.id
                {
                    return Err(Box::new(RenderErrorPayload::capture_window_mismatch(
                        capture_id,
                        owner_id,
                        requested.summary.id,
                    )));
                }
                Ok(requested)
            }
            None => {
                if let Some(owner_id) = owner {
                    self.resolve_window(&WindowTarget::Id(owner_id))
                        .map_err(|_| {
                            Box::new(RenderErrorPayload::capture_expired(
                                Some(owner_id),
                                capture_id,
                                Vec::new(),
                            ))
                        })
                } else {
                    self.resolve_render_window(&WindowTarget::Focused)
                        .map_err(|err| Box::new(RenderErrorPayload::new("WINDOW_NOT_FOUND", err)))
                }
            }
        }
    }

    pub(crate) fn resolve_diff_window(
        &self,
        explicit_window: Option<&WindowTarget>,
        capture_a: u64,
        capture_b: u64,
    ) -> Result<GatewayWindowEntry, Box<RenderErrorPayload>> {
        let entry = self.resolve_capture_window(explicit_window, capture_a)?;
        if let Some(owner_b) = self.lookup_capture_owner(capture_b)
            && owner_b != entry.summary.id
        {
            return Err(Box::new(RenderErrorPayload::capture_window_mismatch(
                capture_b,
                owner_b,
                entry.summary.id,
            )));
        }
        Ok(entry)
    }

    pub(crate) fn execute_render_command(
        &self,
        entry: &GatewayWindowEntry,
        command: BridgeCommand,
    ) -> Result<Value, Box<RenderErrorPayload>> {
        self.wake();
        let reply = entry
            .bridge
            .send_and_wait(command, DEFAULT_BRIDGE_TIMEOUT)
            .map_err(|err| Box::new(RenderErrorPayload::new("BRIDGE_ERROR", err)))?;
        match reply {
            BridgeResponse::RenderCapturePending {
                rx,
                window_id,
                timeout_ms,
            } => {
                let cap_id = match rx.recv_timeout(Duration::from_millis(timeout_ms)) {
                    Ok(Ok(id)) => id,
                    Ok(Err(err)) => {
                        return Err(Box::new(RenderErrorPayload::from_store_error(
                            Some(window_id),
                            &err,
                        )));
                    }
                    Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                        return Err(Box::new(RenderErrorPayload::new(
                            super::render_protocol::ERR_CODE_CAPTURE_TIMEOUT,
                            format!("render capture timed out after {timeout_ms}ms"),
                        )));
                    }
                    Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
                        return Err(Box::new(RenderErrorPayload::new(
                            super::render_protocol::ERR_CODE_CAPTURE_ABORTED_DEVICE_LOST,
                            "render capture channel disconnected before completion",
                        )));
                    }
                };
                self.record_capture_window(cap_id, window_id);
                self.wake();
                let summary_reply = entry
                    .bridge
                    .send_and_wait(
                        BridgeCommand::RenderCaptureSummary { capture_id: cap_id },
                        DEFAULT_BRIDGE_TIMEOUT,
                    )
                    .map_err(|err| Box::new(RenderErrorPayload::new("BRIDGE_ERROR", err)))?;
                match summary_reply {
                    BridgeResponse::RenderCaptureSummary(summary) => {
                        Ok(serde_json::to_value(*summary).unwrap_or(Value::Null))
                    }
                    BridgeResponse::RenderError(err) => Err(Box::new(err)),
                    BridgeResponse::Error(err) => {
                        Err(Box::new(RenderErrorPayload::new("RENDER_ERROR", err)))
                    }
                    _ => Err(Box::new(RenderErrorPayload::new(
                        "RENDER_ERROR",
                        "unexpected bridge response while fetching capture summary",
                    ))),
                }
            }
            BridgeResponse::RenderCaptureSummary(summary) => {
                self.record_capture_window(summary.capture_id, summary.window_id);
                Ok(serde_json::to_value(*summary).unwrap_or(Value::Null))
            }
            BridgeResponse::RenderListCaptures(list) => {
                for item in &list.captures {
                    self.record_capture_window(item.capture_id, list.window_id);
                }
                Ok(serde_json::to_value(*list).unwrap_or(Value::Null))
            }
            BridgeResponse::RenderListEvents(ev) => {
                Ok(serde_json::to_value(*ev).unwrap_or(Value::Null))
            }
            BridgeResponse::RenderInspectEvent(insp) => {
                Ok(serde_json::to_value(*insp).unwrap_or(Value::Null))
            }
            BridgeResponse::RenderPixelHistory(hist) => {
                Ok(serde_json::to_value(*hist).unwrap_or(Value::Null))
            }
            BridgeResponse::RenderReadbackTarget(rb) => {
                Ok(serde_json::to_value(*rb).unwrap_or(Value::Null))
            }
            BridgeResponse::RenderDiffCaptures(diff) => {
                Ok(serde_json::to_value(*diff).unwrap_or(Value::Null))
            }
            BridgeResponse::RenderSetDiagnosticMode(diag) => {
                Ok(serde_json::to_value(*diag).unwrap_or(Value::Null))
            }
            BridgeResponse::DevToolsNavigate(nav) => {
                Ok(serde_json::to_value(nav).unwrap_or(Value::Null))
            }
            BridgeResponse::RenderError(err) => Err(Box::new(err)),
            BridgeResponse::Error(err) => {
                Err(Box::new(RenderErrorPayload::new("RENDER_ERROR", err)))
            }
            _ => Err(Box::new(RenderErrorPayload::new(
                "RENDER_ERROR",
                "unexpected bridge response for render command",
            ))),
        }
    }
}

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

const MAX_HTTP_HEADER_LINE_BYTES: usize = 16 * 1024;
const MAX_HTTP_HEADERS_TOTAL_BYTES: usize = 64 * 1024;
const MAX_HTTP_HEADER_COUNT: usize = 128;

fn read_bounded_line<R: std::io::BufRead>(
    reader: &mut R,
    max_bytes: usize,
) -> Result<Option<String>, String> {
    let mut buf = Vec::new();
    let mut limited = reader.take(max_bytes as u64 + 1);
    let read = limited
        .read_until(b'\n', &mut buf)
        .map_err(|e| format!("read header failed: {e}"))?;
    if read == 0 {
        return Ok(None);
    }
    if buf.len() > max_bytes {
        return Err("HTTP header line too long".to_owned());
    }
    let line = String::from_utf8(buf).map_err(|_| "invalid UTF-8 in HTTP header".to_owned())?;
    Ok(Some(line))
}

fn read_http_request<R: Read>(stream: &mut R) -> Result<HttpRequest, String> {
    let mut reader = BufReader::new(stream);
    let Some(request_line) = read_bounded_line(&mut reader, MAX_HTTP_HEADER_LINE_BYTES)? else {
        return Err("empty connection".to_owned());
    };
    let parts: Vec<&str> = request_line.split_whitespace().collect();
    if parts.len() < 2 {
        return Err("malformed HTTP request line".to_owned());
    }
    let method = parts[0].to_ascii_uppercase();
    let target = parts[1].to_owned();

    let mut headers = HashMap::new();
    let mut total_header_bytes = request_line.len();
    while let Some(line) = read_bounded_line(&mut reader, MAX_HTTP_HEADER_LINE_BYTES)? {
        total_header_bytes = total_header_bytes.saturating_add(line.len());
        if total_header_bytes > MAX_HTTP_HEADERS_TOTAL_BYTES {
            return Err("HTTP headers too large".to_owned());
        }
        let trimmed = line.trim_end_matches(['\r', '\n']);
        if trimmed.is_empty() {
            break;
        }
        if headers.len() >= MAX_HTTP_HEADER_COUNT {
            return Err("too many HTTP headers".to_owned());
        }
        if let Some((k, v)) = trimmed.split_once(':') {
            headers.insert(k.trim().to_ascii_lowercase(), v.trim().to_owned());
        }
    }

    let content_length = match headers.get("content-length") {
        Some(raw) => raw
            .parse::<usize>()
            .map_err(|_| "invalid Content-Length header".to_owned())?,
        None => 0,
    };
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

fn is_valid_loopback_host(host_header: Option<&str>, expected_port: u16) -> bool {
    let Some(raw) = host_header else {
        return false;
    };
    let expected_ip = format!("127.0.0.1:{expected_port}");
    let expected_lh = format!("localhost:{expected_port}");
    raw == expected_ip || raw.eq_ignore_ascii_case(&expected_lh)
}

#[must_use]
pub fn is_origin_allowed(origin: &str) -> bool {
    unbound_mcp::is_loopback_origin(origin)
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
        let resp = state.mcp_dispatcher.handle_bytes(&req.body);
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
                .unwrap_or_else(std::sync::PoisonError::into_inner)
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
            let params = body.get("params").cloned().unwrap_or_else(|| json!({}));
            let expected_revision = body
                .get("expectedRevision")
                .or_else(|| body.get("expected_revision"))
                .and_then(Value::as_u64);
            if let Some(outcome) = try_invoke_gateway_capability(
                state,
                &id,
                InvocationActor::Cli,
                expected_revision,
                &params,
            ) {
                write_capability_http_result(&mut stream, outcome);
                return Ok(());
            }
            if let Some(spec) = state.resolve_capability(&id) {
                let ctx = state.next_invocation_context(InvocationActor::Cli, expected_revision);
                let outcome = execute_capability_on_window(
                    state, &target, spec.name, params, settle, ctx, true,
                );
                write_capability_http_result(&mut stream, outcome);
                return Ok(());
            }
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
            let expected_revision = body
                .get("expectedRevision")
                .or_else(|| body.get("expected_revision"))
                .and_then(Value::as_u64);
            if let Some(outcome) = try_invoke_gateway_capability(
                state,
                &method,
                InvocationActor::Cli,
                expected_revision,
                &params,
            ) {
                write_capability_http_result(&mut stream, outcome);
                return Ok(());
            }
            if let Some(outcome) = try_call_gateway_extension(state, &method, &params) {
                match outcome {
                    Ok(val) => write_json(&mut stream, 200, "OK", &val),
                    Err(err) => {
                        write_json(&mut stream, 400, "Bad Request", &json!({ "error": err }));
                    }
                }
                return Ok(());
            }
            let resolved_spec = state.resolve_capability(&method);
            let canonical_method = resolved_spec
                .as_ref()
                .map_or(method, |spec| spec.name.clone());
            let allow_any_namespace = resolved_spec.is_some();
            let ctx = state.next_invocation_context(InvocationActor::Cli, expected_revision);
            let outcome = execute_capability_on_window(
                state,
                &target,
                canonical_method,
                params,
                settle,
                ctx,
                allow_any_namespace,
            );
            write_capability_http_result(&mut stream, outcome);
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
            let explicit_window =
                match extract_optional_window_target(&body, query_window.as_deref()) {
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
            let entry = if let Some(cid) = request.capture_id {
                match state.resolve_capture_window(explicit_window.as_ref(), cid) {
                    Ok(e) => e,
                    Err(err) => {
                        write_render_error(&mut stream, &err);
                        return Ok(());
                    }
                }
            } else {
                let target = explicit_window.unwrap_or(WindowTarget::Main);
                match state.resolve_render_window(&target) {
                    Ok(e) => e,
                    Err(err) => {
                        write_json(&mut stream, 400, "Bad Request", &json!({ "error": err }));
                        return Ok(());
                    }
                }
            };
            let res =
                state.execute_render_command(&entry, BridgeCommand::DevToolsNavigate(request));
            write_render_result(&mut stream, res);
        }
        ("POST", "/render/capture") => {
            let body: Value = match parse_json_body(&req.body) {
                Ok(v) => v,
                Err(err) => {
                    write_json(&mut stream, 400, "Bad Request", &json!({ "error": err }));
                    return Ok(());
                }
            };
            let target = match extract_optional_window_target(&body, query_window.as_deref()) {
                Ok(t) => t.unwrap_or(WindowTarget::Focused),
                Err(err) => {
                    write_json(&mut stream, 400, "Bad Request", &json!({ "error": err }));
                    return Ok(());
                }
            };
            let request: RenderCaptureApiRequest = match serde_json::from_value(body) {
                Ok(r) => r,
                Err(err) => {
                    write_json(
                        &mut stream,
                        400,
                        "Bad Request",
                        &json!({ "error": format!("invalid render capture request: {err}") }),
                    );
                    return Ok(());
                }
            };
            let entry = match state.resolve_render_window(&target) {
                Ok(e) => e,
                Err(err) => {
                    write_json(&mut stream, 404, "Not Found", &json!({ "error": err }));
                    return Ok(());
                }
            };
            let res = state.execute_render_command(
                &entry,
                BridgeCommand::RenderCapture {
                    request,
                    test_injectors_enabled: state.test_injectors_enabled(),
                    offscreen: state.offscreen,
                },
            );
            write_render_result(&mut stream, res);
        }
        ("GET", "/render/captures") => {
            let target = match query_window.as_deref() {
                Some(raw) => match WindowTarget::parse(raw) {
                    Ok(t) => t,
                    Err(err) => {
                        write_json(&mut stream, 400, "Bad Request", &json!({ "error": err }));
                        return Ok(());
                    }
                },
                None => WindowTarget::Focused,
            };
            let entry = match state.resolve_render_window(&target) {
                Ok(e) => e,
                Err(err) => {
                    write_json(&mut stream, 404, "Not Found", &json!({ "error": err }));
                    return Ok(());
                }
            };
            let res = state.execute_render_command(&entry, BridgeCommand::RenderListCaptures);
            write_render_result(&mut stream, res);
        }
        ("GET", "/render/events") | ("POST", "/render/events") => {
            let body: Value = if req.method == "POST" {
                match parse_json_body(&req.body) {
                    Ok(v) => v,
                    Err(err) => {
                        write_json(&mut stream, 400, "Bad Request", &json!({ "error": err }));
                        return Ok(());
                    }
                }
            } else {
                json!({})
            };
            let explicit_window =
                match extract_optional_window_target(&body, query_window.as_deref()) {
                    Ok(t) => t,
                    Err(err) => {
                        write_json(&mut stream, 400, "Bad Request", &json!({ "error": err }));
                        return Ok(());
                    }
                };
            let request: RenderListEventsRequest = if req.method == "POST" {
                match serde_json::from_value(body) {
                    Ok(r) => r,
                    Err(err) => {
                        write_json(
                            &mut stream,
                            400,
                            "Bad Request",
                            &json!({ "error": format!("invalid render events request: {err}") }),
                        );
                        return Ok(());
                    }
                }
            } else {
                let capture_id = match parse_query_param(query_str, "capture_id")
                    .or_else(|| parse_query_param(query_str, "captureId"))
                    .and_then(|v| v.parse::<u64>().ok())
                {
                    Some(id) => id,
                    None => {
                        write_json(
                            &mut stream,
                            400,
                            "Bad Request",
                            &json!({ "error": "missing required query parameter `captureId`" }),
                        );
                        return Ok(());
                    }
                };
                RenderListEventsRequest {
                    capture_id,
                    kind: parse_query_param(query_str, "kind")
                        .or_else(|| parse_query_param(query_str, "pass_kind"))
                        .or_else(|| parse_query_param(query_str, "passKind")),
                    parent_id: parse_query_param(query_str, "parent_id")
                        .or_else(|| parse_query_param(query_str, "parentId"))
                        .and_then(|v| v.parse::<u32>().ok()),
                    offset: parse_query_param(query_str, "offset")
                        .and_then(|v| v.parse::<usize>().ok())
                        .unwrap_or(0),
                    limit: parse_query_param(query_str, "limit")
                        .and_then(|v| v.parse::<usize>().ok()),
                }
            };
            let entry =
                match state.resolve_capture_window(explicit_window.as_ref(), request.capture_id) {
                    Ok(e) => e,
                    Err(err) => {
                        write_render_error(&mut stream, &err);
                        return Ok(());
                    }
                };
            let res =
                state.execute_render_command(&entry, BridgeCommand::RenderListEvents(request));
            write_render_result(&mut stream, res);
        }
        ("GET", "/render/event") | ("POST", "/render/event") => {
            let body: Value = if req.method == "POST" {
                match parse_json_body(&req.body) {
                    Ok(v) => v,
                    Err(err) => {
                        write_json(&mut stream, 400, "Bad Request", &json!({ "error": err }));
                        return Ok(());
                    }
                }
            } else {
                json!({})
            };
            let explicit_window =
                match extract_optional_window_target(&body, query_window.as_deref()) {
                    Ok(t) => t,
                    Err(err) => {
                        write_json(&mut stream, 400, "Bad Request", &json!({ "error": err }));
                        return Ok(());
                    }
                };
            let request: RenderInspectEventRequest = if req.method == "POST" {
                match serde_json::from_value(body) {
                    Ok(r) => r,
                    Err(err) => {
                        write_json(
                            &mut stream,
                            400,
                            "Bad Request",
                            &json!({ "error": format!("invalid render inspect event request: {err}") }),
                        );
                        return Ok(());
                    }
                }
            } else {
                let Some(capture_id) = parse_query_param(query_str, "capture_id")
                    .or_else(|| parse_query_param(query_str, "captureId"))
                    .and_then(|v| v.parse::<u64>().ok())
                else {
                    write_json(
                        &mut stream,
                        400,
                        "Bad Request",
                        &json!({ "error": "missing required query parameter `captureId`" }),
                    );
                    return Ok(());
                };
                let Some(event_id) = parse_query_param(query_str, "event_id")
                    .or_else(|| parse_query_param(query_str, "eventId"))
                    .and_then(|v| v.parse::<u32>().ok())
                else {
                    write_json(
                        &mut stream,
                        400,
                        "Bad Request",
                        &json!({ "error": "missing required query parameter `eventId`" }),
                    );
                    return Ok(());
                };
                RenderInspectEventRequest {
                    capture_id,
                    event_id,
                    include_primitives: parse_query_param(query_str, "include_primitives")
                        .or_else(|| parse_query_param(query_str, "includePrimitives"))
                        .is_some_and(|v| v == "1" || v.eq_ignore_ascii_case("true")),
                    primitive_offset: parse_query_param(query_str, "primitive_offset")
                        .or_else(|| parse_query_param(query_str, "primitiveOffset"))
                        .and_then(|v| v.parse::<usize>().ok())
                        .unwrap_or(0),
                    primitive_limit: parse_query_param(query_str, "primitive_limit")
                        .or_else(|| parse_query_param(query_str, "primitiveLimit"))
                        .and_then(|v| v.parse::<usize>().ok()),
                }
            };
            let entry =
                match state.resolve_capture_window(explicit_window.as_ref(), request.capture_id) {
                    Ok(e) => e,
                    Err(err) => {
                        write_render_error(&mut stream, &err);
                        return Ok(());
                    }
                };
            let res =
                state.execute_render_command(&entry, BridgeCommand::RenderInspectEvent(request));
            write_render_result(&mut stream, res);
        }
        ("GET", "/render/pixel-history") | ("POST", "/render/pixel-history") => {
            let body: Value = if req.method == "POST" {
                match parse_json_body(&req.body) {
                    Ok(v) => v,
                    Err(err) => {
                        write_json(&mut stream, 400, "Bad Request", &json!({ "error": err }));
                        return Ok(());
                    }
                }
            } else {
                json!({})
            };
            let explicit_window =
                match extract_optional_window_target(&body, query_window.as_deref()) {
                    Ok(t) => t,
                    Err(err) => {
                        write_json(&mut stream, 400, "Bad Request", &json!({ "error": err }));
                        return Ok(());
                    }
                };
            let request: RenderPixelHistoryRequest = if req.method == "POST" {
                match serde_json::from_value(body) {
                    Ok(r) => r,
                    Err(err) => {
                        write_json(
                            &mut stream,
                            400,
                            "Bad Request",
                            &json!({ "error": format!("invalid render pixel history request: {err}") }),
                        );
                        return Ok(());
                    }
                }
            } else {
                let Some(capture_id) = parse_query_param(query_str, "capture_id")
                    .or_else(|| parse_query_param(query_str, "captureId"))
                    .and_then(|v| v.parse::<u64>().ok())
                else {
                    write_json(
                        &mut stream,
                        400,
                        "Bad Request",
                        &json!({ "error": "missing required query parameter `captureId`" }),
                    );
                    return Ok(());
                };
                let Some(x) = parse_query_param(query_str, "x").and_then(|v| v.parse::<u32>().ok())
                else {
                    write_json(
                        &mut stream,
                        400,
                        "Bad Request",
                        &json!({ "error": "missing required query parameter `x`" }),
                    );
                    return Ok(());
                };
                let Some(y) = parse_query_param(query_str, "y").and_then(|v| v.parse::<u32>().ok())
                else {
                    write_json(
                        &mut stream,
                        400,
                        "Bad Request",
                        &json!({ "error": "missing required query parameter `y`" }),
                    );
                    return Ok(());
                };
                RenderPixelHistoryRequest {
                    capture_id,
                    x,
                    y,
                    limit: parse_query_param(query_str, "limit")
                        .or_else(|| parse_query_param(query_str, "max_entries"))
                        .or_else(|| parse_query_param(query_str, "maxEntries"))
                        .and_then(|v| v.parse::<usize>().ok()),
                }
            };
            let entry =
                match state.resolve_capture_window(explicit_window.as_ref(), request.capture_id) {
                    Ok(e) => e,
                    Err(err) => {
                        write_render_error(&mut stream, &err);
                        return Ok(());
                    }
                };
            let res =
                state.execute_render_command(&entry, BridgeCommand::RenderPixelHistory(request));
            write_render_result(&mut stream, res);
        }
        ("POST", "/render/readback-target") => {
            let body: Value = match parse_json_body(&req.body) {
                Ok(v) => v,
                Err(err) => {
                    write_json(&mut stream, 400, "Bad Request", &json!({ "error": err }));
                    return Ok(());
                }
            };
            let explicit_window =
                match extract_optional_window_target(&body, query_window.as_deref()) {
                    Ok(t) => t,
                    Err(err) => {
                        write_json(&mut stream, 400, "Bad Request", &json!({ "error": err }));
                        return Ok(());
                    }
                };
            let request: RenderReadbackTargetRequest = match serde_json::from_value(body) {
                Ok(r) => r,
                Err(err) => {
                    write_json(
                        &mut stream,
                        400,
                        "Bad Request",
                        &json!({ "error": format!("invalid render readback target request: {err}") }),
                    );
                    return Ok(());
                }
            };
            if state.is_cross_device_http() && request.format == RenderReadbackFormat::PngPath {
                write_render_error(
                    &mut stream,
                    &RenderErrorPayload::new(
                        ERR_CODE_PNG_PATH_DISABLED_CROSS_DEVICE,
                        "render_readback_target format `png_path` is disabled in CrossDeviceHttp mode; use `stats_only` or `inline_png`",
                    ),
                );
                return Ok(());
            }
            let entry =
                match state.resolve_capture_window(explicit_window.as_ref(), request.capture_id) {
                    Ok(e) => e,
                    Err(err) => {
                        write_render_error(&mut stream, &err);
                        return Ok(());
                    }
                };
            let res =
                state.execute_render_command(&entry, BridgeCommand::RenderReadbackTarget(request));
            write_render_result(&mut stream, res);
        }
        ("POST", "/render/diff") => {
            let body: Value = match parse_json_body(&req.body) {
                Ok(v) => v,
                Err(err) => {
                    write_json(&mut stream, 400, "Bad Request", &json!({ "error": err }));
                    return Ok(());
                }
            };
            let explicit_window =
                match extract_optional_window_target(&body, query_window.as_deref()) {
                    Ok(t) => t,
                    Err(err) => {
                        write_json(&mut stream, 400, "Bad Request", &json!({ "error": err }));
                        return Ok(());
                    }
                };
            let request: RenderDiffCapturesRequest = match serde_json::from_value(body) {
                Ok(r) => r,
                Err(err) => {
                    write_json(
                        &mut stream,
                        400,
                        "Bad Request",
                        &json!({ "error": format!("invalid render diff request: {err}") }),
                    );
                    return Ok(());
                }
            };
            let entry = match state.resolve_diff_window(
                explicit_window.as_ref(),
                request.base_capture_id,
                request.target_capture_id,
            ) {
                Ok(e) => e,
                Err(err) => {
                    write_render_error(&mut stream, &err);
                    return Ok(());
                }
            };
            let res =
                state.execute_render_command(&entry, BridgeCommand::RenderDiffCaptures(request));
            write_render_result(&mut stream, res);
        }
        ("POST", "/render/diagnostic-mode") => {
            let body: Value = match parse_json_body(&req.body) {
                Ok(v) => v,
                Err(err) => {
                    write_json(&mut stream, 400, "Bad Request", &json!({ "error": err }));
                    return Ok(());
                }
            };
            let target = match extract_optional_window_target(&body, query_window.as_deref()) {
                Ok(t) => t.unwrap_or(WindowTarget::Focused),
                Err(err) => {
                    write_json(&mut stream, 400, "Bad Request", &json!({ "error": err }));
                    return Ok(());
                }
            };
            let request: RenderSetDiagnosticModeRequest = match serde_json::from_value(body) {
                Ok(r) => r,
                Err(err) => {
                    write_json(
                        &mut stream,
                        400,
                        "Bad Request",
                        &json!({ "error": format!("invalid render diagnostic mode request: {err}") }),
                    );
                    return Ok(());
                }
            };
            let entry = match state.resolve_render_window(&target) {
                Ok(e) => e,
                Err(err) => {
                    write_json(&mut stream, 404, "Not Found", &json!({ "error": err }));
                    return Ok(());
                }
            };
            let res = state
                .execute_render_command(&entry, BridgeCommand::RenderSetDiagnosticMode(request));
            write_render_result(&mut stream, res);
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

pub(crate) fn list_commands_with_custom(
    state: &GatewayState,
    target: &WindowTarget,
) -> Result<Value, String> {
    let mut val = if state.windows_snapshot().is_empty() {
        json!([])
    } else {
        execute_on_window(state, target, BridgeCommand::ListCommands)?
    };
    let capabilities = state.capability_specs_snapshot();
    if let Some(arr) = val.as_array_mut() {
        for spec in capabilities {
            if !(spec.exposure.cli || spec.exposure.host_ipc || spec.exposure.palette) {
                continue;
            }
            let namespace = spec.namespace().unwrap_or("app");
            let group = spec.group.as_deref().unwrap_or(namespace);
            arr.push(json!({
                "id": spec.name,
                "name": spec.name,
                "mcpName": spec.mcp_tool_name(),
                "title": spec.description,
                "description": spec.description,
                "group": group,
                "namespace": namespace,
                "shortcut": Value::Null,
                "context": Value::Null,
                "source": "extension",
                "risk": spec.risk,
                "executionMode": spec.execution_mode,
                "aliases": spec.aliases,
                "paramsSchema": spec.input_schema,
                "outputSchema": spec.output_schema,
            }));
        }
    }
    Ok(val)
}

pub(crate) fn capability_error_payload(err: &CapabilityError) -> Value {
    let mut payload = json!({
        "code": err.code(),
        "error": err.message(),
        "jsonRpcCode": err.json_rpc_code(),
        "retryable": err.is_retryable(),
    });
    if let Ok(details) = serde_json::to_value(err) {
        payload["details"] = details;
    }
    payload
}

fn capability_error_http_status(err: &CapabilityError) -> (u16, &'static str) {
    match err {
        CapabilityError::NotFound { .. } => (404, "Not Found"),
        CapabilityError::InvalidInput { .. } => (400, "Bad Request"),
        CapabilityError::PermissionDenied { .. } => (403, "Forbidden"),
        CapabilityError::RevisionConflict { .. } => (409, "Conflict"),
        CapabilityError::Busy { .. } => (429, "Too Many Requests"),
        CapabilityError::Internal { .. } => (500, "Internal Server Error"),
    }
}

fn write_capability_http_result<W: Write>(stream: &mut W, outcome: Result<Value, CapabilityError>) {
    match outcome {
        Ok(val) => write_json(stream, 200, "OK", &val),
        Err(err) => {
            let (status, reason) = capability_error_http_status(&err);
            write_json(stream, status, reason, &capability_error_payload(&err));
        }
    }
}

pub(crate) fn try_invoke_gateway_capability_spec(
    state: &GatewayState,
    spec: &CapabilitySpec,
    ctx: &InvocationContext,
    params: &Value,
) -> Option<Result<Value, CapabilityError>> {
    let handler = state
        .capability_handlers
        .read()
        .ok()
        .and_then(|guard| guard.get(&spec.name).cloned());

    if let Some(registered) = handler {
        return Some(match registered {
            RegisteredCapabilityHandler::Sync(h) => {
                if spec.execution_mode == ExecutionMode::AsyncJob {
                    let ctx_clone = ctx.clone();
                    let params_clone = params.clone();
                    state
                        .job_manager
                        .submit(spec.name.clone(), move |_cancel, _reporter| {
                            h.invoke(&ctx_clone, params_clone)
                        })
                        .and_then(|handle| {
                            serde_json::to_value(handle).map_err(|err| {
                                CapabilityError::internal(format!(
                                    "failed to serialize job handle: {err}"
                                ))
                            })
                        })
                } else {
                    h.invoke(ctx, params.clone())
                }
            }
            RegisteredCapabilityHandler::Async(h) => {
                let ctx_clone = ctx.clone();
                let params_clone = params.clone();
                state
                    .job_manager
                    .submit(spec.name.clone(), move |cancel, reporter| {
                        h(&ctx_clone, params_clone, cancel, reporter)
                    })
                    .and_then(|handle| {
                        serde_json::to_value(handle).map_err(|err| {
                            CapabilityError::internal(format!(
                                "failed to serialize job handle: {err}"
                            ))
                        })
                    })
            }
        });
    }

    if let Some(cb) = state.gateway_extension() {
        if let Some(res) = cb(&spec.name, params.clone()) {
            return Some(match res {
                Ok(result) => Ok(json!({
                    "ok": true,
                    "result": result,
                    "settledFrames": 0
                })),
                Err(err) => Err(CapabilityError::invalid_input(err)),
            });
        }
        for alias in &spec.aliases {
            if let Some(res) = cb(alias, params.clone()) {
                return Some(match res {
                    Ok(result) => Ok(json!({
                        "ok": true,
                        "result": result,
                        "settledFrames": 0
                    })),
                    Err(err) => Err(CapabilityError::invalid_input(err)),
                });
            }
        }
    }

    None
}

pub(crate) fn try_invoke_gateway_capability(
    state: &GatewayState,
    method: &str,
    actor: InvocationActor,
    expected_revision: Option<u64>,
    params: &Value,
) -> Option<Result<Value, CapabilityError>> {
    let spec = state.resolve_capability(method)?;
    let ctx = state.next_invocation_context(actor, expected_revision);
    try_invoke_gateway_capability_spec(state, &spec, &ctx, params)
}

pub(crate) fn try_call_gateway_extension(
    state: &GatewayState,
    method: &str,
    params: &Value,
) -> Option<Result<Value, String>> {
    let resolved_name = state.resolve_capability(method).map(|s| s.name);
    let call_name = match resolved_name.as_deref() {
        Some(canonical) => canonical,
        None => {
            if !method.starts_with("app.") {
                return Some(Err(format!(
                    "extension method `{method}` is not registered in capability registry and must start with `app.`"
                )));
            }
            method
        }
    };
    let cb = state.gateway_extension()?;
    match cb(call_name, params.clone()) {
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

pub(crate) fn execute_on_window(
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
        BridgeResponse::PerfDiff(d) => Ok(serde_json::to_value(*d).unwrap_or(Value::Null)),
        BridgeResponse::DevToolsNavigate(n) => Ok(serde_json::to_value(n).unwrap_or(Value::Null)),
        BridgeResponse::RenderCaptureSummary(c) => {
            Ok(serde_json::to_value(*c).unwrap_or(Value::Null))
        }
        BridgeResponse::RenderHasCapture(has) => Ok(json!({ "hasCapture": has })),
        BridgeResponse::RenderListCaptures(l) => {
            Ok(serde_json::to_value(*l).unwrap_or(Value::Null))
        }
        BridgeResponse::RenderListEvents(e) => Ok(serde_json::to_value(*e).unwrap_or(Value::Null)),
        BridgeResponse::RenderInspectEvent(i) => {
            Ok(serde_json::to_value(*i).unwrap_or(Value::Null))
        }
        BridgeResponse::RenderPixelHistory(h) => {
            Ok(serde_json::to_value(*h).unwrap_or(Value::Null))
        }
        BridgeResponse::RenderReadbackTarget(r) => {
            Ok(serde_json::to_value(*r).unwrap_or(Value::Null))
        }
        BridgeResponse::RenderDiffCaptures(d) => {
            Ok(serde_json::to_value(*d).unwrap_or(Value::Null))
        }
        BridgeResponse::RenderSetDiagnosticMode(m) => {
            Ok(serde_json::to_value(*m).unwrap_or(Value::Null))
        }
        BridgeResponse::RenderCapturePending { .. } => Err(
            "render_capture must be dispatched via GatewayState::execute_render_command".to_owned(),
        ),
        BridgeResponse::RenderError(err) => Err(format!("{}: {}", err.code, err.error)),
        BridgeResponse::CapabilityError(err) => Err(err.message().to_owned()),
        BridgeResponse::Error(err) => Err(err),
    }
}

pub(crate) fn execute_capability_on_window(
    state: &GatewayState,
    target: &WindowTarget,
    method: String,
    params: Value,
    settle: bool,
    invocation: InvocationContext,
    allow_any_namespace: bool,
) -> Result<Value, CapabilityError> {
    if state.windows_snapshot().is_empty() {
        match method.as_str() {
            crate::CAPABILITY_APP_VERSION => {
                let info = crate::AppVersionInfo::new(&state.app_name, env!("CARGO_PKG_VERSION"));
                let result = serde_json::to_value(info).map_err(|err| {
                    CapabilityError::internal(format!("failed to serialize app version: {err}"))
                })?;
                return Ok(json!({
                    "ok": true,
                    "result": result,
                    "settledFrames": 0
                }));
            }
            crate::CAPABILITY_APP_HEALTH => {
                let uptime_ms = state.started_at.elapsed().as_millis() as u64;
                let snap = crate::AppHealthSnapshot::ok(uptime_ms, 0, 0, state.headless, None);
                let result = serde_json::to_value(snap).map_err(|err| {
                    CapabilityError::internal(format!("failed to serialize app health: {err}"))
                })?;
                return Ok(json!({
                    "ok": true,
                    "result": result,
                    "settledFrames": 0
                }));
            }
            crate::CAPABILITY_APP_GRACEFUL_EXIT => {
                let reason = params
                    .get("reason")
                    .and_then(Value::as_str)
                    .map(str::to_owned);
                state.shutdown.store(true, Ordering::SeqCst);
                return Ok(json!({
                    "ok": true,
                    "result": {
                        "accepted": true,
                        "exiting": true,
                        "reason": reason
                    },
                    "settledFrames": 0
                }));
            }
            _ => {}
        }
    }

    let entry = state
        .resolve_window(target)
        .map_err(CapabilityError::invalid_input)?;
    state.wake();
    let reply = entry
        .bridge
        .send_and_wait(
            BridgeCommand::CallExtension {
                method: method.clone(),
                params,
                settle,
                invocation,
                allow_any_namespace,
            },
            DEFAULT_BRIDGE_TIMEOUT,
        )
        .map_err(CapabilityError::internal)?;
    match reply {
        BridgeResponse::Extension {
            mut result,
            settled_frames,
        } => {
            if method == crate::CAPABILITY_APP_HEALTH
                && let Some(obj) = result.as_object_mut()
            {
                obj.insert(
                    "uptimeMs".to_owned(),
                    json!(state.started_at.elapsed().as_millis() as u64),
                );
                obj.insert(
                    "windowCount".to_owned(),
                    json!(state.windows_snapshot().len()),
                );
                obj.insert("headless".to_owned(), json!(state.headless));
            } else if method == crate::CAPABILITY_APP_VERSION
                && let Some(obj) = result.as_object_mut()
                && obj.get("appName").and_then(Value::as_str) == Some("unbound-app")
                && !state.app_name.is_empty()
            {
                obj.insert("appName".to_owned(), json!(state.app_name));
            }
            Ok(json!({
                "ok": true,
                "result": result,
                "settledFrames": settled_frames
            }))
        }
        BridgeResponse::CapabilityError(err) => Err(err),
        BridgeResponse::Error(err) => Err(CapabilityError::invalid_input(err)),
        _ => Err(CapabilityError::internal(
            "unexpected bridge response for capability call",
        )),
    }
}

fn write_render_error<W: Write>(stream: &mut W, err: &RenderErrorPayload) {
    let (status, reason) = err.http_status();
    write_json(
        stream,
        status,
        reason,
        &serde_json::to_value(err)
            .unwrap_or_else(|_| json!({ "code": err.code, "error": err.error })),
    );
}

fn write_render_result<W: Write>(stream: &mut W, result: Result<Value, Box<RenderErrorPayload>>) {
    match result {
        Ok(val) => write_json(stream, 200, "OK", &val),
        Err(err) => write_render_error(stream, &err),
    }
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

pub(crate) fn extract_window_target(
    body: &Value,
    query_window: Option<&str>,
) -> Result<WindowTarget, String> {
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

pub(crate) fn extract_optional_window_target(
    body: &Value,
    query_window: Option<&str>,
) -> Result<Option<WindowTarget>, String> {
    if let Some(raw) = query_window {
        return WindowTarget::parse(raw).map(Some);
    }
    if let Some(val) = body.get("window") {
        if val.is_null() {
            return Ok(None);
        }
        if let Some(s) = val.as_str() {
            return WindowTarget::parse(s).map(Some);
        }
        if let Some(id) = val.as_u64() {
            return Ok(Some(WindowTarget::Id(id)));
        }
    }
    Ok(None)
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

pub(crate) fn extract_screenshot_scope(
    body: &Value,
    query_str: &str,
) -> Result<ScreenshotScope, String> {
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

pub(crate) fn execute_screenshot(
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

    use serde_json::json;
    use unbound_mcp::{McpDispatcher, McpPolicy, McpPolicyStore, McpToolRegistry, ServerInfo};

    use super::GatewayState;
    use crate::control_plane::mcp_provider::UiControlToolProvider;

    fn dummy_gateway_state() -> Arc<GatewayState> {
        let mcp_registry = Arc::new(McpToolRegistry::new());
        let mcp_policy = McpPolicyStore::new(McpPolicy::allow_all_builtin());
        let mcp_dispatcher = Arc::new(McpDispatcher::new(
            ServerInfo::new("test-app-control-plane", "0.1.0"),
            Arc::clone(&mcp_registry),
            mcp_policy.clone(),
        ));
        let job_manager = crate::control_plane::jobs::JobManager::with_defaults();
        let mut capability_registry = crate::capability::CapabilityRegistry::new();
        let mut capability_handlers = HashMap::new();
        GatewayState::init_builtin_jobs(
            &mut capability_registry,
            &mut capability_handlers,
            &job_manager,
        );
        let state = Arc::new(GatewayState {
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
            capability_registry: RwLock::new(capability_registry),
            capability_handlers: RwLock::new(capability_handlers),
            job_manager,
            next_invocation_id: std::sync::atomic::AtomicU64::new(0),
            repro_steps: Mutex::new(Vec::new()),
            mcp_registry: Arc::clone(&mcp_registry),
            mcp_policy,
            mcp_dispatcher,
            capture_window_index: Mutex::new(HashMap::new()),
            undocked_devtools_hosts: Mutex::new(HashMap::new()),
            last_focused_window: Mutex::new(None),
            cross_device_http: AtomicBool::new(false),
            shutdown: AtomicBool::new(false),
        });
        mcp_registry
            .register_provider(Arc::new(UiControlToolProvider::new(Arc::downgrade(&state))))
            .expect("register ui control provider");
        state
    }

    #[test]
    fn mcp_tools_schema_exposes_perf_and_devtools_tools_with_hints() {
        let state = dummy_gateway_state();
        let resp = state
            .mcp_dispatcher
            .handle_value(json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list" }))
            .expect("tools/list response");
        let arr = resp["result"]["tools"]
            .as_array()
            .expect("mcp tools schema must be array");

        let expected = [
            ("perf_snapshot", true),
            ("perf_memory", true),
            ("perf_vram_resources", true),
            ("perf_record_start", false),
            ("perf_record_stop", false),
            ("perf_diff", false),
            ("devtools_navigate", false),
            ("render_capture", false),
            ("render_list_captures", true),
            ("render_list_events", true),
            ("render_inspect_event", true),
            ("render_pixel_history", true),
            ("render_readback_target", false),
            ("render_diff_captures", true),
            ("render_set_diagnostic_mode", false),
        ];
        assert!(
            arr.iter().all(
                |entry| entry.get("name").and_then(serde_json::Value::as_str)
                    != Some("perf_capture_frame")
            ),
            "legacy perf_capture_frame must be completely deleted from tools/list"
        );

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

    #[test]
    fn ui_control_provider_holds_weak_state_and_admin_tier_gates_injectors() {
        let state = dummy_gateway_state();
        let weak_state = Arc::downgrade(&state);

        let admin_tools: Vec<String> = state
            .mcp_registry
            .list_all_tools()
            .into_iter()
            .filter(|t| t.required_tier == unbound_mcp::McpCapabilityTier::Admin)
            .map(|t| t.name)
            .collect();
        assert!(admin_tools.contains(&"dnd_inject".to_owned()));
        assert!(admin_tools.contains(&"clock_advance".to_owned()));

        let registry = Arc::clone(&state.mcp_registry);
        let dispatcher = Arc::clone(&state.mcp_dispatcher);
        drop(state);

        assert!(
            weak_state.upgrade().is_none(),
            "GatewayState should be dropped without reference cycle"
        );

        let resp = dispatcher
            .handle_value(json!({
                "jsonrpc": "2.0",
                "id": 2,
                "method": "tools/call",
                "params": { "name": "status", "arguments": {} }
            }))
            .expect("tools/call error response");
        assert_eq!(resp["error"]["code"], json!(-32603));

        assert!(registry.unregister_provider("unbound-app.ui-control"));
    }

    #[test]
    fn read_http_request_rejects_oversized_headers_and_invalid_content_length() {
        let huge_line = format!(
            "GET /{} HTTP/1.1\r\n\r\n",
            "a".repeat(super::MAX_HTTP_HEADER_LINE_BYTES + 16)
        );
        let mut cursor = std::io::Cursor::new(huge_line.into_bytes());
        assert!(super::read_http_request(&mut cursor).is_err());

        let bad_cl = b"POST /status HTTP/1.1\r\nContent-Length: not-a-number\r\n\r\n";
        let mut cursor = std::io::Cursor::new(&bad_cl[..]);
        assert!(super::read_http_request(&mut cursor).is_err());

        let mut many_headers = String::from("GET /status HTTP/1.1\r\n");
        for idx in 0..=super::MAX_HTTP_HEADER_COUNT {
            many_headers.push_str(&format!("X-H-{idx}: 1\r\n"));
        }
        many_headers.push_str("\r\n");
        let mut cursor = std::io::Cursor::new(many_headers.into_bytes());
        assert!(super::read_http_request(&mut cursor).is_err());
    }

    #[test]
    fn command_risk_maps_strictly_to_three_mcp_tiers_without_flattening() {
        use crate::capability::CapabilitySpec;
        use crate::control_plane::mcp_provider::{
            capability_spec_to_mcp_tool, command_risk_to_mcp_tier,
        };
        use crate::control_plane::protocol::CommandRisk;
        use unbound_mcp::McpCapabilityTier;

        assert_eq!(
            command_risk_to_mcp_tier(CommandRisk::ReadOnly),
            McpCapabilityTier::ReadOnly
        );
        assert_eq!(
            command_risk_to_mcp_tier(CommandRisk::Mutating),
            McpCapabilityTier::Write
        );
        assert_eq!(
            command_risk_to_mcp_tier(CommandRisk::Destructive),
            McpCapabilityTier::Admin
        );

        let ro_spec = CapabilitySpec::new(
            "notes.read",
            "Read a note",
            CommandRisk::ReadOnly,
            json!({ "type": "object", "properties": {} }),
        )
        .expect("ro spec")
        .with_group("notes");
        let ro_tool = capability_spec_to_mcp_tool(ro_spec.mcp_tool_name(), &ro_spec);
        assert_eq!(ro_tool.name, "notes_read");
        assert_eq!(ro_tool.required_tier, McpCapabilityTier::ReadOnly);
        assert_eq!(ro_tool.namespace.as_deref(), Some("notes"));
        assert_eq!(ro_tool.group.as_deref(), Some("notes"));
        let ro_ann = ro_tool.annotations.expect("ro annotations");
        assert_eq!(ro_ann.read_only_hint, Some(true));
        assert_eq!(ro_ann.destructive_hint, Some(false));

        let mut_spec = CapabilitySpec::new(
            "notes.write",
            "Write a note",
            CommandRisk::Mutating,
            json!({ "type": "object", "properties": {} }),
        )
        .expect("mut spec");
        let mut_tool = capability_spec_to_mcp_tool(mut_spec.mcp_tool_name(), &mut_spec);
        assert_eq!(mut_tool.name, "notes_write");
        assert_eq!(mut_tool.required_tier, McpCapabilityTier::Write);
        let mut_ann = mut_tool.annotations.expect("mut annotations");
        assert_eq!(mut_ann.read_only_hint, Some(false));
        assert_eq!(mut_ann.destructive_hint, Some(false));

        let del_spec = CapabilitySpec::new(
            "notes.purge",
            "Purge all notes",
            CommandRisk::Destructive,
            json!({ "type": "object", "properties": {} }),
        )
        .expect("del spec");
        let del_tool = capability_spec_to_mcp_tool(del_spec.mcp_tool_name(), &del_spec);
        assert_eq!(del_tool.name, "notes_purge");
        assert_eq!(del_tool.required_tier, McpCapabilityTier::Admin);
        let del_ann = del_tool.annotations.expect("del annotations");
        assert_eq!(del_ann.read_only_hint, Some(false));
        assert_eq!(del_ann.destructive_hint, Some(true));
    }

    #[test]
    fn dummy_gateway_auto_mounts_job_capabilities_with_exact_tiers() {
        use unbound_mcp::McpCapabilityTier;

        let state = dummy_gateway_state();
        let tools = state.mcp_registry.list_all_tools();

        let find = |name: &str| {
            tools
                .iter()
                .find(|t| t.name == name)
                .unwrap_or_else(|| panic!("missing builtin job tool `{name}`"))
        };
        assert_eq!(
            find("job_status").required_tier,
            McpCapabilityTier::ReadOnly
        );
        assert_eq!(find("job_list").required_tier, McpCapabilityTier::ReadOnly);
        assert_eq!(find("job_cancel").required_tier, McpCapabilityTier::Write);

        let list_resp = state
            .mcp_dispatcher
            .handle_value(json!({
                "jsonrpc": "2.0",
                "id": 10,
                "method": "tools/call",
                "params": { "name": "job_list", "arguments": {} }
            }))
            .expect("job_list rpc response");
        assert!(list_resp["error"].is_null(), "job_list error: {list_resp}");

        state.mcp_policy.disable_tier(&McpCapabilityTier::Write);
        let cancel_denied = state
            .mcp_dispatcher
            .handle_value(json!({
                "jsonrpc": "2.0",
                "id": 11,
                "method": "tools/call",
                "params": { "name": "job_cancel", "arguments": { "job_id": "job_0000000000000001" } }
            }))
            .expect("job_cancel denied response");
        assert_eq!(cancel_denied["error"]["code"], json!(-32001));
    }
}
