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

#[test]
fn navigation_presets_standard_blender_and_maya_map_buttons_and_modifiers() {
    use unbound_input::PointerButton;
    use unbound_math::Vec2;
    use unbound_widgets::{
        Viewport3DDragMode, Viewport3DGesture, Viewport3DGestureEvent, Viewport3DNavigationConfig,
        Viewport3DNavigationPreset, Viewport3DPointerTracker,
    };

    let vp = ViewportId::new(101);

    // Standard preset: Left = Orbit, Right/Middle/Shift+Left = Pan, Back = None.
    let mut standard = Viewport3DPointerTracker::with_config(
        Viewport3DNavigationConfig::default().with_preset(Viewport3DNavigationPreset::Standard),
    );
    assert_eq!(
        standard.on_pointer_down_with_modifiers(
            vp,
            PointerButton::Left,
            false,
            false,
            false,
            Vec2::ZERO
        ),
        Some(Viewport3DDragMode::Orbit)
    );
    assert_eq!(standard.active_drag_mode(), Some(Viewport3DDragMode::Orbit));
    assert!(standard.on_pointer_up(PointerButton::Left));

    assert_eq!(
        standard.on_pointer_down_with_modifiers(
            vp,
            PointerButton::Right,
            false,
            false,
            false,
            Vec2::ZERO
        ),
        Some(Viewport3DDragMode::Pan)
    );
    assert!(standard.on_pointer_up(PointerButton::Right));

    assert_eq!(
        standard.on_pointer_down_with_modifiers(
            vp,
            PointerButton::Middle,
            false,
            false,
            false,
            Vec2::ZERO
        ),
        Some(Viewport3DDragMode::Pan)
    );
    assert!(standard.on_pointer_up(PointerButton::Middle));

    assert_eq!(
        standard.on_pointer_down_with_modifiers(
            vp,
            PointerButton::Left,
            true,
            false,
            false,
            Vec2::ZERO
        ),
        Some(Viewport3DDragMode::Pan)
    );
    assert!(standard.on_pointer_up(PointerButton::Left));

    assert_eq!(
        standard.on_pointer_down_with_modifiers(
            vp,
            PointerButton::Back,
            false,
            false,
            false,
            Vec2::ZERO
        ),
        None
    );

    // Blender preset: Middle = Orbit, Shift+Middle = Pan, Ctrl+Middle = Zoom, Left/Right = None.
    let mut blender = Viewport3DPointerTracker::with_config(
        Viewport3DNavigationConfig::default().with_preset(Viewport3DNavigationPreset::Blender),
    );
    assert_eq!(
        blender.on_pointer_down_with_modifiers(
            vp,
            PointerButton::Left,
            false,
            false,
            false,
            Vec2::ZERO
        ),
        None
    );
    assert_eq!(
        blender.on_pointer_down_with_modifiers(
            vp,
            PointerButton::Middle,
            false,
            false,
            false,
            Vec2::ZERO
        ),
        Some(Viewport3DDragMode::Orbit)
    );
    assert!(blender.on_pointer_up(PointerButton::Middle));

    assert_eq!(
        blender.on_pointer_down_with_modifiers(
            vp,
            PointerButton::Middle,
            true,
            false,
            false,
            Vec2::ZERO
        ),
        Some(Viewport3DDragMode::Pan)
    );
    assert!(blender.on_pointer_up(PointerButton::Middle));

    assert_eq!(
        blender.on_pointer_down_with_modifiers(
            vp,
            PointerButton::Middle,
            false,
            true,
            false,
            Vec2::ZERO
        ),
        Some(Viewport3DDragMode::Zoom)
    );
    let zoom_ev = blender
        .on_pointer_move(Vec2::new(4.0, -10.0), 2.0)
        .expect("ctrl+middle drag must emit zoom delta");
    assert_eq!(
        zoom_ev,
        Viewport3DGestureEvent {
            viewport_id: vp,
            gesture: Viewport3DGesture::ZoomDelta { delta: -5.0 },
        }
    );
    assert!(blender.on_pointer_up(PointerButton::Middle));

    // Maya preset: Alt+Left = Orbit, Alt+Middle = Pan, Alt+Right = Zoom; bare clicks ignored.
    let mut maya = Viewport3DPointerTracker::with_config(
        Viewport3DNavigationConfig::default().with_preset(Viewport3DNavigationPreset::Maya),
    );
    assert_eq!(
        maya.on_pointer_down_with_modifiers(
            vp,
            PointerButton::Left,
            false,
            false,
            false,
            Vec2::ZERO
        ),
        None
    );
    assert_eq!(
        maya.on_pointer_down_with_modifiers(
            vp,
            PointerButton::Left,
            false,
            false,
            true,
            Vec2::ZERO
        ),
        Some(Viewport3DDragMode::Orbit)
    );
    assert!(maya.on_pointer_up(PointerButton::Left));

    assert_eq!(
        maya.on_pointer_down_with_modifiers(
            vp,
            PointerButton::Middle,
            false,
            false,
            true,
            Vec2::ZERO
        ),
        Some(Viewport3DDragMode::Pan)
    );
    assert!(maya.on_pointer_up(PointerButton::Middle));

    assert_eq!(
        maya.on_pointer_down_with_modifiers(
            vp,
            PointerButton::Right,
            false,
            false,
            true,
            Vec2::ZERO
        ),
        Some(Viewport3DDragMode::Zoom)
    );
    assert!(maya.on_pointer_up(PointerButton::Right));
}

#[test]
fn navigation_config_applies_sensitivity_and_invert_y() {
    use unbound_input::PointerButton;
    use unbound_math::Vec2;
    use unbound_widgets::{
        Viewport3DGesture, Viewport3DGestureEvent, Viewport3DNavigationConfig,
        Viewport3DPointerTracker,
    };

    let vp = ViewportId::new(102);
    let cfg = Viewport3DNavigationConfig::default()
        .with_orbit_sensitivity(2.0)
        .with_pan_sensitivity(0.5)
        .with_zoom_sensitivity(1.5)
        .with_invert_y(true);
    let mut tracker = Viewport3DPointerTracker::with_config(cfg);
    assert_eq!(tracker.config(), cfg);

    // Orbit applies orbit_sensitivity and negates dy when invert_y == true.
    assert!(tracker.on_pointer_down(vp, PointerButton::Left, false, Vec2::new(10.0, 20.0)));
    let orbit = tracker
        .on_pointer_move(Vec2::new(16.0, 30.0), 1.0)
        .expect("orbit delta");
    assert_eq!(
        orbit,
        Viewport3DGestureEvent {
            viewport_id: vp,
            gesture: Viewport3DGesture::OrbitDelta {
                dx: 12.0,
                dy: -20.0,
            },
        }
    );
    assert!(tracker.on_pointer_up(PointerButton::Left));

    // Pan applies pan_sensitivity and does not invert Y.
    assert!(tracker.on_pointer_down(vp, PointerButton::Right, false, Vec2::new(0.0, 0.0)));
    let pan = tracker
        .on_pointer_move(Vec2::new(10.0, -8.0), 1.0)
        .expect("pan delta");
    assert_eq!(
        pan,
        Viewport3DGestureEvent {
            viewport_id: vp,
            gesture: Viewport3DGesture::PanDelta { dx: 5.0, dy: -4.0 },
        }
    );
    assert!(tracker.on_pointer_up(PointerButton::Right));

    // Wheel applies zoom_sensitivity.
    let wheel = Viewport3DPointerTracker::on_wheel_with_config(vp, 20.0, 2.0, cfg)
        .expect("wheel zoom delta");
    assert_eq!(
        wheel,
        Viewport3DGestureEvent {
            viewport_id: vp,
            gesture: Viewport3DGesture::ZoomDelta { delta: 15.0 },
        }
    );
}
