//! GPU 局部重绘（Swapchain Damage Ring + `cull.comp` 脏区剔除 + `cmd_clear_attachments` 防重影）
//! 端到端 L3 离屏逐像素一致性与全帧回退守卫回归测试（ADR-0107）。

use std::sync::Arc;

use unbound_gpu::damage::{DamageRect, FullRedrawReason};
use unbound_gpu::data::{
    BlendMode, CLIP_NONE, GpuClipNode, GpuPrimitiveInstance, GpuTransform, PassLayer, PrimFlags,
    PrimType, SubElement,
};
use unbound_gpu::device::{gpu_test_guard, resolve_device_extensions, test_device};
use unbound_gpu::frame::{BackdropRequest, Camera, Renderer, SceneUpload};
use unbound_math::Color;

#[expect(clippy::too_many_arguments)]
fn make_rect(
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    radii: [f32; 4],
    shadow_blur: f32,
    transform_idx: u32,
    clip_idx: u32,
    token: u32,
    z: u16,
    opacity: f32,
) -> GpuPrimitiveInstance {
    GpuPrimitiveInstance {
        chunk_id: [0, 0],
        local_pos: [x, y],
        size: [w, h],
        corner_radii: unbound_math::f16::pack_radii(radii),
        border_width: 0,
        shadow_blur: unbound_math::f32_to_f16(shadow_blur),
        transform_idx,
        clip_idx,
        fill_token_or_uv: token,
        border_token_or_tex: token,
        prim_type_and_flags: GpuPrimitiveInstance::pack_type(
            PrimType::RoundedRect,
            BlendMode::Normal,
            PrimFlags::with_sub(SubElement::Background, PrimFlags::EMPTY).bits(),
        ),
        z_and_opacity: GpuPrimitiveInstance::pack_z_opacity(z, opacity),
        extra_payload_idx: 0,
    }
}

fn make_theme() -> Vec<[u16; 4]> {
    let mut theme = vec![[0u16; 4]; 512];
    // 槽位 1 为阴影颜色契约（SHADOW_TOKEN）。
    theme[1] = Color::from_srgb8(0, 0, 0, 140).to_rgba16f();
    // 槽位 2 为表面背景色（SURFACE）。
    theme[2] = Color::from_srgb8(24, 26, 32, 255).to_rgba16f();
    // 槽位 5..9 为多种测试色（含半透明）。
    theme[5] = Color::from_srgb8(56, 130, 246, 255).to_rgba16f();
    theme[6] = Color::from_srgb8(239, 68, 68, 160).to_rgba16f();
    theme[7] = Color::from_srgb8(34, 197, 94, 180).to_rgba16f();
    theme[8] = Color::from_srgb8(245, 158, 11, 210).to_rgba16f();
    theme[9] = Color::from_srgb8(168, 85, 247, 130).to_rgba16f();
    theme
}

fn diff_pixel_count(a: &[u8], b: &[u8]) -> usize {
    assert_eq!(a.len(), b.len());
    a.chunks_exact(4)
        .zip(b.chunks_exact(4))
        .filter(|(pa, pb)| pa != pb)
        .count()
}

/// 端到端 L3 回归：
/// 1. 连续多帧移动/旋转半透明带阴影与裁剪图元，断言 partial redraw 与 full redraw 输出逐像素等价（0 差异像素）；
/// 2. 断言 `cull.comp` 正确剔除脏区外静态图元（partial 可见图元数严格小于 full）。
#[test]
fn partial_redraw_matches_full_redraw_pixel_for_pixel_and_culls_static_primitives() {
    let _guard = gpu_test_guard();
    let Some(gpu) = test_device() else {
        return;
    };

    let width = 256u32;
    let height = 256u32;
    let gpu = Arc::new(gpu);
    let mut full_renderer = Renderer::new_shared(Arc::clone(&gpu), width, height).expect("full renderer");
    let mut partial_renderer = Renderer::new_shared(gpu, width, height).expect("partial renderer");

    let theme = make_theme();
    full_renderer.write_theme(&theme).expect("write full theme");
    partial_renderer
        .write_theme(&theme)
        .expect("write partial theme");

    // 多个散布在视口四周的静态图元（位于局部动画脏区之外，用于验证 `cull.comp` 脏区剔除）。
    let mut prims = vec![
        make_rect(8.0, 8.0, 48.0, 32.0, [6.0; 4], 0.0, 0, CLIP_NONE, 5, 10, 1.0),
        make_rect(196.0, 8.0, 48.0, 32.0, [6.0; 4], 0.0, 0, CLIP_NONE, 7, 10, 1.0),
        make_rect(8.0, 200.0, 48.0, 40.0, [8.0; 4], 0.0, 0, CLIP_NONE, 8, 10, 1.0),
        make_rect(196.0, 200.0, 48.0, 40.0, [8.0; 4], 0.0, 0, CLIP_NONE, 9, 10, 1.0),
        make_rect(100.0, 8.0, 40.0, 24.0, [4.0; 4], 0.0, 0, CLIP_NONE, 5, 10, 1.0),
        make_rect(100.0, 212.0, 40.0, 24.0, [4.0; 4], 0.0, 0, CLIP_NONE, 7, 10, 1.0),
        // 位于动画区下方的半透明底板（与动画脏区重叠，用于验证局部重绘正确重绘底板且无重影）。
        make_rect(72.0, 72.0, 112.0, 112.0, [10.0; 4], 0.0, 0, CLIP_NONE, 5, 15, 0.55),
    ];

    // 动画图元 1（索引 7）：半透明圆角 + 阴影，随帧平移。
    let anim_shadow_idx = prims.len() as u32;
    prims.push(make_rect(
        96.0,
        96.0,
        28.0,
        28.0,
        [8.0; 4],
        4.0,
        0,
        CLIP_NONE,
        6,
        30,
        0.75,
    ));

    // 动画图元 2（索引 8）：带旋转 Transform 与 ClipNode 裁剪。
    let anim_rot_idx = prims.len() as u32;
    prims.push(make_rect(
        118.0,
        112.0,
        24.0,
        24.0,
        [4.0; 4],
        0.0,
        1,
        0,
        8,
        35,
        0.80,
    ));

    let clips = [GpuClipNode::from_aabb([80.0, 80.0, 176.0, 176.0])];
    let mut transforms = [GpuTransform::IDENTITY, GpuTransform::IDENTITY];
    let camera = Camera::ui((width as f32, height as f32), 1.0);

    // 首帧全量初始化。
    let init_scene = SceneUpload {
        primitives: &prims,
        transforms: &transforms,
        clips: &clips,
        payloads: &[],
        generation: 1,
        camera,
        key_prefix: (PassLayer::Ui as u64) << 56,
        dirty_ranges: &[],
        aux_changed: false,
        backdrops: &[],
        canvas_camera: None,
        canvas_primitive_count: 0,
    };
    full_renderer.render(&init_scene).expect("full init");
    partial_renderer
        .render_with_damage(&init_scene, Some(DamageRect::new(72, 72, 184, 184)))
        .expect("partial init");
    assert!(
        !partial_renderer.last_frame_partial_redraw(),
        "first frame must always fall back to full redraw"
    );
    assert_eq!(
        partial_renderer.last_frame_full_redraw_reason(),
        Some(FullRedrawReason::UnrenderedTarget)
    );

    let full_px0 = full_renderer.read_pixels().expect("readback full 0");
    let partial_px0 = partial_renderer
        .read_pixels()
        .expect("readback partial 0");
    assert_eq!(diff_pixel_count(&full_px0, &partial_px0), 0);

    // 脏区严格覆盖动画图元旧/新位置及阴影 3σ 外扩（96x96 = 14% 视口面积 <= 40%）。
    let damage = DamageRect::new(80, 80, 176, 176);

    for step in 1..=5u32 {
        let dx = (step as f32) * 4.0;
        let dy = (step as f32) * 3.0;
        prims[anim_shadow_idx as usize].local_pos = [96.0 + dx, 96.0 + dy];

        let angle = (step as f32) * 0.35;
        let (s, c) = angle.sin_cos();
        let cx = 130.0_f32;
        let cy = 124.0_f32;
        transforms[1] = GpuTransform {
            linear: [c, s, -s, c],
            translation: [cx - (c * cx - s * cy), cy - (s * cx + c * cy)],
            scale_hint: 1.0,
            flags: 0,
        };

        let dirty_ranges = [(anim_shadow_idx, anim_rot_idx + 1)];
        let scene = SceneUpload {
            primitives: &prims,
            transforms: &transforms,
            clips: &clips,
            payloads: &[],
            generation: 1,
            camera,
            key_prefix: (PassLayer::Ui as u64) << 56,
            dirty_ranges: &dirty_ranges,
            aux_changed: true,
            backdrops: &[],
            canvas_camera: None,
            canvas_primitive_count: 0,
        };

        full_renderer.render(&scene).expect("full step");
        partial_renderer
            .render_with_damage(&scene, Some(damage))
            .expect("partial step");

        assert!(
            partial_renderer.last_frame_partial_redraw(),
            "step {step} should use partial redraw"
        );
        assert_eq!(partial_renderer.last_frame_render_damage(), Some(damage));

        let full_px = full_renderer.read_pixels().expect("readback full");
        let partial_px = partial_renderer
            .read_pixels()
            .expect("readback partial");

        assert_eq!(
            diff_pixel_count(&full_px, &partial_px),
            0,
            "step {step}: partial redraw must be pixel-identical to full redraw"
        );

        // 6 个远端静态图元应被 `cull.comp` 脏区剔除，仅保留与脏区相交的 3 个图元。
        assert!(
            partial_renderer.stats.visible < full_renderer.stats.visible,
            "step {step}: cull.comp should cull static primitives outside damage (partial={}, full={})",
            partial_renderer.stats.visible,
            full_renderer.stats.visible,
        );
    }
}

/// 验证透明底（`clear_alpha = 0.0`）下局部重绘通过 `cmd_clear_attachments` 彻底消除预乘 Alpha 残影。
#[test]
fn partial_redraw_transparent_surface_eliminates_premultiplied_alpha_ghosting() {
    let _guard = gpu_test_guard();
    let Some(gpu) = test_device() else {
        return;
    };

    let width = 160u32;
    let height = 160u32;
    let gpu = Arc::new(gpu);
    let mut full_renderer = Renderer::new_shared(Arc::clone(&gpu), width, height).expect("full renderer");
    let mut partial_renderer = Renderer::new_shared(gpu, width, height).expect("partial renderer");
    full_renderer.set_clear_alpha(0.0);
    partial_renderer.set_clear_alpha(0.0);

    let theme = make_theme();
    full_renderer.write_theme(&theme).expect("write full theme");
    partial_renderer
        .write_theme(&theme)
        .expect("write partial theme");

    let transforms = [GpuTransform::IDENTITY];
    let camera = Camera::ui((width as f32, height as f32), 1.0);
    let mut prims = vec![
        make_rect(8.0, 8.0, 32.0, 32.0, [4.0; 4], 0.0, 0, CLIP_NONE, 5, 10, 0.7),
        make_rect(60.0, 60.0, 24.0, 24.0, [6.0; 4], 3.0, 0, CLIP_NONE, 6, 20, 0.5),
    ];

    let init = SceneUpload {
        primitives: &prims,
        transforms: &transforms,
        clips: &[],
        payloads: &[],
        generation: 1,
        camera,
        key_prefix: (PassLayer::Ui as u64) << 56,
        dirty_ranges: &[],
        aux_changed: false,
        backdrops: &[],
        canvas_camera: None,
        canvas_primitive_count: 0,
    };
    full_renderer.render(&init).expect("full init");
    partial_renderer
        .render_with_damage(&init, None)
        .expect("partial init");

    // 将半透明带阴影图元从 (60, 60) 移至 (76, 72)，旧位置必须清回 RGBA(0,0,0,0) 无残影。
    prims[1].local_pos = [76.0, 72.0];
    let dirty_ranges = [(1u32, 2u32)];
    let damage = DamageRect::new(48, 48, 114, 110);
    let moved = SceneUpload {
        primitives: &prims,
        transforms: &transforms,
        clips: &[],
        payloads: &[],
        generation: 1,
        camera,
        key_prefix: (PassLayer::Ui as u64) << 56,
        dirty_ranges: &dirty_ranges,
        aux_changed: false,
        backdrops: &[],
        canvas_camera: None,
        canvas_primitive_count: 0,
    };
    full_renderer.render(&moved).expect("full moved");
    partial_renderer
        .render_with_damage(&moved, Some(damage))
        .expect("partial moved");
    assert!(partial_renderer.last_frame_partial_redraw());

    let full_px = full_renderer.read_pixels().expect("readback full");
    let partial_px = partial_renderer
        .read_pixels()
        .expect("readback partial");
    assert_eq!(diff_pixel_count(&full_px, &partial_px), 0);
}

/// 验证 GPU 侧全部全帧安全回退守卫确定性触发，并在条件恢复后无感切回局部重绘。
#[test]
fn gpu_full_redraw_guards_fall_back_deterministically_and_recover() {
    let _guard = gpu_test_guard();
    let Some(gpu) = test_device() else {
        return;
    };

    let width = 200u32;
    let height = 200u32;
    let mut renderer = Renderer::new(gpu, width, height).expect("renderer");
    let mut theme = make_theme();
    renderer.write_theme(&theme).expect("write theme");

    let transforms = [GpuTransform::IDENTITY];
    let prims = [make_rect(
        40.0,
        40.0,
        32.0,
        32.0,
        [4.0; 4],
        0.0,
        0,
        CLIP_NONE,
        5,
        10,
        1.0,
    )];
    let camera = Camera::ui((width as f32, height as f32), 1.0);
    let small_damage = Some(DamageRect::new(36, 36, 76, 76));

    // 1. 首帧必须全帧初始化。
    let scene_gen1 = SceneUpload {
        primitives: &prims,
        transforms: &transforms,
        clips: &[],
        payloads: &[],
        generation: 1,
        camera,
        key_prefix: (PassLayer::Ui as u64) << 56,
        dirty_ranges: &[],
        aux_changed: false,
        backdrops: &[],
        canvas_camera: None,
        canvas_primitive_count: 0,
    };
    renderer
        .render_with_damage(&scene_gen1, small_damage)
        .expect("first frame");
    assert_eq!(
        renderer.last_frame_full_redraw_reason(),
        Some(FullRedrawReason::UnrenderedTarget)
    );

    // 2. 正常增量帧走局部重绘。
    let dirty_ranges = [(0u32, 1u32)];
    let incremental = SceneUpload {
        dirty_ranges: &dirty_ranges,
        ..scene_gen1
    };
    renderer
        .render_with_damage(&incremental, small_damage)
        .expect("incremental");
    assert!(renderer.last_frame_partial_redraw());

    // 3. `SceneDiff::Whole`（generation 递增）回退全帧。
    let whole_scene = SceneUpload {
        generation: 2,
        ..scene_gen1
    };
    renderer
        .render_with_damage(&whole_scene, small_damage)
        .expect("whole");
    assert_eq!(
        renderer.last_frame_full_redraw_reason(),
        Some(FullRedrawReason::SceneDiffWhole)
    );

    // 4. 相机/DPI 变化回退全帧。
    let dpi_changed = SceneUpload {
        generation: 2,
        camera: Camera::ui((width as f32, height as f32), 1.25),
        dirty_ranges: &dirty_ranges,
        ..scene_gen1
    };
    renderer
        .render_with_damage(&dpi_changed, small_damage)
        .expect("dpi changed");
    assert_eq!(
        renderer.last_frame_full_redraw_reason(),
        Some(FullRedrawReason::CameraChanged)
    );

    // 5. 主题变化回退全帧。
    theme[5] = Color::from_srgb8(100, 200, 250, 255).to_rgba16f();
    renderer.write_theme(&theme).expect("theme change");
    renderer
        .render_with_damage(&dpi_changed, small_damage)
        .expect("theme changed");
    assert_eq!(
        renderer.last_frame_full_redraw_reason(),
        Some(FullRedrawReason::ThemeChanged)
    );

    // 6. `BackdropRequest` 活跃回退全帧。
    let backdrops = [BackdropRequest {
        rect: [20.0, 20.0, 80.0, 80.0],
        radius: 12.0,
        corner_radii: [8.0; 4],
        layer_key_prefix: (PassLayer::Overlay as u64) << 56,
        split_z: 0,
        tint_color: [0.1, 0.1, 0.1, 0.4],
        luminosity_opacity: 0.2,
        noise_opacity: 0.02,
        saturation: 1.0,
        corner_n: 2.0,
    }];
    let with_backdrop = SceneUpload {
        backdrops: &backdrops,
        ..dpi_changed
    };
    renderer
        .render_with_damage(&with_backdrop, small_damage)
        .expect("backdrop");
    assert_eq!(
        renderer.last_frame_full_redraw_reason(),
        Some(FullRedrawReason::BackdropActive)
    );

    // 7. 脏区面积 >40% 回退全帧。
    let large_damage = Some(DamageRect::new(0, 0, 140, 140)); // 49% of 200x200
    renderer
        .render_with_damage(&dpi_changed, large_damage)
        .expect("large damage");
    assert_eq!(
        renderer.last_frame_full_redraw_reason(),
        Some(FullRedrawReason::AreaThresholdExceeded)
    );

    // 8. 缩放（resize）后首帧回退全帧。
    renderer.resize(240, 240).expect("resize");
    let resized_scene = SceneUpload {
        camera: Camera::ui((240.0, 240.0), 1.0),
        ..dpi_changed
    };
    renderer
        .render_with_damage(&resized_scene, small_damage)
        .expect("after resize");
    assert_eq!(
        renderer.last_frame_full_redraw_reason(),
        Some(FullRedrawReason::UnrenderedTarget)
    );

    // 9. 下一帧恢复正常局部重绘。
    renderer
        .render_with_damage(&resized_scene, small_damage)
        .expect("recovered partial");
    assert!(renderer.last_frame_partial_redraw());
}

/// 验证可选扩展 `VK_KHR_incremental_present` 在有/无驱动支持时均安全协商（兼容 Lavapipe）。
#[test]
fn incremental_present_extension_is_optional_and_safe_without_driver_support() {
    let requested = vec![
        "VK_KHR_swapchain".to_string(),
        "VK_KHR_incremental_present".to_string(),
    ];
    let with_driver = resolve_device_extensions(
        &requested,
        &[
            "VK_KHR_swapchain".to_string(),
            "VK_KHR_incremental_present".to_string(),
        ],
        &[],
        unbound_gpu::vk::make_api_version(0, 1, 3, 0),
    );
    assert!(with_driver.missing_required.is_empty());
    assert!(
        with_driver
            .enabled
            .iter()
            .any(|e| e == "VK_KHR_incremental_present")
    );

    let without_driver = resolve_device_extensions(
        &requested,
        &["VK_KHR_swapchain".to_string()],
        &[],
        unbound_gpu::vk::make_api_version(0, 1, 3, 0),
    );
    assert!(without_driver.missing_required.is_empty());
    assert!(
        !without_driver
            .enabled
            .iter()
            .any(|e| e == "VK_KHR_incremental_present")
    );
    assert!(
        without_driver
            .skipped
            .iter()
            .any(|s| s.contains("VK_KHR_incremental_present"))
    );
}
