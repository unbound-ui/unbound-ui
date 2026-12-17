//! ADR-0060 统一浮层通道（`OverlaySurface`）与五段式 `ZBand` 不变量守卫测试。

use unbound_abi::{PORTAL_Z_BASE, ZBand};
use unbound_gpu::data::{CLIP_NONE, GpuClipNode, GpuPrimitiveInstance, GpuTransform};
use unbound_input::{HitRegion, PORTAL_LAYER};
use unbound_math::{Affine2, Rect, Vec2};
use unbound_theme::Token;
use unbound_widgets::address_bar::{
    AddressBarDesc, AddressBarState, AddressBarTextVisual, BreadcrumbDropdownAnchor,
    BreadcrumbDropdownItem, address_bar_breadcrumb_dropdown_overlay_key,
    address_bar_dropdown_overlay_key, address_bar_owns_node,
    compute_layout as compute_address_bar_layout, emit_address_bar_dropdown_text_overlay,
    emit_address_bar_with_dropdown,
};
use unbound_widgets::alert_dialog::{AlertDialogDesc, emit_alert_dialog};
use unbound_widgets::combobox::{ComboItem, ComboboxDesc, ComboboxState, emit_combobox_popup};
use unbound_widgets::hover_card::{HoverCardDesc, emit_hover_card};
use unbound_widgets::preset_number_input::{
    NumberPreset, PresetNumberInputDesc, emit_preset_number_popup,
};
use unbound_widgets::toolbar::{
    ToolbarDesc, ToolbarItem, ToolbarState, ToolbarTokens, emit_toolbar_overflow_menu,
};
use unbound_widgets::{ControlState, OverlaySurface, SceneCollector, WidgetOutput};

#[test]
fn z_band_partitions_are_strictly_ordered_and_disjoint() {
    assert_eq!(ZBand::WINDOW_OVERLAY_BASE, PORTAL_Z_BASE as u16);
    assert_eq!(ZBand::WINDOW_OVERLAY_BASE, 1_000);
    assert_eq!(ZBand::WINDOW_OVERLAY_MAX, 9_999);
    assert_eq!(ZBand::POPUP_BASE, 10_000);
    assert_eq!(ZBand::POPUP_MAX, 49_999);
    assert_eq!(ZBand::MODAL_BASE, 50_000);
    assert_eq!(ZBand::MODAL_MAX, 59_999);
    assert_eq!(ZBand::TOP_MOST_BASE, 60_000);
    assert_eq!(ZBand::TOP_MOST_MAX, 64_999);
    const {
        assert!(ZBand::FLOW_MAX < ZBand::WINDOW_OVERLAY_BASE);
        assert!(ZBand::WINDOW_OVERLAY_MAX < ZBand::POPUP_BASE);
        assert!(ZBand::POPUP_MAX < ZBand::MODAL_BASE);
        assert!(ZBand::MODAL_MAX < ZBand::TOP_MOST_BASE);
    }

    assert_eq!(ZBand::classify(0), ZBand::Flow);
    assert_eq!(ZBand::classify(450), ZBand::Flow);
    assert_eq!(ZBand::classify(703), ZBand::Flow);
    assert_eq!(ZBand::classify(999), ZBand::Flow);
    assert_eq!(ZBand::classify(1_000), ZBand::WindowOverlay);
    assert_eq!(ZBand::classify(1_999), ZBand::WindowOverlay);
    assert_eq!(ZBand::classify(2_000), ZBand::WindowOverlay);
    assert_eq!(ZBand::classify(9_999), ZBand::WindowOverlay);
    assert_eq!(ZBand::classify(10_000), ZBand::Popup);
    assert_eq!(ZBand::classify(49_999), ZBand::Popup);
    assert_eq!(ZBand::classify(50_000), ZBand::Modal);
    assert_eq!(ZBand::classify(59_999), ZBand::Modal);
    assert_eq!(ZBand::classify(60_000), ZBand::TopMost);
    assert_eq!(ZBand::classify(64_999), ZBand::TopMost);
    assert!(ZBand::is_flow(703));
    assert!(!ZBand::is_portal(703));
    assert!(ZBand::is_portal(1_000));
    assert!(ZBand::is_portal(2_000));
    assert!(ZBand::is_portal(10_000));
}

#[test]
fn overlay_surface_escapes_clip_elevates_z_portal_hit_opacity_transform_and_backdrop() {
    let mut collector = SceneCollector::new(1);
    let tiny_ancestor_clip = Rect::new(0.0, 0.0, 40.0, 20.0);
    collector.push_clip(
        GpuClipNode::from_aabb([0.0, 0.0, 40.0, 20.0]),
        tiny_ancestor_clip,
    );
    collector.push_transform(GpuTransform::from_affine(Affine2::translation(Vec2::new(
        15.0, 25.0,
    ))));
    collector.push_opacity(0.5);

    let overlay_key = 0xDEAD_BEEF;
    let popup_rect = Rect::new(10.0, 30.0, 180.0, 120.0);
    let mut ov = OverlaySurface::menu(overlay_key, popup_rect);
    ov.primitives.push(GpuPrimitiveInstance {
        local_pos: [10.0, 30.0],
        size: [180.0, 120.0],
        z_and_opacity: GpuPrimitiveInstance::pack_z_opacity(0, 1.0),
        clip_idx: CLIP_NONE,
        fill_token_or_uv: u32::from(Token::OVERLAY_BG.raw()),
        ..Default::default()
    });
    ov.hits.push(HitRegion::new(9001, 0, 1, popup_rect));
    ov.backdrop = unbound_widgets::SurfaceChrome::overlay(popup_rect, 0)
        .with_node(overlay_key)
        .resolve(unbound_widgets::SurfaceContext::default())
        .backdrop;

    let mut out = WidgetOutput::default();
    out.overlays.push(ov);
    collector.push(42, out);

    // 二次发射同键文本层，必须复用相同基准 Z。
    let mut text_ov = OverlaySurface::menu(overlay_key, popup_rect);
    text_ov.primitives.push(GpuPrimitiveInstance {
        local_pos: [20.0, 40.0],
        size: [80.0, 16.0],
        z_and_opacity: GpuPrimitiveInstance::pack_z_opacity(2, 1.0),
        clip_idx: CLIP_NONE,
        ..Default::default()
    });
    let mut text_out = WidgetOutput::default();
    text_out.overlays.push(text_ov);
    collector.push(43, text_out);

    collector.pop_opacity();
    collector.pop_transform();
    collector.pop_clip();

    assert_eq!(collector.primitives.len(), 2);
    let bg = collector.primitives[0];
    let txt = collector.primitives[1];
    assert!(
        bg.depth_u16() >= ZBand::POPUP_BASE,
        "overlay background must land in Popup band, got {}",
        bg.depth_u16()
    );
    assert_eq!(
        txt.depth_u16(),
        bg.depth_u16() + 2,
        "shared overlay_key must reuse identical base Z"
    );
    // 屏幕空间平移生效且不绑定父级 transform_idx（避免缩放扭曲）
    assert_eq!(bg.transform_idx, 0);
    assert!((bg.local_pos[0] - 25.0).abs() < 1e-3);
    assert!((bg.local_pos[1] - 55.0).abs() < 1e-3);
    // 继承祖先不透明度
    assert!((bg.opacity() - 0.5).abs() < 0.02);
    // 裁剪逃逸：不能落回 tiny_ancestor_clip（index 0）
    assert_ne!(bg.clip_idx, 0);
    assert_ne!(bg.clip_idx, CLIP_NONE);
    let self_clip = collector.clips[bg.clip_idx as usize];
    assert!(
        (self_clip.aabb_clip[2] - 205.0).abs() < 1e-3,
        "self clip must cover full translated popup width"
    );
    // 命中层强制抬升至 PORTAL_LAYER 且保留完整弹窗矩形
    assert_eq!(collector.regions.len(), 1);
    let hit = &collector.regions[0];
    assert_eq!(hit.layer, PORTAL_LAYER);
    assert!(hit.z >= u32::from(ZBand::POPUP_BASE));
    assert!((hit.bounds.width() - 180.0).abs() < 1e-3);
    // 背板切分点同步
    assert_eq!(collector.backdrops.len(), 1);
    assert_eq!(collector.backdrops[0].z, bg.depth_u16());
}

#[test]
fn address_bar_dropdowns_emit_in_popup_band_and_flip_at_viewport_bottom() {
    let viewport = Rect::new(0.0, 0.0, 800.0, 600.0);
    let desc = AddressBarDesc::new(
        Rect::new(20.0, 550.0, 500.0, 32.0),
        vec!["This PC".into(), "Downloads".into()],
    )
    .with_breadcrumb_dropdown_items(vec![
        BreadcrumbDropdownItem::new("Desktop", "Desktop"),
        BreadcrumbDropdownItem::new("Downloads", "Downloads"),
        BreadcrumbDropdownItem::new("Documents", "Documents"),
    ])
    .with_viewport(viewport);

    let mut state = AddressBarState::new();
    state.breadcrumb_dropdown_anchor = Some(BreadcrumbDropdownAnchor::Root);

    // 贴近窗口底部时自动向上翻转，确保不掉出视口
    let layout = compute_address_bar_layout(&desc);
    let bdd = layout
        .compute_breadcrumb_dropdown_layout(
            &desc,
            state.breadcrumb_dropdown_anchor,
            state.breadcrumb_dropdown_scroll,
            state.editing,
        )
        .expect("breadcrumb dropdown layout");
    assert!(
        bdd.popup_rect.max().y <= viewport.max().y + 1e-3,
        "flipped dropdown must stay within viewport bottom: {:?}",
        bdd.popup_rect
    );
    assert!(
        bdd.popup_rect.origin.y < desc.rect.origin.y,
        "dropdown near viewport bottom must flip above address bar"
    );

    // 归属判定兼容浮层底板键
    assert!(address_bar_owns_node(
        100,
        address_bar_breadcrumb_dropdown_overlay_key(100),
        &desc,
        &state
    ));

    // 通过 SceneCollector 收集后，浮层图元 Z 严格高于 Button (703) 与 Image (690)
    let mut collector = SceneCollector::new(1);
    collector.push_clip(
        GpuClipNode::from_aabb([20.0, 550.0, 520.0, 582.0]),
        desc.rect,
    );
    let out = emit_address_bar_with_dropdown(
        100,
        &desc,
        &state,
        ControlState::default(),
        &[],
        &[],
        &[],
        &AddressBarTextVisual::default(),
    );
    assert_eq!(out.overlays.len(), 1);
    collector.push(100, out);

    let dummy_glyph = unbound_text::GlyphQuad {
        rect: Rect::new(
            bdd.popup_rect.origin.x + 8.0,
            bdd.popup_rect.origin.y + 6.0,
            40.0,
            14.0,
        ),
        uv: [0.0, 0.0, 1.0, 1.0],
        layer: 0,
        color: false,
        msdf: false,
        phase: 0,
    };
    let text_out = emit_address_bar_dropdown_text_overlay(
        address_bar_breadcrumb_dropdown_overlay_key(100),
        bdd.popup_rect,
        &[dummy_glyph],
        false,
    );
    collector.push(101, text_out);
    collector.pop_clip();

    let popup_prims: Vec<_> = collector
        .primitives
        .iter()
        .filter(|p| p.depth_u16() >= ZBand::POPUP_BASE)
        .collect();
    assert!(
        popup_prims.len() >= 5,
        "expected panel + 3 rows + text glyph in Popup band, got {}",
        popup_prims.len()
    );
    assert!(
        collector
            .regions
            .iter()
            .any(|h| h.layer == PORTAL_LAYER && h.z >= u32::from(ZBand::POPUP_BASE)),
        "dropdown hits must be elevated to PORTAL_LAYER"
    );

    // 历史下拉浮层键同样纳入归属判定
    let mut hist_state = AddressBarState::new();
    hist_state.dropdown_open = true;
    assert!(address_bar_owns_node(
        100,
        address_bar_dropdown_overlay_key(100),
        &desc,
        &hist_state
    ));
}

#[test]
fn all_migrated_popup_widgets_emit_above_flow_band_and_escape_ancestor_clip() {
    let viewport = Rect::new(0.0, 0.0, 800.0, 600.0);
    let mut collector = SceneCollector::new(1);
    collector.push_clip(
        GpuClipNode::from_aabb([0.0, 0.0, 10.0, 10.0]),
        Rect::new(0.0, 0.0, 10.0, 10.0),
    );

    // 1. Toolbar overflow menu
    let tb_desc = ToolbarDesc::new(
        Rect::new(0.0, 0.0, 120.0, 36.0),
        vec![
            ToolbarItem::button(11, "Cut"),
            ToolbarItem::button(12, "Copy"),
            ToolbarItem::button(13, "Paste"),
            ToolbarItem::button(14, "Delete"),
            ToolbarItem::button(15, "Properties"),
        ],
    );
    let tb_layout = tb_desc.layout();
    let mut tb_state = ToolbarState::new();
    tb_state.overflow_open = true;
    let tb_out =
        emit_toolbar_overflow_menu(&tb_desc, &tb_layout, &tb_state, ToolbarTokens::standard());
    assert_eq!(tb_out.overlays.len(), 1);
    collector.push(200, tb_out);

    // 2. Combobox popup
    let cb_desc = ComboboxDesc::new(
        Rect::new(0.0, 40.0, 180.0, 32.0),
        vec![ComboItem::new("png", "PNG"), ComboItem::new("jpg", "JPEG")],
    );
    let mut cb_state = ComboboxState::new(&cb_desc);
    cb_state.open(&cb_desc);
    let cb_out = emit_combobox_popup(
        &cb_desc,
        &cb_state,
        Rect::new(0.0, 76.0, 180.0, 72.0),
        None,
        &mut [],
    );
    assert_eq!(cb_out.overlays.len(), 1);
    collector.push(201, cb_out);

    // 3. PresetNumberInput popup
    let pni_desc = PresetNumberInputDesc::new(
        Rect::new(0.0, 120.0, 140.0, 30.0),
        0.0,
        200.0,
        vec![
            NumberPreset::new("50%", 50.0),
            NumberPreset::new("100%", 100.0),
        ],
    );
    let pni_out = emit_preset_number_popup(202, &pni_desc, viewport, ControlState::default(), &[]);
    assert_eq!(pni_out.overlays.len(), 1);
    collector.push(202, pni_out);

    // 4. HoverCard
    let hc_desc = HoverCardDesc::new(
        Rect::new(100.0, 100.0, 80.0, 28.0),
        viewport,
        Vec2::new(220.0, 90.0),
    );
    let (hc_out, _) = emit_hover_card(203, 1, &hc_desc, &[], ControlState::default());
    assert_eq!(hc_out.overlays.len(), 1);
    collector.push(203, hc_out);

    // 5. AlertDialog (Modal band)
    let ad_desc = AlertDialogDesc::new(Rect::new(200.0, 150.0, 400.0, 200.0), "Confirm")
        .with_message("Proceed?");
    let ad_out = emit_alert_dialog(204, viewport, &ad_desc, &[], ControlState::default()).output;
    assert_eq!(ad_out.overlays.len(), 1);
    collector.push(204, ad_out);

    collector.pop_clip();

    assert!(
        collector
            .primitives
            .iter()
            .all(|p| p.depth_u16() >= ZBand::POPUP_BASE),
        "all migrated popup primitives must be elevated to >= ZBand::POPUP_BASE"
    );
    assert!(
        collector.primitives.iter().all(|p| p.clip_idx != 0),
        "no migrated popup primitive may remain trapped in ancestor clip_idx 0"
    );
    assert!(
        collector
            .primitives
            .iter()
            .any(|p| p.depth_u16() >= ZBand::MODAL_BASE),
        "AlertDialog primitives must land in ZBand::Modal (>= 50000)"
    );
}

#[test]
fn stacked_disjoint_toasts_share_single_topmost_split_z_and_stay_within_backdrop_tier_limit() {
    use std::collections::BTreeSet;
    use unbound_widgets::SurfaceChrome;

    let mut collector = SceneCollector::new(1);
    let toast_count = 6usize;
    for i in 0..toast_count {
        let key = 7_000 + i as u64;
        let rect = Rect::new(800.0, 40.0 + i as f32 * 64.0, 320.0, 52.0);
        let opacity = (i as f32 + 1.0) / toast_count as f32;
        let ov = OverlaySurface::toast(key, rect)
            .with_clip_to_bounds(false)
            .with_surface_chrome(
                SurfaceChrome::overlay(rect, 0)
                    .with_node(key)
                    .with_radius(8.0)
                    .with_opacity(opacity),
            );
        let mut out = WidgetOutput::default();
        out.overlays.push(ov);
        collector.push(key, out);
    }

    assert_eq!(
        collector.backdrops.len(),
        toast_count,
        "every stacked acrylic toast must emit a BackdropRequest"
    );

    let unique_split_z: BTreeSet<u16> = collector.backdrops.iter().map(|b| b.z).collect();
    assert_eq!(
        unique_split_z.len(),
        1,
        "all 6 disjoint stacked toasts must share a single TopMost split_z (<= MAX_BACKDROP_TIERS=4), got {unique_split_z:?}"
    );
    let shared_z = *unique_split_z.iter().next().expect("shared split_z");
    assert_eq!(
        ZBand::classify(shared_z),
        ZBand::TopMost,
        "Toast overlay must land in ZBand::TopMost, got {shared_z}"
    );
    for (i, bd) in collector.backdrops.iter().enumerate() {
        let expected = (i as f32 + 1.0) / toast_count as f32;
        assert!(
            (bd.opacity - expected).abs() < 1e-5,
            "toast {i} backdrop opacity mismatch: got {}, expected {expected}",
            bd.opacity
        );
    }
}

#[test]
fn overlapping_toasts_allocate_distinct_topmost_split_z() {
    use unbound_widgets::SurfaceChrome;

    let mut collector = SceneCollector::new(1);
    let rect_a = Rect::new(800.0, 100.0, 320.0, 56.0);
    let rect_b = Rect::new(820.0, 120.0, 320.0, 56.0);
    for (key, rect) in [(8_001u64, rect_a), (8_002u64, rect_b)] {
        let ov = OverlaySurface::toast(key, rect)
            .with_clip_to_bounds(false)
            .with_surface_chrome(SurfaceChrome::overlay(rect, 0).with_node(key));
        let mut out = WidgetOutput::default();
        out.overlays.push(ov);
        collector.push(key, out);
    }

    assert_eq!(collector.backdrops.len(), 2);
    assert_ne!(
        collector.backdrops[0].z, collector.backdrops[1].z,
        "intersecting Toast overlays must use distinct TopMost split_z tiers"
    );
    assert_eq!(ZBand::classify(collector.backdrops[0].z), ZBand::TopMost);
    assert_eq!(ZBand::classify(collector.backdrops[1].z), ZBand::TopMost);
}

#[test]
fn drag_hud_and_dock_proxy_surface_chrome_resolve_to_acrylic_backdrops() {
    use unbound_widgets::docking_overlay::{DockDragProxy, DockOverlayTokens, emit_drag_proxy};
    use unbound_widgets::drag_hud::{
        DRAG_HUD_SINGLE_LINE_HEIGHT, DragFeedbackHudSpec, DragHudTokens, ExternalDropHint,
        emit_drag_feedback_hud,
    };
    use unbound_widgets::overlay::{ACRYLIC_OVERLAY_RADIUS, ACRYLIC_OVERLAY_SHADOW};
    use unbound_workspace::DropEffect;

    let mut collector = SceneCollector::new(1);
    let hud_out = emit_drag_feedback_hud(
        &DragFeedbackHudSpec::InboundExternalDrag {
            hint: ExternalDropHint::ElevatedGenericImport,
            effect: DropEffect::Copy,
            target_label: None,
            reject_reason: None,
        },
        Rect::new(10.0, 10.0, 200.0, DRAG_HUD_SINGLE_LINE_HEIGHT),
        DragHudTokens::standard(),
        &[],
        &[],
        ZBand::TOP_MOST_BASE,
    );
    assert_eq!(hud_out.surfaces.len(), 1);
    assert_eq!(
        hud_out.surfaces[0].corner_radii,
        [ACRYLIC_OVERLAY_RADIUS; 4]
    );
    assert!((hud_out.surfaces[0].elevation_shadow - ACRYLIC_OVERLAY_SHADOW).abs() < 1e-4);
    collector.push(8101, hud_out);

    let proxy_out = emit_drag_proxy(
        &DockDragProxy::new("Panel", Vec2::new(40.0, 40.0)),
        Rect::new(0.0, 0.0, 400.0, 300.0),
        DockOverlayTokens::standard(),
        &[],
        ZBand::TOP_MOST_BASE + 10,
    );
    assert_eq!(proxy_out.surfaces.len(), 1);
    assert_eq!(
        proxy_out.surfaces[0].corner_radii,
        [ACRYLIC_OVERLAY_RADIUS; 4]
    );
    assert!((proxy_out.surfaces[0].elevation_shadow - ACRYLIC_OVERLAY_SHADOW).abs() < 1e-4);
    collector.push(8102, proxy_out);

    assert_eq!(
        collector.backdrops.len(),
        2,
        "both drag HUD and dock proxy must emit acrylic backdrop requests"
    );
}
