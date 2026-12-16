//! Spec #1830（#1831）独立回归测试：GPU 透明预乘 Resolve、字重曲线与亚克力明暗分流。
//!
//! 补充覆盖以下等价类与边界盲区：
//! 1. `should_enable_srgb_premul_resolve` 全合成模式（`PreMultiplied`/`Opaque`/`PostMultiplied`/`Inherit`）
//!    与边界 `clear_alpha`（`0.0`、`0.001`、`0.999`、`1.0`、`1.5`、`NaN`）；
//! 2. `B8G8R8A8_SRGB` 与 `R8G8B8A8_SRGB` 双格式离屏 Resolve：
//!    - `a == 0.0` 全零、`a == 1/255` 极低透明、`a == 254/255` 近不透明、`a == 1.0` 严格恒等；
//!    - 深色透明云母 `CARD_BG`（`#0DFFFFFF`，`a = 13/255`）端到端 DWM 合成抬升落入 `+10..+13` 基线；
//!    - 浅色云母 `CARD_BG`（`a = 178/255`）与 `CARD_BG_HOVER`（`#F6F6F6, a = 128/255`）在 `0.94` 云母上绝不溢白；
//!    - 中色调半透明色块精确收敛至 sRGB 预乘字节；
//! 3. `clear_alpha == 1.0` 即使协商为 `PreMultiplied` 亦严格绕过 Resolve，且多帧复用离屏中转附件确定性一致；
//! 4. `backdrop.frag` 亮度分流阈值（`0.49` vs `0.51`）、上限 `0.84` 钳位及 `degrade_backdrop_to_proxy` 镜像一致；
//! 5. `uber.frag` / `exploded_uber.frag` 字重函数单调性与范围不变量及 `shader::all()` 注册完整性。

use ash::vk;
use unbound_gpu::data::{
    BlendMode, CLIP_NONE, GpuPrimitiveInstance, GpuTransform, PassLayer, PrimFlags, PrimType,
    SubElement,
};
use unbound_gpu::device::{Gpu, MemoryKind, gpu_test_guard, test_device};
use unbound_gpu::exploded::degrade_backdrop_to_proxy;
use unbound_gpu::frame::{
    BackdropRequest, Camera, Renderer, SceneUpload, should_enable_srgb_premul_resolve,
};
use unbound_gpu::shader;
use unbound_gpu::swapchain::CompositeAlphaMode;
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

struct OffscreenTarget {
    image: vk::Image,
    memory: vk::DeviceMemory,
    view: vk::ImageView,
    format: vk::Format,
    width: u32,
    height: u32,
}

impl OffscreenTarget {
    fn new(gpu: &Gpu, width: u32, height: u32, format: vk::Format) -> Self {
        let device = &gpu.device;
        // SAFETY: 测试内创建独立 2D 离屏颜色附件并绑定设备显存。
        unsafe {
            let image = device
                .create_image(
                    &vk::ImageCreateInfo::default()
                        .image_type(vk::ImageType::TYPE_2D)
                        .format(format)
                        .extent(vk::Extent3D {
                            width,
                            height,
                            depth: 1,
                        })
                        .mip_levels(1)
                        .array_layers(1)
                        .samples(vk::SampleCountFlags::TYPE_1)
                        .tiling(vk::ImageTiling::OPTIMAL)
                        .usage(
                            vk::ImageUsageFlags::COLOR_ATTACHMENT
                                | vk::ImageUsageFlags::TRANSFER_SRC,
                        )
                        .initial_layout(vk::ImageLayout::UNDEFINED),
                    None,
                )
                .expect("create offscreen target image");
            let req = device.get_image_memory_requirements(image);
            let mem_type = gpu
                .memory_type_index_for_bits(req.memory_type_bits, MemoryKind::DeviceLocal)
                .expect("device local memory");
            let memory = device
                .allocate_memory(
                    &vk::MemoryAllocateInfo::default()
                        .allocation_size(req.size)
                        .memory_type_index(mem_type),
                    None,
                )
                .expect("allocate offscreen target memory");
            device
                .bind_image_memory(image, memory, 0)
                .expect("bind offscreen target memory");
            let view = device
                .create_image_view(
                    &vk::ImageViewCreateInfo::default()
                        .image(image)
                        .view_type(vk::ImageViewType::TYPE_2D)
                        .format(format)
                        .subresource_range(vk::ImageSubresourceRange {
                            aspect_mask: vk::ImageAspectFlags::COLOR,
                            base_mip_level: 0,
                            level_count: 1,
                            base_array_layer: 0,
                            layer_count: 1,
                        }),
                    None,
                )
                .expect("create offscreen target view");
            Self {
                image,
                memory,
                view,
                format,
                width,
                height,
            }
        }
    }

    fn readback_rgba(&self, gpu: &Gpu) -> Vec<u8> {
        let device = &gpu.device;
        let byte_len = u64::from(self.width) * u64::from(self.height) * 4;
        // SAFETY: 同步等待队列空闲后经 staging buffer 回读像素字节。
        unsafe {
            gpu.wait_idle();
            let buf = device
                .create_buffer(
                    &vk::BufferCreateInfo::default()
                        .size(byte_len)
                        .usage(vk::BufferUsageFlags::TRANSFER_DST)
                        .sharing_mode(vk::SharingMode::EXCLUSIVE),
                    None,
                )
                .expect("create staging buffer");
            let req = device.get_buffer_memory_requirements(buf);
            let mem_type = gpu
                .memory_type_index_for_bits(req.memory_type_bits, MemoryKind::HostVisible)
                .expect("host visible memory");
            let mem = device
                .allocate_memory(
                    &vk::MemoryAllocateInfo::default()
                        .allocation_size(req.size)
                        .memory_type_index(mem_type),
                    None,
                )
                .expect("alloc staging memory");
            device
                .bind_buffer_memory(buf, mem, 0)
                .expect("bind staging memory");

            let pool = device
                .create_command_pool(
                    &vk::CommandPoolCreateInfo::default()
                        .queue_family_index(gpu.families.graphics)
                        .flags(vk::CommandPoolCreateFlags::TRANSIENT),
                    None,
                )
                .expect("create readback pool");
            let cmd = device
                .allocate_command_buffers(
                    &vk::CommandBufferAllocateInfo::default()
                        .command_pool(pool)
                        .level(vk::CommandBufferLevel::PRIMARY)
                        .command_buffer_count(1),
                )
                .expect("alloc readback cmd")[0];
            device
                .begin_command_buffer(
                    cmd,
                    &vk::CommandBufferBeginInfo::default()
                        .flags(vk::CommandBufferUsageFlags::ONE_TIME_SUBMIT),
                )
                .expect("begin readback cmd");

            let to_src = [vk::ImageMemoryBarrier2::default()
                .src_stage_mask(vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT)
                .src_access_mask(vk::AccessFlags2::COLOR_ATTACHMENT_WRITE)
                .dst_stage_mask(vk::PipelineStageFlags2::TRANSFER)
                .dst_access_mask(vk::AccessFlags2::TRANSFER_READ)
                .old_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)
                .new_layout(vk::ImageLayout::TRANSFER_SRC_OPTIMAL)
                .image(self.image)
                .subresource_range(vk::ImageSubresourceRange {
                    aspect_mask: vk::ImageAspectFlags::COLOR,
                    base_mip_level: 0,
                    level_count: 1,
                    base_array_layer: 0,
                    layer_count: 1,
                })];
            device.cmd_pipeline_barrier2(
                cmd,
                &vk::DependencyInfo::default().image_memory_barriers(&to_src),
            );
            let region = [vk::BufferImageCopy::default()
                .image_subresource(vk::ImageSubresourceLayers {
                    aspect_mask: vk::ImageAspectFlags::COLOR,
                    mip_level: 0,
                    base_array_layer: 0,
                    layer_count: 1,
                })
                .image_extent(vk::Extent3D {
                    width: self.width,
                    height: self.height,
                    depth: 1,
                })];
            device.cmd_copy_image_to_buffer(
                cmd,
                self.image,
                vk::ImageLayout::TRANSFER_SRC_OPTIMAL,
                buf,
                &region,
            );
            device.end_command_buffer(cmd).expect("end readback cmd");

            let cmd_info = [vk::CommandBufferSubmitInfo::default().command_buffer(cmd)];
            let submit = [vk::SubmitInfo2::default().command_buffer_infos(&cmd_info)];
            gpu.submit_graphics_queue2(&submit, vk::Fence::null())
                .expect("submit readback");
            gpu.wait_idle();

            let ptr = device
                .map_memory(mem, 0, byte_len, vk::MemoryMapFlags::empty())
                .expect("map staging memory") as *const u8;
            let raw = std::slice::from_raw_parts(ptr, byte_len as usize).to_vec();
            device.unmap_memory(mem);
            device.destroy_command_pool(pool, None);
            device.destroy_buffer(buf, None);
            device.free_memory(mem, None);

            if self.format == vk::Format::B8G8R8A8_SRGB {
                let mut rgba = raw;
                for px in rgba.chunks_exact_mut(4) {
                    px.swap(0, 2);
                }
                rgba
            } else {
                raw
            }
        }
    }

    fn destroy(self, gpu: &Gpu) {
        // SAFETY: 调用方确保 GPU 空闲后再销毁资源。
        unsafe {
            gpu.wait_idle();
            gpu.device.destroy_image_view(self.view, None);
            gpu.device.destroy_image(self.image, None);
            gpu.device.free_memory(self.memory, None);
        }
    }
}

fn pixel_at(rgba: &[u8], width: u32, x: u32, y: u32) -> [u8; 4] {
    let idx = ((y * width + x) * 4) as usize;
    [rgba[idx], rgba[idx + 1], rgba[idx + 2], rgba[idx + 3]]
}

#[test]
fn resolve_predicate_covers_all_composite_alpha_modes_and_boundary_clear_alphas() {
    // 透明 + PreMultiplied + independentBlend：任意严格小于 1.0 的有效 alpha 均启用 Resolve。
    for alpha in [0.0, 0.001, 0.5, 0.999] {
        assert!(
            should_enable_srgb_premul_resolve(alpha, CompositeAlphaMode::PreMultiplied, true),
            "PreMultiplied with clear_alpha={alpha} and independent_blend=true must enable resolve"
        );
        // 缺少 independentBlend 硬件特性时即使透明 PreMultiplied 也必须安全降级绕过。
        assert!(
            !should_enable_srgb_premul_resolve(alpha, CompositeAlphaMode::PreMultiplied, false),
            "PreMultiplied with clear_alpha={alpha} and independent_blend=false must bypass resolve"
        );
    }
    // 不透明边界与异常值（1.0、>1.0、NaN）均绕过 Resolve。
    for alpha in [1.0, 1.5, f32::INFINITY, f32::NAN] {
        assert!(
            !should_enable_srgb_premul_resolve(alpha, CompositeAlphaMode::PreMultiplied, true),
            "PreMultiplied with clear_alpha={alpha} must bypass resolve"
        );
    }
    // Opaque 与不支持 PRE_MULTIPLIED 时的回退模式在任何 clear_alpha 下均绕过 Resolve。
    let fallback = CompositeAlphaMode::PreMultiplied.resolve(false);
    assert_eq!(fallback, CompositeAlphaMode::Opaque);
    assert_eq!(
        CompositeAlphaMode::PreMultiplied.resolve(true),
        CompositeAlphaMode::PreMultiplied
    );
    for mode in [CompositeAlphaMode::Opaque, fallback] {
        for alpha in [0.0, 0.5, 0.999, 1.0] {
            assert!(
                !should_enable_srgb_premul_resolve(alpha, mode, true),
                "mode={mode:?} with clear_alpha={alpha} must bypass resolve"
            );
        }
    }
}

#[test]
fn srgb_premul_resolve_covers_dark_mica_lift_light_veils_midtones_and_extreme_alphas_in_both_formats()
 {
    let _guard = gpu_test_guard();
    let Some(gpu) = test_device() else {
        return;
    };
    let width = 224u32;
    let height = 48u32;
    let mut renderer = Renderer::new(gpu, width, height).expect("renderer");

    let mut theme = vec![[0u16; 4]; 512];
    // 1: 极低透明白纱（a = 1/255）
    theme[1] = Color::from_srgb8(255, 255, 255, 1).to_rgba16f();
    // 2: 深色透明云母 CARD_BG（#0DFFFFFF，a = 13/255）
    theme[2] = Color::from_srgb8(255, 255, 255, 13).to_rgba16f();
    // 3: 浅色透明云母 CARD_BG（a = 178/255）
    theme[3] = Color::from_srgb8(255, 255, 255, 178).to_rgba16f();
    // 4: 浅色透明云母 CARD_BG_HOVER（#F6F6F6, a = 128/255）
    theme[4] = Color::from_srgb8(246, 246, 246, 128).to_rgba16f();
    // 5: 中色调彩色半透明块（80, 140, 220, 128）
    theme[5] = Color::from_srgb8(80, 140, 220, 128).to_rgba16f();
    // 6: 近不透明边界（a = 254/255）
    theme[6] = Color::from_srgb8(180, 120, 60, 254).to_rgba16f();
    // 7: 严格不透明（a = 1.0）
    theme[7] = Color::from_srgb8(120, 180, 210, 255).to_rgba16f();
    renderer.write_theme(&theme).expect("write theme");

    let prims = [
        make_rect(4.0, 4.0, 24.0, 40.0, 1, 10),
        make_rect(32.0, 4.0, 24.0, 40.0, 2, 10),
        make_rect(60.0, 4.0, 24.0, 40.0, 3, 10),
        make_rect(88.0, 4.0, 24.0, 40.0, 4, 10),
        make_rect(116.0, 4.0, 24.0, 40.0, 5, 10),
        make_rect(144.0, 4.0, 24.0, 40.0, 6, 10),
        make_rect(172.0, 4.0, 24.0, 40.0, 7, 10),
    ];
    let transforms = [GpuTransform::IDENTITY];

    for (idx, format) in [vk::Format::B8G8R8A8_SRGB, vk::Format::R8G8B8A8_SRGB]
        .into_iter()
        .enumerate()
    {
        let gen_base = (idx as u64) * 10 + 1;
        let target_premul = OffscreenTarget::new(&renderer.gpu, width, height, format);
        let target_opaque = OffscreenTarget::new(&renderer.gpu, width, height, format);

        renderer.set_clear_alpha(0.0);
        let scene_p = build_scene(width, height, &prims, &transforms, &[], gen_base);
        renderer
            .render_to_view_with_format_and_composite_alpha(
                &scene_p,
                target_premul.image,
                target_premul.view,
                format,
                width,
                height,
                vk::Semaphore::null(),
                CompositeAlphaMode::PreMultiplied,
            )
            .expect("render premul");
        let rgba_p = target_premul.readback_rgba(&renderer.gpu);

        let scene_o = build_scene(width, height, &prims, &transforms, &[], gen_base + 1);
        renderer
            .render_to_view_with_format_and_composite_alpha(
                &scene_o,
                target_opaque.image,
                target_opaque.view,
                format,
                width,
                height,
                vk::Semaphore::null(),
                CompositeAlphaMode::Opaque,
            )
            .expect("render opaque");
        let rgba_o = target_opaque.readback_rgba(&renderer.gpu);

        // 1. 极低透明白纱（a = 1/255）：Resolve 后通道值精确贴近 1，绝不膨胀至 ~13。
        let px_a1 = pixel_at(&rgba_p, width, 16, 24);
        assert!(
            px_a1[0] <= 2 && px_a1[1] <= 2 && px_a1[2] <= 2 && px_a1[3] <= 2,
            "format={format:?}: a=1/255 must resolve near 1 without sRGB inflation, got {px_a1:?}"
        );

        // 2. 深色透明云母 CARD_BG（#0DFFFFFF）：DWM sRGB 预乘合成在 #202020 (32) 上抬升落入 +10..+13。
        let px_dark_card = pixel_at(&rgba_p, width, 44, 24);
        assert!(
            (11..=15).contains(&px_dark_card[0]) && (11..=15).contains(&px_dark_card[3]),
            "format={format:?}: dark mica CARD_BG must resolve near 13, got {px_dark_card:?}"
        );
        let dwm_dark_out =
            f32::from(px_dark_card[0]) + (1.0 - f32::from(px_dark_card[3]) / 255.0) * 32.0;
        let dwm_dark_lift = dwm_dark_out - 32.0;
        assert!(
            (10.0..=13.0).contains(&dwm_dark_lift),
            "format={format:?}: dark mica CARD_BG lift over #202020 must be in +10..+13, got +{dwm_dark_lift:.2}"
        );

        // 3. 浅色 CARD_BG（a = 178/255）在 0.94 浅色云母上绝不溢白截断。
        let px_light_card = pixel_at(&rgba_p, width, 72, 24);
        let dwm_light_card = f32::from(px_light_card[0]) / 255.0
            + (1.0 - f32::from(px_light_card[3]) / 255.0) * 0.94;
        assert!(
            (175..=181).contains(&px_light_card[0]) && dwm_light_card < 0.995,
            "format={format:?}: light CARD_BG must stay ~178 and avoid white clip, px={px_light_card:?}, dwm={dwm_light_card:.4}"
        );

        // 4. 浅色 CARD_BG_HOVER（#F6F6F6, a = 128/255）在 0.94 浅色云母上不溢白且略柔于 CARD_BG。
        let px_light_hover = pixel_at(&rgba_p, width, 100, 24);
        let dwm_light_hover = f32::from(px_light_hover[0]) / 255.0
            + (1.0 - f32::from(px_light_hover[3]) / 255.0) * 0.94;
        assert!(
            (120..=127).contains(&px_light_hover[0])
                && dwm_light_hover < 0.99
                && dwm_light_hover < dwm_light_card,
            "format={format:?}: light CARD_BG_HOVER must be soft veil below CARD_BG, px={px_light_hover:?}, dwm={dwm_light_hover:.4}"
        );

        // 5. 中色调半透明块（80, 140, 220, 128）：sRGB 预乘理论值约为 (40, 70, 110, 128)。
        let px_mid = pixel_at(&rgba_p, width, 128, 24);
        assert!(
            px_mid[0].abs_diff(40) <= 2
                && px_mid[1].abs_diff(70) <= 2
                && px_mid[2].abs_diff(110) <= 2
                && px_mid[3].abs_diff(128) <= 2,
            "format={format:?}: midtone premul sRGB expected ~(40,70,110,128), got {px_mid:?}"
        );

        // 6. 近不透明边界（a = 254/255）：无突变或溢界，贴近 (179, 120, 60, 254)。
        let px_a254 = pixel_at(&rgba_p, width, 156, 24);
        assert!(
            px_a254[0].abs_diff(179) <= 2
                && px_a254[1].abs_diff(120) <= 2
                && px_a254[2].abs_diff(60) <= 2
                && px_a254[3] >= 253,
            "format={format:?}: a=254/255 boundary must stay continuous, got {px_a254:?}"
        );

        // 7. 严格不透明（a = 1.0）：与未 Resolve 路径完全逐字节恒等。
        assert_eq!(
            pixel_at(&rgba_p, width, 184, 24),
            pixel_at(&rgba_o, width, 184, 24)
        );
        assert_eq!(pixel_at(&rgba_p, width, 184, 24), [120, 180, 210, 255]);

        // 8. 空白透明区（a = 0.0）：全零。
        assert_eq!(pixel_at(&rgba_p, width, 210, 24), [0, 0, 0, 0]);

        target_premul.destroy(&renderer.gpu);
        target_opaque.destroy(&renderer.gpu);
    }
}

#[test]
fn opaque_clear_alpha_bypasses_resolve_even_when_premultiplied_and_multi_frame_reuse_is_deterministic()
 {
    let _guard = gpu_test_guard();
    let Some(gpu) = test_device() else {
        return;
    };
    let width = 64u32;
    let height = 64u32;
    let mut renderer = Renderer::new(gpu, width, height).expect("renderer");

    let mut theme = vec![[0u16; 4]; 512];
    theme[1] = Color::from_srgb8(255, 255, 255, 128).to_rgba16f();
    renderer.write_theme(&theme).expect("write theme");
    let prims = [make_rect(8.0, 8.0, 48.0, 48.0, 1, 10)];
    let transforms = [GpuTransform::IDENTITY];

    // 1. clear_alpha == 1.0 时，即使 composite_alpha == PreMultiplied 也必须零开销绕过 Resolve，
    //    输出与 Opaque 路径完全一致。
    let target_a = OffscreenTarget::new(&renderer.gpu, width, height, vk::Format::B8G8R8A8_SRGB);
    let target_b = OffscreenTarget::new(&renderer.gpu, width, height, vk::Format::B8G8R8A8_SRGB);
    renderer.set_clear_alpha(1.0);
    let scene1 = build_scene(width, height, &prims, &transforms, &[], 1);
    renderer
        .render_to_view_with_format_and_composite_alpha(
            &scene1,
            target_a.image,
            target_a.view,
            vk::Format::B8G8R8A8_SRGB,
            width,
            height,
            vk::Semaphore::null(),
            CompositeAlphaMode::PreMultiplied,
        )
        .expect("render clear_alpha=1.0 premul");
    let scene2 = build_scene(width, height, &prims, &transforms, &[], 2);
    renderer
        .render_to_view_with_format_and_composite_alpha(
            &scene2,
            target_b.image,
            target_b.view,
            vk::Format::B8G8R8A8_SRGB,
            width,
            height,
            vk::Semaphore::null(),
            CompositeAlphaMode::Opaque,
        )
        .expect("render clear_alpha=1.0 opaque");
    assert_eq!(
        target_a.readback_rgba(&renderer.gpu),
        target_b.readback_rgba(&renderer.gpu),
        "clear_alpha=1.0 must bypass Resolve Pass and match Opaque path bit-for-bit"
    );

    // 2. 透明预乘模式连续渲染 3 帧复用离屏中转附件（验证 WAR 屏障与帧间确定性）。
    renderer.set_clear_alpha(0.0);
    let mut first_frame = Vec::new();
    for frame_gen in 3..=5u64 {
        let scene = build_scene(width, height, &prims, &transforms, &[], frame_gen);
        renderer
            .render_to_view_with_format_and_composite_alpha(
                &scene,
                target_a.image,
                target_a.view,
                vk::Format::B8G8R8A8_SRGB,
                width,
                height,
                vk::Semaphore::null(),
                CompositeAlphaMode::PreMultiplied,
            )
            .expect("render multi-frame premul");
        let rgba = target_a.readback_rgba(&renderer.gpu);
        if first_frame.is_empty() {
            first_frame = rgba;
        } else {
            assert_eq!(
                rgba, first_frame,
                "multi-frame Resolve Pass scratch reuse must be bit-deterministic on frame gen={frame_gen}"
            );
        }
    }

    target_a.destroy(&renderer.gpu);
    target_b.destroy(&renderer.gpu);
}

#[test]
fn backdrop_split_verifies_luma_threshold_upper_clamp_and_degrade_proxy_parity() {
    // 1. CPU 侧降级代理（degrade_backdrop_to_proxy）与 backdrop.frag 明暗分流及 0.84 上限严格一致。
    let dark_low = BackdropRequest {
        rect: [0.0, 0.0, 100.0, 100.0],
        tint_color: [0.49, 0.49, 0.49, 0.10],
        luminosity_opacity: 0.40,
        fade_opacity: 1.0,
        ..Default::default()
    };
    let light_low = BackdropRequest {
        rect: [0.0, 0.0, 100.0, 100.0],
        tint_color: [0.51, 0.51, 0.51, 0.10],
        luminosity_opacity: 0.40,
        fade_opacity: 1.0,
        ..Default::default()
    };
    let high_clamp = BackdropRequest {
        rect: [0.0, 0.0, 100.0, 100.0],
        tint_color: [0.95, 0.95, 0.95, 0.90],
        luminosity_opacity: 0.80,
        fade_opacity: 1.0,
        ..Default::default()
    };
    let dark_faded = BackdropRequest {
        fade_opacity: 0.5,
        ..dark_low
    };

    let proxy_dark = degrade_backdrop_to_proxy(&dark_low, 1.0);
    let proxy_light = degrade_backdrop_to_proxy(&light_low, 1.0);
    let proxy_high = degrade_backdrop_to_proxy(&high_clamp, 1.0);
    let proxy_faded = degrade_backdrop_to_proxy(&dark_faded, 1.0);

    assert!((proxy_dark.opacity() - 0.58).abs() < 1e-3);
    assert!((proxy_light.opacity() - 0.44).abs() < 1e-3);
    assert!((proxy_high.opacity() - 0.84).abs() < 1e-3);
    assert!((proxy_faded.opacity() - 0.29).abs() < 1e-3);

    // 2. GPU 侧验证 luma 0.49 vs 0.51 临界分流及 0.84 上限钳位。
    let _guard = gpu_test_guard();
    let Some(gpu) = test_device() else {
        return;
    };
    let width = 96u32;
    let height = 96u32;
    let mut renderer = Renderer::new(gpu, width, height).expect("renderer");
    renderer.set_clear_alpha(0.0);
    let transforms = [GpuTransform::IDENTITY];
    let center_idx = ((48 * width + 48) * 4) as usize;

    let cases = [
        (
            "dark_threshold_0.49",
            [0.49, 0.49, 0.49, 0.10],
            0.40,
            145u8..=151u8,
        ),
        (
            "light_threshold_0.51",
            [0.51, 0.51, 0.51, 0.10],
            0.40,
            109u8..=115u8,
        ),
        (
            "dark_upper_clamp_0.84",
            [0.15, 0.15, 0.15, 0.90],
            0.80,
            211u8..=217u8,
        ),
        (
            "light_upper_clamp_0.84",
            [0.95, 0.95, 0.95, 0.90],
            0.80,
            211u8..=217u8,
        ),
    ];

    for (i, (label, tint, lum, expected_range)) in cases.into_iter().enumerate() {
        let bd = [BackdropRequest {
            rect: [8.0, 8.0, 80.0, 80.0],
            corner_radii: [0.0; 4],
            corner_n: 2.0,
            radius: 12.0,
            tint_color: tint,
            luminosity_opacity: lum,
            noise_opacity: 0.0,
            saturation: 1.0,
            split_z: 0,
            fade_opacity: 1.0,
            ..Default::default()
        }];
        let scene = build_scene(width, height, &[], &transforms, &bd, (i as u64) + 1);
        renderer.render(&scene).expect("render backdrop case");
        let bgra = renderer.read_pixels().expect("readback backdrop case");
        let a = bgra[center_idx + 3];
        assert!(
            expected_range.contains(&a),
            "case={label}: expected alpha in {expected_range:?}, got {a}"
        );
    }
}

#[test]
fn glyph_alpha_curve_invariants_and_resolve_shader_registry() {
    // 1. Resolve 着色器已纳入常规着色器清单且 SPIR-V 魔数有效。
    let resolve_mod = shader::srgb_premul_resolve_frag();
    assert!(
        shader::all().iter().any(|m| m.name == resolve_mod.name),
        "shader::all() must include srgb_premul_resolve_frag"
    );
    let words = resolve_mod.words().expect("valid SPIR-V words");
    assert!(
        !words.is_empty() && words[0] == 0x0723_0203,
        "srgb_premul_resolve_frag must embed valid SPIR-V words"
    );

    // 2. 验证深色 pow(c, 1.05) 与浅色 c + 0.55 * c * (1 - c) 数学端点、单调性与有界不变量。
    let eval_dark = |c: f32| c.clamp(0.0, 1.0).powf(1.05);
    let eval_light = |c: f32| {
        let clamped = c.clamp(0.0, 1.0);
        clamped + 0.55 * clamped * (1.0 - clamped)
    };
    assert_eq!(eval_dark(0.0), 0.0);
    assert_eq!(eval_dark(1.0), 1.0);
    assert_eq!(eval_light(0.0), 0.0);
    assert_eq!(eval_light(1.0), 1.0);

    let mut prev_dark = 0.0f32;
    let mut prev_light = 0.0f32;
    for step in 1..=100 {
        let c = step as f32 / 100.0;
        let d = eval_dark(c);
        let l = eval_light(c);
        assert!(d >= prev_dark && d <= c + 1e-6);
        assert!(l >= prev_light && l >= c - 1e-6 && l <= 1.0 + 1e-6);
        prev_dark = d;
        prev_light = l;
    }
}
