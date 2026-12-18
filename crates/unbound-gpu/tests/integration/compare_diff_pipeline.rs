//! GPU 双纹理视觉对比差值管线（64B `GpuCompareDiffParams` + `scratch_bda4`）
//! 逐像素 `<= 2 LSB` 离屏 Vulkan 回归测试（ADR-0144，工单 #2189）。
//!
//! 完整覆盖：
//! 1. 5 档差值算子（Signed / Abs / Squared / RelAbs / Tolerance）× 4 档视觉映射
//!    （Grayscale / PosNeg 含色盲友好 / Turbo / FalseColorLog）× 方向翻转与 EV 增益；
//! 2. 全部 7 态 `HdrChannelMode`（先通道掩码再求差）及独立 Alpha 差异棋盘格底；
//! 3. 全部 5 档混合对比模式（Wipe 水平与垂直 / Blend / Blink / Checkerboard / Diff）；
//! 4. 副源越界 UV（`uv ∉ [0, 1]`）自动返回透明零值，杜绝边缘钳制伪差异；
//! 5. 双 8-bit SDR（sRGB 码值口径）与 HDR `Rgba16Float`（线性浮点口径）及混合源双口径；
//! 6. `IMAGE_FLAG_COMPARE_DIFF | IMAGE_FLAG_EXTENDED_INSPECTOR | IMAGE_FLAG_SUBRECT_TILE`
//!    三标志位正交共存；
//! 7. 主图形 `uber` 与爆炸视图 `exploded_uber` 双片元管线逐像素一致性。

use unbound_gpu::compare_diff::{
    CompareColorMap, CompareDiffOp, CompareDiffParams, CompareMode, evaluate_compare_texels,
};
use unbound_gpu::data::{
    BlendMode, CLIP_NONE, ExternalTextureFilter, GpuPayload, GpuPrimitiveInstance, GpuTransform,
    IMAGE_FLAG_COMPARE_DIFF, IMAGE_FLAG_EXTENDED_INSPECTOR, IMAGE_FLAG_SUBRECT_TILE,
    ImageChannelMask, PassLayer, PrimFlags, PrimType, SubElement,
};
use unbound_gpu::device::{gpu_test_guard, test_device};
use unbound_gpu::exploded::{
    ExplodedViewConfig, exploded_orbit_eye, exploded_perspective_view_proj,
    pack_exploded_layer_entry,
};
use unbound_gpu::frame::{
    Camera, ExternalTextureFormat, ManagedExternalTextureDesc, Renderer, SceneUpload,
};
use unbound_gpu::inspector::{HdrChannelMode, HdrInspectorParams, HdrToneMapOp};
use unbound_gpu::pipeline::TextureAddressMode;
use unbound_math::{Color, f16_to_f32, f32_to_f16};
use unbound_theme::Token;

const VIEWPORT_W: u32 = 128;
const VIEWPORT_H: u32 = 128;
const PIXEL_TOLERANCE: u8 = 2;

/// 创建清屏色为纯线性黑 `[0.0, 0.0, 0.0, 1.0]` 的离屏渲染器，确保半透明合成可精确解析。
fn create_test_renderer() -> Option<Renderer> {
    let gpu = test_device()?;
    let mut renderer =
        Renderer::new(gpu, VIEWPORT_W, VIEWPORT_H).expect("offscreen renderer creation failed");
    let mut lut = vec![[0u16; 4]; 512];
    lut[usize::from(Token::SURFACE.raw())] = Color::from_srgb8(0, 0, 0, 255).to_rgba16f();
    renderer
        .write_theme(&lut)
        .expect("failed to upload test theme LUT");
    Some(renderer)
}

/// 打包 8-bit SDR `Rgba8Unorm` 纹理字节流，并同步返回归一化 sRGB 码值 `[f32; 4]` 供参考求值。
fn pack_rgba8_texels(texels: &[[u8; 4]]) -> (Vec<u8>, Vec<[f32; 4]>) {
    let mut bytes = Vec::with_capacity(texels.len() * 4);
    let mut normalized = Vec::with_capacity(texels.len());
    for px in texels {
        bytes.extend_from_slice(px);
        normalized.push([
            f32::from(px[0]) / 255.0,
            f32::from(px[1]) / 255.0,
            f32::from(px[2]) / 255.0,
            f32::from(px[3]) / 255.0,
        ]);
    }
    (bytes, normalized)
}

/// 打包 `Rgba16Float` 线性浮点纹理字节流，并同步返回经 f16 量化后的精确 `f32` 纹素数组。
fn pack_rgba16f_texels(texels: &[[f32; 4]]) -> (Vec<u8>, Vec<[f32; 4]>) {
    let mut packed = Vec::with_capacity(texels.len());
    let mut quantized = Vec::with_capacity(texels.len());
    for px in texels {
        let bits = [
            f32_to_f16(px[0]),
            f32_to_f16(px[1]),
            f32_to_f16(px[2]),
            f32_to_f16(px[3]),
        ];
        packed.push(bits);
        quantized.push([
            f16_to_f32(bits[0]),
            f16_to_f32(bits[1]),
            f16_to_f32(bits[2]),
            f16_to_f32(bits[3]),
        ]);
    }
    let bytes: &[u8] = bytemuck::cast_slice(&packed);
    (bytes.to_vec(), quantized)
}

/// 构造无边缘抗锯齿的图像图元实例，避免边缘 1px AA 衰减干扰逐像素精度验证。
fn image_quad(x: f32, y: f32, w: f32, h: f32, slot: u32, payload_idx: u32) -> GpuPrimitiveInstance {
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
            PrimFlags::with_sub(SubElement::Content, PrimFlags::NO_AA).bits(),
        ),
        z_and_opacity: GpuPrimitiveInstance::pack_z_opacity(1, 1.0),
        extra_payload_idx: payload_idx,
    }
}

/// 构造挂载 64B 双纹理对比参数（以及可选 64B 扩展检视参数）的图像载荷。
fn compare_payload(
    filter: ExternalTextureFilter,
    address_mode: TextureAddressMode,
    compare_idx: u32,
    extended_inspector_idx: Option<u32>,
) -> GpuPayload {
    let mut payload = GpuPayload::image_sampled(
        [0.0, 0.0],
        [1.0, 1.0],
        ImageChannelMask::Rgba,
        true,
        filter,
        false,
    )
    .with_image_address_mode(address_mode)
    .with_compare_diff_idx(compare_idx);
    if let Some(ext_idx) = extended_inspector_idx {
        payload = payload.with_extended_inspector_idx(ext_idx);
    }
    payload
}

/// 渲染单个绑定双纹理对比参数（可选叠加扩展检视参数）的图像四边形并回读 BGRA8 像素缓冲。
#[expect(clippy::too_many_arguments)]
fn render_compare_quad(
    renderer: &mut Renderer,
    primary_slot: u32,
    second_slot: u32,
    quad_origin: (f32, f32),
    quad_size: (f32, f32),
    payload: GpuPayload,
    cmp_params: &CompareDiffParams,
    ext_params: Option<&HdrInspectorParams>,
    generation: u64,
) -> Vec<u8> {
    renderer.write_compare_diff_params(&[cmp_params.to_gpu_params(second_slot)]);
    if let Some(ext) = ext_params {
        renderer.write_inspector_params(&[ext.to_gpu_params()]);
    } else {
        renderer.clear_inspector_params();
    }
    let prim = image_quad(
        quad_origin.0,
        quad_origin.1,
        quad_size.0,
        quad_size.1,
        primary_slot,
        0,
    );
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
    renderer.render(&scene).expect("offscreen render failed");
    renderer.read_pixels().expect("pixel readback failed")
}

/// 从 BGRA8 回读缓冲采样指定像素并转换为 RGBA8。
fn sample_rgba(pixels: &[u8], x: u32, y: u32) -> [u8; 4] {
    let idx = ((y * VIEWPORT_W + x) * 4) as usize;
    [
        pixels[idx + 2],
        pixels[idx + 1],
        pixels[idx],
        pixels[idx + 3],
    ]
}

fn srgb_to_linear_scalar(v: f32) -> f32 {
    let c = v.clamp(0.0, 1.0);
    if c <= 0.040_45 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

fn linear_to_srgb_scalar(v: f32) -> f32 {
    let c = v.clamp(0.0, 1.0);
    if c <= 0.003_130_8 {
        12.92 * c
    } else {
        1.055 * c.powf(1.0 / 2.4) - 0.055
    }
}

fn unit_to_u8(v: f32) -> u8 {
    (v.clamp(0.0, 1.0) * 255.0).round() as u8
}

/// 将显示域 sRGB `[r, g, b, a]` 换算为纯黑背景上硬件 `SRC_ALPHA, ONE_MINUS_SRC_ALPHA` 混合后的 RGBA8。
fn expected_rgba8_over_black(eval_rgba: [f32; 4]) -> [u8; 4] {
    let alpha = eval_rgba[3].clamp(0.0, 1.0);
    if alpha >= 1.0 - 1.0e-5 {
        return [
            unit_to_u8(eval_rgba[0]),
            unit_to_u8(eval_rgba[1]),
            unit_to_u8(eval_rgba[2]),
            255,
        ];
    }
    let blend_ch = |srgb_v: f32| -> u8 {
        let lin = srgb_to_linear_scalar(srgb_v) * alpha;
        unit_to_u8(linear_to_srgb_scalar(lin))
    };
    [
        blend_ch(eval_rgba[0]),
        blend_ch(eval_rgba[1]),
        blend_ch(eval_rgba[2]),
        255,
    ]
}

fn assert_pixel_near(actual: [u8; 4], expected: [u8; 4], tol: u8, ctx: &str) {
    for ch in 0..4 {
        let diff = actual[ch].abs_diff(expected[ch]);
        assert!(
            diff <= tol,
            "{ctx}: channel {ch} mismatch (actual={actual:?}, expected={expected:?}, diff={diff}, tol={tol})"
        );
    }
}

/// 上传 8x8 竖条纹测试纹理（每列 16px 宽投影到 128px 视口，中心像素无插值模糊）。
fn upload_sdr_columns(renderer: &mut Renderer, cols: &[[u8; 4]; 8]) -> (u32, Vec<[f32; 4]>) {
    let mut raw = Vec::with_capacity(64);
    for _y in 0..8 {
        raw.extend_from_slice(cols);
    }
    let (bytes, norm) = pack_rgba8_texels(&raw);
    let desc = ManagedExternalTextureDesc::new_with_format(8, 8, ExternalTextureFormat::Rgba8Unorm)
        .with_filter(ExternalTextureFilter::Nearest)
        .with_address_mode(TextureAddressMode::ClampToEdge);
    let slot = renderer
        .upload_external_texture(desc, &bytes)
        .expect("upload 8x8 Rgba8Unorm failed");
    (slot, norm)
}

/// 上传 8x8 竖条纹 HDR `Rgba16Float` 测试纹理。
fn upload_hdr_columns(renderer: &mut Renderer, cols: &[[f32; 4]; 8]) -> (u32, Vec<[f32; 4]>) {
    let mut raw = Vec::with_capacity(64);
    for _y in 0..8 {
        raw.extend_from_slice(cols);
    }
    let (bytes, quantized) = pack_rgba16f_texels(&raw);
    let desc =
        ManagedExternalTextureDesc::new_with_format(8, 8, ExternalTextureFormat::Rgba16Float)
            .with_filter(ExternalTextureFilter::Nearest)
            .with_address_mode(TextureAddressMode::ClampToEdge);
    let slot = renderer
        .upload_external_texture(desc, &bytes)
        .expect("upload 8x8 Rgba16Float failed");
    (slot, quantized)
}

/// 必测项 1：5 种差值算子 × 4 种视觉映射（共 20 组合）+ 方向翻转 + 色盲友好配色 + EV 增益，
/// 在双 8-bit SDR（sRGB 码值）口径下逐像素与 `evaluate_compare_texels` 对齐（`<= 2 LSB`）。
#[test]
fn compare_diff_five_ops_four_colormaps_sdr_match_cpu_reference() {
    let _guard = gpu_test_guard();
    let Some(mut renderer) = create_test_renderer() else {
        return;
    };

    // 8 列覆盖零差值、1 LSB 极微差值、正向中差、负向中差、饱和大差、单通道差与半透明差。
    let cols_a: [[u8; 4]; 8] = [
        [100, 100, 100, 255],
        [128, 128, 128, 255],
        [200, 160, 120, 255],
        [60, 80, 100, 255],
        [250, 220, 40, 255],
        [180, 40, 200, 255],
        [90, 150, 210, 200],
        [20, 30, 40, 255],
    ];
    let cols_b: [[u8; 4]; 8] = [
        [100, 100, 100, 255],
        [127, 128, 128, 255],
        [120, 110, 90, 255],
        [180, 160, 140, 255],
        [30, 60, 220, 255],
        [180, 140, 200, 255],
        [90, 150, 210, 100],
        [25, 35, 45, 255],
    ];
    let (slot_a, norm_a) = upload_sdr_columns(&mut renderer, &cols_a);
    let (slot_b, norm_b) = upload_sdr_columns(&mut renderer, &cols_b);
    let payload = compare_payload(
        ExternalTextureFilter::Nearest,
        TextureAddressMode::ClampToEdge,
        0,
        None,
    );

    let all_ops = [
        CompareDiffOp::Signed,
        CompareDiffOp::Abs,
        CompareDiffOp::Squared,
        CompareDiffOp::RelAbs,
        CompareDiffOp::Tolerance,
    ];
    let all_maps = [
        CompareColorMap::Grayscale,
        CompareColorMap::PosNeg,
        CompareColorMap::Turbo,
        CompareColorMap::FalseColorLog,
    ];

    let mut generation = 1u64;
    for diff_op in all_ops {
        for color_map in all_maps {
            let params = CompareDiffParams {
                mode: CompareMode::Diff,
                diff_op,
                color_map,
                channel_mode: HdrChannelMode::Rgb,
                gain_ev: if diff_op == CompareDiffOp::Squared {
                    3.0
                } else {
                    1.0
                },
                threshold: 0.08,
                ..CompareDiffParams::default()
            };
            let pixels = render_compare_quad(
                &mut renderer,
                slot_a,
                slot_b,
                (0.0, 0.0),
                (VIEWPORT_W as f32, VIEWPORT_H as f32),
                payload,
                &params,
                None,
                generation,
            );
            generation += 1;

            for col in 0..8usize {
                let sx = (col as u32) * 16 + 8;
                let sy = 64u32;
                let local_uv = [
                    (sx as f32 + 0.5) / VIEWPORT_W as f32,
                    (sy as f32 + 0.5) / VIEWPORT_H as f32,
                ];
                let actual = sample_rgba(&pixels, sx, sy);
                let expected = expected_rgba8_over_black(evaluate_compare_texels(
                    norm_a[col],
                    Some(norm_b[col]),
                    local_uv,
                    [sx as f32 + 0.5, sy as f32 + 0.5],
                    &params,
                ));
                assert_pixel_near(
                    actual,
                    expected,
                    PIXEL_TOLERANCE,
                    &format!("op={diff_op:?} map={color_map:?} col={col}"),
                );
            }
        }
    }

    // 验证 1 LSB 极微差值在 +6 EV 增益下可被清晰放大，且与参考求值器一致。
    let lsb_params = CompareDiffParams {
        mode: CompareMode::Diff,
        diff_op: CompareDiffOp::Abs,
        color_map: CompareColorMap::Grayscale,
        channel_mode: HdrChannelMode::Rgb,
        gain_ev: 6.0,
        ..CompareDiffParams::default()
    };
    let px_lsb = render_compare_quad(
        &mut renderer,
        slot_a,
        slot_b,
        (0.0, 0.0),
        (VIEWPORT_W as f32, VIEWPORT_H as f32),
        payload,
        &lsb_params,
        None,
        generation,
    );
    generation += 1;
    let act_lsb = sample_rgba(&px_lsb, 24, 64);
    let exp_lsb = expected_rgba8_over_black(evaluate_compare_texels(
        norm_a[1],
        Some(norm_b[1]),
        [24.5 / 128.0, 64.5 / 128.0],
        [24.5, 64.5],
        &lsb_params,
    ));
    assert_pixel_near(act_lsb, exp_lsb, PIXEL_TOLERANCE, "1_lsb_gain_6ev");
    assert!(
        act_lsb[0] >= 60,
        "1 LSB diff at +6 EV should amplify to ~64, got {act_lsb:?}"
    );

    // 验证 Signed + PosNeg 方向翻转（A-B vs B-A）与色盲友好蓝/橙配色。
    let posneg_ab = CompareDiffParams {
        mode: CompareMode::Diff,
        diff_op: CompareDiffOp::Signed,
        color_map: CompareColorMap::PosNeg,
        channel_mode: HdrChannelMode::Rgb,
        gain_ev: 1.0,
        swap_direction: false,
        colorblind_safe: false,
        ..CompareDiffParams::default()
    };
    let posneg_ba_cb = CompareDiffParams {
        swap_direction: true,
        colorblind_safe: true,
        ..posneg_ab
    };
    let px_ab = render_compare_quad(
        &mut renderer,
        slot_a,
        slot_b,
        (0.0, 0.0),
        (VIEWPORT_W as f32, VIEWPORT_H as f32),
        payload,
        &posneg_ab,
        None,
        generation,
    );
    generation += 1;
    let px_ba_cb = render_compare_quad(
        &mut renderer,
        slot_a,
        slot_b,
        (0.0, 0.0),
        (VIEWPORT_W as f32, VIEWPORT_H as f32),
        payload,
        &posneg_ba_cb,
        None,
        generation,
    );

    // col 2 为 A > B：默认 PosNeg 呈纯绿，翻转+色盲友好后为负差橙色（R>G>B）。
    let col2_ab = sample_rgba(&px_ab, 40, 64);
    let col2_ba_cb = sample_rgba(&px_ba_cb, 40, 64);
    let exp_col2_ba_cb = expected_rgba8_over_black(evaluate_compare_texels(
        norm_a[2],
        Some(norm_b[2]),
        [40.5 / 128.0, 64.5 / 128.0],
        [40.5, 64.5],
        &posneg_ba_cb,
    ));
    assert_pixel_near(
        col2_ba_cb,
        exp_col2_ba_cb,
        PIXEL_TOLERANCE,
        "posneg_swap_colorblind col2",
    );
    assert!(
        col2_ab[1] > 100 && col2_ab[0] <= 2,
        "A>B default PosNeg should be green: {col2_ab:?}"
    );
    assert!(
        col2_ba_cb[0] > col2_ba_cb[1] && col2_ba_cb[2] <= 2,
        "swapped colorblind-safe PosNeg should be orange: {col2_ba_cb:?}"
    );

    renderer.destroy_external_texture(slot_a).unwrap();
    renderer.destroy_external_texture(slot_b).unwrap();
    renderer.destroy();
}

/// 必测项 2：全部 7 态 `HdrChannelMode`（先通道掩码再求差）及独立 Alpha 差异棋盘格底。
#[test]
fn compare_diff_all_seven_channel_modes_and_alpha_checkerboard_match_cpu_reference() {
    let _guard = gpu_test_guard();
    let Some(mut renderer) = create_test_renderer() else {
        return;
    };

    // 4 组特征列（重复填满 8 列）：
    // col 0: 仅 R 不同
    // col 1: 仅 G 不同
    // col 2: 仅 B 不同
    // col 3: 仅 A 不同（A=240 vs B=80）
    // col 4: 全通道相同（用于验证 Alpha 零差值下的棋盘格底对比）
    // col 5..7: 混合 RGB+A 差值
    let cols_a: [[u8; 4]; 8] = [
        [220, 100, 100, 255],
        [100, 220, 100, 255],
        [100, 100, 220, 255],
        [120, 120, 120, 240],
        [150, 150, 150, 180],
        [210, 180, 90, 255],
        [70, 200, 140, 190],
        [255, 60, 30, 128],
    ];
    let cols_b: [[u8; 4]; 8] = [
        [60, 100, 100, 255],
        [100, 60, 100, 255],
        [100, 100, 60, 255],
        [120, 120, 120, 80],
        [150, 150, 150, 180],
        [90, 100, 210, 200],
        [170, 80, 140, 255],
        [30, 180, 200, 220],
    ];
    let (slot_a, norm_a) = upload_sdr_columns(&mut renderer, &cols_a);
    let (slot_b, norm_b) = upload_sdr_columns(&mut renderer, &cols_b);
    let payload = compare_payload(
        ExternalTextureFilter::Nearest,
        TextureAddressMode::ClampToEdge,
        0,
        None,
    );

    let all_channels = [
        HdrChannelMode::Rgba,
        HdrChannelMode::Rgb,
        HdrChannelMode::Red,
        HdrChannelMode::Green,
        HdrChannelMode::Blue,
        HdrChannelMode::Alpha,
        HdrChannelMode::Luma,
    ];

    let mut generation = 1u64;
    for channel_mode in all_channels {
        let params = CompareDiffParams {
            mode: CompareMode::Diff,
            diff_op: CompareDiffOp::Abs,
            color_map: CompareColorMap::Grayscale,
            channel_mode,
            alpha_checkerboard: true,
            ..CompareDiffParams::default()
        };
        let pixels = render_compare_quad(
            &mut renderer,
            slot_a,
            slot_b,
            (0.0, 0.0),
            (VIEWPORT_W as f32, VIEWPORT_H as f32),
            payload,
            &params,
            None,
            generation,
        );
        generation += 1;

        for col in 0..8usize {
            // 每列宽 16px，采样左右两个相邻 8px 棋盘格单元中心以同时验证奇偶格。
            for dx in [4u32, 12u32] {
                let sx = (col as u32) * 16 + dx;
                let sy = 4u32;
                let actual = sample_rgba(&pixels, sx, sy);
                let expected = expected_rgba8_over_black(evaluate_compare_texels(
                    norm_a[col],
                    Some(norm_b[col]),
                    [
                        (sx as f32 + 0.5) / VIEWPORT_W as f32,
                        (sy as f32 + 0.5) / VIEWPORT_H as f32,
                    ],
                    [sx as f32 + 0.5, sy as f32 + 0.5],
                    &params,
                ));
                assert_pixel_near(
                    actual,
                    expected,
                    PIXEL_TOLERANCE,
                    &format!("channel={channel_mode:?} col={col} sx={sx}"),
                );
            }
        }

        // 排除假阳性：Alpha 零差值列（col 4）启用棋盘格底时，奇偶 8px 格必须呈现明暗对比。
        if channel_mode == HdrChannelMode::Alpha {
            let light_cell = sample_rgba(&pixels, 4 * 16 + 4, 4);
            let dark_cell = sample_rgba(&pixels, 4 * 16 + 12, 4);
            assert!(
                light_cell[0].abs_diff(dark_cell[0]) >= 50,
                "alpha checkerboard should show clear light/dark contrast: light={light_cell:?}, dark={dark_cell:?}"
            );
        }
    }

    // 关闭 alpha_checkerboard 后，col 4 零 Alpha 差值必须归零为纯黑。
    let alpha_no_bg = CompareDiffParams {
        mode: CompareMode::Diff,
        diff_op: CompareDiffOp::Abs,
        color_map: CompareColorMap::Grayscale,
        channel_mode: HdrChannelMode::Alpha,
        alpha_checkerboard: false,
        ..CompareDiffParams::default()
    };
    let px_no_bg = render_compare_quad(
        &mut renderer,
        slot_a,
        slot_b,
        (0.0, 0.0),
        (VIEWPORT_W as f32, VIEWPORT_H as f32),
        payload,
        &alpha_no_bg,
        None,
        generation,
    );
    assert_pixel_near(
        sample_rgba(&px_no_bg, 4 * 16 + 4, 4),
        [0, 0, 0, 255],
        PIXEL_TOLERANCE,
        "alpha_checkerboard=false col4 zero diff",
    );

    renderer.destroy_external_texture(slot_a).unwrap();
    renderer.destroy_external_texture(slot_b).unwrap();
    renderer.destroy();
}

/// 必测项 3：全部 5 种混合模式（Wipe 水平/垂直、Blend、Blink、Checkerboard、Diff）逐像素对齐。
#[test]
fn compare_diff_five_blend_modes_wipe_blend_blink_checkerboard_diff_match_cpu_reference() {
    let _guard = gpu_test_guard();
    let Some(mut renderer) = create_test_renderer() else {
        return;
    };

    let cols_a = [[220u8, 60, 40, 255]; 8];
    let cols_b = [[40u8, 90, 230, 255]; 8];
    let (slot_a, norm_a) = upload_sdr_columns(&mut renderer, &cols_a);
    let (slot_b, norm_b) = upload_sdr_columns(&mut renderer, &cols_b);
    let payload = compare_payload(
        ExternalTextureFilter::Nearest,
        TextureAddressMode::ClampToEdge,
        0,
        None,
    );

    type ModeCase = (&'static str, CompareDiffParams, &'static [(u32, u32)]);
    let mode_cases: [ModeCase; 7] = [
        (
            "Wipe_Horizontal",
            CompareDiffParams {
                mode: CompareMode::Wipe,
                split_or_alpha: 0.5,
                vertical_wipe: false,
                ..CompareDiffParams::default()
            },
            &[(20, 64), (108, 64)],
        ),
        (
            "Wipe_Vertical",
            CompareDiffParams {
                mode: CompareMode::Wipe,
                split_or_alpha: 0.375,
                vertical_wipe: true,
                ..CompareDiffParams::default()
            },
            &[(64, 20), (64, 100)],
        ),
        (
            "Blend_025",
            CompareDiffParams {
                mode: CompareMode::Blend,
                split_or_alpha: 0.25,
                ..CompareDiffParams::default()
            },
            &[(64, 64)],
        ),
        (
            "Blink_ShowA",
            CompareDiffParams {
                mode: CompareMode::Blink,
                split_or_alpha: 0.2,
                ..CompareDiffParams::default()
            },
            &[(64, 64)],
        ),
        (
            "Blink_ShowB",
            CompareDiffParams {
                mode: CompareMode::Blink,
                split_or_alpha: 0.8,
                ..CompareDiffParams::default()
            },
            &[(64, 64)],
        ),
        (
            "Checkerboard_16px",
            CompareDiffParams {
                mode: CompareMode::Checkerboard,
                checker_size: 16.0,
                ..CompareDiffParams::default()
            },
            &[(8, 8), (24, 8), (8, 24), (24, 24)],
        ),
        (
            "Diff_Abs_Gray",
            CompareDiffParams {
                mode: CompareMode::Diff,
                diff_op: CompareDiffOp::Abs,
                color_map: CompareColorMap::Grayscale,
                ..CompareDiffParams::default()
            },
            &[(64, 64)],
        ),
    ];

    for (generation, (label, params, sample_pts)) in (1u64..).zip(mode_cases) {
        let pixels = render_compare_quad(
            &mut renderer,
            slot_a,
            slot_b,
            (0.0, 0.0),
            (VIEWPORT_W as f32, VIEWPORT_H as f32),
            payload,
            &params,
            None,
            generation,
        );

        for &(sx, sy) in sample_pts {
            let actual = sample_rgba(&pixels, sx, sy);
            let expected = expected_rgba8_over_black(evaluate_compare_texels(
                norm_a[0],
                Some(norm_b[0]),
                [
                    (sx as f32 + 0.5) / VIEWPORT_W as f32,
                    (sy as f32 + 0.5) / VIEWPORT_H as f32,
                ],
                [sx as f32 + 0.5, sy as f32 + 0.5],
                &params,
            ));
            assert_pixel_near(
                actual,
                expected,
                PIXEL_TOLERANCE,
                &format!("{label} ({sx},{sy})"),
            );
        }

        if label == "Wipe_Horizontal" {
            let left = sample_rgba(&pixels, 20, 64);
            let right = sample_rgba(&pixels, 108, 64);
            assert!(
                left[0] > 200 && right[2] > 200,
                "horizontal wipe should split A(red) and B(blue): left={left:?}, right={right:?}"
            );
        }
        if label == "Checkerboard_16px" {
            let even = sample_rgba(&pixels, 8, 8);
            let odd = sample_rgba(&pixels, 24, 8);
            assert!(
                even[0] > 200 && odd[2] > 200,
                "checkerboard should alternate A and B: even={even:?}, odd={odd:?}"
            );
        }
    }

    renderer.destroy_external_texture(slot_a).unwrap();
    renderer.destroy_external_texture(slot_b).unwrap();
    renderer.destroy();
}

/// 必测项 4：副源越界 UV（`align_offset_uv` / 扩域 `second_uv0..1`）严格返回透明零值，
/// 杜绝边缘钳制伪差异。
#[test]
fn compare_diff_oob_second_uv_returns_transparent_zero_without_edge_clamp() {
    let _guard = gpu_test_guard();
    let Some(mut renderer) = create_test_renderer() else {
        return;
    };

    // 主纹理为中灰，副纹理为全亮品红；若发生错误边界钳制，越界区会暴露品红而非透明零值。
    let cols_a = [[128u8, 128, 128, 255]; 8];
    let cols_b = [[255u8, 0, 255, 255]; 8];
    let (slot_a, norm_a) = upload_sdr_columns(&mut renderer, &cols_a);
    let (slot_b, norm_b) = upload_sdr_columns(&mut renderer, &cols_b);
    let payload = compare_payload(
        ExternalTextureFilter::Nearest,
        TextureAddressMode::ClampToEdge,
        0,
        None,
    );

    // 偏移 align_offset_uv = [+0.5, +0.25]：
    // local_uv = (0.25, 0.25) -> second_uv = (0.75, 0.50) 界内
    // local_uv = (0.75, 0.25) -> second_uv = (1.25, 0.50) 越界（返回 [0, 0, 0, 0]）
    // local_uv = (0.25, 0.85) -> second_uv = (0.75, 1.10) 越界（返回 [0, 0, 0, 0]）
    let blink_b_params = CompareDiffParams {
        mode: CompareMode::Blink,
        split_or_alpha: 1.0,
        align_offset_uv: [0.5, 0.25],
        ..CompareDiffParams::default()
    };
    let diff_oob_params = CompareDiffParams {
        mode: CompareMode::Diff,
        diff_op: CompareDiffOp::Abs,
        color_map: CompareColorMap::Grayscale,
        channel_mode: HdrChannelMode::Rgba,
        align_offset_uv: [0.5, 0.25],
        ..CompareDiffParams::default()
    };

    let px_blink = render_compare_quad(
        &mut renderer,
        slot_a,
        slot_b,
        (0.0, 0.0),
        (VIEWPORT_W as f32, VIEWPORT_H as f32),
        payload,
        &blink_b_params,
        None,
        1,
    );
    let px_diff = render_compare_quad(
        &mut renderer,
        slot_a,
        slot_b,
        (0.0, 0.0),
        (VIEWPORT_W as f32, VIEWPORT_H as f32),
        payload,
        &diff_oob_params,
        None,
        2,
    );

    for (label, sx, sy, expect_in_bounds) in [
        ("in_bounds", 32u32, 32u32, true),
        ("oob_right", 96u32, 32u32, false),
        ("oob_bottom", 32u32, 108u32, false),
    ] {
        let local_uv = [
            (sx as f32 + 0.5) / VIEWPORT_W as f32,
            (sy as f32 + 0.5) / VIEWPORT_H as f32,
        ];
        assert_eq!(
            blink_b_params.map_second_uv(local_uv).is_some(),
            expect_in_bounds
        );

        let act_blink = sample_rgba(&px_blink, sx, sy);
        let exp_blink = expected_rgba8_over_black(evaluate_compare_texels(
            norm_a[0],
            Some(norm_b[0]),
            local_uv,
            [sx as f32 + 0.5, sy as f32 + 0.5],
            &blink_b_params,
        ));
        assert_pixel_near(
            act_blink,
            exp_blink,
            PIXEL_TOLERANCE,
            &format!("blink_b {label}"),
        );
        if !expect_in_bounds {
            assert_eq!(
                act_blink,
                [0, 0, 0, 255],
                "{label}: OOB second UV must resolve to transparent zero over black, not clamped magenta"
            );
        }

        let act_diff = sample_rgba(&px_diff, sx, sy);
        let exp_diff = expected_rgba8_over_black(evaluate_compare_texels(
            norm_a[0],
            Some(norm_b[0]),
            local_uv,
            [sx as f32 + 0.5, sy as f32 + 0.5],
            &diff_oob_params,
        ));
        assert_pixel_near(
            act_diff,
            exp_diff,
            PIXEL_TOLERANCE,
            &format!("diff_oob {label}"),
        );
    }

    renderer.destroy_external_texture(slot_a).unwrap();
    renderer.destroy_external_texture(slot_b).unwrap();
    renderer.destroy();
}

/// 必测项 5：双 HDR `Rgba16Float`（线性浮点口径）、混合 SDR+HDR 与双 SDR sRGB/Linear 切换对齐。
#[test]
fn compare_diff_hdr_linear_float_and_mixed_sdr_hdr_spaces_match_cpu_reference() {
    let _guard = gpu_test_guard();
    let Some(mut renderer) = create_test_renderer() else {
        return;
    };

    let hdr_a: [[f32; 4]; 8] = [
        [0.02, 0.02, 0.02, 1.0],
        [0.18, 0.18, 0.18, 1.0],
        [1.0, 0.5, 0.25, 1.0],
        [4.0, 2.0, 1.0, 1.0],
        [16.0, 8.0, 4.0, 1.0],
        [0.5, 1.5, 3.0, 1.0],
        [2.0, 2.0, 2.0, 0.5],
        [8.0, 0.25, 0.5, 1.0],
    ];
    let hdr_b: [[f32; 4]; 8] = [
        [0.02, 0.02, 0.02, 1.0],
        [0.10, 0.18, 0.28, 1.0],
        [0.5, 0.75, 0.25, 1.0],
        [2.0, 3.5, 0.5, 1.0],
        [8.0, 8.0, 12.0, 1.0],
        [1.0, 1.0, 1.0, 1.0],
        [2.0, 2.0, 2.0, 1.0],
        [4.0, 1.0, 0.25, 1.0],
    ];
    let sdr_a: [[u8; 4]; 8] = [
        [64, 64, 64, 255],
        [128, 128, 128, 255],
        [180, 120, 60, 255],
        [220, 180, 140, 255],
        [96, 160, 224, 255],
        [40, 80, 120, 255],
        [200, 200, 200, 255],
        [32, 64, 96, 255],
    ];
    let sdr_b: [[u8; 4]; 8] = [
        [96, 96, 96, 255],
        [96, 96, 96, 255],
        [120, 120, 120, 255],
        [180, 140, 100, 255],
        [64, 128, 192, 255],
        [80, 40, 160, 255],
        [160, 160, 160, 255],
        [64, 32, 128, 255],
    ];

    let (slot_hdr_a, quant_hdr_a) = upload_hdr_columns(&mut renderer, &hdr_a);
    let (slot_hdr_b, quant_hdr_b) = upload_hdr_columns(&mut renderer, &hdr_b);
    let (slot_sdr_a, norm_sdr_a) = upload_sdr_columns(&mut renderer, &sdr_a);
    let (slot_sdr_b, norm_sdr_b) = upload_sdr_columns(&mut renderer, &sdr_b);
    let payload = compare_payload(
        ExternalTextureFilter::Nearest,
        TextureAddressMode::ClampToEdge,
        0,
        None,
    );

    let mut generation = 1u64;

    // 5.1 双 HDR 线性浮点差值（FalseColorLog 与 RelAbs + Turbo）
    for (label, diff_op, color_map) in [
        (
            "hdr_false_color_log",
            CompareDiffOp::Abs,
            CompareColorMap::FalseColorLog,
        ),
        (
            "hdr_rel_abs_turbo",
            CompareDiffOp::RelAbs,
            CompareColorMap::Turbo,
        ),
        (
            "hdr_signed_posneg",
            CompareDiffOp::Signed,
            CompareColorMap::PosNeg,
        ),
    ] {
        let params = CompareDiffParams {
            mode: CompareMode::Diff,
            diff_op,
            color_map,
            channel_mode: HdrChannelMode::Rgb,
            linear_diff_space: true,
            primary_linear_source: true,
            second_linear_source: true,
            ..CompareDiffParams::default()
        };
        let pixels = render_compare_quad(
            &mut renderer,
            slot_hdr_a,
            slot_hdr_b,
            (0.0, 0.0),
            (VIEWPORT_W as f32, VIEWPORT_H as f32),
            payload,
            &params,
            None,
            generation,
        );
        generation += 1;

        for col in 0..8usize {
            let sx = (col as u32) * 16 + 8;
            let sy = 64u32;
            let actual = sample_rgba(&pixels, sx, sy);
            let expected = expected_rgba8_over_black(evaluate_compare_texels(
                quant_hdr_a[col],
                Some(quant_hdr_b[col]),
                [
                    (sx as f32 + 0.5) / VIEWPORT_W as f32,
                    (sy as f32 + 0.5) / VIEWPORT_H as f32,
                ],
                [sx as f32 + 0.5, sy as f32 + 0.5],
                &params,
            ));
            assert_pixel_near(
                actual,
                expected,
                PIXEL_TOLERANCE,
                &format!("{label} col={col}"),
            );
        }
    }

    // 5.2 混合源：SDR 主纹理 + HDR 副纹理，在线性空间归一化求差
    let mixed_params = CompareDiffParams {
        mode: CompareMode::Diff,
        diff_op: CompareDiffOp::Abs,
        color_map: CompareColorMap::FalseColorLog,
        channel_mode: HdrChannelMode::Rgb,
        linear_diff_space: true,
        primary_linear_source: false,
        second_linear_source: true,
        ..CompareDiffParams::default()
    };
    let px_mixed = render_compare_quad(
        &mut renderer,
        slot_sdr_a,
        slot_hdr_b,
        (0.0, 0.0),
        (VIEWPORT_W as f32, VIEWPORT_H as f32),
        payload,
        &mixed_params,
        None,
        generation,
    );
    generation += 1;
    for col in 0..8usize {
        let sx = (col as u32) * 16 + 8;
        let sy = 64u32;
        let actual = sample_rgba(&px_mixed, sx, sy);
        let expected = expected_rgba8_over_black(evaluate_compare_texels(
            norm_sdr_a[col],
            Some(quant_hdr_b[col]),
            [
                (sx as f32 + 0.5) / VIEWPORT_W as f32,
                (sy as f32 + 0.5) / VIEWPORT_H as f32,
            ],
            [sx as f32 + 0.5, sy as f32 + 0.5],
            &mixed_params,
        ));
        assert_pixel_near(
            actual,
            expected,
            PIXEL_TOLERANCE,
            &format!("mixed_sdr_hdr col={col}"),
        );
    }

    // 5.3 双 SDR 对比 sRGB 码值口径 vs 显式线性口径：暗部差值应有可观测区分且各自对齐参考求值器
    let sdr_srgb_space = CompareDiffParams {
        mode: CompareMode::Diff,
        diff_op: CompareDiffOp::Abs,
        color_map: CompareColorMap::Grayscale,
        channel_mode: HdrChannelMode::Rgb,
        gain_ev: 2.0,
        linear_diff_space: false,
        primary_linear_source: false,
        second_linear_source: false,
        ..CompareDiffParams::default()
    };
    let sdr_linear_space = CompareDiffParams {
        linear_diff_space: true,
        ..sdr_srgb_space
    };
    let px_srgb = render_compare_quad(
        &mut renderer,
        slot_sdr_a,
        slot_sdr_b,
        (0.0, 0.0),
        (VIEWPORT_W as f32, VIEWPORT_H as f32),
        payload,
        &sdr_srgb_space,
        None,
        generation,
    );
    generation += 1;
    let px_lin = render_compare_quad(
        &mut renderer,
        slot_sdr_a,
        slot_sdr_b,
        (0.0, 0.0),
        (VIEWPORT_W as f32, VIEWPORT_H as f32),
        payload,
        &sdr_linear_space,
        None,
        generation,
    );
    let act_srgb_col0 = sample_rgba(&px_srgb, 8, 64);
    let act_lin_col0 = sample_rgba(&px_lin, 8, 64);
    assert_pixel_near(
        act_srgb_col0,
        expected_rgba8_over_black(evaluate_compare_texels(
            norm_sdr_a[0],
            Some(norm_sdr_b[0]),
            [8.5 / 128.0, 64.5 / 128.0],
            [8.5, 64.5],
            &sdr_srgb_space,
        )),
        PIXEL_TOLERANCE,
        "dual_sdr_srgb_space col0",
    );
    assert_pixel_near(
        act_lin_col0,
        expected_rgba8_over_black(evaluate_compare_texels(
            norm_sdr_a[0],
            Some(norm_sdr_b[0]),
            [8.5 / 128.0, 64.5 / 128.0],
            [8.5, 64.5],
            &sdr_linear_space,
        )),
        PIXEL_TOLERANCE,
        "dual_sdr_linear_space col0",
    );
    assert!(
        act_srgb_col0[0] > act_lin_col0[0].saturating_add(40),
        "dark SDR code-value diff should be significantly brighter than linear-space diff: srgb={act_srgb_col0:?}, lin={act_lin_col0:?}"
    );

    renderer.destroy_external_texture(slot_hdr_a).unwrap();
    renderer.destroy_external_texture(slot_hdr_b).unwrap();
    renderer.destroy_external_texture(slot_sdr_a).unwrap();
    renderer.destroy_external_texture(slot_sdr_b).unwrap();
    renderer.destroy();
}

/// 必测项 6：`IMAGE_FLAG_COMPARE_DIFF | IMAGE_FLAG_EXTENDED_INSPECTOR | IMAGE_FLAG_SUBRECT_TILE`
/// 三标志位正交共存，主纹理 2x2 子区平铺 + 双纹理对比 + 64B 扩展 HDR 检视管线逐像素对齐。
#[test]
fn compare_diff_orthogonal_coexistence_with_extended_inspector_and_subrect_tile() {
    let _guard = gpu_test_guard();
    let Some(mut renderer) = create_test_renderer() else {
        return;
    };

    // 主纹理为 2x2 象限异色 SDR 纹理，经 2x2 Repeat 平铺后在 128x128 画布上周期重复。
    let primary_2x2: [[u8; 4]; 4] = [
        [220, 40, 40, 255],
        [40, 220, 40, 255],
        [40, 40, 220, 255],
        [220, 200, 40, 255],
    ];
    let (primary_bytes, primary_norm) = pack_rgba8_texels(&primary_2x2);
    let primary_desc =
        ManagedExternalTextureDesc::new_with_format(2, 2, ExternalTextureFormat::Rgba8Unorm)
            .with_filter(ExternalTextureFilter::Nearest)
            .with_address_mode(TextureAddressMode::ClampToEdge);
    let slot_a = renderer
        .upload_external_texture(primary_desc, &primary_bytes)
        .expect("upload 2x2 primary failed");

    // 副纹理为均匀中灰，确保平铺重复产生的不同主纹素与副纹理的差值在各象限可区分。
    let second_2x2 = [[100u8, 100, 100, 255]; 4];
    let (second_bytes, second_norm) = pack_rgba8_texels(&second_2x2);
    let slot_b = renderer
        .upload_external_texture(primary_desc, &second_bytes)
        .expect("upload 2x2 secondary failed");

    let payload = compare_payload(
        ExternalTextureFilter::Nearest,
        TextureAddressMode::Repeat,
        0,
        Some(0),
    )
    .with_image_subrect_tiling([0.0, 0.0], [2.0, 2.0]);

    // 锁定三标志位按位正交共存。
    let triple_mask =
        IMAGE_FLAG_COMPARE_DIFF | IMAGE_FLAG_EXTENDED_INSPECTOR | IMAGE_FLAG_SUBRECT_TILE;
    assert_eq!(payload.flags & triple_mask, triple_mask);
    assert_eq!(payload.image_compare_diff_idx(), Some(0));
    assert_eq!(payload.image_extended_inspector_idx(), Some(0));
    assert!(payload.image_subrect_tiling().is_some());

    let cmp_params = CompareDiffParams {
        mode: CompareMode::Diff,
        diff_op: CompareDiffOp::Abs,
        color_map: CompareColorMap::Turbo,
        channel_mode: HdrChannelMode::Rgb,
        ..CompareDiffParams::default()
    };
    let ext_params = HdrInspectorParams {
        tone_map: HdrToneMapOp::AcesFilmic,
        exposure_ev: 1.0,
        source_srgb: false,
        ..HdrInspectorParams::default()
    };

    let pixels = render_compare_quad(
        &mut renderer,
        slot_a,
        slot_b,
        (0.0, 0.0),
        (VIEWPORT_W as f32, VIEWPORT_H as f32),
        payload,
        &cmp_params,
        Some(&ext_params),
        1,
    );

    // 验证主纹理 2x2 Repeat 平铺：
    // tile_grid = tile * 2.0 -> resolved_tile = fract(tile * 2.0)
    // (16, 16) 与 (80, 80) 均命中 primary_2x2[0]；(48, 16) 命中 primary_2x2[1]。
    for &(sx, sy, primary_idx) in &[
        (16u32, 16u32, 0usize),
        (48u32, 16u32, 1usize),
        (16u32, 48u32, 2usize),
        (48u32, 48u32, 3usize),
        (80u32, 80u32, 0usize),
        (112u32, 112u32, 3usize),
    ] {
        let local_uv = [
            (sx as f32 + 0.5) / VIEWPORT_W as f32,
            (sy as f32 + 0.5) / VIEWPORT_H as f32,
        ];
        let frag_xy = [sx as f32 + 0.5, sy as f32 + 0.5];
        let cmp_srgb = evaluate_compare_texels(
            primary_norm[primary_idx],
            Some(second_norm[0]),
            local_uv,
            frag_xy,
            &cmp_params,
        );
        let cmp_lin = [
            srgb_to_linear_scalar(cmp_srgb[0]),
            srgb_to_linear_scalar(cmp_srgb[1]),
            srgb_to_linear_scalar(cmp_srgb[2]),
            cmp_srgb[3],
        ];
        let expected = expected_rgba8_over_black(ext_params.evaluate_texel(cmp_lin, frag_xy));
        let actual = sample_rgba(&pixels, sx, sy);
        assert_pixel_near(
            actual,
            expected,
            PIXEL_TOLERANCE,
            &format!("triple_flags_coexist ({sx},{sy}) primary_idx={primary_idx}"),
        );
    }

    // 同一平铺周期内对应象限像素必须完全一致（误差 <= 2 LSB）。
    assert_pixel_near(
        sample_rgba(&pixels, 16, 16),
        sample_rgba(&pixels, 80, 80),
        PIXEL_TOLERANCE,
        "tiled_repeat_period_match",
    );

    renderer.destroy_external_texture(slot_a).unwrap();
    renderer.destroy_external_texture(slot_b).unwrap();
    renderer.destroy();
}

/// 必测项 7：`uber` 与 `exploded_uber` 双片元管线在相同双纹理对比参数下输出一致（`<= 2 LSB`）。
#[test]
fn compare_diff_uber_and_exploded_uber_pixel_parity() {
    let _guard = gpu_test_guard();
    let Some(mut renderer) = create_test_renderer() else {
        return;
    };

    // 使用均匀纯色主/副纹理，消除 3D 透视投影缩放引入的 UV 坐标偏移，专注验证片元着色器数学一致性。
    let cols_a = [[210u8, 120, 60, 255]; 8];
    let cols_b = [[70u8, 160, 200, 255]; 8];
    let (slot_a, norm_a) = upload_sdr_columns(&mut renderer, &cols_a);
    let (slot_b, norm_b) = upload_sdr_columns(&mut renderer, &cols_b);

    let cmp_cases: [(&str, CompareDiffParams, Option<HdrInspectorParams>); 3] = [
        (
            "diff_turbo",
            CompareDiffParams {
                mode: CompareMode::Diff,
                diff_op: CompareDiffOp::Abs,
                color_map: CompareColorMap::Turbo,
                channel_mode: HdrChannelMode::Rgb,
                gain_ev: 1.0,
                ..CompareDiffParams::default()
            },
            None,
        ),
        (
            "diff_signed_posneg",
            CompareDiffParams {
                mode: CompareMode::Diff,
                diff_op: CompareDiffOp::Signed,
                color_map: CompareColorMap::PosNeg,
                channel_mode: HdrChannelMode::Rgb,
                colorblind_safe: true,
                ..CompareDiffParams::default()
            },
            None,
        ),
        (
            "diff_with_extended_inspector",
            CompareDiffParams {
                mode: CompareMode::Diff,
                diff_op: CompareDiffOp::RelAbs,
                color_map: CompareColorMap::FalseColorLog,
                channel_mode: HdrChannelMode::Rgb,
                ..CompareDiffParams::default()
            },
            Some(HdrInspectorParams {
                tone_map: HdrToneMapOp::AcesFilmic,
                exposure_ev: 0.5,
                source_srgb: false,
                ..HdrInspectorParams::default()
            }),
        ),
    ];

    // 构造正对画布中心的爆炸视图相机（yaw = 0, pitch = 0, z_spacing = 0），
    // 确保画布中心像素 (64, 64) 稳定命中该图像图元内部。
    let fov_y = 35.0_f32.to_radians();
    let target = [VIEWPORT_W as f32 * 0.5, VIEWPORT_H as f32 * 0.5, 0.0];
    let eye = exploded_orbit_eye(target, 0.0, 0.0, 260.0);
    let view_proj = exploded_perspective_view_proj(
        eye,
        target,
        fov_y,
        VIEWPORT_W as f32 / VIEWPORT_H as f32,
        1.0,
        2000.0,
    );
    let exploded_cfg = ExplodedViewConfig {
        view_proj,
        cam_pos: eye,
        z_spacing: 0.0,
        flags: 0,
        layer_table: vec![pack_exploded_layer_entry(0, 0)],
        ..Default::default()
    };

    let mut generation = 1u64;
    for (label, cmp_params, ext_params) in cmp_cases {
        let payload = compare_payload(
            ExternalTextureFilter::Nearest,
            TextureAddressMode::ClampToEdge,
            0,
            ext_params.as_ref().map(|_| 0),
        );

        // 1. 主 2D `uber` 路径渲染
        renderer.set_exploded_view(None);
        let px_uber = render_compare_quad(
            &mut renderer,
            slot_a,
            slot_b,
            (16.0, 16.0),
            (96.0, 96.0),
            payload,
            &cmp_params,
            ext_params.as_ref(),
            generation,
        );
        generation += 1;

        // 2. 爆炸视图 3D `exploded_uber` 路径渲染
        renderer.set_exploded_view(Some(exploded_cfg.clone()));
        let px_exploded = render_compare_quad(
            &mut renderer,
            slot_a,
            slot_b,
            (16.0, 16.0),
            (96.0, 96.0),
            payload,
            &cmp_params,
            ext_params.as_ref(),
            generation,
        );
        generation += 1;

        let center_uber = sample_rgba(&px_uber, 64, 64);
        let center_exploded = sample_rgba(&px_exploded, 64, 64);

        // 与 CPU 参考求值器及 uber 自身双重比对（<= 2 LSB）
        let cmp_srgb = evaluate_compare_texels(
            norm_a[0],
            Some(norm_b[0]),
            [0.5, 0.5],
            [64.5, 64.5],
            &cmp_params,
        );
        let expected = if let Some(ext) = ext_params {
            let cmp_lin = [
                srgb_to_linear_scalar(cmp_srgb[0]),
                srgb_to_linear_scalar(cmp_srgb[1]),
                srgb_to_linear_scalar(cmp_srgb[2]),
                cmp_srgb[3],
            ];
            expected_rgba8_over_black(ext.evaluate_texel(cmp_lin, [64.5, 64.5]))
        } else {
            expected_rgba8_over_black(cmp_srgb)
        };

        assert_pixel_near(
            center_uber,
            expected,
            PIXEL_TOLERANCE,
            &format!("uber vs cpu {label}"),
        );
        assert_pixel_near(
            center_exploded,
            expected,
            PIXEL_TOLERANCE,
            &format!("exploded_uber vs cpu {label}"),
        );
        assert_pixel_near(
            center_exploded,
            center_uber,
            PIXEL_TOLERANCE,
            &format!("exploded_uber vs uber {label}"),
        );
    }

    renderer.set_exploded_view(None);
    renderer.destroy_external_texture(slot_a).unwrap();
    renderer.destroy_external_texture(slot_b).unwrap();
    renderer.destroy();
}
