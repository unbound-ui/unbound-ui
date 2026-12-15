//! Spec `#1496`（ADR-0116）独立黑盒端到端测试与回归护栏套件。
//!
//! 严格按公开契约与用户可观测行为验证四大高价值回归矩阵：
//! 1. 端到端 GPU + `RenderCaptureStore` + MCP/控制面贯通（`TelemetryMode::Off` 单帧唤醒回归静止、
//!    `<= 8 KiB` 摘要、事件分页、图元分页、扣除 `last_host_offset` 的物理像素历史、私有 `0700`/`0600`
//!    落盘读回与统计值、跨帧 Diff、`render_set_diagnostic_mode` 实时主视口生效）；
//! 2. 确定性错误码与安全边界（`WINDOW_NOT_RENDERABLE`、`CAPTURE_EXPIRED` 附存活 `captureIds`、
//!    `CAPTURE_WINDOW_MISMATCH`、`CAPTURE_ABORTED_RESIZE`、`CAPTURE_ABORTED_DEVICE_LOST`、
//!    `CrossDeviceHttp` 禁止 `png_path`、旧 `perf_capture_frame` 三端入口与 `PerformanceSubView::FrameCapture` 彻底清退）；
//! 3. 双层 `(device_epoch, surface_epoch)` 与 128 MiB LRU 硬顶（Resize 取消在飞且保留历史快照打标
//!    `viewport_resized_since_capture == true`、`DeviceLost` 强作废全库、F12 `pin` 仅豁免 TTL 不豁免 128 MiB 硬顶）；
//! 4. F12 `Frame` 面板交互与键盘守卫回归（不激活 `DevToolsPerf`、`Up/Down/H/Enter` 不误隐藏宿主元素、
//!    全局互斥 `DevToolsPickMode` 与分层 `Escape`、三档断点 `>=960` / `640..960` / `<640` 零崩溃）。

use std::time::{Duration, Instant};

use unbound_abi::{Dim, Edges, RawNodeDesc};
use unbound_app::render_capture_store::{
    DEFAULT_TTL_SECS, MAX_BYTES, RenderCaptureError, RenderCaptureStore,
};
use unbound_app::testing::{InteractionDriver, OffscreenInitError, OffscreenTestHarness};
use unbound_app::{
    AppContext, AppEvent, AppKey, Application, DirtyFlags, EventOutcome, Modifiers,
    TelemetryConsumer, ViewBuilder,
};
use unbound_devtools::{
    DEVTOOLS_FRAME_SEARCH_FOCUS_ID, DevToolsAction, DevToolsDockSide, DevToolsPanel,
    DevToolsPickMode, PerformanceSubView,
};
use unbound_gpu::capture::{
    CaptureMode, DiagnosticViewMode, DualLayerEpoch, FrameCaptureResult, RenderFrameCapture,
};
use unbound_math::Vec2;
use unbound_theme::{ThemeKind, Token};
use unbound_widgets::{ButtonDesc, ButtonVariant};

const ROOT_KEY: u64 = 9600;
const PRIMARY_BTN_KEY: u64 = 9601;
const SECONDARY_BTN_KEY: u64 = 9602;
const EXTRA_BTN_KEY: u64 = 9603;

#[derive(Default)]
struct E2eRenderAppState {
    show_extra_button: bool,
}

#[derive(Default)]
struct E2eRenderApp;

impl Application for E2eRenderApp {
    type State = E2eRenderAppState;

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
        E2eRenderAppState::default()
    }

    fn reduce(
        &mut self,
        state: &mut Self::State,
        event: AppEvent,
        _ctx: &mut AppContext,
    ) -> EventOutcome {
        if let AppEvent::Click { node, .. } = event
            && node == PRIMARY_BTN_KEY
        {
            state.show_extra_button = !state.show_extra_button;
            return EventOutcome::new(DirtyFlags::LAYOUT | DirtyFlags::PAINT | DirtyFlags::A11Y);
        }
        EventOutcome::new(DirtyFlags::NONE)
    }

    fn view(&mut self, state: &Self::State, view: &mut ViewBuilder<'_>) {
        let vp = view.ctx.viewport;
        view.container(
            ROOT_KEY,
            RawNodeDesc::container()
                .column()
                .width(Dim::px(vp.x.max(120.0)))
                .height(Dim::px(vp.y.max(120.0)))
                .padding(Edges::all(20.0))
                .gap(12.0)
                .fill_token(u32::from(Token::SURFACE.raw())),
            |root| {
                root.button(
                    PRIMARY_BTN_KEY,
                    ButtonDesc::label("Render E2E Primary").variant(ButtonVariant::Primary),
                );
                root.button(SECONDARY_BTN_KEY, ButtonDesc::label("Render E2E Secondary"));
                if state.show_extra_button {
                    root.button(
                        EXTRA_BTN_KEY,
                        ButtonDesc::label("Render E2E Extra").variant(ButtonVariant::Primary),
                    );
                }
            },
        );
    }
}

fn try_init_harness(width: u32, height: u32) -> Option<OffscreenTestHarness<E2eRenderApp>> {
    match OffscreenTestHarness::try_new(E2eRenderApp, width, height) {
        Ok(mut h) => {
            h = h.with_on_before_render(|rt| {
                rt.set_theme(ThemeKind::Dark);
            });
            h.runtime_mut().request_full_rebuild();
            Some(h)
        }
        Err(OffscreenInitError::NoVulkanDevice(reason)) => {
            eprintln!("skipping #1496 GPU E2E test: {reason}");
            None
        }
        Err(err) => panic!("OffscreenTestHarness init failed: {err}"),
    }
}

fn synthetic_capture_result(
    frame_index: u64,
    mode: CaptureMode,
    rt_bytes: u64,
    epoch: DualLayerEpoch,
) -> FrameCaptureResult {
    let mut capture = RenderFrameCapture::unavailable(mode, frame_index, epoch, (1920, 1080));
    capture.rt_snapshot_bytes = rt_bytes;
    FrameCaptureResult {
        capture,
        rt_textures: Vec::new(),
    }
}

#[cfg(feature = "control-plane")]
mod mcp_e2e {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpStream;
    use std::path::PathBuf;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::thread;
    use std::time::{SystemTime, UNIX_EPOCH};

    use serde_json::{Value, json};
    use unbound_app::AppRuntime;
    use unbound_app::control_plane::{
        ControlPlaneConfig, ControlPlaneGateway, ControlPlanePolicy, ControlPlaneTransport,
        DevToolsNavigateRequest, ERR_CODE_CAPTURE_ABORTED_DEVICE_LOST,
        ERR_CODE_CAPTURE_ABORTED_RESIZE, ERR_CODE_CAPTURE_EXPIRED,
        ERR_CODE_CAPTURE_WINDOW_MISMATCH, ERR_CODE_PIXEL_OUT_OF_BOUNDS,
        ERR_CODE_PNG_PATH_DISABLED_CROSS_DEVICE, ERR_CODE_WINDOW_NOT_RENDERABLE,
        RENDER_CAPTURE_SUMMARY_MAX_BYTES, ReadbackPixels, ScopedHostHooks, WindowSummary,
        decode_base64,
    };
    use unbound_app::ctl::run_ctl_args;
    use unbound_app::mcp_settings::{McpSettingsConfig, McpTransportMode};
    use unbound_app::render_capture_store::{CaptureStatePhase, WindowRenderability};
    use unbound_gpu::PixelHistoryQuery;
    use unbound_gpu::Renderer;
    use unbound_gpu::capture::PixelHistoryEntry;

    fn unique_temp_dir(tag: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        std::env::temp_dir().join(format!("unbound-1496-{tag}-{}-{nanos}", std::process::id()))
    }

    fn http_request(
        addr: &str,
        method: &str,
        path: &str,
        token: &str,
        body: Option<&str>,
    ) -> (u16, String) {
        let mut stream = TcpStream::connect(addr).expect("connect control-plane loopback");
        stream
            .set_read_timeout(Some(Duration::from_secs(10)))
            .expect("set socket timeout");
        let body_bytes = body.unwrap_or("").as_bytes();
        let mut req = format!(
            "{method} {path} HTTP/1.1\r\nHost: {addr}\r\nAuthorization: Bearer {token}\r\nConnection: close\r\n"
        );
        if !body_bytes.is_empty() || method == "POST" {
            req.push_str("Content-Type: application/json\r\n");
            req.push_str(&format!("Content-Length: {}\r\n", body_bytes.len()));
        }
        req.push_str("\r\n");
        stream.write_all(req.as_bytes()).expect("write request");
        if !body_bytes.is_empty() {
            stream.write_all(body_bytes).expect("write body");
        }
        stream.flush().expect("flush");
        let mut raw = String::new();
        stream.read_to_string(&mut raw).expect("read response");
        let (head, body_part) = raw.split_once("\r\n\r\n").expect("split HTTP response");
        let status = head
            .lines()
            .next()
            .and_then(|line| line.split_whitespace().nth(1))
            .and_then(|code| code.parse::<u16>().ok())
            .expect("parse HTTP status");
        (status, body_part.to_owned())
    }

    fn mcp_tools_call(addr: &str, token: &str, id: u64, name: &str, arguments: Value) -> Value {
        let payload = json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": "tools/call",
            "params": {
                "name": name,
                "arguments": arguments
            }
        });
        let (st, body) = http_request(
            addr,
            "POST",
            "/mcp",
            token,
            Some(&serde_json::to_string(&payload).expect("serialize mcp call")),
        );
        assert_eq!(st, 200, "MCP HTTP status must be 200: {body}");
        serde_json::from_str(&body).expect("parse MCP JSON-RPC response")
    }

    fn mcp_tool_json(resp: &Value) -> Value {
        let text = resp["result"]["content"][0]["text"]
            .as_str()
            .expect("MCP content[0].text must be string");
        serde_json::from_str(text).expect("parse MCP tool JSON payload")
    }

    /// 将真实离屏 Vulkan [`Renderer`] 桥接到公开 [`ScopedHostHooks`] 契约。
    struct LiveGpuHarnessHooks<'a> {
        renderer: Option<&'a mut Renderer>,
        renderability_override: Option<WindowRenderability>,
    }

    impl<A: Application> ScopedHostHooks<A> for LiveGpuHarnessHooks<'_> {
        fn has_live_gpu_renderer(&self) -> bool {
            self.renderer.is_some()
        }

        fn window_renderability(&self, runtime: &AppRuntime<A>) -> Option<WindowRenderability> {
            if let Some(ov) = self.renderability_override {
                return Some(ov);
            }
            let vp = runtime.full_viewport();
            Some(WindowRenderability::renderable(
                vp.x.max(1.0) as u32,
                vp.y.max(1.0) as u32,
            ))
        }

        fn query_pixel_history(
            &mut self,
            capture: &FrameCaptureResult,
            scene_x: u32,
            scene_y: u32,
            node_spans: &[unbound_gpu::NodePrimitiveSpan],
            custom_viewports: &[unbound_gpu::CustomViewportPlacement],
        ) -> Option<Result<Vec<PixelHistoryEntry>, String>> {
            let renderer = self.renderer.as_deref_mut()?;
            let query = PixelHistoryQuery {
                x: scene_x,
                y: scene_y,
                node_spans: node_spans.to_vec(),
                custom_viewports: custom_viewports.to_vec(),
            };
            Some(
                renderer
                    .query_pixel_history(capture, &query)
                    .map(|res| res.entries)
                    .map_err(|err| err.to_string()),
            )
        }

        fn readback_captured_rt(
            &mut self,
            capture: &FrameCaptureResult,
            snapshot_index: usize,
        ) -> Option<Result<ReadbackPixels, String>> {
            let renderer = self.renderer.as_deref()?;
            let tex = capture.rt_textures.get(snapshot_index)?;
            let width = tex.meta.width;
            let height = tex.meta.height;
            if tex.meta.is_depth {
                Some(
                    tex.readback_depth_f32(&renderer.gpu)
                        .map(|depths| ReadbackPixels::DepthF32 {
                            width,
                            height,
                            depths,
                        })
                        .map_err(|err| err.to_string()),
                )
            } else {
                let is_bgra = matches!(
                    tex.meta.format,
                    unbound_gpu::vk::Format::B8G8R8A8_SRGB
                        | unbound_gpu::vk::Format::B8G8R8A8_UNORM
                );
                Some(
                    tex.readback_color_bytes(&renderer.gpu)
                        .map(|mut bytes| {
                            if is_bgra {
                                for px in bytes.chunks_exact_mut(4) {
                                    px.swap(0, 2);
                                }
                            }
                            ReadbackPixels::Rgba8 {
                                width,
                                height,
                                rgba: bytes,
                            }
                        })
                        .map_err(|err| err.to_string()),
                )
            }
        }

        fn set_live_diagnostic_mode(&mut self, mode: DiagnosticViewMode) {
            if let Some(renderer) = self.renderer.as_deref_mut() {
                renderer.set_live_diagnostic_mode(mode);
            }
        }
    }

    struct StopOnDrop(Arc<AtomicBool>);
    impl Drop for StopOnDrop {
        fn drop(&mut self) {
            self.0.store(true, Ordering::Relaxed);
        }
    }

    /// 矩阵 1：在 `TelemetryMode::Off` 下打通真实 Lavapipe GPU + `RenderCaptureStore` + MCP 全链路。
    #[test]
    fn e2e_1496_gpu_store_mcp_full_pipeline_under_telemetry_off() {
        let Some(mut harness) = try_init_harness(960, 600) else {
            return;
        };
        let baseline_normal = harness
            .render_frame(1.0 / 60.0)
            .expect("render baseline normal frame");
        assert!(
            harness.runtime().performance().consumers().is_empty(),
            "test must start strictly in TelemetryMode::Off"
        );

        let dir = unique_temp_dir("full-pipeline");
        let cfg = ControlPlaneConfig::default()
            .with_app_name("render-1496-e2e")
            .with_policy(ControlPlanePolicy::Enabled)
            .with_transport(ControlPlaneTransport::LoopbackHttp)
            .with_runtime_dir(dir.clone());
        let gateway = ControlPlaneGateway::start(cfg).expect("start gateway");
        let addr = gateway.tcp_addr().expect("tcp addr").to_string();
        let token = gateway.token().expect("token").to_owned();
        let handle = gateway.register_window(WindowSummary {
            id: 1,
            title: "Main E2E Host".to_owned(),
            is_main: true,
            is_focused: true,
            width: 960,
            height: 600,
        });

        let stop = Arc::new(AtomicBool::new(false));
        let redraw_wakeups = Arc::new(AtomicUsize::new(0));
        let dock_left_requested = Arc::new(AtomicBool::new(false));
        let dock_left_applied = Arc::new(AtomicBool::new(false));
        let toggle_extra_requested = Arc::new(AtomicBool::new(false));
        let toggle_extra_applied = Arc::new(AtomicBool::new(false));
        let diag_frame_requested = Arc::new(AtomicBool::new(false));
        let diag_frame_ready = Arc::new(AtomicBool::new(false));
        let diag_frame_differs = Arc::new(AtomicBool::new(false));
        let diag_restored_normal = Arc::new(AtomicBool::new(false));

        let stop_bg = Arc::clone(&stop);
        let addr_bg = addr.clone();
        let token_bg = token.clone();
        let wakeups_bg = Arc::clone(&redraw_wakeups);
        let dock_req_bg = Arc::clone(&dock_left_requested);
        let dock_ack_bg = Arc::clone(&dock_left_applied);
        let extra_req_bg = Arc::clone(&toggle_extra_requested);
        let extra_ack_bg = Arc::clone(&toggle_extra_applied);
        let diag_req_bg = Arc::clone(&diag_frame_requested);
        let diag_ready_bg = Arc::clone(&diag_frame_ready);
        let diag_diff_bg = Arc::clone(&diag_frame_differs);

        let client = thread::spawn(move || {
            let _guard = StopOnDrop(stop_bg);

            // 1. TelemetryMode::Off 下通过 MCP 触发 TimingOnly：恰好单帧唤醒且摘要 <= 8 KiB。
            let before_wake = wakeups_bg.load(Ordering::SeqCst);
            let resp_timing = mcp_tools_call(
                &addr_bg,
                &token_bg,
                1,
                "render_capture",
                json!({ "mode": "timing_only" }),
            );
            assert!(
                !resp_timing["result"]["isError"].as_bool().unwrap_or(false),
                "render_capture(timing_only) failed: {resp_timing}"
            );
            let timing_text = resp_timing["result"]["content"][0]["text"]
                .as_str()
                .expect("timing text");
            assert!(
                timing_text.len() <= RENDER_CAPTURE_SUMMARY_MAX_BYTES,
                "TimingOnly summary exceeded 8 KiB: {} bytes",
                timing_text.len()
            );
            let timing_sum: Value = serde_json::from_str(timing_text).expect("timing json");
            let timing_cid = timing_sum["captureId"].as_u64().expect("timing captureId");
            assert_eq!(timing_sum["mode"], "timing_only");
            assert_eq!(timing_sum["schemaVersion"], 1);
            assert_eq!(timing_sum["rtSnapshotCount"], 0);
            assert_eq!(timing_sum["rtSnapshotBytes"], 0);
            assert!(timing_sum["totalEvents"].as_u64().unwrap_or(0) > 0);
            assert_eq!(
                wakeups_bg.load(Ordering::SeqCst) - before_wake,
                1,
                "TimingOnly capture must trigger exactly one single-frame redraw wakeup"
            );

            // 2. 切入左侧停靠 DevTools（产生非零 last_host_offset.x）并增加一个宿主按钮，
            //    再通过 MCP 触发 Inspect 抓帧（默认 includeDevtools=false）。
            dock_req_bg.store(true, Ordering::SeqCst);
            while !dock_ack_bg.load(Ordering::SeqCst) {
                thread::sleep(Duration::from_millis(5));
            }
            extra_req_bg.store(true, Ordering::SeqCst);
            while !extra_ack_bg.load(Ordering::SeqCst) {
                thread::sleep(Duration::from_millis(5));
            }

            let before_inspect_wake = wakeups_bg.load(Ordering::SeqCst);
            let resp_inspect = mcp_tools_call(
                &addr_bg,
                &token_bg,
                2,
                "render_capture",
                json!({ "mode": "inspect" }),
            );
            assert!(
                !resp_inspect["result"]["isError"].as_bool().unwrap_or(false),
                "render_capture(inspect) failed: {resp_inspect}"
            );
            let inspect_text = resp_inspect["result"]["content"][0]["text"]
                .as_str()
                .expect("inspect text");
            assert!(
                inspect_text.len() <= RENDER_CAPTURE_SUMMARY_MAX_BYTES,
                "Inspect summary exceeded 8 KiB: {} bytes",
                inspect_text.len()
            );
            let inspect_sum: Value = serde_json::from_str(inspect_text).expect("inspect json");
            let inspect_cid = inspect_sum["captureId"]
                .as_u64()
                .expect("inspect captureId");
            assert_eq!(inspect_sum["mode"], "inspect");
            assert_eq!(inspect_sum["includeDevtools"], false);
            assert!(
                inspect_sum["rtSnapshotCount"].as_u64().unwrap_or(0) >= 1,
                "Inspect must capture at least one anchor RT snapshot: {inspect_sum}"
            );
            assert!(inspect_sum["rtSnapshotBytes"].as_u64().unwrap_or(0) > 0);
            assert_eq!(
                wakeups_bg.load(Ordering::SeqCst) - before_inspect_wake,
                1,
                "Inspect capture must trigger exactly one single-frame redraw wakeup"
            );

            // 3. render_list_events 分页遍历，核验 offset/limit/hasMore 语义。
            let page1 = mcp_tool_json(&mcp_tools_call(
                &addr_bg,
                &token_bg,
                3,
                "render_list_events",
                json!({ "captureId": inspect_cid, "offset": 0, "limit": 2 }),
            ));
            let total_events = page1["totalEvents"].as_u64().expect("total events");
            assert!(
                total_events >= 2,
                "expected multiple GPU pass events: {page1}"
            );
            assert_eq!(page1["events"].as_array().expect("events").len(), 2);
            if total_events > 2 {
                assert_eq!(page1["hasMore"], true);
                let page2 = mcp_tool_json(&mcp_tools_call(
                    &addr_bg,
                    &token_bg,
                    4,
                    "render_list_events",
                    json!({ "captureId": inspect_cid, "offset": 2, "limit": 200 }),
                ));
                assert_eq!(page2["hasMore"], false);
                assert_eq!(
                    2 + page2["events"].as_array().expect("events p2").len() as u64,
                    total_events
                );
            }

            // 4. render_inspect_event：查找 ui_pass 并校验管线状态、资源与图元分页（limit <= 50）。
            let all_events = mcp_tool_json(&mcp_tools_call(
                &addr_bg,
                &token_bg,
                5,
                "render_list_events",
                json!({ "captureId": inspect_cid, "offset": 0, "limit": 200 }),
            ));
            let ui_event_id = all_events["events"]
                .as_array()
                .expect("all events")
                .iter()
                .find(|ev| ev["kind"] == "ui_pass")
                .and_then(|ev| ev["eventId"].as_u64())
                .expect("expected a ui_pass event in GPU capture");
            let inspected = mcp_tool_json(&mcp_tools_call(
                &addr_bg,
                &token_bg,
                6,
                "render_inspect_event",
                json!({
                    "captureId": inspect_cid,
                    "eventId": ui_event_id,
                    "includePrimitives": true,
                    "primitiveOffset": 0,
                    "primitiveLimit": 3
                }),
            ));
            assert_eq!(inspected["event"]["eventId"], ui_event_id);
            assert_eq!(inspected["pipeline"]["kind"], "ui_pass");
            let prim_items = inspected["primitives"]["items"]
                .as_array()
                .expect("primitive page items");
            assert!(!prim_items.is_empty() && prim_items.len() <= 3);

            // 5. render_pixel_history：验证左侧停靠产生的非零 hostOffsetPx 自动扣除与越界报错。
            let pix_ok = mcp_tool_json(&mcp_tools_call(
                &addr_bg,
                &token_bg,
                7,
                "render_pixel_history",
                json!({ "captureId": inspect_cid, "x": 40, "y": 36 }),
            ));
            let host_off_x = pix_ok["hostOffsetPx"][0].as_u64().expect("hostOffsetPx.x");
            assert!(
                host_off_x > 0,
                "left-docked DevTools must yield positive hostOffsetPx.x: {pix_ok}"
            );
            assert_eq!(pix_ok["hostPixel"][0], 40);
            assert_eq!(pix_ok["scenePixel"][0], 40 + host_off_x);
            assert!(
                !pix_ok["entries"]
                    .as_array()
                    .expect("pixel entries")
                    .is_empty(),
                "expected at least one UiPrimitive entry covering host content pixel: {pix_ok}"
            );

            // 越界宿主物理坐标（等于 hostViewportExtent.x）必须返回 PIXEL_OUT_OF_BOUNDS。
            let host_w = pix_ok["hostViewportExtent"][0]
                .as_u64()
                .expect("hostViewportExtent.x");
            let pix_oob_resp = mcp_tools_call(
                &addr_bg,
                &token_bg,
                8,
                "render_pixel_history",
                json!({ "captureId": inspect_cid, "x": host_w, "y": 10 }),
            );
            assert_eq!(pix_oob_resp["result"]["isError"], true);
            let pix_oob_err = mcp_tool_json(&pix_oob_resp);
            assert_eq!(pix_oob_err["code"], ERR_CODE_PIXEL_OUT_OF_BOUNDS);

            // 6. render_readback_target：默认 png_path 落盘私有目录（0700/0600）+ 像素统计 + inline_png + stats_only。
            let rb_path = mcp_tool_json(&mcp_tools_call(
                &addr_bg,
                &token_bg,
                9,
                "render_readback_target",
                json!({ "captureId": inspect_cid }),
            ));
            let png_path_str = rb_path["pngPath"]
                .as_str()
                .expect("default png_path must return private file path");
            let png_path = PathBuf::from(png_path_str);
            assert!(png_path.exists(), "exported PNG must exist at {png_path:?}");
            let png_bytes = std::fs::read(&png_path).expect("read exported png");
            assert!(
                png_bytes.starts_with(b"\x89PNG\r\n\x1a\n"),
                "exported file must be valid PNG"
            );
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let file_mode = std::fs::metadata(&png_path)
                    .expect("file meta")
                    .permissions()
                    .mode()
                    & 0o777;
                let dir_mode = std::fs::metadata(png_path.parent().expect("parent dir"))
                    .expect("dir meta")
                    .permissions()
                    .mode()
                    & 0o777;
                assert_eq!(dir_mode, 0o700, "private capture dir must be 0700");
                assert_eq!(file_mode, 0o600, "private capture PNG must be 0600");
            }
            let sha_path = rb_path["stats"]["sha256"].as_str().expect("sha256");
            assert_eq!(sha_path.len(), 64);
            assert_eq!(rb_path["stats"]["nanInfCount"], 0);
            assert!(
                rb_path["stats"]["nonZeroRatio"].as_f64().unwrap_or(0.0) > 0.0,
                "real GPU rendered frame must have non-zero pixels: {rb_path}"
            );

            let rb_inline = mcp_tool_json(&mcp_tools_call(
                &addr_bg,
                &token_bg,
                10,
                "render_readback_target",
                json!({ "captureId": inspect_cid, "format": "inline_png", "maxDim": 128 }),
            ));
            assert!(rb_inline["inlineWidth"].as_u64().unwrap_or(999) <= 128);
            assert!(rb_inline["inlineHeight"].as_u64().unwrap_or(999) <= 128);
            let inline_bytes = decode_base64(
                rb_inline["inlinePngBase64"]
                    .as_str()
                    .expect("inlinePngBase64"),
            )
            .expect("decode inline png");
            assert!(inline_bytes.starts_with(b"\x89PNG\r\n\x1a\n"));

            let rb_stats = mcp_tool_json(&mcp_tools_call(
                &addr_bg,
                &token_bg,
                11,
                "render_readback_target",
                json!({ "captureId": inspect_cid, "format": "stats_only" }),
            ));
            assert_eq!(rb_stats["stats"]["sha256"].as_str(), Some(sha_path));
            assert!(rb_stats["pngPath"].is_null());

            // 7. render_diff_captures：对比 TimingOnly 与 Inspect（带新增按钮），验证增量统计。
            let diff = mcp_tool_json(&mcp_tools_call(
                &addr_bg,
                &token_bg,
                12,
                "render_diff_captures",
                json!({
                    "baseCaptureId": timing_cid,
                    "targetCaptureId": inspect_cid
                }),
            ));
            assert_eq!(diff["baseCaptureId"], timing_cid);
            assert_eq!(diff["targetCaptureId"], inspect_cid);
            assert!(
                diff["deltaRtSnapshotBytes"].as_i64().unwrap_or(0) > 0,
                "Inspect capture must have positive RT snapshot byte delta over TimingOnly: {diff}"
            );
            assert!(
                diff["deltaTotalPrimitives"].as_i64().unwrap_or(0) > 0,
                "adding extra host button must increase total primitives: {diff}"
            );

            // 8. render_set_diagnostic_mode：切换实时主视口 Overdraw 并验证真实像素变化，再切回 Normal。
            let diag_on = mcp_tool_json(&mcp_tools_call(
                &addr_bg,
                &token_bg,
                13,
                "render_set_diagnostic_mode",
                json!({ "mode": "overdraw", "surface": "live_viewport" }),
            ));
            assert_eq!(diag_on["mode"], "overdraw");
            assert_eq!(diag_on["surface"], "live_viewport");

            diag_req_bg.store(true, Ordering::SeqCst);
            while !diag_ready_bg.load(Ordering::SeqCst) {
                thread::sleep(Duration::from_millis(5));
            }
            assert!(
                diag_diff_bg.load(Ordering::SeqCst),
                "render_set_diagnostic_mode(overdraw) must visibly alter live GPU rendered frame"
            );

            let diag_off = mcp_tool_json(&mcp_tools_call(
                &addr_bg,
                &token_bg,
                14,
                "render_set_diagnostic_mode",
                json!({ "mode": "normal", "surface": "live_viewport" }),
            ));
            assert_eq!(diag_off["mode"], "normal");
        });

        while !stop.load(Ordering::Relaxed) {
            if dock_left_requested.swap(false, Ordering::SeqCst) {
                harness.key_tap(AppKey::F(12), Modifiers::default());
                harness.runtime_mut().dispatch_devtools_action(
                    DevToolsAction::SetDockSide(DevToolsDockSide::Left),
                    Vec2::new(960.0, 600.0),
                );
                let _ = harness.render_frame(1.0 / 60.0).expect("render left dock");
                dock_left_applied.store(true, Ordering::SeqCst);
            }
            if toggle_extra_requested.swap(false, Ordering::SeqCst) {
                harness.runtime_mut().state_mut().show_extra_button = true;
                harness.runtime_mut().request_full_rebuild();
                let _ = harness
                    .render_frame(1.0 / 60.0)
                    .expect("render extra button");
                toggle_extra_applied.store(true, Ordering::SeqCst);
            }
            if diag_frame_requested.swap(false, Ordering::SeqCst) {
                // 关闭 F12 面板以验证 MCP live_viewport 诊断模式在 F12 关闭时依然生效（回归护栏）。
                if harness.runtime().inspector().enabled() {
                    harness.key_tap(AppKey::F(12), Modifiers::default());
                }
                assert_eq!(
                    harness.runtime().desired_live_diagnostic_mode(),
                    DiagnosticViewMode::Overdraw,
                    "MCP live_viewport Overdraw must survive frame render even when F12 is closed"
                );
                let overdraw_img = harness
                    .render_frame(1.0 / 60.0)
                    .expect("render live overdraw frame");
                let differs = overdraw_img.rgba != baseline_normal.rgba;
                diag_frame_differs.store(differs, Ordering::SeqCst);
                diag_frame_ready.store(true, Ordering::SeqCst);
            }

            {
                let (rt, renderer) = harness.runtime_and_renderer_mut();
                let mut hooks = LiveGpuHarnessHooks {
                    renderer,
                    renderability_override: None,
                };
                handle.drain_with_hooks(rt, 1, None, Some(&mut hooks), None);
            }

            // 仅在状态机发出一次性 redraw 请求时渲染恰好 1 帧，随后回归静止态。
            if harness
                .runtime_mut()
                .render_captures_mut()
                .take_pending_redraw_request()
            {
                redraw_wakeups.fetch_add(1, Ordering::SeqCst);
                let _ = harness
                    .render_frame(1.0 / 60.0)
                    .expect("render single armed capture frame");
                assert_eq!(
                    harness.runtime().render_captures().phase(),
                    CaptureStatePhase::Idle,
                    "store must return to Idle immediately after capture completion"
                );
                assert!(
                    harness
                        .runtime()
                        .render_captures()
                        .next_poll_deadline()
                        .is_none(),
                    "Idle store must report zero poll deadlines (ADR-0103)"
                );
                assert!(
                    harness.runtime().performance().consumers().is_empty(),
                    "render_capture must never alter TelemetryMode::Off"
                );
            }

            thread::sleep(Duration::from_millis(3));
        }

        client.join().expect("client thread");
        assert_eq!(
            harness.runtime().desired_live_diagnostic_mode(),
            DiagnosticViewMode::Normal
        );
        diag_restored_normal.store(true, Ordering::SeqCst);
        assert!(diag_restored_normal.load(Ordering::SeqCst));
        let _ = std::fs::remove_dir_all(dir);
    }

    /// 矩阵 2a：`WINDOW_NOT_RENDERABLE`、`CAPTURE_EXPIRED`（附存活 `captureIds`）与 `CAPTURE_WINDOW_MISMATCH`。
    #[test]
    fn e2e_1496_error_codes_not_renderable_expired_mismatch() {
        let dir = unique_temp_dir("err-codes");
        let cfg = ControlPlaneConfig::default()
            .with_app_name("render-1496-errors")
            .with_policy(ControlPlanePolicy::Enabled)
            .with_transport(ControlPlaneTransport::LoopbackHttp)
            .with_runtime_dir(dir.clone())
            .with_headless(true);
        let gateway = ControlPlaneGateway::start(cfg).expect("start gateway");
        let addr = gateway.tcp_addr().expect("tcp addr").to_string();
        let token = gateway.token().expect("token").to_owned();

        let h1 = gateway.register_window(WindowSummary {
            id: 1,
            title: "Win 1".to_owned(),
            is_main: true,
            is_focused: true,
            width: 800,
            height: 600,
        });
        let h2 = gateway.register_window(WindowSummary {
            id: 2,
            title: "Win 2".to_owned(),
            is_main: false,
            is_focused: false,
            width: 800,
            height: 600,
        });
        let h3 = gateway.register_window(WindowSummary {
            id: 3,
            title: "Win 3 Minimized".to_owned(),
            is_main: false,
            is_focused: false,
            width: 0,
            height: 0,
        });

        let stop = Arc::new(AtomicBool::new(false));
        let spawn_win = |win_id: u64,
                         handle: unbound_app::control_plane::ControlBridgeHandle,
                         renderability: Option<WindowRenderability>,
                         stop_flag: Arc<AtomicBool>| {
            thread::spawn(move || {
                let mut rt = AppRuntime::new(E2eRenderApp, Vec2::new(800.0, 600.0));
                let _ = rt.frame(1.0 / 60.0);
                while !stop_flag.load(Ordering::Relaxed) {
                    let mut hooks = LiveGpuHarnessHooks {
                        renderer: None,
                        renderability_override: renderability,
                    };
                    handle.drain_with_hooks(&mut rt, win_id, None, Some(&mut hooks), None);
                    thread::sleep(Duration::from_millis(2));
                }
            })
        };

        let t1 = spawn_win(1, h1, None, Arc::clone(&stop));
        let t2 = spawn_win(2, h2, None, Arc::clone(&stop));
        let t3 = spawn_win(
            3,
            h3,
            Some(WindowRenderability {
                minimized: true,
                physical_extent: (0, 0),
                suspended: false,
                offscreen: false,
            }),
            Arc::clone(&stop),
        );

        // 1. WINDOW_NOT_RENDERABLE（最小化窗快败）。
        let not_rend = mcp_tools_call(
            &addr,
            &token,
            1,
            "render_capture",
            json!({ "window": "3", "mode": "inspect" }),
        );
        assert_eq!(not_rend["result"]["isError"], true);
        assert_eq!(
            mcp_tool_json(&not_rend)["code"],
            ERR_CODE_WINDOW_NOT_RENDERABLE
        );

        // 2. 在 Win 1 与 Win 2 各自抓一帧，验证 CAPTURE_WINDOW_MISMATCH（显式传错窗与跨窗 Diff）。
        let cap1 = mcp_tool_json(&mcp_tools_call(
            &addr,
            &token,
            2,
            "render_capture",
            json!({ "window": "1", "mode": "timing_only" }),
        ));
        let cid1 = cap1["captureId"].as_u64().expect("cid1");
        let cap2 = mcp_tool_json(&mcp_tools_call(
            &addr,
            &token,
            3,
            "render_capture",
            json!({ "window": "2", "mode": "timing_only" }),
        ));
        let cid2 = cap2["captureId"].as_u64().expect("cid2");

        let mismatch_resp = mcp_tools_call(
            &addr,
            &token,
            4,
            "render_list_events",
            json!({ "window": "2", "captureId": cid1 }),
        );
        assert_eq!(mismatch_resp["result"]["isError"], true);
        let mismatch_err = mcp_tool_json(&mismatch_resp);
        assert_eq!(mismatch_err["code"], ERR_CODE_CAPTURE_WINDOW_MISMATCH);
        assert_eq!(mismatch_err["expectedWindowId"], 1);
        assert_eq!(mismatch_err["requestedWindowId"], 2);

        let diff_mismatch = mcp_tools_call(
            &addr,
            &token,
            5,
            "render_diff_captures",
            json!({ "baseCaptureId": cid1, "targetCaptureId": cid2 }),
        );
        assert_eq!(diff_mismatch["result"]["isError"], true);
        assert_eq!(
            mcp_tool_json(&diff_mismatch)["code"],
            ERR_CODE_CAPTURE_WINDOW_MISMATCH
        );

        // 3. CAPTURE_EXPIRED：查询不存在/已过期 captureId 时严禁静默回退，必须附带存活 activeCaptureIds。
        let expired_resp = mcp_tools_call(
            &addr,
            &token,
            6,
            "render_list_events",
            json!({ "window": "1", "captureId": 999_999 }),
        );
        assert_eq!(expired_resp["result"]["isError"], true);
        let expired_err = mcp_tool_json(&expired_resp);
        assert_eq!(expired_err["code"], ERR_CODE_CAPTURE_EXPIRED);
        let active_ids: Vec<u64> = expired_err["activeCaptureIds"]
            .as_array()
            .expect("activeCaptureIds")
            .iter()
            .filter_map(Value::as_u64)
            .collect();
        assert!(
            active_ids.contains(&cid1),
            "CAPTURE_EXPIRED must report activeCaptureIds containing {cid1}: {expired_err}"
        );

        stop.store(true, Ordering::Relaxed);
        t1.join().expect("t1");
        t2.join().expect("t2");
        t3.join().expect("t3");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// 矩阵 2b：真实 GPU 在飞任务遇 Resize -> `CAPTURE_ABORTED_RESIZE`；遇 `DeviceLost` -> `CAPTURE_ABORTED_DEVICE_LOST`。
    #[test]
    fn e2e_1496_error_codes_aborted_resize_and_device_lost() {
        let Some(mut harness) = try_init_harness(640, 480) else {
            return;
        };
        let _ = harness.render_frame(1.0 / 60.0).expect("initial frame");

        let dir = unique_temp_dir("aborted-epochs");
        let cfg = ControlPlaneConfig::default()
            .with_app_name("render-1496-abort")
            .with_policy(ControlPlanePolicy::Enabled)
            .with_transport(ControlPlaneTransport::LoopbackHttp)
            .with_runtime_dir(dir.clone());
        let gateway = ControlPlaneGateway::start(cfg).expect("start gateway");
        let addr = gateway.tcp_addr().expect("tcp addr").to_string();
        let token = gateway.token().expect("token").to_owned();
        let handle = gateway.register_window(WindowSummary {
            id: 1,
            title: "Abort Host".to_owned(),
            is_main: true,
            is_focused: true,
            width: 640,
            height: 480,
        });

        let stop = Arc::new(AtomicBool::new(false));
        let phase = Arc::new(AtomicUsize::new(0));
        let stop_bg = Arc::clone(&stop);
        let addr_bg = addr.clone();
        let token_bg = token.clone();
        let phase_bg = Arc::clone(&phase);

        let client = thread::spawn(move || {
            let _guard = StopOnDrop(stop_bg);

            // 第 1 阶段：触发实时 GPU 抓帧，在飞期间由宿主触发 resize_target -> CAPTURE_ABORTED_RESIZE。
            phase_bg.store(1, Ordering::SeqCst);
            let resize_resp = mcp_tools_call(
                &addr_bg,
                &token_bg,
                1,
                "render_capture",
                json!({ "mode": "inspect" }),
            );
            assert_eq!(resize_resp["result"]["isError"], true);
            assert_eq!(
                mcp_tool_json(&resize_resp)["code"],
                ERR_CODE_CAPTURE_ABORTED_RESIZE
            );

            // 第 2 阶段：再次触发实时 GPU 抓帧，在飞期间由宿主触发 simulate_device_lost_recovery -> CAPTURE_ABORTED_DEVICE_LOST。
            phase_bg.store(2, Ordering::SeqCst);
            let lost_resp = mcp_tools_call(
                &addr_bg,
                &token_bg,
                2,
                "render_capture",
                json!({ "mode": "inspect" }),
            );
            assert_eq!(lost_resp["result"]["isError"], true);
            assert_eq!(
                mcp_tool_json(&lost_resp)["code"],
                ERR_CODE_CAPTURE_ABORTED_DEVICE_LOST
            );
        });

        while !stop.load(Ordering::Relaxed) {
            {
                let (rt, renderer) = harness.runtime_and_renderer_mut();
                let mut hooks = LiveGpuHarnessHooks {
                    renderer,
                    renderability_override: None,
                };
                handle.drain_with_hooks(rt, 1, None, Some(&mut hooks), None);
            }
            if harness
                .runtime_mut()
                .render_captures_mut()
                .take_pending_redraw_request()
            {
                match phase.load(Ordering::SeqCst) {
                    1 => {
                        harness
                            .resize_target(720, 500)
                            .expect("resize_target during in-flight capture");
                    }
                    2 => {
                        harness
                            .simulate_device_lost_recovery()
                            .expect("simulate_device_lost_recovery during in-flight capture");
                    }
                    _ => {}
                }
            }
            thread::sleep(Duration::from_millis(2));
        }

        client.join().expect("client thread");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// 矩阵 2c：`CrossDeviceHttp` 禁用 `png_path` 与旧 `perf_capture_frame` 三端 + UI 枚举彻底清退。
    #[test]
    fn e2e_1496_cross_device_http_blocks_png_path_and_legacy_entry_removed() {
        let dir = unique_temp_dir("cross-device-legacy");
        let cfg = ControlPlaneConfig::default()
            .with_app_name("render-1496-security")
            .with_policy(ControlPlanePolicy::Enabled)
            .with_transport(ControlPlaneTransport::LoopbackHttp)
            .with_runtime_dir(dir.clone())
            .with_headless(true);
        let gateway = ControlPlaneGateway::start(cfg).expect("start gateway");
        let addr = gateway.tcp_addr().expect("tcp addr").to_string();
        let token = gateway.token().expect("token").to_owned();
        let handle = gateway.register_window(WindowSummary {
            id: 1,
            title: "Security Host".to_owned(),
            is_main: true,
            is_focused: true,
            width: 640,
            height: 480,
        });

        let stop = Arc::new(AtomicBool::new(false));
        let stop_bg = Arc::clone(&stop);
        let pump = thread::spawn(move || {
            let mut rt = AppRuntime::new(E2eRenderApp, Vec2::new(640.0, 480.0));
            let _ = rt.frame(1.0 / 60.0);
            while !stop_bg.load(Ordering::Relaxed) {
                handle.drain(&mut rt, 1, None, None, None);
                thread::sleep(Duration::from_millis(2));
            }
        });

        // 1. 验证旧 perf_capture_frame 三端入口与 PerformanceSubView::FrameCapture 彻底清退。
        //    (a) MCP tools/list 包含全部 8 个 render_*，不包含 perf_capture_frame。
        let (st, list_body) = http_request(
            &addr,
            "POST",
            "/mcp",
            &token,
            Some(r#"{"jsonrpc":"2.0","id":1,"method":"tools/list","params":{}}"#),
        );
        assert_eq!(st, 200);
        let list_json: Value = serde_json::from_str(&list_body).expect("tools/list json");
        let names: Vec<&str> = list_json["result"]["tools"]
            .as_array()
            .expect("tools array")
            .iter()
            .filter_map(|t| t["name"].as_str())
            .collect();
        assert!(
            !names.contains(&"perf_capture_frame"),
            "legacy MCP tool perf_capture_frame must be deleted"
        );
        for expected in [
            "render_capture",
            "render_list_captures",
            "render_list_events",
            "render_inspect_event",
            "render_pixel_history",
            "render_readback_target",
            "render_diff_captures",
            "render_set_diagnostic_mode",
        ] {
            assert!(
                names.contains(&expected),
                "missing first-class MCP tool `{expected}`"
            );
        }

        //    (b) REST POST /perf/capture-frame 返回 404。
        let (legacy_rest_st, _) =
            http_request(&addr, "POST", "/perf/capture-frame", &token, Some("{}"));
        assert_eq!(
            legacy_rest_st, 404,
            "legacy REST POST /perf/capture-frame must return 404"
        );

        //    (c) CLI `ctl perf capture-frame` 拒绝执行。
        let cli_args = vec![
            "--addr".to_owned(),
            addr.clone(),
            "--token".to_owned(),
            token.clone(),
            "perf".to_owned(),
            "capture-frame".to_owned(),
        ];
        assert!(
            run_ctl_args(&cli_args, Some("render-1496-security")).is_err(),
            "legacy CLI `ctl perf capture-frame` must be deleted"
        );

        //    (d) PerformanceSubView::ALL 仅保留 Timeline 与 MemoryVram，无 FrameCapture；
        //        DevToolsNavigateRequest 拒绝 perfView="frameCapture" 并接受 panel="frame"。
        assert_eq!(PerformanceSubView::ALL.len(), 2);
        assert!(
            PerformanceSubView::ALL
                .iter()
                .all(|v| !v.label().to_ascii_lowercase().contains("capture"))
        );
        assert!(
            serde_json::from_str::<DevToolsNavigateRequest>(r#"{"perfView":"frameCapture"}"#)
                .is_err(),
            "legacy perfView=frameCapture must fail deserialization"
        );
        let nav_ok: DevToolsNavigateRequest =
            serde_json::from_str(r#"{"panel":"frame","captureId":1,"eventId":2,"pixel":[10,20]}"#)
                .expect("devtools_navigate must accept panel=frame + captureId/eventId/pixel");
        assert_eq!(nav_ok.capture_id, Some(1));
        assert_eq!(nav_ok.event_id, Some(2));
        assert_eq!(nav_ok.pixel, Some([10, 20]));

        // 2. CrossDeviceHttp 模式默认禁止 png_path（MCP + REST 均拦截），允许 stats_only 与 inline_png。
        let cap = mcp_tool_json(&mcp_tools_call(
            &addr,
            &token,
            2,
            "render_capture",
            json!({ "mode": "inspect" }),
        ));
        let cid = cap["captureId"].as_u64().expect("cid");

        let cross_settings = McpSettingsConfig {
            transport: McpTransportMode::CrossDeviceHttp,
            ui_control_enabled: true,
            ..McpSettingsConfig::default()
        };
        gateway.apply_mcp_settings(&cross_settings, None);

        let mcp_blocked = mcp_tools_call(
            &addr,
            &token,
            3,
            "render_readback_target",
            json!({ "captureId": cid }),
        );
        assert_eq!(mcp_blocked["result"]["isError"], true);
        assert_eq!(
            mcp_tool_json(&mcp_blocked)["code"],
            ERR_CODE_PNG_PATH_DISABLED_CROSS_DEVICE
        );

        let (rest_st, rest_body) = http_request(
            &addr,
            "POST",
            "/render/readback-target",
            &token,
            Some(&serde_json::to_string(&json!({ "captureId": cid })).expect("json")),
        );
        assert_eq!(rest_st, 403, "CrossDeviceHttp REST png_path must be 403");
        let rest_err: Value = serde_json::from_str(&rest_body).expect("rest err json");
        assert_eq!(rest_err["code"], ERR_CODE_PNG_PATH_DISABLED_CROSS_DEVICE);

        let mcp_stats = mcp_tools_call(
            &addr,
            &token,
            4,
            "render_readback_target",
            json!({ "captureId": cid, "format": "stats_only" }),
        );
        assert!(!mcp_stats["result"]["isError"].as_bool().unwrap_or(false));
        let mcp_inline = mcp_tools_call(
            &addr,
            &token,
            5,
            "render_readback_target",
            json!({ "captureId": cid, "format": "inline_png", "maxDim": 64 }),
        );
        assert!(!mcp_inline["result"]["isError"].as_bool().unwrap_or(false));

        stop.store(true, Ordering::Relaxed);
        pump.join().expect("pump thread");
        let _ = std::fs::remove_dir_all(dir);
    }
}

/// 矩阵 3a：真实 GPU 下验证双层 Epoch（Resize 保留历史并打标 `viewport_resized_since_capture`，`DeviceLost` 强作废全库）。
#[test]
fn e2e_1496_dual_layer_epoch_real_gpu_resize_preserves_and_device_lost_purges() {
    let Some(mut harness) = try_init_harness(640, 480) else {
        return;
    };
    let _ = harness.render_frame(1.0 / 60.0).expect("initial frame");

    // 1. 通过 F12 动作抓第 1 帧（epoch = (0, 0)）。
    harness.runtime_mut().dispatch_devtools_action(
        DevToolsAction::FrameTriggerCapture(CaptureMode::Inspect),
        Vec2::new(640.0, 480.0),
    );
    let _ = harness.render_frame(1.0 / 60.0).expect("capture frame A");
    let cid_a = harness
        .runtime()
        .render_captures()
        .latest_capture_id()
        .expect("capture A stored");
    let entry_a = harness
        .runtime()
        .render_captures()
        .peek(cid_a)
        .expect("entry A");
    assert!(!entry_a.result.capture.viewport_resized_since_capture);
    let epoch_before = harness.runtime().render_captures().epoch();

    // 2. 触发窗口 Resize：surface_epoch 递增，历史快照 cid_a 必须保留且打标 viewport_resized_since_capture == true。
    harness
        .resize_target(800, 540)
        .expect("resize offscreen target");
    let epoch_after_resize = harness.runtime().render_captures().epoch();
    assert_eq!(epoch_after_resize.device_epoch, epoch_before.device_epoch);
    assert_eq!(
        epoch_after_resize.surface_epoch,
        epoch_before.surface_epoch + 1
    );
    let preserved = harness
        .runtime()
        .render_captures()
        .peek(cid_a)
        .expect("surface resize must PRESERVE stored historical capture");
    assert!(
        preserved.result.capture.viewport_resized_since_capture,
        "preserved capture must be flagged viewport_resized_since_capture == true"
    );

    // 3. 触发 DeviceLost 恢复：device_epoch 递增，清空全部历史快照并安全释放离屏纹理，访问 cid_a 返回 CAPTURE_EXPIRED。
    harness
        .simulate_device_lost_recovery()
        .expect("simulate device lost recovery");
    let epoch_after_lost = harness.runtime().render_captures().epoch();
    assert_eq!(
        epoch_after_lost.device_epoch,
        epoch_after_resize.device_epoch + 1
    );
    assert!(
        harness.runtime().render_captures().is_empty(),
        "device_epoch bump must purge entire RenderCaptureStore"
    );
    let err = harness
        .runtime_mut()
        .render_captures_mut()
        .get_and_touch(cid_a, Instant::now(), None)
        .expect_err("purged capture must return CAPTURE_EXPIRED");
    assert_eq!(
        err,
        RenderCaptureError::CaptureExpired {
            capture_id: cid_a,
            active_capture_ids: Vec::new(),
        }
    );
}

/// 矩阵 3b：F12 `pin` 仅豁免 300s TTL，绝不豁免 128 MiB 显存硬顶（非选中优先驱逐，极端全 pinned 仍保证 96 MiB 4K 帧可落库），且淘汰自动删盘。
#[test]
fn e2e_1496_store_lru_ttl_and_pin_never_bypasses_128mib_cap() {
    let mib: u64 = 1024 * 1024;
    let mut store = RenderCaptureStore::new();
    let epoch = DualLayerEpoch::new(0, 0);
    let t0 = Instant::now();

    // 1. 写入两条 60 MiB 帧并 pin cid1；推进时间超过 300s TTL -> cid1 存活、cid2 过期。
    let cid1 = store.insert_capture(
        synthetic_capture_result(1, CaptureMode::Inspect, 60 * mib, epoch),
        false,
        10,
        [0.0, 0.0],
        t0,
        None,
    );
    let cid2 = store.insert_capture(
        synthetic_capture_result(2, CaptureMode::Inspect, 60 * mib, epoch),
        false,
        10,
        [0.0, 0.0],
        t0,
        None,
    );
    store.set_pinned(cid1, true, t0, None).expect("pin cid1");
    let exported_cid2 = store
        .write_private_export_for_capture(cid2, "cid2-evict.png", b"dummy-png", t0, None)
        .expect("write private export for cid2");
    assert!(exported_cid2.exists());

    let t_after_ttl = t0 + Duration::from_secs(DEFAULT_TTL_SECS + 5);
    assert!(
        store.get_and_touch(cid1, t_after_ttl, None).is_ok(),
        "pinned capture must survive 300s TTL"
    );
    assert!(
        matches!(
            store.get_and_touch(cid2, t_after_ttl, None),
            Err(RenderCaptureError::CaptureExpired { .. })
        ),
        "unpinned capture must expire after 300s TTL"
    );
    assert!(
        !exported_cid2.exists(),
        "private export file must be removed when capture expires"
    );

    // 2. cid1(pinned, 60 MiB) + cid3(unpinned, 50 MiB) = 110 MiB；插入 cid4(40 MiB) 触发 128 MiB 硬顶 -> 非选中 cid3 优先驱逐。
    let cid3 = store.insert_capture(
        synthetic_capture_result(3, CaptureMode::Inspect, 50 * mib, epoch),
        false,
        10,
        [0.0, 0.0],
        t_after_ttl,
        None,
    );
    let cid4 = store.insert_capture(
        synthetic_capture_result(4, CaptureMode::Inspect, 40 * mib, epoch),
        false,
        10,
        [0.0, 0.0],
        t_after_ttl,
        None,
    );
    assert!(
        store.peek(cid1).is_some(),
        "pinned cid1 must survive when unpinned cid3 can be evicted"
    );
    assert!(
        store.peek(cid3).is_none(),
        "unpinned cid3 must be evicted first"
    );
    assert!(store.peek(cid4).is_some());
    assert!(store.total_bytes() <= MAX_BYTES);

    // 3. 将 cid1(60 MiB) 与 cid4(40 MiB) 全部 pin，再插入 4K 单帧上限 cid5(96 MiB)：
    //    pin 绝不豁免 128 MiB 硬顶，必须淘汰旧 pinned 帧以确保 cid5 必定可落库不死锁。
    store
        .set_pinned(cid4, true, t_after_ttl, None)
        .expect("pin cid4");
    let cid5 = store.insert_capture(
        synthetic_capture_result(5, CaptureMode::Inspect, 96 * mib, epoch),
        false,
        10,
        [0.0, 0.0],
        t_after_ttl,
        None,
    );
    assert!(
        store.peek(cid5).is_some(),
        "96 MiB frame must always fit without deadlock"
    );
    assert!(
        store.total_bytes() <= MAX_BYTES,
        "total bytes {} must never exceed 128 MiB hard cap",
        store.total_bytes()
    );
    assert_eq!(store.len(), 1);
}

/// 矩阵 4a：F12 `Frame` 面板激活不开启 `DevToolsPerf`、`Up/Down/H/Enter` 跨面板键盘守卫、互斥 `DevToolsPickMode` 与分层 `Escape`。
#[test]
fn e2e_1496_f12_frame_panel_telemetry_isolation_and_keyboard_guard() {
    let vp = Vec2::new(1200.0, 760.0);
    let Some(mut harness) = try_init_harness(1200, 760) else {
        return;
    };

    // 1. 打开 F12 并聚焦 DevTools 面板，切入 Frame：TelemetryConsumer::DevToolsPerf 必须保持关闭。
    harness.key_tap(AppKey::F(12), Modifiers::default());
    let _ = harness
        .render_frame(1.0 / 60.0)
        .expect("render F12 focus tree");
    harness
        .runtime_mut()
        .dispatch_devtools_action(DevToolsAction::FocusSearch(false), vp);
    harness
        .runtime_mut()
        .dispatch_devtools_action(DevToolsAction::SelectPanel(DevToolsPanel::Frame), vp);
    let _ = harness.render_frame(1.0 / 60.0).expect("render Frame");
    assert!(harness.runtime().is_frame_panel_active());
    assert!(
        !harness
            .runtime()
            .performance()
            .consumers()
            .contains_consumer(TelemetryConsumer::DevToolsPerf),
        "Frame panel must NEVER activate TelemetryConsumer::DevToolsPerf"
    );

    // 2. 在 Elements 选中 PRIMARY_BTN_KEY，随后切入 Frame / Vram / Console / Performance 依次按 Up / Down / H / Enter：
    //    绝不可误隐藏宿主元素；且在 Vram / Console / Performance 下绝不可篡改 Elements 选中项。
    harness
        .runtime_mut()
        .dispatch_devtools_action(DevToolsAction::SelectPanel(DevToolsPanel::Elements), vp);
    let _ = harness.render_frame(1.0 / 60.0).expect("render Elements");
    harness
        .runtime_mut()
        .inspector_mut()
        .select_node_and_expand(PRIMARY_BTN_KEY, vp);
    harness
        .runtime_mut()
        .inspector_mut()
        .devtools_mut()
        .search_edit
        .set_text("Render");

    for panel in [
        DevToolsPanel::Frame,
        DevToolsPanel::Vram,
        DevToolsPanel::Console,
        DevToolsPanel::Performance,
    ] {
        harness
            .runtime_mut()
            .dispatch_devtools_action(DevToolsAction::SelectPanel(panel), vp);
        let _ = harness.render_frame(1.0 / 60.0).expect("render panel");

        for key in [
            AppKey::Up,
            AppKey::Down,
            AppKey::Character('h'),
            AppKey::Enter,
        ] {
            harness.key_tap(key, Modifiers::default());
            assert!(
                !harness
                    .runtime()
                    .inspector()
                    .devtools()
                    .hidden_nodes
                    .contains(&PRIMARY_BTN_KEY),
                "pressing {key:?} on {panel:?} must NOT hide host element"
            );
            assert_eq!(
                harness.runtime().inspector().devtools().selected_key,
                Some(PRIMARY_BTN_KEY),
                "pressing {key:?} on {panel:?} must NOT mutate Elements selection"
            );
        }
    }

    // 3. 全局互斥 DevToolsPickMode::{Off, Element, Pixel} 与完整 3 层 Escape 退栈。
    harness
        .runtime_mut()
        .dispatch_devtools_action(DevToolsAction::SelectPanel(DevToolsPanel::Frame), vp);
    harness.runtime_mut().dispatch_devtools_action(
        DevToolsAction::FrameTriggerCapture(CaptureMode::Inspect),
        vp,
    );
    let _ = harness.render_frame(1.0 / 60.0).expect("capture Frame");
    let _ = harness
        .render_frame(1.0 / 60.0)
        .expect("render Frame with capture");

    harness
        .runtime_mut()
        .dispatch_devtools_action(DevToolsAction::SetPickMode(DevToolsPickMode::Element), vp);
    assert_eq!(
        harness.runtime().inspector().devtools().pick_mode,
        DevToolsPickMode::Element
    );
    harness
        .runtime_mut()
        .dispatch_devtools_action(DevToolsAction::SetPickMode(DevToolsPickMode::Pixel), vp);
    assert_eq!(
        harness.runtime().inspector().devtools().pick_mode,
        DevToolsPickMode::Pixel
    );

    // 预设已选像素 + 聚焦搜索框，验证分层退栈：搜索焦点 -> PickMode::Pixel -> 锁定像素 -> 永不关 F12。
    harness
        .runtime_mut()
        .inspector_mut()
        .devtools_mut()
        .frame
        .selected_pixel = Some([32, 32]);
    harness.key_tap(
        AppKey::Character('f'),
        Modifiers {
            ctrl: true,
            ..Modifiers::default()
        },
    );
    assert_eq!(
        harness.runtime().focus().focused(),
        Some(DEVTOOLS_FRAME_SEARCH_FOCUS_ID)
    );

    harness.key_tap(AppKey::Escape, Modifiers::default());
    assert_ne!(
        harness.runtime().focus().focused(),
        Some(DEVTOOLS_FRAME_SEARCH_FOCUS_ID)
    );
    assert_eq!(
        harness.runtime().inspector().devtools().pick_mode,
        DevToolsPickMode::Pixel
    );
    assert_eq!(
        harness
            .runtime()
            .inspector()
            .devtools()
            .frame
            .selected_pixel,
        Some([32, 32])
    );

    harness.key_tap(AppKey::Escape, Modifiers::default());
    assert_eq!(
        harness.runtime().inspector().devtools().pick_mode,
        DevToolsPickMode::Off
    );
    assert_eq!(
        harness
            .runtime()
            .inspector()
            .devtools()
            .frame
            .selected_pixel,
        Some([32, 32])
    );

    harness.key_tap(AppKey::Escape, Modifiers::default());
    assert_eq!(
        harness
            .runtime()
            .inspector()
            .devtools()
            .frame
            .selected_pixel,
        None
    );

    for _ in 0..3 {
        harness.key_tap(AppKey::Escape, Modifiers::default());
    }
    assert!(
        harness.runtime().inspector().enabled(),
        "layered Escape must NEVER close F12 DevTools"
    );
}

/// 矩阵 4b：F12 `Frame` 面板三档断点（`>=960` / `640..960` / `<640` 含 `<420` 通道条折叠）Docked + Undocked 零崩溃。
#[test]
fn e2e_1496_f12_frame_panel_three_breakpoints_zero_crash() {
    let Some(mut harness) = try_init_harness(1280, 760) else {
        return;
    };

    harness.key_tap(AppKey::F(12), Modifiers::default());
    harness.runtime_mut().dispatch_devtools_action(
        DevToolsAction::SelectPanel(DevToolsPanel::Frame),
        Vec2::new(1280.0, 760.0),
    );
    harness.runtime_mut().dispatch_devtools_action(
        DevToolsAction::FrameTriggerCapture(CaptureMode::Inspect),
        Vec2::new(1280.0, 760.0),
    );
    let _ = harness.render_frame(1.0 / 60.0).expect("capture Frame");
    assert!(
        harness
            .runtime()
            .render_captures()
            .latest_capture_id()
            .is_some(),
        "expected Inspect capture to be stored before testing responsive breakpoints"
    );

    let mut text_engine = unbound_text::TextEngine::new();
    let mut glyph_cache = unbound_text::GlyphCache::new();

    for (w, h, label) in [
        (1280u32, 760u32, "wide >= 960"),
        (780u32, 700u32, "medium 640..960"),
        (420u32, 680u32, "narrow < 640"),
        (340u32, 680u32, "ultra-narrow < 420"),
    ] {
        harness
            .resize_target(w, h)
            .unwrap_or_else(|e| panic!("resize_target failed at {label}: {e}"));
        let _ = harness
            .render_frame(1.0 / 60.0)
            .unwrap_or_else(|e| panic!("docked render_frame failed at {label}: {e}"));
        assert!(
            harness.runtime().inspector().last_frame_layout().is_some(),
            "docked FramePanelLayout must be populated at {label}"
        );

        let undocked = harness.runtime_mut().render_undocked_devtools_frame(
            Vec2::new(w as f32, h as f32),
            1.0,
            &mut text_engine,
            &mut glyph_cache,
        );
        assert!(
            !undocked.primitives.is_empty(),
            "undocked Frame panel must emit primitives at {label}"
        );
        assert!(
            undocked.preview_slots[0].is_some(),
            "undocked Frame panel must bind primary preview slot at {label}"
        );
        assert!(
            !undocked.inspector_params.is_empty(),
            "undocked Frame panel must forward GpuInspectorParams at {label}"
        );
    }
}

/// 回归测试（P0-1 / P1-1 / P1-4）：
/// 1. 连续触发超过 4 槽上限的真实 `Inspect` 抓帧，淘汰条目的离屏 RT 纹理须先进入 `pending_gpu_destroy`，
///    并在下一帧安全边界自动 `wait_all_in_flight_and_unbind_preview` 后刷空销毁（零 UAF / 零 VRAM 泄漏）；
/// 2. `StoredRenderCapture` 须保留真实的 `node_spans` 快照供 Pixel History 反查。
#[test]
fn e2e_1496_pending_gpu_destroy_deferred_reclaim_and_real_node_spans() {
    use unbound_app::render_capture_store::{RenderCaptureRequest, WindowRenderability};

    let Some(mut harness) = try_init_harness(640, 480) else {
        return;
    };

    let mut ids = Vec::new();
    for _ in 0..5 {
        let now = Instant::now();
        let _outcome = harness
            .runtime_mut()
            .render_captures_mut()
            .request_capture(
                RenderCaptureRequest {
                    mode: CaptureMode::Inspect,
                    include_devtools: false,
                    timeout_ms: 2_000,
                },
                WindowRenderability::renderable(640, 480),
                false,
                now,
                None,
            )
            .expect("request Inspect capture");
        let _ = harness
            .render_frame(1.0 / 60.0)
            .expect("render Inspect frame");
        let cid = harness
            .runtime()
            .render_captures()
            .latest_capture_id()
            .expect("latest capture id");
        ids.push(cid);
    }

    // 第 5 次落库会淘汰第 1 帧，其 GPU RT 纹理必须进入延迟销毁队列等待下一安全帧边界刷空。
    assert_eq!(harness.runtime().render_captures().len(), 4);
    assert!(
        harness
            .runtime()
            .render_captures()
            .has_pending_gpu_destroy(),
        "evicted Inspect capture with GPU RT textures must enter pending_gpu_destroy"
    );

    // 下一帧进入安全边界后必须自动刷空全部延迟销毁纹理。
    let _ = harness
        .render_frame(1.0 / 60.0)
        .expect("render safe boundary flush frame");
    assert!(
        !harness
            .runtime()
            .render_captures()
            .has_pending_gpu_destroy(),
        "safe frame boundary must flush pending_gpu_destroy to zero"
    );

    // 校验最新捕获条目携带真实的 `node_spans` 快照。
    let latest_id = *ids.last().expect("latest id");
    let stored = harness
        .runtime()
        .render_captures()
        .peek(latest_id)
        .expect("latest stored capture");
    assert!(
        !stored.node_spans.is_empty(),
        "stored capture must preserve real node_spans snapshot for Pixel History"
    );
}

/// 回归测试（P1-1）：`Capturing` 状态遭遇异常中止时须立即回退至 `Idle` 并向全部等待者广播错误，
/// 后续新抓帧请求可正常进入 `Armed` 并完成，绝不永久卡死状态机。
#[test]
fn e2e_1496_capturing_abort_returns_to_idle_and_unblocks_next_capture() {
    use unbound_app::render_capture_store::{RenderCaptureRequest, WindowRenderability};

    let mut store = RenderCaptureStore::new();
    let now = Instant::now();
    let (tx, rx) = std::sync::mpsc::channel();
    let _outcome = store
        .request_capture(
            RenderCaptureRequest {
                mode: CaptureMode::Inspect,
                include_devtools: false,
                timeout_ms: 2_000,
            },
            WindowRenderability::renderable(640, 480),
            false,
            now,
            Some(tx),
        )
        .expect("request capture");
    let plan = store.begin_capturing(now).expect("enter Capturing");
    assert_eq!(plan.mode, CaptureMode::Inspect);
    assert!(!store.is_armed());

    assert!(store.abort_in_flight(RenderCaptureError::CaptureAbortedResize));
    let err = rx
        .try_recv()
        .expect("waiter must be notified immediately on abort")
        .expect_err("waiter must receive abort error");
    assert_eq!(err, RenderCaptureError::CaptureAbortedResize);

    // 状态机已回退至 Idle，新抓帧可重新 Armed 并进入 Capturing。
    let _outcome2 = store
        .request_capture(
            RenderCaptureRequest {
                mode: CaptureMode::Inspect,
                include_devtools: false,
                timeout_ms: 2_000,
            },
            WindowRenderability::renderable(640, 480),
            false,
            now,
            None,
        )
        .expect("subsequent request after abort must succeed");
    assert!(store.is_armed());
    assert!(store.begin_capturing(now).is_some());
}
