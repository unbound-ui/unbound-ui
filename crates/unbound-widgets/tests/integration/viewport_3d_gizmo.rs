//! `ViewportCamera3D` 扩展与 `OrientationGizmo3D` 集成契约测试。

use unbound_math::Rect;
use unbound_widgets::{
    CameraPresetTransition, ControlState, GizmoAxis, GizmoCorner, OrientationGizmo3DDesc,
    ProjectionMode, ViewPreset, Viewport3DDesc, ViewportCamera3D, ViewportId,
    emit_orientation_gizmo_3d, emit_viewport_3d, hit_test_gizmo_axis, project_gizmo_axes,
};

#[test]
fn viewport_camera_focus_bounds_projection_and_preset_interpolation() {
    let mut cam = ViewportCamera3D::default();
    assert_eq!(cam.projection, ProjectionMode::Perspective);
    assert_eq!(cam.toggle_projection(), ProjectionMode::Orthographic);
    assert_eq!(cam.projection, ProjectionMode::Orthographic);

    cam.focus_bounds([2.0, -4.0, 0.0], [6.0, 0.0, 4.0]);
    assert!((cam.target[0] - 4.0).abs() < 1e-5);
    assert!((cam.target[1] - (-2.0)).abs() < 1e-5);
    assert!((cam.target[2] - 2.0).abs() < 1e-5);

    let mut transition = CameraPresetTransition::default();
    for preset in [
        ViewPreset::Front,
        ViewPreset::Back,
        ViewPreset::Left,
        ViewPreset::Right,
        ViewPreset::Top,
        ViewPreset::Bottom,
    ] {
        transition.start(preset);
        for _ in 0..180 {
            if !transition.step(&mut cam, 1.0 / 60.0) {
                break;
            }
        }
        assert!(!transition.is_active());
        let (expected_yaw, expected_pitch) = preset.yaw_pitch();
        assert!((cam.orbit_yaw - expected_yaw).abs() < 1e-3);
        assert!((cam.orbit_pitch - expected_pitch).abs() < 1e-3);
    }
}

#[test]
fn orientation_gizmo_3d_projects_hits_and_preserves_fallback_hook() {
    let vp_desc = Viewport3DDesc::new(ViewportId::new(12)).with_fallback_external_texture(Some(77));
    assert_eq!(vp_desc.fallback_external_texture, Some(77));

    let vp_rect = Rect::new(0.0, 0.0, 800.0, 600.0);
    let vp_out = emit_viewport_3d(10, vp_rect, &vp_desc, ControlState::default());
    assert_eq!(vp_out.primitives.len(), 3);

    let mut cam = ViewportCamera3D::default();
    cam.snap_to_preset(ViewPreset::Front);

    let gizmo_desc = OrientationGizmo3DDesc::new(cam)
        .with_corner(GizmoCorner::BottomLeft)
        .with_size(80.0)
        .with_margin(10.0)
        .with_hovered_axis(Some(GizmoAxis::PosY));
    let gizmo_rect = gizmo_desc.gizmo_rect(vp_rect);
    assert_eq!(gizmo_rect, Rect::new(10.0, 510.0, 80.0, 80.0));

    let out = emit_orientation_gizmo_3d(200, vp_rect, &gizmo_desc, ControlState::default());
    assert_eq!(out.sub_hits.len(), 6);

    let projected = project_gizmo_axes(gizmo_rect, &cam);
    for item in projected {
        let hit = hit_test_gizmo_axis(gizmo_rect, &cam, item.screen_pos);
        // 在正视图中，+Z 与 -Z 中心重合时最前侧 +Z 优先命中，其余 4 个轴端各自独立命中。
        if item.axis != GizmoAxis::NegZ {
            assert_eq!(hit, Some(item.axis));
        }
        let sub_node = item.axis.hit_node(200);
        assert_eq!(GizmoAxis::from_hit_node(200, sub_node), Some(item.axis));
    }
}
