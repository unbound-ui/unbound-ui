//! #1502 一等公民 `render_*` 三端协议矩阵、多窗路由、5 类错误码与跨设备安全防线集成测试。
//!
//! 独立测试文件，与并行工单 `#1501` 零文件交集。

use std::io::{Read, Write};
use std::net::TcpStream;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use crate::control_plane::{
    ControlBridgeHandle, ControlPlaneConfig, ControlPlaneGateway, ControlPlanePolicy,
    ControlPlaneTransport, DevToolsNavigateRequest, DevToolsNavigateResponse, DevToolsPanelTarget,
    ERR_CODE_CAPTURE_ABORTED_DEVICE_LOST, ERR_CODE_CAPTURE_ABORTED_RESIZE,
    ERR_CODE_CAPTURE_EXPIRED, ERR_CODE_CAPTURE_WINDOW_MISMATCH,
    ERR_CODE_PNG_PATH_DISABLED_CROSS_DEVICE, ERR_CODE_WINDOW_NOT_RENDERABLE,
    RENDER_CAPTURE_SUMMARY_MAX_BYTES, RENDER_INSPECT_PRIMITIVES_MAX_LIMIT,
    RENDER_LIST_EVENTS_MAX_LIMIT, RENDER_PIXEL_HISTORY_MAX_ENTRIES, RENDER_READBACK_INLINE_MAX_DIM,
    ReadbackPixels, RenderCaptureSummaryResponse, RenderDiffCapturesResponse,
    RenderInspectEventResponse, RenderListCapturesResponse, RenderListEventsResponse,
    RenderPixelHistoryResponse, RenderReadbackTargetResponse, RenderSetDiagnosticModeResponse,
    ScopedHostHooks, WindowSummary,
};
use crate::ctl::{
    parse_devtools_navigate_args, parse_render_capture_args, parse_render_diag_args,
    parse_render_diff_args, parse_render_events_args, parse_render_inspect_args,
    parse_render_pixel_args, parse_render_readback_args,
};
use crate::mcp_settings::{McpSettingsConfig, McpTransportMode};
use crate::render_capture_store::WindowRenderability;
use crate::{AppContext, AppEvent, AppRuntime, Application, EventOutcome, ViewBuilder};
use serde_json::{Value, json};
use unbound_gpu::capture::{
    DiagnosticViewMode, FrameCaptureResult, GpuMetricAvailability, PixelHistoryEntry,
    PixelHistoryKind,
};
use unbound_math::Vec2;

struct MinimalApp;

impl Application for MinimalApp {
    type State = ();

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {}

    fn reduce(
        &mut self,
        _state: &mut Self::State,
        _event: AppEvent,
        _ctx: &mut AppContext,
    ) -> EventOutcome {
        EventOutcome::default()
    }

    fn view(&mut self, _state: &Self::State, _view: &mut ViewBuilder<'_>) {}
}

fn raw_http_request(
    addr: &str,
    method: &str,
    path: &str,
    auth: &str,
    body: Option<&str>,
) -> (u16, String) {
    let mut stream = TcpStream::connect(addr).expect("connect loopback gateway");
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .expect("set read timeout");
    let body_bytes = body.unwrap_or("").as_bytes();
    let req = format!(
        "{method} {path} HTTP/1.1\r\nHost: {addr}\r\nAuthorization: Bearer {auth}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body_bytes.len()
    );
    stream.write_all(req.as_bytes()).expect("write headers");
    if !body_bytes.is_empty() {
        stream.write_all(body_bytes).expect("write body");
    }
    stream.flush().expect("flush");
    let mut raw = String::new();
    stream.read_to_string(&mut raw).expect("read response");
    let (head, body_part) = raw.split_once("\r\n\r\n").expect("HTTP head/body split");
    let status = head
        .lines()
        .next()
        .and_then(|l| l.split_whitespace().nth(1))
        .and_then(|s| s.parse::<u16>().ok())
        .unwrap_or(0);
    (status, body_part.to_owned())
}

fn mcp_call(addr: &str, auth: &str, id: u64, name: &str, arguments: Value) -> Value {
    let payload = json!({
        "jsonrpc": "2.0",
        "id": id,
        "method": "tools/call",
        "params": {
            "name": name,
            "arguments": arguments
        }
    });
    let (status, body) = raw_http_request(
        addr,
        "POST",
        "/mcp",
        auth,
        Some(&serde_json::to_string(&payload).expect("serialize mcp call")),
    );
    assert_eq!(status, 200, "MCP HTTP status must be 200: {body}");
    serde_json::from_str(&body).expect("parse MCP JSON-RPC response")
}

fn parse_mcp_text_json(resp: &Value) -> Value {
    let text = resp["result"]["content"][0]["text"]
        .as_str()
        .expect("MCP content[0].text must be string");
    serde_json::from_str(text).expect("parse MCP tool JSON text")
}

/// 可定制的测试宿主钩子：支持模拟最小化/不可渲染、自定义回读像素与实时 GPU 等待队列。
#[derive(Default)]
struct TestRenderHooks {
    minimized: bool,
    live_gpu: bool,
    custom_rgba: Option<(u32, u32, Vec<u8>)>,
    last_diag_mode: Option<DiagnosticViewMode>,
}

impl ScopedHostHooks<MinimalApp> for TestRenderHooks {
    fn has_live_gpu_renderer(&self) -> bool {
        self.live_gpu
    }

    fn window_renderability(
        &self,
        runtime: &AppRuntime<MinimalApp>,
    ) -> Option<WindowRenderability> {
        let vp = runtime.full_viewport();
        Some(WindowRenderability {
            minimized: self.minimized,
            physical_extent: if self.minimized {
                (0, 0)
            } else {
                (vp.x.max(1.0) as u32, vp.y.max(1.0) as u32)
            },
            suspended: false,
            offscreen: false,
        })
    }

    fn query_pixel_history(
        &mut self,
        _capture: &FrameCaptureResult,
        _scene_x: u32,
        _scene_y: u32,
        _node_spans: &[unbound_gpu::NodePrimitiveSpan],
        _custom_viewports: &[unbound_gpu::CustomViewportPlacement],
    ) -> Option<Result<Vec<PixelHistoryEntry>, String>> {
        // 返回 150 条模拟像素历史以验证 128 硬截断上限。
        let mut entries = Vec::with_capacity(150);
        for i in 0..150u32 {
            entries.push(PixelHistoryEntry {
                event_id: 1,
                kind: PixelHistoryKind::UiPrimitive {
                    primitive_index: i,
                    node_id: Some(u64::from(i)),
                    prim_type: 0,
                    blend_mode: 0,
                    passed: true,
                    reject_reason: None,
                },
                before_rgba: [0.0, 0.0, 0.0, 1.0],
                after_rgba: [0.25, 0.5, 0.75, 1.0],
            });
        }
        Some(Ok(entries))
    }

    fn readback_captured_rt(
        &mut self,
        _capture: &FrameCaptureResult,
        _snapshot_index: usize,
    ) -> Option<Result<ReadbackPixels, String>> {
        self.custom_rgba.as_ref().map(|(w, h, rgba)| {
            Ok(ReadbackPixels::Rgba8 {
                width: *w,
                height: *h,
                rgba: rgba.clone(),
            })
        })
    }

    fn set_live_diagnostic_mode(&mut self, mode: DiagnosticViewMode) {
        self.last_diag_mode = Some(mode);
    }
}

fn spawn_pump_thread(
    window_id: u64,
    handle: ControlBridgeHandle,
    mut hooks: TestRenderHooks,
    stop: Arc<AtomicBool>,
) -> thread::JoinHandle<(Option<u64>, TestRenderHooks)> {
    thread::spawn(move || {
        let mut runtime = make_test_runtime();
        while !stop.load(Ordering::Relaxed) {
            handle.drain_with_hooks(&mut runtime, window_id, None, Some(&mut hooks), None);
            thread::sleep(Duration::from_millis(2));
        }
        let selected_capture_id = runtime.devtools_state().frame.selected_capture_id;
        (selected_capture_id, hooks)
    })
}

fn make_test_runtime() -> AppRuntime<MinimalApp> {
    let mut rt = AppRuntime::new(MinimalApp, Vec2::new(800.0, 600.0));
    let _ = rt.frame(0.016);
    rt
}

#[test]
fn render_1502_full_three_tier_matrix_and_zero_legacy_debt() {
    let runtime_dir =
        std::env::temp_dir().join(format!("unbound-1502-matrix-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&runtime_dir);
    let cfg = ControlPlaneConfig::default()
        .with_app_name("render-1502-matrix")
        .with_policy(ControlPlanePolicy::Enabled)
        .with_transport(ControlPlaneTransport::LoopbackHttp)
        .with_runtime_dir(runtime_dir.clone())
        .with_headless(true);

    let gateway = ControlPlaneGateway::start(cfg).expect("start gateway");
    let addr = gateway.tcp_addr().expect("loopback addr").to_string();
    let auth = gateway.token().expect("auth token").to_owned();

    let handle1 = gateway.register_window(WindowSummary {
        id: 1,
        title: "Host Window 1".to_owned(),
        is_main: true,
        is_focused: true,
        width: 800,
        height: 600,
    });
    let handle2 = gateway.register_window(WindowSummary {
        id: 2,
        title: "Host Window 2".to_owned(),
        is_main: false,
        is_focused: false,
        width: 640,
        height: 480,
    });

    // 为窗口 1 构造 1024x1024 纯色 RGBA 回读以测试 inline_png <= 512 缩放钳位。
    let mut hooks1 = TestRenderHooks::default();
    let mut rgba_big = vec![0u8; 640 * 640 * 4];
    for px in rgba_big.chunks_exact_mut(4) {
        px[0] = 64;
        px[1] = 128;
        px[2] = 192;
        px[3] = 255;
    }
    hooks1.custom_rgba = Some((640, 640, rgba_big));

    let stop = Arc::new(AtomicBool::new(false));
    let pump1 = spawn_pump_thread(1, handle1, hooks1, Arc::clone(&stop));
    let pump2 = spawn_pump_thread(2, handle2, TestRenderHooks::default(), Arc::clone(&stop));

    // 1. 零兼容债校验：POST /perf/capture-frame 返回 404，MCP tools/list 无 perf_capture_frame，含全部 8 个 render_*。
    let (st, _) = raw_http_request(&addr, "POST", "/perf/capture-frame", &auth, Some("{}"));
    assert_eq!(st, 404, "legacy POST /perf/capture-frame must be deleted");

    let (st, list_body) = raw_http_request(
        &addr,
        "POST",
        "/mcp",
        &auth,
        Some(r#"{"jsonrpc":"2.0","id":1,"method":"tools/list"}"#),
    );
    assert_eq!(st, 200);
    let list_json: Value = serde_json::from_str(&list_body).expect("parse tools/list");
    let tools = list_json["result"]["tools"]
        .as_array()
        .expect("tools array");
    let names: Vec<&str> = tools.iter().filter_map(|t| t["name"].as_str()).collect();
    assert!(!names.contains(&"perf_capture_frame"));
    for required in [
        "render_capture",
        "render_list_captures",
        "render_list_events",
        "render_inspect_event",
        "render_pixel_history",
        "render_readback_target",
        "render_diff_captures",
        "render_set_diagnostic_mode",
    ] {
        assert!(names.contains(&required), "missing MCP tool `{required}`");
    }

    // 2. render_capture（MCP 与 REST 对等），响应严格 <= 8 KiB 且含 captureId 与告警。
    let cap1_mcp = mcp_call(
        &addr,
        &auth,
        2,
        "render_capture",
        json!({ "mode": "inspect" }),
    );
    assert_ne!(cap1_mcp["result"]["isError"], json!(true));
    let cap1_text = cap1_mcp["result"]["content"][0]["text"]
        .as_str()
        .expect("cap1 text");
    assert!(
        cap1_text.len() <= RENDER_CAPTURE_SUMMARY_MAX_BYTES,
        "render_capture payload {} exceeds 8 KiB budget",
        cap1_text.len()
    );
    let cap1: RenderCaptureSummaryResponse =
        serde_json::from_str(cap1_text).expect("deserialize cap1");
    assert_eq!(cap1.window_id, 1);
    assert_eq!(cap1.gpu_timing_availability, "unavailable");
    assert!(cap1.warnings.iter().any(|w| w == "gpu_timing_unavailable"));

    // 再抓一帧以便后续 diff。
    let (st, cap2_body) = raw_http_request(
        &addr,
        "POST",
        "/render/capture",
        &auth,
        Some(r#"{"mode":"timing_only"}"#),
    );
    assert_eq!(st, 200, "POST /render/capture failed: {cap2_body}");
    let cap2: RenderCaptureSummaryResponse =
        serde_json::from_str(&cap2_body).expect("deserialize cap2");
    assert_eq!(cap2.window_id, 1);
    assert_ne!(cap1.capture_id, cap2.capture_id);

    // 3. render_list_captures
    let (st, caps_body) = raw_http_request(&addr, "GET", "/render/captures", &auth, None);
    assert_eq!(st, 200);
    let caps: RenderListCapturesResponse =
        serde_json::from_str(&caps_body).expect("deserialize list captures");
    assert_eq!(caps.window_id, 1);
    assert_eq!(caps.captures.len(), 2);

    // 4. render_list_events（limit=999 硬钳位 <= 200）
    let ev_resp_val = mcp_call(
        &addr,
        &auth,
        3,
        "render_list_events",
        json!({ "captureId": cap1.capture_id, "limit": 999 }),
    );
    let ev_resp: RenderListEventsResponse =
        serde_json::from_value(parse_mcp_text_json(&ev_resp_val)).expect("parse events");
    assert_eq!(ev_resp.limit, RENDER_LIST_EVENTS_MAX_LIMIT);
    assert!(!ev_resp.events.is_empty());

    // 5. render_inspect_event（primitiveLimit=200 硬钳位 <= 50）
    let first_ev_id = ev_resp.events[0].event_id;
    let insp_val = mcp_call(
        &addr,
        &auth,
        4,
        "render_inspect_event",
        json!({
            "captureId": cap1.capture_id,
            "eventId": first_ev_id,
            "includePrimitives": true,
            "primitiveLimit": 200
        }),
    );
    let insp: RenderInspectEventResponse =
        serde_json::from_value(parse_mcp_text_json(&insp_val)).expect("parse inspect");
    let prim_page = insp.primitives.expect("primitives page present");
    assert_eq!(prim_page.limit, RENDER_INSPECT_PRIMITIVES_MAX_LIMIT);

    // 6. render_pixel_history（150 条模拟命中被硬截断至 128）
    let px_val = mcp_call(
        &addr,
        &auth,
        5,
        "render_pixel_history",
        json!({ "captureId": cap1.capture_id, "x": 10, "y": 20, "limit": 999 }),
    );
    let px: RenderPixelHistoryResponse =
        serde_json::from_value(parse_mcp_text_json(&px_val)).expect("parse pixel history");
    assert_eq!(px.host_pixel, [10, 20]);
    assert_eq!(px.total_entries, 150);
    assert_eq!(px.entries.len(), RENDER_PIXEL_HISTORY_MAX_ENTRIES);
    assert!(px.truncated);

    // 7. render_readback_target：默认 png_path 落盘服务端私有目录；inline_png 钳位 <= 512；stats_only 不落盘。
    let rb_path_val = mcp_call(
        &addr,
        &auth,
        6,
        "render_readback_target",
        json!({ "captureId": cap1.capture_id }),
    );
    let rb_path: RenderReadbackTargetResponse =
        serde_json::from_value(parse_mcp_text_json(&rb_path_val)).expect("parse readback png_path");
    assert_eq!(rb_path.stats.sha256.len(), 64);
    assert!(rb_path.png_path.is_some());
    assert!(rb_path.inline_png_base64.is_none());
    let exported_file = rb_path.png_path.as_deref().expect("png path");
    assert!(
        std::path::Path::new(exported_file).exists(),
        "server-generated png_path must exist: {exported_file}"
    );

    let rb_inline_val = mcp_call(
        &addr,
        &auth,
        7,
        "render_readback_target",
        json!({ "captureId": cap1.capture_id, "format": "inline_png", "maxDim": 2048 }),
    );
    let rb_inline: RenderReadbackTargetResponse =
        serde_json::from_value(parse_mcp_text_json(&rb_inline_val)).expect("parse inline_png");
    assert!(rb_inline.inline_png_base64.is_some());
    assert!(rb_inline.inline_width.unwrap_or(0) <= RENDER_READBACK_INLINE_MAX_DIM);
    assert!(rb_inline.inline_height.unwrap_or(0) <= RENDER_READBACK_INLINE_MAX_DIM);

    // 8. render_diff_captures
    let diff_val = mcp_call(
        &addr,
        &auth,
        8,
        "render_diff_captures",
        json!({ "baseCaptureId": cap1.capture_id, "targetCaptureId": cap2.capture_id }),
    );
    let diff: RenderDiffCapturesResponse =
        serde_json::from_value(parse_mcp_text_json(&diff_val)).expect("parse diff");
    assert_eq!(diff.base_capture_id, cap1.capture_id);
    assert_eq!(diff.target_capture_id, cap2.capture_id);

    // 9. render_set_diagnostic_mode
    let diag_val = mcp_call(
        &addr,
        &auth,
        9,
        "render_set_diagnostic_mode",
        json!({ "mode": "overdraw", "surface": "live_viewport" }),
    );
    let diag: RenderSetDiagnosticModeResponse =
        serde_json::from_value(parse_mcp_text_json(&diag_val)).expect("parse diag");
    assert_eq!(diag.mode, "overdraw");
    assert_eq!(diag.surface, "live_viewport");

    // 10. devtools_navigate 升级：panel="frame" + captureId/eventId/pixel 联动共享 RenderCaptureStore
    let nav_req = serde_json::to_string(&DevToolsNavigateRequest {
        open: Some(true),
        panel: Some(DevToolsPanelTarget::Frame),
        capture_id: Some(cap1.capture_id),
        event_id: Some(first_ev_id),
        pixel: Some([10, 20]),
        ..DevToolsNavigateRequest::default()
    })
    .expect("serialize nav");
    let (st, nav_body) =
        raw_http_request(&addr, "POST", "/devtools/navigate", &auth, Some(&nav_req));
    assert_eq!(st, 200, "devtools_navigate frame failed: {nav_body}");
    let nav_resp: DevToolsNavigateResponse =
        serde_json::from_str(&nav_body).expect("deserialize nav_resp");
    assert_eq!(nav_resp.panel, DevToolsPanelTarget::Frame);
    assert_eq!(nav_resp.capture_id, Some(cap1.capture_id));
    assert_eq!(nav_resp.event_id, Some(first_ev_id));
    assert_eq!(nav_resp.pixel, Some([10, 20]));

    // 旧 frameCapture 值必须被反序列化拒绝。
    assert!(
        serde_json::from_str::<DevToolsNavigateRequest>(r#"{"perfView":"frameCapture"}"#).is_err()
    );

    // 11. 多窗自动路由 & CAPTURE_WINDOW_MISMATCH & Undocked DevTools 聚焦回退
    // 切换焦点到窗口 2，但省略 window 查询属于窗口 1 的 cap1 -> 自动路由到窗口 1！
    gateway.set_focused_window(2);
    let auto_route = mcp_call(
        &addr,
        &auth,
        10,
        "render_list_events",
        json!({ "captureId": cap1.capture_id }),
    );
    let auto_ev: RenderListEventsResponse =
        serde_json::from_value(parse_mcp_text_json(&auto_route)).expect("parse auto-routed events");
    assert_eq!(auto_ev.window_id, 1);

    // 显式传错窗口 window="2" -> 确定性报错 CAPTURE_WINDOW_MISMATCH
    let (st, mismatch_body) = raw_http_request(
        &addr,
        "POST",
        "/render/events",
        &auth,
        Some(
            &serde_json::to_string(&json!({ "window": "2", "captureId": cap1.capture_id }))
                .unwrap(),
        ),
    );
    assert_eq!(
        st, 409,
        "expected 409 Conflict for mismatch: {mismatch_body}"
    );
    let mismatch_json: Value = serde_json::from_str(&mismatch_body).expect("parse mismatch");
    assert_eq!(mismatch_json["code"], ERR_CODE_CAPTURE_WINDOW_MISMATCH);
    assert_eq!(mismatch_json["expectedWindowId"], 1);
    assert_eq!(mismatch_json["requestedWindowId"], 2);

    // Undocked DevTools 独立窗（ID=99）绑定宿主窗 1 并获得焦点 -> window="focused" 自动回退到宿主窗 1！
    gateway.bind_undocked_devtools_host(99, 1);
    gateway.set_focused_window(99);
    let (st, undocked_body) = raw_http_request(
        &addr,
        "POST",
        "/render/capture",
        &auth,
        Some(r#"{"window":"focused"}"#),
    );
    assert_eq!(st, 200, "undocked fallback capture failed: {undocked_body}");
    let undocked_cap: RenderCaptureSummaryResponse =
        serde_json::from_str(&undocked_body).expect("parse undocked cap");
    assert_eq!(undocked_cap.window_id, 1);

    // 12. CAPTURE_EXPIRED 附带存活 captureIds（严禁静默回退）
    let (st, expired_body) = raw_http_request(
        &addr,
        "POST",
        "/render/events",
        &auth,
        Some(r#"{"window":"1","captureId":999999}"#),
    );
    assert_eq!(st, 404, "expected 404 for expired capture: {expired_body}");
    let expired_json: Value = serde_json::from_str(&expired_body).expect("parse expired");
    assert_eq!(expired_json["code"], ERR_CODE_CAPTURE_EXPIRED);
    assert!(
        expired_json["activeCaptureIds"]
            .as_array()
            .is_some_and(|ids| !ids.is_empty()),
        "CAPTURE_EXPIRED must include activeCaptureIds: {expired_body}"
    );

    // 13. CrossDeviceHttp 禁用 png_path（REST 403 + MCP isError），允许 stats_only
    let mut settings = McpSettingsConfig {
        transport: McpTransportMode::CrossDeviceHttp,
        ui_control_enabled: true,
        ..McpSettingsConfig::default()
    };
    gateway.apply_mcp_settings(&settings, None);

    let (st, cross_err_body) = raw_http_request(
        &addr,
        "POST",
        "/render/readback-target",
        &auth,
        Some(&serde_json::to_string(&json!({ "captureId": cap1.capture_id })).unwrap()),
    );
    assert_eq!(
        st, 403,
        "CrossDeviceHttp must block png_path with 403: {cross_err_body}"
    );
    let cross_json: Value = serde_json::from_str(&cross_err_body).expect("parse cross err");
    assert_eq!(cross_json["code"], ERR_CODE_PNG_PATH_DISABLED_CROSS_DEVICE);

    let (st, stats_ok_body) = raw_http_request(
        &addr,
        "POST",
        "/render/readback-target",
        &auth,
        Some(
            &serde_json::to_string(
                &json!({ "captureId": cap1.capture_id, "format": "stats_only" }),
            )
            .unwrap(),
        ),
    );
    assert_eq!(
        st, 200,
        "stats_only must succeed in CrossDeviceHttp: {stats_ok_body}"
    );

    // 14. 权限档位防线：关闭 UiControl 后全部 8 个 render_* 工具在 tools/list 消失
    settings.ui_control_enabled = false;
    gateway.apply_mcp_settings(&settings, None);
    let (st, hidden_body) = raw_http_request(
        &addr,
        "POST",
        "/mcp",
        &auth,
        Some(r#"{"jsonrpc":"2.0","id":11,"method":"tools/list"}"#),
    );
    assert_eq!(st, 200);
    let hidden_json: Value = serde_json::from_str(&hidden_body).expect("parse hidden tools/list");
    let hidden_names: Vec<&str> = hidden_json["result"]["tools"]
        .as_array()
        .expect("tools array")
        .iter()
        .filter_map(|t| t["name"].as_str())
        .collect();
    assert!(!hidden_names.iter().any(|n| n.starts_with("render_")));

    stop.store(true, Ordering::Relaxed);
    let (selected_capture_id, hooks1_out) = pump1.join().expect("join pump1");
    let _ = pump2.join().expect("join pump2");
    assert_eq!(
        hooks1_out.last_diag_mode,
        Some(DiagnosticViewMode::Overdraw)
    );
    assert_eq!(selected_capture_id, Some(cap1.capture_id));

    drop(gateway);
    let _ = std::fs::remove_dir_all(&runtime_dir);
}

#[test]
fn render_1502_window_not_renderable_and_abort_error_codes() {
    let runtime_dir =
        std::env::temp_dir().join(format!("unbound-1502-errors-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&runtime_dir);
    let cfg = ControlPlaneConfig::default()
        .with_app_name("render-1502-errors")
        .with_policy(ControlPlanePolicy::Enabled)
        .with_transport(ControlPlaneTransport::LoopbackHttp)
        .with_runtime_dir(runtime_dir.clone())
        .with_headless(true);
    let gateway = ControlPlaneGateway::start(cfg).expect("start gateway");
    let addr = gateway.tcp_addr().expect("addr").to_string();
    let auth = gateway.token().expect("token").to_owned();

    // 窗口 1：最小化不可渲染 -> WINDOW_NOT_RENDERABLE
    let h_min = gateway.register_window(WindowSummary {
        id: 1,
        title: "Minimized".to_owned(),
        is_main: true,
        is_focused: true,
        width: 0,
        height: 0,
    });
    let hooks_min = TestRenderHooks {
        minimized: true,
        ..TestRenderHooks::default()
    };
    let stop = Arc::new(AtomicBool::new(false));
    let pump_min = spawn_pump_thread(1, h_min, hooks_min, Arc::clone(&stop));

    let (st, body) = raw_http_request(
        &addr,
        "POST",
        "/render/capture",
        &auth,
        Some(r#"{"window":"1"}"#),
    );
    assert_eq!(st, 409, "minimized window must return 409: {body}");
    let v: Value = serde_json::from_str(&body).expect("parse not renderable");
    assert_eq!(v["code"], ERR_CODE_WINDOW_NOT_RENDERABLE);

    // 窗口 2：模拟 live GPU 挂起捕获被 Resize 中止 -> CAPTURE_ABORTED_RESIZE
    let h_resize = gateway.register_window(WindowSummary {
        id: 2,
        title: "ResizeAbort".to_owned(),
        is_main: false,
        is_focused: false,
        width: 800,
        height: 600,
    });
    let stop_resize = Arc::new(AtomicBool::new(false));
    let stop_resize_bg = Arc::clone(&stop_resize);
    let pump_resize = thread::spawn(move || {
        let mut rt = make_test_runtime();
        let mut hooks = TestRenderHooks {
            live_gpu: true,
            ..TestRenderHooks::default()
        };
        while !stop_resize_bg.load(Ordering::Relaxed) {
            h_resize.drain_with_hooks(&mut rt, 2, None, Some(&mut hooks), None);
            if rt.render_captures_mut().take_pending_redraw_request() {
                rt.render_captures_mut().on_surface_resized();
            }
            thread::sleep(Duration::from_millis(2));
        }
    });

    let (st, body) = raw_http_request(
        &addr,
        "POST",
        "/render/capture",
        &auth,
        Some(r#"{"window":"2"}"#),
    );
    assert_eq!(st, 409, "resize abort must return 409: {body}");
    let v: Value = serde_json::from_str(&body).expect("parse resize abort");
    assert_eq!(v["code"], ERR_CODE_CAPTURE_ABORTED_RESIZE);

    // 窗口 3：模拟 live GPU 挂起捕获被 DeviceLost 中止 -> CAPTURE_ABORTED_DEVICE_LOST
    let h_lost = gateway.register_window(WindowSummary {
        id: 3,
        title: "DeviceLostAbort".to_owned(),
        is_main: false,
        is_focused: false,
        width: 800,
        height: 600,
    });
    let stop_lost = Arc::new(AtomicBool::new(false));
    let stop_lost_bg = Arc::clone(&stop_lost);
    let pump_lost = thread::spawn(move || {
        let mut rt = make_test_runtime();
        let mut hooks = TestRenderHooks {
            live_gpu: true,
            ..TestRenderHooks::default()
        };
        while !stop_lost_bg.load(Ordering::Relaxed) {
            h_lost.drain_with_hooks(&mut rt, 3, None, Some(&mut hooks), None);
            if rt.render_captures_mut().take_pending_redraw_request() {
                rt.render_captures_mut().on_device_lost(None);
            }
            thread::sleep(Duration::from_millis(2));
        }
    });

    let (st, body) = raw_http_request(
        &addr,
        "POST",
        "/render/capture",
        &auth,
        Some(r#"{"window":"3"}"#),
    );
    assert_eq!(st, 409, "device lost abort must return 409: {body}");
    let v: Value = serde_json::from_str(&body).expect("parse device lost abort");
    assert_eq!(v["code"], ERR_CODE_CAPTURE_ABORTED_DEVICE_LOST);

    stop.store(true, Ordering::Relaxed);
    stop_resize.store(true, Ordering::Relaxed);
    stop_lost.store(true, Ordering::Relaxed);
    let _ = pump_min.join();
    let _ = pump_resize.join();
    let _ = pump_lost.join();
    drop(gateway);
    let _ = std::fs::remove_dir_all(&runtime_dir);
}

#[test]
fn render_1502_cli_argument_parsers_parity() {
    let cap = parse_render_capture_args(&[
        "--mode".to_owned(),
        "timing_only".to_owned(),
        "--timeout-ms".to_owned(),
        "2500".to_owned(),
    ])
    .expect("parse capture");
    assert_eq!(cap["mode"], "timing_only");
    assert_eq!(cap["timeoutMs"], 2500);

    let ev = parse_render_events_args(&[
        "--capture".to_owned(),
        "7".to_owned(),
        "--kind".to_owned(),
        "ui_pass".to_owned(),
        "--limit".to_owned(),
        "50".to_owned(),
    ])
    .expect("parse events");
    assert_eq!(ev["captureId"], 7);
    assert_eq!(ev["kind"], "ui_pass");
    assert_eq!(ev["limit"], 50);

    let insp = parse_render_inspect_args(&[
        "--capture".to_owned(),
        "7".to_owned(),
        "--event".to_owned(),
        "3".to_owned(),
        "--primitives".to_owned(),
        "--primitive-limit".to_owned(),
        "25".to_owned(),
    ])
    .expect("parse inspect");
    assert_eq!(insp["captureId"], 7);
    assert_eq!(insp["eventId"], 3);
    assert_eq!(insp["includePrimitives"], true);
    assert_eq!(insp["primitiveLimit"], 25);

    let px = parse_render_pixel_args(&[
        "--capture".to_owned(),
        "7".to_owned(),
        "--x".to_owned(),
        "120".to_owned(),
        "--y".to_owned(),
        "240".to_owned(),
    ])
    .expect("parse pixel");
    assert_eq!(px["x"], 120);
    assert_eq!(px["y"], 240);

    let rb = parse_render_readback_args(&[
        "--capture".to_owned(),
        "7".to_owned(),
        "--format".to_owned(),
        "inline_png".to_owned(),
        "--max-dim".to_owned(),
        "256".to_owned(),
    ])
    .expect("parse readback");
    assert_eq!(rb["format"], "inline_png");
    assert_eq!(rb["maxDim"], 256);
    // 严禁客户端传入输出路径参数。
    assert!(
        parse_render_readback_args(&[
            "--capture".to_owned(),
            "7".to_owned(),
            "--out".to_owned(),
            "/tmp/evil.png".to_owned(),
        ])
        .is_err()
    );

    let diff = parse_render_diff_args(&[
        "--a".to_owned(),
        "1".to_owned(),
        "--b".to_owned(),
        "2".to_owned(),
    ])
    .expect("parse diff");
    assert_eq!(diff["baseCaptureId"], 1);
    assert_eq!(diff["targetCaptureId"], 2);

    let diag = parse_render_diag_args(&[
        "--mode".to_owned(),
        "pass_isolation".to_owned(),
        "--pass-index".to_owned(),
        "2".to_owned(),
    ])
    .expect("parse diag");
    assert_eq!(diag["mode"], "pass_isolation");
    assert_eq!(diag["passIndex"], 2);

    let nav = parse_devtools_navigate_args(&[
        "--open".to_owned(),
        "--panel".to_owned(),
        "frame".to_owned(),
        "--capture-id".to_owned(),
        "7".to_owned(),
        "--event-id".to_owned(),
        "3".to_owned(),
        "--pixel".to_owned(),
        "10,20".to_owned(),
    ])
    .expect("parse devtools navigate frame");
    assert_eq!(nav.panel, Some(DevToolsPanelTarget::Frame));
    assert_eq!(nav.capture_id, Some(7));
    assert_eq!(nav.event_id, Some(3));
    assert_eq!(nav.pixel, Some([10, 20]));

    // 旧 --perf-view frame-capture 必须被彻底拒绝。
    assert!(
        parse_devtools_navigate_args(&["--perf-view".to_owned(), "frame-capture".to_owned()])
            .is_err()
    );

    let _ = (Instant::now(), GpuMetricAvailability::Unavailable);
}

/// 回归测试（P1-4 / P1-6）：
/// 1. `execute_render_pixel_history` 必须将 `StoredRenderCapture` 中冻结的真实 `node_spans` 与
///    `custom_viewports` 原样透传至 `ScopedHostHooks::query_pixel_history`（严禁硬编码空切片）；
/// 2. `unbind_undocked_devtools_host` 解除绑定后，焦点切回窗口 2 时 `window: "focused"` 应准确命中窗口 2。
#[test]
fn render_pixel_history_forwards_stored_metadata_and_undocked_unbind_restores_focus() {
    use crate::control_plane::bridge::BridgeResponse;
    use crate::control_plane::{RenderPixelHistoryRequest, WindowTarget};
    use unbound_gpu::capture::{CaptureMode, DualLayerEpoch, RenderFrameCapture};

    struct MetadataCaptureHooks {
        seen_node_spans: Vec<unbound_gpu::NodePrimitiveSpan>,
        seen_custom_viewports: Vec<unbound_gpu::CustomViewportPlacement>,
    }

    impl ScopedHostHooks<MinimalApp> for MetadataCaptureHooks {
        fn has_live_gpu_renderer(&self) -> bool {
            true
        }

        fn query_pixel_history(
            &mut self,
            _capture: &FrameCaptureResult,
            _scene_x: u32,
            _scene_y: u32,
            node_spans: &[unbound_gpu::NodePrimitiveSpan],
            custom_viewports: &[unbound_gpu::CustomViewportPlacement],
        ) -> Option<Result<Vec<PixelHistoryEntry>, String>> {
            self.seen_node_spans = node_spans.to_vec();
            self.seen_custom_viewports = custom_viewports.to_vec();
            Some(Ok(vec![PixelHistoryEntry {
                event_id: 1,
                kind: PixelHistoryKind::UiPrimitive {
                    primitive_index: 0,
                    node_id: node_spans.first().map(|s| s.node_id),
                    prim_type: 0,
                    blend_mode: 0,
                    passed: true,
                    reject_reason: None,
                },
                before_rgba: [0.0, 0.0, 0.0, 1.0],
                after_rgba: [1.0, 0.0, 0.0, 1.0],
            }]))
        }
    }

    let mut rt = make_test_runtime();
    let span = unbound_gpu::NodePrimitiveSpan {
        node_id: 4242,
        start_primitive: 0,
        end_primitive: 3,
    };
    let cv = unbound_gpu::CustomViewportPlacement {
        event_id: 1,
        viewport_id: unbound_gpu::ViewportId(77),
        debug_label: "CustomViewport#77".to_owned(),
        screen_rect: [10.0, 20.0, 200.0, 120.0],
    };
    let cap = RenderFrameCapture::unavailable(
        CaptureMode::Inspect,
        1,
        DualLayerEpoch {
            device_epoch: 1,
            surface_epoch: 1,
        },
        (320, 240),
    );
    let capture_id = rt.render_captures_mut().insert_capture_with_metadata(
        FrameCaptureResult {
            capture: cap,
            rt_textures: Vec::new(),
        },
        false,
        3,
        [0.0, 0.0],
        vec![span],
        vec![cv.clone()],
        Instant::now(),
        None,
    );

    let mut hooks = MetadataCaptureHooks {
        seen_node_spans: Vec::new(),
        seen_custom_viewports: Vec::new(),
    };
    let resp = crate::control_plane::render_handlers::execute_render_pixel_history(
        &mut rt,
        1,
        RenderPixelHistoryRequest {
            capture_id,
            x: 16,
            y: 24,
            limit: None,
        },
        Some(&mut hooks),
    );
    match resp {
        BridgeResponse::RenderPixelHistory(payload) => {
            assert_eq!(payload.entries.len(), 1);
            assert_eq!(payload.entries[0].node_id, Some(4242));
        }
        _ => panic!("expected BridgeResponse::RenderPixelHistory"),
    }
    assert_eq!(hooks.seen_node_spans.len(), 1);
    assert_eq!(hooks.seen_node_spans[0].node_id, 4242);
    assert_eq!(hooks.seen_custom_viewports.len(), 1);
    assert_eq!(hooks.seen_custom_viewports[0].viewport_id, cv.viewport_id);

    // 验证 Undocked 绑定 -> 回退到宿主窗 1 -> 解绑并切焦点至窗 2 -> 命中窗 2。
    let runtime_dir =
        std::env::temp_dir().join(format!("uui-cp-1506-undocked-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&runtime_dir);
    let cfg = ControlPlaneConfig::default()
        .with_app_name("render-1506-undocked-focus")
        .with_policy(ControlPlanePolicy::Enabled)
        .with_transport(ControlPlaneTransport::LoopbackHttp)
        .with_runtime_dir(runtime_dir.clone())
        .with_headless(true);
    let gw = ControlPlaneGateway::start(cfg).expect("start gateway");
    let _h1 = gw.register_window(WindowSummary {
        id: 1,
        title: "Host1".to_owned(),
        is_main: true,
        is_focused: true,
        width: 800,
        height: 600,
    });
    let _h2 = gw.register_window(WindowSummary {
        id: 2,
        title: "Host2".to_owned(),
        is_main: false,
        is_focused: false,
        width: 800,
        height: 600,
    });
    gw.bind_undocked_devtools_host(999, 1);
    gw.set_focused_window(999);
    let resolved_while_bound = gw
        .state
        .resolve_render_window(&WindowTarget::Focused)
        .expect("resolve focused while undocked bound");
    assert_eq!(resolved_while_bound.summary.id, 1);

    gw.unbind_undocked_devtools_host(999);
    gw.set_focused_window(2);
    let resolved_after_unbind = gw
        .state
        .resolve_render_window(&WindowTarget::Focused)
        .expect("resolve focused after unbind");
    assert_eq!(resolved_after_unbind.summary.id, 2);

    drop(gw);
    let _ = std::fs::remove_dir_all(&runtime_dir);
}
