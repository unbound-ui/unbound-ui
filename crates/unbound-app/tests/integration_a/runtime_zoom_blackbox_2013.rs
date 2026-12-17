//! 工单 `#2013`（父 Spec `#2009` / ADR-0137）集成回归测试：
//!
//! 1. 统一运行时 `effective_scale` 上限 `[0.5, 4.0]` 与逻辑视口 `.max(1.0)` 保底；
//! 2. 极端窄视口（`64×64dp` / `160×120dp` / `320×180dp`）× 高缩放（`3.5x` UI / `4.0x` effective）
//!    × DevTools 停靠（Right / Bottom / Left）与独立窗口（Undocked）切换与动态 Resize 回归；
//! 3. 无锁 `#[repr(C)]` `FrameFlightRecorder` 零堆分配快照、字节编解码、并发 Seqlock 压测、
//!    FFI panic 闸门观测联动与 `export_breadcrumbs_for_host()` 契约。

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use unbound_abi::{Dim, Edges, RawNodeDesc};
use unbound_app::testing::HeadlessTestHarness;
use unbound_app::{
    AppContext, AppEvent, AppRuntime, Application, DirtyFlags, EventOutcome,
    FRAME_FLIGHT_SNAPSHOT_BYTES, FlightFramePhase, FrameFlightRecorder, FrameFlightSnapshot,
    GLOBAL_FLIGHT_RECORDER, ViewBuilder, build_gpu_runtime_metadata, capture_flight_snapshot,
    clear_breadcrumbs, export_breadcrumbs_for_host, install_ffi_panic_flight_observer,
    record_breadcrumb, set_runtime_metadata,
};
use unbound_devtools::{DevToolsDockSide, DevToolsPanel, DevToolsPolicy};
use unbound_gpu::{DevToolsWindowState, GpuPhaseBreadcrumb};
use unbound_math::{Rect, Vec2};
use unbound_text::{GlyphCache, TextEngine};
use unbound_widgets::{ButtonDesc, ButtonVariant};

const ROOT_KEY: u64 = 0x2013_0001;
const HEADER_BTN_KEY: u64 = 0x2013_0002;
const ACTION_BTN_KEY: u64 = 0x2013_0003;

#[derive(Default)]
struct NarrowZoomState;

#[derive(Default)]
struct NarrowZoomApp;

impl Application for NarrowZoomApp {
    type State = NarrowZoomState;

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
        NarrowZoomState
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
        let root = RawNodeDesc::container()
            .width(Dim::percent(1.0))
            .height(Dim::percent(1.0))
            .padding(Edges::all(4.0))
            .gap(4.0);
        view.container(ROOT_KEY, root, |v| {
            v.button(
                HEADER_BTN_KEY,
                ButtonDesc::new(Rect::new(0.0, 0.0, 80.0, 28.0), "Primary Action")
                    .variant(ButtonVariant::Primary),
            );
            v.button(
                ACTION_BTN_KEY,
                ButtonDesc::new(Rect::new(0.0, 0.0, 80.0, 28.0), "Secondary Action")
                    .variant(ButtonVariant::Secondary),
            );
        });
    }
}

#[test]
fn effective_scale_is_unified_to_four_and_logical_viewport_has_one_dp_floor() {
    let mut rt = AppRuntime::new(NarrowZoomApp, Vec2::new(640.0, 480.0));
    rt.context_mut().set_os_scale(2.0);
    rt.context_mut().set_ui_scale_silent(3.5);
    assert!(
        (rt.context().effective_scale() - 4.0).abs() < 1e-5,
        "expected effective_scale capped at 4.0, got {}",
        rt.context().effective_scale()
    );

    rt.context_mut().set_os_scale(0.25);
    rt.context_mut().set_ui_scale_silent(1.0);
    assert!(
        (rt.context().effective_scale() - 0.5).abs() < 1e-5,
        "expected effective_scale floored at 0.5, got {}",
        rt.context().effective_scale()
    );

    // 极小物理视口（2x2px）叠加 4.0x 有效缩放时逻辑视口必须保底 >= 1.0dp。
    rt.context_mut().set_ui_scale_silent(3.5);
    let _ = rt.sync_physical_viewport(Vec2::new(2.0, 2.0), 2.0);
    let logical = rt.context().viewport;
    assert!(logical.x >= 1.0 && logical.y >= 1.0);
    assert!(logical.x.is_finite() && logical.y.is_finite());
}

#[test]
fn extreme_narrow_viewports_high_zoom_and_devtools_dock_undock_resize_never_panic() {
    let mut harness = HeadlessTestHarness::new(NarrowZoomApp, 320, 180);
    harness
        .runtime_mut()
        .set_devtools_policy(DevToolsPolicy::Enabled);
    harness.runtime_mut().context_mut().set_os_scale(1.5);
    harness.runtime_mut().context_mut().set_ui_scale_silent(3.5);
    assert!(
        (harness.runtime().context().effective_scale() - 4.0).abs() < 1e-5,
        "1.5 * 3.5 should clamp to 4.0"
    );

    assert!(harness.runtime_mut().toggle_devtools());
    let mut text_engine = TextEngine::new();
    let mut glyph_cache = GlyphCache::new();

    let viewports = [
        Vec2::new(64.0, 64.0),
        Vec2::new(160.0, 120.0),
        Vec2::new(320.0, 180.0),
        Vec2::new(64.0, 64.0),
    ];
    let dock_sides = [
        DevToolsDockSide::Right,
        DevToolsDockSide::Bottom,
        DevToolsDockSide::Left,
        DevToolsDockSide::Undocked,
    ];
    let panels = [DevToolsPanel::Elements, DevToolsPanel::Performance];

    for (step, &vp) in viewports.iter().enumerate() {
        let rt = harness.runtime_mut();
        let _ = rt.sync_physical_viewport(Vec2::new(vp.x * 4.0, vp.y * 4.0), 1.5);
        let _ = rt.dispatch(AppEvent::Resize { size: vp });

        for &side in &dock_sides {
            for &panel in &panels {
                let rt = harness.runtime_mut();
                {
                    let dt = rt.devtools_state_mut();
                    dt.dock = side;
                    dt.active_panel = panel;
                }
                rt.request_full_rebuild();
                let _report = rt.frame(1.0 / 60.0);

                if side == DevToolsDockSide::Undocked {
                    glyph_cache.begin_frame((step as u64) + 1);
                    let undocked = rt.render_undocked_devtools_frame(
                        vp,
                        rt.context().effective_scale(),
                        &mut text_engine,
                        &mut glyph_cache,
                    );
                    assert!(
                        undocked.primitives.iter().all(|p| {
                            p.size[0].is_finite()
                                && p.size[1].is_finite()
                                && p.local_pos[0].is_finite()
                                && p.local_pos[1].is_finite()
                        }),
                        "undocked devtools emitted non-finite primitive geometry at {vp:?}"
                    );
                }
            }
        }
    }

    // 确认黑匣子已随主循环实时采样最近帧状态与缩放倍率。
    let snap = capture_flight_snapshot();
    assert!(snap.is_consistent());
    assert!(snap.frame_number > 0);
    assert!((snap.effective_scale - 4.0).abs() < 1e-5);
    assert!(snap.is_devtools_open());

    // 关闭 DevTools 后再跑一帧验证停靠态回落至 Closed。
    assert!(!harness.runtime_mut().toggle_devtools());
    harness.runtime_mut().request_full_rebuild();
    let _ = harness.runtime_mut().frame(1.0 / 60.0);
    let closed_snap = capture_flight_snapshot();
    assert!(!closed_snap.is_devtools_open());
    assert_eq!(closed_snap.devtools_state(), DevToolsWindowState::Closed);
}

#[test]
fn flight_recorder_snapshot_layout_bytes_and_fields_are_exact() {
    assert_eq!(
        core::mem::size_of::<FrameFlightSnapshot>(),
        FRAME_FLIGHT_SNAPSHOT_BYTES
    );

    let recorder = FrameFlightRecorder::new();
    recorder.set_gpu_metadata("Vulkan", "Test Virtual Adapter");
    recorder.record_frame_state(
        42,
        FlightFramePhase::Layout,
        1.5,
        2.0,
        3.0,
        [320.0, 180.0],
        [960, 540],
        true,
        DevToolsWindowState::Docked,
    );
    recorder.sync_gpu_report(unbound_gpu::DeviceLostReport {
        phase: GpuPhaseBreadcrumb::SwapchainRecreateBegin,
        previous_phase: GpuPhaseBreadcrumb::CommandBufferSubmitEnd,
        devtools_window_state: DevToolsWindowState::Docked,
        transition_seq: 17,
        extent_width: 960,
        extent_height: 540,
        effective_scale: 3.0,
    });
    recorder.record_ffi_panic("wnd_proc", 2);

    let snap = recorder.snapshot();
    assert!(snap.is_consistent());
    assert_eq!(snap.frame_number, 42);
    assert_eq!(snap.phase(), FlightFramePhase::Layout);
    assert!((snap.os_scale - 1.5).abs() < 1e-5);
    assert!((snap.ui_scale - 2.0).abs() < 1e-5);
    assert!((snap.effective_scale - 3.0).abs() < 1e-5);
    assert_eq!(snap.physical_width, 960);
    assert_eq!(snap.physical_height, 540);
    assert!(snap.is_devtools_open());
    assert_eq!(snap.devtools_state(), DevToolsWindowState::Docked);
    assert_eq!(snap.gpu_phase(), GpuPhaseBreadcrumb::SwapchainRecreateBegin);
    assert_eq!(
        snap.gpu_previous_phase(),
        GpuPhaseBreadcrumb::CommandBufferSubmitEnd
    );
    assert_eq!(snap.gpu_transition_seq, 17);
    assert_eq!(snap.gpu_backend_str(), "Vulkan");
    assert_eq!(snap.gpu_adapter_str(), "Test Virtual Adapter");
    assert_eq!(snap.ffi_panic_count, 2);
    assert_eq!(snap.last_ffi_callback_str(), "wnd_proc");

    // 固定字节布局编解码往返一致，破坏魔数后安全拒绝。
    let mut encoded = snap.to_le_bytes();
    let decoded = FrameFlightSnapshot::from_le_bytes(&encoded).expect("valid snapshot bytes");
    assert_eq!(decoded, snap);

    encoded[0] ^= 0xFF;
    assert!(FrameFlightSnapshot::from_le_bytes(&encoded).is_none());
    assert!(FrameFlightSnapshot::from_le_bytes(&encoded[..16]).is_none());
}

#[test]
fn flight_recorder_seqlock_concurrent_stress_has_no_torn_reads() {
    let recorder = Arc::new(FrameFlightRecorder::new());
    let stop = Arc::new(AtomicBool::new(false));

    let writer_rec = Arc::clone(&recorder);
    let writer_stop = Arc::clone(&stop);
    let writer = std::thread::spawn(move || {
        for i in 1..=2_000u64 {
            let phase = FlightFramePhase::from_u8((i % 8) as u8);
            let dim = (i as f32).max(1.0);
            writer_rec.record_frame_state(
                i,
                phase,
                1.0,
                2.0,
                2.0,
                [dim, dim],
                [i as u32, i as u32],
                (i & 1) == 1,
                if (i & 1) == 1 {
                    DevToolsWindowState::Docked
                } else {
                    DevToolsWindowState::Closed
                },
            );
        }
        writer_stop.store(true, Ordering::Release);
    });

    let mut consistent_reads = 0u32;
    while !stop.load(Ordering::Acquire) || consistent_reads < 16 {
        let snap = recorder.snapshot();
        assert!(snap.is_valid());
        if snap.is_consistent() && snap.frame_number > 0 {
            assert_eq!(snap.physical_width as u64, snap.frame_number);
            assert_eq!(snap.physical_height as u64, snap.frame_number);
            assert_eq!(snap.is_devtools_open(), (snap.frame_number & 1) == 1);
            consistent_reads = consistent_reads.saturating_add(1);
        }
    }

    writer.join().expect("writer thread finished");
    let final_snap = recorder.snapshot();
    assert!(final_snap.is_consistent());
    assert_eq!(final_snap.frame_number, 2_000);
}

#[test]
fn ffi_panic_observer_and_host_breadcrumb_export_integrate_end_to_end() {
    install_ffi_panic_flight_observer();
    clear_breadcrumbs();
    set_runtime_metadata(build_gpu_runtime_metadata(
        "Vulkan",
        "Integration Test GPU",
        false,
    ));
    GLOBAL_FLIGHT_RECORDER.record_frame_state(
        77,
        FlightFramePhase::Paint,
        2.0,
        2.0,
        4.0,
        [160.0, 120.0],
        [640, 480],
        true,
        DevToolsWindowState::Undocked,
    );
    GpuPhaseBreadcrumb::record(GpuPhaseBreadcrumb::AtlasUploadBegin);
    record_breadcrumb(77, "paint", "narrow_viewport=160x120");

    let fallback = unbound_platform::crash_guard::guard_ffi_callback(
        "test_wnd_proc_2013",
        || "msg=WM_SIZE".to_string(),
        || -> i32 { panic!("simulated modal resize panic") },
        || -1i32,
    );
    assert_eq!(fallback, -1);
    let pending = unbound_platform::crash_guard::take_pending_ffi_panic()
        .expect("ffi panic should be captured in pending slot");
    assert_eq!(pending.report.callback_name, "test_wnd_proc_2013");

    let export = export_breadcrumbs_for_host();
    assert!(export.flight.is_consistent());
    assert_eq!(export.flight.gpu_backend_str(), "Vulkan");
    assert_eq!(export.flight.gpu_adapter_str(), "Integration Test GPU");
    assert_eq!(export.flight.last_ffi_callback_str(), "test_wnd_proc_2013");
    assert!(export.ffi_panic_count >= 1);
    assert!(
        export
            .breadcrumbs
            .iter()
            .any(|b| b.phase == "ffi_panic" && b.detail.contains("test_wnd_proc_2013"))
    );

    let md = export.to_markdown();
    assert!(md.contains("## Framework Flight Recorder"));
    assert!(md.contains("Integration Test GPU"));
    assert!(md.contains("test_wnd_proc_2013"));
}
