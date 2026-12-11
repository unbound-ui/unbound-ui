//! Integration tests for standalone `Viewport3DCameraInspector` and `LightDirectionPad3D`
//! + companion surface material parameter controls (ticket #1178).

use unbound_math::{Rect, Vec2};
use unbound_widgets::{
    CAMERA_INSPECTOR_DEFAULT_WIDTH, CAMERA_INSPECTOR_MAX_FOV_DEG, CAMERA_INSPECTOR_MIN_FOV_DEG,
    CameraInspectorPart, ControlState, LIGHT_PAD_3D_DEFAULT_WIDTH, LIGHT_PAD_MAX_ROUGHNESS,
    LIGHT_PAD_MIN_ROUGHNESS, LIGHT_PAD_MIN_Z_COMPONENT, LightDirectionPad3DDesc,
    LightDirectionPadPart, MeshSurfaceTextureSlot, ProjectionMode, Viewport3DCameraInspectorDesc,
    Viewport3DEvent, ViewportCamera3D, ViewportUpAxis, WIREFRAME_COLOR_SWATCHES,
    camera_inspector_drag_event, camera_inspector_event_for_hit, compute_camera_inspector_layout,
    compute_light_pad_layout, emit_light_direction_pad_3d, emit_viewport_3d_camera_inspector,
    hemisphere_point_to_light_dir, light_dir_to_hemisphere_point, light_pad_event_for_interaction,
    light_pad_event_for_part,
};

fn apply_camera_event(camera: &mut ViewportCamera3D, event: &Viewport3DEvent) {
    match event {
        Viewport3DEvent::SnapPreset(preset) => camera.snap_to_preset(*preset),
        Viewport3DEvent::SetProjection(mode) => camera.set_projection(*mode),
        Viewport3DEvent::SetUpAxis(axis) => camera.set_up_axis(*axis),
        Viewport3DEvent::SetCameraPose {
            yaw,
            pitch,
            distance,
            target,
            fov_y_rad,
        } => {
            camera.orbit_yaw = *yaw;
            camera.orbit_pitch = *pitch;
            camera.distance = *distance;
            camera.target = *target;
            camera.fov_y_rad = fov_y_rad.clamp(0.05, core::f32::consts::PI - 0.05);
            camera.set_constraints(camera.constraints);
        }
        _ => {}
    }
}

#[test]
fn camera_inspector_presets_projection_and_up_axis_emit_expected_events() {
    let base: u64 = 4_000;
    let rect = Rect::new(
        0.0,
        0.0,
        CAMERA_INSPECTOR_DEFAULT_WIDTH,
        Viewport3DCameraInspectorDesc::preferred_height(),
    );
    let mut camera = ViewportCamera3D::default();
    let desc = Viewport3DCameraInspectorDesc::new(camera);
    let out = emit_viewport_3d_camera_inspector(base, rect, &desc, ControlState::default());

    assert!(!out.primitives.is_empty());
    assert_eq!(out.sub_hits.len(), 31);

    let layout = compute_camera_inspector_layout(rect);

    // Verify all 6 view preset buttons emit SnapPreset and update camera cleanly.
    for (part, expected_preset) in CameraInspectorPart::PRESETS {
        let hit = part.hit_node(base);
        assert_eq!(CameraInspectorPart::from_hit_node(base, hit), Some(part));
        let center = layout.rect_for_part(part).center();
        let ev = camera_inspector_event_for_hit(base, hit, center, rect, &camera)
            .expect("preset button must emit SnapPreset");
        assert_eq!(ev, Viewport3DEvent::SnapPreset(expected_preset));

        apply_camera_event(&mut camera, &ev);
        let (ey, ep) = expected_preset.yaw_pitch_for_axis(camera.up_axis);
        assert!((camera.orbit_yaw - ey).abs() < 1e-4);
        assert!((camera.orbit_pitch - ep).abs() < 1e-4);
    }

    // Verify projection toggles.
    let ortho_hit = CameraInspectorPart::ProjectionOrthographic.hit_node(base);
    let ortho_ev = camera_inspector_event_for_hit(
        base,
        ortho_hit,
        layout
            .rect_for_part(CameraInspectorPart::ProjectionOrthographic)
            .center(),
        rect,
        &camera,
    );
    assert_eq!(
        ortho_ev,
        Some(Viewport3DEvent::SetProjection(ProjectionMode::Orthographic))
    );
    if let Some(ev) = ortho_ev {
        apply_camera_event(&mut camera, &ev);
    }
    assert_eq!(camera.projection, ProjectionMode::Orthographic);

    let persp_hit = CameraInspectorPart::ProjectionPerspective.hit_node(base);
    let persp_ev = camera_inspector_event_for_hit(
        base,
        persp_hit,
        layout
            .rect_for_part(CameraInspectorPart::ProjectionPerspective)
            .center(),
        rect,
        &camera,
    );
    assert_eq!(
        persp_ev,
        Some(Viewport3DEvent::SetProjection(ProjectionMode::Perspective))
    );

    // Verify up-axis toggles.
    let z_up_hit = CameraInspectorPart::UpAxisZ.hit_node(base);
    let z_up_ev = camera_inspector_event_for_hit(
        base,
        z_up_hit,
        layout.rect_for_part(CameraInspectorPart::UpAxisZ).center(),
        rect,
        &camera,
    );
    assert_eq!(
        z_up_ev,
        Some(Viewport3DEvent::SetUpAxis(ViewportUpAxis::ZUp))
    );
    if let Some(ev) = z_up_ev {
        apply_camera_event(&mut camera, &ev);
    }
    assert_eq!(camera.up_axis, ViewportUpAxis::ZUp);

    let y_up_hit = CameraInspectorPart::UpAxisY.hit_node(base);
    let y_up_ev = camera_inspector_event_for_hit(
        base,
        y_up_hit,
        layout.rect_for_part(CameraInspectorPart::UpAxisY).center(),
        rect,
        &camera,
    );
    assert_eq!(
        y_up_ev,
        Some(Viewport3DEvent::SetUpAxis(ViewportUpAxis::YUp))
    );
}

#[test]
fn camera_inspector_numeric_sliders_and_steps_sync_bidirectionally_without_bounce() {
    let base: u64 = 5_000;
    let rect = Rect::new(
        16.0,
        24.0,
        CAMERA_INSPECTOR_DEFAULT_WIDTH,
        Viewport3DCameraInspectorDesc::preferred_height(),
    );
    let layout = compute_camera_inspector_layout(rect);
    let mut camera = ViewportCamera3D::default();

    let slider_cases = [
        (CameraInspectorPart::YawTrack, 0.75_f32),
        (CameraInspectorPart::PitchTrack, 0.65_f32),
        (CameraInspectorPart::DistanceTrack, 0.40_f32),
        (CameraInspectorPart::TargetXTrack, 0.60_f32),
        (CameraInspectorPart::TargetYTrack, 0.35_f32),
        (CameraInspectorPart::TargetZTrack, 0.80_f32),
        (CameraInspectorPart::FovTrack, 0.50_f32),
    ];

    for (part, frac) in slider_cases {
        let track = layout.rect_for_part(part);
        let pos = Vec2::new(
            track.origin.x + track.size.x * frac,
            track.origin.y + track.size.y * 0.5,
        );
        let ev1 = camera_inspector_drag_event(part, pos, rect, &camera)
            .expect("slider drag must emit SetCameraPose");
        apply_camera_event(&mut camera, &ev1);

        // Re-dragging at the exact same pointer position after camera update must converge
        // identically without bounce or drift.
        let ev2 = camera_inspector_drag_event(part, pos, rect, &camera)
            .expect("repeat slider drag must emit identical SetCameraPose");
        assert_eq!(ev1, ev2);
    }

    // Verify FOV bounds are respected.
    let fov_track = layout.rect_for_part(CameraInspectorPart::FovTrack);
    let min_ev = camera_inspector_drag_event(
        CameraInspectorPart::FovTrack,
        Vec2::new(fov_track.origin.x - 100.0, fov_track.center().y),
        rect,
        &camera,
    )
    .expect("clamped min FOV");
    apply_camera_event(&mut camera, &min_ev);
    assert!((camera.fov_y_rad.to_degrees() - CAMERA_INSPECTOR_MIN_FOV_DEG).abs() < 1e-3);

    let max_ev = camera_inspector_drag_event(
        CameraInspectorPart::FovTrack,
        Vec2::new(
            fov_track.origin.x + fov_track.size.x + 100.0,
            fov_track.center().y,
        ),
        rect,
        &camera,
    )
    .expect("clamped max FOV");
    apply_camera_event(&mut camera, &max_ev);
    assert!((camera.fov_y_rad.to_degrees() - CAMERA_INSPECTOR_MAX_FOV_DEG).abs() < 1e-3);

    // Verify increment / decrement step buttons mutate their target parameter cleanly.
    let prev_x = camera.target[0];
    let inc_x = camera_inspector_event_for_hit(
        base,
        CameraInspectorPart::TargetXInc.hit_node(base),
        layout
            .rect_for_part(CameraInspectorPart::TargetXInc)
            .center(),
        rect,
        &camera,
    )
    .expect("target X inc");
    apply_camera_event(&mut camera, &inc_x);
    assert!((camera.target[0] - (prev_x + 0.1)).abs() < 1e-4);

    // Verify NaN pointer coordinates are rejected gracefully.
    assert!(
        camera_inspector_drag_event(
            CameraInspectorPart::YawTrack,
            Vec2::new(f32::NAN, 10.0),
            rect,
            &camera
        )
        .is_none()
    );
}

#[test]
fn light_pad_hemisphere_math_handles_center_edges_oob_and_nan_with_round_trip() {
    let pad_rect = Rect::new(40.0, 60.0, 140.0, 140.0);
    let center = pad_rect.center();
    let radius = 70.0_f32;

    // Center maps to zenith [0, 0, 1].
    let zenith = hemisphere_point_to_light_dir(center, pad_rect);
    assert!((zenith[0]).abs() < 1e-5);
    assert!((zenith[1]).abs() < 1e-5);
    assert!((zenith[2] - 1.0).abs() < 1e-5);

    // Cardinal edges and extreme out-of-bounds inputs always yield finite unit vectors with z >= min_z.
    let probe_points = [
        Vec2::new(center.x + radius, center.y),
        Vec2::new(center.x - radius, center.y),
        Vec2::new(center.x, center.y - radius),
        Vec2::new(center.x, center.y + radius),
        Vec2::new(center.x + radius * 20.0, center.y - radius * 15.0),
        Vec2::new(-10_000.0, 10_000.0),
        Vec2::new(f32::NAN, center.y),
        Vec2::new(center.x, f32::INFINITY),
        Vec2::new(f32::NEG_INFINITY, f32::NAN),
    ];

    for pt in probe_points {
        let dir = hemisphere_point_to_light_dir(pt, pad_rect);
        assert!(
            dir.iter().all(|v| v.is_finite()),
            "non-finite dir for {pt:?}"
        );
        let len = (dir[0] * dir[0] + dir[1] * dir[1] + dir[2] * dir[2]).sqrt();
        assert!((len - 1.0).abs() < 1e-4, "non-unit dir {dir:?} (len={len})");
        assert!(
            dir[2] >= LIGHT_PAD_MIN_Z_COMPONENT - 1e-4,
            "z below minimum floor: {dir:?}"
        );
    }

    // Degenerate zero-size rect also returns a finite unit vector.
    let degen = hemisphere_point_to_light_dir(center, Rect::ZERO);
    assert_eq!(degen, [0.0, 0.0, 1.0]);

    // Round-trip accuracy: light_dir -> 2D point -> light_dir.
    let directions = [
        [0.0_f32, 0.0, 1.0],
        [0.5, 0.0, 0.866_025_4],
        [-0.4, 0.6, 0.692_820_3],
        [0.55, 0.55, 0.628_490_3],
        [-0.7, -0.3, 0.648_074_1],
    ];
    for raw in directions {
        let len = (raw[0] * raw[0] + raw[1] * raw[1] + raw[2] * raw[2]).sqrt();
        let unit = [raw[0] / len, raw[1] / len, raw[2] / len];
        let pt = light_dir_to_hemisphere_point(unit, pad_rect);
        let recovered = hemisphere_point_to_light_dir(pt, pad_rect);
        for axis in 0..3 {
            assert!(
                (recovered[axis] - unit[axis]).abs() < 1e-4,
                "round-trip mismatch on axis {axis}: expected {unit:?}, got {recovered:?}"
            );
        }
    }
}

#[test]
fn light_pad_emits_material_controls_and_routes_surface_events() {
    let base: u64 = 6_000;
    let desc = LightDirectionPad3DDesc::default()
        .with_albedo_slot(52)
        .with_matcap_slot(64);
    let rect = Rect::new(
        0.0,
        0.0,
        LIGHT_PAD_3D_DEFAULT_WIDTH,
        desc.preferred_height(),
    );
    let out = emit_light_direction_pad_3d(base, rect, &desc, ControlState::default());

    // 1 pad + 3 sliders + 6 wireframe swatches + 3 texture mode buttons = 13 sub-hits.
    assert_eq!(out.sub_hits.len(), 13);
    assert!(!out.primitives.is_empty());

    let layout = compute_light_pad_layout(rect, &desc);

    // Hemisphere drag emits SetKeyLightDir with unit vector.
    let pad_pt = Vec2::new(
        layout.pad_rect.center().x + 25.0,
        layout.pad_rect.center().y - 15.0,
    );
    let light_ev = light_pad_event_for_interaction(
        base,
        LightDirectionPadPart::HemispherePad.hit_node(base),
        pad_pt,
        rect,
        &desc,
    )
    .expect("hemisphere hit must emit SetKeyLightDir");
    match light_ev {
        Viewport3DEvent::SetKeyLightDir(dir) => {
            let len = (dir[0] * dir[0] + dir[1] * dir[1] + dir[2] * dir[2]).sqrt();
            assert!((len - 1.0).abs() < 1e-4);
            assert!(dir[0] > 0.0);
            assert!(dir[1] > 0.0);
        }
        other => panic!("expected SetKeyLightDir, got {other:?}"),
    }

    // Roughness slider maps [0..1] to [0.04..=1.0].
    let r_left = light_pad_event_for_part(
        LightDirectionPadPart::RoughnessTrack,
        Vec2::new(
            layout.roughness_track.origin.x,
            layout.roughness_track.center().y,
        ),
        rect,
        &desc,
    );
    assert_eq!(
        r_left,
        Some(Viewport3DEvent::SetRoughness(LIGHT_PAD_MIN_ROUGHNESS))
    );

    let r_right = light_pad_event_for_part(
        LightDirectionPadPart::RoughnessTrack,
        Vec2::new(
            layout.roughness_track.origin.x + layout.roughness_track.size.x,
            layout.roughness_track.center().y,
        ),
        rect,
        &desc,
    );
    assert_eq!(
        r_right,
        Some(Viewport3DEvent::SetRoughness(LIGHT_PAD_MAX_ROUGHNESS))
    );

    // Metallic slider maps midpoint to 0.5.
    let m_mid = light_pad_event_for_interaction(
        base,
        LightDirectionPadPart::MetallicTrack.hit_node(base),
        layout.metallic_track.center(),
        rect,
        &desc,
    );
    match m_mid {
        Some(Viewport3DEvent::SetMetallic(v)) => assert!((v - 0.5).abs() < 1e-4),
        other => panic!("expected SetMetallic(0.5), got {other:?}"),
    }

    // Wireframe opacity slider maps midpoint to 0.5.
    let wf_op = light_pad_event_for_interaction(
        base,
        LightDirectionPadPart::WireframeOpacityTrack.hit_node(base),
        layout.wireframe_opacity_track.center(),
        rect,
        &desc,
    );
    match wf_op {
        Some(Viewport3DEvent::SetWireframeOpacity(v)) => assert!((v - 0.5).abs() < 1e-4),
        other => panic!("expected SetWireframeOpacity(0.5), got {other:?}"),
    }

    // All 6 wireframe color swatches emit SetWireframeColor.
    for (idx, expected_rgba) in WIREFRAME_COLOR_SWATCHES.iter().enumerate() {
        let part = LightDirectionPadPart::WireframeSwatch(idx as u8);
        let ev = light_pad_event_for_interaction(
            base,
            part.hit_node(base),
            layout.rect_for_part(part).center(),
            rect,
            &desc,
        );
        assert_eq!(ev, Some(Viewport3DEvent::SetWireframeColor(*expected_rgba)));
    }

    // Texture mode buttons: None / Albedo(52) / MatCap(64).
    assert_eq!(
        light_pad_event_for_interaction(
            base,
            LightDirectionPadPart::TextureNone.hit_node(base),
            layout.texture_buttons[0].center(),
            rect,
            &desc,
        ),
        Some(Viewport3DEvent::SetSurfaceTextureSlot(
            MeshSurfaceTextureSlot::None
        ))
    );
    assert_eq!(
        light_pad_event_for_interaction(
            base,
            LightDirectionPadPart::TextureAlbedo.hit_node(base),
            layout.texture_buttons[1].center(),
            rect,
            &desc,
        ),
        Some(Viewport3DEvent::SetSurfaceTextureSlot(
            MeshSurfaceTextureSlot::Albedo(52)
        ))
    );
    assert_eq!(
        light_pad_event_for_interaction(
            base,
            LightDirectionPadPart::TextureMatCap.hit_node(base),
            layout.texture_buttons[2].center(),
            rect,
            &desc,
        ),
        Some(Viewport3DEvent::SetSurfaceTextureSlot(
            MeshSurfaceTextureSlot::MatCap(64)
        ))
    );

    // Compact mode (show_material_controls == false) emits only the hemisphere pad hit region.
    let compact_desc = LightDirectionPad3DDesc::default().with_material_controls(false);
    let compact_rect = Rect::new(
        0.0,
        0.0,
        LIGHT_PAD_3D_DEFAULT_WIDTH,
        compact_desc.preferred_height(),
    );
    let compact_out =
        emit_light_direction_pad_3d(base, compact_rect, &compact_desc, ControlState::default());
    assert_eq!(compact_out.sub_hits.len(), 1);
}
