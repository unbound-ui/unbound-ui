use std::f32::consts::{FRAC_PI_2, PI};

use unbound_gpu::data::{
    BlendMode, CLIP_NONE, ExternalTextureFilter, GpuClipNode, GpuPayload, GpuPrimitiveInstance,
    GpuTransform, ImageChannelMask, PassLayer, PrimFlags, PrimType, SubElement,
};
use unbound_gpu::device::{gpu_test_guard, test_device};
use unbound_gpu::frame::{Camera, ManagedExternalTextureDesc, Renderer, SceneUpload};
use unbound_math::{Affine2, Color, Vec2};
use unbound_theme::Token;

const VIEWPORT_W: u32 = 640;
const VIEWPORT_H: u32 = 480;
const WINDOW_CENTER: Vec2 = Vec2::new(320.0, 240.0);

const BLOCK_MIN_X: f32 = 120.0;
const BLOCK_MIN_Y: f32 = 80.0;
const QUAD_W: f32 = 80.0;
const QUAD_H: f32 = 60.0;
const BLOCK_CENTER: Vec2 = Vec2::new(BLOCK_MIN_X + QUAD_W, BLOCK_MIN_Y + QUAD_H);
const EXPECTED_BLOCK_AREA: usize = 160 * 120;

const CHANNEL_TOLERANCE: u8 = 6;
const AREA_TOLERANCE: usize = 360;

const TOKEN_RED: u32 = 10;
const TOKEN_GREEN: u32 = 11;
const TOKEN_BLUE: u32 = 12;
const TOKEN_YELLOW: u32 = 13;

const COLOR_BG: [u8; 4] = [16, 16, 20, 255];
const COLOR_RED: [u8; 4] = [240, 32, 32, 255];
const COLOR_GREEN: [u8; 4] = [32, 240, 32, 255];
const COLOR_BLUE: [u8; 4] = [32, 32, 240, 255];
const COLOR_YELLOW: [u8; 4] = [240, 240, 32, 255];

#[derive(Copy, Clone, Debug)]
struct QuadrantSpec {
    name: &'static str,
    center: Vec2,
    rgba: [u8; 4],
}

const QUADRANTS: [QuadrantSpec; 4] = [
    QuadrantSpec {
        name: "top-left (red)",
        center: Vec2::new(BLOCK_MIN_X + QUAD_W * 0.5, BLOCK_MIN_Y + QUAD_H * 0.5),
        rgba: COLOR_RED,
    },
    QuadrantSpec {
        name: "top-right (green)",
        center: Vec2::new(BLOCK_MIN_X + QUAD_W * 1.5, BLOCK_MIN_Y + QUAD_H * 0.5),
        rgba: COLOR_GREEN,
    },
    QuadrantSpec {
        name: "bottom-left (blue)",
        center: Vec2::new(BLOCK_MIN_X + QUAD_W * 0.5, BLOCK_MIN_Y + QUAD_H * 1.5),
        rgba: COLOR_BLUE,
    },
    QuadrantSpec {
        name: "bottom-right (yellow)",
        center: Vec2::new(BLOCK_MIN_X + QUAD_W * 1.5, BLOCK_MIN_Y + QUAD_H * 1.5),
        rgba: COLOR_YELLOW,
    },
];

fn create_test_renderer() -> Option<Renderer> {
    let gpu = test_device()?;
    let mut renderer =
        Renderer::new(gpu, VIEWPORT_W, VIEWPORT_H).expect("offscreen renderer creation failed");
    let mut lut = vec![[0u16; 4]; 512];
    lut[usize::from(Token::SURFACE.raw())] =
        Color::from_srgb8(COLOR_BG[0], COLOR_BG[1], COLOR_BG[2], COLOR_BG[3]).to_rgba16f();
    lut[TOKEN_RED as usize] =
        Color::from_srgb8(COLOR_RED[0], COLOR_RED[1], COLOR_RED[2], COLOR_RED[3]).to_rgba16f();
    lut[TOKEN_GREEN as usize] = Color::from_srgb8(
        COLOR_GREEN[0],
        COLOR_GREEN[1],
        COLOR_GREEN[2],
        COLOR_GREEN[3],
    )
    .to_rgba16f();
    lut[TOKEN_BLUE as usize] =
        Color::from_srgb8(COLOR_BLUE[0], COLOR_BLUE[1], COLOR_BLUE[2], COLOR_BLUE[3]).to_rgba16f();
    lut[TOKEN_YELLOW as usize] = Color::from_srgb8(
        COLOR_YELLOW[0],
        COLOR_YELLOW[1],
        COLOR_YELLOW[2],
        COLOR_YELLOW[3],
    )
    .to_rgba16f();
    renderer
        .write_theme(&lut)
        .expect("failed to upload test theme LUT");
    Some(renderer)
}

fn solid_quad(
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    token: u32,
    transform_idx: u32,
    clip_idx: u32,
) -> GpuPrimitiveInstance {
    GpuPrimitiveInstance {
        chunk_id: [0, 0],
        local_pos: [x, y],
        size: [w, h],
        corner_radii: [0; 4],
        border_width: 0,
        shadow_blur: 0,
        transform_idx,
        clip_idx,
        fill_token_or_uv: token,
        border_token_or_tex: token,
        prim_type_and_flags: GpuPrimitiveInstance::pack_type(
            PrimType::RoundedRect,
            BlendMode::Normal,
            PrimFlags::with_sub(SubElement::Background, PrimFlags::EMPTY).bits(),
        ),
        z_and_opacity: GpuPrimitiveInstance::pack_z_opacity(1000, 1.0),
        extra_payload_idx: 0,
    }
}

fn build_four_quadrants(transform_idx: u32, clip_idx: u32) -> [GpuPrimitiveInstance; 4] {
    [
        solid_quad(
            BLOCK_MIN_X,
            BLOCK_MIN_Y,
            QUAD_W,
            QUAD_H,
            TOKEN_RED,
            transform_idx,
            clip_idx,
        ),
        solid_quad(
            BLOCK_MIN_X + QUAD_W,
            BLOCK_MIN_Y,
            QUAD_W,
            QUAD_H,
            TOKEN_GREEN,
            transform_idx,
            clip_idx,
        ),
        solid_quad(
            BLOCK_MIN_X,
            BLOCK_MIN_Y + QUAD_H,
            QUAD_W,
            QUAD_H,
            TOKEN_BLUE,
            transform_idx,
            clip_idx,
        ),
        solid_quad(
            BLOCK_MIN_X + QUAD_W,
            BLOCK_MIN_Y + QUAD_H,
            QUAD_W,
            QUAD_H,
            TOKEN_YELLOW,
            transform_idx,
            clip_idx,
        ),
    ]
}

fn render_and_readback_with_payloads(
    renderer: &mut Renderer,
    prims: &[GpuPrimitiveInstance],
    transforms: &[GpuTransform],
    clips: &[GpuClipNode],
    payloads: &[GpuPayload],
    generation: u64,
) -> Vec<u8> {
    let camera = Camera::ui((VIEWPORT_W as f32, VIEWPORT_H as f32), 1.0);
    assert!(
        (camera.local[0] - WINDOW_CENTER.x).abs() < 1e-4
            && (camera.local[1] - WINDOW_CENTER.y).abs() < 1e-4,
        "Camera::ui must place camera_local at non-zero window center, got {:?}",
        camera.local
    );
    let scene = SceneUpload {
        primitives: prims,
        transforms,
        clips,
        payloads,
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
    let pixels = renderer.read_pixels().expect("pixel readback failed");
    assert_eq!(
        pixels.len(),
        (VIEWPORT_W as usize) * (VIEWPORT_H as usize) * 4,
        "readback buffer size mismatch"
    );
    pixels
}

fn render_and_readback(
    renderer: &mut Renderer,
    prims: &[GpuPrimitiveInstance],
    transforms: &[GpuTransform],
    clips: &[GpuClipNode],
    generation: u64,
) -> Vec<u8> {
    render_and_readback_with_payloads(renderer, prims, transforms, clips, &[], generation)
}

fn sample_rgba(pixels: &[u8], x: u32, y: u32) -> [u8; 4] {
    assert!(
        x < VIEWPORT_W && y < VIEWPORT_H,
        "sample coordinate ({x}, {y}) out of viewport bounds ({VIEWPORT_W}x{VIEWPORT_H})"
    );
    let idx = ((y as usize) * (VIEWPORT_W as usize) + (x as usize)) * 4;
    [
        pixels[idx + 2],
        pixels[idx + 1],
        pixels[idx],
        pixels[idx + 3],
    ]
}

fn rgba_matches(actual: [u8; 4], expected: [u8; 4], tol: u8) -> bool {
    actual[0].abs_diff(expected[0]) <= tol
        && actual[1].abs_diff(expected[1]) <= tol
        && actual[2].abs_diff(expected[2]) <= tol
        && actual[3].abs_diff(expected[3]) <= tol
}

fn assert_pixel_at(pixels: &[u8], pos: Vec2, expected: [u8; 4], label: &str) {
    assert!(
        pos.x >= 0.0 && pos.y >= 0.0,
        "{label}: expected screen coordinate must be non-negative, got ({}, {})",
        pos.x,
        pos.y
    );
    let x = pos.x.round() as u32;
    let y = pos.y.round() as u32;
    let actual = sample_rgba(pixels, x, y);
    assert!(
        rgba_matches(actual, expected, CHANNEL_TOLERANCE),
        "{label}: pixel at ({x}, {y}) expected RGBA {expected:?} (+/-{CHANNEL_TOLERANCE}), got {actual:?}"
    );
}

fn count_non_background_pixels(pixels: &[u8]) -> usize {
    pixels
        .chunks_exact(4)
        .filter(|bgra| {
            let rgba = [bgra[2], bgra[1], bgra[0], bgra[3]];
            !rgba_matches(rgba, COLOR_BG, CHANNEL_TOLERANCE)
        })
        .count()
}

fn render_baseline_and_verify(renderer: &mut Renderer, generation: u64) -> usize {
    let prims = build_four_quadrants(0, CLIP_NONE);
    let transforms = [GpuTransform::IDENTITY];
    let pixels = render_and_readback(renderer, &prims, &transforms, &[], generation);

    for q in QUADRANTS {
        assert_pixel_at(&pixels, q.center, q.rgba, q.name);
    }

    let baseline_count = count_non_background_pixels(&pixels);
    assert!(
        baseline_count.abs_diff(EXPECTED_BLOCK_AREA) <= AREA_TOLERANCE,
        "baseline non-background pixel count {baseline_count} diverged from expected area {EXPECTED_BLOCK_AREA} (+/-{AREA_TOLERANCE})"
    );
    baseline_count
}

#[test]
fn identity_transform_renders_four_asymmetric_quadrants_at_expected_positions() {
    let _guard = gpu_test_guard();
    let Some(mut renderer) = create_test_renderer() else {
        return;
    };

    let prims = build_four_quadrants(0, CLIP_NONE);
    let transforms = [GpuTransform::IDENTITY];
    let pixels = render_and_readback(&mut renderer, &prims, &transforms, &[], 1);

    for q in QUADRANTS {
        assert_pixel_at(&pixels, q.center, q.rgba, q.name);
    }

    let outside_samples = [
        ("top-left viewport corner", Vec2::new(8.0, 8.0)),
        ("above block", Vec2::new(200.0, 60.0)),
        ("left of block", Vec2::new(100.0, 140.0)),
        ("right of block", Vec2::new(300.0, 140.0)),
        ("below block", Vec2::new(200.0, 220.0)),
        ("window center", WINDOW_CENTER),
        ("bottom-right viewport corner", Vec2::new(620.0, 460.0)),
    ];
    for (label, pos) in outside_samples {
        assert_pixel_at(&pixels, pos, COLOR_BG, label);
    }

    let non_bg = count_non_background_pixels(&pixels);
    assert!(
        non_bg.abs_diff(EXPECTED_BLOCK_AREA) <= AREA_TOLERANCE,
        "identity non-background pixel count {non_bg} diverged from expected {EXPECTED_BLOCK_AREA}"
    );
    assert_eq!(
        renderer.stats.visible, 4,
        "all 4 quadrants must survive culling"
    );

    renderer.destroy();
}

#[test]
fn clockwise_rotations_around_window_center_preserve_quadrant_colors_and_area() {
    let _guard = gpu_test_guard();
    let Some(mut renderer) = create_test_renderer() else {
        return;
    };

    let baseline_count = render_baseline_and_verify(&mut renderer, 1);
    let prims = build_four_quadrants(1, CLIP_NONE);

    type OffsetMapper = fn(f32, f32) -> (f32, f32);
    let cases: [(&str, f32, OffsetMapper); 3] = [
        ("cw 90 deg", FRAC_PI_2, |dx, dy| (-dy, dx)),
        ("cw 180 deg", PI, |dx, dy| (-dx, -dy)),
        ("cw 270 deg", 3.0 * FRAC_PI_2, |dx, dy| (dy, -dx)),
    ];

    for (idx, (case_name, radians, map_offset)) in cases.iter().enumerate() {
        let affine = Affine2::around(WINDOW_CENTER, Vec2::ONE, *radians, Vec2::ZERO);
        let transforms = [GpuTransform::IDENTITY, GpuTransform::from_affine(affine)];
        let pixels = render_and_readback(&mut renderer, &prims, &transforms, &[], (idx + 2) as u64);

        for q in QUADRANTS {
            let dx = q.center.x - WINDOW_CENTER.x;
            let dy = q.center.y - WINDOW_CENTER.y;
            let (rx, ry) = map_offset(dx, dy);
            let expected_pos = Vec2::new(WINDOW_CENTER.x + rx, WINDOW_CENTER.y + ry);
            let affine_pos = affine.apply(q.center);
            assert!(
                (affine_pos.x - expected_pos.x).abs() < 1e-3
                    && (affine_pos.y - expected_pos.y).abs() < 1e-3,
                "{case_name} {}: analytic expectation {expected_pos:?} disagrees with Affine2::apply {affine_pos:?}",
                q.name
            );

            let label = format!("{case_name} {}", q.name);
            assert_pixel_at(&pixels, expected_pos, q.rgba, &label);

            let old_label = format!("{case_name} vacated original {}", q.name);
            assert_pixel_at(&pixels, q.center, COLOR_BG, &old_label);
        }

        let rotated_count = count_non_background_pixels(&pixels);
        assert!(
            rotated_count.abs_diff(baseline_count) <= AREA_TOLERANCE,
            "{case_name}: non-background pixel count {rotated_count} diverged from baseline {baseline_count} (+/-{AREA_TOLERANCE})"
        );
    }

    renderer.destroy();
}

#[test]
fn mirror_transforms_around_block_and_window_center_flip_quadrants_without_culling() {
    let _guard = gpu_test_guard();
    let Some(mut renderer) = create_test_renderer() else {
        return;
    };

    let baseline_count = render_baseline_and_verify(&mut renderer, 1);
    let prims = build_four_quadrants(1, CLIP_NONE);

    let pivots = [
        ("block center", BLOCK_CENTER, false),
        ("window center", WINDOW_CENTER, true),
    ];
    let scales = [
        ("horizontal mirror scale(-1, 1)", Vec2::new(-1.0, 1.0)),
        ("vertical mirror scale(1, -1)", Vec2::new(1.0, -1.0)),
        ("both-axis mirror scale(-1, -1)", Vec2::new(-1.0, -1.0)),
    ];

    let mut generation = 2u64;
    for (pivot_name, pivot, vacates_original) in pivots {
        for (scale_name, scale) in scales {
            let affine = Affine2::around(pivot, scale, 0.0, Vec2::ZERO);
            let transforms = [GpuTransform::IDENTITY, GpuTransform::from_affine(affine)];
            let pixels = render_and_readback(&mut renderer, &prims, &transforms, &[], generation);
            generation += 1;

            let mirrored_count = count_non_background_pixels(&pixels);
            assert!(
                mirrored_count > 0,
                "{pivot_name} / {scale_name}: rendered frame is completely background (possible backface culling)"
            );
            assert!(
                mirrored_count.abs_diff(baseline_count) <= AREA_TOLERANCE,
                "{pivot_name} / {scale_name}: non-background pixel count {mirrored_count} diverged from baseline {baseline_count} (+/-{AREA_TOLERANCE})"
            );

            for q in QUADRANTS {
                let expected_pos = Vec2::new(
                    pivot.x + (q.center.x - pivot.x) * scale.x,
                    pivot.y + (q.center.y - pivot.y) * scale.y,
                );
                let label = format!("{pivot_name} / {scale_name} {}", q.name);
                assert_pixel_at(&pixels, expected_pos, q.rgba, &label);

                if vacates_original {
                    let old_label =
                        format!("{pivot_name} / {scale_name} vacated original {}", q.name);
                    assert_pixel_at(&pixels, q.center, COLOR_BG, &old_label);
                }
            }
        }
    }

    renderer.destroy();
}

#[test]
fn combined_rotation_and_horizontal_mirror_maps_quadrants_accurately() {
    let _guard = gpu_test_guard();
    let Some(mut renderer) = create_test_renderer() else {
        return;
    };

    let baseline_count = render_baseline_and_verify(&mut renderer, 1);
    let prims = build_four_quadrants(1, CLIP_NONE);

    let affine = Affine2::around(WINDOW_CENTER, Vec2::new(-1.0, 1.0), FRAC_PI_2, Vec2::ZERO);
    let transforms = [GpuTransform::IDENTITY, GpuTransform::from_affine(affine)];
    let pixels = render_and_readback(&mut renderer, &prims, &transforms, &[], 2);

    for q in QUADRANTS {
        let dx = q.center.x - WINDOW_CENTER.x;
        let dy = q.center.y - WINDOW_CENTER.y;
        let expected_pos = Vec2::new(WINDOW_CENTER.x - dy, WINDOW_CENTER.y - dx);
        let affine_pos = affine.apply(q.center);
        assert!(
            (affine_pos.x - expected_pos.x).abs() < 1e-3
                && (affine_pos.y - expected_pos.y).abs() < 1e-3,
            "combined transform {}: analytic expectation {expected_pos:?} disagrees with Affine2::apply {affine_pos:?}",
            q.name
        );

        let label = format!("cw90 + mirror_x {}", q.name);
        assert_pixel_at(&pixels, expected_pos, q.rgba, &label);

        let old_label = format!("cw90 + mirror_x vacated original {}", q.name);
        assert_pixel_at(&pixels, q.center, COLOR_BG, &old_label);
    }

    let combined_count = count_non_background_pixels(&pixels);
    assert!(
        combined_count.abs_diff(baseline_count) <= AREA_TOLERANCE,
        "cw90 + mirror_x: non-background pixel count {combined_count} diverged from baseline {baseline_count} (+/-{AREA_TOLERANCE})"
    );

    renderer.destroy();
}

fn assert_outside_clip_is_background(pixels: &[u8], clip_aabb: [f32; 4], case_name: &str) {
    let min_x = (clip_aabb[0].floor() as i32 - 2).max(0) as u32;
    let min_y = (clip_aabb[1].floor() as i32 - 2).max(0) as u32;
    let max_x = (clip_aabb[2].ceil() as i32 + 2).min(VIEWPORT_W as i32) as u32;
    let max_y = (clip_aabb[3].ceil() as i32 + 2).min(VIEWPORT_H as i32) as u32;

    for y in 0..VIEWPORT_H {
        for x in 0..VIEWPORT_W {
            let inside_margin = x >= min_x && x < max_x && y >= min_y && y < max_y;
            if inside_margin {
                continue;
            }
            let actual = sample_rgba(pixels, x, y);
            assert!(
                rgba_matches(actual, COLOR_BG, CHANNEL_TOLERANCE),
                "{case_name}: pixel ({x}, {y}) outside clip {clip_aabb:?} leaked non-background RGBA {actual:?}"
            );
        }
    }
}

#[test]
fn clip_node_preserves_transformed_target_and_clips_outside_pixels() {
    let _guard = gpu_test_guard();
    let Some(mut renderer) = create_test_renderer() else {
        return;
    };

    let baseline_count = render_baseline_and_verify(&mut renderer, 1);
    let clipped_prims = build_four_quadrants(1, 0);

    let rot90 = Affine2::around(WINDOW_CENTER, Vec2::ONE, FRAC_PI_2, Vec2::ZERO);
    let rot90_transforms = [GpuTransform::IDENTITY, GpuTransform::from_affine(rot90)];
    let rot90_enclosing_clip = [352.0, 32.0, 488.0, 208.0];
    let rot90_pixels = render_and_readback(
        &mut renderer,
        &clipped_prims,
        &rot90_transforms,
        &[GpuClipNode::from_aabb(rot90_enclosing_clip)],
        2,
    );
    for q in QUADRANTS {
        let target = rot90.apply(q.center);
        assert_pixel_at(&rot90_pixels, target, q.rgba, "rot90 enclosing clip");
    }
    let rot90_count = count_non_background_pixels(&rot90_pixels);
    assert!(
        rot90_count.abs_diff(baseline_count) <= AREA_TOLERANCE,
        "rot90 enclosing clip: non-background count {rot90_count} diverged from baseline {baseline_count}"
    );
    assert_outside_clip_is_background(&rot90_pixels, rot90_enclosing_clip, "rot90 enclosing clip");

    let rot90_half_clip = [360.0, 40.0, 420.0, 200.0];
    let rot90_half_pixels = render_and_readback(
        &mut renderer,
        &clipped_prims,
        &rot90_transforms,
        &[GpuClipNode::from_aabb(rot90_half_clip)],
        3,
    );
    assert_pixel_at(
        &rot90_half_pixels,
        rot90.apply(QUADRANTS[2].center),
        COLOR_BLUE,
        "rot90 half clip keeps blue",
    );
    assert_pixel_at(
        &rot90_half_pixels,
        rot90.apply(QUADRANTS[3].center),
        COLOR_YELLOW,
        "rot90 half clip keeps yellow",
    );
    assert_pixel_at(
        &rot90_half_pixels,
        rot90.apply(QUADRANTS[0].center),
        COLOR_BG,
        "rot90 half clip removes red",
    );
    assert_pixel_at(
        &rot90_half_pixels,
        rot90.apply(QUADRANTS[1].center),
        COLOR_BG,
        "rot90 half clip removes green",
    );
    assert_outside_clip_is_background(&rot90_half_pixels, rot90_half_clip, "rot90 half clip");

    let mirror_x = Affine2::around(WINDOW_CENTER, Vec2::new(-1.0, 1.0), 0.0, Vec2::ZERO);
    let mirror_transforms = [GpuTransform::IDENTITY, GpuTransform::from_affine(mirror_x)];
    let mirror_enclosing_clip = [352.0, 72.0, 528.0, 208.0];
    let mirror_pixels = render_and_readback(
        &mut renderer,
        &clipped_prims,
        &mirror_transforms,
        &[GpuClipNode::from_aabb(mirror_enclosing_clip)],
        4,
    );
    for q in QUADRANTS {
        let target = mirror_x.apply(q.center);
        assert_pixel_at(&mirror_pixels, target, q.rgba, "mirror_x enclosing clip");
    }
    let mirror_count = count_non_background_pixels(&mirror_pixels);
    assert!(
        mirror_count.abs_diff(baseline_count) <= AREA_TOLERANCE,
        "mirror_x enclosing clip: non-background count {mirror_count} diverged from baseline {baseline_count}"
    );
    assert_outside_clip_is_background(
        &mirror_pixels,
        mirror_enclosing_clip,
        "mirror_x enclosing clip",
    );

    let mirror_half_clip = [360.0, 80.0, 440.0, 200.0];
    let mirror_half_pixels = render_and_readback(
        &mut renderer,
        &clipped_prims,
        &mirror_transforms,
        &[GpuClipNode::from_aabb(mirror_half_clip)],
        5,
    );
    assert_pixel_at(
        &mirror_half_pixels,
        mirror_x.apply(QUADRANTS[1].center),
        COLOR_GREEN,
        "mirror_x half clip keeps green",
    );
    assert_pixel_at(
        &mirror_half_pixels,
        mirror_x.apply(QUADRANTS[3].center),
        COLOR_YELLOW,
        "mirror_x half clip keeps yellow",
    );
    assert_pixel_at(
        &mirror_half_pixels,
        mirror_x.apply(QUADRANTS[0].center),
        COLOR_BG,
        "mirror_x half clip removes red",
    );
    assert_pixel_at(
        &mirror_half_pixels,
        mirror_x.apply(QUADRANTS[2].center),
        COLOR_BG,
        "mirror_x half clip removes blue",
    );
    assert_outside_clip_is_background(&mirror_half_pixels, mirror_half_clip, "mirror_x half clip");

    renderer.destroy();
}

fn upload_solid_rgba_texture(renderer: &mut Renderer, rgba: [u8; 4]) -> u32 {
    let mut bytes = Vec::with_capacity(4 * 4 * 4);
    for _ in 0..16 {
        bytes.extend_from_slice(&rgba);
    }
    let desc =
        ManagedExternalTextureDesc::new(4, 4, true).with_filter(ExternalTextureFilter::Nearest);
    renderer
        .upload_external_texture(desc, &bytes)
        .expect("upload solid RGBA8 texture failed")
}

fn upload_four_quadrant_texture(renderer: &mut Renderer) -> u32 {
    let mut bytes = Vec::with_capacity(8 * 8 * 4);
    for y in 0..8 {
        for x in 0..8 {
            let color = match (x < 4, y < 4) {
                (true, true) => COLOR_RED,
                (false, true) => COLOR_GREEN,
                (true, false) => COLOR_BLUE,
                (false, false) => COLOR_YELLOW,
            };
            bytes.extend_from_slice(&color);
        }
    }
    let desc =
        ManagedExternalTextureDesc::new(8, 8, true).with_filter(ExternalTextureFilter::Nearest);
    renderer
        .upload_external_texture(desc, &bytes)
        .expect("upload four-quadrant RGBA8 texture failed")
}

#[allow(clippy::too_many_arguments)]
fn no_aa_image_quad(
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    slot: u32,
    transform_idx: u32,
    clip_idx: u32,
    payload_idx: u32,
) -> GpuPrimitiveInstance {
    GpuPrimitiveInstance {
        chunk_id: [0, 0],
        local_pos: [x, y],
        size: [w, h],
        corner_radii: [0; 4],
        border_width: 0,
        shadow_blur: 0,
        transform_idx,
        clip_idx,
        fill_token_or_uv: u32::from(Token::NONE.raw()),
        border_token_or_tex: slot,
        prim_type_and_flags: GpuPrimitiveInstance::pack_type(
            PrimType::Image,
            BlendMode::Normal,
            PrimFlags::with_sub(SubElement::Content, PrimFlags::NO_AA).bits(),
        ),
        z_and_opacity: GpuPrimitiveInstance::pack_z_opacity(1000, 1.0),
        extra_payload_idx: payload_idx,
    }
}

fn transformed_rect_aabb(x: f32, y: f32, w: f32, h: f32, affine: Affine2) -> [f32; 4] {
    let corners = [
        affine.apply(Vec2::new(x, y)),
        affine.apply(Vec2::new(x + w, y)),
        affine.apply(Vec2::new(x + w, y + h)),
        affine.apply(Vec2::new(x, y + h)),
    ];
    let mut min_x = f32::INFINITY;
    let mut min_y = f32::INFINITY;
    let mut max_x = f32::NEG_INFINITY;
    let mut max_y = f32::NEG_INFINITY;
    for c in corners {
        min_x = min_x.min(c.x);
        min_y = min_y.min(c.y);
        max_x = max_x.max(c.x);
        max_y = max_y.max(c.y);
    }
    [min_x, min_y, max_x, max_y]
}

#[test]
fn rotated_no_aa_image_clips_aabb_corners_without_clamp_streaks() {
    let _guard = gpu_test_guard();
    let Some(mut renderer) = create_test_renderer() else {
        return;
    };

    let slot = upload_four_quadrant_texture(&mut renderer);
    let payload = GpuPayload::image_sampled(
        [0.0, 0.0],
        [1.0, 1.0],
        ImageChannelMask::Rgba,
        true,
        ExternalTextureFilter::Nearest,
        false,
    );

    let rect_x = WINDOW_CENTER.x - 80.0;
    let rect_y = WINDOW_CENTER.y - 60.0;
    let rect_w = 160.0;
    let rect_h = 120.0;
    let prim = no_aa_image_quad(rect_x, rect_y, rect_w, rect_h, slot, 1, CLIP_NONE, 0);

    let local_quadrants = [
        (
            "top-left (red)",
            Vec2::new(rect_x + 40.0, rect_y + 30.0),
            COLOR_RED,
        ),
        (
            "top-right (green)",
            Vec2::new(rect_x + 120.0, rect_y + 30.0),
            COLOR_GREEN,
        ),
        (
            "bottom-left (blue)",
            Vec2::new(rect_x + 40.0, rect_y + 90.0),
            COLOR_BLUE,
        ),
        (
            "bottom-right (yellow)",
            Vec2::new(rect_x + 120.0, rect_y + 90.0),
            COLOR_YELLOW,
        ),
    ];

    for (idx, deg) in [30.0_f32, 45.0_f32].iter().enumerate() {
        let affine = Affine2::around(WINDOW_CENTER, Vec2::ONE, deg.to_radians(), Vec2::ZERO);
        let transforms = [GpuTransform::IDENTITY, GpuTransform::from_affine(affine)];
        let pixels = render_and_readback_with_payloads(
            &mut renderer,
            &[prim],
            &transforms,
            &[],
            &[payload],
            (idx + 1) as u64,
        );

        for (q_name, local_pt, expected_rgba) in local_quadrants {
            let screen_pt = affine.apply(local_pt);
            let label = format!("rot {deg} deg NO_AA image {q_name}");
            assert_pixel_at(&pixels, screen_pt, expected_rgba, &label);
        }

        let aabb = transformed_rect_aabb(rect_x, rect_y, rect_w, rect_h, affine);
        let aabb_outer_corners = [
            (
                "AABB top-left corner",
                Vec2::new(aabb[0] + 6.0, aabb[1] + 6.0),
            ),
            (
                "AABB top-right corner",
                Vec2::new(aabb[2] - 6.0, aabb[1] + 6.0),
            ),
            (
                "AABB bottom-left corner",
                Vec2::new(aabb[0] + 6.0, aabb[3] - 6.0),
            ),
            (
                "AABB bottom-right corner",
                Vec2::new(aabb[2] - 6.0, aabb[3] - 6.0),
            ),
        ];
        for (corner_name, pt) in aabb_outer_corners {
            let label = format!("rot {deg} deg NO_AA image {corner_name}");
            assert_pixel_at(&pixels, pt, COLOR_BG, &label);
        }

        let non_bg = count_non_background_pixels(&pixels);
        assert!(
            non_bg.abs_diff(EXPECTED_BLOCK_AREA) <= AREA_TOLERANCE,
            "rot {deg} deg NO_AA image: non-background pixel count {non_bg} diverged from expected {EXPECTED_BLOCK_AREA} (+/-{AREA_TOLERANCE})"
        );
    }

    renderer.destroy();
}

#[test]
fn mirrored_and_rotated_no_aa_image_clips_aabb_corners_and_flips_quadrants() {
    let _guard = gpu_test_guard();
    let Some(mut renderer) = create_test_renderer() else {
        return;
    };

    let slot = upload_four_quadrant_texture(&mut renderer);
    let payload = GpuPayload::image_sampled(
        [0.0, 0.0],
        [1.0, 1.0],
        ImageChannelMask::Rgba,
        true,
        ExternalTextureFilter::Nearest,
        false,
    );

    let rect_x = WINDOW_CENTER.x - 80.0;
    let rect_y = WINDOW_CENTER.y - 60.0;
    let rect_w = 160.0;
    let rect_h = 120.0;
    let prim = no_aa_image_quad(rect_x, rect_y, rect_w, rect_h, slot, 1, CLIP_NONE, 0);

    let local_quadrants = [
        (
            "top-left (red)",
            Vec2::new(rect_x + 40.0, rect_y + 30.0),
            COLOR_RED,
        ),
        (
            "top-right (green)",
            Vec2::new(rect_x + 120.0, rect_y + 30.0),
            COLOR_GREEN,
        ),
        (
            "bottom-left (blue)",
            Vec2::new(rect_x + 40.0, rect_y + 90.0),
            COLOR_BLUE,
        ),
        (
            "bottom-right (yellow)",
            Vec2::new(rect_x + 120.0, rect_y + 90.0),
            COLOR_YELLOW,
        ),
    ];

    let cases = [
        ("mirror_x + rot 35 deg", Vec2::new(-1.0, 1.0), 35.0_f32),
        ("mirror_y + rot 45 deg", Vec2::new(1.0, -1.0), 45.0_f32),
    ];

    for (idx, (case_name, scale, deg)) in cases.iter().enumerate() {
        let affine = Affine2::around(WINDOW_CENTER, *scale, deg.to_radians(), Vec2::ZERO);
        let transforms = [GpuTransform::IDENTITY, GpuTransform::from_affine(affine)];
        let pixels = render_and_readback_with_payloads(
            &mut renderer,
            &[prim],
            &transforms,
            &[],
            &[payload],
            (idx + 1) as u64,
        );

        for (q_name, local_pt, expected_rgba) in local_quadrants {
            let screen_pt = affine.apply(local_pt);
            let label = format!("{case_name} NO_AA image {q_name}");
            assert_pixel_at(&pixels, screen_pt, expected_rgba, &label);
        }

        let aabb = transformed_rect_aabb(rect_x, rect_y, rect_w, rect_h, affine);
        let aabb_outer_corners = [
            (
                "AABB top-left corner",
                Vec2::new(aabb[0] + 6.0, aabb[1] + 6.0),
            ),
            (
                "AABB top-right corner",
                Vec2::new(aabb[2] - 6.0, aabb[1] + 6.0),
            ),
            (
                "AABB bottom-left corner",
                Vec2::new(aabb[0] + 6.0, aabb[3] - 6.0),
            ),
            (
                "AABB bottom-right corner",
                Vec2::new(aabb[2] - 6.0, aabb[3] - 6.0),
            ),
        ];
        for (corner_name, pt) in aabb_outer_corners {
            let label = format!("{case_name} NO_AA image {corner_name}");
            assert_pixel_at(&pixels, pt, COLOR_BG, &label);
        }

        let non_bg = count_non_background_pixels(&pixels);
        assert!(
            non_bg.abs_diff(EXPECTED_BLOCK_AREA) <= AREA_TOLERANCE,
            "{case_name} NO_AA image: non-background pixel count {non_bg} diverged from expected {EXPECTED_BLOCK_AREA} (+/-{AREA_TOLERANCE})"
        );
    }

    renderer.destroy();
}

#[test]
fn adjacent_rotated_no_aa_image_tiles_stitch_seamlessly_without_aabb_overlap() {
    let _guard = gpu_test_guard();
    let Some(mut renderer) = create_test_renderer() else {
        return;
    };

    let red_slot = upload_solid_rgba_texture(&mut renderer, COLOR_RED);
    let green_slot = upload_solid_rgba_texture(&mut renderer, COLOR_GREEN);
    let payload = GpuPayload::image_sampled(
        [0.0, 0.0],
        [1.0, 1.0],
        ImageChannelMask::Rgba,
        true,
        ExternalTextureFilter::Nearest,
        false,
    );

    let tile_w = 100.0;
    let tile_h = 120.0;
    let left_x = WINDOW_CENTER.x - tile_w;
    let right_x = WINDOW_CENTER.x;
    let top_y = WINDOW_CENTER.y - tile_h * 0.5;

    let left_tile = no_aa_image_quad(left_x, top_y, tile_w, tile_h, red_slot, 1, CLIP_NONE, 0);
    let right_tile = no_aa_image_quad(right_x, top_y, tile_w, tile_h, green_slot, 1, CLIP_NONE, 0);

    let affine = Affine2::around(WINDOW_CENTER, Vec2::ONE, 30.0_f32.to_radians(), Vec2::ZERO);
    let transforms = [GpuTransform::IDENTITY, GpuTransform::from_affine(affine)];
    let pixels = render_and_readback_with_payloads(
        &mut renderer,
        &[left_tile, right_tile],
        &transforms,
        &[],
        &[payload],
        1,
    );

    let mut seam_bg_leaks = 0usize;
    for step in 0..=50 {
        let local_y = top_y + 10.0 + (step as f32) * 2.0;
        for dx in [-1.0_f32, 0.0, 1.0] {
            let pt = affine.apply(Vec2::new(WINDOW_CENTER.x + dx, local_y));
            let actual = sample_rgba(&pixels, pt.x.round() as u32, pt.y.round() as u32);
            if rgba_matches(actual, COLOR_BG, CHANNEL_TOLERANCE) {
                seam_bg_leaks += 1;
            }
        }
    }
    assert_eq!(
        seam_bg_leaks, 0,
        "rotated adjacent NO_AA tiles leaked {seam_bg_leaks} background pixels along shared seam"
    );

    let left_inside_samples = [
        (
            "left tile upper near seam",
            Vec2::new(WINDOW_CENTER.x - 12.0, top_y + 12.0),
        ),
        (
            "left tile center",
            Vec2::new(left_x + 50.0, WINDOW_CENTER.y),
        ),
        (
            "left tile lower near seam",
            Vec2::new(WINDOW_CENTER.x - 12.0, top_y + tile_h - 12.0),
        ),
    ];
    for (label, local_pt) in left_inside_samples {
        assert_pixel_at(&pixels, affine.apply(local_pt), COLOR_RED, label);
    }

    let right_inside_samples = [
        (
            "right tile upper near seam",
            Vec2::new(WINDOW_CENTER.x + 12.0, top_y + 12.0),
        ),
        (
            "right tile center",
            Vec2::new(right_x + 50.0, WINDOW_CENTER.y),
        ),
        (
            "right tile lower near seam",
            Vec2::new(WINDOW_CENTER.x + 12.0, top_y + tile_h - 12.0),
        ),
    ];
    for (label, local_pt) in right_inside_samples {
        assert_pixel_at(&pixels, affine.apply(local_pt), COLOR_GREEN, label);
    }

    let combined_aabb = transformed_rect_aabb(left_x, top_y, tile_w * 2.0, tile_h, affine);
    for (corner_name, pt) in [
        (
            "combined AABB top-left",
            Vec2::new(combined_aabb[0] + 6.0, combined_aabb[1] + 6.0),
        ),
        (
            "combined AABB top-right",
            Vec2::new(combined_aabb[2] - 6.0, combined_aabb[1] + 6.0),
        ),
        (
            "combined AABB bottom-left",
            Vec2::new(combined_aabb[0] + 6.0, combined_aabb[3] - 6.0),
        ),
        (
            "combined AABB bottom-right",
            Vec2::new(combined_aabb[2] - 6.0, combined_aabb[3] - 6.0),
        ),
    ] {
        assert_pixel_at(&pixels, pt, COLOR_BG, corner_name);
    }

    let expected_area = (tile_w as usize) * 2 * (tile_h as usize);
    let non_bg = count_non_background_pixels(&pixels);
    assert!(
        non_bg.abs_diff(expected_area) <= AREA_TOLERANCE,
        "adjacent rotated NO_AA tiles: non-background pixel count {non_bg} diverged from expected {expected_area} (+/-{AREA_TOLERANCE})"
    );

    renderer.destroy();
}
