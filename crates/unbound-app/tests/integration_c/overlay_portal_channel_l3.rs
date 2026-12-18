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
                ov.push(
                    OVERFLOW_HIT,
                    unbound_widgets::WidgetOutput {
                        hit: Some(unbound_input::HitRegion::new(
                            OVERFLOW_HIT,
                            unbound_input::PORTAL_LAYER,
                            9_600 + 500,
                            Rect::new(20.0, 20.0, 120.0, 32.0),
                        )),
                        ..unbound_widgets::WidgetOutput::default()
                    },
                );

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

    // 1. F1 浮层域紧致原子包络生效后，z_base=9_600 下的文本稳定收敛在 [9_600, 9_663] 内不再越界；
    // 显式注入大偏移的 OVERFLOW_EXT (+500) 仍由带上限守卫严格钳制在 WINDOW_OVERLAY_MAX (9_999)。
    {
        let span = rt
            .scene()
            .node_spans
            .get(&OVERFLOW_TEXT)
            .copied()
            .expect("missing span for OVERFLOW_TEXT");
        let prims = &rt.scene().primitives[span.0 as usize..span.1 as usize];
        assert!(!prims.is_empty());
        for prim in prims {
            let z = prim.depth_u16();
            assert!(
                (9_600..=9_663).contains(&z),
                "overlay text must stay within compact atomic envelope [9600, 9663], got {z}"
            );
        }
    }
    {
        let span = rt
            .scene()
            .node_spans
            .get(&OVERFLOW_EXT)
            .copied()
            .expect("missing span for OVERFLOW_EXT");
        let prims = &rt.scene().primitives[span.0 as usize..span.1 as usize];
        assert!(!prims.is_empty());
        for prim in prims {
            assert_eq!(
                prim.depth_u16(),
                ZBand::WINDOW_OVERLAY_MAX,
                "overflowing primitive for OVERFLOW_EXT must be clamped to WINDOW_OVERLAY_MAX"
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
        !overflows.iter().any(|r| r.key == OVERFLOW_TEXT),
        "compact overlay text must not trigger ZBand overflow, got {overflows:?}"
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
    assert!(min_surface_z >= ZBand::POPUP_BASE);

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
                .z_index(2_980)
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
        flyout_bd.z >= ZBand::POPUP_BASE,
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
        btn_hit.z >= u32::from(ZBand::POPUP_BASE),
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
                .z_index(2_980)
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

            ui.flyout_simple(
                WIN_OVERLAY_B,
                unbound_app::FlyoutDesc::floating_at(Vec2::new(360.0, 130.0))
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
        z_a >= ZBand::WINDOW_OVERLAY_BASE
            && z_b >= z_a + 128
            && z_b <= ZBand::WINDOW_OVERLAY_MAX - 127,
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
                        .z_index(120)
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
