use unbound_gpu::data::{
    BlendMode, CLIP_NONE, GpuPrimitiveInstance, GpuTransform, PassLayer, PrimFlags, PrimType,
    SubElement,
};
use unbound_gpu::device::{gpu_test_guard, test_device};
use unbound_gpu::frame::{BackdropRequest, Camera, Renderer, SceneUpload};
use unbound_math::Color;

fn make_rect(x: f32, y: f32, w: f32, h: f32, token: u32, z: u16) -> GpuPrimitiveInstance {
    GpuPrimitiveInstance {
        chunk_id: [0, 0],
        local_pos: [x, y],
        size: [w, h],
        corner_radii: unbound_math::f16::pack_radii([0.0; 4]),
        border_width: 0,
        shadow_blur: 0,
        transform_idx: 0,
        clip_idx: CLIP_NONE,
        fill_token_or_uv: token,
        border_token_or_tex: token,
        prim_type_and_flags: GpuPrimitiveInstance::pack_type(
            PrimType::RoundedRect,
            BlendMode::Normal,
            PrimFlags::with_sub(SubElement::Background, PrimFlags::EMPTY).bits(),
        ),
        z_and_opacity: GpuPrimitiveInstance::pack_z_opacity(z, 1.0),
        extra_payload_idx: 0,
    }
}

fn build_scene<'a>(
    width: u32,
    height: u32,
    primitives: &'a [GpuPrimitiveInstance],
    transforms: &'a [GpuTransform],
    backdrops: &'a [BackdropRequest],
    generation: u64,
) -> SceneUpload<'a> {
    SceneUpload {
        primitives,
        transforms,
        clips: &[],
        payloads: &[],
        generation,
        camera: Camera::ui((width as f32, height as f32), 1.0),
        key_prefix: (PassLayer::Ui as u64) << 56,
        dirty_ranges: &[],
        aux_changed: false,
        backdrops,
        canvas_camera: None,
        canvas_primitive_count: 0,
    }
}

fn pixel_rgba(pixels: &[u8], width: u32, x: u32, y: u32) -> (u8, u8, u8, u8) {
    let idx = ((y * width + x) * 4) as usize;
    (
        pixels[idx + 2],
        pixels[idx + 1],
        pixels[idx],
        pixels[idx + 3],
    )
}

fn region_luma_stddev(pixels: &[u8], width: u32, rect: (u32, u32, u32, u32)) -> f32 {
    let (x0, y0, x1, y1) = rect;
    let mut sum = 0.0_f64;
    let mut sum_sq = 0.0_f64;
    let mut count = 0.0_f64;
    for y in y0..y1 {
        for x in x0..x1 {
            let (r, g, b, _) = pixel_rgba(pixels, width, x, y);
            let l = 0.299 * f64::from(r) + 0.587 * f64::from(g) + 0.114 * f64::from(b);
            sum += l;
            sum_sq += l * l;
            count += 1.0;
        }
    }
    if count == 0.0 {
        return 0.0;
    }
    let mean = sum / count;
    (sum_sq / count - mean * mean).max(0.0).sqrt() as f32
}

#[test]
fn transparent_clear_alpha_zero_acrylic_erases_sharp_underlying_strokes_and_preserves_corner_aa() {
    let _guard = gpu_test_guard();
    let Some(gpu) = test_device() else {
        return;
    };
    let width = 160u32;
    let height = 160u32;
    let mut renderer = Renderer::new(gpu, width, height).expect("renderer");
    renderer.set_clear_alpha(0.0);

    let mut theme = vec![[0u16; 4]; 512];
    theme[5] = Color::from_srgb8(255, 255, 255, 255).to_rgba16f();
    renderer.write_theme(&theme).expect("write theme");

    let prims = [make_rect(78.0, 16.0, 4.0, 128.0, 5, 10)];
    let transforms = [GpuTransform::IDENTITY];

    let base_scene = build_scene(width, height, &prims, &transforms, &[], 1);
    renderer.render(&base_scene).expect("baseline render");
    let baseline = renderer.read_pixels().expect("baseline readback");
    assert_eq!(pixel_rgba(&baseline, width, 79, 80), (255, 255, 255, 255));
    assert_eq!(pixel_rgba(&baseline, width, 86, 80), (0, 0, 0, 0));

    let backdrops = [BackdropRequest {
        rect: [24.0, 24.0, 112.0, 112.0],
        radius: 24.0,
        corner_radii: [20.0; 4],
        layer_key_prefix: (PassLayer::Overlay as u64) << 56,
        split_z: 100,
        tint_color: [0.16, 0.16, 0.18, 0.28],
        luminosity_opacity: 0.72,
        noise_opacity: 0.0,
        saturation: 1.0,
        corner_n: unbound_math::corner::CORNER_N_ROUND,
        fade_opacity: 1.0,
    }];
    let overlay_scene = build_scene(width, height, &prims, &transforms, &backdrops, 2);
    renderer.render(&overlay_scene).expect("overlay render");
    let pixels = renderer.read_pixels().expect("overlay readback");

    let on_stroke = pixel_rgba(&pixels, width, 79, 80);
    let near_stroke = pixel_rgba(&pixels, width, 86, 80);
    let r_jump = on_stroke.0.abs_diff(near_stroke.0);
    let g_jump = on_stroke.1.abs_diff(near_stroke.1);
    let b_jump = on_stroke.2.abs_diff(near_stroke.2);
    assert!(
        r_jump <= 16 && g_jump <= 16 && b_jump <= 16,
        "sharp underlying stroke leaked through acrylic overlay: on_stroke={on_stroke:?}, near_stroke={near_stroke:?}"
    );

    let far_interior = pixel_rgba(&pixels, width, 48, 80);
    assert!(
        far_interior.3 >= 100 && far_interior.3 <= 225,
        "expected translucent premultiplied alpha over transparent clear_alpha=0, got {far_interior:?}"
    );

    let outside_corner = pixel_rgba(&pixels, width, 26, 26);
    assert_eq!(
        outside_corner,
        (0, 0, 0, 0),
        "pixel outside rounded corner must remain transparent"
    );

    let mut prev_alpha = 0u8;
    let mut intermediate_aa_count = 0usize;
    for x in 24..=44u32 {
        let p = pixel_rgba(&pixels, width, x, 27);
        assert!(
            p.3 + 1 >= prev_alpha,
            "corner alpha must increase monotonically across rounded edge: x={x}, prev={prev_alpha}, cur={}",
            p.3
        );
        if p.3 > 0 && p.3 + 4 < far_interior.3 {
            intermediate_aa_count += 1;
        }
        prev_alpha = p.3;
    }
    assert!(
        intermediate_aa_count >= 1,
        "expected smooth anti-aliased transition along rounded corner edge"
    );
    assert!(
        prev_alpha >= far_interior.3.saturating_sub(4),
        "scanline must reach full interior alpha: prev={prev_alpha}, interior={}",
        far_interior.3
    );

    renderer.destroy();
}

#[test]
fn opaque_background_acrylic_preserves_full_alpha_and_blurs_checkerboard() {
    let _guard = gpu_test_guard();
    let Some(gpu) = test_device() else {
        return;
    };
    let width = 256u32;
    let height = 256u32;
    let mut renderer = Renderer::new(gpu, width, height).expect("renderer");

    let mut theme = vec![[0u16; 4]; 512];
    theme[5] = Color::from_srgb8(255, 255, 255, 255).to_rgba16f();
    theme[6] = Color::from_srgb8(0, 0, 0, 255).to_rgba16f();
    renderer.write_theme(&theme).expect("write theme");

    let mut prims = Vec::new();
    for y in 0..32 {
        for x in 0..32 {
            let token = if (x + y) % 2 == 0 { 5 } else { 6 };
            prims.push(make_rect(
                x as f32 * 8.0,
                y as f32 * 8.0,
                8.0,
                8.0,
                token,
                10,
            ));
        }
    }
    let transforms = [GpuTransform::IDENTITY];

    let base_scene = build_scene(width, height, &prims, &transforms, &[], 1);
    renderer.render(&base_scene).expect("baseline render");
    let baseline = renderer.read_pixels().expect("baseline readback");
    let before = region_luma_stddev(&baseline, width, (48, 48, 208, 208));
    assert!(
        before > 100.0,
        "baseline checkerboard must be sharp: {before}"
    );

    let backdrops = [BackdropRequest {
        rect: [32.0, 32.0, 192.0, 192.0],
        radius: 16.0,
        corner_radii: [12.0; 4],
        layer_key_prefix: (PassLayer::Overlay as u64) << 56,
        split_z: 100,
        tint_color: [0.16, 0.16, 0.18, 0.28],
        luminosity_opacity: 0.72,
        noise_opacity: 0.0,
        saturation: 1.0,
        corner_n: unbound_math::corner::CORNER_N_ROUND,
        fade_opacity: 1.0,
    }];
    let overlay_scene = build_scene(width, height, &prims, &transforms, &backdrops, 2);
    renderer.render(&overlay_scene).expect("overlay render");
    let pixels = renderer.read_pixels().expect("overlay readback");

    let after = region_luma_stddev(&pixels, width, (48, 48, 208, 208));
    assert!(
        after <= before * 0.25,
        "acrylic backdrop must smooth underlying checkerboard: before={before}, after={after}"
    );

    for y in 48..208 {
        for x in 48..208 {
            let p = pixel_rgba(&pixels, width, x, y);
            assert_eq!(
                p.3, 255,
                "opaque backdrop interior must preserve alpha=255 at ({x}, {y}), got {p:?}"
            );
        }
    }

    assert_eq!(pixel_rgba(&pixels, width, 4, 4), (255, 255, 255, 255));
    assert_eq!(pixel_rgba(&pixels, width, 12, 4), (0, 0, 0, 255));

    renderer.destroy();
}

#[test]
fn pure_blur_fallback_premultiplied_output_eliminates_sharp_dst_on_transparent_bg() {
    let _guard = gpu_test_guard();
    let Some(gpu) = test_device() else {
        return;
    };
    let width = 128u32;
    let height = 128u32;
    let mut renderer = Renderer::new(gpu, width, height).expect("renderer");
    renderer.set_clear_alpha(0.0);

    let mut theme = vec![[0u16; 4]; 512];
    theme[5] = Color::from_srgb8(255, 255, 255, 255).to_rgba16f();
    renderer.write_theme(&theme).expect("write theme");

    let prims = [make_rect(62.0, 16.0, 4.0, 96.0, 5, 10)];
    let transforms = [GpuTransform::IDENTITY];

    let backdrops = [BackdropRequest {
        rect: [16.0, 16.0, 96.0, 96.0],
        radius: 16.0,
        corner_radii: [12.0; 4],
        layer_key_prefix: (PassLayer::Overlay as u64) << 56,
        split_z: 100,
        tint_color: [0.0; 4],
        luminosity_opacity: 0.0,
        noise_opacity: 0.0,
        saturation: 0.0,
        corner_n: unbound_math::corner::CORNER_N_ROUND,
        fade_opacity: 1.0,
    }];
    let scene = build_scene(width, height, &prims, &transforms, &backdrops, 1);
    renderer.render(&scene).expect("pure blur render");
    let pixels = renderer.read_pixels().expect("pure blur readback");

    let center = pixel_rgba(&pixels, width, 64, 64);
    let adjacent = pixel_rgba(&pixels, width, 70, 64);
    assert!(
        center.3 < 180,
        "pure blur fallback must replace sharp 4px bar instead of leaving alpha=255: center={center:?}"
    );
    assert!(
        center.0.abs_diff(adjacent.0) <= 32,
        "pure blur fallback must not leak sharp bar edge: center={center:?}, adjacent={adjacent:?}"
    );

    renderer.destroy();
}

#[test]
fn fade_opacity_modulates_acrylic_and_pure_blur_smoothly() {
    let _guard = gpu_test_guard();
    let Some(gpu) = test_device() else {
        return;
    };
    let width = 160u32;
    let height = 160u32;
    let mut renderer = Renderer::new(gpu, width, height).expect("renderer");

    let mut theme = vec![[0u16; 4]; 512];
    theme[5] = Color::from_srgb8(255, 255, 255, 255).to_rgba16f();
    theme[6] = Color::from_srgb8(0, 0, 0, 255).to_rgba16f();
    renderer.write_theme(&theme).expect("write theme");

    renderer.set_clear_alpha(0.0);
    let bar = [make_rect(78.0, 16.0, 4.0, 128.0, 5, 10)];
    let transforms = [GpuTransform::IDENTITY];

    let base_scene = build_scene(width, height, &bar, &transforms, &[], 1);
    renderer.render(&base_scene).expect("transparent baseline");
    let baseline = renderer.read_pixels().expect("baseline readback");

    let make_acrylic = |fade_opacity: f32| {
        [BackdropRequest {
            rect: [24.0, 24.0, 112.0, 112.0],
            radius: 20.0,
            corner_radii: [12.0; 4],
            layer_key_prefix: (PassLayer::Overlay as u64) << 56,
            split_z: 100,
            tint_color: [0.16, 0.16, 0.18, 0.28],
            luminosity_opacity: 0.72,
            noise_opacity: 0.0,
            saturation: 1.0,
            corner_n: unbound_math::corner::CORNER_N_ROUND,
            fade_opacity,
        }]
    };

    let zero_bd = make_acrylic(0.0);
    renderer
        .render(&build_scene(width, height, &bar, &transforms, &zero_bd, 2))
        .expect("fade 0.0 render");
    let fade_zero = renderer.read_pixels().expect("fade 0.0 readback");
    assert_eq!(
        fade_zero, baseline,
        "fade_opacity=0.0 must leave underlying framebuffer completely untouched"
    );

    let half_bd = make_acrylic(0.5);
    renderer
        .render(&build_scene(width, height, &bar, &transforms, &half_bd, 3))
        .expect("fade 0.5 render");
    let fade_half = renderer.read_pixels().expect("fade 0.5 readback");

    let full_bd = make_acrylic(1.0);
    renderer
        .render(&build_scene(width, height, &bar, &transforms, &full_bd, 4))
        .expect("fade 1.0 render");
    let fade_full = renderer.read_pixels().expect("fade 1.0 readback");

    let p_half = pixel_rgba(&fade_half, width, 48, 80);
    let p_full = pixel_rgba(&fade_full, width, 48, 80);
    assert!(
        p_half.3 > 0 && p_half.3 < p_full.3,
        "fade_opacity=0.5 alpha must lie strictly between 0 and full acrylic alpha: half={p_half:?}, full={p_full:?}"
    );
    let expected_half_alpha = (f32::from(p_full.3) * 0.5).round() as u8;
    assert!(
        p_half.3.abs_diff(expected_half_alpha) <= 4,
        "fade_opacity=0.5 alpha must be ~50% of full alpha: half={}, expected={expected_half_alpha}",
        p_half.3
    );

    let pure_zero = [BackdropRequest {
        rect: [24.0, 24.0, 112.0, 112.0],
        radius: 16.0,
        corner_radii: [8.0; 4],
        layer_key_prefix: (PassLayer::Overlay as u64) << 56,
        split_z: 100,
        tint_color: [0.0; 4],
        luminosity_opacity: 0.0,
        noise_opacity: 0.0,
        saturation: 0.0,
        corner_n: unbound_math::corner::CORNER_N_ROUND,
        fade_opacity: 0.0,
    }];
    renderer
        .render(&build_scene(
            width,
            height,
            &bar,
            &transforms,
            &pure_zero,
            5,
        ))
        .expect("pure blur fade 0.0 render");
    let pure_zero_px = renderer.read_pixels().expect("pure blur fade 0.0 readback");
    assert_eq!(
        pure_zero_px, baseline,
        "pure blur fallback with fade_opacity=0.0 must preserve baseline pixels"
    );

    renderer.set_clear_alpha(1.0);
    let mut checker = Vec::new();
    for y in 0..20 {
        for x in 0..20 {
            let token = if (x + y) % 2 == 0 { 5 } else { 6 };
            checker.push(make_rect(
                x as f32 * 8.0,
                y as f32 * 8.0,
                8.0,
                8.0,
                token,
                10,
            ));
        }
    }
    renderer
        .render(&build_scene(width, height, &checker, &transforms, &[], 6))
        .expect("opaque baseline");
    let opaque_base = renderer.read_pixels().expect("opaque baseline readback");
    let std_base = region_luma_stddev(&opaque_base, width, (40, 40, 120, 120));

    renderer
        .render(&build_scene(
            width,
            height,
            &checker,
            &transforms,
            &half_bd,
            7,
        ))
        .expect("opaque fade 0.5");
    let opaque_half = renderer.read_pixels().expect("opaque fade 0.5 readback");
    let std_half = region_luma_stddev(&opaque_half, width, (40, 40, 120, 120));

    renderer
        .render(&build_scene(
            width,
            height,
            &checker,
            &transforms,
            &full_bd,
            8,
        ))
        .expect("opaque fade 1.0");
    let opaque_full = renderer.read_pixels().expect("opaque fade 1.0 readback");
    let std_full = region_luma_stddev(&opaque_full, width, (40, 40, 120, 120));

    assert!(
        std_full < std_half && std_half < std_base,
        "opaque fade_opacity=0.5 stddev must sit strictly between full acrylic and sharp base: full={std_full}, half={std_half}, base={std_base}"
    );
    for y in 40..120 {
        for x in 40..120 {
            let p = pixel_rgba(&opaque_half, width, x, y);
            assert_eq!(
                p.3, 255,
                "opaque fade_opacity=0.5 must preserve alpha=255 at ({x}, {y}), got {p:?}"
            );
        }
    }

    renderer.destroy();
}
