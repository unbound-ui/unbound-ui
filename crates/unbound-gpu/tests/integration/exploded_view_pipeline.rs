use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};

use ash::vk;
use unbound_gpu::ManagedExternalTextureDesc;
use unbound_gpu::custom_pass::{CustomViewportPass, ViewportId, ViewportPassContext};
use unbound_gpu::data::{
    BlendMode, CLIP_NONE, GpuClipNode, GpuPayload, GpuPrimitiveInstance, GpuTransform, PassLayer,
    PrimFlags, PrimType, PushConstants, SubElement, pack_rgba8,
};
use unbound_gpu::device::{gpu_test_guard, test_device};
use unbound_gpu::exploded::{
    EXPLODED_FLAG_BACK_FACE_VIEW, EXPLODED_FLAG_HIDE_SHADOWS, ExplodedStageStyle,
    ExplodedViewConfig, ExplodedWireframeConfig, GpuExplodedViewParams, exploded_orbit_eye,
    exploded_perspective_view_proj, pack_exploded_layer_entry,
};
use unbound_gpu::frame::{BackdropRequest, Camera, Renderer, SceneUpload};
use unbound_math::{Color, Rect};
use unbound_theme::Token;

fn make_direct_rect(
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    rgba: [u8; 4],
    z: u16,
    opacity: f32,
) -> GpuPrimitiveInstance {
    let flags = PrimFlags::with_sub(SubElement::Background, PrimFlags::DIRECT_RGBA_FILL).bits();
    GpuPrimitiveInstance {
        chunk_id: [0, 0],
        local_pos: [x, y],
        size: [w, h],
        corner_radii: unbound_math::f16::pack_radii([0.0; 4]),
        border_width: 0,
        shadow_blur: 0,
        transform_idx: 0,
        clip_idx: CLIP_NONE,
        fill_token_or_uv: pack_rgba8(rgba),
        border_token_or_tex: 0,
        prim_type_and_flags: GpuPrimitiveInstance::pack_type(
            PrimType::RoundedRect,
            BlendMode::Normal,
            flags,
        ),
        z_and_opacity: GpuPrimitiveInstance::pack_z_opacity(z, opacity),
        extra_payload_idx: 0,
    }
}

fn set_test_theme_clear(renderer: &mut Renderer, surface: Color, shadow: Color) {
    let mut theme = vec![[0u16; 4]; 512];
    theme[usize::from(Token::SURFACE.raw())] = surface.to_rgba16f();
    theme[1] = shadow.to_rgba16f();
    renderer.write_theme(&theme).expect("write theme");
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

#[expect(clippy::too_many_arguments)]
fn build_scene<'a>(
    width: u32,
    height: u32,
    primitives: &'a [GpuPrimitiveInstance],
    transforms: &'a [GpuTransform],
    clips: &'a [GpuClipNode],
    payloads: &'a [GpuPayload],
    backdrops: &'a [BackdropRequest],
    generation: u64,
) -> SceneUpload<'a> {
    SceneUpload {
        primitives,
        transforms,
        clips,
        payloads,
        generation,
        camera: Camera::ui((width as f32, height as f32), 1.0),
        key_prefix: (PassLayer::Ui as u64) << 56,
        dirty_ranges: &[],
        aux_changed: true,
        backdrops,
        canvas_camera: None,
        canvas_primitive_count: 0,
    }
}

#[expect(clippy::too_many_arguments)]
fn make_front_or_back_config(
    width: u32,
    height: u32,
    yaw_deg: f32,
    pitch_deg: f32,
    z_spacing: f32,
    target_z: f32,
    distance: f32,
    back_face: bool,
) -> ExplodedViewConfig {
    let fov_y = 35.0_f32.to_radians();
    let target = [width as f32 * 0.5, height as f32 * 0.5, target_z];
    let eye = exploded_orbit_eye(
        target,
        yaw_deg.to_radians(),
        pitch_deg.to_radians(),
        distance,
    );
    let view_proj = exploded_perspective_view_proj(
        eye,
        target,
        fov_y,
        width as f32 / height as f32,
        1.0,
        4000.0,
    );
    ExplodedViewConfig {
        view_proj,
        cam_pos: eye,
        z_spacing,
        flags: if back_face {
            EXPLODED_FLAG_BACK_FACE_VIEW
        } else {
            0
        },
        ..Default::default()
    }
}

#[test]
fn exploded_view_off_is_strictly_zero_overhead_and_exit_releases_buffers() {
    assert_eq!(core::mem::size_of::<GpuPrimitiveInstance>(), 64);
    assert_eq!(core::mem::size_of::<PushConstants>(), 128);
    assert_eq!(core::mem::size_of::<GpuExplodedViewParams>(), 128);

    let _guard = gpu_test_guard();
    let Some(gpu) = test_device() else {
        return;
    };
    let (w, h) = (160u32, 160u32);
    let mut renderer = Renderer::new(gpu, w, h).expect("renderer");
    let prims = [make_direct_rect(
        40.0,
        40.0,
        80.0,
        80.0,
        [220, 60, 40, 255],
        10,
        1.0,
    )];
    let transforms = [GpuTransform::IDENTITY];

    let scene = build_scene(w, h, &prims, &transforms, &[], &[], &[], 1);
    renderer.render(&scene).expect("2d baseline render");
    assert!(
        !renderer.has_exploded_buffers_allocated(),
        "exploded buffers must not be allocated when exploded view is off"
    );
    assert!(
        !renderer.is_exploded_pipelines_compiled(),
        "exploded 3D pipelines must not be compiled when exploded view is off"
    );
    let baseline_2d = renderer.read_pixels().expect("baseline readback");
    let center_2d = pixel_rgba(&baseline_2d, w, 80, 80);
    assert!(
        center_2d.0 > 200 && center_2d.1 < 80,
        "expected red center: {center_2d:?}"
    );

    let cfg = make_front_or_back_config(w, h, 24.0, 18.0, 12.0, 0.0, 320.0, false);
    renderer.set_exploded_view(Some(cfg));
    renderer.render(&scene).expect("exploded render");
    assert!(renderer.has_exploded_buffers_allocated());
    assert!(renderer.is_exploded_pipelines_compiled());

    renderer.set_exploded_view(None);
    assert!(
        !renderer.has_exploded_buffers_allocated(),
        "exiting exploded view must release exploded BDA buffers"
    );
    renderer.render(&scene).expect("2d restored render");
    let restored_2d = renderer.read_pixels().expect("restored readback");
    assert_eq!(
        baseline_2d, restored_2d,
        "2D output after exiting exploded view must match baseline pixel-for-pixel"
    );
}

#[test]
fn exploded_24_layers_front_and_back_painters_order_and_nested_rounded_clip() {
    let _guard = gpu_test_guard();
    let Some(gpu) = test_device() else {
        return;
    };
    let (w, h) = (200u32, 200u32);
    let mut renderer = Renderer::new(gpu, w, h).expect("renderer");
    set_test_theme_clear(
        &mut renderer,
        Color::from_srgb8(18, 20, 24, 255),
        Color::from_srgb8(0, 0, 0, 40),
    );
    let transforms = [GpuTransform::IDENTITY];

    let mut prims = Vec::with_capacity(25);
    let mut layers = Vec::with_capacity(25);

    prims.push(make_direct_rect(
        50.0,
        50.0,
        100.0,
        100.0,
        [230, 30, 30, 255],
        10,
        1.0,
    ));
    layers.push(pack_exploded_layer_entry(0, 0));

    for l in 1u16..23u16 {
        prims.push(make_direct_rect(
            55.0,
            55.0,
            90.0,
            90.0,
            [140, 140, 160, 255],
            10 + l,
            0.03,
        ));
        layers.push(pack_exploded_layer_entry(l, 0));
    }

    prims.push(make_direct_rect(
        50.0,
        50.0,
        100.0,
        100.0,
        [30, 220, 40, 255],
        50,
        1.0,
    ));
    layers.push(pack_exploded_layer_entry(23, 0));

    let mut clipped = make_direct_rect(10.0, 10.0, 80.0, 80.0, [30, 80, 240, 255], 60, 1.0);
    clipped.clip_idx = 0;
    prims.push(clipped);
    layers.push(pack_exploded_layer_entry(23, 0));

    let clips = [GpuClipNode {
        aabb_clip: [20.0, 20.0, 50.0, 50.0],
        rounded_clip_0: [35.0, 35.0, 15.0, 15.0],
        rounded_clip_1: [0.0, 0.0, 1.0e9, 1.0e9],
        radii_0: unbound_math::f16::pack_radii([8.0; 4]),
        radii_1: unbound_math::f16::pack_radii([0.0; 4]),
        corner_n: [2.0, 2.0],
        _pad: [0, 0],
    }];

    let scene = build_scene(w, h, &prims, &transforms, &clips, &[], &[], 1);

    let mut front_cfg = make_front_or_back_config(w, h, 0.0, 0.0, 4.0, 46.0, 380.0, false);
    front_cfg.layer_table = layers.clone();
    renderer.set_exploded_view(Some(front_cfg));
    renderer.render(&scene).expect("front 24-layer render");
    let front_px = renderer.read_pixels().expect("front readback");
    let front_center = pixel_rgba(&front_px, w, 100, 100);
    assert!(
        front_center.1 > 170 && front_center.1 > front_center.0 + 80,
        "front view must render layer 23 (green) on top of 24 layers: {front_center:?}"
    );
    let outside_clip = pixel_rgba(&front_px, w, 12, 12);
    assert!(
        outside_clip.2 < 60,
        "clipped child leaked blue outside rounded clip rect: {outside_clip:?}"
    );

    let mut back_cfg = make_front_or_back_config(w, h, 180.0, 0.0, 4.0, 46.0, 380.0, true);
    back_cfg.layer_table = layers;
    renderer.set_exploded_view(Some(back_cfg));
    renderer.render(&scene).expect("back 24-layer render");
    let back_px = renderer.read_pixels().expect("back readback");
    let back_center = pixel_rgba(&back_px, w, 100, 100);
    assert!(
        back_center.0 > 170 && back_center.0 > back_center.1 + 80,
        "back view must reverse Painter's Order and render layer 0 (red) on top: {back_center:?}"
    );
}

#[test]
fn exploded_split_pass_scissor_isolates_3d_from_2d_overlay() {
    let _guard = gpu_test_guard();
    let Some(gpu) = test_device() else {
        return;
    };
    let (w, h) = (240u32, 160u32);
    let mut renderer = Renderer::new(gpu, w, h).expect("renderer");
    set_test_theme_clear(
        &mut renderer,
        Color::from_srgb8(18, 20, 24, 255),
        Color::from_srgb8(0, 0, 0, 40),
    );
    let transforms = [GpuTransform::IDENTITY];

    let prim_3d = make_direct_rect(10.0, 20.0, 220.0, 120.0, [235, 35, 35, 255], 10, 1.0);
    let prim_2d_overlay = make_direct_rect(170.0, 40.0, 60.0, 80.0, [30, 120, 240, 255], 100, 1.0);
    let prims = [prim_3d, prim_2d_overlay];

    let mut cfg = make_front_or_back_config(w, h, 25.0, 15.0, 12.0, 0.0, 300.0, false);
    cfg.exploded_3d_count = Some(1);
    cfg.host_content_vp = Some([0.0, 0.0, 140.0, 160.0]);
    renderer.set_exploded_view(Some(cfg));

    let scene = build_scene(w, h, &prims, &transforms, &[], &[], &[], 1);
    renderer.render(&scene).expect("split pass render");
    let pixels = renderer.read_pixels().expect("split pass readback");

    let inside_3d = pixel_rgba(&pixels, w, 70, 80);
    assert!(
        inside_3d.0 > 180 && inside_3d.2 < 70,
        "3D content should be visible inside host_content_vp: {inside_3d:?}"
    );

    let gutter = pixel_rgba(&pixels, w, 152, 80);
    assert!(
        gutter.0 < 40 && gutter.1 < 40 && gutter.2 < 45,
        "3D tilted primitive leaked past host_content_vp hardware scissor: {gutter:?}"
    );

    let overlay = pixel_rgba(&pixels, w, 200, 80);
    assert!(
        overlay.2 > 200 && overlay.0 < 60,
        "2D overlay segment should render cleanly on top: {overlay:?}"
    );
}

#[derive(Debug)]
struct DynamicColorViewportPass {
    id: ViewportId,
    mode: Arc<AtomicU8>,
}

impl CustomViewportPass for DynamicColorViewportPass {
    fn viewport_id(&self) -> ViewportId {
        self.id
    }

    fn record_pass(&mut self, ctx: &ViewportPassContext<'_>) {
        let color = if self.mode.load(Ordering::Acquire) == 0 {
            [0.0_f32, 0.9, 0.9, 1.0]
        } else {
            [0.95_f32, 0.1, 0.85, 1.0]
        };
        let clear = vk::ClearAttachment {
            aspect_mask: vk::ImageAspectFlags::COLOR,
            color_attachment: 0,
            clear_value: vk::ClearValue {
                color: vk::ClearColorValue { float32: color },
            },
        };
        let rect = vk::ClearRect {
            rect: vk::Rect2D {
                offset: vk::Offset2D { x: 0, y: 0 },
                extent: vk::Extent2D {
                    width: ctx.extent.0,
                    height: ctx.extent.1,
                },
            },
            base_array_layer: 0,
            layer_count: 1,
        };
        // SAFETY: 位于活跃动态渲染 Pass 内，目标附件 0 有效。
        unsafe {
            ctx.device.cmd_clear_attachments(ctx.cmd, &[clear], &[rect]);
        }
    }
}

#[test]
fn exploded_layer_filter_hide_shadows_backdrop_proxy_and_custom_viewport_freeze() {
    let _guard = gpu_test_guard();
    let Some(gpu) = test_device() else {
        return;
    };
    let (w, h) = (180u32, 180u32);
    let mut renderer = Renderer::new(gpu, w, h).expect("renderer");
    set_test_theme_clear(
        &mut renderer,
        Color::from_srgb8(240, 240, 240, 255),
        Color::from_srgb8(0, 0, 0, 220),
    );
    let transforms = [GpuTransform::IDENTITY];

    let filter_prims = [
        make_direct_rect(40.0, 40.0, 100.0, 100.0, [220, 30, 30, 255], 10, 1.0),
        make_direct_rect(50.0, 50.0, 80.0, 80.0, [30, 200, 40, 255], 20, 1.0),
        make_direct_rect(50.0, 50.0, 80.0, 80.0, [30, 60, 230, 255], 30, 1.0),
    ];
    let filter_layers = vec![
        pack_exploded_layer_entry(0, 0),
        pack_exploded_layer_entry(1, 0),
        pack_exploded_layer_entry(2, 0),
    ];
    let mut cfg = make_front_or_back_config(w, h, 0.0, 0.0, 8.0, 8.0, 320.0, false);
    cfg.layer_table = filter_layers;
    cfg.visible_layer_min = 1;
    cfg.visible_layer_max = 1;
    renderer.set_exploded_view(Some(cfg));
    let scene = build_scene(w, h, &filter_prims, &transforms, &[], &[], &[], 1);
    renderer.render(&scene).expect("layer filter render");
    let px = renderer.read_pixels().expect("layer filter readback");
    let center = pixel_rgba(&px, w, 90, 90);
    assert!(
        center.1 > 170 && center.2 < 80,
        "only layer 1 (green) should be visible when visible_layer=1..=1: {center:?}"
    );
    let l0_only_edge = pixel_rgba(&px, w, 44, 90);
    assert!(
        l0_only_edge.0 > 210 && l0_only_edge.1 > 210 && l0_only_edge.2 > 210,
        "layer 0 (red) outside layer 1 must be culled to light background: {l0_only_edge:?}"
    );

    let mut shadowed = make_direct_rect(60.0, 60.0, 60.0, 60.0, [245, 245, 245, 255], 10, 1.0);
    shadowed.shadow_blur = unbound_math::f16::f32_to_f16(14.0);
    let shadow_prims = [shadowed];
    let shadow_scene = build_scene(w, h, &shadow_prims, &transforms, &[], &[], &[], 2);

    let cfg_with_shadow = make_front_or_back_config(w, h, 0.0, 0.0, 0.0, 0.0, 290.0, false);
    renderer.set_exploded_view(Some(cfg_with_shadow.clone()));
    renderer.render(&shadow_scene).expect("with shadow render");
    let px_with = renderer.read_pixels().expect("with shadow readback");
    let halo_with = pixel_rgba(&px_with, w, 54, 90);

    let mut cfg_no_shadow = cfg_with_shadow;
    cfg_no_shadow.flags |= EXPLODED_FLAG_HIDE_SHADOWS;
    renderer.set_exploded_view(Some(cfg_no_shadow));
    renderer
        .render(&shadow_scene)
        .expect("without shadow render");
    let px_without = renderer.read_pixels().expect("without shadow readback");
    let halo_without = pixel_rgba(&px_without, w, 54, 90);
    assert!(
        halo_without.0 > halo_with.0 + 15,
        "EXPLODED_FLAG_HIDE_SHADOWS must suppress exterior shadow halo: with={halo_with:?}, without={halo_without:?}"
    );

    let bg_prim = make_direct_rect(30.0, 30.0, 120.0, 120.0, [250, 250, 250, 255], 10, 1.0);
    let backdrop = BackdropRequest {
        rect: [50.0, 50.0, 80.0, 80.0],
        radius: 16.0,
        corner_radii: [8.0; 4],
        layer_key_prefix: (PassLayer::Overlay as u64) << 56,
        split_z: 50,
        tint_color: [0.85, 0.15, 0.15, 0.65],
        luminosity_opacity: 0.3,
        noise_opacity: 0.0,
        saturation: 1.0,
        corner_n: unbound_math::corner::CORNER_N_ROUND,
        fade_opacity: 1.0,
    };
    let bd_prims = [bg_prim];
    let bd_list = [backdrop];
    let bd_scene = build_scene(w, h, &bd_prims, &transforms, &[], &[], &bd_list, 3);
    let mut bd_cfg = make_front_or_back_config(w, h, 0.0, 0.0, 10.0, 5.0, 300.0, false);
    bd_cfg.layer_table = vec![pack_exploded_layer_entry(0, 0)];
    bd_cfg.backdrop_layers = vec![1];
    renderer.set_exploded_view(Some(bd_cfg));
    renderer.render(&bd_scene).expect("backdrop proxy render");
    let bd_px = renderer.read_pixels().expect("backdrop proxy readback");
    let bd_center = pixel_rgba(&bd_px, w, 90, 90);
    assert!(
        bd_center.0 > 180 && bd_center.1 < 180 && bd_center.0 > bd_center.1 + 40,
        "backdrop must degrade to translucent reddish 3D proxy over white card: {bd_center:?}"
    );

    let color_mode = Arc::new(AtomicU8::new(0));
    let vp_id = ViewportId::new(1542);
    let vp_slot = renderer
        .register_viewport_pass(Box::new(DynamicColorViewportPass {
            id: vp_id,
            mode: Arc::clone(&color_mode),
        }))
        .expect("register custom viewport");
    renderer
        .sync_viewport_layout(
            vp_id,
            Rect::new(45.0, 45.0, 90.0, 90.0),
            1.0,
            Some((64, 64)),
        )
        .expect("sync viewport layout");
    let payloads = [GpuPayload {
        p0: [0.0, 0.0],
        p1: [1.0, 1.0],
        p2: [0.0, 0.0],
        line_width: 0.0,
        extra: 0,
        flags: 0,
        _reserved: [0; 3],
    }];
    let vp_prim = GpuPrimitiveInstance {
        chunk_id: [0, 0],
        local_pos: [45.0, 45.0],
        size: [90.0, 90.0],
        corner_radii: unbound_math::f16::pack_radii([0.0; 4]),
        border_width: 0,
        shadow_blur: 0,
        transform_idx: 0,
        clip_idx: CLIP_NONE,
        fill_token_or_uv: u32::from(Token::NONE.raw()),
        border_token_or_tex: vp_slot,
        prim_type_and_flags: GpuPrimitiveInstance::pack_type(
            PrimType::Image,
            BlendMode::Normal,
            PrimFlags::with_sub(SubElement::Content, PrimFlags::EMPTY).bits(),
        ),
        z_and_opacity: GpuPrimitiveInstance::pack_z_opacity(10, 1.0),
        extra_payload_idx: 0,
    };
    let vp_prims = [vp_prim];
    let vp_scene = build_scene(w, h, &vp_prims, &transforms, &[], &payloads, &[], 4);

    let mut vp_cfg = make_front_or_back_config(w, h, 15.0, 10.0, 8.0, 0.0, 300.0, false);
    vp_cfg.freeze_custom_viewports = false;
    renderer.set_exploded_view(Some(vp_cfg.clone()));
    renderer.render(&vp_scene).expect("vp live frame 1");
    let vp_px1 = renderer.read_pixels().expect("vp readback 1");
    let c1 = pixel_rgba(&vp_px1, w, 90, 90);
    assert!(
        c1.1 > 180 && c1.2 > 180 && c1.0 < 80,
        "live CustomViewport frame 1 should sample cyan: {c1:?}"
    );

    color_mode.store(1, Ordering::Release);
    vp_cfg.freeze_custom_viewports = true;
    renderer.set_exploded_view(Some(vp_cfg.clone()));
    renderer.render(&vp_scene).expect("vp frozen frame 2");
    let vp_px2 = renderer.read_pixels().expect("vp readback 2");
    let c2 = pixel_rgba(&vp_px2, w, 90, 90);
    assert!(
        c2.1 > 180 && c2.2 > 180 && c2.0 < 80,
        "frozen CustomViewport must retain previous cyan texture: {c2:?}"
    );

    vp_cfg.freeze_custom_viewports = false;
    renderer.set_exploded_view(Some(vp_cfg));
    renderer.render(&vp_scene).expect("vp resumed frame 3");
    let vp_px3 = renderer.read_pixels().expect("vp readback 3");
    let c3 = pixel_rgba(&vp_px3, w, 90, 90);
    assert!(
        c3.0 > 180 && c3.2 > 160 && c3.1 < 90,
        "resumed CustomViewport must update to magenta: {c3:?}"
    );
}

#[test]
fn exploded_semantic_stage_backdrop_and_optional_layer_wireframe() {
    let _guard = gpu_test_guard();
    let Some(gpu) = test_device() else {
        return;
    };
    let (w, h) = (200u32, 160u32);
    let mut renderer = Renderer::new(gpu, w, h).expect("renderer");
    set_test_theme_clear(
        &mut renderer,
        Color::from_srgb8(10, 10, 10, 255),
        Color::from_srgb8(0, 0, 0, 40),
    );
    let transforms = [GpuTransform::IDENTITY];

    let prims = [
        make_direct_rect(60.0, 50.0, 40.0, 40.0, [100, 100, 100, 255], 10, 1.0),
        make_direct_rect(70.0, 60.0, 30.0, 30.0, [130, 130, 130, 255], 20, 1.0),
    ];
    let layers = vec![
        pack_exploded_layer_entry(0, 0),
        pack_exploded_layer_entry(1, 0),
    ];
    let scene = build_scene(w, h, &prims, &transforms, &[], &[], &[], 1);

    for stage_rgba in [[24, 28, 36, 255], [232, 235, 240, 255], [0, 0, 0, 255]] {
        let mut cfg = make_front_or_back_config(w, h, 0.0, 0.0, 10.0, 5.0, 300.0, false);
        cfg.layer_table = layers.clone();
        cfg.host_content_vp = Some([0.0, 0.0, 150.0, 160.0]);
        cfg.stage_style = Some(ExplodedStageStyle {
            fill_rgba: stage_rgba,
            grid_rgba: [0, 0, 0, 0],
            grid_spacing: 24.0,
        });
        renderer.set_exploded_view(Some(cfg));
        renderer.render(&scene).expect("stage theme render");
        let px = renderer.read_pixels().expect("stage readback");
        let stage_px = pixel_rgba(&px, w, 20, 20);
        assert!(
            stage_px.0.abs_diff(stage_rgba[0]) <= 3
                && stage_px.1.abs_diff(stage_rgba[1]) <= 3
                && stage_px.2.abs_diff(stage_rgba[2]) <= 3,
            "stage backdrop must match caller semantic color {stage_rgba:?}, got {stage_px:?}"
        );
    }

    let mut wf_cfg = make_front_or_back_config(w, h, 0.0, 0.0, 0.0, 0.0, 260.0, false);
    wf_cfg.layer_table = layers;
    wf_cfg.host_content_vp = Some([20.0, 20.0, 120.0, 120.0]);
    wf_cfg.stage_style = Some(ExplodedStageStyle {
        fill_rgba: [15, 18, 24, 255],
        grid_rgba: [0, 0, 0, 0],
        grid_spacing: 24.0,
    });
    wf_cfg.wireframe = Some(ExplodedWireframeConfig {
        enabled: true,
        regular_rgba: [40, 200, 240, 255],
        zband_boundary_rgba: [250, 210, 30, 255],
        stroke_width: 3.0,
        zband_boundary_layers: vec![1],
    });
    renderer.set_exploded_view(Some(wf_cfg));
    renderer.render(&scene).expect("wireframe render");
    let wf_px = renderer.read_pixels().expect("wireframe readback");
    let mut found_yellow_wireframe = false;
    for y in 15..145 {
        for x in 15..145 {
            let (r, g, b, _) = pixel_rgba(&wf_px, w, x, y);
            if r > 180 && g > 150 && b < 80 {
                found_yellow_wireframe = true;
                break;
            }
        }
        if found_yellow_wireframe {
            break;
        }
    }
    assert!(
        found_yellow_wireframe,
        "Layer Wireframe with zband_boundary_rgba must render visible boundary frame"
    );
}

#[test]
fn exploded_perspective_textured_quad_has_no_diagonal_crease() {
    let _guard = gpu_test_guard();
    let Some(gpu) = test_device() else {
        return;
    };
    let (w, h) = (200u32, 200u32);
    let mut renderer = Renderer::new(gpu, w, h).expect("renderer");
    set_test_theme_clear(
        &mut renderer,
        Color::from_srgb8(16, 16, 20, 255),
        Color::from_srgb8(0, 0, 0, 40),
    );

    let tex_w = 64u32;
    let tex_h = 64u32;
    let mut tex_bytes = vec![0u8; (tex_w * tex_h * 4) as usize];
    for y in 0..tex_h {
        for x in 0..tex_w {
            let idx = ((y * tex_w + x) * 4) as usize;
            if x < tex_w / 2 {
                tex_bytes[idx..idx + 4].copy_from_slice(&[240, 30, 30, 255]);
            } else {
                tex_bytes[idx..idx + 4].copy_from_slice(&[20, 220, 230, 255]);
            }
        }
    }
    let tex_slot = renderer
        .upload_external_rgba8(
            ManagedExternalTextureDesc::new(tex_w, tex_h, true),
            &tex_bytes,
        )
        .expect("upload stripe texture");

    let transforms = [GpuTransform::IDENTITY];
    let payloads = [GpuPayload {
        p0: [0.0, 0.0],
        p1: [1.0, 1.0],
        p2: [0.0, 0.0],
        line_width: 0.0,
        extra: 0,
        flags: 0,
        _reserved: [0; 3],
    }];
    let prim = GpuPrimitiveInstance {
        chunk_id: [0, 0],
        local_pos: [30.0, 30.0],
        size: [140.0, 140.0],
        corner_radii: unbound_math::f16::pack_radii([0.0; 4]),
        border_width: 0,
        shadow_blur: 0,
        transform_idx: 0,
        clip_idx: CLIP_NONE,
        fill_token_or_uv: u32::from(Token::NONE.raw()),
        border_token_or_tex: tex_slot,
        prim_type_and_flags: GpuPrimitiveInstance::pack_type(
            PrimType::Image,
            BlendMode::Normal,
            PrimFlags::with_sub(SubElement::Content, PrimFlags::EMPTY).bits(),
        ),
        z_and_opacity: GpuPrimitiveInstance::pack_z_opacity(10, 1.0),
        extra_payload_idx: 0,
    };
    let prims = [prim];
    let scene = build_scene(w, h, &prims, &transforms, &[], &payloads, &[], 1);

    let cfg = make_front_or_back_config(w, h, 0.0, 42.0, 0.0, 0.0, 260.0, false);
    renderer.set_exploded_view(Some(cfg));
    renderer
        .render(&scene)
        .expect("tilted textured quad render");
    let px = renderer
        .read_pixels()
        .expect("tilted textured quad readback");

    let mut split_xs = Vec::new();
    for y in (70..=130).step_by(10) {
        let mut found_x = None;
        for x in 50..150 {
            let left = pixel_rgba(&px, w, x, y);
            let right = pixel_rgba(&px, w, x + 1, y);
            if left.0 > 150 && right.2 > 150 {
                found_x = Some(x as i32);
                break;
            }
        }
        if let Some(sx) = found_x {
            split_xs.push((y, sx));
        }
    }
    assert!(
        split_xs.len() >= 5,
        "expected visible red/cyan seam across tilted quad scanlines: {split_xs:?}"
    );
    let min_x = split_xs.iter().map(|&(_, x)| x).min().unwrap_or(0);
    let max_x = split_xs.iter().map(|&(_, x)| x).max().unwrap_or(0);
    assert!(
        max_x - min_x <= 2,
        "perspective texture seam bent diagonally (affine crease detected): {split_xs:?}"
    );
}

#[test]
fn exploded_camera_ui_centers_primitives_without_half_viewport_offset() {
    let _guard = gpu_test_guard();
    let Some(gpu) = test_device() else {
        return;
    };
    let (w, h) = (200u32, 200u32);
    let mut renderer = Renderer::new(gpu, w, h).expect("renderer");
    set_test_theme_clear(
        &mut renderer,
        Color::from_srgb8(16, 18, 22, 255),
        Color::from_srgb8(0, 0, 0, 40),
    );
    let transforms = [GpuTransform::IDENTITY];

    let prims = [
        make_direct_rect(10.0, 10.0, 30.0, 30.0, [30, 220, 60, 255], 10, 1.0),
        make_direct_rect(70.0, 70.0, 60.0, 60.0, [230, 35, 35, 255], 20, 1.0),
        make_direct_rect(160.0, 160.0, 30.0, 30.0, [30, 90, 235, 255], 30, 1.0),
    ];
    let scene = build_scene(w, h, &prims, &transforms, &[], &[], &[], 1);

    let fov_y = 35.0_f32.to_radians();
    let dist_1to1 = (h as f32 * 0.5) / (fov_y * 0.5).tan();
    let cfg = make_front_or_back_config(w, h, 0.0, 0.0, 0.0, 0.0, dist_1to1, false);
    renderer.set_exploded_view(Some(cfg));
    renderer.render(&scene).expect("centered 3d render");
    let px = renderer.read_pixels().expect("centered 3d readback");

    let top_left = pixel_rgba(&px, w, 25, 25);
    assert!(
        top_left.1 > 180 && top_left.0 < 80,
        "top-left marker must remain visible at (25, 25) without off-screen shift: {top_left:?}"
    );
    let center = pixel_rgba(&px, w, 100, 100);
    assert!(
        center.0 > 180 && center.2 < 80,
        "center marker must align at viewport center (100, 100): {center:?}"
    );
    let bottom_right = pixel_rgba(&px, w, 175, 175);
    assert!(
        bottom_right.2 > 180 && bottom_right.0 < 80,
        "bottom-right marker must stay at (175, 175) instead of shifting to center: {bottom_right:?}"
    );
}

#[test]
fn exploded_fractional_dpi_host_scissor_aligns_without_clipping_or_leak() {
    let _guard = gpu_test_guard();
    let Some(gpu) = test_device() else {
        return;
    };
    let dpi_scale = 1.25_f32;
    let (phys_w, phys_h) = (300u32, 200u32);
    let (logical_w, logical_h) = (240.0_f32, 160.0_f32);
    let mut renderer = Renderer::new(gpu, phys_w, phys_h).expect("renderer");
    set_test_theme_clear(
        &mut renderer,
        Color::from_srgb8(18, 20, 24, 255),
        Color::from_srgb8(0, 0, 0, 40),
    );
    let transforms = [GpuTransform::IDENTITY];

    let prim_3d = make_direct_rect(0.0, 20.0, 240.0, 120.0, [235, 35, 35, 255], 10, 1.0);
    let prim_2d = make_direct_rect(176.0, 40.0, 56.0, 80.0, [30, 120, 240, 255], 100, 1.0);
    let prims = [prim_3d, prim_2d];

    let fov_y = 35.0_f32.to_radians();
    let dist_1to1 = (logical_h * 0.5) / (fov_y * 0.5).tan();
    let target = [logical_w * 0.5, logical_h * 0.5, 0.0];
    let eye = exploded_orbit_eye(target, 0.0, 0.0, dist_1to1);
    let view_proj =
        exploded_perspective_view_proj(eye, target, fov_y, logical_w / logical_h, 1.0, 4000.0);
    let cfg = ExplodedViewConfig {
        view_proj,
        cam_pos: eye,
        z_spacing: 0.0,
        exploded_3d_count: Some(1),
        host_content_vp: Some([0.0, 0.0, 140.0, 160.0]),
        ..Default::default()
    };
    renderer.set_exploded_view(Some(cfg));

    let scene = SceneUpload {
        primitives: &prims,
        transforms: &transforms,
        clips: &[],
        payloads: &[],
        generation: 1,
        camera: Camera::ui((phys_w as f32, phys_h as f32), dpi_scale),
        key_prefix: (PassLayer::Ui as u64) << 56,
        dirty_ranges: &[],
        aux_changed: true,
        backdrops: &[],
        canvas_camera: None,
        canvas_primitive_count: 0,
    };
    renderer.render(&scene).expect("high-dpi split pass render");
    let px = renderer.read_pixels().expect("high-dpi readback");

    let near_edge_inside = pixel_rgba(&px, phys_w, 168, 100);
    assert!(
        near_edge_inside.0 > 180 && near_edge_inside.2 < 70,
        "high-DPI host scissor clipped 3D content prematurely before physical x=175: {near_edge_inside:?}"
    );
    let gutter = pixel_rgba(&px, phys_w, 190, 100);
    assert!(
        gutter.0 < 40 && gutter.1 < 40 && gutter.2 < 45,
        "high-DPI 3D primitive leaked past physical scissor x=175: {gutter:?}"
    );
    let overlay = pixel_rgba(&px, phys_w, 255, 100);
    assert!(
        overlay.2 > 190 && overlay.0 < 60,
        "high-DPI 2D overlay did not render cleanly: {overlay:?}"
    );
}
