//! `CustomViewportPass` v2 宿主契约离屏回归测试。
//!
//! 在 `UNBOUND_TEST_GPU=cpu`（Mesa Lavapipe）或原生 Vulkan 1.3 设备下验证：
//! - `ViewportDeviceContext` 受控上下文原语、内存类型查找与加锁 `with_single_time_cmd`；
//! - `on_attach`、`on_detach`、`vram_bytes` 的注册、替换、注销与 `Renderer::destroy` 确定性顺序；
//! - `ViewportFrameInfo` 帧序号、槽位、完成代次推进与只读 Bindless 视图透传；
//! - 两阶段 `pre_render` + `record_pass` 顺序与 `RenderTargetMode::ExternalGraph` 布局兜底。

use std::sync::{Arc, Mutex};

use ash::vk;
use unbound_gpu::custom_pass::{
    CustomViewportPass, RenderTargetMode, ViewportColorSpace, ViewportDeviceContext,
    ViewportFrameInfo, ViewportId, ViewportMsaa, ViewportPassContext, ViewportPrePassContext,
    ViewportRenderPassDesc,
};
use unbound_gpu::data::PassLayer;
use unbound_gpu::device::{GpuError, MemoryKind, gpu_test_guard, test_device};
use unbound_gpu::frame::{Camera, Renderer, SceneUpload};
use unbound_gpu::vram_inventory::{SwapchainVramMeta, VramCategory};

fn empty_scene(generation: u64) -> SceneUpload<'static> {
    SceneUpload {
        primitives: &[],
        transforms: &[],
        clips: &[],
        payloads: &[],
        generation,
        camera: Camera::ui((64.0, 64.0), 1.0),
        key_prefix: (PassLayer::Ui as u64) << 56,
        dirty_ranges: &[],
        aux_changed: false,
        backdrops: &[],
        canvas_camera: None,
        canvas_primitive_count: 0,
    }
}

/// 验证生命周期、显存计量与加锁一次性命令提交的自定义 Pass。
#[derive(Debug)]
struct LifecycleVramPass {
    id: ViewportId,
    label: String,
    buffer_size: u64,
    fail_attach: bool,
    buffer: Option<vk::Buffer>,
    memory: Option<vk::DeviceMemory>,
    allocated_bytes: u64,
    events: Arc<Mutex<Vec<String>>>,
}

impl LifecycleVramPass {
    fn new(
        id: ViewportId,
        label: &str,
        buffer_size: u64,
        fail_attach: bool,
        events: Arc<Mutex<Vec<String>>>,
    ) -> Self {
        Self {
            id,
            label: label.to_string(),
            buffer_size,
            fail_attach,
            buffer: None,
            memory: None,
            allocated_bytes: 0,
            events,
        }
    }
}

impl CustomViewportPass for LifecycleVramPass {
    fn viewport_id(&self) -> ViewportId {
        self.id
    }

    fn debug_label(&self) -> Option<&str> {
        Some(&self.label)
    }

    fn on_attach(&mut self, dev: &ViewportDeviceContext<'_>) -> Result<(), GpuError> {
        if self.fail_attach {
            return Err(GpuError::InvalidArgument("simulated attach failure".into()));
        }
        assert_ne!(dev.physical, vk::PhysicalDevice::null());
        assert!(dev.frames_in_flight >= 2);
        assert_ne!(dev.bindless_set_layout, vk::DescriptorSetLayout::null());
        assert!(dev.properties.limits.max_image_dimension2_d > 0);
        assert!(dev.memory_properties.memory_type_count > 0);
        let _ = (
            dev.instance,
            dev.graphics_queue_family,
            dev.khr_dynamic_rendering,
            dev.khr_synchronization2,
        );

        // SAFETY: 借助受控设备上下文分配设备本地缓冲区并通过加锁一次性命令填充。
        unsafe {
            let buffer = dev
                .device
                .create_buffer(
                    &vk::BufferCreateInfo::default()
                        .size(self.buffer_size)
                        .usage(vk::BufferUsageFlags::TRANSFER_DST)
                        .sharing_mode(vk::SharingMode::EXCLUSIVE),
                    None,
                )
                .map_err(GpuError::from)?;
            let req = dev.device.get_buffer_memory_requirements(buffer);
            let Some(type_index) =
                dev.memory_type_index_for_bits(req.memory_type_bits, MemoryKind::DeviceLocal)
            else {
                dev.device.destroy_buffer(buffer, None);
                return Err(GpuError::Allocation("no device-local memory".into()));
            };
            let memory = dev
                .device
                .allocate_memory(
                    &vk::MemoryAllocateInfo::default()
                        .allocation_size(req.size)
                        .memory_type_index(type_index),
                    None,
                )
                .map_err(GpuError::from)?;
            dev.device
                .bind_buffer_memory(buffer, memory, 0)
                .map_err(GpuError::from)?;
            dev.with_single_time_cmd(|device, cmd| {
                device.cmd_fill_buffer(cmd, buffer, 0, self.buffer_size, 0x1234_5678);
                Ok(())
            })?;
            self.buffer = Some(buffer);
            self.memory = Some(memory);
            self.allocated_bytes = req.size;
        }

        self.events
            .lock()
            .expect("lock")
            .push(format!("attach:{}", self.label));
        Ok(())
    }

    fn on_detach(&mut self, dev: &ViewportDeviceContext<'_>) {
        // SAFETY: 宿主保证在 `on_detach` 前已完成设备空闲或围栏同步。
        unsafe {
            if let Some(buffer) = self.buffer.take() {
                dev.device.destroy_buffer(buffer, None);
            }
            if let Some(memory) = self.memory.take() {
                dev.device.free_memory(memory, None);
            }
        }
        self.allocated_bytes = 0;
        self.events
            .lock()
            .expect("lock")
            .push(format!("detach:{}", self.label));
    }

    fn vram_bytes(&self) -> u64 {
        self.allocated_bytes
    }

    fn record_pass(&mut self, _ctx: &ViewportPassContext<'_>) {}
}

#[test]
fn lifecycle_attach_detach_replace_vram_and_destroy_are_deterministic() {
    let _guard = gpu_test_guard();
    let Some(gpu) = test_device() else {
        return;
    };
    let mut renderer = Renderer::new(gpu, 64, 64).expect("renderer");
    let events = Arc::new(Mutex::new(Vec::<String>::new()));

    // 1. 模拟 `on_attach` 失败：不得调用 `on_detach`，且不得注册成功。
    let fail_id = ViewportId::new(99);
    let fail_res = renderer.register_viewport_pass(Box::new(LifecycleVramPass::new(
        fail_id,
        "fail",
        1024,
        true,
        Arc::clone(&events),
    )));
    assert!(fail_res.is_err());
    assert!(renderer.viewport_ids().is_empty());
    assert!(events.lock().expect("lock").is_empty());

    // 2. 注册 Pass A 并核验 VRAM 汇总与快照盘点。
    let base_vram = renderer.custom_viewport_vram_bytes();
    let id = ViewportId::new(100);
    let buf_bytes = 256 * 1024;
    let _slot = renderer
        .register_viewport_pass(Box::new(LifecycleVramPass::new(
            id,
            "pass-a",
            buf_bytes,
            false,
            Arc::clone(&events),
        )))
        .expect("register pass-a");
    let after_a_vram = renderer.custom_viewport_vram_bytes();
    assert!(after_a_vram >= base_vram + buf_bytes);
    assert_eq!(
        renderer.memory_ledger(0).custom_viewport_bytes,
        after_a_vram
    );

    let snapshot = renderer.vram_inventory_snapshot(SwapchainVramMeta::default());
    let vp_entry = snapshot
        .resources
        .iter()
        .find(|r| {
            r.category == VramCategory::CustomViewport && r.debug_label.as_deref() == Some("pass-a")
        })
        .expect("pass-a in vram snapshot");
    assert!(vp_entry.allocation_bytes >= buf_bytes);

    // 3. 同一 ViewportId 替换为 Pass B：先 attach 新 Pass，再 detach 旧 Pass。
    let _slot_b = renderer
        .register_viewport_pass(Box::new(LifecycleVramPass::new(
            id,
            "pass-b",
            64 * 1024,
            false,
            Arc::clone(&events),
        )))
        .expect("replace with pass-b");
    assert_eq!(
        *events.lock().expect("lock"),
        vec!["attach:pass-a", "attach:pass-b", "detach:pass-a"]
    );

    // 4. 注销 Pass B：确定性触发 `on_detach` 且显存回落。
    renderer
        .unregister_viewport_pass(id)
        .expect("unregister pass-b");
    assert_eq!(renderer.custom_viewport_vram_bytes(), base_vram);
    assert_eq!(
        *events.lock().expect("lock"),
        vec![
            "attach:pass-a",
            "attach:pass-b",
            "detach:pass-a",
            "detach:pass-b"
        ]
    );

    // 5. 逆序注册两个 Pass，验证 `Renderer::destroy` 按 ViewportId 升序确定性 `on_detach` 且仅触发一次。
    renderer
        .register_viewport_pass(Box::new(LifecycleVramPass::new(
            ViewportId::new(102),
            "pass-102",
            4096,
            false,
            Arc::clone(&events),
        )))
        .expect("register 102");
    renderer
        .register_viewport_pass(Box::new(LifecycleVramPass::new(
            ViewportId::new(101),
            "pass-101",
            4096,
            false,
            Arc::clone(&events),
        )))
        .expect("register 101");

    renderer.destroy();
    assert_eq!(
        *events.lock().expect("lock"),
        vec![
            "attach:pass-a",
            "attach:pass-b",
            "detach:pass-a",
            "detach:pass-b",
            "attach:pass-102",
            "attach:pass-101",
            "detach:pass-101",
            "detach:pass-102",
        ]
    );
}

/// 验证两阶段 `pre_render` + `record_pass`、`ViewportFrameInfo` 透传与像素回读的自定义 Pass。
#[derive(Debug)]
struct TwoPhasePass {
    id: ViewportId,
    staging_buf: Option<vk::Buffer>,
    staging_mem: Option<vk::DeviceMemory>,
    phases: Arc<Mutex<Vec<&'static str>>>,
    frames: Arc<Mutex<Vec<ViewportFrameInfo>>>,
    last_pre_frame: Option<ViewportFrameInfo>,
    readback_marker: Arc<Mutex<u32>>,
}

impl CustomViewportPass for TwoPhasePass {
    fn viewport_id(&self) -> ViewportId {
        self.id
    }

    fn on_attach(&mut self, dev: &ViewportDeviceContext<'_>) -> Result<(), GpuError> {
        // SAFETY: 分配宿主可见缓冲区，用于验证 `pre_render` 在 Pass 外执行 `cmd_fill_buffer`。
        unsafe {
            let buf = dev
                .device
                .create_buffer(
                    &vk::BufferCreateInfo::default()
                        .size(16)
                        .usage(vk::BufferUsageFlags::TRANSFER_DST)
                        .sharing_mode(vk::SharingMode::EXCLUSIVE),
                    None,
                )
                .map_err(GpuError::from)?;
            let req = dev.device.get_buffer_memory_requirements(buf);
            let type_idx = dev
                .memory_type_index_for_bits(req.memory_type_bits, MemoryKind::HostVisible)
                .ok_or_else(|| GpuError::Allocation("no host-visible memory".into()))?;
            let mem = dev
                .device
                .allocate_memory(
                    &vk::MemoryAllocateInfo::default()
                        .allocation_size(req.size)
                        .memory_type_index(type_idx),
                    None,
                )
                .map_err(GpuError::from)?;
            dev.device
                .bind_buffer_memory(buf, mem, 0)
                .map_err(GpuError::from)?;
            self.staging_buf = Some(buf);
            self.staging_mem = Some(mem);
        }
        Ok(())
    }

    fn on_detach(&mut self, dev: &ViewportDeviceContext<'_>) {
        // SAFETY: 设备已空闲，映射读取 `pre_render` 写入的哨兵值并释放资源。
        unsafe {
            if let Some(mem) = self.staging_mem
                && let Ok(ptr) = dev
                    .device
                    .map_memory(mem, 0, 16, vk::MemoryMapFlags::empty())
            {
                let word = *(ptr.cast::<u32>());
                *self.readback_marker.lock().expect("lock") = word;
                dev.device.unmap_memory(mem);
            }
            if let Some(buf) = self.staging_buf.take() {
                dev.device.destroy_buffer(buf, None);
            }
            if let Some(mem) = self.staging_mem.take() {
                dev.device.free_memory(mem, None);
            }
        }
    }

    fn pre_render(&mut self, ctx: &ViewportPrePassContext<'_>) {
        assert_eq!(ctx.desc.color_space, ViewportColorSpace::SrgbEncodedUnorm8);
        assert_eq!(ctx.desc.target_mode, RenderTargetMode::HostManaged);
        assert_eq!(ctx.color_format, vk::Format::R8G8B8A8_UNORM);
        assert_ne!(ctx.frame.bindless_set, vk::DescriptorSet::null());
        assert_ne!(ctx.bindless_set_layout, vk::DescriptorSetLayout::null());

        if let Some(buf) = self.staging_buf {
            let marker = 0xCAFE_0000u32 + (ctx.frame.frame_index as u32);
            let mem_barrier = [vk::MemoryBarrier2::default()
                .src_stage_mask(vk::PipelineStageFlags2::TRANSFER)
                .src_access_mask(vk::AccessFlags2::TRANSFER_WRITE)
                .dst_stage_mask(vk::PipelineStageFlags2::HOST)
                .dst_access_mask(vk::AccessFlags2::HOST_READ)];
            // SAFETY: `pre_render` 位于 Dynamic Rendering Pass 之外，可安全录制传输与同步屏障。
            unsafe {
                ctx.device.cmd_fill_buffer(ctx.cmd, buf, 0, 16, marker);
                ctx.device.cmd_pipeline_barrier2(
                    ctx.cmd,
                    &vk::DependencyInfo::default().memory_barriers(&mem_barrier),
                );
            }
        }

        self.last_pre_frame = Some(ctx.frame);
        self.phases.lock().expect("lock").push("pre");
        self.frames.lock().expect("lock").push(ctx.frame);
    }

    fn record_pass(&mut self, ctx: &ViewportPassContext<'_>) {
        assert_eq!(self.last_pre_frame, Some(ctx.frame));
        let clear_att = vk::ClearAttachment {
            aspect_mask: vk::ImageAspectFlags::COLOR,
            color_attachment: 0,
            clear_value: vk::ClearValue {
                color: vk::ClearColorValue {
                    float32: [0.2, 0.6, 0.9, 1.0],
                },
            },
        };
        let clear_rect = vk::ClearRect {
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
        // SAFETY: `HostManaged` 模式下当前命令缓冲区已处于 Dynamic Rendering Pass 内。
        unsafe {
            ctx.device
                .cmd_clear_attachments(ctx.cmd, &[clear_att], &[clear_rect]);
        }
        self.phases.lock().expect("lock").push("record");
    }
}

#[test]
fn frame_info_generation_and_two_phase_pre_render_order_and_readback() {
    let _guard = gpu_test_guard();
    let Some(gpu) = test_device() else {
        return;
    };
    let frames_in_flight = gpu.frames_in_flight() as usize;
    let mut renderer = Renderer::new(gpu, 64, 64).expect("renderer");

    let phases = Arc::new(Mutex::new(Vec::<&'static str>::new()));
    let frames = Arc::new(Mutex::new(Vec::<ViewportFrameInfo>::new()));
    let readback_marker = Arc::new(Mutex::new(0u32));
    let id = ViewportId::new(200);

    renderer
        .register_viewport_pass(Box::new(TwoPhasePass {
            id,
            staging_buf: None,
            staging_mem: None,
            phases: Arc::clone(&phases),
            frames: Arc::clone(&frames),
            last_pre_frame: None,
            readback_marker: Arc::clone(&readback_marker),
        }))
        .expect("register two-phase pass");

    let mut desc = ViewportRenderPassDesc::new(id);
    desc.sample_count = ViewportMsaa::X1;
    desc.clear_color = [0.0, 0.0, 0.0, 1.0];
    renderer
        .sync_viewport_target(id, desc, Some((32, 24)))
        .expect("sync target");

    for step in 0..3u64 {
        renderer
            .render(&empty_scene(step + 1))
            .expect("render frame");
    }

    assert_eq!(
        *phases.lock().expect("lock"),
        vec!["pre", "record", "pre", "record", "pre", "record"]
    );
    let recorded_frames = frames.lock().expect("lock").clone();
    assert_eq!(recorded_frames.len(), 3);
    for (idx, info) in recorded_frames.iter().enumerate() {
        assert_eq!(info.frame_index, idx as u64);
        assert_eq!(info.frame_slot, idx % frames_in_flight);
        assert_eq!(info.completed_generation, (idx as u64) + 1);
        assert_ne!(info.bindless_set, vk::DescriptorSet::null());
    }

    let rb = renderer.readback_viewport_rgba8(id).expect("readback");
    let px = &rb.rgba8[0..4];
    assert!(px[0].abs_diff(51) <= 2, "expected R~51, got {}", px[0]);
    assert!(px[1].abs_diff(153) <= 2, "expected G~153, got {}", px[1]);
    assert!(px[2].abs_diff(230) <= 2, "expected B~230, got {}", px[2]);
    assert!(px[3] >= 250, "expected A~255, got {}", px[3]);

    renderer.destroy();
    assert_eq!(*readback_marker.lock().expect("lock"), 0xCAFE_0002);
}

/// 验证 `RenderTargetMode::ExternalGraph` 下由外部引擎自管 Dynamic Rendering 并由宿主兜底后置屏障。
#[derive(Debug)]
struct ExternalGraphPass {
    id: ViewportId,
}

impl CustomViewportPass for ExternalGraphPass {
    fn viewport_id(&self) -> ViewportId {
        self.id
    }

    fn render_pass_desc(&self) -> ViewportRenderPassDesc {
        let mut desc = ViewportRenderPassDesc::new(self.id);
        desc.target_mode = RenderTargetMode::ExternalGraph;
        desc
    }

    fn record_pass(&mut self, ctx: &ViewportPassContext<'_>) {
        assert_eq!(ctx.desc.target_mode, RenderTargetMode::ExternalGraph);
        let clear_color = vk::ClearValue {
            color: vk::ClearColorValue {
                float32: [0.25, 0.75, 0.5, 1.0],
            },
        };
        let color_att = [vk::RenderingAttachmentInfo::default()
            .image_view(ctx.resolve_view)
            .image_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)
            .load_op(vk::AttachmentLoadOp::CLEAR)
            .store_op(vk::AttachmentStoreOp::STORE)
            .clear_value(clear_color)];
        let render_area = vk::Rect2D {
            offset: vk::Offset2D { x: 0, y: 0 },
            extent: vk::Extent2D {
                width: ctx.extent.0,
                height: ctx.extent.1,
            },
        };
        let info = vk::RenderingInfo::default()
            .render_area(render_area)
            .layer_count(1)
            .color_attachments(&color_att);

        // SAFETY: `ExternalGraph` 模式下宿主未开启 Dynamic Rendering，由外部 Pass 自行起止。
        unsafe {
            ctx.device.cmd_begin_rendering(ctx.cmd, &info);
            ctx.device.cmd_end_rendering(ctx.cmd);
        }
    }
}

#[test]
fn external_graph_mode_records_own_dynamic_rendering_and_host_transitions_for_readback() {
    let _guard = gpu_test_guard();
    let Some(gpu) = test_device() else {
        return;
    };
    let mut renderer = Renderer::new(gpu, 64, 64).expect("renderer");
    let id = ViewportId::new(300);
    let slot = renderer
        .register_viewport_pass(Box::new(ExternalGraphPass { id }))
        .expect("register external graph pass");

    let mut desc = ViewportRenderPassDesc::new(id);
    desc.target_mode = RenderTargetMode::ExternalGraph;
    renderer
        .sync_viewport_target(id, desc, Some((24, 24)))
        .expect("sync external graph");

    renderer.render(&empty_scene(1)).expect("render");
    assert_eq!(renderer.viewport_bindless_slot(id), Some(slot));

    let rb = renderer.readback_viewport_rgba8(id).expect("readback");
    let px = &rb.rgba8[0..4];
    assert!(px[0].abs_diff(64) <= 2, "expected R~64, got {}", px[0]);
    assert!(px[1].abs_diff(191) <= 2, "expected G~191, got {}", px[1]);
    assert!(px[2].abs_diff(128) <= 2, "expected B~128, got {}", px[2]);
    assert!(px[3] >= 250, "expected A~255, got {}", px[3]);

    renderer.destroy();
}
