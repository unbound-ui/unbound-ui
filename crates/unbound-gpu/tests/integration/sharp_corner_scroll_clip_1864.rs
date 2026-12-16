//! Issue #1864 GPU 离屏渲染回归测试：零半径裁剪槽短路与默认哨兵防护。
//!
//! 验证以下核心不变量：
//! 1. `uber.frag` 在 `radii_packed == uvec2(0u, 0u)` 时即使 `rounded_clip_0`/`rounded_clip_1`
//!    残留有限且与滚动后图元不重合的矩形，片元着色器仍短路返回 `1.0`，仅由 `aabb_clip` 裁剪；
//! 2. `GpuClipNode { aabb_clip, ..GpuClipNode::default() }` 继承 `NOOP_ROUNDED_CLIP` 哨兵，
//!    不再将 `aabb_clip` 内的图元误裁成全透明；
//! 3. 对照验证：非零半径 `radii_0` 配合有限 `rounded_clip_0` 仍按超椭圆精确裁掉圆角外像素。

use ash::vk;
use unbound_gpu::data::{
    BlendMode, GpuClipNode, GpuPrimitiveInstance, GpuTransform, NOOP_ROUNDED_CLIP, PassLayer,
    PrimFlags, PrimType, SubElement, is_finite_rounded_clip,
};
use unbound_gpu::device::{Gpu, MemoryKind, gpu_test_guard, test_device};
use unbound_gpu::frame::{Camera, Renderer, SceneUpload};
use unbound_gpu::swapchain::CompositeAlphaMode;
use unbound_math::{Color, f16};

fn make_clipped_rect(
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    token: u32,
    clip_idx: u32,
    z: u16,
) -> GpuPrimitiveInstance {
    GpuPrimitiveInstance {
        chunk_id: [0, 0],
        local_pos: [x, y],
        size: [w, h],
        corner_radii: f16::pack_radii([0.0; 4]),
        border_width: 0,
        shadow_blur: 0,
        transform_idx: 0,
        clip_idx,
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

struct OffscreenTarget {
    image: vk::Image,
    memory: vk::DeviceMemory,
    view: vk::ImageView,
    width: u32,
    height: u32,
}

impl OffscreenTarget {
    fn new(gpu: &Gpu, width: u32, height: u32) -> Self {
        let device = &gpu.device;
        let format = vk::Format::R8G8B8A8_SRGB;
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
            raw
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
fn zero_radius_finite_rounded_clip_and_default_clip_do_not_discard_scrolled_pixels() {
    let _guard = gpu_test_guard();
    let Some(gpu) = test_device() else {
        return;
    };

    // 基础哨兵契约校验。
    let default_clip = GpuClipNode::default();
    assert_eq!(default_clip.rounded_clip_0, NOOP_ROUNDED_CLIP);
    assert_eq!(default_clip.rounded_clip_1, NOOP_ROUNDED_CLIP);
    assert!(!is_finite_rounded_clip(default_clip.rounded_clip_0));
    assert!(!is_finite_rounded_clip(default_clip.rounded_clip_1));

    let width = 192u32;
    let height = 96u32;
    let mut renderer = Renderer::new(gpu, width, height).expect("renderer");

    let mut theme = vec![[0u16; 4]; 512];
    // 使用高位自定义令牌（40..=42），避免覆盖默认背景清屏令牌。
    // 40: 鲜明红块（用于零半径有限槽位滚动回归）
    theme[40] = Color::from_srgb8(230, 50, 50, 255).to_rgba16f();
    // 41: 鲜明绿块（用于 GpuClipNode::default() 哨兵回归）
    theme[41] = Color::from_srgb8(40, 210, 60, 255).to_rgba16f();
    // 42: 鲜明蓝块（用于非零圆角裁剪对照）
    theme[42] = Color::from_srgb8(40, 90, 235, 255).to_rgba16f();
    renderer.write_theme(&theme).expect("write theme");
    renderer.set_clear_alpha(1.0);

    // 裁剪节点 0：模拟 0px 直角滚动后，aabb 落在 [8..56, 8..88]，
    // 但 rounded_clip_0 残留未平移的有限矩形（y 落在 [56..88]），且 radii_0 == [0; 4]。
    // 修复前：上半部 y=20 处会被有限 rounded_clip_0 误裁成黑色；
    // 修复后：片元着色器对零半径槽位短路返回 1.0，y=20 处应完整呈现红色。
    let mut stale_zero_radii_clip = GpuClipNode::from_aabb([8.0, 8.0, 56.0, 88.0]);
    stale_zero_radii_clip.rounded_clip_0 = [32.0, 72.0, 24.0, 16.0];
    stale_zero_radii_clip.radii_0 = [0; 4];

    // 裁剪节点 1：使用 `..GpuClipNode::default()` 构造，验证默认哨兵不裁掉有效图元。
    let default_derived_clip = GpuClipNode {
        aabb_clip: [72.0, 8.0, 120.0, 88.0],
        ..GpuClipNode::default()
    };

    // 裁剪节点 2：对照测试——非零圆角半径 20px 仍精确裁掉四角外像素。
    let mut real_rounded_clip = GpuClipNode::from_aabb([136.0, 8.0, 184.0, 88.0]);
    real_rounded_clip.rounded_clip_0 = [160.0, 48.0, 24.0, 40.0];
    real_rounded_clip.radii_0 = f16::pack_radii([20.0; 4]);

    let clips = [
        stale_zero_radii_clip,
        default_derived_clip,
        real_rounded_clip,
    ];
    let prims = [
        make_clipped_rect(8.0, 8.0, 48.0, 80.0, 40, 0, 10),
        make_clipped_rect(72.0, 8.0, 48.0, 80.0, 41, 1, 10),
        make_clipped_rect(136.0, 8.0, 48.0, 80.0, 42, 2, 10),
    ];
    let transforms = [GpuTransform::IDENTITY];

    let target = OffscreenTarget::new(&renderer.gpu, width, height);
    let scene = SceneUpload {
        primitives: &prims,
        transforms: &transforms,
        clips: &clips,
        payloads: &[],
        generation: 1,
        camera: Camera::ui((width as f32, height as f32), 1.0),
        key_prefix: (PassLayer::Ui as u64) << 56,
        dirty_ranges: &[],
        aux_changed: true,
        backdrops: &[],
        canvas_camera: None,
        canvas_primitive_count: 0,
    };
    renderer
        .render_to_view_with_format_and_composite_alpha(
            &scene,
            target.image,
            target.view,
            vk::Format::R8G8B8A8_SRGB,
            width,
            height,
            vk::Semaphore::null(),
            CompositeAlphaMode::Opaque,
        )
        .expect("render offscreen clip regression");

    let rgba = target.readback_rgba(&renderer.gpu);

    // 断言 1：零半径 + 有限错位 rounded_clip_0 下，滚动后上半部 (32, 20) 必须完整保留红色。
    let p_stale_top = pixel_at(&rgba, width, 32, 20);
    assert!(
        p_stale_top[0] >= 200 && p_stale_top[1] <= 80 && p_stale_top[2] <= 80,
        "zero-radius finite rounded_clip_0 must not clip top scrolled pixel (32, 20), got {p_stale_top:?}"
    );

    // 断言 2：`..GpuClipNode::default()` 构造的裁剪节点在中心 (96, 48) 必须完整保留绿色。
    let p_default = pixel_at(&rgba, width, 96, 48);
    assert!(
        p_default[1] >= 180 && p_default[0] <= 70 && p_default[2] <= 90,
        "GpuClipNode::default() must not clip interior pixel (96, 48), got {p_default:?}"
    );

    // 断言 3：非零圆角对照——中心 (160, 48) 保留蓝色，而左上圆角外角点 (138, 10) 被裁为黑色。
    let p_round_center = pixel_at(&rgba, width, 160, 48);
    assert!(
        p_round_center[2] >= 200 && p_round_center[0] <= 70,
        "rounded clip interior (160, 48) must stay blue, got {p_round_center:?}"
    );
    let p_round_corner = pixel_at(&rgba, width, 138, 10);
    assert!(
        p_round_corner[0] <= 15 && p_round_corner[1] <= 15 && p_round_corner[2] <= 15,
        "rounded clip outer corner (138, 10) must remain clipped to black, got {p_round_corner:?}"
    );

    target.destroy(&renderer.gpu);
}
