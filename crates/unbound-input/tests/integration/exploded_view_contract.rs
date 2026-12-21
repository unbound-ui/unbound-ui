//! 爆炸视图 3D 轨道相机与按层双通道射线求交契约测试（#1543）。

use std::time::Instant;

use unbound_input::{
    CursorKind, DEBUG_LAYER, EXPLODED_FOV_Y_DEG, EXPLODED_LOCKED_PLANE_BUFFER_FACTOR,
    EXPLODED_PAN_LIMIT_FACTOR, EXPLODED_PITCH_MAX_DEG, EXPLODED_PITCH_MIN_DEG, EXPLODED_ZOOM_MAX,
    EXPLODED_ZOOM_MIN, EXPLODED_ZOOM_STEP, ExplodedCamera, ExplodedCameraPreset,
    ExplodedInspectorHit, ExplodedLayerIndex, ExplodedProjection, ExplodedRaycastResolver,
    HitLayer, HitRegion, PointerButton, PointerEvent, Router, mul_mat4_vec4,
};
use unbound_math::{Rect, Vec2};

fn assert_vec2_close(actual: Vec2, expected: Vec2, eps: f32) {
    assert!(
        (actual.x - expected.x).abs() <= eps && (actual.y - expected.y).abs() <= eps,
        "expected ({}, {}), got ({}, {}) within eps={eps}",
        expected.x,
        expected.y,
        actual.x,
        actual.y,
    );
}

#[test]
fn camera_presets_reset_and_parameter_clamping() {
    let mut cam = ExplodedCamera::default();
    assert_eq!(cam.yaw_deg, 32.0);
    assert_eq!(cam.pitch_deg, 24.0);
    assert_eq!(cam.fov_y_deg, EXPLODED_FOV_Y_DEG);
    assert_eq!(cam.projection, ExplodedProjection::Perspective);

    // 偏航角支持 360° 自由绕转，俯仰角钳制在 [-85°, +85°]。
    cam.orbit_by(360.0 + 15.0, 200.0);
    assert!((cam.yaw_deg - 47.0).abs() < 1e-4);
    assert_eq!(cam.pitch_deg, EXPLODED_PITCH_MAX_DEG);

    cam.orbit_by(-100.0, -300.0);
    assert!((cam.yaw_deg - 307.0).abs() < 1e-4);
    assert_eq!(cam.pitch_deg, EXPLODED_PITCH_MIN_DEG);

    // 缩放每格 1.12x，并钳制于 [0.25, 4.0]。
    cam.set_zoom(1.0);
    cam.zoom_by_steps(1.0);
    assert!((cam.zoom - EXPLODED_ZOOM_STEP).abs() < 1e-5);
    cam.zoom_by_steps(100.0);
    assert_eq!(cam.zoom, EXPLODED_ZOOM_MAX);
    cam.zoom_by_steps(-100.0);
    assert_eq!(cam.zoom, EXPLODED_ZOOM_MIN);

    // Pan 钳制在宿主尺寸 ±1.5x 内。
    let vp_size = Vec2::new(1000.0, 600.0);
    cam.pan_by(Vec2::new(5000.0, -5000.0), vp_size);
    assert_eq!(cam.pan_offset.x, vp_size.x * EXPLODED_PAN_LIMIT_FACTOR);
    assert_eq!(cam.pan_offset.y, -vp_size.y * EXPLODED_PAN_LIMIT_FACTOR);

    // 预设视角 Top / Side / Iso。
    cam.apply_preset(ExplodedCameraPreset::Top);
    assert_eq!((cam.yaw_deg, cam.pitch_deg), (0.0, 0.0));
    cam.apply_preset(ExplodedCameraPreset::Side);
    assert_eq!((cam.yaw_deg, cam.pitch_deg), (75.0, 0.0));
    assert!(!cam.is_grazing_view());

    // Reset 恢复 Iso、zoom=1.0、pan=(0,0) 并按层数自适应计算 z_spacing。
    cam.reset(40);
    assert_eq!((cam.yaw_deg, cam.pitch_deg), (32.0, 24.0));
    assert_eq!(cam.zoom, 1.0);
    assert_eq!(cam.pan_offset, Vec2::ZERO);
    assert!((cam.z_spacing - 16.0).abs() < 1e-5);

    cam.reset(10);
    assert!((cam.z_spacing - 24.0).abs() < 1e-5);
}

#[test]
fn persp_to_ortho_switch_has_zero_jump_on_center_plane_and_roundtrips_rays() {
    let vp = Rect::new(320.0, 40.0, 960.0, 720.0);
    let mut persp = ExplodedCamera::default();
    persp.apply_preset(ExplodedCameraPreset::Top);
    persp.set_zoom(1.5);
    persp.pan_by(Vec2::new(40.0, -25.0), vp.size);
    persp.target_z = 48.0;

    let mut ortho = persp;
    ortho.set_projection(ExplodedProjection::Orthographic);

    // 在目标中心平面（z = target_z）上，Persp 与 Ortho 投影尺寸严格零跳变。
    let sample_points = [
        Vec2::new(120.0, 90.0),
        Vec2::new(480.0, 360.0),
        Vec2::new(820.0, 610.0),
    ];
    for pt in sample_points {
        let p_persp = persp
            .project_host_point(pt, persp.target_z, vp)
            .expect("persp projection should succeed");
        let p_ortho = ortho
            .project_host_point(pt, ortho.target_z, vp)
            .expect("ortho projection should succeed");
        assert_vec2_close(p_persp, p_ortho, 1e-3);
    }

    // 倾斜视角（Iso + 缩放 + 平移）下，两种投影模式的投影与射线逆投影精确互逆。
    for projection in [
        ExplodedProjection::Perspective,
        ExplodedProjection::Orthographic,
    ] {
        let mut cam = ExplodedCamera::default();
        cam.apply_preset(ExplodedCameraPreset::Iso);
        cam.set_zoom(1.35);
        cam.pan_by(Vec2::new(-30.0, 20.0), vp.size);
        cam.set_projection(projection);

        for layer in [0_u16, 3, 12] {
            let plane_z = f32::from(layer) * cam.z_spacing;
            for pt in sample_points {
                let screen = cam
                    .project_host_point(pt, plane_z, vp)
                    .expect("point should project");
                let ray = cam
                    .screen_ray(screen, vp)
                    .expect("screen ray should be generated");
                let (unprojected, t) = ray
                    .intersect_z_plane(plane_z)
                    .expect("ray should hit target z plane");
                assert!(t > 0.0);
                assert_vec2_close(unprojected, pt, 1e-2);
            }
        }
    }
}

#[test]
fn reverse_z_depth_ordering_maps_nearer_planes_to_larger_ndc_z() {
    let vp_size = Vec2::new(1280.0, 720.0);
    for projection in [
        ExplodedProjection::Perspective,
        ExplodedProjection::Orthographic,
    ] {
        let mut cam = ExplodedCamera::default();
        cam.apply_preset(ExplodedCameraPreset::Iso);
        cam.set_projection(projection);
        let m = cam.view_proj_matrix(vp_size);

        let near_clip = mul_mat4_vec4(m, [640.0, 360.0, 200.0, 1.0]);
        let far_clip = mul_mat4_vec4(m, [640.0, 360.0, 0.0, 1.0]);
        let near_ndc_z = near_clip[2] / near_clip[3];
        let far_ndc_z = far_clip[2] / far_clip[3];
        assert!(
            near_ndc_z > far_ndc_z && near_ndc_z <= 1.0 && far_ndc_z >= 0.0,
            "Reverse-Z violated for {projection:?}: near={near_ndc_z}, far={far_ndc_z}"
        );
    }
}

#[test]
fn front_and_back_360_views_hit_foreground_layer_and_respect_visible_range() {
    // 模拟 DevTools 停靠左侧（host_offset = (300, 0)），验证 host_pos 与 window_pos 双坐标输出。
    let vp = Rect::new(300.0, 0.0, 900.0, 600.0);
    let host_offset = vp.origin;

    // 三个重叠层：L0、L2、L5，均覆盖宿主中心区域 [350..550, 200..400]（全窗口 [650..850, 200..400]）。
    let regions = vec![
        HitRegion::ui(
            100,
            10,
            Rect::new(host_offset.x + 350.0, 200.0, 200.0, 200.0),
        )
        .with_exploded_layer(0),
        HitRegion::ui(
            200,
            20,
            Rect::new(host_offset.x + 350.0, 200.0, 200.0, 200.0),
        )
        .with_exploded_layer(2),
        HitRegion::new(
            300,
            HitLayer::TransientPopup,
            10_000,
            Rect::new(host_offset.x + 350.0, 200.0, 200.0, 200.0),
        )
        .with_exploded_layer(5),
    ];
    let index = ExplodedLayerIndex::build(&regions);

    // 1. 正面视角（yaw = 0°, pitch = 0°）：高 layer_id（L5）更近，必须命中节点 300。
    let mut front_cam = ExplodedCamera::default();
    front_cam.apply_preset(ExplodedCameraPreset::Top);
    front_cam.set_z_spacing(24.0);
    assert!(!front_cam.is_back_view());

    let front_resolver = ExplodedRaycastResolver::new(front_cam, vp, vec![5, 0, 2, 2]);
    let center_screen = Vec2::new(vp.origin.x + 450.0, vp.origin.y + 300.0);
    let hit = front_resolver
        .pick_host_region(&regions, Some(&index), center_screen)
        .expect("front view should hit top layer");
    assert_eq!(hit.region.node, 300);
    assert_eq!(hit.plane.layer, 5);
    assert_vec2_close(hit.plane.host_pos, Vec2::new(450.0, 300.0), 1e-2);
    assert_vec2_close(hit.plane.window_pos, center_screen, 1e-2);

    // 2. 可见层过滤：仅显示 0..=2 时，必须同步跳过 L5，命中 L2（节点 200）。
    let filtered_resolver = front_resolver.clone().with_visible_layers(0, 2);
    let filtered_hit = filtered_resolver
        .pick_host_region(&regions, Some(&index), center_screen)
        .expect("filtered front view should hit layer 2");
    assert_eq!(filtered_hit.region.node, 200);
    assert_eq!(filtered_hit.plane.layer, 2);

    // 3. 背面 360° 视角（yaw = 180°, pitch = 0°）：低 layer_id（L0）更近，必须命中节点 100。
    let mut back_cam = front_cam;
    back_cam.orbit_by(180.0, 0.0);
    assert!(back_cam.is_back_view());
    let back_resolver = ExplodedRaycastResolver::new(back_cam, vp, vec![0, 2, 5]);
    let back_hit = back_resolver
        .pick_host_region(&regions, Some(&index), center_screen)
        .expect("back view should hit lowest layer");
    assert_eq!(back_hit.region.node, 100);
    assert_eq!(back_hit.plane.layer, 0);

    // 背面视角叠加可见层过滤 2..=5：跳过 L0，命中 L2（节点 200）。
    let back_filtered = back_resolver.with_visible_layers(2, 5);
    let back_filtered_hit = back_filtered
        .pick_host_region(&regions, Some(&index), center_screen)
        .expect("filtered back view should hit layer 2");
    assert_eq!(back_filtered_hit.region.node, 200);
    assert_eq!(back_filtered_hit.plane.layer, 2);
}

#[test]
fn grazing_angle_and_behind_camera_never_produce_nan_and_clamp_locked_plane() {
    let vp = Rect::new(100.0, 50.0, 800.0, 600.0);
    let regions =
        vec![HitRegion::ui(1, 1, Rect::new(100.0, 50.0, 800.0, 600.0)).with_exploded_layer(0)];

    // 1. 精确掠射角（yaw = 90°, pitch = 0° => |forward.z| = 0 < 1e-3）。
    let grazing_cam = ExplodedCamera {
        yaw_deg: 90.0,
        pitch_deg: 0.0,
        projection: ExplodedProjection::Orthographic,
        ..ExplodedCamera::default()
    };
    assert!(grazing_cam.is_grazing_view());

    let grazing_resolver = ExplodedRaycastResolver::new(grazing_cam, vp, vec![0]);
    let screen_center = Vec2::new(500.0, 350.0);
    assert!(
        grazing_resolver
            .pick_host_region(&regions, None, screen_center)
            .is_none(),
        "grazing dead zone must suppress new host clicks"
    );

    // 单平面锁面在掠射奇异态安全沿用 last_valid_host_pos，绝不输出 NaN。
    let fallback = Vec2::new(320.0, 240.0);
    let locked_fallback = grazing_resolver
        .intersect_locked_plane(screen_center, 0, Some(fallback))
        .expect("locked plane should safely reuse last_valid_host_pos");
    assert!(locked_fallback.host_pos.is_finite() && locked_fallback.window_pos.is_finite());
    assert_vec2_close(locked_fallback.host_pos, fallback, 1e-4);
    assert_vec2_close(locked_fallback.window_pos, fallback + vp.origin, 1e-4);

    // 2. 相机背后平面（t <= 0.0）：layer 位于相机后方时必须被拒绝并安全回退。
    let mut behind_cam = ExplodedCamera::default();
    behind_cam.apply_preset(ExplodedCameraPreset::Top);
    behind_cam.set_zoom(4.0);
    behind_cam.set_z_spacing(96.0);
    // 此时 cam_dist ≈ (300 / tan(17.5°)) / 4 ≈ 237px，而 layer 10 位于 z = 960px > cam_pos.z。
    let behind_resolver = ExplodedRaycastResolver::new(behind_cam, vp, vec![10]);
    assert!(
        behind_resolver
            .pick_host_region(&regions, None, screen_center)
            .is_none(),
        "plane behind camera (t <= 0) must be rejected"
    );
    let locked_behind = behind_resolver
        .intersect_locked_plane(screen_center, 10, Some(fallback))
        .expect("behind-camera locked plane should fall back cleanly");
    assert_vec2_close(locked_behind.host_pos, fallback, 1e-4);

    // 3. 单平面锁面 ±2x 缓冲带钳制：极端视口外屏幕点绝不产生飞点。
    let mut iso_cam = ExplodedCamera::default();
    iso_cam.apply_preset(ExplodedCameraPreset::Iso);
    iso_cam.set_projection(ExplodedProjection::Orthographic);
    let iso_resolver = ExplodedRaycastResolver::new(iso_cam, vp, vec![0]);
    let extreme_screen = Vec2::new(100_000.0, -100_000.0);
    let clamped = iso_resolver
        .intersect_locked_plane(extreme_screen, 0, Some(fallback))
        .expect("locked plane should clamp extreme point");
    assert!(clamped.host_pos.is_finite());
    let max_x = vp.size.x * (1.0 + EXPLODED_LOCKED_PLANE_BUFFER_FACTOR);
    let min_x = -vp.size.x * EXPLODED_LOCKED_PLANE_BUFFER_FACTOR;
    let max_y = vp.size.y * (1.0 + EXPLODED_LOCKED_PLANE_BUFFER_FACTOR);
    let min_y = -vp.size.y * EXPLODED_LOCKED_PLANE_BUFFER_FACTOR;
    assert!(clamped.host_pos.x >= min_x && clamped.host_pos.x <= max_x);
    assert!(clamped.host_pos.y >= min_y && clamped.host_pos.y <= max_y);
}

#[test]
fn dual_channel_inspector_hits_closer_visible_node_before_farther_hit_region() {
    let vp = Rect::new(0.0, 0.0, 800.0, 600.0);
    let mut cam = ExplodedCamera::default();
    cam.apply_preset(ExplodedCameraPreset::Top);
    cam.set_z_spacing(20.0);

    // 底层 L0 有按钮 HitRegion（node 10），前景层 L3 是无热区但有可见背景的静态卡片（node 30）。
    let regions =
        vec![HitRegion::ui(10, 10, Rect::new(200.0, 200.0, 200.0, 200.0)).with_exploded_layer(0)];
    let index = ExplodedLayerIndex::build(&regions);
    let resolver = ExplodedRaycastResolver::new(cam, vp, vec![0, 3]);
    let pt = Vec2::new(300.0, 300.0);

    // 宿主事件通道穿透无热区前景 L3，命中 L0 按钮。
    let host_hit = resolver
        .pick_host_region(&regions, Some(&index), pt)
        .expect("host channel should pass through non-interactive L3 to L0 button");
    assert_eq!(host_hit.region.node, 10);
    assert_eq!(host_hit.plane.layer, 0);

    // 检查器通道逐层联合判定：先测 L3，虽无 HitRegion 但命中可见静态卡片 30，不被底层 L0 按钮抢走。
    let inspector_hit = resolver
        .pick_inspector_channel(&regions, Some(&index), pt, |plane| {
            if plane.layer == 3
                && Rect::new(200.0, 200.0, 200.0, 200.0).contains_point(plane.host_pos)
            {
                Some(30_u64)
            } else {
                None
            }
        })
        .expect("inspector channel should hit visible card on L3");
    match inspector_hit {
        ExplodedInspectorHit::VisibleNode { node, plane } => {
            assert_eq!(node, 30);
            assert_eq!(plane.layer, 3);
        }
        ExplodedInspectorHit::HitRegion { .. } => {
            panic!("expected VisibleNode on L3, not HitRegion on L0");
        }
    }
}

#[test]
fn router_2d_zero_regression_and_exploded_hover_recalculation() {
    let vp = Rect::new(0.0, 0.0, 800.0, 600.0);
    let mut router = Router::default();
    assert!(router.exploded_resolver().is_none());
    assert!(router.exploded_layer_index().is_none());

    // 常规 2D 模式：完全保持原有拾取与悬停行为。
    let regions = vec![
        HitRegion::ui(1, 10, Rect::new(100.0, 100.0, 120.0, 80.0))
            .with_cursor(CursorKind::Pointer)
            .with_exploded_layer(0),
        HitRegion::ui(2, 20, Rect::new(100.0, 100.0, 120.0, 80.0))
            .with_cursor(CursorKind::Text)
            .with_exploded_layer(4),
        HitRegion::new(99, DEBUG_LAYER, 65_150, Rect::new(0.0, 0.0, 200.0, 32.0))
            .with_cursor(CursorKind::Grab),
    ];
    router.set_regions(regions.clone());
    router.pointer_move(Vec2::new(150.0, 140.0));
    assert_eq!(router.hover(), Some(2));
    assert_eq!(router.cursor(), CursorKind::Text);

    // 开启爆炸视图并旋转至 Iso 视角：L4 在屏幕空间位移，set_regions / refresh_at 必须经由 3D 射线重算。
    let mut cam = ExplodedCamera::default();
    cam.apply_preset(ExplodedCameraPreset::Iso);
    cam.set_z_spacing(40.0);
    let resolver = ExplodedRaycastResolver::new(cam, vp, vec![0, 4]);

    let l4_screen = cam
        .project_host_point(Vec2::new(150.0, 140.0), 4.0 * 40.0, vp)
        .expect("L4 point should project");
    let l0_screen = cam
        .project_host_point(Vec2::new(150.0, 140.0), 0.0, vp)
        .expect("L0 point should project");

    router.set_exploded_resolver(Some(resolver.clone()));
    assert!(router.exploded_layer_index().is_some());

    // 移动到 L4 投影处，Router 悬停与 pick_by_layer_ray 一致命中节点 2。
    router.refresh_at(l4_screen);
    assert_eq!(router.hover(), Some(2));
    assert_eq!(router.cursor(), CursorKind::Text);
    let direct_hit = router
        .pick_by_layer_ray(&resolver, l4_screen)
        .expect("pick_by_layer_ray should hit node 2");
    assert_eq!(direct_hit.region.node, 2);
    assert_eq!(direct_hit.plane.layer, 4);

    // 若可见层过滤为 0..=0，刷新 set_regions 后不闪回 2D 坐标，且在 L0 投影处命中节点 1。
    router.set_exploded_resolver(Some(resolver.with_visible_layers(0, 0)));
    router.set_regions(regions.clone());
    router.refresh_at(l0_screen);
    assert_eq!(router.hover(), Some(1));
    assert_eq!(router.cursor(), CursorKind::Pointer);

    // 2D 调试层（HUD）在原始屏幕坐标优先拦截，不参与 3D 爆炸变换。
    router.refresh_at(Vec2::new(50.0, 16.0));
    assert_eq!(router.hover(), Some(99));
    assert_eq!(router.cursor(), CursorKind::Grab);

    // 关闭爆炸视图后索引立即释放，恢复常规 2D 行为。
    router.set_exploded_resolver(None);
    assert!(router.exploded_layer_index().is_none());
    router.refresh_at(Vec2::new(150.0, 140.0));
    assert_eq!(router.hover(), Some(2));
}

#[test]
fn raycast_performance_30_layers_thousands_of_regions_under_half_ms() {
    let vp = Rect::new(0.0, 0.0, 1440.0, 900.0);
    let layer_count: u16 = 30;
    let per_layer: usize = 120; // 30 * 120 = 3,600 HitRegions
    let mut regions = Vec::with_capacity(usize::from(layer_count) * per_layer);
    let mut active_layers = Vec::with_capacity(usize::from(layer_count));
    let mut node_id: u64 = 1;

    for layer in 0..layer_count {
        active_layers.push(layer);
        for i in 0..per_layer {
            let col = (i % 12) as f32;
            let row = (i / 12) as f32;
            let bounds = Rect::new(20.0 + col * 115.0, 20.0 + row * 84.0, 100.0, 72.0);
            regions.push(
                HitRegion::ui(node_id, u32::from(layer) * 10 + (i as u32 % 10), bounds)
                    .with_exploded_layer(layer),
            );
            node_id += 1;
        }
    }

    let mut cam = ExplodedCamera::default();
    cam.apply_preset(ExplodedCameraPreset::Iso);
    cam.set_z_spacing(ExplodedCamera::adaptive_z_spacing(usize::from(layer_count)));
    let resolver = ExplodedRaycastResolver::new(cam, vp, active_layers);
    let index = ExplodedLayerIndex::build(&regions);

    // 预热一次，再连续执行 200 次全层扫描求交取单次平均耗时（含命中与穿透路径）。
    let probe_points = [
        Vec2::new(720.0, 450.0),
        Vec2::new(360.0, 220.0),
        Vec2::new(1100.0, 680.0),
        Vec2::new(15.0, 15.0),
    ];
    let _ = resolver.pick_host_region(&regions, Some(&index), probe_points[0]);

    let iterations = 200_usize;
    let start = Instant::now();
    let mut hits = 0_usize;
    for i in 0..iterations {
        let p = probe_points[i % probe_points.len()];
        if resolver
            .pick_host_region(&regions, Some(&index), p)
            .is_some()
        {
            hits += 1;
        }
    }
    let avg_ms = start.elapsed().as_secs_f64() * 1000.0 / (iterations as f64);
    assert!(hits > 0, "benchmark should observe valid hits");
    assert!(
        avg_ms < 0.5,
        "average single raycast across 30 layers / 3600 regions must be < 0.5ms, got {avg_ms:.4}ms"
    );
}

#[test]
fn fit_to_stack_centers_target_z_fits_all_8_corners_in_hud_safe_area_and_clamps_zoom() {
    let vp = Rect::new(300.0, 0.0, 960.0, 640.0);
    let max_z = 240.0;
    let hud_top = 52.0;
    let hud_bottom = 48.0;
    let margin = 0.08;

    let avail_h = vp.size.y - hud_top - hud_bottom;
    let safe_min_x = vp.origin.x + vp.size.x * margin;
    let safe_max_x = vp.origin.x + vp.size.x * (1.0 - margin);
    let safe_min_y = vp.origin.y + hud_top + avail_h * margin;
    let safe_max_y = vp.origin.y + vp.size.y - hud_bottom - avail_h * margin;

    for projection in [
        ExplodedProjection::Perspective,
        ExplodedProjection::Orthographic,
    ] {
        for preset in [
            ExplodedCameraPreset::Iso,
            ExplodedCameraPreset::Top,
            ExplodedCameraPreset::Side,
        ] {
            let mut cam = ExplodedCamera::default();
            cam.apply_preset(preset);
            cam.set_projection(projection);

            let fitted = cam.fit_to_stack(vp.size, max_z, hud_top, hud_bottom, margin);
            assert_eq!(cam.zoom, fitted);
            assert!(
                (cam.target_z - 0.5 * max_z).abs() < 1e-4,
                "target_z must center at 0.5 * max_z"
            );
            assert!(
                (EXPLODED_ZOOM_MIN..=1.0).contains(&fitted),
                "fitted zoom must be clamped to [0.25, 1.0], got {fitted}"
            );

            // 验证 8 个 3D 包围盒顶点全部落入扣除上下 HUD 与边距后的安全区。
            for &x in &[0.0_f32, vp.size.x] {
                for &y in &[0.0_f32, vp.size.y] {
                    for &z in &[0.0_f32, max_z] {
                        let projected = cam
                            .project_host_point(Vec2::new(x, y), z, vp)
                            .expect("fitted corner must project cleanly in front of camera");
                        assert!(
                            projected.x >= safe_min_x - 1e-2 && projected.x <= safe_max_x + 1e-2,
                            "{projection:?} {preset:?} corner ({x}, {y}, {z}) x={} out of [{safe_min_x}, {safe_max_x}]",
                            projected.x
                        );
                        assert!(
                            projected.y >= safe_min_y - 1e-2 && projected.y <= safe_max_y + 1e-2,
                            "{projection:?} {preset:?} corner ({x}, {y}, {z}) y={} out of [{safe_min_y}, {safe_max_y}]",
                            projected.y
                        );
                    }
                }
            }
        }
    }

    // 极端高堆叠必须钳制在下限 EXPLODED_ZOOM_MIN (0.25)，不得产生 NaN 或过小值。
    let mut tall_cam = ExplodedCamera::default();
    tall_cam.apply_preset(ExplodedCameraPreset::Iso);
    let tall_zoom = tall_cam.fit_to_stack(vp.size, 20_000.0, hud_top, hud_bottom, margin);
    assert_eq!(tall_zoom, EXPLODED_ZOOM_MIN);
    assert!((tall_cam.target_z - 10_000.0).abs() < 1e-3);

    // 无堆叠、无 HUD、无边距的 Top 正俯视应保持 zoom = 1.0 与 target_z = 0.0。
    let mut flat_cam = ExplodedCamera::default();
    flat_cam.apply_preset(ExplodedCameraPreset::Top);
    let flat_zoom = flat_cam.fit_to_stack(vp.size, 0.0, 0.0, 0.0, 0.0);
    assert_eq!(flat_zoom, 1.0);
    assert_eq!(flat_cam.target_z, 0.0);

    // 非有限输入（NaN / 负值）必须安全兜底，不污染相机状态。
    let mut nan_cam = ExplodedCamera::default();
    let safe_zoom = nan_cam.fit_to_stack(vp.size, f32::NAN, -10.0, f32::INFINITY, f32::NAN);
    assert!(safe_zoom.is_finite() && (EXPLODED_ZOOM_MIN..=1.0).contains(&safe_zoom));
    assert_eq!(nan_cam.target_z, 0.0);
}

#[test]
fn router_3d_click_and_double_click_emit_host_coords_without_double_projection() {
    // DevTools 停靠左侧（origin.x = 300），验证 screen_pos / window_pos / host_pos 三者严格分离。
    let vp = Rect::new(300.0, 0.0, 900.0, 600.0);
    let mut cam = ExplodedCamera::default();
    cam.apply_preset(ExplodedCameraPreset::Iso);
    cam.set_z_spacing(36.0);
    cam.fit_to_stack(vp.size, 4.0 * 36.0, 48.0, 48.0, 0.08);

    // L0 按钮（node 10）与 L4 按钮（node 20），bounds 位于全窗口坐标（host + vp.origin）。
    let btn_host_center = Vec2::new(420.0, 260.0);
    let regions = vec![
        HitRegion::ui(10, 10, Rect::new(vp.origin.x + 80.0, 80.0, 140.0, 60.0))
            .with_cursor(CursorKind::Pointer)
            .with_exploded_layer(0),
        HitRegion::ui(20, 20, Rect::new(vp.origin.x + 360.0, 220.0, 120.0, 80.0))
            .with_cursor(CursorKind::Pointer)
            .with_exploded_layer(4),
    ];

    let mut router = Router::default();
    router.set_regions(regions);
    router.set_exploded_resolver(Some(ExplodedRaycastResolver::new(cam, vp, vec![0, 4])));

    let l4_screen = cam
        .project_host_point(btn_host_center, 4.0 * cam.z_spacing, vp)
        .expect("L4 button center should project to screen");
    // 确认 3D 屏幕坐标显著偏离 2D 宿主坐标，确保测试真实覆盖投影差异。
    assert!((l4_screen - btn_host_center).length() > 20.0);

    // 1. 悬停移动应返回 2D 宿主逻辑坐标并命中节点 20。
    let move_ev = router
        .pointer_move(l4_screen)
        .expect("pointer_move should emit Move");
    match move_ev {
        PointerEvent::Move {
            position, target, ..
        } => {
            assert_eq!(target, Some(20));
            assert_vec2_close(position, btn_host_center, 1e-2);
        }
        other => panic!("expected Move, got {other:?}"),
    }

    // 2. 完整按下 → 抬起链路必须稳定产出 Down / Up / Click，且 position 为 L4 的 2D 宿主坐标。
    let down1 = router
        .pointer_down_button(l4_screen, PointerButton::Left, 0.10)
        .expect("pointer_down_button should emit Down");
    match down1 {
        PointerEvent::Down {
            target,
            position,
            click_count,
            ..
        } => {
            assert_eq!(target, Some(20));
            assert_eq!(click_count, 1);
            assert_vec2_close(position, btn_host_center, 1e-2);
        }
        other => panic!("expected Down, got {other:?}"),
    }
    assert_eq!(router.exploded_capture_layer(), Some(4));

    let up1 = router.pointer_up_button(l4_screen, PointerButton::Left, 0.15);
    assert_eq!(router.exploded_capture_layer(), None);
    let mut saw_up = false;
    let mut saw_click = false;
    for ev in &up1 {
        match *ev {
            PointerEvent::Up {
                target, position, ..
            } => {
                saw_up = true;
                assert_eq!(target, Some(20));
                assert_vec2_close(position, btn_host_center, 1e-2);
            }
            PointerEvent::Click {
                target,
                position,
                count,
            } => {
                saw_click = true;
                assert_eq!(target, 20);
                assert_eq!(count, 1);
                assert_vec2_close(position, btn_host_center, 1e-2);
            }
            _ => {}
        }
    }
    assert!(
        saw_up && saw_click,
        "first 3D click must emit Up and Click: {up1:?}"
    );

    // 3. 在双击窗口内再次点击同一 3D 屏幕坐标，必须稳定产出 Click(2) 与 DoubleClick。
    let down2 = router
        .pointer_down_button(l4_screen, PointerButton::Left, 0.25)
        .expect("second pointer_down_button should emit Down");
    assert!(matches!(
        down2,
        PointerEvent::Down {
            target: Some(20),
            click_count: 2,
            ..
        }
    ));
    let up2 = router.pointer_up_button(l4_screen, PointerButton::Left, 0.30);
    let mut saw_double_click = false;
    for ev in &up2 {
        if let PointerEvent::DoubleClick { target, position } = *ev {
            saw_double_click = true;
            assert_eq!(target, 20);
            assert_vec2_close(position, btn_host_center, 1e-2);
        }
    }
    assert!(
        saw_double_click,
        "second 3D click within window must emit DoubleClick: {up2:?}"
    );

    // 4. 按下在节点 20、松手移至空白处时，应正常扣留 Click 与 DoubleClick。
    let empty_screen = cam
        .project_host_point(Vec2::new(820.0, 540.0), 0.0, vp)
        .expect("empty point should project");
    let _ = router.pointer_down_button(l4_screen, PointerButton::Left, 1.00);
    let off_up = router.pointer_up_button(empty_screen, PointerButton::Left, 1.05);
    assert!(
        !off_up.iter().any(|e| matches!(
            e,
            PointerEvent::Click { .. } | PointerEvent::DoubleClick { .. }
        )),
        "releasing off target must withhold Click/DoubleClick: {off_up:?}"
    );
}

#[test]
fn router_3d_drag_sequence_locks_plane_and_emits_2d_host_coords() {
    let vp = Rect::new(200.0, 40.0, 1000.0, 640.0);
    let mut cam = ExplodedCamera::default();
    cam.apply_preset(ExplodedCameraPreset::Iso);
    cam.set_z_spacing(30.0);
    cam.fit_to_stack(vp.size, 3.0 * 30.0, 48.0, 48.0, 0.08);

    let regions = vec![
        HitRegion::ui(
            77,
            10,
            Rect::new(vp.origin.x + 250.0, vp.origin.y + 180.0, 180.0, 40.0),
        )
        .with_cursor(CursorKind::Pointer)
        .with_exploded_layer(3),
    ];

    let mut router = Router::default();
    router.set_regions(regions);
    router.set_exploded_resolver(Some(ExplodedRaycastResolver::new(cam, vp, vec![0, 3])));

    let plane_z = 3.0 * cam.z_spacing;
    let p0_host = Vec2::new(300.0, 200.0);
    let p1_host = Vec2::new(360.0, 200.0);
    let p2_host = Vec2::new(430.0, 225.0);

    let p0_screen = cam.project_host_point(p0_host, plane_z, vp).unwrap();
    let p1_screen = cam.project_host_point(p1_host, plane_z, vp).unwrap();
    let p2_screen = cam.project_host_point(p2_host, plane_z, vp).unwrap();

    let _ = router.pointer_down_button(p0_screen, PointerButton::Left, 0.0);
    assert_eq!(router.exploded_capture_layer(), Some(3));

    // 首次大幅移动越过 drag_slop 触发 DragStart，坐标为 L3 锁定平面的 2D 宿主坐标。
    let drag_start = router
        .pointer_move(p1_screen)
        .expect("crossing drag_slop must emit DragStart");
    match drag_start {
        PointerEvent::DragStart {
            target, position, ..
        } => {
            assert_eq!(target, 77);
            assert_vec2_close(position, p1_host, 1e-2);
        }
        other => panic!("expected DragStart, got {other:?}"),
    }

    // 后续移动继续在 L3 锁面求交，产生 Drag 且 position 与 delta 均为 2D 宿主逻辑像素。
    let drag_move = router
        .pointer_move(p2_screen)
        .expect("subsequent drag move must emit Drag");
    match drag_move {
        PointerEvent::Drag {
            target,
            position,
            delta,
        } => {
            assert_eq!(target, 77);
            assert_vec2_close(position, p2_host, 1e-2);
            assert_vec2_close(delta, p2_host - p1_host, 1e-2);
        }
        other => panic!("expected Drag, got {other:?}"),
    }

    // 抬起产出 DragEnd 与 Up，坐标均为 L3 锁定平面的 p2_host，且释放层锁。
    let up_events = router.pointer_up_button(p2_screen, PointerButton::Left, 0.2);
    assert_eq!(router.exploded_capture_layer(), None);
    let mut saw_drag_end = false;
    let mut saw_up = false;
    for ev in &up_events {
        match *ev {
            PointerEvent::DragEnd {
                target, position, ..
            } => {
                saw_drag_end = true;
                assert_eq!(target, 77);
                assert_vec2_close(position, p2_host, 1e-2);
            }
            PointerEvent::Up {
                target, position, ..
            } => {
                saw_up = true;
                assert_eq!(target, Some(77));
                assert_vec2_close(position, p2_host, 1e-2);
            }
            _ => {}
        }
    }
    assert!(
        saw_drag_end && saw_up,
        "expected DragEnd and Up: {up_events:?}"
    );
}

#[test]
fn router_3d_resolved_api_avoids_double_projection_and_2d_zero_regression() {
    let vp = Rect::new(300.0, 0.0, 900.0, 600.0);
    let mut cam = ExplodedCamera::default();
    cam.apply_preset(ExplodedCameraPreset::Iso);
    cam.set_z_spacing(40.0);
    cam.fit_to_stack(vp.size, 2.0 * 40.0, 48.0, 48.0, 0.08);

    let host_pt = Vec2::new(450.0, 300.0);
    let regions = vec![
        HitRegion::ui(55, 10, Rect::new(vp.origin.x + 400.0, 260.0, 100.0, 80.0))
            .with_cursor(CursorKind::Pointer)
            .with_exploded_layer(2),
    ];

    let mut router = Router::default();
    router.set_regions(regions);
    router.set_exploded_resolver(Some(ExplodedRaycastResolver::new(cam, vp, vec![0, 2])));

    let screen_pt = cam
        .project_host_point(host_pt, 2.0 * cam.z_spacing, vp)
        .expect("L2 point should project");

    // 使用显式分离坐标的 *_resolved API：screen_pt 仅做一次射线求交，host_pt 直接落入事件。
    let _ = router.pointer_move_resolved(screen_pt, host_pt);
    assert_eq!(router.hover(), Some(55));
    assert_eq!(router.last_exploded_host_position(), Some(host_pt));

    let down = router
        .pointer_down_button_resolved(screen_pt, host_pt, Some(2), PointerButton::Left, 0.1)
        .expect("down_resolved should emit Down");
    assert!(matches!(
        down,
        PointerEvent::Down {
            target: Some(55),
            position,
            ..
        } if position == host_pt
    ));

    let up = router.pointer_up_button_resolved(screen_pt, host_pt, PointerButton::Left, 0.15);
    assert!(
        up.iter().any(|e| matches!(
            *e,
            PointerEvent::Click {
                target: 55,
                position,
                count: 1
            } if position == host_pt
        )),
        "pointer_up_button_resolved must preserve Click without double projection: {up:?}"
    );

    // 关闭爆炸视图后恢复 2D 零回归热路径：状态清空且坐标原样透传。
    router.set_exploded_resolver(None);
    assert_eq!(router.exploded_capture_layer(), None);
    assert_eq!(router.last_exploded_host_position(), None);

    let raw_2d = Vec2::new(vp.origin.x + 450.0, 300.0);
    let down_2d = router
        .pointer_down_button(raw_2d, PointerButton::Left, 1.0)
        .expect("2D down should succeed");
    assert!(matches!(
        down_2d,
        PointerEvent::Down {
            target: Some(55),
            position,
            ..
        } if position == raw_2d
    ));
    let up_2d = router.pointer_up_button(raw_2d, PointerButton::Left, 1.05);
    assert!(
        up_2d.iter().any(|e| matches!(
            *e,
            PointerEvent::Click {
                target: 55,
                position,
                count: 1
            } if position == raw_2d
        )),
        "2D click must pass raw coordinates through verbatim: {up_2d:?}"
    );
}

#[test]
fn router_wheel_resolved_preserves_screen_last_position_and_layer_visibility() {
    let vp = Rect::new(320.0, 0.0, 800.0, 600.0);
    let mut cam = ExplodedCamera::default();
    cam.apply_preset(ExplodedCameraPreset::Iso);
    cam.set_z_spacing(24.0);
    let mut resolver = ExplodedRaycastResolver::new(cam, vp, vec![0, 2]);
    resolver.visible_layer_min = 0;
    resolver.visible_layer_max = 0;

    let r0 = HitRegion::ui(10, 10, Rect::new(vp.origin.x + 250.0, 150.0, 300.0, 300.0))
        .with_exploded_layer(0);
    let r2 = HitRegion::ui(20, 20, Rect::new(vp.origin.x + 250.0, 150.0, 300.0, 300.0))
        .with_exploded_layer(2);

    let mut router = Router::default();
    router.set_regions(vec![r0, r2]);
    router.set_exploded_resolver(Some(resolver));

    let host_pt = Vec2::new(400.0, 300.0);
    let window_pt = host_pt + vp.origin;
    let screen_pt = cam
        .project_host_point(host_pt, 0.0, vp)
        .expect("layer 0 center must project");

    let hit_nodes: Vec<u64> = router
        .wheel_resolved(Vec2::new(0.0, -1.0), screen_pt, window_pt)
        .iter()
        .map(|r| r.node)
        .collect();
    assert_eq!(
        hit_nodes,
        vec![10],
        "wheel_resolved must filter out hidden layer 2"
    );

    // 紧接 set_regions 重放时，last_position 仍保持原始屏幕坐标，不会触发二次投影错位。
    let r0_again = HitRegion::ui(10, 10, Rect::new(vp.origin.x + 250.0, 150.0, 300.0, 300.0))
        .with_exploded_layer(0);
    router.set_regions(vec![r0_again]);
    assert_eq!(
        router.hover(),
        Some(10),
        "set_regions after wheel_resolved must keep hover on layer 0 without double projection"
    );
}
