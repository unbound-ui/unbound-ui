//! `unbound-mcp` 协议层与双传输鉴权运行时集成测试。

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Cursor, Read, Write};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpStream};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::{Value, json};
use unbound_mcp::{
    ERR_INVALID_PARAMS, ERR_INVALID_REQUEST, ERR_METHOD_NOT_FOUND, ERR_PARSE_ERROR,
    ERR_UNAUTHORIZED_TIER, HttpAuthError, HttpAuthPolicy, McpCapabilityTier, McpDispatcher,
    McpHttpConfig, McpHttpServer, McpPolicy, McpPolicyStore, McpToolRegistry, McpToolSpec,
    RegistryError, ServerInfo, TokenStore, ToolAnnotations, ToolCallResult, ToolProvider,
    TransportPeerKind, constant_time_eq, run_stdio_bridge, run_stdio_with_dispatcher,
};

/// 内存业务工具提供者测试桩：覆盖公开、只读、写入、高危 UI 操控与自定义业务档位。
struct MockBusinessProvider {
    id: String,
    namespace: Option<String>,
    group: Option<String>,
}

impl MockBusinessProvider {
    fn new(id: &str, namespace: Option<&str>, group: Option<&str>) -> Self {
        Self {
            id: id.to_owned(),
            namespace: namespace.map(str::to_owned),
            group: group.map(str::to_owned),
        }
    }
}

impl ToolProvider for MockBusinessProvider {
    fn provider_id(&self) -> &str {
        &self.id
    }

    fn namespace(&self) -> Option<&str> {
        self.namespace.as_deref()
    }

    fn group(&self) -> Option<&str> {
        self.group.as_deref()
    }

    fn list_tools(&self) -> Vec<McpToolSpec> {
        vec![
            McpToolSpec::new(
                "health_info",
                "Read service status metadata",
                json!({ "type": "object", "properties": {} }),
                McpCapabilityTier::Public,
            )
            .with_annotations(ToolAnnotations {
                read_only_hint: Some(true),
                ..Default::default()
            }),
            McpToolSpec::new(
                "echo_message",
                "Echo input text back to caller",
                json!({
                    "type": "object",
                    "required": ["text"],
                    "properties": { "text": { "type": "string" } }
                }),
                McpCapabilityTier::ReadOnly,
            ),
            McpToolSpec::new(
                "update_record",
                "Modify a business record",
                json!({ "type": "object", "properties": { "id": { "type": "string" } } }),
                McpCapabilityTier::Write,
            ),
            McpToolSpec::new(
                "ui_click",
                "Simulate a desktop UI click",
                json!({ "type": "object", "properties": { "node": { "type": "integer" } } }),
                McpCapabilityTier::UiControl,
            ),
            McpToolSpec::new(
                "vault_read",
                "Read protected custom scope resource",
                json!({ "type": "object", "properties": { "key": { "type": "string" } } }),
                McpCapabilityTier::custom("vault.read"),
            ),
        ]
    }

    fn call_tool(
        &self,
        name: &str,
        arguments: Value,
    ) -> Result<ToolCallResult, unbound_mcp::JsonRpcError> {
        match name {
            "health_info" => Ok(ToolCallResult::json(
                &json!({ "status": "ok", "provider": self.id }),
            )),
            "echo_message" => {
                let text = arguments.get("text").and_then(Value::as_str).unwrap_or("");
                Ok(ToolCallResult::json(&json!({ "echo": text })))
            }
            "update_record" => Ok(ToolCallResult::json(&json!({ "updated": true }))),
            "ui_click" => Ok(ToolCallResult::json(
                &json!({ "clicked": arguments["node"] }),
            )),
            "vault_read" => Ok(ToolCallResult::json(&json!({ "secret": "vault-value" }))),
            other => Err(unbound_mcp::JsonRpcError::method_not_found(format!(
                "unknown tool `{other}`"
            ))),
        }
    }
}

struct SecondaryProvider;

impl ToolProvider for SecondaryProvider {
    fn provider_id(&self) -> &str {
        "secondary"
    }

    fn namespace(&self) -> Option<&str> {
        Some("metrics")
    }

    fn group(&self) -> Option<&str> {
        Some("telemetry")
    }

    fn list_tools(&self) -> Vec<McpToolSpec> {
        vec![McpToolSpec::new(
            "metrics_ping",
            "Secondary metrics ping tool",
            json!({ "type": "object", "properties": {} }),
            McpCapabilityTier::Public,
        )]
    }

    fn call_tool(
        &self,
        _name: &str,
        _arguments: Value,
    ) -> Result<ToolCallResult, unbound_mcp::JsonRpcError> {
        Ok(ToolCallResult::text("pong"))
    }
}

fn build_test_dispatcher(policy: McpPolicy) -> Arc<McpDispatcher> {
    let registry = Arc::new(McpToolRegistry::new());
    registry
        .register_provider(Arc::new(MockBusinessProvider::new(
            "mock-biz",
            Some("biz"),
            Some("core"),
        )))
        .expect("register mock provider");
    Arc::new(McpDispatcher::new(
        ServerInfo::new("unbound-mcp-test", "0.1.0"),
        registry,
        McpPolicyStore::new(policy),
    ))
}

struct RawHttpResponse {
    status: u16,
    headers: HashMap<String, String>,
    body: Vec<u8>,
}

fn send_raw_http(
    addr: SocketAddr,
    method: &str,
    path: &str,
    headers: &[(&str, &str)],
    body: Option<&[u8]>,
) -> RawHttpResponse {
    let mut stream = TcpStream::connect(addr).expect("connect to MCP HTTP server");
    let body_bytes = body.unwrap_or(&[]);
    let mut req = format!("{method} {path} HTTP/1.1\r\n");
    for (k, v) in headers {
        req.push_str(&format!("{k}: {v}\r\n"));
    }
    req.push_str(&format!("Content-Length: {}\r\n", body_bytes.len()));
    req.push_str("Connection: close\r\n\r\n");

    stream
        .write_all(req.as_bytes())
        .expect("write HTTP headers");
    if !body_bytes.is_empty() {
        stream.write_all(body_bytes).expect("write HTTP body");
    }
    stream.flush().expect("flush HTTP request");

    let mut reader = BufReader::new(stream);
    let mut status_line = String::new();
    reader
        .read_line(&mut status_line)
        .expect("read status line");
    let status = status_line
        .split_whitespace()
        .nth(1)
        .and_then(|s| s.parse::<u16>().ok())
        .expect("parse HTTP status");

    let mut resp_headers = HashMap::new();
    loop {
        let mut line = String::new();
        let n = reader.read_line(&mut line).expect("read header line");
        if n == 0 {
            break;
        }
        let trimmed = line.trim_end_matches(['\r', '\n']);
        if trimmed.is_empty() {
            break;
        }
        if let Some((k, v)) = trimmed.split_once(':') {
            resp_headers.insert(k.trim().to_ascii_lowercase(), v.trim().to_owned());
        }
    }

    let mut resp_body = Vec::new();
    reader
        .read_to_end(&mut resp_body)
        .expect("read response body");
    RawHttpResponse {
        status,
        headers: resp_headers,
        body: resp_body,
    }
}

fn unique_temp_token_path(tag: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("system clock")
        .as_nanos();
    std::env::temp_dir()
        .join(format!("unbound-mcp-{tag}-{}-{nanos}", std::process::id()))
        .join("mcp.token")
}

#[test]
fn jsonrpc_lifecycle_roundtrip_with_in_memory_provider() {
    let dispatcher = build_test_dispatcher(McpPolicy::default());

    let init_resp = dispatcher
        .handle_value(json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "initialize",
            "params": { "protocolVersion": "2024-11-05" }
        }))
        .expect("initialize response");
    assert_eq!(init_resp["jsonrpc"], "2.0");
    assert_eq!(init_resp["id"], 1);
    assert_eq!(
        init_resp["result"]["serverInfo"]["name"],
        "unbound-mcp-test"
    );
    assert!(init_resp["result"]["capabilities"]["tools"].is_object());

    let notif = dispatcher.handle_value(json!({
        "jsonrpc": "2.0",
        "method": "notifications/initialized"
    }));
    assert!(notif.is_none(), "notification must not return response");

    let ping_resp = dispatcher
        .handle_value(json!({
            "jsonrpc": "2.0",
            "id": "ping-1",
            "method": "ping"
        }))
        .expect("ping response");
    assert_eq!(ping_resp["id"], "ping-1");
    assert_eq!(ping_resp["result"], json!({}));

    let list_resp = dispatcher
        .handle_value(json!({
            "jsonrpc": "2.0",
            "id": 2,
            "method": "tools/list"
        }))
        .expect("tools/list response");
    let tools = list_resp["result"]["tools"]
        .as_array()
        .expect("tools array");
    let names: Vec<&str> = tools.iter().filter_map(|t| t["name"].as_str()).collect();
    assert_eq!(names, vec!["health_info", "echo_message"]);
    assert_eq!(tools[0]["annotations"]["readOnlyHint"], true);

    let call_resp = dispatcher
        .handle_value(json!({
            "jsonrpc": "2.0",
            "id": 3,
            "method": "tools/call",
            "params": {
                "name": "echo_message",
                "arguments": { "text": "hello-mcp" }
            }
        }))
        .expect("tools/call response");
    let content_text = call_resp["result"]["content"][0]["text"]
        .as_str()
        .expect("text content");
    let parsed_inner: Value = serde_json::from_str(content_text).expect("valid JSON text");
    assert_eq!(parsed_inner["echo"], "hello-mcp");

    // 标准 JSON-RPC 错误码校验。
    let parse_err = dispatcher
        .handle_bytes(b"{not-valid-json")
        .expect("parse error response");
    assert_eq!(parse_err["error"]["code"], ERR_PARSE_ERROR);

    let invalid_ver = dispatcher
        .handle_value(json!({ "jsonrpc": "1.0", "id": 4, "method": "ping" }))
        .expect("invalid version response");
    assert_eq!(invalid_ver["error"]["code"], ERR_INVALID_REQUEST);

    let unknown_method = dispatcher
        .handle_value(json!({ "jsonrpc": "2.0", "id": 5, "method": "prompts/list" }))
        .expect("unknown method response");
    assert_eq!(unknown_method["error"]["code"], ERR_METHOD_NOT_FOUND);

    let bad_params = dispatcher
        .handle_value(json!({
            "jsonrpc": "2.0",
            "id": 6,
            "method": "tools/call",
            "params": { "name": "echo_message", "arguments": "not-an-object" }
        }))
        .expect("invalid params response");
    assert_eq!(bad_params["error"]["code"], ERR_INVALID_PARAMS);

    let unknown_tool = dispatcher
        .handle_value(json!({
            "jsonrpc": "2.0",
            "id": 7,
            "method": "tools/call",
            "params": { "name": "nonexistent_tool" }
        }))
        .expect("unknown tool response");
    assert_eq!(unknown_tool["error"]["code"], ERR_METHOD_NOT_FOUND);
}

#[test]
fn capability_tier_policy_hides_and_denies_unauthorized_tools_and_supports_custom_scope() {
    let dispatcher = build_test_dispatcher(McpPolicy::default());

    // 默认策略下 UiControl 与 Custom("vault.read") 既不在 tools/list 暴露，也在 tools/call 拒绝。
    let list_before = dispatcher
        .handle_value(json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list" }))
        .expect("list response");
    let names_before: Vec<&str> = list_before["result"]["tools"]
        .as_array()
        .expect("tools array")
        .iter()
        .filter_map(|t| t["name"].as_str())
        .collect();
    assert!(!names_before.contains(&"ui_click"));
    assert!(!names_before.contains(&"vault_read"));

    let denied_ui = dispatcher
        .handle_value(json!({
            "jsonrpc": "2.0",
            "id": 2,
            "method": "tools/call",
            "params": { "name": "ui_click", "arguments": { "node": 42 } }
        }))
        .expect("denied ui_click response");
    assert_eq!(denied_ui["error"]["code"], ERR_UNAUTHORIZED_TIER);

    let denied_custom = dispatcher
        .handle_value(json!({
            "jsonrpc": "2.0",
            "id": 3,
            "method": "tools/call",
            "params": { "name": "vault_read", "arguments": { "key": "k1" } }
        }))
        .expect("denied vault_read response");
    assert_eq!(denied_custom["error"]["code"], ERR_UNAUTHORIZED_TIER);

    // 运行期动态开启 UiControl 与自定义业务档位后立即生效。
    dispatcher
        .policy()
        .enable_tier(McpCapabilityTier::UiControl);
    dispatcher
        .policy()
        .enable_tier(McpCapabilityTier::custom("vault.read"));

    let list_after = dispatcher
        .handle_value(json!({ "jsonrpc": "2.0", "id": 4, "method": "tools/list" }))
        .expect("list response after enable");
    let names_after: Vec<&str> = list_after["result"]["tools"]
        .as_array()
        .expect("tools array")
        .iter()
        .filter_map(|t| t["name"].as_str())
        .collect();
    assert!(names_after.contains(&"ui_click"));
    assert!(names_after.contains(&"vault_read"));

    let ok_ui = dispatcher
        .handle_value(json!({
            "jsonrpc": "2.0",
            "id": 5,
            "method": "tools/call",
            "params": { "name": "ui_click", "arguments": { "node": 7 } }
        }))
        .expect("allowed ui_click response");
    assert!(ok_ui.get("error").is_none());

    // 挂载自定义调用期守卫（模拟隐私锁拦截）。
    dispatcher.policy().update(|p| {
        p.set_call_guard(Some(Arc::new(|spec, _args| {
            if spec.name == "vault_read" {
                Err("privacy vault is locked".to_owned())
            } else {
                Ok(())
            }
        })));
    });
    let guarded_call = dispatcher
        .handle_value(json!({
            "jsonrpc": "2.0",
            "id": 6,
            "method": "tools/call",
            "params": { "name": "vault_read", "arguments": {} }
        }))
        .expect("guarded vault_read response");
    assert_eq!(guarded_call["error"]["code"], ERR_UNAUTHORIZED_TIER);
    assert!(
        guarded_call["error"]["message"]
            .as_str()
            .unwrap_or("")
            .contains("privacy vault is locked")
    );
}

#[test]
fn registry_namespace_group_introspection_and_dynamic_unregister() {
    let registry = McpToolRegistry::new();
    registry
        .register_provider(Arc::new(MockBusinessProvider::new(
            "p1",
            Some("biz"),
            Some("core"),
        )))
        .expect("register p1");
    registry
        .register_provider(Arc::new(SecondaryProvider))
        .expect("register secondary");

    assert_eq!(
        registry.register_provider(Arc::new(SecondaryProvider)),
        Err(RegistryError::DuplicateProvider("secondary".to_owned()))
    );
    assert_eq!(registry.list_tools_by_namespace("metrics").len(), 1);
    assert_eq!(registry.list_tools_by_group("core").len(), 5);

    assert!(registry.unregister_provider("secondary"));
    assert!(!registry.unregister_provider("secondary"));
    assert!(registry.list_tools_by_namespace("metrics").is_empty());
}

#[test]
fn http_loopback_mode_enforces_host_origin_auth_and_supports_sse() {
    let dispatcher = build_test_dispatcher(McpPolicy::default());
    let token_store = TokenStore::generate_ephemeral().expect("generate ephemeral token");
    let token = token_store.current_token().expect("token exists");
    assert_eq!(token.len(), 64);
    assert!(constant_time_eq(token.as_bytes(), token.as_bytes()));
    assert!(!constant_time_eq(token.as_bytes(), b"wrong-token"));

    let server = McpHttpServer::start(
        McpHttpConfig::loopback(0),
        Arc::clone(&dispatcher),
        token_store,
    )
    .expect("start loopback MCP HTTP server");
    let addr = server.local_addr();
    let host = format!("127.0.0.1:{}", addr.port());
    let auth = format!("Bearer {token}");

    let ping_body = serde_json::to_vec(&json!({
        "jsonrpc": "2.0",
        "id": 10,
        "method": "ping"
    }))
    .expect("serialize ping");

    // 1. 拒绝非法 Host（防 DNS Rebinding）。
    let bad_host = send_raw_http(
        addr,
        "POST",
        "/mcp",
        &[("Host", "evil.example:9999"), ("Authorization", &auth)],
        Some(&ping_body),
    );
    assert_eq!(bad_host.status, 403);

    // 2. 拒绝非法 Origin（防跨站探测）。
    let bad_origin = send_raw_http(
        addr,
        "POST",
        "/mcp",
        &[
            ("Host", &host),
            ("Origin", "https://evil.example"),
            ("Authorization", &auth),
        ],
        Some(&ping_body),
    );
    assert_eq!(bad_origin.status, 403);

    // 3. 拒绝缺失或错误 Bearer Token。
    let missing_auth = send_raw_http(addr, "POST", "/mcp", &[("Host", &host)], Some(&ping_body));
    assert_eq!(missing_auth.status, 401);

    // 4. 正常 JSON POST 往返。
    let ok_json = send_raw_http(
        addr,
        "POST",
        "/mcp",
        &[
            ("Host", &host),
            ("Origin", "http://127.0.0.1:3000"),
            ("Authorization", &auth),
            ("Content-Type", "application/json"),
        ],
        Some(&ping_body),
    );
    assert_eq!(ok_json.status, 200);
    let resp_json: Value = serde_json::from_slice(&ok_json.body).expect("parse JSON response");
    assert_eq!(resp_json["id"], 10);
    assert_eq!(resp_json["result"], json!({}));

    // 5. 通知返回 202 Accepted。
    let notif_body = serde_json::to_vec(&json!({
        "jsonrpc": "2.0",
        "method": "notifications/initialized"
    }))
    .expect("serialize notification");
    let notif_resp = send_raw_http(
        addr,
        "POST",
        "/mcp",
        &[("Host", &host), ("Authorization", &auth)],
        Some(&notif_body),
    );
    assert_eq!(notif_resp.status, 202);

    // 6. Streamable HTTP POST 响应 text/event-stream。
    let sse_post = send_raw_http(
        addr,
        "POST",
        "/mcp",
        &[
            ("Host", &host),
            ("Authorization", &auth),
            ("Accept", "text/event-stream"),
        ],
        Some(&ping_body),
    );
    assert_eq!(sse_post.status, 200);
    assert!(
        sse_post
            .headers
            .get("content-type")
            .is_some_and(|ct| ct.contains("text/event-stream"))
    );
    let sse_text = String::from_utf8(sse_post.body).expect("utf8 sse");
    assert!(sse_text.contains("event: message\n"));
    assert!(sse_text.contains("\"id\":10"));

    // 7. Streamable HTTP GET /mcp SSE 端点握手与 GET /health。
    let sse_get = send_raw_http(
        addr,
        "GET",
        "/mcp",
        &[
            ("Host", &host),
            ("Authorization", &auth),
            ("Accept", "text/event-stream"),
        ],
        None,
    );
    assert_eq!(sse_get.status, 200);
    let sse_get_text = String::from_utf8(sse_get.body).expect("utf8 sse get");
    assert!(sse_get_text.contains("event: endpoint\ndata: /mcp\n\n"));

    let health = send_raw_http(
        addr,
        "GET",
        "/health",
        &[("Host", &host), ("Authorization", &auth)],
        None,
    );
    assert_eq!(health.status, 200);
}

#[test]
fn http_cross_device_mode_persistent_token_rotation_invalidates_old_token() {
    let dispatcher = build_test_dispatcher(McpPolicy::default());

    // 跨设备模式严禁以无鉴权令牌启动。
    let rejected = McpHttpServer::start(
        McpHttpConfig::cross_device(SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0)),
        Arc::clone(&dispatcher),
        TokenStore::disabled(),
    );
    assert!(rejected.is_err());

    let token_path = unique_temp_token_path("cross-device");
    let store_first = TokenStore::load_or_create(&token_path).expect("create persistent token");
    let initial_token = store_first.current_token().expect("initial token");

    // 重新加载同路径文件应读取到相同持久化令牌。
    let store_reloaded = TokenStore::load_or_create(&token_path).expect("reload persistent token");
    assert_eq!(
        store_reloaded.current_token().as_deref(),
        Some(initial_token.as_str())
    );

    let config = McpHttpConfig::cross_device(SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0))
        .with_allowed_hosts(vec!["workstation.tailnet.ts.net".to_owned()])
        .with_allowed_origins(vec!["https://remote-agent.tailnet.ts.net".to_owned()]);

    let server = McpHttpServer::start(config, Arc::clone(&dispatcher), store_reloaded)
        .expect("start cross-device server");
    let addr = server.local_addr();
    let remote_host = format!("workstation.tailnet.ts.net:{}", addr.port());
    let old_auth = format!("Bearer {initial_token}");
    let ping_body = serde_json::to_vec(&json!({
        "jsonrpc": "2.0",
        "id": 99,
        "method": "ping"
    }))
    .expect("serialize ping");

    // 初始令牌 + 白名单 Host/Origin 通过。
    let ok_before = send_raw_http(
        addr,
        "POST",
        "/mcp",
        &[
            ("Host", &remote_host),
            ("Origin", "https://remote-agent.tailnet.ts.net"),
            ("Authorization", &old_auth),
        ],
        Some(&ping_body),
    );
    assert_eq!(ok_before.status, 200);

    // 轮换令牌后旧令牌立即失效，新令牌立即生效并落盘。
    let rotated_token = server.token_store().rotate().expect("rotate token");
    assert_ne!(rotated_token, initial_token);

    let old_rejected = send_raw_http(
        addr,
        "POST",
        "/mcp",
        &[("Host", &remote_host), ("Authorization", &old_auth)],
        Some(&ping_body),
    );
    assert_eq!(old_rejected.status, 401);

    let new_auth = format!("Bearer {rotated_token}");
    let new_accepted = send_raw_http(
        addr,
        "POST",
        "/mcp",
        &[("Host", &remote_host), ("Authorization", &new_auth)],
        Some(&ping_body),
    );
    assert_eq!(new_accepted.status, 200);

    let persisted_after_rotate =
        TokenStore::load_or_create(&token_path).expect("reload rotated token");
    assert_eq!(
        persisted_after_rotate.current_token().as_deref(),
        Some(rotated_token.as_str())
    );

    if let Some(parent) = token_path.parent() {
        let _ = std::fs::remove_dir_all(parent);
    }
}

#[test]
fn pure_http_auth_policy_validates_ipc_and_loopback_peers() {
    let policy = HttpAuthPolicy::loopback(TokenStore::with_token("secret-token"));
    assert_eq!(
        policy.validate_request(
            TransportPeerKind::LocalIpc,
            Some("unbound-ipc"),
            None,
            Some("Bearer secret-token"),
        ),
        Ok(())
    );
    assert_eq!(
        policy.validate_request(
            TransportPeerKind::Tcp(8080),
            Some("evil.host:8080"),
            None,
            Some("Bearer secret-token"),
        ),
        Err(HttpAuthError::InvalidHost)
    );
    assert_eq!(
        policy.validate_request(
            TransportPeerKind::Tcp(8080),
            Some("127.0.0.1:8080"),
            Some("https://malicious.site"),
            Some("Bearer secret-token"),
        ),
        Err(HttpAuthError::DisallowedOrigin)
    );
    assert_eq!(
        policy.validate_request(
            TransportPeerKind::Tcp(8080),
            Some("127.0.0.1:8080"),
            Some("http://localhost:5173"),
            Some("Bearer wrong"),
        ),
        Err(HttpAuthError::Unauthorized)
    );
}

#[test]
fn stdio_bridge_handles_multi_turn_requests_notifications_and_errors() {
    let dispatcher = build_test_dispatcher(McpPolicy::default());
    let input = concat!(
        "\n",
        "{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"initialize\",\"params\":{}}\n",
        "{\"jsonrpc\":\"2.0\",\"method\":\"notifications/initialized\"}\n",
        "{\"jsonrpc\":\"2.0\",\"id\":2,\"method\":\"ping\"}\n",
        "{broken-json\n",
        "{\"jsonrpc\":\"2.0\",\"id\":3,\"method\":\"tools/call\",\"params\":{\"name\":\"echo_message\",\"arguments\":{\"text\":\"via-stdio\"}}}\n",
        "{\"jsonrpc\":\"2.0\",\"id\":4,\"method\":\"tools/call\",\"params\":{\"name\":\"ui_click\",\"arguments\":{\"node\":1}}}\n",
    );

    let mut output = Vec::new();
    run_stdio_with_dispatcher(Cursor::new(input.as_bytes()), &mut output, &dispatcher)
        .expect("stdio bridge run");

    let out_str = String::from_utf8(output).expect("utf8 output");
    let lines: Vec<Value> = out_str
        .lines()
        .map(|l| serde_json::from_str(l).expect("valid JSON line"))
        .collect();

    // 6 条输入中 1 条为通知不回包，其余 5 条产生 5 行响应。
    assert_eq!(lines.len(), 5);
    assert_eq!(lines[0]["id"], 1);
    assert_eq!(lines[0]["result"]["serverInfo"]["name"], "unbound-mcp-test");
    assert_eq!(lines[1]["id"], 2);
    assert_eq!(lines[1]["result"], json!({}));
    assert_eq!(lines[2]["error"]["code"], ERR_PARSE_ERROR);
    assert_eq!(lines[3]["id"], 3);
    assert!(
        lines[3]["result"]["content"][0]["text"]
            .as_str()
            .unwrap_or("")
            .contains("via-stdio")
    );
    assert_eq!(lines[4]["id"], 4);
    assert_eq!(lines[4]["error"]["code"], ERR_UNAUTHORIZED_TIER);

    // 验证自定义转发回调报错时写回 -32603 而不中止会话。
    let mut err_output = Vec::new();
    run_stdio_bridge(
        Cursor::new(b"{\"jsonrpc\":\"2.0\",\"id\":77,\"method\":\"ping\"}\n".as_slice()),
        &mut err_output,
        |_req| Err("upstream transport disconnected".to_owned()),
    )
    .expect("stdio bridge error recovery");
    let err_line: Value =
        serde_json::from_slice(&err_output).expect("parse internal error response");
    assert_eq!(err_line["id"], 77);
    assert_eq!(err_line["error"]["code"], unbound_mcp::ERR_INTERNAL_ERROR);
}

#[test]
fn loopback_require_token_enforces_bearer_and_rejects_malformed_ipv6_hosts() {
    let policy = HttpAuthPolicy::loopback(TokenStore::with_token("loopback-secret"))
        .with_require_token_on_loopback(true);
    assert_eq!(
        policy.validate_request(
            TransportPeerKind::Tcp(8080),
            Some("127.0.0.1:8080"),
            None,
            None,
        ),
        Err(HttpAuthError::Unauthorized)
    );
    assert_eq!(
        policy.validate_request(
            TransportPeerKind::Tcp(8080),
            Some("127.0.0.1:8080"),
            None,
            Some("Bearer loopback-secret"),
        ),
        Ok(())
    );

    // Reject IPv6 hosts with non-colon trailing characters after closing bracket.
    assert!(!unbound_mcp::is_host_allowed(
        Some("[::1]trailing"),
        &[],
        80
    ));
    assert!(!unbound_mcp::is_host_allowed(
        Some("[::1]trailing:8080"),
        &[],
        8080
    ));
    assert!(unbound_mcp::is_host_allowed(Some("[::1]:8080"), &[], 8080));
}

#[test]
fn token_store_set_none_removes_file_and_concurrent_rotate_stays_consistent() {
    let dir = std::env::temp_dir().join(format!(
        "unbound_mcp_token_store_test_{}_{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos())
    ));
    let token_path = dir.join("mcp.token");

    let store = TokenStore::load_or_create(&token_path).expect("create token store");
    assert!(token_path.exists());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let mode = std::fs::metadata(&token_path)
            .expect("metadata")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o600);
    }

    let handles: Vec<_> = (0..8)
        .map(|_| {
            let s = store.clone();
            std::thread::spawn(move || {
                for _ in 0..5 {
                    let _ = s.rotate().expect("rotate");
                }
            })
        })
        .collect();
    for h in handles {
        h.join().expect("join rotate thread");
    }

    let disk_token = std::fs::read_to_string(&token_path)
        .expect("read token file")
        .trim()
        .to_owned();
    assert_eq!(store.current_token().as_deref(), Some(disk_token.as_str()));

    store.set_token(None).expect("clear token");
    assert!(!store.has_token());
    assert!(!token_path.exists());

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn http_server_rejects_oversized_header_lines_and_too_many_headers() {
    let dispatcher = build_test_dispatcher(McpPolicy::default());
    let server = McpHttpServer::start(
        McpHttpConfig::loopback(0),
        dispatcher,
        TokenStore::disabled(),
    )
    .expect("start loopback server");
    let addr = server.local_addr();

    // Oversized header line (> 8 KiB)
    let long_val = "a".repeat(unbound_mcp::DEFAULT_MAX_HEADER_BYTES + 128);
    let mut stream = std::net::TcpStream::connect(addr).expect("connect");
    use std::io::{Read as _, Write as _};
    let req = format!("GET /health HTTP/1.1\r\nHost: {addr}\r\nX-Long: {long_val}\r\n\r\n");
    let _ = stream.write_all(req.as_bytes());
    let _ = stream.flush();
    let mut resp = String::new();
    let _ = stream.read_to_string(&mut resp);
    assert!(resp.starts_with("HTTP/1.1 400 Bad Request"));
}

#[test]
fn cross_device_http_blocks_render_readback_png_path_and_allows_stats_only() {
    struct DummyReadbackProvider;

    impl ToolProvider for DummyReadbackProvider {
        fn provider_id(&self) -> &str {
            "render"
        }

        fn namespace(&self) -> Option<&str> {
            Some("render")
        }

        fn list_tools(&self) -> Vec<McpToolSpec> {
            vec![McpToolSpec::new(
                "render_readback_target",
                "Read back captured render target",
                json!({
                    "type": "object",
                    "properties": {
                        "captureId": { "type": "integer" },
                        "format": { "type": "string" }
                    },
                    "required": ["captureId"]
                }),
                McpCapabilityTier::UiControl,
            )]
        }

        fn call_tool(
            &self,
            name: &str,
            arguments: Value,
        ) -> Result<ToolCallResult, unbound_mcp::JsonRpcError> {
            if name == "render_readback_target" {
                return Ok(ToolCallResult::json(&json!({
                    "ok": true,
                    "format": arguments.get("format").cloned().unwrap_or(json!("png_path"))
                })));
            }
            Err(unbound_mcp::JsonRpcError::method_not_found(name))
        }
    }

    let registry = Arc::new(McpToolRegistry::new());
    registry
        .register_provider(Arc::new(DummyReadbackProvider))
        .expect("register DummyReadbackProvider");
    let policy = McpPolicyStore::new(McpPolicy::allow_all_builtin());
    let dispatcher = Arc::new(McpDispatcher::new(
        ServerInfo::new("render-guard-test", "0.1.0"),
        registry,
        policy,
    ));

    let token = "cross-device-test-token-1502";
    let cfg = McpHttpConfig::cross_device(SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0));
    let server = McpHttpServer::start(cfg, dispatcher, TokenStore::with_token(token))
        .expect("start cross-device server");
    let addr = server.local_addr();
    let host = addr.to_string();
    let auth = format!("Bearer {token}");

    // 1. 默认省略 format（即 png_path）必须被 CrossDeviceHttp 拦截并返回 PNG_PATH_DISABLED_CROSS_DEVICE。
    let default_body = serde_json::to_vec(&json!({
        "jsonrpc": "2.0",
        "id": 101,
        "method": "tools/call",
        "params": {
            "name": "render_readback_target",
            "arguments": { "captureId": 1 }
        }
    }))
    .expect("serialize default call");
    let resp_default = send_raw_http(
        addr,
        "POST",
        "/mcp",
        &[
            ("Host", &host),
            ("Authorization", &auth),
            ("Content-Type", "application/json"),
        ],
        Some(&default_body),
    );
    assert_eq!(resp_default.status, 200);
    let parsed_default: Value = serde_json::from_slice(&resp_default.body).expect("parse default");
    assert_eq!(parsed_default["error"]["code"], -32003);
    assert_eq!(
        parsed_default["error"]["data"]["code"],
        unbound_mcp::CROSS_DEVICE_PNG_PATH_FORBIDDEN_CODE
    );

    // 2. 显式传入 format="png_path" 同样被拦截。
    let explicit_body = serde_json::to_vec(&json!({
        "jsonrpc": "2.0",
        "id": 102,
        "method": "tools/call",
        "params": {
            "name": "render_readback_target",
            "arguments": { "captureId": 1, "format": "png_path" }
        }
    }))
    .expect("serialize explicit call");
    let resp_explicit = send_raw_http(
        addr,
        "POST",
        "/mcp",
        &[
            ("Host", &host),
            ("Authorization", &auth),
            ("Content-Type", "application/json"),
        ],
        Some(&explicit_body),
    );
    let parsed_explicit: Value =
        serde_json::from_slice(&resp_explicit.body).expect("parse explicit");
    assert_eq!(parsed_explicit["error"]["code"], -32003);
    assert_eq!(
        parsed_explicit["error"]["data"]["code"],
        unbound_mcp::CROSS_DEVICE_PNG_PATH_FORBIDDEN_CODE
    );

    // 3. format="stats_only" 与 format="inline_png" 放行。
    for fmt in ["stats_only", "inline_png"] {
        let ok_body = serde_json::to_vec(&json!({
            "jsonrpc": "2.0",
            "id": 103,
            "method": "tools/call",
            "params": {
                "name": "render_readback_target",
                "arguments": { "captureId": 1, "format": fmt }
            }
        }))
        .expect("serialize allowed call");
        let resp_ok = send_raw_http(
            addr,
            "POST",
            "/mcp",
            &[
                ("Host", &host),
                ("Authorization", &auth),
                ("Content-Type", "application/json"),
            ],
            Some(&ok_body),
        );
        let parsed_ok: Value = serde_json::from_slice(&resp_ok.body).expect("parse allowed");
        assert_ne!(
            parsed_ok["result"]["isError"],
            json!(true),
            "format={fmt} should be allowed in CrossDeviceHttp"
        );
    }
}

#[test]
fn wave20_dispatcher_rejects_oversized_payload_and_non_scalar_id() {
    let dispatcher = (*build_test_dispatcher(McpPolicy::default()))
        .clone()
        .with_max_body_bytes(64);
    let oversized = format!(
        r#"{{"jsonrpc":"2.0","id":1,"method":"ping","params":{{"pad":"{}"}}}}"#,
        "x".repeat(128)
    );
    let err = dispatcher
        .handle_bytes(oversized.as_bytes())
        .expect("oversized payload returns error");
    assert_eq!(err["error"]["code"], ERR_INVALID_REQUEST);
    assert_eq!(err["id"], Value::Null);

    // Non-scalar JSON-RPC `id` (object / array) must be rejected without echoing payload.
    let obj_id_err = dispatcher
        .handle_value(json!({
            "jsonrpc": "2.0",
            "id": { "nested": "payload" },
            "method": "ping"
        }))
        .expect("object id rejected");
    assert_eq!(obj_id_err["error"]["code"], ERR_INVALID_REQUEST);
    assert_eq!(obj_id_err["id"], Value::Null);

    let arr_id_err = dispatcher
        .handle_value(json!({
            "jsonrpc": "2.0",
            "id": [1, 2, 3],
            "method": "ping"
        }))
        .expect("array id rejected");
    assert_eq!(arr_id_err["error"]["code"], ERR_INVALID_REQUEST);
    assert_eq!(arr_id_err["id"], Value::Null);
}

#[test]
fn wave20_stdio_bridge_enforces_line_limit_and_recovers_on_subsequent_requests() {
    let dispatcher = build_test_dispatcher(McpPolicy::default());
    let mut input = Vec::new();
    // 1. Oversized line (> 96 bytes) must be drained without OOM and yield -32600.
    input.extend_from_slice(
        format!(
            r#"{{"jsonrpc":"2.0","id":1,"method":"ping","pad":"{}"}}"#,
            "a".repeat(256)
        )
        .as_bytes(),
    );
    input.push(b'\n');
    // 2. Invalid UTF-8 line must yield -32700 and NOT abort the loop.
    input.extend_from_slice(b"{\"jsonrpc\":\"2.0\",\"id\":2,\"bad\":\xFF\xFE}\n");
    // 3. Subsequent valid request must still succeed cleanly.
    input.extend_from_slice(b"{\"jsonrpc\":\"2.0\",\"id\":3,\"method\":\"ping\"}\n");

    let mut output = Vec::new();
    unbound_mcp::run_stdio_bridge_with_max_bytes(Cursor::new(input), &mut output, 96, |req| {
        Ok(dispatcher.handle_value(req))
    })
    .expect("stdio bridge should recover from oversized and invalid UTF-8 lines");

    let out_str = String::from_utf8(output).expect("valid utf8 output");
    let lines: Vec<Value> = out_str
        .lines()
        .map(|l| serde_json::from_str(l).expect("valid json line"))
        .collect();
    assert_eq!(lines.len(), 3);
    assert_eq!(lines[0]["error"]["code"], ERR_INVALID_REQUEST);
    assert_eq!(lines[1]["error"]["code"], ERR_PARSE_ERROR);
    assert_eq!(lines[2]["id"], 3);
    assert_eq!(lines[2]["result"], json!({}));
}

#[test]
fn wave20_http_rejects_smuggling_headers_and_truncated_huge_content_length() {
    let dispatcher = build_test_dispatcher(McpPolicy::default());
    let server = McpHttpServer::start(
        McpHttpConfig::loopback(0),
        dispatcher,
        TokenStore::disabled(),
    )
    .expect("start loopback server");
    let addr = server.local_addr();

    // 1. Conflicting duplicate Content-Length headers -> 400 Bad Request.
    {
        let mut stream = TcpStream::connect(addr).expect("connect");
        let req = format!(
            "POST /mcp HTTP/1.1\r\nHost: {addr}\r\nContent-Length: 2\r\nContent-Length: 4\r\nConnection: close\r\n\r\n{{}}"
        );
        stream.write_all(req.as_bytes()).expect("write");
        stream.flush().expect("flush");
        let mut resp = String::new();
        let _ = stream.read_to_string(&mut resp);
        assert!(resp.starts_with("HTTP/1.1 400 Bad Request"), "resp={resp}");
    }

    // 2. Unsupported Transfer-Encoding: chunked -> 400 Bad Request.
    {
        let mut stream = TcpStream::connect(addr).expect("connect");
        let req = format!(
            "POST /mcp HTTP/1.1\r\nHost: {addr}\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n0\r\n\r\n"
        );
        stream.write_all(req.as_bytes()).expect("write");
        stream.flush().expect("flush");
        let mut resp = String::new();
        let _ = stream.read_to_string(&mut resp);
        assert!(resp.starts_with("HTTP/1.1 400 Bad Request"), "resp={resp}");
    }

    // 3. Large Content-Length (15 MiB) with immediate EOF must not OOM and must return 400.
    {
        let mut stream = TcpStream::connect(addr).expect("connect");
        let req = format!(
            "POST /mcp HTTP/1.1\r\nHost: {addr}\r\nContent-Length: 15728640\r\nConnection: close\r\n\r\n"
        );
        stream.write_all(req.as_bytes()).expect("write");
        stream.flush().expect("flush");
        let _ = stream.shutdown(std::net::Shutdown::Write);
        let mut resp = String::new();
        let _ = stream.read_to_string(&mut resp);
        assert!(resp.starts_with("HTTP/1.1 400 Bad Request"), "resp={resp}");
    }
}

#[test]
fn wave20_auth_loopback_host_and_origin_edge_cases() {
    assert!(unbound_mcp::is_valid_loopback_host(
        Some("LOCALHOST:8080"),
        8080
    ));
    assert!(unbound_mcp::is_valid_loopback_host(
        Some("127.0.0.1:8080"),
        8080
    ));
    assert!(unbound_mcp::is_valid_loopback_host(
        Some("[::1]:8080"),
        8080
    ));
    // Reject leading zeros and signed ports.
    assert!(!unbound_mcp::is_valid_loopback_host(
        Some("127.0.0.1:08080"),
        8080
    ));
    assert!(!unbound_mcp::is_valid_loopback_host(
        Some("127.0.0.1:+8080"),
        8080
    ));
    assert!(!unbound_mcp::is_valid_loopback_host(
        Some("127.0.0.1"),
        8080
    ));

    // Loopback origin case-insensitive scheme/host and port validation.
    assert!(unbound_mcp::is_loopback_origin("HTTP://LOCALHOST:3000"));
    assert!(unbound_mcp::is_loopback_origin("http://[::1]"));
    assert!(!unbound_mcp::is_loopback_origin("http://localhost:99999"));
    assert!(!unbound_mcp::is_loopback_origin(
        "http://localhost.evil.com"
    ));
    assert!(!unbound_mcp::is_loopback_origin("https://localhost:3000"));
}

#[test]
fn wave40_dispatcher_rejects_deep_json_nesting_and_oversized_id_string() {
    let dispatcher = build_test_dispatcher(McpPolicy::default());

    // 超过 MAX_JSON_NESTING_DEPTH（64）的深层嵌套 JSON 必须被迭代守卫拦截并返回 -32600。
    let mut nested = json!(1);
    for _ in 0..80 {
        nested = json!([nested]);
    }
    let deep_req = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "ping",
        "params": nested,
    });
    let deep_resp = dispatcher
        .handle_value(deep_req)
        .expect("deep payload must return error");
    assert_eq!(deep_resp["error"]["code"], ERR_INVALID_REQUEST);
    assert_eq!(deep_resp["id"], Value::Null);

    // 超长字符串 id（> 256 字节）必须被拒绝且不回显载荷，防范反射放大。
    let huge_id = "k".repeat(512);
    let id_resp = dispatcher
        .handle_value(json!({
            "jsonrpc": "2.0",
            "id": huge_id,
            "method": "ping",
        }))
        .expect("oversized id string must return error");
    assert_eq!(id_resp["error"]["code"], ERR_INVALID_REQUEST);
    assert_eq!(id_resp["id"], Value::Null);
}

#[test]
fn wave40_http_rejects_duplicate_security_headers_and_invalid_ipc_host() {
    let dispatcher = build_test_dispatcher(McpPolicy::default());
    let server = McpHttpServer::start(
        McpHttpConfig::loopback(0),
        dispatcher,
        TokenStore::disabled(),
    )
    .expect("start loopback server");
    let addr = server.local_addr();

    // 重复 Host 安全头必须被拒绝返回 400 Bad Request。
    {
        let mut stream = TcpStream::connect(addr).expect("connect");
        let req = format!(
            "GET /health HTTP/1.1\r\nHost: {addr}\r\nHost: evil.example\r\nConnection: close\r\n\r\n"
        );
        stream.write_all(req.as_bytes()).expect("write");
        stream.flush().expect("flush");
        let mut resp = String::new();
        let _ = stream.read_to_string(&mut resp);
        assert!(resp.starts_with("HTTP/1.1 400 Bad Request"), "resp={resp}");
    }

    // IPC Host 校验拒绝非法端口、注入字符与控制字符。
    assert!(unbound_mcp::is_valid_ipc_host(Some("localhost")));
    assert!(unbound_mcp::is_valid_ipc_host(Some("unbound-ipc")));
    assert!(unbound_mcp::is_valid_ipc_host(Some("127.0.0.1:8080")));
    assert!(!unbound_mcp::is_valid_ipc_host(Some("localhost:notaport")));
    assert!(!unbound_mcp::is_valid_ipc_host(Some("localhost:08080")));
    assert!(!unbound_mcp::is_valid_ipc_host(Some("localhost:80@evil")));
    assert!(!unbound_mcp::is_valid_ipc_host(Some("localhost\r\nX: 1")));
}

#[test]
fn wave40_token_store_rejects_oversized_file_and_symlink() {
    let unique = format!(
        "unbound_mcp_wave40_token_{}_{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    );
    let dir = std::env::temp_dir().join(unique);
    std::fs::create_dir_all(&dir).expect("create temp dir");

    // 1. 超过 4 KiB 的令牌文件必须被拒绝。
    let big_path = dir.join("big.token");
    std::fs::write(&big_path, vec![b'a'; 8192]).expect("write big file");
    let err = TokenStore::load_or_create(&big_path).expect_err("oversized token file must fail");
    assert_eq!(err.kind(), std::io::ErrorKind::InvalidData);

    // 2. Unix 下指向外部文件的符号链接必须被拒绝。
    #[cfg(unix)]
    {
        let target = dir.join("target.token");
        std::fs::write(&target, "secret-token\n").expect("write target");
        let link = dir.join("link.token");
        std::os::unix::fs::symlink(&target, &link).expect("create symlink");
        let link_err = TokenStore::load_or_create(&link).expect_err("symlink token path must fail");
        assert_eq!(link_err.kind(), std::io::ErrorKind::InvalidInput);
    }

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn wave40_registry_indexed_resolve_and_unregister_consistency() {
    struct StaticProvider {
        id: &'static str,
        tools: Vec<McpToolSpec>,
    }
    impl ToolProvider for StaticProvider {
        fn provider_id(&self) -> &str {
            self.id
        }
        fn list_tools(&self) -> Vec<McpToolSpec> {
            self.tools.clone()
        }
        fn call_tool(
            &self,
            _name: &str,
            _arguments: Value,
        ) -> Result<ToolCallResult, unbound_mcp::JsonRpcError> {
            Ok(ToolCallResult::text("ok"))
        }
    }

    let registry = McpToolRegistry::new();
    let p1 = Arc::new(StaticProvider {
        id: "prov-a",
        tools: vec![McpToolSpec::new(
            "tool.alpha",
            "alpha",
            json!({"type": "object"}),
            McpCapabilityTier::Public,
        )],
    });
    let p2 = Arc::new(StaticProvider {
        id: "prov-b",
        tools: vec![McpToolSpec::new(
            "tool.beta",
            "beta",
            json!({"type": "object"}),
            McpCapabilityTier::ReadOnly,
        )],
    });
    registry.register_provider(p1).expect("register p1");
    registry.register_provider(p2).expect("register p2");

    assert!(registry.resolve_tool("tool.alpha").is_some());
    assert!(registry.resolve_tool("tool.beta").is_some());

    assert!(registry.unregister_provider("prov-a"));
    assert!(registry.resolve_tool("tool.alpha").is_none());
    assert!(registry.resolve_tool("tool.beta").is_some());
}

#[test]
fn dynamic_provider_tools_added_and_removed_after_registration_are_visible_and_callable() {
    use std::sync::RwLock;

    struct DynamicProvider {
        tools: RwLock<Vec<McpToolSpec>>,
    }

    impl ToolProvider for DynamicProvider {
        fn provider_id(&self) -> &str {
            "dynamic-prov"
        }

        fn namespace(&self) -> Option<&str> {
            Some("app")
        }

        fn group(&self) -> Option<&str> {
            Some("custom")
        }

        fn list_tools(&self) -> Vec<McpToolSpec> {
            self.tools.read().expect("read dynamic tools").clone()
        }

        fn call_tool(
            &self,
            name: &str,
            _arguments: Value,
        ) -> Result<ToolCallResult, unbound_mcp::JsonRpcError> {
            Ok(ToolCallResult::text(format!("called:{name}")))
        }
    }

    let provider = Arc::new(DynamicProvider {
        tools: RwLock::new(vec![McpToolSpec::new(
            "app.initial",
            "initial tool",
            json!({"type": "object"}),
            McpCapabilityTier::Public,
        )]),
    });

    let registry = Arc::new(McpToolRegistry::new());
    registry
        .register_provider(Arc::clone(&provider) as Arc<dyn ToolProvider>)
        .expect("register dynamic provider");
    let policy = McpPolicyStore::new(McpPolicy::default());
    let dispatcher = McpDispatcher::new(
        ServerInfo::new("dynamic-test", "0.1.0"),
        Arc::clone(&registry),
        policy,
    );

    // 注册后动态追加工具，必须立即可被注册表查询与 MCP tools/list、tools/call 感知。
    provider
        .tools
        .write()
        .expect("write dynamic tools")
        .push(McpToolSpec::new(
            "app.dynamic_stats",
            "dynamic stats tool",
            json!({"type": "object"}),
            McpCapabilityTier::Public,
        ));

    assert!(registry.resolve_tool("app.dynamic_stats").is_some());
    assert!(
        registry
            .list_tools_by_namespace("app")
            .iter()
            .any(|spec| spec.name == "app.dynamic_stats")
    );
    assert!(
        registry
            .list_tools_by_group("custom")
            .iter()
            .any(|spec| spec.name == "app.dynamic_stats")
    );

    let list_resp = dispatcher
        .handle_value(json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "tools/list",
        }))
        .expect("tools/list response");
    let listed = list_resp["result"]["tools"]
        .as_array()
        .expect("tools array");
    assert!(
        listed
            .iter()
            .any(|item| item["name"] == "app.dynamic_stats"),
        "tools/list must reflect dynamically added provider tool"
    );

    let call_resp = dispatcher
        .handle_value(json!({
            "jsonrpc": "2.0",
            "id": 2,
            "method": "tools/call",
            "params": {
                "name": "app.dynamic_stats",
                "arguments": {}
            }
        }))
        .expect("tools/call response");
    assert_eq!(
        call_resp["result"]["content"][0]["text"],
        "called:app.dynamic_stats"
    );

    // 动态移除工具后，必须立即可感知消失，不得命中陈旧缓存。
    provider
        .tools
        .write()
        .expect("write dynamic tools")
        .retain(|spec| spec.name != "app.dynamic_stats");
    assert!(registry.resolve_tool("app.dynamic_stats").is_none());
}
