//! Showcase `CustomViewport` 组件页 L3 离屏 GPU 像素回归测试。
//!
//! 通过 [`OffscreenTestHarness`] 驱动真实 Vulkan / Lavapipe 离屏渲染管线，验证：
//! 1. 展厅 `CustomViewport` 组件页动态注册纯 Vulkan `CustomViewportPass` 后，合成非纯色渐变与几何像素并上报真实显存；
//! 2. 切换色板旋钮（`Aurora` -> `Sunset`）、推进动画相位与点击覆盖层 HUD 按钮后，视口区域像素产生显著差分且覆盖层可靠拦截点击；
//! 3. 切换 `MSAA`（4x -> 1x）与 `render_scale`（1.0 -> 0.5）后无泄漏重挂并保持有效输出，默认静止态严格遵守 0-FPS 休眠契约。

use rustc_hash::FxHashSet;
use showcase::custom_viewport_pass::{
    SHOWCASE_CUSTOM_VIEWPORT_BUFFER_BYTES, SHOWCASE_CUSTOM_VIEWPORT_ID,
};
use showcase::pages::components::canvas_graph_and_devtools::{
    CUSTOM_VP_KNOB_ANIMATE, CUSTOM_VP_KNOB_MSAA, CUSTOM_VP_KNOB_PALETTE,
    CUSTOM_VP_KNOB_RENDER_SCALE,
};
use showcase::shell::GalleryApp;
use unbound_app::testing::{OffscreenInitError, OffscreenTestHarness, RgbaImage};
use unbound_input::PointerButton;
use unbound_math::{Rect, Vec2};

/// 初始化已切至 `CustomViewport` 组件详情页的 L3 离屏测试宿主；无可用 Vulkan/软光栅设备时跳过。
fn init_custom_viewport_harness() -> Option<OffscreenTestHarness<GalleryApp>> {
    let mut app = GalleryApp::new();
    app.open_custom_viewport_page();
    match OffscreenTestHarness::try_new(app, 1280, 820) {
        Ok(harness) => Some(harness),
        Err(OffscreenInitError::NoVulkanDevice(reason)) => {
            eprintln!("[custom_viewport_offscreen] skipping L3 test (no Vulkan device): {reason}");
            None
        }
        Err(err) => panic!("OffscreenTestHarness::try_new failed: {err}"),
    }
}

/// 驱动离屏宿主直至 `CustomViewport` Bindless 槽位提交就绪，返回最新回读帧与视口逻辑矩形。
fn render_until_viewport_ready(
    harness: &mut OffscreenTestHarness<GalleryApp>,
) -> (RgbaImage, Rect) {
    let mut latest = None;
    for _ in 0..6 {
        let frame = harness
            .render_frame(1.0 / 60.0)
            .expect("offscreen render_frame should succeed");
        latest = Some(frame);
        let has_slot = harness
            .runtime()
            .viewport_slot(SHOWCASE_CUSTOM_VIEWPORT_ID)
            .is_some();
        let has_entry = harness
            .last_report()
            .is_some_and(|report| !report.custom_viewports().is_empty());
        if has_slot && has_entry {
            break;
        }
        harness.runtime_mut().invalidate();
    }
    let frame = latest.expect("at least one rendered frame");
    let vp_rect = harness
        .last_report()
        .and_then(|report| {
            report
                .custom_viewports()
                .first()
                .map(|entry| entry.logical_rect)
        })
        .or_else(|| {
            harness
                .runtime()
                .app()
                .state
                .custom_viewport
                .last_viewport_rect
                .get()
        })
        .expect("CustomViewport logical rect should be available");
    (frame, vp_rect)
}

/// 裁取自定义视口舞台内部核心采样子矩形（避开边框与顶部 HUD 按钮）。
fn interior_sample_rect(vp_rect: Rect) -> Rect {
    let left = vp_rect.origin.x + 16.0;
    let top = vp_rect.origin.y + 52.0;
    let width = (vp_rect.size.x - 32.0).max(64.0);
    let height = (vp_rect.size.y - 68.0).max(64.0);
    Rect::new(left, top, width, height)
}

/// 统计给定矩形区域内量化后不同 RGB 颜色桶数量。
fn count_distinct_quantized_colors(image: &RgbaImage, rect: Rect) -> usize {
    let x0 = (rect.origin.x.floor().max(0.0) as u32).min(image.width);
    let y0 = (rect.origin.y.floor().max(0.0) as u32).min(image.height);
    let x1 = ((rect.origin.x + rect.size.x).ceil().max(0.0) as u32).min(image.width);
    let y1 = ((rect.origin.y + rect.size.y).ceil().max(0.0) as u32).min(image.height);
    let mut colors: FxHashSet<(u8, u8, u8)> = FxHashSet::default();
    for y in y0..y1 {
        for x in x0..x1 {
            let px = image.pixel(x, y);
            colors.insert((px[0] >> 3, px[1] >> 3, px[2] >> 3));
        }
    }
    colors.len()
}

#[test]
fn showcase_custom_viewport_renders_pass_pixels_and_reports_vram() {
    let Some(mut harness) = init_custom_viewport_harness() else {
        return;
    };

    let (frame, vp_rect) = render_until_viewport_ready(&mut harness);
    let report = harness.last_report().expect("last FrameReport");
    assert!(
        !report.custom_viewports().is_empty(),
        "FrameReport::custom_viewports should be non-empty on CustomViewport page"
    );
    assert_eq!(
        report.custom_viewports()[0].viewport_id,
        SHOWCASE_CUSTOM_VIEWPORT_ID
    );
    assert!(
        harness
            .runtime()
            .viewport_slot(SHOWCASE_CUSTOM_VIEWPORT_ID)
            .is_some(),
        "CustomViewport bindless slot should be committed after offscreen render"
    );
    assert!(
        harness
            .runtime()
            .app()
            .state
            .custom_viewport
            .reported_vram_bytes()
            >= SHOWCASE_CUSTOM_VIEWPORT_BUFFER_BYTES,
        "custom viewport pass must report allocated device-local VRAM bytes"
    );
    assert!(
        harness.runtime().app().state.custom_viewport.attach_count() >= 1,
        "custom viewport pass must have executed on_attach"
    );
    // 默认静止态（Animate = false）严格遵守 0-FPS 休眠契约。
    assert!(
        !harness
            .runtime_mut()
            .application_mut()
            .state
            .tick_custom_viewport(1.0 / 60.0),
        "idle CustomViewport must keep 0-FPS sleep when Animate is off"
    );

    let sample_rect = interior_sample_rect(vp_rect);
    assert!(
        !frame.region_is_uniform(sample_rect),
        "CustomViewport interior region must not be a uniform placeholder fill"
    );
    let variance = frame.region_variance(sample_rect);
    assert!(
        variance > 12.0,
        "expected rich custom viewport pixel variance > 12.0, got {variance:.2}"
    );
    let distinct_colors = count_distinct_quantized_colors(&frame, sample_rect);
    assert!(
        distinct_colors > 16,
        "expected > 16 distinct RGB buckets in CustomViewport, got {distinct_colors}"
    );
}

#[test]
fn showcase_custom_viewport_palette_phase_and_hud_overlay_produce_pixel_diffs() {
    let Some(mut harness) = init_custom_viewport_harness() else {
        return;
    };

    let (aurora_frame, vp_rect) = render_until_viewport_ready(&mut harness);
    let sample_rect = interior_sample_rect(vp_rect);

    // 1. 切换色板旋钮（Aurora -> Sunset），验证离屏像素发生显著变化。
    harness
        .runtime_mut()
        .application_mut()
        .set_custom_viewport_knob(CUSTOM_VP_KNOB_PALETTE, 1.0);
    harness.runtime_mut().invalidate();
    let _ = harness
        .render_frame(1.0 / 60.0)
        .expect("sync Sunset palette");
    harness.runtime_mut().invalidate();
    let sunset_frame = harness
        .render_frame(1.0 / 60.0)
        .expect("render Sunset palette");

    let palette_diff = aurora_frame.diff_region_ratio(&sunset_frame, sample_rect, 8);
    let palette_max_delta = aurora_frame.diff_region_max_delta(&sunset_frame, sample_rect);
    assert!(
        palette_diff > 0.05 && palette_max_delta > 24,
        "switching Palette to Sunset should significantly change pixels (ratio={palette_diff:.4}, max_delta={palette_max_delta})"
    );

    // 2. 开启 Animate 并推进若干 Tick 帧，验证相位推进引起像素差分；随后关闭并确认恢复 0-FPS 休眠。
    let phase_before = harness.runtime().app().state.custom_viewport.phase();
    harness
        .runtime_mut()
        .application_mut()
        .set_custom_viewport_knob(CUSTOM_VP_KNOB_ANIMATE, 1.0);
    for _ in 0..12 {
        let _ = harness
            .render_frame(1.0 / 30.0)
            .expect("step animated custom viewport phase");
    }
    let phase_after = harness.runtime().app().state.custom_viewport.phase();
    assert!(
        (phase_after - phase_before).abs() > 0.1,
        "Animate tick should advance custom viewport phase"
    );
    harness.runtime_mut().invalidate();
    let animated_frame = harness
        .render_frame(1.0 / 60.0)
        .expect("render animated custom viewport frame");

    let phase_diff = sunset_frame.diff_region_ratio(&animated_frame, sample_rect, 8);
    let phase_max_delta = sunset_frame.diff_region_max_delta(&animated_frame, sample_rect);
    assert!(
        phase_diff > 0.01 && phase_max_delta > 20,
        "advancing animation phase should change pixels (ratio={phase_diff:.4}, max_delta={phase_max_delta})"
    );

    harness
        .runtime_mut()
        .application_mut()
        .set_custom_viewport_knob(CUSTOM_VP_KNOB_ANIMATE, 0.0);
    assert!(
        !harness
            .runtime_mut()
            .application_mut()
            .state
            .tick_custom_viewport(1.0 / 60.0),
        "disabling Animate must restore 0-FPS idle sleep"
    );

    // 3. 点击覆盖层 HUD 的第一个按钮（位于 vp_rect 左上角内缩 12px 处，尺寸 124x30），验证覆盖层拦截点击。
    let hud_btn_center = Vec2::new(
        vp_rect.origin.x + 12.0 + 62.0,
        vp_rect.origin.y + 12.0 + 15.0,
    );
    harness.runtime_mut().pointer_move(hud_btn_center);
    harness
        .runtime_mut()
        .pointer_down(hud_btn_center, PointerButton::Left);
    harness
        .runtime_mut()
        .pointer_up(hud_btn_center, PointerButton::Left);
    assert_eq!(
        harness.runtime().app().state.custom_viewport.hud_clicks,
        1,
        "HUD overlay button inside CustomViewport must intercept click"
    );
    assert_eq!(
        harness
            .runtime()
            .app()
            .state
            .custom_viewport
            .viewport_clicks,
        0,
        "underlying CustomViewport must not receive click intercepted by HUD button"
    );
}

#[test]
fn showcase_custom_viewport_msaa_and_render_scale_switch_cleanly() {
    let Some(mut harness) = init_custom_viewport_harness() else {
        return;
    };

    let (_base_frame, vp_rect) = render_until_viewport_ready(&mut harness);
    let attaches_before = harness.runtime().app().state.custom_viewport.attach_count();

    // 切换 MSAA 为 1x、render_scale 为 0.5，验证 Pass 重新挂载与有效输出。
    harness
        .runtime_mut()
        .application_mut()
        .set_custom_viewport_knob(CUSTOM_VP_KNOB_MSAA, 1.0);
    harness
        .runtime_mut()
        .application_mut()
        .set_custom_viewport_knob(CUSTOM_VP_KNOB_RENDER_SCALE, 0.5);
    for _ in 0..3 {
        harness.runtime_mut().invalidate();
        let _ = harness
            .render_frame(1.0 / 60.0)
            .expect("reconfigure MSAA and render_scale");
    }
    let scaled_frame = harness
        .render_frame(1.0 / 60.0)
        .expect("render 1x MSAA half-scale frame");

    assert!(
        harness.runtime().app().state.custom_viewport.attach_count() > attaches_before,
        "reconfiguring MSAA should cleanly re-attach the custom viewport pass"
    );
    assert!(
        harness
            .runtime()
            .viewport_slot(SHOWCASE_CUSTOM_VIEWPORT_ID)
            .is_some(),
        "CustomViewport bindless slot must remain valid after MSAA/scale switch"
    );
    let sample_rect = interior_sample_rect(vp_rect);
    assert!(
        !scaled_frame.region_is_uniform(sample_rect),
        "CustomViewport must still render non-uniform pixels after MSAA/scale switch"
    );
}
