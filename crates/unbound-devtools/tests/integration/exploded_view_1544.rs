//! Issue #1544 验收测试：爆炸视图双通道 3D/2D 高亮拆分与双胶囊 2D 悬浮 HUD。

use unbound_devtools::{
    BoxModelMetrics, DEVTOOLS_KEY_BASE, DevToolsNodeItem, DevToolsSelectedDetail, DevToolsSnapshot,
    DevToolsState, EXPLODED_HUD_BOTTOM_HEIGHT, EXPLODED_HUD_TOP_HEIGHT, EXPLODED_HUD_Z_BASE,
    EXPLODED_HUD_Z_MAX, ExplodedCameraPreset, ExplodedGroupingMode, ExplodedHighlightProjection,
    ExplodedHudControl, ExplodedHudState, ExplodedProjectionMode, ExplodedZBand,
    decode_exploded_hud_key, emit_devtools_exploded_highlight_overlay,
    emit_devtools_highlight_overlay, emit_exploded_hud, is_exploded_hud_key,
    project_exploded_box_screen_aabb, z_spacing_from_slider_x,
};
use unbound_gpu::data::PrimFlags;
use unbound_input::DEBUG_LAYER;
use unbound_math::{Rect, Vec2};
use unbound_widgets::scroll::ScrollPersistence;

fn make_node(
    key: u64,
    tag: &str,
    label: &str,
    rect: Rect,
    exploded_layer: u16,
    z_band: ExplodedZBand,
) -> DevToolsNodeItem {
    DevToolsNodeItem {
        key,
        parent_key: None,
        depth: exploded_layer,
        has_children: false,
        tag: tag.to_owned(),
        label: label.to_owned(),
        semantic_id: None,
        display_name: Some(label.to_owned()),
        tree_path: format!("Root > {label}"),
        world_rect: rect,
        clip_rect: None,
        primitive_count: 2,
        has_violation: false,
        is_hidden: false,
        is_portal: z_band != ExplodedZBand::Flow,
        exploded_layer,
        z_band,
    }
}

fn make_selected(
    key: u64,
    tag: &str,
    label: &str,
    rect: Rect,
    exploded_layer: u16,
    z_band: ExplodedZBand,
) -> DevToolsSelectedDetail {
    DevToolsSelectedDetail {
        key,
        tag: tag.to_owned(),
        label: label.to_owned(),
        semantic_id: Some(format!("{label}Id")),
        i18n_key: None,
        display_name: Some(label.to_owned()),
        tree_path: format!("Root > {label}"),
        source_loc: "crates/unbound-app/src/demo.rs:42:5".to_owned(),
        box_model: BoxModelMetrics::from_border_rect(
            rect,
            [6.0, 6.0, 6.0, 6.0],
            [2.0, 2.0, 2.0, 2.0],
            [4.0, 8.0, 4.0, 8.0],
        ),
        clip_rect: None,
        style_groups: Vec::new(),
        a11y: None,
        missing_a11y_reason: None,
        primitive_count: 3,
        exploded_layer,
        z_band,
    }
}

/// 验证高亮输出正确拆分为 `world_space_highlights`（无命中区、Selected + Hover 双目标同显）
/// 与 `screen_space_labels`（2D 屏幕外接框顶/底边锚定并展示 `L{layer} · {ZBand}`）。
#[test]
fn exploded_highlight_splits_dual_target_world_and_projected_2d_label() {
    let vp = Rect::new(200.0, 0.0, 1000.0, 700.0);
    let sel_rect = Rect::new(100.0, 220.0, 160.0, 44.0);
    let hov_rect = Rect::new(340.0, 280.0, 180.0, 60.0);

    let snapshot = DevToolsSnapshot {
        viewport: Vec2::new(1200.0, 700.0),
        nodes: vec![
            make_node(10, "Card", "PrimaryCard", sel_rect, 2, ExplodedZBand::Flow),
            make_node(20, "Menu", "ActionMenu", hov_rect, 7, ExplodedZBand::Popup),
        ],
        selected: Some(make_selected(
            10,
            "Card",
            "PrimaryCard",
            sel_rect,
            2,
            ExplodedZBand::Flow,
        )),
        hovered_node_key: Some(20),
        ..DevToolsSnapshot::default()
    };
    let state = DevToolsState::default();

    // 构造带 Z 轴斜切偏移的投影矩阵，验证 3D 盒模型四角经 view_proj 投影产生真实偏移。
    let mut proj = ExplodedHighlightProjection::identity_for_viewport(vp, 24.0);
    proj.view_proj[2][0] = 0.001; // 每单位 Z 沿 NDC X 右移
    proj.view_proj[2][1] = -0.0005; // 每单位 Z 沿 NDC Y 上移

    let out = emit_devtools_exploded_highlight_overlay(&snapshot, &state, &proj);

    // 1. world_space_highlights 必须零命中区、prim_layers 与 primitives 严格一一对应，且双目标分层同显。
    assert!(out.world_space_highlights.output.hit.is_none());
    assert!(out.world_space_highlights.output.sub_hits.is_empty());
    assert_eq!(
        out.world_space_highlights.output.primitives.len(),
        out.world_space_highlights.prim_layers.len()
    );
    assert!(out.world_space_highlights.z_epsilon > 0.0);
    assert!(
        out.world_space_highlights.prim_layers.contains(&2),
        "Selected target layer L2 must remain in 3D highlight batch"
    );
    assert!(
        out.world_space_highlights.prim_layers.contains(&7),
        "Hover target layer L7 must coexist with Selected in 3D highlight batch"
    );

    // 2. screen_space_labels 必须零命中区，单焦点优先 Hover，文本含 L7 · Popup 且顶边锚定于投影 AABB 之上。
    assert!(out.screen_space_labels.hit.is_none());
    assert!(out.screen_space_labels.sub_hits.is_empty());
    assert_eq!(
        out.screen_space_labels.primitives.len(),
        1,
        "Headless single-focus 2D callout must emit exactly 1 background plate"
    );
    let label = out
        .label_text
        .as_deref()
        .expect("2D callout text must be generated");
    assert!(
        label.contains("L7 · Popup"),
        "2D callout text must contain L{{layer}} · {{ZBand}}, got: {label}"
    );
    let aabb = out
        .projected_label_anchor
        .expect("Projected 2D screen AABB must be returned");
    let expected_aabb = project_exploded_box_screen_aabb(hov_rect, 7, &proj).unwrap();
    assert!((aabb.origin.x - expected_aabb.origin.x).abs() < 1e-3);
    assert!((aabb.origin.y - expected_aabb.origin.y).abs() < 1e-3);
    // 浮标底板位于投影 AABB 顶边上方（未触顶），且严格位于 host_content_vp 内部。
    let tip_prim = &out.screen_space_labels.primitives[0];
    assert!(tip_prim.local_pos[1] < aabb.origin.y);
    assert!(tip_prim.local_pos[0] >= vp.origin.x);
    assert!(tip_prim.local_pos[0] + tip_prim.size[0] <= vp.max().x);

    // 3. 当目标贴近视口顶边时，2D 浮标应自动翻转锚定到投影 AABB 底边之下。
    let top_rect = Rect::new(120.0, 2.0, 140.0, 30.0);
    let mut top_snap = snapshot.clone();
    top_snap.hovered_node_key = None;
    top_snap.selected = Some(make_selected(
        10,
        "Card",
        "TopCard",
        top_rect,
        2,
        ExplodedZBand::Flow,
    ));
    let id_proj = ExplodedHighlightProjection::identity_for_viewport(vp, 24.0);
    let top_out = emit_devtools_exploded_highlight_overlay(&top_snap, &state, &id_proj);
    let top_label = top_out.label_text.as_deref().unwrap();
    assert!(top_label.contains("L2 · Flow"));
    let top_aabb = top_out.projected_label_anchor.unwrap();
    let flipped_tip = &top_out.screen_space_labels.primitives[0];
    assert!(
        flipped_tip.local_pos[1] >= top_aabb.max().y,
        "Top-clamped 2D callout must flip below projected AABB bottom edge"
    );

    // 4. 常规 2D 高亮入口保持零回归。
    let legacy_2d = emit_devtools_highlight_overlay(&snapshot, &state);
    assert!(legacy_2d.hit.is_none());
    assert!(legacy_2d.sub_hits.is_empty());
    assert!(!legacy_2d.primitives.is_empty());
}

/// 验证 Selected 与 Hover 指向同一节点时合并绘制，不重复叠加 Selected 稳定框。
#[test]
fn exploded_highlight_merges_when_selected_equals_hovered() {
    let vp = Rect::new(0.0, 0.0, 1280.0, 720.0);
    let rect = Rect::new(200.0, 200.0, 160.0, 48.0);
    let selected = make_selected(10, "Button", "Apply", rect, 3, ExplodedZBand::WindowOverlay);
    let snapshot_same = DevToolsSnapshot {
        viewport: Vec2::new(1280.0, 720.0),
        nodes: vec![make_node(
            10,
            "Button",
            "Apply",
            rect,
            3,
            ExplodedZBand::WindowOverlay,
        )],
        selected: Some(selected.clone()),
        hovered_node_key: Some(10),
        ..DevToolsSnapshot::default()
    };
    let snapshot_only_sel = DevToolsSnapshot {
        hovered_node_key: None,
        ..snapshot_same.clone()
    };
    let state = DevToolsState::default();
    let proj = ExplodedHighlightProjection::identity_for_viewport(vp, 20.0);

    let out_same = emit_devtools_exploded_highlight_overlay(&snapshot_same, &state, &proj);
    let out_only = emit_devtools_exploded_highlight_overlay(&snapshot_only_sel, &state, &proj);
    assert_eq!(
        out_same.world_space_highlights.output.primitives.len(),
        out_only.world_space_highlights.output.primitives.len(),
        "Identical Selected and Hover target must merge into one draw"
    );
    assert!(
        out_same
            .label_text
            .as_deref()
            .unwrap()
            .contains("L3 · WindowOverlay")
    );
}

/// 验证顶/底双胶囊 HUD 全部使用 `DEBUG_LAYER`、独立 `EXPLODED_HUD_KEY_BASE`、
/// `Z = 65_150..=65_199`，并在宽屏与 `< 720px` 窄屏下分别正确展开与收拢溢出菜单。
#[test]
fn exploded_hud_wide_and_narrow_layout_keys_layer_and_z_range() {
    let wide_vp = Rect::new(0.0, 0.0, 1280.0, 720.0);
    let mut state = ExplodedHudState {
        layer_count: 18,
        z_spacing: 24.0,
        projection: ExplodedProjectionMode::Perspective,
        active_preset: Some(ExplodedCameraPreset::Iso),
        grouping: ExplodedGroupingMode::TreeDepth,
        frozen: true,
        filter_menu_open: true,
        ..ExplodedHudState::default()
    };

    let wide = emit_exploded_hud(wide_vp, &state);
    assert!(!wide.layout.is_narrow);
    assert!(wide.layout.show_hint);
    assert!((wide.layout.top_capsule_rect.size.y - EXPLODED_HUD_TOP_HEIGHT).abs() < 1e-3);
    assert!((wide.layout.bottom_capsule_rect.size.y - EXPLODED_HUD_BOTTOM_HEIGHT).abs() < 1e-3);
    assert!(wide.layout.filter_menu_rect.is_some());
    assert!(wide.layout.overflow_menu_rect.is_none());

    // 校验宽屏所有图元 Z 严格在 65_150..=65_199，所有热区在 DEBUG_LAYER + EXPLODED_HUD_KEY_BASE。
    assert!(!wide.output.primitives.is_empty());
    for prim in &wide.output.primitives {
        let z = prim.depth_u16();
        assert!(
            (EXPLODED_HUD_Z_BASE..=EXPLODED_HUD_Z_MAX).contains(&z),
            "HUD primitive depth {z} out of 65_150..=65_199"
        );
    }
    let wide_controls: Vec<ExplodedHudControl> = wide
        .output
        .sub_hits
        .iter()
        .map(|hit| {
            assert_eq!(hit.layer, DEBUG_LAYER);
            assert!(is_exploded_hud_key(hit.node));
            assert!(
                (u32::from(EXPLODED_HUD_Z_BASE)..=u32::from(EXPLODED_HUD_Z_MAX)).contains(&hit.z),
                "HUD hit region depth {} out of 65_150..=65_199",
                hit.z
            );
            decode_exploded_hud_key(hit.node).expect("All HUD hit region keys must be decodable")
        })
        .collect();

    for expected in [
        ExplodedHudControl::ZSpacingSlider,
        ExplodedHudControl::ToggleProjection,
        ExplodedHudControl::PresetIso,
        ExplodedHudControl::PresetTop,
        ExplodedHudControl::PresetSide,
        ExplodedHudControl::Reset,
        ExplodedHudControl::Close,
        ExplodedHudControl::TogglePick,
        ExplodedHudControl::ToggleLockCamera,
        ExplodedHudControl::ToggleGrouping,
        ExplodedHudControl::ToggleFreeze,
        ExplodedHudControl::ToggleFilterMenu,
        ExplodedHudControl::ToggleSolo,
        ExplodedHudControl::LayerMinDec,
        ExplodedHudControl::LayerMinInc,
        ExplodedHudControl::LayerMaxDec,
        ExplodedHudControl::LayerMaxInc,
        ExplodedHudControl::ToggleLayerWireframe,
        ExplodedHudControl::ToggleHideShadows,
        ExplodedHudControl::ToggleFreezeViewport,
    ] {
        assert!(
            wide_controls.contains(&expected),
            "Missing control {expected:?} when wide viewport filter menu is open"
        );
    }
    assert!(!wide_controls.contains(&ExplodedHudControl::ToggleOverflowMenu));
    assert_eq!(decode_exploded_hud_key(DEVTOOLS_KEY_BASE | 1), None);

    // 窄屏（< 720px）：自动收拢次要开关至溢出菜单。
    let narrow_vp = Rect::new(0.0, 0.0, 640.0, 720.0);
    state.filter_menu_open = false;
    state.overflow_menu_open = false;
    let narrow_closed = emit_exploded_hud(narrow_vp, &state);
    assert!(narrow_closed.layout.is_narrow);
    assert!(!narrow_closed.layout.show_hint);
    assert!(narrow_closed.layout.overflow_menu_rect.is_none());
    let closed_ctrls: Vec<_> = narrow_closed
        .output
        .sub_hits
        .iter()
        .filter_map(|h| decode_exploded_hud_key(h.node))
        .collect();
    assert!(closed_ctrls.contains(&ExplodedHudControl::ToggleOverflowMenu));
    assert!(!closed_ctrls.contains(&ExplodedHudControl::ToggleProjection));
    assert!(!closed_ctrls.contains(&ExplodedHudControl::ToggleFreeze));

    // 打开窄屏溢出菜单后，被收拢的次要开关应全部出现在弹出菜单中且位于合法 Z/Layer。
    state.overflow_menu_open = true;
    let narrow_open = emit_exploded_hud(narrow_vp, &state);
    assert!(narrow_open.layout.overflow_menu_rect.is_some());
    let open_ctrls: Vec<_> = narrow_open
        .output
        .sub_hits
        .iter()
        .map(|h| {
            assert_eq!(h.layer, DEBUG_LAYER);
            assert!(is_exploded_hud_key(h.node));
            assert!(
                (u32::from(EXPLODED_HUD_Z_BASE)..=u32::from(EXPLODED_HUD_Z_MAX)).contains(&h.z)
            );
            decode_exploded_hud_key(h.node).unwrap()
        })
        .collect();
    for collapsed in [
        ExplodedHudControl::ToggleProjection,
        ExplodedHudControl::PresetIso,
        ExplodedHudControl::PresetTop,
        ExplodedHudControl::PresetSide,
        ExplodedHudControl::ToggleGrouping,
        ExplodedHudControl::ToggleFreeze,
    ] {
        assert!(
            open_ctrls.contains(&collapsed),
            "Narrow viewport overflow menu must contain collapsed control {collapsed:?}"
        );
    }

    // 校验滑块步进：默认 1.0px，Shift 精细 0.5px。
    let track = wide.layout.z_slider_track_rect;
    assert!((z_spacing_from_slider_x(track, track.origin.x, false) - 0.0).abs() < 1e-4);
    assert!((z_spacing_from_slider_x(track, track.max().x, false) - 96.0).abs() < 1e-4);
    let mid_x = track.origin.x + track.size.x * (12.5 / 96.0);
    assert!((z_spacing_from_slider_x(track, mid_x, true) - 12.5).abs() < 1e-4);
}

/// 验证 HUD 胶囊条、`FROZEN` 徽章与弹出菜单零硬编码 RGB（全走语义 Token）
/// 且任何滚动容器显式声明 `ScrollPersistence::Ephemeral`（ADR-0062）。
#[test]
fn exploded_hud_uses_only_semantic_tokens_and_ephemeral_scroll_persistence() {
    let narrow_vp = Rect::new(0.0, 0.0, 640.0, 720.0);
    let state = ExplodedHudState {
        layer_count: 12,
        z_spacing: 32.0,
        frozen: true,
        pick_mode: true,
        lock_camera: true,
        solo_layer: Some(4),
        layer_wireframe: true,
        hide_shadows: true,
        freeze_custom_viewports: true,
        filter_menu_open: true,
        overflow_menu_open: true,
        ..ExplodedHudState::default()
    };

    let hud = emit_exploded_hud(narrow_vp, &state);
    assert!(!hud.output.primitives.is_empty());

    let forbidden_rgba_flags =
        PrimFlags::DIRECT_RGBA_FILL.bits() | PrimFlags::DIRECT_RGBA_BORDER.bits();
    for prim in &hud.output.primitives {
        let flags = (prim.prim_type_and_flags >> 16) & 0xFFFF;
        assert_eq!(
            flags & u32::from(forbidden_rgba_flags),
            0,
            "HUD primitives must not use DIRECT_RGBA_FILL / DIRECT_RGBA_BORDER"
        );
    }

    assert_eq!(
        hud.output.scroll_areas.len(),
        2,
        "Opening filter and overflow menus must register 2 scroll containers"
    );
    for area in &hud.output.scroll_areas {
        assert_eq!(area.layer, DEBUG_LAYER);
        assert_eq!(
            area.persistence,
            ScrollPersistence::Ephemeral,
            "HUD popup scroll containers must declare ScrollPersistence::Ephemeral (ADR-0062)"
        );
        assert!(is_exploded_hud_key(area.id));
    }
}

/// 验证爆炸视图顶/底胶囊与过滤/溢出菜单均经由官方 `SurfaceChrome::overlay` 与
/// `OverlayElevationTier`（`Island` / `Menu`）解析，且不再发射手写 `Token::SURFACE_RAISED` 外壳。
#[test]
fn exploded_hud_surfaces_follow_official_overlay_chrome_and_elevation_tiers() {
    use unbound_theme::{ThemeKind, Token};
    use unbound_widgets::surface_chrome::{OverlayElevationTier, SurfaceContext, SurfaceStyle};

    let narrow_vp = Rect::new(0.0, 0.0, 640.0, 720.0);
    let state = ExplodedHudState {
        layer_count: 8,
        z_spacing: 24.0,
        filter_menu_open: true,
        overflow_menu_open: true,
        ..ExplodedHudState::default()
    };

    for (theme, style, expected_token, expected_opacity) in [
        (
            ThemeKind::Dark,
            SurfaceStyle::Acrylic,
            Token::ACRYLIC_FALLBACK,
            1.0_f32,
        ),
        (
            ThemeKind::Light,
            SurfaceStyle::Acrylic,
            Token::ACRYLIC_FALLBACK,
            1.0_f32,
        ),
        (
            ThemeKind::Dark,
            SurfaceStyle::Translucent,
            Token::ACRYLIC_FALLBACK,
            0.82_f32,
        ),
        (
            ThemeKind::Dark,
            SurfaceStyle::Solid,
            Token::ACRYLIC_FALLBACK,
            1.0_f32,
        ),
        (
            ThemeKind::HighContrast,
            SurfaceStyle::Acrylic,
            Token::ACRYLIC_FALLBACK,
            1.0_f32,
        ),
    ] {
        let ctx = SurfaceContext {
            theme,
            style,
            system_transparency_enabled: true,
            ..SurfaceContext::default()
        };
        let hud = unbound_devtools::emit_exploded_hud_with_surface_context(narrow_vp, &state, ctx);
        let top_rect = hud.layout.top_capsule_rect;
        let bottom_rect = hud.layout.bottom_capsule_rect;
        let filter_rect = hud.layout.filter_menu_rect.expect("filter menu open");
        let overflow_rect = hud.layout.overflow_menu_rect.expect("overflow menu open");

        for (label, rect, tier) in [
            ("top_capsule", top_rect, OverlayElevationTier::Island),
            ("bottom_capsule", bottom_rect, OverlayElevationTier::Island),
            ("filter_menu", filter_rect, OverlayElevationTier::Menu),
            ("overflow_menu", overflow_rect, OverlayElevationTier::Menu),
        ] {
            let bg = hud
                .output
                .primitives
                .iter()
                .find(|p| {
                    (p.local_pos[0] - rect.origin.x).abs() < 0.5
                        && (p.local_pos[1] - rect.origin.y).abs() < 0.5
                        && (p.size[0] - rect.size.x).abs() < 0.5
                        && (p.size[1] - rect.size.y).abs() < 0.5
                })
                .unwrap_or_else(|| panic!("missing {label} overlay surface primitive"));
            assert_eq!(
                bg.fill_token_or_uv,
                u32::from(expected_token.raw()),
                "{label} must follow SurfaceChrome::overlay under {theme:?}/{style:?}"
            );
            assert!(
                (bg.opacity() - expected_opacity).abs() < 0.01,
                "{label} opacity mismatch under {theme:?}/{style:?}: {}",
                bg.opacity()
            );
            assert!(
                (bg.shadow_blur() - tier.shadow_radius()).abs() < 0.5,
                "{label} shadow_blur {} must match {tier:?} ({})",
                bg.shadow_blur(),
                tier.shadow_radius()
            );
        }
    }
}
