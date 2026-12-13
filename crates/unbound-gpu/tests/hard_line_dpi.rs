//! `PRIM_LINE + FLAG_NO_AA` 物理像素整数对齐与二值硬边离屏像素回归测试。
//!
//! 覆盖 `100% / 125% / 150% / 200%` 四档 DPI 缩放下：
//! - 静止与动画态（置位 `TRANSFORM_ANIMATED_BIT` + 分数位移）的 `PRIM_LINE + FLAG_NO_AA`
//!   均满足整数物理像素对齐、物理像素高度 `>= 1` 且与目标厚度一致、边缘零抗锯齿淡化；
//! - 普通 `PRIM_ROUNDED_RECT`（含 `1px` 描边）在四档缩放下保持原有填充与边框非回归。

use unbound_gpu::data::{
    BlendMode, CLIP_NONE, GpuPrimitiveInstance, GpuTransform, PassLayer, PrimFlags, PrimType,
    SubElement, TRANSFORM_ANIMATED_BIT,
};
use unbound_gpu::device::{gpu_test_guard, test_device};
use unbound_gpu::frame::{Camera, Renderer, SceneUpload};
use unbound_math::{Affine2, Color, Vec2, f32_to_f16};
use unbound_theme::Token;

const VIEWPORT_W: u32 = 480;
const VIEWPORT_H: u32 = 360;

const TOKEN_LINE: u32 = 10;
const TOKEN_RECT_FILL: u32 = 11;
const TOKEN_RECT_BORDER: u32 = 12;

/// 高对比底色与线段颜色，确保抗锯齿淡化像素可被明确区分。
const COLOR_BG: [u8; 4] = [32, 32, 32, 255];
const COLOR_LINE: [u8; 4] = [235, 48, 48, 255];
const COLOR_RECT_FILL: [u8; 4] = [43, 43, 43, 255];
const COLOR_RECT_BORDER: [u8; 4] = [220, 220, 220, 255];

/// 允许的 sRGB <-> 线性 f16 往返量化误差。
const CHANNEL_TOLERANCE: u8 = 4;

fn create_test_renderer() -> Option<Renderer> {
    let gpu = test_device()?;
    let mut renderer =
        Renderer::new(gpu, VIEWPORT_W, VIEWPORT_H).expect("offscreen renderer creation failed");
    let mut lut = vec![[0u16; 4]; 512];
    lut[usize::from(Token::SURFACE.raw())] =
        Color::from_srgb8(COLOR_BG[0], COLOR_BG[1], COLOR_BG[2], COLOR_BG[3]).to_rgba16f();
    lut[TOKEN_LINE as usize] =
        Color::from_srgb8(COLOR_LINE[0], COLOR_LINE[1], COLOR_LINE[2], COLOR_LINE[3]).to_rgba16f();
    lut[TOKEN_RECT_FILL as usize] = Color::from_srgb8(
        COLOR_RECT_FILL[0],
        COLOR_RECT_FILL[1],
        COLOR_RECT_FILL[2],
        COLOR_RECT_FILL[3],
    )
    .to_rgba16f();
    lut[TOKEN_RECT_BORDER as usize] = Color::from_srgb8(
        COLOR_RECT_BORDER[0],
        COLOR_RECT_BORDER[1],
        COLOR_RECT_BORDER[2],
        COLOR_RECT_BORDER[3],
    )
    .to_rgba16f();
    renderer
        .write_theme(&lut)
        .expect("failed to upload test theme LUT");
    Some(renderer)
}

fn render_and_readback(
    renderer: &mut Renderer,
    dpi_scale: f32,
    prims: &[GpuPrimitiveInstance],
    transforms: &[GpuTransform],
    generation: u64,
) -> Vec<u8> {
    let camera = Camera::ui((VIEWPORT_W as f32, VIEWPORT_H as f32), dpi_scale);
    let scene = SceneUpload {
        primitives: prims,
        transforms,
        clips: &[],
        payloads: &[],
        generation,
        camera,
        key_prefix: (PassLayer::Ui as u64) << 56,
        dirty_ranges: &[],
        aux_changed: false,
        backdrops: &[],
        canvas_camera: None,
        canvas_primitive_count: 0,
    };
    renderer.render(&scene).expect("offscreen render failed");
    renderer.read_pixels().expect("pixel readback failed")
}

fn sample_rgba(pixels: &[u8], x: u32, y: u32) -> [u8; 4] {
    let idx = ((y as usize) * (VIEWPORT_W as usize) + (x as usize)) * 4;
    // Vulkan 离屏颜色附件为 BGRA8_SRGB。
    [
        pixels[idx + 2],
        pixels[idx + 1],
        pixels[idx],
        pixels[idx + 3],
    ]
}

fn color_matches(actual: [u8; 4], expected: [u8; 4]) -> bool {
    actual[0].abs_diff(expected[0]) <= CHANNEL_TOLERANCE
        && actual[1].abs_diff(expected[1]) <= CHANNEL_TOLERANCE
        && actual[2].abs_diff(expected[2]) <= CHANNEL_TOLERANCE
}

fn hard_line_prim(x: f32, y: f32, w: f32, h: f32, transform_idx: u32) -> GpuPrimitiveInstance {
    GpuPrimitiveInstance {
        chunk_id: [0, 0],
        local_pos: [x, y],
        size: [w, h],
        corner_radii: [0; 4],
        border_width: 0,
        shadow_blur: 0,
        transform_idx,
        clip_idx: CLIP_NONE,
        fill_token_or_uv: TOKEN_LINE,
        border_token_or_tex: 0,
        prim_type_and_flags: GpuPrimitiveInstance::pack_type(
            PrimType::Line,
            BlendMode::Normal,
            PrimFlags::with_sub(SubElement::Content, PrimFlags::NO_AA).bits(),
        ),
        z_and_opacity: GpuPrimitiveInstance::pack_z_opacity(1000, 1.0),
        extra_payload_idx: 0,
    }
}

fn bordered_rect_prim(x: f32, y: f32, w: f32, h: f32) -> GpuPrimitiveInstance {
    GpuPrimitiveInstance {
        chunk_id: [0, 0],
        local_pos: [x, y],
        size: [w, h],
        corner_radii: [0; 4],
        border_width: f32_to_f16(1.0),
        shadow_blur: 0,
        transform_idx: 0,
        clip_idx: CLIP_NONE,
        fill_token_or_uv: TOKEN_RECT_FILL,
        border_token_or_tex: TOKEN_RECT_BORDER,
        prim_type_and_flags: GpuPrimitiveInstance::pack_type(
            PrimType::RoundedRect,
            BlendMode::Normal,
            PrimFlags::with_sub(SubElement::Background, PrimFlags::EMPTY).bits(),
        ),
        z_and_opacity: GpuPrimitiveInstance::pack_z_opacity(900, 1.0),
        extra_payload_idx: 0,
    }
}

/// 校验水平硬边线在指定列上的像素覆盖：必须连续占据精确 `expected_px_h` 行且行内像素全为纯硬边色、行外全为纯底色。
fn assert_horizontal_hard_line(
    pixels: &[u8],
    dpi_scale: f32,
    label: &str,
    sample_x: u32,
    expected_y_start: u32,
    expected_px_h: u32,
) {
    assert!(
        expected_px_h >= 1,
        "{label} (dpi={dpi_scale}): expected physical line height must be >= 1"
    );
    let y_lo = expected_y_start.saturating_sub(8);
    let y_hi = (expected_y_start + expected_px_h + 8).min(VIEWPORT_H);
    let mut hit_rows = Vec::new();
    for y in y_lo..y_hi {
        let px = sample_rgba(pixels, sample_x, y);
        if color_matches(px, COLOR_BG) {
            continue;
        }
        assert!(
            color_matches(px, COLOR_LINE),
            "{label} (dpi={dpi_scale}): pixel at ({sample_x}, {y}) was semi-transparent/anti-aliased {px:?}, expected hard COLOR_LINE {COLOR_LINE:?} or COLOR_BG {COLOR_BG:?}"
        );
        hit_rows.push(y);
    }

    let expected_rows: Vec<u32> = (expected_y_start..(expected_y_start + expected_px_h)).collect();
    assert_eq!(
        hit_rows, expected_rows,
        "{label} (dpi={dpi_scale}): hard line rows at x={sample_x} mismatch"
    );
}

#[test]
fn prim_line_no_aa_snaps_and_stays_hard_across_dpi_and_animation() {
    let _guard = gpu_test_guard();
    let Some(mut renderer) = create_test_renderer() else {
        eprintln!("skipping GPU test: no Vulkan device available");
        return;
    };

    let scales = [1.0_f32, 1.25_f32, 1.5_f32, 2.0_f32];

    for (generation, dpi_scale) in (1_u64..).zip(scales) {
        // 静止态：选取会落到分数物理像素的逻辑 Y（如 40.3），验证强制整数物理像素对齐。
        let static_y_logical = 40.3_f32;
        let static_x_logical = 20.0_f32;
        let line_w_logical = 120.0_f32;
        let expected_h_px = (1.0_f32 * dpi_scale + 0.5).floor().max(1.0) as u32;
        let expected_static_y = (static_y_logical * dpi_scale + 0.5).floor() as u32;

        // 动画态：置位 `TRANSFORM_ANIMATED_BIT` 并施加分数垂直平移动画位移。
        let anim_base_y = 90.0_f32;
        let anim_dy = 0.37_f32;
        let expected_anim_y = ((anim_base_y + anim_dy) * dpi_scale + 0.5).floor() as u32;

        // 极细线（0.25 逻辑像素）：验证物理像素高度下限 >= 1.0px 保证。
        let thin_y_logical = 140.4_f32;
        let expected_thin_y = (thin_y_logical * dpi_scale + 0.5).floor() as u32;

        let transforms = [
            GpuTransform::IDENTITY,
            GpuTransform::from_affine(Affine2::translation(Vec2::new(0.0, anim_dy))),
        ];
        let prims = [
            hard_line_prim(static_x_logical, static_y_logical, line_w_logical, 1.0, 0),
            hard_line_prim(
                static_x_logical,
                anim_base_y,
                line_w_logical,
                1.0,
                1 | TRANSFORM_ANIMATED_BIT,
            ),
            hard_line_prim(static_x_logical, thin_y_logical, line_w_logical, 0.25, 0),
        ];

        let pixels = render_and_readback(&mut renderer, dpi_scale, &prims, &transforms, generation);

        let mid_x = ((static_x_logical + line_w_logical * 0.5) * dpi_scale).floor() as u32;
        assert_horizontal_hard_line(
            &pixels,
            dpi_scale,
            "static PRIM_LINE+FLAG_NO_AA",
            mid_x,
            expected_static_y,
            expected_h_px,
        );
        assert_horizontal_hard_line(
            &pixels,
            dpi_scale,
            "animated PRIM_LINE+FLAG_NO_AA",
            mid_x,
            expected_anim_y,
            expected_h_px,
        );
        assert_horizontal_hard_line(
            &pixels,
            dpi_scale,
            "subpixel-height PRIM_LINE+FLAG_NO_AA",
            mid_x,
            expected_thin_y,
            1,
        );
    }
}

#[test]
fn rounded_rect_border_rendering_remains_unregressed_across_dpi() {
    let _guard = gpu_test_guard();
    let Some(mut renderer) = create_test_renderer() else {
        eprintln!("skipping GPU test: no Vulkan device available");
        return;
    };

    let scales = [1.0_f32, 1.25_f32, 1.5_f32, 2.0_f32];

    for (generation, dpi_scale) in (100_u64..).zip(scales) {
        let rx = 24.0_f32;
        let ry = 24.0_f32;
        let rw = 120.0_f32;
        let rh = 64.0_f32;
        let prims = [bordered_rect_prim(rx, ry, rw, rh)];
        let transforms = [GpuTransform::IDENTITY];

        let pixels = render_and_readback(&mut renderer, dpi_scale, &prims, &transforms, generation);

        // 矩形内部中心必须为纯填充色。
        let cx = ((rx + rw * 0.5) * dpi_scale).floor() as u32;
        let cy = ((ry + rh * 0.5) * dpi_scale).floor() as u32;
        let center_px = sample_rgba(&pixels, cx, cy);
        assert!(
            color_matches(center_px, COLOR_RECT_FILL),
            "dpi={dpi_scale}: rounded rect interior at ({cx}, {cy}) expected {COLOR_RECT_FILL:?}, got {center_px:?}"
        );

        // 矩形顶部边框像素必须可见且命中边框色。
        let top_y = (ry * dpi_scale + 0.5).floor() as u32;
        let top_px = sample_rgba(&pixels, cx, top_y);
        assert!(
            color_matches(top_px, COLOR_RECT_BORDER),
            "dpi={dpi_scale}: rounded rect top border at ({cx}, {top_y}) expected {COLOR_RECT_BORDER:?}, got {top_px:?}"
        );

        // 矩形外部远端保持纯背景色。
        let out_px = sample_rgba(&pixels, 4, 4);
        assert!(
            color_matches(out_px, COLOR_BG),
            "dpi={dpi_scale}: outside pixel expected {COLOR_BG:?}, got {out_px:?}"
        );
    }
}
