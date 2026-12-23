//! 透明预乘窗口 sRGB-Premul Resolve、浅色字重镜像与亚克力明暗分流回归测试（#1831）。
//!
//! 覆盖 4 项核心契约：
//! 1. 条件化启用判定：`clear_alpha < 1.0 && composite_alpha == PreMultiplied` 才启用 Resolve Pass，
//!    不透明窗口及无 `PRE_MULTIPLIED` 支持平台自动零开销绕过；
//! 2. `B8G8R8A8_SRGB` 与回退 `R8G8B8A8_SRGB` 两种格式均正确执行 sRGB 预乘 Resolve：
//!    - `a == 1.0` 像素严格位恒等；
//!    - 浅色白色半透明薄纱在浅色云母底（`0.94`）上 DWM 合成严格不溢出截断为 `#FFFFFF`；
//! 3. `uber.frag` 与 `exploded_uber.frag` 的 `glyph_alpha` 逐行镜像一致：
//!    深色 `light_text` 冻结 `pow(c, 1.05)`，浅底深字 `!light_text` 恢复 `#460` 基线 `c + 0.55 * c * (1.0 - c)`；
//! 4. `backdrop.frag` 按 `luma(tint_srgb) > 0.5` 明暗分流：
//!    深色 `translucent_alpha` 校准为 `0.32..0.84`（#2316 / #2317），浅色下限保持 `0.44`。

use ash::vk;
use std::sync::Arc;
use unbound_gpu::atlas::{ATLAS_LAYERS, AtlasKind, AtlasSet, AtlasUpload};
use unbound_gpu::data::{
    BlendMode, CLIP_NONE, GpuPayload, GpuPrimitiveInstance, GpuTransform, PassLayer, PrimFlags,
    PrimType, SubElement,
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

fn build_scene_with_payloads<'a>(
    width: u32,
    height: u32,
    primitives: &'a [GpuPrimitiveInstance],
    transforms: &'a [GpuTransform],
    payloads: &'a [GpuPayload],
    backdrops: &'a [BackdropRequest],
    generation: u64,
) -> SceneUpload<'a> {
    SceneUpload {
        primitives,
        transforms,
        clips: &[],
        payloads,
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

fn build_scene<'a>(
    width: u32,
    height: u32,
    primitives: &'a [GpuPrimitiveInstance],
    transforms: &'a [GpuTransform],
    backdrops: &'a [BackdropRequest],
    generation: u64,
) -> SceneUpload<'a> {
    build_scene_with_payloads(
        width,
        height,
        primitives,
        transforms,
        &[],
        backdrops,
        generation,
    )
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
        CompositeAlphaMode::PreMultiplied,
        true
    ));
    assert!(should_enable_srgb_premul_resolve(
        0.5,
        CompositeAlphaMode::PreMultiplied,
        true
    ));
    // 不透明窗口零开销绕过。
    assert!(!should_enable_srgb_premul_resolve(
        1.0,
        CompositeAlphaMode::PreMultiplied,
        true
    ));
    // 不支持 PRE_MULTIPLIED 的平台（协商回退至 Opaque）零开销绕过。
    let unsupported = CompositeAlphaMode::PreMultiplied.resolve(false);
    assert_eq!(unsupported, CompositeAlphaMode::Opaque);
    assert!(!should_enable_srgb_premul_resolve(0.0, unsupported, true));
    // 设备不支持 independentBlend 时安全降级绕过，避免多附件独立混合状态校验违规。
    assert!(!should_enable_srgb_premul_resolve(
        0.0,
        CompositeAlphaMode::PreMultiplied,
        false
    ));
    assert!(!should_enable_srgb_premul_resolve(
        0.5,
        CompositeAlphaMode::PreMultiplied,
        false
    ));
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
    let uber_common = include_str!("../../shaders/uber_common.slang");
    let uber = include_str!("../../shaders/uber.frag.slang");
    let exploded = include_str!("../../shaders/exploded_uber.frag.slang");

    assert!(
        uber.contains("import uber_common;") && exploded.contains("import uber_common;"),
        "uber.frag.slang and exploded_uber.frag.slang must share uber_common.slang"
    );

    fn extract_glyph_alpha(src: &str) -> String {
        let (_, tail) = src
            .split_once("float glyph_alpha(float a, bool light_text)")
            .expect("glyph_alpha function must exist");
        let (body, _) = tail.split_once("\n}\n").expect("glyph_alpha closing brace");
        format!("float glyph_alpha(float a, bool light_text){body}\n}}\n")
    }

    let shared_fn = extract_glyph_alpha(uber_common);
    assert!(
        shared_fn.contains("return light_text ? pow(c, 1.05) : c + 0.55 * c * (1.0 - c);"),
        "glyph_alpha must freeze dark light_text at pow(c, 1.05) and restore light !light_text baseline k=0.55"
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
    // tint_op(0.16) + lum_op(0.52) * 0.25 = 0.29，应严格钳位至深色下限 0.32（~82/255），守住 ADR-0127（#2316 / #2317 修订）。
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
        (79..=85).contains(&dark_alpha),
        "dark backdrop translucent_alpha must stay clamped at 0.32 (~82/255), got {dark_alpha}"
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
        dark_alpha + 20 < light_alpha,
        "dark backdrop alpha ({dark_alpha}, floor 0.32) must be more translucent than light ({light_alpha}, floor 0.44)"
    );
}

fn make_glyph(
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    color_token: u32,
    payload_idx: u32,
    z: u16,
) -> GpuPrimitiveInstance {
    GpuPrimitiveInstance {
        chunk_id: [0, 0],
        local_pos: [x, y],
        size: [w, h],
        corner_radii: unbound_math::f16::pack_radii([0.0; 4]),
        border_width: 0,
        shadow_blur: 0,
        transform_idx: 0,
        clip_idx: CLIP_NONE,
        fill_token_or_uv: color_token,
        border_token_or_tex: 0,
        prim_type_and_flags: GpuPrimitiveInstance::pack_type(
            PrimType::Glyph,
            BlendMode::Normal,
            PrimFlags::with_sub(SubElement::Content, PrimFlags::EMPTY).bits(),
        ),
        z_and_opacity: GpuPrimitiveInstance::pack_z_opacity(z, 1.0),
        extra_payload_idx: payload_idx,
    }
}

fn linear_to_srgb_scalar(c: f32) -> f32 {
    let c = c.clamp(0.0, 1.0);
    if c <= 0.003_130_8 {
        c * 12.92
    } else {
        1.055 * c.powf(1.0 / 2.4) - 0.055
    }
}

fn srgb_to_linear_scalar(c: f32) -> f32 {
    let c = c.clamp(0.0, 1.0);
    if c <= 0.040_45 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

fn glyph_alpha_baseline(c: f32, light_text: bool) -> f32 {
    let c = c.clamp(0.0, 1.0);
    if light_text {
        c.powf(1.05)
    } else {
        c + 0.55 * c * (1.0 - c)
    }
}

/// 在 R8 图集第 0 页上传若干均匀覆盖率块，返回每个覆盖率对应的 `GpuPayload`（UV 落在块中心，避免双线性采样渗色）。
fn install_coverage_atlas(renderer: &mut Renderer, coverages: &[u8]) -> Vec<GpuPayload> {
    let atlases = Arc::new(AtlasSet::new(&renderer.gpu, ATLAS_LAYERS).expect("atlas set"));
    let tile = 16u32;
    let mut payloads = Vec::with_capacity(coverages.len());
    for (i, &cov_u8) in coverages.iter().enumerate() {
        let x0 = (i as u32) * tile;
        let upload = AtlasUpload {
            kind: AtlasKind::R8,
            layer: 0,
            x: x0,
            y: 0,
            width: tile,
            height: tile,
            data: vec![cov_u8; (tile * tile) as usize],
        };
        atlases
            .upload(&renderer.gpu, &upload)
            .expect("upload r8 coverage tile");
        let inv = 1.0 / (atlases.page_size_or_initial(AtlasKind::R8, 0) as f32);
        let u0 = (x0 as f32 + 4.0) * inv;
        let v0 = 4.0 * inv;
        let u1 = (x0 as f32 + (tile as f32) - 4.0) * inv;
        let v1 = ((tile as f32) - 4.0) * inv;
        payloads.push(GpuPayload {
            p0: [u0, v0],
            p1: [u1, v1],
            p2: [0.0, 0.0],
            line_width: 0.0,
            extra: 0,
            flags: 0,
            _reserved: [0; 3],
        });
    }
    renderer.install_atlases(atlases).expect("install atlases");
    payloads
}

#[test]
fn glyph_weight_mrt_linear_resolve_matches_winui3_reference_across_full_matrix_in_both_formats() {
    let _guard = gpu_test_guard();
    let Some(gpu) = test_device() else {
        return;
    };
    let width = 192u32;
    let height = 96u32;
    let mut renderer = Renderer::new(gpu, width, height).expect("renderer");

    // 覆盖率梯度 c ∈ [0.1, 0.9]（量化至 R8 精确字节，确保参考公式与硬件采样一致）。
    let cov_bytes: [u8; 6] = [26, 51, 77, 128, 179, 230];
    let payloads = install_coverage_atlas(&mut renderer, &cov_bytes);

    let surface_slot = unbound_theme::Token::SURFACE.raw() as usize;
    let transforms = [GpuTransform::IDENTITY];

    struct ThemeCase {
        name: &'static str,
        mica_srgb8: [u8; 3],
        card_srgba8: [u8; 4],
        text_srgb8: [u8; 3],
        light_text: bool,
    }
    let cases = [
        ThemeCase {
            name: "dark",
            mica_srgb8: [0x20, 0x20, 0x20],
            card_srgba8: [255, 255, 255, 13],
            text_srgb8: [255, 255, 255],
            light_text: true,
        },
        ThemeCase {
            name: "light",
            mica_srgb8: [0xF3, 0xF3, 0xF3],
            card_srgba8: [255, 255, 255, 178],
            text_srgb8: [0x1A, 0x1A, 0x1A],
            light_text: false,
        },
    ];

    let mut generation = 100u64;
    for format in [vk::Format::B8G8R8A8_SRGB, vk::Format::R8G8B8A8_SRGB] {
        let target = ExternalTestTarget::new(&renderer.gpu, width, height, format);
        for tc in &cases {
            let mut theme = vec![[0u16; 4]; 512];
            // Token::SURFACE：名义背板参考色（由 Renderer::surface_color 自动传入 Resolve PushConstants）。
            theme[surface_slot] =
                Color::from_srgb8(tc.mica_srgb8[0], tc.mica_srgb8[1], tc.mica_srgb8[2], 255)
                    .to_rgba16f();
            // 令牌 10：半透明 CARD_BG。
            theme[10] = Color::from_srgb8(
                tc.card_srgba8[0],
                tc.card_srgba8[1],
                tc.card_srgba8[2],
                tc.card_srgba8[3],
            )
            .to_rgba16f();
            // 令牌 11：不透明底板（与名义云母同色，a = 1.0）。
            theme[11] =
                Color::from_srgb8(tc.mica_srgb8[0], tc.mica_srgb8[1], tc.mica_srgb8[2], 255)
                    .to_rgba16f();
            // 令牌 12：文字颜色。
            theme[12] =
                Color::from_srgb8(tc.text_srgb8[0], tc.text_srgb8[1], tc.text_srgb8[2], 255)
                    .to_rgba16f();
            renderer.write_theme(&theme).expect("write theme");
            renderer.set_clear_alpha(0.0);

            // 3 行：Row 0 纯云母（dst_a = 0），Row 1 半透明 CARD_BG，Row 2 不透明底板（dst_a = 1.0）。
            // 每行 6 列对应 cov_bytes[0..6]，每格 28x28，另在 Row 1 右侧留一格纯 CARD_BG 用于验证背景基线。
            let mut prims = Vec::new();
            // Row 1 背景卡片：覆盖 y ∈ [32, 60]
            prims.push(make_rect(0.0, 32.0, width as f32, 28.0, 10, 5));
            // Row 2 不透明底板：覆盖 y ∈ [64, 92]
            prims.push(make_rect(0.0, 64.0, width as f32, 28.0, 11, 5));

            for col in 0..cov_bytes.len() {
                let x = (col as f32) * 28.0 + 2.0;
                prims.push(make_glyph(x, 2.0, 24.0, 24.0, 12, col as u32, 10));
                prims.push(make_glyph(x, 34.0, 24.0, 24.0, 12, col as u32, 10));
                prims.push(make_glyph(x, 66.0, 24.0, 24.0, 12, col as u32, 10));
            }

            generation += 1;
            let scene = build_scene_with_payloads(
                width,
                height,
                &prims,
                &transforms,
                &payloads,
                &[],
                generation,
            );
            renderer
                .render_to_view_with_format_and_composite_alpha(
                    &scene,
                    target.image,
                    target.view,
                    format,
                    width,
                    height,
                    vk::Semaphore::null(),
                    CompositeAlphaMode::PreMultiplied,
                )
                .expect("render glyph matrix");
            let rgba = target.readback_rgba(&renderer.gpu);

            let mica_srgb = f32::from(tc.mica_srgb8[0]) / 255.0;
            let mica_lin = srgb_to_linear_scalar(mica_srgb);
            let text_srgb = f32::from(tc.text_srgb8[0]) / 255.0;
            let text_lin = srgb_to_linear_scalar(text_srgb);

            // 验证 Row 1 右侧纯 CARD_BG（w == 0）保持 ADR-0128 sRGB-Premul 零回归。
            let card_px = pixel_at(&rgba, width, 180, 46);
            assert!(
                card_px[0] <= card_px[3] && card_px[1] <= card_px[3] && card_px[2] <= card_px[3],
                "format={format:?} theme={}: pure CARD_BG must stay valid premul, got {card_px:?}",
                tc.name
            );
            let card_bg_dwm =
                f32::from(card_px[0]) / 255.0 + (1.0 - f32::from(card_px[3]) / 255.0) * mica_srgb;
            let expected_card_a = f32::from(tc.card_srgba8[3]) / 255.0;
            let expected_card_dwm = expected_card_a + (1.0 - expected_card_a) * mica_srgb;
            assert!(
                (card_bg_dwm - expected_card_dwm).abs() < 0.015,
                "format={format:?} theme={}: pure CARD_BG DWM regression: got {card_bg_dwm:.4}, expected {expected_card_dwm:.4}",
                tc.name
            );

            // 校验三类表面 × 6 档覆盖率全矩阵（相对 WinUI 3 线性参考归一化墨量误差 < 2%）。
            let card_lin = srgb_to_linear_scalar(card_bg_dwm);
            let rows: [(&str, u32, f32, f32); 3] = [
                ("pure_mica", 14, mica_srgb, mica_lin),
                ("card_bg", 46, card_bg_dwm, card_lin),
                ("opaque_surface", 78, mica_srgb, mica_lin),
            ];
            for (row_name, py, bg_srgb, bg_lin) in rows {
                let denom = (text_srgb - bg_srgb).abs().max(1e-4);
                for (col, &cov_u8) in cov_bytes.iter().enumerate() {
                    let px = pixel_at(&rgba, width, (col as u32) * 28 + 14, py);
                    // 合法预乘不变量：0 <= rgb_sw[i] <= a_sw <= 255。
                    assert!(
                        px[0] <= px[3] && px[1] <= px[3] && px[2] <= px[3],
                        "format={format:?} theme={} row={row_name} cov={cov_u8}: invalid premul {px:?}",
                        tc.name
                    );
                    let dwm_srgb =
                        f32::from(px[0]) / 255.0 + (1.0 - f32::from(px[3]) / 255.0) * mica_srgb;
                    let actual_ink = (dwm_srgb - bg_srgb).abs() / denom;

                    let c = f32::from(cov_u8) / 255.0;
                    let ga = glyph_alpha_baseline(c, tc.light_text);
                    let ref_lin = text_lin * ga + bg_lin * (1.0 - ga);
                    let ref_srgb = linear_to_srgb_scalar(ref_lin);
                    let ref_ink = (ref_srgb - bg_srgb).abs() / denom;

                    let diff = (actual_ink - ref_ink).abs();
                    assert!(
                        diff < 0.02,
                        "format={format:?} theme={} row={row_name} cov={cov_u8} ({c:.2}): ink={actual_ink:.4} vs ref={ref_ink:.4} (diff={diff:.4} >= 0.02, px={px:?})",
                        tc.name
                    );
                }
            }
        }
        target.destroy(&renderer.gpu);
    }
}

#[test]
fn glyph_weight_attenuates_under_overlapping_card_and_acrylic_backdrop() {
    let _guard = gpu_test_guard();
    let Some(gpu) = test_device() else {
        return;
    };
    let width = 128u32;
    let height = 64u32;
    let mut renderer = Renderer::new(gpu, width, height).expect("renderer");
    let payloads = install_coverage_atlas(&mut renderer, &[128]);
    let surface_slot = unbound_theme::Token::SURFACE.raw() as usize;

    let mut theme = vec![[0u16; 4]; 512];
    theme[surface_slot] = Color::from_srgb8(0x20, 0x20, 0x20, 255).to_rgba16f();
    // 令牌 10：半透明深色卡片覆盖层（a = 128/255 ≈ 0.502）。
    theme[10] = Color::from_srgb8(40, 40, 40, 128).to_rgba16f();
    // 令牌 12：白字。
    theme[12] = Color::from_srgb8(255, 255, 255, 255).to_rgba16f();
    renderer.write_theme(&theme).expect("write theme");
    renderer.set_clear_alpha(0.0);

    // 左侧（x ∈ [8, 40]）：底层白字（z=10）被上层半透明卡片（z=20）覆盖，验证 Z 序衰减。
    // 右侧（x ∈ [64, 112]）：底层白字（z=10）被亚克力 BackdropRequest 覆盖，验证 backdrop_erase 清零权重。
    let prims = [
        make_glyph(8.0, 12.0, 32.0, 40.0, 12, 0, 10),
        make_rect(4.0, 8.0, 44.0, 48.0, 10, 20),
        make_glyph(72.0, 12.0, 32.0, 40.0, 12, 0, 10),
    ];
    let backdrops = [BackdropRequest {
        rect: [64.0, 8.0, 48.0, 48.0],
        corner_radii: [0.0; 4],
        corner_n: 2.0,
        radius: 8.0,
        tint_color: [0.12, 0.12, 0.12, 0.25],
        luminosity_opacity: 0.50,
        noise_opacity: 0.0,
        saturation: 1.0,
        split_z: 15,
        fade_opacity: 1.0,
        ..Default::default()
    }];
    let transforms = [GpuTransform::IDENTITY];
    let target = ExternalTestTarget::new(&renderer.gpu, width, height, vk::Format::B8G8R8A8_SRGB);

    let scene = build_scene_with_payloads(
        width,
        height,
        &prims,
        &transforms,
        &payloads,
        &backdrops,
        201,
    );
    renderer
        .render_to_view_with_format_and_composite_alpha(
            &scene,
            target.image,
            target.view,
            vk::Format::B8G8R8A8_SRGB,
            width,
            height,
            vk::Semaphore::null(),
            CompositeAlphaMode::PreMultiplied,
        )
        .expect("render overlapping z-order");
    let rgba = target.readback_rgba(&renderer.gpu);

    // 1. 卡片覆盖区域：有效预乘且无异常亮晕（显著低于纯白字直接输出）。
    let card_over_glyph = pixel_at(&rgba, width, 24, 32);
    assert!(
        card_over_glyph[0] <= card_over_glyph[3]
            && card_over_glyph[1] <= card_over_glyph[3]
            && card_over_glyph[2] <= card_over_glyph[3],
        "card over glyph must stay valid premul, got {card_over_glyph:?}"
    );
    assert!(
        card_over_glyph[3] >= 160 && card_over_glyph[0] < 160,
        "card over glyph should attenuate glyph weight without bright halo, got {card_over_glyph:?}"
    );

    // 2. 亚克力覆盖区域：底层字形权重经 backdrop_erase 清除，输出合法预乘且平滑落在深色亚克力区间。
    let acrylic_over_glyph = pixel_at(&rgba, width, 88, 32);
    assert!(
        acrylic_over_glyph[0] <= acrylic_over_glyph[3]
            && acrylic_over_glyph[1] <= acrylic_over_glyph[3]
            && acrylic_over_glyph[2] <= acrylic_over_glyph[3],
        "acrylic over glyph must stay valid premul, got {acrylic_over_glyph:?}"
    );
    assert!(
        acrylic_over_glyph[3] >= 140 && acrylic_over_glyph[0] < 120,
        "acrylic backdrop_erase must clear underlying glyph_weight without leakage, got {acrylic_over_glyph:?}"
    );

    target.destroy(&renderer.gpu);
}

#[test]
fn high_contrast_extreme_black_and_white_backdrops_avoid_div_zero_and_stay_valid_premul() {
    let _guard = gpu_test_guard();
    let Some(gpu) = test_device() else {
        return;
    };
    let width = 128u32;
    let height = 64u32;
    let mut renderer = Renderer::new(gpu, width, height).expect("renderer");
    let cov_bytes: [u8; 4] = [26, 77, 128, 230];
    let payloads = install_coverage_atlas(&mut renderer, &cov_bytes);
    let surface_slot = unbound_theme::Token::SURFACE.raw() as usize;
    let transforms = [GpuTransform::IDENTITY];
    let target = ExternalTestTarget::new(&renderer.gpu, width, height, vk::Format::B8G8R8A8_SRGB);

    let extremes = [
        ("pure_black", [0u8, 0, 0], [255u8, 255, 255]),
        ("pure_white", [255u8, 255, 255], [0u8, 0, 0]),
    ];
    for (idx, (name, bg, fg)) in extremes.into_iter().enumerate() {
        let mut theme = vec![[0u16; 4]; 512];
        theme[surface_slot] = Color::from_srgb8(bg[0], bg[1], bg[2], 255).to_rgba16f();
        theme[12] = Color::from_srgb8(fg[0], fg[1], fg[2], 255).to_rgba16f();
        renderer.write_theme(&theme).expect("write extreme theme");
        renderer.set_clear_alpha(0.0);

        let prims: Vec<_> = (0..cov_bytes.len())
            .map(|col| {
                make_glyph(
                    (col as f32) * 28.0 + 4.0,
                    12.0,
                    24.0,
                    40.0,
                    12,
                    col as u32,
                    10,
                )
            })
            .collect();
        let scene = build_scene_with_payloads(
            width,
            height,
            &prims,
            &transforms,
            &payloads,
            &[],
            300 + idx as u64,
        );
        renderer
            .render_to_view_with_format_and_composite_alpha(
                &scene,
                target.image,
                target.view,
                vk::Format::B8G8R8A8_SRGB,
                width,
                height,
                vk::Semaphore::null(),
                CompositeAlphaMode::PreMultiplied,
            )
            .expect("render high contrast extreme");
        let rgba = target.readback_rgba(&renderer.gpu);

        let mut prev_a = 0u8;
        for (col, &cov_u8) in cov_bytes.iter().enumerate() {
            let px = pixel_at(&rgba, width, (col as u32) * 28 + 16, 32);
            assert!(
                px[0] <= px[3] && px[1] <= px[3] && px[2] <= px[3],
                "extreme={name} cov={cov_u8}: invalid premul bytes {px:?}"
            );
            assert!(
                px[3] > 0 && px[3] >= prev_a,
                "extreme={name} cov={cov_u8}: expected monotonic positive alpha, got {px:?} (prev_a={prev_a})"
            );
            prev_a = px[3];
        }
    }

    target.destroy(&renderer.gpu);
}

fn make_rect_with_flags(
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    token: u32,
    z: u16,
    flags: PrimFlags,
) -> GpuPrimitiveInstance {
    let mut prim = make_rect(x, y, w, h, token, z);
    prim.prim_type_and_flags = GpuPrimitiveInstance::pack_type(
        PrimType::RoundedRect,
        BlendMode::Normal,
        PrimFlags::with_sub(SubElement::Background, flags).bits(),
    );
    prim
}

#[test]
fn dual_theme_lut_converges_mica_and_opaque_surface_paths_across_formats_and_themes() {
    let _guard = gpu_test_guard();
    let Some(gpu) = test_device() else {
        return;
    };
    let width = 96u32;
    let height = 48u32;
    let mut renderer = Renderer::new(gpu, width, height).expect("renderer");
    let surface_slot = unbound_theme::Token::SURFACE.raw() as usize;
    let transforms = [GpuTransform::IDENTITY];

    struct DualLutCase {
        name: &'static str,
        surface: [u8; 3],
        primary_token: [u8; 4],
        opaque_token: [u8; 4],
    }
    let cases = [
        DualLutCase {
            name: "dark",
            surface: [0x20, 0x20, 0x20],
            primary_token: [0x44, 0x66, 0xAA, 255],
            opaque_token: [0xCC, 0x55, 0x33, 255],
        },
        DualLutCase {
            name: "light",
            surface: [0xF3, 0xF3, 0xF3],
            primary_token: [0x33, 0x88, 0x55, 255],
            opaque_token: [0x99, 0x44, 0xBB, 255],
        },
    ];

    let mut generation = 400u64;
    for format in [vk::Format::B8G8R8A8_SRGB, vk::Format::R8G8B8A8_SRGB] {
        let target = ExternalTestTarget::new(&renderer.gpu, width, height, format);
        for case in &cases {
            let mut primary = vec![[0u16; 4]; 512];
            primary[surface_slot] =
                Color::from_srgb8(case.surface[0], case.surface[1], case.surface[2], 255)
                    .to_rgba16f();
            primary[10] = Color::from_srgb8(
                case.primary_token[0],
                case.primary_token[1],
                case.primary_token[2],
                case.primary_token[3],
            )
            .to_rgba16f();

            let mut opaque = primary.clone();
            opaque[10] = Color::from_srgb8(
                case.opaque_token[0],
                case.opaque_token[1],
                case.opaque_token[2],
                case.opaque_token[3],
            )
            .to_rgba16f();

            renderer.write_theme(&primary).expect("write primary lut");
            renderer
                .write_opaque_theme(&opaque)
                .expect("write opaque lut");

            // 左侧图元置位 OPAQUE_SURFACE（应命中副 LUT），右侧不置位（应命中主 LUT）。
            let prims = [
                make_rect_with_flags(4.0, 4.0, 40.0, 40.0, 10, 10, PrimFlags::OPAQUE_SURFACE),
                make_rect_with_flags(52.0, 4.0, 40.0, 40.0, 10, 10, PrimFlags::EMPTY),
            ];

            // 1. 不透明窗口（clear_alpha == 1.0）：副 LUT 通道严格保持为 0。
            renderer.set_clear_alpha(1.0);
            generation += 1;
            let scene_opaque_win = build_scene(width, height, &prims, &transforms, &[], generation);
            renderer
                .render_to_view_with_format_and_composite_alpha(
                    &scene_opaque_win,
                    target.image,
                    target.view,
                    format,
                    width,
                    height,
                    vk::Semaphore::null(),
                    CompositeAlphaMode::Opaque,
                )
                .expect("render opaque window");
            assert_eq!(
                renderer.opaque_theme_lut_address_for_slot(0),
                0,
                "opaque window must keep scratch_bda2 == 0"
            );

            // 2. 透明窗口但外部合成模式为 Opaque：同样严格保持 scratch_bda2 == 0。
            renderer.set_clear_alpha(0.0);
            generation += 1;
            let scene_non_premul = build_scene(width, height, &prims, &transforms, &[], generation);
            renderer
                .render_to_view_with_format_and_composite_alpha(
                    &scene_non_premul,
                    target.image,
                    target.view,
                    format,
                    width,
                    height,
                    vk::Semaphore::null(),
                    CompositeAlphaMode::Opaque,
                )
                .expect("render non-premultiplied window");
            assert_eq!(
                renderer.opaque_theme_lut_address_for_slot(0),
                0,
                "non-premultiplied composite mode must keep scratch_bda2 == 0"
            );

            // 3. 透明预乘窗口：两侧同帧各自命中对应 LUT。
            generation += 1;
            let scene_dual = build_scene(width, height, &prims, &transforms, &[], generation);
            renderer
                .render_to_view_with_format_and_composite_alpha(
                    &scene_dual,
                    target.image,
                    target.view,
                    format,
                    width,
                    height,
                    vk::Semaphore::null(),
                    CompositeAlphaMode::PreMultiplied,
                )
                .expect("render dual lut frame");
            let rgba_dual = target.readback_rgba(&renderer.gpu);
            let left_px = pixel_at(&rgba_dual, width, 24, 24);
            let right_px = pixel_at(&rgba_dual, width, 72, 24);
            assert_eq!(
                left_px, case.opaque_token,
                "format={format:?} theme={}: OPAQUE_SURFACE rect must read secondary LUT",
                case.name
            );
            assert_eq!(
                right_px, case.primary_token,
                "format={format:?} theme={}: non-flagged rect must read primary LUT",
                case.name
            );

            // 4. 清除副 LUT 后自动回退主 LUT，且地址归零。
            renderer.clear_opaque_theme_lut();
            assert_eq!(renderer.opaque_theme_lut_address_for_slot(0), 0);
            generation += 1;
            let scene_fallback = build_scene(width, height, &prims, &transforms, &[], generation);
            renderer
                .render_to_view_with_format_and_composite_alpha(
                    &scene_fallback,
                    target.image,
                    target.view,
                    format,
                    width,
                    height,
                    vk::Semaphore::null(),
                    CompositeAlphaMode::PreMultiplied,
                )
                .expect("render fallback frame");
            let rgba_fallback = target.readback_rgba(&renderer.gpu);
            assert_eq!(
                pixel_at(&rgba_fallback, width, 24, 24),
                case.primary_token,
                "format={format:?} theme={}: cleared secondary LUT must fall back to primary LUT",
                case.name
            );
        }
        target.destroy(&renderer.gpu);
    }
}

#[test]
fn dual_theme_lut_shader_mirroring_covers_uber_exploded_and_opaque_core() {
    let common = include_str!("../../shaders/common.slang");
    let uber_common = include_str!("../../shaders/uber_common.slang");
    let uber = include_str!("../../shaders/uber.frag.slang");
    let exploded = include_str!("../../shaders/exploded_uber.frag.slang");
    let opaque_core = include_str!("../../shaders/opaque_core.vert.slang");

    assert!(common.contains("public static const uint FLAG_OPAQUE_SURFACE     = (1u << 7);"));
    assert!(common.contains("public float4 theme_color_for(PC pc, uint token, bool use_opaque)"));
    assert!(common.contains("pc.scratch_bda2"));
    assert!(common.contains(
        "public float4 resolve_color_for(PC pc, uint token_or_rgba, bool is_direct, bool use_opaque)"
    ));
    assert!(
        common.contains(
            "public float4 gradient_color_for(PC pc, Payload pl, float t, bool use_opaque)"
        )
    );

    assert!(
        uber.contains("import uber_common;") && exploded.contains("import uber_common;"),
        "uber.frag.slang and exploded_uber.frag.slang must share uber_common.slang"
    );
    assert!(
        uber_common.contains("bool use_opaque_lut = (flags & FLAG_OPAQUE_SURFACE) != 0u;"),
        "uber_common.slang must derive use_opaque_lut from FLAG_OPAQUE_SURFACE"
    );
    assert!(
        !uber_common.contains("resolve_color("),
        "uber_common.slang must use resolve_color_for instead of resolve_color"
    );
    assert!(
        !uber_common.contains("theme_color("),
        "uber_common.slang must use theme_color_for instead of theme_color"
    );
    assert!(
        !uber_common.contains("gradient_color("),
        "uber_common.slang must use gradient_color_for instead of gradient_color"
    );

    assert!(opaque_core.contains("bool use_opaque_lut = (flags & FLAG_OPAQUE_SURFACE) != 0u;"));
    assert!(opaque_core.contains(
        "resolve_color_for(pc, p.fill, (flags & FLAG_DIRECT_RGBA_FILL) != 0u, use_opaque_lut)"
    ));
}
