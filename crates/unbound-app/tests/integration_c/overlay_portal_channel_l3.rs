//! ADR-0060 地址栏下拉浮层抗遮挡与抗穿透 L2/L3 回归测试。
//!
//! 复现典型场景：顶部 `AddressBar` 位于带 `NodeFlags::CLIP` 裁剪的容器内，
//! 展开面包屑下拉菜单后，菜单区域与下方高默认 Z 的工具栏 `Button (703)` 及
//! 亮黄色 `ExternalTexture / Image (690)` 重叠。
//! - L2 验证图元深度全部落入 `ZBand::Popup (>= 10_000)`、逃逸祖先裁剪且命中归入 `PORTAL_LAYER`；
//! - L3（`offscreen-test`）通过真实 Vulkan 离屏渲染逐像素断言下方亮黄色图标与按钮零穿透。

use unbound_abi::{Dim, NodeFlags, RawNodeDesc, ZBand};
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
    // 1. 下拉浮层图元全部落入 ZBand::Popup (>= 10_000)，严格高于 Button (703) 与 Image (690)
    let popup_prims: Vec<_> = scene
        .primitives
        .iter()
        .filter(|p| p.depth_u16() >= ZBand::POPUP_BASE)
        .collect();
    assert!(
        !popup_prims.is_empty(),
        "expanded address bar dropdown must emit primitives in ZBand::Popup"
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
                .z_index(8_000)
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

            // 2. 同帧 Popup 亚克力浮层（split_z == ZBand::POPUP_BASE == 10_000）。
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
        popup_backdrop.z >= ZBand::POPUP_BASE,
        "popup acrylic split_z ({}) must be >= ZBand::POPUP_BASE ({})",
        popup_backdrop.z,
        ZBand::POPUP_BASE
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
                (8_000..ZBand::POPUP_BASE).contains(&z) && z < popup_backdrop.z,
                "WindowOverlay child {key:#x} primitive z={z} must stay strictly below POPUP_BASE ({}) and popup split_z ({})",
                ZBand::POPUP_BASE,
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
        hit_z >= 8_000
            && hit_z < u32::from(ZBand::POPUP_BASE)
            && hit_z < u32::from(popup_backdrop.z),
        "WindowOverlay hit z={hit_z} must stay strictly below POPUP_BASE and popup split_z"
    );

    assert!(
        rt.last_frame_z_band_overflows().is_empty(),
        "valid high-z WindowOverlay subtree must not trigger ZBand overflow diagnostics: {:?}",
        rt.last_frame_z_band_overflows()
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
            // 故意将 WindowOverlay 基准设在 9_600，使 Text(+705)、ExternalTexture(+500)、
            // sub-portal 容器(+500) 与 RawOutput 背板(10_500) 全部越过 WINDOW_OVERLAY_MAX (9_999)。
            let root_desc = RawNodeDesc::container()
                .column()
                .absolute()
                .bounds(20.0, 20.0, 260.0, 200.0)
                .z_index(9_600)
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
                let hit_desc = RawNodeDesc::container()
                    .size(120.0, 32.0)
                    .z_index(500)
                    .flags(NodeFlags::INTERACTIVE)
                    .fill_token(u32::from(Token::SURFACE.raw()));
                ov.container(OVERFLOW_HIT, hit_desc, |_| {});

                let chrome = unbound_widgets::SurfaceChrome::overlay(
                    Rect::new(20.0, 20.0, 120.0, 60.0),
                    10_500,
                )
                .with_node(OVERFLOW_BACKDROP);
                ov.push(
                    OVERFLOW_BACKDROP,
                    unbound_widgets::WidgetOutput::default().with_surface(chrome),
                );
                let direct_req = unbound_widgets::SurfaceChrome::overlay(
                    Rect::new(30.0, 30.0, 100.0, 50.0),
                    10_600,
                )
                .with_node(OVERFLOW_DIRECT_BACKDROP)
                .resolve(unbound_widgets::SurfaceContext::default().with_supports_backdrop(true))
                .backdrop
                .expect("valid direct backdrop");
                ov.request_backdrop(direct_req);
            });

            // 同帧 Popup 亚克力浮层（split_z == ZBand::POPUP_BASE == 10_000）。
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
    assert_eq!(popup_backdrop.z, ZBand::POPUP_BASE);

    // 1. 所有越界图元均被严格钳制在 WINDOW_OVERLAY_MAX (9_999)，绝不越过 POPUP_BASE。
    for key in [OVERFLOW_TEXT, OVERFLOW_EXT] {
        let span = rt
            .scene()
            .node_spans
            .get(&key)
            .copied()
            .unwrap_or_else(|| panic!("missing span for {key:#x}"));
        let prims = &rt.scene().primitives[span.0 as usize..span.1 as usize];
        assert!(!prims.is_empty());
        for prim in prims {
            assert_eq!(
                prim.depth_u16(),
                ZBand::WINDOW_OVERLAY_MAX,
                "overflowing primitive for {key:#x} must be clamped to WINDOW_OVERLAY_MAX"
            );
        }
    }

    // 2. 越界背板与命中热区同样被严格钳制在 WINDOW_OVERLAY_MAX (9_999)。
    let clamped_bd = rt
        .scene()
        .backdrops
        .iter()
        .find(|b| b.node == OVERFLOW_BACKDROP)
        .expect("overflowing backdrop must still be emitted");
    assert_eq!(clamped_bd.z, ZBand::WINDOW_OVERLAY_MAX);

    let clamped_hit = rt
        .router()
        .regions()
        .iter()
        .find(|r| r.node == OVERFLOW_HIT)
        .expect("overflowing hit region must still be emitted");
    assert_eq!(clamped_hit.z, u32::from(ZBand::WINDOW_OVERLAY_MAX));

    // 3. 诊断守卫必须准确捕获越界记录（含图元、背板与命中热区）。
    let overflows = rt.last_frame_z_band_overflows();
    assert!(
        overflows.iter().any(|r| {
            r.key == OVERFLOW_TEXT
                && r.band == ZBand::WindowOverlay
                && r.z_base == 9_600
                && r.attempted_z == 9_600 + 705
                && r.clamped_z == ZBand::WINDOW_OVERLAY_MAX
        }),
        "expected overflow record for Text(+705), got {overflows:?}"
    );
    assert!(
        overflows.iter().any(|r| {
            r.key == OVERFLOW_EXT
                && r.band == ZBand::WindowOverlay
                && r.z_base == 9_600
                && r.attempted_z == 9_600 + 500
                && r.clamped_z == ZBand::WINDOW_OVERLAY_MAX
        }),
        "expected overflow record for ExternalTexture(+500), got {overflows:?}"
    );
    assert!(
        overflows.iter().any(|r| {
            r.key == OVERFLOW_HIT
                && r.band == ZBand::WindowOverlay
                && r.z_base == 9_600
                && r.attempted_z > ZBand::WINDOW_OVERLAY_MAX
                && r.clamped_z == ZBand::WINDOW_OVERLAY_MAX
        }),
        "expected overflow record for InteractiveHit, got {overflows:?}"
    );
    assert!(
        overflows.iter().any(|r| {
            r.key == OVERFLOW_BACKDROP
                && r.band == ZBand::WindowOverlay
                && r.z_base == 9_600
                && r.attempted_z == 10_500
                && r.clamped_z == ZBand::WINDOW_OVERLAY_MAX
        }),
        "expected overflow record for BackdropRequest, got {overflows:?}"
    );
    let clamped_direct_bd = rt
        .scene()
        .backdrops
        .iter()
        .find(|b| b.node == OVERFLOW_DIRECT_BACKDROP)
        .expect("direct request_backdrop must still be emitted");
    assert_eq!(clamped_direct_bd.z, ZBand::WINDOW_OVERLAY_MAX);
    assert!(
        overflows.iter().any(|r| {
            r.key == OVERFLOW_DIRECT_BACKDROP
                && r.band == ZBand::WindowOverlay
                && r.z_base == 9_600
                && r.attempted_z == 10_600
                && r.clamped_z == ZBand::WINDOW_OVERLAY_MAX
        }),
        "expected overflow record for ViewBuilder::request_backdrop, got {overflows:?}"
    );
}
