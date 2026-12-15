//! 通用 HDR 纹理 9 步扩展检视管线（64B `GpuInspectorParams` BDA 通道）与
//! 子区平铺正交解耦（`IMAGE_FLAG_SUBRECT_TILE | IMAGE_FLAG_EXTENDED_INSPECTOR`）
//! 离屏 Vulkan 像素级回归测试（Spec #1233）。
//!
//! 所有用例均通过 `Rgba16Float` 离屏纹理上传与 `Renderer::read_pixels` 回读，
//! 与 CPU 参考求值器 `HdrInspectorParams::evaluate_texel` 逐像素比对（误差 `<= 2` LSB）。

use unbound_gpu::data::{
    BlendMode, CLIP_NONE, ExternalTextureFilter, GpuPayload, GpuPrimitiveInstance, GpuTransform,
    IMAGE_FLAG_EXTENDED_INSPECTOR, IMAGE_FLAG_SUBRECT_TILE, ImageChannelMask, PassLayer, PrimFlags,
    PrimType, SubElement,
};
use unbound_gpu::device::{gpu_test_guard, test_device};
use unbound_gpu::frame::{
    Camera, ExternalTextureFormat, ManagedExternalTextureDesc, Renderer, SceneUpload,
};
use unbound_gpu::inspector::{
    HdrAlphaMode, HdrChannelMode, HdrDiagnosticsConfig, HdrInspectorParams, HdrNormalMode,
    HdrToneMapOp,
};
use unbound_gpu::pipeline::TextureAddressMode;
use unbound_math::{Color, f16_to_f32, f32_to_f16};
use unbound_theme::Token;

const VIEWPORT_W: u32 = 128;
const VIEWPORT_H: u32 = 128;
const PIXEL_TOLERANCE: u8 = 2;

/// 创建清屏色为纯线性黑 `[0.0, 0.0, 0.0, 1.0]` 的离屏渲染器，保证半透明合成可精确解析。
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

/// 将任意 `f32`（包含 `NaN` 与 `±Inf`）编码为原始 IEEE-754 binary16 位模式。
///
/// 注意：`unbound_math::f32_to_f16` 会主动将 `NaN` 净化为 `0` 并将 `±Inf` 饱和截断；
/// 本测试需要向 `Rgba16Float` 显存写入真实的 `NaN`/`Inf` 比特以验证着色器异常诊断。
fn encode_f16_raw(v: f32) -> u16 {
    if v.is_nan() {
        0x7E00
    } else if v.is_infinite() {
        if v.is_sign_negative() { 0xFC00 } else { 0x7C00 }
    } else {
        f32_to_f16(v)
    }
}

/// 将原始 IEEE-754 binary16 位模式解码回 `f32`（保留 `NaN` 与 `±Inf`）。
fn decode_f16_raw(bits: u16) -> f32 {
    let exp_mant = bits & 0x7FFF;
    if exp_mant > 0x7C00 {
        f32::NAN
    } else if exp_mant == 0x7C00 {
        if (bits & 0x8000) != 0 {
            f32::NEG_INFINITY
        } else {
            f32::INFINITY
        }
    } else {
        f16_to_f32(bits)
    }
}

/// 打包 `Rgba16Float` 纹理字节流，并同步返回经 f16 量化后的精确 `f32` 纹素数组供 CPU 参考求值。
fn pack_rgba16f_texels(texels: &[[f32; 4]]) -> (Vec<u8>, Vec<[f32; 4]>) {
    let mut packed = Vec::with_capacity(texels.len());
    let mut quantized = Vec::with_capacity(texels.len());
    for px in texels {
        let bits = [
            encode_f16_raw(px[0]),
            encode_f16_raw(px[1]),
            encode_f16_raw(px[2]),
            encode_f16_raw(px[3]),
        ];
        packed.push(bits);
        quantized.push([
            decode_f16_raw(bits[0]),
            decode_f16_raw(bits[1]),
            decode_f16_raw(bits[2]),
            decode_f16_raw(bits[3]),
        ]);
    }
    let bytes: &[u8] = bytemuck::cast_slice(&packed);
    (bytes.to_vec(), quantized)
}

/// 构造无边缘抗锯齿的图像图元实例，确保边界像素与单纹素屏幕投影区域无 1px AA 衰减干扰。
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

/// 渲染单个绑定扩展检视参数的图像四边形并回读整帧像素缓冲（BGRA8）。
fn render_inspector_quad(
    renderer: &mut Renderer,
    slot: u32,
    quad_size: (f32, f32),
    payload: GpuPayload,
    params: &HdrInspectorParams,
    generation: u64,
) -> Vec<u8> {
    renderer.write_inspector_params(&[params.to_gpu_params()]);
    let prim = image_quad(0.0, 0.0, quad_size.0, quad_size.1, slot, 0);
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

/// 将 `HdrInspectorParams::evaluate_texel` 输出的显示域 `[r, g, b, a]` 换算为
/// 在纯黑背景（`[0, 0, 0, 1]`）上经硬件 `SRC_ALPHA, ONE_MINUS_SRC_ALPHA` 线性混合后的预期 RGBA8 字节。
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

fn extended_inspector_payload(
    filter: ExternalTextureFilter,
    address_mode: TextureAddressMode,
    inspector_idx: u32,
) -> GpuPayload {
    GpuPayload::image_sampled(
        [0.0, 0.0],
        [1.0, 1.0],
        ImageChannelMask::Rgba,
        true,
        filter,
        false,
    )
    .with_image_address_mode(address_mode)
    .with_image_linear_input(true)
    .with_extended_inspector_idx(inspector_idx)
}

/// 必测项 1：5 种 Tone Mapping 算子（含自定义 Reinhard 白点）+ `-2.0 / 0.0 / +2.0 EV` 曝光偏移，
/// 逐像素与 `HdrInspectorParams::evaluate_texel` 对齐（误差 `<= 2` LSB）。
#[test]
fn hdr_tone_mapping_and_exposure_ev_match_cpu_reference() {
    let _guard = gpu_test_guard();
    let Some(mut renderer) = create_test_renderer() else {
        return;
    };

    // 构造 8x8 Rgba16Float 纹理，每列存放一组宽动态范围线性 HDR 样本。
    let column_samples: [[f32; 4]; 8] = [
        [0.0, 0.0, 0.0, 1.0],
        [0.18, 0.18, 0.18, 1.0],
        [1.0, 0.5, 0.25, 1.0],
        [4.0, 1.5, 0.25, 1.0],
        [16.0, 4.0, 1.0, 1.0],
        [0.04, 0.18, 0.85, 1.0],
        [2.5, 8.0, 0.5, 1.0],
        [0.5, 2.0, 16.0, 1.0],
    ];
    let mut raw_texels = Vec::with_capacity(64);
    for _y in 0..8 {
        raw_texels.extend_from_slice(&column_samples);
    }
    let (bytes, quantized) = pack_rgba16f_texels(&raw_texels);

    let desc =
        ManagedExternalTextureDesc::new_with_format(8, 8, ExternalTextureFormat::Rgba16Float)
            .with_filter(ExternalTextureFilter::Nearest)
            .with_address_mode(TextureAddressMode::ClampToEdge);
    let slot = renderer
        .upload_external_texture(desc, &bytes)
        .expect("upload 8x8 Rgba16Float HDR ramp failed");

    let payload = extended_inspector_payload(
        ExternalTextureFilter::Nearest,
        TextureAddressMode::ClampToEdge,
        0,
    );

    let cases: [(&str, HdrToneMapOp, f32); 7] = [
        ("Linear", HdrToneMapOp::Linear, 4.0),
        ("AcesFilmic", HdrToneMapOp::AcesFilmic, 4.0),
        ("AgX", HdrToneMapOp::AgX, 4.0),
        ("KhronosPbrNeutral", HdrToneMapOp::KhronosPbrNeutral, 4.0),
        ("ReinhardExtended_wp2", HdrToneMapOp::ReinhardExtended, 2.0),
        ("ReinhardExtended_wp4", HdrToneMapOp::ReinhardExtended, 4.0),
        (
            "ReinhardExtended_wp16",
            HdrToneMapOp::ReinhardExtended,
            16.0,
        ),
    ];

    let mut generation = 1u64;
    let mut reinhard_wp2_col3 = [0u8; 4];
    let mut reinhard_wp16_col3 = [0u8; 4];
    let mut aces_ev_neg2_col1 = [0u8; 4];
    let mut aces_ev_zero_col1 = [0u8; 4];
    let mut aces_ev_pos2_col1 = [0u8; 4];

    for (label, tone_map, white_point) in cases {
        for exposure_ev in [-2.0_f32, 0.0, 2.0] {
            let params = HdrInspectorParams {
                tone_map,
                reinhard_white_point: white_point,
                exposure_ev,
                ..HdrInspectorParams::default()
            };
            let pixels = render_inspector_quad(
                &mut renderer,
                slot,
                (64.0, 64.0),
                payload,
                &params,
                generation,
            );
            generation += 1;

            for (col, &texel) in quantized.iter().take(8).enumerate() {
                let sx = (col as u32) * 8 + 4;
                let sy = 32u32;
                let actual = sample_rgba(&pixels, sx, sy);
                let expected = expected_rgba8_over_black(
                    params.evaluate_texel(texel, [sx as f32 + 0.5, sy as f32 + 0.5]),
                );
                assert_pixel_near(
                    actual,
                    expected,
                    PIXEL_TOLERANCE,
                    &format!("{label} ev={exposure_ev} col={col}"),
                );

                if label == "ReinhardExtended_wp2" && exposure_ev == 0.0 && col == 3 {
                    reinhard_wp2_col3 = actual;
                }
                if label == "ReinhardExtended_wp16" && exposure_ev == 0.0 && col == 3 {
                    reinhard_wp16_col3 = actual;
                }
                if label == "AcesFilmic" && col == 1 {
                    if exposure_ev < 0.0 {
                        aces_ev_neg2_col1 = actual;
                    } else if exposure_ev == 0.0 {
                        aces_ev_zero_col1 = actual;
                    } else {
                        aces_ev_pos2_col1 = actual;
                    }
                }
            }
        }
    }

    // 排除假阳性：自定义白点与曝光 EV 切换必须产生可观测亮度差异（col 3 的 G 通道非饱和）。
    assert!(
        reinhard_wp2_col3[1] > reinhard_wp16_col3[1].saturating_add(25),
        "lower Reinhard white point should lift mid-high luminance faster: wp2={reinhard_wp2_col3:?}, wp16={reinhard_wp16_col3:?}"
    );
    assert!(
        aces_ev_neg2_col1[0] + 30 < aces_ev_zero_col1[0]
            && aces_ev_zero_col1[0] + 30 < aces_ev_pos2_col1[0],
        "exposure EV should monotonically brighten mid-gray: -2EV={aces_ev_neg2_col1:?}, 0EV={aces_ev_zero_col1:?}, +2EV={aces_ev_pos2_col1:?}"
    );

    renderer.destroy_external_texture(slot).unwrap();
    renderer.destroy();
}

/// 必测项 2：`srgb_output = true / false`（含 `srgb_to_linear` 交换链预补偿）与自定义 Gamma（`2.2` / `0.5`）。
#[test]
fn hdr_srgb_output_toggle_and_custom_gamma_match_cpu_reference() {
    let _guard = gpu_test_guard();
    let Some(mut renderer) = create_test_renderer() else {
        return;
    };

    let cols: [[f32; 4]; 4] = [
        [0.05, 0.18, 0.5, 1.0],
        [0.25, 0.6, 0.9, 1.0],
        [0.8, 0.3, 0.1, 1.0],
        [0.18, 0.18, 0.18, 1.0],
    ];
    let mut raw_texels = Vec::with_capacity(16);
    for _y in 0..4 {
        raw_texels.extend_from_slice(&cols);
    }
    let (bytes, quantized) = pack_rgba16f_texels(&raw_texels);

    let desc =
        ManagedExternalTextureDesc::new_with_format(4, 4, ExternalTextureFormat::Rgba16Float)
            .with_filter(ExternalTextureFilter::Nearest)
            .with_address_mode(TextureAddressMode::ClampToEdge);
    let slot = renderer
        .upload_external_texture(desc, &bytes)
        .expect("upload 4x4 Rgba16Float failed");
    let payload = extended_inspector_payload(
        ExternalTextureFilter::Nearest,
        TextureAddressMode::ClampToEdge,
        0,
    );

    let mut generation = 1u64;
    let mut linear_srgb_on_mid = [0u8; 4];
    let mut linear_srgb_off_mid = [0u8; 4];
    let mut gamma_05_mid = [0u8; 4];
    let mut gamma_22_mid = [0u8; 4];

    for srgb_output in [true, false] {
        for gamma in [1.0_f32, 2.2, 0.5] {
            let params = HdrInspectorParams {
                tone_map: HdrToneMapOp::Linear,
                srgb_output,
                gamma,
                ..HdrInspectorParams::default()
            };
            let pixels = render_inspector_quad(
                &mut renderer,
                slot,
                (64.0, 64.0),
                payload,
                &params,
                generation,
            );
            generation += 1;

            for (col, &texel) in quantized.iter().take(4).enumerate() {
                let sx = (col as u32) * 16 + 8;
                let sy = 32u32;
                let actual = sample_rgba(&pixels, sx, sy);
                let expected = expected_rgba8_over_black(
                    params.evaluate_texel(texel, [sx as f32 + 0.5, sy as f32 + 0.5]),
                );
                assert_pixel_near(
                    actual,
                    expected,
                    PIXEL_TOLERANCE,
                    &format!("srgb_output={srgb_output} gamma={gamma} col={col}"),
                );
                if col == 3 && (gamma - 1.0).abs() < 1e-4 {
                    if srgb_output {
                        linear_srgb_on_mid = actual;
                    } else {
                        linear_srgb_off_mid = actual;
                    }
                }
                if col == 3 && !srgb_output {
                    if (gamma - 0.5).abs() < 1e-4 {
                        gamma_05_mid = actual;
                    } else if (gamma - 2.2).abs() < 1e-4 {
                        gamma_22_mid = actual;
                    }
                }
            }
        }
    }

    // `srgb_output = false` 下硬件 `*_SRGB` 编码被预补偿抵消，线性 0.18 应输出 ~46，显著暗于 sRGB ~118。
    assert!(
        linear_srgb_on_mid[0] > linear_srgb_off_mid[0].saturating_add(50),
        "srgb_output=false should pre-compensate swapchain sRGB encoding: on={linear_srgb_on_mid:?}, off={linear_srgb_off_mid:?}"
    );
    assert!(
        gamma_05_mid[0] + 20 < linear_srgb_off_mid[0]
            && linear_srgb_off_mid[0] + 40 < gamma_22_mid[0],
        "gamma curve ordering mismatch on linear 0.18: g0.5={gamma_05_mid:?}, g1.0={linear_srgb_off_mid:?}, g2.2={gamma_22_mid:?}"
    );

    renderer.destroy_external_texture(slot).unwrap();
    renderer.destroy();
}

/// 必测项 3：源 sRGB 解码、Alpha 语义（Premultiplied / Opaque / Straight）、SNORM 重映射与全部 7 种通道隔离模式。
#[test]
fn hdr_source_srgb_alpha_snorm_and_all_seven_channel_modes_match_cpu_reference() {
    let _guard = gpu_test_guard();
    let Some(mut renderer) = create_test_renderer() else {
        return;
    };

    // 4 列分别用于不同子场景：
    // col 0: 中灰彩色用于 source_srgb 与 7 种通道隔离（带半透明 alpha = 0.6）
    // col 1: 预乘半透明样本 [0.25, 0.125, 0.05, 0.5]（反预乘后为 [0.5, 0.25, 0.1]）
    // col 2: SNORM 负值样本 [-1.0, 0.0, 0.5, 1.0]（重映射后为 [0.0, 0.5, 0.75]）
    // col 3: 高动态范围值域映射样本 [3.0, 4.0, 5.0, 1.0]
    let cols: [[f32; 4]; 4] = [
        [0.8, 0.4, 0.15, 0.6],
        [0.25, 0.125, 0.05, 0.5],
        [-1.0, 0.0, 0.5, 1.0],
        [3.0, 4.0, 5.0, 1.0],
    ];
    let mut raw_texels = Vec::with_capacity(16);
    for _y in 0..4 {
        raw_texels.extend_from_slice(&cols);
    }
    let (bytes, quantized) = pack_rgba16f_texels(&raw_texels);

    let desc =
        ManagedExternalTextureDesc::new_with_format(4, 4, ExternalTextureFormat::Rgba16Float)
            .with_filter(ExternalTextureFilter::Nearest)
            .with_address_mode(TextureAddressMode::ClampToEdge);
    let slot = renderer
        .upload_external_texture(desc, &bytes)
        .expect("upload 4x4 Rgba16Float failed");
    let payload = extended_inspector_payload(
        ExternalTextureFilter::Nearest,
        TextureAddressMode::ClampToEdge,
        0,
    );

    let mut generation = 1u64;

    // 3.1 source_srgb = true vs false
    let srgb_src_params = HdrInspectorParams {
        tone_map: HdrToneMapOp::Linear,
        source_srgb: true,
        channel_mode: HdrChannelMode::Rgb,
        ..HdrInspectorParams::default()
    };
    let linear_src_params = HdrInspectorParams {
        source_srgb: false,
        ..srgb_src_params
    };
    let px_srgb_src = render_inspector_quad(
        &mut renderer,
        slot,
        (64.0, 64.0),
        payload,
        &srgb_src_params,
        generation,
    );
    generation += 1;
    let px_lin_src = render_inspector_quad(
        &mut renderer,
        slot,
        (64.0, 64.0),
        payload,
        &linear_src_params,
        generation,
    );
    generation += 1;
    let actual_srgb_src = sample_rgba(&px_srgb_src, 8, 32);
    let actual_lin_src = sample_rgba(&px_lin_src, 8, 32);
    assert_pixel_near(
        actual_srgb_src,
        expected_rgba8_over_black(srgb_src_params.evaluate_texel(quantized[0], [8.5, 32.5])),
        PIXEL_TOLERANCE,
        "source_srgb=true col0",
    );
    assert!(
        actual_lin_src[1] > actual_srgb_src[1].saturating_add(40),
        "source_srgb=true should decode mid-value darker than linear input: lin={actual_lin_src:?}, srgb={actual_srgb_src:?}"
    );

    // 3.2 HdrAlphaMode::Premultiplied（反预乘）与 Opaque / Straight
    let premul_rgb_params = HdrInspectorParams {
        tone_map: HdrToneMapOp::Linear,
        alpha_mode: HdrAlphaMode::Premultiplied,
        channel_mode: HdrChannelMode::Rgb,
        ..HdrInspectorParams::default()
    };
    let opaque_rgba_params = HdrInspectorParams {
        tone_map: HdrToneMapOp::Linear,
        alpha_mode: HdrAlphaMode::Opaque,
        channel_mode: HdrChannelMode::Rgba,
        ..HdrInspectorParams::default()
    };
    let straight_rgba_params = HdrInspectorParams {
        tone_map: HdrToneMapOp::Linear,
        alpha_mode: HdrAlphaMode::Straight,
        channel_mode: HdrChannelMode::Rgba,
        ..HdrInspectorParams::default()
    };
    let premul_rgba_params = HdrInspectorParams {
        tone_map: HdrToneMapOp::Linear,
        alpha_mode: HdrAlphaMode::Premultiplied,
        channel_mode: HdrChannelMode::Rgba,
        ..HdrInspectorParams::default()
    };

    let px_premul_rgb = render_inspector_quad(
        &mut renderer,
        slot,
        (64.0, 64.0),
        payload,
        &premul_rgb_params,
        generation,
    );
    generation += 1;
    let px_opaque_rgba = render_inspector_quad(
        &mut renderer,
        slot,
        (64.0, 64.0),
        payload,
        &opaque_rgba_params,
        generation,
    );
    generation += 1;
    let px_straight_rgba = render_inspector_quad(
        &mut renderer,
        slot,
        (64.0, 64.0),
        payload,
        &straight_rgba_params,
        generation,
    );
    generation += 1;
    let px_premul_rgba = render_inspector_quad(
        &mut renderer,
        slot,
        (64.0, 64.0),
        payload,
        &premul_rgba_params,
        generation,
    );
    generation += 1;

    let act_premul_rgb = sample_rgba(&px_premul_rgb, 24, 32);
    let act_opaque_rgba = sample_rgba(&px_opaque_rgba, 24, 32);
    let act_straight_rgba = sample_rgba(&px_straight_rgba, 24, 32);
    let act_premul_rgba = sample_rgba(&px_premul_rgba, 24, 32);
    assert_pixel_near(
        act_premul_rgb,
        expected_rgba8_over_black(premul_rgb_params.evaluate_texel(quantized[1], [24.5, 32.5])),
        PIXEL_TOLERANCE,
        "alpha_mode=Premultiplied channel=Rgb col1",
    );
    assert_pixel_near(
        act_opaque_rgba,
        expected_rgba8_over_black(opaque_rgba_params.evaluate_texel(quantized[1], [24.5, 32.5])),
        PIXEL_TOLERANCE,
        "alpha_mode=Opaque channel=Rgba col1",
    );
    assert_pixel_near(
        act_straight_rgba,
        expected_rgba8_over_black(straight_rgba_params.evaluate_texel(quantized[1], [24.5, 32.5])),
        PIXEL_TOLERANCE,
        "alpha_mode=Straight channel=Rgba col1",
    );
    assert_pixel_near(
        act_premul_rgba,
        expected_rgba8_over_black(premul_rgba_params.evaluate_texel(quantized[1], [24.5, 32.5])),
        PIXEL_TOLERANCE,
        "alpha_mode=Premultiplied channel=Rgba col1",
    );
    assert!(
        act_premul_rgb[0] > act_opaque_rgba[0].saturating_add(30),
        "unpremultiplying alpha=0.5 should brighten RGB: premul={act_premul_rgb:?}, opaque={act_opaque_rgba:?}"
    );
    assert!(
        act_opaque_rgba[0] > act_straight_rgba[0].saturating_add(20),
        "Opaque mode should ignore alpha=0.5 blending over black: opaque={act_opaque_rgba:?}, straight={act_straight_rgba:?}"
    );

    // 3.3 SNORM [-1, 1] -> [0, 1] 偏置重映射（col 2: [-1.0, 0.0, 0.5, 1.0] -> [0.0, 0.5, 0.75]）
    let snorm_params = HdrInspectorParams {
        tone_map: HdrToneMapOp::Linear,
        snorm_remap: true,
        ..HdrInspectorParams::default()
    };
    let px_snorm = render_inspector_quad(
        &mut renderer,
        slot,
        (64.0, 64.0),
        payload,
        &snorm_params,
        generation,
    );
    generation += 1;
    let act_snorm = sample_rgba(&px_snorm, 40, 32);
    assert_pixel_near(
        act_snorm,
        expected_rgba8_over_black(snorm_params.evaluate_texel(quantized[2], [40.5, 32.5])),
        PIXEL_TOLERANCE,
        "snorm_remap=true col2",
    );
    assert!(
        act_snorm[0] <= 2 && act_snorm[1] > 160 && act_snorm[2] > act_snorm[1],
        "snorm remap of [-1, 0, 0.5] should yield [0, ~188, ~225], got {act_snorm:?}"
    );

    // 3.4 值域映射（Range Control）校验（col 3: [3, 4, 5] in [2, 6] -> [0.25, 0.5, 0.75]）
    let range_params = HdrInspectorParams {
        tone_map: HdrToneMapOp::Linear,
        range_enabled: true,
        range_min: 2.0,
        range_max: 6.0,
        ..HdrInspectorParams::default()
    };
    let px_range = render_inspector_quad(
        &mut renderer,
        slot,
        (64.0, 64.0),
        payload,
        &range_params,
        generation,
    );
    generation += 1;
    assert_pixel_near(
        sample_rgba(&px_range, 56, 32),
        expected_rgba8_over_black(range_params.evaluate_texel(quantized[3], [56.5, 32.5])),
        PIXEL_TOLERANCE,
        "range_enabled=true col3",
    );

    // 3.5 全部 7 种 HdrChannelMode（Rgba / Rgb / Red / Green / Blue / Alpha / Luma）
    let all_modes = [
        HdrChannelMode::Rgba,
        HdrChannelMode::Rgb,
        HdrChannelMode::Red,
        HdrChannelMode::Green,
        HdrChannelMode::Blue,
        HdrChannelMode::Alpha,
        HdrChannelMode::Luma,
    ];
    for mode in all_modes {
        let params = HdrInspectorParams {
            tone_map: HdrToneMapOp::AcesFilmic,
            channel_mode: mode,
            ..HdrInspectorParams::default()
        };
        let pixels = render_inspector_quad(
            &mut renderer,
            slot,
            (64.0, 64.0),
            payload,
            &params,
            generation,
        );
        generation += 1;

        let actual = sample_rgba(&pixels, 8, 32);
        let expected = expected_rgba8_over_black(params.evaluate_texel(quantized[0], [8.5, 32.5]));
        assert_pixel_near(
            actual,
            expected,
            PIXEL_TOLERANCE,
            &format!("channel_mode={mode:?} col0"),
        );

        if matches!(
            mode,
            HdrChannelMode::Red
                | HdrChannelMode::Green
                | HdrChannelMode::Blue
                | HdrChannelMode::Alpha
                | HdrChannelMode::Luma
        ) {
            assert!(
                actual[0].abs_diff(actual[1]) <= 2 && actual[1].abs_diff(actual[2]) <= 2,
                "channel_mode={mode:?} should broadcast grayscale, got {actual:?}"
            );
        }
    }

    renderer.destroy_external_texture(slot).unwrap();
    renderer.destroy();
}

/// 必测项 4：法线贴图 Z 轴重建（`RgReconstructZ` 与 `Dxt5nm`）及绿通道翻转（`flip_normal_green = false / true`）。
#[test]
fn hdr_normal_z_reconstruction_and_green_flip_match_cpu_reference() {
    let _guard = gpu_test_guard();
    let Some(mut renderer) = create_test_renderer() else {
        return;
    };

    // 无符号 [0, 1] 切线空间法线样本：
    // col 0: 平面法线 (0, 0, 1) -> RG=(0.5, 0.5), DXT5nm A=0.5
    // col 1: 倾斜法线 (+0.6, -0.6, z) -> RG=(0.8, 0.2), DXT5nm A=0.8
    // col 2: 倾斜法线 (-0.5, +0.5, z) -> RG=(0.25, 0.75), DXT5nm A=0.25
    // col 3: 强倾斜法线 (+0.8, +0.2, z) -> RG=(0.9, 0.6), DXT5nm A=0.9
    let unsigned_cols: [[f32; 4]; 4] = [
        [0.5, 0.5, 0.0, 0.5],
        [0.8, 0.2, 0.0, 0.8],
        [0.25, 0.75, 0.0, 0.25],
        [0.9, 0.6, 0.0, 0.9],
    ];
    let mut raw_unsigned = Vec::with_capacity(16);
    for _y in 0..4 {
        raw_unsigned.extend_from_slice(&unsigned_cols);
    }
    let (unsigned_bytes, quantized_unsigned) = pack_rgba16f_texels(&raw_unsigned);

    // 有符号 SNORM [-1, 1] 法线样本，验证 snorm_remap = true 与法线重建联动。
    let signed_cols: [[f32; 4]; 4] = [
        [0.0, 0.0, 0.0, 0.0],
        [0.6, -0.6, 0.0, 0.6],
        [-0.5, 0.5, 0.0, -0.5],
        [0.8, 0.2, 0.0, 0.8],
    ];
    let mut raw_signed = Vec::with_capacity(16);
    for _y in 0..4 {
        raw_signed.extend_from_slice(&signed_cols);
    }
    let (signed_bytes, quantized_signed) = pack_rgba16f_texels(&raw_signed);

    let desc =
        ManagedExternalTextureDesc::new_with_format(4, 4, ExternalTextureFormat::Rgba16Float)
            .with_filter(ExternalTextureFilter::Nearest)
            .with_address_mode(TextureAddressMode::ClampToEdge);
    let unsigned_slot = renderer
        .upload_external_texture(desc, &unsigned_bytes)
        .expect("upload unsigned normal Rgba16Float failed");
    let signed_slot = renderer
        .upload_external_texture(desc, &signed_bytes)
        .expect("upload signed normal Rgba16Float failed");
    let payload = extended_inspector_payload(
        ExternalTextureFilter::Nearest,
        TextureAddressMode::ClampToEdge,
        0,
    );

    let mut generation = 1u64;
    let mut rg_no_flip_col1 = [0u8; 4];
    let mut rg_flip_col1 = [0u8; 4];

    for (slot, quantized, snorm_remap, space_label) in [
        (unsigned_slot, &quantized_unsigned, false, "unorm"),
        (signed_slot, &quantized_signed, true, "snorm"),
    ] {
        for normal_mode in [HdrNormalMode::RgReconstructZ, HdrNormalMode::Dxt5nm] {
            for flip_normal_green in [false, true] {
                let params = HdrInspectorParams {
                    normal_mode,
                    snorm_remap,
                    flip_normal_green,
                    ..HdrInspectorParams::default()
                };
                let pixels = render_inspector_quad(
                    &mut renderer,
                    slot,
                    (64.0, 64.0),
                    payload,
                    &params,
                    generation,
                );
                generation += 1;

                for (col, &texel) in quantized.iter().take(4).enumerate() {
                    let sx = (col as u32) * 16 + 8;
                    let sy = 32u32;
                    let actual = sample_rgba(&pixels, sx, sy);
                    let expected = expected_rgba8_over_black(
                        params.evaluate_texel(texel, [sx as f32 + 0.5, sy as f32 + 0.5]),
                    );
                    assert_pixel_near(
                        actual,
                        expected,
                        PIXEL_TOLERANCE,
                        &format!(
                            "{space_label} mode={normal_mode:?} flip_g={flip_normal_green} col={col}"
                        ),
                    );

                    if !snorm_remap && normal_mode == HdrNormalMode::RgReconstructZ && col == 1 {
                        if flip_normal_green {
                            rg_flip_col1 = actual;
                        } else {
                            rg_no_flip_col1 = actual;
                        }
                    }
                }
            }
        }
    }

    // 验证 flip_normal_green 确实翻转了 G 通道（ny = -0.6 -> disp.g ~51 vs ny = +0.6 -> disp.g ~204）。
    assert!(
        rg_flip_col1[1] > rg_no_flip_col1[1].saturating_add(120),
        "flip_normal_green should invert green channel: no_flip={rg_no_flip_col1:?}, flip={rg_flip_col1:?}"
    );
    assert!(
        rg_flip_col1[0].abs_diff(rg_no_flip_col1[0]) <= 2
            && rg_flip_col1[2].abs_diff(rg_no_flip_col1[2]) <= 2,
        "flip_normal_green should preserve X and reconstructed Z: no_flip={rg_no_flip_col1:?}, flip={rg_flip_col1:?}"
    );

    renderer.destroy_external_texture(unsigned_slot).unwrap();
    renderer.destroy_external_texture(signed_slot).unwrap();
    renderer.destroy();
}

/// 必测项 5：4 种异常诊断叠加（NaN 洋红 `#FF00FF`、Inf 青 `#00FFFF`、负值蓝紫 `#4830FF`、
/// 过曝斜纹斑马纹 `#FF4818` 与暗化交替）逐像素精确命中。
#[test]
fn hdr_diagnostics_nan_inf_negative_and_overexposure_zebra_match_cpu_reference() {
    let _guard = gpu_test_guard();
    let Some(mut renderer) = create_test_renderer() else {
        return;
    };

    // 4 列分别触发 4 种诊断警示：
    // col 0: NaN -> #FF00FF
    // col 1: +Inf -> #00FFFF
    // col 2: 负值 -0.5 -> #4830FF
    // col 3: 过曝 2.5 (> threshold 1.0) -> #FF4818 与暗化基色交替斑马纹
    let cols: [[f32; 4]; 4] = [
        [f32::NAN, 0.5, 0.5, 1.0],
        [0.5, f32::INFINITY, 0.5, 1.0],
        [-0.5, 0.5, 0.5, 1.0],
        [2.5, 0.5, 0.25, 1.0],
    ];
    let mut raw_texels = Vec::with_capacity(16);
    for _y in 0..4 {
        raw_texels.extend_from_slice(&cols);
    }
    let (bytes, quantized) = pack_rgba16f_texels(&raw_texels);

    let desc =
        ManagedExternalTextureDesc::new_with_format(4, 4, ExternalTextureFormat::Rgba16Float)
            .with_filter(ExternalTextureFilter::Nearest)
            .with_address_mode(TextureAddressMode::ClampToEdge);
    let slot = renderer
        .upload_external_texture(desc, &bytes)
        .expect("upload 4x4 diagnostic Rgba16Float failed");
    let payload = extended_inspector_payload(
        ExternalTextureFilter::Nearest,
        TextureAddressMode::ClampToEdge,
        0,
    );

    let params = HdrInspectorParams {
        tone_map: HdrToneMapOp::AcesFilmic,
        diagnostics: HdrDiagnosticsConfig {
            enabled: true,
            highlight_nan: true,
            highlight_inf: true,
            highlight_negative: true,
            highlight_overexposed: true,
            overexposure_threshold: 1.0,
        },
        ..HdrInspectorParams::default()
    };

    let pixels = render_inspector_quad(&mut renderer, slot, (64.0, 64.0), payload, &params, 1);

    // 验证 NaN（洋红 #FF00FF）、Inf（青 #00FFFF）、负值（蓝紫 #4830FF）。
    let nan_px = sample_rgba(&pixels, 8, 32);
    let inf_px = sample_rgba(&pixels, 24, 32);
    let neg_px = sample_rgba(&pixels, 40, 32);
    assert_pixel_near(nan_px, [255, 0, 255, 255], PIXEL_TOLERANCE, "NaN magenta");
    assert_pixel_near(inf_px, [0, 255, 255, 255], PIXEL_TOLERANCE, "Inf cyan");
    assert_pixel_near(
        neg_px,
        [72, 48, 255, 255],
        PIXEL_TOLERANCE,
        "Negative blue-violet",
    );

    for (col, sx) in [(0usize, 8u32), (1, 24), (2, 40)] {
        let expected = expected_rgba8_over_black(
            params.evaluate_texel(quantized[col], [sx as f32 + 0.5, 32.5]),
        );
        assert_pixel_near(
            sample_rgba(&pixels, sx, 32),
            expected,
            PIXEL_TOLERANCE,
            &format!("diag cpu parity col={col}"),
        );
    }

    // 验证过曝区域（col 3: x in 48..64, y = 16）斑马纹亮条（#FF4818）与暗化条带交替精确命中。
    let mut stripe_orange_count = 0u32;
    let mut stripe_dark_count = 0u32;
    let sy = 16u32;
    for sx in 48..64u32 {
        let actual = sample_rgba(&pixels, sx, sy);
        let expected = expected_rgba8_over_black(
            params.evaluate_texel(quantized[3], [sx as f32 + 0.5, sy as f32 + 0.5]),
        );
        assert_pixel_near(
            actual,
            expected,
            PIXEL_TOLERANCE,
            &format!("overexposure zebra ({sx},{sy})"),
        );
        if actual[0].abs_diff(255) <= 2
            && actual[1].abs_diff(72) <= 2
            && actual[2].abs_diff(24) <= 2
        {
            stripe_orange_count += 1;
        } else {
            stripe_dark_count += 1;
        }
    }
    assert_eq!(
        stripe_orange_count, 8,
        "16px span of 4px zebra stripes should have 8 orange pixels"
    );
    assert_eq!(
        stripe_dark_count, 8,
        "16px span of 4px zebra stripes should have 8 darkened pixels"
    );

    renderer.destroy_external_texture(slot).unwrap();
    renderer.destroy();
}

/// 必测项 6：`IMAGE_FLAG_SUBRECT_TILE | IMAGE_FLAG_EXTENDED_INSPECTOR` 正交共存回归。
///
/// 构造 2x2 非对称 `Rgba16Float` 纹理，同时启用 Repeat 2x2 子区平铺与扩展 HDR 检视参数
/// （`AcesFilmic` + `+1.5 EV`），验证两种调用顺序下四象限均按平铺重复且同步应用了 HDR 管线。
#[test]
fn hdr_subrect_tiling_and_extended_inspector_coexist_orthogonally() {
    let _guard = gpu_test_guard();
    let Some(mut renderer) = create_test_renderer() else {
        return;
    };

    // 2x2 非对称 HDR 纹素：左上红、右上绿、左下蓝、右下黄。
    let texels: [[f32; 4]; 4] = [
        [3.5, 0.2, 0.1, 1.0],
        [0.1, 4.0, 0.2, 1.0],
        [0.1, 0.2, 5.0, 1.0],
        [2.5, 2.0, 0.1, 1.0],
    ];
    let (bytes, quantized) = pack_rgba16f_texels(&texels);

    let desc =
        ManagedExternalTextureDesc::new_with_format(2, 2, ExternalTextureFormat::Rgba16Float)
            .with_filter(ExternalTextureFilter::Nearest)
            .with_address_mode(TextureAddressMode::ClampToEdge);
    let slot = renderer
        .upload_external_texture(desc, &bytes)
        .expect("upload 2x2 asymmetric Rgba16Float failed");

    let params = HdrInspectorParams {
        tone_map: HdrToneMapOp::AcesFilmic,
        exposure_ev: 1.5,
        srgb_output: true,
        ..HdrInspectorParams::default()
    };

    // 验证两种链式调用顺序均保留 bit 14（SUBRECT_TILE）与 bit 15（EXTENDED_INSPECTOR）。
    let payload_tile_first = GpuPayload::image_sampled(
        [0.0, 0.0],
        [1.0, 1.0],
        ImageChannelMask::Rgba,
        true,
        ExternalTextureFilter::Nearest,
        false,
    )
    .with_image_address_mode(TextureAddressMode::Repeat)
    .with_image_linear_input(true)
    .with_image_subrect_tiling([0.0, 0.0], [2.0, 2.0])
    .with_extended_inspector_idx(0);

    let payload_ext_first = GpuPayload::image_sampled(
        [0.0, 0.0],
        [1.0, 1.0],
        ImageChannelMask::Rgba,
        true,
        ExternalTextureFilter::Nearest,
        false,
    )
    .with_image_address_mode(TextureAddressMode::Repeat)
    .with_image_linear_input(true)
    .with_extended_inspector_idx(0)
    .with_image_subrect_tiling([0.0, 0.0], [2.0, 2.0]);

    for (order_label, payload, generation) in [
        ("tile_then_ext", payload_tile_first, 1u64),
        ("ext_then_tile", payload_ext_first, 2u64),
    ] {
        assert_ne!(payload.flags & IMAGE_FLAG_SUBRECT_TILE, 0);
        assert_ne!(payload.flags & IMAGE_FLAG_EXTENDED_INSPECTOR, 0);
        assert_eq!(payload.image_extended_inspector_idx(), Some(0));

        // 渲染至 64x64 目标：2x2 Repeat 后每个瓦片 32x32，每个 2x2 纹素占 16x16。
        let pixels = render_inspector_quad(
            &mut renderer,
            slot,
            (64.0, 64.0),
            payload,
            &params,
            generation,
        );

        for tile_y in 0..2u32 {
            for tile_x in 0..2u32 {
                for ty in 0..2u32 {
                    for tx in 0..2u32 {
                        let sx = tile_x * 32 + tx * 16 + 8;
                        let sy = tile_y * 32 + ty * 16 + 8;
                        let texel_idx = (ty * 2 + tx) as usize;
                        let actual = sample_rgba(&pixels, sx, sy);
                        let expected = expected_rgba8_over_black(params.evaluate_texel(
                            quantized[texel_idx],
                            [sx as f32 + 0.5, sy as f32 + 0.5],
                        ));
                        assert_pixel_near(
                            actual,
                            expected,
                            PIXEL_TOLERANCE,
                            &format!("{order_label} tile=({tile_x},{tile_y}) texel=({tx},{ty})"),
                        );
                    }
                }
            }
        }
    }

    renderer.destroy_external_texture(slot).unwrap();
    renderer.destroy();
}

/// 必测项 7：高阶滤波（`Lanczos3`）+ 单点 `NaN` 与高对比阶跃边缘诊断解耦回归。
///
/// 构造 16x16 `Rgba16Float` 纹理（左半 `0.0`、右半 `4.0` 形成高对比阶跃边缘，并在单纹素 `(3, 11)`
/// 写入 `NaN`），以 `Lanczos3` 4x 放大渲染至 64x64 离屏目标：
/// - 阶跃边缘附近严禁因 Lanczos3 负瓣振铃触发蓝紫色（`#4830FF`）假负值误报；
/// - 单点 `NaN` 的洋红高亮（`#FF00FF`）必须严格限定在该单纹素对应的 4x4 屏幕区域（16 像素），
///   绝不扩散污染为 6x6 纹素块（24x24 屏幕区域）。
#[test]
fn hdr_lanczos3_decouples_step_edge_ringing_and_single_texel_nan_diagnostics() {
    let _guard = gpu_test_guard();
    let Some(mut renderer) = create_test_renderer() else {
        return;
    };

    const TEX_W: usize = 16;
    const TEX_H: usize = 16;
    const NAN_TX: u32 = 3;
    const NAN_TY: u32 = 11;

    let mut raw_texels = vec![[0.0_f32, 0.0, 0.0, 1.0]; TEX_W * TEX_H];
    for ty in 0..TEX_H {
        for tx in 0..TEX_W {
            if tx >= 8 {
                raw_texels[ty * TEX_W + tx] = [4.0, 4.0, 4.0, 1.0];
            }
        }
    }
    raw_texels[(NAN_TY as usize) * TEX_W + (NAN_TX as usize)] = [f32::NAN, 0.0, 0.0, 1.0];
    let (bytes, _quantized) = pack_rgba16f_texels(&raw_texels);

    let desc = ManagedExternalTextureDesc::new_with_format(
        TEX_W as u32,
        TEX_H as u32,
        ExternalTextureFormat::Rgba16Float,
    )
    .with_filter(ExternalTextureFilter::Lanczos3)
    .with_address_mode(TextureAddressMode::ClampToEdge);
    let slot = renderer
        .upload_external_texture(desc, &bytes)
        .expect("upload 16x16 Lanczos3 step+NaN Rgba16Float failed");

    let payload = extended_inspector_payload(
        ExternalTextureFilter::Lanczos3,
        TextureAddressMode::ClampToEdge,
        0,
    );
    let params = HdrInspectorParams {
        tone_map: HdrToneMapOp::AcesFilmic,
        diagnostics: HdrDiagnosticsConfig {
            enabled: true,
            highlight_nan: true,
            highlight_inf: true,
            highlight_negative: true,
            highlight_overexposed: false,
            overexposure_threshold: 1.0,
        },
        ..HdrInspectorParams::default()
    };

    let pixels = render_inspector_quad(&mut renderer, slot, (64.0, 64.0), payload, &params, 1);

    let nan_x0 = NAN_TX * 4;
    let nan_x1 = nan_x0 + 4;
    let nan_y0 = NAN_TY * 4;
    let nan_y1 = nan_y0 + 4;

    let mut false_negative_count = 0u32;
    let mut nan_inside_count = 0u32;
    let mut nan_outside_count = 0u32;

    for y in 0..64u32 {
        for x in 0..64u32 {
            let px = sample_rgba(&pixels, x, y);
            let is_neg_highlight =
                px[0].abs_diff(72) <= 10 && px[1].abs_diff(48) <= 10 && px[2] >= 245;
            if is_neg_highlight {
                false_negative_count += 1;
            }

            let is_nan_magenta = px[0] >= 245 && px[1] <= 10 && px[2] >= 245;
            let in_nan_footprint = x >= nan_x0 && x < nan_x1 && y >= nan_y0 && y < nan_y1;
            if in_nan_footprint {
                assert_pixel_near(
                    px,
                    [255, 0, 255, 255],
                    PIXEL_TOLERANCE,
                    &format!("NaN single-texel footprint ({x},{y})"),
                );
                if is_nan_magenta {
                    nan_inside_count += 1;
                }
            } else if is_nan_magenta {
                nan_outside_count += 1;
            }
        }
    }

    assert_eq!(
        false_negative_count, 0,
        "Lanczos3 negative lobes across 0.0->4.0 step edge must not trigger false negative highlight"
    );
    assert_eq!(
        nan_inside_count, 16,
        "single NaN texel at 4x magnification must cover exactly 4x4=16 screen pixels"
    );
    assert_eq!(
        nan_outside_count, 0,
        "single NaN texel must not bleed into surrounding 6x6 Lanczos3 support"
    );

    // 确认右半高光区域确实渲染为亮色，避免全黑假阳性。
    let bright_px = sample_rgba(&pixels, 52, 20);
    assert!(
        bright_px[0] > 200 && bright_px[1] > 200 && bright_px[2] > 200,
        "right half (4.0 linear HDR) should render bright under ACES Filmic, got {bright_px:?}"
    );

    renderer.destroy_external_texture(slot).unwrap();
    renderer.destroy();
}

/// 必测项 8：越界 Mipmap 钳制回归。
///
/// 在单层（1 mip）16x16 四象限非对称彩色 `Rgba16Float` 纹理上设置 `mip_level = 5.0`，
/// 验证在 `Nearest`、`Bilinear` 与 `Lanczos3` 采样模式下均不会退化为单色中心点，
/// 能正确钳制并采样 mip 0 全部四象限。
#[test]
fn hdr_out_of_bounds_mip_level_clamps_to_mip0_on_single_mip_texture() {
    let _guard = gpu_test_guard();
    let Some(mut renderer) = create_test_renderer() else {
        return;
    };

    // 16x16 四象限（每象限 8x8 纹素）不同 HDR 颜色：左上红、右上绿、左下蓝、右下黄，
    // 确保 6-tap Lanczos3 在象限深处采样点的完整卷积窗均位于单一象限内、无跨象限混色。
    const TEX_DIM: usize = 16;
    let quad_colors: [[f32; 4]; 4] = [
        [2.0, 0.1, 0.1, 1.0],
        [0.1, 2.0, 0.1, 1.0],
        [0.1, 0.1, 2.0, 1.0],
        [2.0, 2.0, 0.1, 1.0],
    ];
    let mut raw_texels = vec![[0.0_f32; 4]; TEX_DIM * TEX_DIM];
    for ty in 0..TEX_DIM {
        for tx in 0..TEX_DIM {
            let q = (ty / 8) * 2 + (tx / 8);
            raw_texels[ty * TEX_DIM + tx] = quad_colors[q];
        }
    }
    let (bytes, quantized) = pack_rgba16f_texels(&raw_texels);

    let desc = ManagedExternalTextureDesc::new_with_format(
        TEX_DIM as u32,
        TEX_DIM as u32,
        ExternalTextureFormat::Rgba16Float,
    )
    .with_mip_levels(1)
    .with_filter(ExternalTextureFilter::Nearest)
    .with_address_mode(TextureAddressMode::ClampToEdge);
    let slot = renderer
        .upload_external_texture(desc, &bytes)
        .expect("upload 16x16 1-mip Rgba16Float failed");

    let params = HdrInspectorParams {
        tone_map: HdrToneMapOp::AcesFilmic,
        mip_level: 5.0,
        ..HdrInspectorParams::default()
    };

    // 同时验证硬件路径（Bilinear）与手动点采样/多抽头卷积路径（Nearest / Lanczos3）。
    let filters = [
        ExternalTextureFilter::Nearest,
        ExternalTextureFilter::Bilinear,
        ExternalTextureFilter::Lanczos3,
    ];
    // 64x64 屏幕上四象限内部深处采样点：对应纹素 (2,2)、(14,2)、(2,14)、(14,14)。
    let quadrant_centers: [(u32, u32, usize); 4] = [
        (8, 8, 2 * TEX_DIM + 2),
        (56, 8, 2 * TEX_DIM + 14),
        (8, 56, 14 * TEX_DIM + 2),
        (56, 56, 14 * TEX_DIM + 14),
    ];

    for (idx, filter) in filters.into_iter().enumerate() {
        let payload = extended_inspector_payload(filter, TextureAddressMode::ClampToEdge, 0);
        let pixels = render_inspector_quad(
            &mut renderer,
            slot,
            (64.0, 64.0),
            payload,
            &params,
            (idx + 1) as u64,
        );

        let mut sampled_quads = [[0u8; 4]; 4];
        for (q_idx, &(sx, sy, texel_idx)) in quadrant_centers.iter().enumerate() {
            let actual = sample_rgba(&pixels, sx, sy);
            sampled_quads[q_idx] = actual;
            let expected = expected_rgba8_over_black(
                params.evaluate_texel(quantized[texel_idx], [sx as f32 + 0.5, sy as f32 + 0.5]),
            );
            assert_pixel_near(
                actual,
                expected,
                PIXEL_TOLERANCE,
                &format!("mip_clamp filter={filter:?} quad={q_idx}"),
            );
        }

        // 确认四个象限颜色互不相同（未退化为单色中心点）。
        assert!(
            sampled_quads[0][0] > sampled_quads[0][1].saturating_add(100)
                && sampled_quads[1][1] > sampled_quads[1][0].saturating_add(100)
                && sampled_quads[2][2] > sampled_quads[2][0].saturating_add(100),
            "mip_level=5.0 on 1-mip texture must preserve distinct mip 0 quadrants for {filter:?}: {sampled_quads:?}"
        );
    }

    renderer.destroy_external_texture(slot).unwrap();
    renderer.destroy();
}
