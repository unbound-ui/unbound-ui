use unbound_gpu::data::PrimType;
use unbound_gpu::{MeshShadingMode, ProjectionMode, ViewportCamera3D, ViewportId};
use unbound_input::pick;
use unbound_math::{Rect, Vec2};
use unbound_text::GlyphQuad;
use unbound_widgets::{
    ControlState, OrientationGizmo3DDesc, VIEWPORT_3D_SCALE_BAR_DEFAULT_WIDTH_PX,
    VIEWPORT_3D_STATS_DEFAULT_COLLAPSE_WIDTH, Viewport3DDesc, Viewport3DEvent, Viewport3DHudAnchor,
    Viewport3DScaleBarDesc, Viewport3DStatsData, Viewport3DStatsOverlayDesc,
    Viewport3DStatsOverlayLabels, Viewport3DToolbarAction, Viewport3DToolbarDesc,
    Viewport3DToolbarLabels, compute_world_scale_bar, compute_world_scale_bar_with_unit,
    emit_viewport_3d, emit_viewport_3d_scale_bar, emit_viewport_3d_stats_overlay,
    emit_viewport_3d_toolbar, emit_viewport_3d_with_shaper, toolbar_action_to_event,
};

fn dummy_shaper(_text: &str, origin: Vec2, font_size: f32) -> Vec<GlyphQuad> {
    vec![GlyphQuad {
        rect: Rect::new(origin.x, origin.y, 6.0, font_size),
        uv: [0.1, 0.2, 0.3, 0.4],
        layer: 0,
        color: false,
        msdf: false,
        phase: 0,
    }]
}

#[test]
fn toolbar_action_mapping_cycles_shading_and_emits_expected_events() {
    let expected_cycle = [
        (
            MeshShadingMode::SolidLit,
            MeshShadingMode::SolidWithWireframe,
        ),
        (
            MeshShadingMode::SolidWithWireframe,
            MeshShadingMode::Faceted,
        ),
        (MeshShadingMode::Faceted, MeshShadingMode::Normals),
        (MeshShadingMode::Normals, MeshShadingMode::Wireframe),
        (MeshShadingMode::Wireframe, MeshShadingMode::PointCloud),
        (MeshShadingMode::PointCloud, MeshShadingMode::SolidLit),
    ];
    for (current, next) in expected_cycle {
        assert_eq!(
            toolbar_action_to_event(Viewport3DToolbarAction::CycleShading, current),
            Viewport3DEvent::SetShadingMode(next)
        );
    }

    assert_eq!(
        toolbar_action_to_event(
            Viewport3DToolbarAction::ToggleProjection,
            MeshShadingMode::SolidLit
        ),
        Viewport3DEvent::ToggleProjection
    );
    assert_eq!(
        toolbar_action_to_event(
            Viewport3DToolbarAction::ToggleGrid,
            MeshShadingMode::SolidLit
        ),
        Viewport3DEvent::ToggleGrid
    );
    assert_eq!(
        toolbar_action_to_event(
            Viewport3DToolbarAction::ToggleAabb,
            MeshShadingMode::SolidLit
        ),
        Viewport3DEvent::ToggleAabb
    );
    assert_eq!(
        toolbar_action_to_event(
            Viewport3DToolbarAction::ToggleTurntable,
            MeshShadingMode::SolidLit
        ),
        Viewport3DEvent::ToggleTurntable
    );
    assert_eq!(
        toolbar_action_to_event(
            Viewport3DToolbarAction::ResetCamera,
            MeshShadingMode::SolidLit
        ),
        Viewport3DEvent::ResetCamera
    );
    assert_eq!(
        toolbar_action_to_event(
            Viewport3DToolbarAction::FocusBounds,
            MeshShadingMode::SolidLit
        ),
        Viewport3DEvent::FocusBounds
    );
}

#[test]
fn toolbar_standalone_hit_nodes_and_routing_work_for_all_actions() {
    let base = 5000;
    let host_rect = Rect::new(0.0, 0.0, 640.0, 480.0);
    let desc = Viewport3DToolbarDesc::new()
        .with_shading_mode(MeshShadingMode::Wireframe)
        .with_projection(ProjectionMode::Orthographic)
        .with_show_grid(true)
        .with_show_aabb(true)
        .with_turntable_enabled(false)
        .with_anchor(Viewport3DHudAnchor::TopCenter)
        .with_labels(Viewport3DToolbarLabels::default());

    let out = emit_viewport_3d_toolbar(base, host_rect, &desc, ControlState::default());
    assert!(out.hit.is_some());
    assert_eq!(out.sub_hits.len(), 8); // 1 background + 7 action buttons

    let mut regions = Vec::new();
    if let Some(hit) = out.hit.clone() {
        regions.push(hit);
    }
    regions.extend(out.sub_hits.iter().cloned());

    let btn_rects = desc.button_rects(host_rect);
    for (idx, action) in Viewport3DToolbarAction::ALL.iter().enumerate() {
        let hit_node = action.hit_node(base);
        assert_eq!(
            Viewport3DToolbarAction::from_hit_node(base, hit_node),
            Some(*action)
        );
        let picked =
            pick(&regions, btn_rects[idx].center()).expect("toolbar button must be pickable");
        assert_eq!(picked.node, hit_node);
    }
}

#[test]
fn stats_overlay_auto_collapses_below_threshold_and_honors_override() {
    let stats = Viewport3DStatsData::new()
        .with_counts(1234, 560)
        .with_bounds_size([2.5, 1.25, 3.0])
        .with_render_scale(0.5)
        .with_projection(ProjectionMode::Orthographic);

    let desc = Viewport3DStatsOverlayDesc::new(stats)
        .with_collapse_width(VIEWPORT_3D_STATS_DEFAULT_COLLAPSE_WIDTH)
        .with_labels(Viewport3DStatsOverlayLabels::default());

    let narrow = Rect::new(0.0, 0.0, 360.0, 280.0);
    let wide = Rect::new(0.0, 0.0, 640.0, 480.0);

    assert!(!desc.is_expanded(narrow));
    assert!(desc.is_expanded(wide));

    let narrow_out = emit_viewport_3d_stats_overlay(100, narrow, &desc, ControlState::default());
    let wide_out = emit_viewport_3d_stats_overlay(100, wide, &desc, ControlState::default());
    assert!(desc.overlay_rect(narrow).width() < desc.overlay_rect(wide).width());
    assert_eq!(narrow_out.sub_hits.len(), 1);
    assert_eq!(wide_out.sub_hits.len(), 2);

    // Explicit user override expands even on narrow viewports, or collapses on wide viewports.
    let force_expanded = desc.with_expanded_override(Some(true));
    assert!(force_expanded.is_expanded(narrow));
    let force_collapsed = desc.with_expanded_override(Some(false));
    assert!(!force_collapsed.is_expanded(wide));

    let lines = desc.formatted_lines();
    assert_eq!(lines[0], "Verts: 1234");
    assert_eq!(lines[1], "Tris: 560");
    assert_eq!(lines[2], "Bounds: 2.5x1.2x3.0");
    assert_eq!(lines[3], "Scale: 0.50x");
    assert_eq!(lines[4], "Proj: Ortho");

    let toggle_id = Viewport3DStatsOverlayDesc::toggle_hit_node(100);
    assert!(Viewport3DStatsOverlayDesc::is_toggle_hit_node(
        100, toggle_id
    ));
}

#[test]
fn scale_bar_computes_1_2_5_stepped_world_lengths_in_perspective_and_orthographic() {
    for projection in [ProjectionMode::Perspective, ProjectionMode::Orthographic] {
        for distance in [0.25_f32, 1.0, 4.0, 15.0, 120.0] {
            let cam = ViewportCamera3D {
                projection,
                distance,
                fov_y_rad: 45.0_f32.to_radians(),
                ..Default::default()
            };

            let metrics =
                compute_world_scale_bar(&cam, 600.0, VIEWPORT_3D_SCALE_BAR_DEFAULT_WIDTH_PX);
            assert!(metrics.world_length > 0.0 && metrics.world_length.is_finite());
            assert!(metrics.pixel_width >= 8.0 && metrics.pixel_width.is_finite());
            assert!(metrics.label.ends_with(" m"), "label: {}", metrics.label);

            // Check that world_length is strictly 10^k * {1, 2, 5}.
            let exp = metrics.world_length.log10().floor();
            let mantissa = metrics.world_length / 10.0_f32.powf(exp);
            let is_125 = (mantissa - 1.0).abs() < 1e-3
                || (mantissa - 2.0).abs() < 1e-3
                || (mantissa - 5.0).abs() < 1e-3
                || (mantissa - 10.0).abs() < 1e-3;
            assert!(
                is_125,
                "world_length {} (mantissa {}) is not 1-2-5 stepped",
                metrics.world_length, mantissa
            );

            // Verify pixel_width matches world_length / world_per_px.
            let world_height = 2.0 * distance * (cam.fov_y_rad * 0.5).tan();
            let world_per_px = world_height / 600.0;
            let expected_px = metrics.world_length / world_per_px;
            assert!((metrics.pixel_width - expected_px).abs() < 1e-2);
        }
    }

    let cam = ViewportCamera3D::default();
    let unitless = compute_world_scale_bar_with_unit(&cam, 480.0, 96.0, "");
    assert!(!unitless.label.contains(' '));

    let sb_desc = Viewport3DScaleBarDesc::new(cam);
    let sb_out = emit_viewport_3d_scale_bar(
        300,
        Rect::new(0.0, 0.0, 640.0, 480.0),
        &sb_desc,
        ControlState::default(),
    );
    assert!(sb_out.hit.is_some());
    assert_eq!(sb_out.primitives.len(), 4);
}

#[test]
fn viewport_3d_built_in_hud_slots_rebase_payloads_and_win_hit_priority() {
    let vp_rect = Rect::new(0.0, 0.0, 800.0, 600.0);
    let cam = ViewportCamera3D::default();

    // Legacy descriptor without HUD slots still emits exactly 3 primitives + 1 hit.
    let legacy_desc = Viewport3DDesc::new(ViewportId::new(1));
    let legacy_out = emit_viewport_3d(1000, vp_rect, &legacy_desc, ControlState::default());
    assert_eq!(legacy_out.primitives.len(), 3);
    assert!(legacy_out.sub_hits.is_empty());

    // Unified descriptor with all 4 built-in HUD slots attached.
    let toolbar = Viewport3DToolbarDesc::new().with_anchor(Viewport3DHudAnchor::TopLeft);
    let stats = Viewport3DStatsOverlayDesc::new(Viewport3DStatsData::new().with_counts(512, 256))
        .with_anchor(Viewport3DHudAnchor::BottomLeft);
    let scale_bar = Viewport3DScaleBarDesc::new(cam).with_anchor(Viewport3DHudAnchor::BottomRight);
    let gizmo = OrientationGizmo3DDesc::new(cam);

    let full_desc = Viewport3DDesc::new(ViewportId::new(2))
        .with_gizmo_desc(gizmo)
        .with_toolbar(toolbar)
        .with_stats_overlay(stats)
        .with_scale_bar(scale_bar);

    let full_out = emit_viewport_3d_with_shaper(
        2000,
        vp_rect,
        &full_desc,
        ControlState::default(),
        dummy_shaper,
    );

    // All glyph payloads must have valid indices within full_out.payloads.
    for prim in &full_out.primitives {
        if matches!(
            prim.prim_type(),
            PrimType::Curve | PrimType::Image | PrimType::Glyph | PrimType::GlyphColor
        ) {
            assert!(
                (prim.extra_payload_idx as usize) < full_out.payloads.len(),
                "payload index {} out of bounds ({})",
                prim.extra_payload_idx,
                full_out.payloads.len()
            );
        }
    }

    // HitRouter must prioritize toolbar buttons, stats toggle, and scale bar over the base viewport.
    let mut regions = Vec::new();
    if let Some(hit) = full_out.hit.clone() {
        regions.push(hit);
    }
    regions.extend(full_out.sub_hits.iter().cloned());

    let tb_btn0 = toolbar.button_rects(vp_rect)[0].center();
    let picked_tb = pick(&regions, tb_btn0).expect("toolbar button hit");
    assert_eq!(
        picked_tb.node,
        Viewport3DToolbarAction::CycleShading.hit_node(2000)
    );

    let stats_toggle = stats.toggle_rect(vp_rect).center();
    let picked_stats = pick(&regions, stats_toggle).expect("stats toggle hit");
    assert_eq!(
        picked_stats.node,
        Viewport3DStatsOverlayDesc::toggle_hit_node(2000)
    );

    let sb_center = scale_bar.scale_bar_rect(vp_rect).center();
    let picked_sb = pick(&regions, sb_center).expect("scale bar hit");
    assert_ne!(picked_sb.node, 2000);

    // Center of viewport still hits the base viewport node.
    let picked_vp = pick(&regions, vp_rect.center()).expect("viewport base hit");
    assert_eq!(picked_vp.node, 2000);
}

#[test]
fn stats_overlay_extra_rows_grow_card_height_and_render_lines() {
    let host = Rect::new(0.0, 0.0, 640.0, 480.0);
    let base_desc =
        Viewport3DStatsOverlayDesc::new(Viewport3DStatsData::new().with_counts(2048, 1024));
    let base_height = base_desc.overlay_rect(host).height();
    assert!((base_height - 108.0).abs() < 1e-4);
    assert_eq!(base_desc.all_formatted_lines().len(), 5);

    let extra = [("Materials", "4"), ("Anim", "24 fps")];
    let ext_desc = base_desc.with_extra_rows(&extra);
    let ext_height = ext_desc.overlay_rect(host).height();
    assert!(
        (ext_height - (base_height + 2.0 * 15.0)).abs() < 1e-4,
        "expected expanded height {}, got {}",
        base_height + 30.0,
        ext_height
    );

    let lines = ext_desc.all_formatted_lines();
    assert_eq!(lines.len(), 7);
    assert_eq!(lines[5], "Materials: 4");
    assert_eq!(lines[6], "Anim: 24 fps");

    let mut shaped_texts = Vec::new();
    let _out = unbound_widgets::emit_viewport_3d_stats_overlay_with_shaper(
        500,
        host,
        &ext_desc,
        ControlState::default(),
        |text, _origin, _size| {
            shaped_texts.push(text.to_owned());
            Vec::new()
        },
    );
    assert!(
        shaped_texts.iter().any(|t| t == "Materials: 4"),
        "missing Materials row in shaped texts: {shaped_texts:?}"
    );
    assert!(
        shaped_texts.iter().any(|t| t == "Anim: 24 fps"),
        "missing Anim row in shaped texts: {shaped_texts:?}"
    );
}
