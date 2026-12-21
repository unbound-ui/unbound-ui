//! `unbound-ui` 门面控制面默认策略、双轨扩展契约与端到端网关往返集成测试。
//!
//! 常规配置与双轨路由测试不依赖 `control-plane` 特性，确保 `cargo test --no-default-features`
//! 同样能够干净编译并验证公开契约；真实回环网关端到端测试通过 `#[cfg(feature = "control-plane")]` 门控。

use serde_json::{Value, json};
use unbound_ui::canvas::UiCanvas;
use unbound_ui::desktop::{
    AppConfig, AppContext, CONTROL_ACTION_COMMAND, CONTROL_INDICATOR_TTL, CONTROL_INSPECT_COMMAND,
    CommandRisk, ControlCommandSpec, ControlPlanePolicy, ControlPlaneTransport, CustomControlInfo,
    UnboundApp, collect_app_control_commands, dispatch_app_control_command,
    is_control_indicator_visible,
};

struct TestFacadeApp {
    title: String,
    zoom: f64,
    active_layer: String,
    export_count: u32,
}

impl TestFacadeApp {
    fn new() -> Self {
        Self {
            title: String::from("Facade Studio"),
            zoom: 1.0,
            active_layer: String::from("default"),
            export_count: 0,
        }
    }
}

impl UnboundApp for TestFacadeApp {
    fn title(&self) -> &str {
        &self.title
    }

    fn draw(&mut self, _ctx: &AppContext, _canvas: &mut UiCanvas<'_>) {}

    fn control_commands(&self) -> Vec<ControlCommandSpec> {
        vec![
            ControlCommandSpec {
                name: String::from("app.export_scene"),
                description: String::from("Export current scene in the requested format"),
                risk: CommandRisk::Mutating,
                params_schema: json!({
                    "type": "object",
                    "properties": {
                        "format": { "type": "string", "enum": ["png", "svg", "webp"] }
                    }
                }),
            },
            ControlCommandSpec {
                name: String::from("app.clear_canvas"),
                description: String::from("Reset zoom and layer state on the canvas"),
                risk: CommandRisk::Destructive,
                params_schema: json!({
                    "type": "object",
                    "properties": {}
                }),
            },
        ]
    }

    fn on_control_command(&mut self, method: &str, params: Value) -> Result<Value, String> {
        match method {
            "app.export_scene" => {
                let format = params
                    .get("format")
                    .and_then(Value::as_str)
                    .unwrap_or("png")
                    .to_owned();
                self.export_count += 1;
                Ok(json!({
                    "exported": true,
                    "format": format,
                    "count": self.export_count,
                }))
            }
            "app.clear_canvas" => {
                self.zoom = 1.0;
                self.active_layer = String::from("default");
                Ok(json!({ "cleared": true }))
            }
            other => Err(format!("unknown control command: {other}")),
        }
    }

    fn inspect_controls(&self) -> Vec<CustomControlInfo> {
        vec![CustomControlInfo {
            control_id: String::from("main-canvas"),
            role: String::from("canvas"),
            label: String::from("Main Canvas"),
            state: json!({
                "zoom": self.zoom,
                "activeLayer": self.active_layer,
            }),
            actions: vec![
                String::from("set_zoom"),
                String::from("select_layer"),
                String::from("reset_view"),
            ],
        }]
    }

    fn on_custom_control_action(
        &mut self,
        control_id: &str,
        action: &str,
        params: Value,
    ) -> Result<Value, String> {
        if control_id != "main-canvas" {
            return Err(format!("unknown custom control: {control_id}"));
        }
        match action {
            "set_zoom" => {
                let zoom = params
                    .get("zoom")
                    .and_then(Value::as_f64)
                    .filter(|z| z.is_finite() && *z > 0.0)
                    .ok_or_else(|| String::from("set_zoom requires positive finite `zoom`"))?;
                self.zoom = zoom;
                Ok(json!({
                    "controlId": control_id,
                    "zoom": self.zoom,
                }))
            }
            "select_layer" => {
                let layer = params
                    .get("layer")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .ok_or_else(|| String::from("select_layer requires non-empty `layer`"))?
                    .to_owned();
                self.active_layer = layer;
                Ok(json!({
                    "controlId": control_id,
                    "activeLayer": self.active_layer,
                }))
            }
            "reset_view" => {
                self.zoom = 1.0;
                self.active_layer = String::from("default");
                Ok(json!({
                    "controlId": control_id,
                    "zoom": self.zoom,
                    "activeLayer": self.active_layer,
                }))
            }
            other => Err(format!(
                "unknown custom control action: {control_id}.{other}"
            )),
        }
    }
}

struct MinimalFacadeApp;

impl UnboundApp for MinimalFacadeApp {
    fn title(&self) -> &str {
        "Minimal"
    }

    fn draw(&mut self, _ctx: &AppContext, _canvas: &mut UiCanvas<'_>) {}
}

#[test]
fn app_config_control_plane_defaults_and_builders() {
    let default_cfg = AppConfig::default();
    assert_eq!(
        default_cfg.control_plane_policy,
        ControlPlanePolicy::Enabled
    );
    assert!(default_cfg.control_plane_app_name.is_none());

    let disabled_cfg = AppConfig::default().disable_control_plane();
    assert_eq!(
        disabled_cfg.control_plane_policy,
        ControlPlanePolicy::Disabled
    );

    let auto_cfg = AppConfig::default()
        .with_control_plane_policy(ControlPlanePolicy::Auto)
        .with_control_plane_app_name("my-tool");
    assert_eq!(auto_cfg.control_plane_policy, ControlPlanePolicy::Auto);
    assert_eq!(auto_cfg.control_plane_app_name.as_deref(), Some("my-tool"));
}

#[test]
fn collect_app_control_commands_includes_builtins_and_custom_commands() {
    let app = TestFacadeApp::new();
    let specs = collect_app_control_commands(&app);

    let inspect_spec = specs
        .iter()
        .find(|s| s.name == CONTROL_INSPECT_COMMAND)
        .expect("must include built-in app.control.inspect");
    assert_eq!(inspect_spec.risk, CommandRisk::ReadOnly);

    let action_spec = specs
        .iter()
        .find(|s| s.name == CONTROL_ACTION_COMMAND)
        .expect("must include built-in app.control.action");
    assert_eq!(action_spec.risk, CommandRisk::Mutating);
    assert_eq!(
        action_spec.params_schema["required"],
        json!(["control_id", "action"])
    );

    let export_spec = specs
        .iter()
        .find(|s| s.name == "app.export_scene")
        .expect("must include app.export_scene");
    assert_eq!(export_spec.risk, CommandRisk::Mutating);

    let clear_spec = specs
        .iter()
        .find(|s| s.name == "app.clear_canvas")
        .expect("must include app.clear_canvas");
    assert_eq!(clear_spec.risk, CommandRisk::Destructive);

    // 即使应用未覆写任何控制面钩子，也必须默认暴露两个内置自定义控件协议命令
    let minimal_specs = collect_app_control_commands(&MinimalFacadeApp);
    assert_eq!(minimal_specs.len(), 2);
    assert_eq!(minimal_specs[0].name, CONTROL_INSPECT_COMMAND);
    assert_eq!(minimal_specs[1].name, CONTROL_ACTION_COMMAND);
}

#[test]
fn dispatch_app_control_command_routes_builtins_custom_and_error_boundaries() {
    let mut app = TestFacadeApp::new();

    // 1. 内置只读自省 app.control.inspect
    let initial = dispatch_app_control_command(&mut app, CONTROL_INSPECT_COMMAND, Value::Null)
        .expect("app.control.inspect should succeed");
    let controls = initial.as_array().expect("inspect returns JSON array");
    assert_eq!(controls.len(), 1);
    assert_eq!(controls[0]["controlId"], json!("main-canvas"));
    assert_eq!(controls[0]["role"], json!("canvas"));
    assert_eq!(controls[0]["state"]["zoom"], json!(1.0));
    assert_eq!(controls[0]["state"]["activeLayer"], json!("default"));

    // 2. 内置动作路由 app.control.action（snake_case `control_id`）
    let zoom_out = dispatch_app_control_command(
        &mut app,
        CONTROL_ACTION_COMMAND,
        json!({
            "control_id": "main-canvas",
            "action": "set_zoom",
            "params": { "zoom": 2.5 }
        }),
    )
    .expect("snake_case control_id action should succeed");
    assert_eq!(zoom_out["zoom"], json!(2.5));

    // 3. 内置动作路由 app.control.action（camelCase `controlId`）
    let layer_out = dispatch_app_control_command(
        &mut app,
        CONTROL_ACTION_COMMAND,
        json!({
            "controlId": "main-canvas",
            "action": "select_layer",
            "params": { "layer": "annotations" }
        }),
    )
    .expect("camelCase controlId action should succeed");
    assert_eq!(layer_out["activeLayer"], json!("annotations"));

    // 4. 自省快照反映最新状态
    let updated = dispatch_app_control_command(&mut app, CONTROL_INSPECT_COMMAND, Value::Null)
        .expect("updated inspect should succeed");
    assert_eq!(updated[0]["state"]["zoom"], json!(2.5));
    assert_eq!(updated[0]["state"]["activeLayer"], json!("annotations"));

    // 5. 自定义业务命令路由
    let export_out =
        dispatch_app_control_command(&mut app, "app.export_scene", json!({ "format": "svg" }))
            .expect("app.export_scene should succeed");
    assert_eq!(export_out["exported"], json!(true));
    assert_eq!(export_out["format"], json!("svg"));
    assert_eq!(export_out["count"], json!(1));

    let clear_out = dispatch_app_control_command(&mut app, "app.clear_canvas", Value::Null)
        .expect("app.clear_canvas should succeed");
    assert_eq!(clear_out["cleared"], json!(true));
    assert_eq!(app.zoom, 1.0);
    assert_eq!(app.active_layer, "default");

    // 6. 异常与边界校验：未知命令、未知控件、未知动作、缺失或空白必填参数
    let err_unknown_cmd =
        dispatch_app_control_command(&mut app, "app.nonexistent", Value::Null).unwrap_err();
    assert!(
        err_unknown_cmd.contains("unknown control command"),
        "unexpected error for unknown command: {err_unknown_cmd}"
    );

    let err_unknown_ctrl = dispatch_app_control_command(
        &mut app,
        CONTROL_ACTION_COMMAND,
        json!({ "control_id": "missing-widget", "action": "reset_view" }),
    )
    .unwrap_err();
    assert!(
        err_unknown_ctrl.contains("missing-widget"),
        "unexpected error for unknown control: {err_unknown_ctrl}"
    );

    let err_unknown_action = dispatch_app_control_command(
        &mut app,
        CONTROL_ACTION_COMMAND,
        json!({ "control_id": "main-canvas", "action": "unknown_op" }),
    )
    .unwrap_err();
    assert!(
        err_unknown_action.contains("unknown_op"),
        "unexpected error for unknown action: {err_unknown_action}"
    );

    let err_missing_control_id = dispatch_app_control_command(
        &mut app,
        CONTROL_ACTION_COMMAND,
        json!({ "action": "reset_view" }),
    )
    .unwrap_err();
    assert!(
        err_missing_control_id.contains("control_id"),
        "missing control_id must explain requirement: {err_missing_control_id}"
    );

    let err_blank_control_id = dispatch_app_control_command(
        &mut app,
        CONTROL_ACTION_COMMAND,
        json!({ "control_id": "   ", "action": "reset_view" }),
    )
    .unwrap_err();
    assert!(err_blank_control_id.contains("control_id"));

    let err_missing_action = dispatch_app_control_command(
        &mut app,
        CONTROL_ACTION_COMMAND,
        json!({ "control_id": "main-canvas" }),
    )
    .unwrap_err();
    assert!(
        err_missing_action.contains("action"),
        "missing action must explain requirement: {err_missing_action}"
    );

    let err_blank_action = dispatch_app_control_command(
        &mut app,
        CONTROL_ACTION_COMMAND,
        json!({ "control_id": "main-canvas", "action": "  " }),
    )
    .unwrap_err();
    assert!(err_blank_action.contains("action"));
}

#[test]
fn shared_protocol_types_match_unbound_app_without_duplication() {
    use std::any::TypeId;

    assert_eq!(
        TypeId::of::<ControlPlanePolicy>(),
        TypeId::of::<unbound_app::ControlPlanePolicy>()
    );
    assert_eq!(
        TypeId::of::<ControlPlaneTransport>(),
        TypeId::of::<unbound_app::ControlPlaneTransport>()
    );
    assert_eq!(
        TypeId::of::<CommandRisk>(),
        TypeId::of::<unbound_app::CommandRisk>()
    );
    assert_eq!(
        TypeId::of::<ControlCommandSpec>(),
        TypeId::of::<unbound_app::ControlCommandSpec>()
    );
    assert_eq!(
        TypeId::of::<CustomControlInfo>(),
        TypeId::of::<unbound_app::CustomControlInfo>()
    );
}

#[test]
fn app_config_transport_and_control_indicator_defaults_and_builders() {
    let default_cfg = AppConfig::default();
    assert_eq!(
        default_cfg.control_plane_transport,
        ControlPlaneTransport::LocalIpc
    );
    assert!(default_cfg.show_control_indicator);

    let dual_cfg = AppConfig::default()
        .with_control_plane_transport(ControlPlaneTransport::Dual)
        .with_control_indicator(false);
    assert_eq!(
        dual_cfg.control_plane_transport,
        ControlPlaneTransport::Dual
    );
    assert!(!dual_cfg.show_control_indicator);

    let http_cfg = AppConfig::default()
        .with_control_plane_transport(ControlPlaneTransport::LoopbackHttp)
        .with_control_indicator(true);
    assert_eq!(
        http_cfg.control_plane_transport,
        ControlPlaneTransport::LoopbackHttp
    );
    assert!(http_cfg.show_control_indicator);
}

#[test]
fn control_indicator_visibility_respects_enabled_flag_and_ttl_boundary() {
    use std::time::{Duration, Instant};

    let base = Instant::now();
    let t0 = base + Duration::from_secs(10);

    // 开关关闭时无论是否有活动均恒为 false
    assert!(!is_control_indicator_visible(false, None, t0));
    assert!(!is_control_indicator_visible(false, Some(t0), t0));
    assert!(!is_control_indicator_visible(
        false,
        Some(t0),
        t0 + Duration::from_millis(1)
    ));

    // 无最近外部控制面活动时恒为 false
    assert!(!is_control_indicator_visible(true, None, t0));

    // 刚触发（now == t0）与 TTL 边界前 1ms 保持显示
    assert!(is_control_indicator_visible(true, Some(t0), t0));
    assert!(is_control_indicator_visible(
        true,
        Some(t0),
        t0 + CONTROL_INDICATOR_TTL - Duration::from_millis(1)
    ));

    // 恰好达到 TTL 与超过 TTL 后自动隐去
    assert!(!is_control_indicator_visible(
        true,
        Some(t0),
        t0 + CONTROL_INDICATOR_TTL
    ));
    assert!(!is_control_indicator_visible(
        true,
        Some(t0),
        t0 + CONTROL_INDICATOR_TTL + Duration::from_millis(1)
    ));

    // 时钟倒退（now < t0）时饱和处理且绝不 panic
    assert!(is_control_indicator_visible(true, Some(t0), base));
}

#[cfg(feature = "control-plane")]
mod gateway_e2e {
    use std::io::{Read, Write};
    use std::net::TcpStream;
    use std::path::PathBuf;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::{Duration, SystemTime, UNIX_EPOCH};

    use serde_json::{Value, json};
    use unbound_app::control_plane::{ControlPlaneGateway, FacadeControlHost, WindowSummary};
    use unbound_ui::desktop::{
        CONTROL_ACTION_COMMAND, CONTROL_INSPECT_COMMAND, ControlPlaneConfig, ControlPlanePolicy,
        collect_app_control_commands, dispatch_app_control_command,
    };

    use super::TestFacadeApp;

    struct TestFacadeHost {
        app: TestFacadeApp,
    }

    impl FacadeControlHost for TestFacadeHost {
        fn viewport_logical(&self) -> [f32; 2] {
            [1120.0, 720.0]
        }

        fn viewport_physical(&self) -> [u32; 2] {
            [1120, 720]
        }

        fn scale_factor(&self) -> f32 {
            1.0
        }

        fn cursor_position(&self) -> [f32; 2] {
            [0.0, 0.0]
        }

        fn call_extension(&mut self, method: &str, params: Value) -> Result<Value, String> {
            dispatch_app_control_command(&mut self.app, method, params)
        }
    }

    fn temp_runtime_dir(name: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        std::env::temp_dir().join(format!(
            "unbound-ui-facade-test-{name}-{}-{nanos}",
            std::process::id()
        ))
    }

    fn raw_http_request(
        addr: &str,
        method: &str,
        path: &str,
        auth_header: &str,
        body: Option<&str>,
    ) -> (u16, String) {
        let mut stream = TcpStream::connect(addr).expect("connect loopback gateway");
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .expect("set read timeout");
        let body_bytes = body.unwrap_or("").as_bytes();
        let mut req = format!(
            "{method} {path} HTTP/1.1\r\nHost: {addr}\r\nAuthorization: {auth_header}\r\nConnection: close\r\n"
        );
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

    fn parse_mcp_tool_payload(body: &str) -> Value {
        let rpc: Value = serde_json::from_str(body).expect("mcp rpc json");
        assert!(rpc["error"].is_null(), "unexpected mcp rpc error: {rpc}");
        assert!(
            rpc["result"]["isError"].is_null(),
            "unexpected mcp tool error: {rpc}"
        );
        let text = rpc["result"]["content"][0]["text"]
            .as_str()
            .expect("mcp text content");
        serde_json::from_str(text).expect("mcp payload json")
    }

    #[test]
    fn facade_gateway_commands_and_mcp_end_to_end_roundtrip() {
        let dir = temp_runtime_dir("facade_mcp_e2e");
        let cfg = ControlPlaneConfig::default()
            .with_app_name("facade-studio-e2e")
            .with_policy(ControlPlanePolicy::Enabled)
            .with_http_loopback(true)
            .with_runtime_dir(dir.clone());
        let gw = ControlPlaneGateway::start(cfg).expect("start gateway");
        let addr = gw
            .tcp_addr()
            .expect("http loopback listener enabled")
            .to_string();
        let auth = format!("Bearer {}", gw.token().expect("token"));

        let app = TestFacadeApp::new();
        gw.register_custom_commands(collect_app_control_commands(&app));

        let handle = gw.register_window(WindowSummary {
            id: 1,
            title: String::from("Facade Studio"),
            is_main: true,
            is_focused: true,
            width: 1120,
            height: 720,
        });

        let stop = Arc::new(AtomicBool::new(false));
        let stop_ui = Arc::clone(&stop);
        let ui_thread = std::thread::spawn(move || {
            let mut host = TestFacadeHost { app };
            while !stop_ui.load(Ordering::Relaxed) {
                handle.drain_facade(1, &mut host, None);
                std::thread::sleep(Duration::from_millis(5));
            }
        });

        // 1. GET /commands 暴露内置控件双轨命令与应用自定义业务命令
        let (st, cmds_body) = raw_http_request(&addr, "GET", "/commands", &auth, None);
        assert_eq!(st, 200, "GET /commands failed: {cmds_body}");
        let cmds: Value = serde_json::from_str(&cmds_body).expect("commands json");
        let cmds_arr = cmds.as_array().expect("commands array");
        for expected in [
            CONTROL_INSPECT_COMMAND,
            CONTROL_ACTION_COMMAND,
            "app.export_scene",
            "app.clear_canvas",
        ] {
            assert!(
                cmds_arr.iter().any(|c| c["name"] == json!(expected)),
                "GET /commands missing `{expected}`: {cmds_body}"
            );
        }

        // 2. POST /mcp (tools/list) 暴露上述全部工具并携带 inputSchema
        let (st, list_body) = raw_http_request(
            &addr,
            "POST",
            "/mcp",
            &auth,
            Some(r#"{"jsonrpc":"2.0","id":1,"method":"tools/list","params":{}}"#),
        );
        assert_eq!(st, 200, "mcp tools/list failed: {list_body}");
        let list_json: Value = serde_json::from_str(&list_body).expect("mcp list json");
        let tools = list_json["result"]["tools"]
            .as_array()
            .expect("mcp tools array");
        for expected in [
            CONTROL_INSPECT_COMMAND,
            CONTROL_ACTION_COMMAND,
            "app.export_scene",
            "app.clear_canvas",
        ] {
            let tool = tools
                .iter()
                .find(|t| t["name"] == json!(expected))
                .unwrap_or_else(|| panic!("MCP tools/list missing `{expected}`"));
            assert!(
                tool["inputSchema"].is_object(),
                "MCP tool `{expected}` must expose object inputSchema"
            );
        }

        // 3. POST /mcp (tools/call) 调用 app.control.inspect 读取初始控件状态
        let (st, inspect_body) = raw_http_request(
            &addr,
            "POST",
            "/mcp",
            &auth,
            Some(
                r#"{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"app.control.inspect","arguments":{}}}"#,
            ),
        );
        assert_eq!(st, 200, "mcp app.control.inspect failed: {inspect_body}");
        let inspect_payload = parse_mcp_tool_payload(&inspect_body);
        assert_eq!(inspect_payload["ok"], json!(true));
        assert_eq!(
            inspect_payload["result"][0]["controlId"],
            json!("main-canvas")
        );
        assert_eq!(inspect_payload["result"][0]["state"]["zoom"], json!(1.0));

        // 4. POST /mcp (tools/call) 调用 app.control.action（带参数修改缩放与无嵌套参数重置）
        let (st, zoom_body) = raw_http_request(
            &addr,
            "POST",
            "/mcp",
            &auth,
            Some(
                r#"{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"app.control.action","arguments":{"control_id":"main-canvas","action":"set_zoom","params":{"zoom":3.0}}}}"#,
            ),
        );
        assert_eq!(
            st, 200,
            "mcp app.control.action set_zoom failed: {zoom_body}"
        );
        let zoom_payload = parse_mcp_tool_payload(&zoom_body);
        assert_eq!(zoom_payload["ok"], json!(true));
        assert_eq!(zoom_payload["result"]["zoom"], json!(3.0));

        // 再次调用 app.control.inspect 验证主线程状态已持久化更新
        let (st, inspect_after_zoom) = raw_http_request(
            &addr,
            "POST",
            "/mcp",
            &auth,
            Some(
                r#"{"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"app.control.inspect","arguments":{}}}"#,
            ),
        );
        assert_eq!(st, 200);
        let after_zoom_payload = parse_mcp_tool_payload(&inspect_after_zoom);
        assert_eq!(after_zoom_payload["result"][0]["state"]["zoom"], json!(3.0));

        // 直接传递顶层 control_id + action 调用无额外参数的 reset_view
        let (st, reset_body) = raw_http_request(
            &addr,
            "POST",
            "/mcp",
            &auth,
            Some(
                r#"{"jsonrpc":"2.0","id":5,"method":"tools/call","params":{"name":"app.control.action","arguments":{"control_id":"main-canvas","action":"reset_view"}}}"#,
            ),
        );
        assert_eq!(
            st, 200,
            "mcp app.control.action reset_view failed: {reset_body}"
        );
        let reset_payload = parse_mcp_tool_payload(&reset_body);
        assert_eq!(reset_payload["ok"], json!(true));
        assert_eq!(reset_payload["result"]["zoom"], json!(1.0));

        // 5. POST /mcp (tools/call) 调用自定义业务命令 app.export_scene
        let (st, export_body) = raw_http_request(
            &addr,
            "POST",
            "/mcp",
            &auth,
            Some(
                r#"{"jsonrpc":"2.0","id":6,"method":"tools/call","params":{"name":"app.export_scene","arguments":{"format":"webp"}}}"#,
            ),
        );
        assert_eq!(st, 200, "mcp app.export_scene failed: {export_body}");
        let export_payload = parse_mcp_tool_payload(&export_body);
        assert_eq!(export_payload["ok"], json!(true));
        assert_eq!(export_payload["result"]["exported"], json!(true));
        assert_eq!(export_payload["result"]["format"], json!("webp"));
        assert_eq!(export_payload["result"]["count"], json!(1));

        // 6. 未知控件 ID 经 MCP 调用时返回工具错误（isError: true）
        let (st, err_body) = raw_http_request(
            &addr,
            "POST",
            "/mcp",
            &auth,
            Some(
                r#"{"jsonrpc":"2.0","id":7,"method":"tools/call","params":{"name":"app.control.action","arguments":{"control_id":"nonexistent","action":"reset_view"}}}"#,
            ),
        );
        assert_eq!(st, 200);
        let err_rpc: Value = serde_json::from_str(&err_body).expect("err rpc json");
        assert_eq!(err_rpc["result"]["isError"], json!(true));

        stop.store(true, Ordering::Relaxed);
        ui_thread.join().expect("join ui thread");
        drop(gw);
        let _ = std::fs::remove_dir_all(dir);
    }
}
