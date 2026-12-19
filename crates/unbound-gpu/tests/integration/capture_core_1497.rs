//! `#1497` 动态时间戳池、`PassScope` 事件树、Indirect 回读与混合 RT 截存底座 Lavapipe 离屏集成测试。
//!
//! 在 Mesa Lavapipe（`UNBOUND_TEST_GPU=cpu`）或原生 Vulkan 1.3 设备上强断言验证：
//! 1. `Off` 模式零查询/零拷贝；`TimingOnly` 模式零 RT 拷贝、Indirect 256B `draw_count` 精确一致，
//!    且 `FrameTiming` 与事件树派生值 100% 单源一致；
//! 2. `Inspect` 模式 `D32_SFLOAT` Reverse-Z 深度回读（背景 `0.0`、前景不透明图元非零）、`FinalColor` 与
//!    `BackdropPreComposite` 锚点截存，以及一次性捕获自动回退 `Off`；
//! 3. 无 `TRANSFER_SRC` 的外部颜色目标（模拟不支持 `TRANSFER_SRC` 的 Swapchain）自动走离屏镜像兜底并保持像素精确；
//! 4. `CustomViewportPass` 零签名改动下自动生成父/子事件节点并截存颜色与深度附件；
//! 5. `DynamicTimestampPool` 单帧超过 128 marks 时安全截断（不 panic、`timestamps_truncated == true`、`raw_ticks` 单调递增）；
//! 6. 双预览槽（槽 0 / 槽 1）独立绑定与 `wait_all_in_flight_and_unbind_preview` 安全解绑。

use ash::vk;
use unbound_gpu::capture::{
    CAPTURE_SCHEMA_VERSION, CaptureMode, DualLayerEpoch, GpuMetricAvailability, PassEventKind,
    RtAnchorKind, derive_frame_timing_from_events,
};
use unbound_gpu::custom_pass::{
    CustomViewportPass, ViewportDepthMode, ViewportId, ViewportMsaa, ViewportPassContext,
    ViewportPrePassContext, ViewportRenderPassDesc,
};
use unbound_gpu::data::{
    BlendMode, CLIP_NONE, GpuPrimitiveInstance, GpuTransform, PassLayer, PrimFlags, PrimType,
    SubElement,
};
use unbound_gpu::device::{MemoryKind, gpu_test_guard, test_device};
use unbound_gpu::frame::{BackdropRequest, Camera, Renderer, SceneUpload};
use unbound_gpu::timing::{DynamicTimestampPool, MAX_QUERIES_PER_FRAME};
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

/// 读取 `B8G8R8A8` 像素缓冲中 `(x, y)` 处 `(r, g, b, a)`。
fn bgra_pixel(bytes: &[u8], width: u32, x: u32, y: u32) -> (u8, u8, u8, u8) {
    let idx = ((y * width + x) * 4) as usize;
    (bytes[idx + 2], bytes[idx + 1], bytes[idx], bytes[idx + 3])
}

/// 读取 `R8G8B8A8` 像素缓冲中 `(x, y)` 处 `(r, g, b, a)`。
fn rgba_pixel(bytes: &[u8], width: u32, x: u32, y: u32) -> (u8, u8, u8, u8) {
    let idx = ((y * width + x) * 4) as usize;
    (bytes[idx], bytes[idx + 1], bytes[idx + 2], bytes[idx + 3])
}

/// 测试 `Off` 模式零查询/零拷贝，以及 `TimingOnly` 模式零 RT 拷贝、Indirect 256B 精确回读与单源 `FrameTiming`。
#[test]
fn off_mode_zero_capture_and_timing_only_indirect_and_single_source_timing() {
    let _guard = gpu_test_guard();
    let Some(gpu) = test_device() else {
        return;
    };
    let width = 128u32;
    let height = 128u32;
    let mut renderer = Renderer::new(gpu, width, height).expect("renderer");

    let mut theme = vec![[0u16; 4]; 512];
    theme[1] = Color::from_srgb8(240, 40, 40, 255).to_rgba16f();
    theme[2] = Color::from_srgb8(40, 220, 60, 255).to_rgba16f();
    theme[3] = Color::from_srgb8(40, 80, 240, 255).to_rgba16f();
    renderer.write_theme(&theme).expect("write theme");

    let prims = [
        make_rect(8.0, 8.0, 32.0, 32.0, 1, 10),
        make_rect(48.0, 8.0, 32.0, 32.0, 2, 20),
        make_rect(88.0, 8.0, 32.0, 32.0, 3, 30),
    ];
    let transforms = [GpuTransform::IDENTITY];

    // 1. 默认 `Off` 模式：零时间戳、零捕获结果。
    assert_eq!(renderer.capture_mode(), CaptureMode::Off);
    assert!(!renderer.timing_enabled());
    let scene_off = build_scene(width, height, &prims, &transforms, &[], 1);
    renderer.render(&scene_off).expect("off render");
    let off_cap = renderer.read_last_capture_blocking().expect("off readback");
    assert!(off_cap.is_none(), "Off mode must not produce a capture");

    // 2. `TimingOnly` 模式：零 RT 拷贝、强断言 Indirect 256B `draw_count` 与 `visible_primitives`。
    let epoch = DualLayerEpoch::new(7, 3);
    renderer.set_capture_epoch(epoch);
    assert_eq!(renderer.capture_epoch(), epoch);
    renderer
        .set_capture_mode(CaptureMode::TimingOnly)
        .expect("enable TimingOnly");
    assert!(renderer.timing_enabled());

    let scene_timing = build_scene(width, height, &prims, &transforms, &[], 2);
    renderer.render(&scene_timing).expect("timing render");
    let res = renderer
        .read_last_capture_blocking()
        .expect("timing readback")
        .expect("TimingOnly must emit a FrameCaptureResult");

    let cap = &res.capture;
    assert_eq!(cap.schema_version, CAPTURE_SCHEMA_VERSION);
    assert_eq!(cap.mode, CaptureMode::TimingOnly);
    assert_eq!(cap.epoch, epoch);
    assert_eq!(cap.viewport_extent, (width, height));
    assert!(
        res.rt_textures.is_empty() && cap.rt_snapshots.is_empty(),
        "TimingOnly must perform zero RT copies"
    );
    assert!(!cap.timestamps_truncated);
    assert!(cap.used_timestamp_marks > 0);
    assert!(cap.used_timestamp_marks <= MAX_QUERIES_PER_FRAME);

    // 验证关键 Pass 节点完备性。
    assert!(
        cap.events
            .iter()
            .any(|e| matches!(e.kind, PassEventKind::FrameRoot))
    );
    assert!(
        cap.events
            .iter()
            .any(|e| matches!(e.kind, PassEventKind::Upload))
    );
    assert!(
        cap.events
            .iter()
            .any(|e| matches!(e.kind, PassEventKind::Cull { .. }))
    );
    assert!(
        cap.events
            .iter()
            .any(|e| matches!(e.kind, PassEventKind::Sort { .. }))
    );
    assert!(
        cap.events
            .iter()
            .any(|e| matches!(e.kind, PassEventKind::Indirect { .. }))
    );
    assert!(
        cap.events
            .iter()
            .any(|e| matches!(e.kind, PassEventKind::UiPass { .. }))
    );

    // 强断言 Indirect 256B 回读精确值（3 个不透明矩形合批为 1 次 draw，6 顶点/实例）。
    let indirect_node = cap
        .events
        .iter()
        .find(|e| matches!(e.kind, PassEventKind::Indirect { .. }))
        .expect("Indirect event node");
    let indirect = indirect_node
        .indirect
        .as_ref()
        .expect("Indirect event must carry 256B readback");
    assert_eq!(indirect.draw_count, 1);
    assert_eq!(indirect.visible_primitives, 3);
    assert_eq!(indirect.commands.len(), 1);
    assert_eq!(indirect.commands[0].vertex_count, 4);
    assert_eq!(indirect.commands[0].instance_count, 3);

    // 强断言 `FrameTiming` 与事件树派生 100% 单源一致。
    let derived = derive_frame_timing_from_events(&cap.events);
    assert_eq!(cap.frame_timing, derived);
    if renderer.gpu.timestamp_supported() {
        assert_eq!(
            cap.gpu_timing_availability,
            GpuMetricAvailability::Available
        );
        assert!(cap.frame_timing.is_some());
        let root = cap
            .events
            .iter()
            .find(|e| matches!(e.kind, PassEventKind::FrameRoot))
            .expect("FrameRoot");
        assert!(root.gpu_ms.is_some_and(|ms| ms >= 0.0));
    }
}

/// 测试 `Inspect` 模式下的 Reverse-Z `D32_SFLOAT` 深度回读、`FinalColor`、`BackdropPreComposite` 与一次性自动回退。
#[test]
fn inspect_mode_captures_exact_reverse_z_depth_final_color_and_backdrop_anchor() {
    let _guard = gpu_test_guard();
    let Some(gpu) = test_device() else {
        return;
    };
    let width = 128u32;
    let height = 128u32;
    let mut renderer = Renderer::new(gpu, width, height).expect("renderer");
    renderer.set_clear_alpha(1.0);

    let mut theme = vec![[0u16; 4]; 512];
    theme[4] = Color::from_srgb8(255, 0, 0, 255).to_rgba16f();
    renderer.write_theme(&theme).expect("write theme");

    // 位于右侧 `(64..112, 32..96)` 的不透明核心纯红矩形（z = 120 > split_z = 100，在终末 Pass 写入 Reverse-Z 深度），
    // 以及位于左侧 `(16..56, 16..56)` 的后景模糊浮层。
    let mut fg_rect = make_rect(56.0, 32.0, 64.0, 72.0, 4, 120);
    fg_rect.prim_type_and_flags = GpuPrimitiveInstance::pack_type(
        PrimType::RoundedRect,
        BlendMode::Normal,
        PrimFlags::with_sub(SubElement::Background, PrimFlags::OPAQUE_SURFACE).bits(),
    );
    let prims = [make_rect(16.0, 16.0, 32.0, 32.0, 4, 25), fg_rect];
    let transforms = [GpuTransform::IDENTITY];
    let backdrops = [BackdropRequest {
        rect: [16.0, 16.0, 40.0, 40.0],
        radius: 12.0,
        corner_radii: [8.0; 4],
        layer_key_prefix: (PassLayer::Overlay as u64) << 56,
        split_z: 100,
        tint_color: [0.2, 0.2, 0.25, 0.4],
        luminosity_opacity: 0.6,
        noise_opacity: 0.0,
        saturation: 1.0,
        corner_n: unbound_math::corner::CORNER_N_ROUND,
        fade_opacity: 1.0,
    }];

    // 从 `Off` 武装一次性 `Inspect` 捕获。
    assert_eq!(renderer.capture_mode(), CaptureMode::Off);
    renderer
        .arm_one_shot_capture(CaptureMode::Inspect)
        .expect("arm inspect");

    let scene1 = build_scene(width, height, &prims, &transforms, &backdrops, 1);
    renderer.render(&scene1).expect("inspect render");
    let mut res = renderer
        .read_last_capture_blocking()
        .expect("inspect readback")
        .expect("Inspect must emit a FrameCaptureResult");

    assert_eq!(res.capture.mode, CaptureMode::Inspect);
    assert!(!res.capture.used_swapchain_mirror);
    assert!(!res.rt_textures.is_empty());

    // 验证 `BackdropPreComposite`、`FinalDepth`、`FinalColor` 锚点齐全。
    assert!(
        res.rt_textures
            .iter()
            .any(|rt| matches!(rt.meta.anchor, RtAnchorKind::BackdropPreComposite { .. })),
        "BackdropPreComposite anchor must be captured"
    );
    let final_color = res
        .rt_textures
        .iter()
        .find(|rt| matches!(rt.meta.anchor, RtAnchorKind::FinalColor))
        .expect("FinalColor anchor");
    let final_depth = res
        .rt_textures
        .iter()
        .find(|rt| matches!(rt.meta.anchor, RtAnchorKind::FinalDepth))
        .expect("FinalDepth anchor");
    assert_eq!(final_depth.meta.format, vk::Format::D32_SFLOAT);

    // 强断言 `FinalColor` 像素（不透明红矩形内部 `(80, 64)` 应为纯红）。
    let color_bytes = final_color
        .readback_color_bytes(&renderer.gpu)
        .expect("readback FinalColor");
    let (r, g, b, a) = bgra_pixel(&color_bytes, width, 80, 64);
    assert!(
        r >= 245 && g <= 10 && b <= 10 && a == 255,
        "got ({r},{g},{b},{a})"
    );

    // 强断言 `D32_SFLOAT` Reverse-Z 深度（背景 `(4, 4)` 精确为 `0.0`，不透明前景 `(80, 64)` 严格大于 `0.0` 且 `<= 1.0`）。
    let depth_f32 = final_depth
        .readback_depth_f32(&renderer.gpu)
        .expect("readback FinalDepth");
    let bg_depth = depth_f32[(4 * width + 4) as usize];
    let fg_depth = depth_f32[(64 * width + 80) as usize];
    assert_eq!(bg_depth, 0.0, "Reverse-Z background depth must be 0.0");
    assert!(
        fg_depth > 0.0 && fg_depth <= 1.0,
        "Reverse-Z opaque foreground depth must be in (0.0, 1.0], got {fg_depth}"
    );

    // 释放截存纹理资源。
    unsafe {
        res.destroy_textures(&renderer.gpu);
    }

    // 验证一次性 `Inspect` 在下一帧自动回退为 `Off`。
    let scene2 = build_scene(width, height, &prims, &transforms, &[], 2);
    renderer.render(&scene2).expect("post-oneshot render");
    let post = renderer
        .read_last_capture_blocking()
        .expect("post readback");
    assert!(
        post.is_none(),
        "one-shot Inspect must revert to Off on the next frame"
    );
}

/// 测试无 `TRANSFER_SRC` 外部颜色目标（模拟不支持 `TRANSFER_SRC` 的 Swapchain）自动走离屏镜像兜底。
#[test]
fn inspect_swapchain_without_transfer_src_uses_offscreen_mirror_fallback() {
    let _guard = gpu_test_guard();
    let Some(gpu) = test_device() else {
        return;
    };
    let width = 64u32;
    let height = 64u32;
    let mut renderer = Renderer::new(gpu, width, height).expect("renderer");

    let mut theme = vec![[0u16; 4]; 512];
    theme[7] = Color::from_srgb8(0, 255, 0, 255).to_rgba16f();
    renderer.write_theme(&theme).expect("write theme");

    // 显式创建不带 `TRANSFER_SRC` 标志的外部颜色图像（仅 `COLOR_ATTACHMENT | TRANSFER_DST`）。
    let (ext_img, ext_mem, ext_view) = unsafe {
        let img = renderer
            .gpu
            .device
            .create_image(
                &vk::ImageCreateInfo::default()
                    .image_type(vk::ImageType::TYPE_2D)
                    .format(vk::Format::B8G8R8A8_SRGB)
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
                        vk::ImageUsageFlags::COLOR_ATTACHMENT | vk::ImageUsageFlags::TRANSFER_DST,
                    )
                    .initial_layout(vk::ImageLayout::UNDEFINED),
                None,
            )
            .expect("create external image");
        let req = renderer.gpu.device.get_image_memory_requirements(img);
        let mem_idx = renderer
            .gpu
            .memory_type_index_for_bits(req.memory_type_bits, MemoryKind::DeviceLocal)
            .expect("device local mem");
        let mem = renderer
            .gpu
            .device
            .allocate_memory(
                &vk::MemoryAllocateInfo::default()
                    .allocation_size(req.size)
                    .memory_type_index(mem_idx),
                None,
            )
            .expect("alloc mem");
        renderer
            .gpu
            .device
            .bind_image_memory(img, mem, 0)
            .expect("bind mem");
        let view = renderer
            .gpu
            .device
            .create_image_view(
                &vk::ImageViewCreateInfo::default()
                    .image(img)
                    .view_type(vk::ImageViewType::TYPE_2D)
                    .format(vk::Format::B8G8R8A8_SRGB)
                    .subresource_range(vk::ImageSubresourceRange {
                        aspect_mask: vk::ImageAspectFlags::COLOR,
                        base_mip_level: 0,
                        level_count: 1,
                        base_array_layer: 0,
                        layer_count: 1,
                    }),
                None,
            )
            .expect("create view");
        (img, mem, view)
    };

    let prims = [make_rect(16.0, 16.0, 32.0, 32.0, 7, 10)];
    let transforms = [GpuTransform::IDENTITY];
    let scene = build_scene(width, height, &prims, &transforms, &[], 1);

    renderer
        .arm_one_shot_capture(CaptureMode::Inspect)
        .expect("arm inspect");
    renderer
        .render_to_view_with_transfer_src(
            &scene,
            ext_img,
            ext_view,
            width,
            height,
            vk::Semaphore::null(),
            false,
        )
        .expect("render with mirror fallback");

    let mut res = renderer
        .read_last_capture_blocking()
        .expect("readback mirror capture")
        .expect("must emit capture");
    assert!(
        res.capture.used_swapchain_mirror,
        "must activate offscreen mirror fallback when supports_transfer_src == false"
    );

    let final_color = res
        .rt_textures
        .iter()
        .find(|rt| matches!(rt.meta.anchor, RtAnchorKind::FinalColor))
        .expect("FinalColor captured from offscreen mirror");
    let pixels = final_color
        .readback_color_bytes(&renderer.gpu)
        .expect("readback mirror FinalColor");
    let (r, g, b, a) = bgra_pixel(&pixels, width, 32, 32);
    assert!(
        r <= 10 && g >= 245 && b <= 10 && a == 255,
        "got ({r},{g},{b},{a})"
    );

    unsafe {
        res.destroy_textures(&renderer.gpu);
    }
    // SAFETY: 上述 `read_last_capture_blocking` 已等待围栏完成，安全销毁外部测试图像。
    unsafe {
        renderer.gpu.device.destroy_image_view(ext_view, None);
        renderer.gpu.device.destroy_image(ext_img, None);
        renderer.gpu.device.free_memory(ext_mem, None);
    }
}

/// 零签名改动验证用的最小自定义视口 Pass（宿主自动生成 `pre_render` + `record_pass` 子事件节点）。
#[derive(Debug)]
struct InspectProbeViewportPass {
    id: ViewportId,
}

impl CustomViewportPass for InspectProbeViewportPass {
    fn viewport_id(&self) -> ViewportId {
        self.id
    }

    fn debug_label(&self) -> Option<&str> {
        Some("probe_viewport")
    }

    fn pre_render(&mut self, _ctx: &ViewportPrePassContext<'_>) {}

    fn record_pass(&mut self, _ctx: &ViewportPassContext<'_>) {}
}

/// 测试 `CustomViewportPass` 在零公开 trait 签名改动下自动记录父/子事件节点并截存颜色与深度 RT。
#[test]
fn custom_viewport_auto_records_child_events_and_captures_color_and_depth() {
    let _guard = gpu_test_guard();
    let Some(gpu) = test_device() else {
        return;
    };
    let width = 64u32;
    let height = 64u32;
    let mut renderer = Renderer::new(gpu, width, height).expect("renderer");

    let vp_id = ViewportId::new(42);
    renderer
        .register_viewport_pass(Box::new(InspectProbeViewportPass { id: vp_id }))
        .expect("register viewport pass");

    let mut desc = ViewportRenderPassDesc::new(vp_id);
    desc.sample_count = ViewportMsaa::X1;
    desc.depth_mode = ViewportDepthMode::ReverseZ;
    desc.clear_color = [0.0, 0.0, 1.0, 1.0];
    renderer
        .sync_viewport_target(vp_id, desc, Some((32, 32)))
        .expect("sync viewport target");

    renderer
        .arm_one_shot_capture(CaptureMode::Inspect)
        .expect("arm inspect");
    let scene = build_scene(width, height, &[], &[], &[], 1);
    renderer.render(&scene).expect("render with viewport");

    let mut res = renderer
        .read_last_capture_blocking()
        .expect("readback viewport capture")
        .expect("must emit capture");

    let parent = res
        .capture
        .events
        .iter()
        .find(|e| matches!(e.kind, PassEventKind::CustomViewport { viewport_id, .. } if viewport_id == vp_id))
        .expect("CustomViewport parent event");
    let pre = res
        .capture
        .events
        .iter()
        .find(|e| matches!(e.kind, PassEventKind::CustomViewportPreRender { viewport_id } if viewport_id == vp_id))
        .expect("CustomViewportPreRender child event");
    let pass = res
        .capture
        .events
        .iter()
        .find(|e| matches!(e.kind, PassEventKind::CustomViewportRecordPass { viewport_id } if viewport_id == vp_id))
        .expect("CustomViewportRecordPass child event");
    assert_eq!(pre.parent_id, Some(parent.event_id));
    assert_eq!(pass.parent_id, Some(parent.event_id));

    let vp_color = res
        .rt_textures
        .iter()
        .find(|rt| matches!(rt.meta.anchor, RtAnchorKind::CustomViewportColor { viewport_id, .. } if viewport_id == vp_id))
        .expect("CustomViewportColor RT snapshot");
    let vp_depth = res
        .rt_textures
        .iter()
        .find(|rt| matches!(rt.meta.anchor, RtAnchorKind::CustomViewportDepth { viewport_id, .. } if viewport_id == vp_id))
        .expect("CustomViewportDepth RT snapshot");
    assert_eq!(vp_color.meta.width, 32);
    assert_eq!(vp_color.meta.height, 32);
    assert_eq!(vp_depth.meta.format, vk::Format::D32_SFLOAT);

    let vp_pixels = vp_color
        .readback_color_bytes(&renderer.gpu)
        .expect("readback viewport color");
    let (r, g, b, a) = rgba_pixel(&vp_pixels, 32, 16, 16);
    assert!(
        r <= 10 && g <= 10 && b >= 245 && a == 255,
        "got ({r},{g},{b},{a})"
    );

    unsafe {
        res.destroy_textures(&renderer.gpu);
    }
}

/// 测试 `DynamicTimestampPool` 单帧写入超过 128 marks 时安全截断不 panic，并保持 0..128 单调递增。
#[test]
fn dynamic_timestamp_pool_truncates_past_128_marks_without_panic() {
    let _guard = gpu_test_guard();
    let Some(gpu) = test_device() else {
        return;
    };
    let mut pool = DynamicTimestampPool::new(&gpu, 2).expect("DynamicTimestampPool::new");
    if !pool.is_timestamp_supported() {
        pool.destroy(&gpu);
        return;
    }
    pool.set_enabled(true);

    let cmd_pool = unsafe {
        gpu.device
            .create_command_pool(
                &vk::CommandPoolCreateInfo::default()
                    .queue_family_index(gpu.families.graphics)
                    .flags(vk::CommandPoolCreateFlags::RESET_COMMAND_BUFFER),
                None,
            )
            .expect("cmd pool")
    };
    let cmd = unsafe {
        gpu.device
            .allocate_command_buffers(
                &vk::CommandBufferAllocateInfo::default()
                    .command_pool(cmd_pool)
                    .level(vk::CommandBufferLevel::PRIMARY)
                    .command_buffer_count(1),
            )
            .expect("alloc cmd")[0]
    };
    let fence = unsafe {
        gpu.device
            .create_fence(&vk::FenceCreateInfo::default(), None)
            .expect("fence")
    };

    unsafe {
        gpu.device
            .begin_command_buffer(
                cmd,
                &vk::CommandBufferBeginInfo::default()
                    .flags(vk::CommandBufferUsageFlags::ONE_TIME_SUBMIT),
            )
            .expect("begin cmd");
        pool.begin_slot(&gpu, cmd, 0).expect("begin_slot");
    }

    let mut written = 0u32;
    let mut overflowed = 0u32;
    for i in 0..(MAX_QUERIES_PER_FRAME + 16) {
        let stage = if i % 2 == 0 {
            vk::PipelineStageFlags::TOP_OF_PIPE
        } else {
            vk::PipelineStageFlags::BOTTOM_OF_PIPE
        };
        let mark = unsafe { pool.write_mark(&gpu, cmd, 0, stage) };
        if mark.is_some() {
            written += 1;
        } else {
            overflowed += 1;
        }
    }
    assert_eq!(written, MAX_QUERIES_PER_FRAME);
    assert_eq!(overflowed, 16);
    assert_eq!(pool.slot_used_marks(0), MAX_QUERIES_PER_FRAME);
    assert!(pool.slot_truncated(0));

    unsafe {
        gpu.device.end_command_buffer(cmd).expect("end cmd");
        let cmds = [cmd];
        let submits = [vk::SubmitInfo::default().command_buffers(&cmds)];
        gpu.device
            .queue_submit(gpu.graphics_queue, &submits, fence)
            .expect("submit");
        gpu.device
            .wait_for_fences(&[fence], true, u64::MAX)
            .expect("wait fence");
    }

    let retired = pool
        .read_slot_blocking(&gpu, 0)
        .expect("blocking readback")
        .expect("must return RetiredTimingFrame");
    assert!(retired.timestamps_truncated);
    assert_eq!(retired.used_marks, MAX_QUERIES_PER_FRAME);
    assert_eq!(retired.raw_ticks.len(), MAX_QUERIES_PER_FRAME as usize);
    assert!(
        retired.raw_ticks.windows(2).all(|w| w[0] <= w[1]),
        "GPU timestamps must be monotonically non-decreasing"
    );

    pool.destroy(&gpu);
    unsafe {
        gpu.device.destroy_fence(fence, None);
        gpu.device.destroy_command_pool(cmd_pool, None);
    }
}

/// 测试双预览槽（槽 0 / 槽 1）独立 Bindless 绑定与 `wait_all_in_flight_and_unbind_preview` 安全解绑。
#[test]
fn dual_preview_slots_bind_distinct_slots_and_unbind_cleanly() {
    let _guard = gpu_test_guard();
    let Some(gpu) = test_device() else {
        return;
    };
    let mut renderer = Renderer::new(gpu, 64, 64).expect("renderer");

    // 创建两张最小 4x4 纹理作为双预览槽绑定目标。
    let create_tiny_tex = || unsafe {
        let img = renderer
            .gpu
            .device
            .create_image(
                &vk::ImageCreateInfo::default()
                    .image_type(vk::ImageType::TYPE_2D)
                    .format(vk::Format::R8G8B8A8_UNORM)
                    .extent(vk::Extent3D {
                        width: 4,
                        height: 4,
                        depth: 1,
                    })
                    .mip_levels(1)
                    .array_layers(1)
                    .samples(vk::SampleCountFlags::TYPE_1)
                    .tiling(vk::ImageTiling::OPTIMAL)
                    .usage(vk::ImageUsageFlags::SAMPLED)
                    .initial_layout(vk::ImageLayout::UNDEFINED),
                None,
            )
            .expect("create tiny image");
        let req = renderer.gpu.device.get_image_memory_requirements(img);
        let mem_idx = renderer
            .gpu
            .memory_type_index_for_bits(req.memory_type_bits, MemoryKind::DeviceLocal)
            .expect("mem idx");
        let mem = renderer
            .gpu
            .device
            .allocate_memory(
                &vk::MemoryAllocateInfo::default()
                    .allocation_size(req.size)
                    .memory_type_index(mem_idx),
                None,
            )
            .expect("alloc");
        renderer
            .gpu
            .device
            .bind_image_memory(img, mem, 0)
            .expect("bind");
        let view = renderer
            .gpu
            .device
            .create_image_view(
                &vk::ImageViewCreateInfo::default()
                    .image(img)
                    .view_type(vk::ImageViewType::TYPE_2D)
                    .format(vk::Format::R8G8B8A8_UNORM)
                    .subresource_range(vk::ImageSubresourceRange {
                        aspect_mask: vk::ImageAspectFlags::COLOR,
                        base_mip_level: 0,
                        level_count: 1,
                        base_array_layer: 0,
                        layer_count: 1,
                    }),
                None,
            )
            .expect("view");
        (img, mem, view)
    };

    let (img0, mem0, view0) = create_tiny_tex();
    let (img1, mem1, view1) = create_tiny_tex();

    let s0 = renderer.bind_preview_slot(0, view0).expect("bind slot 0");
    let s1 = renderer.bind_preview_slot(1, view1).expect("bind slot 1");
    assert_ne!(s0, s1);
    assert_eq!(renderer.preview_slot(0), Some(s0));
    assert_eq!(renderer.preview_slot(1), Some(s1));
    assert_eq!(renderer.vram_preview_slot(), Some(s0));
    assert!(renderer.bind_preview_slot(2, view0).is_err());

    let scene = build_scene(64, 64, &[], &[], &[], 1);
    renderer.render(&scene).expect("render with preview slots");
    renderer
        .wait_all_in_flight_and_unbind_preview()
        .expect("unbind all preview slots");

    unsafe {
        renderer.gpu.device.destroy_image_view(view0, None);
        renderer.gpu.device.destroy_image(img0, None);
        renderer.gpu.device.free_memory(mem0, None);
        renderer.gpu.device.destroy_image_view(view1, None);
        renderer.gpu.device.destroy_image(img1, None);
        renderer.gpu.device.free_memory(mem1, None);
    }
}

/// 验证仅开启一次性 `Inspect` 抓帧且常驻计时为 `false` 时，调用 `set_timing_enabled(false)`
/// 不得清空在飞 `DynamicTimestampPool`，待最后一笔抓帧退役后自动回落关闭。
#[test]
fn one_shot_inspect_survives_set_timing_disabled_and_auto_retires_to_off() {
    let _guard = gpu_test_guard();
    let Some(gpu) = test_device() else {
        return;
    };
    let (width, height) = (128u32, 128u32);
    let mut renderer = Renderer::new(gpu, width, height).expect("renderer");

    let mut theme = vec![[0u16; 4]; 512];
    theme[1] = Color::from_srgb8(240, 40, 40, 255).to_rgba16f();
    renderer.write_theme(&theme).expect("write theme");

    let prims = [make_rect(8.0, 8.0, 48.0, 48.0, 1, 10)];
    let transforms = [GpuTransform::IDENTITY];
    let scene = build_scene(width, height, &prims, &transforms, &[], 1);

    // 模拟仅打开 F12 Frame 面板（perf_active == false）：先武装一次性抓帧，再渲染帧 N。
    assert_eq!(renderer.capture_mode(), CaptureMode::Off);
    renderer
        .arm_one_shot_capture(CaptureMode::Inspect)
        .expect("arm one-shot inspect");
    renderer.render(&scene).expect("render frame N");

    // 紧接着在退役前调用 set_timing_enabled(false)（模拟主循环 perf_active == false）。
    let still_active = renderer
        .set_timing_enabled(false)
        .expect("set_timing_enabled(false)");
    assert!(
        still_active && renderer.timing_enabled(),
        "in-flight one-shot capture must keep DynamicTimestampPool enabled until retirement"
    );

    // 驱动槽位退役并取回抓帧结果。
    let mut completed = None;
    for scene_gen in 2..=6 {
        let next_scene = build_scene(width, height, &prims, &transforms, &[], scene_gen);
        renderer.render(&next_scene).expect("pump retirement");
        let _ = renderer
            .set_timing_enabled(false)
            .expect("repeated set_timing_enabled(false)");
        if let Some(cap) = renderer.try_take_completed_capture() {
            completed = Some(cap);
            break;
        }
    }

    let mut res = completed.expect("one-shot inspect capture must complete");
    let cap = &res.capture;
    assert!(
        !cap.events.is_empty(),
        "PassEventNode tree must not be wiped by set_timing_enabled(false)"
    );
    assert!(
        cap.events
            .iter()
            .any(|e| matches!(e.kind, PassEventKind::FrameRoot)),
        "expected FrameRoot event"
    );
    assert!(
        cap.events
            .iter()
            .any(|e| matches!(e.kind, PassEventKind::UiPass { .. })),
        "expected UiPass event"
    );
    if renderer.gpu.timestamp_supported() {
        assert_eq!(
            cap.gpu_timing_availability,
            GpuMetricAvailability::Available
        );
        assert!(cap.total_gpu_ms.is_some_and(|ms| ms >= 0.0));
    }

    // 最后一笔在飞抓帧退役且无常驻消费者后，池状态必须自动回落关闭。
    assert!(
        !renderer.timing_enabled(),
        "DynamicTimestampPool must automatically fall back to Off after last capture retires"
    );

    unsafe { res.destroy_textures(&renderer.gpu) };
    renderer.destroy();
}
