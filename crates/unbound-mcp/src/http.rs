//! 零异步运行时依赖的 Streamable HTTP / SSE MCP 服务端。
//!
//! 基于标准库 `std::net::TcpListener` 实现，支持：
//! - 仅本机回环模式（`LoopbackOnly`）与跨设备固定端口 + 高熵持久令牌模式（`CrossDevice`）；
//! - `POST /mcp` JSON-RPC 2.0 响应（支持常规 `application/json` 与 Streamable HTTP `text/event-stream`）；
//! - `GET /mcp` SSE 端点握手与 `GET /health` 健康检查；
//! - `Host`/`Origin` 防护与常量时间 Bearer Token 热轮换鉴权。

use std::collections::HashMap;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpListener};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use serde_json::{Value, json};
use tracing::{debug, warn};

use crate::auth::{HttpAuthPolicy, NetworkExposureMode, TokenStore, TransportPeerKind};
use crate::dispatcher::McpDispatcher;
use crate::protocol::{JsonRpcError, jsonrpc_err_response};

/// 跨设备 HTTP 监听模式下拦截 `render_readback_target` 暴露本机 `png_path` 路径时返回的错误码。
pub const CROSS_DEVICE_PNG_PATH_FORBIDDEN_CODE: &str = "PNG_PATH_DISABLED_CROSS_DEVICE";

/// 判断指定 MCP 工具调用在跨设备模式下是否会暴露本机 `png_path` 绝对路径。
///
/// `render_readback_target` 默认格式为 `png_path`（省略 `format` 时亦按 `png_path` 处理），
/// 在跨设备 HTTP 模式下默认禁止该格式以防止泄露宿主机本地绝对路径。
#[must_use]
pub fn is_cross_device_blocked_readback(tool_name: &str, arguments: &Value) -> bool {
    if tool_name != "render_readback_target" {
        return false;
    }
    match arguments.get("format").and_then(Value::as_str) {
        None => true,
        Some(fmt) => matches!(
            fmt.to_ascii_lowercase().as_str(),
            "png_path" | "pngpath" | "png-path"
        ),
    }
}

/// 在跨设备 HTTP 模式下对原始 JSON-RPC `tools/call` 请求体实施本机 `png_path` 路径防泄露拦截。
fn intercept_cross_device_readback(body: &[u8]) -> Option<Value> {
    let req: Value = serde_json::from_slice(body).ok()?;
    let obj = req.as_object()?;
    if obj.get("method").and_then(Value::as_str) != Some("tools/call") {
        return None;
    }
    let id = obj.get("id")?.clone();
    let params = obj.get("params")?.as_object()?;
    let name = params.get("name")?.as_str()?;
    let args = params
        .get("arguments")
        .cloned()
        .unwrap_or_else(|| json!({}));
    if !is_cross_device_blocked_readback(name, &args) {
        return None;
    }
    let err = JsonRpcError::new(
        -32003,
        format!(
            "{CROSS_DEVICE_PNG_PATH_FORBIDDEN_CODE}: render_readback_target format `png_path` is disabled in CrossDeviceHttp mode; use `stats_only` or `inline_png`"
        ),
    )
    .with_data(json!({
        "code": CROSS_DEVICE_PNG_PATH_FORBIDDEN_CODE,
        "tool": name,
        "allowedFormats": ["stats_only", "inline_png"],
    }));
    Some(jsonrpc_err_response(id, &err))
}

/// 默认最大 HTTP 请求体大小（16 MiB）。
pub const DEFAULT_MAX_BODY_BYTES: usize = 16 * 1024 * 1024;

/// 默认单连接读取超时。
pub const DEFAULT_READ_TIMEOUT: Duration = Duration::from_secs(5);

/// 默认单行 HTTP 请求行 / 请求头最大字节数（8 KiB）。
pub const DEFAULT_MAX_HEADER_BYTES: usize = 8 * 1024;

/// 默认单次 HTTP 请求允许的最大请求头数量。
pub const DEFAULT_MAX_HEADERS: usize = 64;

/// 默认最大并发连接数上限。
pub const DEFAULT_MAX_CONCURRENT_CONNECTIONS: usize = 64;

/// Streamable HTTP / SSE MCP 服务端配置。
#[derive(Clone, Debug)]
pub struct McpHttpConfig {
    /// 监听绑定地址（回环模式通常为 `127.0.0.1:0` 或固定端口；跨设备模式为固定监听地址）。
    pub bind_addr: SocketAddr,
    /// MCP 协议路由路径（默认 `"/mcp"`）。
    pub endpoint_path: String,
    /// 网络暴露模式（本机回环 / 跨设备）。
    pub exposure: NetworkExposureMode,
    /// 本机回环模式下是否同样强制要求 Bearer Token 鉴权（跨设备模式始终强制要求）。
    pub require_token_on_loopback: bool,
    /// 跨设备模式下允许的 `Host` 白名单（留空则放行匹配监听端口的合法 Host）。
    pub allowed_hosts: Vec<String>,
    /// 除本机回环外额外允许的 `Origin` 白名单。
    pub allowed_origins: Vec<String>,
    /// 单次 HTTP 请求体最大允许字节数。
    pub max_body_bytes: usize,
    /// 连接读取超时。
    pub read_timeout: Duration,
}

impl McpHttpConfig {
    /// 构造仅本机回环监听配置（`port = 0` 表示系统分配空闲端口）。
    #[must_use]
    pub fn loopback(port: u16) -> Self {
        Self {
            bind_addr: SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), port),
            endpoint_path: "/mcp".to_owned(),
            exposure: NetworkExposureMode::LoopbackOnly,
            require_token_on_loopback: false,
            allowed_hosts: Vec::new(),
            allowed_origins: Vec::new(),
            max_body_bytes: DEFAULT_MAX_BODY_BYTES,
            read_timeout: DEFAULT_READ_TIMEOUT,
        }
    }

    /// 构造跨设备监听配置（强制要求非空持久化/高熵 Bearer Token）。
    #[must_use]
    pub fn cross_device(bind_addr: SocketAddr) -> Self {
        Self {
            bind_addr,
            endpoint_path: "/mcp".to_owned(),
            exposure: NetworkExposureMode::CrossDevice,
            require_token_on_loopback: false,
            allowed_hosts: Vec::new(),
            allowed_origins: Vec::new(),
            max_body_bytes: DEFAULT_MAX_BODY_BYTES,
            read_timeout: DEFAULT_READ_TIMEOUT,
        }
    }

    /// 设置允许的 `Host` 白名单。
    #[must_use]
    pub fn with_allowed_hosts(mut self, hosts: Vec<String>) -> Self {
        self.allowed_hosts = hosts;
        self
    }

    /// 设置额外允许的 `Origin` 白名单。
    #[must_use]
    pub fn with_allowed_origins(mut self, origins: Vec<String>) -> Self {
        self.allowed_origins = origins;
        self
    }

    /// 设置本机回环模式下是否强制要求 Bearer Token 鉴权。
    #[must_use]
    pub const fn with_require_token_on_loopback(mut self, required: bool) -> Self {
        self.require_token_on_loopback = required;
        self
    }

    /// 自定义 MCP 协议路由路径。
    #[must_use]
    pub fn with_endpoint_path(mut self, path: impl Into<String>) -> Self {
        self.endpoint_path = path.into();
        self
    }
}

struct ServerShared {
    dispatcher: Arc<McpDispatcher>,
    auth_policy: HttpAuthPolicy,
    endpoint_path: String,
    max_body_bytes: usize,
    shutdown: AtomicBool,
    active_connections: AtomicUsize,
}

struct ActiveConnectionGuard {
    shared: Arc<ServerShared>,
}

impl Drop for ActiveConnectionGuard {
    fn drop(&mut self) {
        self.shared
            .active_connections
            .fetch_sub(1, Ordering::AcqRel);
    }
}

/// 运行中的 Streamable HTTP / SSE MCP 服务端句柄。
///
/// 离开作用域时自动触发优雅关闭并等待监听线程退出。
pub struct McpHttpServer {
    local_addr: SocketAddr,
    shared: Arc<ServerShared>,
    accept_thread: Option<JoinHandle<()>>,
}

impl McpHttpServer {
    /// 启动 Streamable HTTP / SSE MCP 服务端。
    ///
    /// 跨设备模式下会强制校验 `token_store` 必须持有非空高熵令牌，否则拒绝启动。
    pub fn start(
        config: McpHttpConfig,
        dispatcher: Arc<McpDispatcher>,
        token_store: TokenStore,
    ) -> io::Result<Self> {
        if (config.exposure == NetworkExposureMode::CrossDevice || config.require_token_on_loopback)
            && !token_store.has_token()
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "MCP server requires a non-empty Bearer token in current exposure/auth mode",
            ));
        }
        if config.exposure == NetworkExposureMode::LoopbackOnly
            && !config.bind_addr.ip().is_loopback()
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "loopback-only MCP server must bind to a loopback address",
            ));
        }

        let listener = TcpListener::bind(config.bind_addr)?;
        let local_addr = listener.local_addr()?;
        listener.set_nonblocking(true)?;

        let auth_policy = HttpAuthPolicy {
            exposure: config.exposure,
            require_token_on_loopback: config.require_token_on_loopback,
            allowed_hosts: config.allowed_hosts,
            allowed_origins: config.allowed_origins,
            token_store,
        };

        let shared = Arc::new(ServerShared {
            dispatcher,
            auth_policy,
            endpoint_path: config.endpoint_path,
            max_body_bytes: config.max_body_bytes,
            shutdown: AtomicBool::new(false),
            active_connections: AtomicUsize::new(0),
        });

        let accept_shared = Arc::clone(&shared);
        let read_timeout = config.read_timeout;
        let bound_port = local_addr.port();
        let accept_thread = thread::Builder::new()
            .name("unbound-mcp-http".to_owned())
            .spawn(move || {
                while !accept_shared.shutdown.load(Ordering::Acquire) {
                    match listener.accept() {
                        Ok((mut stream, _peer)) => {
                            let _ = stream.set_read_timeout(Some(read_timeout));
                            let _ = stream.set_write_timeout(Some(read_timeout));
                            let prev = accept_shared
                                .active_connections
                                .fetch_add(1, Ordering::AcqRel);
                            if prev >= DEFAULT_MAX_CONCURRENT_CONNECTIONS {
                                accept_shared
                                    .active_connections
                                    .fetch_sub(1, Ordering::AcqRel);
                                write_json_response(
                                    &mut stream,
                                    503,
                                    "Service Unavailable",
                                    &json!({ "error": "too many concurrent connections" }),
                                );
                                continue;
                            }
                            let conn_shared = Arc::clone(&accept_shared);
                            thread::spawn(move || {
                                let _guard = ActiveConnectionGuard {
                                    shared: Arc::clone(&conn_shared),
                                };
                                if let Err(err) = handle_http_connection(
                                    stream,
                                    TransportPeerKind::Tcp(bound_port),
                                    &conn_shared,
                                ) {
                                    debug!(error = %err, "MCP HTTP connection closed with error");
                                }
                            });
                        }
                        Err(err) if err.kind() == io::ErrorKind::WouldBlock => {
                            thread::sleep(Duration::from_millis(5));
                        }
                        Err(err) => {
                            if !accept_shared.shutdown.load(Ordering::Acquire) {
                                warn!(error = %err, "MCP HTTP accept loop terminated");
                            }
                            break;
                        }
                    }
                }
            })?;

        Ok(Self {
            local_addr,
            shared,
            accept_thread: Some(accept_thread),
        })
    }

    /// 返回实际绑定的本地套接字地址。
    #[must_use]
    pub const fn local_addr(&self) -> SocketAddr {
        self.local_addr
    }

    /// 返回完整 MCP 端点 URL（例如 `http://127.0.0.1:18420/mcp`）。
    #[must_use]
    pub fn endpoint_url(&self) -> String {
        format!("http://{}{}", self.local_addr, self.shared.endpoint_path)
    }

    /// 获取关联的令牌存储（支持运行期立即轮换令牌）。
    #[must_use]
    pub fn token_store(&self) -> &TokenStore {
        &self.shared.auth_policy.token_store
    }

    /// 主动通知服务端停止接受新连接并等待监听线程退出。
    pub fn shutdown(&mut self) {
        self.shared.shutdown.store(true, Ordering::Release);
        if let Some(handle) = self.accept_thread.take() {
            let _ = handle.join();
        }
    }
}

impl Drop for McpHttpServer {
    fn drop(&mut self) {
        self.shutdown();
    }
}

struct ParsedHttpRequest {
    method: String,
    target: String,
    headers: HashMap<String, String>,
    body: Vec<u8>,
}

fn read_bounded_line<R: BufRead>(reader: &mut R, max_bytes: usize) -> Result<String, String> {
    let mut buf = Vec::new();
    loop {
        let available = reader
            .fill_buf()
            .map_err(|e| format!("read line failed: {e}"))?;
        if available.is_empty() {
            break;
        }
        if let Some(pos) = available.iter().position(|&b| b == b'\n') {
            let take_len = pos + 1;
            if buf.len() + take_len > max_bytes {
                return Err("HTTP header line too long".to_owned());
            }
            buf.extend_from_slice(&available[..take_len]);
            reader.consume(take_len);
            break;
        }
        let avail_len = available.len();
        if buf.len() + avail_len > max_bytes {
            return Err("HTTP header line too long".to_owned());
        }
        buf.extend_from_slice(available);
        reader.consume(avail_len);
    }
    String::from_utf8(buf).map_err(|_| "invalid UTF-8 in HTTP header".to_owned())
}

fn read_http_request<R: Read>(
    stream: &mut R,
    max_body_bytes: usize,
) -> Result<ParsedHttpRequest, String> {
    let mut reader = BufReader::new(stream);
    let request_line = read_bounded_line(&mut reader, DEFAULT_MAX_HEADER_BYTES)?;
    if request_line.is_empty() {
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
        let line = read_bounded_line(&mut reader, DEFAULT_MAX_HEADER_BYTES)?;
        if line.is_empty() {
            break;
        }
        let trimmed = line.trim_end_matches(['\r', '\n']);
        if trimmed.is_empty() {
            break;
        }
        if headers.len() >= DEFAULT_MAX_HEADERS {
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
    if content_length > max_body_bytes {
        return Err("request body too large".to_owned());
    }
    let mut body = vec![0u8; content_length];
    if content_length > 0 {
        reader
            .read_exact(&mut body)
            .map_err(|e| format!("read body failed: {e}"))?;
    }

    Ok(ParsedHttpRequest {
        method,
        target,
        headers,
        body,
    })
}

fn handle_http_connection<S: Read + Write>(
    mut stream: S,
    peer: TransportPeerKind,
    shared: &ServerShared,
) -> Result<(), String> {
    let req = match read_http_request(&mut stream, shared.max_body_bytes) {
        Ok(r) => r,
        Err(err) => {
            write_json_response(&mut stream, 400, "Bad Request", &json!({ "error": err }));
            return Ok(());
        }
    };

    let host_header = req.headers.get("host").map(String::as_str);
    let origin_header = req.headers.get("origin").map(String::as_str);
    let auth_header = req.headers.get("authorization").map(String::as_str);

    if let Err(auth_err) =
        shared
            .auth_policy
            .validate_request(peer, host_header, origin_header, auth_header)
    {
        write_json_response(
            &mut stream,
            auth_err.status_code(),
            auth_err.reason_phrase(),
            &json!({ "error": auth_err.message() }),
        );
        return Ok(());
    }

    let path = req
        .target
        .split_once('?')
        .map_or(req.target.as_str(), |(p, _)| p);

    if path == "/health" && req.method == "GET" {
        write_json_response(&mut stream, 200, "OK", &json!({ "ok": true }));
        return Ok(());
    }

    if path == shared.endpoint_path {
        match req.method.as_str() {
            "POST" => {
                let wants_sse = prefers_sse(req.headers.get("accept").map(String::as_str));
                let response = if shared.auth_policy.exposure == NetworkExposureMode::CrossDevice {
                    intercept_cross_device_readback(&req.body)
                        .or_else(|| shared.dispatcher.handle_bytes(&req.body))
                } else {
                    shared.dispatcher.handle_bytes(&req.body)
                };
                match response {
                    Some(val) if wants_sse => {
                        let payload =
                            serde_json::to_string(&val).unwrap_or_else(|_| "{}".to_owned());
                        let sse_body = format!("event: message\ndata: {payload}\n\n");
                        write_sse_response(&mut stream, sse_body.as_bytes());
                    }
                    Some(val) => {
                        write_json_response(&mut stream, 200, "OK", &val);
                    }
                    None => {
                        write_raw_response(
                            &mut stream,
                            202,
                            "Accepted",
                            "application/json; charset=utf-8",
                            b"{}",
                        );
                    }
                }
                return Ok(());
            }
            "GET" => {
                let accept = req.headers.get("accept").map(String::as_str).unwrap_or("");
                if accept.to_ascii_lowercase().contains("text/event-stream") {
                    let sse_body = format!("event: endpoint\ndata: {}\n\n", shared.endpoint_path);
                    write_sse_response(&mut stream, sse_body.as_bytes());
                } else {
                    write_json_response(
                        &mut stream,
                        406,
                        "Not Acceptable",
                        &json!({ "error": "GET on MCP endpoint requires Accept: text/event-stream" }),
                    );
                }
                return Ok(());
            }
            _ => {
                write_json_response(
                    &mut stream,
                    405,
                    "Method Not Allowed",
                    &json!({ "error": "method not allowed on MCP endpoint" }),
                );
                return Ok(());
            }
        }
    }

    write_json_response(
        &mut stream,
        404,
        "Not Found",
        &json!({ "error": "endpoint not found" }),
    );
    Ok(())
}

fn prefers_sse(accept_header: Option<&str>) -> bool {
    let Some(accept) = accept_header else {
        return false;
    };
    let lower = accept.to_ascii_lowercase();
    lower.contains("text/event-stream") && !lower.contains("application/json")
}

fn write_raw_response<W: Write>(
    stream: &mut W,
    status: u16,
    reason: &str,
    content_type: &str,
    body: &[u8],
) {
    let header = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\nCache-Control: no-store\r\n\r\n",
        body.len()
    );
    let _ = stream.write_all(header.as_bytes());
    let _ = stream.write_all(body);
    let _ = stream.flush();
}

fn write_json_response<W: Write>(stream: &mut W, status: u16, reason: &str, value: &Value) {
    let bytes = serde_json::to_vec(value).unwrap_or_else(|_| b"{}".to_vec());
    write_raw_response(
        stream,
        status,
        reason,
        "application/json; charset=utf-8",
        &bytes,
    );
}

fn write_sse_response<W: Write>(stream: &mut W, body: &[u8]) {
    write_raw_response(stream, 200, "OK", "text/event-stream; charset=utf-8", body);
}
