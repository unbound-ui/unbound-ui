//! Showcase `Viewport3D` 组件页 L3 离屏 GPU 像素回归测试。
//!
//! 通过 [`OffscreenTestHarness`] 驱动真实 Vulkan / Lavapipe 离屏渲染管线，验证：
//! 1. 展厅 `Viewport3D` 组件页完成内置网格注册、上传与离屏 Pass 后，合成真实非纯色 3D 渲染像素；
//! 2. 切换着色模式旋钮（`SolidLit` -> `Normals`）与触发预设视角平滑过渡后，视口区域像素产生显著差分。

use rustc_hash::FxHashSet;
use showcase::pages::components::canvas_graph_and_devtools::{
    VP3D_KNOB_SHADING, VP3D_KNOB_SURFACE_TEX,
};
use showcase::shell::GalleryApp;
use showcase::state::SHOWCASE_VIEWPORT_3D_ID;
use unbound_app::testing::{OffscreenInitError, OffscreenTestHarness, RgbaImage};
use unbound_gpu::ViewPreset;
use unbound_math::Rect;

/// 初始化已切至 `Viewport3D` 组件详情页的 L3 离屏测试宿主；无可用 Vulkan/软光栅设备时跳过。
fn init_viewport_3d_harness() -> Option<OffscreenTestHarness<GalleryApp>> {
    let mut app = GalleryApp::new();
    app.open_viewport_3d_page();
    match OffscreenTestHarness::try_new(app, 1280, 820) {
        Ok(harness) => Some(harness),
        Err(OffscreenInitError::NoVulkanDevice(reason)) => {
            eprintln!("[viewport_3d_offscreen] skipping L3 test (no Vulkan device): {reason}");
            None
        }
        Err(err) => panic!("OffscreenTestHarness::try_new failed: {err}"),
    }
}

/// 驱动离屏宿主直至 3D 视口 Bindless 槽位提交就绪，返回最新回读帧与视口逻辑矩形。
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
            .viewport_3d_slot(SHOWCASE_VIEWPORT_3D_ID)
            .is_some();
        let has_entry = harness
            .last_report()
            .is_some_and(|report| !report.viewports_3d.is_empty());
        if has_slot && has_entry {
            break;
        }
        harness.runtime_mut().invalidate();
    }
    let frame = latest.expect("at least one rendered frame");
    let vp_rect = harness
        .last_report()
        .and_then(|report| report.viewports_3d.first().map(|entry| entry.logical_rect))
        .or_else(|| {
            harness
                .runtime()
                .app()
                .state
                .viewport_3d
                .last_viewport_rect
                .get()
        })
        .expect("Viewport3D logical rect should be available");
    (frame, vp_rect)
}

/// 裁取 3D 视口舞台内部核心网格采样子矩形（避开边框、右上角 Gizmo 与左下角 HUD 按钮）。
fn interior_mesh_rect(vp_rect: Rect) -> Rect {
    let left = vp_rect.origin.x + 24.0;
    let top = vp_rect.origin.y + 24.0;
    let width = (vp_rect.size.x - 140.0).max(64.0);
    let height = (vp_rect.size.y - 64.0).max(64.0);
    Rect::new(left, top, width, height)
}

/// 统计给定矩形区域内量化后不同 RGB 颜色桶数量（用于区分真实 3D 光照着色与纯色占位块）。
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
fn showcase_viewport_3d_renders_real_mesh_pixels() {
    let Some(mut harness) = init_viewport_3d_harness() else {
        return;
    };

    let (frame, vp_rect) = render_until_viewport_ready(&mut harness);
    let report = harness.last_report().expect("last FrameReport");
    assert!(
        !report.viewports_3d.is_empty(),
        "FrameReport::viewports_3d should be non-empty on Viewport3D page"
    );
    assert_eq!(report.viewports_3d[0].viewport_id, SHOWCASE_VIEWPORT_3D_ID);
    assert!(
        harness
            .runtime()
            .viewport_3d_slot(SHOWCASE_VIEWPORT_3D_ID)
            .is_some(),
        "Viewport3D bindless slot should be committed after offscreen render"
    );

    let sample_rect = interior_mesh_rect(vp_rect);
    assert!(
        !frame.region_is_uniform(sample_rect),
        "Viewport3D interior region must not be a uniform placeholder fill"
    );
    let variance = frame.region_variance(sample_rect);
    assert!(
        variance > 12.0,
        "expected rich 3D lit mesh pixel variance > 12.0, got {variance:.2}"
    );
    let distinct_colors = count_distinct_quantized_colors(&frame, sample_rect);
    assert!(
        distinct_colors > 16,
        "expected > 16 distinct shaded RGB buckets in 3D viewport, got {distinct_colors}"
    );
}

#[test]
fn showcase_viewport_3d_shading_and_gizmo_change_pixels() {
    let Some(mut harness) = init_viewport_3d_harness() else {
        return;
    };

    let (solid_frame, vp_rect) = render_until_viewport_ready(&mut harness);
    let sample_rect = interior_mesh_rect(vp_rect);

    // 1. 将 Shading 旋钮从 SolidLit (0) 切换为 Normals (2)，验证 3D 视口像素发生显著变化。
    harness
        .runtime_mut()
        .application_mut()
        .set_viewport_3d_knob(VP3D_KNOB_SHADING, 2.0);
    harness.runtime_mut().invalidate();
    let _ = harness
        .render_frame(1.0 / 60.0)
        .expect("sync Normals shading params");
    harness.runtime_mut().invalidate();
    let normals_frame = harness
        .render_frame(1.0 / 60.0)
        .expect("render Normals shading frame");

    let shading_diff = solid_frame.diff_region_ratio(&normals_frame, sample_rect, 8);
    let shading_max_delta = solid_frame.diff_region_max_delta(&normals_frame, sample_rect);
    assert!(
        shading_diff > 0.02 && shading_max_delta > 24,
        "switching Shading to Normals should significantly change 3D viewport pixels (ratio={shading_diff:.4}, max_delta={shading_max_delta})"
    );

    // 2. 触发 OrientationGizmo3D 俯视图预设吸附并推进 tick 收敛，验证视角变化引起像素差分。
    harness
        .runtime_mut()
        .application_mut()
        .state
        .viewport_3d
        .start_preset_transition(ViewPreset::Top);
    for _ in 0..20 {
        let _ = harness
            .render_frame(1.0 / 30.0)
            .expect("step camera preset transition");
    }
    harness.runtime_mut().invalidate();
    let top_view_frame = harness
        .render_frame(1.0 / 60.0)
        .expect("render converged Top preset view");

    let view_diff = normals_frame.diff_region_ratio(&top_view_frame, sample_rect, 8);
    let view_max_delta = normals_frame.diff_region_max_delta(&top_view_frame, sample_rect);
    assert!(
        view_diff > 0.02 && view_max_delta > 20,
        "snapping camera to Top preset should significantly change 3D viewport pixels (ratio={view_diff:.4}, max_delta={view_max_delta})"
    );
}

#[test]
fn showcase_viewport_3d_albedo_and_matcap_change_pixels() {
    let Some(mut harness) = init_viewport_3d_harness() else {
        return;
    };

    let (base_frame, vp_rect) = render_until_viewport_ready(&mut harness);
    let sample_rect = interior_mesh_rect(vp_rect);

    // Switch Surface Tex knob to Albedo (1) and render until external texture slot resolves.
    harness
        .runtime_mut()
        .application_mut()
        .set_viewport_3d_knob(VP3D_KNOB_SURFACE_TEX, 1.0);
    for _ in 0..4 {
        harness.runtime_mut().invalidate();
        let _ = harness
            .render_frame(1.0 / 60.0)
            .expect("sync Albedo surface texture");
    }
    let albedo_frame = harness
        .render_frame(1.0 / 60.0)
        .expect("render Albedo textured frame");
    let albedo_diff = base_frame.diff_region_ratio(&albedo_frame, sample_rect, 6);
    assert!(
        albedo_diff > 0.02,
        "switching Surface Tex to Albedo should change 3D viewport pixels (ratio={albedo_diff:.4})"
    );

    // Switch Surface Tex knob to MatCap (2).
    harness
        .runtime_mut()
        .application_mut()
        .set_viewport_3d_knob(VP3D_KNOB_SURFACE_TEX, 2.0);
    for _ in 0..4 {
        harness.runtime_mut().invalidate();
        let _ = harness
            .render_frame(1.0 / 60.0)
            .expect("sync MatCap surface texture");
    }
    let matcap_frame = harness
        .render_frame(1.0 / 60.0)
        .expect("render MatCap textured frame");
    let matcap_diff = albedo_frame.diff_region_ratio(&matcap_frame, sample_rect, 6);
    assert!(
        matcap_diff > 0.02,
        "switching Surface Tex to MatCap should change 3D viewport pixels (ratio={matcap_diff:.4})"
    );
}
