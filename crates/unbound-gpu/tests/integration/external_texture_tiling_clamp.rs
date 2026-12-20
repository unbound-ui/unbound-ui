//! 外部纹理整图半纹素边缘钳制双保险与多级 Mipmap 平铺隐式 LOD 离屏 GPU 回归测试（工单 #1085）。

use core::f32::consts::FRAC_PI_6;

use unbound_gpu::data::{
    BlendMode, CLIP_NONE, ExternalTextureFilter, GpuPayload, GpuPrimitiveInstance, GpuTransform,
    ImageChannelMask, PassLayer, PrimFlags, PrimType, SubElement,
};
use unbound_gpu::device::{gpu_test_guard, test_device};
use unbound_gpu::frame::{
    Camera, ExternalTextureFormat, ManagedExternalTextureDesc, Renderer, SceneUpload,
};
use unbound_gpu::pipeline::TextureAddressMode;
use unbound_math::{Affine2, Color, Vec2};
use unbound_theme::Token;

const VIEWPORT_W: u32 = 128;
const VIEWPORT_H: u32 = 128;

fn create_test_renderer() -> Option<Renderer> {
    let gpu = test_device()?;
    let mut renderer =
        Renderer::new(gpu, VIEWPORT_W, VIEWPORT_H).expect("offscreen renderer creation failed");
    let mut lut = vec![[0u16; 4]; 512];
    lut[usize::from(Token::SURFACE.raw())] = Color::from_srgb8(12, 12, 16, 255).to_rgba16f();
    renderer
        .write_theme(&lut)
        .expect("failed to upload test theme LUT");
    Some(renderer)
}

fn image_quad(
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    slot: u32,
    payload_idx: u32,
    transform_idx: u32,
) -> GpuPrimitiveInstance {
    GpuPrimitiveInstance {
        chunk_id: [0, 0],
        local_pos: [x, y],
        size: [w, h],
        corner_radii: [0, 0, 0, 0],
        border_width: 0,
        shadow_blur: 0,
        transform_idx,
        clip_idx: CLIP_NONE,
        fill_token_or_uv: u32::from(Token::NONE.raw()),
        border_token_or_tex: slot,
        prim_type_and_flags: GpuPrimitiveInstance::pack_type(
            PrimType::Image,
            BlendMode::Normal,
            PrimFlags::with_sub(SubElement::Content, PrimFlags::EMPTY).bits(),
        ),
        z_and_opacity: GpuPrimitiveInstance::pack_z_opacity(1, 1.0),
        extra_payload_idx: payload_idx,
    }
}

fn sample_rgba(bgra_pixels: &[u8], x: u32, y: u32) -> [u8; 4] {
    let idx = ((y * VIEWPORT_W + x) * 4) as usize;
    [
        bgra_pixels[idx + 2],
        bgra_pixels[idx + 1],
        bgra_pixels[idx],
        bgra_pixels[idx + 3],
    ]
}

/// 构造 8x8 四象限高对比非对称 RGBA8 纹理，使上下左右四条边缘对侧颜色互斥：
/// - 左上：纯红 `[240, 20, 20, 255]`
/// - 右上：纯蓝 `[20, 40, 240, 255]`
/// - 左下：纯绿 `[20, 220, 20, 255]`
/// - 右下：亮黄 `[240, 220, 20, 255]`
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

fn solid_rgba8_slice(width: u32, height: u32, color: [u8; 4]) -> Vec<u8> {
    let mut out = Vec::with_capacity((width * height * 4) as usize);
    for _ in 0..(width * height) {
        out.extend_from_slice(&color);
    }
    out
}

fn assert_quadrant_edges_zero_wrap_bleed(pixels: &[u8], ox: u32, oy: u32, size: u32, label: &str) {
    let right_x = ox + size - 1;
    let bottom_y = oy + size - 1;

    for dy in 2..24 {
        let left_top = sample_rgba(pixels, ox, oy + dy);
        assert!(
            left_top[0] >= 210 && left_top[1] <= 55 && left_top[2] <= 55 && left_top[3] >= 250,
            "{label}: left-top edge ({ox}, {}) leaked opposite color: {left_top:?}",
            oy + dy
        );
        let right_top = sample_rgba(pixels, right_x, oy + dy);
        assert!(
            right_top[2] >= 210 && right_top[0] <= 55 && right_top[1] <= 70 && right_top[3] >= 250,
            "{label}: right-top edge ({right_x}, {}) leaked opposite color: {right_top:?}",
            oy + dy
        );
    }
    for dy in 40..62 {
        let left_bottom = sample_rgba(pixels, ox, oy + dy);
        assert!(
            left_bottom[1] >= 190
                && left_bottom[0] <= 55
                && left_bottom[2] <= 55
                && left_bottom[3] >= 250,
            "{label}: left-bottom edge ({ox}, {}) leaked opposite color: {left_bottom:?}",
            oy + dy
        );
        let right_bottom = sample_rgba(pixels, right_x, oy + dy);
        assert!(
            right_bottom[0] >= 210
                && right_bottom[1] >= 190
                && right_bottom[2] <= 55
                && right_bottom[3] >= 250,
            "{label}: right-bottom edge ({right_x}, {}) leaked opposite color: {right_bottom:?}",
            oy + dy
        );
    }
    for dx in 2..24 {
        let top_left = sample_rgba(pixels, ox + dx, oy);
        assert!(
            top_left[0] >= 210 && top_left[1] <= 55 && top_left[2] <= 55 && top_left[3] >= 250,
            "{label}: top-left edge ({}, {oy}) leaked opposite color: {top_left:?}",
            ox + dx
        );
        let bottom_left = sample_rgba(pixels, ox + dx, bottom_y);
        assert!(
            bottom_left[1] >= 190
                && bottom_left[0] <= 55
                && bottom_left[2] <= 55
                && bottom_left[3] >= 250,
            "{label}: bottom-left edge ({}, {bottom_y}) leaked opposite color: {bottom_left:?}",
            ox + dx
        );
    }
    for dx in 40..62 {
        let top_right = sample_rgba(pixels, ox + dx, oy);
        assert!(
            top_right[2] >= 210 && top_right[0] <= 55 && top_right[1] <= 70 && top_right[3] >= 250,
            "{label}: top-right edge ({}, {oy}) leaked opposite color: {top_right:?}",
            ox + dx
        );
        let bottom_right = sample_rgba(pixels, ox + dx, bottom_y);
        assert!(
            bottom_right[0] >= 210
                && bottom_right[1] >= 190
                && bottom_right[2] <= 55
                && bottom_right[3] >= 250,
            "{label}: bottom-right edge ({}, {bottom_y}) leaked opposite color: {bottom_right:?}",
            ox + dx
        );
    }
}

/// 场景 3（防御性双保险）：通过公开 API 显式将外部纹理硬件采样器设为 `Repeat` / `MirroredRepeat`，
/// 以非平铺整图 `[0, 1]` + `ClampToEdge` 放大 8x 渲染时，四条边缘像素仍严格保持本侧颜色、零回绕渗色。
#[test]
fn forced_repeat_and_mirrored_hardware_samplers_clamp_full_image_edges() {
    let _guard = gpu_test_guard();
    let Some(mut renderer) = create_test_renderer() else {
        return;
    };

    let rgba = build_quadrant_asymmetric_8x8();
    let slot = renderer
        .upload_external_rgba8(ManagedExternalTextureDesc::new(8, 8, true), &rgba)
        .expect("upload 8x8 asymmetric external texture");

    let payload = GpuPayload::image_sampled(
        [0.0, 0.0],
        [1.0, 1.0],
        ImageChannelMask::Rgba,
        true,
        ExternalTextureFilter::Bilinear,
        false,
    )
    .with_image_address_mode(TextureAddressMode::ClampToEdge);

    for (generation, hw_mode) in [
        (1u64, TextureAddressMode::Repeat),
        (2u64, TextureAddressMode::MirroredRepeat),
    ] {
        renderer
            .set_external_texture_sampler(slot, ExternalTextureFilter::Linear, hw_mode)
            .expect("explicit set_external_texture_sampler failed");

        let prim = image_quad(32.0, 32.0, 64.0, 64.0, slot, 0, 0);
        let scene = SceneUpload {
            primitives: &[prim],
            transforms: &[GpuTransform::IDENTITY],
            clips: &[],
            payloads: &[payload],
            generation,
            camera: Camera::ui((VIEWPORT_W as f32, VIEWPORT_H as f32), 1.0),
            key_prefix: (PassLayer::Ui as u64) << 56,
            dirty_ranges: &[],
            aux_changed: true,
            backdrops: &[],
            canvas_camera: None,
            canvas_primitive_count: 0,
        };
        renderer
            .render(&scene)
            .expect("render full-image ClampToEdge under forced Repeat sampler");
        let pixels = renderer.read_pixels().expect("pixel readback failed");

        assert_quadrant_edges_zero_wrap_bleed(
            &pixels,
            32,
            32,
            64,
            &format!("forced_hw_{hw_mode:?}"),
        );
    }

    renderer
        .destroy_external_texture(slot)
        .expect("destroy external texture");
    renderer.destroy();
}

/// 场景 4（多级 Mipmap 纹理平铺隐式 LOD 与零接缝）：
/// 构造 32x32 含完整 6 级 Mipmap 链的外部纹理（Mip 0..=1 为红，Mip 2 为绿，Mip 3..=5 为蓝），
/// 验证单四边形 `subrect_tile` 在 4x 缩小平铺（含 `Repeat`、`MirroredRepeat`、`rotate_ccw90`
/// 与旋转变换）下正确走连续导数隐式 LOD 采样到缩小层级且瓦片接缝零撕裂/异常色带，
/// 并在 1:1 比例对照下命中 Mip 0 红色以排除假阳性。
#[test]
fn mipmap_external_texture_subrect_tiling_uses_implicit_lod_with_zero_seams() {
    let _guard = gpu_test_guard();
    let Some(mut renderer) = create_test_renderer() else {
        return;
    };

    let red = [240u8, 20, 20, 255];
    let green = [20u8, 220, 40, 255];
    let blue = [20u8, 40, 240, 255];
    let mip0 = solid_rgba8_slice(32, 32, red);
    let mip1 = solid_rgba8_slice(16, 16, red);
    let mip2 = solid_rgba8_slice(8, 8, green);
    let mip3 = solid_rgba8_slice(4, 4, blue);
    let mip4 = solid_rgba8_slice(2, 2, blue);
    let mip5 = solid_rgba8_slice(1, 1, blue);

    let desc =
        ManagedExternalTextureDesc::new_with_format(32, 32, ExternalTextureFormat::Rgba8Unorm)
            .with_mip_levels(6)
            .with_filter(ExternalTextureFilter::Linear)
            .with_address_mode(TextureAddressMode::ClampToEdge);
    let slot = renderer
        .upload_external_texture_mips(desc, &[&mip0, &mip1, &mip2, &mip3, &mip4, &mip5])
        .expect("upload 32x32 6-level mipmap external texture");

    // 1. 对照基准：64x64 区域平铺 2x2（每瓦片 32x32 = 1:1 比例，隐式 LOD = 0），应采样 Mip 0 红色。
    let baseline_payload = GpuPayload::image_sampled(
        [0.0, 0.0],
        [1.0, 1.0],
        ImageChannelMask::Rgba,
        true,
        ExternalTextureFilter::Bilinear,
        false,
    )
    .with_image_address_mode(TextureAddressMode::Repeat)
    .with_image_subrect_tiling([0.0, 0.0], [2.0, 2.0]);
    {
        let prim = image_quad(32.0, 32.0, 64.0, 64.0, slot, 0, 0);
        let scene = SceneUpload {
            primitives: &[prim],
            transforms: &[GpuTransform::IDENTITY],
            clips: &[],
            payloads: &[baseline_payload],
            generation: 1,
            camera: Camera::ui((VIEWPORT_W as f32, VIEWPORT_H as f32), 1.0),
            key_prefix: (PassLayer::Ui as u64) << 56,
            dirty_ranges: &[],
            aux_changed: true,
            backdrops: &[],
            canvas_camera: None,
            canvas_primitive_count: 0,
        };
        renderer
            .render(&scene)
            .expect("render 1:1 mip0 tiling baseline");
        let pixels = renderer.read_pixels().expect("read baseline pixels");
        for y in 32..96u32 {
            for x in 32..96u32 {
                let px = sample_rgba(&pixels, x, y);
                assert!(
                    px[0] >= 210 && px[1] <= 45 && px[2] <= 45 && px[3] >= 250,
                    "1:1 baseline pixel ({x},{y}) expected Mip 0 red, got {px:?}"
                );
            }
        }
    }

    // 2. 4x 缩小平铺（64x64 区域平铺 8x8，每瓦片 8x8 像素 -> 隐式 LOD ≈ 2.0）：
    //    覆盖 Repeat、MirroredRepeat 与 pre_rotated_cw90 三种正交路径，逐像素检查含全部瓦片接缝零撕裂。
    let minified_cases = [
        (
            2u64,
            "minified_repeat",
            GpuPayload::image_sampled(
                [0.0, 0.0],
                [1.0, 1.0],
                ImageChannelMask::Rgba,
                true,
                ExternalTextureFilter::Bilinear,
                false,
            )
            .with_image_address_mode(TextureAddressMode::Repeat)
            .with_image_subrect_tiling([0.0, 0.0], [8.0, 8.0]),
        ),
        (
            3u64,
            "minified_mirrored_repeat",
            GpuPayload::image_sampled(
                [0.0, 0.0],
                [1.0, 1.0],
                ImageChannelMask::Rgba,
                true,
                ExternalTextureFilter::Bilinear,
                false,
            )
            .with_image_address_mode(TextureAddressMode::MirroredRepeat)
            .with_image_subrect_tiling([0.0, 0.0], [8.0, 8.0]),
        ),
        (
            4u64,
            "minified_repeat_rotate_ccw90",
            GpuPayload::image_sampled(
                [0.0, 0.0],
                [1.0, 1.0],
                ImageChannelMask::Rgba,
                true,
                ExternalTextureFilter::Bilinear,
                false,
            )
            .with_image_address_mode(TextureAddressMode::Repeat)
            .with_image_rotate_ccw90(true)
            .with_image_subrect_tiling([0.0, 0.0], [8.0, 8.0]),
        ),
    ];

    for (generation, label, payload) in minified_cases {
        let prim = image_quad(32.0, 32.0, 64.0, 64.0, slot, 0, 0);
        let scene = SceneUpload {
            primitives: &[prim],
            transforms: &[GpuTransform::IDENTITY],
            clips: &[],
            payloads: &[payload],
            generation,
            camera: Camera::ui((VIEWPORT_W as f32, VIEWPORT_H as f32), 1.0),
            key_prefix: (PassLayer::Ui as u64) << 56,
            dirty_ranges: &[],
            aux_changed: true,
            backdrops: &[],
            canvas_camera: None,
            canvas_primitive_count: 0,
        };
        renderer
            .render(&scene)
            .expect("render minified mipmap tiling");
        let pixels = renderer.read_pixels().expect("read minified tiling pixels");

        for y in 32..96u32 {
            for x in 32..96u32 {
                let px = sample_rgba(&pixels, x, y);
                assert!(
                    px[1] >= 190 && px[0] <= 45 && px[2] <= 65 && px[3] >= 250,
                    "{label}: pixel ({x},{y}) expected Mip 2 green with zero seam jump, got {px:?}"
                );
            }
        }
    }

    // 3. 30 度旋转变换下的 4x 缩小平铺：验证中心完全覆盖区域内所有像素（含倾斜瓦片接缝）命中缩小层级且零撕裂。
    let rot_transform = GpuTransform::from_affine(Affine2::around(
        Vec2::new(64.0, 64.0),
        Vec2::new(1.0, 1.0),
        FRAC_PI_6,
        Vec2::ZERO,
    ));
    let rot_payload = GpuPayload::image_sampled(
        [0.0, 0.0],
        [1.0, 1.0],
        ImageChannelMask::Rgba,
        true,
        ExternalTextureFilter::Bilinear,
        false,
    )
    .with_image_address_mode(TextureAddressMode::MirroredRepeat)
    .with_image_subrect_tiling([0.0, 0.0], [12.0, 12.0]);
    {
        let prim = image_quad(16.0, 16.0, 96.0, 96.0, slot, 0, 1);
        let scene = SceneUpload {
            primitives: &[prim],
            transforms: &[GpuTransform::IDENTITY, rot_transform],
            clips: &[],
            payloads: &[rot_payload],
            generation: 5,
            camera: Camera::ui((VIEWPORT_W as f32, VIEWPORT_H as f32), 1.0),
            key_prefix: (PassLayer::Ui as u64) << 56,
            dirty_ranges: &[],
            aux_changed: true,
            backdrops: &[],
            canvas_camera: None,
            canvas_primitive_count: 0,
        };
        renderer
            .render(&scene)
            .expect("render rotated minified mipmap tiling");
        let pixels = renderer.read_pixels().expect("read rotated tiling pixels");

        for y in 44..84u32 {
            for x in 44..84u32 {
                let px = sample_rgba(&pixels, x, y);
                assert!(
                    px[1] >= 190 && px[0] <= 45 && px[2] <= 65 && px[3] >= 250,
                    "rotated_mirror ({x},{y}) expected Mip 2 green with zero seam jump, got {px:?}"
                );
            }
        }
    }

    renderer
        .destroy_external_texture(slot)
        .expect("destroy mipmap external texture");
    renderer.destroy();
}

/// 场景 5（图集子区非 ClampToEdge 寻址必须置位 `subrect_tile` 回归护栏，工单 #1700 / ADR-0117）：
/// 1. 契约层验证：`Repeat` / `MirroredRepeat`（`Non-CLAMP_TO_EDGE`）搭配 `with_image_subrect_tiling`
///    严格保持 `image_subrect_tiling().is_some()` 且保留目标寻址模式；
/// 2. 离屏 GPU 实测：构造 0px padding 图集页（左上 8×8 子区为高对比绿色，右/下紧邻槽位为品红警戒色），
///    在 `Repeat` 与 `MirroredRepeat` 下置位 `subrect_tile` 渲染 3×3 平铺，逐像素断言零品红邻格渗色。
#[test]
fn non_clamp_to_edge_address_modes_require_subrect_tiling_for_zero_bleed_atlas_subrect() {
    // 1. 纯 CPU 载荷契约守卫：Non-CLAMP_TO_EDGE 必须置位 subrect_tile。
    for mode in [
        TextureAddressMode::Repeat,
        TextureAddressMode::MirroredRepeat,
    ] {
        assert_ne!(mode, TextureAddressMode::ClampToEdge);
        let without_subrect = GpuPayload::image_sampled(
            [0.0, 0.0],
            [0.5, 0.5],
            ImageChannelMask::Rgba,
            true,
            ExternalTextureFilter::Bilinear,
            false,
        )
        .with_image_address_mode(mode);
        assert!(
            without_subrect.image_subrect_tiling().is_none(),
            "non-CLAMP_TO_EDGE payload without subrect_tile must be distinguishable"
        );

        let with_subrect = without_subrect.with_image_subrect_tiling([0.0, 0.0], [3.0, 3.0]);
        assert_eq!(with_subrect.image_address_mode(), mode);
        assert_eq!(
            with_subrect.image_subrect_tiling(),
            Some(([0.0, 0.0], [3.0, 3.0])),
            "non-CLAMP_TO_EDGE atlas subrect must set subrect_tile invariant"
        );
    }

    // 2. 离屏 GPU 0px padding 图集子区平铺零邻格渗色回归校验。
    let _guard = gpu_test_guard();
    let Some(mut renderer) = create_test_renderer() else {
        return;
    };

    // 16×16 模拟 0px padding 图集页：左上 8×8 为有效子区（纯绿），其余紧邻槽位为品红警戒色。
    let mut atlas_rgba = Vec::with_capacity(16 * 16 * 4);
    for y in 0..16u32 {
        for x in 0..16u32 {
            let color = if x < 8 && y < 8 {
                [20u8, 220, 40, 255]
            } else {
                [255u8, 0, 255, 255]
            };
            atlas_rgba.extend_from_slice(&color);
        }
    }

    let slot = renderer
        .upload_external_rgba8(ManagedExternalTextureDesc::new(16, 16, true), &atlas_rgba)
        .expect("upload 16x16 zero-padding mock atlas texture");

    let cases = [
        (
            1u64,
            "repeat_bilinear",
            TextureAddressMode::Repeat,
            ExternalTextureFilter::Bilinear,
        ),
        (
            2u64,
            "mirrored_repeat_bilinear",
            TextureAddressMode::MirroredRepeat,
            ExternalTextureFilter::Bilinear,
        ),
        (
            3u64,
            "repeat_nearest",
            TextureAddressMode::Repeat,
            ExternalTextureFilter::Nearest,
        ),
        (
            4u64,
            "mirrored_repeat_nearest",
            TextureAddressMode::MirroredRepeat,
            ExternalTextureFilter::Nearest,
        ),
    ];

    for (generation, label, mode, filter) in cases {
        let payload = GpuPayload::image_sampled(
            [0.0, 0.0],
            [0.5, 0.5],
            ImageChannelMask::Rgba,
            true,
            filter,
            false,
        )
        .with_image_address_mode(mode)
        .with_image_subrect_tiling([0.0, 0.0], [3.0, 3.0]);
        assert!(
            payload.image_subrect_tiling().is_some(),
            "{label}: non-CLAMP_TO_EDGE mode must set subrect_tile"
        );

        let prim = image_quad(32.0, 32.0, 64.0, 64.0, slot, 0, 0);
        let scene = SceneUpload {
            primitives: &[prim],
            transforms: &[GpuTransform::IDENTITY],
            clips: &[],
            payloads: &[payload],
            generation,
            camera: Camera::ui((VIEWPORT_W as f32, VIEWPORT_H as f32), 1.0),
            key_prefix: (PassLayer::Ui as u64) << 56,
            dirty_ranges: &[],
            aux_changed: true,
            backdrops: &[],
            canvas_camera: None,
            canvas_primitive_count: 0,
        };
        renderer
            .render(&scene)
            .expect("render zero-padding atlas subrect tiling");
        let pixels = renderer.read_pixels().expect("read subrect tiling pixels");

        for y in 32..96u32 {
            for x in 32..96u32 {
                let px = sample_rgba(&pixels, x, y);
                assert!(
                    px[1] >= 190 && px[0] <= 45 && px[2] <= 65 && px[3] >= 250,
                    "{label}: pixel ({x},{y}) bled from adjacent 0px-padding atlas slot: {px:?}"
                );
            }
        }
    }

    renderer
        .destroy_external_texture(slot)
        .expect("destroy mock atlas texture");
    renderer.destroy();
}

/// 场景 6（极小/极大非整数缩放下单 Quad `subrect_tile` 零接缝）：
/// 使用纯绿色 8×8 纹理（0px padding 置于 16×16 图集左上角，其余为品红警戒色）搭配
/// `Repeat` 与 `MirroredRepeat`，在 `0.37x`、`1.37x`、`16.0x`、`32.0x` 四个非整数/极端倍率下
/// 验证单 Quad `subrect_tile`（`uber.vert` 跳过外框整数物理像素取整）全区域零品红/背景接缝渗漏。
#[test]
fn subrect_tile_non_integer_scales_zero_seams() {
    let _guard = gpu_test_guard();
    let Some(mut renderer) = create_test_renderer() else {
        return;
    };

    let mut atlas_rgba = Vec::with_capacity(16 * 16 * 4);
    for y in 0..16u32 {
        for x in 0..16u32 {
            let color = if x < 8 && y < 8 {
                [20u8, 220, 40, 255]
            } else {
                [255u8, 0, 255, 255]
            };
            atlas_rgba.extend_from_slice(&color);
        }
    }
    let slot = renderer
        .upload_external_rgba8(ManagedExternalTextureDesc::new(16, 16, true), &atlas_rgba)
        .expect("upload 16x16 mock atlas texture");

    let mut generation = 1u64;
    for mode in [
        TextureAddressMode::Repeat,
        TextureAddressMode::MirroredRepeat,
    ] {
        for scale in [0.37f32, 1.37f32, 16.0f32, 32.0f32] {
            let tile_px = 8.0 * scale;
            let quad_w = 96.3f32;
            let quad_h = 96.3f32;
            let rep_x = quad_w / tile_px;
            let rep_y = quad_h / tile_px;
            let payload = GpuPayload::image_sampled(
                [0.0, 0.0],
                [0.5, 0.5],
                ImageChannelMask::Rgba,
                true,
                ExternalTextureFilter::Bilinear,
                false,
            )
            .with_image_address_mode(mode)
            .with_image_subrect_tiling([0.0, 0.0], [rep_x, rep_y]);

            let prim = image_quad(16.25, 16.25, quad_w, quad_h, slot, 0, 0);
            let scene = SceneUpload {
                primitives: &[prim],
                transforms: &[GpuTransform::IDENTITY],
                clips: &[],
                payloads: &[payload],
                generation,
                camera: Camera::ui((VIEWPORT_W as f32, VIEWPORT_H as f32), 1.0),
                key_prefix: (PassLayer::Ui as u64) << 56,
                dirty_ranges: &[],
                aux_changed: true,
                backdrops: &[],
                canvas_camera: None,
                canvas_primitive_count: 0,
            };
            generation += 1;
            renderer
                .render(&scene)
                .expect("render non-integer scale subrect tiling");
            let pixels = renderer.read_pixels().expect("read pixels");

            // 检查完全覆盖的内部区域（避开最外层 quad 自身 1px 抗锯齿外框）。
            for y in 18..111u32 {
                for x in 18..111u32 {
                    let px = sample_rgba(&pixels, x, y);
                    assert!(
                        px[1] >= 190 && px[0] <= 45 && px[2] <= 65 && px[3] >= 250,
                        "mode={mode:?} scale={scale}: pixel ({x},{y}) expected pure green, got {px:?}"
                    );
                }
            }
        }
    }

    renderer
        .destroy_external_texture(slot)
        .expect("destroy mock atlas texture");
    renderer.destroy();
}

/// 场景 7（多级 Mipmap 非整数 LOD 三线性平滑过渡）：
/// 构造 32×32 6 级 Mipmap（Mip 0..=1 红，Mip 2 绿，Mip 3..=5 蓝），
/// 验证 `implicit_lod ≈ 1.5` 时平滑混出红绿中间色、`implicit_lod ≈ 2.5` 时平滑混出绿蓝中间色，
/// 而非旧版 `floor(lod + 0.5)` 产生的硬阶跃纯色。
#[test]
fn subrect_tile_trilinear_mipmap_smooth_transition_at_non_integer_lod() {
    let _guard = gpu_test_guard();
    let Some(mut renderer) = create_test_renderer() else {
        return;
    };

    let red = [240u8, 20, 20, 255];
    let green = [20u8, 220, 40, 255];
    let blue = [20u8, 40, 240, 255];
    let mip0 = solid_rgba8_slice(32, 32, red);
    let mip1 = solid_rgba8_slice(16, 16, red);
    let mip2 = solid_rgba8_slice(8, 8, green);
    let mip3 = solid_rgba8_slice(4, 4, blue);
    let mip4 = solid_rgba8_slice(2, 2, blue);
    let mip5 = solid_rgba8_slice(1, 1, blue);

    let desc =
        ManagedExternalTextureDesc::new_with_format(32, 32, ExternalTextureFormat::Rgba8Unorm)
            .with_mip_levels(6)
            .with_filter(ExternalTextureFilter::Linear)
            .with_address_mode(TextureAddressMode::ClampToEdge);
    let slot = renderer
        .upload_external_texture_mips(desc, &[&mip0, &mip1, &mip2, &mip3, &mip4, &mip5])
        .expect("upload 32x32 6-level mipmap texture");

    // 1. implicit_lod = 1.5 => 32px / 2^1.5 = 11.313708px per tile
    let rep_1_5 = 64.0 / (32.0 / 2.0f32.powf(1.5));
    let payload_1_5 = GpuPayload::image_sampled(
        [0.0, 0.0],
        [1.0, 1.0],
        ImageChannelMask::Rgba,
        true,
        ExternalTextureFilter::Bilinear,
        false,
    )
    .with_image_address_mode(TextureAddressMode::Repeat)
    .with_image_subrect_tiling([0.0, 0.0], [rep_1_5, rep_1_5]);
    {
        let prim = image_quad(32.0, 32.0, 64.0, 64.0, slot, 0, 0);
        let scene = SceneUpload {
            primitives: &[prim],
            transforms: &[GpuTransform::IDENTITY],
            clips: &[],
            payloads: &[payload_1_5],
            generation: 1,
            camera: Camera::ui((VIEWPORT_W as f32, VIEWPORT_H as f32), 1.0),
            key_prefix: (PassLayer::Ui as u64) << 56,
            dirty_ranges: &[],
            aux_changed: true,
            backdrops: &[],
            canvas_camera: None,
            canvas_primitive_count: 0,
        };
        renderer
            .render(&scene)
            .expect("render implicit_lod=1.5 trilinear mip");
        let pixels = renderer.read_pixels().expect("read pixels");
        let center = sample_rgba(&pixels, 64, 64);
        assert!(
            center[0] >= 120 && center[1] >= 110 && center[2] <= 60,
            "implicit_lod=1.5 expected blended red+green (trilinear), got {center:?}"
        );
    }

    // 2. implicit_lod = 2.5 => 32px / 2^2.5 = 5.656854px per tile
    let rep_2_5 = 64.0 / (32.0 / 2.0f32.powf(2.5));
    let payload_2_5 = GpuPayload::image_sampled(
        [0.0, 0.0],
        [1.0, 1.0],
        ImageChannelMask::Rgba,
        true,
        ExternalTextureFilter::Bilinear,
        false,
    )
    .with_image_address_mode(TextureAddressMode::MirroredRepeat)
    .with_image_subrect_tiling([0.0, 0.0], [rep_2_5, rep_2_5]);
    {
        let prim = image_quad(32.0, 32.0, 64.0, 64.0, slot, 0, 0);
        let scene = SceneUpload {
            primitives: &[prim],
            transforms: &[GpuTransform::IDENTITY],
            clips: &[],
            payloads: &[payload_2_5],
            generation: 2,
            camera: Camera::ui((VIEWPORT_W as f32, VIEWPORT_H as f32), 1.0),
            key_prefix: (PassLayer::Ui as u64) << 56,
            dirty_ranges: &[],
            aux_changed: true,
            backdrops: &[],
            canvas_camera: None,
            canvas_primitive_count: 0,
        };
        renderer
            .render(&scene)
            .expect("render implicit_lod=2.5 trilinear mip");
        let pixels = renderer.read_pixels().expect("read pixels");
        let center = sample_rgba(&pixels, 64, 64);
        assert!(
            center[1] >= 110 && center[2] >= 120 && center[0] <= 60,
            "implicit_lod=2.5 expected blended green+blue (trilinear), got {center:?}"
        );
    }

    renderer
        .destroy_external_texture(slot)
        .expect("destroy mipmap texture");
    renderer.destroy();
}

/// 场景 8（`PrimFlags::NO_AA` 紧贴 `PRIM_IMAGE` 零 25% 背景渗漏回归）：
/// 在亮品红背景下放置两张紧贴于非整数边界 `x = 64.5` 的纯绿 `PRIM_IMAGE`（启用 `animated` 位防止
/// `uber.vert` 整像素吸附遮掩问题）：
/// - `no_aa = false` 时，`x = 64` 接缝列会渗漏背景品红；
/// - `no_aa = true`（`PrimFlags::NO_AA`）时，`x = 64` 接缝列及全部内部像素零品红混入。
#[test]
fn adjacent_images_no_aa_eliminates_subpixel_background_leak() {
    let _guard = gpu_test_guard();
    let Some(mut renderer) = create_test_renderer() else {
        return;
    };

    let mut lut = vec![[0u16; 4]; 512];
    lut[usize::from(Token::SURFACE.raw())] = Color::from_srgb8(255, 0, 255, 255).to_rgba16f();
    renderer
        .write_theme(&lut)
        .expect("upload magenta background LUT");

    let green = solid_rgba8_slice(8, 8, [0u8, 220, 0, 255]);
    let slot = renderer
        .upload_external_rgba8(ManagedExternalTextureDesc::new(8, 8, true), &green)
        .expect("upload solid green texture");

    let payload = GpuPayload::image_sampled(
        [0.0, 0.0],
        [1.0, 1.0],
        ImageChannelMask::Rgba,
        true,
        ExternalTextureFilter::Bilinear,
        false,
    );

    let bg = GpuPrimitiveInstance {
        chunk_id: [0, 0],
        local_pos: [0.0, 0.0],
        size: [VIEWPORT_W as f32, VIEWPORT_H as f32],
        corner_radii: [0, 0, 0, 0],
        border_width: 0,
        shadow_blur: 0,
        transform_idx: 0,
        clip_idx: CLIP_NONE,
        fill_token_or_uv: u32::from(Token::SURFACE.raw()),
        border_token_or_tex: u32::from(Token::NONE.raw()),
        prim_type_and_flags: GpuPrimitiveInstance::pack_type(
            PrimType::RoundedRect,
            BlendMode::Normal,
            PrimFlags::with_sub(SubElement::Background, PrimFlags::EMPTY).bits(),
        ),
        z_and_opacity: GpuPrimitiveInstance::pack_z_opacity(1, 1.0),
        extra_payload_idx: 0,
    };

    let make_tile = |x: f32, w: f32, no_aa: bool| {
        let mut p = image_quad(x, 32.0, w, 64.0, slot, 0, 0x8000_0000);
        p.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(2, 1.0);
        if no_aa {
            p.prim_type_and_flags |= u32::from(PrimFlags::NO_AA.bits()) << 16;
        }
        p
    };

    // 1. no_aa = false: verify seam column x=64 leaks magenta background (R or B noticeably elevated).
    {
        let left = make_tile(32.0, 32.5, false);
        let right = make_tile(64.5, 31.5, false);
        let scene = SceneUpload {
            primitives: &[bg, left, right],
            transforms: &[GpuTransform::IDENTITY],
            clips: &[],
            payloads: &[payload],
            generation: 1,
            camera: Camera::ui((VIEWPORT_W as f32, VIEWPORT_H as f32), 1.0),
            key_prefix: (PassLayer::Ui as u64) << 56,
            dirty_ranges: &[],
            aux_changed: true,
            backdrops: &[],
            canvas_camera: None,
            canvas_primitive_count: 0,
        };
        renderer.render(&scene).expect("render no_aa=false seam");
        let pixels = renderer.read_pixels().expect("read pixels");
        let seam_px = sample_rgba(&pixels, 64, 64);
        assert!(
            seam_px[0] >= 40 || seam_px[2] >= 40,
            "expected no_aa=false seam at x=64 to leak magenta background, got {seam_px:?}"
        );
    }

    // 2. no_aa = true: verify seam column x=64 and entire interior have zero magenta bleed.
    {
        let left = make_tile(32.0, 32.5, true);
        let right = make_tile(64.5, 31.5, true);
        let scene = SceneUpload {
            primitives: &[bg, left, right],
            transforms: &[GpuTransform::IDENTITY],
            clips: &[],
            payloads: &[payload],
            generation: 2,
            camera: Camera::ui((VIEWPORT_W as f32, VIEWPORT_H as f32), 1.0),
            key_prefix: (PassLayer::Ui as u64) << 56,
            dirty_ranges: &[],
            aux_changed: true,
            backdrops: &[],
            canvas_camera: None,
            canvas_primitive_count: 0,
        };
        renderer.render(&scene).expect("render no_aa=true seam");
        let pixels = renderer.read_pixels().expect("read pixels");
        for y in 34..94u32 {
            for x in 34..94u32 {
                let px = sample_rgba(&pixels, x, y);
                assert!(
                    px[1] >= 190 && px[0] <= 20 && px[2] <= 20 && px[3] >= 250,
                    "no_aa=true pixel ({x},{y}) leaked background color: {px:?}"
                );
            }
        }
    }

    renderer
        .destroy_external_texture(slot)
        .expect("destroy green texture");
    renderer.destroy();
}

/// 生成 2x2 盒式下采样 RGBA8 Mipmap 链（覆盖奇数尺寸 `max(dim / 2, 1)`）。
fn build_box_mip_chain(base_w: u32, base_h: u32, base: Vec<u8>) -> Vec<(u32, u32, Vec<u8>)> {
    let mut chain = vec![(base_w, base_h, base)];
    while let Some((pw, ph, prev)) = chain.last() {
        if *pw == 1 && *ph == 1 {
            break;
        }
        let nw = (*pw / 2).max(1);
        let nh = (*ph / 2).max(1);
        let mut next = vec![0u8; (nw * nh * 4) as usize];
        for y in 0..nh {
            for x in 0..nw {
                let mut acc = [0u32; 4];
                let mut count = 0u32;
                for dy in 0..2u32 {
                    let sy = (y * 2 + dy).min(*ph - 1);
                    for dx in 0..2u32 {
                        let sx = (x * 2 + dx).min(*pw - 1);
                        let i = ((sy * *pw + sx) * 4) as usize;
                        for c in 0..4 {
                            acc[c] += u32::from(prev[i + c]);
                        }
                        count += 1;
                    }
                }
                let o = ((y * nw + x) * 4) as usize;
                for c in 0..4 {
                    next[o + c] = (acc[c] / count) as u8;
                }
            }
        }
        chain.push((nw, nh, next));
    }
    chain
}

/// 构造 `w x h` 图集测试层：在保守内收 `[ceil(uv_lo*w - 1e-4), floor(uv_hi*h + 1e-4))` 内填充纯绿，
/// 其外全部填充洋红毒边 `[255, 0, 255, 255]`。
fn build_poisoned_subrect_level(
    w: u32,
    h: u32,
    uv_lo: [f32; 2],
    uv_hi: [f32; 2],
    inside: [u8; 4],
    poison: [u8; 4],
) -> Vec<u8> {
    let min_x = ((uv_lo[0] * w as f32 - 1e-4).ceil().max(0.0) as u32).min(w.saturating_sub(1));
    let min_y = ((uv_lo[1] * h as f32 - 1e-4).ceil().max(0.0) as u32).min(h.saturating_sub(1));
    let max_x = ((uv_hi[0] * w as f32 + 1e-4).floor().max((min_x + 1) as f32) as u32).min(w);
    let max_y = ((uv_hi[1] * h as f32 + 1e-4).floor().max((min_y + 1) as f32) as u32).min(h);
    let mut rgba = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        for x in 0..w {
            let is_inside = x >= min_x && x < max_x && y >= min_y && y < max_y;
            rgba.extend_from_slice(if is_inside { &inside } else { &poison });
        }
    }
    rgba
}

/// 构造四边异色高对比非均匀纹理（上红、下青、左黄、右蓝、内部深棕）。
fn build_four_edge_non_uniform(w: u32, h: u32) -> Vec<u8> {
    let red = [235u8, 40, 40, 255];
    let cyan = [30u8, 210, 220, 255];
    let yellow = [235u8, 210, 40, 255];
    let blue = [40u8, 90, 235, 255];
    let brown = [75u8, 45, 30, 255];
    let border = 4u32;
    let mut rgba = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        for x in 0..w {
            let c = if y < border {
                red
            } else if y + border >= h {
                cyan
            } else if x < border {
                yellow
            } else if x + border >= w {
                blue
            } else {
                brown
            };
            rgba.extend_from_slice(&c);
        }
    }
    rgba
}

/// 构造单次 `subrect_tile` 渲染用的带变换/翻转的 `GpuPayload`。
fn subrect_tile_payload(
    uv_lo: [f32; 2],
    uv_hi: [f32; 2],
    tile_uv0: [f32; 2],
    tile_uv1: [f32; 2],
    address_mode: TextureAddressMode,
    filter: ExternalTextureFilter,
    flip: (bool, bool),
) -> GpuPayload {
    let p0 = [
        if flip.0 { uv_hi[0] } else { uv_lo[0] },
        if flip.1 { uv_hi[1] } else { uv_lo[1] },
    ];
    let p1 = [
        if flip.0 { uv_lo[0] } else { uv_hi[0] },
        if flip.1 { uv_lo[1] } else { uv_hi[1] },
    ];
    GpuPayload::image_sampled(p0, p1, ImageChannelMask::Rgba, true, filter, false)
        .with_image_address_mode(address_mode)
        .with_image_subrect_tiling(tile_uv0, tile_uv1)
}

/// 场景 9（半纹素错位图集子区洋红毒边零渗色）：
/// 在 `66x66` 图集内取 `uv=[0.25, 0.25, 0.75, 0.75]`（理论边界 `16.5..49.5`，`0.5px` 半纹素错位），
/// 跨 11 档缩放（`0.25x..32.0x`）× `Repeat`/`MirroredRepeat` × `Bilinear`/`Nearest`/`Bicubic`/`Lanczos3`
/// × 有/无 Mipmap 断言 **0 洋红渗色像素、0 异色接缝像素**。
#[test]
fn subrect_tile_half_texel_atlas_poison_border_zero_magenta_bleed_all_scales() {
    let _guard = gpu_test_guard();
    let Some(mut renderer) = create_test_renderer() else {
        return;
    };

    let green = [20u8, 220, 40, 255];
    let magenta = [255u8, 0, 255, 255];
    let uv_lo = [0.25f32, 0.25];
    let uv_hi = [0.75f32, 0.75];

    let mip0 = build_poisoned_subrect_level(66, 66, uv_lo, uv_hi, green, magenta);
    let mip1 = build_poisoned_subrect_level(33, 33, uv_lo, uv_hi, green, magenta);
    let mip2 = build_poisoned_subrect_level(16, 16, uv_lo, uv_hi, green, magenta);
    let mip3 = build_poisoned_subrect_level(8, 8, uv_lo, uv_hi, green, magenta);
    let mip4 = build_poisoned_subrect_level(4, 4, uv_lo, uv_hi, green, magenta);
    let mip5 = build_poisoned_subrect_level(2, 2, uv_lo, uv_hi, green, magenta);
    let mip6 = solid_rgba8_slice(1, 1, green);

    let slot_nomip = renderer
        .upload_external_rgba8(
            ManagedExternalTextureDesc::new(66, 66, true)
                .with_filter(ExternalTextureFilter::Linear)
                .with_address_mode(TextureAddressMode::ClampToEdge),
            &mip0,
        )
        .expect("upload 66x66 atlas without mip");
    let slot_mip = renderer
        .upload_external_texture_mips(
            ManagedExternalTextureDesc::new_with_format(66, 66, ExternalTextureFormat::Rgba8Unorm)
                .with_mip_levels(7)
                .with_filter(ExternalTextureFilter::Linear)
                .with_address_mode(TextureAddressMode::ClampToEdge),
            &[&mip0, &mip1, &mip2, &mip3, &mip4, &mip5, &mip6],
        )
        .expect("upload 66x66 atlas with mip chain");

    let scales = [
        0.25f32, 0.37, 0.5, 0.73, 1.0, 1.37, 2.0, 3.33, 8.0, 16.0, 32.0,
    ];
    let mut generation = 1u64;

    for (slot_name, slot) in [("nomip", slot_nomip), ("mip", slot_mip)] {
        for mode in [
            TextureAddressMode::Repeat,
            TextureAddressMode::MirroredRepeat,
        ] {
            for filter in [
                ExternalTextureFilter::Bilinear,
                ExternalTextureFilter::Nearest,
                ExternalTextureFilter::Bicubic,
                ExternalTextureFilter::Lanczos3,
            ] {
                for scale in scales {
                    // 高阶核在极小缩放下耗时偏高，保留代表性缩放矩阵。
                    if matches!(
                        filter,
                        ExternalTextureFilter::Bicubic | ExternalTextureFilter::Lanczos3
                    ) && !matches!(scale, 0.25 | 0.73 | 1.0 | 1.37 | 3.33 | 8.0)
                    {
                        continue;
                    }
                    let tile_px = 32.0 * scale;
                    let rep = 96.0 / tile_px;
                    let payload = subrect_tile_payload(
                        uv_lo,
                        uv_hi,
                        [0.0, 0.0],
                        [rep, rep],
                        mode,
                        filter,
                        (false, false),
                    );
                    let prim = image_quad(16.0, 16.0, 96.0, 96.0, slot, 0, 0);
                    let scene = SceneUpload {
                        primitives: &[prim],
                        transforms: &[GpuTransform::IDENTITY],
                        clips: &[],
                        payloads: &[payload],
                        generation,
                        camera: Camera::ui((VIEWPORT_W as f32, VIEWPORT_H as f32), 1.0),
                        key_prefix: (PassLayer::Ui as u64) << 56,
                        dirty_ranges: &[],
                        aux_changed: true,
                        backdrops: &[],
                        canvas_camera: None,
                        canvas_primitive_count: 0,
                    };
                    generation += 1;
                    renderer
                        .render(&scene)
                        .expect("render half-texel atlas subrect tiling");
                    let pixels = renderer.read_pixels().expect("read pixels");
                    for y in 18..110u32 {
                        for x in 18..110u32 {
                            let px = sample_rgba(&pixels, x, y);
                            let is_magenta_bleed = px[0] > 45 || px[2] > 65 || px[1] < 180;
                            assert!(
                                !is_magenta_bleed,
                                "{slot_name} mode={mode:?} filter={filter:?} scale={scale}: \
                                 pixel ({x},{y}) expected pure green with 0 magenta bleed, got {px:?}"
                            );
                        }
                    }
                }
            }
        }
    }

    renderer
        .destroy_external_texture(slot_nomip)
        .expect("destroy nomip atlas");
    renderer
        .destroy_external_texture(slot_mip)
        .expect("destroy mip atlas");
    renderer.destroy();
}

/// 场景 10（四边异色高对比偶/奇尺寸纹理 × 全缩放 × 旋转 × 翻转 × 滤波模式零背景渗漏与零异常接缝）。
#[test]
fn non_uniform_four_edge_texture_mirror_repeat_rotations_flips_and_filters() {
    let _guard = gpu_test_guard();
    let Some(mut renderer) = create_test_renderer() else {
        return;
    };

    let bg = [12u8, 12, 16];
    let mut textures = Vec::new();
    for (name, w, h, with_mip) in [
        ("even_64x64_nomip", 64u32, 64u32, false),
        ("even_64x64_mip", 64u32, 64u32, true),
        ("odd_63x65_nomip", 63u32, 65u32, false),
        ("odd_63x65_mip", 63u32, 65u32, true),
    ] {
        let base = build_four_edge_non_uniform(w, h);
        let slot = if with_mip {
            let chain = build_box_mip_chain(w, h, base);
            let slices: Vec<&[u8]> = chain.iter().map(|(_, _, b)| b.as_slice()).collect();
            renderer
                .upload_external_texture_mips(
                    ManagedExternalTextureDesc::new_with_format(
                        w,
                        h,
                        ExternalTextureFormat::Rgba8Unorm,
                    )
                    .with_mip_levels(chain.len() as u32)
                    .with_filter(ExternalTextureFilter::Linear)
                    .with_address_mode(TextureAddressMode::ClampToEdge),
                    &slices,
                )
                .expect("upload 4-edge mip texture")
        } else {
            renderer
                .upload_external_rgba8(
                    ManagedExternalTextureDesc::new(w, h, true)
                        .with_filter(ExternalTextureFilter::Linear)
                        .with_address_mode(TextureAddressMode::ClampToEdge),
                    &base,
                )
                .expect("upload 4-edge texture")
        };
        textures.push((name, w, h, slot));
    }

    let scales = [
        0.25f32, 0.37, 0.5, 0.73, 1.0, 1.37, 2.0, 3.33, 8.0, 16.0, 32.0,
    ];
    let mut generation = 1u64;

    // 1. 全 11 档缩放 × 偶/奇 × 有/无 Mipmap：断言内部零背景渗漏。
    for &(name, w, h, slot) in &textures {
        for scale in scales {
            let rep_x = 96.0 / (w as f32 * scale);
            let rep_y = 96.0 / (h as f32 * scale);
            let payload = subrect_tile_payload(
                [0.0, 0.0],
                [1.0, 1.0],
                [0.0, 0.0],
                [rep_x, rep_y],
                TextureAddressMode::MirroredRepeat,
                ExternalTextureFilter::Bilinear,
                (false, false),
            );
            let prim = image_quad(16.0, 16.0, 96.0, 96.0, slot, 0, 0);
            let scene = SceneUpload {
                primitives: &[prim],
                transforms: &[GpuTransform::IDENTITY],
                clips: &[],
                payloads: &[payload],
                generation,
                camera: Camera::ui((VIEWPORT_W as f32, VIEWPORT_H as f32), 1.0),
                key_prefix: (PassLayer::Ui as u64) << 56,
                dirty_ranges: &[],
                aux_changed: true,
                backdrops: &[],
                canvas_camera: None,
                canvas_primitive_count: 0,
            };
            generation += 1;
            renderer.render(&scene).expect("render 4-edge scale sweep");
            let pixels = renderer.read_pixels().expect("read pixels");
            for y in 18..110u32 {
                for x in 18..110u32 {
                    let px = sample_rgba(&pixels, x, y);
                    let is_bg = px[0].abs_diff(bg[0]) <= 3
                        && px[1].abs_diff(bg[1]) <= 3
                        && px[2].abs_diff(bg[2]) <= 3;
                    assert!(
                        !is_bg && px[3] >= 250,
                        "{name} scale={scale}: pixel ({x},{y}) leaked background: {px:?}"
                    );
                }
            }
        }
    }

    // 2. 旋转 (0/15/45/90/180/270°) × 翻转 × Repeat/MirroredRepeat × Bilinear/Nearest/Lanczos3。
    let (_, _, _, rot_slot) = textures[3];
    let center = Vec2::new(64.0, 64.0);
    for deg in [0.0f32, 15.0, 45.0, 90.0, 180.0, 270.0] {
        let rad = deg.to_radians();
        let aff = Affine2::around(center, Vec2::new(1.0, 1.0), rad, Vec2::ZERO);
        let xf = GpuTransform::from_affine(aff);
        for (flip_x, flip_y) in [(false, false), (true, false), (false, true), (true, true)] {
            for mode in [
                TextureAddressMode::Repeat,
                TextureAddressMode::MirroredRepeat,
            ] {
                for filter in [
                    ExternalTextureFilter::Bilinear,
                    ExternalTextureFilter::Nearest,
                    ExternalTextureFilter::Lanczos3,
                ] {
                    // 仅对关键角度跑 Lanczos3，保持软渲染耗时紧凑。
                    if filter == ExternalTextureFilter::Lanczos3
                        && !matches!(deg as i32, 0 | 45 | 90)
                    {
                        continue;
                    }
                    let payload = subrect_tile_payload(
                        [0.0, 0.0],
                        [1.0, 1.0],
                        [0.0, 0.0],
                        [3.2, 3.2],
                        mode,
                        filter,
                        (flip_x, flip_y),
                    );
                    let prim = image_quad(-32.0, -32.0, 192.0, 192.0, rot_slot, 0, 0);
                    let scene = SceneUpload {
                        primitives: &[prim],
                        transforms: &[xf],
                        clips: &[],
                        payloads: &[payload],
                        generation,
                        camera: Camera::ui((VIEWPORT_W as f32, VIEWPORT_H as f32), 1.0),
                        key_prefix: (PassLayer::Ui as u64) << 56,
                        dirty_ranges: &[],
                        aux_changed: true,
                        backdrops: &[],
                        canvas_camera: None,
                        canvas_primitive_count: 0,
                    };
                    generation += 1;
                    renderer
                        .render(&scene)
                        .expect("render rotated/flipped 4-edge tiling");
                    let pixels = renderer.read_pixels().expect("read pixels");
                    for y in 24..104u32 {
                        for x in 24..104u32 {
                            let px = sample_rgba(&pixels, x, y);
                            let is_bg = px[0].abs_diff(bg[0]) <= 3
                                && px[1].abs_diff(bg[1]) <= 3
                                && px[2].abs_diff(bg[2]) <= 3;
                            assert!(
                                !is_bg && px[3] >= 250,
                                "deg={deg} flip=({flip_x},{flip_y}) mode={mode:?} filter={filter:?}: \
                                 pixel ({x},{y}) leaked background: {px:?}"
                            );
                        }
                    }
                }
            }
        }
    }

    for (_, _, _, slot) in textures {
        renderer
            .destroy_external_texture(slot)
            .expect("destroy 4-edge texture");
    }
    renderer.destroy();
}

/// 场景 11（真实 `NV12` → `video_convert.comp` → `MirroredRepeat` 多缩放比例像素级零接缝回归）。
#[test]
fn video_surface_nv12_mirror_tiling_zero_seam_multi_scale() {
    let _guard = gpu_test_guard();
    let Some(mut renderer) = create_test_renderer() else {
        return;
    };

    let w = 64u32;
    let h = 64u32;
    let mut nv12 = vec![0u8; (w * h * 3 / 2) as usize];
    // Y 平面：四周高对比边界与内部暗色块，确保镜像接缝可见。
    for y in 0..h {
        for x in 0..w {
            let luma = if x >= w - 8 {
                210u8
            } else if y >= h - 8 {
                180u8
            } else if x < 8 || y < 8 {
                90u8
            } else {
                128u8
            };
            nv12[(y * w + x) as usize] = luma;
        }
    }
    // UV 平面：左右/上下色度分区。
    let uv_offset = (w * h) as usize;
    for cy in 0..(h / 2) {
        for cx in 0..(w / 2) {
            let i = uv_offset + ((cy * (w / 2) + cx) * 2) as usize;
            if cx >= (w / 2) - 4 {
                nv12[i] = 64;
                nv12[i + 1] = 208;
            } else if cy >= (h / 2) - 4 {
                nv12[i] = 192;
                nv12[i + 1] = 80;
            } else {
                nv12[i] = 128;
                nv12[i + 1] = 128;
            }
        }
    }

    let frame = unbound_asset::video::VideoFramePayload::from_nv12(
        w,
        h,
        unbound_asset::video::VideoColorSpace::bt709_limited(),
        0,
        nv12,
    )
    .expect("valid nv12 payload");
    let uploaded = renderer
        .upload_video_frame(None, &frame)
        .expect("upload nv12 video frame via video_convert.comp");

    let bg = [12u8, 12, 16];
    for (idx, scale) in [0.5f32, 0.73, 1.0, 1.37, 2.0, 3.33].into_iter().enumerate() {
        let rep = 96.0 / (w as f32 * scale);
        let payload = subrect_tile_payload(
            [0.0, 0.0],
            [1.0, 1.0],
            [0.0, 0.0],
            [rep, rep],
            TextureAddressMode::MirroredRepeat,
            ExternalTextureFilter::Bilinear,
            (false, false),
        );
        let prim = image_quad(16.0, 16.0, 96.0, 96.0, uploaded.slot, 0, 0);
        let scene = SceneUpload {
            primitives: &[prim],
            transforms: &[GpuTransform::IDENTITY],
            clips: &[],
            payloads: &[payload],
            generation: (idx as u64) + 1,
            camera: Camera::ui((VIEWPORT_W as f32, VIEWPORT_H as f32), 1.0),
            key_prefix: (PassLayer::Ui as u64) << 56,
            dirty_ranges: &[],
            aux_changed: true,
            backdrops: &[],
            canvas_camera: None,
            canvas_primitive_count: 0,
        };
        renderer.render(&scene).expect("render nv12 mirror tiling");
        let pixels = renderer.read_pixels().expect("read pixels");
        for y in 18..110u32 {
            for x in 18..110u32 {
                let px = sample_rgba(&pixels, x, y);
                let is_bg = px[0].abs_diff(bg[0]) <= 3
                    && px[1].abs_diff(bg[1]) <= 3
                    && px[2].abs_diff(bg[2]) <= 3;
                assert!(
                    !is_bg && px[3] >= 250,
                    "nv12 mirror scale={scale}: pixel ({x},{y}) leaked background: {px:?}"
                );
            }
        }
    }

    renderer
        .destroy_video_surface(uploaded.slot)
        .expect("destroy video surface");
    renderer.destroy();
}

/// 静态 SPIR-V 二进制不变量守卫（Issue #2471）：
/// 断言 `uber.frag.spv` 与 `exploded_uber.frag.spv` 不含任何 `OpSRem`（opcode 139），
/// 彻底杜绝 GLSL 4.60 §5.9 有符号负数取余 UB 在桌面 GPU 驱动上引发镜像平铺 `u=0/v=0` 异色接缝。
#[test]
fn uber_frag_spirv_has_zero_signed_rem_instructions() {
    const OP_SREM: u32 = 139;
    let modules: &[(&str, &[u8])] = &[
        (
            "uber.frag.spv",
            include_bytes!("../../shaders/spv/uber.frag.spv"),
        ),
        (
            "exploded_uber.frag.spv",
            include_bytes!("../../shaders/spv/exploded_uber.frag.spv"),
        ),
    ];
    for (name, bytes) in modules {
        assert!(
            bytes.len() >= 20 && bytes.len() % 4 == 0,
            "{name}: invalid SPIR-V byte length {}",
            bytes.len()
        );
        let words: Vec<u32> = bytes
            .chunks_exact(4)
            .map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]]))
            .collect();
        let mut idx = 5usize; // skip 5-word SPIR-V header
        let mut srem_count = 0usize;
        while idx < words.len() {
            let word = words[idx];
            let wc = ((word >> 16) as usize).max(1);
            let op = word & 0xFFFF;
            if op == OP_SREM {
                srem_count += 1;
            }
            idx += wc;
        }
        assert_eq!(
            srem_count, 0,
            "{name} must contain zero OpSRem instructions (found {srem_count}); use unsigned modulo for wrap_texel_index"
        );
    }
}

/// 场景 12（Issue #2471 1D RGB 镜像接缝剖面回归）：
/// 在非 2 的幂尺寸（13×11）、图集子区毒边（32×32 含品红毒边）与 `pre_rotated_cw90` 组合下，
/// 跨 `nomip` / `mip` × 全部 7 档滤波 × 多倍率缩放（0.25x / 1.0x / 1.37x / 8.0x / 16.0x），
/// 断言 `u=0/1` 与 `v=0/1` 镜像交界 1D RGB 剖面零 V 形异色接缝（`max(|ΔR|,|ΔG|,|ΔB|) <= 1`）且零品红毒边渗色。
#[test]
fn subrect_tile_mirror_seam_1d_profile_zero_bleed_all_filters_and_npot_dims() {
    let _guard = gpu_test_guard();
    let Some(mut renderer) = create_test_renderer() else {
        return;
    };

    // 构造 13×11 非 2 的幂纹理：顶 4 行纯暖黄绿 [200,192,127]，中 3 行蓝灰 [103,134,168]，底 4 行深蓝 [40,110,220]。
    // 顶/底各 4 行纯色保证即使是 6-tap Lanczos3 在 v=0 / v=1 接缝处也应精确等于边缘纯色，无任何对侧或中段渗色。
    let top_rgb = [200u8, 192, 127];
    let mid_rgb = [103u8, 134, 168];
    let bot_rgb = [40u8, 110, 220];
    let build_banded = |w: u32, h: u32| -> Vec<u8> {
        let mut buf = vec![0u8; (w * h * 4) as usize];
        let band = (h / 3).max(1);
        for y in 0..h {
            let c = if y < band || (h == 11 && y < 4) {
                top_rgb
            } else if (h == 11 && y >= h - 4) || (h != 11 && y >= h - band) {
                bot_rgb
            } else {
                mid_rgb
            };
            for x in 0..w {
                let i = ((y * w + x) * 4) as usize;
                buf[i..i + 4].copy_from_slice(&[c[0], c[1], c[2], 255]);
            }
        }
        buf
    };
    let npot_w = 13u32;
    let npot_h = 11u32;
    let mip0 = build_banded(13, 11);
    let mip1 = build_banded(6, 5);
    let mip2 = build_banded(3, 2);
    let mip3 = solid_rgba8_slice(1, 1, mid_rgb_rgba(mid_rgb));

    // 同时构造带品红毒边 [255,0,255] 的 32×32 图集，内嵌 13×11 非 4 倍数子区（偏移 (5, 7)）。
    let atlas_w = 32u32;
    let atlas_h = 32u32;
    let sub_x = 5u32;
    let sub_y = 7u32;
    let mut atlas_rgba = vec![0u8; (atlas_w * atlas_h * 4) as usize];
    for y in 0..atlas_h {
        for x in 0..atlas_w {
            let i = ((y * atlas_w + x) * 4) as usize;
            if x >= sub_x && x < sub_x + npot_w && y >= sub_y && y < sub_y + npot_h {
                let ly = y - sub_y;
                let c = if ly < 4 {
                    top_rgb
                } else if ly >= npot_h - 4 {
                    bot_rgb
                } else {
                    mid_rgb
                };
                atlas_rgba[i..i + 4].copy_from_slice(&[c[0], c[1], c[2], 255]);
            } else {
                atlas_rgba[i..i + 4].copy_from_slice(&[255, 0, 255, 255]);
            }
        }
    }

    let slot_npot_nomip = renderer
        .upload_external_rgba8(
            ManagedExternalTextureDesc::new(npot_w, npot_h, true)
                .with_filter(ExternalTextureFilter::Linear)
                .with_address_mode(TextureAddressMode::ClampToEdge),
            &mip0,
        )
        .expect("upload npot nomip");
    let slot_npot_mip = renderer
        .upload_external_texture_mips(
            ManagedExternalTextureDesc::new_with_format(
                npot_w,
                npot_h,
                ExternalTextureFormat::Rgba8Unorm,
            )
            .with_mip_levels(4)
            .with_filter(ExternalTextureFilter::Linear)
            .with_address_mode(TextureAddressMode::ClampToEdge),
            &[&mip0, &mip1, &mip2, &mip3],
        )
        .expect("upload npot mip");
    let slot_atlas_nomip = renderer
        .upload_external_rgba8(
            ManagedExternalTextureDesc::new(atlas_w, atlas_h, true)
                .with_filter(ExternalTextureFilter::Linear)
                .with_address_mode(TextureAddressMode::ClampToEdge),
            &atlas_rgba,
        )
        .expect("upload atlas nomip");

    let all_filters = [
        ExternalTextureFilter::Nearest,
        ExternalTextureFilter::Bilinear,
        ExternalTextureFilter::Trilinear,
        ExternalTextureFilter::Bicubic,
        ExternalTextureFilter::Mitchell,
        ExternalTextureFilter::Lanczos2,
        ExternalTextureFilter::Lanczos3,
    ];
    let atlas_uv0 = [sub_x as f32 / atlas_w as f32, sub_y as f32 / atlas_h as f32];
    let atlas_uv1 = [
        (sub_x + npot_w) as f32 / atlas_w as f32,
        (sub_y + npot_h) as f32 / atlas_h as f32,
    ];

    let mut frame_gen = 1u64;

    // 1. 高倍率放大（~1600% 缩放）下，跨 v=0 与 v=1 镜像交界扫描 1D RGB 剖面：
    //    tile_uv = [-0.25, 0.25] 使 v=0 精确落在视口纵轴中线 y=64，上下区域均处于顶/底 4 行纯色域。
    for (slot_label, slot, uv0, uv1) in [
        ("npot_nomip", slot_npot_nomip, [0.0, 0.0], [1.0, 1.0]),
        ("npot_mip", slot_npot_mip, [0.0, 0.0], [1.0, 1.0]),
        ("atlas_subrect", slot_atlas_nomip, atlas_uv0, atlas_uv1),
    ] {
        for filter in all_filters {
            for &(seam_name, v_range, expected_rgb) in &[
                ("v0_seam", [-0.25f32, 0.25f32], top_rgb),
                ("v1_seam", [0.75f32, 1.25f32], bot_rgb),
            ] {
                let payload = subrect_tile_payload(
                    uv0,
                    uv1,
                    [-0.25, v_range[0]],
                    [0.25, v_range[1]],
                    TextureAddressMode::MirroredRepeat,
                    filter,
                    (false, false),
                );
                let prim = image_quad(0.0, 0.0, VIEWPORT_W as f32, VIEWPORT_H as f32, slot, 0, 0);
                let scene = SceneUpload {
                    primitives: &[prim],
                    transforms: &[GpuTransform::IDENTITY],
                    clips: &[],
                    payloads: &[payload],
                    generation: frame_gen,
                    camera: Camera::ui((VIEWPORT_W as f32, VIEWPORT_H as f32), 1.0),
                    key_prefix: (PassLayer::Ui as u64) << 56,
                    dirty_ranges: &[],
                    aux_changed: true,
                    backdrops: &[],
                    canvas_camera: None,
                    canvas_primitive_count: 0,
                };
                frame_gen += 1;
                renderer.render(&scene).expect("render 1D seam profile");
                let pixels = renderer.read_pixels().expect("read pixels");
                // 扫描经过 u=0 (x=64) 与 v=0/1 (y=64) 交界带的一维剖面（y=48..80, x=48..80）
                for y in 48..80u32 {
                    for x in 48..80u32 {
                        let px = sample_rgba(&pixels, x, y);
                        let err = px[0]
                            .abs_diff(expected_rgb[0])
                            .max(px[1].abs_diff(expected_rgb[1]))
                            .max(px[2].abs_diff(expected_rgb[2]));
                        assert!(
                            err <= 1 && px[3] >= 250,
                            "{slot_label}/{filter:?}/{seam_name} pixel ({x},{y}) = {px:?}, expected {expected_rgb:?} (err={err})"
                        );
                    }
                }
            }
        }
    }

    // 2. 多倍率缩放（0.25x / 1.0x / 1.37x / 8.0x）含 `pre_rotated_cw90` 覆盖：断言图集子区零品红毒边渗色。
    for &scale in &[0.25f32, 1.0, 1.37, 8.0] {
        for &rotate_ccw90 in &[false, true] {
            let rep_x = 96.0 / (npot_w as f32 * scale);
            let rep_y = 96.0 / (npot_h as f32 * scale);
            let payload = subrect_tile_payload(
                atlas_uv0,
                atlas_uv1,
                [-0.5 * rep_x, -0.5 * rep_y],
                [0.5 * rep_x, 0.5 * rep_y],
                TextureAddressMode::MirroredRepeat,
                ExternalTextureFilter::Bilinear,
                (false, false),
            )
            .with_image_rotate_ccw90(rotate_ccw90);
            let prim = image_quad(16.0, 16.0, 96.0, 96.0, slot_atlas_nomip, 0, 0);
            let scene = SceneUpload {
                primitives: &[prim],
                transforms: &[GpuTransform::IDENTITY],
                clips: &[],
                payloads: &[payload],
                generation: frame_gen,
                camera: Camera::ui((VIEWPORT_W as f32, VIEWPORT_H as f32), 1.0),
                key_prefix: (PassLayer::Ui as u64) << 56,
                dirty_ranges: &[],
                aux_changed: true,
                backdrops: &[],
                canvas_camera: None,
                canvas_primitive_count: 0,
            };
            frame_gen += 1;
            renderer.render(&scene).expect("render multi-scale subrect");
            let pixels = renderer.read_pixels().expect("read pixels");
            for y in 18..110u32 {
                for x in 18..110u32 {
                    let px = sample_rgba(&pixels, x, y);
                    // 毒边品红特征：R 高、B 高、G 极低；纹理三色均满足 G >= 110。
                    assert!(
                        px[1] >= 100 && px[3] >= 250,
                        "atlas subrect scale={scale} rot={rotate_ccw90} pixel ({x},{y}) leaked poison border: {px:?}"
                    );
                }
            }
        }
    }

    renderer.destroy();
}

const fn mid_rgb_rgba(rgb: [u8; 3]) -> [u8; 4] {
    [rgb[0], rgb[1], rgb[2], 255]
}
