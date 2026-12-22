//! ADR-0060 地址栏下拉浮层抗遮挡与抗穿透 L2/L3 回归测试。
//!
//! 复现典型场景：顶部 `AddressBar` 位于带 `NodeFlags::CLIP` 裁剪的容器内，
//! 展开面包屑下拉菜单后，菜单区域与下方高默认 Z 的工具栏 `Button (703)` 及
//! 亮黄色 `ExternalTexture / Image (690)` 重叠。
//! - L2 验证图元深度全部落入 `LayerTier::TransientPopup (>= 10_000)`、逃逸祖先裁剪且命中归入 `PORTAL_LAYER`；
//! - L3（`offscreen-test`）通过真实 Vulkan 离屏渲染逐像素断言下方亮黄色图标与按钮零穿透。

use unbound_abi::{Dim, LayerTier, NodeFlags, RawNodeDesc};
use unbound_app::prelude::*;
use unbound_math::{Rect, Vec2};
use unbound_theme::ThemeKind;
use unbound_widgets::address_bar::{
    AddressBarDesc, AddressBarHitKind, AddressBarState, BreadcrumbDropdownAnchor,
    BreadcrumbDropdownItem, address_bar_sub_node, compute_layout as compute_address_bar_layout,
};

struct OverlayOcclusionTestApp {
    address_state: AddressBarState,
    yellow_tex: Option<ExternalTextureHandle>,
}

impl Default for OverlayOcclusionTestApp {
    fn default() -> Self {
        let mut address_state = AddressBarState::new();
        address_state.breadcrumb_dropdown_anchor = Some(BreadcrumbDropdownAnchor::Root);
        Self {
            address_state,
            yellow_tex: None,
        }
    }
}

impl Application for OverlayOcclusionTestApp {
    type State = bool;

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
        false
    }

    fn reduce(
        &mut self,
        _state: &mut Self::State,
        _event: AppEvent,
        _ctx: &mut AppContext,
    ) -> EventOutcome {
        EventOutcome::new(DirtyFlags::NONE)
    }

    fn view(&mut self, _state: &Self::State, ui: &mut ViewBuilder<'_>) {
        let root_desc = RawNodeDesc::container()
            .column()
            .width(Dim::px(640.0))
            .height(Dim::px(420.0))
            .fill_token(u32::from(Token::SURFACE.raw()));
        ui.container(1, root_desc, |root| {
            // 故意将地址栏放在开启 CLIP 的窄高容器内，验证浮层通道能够自动逃逸祖先裁剪。
            let mut top_clip = RawNodeDesc::container()
                .row()
                .width(Dim::px(640.0))
                .height(Dim::px(40.0));
            top_clip.flags |= NodeFlags::CLIP.bits();
            root.container(10, top_clip, |bar| {
                let desc = AddressBarDesc::new(
                    Rect::new(8.0, 4.0, 624.0, 32.0),
                    vec!["This PC".into(), "Downloads".into()],
                )
                .with_breadcrumb_dropdown_items(vec![
                    BreadcrumbDropdownItem::new("This PC", "This PC"),
                    BreadcrumbDropdownItem::new("Desktop", "Desktop"),
                    BreadcrumbDropdownItem::new("Downloads", "Downloads").with_current(true),
                    BreadcrumbDropdownItem::new("Documents", "Documents"),
                    BreadcrumbDropdownItem::new("Pictures", "Pictures"),
                    BreadcrumbDropdownItem::new("Music", "Music"),
                ]);
                bar.address_bar(100, desc, &self.address_state);
            });

            // 第二行：高默认 Z 的普通工具栏按钮（Button 默认 z = 703）。
            let toolbar_desc = RawNodeDesc::container()
                .row()
                .width(Dim::px(640.0))
                .height(Dim::px(44.0))
                .gap(8.0);
            root.container(20, toolbar_desc, |tb| {
                for idx in 0..5u64 {
                    tb.button(
                        200 + idx,
                        ButtonDesc::new(Rect::new(0.0, 0.0, 96.0, 32.0), "Action"),
                    );
                }
            });

            // 第三行：亮黄色图标纹理（Image / ExternalTexture 默认 z = 690），正好位于下拉菜单正下方。
            let grid_desc = RawNodeDesc::container()
                .row()
                .width(Dim::px(640.0))
                .height(Dim::px(260.0));
            root.container(30, grid_desc, |grid| {
                if let Some(handle) = self.yellow_tex {
                    grid.image_external(
                        300,
                        handle,
                        Vec2::new(320.0, 200.0),
                        unbound_widgets::ObjectFit::Fill,
                    );
                } else {
                    let yellow_box = RawNodeDesc::container()
                        .width(Dim::px(320.0))
                        .height(Dim::px(200.0))
                        .fill_rgba([255, 210, 40, 255]);
                    grid.container(301, yellow_box, |_| {});
                }
            });
        });
    }
}

#[test]
fn l2_address_bar_dropdown_outranks_toolbar_and_escapes_parent_clip() {
    let mut rt = AppRuntime::new(OverlayOcclusionTestApp::default(), Vec2::new(640.0, 420.0));
    rt.set_theme(ThemeKind::Dark);
    rt.frame(1.0 / 60.0);

    let scene = rt.scene();
    // 1. 下拉浮层图元全部落入 LayerTier::TransientPopup (>= 10_000)，严格高于 Button (703) 与 Image (690)
    let popup_prims: Vec<_> = scene
        .primitives
        .iter()
        .filter(|p| p.depth_u16() >= LayerTier::TRANSIENT_POPUP_BASE)
        .collect();
    assert!(
        !popup_prims.is_empty(),
        "expanded address bar dropdown must emit primitives in LayerTier::TransientPopup"
    );

    // 2. 真实端到端指针命中测试：指向位于 40px 裁剪容器下方且与工具栏按钮重叠的下拉条目，
    // 必须精准命中 BreadcrumbDropdownItem(0)（而非底层高 Z 工具栏按钮）。
    let desc = AddressBarDesc::new(
        Rect::new(8.0, 4.0, 624.0, 32.0),
        vec!["This PC".into(), "Downloads".into()],
    )
    .with_breadcrumb_dropdown_items(vec![
        BreadcrumbDropdownItem::new("This PC", "This PC"),
        BreadcrumbDropdownItem::new("Desktop", "Desktop"),
        BreadcrumbDropdownItem::new("Downloads", "Downloads").with_current(true),
        BreadcrumbDropdownItem::new("Documents", "Documents"),
        BreadcrumbDropdownItem::new("Pictures", "Pictures"),
        BreadcrumbDropdownItem::new("Music", "Music"),
    ])
    .with_viewport(Rect::new(0.0, 0.0, 640.0, 420.0));
    let layout = compute_address_bar_layout(&desc);
    let bdd = layout
        .compute_breadcrumb_dropdown_layout(&desc, Some(BreadcrumbDropdownAnchor::Root), 0, false)
        .expect("dropdown layout");
    let first_row = bdd.visible_items[0].1;
    assert!(
        first_row.origin.y >= 40.0,
        "dropdown item must escape the 40px tall CLIP parent container: {first_row:?}"
    );
    let first_item_key = address_bar_sub_node(100, AddressBarHitKind::BreadcrumbDropdownItem(0));
    let _ = rt.pointer_move(first_row.center());
    assert_eq!(
        rt.router().hover(),
        Some(first_item_key),
        "pointer over dropdown row must hit BreadcrumbDropdownItem(0) on PORTAL_LAYER, not underlying toolbar button"
    );
}

#[cfg(feature = "offscreen-test")]
#[test]
fn l3_offscreen_address_bar_dropdown_occludes_yellow_texture_and_toolbar_buttons() {
    use unbound_app::testing::{OffscreenInitError, OffscreenTestHarness};

    let mut harness =
        match OffscreenTestHarness::try_new(OverlayOcclusionTestApp::default(), 640, 420) {
            Ok(h) => h.with_on_before_render(|rt| {
                rt.set_theme(ThemeKind::Dark);
                if rt.application().yellow_tex.is_none() {
                    let mut rgba = Vec::with_capacity(64 * 64 * 4);
                    for _ in 0..(64 * 64) {
                        rgba.extend_from_slice(&[255, 210, 40, 255]);
                    }
                    let handle = rt.asset_hub_mut().upload_external_rgba8(64, 64, true, rgba);
                    rt.application_mut().yellow_tex = Some(handle);
                    rt.invalidate();
                }
            }),
            Err(OffscreenInitError::NoVulkanDevice(reason)) => {
                eprintln!("skipping L3 overlay occlusion regression test: {reason}");
                return;
            }
            Err(err) => panic!("OffscreenTestHarness init failed: {err}"),
        };

    let frame = harness
        .render_frame(1.0 / 60.0)
        .expect("render overlay occlusion scene");

    // 计算面包屑下拉菜单在 640x420 视口中的真实矩形，并在其与下方亮黄色纹理重叠的内部区域采样像素。
    let desc = AddressBarDesc::new(
        Rect::new(8.0, 4.0, 624.0, 32.0),
        vec!["This PC".into(), "Downloads".into()],
    )
    .with_breadcrumb_dropdown_items(vec![
        BreadcrumbDropdownItem::new("This PC", "This PC"),
        BreadcrumbDropdownItem::new("Desktop", "Desktop"),
        BreadcrumbDropdownItem::new("Downloads", "Downloads").with_current(true),
        BreadcrumbDropdownItem::new("Documents", "Documents"),
        BreadcrumbDropdownItem::new("Pictures", "Pictures"),
        BreadcrumbDropdownItem::new("Music", "Music"),
    ])
    .with_viewport(Rect::new(0.0, 0.0, 640.0, 420.0));
    let layout = compute_address_bar_layout(&desc);
    let bdd = layout
        .compute_breadcrumb_dropdown_layout(&desc, Some(BreadcrumbDropdownAnchor::Root), 0, false)
        .expect("dropdown layout");

    // 采样下拉菜单右侧纯背景区域（避开文字与边框，正下方是亮黄色 [255, 210, 40] 纹理）
    let sample_x = (bdd.popup_rect.max().x - 16.0).round() as u32;
    let sample_y = (bdd.popup_rect.max().y - 24.0).round() as u32;
    let idx = ((sample_y * frame.width + sample_x) * 4) as usize;
    let r = frame.rgba[idx];
    let g = frame.rgba[idx + 1];
    let b = frame.rgba[idx + 2];
    assert!(
        !(r > 200 && g > 160 && b < 100),
        "underlying yellow texture bled through dropdown at ({sample_x}, {sample_y}): rgba=({r}, {g}, {b})"
    );
}

#[test]
fn window_overlay_high_z_base_with_text_and_external_texture_stays_below_popup_split_z() {
    const OVERLAY_ROOT: u64 = 0x1206_0001;
    const OVERLAY_TEXT: u64 = 0x1206_0002;
    const OVERLAY_EXT: u64 = 0x1206_0003;
    const OVERLAY_HIT: u64 = 0x1206_0004;
    const POPUP_FLYOUT: u64 = 0x1206_0010;
    const POPUP_TEXT: u64 = 0x1206_0011;

    struct HighZWindowOverlayApp;

    impl Application for HighZWindowOverlayApp {
        type State = ();

        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {}

        fn reduce(
            &mut self,
            _state: &mut Self::State,
            _event: AppEvent,
            _ctx: &mut AppContext,
        ) -> EventOutcome {
            EventOutcome::new(DirtyFlags::NONE)
        }

        fn view(&mut self, _state: &Self::State, ui: &mut ViewBuilder<'_>) {
            // 1. 高 z_base 的 WindowOverlay 子树（8_000）：包含 Text(+705)、ExternalTexture(+200) 与交互热区。
            let overlay_desc = RawNodeDesc::container()
                .column()
                .absolute()
                .bounds(24.0, 24.0, 260.0, 200.0)
                .z_index(unbound_abi::LayerDepth::from_packed(unbound_abi::PackedZ(
                    LayerTier::GLOBAL_ISLAND_BASE.saturating_add(2_000),
                )))
                .portal_root()
                .fill_token(u32::from(Token::SURFACE_RAISED.raw()));
            ui.container(OVERLAY_ROOT, overlay_desc, |ov| {
                ov.text_primary(OVERLAY_TEXT, "Minimap Label", 14.0, 600);
                ov.image_external_with(
                    OVERLAY_EXT,
                    ExternalTextureDesc::new(
                        ExternalTextureHandle(7),
                        Vec2::new(180.0, 100.0),
                        unbound_widgets::ObjectFit::Contain,
                    )
                    .with_z(200),
                );
                let hit_desc = RawNodeDesc::container()
                    .size(120.0, 32.0)
                    .flags(NodeFlags::INTERACTIVE)
                    .fill_token(u32::from(Token::SURFACE.raw()));
                ov.container(OVERLAY_HIT, hit_desc, |_| {});
            });

            // 2. 同帧 Popup 亚克力浮层（split_z == LayerTier::TRANSIENT_POPUP_BASE == 10_000）。
            ui.flyout_simple(
                POPUP_FLYOUT,
                unbound_app::FlyoutDesc::floating(Vec2::new(40.0, 40.0), 320.0)
                    .with_height(unbound_app::FlyoutExtent::fixed(220.0))
                    .with_kind(unbound_widgets::overlay::OverlayKind::Popover),
                |popup| {
                    popup.text_primary(POPUP_TEXT, "Shortcuts Popover", 14.0, 600);
                },
            );
        }
    }

    let mut rt = AppRuntime::new(HighZWindowOverlayApp, Vec2::new(640.0, 420.0));
    rt.set_theme(ThemeKind::Dark);
    rt.frame(1.0 / 60.0);

    let popup_backdrop = rt
        .scene()
        .backdrops
        .iter()
        .find(|b| b.node == POPUP_FLYOUT)
        .expect("popup flyout must emit an acrylic backdrop");
    assert!(
        popup_backdrop.z >= LayerTier::TRANSIENT_POPUP_BASE,
        "popup acrylic split_z ({}) must be >= LayerTier::TRANSIENT_POPUP_BASE ({})",
        popup_backdrop.z,
        LayerTier::TRANSIENT_POPUP_BASE
    );

    // 校验 WindowOverlay 全部派生图元严格低于 Popup 亚克力 split_z。
    for key in [OVERLAY_TEXT, OVERLAY_EXT] {
        let span = rt
            .scene()
            .node_spans
            .get(&key)
            .copied()
            .unwrap_or_else(|| panic!("missing primitive span for overlay child {key:#x}"));
        let prims = &rt.scene().primitives[span.0 as usize..span.1 as usize];
        assert!(
            !prims.is_empty(),
            "overlay child {key:#x} must emit primitives"
        );
        for prim in prims {
            let z = prim.depth_u16();
            assert!(
                (LayerTier::GLOBAL_ISLAND_BASE..LayerTier::TRANSIENT_POPUP_BASE).contains(&z)
                    && z < popup_backdrop.z,
                "WindowOverlay child {key:#x} primitive z={z} must stay strictly below POPUP_BASE ({}) and popup split_z ({})",
                LayerTier::TRANSIENT_POPUP_BASE,
                popup_backdrop.z
            );
        }
    }

    // 校验 WindowOverlay 命中热区同样严格低于 Popup 亚克力 split_z。
    let hit_z = rt
        .router()
        .regions()
        .iter()
        .find(|r| r.node == OVERLAY_HIT)
        .map(|r| r.z)
        .expect("overlay interactive container must emit hit region");
    assert!(
        hit_z >= u32::from(LayerTier::GLOBAL_ISLAND_BASE)
            && hit_z < u32::from(LayerTier::TRANSIENT_POPUP_BASE)
            && hit_z < u32::from(popup_backdrop.z),
        "WindowOverlay hit z={hit_z} must stay strictly below POPUP_BASE and popup split_z"
    );

    assert!(
        rt.last_frame_layer_tier_overflows().is_empty(),
        "valid high-z WindowOverlay subtree must not trigger LayerTier overflow diagnostics: {:?}",
        rt.last_frame_layer_tier_overflows()
    );
}

#[test]
fn z_band_upper_bound_guard_clamps_overflow_and_records_diagnostics() {
    const OVERFLOW_ROOT: u64 = 0x1206_1001;
    const OVERFLOW_TEXT: u64 = 0x1206_1002;
    const OVERFLOW_EXT: u64 = 0x1206_1003;
    const OVERFLOW_HIT: u64 = 0x1206_1004;
    const OVERFLOW_BACKDROP: u64 = 0x1206_1005;
    const OVERFLOW_DIRECT_BACKDROP: u64 = 0x1206_1006;
    const POPUP_FLYOUT: u64 = 0x1206_1010;

    struct OverflowGuardApp;

    impl Application for OverflowGuardApp {
        type State = ();

        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {}

        fn reduce(
            &mut self,
            _state: &mut Self::State,
            _event: AppEvent,
            _ctx: &mut AppContext,
        ) -> EventOutcome {
            EventOutcome::new(DirtyFlags::NONE)
        }

        fn view(&mut self, _state: &Self::State, ui: &mut ViewBuilder<'_>) {
            // 故意将 WindowOverlay 基准设在 GLOBAL_ISLAND_MAX - 399，使 Text(+705)、ExternalTexture(+500)、
            // sub-portal 容器(+500) 与 RawOutput 背板(+500/+600) 全部越过 GLOBAL_ISLAND_MAX。
            let z_base = LayerTier::GLOBAL_ISLAND_MAX - 399;
            let overflow_bd_z = LayerTier::GLOBAL_ISLAND_MAX + 500;
            let overflow_direct_bd_z = LayerTier::GLOBAL_ISLAND_MAX + 600;
            let root_desc = RawNodeDesc::container()
                .column()
                .absolute()
                .bounds(20.0, 20.0, 260.0, 200.0)
                .z_index(unbound_abi::LayerDepth::from_packed(unbound_abi::PackedZ(
                    z_base,
                )))
                .portal_root()
                .fill_token(u32::from(Token::SURFACE_RAISED.raw()));
            ui.container(OVERFLOW_ROOT, root_desc, |ov| {
                ov.text_primary(OVERFLOW_TEXT, "Overflow Text", 14.0, 600);
                ov.image_external_with(
                    OVERFLOW_EXT,
                    ExternalTextureDesc::new(
                        ExternalTextureHandle(9),
                        Vec2::new(160.0, 90.0),
                        unbound_widgets::ObjectFit::Contain,
                    )
                    .with_z(500),
                );
                ov.push(
                    OVERFLOW_HIT,
                    unbound_widgets::WidgetOutput {
                        hit: Some(unbound_input::HitRegion::new(
                            OVERFLOW_HIT,
                            unbound_input::HitLayer::TransientPopup,
                            u32::from(z_base) + 500,
                            Rect::new(20.0, 20.0, 120.0, 32.0),
                        )),
                        ..unbound_widgets::WidgetOutput::default()
                    },
                );

                let chrome = unbound_widgets::SurfaceChrome::overlay(
                    Rect::new(20.0, 20.0, 120.0, 60.0),
                    overflow_bd_z,
                )
                .with_node(OVERFLOW_BACKDROP);
                ov.push(
                    OVERFLOW_BACKDROP,
                    unbound_widgets::WidgetOutput::default().with_surface(chrome),
                );
                let direct_req = unbound_widgets::SurfaceChrome::overlay(
                    Rect::new(30.0, 30.0, 100.0, 50.0),
                    overflow_direct_bd_z,
                )
                .with_node(OVERFLOW_DIRECT_BACKDROP)
                .resolve(unbound_widgets::SurfaceContext::default().with_supports_backdrop(true))
                .backdrop
                .expect("valid direct backdrop");
                ov.request_backdrop(direct_req);
            });

            // 同帧 Popup 亚克力浮层（split_z == LayerTier::TRANSIENT_POPUP_BASE == 10_000）。
            ui.flyout_simple(
                POPUP_FLYOUT,
                unbound_app::FlyoutDesc::floating(Vec2::new(40.0, 40.0), 320.0)
                    .with_height(unbound_app::FlyoutExtent::fixed(220.0))
                    .with_kind(unbound_widgets::overlay::OverlayKind::Popover),
                |popup| {
                    popup.text_primary(0x1206_1011, "Guarded Popup", 14.0, 600);
                },
            );
        }
    }

    let mut rt = AppRuntime::new(OverflowGuardApp, Vec2::new(640.0, 420.0));
    rt.set_theme(ThemeKind::Dark);
    rt.frame(1.0 / 60.0);

    let popup_backdrop = rt
        .scene()
        .backdrops
        .iter()
        .find(|b| b.node == POPUP_FLYOUT)
        .expect("popup flyout backdrop");
    assert_eq!(popup_backdrop.z, LayerTier::TRANSIENT_POPUP_BASE);

    // 1. 浮层域紧致原子包络经 ZResolver 统一收口后，z_base=9_600 下的文本与外部纹理均稳定收敛在
    // [9_600, 9_663] 内不再越界；仅显式越界的 Backdrop 与 HitRegion 触发带上限守卫钳制到 9_999。
    let z_base = LayerTier::GLOBAL_ISLAND_MAX - 399;
    let overflow_bd_z = LayerTier::GLOBAL_ISLAND_MAX + 500;
    let overflow_direct_bd_z = LayerTier::GLOBAL_ISLAND_MAX + 600;
    for (label, node_key) in [
        ("overlay text", OVERFLOW_TEXT),
        ("overlay external image", OVERFLOW_EXT),
    ] {
        let span = rt
            .scene()
            .node_spans
            .get(&node_key)
            .copied()
            .unwrap_or_else(|| panic!("missing span for {label}"));
        let prims = &rt.scene().primitives[span.0 as usize..span.1 as usize];
        assert!(!prims.is_empty());
        for prim in prims {
            let z = prim.depth_u16();
            assert!(
                (z_base..=z_base + 63).contains(&z),
                "{label} must stay within compact atomic envelope [{}, {}], got {z}",
                z_base,
                z_base + 63
            );
        }
    }

    // 2. 越界背板与命中热区同样被严格钳制在 GLOBAL_ISLAND_MAX。
    let clamped_bd = rt
        .scene()
        .backdrops
        .iter()
        .find(|b| b.node == OVERFLOW_BACKDROP)
        .expect("overflowing backdrop must still be emitted");
    assert_eq!(clamped_bd.z, LayerTier::GLOBAL_ISLAND_MAX);

    let clamped_hit = rt
        .router()
        .regions()
        .iter()
        .find(|r| r.node == OVERFLOW_HIT)
        .expect("overflowing hit region must still be emitted");
    assert_eq!(clamped_hit.z, u32::from(LayerTier::GLOBAL_ISLAND_MAX));

    // 3. 诊断守卫必须准确捕获越界记录（含图元、背板与命中热区）。
    let overflows = rt.last_frame_layer_tier_overflows();
    assert!(
        !overflows.iter().any(|r| r.key == OVERFLOW_TEXT),
        "compact overlay text must not trigger LayerTier overflow, got {overflows:?}"
    );
    // 经 ZResolver 原子包络收口后，浮层域内的 ExternalTexture(+500) 严格钳制在原子包络内，不再触发跨带越界。
    assert!(
        !overflows.iter().any(|r| r.key == OVERFLOW_EXT),
        "compact overlay ExternalTexture must not trigger LayerTier overflow, got {overflows:?}"
    );
    assert!(
        overflows.iter().any(|r| {
            r.key == OVERFLOW_HIT
                && r.band == LayerTier::GlobalIsland
                && r.z_base == z_base
                && r.attempted_z > LayerTier::GLOBAL_ISLAND_MAX
                && r.clamped_z == LayerTier::GLOBAL_ISLAND_MAX
        }),
        "expected overflow record for InteractiveHit, got {overflows:?}"
    );
    assert!(
        overflows.iter().any(|r| {
            r.key == OVERFLOW_BACKDROP
                && r.band == LayerTier::GlobalIsland
                && r.z_base == z_base
                && r.attempted_z == overflow_bd_z
                && r.clamped_z == LayerTier::GLOBAL_ISLAND_MAX
        }),
        "expected overflow record for BackdropRequest, got {overflows:?}"
    );
    let clamped_direct_bd = rt
        .scene()
        .backdrops
        .iter()
        .find(|b| b.node == OVERFLOW_DIRECT_BACKDROP)
        .expect("direct request_backdrop must still be emitted");
    assert_eq!(clamped_direct_bd.z, LayerTier::GLOBAL_ISLAND_MAX);
    assert!(
        overflows.iter().any(|r| {
            r.key == OVERFLOW_DIRECT_BACKDROP
                && r.band == LayerTier::GlobalIsland
                && r.z_base == z_base
                && r.attempted_z == overflow_direct_bd_z
                && r.clamped_z == LayerTier::GLOBAL_ISLAND_MAX
        }),
        "expected overflow record for ViewBuilder::request_backdrop, got {overflows:?}"
    );
}

#[test]
fn overlay_atomic_z_envelope_keeps_text_above_container_within_63_offset() {
    const FLYOUT_KEY: u64 = 0x2198_0001;
    const INNER_CARD: u64 = 0x2198_0002;
    const INNER_TEXT: u64 = 0x2198_0003;
    const INNER_BTN: u64 = 0x2198_0004;

    struct EnvelopeApp;

    impl Application for EnvelopeApp {
        type State = ();

        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {}

        fn reduce(
            &mut self,
            _state: &mut Self::State,
            _event: AppEvent,
            _ctx: &mut AppContext,
        ) -> EventOutcome {
            EventOutcome::new(DirtyFlags::NONE)
        }

        fn view(&mut self, _state: &Self::State, ui: &mut ViewBuilder<'_>) {
            ui.flyout_simple(
                FLYOUT_KEY,
                unbound_app::FlyoutDesc::floating(Vec2::new(60.0, 60.0), 280.0)
                    .with_height(unbound_app::FlyoutExtent::fixed(180.0))
                    .with_kind(unbound_widgets::overlay::OverlayKind::Popover)
                    .with_scroll(unbound_app::FlyoutScrollBody::None)
                    .with_motion(unbound_widgets::OverlayMotionKind::None),
                |popup| {
                    let card_desc = RawNodeDesc::container()
                        .column()
                        .size(240.0, 120.0)
                        .padding(unbound_abi::Edges::all(8.0))
                        .fill_token(u32::from(Token::SURFACE_RAISED.raw()));
                    popup.container(INNER_CARD, card_desc, |card| {
                        card.text_primary(INNER_TEXT, "Atomic Envelope Label", 14.0, 600);
                        card.button(INNER_BTN, unbound_widgets::ButtonDesc::label("Confirm"));
                    });
                },
            );
        }
    }

    let mut rt = AppRuntime::new(EnvelopeApp, Vec2::new(640.0, 420.0));
    rt.set_theme(ThemeKind::Dark);
    rt.frame(1.0 / 60.0);

    let surface_span = rt
        .scene()
        .node_spans
        .get(&FLYOUT_KEY)
        .copied()
        .expect("flyout surface span");
    let min_surface_z = rt.scene().primitives[surface_span.0 as usize..surface_span.1 as usize]
        .iter()
        .map(|p| p.depth_u16())
        .min()
        .expect("flyout surface primitives");
    assert!(min_surface_z >= LayerTier::TRANSIENT_POPUP_BASE);

    let card_surface_key = INNER_CARD
        .wrapping_mul(0x9E37_79B9_7F4A_7C15)
        .wrapping_add(1);
    let card_span = rt
        .scene()
        .node_spans
        .get(&card_surface_key)
        .copied()
        .expect("inner card surface span");
    let max_card_z = rt.scene().primitives[card_span.0 as usize..card_span.1 as usize]
        .iter()
        .map(|p| p.depth_u16())
        .max()
        .expect("inner card primitives");

    let text_span = rt
        .scene()
        .node_spans
        .get(&INNER_TEXT)
        .copied()
        .expect("inner text span");
    let text_prims = &rt.scene().primitives[text_span.0 as usize..text_span.1 as usize];
    assert!(!text_prims.is_empty());
    let min_text_z = text_prims.iter().map(|p| p.depth_u16()).min().unwrap();
    let max_text_z = text_prims.iter().map(|p| p.depth_u16()).max().unwrap();

    assert!(
        max_text_z.saturating_sub(min_surface_z) <= 63,
        "text z={max_text_z} exceeded 63-unit envelope above surface z={min_surface_z}"
    );
    assert!(
        min_text_z > max_card_z,
        "text z={min_text_z} must be strictly above containing card z={max_card_z}"
    );

    let btn_span = rt
        .scene()
        .node_spans
        .get(&INNER_BTN)
        .copied()
        .expect("inner button span");
    for prim in &rt.scene().primitives[btn_span.0 as usize..btn_span.1 as usize] {
        let z = prim.depth_u16();
        assert!(
            z > max_card_z && z.saturating_sub(min_surface_z) <= 63,
            "button z={z} must stay inside compact [surface, surface+63] envelope above card z={max_card_z}"
        );
    }
}

#[test]
fn anchored_flyout_inside_high_z_host_auto_lifts_and_receives_click() {
    const HIGH_Z_HOST: u64 = 0x2198_1001;
    const ANCHOR_BTN: u64 = 0x2198_1002;
    const ANCHORED_FLYOUT: u64 = 0x2198_1003;
    const POPUP_ACTION_BTN: u64 = 0x2198_1004;

    struct HighZAnchorApp;

    impl Application for HighZAnchorApp {
        type State = ();

        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {}

        fn reduce(
            &mut self,
            _state: &mut Self::State,
            _event: AppEvent,
            _ctx: &mut AppContext,
        ) -> EventOutcome {
            EventOutcome::new(DirtyFlags::NONE)
        }

        fn view(&mut self, _state: &Self::State, ui: &mut ViewBuilder<'_>) {
            // 1. 高 Z 宿主容器（z=2_980），内部放置锚点触发按钮。
            let host_desc = RawNodeDesc::container()
                .column()
                .absolute()
                .bounds(40.0, 40.0, 260.0, 180.0)
                .z_index(unbound_abi::LayerDepth::from_packed(unbound_abi::PackedZ(
                    2_980,
                )))
                .portal_root()
                .flags(NodeFlags::INTERACTIVE)
                .fill_token(u32::from(Token::SURFACE_RAISED.raw()));
            ui.container(HIGH_Z_HOST, host_desc, |host| {
                host.button(ANCHOR_BTN, unbound_widgets::ButtonDesc::label("Open Menu"));
            });

            // 2. 锚定到高 Z 宿主内按钮的 Flyout（故意传 WindowOverlay 测试自动钳制 + 抬升）。
            ui.flyout_simple(
                ANCHORED_FLYOUT,
                unbound_app::FlyoutDesc::anchored(
                    ANCHOR_BTN,
                    unbound_widgets::Placement::BottomStart,
                )
                .with_kind(unbound_widgets::overlay::OverlayKind::WindowOverlay)
                .with_width(unbound_app::FlyoutExtent::fixed(180.0))
                .with_height(unbound_app::FlyoutExtent::fixed(80.0)),
                |popup| {
                    popup.button(
                        POPUP_ACTION_BTN,
                        unbound_widgets::ButtonDesc::label("Click Me"),
                    );
                },
            );
        }
    }

    let mut rt = AppRuntime::new(HighZAnchorApp, Vec2::new(640.0, 420.0));
    rt.set_theme(ThemeKind::Dark);
    rt.frame(1.0 / 60.0);

    let flyout_bd = rt
        .scene()
        .backdrops
        .iter()
        .find(|b| b.node == ANCHORED_FLYOUT)
        .expect("anchored flyout backdrop");
    assert!(
        flyout_bd.z >= LayerTier::TRANSIENT_POPUP_BASE,
        "anchored flyout must land at >= POPUP_BASE (10_000), got {}",
        flyout_bd.z
    );

    // 验证弹层内按钮命中热区高于高 Z 宿主且可精确点击命中。
    let btn_hit = rt
        .router()
        .regions()
        .iter()
        .find(|r| r.node == POPUP_ACTION_BTN)
        .expect("popup action button hit region");
    assert!(
        btn_hit.z >= u32::from(LayerTier::TRANSIENT_POPUP_BASE),
        "popup action button hit z={} must be >= POPUP_BASE",
        btn_hit.z
    );
    let center = btn_hit.bounds.center();
    let hit_node = rt.router().pick(center).map(|r| r.node);
    assert_eq!(
        hit_node,
        Some(POPUP_ACTION_BTN),
        "click at popup action button center {:?} must hit POPUP_ACTION_BTN, got {:?}",
        center,
        hit_node
    );
}

/// #2199 回归 ①②：高 Z 宿主（z=2_980）锚定弹层（含误传 `WindowOverlay` 钳制）与多并发
/// `WindowOverlay`/`FloatingChrome` 在 `HeadlessTestHarness` 默认硬门禁下全部通过
/// `OverlayStackAudit` 4 条不变量，且选项中心经 `router.pick` 精确命中。
#[test]
fn overlay_stack_audit_passes_high_z_host_anchored_flyout_and_window_overlays() {
    const HIGH_Z_HOST: u64 = 0x2199_1001;
    const ANCHOR_BTN: u64 = 0x2199_1002;
    const ANCHORED_FLYOUT: u64 = 0x2199_1003;
    const POPUP_ITEM_BTN: u64 = 0x2199_1004;
    const WIN_OVERLAY_A: u64 = 0x2199_1005;
    const WIN_OVERLAY_B: u64 = 0x2199_1006;

    struct RegressionMatrixApp;

    impl Application for RegressionMatrixApp {
        type State = ();

        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {}

        fn reduce(
            &mut self,
            _state: &mut Self::State,
            _event: AppEvent,
            _ctx: &mut AppContext,
        ) -> EventOutcome {
            EventOutcome::new(DirtyFlags::NONE)
        }

        fn view(&mut self, _state: &Self::State, ui: &mut ViewBuilder<'_>) {
            let host_desc = RawNodeDesc::container()
                .column()
                .absolute()
                .bounds(40.0, 40.0, 260.0, 180.0)
                .z_index(unbound_abi::LayerDepth::from_packed(unbound_abi::PackedZ(
                    2_980,
                )))
                .portal_root()
                .flags(NodeFlags::INTERACTIVE)
                .fill_token(u32::from(Token::SURFACE_RAISED.raw()));
            ui.container(HIGH_Z_HOST, host_desc, |host| {
                host.button(ANCHOR_BTN, unbound_widgets::ButtonDesc::label("Trigger"));
            });

            ui.flyout_simple(
                ANCHORED_FLYOUT,
                unbound_app::FlyoutDesc::anchored(
                    ANCHOR_BTN,
                    unbound_widgets::Placement::BottomStart,
                )
                .with_kind(unbound_widgets::overlay::OverlayKind::WindowOverlay)
                .with_width(unbound_app::FlyoutExtent::fixed(180.0))
                .with_height(unbound_app::FlyoutExtent::fixed(72.0)),
                |popup| {
                    popup.button(
                        POPUP_ITEM_BTN,
                        unbound_widgets::ButtonDesc::label("Action Item"),
                    );
                },
            );

            ui.flyout_simple(
                WIN_OVERLAY_A,
                unbound_app::FlyoutDesc::floating_at(Vec2::new(360.0, 40.0))
                    .with_kind(unbound_widgets::overlay::OverlayKind::WindowOverlay)
                    .with_width(unbound_app::FlyoutExtent::fixed(160.0))
                    .with_height(unbound_app::FlyoutExtent::fixed(64.0)),
                |ov| {
                    ov.text(0x2199_1011, "Window Overlay A", TextStyle::default());
                },
            );

            // 与 WIN_OVERLAY_A 部分重叠（避开同级非重叠共享 split_z 合批，见 #2286），
            // 验证重叠 WindowOverlay/FloatingChrome 仍按步长 128 单调递增。
            ui.flyout_simple(
                WIN_OVERLAY_B,
                unbound_app::FlyoutDesc::floating_at(Vec2::new(400.0, 64.0))
                    .with_kind(unbound_widgets::overlay::OverlayKind::FloatingChrome)
                    .with_width(unbound_app::FlyoutExtent::fixed(160.0))
                    .with_height(unbound_app::FlyoutExtent::fixed(64.0)),
                |ov| {
                    ov.text(0x2199_1012, "Floating Chrome B", TextStyle::default());
                },
            );
        }
    }

    let mut harness = unbound_app::HeadlessTestHarness::new(RegressionMatrixApp, 720, 480);
    harness.runtime_mut().set_theme(ThemeKind::Dark);
    harness
        .runtime_mut()
        .context_mut()
        .set_surface_style(unbound_theme::SurfaceStyle::Acrylic);
    // 默认开启 `enforce_overlay_stack_audit`，帧末自动硬断言 4 条不变量。
    let _ = harness.step_frame(1.0 / 60.0);
    assert!(harness.overlay_stack_audit().is_clean());

    let rt = harness.runtime();
    let z_a = rt
        .scene()
        .backdrops
        .iter()
        .find(|b| b.node == WIN_OVERLAY_A)
        .expect("WIN_OVERLAY_A backdrop")
        .z;
    let z_b = rt
        .scene()
        .backdrops
        .iter()
        .find(|b| b.node == WIN_OVERLAY_B)
        .expect("WIN_OVERLAY_B backdrop")
        .z;
    assert!(
        z_a >= LayerTier::GLOBAL_ISLAND_BASE
            && z_b >= z_a + 128
            && z_b <= LayerTier::GLOBAL_ISLAND_MAX - 127,
        "concurrent WindowOverlay/FloatingChrome must step monotonically by 128 within window overlay band: z_a={z_a}, z_b={z_b}"
    );

    let item_hit = rt
        .router()
        .regions()
        .iter()
        .find(|r| r.node == POPUP_ITEM_BTN)
        .expect("POPUP_ITEM_BTN hit region");
    assert_eq!(
        rt.router().pick(item_hit.bounds.center()).map(|r| r.node),
        Some(POPUP_ITEM_BTN),
        "anchored flyout item center must pick POPUP_ITEM_BTN cleanly"
    );
}

/// #2199 回归 ③：DevTools（含 Frame 面板）右上角停靠下拉菜单在 Acrylic 主题下自动降级为
/// 实色 `Token::OVERLAY_BG`（`opacity == 1.0`）、Z 高于子下拉菜单，且各停靠选项中心经
/// `router.pick` 精确命中。
#[test]
fn devtools_frame_panel_dock_dropdown_solid_and_clickable_via_headless_runtime() {
    struct SimpleHostApp;

    impl Application for SimpleHostApp {
        type State = ();

        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {}

        fn reduce(
            &mut self,
            _state: &mut Self::State,
            _event: AppEvent,
            _ctx: &mut AppContext,
        ) -> EventOutcome {
            EventOutcome::new(DirtyFlags::NONE)
        }

        fn view(&mut self, _state: &Self::State, ui: &mut ViewBuilder<'_>) {
            ui.text(0x2199_2001, "Host App", TextStyle::default());
        }
    }

    let mut harness = unbound_app::HeadlessTestHarness::new(SimpleHostApp, 1280, 800);
    harness.runtime_mut().set_theme(ThemeKind::Dark);
    harness
        .runtime_mut()
        .context_mut()
        .set_surface_style(unbound_theme::SurfaceStyle::Acrylic);
    assert!(harness.runtime_mut().toggle_devtools());
    {
        let dt = harness.runtime_mut().devtools_state_mut();
        dt.active_panel = unbound_devtools::DevToolsPanel::Frame;
        dt.dock_menu_open = true;
    }
    let _ = harness.step_frame(1.0 / 60.0);
    assert!(harness.overlay_stack_audit().is_clean());

    let rt = harness.runtime();
    let dock_menu_key = unbound_devtools::devtools_dock_menu_key();
    let dock_menu_hit = rt
        .router()
        .regions()
        .iter()
        .find(|r| r.node == dock_menu_key)
        .expect("DevTools dock menu hit region");
    let dock_rect = dock_menu_hit.bounds;

    let dock_bg = rt
        .scene()
        .primitives
        .iter()
        .find(|p| {
            p.prim_type() == unbound_gpu::PrimType::RoundedRect
                && (p.fill_token_or_uv == u32::from(Token::OVERLAY_BG.raw())
                    || p.fill_token_or_uv == u32::from(Token::ACRYLIC_FALLBACK.raw()))
                && p.depth_u16() >= unbound_devtools::DevToolsZLayer::ToolbarDropdown.z()
                && (p.size[0] - dock_rect.width()).abs() <= 2.0
                && (p.size[1] - dock_rect.height()).abs() <= 2.0
        })
        .expect("DevTools dock menu solid OVERLAY_BG surface primitive");
    assert!(
        dock_bg.opacity() >= 0.999,
        "DevTools dock menu under Acrylic with supports_backdrop=false must degrade to solid opacity 1.0, got {}",
        dock_bg.opacity()
    );
    assert!(
        dock_bg.depth_u16() >= unbound_devtools::DevToolsZLayer::ToolbarDropdown.z(),
        "DevTools dock menu z={} must be >= ToolbarDropdown ({})",
        dock_bg.depth_u16(),
        unbound_devtools::DevToolsZLayer::ToolbarDropdown.z()
    );
    assert!(
        unbound_devtools::DevToolsZLayer::ToolbarDropdown.z()
            > unbound_devtools::DevToolsZLayer::SubDropdown.z()
    );

    for side in [
        unbound_devtools::DevToolsDockSide::Right,
        unbound_devtools::DevToolsDockSide::Bottom,
        unbound_devtools::DevToolsDockSide::Left,
        unbound_devtools::DevToolsDockSide::Undocked,
    ] {
        let opt_key = unbound_devtools::devtools_dock_option_key(side);
        let opt_hit = rt
            .router()
            .regions()
            .iter()
            .find(|r| r.node == opt_key)
            .expect("DevTools dock option hit region");
        let picked = rt.router().pick(opt_hit.bounds.center()).map(|r| r.node);
        assert_eq!(
            picked,
            Some(opt_key),
            "DevTools dock option {side:?} center {:?} must pick self, got {picked:?}",
            opt_hit.bounds.center()
        );
    }
}

/// #2199 回归 ④：Exploded View HUD 与 Inspector 在 Acrylic 模式下（`supports_backdrop = false`）
/// 全部降级实色且不产生任何幽灵透明底板，通过 `HeadlessTestHarness` 默认 `OverlayStackAudit`。
#[test]
fn exploded_hud_and_inspector_under_acrylic_emit_no_ghost_surfaces() {
    struct LayeredApp;

    impl Application for LayeredApp {
        type State = ();

        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {}

        fn reduce(
            &mut self,
            _state: &mut Self::State,
            _event: AppEvent,
            _ctx: &mut AppContext,
        ) -> EventOutcome {
            EventOutcome::new(DirtyFlags::NONE)
        }

        fn view(&mut self, _state: &Self::State, ui: &mut ViewBuilder<'_>) {
            ui.container(
                0x2199_3001,
                RawNodeDesc::container()
                    .column()
                    .fill_token(u32::from(Token::SURFACE.raw())),
                |col| {
                    col.button(
                        0x2199_3002,
                        unbound_widgets::ButtonDesc::label("Inspect Me"),
                    );
                },
            );
        }
    }

    let mut harness = unbound_app::HeadlessTestHarness::new(LayeredApp, 1024, 720);
    harness.runtime_mut().set_theme(ThemeKind::Dark);
    harness
        .runtime_mut()
        .context_mut()
        .set_surface_style(unbound_theme::SurfaceStyle::Acrylic);

    // 1. 开启 Inspector 叠加层并步进帧：通过 OverlayStackAudit 零幽灵透明底板门禁。
    assert!(harness.runtime_mut().toggle_inspector());
    let _ = harness.step_frame(1.0 / 60.0);
    assert!(harness.overlay_stack_audit().is_clean());
    assert!(!harness.runtime_mut().toggle_inspector());

    // 2. 开启 Exploded View HUD（需先激活 DevTools）并步进帧：通过 OverlayStackAudit。
    assert!(harness.runtime_mut().toggle_devtools());
    harness.runtime_mut().set_exploded_view_enabled(true);
    let _ = harness.step_frame(1.0 / 60.0);
    assert!(harness.overlay_stack_audit().is_clean());
    assert!(
        harness
            .runtime()
            .scene()
            .overlay_surface_audits
            .iter()
            .all(|rec| rec.resolved_fill_opacity >= 0.5
                || harness
                    .runtime()
                    .scene()
                    .backdrops
                    .iter()
                    .any(|b| b.node == rec.node)),
        "no Exploded HUD / DevTools overlay surface may emit fill_opacity < 0.5 without BackdropRequest"
    );
}

/// #2207 Review 回归：浮层域（`z_base >= PORTAL_Z_BASE`）内子容器设置显式 sub-portal `z_index`
/// （例如 `z_index(120)`）时，`depth_z` 与 `surface_depth_z` 必须钳制在 `+52` 以内，
/// 严禁击穿 `[z_base, z_base + 63]` 原子包络或反压内部子文本，且通过 `OverlayStackAudit`。
#[test]
fn portal_child_sub_portal_z_index_clamped_within_atomic_envelope() {
    const FLYOUT_KEY: u64 = 0x2207_4001;
    const SUB_Z_CONTAINER: u64 = 0x2207_4002;
    const INNER_TEXT: u64 = 0x2207_4003;

    struct PortalSubZApp;

    impl Application for PortalSubZApp {
        type State = ();

        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {}

        fn reduce(
            &mut self,
            _state: &mut Self::State,
            _event: AppEvent,
            _ctx: &mut AppContext,
        ) -> EventOutcome {
            EventOutcome::new(DirtyFlags::NONE)
        }

        fn view(&mut self, _state: &Self::State, ui: &mut ViewBuilder<'_>) {
            ui.flyout_simple(
                FLYOUT_KEY,
                unbound_app::FlyoutDesc::floating_at(Vec2::new(80.0, 80.0))
                    .with_width(unbound_app::FlyoutExtent::fixed(220.0))
                    .with_height(unbound_app::FlyoutExtent::fixed(96.0)),
                |popup| {
                    // 显式设置较大 sub-portal z_index(120)，验证浮层域内自动钳制至 +52。
                    let sub_desc = RawNodeDesc::container()
                        .column()
                        .z_index(unbound_abi::LayerDepth::local(120))
                        .flags(NodeFlags::INTERACTIVE)
                        .fill_token(u32::from(Token::SURFACE_RAISED.raw()));
                    popup.container(SUB_Z_CONTAINER, sub_desc, |inner| {
                        inner.text(INNER_TEXT, "Clamped Text", TextStyle::default());
                    });
                },
            );
        }
    }

    let mut harness = unbound_app::HeadlessTestHarness::new(PortalSubZApp, 640, 420);
    harness.runtime_mut().set_theme(ThemeKind::Dark);
    let _ = harness.step_frame(1.0 / 60.0);
    assert!(harness.overlay_stack_audit().is_clean());

    let rt = harness.runtime();
    let flyout_span = rt
        .scene()
        .node_spans
        .get(&FLYOUT_KEY)
        .copied()
        .expect("flyout surface span");
    let base_z = rt.scene().primitives[flyout_span.0 as usize..flyout_span.1 as usize]
        .iter()
        .map(|p| p.depth_u16())
        .min()
        .expect("flyout base z");

    let surf_key = SUB_Z_CONTAINER
        .wrapping_mul(0x9E37_79B9_7F4A_7C15)
        .wrapping_add(1);
    let surf_span = rt
        .scene()
        .node_spans
        .get(&surf_key)
        .copied()
        .expect("sub-z container BoxSurface span");
    let surf_max_z = rt.scene().primitives[surf_span.0 as usize..surf_span.1 as usize]
        .iter()
        .map(|p| p.depth_u16())
        .max()
        .expect("sub-z container BoxSurface z");

    let text_span = rt
        .scene()
        .node_spans
        .get(&INNER_TEXT)
        .copied()
        .expect("inner text span");
    let text_min_z = rt.scene().primitives[text_span.0 as usize..text_span.1 as usize]
        .iter()
        .map(|p| p.depth_u16())
        .min()
        .expect("inner text z");

    assert!(
        surf_max_z <= base_z.saturating_add(52),
        "sub-portal container z={surf_max_z} must be clamped to <= base_z+52 ({})",
        base_z.saturating_add(52)
    );
    assert!(
        text_min_z > surf_max_z && text_min_z <= base_z.saturating_add(63),
        "inner text z={text_min_z} must sit strictly above sub-portal container z={surf_max_z} and within +63 envelope"
    );
}

/// #2228 L2 回归：
/// 1. `WindowContentOverlay`（`z=1020`）内部携带 `ExternalImage`、`ProceduralGrid`、`Checkerboard`、
///    `Text` 与嵌套容器时，所有图元深度严格钳制在 `[1020, 1083]` 原子包络内，杜绝 `1020+690=1710` 跨层击穿；
/// 2. 同帧挂载两个重叠的 `FloatingSurface`（`OverlayKind::FloatingChrome`）时，起始基线自动抬升至
///    `>= 1020 + 128 = 1148` 与 `>= 1276`，且 `BoxSurface` / `BoxOutline` / `InteractiveHit` 跟随
///    `local_z_offset` 正确随合批 `z_base` 同步抬升，彻底覆盖 `WindowContentOverlay` 内媒体；
/// 3. 非 Portal 卡片容器（`SurfaceChrome::card`）不再将 `chrome.z` 写死为 `0`，而是沿用容器有效 `surface_z`。
#[test]
fn l2_window_content_overlay_media_clamped_below_floating_surface() {
    const CARD_KEY: u64 = 0x2228_0001;
    const CARD_TEXT_KEY: u64 = 0x2228_0002;
    const WCO_KEY: u64 = 0x2228_0100;
    const WCO_INNER_BOX: u64 = 0x2228_0101;
    const WCO_EXT_IMG: u64 = 0x2228_0102;
    const WCO_GRID: u64 = 0x2228_0103;
    const WCO_CHECKER: u64 = 0x2228_0104;
    const WCO_TEXT: u64 = 0x2228_0105;
    const FLOAT_A_KEY: u64 = 0x2228_0200;
    const FLOAT_A_BOX: u64 = 0x2228_0201;
    const FLOAT_A_TEXT: u64 = 0x2228_0202;
    const FLOAT_B_KEY: u64 = 0x2228_0300;
    const FLOAT_B_TEXT: u64 = 0x2228_0301;

    struct OverlayZResolverRegressionApp;

    impl Application for OverlayZResolverRegressionApp {
        type State = ();

        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {}

        fn reduce(
            &mut self,
            _state: &mut Self::State,
            _event: AppEvent,
            _ctx: &mut AppContext,
        ) -> EventOutcome {
            EventOutcome::new(DirtyFlags::NONE)
        }

        fn view(&mut self, _state: &Self::State, ui: &mut ViewBuilder<'_>) {
            // 非 Portal 普通流式卡片容器，用于验证 SurfaceChrome 保留容器有效 surface_z（而非 0）。
            let root_desc = RawNodeDesc::container()
                .column()
                .width(Dim::px(900.0))
                .height(Dim::px(600.0))
                .fill_token(u32::from(Token::SURFACE.raw()));
            ui.container(0x2228_0000, root_desc, |root| {
                root.card(
                    CARD_KEY,
                    CardDesc::new(Rect::new(0.0, 0.0, 260.0, 120.0)),
                    |card| {
                        card.text(CARD_TEXT_KEY, "Flow Card", TextStyle::default());
                    },
                );
            });

            // 窗口级内容覆盖层（关闭背景剔除以在同帧验证非 Portal 卡片与浮层共存）。
            let wco_desc = WindowContentOverlayDesc::new(WCO_KEY)
                .below_title_bar()
                .opaque_occludes_background(false);
            ui.window_content_overlay(wco_desc, |ov, _bounds| {
                let inner = RawNodeDesc::container()
                    .column()
                    .width(Dim::px(500.0))
                    .height(Dim::px(400.0))
                    .fill_token(u32::from(Token::SURFACE_RAISED.raw()))
                    .border(u32::from(Token::CARD_BORDER.raw()), 1.0)
                    .flags(NodeFlags::INTERACTIVE);
                ov.container(WCO_INNER_BOX, inner, |body| {
                    body.image_external(
                        WCO_EXT_IMG,
                        ExternalTextureHandle(99),
                        Vec2::new(240.0, 160.0),
                        unbound_widgets::ObjectFit::Contain,
                    );
                    body.procedural_grid(
                        WCO_GRID,
                        unbound_widgets::ProceduralGridDesc::new(Rect::new(0.0, 0.0, 160.0, 90.0)),
                    );
                    body.checkerboard(
                        WCO_CHECKER,
                        unbound_widgets::CheckerboardDesc::new(Rect::new(0.0, 0.0, 120.0, 80.0)),
                    );
                    body.text(WCO_TEXT, "Overlay Media Title", TextStyle::default());
                });
            });

            // 两个重叠的 FloatingSurface（FloatingChrome）：验证相对 WindowContentOverlay 自动抬升并合批。
            let float_a = FloatingSurfaceDesc::new(Vec2::new(120.0, 120.0))
                .with_width(FlyoutExtent::fixed(240.0))
                .with_height(FlyoutExtent::fixed(120.0));
            ui.floating_surface(FLOAT_A_KEY, float_a, |fs| {
                let inner_box = RawNodeDesc::container()
                    .column()
                    .width(Dim::px(200.0))
                    .height(Dim::px(80.0))
                    .fill_token(u32::from(Token::SURFACE_RAISED.raw()))
                    .border(u32::from(Token::CARD_BORDER.raw()), 1.0)
                    .flags(NodeFlags::INTERACTIVE);
                fs.container(FLOAT_A_BOX, inner_box, |b| {
                    b.text(FLOAT_A_TEXT, "Floating Panel A", TextStyle::default());
                });
            });

            let float_b = FloatingSurfaceDesc::new(Vec2::new(160.0, 150.0))
                .with_width(FlyoutExtent::fixed(240.0))
                .with_height(FlyoutExtent::fixed(120.0));
            ui.floating_surface(FLOAT_B_KEY, float_b, |fs| {
                fs.text(FLOAT_B_TEXT, "Floating Panel B", TextStyle::default());
            });
        }
    }

    let mut harness =
        unbound_app::HeadlessTestHarness::new(OverlayZResolverRegressionApp, 900, 600);
    harness.runtime_mut().set_theme(ThemeKind::Dark);
    let _ = harness.step_frame(1.0 / 60.0);
    assert!(
        harness.overlay_stack_audit().is_clean(),
        "OverlayStackAudit must stay clean with WindowContentOverlay + FloatingSurface"
    );

    let rt = harness.runtime();
    let scene = rt.scene();

    // 1. WindowContentOverlay 注册在 OverlayStack 中且基准 Z 对齐 WORKSPACE_Z_WINDOW_CONTENT_OVERLAY（1152）。
    assert!(
        rt.overlays()
            .stack()
            .entries()
            .iter()
            .any(|e| e.node == WCO_KEY),
        "WindowContentOverlay must be registered in OverlayStack"
    );
    let wco_z = WINDOW_CONTENT_OVERLAY_Z_BASE;
    assert_eq!(wco_z, unbound_widgets::WORKSPACE_Z_WINDOW_CONTENT_OVERLAY);
    assert_eq!(
        unbound_abi::LayerTier::classify(wco_z),
        unbound_abi::LayerTier::PageChrome
    );

    // 2. WindowContentOverlay 内部所有媒体、表面与文本均严格钳制在 [1020, 1083]。
    let span_max_z = |key: u64| -> u16 {
        let span = scene
            .node_spans
            .get(&key)
            .copied()
            .unwrap_or_else(|| panic!("missing span for node {key:#x}"));
        scene.primitives[span.0 as usize..span.1 as usize]
            .iter()
            .map(|p| p.depth_u16())
            .max()
            .unwrap_or_else(|| panic!("empty primitives for node {key:#x}"))
    };
    let span_min_z = |key: u64| -> u16 {
        let span = scene
            .node_spans
            .get(&key)
            .copied()
            .unwrap_or_else(|| panic!("missing span for node {key:#x}"));
        scene.primitives[span.0 as usize..span.1 as usize]
            .iter()
            .map(|p| p.depth_u16())
            .min()
            .unwrap_or_else(|| panic!("empty primitives for node {key:#x}"))
    };

    for (label, key) in [
        ("ExternalImage", WCO_EXT_IMG),
        ("ProceduralGrid", WCO_GRID),
        ("Checkerboard", WCO_CHECKER),
        ("OverlayText", WCO_TEXT),
    ] {
        let min_z = span_min_z(key);
        let max_z = span_max_z(key);
        assert!(
            min_z >= wco_z && max_z <= wco_z + 63,
            "{label} z range [{min_z}, {max_z}] must stay inside [{wco_z}, {}] (no 1710 breakout)",
            wco_z + 63
        );
    }

    // 3. 两个 FloatingSurface 自动抬升至 >= 1020 + 128 = 1148 及 >= 1276，
    //    且内部 BoxSurface / Text 跟随合批 z_base 同步抬升，严格高于 WindowContentOverlay 媒体。
    let float_a_min = span_min_z(FLOAT_A_KEY);
    let float_a_text_min = span_min_z(FLOAT_A_TEXT);
    let float_b_min = span_min_z(FLOAT_B_KEY);
    let float_b_text_min = span_min_z(FLOAT_B_TEXT);
    assert!(
        float_a_min >= wco_z + 128,
        "FloatingSurface A z={float_a_min} must be lifted >= {}",
        wco_z + 128
    );
    assert!(
        float_a_text_min > float_a_min && float_a_text_min <= float_a_min + 63,
        "FloatingSurface A text z={float_a_text_min} must sit inside A's atomic envelope"
    );
    assert!(
        float_b_min >= float_a_min + 128,
        "overlapping FloatingSurface B z={float_b_min} must step >= A + 128"
    );
    assert!(
        float_b_text_min > float_b_min && float_b_text_min <= float_b_min + 63,
        "FloatingSurface B text z={float_b_text_min} must sit inside B's atomic envelope"
    );

    // 验证 FloatingSurface A 内部容器的 BoxSurface（derived key）也随合批 z_base 同步抬升。
    let float_a_box_surf = FLOAT_A_BOX
        .wrapping_mul(0x9E37_79B9_7F4A_7C15)
        .wrapping_add(1);
    let float_a_box_surf_z = span_min_z(float_a_box_surf);
    assert!(
        float_a_box_surf_z >= float_a_min && float_a_box_surf_z <= float_a_min + 52,
        "FloatingSurface A inner BoxSurface z={float_a_box_surf_z} must rebase cleanly with entry.z_base={float_a_min}"
    );

    // 4. 非 Portal 卡片容器的 SurfaceChrome 不再被清零为 0，而是保留容器有效 surface_z (<= 680)。
    let card_min_z = span_min_z(CARD_KEY);
    assert!(
        card_min_z > 0 && card_min_z <= 680,
        "non-portal SurfaceChrome card z={card_min_z} must preserve container surface_z (> 0, <= 680)"
    );
}

/// #2230 复合叠层场景：`WindowContentOverlay` 内含高饱和 `Image` / `ExternalImage` / `Video`，
/// 同帧叠加 2 个重叠 `FloatingSurface` + 2 个重叠 `Flyout` + 1 个 `StandardModal`（共 5 层并发亚克力 Backdrop）。
mod composite_wco_five_backdrop_regression {
    use super::*;
    use std::collections::BTreeSet;
    use unbound_app::{
        FloatingSurfaceDesc, FlyoutDesc, FlyoutExtent, ModalSizePreset, StandardModal,
        VideoSurfaceDesc, VideoSurfaceHandle, WINDOW_CONTENT_OVERLAY_Z_BASE,
        WindowContentOverlayDesc,
    };
    use unbound_asset::{VideoColorSpace, VideoFramePayload, VideoPixelFormat};
    use unbound_gpu::MAX_BACKDROP_TIERS;
    use unbound_theme::SurfaceStyle;
    use unbound_widgets::{ImageDesc, ObjectFit, OverlayKind};

    const WCO_KEY: u64 = 0x2230_5001;
    const WCO_ROW: u64 = 0x2230_5002;
    const WCO_IMG: u64 = 0x2230_5003;
    const WCO_EXT_IMG: u64 = 0x2230_5004;
    const WCO_VIDEO: u64 = 0x2230_5005;

    const FLOAT_A_KEY: u64 = 0x2230_5101;
    const FLOAT_A_TEXT: u64 = 0x2230_5102;
    const FLOAT_B_KEY: u64 = 0x2230_5111;
    const FLOAT_B_TEXT: u64 = 0x2230_5112;

    const FLYOUT_A_KEY: u64 = 0x2230_5201;
    const FLYOUT_A_TEXT: u64 = 0x2230_5202;
    const FLYOUT_B_KEY: u64 = 0x2230_5211;
    const FLYOUT_B_TEXT: u64 = 0x2230_5212;

    const MODAL_KEY: u64 = 0x2230_5301;
    const MODAL_TEXT: u64 = 0x2230_5302;

    #[derive(Default)]
    struct CompositeFiveBackdropApp {
        yellow_ext: Option<ExternalTextureHandle>,
        video_handle: Option<VideoSurfaceHandle>,
    }

    impl CompositeFiveBackdropApp {
        fn ensure_media_uploaded(rt: &mut AppRuntime<Self>) {
            if rt.application().yellow_ext.is_none() {
                let mut rgba = Vec::with_capacity(64 * 64 * 4);
                for _ in 0..(64 * 64) {
                    rgba.extend_from_slice(&[255, 220, 20, 255]);
                }
                let handle = rt.asset_hub_mut().upload_external_rgba8(64, 64, true, rgba);
                rt.application_mut().yellow_ext = Some(handle);
                rt.invalidate();
            }
            if rt.application().video_handle.is_none() {
                let vh = rt.asset_hub_mut().create_video_surface();
                let bytes = VideoPixelFormat::Nv12.estimated_source_vram_bytes(64, 64) as usize;
                let frame = VideoFramePayload::from_nv12(
                    64,
                    64,
                    VideoColorSpace::bt709_limited(),
                    0,
                    vec![220u8; bytes],
                )
                .expect("valid nv12 frame");
                rt.asset_hub_mut()
                    .submit_video_frame(vh, frame)
                    .expect("submit video frame");
                rt.application_mut().video_handle = Some(vh);
                rt.invalidate();
            }
        }
    }

    impl Application for CompositeFiveBackdropApp {
        type State = ();

        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {}

        fn reduce(
            &mut self,
            _state: &mut Self::State,
            _event: AppEvent,
            _ctx: &mut AppContext,
        ) -> EventOutcome {
            EventOutcome::new(DirtyFlags::NONE)
        }

        fn view(&mut self, _state: &Self::State, ui: &mut ViewBuilder<'_>) {
            let yellow_ext = self.yellow_ext;
            let video_handle = self.video_handle;

            // 1. 全窗 WindowContentOverlay（z_base = 1020），内部并排铺满高饱和 Image / ExternalImage / Video。
            let wco = WindowContentOverlayDesc::new(WCO_KEY)
                .full_window()
                .opaque_occludes_background(true);
            let _ = ui.window_content_overlay(wco, |ov, bounds| {
                let row = RawNodeDesc::container()
                    .row()
                    .width(Dim::px(bounds.width().max(1.0)))
                    .height(Dim::px(bounds.height().max(1.0)))
                    .fill_rgba([240, 30, 30, 255]);
                ov.container(WCO_ROW, row, |r| {
                    let img_desc = ImageDesc::new(
                        Rect::new(0.0, 0.0, 300.0, 600.0),
                        Vec2::new(300.0, 600.0),
                        0,
                    );
                    r.image(WCO_IMG, img_desc);

                    let ext_handle = yellow_ext.unwrap_or(ExternalTextureHandle(77));
                    r.image_external(
                        WCO_EXT_IMG,
                        ext_handle,
                        Vec2::new(300.0, 600.0),
                        ObjectFit::Fill,
                    );

                    if let Some(vh) = video_handle {
                        r.video_surface(
                            WCO_VIDEO,
                            VideoSurfaceDesc::new(vh, Vec2::new(300.0, 600.0)),
                        );
                    }
                });
            });

            // 2. 第 1 / 2 层 Backdrop：两个轻微重叠的亚克力 FloatingSurface（强制拆出 2 个不同 WindowOverlay split_z）。
            let float_a = FloatingSurfaceDesc::new(Vec2::new(30.0, 30.0))
                .with_width(FlyoutExtent::fixed(240.0))
                .with_height(FlyoutExtent::fixed(130.0));
            ui.floating_surface(FLOAT_A_KEY, float_a, |fs| {
                fs.text_primary(FLOAT_A_TEXT, "Float A", 13.0, 500);
            });

            let float_b = FloatingSurfaceDesc::new(Vec2::new(240.0, 40.0))
                .with_width(FlyoutExtent::fixed(280.0))
                .with_height(FlyoutExtent::fixed(130.0));
            ui.floating_surface(FLOAT_B_KEY, float_b, |fs| {
                fs.text_primary(FLOAT_B_TEXT, "Float B", 13.0, 500);
            });

            // 3. 第 3 / 4 层 Backdrop：两个轻微重叠的亚克力 Flyout（强制拆出 2 个不同 Popup split_z）。
            let flyout_a = FlyoutDesc::floating_at(Vec2::new(340.0, 430.0))
                .with_kind(OverlayKind::Popover)
                .with_width(FlyoutExtent::fixed(240.0))
                .with_height(FlyoutExtent::fixed(130.0));
            let _ = ui.flyout(FLYOUT_A_KEY, flyout_a, |fl| {
                fl.body(|v| {
                    v.text_primary(FLYOUT_A_TEXT, "Flyout A", 13.0, 500);
                });
            });

            let flyout_b = FlyoutDesc::floating_at(Vec2::new(550.0, 440.0))
                .with_kind(OverlayKind::Popover)
                .with_width(FlyoutExtent::fixed(260.0))
                .with_height(FlyoutExtent::fixed(130.0));
            let _ = ui.flyout(FLYOUT_B_KEY, flyout_b, |fl| {
                fl.body(|v| {
                    v.text_primary(FLYOUT_B_TEXT, "Flyout B", 13.0, 500);
                });
            });

            // 4. 第 5 层并发 Backdrop：StandardModal（LayerTier::ModalStack），触发 MAX_BACKDROP_TIERS=4 自动降级为不透明 Solid 实底。
            let modal = StandardModal::new(MODAL_KEY, ModalSizePreset::Sm).title("Modal Layer");
            let _ = ui.modal(modal, |body| {
                body.text_primary(MODAL_TEXT, "Modal Content", 13.0, 400);
            });
        }
    }

    #[test]
    fn l2_composite_wco_media_and_five_backdrop_overlays_pass_audit_and_ordering() {
        let mut rt = AppRuntime::new(CompositeFiveBackdropApp::default(), Vec2::new(900.0, 600.0));
        rt.set_theme(ThemeKind::Dark);
        rt.context_mut().set_surface_style(SurfaceStyle::Acrylic);
        CompositeFiveBackdropApp::ensure_media_uploaded(&mut rt);
        rt.frame(1.0 / 60.0);

        // 1. 7 项浮层栈帧审计全部零违例。
        rt.last_frame_overlay_audit().assert_clean();

        // 2. 去重正值 BackdropRequest split_z 严守 MAX_BACKDROP_TIERS = 4。
        let distinct_z: BTreeSet<u16> = rt
            .scene()
            .backdrops
            .iter()
            .filter(|b| b.z > 0)
            .map(|b| b.z)
            .collect();
        assert_eq!(
            distinct_z.len(),
            MAX_BACKDROP_TIERS,
            "5 concurrent acrylic overlays must retain exactly MAX_BACKDROP_TIERS={MAX_BACKDROP_TIERS} backdrop splits, got {distinct_z:?}"
        );

        // 3. WindowContentOverlay 内媒体全部钳制在 [1020, 1083]，严格低于所有上层浮层底板。
        let span_range = |key: u64| -> (u16, u16) {
            let (s, e) = rt.scene().node_spans[&key];
            let sl = &rt.scene().primitives[s as usize..e as usize];
            let min_z = sl.iter().map(|p| p.depth_u16()).min().expect("min z");
            let max_z = sl.iter().map(|p| p.depth_u16()).max().expect("max z");
            (min_z, max_z)
        };
        let wco_base = WINDOW_CONTENT_OVERLAY_Z_BASE;
        let mut wco_max = 0u16;
        for media_key in [WCO_IMG, WCO_EXT_IMG, WCO_VIDEO] {
            let (lo, hi) = span_range(media_key);
            assert!(
                lo >= wco_base && hi <= wco_base + 63,
                "WCO media {media_key:#x} range [{lo}, {hi}] escaped [{wco_base}, {}]",
                wco_base + 63
            );
            wco_max = wco_max.max(hi);
        }

        let (float_a_min, _) = span_range(FLOAT_A_KEY);
        let (float_b_min, _) = span_range(FLOAT_B_KEY);
        let (flyout_a_min, _) = span_range(FLYOUT_A_KEY);
        let (flyout_b_min, _) = span_range(FLYOUT_B_KEY);
        assert!(
            wco_max < float_a_min,
            "WCO max {wco_max} must be < Float A {float_a_min}"
        );
        assert!(
            float_a_min < float_b_min,
            "Float A {float_a_min} must be < Float B {float_b_min}"
        );
        assert!(
            float_b_min < flyout_a_min,
            "Float B {float_b_min} must be < Flyout A {flyout_a_min}"
        );
        assert!(
            flyout_a_min < flyout_b_min,
            "Flyout A {flyout_a_min} must be < Flyout B {flyout_b_min}"
        );
    }

    #[cfg(feature = "offscreen-test")]
    #[test]
    fn l3_offscreen_composite_wco_media_and_five_backdrop_overlays_preserve_backgrounds() {
        use unbound_app::testing::{OffscreenInitError, OffscreenTestHarness};

        let mut harness =
            match OffscreenTestHarness::try_new(CompositeFiveBackdropApp::default(), 900, 600) {
                Ok(h) => h.with_on_before_render(|rt| {
                    rt.set_theme(ThemeKind::Dark);
                    rt.context_mut().set_surface_style(SurfaceStyle::Acrylic);
                    CompositeFiveBackdropApp::ensure_media_uploaded(rt);
                }),
                Err(OffscreenInitError::NoVulkanDevice(reason)) => {
                    eprintln!("skipping L3 composite overlay pixel test: {reason}");
                    return;
                }
                Err(err) => panic!("OffscreenTestHarness init failed: {err}"),
            };

        // 首帧挂载全部浮层并启动入场动效，次帧推进 0.5s 令 PopupSlide / ModalScale 进入稳态再做像素断言。
        let _ = harness
            .render_frame(1.0 / 60.0)
            .expect("render initial composite WCO + 5-backdrop overlay frame");
        let frame = harness
            .render_frame(0.5)
            .expect("render steady-state composite WCO + 5-backdrop overlay scene");
        harness.runtime().last_frame_overlay_audit().assert_clean();

        let sample = |x: u32, y: u32| -> [u8; 3] {
            let idx = ((y * frame.width + x) * 4) as usize;
            [frame.rgba[idx], frame.rgba[idx + 1], frame.rgba[idx + 2]]
        };

        // 1. 参照点：WindowContentOverlay 中未被浮层面板遮挡的亮黄色 ExternalImage 区域 (450, 18)
        //    （受 StandardModal 全窗半透明暗幕调制后仍呈高饱和黄色，如 [187, 160, 11]）。
        let ref_yellow = sample(450, 18);
        assert!(
            ref_yellow[0] > 150
                && ref_yellow[1] > 130
                && ref_yellow[2] < 50
                && i32::from(ref_yellow[0]) - i32::from(ref_yellow[2]) > 120,
            "reference WCO yellow ExternalImage at (450, 18) must remain saturated yellow under modal scrim, got {ref_yellow:?}"
        );

        let entry_bounds = |key: u64| -> Rect {
            harness
                .runtime()
                .overlays()
                .stack()
                .entries()
                .iter()
                .find(|e| e.node == key)
                .unwrap_or_else(|| panic!("overlay entry {key:#x} missing from OverlayStack"))
                .bounds
        };

        // 2. FloatingSurface B 非文字背景区域（右下角内侧，避开左上角文字），正下方是亮黄色 ExternalImage。
        //    必须呈现深色亚克力底板而非被底层亮黄色直接覆盖（R 通道与黄蓝色差显著低于暴露媒体）。
        let float_b_bounds = entry_bounds(FLOAT_B_KEY);
        let fbx = (float_b_bounds.max().x - 24.0).clamp(310.0, 590.0).round() as u32;
        let fby = (float_b_bounds.max().y - 16.0).round() as u32;
        let float_b_bg = sample(fbx, fby);
        assert!(
            float_b_bg[0] < ref_yellow[0].saturating_sub(40)
                && i32::from(float_b_bg[0]) - i32::from(float_b_bg[2]) < 90,
            "WCO yellow media bled through FloatingSurface B background at ({fbx}, {fby}) bounds={float_b_bounds:?}: bg={float_b_bg:?}, ref={ref_yellow:?}"
        );

        // 3. Flyout A 非文字背景区域（右下角内侧，避开左上角文字），正下方是亮黄色 ExternalImage。
        let flyout_a_bounds = entry_bounds(FLYOUT_A_KEY);
        let fax = (flyout_a_bounds.max().x - 24.0).clamp(310.0, 590.0).round() as u32;
        let fay = (flyout_a_bounds.max().y - 16.0).round() as u32;
        let flyout_a_bg = sample(fax, fay);
        assert!(
            flyout_a_bg[0] < ref_yellow[0].saturating_sub(40)
                && i32::from(flyout_a_bg[0]) - i32::from(flyout_a_bg[2]) < 90,
            "WCO yellow media bled through Flyout A background at ({fax}, {fay}) bounds={flyout_a_bounds:?}: bg={flyout_a_bg:?}, ref={ref_yellow:?}"
        );

        // 4. StandardModal（第 5 层并发 Backdrop，自动降级为不透明 Solid ACRYLIC_FALLBACK）
        //    非文字背景区域（模态框右下角内侧避开标题与正文），正下方是亮黄色 ExternalImage。
        let modal_bounds = entry_bounds(MODAL_KEY);
        let mx = (modal_bounds.max().x - 24.0).round() as u32;
        let my = (modal_bounds.max().y - 24.0).round() as u32;
        let modal_bg = sample(mx, my);
        assert!(
            modal_bg[0] < 110 && modal_bg[1] < 110 && modal_bg[2] < 110,
            "5th-tier StandardModal degraded solid background at ({mx}, {my}) bounds={modal_bounds:?} must stay opaque dark (no yellow/mid-layer bleed), got {modal_bg:?}"
        );
    }
}

mod overlay_review_regressions {
    use super::*;
    use unbound_app::{FloatingSurfaceDesc, FlyoutExtent, WindowContentOverlayDesc};
    use unbound_widgets::{
        CommandPaletteDesc, CommandPaletteState, ContextMenuState, MenuDesc, MenuItem,
    };

    const WCO_HIGH_KEY: u64 = 0x7100_0001;
    const FLOAT_HIGH_KEY: u64 = 0x7100_0002;
    const CTX_MENU_KEY: u64 = 0x7100_0010;
    const CMD_PALETTE_KEY: u64 = 0x7100_0020;

    struct HighWcoZApp;

    impl Application for HighWcoZApp {
        type State = ();

        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {}

        fn reduce(
            &mut self,
            _state: &mut Self::State,
            _event: AppEvent,
            _ctx: &mut AppContext,
        ) -> EventOutcome {
            EventOutcome::new(DirtyFlags::NONE)
        }

        fn view(&mut self, _state: &Self::State, ui: &mut ViewBuilder<'_>) {
            let mut wco = WindowContentOverlayDesc::new(WCO_HIGH_KEY).full_window();
            // 故意传入超高 z_index，验证运行期自动封顶且不反向截断 FloatingSurface。
            wco.z_index = 9_999;
            let _ = ui.window_content_overlay(wco, |ov, _| {
                ov.text_primary(0x7100_0003, "High Z WCO", 13.0, 400);
            });
            let fs = FloatingSurfaceDesc::new(Vec2::new(40.0, 40.0))
                .with_width(FlyoutExtent::fixed(200.0))
                .with_height(FlyoutExtent::fixed(80.0));
            ui.floating_surface(FLOAT_HIGH_KEY, fs, |v| {
                v.text_primary(0x7100_0004, "Floating Above High WCO", 13.0, 500);
            });
        }
    }

    #[test]
    fn high_wco_z_index_clamps_safely_and_keeps_floating_surface_strictly_above() {
        let mut rt = AppRuntime::new(HighWcoZApp, Vec2::new(800.0, 600.0));
        rt.frame(1.0 / 60.0);
        rt.last_frame_overlay_audit().assert_clean();

        let (ws, we) = rt.scene().node_spans[&0x7100_0003];
        let wco_max = rt.scene().primitives[ws as usize..we as usize]
            .iter()
            .map(|p| p.depth_u16())
            .max()
            .expect("wco text prim");
        let (fs, fe) = rt.scene().node_spans[&FLOAT_HIGH_KEY];
        let float_min = rt.scene().primitives[fs as usize..fe as usize]
            .iter()
            .map(|p| p.depth_u16())
            .min()
            .expect("floating surface prim");
        assert!(
            float_min >= wco_max.saturating_add(64),
            "FloatingSurface min {float_min} must remain strictly above clamped WCO max {wco_max}"
        );
    }

    struct ContextMenuAndCommandPaletteApp;

    impl Application for ContextMenuAndCommandPaletteApp {
        type State = ();

        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {}

        fn reduce(
            &mut self,
            _state: &mut Self::State,
            _event: AppEvent,
            _ctx: &mut AppContext,
        ) -> EventOutcome {
            EventOutcome::new(DirtyFlags::NONE)
        }

        fn view(&mut self, _state: &Self::State, ui: &mut ViewBuilder<'_>) {
            let sub = MenuItem::action("More").with_submenu(vec![
                MenuItem::action("Sub Item A"),
                MenuItem::action("Sub Item B"),
            ]);
            let menu_desc = MenuDesc::context_menu(
                Rect::new(40.0, 40.0, 220.0, 120.0),
                vec![MenuItem::action("Open"), sub],
            );
            let mut menu_state = ContextMenuState::new();
            menu_state.open_at(Vec2::new(40.0, 40.0), 0, None);
            menu_state.menu.open_path = vec![1];
            let _ = ui.context_menu(CTX_MENU_KEY, menu_desc, &menu_state);

            let cp_desc = CommandPaletteDesc::new(Rect::new(280.0, 60.0, 360.0, 240.0));
            let mut cp_state = CommandPaletteState::new(Vec::new());
            cp_state.open = true;
            let _ = ui.command_palette(CMD_PALETTE_KEY, cp_desc, &cp_state);
        }
    }

    #[test]
    fn context_menu_submenu_and_command_palette_stay_in_atomic_envelope_without_doubled_hit_z() {
        let mut rt = AppRuntime::new(ContextMenuAndCommandPaletteApp, Vec2::new(900.0, 600.0));
        rt.frame(1.0 / 60.0);
        rt.last_frame_overlay_audit().assert_clean();

        // 验证 ContextMenu、级联子菜单与 CommandPalette 的所有命中区 Z 均未二次叠加 z_base。
        let portal_hits: Vec<_> = rt
            .router()
            .regions()
            .iter()
            .filter(|h| h.layer.is_above_flow() && !h.layer.is_debug())
            .collect();
        assert!(
            !portal_hits.is_empty(),
            "ContextMenu and CommandPalette must emit PORTAL_LAYER hit regions"
        );
        for hit in portal_hits {
            assert!(
                hit.z <= u32::from(unbound_abi::LayerTier::TOP_MOST_MAX),
                "portal hit region {:?} has doubled/overflowed z={}",
                hit.node,
                hit.z
            );
        }
    }

    struct WcoFallbackKeyApp {
        blocks_unfocused_keys: bool,
    }

    impl Application for WcoFallbackKeyApp {
        type State = Vec<AppKey>;

        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
            Vec::new()
        }

        fn reduce(
            &mut self,
            state: &mut Self::State,
            event: AppEvent,
            _ctx: &mut AppContext,
        ) -> EventOutcome {
            if let AppEvent::Key {
                key, pressed: true, ..
            } = event
            {
                state.push(key);
                return EventOutcome::new(DirtyFlags::PAINT).stop();
            }
            EventOutcome::new(DirtyFlags::NONE)
        }

        fn view(&mut self, _state: &Self::State, ui: &mut ViewBuilder<'_>) {
            let desc = WindowContentOverlayDesc::new(0x7100_0030)
                .full_window()
                .escape_dismissible(false)
                .blocks_unfocused_keys(self.blocks_unfocused_keys);
            let _ = ui.window_content_overlay(desc, |ov, _| {
                ov.text_primary(0x7100_0031, "WCO Key Routing", 13.0, 400);
            });
        }
    }

    #[test]
    fn window_content_overlay_allows_unfocused_app_fallback_keys_unless_explicitly_blocked() {
        let mut rt = AppRuntime::new(
            WcoFallbackKeyApp {
                blocks_unfocused_keys: false,
            },
            Vec2::new(800.0, 600.0),
        );
        rt.frame(1.0 / 60.0);
        let _ = rt.key(AppKey::Right, true, Modifiers::default());
        let _ = rt.key(AppKey::Enter, true, Modifiers::default());
        assert_eq!(
            rt.state().as_slice(),
            &[AppKey::Right, AppKey::Enter],
            "WindowContentOverlay with blocks_unfocused_keys=false must not swallow Right/Enter AppFallback"
        );

        let mut blocked_rt = AppRuntime::new(
            WcoFallbackKeyApp {
                blocks_unfocused_keys: true,
            },
            Vec2::new(800.0, 600.0),
        );
        blocked_rt.frame(1.0 / 60.0);
        let _ = blocked_rt.key(AppKey::Right, true, Modifiers::default());
        let _ = blocked_rt.key(AppKey::Enter, true, Modifiers::default());
        assert!(
            blocked_rt.state().is_empty(),
            "WindowContentOverlay with blocks_unfocused_keys=true must still block unfocused AppFallback"
        );
    }
}
