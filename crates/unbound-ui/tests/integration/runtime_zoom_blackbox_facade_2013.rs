//! 工单 `#2013`（父 Spec `#2009` / ADR-0137）`unbound-ui` Facade 集成测试：
//!
//! 1. 验证 Facade `TextSystem::begin_frame` 每帧推进 `atlas_clock` 并同步至 `text_ctx(scale)`，
//!    覆盖高缩放切档（`1.0x -> 2.0x -> 3.5x -> 4.0x`）；
//! 2. 验证 Facade `AppContext::effective_scale()` 统一对齐 `[0.5, 4.0]` 且逻辑视口保底 `>= 1.0dp`；
//! 3. 验证外部宿主通过 `unbound-ui` 根门面即可访问 `crash_guard`、`FrameFlightRecorder`、
//!    `export_breadcrumbs_for_host` 与 `DeviceLostReport` 等崩溃诊断原语。

use unbound_app::AppRuntime;
use unbound_ui::app::crash::{
    FlightFramePhase, FrameFlightRecorder, FrameFlightSnapshot, capture_flight_snapshot,
    export_breadcrumbs_for_host,
};
use unbound_ui::canvas::UiCanvas;
use unbound_ui::desktop::{AppConfig, AppContext, FacadeAppAdapter, UnboundApp};
use unbound_ui::gpu::{DevToolsWindowState, DeviceLostReport, GpuPhaseBreadcrumb};
use unbound_ui::math::{Vec2, clamp_safe};
use unbound_ui::platform::crash_guard;
use unbound_ui::text::TextSystem;

#[derive(Default)]
struct ZoomFacadeProbeApp {
    observed_scales: Vec<f32>,
    observed_viewports: Vec<(f32, f32)>,
}

impl UnboundApp for ZoomFacadeProbeApp {
    fn title(&self) -> &str {
        "Zoom Blackbox Facade Probe"
    }

    fn draw(&mut self, ctx: &AppContext, canvas: &mut UiCanvas<'_>) {
        self.observed_scales.push(ctx.effective_scale());
        let vp = ctx.viewport();
        self.observed_viewports.push((vp.size.x, vp.size.y));
        canvas.text(
            Vec2::new(4.0, 4.0),
            "High DPI Zoom",
            14.0,
            unbound_ui::theme::Token::TEXT_PRIMARY,
        );
    }
}

#[test]
fn facade_text_system_advances_atlas_clock_every_frame_across_high_zoom_switches() {
    let mut text = TextSystem::new();
    assert_eq!(text.atlas_clock(), 0);

    for (frame, scale) in [(1u64, 1.0_f32), (2, 2.0), (3, 3.5), (4, 4.0)] {
        text.begin_frame(frame);
        assert_eq!(text.atlas_clock(), frame);
        let ctx = text.text_ctx(scale);
        assert_eq!(ctx.atlas_clock, frame);
        assert!((ctx.raster_scale - scale).abs() < 1e-5);
    }
}

#[test]
fn facade_adapter_unifies_effective_scale_and_enforces_logical_viewport_floor() {
    let adapter = FacadeAppAdapter::new(AppConfig::default(), ZoomFacadeProbeApp::default());
    let mut rt = AppRuntime::new(adapter, Vec2::new(64.0, 64.0));
    rt.context_mut().set_os_scale(2.0);
    rt.context_mut().set_ui_scale_silent(3.5);
    assert!(
        (rt.context().effective_scale() - 4.0).abs() < 1e-5,
        "facade runtime effective_scale must cap at 4.0"
    );

    // 物理像素缩至 2x2px 且处于 4.0x 有效缩放时，逻辑视口必须保持 >= 1.0dp 且绘制不 panic。
    let _ = rt.sync_physical_viewport(Vec2::new(2.0, 2.0), 2.0);
    let logical = rt.context().viewport;
    assert!(logical.x >= 1.0 && logical.y >= 1.0);
    rt.request_full_rebuild();
    let _ = rt.frame(1.0 / 60.0);
}

#[test]
fn facade_reexports_crash_guard_flight_recorder_host_export_and_device_lost_report() {
    assert!(crash_guard::is_fatal_hardware_exception(
        crash_guard::EXCEPTION_STACK_OVERFLOW
    ));
    assert!((clamp_safe(64.0, 32.0, 12.0) - 12.0).abs() < 1e-5);

    let recorder = FrameFlightRecorder::new();
    recorder.record_frame_state(
        9,
        FlightFramePhase::Present,
        1.5,
        2.0,
        3.0,
        [160.0, 120.0],
        [480, 360],
        false,
        DevToolsWindowState::Closed,
    );
    let snap: FrameFlightSnapshot = recorder.snapshot();
    assert!(snap.is_consistent());
    assert_eq!(snap.frame_number, 9);
    assert_eq!(snap.phase(), FlightFramePhase::Present);

    let live_snap = capture_flight_snapshot();
    assert!(live_snap.is_valid());

    let gpu_report: DeviceLostReport = DeviceLostReport::capture();
    let _ = GpuPhaseBreadcrumb::from_u8(gpu_report.phase.as_u8());

    let export = export_breadcrumbs_for_host();
    assert!(export.flight.is_valid());
    assert!(
        export
            .to_markdown()
            .contains("## Framework Flight Recorder")
    );
}
