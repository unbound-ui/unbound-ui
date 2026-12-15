//! 透明预乘窗口 sRGB-Premul Resolve、浅色字重镜像与亚克力明暗分流回归测试（#1831）。
//!
//! 覆盖 4 项核心契约：
//! 1. 条件化启用判定：`clear_alpha < 1.0 && composite_alpha == PreMultiplied` 才启用 Resolve Pass，
//!    不透明窗口及无 `PRE_MULTIPLIED` 支持平台自动零开销绕过；
//! 2. `B8G8R8A8_SRGB` 与回退 `R8G8B8A8_SRGB` 两种格式均正确执行 sRGB 预乘 Resolve：
//!    - `a == 1.0` 像素严格位恒等；
//!    - 浅色白色半透明薄纱在浅色云母底（`0.94`）上 DWM 合成严格不溢出截断为 `#FFFFFF`；
//! 3. `uber.frag` 与 `exploded_uber.frag` 的 `glyph_alpha` 逐行镜像一致：
//!    深色 `light_text` 冻结 `pow(c, 1.05)`，浅底深字 `!light_text` 采用 `c + 0.85 * c * (1.0 - c)`；
//! 4. `backdrop.frag` 按 `luma(tint_srgb) > 0.5` 明暗分流：
//!    深色 `translucent_alpha` 严格锁定 `0.58..0.84`，浅色下限放宽至 `0.44`。

use ash::vk;
use unbound_gpu::data::{
    BlendMode, CLIP_NONE, GpuPrimitiveInstance, GpuTransform, PassLayer, PrimFlags, PrimType,
    SubElement,
};
use unbound_gpu::device::{Gpu, MemoryKind, gpu_test_guard, test_device};
use unbound_gpu::frame::{
    BackdropRequest, Camera, Renderer, SceneUpload, should_enable_srgb_premul_resolve,
};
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

/// 离屏测试颜色目标，用于以任意交换链格式（`B8G8R8A8_SRGB` / `R8G8B8A8_SRGB`）
/// 驱动 `render_to_view_with_format_and_composite_alpha` 并回读精确字节。
struct ExternalTestTarget {
    image: vk::Image,
    memory: vk::DeviceMemory,
    view: vk::ImageView,
    format: vk::Format,
    width: u32,
    height: u32,
}

impl ExternalTestTarget {
    fn new(gpu: &Gpu, width: u32, height: u32, format: vk::Format) -> Self {
        let device = &gpu.device;
        // SAFETY: 仅在测试内创建带 COLOR_ATTACHMENT | TRANSFER_SRC 的 2D 离屏图像。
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
                .expect("create external test image");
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
                .expect("alloc external test image memory");
            device
                .bind_image_memory(image, memory, 0)
                .expect("bind external test image memory");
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
                .expect("create external test image view");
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
        let byte_len = (self.width as u64) * (self.height as u64) * 4;
        // SAFETY: 同步提交单次拷贝命令并等待设备空闲后读取主机可见 staging 缓冲。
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
                .expect("create readback buffer");
            let req = device.get_buffer_memory_requirements(buf);
            let mem_type = gpu
                .memory_type_index_for_bits(req.memory_type_bits, MemoryKind::HostVisible)
                .expect("host readback memory");
            let mem = device
                .allocate_memory(
                    &vk::MemoryAllocateInfo::default()
                        .allocation_size(req.size)
                        .memory_type_index(mem_type),
                    None,
                )
                .expect("alloc readback memory");
            device
                .bind_buffer_memory(buf, mem, 0)
                .expect("bind readback buffer");

            let pool = device
                .create_command_pool(
                    &vk::CommandPoolCreateInfo::default()
                        .queue_family_index(gpu.families.graphics)
                        .flags(vk::CommandPoolCreateFlags::TRANSIENT),
                    None,
                )
                .expect("create readback cmd pool");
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
                .expect("map readback memory") as *const u8;
            let raw = std::slice::from_raw_parts(ptr, byte_len as usize).to_vec();
            device.unmap_memory(mem);
            device.destroy_command_pool(pool, None);
            device.destroy_buffer(buf, None);
            device.free_memory(mem, None);

            // 统一转为 RGBA 字节序，便于同时断言 `B8G8R8A8_SRGB` 与 `R8G8B8A8_SRGB`。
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
        // SAFETY: 调用方确保 GPU 已空闲。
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
fn resolve_predicate_enables_only_for_transparent_premultiplied_windows() {
    assert!(should_enable_srgb_premul_resolve(
        0.0,
        CompositeAlphaMode::PreMultiplied
    ));
    assert!(should_enable_srgb_premul_resolve(
        0.5,
        CompositeAlphaMode::PreMultiplied
    ));
    // 不透明窗口零开销绕过。
    assert!(!should_enable_srgb_premul_resolve(
        1.0,
        CompositeAlphaMode::PreMultiplied
    ));
    // 不支持 PRE_MULTIPLIED 的平台（协商回退至 Opaque）零开销绕过。
    let unsupported = CompositeAlphaMode::PreMultiplied.resolve(false);
    assert_eq!(unsupported, CompositeAlphaMode::Opaque);
    assert!(!should_enable_srgb_premul_resolve(0.0, unsupported));
}

#[test]
fn srgb_premul_resolve_prevents_light_mica_overflow_and_is_identity_for_opaque_pixels_in_both_formats()
 {
    let _guard = gpu_test_guard();
    let Some(gpu) = test_device() else {
        return;
    };
    let width = 96u32;
    let height = 64u32;
    let mut renderer = Renderer::new(gpu, width, height).expect("renderer");

    let mut theme = vec![[0u16; 4]; 512];
    // 令牌 1：模拟浅色云母上的卡片白色半透明薄纱（sRGB #FFFFFF, alpha = 128/255 ≈ 0.502）。
    theme[1] = Color::from_srgb8(255, 255, 255, 128).to_rgba16f();
    // 令牌 2：完全不透明（a == 1.0）的中灰彩色矩形，验证恒等不变量。
    theme[2] = Color::from_srgb8(120, 180, 210, 255).to_rgba16f();
    renderer.write_theme(&theme).expect("write theme");

    let prims = [
        make_rect(4.0, 4.0, 28.0, 56.0, 1, 10),
        make_rect(36.0, 4.0, 28.0, 56.0, 2, 10),
    ];
    let transforms = [GpuTransform::IDENTITY];

    for (idx, format) in [vk::Format::B8G8R8A8_SRGB, vk::Format::R8G8B8A8_SRGB]
        .into_iter()
        .enumerate()
    {
        let gen_base = (idx as u64) * 10 + 1;
        let target_premul = ExternalTestTarget::new(&renderer.gpu, width, height, format);
        let target_opaque = ExternalTestTarget::new(&renderer.gpu, width, height, format);

        renderer.set_clear_alpha(0.0);
        let scene_premul = build_scene(width, height, &prims, &transforms, &[], gen_base);
        renderer
            .render_to_view_with_format_and_composite_alpha(
                &scene_premul,
                target_premul.image,
                target_premul.view,
                format,
                width,
                height,
                vk::Semaphore::null(),
                CompositeAlphaMode::PreMultiplied,
            )
            .expect("render premul");
        let rgba_premul = target_premul.readback_rgba(&renderer.gpu);

        let scene_opaque = build_scene(width, height, &prims, &transforms, &[], gen_base + 1);
        renderer
            .render_to_view_with_format_and_composite_alpha(
                &scene_opaque,
                target_opaque.image,
                target_opaque.view,
                format,
                width,
                height,
                vk::Semaphore::null(),
                CompositeAlphaMode::Opaque,
            )
            .expect("render opaque");
        let rgba_opaque = target_opaque.readback_rgba(&renderer.gpu);

        // 1. 浅色白色半透明薄纱区域（x=18, y=32）：
        // 未 Resolve 的 Opaque 输出经硬件 sRGB 编码膨胀至 ~188，在 0.94 云母上会溢出到 1.205 -> #FFFFFF；
        // Resolve 后应精确落回 sRGB 预乘字节 ~128，在 0.94 云母上合成 ~0.970 < 1.0 绝不截断为纯白。
        let veil_premul = pixel_at(&rgba_premul, width, 18, 32);
        let veil_opaque = pixel_at(&rgba_opaque, width, 18, 32);
        assert!(
            veil_opaque[0] >= 180,
            "format={format:?}: un-resolved hardware sRGB encoding should inflate linear premul white (~188), got {veil_opaque:?}"
        );
        assert!(
            (125..=131).contains(&veil_premul[0])
                && (125..=131).contains(&veil_premul[1])
                && (125..=131).contains(&veil_premul[2])
                && (125..=131).contains(&veil_premul[3]),
            "format={format:?}: resolved white veil must match sRGB-premul ~128, got {veil_premul:?}"
        );
        let dwm_on_light_mica =
            f32::from(veil_premul[0]) / 255.0 + (1.0 - f32::from(veil_premul[3]) / 255.0) * 0.94;
        assert!(
            dwm_on_light_mica < 0.99,
            "format={format:?}: resolved white veil on light Mica (0.94) must not overflow to #FFFFFF, got {dwm_on_light_mica}"
        );

        // 2. 不透明像素区域（x=50, y=32，a == 1.0）：严格位恒等。
        let solid_premul = pixel_at(&rgba_premul, width, 50, 32);
        let solid_opaque = pixel_at(&rgba_opaque, width, 50, 32);
        assert_eq!(
            solid_premul, solid_opaque,
            "format={format:?}: a == 1.0 pixel must be strictly identical across Resolve Pass"
        );
        assert_eq!(solid_premul, [120, 180, 210, 255]);

        // 3. 完全透明背景区域（x=80, y=32，a == 0.0）：保持全零。
        assert_eq!(pixel_at(&rgba_premul, width, 80, 32), [0, 0, 0, 0]);

        target_premul.destroy(&renderer.gpu);
        target_opaque.destroy(&renderer.gpu);
    }
}

#[test]
fn uber_and_exploded_uber_glyph_alpha_are_line_identical_with_dark_frozen_and_light_boosted() {
    let uber = include_str!("../../shaders/uber.frag");
    let exploded = include_str!("../../shaders/exploded_uber.frag");

    fn extract_glyph_alpha(src: &str) -> String {
        let (_, tail) = src
            .split_once("float glyph_alpha(float a, bool light_text)")
            .expect("glyph_alpha function must exist");
        let (body, _) = tail.split_once("\n}\n").expect("glyph_alpha closing brace");
        format!("float glyph_alpha(float a, bool light_text){body}\n}}\n")
    }

    let uber_fn = extract_glyph_alpha(uber);
    let exploded_fn = extract_glyph_alpha(exploded);
    assert_eq!(
        uber_fn, exploded_fn,
        "uber.frag and exploded_uber.frag must have line-for-line identical glyph_alpha"
    );
    assert!(
        uber_fn.contains("return light_text ? pow(c, 1.05) : c + 0.85 * c * (1.0 - c);"),
        "glyph_alpha must freeze dark light_text at pow(c, 1.05) and boost light !light_text to k=0.85"
    );
}

#[test]
fn backdrop_translucent_alpha_splits_by_tint_luma_preserving_dark_floor_and_relaxing_light_floor() {
    let _guard = gpu_test_guard();
    let Some(gpu) = test_device() else {
        return;
    };
    let width = 128u32;
    let height = 128u32;
    let mut renderer = Renderer::new(gpu, width, height).expect("renderer");
    renderer.set_clear_alpha(0.0);

    let transforms = [GpuTransform::IDENTITY];

    // 深色瞬态亚克力（luma(tint_srgb) <= 0.5）：
    // tint_op(0.16) + lum_op(0.52) * 0.25 = 0.29，应严格钳位至深色下限 0.58（~148/255），守住 ADR-0127。
    let dark_bd = [BackdropRequest {
        rect: [16.0, 16.0, 96.0, 96.0],
        corner_radii: [0.0; 4],
        corner_n: 2.0,
        radius: 16.0,
        tint_color: [0.12, 0.12, 0.12, 0.16],
        luminosity_opacity: 0.52,
        noise_opacity: 0.0,
        saturation: 1.0,
        split_z: 0,
        fade_opacity: 1.0,
        ..Default::default()
    }];
    let dark_scene = build_scene(width, height, &[], &transforms, &dark_bd, 1);
    renderer.render(&dark_scene).expect("render dark backdrop");
    let dark_bgra = renderer.read_pixels().expect("readback dark backdrop");
    let dark_idx = ((64 * width + 64) * 4) as usize;
    let dark_alpha = dark_bgra[dark_idx + 3];
    assert!(
        (145..=151).contains(&dark_alpha),
        "dark backdrop translucent_alpha must stay clamped at 0.58 (~148/255), got {dark_alpha}"
    );

    // 浅色瞬态亚克力（luma(tint_srgb) > 0.5）：
    // 相同 tint_op(0.16) + lum_op(0.52) * 0.25 = 0.29，应放宽至浅色下限 0.44（~112/255）。
    let light_bd = [BackdropRequest {
        rect: [16.0, 16.0, 96.0, 96.0],
        corner_radii: [0.0; 4],
        corner_n: 2.0,
        radius: 16.0,
        tint_color: [0.98, 0.98, 0.98, 0.16],
        luminosity_opacity: 0.52,
        noise_opacity: 0.0,
        saturation: 1.0,
        split_z: 0,
        fade_opacity: 1.0,
        ..Default::default()
    }];
    let light_scene = build_scene(width, height, &[], &transforms, &light_bd, 2);
    renderer
        .render(&light_scene)
        .expect("render light backdrop");
    let light_bgra = renderer.read_pixels().expect("readback light backdrop");
    let light_alpha = light_bgra[dark_idx + 3];
    assert!(
        (109..=115).contains(&light_alpha),
        "light backdrop translucent_alpha must relax to 0.44 (~112/255), got {light_alpha}"
    );
    assert!(
        light_alpha + 25 < dark_alpha,
        "light backdrop alpha ({light_alpha}) must be noticeably more translucent than dark ({dark_alpha})"
    );
}
