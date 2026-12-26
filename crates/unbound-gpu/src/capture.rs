use ash::vk;

use crate::custom_pass::ViewportId;
use crate::data::{
    DrawIndirectCommand, GpuClipNode, GpuPayload, GpuPrimitiveInstance, GpuTransform,
};
use crate::device::{Gpu, GpuError, MemoryKind};
use crate::frame::{BackdropRequest, Camera, RenderTarget};
use crate::timing::{DynamicTimestampPool, FrameTiming};

pub const CAPTURE_SCHEMA_VERSION: u32 = 1;

pub const SINGLE_FRAME_RT_BUDGET_1080P_BYTES: u64 = 64 * 1024 * 1024;

pub const SINGLE_FRAME_RT_BUDGET_4K_BYTES: u64 = 96 * 1024 * 1024;

pub const SINGLE_FRAME_4K_MAX_FULL_RES_ANCHORS: usize = 3;

pub const SINGLE_FRAME_4K_PIXEL_THRESHOLD: u64 = 1920 * 1080 + 1;

pub const CAPTURE_STORE_MAX_BYTES: u64 = 128 * 1024 * 1024;

pub const INDIRECT_READBACK_BYTES_PER_PASS: u64 = 256;

pub const MAX_INDIRECT_READBACK_COMMANDS: usize = 16;

pub const PREVIEW_SLOT_COUNT: usize = 2;

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum CaptureMode {
    #[default]
    Off,
    TimingOnly,
    Inspect,
}

impl CaptureMode {
    #[must_use]
    pub const fn records_timing(self) -> bool {
        !matches!(self, Self::Off)
    }

    #[must_use]
    pub const fn captures_rt(self) -> bool {
        matches!(self, Self::Inspect)
    }
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum CaptureTrigger {
    #[default]
    Manual,
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum GpuMetricAvailability {
    Available,
    #[default]
    Unavailable,
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct DualLayerEpoch {
    pub device_epoch: u64,
    pub surface_epoch: u64,
}

impl DualLayerEpoch {
    #[must_use]
    pub const fn new(device_epoch: u64, surface_epoch: u64) -> Self {
        Self {
            device_epoch,
            surface_epoch,
        }
    }

    #[must_use]
    pub const fn is_device_invalidated(self, current: Self) -> bool {
        self.device_epoch != current.device_epoch
    }

    #[must_use]
    pub const fn is_surface_resized(self, current: Self) -> bool {
        self.device_epoch == current.device_epoch && self.surface_epoch != current.surface_epoch
    }
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum DiagnosticViewMode {
    #[default]
    Normal,
    Overdraw,
    Wireframe,
    ClipBounds,
    OpaqueCore,
    PassIsolation {
        pass_index: u32,
    },
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum DiagnosticSurface {
    #[default]
    FrozenCanvas,
    LiveViewport,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum PixelRejectReason {
    EarlyZ,
    Clipped,
    Culled,
    ZeroAlpha,
    Scissor,
}

#[derive(Clone, Debug, PartialEq)]
pub enum PixelHistoryKind {
    UiPrimitive {
        primitive_index: u32,
        node_id: Option<u64>,
        prim_type: u8,
        blend_mode: u8,
        passed: bool,
        reject_reason: Option<PixelRejectReason>,
    },
    BackdropComposite {
        split_z: u16,
        backdrop_index: u32,
    },
    CustomViewportOpaque {
        viewport_id: ViewportId,
        debug_label: String,
        uv: [f32; 2],
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct PixelHistoryEntry {
    pub event_id: u32,
    pub kind: PixelHistoryKind,
    pub before_rgba: [f32; 4],
    pub after_rgba: [f32; 4],
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum PreviewSlotSource {
    VramResource {
        resource_id: u64,
    },
    CapturedRt {
        capture_id: u64,
        snapshot_index: usize,
    },
    ReplayedTarget {
        capture_id: u64,
        event_id: u32,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct PreviewSlotBinding {
    pub slot_index: u8,
    pub source: PreviewSlotSource,
    pub bindless_slot: Option<u32>,
    pub extent: (u32, u32),
    pub is_depth: bool,
    pub uv_min: [f32; 2],
    pub uv_max: [f32; 2],
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PassEventKind {
    FrameRoot,
    Upload,
    Scatter,
    CustomViewport {
        viewport_id: ViewportId,
        debug_label: String,
    },
    CustomViewportPreRender {
        viewport_id: ViewportId,
    },
    CustomViewportRecordPass {
        viewport_id: ViewportId,
    },
    Cull {
        pass_index: u32,
    },
    Sort {
        pass_index: u32,
    },
    Indirect {
        pass_index: u32,
    },
    CanvasPass {
        pass_index: u32,
    },
    UiPass {
        pass_index: u32,
        min_z: u32,
        max_z: u32,
    },
    BackdropBlur {
        split_z: u16,
    },
    BackdropComposite {
        split_z: u16,
    },
    PresentBlit,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct IndirectDrawReadback {
    pub pass_index: u32,
    pub draw_count: u32,
    pub visible_primitives: u32,
    pub commands: Vec<DrawIndirectCommand>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PassEventNode {
    pub event_id: u32,
    pub parent_id: Option<u32>,
    pub name: String,
    pub kind: PassEventKind,
    pub start_mark: Option<u32>,
    pub end_mark: Option<u32>,
    pub gpu_ms: Option<f32>,
    pub primitive_start: u32,
    pub primitive_count: u32,
    pub indirect: Option<IndirectDrawReadback>,
    pub rt_snapshot_indices: Vec<usize>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RtAnchorKind {
    CustomViewportColor {
        viewport_id: ViewportId,
        debug_label: String,
    },
    CustomViewportDepth {
        viewport_id: ViewportId,
        debug_label: String,
    },
    BackdropPreComposite {
        split_z: u16,
    },
    FinalColor,
    FinalDepth,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RtSnapshotMeta {
    pub anchor: RtAnchorKind,
    pub event_id: u32,
    pub width: u32,
    pub height: u32,
    pub format: vk::Format,
    pub is_depth: bool,
    pub allocation_bytes: u64,
}

#[derive(Debug)]
pub struct CapturedRtTexture {
    pub meta: RtSnapshotMeta,
    pub image: vk::Image,
    pub memory: vk::DeviceMemory,
    pub view: vk::ImageView,
    pub layout: vk::ImageLayout,
}

impl CapturedRtTexture {
    pub unsafe fn destroy(&self, gpu: &Gpu) {
        // SAFETY: 调用方保证已无在飞 GPU 引用。
        unsafe {
            gpu.device.destroy_image_view(self.view, None);
            gpu.device.destroy_image(self.image, None);
            gpu.device.free_memory(self.memory, None);
        }
    }

    pub fn readback_depth_f32(&self, gpu: &Gpu) -> Result<Vec<f32>, GpuError> {
        if !self.meta.is_depth {
            return Err(GpuError::InvalidArgument(
                "readback_depth_f32 requires a depth RT snapshot".to_string(),
            ));
        }
        let pixel_count = (self.meta.width as usize).saturating_mul(self.meta.height as usize);
        let byte_size = (pixel_count as u64).saturating_mul(4);
        let bytes = self.readback_raw_bytes(gpu, vk::ImageAspectFlags::DEPTH, byte_size)?;
        let mut out = Vec::with_capacity(pixel_count);
        for chunk in bytes.chunks_exact(4) {
            out.push(f32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]));
        }
        Ok(out)
    }

    pub fn readback_color_bytes(&self, gpu: &Gpu) -> Result<Vec<u8>, GpuError> {
        if self.meta.is_depth {
            return Err(GpuError::InvalidArgument(
                "readback_color_bytes requires a color RT snapshot".to_string(),
            ));
        }
        let bpp: u64 = match self.meta.format {
            vk::Format::R16G16B16A16_SFLOAT => 8,
            _ => 4,
        };
        let byte_size = u64::from(self.meta.width)
            .saturating_mul(u64::from(self.meta.height))
            .saturating_mul(bpp);
        self.readback_raw_bytes(gpu, vk::ImageAspectFlags::COLOR, byte_size)
    }

    fn readback_raw_bytes(
        &self,
        gpu: &Gpu,
        aspect: vk::ImageAspectFlags,
        byte_size: u64,
    ) -> Result<Vec<u8>, GpuError> {
        if byte_size == 0 {
            return Ok(Vec::new());
        }
        let staging = gpu.create_buffer(
            byte_size,
            vk::BufferUsageFlags::TRANSFER_DST,
            MemoryKind::HostVisible,
            "capture-rt-readback",
        )?;
        let pool_info = vk::CommandPoolCreateInfo::default()
            .queue_family_index(gpu.families.graphics)
            .flags(vk::CommandPoolCreateFlags::TRANSIENT);
        // SAFETY: 临时短命命令池，用于单次离屏回读并在函数返回前销毁。
        let pool = unsafe { gpu.device.create_command_pool(&pool_info, None) }
            .map_err(GpuError::Vulkan)?;
        let alloc_info = vk::CommandBufferAllocateInfo::default()
            .command_pool(pool)
            .level(vk::CommandBufferLevel::PRIMARY)
            .command_buffer_count(1);
        let cmd_res = unsafe { gpu.device.allocate_command_buffers(&alloc_info) };
        let cmd = match cmd_res {
            Ok(list) => list[0],
            Err(err) => {
                unsafe { gpu.device.destroy_command_pool(pool, None) };
                unsafe {
                    gpu.destroy_buffer(&staging);
                }
                return Err(GpuError::Vulkan(err));
            }
        };
        let fence_res = unsafe {
            gpu.device
                .create_fence(&vk::FenceCreateInfo::default(), None)
        };
        let fence = match fence_res {
            Ok(f) => f,
            Err(err) => {
                unsafe { gpu.device.destroy_command_pool(pool, None) };
                unsafe {
                    gpu.destroy_buffer(&staging);
                }
                return Err(GpuError::Vulkan(err));
            }
        };

        let copy_result: Result<Vec<u8>, GpuError> = (|| {
            // SAFETY: 单次提交命令缓冲区，读取已落盘的离屏快照图像并恢复原布局。
            unsafe {
                gpu.device.begin_command_buffer(
                    cmd,
                    &vk::CommandBufferBeginInfo::default()
                        .flags(vk::CommandBufferUsageFlags::ONE_TIME_SUBMIT),
                )?;
                if self.layout != vk::ImageLayout::TRANSFER_SRC_OPTIMAL {
                    let to_src = [vk::ImageMemoryBarrier2::default()
                        .src_stage_mask(vk::PipelineStageFlags2::ALL_COMMANDS)
                        .src_access_mask(vk::AccessFlags2::MEMORY_WRITE)
                        .dst_stage_mask(vk::PipelineStageFlags2::TRANSFER)
                        .dst_access_mask(vk::AccessFlags2::TRANSFER_READ)
                        .old_layout(self.layout)
                        .new_layout(vk::ImageLayout::TRANSFER_SRC_OPTIMAL)
                        .image(self.image)
                        .subresource_range(vk::ImageSubresourceRange {
                            aspect_mask: aspect,
                            base_mip_level: 0,
                            level_count: 1,
                            base_array_layer: 0,
                            layer_count: 1,
                        })];
                    gpu.device.cmd_pipeline_barrier2(
                        cmd,
                        &vk::DependencyInfo::default().image_memory_barriers(&to_src),
                    );
                }
                let region = [vk::BufferImageCopy::default()
                    .buffer_offset(0)
                    .buffer_row_length(0)
                    .buffer_image_height(0)
                    .image_subresource(vk::ImageSubresourceLayers {
                        aspect_mask: aspect,
                        mip_level: 0,
                        base_array_layer: 0,
                        layer_count: 1,
                    })
                    .image_extent(vk::Extent3D {
                        width: self.meta.width,
                        height: self.meta.height,
                        depth: 1,
                    })];
                gpu.device.cmd_copy_image_to_buffer(
                    cmd,
                    self.image,
                    vk::ImageLayout::TRANSFER_SRC_OPTIMAL,
                    staging.raw,
                    &region,
                );
                if self.layout != vk::ImageLayout::TRANSFER_SRC_OPTIMAL {
                    let restore = [vk::ImageMemoryBarrier2::default()
                        .src_stage_mask(vk::PipelineStageFlags2::TRANSFER)
                        .src_access_mask(vk::AccessFlags2::TRANSFER_READ)
                        .dst_stage_mask(vk::PipelineStageFlags2::FRAGMENT_SHADER)
                        .dst_access_mask(vk::AccessFlags2::SHADER_SAMPLED_READ)
                        .old_layout(vk::ImageLayout::TRANSFER_SRC_OPTIMAL)
                        .new_layout(self.layout)
                        .image(self.image)
                        .subresource_range(vk::ImageSubresourceRange {
                            aspect_mask: aspect,
                            base_mip_level: 0,
                            level_count: 1,
                            base_array_layer: 0,
                            layer_count: 1,
                        })];
                    gpu.device.cmd_pipeline_barrier2(
                        cmd,
                        &vk::DependencyInfo::default().image_memory_barriers(&restore),
                    );
                }
                gpu.device.end_command_buffer(cmd)?;
                let cmd_infos = [vk::CommandBufferSubmitInfo::default().command_buffer(cmd)];
                let submit = vk::SubmitInfo2::default().command_buffer_infos(&cmd_infos);
                gpu.submit_graphics_queue2(&[submit], fence)?;
                gpu.device.wait_for_fences(&[fence], true, u64::MAX)?;
            }
            let ptr = staging.host_ptr(0).ok_or_else(|| {
                GpuError::InvalidArgument("staging buffer is not host mapped".to_string())
            })?;
            // SAFETY: 围栏已等待完成且 `staging` 映射至少 `byte_size` 字节。
            let slice = unsafe { core::slice::from_raw_parts(ptr, byte_size as usize) };
            Ok(slice.to_vec())
        })();

        // SAFETY: 围栏已完成（或提交前即报错），安全释放临时命令池、围栏与暂存缓冲。
        unsafe {
            gpu.device.destroy_fence(fence, None);
            gpu.device.destroy_command_pool(pool, None);
        }
        unsafe {
            gpu.destroy_buffer(&staging);
        }
        copy_result
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StaleResourceWarning {
    pub resource_label: String,
    pub captured_generation: u64,
    pub current_generation: Option<u64>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FrozenExternalResourceRef {
    pub slot: u32,
    pub label: String,
    pub generation: u64,
    pub content_generation: u64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct FrozenSceneData {
    pub primitives: Vec<GpuPrimitiveInstance>,
    pub transforms: Vec<GpuTransform>,
    pub clips: Vec<GpuClipNode>,
    pub payloads: Vec<GpuPayload>,
    pub backdrops: Vec<BackdropRequest>,
    pub camera: Camera,
    pub canvas_camera: Option<Camera>,
    pub canvas_primitive_count: u32,
    pub key_prefix: u64,
    pub viewport_extent: (u32, u32),
    pub external_resources: Vec<FrozenExternalResourceRef>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct RenderFrameCapture {
    pub schema_version: u32,
    pub trigger: CaptureTrigger,
    pub mode: CaptureMode,
    pub frame_index: u64,
    pub epoch: DualLayerEpoch,
    pub viewport_extent: (u32, u32),
    pub gpu_timing_availability: GpuMetricAvailability,
    pub timestamps_truncated: bool,
    pub used_timestamp_marks: u32,
    pub viewport_resized_since_capture: bool,
    pub stale_resources: Vec<StaleResourceWarning>,
    pub frame_timing: Option<FrameTiming>,
    pub total_gpu_ms: Option<f32>,
    pub events: Vec<PassEventNode>,
    pub rt_snapshots: Vec<RtSnapshotMeta>,
    pub rt_snapshot_bytes: u64,
    pub rt_budget_truncated: bool,
    pub used_swapchain_mirror: bool,
    pub frozen_scene: Option<FrozenSceneData>,
}

impl RenderFrameCapture {
    #[must_use]
    pub fn unavailable(
        mode: CaptureMode,
        frame_index: u64,
        epoch: DualLayerEpoch,
        viewport_extent: (u32, u32),
    ) -> Self {
        Self {
            schema_version: CAPTURE_SCHEMA_VERSION,
            trigger: CaptureTrigger::Manual,
            mode,
            frame_index,
            epoch,
            viewport_extent,
            gpu_timing_availability: GpuMetricAvailability::Unavailable,
            timestamps_truncated: false,
            used_timestamp_marks: 0,
            viewport_resized_since_capture: false,
            stale_resources: Vec::new(),
            frame_timing: None,
            total_gpu_ms: None,
            events: Vec::new(),
            rt_snapshots: Vec::new(),
            rt_snapshot_bytes: 0,
            rt_budget_truncated: false,
            used_swapchain_mirror: false,
            frozen_scene: None,
        }
    }

    #[must_use]
    pub fn total_indirect_draw_count(&self) -> Option<u32> {
        let mut saw_any = false;
        let mut total = 0u32;
        for ev in &self.events {
            if let Some(ind) = &ev.indirect {
                saw_any = true;
                total = total.saturating_add(ind.draw_count);
            }
        }
        saw_any.then_some(total)
    }
}

#[derive(Debug)]
pub struct FrameCaptureResult {
    pub capture: RenderFrameCapture,
    pub rt_textures: Vec<CapturedRtTexture>,
}

impl FrameCaptureResult {
    pub unsafe fn destroy_textures(&mut self, gpu: &Gpu) {
        for tex in self.rt_textures.drain(..) {
            // SAFETY: 调用方保证已无在飞引用。
            unsafe { tex.destroy(gpu) };
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct RtCaptureBudget {
    max_bytes: u64,
    max_anchors: Option<usize>,
    used_bytes: u64,
    used_anchors: usize,
    truncated: bool,
}

impl RtCaptureBudget {
    #[must_use]
    pub const fn for_viewport(width: u32, height: u32) -> Self {
        let pixels = (width as u64).saturating_mul(height as u64);
        if pixels >= SINGLE_FRAME_4K_PIXEL_THRESHOLD {
            Self {
                max_bytes: SINGLE_FRAME_RT_BUDGET_4K_BYTES,
                max_anchors: Some(SINGLE_FRAME_4K_MAX_FULL_RES_ANCHORS),
                used_bytes: 0,
                used_anchors: 0,
                truncated: false,
            }
        } else {
            Self {
                max_bytes: SINGLE_FRAME_RT_BUDGET_1080P_BYTES,
                max_anchors: None,
                used_bytes: 0,
                used_anchors: 0,
                truncated: false,
            }
        }
    }

    pub fn try_reserve(&mut self, bytes: u64) -> bool {
        if let Some(limit) = self.max_anchors
            && self.used_anchors >= limit
        {
            self.truncated = true;
            return false;
        }
        let next_bytes = self.used_bytes.saturating_add(bytes);
        if next_bytes > self.max_bytes {
            self.truncated = true;
            return false;
        }
        self.used_bytes = next_bytes;
        self.used_anchors += 1;
        true
    }

    #[must_use]
    pub const fn max_bytes(&self) -> u64 {
        self.max_bytes
    }

    #[must_use]
    pub const fn max_anchors(&self) -> Option<usize> {
        self.max_anchors
    }

    #[must_use]
    pub const fn used_bytes(&self) -> u64 {
        self.used_bytes
    }

    #[must_use]
    pub const fn used_anchors(&self) -> usize {
        self.used_anchors
    }

    #[must_use]
    pub const fn is_truncated(&self) -> bool {
        self.truncated
    }
}

#[must_use]
pub const fn estimate_rt_bytes(width: u32, height: u32, format: vk::Format) -> u64 {
    let bpp: u64 = match format {
        vk::Format::R16G16B16A16_SFLOAT => 8,
        vk::Format::R8_UNORM => 1,
        _ => 4,
    };
    (width as u64)
        .saturating_mul(height as u64)
        .saturating_mul(bpp)
}

#[must_use]
pub fn derive_frame_timing_from_events(events: &[PassEventNode]) -> Option<FrameTiming> {
    if events.is_empty() {
        return None;
    }
    let mut scatter_dur = 0.0f32;
    let mut cull_dur = 0.0f32;
    let mut sort_dur = 0.0f32;
    let mut indirect_dur = 0.0f32;
    let mut graphics_dur = 0.0f32;
    let mut root_total: Option<f32> = None;
    let mut any_gpu_ms = false;

    for ev in events {
        let Some(ms) = ev.gpu_ms else {
            continue;
        };
        any_gpu_ms = true;
        let clamped = ms.max(0.0);
        match ev.kind {
            PassEventKind::FrameRoot => {
                root_total = Some(clamped);
            }
            PassEventKind::Upload | PassEventKind::Scatter => {
                scatter_dur += clamped;
            }
            PassEventKind::Cull { .. } => {
                cull_dur += clamped;
            }
            PassEventKind::Sort { .. } => {
                sort_dur += clamped;
            }
            PassEventKind::Indirect { .. } => {
                indirect_dur += clamped;
            }
            PassEventKind::CustomViewport { .. }
            | PassEventKind::CanvasPass { .. }
            | PassEventKind::UiPass { .. }
            | PassEventKind::BackdropBlur { .. }
            | PassEventKind::BackdropComposite { .. }
            | PassEventKind::PresentBlit => {
                graphics_dur += clamped;
            }
            PassEventKind::CustomViewportPreRender { .. }
            | PassEventKind::CustomViewportRecordPass { .. } => {}
        }
    }

    if !any_gpu_ms {
        return None;
    }

    let scatter_cum = scatter_dur;
    let cull_cum = scatter_cum + cull_dur;
    let sort_cum = cull_cum + sort_dur;
    let indirect_cum = sort_cum + indirect_dur;
    let sum_graphics_cum = indirect_cum + graphics_dur;
    let total_ms = root_total.map_or(sum_graphics_cum, |r| r.max(sum_graphics_cum));

    Some(FrameTiming {
        scatter_ms: scatter_cum,
        cull_ms: cull_cum,
        sort_ms: sort_cum,
        indirect_ms: indirect_cum,
        graphics_ms: total_ms,
        total_ms,
    })
}

#[derive(Debug)]
pub(crate) struct FrameRtCollector {
    pub(crate) budget: RtCaptureBudget,
    pub(crate) textures: Vec<CapturedRtTexture>,
}

impl FrameRtCollector {
    pub(crate) const fn new(width: u32, height: u32) -> Self {
        Self {
            budget: RtCaptureBudget::for_viewport(width, height),
            textures: Vec::new(),
        }
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "Vulkan command recording and capture context forward multiple borrowed handles and metadata"
    )]
    pub(crate) unsafe fn record_copy_anchor(
        &mut self,
        gpu: &Gpu,
        cmd: vk::CommandBuffer,
        anchor: RtAnchorKind,
        event_id: u32,
        src_image: vk::Image,
        src_layout: vk::ImageLayout,
        restore_layout: vk::ImageLayout,
        width: u32,
        height: u32,
        format: vk::Format,
        is_depth: bool,
    ) -> Result<Option<usize>, GpuError> {
        if width == 0 || height == 0 {
            return Ok(None);
        }
        let est_bytes = estimate_rt_bytes(width, height, format);
        if !self.budget.try_reserve(est_bytes) {
            return Ok(None);
        }
        let dst_usage = if is_depth {
            vk::ImageUsageFlags::TRANSFER_DST | vk::ImageUsageFlags::TRANSFER_SRC
        } else {
            vk::ImageUsageFlags::TRANSFER_DST
                | vk::ImageUsageFlags::TRANSFER_SRC
                | vk::ImageUsageFlags::SAMPLED
        };
        // SAFETY: 创建自有离屏快照图像、视图与显存，所有权移交 `self.textures`。
        let (dst_image, dst_memory, dst_view, allocation_bytes) = unsafe {
            RenderTarget::create_image_sized(gpu, width, height, format, dst_usage, is_depth)?
        };

        let aspect = if is_depth {
            vk::ImageAspectFlags::DEPTH
        } else {
            vk::ImageAspectFlags::COLOR
        };
        let final_dst_layout = if is_depth {
            vk::ImageLayout::TRANSFER_SRC_OPTIMAL
        } else {
            vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL
        };

        // SAFETY: 命令缓冲区由当前帧独占，源图像与目标图像布局按规范严格配对转换。
        unsafe {
            let pre_barriers = [
                vk::ImageMemoryBarrier2::default()
                    .src_stage_mask(vk::PipelineStageFlags2::ALL_COMMANDS)
                    .src_access_mask(
                        vk::AccessFlags2::COLOR_ATTACHMENT_WRITE
                            | vk::AccessFlags2::DEPTH_STENCIL_ATTACHMENT_WRITE
                            | vk::AccessFlags2::SHADER_WRITE
                            | vk::AccessFlags2::TRANSFER_WRITE,
                    )
                    .dst_stage_mask(vk::PipelineStageFlags2::TRANSFER)
                    .dst_access_mask(vk::AccessFlags2::TRANSFER_READ)
                    .old_layout(src_layout)
                    .new_layout(vk::ImageLayout::TRANSFER_SRC_OPTIMAL)
                    .image(src_image)
                    .subresource_range(vk::ImageSubresourceRange {
                        aspect_mask: aspect,
                        base_mip_level: 0,
                        level_count: 1,
                        base_array_layer: 0,
                        layer_count: 1,
                    }),
                vk::ImageMemoryBarrier2::default()
                    .src_stage_mask(vk::PipelineStageFlags2::TOP_OF_PIPE)
                    .src_access_mask(vk::AccessFlags2::NONE)
                    .dst_stage_mask(vk::PipelineStageFlags2::TRANSFER)
                    .dst_access_mask(vk::AccessFlags2::TRANSFER_WRITE)
                    .old_layout(vk::ImageLayout::UNDEFINED)
                    .new_layout(vk::ImageLayout::TRANSFER_DST_OPTIMAL)
                    .image(dst_image)
                    .subresource_range(vk::ImageSubresourceRange {
                        aspect_mask: aspect,
                        base_mip_level: 0,
                        level_count: 1,
                        base_array_layer: 0,
                        layer_count: 1,
                    }),
            ];
            gpu.device.cmd_pipeline_barrier2(
                cmd,
                &vk::DependencyInfo::default().image_memory_barriers(&pre_barriers),
            );

            let region = [vk::ImageCopy::default()
                .src_subresource(vk::ImageSubresourceLayers {
                    aspect_mask: aspect,
                    mip_level: 0,
                    base_array_layer: 0,
                    layer_count: 1,
                })
                .dst_subresource(vk::ImageSubresourceLayers {
                    aspect_mask: aspect,
                    mip_level: 0,
                    base_array_layer: 0,
                    layer_count: 1,
                })
                .extent(vk::Extent3D {
                    width,
                    height,
                    depth: 1,
                })];
            gpu.device.cmd_copy_image(
                cmd,
                src_image,
                vk::ImageLayout::TRANSFER_SRC_OPTIMAL,
                dst_image,
                vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                &region,
            );

            let mut post_barriers = Vec::with_capacity(2);
            if restore_layout != vk::ImageLayout::TRANSFER_SRC_OPTIMAL {
                let (dst_stage, dst_access) = match restore_layout {
                    vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL => (
                        vk::PipelineStageFlags2::FRAGMENT_SHADER,
                        vk::AccessFlags2::SHADER_SAMPLED_READ,
                    ),
                    vk::ImageLayout::DEPTH_ATTACHMENT_OPTIMAL => (
                        vk::PipelineStageFlags2::EARLY_FRAGMENT_TESTS
                            | vk::PipelineStageFlags2::LATE_FRAGMENT_TESTS,
                        vk::AccessFlags2::DEPTH_STENCIL_ATTACHMENT_READ
                            | vk::AccessFlags2::DEPTH_STENCIL_ATTACHMENT_WRITE,
                    ),
                    _ => (
                        vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT,
                        vk::AccessFlags2::COLOR_ATTACHMENT_READ
                            | vk::AccessFlags2::COLOR_ATTACHMENT_WRITE,
                    ),
                };
                post_barriers.push(
                    vk::ImageMemoryBarrier2::default()
                        .src_stage_mask(vk::PipelineStageFlags2::TRANSFER)
                        .src_access_mask(vk::AccessFlags2::TRANSFER_READ)
                        .dst_stage_mask(dst_stage)
                        .dst_access_mask(dst_access)
                        .old_layout(vk::ImageLayout::TRANSFER_SRC_OPTIMAL)
                        .new_layout(restore_layout)
                        .image(src_image)
                        .subresource_range(vk::ImageSubresourceRange {
                            aspect_mask: aspect,
                            base_mip_level: 0,
                            level_count: 1,
                            base_array_layer: 0,
                            layer_count: 1,
                        }),
                );
            }
            post_barriers.push(
                vk::ImageMemoryBarrier2::default()
                    .src_stage_mask(vk::PipelineStageFlags2::TRANSFER)
                    .src_access_mask(vk::AccessFlags2::TRANSFER_WRITE)
                    .dst_stage_mask(if is_depth {
                        vk::PipelineStageFlags2::TRANSFER
                    } else {
                        vk::PipelineStageFlags2::FRAGMENT_SHADER
                    })
                    .dst_access_mask(if is_depth {
                        vk::AccessFlags2::TRANSFER_READ
                    } else {
                        vk::AccessFlags2::SHADER_SAMPLED_READ
                    })
                    .old_layout(vk::ImageLayout::TRANSFER_DST_OPTIMAL)
                    .new_layout(final_dst_layout)
                    .image(dst_image)
                    .subresource_range(vk::ImageSubresourceRange {
                        aspect_mask: aspect,
                        base_mip_level: 0,
                        level_count: 1,
                        base_array_layer: 0,
                        layer_count: 1,
                    }),
            );
            gpu.device.cmd_pipeline_barrier2(
                cmd,
                &vk::DependencyInfo::default().image_memory_barriers(&post_barriers),
            );
        }

        let snapshot_idx = self.textures.len();
        self.textures.push(CapturedRtTexture {
            meta: RtSnapshotMeta {
                anchor,
                event_id,
                width,
                height,
                format,
                is_depth,
                allocation_bytes,
            },
            image: dst_image,
            memory: dst_memory,
            view: dst_view,
            layout: final_dst_layout,
        });
        Ok(Some(snapshot_idx))
    }
}

#[derive(Copy, Clone, Debug)]
pub(crate) struct PassScopeToken {
    pub(crate) event_id: u32,
    prev_parent: Option<u32>,
    end_stage: vk::PipelineStageFlags,
}

#[derive(Debug)]
pub(crate) struct CaptureSink<'a> {
    gpu: &'a Gpu,
    cmd: vk::CommandBuffer,
    frame_slot: usize,
    mode: CaptureMode,
    pool: &'a mut DynamicTimestampPool,
    rt_collector: &'a mut FrameRtCollector,
    current_parent: Option<u32>,
}

impl<'a> CaptureSink<'a> {
    pub(crate) fn new(
        gpu: &'a Gpu,
        cmd: vk::CommandBuffer,
        frame_slot: usize,
        mode: CaptureMode,
        pool: &'a mut DynamicTimestampPool,
        rt_collector: &'a mut FrameRtCollector,
        parent: Option<u32>,
    ) -> Self {
        Self {
            gpu,
            cmd,
            frame_slot,
            mode,
            pool,
            rt_collector,
            current_parent: parent,
        }
    }

    #[must_use]
    pub(crate) const fn is_inspect(&self) -> bool {
        self.mode.captures_rt()
    }

    pub(crate) fn begin_scope(
        &mut self,
        name: impl Into<String>,
        kind: PassEventKind,
        start_stage: vk::PipelineStageFlags,
        end_stage: vk::PipelineStageFlags,
        primitive_start: u32,
        primitive_count: u32,
    ) -> PassScopeToken {
        // SAFETY: `cmd` 由本帧独占录制且属于 `gpu`。
        let start_mark = unsafe {
            self.pool
                .write_mark(self.gpu, self.cmd, self.frame_slot, start_stage)
        };
        let event_id = self.pool.push_event(
            self.frame_slot,
            self.current_parent,
            name.into(),
            kind,
            start_mark,
            primitive_start,
            primitive_count,
        );
        let prev_parent = self.current_parent;
        self.current_parent = Some(event_id);
        PassScopeToken {
            event_id,
            prev_parent,
            end_stage,
        }
    }

    pub(crate) fn end_scope(&mut self, token: PassScopeToken) {
        // SAFETY: `cmd` 由本帧独占录制且属于 `gpu`。
        let end_mark = unsafe {
            self.pool
                .write_mark(self.gpu, self.cmd, self.frame_slot, token.end_stage)
        };
        self.pool
            .finish_event(self.frame_slot, token.event_id, end_mark);
        self.current_parent = token.prev_parent;
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "Vulkan command recording and capture context forward multiple borrowed handles and metadata"
    )]
    pub(crate) fn capture_rt_anchor(
        &mut self,
        anchor: RtAnchorKind,
        event_id: u32,
        src_image: vk::Image,
        src_layout: vk::ImageLayout,
        restore_layout: vk::ImageLayout,
        width: u32,
        height: u32,
        format: vk::Format,
        is_depth: bool,
    ) -> Result<Option<usize>, GpuError> {
        if !self.mode.captures_rt() {
            return Ok(None);
        }
        // SAFETY: `cmd` 处于录制状态且源图像由当前帧独占。
        let idx = unsafe {
            self.rt_collector.record_copy_anchor(
                self.gpu,
                self.cmd,
                anchor,
                event_id,
                src_image,
                src_layout,
                restore_layout,
                width,
                height,
                format,
                is_depth,
            )?
        };
        if let Some(snapshot_idx) = idx {
            self.pool
                .attach_rt_snapshot(self.frame_slot, event_id, snapshot_idx);
        }
        Ok(idx)
    }
}

#[derive(Debug)]
pub(crate) struct PassScope<'a, 'b> {
    sink: Option<&'a mut CaptureSink<'b>>,
    token: Option<PassScopeToken>,
}

impl<'a, 'b> PassScope<'a, 'b> {
    pub(crate) fn enter(
        sink: Option<&'a mut CaptureSink<'b>>,
        name: impl Into<String>,
        kind: PassEventKind,
        start_stage: vk::PipelineStageFlags,
        end_stage: vk::PipelineStageFlags,
        primitive_start: u32,
        primitive_count: u32,
    ) -> Self {
        match sink {
            Some(s) => {
                let token = s.begin_scope(
                    name,
                    kind,
                    start_stage,
                    end_stage,
                    primitive_start,
                    primitive_count,
                );
                Self {
                    sink: Some(s),
                    token: Some(token),
                }
            }
            None => Self {
                sink: None,
                token: None,
            },
        }
    }
}

impl Drop for PassScope<'_, '_> {
    fn drop(&mut self) {
        if let (Some(sink), Some(token)) = (self.sink.as_deref_mut(), self.token.take()) {
            sink.end_scope(token);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_event(event_id: u32, kind: PassEventKind, gpu_ms: Option<f32>) -> PassEventNode {
        PassEventNode {
            event_id,
            parent_id: if event_id == 0 { None } else { Some(0) },
            name: format!("event_{event_id}"),
            kind,
            start_mark: Some(event_id * 2),
            end_mark: Some(event_id * 2 + 1),
            gpu_ms,
            primitive_start: 0,
            primitive_count: 0,
            indirect: None,
            rt_snapshot_indices: Vec::new(),
        }
    }

    #[test]
    fn rt_capture_budget_enforces_1080p_64mib_and_4k_96mib_3_anchors() {
        let mut b1080 = RtCaptureBudget::for_viewport(1920, 1080);
        assert_eq!(b1080.max_bytes(), SINGLE_FRAME_RT_BUDGET_1080P_BYTES);
        assert_eq!(b1080.max_anchors(), None);
        let one_1080p = estimate_rt_bytes(1920, 1080, vk::Format::B8G8R8A8_SRGB);
        assert_eq!(one_1080p, 1920 * 1080 * 4);
        for _ in 0..8 {
            assert!(b1080.try_reserve(one_1080p));
        }
        assert!(!b1080.is_truncated());
        assert!(!b1080.try_reserve(one_1080p));
        assert!(b1080.is_truncated());

        let mut b4k = RtCaptureBudget::for_viewport(3840, 2160);
        assert_eq!(b4k.max_bytes(), SINGLE_FRAME_RT_BUDGET_4K_BYTES);
        assert_eq!(
            b4k.max_anchors(),
            Some(SINGLE_FRAME_4K_MAX_FULL_RES_ANCHORS)
        );
        let one_4k = estimate_rt_bytes(3840, 2160, vk::Format::B8G8R8A8_SRGB);
        assert!(b4k.try_reserve(one_4k));
        assert!(b4k.try_reserve(one_4k));
        assert!(b4k.try_reserve(one_4k));
        assert!(!b4k.is_truncated());
        assert!(!b4k.try_reserve(1024));
        assert!(b4k.is_truncated());
    }

    #[test]
    fn dual_layer_epoch_distinguishes_device_lost_and_surface_resize() {
        let captured = DualLayerEpoch::new(3, 10);
        assert!(!captured.is_device_invalidated(DualLayerEpoch::new(3, 10)));
        assert!(!captured.is_surface_resized(DualLayerEpoch::new(3, 10)));

        let resized = DualLayerEpoch::new(3, 11);
        assert!(!captured.is_device_invalidated(resized));
        assert!(captured.is_surface_resized(resized));

        let lost = DualLayerEpoch::new(4, 1);
        assert!(captured.is_device_invalidated(lost));
        assert!(!captured.is_surface_resized(lost));
    }

    #[test]
    fn derive_frame_timing_from_events_is_single_source_and_honest_when_unavailable() {
        assert_eq!(derive_frame_timing_from_events(&[]), None);
        let no_gpu = vec![sample_event(0, PassEventKind::FrameRoot, None)];
        assert_eq!(derive_frame_timing_from_events(&no_gpu), None);

        let events = vec![
            sample_event(0, PassEventKind::FrameRoot, Some(10.0)),
            sample_event(1, PassEventKind::Scatter, Some(1.0)),
            sample_event(2, PassEventKind::Cull { pass_index: 0 }, Some(1.5)),
            sample_event(3, PassEventKind::Sort { pass_index: 0 }, Some(2.0)),
            sample_event(4, PassEventKind::Indirect { pass_index: 0 }, Some(0.5)),
            sample_event(
                5,
                PassEventKind::CustomViewport {
                    viewport_id: ViewportId(1),
                    debug_label: "vp".to_string(),
                },
                Some(2.0),
            ),
            sample_event(
                6,
                PassEventKind::CustomViewportPreRender {
                    viewport_id: ViewportId(1),
                },
                Some(0.8),
            ),
            sample_event(
                7,
                PassEventKind::CustomViewportRecordPass {
                    viewport_id: ViewportId(1),
                },
                Some(1.2),
            ),
            sample_event(
                8,
                PassEventKind::UiPass {
                    pass_index: 0,
                    min_z: 0,
                    max_z: 0,
                },
                Some(3.0),
            ),
        ];
        let timing = derive_frame_timing_from_events(&events).expect("timing available");
        assert!((timing.scatter_ms - 1.0).abs() < 1e-4);
        assert!((timing.cull_ms - 2.5).abs() < 1e-4);
        assert!((timing.sort_ms - 4.5).abs() < 1e-4);
        assert!((timing.indirect_ms - 5.0).abs() < 1e-4);
        assert!((timing.graphics_ms - 10.0).abs() < 1e-4);
        assert!((timing.total_ms - 10.0).abs() < 1e-4);
        let (s, c, so, ind, g) = timing.stage_durations_ms();
        assert!((s - 1.0).abs() < 1e-4);
        assert!((c - 1.5).abs() < 1e-4);
        assert!((so - 2.0).abs() < 1e-4);
        assert!((ind - 0.5).abs() < 1e-4);
        assert!((g - 5.0).abs() < 1e-4);
    }

    #[test]
    fn unavailable_capture_defaults_match_schema_and_trigger_contract() {
        let cap = RenderFrameCapture::unavailable(
            CaptureMode::TimingOnly,
            42,
            DualLayerEpoch::new(1, 2),
            (1280, 720),
        );
        assert_eq!(cap.schema_version, CAPTURE_SCHEMA_VERSION);
        assert_eq!(cap.trigger, CaptureTrigger::Manual);
        assert_eq!(
            cap.gpu_timing_availability,
            GpuMetricAvailability::Unavailable
        );
        assert_eq!(cap.frame_timing, None);
        assert_eq!(cap.total_gpu_ms, None);
        assert_eq!(cap.total_indirect_draw_count(), None);
        assert!(cap.rt_snapshots.is_empty());
    }
}
