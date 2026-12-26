use unbound_abi::{Dim, Edges, RawNodeDesc};
use unbound_app::testing::{HeadlessTestHarness, InteractionDriver};
use unbound_app::{
    AppContext, AppEvent, AppKey, AppRuntime, Application, DirtyFlags, EventOutcome, Modifiers,
    TelemetryConsumer, TelemetryConsumers, TelemetryMode, ViewBuilder, VramLedgerSnapshot,
    sample_process_ram,
};
use unbound_devtools::{DevToolsPanel, devtools_panel_tab_key};
use unbound_gpu::{FrameStats, TlsfBlockSegment, TlsfBlockState, TlsfTopologySnapshot};
use unbound_math::Vec2;
use unbound_widgets::{ButtonDesc, ButtonVariant, MetricAvailability};

#[cfg(feature = "control-plane")]
use std::io::{Read, Write};
#[cfg(feature = "control-plane")]
use std::net::TcpStream;
#[cfg(feature = "control-plane")]
use std::sync::Arc;
#[cfg(feature = "control-plane")]
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
#[cfg(feature = "control-plane")]
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

#[cfg(feature = "control-plane")]
use unbound_app::FrameTelemetryInput;
#[cfg(feature = "control-plane")]
use unbound_app::control_plane::{
    ControlPlaneConfig, ControlPlaneGateway, ControlPlanePolicy, DevToolsNavigateRequest,
    DevToolsNavigateResponse, DevToolsPanelTarget, PerfDiffAction, PerfDiffRequest,
    PerfDiffResponse, PerfMemoryResponse, PerfRecordStartRequest, PerfRecordStartResponse,
    PerfRecordStopResponse, PerfSnapshotResponse, PerformanceSubViewTarget, WindowSummary,
};
#[cfg(feature = "control-plane")]
use unbound_devtools::PerformanceSubView;

const ROOT_KEY: u64 = 9000;
const PRIMARY_BTN_KEY: u64 = 9001;
const SECONDARY_BTN_KEY: u64 = 9002;

#[derive(Default)]
struct PerfSuiteState;

#[derive(Default)]
struct PerfSuiteApp;

impl Application for PerfSuiteApp {
    type State = PerfSuiteState;

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
        PerfSuiteState
    }

    fn reduce(
        &mut self,
        _state: &mut Self::State,
        _event: AppEvent,
        _ctx: &mut AppContext,
    ) -> EventOutcome {
        EventOutcome::new(DirtyFlags::NONE)
    }

    fn view(&mut self, _state: &Self::State, view: &mut ViewBuilder<'_>) {
        view.container(
            ROOT_KEY,
            RawNodeDesc::container()
                .column()
                .width(Dim::px(420.0))
                .height(Dim::px(600.0))
                .padding(Edges::all(24.0))
                .gap(16.0),
            |root| {
                root.button(
                    PRIMARY_BTN_KEY,
                    ButtonDesc::label("PrimaryAction").variant(ButtonVariant::Primary),
                );
                root.button(
                    SECONDARY_BTN_KEY,
                    ButtonDesc::label("SecondaryAction").variant(ButtonVariant::Secondary),
                );
            },
        );
    }
}

fn devtools_hit_center<A: Application>(rt: &AppRuntime<A>, key: u64) -> Vec2 {
    let region = rt
        .router()
        .regions()
        .iter()
        .rev()
        .find(|r| r.node == key)
        .unwrap_or_else(|| panic!("expected devtools hit region for key {key:#x}"));
    if let Some(clip) = region.clip {
        let min_x = region.bounds.origin.x.max(clip.rect.origin.x);
        let min_y = region.bounds.origin.y.max(clip.rect.origin.y);
        let max_x = region.bounds.max().x.min(clip.rect.max().x);
        let max_y = region.bounds.max().y.min(clip.rect.max().y);
        assert!(
            max_x > min_x && max_y > min_y,
            "devtools hit region {key:#x} is completely clipped out"
        );
        Vec2::new((min_x + max_x) * 0.5, (min_y + max_y) * 0.5)
    } else {
        region.bounds.center()
    }
}

#[test]
fn telemetry_three_tier_modes_and_consumer_decoupling() {
    let mut harness = HeadlessTestHarness::new(PerfSuiteApp, 1280, 800);
    harness.step_frames(1, 1.0 / 60.0);

    assert_eq!(harness.runtime().performance().mode(), TelemetryMode::Off);
    assert!(!harness.runtime().performance().is_active());
    assert!(!harness.runtime().is_performance_monitor_active());
    assert_eq!(
        harness.runtime().performance().consumers(),
        TelemetryConsumers::NONE
    );

    harness.runtime_mut().devtools_state_mut().panel_size = 560.0;
    harness.key_tap(AppKey::F(12), Modifiers::default());
    harness.step_frames(1, 1.0 / 60.0);
    assert!(harness.runtime().inspector().enabled());
    assert_eq!(
        harness.runtime().devtools_state().active_panel,
        DevToolsPanel::Elements
    );
    assert_eq!(harness.runtime().performance().mode(), TelemetryMode::Off);
    assert!(!harness.runtime().performance().is_active());
    assert!(
        !harness
            .runtime()
            .performance()
            .consumers()
            .contains_consumer(TelemetryConsumer::DevToolsPerf)
    );

    let perf_tab_pos = devtools_hit_center(
        harness.runtime(),
        devtools_panel_tab_key(DevToolsPanel::Performance),
    );
    harness.click(perf_tab_pos);
    harness.step_frames(1, 1.0 / 60.0);
    assert_eq!(
        harness.runtime().devtools_state().active_panel,
        DevToolsPanel::Performance
    );
    assert!(
        harness
            .runtime()
            .performance()
            .consumers()
            .contains_consumer(TelemetryConsumer::DevToolsPerf)
    );
    assert_eq!(harness.runtime().performance().mode(), TelemetryMode::Live);
    assert!(harness.runtime().performance().is_active());
    assert!(!harness.runtime().performance().is_overlay_visible());

    let elements_tab_pos = devtools_hit_center(
        harness.runtime(),
        devtools_panel_tab_key(DevToolsPanel::Elements),
    );
    harness.click(elements_tab_pos);
    harness.step_frames(1, 1.0 / 60.0);
    assert_eq!(
        harness.runtime().devtools_state().active_panel,
        DevToolsPanel::Elements
    );
    assert!(
        !harness
            .runtime()
            .performance()
            .consumers()
            .contains_consumer(TelemetryConsumer::DevToolsPerf)
    );
    assert_eq!(harness.runtime().performance().mode(), TelemetryMode::Off);
    assert!(!harness.runtime().performance().is_active());

    let perf_tab_pos = devtools_hit_center(
        harness.runtime(),
        devtools_panel_tab_key(DevToolsPanel::Performance),
    );
    harness.click(perf_tab_pos);
    harness.step_frames(1, 1.0 / 60.0);
    assert_eq!(harness.runtime().performance().mode(), TelemetryMode::Live);

    harness.key_tap(AppKey::F(12), Modifiers::default());
    harness.step_frames(1, 1.0 / 60.0);
    assert!(!harness.runtime().inspector().enabled());
    assert_eq!(harness.runtime().performance().mode(), TelemetryMode::Off);
    assert!(!harness.runtime().performance().is_active());

    harness.key_tap(
        AppKey::Character('o'),
        Modifiers {
            ctrl: true,
            shift: true,
            ..Modifiers::default()
        },
    );
    harness.step_frames(1, 1.0 / 60.0);
    assert_eq!(harness.runtime().performance().mode(), TelemetryMode::Live);
    assert!(
        harness
            .runtime()
            .performance()
            .consumers()
            .contains_consumer(TelemetryConsumer::F9Hud)
    );

    harness.key_tap(AppKey::F(12), Modifiers::default());
    harness.step_frames(1, 1.0 / 60.0);
    assert!(
        harness
            .runtime()
            .performance()
            .consumers()
            .contains_consumer(TelemetryConsumer::F9Hud)
    );
    assert!(
        harness
            .runtime()
            .performance()
            .consumers()
            .contains_consumer(TelemetryConsumer::DevToolsPerf)
    );

    harness.key_tap(AppKey::F(12), Modifiers::default());
    harness.step_frames(1, 1.0 / 60.0);
    assert_eq!(harness.runtime().performance().mode(), TelemetryMode::Live);
    assert!(
        !harness
            .runtime()
            .performance()
            .consumers()
            .contains_consumer(TelemetryConsumer::DevToolsPerf)
    );

    harness.key_tap(
        AppKey::Character('o'),
        Modifiers {
            ctrl: true,
            shift: true,
            ..Modifiers::default()
        },
    );
    harness.step_frames(1, 1.0 / 60.0);
    assert_eq!(harness.runtime().performance().mode(), TelemetryMode::Off);
    assert!(!harness.runtime().performance().is_active());
}

#[test]
fn observer_effect_isolation_excludes_devtools_and_f9_overlay() {
    let mut harness = HeadlessTestHarness::new(PerfSuiteApp, 1280, 800);
    harness.step_frames(1, 1.0 / 60.0);

    let baseline_total = harness
        .last_report()
        .expect("baseline frame report must exist")
        .primitives;
    let baseline_host = harness.runtime().host_primitive_count();
    assert!(baseline_host > 0, "host scene must emit primitives");
    assert_eq!(
        baseline_total, baseline_host,
        "without overlays total primitives must match host_primitive_count"
    );

    assert_eq!(
        harness.runtime().host_primitives().len(),
        baseline_host,
        "baseline host_primitives slice must match host_primitive_count"
    );

    harness.runtime_mut().devtools_state_mut().panel_size = 560.0;
    harness.key_tap(AppKey::F(12), Modifiers::default());
    harness.step_frames(1, 1.0 / 60.0);
    let perf_tab_pos = devtools_hit_center(
        harness.runtime(),
        devtools_panel_tab_key(DevToolsPanel::Performance),
    );
    harness.click(perf_tab_pos);
    harness.step_frames(1, 1.0 / 60.0);

    harness.key_tap(
        AppKey::Character('o'),
        Modifiers {
            ctrl: true,
            shift: true,
            ..Modifiers::default()
        },
    );
    harness.step_frames(1, 1.0 / 60.0);

    assert!(harness.runtime().inspector().enabled());
    assert!(harness.runtime().performance().is_overlay_visible());

    let with_overlays_total = harness
        .last_report()
        .expect("overlay frame report must exist")
        .primitives;
    let with_overlays_host = harness.runtime().host_primitive_count();
    assert!(
        with_overlays_total > with_overlays_host,
        "DevTools and F9 overlays must emit additional primitives beyond host baseline"
    );
    assert_eq!(
        with_overlays_host, baseline_host,
        "DevTools and F9 overlays must not pollute host_primitive_count"
    );

    assert_eq!(
        harness.runtime().host_primitives().len(),
        baseline_host,
        "host_primitives slice must stay isolated from DevTools and F9 overlays"
    );
}

#[test]
fn tlsf_bucket_projection_and_cross_platform_ram_vram_degradation() {
    let empty_topology = TlsfTopologySnapshot::default();
    let empty_buckets = empty_topology.project_buckets(16);
    assert_eq!(empty_buckets.len(), 16);
    for cell in &empty_buckets {
        assert_eq!(cell.dominant_state, TlsfBlockState::Free);
        assert!((cell.free_ratio - 1.0).abs() < 1e-5);
        assert!(cell.allocated_ratio.abs() < 1e-5);
        assert!(cell.quarantined_ratio.abs() < 1e-5);
    }

    let topology = TlsfTopologySnapshot {
        generation: 3,
        capacity_bytes: 4096,
        used_bytes: 1024,
        quarantined_bytes: 1024,
        free_bytes: 2048,
        largest_free_bytes: 2048,
        block_count: 3,
        free_block_count: 1,
        fragmentation_ratio: 0.0,
        segments: vec![
            TlsfBlockSegment {
                offset: 0,
                size: 1024,
                state: TlsfBlockState::Allocated,
            },
            TlsfBlockSegment {
                offset: 1024,
                size: 1024,
                state: TlsfBlockState::Quarantined,
            },
            TlsfBlockSegment {
                offset: 2048,
                size: 2048,
                state: TlsfBlockState::Free,
            },
        ],
    };

    let aligned_cells = topology.project_buckets(4);
    assert_eq!(aligned_cells.len(), 4);
    assert_eq!(aligned_cells[0].dominant_state, TlsfBlockState::Allocated);
    assert!((aligned_cells[0].allocated_ratio - 1.0).abs() < 1e-5);
    assert_eq!(aligned_cells[1].dominant_state, TlsfBlockState::Quarantined);
    assert!((aligned_cells[1].quarantined_ratio - 1.0).abs() < 1e-5);
    assert_eq!(aligned_cells[2].dominant_state, TlsfBlockState::Free);
    assert!((aligned_cells[2].free_ratio - 1.0).abs() < 1e-5);
    assert_eq!(aligned_cells[3].dominant_state, TlsfBlockState::Free);
    assert!((aligned_cells[3].free_ratio - 1.0).abs() < 1e-5);

    let non_divisible_cells = topology.project_buckets(7);
    assert_eq!(non_divisible_cells.len(), 7);
    for cell in &non_divisible_cells {
        let sum = cell.allocated_ratio + cell.quarantined_ratio + cell.free_ratio;
        assert!(
            (sum - 1.0).abs() < 1e-4,
            "projected bucket ratios must sum to 1.0, got {sum}"
        );
    }

    let explicit_unavailable = VramLedgerSnapshot::unavailable("headless_no_gpu");
    assert!(!explicit_unavailable.availability.is_available());
    assert_eq!(
        explicit_unavailable.availability,
        MetricAvailability::Unavailable {
            reason: "headless_no_gpu".to_owned()
        }
    );
    assert_eq!(explicit_unavailable.tracked_total_bytes(), 0);

    let mut harness = HeadlessTestHarness::new(PerfSuiteApp, 1280, 800);
    harness.step_frames(1, 1.0 / 60.0);
    let runtime_vram = harness.runtime().performance().latest_vram_ledger();
    assert!(
        !runtime_vram.availability.is_available(),
        "headless runtime must not fabricate Available VRAM ledger"
    );

    let ram = sample_process_ram();
    match &ram.process_availability {
        MetricAvailability::Available => {
            assert!(
                ram.working_set_bytes.is_some_and(|bytes| bytes > 0),
                "Available process RAM must report positive working_set_bytes"
            );
            assert!(
                ram.peak_working_set_bytes.is_some_and(|bytes| bytes > 0),
                "Available process RAM must report positive peak_working_set_bytes"
            );
        }
        MetricAvailability::Unavailable { reason } => {
            assert!(!reason.is_empty(), "Unavailable reason must not be empty");
            assert!(ram.working_set_bytes.is_none());
        }
    }
    assert!(!ram.allocator.availability.is_available());
}

#[test]
fn render_capture_store_works_in_telemetry_off_l2_and_migrates_private_vram_export_dir() {
    use std::time::Instant;
    use unbound_app::{
        CaptureStatePhase, RenderCaptureRequest, WindowRenderability, default_private_capture_dir,
    };
    use unbound_gpu::capture::{CaptureMode, GpuMetricAvailability};

    let mut harness = HeadlessTestHarness::new(PerfSuiteApp, 1280, 800);
    harness.step_frames(1, 1.0 / 60.0);

    assert_eq!(harness.runtime().performance().mode(), TelemetryMode::Off);
    let now = Instant::now();
    let arm = harness
        .runtime_mut()
        .render_captures_mut()
        .request_capture(
            RenderCaptureRequest {
                mode: CaptureMode::Inspect,
                include_devtools: false,
                timeout_ms: 8_000,
            },
            WindowRenderability::renderable(1280, 800),
            false,
            now,
            None,
        )
        .expect("capture request in TelemetryMode::Off must succeed");
    assert!(arm.needs_redraw);
    assert_eq!(harness.runtime().performance().mode(), TelemetryMode::Off);
    assert!(
        harness
            .runtime_mut()
            .render_captures_mut()
            .take_pending_redraw_request(),
        "must emit exactly one redraw request"
    );
    assert!(
        !harness
            .runtime_mut()
            .render_captures_mut()
            .take_pending_redraw_request(),
        "must not emit duplicate redraw requests"
    );

    let host_prims = harness.runtime().host_primitive_count();
    let capture_id = harness
        .runtime_mut()
        .render_captures_mut()
        .complete_unavailable_capture(1, (1280, 800), host_prims, [0.0, 0.0], now)
        .expect("L2 unavailable capture must complete");
    assert_eq!(
        harness.runtime().render_captures().phase(),
        CaptureStatePhase::Idle
    );
    assert!(
        harness
            .runtime()
            .render_captures()
            .next_poll_deadline()
            .is_none()
    );
    let entry = harness
        .runtime()
        .render_captures()
        .peek(capture_id)
        .expect("capture entry must exist");
    assert_eq!(
        entry.result.capture.gpu_timing_availability,
        GpuMetricAvailability::Unavailable
    );
    assert_eq!(entry.host_primitive_count, host_prims);
    assert_eq!(harness.runtime().performance().mode(), TelemetryMode::Off);

    let vram_dir = harness.runtime().vram_export_dir_or_default();
    assert!(
        vram_dir.starts_with(default_private_capture_dir()),
        "default vram_export_dir must live inside private render-captures/<pid> dir: {vram_dir:?}"
    );
}

#[cfg(feature = "control-plane")]
fn temp_runtime_dir(name: &str) -> std::path::PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    std::env::temp_dir().join(format!(
        "unbound-perf-suite-{name}-{}-{nanos}",
        std::process::id()
    ))
}

#[cfg(feature = "control-plane")]
fn raw_http_request(
    addr: &str,
    method: &str,
    path: &str,
    host: &str,
    auth_header: &str,
    body: Option<&str>,
) -> (u16, String) {
    let mut stream = TcpStream::connect(addr).expect("connect loopback gateway");
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .expect("set read timeout");
    let body_bytes = body.unwrap_or("").as_bytes();
    let mut req = format!(
        "{method} {path} HTTP/1.1\r\nHost: {host}\r\nAuthorization: {auth_header}\r\nConnection: close\r\n"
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
        .and_then(|line| line.split_whitespace().nth(1))
        .and_then(|code| code.parse::<u16>().ok())
        .expect("http status code");
    (status, resp_body.to_owned())
}

#[cfg(feature = "control-plane")]
#[test]
fn control_plane_perf_observability_and_devtools_navigate_roundtrip() {
    let dir = temp_runtime_dir("e2e");
    let cfg = ControlPlaneConfig::default()
        .with_app_name("perf-suite-e2e")
        .with_policy(ControlPlanePolicy::Enabled)
        .with_http_loopback(true)
        .with_runtime_dir(dir.clone());
    let gw = ControlPlaneGateway::start(cfg).expect("start gateway");
    let addr = gw.tcp_addr().expect("tcp addr").to_string();
    let auth = format!("Bearer {}", gw.token().expect("gateway token"));

    let handle = gw.register_window(WindowSummary {
        id: 1,
        title: "Perf Suite Main".to_owned(),
        is_main: true,
        is_focused: true,
        width: 1280,
        height: 800,
    });

    let stop = Arc::new(AtomicBool::new(false));
    let stop_ui = Arc::clone(&stop);
    let recorded_frames = Arc::new(AtomicU32::new(0));
    let recorded_frames_ui = Arc::clone(&recorded_frames);

    let ui_thread = std::thread::spawn(move || {
        let mut rt = AppRuntime::new(PerfSuiteApp, Vec2::new(1280.0, 800.0));
        let _ = rt.tick(1.0 / 60.0);
        let _ = rt.frame(0.0);

        let mut now_ms = 16.0_f64;
        while !stop_ui.load(Ordering::Relaxed) {
            handle.drain(&mut rt, 1, None, None, None);
            let _ = rt.tick(1.0 / 60.0);
            let _ = rt.frame(0.0);
            if rt.performance().is_active() {
                let host_prims = u32::try_from(rt.host_primitive_count()).unwrap_or(u32::MAX);
                rt.record_frame_telemetry(FrameTelemetryInput {
                    now_ms,
                    work_ms: 4.5,
                    gpu_stats: FrameStats {
                        submitted: host_prims,
                        visible: host_prims,
                        draw_calls: 1,
                        recorded_draw_calls: 1,
                        ..FrameStats::default()
                    },
                    visible_primitives: host_prims,
                    retired_draw_calls: 1,
                    glyph_count: rt.host_glyph_count(),
                    ..FrameTelemetryInput::default()
                });
                if rt.performance().is_recording() {
                    recorded_frames_ui.fetch_add(1, Ordering::Relaxed);
                }
            }
            now_ms += 16.0;
            std::thread::sleep(Duration::from_millis(5));
        }

        (
            rt.inspector().is_open(),
            rt.devtools_state().active_panel,
            rt.devtools_state().active_perf_view,
            rt.devtools_state().selected_capture_primitive,
        )
    });

    let (status, body) = raw_http_request(&addr, "GET", "/perf/snapshot", &addr, &auth, None);
    assert_eq!(status, 200, "GET /perf/snapshot failed: {body}");
    let initial_snap: PerfSnapshotResponse =
        serde_json::from_str(&body).expect("deserialize PerfSnapshotResponse");
    assert_eq!(initial_snap.telemetry_mode, TelemetryMode::Off);
    assert!(!initial_snap.is_recording);
    assert!(!initial_snap.vram_availability.is_available());

    let (status, body) =
        raw_http_request(&addr, "GET", "/perf/memory?buckets=32", &addr, &auth, None);
    assert_eq!(status, 200, "GET /perf/memory failed: {body}");
    let mem: PerfMemoryResponse =
        serde_json::from_str(&body).expect("deserialize PerfMemoryResponse");
    assert!(!mem.vram.availability.is_available());
    match &mem.ram.process_availability {
        MetricAvailability::Available => {
            assert!(mem.ram.working_set_bytes.is_some_and(|b| b > 0));
        }
        MetricAvailability::Unavailable { reason } => {
            assert!(!reason.is_empty());
        }
    }

    let start_req = serde_json::to_string(&PerfRecordStartRequest {
        label: Some("suite-bench".to_owned()),
    })
    .expect("serialize PerfRecordStartRequest");
    let (status, body) = raw_http_request(
        &addr,
        "POST",
        "/perf/record/start",
        &addr,
        &auth,
        Some(&start_req),
    );
    assert_eq!(status, 200, "POST /perf/record/start failed: {body}");
    let start_resp: PerfRecordStartResponse =
        serde_json::from_str(&body).expect("deserialize PerfRecordStartResponse");
    assert!(start_resp.recording);
    assert_eq!(start_resp.label.as_deref(), Some("suite-bench"));

    let deadline = Instant::now() + Duration::from_secs(2);
    while recorded_frames.load(Ordering::Relaxed) < 3 && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(
        recorded_frames.load(Ordering::Relaxed) >= 3,
        "UI thread must record frames while Recording mode is active"
    );

    let (status, body) = raw_http_request(&addr, "GET", "/perf/snapshot", &addr, &auth, None);
    assert_eq!(status, 200);
    let recording_snap: PerfSnapshotResponse =
        serde_json::from_str(&body).expect("deserialize recording PerfSnapshotResponse");
    assert_eq!(recording_snap.telemetry_mode, TelemetryMode::Recording);
    assert!(recording_snap.is_recording);

    let (status, body) =
        raw_http_request(&addr, "POST", "/perf/record/stop", &addr, &auth, Some("{}"));
    assert_eq!(status, 200, "POST /perf/record/stop failed: {body}");
    let stop_resp: PerfRecordStopResponse =
        serde_json::from_str(&body).expect("deserialize PerfRecordStopResponse");
    let summary = stop_resp
        .summary
        .expect("recording stop must return PerformanceRecordingSummary");
    assert_eq!(summary.label.as_deref(), Some("suite-bench"));
    assert!(summary.frame_count >= 3);

    let (status, body) = raw_http_request(&addr, "GET", "/perf/snapshot", &addr, &auth, None);
    assert_eq!(status, 200);
    let stopped_snap: PerfSnapshotResponse =
        serde_json::from_str(&body).expect("deserialize post-stop PerfSnapshotResponse");
    assert_eq!(stopped_snap.telemetry_mode, TelemetryMode::Off);
    assert!(!stopped_snap.is_recording);

    let (status, _body) = raw_http_request(
        &addr,
        "POST",
        "/perf/capture-frame",
        &addr,
        &auth,
        Some("{}"),
    );
    assert_eq!(
        status, 404,
        "legacy POST /perf/capture-frame must return 404"
    );

    let save_req = serde_json::to_string(&PerfDiffRequest {
        action: Some(PerfDiffAction::SaveBaseline {
            name: "baseline-v1".to_owned(),
        }),
        ..PerfDiffRequest::default()
    })
    .expect("serialize save PerfDiffRequest");
    let (status, body) =
        raw_http_request(&addr, "POST", "/perf/diff", &addr, &auth, Some(&save_req));
    assert_eq!(status, 200, "POST /perf/diff save failed: {body}");
    let save_resp: PerfDiffResponse =
        serde_json::from_str(&body).expect("deserialize save PerfDiffResponse");
    assert_eq!(save_resp.saved_baseline.as_deref(), Some("baseline-v1"));
    assert!(save_resp.report.is_none());

    let compare_req = serde_json::to_string(&PerfDiffRequest {
        action: Some(PerfDiffAction::CompareBaseline {
            name: "baseline-v1".to_owned(),
        }),
        ..PerfDiffRequest::default()
    })
    .expect("serialize compare PerfDiffRequest");
    let (status, body) = raw_http_request(
        &addr,
        "POST",
        "/perf/diff",
        &addr,
        &auth,
        Some(&compare_req),
    );
    assert_eq!(status, 200, "POST /perf/diff compare failed: {body}");
    let compare_resp: PerfDiffResponse =
        serde_json::from_str(&body).expect("deserialize compare PerfDiffResponse");
    let report = compare_resp
        .report
        .expect("PerfDiff compare must return PerformanceDiffReport");
    assert_eq!(report.baseline_name, "baseline-v1");

    let nav_req = serde_json::to_string(&DevToolsNavigateRequest {
        open: Some(true),
        panel: Some(DevToolsPanelTarget::Performance),
        perf_view: Some(PerformanceSubViewTarget::MemoryVram),
        highlight_node_key: None,
        highlight_primitive: Some(0),
        ..DevToolsNavigateRequest::default()
    })
    .expect("serialize DevToolsNavigateRequest");
    let (status, body) = raw_http_request(
        &addr,
        "POST",
        "/devtools/navigate",
        &addr,
        &auth,
        Some(&nav_req),
    );
    assert_eq!(status, 200, "POST /devtools/navigate failed: {body}");
    let nav_resp: DevToolsNavigateResponse =
        serde_json::from_str(&body).expect("deserialize DevToolsNavigateResponse");
    assert!(nav_resp.open);
    assert_eq!(nav_resp.panel, DevToolsPanelTarget::Performance);
    assert_eq!(nav_resp.perf_view, PerformanceSubViewTarget::MemoryVram);

    stop.store(true, Ordering::Relaxed);
    let (final_open, final_panel, final_perf_view, final_prim) =
        ui_thread.join().expect("join UI thread");
    assert!(final_open);
    assert_eq!(final_panel, DevToolsPanel::Performance);
    assert_eq!(final_perf_view, PerformanceSubView::MemoryVram);
    assert_eq!(final_prim, Some(0));

    drop(gw);
    let _ = std::fs::remove_dir_all(dir);
}
