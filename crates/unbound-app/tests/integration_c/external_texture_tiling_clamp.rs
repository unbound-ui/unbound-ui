use unbound_app::prelude::*;
use unbound_gpu::data::IMAGE_FLAG_SUBRECT_TILE;
use unbound_gpu::{GpuPrimitiveInstance, PrimType};
use unbound_widgets::ObjectFit;

struct SwitchTilingState {
    handle: Option<ExternalTextureHandle>,
    tiling_mode: TilingMode,
    address_mode: TextureAddressMode,
}

struct SwitchTilingApp;

impl Application for SwitchTilingApp {
    type State = SwitchTilingState;

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
        SwitchTilingState {
            handle: None,
            tiling_mode: TilingMode::FourWay,
            address_mode: TextureAddressMode::Repeat,
        }
    }

    fn reduce(
        &mut self,
        _state: &mut Self::State,
        _event: AppEvent,
        _ctx: &mut AppContext,
    ) -> EventOutcome {
        EventOutcome::new(DirtyFlags::NONE)
    }

    fn view(&mut self, state: &Self::State, ui: &mut ViewBuilder<'_>) {
        ui.container(
            0x1085_0001,
            RawNodeDesc::container().size(256.0, 256.0),
            |ui| {
                if let Some(handle) = state.handle {
                    let mut desc =
                        ExternalTextureDesc::sharp(handle, Vec2::new(64.0, 64.0), ObjectFit::Fill)
                            .with_filter(ExternalTextureFilter::Bilinear)
                            .with_address_mode(state.address_mode)
                            .with_tiling_mode(state.tiling_mode);
                    if state.tiling_mode != TilingMode::None {
                        desc = desc.with_tiling_viewport(Rect::new(0.0, 0.0, 192.0, 192.0));
                    }
                    ui.image_external_with(0x1085_0002, desc);
                }
            },
        );
    }
}

#[test]
fn tiling_to_non_tiling_switch_keeps_external_sampler_clamped_without_set_sampler() {
    let mut rt = AppRuntime::new(SwitchTilingApp, Vec2::new(256.0, 256.0));
    let handle = rt
        .asset_hub_mut()
        .upload_external_rgba8(8, 8, true, vec![255u8; 8 * 8 * 4]);
    let _ = rt.frame(0.0);

    rt.asset_hub_mut()
        .commit_external_texture_slot(handle, Ok(61));
    rt.state_mut().handle = Some(handle);

    rt.state_mut().tiling_mode = TilingMode::FourWay;
    rt.state_mut().address_mode = TextureAddressMode::Repeat;
    rt.invalidate();
    let report_repeat = rt.frame(0.0);
    assert!(
        !report_repeat
            .external_texture_ops
            .iter()
            .any(|op| matches!(op, ExternalTextureOp::SetSampler { .. })),
        "Repeat tiling must not emit SetSampler: {:?}",
        report_repeat.external_texture_ops
    );
    assert_eq!(
        rt.asset_hub().external_texture_sampler(handle),
        Some((
            ExternalTextureFilter::Linear,
            TextureAddressMode::ClampToEdge,
        ))
    );
    let repeat_prim = rt
        .scene()
        .primitives
        .iter()
        .find(|p| p.prim_type() == PrimType::Image && p.border_token_or_tex == 61)
        .expect("Repeat tiled image primitive must be emitted");
    let repeat_pl = rt.scene().payloads[repeat_prim.extra_payload_idx as usize];
    assert_ne!(repeat_pl.flags & IMAGE_FLAG_SUBRECT_TILE, 0);
    assert_eq!(repeat_pl.image_address_mode(), TextureAddressMode::Repeat);
    assert_eq!(repeat_pl.p0, [0.0, 0.0]);
    assert_eq!(repeat_pl.p1, [1.0, 1.0]);
    assert!(repeat_pl.image_subrect_tiling().is_some());

    rt.state_mut().tiling_mode = TilingMode::Mirror;
    rt.state_mut().address_mode = TextureAddressMode::MirroredRepeat;
    rt.invalidate();
    let report_mirror = rt.frame(0.0);
    assert!(
        !report_mirror
            .external_texture_ops
            .iter()
            .any(|op| matches!(op, ExternalTextureOp::SetSampler { .. })),
        "MirroredRepeat tiling must not emit SetSampler: {:?}",
        report_mirror.external_texture_ops
    );
    assert_eq!(
        rt.asset_hub().external_texture_sampler(handle),
        Some((
            ExternalTextureFilter::Linear,
            TextureAddressMode::ClampToEdge,
        ))
    );
    let mirror_prim = rt
        .scene()
        .primitives
        .iter()
        .find(|p| p.prim_type() == PrimType::Image && p.border_token_or_tex == 61)
        .expect("MirroredRepeat tiled image primitive must be emitted");
    let mirror_pl = rt.scene().payloads[mirror_prim.extra_payload_idx as usize];
    assert_ne!(mirror_pl.flags & IMAGE_FLAG_SUBRECT_TILE, 0);
    assert_eq!(
        mirror_pl.image_address_mode(),
        TextureAddressMode::MirroredRepeat
    );
    assert!(mirror_pl.image_subrect_tiling().is_some());

    rt.state_mut().tiling_mode = TilingMode::None;
    rt.state_mut().address_mode = TextureAddressMode::ClampToEdge;
    rt.invalidate();
    let report_plain = rt.frame(0.0);
    assert!(
        !report_plain
            .external_texture_ops
            .iter()
            .any(|op| matches!(op, ExternalTextureOp::SetSampler { .. })),
        "Switching back to non-tiled must not emit SetSampler: {:?}",
        report_plain.external_texture_ops
    );
    assert_eq!(
        rt.asset_hub().external_texture_sampler(handle),
        Some((
            ExternalTextureFilter::Linear,
            TextureAddressMode::ClampToEdge,
        ))
    );
    let plain_prim = rt
        .scene()
        .primitives
        .iter()
        .find(|p| p.prim_type() == PrimType::Image && p.border_token_or_tex == 61)
        .expect("Non-tiled image primitive must be emitted");
    let plain_pl = rt.scene().payloads[plain_prim.extra_payload_idx as usize];
    assert_eq!(plain_pl.flags & IMAGE_FLAG_SUBRECT_TILE, 0);
    assert_eq!(
        plain_pl.image_address_mode(),
        TextureAddressMode::ClampToEdge
    );
    assert_eq!(plain_pl.p0, [0.0, 0.0]);
    assert_eq!(plain_pl.p1, [1.0, 1.0]);
    assert!(plain_pl.image_subrect_tiling().is_none());
}

#[derive(Default)]
struct SameFrameCoexistState {
    handle: Option<ExternalTextureHandle>,
}

struct SameFrameCoexistApp;

impl Application for SameFrameCoexistApp {
    type State = SameFrameCoexistState;

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
        SameFrameCoexistState::default()
    }

    fn reduce(
        &mut self,
        _state: &mut Self::State,
        _event: AppEvent,
        _ctx: &mut AppContext,
    ) -> EventOutcome {
        EventOutcome::new(DirtyFlags::NONE)
    }

    fn view(&mut self, state: &Self::State, ui: &mut ViewBuilder<'_>) {
        ui.container(
            0x1085_0010,
            RawNodeDesc::container().size(288.0, 160.0),
            |ui| {
                if let Some(handle) = state.handle {
                    ui.container(
                        0x1085_0011,
                        RawNodeDesc::container()
                            .absolute()
                            .bounds(16.0, 16.0, 128.0, 128.0),
                        |ui| {
                            let tiled = ExternalTextureDesc::sharp(
                                handle,
                                Vec2::new(32.0, 32.0),
                                ObjectFit::Fill,
                            )
                            .with_filter(ExternalTextureFilter::Bilinear)
                            .with_address_mode(TextureAddressMode::Repeat)
                            .with_tiling_mode(TilingMode::FourWay)
                            .with_tiling_viewport(Rect::new(0.0, 0.0, 128.0, 128.0));
                            ui.image_external_with(0x1085_0012, tiled);
                        },
                    );
                    ui.container(
                        0x1085_0013,
                        RawNodeDesc::container()
                            .absolute()
                            .bounds(176.0, 48.0, 64.0, 64.0),
                        |ui| {
                            let plain = ExternalTextureDesc::sharp(
                                handle,
                                Vec2::new(64.0, 64.0),
                                ObjectFit::Fill,
                            )
                            .with_filter(ExternalTextureFilter::Bilinear)
                            .with_address_mode(TextureAddressMode::ClampToEdge)
                            .with_tiling_mode(TilingMode::None);
                            ui.image_external_with(0x1085_0014, plain);
                        },
                    );
                }
            },
        );
    }
}

#[test]
fn same_frame_tiled_and_non_tiled_external_image_share_slot_without_sampler_aliasing() {
    let mut rt = AppRuntime::new(SameFrameCoexistApp, Vec2::new(288.0, 160.0));
    let handle = rt
        .asset_hub_mut()
        .upload_external_rgba8(8, 8, true, vec![255u8; 8 * 8 * 4]);
    let _ = rt.frame(0.0);

    rt.asset_hub_mut()
        .commit_external_texture_slot(handle, Ok(62));
    rt.state_mut().handle = Some(handle);
    rt.invalidate();
    let report = rt.frame(0.0);

    assert!(
        !report
            .external_texture_ops
            .iter()
            .any(|op| matches!(op, ExternalTextureOp::SetSampler { .. })),
        "Coexisting tiled and non-tiled widgets must not emit SetSampler: {:?}",
        report.external_texture_ops
    );
    assert_eq!(
        rt.asset_hub().external_texture_sampler(handle),
        Some((
            ExternalTextureFilter::Linear,
            TextureAddressMode::ClampToEdge,
        ))
    );

    let scene = rt.scene();
    let img_prims: Vec<&GpuPrimitiveInstance> = scene
        .primitives
        .iter()
        .filter(|p| p.prim_type() == PrimType::Image && p.border_token_or_tex == 62)
        .collect();
    assert_eq!(
        img_prims.len(),
        2,
        "Expected one tiled primitive and one non-tiled primitive sharing slot 62"
    );

    let mut tiled_count = 0usize;
    let mut plain_count = 0usize;
    for prim in img_prims {
        let pl = scene.payloads[prim.extra_payload_idx as usize];
        if (pl.flags & IMAGE_FLAG_SUBRECT_TILE) != 0 {
            tiled_count += 1;
            assert_eq!(pl.image_address_mode(), TextureAddressMode::Repeat);
            assert!(pl.image_subrect_tiling().is_some());
        } else {
            plain_count += 1;
            assert_eq!(pl.image_address_mode(), TextureAddressMode::ClampToEdge);
            assert!(pl.image_subrect_tiling().is_none());
        }
    }
    assert_eq!(tiled_count, 1);
    assert_eq!(plain_count, 1);
}

#[cfg(feature = "offscreen-test")]
mod offscreen_pixel_regression {
    use unbound_app::prelude::*;
    use unbound_widgets::ObjectFit;

    fn build_quadrant_asymmetric_8x8() -> Vec<u8> {
        let mut rgba = Vec::with_capacity(8 * 8 * 4);
        for y in 0..8u32 {
            for x in 0..8u32 {
                let color = match (x < 4, y < 4) {
                    (true, true) => [240, 20, 20, 255],
                    (false, true) => [20, 40, 240, 255],
                    (true, false) => [20, 220, 20, 255],
                    (false, false) => [240, 220, 20, 255],
                };
                rgba.extend_from_slice(&color);
            }
        }
        rgba
    }

    fn assert_is_red(px: [u8; 4], context: &str) {
        assert!(
            px[0] >= 210 && px[1] <= 55 && px[2] <= 55 && px[3] >= 250,
            "{context}: expected red-dominant pixel with zero wrap bleed, got {px:?}"
        );
    }

    fn assert_is_blue(px: [u8; 4], context: &str) {
        assert!(
            px[2] >= 210 && px[0] <= 55 && px[1] <= 70 && px[3] >= 250,
            "{context}: expected blue-dominant pixel with zero wrap bleed, got {px:?}"
        );
    }

    fn assert_is_green(px: [u8; 4], context: &str) {
        assert!(
            px[1] >= 190 && px[0] <= 55 && px[2] <= 55 && px[3] >= 250,
            "{context}: expected green-dominant pixel with zero wrap bleed, got {px:?}"
        );
    }

    fn assert_is_yellow(px: [u8; 4], context: &str) {
        assert!(
            px[0] >= 210 && px[1] >= 190 && px[2] <= 55 && px[3] >= 250,
            "{context}: expected yellow-dominant pixel with zero wrap bleed, got {px:?}"
        );
    }

    fn assert_quadrant_edges_have_zero_wrap_bleed(
        img: &RgbaImage,
        ox: u32,
        oy: u32,
        size: u32,
        label: &str,
    ) {
        let right_x = ox + size - 1;
        let bottom_y = oy + size - 1;

        for dy in 2..24 {
            assert_is_red(
                img.pixel(ox, oy + dy),
                &format!("{label} left-top edge ({ox}, {})", oy + dy),
            );
            assert_is_blue(
                img.pixel(right_x, oy + dy),
                &format!("{label} right-top edge ({right_x}, {})", oy + dy),
            );
        }
        for dy in 40..62 {
            assert_is_green(
                img.pixel(ox, oy + dy),
                &format!("{label} left-bottom edge ({ox}, {})", oy + dy),
            );
            assert_is_yellow(
                img.pixel(right_x, oy + dy),
                &format!("{label} right-bottom edge ({right_x}, {})", oy + dy),
            );
        }

        for dx in 2..24 {
            assert_is_red(
                img.pixel(ox + dx, oy),
                &format!("{label} top-left edge ({}, {oy})", ox + dx),
            );
            assert_is_green(
                img.pixel(ox + dx, bottom_y),
                &format!("{label} bottom-left edge ({}, {bottom_y})", ox + dx),
            );
        }
        for dx in 40..62 {
            assert_is_blue(
                img.pixel(ox + dx, oy),
                &format!("{label} top-right edge ({}, {oy})", ox + dx),
            );
            assert_is_yellow(
                img.pixel(ox + dx, bottom_y),
                &format!("{label} bottom-right edge ({}, {bottom_y})", ox + dx),
            );
        }
    }

    struct OffscreenSwitchState {
        handle: Option<ExternalTextureHandle>,
        tiling_mode: TilingMode,
        address_mode: TextureAddressMode,
        uploaded: bool,
    }

    struct OffscreenSwitchApp;

    impl Application for OffscreenSwitchApp {
        type State = OffscreenSwitchState;

        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
            OffscreenSwitchState {
                handle: None,
                tiling_mode: TilingMode::FourWay,
                address_mode: TextureAddressMode::Repeat,
                uploaded: false,
            }
        }

        fn reduce(
            &mut self,
            _state: &mut Self::State,
            _event: AppEvent,
            _ctx: &mut AppContext,
        ) -> EventOutcome {
            EventOutcome::new(DirtyFlags::NONE)
        }

        fn view(&mut self, state: &Self::State, ui: &mut ViewBuilder<'_>) {
            ui.container(
                0x1085_1001,
                RawNodeDesc::container()
                    .size(128.0, 128.0)
                    .fill_rgba([12, 14, 18, 255]),
                |ui| {
                    ui.container(
                        0x1085_1002,
                        RawNodeDesc::container()
                            .absolute()
                            .bounds(32.0, 32.0, 64.0, 64.0),
                        |ui| {
                            if let Some(handle) = state.handle {
                                let mut desc = ExternalTextureDesc::sharp(
                                    handle,
                                    Vec2::new(64.0, 64.0),
                                    ObjectFit::Fill,
                                )
                                .with_filter(ExternalTextureFilter::Bilinear)
                                .with_address_mode(state.address_mode)
                                .with_tiling_mode(state.tiling_mode);
                                if state.tiling_mode != TilingMode::None {
                                    desc =
                                        desc.with_tiling_viewport(Rect::new(0.0, 0.0, 64.0, 64.0));
                                }
                                ui.image_external_with(0x1085_1003, desc);
                            }
                        },
                    );
                },
            );
        }
    }

    #[test]
    fn offscreen_tiling_switch_back_to_non_tiled_has_zero_edge_wrap_bleed() {
        let mut harness = match OffscreenTestHarness::try_new(OffscreenSwitchApp, 128, 128) {
            Ok(h) => h.with_on_before_render(|rt| {
                if !rt.state().uploaded {
                    let handle = rt.asset_hub_mut().upload_external_rgba8(
                        8,
                        8,
                        true,
                        build_quadrant_asymmetric_8x8(),
                    );
                    rt.state_mut().handle = Some(handle);
                    rt.state_mut().uploaded = true;
                    rt.invalidate();
                }
            }),
            Err(OffscreenInitError::NoVulkanDevice(reason)) => {
                eprintln!("skipping offscreen tiling switch test: {reason}");
                return;
            }
            Err(err) => panic!("OffscreenTestHarness init failed: {err}"),
        };

        let _ = harness
            .render_frame(1.0 / 60.0)
            .expect("render Repeat tiling frame");

        {
            let rt = harness.runtime_mut();
            rt.state_mut().tiling_mode = TilingMode::Mirror;
            rt.state_mut().address_mode = TextureAddressMode::MirroredRepeat;
            rt.invalidate();
        }
        let _ = harness
            .render_frame(1.0 / 60.0)
            .expect("render MirroredRepeat tiling frame");

        let handle = {
            let rt = harness.runtime_mut();
            rt.state_mut().tiling_mode = TilingMode::None;
            rt.state_mut().address_mode = TextureAddressMode::ClampToEdge;
            rt.invalidate();
            rt.state().handle.expect("uploaded handle must exist")
        };
        let img = harness
            .render_frame(1.0 / 60.0)
            .expect("render non-tiled frame after tiling");

        assert_eq!(
            harness
                .runtime_mut()
                .asset_hub()
                .external_texture_sampler(handle),
            Some((
                ExternalTextureFilter::Linear,
                TextureAddressMode::ClampToEdge,
            ))
        );
        assert_quadrant_edges_have_zero_wrap_bleed(&img, 32, 32, 64, "switch_back_non_tiled");
    }

    struct OffscreenCoexistState {
        handle: Option<ExternalTextureHandle>,
        uploaded: bool,
    }

    struct OffscreenCoexistApp;

    impl Application for OffscreenCoexistApp {
        type State = OffscreenCoexistState;

        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
            OffscreenCoexistState {
                handle: None,
                uploaded: false,
            }
        }

        fn reduce(
            &mut self,
            _state: &mut Self::State,
            _event: AppEvent,
            _ctx: &mut AppContext,
        ) -> EventOutcome {
            EventOutcome::new(DirtyFlags::NONE)
        }

        fn view(&mut self, state: &Self::State, ui: &mut ViewBuilder<'_>) {
            ui.container(
                0x1085_2001,
                RawNodeDesc::container()
                    .size(288.0, 160.0)
                    .fill_rgba([12, 14, 18, 255]),
                |ui| {
                    if let Some(handle) = state.handle {
                        ui.container(
                            0x1085_2002,
                            RawNodeDesc::container()
                                .absolute()
                                .bounds(16.0, 16.0, 128.0, 128.0),
                            |ui| {
                                let tiled = ExternalTextureDesc::sharp(
                                    handle,
                                    Vec2::new(32.0, 32.0),
                                    ObjectFit::Fill,
                                )
                                .with_filter(ExternalTextureFilter::Bilinear)
                                .with_address_mode(TextureAddressMode::Repeat)
                                .with_tiling_mode(TilingMode::FourWay)
                                .with_tiling_viewport(Rect::new(0.0, 0.0, 128.0, 128.0));
                                ui.image_external_with(0x1085_2003, tiled);
                            },
                        );
                        ui.container(
                            0x1085_2004,
                            RawNodeDesc::container()
                                .absolute()
                                .bounds(176.0, 48.0, 64.0, 64.0),
                            |ui| {
                                let plain = ExternalTextureDesc::sharp(
                                    handle,
                                    Vec2::new(64.0, 64.0),
                                    ObjectFit::Fill,
                                )
                                .with_filter(ExternalTextureFilter::Bilinear)
                                .with_address_mode(TextureAddressMode::ClampToEdge)
                                .with_tiling_mode(TilingMode::None);
                                ui.image_external_with(0x1085_2005, plain);
                            },
                        );
                    }
                },
            );
        }
    }

    #[test]
    fn offscreen_same_frame_tiled_and_non_tiled_coexist_without_aliasing() {
        let mut harness = match OffscreenTestHarness::try_new(OffscreenCoexistApp, 288, 160) {
            Ok(h) => h.with_on_before_render(|rt| {
                if !rt.state().uploaded {
                    let handle = rt.asset_hub_mut().upload_external_rgba8(
                        8,
                        8,
                        true,
                        build_quadrant_asymmetric_8x8(),
                    );
                    rt.state_mut().handle = Some(handle);
                    rt.state_mut().uploaded = true;
                    rt.invalidate();
                }
            }),
            Err(OffscreenInitError::NoVulkanDevice(reason)) => {
                eprintln!("skipping offscreen coexist test: {reason}");
                return;
            }
            Err(err) => panic!("OffscreenTestHarness init failed: {err}"),
        };

        let img = harness
            .render_frame(1.0 / 60.0)
            .expect("render same-frame coexist frame");

        let handle = harness
            .runtime_mut()
            .state()
            .handle
            .expect("uploaded handle must exist");
        assert_eq!(
            harness
                .runtime_mut()
                .asset_hub()
                .external_texture_sampler(handle),
            Some((
                ExternalTextureFilter::Linear,
                TextureAddressMode::ClampToEdge,
            ))
        );

        for tile_y in [0u32, 2] {
            for tile_x in [0u32, 2] {
                let tx = 16 + tile_x * 32;
                let ty = 16 + tile_y * 32;
                assert_is_red(
                    img.pixel(tx + 8, ty + 8),
                    &format!("tile({tile_x},{tile_y}) top-left"),
                );
                assert_is_blue(
                    img.pixel(tx + 24, ty + 8),
                    &format!("tile({tile_x},{tile_y}) top-right"),
                );
                assert_is_green(
                    img.pixel(tx + 8, ty + 24),
                    &format!("tile({tile_x},{tile_y}) bottom-left"),
                );
                assert_is_yellow(
                    img.pixel(tx + 24, ty + 24),
                    &format!("tile({tile_x},{tile_y}) bottom-right"),
                );
            }
        }

        assert_quadrant_edges_have_zero_wrap_bleed(&img, 176, 48, 64, "coexist_non_tiled");
    }

    #[test]
    fn offscreen_explicit_repeat_hardware_sampler_still_clamps_full_image_edges() {
        let mut harness = match OffscreenTestHarness::try_new(OffscreenSwitchApp, 128, 128) {
            Ok(h) => h.with_on_before_render(|rt| {
                if !rt.state().uploaded {
                    let handle = rt.asset_hub_mut().upload_external_rgba8(
                        8,
                        8,
                        true,
                        build_quadrant_asymmetric_8x8(),
                    );
                    rt.state_mut().handle = Some(handle);
                    rt.state_mut().tiling_mode = TilingMode::None;
                    rt.state_mut().address_mode = TextureAddressMode::ClampToEdge;
                    rt.state_mut().uploaded = true;
                    rt.invalidate();
                }
            }),
            Err(OffscreenInitError::NoVulkanDevice(reason)) => {
                eprintln!("skipping offscreen explicit Repeat sampler test: {reason}");
                return;
            }
            Err(err) => panic!("OffscreenTestHarness init failed: {err}"),
        };

        let _ = harness
            .render_frame(1.0 / 60.0)
            .expect("render initial upload frame");

        let handle = harness
            .runtime_mut()
            .state()
            .handle
            .expect("uploaded handle must exist");

        for forced_mode in [
            TextureAddressMode::Repeat,
            TextureAddressMode::MirroredRepeat,
        ] {
            {
                let rt = harness.runtime_mut();
                assert!(rt.asset_hub_mut().set_external_texture_sampler(
                    handle,
                    ExternalTextureFilter::Linear,
                    forced_mode,
                ));
                rt.invalidate();
            }
            let img = harness
                .render_frame(1.0 / 60.0)
                .expect("render frame under forced Repeat/MirroredRepeat hardware sampler");
            assert_eq!(
                harness
                    .runtime_mut()
                    .asset_hub()
                    .external_texture_sampler(handle),
                Some((ExternalTextureFilter::Linear, forced_mode))
            );
            assert_quadrant_edges_have_zero_wrap_bleed(
                &img,
                32,
                32,
                64,
                &format!("explicit_hw_sampler_{forced_mode:?}"),
            );
        }
    }
}

#[test]
fn external_image_tiling_auto_resolves_address_mode_from_tiling_mode() {
    let mut rt = AppRuntime::new(SwitchTilingApp, Vec2::new(256.0, 256.0));
    let handle = rt
        .asset_hub_mut()
        .upload_external_rgba8(8, 8, true, vec![200u8; 8 * 8 * 4]);
    let _ = rt.frame(0.0);

    rt.asset_hub_mut()
        .commit_external_texture_slot(handle, Ok(62));
    rt.state_mut().handle = Some(handle);
    rt.state_mut().address_mode = TextureAddressMode::ClampToEdge;
    rt.state_mut().tiling_mode = TilingMode::Mirror;
    rt.invalidate();
    let _ = rt.frame(0.0);
    let mirror_prim = rt
        .scene()
        .primitives
        .iter()
        .find(|p| p.prim_type() == PrimType::Image && p.border_token_or_tex == 62)
        .expect("Mirror tiled image primitive must be emitted");
    let mirror_pl = rt.scene().payloads[mirror_prim.extra_payload_idx as usize];
    assert_ne!(mirror_pl.flags & IMAGE_FLAG_SUBRECT_TILE, 0);
    assert_eq!(
        mirror_pl.image_address_mode(),
        TextureAddressMode::MirroredRepeat
    );

    rt.state_mut().tiling_mode = TilingMode::FourWay;
    rt.invalidate();
    let _ = rt.frame(0.0);
    let repeat_prim = rt
        .scene()
        .primitives
        .iter()
        .find(|p| p.prim_type() == PrimType::Image && p.border_token_or_tex == 62)
        .expect("FourWay tiled image primitive must be emitted");
    let repeat_pl = rt.scene().payloads[repeat_prim.extra_payload_idx as usize];
    assert_ne!(repeat_pl.flags & IMAGE_FLAG_SUBRECT_TILE, 0);
    assert_eq!(repeat_pl.image_address_mode(), TextureAddressMode::Repeat);
}
