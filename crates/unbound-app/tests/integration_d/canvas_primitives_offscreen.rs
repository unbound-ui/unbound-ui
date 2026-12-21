//! ADR-0063 无限画布原语跨 crate 契约与离屏 GPU 像素门禁测试（工单 #574）。
//!
//! - 纯 CPU 跨 crate 契约：`SelectionMode::from_modifiers` 与 `MarqueeMode::from_modifiers`
//!   全组合一致，`CanvasCamera2D::world_to_screen` / `screen_to_world` 往返精确可逆；
//! - L3 离屏 GPU 像素门禁（`#[cfg(feature = "offscreen-test")]`）：
//!   1. `Draw2dCommand::ExternalImage` 6 档重建滤波（`Nearest` / `Bilinear` / `Bicubic` / `Mitchell` / `Lanczos2` / `Lanczos3`）产出真实非空且两两可区分像素差异；
//!   2. `channel_mask`（`Red` / `Green` / `Blue` / `Rgba`）与 `enable_alpha` 开关像素输出验证；
//!   3. `ViewBuilder::canvas_tile_layer` 提交带 4px Halo 内缩 UV 的相邻瓦片，接缝处无黑线/渗色；
//!   4. `PassLayer::Canvas` + `CanvasCamera2D` 平移/缩放/旋转后，世界图元像素位置与 `CanvasCamera2D::world_to_screen` 同帧一致。

use unbound_canvas::SelectionMode;
use unbound_math::Vec2;
use unbound_widgets::marquee::MarqueeMode;

#[test]
fn selection_mode_and_marquee_mode_share_exact_modifier_priority() {
    // 严格校验 Alt > Ctrl > Shift > Replace 全 8 种组合在两个 crate 间完全一致
    for alt in [false, true] {
        for ctrl in [false, true] {
            for shift in [false, true] {
                let sel = SelectionMode::from_modifiers(alt, ctrl, shift);
                let marq = MarqueeMode::from_modifiers(alt, ctrl, shift);
                let expected = match (alt, ctrl, shift) {
                    (true, _, _) => (SelectionMode::Subtract, MarqueeMode::Subtract),
                    (false, true, _) => (SelectionMode::Toggle, MarqueeMode::Toggle),
                    (false, false, true) => (SelectionMode::Add, MarqueeMode::Add),
                    (false, false, false) => (SelectionMode::Replace, MarqueeMode::Replace),
                };
                assert_eq!(
                    (sel, marq),
                    expected,
                    "modifier mismatch for alt={alt}, ctrl={ctrl}, shift={shift}"
                );
            }
        }
    }
}

#[test]
fn canvas_camera_2d_world_screen_roundtrip_with_pan_zoom_rotation_and_flip() {
    use unbound_app::CanvasCamera2D;

    let cam = CanvasCamera2D::new([2, -1], Vec2::new(512.0, 256.0), 1.75, 1.5)
        .with_rotation_rad(0.42)
        .with_flip(true, false);
    let viewport = Vec2::new(800.0, 600.0);

    let world_chunk = [2, -1];
    let world_local = Vec2::new(640.0, 180.0);
    let screen = cam.world_to_screen(world_chunk, world_local, viewport);
    let (rt_chunk, rt_local) = cam.screen_to_world(screen, viewport);

    assert_eq!(rt_chunk, world_chunk);
    assert!(
        (rt_local.x - world_local.x).abs() < 1e-3 && (rt_local.y - world_local.y).abs() < 1e-3,
        "roundtrip mismatch: expected {world_local:?}, got {rt_local:?}"
    );
}

#[cfg(feature = "offscreen-test")]
mod offscreen_pixel_gates {
    use unbound_app::prelude::ImageChannelMask;
    use unbound_app::testing::{OffscreenInitError, OffscreenTestHarness, RgbaImage};
    use unbound_app::{
        AppContext, AppEvent, Application, CanvasCamera2D, CanvasTileDraw, DirtyFlags,
        Draw2dCommand, EventOutcome, ExternalTextureFilter, ExternalTextureHandle, ViewBuilder,
    };
    use unbound_canvas::{DEFAULT_TILE_HALO_PX, TilePyramidSpec};
    use unbound_gpu::PassLayer;
    use unbound_math::{Rect, Vec2};

    const BG_KEY: u64 = 0x5740_0001;
    const IMG_KEY: u64 = 0x5740_0002;
    const TILE_KEY: u64 = 0x5740_0003;
    const WORLD_KEY: u64 = 0x5740_0004;
    const UI_KEY: u64 = 0x5740_0005;

    // ------------------------------------------------------------------------
    // 1. 6 档重建滤波（Nearest / Bilinear / Bicubic / Mitchell / Lanczos2 / Lanczos3）
    // ------------------------------------------------------------------------

    struct FilterTestState {
        handle: Option<ExternalTextureHandle>,
        filter: ExternalTextureFilter,
        uploaded: bool,
    }

    #[derive(Default)]
    struct FilterTestApp;

    impl Application for FilterTestApp {
        type State = FilterTestState;

        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
            FilterTestState {
                handle: None,
                filter: ExternalTextureFilter::Nearest,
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
            let mut cmds = vec![Draw2dCommand::solid_rect_rgba(
                Rect::new(0.0, 0.0, 240.0, 240.0),
                [16, 18, 24, 255],
                0.0,
            )];
            if let Some(handle) = state.handle {
                cmds.push(
                    Draw2dCommand::external_image(
                        Rect::new(40.0, 40.0, 160.0, 160.0),
                        handle.0,
                        [0.0, 0.0, 1.0, 1.0],
                        0.0,
                        1.0,
                    )
                    .with_filter(state.filter),
                );
            }
            ui.canvas_draw_list(IMG_KEY, Some(Vec2::new(240.0, 240.0)), cmds);
        }
    }

    fn build_checker_diagonal_16x16() -> Vec<u8> {
        let mut rgba = Vec::with_capacity(16 * 16 * 4);
        for y in 0..16u32 {
            for x in 0..16u32 {
                if x == y || x + y == 15 {
                    rgba.extend_from_slice(&[240, 40, 40, 255]);
                } else if ((x / 2) + (y / 2)) % 2 == 0 {
                    rgba.extend_from_slice(&[245, 245, 240, 255]);
                } else {
                    rgba.extend_from_slice(&[20, 50, 210, 255]);
                }
            }
        }
        rgba
    }

    #[test]
    fn external_image_reconstruction_filters_produce_distinct_non_empty_pixels() {
        let mut harness = match OffscreenTestHarness::try_new(FilterTestApp, 240, 240) {
            Ok(h) => h.with_on_before_render(|rt| {
                if !rt.state().uploaded {
                    let handle = rt.asset_hub_mut().upload_external_rgba8(
                        16,
                        16,
                        true,
                        build_checker_diagonal_16x16(),
                    );
                    rt.state_mut().handle = Some(handle);
                    rt.state_mut().uploaded = true;
                    rt.invalidate();
                }
            }),
            Err(OffscreenInitError::NoVulkanDevice(reason)) => {
                eprintln!("skipping offscreen filter test: {reason}");
                return;
            }
            Err(err) => panic!("OffscreenTestHarness init failed: {err}"),
        };

        let filters = [
            ExternalTextureFilter::Nearest,
            ExternalTextureFilter::Bilinear,
            ExternalTextureFilter::Bicubic,
            ExternalTextureFilter::Mitchell,
            ExternalTextureFilter::Lanczos2,
            ExternalTextureFilter::Lanczos3,
        ];
        let region = Rect::new(40.0, 40.0, 160.0, 160.0);
        let mut frames: Vec<(ExternalTextureFilter, RgbaImage)> = Vec::with_capacity(filters.len());

        for filter in filters {
            harness.runtime_mut().state_mut().filter = filter;
            harness.runtime_mut().invalidate();
            let img = harness
                .render_frame(1.0 / 60.0)
                .expect("render filter frame");
            harness.assert_region_not_uniform(region, &format!("filter_{filter:?}_non_empty"));
            frames.push((filter, img));
        }

        for i in 0..frames.len() {
            for j in (i + 1)..frames.len() {
                let (f_a, ref img_a) = frames[i];
                let (f_b, ref img_b) = frames[j];
                let max_delta = img_a.diff_region_max_delta(img_b, region);
                let ratio = img_a.diff_region_ratio(img_b, region, 0);
                assert!(
                    max_delta > 0 && ratio > 0.0,
                    "filters {f_a:?} and {f_b:?} must produce distinguishable pixel output (max_delta={max_delta}, ratio={ratio})"
                );
            }
        }
    }

    // ------------------------------------------------------------------------
    // 2. channel_mask 与 enable_alpha 像素输出验证
    // ------------------------------------------------------------------------

    struct ChannelTestState {
        handle: Option<ExternalTextureHandle>,
        channel_mask: ImageChannelMask,
        enable_alpha: bool,
        uploaded: bool,
    }

    #[derive(Default)]
    struct ChannelTestApp;

    impl Application for ChannelTestApp {
        type State = ChannelTestState;

        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
            ChannelTestState {
                handle: None,
                channel_mask: ImageChannelMask::Rgba,
                enable_alpha: false,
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
            let mut cmds = vec![Draw2dCommand::solid_rect_rgba(
                Rect::new(0.0, 0.0, 128.0, 128.0),
                [20, 20, 20, 255],
                0.0,
            )];
            if let Some(handle) = state.handle {
                cmds.push(
                    Draw2dCommand::external_image(
                        Rect::new(16.0, 16.0, 96.0, 96.0),
                        handle.0,
                        [0.0, 0.0, 1.0, 1.0],
                        0.0,
                        1.0,
                    )
                    .with_channel_mask(state.channel_mask)
                    .with_enable_alpha(state.enable_alpha)
                    .with_filter(ExternalTextureFilter::Nearest),
                );
            }
            ui.canvas_draw_list(BG_KEY, Some(Vec2::new(128.0, 128.0)), cmds);
        }
    }

    #[test]
    fn external_image_channel_mask_and_enable_alpha_pixel_output() {
        let mut harness = match OffscreenTestHarness::try_new(ChannelTestApp, 128, 128) {
            Ok(h) => h.with_on_before_render(|rt| {
                if !rt.state().uploaded {
                    // 单色半透明测试纹理：R=220, G=130, B=40, A=128
                    let mut rgba = Vec::with_capacity(8 * 8 * 4);
                    for _ in 0..64 {
                        rgba.extend_from_slice(&[220, 130, 40, 128]);
                    }
                    let handle = rt.asset_hub_mut().upload_external_rgba8(8, 8, true, rgba);
                    rt.state_mut().handle = Some(handle);
                    rt.state_mut().uploaded = true;
                    rt.invalidate();
                }
            }),
            Err(OffscreenInitError::NoVulkanDevice(reason)) => {
                eprintln!("skipping offscreen channel_mask test: {reason}");
                return;
            }
            Err(err) => panic!("OffscreenTestHarness init failed: {err}"),
        };

        let mut render_case = |mask: ImageChannelMask, enable_alpha: bool| -> [u8; 4] {
            {
                let st = harness.runtime_mut().state_mut();
                st.channel_mask = mask;
                st.enable_alpha = enable_alpha;
            }
            harness.runtime_mut().invalidate();
            let img = harness
                .render_frame(1.0 / 60.0)
                .expect("render channel case");
            img.pixel(64, 64)
        };

        let px_red = render_case(ImageChannelMask::Red, false);
        let px_green = render_case(ImageChannelMask::Green, false);
        let px_blue = render_case(ImageChannelMask::Blue, false);

        // 单通道掩码应灰度广播至 RGB，且保持 R(220) > G(130) > B(40)
        for (label, px) in [("Red", px_red), ("Green", px_green), ("Blue", px_blue)] {
            assert!(
                (px[0] as i16 - px[1] as i16).abs() <= 2
                    && (px[1] as i16 - px[2] as i16).abs() <= 2,
                "{label} channel mask must broadcast grayscale to RGB, got {px:?}"
            );
        }
        assert!(
            px_red[0] > px_green[0] + 40 && px_green[0] > px_blue[0] + 40,
            "grayscale intensity must satisfy Red > Green > Blue: red={px_red:?}, green={px_green:?}, blue={px_blue:?}"
        );

        // enable_alpha = false 保留原始高饱和 R(220)；enable_alpha = true 与暗背景 [20,20,20] 混合后 R 显著降低
        let px_opaque = render_case(ImageChannelMask::Rgba, false);
        let px_blended = render_case(ImageChannelMask::Rgba, true);
        assert!(
            px_opaque[0] > 195 && px_blended[0] < 165 && px_opaque[0] > px_blended[0] + 40,
            "enable_alpha toggle must affect blending: opaque={px_opaque:?}, blended={px_blended:?}"
        );
    }

    // ------------------------------------------------------------------------
    // 3. ViewBuilder::canvas_tile_layer 4px Halo 内缩 UV 无接缝/渗色验证
    // ------------------------------------------------------------------------

    struct TileHaloState {
        tile_left: Option<ExternalTextureHandle>,
        tile_right: Option<ExternalTextureHandle>,
        uploaded: bool,
    }

    #[derive(Default)]
    struct TileHaloApp;

    impl Application for TileHaloApp {
        type State = TileHaloState;

        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
            TileHaloState {
                tile_left: None,
                tile_right: None,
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
            // 品红底色用于暴露任何接缝黑线或漏底
            ui.canvas_draw_list(
                TILE_KEY,
                Some(Vec2::new(200.0, 128.0)),
                vec![Draw2dCommand::solid_rect_rgba(
                    Rect::new(0.0, 0.0, 200.0, 128.0),
                    [255, 0, 255, 255],
                    0.0,
                )],
            );

            if let (Some(left), Some(right)) = (state.tile_left, state.tile_right) {
                let spec = TilePyramidSpec::new(128, 64, 64);
                let halo_uv =
                    spec.apply_halo_uv(Rect::new(0.0, 0.0, 1.0, 1.0), DEFAULT_TILE_HALO_PX);
                let uv_arr = [
                    halo_uv.min().x,
                    halo_uv.min().y,
                    halo_uv.max().x,
                    halo_uv.max().y,
                ];
                let tiles = vec![
                    CanvasTileDraw::external(left.0, Rect::new(32.0, 32.0, 64.0, 64.0), uv_arr)
                        .with_halo_uv(true)
                        .with_filter(ExternalTextureFilter::Bilinear),
                    CanvasTileDraw::external(right.0, Rect::new(96.0, 32.0, 64.0, 64.0), uv_arr)
                        .with_halo_uv(true)
                        .with_filter(ExternalTextureFilter::Bilinear),
                ];
                ui.canvas_tile_layer(tiles);
            }
        }
    }

    fn build_72x72_green_halo_tile() -> Vec<u8> {
        let mut rgba = Vec::with_capacity(72 * 72 * 4);
        for _ in 0..(72 * 72) {
            rgba.extend_from_slice(&[40, 220, 80, 255]);
        }
        rgba
    }

    #[test]
    fn canvas_tile_layer_4px_halo_uv_has_no_seam_or_bleed() {
        let mut harness = match OffscreenTestHarness::try_new(TileHaloApp, 200, 128) {
            Ok(h) => h.with_on_before_render(|rt| {
                if !rt.state().uploaded {
                    let left = rt.asset_hub_mut().upload_external_rgba8(
                        72,
                        72,
                        true,
                        build_72x72_green_halo_tile(),
                    );
                    let right = rt.asset_hub_mut().upload_external_rgba8(
                        72,
                        72,
                        true,
                        build_72x72_green_halo_tile(),
                    );
                    rt.state_mut().tile_left = Some(left);
                    rt.state_mut().tile_right = Some(right);
                    rt.state_mut().uploaded = true;
                    rt.invalidate();
                }
            }),
            Err(OffscreenInitError::NoVulkanDevice(reason)) => {
                eprintln!("skipping offscreen tile halo test: {reason}");
                return;
            }
            Err(err) => panic!("OffscreenTestHarness init failed: {err}"),
        };

        let _ = harness.render_frame(1.0 / 60.0).expect("render tile halo");
        // 接缝位于 x = 96 附近，y in 36..92：必须全部接近绿色 [40, 220, 80, 255]，无黑线或品红渗色
        for y in (36..92).step_by(4) {
            for x in 94..=97 {
                harness.assert_pixel_near(
                    x,
                    y,
                    [40, 220, 80, 255],
                    10,
                    &format!("tile_seam_{x}_{y}"),
                );
            }
        }
    }

    struct FractionalTileSeamState {
        tile_tex: Option<ExternalTextureHandle>,
        uploaded: bool,
    }

    #[derive(Default)]
    struct FractionalTileSeamApp;

    impl Application for FractionalTileSeamApp {
        type State = FractionalTileSeamState;

        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
            FractionalTileSeamState {
                tile_tex: None,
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
            // 高对比度品红底色用于放大任何 1px 背景渗色或半透明接缝
            ui.canvas_draw_list(
                TILE_KEY,
                Some(Vec2::new(200.0, 180.0)),
                vec![Draw2dCommand::solid_rect_rgba(
                    Rect::new(0.0, 0.0, 200.0, 180.0),
                    [255, 0, 255, 255],
                    0.0,
                )],
            );

            if let Some(tex) = state.tile_tex {
                let spec = TilePyramidSpec::new(128, 64, 64);
                let halo_uv =
                    spec.apply_halo_uv(Rect::new(0.0, 0.0, 1.0, 1.0), DEFAULT_TILE_HALO_PX);
                let uv_arr = [
                    halo_uv.min().x,
                    halo_uv.min().y,
                    halo_uv.max().x,
                    halo_uv.max().y,
                ];
                // 1.37x 非整数缩放：竖缝精确落在像素中心 x = 100.50，横缝落在小数边界 y = 90.37
                let tile_size = 56.0_f32 * 1.37_f32;
                let x0 = 23.78_f32;
                let y0 = 13.65_f32;
                let tiles = vec![
                    CanvasTileDraw::external(
                        tex.0,
                        Rect::new(x0, y0, tile_size, tile_size),
                        uv_arr,
                    )
                    .with_halo_uv(true)
                    .with_filter(ExternalTextureFilter::Bilinear),
                    CanvasTileDraw::external(
                        tex.0,
                        Rect::new(x0 + tile_size, y0, tile_size, tile_size),
                        uv_arr,
                    )
                    .with_halo_uv(true)
                    .with_filter(ExternalTextureFilter::Bilinear),
                    CanvasTileDraw::external(
                        tex.0,
                        Rect::new(x0, y0 + tile_size, tile_size, tile_size),
                        uv_arr,
                    )
                    .with_halo_uv(true)
                    .with_filter(ExternalTextureFilter::Lanczos3),
                    CanvasTileDraw::external(
                        tex.0,
                        Rect::new(x0 + tile_size, y0 + tile_size, tile_size, tile_size),
                        uv_arr,
                    )
                    .with_halo_uv(true)
                    .with_filter(ExternalTextureFilter::Lanczos3),
                ];
                ui.canvas_tile_layer(tiles);
            }
        }
    }

    #[test]
    fn canvas_tile_layer_fractional_boundary_has_no_background_bleed() {
        let mut harness = match OffscreenTestHarness::try_new(FractionalTileSeamApp, 200, 180) {
            Ok(h) => h.with_on_before_render(|rt| {
                if !rt.state().uploaded {
                    let tex = rt.asset_hub_mut().upload_external_rgba8(
                        72,
                        72,
                        true,
                        build_72x72_green_halo_tile(),
                    );
                    rt.state_mut().tile_tex = Some(tex);
                    rt.state_mut().uploaded = true;
                    rt.invalidate();
                }
            }),
            Err(OffscreenInitError::NoVulkanDevice(reason)) => {
                eprintln!("skipping offscreen fractional tile seam test: {reason}");
                return;
            }
            Err(err) => panic!("OffscreenTestHarness init failed: {err}"),
        };

        let _ = harness
            .render_frame(1.0 / 60.0)
            .expect("render fractional tile seam");

        // 竖缝（x = 100.50）与横缝（y = 90.37）以及十字交点附近不得出现任何品红背景渗色
        for y in (20..160).step_by(2) {
            for x in 98..=102 {
                harness.assert_pixel_near(
                    x,
                    y,
                    [40, 220, 80, 255],
                    4,
                    &format!("fractional_vertical_seam_{x}_{y}"),
                );
            }
        }
        for x in (30..170).step_by(2) {
            for y in 88..=92 {
                harness.assert_pixel_near(
                    x,
                    y,
                    [40, 220, 80, 255],
                    4,
                    &format!("fractional_horizontal_seam_{x}_{y}"),
                );
            }
        }
    }

    // ------------------------------------------------------------------------
    // 4. PassLayer::Canvas + CanvasCamera2D 平移/缩放/旋转像素位置一致性
    // ------------------------------------------------------------------------

    struct DualCameraState {
        camera: CanvasCamera2D,
    }

    #[derive(Default)]
    struct DualCameraApp;

    impl Application for DualCameraApp {
        type State = DualCameraState;

        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
            DualCameraState {
                camera: CanvasCamera2D::with_chunk_local([0, 0], Vec2::new(180.0, 140.0))
                    .with_zoom(1.5)
                    .with_rotation_rad(0.35),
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
            ui.set_canvas_camera(Some(state.camera));

            // 世界空间图元（PassLayer::Canvas）：大背景 + 中心在 (200, 150) 的 80x80 亮红矩形
            ui.canvas_draw_list_with_layer(
                WORLD_KEY,
                None,
                vec![
                    Draw2dCommand::solid_rect_rgba(
                        Rect::new(-1000.0, -1000.0, 2000.0, 2000.0),
                        [20, 25, 35, 255],
                        0.0,
                    ),
                    Draw2dCommand::solid_rect_rgba(
                        Rect::new(160.0, 110.0, 80.0, 80.0),
                        [235, 40, 40, 255],
                        0.0,
                    ),
                ],
                PassLayer::Canvas,
            );

            // 屏幕空间 UI 图元（PassLayer::Ui）：固定在左上角 (8, 8, 20, 20) 的亮青色标记
            ui.canvas_draw_list_with_layer(
                UI_KEY,
                Some(Vec2::new(400.0, 300.0)),
                vec![Draw2dCommand::solid_rect_rgba(
                    Rect::new(8.0, 8.0, 20.0, 20.0),
                    [30, 220, 230, 255],
                    0.0,
                )],
                PassLayer::Ui,
            );
        }
    }

    #[test]
    fn pass_layer_canvas_with_camera_pan_zoom_rotation_matches_world_to_screen() {
        let mut harness = match OffscreenTestHarness::try_new(DualCameraApp, 400, 300) {
            Ok(h) => h,
            Err(OffscreenInitError::NoVulkanDevice(reason)) => {
                eprintln!("skipping offscreen dual camera test: {reason}");
                return;
            }
            Err(err) => panic!("OffscreenTestHarness init failed: {err}"),
        };

        let cam = CanvasCamera2D::with_chunk_local([0, 0], Vec2::new(180.0, 140.0))
            .with_zoom(1.5)
            .with_rotation_rad(0.35);
        harness.set_canvas_camera(Some(cam));
        harness.runtime_mut().state_mut().camera = cam;
        harness.runtime_mut().invalidate();

        let _ = harness
            .render_frame(1.0 / 60.0)
            .expect("render dual camera frame");

        let viewport = Vec2::new(400.0, 300.0);
        let screen_center = cam.world_to_screen([0, 0], Vec2::new(200.0, 150.0), viewport);
        let screen_outside = cam.world_to_screen([0, 0], Vec2::new(280.0, 150.0), viewport);

        // 世界矩形中心经平移/缩放/旋转投影后必须精准命中亮红色像素
        harness.assert_pixel_near(
            screen_center.x.round() as u32,
            screen_center.y.round() as u32,
            [235, 40, 40, 255],
            8,
            "world_rect_center_matches_world_to_screen",
        );

        // 世界矩形外部点必须保持画布背景色
        harness.assert_pixel_near(
            screen_outside.x.round() as u32,
            screen_outside.y.round() as u32,
            [20, 25, 35, 255],
            8,
            "world_outside_point_matches_background",
        );

        // PassLayer::Ui 固定在屏幕空间 (18, 18)，不受 CanvasCamera2D 平移/缩放/旋转影响
        harness.assert_pixel_near(
            18,
            18,
            [30, 220, 230, 255],
            8,
            "ui_layer_stays_screen_fixed",
        );
    }

    // ------------------------------------------------------------------------
    // 5. 顺时针 90° 预旋转竖图经 IMAGE_FLAG_ROTATE_CCW90 离屏着色器采样四角精准还原
    // ------------------------------------------------------------------------
    #[test]
    fn prerotated_cw90_portrait_quad_restores_four_distinct_corner_colors() {
        struct RotateApp;

        #[derive(Default)]
        struct RotateState {
            tex: Option<ExternalTextureHandle>,
            uploaded: bool,
        }

        impl Application for RotateApp {
            type State = RotateState;

            fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
                RotateState::default()
            }

            fn reduce(
                &mut self,
                _state: &mut Self::State,
                _event: AppEvent,
                _ctx: &mut AppContext,
            ) -> EventOutcome {
                EventOutcome::new(DirtyFlags::NONE)
            }

            fn view(&mut self, state: &Self::State, view: &mut ViewBuilder<'_>) {
                let mut cmds = vec![Draw2dCommand::solid_rect_rgba(
                    Rect::new(0.0, 0.0, 200.0, 200.0),
                    [16, 16, 20, 255],
                    0.0,
                )];
                if let Some(handle) = state.tex {
                    cmds.push(
                        Draw2dCommand::external_image(
                            Rect::new(20.0, 20.0, 64.0, 128.0),
                            handle.0,
                            [0.0, 0.0, 1.0, 1.0],
                            0.0,
                            1.0,
                        )
                        .with_filter(ExternalTextureFilter::Nearest)
                        .with_rotate_ccw90(true),
                    );
                }
                view.canvas_draw_list(BG_KEY, Some(Vec2::new(200.0, 200.0)), cmds);
            }
        }

        // 构造逻辑 64x128 竖图（左上红、右上绿、左下蓝、右下黄），再顺时针旋转 90° 存入 128x64 纹理
        let logical_w = 64u32;
        let logical_h = 128u32;
        let stored_w = logical_h;
        let stored_h = logical_w;
        let mut stored_rgba = vec![0u8; (stored_w * stored_h * 4) as usize];
        for y in 0..logical_h {
            for x in 0..logical_w {
                let color: [u8; 4] = match (x < logical_w / 2, y < logical_h / 2) {
                    (true, true) => [240, 20, 20, 255],    // Top-Left: Red
                    (false, true) => [20, 240, 20, 255],   // Top-Right: Green
                    (true, false) => [20, 40, 240, 255],   // Bottom-Left: Blue
                    (false, false) => [240, 230, 20, 255], // Bottom-Right: Yellow
                };
                // CW90: (x, y) -> (H - 1 - y, x)
                let sx = logical_h - 1 - y;
                let sy = x;
                let dst = ((sy * stored_w + sx) * 4) as usize;
                stored_rgba[dst..dst + 4].copy_from_slice(&color);
            }
        }

        let mut harness = match OffscreenTestHarness::try_new(RotateApp, 200, 200) {
            Ok(h) => h.with_on_before_render(move |rt| {
                if !rt.state().uploaded {
                    let handle = rt.asset_hub_mut().upload_external_rgba8(
                        stored_w,
                        stored_h,
                        true,
                        stored_rgba.clone(),
                    );
                    rt.state_mut().tex = Some(handle);
                    rt.state_mut().uploaded = true;
                    rt.invalidate();
                }
            }),
            Err(OffscreenInitError::NoVulkanDevice(reason)) => {
                eprintln!("skipping offscreen prerotated quad test: {reason}");
                return;
            }
            Err(e) => panic!("unexpected offscreen init error: {e}"),
        };

        let _ = harness
            .render_frame(1.0 / 60.0)
            .expect("render prerotated portrait frame");

        // Quad is at (20, 20, 64, 128): check four quadrant centers
        harness.assert_pixel_near(20 + 16, 20 + 32, [240, 20, 20, 255], 12, "top_left_red");
        harness.assert_pixel_near(20 + 48, 20 + 32, [20, 240, 20, 255], 12, "top_right_green");
        harness.assert_pixel_near(20 + 16, 20 + 96, [20, 40, 240, 255], 12, "bottom_left_blue");
        harness.assert_pixel_near(
            20 + 48,
            20 + 96,
            [240, 230, 20, 255],
            12,
            "bottom_right_yellow",
        );
    }
}
