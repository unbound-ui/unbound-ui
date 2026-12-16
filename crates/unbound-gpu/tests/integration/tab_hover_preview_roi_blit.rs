//! 主帧后 ROI GPU Blit 色彩保真、`is_using_scratch()` 全矩阵、尺寸封顶与 DragProxy 回归测试（#1905）。
//!
//! 覆盖公开契约与可观测渲染结果：
//! 1. 深灰 `#2B2B2B`、中灰 `#808080`、彩色 `#3B82F6` 与 `#E05A47` 标定块经主帧后 ROI GPU Blit +
//!    `uber.frag`（置位 `IMAGE_FLAG_LINEAR_SOURCE`）采样回读，断言全部通道误差 `|ΔRGB| <= 2/255`；
//!    同时反证未置位 `IMAGE_FLAG_LINEAR_SOURCE` 时 `#2B2B2B` 必然二次伽马压暗。
//! 2. `is_using_scratch() ∈ {false, true}` × 亮/暗主题 × `100%/150%/200%` DPI 共 12 组合全矩阵：
//!    断言主帧 ROI Blit 采样输出非黑、结构保真且标定块误差 `|ΔRGB| <= 2/255`。
//! 3. `<= 512×320` 物理尺寸硬顶、`> 2×` 自动两步线性降采样与越界 ROI 夹紧契约。
//! 4. `DragProxy` 离屏快照链路（`rasterize_primitives_offscreen` 与 `rasterize_primitives_offscreen_supersampled`，
//!    含 `is_using_scratch()` 生效场景）输出经 `IMAGE_FLAG_LINEAR_SOURCE` 采样回读误差 `|ΔRGB| <= 2/255`。

use unbound_gpu::data::{
    BlendMode, CLIP_NONE, ExternalTextureFilter, GpuPayload, GpuPrimitiveInstance, GpuTransform,
    ImageChannelMask, PassLayer, PrimFlags, PrimType, SubElement,
};
use unbound_gpu::device::{gpu_test_guard, test_device};
use unbound_gpu::frame::{BackdropRequest, Camera, Renderer, SceneUpload};
use unbound_gpu::snapshot::{
    MAX_PREVIEW_SNAPSHOT_HEIGHT, MAX_PREVIEW_SNAPSHOT_WIDTH, PostFrameRoiCaptureRequest,
    SnapshotFeather,
};
use unbound_math::Color;
use unbound_theme::Token;

/// 标定色块集合：深灰 `#2B2B2B`、中灰 `#808080`、蓝色 `#3B82F6`、珊瑚红 `#E05A47`。
const CALIB_DARK_GRAY: [u8; 3] = [0x2B, 0x2B, 0x2B];
const CALIB_MID_GRAY: [u8; 3] = [0x80, 0x80, 0x80];
const CALIB_BLUE: [u8; 3] = [0x3B, 0x82, 0xF6];
const CALIB_CORAL: [u8; 3] = [0xE0, 0x5A, 0x47];

/// 主题背景标定色：暗色 `#1E1E1E` 与亮色 `#F3F3F3`。
const THEME_DARK_BG: [u8; 3] = [0x1E, 0x1E, 0x1E];
const THEME_LIGHT_BG: [u8; 3] = [0xF3, 0xF3, 0xF3];

/// 测试用自定义主题 LUT 槽位索引。
const TOKEN_BG_DARK: u16 = 400;
const TOKEN_BG_LIGHT: u16 = 401;
const TOKEN_DARK_GRAY: u16 = 402;
const TOKEN_MID_GRAY: u16 = 403;
const TOKEN_BLUE: u16 = 404;
const TOKEN_CORAL: u16 = 405;
const TOKEN_WHITE: u16 = 406;
const TOKEN_BLACK: u16 = 407;

fn build_calibrated_lut() -> Vec<[u16; 4]> {
    let mut lut = vec![[0u16; 4]; 512];
    lut[usize::from(Token::SURFACE.raw())] =
        Color::from_srgb8(THEME_DARK_BG[0], THEME_DARK_BG[1], THEME_DARK_BG[2], 255).to_rgba16f();
    lut[usize::from(TOKEN_BG_DARK)] =
        Color::from_srgb8(THEME_DARK_BG[0], THEME_DARK_BG[1], THEME_DARK_BG[2], 255).to_rgba16f();
    lut[usize::from(TOKEN_BG_LIGHT)] =
        Color::from_srgb8(THEME_LIGHT_BG[0], THEME_LIGHT_BG[1], THEME_LIGHT_BG[2], 255)
            .to_rgba16f();
    lut[usize::from(TOKEN_DARK_GRAY)] = Color::from_srgb8(
        CALIB_DARK_GRAY[0],
        CALIB_DARK_GRAY[1],
        CALIB_DARK_GRAY[2],
        255,
    )
    .to_rgba16f();
    lut[usize::from(TOKEN_MID_GRAY)] =
        Color::from_srgb8(CALIB_MID_GRAY[0], CALIB_MID_GRAY[1], CALIB_MID_GRAY[2], 255)
            .to_rgba16f();
    lut[usize::from(TOKEN_BLUE)] =
        Color::from_srgb8(CALIB_BLUE[0], CALIB_BLUE[1], CALIB_BLUE[2], 255).to_rgba16f();
    lut[usize::from(TOKEN_CORAL)] =
        Color::from_srgb8(CALIB_CORAL[0], CALIB_CORAL[1], CALIB_CORAL[2], 255).to_rgba16f();
    lut[usize::from(TOKEN_WHITE)] = Color::from_srgb8(240, 240, 240, 255).to_rgba16f();
    lut[usize::from(TOKEN_BLACK)] = Color::from_srgb8(24, 24, 24, 255).to_rgba16f();
    lut
}

fn create_renderer_with_lut(width: u32, height: u32) -> Option<Renderer> {
    let gpu = test_device()?;
    let mut renderer =
        Renderer::new(gpu, width, height).expect("offscreen renderer creation failed");
    renderer
        .write_theme(&build_calibrated_lut())
        .expect("upload calibrated theme LUT");
    Some(renderer)
}

fn solid_rect(x: f32, y: f32, w: f32, h: f32, token: u16, z: u16) -> GpuPrimitiveInstance {
    GpuPrimitiveInstance {
        chunk_id: [0, 0],
        local_pos: [x, y],
        size: [w, h],
        corner_radii: [0, 0, 0, 0],
        border_width: 0,
        shadow_blur: 0,
        transform_idx: 0,
        clip_idx: CLIP_NONE,
        fill_token_or_uv: u32::from(token),
        border_token_or_tex: u32::from(token),
        prim_type_and_flags: GpuPrimitiveInstance::pack_type(
            PrimType::RoundedRect,
            BlendMode::Normal,
            PrimFlags::with_sub(SubElement::Background, PrimFlags::EMPTY).bits(),
        ),
        z_and_opacity: GpuPrimitiveInstance::pack_z_opacity(z, 1.0),
        extra_payload_idx: 0,
    }
}

fn image_rect(
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    slot: u32,
    payload_idx: u32,
    z: u16,
) -> GpuPrimitiveInstance {
    GpuPrimitiveInstance {
        chunk_id: [0, 0],
        local_pos: [x, y],
        size: [w, h],
        corner_radii: [0, 0, 0, 0],
        border_width: 0,
        shadow_blur: 0,
        transform_idx: 0,
        clip_idx: CLIP_NONE,
        fill_token_or_uv: u32::from(Token::NONE.raw()),
        border_token_or_tex: slot,
        prim_type_and_flags: GpuPrimitiveInstance::pack_type(
            PrimType::Image,
            BlendMode::Normal,
            PrimFlags::with_sub(SubElement::Content, PrimFlags::EMPTY).bits(),
        ),
        z_and_opacity: GpuPrimitiveInstance::pack_z_opacity(z, 1.0),
        extra_payload_idx: payload_idx,
    }
}

fn read_rgba_at(pixels_bgra: &[u8], width: u32, x: u32, y: u32) -> [u8; 4] {
    let idx = ((y * width + x) * 4) as usize;
    [
        pixels_bgra[idx + 2],
        pixels_bgra[idx + 1],
        pixels_bgra[idx],
        pixels_bgra[idx + 3],
    ]
}

fn assert_rgb_within(actual: [u8; 4], expected: [u8; 3], max_delta: u8, label: &str) {
    let dr = (i16::from(actual[0]) - i16::from(expected[0])).unsigned_abs() as u8;
    let dg = (i16::from(actual[1]) - i16::from(expected[1])).unsigned_abs() as u8;
    let db = (i16::from(actual[2]) - i16::from(expected[2])).unsigned_abs() as u8;
    assert!(
        dr <= max_delta && dg <= max_delta && db <= max_delta,
        "{label}: actual RGBA={actual:?}, expected RGB={expected:?}, delta=({dr},{dg},{db}) > {max_delta}/255"
    );
}

fn sample_snapshot_via_uber(
    renderer: &mut Renderer,
    tex: &unbound_gpu::SharedSnapshotTexture,
    logical_w: f32,
    logical_h: f32,
    dpi_scale: f32,
    linear_source: bool,
    generation: u64,
) -> Vec<u8> {
    // 等待上一帧主帧与两步 Blit 在软件光栅队列上彻底完成，避免 Lavapipe 下并发改写 Bindless 描述符集。
    renderer.gpu.wait_idle();
    let slot = renderer
        .register_external_texture(tex.view(), tex.sampler())
        .expect("register SharedSnapshotTexture");
    let payload = GpuPayload::image_sampled(
        [0.0, 0.0],
        [1.0, 1.0],
        ImageChannelMask::Rgba,
        true,
        ExternalTextureFilter::Linear,
        false,
    )
    .with_image_linear_source(linear_source);
    let prim = image_rect(0.0, 0.0, logical_w, logical_h, slot, 0, 1);
    let transforms = [GpuTransform::IDENTITY];
    let payloads = [payload];
    let scene = SceneUpload {
        primitives: &[prim],
        transforms: &transforms,
        clips: &[],
        payloads: &payloads,
        generation,
        camera: Camera::ui((logical_w * dpi_scale, logical_h * dpi_scale), dpi_scale),
        key_prefix: (PassLayer::Ui as u64) << 56,
        dirty_ranges: &[],
        aux_changed: true,
        backdrops: &[],
        canvas_camera: None,
        canvas_primitive_count: 0,
    };
    renderer.render(&scene).expect("render sampled snapshot");
    let pixels = renderer.read_pixels().expect("readback sampled snapshot");
    renderer
        .release_external_texture(slot)
        .expect("release external texture slot");
    pixels
}

/// 场景 1：深灰 `#2B2B2B` / 中灰 `#808080` / 彩色 `#3B82F6` & `#E05A47` 标定块
/// 经主帧后 ROI Blit + `uber.frag` 采样回读，断言误差 `|ΔRGB| <= 2/255`；
/// 同时反证未置位 `IMAGE_FLAG_LINEAR_SOURCE` 会造成 `#2B2B2B` 严重二次伽马压暗。
#[test]
fn roi_blit_calibrated_blocks_preserve_srgb_within_two_lsb() {
    let _guard = gpu_test_guard();
    let width = 320u32;
    let height = 240u32;
    let Some(mut renderer) = create_renderer_with_lut(width, height) else {
        eprintln!("[skip] no Vulkan device available");
        return;
    };

    // 绘制背景 + 四个 120x80 标定色块（避开边角以供 ROI 裁切）
    let prims = [
        solid_rect(0.0, 0.0, width as f32, height as f32, TOKEN_BG_DARK, 0),
        solid_rect(40.0, 40.0, 120.0, 80.0, TOKEN_DARK_GRAY, 1),
        solid_rect(160.0, 40.0, 120.0, 80.0, TOKEN_MID_GRAY, 1),
        solid_rect(40.0, 120.0, 120.0, 80.0, TOKEN_BLUE, 1),
        solid_rect(160.0, 120.0, 120.0, 80.0, TOKEN_CORAL, 1),
    ];
    let transforms = [GpuTransform::IDENTITY];
    let scene = SceneUpload {
        primitives: &prims,
        transforms: &transforms,
        clips: &[],
        payloads: &[],
        generation: 1,
        camera: Camera::ui((width as f32, height as f32), 1.0),
        key_prefix: (PassLayer::Ui as u64) << 56,
        dirty_ranges: &[],
        aux_changed: true,
        backdrops: &[],
        canvas_camera: None,
        canvas_primitive_count: 0,
    };

    // 精确裁切 240x160 标定四象限 ROI
    renderer.request_post_frame_roi_capture(PostFrameRoiCaptureRequest::from_physical_rect(
        [40, 40, 240, 160],
        1.0,
    ));
    renderer.render(&scene).expect("render main frame");
    let captured = renderer
        .take_post_frame_roi_capture()
        .expect("post-frame ROI capture must succeed");
    assert_eq!(captured.texture.physical_size(), (240, 160));
    assert!(!captured.used_two_step_blit);

    // 1. 正常硬件 sRGB 路径（置位 IMAGE_FLAG_LINEAR_SOURCE）：四块标定色全部满足 |ΔRGB| <= 2/255
    let linear_pixels = sample_snapshot_via_uber(
        &mut renderer,
        &captured.texture,
        width as f32,
        height as f32,
        1.0,
        true,
        2,
    );
    assert_rgb_within(
        read_rgba_at(&linear_pixels, width, 80, 60),
        CALIB_DARK_GRAY,
        2,
        "ROI Blit #2B2B2B (IMAGE_FLAG_LINEAR_SOURCE=true)",
    );
    assert_rgb_within(
        read_rgba_at(&linear_pixels, width, 240, 60),
        CALIB_MID_GRAY,
        2,
        "ROI Blit #808080 (IMAGE_FLAG_LINEAR_SOURCE=true)",
    );
    assert_rgb_within(
        read_rgba_at(&linear_pixels, width, 80, 180),
        CALIB_BLUE,
        2,
        "ROI Blit #3B82F6 (IMAGE_FLAG_LINEAR_SOURCE=true)",
    );
    assert_rgb_within(
        read_rgba_at(&linear_pixels, width, 240, 180),
        CALIB_CORAL,
        2,
        "ROI Blit #E05A47 (IMAGE_FLAG_LINEAR_SOURCE=true)",
    );

    // 2. 反证检查：关闭 IMAGE_FLAG_LINEAR_SOURCE 时，硬件 sRGB + 软件 srgb_to_linear 双重伽马
    //    必然将深灰 #2B2B2B(43) 压暗至 <= 20，确保测试真正拦截色彩空间退化而非假绿。
    let double_gamma_pixels = sample_snapshot_via_uber(
        &mut renderer,
        &captured.texture,
        width as f32,
        height as f32,
        1.0,
        false,
        3,
    );
    let darkened = read_rgba_at(&double_gamma_pixels, width, 80, 60);
    assert!(
        darkened[0] <= 20 && darkened[1] <= 20 && darkened[2] <= 20,
        "expected double-gamma darkening when IMAGE_FLAG_LINEAR_SOURCE=false, got {darkened:?}"
    );

    renderer.retire_shared_snapshot_texture(captured.texture);
    renderer.destroy();
}

/// 场景 2：`is_using_scratch() ∈ {false, true}` × 亮/暗主题 × `100%/150%/200%` DPI 共 12 组合全矩阵。
#[test]
fn roi_blit_full_matrix_scratch_theme_dpi_fidelity() {
    let _guard = gpu_test_guard();
    let logical_w = 320.0f32;
    let logical_h = 200.0f32;
    let mut generation = 10u64;

    for &use_scratch in &[false, true] {
        for &is_dark in &[true, false] {
            for &dpi_scale in &[1.0f32, 1.5, 2.0] {
                let phys_w = (logical_w * dpi_scale).round() as u32;
                let phys_h = (logical_h * dpi_scale).round() as u32;
                let Some(mut renderer) = create_renderer_with_lut(phys_w, phys_h) else {
                    eprintln!("[skip] no Vulkan device available");
                    return;
                };

                let bg_token = if is_dark {
                    TOKEN_BG_DARK
                } else {
                    TOKEN_BG_LIGHT
                };
                let bg_expected = if is_dark {
                    THEME_DARK_BG
                } else {
                    THEME_LIGHT_BG
                };

                // 主内容区（x=0..240, y=40..200）放置背景 + 深灰 #2B2B2B + 蓝色 #3B82F6；
                // 右上角（x=248..312, y=8..36）在 use_scratch=true 时放置 BackdropRequest 触发 scratch 路径。
                let prims = [
                    solid_rect(0.0, 0.0, logical_w, logical_h, bg_token, 0),
                    solid_rect(16.0, 56.0, 96.0, 120.0, TOKEN_DARK_GRAY, 1),
                    solid_rect(128.0, 56.0, 96.0, 120.0, TOKEN_BLUE, 1),
                ];
                let transforms = [GpuTransform::IDENTITY];
                let backdrops = if use_scratch {
                    vec![BackdropRequest {
                        rect: [248.0, 8.0, 64.0, 28.0],
                        radius: 12.0,
                        corner_radii: [8.0; 4],
                        layer_key_prefix: (PassLayer::Overlay as u64) << 56,
                        split_z: 100,
                        tint_color: [0.18, 0.18, 0.20, 0.30],
                        luminosity_opacity: 0.70,
                        noise_opacity: 0.0,
                        saturation: 1.0,
                        corner_n: unbound_math::corner::CORNER_N_ROUND,
                        fade_opacity: 1.0,
                    }]
                } else {
                    Vec::new()
                };

                let scene = SceneUpload {
                    primitives: &prims,
                    transforms: &transforms,
                    clips: &[],
                    payloads: &[],
                    generation,
                    camera: Camera::ui((logical_w * dpi_scale, logical_h * dpi_scale), dpi_scale),
                    key_prefix: (PassLayer::Ui as u64) << 56,
                    dirty_ranges: &[],
                    aux_changed: true,
                    backdrops: &backdrops,
                    canvas_camera: None,
                    canvas_primitive_count: 0,
                };
                generation += 1;

                // 以逻辑 ROI 请求捕获主内容区 [0, 40, 240, 160]
                renderer.request_post_frame_roi_capture(
                    PostFrameRoiCaptureRequest::from_logical_rect(
                        [0.0, 40.0, 240.0, 160.0],
                        dpi_scale,
                    ),
                );
                renderer.render(&scene).expect("render matrix frame");
                let captured = renderer
                    .take_post_frame_roi_capture()
                    .expect("matrix ROI capture result");
                let (tw, th) = captured.texture.physical_size();
                assert!(
                    tw <= MAX_PREVIEW_SNAPSHOT_WIDTH && th <= MAX_PREVIEW_SNAPSHOT_HEIGHT,
                    "texture exceeded 512x320 cap: ({tw}, {th})"
                );

                // 将捕获快照采样渲染回视口并回读断言
                let sampled = sample_snapshot_via_uber(
                    &mut renderer,
                    &captured.texture,
                    logical_w,
                    logical_h,
                    dpi_scale,
                    true,
                    generation,
                );
                generation += 1;

                let tag = format!(
                    "scratch={use_scratch}, dark={is_dark}, dpi={dpi_scale:.1}x ({phys_w}x{phys_h})"
                );
                // 顶部留白带（原 ROI y=40..56 对应采样图 y=0..10%）：断言主题背景色保真
                let bg_px =
                    read_rgba_at(&sampled, phys_w, phys_w / 2, (phys_h as f32 * 0.05) as u32);
                assert_rgb_within(bg_px, bg_expected, 2, &format!("{tag} theme bg"));

                // 左块中心（原 ROI x=16..112/240 ≈ 26.7%, y=56..176 => 16..136/160 ≈ 47.5%）
                let dark_px = read_rgba_at(
                    &sampled,
                    phys_w,
                    (phys_w as f32 * 0.27) as u32,
                    (phys_h as f32 * 0.48) as u32,
                );
                assert_rgb_within(dark_px, CALIB_DARK_GRAY, 2, &format!("{tag} #2B2B2B"));

                // 右块中心（原 ROI x=128..224/240 ≈ 73.3%, y ≈ 47.5%）
                let blue_px = read_rgba_at(
                    &sampled,
                    phys_w,
                    (phys_w as f32 * 0.73) as u32,
                    (phys_h as f32 * 0.48) as u32,
                );
                assert_rgb_within(blue_px, CALIB_BLUE, 2, &format!("{tag} #3B82F6"));

                renderer.retire_shared_snapshot_texture(captured.texture);
                renderer.destroy();
            }
        }
    }
}

/// 场景 3：`<= 512×320` 物理尺寸封顶、`> 2×` 自动两步线性降采样与越界 ROI 夹紧。
#[test]
fn roi_blit_caps_physical_size_and_triggers_two_step_downsample() {
    let _guard = gpu_test_guard();
    let width = 1600u32;
    let height = 1000u32;
    let Some(mut renderer) = create_renderer_with_lut(width, height) else {
        eprintln!("[skip] no Vulkan device available");
        return;
    };

    // 左侧绘制深灰 #2B2B2B 标定块，右侧绘制高频黑白交替条纹验证两步降采样平滑均化而不塌黑。
    let mut prims = vec![
        solid_rect(0.0, 0.0, width as f32, height as f32, TOKEN_BG_DARK, 0),
        solid_rect(0.0, 0.0, 800.0, 1000.0, TOKEN_DARK_GRAY, 1),
    ];
    for i in 0..80 {
        let x = 800.0 + (i as f32) * 10.0;
        let tok = if i % 2 == 0 { TOKEN_WHITE } else { TOKEN_BLACK };
        prims.push(solid_rect(x, 0.0, 10.0, 1000.0, tok, 1));
    }
    let transforms = [GpuTransform::IDENTITY];
    let scene = SceneUpload {
        primitives: &prims,
        transforms: &transforms,
        clips: &[],
        payloads: &[],
        generation: 1,
        camera: Camera::ui((width as f32, height as f32), 1.0),
        key_prefix: (PassLayer::Ui as u64) << 56,
        dirty_ranges: &[],
        aux_changed: true,
        backdrops: &[],
        canvas_camera: None,
        canvas_primitive_count: 0,
    };

    // 1. 请求超大目标尺寸 (1024, 640) 与越界 ROI (0, 0, 2400, 1600)：
    //    必须夹紧到 (1600, 1000) 并强制封顶到 (512, 320)，且源/目标 = 3.125x > 2x 触发两步 Blit。
    renderer.request_post_frame_roi_capture(
        PostFrameRoiCaptureRequest::from_physical_rect([0, 0, 2400, 1600], 2.0)
            .with_max_target_size(1024, 640),
    );
    renderer.render(&scene).expect("render 1600x1000 frame");
    let two_step = renderer
        .take_post_frame_roi_capture()
        .expect("two-step ROI capture");
    assert_eq!(two_step.clamped_roi_physical, [0, 0, 1600, 1000]);
    assert_eq!(
        two_step.texture.physical_size(),
        (MAX_PREVIEW_SNAPSHOT_WIDTH, MAX_PREVIEW_SNAPSHOT_HEIGHT)
    );
    assert!(
        two_step.used_two_step_blit,
        "1600x1000 -> 512x320 (>2x) must trigger two-step linear blit"
    );

    // 验证两步降采样后的色彩精度与高频条纹平均亮度（不塌黑）
    let sampled = sample_snapshot_via_uber(
        &mut renderer,
        &two_step.texture,
        width as f32,
        height as f32,
        1.0,
        true,
        2,
    );
    assert_rgb_within(
        read_rgba_at(&sampled, width, 400, 500),
        CALIB_DARK_GRAY,
        2,
        "two-step blit #2B2B2B",
    );
    let stripe_avg_px = read_rgba_at(&sampled, width, 1200, 500);
    assert!(
        stripe_avg_px[0] >= 60 && stripe_avg_px[0] <= 230,
        "two-step blit fine stripes should remain visible mid-tone rather than collapsing to black: {stripe_avg_px:?}"
    );
    renderer.retire_shared_snapshot_texture(two_step.texture);

    // 2. 源 ROI 800x500 -> 512x320（缩放比 1.56x <= 2x）：不应触发两步 Blit。
    renderer.request_post_frame_roi_capture(PostFrameRoiCaptureRequest::from_physical_rect(
        [0, 0, 800, 500],
        1.0,
    ));
    let scene2 = SceneUpload {
        generation: 3,
        ..scene
    };
    renderer.render(&scene2).expect("render single-step ROI");
    let single_step = renderer
        .take_post_frame_roi_capture()
        .expect("single-step ROI capture");
    assert_eq!(
        single_step.texture.physical_size(),
        (MAX_PREVIEW_SNAPSHOT_WIDTH, MAX_PREVIEW_SNAPSHOT_HEIGHT)
    );
    assert!(
        !single_step.used_two_step_blit,
        "800x500 -> 512x320 (<=2x) must stay single-step blit"
    );
    renderer.retire_shared_snapshot_texture(single_step.texture);
    renderer.destroy();
}

/// 场景 4：`DragProxy` 离屏快照链路（`rasterize_primitives_offscreen` 与 `rasterize_primitives_offscreen_supersampled`）
/// 在 `is_using_scratch() ∈ {false, true}` 下均保持 `|ΔRGB| <= 2/255` 色彩保真且无黑帧。
#[test]
fn drag_proxy_offscreen_snapshot_preserves_color_with_and_without_scratch() {
    let _guard = gpu_test_guard();
    let width = 256u32;
    let height = 160u32;
    let Some(mut renderer) = create_renderer_with_lut(width, height) else {
        eprintln!("[skip] no Vulkan device available");
        return;
    };

    let prims = [
        solid_rect(0.0, 0.0, 128.0, 160.0, TOKEN_DARK_GRAY, 1),
        solid_rect(128.0, 0.0, 128.0, 160.0, TOKEN_BLUE, 1),
    ];
    let transforms = [GpuTransform::IDENTITY];
    let mut frame_gen = 1u64;

    for &(supersample, with_scratch) in &[(1.0f32, false), (2.0, false), (2.0, true)] {
        let backdrops = if with_scratch {
            vec![BackdropRequest {
                rect: [8.0, 8.0, 32.0, 24.0],
                radius: 10.0,
                corner_radii: [6.0; 4],
                layer_key_prefix: (PassLayer::Overlay as u64) << 56,
                split_z: 100,
                tint_color: [0.2, 0.2, 0.22, 0.3],
                luminosity_opacity: 0.7,
                noise_opacity: 0.0,
                saturation: 1.0,
                corner_n: unbound_math::corner::CORNER_N_ROUND,
                fade_opacity: 1.0,
            }]
        } else {
            Vec::new()
        };
        let scene = SceneUpload {
            primitives: &prims,
            transforms: &transforms,
            clips: &[],
            payloads: &[],
            generation: frame_gen,
            camera: Camera::ui((width as f32, height as f32), 1.0),
            key_prefix: (PassLayer::Ui as u64) << 56,
            dirty_ranges: &[],
            aux_changed: true,
            backdrops: &backdrops,
            canvas_camera: None,
            canvas_primitive_count: 0,
        };
        frame_gen += 1;

        let tex = if supersample <= 1.0 {
            renderer
                .rasterize_primitives_offscreen(
                    &scene,
                    [width as f32, height as f32],
                    1.0,
                    SnapshotFeather::NONE,
                )
                .expect("rasterize_primitives_offscreen")
        } else {
            renderer
                .rasterize_primitives_offscreen_supersampled(
                    &scene,
                    [width as f32, height as f32],
                    1.0,
                    supersample,
                    SnapshotFeather::NONE,
                )
                .expect("rasterize_primitives_offscreen_supersampled")
        };

        let sampled = sample_snapshot_via_uber(
            &mut renderer,
            &tex,
            width as f32,
            height as f32,
            1.0,
            true,
            frame_gen,
        );
        frame_gen += 1;

        let tag = format!("DragProxy ss={supersample:.1}x scratch={with_scratch}");
        assert_rgb_within(
            read_rgba_at(&sampled, width, 64, 100),
            CALIB_DARK_GRAY,
            2,
            &format!("{tag} #2B2B2B"),
        );
        assert_rgb_within(
            read_rgba_at(&sampled, width, 192, 100),
            CALIB_BLUE,
            2,
            &format!("{tag} #3B82F6"),
        );

        renderer.retire_shared_snapshot_texture(tex);
    }

    renderer.destroy();
}

/// 场景 5（P0-1 回归）：上一帧 `completed_roi_capture` 未被消费时再次调用
/// `request_post_frame_roi_capture`，旧在飞纹理必须进入 `DeferredDestroyQueue`
/// 延迟退役，严禁直接 drop 触发同步 `destroy_now()`。
#[test]
fn request_post_frame_roi_capture_retires_unconsumed_texture_via_deferred_queue() {
    let _guard = gpu_test_guard();
    let width = 256u32;
    let height = 160u32;
    let Some(mut renderer) = create_renderer_with_lut(width, height) else {
        eprintln!("[skip] no Vulkan device available");
        return;
    };

    let prims = [solid_rect(0.0, 0.0, 256.0, 160.0, TOKEN_DARK_GRAY, 1)];
    let transforms = [GpuTransform::IDENTITY];
    let render_one = |renderer: &mut Renderer, generation: u64| {
        let scene = SceneUpload {
            primitives: &prims,
            transforms: &transforms,
            clips: &[],
            payloads: &[],
            generation,
            camera: Camera::ui((width as f32, height as f32), 1.0),
            key_prefix: (PassLayer::Ui as u64) << 56,
            dirty_ranges: &[],
            aux_changed: true,
            backdrops: &[],
            canvas_camera: None,
            canvas_primitive_count: 0,
        };
        renderer.render(&scene).expect("render frame");
    };

    // 帧 1：预约并执行主帧后 ROI Blit，但故意不调用 `take_post_frame_roi_capture`。
    renderer.request_post_frame_roi_capture(PostFrameRoiCaptureRequest::from_physical_rect(
        [0, 0, width, height],
        1.0,
    ));
    render_one(&mut renderer, 1);

    let retired_before = renderer.retired_snapshot_count();
    // 再次预约捕获：未消费的上一帧纹理必须进入 `DeferredDestroyQueue` 而非同步销毁。
    renderer.request_post_frame_roi_capture(PostFrameRoiCaptureRequest::from_physical_rect(
        [0, 0, width, height],
        1.0,
    ));
    assert_eq!(
        renderer.retired_snapshot_count(),
        retired_before + 1,
        "overwriting unconsumed completed_roi_capture must enqueue old texture into DeferredDestroyQueue"
    );

    render_one(&mut renderer, 2);
    let captured = renderer
        .take_post_frame_roi_capture()
        .expect("second ROI capture result must be present");
    renderer.retire_shared_snapshot_texture(captured.texture);

    // 推进若干帧确保延迟销毁队列全部安全排空。
    for frame_gen in 3..=6 {
        render_one(&mut renderer, frame_gen);
    }
    assert_eq!(
        renderer.retired_snapshot_count(),
        0,
        "DeferredDestroyQueue must drain retired textures after frames_in_flight"
    );

    renderer.destroy();
}
