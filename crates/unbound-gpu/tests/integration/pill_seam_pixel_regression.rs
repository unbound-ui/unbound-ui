use unbound_gpu::data::{
    BlendMode, CLIP_NONE, GpuPrimitiveInstance, GpuTransform, PassLayer, PrimFlags, PrimType,
    SubElement,
};
use unbound_gpu::device::{gpu_test_guard, test_device};
use unbound_gpu::frame::{Camera, Renderer, SceneUpload};
use unbound_math::{Color, f16, f32_to_f16};
use unbound_theme::{CornerContext, CornerPreset, CornerRadiusScale, CornerSettings, Token};

const VIEWPORT_W: u32 = 256;
const VIEWPORT_H: u32 = 192;

const TOKEN_FILL: u32 = 20;
const TOKEN_BORDER: u32 = 21;

const PILL_X: f32 = 24.0;
const PILL_Y: f32 = 24.0;
const PILL_W: f32 = 38.0;
const PILL_H: f32 = 32.0;
const PILL_BASE_RADIUS: f32 = 16.0;

const COLOR_BG: [u8; 4] = [12, 14, 18, 255];
const COLOR_FILL: [u8; 4] = [0, 120, 212, 255];
const COLOR_BORDER: [u8; 4] = [180, 224, 255, 255];

const CHANNEL_TOLERANCE: u8 = 5;

const MAX_LINEAR_LINE_DEVIATION: f32 = 0.035;

fn create_test_renderer() -> Option<Renderer> {
    let gpu = test_device()?;
    let mut renderer =
        Renderer::new(gpu, VIEWPORT_W, VIEWPORT_H).expect("offscreen renderer creation failed");
    let mut lut = vec![[0u16; 4]; 512];
    lut[usize::from(Token::SURFACE.raw())] =
        Color::from_srgb8(COLOR_BG[0], COLOR_BG[1], COLOR_BG[2], COLOR_BG[3]).to_rgba16f();
    lut[TOKEN_FILL as usize] =
        Color::from_srgb8(COLOR_FILL[0], COLOR_FILL[1], COLOR_FILL[2], COLOR_FILL[3]).to_rgba16f();
    lut[TOKEN_BORDER as usize] = Color::from_srgb8(
        COLOR_BORDER[0],
        COLOR_BORDER[1],
        COLOR_BORDER[2],
        COLOR_BORDER[3],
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
    generation: u64,
) -> Vec<u8> {
    let camera = Camera::ui((VIEWPORT_W as f32, VIEWPORT_H as f32), dpi_scale);
    let transforms = [GpuTransform::IDENTITY];
    let scene = SceneUpload {
        primitives: prims,
        transforms: &transforms,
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

fn srgb8_to_linear(channel: u8) -> f32 {
    let s = f32::from(channel) / 255.0;
    if s <= 0.04045 {
        s / 12.92
    } else {
        ((s + 0.055) / 1.055).powf(2.4)
    }
}

fn rgb_to_linear(rgba: [u8; 4]) -> [f32; 3] {
    [
        srgb8_to_linear(rgba[0]),
        srgb8_to_linear(rgba[1]),
        srgb8_to_linear(rgba[2]),
    ]
}

fn distance_to_fill_border_segment(actual: [u8; 4]) -> f32 {
    let p = rgb_to_linear(actual);
    let a = rgb_to_linear(COLOR_FILL);
    let b = rgb_to_linear(COLOR_BORDER);
    let ab = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
    let ap = [p[0] - a[0], p[1] - a[1], p[2] - a[2]];
    let ab_len2 = ab[0] * ab[0] + ab[1] * ab[1] + ab[2] * ab[2];
    let t = ((ap[0] * ab[0] + ap[1] * ab[1] + ap[2] * ab[2]) / ab_len2).clamp(0.0, 1.0);
    let proj = [a[0] + ab[0] * t, a[1] + ab[1] * t, a[2] + ab[2] * t];
    let dx = p[0] - proj[0];
    let dy = p[1] - proj[1];
    let dz = p[2] - proj[2];
    (dx * dx + dy * dy + dz * dz).sqrt()
}

fn sd_superellipse_box(p_x: f32, p_y: f32, half_w: f32, half_h: f32, radius: f32, n: f32) -> f32 {
    let r = radius.min(half_w.min(half_h)).max(0.0);
    let qx = p_x.abs() - half_w + r;
    let qy = p_y.abs() - half_h + r;
    if qx > 0.0 && qy > 0.0 && r > 1e-4 {
        let ux = qx / r;
        let uy = qy / r;
        let lp = (ux.powf(n) + uy.powf(n)).powf(1.0 / n);
        (lp - 1.0) * r
    } else {
        qx.max(qy) - r
    }
}

fn single_prim_pill(radii: [f32; 4], corner_n: f32) -> GpuPrimitiveInstance {
    GpuPrimitiveInstance {
        chunk_id: [0, 0],
        local_pos: [PILL_X, PILL_Y],
        size: [PILL_W, PILL_H],
        corner_radii: f16::pack_radii(radii),
        border_width: f32_to_f16(1.0),
        shadow_blur: 0,
        transform_idx: 0,
        clip_idx: CLIP_NONE,
        fill_token_or_uv: TOKEN_FILL,
        border_token_or_tex: TOKEN_BORDER,
        prim_type_and_flags: GpuPrimitiveInstance::pack_type(
            PrimType::RoundedRect,
            BlendMode::Normal,
            PrimFlags::with_sub(SubElement::Background, PrimFlags::EMPTY).bits(),
        ),
        z_and_opacity: GpuPrimitiveInstance::pack_z_opacity(1000, 1.0),
        extra_payload_idx: 0,
    }
    .with_corner_n(corner_n)
}

fn legacy_split_inset_pill(radii: [f32; 4], corner_n: f32) -> [GpuPrimitiveInstance; 2] {
    let inset_radii = radii.map(|r| (r - 1.0).max(0.0));
    let fill = GpuPrimitiveInstance {
        chunk_id: [0, 0],
        local_pos: [PILL_X + 1.0, PILL_Y + 1.0],
        size: [PILL_W - 2.0, PILL_H - 2.0],
        corner_radii: f16::pack_radii(inset_radii),
        border_width: 0,
        shadow_blur: 0,
        transform_idx: 0,
        clip_idx: CLIP_NONE,
        fill_token_or_uv: TOKEN_FILL,
        border_token_or_tex: 0,
        prim_type_and_flags: GpuPrimitiveInstance::pack_type(
            PrimType::RoundedRect,
            BlendMode::Normal,
            PrimFlags::with_sub(SubElement::Background, PrimFlags::EMPTY).bits(),
        ),
        z_and_opacity: GpuPrimitiveInstance::pack_z_opacity(1000, 1.0),
        extra_payload_idx: 0,
    }
    .with_corner_n(corner_n);

    let border = GpuPrimitiveInstance {
        chunk_id: [0, 0],
        local_pos: [PILL_X, PILL_Y],
        size: [PILL_W, PILL_H],
        corner_radii: f16::pack_radii(radii),
        border_width: f32_to_f16(1.0),
        shadow_blur: 0,
        transform_idx: 0,
        clip_idx: CLIP_NONE,
        fill_token_or_uv: 0,
        border_token_or_tex: TOKEN_BORDER,
        prim_type_and_flags: GpuPrimitiveInstance::pack_type(
            PrimType::Stroke,
            BlendMode::Normal,
            PrimFlags::with_sub(SubElement::Border, PrimFlags::EMPTY).bits(),
        ),
        z_and_opacity: GpuPrimitiveInstance::pack_z_opacity(1001, 1.0),
        extra_payload_idx: 0,
    }
    .with_corner_n(corner_n);

    [fill, border]
}

fn collect_arc_seam_band_pixels(
    pixels: &[u8],
    dpi_scale: f32,
    effective_radius: f32,
    corner_n: f32,
) -> Vec<(u32, u32, [u8; 4])> {
    let half_w = PILL_W * 0.5;
    let half_h = PILL_H * 0.5;
    let cx = PILL_X + half_w;
    let cy = PILL_Y + half_h;
    let r_clamped = effective_radius.min(half_w.min(half_h));

    let snapped_bw = (1.0_f32 * dpi_scale + 0.5).floor().max(1.0) / dpi_scale;
    let outer_margin = 0.85 / dpi_scale;
    let inner_limit = snapped_bw + 1.5 / dpi_scale;

    let x_min = (PILL_X * dpi_scale).floor().max(0.0) as u32;
    let x_max = ((PILL_X + PILL_W) * dpi_scale)
        .ceil()
        .min(VIEWPORT_W as f32) as u32;
    let y_min = (PILL_Y * dpi_scale).floor().max(0.0) as u32;
    let y_max = ((PILL_Y + PILL_H) * dpi_scale)
        .ceil()
        .min(VIEWPORT_H as f32) as u32;

    let mut samples = Vec::new();
    for py in y_min..y_max {
        let ly = (py as f32 + 0.5) / dpi_scale;
        let dy = ly - cy;
        for px in x_min..x_max {
            let lx = (px as f32 + 0.5) / dpi_scale;
            let dx = lx - cx;

            if dx.abs() <= (half_w - r_clamped) || dy.abs() <= (half_h - r_clamped) {
                continue;
            }

            let sd = sd_superellipse_box(dx, dy, half_w, half_h, r_clamped, corner_n);
            if sd <= -outer_margin && sd >= -inner_limit {
                samples.push((px, py, sample_rgba(pixels, px, py)));
            }
        }
    }
    samples
}

#[test]
fn single_prim_pill_has_no_dark_seam_across_curvature_dpi_and_radius_scale() {
    let _guard = gpu_test_guard();
    let Some(mut renderer) = create_test_renderer() else {
        eprintln!("skipping GPU test: no Vulkan device available");
        return;
    };

    let corner_ns = [2.0_f32, 3.0_f32, 4.5_f32];
    let dpi_scales = [1.0_f32, 1.25_f32, 1.5_f32];
    let radius_scales = [
        CornerRadiusScale::Compact,
        CornerRadiusScale::Standard,
        CornerRadiusScale::Generous,
    ];

    let mut generation = 1_u64;
    for &corner_n in &corner_ns {
        for &dpi_scale in &dpi_scales {
            for &radius_scale in &radius_scales {
                let ctx = CornerContext::new(CornerSettings {
                    preset: CornerPreset::Custom,
                    custom_n: corner_n,
                    radius_scale,
                });
                let resolved = ctx.resolve_radii([PILL_BASE_RADIUS; 4], false);

                let prim = single_prim_pill(resolved.radii, resolved.corner_n);
                let pixels = render_and_readback(&mut renderer, dpi_scale, &[prim], generation);
                generation += 1;

                let center_x = ((PILL_X + PILL_W * 0.5) * dpi_scale).floor() as u32;
                let center_y = ((PILL_Y + PILL_H * 0.5) * dpi_scale).floor() as u32;
                let center_px = sample_rgba(&pixels, center_x, center_y);
                assert!(
                    color_matches(center_px, COLOR_FILL),
                    "n={corner_n}, dpi={dpi_scale}, scale={radius_scale:?}: center pixel ({center_x},{center_y}) expected fill {COLOR_FILL:?}, got {center_px:?}"
                );
                let bg_px = sample_rgba(&pixels, 4, 4);
                assert!(
                    color_matches(bg_px, COLOR_BG),
                    "n={corner_n}, dpi={dpi_scale}, scale={radius_scale:?}: outside pixel expected bg {COLOR_BG:?}, got {bg_px:?}"
                );

                let samples = collect_arc_seam_band_pixels(
                    &pixels,
                    dpi_scale,
                    resolved.radii[0],
                    resolved.corner_n,
                );
                assert!(
                    samples.len() >= 16,
                    "n={corner_n}, dpi={dpi_scale}, scale={radius_scale:?}: expected at least 16 arc boundary samples, got {}",
                    samples.len()
                );

                let r_min = COLOR_FILL[0]
                    .min(COLOR_BORDER[0])
                    .saturating_sub(CHANNEL_TOLERANCE);
                let r_max = COLOR_FILL[0]
                    .max(COLOR_BORDER[0])
                    .saturating_add(CHANNEL_TOLERANCE);
                let g_min = COLOR_FILL[1]
                    .min(COLOR_BORDER[1])
                    .saturating_sub(CHANNEL_TOLERANCE);
                let g_max = COLOR_FILL[1]
                    .max(COLOR_BORDER[1])
                    .saturating_add(CHANNEL_TOLERANCE);
                let b_min = COLOR_FILL[2]
                    .min(COLOR_BORDER[2])
                    .saturating_sub(CHANNEL_TOLERANCE);
                let b_max = COLOR_FILL[2]
                    .max(COLOR_BORDER[2])
                    .saturating_add(CHANNEL_TOLERANCE);

                let mut saw_border_blend = false;
                for &(px, py, rgba) in &samples {
                    assert_eq!(
                        rgba[3], 255,
                        "n={corner_n}, dpi={dpi_scale}, scale={radius_scale:?}: arc pixel ({px},{py}) expected opaque alpha 255, got {rgba:?}"
                    );
                    assert!(
                        rgba[0] >= r_min
                            && rgba[0] <= r_max
                            && rgba[1] >= g_min
                            && rgba[1] <= g_max
                            && rgba[2] >= b_min
                            && rgba[2] <= b_max,
                        "n={corner_n}, dpi={dpi_scale}, scale={radius_scale:?}: dark seam or out-of-range channel at arc pixel ({px},{py}): got {rgba:?}, expected within fill {COLOR_FILL:?}..border {COLOR_BORDER:?}"
                    );
                    let dev = distance_to_fill_border_segment(rgba);
                    assert!(
                        dev <= MAX_LINEAR_LINE_DEVIATION,
                        "n={corner_n}, dpi={dpi_scale}, scale={radius_scale:?}: color halo/bleed at arc pixel ({px},{py}): rgba={rgba:?}, linear_segment_dev={dev:.4}"
                    );
                    if rgba[0] > COLOR_FILL[0].saturating_add(CHANNEL_TOLERANCE) {
                        saw_border_blend = true;
                    }
                }

                assert!(
                    saw_border_blend,
                    "n={corner_n}, dpi={dpi_scale}, scale={radius_scale:?}: arc seam band never hit border or fill-border blend pixels"
                );
            }
        }
    }
}

#[test]
fn legacy_split_inset_pill_exhibits_dark_seam_at_arc_boundary() {
    let _guard = gpu_test_guard();
    let Some(mut renderer) = create_test_renderer() else {
        eprintln!("skipping GPU test: no Vulkan device available");
        return;
    };

    let corner_n = 4.5_f32;
    let dpi_scale = 1.25_f32;
    let ctx = CornerContext::new(CornerSettings {
        preset: CornerPreset::Custom,
        custom_n: corner_n,
        radius_scale: CornerRadiusScale::Standard,
    });
    let resolved = ctx.resolve_radii([PILL_BASE_RADIUS; 4], false);

    let prims = legacy_split_inset_pill(resolved.radii, resolved.corner_n);
    let pixels = render_and_readback(&mut renderer, dpi_scale, &prims, 200);

    let samples =
        collect_arc_seam_band_pixels(&pixels, dpi_scale, resolved.radii[0], resolved.corner_n);
    assert!(
        samples.len() >= 16,
        "legacy split pill should produce enough arc samples, got {}",
        samples.len()
    );

    let dark_seam_pixels = samples
        .iter()
        .filter(|&&(_, _, rgba)| rgba[2] < COLOR_FILL[2].saturating_sub(15))
        .count();
    assert!(
        dark_seam_pixels > 0,
        "expected legacy split inset pill to exhibit dark seam pixels (B < {}), but found none",
        COLOR_FILL[2].saturating_sub(15)
    );
}
