//! 通用 2D 交互式视口控制器与旋转感知小地图数学/交互契约测试。

use unbound_anim::MotionPolicy;
use unbound_gpu::data::{PrimFlags, PrimType};
use unbound_math::{Rect, Vec2};
use unbound_widgets::{
    ControlState, MinimapDesc, MinimapScrubMode, MinimapState, PixelInspectorDesc, PixelSample,
    PointerPhase, Viewport2DController, Viewport2DDesc, compute_norm_scrub_pan,
    compute_rotated_viewport_polygon, emit_minimap, emit_pixel_inspector, emit_viewport_2d,
};

#[test]
fn cursor_anchored_zoom_has_zero_drift_across_rotations_flips_and_damped_steps() {
    let vp = Rect::new(0.0, 0.0, 1280.0, 720.0);
    let cursor = Vec2::new(842.0, 215.0);

    for &deg in &[0.0_f32, 45.0, 90.0, 135.0, 225.0, 315.0] {
        for &fx in &[false, true] {
            for &fy in &[false, true] {
                // 1. 瞬切模式（reduced_motion = true）
                let mut ctrl = Viewport2DController::new(Vec2::new(2048.0, 1536.0));
                ctrl.center = Vec2::new(180.0, -95.0);
                ctrl.zoom = 0.75;
                ctrl.rotation_deg = deg;
                ctrl.flip_x = fx;
                ctrl.flip_y = fy;

                let world_before = ctrl.screen_to_world(cursor, vp);
                ctrl.set_zoom_at_cursor(cursor, vp, 3.2, MotionPolicy::reduced());
                let screen_after = ctrl.world_to_screen(world_before, vp);
                assert!(
                    (screen_after.x - cursor.x).abs() < 1e-2
                        && (screen_after.y - cursor.y).abs() < 1e-2,
                    "instant zoom drift at deg={deg}, fx={fx}, fy={fy}"
                );

                // 2. 阻尼插值模式（reduced_motion = false），逐步推进至收敛
                let mut damped = Viewport2DController::new(Vec2::new(2048.0, 1536.0));
                damped.center = Vec2::new(180.0, -95.0);
                damped.zoom = 0.75;
                damped.rotation_deg = deg;
                damped.flip_x = fx;
                damped.flip_y = fy;

                let world_damped_before = damped.screen_to_world(cursor, vp);
                damped.zoom_by_factor_at_cursor(cursor, vp, 4.0, MotionPolicy::normal());
                assert!(damped.is_animating());
                for _ in 0..30 {
                    damped.step(0.01, MotionPolicy::normal());
                }
                assert!(!damped.is_animating());
                let screen_damped_after = damped.world_to_screen(world_damped_before, vp);
                assert!(
                    (screen_damped_after.x - cursor.x).abs() < 1e-2
                        && (screen_damped_after.y - cursor.y).abs() < 1e-2,
                    "damped zoom drift at deg={deg}, fx={fx}, fy={fy}"
                );
            }
        }
    }
}

#[test]
fn one_to_one_toggle_is_reversible_with_zero_cursor_drift_and_invalidation() {
    let vp = Rect::new(0.0, 0.0, 1200.0, 800.0);
    let cursor = Vec2::new(760.0, 290.0);

    for &deg in &[0.0_f32, 45.0, 135.0, 270.0] {
        for &fx in &[false, true] {
            for &fy in &[false, true] {
                let mut ctrl = Viewport2DController::new(Vec2::new(4000.0, 3000.0));
                ctrl.center = Vec2::new(-120.0, 85.0);
                ctrl.zoom = 0.35;
                ctrl.rotation_deg = deg;
                ctrl.flip_x = fx;
                ctrl.flip_y = fy;
                ctrl.fit_mode = true;

                let orig_center = ctrl.center;
                let orig_zoom = ctrl.zoom;
                let world_before = ctrl.screen_to_world(cursor, vp);

                // 首次触发进入 1:1
                assert!(ctrl.toggle_one_to_one(cursor, vp, MotionPolicy::reduced()));
                assert!(ctrl.is_one_to_one_active());
                assert!((ctrl.zoom - 1.0).abs() < 1e-5);
                assert!(!ctrl.fit_mode);
                let screen_after = ctrl.world_to_screen(world_before, vp);
                assert!(
                    (screen_after.x - cursor.x).abs() < 1e-2
                        && (screen_after.y - cursor.y).abs() < 1e-2
                );

                // 二次触发精准还原
                assert!(!ctrl.toggle_one_to_one(cursor, vp, MotionPolicy::reduced()));
                assert!(!ctrl.is_one_to_one_active());
                assert!((ctrl.zoom - orig_zoom).abs() < 1e-5);
                assert!((ctrl.center.x - orig_center.x).abs() < 1e-2);
                assert!((ctrl.center.y - orig_center.y).abs() < 1e-2);
                assert!(ctrl.fit_mode);
            }
        }
    }

    // 用户主动拖拽平移应作废 1:1 快照
    let mut ctrl = Viewport2DController::new(Vec2::new(2000.0, 2000.0));
    ctrl.zoom = 0.5;
    assert!(ctrl.toggle_one_to_one(cursor, vp, MotionPolicy::reduced()));
    assert!(ctrl.is_one_to_one_active());
    ctrl.begin_pan(Vec2::new(100.0, 100.0));
    assert!(ctrl.update_pan(Vec2::new(140.0, 120.0)));
    ctrl.end_pan();
    assert!(!ctrl.is_one_to_one_active());
}

#[test]
fn rotation_aware_minimap_projection_clipping_and_inverse_scrub() {
    let desc = MinimapDesc::new(
        Rect::new(900.0, 500.0, 200.0, 150.0),
        Rect::new(0.0, 0.0, 1000.0, 1000.0),
        Rect::new(300.0, 250.0, 400.0, 300.0),
    )
    .with_camera_transform(45.0, true, false);

    // 1. 取景多边形保持精确斜率且裁剪后完全落入 [0, 1]^2
    let norm_poly = desc.viewport_polygon_norm();
    let e01 = ((norm_poly[1].0 - norm_poly[0].0).powi(2)
        + (norm_poly[1].1 - norm_poly[0].1).powi(2))
    .sqrt();
    let e12 = ((norm_poly[2].0 - norm_poly[1].0).powi(2)
        + (norm_poly[2].1 - norm_poly[1].1).powi(2))
    .sqrt();
    assert!((e01 - 0.4).abs() < 1e-4);
    assert!((e12 - 0.3).abs() < 1e-4);

    let clipped_norm = desc.clipped_viewport_polygon_norm();
    assert!(clipped_norm.len() >= 4);
    for (u, v) in clipped_norm {
        assert!((0.0..=1.0).contains(&u) && (0.0..=1.0).contains(&v));
    }

    // 2. 归一化擦洗反算与旋转取景多边形严格互逆
    let content_size = (1000.0_f32, 800.0_f32);
    let viewport_size = (400.0_f32, 300.0_f32);
    let scale = 2.0_f32;
    let target_norm = (0.72_f32, 0.28_f32);
    for &deg in &[0.0_f32, 35.0, 90.0, 145.0, 240.0] {
        for &fx in &[false, true] {
            for &fy in &[false, true] {
                let pan = compute_norm_scrub_pan(target_norm, content_size, scale, deg, fx, fy);
                let poly = compute_rotated_viewport_polygon(
                    content_size,
                    viewport_size,
                    scale,
                    pan,
                    deg,
                    fx,
                    fy,
                );
                // 取景多边形中心即主视口中心，必须严格等于 target_norm
                let cx = (poly[0].0 + poly[1].0 + poly[2].0 + poly[3].0) * 0.25;
                let cy = (poly[0].1 + poly[1].1 + poly[2].1 + poly[3].1) * 0.25;
                assert!(
                    (cx - target_norm.0).abs() < 1e-4,
                    "deg={deg} fx={fx} fy={fy}"
                );
                assert!(
                    (cy - target_norm.1).abs() < 1e-4,
                    "deg={deg} fx={fx} fy={fy}"
                );
            }
        }
    }

    // 3. 双向拖拽/点击擦洗状态机：框内相对拖拽 vs 框外点击居中
    let mut state = MinimapState::new();
    let inside_pt = desc.project(desc.camera_viewport.center());
    assert!(desc.contains_viewport_point(inside_pt));
    assert!(state.begin_at(&desc, inside_pt).is_none());
    assert!(matches!(
        state.scrub_mode,
        MinimapScrubMode::InsideRelativeDrag { .. }
    ));
    let next_center = state
        .update_drag(
            &desc,
            desc.camera_viewport.center(),
            inside_pt + Vec2::new(12.0, -8.0),
        )
        .expect("inside drag returns updated center");
    assert!(next_center.x > desc.camera_viewport.center().x);
    assert!(next_center.y < desc.camera_viewport.center().y);
    state.end();

    let outside_pt = desc.project(Vec2::new(880.0, 880.0));
    assert!(!desc.contains_viewport_point(outside_pt));
    let jump_target = state
        .begin_at(&desc, outside_pt)
        .expect("outside click returns jump target");
    assert!((jump_target.x - 880.0).abs() < 0.2);
    assert!((jump_target.y - 880.0).abs() < 0.2);

    let (out, _) = emit_minimap(1, &desc, &[], &state, ControlState::default());
    assert!(!out.primitives.is_empty());
}

#[test]
fn viewport_2d_integrates_checkerboard_pixel_grid_and_pixel_inspector() {
    let vp = Rect::new(0.0, 0.0, 800.0, 600.0);
    let mut ctrl = Viewport2DController::new(Vec2::new(64.0, 64.0));
    ctrl.zoom = 10.0; // 1000% > 800%，像素网格自动显现
    ctrl.update_hover(Some(vp.center()), vp, Some([0x20, 0xA0, 0xFF, 0xFF]));
    assert_eq!(
        ctrl.hovered_pixel,
        Some(PixelSample::new(32, 32, [0x20, 0xA0, 0xFF, 0xFF]))
    );

    let desc = Viewport2DDesc::from_controller(vp, &ctrl);
    assert!(desc.pixel_grid_visible());
    let (out, hit) = emit_viewport_2d(7, &desc, false, ControlState::default());
    assert_eq!(hit.bounds, vp);
    assert_ne!(
        (out.primitives[0].prim_type_and_flags >> 16) & u32::from(PrimFlags::CHECKERBOARD.bits()),
        0
    );
    assert_eq!(out.primitives[1].prim_type(), PrimType::ProceduralGrid);
    assert!(out.primitives[1].opacity() > 0.5);

    let inspector_out = emit_pixel_inspector(
        8,
        &PixelInspectorDesc::new(Rect::new(0.0, 0.0, 180.0, 28.0)).with_sample(ctrl.hovered_pixel),
        ControlState {
            phase: PointerPhase::Hovered,
            focused: false,
            focus_visible: false,
            disabled: false,
            selected: false,
        },
    );
    assert_eq!(inspector_out.surfaces.len(), 1);
    assert_eq!(inspector_out.primitives.len(), 2);
}
