//! ADR-0060 / ADR-0147 统一浮层通道（`OverlaySurface`）与 8 档 `LayerTier` 不变量守卫测试。

use unbound_abi::{LayerTier, PORTAL_Z_BASE};
use unbound_gpu::data::{CLIP_NONE, GpuClipNode, GpuPrimitiveInstance, GpuTransform};
use unbound_input::{HitLayer, HitRegion};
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
    assert_eq!(LayerTier::FLOW_MAX + 1, PORTAL_Z_BASE as u16);
    assert_eq!(LayerTier::FLOW_BASE, 0);
    assert_eq!(LayerTier::FLOW_MAX, 999);
    assert_eq!(LayerTier::PAGE_CHROME_BASE, 1_024);
    assert_eq!(LayerTier::PAGE_CHROME_MAX, 4_095);
    assert_eq!(LayerTier::IMMERSIVE_STAGE_BASE, 4_096);
    assert_eq!(LayerTier::IMMERSIVE_STAGE_MAX, 12_287);
    assert_eq!(LayerTier::GLOBAL_ISLAND_BASE, 12_288);
    assert_eq!(LayerTier::GLOBAL_ISLAND_MAX, 16_383);
    assert_eq!(LayerTier::TRANSIENT_POPUP_BASE, 16_384);
    assert_eq!(LayerTier::TRANSIENT_POPUP_MAX, 32_767);
    assert_eq!(LayerTier::GLOBAL_NOTICE_BASE, 32_768);
    assert_eq!(LayerTier::GLOBAL_NOTICE_MAX, 36_863);
    assert_eq!(LayerTier::MODAL_STACK_BASE, 36_864);
    assert_eq!(LayerTier::MODAL_STACK_MAX, 61_439);
    assert_eq!(LayerTier::TOP_MOST_BASE, 61_440);
    assert_eq!(LayerTier::TOP_MOST_MAX, 64_895);
    const {
        assert!(LayerTier::FLOW_MAX < LayerTier::PAGE_CHROME_BASE);
        assert!(LayerTier::PAGE_CHROME_MAX < LayerTier::IMMERSIVE_STAGE_BASE);
        assert!(LayerTier::IMMERSIVE_STAGE_MAX < LayerTier::GLOBAL_ISLAND_BASE);
        assert!(LayerTier::GLOBAL_ISLAND_MAX < LayerTier::TRANSIENT_POPUP_BASE);
        assert!(LayerTier::TRANSIENT_POPUP_MAX < LayerTier::GLOBAL_NOTICE_BASE);
        assert!(LayerTier::GLOBAL_NOTICE_MAX < LayerTier::MODAL_STACK_BASE);
        assert!(LayerTier::MODAL_STACK_MAX < LayerTier::TOP_MOST_BASE);
    }

    assert_eq!(LayerTier::classify(0), LayerTier::Flow);
    assert_eq!(LayerTier::classify(450), LayerTier::Flow);
    assert_eq!(LayerTier::classify(703), LayerTier::Flow);
    assert_eq!(LayerTier::classify(999), LayerTier::Flow);
    assert_eq!(LayerTier::classify(1_024), LayerTier::PageChrome);
    assert_eq!(LayerTier::classify(4_095), LayerTier::PageChrome);
    assert_eq!(LayerTier::classify(4_096), LayerTier::ImmersiveStage);
    assert_eq!(LayerTier::classify(12_287), LayerTier::ImmersiveStage);
    assert_eq!(LayerTier::classify(12_288), LayerTier::GlobalIsland);
    assert_eq!(LayerTier::classify(16_383), LayerTier::GlobalIsland);
    assert_eq!(LayerTier::classify(16_384), LayerTier::TransientPopup);
    assert_eq!(LayerTier::classify(32_767), LayerTier::TransientPopup);
    assert_eq!(LayerTier::classify(32_768), LayerTier::GlobalNotice);
    assert_eq!(LayerTier::classify(36_863), LayerTier::GlobalNotice);
    assert_eq!(LayerTier::classify(36_864), LayerTier::ModalStack);
    assert_eq!(LayerTier::classify(61_439), LayerTier::ModalStack);
    assert_eq!(LayerTier::classify(61_440), LayerTier::TopMost);
    assert_eq!(LayerTier::classify(64_895), LayerTier::TopMost);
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
    ov.hits.push(HitRegion::new(
        9001,
        unbound_input::HitLayer::Canvas,
        1,
        popup_rect,
    ));
    ov.backdrop = unbound_widgets::SurfaceChrome::overlay(popup_rect, 0)
        .with_node(overlay_key)
        .resolve(unbound_widgets::SurfaceContext::default().with_supports_backdrop(true))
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
        bg.depth_u16() >= LayerTier::TRANSIENT_POPUP_BASE,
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
    assert_eq!(hit.layer, HitLayer::TransientPopup);
    assert!(hit.z >= u32::from(LayerTier::TRANSIENT_POPUP_BASE));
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
        .filter(|p| p.depth_u16() >= LayerTier::TRANSIENT_POPUP_BASE)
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
            .any(|h| h.layer == HitLayer::TransientPopup
                && h.z >= u32::from(LayerTier::TRANSIENT_POPUP_BASE)),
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
            .all(|p| p.depth_u16() >= LayerTier::TRANSIENT_POPUP_BASE),
        "all migrated popup primitives must be elevated to >= LayerTier::TRANSIENT_POPUP_BASE"
    );
    assert!(
        collector.primitives.iter().all(|p| p.clip_idx != 0),
        "no migrated popup primitive may remain trapped in ancestor clip_idx 0"
    );
    assert!(
        collector
            .primitives
            .iter()
            .any(|p| p.depth_u16() >= LayerTier::MODAL_STACK_BASE),
        "AlertDialog primitives must land in LayerTier::ModalStack (>= 36864)"
    );
}

#[test]
fn stacked_disjoint_toasts_share_single_global_notice_split_z_and_stay_within_backdrop_tier_limit()
{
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
        LayerTier::classify(shared_z),
        LayerTier::GlobalNotice,
        "Toast overlay must land in LayerTier::GlobalNotice, got {shared_z}"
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
fn overlapping_toasts_allocate_distinct_global_notice_split_z() {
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
    assert_eq!(
        LayerTier::classify(collector.backdrops[0].z),
        LayerTier::GlobalNotice
    );
    assert_eq!(
        LayerTier::classify(collector.backdrops[1].z),
        LayerTier::GlobalNotice
    );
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
        LayerTier::TOP_MOST_DRAG_PROXY_BASE,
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
        LayerTier::TOP_MOST_DRAG_PROXY_BASE + 10,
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

#[test]
fn perf_monitor_media_preview_and_legacy_shadow_widgets_converge_to_surface_chrome() {
    use unbound_gpu::data::PrimType;
    use unbound_theme::{SurfaceStyle, ThemeKind};
    use unbound_widgets::button::{ButtonDesc, emit_button};
    use unbound_widgets::overlay::ACRYLIC_OVERLAY_RADIUS;
    use unbound_widgets::{
        AnnotatedScrollBarDesc, MediaTransportControlsDesc, MediaTransportControlsState,
        MinimapDesc, MinimapState, OverlayElevationTier, PerfStatusBarItemDesc,
        PerformanceMonitorCorner, PerformanceMonitorDesc, PerformanceMonitorMode,
        PerformanceSnapshot, PixelInspectorDesc, PixelSample, PointerPhase, SurfaceContext,
        emit_annotated_scroll_bar, emit_media_transport_controls, emit_minimap,
        emit_perf_status_bar_item, emit_performance_monitor, emit_pixel_inspector,
    };

    let viewport = Rect::new(0.0, 0.0, 1280.0, 720.0);
    let flat_ctx = SurfaceContext {
        theme: ThemeKind::Dark,
        style: SurfaceStyle::Flat,
        system_transparency_enabled: true,
        ..SurfaceContext::default()
    };
    let hc_ctx = SurfaceContext {
        theme: ThemeKind::HighContrast,
        style: SurfaceStyle::Acrylic,
        system_transparency_enabled: true,
        ..SurfaceContext::default()
    };

    // 1. PerformanceMonitor 浮层（Compact / Standard）走 SurfaceChrome::overlay + Island 海拔，Flat 归零阴影、高对比度 0 背板。
    let snap = PerformanceSnapshot::catalog_preview();
    let perf_desc = PerformanceMonitorDesc::floating(
        viewport,
        PerformanceMonitorCorner::BottomRight,
        PerformanceMonitorMode::Standard,
        snap.clone(),
    );
    let perf_out = emit_performance_monitor(9101, &perf_desc, ControlState::default());
    assert_eq!(perf_out.surfaces.len(), 1);
    assert_eq!(
        perf_out.surfaces[0].corner_radii,
        [ACRYLIC_OVERLAY_RADIUS; 4]
    );
    assert_eq!(
        perf_out.surfaces[0].elevation_shadow,
        OverlayElevationTier::Island.shadow_radius()
    );
    assert!(
        perf_out
            .primitives
            .iter()
            .all(|p| p.prim_type() != PrimType::Shadow)
    );

    let mut perf_acrylic = SceneCollector::new(1);
    perf_acrylic.push(9101, perf_out.clone());
    assert_eq!(perf_acrylic.backdrops.len(), 1);

    let mut perf_flat = SceneCollector::new(1);
    perf_flat.set_surface_context(flat_ctx);
    perf_flat.push(9101, perf_out.clone());
    assert!(perf_flat.backdrops.is_empty());
    assert!(perf_flat.primitives.iter().all(|p| p.shadow_blur == 0));

    let mut perf_hc = SceneCollector::new(1);
    perf_hc.set_surface_context(hc_ctx);
    perf_hc.push(9101, perf_out);
    assert!(perf_hc.backdrops.is_empty());

    // 2. PerfStatusBarItem 悬停详情浮层经 SurfaceChrome::overlay + Island 解析，不再手写独立 BackdropRequest。
    let status_desc = PerfStatusBarItemDesc::new(snap)
        .with_rect(Rect::new(1120.0, 692.0, 120.0, 24.0))
        .with_viewport(viewport)
        .with_force_flyout_open(true);
    let status_out = emit_perf_status_bar_item(
        9102,
        &status_desc,
        ControlState {
            phase: PointerPhase::Hovered,
            ..ControlState::default()
        },
    );
    assert_eq!(status_out.overlays.len(), 1);
    assert!(status_out.overlays[0].backdrop.is_none());
    let status_chrome = status_out.overlays[0]
        .surface_chrome
        .expect("PerfStatusBarItem flyout must attach SurfaceChrome::overlay");
    assert_eq!(
        status_chrome.elevation_shadow,
        OverlayElevationTier::Island.shadow_radius()
    );
    let mut status_collector = SceneCollector::new(1);
    status_collector.push(9102, status_out);
    assert_eq!(status_collector.backdrops.len(), 1);

    // 3. AnnotatedScrollBar 悬停预览外框统一为 8.0dp 圆角 + SurfaceChrome::overlay。
    let asb_desc = AnnotatedScrollBarDesc::new(Rect::new(200.0, 40.0, 24.0, 240.0)).preview(0.5);
    let asb_out = emit_annotated_scroll_bar(9103, &asb_desc, ControlState::default(), &mut []);
    assert_eq!(asb_out.surfaces.len(), 1);
    assert_eq!(
        asb_out.surfaces[0].corner_radii,
        [ACRYLIC_OVERLAY_RADIUS; 4]
    );
    assert_eq!(
        asb_out.surfaces[0].elevation_shadow,
        OverlayElevationTier::Tooltip.shadow_radius()
    );

    // 4. MediaTransportControls 控制条与缩略图预览槽位均收敛至 SurfaceChrome::panel（兼容常规流 `< PORTAL_Z_BASE`）。
    let mtc_desc = MediaTransportControlsDesc::new(Rect::new(40.0, 560.0, 640.0, 88.0));
    let mut mtc_state = MediaTransportControlsState::new(120.0);
    mtc_state
        .progress
        .update_hover(240.0, mtc_desc.compute_layout().progress_bar);
    let mtc_out =
        emit_media_transport_controls(9104, &mtc_desc, &mtc_state, ControlState::default(), &[]);
    assert_eq!(
        mtc_out.surfaces.len(),
        2,
        "transport bar + hover thumbnail preview must emit 2 SurfaceChrome entries"
    );
    let mut mtc_flat = SceneCollector::new(1);
    mtc_flat.set_surface_context(flat_ctx);
    mtc_flat.push(9104, mtc_out);
    assert!(mtc_flat.backdrops.is_empty());

    // 5. Button、Minimap 与 PixelInspector 均彻底消除 PrimType::Shadow。
    let btn_desc = ButtonDesc::label("Action").with_shadow(6.0);
    let btn_out = emit_button(9105, &btn_desc, ControlState::default(), &mut []);
    assert!(
        btn_out
            .primitives
            .iter()
            .all(|p| p.prim_type() != PrimType::Shadow)
    );
    assert!(btn_out.primitives.iter().any(|p| p.shadow_blur() > 0.0));

    let mm_desc = MinimapDesc::new(
        Rect::new(900.0, 500.0, 200.0, 150.0),
        Rect::new(0.0, 0.0, 1000.0, 1000.0),
        Rect::new(100.0, 100.0, 300.0, 200.0),
    );
    let (mm_out, _) = emit_minimap(
        9106,
        &mm_desc,
        &[],
        &MinimapState::new(),
        ControlState::default(),
    );
    assert_eq!(mm_out.surfaces.len(), 1);
    assert!(
        mm_out
            .primitives
            .iter()
            .all(|p| p.prim_type() != PrimType::Shadow)
    );
    let mut mm_flat = SceneCollector::new(1);
    mm_flat.set_surface_context(flat_ctx);
    mm_flat.push(9106, mm_out);
    assert!(mm_flat.backdrops.is_empty());
    assert!(mm_flat.primitives.iter().all(|p| p.shadow_blur == 0));

    let pi_desc = PixelInspectorDesc::new(Rect::new(20.0, 20.0, 180.0, 28.0))
        .with_sample(Some(PixelSample::new(32, 64, [255, 128, 0, 255])));
    let pi_out = emit_pixel_inspector(9107, &pi_desc, ControlState::default());
    assert_eq!(pi_out.surfaces.len(), 1);
    assert!(
        pi_out
            .primitives
            .iter()
            .all(|p| p.prim_type() != PrimType::Shadow)
    );
    let mut pi_flat = SceneCollector::new(1);
    pi_flat.set_surface_context(flat_ctx);
    pi_flat.push(9107, pi_out);
    assert!(pi_flat.backdrops.is_empty());
    assert!(pi_flat.primitives.iter().all(|p| p.shadow_blur == 0));
}

#[test]
fn hover_preview_modal_and_tooltip_respect_layer_tier_total_order() {
    let mut collector = SceneCollector::new(1);
    let mut out = WidgetOutput::default();
    let r = Rect::new(20.0, 20.0, 200.0, 120.0);

    out.overlays.push(OverlaySurface::window_overlay(1001, r));
    out.overlays.push(OverlaySurface::popover(1002, r));
    out.overlays.push(OverlaySurface::modal(1003, r));
    out.overlays.push(OverlaySurface::hover_preview(1004, r));
    out.overlays.push(OverlaySurface::toast(1005, r));
    out.overlays.push(OverlaySurface::tooltip(1006, r));

    collector.push(999, out);

    let z_win = collector
        .allocated_overlay_z(1001)
        .expect("WindowOverlay z");
    let z_pop = collector.allocated_overlay_z(1002).expect("Popover z");
    let z_mod = collector.allocated_overlay_z(1003).expect("Modal z");
    let z_hp = collector.allocated_overlay_z(1004).expect("HoverPreview z");
    let z_toast = collector.allocated_overlay_z(1005).expect("Toast z");
    let z_tip = collector.allocated_overlay_z(1006).expect("Tooltip z");

    assert_eq!(z_win, LayerTier::GLOBAL_ISLAND_BASE);
    assert_eq!(z_hp, LayerTier::GLOBAL_ISLAND_BASE);
    assert!((LayerTier::GLOBAL_NOTICE_BASE..=LayerTier::GLOBAL_NOTICE_MAX).contains(&z_toast));
    assert!((LayerTier::MODAL_STACK_BASE..=LayerTier::MODAL_STACK_MAX).contains(&z_mod));
    assert!((LayerTier::TOP_MOST_TOOLTIP_BASE..=LayerTier::TOP_MOST_MAX).contains(&z_tip));
    assert!(z_tip > z_mod && z_mod > z_toast && z_toast > z_pop);
    assert!(z_pop > z_hp && z_hp >= z_win && z_win > LayerTier::FLOW_MAX);
}

#[test]
fn window_overlay_and_floating_chrome_step_monotonically_by_128_and_clamp_to_16256() {
    let mut collector = SceneCollector::new(1);
    let r = Rect::new(16.0, 16.0, 200.0, 100.0);
    let mut out = WidgetOutput::default();
    for i in 0u64..80 {
        let key = 50_000 + i;
        if i % 2 == 0 {
            out.overlays.push(OverlaySurface::window_overlay(key, r));
        } else {
            out.overlays.push(OverlaySurface::floating_chrome(key, r));
        }
    }
    collector.push(50_000, out);

    let z0 = collector.allocated_overlay_z(50_000).expect("slot 0");
    let z1 = collector.allocated_overlay_z(50_001).expect("slot 1");
    let z2 = collector.allocated_overlay_z(50_002).expect("slot 2");
    assert_eq!(z0, LayerTier::GLOBAL_ISLAND_BASE);
    assert_eq!(z1, LayerTier::GLOBAL_ISLAND_BASE + 128);
    assert_eq!(z2, LayerTier::GLOBAL_ISLAND_BASE + 256);

    let max_allowed = LayerTier::GLOBAL_ISLAND_MAX - 127;
    assert_eq!(max_allowed, 16_256);
    let z_last = collector.allocated_overlay_z(50_079).expect("slot 79");
    assert_eq!(z_last, max_allowed);
    assert!(z_last + 63 <= LayerTier::GLOBAL_ISLAND_MAX);
}
